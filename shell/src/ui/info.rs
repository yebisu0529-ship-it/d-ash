// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The sheet that says what is known about the open film: rows of label and value, in groups.

use super::layout::MARGIN;
use super::scene::{Point, Rect};
use super::sheet::Sheet;
use super::{Effect, Ui, words};
use crate::core::Detail;
use crate::place::Place;

pub(super) const TEXT: f32 = 14.0;
pub(super) const COPY: &str = "コピー";
pub(super) const SHOW: &str = "場所を開く";
const WIDTH: f32 = 500.0;
const LABELS: f32 = 112.0;
/// The line above belongs to the file name and the messages.
const TOP: f32 = MARGIN + 40.0;
const FOOT: f32 = 48.0;
const ROW_GAP: f32 = 5.0;
const GROUP_GAP: f32 = 18.0;
const PER_NOTCH: f32 = 90.0;
/// A comment can be a whole page. Copying takes all of it.
const LINES: u32 = 4;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Group {
    pub title: String,
    pub rows: Vec<(String, String)>,
}

/// How the parts of a film are called: a word for the file, the core's name, and ours.
const LABELS_OF: [(&str, &str); 33] = [
    ("container", "形式"),
    ("bytes", "大きさ"),
    ("duration_ns", "長さ"),
    ("bitrate", "ビットレート"),
    ("codec", "コーデック"),
    ("profile", "プロファイル"),
    ("shape", "画素の形"),
    ("rate", "コマ数"),
    ("pixels", "画素"),
    ("color", "色空間"),
    ("turn", "回転"),
    ("interlaced", "走査"),
    ("channels", "チャンネル"),
    ("sample_rate", "周波数"),
    ("language", "言語"),
    ("title", "タイトル"),
    ("file", "ファイル"),
    ("artist", "アーティスト"),
    ("album", "アルバム"),
    ("album_artist", "アルバムの人"),
    ("composer", "作曲"),
    ("performer", "演奏"),
    ("genre", "ジャンル"),
    ("date", "日付"),
    ("year", "年"),
    ("creation_time", "作成日時"),
    ("track", "曲番号"),
    ("disc", "ディスク"),
    ("comment", "コメント"),
    ("description", "説明"),
    ("synopsis", "あらすじ"),
    ("copyright", "著作権"),
    ("encoder", "作成ソフト"),
];

fn label(name: &str) -> String {
    let known = LABELS_OF.iter().find(|(known, _)| *known == name.to_ascii_lowercase());
    known.map_or_else(|| name.to_string(), |(_, label)| label.to_string())
}

fn value(name: &str, value: &str) -> String {
    let number = value.parse::<f64>().ok();
    match (name, number) {
        ("bytes", Some(bytes)) => words::bytes(bytes),
        ("duration_ns", Some(ns)) => words::clock(ns as i64, 0),
        ("bitrate", Some(bits)) => words::bits(bits),
        ("rate", Some(rate)) => format!("{} fps", words::rate((rate * 1000.0).round() as u32)),
        ("sample_rate", Some(hertz)) => format!("{} kHz", words::rate(hertz.round() as u32)),
        ("turn", Some(_)) => format!("{value}°"),
        ("interlaced", _) => "インターレース".into(),
        ("language", _) => words::language_name(value),
        ("codec", _) => words::codec_name(value).into(),
        ("channels", _) => match value {
            "mono" => "モノラル".into(),
            "stereo" => "ステレオ".into(),
            other => other.split('(').next().unwrap_or(other).to_string(),
        },
        ("container", _) if value.starts_with("mov,") => "MP4 / MOV".into(),
        ("container", _) if value.starts_with("matroska") => "Matroska / WebM".into(),
        _ => value.to_string(),
    }
}

fn title(group: &str, several: impl Fn(&str) -> bool) -> String {
    let (kind, number) = group.split_once('#').unwrap_or((group, ""));
    let name = match kind {
        "file" => "ファイル",
        "video" => "映像",
        "audio" => "音声",
        "subtitle" => "字幕",
        "tag" => "タグ",
        other => other,
    };
    if several(kind) { format!("{name} {number}") } else { name.to_string() }
}

/// What is known about a film, as it is shown.
pub(super) fn groups(name: &str, place: &Place, details: &[Detail]) -> Vec<Group> {
    let several = |kind: &str| details.iter().any(|detail| detail.group == format!("{kind}#2"));
    let mut groups: Vec<Group> = Vec::new();
    let mut first = vec![("名前".to_string(), name.to_string())];
    match place.file().and_then(|file| file.parent()) {
        Some(folder) => first.push(("場所".into(), folder.display().to_string())),
        None => first.push(("アドレス".into(), place.text())),
    }
    groups.push(Group { title: title("file", several), rows: first });
    for of_group in details.chunk_by(|a, b| a.group == b.group) {
        let title = title(&of_group[0].group, several);
        let find =
            |name: &str| of_group.iter().find(|detail| detail.name == name).map(|detail| &detail.value);
        let mut rows = Vec::new();
        for Detail { name, value: raw, .. } in of_group {
            match (name.as_str(), find("height")) {
                ("width", Some(height)) => rows.push(("解像度".to_string(), format!("{raw}×{height}"))),
                ("height", _) => {}
                _ => rows.push((label(name), value(name, raw))),
            }
        }
        match groups.iter_mut().find(|group| group.title == title) {
            Some(group) => group.rows.extend(rows),
            None => groups.push(Group { title, rows }),
        }
    }
    groups
}

/// All of it as text, uncut.
fn as_text(groups: &[Group]) -> String {
    let row = |(label, value): &(String, String)| format!("{label}: {value}\r\n");
    let group =
        |group: &Group| format!("[{}]\r\n{}", group.title, group.rows.iter().map(row).collect::<String>());
    groups.iter().map(group).collect::<Vec<_>>().join("\r\n")
}

pub(super) enum Line {
    Title(String, Point),
    /// A label at the left end of its first line, and the place of the value.
    Row(String, Point, String, Rect),
}

pub(super) struct InfoPlaces {
    /// Clicks here never reach the picture.
    pub area: Rect,
    /// The part of the rows that is on screen.
    pub rows: Rect,
    /// All rows, at their places in the window. Some are off screen.
    pub lines: Vec<Line>,
    pub copy: Rect,
    pub show: Rect,
    /// How far it can be scrolled.
    deepest: f32,
}

impl Ui {
    pub(super) fn info_places(&self) -> Option<InfoPlaces> {
        let (Some(Sheet::Info(scroll)), Some(film)) =
            (self.sheet, self.film.as_ref().filter(|_| self.is_open()))
        else {
            return None;
        };
        let width = WIDTH.min(self.size.w * 0.55);
        let bottom = self.bar().area.y0.max(TOP + FOOT + 30.0).min(self.size.h);
        let rows = Rect { x0: 0.0, y0: TOP, x1: width, y1: bottom - FOOT };
        let (left, right) = (MARGIN, width - 18.0);
        let labels = LABELS.min((right - left) * 0.36);
        let value_width = (right - left - labels).max(40.0);
        let mut lines = Vec::new();
        let (mut y, mut widest) = (0.0, 0.0f32);
        for group in groups(&film.name, &film.place, &self.details) {
            if y > 0.0 {
                y += GROUP_GAP;
            }
            lines.push((y, Line::Title(group.title, Point::new(left, 0.0))));
            y += TEXT * 1.45 + ROW_GAP + 2.0;
            for (label, value) in group.rows {
                let height = self.measure.block_height(&value, TEXT, value_width, LINES);
                let place = Rect::new(left + labels, 0.0, value_width, height);
                widest = widest.max(self.measure.text_width(&value, TEXT).min(value_width));
                lines.push((y, Line::Row(label, Point::new(left, 0.0), value, place)));
                y += height + ROW_GAP;
            }
        }
        let deepest = (y - rows.h()).max(0.0);
        let top = rows.y0 - scroll.min(deepest);
        let placed = lines.into_iter().map(|(y, line)| match line {
            Line::Title(text, at) => Line::Title(text, Point::new(at.x, top + y)),
            Line::Row(label, at, value, place) => {
                let place = Rect { y0: place.y0 + top + y, y1: place.y1 + top + y, ..place };
                Line::Row(label, Point::new(at.x, top + y), value, place)
            }
        });
        let word = |x: f32, text: &str| {
            Rect::centered(
                x + self.measure.text_width(text, super::layout::TEXT) / 2.0,
                bottom - FOOT / 2.0 + 2.0,
                self.measure.text_width(text, super::layout::TEXT),
                24.0,
            )
        };
        let copy = word(left, COPY);
        let show = word(copy.x1 + 28.0, SHOW);
        // No wider than what stands there, so that it covers little of the picture.
        let right = (left + labels + widest).max(show.x1) + 18.0;
        Some(InfoPlaces {
            area: Rect { x0: 0.0, y0: 0.0, x1: right, y1: bottom },
            rows: Rect { x1: right, ..rows },
            lines: placed.collect(),
            show,
            copy,
            deepest,
        })
    }

    /// Turn the wheel over the sheet. `false` when the pointer is somewhere else.
    pub(super) fn scroll_info(&mut self, at: Point, notches: f32) -> bool {
        let Some(places) = self.info_places().filter(|places| places.area.contains(at)) else { return false };
        if let Some(Sheet::Info(scroll)) = &mut self.sheet {
            *scroll = (scroll.min(places.deepest) + notches * PER_NOTCH).clamp(0.0, places.deepest);
        }
        true
    }

    pub(super) fn press_info(&mut self, at: Point, out: &mut Vec<Effect>) {
        let (Some(places), Some(film)) = (self.info_places(), &self.film) else { return };
        if places.copy.grown(12.0, 6.0).contains(at) {
            out.push(Effect::CopyText(as_text(&groups(&film.name, &film.place, &self.details))));
            self.notice("コピーしました");
        } else if film.place.file().is_some() && places.show.grown(12.0, 6.0).contains(at) {
            out.push(Effect::ShowInFolder(film.place.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::read_details;

    fn rows(details: &str) -> Vec<Group> {
        groups("夏.mkv", &Place::read(r"C:\動画\夏.mkv").unwrap(), &read_details(details))
    }

    #[test]
    fn numbers_become_what_people_say() {
        let groups = rows(
            "file\tcontainer\tmatroska,webm\nfile\tbytes\t182452224\nfile\tduration_ns\t135000000000\nfile\tbitrate\t10811983\nvideo#1\tcodec\th264\nvideo#1\twidth\t1920\nvideo#1\theight\t1080\nvideo#1\trate\t23.976\nvideo#1\tinterlaced\t1\naudio#1\tcodec\taac\naudio#1\tchannels\tstereo\naudio#1\tsample_rate\t44100\naudio#1\tlanguage\tjpn\naudio#2\tcodec\tatrac3\ntag\tcomment\t海\ntag\tMOOD\tcalm",
        );
        let flat: Vec<String> = groups
            .iter()
            .map(|group| {
                let rows: Vec<String> =
                    group.rows.iter().map(|(label, value)| format!("{label}={value}")).collect();
                format!("{}: {}", group.title, rows.join(", "))
            })
            .collect();
        assert_eq!(
            flat,
            [
                "ファイル: 名前=夏.mkv, 場所=C:\\動画, 形式=Matroska / WebM, 大きさ=174 MB, 長さ=2:15, ビットレート=10.8 Mbps",
                "映像: コーデック=H.264, 解像度=1920×1080, コマ数=23.976 fps, 走査=インターレース",
                "音声 1: コーデック=AAC, チャンネル=ステレオ, 周波数=44.1 kHz, 言語=日本語",
                "音声 2: コーデック=atrac3",
                "タグ: コメント=海, MOOD=calm",
            ]
        );
    }

    #[test]
    fn copying_takes_everything() {
        let long = "長い説明。".repeat(200);
        let text = as_text(&rows(&format!("tag\tdescription\t{long}")));
        assert!(
            text.contains(&format!("説明: {long}\r\n")) && text.starts_with("[ファイル]\r\n名前: 夏.mkv\r\n")
        );
    }
}
