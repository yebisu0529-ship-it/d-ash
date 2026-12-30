// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! A PC on which nothing can be played.

use super::super::actions::ListCommand;
use super::super::menu::Entry;
use super::*;
use crate::core::Lack;

fn lacking(lack: Lack) -> Rehearsal {
    let mut player = Rehearsal::window();
    player.send(Event::Lacks(lack));
    player
}

#[test]
fn the_window_says_what_is_missing_and_what_to_do() {
    let lacks = [
        (Lack::Card, "RTX 20"),
        (Lack::NewDriver, "580"),
        (Lack::NewCard, "RTX 20"),
        (Lack::Processor, "AVX2"),
    ];
    for (lack, says) in lacks {
        let mut player = lacking(lack);
        let text = player.text(LayerId::Center).replace('\u{a0}', " ");
        assert!(text.contains(says) && text.matches('。').count() == 1, "one sentence: {text}");
        player.wait(5000);
        assert_eq!(player.text(LayerId::Center).replace('\u{a0}', " "), text, "it stays");
    }
    // The film from the command line is on its way before the core has looked at the PC.
    let mut player = Rehearsal::window();
    player.open("film.mkv");
    player.send(Event::Lacks(Lack::Card));
    assert!(player.text(LayerId::Center).contains("NVIDIAのグラフィックカード"));
    assert!(!player.shows(LayerId::Bar) && player.film().is_empty());
}

#[test]
fn a_click_leads_to_the_drivers_where_one_can_help() {
    let link = |player: &Rehearsal| player.ui.lack_places().unwrap().link;
    for lack in [Lack::Card, Lack::NewDriver] {
        let mut player = lacking(lack);
        let done = player.click_on(link(&player).unwrap());
        assert_eq!(done, [Effect::OpenPage("https://www.nvidia.com/ja-jp/drivers/")]);
        assert!(player.click(300.0, 850.0).is_empty(), "nothing else is there to be clicked");
    }
    for lack in [Lack::NewCard, Lack::Processor] {
        assert!(link(&lacking(lack)).is_none(), "no driver makes it younger");
    }
}

#[test]
fn nothing_is_offered_that_needs_a_film() {
    let mut player = lacking(Lack::Card);
    let text = player.text(LayerId::Center);
    player.give(&["another.mkv"]);
    for key in ["Ctrl+O", "Space", "Ctrl+V", "P", "Ctrl+E", "F5"] {
        assert!(player.key(key).is_empty(), "{key}");
    }
    assert!(player.command(Command::List(ListCommand::AddFiles)).is_empty());
    assert!(player.film().is_empty() && player.text(LayerId::Center) == text);
    assert!(!player.shows(LayerId::List));

    let names = player.ui.main_menu().into_iter().map(|entry| match entry {
        Entry::Item(item) if item.possible => item.text,
        other => panic!("{other:?}"),
    });
    assert_eq!(names.collect::<Vec<_>>(), ["設定…", "終了"]);
    player.key("Ctrl+,");
    assert!(player.ui.shows_settings());
    assert_eq!(player.key("Ctrl+Q"), [Effect::Quit]);
}
