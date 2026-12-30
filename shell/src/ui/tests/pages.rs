// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The settings window.

use super::super::actions::named;
use super::super::events::Abilities;
use super::super::keys::{Chord, Layout};
use super::super::pages::{Page, PagesEvent};
use super::super::view::pages::scene as pages_scene;
use super::*;
use crate::core::Opt;
use crate::core::demo::DemoFile;
use crate::draw::text::Type;
use crate::program::{HOME, NAME};
use std::rc::Rc;

impl Rehearsal {
    fn settings(page: Page) -> Rehearsal {
        let mut player = Rehearsal::playing();
        player.key("Ctrl+,");
        player.ui.show_page(page);
        player
    }

    pub(super) fn page_text(&self) -> String {
        let words = |layer: Layer| {
            let text = |op: Op| match op {
                Op::Text(text) => Some(text.spans.into_iter().map(|span| span.text).collect::<String>()),
                Op::Block(block) => Some(block.text),
                _ => None,
            };
            layer.ops.into_iter().filter_map(text).collect::<Vec<_>>().join("|")
        };
        pages_scene(&self.ui).into_iter().map(words).collect::<Vec<_>>().join("||")
    }

    pub(super) fn word_place(&self, text: &str) -> Rect {
        let pages = self.ui.pages.as_ref().expect("the window is open");
        let rows = self.ui.page_rows(pages.page);
        let places = self.ui.page_places(pages, &rows, &*self.ui.measure);
        for (row, (_, rects)) in rows.iter().zip(&places.placed) {
            if let Some(index) = row.words.iter().position(|word| word.text == text) {
                return rects[index];
            }
        }
        panic!("no {text} on this page: {rows:?}");
    }

    pub(super) fn press_page(&mut self, at: Point) -> Vec<Effect> {
        self.send(Event::Pages(PagesEvent::Pressed(at)))
    }

    /// Scroll until the word is on screen, and press it.
    pub(super) fn press_word(&mut self, text: &str) -> Vec<Effect> {
        for notches in [20.0].into_iter().chain([-1.0; 60]) {
            self.send(Event::Pages(PagesEvent::Wheel(notches)));
            let place = self.word_place(text);
            if place.y0 > 20.0 && place.y1 < 560.0 {
                break;
            }
        }
        self.press_page(self.word_place(text).middle())
    }

    fn key_in_settings(&mut self, name: &str) -> Vec<Effect> {
        self.send(Event::Pages(PagesEvent::Key { chord: Chord::read(name).unwrap(), repeat: false }))
    }
}

#[test]
fn a_change_acts_at_once_and_is_kept() {
    let mut player = Rehearsal::settings(Page::Picture);
    player.press_word("高画質");
    assert_eq!(player.core.get_option(Opt::Smooth), 3);
    assert_eq!(player.ui.choices().get(Setting::Smooth), 3);
    assert!(!player.shows(LayerId::Toast), "the window says it already");
    player.press_word("240");
    assert_eq!(player.core.get_option(Opt::SmoothMaxHz), 240);
    player.press_word("このページを元に戻す");
    assert_eq!([Opt::Smooth, Opt::SmoothMaxHz].map(|option| player.core.get_option(option)), [2, 120]);
}

#[test]
fn numbers_go_up_and_down_between_their_ends() {
    let mut player = Rehearsal::settings(Page::Play);
    assert!(player.page_text().contains("小さい移動|Shift+→|−|1 秒|＋|ふつうの移動|→|−|5 秒|＋"));
    let more = player.word_place("5 秒");
    for _ in 0..3 {
        player.press_page(Point::new(more.x1 + 26.0, more.middle().y));
    }
    assert_eq!(player.ui.choices().get(Setting::Jump), 8);
    let least = player.word_place("1 秒");
    player.press_page(Point::new(least.x0 - 26.0, least.middle().y));
    assert_eq!(player.ui.choices().get(Setting::JumpSmall), 1);
}

#[test]
fn many_values_open_a_menu() {
    let mut player = Rehearsal::settings(Page::Subtitles);
    let done = player.press_word("日本語");
    let [Effect::OpenSettingsMenu(menu)] = &done[..] else { panic!("{done:?}") };
    assert_eq!(menu.entries.len(), 11);
    player.send(Event::Fonts(vec!["游明朝".into(), "メイリオ".into()]));
    let done = player.press_word("いつもの書体");
    assert!(matches!(&done[..], [Effect::OpenSettingsMenu(menu)] if menu.entries.len() == 4));
    player.command(Command::UseFont(Some(1)));
    assert!(player.page_text().contains("書体|メイリオ"));
    let is_new = |op: &Op| matches!(op, Op::Caption(caption) if caption.font.as_deref() == Some("メイリオ"));
    assert!(pages_scene(&player.ui)[2].ops.iter().any(is_new), "the sample shows it");
}

#[test]
fn a_key_is_changed_by_pressing_the_new_one() {
    let mut player = Rehearsal::settings(Page::Keys);
    let is_paused = player.is_paused();
    player.press_word("Space");
    assert!(player.page_text().contains("キーを押す…"));
    player.key_in_settings("M");
    assert_eq!(player.is_paused(), is_paused, "it is only noted");
    assert!(player.page_text().ends_with("M は「消音」のキーでした。そちらからは外れました。"));
    player.key_in_settings("M");
    assert_ne!(player.is_paused(), is_paused, "and works from now on, also from this window");
    player.press_word("K");
    player.key_in_settings("Backspace");
    let keys = |player: &Rehearsal| player.ui.choices().keys.keys(named("play").unwrap()).len();
    assert_eq!(keys(&player), 1);
    player.press_word("M");
    player.key_in_settings("Esc");
    assert!(player.ui.shows_settings() && keys(&player) == 1, "thought better of it");
    player.press_word("MPC");
    assert_eq!(player.ui.choices().keys.layout, Layout::Mpc);
    player.press_word("このページを元に戻す");
    assert_eq!(player.ui.choices().keys, Default::default());
}

#[test]
fn a_key_that_stays_the_same_costs_no_other_one() {
    let mut player = Rehearsal::settings(Page::Keys);
    let keys = |player: &Rehearsal| player.ui.choices().keys.keys(named("play").unwrap());
    let before = keys(&player);
    for word in ["Space", "K"] {
        player.press_word(word);
        player.key_in_settings("Space");
        assert_eq!(keys(&player), before);
    }
}

#[test]
fn escape_closes_the_window_and_other_keys_still_mean_the_player() {
    let mut player = Rehearsal::settings(Page::Play);
    player.key_in_settings("Space");
    assert!(player.is_paused());
    player.key_in_settings("Esc");
    assert!(!player.ui.shows_settings());
    player.key("Ctrl+,");
    player.send(Event::Pages(PagesEvent::Closed));
    assert!(!player.ui.shows_settings());
}

#[test]
fn the_page_that_was_open_opens_again() {
    let mut player = Rehearsal::settings(Page::Sound);
    player.key("Ctrl+,");
    player.key("Ctrl+,");
    assert!(player.page_text().contains("出力先|Windowsの設定に従う"));
    let names = player.ui.page_places(player.ui.pages.as_ref().unwrap(), &[], &*player.ui.measure).names;
    player.press_page(names[4].1.middle());
    assert!(player.page_text().contains("いつも手前"));
}

#[test]
fn windows_and_other_programs_have_a_page() {
    let mut player = Rehearsal::settings(Page::Windows);
    let beside = format!("yt-dlp.exeを{}の隣に置く", crate::program::file_name());
    assert!(player.page_text().contains(&beside));
    assert!(player.press_word("登録する").contains(&Effect::Register(true)));
    player.send(Event::Abilities(Abilities { web_helper: true, registered: true, ..Abilities::default() }));
    assert!(player.press_word("登録を消す").contains(&Effect::Register(false)));
    assert!(player.press_word("Windowsの設定を開く").contains(&Effect::OpenWindowsSettings));
    assert!(player.page_text().contains("yt-dlpが見つかった"));
    assert!(player.press_word("使わない").contains(&Effect::UseMediaKeys(false)));
}

#[test]
fn everything_on_every_page_can_be_reached() {
    for (w, h) in [(860.0, 620.0), (640.0, 420.0)] {
        for page in Page::ALL {
            let mut player = Rehearsal::settings(page);
            player.send(Event::Pages(PagesEvent::Resize { size: Size { w, h }, scale: 1.0 }));
            let pages = |player: &Rehearsal| player.ui.pages.clone().unwrap();
            let rows = player.ui.page_rows(page);
            let mut reached = 0;
            for _ in 0..60 {
                let places = player.ui.page_places(&pages(&player), &rows, &*player.ui.measure);
                for (row, (_, rects)) in places.placed.iter().enumerate() {
                    for (word, rect) in rects.iter().enumerate() {
                        assert!(
                            rect.x0 >= 186.0 && rect.x1 <= w - 27.0,
                            "{page:?} {:?}",
                            rows[row].words[word]
                        );
                        let hit = player.ui.page_word_at(&places, rect.middle());
                        assert!(hit.is_none() || hit == Some((row, word)), "{page:?}: words overlap");
                    }
                }
                let last = places.placed.last().unwrap().1[0];
                reached =
                    reached.max(player.ui.page_word_at(&places, last.middle()).map_or(0, |(row, _)| row));
                player.send(Event::Pages(PagesEvent::Wheel(-1.0)));
            }
            assert_eq!(reached, rows.len() - 1, "{page:?} at {w}x{h}: the last row comes on screen");
        }
    }
}

/// With the letters that are really drawn, in the size in which the window opens.
#[test]
fn every_text_of_the_settings_has_room() {
    has_room_with(Type::new().unwrap());
}

/// Most PCs do not have the usual font.
#[test]
fn every_text_has_room_in_the_other_font_too() {
    has_room_with(Type::preferring("a font that nobody has").unwrap());
}

fn has_room_with(letters: Type) {
    let letters = Rc::new(letters);
    let size = Size { w: 1280.0, h: 720.0 };
    let mut player = Rehearsal::new(letters.clone(), crate::window::key_sign, size, 1.0, DemoFile::default());
    let width = |text: &str, size: f32| letters.text_width(text, size);
    let mut cut = Vec::new();
    for (web_helper, registered, layout) in [(true, true, Layout::Koma), (false, false, Layout::Mpc)] {
        player.send(Event::Abilities(Abilities { web_helper, registered, ..Abilities::default() }));
        player.ui.choices.keys.layout = layout;
        for page in Page::ALL {
            player.ui.show_page(page);
            let rows = player.ui.page_rows(page);
            let places = player.ui.page_places(player.ui.pages.as_ref().unwrap(), &rows, &*letters);
            for (row, (label, words)) in rows.iter().zip(&places.placed).filter(|(row, _)| !row.is_head) {
                let hint = if row.hint.is_empty() { 0.0 } else { 12.0 + width(&row.hint, 13.0) };
                let end = label.x + width(&row.label, 15.0) + hint;
                let free = words.first().is_none_or(|first| end + 8.0 < first.x0);
                cut.extend((!free).then(|| row.label.clone()));
                let is_cut = |word: &str, place: &Rect| {
                    let lines = letters.block_height(word, 15.0, place.w(), 99);
                    place.w() + 0.5 < width(word, 15.0) && place.h() + 0.5 < lines
                };
                let words = row.words.iter().zip(words).filter(|(word, place)| is_cut(&word.text, place));
                cut.extend(words.map(|(word, _)| word.text.clone()));
            }
        }
    }
    cut.dedup();
    assert!(cut.is_empty(), "these have too little room: {cut:?}");
}

#[test]
fn a_page_says_what_the_program_is_and_what_it_uses() {
    let mut player = Rehearsal::settings(Page::About);
    let able = |licenses| Event::Abilities(Abilities { licenses, ..Abilities::default() });
    player.send(able(true));
    let text = player.page_text();
    let expected = [
        NAME,
        env!("CARGO_PKG_VERSION"),
        "このソフトは、AI（Claude）に書かせて作りました。",
        HOME,
        "GPL-3.0-or-later",
        // NVIDIA's licence asks for these words.
        "NVIDIA RTX™ の技術を使っています。DLSS 5はNVIDIA NGX SDK、超解像とフレーム生成はNVIDIA Video Effects SDKによるものです。",
        "NVIDIAはこのソフトを後援も推奨もしていません。NVIDIA、GeForce、RTX、DLSSはNVIDIA Corporationの商標です。",
    ];
    for part in expected {
        assert!(text.contains(part), "{part} is missing in {text}");
    }
    assert_eq!(player.press_word(HOME), [Effect::OpenPage(HOME)]);
    assert_eq!(player.press_word("全文を開く"), [Effect::OpenLicenses]);

    // Where the program is made the texts are not beside it.
    player.send(able(false));
    assert!(player.press_word("全文を開く").is_empty());
}
