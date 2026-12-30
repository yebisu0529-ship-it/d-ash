// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What other threads have to say, and the media controls of Windows.

use super::{App, SAME_KEY, glue};
use crate::core::NoCore;
use crate::program::NAME;
use crate::sound::DeviceBack;
use crate::time::{self, SECOND};
use crate::ui::actions::Command;
use crate::ui::choices::Setting;
use crate::ui::playlist::Film;
use crate::ui::{Event, words};
use crate::workers::{Mail, spawn};
use crate::{cli, log};
use koma_kit::media_controls::{Controls, Key, Now};
use std::path::Path;
use std::sync::Arc;
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

/// What the media controls of Windows show. The place in the film moves on by itself there.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Showing {
    title: String,
    artist: String,
    playing: bool,
    duration_ns: i64,
    next: bool,
    previous: bool,
    /// The moment at which the film would have begun if it had always run like now.
    began: i64,
}

impl App {
    pub(super) fn mail(&mut self, mail: Mail) {
        match mail {
            Mail::Core(core) if self.closing => self.stop(core.ok()),
            // The next one had not begun yet.
            Mail::CoreLeft if self.closing => self.stop(None),
            Mail::CoreGone => {
                let _ = unsafe { DestroyWindow(self.window.hwnd) };
            }
            Mail::HandedOver { words, .. } if self.closing => self.leave_to_a_new_window(&words),
            // Nothing else begins while the program ends.
            _ if self.closing => {}
            // It was still loading when another one was wanted.
            Mail::Core(Ok(core)) if std::mem::take(&mut self.one_too_many) => self.let_go(core),
            Mail::CoreLeft => self.core_has_left(),
            Mail::Core(Ok(core)) => {
                self.core.arrived(core);
                self.look_for_parts();
            }
            Mail::Core(Err(NoCore::Lacks(lack))) => {
                log::error(&format!("this PC cannot play anything: {lack:?}"));
                self.core.failed();
                self.window.set_title(NAME);
                self.tell(Event::Lacks(lack));
            }
            Mail::Core(Err(NoCore::Other(text))) => {
                self.core.failed();
                self.tell(Event::Problem(text, String::new()));
            }
            Mail::Cue { track, cue } => self.tell(Event::Cue(track, cue)),
            Mail::Preview { film, at_ns, picture } => {
                if film == self.film_number {
                    self.tell(Event::Preview { at_ns, picture: Arc::new(picture) });
                }
            }
            Mail::Given { request, film, given } => self.answer(request, |app| app.take_up(film, *given)),
            Mail::NothingGiven { request, why } => {
                self.answer(request, |app| app.tell(Event::Notice(words::notice(why))));
            }
            Mail::Neighbour { request, forward, found } => self.answer(request, |app| {
                let same = |found: &Film| app.ui.film().is_some_and(|film| film.same(&found.place));
                // One further and one back again.
                if !found.as_ref().is_some_and(same) {
                    app.tell(Event::Neighbour { found, forward });
                }
            }),
            Mail::Beside { film, subtitles, tracks, neighbours } => {
                if film == self.film_number {
                    self.tell(Event::HasNeighbours(neighbours.0, neighbours.1));
                    if !subtitles.is_empty() {
                        self.tell(Event::SubtitlesFound(subtitles));
                    }
                    self.add_tracks(tracks, false);
                }
            }
            Mail::TracksJoined { film, opening, from, by_viewer } => {
                if self.is_present(film, opening) {
                    self.tracks_have_joined(from, by_viewer);
                }
            }
            Mail::NotOpened { film, exists, error } => {
                if let Some(place) = self.ui.film().filter(|_| film == self.film_number) {
                    let (text, detail) = words::open_failure(place, exists, self.ui.has_web_helper(), &error);
                    self.tell(Event::Problem(text, detail));
                }
            }
            Mail::Resolved { film, found } => self.resolved(film, found),
            Mail::Lengths(lengths) => self.lengths_found(lengths),
            Mail::LastList(films) => self.tell(Event::LastList(films)),
            Mail::Progress(spans) => self.tell(Event::Progress(spans)),
            Mail::Parts(event) => self.parts_told(event),
            Mail::Refused(setting, why) => self.tell(Event::Refused(setting, why)),
            Mail::Notice(spans) => self.tell(Event::Notice(spans)),
            Mail::ExportBegun(begun) => self.export_begun(begun),
            Mail::ExportNews(news) => self.export_news(news),
            Mail::Remembered(saved) => {
                self.settings.take_over(saved.all);
                if saved.history_is_off && self.ui.choices().is(Setting::History) {
                    self.tell(Event::HistoryIsOff);
                }
                self.show_memories();
            }
            Mail::SoundBack(DeviceBack::Queued) => {
                let position = self.ui.position();
                self.core.send(move |core| core.seek(position));
            }
            Mail::SoundBack(DeviceBack::Refused(question)) => self.open_again(question),
            Mail::Devices(devices) => self.tell(Event::Devices(devices)),
            Mail::Abilities(abilities) => self.tell(Event::Abilities(abilities)),
            Mail::MediaKey(Key::Seek(to_ns)) => self.tell(Event::SeekTo(to_ns)),
            Mail::MediaKey(key) => {
                if let Some(command) = glue::media_key(key) {
                    self.media_command(command, true);
                }
            }
            Mail::HandedOver { words, at } => match cli::parse(&words, Path::new("")) {
                Ok(cli::Call::Player(orders)) => {
                    self.tell(Event::Touched);
                    self.window.come_forward();
                    self.follow(orders, at);
                }
                Ok(_) => {}
                Err(e) => log::warn(&format!("another call has said something odd: {e}")),
            },
            Mail::Captured => {
                if let Some(script) = &mut self.script {
                    script.captured(time::now());
                }
            }
        }
    }

    /// Files that came in the moment in which the window was closed.
    fn leave_to_a_new_window(&self, words: &[String]) {
        if self.testing() {
            return println!("not in a test: a new window for {words:?}");
        }
        let program = std::env::current_exe().unwrap_or_default();
        if let Err(e) = std::process::Command::new(program).args(words).spawn() {
            log::error(&format!("no new window for files that came at the end: {e}"));
        }
    }

    /// Carry out the answer to a request, unless a newer one has been answered already.
    fn answer(&mut self, request: u32, carry_out: impl FnOnce(&mut App)) {
        if self.requests.serve(request) {
            self.by_itself(carry_out);
        }
    }

    /// Do something that may open a film although the viewer has not just asked for it. What they have asked for since
    /// then still counts.
    pub(super) fn by_itself(&mut self, work: impl FnOnce(&mut App)) {
        let served = self.requests.served();
        work(self);
        self.requests.put_back(served);
    }

    pub(super) fn ask_for_devices(&self) {
        let inbox = self.inbox.clone();
        spawn("koma devices", move || inbox.post(Mail::Devices(glue::sound_devices())));
    }

    // Media keys and controls.

    pub(super) fn use_media_keys(&mut self, on: bool) {
        self.controls = None;
        self.controls_show = None;
        if !on || self.testing() {
            return;
        }
        let inbox = self.inbox.clone();
        match Controls::new(self.window.hwnd, move |key| inbox.post(Mail::MediaKey(key))) {
            Ok(controls) => self.controls = Some(controls),
            Err(e) => log::warn(&format!("no media controls: {e}")),
        }
    }

    /// A media key. `from_controls` tells the two ways apart on which the same press can arrive.
    pub(super) fn media_command(&mut self, command: Command, from_controls: bool) {
        if !self.ui.choices().is(Setting::MediaKeys) {
            return self.tell(Event::Touched);
        }
        let now = time::now();
        let is_echo = |(before, at, way): (Command, i64, bool)| {
            before == command && way != from_controls && now - at < SAME_KEY
        };
        if self.last_media_key.is_some_and(is_echo) {
            self.last_media_key = None;
            return;
        }
        self.last_media_key = Some((command, now, from_controls));
        self.tell(Event::Button(command));
    }

    /// Tell Windows what plays, when it is not what Windows knows already.
    pub(super) fn show_controls(&mut self) {
        let Some(controls) = &self.controls else { return };
        let now = time::now();
        let showing = self.ui.now_playing().map(|(title, artist, next, previous)| {
            let playing = self.ui.playing();
            let position = self.ui.position();
            let run = if playing { now as i128 * self.ui.speed() as i128 / 1000 } else { 0 } as i64;
            Showing {
                title,
                artist,
                playing,
                duration_ns: self.ui.duration(),
                next,
                previous,
                began: run - position,
            }
        });
        let same = match (&showing, &self.controls_show) {
            (Some(a), Some(b)) => {
                let drift = (a.began - b.began).abs();
                Showing { began: 0, ..a.clone() } == Showing { began: 0, ..b.clone() } && drift < SECOND
            }
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let known = showing.as_ref().map(|showing| Now {
            title: showing.title.clone(),
            artist: showing.artist.clone(),
            playing: showing.playing,
            position_ns: self.ui.position(),
            duration_ns: showing.duration_ns,
            next: showing.next,
            previous: showing.previous,
        });
        controls.show(known.as_ref());
        self.controls_show = showing;
    }
}
