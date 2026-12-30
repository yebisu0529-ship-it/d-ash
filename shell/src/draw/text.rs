// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Text through DirectWrite: the font, digits of equal width, line breaks, and glyph outlines.

use crate::subtitles::{Lines, Side};
use crate::ui::scene::Measure;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Graphics::Direct2D::Common::D2D1_FILL_MODE_WINDING;
use windows::Win32::Graphics::Direct2D::{ID2D1Factory1, ID2D1Geometry, ID2D1PathGeometry};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, IUnknown, Interface, Ref, Result, implement, w};
use windows_numerics::Matrix3x2;

/// Whoever does not have it sees the interface in the other one.
pub const PREFERRED: &str = "LINE Seed JP";
const FALLBACK: &str = "Yu Gothic UI";
const NO_LIMIT: f32 = 100_000.0;
/// Distance between subtitle baselines, in font sizes.
const CAPTION_LINE: f32 = 1.28;
const PARAGRAPH_LINE: f32 = 1.65;
const BLOCK_LINE: f32 = 1.45;

/// LINE Seed JP has no tabular figures, so every digit gets the space of an average one.
struct Digits {
    /// Space to add on both sides of each digit.
    padding: [f32; 10],
}

/// Family, size, and weight.
type FormatKey = (Option<String>, u32, i32);

pub struct Type {
    factory: IDWriteFactory,
    family: HSTRING,
    formats: RefCell<HashMap<FormatKey, IDWriteTextFormat>>,
    digits: RefCell<HashMap<u32, Digits>>,
    widths: RefCell<HashMap<(u32, String), f32>>,
}

fn range(start: usize, length: usize) -> DWRITE_TEXT_RANGE {
    DWRITE_TEXT_RANGE { startPosition: start as u32, length: length as u32 }
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn metrics(layout: &IDWriteTextLayout) -> Result<DWRITE_TEXT_METRICS> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics)? };
    Ok(metrics)
}

/// Distance from the top of the layout to its first baseline.
pub fn baseline(layout: &IDWriteTextLayout) -> Result<f32> {
    let mut lines = [DWRITE_LINE_METRICS::default(); 32];
    let mut count = 0;
    unsafe { layout.GetLineMetrics(Some(&mut lines), &mut count)? };
    Ok(lines[0].baseline)
}

impl Type {
    pub fn new() -> Result<Type> {
        Type::preferring(PREFERRED)
    }

    pub fn preferring(family: &str) -> Result<Type> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = None;
            factory.GetSystemFontCollection(&mut fonts, false)?;
            let (mut index, mut exists) = (0, BOOL(0));
            if let Some(fonts) = fonts {
                fonts.FindFamilyName(&HSTRING::from(family), &mut index, &mut exists)?;
            }
            Ok(Type {
                factory,
                family: HSTRING::from(if exists.as_bool() { family } else { FALLBACK }),
                formats: RefCell::default(),
                digits: RefCell::default(),
                widths: RefCell::default(),
            })
        }
    }

    /// Families that can write Japanese, by their Japanese names.
    pub fn japanese_families(&self) -> Result<Vec<String>> {
        const KANA: u32 = 'あ' as u32;
        let mut fonts = None;
        unsafe { self.factory.GetSystemFontCollection(&mut fonts, false)? };
        let Some(fonts) = fonts else { return Ok(Vec::new()) };
        let family = |index: u32| -> Option<String> {
            unsafe {
                let family = fonts.GetFontFamily(index).ok()?;
                let normal =
                    (DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL);
                let font = family.GetFirstMatchingFont(normal.0, normal.1, normal.2).ok()?;
                if !font.HasCharacter(KANA).ok()?.as_bool() {
                    return None;
                }
                let names = family.GetFamilyNames().ok()?;
                let (mut at, mut exists) = (0, BOOL(0));
                names.FindLocaleName(w!("ja-jp"), &mut at, &mut exists).ok()?;
                let at = if exists.as_bool() { at } else { 0 };
                let mut name = vec![0u16; names.GetStringLength(at).ok()? as usize + 1];
                names.GetString(at, &mut name).ok()?;
                name.pop();
                Some(String::from_utf16_lossy(&name))
            }
        };
        let mut families: Vec<String> =
            (0..unsafe { fonts.GetFontFamilyCount() }).filter_map(family).collect();
        // Names that begin with @ are for vertical text.
        families.retain(|name| !name.starts_with('@'));
        families.sort();
        families.dedup();
        Ok(families)
    }

    fn format(&self, size: f32, weight: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
        self.format_of(None, size, weight)
    }

    /// A family that is not there is replaced by one that is.
    fn format_of(
        &self,
        family: Option<&str>,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
    ) -> Result<IDWriteTextFormat> {
        let key = (family.map(str::to_string), size.to_bits(), weight.0);
        if let Some(format) = self.formats.borrow().get(&key) {
            return Ok(format.clone());
        }
        let family = family.map_or_else(|| self.family.clone(), HSTRING::from);
        let format = unsafe {
            self.factory.CreateTextFormat(
                &family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("ja-jp"),
            )?
        };
        self.formats.borrow_mut().insert(key, format.clone());
        Ok(format)
    }

    fn padding(&self, size: f32, digit: usize) -> Result<f32> {
        if let Some(digits) = self.digits.borrow().get(&size.to_bits()) {
            return Ok(digits.padding[digit]);
        }
        let format = self.format(size, DWRITE_FONT_WEIGHT_NORMAL)?;
        let mut widths = [0.0f32; 10];
        for (digit, width) in widths.iter_mut().enumerate() {
            let text = [b'0' as u16 + digit as u16];
            let layout = unsafe { self.factory.CreateTextLayout(&text, &format, NO_LIMIT, NO_LIMIT)? };
            *width = metrics(&layout)?.width;
        }
        // The 1 is much narrower than the others and would pull the average down.
        let cell =
            widths.iter().enumerate().filter(|(digit, _)| *digit != 1).map(|(_, w)| w).sum::<f32>() / 9.0;
        let digits = Digits { padding: widths.map(|width| (cell - width) / 2.0) };
        let padding = digits.padding[digit];
        self.digits.borrow_mut().insert(size.to_bits(), digits);
        Ok(padding)
    }

    /// One line. Text wider than `max_width` ends in an ellipsis.
    pub fn line(&self, text: &str, size: f32, max_width: Option<f32>) -> Result<IDWriteTextLayout> {
        let text = utf16(text);
        let format = self.format(size, DWRITE_FONT_WEIGHT_NORMAL)?;
        unsafe {
            let layout =
                self.factory.CreateTextLayout(&text, &format, max_width.unwrap_or(NO_LIMIT), NO_LIMIT)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if max_width.is_some() {
                let sign = self.factory.CreateEllipsisTrimmingSign(&format)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                layout.SetTrimming(&trimming, &sign)?;
            }
            let spacing: IDWriteTextLayout1 = layout.cast()?;
            for (index, unit) in text.iter().enumerate() {
                if (b'0' as u16..=b'9' as u16).contains(unit) {
                    let padding = self.padding(size, (unit - b'0' as u16) as usize)?;
                    spacing.SetCharacterSpacing(padding, padding, 0.0, range(index, 1))?;
                }
            }
            Ok(layout)
        }
    }

    /// Centered text over several lines.
    pub fn paragraph(&self, text: &str, size: f32, width: f32) -> Result<IDWriteTextLayout> {
        let format = self.format(size, DWRITE_FONT_WEIGHT_NORMAL)?;
        let text = utf16(&break_lines(text, width, |phrase| self.text_width(phrase, size)));
        unsafe {
            let layout = self.factory.CreateTextLayout(&text, &format, width, NO_LIMIT)?;
            layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * PARAGRAPH_LINE, size * 1.2)?;
            Ok(layout)
        }
    }

    /// Text from the left over at most so many lines.
    pub fn block(&self, text: &str, size: f32, width: f32, lines: u32) -> Result<IDWriteTextLayout> {
        let format = self.format(size, DWRITE_FONT_WEIGHT_NORMAL)?;
        let line = size * BLOCK_LINE;
        unsafe {
            // A little less than the last line, so that the next one does not count as fitting.
            let height = line * lines as f32 + line * 0.5;
            let layout = self.factory.CreateTextLayout(&utf16(text), &format, width, height)?;
            // Paths and addresses have no blanks to break at.
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, size * 1.1)?;
            let trimming =
                DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            layout.SetTrimming(&trimming, &self.factory.CreateEllipsisTrimmingSign(&format)?)?;
            Ok(layout)
        }
    }

    pub fn caption(
        &self,
        lines: &Lines,
        size: f32,
        width: f32,
        side: Side,
        font: Option<&str>,
    ) -> Result<IDWriteTextLayout> {
        let format = self.format_of(font, size, DWRITE_FONT_WEIGHT_BOLD)?;
        let mut text = Vec::new();
        let mut styles = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                text.push(b'\n' as u16);
            }
            for run in line {
                let units = utf16(&run.text);
                styles.push((range(text.len(), units.len()), run));
                text.extend(units);
            }
        }
        unsafe {
            let layout = self.factory.CreateTextLayout(&text, &format, width, NO_LIMIT)?;
            layout.SetTextAlignment(match side {
                Side::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Side::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Side::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * CAPTION_LINE, size)?;
            for (range, run) in styles {
                if run.italic {
                    layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range)?;
                }
                if run.bold {
                    layout.SetFontWeight(DWRITE_FONT_WEIGHT_EXTRA_BOLD, range)?;
                }
            }
            Ok(layout)
        }
    }

    /// The shapes of all glyphs in a layout, which stands with its top left corner at the origin.
    pub fn outlines(
        &self,
        factory: &ID2D1Factory1,
        layout: &IDWriteTextLayout,
    ) -> Result<Vec<ID2D1Geometry>> {
        let collector = OutlineCollector { factory: factory.clone(), found: RefCell::default() };
        let collector: windows::core::ComObject<OutlineCollector> = collector.into();
        let renderer: IDWriteTextRenderer = collector.to_interface();
        unsafe { layout.Draw(None, &renderer, 0.0, 0.0)? };
        Ok(collector.found.take())
    }
}

/// Japanese text may break anywhere, but it reads better in whole phrases: after 、 and 。 and, where that
/// is not enough, at spaces. A phrase that is still too long is left to DirectWrite.
fn break_lines(text: &str, width: f32, width_of: impl Fn(&str) -> f32) -> String {
    let phrases = |fine: bool| -> Vec<(&str, f32)> {
        let ends = |c: char| matches!(c, '、' | '。') || fine && c == ' ';
        text.split_inclusive(ends).map(|phrase| (phrase, width_of(phrase))).collect()
    };
    let (coarse, fine) = (balanced(&phrases(false), width), balanced(&phrases(true), width));
    let fits = coarse.iter().all(|line| width_of(line) <= width) && coarse.len() <= fine.len();
    if fits { coarse } else { fine }.join("\n")
}

/// As few lines as fit into `width`, with the longest one as short as possible.
fn balanced(phrases: &[(&str, f32)], width: f32) -> Vec<String> {
    let lines_within = |limit: f32| {
        let mut lines = vec![(String::new(), 0.0)];
        for (phrase, phrase_width) in phrases {
            let line = lines.last_mut().expect("starts with one line");
            if line.1 > 0.0 && line.1 + phrase_width > limit {
                lines.push((phrase.to_string(), *phrase_width));
            } else {
                line.0.push_str(phrase);
                line.1 += phrase_width;
            }
        }
        lines
    };
    let count = lines_within(width).len();
    let (mut narrow, mut wide) = (0.0, width);
    while wide - narrow > 1.0 {
        let middle = (narrow + wide) / 2.0;
        if lines_within(middle).len() > count { narrow = middle } else { wide = middle }
    }
    lines_within(wide).into_iter().map(|(line, _)| line.trim_end().to_string()).collect()
}

impl Measure for Type {
    fn text_width(&self, text: &str, size: f32) -> f32 {
        let key = (size.to_bits(), text.to_string());
        if let Some(width) = self.widths.borrow().get(&key) {
            return *width;
        }
        let layout = self.line(text, size, None).and_then(|layout| metrics(&layout));
        let width = layout.map_or(0.0, |metrics| metrics.widthIncludingTrailingWhitespace);
        let mut widths = self.widths.borrow_mut();
        if widths.len() > 1000 {
            widths.clear();
        }
        widths.insert(key, width);
        width
    }

    fn paragraph_height(&self, text: &str, size: f32, width: f32) -> f32 {
        let layout = self.paragraph(text, size, width).and_then(|layout| metrics(&layout));
        layout.map_or(size, |metrics| metrics.height)
    }

    fn block_height(&self, text: &str, size: f32, width: f32, lines: u32) -> f32 {
        let layout = self.block(text, size, width, u32::MAX / 1024).and_then(|layout| metrics(&layout));
        layout.map_or(1, |metrics| metrics.lineCount).clamp(1, lines) as f32 * size * BLOCK_LINE
    }

    fn caption_height(&self, lines: &Lines, size: f32, width: f32, font: Option<&str>) -> f32 {
        let layout = self.caption(lines, size, width, Side::Center, font).and_then(|layout| metrics(&layout));
        layout.map_or(size, |metrics| metrics.height)
    }
}

/// DirectWrite hands over every run of glyphs, with fallback fonts and slanting already applied.
#[implement(IDWriteTextRenderer)]
struct OutlineCollector {
    factory: ID2D1Factory1,
    found: RefCell<Vec<ID2D1Geometry>>,
}

impl IDWritePixelSnapping_Impl for OutlineCollector_Impl {
    fn IsPixelSnappingDisabled(&self, _context: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }

    fn GetCurrentTransform(&self, _context: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe { *transform = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }

    fn GetPixelsPerDip(&self, _context: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for OutlineCollector_Impl {
    fn DrawGlyphRun(
        &self,
        _context: *const c_void,
        x: f32,
        y: f32,
        _mode: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _description: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _effect: Ref<IUnknown>,
    ) -> Result<()> {
        unsafe {
            let run = &*run;
            let Some(face) = run.fontFace.as_ref() else { return Ok(()) };
            let path: ID2D1PathGeometry = self.factory.CreatePathGeometry()?.cast()?;
            let sink = path.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            face.GetGlyphRunOutline(
                run.fontEmSize,
                run.glyphIndices,
                (!run.glyphAdvances.is_null()).then_some(run.glyphAdvances),
                (!run.glyphOffsets.is_null()).then_some(run.glyphOffsets),
                run.glyphCount,
                run.isSideways.as_bool(),
                run.bidiLevel % 2 == 1,
                &sink,
            )?;
            sink.Close()?;
            let place = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: x, M32: y };
            let placed = self.factory.CreateTransformedGeometry(&path, &place)?;
            self.found.borrow_mut().push(placed.cast()?);
            Ok(())
        }
    }

    fn DrawUnderline(
        &self,
        _context: *const c_void,
        _x: f32,
        _y: f32,
        _underline: *const DWRITE_UNDERLINE,
        _effect: Ref<IUnknown>,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn DrawStrikethrough(
        &self,
        _context: *const c_void,
        _x: f32,
        _y: f32,
        _strikethrough: *const DWRITE_STRIKETHROUGH,
        _effect: Ref<IUnknown>,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn DrawInlineObject(
        &self,
        _context: *const c_void,
        _x: f32,
        _y: f32,
        _object: Ref<IDWriteInlineObject>,
        _sideways: BOOL,
        _right_to_left: BOOL,
        _effect: Ref<IUnknown>,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn broken(text: &str, width: f32) -> String {
        break_lines(text, width, |phrase| phrase.chars().count() as f32)
    }

    #[test]
    fn lines_break_between_phrases_and_are_balanced() {
        assert_eq!(
            broken("夏.mkv を開けないので、確かめてください。", 30.0),
            "夏.mkv を開けないので、確かめてください。"
        );
        assert_eq!(
            broken("夏.mkv を開けないので、確かめてください。", 14.0),
            "夏.mkv を開けないので、\n確かめてください。"
        );
        assert_eq!(
            broken("a.dll が無いので、b.exe と同じ所に置いて。", 17.0),
            "a.dll が無いので、\nb.exe と同じ所に置いて。"
        );
        assert_eq!(broken("aa bb cc dd ee", 12.0), "aa bb\ncc dd ee", "not four words and one");
        assert_eq!(broken("長い名前のファイル。", 4.0), "長い名前のファイル。", "one phrase stays whole");
    }

    #[test]
    fn digits_take_the_same_width() {
        let text = Type::new().unwrap();
        let widths: Vec<f32> =
            ["1:11", "2:48", "0:00"].iter().map(|time| text.text_width(time, 15.0)).collect();
        assert!((widths[0] - widths[1]).abs() < 0.05 && (widths[1] - widths[2]).abs() < 0.05, "{widths:?}");
    }
}
