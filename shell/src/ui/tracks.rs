// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The sound tracks and the subtitles of the open film: which there are, which one counts, and what the viewer has
//! chosen. Subtitles are tracks of the core, inside the film or from other files, or files that the shell has read
//! itself.

use super::choices::subtitles::{ALWAYS, NEVER};
use super::words;
use crate::core::{ADDED_TRACKS, Track};
use crate::subtitles::{Cue, Cues};

/// The name of a subtitle file and its lines.
pub type SubtitleFile = (String, Cues);

/// Which subtitles are on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    #[default]
    Off,
    /// A track, by the id the core gives it.
    Track(i32),
    /// A file, by a number that stays the same when others join.
    File(u32),
}

/// What the viewer has chosen, in words that mean the same when the film opens again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    Off,
    /// A track inside the film.
    Track(i32),
    /// A file, by its name.
    File(String),
}

/// Subtitles as they stand in the menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub shown: Shown,
    pub name: String,
    language: Option<i32>,
    /// From another file.
    outside: bool,
    forced: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Tracks {
    sound: Vec<Track>,
    video: Vec<Track>,
    subtitles: Vec<Track>,
    /// Which files tracks have come from.
    origins: Vec<(i32, String)>,
    /// Files that the shell has read.
    files: Vec<(u32, SubtitleFile)>,
    numbered: u32,
    /// The subtitles that the core has selected by itself when the film opened.
    suggested: Option<i32>,

    sound_wish: Option<Kept>,
    subtitle_wish: Option<Kept>,
    shown: Shown,
    /// What comes back when the viewer switches the subtitles on again.
    hidden: Option<Shown>,
    /// Lines of the shown track, which the core sends.
    lines: Cues,
    on_screen: Vec<Cue>,
}

/// The language that the name of a subtitle file says: `film.ja.srt`.
fn language_of_file(name: &str) -> Option<i32> {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    words::language(stem.rsplit_once('.')?.1)
}

impl Tracks {
    /// Those of a film that is about to open, and what the viewer has chosen for it before.
    pub fn new(sound_wish: Option<Kept>, subtitle_wish: Option<Kept>) -> Tracks {
        Tracks { sound_wish, subtitle_wish, ..Tracks::default() }
    }

    // What there is.

    /// Take over the tracks as the core lists them.
    pub fn list(&mut self, sound: Vec<Track>, video: Vec<Track>, subtitles: Vec<Track>) {
        if self.sound.is_empty() && self.subtitles.is_empty() {
            self.suggested = subtitles.iter().find(|track| track.selected).map(|track| track.id);
        }
        (self.sound, self.video, self.subtitles) = (sound, video, subtitles);
    }

    /// Which file a track has come from.
    pub fn came_from(&mut self, id: i32, file: String) {
        if self.origin(id).is_none() {
            self.origins.push((id, file));
        }
    }

    /// The core has opened the film anew. Tracks of other files join it again, and what was chosen stays chosen.
    pub fn open_again(&mut self) {
        self.sound_wish = self.kept_sound();
        self.subtitle_wish = self.kept_subtitles();
        self.origins.clear();
        self.sound.clear();
        self.subtitles.clear();
        self.lines.clear();
    }

    /// Put files at a place among the others, unless they are there already. Returns the number of the last one.
    fn put_files(&mut self, mut at: usize, files: Vec<SubtitleFile>) -> Option<u32> {
        let mut last = None;
        for file in files {
            let known = self.files.iter().find(|(_, known)| *known == file).map(|(number, _)| *number);
            if known.is_none() {
                self.numbered += 1;
                self.files.insert(at, (self.numbered, file));
                at += 1;
            }
            last = known.or(Some(self.numbered));
        }
        last
    }

    /// Files that lie beside the film. They come before those the viewer has added meanwhile.
    pub fn files_found(&mut self, files: Vec<SubtitleFile>) {
        self.put_files(0, files);
    }

    /// Files the viewer has added. Returns the last one of them, which they want to see.
    pub fn files_added(&mut self, files: Vec<SubtitleFile>) -> Option<Shown> {
        self.put_files(self.files.len(), files).map(Shown::File)
    }

    fn origin(&self, id: i32) -> Option<&String> {
        self.origins.iter().find(|(known, _)| *known == id).map(|(_, file)| file)
    }

    /// The export program knows the tracks of the film, and those of another file when somebody knows which one it is.
    pub fn sound_can_be_exported(&self) -> bool {
        let is_known =
            |track: &Track| self.origins.iter().any(|(id, _)| id / ADDED_TRACKS == track.id / ADDED_TRACKS);
        self.playing_sound().is_none_or(|track| !track.added || is_known(track))
    }

    fn track_from(&self, tracks: &[Track], file: &str) -> Option<i32> {
        tracks
            .iter()
            .find(|track| self.origin(track.id).is_some_and(|name| name == file))
            .map(|track| track.id)
    }

    // Sound and pictures.

    pub fn sound(&self) -> &[Track] {
        &self.sound
    }

    pub fn video(&self) -> &[Track] {
        &self.video
    }

    pub fn name_of(&self, track: &Track) -> String {
        self.origin(track.id).cloned().unwrap_or_else(|| words::track(track))
    }

    /// The sound track that plays.
    pub fn playing_sound(&self) -> Option<&Track> {
        self.sound.iter().find(|track| track.selected)
    }

    /// The sound track that belongs to the film now, if it is another one than the core plays: what the viewer has
    /// chosen, else one in the preferred language. A track from another file counts only when the film has no sound.
    pub fn wanted_sound(&self, language: i32) -> Option<i32> {
        let wish = match &self.sound_wish {
            Some(Kept::Track(id)) => self.sound.iter().find(|track| track.id == *id).map(|track| track.id),
            Some(Kept::File(name)) => self.track_from(&self.sound, name),
            _ => None,
        };
        let inside = || self.sound.iter().filter(|track| !track.added);
        let speaks = |track: &&Track| language > 0 && words::language(&track.language) == Some(language);
        let by_rule = || if inside().next().is_none() { self.sound.first() } else { inside().find(speaks) };
        let wanted = wish.or_else(|| by_rule().map(|track| track.id))?;
        (self.playing_sound().map(|track| track.id) != Some(wanted)).then_some(wanted)
    }

    /// Note that the core plays another sound track from now on.
    pub fn play_sound(&mut self, id: i32, by_viewer: bool) {
        for track in &mut self.sound {
            track.selected = track.id == id;
        }
        if by_viewer {
            self.sound_wish = self.playing_sound().map(|track| self.kept(track));
        }
    }

    pub fn show_video(&mut self, id: i32) {
        for track in &mut self.video {
            track.selected = track.id == id;
        }
    }

    /// The sound track before or after the one that plays, going round.
    pub fn next_sound(&self, offset: i32) -> Option<&Track> {
        let present = self.sound.iter().position(|track| track.selected).unwrap_or(0) as i32;
        self.sound.get((present + offset).rem_euclid(self.sound.len().max(1) as i32) as usize)
    }

    fn kept(&self, track: &Track) -> Kept {
        self.origin(track.id).map_or(Kept::Track(track.id), |file| Kept::File(file.clone()))
    }

    /// What the viewer has chosen for this film.
    pub fn kept_sound(&self) -> Option<Kept> {
        self.sound_wish.clone()
    }

    pub fn kept_subtitles(&self) -> Option<Kept> {
        self.subtitle_wish.clone()
    }

    /// The sound that plays, whoever has chosen it. `None` when there is no other one.
    pub fn heard(&self) -> Option<Kept> {
        self.playing_sound().filter(|_| self.sound.len() > 1).map(|track| self.kept(track))
    }

    /// The subtitles on screen, whoever has chosen them, or that there are none. `None` when the film has no subtitles.
    pub fn seen(&self) -> Option<Kept> {
        (!self.candidates().is_empty()).then(|| self.kept_shown())
    }

    fn kept_shown(&self) -> Kept {
        match self.shown {
            Shown::Off => Kept::Off,
            Shown::Track(id) => match self.subtitles.iter().find(|track| track.id == id) {
                Some(track) => self.kept(track),
                None => Kept::Track(id),
            },
            Shown::File(_) => Kept::File(self.shown_name()),
        }
    }

    // Subtitles.

    /// All subtitles there are: files first, then the tracks of the core.
    pub fn candidates(&self) -> Vec<Candidate> {
        let files = self.files.iter().map(|(number, (name, _))| Candidate {
            shown: Shown::File(*number),
            name: name.clone(),
            language: language_of_file(name),
            outside: true,
            forced: false,
        });
        let tracks = self.subtitles.iter().map(|track| Candidate {
            shown: Shown::Track(track.id),
            name: self.name_of(track),
            language: words::language(&track.language)
                .or_else(|| self.origin(track.id).and_then(|name| language_of_file(name))),
            outside: track.added,
            forced: track.forced,
        });
        files.chain(tracks).collect()
    }

    pub fn shown(&self) -> Shown {
        self.shown
    }

    /// What is on screen is called this.
    pub fn shown_name(&self) -> String {
        let candidates = self.candidates();
        let name = candidates.into_iter().find(|candidate| candidate.shown == self.shown);
        name.map_or_else(|| words::on_off(false).to_string(), |candidate| candidate.name)
    }

    fn find(&self, kept: &Kept) -> Option<Shown> {
        match kept {
            Kept::Off => Some(Shown::Off),
            Kept::Track(id) => self
                .subtitles
                .iter()
                .any(|track| track.id == *id && !track.added)
                .then_some(Shown::Track(*id)),
            Kept::File(name) => {
                let file = self.files.iter().find(|(_, (known, _))| known == name);
                let track = || self.track_from(&self.subtitles, name).map(Shown::Track);
                file.map(|(number, _)| Shown::File(*number)).or_else(track)
            }
        }
    }

    /// The subtitles that belong on screen now: what the viewer has chosen, else what the rule says. A file goes before
    /// the tracks inside the film, because somebody has put it there. Nobody needs the lines that they hear, whatever the
    /// film calls the usual ones. What it marks as forced is something else: signs, songs, and other languages.
    pub fn wanted_subtitles(&self, rule: i32, language: i32) -> Shown {
        if let Some(chosen) = self.subtitle_wish.as_ref().and_then(|wish| self.find(wish)) {
            return chosen;
        }
        if rule == NEVER {
            return Shown::Off;
        }
        let candidates = self.candidates();
        let speaks = |candidate: &&Candidate| language > 0 && candidate.language == Some(language);
        let beside = || candidates.iter().filter(|candidate| candidate.outside);
        let fitting = beside().find(|file| language == 0 || file.language.is_none() || speaks(file));
        if let Some(file) = fitting.or_else(|| beside().next()) {
            return file.shown;
        }
        let inside = || candidates.iter().filter(|candidate| !candidate.outside);
        let suggested =
            inside().find(|track| self.suggested.is_some_and(|id| track.shown == Shown::Track(id)));
        // Whoever does not understand the sound needs all lines, and not only the forced ones.
        let mine = || inside().filter(speaks).min_by_key(|track| track.forced);
        let sound = self.playing_sound().and_then(|track| words::language(&track.language));
        let is_heard = |track: &Candidate| track.language.is_some() && track.language == sound;
        let wanted = if rule == ALWAYS {
            mine().or(suggested).or_else(|| inside().next())
        } else if language > 0 && sound == Some(language) {
            let forced = || inside().filter(|track| track.forced);
            forced().find(speaks).or_else(|| forced().find(|track| track.language.is_none()))
        } else {
            mine().or(suggested.filter(|track| track.forced || !is_heard(track)))
        };
        wanted.map_or(Shown::Off, |track| track.shown)
    }

    /// Lines of a track come from the core after this.
    pub fn show(&mut self, shown: Shown, by_viewer: bool) {
        if by_viewer {
            self.hidden =
                if shown == Shown::Off { Some(self.shown).filter(|now| *now != Shown::Off) } else { None };
        }
        self.shown = shown;
        self.lines.clear();
        if by_viewer {
            self.subtitle_wish = Some(self.kept_shown());
        }
    }

    /// The ones before or after the present ones, going round: off, then files, then tracks. `None` when there are no
    /// subtitles at all.
    pub fn next_subtitles(&self, offset: i32) -> Option<Shown> {
        let all: Vec<Shown> =
            std::iter::once(Shown::Off).chain(self.candidates().into_iter().map(|one| one.shown)).collect();
        let present = all.iter().position(|shown| *shown == self.shown).unwrap_or(0) as i32;
        (all.len() > 1).then(|| all[(present + offset).rem_euclid(all.len() as i32) as usize])
    }

    /// Off while something is shown, else what was shown before, or the best there is.
    pub fn switched(&self, language: i32) -> Option<Shown> {
        if self.shown != Shown::Off {
            return Some(Shown::Off);
        }
        let there = |shown: &Shown| self.candidates().iter().any(|candidate| candidate.shown == *shown);
        let best = || {
            let undecided = Tracks { subtitle_wish: None, ..self.clone() };
            Some(undecided.wanted_subtitles(ALWAYS, language)).filter(|shown| *shown != Shown::Off)
        };
        self.hidden.filter(there).or_else(best)
    }

    // Lines.

    /// The core has sent a line. One of a track that is no longer shown comes too late.
    pub fn line(&mut self, track: i32, cue: Cue) {
        if self.shown == Shown::Track(track) {
            self.lines.insert(cue);
        }
    }

    fn cues(&self) -> Option<&Cues> {
        match self.shown {
            Shown::Off => None,
            Shown::Track(_) => Some(&self.lines),
            Shown::File(number) => {
                self.files.iter().find(|(known, _)| *known == number).map(|(_, (_, cues))| cues)
            }
        }
    }

    /// The core draws the shown track into the picture, so its lines are only there to say when somebody speaks.
    fn drawn_by_core(&self) -> bool {
        self.subtitles.iter().any(|track| track.drawn && Shown::Track(track.id) == self.shown)
    }

    pub fn on_screen(&self) -> &[Cue] {
        &self.on_screen
    }

    /// Bring the lines on screen to a moment of the film.
    pub fn go_to(&mut self, at_ns: i64) {
        let now: Vec<&Cue> = match self.cues().filter(|_| !self.drawn_by_core()) {
            Some(cues) => cues.at(at_ns).filter(|cue| !cue.lines.is_empty()).collect(),
            None => Vec::new(),
        };
        if !now.iter().copied().eq(self.on_screen.iter()) {
            self.on_screen = now.into_iter().cloned().collect();
        }
    }

    /// When the lines on screen change next, in the time of the film.
    pub fn next_change(&self, at_ns: i64) -> Option<i64> {
        self.cues().filter(|_| !self.drawn_by_core())?.next_change(at_ns)
    }

    /// Where the line before or after a moment begins.
    pub fn line_beside(&self, at_ns: i64, direction: i32) -> Option<i64> {
        self.cues()?.start_beside(at_ns, direction)
    }
}

#[cfg(test)]
mod tests {
    use super::super::choices::subtitles::BY_LANGUAGE;
    use super::*;
    use crate::subtitles::embedded_cue;
    use crate::time::SECOND;

    const JAPANESE: i32 = 1;
    const ENGLISH: i32 = 2;

    fn file(name: &str) -> SubtitleFile {
        let mut cues = Cues::default();
        cues.insert(embedded_cue(0, 10 * SECOND, name).unwrap());
        (name.to_string(), cues)
    }

    fn track(id: i32, language: &str) -> Track {
        Track { id, language: language.into(), codec: "subrip".into(), ..Track::default() }
    }

    fn selected(track: Track) -> Track {
        Track { selected: true, ..track }
    }

    /// A film with Japanese or English sound and these subtitles.
    fn film(sound: &str, subtitles: Vec<Track>) -> Tracks {
        let mut tracks = Tracks::default();
        tracks.list(vec![selected(track(1, sound)), track(2, "fr")], Vec::new(), subtitles);
        tracks
    }

    fn on_screen(tracks: &mut Tracks) -> String {
        tracks.go_to(SECOND);
        let runs = tracks.on_screen().iter().flat_map(|cue| cue.lines.iter().flatten());
        runs.map(|run| run.text.as_str()).collect()
    }

    #[test]
    fn whoever_understands_the_sound_needs_no_lines() {
        let both = || vec![track(3, "en"), track(4, "ja")];
        assert_eq!(film("jpn", both()).wanted_subtitles(BY_LANGUAGE, JAPANESE), Shown::Off);
        assert_eq!(film("eng", both()).wanted_subtitles(BY_LANGUAGE, JAPANESE), Shown::Track(4));
        assert_eq!(film("eng", both()).wanted_subtitles(BY_LANGUAGE, ENGLISH), Shown::Off);
        // The film calls these the usual ones, for people who do not hear well.
        let usual = |language| film("ja", vec![selected(track(3, language)), track(4, "ja")]);
        for language in ["ja", "en", ""] {
            assert_eq!(usual(language).wanted_subtitles(BY_LANGUAGE, JAPANESE), Shown::Off, "{language}");
        }
        assert_eq!(usual("ja").wanted_subtitles(BY_LANGUAGE, 0), Shown::Off, "one hears them");
        assert_eq!(usual("en").wanted_subtitles(BY_LANGUAGE, 0), Shown::Track(3), "as the film wants it");
    }

    #[test]
    fn signs_and_songs_are_for_those_who_understand_the_rest() {
        let forced = |id, language: &str| Track { forced: true, ..track(id, language) };
        let all = |sound| film(sound, vec![forced(3, "ja"), track(4, "ja"), forced(5, "en")]);
        assert_eq!(all("ja").wanted_subtitles(BY_LANGUAGE, JAPANESE), Shown::Track(3));
        assert_eq!(all("en").wanted_subtitles(BY_LANGUAGE, JAPANESE), Shown::Track(4), "every line");
        assert_eq!(all("ja").wanted_subtitles(ALWAYS, JAPANESE), Shown::Track(4), "every line");
        assert_eq!(all("ja").wanted_subtitles(NEVER, JAPANESE), Shown::Off);
        let untold = film("ja", vec![track(3, "ja"), forced(4, "en"), forced(5, "")]);
        assert_eq!(untold.wanted_subtitles(BY_LANGUAGE, JAPANESE), Shown::Track(5), "nobody says in which");
        let suggested = film("ja", vec![selected(forced(3, "ja"))]);
        assert_eq!(suggested.wanted_subtitles(BY_LANGUAGE, 0), Shown::Track(3));
    }

    #[test]
    fn what_is_heard_and_seen_is_known_without_any_choice() {
        let mut tracks = film("en", vec![track(3, "ja"), track(4, "en")]);
        tracks.show(Shown::Track(3), false);
        assert_eq!((tracks.kept_sound(), tracks.kept_subtitles()), (None, None), "nobody has chosen");
        assert_eq!((tracks.heard(), tracks.seen()), (Some(Kept::Track(1)), Some(Kept::Track(3))));
        tracks.files_found(vec![file("film.srt")]);
        tracks.show(Shown::File(1), false);
        assert_eq!(tracks.seen(), Some(Kept::File("film.srt".into())));
        tracks.show(Shown::Off, false);
        assert_eq!(tracks.seen(), Some(Kept::Off));
        assert_eq!(film("en", Vec::new()).seen(), None, "there is nothing to say about them");
    }

    #[test]
    fn the_other_rules() {
        let tracks = film("ja", vec![track(3, "en"), track(4, "ja")]);
        assert_eq!(tracks.wanted_subtitles(ALWAYS, JAPANESE), Shown::Track(4));
        assert_eq!(tracks.wanted_subtitles(ALWAYS, 5), Shown::Track(3), "better than none");
        assert_eq!(tracks.wanted_subtitles(NEVER, JAPANESE), Shown::Off);
        assert_eq!(film("ja", Vec::new()).wanted_subtitles(ALWAYS, JAPANESE), Shown::Off);
    }

    #[test]
    fn a_file_beside_the_film_goes_before_the_tracks_inside() {
        let mut tracks = film("ja", vec![selected(track(3, "ja"))]);
        tracks.files_found(vec![file("film.en.srt"), file("film.srt")]);
        let wanted = tracks.wanted_subtitles(BY_LANGUAGE, JAPANESE);
        tracks.show(wanted, false);
        assert_eq!(tracks.shown_name(), "film.srt", "not the English one");
        assert_eq!(on_screen(&mut tracks), "film.srt");
        let added = Track { added: true, drawn: true, ..track(9, "") };
        tracks.list(Vec::new(), Vec::new(), vec![track(3, "ja"), added]);
        tracks.came_from(9, "film.ass".into());
        assert_eq!(tracks.candidates().last().unwrap().name, "film.ass");
    }

    #[test]
    fn a_file_dropped_during_the_search_beside_the_film_stays_the_chosen_one() {
        let mut tracks = film("ja", Vec::new());
        let dropped = tracks.files_added(vec![file("dropped.srt")]).unwrap();
        tracks.show(dropped, true);
        tracks.files_found(vec![file("film.srt"), file("film.en.srt")]);
        assert_eq!(tracks.shown_name(), "dropped.srt");
        assert_eq!(tracks.wanted_subtitles(BY_LANGUAGE, JAPANESE), dropped);
        assert_eq!(tracks.files_added(Vec::new()), None, "nothing new is nothing to show");
    }

    #[test]
    fn what_was_chosen_comes_back_with_the_film() {
        let mut first = film("en", vec![track(3, "ja"), track(4, "en")]);
        first.show(Shown::Track(4), true);
        first.play_sound(2, true);
        let (sound, subtitles) = (first.kept_sound(), first.kept_subtitles());
        assert_eq!((&sound, &subtitles), (&Some(Kept::Track(2)), &Some(Kept::Track(4))));

        let mut again = Tracks::new(sound, subtitles);
        again.list(
            vec![selected(track(1, "en")), track(2, "fr")],
            Vec::new(),
            vec![track(3, "ja"), track(4, "en")],
        );
        assert_eq!(again.wanted_sound(ENGLISH), Some(2));
        assert_eq!(again.wanted_subtitles(BY_LANGUAGE, JAPANESE), Shown::Track(4));

        let mut off = Tracks::new(None, Some(Kept::Off));
        off.files_found(vec![file("film.srt")]);
        assert_eq!(off.wanted_subtitles(ALWAYS, JAPANESE), Shown::Off);
        let mut gone = Tracks::new(None, Some(Kept::File("gone.srt".into())));
        gone.files_found(vec![file("film.srt")]);
        assert_eq!(
            gone.wanted_subtitles(BY_LANGUAGE, JAPANESE),
            Shown::File(1),
            "the rule, as long as it is not there"
        );
    }

    #[test]
    fn a_film_that_opens_again_keeps_tracks_of_other_files() {
        let mut tracks = film("en", vec![Track { added: true, ..track(9, "") }]);
        tracks.came_from(9, "elsewhere.ass".into());
        tracks.show(Shown::Track(9), true);
        tracks.open_again();
        tracks.list(vec![selected(track(1, "en"))], Vec::new(), Vec::new());
        assert_eq!(tracks.wanted_subtitles(BY_LANGUAGE, JAPANESE), Shown::Off, "it has not joined yet");
        tracks.list(vec![selected(track(1, "en"))], Vec::new(), vec![Track { added: true, ..track(7, "") }]);
        tracks.came_from(7, "elsewhere.ass".into());
        assert_eq!(tracks.wanted_subtitles(BY_LANGUAGE, JAPANESE), Shown::Track(7), "under its new number");
    }

    #[test]
    fn sound_in_the_preferred_language_and_from_other_files() {
        let added = |id| Track { added: true, ..track(id, "") };
        let mut tracks = film("en", Vec::new());
        assert_eq!(tracks.wanted_sound(0), None, "as the film wants it");
        assert_eq!(tracks.wanted_sound(ENGLISH), None, "it plays already");
        assert_eq!(tracks.wanted_sound(5), Some(2), "the French one");
        assert_eq!(tracks.wanted_sound(JAPANESE), None, "there is none");
        tracks.list(vec![selected(track(1, "en")), added(9)], Vec::new(), Vec::new());
        assert_eq!(tracks.wanted_sound(0), None);
        let mut silent = Tracks::default();
        silent.list(vec![added(9)], Vec::new(), Vec::new());
        assert_eq!(silent.wanted_sound(0), Some(9), "better than silence");
    }

    #[test]
    fn the_key_goes_round_through_everything_there_is() {
        assert_eq!(film("ja", Vec::new()).next_subtitles(1), None);
        let mut tracks = film("ja", vec![track(3, "ja")]);
        tracks.files_added(vec![file("added.srt")]);
        tracks.files_found(vec![file("beside.srt")]);
        let mut names = Vec::new();
        for offset in [1, 1, 1, 1, -1] {
            let next = tracks.next_subtitles(offset).unwrap();
            tracks.show(next, true);
            names.push(tracks.shown_name());
        }
        assert_eq!(names, ["beside.srt", "added.srt", "日本語", "切", "日本語"]);
        assert_eq!(tracks.next_sound(-1).unwrap().id, 2);
    }

    #[test]
    fn switching_off_and_on_brings_the_same_ones_back() {
        let mut tracks = film("ja", vec![track(3, "ja"), track(4, "en")]);
        assert_eq!(tracks.switched(JAPANESE), Some(Shown::Track(3)), "nothing was shown yet, so the best");
        tracks.show(Shown::Track(4), true);
        for expected in [Shown::Off, Shown::Track(4), Shown::Off] {
            let next = tracks.switched(JAPANESE).unwrap();
            assert_eq!(next, expected);
            tracks.show(next, true);
        }
        assert_eq!(film("ja", Vec::new()).switched(JAPANESE), None);
    }

    #[test]
    fn lines_of_other_tracks_and_of_those_the_core_draws_are_not_shown() {
        let mut tracks = film("en", vec![track(3, "ja"), Track { drawn: true, ..track(4, "ja") }]);
        tracks.show(Shown::Track(3), true);
        tracks.line(4, embedded_cue(0, 10 * SECOND, "late").unwrap());
        assert_eq!(on_screen(&mut tracks), "");
        tracks.line(3, embedded_cue(0, 10 * SECOND, "right").unwrap());
        assert_eq!(on_screen(&mut tracks), "right");
        tracks.show(Shown::Track(4), true);
        tracks.line(4, embedded_cue(5 * SECOND, 10 * SECOND, "drawn").unwrap());
        tracks.go_to(6 * SECOND);
        assert!(tracks.on_screen().is_empty());
        assert_eq!(tracks.line_beside(0, 1), Some(5 * SECOND), "but one can jump to them");
    }
}
