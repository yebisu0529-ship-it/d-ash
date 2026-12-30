// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Draws the state: every layer of the interface as plain data.

mod bar;
mod captions;
pub mod pages;
mod panels;
mod sheets;

use super::choices::Setting;
use super::lack::{LackPlaces, SENTENCE};
use super::layout::{self, MARGIN, MIDDLE_TO_BASELINE, TEXT, TOAST_TEXT, spans_width};
use super::messages::{Answer, toast_place};
use super::pointer::Grab;
use super::scene::*;
use super::sheet::Sheet;
use super::{DRIFT_TIME, RECENTS_IN_WINDOW, Ui, words};
use crate::time::MS;
pub use bar::PREVIEW_WIDTH;

/// Radius of a handle that can be dragged.
const KNOB: f32 = 6.0;
const STATS_TEXT: f32 = 13.0;
const STATS_LINE: f32 = 21.0;
const GRAPH: Size = Size { w: 240.0, h: 44.0 };
const DIMMED: f32 = 0.4;

/// The layers of the player window, from back to front.
pub fn scene(ui: &Ui) -> Vec<Layer> {
    let measure = &*ui.measure;
    vec![
        song(ui, measure),
        split(ui),
        split_names(ui, measure),
        sheets::shade(ui),
        bar::shade(ui, measure),
        panels::list(ui, measure),
        panels::list_rows(ui),
        panels::info(ui),
        panels::info_rows(ui),
        bar::bar(ui),
        captions::captions(ui, measure, LayerId::CaptionTop),
        captions::captions(ui, measure, LayerId::CaptionBottom),
        bar::preview(ui, measure),
        stats(ui, measure),
        toast(ui, measure),
        working(ui),
        bar::typing(ui, measure),
        sheets::sheet(ui, measure),
        center(ui, measure),
    ]
}

/// Collects operations given in window coordinates for a layer with its own origin.
struct Canvas {
    frame: Rect,
    ops: Vec<Op>,
}

impl Canvas {
    /// The frame starts on a whole pixel, so that moving a layer never changes how its content is drawn.
    fn new(scale: f32, frame: Rect) -> Canvas {
        let floor = |v: f32| (v * scale).floor() / scale;
        let ceil = |v: f32| (v * scale).ceil() / scale;
        let frame = Rect { x0: floor(frame.x0), y0: floor(frame.y0), x1: ceil(frame.x1), y1: ceil(frame.y1) };
        Canvas { frame, ops: Vec::new() }
    }

    fn x(&self, x: f32) -> f32 {
        fine(x - self.frame.x0)
    }

    fn y(&self, y: f32) -> f32 {
        fine(y - self.frame.y0)
    }

    fn point(&self, p: Point) -> Point {
        Point::new(self.x(p.x), self.y(p.y))
    }

    fn rect(&self, r: Rect) -> Rect {
        Rect { x0: self.x(r.x0), y0: self.y(r.y0), x1: self.x(r.x1), y1: self.y(r.y1) }
    }

    fn fill(&mut self, rect: Rect, color: Color) {
        let rect = self.rect(rect);
        self.ops.push(Op::Fill { rect, color });
    }

    fn disc(&mut self, center: Point, radius: f32, color: Color) {
        let center = self.point(center);
        self.ops.push(Op::Disc { center, radius, color });
    }

    fn glow(&mut self, center: Point, radius: Size, strength: f32) {
        let center = self.point(center);
        self.ops.push(Op::Glow { center, radius, strength });
    }

    fn icon(&mut self, icon: Icon, rect: Rect, color: Color) {
        let rect = self.rect(rect);
        self.ops.push(Op::Icon { icon, rect, color });
    }

    /// One line in one colour, with its middle at the height of `at`.
    fn words(
        &mut self,
        text: impl Into<String>,
        size: f32,
        at: Point,
        align: Align,
        color: Color,
    ) -> &mut Text {
        let at = Point::new(at.x, at.y + size * MIDDLE_TO_BASELINE);
        self.text(vec![Span::new(text, color)], size, at, align)
    }

    fn shade(&mut self, rect: Rect, strength: f32, edge: Edge, soft: f32) {
        let rect = self.rect(rect);
        self.ops.push(Op::Shade { rect, strength, edge, soft });
    }

    fn text(&mut self, spans: Vec<Span>, size: f32, at: Point, align: Align) -> &mut Text {
        let at = self.point(at);
        self.ops.push(Op::Text(Text { spans, size, at, align, max_width: None, struck: false }));
        match self.ops.last_mut() {
            Some(Op::Text(text)) => text,
            _ => unreachable!("a text was just pushed"),
        }
    }

    /// Running text from the left, as many lines as there is room for.
    fn block(&mut self, text: impl Into<String>, size: f32, rect: Rect, color: Color) {
        let rect = self.rect(rect);
        self.ops.push(Op::Block(Block { text: text.into(), size, color, rect, lines: 20 }));
    }

    fn layer(self, id: LayerId, opacity: f32, motion: Motion) -> Layer {
        Layer { id, frame: self.frame, opacity, motion, ops: self.ops }
    }
}

/// A place on whole pixels. What moves as a whole keeps its content identical that way.
fn whole(ui: &Ui, v: f32) -> f32 {
    (v * ui.scale).round() / ui.scale
}

/// Rounding noise of a subtraction must not look like a change.
fn fine(v: f32) -> f32 {
    (v * 64.0).round() / 64.0
}

/// The opacity of something that stays in place.
fn resting(ui: &Ui) -> f32 {
    if ui.dimmed() { DIMMED } else { 1.0 }
}

fn split(ui: &Ui) -> Layer {
    if !ui.split_visible() {
        return Layer::hidden(LayerId::Split, Motion::Cut);
    }
    let picture = ui.visible_picture();
    let x = whole(ui, ui.split_x());
    let mut canvas = Canvas::new(ui.scale, Rect { x0: x - 10.0, x1: x + 10.0, ..picture });
    // A video can have the color of the line, so a faint dark edge keeps the two apart.
    canvas.fill(Rect::centered(x, picture.middle().y, 4.0, picture.h()), Color::black(0.35));
    canvas.fill(Rect::centered(x, picture.middle().y, 2.0, picture.h()), ACCENT);
    let free = |p: Point| !ui.over_bar(p) && !ui.over_sheet(p) && !ui.over_panel(p);
    let held = ui.grab == Some(Grab::Split) || ui.pointer.is_some_and(|p| ui.near_split(p) && free(p));
    canvas.disc(Point::new(x, picture.middle().y), if held { KNOB + 2.0 } else { KNOB }, ACCENT);
    canvas.layer(LayerId::Split, resting(ui), Motion::Cut)
}

fn split_names(ui: &Ui, measure: &dyn Measure) -> Layer {
    if !ui.split_visible() || !ui.bar_visible() {
        return Layer::hidden(LayerId::SplitNames, Motion::Fade);
    }
    let picture = ui.visible_picture();
    let x = whole(ui, ui.split_x());
    let middle = picture.y0 + MARGIN + TEXT * MIDDLE_TO_BASELINE;
    const GAP: f32 = 14.0;
    const GLOW: Size = Size { w: 330.0, h: 160.0 };
    let (left, right) =
        (measure.text_width(words::SPLIT_LEFT, TEXT), measure.text_width(words::SPLIT_RIGHT, TEXT));
    let top = Point::new(x, middle - 30.0);
    let mut canvas =
        Canvas::new(ui.scale, Rect { x0: x - GLOW.w, x1: x + GLOW.w, y0: 0.0, y1: top.y + GLOW.h });
    canvas.glow(top, GLOW, 0.62);
    let baseline = middle + TEXT * MIDDLE_TO_BASELINE;
    if x - picture.x0 > left + 2.0 * GAP {
        let name = vec![Span::new(words::SPLIT_LEFT, VALUE)];
        canvas.text(name, TEXT, Point::new(x - GAP, baseline), Align::Right);
    }
    if picture.x1 - x > right + 2.0 * GAP {
        let name = vec![Span::new(words::SPLIT_RIGHT, VALUE)];
        canvas.text(name, TEXT, Point::new(x + GAP, baseline), Align::Left);
    }
    canvas.layer(LayerId::SplitNames, resting(ui), Motion::Fade)
}

/// What is said at the top left: a question before everything else, then what is held, what has changed, and what is
/// being waited for.
fn toast(ui: &Ui, measure: &dyn Measure) -> Layer {
    if let (Some(text), Some(places)) = (ui.question_text(), ui.question_places()) {
        return question(ui, text, &places);
    }
    let held = || ui.holding_original.then(|| words::notice(words::COMPARE_LEVELS[2]));
    let said = || ui.toast.as_ref().map(|toast| toast.spans.clone());
    let waits = || ui.waits().then(|| words::notice(words::WAITING));
    let Some(spans) = held().or_else(said).or_else(waits) else {
        return Layer::hidden(LayerId::Toast, Motion::Fade);
    };
    let place = toast_place(&spans, ui.right_end(), measure);
    if ui.toast.as_ref().is_some_and(|toast| toast.is_sentence && toast.spans == spans)
        && spans_width(&spans, TOAST_TEXT, measure) > place.w()
    {
        return long_toast(ui, &spans[0], place, measure);
    }
    let under =
        ui.toast_link().is_some_and(|link| ui.pointer.is_some_and(|p| layout::reach(link).contains(p)));
    let spans = if under { lit(spans) } else { spans };
    let mut canvas = corner(ui, Point::new(place.x1 + 24.0, place.y1 + 19.0), 0.7);
    let at = Point::new(place.x0, place.middle().y + TOAST_TEXT * MIDDLE_TO_BASELINE);
    // A width that is only just enough must not cost the last letter.
    canvas.text(spans, TOAST_TEXT, at, Align::Left).max_width = Some(place.w() + 1.0);
    canvas.layer(LayerId::Toast, 1.0, Motion::Fade)
}

/// A sentence in several lines, the first of which stands where a short one does.
fn long_toast(ui: &Ui, sentence: &Span, line: Rect, measure: &dyn Measure) -> Layer {
    const LINES: u32 = 6;
    let height = measure.block_height(&sentence.text, TOAST_TEXT, line.w(), LINES);
    let rect = Rect::new(line.x0, line.y0 - 3.0, line.w(), height);
    let mut canvas = corner(ui, Point::new(rect.x1 + 24.0, rect.y1 + 19.0), 0.7);
    let (text, size, color) = (sentence.text.clone(), TOAST_TEXT, sentence.color);
    canvas.ops.push(Op::Block(Block { text, size, color, rect, lines: LINES }));
    canvas.layer(LayerId::Toast, 1.0, Motion::Fade)
}

/// The answer that changes nothing is the strong one.
fn question(ui: &Ui, text: Vec<Span>, places: &super::messages::QuestionPlaces) -> Layer {
    let end = places.answers.last().map_or(places.text, |(.., rect)| *rect);
    let mut canvas = corner(ui, Point::new(end.x1 + 24.0, end.y1 + 19.0), 0.8);
    let middle = places.text.middle().y;
    let baseline = middle + TOAST_TEXT * MIDDLE_TO_BASELINE;
    canvas.text(text, TOAST_TEXT, Point::new(places.text.x0, baseline), Align::Left).max_width =
        Some(places.text.w() + 1.0);
    let under = ui.pointer.and_then(|at| ui.answer_at(at));
    for (answer, word, rect) in &places.answers {
        let color = match (under == Some(*answer), answer) {
            (true, _) => Color::white(1.0),
            (false, Answer::No) => VALUE,
            (false, Answer::Yes) => LABEL,
        };
        canvas.words(*word, TOAST_TEXT, Point::new(rect.x0, middle), Align::Left, color);
    }
    canvas.layer(LayerId::Toast, 1.0, Motion::Fade)
}

/// Text that reacts to a click gets brighter under the pointer.
fn lit(spans: Vec<Span>) -> Vec<Span> {
    let brighter = |color: Color| if color == VALUE { Color::white(1.0) } else { Color::white(0.8) };
    spans.into_iter().map(|span| Span { color: brighter(span.color), ..span }).collect()
}

/// A canvas for content that reaches from the top left corner of the window to `end`. Behind it the picture
/// gets darker towards the corner.
fn corner(ui: &Ui, end: Point, strength: f32) -> Canvas {
    let radius = Size { w: end.x * 1.8 + 60.0, h: end.y * 1.8 + 60.0 };
    let mut canvas =
        Canvas::new(ui.scale, Rect::new(0.0, 0.0, radius.w.min(ui.size.w), radius.h.min(ui.size.h)));
    canvas.glow(Point::new(0.0, 0.0), radius, strength);
    canvas
}

/// What goes on beside the film, at the top right.
fn working(ui: &Ui) -> Layer {
    let works = ui.works();
    let Some((.., last)) = works.last() else { return Layer::hidden(LayerId::Working, Motion::Fade) };
    let left = works.iter().map(|(.., place)| place.x0).fold(f32::MAX, f32::min);
    let place = Rect { x0: left, ..*last };
    let radius = Size { w: (place.w() + MARGIN + 24.0) * 1.8 + 60.0, h: (place.y1 + 19.0) * 1.8 + 60.0 };
    let radius = Size { w: radius.w.min(ui.size.w), h: radius.h.min(ui.size.h) };
    // Beside an open list the line stands on the shade of that.
    let corner = place.x1 + MARGIN;
    let mut canvas = Canvas::new(ui.scale, Rect::new(corner - radius.w, 0.0, radius.w, radius.h));
    canvas.glow(Point::new(corner, 0.0), radius, 0.7);
    let under = ui.pointer.and_then(|at| ui.work_at(at));
    for (work, spans, place) in works {
        let at = Point::new(place.x1, place.middle().y + TEXT * MIDDLE_TO_BASELINE);
        canvas.text(if under == Some(work) { lit(spans) } else { spans }, TEXT, at, Align::Right);
    }
    canvas.layer(LayerId::Working, resting(ui), Motion::Fade)
}

fn stats(ui: &Ui, measure: &dyn Measure) -> Layer {
    let wanted = ui.choices.is(Setting::Stats) && ui.is_open() && !matches!(ui.sheet, Some(Sheet::Info(_)));
    let Some(stats) = ui.stats.as_ref().filter(|_| wanted) else {
        return Layer::hidden(LayerId::Stats, Motion::Fade);
    };
    let lines = words::stats(&stats.core, ui.choices.get(Setting::Smooth) as u32);
    // The line above belongs to the toast and the file name.
    let top = MARGIN + 44.0;
    let width =
        lines.iter().map(|line| spans_width(line, STATS_TEXT, measure)).fold(GRAPH.w + 80.0, f32::max);
    let graph = Rect::new(MARGIN, top + lines.len() as f32 * STATS_LINE + 12.0, GRAPH.w, GRAPH.h);
    let mut canvas = corner(ui, Point::new(MARGIN + width, graph.y1), 0.86);
    for (index, line) in lines.into_iter().enumerate() {
        let baseline = top + index as f32 * STATS_LINE + STATS_TEXT;
        canvas.text(line, STATS_TEXT, Point::new(MARGIN, baseline), Align::Left);
    }
    drift_graph(&mut canvas, graph, &stats.drift, stats.taken);
    canvas.layer(LayerId::Stats, resting(ui), Motion::Fade)
}

/// The last ten seconds of picture minus sound, zero in the middle.
fn drift_graph(canvas: &mut Canvas, graph: Rect, drift: &[(i64, i64)], now: i64) {
    let largest = drift.iter().map(|(_, ns)| ns.abs()).max().unwrap_or(0) as f32 / 1e6;
    let range = [2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0].into_iter().find(|r| *r >= largest * 1.1);
    let range = range.unwrap_or(1000.0);
    let middle = graph.middle().y;
    canvas.fill(Rect::new(graph.x0, middle - 0.5, graph.w(), 1.0), TRACK);
    const SIZE: f32 = STATS_TEXT - 2.0;
    let beside = |line: f32| Point::new(graph.x1 + 10.0, middle + SIZE * MIDDLE_TO_BASELINE + line * 8.0);
    canvas.text(vec![Span::new("音とのずれ", LABEL)], SIZE, beside(-1.0), Align::Left);
    canvas.text(vec![Span::new(format!("±{range:.0} ms"), LABEL)], SIZE, beside(1.0), Align::Left);
    // A pause or a jump leaves a gap in the line.
    for run in drift.chunk_by(|a, b| b.0 - a.0 < 400 * MS).filter(|run| run.len() > 1) {
        let points = run.iter().map(|(at, ns)| {
            let x = graph.x1 - graph.w() * (now - at) as f32 / DRIFT_TIME as f32;
            let level = (*ns as f32 / 1e6 / range).clamp(-1.0, 1.0);
            canvas.point(Point::new(x.max(graph.x0), middle - level * graph.h() / 2.0))
        });
        let points = points.collect();
        canvas.ops.push(Op::Curve { points, width: 1.25, color: VALUE });
    }
}

/// The title of a film that is only to be heard, when it brings no cover.
fn song(ui: &Ui, measure: &dyn Measure) -> Layer {
    const TITLE: f32 = 24.0;
    let traits = ui.core.traits;
    if !ui.is_open()
        || !traits.sound
        || traits.video
        || traits.cover
        || ui.core.duration_ns == 0 && !traits.live
    {
        return Layer::hidden(LayerId::Song, Motion::Fade);
    }
    let Some(film) = &ui.film else { return Layer::hidden(LayerId::Song, Motion::Fade) };
    let title = ui.tag("title").unwrap_or_else(|| film.place.title());
    let about: Vec<String> = [ui.tag("artist"), ui.tag("album")].into_iter().flatten().collect();
    let right = ui.panel_edge().unwrap_or(ui.size.w);
    let width = (right - 2.0 * MARGIN).max(80.0);
    let middle = Point::new(right / 2.0, ui.size.h * 0.46);
    let height = 40.0 + about.len() as f32 * 26.0;
    let mut canvas = Canvas::new(ui.scale, Rect::centered(middle.x, middle.y, width, height + 20.0));
    let mut y = middle.y - height / 2.0 + 20.0;
    let mut line = |text: String, size: f32, color: Color| {
        let shown = measure.text_width(&text, size).min(width);
        let at = Point::new(middle.x - shown / 2.0, y);
        canvas.words(text, size, at, Align::Left, color).max_width = Some(shown + 1.0);
        y += if size == TITLE { 40.0 } else { 26.0 };
    };
    line(title, TITLE, VALUE);
    for text in about {
        line(text, TEXT, LABEL);
    }
    canvas.layer(LayerId::Song, resting(ui), Motion::Fade)
}

fn center(ui: &Ui, measure: &dyn Measure) -> Layer {
    if let (Some(lack), Some(places)) = (ui.lacks, ui.lack_places()) {
        return lacking(ui, words::lack(lack), &places);
    }
    if let Some((text, detail)) = &ui.problem {
        return problem(ui, measure, text, detail);
    }
    let Some(empty) = ui.empty() else { return Layer::hidden(LayerId::Center, Motion::Fade) };
    let mut canvas = Canvas::new(ui.scale, Rect::new(0.0, 0.0, ui.size.w, ui.size.h));
    let title = vec![Span::new(words::EMPTY_TITLE, VALUE)];
    canvas.text(title, layout::EMPTY_TITLE_SIZE, empty.title, Align::Center);
    let hint = vec![Span::new(words::EMPTY_HINT, LABEL)];
    canvas.text(hint, layout::EMPTY_HINT_SIZE, empty.hint, Align::Center);
    let list = ui.last_list.map(|films| (words::LAST_LIST.to_string(), words::films(films)));
    let recent =
        ui.recents.iter().take(RECENTS_IN_WINDOW).map(|recent| (recent.name.clone(), recent.from.clone()));
    for ((name, beside), row) in list.into_iter().chain(recent).zip(&empty.rows) {
        let under = ui.pointer.is_some_and(|p| row.contains(p));
        let beside_width = if beside.is_empty() { 0.0 } else { measure.text_width(&beside, 13.0) + 32.0 };
        let (left, right) = (Point::new(row.x0, row.middle().y), Point::new(row.x1, row.middle().y));
        canvas.words(name, TEXT, left, Align::Left, if under { VALUE } else { LABEL }).max_width =
            Some((row.w() - beside_width).max(40.0));
        if !beside.is_empty() {
            canvas.words(beside, 13.0, right, Align::Right, if under { LABEL } else { OFF });
        }
    }
    canvas.layer(LayerId::Center, resting(ui), Motion::Fade)
}

/// What the PC does not have, and for a driver the way to a new one.
fn lacking(ui: &Ui, text: &str, places: &LackPlaces) -> Layer {
    let mut canvas = Canvas::new(ui.scale, Rect::new(0.0, 0.0, ui.size.w, ui.size.h));
    let rect = canvas.rect(places.text);
    canvas.ops.push(Op::Paragraph(Paragraph { text: text.into(), size: SENTENCE, color: VALUE, rect }));
    if let Some(link) = places.link {
        let color = if ui.pointer.is_some_and(|at| ui.drivers_at(at)) { Color::white(1.0) } else { LABEL };
        canvas.words(words::DRIVERS, TEXT, link.middle(), Align::Center, color);
    }
    canvas.layer(LayerId::Center, resting(ui), Motion::Fade)
}

fn problem(ui: &Ui, measure: &dyn Measure, text: &str, detail: &str) -> Layer {
    const SIZE: f32 = 19.0;
    const DETAIL: f32 = 13.0;
    let right = ui.panel_edge().unwrap_or(ui.size.w);
    let width = (right - 2.0 * MARGIN).clamp(100.0, 680.0);
    let height = measure.paragraph_height(text, SIZE, width);
    let detail_height =
        if detail.is_empty() { 0.0 } else { measure.paragraph_height(detail, DETAIL, width) + 18.0 };
    let top = (ui.size.h - height - detail_height) * 0.46;
    let block = Rect::new((right - width) / 2.0, top, width, height + detail_height);
    let mut canvas = Canvas::new(ui.scale, block.grown(8.0, 8.0));
    let mut paragraph = |text: &str, size: f32, color: Color, rect: Rect| {
        let rect = canvas.rect(rect);
        canvas.ops.push(Op::Paragraph(Paragraph { text: text.to_string(), size, color, rect }));
    };
    paragraph(text, SIZE, VALUE, Rect { y1: top + height, ..block });
    if !detail.is_empty() {
        paragraph(detail, DETAIL, OFF, Rect { y0: top + height + 18.0, ..block });
    }
    canvas.layer(LayerId::Center, resting(ui), Motion::Fade)
}
