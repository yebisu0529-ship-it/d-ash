// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The sheet of the export, the line about the work, and what is said at its end.

use super::super::events::{Facts, Given};
use super::super::export::ExportEvent;
use super::*;
use crate::core::TrackKind;
use crate::export::{Codec, Recipe};

impl Rehearsal {
    fn told(&mut self, event: ExportEvent) {
        self.send(Event::Export(event));
    }

    /// Two seconds into an export.
    fn exporting() -> Rehearsal {
        let mut player = Rehearsal::playing();
        player.command(Command::ToggleExport);
        player.command(Command::Enter);
        player.told(ExportEvent::Started);
        player.wait(2000);
        player.told(ExportEvent::Progress { permille: 423, seconds_left: Some(80) });
        player
    }

    /// The place of a word on the sheet.
    fn word(&self, row: usize, word: usize) -> Rect {
        self.ui.export_places().expect("the sheet is open").rows[row].1[word]
    }
}

fn export_calls(effects: &[Effect]) -> Vec<(Recipe, String)> {
    let export = |effect: &Effect| match effect {
        Effect::Export { recipe, name } => Some((*recipe, name.clone())),
        _ => None,
    };
    effects.iter().filter_map(export).collect()
}

#[test]
fn the_sheet_stands_on_the_bar_while_the_film_goes_on() {
    let mut player = Rehearsal::playing();
    player.command(Command::ToggleExport);
    let text = player.text(LayerId::Sheet);
    assert_eq!(
        text.split('|').collect::<Vec<_>>(),
        [
            "大きさ",
            "元のまま",
            "1920×1080",
            "1440p",
            "4K",
            "コマ数",
            "元のまま",
            "23.976",
            "60",
            "120",
            "DLSS 5",
            "切",
            "弱め",
            "標準",
            "強め",
            "形式",
            "H.264",
            "HEVC",
            "AV1",
            "優先",
            "ほかの作業",
            "書き出し",
            "書き出す"
        ]
    );
    player.wait(5000);
    assert!(player.shows(LayerId::Sheet) && player.shows(LayerId::Bar), "both stay without a movement");
    assert!(!player.is_paused());
    player.command(Command::ToggleExport);
    assert!(!player.shows(LayerId::Sheet));
}

#[test]
fn escape_closes_the_sheet_before_it_leaves_full_screen() {
    let mut player = Rehearsal::playing();
    player.command(Command::Enter);
    player.command(Command::ToggleExport);
    player.command(Command::Escape);
    assert!(!player.shows(LayerId::Sheet));
    assert_eq!(fullscreen_calls(&player.done), [true]);
    player.command(Command::Escape);
    assert_eq!(fullscreen_calls(&player.done), [true, false]);
}

#[test]
fn a_click_beside_the_sheet_only_closes_it() {
    let mut player = Rehearsal::playing();
    player.command(Command::ToggleExport);
    player.click(PICTURE.0, PICTURE.1);
    assert!(!player.shows(LayerId::Sheet));
    assert!(!player.is_paused());
    player.click(PICTURE.0, PICTURE.1);
    assert!(player.is_paused(), "the next one is a click on the picture");
    assert!(fullscreen_calls(&player.done).is_empty(), "and not the second half of a double click");
    player.command(Command::ToggleExport);
    let play = player.ui.bar().play;
    player.click_on(play);
    assert!(!player.is_paused() && player.shows(LayerId::Sheet), "the bar works as always");
    let gap = player.word(0, 0);
    player.click(gap.x0 - 10.0, gap.y0 - 8.0);
    assert!(player.shows(LayerId::Sheet), "a click between the words does nothing");
}

#[test]
fn the_choices_on_the_sheet_make_the_new_film() {
    let mut player = Rehearsal::playing();
    let icon = player.ui.bar().export.unwrap();
    player.click_on(icon);
    for (row, word) in [(0, 2), (1, 0), (2, 3), (3, 2), (4, 1)] {
        player.click_on(player.word(row, word));
    }
    let action = player.ui.export_places().unwrap().action;
    let done = player.click_on(action);
    let recipe = Recipe { size: 2160, upscale: 2, rate: 0, neural: 1000, codec: Codec::Av1, hurry: true };
    assert_eq!(export_calls(&done), [(recipe, "demo 4K DLSS5.mp4".to_string())]);
    assert_eq!(player.ui.choices().codec, Codec::Av1, "the next export begins with this format");
    assert_eq!(player.ui.choices().get(Setting::Neural), 0, "but the film on screen stays as it is");
    assert!(player.shows(LayerId::Sheet), "until the file has a name");
}

#[test]
fn enter_starts_the_export_only_while_the_sheet_is_open() {
    let mut player = Rehearsal::playing();
    player.command(Command::ToggleExport);
    let done = player.command(Command::Enter);
    let recipe = Recipe { size: 1440, upscale: 2, rate: 60, neural: 0, codec: Codec::H264, hurry: false };
    assert_eq!(export_calls(&done), [(recipe, "demo 1440p 60fps.mp4".to_string())]);
    assert!(fullscreen_calls(&player.done).is_empty());
}

#[test]
fn the_line_about_the_work_shows_after_the_start_and_with_the_bar() {
    let mut player = Rehearsal::exporting();
    assert!(!player.shows(LayerId::Sheet) && !player.shows(LayerId::Bar));
    assert_eq!(player.text(LayerId::Working), "書き出し 42 %  残り 1:20");
    player.wait(900);
    assert!(player.shows(LayerId::Working));
    player.wait(200);
    assert!(!player.shows(LayerId::Working), "3 s after the start");
    player.move_to(300.0, 300.0);
    assert!(player.shows(LayerId::Working));
    player.told(ExportEvent::Progress { permille: 951, seconds_left: Some(0) });
    assert_eq!(player.text(LayerId::Working), "書き出し 95 %", "0:00 would say that it is over");
    player.told(ExportEvent::Progress { permille: 999, seconds_left: None });
    assert_eq!(player.text(LayerId::Working), "書き出し 99 %");
}

#[test]
fn in_a_narrow_window_the_two_lines_at_the_top_do_not_meet() {
    let size = Size { w: 426.0, h: 240.0 };
    let mut player = Rehearsal::sized(size.w, size.h);
    player.open("a.mkv");
    player.wait(1000);
    player.told(ExportEvent::Started);
    player.told(ExportEvent::Progress { permille: 100, seconds_left: Some(4000) });
    player.open("とても長い名前の動画、とても長い名前の動画、とても長い名前の動画.mkv");
    let is_text = |op: Op| if let Op::Text(text) = op { Some(text) } else { None };
    let name = player.layer(LayerId::Toast).ops.into_iter().find_map(is_text).unwrap();
    let work = player.ui.works()[0].2;
    assert!(name.at.x + name.max_width.unwrap() < work.x0 - 10.0);
}

#[test]
fn a_sound_that_cannot_be_exported_is_said_before_the_start() {
    let mut player = Rehearsal::playing();
    let said = "足した音声は書き出せないので、動画の音声で書き出します。|書き出す";
    let of_the_sheet = |player: &mut Rehearsal| {
        player.command(Command::ToggleExport);
        let text = player.text(LayerId::Sheet);
        player.command(Command::ToggleExport);
        text
    };
    let dub = (TrackKind::Audio, "C:/dub.mka".into());
    player.send(Event::Given(Box::new(Given { tracks: vec![dub], ..Given::default() })));
    assert!(player.ui.tracks.playing_sound().is_some_and(|track| track.added));
    assert!(!of_the_sheet(&mut player).contains("足した音声"), "its file is known");

    // As if it had come from somewhere else than a file.
    let second = player.core.add_tracks(TrackKind::Audio, "C:/second.mka".as_ref()).unwrap();
    player.send(Event::Facts(Box::new(Facts::of(&*player.core))));
    player.command(Command::PlaySoundTrack(second));
    let text = of_the_sheet(&mut player);
    assert!(text.ends_with(said), "{text}");
    player.command(Command::PlaySoundTrack(1));
    assert!(!of_the_sheet(&mut player).contains("足した音声"), "the film's own sound");
}

#[test]
fn one_export_at_a_time_and_a_way_to_stop_it() {
    let mut player = Rehearsal::exporting();
    let line = player.ui.works()[0].2;
    player.click_on(line);
    assert_eq!(player.text(LayerId::Sheet), "書き出し 42 %  残り 1:20|やめる");
    assert!(!player.shows(LayerId::Working), "the sheet says it already");
    assert!(!player.is_paused());
    assert!(player.command(Command::Enter).is_empty(), "a key pressed by mistake does not stop the work");
    let stop = player.ui.export_places().unwrap().action;
    assert!(player.click_on(stop).contains(&Effect::StopExport));
    assert_eq!(player.text(LayerId::Sheet), "書き出し やめています");
    player.told(ExportEvent::Stopped);
    assert!(!player.shows(LayerId::Sheet));
    assert_eq!(player.text(LayerId::Toast), "書き出しをやめました");
    player.command(Command::ToggleExport);
    assert!(player.text(LayerId::Sheet).starts_with("大きさ"), "now there is something to choose again");
}

#[test]
fn a_click_on_the_last_word_shows_the_new_file() {
    let mut player = Rehearsal::exporting();
    player.told(ExportEvent::Done { name: "demo 1440p 60fps.mp4".into() });
    assert_eq!(player.text(LayerId::Toast), "書き出しました  demo 1440p 60fps.mp4");
    player.wait(3900);
    let link = player.ui.toast_link().expect("4 s");
    assert!(player.click_on(link).contains(&Effect::ShowExport));
    assert!(!player.is_paused() && !player.shows(LayerId::Toast));
    player.command(Command::Next(Setting::Smooth));
    assert!(player.ui.toast_link().is_none(), "other toasts are no links");
}

#[test]
fn a_failed_export_says_why() {
    let mut player = Rehearsal::exporting();
    player.command(Command::ToggleExport);
    player.told(ExportEvent::Failed("空き容量が足りません。".into()));
    assert!(!player.shows(LayerId::Sheet) && !player.shows(LayerId::Working));
    player.wait(7000);
    assert_eq!(player.text(LayerId::Toast), "空き容量が足りません。");
    player.wait(1100);
    assert!(!player.shows(LayerId::Toast));
}

#[test]
fn the_sheet_belongs_to_its_film_and_the_work_does_not() {
    let mut player = Rehearsal::window();
    player.command(Command::ToggleExport);
    assert!(!player.shows(LayerId::Sheet), "no film");
    player.open("a.mkv");
    player.command(Command::ToggleExport);
    assert!(!player.shows(LayerId::Sheet), "nothing is known about it yet");
    player.wait(1000);
    player.command(Command::ToggleExport);
    assert!(player.shows(LayerId::Sheet));
    player.open("b.mkv");
    assert!(!player.shows(LayerId::Sheet));

    let mut player = Rehearsal::exporting();
    player.command(Command::ToggleExport);
    player.open("b.mkv");
    assert!(player.text(LayerId::Sheet).starts_with("書き出し 42 %"));
}

#[test]
fn subtitles_make_room_for_the_sheet() {
    let mut player = Rehearsal::playing();
    player.move_to(300.0, 300.0);
    let before = player.layer(LayerId::CaptionBottom).frame;
    player.command(Command::ToggleExport);
    let after = player.layer(LayerId::CaptionBottom).frame;
    assert!(after.y1 < before.y1 && after.y1 <= player.layer(LayerId::Sheet).frame.y0 + 1.0);
}

#[test]
fn everything_on_the_sheet_can_be_reached_in_every_window() {
    for (w, h) in [(426.0, 240.0), (640.0, 360.0), (1120.0, 630.0), (2560.0, 1440.0)] {
        let size = Size { w, h };
        let mut player = Rehearsal::sized(size.w, size.h);
        player.open("demo.mkv");
        player.wait(1000);
        player.command(Command::ToggleExport);
        let places = player.ui.export_places().unwrap();
        let mut all: Vec<Rect> = places.rows.iter().flat_map(|(_, words)| words.clone()).collect();
        all.push(places.action);
        let window = Rect::new(0.0, 0.0, w, h);
        for (index, place) in all.iter().enumerate() {
            let (first, last) = (Point::new(place.x0, place.y0), Point::new(place.x1 - 0.1, place.y1 - 0.1));
            assert!(window.contains(first) && window.contains(last), "{w}x{h}: {place:?}");
            let apart = |other: &Rect| {
                other.x0 >= place.x1 || other.x1 <= place.x0 || other.y0 >= place.y1 || other.y1 <= place.y0
            };
            assert!(all[index + 1..].iter().all(apart), "{w}x{h}: {place:?}");
        }
        let words = places.rows.iter().map(|(_, words)| words.len()).sum::<usize>();
        assert_eq!(words, 3 + 3 + 4 + 3 + 2);
    }
}
