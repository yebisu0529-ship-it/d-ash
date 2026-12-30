// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What opens at the right above the bar: the export and the colours.

use super::super::colors::{ColorPlaces, RESET, ROWS};
use super::super::export::Word;
use super::super::parts::{Item, PartsPlaces, PartsPress, TITLE};
use super::panels::scroll_mark;
use super::*;

/// Behind the sheet the picture gets darker towards its middle. A sheet of one line is too low for that, so
/// there the dark place lies below it, where the shade of the bar begins.
pub(super) fn shade(ui: &Ui) -> Layer {
    let Some(area) = ui.sheet_area().filter(|_| ui.sheet_at_right()) else {
        return Layer::hidden(LayerId::SheetShade, Motion::Fade);
    };
    if ui.sheet_covers_bar() && matches!(ui.sheet, Some(Sheet::Parts(_))) {
        // Running text over the whole window.
        let window = Rect::new(0.0, 0.0, ui.size.w, ui.size.h);
        let mut canvas = Canvas::new(ui.scale, window);
        canvas.fill(window, Color::black(0.86));
        return canvas.layer(LayerId::SheetShade, resting(ui), Motion::Fade);
    }
    let below = if area.h() < 80.0 { 44.0 } else { 12.0 };
    let middle = Point::new(area.middle().x + 30.0, area.middle().y + below);
    let radius = Size { w: area.w() * 1.35, h: area.h() * 0.9 + 90.0 };
    let glow = Rect::centered(middle.x, middle.y, 2.0 * radius.w, 2.0 * radius.h);
    let frame = Rect { x0: glow.x0.max(0.0), y0: glow.y0.max(0.0), x1: ui.size.w, y1: ui.size.h };
    let mut canvas = Canvas::new(ui.scale, frame);
    canvas.glow(middle, radius, 0.93);
    canvas.layer(LayerId::SheetShade, resting(ui), Motion::Fade)
}

/// What can be chosen for the new file, or how far it is.
pub(super) fn sheet(ui: &Ui, measure: &dyn Measure) -> Layer {
    if let Some(places) = ui.colors_places().filter(|_| ui.sheet == Some(Sheet::Colors)) {
        return colors(ui, &places);
    }
    if let Some(places) = ui.parts_places() {
        return parts(ui, &places);
    }
    let Some(places) = ui.export_places() else { return Layer::hidden(LayerId::Sheet, Motion::Fade) };
    let mut canvas = Canvas::new(ui.scale, places.area);
    let under = ui.pointer.and_then(|p| places.word_at(p));
    for (row, (row_words, (label, rects))) in ui.sheet_rows().iter().zip(&places.rows).enumerate() {
        canvas.text(vec![Span::new(row_words.label, LABEL)], TEXT, *label, Align::Left);
        for (index, (word, rect)) in row_words.words.iter().zip(rects).enumerate() {
            choice(&mut canvas, word, *rect, under == Some((row, index)), measure);
        }
    }
    let (line, action) = ui.sheet_action();
    if !line.is_empty() {
        let room = places.action.x0 - 20.0 - places.line.x;
        canvas.text(line, TEXT, places.line, Align::Left).max_width = Some(room.max(40.0));
    }
    if !action.is_empty() {
        let lit = ui.pointer.is_some_and(|p| places.action_reach().contains(p));
        let color = if lit { Color::white(1.0) } else { VALUE };
        let at = Point::new(places.action.x0, places.line.y);
        canvas.text(vec![Span::new(action, color)], TEXT, at, Align::Left);
    }
    canvas.layer(LayerId::Sheet, resting(ui), Motion::Fade)
}

fn choice(canvas: &mut Canvas, word: &Word, place: Rect, under: bool, measure: &dyn Measure) {
    let color = match (word.chosen, under && word.possible) {
        (true, _) => VALUE,
        (false, true) => LABEL,
        (false, false) => OFF,
    };
    let baseline = place.middle().y + TEXT * MIDDLE_TO_BASELINE;
    let text = vec![Span::new(word.text, color)];
    canvas.text(text, TEXT, Point::new(place.x0, baseline), Align::Left).struck = !word.possible;
    if !word.detail.is_empty() {
        let x = place.x0 + measure.text_width(word.text, TEXT) + layout::DETAIL_GAP;
        let detail = vec![Span::new(word.detail.clone(), if word.chosen { LABEL } else { color })];
        canvas.text(detail, TEXT, Point::new(x, baseline), Align::Left);
    }
}

/// What NVIDIA's libraries are about, or how far loading them is.
fn parts(ui: &Ui, places: &PartsPlaces) -> Layer {
    let mut canvas = Canvas::new(ui.scale, places.area);
    let under = ui.pointer.and_then(|at| places.press_at(at));
    let left = places.seen.x0;
    for (item, place) in places.shown() {
        let middle = place.middle().y;
        match item {
            Item::Title(text) => canvas.block(*text, TITLE, *place, VALUE),
            Item::Prose(text) => canvas.block(text.as_str(), TEXT, *place, LABEL),
            Item::Line(share) => {
                canvas.fill(*place, TRACK);
                canvas.fill(Rect { x1: place.x0 + place.w() * share.clamp(0.0, 1.0), ..*place }, VALUE);
            }
            Item::Fact(label, text) => {
                canvas.words(*label, TEXT, Point::new(left, middle), Align::Left, LABEL);
                canvas.words(text.as_str(), TEXT, Point::new(place.x0, middle), Align::Left, VALUE);
            }
            Item::Link(label, page) => {
                canvas.words(*label, TEXT, Point::new(left, middle), Align::Left, LABEL);
                let lit = under == Some(PartsPress::Read(*page));
                let (color, line) = if lit { (Color::white(1.0), LABEL) } else { (VALUE, OFF) };
                let at = Point::new(place.x0, middle);
                canvas.words(page.name, TEXT, at, Align::Left, color).max_width = Some(place.w() + 1.0);
                canvas.fill(Rect::new(place.x0, middle + 10.0, place.w(), 1.0), line);
            }
        }
    }
    for (press, word, place) in &places.foot {
        let color = match (under == Some(*press), press) {
            (true, _) => Color::white(1.0),
            (false, PartsPress::Later) => LABEL,
            (false, _) => VALUE,
        };
        canvas.words(*word, TEXT, Point::new(place.x0, place.middle().y), Align::Left, color);
    }
    let (height, scrolled) = places.scrolled();
    let window = Rect { x1: places.area.x1 - 4.0, ..places.seen };
    scroll_mark(&mut canvas, window, height, scrolled);
    canvas.layer(LayerId::Sheet, resting(ui), Motion::Fade)
}

/// One line to drag for every kind of change, filled from the middle on.
fn colors(ui: &Ui, places: &ColorPlaces) -> Layer {
    let mut canvas = Canvas::new(ui.scale, places.area);
    let colors = ui.choices.colors;
    for (index, (row, (label, line, value))) in ROWS.iter().zip(&places.rows).enumerate() {
        canvas.words(row.label, TEXT, *label, Align::Left, LABEL);
        let (middle, at) = (line.middle().x, line.x0 + line.w() * row.share(colors));
        canvas.fill(*line, TRACK);
        canvas.fill(Rect { x0: middle.min(at), x1: middle.max(at), ..*line }, VALUE);
        canvas.fill(Rect::centered(middle, line.middle().y, 1.0, 9.0), OFF);
        let held = match ui.grab {
            Some(Grab::Color(held)) => held == index,
            _ => ui.pointer.is_some_and(|p| line.grown(12.0, 14.0).contains(p)),
        };
        let radius = if held { KNOB + 1.5 } else { KNOB };
        canvas.disc(Point::new(at, line.middle().y), radius, Color::white(1.0));
        let changed = row.get(colors) != 0;
        canvas.words(row.write(colors), TEXT, *value, Align::Right, if changed { VALUE } else { LABEL });
    }
    let changed = colors != Default::default();
    let under = changed && ui.pointer.is_some_and(|p| places.reset.grown(14.0, 5.0).contains(p));
    let color = match (changed, under) {
        (false, _) => OFF,
        (true, false) => VALUE,
        (true, true) => Color::white(1.0),
    };
    let at = Point::new(places.reset.x0, places.reset.middle().y);
    canvas.words(RESET, TEXT, at, Align::Left, color);
    canvas.layer(LayerId::Sheet, resting(ui), Motion::Fade)
}
