// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Going to a time that is typed: `90`, `1:30`, `1:02:03.5`, or `f` and the number of a picture.

use super::layout::{MARGIN, TEXT};
use super::scene::{Measure, Point, Rect};
use super::{Bar, Effect, Ui, words};
use crate::time::SECOND;

/// Digits of a number, so that every time is one that exists.
const DIGITS: usize = 6;
const PICTURE_DIGITS: usize = 9;
pub(super) const TYPED_TEXT: f32 = 19.0;
/// Between the middle of the line and the seek bar.
const ABOVE_BAR: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Time(i64),
    Picture(i64),
}

/// What is typed so far. Nothing can get in that is neither a time nor the beginning of one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Typing {
    text: String,
}

fn read(text: &str) -> Option<Target> {
    if let Some(number) = text.strip_prefix(['f', '#']) {
        return number.parse().ok().map(Target::Picture);
    }
    let mut ns = 0i64;
    for part in text.split(':') {
        let (whole, fraction) = part.split_once('.').unwrap_or((part, ""));
        let seconds: i64 = if whole.is_empty() && !fraction.is_empty() { 0 } else { whole.parse().ok()? };
        let fraction = format!("{fraction:0<9}").parse::<i64>().ok()?;
        ns = ns.checked_mul(60)?.checked_add(seconds.checked_mul(SECOND)?)?.checked_add(fraction)?;
    }
    Some(Target::Time(ns))
}

/// Whether more characters could make a time or a picture of this.
fn could_be(text: &str) -> bool {
    let digits = |part: &str, most: usize| part.len() <= most && part.chars().all(|c| c.is_ascii_digit());
    if let Some(number) = text.strip_prefix(['f', '#']) {
        return digits(number, PICTURE_DIGITS);
    }
    let (time, fraction) = text.split_once('.').unwrap_or((text, ""));
    let parts: Vec<&str> = time.split(':').collect();
    // Only the last part may still be empty.
    let begun = parts[..parts.len() - 1].iter().all(|part| !part.is_empty());
    parts.len() <= 3 && begun && parts.iter().all(|part| digits(part, DIGITS)) && digits(fraction, 3)
}

impl Typing {
    pub fn text(&self) -> &str {
        &self.text
    }

    fn push(&mut self, c: char) {
        // What a Japanese input method would make of the same keys counts as well.
        let c = match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '：' => ':',
            '．' | '。' => '.',
            'F' | 'ｆ' => 'f',
            c => c,
        };
        let longer = format!("{}{c}", self.text);
        if could_be(&longer) {
            self.text = longer;
        }
    }

    /// The moment of the film that is meant, in one with so many pictures per 1000 seconds.
    fn target(&self, source_mhz: u32) -> Option<i64> {
        match read(&self.text)? {
            Target::Time(ns) => Some(ns),
            Target::Picture(number) if source_mhz > 0 => {
                i64::try_from(number as i128 * 1_000_000_000_000 / source_mhz as i128).ok()
            }
            Target::Picture(_) => None,
        }
    }
}

/// The line above the bar.
pub(super) struct TypingPlaces {
    /// Clicks here never reach the picture.
    pub area: Rect,
    /// Left end and baseline of the label, of what is typed, and of what it means.
    pub label: Point,
    pub typed: Point,
    pub meaning: Point,
    pub caret: Rect,
}

impl Ui {
    /// Open the line, or close it.
    pub(super) fn toggle_typing(&mut self) {
        self.typing = match self.typing {
            None if self.is_open() && self.can_jump() => Some(Typing::default()),
            _ => None,
        };
    }

    pub(super) fn typed(&mut self, c: char) {
        if let Some(typing) = &mut self.typing {
            typing.push(c);
        }
    }

    pub(super) fn erase(&mut self) {
        if let Some(typing) = &mut self.typing {
            typing.text.pop();
        }
    }

    /// Go where the line says. An empty one only closes.
    pub(super) fn go_to_typed(&mut self, out: &mut Vec<Effect>) {
        let Some(typing) = self.typing.take() else { return };
        if let Some(to_ns) = typing.target(self.core.source_mhz) {
            self.jump(to_ns, out);
        }
    }

    /// `→ 0:01:30.000   2,158コマ目`
    pub(super) fn typed_meaning(&self) -> String {
        let target = self.typing.as_ref().and_then(|typing| typing.target(self.core.source_mhz));
        target.map_or(String::new(), |ns| words::typed_time(ns, self.core.source_mhz))
    }

    pub(super) fn typing_places(&self, bar: &Bar, measure: &dyn Measure) -> Option<TypingPlaces> {
        let typing = self.typing.as_ref()?;
        let middle = bar.seek.middle().y - ABOVE_BAR;
        let baseline = |size: f32| middle + size * super::layout::MIDDLE_TO_BASELINE;
        let label = Point::new(MARGIN, baseline(TEXT));
        let typed = Point::new(MARGIN + measure.text_width(words::TIME, TEXT) + 16.0, baseline(TYPED_TEXT));
        let end = typed.x + measure.text_width(typing.text(), TYPED_TEXT);
        let caret = Rect::new(end + 2.0, middle - 11.0, 1.5, 22.0);
        let meaning = Point::new(caret.x1 + 18.0, label.y);
        let width = measure.text_width(&self.typed_meaning(), TEXT);
        let area = Rect { x0: 0.0, y0: middle - 24.0, x1: meaning.x + width + 40.0, y1: bar.area.y0 };
        Some(TypingPlaces { area, label, typed, meaning, caret })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What stands there after typing, and the moment it means in seconds.
    fn typed(keys: &str) -> (String, Option<f64>) {
        let mut typing = Typing::default();
        keys.chars().for_each(|c| typing.push(c));
        let target = typing.target(24_000).map(|ns| ns as f64 / 1e9);
        (typing.text, target)
    }

    #[test]
    fn times_and_pictures() {
        for (keys, seconds) in [
            ("90", 90.0),
            ("1:30", 90.0),
            ("1:02:03.5", 3723.5),
            ("0.25", 0.25),
            (".5", 0.5),
            ("2:", f64::NAN),
            ("f48", 2.0),
            ("#24", 1.0),
            ("１：３０", 90.0),
        ] {
            let target = typed(keys).1;
            assert!(target == Some(seconds) || target.is_none() && seconds.is_nan(), "{keys}: {target:?}");
        }
    }

    #[test]
    fn nonsense_is_not_taken() {
        for (keys, stays) in [
            ("abc", ""),
            ("1x2", "12"),
            (":5", "5"),
            ("1::2", "1:2"),
            ("1:2:3:4", "1:2:34"),
            ("1.5.5", "1.55"),
            ("1.5:3", "1.53"),
            ("1.23456", "1.234"),
            ("f1:2", "f12"),
            ("1f", "1"),
            ("99999999999999", "999999"),
            ("f99999999999999", "f999999999"),
        ] {
            assert_eq!(typed(keys).0, stays, "{keys}");
        }
        assert_eq!(typed("").1, None);
        assert!(typed("999999:999999:999999").1.is_some_and(|seconds| seconds > 1e9), "no overflow");
    }
}
