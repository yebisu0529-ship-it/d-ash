// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Where things are. Drawing and hit testing use the same places.

use super::export::Row;
use super::scene::{Measure, Point, Rect, Size, Span};
use super::words;
use crate::time::SECOND;

pub const MARGIN: f32 = 24.0;
/// Text of the control bar.
pub const TEXT: f32 = 15.0;
pub const TOAST_TEXT: f32 = 17.0;
/// From the middle of a line of text to its baseline: half the height of the digits.
pub const MIDDLE_TO_BASELINE: f32 = 0.375;
pub const LINE: f32 = 3.0;

const ICON: f32 = 20.0;
/// Between two icons that stand side by side.
const ICON_GAP: f32 = 18.0;
const VOLUME_WIDTH: f32 = 72.0;
/// Middle of the row of controls and of the seek bar, above the bottom edge.
const ROW: f32 = 36.0;
const SEEK: f32 = 72.0;

/// Widths that never change, measured once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Widths {
    smooth: f32,
    upscale: f32,
    neural: f32,
    compare: f32,
    digit: f32,
    colon: f32,
    slash: f32,
}

impl Widths {
    pub fn measured(measure: &dyn Measure) -> Widths {
        let width = |text| measure.text_width(text, TEXT);
        Widths {
            smooth: width(words::SMOOTH),
            upscale: width(words::UPSCALE),
            neural: width(words::NEURAL),
            compare: width(words::COMPARE),
            digit: width("0"),
            colon: width(":"),
            slash: width(" / "),
        }
    }

    /// Width of the position text in a video of this length.
    fn clock(&self, duration_ns: i64) -> f32 {
        let minutes_digits = if duration_ns >= 600 * SECOND { 2.0 } else { 1.0 };
        let (digits, colons) =
            if duration_ns >= 3600 * SECOND { (5.0, 2.0) } else { (minutes_digits + 2.0, 1.0) };
        2.0 * (digits * self.digit + colons * self.colon) + self.slash
    }
}

/// The control bar. A narrow window has no room for everything, and what is missing there is in the menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// A pointer resting here keeps the bar visible, and clicks here never reach the picture.
    pub area: Rect,
    /// The whole line at its normal thickness.
    pub seek: Rect,
    pub seek_hit: Rect,
    /// Also missing when there is nothing to go to.
    pub previous: Option<Rect>,
    pub play: Rect,
    pub next: Option<Rect>,
    /// Left end of the baseline.
    pub clock: Point,
    /// 補間, 超解像, DLSS 5, 比較.
    pub words: Option<[Rect; 4]>,
    pub export: Option<Rect>,
    pub list: Option<Rect>,
    pub speaker: Rect,
    /// The line at its normal thickness.
    pub volume: Option<Rect>,
    /// The three dots.
    pub menu: Rect,
    pub fullscreen: Rect,
}

/// What stands on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shown {
    words: bool,
    volume: bool,
    export: bool,
    steps: bool,
    list: bool,
}

impl Bar {
    /// `steps`: there is something to go to with the previous and next buttons.
    pub fn new(size: Size, widths: &Widths, duration_ns: i64, steps: bool) -> Bar {
        let all = Shown { words: true, volume: true, export: true, steps, list: true };
        let without_words = Shown { words: false, ..all };
        let without_volume = Shown { volume: false, ..without_words };
        let without_export = Shown { export: false, ..without_volume };
        let without_steps = Shown { steps: false, ..without_export };
        let least = Shown { list: false, ..without_steps };
        let attempts = [all, without_words, without_volume, without_export, without_steps];
        let fitting =
            attempts.into_iter().find_map(|shown| Bar::with(size, widths, duration_ns, shown, true));
        fitting
            .or_else(|| Bar::with(size, widths, duration_ns, least, false))
            .expect("the least always counts")
    }

    /// The bar with these parts, or nothing when they do not fit and have to.
    fn with(size: Size, widths: &Widths, duration_ns: i64, shown: Shown, must_fit: bool) -> Option<Bar> {
        let (w, h) = (size.w, size.h);
        let row = h - ROW;
        let seek = Rect::centered(w / 2.0, h - SEEK, (w - 2.0 * MARGIN).max(1.0), LINE);
        let icon = |x: f32| Rect::centered(x + ICON / 2.0, row, ICON, ICON);

        let mut x = MARGIN;
        let mut from_left = |there: bool| {
            there.then(|| {
                let place = icon(x);
                x = place.x1 + ICON_GAP;
                place
            })
        };
        let previous = from_left(shown.steps);
        let play = from_left(true)?;
        let next = from_left(shown.steps);
        let clock = Point::new(x, row + TEXT * MIDDLE_TO_BASELINE);
        let free_from = clock.x + widths.clock(duration_ns) + MARGIN;

        let mut x = w - MARGIN;
        let mut from_right = |there: bool| {
            there.then(|| {
                let place = icon(x - ICON);
                x = place.x0 - ICON_GAP;
                place
            })
        };
        let fullscreen = from_right(true)?;
        let menu = from_right(true)?;
        let volume = shown.volume.then(|| {
            x -= VOLUME_WIDTH;
            Rect::centered(x + VOLUME_WIDTH / 2.0, row, VOLUME_WIDTH, LINE)
        });
        if volume.is_some() {
            x -= 10.0;
        }
        let mut from_right = |there: bool| {
            there.then(|| {
                let place = icon(x - ICON);
                x = place.x0 - ICON_GAP;
                place
            })
        };
        let speaker = from_right(true)?;
        let list = from_right(shown.list);
        let export = from_right(shown.export);
        let mut left_end = x + ICON_GAP;
        let words = shown.words.then(|| {
            let mut x = left_end - 26.0 + 22.0;
            let mut words = [widths.compare, widths.neural, widths.upscale, widths.smooth].map(|width| {
                x -= width + 22.0;
                Rect::new(x, row - 12.0, width, 24.0)
            });
            words.reverse();
            words
        });
        if let Some(words) = words {
            left_end = words[0].x0;
        }
        (!must_fit || left_end >= free_from).then_some(Bar {
            area: Rect { x0: 0.0, y0: seek.y0 - 20.0, x1: w, y1: h },
            seek,
            seek_hit: Rect::centered(w / 2.0, h - SEEK, seek.w(), 24.0),
            previous,
            play,
            next,
            clock,
            words,
            export,
            list,
            speaker,
            volume,
            menu,
            fullscreen,
        })
    }

    /// Share of the seek bar left of `x`.
    pub fn seek_share(&self, x: f32) -> f32 {
        share(self.seek, x)
    }
}

/// How far along a horizontal line `x` is, 0 to 1.
pub fn share(line: Rect, x: f32) -> f32 {
    ((x - line.x0) / line.w().max(1.0)).clamp(0.0, 1.0)
}

/// The area around a word that also reacts.
pub fn reach(control: Rect) -> Rect {
    control.grown(10.0, 10.0)
}

/// The same for icons that stand side by side: neighbours must not share any place.
pub fn near_icon(icon: Rect) -> Rect {
    icon.grown(9.0, 10.0)
}

pub fn spans_width(spans: &[Span], size: f32, measure: &dyn Measure) -> f32 {
    let text: String = spans.iter().map(|span| span.text.as_str()).collect();
    measure.text_width(&text, size)
}

/// One line at the top that ends a margin before `right`.
pub fn top_right(right: f32, width: f32) -> Rect {
    Rect::new(right - MARGIN - width, MARGIN, width, 18.0)
}

const SHEET_ROW: f32 = 30.0;
/// Between the middle of the last line of the sheet and the seek bar.
const SHEET_ABOVE: f32 = 46.0;
/// Between the choices and the word that starts the work.
const ACTION_GAP: f32 = 10.0;
const WORD_GAP: f32 = 26.0;
/// Between a word and its detail.
pub const DETAIL_GAP: f32 = 8.0;

/// The sheet of the export: rows of choices with one label each, and a last line with the word that starts or
/// stops the work. It stands at the right above the bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// Clicks here never reach the picture.
    pub area: Rect,
    /// Left end of the label and the words after it, for every row.
    pub rows: Vec<(Point, Vec<Rect>)>,
    /// Left end of the text beside the action.
    pub line: Point,
    pub action: Rect,
}

impl Sheet {
    pub fn new(size: Size, rows: &[Row], line: &[Span], action: &str, measure: &dyn Measure) -> Sheet {
        let text = |text: &str| measure.text_width(text, TEXT);
        let labels = rows.iter().map(|row| text(row.label)).fold(0.0, f32::max) + 28.0;
        let words = |row: &Row| -> Vec<f32> {
            let detail = |detail: &str| if detail.is_empty() { 0.0 } else { DETAIL_GAP + text(detail) };
            row.words.iter().map(|word| text(word.text) + detail(&word.detail)).collect()
        };
        let row_width = |row: &Row| {
            let words = words(row);
            labels + words.iter().sum::<f32>() + WORD_GAP * (words.len() as f32 - 1.0)
        };
        let action_width = text(action);
        let last_width = spans_width(line, TEXT, measure) + 40.0 + action_width;
        let width = rows.iter().map(row_width).fold(last_width, f32::max);
        let left = (size.w - MARGIN - width).max(8.0);

        let gap = if rows.is_empty() { 0.0 } else { ACTION_GAP };
        let height = rows.len() as f32 * SHEET_ROW + gap;
        // In a very low window the sheet covers the bar instead of losing its first rows.
        let last = (size.h - SEEK - SHEET_ABOVE).max(height + 24.0).min(size.h - 20.0);
        let middle = |index: usize| last - height + index as f32 * SHEET_ROW;
        let place = |index: usize, row: &Row| {
            let mut x = left + labels;
            let words = words(row).into_iter().map(|width| {
                let word = Rect::centered(x + width / 2.0, middle(index), width, 24.0);
                x += width + WORD_GAP;
                word
            });
            (Point::new(left, middle(index) + TEXT * MIDDLE_TO_BASELINE), words.collect())
        };
        let right = size.w - MARGIN;
        Sheet {
            area: Rect { x0: left - 20.0, y0: last - height - 24.0, x1: size.w, y1: last + 24.0 },
            rows: rows.iter().enumerate().map(|(index, row)| place(index, row)).collect(),
            line: Point::new(left, last + TEXT * MIDDLE_TO_BASELINE),
            action: Rect::centered(right - action_width / 2.0, last, action_width, 24.0),
        }
    }

    pub fn action_reach(&self) -> Rect {
        self.action.grown(16.0, 6.0)
    }

    /// Row and place in the row of the word under the pointer.
    pub fn word_at(&self, at: Point) -> Option<(usize, usize)> {
        self.rows.iter().enumerate().find_map(|(row, (_, words))| {
            let near = |word: &Rect| word.grown(WORD_GAP / 2.0, (SHEET_ROW - 24.0) / 2.0).contains(at);
            words.iter().position(near).map(|word| (row, word))
        })
    }
}

pub const RECENT_ROW: f32 = 38.0;
pub const EMPTY_TITLE_SIZE: f32 = 24.0;
pub const EMPTY_HINT_SIZE: f32 = 15.0;
/// The title with its margins.
const LEAST_WIDTH: f32 = 340.0;

/// The empty window: title, hint, and rows of recent files as one block, a little above the middle.
#[derive(Clone, Debug, PartialEq)]
pub struct Empty {
    pub title: Point,
    pub hint: Point,
    pub rows: Vec<Rect>,
}

impl Empty {
    /// `widths` are the widths the rows need. `None` when the room is too narrow for a title.
    pub fn new(size: Size, widths: &[f32]) -> Option<Empty> {
        if size.w < LEAST_WIDTH {
            return None;
        }
        let rows_height = if widths.is_empty() { 0.0 } else { 44.0 + widths.len() as f32 * RECENT_ROW };
        let top = ((size.h - 62.0 - rows_height) * 0.46).max(MARGIN);
        let x = size.w / 2.0;
        let widest = widths.iter().copied().fold(0.0, f32::max);
        let column = widest.clamp(280.0, 600.0).min(size.w - 2.0 * MARGIN);
        let row = |index: usize| {
            Rect::new(x - column / 2.0, top + 62.0 + 44.0 + index as f32 * RECENT_ROW, column, RECENT_ROW)
        };
        Some(Empty {
            title: Point::new(x, top + EMPTY_TITLE_SIZE * 0.88),
            hint: Point::new(x, top + 57.0),
            rows: (0..widths.len()).map(row).filter(|row| row.y1 <= size.h - 8.0).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::scene::RoughMeasure;
    use super::*;

    fn bar(w: f32, duration: i64, steps: bool) -> Bar {
        Bar::new(Size { w, h: 900.0 }, &Widths::measured(&RoughMeasure), duration * SECOND, steps)
    }

    #[test]
    fn controls_do_not_overlap_at_any_width() {
        for (duration, steps) in [(10, true), (700, false), (9000, true)] {
            // From the smallest window on.
            for w in (426..2600).step_by(7) {
                let bar = bar(w as f32, duration, steps);
                let clock_end = bar.clock.x + Widths::measured(&RoughMeasure).clock(duration * SECOND);
                let mut row: Vec<Rect> = bar.previous.into_iter().chain([bar.play]).chain(bar.next).collect();
                row.push(Rect { x1: clock_end, ..Rect::new(bar.clock.x, 0.0, 0.0, 0.0) });
                row.extend(bar.words.into_iter().flatten());
                row.extend(bar.export);
                row.extend(bar.list);
                row.push(bar.speaker);
                row.extend(bar.volume);
                row.extend([bar.menu, bar.fullscreen]);
                for pair in row.windows(2) {
                    assert!(pair[0].x1 + 8.0 <= pair[1].x0, "{w} wide: {pair:?}");
                }
            }
        }
    }

    #[test]
    fn a_usual_window_has_every_control() {
        let bar = bar(1060.0, 9000, true);
        assert!(bar.words.is_some() && bar.volume.is_some() && bar.export.is_some() && bar.list.is_some());
        assert!(bar.previous.is_some() && bar.next.is_some());
        assert_eq!((bar.seek.x0, bar.seek.x1), (24.0, 1036.0));
        assert_eq!(bar.seek_hit.h(), 24.0);
    }

    #[test]
    fn a_narrow_window_loses_the_words_first_and_the_list_last() {
        let left = |bar: Bar| {
            let there = [bar.words.is_some(), bar.volume.is_some(), bar.export.is_some()];
            [&there[..], &[bar.previous.is_some(), bar.list.is_some()]]
                .concat()
                .iter()
                .filter(|t| **t)
                .count()
        };
        let mut seen = Vec::new();
        for w in (320..1200).rev() {
            let bar = bar(w as f32, 9000, true);
            assert!(bar.list.is_some() || bar.previous.is_none());
            assert!(bar.previous.is_some() || bar.export.is_none());
            assert!(bar.export.is_some() || bar.volume.is_none());
            assert!(bar.volume.is_some() || bar.words.is_none());
            seen.push(left(bar));
        }
        seen.dedup();
        assert_eq!(seen, [5, 4, 3, 2, 1, 0]);
    }

    #[test]
    fn without_anything_to_go_to_the_buttons_for_it_are_missing() {
        let bar = bar(1060.0, 100, false);
        assert!(bar.previous.is_none() && bar.next.is_none());
        assert_eq!(bar.play.x0, MARGIN);
    }
}
