// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! An interface and a demo core on a clock that is moved by hand, for tests and screenshots. It does what the program
//! does around the interface, as far as no window and no file is needed for it.

use super::actions::Command;
use super::choices::{Choices, Setting};
use super::events::{Facts, Given, Opening, Start};
#[cfg(test)]
use super::keys::Chord;
use super::keys::{Modifiers, Sign};
use super::playlist::Film;
use super::scene::{Measure, Point, Size};
use super::{Effect, Event, Ui};
use crate::core::demo::{Clock, DemoCore, DemoFile};
use crate::core::link::CoreLink;
use crate::core::{Core, Host, Source, TrackKind};
use crate::place::{Place, name_of};
use crate::settings::FilmTaste;
use crate::subtitles::{Cue, embedded_cue};
use crate::time::{MS, SECOND};
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// Keeps the lines of subtitles that the core sends until the interface hears of them. The rehearsal looks at the core
/// after every step, so it needs no other announcements.
#[derive(Default)]
struct Lines(Mutex<Vec<(i32, Cue)>>);

impl Host for Lines {
    fn notify(&self, _events: u32) {}
    fn subtitle(&self, track: i32, start_ns: i64, end_ns: i64, text: &str) {
        self.0.lock().unwrap().extend(embedded_cue(start_ns, end_ns, text).map(|cue| (track, cue)));
    }
    fn log(&self, _level: i32, _line: &str) {}
}

pub struct Rehearsal {
    pub ui: Ui,
    pub core: Arc<DemoCore>,
    /// Everything the interface asked for so far.
    pub done: Vec<Effect>,
    /// What the next film was chosen with before.
    pub taste: FilmTaste,
    link: CoreLink,
    lines: Arc<Lines>,
    time: Arc<AtomicI64>,
}

impl Rehearsal {
    pub fn new(measure: Rc<dyn Measure>, sign: Sign, size: Size, scale: f32, file: DemoFile) -> Rehearsal {
        let time = Arc::new(AtomicI64::new(100 * SECOND));
        let clock: Clock = {
            let time = time.clone();
            Arc::new(move || time.load(Ordering::Relaxed))
        };
        let lines = Arc::new(Lines::default());
        let core = Arc::new(DemoCore::new(lines.clone(), clock, file));
        let mut choices = Choices::default();
        choices.set(Setting::Volume, 80);
        let ui = Ui::new(100 * SECOND, measure, sign, choices, 500 * MS);
        core.resize((size.w * scale).round() as u32, (size.h * scale).round() as u32);
        let mut link = CoreLink::new();
        link.arrived(core.clone());
        let (done, taste) = (Vec::new(), FilmTaste::default());
        let mut rehearsal = Rehearsal { ui, core, done, taste, link, lines, time };
        for effect in rehearsal.ui.greet_core() {
            rehearsal.perform(&effect);
        }
        rehearsal.send(Event::Resize { size, scale });
        rehearsal
    }

    pub fn now(&self) -> i64 {
        self.time.load(Ordering::Relaxed)
    }

    pub fn advance(&self, ns: i64) {
        self.time.fetch_add(ns, Ordering::Relaxed);
    }

    /// Give the player films by their names, as if they had been dropped on the picture.
    pub fn give(&mut self, names: &[&str]) -> Vec<Effect> {
        let films = names.iter().filter_map(|name| Place::read(name)).map(Film::new).collect();
        self.send(Event::Given(Box::new(Given { films, ..Given::default() })))
    }

    pub fn open(&mut self, name: &str) {
        self.give(&[name]);
    }

    fn perform(&mut self, effect: &Effect) {
        match effect {
            Effect::SetPaused(paused) => self.core.set_paused(*paused),
            Effect::Seek(ns) => self.core.seek(*ns),
            Effect::Step(frames) => self.core.step(*frames),
            Effect::SkipKey(direction) => self.core.skip_key(*direction),
            Effect::SetRange(from, to) => self.core.set_range(*from, *to),
            Effect::SetOption(option, value) => self.core.set_option(*option, *value),
            Effect::SetView(view) => self.core.set_view(view),
            Effect::SetColors(colors) => self.core.set_colors(colors),
            Effect::SelectTrack(kind, id) => self.core.select_track(*kind, *id),
            Effect::AddTracks { files, by_viewer } => self.add_tracks(files, *by_viewer),
            Effect::Open(film, start) => self.open_film(film, start),
            Effect::Close => {
                self.link.close();
                self.send(Event::Closed);
            }
            _ => {}
        }
    }

    fn open_film(&mut self, film: &Film, start: &Start) {
        let mut taste = std::mem::take(&mut self.taste);
        let (start_ns, paused) = match start.clone() {
            Start::AsUsual => (0, self.ui.choices().is(Setting::StartPaused)),
            Start::At { position_ns, paused } => (position_ns.unwrap_or(0), paused.unwrap_or(false)),
            Start::Favorite { position_ns, sound, subtitles } => {
                taste = FilmTaste { sound, subtitles, ..taste };
                (position_ns, false)
            }
        };
        let (place, name) = (film.place.clone(), film.place.name());
        self.link.open(Source { path: place.text(), start_ns, paused, ..Source::default() });
        self.send(Event::Opening(Box::new(Opening { place, name, taste, paused })));
    }

    fn add_tracks(&mut self, files: &[(TrackKind, std::path::PathBuf)], by_viewer: bool) {
        let from =
            files.iter().filter_map(|(kind, file)| Some((self.core.add_tracks(*kind, file)?, name_of(file))));
        let from: Vec<(i32, String)> = from.collect();
        let facts = Box::new(Facts::of(&*self.core));
        self.send(Event::TracksJoined { facts, from, by_viewer });
    }

    /// Hand an event over, do what is asked for, and tell what the core says then.
    pub fn send(&mut self, event: Event) -> Vec<Effect> {
        let now = self.now();
        let mut effects = self.ui.handle(now, event);
        for effect in &effects {
            self.perform(effect);
        }
        for (track, cue) in std::mem::take(&mut *self.lines.0.lock().unwrap()) {
            self.ui.handle(now, Event::Cue(track, cue));
        }
        self.done.extend(effects.iter().cloned());
        if let Some(look) = self.link.look().filter(|look| !look.failed) {
            if look.ready {
                effects.extend(self.send(Event::Facts(Box::new(Facts::of(&*self.core)))));
            }
            let mut more = self.ui.handle(now, Event::Core(Box::new(look.snapshot)));
            if look.ended {
                more.extend(self.ui.handle(now, Event::Ended));
            }
            for effect in &more {
                self.perform(effect);
            }
            self.done.extend(more.iter().cloned());
            effects.extend(more);
        }
        effects
    }

    /// Let time pass in steps of 10 ms.
    pub fn wait(&mut self, ms: i64) -> Vec<Effect> {
        let mut effects = Vec::new();
        for _ in 0..ms / 10 {
            self.advance(10 * MS);
            self.core.tick();
            effects.extend(self.send(Event::Tick));
        }
        effects
    }

    pub fn command(&mut self, command: Command) -> Vec<Effect> {
        self.send(Event::Command(command))
    }

    /// Press a key and let it go.
    #[cfg(test)]
    pub fn key(&mut self, name: &str) -> Vec<Effect> {
        let chord = Chord::read(name).unwrap_or_else(|| panic!("no key {name}"));
        let mut effects = self.send(Event::Key { chord, repeat: false });
        effects.extend(self.send(Event::KeyUp(chord.key)));
        effects
    }

    pub fn move_to(&mut self, x: f32, y: f32) -> Vec<Effect> {
        self.send(Event::PointerMoved(Point::new(x, y)))
    }

    pub fn press(&mut self, x: f32, y: f32) -> Vec<Effect> {
        self.send(Event::Pressed(Point::new(x, y), Modifiers::default()))
    }

    pub fn release(&mut self, x: f32, y: f32) -> Vec<Effect> {
        self.send(Event::Released(Point::new(x, y)))
    }
}
