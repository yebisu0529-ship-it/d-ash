// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The player core as the rest of the shell sees it: one trait and typed values.

pub mod demo;
mod demo_film;
mod demo_screen;
pub mod ffi;
pub mod link;
pub mod painting;
pub mod real;
mod view;

use std::path::Path;
pub use view::{Fit, Mirror, PixelRect, View};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayState {
    #[default]
    Empty,
    Opening,
    Playing,
    Paused,
    Ended,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Off,
    Loading,
    Active,
    /// Asked for, but this video or window size does not need it.
    Idle,
    Unavailable,
}

/// `KomaOption`. A negative value crosses as the bits of an `int32_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Opt {
    Smooth = 1,
    SmoothMaxHz = 2,
    Upscale = 3,
    Compare = 4,
    CompareAt = 5,
    Gpu = 6,
    Neural = 7,
    Speed = 8,
    Loop = 9,
    Deinterlace = 10,
    SoundDelay = 11,
    SoundEven = 12,
    SubtitleDelay = 13,
    SubtitleSize = 14,
    SubtitleRaise = 15,
    SubtitlePlain = 16,
}

impl Opt {
    pub const COUNT: usize = 17;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum TrackKind {
    Audio = 1,
    Subtitle = 2,
    Video = 3,
}

/// The tracks of the first file that was added have ids from this one on, those of the second one from twice as much on. The
/// rest is the id that a track has in its own file.
pub const ADDED_TRACKS: i32 = 1000;

/// Bits of `KomaEvent`.
pub mod event {
    pub const STATE: u32 = 1;
    pub const MEDIA: u32 = 2;
    pub const STAGES: u32 = 4;
    pub const ENDED: u32 = 8;
}

/// What the PC does not have, and without which nothing can be played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    /// An NVIDIA card, or any driver for it.
    Card,
    NewDriver,
    /// An RTX card. The one that is there is older.
    NewCard,
    /// A processor with AVX2 and what came along with it.
    Processor,
}

/// Why there is no core.
#[derive(Clone, Debug, PartialEq)]
pub enum NoCore {
    Lacks(Lack),
    /// Something else, in one sentence for the viewer.
    Other(String),
}

/// What to open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    /// A file, or an address like `https://...`.
    pub path: String,
    /// A second file or address whose first sound track belongs to the film.
    pub sound: Option<String>,
    /// Header lines for http, each ending in `\r\n`.
    pub headers: String,
    pub start_ns: i64,
    pub paused: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub id: i32,
    pub selected: bool,
    /// Subtitles that the core draws into the picture. The host gets their lines only to know when they are.
    pub drawn: bool,
    /// From another file.
    pub added: bool,
    /// Subtitles for what is not in the language of the film: signs, songs, a foreigner.
    pub forced: bool,
    pub language: String,
    pub title: String,
    pub codec: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    pub start_ns: i64,
    pub title: String,
}

/// One thing that is known about the open file, see `docs/CONTRACT.md`, section 2.4.
#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub group: String,
    pub name: String,
    pub value: String,
}

/// Lines of `group<TAB>name<TAB>value`. Others are skipped.
pub fn read_details(text: &str) -> Vec<Detail> {
    let detail = |line: &str| {
        let mut parts = line.splitn(3, '\t').map(str::to_string);
        Some(Detail { group: parts.next()?, name: parts.next()?, value: parts.next()? })
    };
    text.lines().filter_map(detail).collect()
}

/// Changes of the colours. All zero leaves them as they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Colors {
    /// Permille of the way from black to white.
    pub brightness: i32,
    /// Permille more, around the middle grey.
    pub contrast: i32,
    /// Permille more, -1000 is grey.
    pub saturation: i32,
    /// Tenths of a degree.
    pub hue: i32,
    /// Permille; above 0 the middle grey gets brighter.
    pub gamma: i32,
}

/// `KomaTrait`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traits {
    /// Moving pictures.
    pub video: bool,
    /// Instead of them one picture that belongs to the sound.
    pub cover: bool,
    pub sound: bool,
    /// Read over the network: there are no previews.
    pub remote: bool,
    /// Has no end, and jumps do nothing.
    pub live: bool,
    /// It wants to play, but the data for it has not come yet.
    pub waiting: bool,
    pub interlaced: bool,
}

/// Mean milliseconds per frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StageTimes {
    pub decode: f32,
    pub smooth: f32,
    pub upscale: f32,
    pub neural: f32,
    pub output: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub state: PlayState,
    pub serial: u32,
    /// Which call of `open` this is about, counted from 1.
    pub file: u32,
    pub traits: Traits,
    pub position_ns: i64,
    /// 0 when unknown.
    pub duration_ns: i64,
    /// The picture as it is seen, turned and in its shape, at the resolution of the file.
    pub video: (u32, u32),
    pub shown: (u32, u32),
    /// Where the picture lies in the window.
    pub place: PixelRect,
    pub source_mhz: u32,
    pub refresh_mhz: u32,
    pub output_mhz: u32,
    pub hold_vsyncs: u32,
    pub smooth: Stage,
    pub upscale: Stage,
    pub neural: Stage,
    pub smooth_level: u32,
    pub ms: StageTimes,
    pub gpu_budget: f32,
    pub ready_frames: u32,
    pub ready_capacity: u32,
    pub flips: u64,
    pub late_flips: u64,
    pub skipped_frames: u64,
    pub av_error_ns: i64,
    pub codec: String,
    pub color: String,
    pub display_gpu: String,
    pub work_gpu: String,
    pub error: String,
}

/// Opaque BGRA pixels, tightly packed.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

/// Commands return at once. `add_tracks`, `save_png`, and `thumbnail` block and belong on a worker thread.
pub trait Core: Send + Sync {
    fn open(&self, source: &Source);
    fn close(&self);
    fn set_paused(&self, paused: bool);
    fn seek(&self, position_ns: i64);
    fn step(&self, frames: i32);
    /// To the next key picture, or with -1 to the one before.
    fn skip_key(&self, direction: i32);
    /// Repeat a part of the film. `None` stands for its beginning or its end, and twice for no repeating.
    fn set_range(&self, from_ns: Option<i64>, to_ns: Option<i64>);
    fn resize(&self, width: u32, height: u32);
    fn set_view(&self, view: &View);
    fn set_colors(&self, colors: &Colors);
    fn set_option(&self, option: Opt, value: i32);
    fn get_option(&self, option: Opt) -> i32;
    fn snapshot(&self) -> Snapshot;
    fn tracks(&self, kind: TrackKind) -> Vec<Track>;
    /// -1 turns subtitles off.
    fn select_track(&self, kind: TrackKind, id: i32);
    /// Add the tracks of another file to the open film without selecting them. Returns the id of the first one.
    fn add_tracks(&self, kind: TrackKind, path: &Path) -> Option<i32>;
    fn chapters(&self) -> Vec<Chapter>;
    fn details(&self) -> Vec<Detail>;
    fn save_png(&self, path: &Path) -> bool;
    fn thumbnail(&self, position_ns: i64, max_width: u32) -> Option<Picture>;
}

/// What the core reports, from its own threads. Implementations must not block.
pub trait Host: Send + Sync {
    fn notify(&self, events: u32);
    /// A line of the subtitle track selected last, or still of the one before it. Without text when it is made of
    /// pictures.
    fn subtitle(&self, track: i32, start_ns: i64, end_ns: i64, text: &str);
    fn log(&self, level: i32, line: &str);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_are_read_line_by_line() {
        let text = "file\tcontainer\tmatroska\nvideo#1\twidth\t1920\ntag\ttitle\t夏 祭り\nnonsense\n";
        let detail = |group: &str, name: &str, value: &str| Detail {
            group: group.into(),
            name: name.into(),
            value: value.into(),
        };
        let expected = [
            detail("file", "container", "matroska"),
            detail("video#1", "width", "1920"),
            detail("tag", "title", "夏 祭り"),
        ];
        assert_eq!(read_details(text), expected);
    }
}
