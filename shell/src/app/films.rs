// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Films: finding out what the viewer has given, opening one, what lies beside it, and what is remembered.

use super::{App, SAVE_EVERY};
use crate::cli::Orders;
use crate::core::link::Look;
use crate::core::{Snapshot, Source, TrackKind};
use crate::place::{Place, name_of};
use crate::program::NAME;
use crate::saver::LastList;
use crate::settings::{Favorite, FileMemory, FilmTaste, unix_time};
use crate::time::{self, MS};
use crate::ui::actions::Command;
use crate::ui::choices::Setting;
use crate::ui::events::{Ending, Facts, Given, How, Opening, Recent, Start};
use crate::ui::menu::RECENTS;
use crate::ui::playlist::Film;
use crate::ui::{Event, words};
use crate::workers::{self, Mail, film_of, spawn};
use crate::{disk, folder, log};
use koma_kit::clipboard;
use koma_kit::web_video::{self, Found};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::HWND;

/// Explorer starts one program for every file that is opened together. What comes within this time is one list.
const BATCH: i64 = 500 * MS;
/// A film that was just closed can still be in use for a moment.
const BIN_ATTEMPTS: u32 = 10;

/// Files that were handed over one by one, and what comes after them.
#[derive(Default)]
pub(super) struct Batch {
    places: Vec<Place>,
    ending: Option<Ending>,
    until: i64,
}

impl App {
    /// Do what the command line says, that of this program or that of a later call, which began at the time `at`.
    pub(super) fn follow(&mut self, orders: Orders, at: i64) {
        if let Some((w, h)) = orders.size {
            self.window.set_client(w as i32, h as i32);
            self.sized = true;
        }
        if let Some(monitor) = orders.monitor {
            self.monitor = Some(monitor);
        }
        if orders.full_screen && !self.ui.is_fullscreen() {
            self.tell(Event::Command(Command::ToggleFullscreen));
        }
        let start = Start::At { position_ns: orders.start(), paused: orders.paused };
        let how = if orders.add { How::Join(None) } else { How::Play };
        let (mut places, mut ending, mut more) = (orders.places, orders.ending, false);
        if places.is_empty() {
            // It is for what is open already. Otherwise it belongs to the films, which have to open first.
            if let Some(ending) = ending {
                self.tell(Event::Ending(ending));
            }
        } else if !orders.add {
            more = self.join_batch(&mut places, &mut ending, at);
        }
        places.extend(orders.subtitles.into_iter().map(Place::File));
        let sound: Vec<(TrackKind, PathBuf)> =
            orders.sound.into_iter().map(|file| (TrackKind::Audio, file)).collect();
        if places.is_empty() && sound.is_empty() {
            return;
        }
        if self.ui.film().is_none() {
            self.tell(Event::Expecting);
        }
        self.look_into(places, move |given| {
            given.computers.extend(workers::computers_of(sound.iter().map(|(_, file)| file.as_path())));
            given.tracks.extend(sound);
            (given.how, given.start, given.ending, given.more) = (how, start, ending, more);
        });
    }

    /// Add these to what has come a moment ago, and take all of it. `true` when there was something before.
    fn join_batch(&mut self, places: &mut Vec<Place>, ending: &mut Option<Ending>, at: i64) -> bool {
        let before = self.batch.take().filter(|batch| at < batch.until);
        let more = before.is_some();
        let batch = self.batch.insert(before.unwrap_or_default());
        batch.places.append(places);
        batch.ending = ending.or(batch.ending);
        batch.until = at + BATCH;
        (*places, *ending) = (batch.places.clone(), batch.ending);
        more
    }

    /// Find out what the viewer has given: films, folders, lists, or subtitles.
    pub(super) fn look_through(&mut self, places: Vec<Place>, how: How) {
        self.look_into(places, move |given| given.how = how);
    }

    fn look_into(&mut self, places: Vec<Place>, finish: impl FnOnce(&mut Given) + Send + 'static) {
        self.way = None;
        let (request, film, inbox) = (self.requests.next(), self.film_number, self.inbox.clone());
        spawn("koma files", move || {
            let mut given = workers::look_through(places);
            finish(&mut given);
            inbox.post(Mail::Given { request, film, given: Box::new(given) });
        });
    }

    /// `film` was open when the viewer gave this.
    pub(super) fn take_up(&mut self, film: u32, given: Given) {
        self.settings.choices = self.ui.choices().clone();
        for name in &given.computers {
            self.settings.note_computer(name, unix_time());
        }
        // Subtitles for a film that is no longer open belong to nobody.
        if given.films.is_empty() && film != self.film_number {
            return;
        }
        if given.films.is_empty() && self.ui.film().is_none() {
            self.show_memories();
        }
        self.tell(Event::Given(Box::new(given)));
        self.find_lengths();
    }

    pub(super) fn open(&mut self, film: Film, start: Start) {
        self.remember_film();
        self.stop_resolving();
        self.core.leave();
        self.film_number += 1;
        self.film_ready = false;
        self.source = None;
        self.joined.clear();
        self.requests.overtake();
        self.first_film = self.ui.film().is_none();

        let place = film.place.clone();
        let memory = self.settings.memory(&place).map(|memory| memory.taste.clone()).unwrap_or_default();
        let as_usual = (self.settings.start_position(&place), self.ui.choices().is(Setting::StartPaused));
        let (start_ns, paused, taste) = match start {
            Start::AsUsual => (as_usual.0, as_usual.1, memory),
            Start::At { position_ns, paused } => {
                (position_ns.unwrap_or(as_usual.0), paused.unwrap_or(as_usual.1), memory)
            }
            Start::Favorite { position_ns, sound, subtitles } => {
                let taste = FilmTaste {
                    sound: sound.or(memory.sound),
                    subtitles: subtitles.or(memory.subtitles),
                    ..memory
                };
                (position_ns, as_usual.1, taste)
            }
        };
        self.start_ns = start_ns;
        if let (Place::Web(address), Some(title)) = (&place, &film.title) {
            self.settings.note_title(address, title);
        }
        let name = self.settings.name(&place);
        self.window.set_title(&format!("{name} - {NAME}"));
        self.tell(Event::Opening(Box::new(Opening { place: place.clone(), name, taste, paused })));

        // What was missing may be there by now.
        if self.core.is_broken() {
            self.load_core();
        }
        match place {
            Place::Web(address) if !web_video::is_media(&address) => self.resolve(address, paused),
            place => self.play(Source { path: place.text(), start_ns, paused, ..Source::default() }),
        }
        self.look_beside();
    }

    pub(super) fn play(&mut self, source: Source) {
        self.asked_before = self.sound.asked();
        self.origins.clear();
        self.opening.fetch_add(1, Ordering::Relaxed);
        self.source = Some(source.clone());
        self.core.open(source);
    }

    /// Look for what belongs to the open film, and for its neighbours.
    fn look_beside(&mut self) {
        let Some(Place::File(film)) = self.ui.film().cloned() else {
            return self.tell(Event::HasNeighbours(false, false));
        };
        let with_sound = self.ui.choices().is(Setting::SoundFiles);
        let (inbox, number) = (self.inbox.clone(), self.film_number);
        spawn("koma beside", move || {
            let (subtitles, tracks) = workers::beside(&film, with_sound);
            let neighbours = folder::has_neighbours(&film);
            inbox.post(Mail::Beside { film: number, subtitles, tracks, neighbours });
        });
    }

    /// Ask yt-dlp for the film on a page.
    fn resolve(&mut self, address: String, paused: bool) {
        let stop = Arc::new(AtomicBool::new(false));
        self.resolving = Some(stop.clone());
        self.resolved_paused = paused;
        self.tell(Event::Resolving(true));
        let (inbox, film) = (self.inbox.clone(), self.film_number);
        spawn("koma address", move || {
            let found = match workers::video_helper() {
                Some(helper) => web_video::resolve(&helper, &address, &stop),
                // The core may still know what to do with it.
                None => Ok(Found {
                    title: String::new(),
                    seconds: None,
                    address,
                    sound: None,
                    headers: String::new(),
                }),
            };
            inbox.post(Mail::Resolved { film, found });
        });
    }

    pub(super) fn resolved(&mut self, film: u32, found: Result<Found, String>) {
        if film != self.film_number || self.resolving.take().is_none() {
            return;
        }
        self.tell(Event::Resolving(false));
        match found {
            Ok(found) => {
                let title = words::one_line(&found.title);
                if let (Some(Place::Web(address)), false) = (self.ui.film(), title.is_empty()) {
                    self.settings.note_title(address, &title);
                    self.window.set_title(&format!("{title} - {NAME}"));
                    let length_ns = found.seconds.map(|seconds| (seconds * 1e9) as i64);
                    self.tell(Event::Titled { title, length_ns });
                }
                self.play(Source {
                    path: found.address,
                    sound: found.sound,
                    headers: found.headers,
                    start_ns: self.start_ns,
                    paused: self.resolved_paused,
                });
            }
            Err(e) => {
                // What the program says names the page.
                log::error("yt-dlp found no film on a page");
                let text = "このページから動画を見つけられないので、アドレスを確かめるかyt-dlpを新しくしてください。";
                self.tell(Event::Problem(text.into(), e));
            }
        }
    }

    pub(super) fn close_film(&mut self) {
        self.save_settings();
        self.stop_resolving();
        self.film_number += 1;
        self.film_ready = false;
        self.source = None;
        self.joined.clear();
        self.core.close();
        self.window.set_title(NAME);
        self.tell(Event::Closed);
        self.show_memories();
    }

    pub(super) fn find_neighbour(&mut self, offset: i32) {
        let Some(Place::File(film)) = self.ui.film().cloned() else {
            return self.tell(Event::Neighbour { found: None, forward: offset > 0 });
        };
        // While the folder is still being read, the same key goes one further.
        let (film, so_far) = self.way.take().filter(|_| self.requests.waiting()).unwrap_or((film, 0));
        let going = so_far + offset;
        self.way = Some((film.clone(), going));
        let (request, inbox) = (self.requests.next(), self.inbox.clone());
        spawn("koma folder", move || {
            let found = folder::neighbour(&film, going as isize).map(film_of);
            inbox.post(Mail::Neighbour { request, forward: going > 0, found });
        });
    }

    /// The file with the list of the last session. Whoever wants no history has none, whatever lies there.
    pub(super) fn last_list(&self) -> Option<PathBuf> {
        let choices = self.ui.choices();
        self.saver.list_file().filter(|_| choices.is(Setting::KeepList) && choices.is(Setting::History))
    }

    /// Bring the list of the last session back and go on where it was.
    pub(super) fn open_last_list(&mut self) {
        let Some(list) = self.last_list() else { return self.tell(Event::Given(Box::default())) };
        let files = self.settings.files.clone();
        let (request, film, inbox) = (self.requests.next(), self.film_number, self.inbox.clone());
        spawn("koma last list", move || {
            let films = workers::read_list(&list);
            // The one that was open last: `files` begins with the newest.
            let place = |file: &FileMemory| films.iter().position(|film| film.place.same(&file.place));
            let first = files.iter().find_map(place).unwrap_or(0);
            let given = Given { films, first, ..Given::default() };
            inbox.post(Mail::Given { request, film, given: Box::new(given) });
        });
    }

    pub(super) fn read_clipboard(&mut self) {
        let owner = self.window.hwnd.0 as isize;
        self.way = None;
        let (request, film, inbox) = (self.requests.next(), self.film_number, self.inbox.clone());
        spawn("koma clipboard", move || {
            let places = match clipboard::read(HWND(owner as *mut _)) {
                clipboard::Content::Files(files) => files.into_iter().map(Place::File).collect(),
                clipboard::Content::Address(address) => Place::read(&address).into_iter().collect(),
                clipboard::Content::Nothing => Vec::new(),
            };
            inbox.post(if places.is_empty() {
                let why = "クリップボードにファイルもURLもありません".into();
                Mail::NothingGiven { request, why }
            } else {
                Mail::Given { request, film, given: Box::new(workers::look_through(places)) }
            });
        });
    }

    pub(super) fn recycle(&mut self, place: Place) {
        let Place::File(file) = place else { return };
        let (inbox, owner) = (self.inbox.clone(), self.window.hwnd.0 as isize);
        spawn("koma bin", move || {
            let mut done = koma_kit::recycle(HWND(owner as *mut _), &file);
            for _ in 1..BIN_ATTEMPTS {
                let can_help = |e: &koma_kit::NotRecycled| e.now.is_none() && !words::has_no_bin(&e.why);
                if !done.as_ref().is_err_and(can_help) || !disk::exists(&file) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(300));
                done = koma_kit::recycle(HWND(owner as *mut _), &file);
            }
            let name = words::shortened(&name_of(&file), 40);
            inbox.post(Mail::Notice(match done {
                Ok(()) => words::setting("ごみ箱に入れました", &name),
                Err(e) => {
                    log::error(&format!("a film did not go into the bin: {}", e.why));
                    match e.now {
                        Some(now) => words::setting("ごみ箱に入れられず、名前が変わりました", &name_of(&now)),
                        None => words::not_recycled(&e.why, &name),
                    }
                }
            }));
        });
    }

    // Tracks of other files.

    /// What lies beside a film can be given together with it as well, and still joins it once.
    pub(super) fn add_tracks(&mut self, files: Vec<(TrackKind, PathBuf)>, by_viewer: bool) {
        let (mut new, mut there) = (Vec::new(), Vec::new());
        for (kind, file) in files {
            let is_it = |known: &Path| known.as_os_str().eq_ignore_ascii_case(&file);
            match self.joined.iter_mut().find(|(known, path, _)| *known == kind && is_it(path)) {
                Some((.., whose)) => {
                    *whose |= by_viewer;
                    there.extend(self.origins.iter().find(|(_, path)| is_it(path)).cloned());
                }
                None => {
                    self.joined.push((kind, file.clone(), by_viewer));
                    new.push((kind, file));
                }
            }
        }
        if self.film_ready {
            self.join_tracks(new, by_viewer);
        }
        // Now the viewer wants to see or hear it.
        if by_viewer && !there.is_empty() {
            self.tracks_have_joined(there, true);
        }
    }

    fn join_tracks(&mut self, files: Vec<(TrackKind, PathBuf)>, by_viewer: bool) {
        let Some(core) = self.core.get().cloned().filter(|_| !files.is_empty()) else { return };
        let (inbox, film, openings) = (self.inbox.clone(), self.film_number, self.opening.clone());
        let opening = openings.load(Ordering::Relaxed);
        spawn("koma tracks", move || {
            // Once the film is opened again, all of its files join it anew.
            let is_present = || openings.load(Ordering::Relaxed) == opening;
            let join = |(kind, file): (TrackKind, PathBuf)| {
                let first = is_present().then(|| core.add_tracks(kind, &file)).flatten();
                if first.is_none() && is_present() {
                    log::warn("a file for the film has no tracks for it");
                }
                first.map(|id| (id, file))
            };
            let from = files.into_iter().filter_map(join).collect();
            drop(core);
            inbox.post(Mail::TracksJoined { film, opening, from, by_viewer });
        });
    }

    pub(super) fn is_present(&self, film: u32, opening: u32) -> bool {
        film == self.film_number && opening == self.opening.load(Ordering::Relaxed)
    }

    pub(super) fn tracks_have_joined(&mut self, from: Vec<(i32, PathBuf)>, by_viewer: bool) {
        if let Some(core) = self.core.get().cloned() {
            let facts = Box::new(Facts::of(&*core));
            let new: Vec<_> = from.iter().filter(|one| !self.origins.contains(one)).cloned().collect();
            self.origins.extend(new);
            let from = from.into_iter().map(|(id, file)| (id, name_of(&file))).collect();
            self.tell(Event::TracksJoined { facts, from, by_viewer });
        }
    }

    pub(super) fn tell_facts(&mut self) {
        if let Some(core) = self.core.get().cloned() {
            self.tell(Event::Facts(Box::new(Facts::of(&*core))));
        }
    }

    // What the core says.

    pub(super) fn look_at_core(&mut self) {
        let Some(Look { snapshot, ready, ended, failed }) = self.core.look() else { return };
        if failed {
            return self.find_out_why(snapshot.error);
        }
        if ready {
            self.film_is_open(&snapshot);
        } else if self.film_ready && self.inbox.media_changed() {
            self.tell_facts();
        }
        self.tell(Event::Core(Box::new(snapshot)));
        if ready {
            // Now it is known how long the film is, and where in it the viewer begins.
            self.remember_film();
            self.show_memories();
        }
        if ended {
            self.by_itself(|app| app.tell(Event::Ended));
        }
    }

    /// A film that did not open may have been moved. Looking for it can take long on a disk that sleeps.
    fn find_out_why(&mut self, error: String) {
        let Some(place) = self.ui.film().cloned() else { return };
        log::error(&format!("a film did not open: {error}"));
        self.film_ready = false;
        let (film, inbox) = (self.film_number, self.inbox.clone());
        spawn("koma missing", move || {
            let exists = place.file().is_none_or(disk::exists);
            inbox.post(Mail::NotOpened { film, exists, error });
        });
    }

    /// Also when the film was opened a second time to get sound: then only the tracks have to be chosen again.
    fn film_is_open(&mut self, snapshot: &Snapshot) {
        let first_time = !self.film_ready;
        self.inbox.media_changed();
        if first_time {
            if self.ui.choices().is(Setting::FitWindow) {
                self.window.fit(snapshot.video, self.sized);
            }
            self.sized = true;
            if self.first_film && self.ui.choices().is(Setting::StartFull) && !self.ui.is_fullscreen() {
                self.tell(Event::Command(Command::ToggleFullscreen));
            }
        }
        // Now the interface hands over what came together with the film. It joins with the others, so not before that.
        self.tell_facts();
        self.film_ready = true;
        for by_viewer in [false, true] {
            let files = self.joined.iter().filter(|(.., whose)| *whose == by_viewer);
            let files = files.map(|(kind, file, _)| (*kind, file.clone())).collect();
            // What the viewer has added once is not chosen anew by joining again.
            self.join_tracks(files, by_viewer && first_time);
        }
    }

    /// The core opened a film without a sound device, and now there is one. `question` is the number under which it had
    /// asked for it. Another film may be open by now, and that one has asked for itself.
    pub(super) fn open_again(&mut self, question: u32) {
        let waits = question > self.asked_before && question == self.sound.asked();
        let Some(source) = self.source.clone().filter(|_| waits && !self.ui.has_problem()) else { return };
        let start_ns = if self.film_ready { self.ui.position() } else { self.start_ns };
        let paused = !self.ui.playing();
        self.tell(Event::OpeningAgain);
        self.play(Source { start_ns, paused, ..source });
    }

    // What is remembered.

    pub(super) fn remember_film(&mut self) {
        if let Some(film) = self.ui.film().cloned().filter(|_| self.film_ready) {
            let (position, duration, taste) = (self.ui.position(), self.ui.duration(), self.ui.taste());
            self.settings.choices = self.ui.choices().clone();
            self.settings.remember(&film, position, duration, taste, unix_time());
        }
    }

    pub(super) fn show_memories(&mut self) {
        let resume = self.ui.choices().is(Setting::Resume);
        let files = self.settings.files.iter().take(RECENTS);
        let recent = |file: &FileMemory| {
            let position_ns = if resume { file.position_ns } else { 0 };
            Recent::new(file.place.clone(), self.settings.name(&file.place), position_ns, &*self.text)
        };
        let recents = files.map(recent).collect();
        let named = |one: &Favorite| (self.settings.name(&one.place), one.clone());
        let favorites = self.settings.favorites.iter().map(named).collect();
        let computers = self.settings.computers().map(str::to_string).collect();
        self.tell(Event::Memories { recents, favorites, computers });
    }

    pub(super) fn save_settings(&mut self) {
        self.remember_film();
        self.settings.choices = self.ui.choices().clone();
        if self.sized {
            self.settings.window = self.window.place();
        }
        let list = self.news_of_list();
        self.saver.save(self.settings.clone(), list);
    }

    fn news_of_list(&mut self) -> LastList {
        let list = self.ui.list();
        // An empty window says nothing about the list of the last session.
        if list.len() == 0 || self.kept_list == Some(list.edition()) {
            return LastList::Nothing;
        }
        self.kept_list = Some(list.edition());
        LastList::Keep(list.films().iter().map(|(_, film)| film.clone()).collect())
    }

    pub(super) fn forget_history(&mut self) {
        self.settings.choices = self.ui.choices().clone();
        self.settings.clear_history(unix_time());
        self.saver.save(self.settings.clone(), LastList::Forget);
        // What is open now begins a new history, if there is one.
        self.kept_list = None;
        self.show_memories();
        self.tell(Event::LastList(0));
    }

    pub(super) fn save_now_and_then(&mut self) {
        let now = time::now();
        if now - self.saved_at >= SAVE_EVERY {
            self.saved_at = now;
            if self.film_ready && self.ui.playing() {
                self.save_settings();
            }
        }
    }

    /// Ask Windows how long the films of the list are. That needs no core, but it can take a while.
    pub(super) fn find_lengths(&mut self) {
        let list = self.ui.list();
        if list.len() < 2 || self.measured == list.members() {
            return;
        }
        self.measured = list.members();
        let (mut known, mut unknown) = (Vec::new(), Vec::new());
        let is_wanted = |film: &Film| film.length_ns.is_none() && !film.missing && !film.unvisited;
        for (_, film) in list.films().iter().filter(|(_, film)| is_wanted(film)) {
            match (self.lengths.get(&film.place.key()), &film.place) {
                (Some(length), place) => known.extend(length.map(|ns| (place.clone(), ns))),
                (None, Place::File(file)) => unknown.push(file.clone()),
                (None, Place::Web(_)) => {}
            }
        }
        self.length_worker.ask(unknown);
        if !known.is_empty() {
            self.tell(Event::Lengths(known));
        }
    }

    pub(super) fn lengths_found(&mut self, lengths: Vec<(Place, Option<i64>)>) {
        self.lengths.extend(lengths.iter().map(|(place, length)| (place.key(), *length)));
        let known = lengths.into_iter().filter_map(|(place, length)| Some((place, length?)));
        self.tell(Event::Lengths(known.collect()));
    }
}
