// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The settings window: the names of the pages at the left, the rows of the open one at the right.

use super::super::pages::{ICON, PagePlaces, Pages, TEXT};
use super::captions::Style;
use super::panels::scroll_mark;
use super::*;
use crate::subtitles::{Run, Side};

const SAMPLE: &str = "字幕はこのように出ます。";
const SAMPLE_SIZE: f32 = 26.0;

/// The layers of the settings window, from back to front.
pub fn scene(ui: &Ui) -> Vec<Layer> {
    let Some(pages) = &ui.pages else {
        return [LayerId::PageNames, LayerId::PageRows, LayerId::PageFoot]
            .map(|id| Layer::hidden(id, Motion::Cut))
            .to_vec();
    };
    let rows = ui.page_rows(pages.page);
    let places = ui.page_places(pages, &rows, &*ui.measure);
    vec![names(pages, &places), page(ui, pages, &rows, &places), foot(ui, pages, &places)]
}

fn names(pages: &Pages, places: &PagePlaces) -> Layer {
    let last = places.names.last().map_or(Rect::default(), |(_, rect)| *rect);
    let mut canvas = Canvas::new(pages.scale, Rect { x0: 0.0, y0: 0.0, x1: last.x1, y1: last.y1 });
    for (page, rect) in &places.names {
        let under = pages.pointer.is_some_and(|p| rect.contains(p));
        let color = match (*page == pages.page, under) {
            (true, _) => VALUE,
            (false, true) => LABEL,
            (false, false) => OFF,
        };
        canvas.words(page.name(), TEXT, Point::new(28.0, rect.middle().y), Align::Left, color);
    }
    canvas.layer(LayerId::PageNames, 1.0, Motion::Cut)
}

fn page(ui: &Ui, pages: &Pages, rows: &[super::super::pages::Row], places: &PagePlaces) -> Layer {
    let mut canvas = Canvas::new(pages.scale, places.rows);
    let under = pages.pointer.and_then(|p| ui.page_word_at(places, p));
    let on_screen = |y: f32| y > places.rows.y0 - 40.0 && y < places.rows.y1 + 40.0;
    for (index, (row, (label, rects))) in rows.iter().zip(&places.placed).enumerate() {
        if !on_screen(label.y) {
            continue;
        }
        if row.is_head {
            if let Some(icon) = &ui.icon {
                let rect = canvas.rect(Rect::new(places.rows.x0, label.y - 20.0, ICON, ICON));
                canvas.ops.push(Op::Picture { rect, picture: icon.clone() });
            }
            canvas.words(&*row.label, 24.0, *label, Align::Left, VALUE);
        } else {
            canvas.words(&*row.label, TEXT, *label, Align::Left, if row.is_title { VALUE } else { LABEL });
        }
        if !row.hint.is_empty() {
            let x = label.x + ui.measure.text_width(&row.label, TEXT) + 12.0;
            canvas.words(&*row.hint, 13.0, Point::new(x, label.y), Align::Left, OFF);
        }
        for (place, (word, rect)) in row.words.iter().zip(rects).enumerate() {
            let under = under == Some((index, place)) && word.possible && word.press.is_some();
            let color = match (word.press.is_some(), word.chosen, under) {
                (false, true, _) => VALUE,
                (false, false, _) => LABEL,
                (true, _, _) if !word.possible => OFF,
                (true, true, true) => Color::white(1.0),
                (true, true, false) => VALUE,
                (true, false, true) => LABEL,
                (true, false, false) => OFF,
            };
            if word.press.is_none() && rect.h() > 24.0 {
                canvas.block(&*word.text, TEXT, *rect, color);
                continue;
            }
            let at = Point::new(rect.x0, rect.middle().y);
            canvas.words(&*word.text, TEXT, at, Align::Left, color).max_width = Some(rect.w() + 1.0);
        }
    }
    if let (Some((first, _)), Some((last, _))) = (places.placed.first(), places.placed.last()) {
        let height = last.y - first.y + 60.0;
        scroll_mark(&mut canvas, places.rows, height, places.rows.y0 + 21.0 - first.y);
    }
    canvas.layer(LayerId::PageRows, 1.0, Motion::Cut)
}

/// How subtitles look now, over dark and bright, or what has just happened to a key.
fn foot(ui: &Ui, pages: &Pages, places: &PagePlaces) -> Layer {
    let mut canvas = Canvas::new(pages.scale, places.foot);
    if pages.page == super::super::pages::Page::Subtitles {
        let band = Rect { x0: places.foot.x0, x1: places.foot.x1 - 28.0, ..places.foot }.grown(0.0, -14.0);
        const STEPS: usize = 48;
        for step in 0..STEPS {
            let width = band.w() / STEPS as f32;
            let level = 0.06 + 0.8 * step as f32 / (STEPS - 1) as f32;
            canvas.fill(
                Rect::new(band.x0 + step as f32 * width, band.y0, width, band.h()),
                Color::white(level),
            );
        }
        let style = Style::of(ui);
        let run = Run { text: SAMPLE.into(), ..Run::default() };
        let size = SAMPLE_SIZE * style.size.min(1.8);
        let height =
            ui.measure.caption_height(&vec![vec![run.clone()]], size, band.w(), style.font.as_deref());
        let rect = canvas.rect(Rect::new(band.x0, band.middle().y - height / 2.0, band.w(), height));
        let Style { font, color, edge, .. } = style;
        let lines = vec![vec![run]];
        canvas.ops.push(Op::Caption(Caption { lines, size, side: Side::Center, rect, font, color, edge }));
    } else if !pages.remark.is_empty() {
        let at = Point::new(places.foot.x0, places.foot.middle().y - 4.0);
        canvas.words(&*pages.remark, TEXT, at, Align::Left, VALUE).max_width = Some(places.foot.w() - 28.0);
    } else {
        return Layer::hidden(LayerId::PageFoot, Motion::Cut);
    }
    canvas.layer(LayerId::PageFoot, 1.0, Motion::Cut)
}
