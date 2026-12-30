// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The playlist at the right and what is known about the film at the left, both on a soft shade.

use super::super::info::{self, COPY, Line, SHOW};
use super::super::panel::ROW;
use super::*;

const LENGTH: f32 = 13.0;
/// How dark it is behind the words, and how far the shade reaches beyond them.
const DARK: f32 = 0.82;
const SOFT: f32 = 230.0;

pub(super) fn list(ui: &Ui, measure: &dyn Measure) -> Layer {
    let Some(places) = ui.panel_places() else { return Layer::hidden(LayerId::List, Motion::Fade) };
    let shade = Rect { x0: places.title.x - SOFT, y1: ui.size.h, ..places.area };
    let mut canvas = Canvas::new(ui.scale, Rect { x0: shade.x0.max(0.0), ..shade });
    canvas.shade(shade, DARK, Edge::Right, SOFT);
    let label = canvas.words(words::LIST, TEXT, places.title, Align::Left, LABEL);
    label.max_width = None;
    let after = places.title.x + measure.text_width(words::LIST, TEXT) + 16.0;
    let summary = Point::new(after, places.title.y);
    canvas.words(ui.list_summary(), TEXT, summary, Align::Left, VALUE).max_width =
        Some((places.menu.x0 - after - 12.0).max(20.0));
    let under = ui.pointer.is_some_and(|p| places.menu.grown(10.0, 10.0).contains(p));
    canvas.icon(Icon::Menu, places.menu, if under { Color::white(1.0) } else { VALUE });
    if ui.list.len() == 0 {
        let at = Point::new(places.title.x, places.rows.y0 + ROW / 2.0);
        canvas.words(words::EMPTY_LIST, TEXT, at, Align::Left, OFF);
    }
    canvas.layer(LayerId::List, resting(ui), Motion::Fade)
}

/// The rows have a layer of their own, so that those at the edges are cut off.
pub(super) fn list_rows(ui: &Ui) -> Layer {
    let Some(places) = ui.panel_places().filter(|_| ui.list.len() > 0) else {
        return Layer::hidden(LayerId::ListRows, Motion::Fade);
    };
    let mut canvas = Canvas::new(ui.scale, places.rows);
    let (left, right) = (places.title.x, ui.size.w - MARGIN);
    let present = ui.list.present();
    for index in ui.rows_on_screen(&places) {
        let (id, film) = &ui.list.films()[index];
        let row = ui.row_place(&places, index);
        let middle = row.middle().y;
        if ui.panel.is_chosen(*id) {
            canvas
                .fill(Rect { x0: left - 10.0, x1: right + 10.0, ..row }.grown(0.0, -1.0), Color::white(0.13));
        }
        let plays = present == Some(*id);
        let under =
            ui.grab.is_none() && ui.pointer.is_some_and(|p| row.contains(p) && places.rows.contains(p));
        let color = match (film.missing, plays || under) {
            (true, _) => OFF,
            (false, true) => VALUE,
            (false, false) => LABEL,
        };
        if plays {
            canvas.icon(Icon::Play, Rect::centered(left + 5.0, middle, 20.0, 20.0), VALUE);
        }
        let mut end = right;
        if let Some(length) = film.length_ns {
            let text = words::clock(length, 0);
            let color = if film.missing { OFF } else { LABEL };
            canvas.words(text, LENGTH, Point::new(right, middle), Align::Right, color);
            end -= 58.0;
        }
        let name = canvas.words(film.name(), TEXT, Point::new(left + 24.0, middle), Align::Left, color);
        name.struck = film.missing;
        name.max_width = Some((end - left - 24.0).max(30.0));
    }
    if let Some(index) = ui.drop_line() {
        let y = ui.row_place(&places, index).y0.clamp(places.rows.y0 + 1.0, places.rows.y1 - 1.0);
        canvas.fill(Rect::new(left, y - 1.0, right - left, 2.0), Color::white(1.0));
    }
    scroll_mark(
        &mut canvas,
        places.rows,
        ui.list.len() as f32 * ROW,
        places.rows.y0 - ui.row_place(&places, 0).y0,
    );
    canvas.layer(LayerId::ListRows, resting(ui), Motion::Fade)
}

/// A thin line at the right edge that says which part of something longer is on screen.
pub(super) fn scroll_mark(canvas: &mut Canvas, window: Rect, height: f32, scrolled: f32) {
    if height <= window.h() + 1.0 {
        return;
    }
    let length = (window.h() * window.h() / height).max(24.0);
    let way = (window.h() - length) * (scrolled / (height - window.h())).clamp(0.0, 1.0);
    canvas.fill(Rect::new(window.x1 - 5.0, window.y0 + way, 2.0, length), Color::white(0.3));
}

pub(super) fn info(ui: &Ui) -> Layer {
    let Some(places) = ui.info_places() else { return Layer::hidden(LayerId::Info, Motion::Fade) };
    let shade = Rect { x1: places.area.x1 + SOFT, y1: ui.size.h, ..places.area };
    let mut canvas = Canvas::new(ui.scale, Rect { x1: shade.x1.min(ui.size.w), ..shade });
    canvas.shade(shade, DARK, Edge::Left, SOFT);
    let file = ui.film().is_some_and(|film| film.file().is_some());
    for (word, place, possible) in [(COPY, places.copy, true), (SHOW, places.show, file)] {
        let under = possible && ui.pointer.is_some_and(|p| place.grown(12.0, 6.0).contains(p));
        let color = match (possible, under) {
            (false, _) => OFF,
            (true, false) => VALUE,
            (true, true) => Color::white(1.0),
        };
        canvas.words(word, TEXT, Point::new(place.x0, place.middle().y), Align::Left, color);
    }
    canvas.layer(LayerId::Info, resting(ui), Motion::Fade)
}

pub(super) fn info_rows(ui: &Ui) -> Layer {
    let Some(places) = ui.info_places() else { return Layer::hidden(LayerId::InfoRows, Motion::Fade) };
    let mut canvas = Canvas::new(ui.scale, places.rows);
    // The middle of a first line of text whose top is at `y`.
    let first = |at: Point| Point::new(at.x, at.y + info::TEXT * 0.72);
    let (mut top, mut bottom) = (f32::MAX, f32::MIN);
    for line in &places.lines {
        let (y0, y1) = match line {
            Line::Title(_, at) => (at.y, at.y + info::TEXT * 1.45),
            Line::Row(.., place) => (place.y0, place.y1),
        };
        (top, bottom) = (top.min(y0), bottom.max(y1));
        // Only whole rows, because half a line looks like a fault.
        if y0 < places.rows.y0 - 1.0 || y1 > places.rows.y1 + 1.0 {
            continue;
        }
        match line {
            Line::Title(text, at) => {
                canvas.words(text, info::TEXT, first(*at), Align::Left, VALUE);
            }
            Line::Row(label, at, value, place) => {
                canvas.words(label, info::TEXT, first(*at), Align::Left, LABEL).max_width =
                    Some(place.x0 - at.x - 8.0);
                let rect = canvas.rect(*place);
                let (text, size, color) = (value.clone(), info::TEXT, VALUE);
                canvas.ops.push(Op::Block(Block { text, size, color, rect, lines: 4 }));
            }
        }
    }
    scroll_mark(&mut canvas, places.rows, bottom - top, places.rows.y0 - top);
    canvas.layer(LayerId::InfoRows, resting(ui), Motion::Fade)
}
