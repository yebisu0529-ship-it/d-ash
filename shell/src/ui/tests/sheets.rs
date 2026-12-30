// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The information about a film and the colours.

use super::super::colors::ROWS;
use super::*;
use crate::core::Colors;

#[test]
fn what_is_known_about_a_film_stands_at_the_left() {
    let mut player = Rehearsal::playing_film("C:/films/demo.mkv");
    player.key("Shift+F10");
    let rows = player.text(LayerId::InfoRows);
    for part in ["ファイル|名前|demo.mkv|場所|C:/films", "解像度|1920×1080", "コマ数|23.976 fps", "音声 2"]
    {
        assert!(rows.contains(part), "{part}: {rows}");
    }
    assert!(!player.is_paused());
    player.wait(3000);
    assert!(player.shows(LayerId::Info), "it stays");
    let places = player.ui.info_places().unwrap();
    let done = player.click_on(places.copy);
    let copied =
        done.iter().find_map(|effect| if let Effect::CopyText(text) = effect { Some(text) } else { None });
    let comment = "海辺の町で過ごす最後の一週間。".repeat(12);
    assert!(copied.unwrap().contains(&comment), "uncut");
    let done = player.click_on(places.show);
    assert!(done.iter().any(|effect| matches!(effect, Effect::ShowInFolder(_))));
    player.click(1300.0, 300.0);
    assert!(!player.shows(LayerId::Info) && !player.is_paused(), "a click beside it only closes it");
}

#[test]
fn a_long_sheet_scrolls_with_the_wheel() {
    let mut player = Rehearsal::playing();
    player.key("Shift+F10");
    let volume = player.volume();
    player.move_to(100.0, 300.0);
    assert!(player.text(LayerId::InfoRows).starts_with("ファイル"));
    player.wheel(-20.0);
    let end = player.text(LayerId::InfoRows);
    assert!(end.contains("コメント") && !end.starts_with("ファイル"), "{end}");
    player.wheel(-20.0);
    assert_eq!(player.text(LayerId::InfoRows), end, "not beyond the end");
    player.wheel(20.0);
    assert!(player.text(LayerId::InfoRows).starts_with("ファイル"));
    assert_eq!(player.volume(), volume);
}

#[test]
fn colours_change_at_once_while_a_line_is_dragged() {
    let mut player = Rehearsal::playing();
    player.command(Command::ToggleColors);
    let places = player.ui.colors_places().unwrap();
    let line = places.rows[0].1;
    let y = line.middle().y;
    player.drag((line.middle().x, y), (line.x0 + line.w() * 0.75, y));
    assert_eq!(player.core.colors(), Colors { brightness: 500, ..Colors::default() });
    assert!(player.text(LayerId::Sheet).starts_with("明るさ|+50|コントラスト|0"));
    assert!(player.shows(LayerId::Bar) && !player.is_paused());
    let hue = places.rows[3].1;
    player.click(hue.x0, hue.middle().y);
    assert_eq!(ROWS[3].write(player.core.colors()), "−180");
    player.wait(600);
    player.click(line.x1, y);
    player.click(line.x1, y);
    assert_eq!(player.core.colors().brightness, 0, "a double click takes the line back");
    player.click_on(places.reset);
    assert_eq!(player.core.colors(), Colors::default());
}

#[test]
fn colours_near_the_middle_are_none() {
    let mut player = Rehearsal::playing();
    player.command(Command::ToggleColors);
    let line = player.ui.colors_places().unwrap().rows[1].1;
    player.click(line.middle().x + 1.5, line.middle().y);
    assert_eq!(player.core.colors(), Colors::default());
}

#[test]
fn colours_stay_for_the_next_film() {
    let mut player = Rehearsal::playing();
    player.command(Command::ToggleColors);
    let line = player.ui.colors_places().unwrap().rows[4].1;
    player.click(line.x1 - 1.0, line.middle().y);
    let colors = player.ui.choices().colors;
    assert!(colors.gamma > 900);
    player.open("next.mkv");
    assert_eq!(player.ui.choices().colors, colors);
    assert!(player.ui.greet_core().contains(&Effect::SetColors(colors)), "also for a core that starts later");
}

#[test]
fn what_opens_at_the_right_covers_the_list_for_a_while() {
    let mut player = Rehearsal::playing();
    player.key("P");
    player.command(Command::ToggleColors);
    assert!(player.shows(LayerId::Sheet) && !player.shows(LayerId::ListRows));
    player.key("Esc");
    assert!(player.shows(LayerId::ListRows));
    player.key("Shift+F10");
    assert!(player.shows(LayerId::ListRows) && player.shows(LayerId::Info), "the other side is free");
}

#[test]
fn everything_on_the_sheets_can_be_reached_in_every_window() {
    for (w, h) in [(426.0, 240.0), (640.0, 360.0), (1120.0, 630.0), (2560.0, 1440.0)] {
        let mut player = Rehearsal::sized(w, h);
        player.open("C:/demo.mkv");
        player.wait(1000);
        let window = Rect::new(0.0, 0.0, w, h);
        let inside = |place: Rect| {
            window.contains(Point::new(place.x0, place.y0))
                && window.contains(Point::new(place.x1, place.y1 - 0.1))
        };
        player.command(Command::ToggleColors);
        let places = player.ui.colors_places().unwrap();
        assert!(places.rows.iter().all(|(_, line, _)| inside(*line)) && inside(places.reset), "{w}x{h}");
        player.command(Command::ToggleInfo);
        let places = player.ui.info_places().unwrap();
        assert!(places.rows.h() >= 20.0 && inside(places.copy) && inside(places.show), "{w}x{h}");
        assert!(places.copy.x1 + 10.0 < places.show.x0);
    }
}
