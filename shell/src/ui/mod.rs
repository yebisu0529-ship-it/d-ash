// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The interface as a state that events change. Nothing here touches a window, the core, or a clock:
//! [`Ui::handle`] returns what has to happen outside, and [`view::scene`] says what to draw.

pub mod actions;
pub mod choices;
mod colors;
mod commands;
mod ending;
pub mod events;
pub mod export;
mod films;
mod info;
pub mod keys;
mod lack;
pub mod layout;
mod look;
pub mod menu;
mod messages;
pub mod pages;
mod panel;
mod parts;
mod playback;
pub mod playlist;
mod pointer;
mod refusals;
pub mod rehearsal;
pub mod scene;
mod sheet;
mod shots;
pub mod tracks;
mod typing;
pub mod view;
pub mod words;

use crate::core::{Chapter, Detail, Lack, Picture, PixelRect, Snapshot, Stage};
use crate::place::Place;
use crate::settings::Favorite;
use crate::time::{MS, SECOND};
use actions::Command;
use choices::{Choices, Device, Setting};
use ending::{Armed, Promise};
use events::{Abilities, Recent};
pub use events::{Effect, Event};
use export::Working;
use films::Luggage;
use keys::Sign;
use layout::{Bar, Empty, Widths};
use look::Look;
use messages::Toast;
use pages::{Page, Pages};
use panel::Panel;
use parts::Supply;
use playback::Delays;
use playlist::{Id, Playlist};
use pointer::{Click, Grab};
use refusals::Refusals;
use scene::{Measure, Point, Rect, Size};
use sheet::Sheet;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use tracks::Tracks;
use typing::Typing;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

/// The bar disappears this long after the last movement.
const HIDE_AFTER: i64 = 1800 * MS;
/// Bright things that stay in place are dimmed after this long without input, because the monitor is an OLED.
const DIM_AFTER: i64 = 60 * SECOND;
/// Dragging along the seek bar seeks at most this often.
const SCRUB_EVERY: i64 = 40 * MS;
const STATS_EVERY: i64 = 250 * MS;
const DRIFT_EVERY: i64 = 60 * MS;
pub const DRIFT_TIME: i64 = 10 * SECOND;
const PREVIEWS_KEPT: usize = 80;
/// Films in the empty window.
const RECENTS_IN_WINDOW: usize = 5;
/// Strength of DLSS 5 in permille for each setting of its switch.
const NEURAL_STRENGTH: [i32; 4] = [0, 400, 700, 1000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    Arrow,
    MoveSplit,
    Hidden,
}

/// The film that was opened last.
#[derive(Clone, Debug, PartialEq)]
struct OpenFilm {
    place: Place,
    /// What the viewer reads.
    name: String,
}

/// A change the core has been told about but not confirmed yet.
#[derive(Clone, Copy, Debug)]
struct Wish<T> {
    value: T,
    serial: u32,
    until: i64,
}

#[derive(Clone, Debug)]
struct Stats {
    core: Snapshot,
    taken: i64,
    /// QPC time and picture minus sound in nanoseconds.
    drift: Vec<(i64, i64)>,
}

pub struct Ui {
    now: i64,
    size: Size,
    scale: f32,
    measure: Rc<dyn Measure>,
    widths: Widths,
    sign: Sign,
    double_click: i64,

    film: Option<OpenFilm>,
    /// The first film is on its way, so the empty window has nothing to say.
    expecting: bool,
    core: Snapshot,
    problem: Option<(String, String)>,
    /// Nothing can be played on this PC.
    lacks: Option<Lack>,
    play_wish: Option<Wish<bool>>,
    seek_wish: Option<Wish<i64>>,
    /// The core was asked to jump to a place that only it knows. The serial of before.
    tell_jump: Option<u32>,
    /// Data for the film has been missing since then.
    waiting_since: Option<i64>,
    /// The film behind an address is being looked for.
    resolving: bool,
    chapters: Vec<Chapter>,
    details: Vec<Detail>,
    tracks: Tracks,
    /// The core knows which subtitles belong to this film.
    subtitles_told: bool,
    delays: Delays,
    /// The core hears of the delays at this time.
    unsent_delays: Option<i64>,
    /// A and B.
    marks: (Option<i64>, Option<i64>),
    /// The core knows them. It forgets them with every film that it opens, also with the same one.
    marks_told: bool,
    look: Look,

    list: Playlist,
    /// Files that were given together with a film of the list and wait until it is open.
    luggage: HashMap<Id, Luggage>,
    /// The list goes on at this time, because the present film did not open.
    next_film_at: Option<i64>,
    /// Whether the folder has films before and after the open one.
    neighbours: (bool, bool),
    armed: Option<Armed>,
    promise: Option<Promise>,
    /// The last film has ended then, and nothing else happens after it.
    rests_since: Option<i64>,

    choices: Choices,
    speed: u32,
    compare: u32,
    split: u32,
    holding_original: bool,
    /// The key that shows the original as long as it is down.
    held_key: Option<VIRTUAL_KEY>,
    /// The last key did something, so it types nothing.
    key_was_used: bool,
    fullscreen: bool,
    /// The window has its title bar.
    framed: bool,

    recents: Vec<Recent>,
    last_list: Option<usize>,
    favorites: Vec<(String, Favorite)>,
    devices: Vec<Device>,
    fonts: Vec<String>,
    abilities: Abilities,
    icon: Option<Arc<Picture>>,

    pointer: Option<Point>,
    moved_at: i64,
    input_at: i64,
    grab: Option<Grab>,
    click: Option<Click>,
    /// The last press on a line of the colours, for a double click.
    color_pressed: Option<(i64, usize)>,
    wheel: f32,

    toast: Option<Toast>,
    /// Whether the film goes into the bin was asked, and it counts as a no at this time.
    asks_recycle: Option<i64>,
    typing: Option<Typing>,
    sheet: Option<Sheet>,
    panel: Panel,
    /// The settings window.
    pages: Option<Pages>,
    last_page: Page,
    working: Option<Working>,
    supply: Supply,
    refusals: Refusals,
    stats: Option<Stats>,
    drift: VecDeque<(i64, i64)>,
    previews: VecDeque<(i64, Arc<Picture>)>,
    preview_asked: Option<i64>,
}

impl Ui {
    pub fn new(now: i64, measure: Rc<dyn Measure>, sign: Sign, choices: Choices, double_click: i64) -> Ui {
        Ui {
            now,
            size: Size { w: 1.0, h: 1.0 },
            scale: 1.0,
            widths: Widths::measured(&*measure),
            measure,
            sign,
            double_click,
            film: None,
            expecting: false,
            core: Snapshot::default(),
            problem: None,
            lacks: None,
            play_wish: None,
            seek_wish: None,
            tell_jump: None,
            waiting_since: None,
            resolving: false,
            chapters: Vec::new(),
            details: Vec::new(),
            tracks: Tracks::default(),
            subtitles_told: false,
            delays: Delays::default(),
            unsent_delays: None,
            marks: (None, None),
            marks_told: true,
            look: Look::default(),
            list: Playlist::new(now),
            luggage: HashMap::new(),
            next_film_at: None,
            neighbours: (false, false),
            armed: None,
            promise: None,
            rests_since: None,
            choices,
            speed: 1000,
            compare: 0,
            split: 500,
            holding_original: false,
            held_key: None,
            key_was_used: false,
            fullscreen: false,
            framed: true,
            recents: Vec::new(),
            last_list: None,
            favorites: Vec::new(),
            devices: Vec::new(),
            fonts: Vec::new(),
            abilities: Abilities::default(),
            icon: None,
            pointer: None,
            moved_at: i64::MIN / 2,
            input_at: now,
            grab: None,
            click: None,
            color_pressed: None,
            wheel: 0.0,
            toast: None,
            asks_recycle: None,
            typing: None,
            sheet: None,
            panel: Panel::default(),
            pages: None,
            last_page: Page::Play,
            working: None,
            supply: Supply::default(),
            refusals: Refusals::default(),
            stats: None,
            drift: VecDeque::new(),
            previews: VecDeque::new(),
            preview_asked: None,
        }
    }

    pub fn choices(&self) -> &Choices {
        &self.choices
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn duration(&self) -> i64 {
        self.core.duration_ns
    }

    /// Permille.
    pub fn speed(&self) -> u32 {
        self.speed
    }

    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }

    pub fn has_pictures(&self) -> bool {
        self.core.traits.video
    }

    /// The open film is known to have none.
    fn has_only_sound(&self) -> bool {
        self.is_open() && self.core.traits.sound && !self.core.traits.video
    }

    /// Whether a command would do something to pictures that are not there.
    fn lacks_pictures(&self, command: Command) -> bool {
        // An export that runs is about another film.
        let runs = command == Command::ToggleExport && self.working.is_some();
        self.has_only_sound() && command.needs_pictures() && !runs
    }

    /// The picture as it is seen, at the resolution of the film.
    pub fn picture_size(&self) -> (u32, u32) {
        self.core.video
    }

    pub fn details(&self) -> &[Detail] {
        &self.details
    }

    #[cfg(test)]
    pub fn bar_layout(&self) -> Bar {
        self.bar()
    }

    /// Whether films on the pages of video sites can be found.
    pub fn has_web_helper(&self) -> bool {
        self.abilities.web_helper
    }

    #[cfg(test)]
    pub fn offers_last_list(&self) -> bool {
        self.last_list.is_some()
    }

    pub fn has_problem(&self) -> bool {
        self.problem.is_some()
    }

    pub fn list(&self) -> &Playlist {
        &self.list
    }

    pub fn handle(&mut self, now: i64, event: Event) -> Vec<Effect> {
        self.now = now;
        let mut out = Vec::new();
        if !self.calls_off(&event) {
            self.take_up(event, &mut out);
        }
        self.expire(&mut out);
        self.offer_parts();
        self.ask_for_preview(&mut out);
        self.tracks.go_to(self.subtitle_time());
        out
    }

    fn take_up(&mut self, event: Event, out: &mut Vec<Effect>) {
        match event {
            Event::Tick => self.end_countdown(out),
            Event::Resize { size, scale } => {
                (self.size, self.scale) = (size, scale);
                self.settle_panel();
            }
            Event::PointerMoved(to) => self.pointer_moved(to, out),
            Event::PointerLeft => {
                if self.grab.is_none() {
                    self.pointer = None;
                }
            }
            Event::Pressed(at, held) => self.pressed(at, held, out),
            Event::Released(at) => self.released(at, out),
            Event::CaptureLost => self.let_go(out),
            Event::RightClicked(at) => self.right_clicked(at, out),
            Event::Wheel(notches, held) => self.wheel(notches, held, out),
            Event::Key { chord, repeat } => self.key(chord, repeat, out),
            Event::KeyUp(key) => self.key_up(key, out),
            Event::Typed(c) => {
                if !self.key_was_used {
                    self.typed(c);
                }
            }
            Event::Command(command) | Event::Button(command) => {
                self.input_at = self.now;
                self.command(command, out);
            }
            Event::Touched => self.input_at = self.now,
            Event::FocusLost => {
                self.held_key = None;
                self.hold_original(false, out);
            }
            Event::Pages(event) => self.pages_event(event, out),

            // Nobody can play it here, and the window says so already.
            Event::Expecting | Event::Given(_) if self.lacks.is_some() => {}
            Event::Expecting => self.expecting = true,
            Event::Given(given) => self.given(*given, out),
            Event::Ending(ending) => self.arm(Some(ending)),
            Event::Opening(opening) => self.opening(*opening, out),
            Event::Closed => self.closed(),
            Event::OpeningAgain => {
                self.tracks.open_again();
                (self.subtitles_told, self.marks_told) = (false, false);
            }
            Event::Facts(facts) => self.learn(*facts, out),
            Event::TracksJoined { facts, from, by_viewer } => {
                self.tracks_joined(*facts, from, by_viewer, out);
            }
            Event::SubtitlesFound(files) => {
                self.tracks.files_found(files);
                // The core has to know the film before anything can be chosen for it.
                if self.subtitles_told {
                    self.settle_tracks(out);
                }
            }
            Event::Cue(track, cue) => self.tracks.line(track, cue),
            Event::Core(core) => self.core_changed(*core, out),
            Event::Ended => self.has_ended(out),
            Event::Neighbour { found: Some(film), .. } => self.found_neighbour(film, out),
            Event::Neighbour { found: None, forward } => self.no_neighbour(forward),
            Event::HasNeighbours(before, after) => self.neighbours = (before, after),
            Event::Titled { title, length_ns } => self.titled(title, length_ns),
            Event::SeekTo(to_ns) => self.jump(to_ns, out),
            Event::Problem(text, detail) => self.show_problem(text, detail),
            Event::Lacks(lack) => self.cannot_play(lack),
            Event::Resolving(on) => {
                self.resolving = on;
                self.waiting_since = on.then_some(self.now);
            }
            Event::Preview { at_ns, picture } => {
                if self.previews.len() == PREVIEWS_KEPT {
                    self.previews.pop_front();
                }
                self.previews.push_back((at_ns, picture));
                self.preview_asked = self.preview_asked.filter(|asked| *asked != at_ns);
            }
            Event::Lengths(lengths) => self.list.note_lengths(&lengths),

            Event::Notice(spans) => self.tell(spans),
            Event::Progress(spans) => {
                self.show(spans, 10 * SECOND);
            }
            Event::Export(event) => self.export_told(event),
            Event::Parts(event) => self.parts_told(event),
            Event::Refused(setting, why) => self.refused(setting, why, out),
            Event::Memories { recents, favorites, computers } => {
                (self.recents, self.favorites) = (recents, favorites);
                self.list.choose_computers(computers);
                self.expecting = false;
            }
            Event::LastList(films) => self.last_list = (films > 1).then_some(films),
            Event::HistoryIsOff => {
                self.choices.set(Setting::History, 0);
                self.act_on(Setting::History, out);
            }
            Event::Devices(devices) => self.devices = devices,
            Event::Fonts(fonts) => self.fonts = fonts,
            Event::Abilities(abilities) => self.abilities = abilities,
            Event::Icon(icon) => self.icon = Some(icon),
        }
    }

    fn expire(&mut self, out: &mut Vec<Effect>) {
        let now = self.now;
        self.play_wish.take_if(|wish| wish.until <= now);
        self.seek_wish.take_if(|wish| wish.until <= now);
        self.send_scrub(out);
        self.send_settled_delays(out);
        self.expire_messages();
        self.go_on_after_problem(out);
    }

    /// The next time something happens by itself, whether anybody sees the window or not.
    pub fn next_deed(&self) -> Option<i64> {
        self.next_film_at.into_iter().chain(self.countdown().map(|(_, at)| at)).min()
    }

    /// The next time something changes on screen by itself, apart from the position of the video.
    pub fn next_change(&self) -> Option<i64> {
        let mut times = vec![self.input_at + DIM_AFTER, self.moved_at + HIDE_AFTER];
        times.extend(self.next_message_change());
        times.extend(self.working_until());
        times.extend(self.play_wish.map(|wish| wish.until));
        times.extend(self.seek_wish.map(|wish| wish.until));
        times.extend(self.unsent_delays);
        times.extend(self.next_film_at);
        times.extend(self.parts_offered_at());
        times.extend(self.next_caption_change());
        if let Some(Grab::Seek { at_ns, sent, sent_ns, .. }) = self.grab {
            times.extend((at_ns != sent_ns).then_some(sent + SCRUB_EVERY));
        }
        if self.bar_visible() {
            let stages = [self.core.smooth, self.core.upscale, self.core.neural];
            times.extend(stages.contains(&Stage::Loading).then_some(self.now + 50 * MS));
            times.extend(self.next_position_change());
        }
        if self.choices.is(Setting::Stats) && self.is_open() && self.playing() {
            times.push(self.now + DRIFT_EVERY);
        }
        times.into_iter().filter(|time| *time > self.now).min()
    }

    /// When the played part of the seek bar grows by a pixel or the clock moves on by a second.
    fn next_position_change(&self) -> Option<i64> {
        if !self.playing() || self.grab.is_some() || self.seek_wish.is_some() || self.waits() {
            return None;
        }
        let position = self.position();
        let pixel = (self.core.duration_ns as f64 / (self.bar().seek.w() * self.scale) as f64) as i64;
        let steps = [SECOND, pixel].into_iter().filter(|step| *step > 0);
        let media = steps.map(|step| step - position % step).min()?;
        let real = media as i128 * 1000 / self.speed as i128;
        Some(self.now + (real as i64).clamp(16 * MS, SECOND))
    }

    // What is on screen.

    fn bar(&self) -> Bar {
        let steps = self.can_go(-1) || self.can_go(1);
        Bar::new(self.size, &self.widths, self.core.duration_ns, steps)
    }

    /// The empty window with its list of recent files, while it is showing and an open list leaves room for it.
    fn empty(&self) -> Option<Empty> {
        let has_message = self.problem.is_some() || self.lacks.is_some() || self.parts_places().is_some();
        if self.film.is_some() || has_message || self.expecting {
            return None;
        }
        let list = self.last_list.map(|films| {
            let count = self.measure.text_width(&words::films(films), 13.0);
            self.measure.text_width(words::LAST_LIST, layout::TEXT) + 32.0 + count
        });
        let recents = self.recents.iter().take(RECENTS_IN_WINDOW).map(|recent| recent.width);
        let widths: Vec<f32> = list.into_iter().chain(recents).collect();
        let room = Size { w: self.panel_edge().unwrap_or(self.size.w), ..self.size };
        Empty::new(room, &widths)
    }

    pub fn bar_visible(&self) -> bool {
        if !self.is_open() || self.sheet_covers_bar() {
            return false;
        }
        let at_work = self.sheet_at_right() || self.typing.is_some() || self.choices.is(Setting::BarAlways);
        if self.holds_control() || at_work || !self.playing() {
            return true;
        }
        self.pointer.is_some_and(|at| self.now - self.moved_at < HIDE_AFTER || self.bar().area.contains(at))
    }

    /// Whether what stands still has been standing long enough to be dimmed.
    fn dimmed(&self) -> bool {
        self.now - self.input_at >= DIM_AFTER
    }

    /// Where the core has put the picture. Without one the whole window takes its place.
    pub fn picture(&self) -> Rect {
        let PixelRect { x, y, width, height } = self.core.place;
        if width <= 0 || height <= 0 {
            return self.window();
        }
        let [x, y, width, height] = [x, y, width, height].map(|v| v as f32 / self.scale);
        Rect::new(x, y, width, height)
    }

    fn window(&self) -> Rect {
        Rect::new(0.0, 0.0, self.size.w, self.size.h)
    }

    /// The part of the picture that is in the window.
    pub fn visible_picture(&self) -> Rect {
        self.picture().intersection(self.window())
    }

    /// The core cuts the two pictures at a whole pixel.
    fn split_x(&self) -> f32 {
        let picture = self.visible_picture();
        let left = picture.w() * self.scale * self.split as f32 / 1000.0;
        picture.x0 + (left + 0.01).floor() / self.scale
    }

    /// Position in the video under the pointer while it is on the seek bar.
    fn hovered_time(&self) -> Option<(f32, i64)> {
        let usable = self.core.duration_ns > 0 && self.can_jump() && self.bar_visible();
        let at = self.pointer.filter(|_| usable)?;
        let bar = self.bar();
        let on_bar = match self.grab {
            None => bar.seek_hit.contains(at),
            Some(Grab::Seek { .. }) => true,
            Some(_) => false,
        };
        let share = bar.seek_share(at.x);
        let x = bar.seek.x0 + bar.seek.w() * share;
        on_bar.then_some((x, (share as f64 * self.core.duration_ns as f64) as i64))
    }

    /// Previews are fetched for steps of the video, so that nearby positions share one.
    fn preview_step(&self) -> i64 {
        (self.core.duration_ns / 300).max(200 * MS)
    }

    fn preview_at(&self, time_ns: i64) -> Option<&Arc<Picture>> {
        let near = |at: &i64| (at - time_ns).abs() <= self.preview_step();
        self.previews
            .iter()
            .filter(|(at, _)| near(at))
            .min_by_key(|(at, _)| (at - time_ns).abs())
            .map(|(_, p)| p)
    }

    /// While dragging, the video itself shows the place, and an open sheet stands where the picture would be.
    fn wants_previews(&self) -> bool {
        self.has_previews() && self.grab.is_none() && !self.sheet_at_right() && self.typing.is_none()
    }

    fn ask_for_preview(&mut self, out: &mut Vec<Effect>) {
        let Some((_, time_ns)) = self.hovered_time().filter(|_| self.wants_previews()) else { return };
        let step = self.preview_step();
        let at_ns = time_ns / step * step + step / 2;
        let known = self.previews.iter().any(|(at, _)| *at == at_ns);
        if !known && self.preview_asked != Some(at_ns) {
            self.preview_asked = Some(at_ns);
            out.push(Effect::Preview(at_ns));
        }
    }
}

#[cfg(test)]
mod tests;
