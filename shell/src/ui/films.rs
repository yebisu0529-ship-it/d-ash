// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Films open, end, and follow each other. Which one follows is decided by [`super::playlist`].

use super::choices::Setting;
use super::events::{Ending, Facts, Given, How, Opening, Start};
use super::look::Look;
use super::messages::NAME_TIME;
use super::playback::Delays;
use super::playlist::{Film, Id, Repeat};
use super::pointer::Grab;
use super::tracks::{Shown, SubtitleFile, Tracks};
use super::{Effect, OpenFilm, Ui, words};
use crate::core::{Opt, PlayState, Snapshot, Track, TrackKind};
use crate::place::Place;
use crate::settings::{Favorite, FilmTaste};
use crate::time::SECOND;
use std::ops::Range;
use std::path::PathBuf;

/// Time to read why a film did not open, before the list goes on.
const NEXT_AFTER_PROBLEM: i64 = 3 * SECOND;
/// Time to read why a film has to be chosen, and the name of its computer.
const CHOICE_TIME: i64 = 8 * SECOND;

/// Subtitles and sound that were given together with a film. They are for no other one.
#[derive(Clone, Debug)]
pub(super) struct Luggage {
    subtitles: Vec<SubtitleFile>,
    tracks: Vec<(TrackKind, PathBuf)>,
}

impl Ui {
    /// Somebody has found out what the film behind an address is called.
    pub(super) fn titled(&mut self, title: String, length_ns: Option<i64>) {
        if let Some(film) = &mut self.film {
            film.name = title.clone();
        }
        let Some(present) = self.list.present() else { return };
        let is_new = self.list.get(present).is_some_and(|film| film.length_ns.is_none());
        self.list.set_title(present, title);
        if let Some(length_ns) = length_ns.filter(|_| is_new) {
            self.list.set_length(present, length_ns);
        }
    }

    /// Title and artist of what plays, and whether something follows and comes before it.
    pub fn now_playing(&self) -> Option<(String, String, bool, bool)> {
        let film = self.film.as_ref().filter(|_| self.is_open() && self.core.state != PlayState::Opening)?;
        let title = self.tag("title").filter(|_| !self.core.traits.video);
        let artist = self.tag("artist").unwrap_or_default();
        Some((title.unwrap_or_else(|| film.name.clone()), artist, self.can_go(1), self.can_go(-1)))
    }

    /// What the film says about itself.
    pub(super) fn tag(&self, name: &str) -> Option<String> {
        let is_it =
            |detail: &&crate::core::Detail| detail.group == "tag" && detail.name.eq_ignore_ascii_case(name);
        self.details.iter().find(is_it).map(|detail| words::one_line(&detail.value))
    }

    /// The film that is open, or whose failure is on screen.
    pub fn film(&self) -> Option<&Place> {
        self.film.as_ref().map(|film| &film.place)
    }

    /// What the viewer has chosen for the open film, to be remembered with it.
    pub fn taste(&self) -> FilmTaste {
        FilmTaste {
            sound: self.tracks.kept_sound(),
            subtitles: self.tracks.kept_subtitles(),
            sound_delay: self.delays.sound,
            subtitle_delay: self.delays.subtitles,
        }
    }

    /// Play a film of the list.
    pub(super) fn play(&mut self, id: Id, start: Start, out: &mut Vec<Effect>) {
        self.list.pick(id);
        self.play_present(start, out);
    }

    fn play_present(&mut self, start: Start, out: &mut Vec<Effect>) {
        self.next_film_at = None;
        if let Some(film) = self.list.visit() {
            out.push(Effect::Open(film.clone(), start));
            self.follow_present();
        }
    }

    /// Play the first of these films to which the list goes by itself.
    fn begin(&mut self, films: Range<Id>, start: Start, out: &mut Vec<Effect>) {
        let first = films.start;
        let goes_to = films.into_iter().find(|id| self.list.may_go_to(*id));
        if goes_to != Some(first) {
            self.list.wait_for(first);
        }
        match goes_to {
            Some(id) => self.play(id, start, out),
            None => {
                self.expecting = false;
                self.ask_to_choose(first);
            }
        }
    }

    /// The list does not go to this film. The viewer sees where it is and can choose it.
    pub(super) fn ask_to_choose(&mut self, id: Id) {
        let Some(server) = self.list.get(id).and_then(Film::server) else { return };
        self.show_in_panel(id);
        self.explain(words::elsewhere(&server), CHOICE_TIME);
    }

    /// Begin another list. Everything that belonged to the one before goes with it.
    fn new_list(&mut self, films: Vec<Film>, first: usize, ending: Option<Ending>) {
        let films = self.list.replace(films, first);
        self.luggage.clear();
        self.promise(films, ending);
        self.settle_panel();
    }

    /// Play one film. The list holds only that one then.
    pub(super) fn open_place(&mut self, place: Place, start: Start, out: &mut Vec<Effect>) {
        self.new_list(vec![Film::new(place)], 0, None);
        self.play_present(start, out);
    }

    pub(super) fn given(&mut self, given: Given, out: &mut Vec<Effect>) {
        let Given { films, subtitles, tracks, unreadable, computers, how, first, start, ending, more } =
            given;
        self.list.choose_computers(computers);
        if films.is_empty() && subtitles.is_empty() && tracks.is_empty() {
            self.expecting = false;
            return self.notice(if unreadable {
                "この字幕ファイルは読めませんでした"
            } else {
                "動画が見つかりません"
            });
        }
        if films.is_empty() {
            return self.add_to_film(subtitles, tracks, out);
        }
        let plays = |film: &Film| self.film().is_some_and(|open| open.same(&film.place));
        if more && plays(&films[0]) {
            return self.join_the_first(films, ending);
        }
        let count = films.len();
        let new = match how {
            How::Play => {
                self.new_list(films, first, ending);
                self.list.films()[0].0
            }
            How::Join(place) => {
                let new = self.list.insert(place.unwrap_or(self.list.len()), films);
                if ending.is_some() {
                    self.promise(new.clone(), ending);
                }
                new.start
            }
        };
        let begins = new + first.min(count - 1) as Id;
        if !subtitles.is_empty() || !tracks.is_empty() {
            self.luggage.insert(begins, Luggage { subtitles, tracks });
        }
        if how == How::Play || self.film.is_none() {
            self.begin(begins..new + count as Id, start, out);
        } else {
            self.say("再生リストに足しました", &words::films(count));
        }
    }

    /// Explorer hands over films one by one. The first of these plays already, and goes on under its new number.
    fn join_the_first(&mut self, films: Vec<Film>, ending: Option<Ending>) {
        let luggage = self.list.present().and_then(|id| self.luggage.remove(&id));
        let films = self.list.replace_around_present(films);
        self.luggage = luggage.into_iter().map(|luggage| (films.start, luggage)).collect();
        self.promise(films, ending);
        if self.list.has_played() {
            self.keep_promise();
        }
        self.settle_panel();
    }

    /// Subtitles and sound for the open film.
    fn add_to_film(
        &mut self,
        subtitles: Vec<SubtitleFile>,
        tracks: Vec<(TrackKind, PathBuf)>,
        out: &mut Vec<Effect>,
    ) {
        self.expecting = false;
        if !self.is_open() {
            self.notice("字幕や音声は、動画を開いてから足してください");
        } else {
            if let Some(last) = self.tracks.files_added(subtitles) {
                self.choose_subtitles(Some(last), out);
            }
            if !tracks.is_empty() {
                out.push(Effect::AddTracks { files: tracks, by_viewer: true });
            }
        }
    }

    pub(super) fn neighbour_film(&mut self, offset: i32, out: &mut Vec<Effect>) {
        if self.film.is_none() && self.list.len() == 0 {
            return;
        }
        if self.list.is_alone() {
            out.push(Effect::FindNeighbour(offset));
        } else if self.list.step(offset).is_some() {
            self.play_present(Start::AsUsual, out);
        } else if let Some(waiting) = self.list.waiting(offset > 0) {
            self.ask_to_choose(waiting);
        } else {
            self.no_neighbour(offset > 0);
        }
    }

    pub(super) fn no_neighbour(&mut self, forward: bool) {
        self.notice(if forward {
            "これが最後の動画です"
        } else {
            "これが最初の動画です"
        });
    }

    /// The film from the folder takes the place of the open one.
    pub(super) fn found_neighbour(&mut self, film: Film, out: &mut Vec<Effect>) {
        self.new_list(vec![film], 0, None);
        self.play_present(Start::AsUsual, out);
    }

    pub(super) fn opening(&mut self, opening: Opening, out: &mut Vec<Effect>) {
        let Opening { place, name, taste, paused } = opening;
        if self.choices.is(Setting::Toasts) {
            self.show(words::notice(name.clone()), NAME_TIME);
        }
        self.film = Some(OpenFilm { place, name });
        self.forget_film();
        // It must not lie in front of the film. Loading goes on and has its line at the top.
        self.close_parts();
        self.delays = Delays { sound: taste.sound_delay, subtitles: taste.subtitle_delay };
        self.tracks = Tracks::new(taste.sound, taste.subtitles);
        // They stay in the luggage until the film is open, in case it takes more than one attempt.
        let luggage = self.list.present().and_then(|id| self.luggage.get(&id));
        let subtitles = luggage.map(|luggage| luggage.subtitles.clone()).unwrap_or_default();
        if let Some(last) = self.tracks.files_added(subtitles) {
            self.tracks.show(last, true);
        }
        self.core.state = PlayState::Opening;
        if paused {
            self.play_wish = self.wish(false);
        }
        self.send_delays(out);
        self.send_view(out);
    }

    /// Everything that belongs to one film only.
    pub(super) fn forget_film(&mut self) {
        // The serial keeps counting in the core, so it is the one part that stays valid.
        self.core = Snapshot { serial: self.core.serial, ..Snapshot::default() };
        self.expecting = false;
        self.problem = None;
        self.next_film_at = None;
        self.rests_since = None;
        self.chapters.clear();
        self.details.clear();
        self.tracks = Tracks::default();
        self.subtitles_told = false;
        self.delays = Delays::default();
        self.unsent_delays = None;
        (self.marks, self.marks_told) = ((None, None), true);
        self.look = Look::default();
        self.typing = None;
        self.waiting_since = None;
        self.tell_jump = None;
        self.previews.clear();
        self.preview_asked = None;
        self.drift.clear();
        self.stats = None;
        self.play_wish = None;
        self.seek_wish = None;
        self.click = None;
        self.asks_recycle = None;
        if matches!(self.grab, Some(Grab::Seek { .. } | Grab::Inside(_))) {
            self.grab = None;
        }
        self.forget_sheet();
    }

    /// The film is open, and everything about it is known, or known anew.
    pub(super) fn learn(&mut self, facts: Facts, out: &mut Vec<Effect>) {
        let Facts { sound, video, subtitles, chapters, details } = facts;
        self.list.has_opened();
        self.keep_promise();
        self.tracks.list(sound, video, subtitles);
        // One chapter alone divides nothing.
        self.chapters = if chapters.len() > 1 { chapters } else { Vec::new() };
        self.details = details;
        self.settle_tracks(out);
        if !std::mem::replace(&mut self.marks_told, true) {
            out.push(Effect::SetRange(self.marks.0, self.marks.1));
        }
        let luggage = self.list.present().and_then(|id| self.luggage.remove(&id));
        if let Some(Luggage { tracks: files, .. }) = luggage.filter(|luggage| !luggage.tracks.is_empty()) {
            out.push(Effect::AddTracks { files, by_viewer: true });
        }
    }

    /// Tracks of other files have joined. What the viewer has added is what they want to see and hear.
    pub(super) fn tracks_joined(
        &mut self,
        facts: Facts,
        from: Vec<(i32, String)>,
        by_viewer: bool,
        out: &mut Vec<Effect>,
    ) {
        if from.is_empty() {
            if by_viewer {
                self.notice("このファイルからは何も足せませんでした");
            }
            return;
        }
        let last_of = |tracks: &[Track]| {
            from.iter().rev().map(|(id, _)| *id).find(|id| tracks.iter().any(|track| track.id == *id))
        };
        let (sound, subtitles) = (last_of(&facts.sound), last_of(&facts.subtitles));
        for (id, name) in from {
            self.tracks.came_from(id, name);
        }
        self.learn(facts, out);
        if let Some(id) = sound.filter(|_| by_viewer) {
            self.play_sound(id, out);
        }
        if let Some(id) = subtitles.filter(|_| by_viewer) {
            self.choose_subtitles(Some(Shown::Track(id)), out);
        }
    }

    pub(super) fn close_film(&mut self, out: &mut Vec<Effect>) {
        if self.film.is_some() {
            out.push(Effect::Close);
        }
    }

    pub(super) fn closed(&mut self) {
        self.film = None;
        self.toast = None;
        self.forget_film();
    }

    /// Put the film into the recycle bin and go on with the next one of the list.
    pub(super) fn recycle(&mut self, out: &mut Vec<Effect>) {
        let Some(place) = self.film().cloned() else { return };
        self.close_film(out);
        out.push(Effect::Recycle(place));
        self.list.remove(self.list.present().as_slice());
        self.settle_panel();
        if self.list.go_on().is_some() {
            self.play_present(Start::AsUsual, out);
        }
    }

    pub(super) fn has_ended(&mut self, out: &mut Vec<Effect>) {
        // One film alone begins again without being opened again.
        if self.list.is_alone() && self.list.repeat == Repeat::List {
            self.seek(0, out);
            return self.set_playing(true, out);
        }
        self.go_on(out);
    }

    /// The present film is over, or it did not open. Whoever has seen nothing yet of the list has to see why.
    fn go_on(&mut self, out: &mut Vec<Effect>) {
        if self.list.go_on().is_some() {
            self.play_present(Start::AsUsual, out);
        } else if self.list.has_played() {
            self.list_is_over(out);
        } else if let Some(waiting) = self.list.waiting(true) {
            self.ask_to_choose(waiting);
        }
    }

    pub(super) fn show_problem(&mut self, text: String, detail: String) {
        self.expecting = false;
        self.waiting_since = None;
        self.problem = Some((text, detail));
        self.forget_sheet();
        self.typing = None;
        self.list.has_failed();
        self.next_film_at = Some(self.now + NEXT_AFTER_PROBLEM);
    }

    pub(super) fn go_on_after_problem(&mut self, out: &mut Vec<Effect>) {
        if self.next_film_at.take_if(|at| *at <= self.now).is_some() {
            self.go_on(out);
        }
    }

    /// The present moment with the tracks that are heard and seen.
    pub(super) fn favorite(&self) -> Option<Favorite> {
        let film = self.film.as_ref().filter(|_| self.is_open())?;
        let (sound, subtitles) = (self.tracks.heard(), self.tracks.seen());
        Some(Favorite { place: film.place.clone(), position_ns: self.position(), sound, subtitles })
    }

    pub(super) fn open_favorite(&mut self, favorite: Favorite, out: &mut Vec<Effect>) {
        let Favorite { place, position_ns, sound, subtitles } = favorite;
        if self.is_open() && self.film().is_some_and(|film| film.same(&place)) {
            return self.jump(position_ns, out);
        }
        self.open_place(place, Start::Favorite { position_ns, sound, subtitles }, out);
    }

    pub(super) fn set_repeat(&mut self, repeat: Repeat, out: &mut Vec<Effect>) {
        self.list.repeat = repeat;
        out.push(Effect::SetOption(Opt::Loop, (repeat == Repeat::Film) as i32));
        self.say("くり返し", words::repeat(repeat));
    }
}
