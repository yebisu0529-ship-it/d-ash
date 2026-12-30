// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The control bar, the time and picture above it, and the line in which a time is typed.

use super::super::Bar;
use super::super::typing::TYPED_TEXT;
use super::*;
use crate::core::Stage;
use layout::LINE;

const SHADE_HEIGHT: f32 = 190.0;
/// Width of the picture above the seek bar. The program asks the core for this many pixels.
pub const PREVIEW_WIDTH: f32 = 208.0;
/// Between two chapters the line is open.
const CHAPTER_GAP: f32 = 2.0;
/// The part of the line that is repeated.
const MARKED: Color = Color::white(0.55);

/// The time under the pointer on the seek bar.
struct Hovered {
    spans: Vec<Span>,
    /// The middle of its baseline.
    at: Point,
    width: f32,
}

fn hovered_label(ui: &Ui, measure: &dyn Measure) -> Option<Hovered> {
    let (x, time_ns) = ui.hovered_time()?;
    let mut spans = Vec::new();
    if let Some(index) = ui.chapter_at(time_ns) {
        let name = words::chapter(index, &ui.chapters[index].title);
        spans.push(Span::new(format!("{}  ", words::shortened(&name, 30)), LABEL));
    }
    spans.push(Span::new(words::clock(time_ns, ui.core.duration_ns), VALUE));
    let width = spans_width(&spans, TEXT, measure);
    let x = whole(ui, inside(ui, x, width / 2.0));
    Some(Hovered { spans, at: Point::new(x, ui.bar().seek.y0 - 16.0), width })
}

/// The middle of something `2 * half` wide that wants to be at `x` but keeps the margins.
fn inside(ui: &Ui, x: f32, half: f32) -> f32 {
    x.clamp(MARGIN + half, (ui.size.w - MARGIN - half).max(MARGIN + half))
}

pub(super) fn shade(ui: &Ui, measure: &dyn Measure) -> Layer {
    if !ui.bar_visible() {
        return Layer::hidden(LayerId::BarShade, Motion::Fade);
    }
    let size = ui.size;
    let shade = Rect::new(0.0, size.h - SHADE_HEIGHT, size.w, SHADE_HEIGHT);
    let mut canvas = Canvas::new(ui.scale, shade);
    canvas.shade(shade, 0.78, Edge::Bottom, SHADE_HEIGHT);
    if let Some(label) = hovered_label(ui, measure) {
        let middle = Point::new(label.at.x, label.at.y - TEXT * MIDDLE_TO_BASELINE);
        canvas.glow(middle, Size { w: label.width / 2.0 + 90.0, h: 50.0 }, 0.5);
    }
    if let Some(places) = ui.typing_places(&ui.bar(), measure) {
        let middle = Point::new(places.area.x1 * 0.4, places.area.middle().y + 8.0);
        canvas.glow(middle, Size { w: places.area.x1 * 0.9, h: 74.0 }, 0.72);
    }
    canvas.layer(LayerId::BarShade, resting(ui), Motion::Fade)
}

pub(super) fn bar(ui: &Ui) -> Layer {
    if !ui.bar_visible() {
        return Layer::hidden(LayerId::Bar, Motion::Fade);
    }
    let bar = ui.bar();
    let mut canvas = Canvas::new(ui.scale, bar.area);
    seek_line(ui, &bar, &mut canvas);
    controls(ui, &bar, &mut canvas);
    canvas.layer(LayerId::Bar, resting(ui), Motion::Fade)
}

fn seek_line(ui: &Ui, bar: &Bar, canvas: &mut Canvas) {
    let duration = ui.core.duration_ns;
    let hovered = ui.hovered_time().map(|(x, _)| x);
    let line = if hovered.is_some() { bar.seek.grown(0.0, LINE / 2.0) } else { bar.seek };
    let place = |ns: i64| {
        let share = if duration > 0 { ns as f64 / duration as f64 } else { 0.0 };
        line.x0 + line.w() * share.clamp(0.0, 1.0) as f32
    };
    let played = place(ui.position());

    // The line is cut where chapters begin, and every piece is drawn for itself.
    let mut cuts: Vec<f32> =
        ui.chapters.iter().filter(|chapter| chapter.start_ns > 0).map(|c| place(c.start_ns)).collect();
    cuts.push(line.x1 + CHAPTER_GAP / 2.0);
    let mut from = line.x0;
    for cut in cuts {
        let piece = Rect { x0: from, x1: cut - CHAPTER_GAP / 2.0, ..line };
        from = cut + CHAPTER_GAP / 2.0;
        let mut part = |x0: f32, x1: f32, color: Color| {
            let rect = piece.intersection(Rect { x0, x1, ..line });
            if rect.w() > 0.0 {
                canvas.fill(rect, color);
            }
        };
        part(line.x0, line.x1, TRACK);
        if let Some((a, b)) = ui.marked_part() {
            part(place(a), place(b).max(place(a) + 2.0), MARKED);
        }
        if let Some(x) = hovered.filter(|x| *x > played) {
            part(played, x, TRACK);
        }
        part(line.x0, played, ACCENT);
    }
    // On the played part only the ends of the marked one show.
    for mark in [ui.marks.0, ui.marks.1].into_iter().flatten() {
        canvas.fill(Rect::centered(place(mark), line.middle().y, 2.0, line.h() + 6.0), VALUE);
    }
    if hovered.is_some() {
        canvas.disc(Point::new(played, line.middle().y), KNOB, ACCENT);
    }
}

fn controls(ui: &Ui, bar: &Bar, canvas: &mut Canvas) {
    let under = |place: Rect| ui.grab.is_none() && ui.pointer.is_some_and(|p| place.contains(p));
    let icon_color = |control: Rect| {
        if under(layout::near_icon(control)) { Color::white(1.0) } else { VALUE }
    };
    let play = if ui.playing() {
        Icon::Pause
    } else if ui.ended() {
        Icon::Replay
    } else {
        Icon::Play
    };
    canvas.icon(play, bar.play, icon_color(bar.play));
    for (icon, place, offset) in [(Icon::Previous, bar.previous, -1), (Icon::Next, bar.next, 1)] {
        if let Some(place) = place {
            canvas.icon(icon, place, if ui.can_go(offset) { icon_color(place) } else { OFF });
        }
    }
    canvas.text(words::position(ui.position(), ui.core.duration_ns), TEXT, bar.clock, Align::Left);

    // The core notices only when it needs them that NVIDIA's libraries are missing.
    let of = |setting: Setting, stage: Stage| {
        Look::of(ui.choices.get(setting), if ui.parts_are_missing() { Stage::Unavailable } else { stage })
    };
    let mut looks = [
        (words::SMOOTH, of(Setting::Smooth, ui.core.smooth)),
        (words::UPSCALE, of(Setting::Upscale, ui.core.upscale)),
        (words::NEURAL, of(Setting::Neural, ui.core.neural)),
        (words::COMPARE, if ui.compare > 0 { Look::On } else { Look::Off }),
    ];
    if ui.has_only_sound() {
        looks = looks.map(|(word, _)| (word, Look::Unavailable));
    }
    for (rect, (word, look)) in bar.words.into_iter().flatten().zip(looks) {
        let color = look.color(ui.now, under(layout::reach(rect)));
        canvas.words(word, TEXT, rect.middle(), Align::Center, color).struck = look == Look::Unavailable;
    }
    let wanted = ui.choices.get(Setting::Smooth) as u32;
    if let Some(words) = bar.words.filter(|_| words::level_lowered(&ui.core, wanted)) {
        let smooth = words[0];
        canvas.disc(Point::new(smooth.x1 + 4.0, smooth.y0 + 3.0), 2.0, VALUE);
    }

    if let Some(export) = bar.export {
        let ready = ui.can_export() || ui.working.is_some();
        canvas.icon(Icon::Export, export, if ready { icon_color(export) } else { OFF });
    }
    if let Some(list) = bar.list {
        canvas.icon(Icon::List, list, icon_color(list));
    }
    let silent = ui.choices.is(Setting::Muted) || ui.choices.get(Setting::Volume) == 0;
    let speaker = if silent { Icon::SpeakerOff } else { Icon::Speaker };
    canvas.icon(speaker, bar.speaker, icon_color(bar.speaker));
    if let Some(volume) = bar.volume {
        let level = volume.x0 + volume.w() * ui.choices.get(Setting::Volume) as f32 / 100.0;
        canvas.fill(volume, TRACK);
        canvas.fill(Rect { x1: level, ..volume }, if ui.choices.is(Setting::Muted) { OFF } else { VALUE });
    }
    canvas.icon(Icon::Menu, bar.menu, icon_color(bar.menu));
    let fullscreen = if ui.fullscreen { Icon::LeaveFullscreen } else { Icon::EnterFullscreen };
    canvas.icon(fullscreen, bar.fullscreen, icon_color(bar.fullscreen));
}

/// How one of the switches looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Off,
    On,
    Loading,
    /// Switched on, but this video does not need it.
    Idle,
    Unavailable,
}

impl Look {
    fn of(choice: i32, stage: Stage) -> Look {
        match stage {
            Stage::Unavailable => Look::Unavailable,
            _ if choice == 0 => Look::Off,
            Stage::Loading => Look::Loading,
            Stage::Idle => Look::Idle,
            Stage::Active | Stage::Off => Look::On,
        }
    }

    fn color(self, now: i64, under_pointer: bool) -> Color {
        match self {
            Look::Off | Look::Unavailable if under_pointer => LABEL,
            Look::Off | Look::Unavailable => OFF,
            Look::On => VALUE,
            Look::Idle => LABEL,
            Look::Loading => {
                // One slow breath in 1.6 s, in steps that are too small to see.
                let phase = (now / MS % 1600) as f32 / 1600.0 * std::f32::consts::TAU;
                let level = ((0.5 - 0.5 * phase.cos()) * 24.0).round() / 24.0;
                Color::white(OFF.a + (VALUE.a - OFF.a) * level)
            }
        }
    }
}

pub(super) fn preview(ui: &Ui, measure: &dyn Measure) -> Layer {
    let (Some((x, time_ns)), Some(label)) = (ui.hovered_time(), hovered_label(ui, measure)) else {
        return Layer::hidden(LayerId::Preview, Motion::Fade);
    };
    let video = ui.core.video;
    let shape = if video.0 > 0 { video.1 as f32 / video.0 as f32 } else { 9.0 / 16.0 };
    let (w, h) = (PREVIEW_WIDTH.min(156.0 / shape), (PREVIEW_WIDTH * shape).min(156.0));
    let top = label.at.y - TEXT - 8.0 - h;
    let picture = Rect::new(whole(ui, inside(ui, x, w / 2.0) - w / 2.0), top, w, h);
    let half = (label.width / 2.0 + 2.0).max(30.0);
    let frame = Rect {
        x0: picture.x0.min(label.at.x - half),
        x1: picture.x1.max(label.at.x + half),
        y1: label.at.y + 6.0,
        ..picture
    };
    let mut canvas = Canvas::new(ui.scale, frame);
    if let Some(image) = ui.preview_at(time_ns).filter(|_| ui.wants_previews()) {
        let rect = canvas.rect(picture);
        canvas.ops.push(Op::Picture { rect, picture: image.clone() });
    }
    canvas.text(label.spans, TEXT, label.at, Align::Center);
    canvas.layer(LayerId::Preview, 1.0, Motion::Fade)
}

/// `時刻  1:30   → 0:01:30.000   2,158コマ目`
pub(super) fn typing(ui: &Ui, measure: &dyn Measure) -> Layer {
    let (Some(places), Some(typing)) = (ui.typing_places(&ui.bar(), measure), &ui.typing) else {
        return Layer::hidden(LayerId::Typing, Motion::Fade);
    };
    let mut canvas = Canvas::new(ui.scale, places.area);
    let mut text = |text: &str, size: f32, at: Point, color: Color| {
        canvas.text(vec![Span::new(text, color)], size, at, Align::Left);
    };
    text(words::TIME, TEXT, places.label, LABEL);
    text(typing.text(), TYPED_TEXT, places.typed, Color::white(1.0));
    text(&ui.typed_meaning(), TEXT, places.meaning, LABEL);
    canvas.fill(places.caret, VALUE);
    canvas.layer(LayerId::Typing, 1.0, Motion::Fade)
}
