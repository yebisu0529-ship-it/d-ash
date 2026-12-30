// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Sound tracks and subtitles: which ones play, how they are changed, and where the lines stand.

use super::super::events::Given;
use super::super::playlist::Film;
use super::super::tracks::{Kept, Shown, SubtitleFile};
use super::*;
use crate::core::{Opt, TrackKind};
use crate::place::Place;
use crate::subtitles::{Cues, embedded_cue};
use std::path::PathBuf;

fn file(name: &str, start: i64, text: &str) -> SubtitleFile {
    let mut cues = Cues::default();
    cues.insert(embedded_cue(start * SECOND, (start + 5) * SECOND, text).unwrap());
    (name.into(), cues)
}

impl Rehearsal {
    /// Add a subtitle file as if it had been dropped on the picture.
    fn drop_subtitles(&mut self, file: SubtitleFile) {
        self.send(Event::Given(Box::new(Given { subtitles: vec![file], ..Given::default() })));
    }

    fn selected(&self, kind: TrackKind) -> Option<i32> {
        self.core.tracks(kind).iter().find(|track| track.selected).map(|track| track.id)
    }

    fn caption(&self) -> String {
        let lines = |op: &Op| match op {
            Op::Caption(caption) => {
                caption.lines.iter().flatten().map(|run| run.text.clone()).collect::<Vec<_>>().join("")
            }
            _ => String::new(),
        };
        [LayerId::CaptionTop, LayerId::CaptionBottom]
            .iter()
            .flat_map(|id| self.layer(*id).ops)
            .map(|op| lines(&op))
            .collect()
    }
}

#[test]
fn lines_of_the_film_appear_and_disappear_in_time() {
    let mut player = Rehearsal::playing();
    assert_eq!(player.caption(), "ここから海まで、歩いて十分。");
    player.wait(4000);
    assert_eq!(player.caption(), "");
    let next = player.ui.next_change().unwrap();
    assert!((next - player.now() - SECOND).abs() < 20 * MS, "it wakes for the line at 7 s");
    player.wait(1010);
    assert!(player.caption().starts_with("昼の光"));
}

#[test]
fn a_delay_moves_the_lines_and_the_core_hears_only_the_last_value() {
    let mut player = Rehearsal::playing();
    for _ in 0..10 {
        player.send(Event::Key { chord: super::super::keys::Chord::read("F2").unwrap(), repeat: false });
        player.wait(50);
    }
    assert_eq!(player.says(), "字幕のずれ  +1,000 ms");
    assert_eq!(player.core.get_option(Opt::SubtitleDelay), 0, "the key may still be held");
    player.wait(200);
    assert_eq!(player.core.get_option(Opt::SubtitleDelay), 1000);
    player.command(Command::SeekStart);
    player.wait(2800);
    assert_eq!(player.caption(), "");
    player.wait(400);
    assert_eq!(player.caption(), "ここから海まで、歩いて十分。", "a second later than the film says");
    player.command(Command::SubtitleDelay(None));
    assert_eq!(player.says(), "字幕のずれ  0 ms");
    player.key("Num+");
    assert_eq!(player.says(), "音のずれ  +10 ms");
    player.wait(300);
    assert_eq!(player.core.get_option(Opt::SoundDelay), 10);
}

#[test]
fn subtitles_can_be_changed_and_switched_off() {
    let mut player = Rehearsal::playing();
    player.key("W");
    assert_eq!((player.says(), player.selected(TrackKind::Subtitle)), ("字幕  切".into(), None));
    assert_eq!(player.caption(), "");
    player.key("W");
    assert_eq!(player.says(), "字幕  日本語");
    assert!(!player.caption().is_empty(), "at once, because the core sends the lines again");
    player.key("B");
    assert_eq!(player.says(), "字幕  日本語  すべてのせりふ");
    assert_eq!(player.caption(), "", "the core draws these");
    player.key("Shift+B");
    assert_eq!(player.selected(TrackKind::Subtitle), Some(3));
}

#[test]
fn a_dropped_file_is_shown_and_named() {
    let mut player = Rehearsal::playing();
    player.drop_subtitles(file("別の字幕.srt", 1, "ドロップした字幕"));
    assert_eq!(player.says(), "字幕  別の字幕.srt");
    assert_eq!(player.caption(), "ドロップした字幕");
    assert_eq!(player.selected(TrackKind::Subtitle), None, "the core need not send its own");
    let mut nothing = Rehearsal::window();
    nothing.drop_subtitles(file("a.srt", 0, "x"));
    assert_eq!(nothing.says(), "字幕や音声は、動画を開いてから足してください");
}

#[test]
fn a_file_beside_the_film_is_shown_when_it_is_found() {
    let mut player = Rehearsal::playing();
    player.send(Event::SubtitlesFound(vec![file("demo.srt", 1, "隣の字幕")]));
    assert_eq!(player.caption(), "隣の字幕");
    player.key("B");
    player.send(Event::SubtitlesFound(vec![file("late.srt", 1, "遅い字幕")]));
    assert_ne!(player.caption(), "遅い字幕", "the viewer has chosen meanwhile");
}

#[test]
fn tracks_of_other_files_join_and_are_shown() {
    let mut player = Rehearsal::playing();
    let files = vec![(TrackKind::Subtitle, "C:/signs.ass".into())];
    let given = Given { tracks: files, ..Given::default() };
    player.send(Event::Given(Box::new(given)));
    assert_eq!(player.says(), "字幕  signs.ass");
    assert_eq!(player.selected(TrackKind::Subtitle), Some(1000));
    let sound = Given { tracks: vec![(TrackKind::Audio, "C:/dub.mka".into())], ..Given::default() };
    player.send(Event::Given(Box::new(sound)));
    assert_eq!(player.says(), "音声  3/3  dub.mka");
    assert_eq!(player.selected(TrackKind::Audio), Some(2000));
    let broken = Given { tracks: vec![(TrackKind::Audio, "C:/broken.mka".into())], ..Given::default() };
    player.send(Event::Given(Box::new(broken)));
    assert_eq!(player.says(), "このファイルからは何も足せませんでした");
}

#[test]
fn what_was_chosen_for_a_film_is_remembered_with_it() {
    let mut player = Rehearsal::playing();
    player.key("A");
    assert_eq!(player.says(), "音声  2/2  英語  Commentary");
    player.key("B");
    player.command(Command::SoundDelay(Some(5)));
    let taste = player.ui.taste();
    assert_eq!((&taste.sound, &taste.subtitles), (&Some(Kept::Track(2)), &Some(Kept::Track(4))));
    player.taste = taste;
    player.open("again.mkv");
    player.wait(500);
    assert_eq!([TrackKind::Audio, TrackKind::Subtitle].map(|kind| player.selected(kind)), [Some(2), Some(4)]);
    assert_eq!(player.core.get_option(Opt::SoundDelay), 50);
    player.open("another.mkv");
    player.wait(500);
    assert_eq!(player.selected(TrackKind::Audio), Some(1));
    assert_eq!(player.core.get_option(Opt::SoundDelay), 0);
}

#[test]
fn the_preferred_language_plays_from_the_beginning() {
    let mut player = Rehearsal::window();
    player.command(Command::Set(Setting::SoundLanguage, 2));
    player.open("film.mkv");
    player.wait(500);
    assert_eq!(player.selected(TrackKind::Audio), Some(2));
    assert_eq!(player.selected(TrackKind::Subtitle), Some(4), "English sound, so every line in Japanese");
}

#[test]
fn jumping_from_line_to_line() {
    let mut player = Rehearsal::playing();
    player.key("Shift+Y");
    assert!((player.seconds() - 7.0).abs() < 0.05);
    player.key("Shift+Y");
    assert!((player.seconds() - 40.0).abs() < 0.05);
    player.wait(2000);
    player.key("Y");
    assert!((player.seconds() - 40.0).abs() < 0.05, "to the beginning of this line first");
    player.key("Y");
    assert!((player.seconds() - 7.0).abs() < 0.05);
}

#[test]
fn a_change_of_sound_and_look_reaches_the_places_that_make_it() {
    let mut player = Rehearsal::playing();
    player.key("Shift+Up");
    assert_eq!(player.says(), "増幅  125 %");
    assert!(
        player.done.iter().any(|effect| matches!(effect, Effect::ShapeSound(shape) if shape.boost == 125))
    );
    player.key("Ctrl+Num+");
    assert_eq!(player.says(), "字幕の大きさ  110 %");
    assert_eq!(player.core.get_option(Opt::SubtitleSize), 1100);
    player.key("Ctrl+Shift+Num+");
    assert_eq!(player.core.get_option(Opt::SubtitleRaise), 20);
    let before = player.layer(LayerId::CaptionBottom).frame;
    player.key("Ctrl+Shift+Num+");
    assert!(player.layer(LayerId::CaptionBottom).frame.y1 < before.y1);
}

#[test]
fn subtitles_make_room_for_the_bar_without_being_drawn_again() {
    let mut player = Rehearsal::playing();
    let low = player.layer(LayerId::CaptionBottom);
    player.move_to(300.0, 300.0);
    let high = player.layer(LayerId::CaptionBottom);
    assert!(high.frame.y1 < player.ui.bar().area.y0);
    assert!(high.frame.y1 < low.frame.y1);
    assert_eq!(high.ops, low.ops, "only the place changes");
}

#[test]
fn subtitles_stay_in_sight_and_keep_their_size_in_a_zoomed_picture() {
    let mut player = Rehearsal::playing();
    let size = |player: &Rehearsal| match &player.layer(LayerId::CaptionBottom).ops[..] {
        [Op::Caption(caption)] => caption.size,
        other => panic!("{other:?}"),
    };
    let before = size(&player);
    for _ in 0..12 {
        player.command(Command::Zoom(1));
    }
    player.command(Command::Move(0, -20));
    assert!((size(&player) - before).abs() < 0.5);
    let frame = player.layer(LayerId::CaptionBottom).frame;
    assert!(frame.y1 <= 900.0 && frame.x0 >= 0.0 && frame.x1 <= 1600.0, "{frame:?}");
}

#[test]
fn subtitles_stay_beside_an_open_list() {
    let mut player = Rehearsal::playing();
    player.key("P");
    let frame = player.layer(LayerId::CaptionBottom).frame;
    assert!(frame.x1 <= player.ui.panel_places().unwrap().area.x0, "{frame:?}");
}

#[test]
fn nothing_is_shown_when_the_viewer_wants_no_subtitles() {
    let mut player = Rehearsal::window();
    player.command(Command::Set(Setting::Subtitles, super::super::choices::subtitles::NEVER));
    player.open("film.mkv");
    player.wait(3000);
    assert_eq!((player.caption(), player.ui.tracks.shown()), (String::new(), Shown::Off));
}

fn sound_file() -> (TrackKind, PathBuf) {
    (TrackKind::Audio, "C:/dub.mka".into())
}

#[test]
fn a_file_with_sound_leaves_the_subtitles_alone() {
    let mut player = Rehearsal::playing();
    player.drop_subtitles(file("mine.srt", 0, "mine"));
    player.command(Command::ShowSubtitles(Shown::Track(5)));
    let given = Given { tracks: vec![sound_file()], ..Given::default() };
    player.send(Event::Given(Box::new(given)));
    assert_eq!(player.selected(TrackKind::Audio), Some(1000), "the sound that was added plays");
    assert_eq!(player.ui.tracks.shown(), Shown::Track(5), "not the file from before");
    player.command(Command::PlaySoundTrack(2));
    player.drop_subtitles(file("other.srt", 0, "other"));
    assert_eq!(player.selected(TrackKind::Audio), Some(2));
}

#[test]
fn sound_and_subtitles_that_come_together_both_count() {
    let subtitles = (TrackKind::Subtitle, PathBuf::from("C:/signs.ass"));
    for tracks in [vec![sound_file(), subtitles.clone()], vec![subtitles, sound_file()]] {
        let mut player = Rehearsal::playing();
        player.command(Command::ShowSubtitles(Shown::Track(5)));
        player.command(Command::PlaySoundTrack(2));
        player.send(Event::Given(Box::new(Given { tracks, ..Given::default() })));
        let added = |kind| player.core.tracks(kind).iter().find(|track| track.added).map(|track| track.id);
        let (sound, subtitles) = (added(TrackKind::Audio).unwrap(), added(TrackKind::Subtitle).unwrap());
        assert_eq!(player.selected(TrackKind::Audio), Some(sound));
        assert_eq!(player.ui.tracks.shown(), Shown::Track(subtitles));
    }
}

fn with_files(films: &[&str]) -> Event {
    let films = films.iter().map(|name| Film::new(Place::read(name).unwrap())).collect();
    let subtitles = vec![file("mine.srt", 0, "mine")];
    Event::Given(Box::new(Given { films, subtitles, tracks: vec![sound_file()], ..Given::default() }))
}

#[test]
fn files_that_came_with_a_film_do_not_join_another_one() {
    let mut player = Rehearsal::window();
    player.send(with_files(&["broken.mkv", "next.mkv"]));
    player.send(Event::Problem("開けません。".into(), String::new()));
    player.wait(5000);
    assert_eq!(player.film(), "next.mkv");
    assert_eq!((player.ui.tracks.shown(), player.selected(TrackKind::Audio)), (Shown::Track(3), Some(1)));
    assert!(!player.done.iter().any(|effect| matches!(effect, Effect::AddTracks { .. })));
}

#[test]
fn files_that_came_with_a_film_wait_until_it_opens() {
    let mut player = Rehearsal::window();
    player.send(with_files(&["film.mkv"]));
    // Its disk was asleep. The viewer tries once more.
    player.send(Event::Problem("開けません。".into(), String::new()));
    player.command(Command::Reopen);
    player.wait(3000);
    assert_eq!((player.caption().as_str(), player.selected(TrackKind::Audio)), ("mine", Some(1000)));
}

#[test]
fn files_that_came_with_a_film_stay_with_it_when_others_join_the_list() {
    let mut player = Rehearsal::window();
    player.send(with_files(&["film.mkv"]));
    // Explorer has opened a second one at the same moment.
    let films = ["film.mkv", "other.mkv"].map(|name| Film::new(Place::read(name).unwrap())).to_vec();
    player.send(Event::Given(Box::new(Given { films, more: true, ..Given::default() })));
    player.wait(3000);
    assert_eq!((player.film().as_str(), player.ui.list.len()), ("film.mkv", 2));
    assert_eq!((player.caption().as_str(), player.selected(TrackKind::Audio)), ("mine", Some(1000)));
}

#[test]
fn a_favorite_keeps_what_is_really_heard_and_seen() {
    let kept = |name: &str, prepare: &dyn Fn(&mut Rehearsal)| {
        let mut player = Rehearsal::window();
        prepare(&mut player);
        player.open(name);
        player.wait(2000);
        let done = player.command(Command::AddFavorite);
        let favorite = done.iter().find_map(|effect| match effect {
            Effect::AddFavorite(favorite) => Some(favorite.clone()),
            _ => None,
        });
        favorite.map(|favorite| (favorite.sound, favorite.subtitles)).unwrap()
    };
    let none = super::super::choices::subtitles::NEVER;
    assert_eq!(kept("a.mkv", &|_| ()), (Some(Kept::Track(1)), Some(Kept::Track(3))), "chosen by the rule");
    let without = kept("a.mkv", &|player| {
        player.command(Command::Set(Setting::Subtitles, none));
    });
    assert_eq!(without.1, Some(Kept::Off), "that there are none is kept as well");
    assert_eq!(kept("bare.mkv", &|_| ()).1, None);
}
