// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The sheet that changes the colours: one line to drag for each kind of change. It works at once and is kept.

use super::layout::{MARGIN, TEXT, share};
use super::pointer::Grab;
use super::scene::{Point, Rect};
use super::{Effect, Ui};
use crate::core::Colors;

pub(super) const RESET: &str = "元に戻す";
const ROW: f32 = 32.0;
const LINE: f32 = 200.0;
const VALUE: f32 = 52.0;
/// Between the middle of the last line and the seek bar, as on the sheet of the export.
const ABOVE_BAR: f32 = 46.0;
/// Around the middle the value sticks to zero, in shares of the line.
const STICKY: f32 = 0.02;
/// What 1 on screen stands for.
const UNIT: i32 = 10;

pub(super) struct Row {
    pub label: &'static str,
    value: fn(&mut Colors) -> &mut i32,
    /// On both sides of zero.
    most: i32,
}

pub(super) const ROWS: [Row; 5] = [
    Row { label: "明るさ", value: |c| &mut c.brightness, most: 1000 },
    Row { label: "コントラスト", value: |c| &mut c.contrast, most: 1000 },
    Row { label: "色の濃さ", value: |c| &mut c.saturation, most: 1000 },
    Row { label: "色合い", value: |c| &mut c.hue, most: 1800 },
    Row { label: "ガンマ", value: |c| &mut c.gamma, most: 1000 },
];

impl Row {
    pub fn get(&self, mut colors: Colors) -> i32 {
        *(self.value)(&mut colors)
    }

    /// `+12`, `0`, `−30`
    pub fn write(&self, colors: Colors) -> String {
        match self.get(colors) / UNIT {
            0 => "0".to_string(),
            value @ 1.. => format!("+{value}"),
            value => format!("−{}", -value),
        }
    }

    /// Where the value stands on its line, 0 to 1.
    pub fn share(&self, colors: Colors) -> f32 {
        self.get(colors) as f32 / self.most as f32 / 2.0 + 0.5
    }
}

pub(super) struct ColorPlaces {
    /// Clicks here never reach the picture.
    pub area: Rect,
    /// Left end and middle of the label, the line, and the right end of the value.
    pub rows: Vec<(Point, Rect, Point)>,
    pub reset: Rect,
}

impl Ui {
    pub(super) fn colors_places(&self) -> Option<ColorPlaces> {
        let width = |text: &str| self.measure.text_width(text, TEXT);
        let labels = ROWS.iter().map(|row| width(row.label)).fold(0.0, f32::max) + 24.0;
        let whole = labels + LINE + VALUE;
        let left = (self.size.w - MARGIN - whole).max(12.0);
        let height = (ROWS.len() + 1) as f32 * ROW;
        let bar = self.bar().seek.middle().y;
        // In a very low window the sheet covers the bar instead of losing its first rows.
        let last = (bar - ABOVE_BAR).max(height).min(self.size.h - 20.0);
        let first = last - ROWS.len() as f32 * ROW;
        let row = |index: usize| {
            let middle = first + index as f32 * ROW;
            let line = Rect::new(left + labels, middle - 1.5, LINE, 3.0);
            (Point::new(left, middle), line, Point::new(line.x1 + VALUE, middle))
        };
        let reset = width(RESET);
        Some(ColorPlaces {
            area: Rect { x0: left - 20.0, y0: first - 24.0, x1: self.size.w, y1: last + 24.0 },
            rows: (0..ROWS.len()).map(row).collect(),
            reset: Rect::centered(left + whole - reset / 2.0, last, reset, 24.0),
        })
    }

    pub(super) fn press_colors(&mut self, at: Point, out: &mut Vec<Effect>) {
        let Some(places) = self.colors_places() else { return };
        let again = self.color_pressed.take();
        if places.reset.grown(14.0, 5.0).contains(at) {
            return self.set_colors(Colors::default(), out);
        }
        let on_line = |(_, line, _): &(Point, Rect, Point)| line.grown(12.0, ROW / 2.0 - 1.5).contains(at);
        let Some(row) = places.rows.iter().position(on_line) else { return };
        if again.is_some_and(|(when, before)| before == row && self.now - when < self.double_click) {
            let mut colors = self.choices.colors;
            *(ROWS[row].value)(&mut colors) = 0;
            return self.set_colors(colors, out);
        }
        self.color_pressed = Some((self.now, row));
        self.grab = Some(Grab::Color(row));
        self.drag_color(row, at, out);
    }

    pub(super) fn drag_color(&mut self, row: usize, to: Point, out: &mut Vec<Effect>) {
        let Some(places) = self.colors_places() else { return };
        let at = share(places.rows[row].1, to.x) * 2.0 - 1.0;
        let at = if at.abs() < STICKY * 2.0 { 0.0 } else { at };
        let Row { most, value, .. } = ROWS[row];
        let mut colors = self.choices.colors;
        // Whole units, as they are shown.
        *value(&mut colors) = (at * (most / UNIT) as f32).round() as i32 * UNIT;
        self.set_colors(colors, out);
    }

    fn set_colors(&mut self, colors: Colors, out: &mut Vec<Effect>) {
        if colors != self.choices.colors {
            self.choices.colors = colors;
            out.push(Effect::SetColors(colors));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_written_with_their_sign() {
        let colors = Colors { brightness: 120, contrast: -300, hue: -1800, ..Colors::default() };
        let written = ROWS.iter().map(|row| row.write(colors)).collect::<Vec<_>>();
        assert_eq!(written, ["+12", "−30", "0", "−180", "0"]);
        assert_eq!(ROWS.iter().map(|row| row.share(colors)).collect::<Vec<_>>(), [0.56, 0.35, 0.5, 0.0, 0.5]);
    }
}
