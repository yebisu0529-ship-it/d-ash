// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! `koma_core.dll`, which was delivered with the program.

use super::ffi::{
    self, KomaApi, KomaChapter, KomaColors, KomaCore, KomaGetApi, KomaHost, KomaIsReady, KomaSnapshot,
    KomaSource, KomaTrack, KomaView,
};
use super::{
    Chapter, Colors, Core, Detail, Host, Lack, NoCore, Opt, Picture, PixelRect, PlayState, Snapshot, Source,
    Stage, StageTimes, Track, TrackKind, Traits, View, read_details,
};
use crate::program;
use crate::sound::Sound;
use crate::ui::words;
use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::{MaybeUninit, size_of};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Arc;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{HSTRING, s};

macro_rules! table {
    ($($name:ident: $ty:ty),* $(,)?) => {
        /// The part of the function table that the shell calls, with every entry present.
        struct Table { $($name: $ty),* }

        impl Table {
            fn checked(api: &KomaApi) -> Option<Table> {
                Some(Table { $($name: api.$name?),* })
            }
        }
    };
}

table! {
    create: unsafe extern "C" fn(*const KomaHost) -> *mut KomaCore,
    destroy: unsafe extern "C" fn(*mut KomaCore),
    open: unsafe extern "C" fn(*mut KomaCore, *const KomaSource),
    close: unsafe extern "C" fn(*mut KomaCore),
    set_paused: unsafe extern "C" fn(*mut KomaCore, i32),
    seek: unsafe extern "C" fn(*mut KomaCore, i64),
    step: unsafe extern "C" fn(*mut KomaCore, i32),
    skip_key: unsafe extern "C" fn(*mut KomaCore, i32),
    set_range: unsafe extern "C" fn(*mut KomaCore, i64, i64),
    resize: unsafe extern "C" fn(*mut KomaCore, u32, u32),
    set_view: unsafe extern "C" fn(*mut KomaCore, *const KomaView),
    set_colors: unsafe extern "C" fn(*mut KomaCore, *const KomaColors),
    set_option: unsafe extern "C" fn(*mut KomaCore, u32, u32),
    get_option: unsafe extern "C" fn(*mut KomaCore, u32) -> u32,
    snapshot: unsafe extern "C" fn(*mut KomaCore, *mut KomaSnapshot),
    tracks: unsafe extern "C" fn(*mut KomaCore, i32, *mut KomaTrack, u32) -> u32,
    select_track: unsafe extern "C" fn(*mut KomaCore, i32, i32),
    add_tracks: unsafe extern "C" fn(*mut KomaCore, i32, *const c_char) -> i32,
    chapters: unsafe extern "C" fn(*mut KomaCore, *mut KomaChapter, u32) -> u32,
    details: unsafe extern "C" fn(*mut KomaCore, *mut c_char, u32) -> u32,
    save_png: unsafe extern "C" fn(*mut KomaCore, *const c_char) -> i32,
    thumbnail: unsafe extern "C" fn(*mut KomaCore, i64, u32, *mut u8, u32, *mut u32, *mut u32) -> u32,
}

const LIBRARY: &str = "koma_core.dll";

/// Everything the core holds pointers to. Lives until the core has been destroyed.
struct Shared {
    host: Arc<dyn Host>,
    sound: Arc<Sound>,
}

pub struct RealCore {
    table: Table,
    core: NonNull<KomaCore>,
    _host: Box<KomaHost>,
    _shared: Box<Shared>,
}

// The header lets commands come from any thread; they take effect on the core's own threads.
unsafe impl Send for RealCore {}
unsafe impl Sync for RealCore {}

impl RealCore {
    /// Load the library and create a core that presents into `hwnd`. Errors are sentences for the viewer.
    /// `runtime` is the folder with NVIDIA's libraries, which can be empty.
    pub fn load(runtime: &Path, hwnd: HWND, host: Arc<dyn Host>, sound: Arc<Sound>) -> Result<Self, NoCore> {
        if !can_run_here() {
            return Err(NoCore::Lacks(Lack::Processor));
        }
        // A file that is not there, one that is damaged, or one of another version: the same remedy for each.
        let unusable = |why: &str| {
            crate::log::error(&format!("{LIBRARY} cannot be used: {why}"));
            NoCore::Other(words::part_is_missing(LIBRARY))
        };
        let (api, is_ready) = unsafe {
            let library = LoadLibraryExW(
                &HSTRING::from(program::part(LIBRARY).as_os_str()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .map_err(|e| unusable(&e.to_string()))?;
            let entry =
                GetProcAddress(library, s!("koma_get_api")).ok_or_else(|| unusable("no koma_get_api"))?;
            let is_ready =
                GetProcAddress(library, s!("koma_ready")).ok_or_else(|| unusable("no koma_ready"))?;
            let entry: KomaGetApi = std::mem::transmute(entry);
            let is_ready: KomaIsReady = std::mem::transmute(is_ready);
            (entry(ffi::ABI_VERSION).as_ref(), is_ready)
        };
        let other_version = || unusable("another version");
        let api = api.ok_or_else(other_version)?;
        if api.version != ffi::ABI_VERSION || (api.size as usize) < size_of::<KomaApi>() {
            return Err(other_version());
        }
        let table = Table::checked(api).ok_or_else(other_version)?;

        // The core reads this only while it is made.
        let runtime = c_path(runtime);
        let shared = Box::new(Shared { host, sound });
        let host = Box::new(KomaHost {
            ctx: &*shared as *const Shared as *mut c_void,
            hwnd: hwnd.0,
            runtime_dir: runtime.as_ptr(),
            audio: shared.sound.sink(),
            notify: on_notify,
            subtitle: on_subtitle,
            log: on_log,
        });
        let core = NonNull::new(unsafe { (table.create)(&*host) }).ok_or_else(|| {
            let lack = match unsafe { is_ready() } {
                ffi::NO_CARD => Lack::Card,
                ffi::OLD_DRIVER => Lack::NewDriver,
                ffi::OLD_CARD => Lack::NewCard,
                _ => return NoCore::Other(words::NO_PICTURES.into()),
            };
            NoCore::Lacks(lack)
        })?;
        Ok(RealCore { table, core, _host: host, _shared: shared })
    }
}

/// The core is compiled for these processors (x86-64-v3). Loading it on an older one would end the program without a word.
fn can_run_here() -> bool {
    use std::arch::is_x86_feature_detected as has;
    has!("avx2")
        && has!("fma")
        && has!("bmi1")
        && has!("bmi2")
        && has!("lzcnt")
        && has!("movbe")
        && has!("f16c")
}

impl Drop for RealCore {
    fn drop(&mut self) {
        unsafe { (self.table.destroy)(self.core.as_ptr()) }
    }
}

unsafe extern "C" fn on_notify(ctx: *mut c_void, events: u32) {
    (*(ctx as *const Shared)).host.notify(events);
}

unsafe extern "C" fn on_subtitle(
    ctx: *mut c_void,
    track: i32,
    start_ns: i64,
    end_ns: i64,
    text: *const c_char,
) {
    if !text.is_null() {
        let text = CStr::from_ptr(text).to_string_lossy();
        (*(ctx as *const Shared)).host.subtitle(track, start_ns, end_ns, &text);
    }
}

unsafe extern "C" fn on_log(ctx: *mut c_void, level: i32, line: *const c_char) {
    if !line.is_null() {
        (*(ctx as *const Shared)).host.log(level, &CStr::from_ptr(line).to_string_lossy());
    }
}

/// UTF-8 for the C side. Neither a path on Windows nor an address contains NUL.
fn c_text(text: &str) -> CString {
    CString::new(text).unwrap_or_default()
}

fn c_path(path: &Path) -> CString {
    c_text(&path.to_string_lossy())
}

/// Read a list whose length the core tells with every call.
fn list<T>(expected: usize, read: impl Fn(*mut T, u32) -> u32) -> Vec<T> {
    let mut found: Vec<T> = Vec::with_capacity(expected);
    loop {
        let capacity = found.capacity() as u32;
        let count = read(found.as_mut_ptr(), capacity);
        if count <= capacity {
            // The core has written this many entries.
            unsafe { found.set_len(count as usize) };
            return found;
        }
        found = Vec::with_capacity(count as usize);
    }
}

fn text<const N: usize>(field: &[c_char; N]) -> String {
    let bytes: Vec<u8> = field.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn play_state(raw: i32) -> PlayState {
    match raw {
        1 => PlayState::Opening,
        2 => PlayState::Playing,
        3 => PlayState::Paused,
        4 => PlayState::Ended,
        5 => PlayState::Failed,
        _ => PlayState::Empty,
    }
}

fn stage(raw: i32) -> Stage {
    match raw {
        1 => Stage::Loading,
        2 => Stage::Active,
        3 => Stage::Idle,
        4 => Stage::Unavailable,
        _ => Stage::Off,
    }
}

fn traits(bits: u32) -> Traits {
    let has = |bit: u32| bits & bit != 0;
    Traits {
        video: has(ffi::HAS_VIDEO),
        cover: has(ffi::HAS_COVER),
        sound: has(ffi::HAS_SOUND),
        remote: has(ffi::IS_REMOTE),
        live: has(ffi::IS_LIVE),
        waiting: has(ffi::IS_WAITING),
        interlaced: has(ffi::IS_INTERLACED),
    }
}

impl From<&KomaTrack> for Track {
    fn from(raw: &KomaTrack) -> Track {
        Track {
            id: raw.id,
            selected: raw.selected != 0,
            drawn: raw.flags & ffi::TRACK_DRAWN != 0,
            added: raw.flags & ffi::TRACK_ADDED != 0,
            forced: raw.flags & ffi::TRACK_FORCED != 0,
            language: text(&raw.language),
            title: text(&raw.title),
            codec: text(&raw.codec),
        }
    }
}

impl From<&View> for KomaView {
    fn from(view: &View) -> KomaView {
        let (shape_w, shape_h) = view.shape.unwrap_or((0, 0));
        KomaView {
            fit: view.fit as u32,
            shape_w,
            shape_h,
            zoom: view.zoom,
            off_x: view.off.0,
            off_y: view.off.1,
            turn: view.turn,
            mirror: view.mirror.sideways as u32 | (view.mirror.upside_down as u32) << 1,
        }
    }
}

impl From<&KomaSnapshot> for Snapshot {
    fn from(raw: &KomaSnapshot) -> Self {
        Snapshot {
            state: play_state(raw.state),
            serial: raw.serial,
            file: raw.file,
            traits: traits(raw.traits),
            position_ns: raw.position_ns,
            duration_ns: raw.duration_ns,
            video: (raw.video_width, raw.video_height),
            shown: (raw.shown_width, raw.shown_height),
            place: PixelRect {
                x: raw.place_x,
                y: raw.place_y,
                width: raw.place_width,
                height: raw.place_height,
            },
            source_mhz: raw.source_mhz,
            refresh_mhz: raw.refresh_mhz,
            output_mhz: raw.output_mhz,
            hold_vsyncs: raw.hold_vsyncs,
            smooth: stage(raw.smooth_stage),
            upscale: stage(raw.upscale_stage),
            neural: stage(raw.neural_stage),
            smooth_level: raw.smooth_level,
            ms: StageTimes {
                decode: raw.ms_decode,
                smooth: raw.ms_smooth,
                upscale: raw.ms_upscale,
                neural: raw.ms_neural,
                output: raw.ms_output,
            },
            gpu_budget: raw.gpu_budget,
            ready_frames: raw.ready_frames,
            ready_capacity: raw.ready_capacity,
            flips: raw.flips,
            late_flips: raw.late_flips,
            skipped_frames: raw.skipped_frames,
            av_error_ns: raw.av_error_ns,
            codec: text(&raw.codec),
            color: text(&raw.color),
            display_gpu: text(&raw.display_gpu),
            work_gpu: text(&raw.work_gpu),
            error: text(&raw.error),
        }
    }
}

impl Core for RealCore {
    fn open(&self, source: &Source) {
        let path = c_text(&source.path);
        let sound = source.sound.as_deref().map(c_text);
        let headers = c_text(&source.headers);
        let raw = KomaSource {
            path: path.as_ptr(),
            sound: sound.as_ref().map_or(std::ptr::null(), |sound| sound.as_ptr()),
            headers: if source.headers.is_empty() { std::ptr::null() } else { headers.as_ptr() },
            start_ns: source.start_ns,
            paused: source.paused as i32,
            reserved: 0,
        };
        unsafe { (self.table.open)(self.core.as_ptr(), &raw) }
    }

    fn close(&self) {
        unsafe { (self.table.close)(self.core.as_ptr()) }
    }

    fn set_paused(&self, paused: bool) {
        unsafe { (self.table.set_paused)(self.core.as_ptr(), paused as i32) }
    }

    fn seek(&self, position_ns: i64) {
        unsafe { (self.table.seek)(self.core.as_ptr(), position_ns) }
    }

    fn step(&self, frames: i32) {
        unsafe { (self.table.step)(self.core.as_ptr(), frames) }
    }

    fn skip_key(&self, direction: i32) {
        unsafe { (self.table.skip_key)(self.core.as_ptr(), direction) }
    }

    fn set_range(&self, from_ns: Option<i64>, to_ns: Option<i64>) {
        unsafe { (self.table.set_range)(self.core.as_ptr(), from_ns.unwrap_or(-1), to_ns.unwrap_or(-1)) }
    }

    fn resize(&self, width: u32, height: u32) {
        unsafe { (self.table.resize)(self.core.as_ptr(), width, height) }
    }

    fn set_view(&self, view: &View) {
        unsafe { (self.table.set_view)(self.core.as_ptr(), &KomaView::from(view)) }
    }

    fn set_colors(&self, colors: &Colors) {
        let Colors { brightness, contrast, saturation, hue, gamma } = *colors;
        let raw = KomaColors { brightness, contrast, saturation, hue, gamma };
        unsafe { (self.table.set_colors)(self.core.as_ptr(), &raw) }
    }

    fn set_option(&self, option: Opt, value: i32) {
        unsafe { (self.table.set_option)(self.core.as_ptr(), option as u32, value as u32) }
    }

    fn get_option(&self, option: Opt) -> i32 {
        unsafe { (self.table.get_option)(self.core.as_ptr(), option as u32) as i32 }
    }

    fn snapshot(&self) -> Snapshot {
        let mut raw = MaybeUninit::<KomaSnapshot>::zeroed();
        let raw = unsafe {
            (self.table.snapshot)(self.core.as_ptr(), raw.as_mut_ptr());
            raw.assume_init()
        };
        Snapshot::from(&raw)
    }

    fn tracks(&self, kind: TrackKind) -> Vec<Track> {
        let read =
            |out, capacity| unsafe { (self.table.tracks)(self.core.as_ptr(), kind as i32, out, capacity) };
        list(32, read).iter().map(Track::from).collect()
    }

    fn select_track(&self, kind: TrackKind, id: i32) {
        unsafe { (self.table.select_track)(self.core.as_ptr(), kind as i32, id) }
    }

    fn add_tracks(&self, kind: TrackKind, path: &Path) -> Option<i32> {
        let path = c_path(path);
        let first = unsafe { (self.table.add_tracks)(self.core.as_ptr(), kind as i32, path.as_ptr()) };
        (first >= 0).then_some(first)
    }

    fn chapters(&self) -> Vec<Chapter> {
        let read = |out, capacity| unsafe { (self.table.chapters)(self.core.as_ptr(), out, capacity) };
        let chapter = |raw: &KomaChapter| Chapter { start_ns: raw.start_ns, title: text(&raw.title) };
        list(64, read).iter().map(chapter).collect()
    }

    fn details(&self) -> Vec<Detail> {
        let read = |out, capacity| unsafe { (self.table.details)(self.core.as_ptr(), out, capacity) };
        let bytes: Vec<u8> = list(8192, read).into_iter().map(|c: c_char| c as u8).collect();
        let text = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
        read_details(&String::from_utf8_lossy(text))
    }

    fn save_png(&self, path: &Path) -> bool {
        let path = c_path(path);
        unsafe { (self.table.save_png)(self.core.as_ptr(), path.as_ptr()) != 0 }
    }

    fn thumbnail(&self, position_ns: i64, max_width: u32) -> Option<Picture> {
        // Tall enough for a video in portrait format.
        let mut bgra = vec![0u8; (max_width * max_width * 2 * 4) as usize];
        let (mut width, mut height) = (0u32, 0u32);
        let written = unsafe {
            (self.table.thumbnail)(
                self.core.as_ptr(),
                position_ns,
                max_width,
                bgra.as_mut_ptr(),
                bgra.len() as u32,
                &mut width,
                &mut height,
            )
        };
        let size = width as usize * height as usize * 4;
        if size == 0 || size > written as usize || size > bgra.len() {
            return None;
        }
        bgra.truncate(size);
        Some(Picture { width, height, bgra })
    }
}
