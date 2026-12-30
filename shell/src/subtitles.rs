// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Subtitle files that the shell reads itself (.srt, .vtt) and lines of tracks that the core sends.
//!
//! Kept from the markup: line breaks, italics, bold, and where on the picture the text stands.

use crate::disk;
use std::path::{Path, PathBuf};
use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

/// Japanese Windows. The process itself runs with UTF-8 as its code page.
const SHIFT_JIS: u32 = 932;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Row {
    Bottom,
    Middle,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Left,
    Center,
    Right,
}

/// Where a cue stands on the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Anchor {
    pub row: Row,
    pub side: Side,
}

impl Anchor {
    pub const BOTTOM: Anchor = Anchor { row: Row::Bottom, side: Side::Center };

    /// Numbered like the keypad: 1 to 3 at the bottom, 7 to 9 at the top.
    fn from_keypad(number: u32) -> Option<Anchor> {
        let index = number.checked_sub(1).filter(|i| *i < 9)?;
        let row = [Row::Bottom, Row::Middle, Row::Top][index as usize / 3];
        Some(Anchor { row, side: Self::side(index % 3) })
    }

    /// The older numbering of SSA files: 1 to 3, plus 4 for the top and 8 for the middle.
    fn from_legacy(number: u32) -> Option<Anchor> {
        let column = (number & 3).checked_sub(1)?;
        let row = match number & !3 {
            0 => Row::Bottom,
            4 => Row::Top,
            8 => Row::Middle,
            _ => return None,
        };
        Some(Anchor { row, side: Self::side(column) })
    }

    fn side(column: u32) -> Side {
        [Side::Left, Side::Center, Side::Right][column as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Run {
    pub text: String,
    pub italic: bool,
    pub bold: bool,
}

/// Text lines, each made of runs with one style.
pub type Lines = Vec<Vec<Run>>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cue {
    pub start_ns: i64,
    pub end_ns: i64,
    pub anchor: Anchor,
    pub lines: Lines,
}

/// Cues in the order they start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cues(Vec<Cue>);

impl Cues {
    fn from_unsorted(mut cues: Vec<Cue>) -> Cues {
        cues.sort();
        Cues(cues)
    }

    /// A decoder sends a cue again after a seek, so one that is already known is dropped.
    pub fn insert(&mut self, cue: Cue) {
        if let Err(at) = self.0.binary_search(&cue) {
            self.0.insert(at, cue);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    fn started(&self, at_ns: i64) -> &[Cue] {
        &self.0[..self.0.partition_point(|cue| cue.start_ns <= at_ns)]
    }

    /// Cues to show at a position, in the order they started.
    pub fn at(&self, at_ns: i64) -> impl Iterator<Item = &Cue> {
        self.started(at_ns).iter().filter(move |cue| at_ns < cue.end_ns)
    }

    /// Where the line before or after a position begins. Shortly after the beginning of a line, the one before it
    /// counts, so that the same key goes further and further back.
    pub fn start_beside(&self, at_ns: i64, direction: i32) -> Option<i64> {
        const JUST_BEGUN: i64 = 700_000_000;
        const HERE: i64 = 50_000_000;
        let starts = || self.0.iter().map(|cue| cue.start_ns);
        if direction > 0 {
            starts().find(|start| *start > at_ns + HERE)
        } else {
            starts().rfind(|start| *start < at_ns - JUST_BEGUN)
        }
    }

    /// The next position at which something appears or disappears.
    pub fn next_change(&self, at_ns: i64) -> Option<i64> {
        let ends = self.at(at_ns).map(|cue| cue.end_ns);
        let start = self.0.get(self.started(at_ns).len()).map(|cue| cue.start_ns);
        ends.chain(start).min()
    }
}

/// SubRip and WebVTT.
const READ_HERE: [&str; 2] = ["srt", "vtt"];
/// What the core can add to a film: text with a look of its own, and pictures.
const READ_BY_CORE: [&str; 7] = ["ass", "ssa", "sup", "idx", "sub", "smi", "mks"];

fn has_extension(path: &Path, known: &[&str]) -> bool {
    let extension = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    extension.is_some_and(|e| known.contains(&e.as_str()))
}

/// Whether [`load`] reads this file. The core opens the others.
pub fn is_read_here(path: &Path) -> bool {
    has_extension(path, &READ_HERE)
}

pub fn is_subtitles(path: &Path) -> bool {
    is_read_here(path) || has_extension(path, &READ_BY_CORE)
}

/// The pictures of a DVD come as two files, and the core wants the one with the index.
pub fn with_index(path: PathBuf) -> PathBuf {
    let index = path.with_extension("idx");
    if has_extension(&path, &["sub"]) && disk::exists(&index) { index } else { path }
}

/// Extensions for the file dialog: `*.srt;*.vtt;...`
pub fn pattern() -> String {
    READ_HERE.iter().chain(&READ_BY_CORE).map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
}

/// Subtitle files that belong to a video: the same name, or the same name with a language added.
/// The exact name comes first.
pub fn beside(video: &Path) -> Vec<PathBuf> {
    let (Some(folder), Some(stem)) = (video.parent(), video.file_stem()) else { return Vec::new() };
    let stem = stem.to_string_lossy().to_lowercase();
    let mut found: Vec<(bool, PathBuf)> = disk::files_in(folder)
        .into_iter()
        .filter(|path| is_subtitles(path))
        .filter_map(|path| {
            let name = path.file_stem()?.to_string_lossy().to_lowercase();
            let rest = name.strip_prefix(&stem)?;
            (rest.is_empty() || rest.starts_with('.')).then(|| (!rest.is_empty(), path.clone()))
        })
        .collect();
    found.sort();
    let mut found: Vec<PathBuf> = found.into_iter().map(|(_, path)| with_index(path)).collect();
    // Both halves of a pair stand side by side in the order of names.
    found.dedup_by(|a, b| a.as_os_str().eq_ignore_ascii_case(b));
    found
}

pub fn load(path: &Path) -> Option<Cues> {
    if !is_read_here(path) {
        return None;
    }
    let cues = timed::parse(&decode(&disk::read(path).ok()?));
    (cues.len() > 0).then_some(cues)
}

/// A cue from a track inside the video. Its text can contain ASS override tags. One that is a picture has no text, and
/// then there is only its time.
pub fn embedded_cue(start_ns: i64, end_ns: i64, text: &str) -> Option<Cue> {
    if text.is_empty() {
        let cue = Cue { start_ns, end_ns, anchor: Anchor::BOTTOM, lines: Lines::new() };
        return (end_ns > start_ns).then_some(cue);
    }
    styled::cue(start_ns, end_ns, text)
}

fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let units = |bytes: &[u8], read: fn([u8; 2]) -> u16| -> String {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| read([pair[0], pair[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return units(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return units(rest, u16::from_be_bytes);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    unsafe {
        let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
        let length = MultiByteToWideChar(SHIFT_JIS, flags, bytes, None);
        let mut wide = vec![0u16; length.max(0) as usize];
        MultiByteToWideChar(SHIFT_JIS, flags, bytes, Some(&mut wide));
        String::from_utf16_lossy(&wide)
    }
}

/// `1:02:03.450`, `02:03,45` or `3.5` in nanoseconds.
fn timestamp(text: &str) -> Option<i64> {
    let mut ns = 0i64;
    for part in text.trim().split(':') {
        ns = ns.checked_mul(60)?;
        let (whole, fraction) = part.split_once(['.', ',']).unwrap_or((part, ""));
        ns = ns.checked_add(whole.trim().parse::<u32>().ok()? as i64 * 1_000_000_000)?;
        let mut digit = 100_000_000;
        for c in fraction.chars() {
            ns += c.to_digit(10)? as i64 * digit;
            digit /= 10;
        }
    }
    Some(ns)
}

/// Collects styled text and turns it into lines without empty edges.
struct Builder {
    lines: Lines,
    italic: bool,
    bold: bool,
}

impl Builder {
    fn new() -> Builder {
        Builder { lines: vec![Vec::new()], italic: false, bold: false }
    }

    fn push(&mut self, c: char) {
        let line = self.lines.last_mut().expect("there is always a line");
        match line.last_mut() {
            Some(run) if run.italic == self.italic && run.bold == self.bold => run.text.push(c),
            _ => line.push(Run { text: c.into(), italic: self.italic, bold: self.bold }),
        }
    }

    fn line_break(&mut self) {
        self.lines.push(Vec::new());
    }

    fn finish(mut self) -> Lines {
        for line in &mut self.lines {
            while line.first().is_some_and(|run| run.text.trim_start().is_empty()) {
                line.remove(0);
            }
            while line.last().is_some_and(|run| run.text.trim_end().is_empty()) {
                line.pop();
            }
            if let Some(first) = line.first_mut() {
                first.text = first.text.trim_start().to_string();
            }
            if let Some(last) = line.last_mut() {
                last.text = last.text.trim_end().to_string();
            }
        }
        let is_text = |line: &Vec<Run>| !line.is_empty();
        let start = self.lines.iter().position(is_text).unwrap_or(self.lines.len());
        let end = self.lines.iter().rposition(is_text).map_or(start, |last| last + 1);
        self.lines.drain(start..end).collect()
    }
}

mod timed {
    use super::*;

    pub fn parse(text: &str) -> Cues {
        let mut cues = Vec::new();
        let mut lines = text.lines().peekable();
        while let Some(line) = lines.next() {
            let Some((start, rest)) = line.split_once("-->") else { continue };
            let mut settings = rest.split_whitespace();
            let times = timestamp(start).zip(settings.next().and_then(timestamp));
            let mut body = String::new();
            while let Some(line) = lines.next_if(|line| !line.trim().is_empty()) {
                body.push_str(line);
                body.push('\n');
            }
            let Some((start_ns, end_ns)) = times.filter(|(start, end)| end > start) else { continue };
            let mut anchor = Anchor::BOTTOM;
            settings.for_each(|setting| apply(&mut anchor, setting));
            let lines = markup(&body, &mut anchor);
            if !lines.is_empty() {
                cues.push(Cue { start_ns, end_ns, anchor, lines });
            }
        }
        Cues::from_unsorted(cues)
    }

    /// WebVTT settings that move a cue: `line:10%` and `align:start`.
    fn apply(anchor: &mut Anchor, setting: &str) {
        match setting.split_once(':') {
            Some(("align", "start" | "left")) => anchor.side = Side::Left,
            Some(("align", "end" | "right")) => anchor.side = Side::Right,
            Some(("line", value)) => {
                let value = value.split(',').next().unwrap_or("");
                let from_top = match value.strip_suffix('%') {
                    Some(percent) => percent.parse::<f32>().is_ok_and(|p| p < 50.0),
                    // Whole numbers count lines from the top, negative ones from the bottom.
                    None => value.parse::<i32>().is_ok_and(|n| (0..8).contains(&n)),
                };
                if from_top {
                    anchor.row = Row::Top;
                }
            }
            _ => {}
        }
    }

    /// `<i>`, `<b>` and the override tags that many SubRip files borrow from ASS.
    fn markup(body: &str, anchor: &mut Anchor) -> Lines {
        let mut out = Builder::new();
        let mut rest = body.trim_end_matches('\n');
        while let Some(c) = rest.chars().next() {
            let tag = match c {
                '<' => rest.split_once('>').filter(|(tag, _)| is_tag(&tag[1..])),
                '{' => rest.split_once('}').filter(|(tag, _)| tag[1..].starts_with('\\')),
                _ => None,
            };
            if let Some((tag, after)) = tag {
                match &tag[1..] {
                    "i" => out.italic = true,
                    "/i" => out.italic = false,
                    "b" => out.bold = true,
                    "/b" => out.bold = false,
                    overrides if c == '{' => {
                        styled::overrides(overrides, &mut out, anchor);
                    }
                    _ => {}
                }
                rest = after;
                continue;
            }
            if let Some((sign, after)) = entity(rest) {
                out.push(sign);
                rest = after;
                continue;
            }
            match c {
                '\n' => out.line_break(),
                '\r' => {}
                _ => out.push(c),
            }
            rest = &rest[c.len_utf8()..];
        }
        out.finish()
    }

    /// A tag starts with a letter or a slash, or it is a WebVTT time inside the text. `3 < 5` is text.
    fn is_tag(name: &str) -> bool {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') || timestamp(name).is_some()
    }

    fn entity(text: &str) -> Option<(char, &str)> {
        let signs = [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&nbsp;", '\u{a0}'), ("&quot;", '"')];
        signs.iter().find_map(|(name, sign)| Some((*sign, text.strip_prefix(name)?)))
    }
}

mod styled {
    use super::*;

    pub fn cue(start_ns: i64, end_ns: i64, text: &str) -> Option<Cue> {
        let mut anchor = Anchor::BOTTOM;
        let mut out = Builder::new();
        let mut drawing = false;
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            if let Some((tags, after)) = rest.strip_prefix('{').and_then(|r| r.split_once('}')) {
                drawing = overrides(tags, &mut out, &mut anchor).unwrap_or(drawing);
                rest = after;
                continue;
            }
            let escape = match rest.get(..2) {
                Some("\\N") => Some('\n'),
                Some("\\n") => Some(' '),
                Some("\\h") => Some('\u{a0}'),
                _ => None,
            };
            match escape.unwrap_or(c) {
                _ if drawing => {}
                '\n' => out.line_break(),
                '\r' => {}
                c => out.push(c),
            }
            rest = &rest[if escape.is_some() { 2 } else { c.len_utf8() }..];
        }
        let lines = out.finish();
        (end_ns > start_ns && !lines.is_empty()).then_some(Cue { start_ns, end_ns, anchor, lines })
    }

    /// Apply the tags between two braces. Returns whether a vector drawing starts or ends.
    pub(super) fn overrides(tags: &str, out: &mut Builder, anchor: &mut Anchor) -> Option<bool> {
        let mut drawing = None;
        for tag in tags.split('\\').skip(1).map(str::trim) {
            let number = |prefix: &str| tag.strip_prefix(prefix)?.parse::<u32>().ok();
            if let Some(n) = number("an") {
                *anchor = Anchor::from_keypad(n).unwrap_or(*anchor);
            } else if let Some(n) = number("a") {
                *anchor = Anchor::from_legacy(n).unwrap_or(*anchor);
            } else if tag == "i" {
                out.italic = false;
            } else if tag == "b" {
                out.bold = false;
            } else if let Some(n) = number("i") {
                out.italic = n != 0;
            } else if let Some(n) = number("b") {
                // A number above 1 is a font weight.
                out.bold = n == 1 || n >= 600;
            } else if let Some(n) = number("p") {
                drawing = Some(n != 0);
            } else if tag.starts_with('r') {
                (out.italic, out.bold) = (false, false);
            }
        }
        drawing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    fn plain(cue: &Cue) -> String {
        let line = |line: &Vec<Run>| line.iter().map(|run| run.text.as_str()).collect::<String>();
        cue.lines.iter().map(line).collect::<Vec<_>>().join("\n")
    }

    /// Runs as `text`, `/italic/`, `*bold*`.
    fn marked(cue: &Cue) -> String {
        let run = |run: &Run| match (run.italic, run.bold) {
            (false, false) => run.text.clone(),
            (true, false) => format!("/{}/", run.text),
            (false, true) => format!("*{}*", run.text),
            (true, true) => format!("*/{}/*", run.text),
        };
        let line = |line: &Vec<Run>| line.iter().map(run).collect::<String>();
        cue.lines.iter().map(line).collect::<Vec<_>>().join("\n")
    }

    fn only(cues: &Cues) -> &Cue {
        assert_eq!(cues.len(), 1, "{cues:?}");
        &cues.0[0]
    }

    #[test]
    fn subrip_with_styles_and_two_lines() {
        let text = "\u{feff}1\r\n00:00:01,500 --> 00:00:03,250\r\n<i>まだ</i>間に合う。\r\n<font color=\"#fff\">急ごう</font>\r\n\r\n2\r\n01:02:03,004 --> 01:02:04,000\r\n3 < 5 & <b>強い</b>\r\n";
        let cues = timed::parse(text);
        assert_eq!(cues.len(), 2);
        let first = &cues.0[0];
        assert_eq!((first.start_ns, first.end_ns), (S * 3 / 2, S * 13 / 4));
        assert_eq!(marked(first), "/まだ/間に合う。\n急ごう");
        assert_eq!(first.anchor, Anchor::BOTTOM);
        assert_eq!(cues.0[1].start_ns, 3723 * S + 4_000_000);
        assert_eq!(marked(&cues.0[1]), "3 < 5 & *強い*");
    }

    #[test]
    fn subrip_survives_missing_numbers_and_broken_cues() {
        let text = "00:00:01,000 --> 00:00:02,000\none\n\nnonsense\n\n00:00:05,000 --> 00:00:04,000\nbackwards\n\n3\n00:00:06,000 --> 00:00:07,000\nlast without a newline";
        let cues = timed::parse(text);
        assert_eq!(cues.0.iter().map(plain).collect::<Vec<_>>(), ["one", "last without a newline"]);
    }

    #[test]
    fn subrip_position_borrowed_from_ass() {
        let cues = timed::parse("1\n00:00:01,000 --> 00:00:02,000\n{\\an8}上に出る\n");
        assert_eq!(only(&cues).anchor, Anchor { row: Row::Top, side: Side::Center });
        assert_eq!(plain(only(&cues)), "上に出る");
    }

    #[test]
    fn webvtt_short_times_settings_and_entities() {
        let text = "WEBVTT - title\n\nNOTE a comment\nover two lines\n\nSTYLE\n::cue { color: red }\n\nintro\n00:01.000 --> 00:02.500 line:0 align:start\n<v Aoi>A &amp; B<00:01.500> &lt;3\n";
        let cues = timed::parse(text);
        let cue = only(&cues);
        assert_eq!((cue.start_ns, cue.end_ns), (S, S * 5 / 2));
        assert_eq!(plain(cue), "A & B <3");
        assert_eq!(cue.anchor, Anchor { row: Row::Top, side: Side::Left });
    }

    fn line(text: &str) -> Cue {
        embedded_cue(S, 2 * S, text).unwrap()
    }

    #[test]
    fn override_tags_keep_commas_breaks_italics_and_bold() {
        let cue =
            line("{\\fs40\\c&HFFFFFF&}Yes, {\\i1}really{\\i0}\\N{\\b1}二行目{\\b0}です{\\b1\\i1}!{\\r}?");
        assert_eq!(marked(&cue), "Yes, /really/\n*二行目*です*/!/*?");
    }

    #[test]
    fn override_tags_move_a_line() {
        assert_eq!(line("{\\an4\\pos(10,20)}左").anchor, Anchor { row: Row::Middle, side: Side::Left });
        assert_eq!(line("{\\a6}上").anchor, Anchor { row: Row::Top, side: Side::Center });
    }

    #[test]
    fn drawings_show_nothing() {
        assert_eq!(embedded_cue(S, 2 * S, "{\\p1}m 0 0 l 100 0{\\p0}"), None);
    }

    #[test]
    fn embedded_cues_use_the_same_tags() {
        let cue = embedded_cue(S, 2 * S, "{\\an8}上の\\N字幕").unwrap();
        assert_eq!((plain(&cue).as_str(), cue.anchor.row), ("上の\n字幕", Row::Top));
        assert_eq!(embedded_cue(S, 2 * S, "{\\i1} {\\i0}"), None, "nothing to read");
        assert!(embedded_cue(S, 2 * S, "").is_some_and(|cue| cue.lines.is_empty()), "a picture");
    }

    #[test]
    fn cues_overlap_and_repeat() {
        let cue = |start, end, text: &str| embedded_cue(start * S, end * S, text).unwrap();
        let mut cues = Cues::default();
        for (start, end, text) in [(5, 8, "二"), (1, 6, "一"), (10, 11, "三"), (1, 6, "一")] {
            cues.insert(cue(start, end, text));
        }
        assert_eq!(cues.len(), 3, "the repeated cue is dropped");
        let shown = |at: i64| cues.at(at * S).map(plain).collect::<Vec<_>>().join("+");
        assert_eq!([shown(0), shown(1), shown(5), shown(6), shown(8)], ["", "一", "一+二", "二", ""]);
        let changes: Vec<_> = [0, 1, 5, 6, 8, 11].iter().map(|at| cues.next_change(at * S)).collect();
        assert_eq!(changes, [Some(S), Some(5 * S), Some(6 * S), Some(8 * S), Some(10 * S), None]);
    }

    #[test]
    fn from_line_to_line() {
        let mut cues = Cues::default();
        for start in [2, 5, 9] {
            cues.insert(embedded_cue(start * S, (start + 2) * S, "x").unwrap());
        }
        let back = |at: f64| cues.start_beside((at * S as f64) as i64, -1).map(|ns| ns / S);
        let forward = |at: f64| cues.start_beside((at * S as f64) as i64, 1).map(|ns| ns / S);
        assert_eq!([back(6.0), back(5.3), back(2.5), back(20.0)], [Some(5), Some(2), None, Some(9)]);
        assert_eq!(
            [forward(0.0), forward(2.0), forward(5.0), forward(9.0)],
            [Some(2), Some(5), Some(9), None]
        );
    }

    #[test]
    fn text_encodings() {
        assert_eq!(decode("字幕".as_bytes()), "字幕");
        assert_eq!(decode(b"\xef\xbb\xbfabc"), "abc");
        assert_eq!(decode(&[0xff, 0xfe, 0x57, 0x5b, 0x55, 0x5e]), "字幕");
        assert_eq!(decode(&[0xfe, 0xff, 0x5b, 0x57, 0x5e, 0x55]), "字幕");
        assert_eq!(decode(&[0x8e, 0x9a, 0x96, 0x8b]), "字幕", "Shift_JIS");
    }

    #[test]
    fn files_beside_the_video() {
        let folder = std::env::temp_dir().join(format!("koma-subs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in [
            "映画.mkv",
            "映画.ja.ass",
            "映画.SRT",
            "映画2.srt",
            "映画.en.vtt",
            "映画.txt",
            "映画.sub",
            "映画.idx",
        ] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let found = beside(&folder.join("映画.mkv"));
        let names: Vec<_> =
            found.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(names, ["映画.SRT", "映画.idx", "映画.en.vtt", "映画.ja.ass"]);
    }
}
