// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Keys in the state the player is in. Which key belongs to which action is tested in `ui/keys.rs`.

use super::super::keys::{Chord, Layout};
use super::*;
use crate::core::Opt;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_C;

impl Rehearsal {
    fn hold(&mut self, name: &str, repeats: usize) {
        for index in 0..=repeats {
            self.send(Event::Key { chord: Chord::read(name).unwrap(), repeat: index > 0 });
        }
    }

    fn types(&mut self, text: &str) {
        for c in text.chars() {
            // Windows tells the key first and then what it means.
            let key = c.to_ascii_uppercase();
            let chord = Chord::read(&key.to_string()).unwrap_or(Chord::plain(VK_OEM_3));
            self.send(Event::Key { chord, repeat: false });
            self.send(Event::Typed(c));
        }
    }
}

#[test]
fn only_what_goes_in_steps_repeats_while_a_key_is_held() {
    let mut player = Rehearsal::playing();
    player.key("Home");
    player.hold("Right", 3);
    assert!((player.seconds() - 20.0).abs() < 0.1);
    player.hold("Space", 3);
    assert!(player.is_paused(), "once, not four times");
    let volume = player.volume();
    player.hold("Down", 1);
    assert_eq!(player.volume(), volume - 10);
}

#[test]
fn holding_c_shows_the_original_until_it_is_let_go() {
    let mut player = Rehearsal::playing();
    player.key("V");
    player.hold("C", 2);
    assert_eq!(player.core.get_option(Opt::Compare), 2);
    assert_eq!(player.says(), "元の映像");
    assert!(!player.shows(LayerId::Split));
    player.send(Event::KeyUp(VK_OEM_3));
    assert_eq!(player.core.get_option(Opt::Compare), 2, "that was another key");
    player.send(Event::KeyUp(VK_C));
    assert_eq!(player.core.get_option(Opt::Compare), 1);
    player.hold("C", 0);
    player.send(Event::FocusLost);
    assert_eq!(player.core.get_option(Opt::Compare), 1, "the key may be let go in another window");
}

#[test]
fn the_layout_of_mpc_works_like_mpc() {
    let mut player = Rehearsal::playing();
    player.command(Command::ToggleSettings);
    player.ui.choices.keys.layout = Layout::Mpc;
    player.command(Command::ToggleSettings);
    player.key("Ctrl+Right");
    assert!(player.is_paused(), "one picture on");
    player.key(".");
    assert_eq!((player.says().as_str(), player.seconds()), ("停止", 0.0));
    player.key("Ctrl+M");
    assert_eq!(player.says(), "消音");
    assert!(player.key("B").contains(&Effect::Minimize));
}

#[test]
fn how_far_the_arrows_go_is_a_setting() {
    let mut player = Rehearsal::playing();
    player.command(Command::Set(Setting::Jump, 10));
    player.key("Home");
    player.key("Right");
    assert!((player.seconds() - 10.0).abs() < 0.1);
    player.key("Shift+Right");
    assert!((player.seconds() - 11.0).abs() < 0.1);
}

#[test]
fn escape_closes_one_thing_after_the_other() {
    let mut player = Rehearsal::playing();
    player.key("F");
    player.key("Shift+F10");
    assert!(player.shows(LayerId::Info));
    player.key("Esc");
    assert!(!player.shows(LayerId::Info));
    assert_eq!(fullscreen_calls(&player.done), [true]);
    player.key("Esc");
    assert_eq!(fullscreen_calls(&player.done), [true, false]);
}

// Going to a time.

#[test]
fn a_typed_time_is_where_the_film_goes() {
    let mut player = Rehearsal::playing();
    player.key("Ctrl+G");
    assert!(player.shows(LayerId::Typing) && player.shows(LayerId::Bar), "the bar shows where that is");
    player.types("1:30");
    assert_eq!(player.text(LayerId::Typing), "時刻|1:30|→ 0:01:30.000   2,158コマ目");
    player.key("Enter");
    assert!((player.seconds() - 90.0).abs() < 0.05);
    assert!(!player.shows(LayerId::Typing) && fullscreen_calls(&player.done).is_empty());
}

#[test]
fn letters_are_commands_again_when_the_line_is_closed() {
    let mut player = Rehearsal::playing();
    player.key("Ctrl+G");
    player.types("5k");
    assert!(!player.is_paused(), "K types nothing and pauses nothing");
    player.key("Backspace");
    player.types("2");
    assert_eq!(player.text(LayerId::Typing), "時刻|2|→ 0:00:02.000   48コマ目");
    player.key("Esc");
    player.types("k");
    assert!(player.is_paused());
}

#[test]
fn a_click_beside_the_line_closes_it() {
    let mut player = Rehearsal::playing();
    player.key("Ctrl+G");
    player.click(PICTURE.0, PICTURE.1);
    assert!(!player.shows(LayerId::Typing) && !player.is_paused());
}
