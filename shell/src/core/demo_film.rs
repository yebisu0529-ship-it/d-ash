// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the files of the simulated core are like. A word in the name of a file says what is special about it, so that
//! tests and `--demo` can have every kind:
//!
//! | Word | |
//! |---|---|
//! | `broken` | cannot be opened |
//! | `song`, `album` | only sound, `album` with a cover |
//! | `silent` | no sound |
//! | `slow` | waits three seconds for its data |
//! | `live` | has no end |
//! | `interlaced` | interlaced pictures |
//! | `bare` | no chapters, no subtitles |
//!
//! An address is read over the network.

use super::painting::Scene;
use super::{Chapter, Detail, Track, TrackKind, Traits};
use crate::time::SECOND;
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct DemoFile {
    /// 0 when it has no end.
    pub duration_ns: i64,
    /// 0 without any picture.
    pub width: u32,
    pub height: u32,
    pub source_mhz: u32,
    pub scene: Scene,
    pub kind: Kind,
    /// Without NVIDIA's libraries nothing is made smoother or finer.
    pub with_parts: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kind {
    pub broken: bool,
    pub only_sound: bool,
    pub silent: bool,
    pub slow: bool,
    pub live: bool,
    pub interlaced: bool,
    pub bare: bool,
    pub remote: bool,
}

impl Default for DemoFile {
    fn default() -> Self {
        DemoFile {
            duration_ns: 135 * SECOND,
            width: 1920,
            height: 1080,
            source_mhz: 23_976,
            scene: Scene::Coast,
            kind: Kind::default(),
            with_parts: true,
        }
    }
}

const CHAPTERS: [(i64, &str); 4] = [(0, "はじまり"), (26, "海へ"), (64, "夕立"), (109, "帰り道")];

/// The distance between two key pictures.
pub const KEY_EVERY: i64 = 4 * SECOND;

impl DemoFile {
    /// This film under another name.
    pub fn named(self, path: &str) -> DemoFile {
        let remote = path.contains("://");
        let name = if remote { path } else { path.rsplit(['\\', '/']).next().unwrap_or(path) };
        let says = |word: &str| name.contains(word);
        let (only_sound, live) = (says("song") || says("album"), says("live"));
        let (width, height) = match (only_sound, says("album")) {
            (false, _) => (self.width, self.height),
            (true, true) => (900, 900),
            (true, false) => (0, 0),
        };
        DemoFile {
            duration_ns: if live { 0 } else { self.duration_ns },
            width,
            height,
            source_mhz: if only_sound { 0 } else { self.source_mhz },
            scene: self.scene,
            with_parts: self.with_parts,
            kind: Kind {
                broken: says("broken"),
                only_sound,
                silent: says("silent"),
                slow: says("slow"),
                live,
                interlaced: says("interlaced"),
                bare: says("bare") || only_sound || live,
                remote,
            },
        }
    }

    pub fn traits(&self) -> Traits {
        Traits {
            video: !self.kind.only_sound,
            cover: self.kind.only_sound && self.width > 0,
            sound: !self.kind.silent,
            remote: self.kind.remote,
            live: self.kind.live,
            waiting: false,
            interlaced: self.kind.interlaced,
        }
    }

    pub fn chapters(&self) -> Vec<Chapter> {
        let inside =
            CHAPTERS.iter().filter(|(start, _)| !self.kind.bare && start * SECOND < self.duration_ns);
        inside.map(|(start, title)| Chapter { start_ns: start * SECOND, title: title.to_string() }).collect()
    }

    pub fn tracks(&self) -> Vec<(TrackKind, Track)> {
        let track = |id, language: &str, title: &str, codec: &str| Track {
            id,
            selected: [0, 1, 3].contains(&id),
            forced: id == 3,
            language: language.into(),
            title: title.into(),
            codec: codec.into(),
            ..Track::default()
        };
        let mut tracks = Vec::new();
        if !self.kind.only_sound {
            tracks.push((TrackKind::Video, track(0, "", "", "h264")));
        }
        if !self.kind.silent {
            tracks.push((TrackKind::Audio, track(1, "ja", "", "aac")));
        }
        if !self.kind.silent && !self.kind.only_sound {
            tracks.push((TrackKind::Audio, track(2, "en", "Commentary", "ac3")));
        }
        if !self.kind.bare {
            tracks.push((TrackKind::Subtitle, track(3, "ja", "", "subrip")));
            tracks.push((TrackKind::Subtitle, track(4, "ja", "すべてのせりふ", "ass")));
            tracks.push((TrackKind::Subtitle, track(5, "en", "", "hdmv_pgs_subtitle")));
        }
        tracks
    }

    pub fn details(&self, tracks: &[(TrackKind, Track)]) -> Vec<Detail> {
        let mut details = Vec::new();
        let mut add = |group: &str, name: &str, value: String| {
            details.push(Detail { group: group.into(), name: name.into(), value });
        };
        add("file", "container", if self.kind.only_sound { "flac".into() } else { "matroska,webm".into() });
        add("file", "bytes", "182452224".into());
        if self.duration_ns > 0 {
            add("file", "duration_ns", self.duration_ns.to_string());
            add("file", "bitrate", "10811983".into());
        }
        let mut counted = [0; 3];
        for (kind, track) in tracks {
            let (word, index) = match kind {
                TrackKind::Video => ("video", 0),
                TrackKind::Audio => ("audio", 1),
                TrackKind::Subtitle => ("subtitle", 2),
            };
            counted[index] += 1;
            let group = format!("{word}#{}", counted[index]);
            add(&group, "codec", track.codec.clone());
            match kind {
                TrackKind::Video => {
                    add(&group, "profile", "High".into());
                    add(&group, "width", self.width.to_string());
                    add(&group, "height", self.height.to_string());
                    add(&group, "rate", format!("{:.3}", self.source_mhz as f64 / 1000.0));
                    add(&group, "bitrate", "10300000".into());
                    add(&group, "pixels", "yuv420p".into());
                    add(&group, "color", "bt709".into());
                    if self.kind.interlaced {
                        add(&group, "interlaced", "1".into());
                    }
                }
                TrackKind::Audio => {
                    add(&group, "channels", if track.id == 2 { "5.1".into() } else { "stereo".into() });
                    add(&group, "sample_rate", "48000".into());
                    add(&group, "bitrate", "192000".into());
                }
                TrackKind::Subtitle => {}
            }
            for (name, value) in [("language", &track.language), ("title", &track.title)] {
                if !value.is_empty() {
                    add(&group, name, value.clone());
                }
            }
        }
        if self.kind.only_sound {
            add("tag", "title", "夏の終わりのワルツ".into());
            add("tag", "artist", "海辺の楽団".into());
            add("tag", "album", "港の一日".into());
            add("tag", "date", "2026".into());
        } else {
            add("tag", "title", "夏の終わり".into());
            add("tag", "comment", "海辺の町で過ごす最後の一週間。".repeat(12));
        }
        details
    }
}

/// A track from another file. Its name says the language, as in `film.ja.ass`. `None` when there is nothing in it.
pub fn track_from(path: &Path, id: i32) -> Option<Track> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    if name.contains("broken") {
        return None;
    }
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let language =
        stem.rsplit_once('.').map(|(_, last)| last).filter(|last| last.len() <= 3).unwrap_or_default();
    let codec = match extension.as_str() {
        "ass" | "ssa" => "ass",
        "sup" => "hdmv_pgs_subtitle",
        "sub" | "idx" => "dvd_subtitle",
        "mka" => "aac",
        other => other,
    };
    Some(Track {
        id,
        added: true,
        language: language.into(),
        title: name,
        codec: codec.into(),
        ..Track::default()
    })
}

/// Whether the core draws subtitles of this format. `plain` leaves everything that is text to the shell.
pub fn is_drawn(codec: &str, plain: bool) -> bool {
    match codec {
        "ass" => !plain,
        "hdmv_pgs_subtitle" | "dvd_subtitle" => true,
        _ => false,
    }
}

/// Whether its lines come without text.
pub fn is_pictures(codec: &str) -> bool {
    is_drawn(codec, true)
}
