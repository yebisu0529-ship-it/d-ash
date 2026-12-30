// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Mirror of `core/include/koma_core.h`, ABI version 4. Names and order follow the header.

use std::ffi::{c_char, c_void};
use std::mem::{offset_of, size_of};

pub const ABI_VERSION: u32 = 4;

/// Bits of `KomaTrackFlag`.
pub const TRACK_DRAWN: u32 = 1;
pub const TRACK_ADDED: u32 = 2;
pub const TRACK_FORCED: u32 = 4;

/// Bits of `KomaTrait`.
pub const HAS_VIDEO: u32 = 1;
pub const HAS_COVER: u32 = 2;
pub const HAS_SOUND: u32 = 4;
pub const IS_REMOTE: u32 = 8;
pub const IS_LIVE: u32 = 16;
pub const IS_WAITING: u32 = 32;
pub const IS_INTERLACED: u32 = 64;

#[repr(C)]
pub struct KomaCore {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct KomaSource {
    pub path: *const c_char,
    pub sound: *const c_char,
    pub headers: *const c_char,
    pub start_ns: i64,
    pub paused: i32,
    pub reserved: u32,
}

#[repr(C)]
pub struct KomaTrack {
    pub id: i32,
    pub selected: i32,
    pub flags: u32,
    pub reserved: u32,
    pub language: [c_char; 16],
    pub title: [c_char; 128],
    pub codec: [c_char; 32],
}

#[repr(C)]
pub struct KomaChapter {
    pub start_ns: i64,
    pub title: [c_char; 128],
}

#[repr(C)]
pub struct KomaView {
    pub fit: u32,
    pub shape_w: u32,
    pub shape_h: u32,
    pub zoom: u32,
    pub off_x: i32,
    pub off_y: i32,
    pub turn: u32,
    pub mirror: u32,
}

#[repr(C)]
pub struct KomaColors {
    pub brightness: i32,
    pub contrast: i32,
    pub saturation: i32,
    pub hue: i32,
    pub gamma: i32,
}

#[repr(C)]
pub struct KomaSnapshot {
    pub state: i32,
    pub serial: u32,
    pub file: u32,
    pub traits: u32,
    pub position_ns: i64,
    pub duration_ns: i64,
    pub video_width: u32,
    pub video_height: u32,
    pub shown_width: u32,
    pub shown_height: u32,
    pub place_x: i32,
    pub place_y: i32,
    pub place_width: i32,
    pub place_height: i32,
    pub source_mhz: u32,
    pub refresh_mhz: u32,
    pub output_mhz: u32,
    pub hold_vsyncs: u32,
    pub smooth_stage: i32,
    pub upscale_stage: i32,
    pub neural_stage: i32,
    pub smooth_level: u32,
    pub ms_decode: f32,
    pub ms_smooth: f32,
    pub ms_upscale: f32,
    pub ms_neural: f32,
    pub ms_output: f32,
    pub gpu_budget: f32,
    pub ready_frames: u32,
    pub ready_capacity: u32,
    pub flips: u64,
    pub late_flips: u64,
    pub skipped_frames: u64,
    pub av_error_ns: i64,
    pub codec: [c_char; 32],
    pub color: [c_char; 32],
    pub display_gpu: [c_char; 64],
    pub work_gpu: [c_char; 64],
    pub error: [c_char; 256],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KomaAudioSink {
    pub ctx: *mut c_void,
    pub configure: unsafe extern "C" fn(*mut c_void, *mut u32, *mut u32) -> i32,
    pub push: unsafe extern "C" fn(*mut c_void, *const f32, u32, i64, u32) -> u32,
    pub finish: unsafe extern "C" fn(*mut c_void),
    pub flush: unsafe extern "C" fn(*mut c_void),
    pub set_paused: unsafe extern "C" fn(*mut c_void, i32),
    pub clock: unsafe extern "C" fn(*mut c_void, *mut i64, *mut i64) -> i32,
}

#[repr(C)]
pub struct KomaHost {
    pub ctx: *mut c_void,
    pub hwnd: *mut c_void,
    pub runtime_dir: *const c_char,
    pub audio: KomaAudioSink,
    pub notify: unsafe extern "C" fn(*mut c_void, u32),
    pub subtitle: unsafe extern "C" fn(*mut c_void, i32, i64, i64, *const c_char),
    pub log: unsafe extern "C" fn(*mut c_void, i32, *const c_char),
}

/// Filled in by the core, so every entry may be missing until it has been checked.
#[repr(C)]
pub struct KomaApi {
    pub version: u32,
    pub size: u32,
    pub create: Option<unsafe extern "C" fn(*const KomaHost) -> *mut KomaCore>,
    pub destroy: Option<unsafe extern "C" fn(*mut KomaCore)>,
    pub open: Option<unsafe extern "C" fn(*mut KomaCore, *const KomaSource)>,
    pub close: Option<unsafe extern "C" fn(*mut KomaCore)>,
    pub set_paused: Option<unsafe extern "C" fn(*mut KomaCore, i32)>,
    pub seek: Option<unsafe extern "C" fn(*mut KomaCore, i64)>,
    pub step: Option<unsafe extern "C" fn(*mut KomaCore, i32)>,
    pub skip_key: Option<unsafe extern "C" fn(*mut KomaCore, i32)>,
    pub set_range: Option<unsafe extern "C" fn(*mut KomaCore, i64, i64)>,
    pub resize: Option<unsafe extern "C" fn(*mut KomaCore, u32, u32)>,
    pub set_view: Option<unsafe extern "C" fn(*mut KomaCore, *const KomaView)>,
    pub set_colors: Option<unsafe extern "C" fn(*mut KomaCore, *const KomaColors)>,
    pub set_option: Option<unsafe extern "C" fn(*mut KomaCore, u32, u32)>,
    pub get_option: Option<unsafe extern "C" fn(*mut KomaCore, u32) -> u32>,
    pub snapshot: Option<unsafe extern "C" fn(*mut KomaCore, *mut KomaSnapshot)>,
    pub tracks: Option<unsafe extern "C" fn(*mut KomaCore, i32, *mut KomaTrack, u32) -> u32>,
    pub select_track: Option<unsafe extern "C" fn(*mut KomaCore, i32, i32)>,
    pub add_tracks: Option<unsafe extern "C" fn(*mut KomaCore, i32, *const c_char) -> i32>,
    pub chapters: Option<unsafe extern "C" fn(*mut KomaCore, *mut KomaChapter, u32) -> u32>,
    pub details: Option<unsafe extern "C" fn(*mut KomaCore, *mut c_char, u32) -> u32>,
    pub save_png: Option<unsafe extern "C" fn(*mut KomaCore, *const c_char) -> i32>,
    pub thumbnail:
        Option<unsafe extern "C" fn(*mut KomaCore, i64, u32, *mut u8, u32, *mut u32, *mut u32) -> u32>,
}

pub type KomaGetApi = unsafe extern "C" fn(u32) -> *const KomaApi;

/// Values of `KomaReady`.
pub const NO_CARD: i32 = 1;
pub const OLD_DRIVER: i32 = 2;
pub const OLD_CARD: i32 = 3;

pub type KomaIsReady = unsafe extern "C" fn() -> i32;

// Sizes and offsets as clang lays the header out for x86_64-pc-windows-msvc (-fdump-record-layouts).
const _: () = {
    assert!(size_of::<KomaSource>() == 40);
    assert!(offset_of!(KomaSource, paused) == 32);
    assert!(size_of::<KomaTrack>() == 192);
    assert!(offset_of!(KomaTrack, codec) == 160);
    assert!(size_of::<KomaChapter>() == 136);
    assert!(size_of::<KomaView>() == 32);
    assert!(offset_of!(KomaView, off_x) == 16);
    assert!(size_of::<KomaColors>() == 20);
    assert!(size_of::<KomaSnapshot>() == 608);
    assert!(offset_of!(KomaSnapshot, place_x) == 48);
    assert!(offset_of!(KomaSnapshot, smooth_level) == 92);
    assert!(offset_of!(KomaSnapshot, flips) == 128);
    assert!(offset_of!(KomaSnapshot, av_error_ns) == 152);
    assert!(offset_of!(KomaSnapshot, display_gpu) == 224);
    assert!(offset_of!(KomaSnapshot, error) == 352);
    assert!(size_of::<KomaAudioSink>() == 56);
    assert!(size_of::<KomaHost>() == 104);
    assert!(offset_of!(KomaHost, notify) == 80);
    assert!(size_of::<KomaApi>() == 184);
    assert!(offset_of!(KomaApi, thumbnail) == 176);
};

#[cfg(test)]
mod tests {
    /// FNV-1a over the header without comments and white space.
    fn fingerprint(header: &str) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut rest = header;
        while !rest.is_empty() {
            if let Some(comment) = rest.strip_prefix("/*") {
                rest = comment.split_once("*/").map_or("", |(_, after)| after);
                continue;
            }
            if let Some(comment) = rest.strip_prefix("//") {
                rest = comment.split_once('\n').map_or("", |(_, after)| after);
                continue;
            }
            let c = rest.chars().next().unwrap();
            rest = &rest[c.len_utf8()..];
            if !c.is_whitespace() {
                hash = (hash ^ c as u64).wrapping_mul(0x100_0000_01b3);
            }
        }
        hash
    }

    #[test]
    fn header_still_matches_this_mirror() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/include/koma_core.h");
        let header = std::fs::read_to_string(path).expect("koma_core.h");
        assert_eq!(
            fingerprint(&header),
            9_936_846_189_311_290_819,
            "koma_core.h changed: compare it with ffi.rs, then update this fingerprint"
        );
    }
}
