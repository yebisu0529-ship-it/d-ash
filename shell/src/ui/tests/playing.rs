// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Moving through a film, marks, speed, the switches, and what the player says about them.

use super::super::scene::ACCENT;
use super::*;
use crate::core::Opt;

#[test]
fn dragging_along_the_seek_bar_seeks_live_and_then_plays_on() {
    let mut player = Rehearsal::playing();
    let seek = player.ui.bar().seek;
    let x = |share: f32| seek.x0 + seek.w() * share;
    let y = seek.middle().y;
    player.move_to(x(0.2), y);
    player.press(x(0.2), y);
    assert!((player.seconds() - 27.0).abs() < 0.2, "a press goes there at once");
    assert!(player.is_paused(), "no scraps of sound while dragging");
    assert!(player.ui.playing(), "but the button still says playing");
    let mut seeks = 0;
    for step in 0..100 {
        player.advance(5 * MS);
        let effects = player.move_to(x(0.2 + step as f32 * 0.005), y);
        seeks += effects.iter().filter(|effect| matches!(effect, Effect::Seek(_))).count();
    }
    assert!((8..=14).contains(&seeks), "{seeks} seeks in half a second");
    player.release(x(0.695), y);
    assert!((player.core.snapshot().position_ns as f64 / 1e9 - 93.8).abs() < 0.3, "ends where it was let go");
    player.wait(1000);
    assert!(!player.is_paused());
    assert!(player.seconds() > 94.0);
}

#[test]
fn keys_seek_from_where_the_last_key_went() {
    let mut player = Rehearsal::playing();
    player.command(Command::SeekStart);
    for _ in 0..4 {
        player.command(Command::Jump(Setting::Jump, 1));
    }
    assert!((player.seconds() - 20.0).abs() < 0.1);
    assert_eq!(player.text(LayerId::Toast), "0:20 / 2:15");
    player.command(Command::Jump(Setting::JumpLarge, -1));
    assert_eq!(player.seconds(), 0.0);
    player.command(Command::SeekNearEnd);
    assert!((player.seconds() - 130.0).abs() < 0.1);
}

#[test]
fn after_the_end_play_starts_from_the_beginning() {
    let mut player = Rehearsal::playing();
    player.command(Command::SeekNearEnd);
    player.wait(7000);
    assert_eq!(player.core.snapshot().state, PlayState::Ended);
    assert!(player.shows(LayerId::Bar));
    player.command(Command::TogglePlay);
    player.wait(1000);
    assert!((0.5..1.5).contains(&player.seconds()), "{}", player.seconds());
}

#[test]
fn hovering_shows_the_time_and_asks_for_one_picture() {
    let mut player = Rehearsal::playing();
    let seek = player.ui.bar().seek;
    let (x, y) = (seek.x0 + seek.w() * 0.5, seek.middle().y);
    let mut effects = player.move_to(x, y + 60.0);
    effects.extend(player.move_to(x, y));
    effects.extend(player.move_to(x + 1.0, y));
    effects.extend(player.wait(500));
    assert_eq!(player.text(LayerId::Preview), "夕立  1:07");
    let asked: Vec<i64> =
        effects.iter().filter_map(|e| if let Effect::Preview(at) = e { Some(*at) } else { None }).collect();
    assert_eq!(asked.len(), 1);
    let has_picture = |player: &Rehearsal| {
        player.layer(LayerId::Preview).ops.iter().any(|op| matches!(op, Op::Picture { .. }))
    };
    assert!(!has_picture(&player), "the time comes first");
    let picture = Arc::new(player.core.thumbnail(asked[0], 32).unwrap());
    player.send(Event::Preview { at_ns: asked[0], picture });
    assert!(has_picture(&player));
    player.move_to(seek.x0 + 10.0, y);
    assert!(!has_picture(&player), "a picture of another place would be wrong");
}

// Switches and settings.

#[test]
fn a_click_on_a_word_moves_to_the_next_setting_and_says_so() {
    let mut player = Rehearsal::playing();
    let [smooth, upscale, neural, compare] = player.ui.bar().words.unwrap().map(|word| word.middle());
    let effects = player.click(smooth.x, smooth.y);
    assert!(effects.contains(&Effect::SetOption(Opt::Smooth, 3)));
    assert_eq!(player.text(LayerId::Toast), "補間  高画質");
    player.click(smooth.x, smooth.y);
    assert_eq!(player.text(LayerId::Toast), "補間  切");
    player.click(upscale.x, upscale.y);
    assert_eq!(player.text(LayerId::Toast), "超解像  強め");
    for (name, strength) in [("弱め", 400), ("標準", 700), ("強め", 1000), ("切", 0)] {
        player.click(neural.x, neural.y);
        assert_eq!(player.text(LayerId::Toast), format!("DLSS 5  {name}"));
        assert_eq!(player.core.get_option(Opt::Neural), strength);
    }
    for name in ["左右で比べる", "元の映像", "切"] {
        player.click(compare.x, compare.y);
        assert_eq!(player.text(LayerId::Toast), format!("比較  {name}"));
    }
    assert_eq!(player.core.get_option(Opt::Compare), 0);
    player.wait(1300);
    assert!(!player.shows(LayerId::Toast), "1.2 s");
}

#[test]
fn the_word_says_what_the_stage_does() {
    let mut player = Rehearsal::playing();
    player.move_to(300.0, 300.0);
    let color = |player: &Rehearsal, index: usize| {
        let is_text = |op: Op| if let Op::Text(text) = op { Some(text) } else { None };
        let texts: Vec<_> = player.layer(LayerId::Bar).ops.into_iter().filter_map(is_text).collect();
        texts[index + 1].spans[0].color
    };
    assert_eq!(color(&player, 0), scene::VALUE);
    assert_eq!(color(&player, 3), scene::OFF);
    let dots = |player: &Rehearsal| {
        player.layer(LayerId::Bar).ops.iter().filter(|op| matches!(op, Op::Disc { .. })).count()
    };
    assert_eq!(dots(&player), 0);
    player.core.set_overloaded(true);
    player.wait(20);
    assert_eq!(dots(&player), 1, "a small dot while the core works with a lower level");
}

#[test]
fn a_stage_that_loads_breathes_slowly_and_then_stays_on() {
    let mut player = Rehearsal::playing();
    player.move_to(800.0, 870.0);
    player.command(Command::Next(Setting::Neural));
    let alpha = |player: &Rehearsal| {
        let is_word = |op: &Op| matches!(op, Op::Text(text) if text.spans[0].text == "DLSS 5");
        let ops = player.layer(LayerId::Bar).ops;
        let Some(Op::Text(text)) = ops.iter().find(|op| is_word(op)) else { panic!("no word") };
        text.spans[0].color.a
    };
    let mut seen = Vec::new();
    for _ in 0..32 {
        player.wait(100);
        seen.push(alpha(&player));
    }
    let (low, high) = (seen.iter().copied().fold(1.0, f32::min), seen.iter().copied().fold(0.0, f32::max));
    assert!(low < 0.45 && high > 0.85, "from {low} to {high}");
    let steepest = seen.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
    assert!(steepest < 0.15, "no blinking: {steepest} in 0.1 s");
    player.wait(2000);
    assert_eq!(alpha(&player), scene::VALUE.a);
}

#[test]
fn the_split_line_can_be_dragged_from_anywhere_on_the_picture() {
    let mut player = Rehearsal::playing();
    player.command(Command::ToggleSplit);
    player.move_to(300.0, 300.0);
    player.press(300.0, 300.0);
    player.move_to(400.0, 300.0);
    assert_eq!(player.core.get_option(Opt::CompareAt), 250);
    assert!(!player.is_paused(), "a drag is not a click");
    player.release(400.0, 300.0);
    let line = player.layer(LayerId::Split);
    assert_eq!(line.frame.middle().x, 400.0);
    let is_accent = |op: &Op| matches!(op, Op::Fill { rect, color } if *color == ACCENT && rect.w() == 2.0);
    assert!(line.ops.iter().any(is_accent));
    player.click(900.0, 300.0);
    assert!(player.is_paused(), "a click still pauses");
    assert_eq!(player.core.get_option(Opt::CompareAt), 250);
}

#[test]
fn volume_moves_in_steps_of_five() {
    let mut player = Rehearsal::playing();
    player.command(Command::Change(Setting::Volume, 1));
    assert_eq!(player.volume(), 85);
    assert_eq!(player.text(LayerId::Toast), "音量  85");
    for _ in 0..10 {
        player.command(Command::Change(Setting::Volume, 1));
    }
    assert_eq!(player.volume(), 100);
    let line = player.ui.bar().volume.unwrap();
    player.click(line.x0 + line.w() * 0.43, line.middle().y);
    assert_eq!(player.volume(), 43);
    player.command(Command::Change(Setting::Volume, -1));
    assert_eq!(player.volume(), 40);
    player.command(Command::ToggleMute);
    assert_eq!(player.text(LayerId::Toast), "消音");
    player.wheel(0.5);
    assert!(player.ui.choices().is(Setting::Muted), "half a notch is not a step yet");
    player.wheel(0.5);
    assert_eq!((player.volume(), player.ui.choices().is(Setting::Muted)), (45, false));
}

#[test]
fn speed_steps_and_returns_to_normal() {
    let mut player = Rehearsal::playing();
    player.command(Command::Faster);
    assert_eq!(player.text(LayerId::Toast), "速さ  1.25倍");
    player.command(Command::Slower);
    player.command(Command::Slower);
    assert_eq!(player.core.get_option(Opt::Speed), 750);
    player.command(Command::Speed(1000));
    assert_eq!(player.core.get_option(Opt::Speed), 1000);
}

// Chapters and marks.

#[test]
fn chapters_are_gaps_in_the_line_and_names_beside_the_time() {
    let mut player = Rehearsal::playing();
    let seek = player.ui.bar().seek;
    player.move_to(seek.x0 + 5.0, seek.middle().y);
    assert_eq!(player.text(LayerId::Preview), "はじまり  0:00");
    let pieces = |player: &Rehearsal| {
        let ops = player.layer(LayerId::Bar).ops.into_iter();
        ops.filter(|op| matches!(op, Op::Fill { rect, color } if *color == scene::TRACK && rect.w() > 80.0))
            .count()
    };
    assert_eq!(pieces(&player), 4);
    let mut plain = Rehearsal::playing_film("bare.mkv");
    plain.move_to(300.0, 300.0);
    assert_eq!(pieces(&plain), 1);
}

#[test]
fn previous_goes_to_the_beginning_of_the_chapter_first() {
    let mut player = Rehearsal::playing();
    player.command(Command::Chapter(1));
    assert_eq!(player.says(), "海へ  0:26");
    player.wait(4000);
    player.key("PageUp");
    assert!((player.seconds() - 26.0).abs() < 0.1);
    player.wait(500);
    player.key("PageUp");
    assert_eq!(player.says(), "はじまり  0:00");
    player.key("PageDown");
    player.key("PageDown");
    player.key("PageDown");
    assert_eq!(player.says(), "帰り道  1:49");
    assert!(
        player.key("PageDown").contains(&Effect::FindNeighbour(1)),
        "after the last one comes the next film"
    );
}

#[test]
fn a_part_between_two_marks_is_repeated() {
    let mut player = Rehearsal::playing();
    player.command(Command::Chapter(1));
    player.key("R");
    assert_eq!(player.says(), "A  0:26");
    assert_eq!(player.core.range(), (Some(26 * SECOND), None), "from the first mark on");
    player.command(Command::Jump(Setting::Jump, 1));
    player.key("R");
    assert_eq!(player.says(), "B  0:31");
    player.wait(3000);
    assert!((player.seconds() - 29.0).abs() < 0.1, "{}", player.seconds());
    let marks = |player: &Rehearsal| {
        let bar = player.layer(LayerId::Bar);
        bar.ops
            .iter()
            .filter(|op| matches!(op, Op::Fill { rect, color } if *color == scene::VALUE && rect.w() == 2.0))
            .count()
    };
    player.move_to(300.0, 300.0);
    assert_eq!(marks(&player), 2);
    player.key("R");
    assert_eq!((player.says().as_str(), player.core.range()), ("A-B  解除", (None, None)));
    assert_eq!(marks(&player), 0);
}

#[test]
fn a_second_mark_before_the_first_one_changes_places_with_it() {
    let mut player = Rehearsal::playing();
    player.command(Command::Chapter(2));
    player.command(Command::MarkA);
    player.command(Command::Chapter(1));
    player.command(Command::MarkB);
    assert_eq!(player.says(), "A  0:26");
    assert_eq!(player.core.range(), (Some(26 * SECOND), Some(64 * SECOND)));
    player.command(Command::MarkB);
    assert_eq!(player.says(), "AとBの間が短すぎます");
    player.open("next.mkv");
    assert_eq!(player.ui.marked_part(), None, "marks belong to their film");
}

#[test]
fn a_jump_to_a_key_picture_says_where_it_ended() {
    let mut player = Rehearsal::playing();
    player.key("Ctrl+Shift+Right");
    player.wait(20);
    assert_eq!(player.says(), "0:04 / 2:15");
}

#[test]
fn a_film_without_an_end_only_runs_on() {
    let mut player = Rehearsal::playing_film("live.ts");
    let done = player.key("Right");
    assert!(!done.iter().any(|effect| matches!(effect, Effect::Seek(_))));
    player.key("Ctrl+G");
    assert!(!player.shows(LayerId::Typing));
    let seek = player.ui.bar().seek;
    player.move_to(seek.middle().x, seek.middle().y);
    assert!(!player.shows(LayerId::Preview));
    assert!(player.text(LayerId::Bar).starts_with("0:0"));
}

#[test]
fn speed_can_go_in_even_steps() {
    let mut player = Rehearsal::playing();
    player.command(Command::Set(Setting::SpeedSteps, 10));
    player.key("]");
    player.key("]");
    assert_eq!(player.says(), "速さ  1.2倍");
    player.key("\\");
    player.key("[");
    assert_eq!(player.says(), "速さ  0.9倍");
    for _ in 0..20 {
        player.key("[");
    }
    assert_eq!(player.core.get_option(Opt::Speed), 250);
    player.key("]");
    assert_eq!(player.core.get_option(Opt::Speed), 300);
}

#[test]
fn whoever_wants_no_words_on_the_picture_gets_none() {
    let mut player = Rehearsal::playing();
    player.command(Command::Set(Setting::Toasts, 0));
    player.wait(2000);
    player.key("Up");
    assert!(!player.shows(LayerId::Toast));
    player.key("N");
    assert_eq!(player.says(), "demo.mkv", "unless they ask for it");
    player.key("Ctrl+I");
    assert!(player.says().ends_with(" / 2:15"));
}

#[test]
fn the_program_wakes_for_the_next_change_only() {
    let mut player = Rehearsal::playing_film("bare.mkv");
    player.wait(3000);
    let now = player.now();
    assert!(player.ui.next_change().unwrap() > now + 10 * SECOND, "nothing on screen, nothing to do");
    player.move_to(300.0, 300.0);
    let next = player.ui.next_change().unwrap();
    // The bar is 1552 pixels long and the video 135 s: a pixel every 87 ms.
    assert!((now + 1..=now + 90 * MS).contains(&next));
}

#[test]
fn stats_refresh_four_times_a_second() {
    let mut player = Rehearsal::playing();
    player.command(Command::ToggleStats);
    let mut drawn = vec![player.layer(LayerId::Stats).ops];
    for _ in 0..100 {
        player.wait(20);
        let ops = player.layer(LayerId::Stats).ops;
        if drawn.last() != Some(&ops) {
            drawn.push(ops);
        }
    }
    assert!((7..=9).contains(&drawn.len()), "{} pictures in two seconds", drawn.len());
    assert!(player.text(LayerId::Stats).contains("119.99"));
}
