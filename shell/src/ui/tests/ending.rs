// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What comes after the last film, and the countdown before Windows does something to the whole PC.

use super::super::actions::PowerAction;
use super::super::choices::after;
use super::super::events::{Abilities, Ending, Given, How};
use super::super::keys::Chord;
use super::super::pages::PagesEvent;
use super::super::playlist::{Film, Playlist, Repeat};
use super::*;
use crate::place::Place;

const OFF: Ending = Ending::Power(PowerAction::ShutDown);

impl Rehearsal {
    /// Go to the end of the film and a little beyond it.
    fn plays_out(&mut self) -> Vec<Effect> {
        self.command(Command::SeekNearEnd);
        self.wait(5500)
    }

    /// Films that came from the command line.
    fn call(&mut self, names: &[&str], ending: Ending, how: How, more: bool) -> Vec<Effect> {
        let films = names.iter().map(|name| Film::new(Place::read(name).unwrap())).collect();
        let given = Given { films, how, more, ending: Some(ending), ..Given::default() };
        self.send(Event::Given(Box::new(given)))
    }

    fn fails(&mut self) {
        self.send(Event::Problem("開けません。".into(), String::new()));
    }
}

fn switches_off(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| matches!(effect, Effect::Power(_)))
}

fn key(name: &str) -> Event {
    Event::Key { chord: Chord::read(name).unwrap(), repeat: false }
}

/// A film has ended, and Windows is going to switch the PC off.
fn counting() -> Rehearsal {
    let mut player = Rehearsal::playing();
    player.send(Event::Abilities(Abilities { power: vec![PowerAction::ShutDown], ..Abilities::default() }));
    player.command(Command::ToggleSettings);
    player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    assert!(!switches_off(&player.plays_out()));
    assert!(player.says().ends_with("秒後にシャットダウンします|やめる"), "{}", player.says());
    player
}

#[test]
fn the_seconds_count_down_and_then_it_happens_once() {
    let mut player = Rehearsal::playing();
    player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    player.command(Command::SeekNearEnd);
    player.wait(5020);
    assert_eq!(player.says(), "30秒後にシャットダウンします|やめる");
    player.wait(10_000);
    assert_eq!(player.says(), "20秒後にシャットダウンします|やめる");
    let done = player.wait(20_500);
    assert_eq!(done.iter().filter(|effect| **effect == Effect::Power(PowerAction::ShutDown)).count(), 1);
    player.plays_out();
    assert!(!player.ui.counts_down(), "it was meant once");
}

#[test]
fn whoever_does_anything_is_there_and_nothing_happens_to_the_pc() {
    let at = Point::new(PICTURE.0, PICTURE.1);
    let none = Modifiers::default();
    let modifier = |key| Event::Key { chord: Chord { key, held: none }, repeat: false };
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT};
    let signs = [
        ("a key", key("Space")),
        ("a key without a meaning", key("Ctrl+Shift+F9")),
        ("Esc", key("Esc")),
        ("Shift", modifier(VK_SHIFT)),
        ("Ctrl", modifier(VK_CONTROL)),
        ("Alt", modifier(VK_MENU)),
        ("a key that is held", Event::Key { chord: Chord::read("Right").unwrap(), repeat: true }),
        ("a click", Event::Pressed(at, none)),
        ("a right click", Event::RightClicked(at)),
        ("the wheel", Event::Wheel(0.1, none)),
        ("a button without a meaning", Event::Touched),
        ("a button at the side of the mouse", Event::Button(Command::Neighbour(-1))),
        ("a media key", Event::Button(Command::TogglePlay)),
        ("the media controls of Windows", Event::SeekTo(5 * SECOND)),
        (
            "a key in the settings",
            Event::Pages(PagesEvent::Key { chord: Chord::read("Shift+A").unwrap(), repeat: false }),
        ),
        (
            "Esc in the settings",
            Event::Pages(PagesEvent::Key { chord: Chord::read("Esc").unwrap(), repeat: false }),
        ),
        ("a click in the settings", Event::Pages(PagesEvent::Pressed(Point::new(5.0, 600.0)))),
        ("the wheel in the settings", Event::Pages(PagesEvent::Wheel(1.0))),
        ("closing the settings", Event::Pages(PagesEvent::Closed)),
        ("something in the menu", Event::Command(Command::ToggleInfo)),
        ("the tick at the action", Event::Command(Command::AtTheEnd(None))),
        ("another choice for the end", Event::Command(Command::Set(Setting::After, after::CLOSE))),
        ("a film that opens", Event::Opening(Box::new(opening("b.mkv")))),
    ];
    for (what, sign) in signs {
        let mut player = counting();
        player.wait(20_000);
        player.send(sign);
        assert!(!player.ui.counts_down() && player.ui.this_time().is_none(), "{what}");
        assert!(!switches_off(&player.wait(40_000)), "{what}");
    }
}

fn opening(name: &str) -> super::super::events::Opening {
    let place = Place::read(name).unwrap();
    super::super::events::Opening { place, name: name.into(), taste: Default::default(), paused: false }
}

#[test]
fn another_film_calls_it_off_and_plays() {
    let mut player = counting();
    player.open("b.mkv");
    assert!(!switches_off(&player.wait(40_000)));
    assert!(player.film() == "b.mkv" && !player.is_paused() && player.seconds() > 30.0);
    assert!(!switches_off(&player.plays_out()) && !player.ui.counts_down(), "nor does it come later");
}

#[test]
fn a_moment_of_the_mouse_or_the_film_is_no_sign_of_the_viewer() {
    let mut player = counting();
    player.move_to(400.0, 300.0);
    player.move_to(500.0, 300.0);
    player.send(Event::KeyUp(Chord::read("Right").unwrap().key));
    player.send(Event::FocusLost);
    player.send(Event::Resize { size: Size { w: 1000.0, h: 600.0 }, scale: 1.0 });
    player.send(Event::Ended);
    assert!(switches_off(&player.wait(31_000)));
}

#[test]
fn what_calls_it_off_does_nothing_else() {
    let mut player = counting();
    let films = player.done.iter().filter(|effect| matches!(effect, Effect::Open(..))).count();
    for sign in [
        key("Space"),
        key("PageDown"),
        Event::RightClicked(Point::new(300.0, 300.0)),
        Event::Button(Command::Neighbour(1)),
        Event::SeekTo(0),
    ] {
        player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
        player.send(Event::Ended);
        assert!(player.ui.counts_down());
        let done = player.send(sign);
        assert!(done.is_empty(), "{done:?}");
        assert_eq!(player.says(), "やめました");
    }
    player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    player.send(Event::Ended);
    player.click(PICTURE.0, PICTURE.1);
    player.click(PICTURE.0, PICTURE.1);
    let opened = player.done.iter().filter(|effect| matches!(effect, Effect::Open(..))).count();
    assert_eq!(opened, films);
    assert!(fullscreen_calls(&player.done).is_empty(), "the second click was the first one on the picture");
}

#[test]
fn a_button_that_went_down_before_the_countdown_starts_the_film_and_ends_it() {
    let mut player = Rehearsal::playing();
    player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    player.command(Command::SeekNearEnd);
    player.press(PICTURE.0, PICTURE.1);
    player.wait(5500);
    assert!(player.ui.counts_down());
    player.release(PICTURE.0, PICTURE.1);
    assert!(!player.ui.counts_down());
    assert!(!switches_off(&player.wait(40_000)) && !player.is_paused());
}

/// While the PC is busy, a key can wait until the time is over. It was pressed before, and so it counts.
#[test]
fn a_key_that_arrives_late_still_counts() {
    let mut player = counting();
    player.advance(60 * SECOND);
    assert!(!switches_off(&player.move_to(400.0, 300.0)), "only the passing of time ends the countdown");
    player.key("Shift+F9");
    assert!(!switches_off(&player.wait(1000)));
}

#[test]
fn what_was_unticked_before_the_end_does_not_happen() {
    let mut player = Rehearsal::playing();
    player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    player.command(Command::AtTheEnd(None));
    player.plays_out();
    assert!(!player.ui.counts_down());
    player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    player.command(Command::Set(Setting::After, after::STAY));
    player.plays_out();
    assert!(!player.ui.counts_down(), "the last thing said about it counts");
}

#[test]
fn what_happens_after_the_last_film_is_the_viewers_choice() {
    let after = |choice: i32| {
        let mut player = Rehearsal::playing();
        player.send(Event::HasNeighbours(true, true));
        player.command(Command::Set(Setting::After, choice));
        player.plays_out()
    };
    let stays = after(after::STAY);
    assert!(!stays.contains(&Effect::FindNeighbour(1)) && !stays.contains(&Effect::Quit));
    assert!(after(after::NEXT).contains(&Effect::FindNeighbour(1)));
    assert!(after(after::CLOSE).contains(&Effect::Quit));
}

// From the command line.

#[test]
fn an_action_from_the_command_line_waits_until_its_film_plays() {
    let mut player = Rehearsal::playing_film("a.mkv");
    player.call(&["b.mkv"], OFF, How::Play, false);
    assert_eq!(player.ui.this_time(), None, "b is not open yet");
    player.wait(1000);
    assert_eq!((player.film().as_str(), player.ui.this_time()), ("b.mkv", Some(OFF)));
    player.plays_out();
    assert!(switches_off(&player.wait(31_000)));
}

#[test]
fn a_film_that_does_not_open_brings_no_action() {
    let mut player = Rehearsal::playing_film("a.mkv");
    player.call(&["broken.mkv"], OFF, How::Play, false);
    player.fails();
    assert!(!switches_off(&player.wait(60_000)) && !player.ui.counts_down());
    assert_eq!(player.ui.this_time(), None);
    player.open("c.mkv");
    player.wait(1000);
    player.plays_out();
    assert!(!player.ui.counts_down(), "it was for the other one");
}

#[test]
fn the_film_that_played_before_does_not_set_it_off() {
    let mut player = Rehearsal::playing_film("a.mkv");
    player.call(&["broken.mkv"], OFF, How::Join(None), false);
    assert_eq!(player.ui.this_time(), None);
    player.plays_out();
    assert_eq!(player.film(), "broken.mkv");
    player.fails();
    assert!(!switches_off(&player.wait(60_000)) && !player.ui.counts_down());

    let mut player = Rehearsal::playing_film("a.mkv");
    player.call(&["b.mkv"], OFF, How::Join(None), false);
    player.plays_out();
    assert_eq!((player.film().as_str(), player.ui.this_time()), ("b.mkv", Some(OFF)));
    player.plays_out();
    assert!(player.ui.counts_down());
}

#[test]
fn whoever_has_called_it_off_does_not_hear_of_it_again() {
    let mut player = Rehearsal::playing_film("a.mkv");
    player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    player.call(&["broken.mkv"], OFF, How::Join(None), false);
    player.plays_out();
    player.fails();
    player.wait(3100);
    assert!(player.ui.counts_down());
    player.key("Space");
    // The film was on a disk that had been asleep, and now it opens after all.
    player.send(Event::Facts(Box::default()));
    assert_eq!(player.ui.this_time(), None);
}

#[test]
fn an_action_goes_with_the_films_it_came_with_and_the_viewers_own_stays() {
    let mut player = Rehearsal::window();
    player.call(&["a.mkv", "b.mkv"], OFF, How::Play, false);
    player.wait(1000);
    assert_eq!(player.ui.this_time(), Some(OFF));
    player.open("c.mkv");
    player.wait(1000);
    assert_eq!(player.ui.this_time(), None);
    player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    player.open("d.mkv");
    player.wait(1000);
    assert_eq!(player.ui.this_time(), Some(OFF), "the viewer has said it without any film");
    player.call(&["e.mkv"], Ending::After(after::CLOSE), How::Play, false);
    player.wait(1000);
    assert_eq!(player.ui.this_time(), Some(Ending::After(after::CLOSE)), "the last word");
    let chosen =
        |player: &Rehearsal| format!("{:?}", player.ui.main_menu()).contains("今回だけ: プレーヤーを閉じる");
    assert!(chosen(&player), "the menu says so");
    assert!(player.plays_out().contains(&Effect::Quit));
    assert!(!chosen(&player) && !player.plays_out().contains(&Effect::Quit), "only once");
}

/// Explorer starts one program for each file, so a list can come in pieces.
#[test]
fn an_action_belongs_to_all_films_that_were_opened_together() {
    for wait in [0, 1000] {
        let mut player = Rehearsal::window();
        player.call(&["a.mkv"], OFF, How::Play, false);
        player.wait(wait);
        let opened = player.call(&["a.mkv", "b.mkv"], OFF, How::Play, true);
        assert!(!opened.iter().any(|effect| matches!(effect, Effect::Open(..))), "a plays on");
        player.wait(1000);
        assert_eq!(player.ui.this_time(), Some(OFF), "after {wait} ms");
        player.plays_out();
        assert_eq!((player.film().as_str(), player.ui.counts_down()), ("b.mkv", false));
        player.plays_out();
        assert!(player.ui.counts_down());
    }
}

#[test]
fn an_order_without_films_is_for_the_film_that_plays() {
    let mut player = Rehearsal::playing();
    player.send(Event::Ending(Ending::After(after::CLOSE)));
    assert!(player.plays_out().contains(&Effect::Quit));
}

// Films that do not open.

#[test]
fn after_a_film_that_does_not_open_the_next_one_follows_unless_none_does() {
    let mut player = Rehearsal::window();
    player.give(&["broken 1.mkv", "a.mkv"]);
    player.fails();
    player.wait(2900);
    assert_eq!(player.film(), "broken 1.mkv", "time to read it");
    player.wait(200);
    assert_eq!(player.film(), "a.mkv");

    player.give(&["broken 1.mkv", "broken 2.mkv"]);
    player.command(Command::Repeat(Repeat::List));
    player.command(Command::Set(Setting::After, after::CLOSE));
    player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    player.fails();
    player.wait(3100);
    assert_eq!(player.film(), "broken 2.mkv");
    player.fails();
    let done = player.wait(60_000);
    assert!(done.is_empty(), "none has played, so the message stays: {done:?}");
    assert!(player.shows(LayerId::Center) && !player.ui.counts_down());
}

#[test]
fn a_broken_last_film_does_not_keep_the_pc_on() {
    let ends = |prepare: &dyn Fn(&mut Rehearsal)| {
        let mut player = Rehearsal::window();
        player.give(&["a.mkv", "broken.mkv"]);
        player.wait(1000);
        prepare(&mut player);
        player.plays_out();
        assert_eq!(player.film(), "broken.mkv");
        player.fails();
        assert!(player.wait(2900).is_empty() && !player.ui.counts_down(), "time to read it");
        let done = player.wait(200);
        (player, done)
    };
    let (_, done) = ends(&|player| {
        player.command(Command::Set(Setting::After, after::CLOSE));
    });
    assert!(done.contains(&Effect::Quit));
    let (mut player, _) = ends(&|player| {
        player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    });
    assert!(player.ui.counts_down());
    assert!(switches_off(&player.wait(31_000)));
}

#[test]
fn a_mixed_list_that_repeats_finds_the_film_that_plays_well() {
    for seed in 1..30 {
        let mut player = Rehearsal::window();
        player.ui.list = Playlist::new(seed);
        let mut films =
            ["good.mkv", "gone 1.mkv", "gone 2.mkv"].map(|name| Film::new(Place::read(name).unwrap()));
        (films[1].missing, films[2].missing) = (true, true);
        player.send(Event::Given(Box::new(Given { films: films.to_vec(), ..Given::default() })));
        player.wait(500);
        player.command(Command::ToggleShuffle);
        player.command(Command::Repeat(Repeat::List));
        player.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
        for _ in 0..3 {
            player.plays_out();
            assert!(!player.ui.counts_down() && !player.is_paused(), "seed {seed}");
            assert_eq!(player.film(), "good.mkv");
        }
    }
}
