// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Playing as the viewer understands it: what they asked for counts before the core has done it. Here is everything that
//! moves through a film: jumps, chapters, marks, speed, tracks, and the place of the picture. Films open and end in
//! [`super::films`].

use super::choices::{Setting, on_top, speed_steps};
use super::look::{Frame, Look};
use super::pointer::Grab;
use super::tracks::Shown;
use super::{DRIFT_EVERY, DRIFT_TIME, Effect, STATS_EVERY, Stats, Ui, Wish, words};
use crate::core::{Opt, PlayState, Snapshot, TrackKind};
use crate::time::{MS, SECOND};

/// The core confirms a change within this time, or its own state counts again.
const WISH_TIME: i64 = 1500 * MS;
const SPEEDS: [u32; 12] = [250, 500, 750, 1000, 1250, 1500, 1750, 2000, 2500, 3000, 3500, 4000];
/// `previous` goes to the beginning of a chapter, unless it has only just begun.
const CHAPTER_BEGUN: i64 = 3 * SECOND;
/// A part between two marks that is shorter than this was a slip of the finger.
const SHORTEST_PART: i64 = 200 * MS;
/// A held key changes a delay many times, and only the last value counts.
const DELAY_SETTLES: i64 = 200 * MS;

/// Milliseconds, positive for later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Delays {
    pub sound: i32,
    pub subtitles: i32,
}

impl Ui {
    /// A film is there and nothing is wrong with it.
    pub fn is_open(&self) -> bool {
        self.film.is_some() && self.problem.is_none()
    }

    /// The film can be moved through. One without an end only runs on.
    pub(super) fn can_jump(&self) -> bool {
        !self.core.traits.live
    }

    pub(super) fn has_previews(&self) -> bool {
        self.is_open() && self.core.traits.video && !self.core.traits.remote && self.core.duration_ns > 0
    }

    pub fn playing(&self) -> bool {
        if let Some(Grab::Seek { play_after, .. }) = self.grab {
            return play_after;
        }
        match self.play_wish {
            Some(wish) => wish.value,
            None => matches!(self.core.state, PlayState::Playing | PlayState::Opening),
        }
    }

    pub(super) fn ended(&self) -> bool {
        self.core.state == PlayState::Ended && self.play_wish.is_none()
    }

    pub fn position(&self) -> i64 {
        let position = match (self.grab, self.seek_wish) {
            (Some(Grab::Seek { at_ns, .. }), _) => at_ns,
            (_, Some(wish)) => wish.value,
            _ => self.core.position_ns,
        };
        let end = if self.core.duration_ns > 0 { self.core.duration_ns } else { i64::MAX };
        position.clamp(0, end)
    }

    pub(super) fn wish<T>(&self, value: T) -> Option<Wish<T>> {
        Some(Wish { value, serial: self.core.serial, until: self.now + WISH_TIME })
    }

    pub(super) fn set_playing(&mut self, playing: bool, out: &mut Vec<Effect>) {
        self.play_wish = self.wish(playing);
        out.push(Effect::SetPaused(!playing));
    }

    pub(super) fn toggle_play(&mut self, out: &mut Vec<Effect>) {
        if !self.is_open() {
            return;
        }
        if self.ended() {
            self.seek(0, out);
        }
        self.set_playing(!self.playing(), out);
    }

    /// Stand still at the beginning.
    pub(super) fn stop(&mut self, out: &mut Vec<Effect>) {
        if self.is_open() {
            self.set_playing(false, out);
            if self.can_jump() {
                self.seek(0, out);
            }
            self.say_spans(words::notice("停止"));
        }
    }

    pub(super) fn seek(&mut self, to_ns: i64, out: &mut Vec<Effect>) {
        self.seek_wish = self.wish(to_ns);
        out.push(Effect::Seek(to_ns));
    }

    /// Seek on request of a key and say where to, because the bar may be hidden.
    pub(super) fn jump(&mut self, to_ns: i64, out: &mut Vec<Effect>) {
        if !self.is_open() || !self.can_jump() {
            return;
        }
        let duration = self.core.duration_ns;
        // The very end would close the video before anyone sees it.
        let last = if duration > 0 { (duration - 50 * MS).max(0) } else { i64::MAX };
        let to_ns = to_ns.clamp(0, last);
        if self.ended() {
            self.set_playing(true, out);
        }
        self.seek(to_ns, out);
        self.say_spans(words::position(to_ns, duration));
    }

    pub(super) fn step(&mut self, frames: i32, out: &mut Vec<Effect>) {
        if self.is_open() {
            self.play_wish = self.wish(false);
            self.seek_wish = None;
            out.push(Effect::Step(frames));
        }
    }

    pub(super) fn skip_key(&mut self, direction: i32, out: &mut Vec<Effect>) {
        if self.is_open() && self.can_jump() {
            self.seek_wish = None;
            // Only the core knows where it ends up.
            self.tell_jump = Some(self.core.serial);
            out.push(Effect::SkipKey(direction));
        }
    }

    // Chapters and marks.

    pub(super) fn present_chapter(&self) -> Option<usize> {
        self.chapter_at(self.position())
    }

    pub(super) fn chapter_at(&self, at_ns: i64) -> Option<usize> {
        self.chapters.iter().rposition(|chapter| chapter.start_ns <= at_ns)
    }

    pub(super) fn go_to_chapter(&mut self, index: usize, out: &mut Vec<Effect>) {
        let Some(chapter) = self.chapters.get(index).cloned() else { return };
        self.jump(chapter.start_ns, out);
        self.say(
            &words::chapter(index, &chapter.title),
            &words::clock(chapter.start_ns, self.core.duration_ns),
        );
    }

    /// The chapter that a step leads to, if there is one in that direction.
    fn chapter_beside(&self, offset: i32) -> Option<usize> {
        if !self.can_jump() || !self.is_open() {
            return None;
        }
        let position = self.position();
        let present = self.chapter_at(position);
        if offset > 0 {
            let next = present.map_or(0, |index| index + 1);
            return (next < self.chapters.len()).then_some(next);
        }
        let present = present?;
        if position - self.chapters[present].start_ns > CHAPTER_BEGUN {
            Some(present)
        } else {
            present.checked_sub(1)
        }
    }

    /// Whether a step to the chapter or film before or after leads anywhere.
    pub(super) fn can_go(&self, offset: i32) -> bool {
        self.chapter_beside(offset).is_some() || self.can_change_film(offset)
    }

    pub(super) fn can_change_film(&self, offset: i32) -> bool {
        let beside = if offset > 0 { self.neighbours.1 } else { self.neighbours.0 };
        if self.list.is_alone() { self.film.is_some() && beside } else { self.list.has_neighbour(offset) }
    }

    pub(super) fn neighbour(&mut self, offset: i32, out: &mut Vec<Effect>) {
        match self.chapter_beside(offset) {
            Some(chapter) => self.go_to_chapter(chapter, out),
            None => self.neighbour_film(offset, out),
        }
    }

    pub(super) fn set_marks(&mut self, a: Option<i64>, b: Option<i64>, out: &mut Vec<Effect>) {
        self.marks = match (a, b) {
            (Some(a), Some(b)) if a > b => (Some(b), Some(a)),
            marks => marks,
        };
        out.push(Effect::SetRange(self.marks.0, self.marks.1));
    }

    pub(super) fn mark(&mut self, second: bool, out: &mut Vec<Effect>) {
        if !self.is_open() || !self.can_jump() {
            return;
        }
        let here = self.position();
        let (a, b) = if second { (self.marks.0, Some(here)) } else { (Some(here), self.marks.1) };
        if a.zip(b).is_some_and(|(a, b)| (a - b).abs() < SHORTEST_PART) {
            return self.notice("AとBの間が短すぎます");
        }
        self.set_marks(a, b, out);
        let time = words::clock(here, self.core.duration_ns);
        // B before A changes places with it.
        let is_b = if second { a.is_none_or(|a| a < here) } else { b.is_some_and(|b| b < here) };
        self.say(if is_b { "B" } else { "A" }, &time);
    }

    pub(super) fn clear_marks(&mut self, out: &mut Vec<Effect>) {
        if self.marks != (None, None) {
            self.set_marks(None, None, out);
            self.say("A-B", "解除");
        }
    }

    /// The part that is repeated, from the first mark on.
    pub(super) fn marked_part(&self) -> Option<(i64, i64)> {
        match self.marks {
            (None, None) => None,
            (a, b) => Some((a.unwrap_or(0), b.unwrap_or(self.core.duration_ns))),
        }
    }

    // Speed, delays, tracks.

    pub(super) fn set_speed(&mut self, permille: u32, out: &mut Vec<Effect>) {
        self.speed = permille;
        out.push(Effect::SetOption(Opt::Speed, permille as i32));
        self.say("速さ", &words::speed(permille));
    }

    pub(super) fn change_speed(&mut self, faster: bool, out: &mut Vec<Effect>) {
        let now = self.speed;
        let step = match self.choices.get(Setting::SpeedSteps) {
            speed_steps::TEN => Some(100),
            speed_steps::QUARTER => Some(250),
            _ => None,
        };
        let next = match (step, faster) {
            (Some(step), true) => (now / step + 1) * step,
            (Some(step), false) => now.div_ceil(step).saturating_sub(1) * step,
            (None, true) => SPEEDS.into_iter().find(|speed| *speed > now).unwrap_or(now),
            (None, false) => SPEEDS.into_iter().rev().find(|speed| *speed < now).unwrap_or(now),
        };
        self.set_speed(next.clamp(SPEEDS[0], SPEEDS[SPEEDS.len() - 1]), out);
    }

    /// The moment whose lines are due now.
    pub(super) fn subtitle_time(&self) -> i64 {
        self.position() - self.delays.subtitles as i64 * MS
    }

    pub(super) fn delay_sound(&mut self, steps: Option<i32>) {
        if self.is_open() {
            self.delays.sound =
                steps.map_or(0, |steps| (self.delays.sound + steps * 10).clamp(-10_000, 10_000));
            self.unsent_delays = Some(self.now + DELAY_SETTLES);
            self.say("音のずれ", &words::delay(self.delays.sound));
        }
    }

    pub(super) fn delay_subtitles(&mut self, steps: Option<i32>) {
        if self.is_open() {
            let delay = steps.map_or(0, |steps| self.delays.subtitles + steps * 100);
            self.delays.subtitles = delay.clamp(-600_000, 600_000);
            self.unsent_delays = Some(self.now + DELAY_SETTLES);
            self.say("字幕のずれ", &words::delay(self.delays.subtitles));
        }
    }

    pub(super) fn send_delays(&mut self, out: &mut Vec<Effect>) {
        self.unsent_delays = None;
        out.push(Effect::SetOption(Opt::SoundDelay, self.delays.sound));
        out.push(Effect::SetOption(Opt::SubtitleDelay, self.delays.subtitles));
    }

    pub(super) fn send_settled_delays(&mut self, out: &mut Vec<Effect>) {
        if self.unsent_delays.is_some_and(|due| due <= self.now) {
            self.send_delays(out);
        }
    }

    pub(super) fn play_sound(&mut self, id: i32, out: &mut Vec<Effect>) {
        self.tracks.play_sound(id, true);
        out.push(Effect::SelectTrack(TrackKind::Audio, id));
        let sound = self.tracks.sound();
        let index = sound.iter().position(|track| track.id == id).unwrap_or(0);
        if let Some(track) = sound.get(index) {
            let label = format!("{}/{}  {}", index + 1, sound.len(), self.tracks.name_of(track));
            self.say("音声", &label);
        }
    }

    pub(super) fn next_sound(&mut self, offset: i32, out: &mut Vec<Effect>) {
        if self.is_open() {
            match self.tracks.next_sound(offset).map(|track| track.id) {
                Some(id) => self.play_sound(id, out),
                None => self.notice("音声はありません"),
            }
        }
    }

    fn show_subtitles(&mut self, shown: Shown, by_viewer: bool, out: &mut Vec<Effect>) {
        self.tracks.show(shown, by_viewer);
        let track = if let Shown::Track(id) = shown { id } else { -1 };
        out.push(Effect::SelectTrack(TrackKind::Subtitle, track));
    }

    /// The viewer wants these subtitles.
    pub(super) fn choose_subtitles(&mut self, shown: Option<Shown>, out: &mut Vec<Effect>) {
        if !self.is_open() {
            return;
        }
        match shown {
            Some(shown) => {
                self.show_subtitles(shown, true, out);
                let name = self.tracks.shown_name();
                self.say("字幕", &name);
            }
            None => self.notice("字幕はありません"),
        }
    }

    pub(super) fn subtitle_line(&mut self, direction: i32, out: &mut Vec<Effect>) {
        if let Some(start) = self.tracks.line_beside(self.subtitle_time(), direction) {
            self.jump(start + self.delays.subtitles as i64 * MS, out);
        }
    }

    /// Play the sound and show the subtitles that belong to the film by choice or by rule.
    pub(super) fn settle_tracks(&mut self, out: &mut Vec<Effect>) {
        if let Some(id) = self.tracks.wanted_sound(self.choices.get(Setting::SoundLanguage)) {
            self.tracks.play_sound(id, false);
            out.push(Effect::SelectTrack(TrackKind::Audio, id));
        }
        let (rule, language) =
            (self.choices.get(Setting::Subtitles), self.choices.get(Setting::SubtitleLanguage));
        let wanted = self.tracks.wanted_subtitles(rule, language);
        if wanted != self.tracks.shown() || !self.subtitles_told {
            self.subtitles_told = true;
            self.show_subtitles(wanted, false, out);
        }
    }

    // The place of the picture.

    pub(super) fn frame(&self) -> Frame {
        let pixels = |v: f32| (v * self.scale).round() as u32;
        Frame {
            window: (pixels(self.size.w), pixels(self.size.h)),
            place: self.core.place,
            video: self.core.video,
        }
    }

    pub(super) fn send_view(&self, out: &mut Vec<Effect>) {
        out.push(Effect::SetView(self.look.view(self.choices.get(Setting::Fit))));
    }

    /// Change the look of a moving picture. Others stay as they are.
    pub(super) fn change_look(
        &mut self,
        change: impl FnOnce(&mut Look, &Frame, i32),
        out: &mut Vec<Effect>,
    ) -> bool {
        if !self.is_open() || !self.core.traits.video {
            return false;
        }
        let (frame, fitting) = (self.frame(), self.choices.get(Setting::Fit));
        change(&mut self.look, &frame, fitting);
        self.send_view(out);
        true
    }

    pub(super) fn zoom(&mut self, factor: f64, around: Option<(f64, f64)>, out: &mut Vec<Effect>) {
        if self.change_look(|look, frame, _| look.zoom_by(factor, around, frame), out) {
            self.say("拡大", &words::percent(self.look.zoom()));
        }
    }

    // What the core says.

    pub(super) fn core_changed(&mut self, core: Snapshot, out: &mut Vec<Effect>) {
        if self.film.is_none() {
            return;
        }
        let begins = self.core.duration_ns == 0 && core.duration_ns > 0;
        self.core = core;
        let state = self.core.state;
        self.play_wish.take_if(|wish| match state {
            PlayState::Playing => wish.value,
            PlayState::Paused => !wish.value,
            PlayState::Opening | PlayState::Ended => false,
            PlayState::Empty | PlayState::Failed => true,
        });
        let (serial, position) = (self.core.serial, self.core.position_ns);
        self.seek_wish.take_if(|wish| wish.serial != serial && (position - wish.value).abs() < 1500 * MS);
        if self.tell_jump.is_some_and(|before| before != serial) {
            self.tell_jump = None;
            self.say_spans(words::position(position, self.core.duration_ns));
        }
        if let Some(present) = self.list.present().filter(|_| begins) {
            self.list.set_length(present, self.core.duration_ns);
        }
        if self.core.traits.waiting {
            self.waiting_since.get_or_insert(self.now);
        } else if !self.resolving {
            self.waiting_since = None;
        }
        if self.look.is_moved() && self.look.keep_inside(&self.frame()) {
            self.send_view(out);
        }
        self.collect_stats();
    }

    fn collect_stats(&mut self) {
        if !self.choices.is(Setting::Stats) {
            return;
        }
        let now = self.now;
        if self.core.state == PlayState::Playing
            && self.drift.back().is_none_or(|(at, _)| now - at >= DRIFT_EVERY)
        {
            self.drift.push_back((now, self.core.av_error_ns));
        }
        while self.drift.front().is_some_and(|(at, _)| now - at > DRIFT_TIME) {
            self.drift.pop_front();
        }
        if self.stats.as_ref().is_none_or(|stats| now - stats.taken >= STATS_EVERY) {
            self.stats = Some(Stats {
                core: self.core.clone(),
                taken: now,
                drift: self.drift.iter().copied().collect(),
            });
        }
    }

    /// Whether the window belongs above the others.
    pub fn wants_on_top(&self) -> bool {
        match self.choices.get(Setting::OnTop) {
            on_top::YES => true,
            on_top::PLAYING => self.is_open() && self.playing() && !self.ended(),
            _ => false,
        }
    }

    /// When a line of subtitles appears or disappears next, while the film plays.
    pub(super) fn next_caption_change(&self) -> Option<i64> {
        if !self.is_open() || !self.playing() || self.waits() {
            return None;
        }
        let at = self.subtitle_time();
        let change = self.tracks.next_change(at)?;
        Some(self.now + ((change - at) as i128 * 1000 / self.speed as i128) as i64)
    }
}
