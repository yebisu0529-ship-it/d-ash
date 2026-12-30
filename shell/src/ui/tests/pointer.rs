// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Clicks, double clicks, drags, the wheel, and when the bar shows.

use super::*;

// Clicks.

#[test]
fn a_click_pauses_when_the_button_comes_up_and_another_one_later_continues() {
    let mut player = Rehearsal::playing();
    player.move_to(PICTURE.0, PICTURE.1);
    let effects = player.press(PICTURE.0, PICTURE.1);
    assert!(!effects.contains(&Effect::SetPaused(true)), "it may become a drag");
    let effects = player.release(PICTURE.0, PICTURE.1);
    assert!(effects.contains(&Effect::SetPaused(true)), "without waiting for a second click");
    player.wait(600);
    assert!(player.is_paused());
    player.click(PICTURE.0, PICTURE.1);
    assert!(!player.is_paused());
    assert!(fullscreen_calls(&player.done).is_empty());
}

#[test]
fn a_double_click_takes_the_pause_back_and_switches_full_screen() {
    for paused_before in [false, true] {
        let mut player = Rehearsal::playing();
        if paused_before {
            player.command(Command::TogglePlay);
        }
        player.wait(1000);
        player.click(PICTURE.0, PICTURE.1);
        assert_ne!(player.is_paused(), paused_before);
        player.wait(100);
        player.click(PICTURE.0 + 1.0, PICTURE.1);
        assert_eq!(player.is_paused(), paused_before);
        assert_eq!(fullscreen_calls(&player.done), [true]);
    }
}

#[test]
fn a_third_quick_click_starts_over() {
    let mut player = Rehearsal::playing();
    for _ in 0..3 {
        player.click(PICTURE.0, PICTURE.1);
        player.wait(50);
    }
    assert!(player.is_paused());
    assert_eq!(fullscreen_calls(&player.done), [true]);
}

#[test]
fn two_clicks_far_apart_or_slow_are_two_clicks() {
    for (distance, pause_ms) in [(40.0, 100), (0.0, 700)] {
        let mut player = Rehearsal::playing();
        player.click(PICTURE.0, PICTURE.1);
        player.wait(pause_ms);
        player.click(PICTURE.0 + distance, PICTURE.1);
        assert!(!player.is_paused());
        assert!(fullscreen_calls(&player.done).is_empty());
    }
}

#[test]
fn clicking_controls_twice_never_switches_full_screen() {
    let mut player = Rehearsal::playing();
    let play = player.ui.bar().play.middle();
    player.click(play.x, play.y);
    player.click(play.x, play.y);
    assert!(!player.is_paused());
    assert!(fullscreen_calls(&player.done).is_empty());
}

#[test]
fn dragging_the_picture_moves_the_window_and_is_no_click() {
    let mut player = Rehearsal::playing();
    let effects = player.drag(PICTURE, (900.0, 450.0));
    assert_eq!(effects.iter().filter(|effect| **effect == Effect::DragWindow).count(), 1);
    assert!(!player.is_paused());
    player.command(Command::ToggleFullscreen);
    let effects = player.drag(PICTURE, (900.0, 450.0));
    assert!(!effects.contains(&Effect::DragWindow) && !player.is_paused(), "full screen stays where it is");
}

#[test]
fn the_side_buttons_go_from_chapter_to_chapter() {
    let mut player = Rehearsal::playing();
    player.send(Event::Command(Command::Neighbour(1)));
    assert!((player.seconds() - 26.0).abs() < 0.1);
    player.send(Event::Command(Command::Neighbour(-1)));
    assert!(player.seconds() < 0.1);
}

#[test]
fn the_wheel_changes_volume_jumps_and_zooms() {
    let mut player = Rehearsal::playing();
    player.move_to(PICTURE.0, PICTURE.1);
    player.wheel(-1.0);
    assert_eq!(player.volume(), 75);
    let before = player.seconds();
    player.send(Event::Wheel(2.0, Modifiers { ctrl: true, ..Modifiers::default() }));
    assert!((player.seconds() - before - 10.0).abs() < 0.1, "away from the hand is forward");
    assert_eq!(player.volume(), 75);
    player.send(Event::Wheel(1.0, Modifiers { shift: true, ..Modifiers::default() }));
    assert_eq!(player.says(), "拡大  110 %");
}

// The bar.

#[test]
fn the_bar_follows_the_pointer() {
    let mut player = Rehearsal::playing();
    assert!(!player.shows(LayerId::Bar));
    player.move_to(300.0, 300.0);
    assert!(player.shows(LayerId::Bar));
    player.wait(1700);
    assert!(player.shows(LayerId::Bar));
    player.wait(200);
    assert!(!player.shows(LayerId::Bar), "1.8 s after the last movement");
    player.move_to(310.0, 300.0);
    player.send(Event::PointerLeft);
    assert!(!player.shows(LayerId::Bar), "at once when the pointer leaves");
}

#[test]
fn a_repeated_position_is_not_a_movement() {
    let mut player = Rehearsal::playing();
    player.move_to(300.0, 300.0);
    player.wait(2000);
    player.move_to(300.0, 300.0);
    assert!(!player.shows(LayerId::Bar));
}

#[test]
fn the_bar_stays_while_paused_and_under_a_resting_pointer() {
    let mut player = Rehearsal::playing();
    player.move_to(800.0, 870.0);
    player.wait(5000);
    assert!(player.shows(LayerId::Bar), "the pointer rests on it");
    player.move_to(300.0, 300.0);
    player.command(Command::TogglePlay);
    player.send(Event::PointerLeft);
    player.wait(5000);
    assert!(player.shows(LayerId::Bar), "paused");
    player.command(Command::TogglePlay);
    player.wait(50);
    assert!(!player.shows(LayerId::Bar));
}

#[test]
fn nothing_bright_stands_still_for_minutes() {
    let mut player = Rehearsal::playing();
    player.command(Command::TogglePlay);
    player.wait(1000);
    assert_eq!(player.layer(LayerId::Bar).opacity, 1.0);
    player.wait(61_000);
    assert!(player.layer(LayerId::Bar).opacity < 0.5);
    player.move_to(300.0, 300.0);
    assert_eq!(player.layer(LayerId::Bar).opacity, 1.0);

    let mut empty = Rehearsal::window();
    empty.wait(61_000);
    assert!(empty.layer(LayerId::Center).opacity < 0.5);
}

#[test]
fn the_cursor_hides_only_in_full_screen_together_with_the_bar() {
    let mut player = Rehearsal::playing();
    player.move_to(300.0, 300.0);
    player.wait(3000);
    assert_eq!(player.ui.pointer_shape(), Pointer::Arrow);
    player.command(Command::ToggleFullscreen);
    assert_eq!(player.ui.pointer_shape(), Pointer::Hidden);
    player.move_to(310.0, 300.0);
    assert_eq!(player.ui.pointer_shape(), Pointer::Arrow);
    player.command(Command::Escape);
    assert_eq!(fullscreen_calls(&player.done), [true, false]);
    player.command(Command::Escape);
    assert_eq!(fullscreen_calls(&player.done), [true, false], "Esc in a window does nothing");
}

#[test]
fn nothing_is_drawn_while_a_video_simply_plays() {
    let mut player = Rehearsal::playing_film("bare.mkv");
    player.wait(3000);
    assert!(scene(&player.ui).iter().all(|layer| layer.opacity == 0.0 && layer.ops.is_empty()));
}

#[test]
fn whoever_wants_the_bar_always_has_it() {
    let mut player = Rehearsal::playing();
    player.command(Command::Set(Setting::BarAlways, 1));
    player.wait(5000);
    assert!(player.shows(LayerId::Bar));
}
