// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! How the picture lies in the window: zoom, place, shape, turning, and what the window does with it.

use super::super::actions::WindowSize;
use super::*;
use crate::core::{Fit, View};

impl Rehearsal {
    /// Left, top, width, and height of the picture in the window.
    fn place(&self) -> [i32; 4] {
        let PixelRect { x, y, width, height } = self.core.snapshot().place;
        [x, y, width, height]
    }
}

#[test]
fn a_zoomed_picture_moves_inside_the_window() {
    let mut player = Rehearsal::playing();
    for _ in 0..15 {
        player.key("Num9");
    }
    assert_eq!(player.says(), "拡大  208 %");
    let before = player.place();
    let done = player.drag(PICTURE, (900.0, 350.0));
    assert!(!done.contains(&Effect::DragWindow));
    let after = player.place();
    assert_eq!([after[0] - before[0], after[1] - before[1]], [100, -50]);
    assert!(!player.is_paused());
    player.drag((100.0, 100.0), (1500.0, 800.0));
    assert_eq!(player.place()[..2], [0, 0], "no black edge");
    player.key("Num5");
    assert_eq!((player.place(), player.says()), ([0, 0, 1600, 900], "拡大と位置  元どおり".into()));
}

#[test]
fn the_wheel_zooms_at_the_pointer() {
    let mut player = Rehearsal::playing();
    player.move_to(400.0, 225.0);
    let shift = Modifiers { shift: true, ..Modifiers::default() };
    player.send(Event::Wheel(1.0, shift));
    let [x, y, w, h] = player.place();
    assert_eq!([w, h], [1760, 990]);
    assert!(
        (x + 40).abs() <= 1 && (y + 22).abs() <= 1,
        "a quarter of what was gained lies left and above: {x} {y}"
    );
}

#[test]
fn a_smaller_window_leaves_no_edge_either() {
    let mut player = Rehearsal::playing();
    for _ in 0..6 {
        player.key("Num9");
    }
    player.drag(PICTURE, (0.0, 400.0));
    player.core.resize(1600, 700);
    player.send(Event::Resize { size: Size { w: 1600.0, h: 700.0 }, scale: 1.0 });
    let [x, _, w, _] = player.place();
    assert!(x >= 0 && x + w <= 1600 || x <= 0 && x + w >= 1600, "{x} {w}");
}

#[test]
fn the_view_belongs_to_the_film_and_the_fit_stays() {
    let mut player = Rehearsal::playing();
    player.key("Num9");
    player.key("Alt+Num3");
    player.command(Command::Set(Setting::Fit, super::super::choices::fit::OUTSIDE));
    assert_eq!(player.core.view().turn, 1);
    player.open("next.mkv");
    assert_eq!(player.core.view(), View { fit: Fit::Outside, ..View::default() });
}

#[test]
fn a_quarter_turn_takes_the_window_along() {
    let mut player = Rehearsal::playing();
    assert!(player.key("Alt+Num1").contains(&Effect::ShapeWindow));
    assert_eq!(player.core.snapshot().video, (1080, 1920));
    player.key("F");
    assert!(!player.key("Alt+Num1").contains(&Effect::ShapeWindow), "full screen has its own shape");
    player.key("Alt+Num4");
    assert_eq!(player.says(), "左右を反転  入");
    assert!(player.core.view().mirror.sideways);
}

#[test]
fn another_shape_says_its_name() {
    let mut player = Rehearsal::playing();
    player.command(Command::NextShape);
    player.command(Command::NextShape);
    assert_eq!(player.says(), "縦横比  4:3");
    assert_eq!(player.place(), [200, 0, 1200, 900]);
    player.key("Num6");
    assert_eq!(player.says(), "縦横比  1.36:1");
    assert_eq!(player.place()[3], 900, "wider, not lower");
    player.command(Command::Set(Setting::Fit, super::super::choices::fit::STRETCH));
    player.key("Num6");
    assert_eq!(player.says(), "合わせ方  引き伸ばす", "why nothing happens");
}

#[test]
fn window_sizes_leave_full_screen_first() {
    let mut player = Rehearsal::playing();
    player.key("F");
    let done = player.key("Alt+2");
    assert_eq!(done, [Effect::Fullscreen(false), Effect::SizeWindow(WindowSize::Share(100))]);
    assert_eq!(player.key("Alt+`"), [Effect::SizeWindow(WindowSize::Share(25))]);
}

#[test]
fn the_window_lies_above_others_as_the_viewer_wants() {
    let mut player = Rehearsal::playing();
    assert!(!player.ui.wants_on_top());
    player.key("T");
    assert_eq!((player.says().as_str(), player.ui.wants_on_top()), ("いつも手前  する", true));
    player.key("T");
    player.command(Command::Set(Setting::OnTop, super::super::choices::on_top::PLAYING));
    assert!(player.ui.wants_on_top());
    player.key("Space");
    assert!(!player.ui.wants_on_top());
}

#[test]
fn the_title_bar_can_go_and_come_back() {
    let mut player = Rehearsal::playing();
    assert_eq!(player.key("Ctrl+0"), [Effect::Frame(false)]);
    assert_eq!(player.key("Ctrl+0"), [Effect::Frame(true)]);
}

#[test]
fn a_film_that_is_only_heard_shows_its_title() {
    let mut player = Rehearsal::playing_film("song.flac");
    assert_eq!(player.text(LayerId::Song), "夏の終わりのワルツ|海辺の楽団|港の一日");
    player.key("Num9");
    assert!(!player.says().contains("拡大"), "there is nothing to enlarge");
    let seek = player.ui.bar().seek;
    player.move_to(seek.middle().x, seek.middle().y);
    let done = player.wait(200);
    assert!(!done.iter().any(|effect| matches!(effect, Effect::Preview(_))));
    assert_eq!(player.text(LayerId::Preview), "1:07");
    let words = player.layer(LayerId::Bar).ops.into_iter();
    let struck = words.filter(|op| matches!(op, Op::Text(text) if text.struck)).count();
    assert_eq!(struck, 4);
    assert!(!Rehearsal::playing_film("album.flac").shows(LayerId::Song), "the cover says enough");
    assert!(!Rehearsal::playing().shows(LayerId::Song));
}

#[test]
fn whoever_only_listens_is_told_that_there_are_no_pictures() {
    let mut player = Rehearsal::playing_film("song.flac");
    let words = player.ui.bar().words.unwrap();
    let choices = player.ui.choices().clone();
    let mut refused = |act: &mut dyn FnMut(&mut Rehearsal) -> Vec<Effect>| {
        player.command(Command::ShowName);
        let done = act(&mut player);
        assert!(done.is_empty(), "{done:?}");
        assert_eq!(player.says(), "映像がありません");
        assert!(!player.is_paused() && player.ui.sheet.is_none() && *player.ui.choices() == choices);
    };
    for word in words {
        refused(&mut |player| player.click_on(word));
    }
    for key in [".", ",", "Ctrl+S", "Ctrl+C", "Ctrl+E", "S", "U", "D", "C", "V", "Num9", "Num6", "Alt+Num1"] {
        refused(&mut |player| player.key(key));
    }
    for command in [Command::ContactSheet, Command::SkipKey(1), Command::Shape(Some((4, 3)))] {
        refused(&mut |player| player.command(command));
    }
    let mut player = Rehearsal::playing_film("song.flac");
    assert!(
        !player.command(Command::Set(Setting::Smooth, 1)).is_empty(),
        "a setting is for the next film too"
    );
}
