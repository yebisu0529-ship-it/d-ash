// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! A core that plays nothing but behaves like one: position, stages, statistics, tracks, and subtitles all
//! move the way a real file would make them. Tests, `--demo`, and the screenshots use it.

use super::demo_film::{self, KEY_EVERY};
use super::painting::{self, Scene};
use super::{
    ADDED_TRACKS, Chapter, Colors, Core, Detail, Host, Opt, Picture, PlayState, Snapshot, Source, Stage,
    StageTimes, Track, TrackKind, View, demo_screen, event,
};
use crate::time::{MS, SECOND};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::Foundation::HWND;

pub use super::demo_film::DemoFile;

/// Nanoseconds now. The real clock in the program, a set one in tests.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

const REFRESH_MHZ: u32 = 359_980;
const OPENING_TIME: i64 = 120 * MS;
const LOADING_TIME: i64 = 1500 * MS;
/// DLSS 5 loads when it is switched on for the first time.
const NEURAL_LOADING_TIME: i64 = 4 * SECOND;
/// A slow film waits this long for its data.
const WAITING_TIME: i64 = 3 * SECOND;

const CUES: [(i64, i64, &str); 4] = [
    (2, 6, "ここから海まで、歩いて十分。"),
    (7, 12, "昼の光はきれいだけど、\\N字幕には{\\i1}いちばん{\\i0}厳しい。"),
    (40, 46, "昼の光はきれいだけど、\\N字幕には{\\i1}いちばん{\\i0}厳しい。"),
    (50, 54, "{\\an8}上に出る字幕もある。"),
];

struct State {
    file: Option<DemoFile>,
    paused: bool,
    ended: bool,
    opened_at: i64,
    /// Position at `anchor_at`; it moves on from there while playing.
    anchor_ns: i64,
    anchor_at: i64,
    /// The part that is repeated, as long as playing has not left it behind.
    range: (Option<i64>, Option<i64>),
    serial: u32,
    /// Calls of `open`.
    opens: u32,
    window: (u32, u32),
    view: View,
    colors: Colors,
    options: [i32; Opt::COUNT],
    tracks: Vec<(TrackKind, Track)>,
    announced: u32,
    overloaded: bool,
    without_upscaling: bool,
    neural_since: Option<i64>,
}

pub struct DemoCore {
    host: Arc<dyn Host>,
    clock: Clock,
    file: DemoFile,
    state: Mutex<State>,
}

impl DemoCore {
    pub fn new(host: Arc<dyn Host>, clock: Clock, file: DemoFile) -> DemoCore {
        let mut options = [0; Opt::COUNT];
        options[Opt::Speed as usize] = 1000;
        options[Opt::SmoothMaxHz as usize] = 120;
        options[Opt::CompareAt as usize] = 500;
        options[Opt::Deinterlace as usize] = 1;
        options[Opt::SubtitleSize as usize] = 1000;
        DemoCore {
            host,
            clock,
            file,
            state: Mutex::new(State {
                file: None,
                paused: false,
                ended: false,
                opened_at: 0,
                anchor_ns: 0,
                anchor_at: 0,
                range: (None, None),
                serial: 0,
                opens: 0,
                window: (0, 0),
                view: View::default(),
                colors: Colors::default(),
                options,
                tracks: Vec::new(),
                announced: 0,
                overloaded: false,
                without_upscaling: false,
                neural_since: None,
            }),
        }
    }

    /// A demo core that lives on the real clock and shows its painted scene in the window.
    pub fn start(host: Arc<dyn Host>, hwnd: HWND, file: DemoFile) -> Arc<DemoCore> {
        let core = Arc::new(DemoCore::new(host, Arc::new(crate::time::now), file));
        demo_screen::start(Arc::downgrade(&core), hwnd);
        core
    }

    pub fn window(&self) -> (u32, u32) {
        self.lock().window
    }

    pub fn scene(&self) -> Scene {
        self.file.scene
    }

    #[cfg(test)]
    pub fn colors(&self) -> Colors {
        self.lock().colors
    }

    pub fn view(&self) -> View {
        self.lock().view
    }

    #[cfg(test)]
    pub fn range(&self) -> (Option<i64>, Option<i64>) {
        self.lock().range
    }

    /// Behave as if the graphics card were too busy for the chosen smooth level.
    pub fn set_overloaded(&self, overloaded: bool) {
        self.lock().overloaded = overloaded;
    }

    /// Behave like the core that starts when NVIDIA's libraries have come.
    #[cfg(test)]
    pub fn bring_parts(&self) {
        if let Some(file) = &mut self.lock().file {
            file.with_parts = true;
        }
    }

    /// Behave as if this graphics card could not enlarge the picture.
    pub fn set_without_upscaling(&self) {
        self.lock().without_upscaling = true;
    }

    /// Let time pass: announce what has changed since the last call. The core that `--demo` uses does this
    /// on its own thread.
    pub fn tick(&self) {
        let now = (self.clock)();
        let mut state = self.lock();
        let Some(file) = state.file.filter(|file| !file.kind.broken) else { return };
        let mut events = 0;
        let mut announce = |state: &mut State, bit: u32, events_now: u32| {
            if state.announced & bit == 0 {
                state.announced |= bit;
                events |= events_now;
            }
        };
        if now >= state.opened_at + OPENING_TIME {
            announce(&mut state, 1, event::STATE | event::MEDIA | event::STAGES);
        }
        if now >= state.opened_at + LOADING_TIME {
            announce(&mut state, 2, event::STAGES);
        }
        if state.neural_since.is_some_and(|since| now >= since + NEURAL_LOADING_TIME) {
            announce(&mut state, 4, event::STAGES);
        }
        if let Some(next) = state.turning_point(&file, now) {
            match next {
                Turn::GoTo(place) => state.anchor(place, now),
                Turn::End => {
                    state.anchor(file.duration_ns, now);
                    state.ended = true;
                    events |= event::ENDED;
                }
            }
            state.serial += 1;
            events |= event::STATE;
        }
        drop(state);
        if events != 0 {
            self.host.notify(events);
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Change the state and tell the shell about it.
    fn change(&self, change: impl FnOnce(&mut State, i64)) {
        let now = (self.clock)();
        let mut state = self.lock();
        if state.file.is_none() {
            return;
        }
        change(&mut state, now);
        state.serial += 1;
        drop(state);
        self.host.notify(event::STATE);
    }

    /// Send the lines of the selected subtitles.
    fn send_cues(&self) {
        let state = self.lock();
        let chosen = |(kind, track): &&(TrackKind, Track)| *kind == TrackKind::Subtitle && track.selected;
        let Some(track) = state.tracks.iter().find(chosen).map(|(_, track)| track.clone()) else { return };
        drop(state);
        for (start, end, text) in CUES {
            let text = if demo_film::is_pictures(&track.codec) { "" } else { text };
            self.host.subtitle(track.id, start * SECOND, end * SECOND, text);
        }
    }
}

/// What happens when playing reaches the end of the film or of the repeated part.
enum Turn {
    GoTo(i64),
    End,
}

impl State {
    fn position(&self, now: i64) -> i64 {
        let slow = self.file.is_some_and(|file| file.kind.slow);
        let started = self.opened_at + OPENING_TIME + if slow { WAITING_TIME } else { 0 };
        if self.paused || self.ended || now < started {
            return self.anchor_ns;
        }
        let speed = self.options[Opt::Speed as usize] as i128;
        self.anchor_ns + ((now - self.anchor_at.max(started)) as i128 * speed / 1000) as i64
    }

    fn turning_point(&self, file: &DemoFile, now: i64) -> Option<Turn> {
        if self.paused || self.ended {
            return None;
        }
        let position = self.position(now);
        let (from, to) = self.range;
        let repeats = from.is_some() || to.is_some();
        let end = to.unwrap_or(file.duration_ns);
        // Whoever has jumped behind the part is out of it.
        if repeats && end > 0 && self.anchor_ns < end && position >= end {
            return Some(Turn::GoTo(from.unwrap_or(0)));
        }
        if file.duration_ns == 0 || position < file.duration_ns {
            return None;
        }
        Some(if self.option(Opt::Loop) == 1 { Turn::GoTo(0) } else { Turn::End })
    }

    fn anchor(&mut self, position_ns: i64, now: i64) {
        self.anchor_ns = position_ns;
        self.anchor_at = now;
    }

    fn option(&self, option: Opt) -> i32 {
        self.options[option as usize]
    }

    /// Who draws a subtitle track depends on the options.
    fn mark_drawn(&mut self) {
        let plain = self.option(Opt::SubtitlePlain) == 1;
        for (_, track) in self.tracks.iter_mut().filter(|(kind, _)| *kind == TrackKind::Subtitle) {
            track.drawn = demo_film::is_drawn(&track.codec, plain);
        }
    }
}

/// A steady value that trembles a little, the same way for the same moment.
fn tremble(value: f32, amount: f32, seed: i64) -> f32 {
    let wave = (seed as f32 * 1.7).sin() + (seed as f32 * 0.61 + 1.0).sin() * 0.6;
    value * (1.0 + amount * wave / 1.6)
}

/// Picture minus sound: a slow wander with a little noise on top, below a millisecond.
fn av_error(position_ns: i64) -> i64 {
    let t = position_ns as f64 / 1e9;
    let wander = 0.32 * (t * 0.9).sin() + 0.18 * (t * 2.3 + 1.0).sin() + 0.12;
    let step = position_ns / (60 * MS);
    let noise = (step.wrapping_mul(1_103_515_245).wrapping_add(12_345) >> 8 & 0xff) as f64 / 255.0 - 0.5;
    ((wander + noise * 0.22) * 1e6) as i64
}

impl Core for DemoCore {
    fn open(&self, source: &Source) {
        let now = (self.clock)();
        let file = self.file.named(&source.path);
        let mut state = self.lock();
        state.file = Some(file);
        state.paused = source.paused;
        state.ended = false;
        state.opened_at = now;
        state.anchor(source.start_ns, now);
        state.range = (None, None);
        state.serial += 1;
        state.opens += 1;
        state.announced = 0;
        // Whatever was chosen before belongs to the last call.
        state.tracks = file.tracks();
        state.mark_drawn();
        drop(state);
        if file.kind.broken {
            self.host.notify(event::STATE);
        }
    }

    fn close(&self) {
        self.change(|state, _| state.file = None);
    }

    fn set_paused(&self, paused: bool) {
        self.change(|state, now| {
            let position = state.position(now);
            state.anchor(position, now);
            state.paused = paused;
        });
    }

    fn seek(&self, position_ns: i64) {
        self.change(|state, now| {
            let Some(file) = state.file.filter(|file| !file.kind.live) else { return };
            state.anchor(position_ns.clamp(0, file.duration_ns), now);
            state.ended = false;
        });
    }

    fn step(&self, frames: i32) {
        let frame = 1_000_000 * MS / self.file.source_mhz as i64;
        self.change(|state, now| {
            let position = state.position(now) + frames as i64 * frame;
            state.anchor(position.max(0), now);
            state.paused = true;
            state.ended = false;
        });
    }

    fn skip_key(&self, direction: i32) {
        self.change(|state, now| {
            let Some(file) = state.file.filter(|file| !file.kind.live) else { return };
            let position = state.position(now);
            let next = match direction {
                1 => (position / KEY_EVERY + 1) * KEY_EVERY,
                // Like a player that looks for the picture before the present one.
                _ => (position - 1).max(0) / KEY_EVERY * KEY_EVERY,
            };
            if next < file.duration_ns {
                state.anchor(next, now);
                state.ended = false;
            }
        });
    }

    fn set_range(&self, from_ns: Option<i64>, to_ns: Option<i64>) {
        self.change(|state, now| {
            let position = state.position(now);
            // Whoever sets the end where the film is now wants to hear the part from its beginning.
            let just_over = to_ns.is_some_and(|to| (to..to + SECOND).contains(&position));
            state.anchor(if just_over { from_ns.unwrap_or(0) } else { position }, now);
            state.range = (from_ns, to_ns);
        });
    }

    fn resize(&self, width: u32, height: u32) {
        self.lock().window = (width, height);
    }

    fn set_view(&self, view: &View) {
        self.lock().view = *view;
    }

    fn set_colors(&self, colors: &Colors) {
        self.lock().colors = *colors;
    }

    fn set_option(&self, option: Opt, value: i32) {
        let now = (self.clock)();
        let mut state = self.lock();
        let position = state.position(now);
        state.anchor(position, now);
        state.options[option as usize] = value;
        if option == Opt::Neural && value > 0 {
            state.neural_since.get_or_insert(now);
        }
        state.mark_drawn();
        drop(state);
        if option == Opt::SubtitlePlain {
            self.send_cues();
        }
        self.host.notify(event::STAGES);
    }

    fn get_option(&self, option: Opt) -> i32 {
        self.lock().option(option)
    }

    fn snapshot(&self) -> Snapshot {
        let now = (self.clock)();
        let state = self.lock();
        let blank = Snapshot { serial: state.serial, file: state.opens, ..Snapshot::default() };
        let Some(file) = state.file else { return blank };
        if file.kind.broken {
            let error = "avformat_open_input: Invalid data found when processing input".to_string();
            return Snapshot { state: PlayState::Failed, error, ..blank };
        }
        if now < state.opened_at + OPENING_TIME {
            return Snapshot { state: PlayState::Opening, ..blank };
        }
        let loaded = now >= state.opened_at + LOADING_TIME;
        let position =
            state.position(now).min(if file.duration_ns > 0 { file.duration_ns } else { i64::MAX });
        let mut traits = file.traits();
        traits.waiting =
            file.kind.slow && !state.paused && now < state.opened_at + OPENING_TIME + WAITING_TIME;

        let place = state.view.place((file.width, file.height), state.window);
        let stage = |option: Opt, needed: bool| match state.option(option) {
            0 => Stage::Off,
            _ if !file.with_parts => Stage::Unavailable,
            _ if !loaded => Stage::Loading,
            _ if !needed => Stage::Idle,
            _ => Stage::Active,
        };
        let smooth = stage(Opt::Smooth, traits.video);
        let upscale = match state.without_upscaling {
            true => Stage::Unavailable,
            false => stage(Opt::Upscale, place.width > file.width as i32),
        };
        let neural_loaded = state.neural_since.is_some_and(|since| now >= since + NEURAL_LOADING_TIME);
        let neural = match state.option(Opt::Neural) {
            0 => Stage::Off,
            _ if !file.with_parts => Stage::Unavailable,
            _ if !neural_loaded => Stage::Loading,
            _ => Stage::Active,
        };
        let wanted = state.option(Opt::Smooth) as u32;
        let level = if state.overloaded { wanted.min(1) } else { wanted };
        let fastest = state.option(Opt::SmoothMaxHz).max(1) as u32 * 1000;
        let hold = REFRESH_MHZ.div_ceil(fastest + fastest / 1000);
        let output_mhz = if smooth == Stage::Active { REFRESH_MHZ / hold } else { file.source_mhz };

        let moment = position / (250 * MS);
        let ms = StageTimes {
            decode: tremble(0.6, 0.06, moment),
            smooth: tremble([0.0, 1.1, 2.6, 4.9][level.min(3) as usize], 0.03, moment + 5),
            upscale: tremble(
                [0.0, 1.1, 1.9, 1.3][state.option(Opt::Upscale).clamp(0, 3) as usize],
                0.03,
                moment + 9,
            ),
            neural: if neural == Stage::Active { tremble(4.2, 0.03, moment + 2) } else { 0.0 },
            output: 0.2,
        };
        // Generated frames cost interpolation, source frames cost decoding and upscaling, all cost output.
        let source = file.source_mhz as f32 / 1000.0;
        let output = output_mhz as f32 / 1000.0;
        let per_source_frame = ms.decode + ms.neural + ms.upscale;
        let busy = source * per_source_frame + (output - source) * ms.smooth + output * ms.output;
        let played = (position - state.anchor_ns).max(0) + 30 * SECOND;
        let flips = (played as f64 / 1e9 * output as f64) as u64;
        Snapshot {
            state: if state.ended {
                PlayState::Ended
            } else if state.paused {
                PlayState::Paused
            } else {
                PlayState::Playing
            },
            traits,
            position_ns: position,
            duration_ns: file.duration_ns,
            video: state.view.seen((file.width, file.height)),
            shown: (place.width as u32, place.height as u32),
            place,
            source_mhz: file.source_mhz,
            refresh_mhz: REFRESH_MHZ,
            output_mhz,
            hold_vsyncs: if smooth == Stage::Active { hold } else { 0 },
            smooth,
            upscale,
            neural,
            smooth_level: level,
            ms,
            gpu_budget: busy / 1000.0 * if state.overloaded { 2.9 } else { 1.0 },
            ready_frames: if state.overloaded { 11 } else { 28 + (moment % 4) as u32 },
            ready_capacity: 32,
            flips,
            late_flips: if state.overloaded { 7 } else { 0 },
            skipped_frames: 0,
            av_error_ns: av_error(position),
            codec: if traits.video { "h264".into() } else { String::new() },
            color: if traits.video { "bt709".into() } else { String::new() },
            display_gpu: "NVIDIA GeForce RTX 5070".into(),
            work_gpu: "NVIDIA GeForce RTX 4060".into(),
            ..blank
        }
    }

    fn tracks(&self, kind: TrackKind) -> Vec<Track> {
        self.lock().tracks.iter().filter(|(k, _)| *k == kind).map(|(_, track)| track.clone()).collect()
    }

    fn select_track(&self, kind: TrackKind, id: i32) {
        for (k, track) in &mut self.lock().tracks {
            if *k == kind {
                track.selected = track.id == id;
            }
        }
        if kind == TrackKind::Subtitle {
            self.send_cues();
        }
    }

    fn add_tracks(&self, kind: TrackKind, path: &Path) -> Option<i32> {
        let mut state = self.lock();
        state.file?;
        let last = state.tracks.iter().map(|(_, track)| track.id / ADDED_TRACKS).max().unwrap_or(0);
        let id = (last + 1) * ADDED_TRACKS;
        let track = demo_film::track_from(path, id)?;
        state.tracks.push((kind, track));
        state.mark_drawn();
        drop(state);
        self.host.notify(event::MEDIA);
        Some(id)
    }

    fn chapters(&self) -> Vec<Chapter> {
        self.lock().file.map_or(Vec::new(), |file| file.chapters())
    }

    fn details(&self) -> Vec<Detail> {
        let state = self.lock();
        state.file.map_or(Vec::new(), |file| file.details(&state.tracks))
    }

    fn save_png(&self, path: &Path) -> bool {
        let (seconds, shown) = {
            let snapshot = self.snapshot();
            (snapshot.position_ns as f32 / 1e9, snapshot.shown)
        };
        if shown.0 == 0 || shown.1 == 0 {
            return false;
        }
        let picture = painting::paint(self.file.scene, shown.0, shown.1, seconds, 1.0);
        crate::png::write(path, &picture).is_ok()
    }

    fn thumbnail(&self, position_ns: i64, max_width: u32) -> Option<Picture> {
        let file = self.lock().file.filter(|file| file.traits().video && !file.kind.remote)?;
        let height = max_width * file.height / file.width;
        // The day passes through the video, so every place has its own picture.
        let seconds = position_ns as f32 / 1e9;
        Some(painting::paint(file.scene, max_width, height.max(1), seconds * 8.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};

    /// Notes the lines of subtitles that the core sends.
    #[derive(Default)]
    struct Listener(Mutex<Vec<(i32, String)>>);

    impl Host for Listener {
        fn notify(&self, _events: u32) {}
        fn subtitle(&self, track: i32, _start_ns: i64, _end_ns: i64, text: &str) {
            self.0.lock().unwrap().push((track, text.to_string()));
        }
        fn log(&self, _level: i32, _line: &str) {}
    }

    struct Stage {
        core: DemoCore,
        heard: Arc<Listener>,
        time: Arc<AtomicI64>,
    }

    fn open(name: &str) -> Stage {
        let (time, heard) = (Arc::new(AtomicI64::new(0)), Arc::new(Listener::default()));
        let clock = time.clone();
        let core = DemoCore::new(
            heard.clone(),
            Arc::new(move || clock.load(Ordering::Relaxed)),
            DemoFile::default(),
        );
        core.resize(1600, 900);
        core.open(&Source { path: name.into(), ..Source::default() });
        let stage = Stage { core, heard, time };
        stage.wait(OPENING_TIME);
        stage
    }

    impl Stage {
        fn wait(&self, ns: i64) {
            for _ in 0..ns / (10 * MS) {
                self.time.fetch_add(10 * MS, Ordering::Relaxed);
                self.core.tick();
            }
        }

        fn seconds(&self) -> f64 {
            self.core.snapshot().position_ns as f64 / 1e9
        }
    }

    #[test]
    fn a_part_is_repeated_until_somebody_jumps_behind_it() {
        let stage = open("film.mkv");
        stage.core.set_range(Some(2 * SECOND), Some(4 * SECOND));
        stage.wait(5 * SECOND);
        assert!((stage.seconds() - 3.0).abs() < 0.05, "{}", stage.seconds());
        stage.core.seek(10 * SECOND);
        stage.wait(SECOND);
        assert!((stage.seconds() - 11.0).abs() < 0.05);
        stage.core.set_range(None, None);
        stage.core.seek(3 * SECOND);
        stage.wait(2 * SECOND);
        assert!((stage.seconds() - 5.0).abs() < 0.05, "no longer repeated");
    }

    #[test]
    fn a_name_says_what_a_file_is_like() {
        let song = open("C:/film/song.flac").core.snapshot();
        assert_eq!((song.traits.video, song.traits.cover, song.video), (false, false, (0, 0)));
        assert!(open("album.flac").core.snapshot().traits.cover);
        let far = open("https://example.org/slow.mp4");
        assert!(far.core.snapshot().traits.remote && far.core.snapshot().traits.waiting);
        assert!(far.core.thumbnail(SECOND, 100).is_none());
        far.wait(5 * SECOND);
        assert!(!far.core.snapshot().traits.waiting);
        assert!((far.seconds() - 2.0).abs() < 0.05, "it began to play after three seconds");
        let live = open("live.ts");
        live.core.seek(60 * SECOND);
        live.wait(SECOND);
        assert!(live.seconds() < 2.0 && live.core.snapshot().duration_ns == 0);
    }

    #[test]
    fn who_draws_the_subtitles_follows_the_option() {
        let stage = open("film.mkv");
        let drawn =
            |core: &DemoCore| core.tracks(TrackKind::Subtitle).iter().map(|t| t.drawn).collect::<Vec<_>>();
        assert_eq!(drawn(&stage.core), [false, true, true]);
        stage.core.select_track(TrackKind::Subtitle, 5);
        assert!(stage.heard.0.lock().unwrap().iter().all(|(track, text)| *track == 5 && text.is_empty()));
        stage.core.select_track(TrackKind::Subtitle, 4);
        stage.heard.0.lock().unwrap().clear();
        stage.core.set_option(Opt::SubtitlePlain, 1);
        assert_eq!(drawn(&stage.core), [false, false, true]);
        assert_eq!(stage.heard.0.lock().unwrap().len(), CUES.len(), "the lines come again");
    }

    #[test]
    fn tracks_of_other_files_join_until_the_next_film() {
        let stage = open("film.mkv");
        let id = stage.core.add_tracks(TrackKind::Subtitle, Path::new("C:/film.en.ass")).unwrap();
        let tracks = stage.core.tracks(TrackKind::Subtitle);
        let track = tracks.iter().find(|track| track.id == id).unwrap();
        assert!(track.added && track.drawn && !track.selected && track.language == "en");
        assert!(stage.core.add_tracks(TrackKind::Audio, Path::new("broken.mka")).is_none());
        stage.core.open(&Source { path: "next.mkv".into(), ..Source::default() });
        assert_eq!(stage.core.tracks(TrackKind::Subtitle).len(), 3);
    }
}
