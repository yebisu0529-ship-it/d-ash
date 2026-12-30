// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Opening and closing films, the list, failures, favourites, and what waits for data.

use super::super::actions::ListCommand;
use super::super::events::{Given, How, Recent, Start};
use super::super::menu::Entry;
use super::super::playlist::{Film, Repeat};
use super::*;
use crate::place::Place;

fn place(name: &str) -> Place {
    Place::read(name).unwrap()
}

fn recent(name: &str, from: &str) -> Recent {
    Recent { place: place(name), name: name.into(), from: from.into(), width: 300.0 }
}

fn favorite(name: &str, seconds: i64) -> Favorite {
    Favorite { place: place(name), position_ns: seconds * SECOND, sound: None, subtitles: None }
}

/// The names of the films that were opened, in order.
fn opened(effects: &[Effect]) -> Vec<String> {
    let name =
        |effect: &Effect| if let Effect::Open(film, _) = effect { Some(film.place.name()) } else { None };
    effects.iter().filter_map(name).collect()
}

impl Rehearsal {
    fn remembers(&mut self, recents: Vec<Recent>, favorites: Vec<Favorite>) {
        let favorites = favorites.into_iter().map(|one| (one.place.name(), one)).collect();
        self.send(Event::Memories { recents, favorites, computers: Vec::new() });
    }

    /// Go to the end of the film and a little beyond it.
    fn play_out(&mut self) -> Vec<Effect> {
        self.command(Command::SeekNearEnd);
        self.wait(5500)
    }

    fn rows(&self) -> Vec<String> {
        self.text(LayerId::ListRows).split('|').map(str::to_string).collect()
    }
}

#[test]
fn the_file_name_shows_for_two_seconds() {
    let mut player = Rehearsal::window();
    player.open("夏祭り.mkv");
    player.wait(1900);
    assert_eq!(player.says(), "夏祭り.mkv");
    player.wait(200);
    assert!(!player.shows(LayerId::Toast));
}

#[test]
fn films_that_were_open_lately_open_with_a_click() {
    let mut player = Rehearsal::window();
    player.remembers(vec![recent("一.mkv", "12:03 から"), recent("二.mp4", "")], Vec::new());
    assert_eq!(player.text(LayerId::Center), "動画をここにドロップ|Ctrl+O で開く|一.mkv|12:03 から|二.mp4");
    let row = player.ui.empty().unwrap().rows[1];
    assert_eq!(opened(&player.click_on(row)), ["二.mp4"]);
}

#[test]
fn the_list_of_the_last_session_is_the_first_row() {
    let mut player = Rehearsal::window();
    player.remembers(vec![recent("一.mkv", "")], Vec::new());
    player.send(Event::LastList(1));
    assert!(!player.text(LayerId::Center).contains("前のリスト"), "one film is no list");
    player.send(Event::LastList(12));
    assert_eq!(player.text(LayerId::Center), "動画をここにドロップ|Ctrl+O で開く|前のリスト|12本|一.mkv");
    let rows = player.ui.empty().unwrap().rows;
    assert!(player.click_on(rows[0]).contains(&Effect::OpenLastList));
    assert!(!player.shows(LayerId::Center), "it is on its way");
}

#[test]
fn whoever_wants_no_list_kept_is_offered_none() {
    let mut player = Rehearsal::window();
    player.send(Event::LastList(12));
    player.command(Command::Set(Setting::KeepList, 0));
    assert!(!player.text(LayerId::Center).contains("前のリスト"));
}

#[test]
fn what_cannot_be_opened_leaves_the_film_alone_and_says_so() {
    let mut player = Rehearsal::playing();
    player.send(Event::Given(Box::new(Given { unreadable: true, ..Given::default() })));
    assert_eq!(player.says(), "この字幕ファイルは読めませんでした");
    player.send(Event::Given(Box::default()));
    assert_eq!(player.says(), "動画が見つかりません");
    assert!(player.ui.is_open());
}

#[test]
fn an_open_list_never_lies_on_the_empty_window() {
    let mut player = Rehearsal::window();
    player.remembers(vec![recent("一.mkv", "12:03 から")], Vec::new());
    player.key("P");
    for width in (426..2600).step_by(31) {
        player.send(Event::Resize { size: Size { w: width as f32, h: 720.0 }, scale: 1.0 });
        let list = player.ui.panel_edge().unwrap();
        let Some(empty) = player.ui.empty() else { continue };
        assert!(empty.title.x + 130.0 < list && empty.rows[0].x1 < list, "{width} wide");
    }
    assert!(player.shows(LayerId::Center), "there is room beside it");
}

#[test]
fn a_film_given_at_the_start_does_not_flash_the_empty_window() {
    let mut player = Rehearsal::window();
    assert!(player.shows(LayerId::Center));
    player.send(Event::Expecting);
    assert!(!player.shows(LayerId::Center));
    player.remembers(Vec::new(), Vec::new());
    assert!(player.shows(LayerId::Center), "there was no film after all");
}

#[test]
fn films_that_are_dropped_together_play_one_after_the_other() {
    let mut player = Rehearsal::window();
    assert_eq!(opened(&player.give(&["a.mkv", "b.mkv", "c.mkv"])), ["a.mkv"]);
    player.wait(1000);
    assert_eq!(opened(&player.play_out()), ["b.mkv"]);
    player.command(Command::NeighbourFilm(1));
    assert_eq!(player.film(), "c.mkv");
    player.wait(1000);
    assert!(opened(&player.play_out()).is_empty(), "the last picture stays");
    player.command(Command::NeighbourFilm(1));
    assert_eq!((player.film(), player.says()), ("c.mkv".into(), "これが最後の動画です".into()));
}

#[test]
fn a_single_film_has_its_folder_as_neighbours() {
    let mut player = Rehearsal::playing_film("bare.mkv");
    assert!(player.ui.bar().next.is_none(), "nobody knows of others");
    player.send(Event::HasNeighbours(false, true));
    assert!(player.ui.bar().next.is_some());
    let done = player.key("PageDown");
    assert!(done.contains(&Effect::FindNeighbour(1)));
    player.send(Event::Neighbour { found: Some(Film::new(place("next.mkv"))), forward: true });
    assert_eq!(player.film(), "next.mkv");
    player.send(Event::Neighbour { found: None, forward: false });
    assert_eq!(player.says(), "これが最初の動画です");
}

#[test]
fn a_list_that_repeats_begins_again_and_one_film_does_too() {
    let mut player = Rehearsal::window();
    player.give(&["a.mkv", "b.mkv"]);
    player.command(Command::Repeat(Repeat::List));
    player.wait(1000);
    assert_eq!(opened(&player.play_out()), ["b.mkv"]);
    player.wait(500);
    assert_eq!(opened(&player.play_out()), ["a.mkv"]);

    let mut alone = Rehearsal::playing();
    alone.command(Command::Repeat(Repeat::List));
    alone.play_out();
    assert!(!alone.is_paused() && alone.seconds() < 1.5, "{}", alone.seconds());
}

#[test]
fn one_film_repeats_without_a_gap() {
    let mut player = Rehearsal::window();
    player.give(&["a.mkv", "b.mkv"]);
    player.wait(1000);
    player.key("L");
    assert_eq!(player.says(), "くり返し  この動画");
    assert!(opened(&player.play_out()).is_empty());
    assert_eq!(player.film(), "a.mkv");
    assert!(player.seconds() < 1.5);
}

#[test]
fn a_failure_is_shown_in_the_middle_until_the_next_film() {
    let mut player = Rehearsal::playing();
    player.send(Event::Problem("開けませんでした。".into(), "detail".into()));
    player.move_to(300.0, 300.0);
    assert_eq!(player.text(LayerId::Center), "開けませんでした。|detail");
    assert!(!player.shows(LayerId::Bar));
    player.open("next.mkv");
    assert!(!player.shows(LayerId::Center));
}

#[test]
fn a_favorite_brings_the_moment_back() {
    let mut player = Rehearsal::playing();
    player.key("B");
    let done = player.key("Ctrl+D");
    let kept = done.iter().find_map(|effect| match effect {
        Effect::AddFavorite(favorite) => Some(favorite.clone()),
        _ => None,
    });
    let kept = kept.expect("it is remembered");
    assert_eq!(player.says(), "お気に入りに登録しました  0:02");
    player.remembers(Vec::new(), vec![kept, favorite("other.mkv", 60)]);
    player.command(Command::SeekNearEnd);
    let done = player.command(Command::OpenFavorite(0));
    assert!(opened(&done).is_empty() && player.seconds() < 3.0, "the film is open already");
    let done = player.command(Command::OpenFavorite(1));
    let start = Start::Favorite { position_ns: 60 * SECOND, sound: None, subtitles: None };
    assert!(done.contains(&Effect::Open(Film::new(place("other.mkv")), start)));
    player.wait(1000);
    assert!((player.seconds() - 60.9).abs() < 0.2, "{}", player.seconds());
}

#[test]
fn a_film_goes_into_the_bin_only_after_a_clear_yes() {
    let mut player = Rehearsal::window();
    player.give(&["C:/a.mkv", "C:/b.mkv"]);
    player.wait(1000);
    player.command(Command::Recycle);
    assert_eq!(player.says(), "a.mkv をごみ箱に入れますか|入れる|やめる");
    player.key("Delete");
    player.key("Enter");
    assert!(player.says().contains("ごみ箱"), "a held key does not answer");
    player.key("Esc");
    assert!(!player.says().contains("ごみ箱"));
    player.command(Command::Recycle);
    let yes = player.ui.question_places().unwrap().answers[0].2;
    let done = player.click_on(yes);
    let order: Vec<&Effect> = done
        .iter()
        .filter(|effect| matches!(effect, Effect::Close | Effect::Recycle(_) | Effect::Open(..)))
        .collect();
    assert!(
        matches!(order[..], [Effect::Close, Effect::Recycle(gone), Effect::Open(..)] if gone.name() == "a.mkv")
    );
    assert_eq!((player.film(), player.ui.list.len()), ("b.mkv".into(), 1));
    player.command(Command::Recycle);
    let yes = player.ui.question_places().unwrap().answers[0].2;
    player.click_on(yes);
    assert!(player.shows(LayerId::Center), "nothing is left, so the window is empty");
}

#[test]
fn a_film_without_data_says_so_after_a_moment() {
    let mut player = Rehearsal::window();
    player.open("https://example.org/slow.mp4");
    player.wait(3000);
    assert!(player.says().contains("読み込み中"));
    player.wait(3000);
    assert!(!player.shows(LayerId::Toast));
    player.send(Event::Resolving(true));
    player.wait(600);
    assert_eq!(player.says(), "読み込み中");
    assert!(player.key("Esc").contains(&Effect::StopResolving));
}

#[test]
fn closing_a_film_leaves_the_empty_window() {
    let mut player = Rehearsal::playing();
    player.send(Event::SeekTo(60 * SECOND));
    player.key("A");
    let taste = player.ui.taste();
    let now = player.now();
    assert_eq!(player.ui.handle(now, Event::Command(Command::CloseFilm)), [Effect::Close]);
    assert!(player.seconds() >= 60.0, "whoever closes it can still ask where it was");
    assert!(player.ui.taste() == taste && taste.sound.is_some() && player.film() == "demo.mkv");
    player.key("Ctrl+W");
    player.wait(500);
    assert!(player.shows(LayerId::Center) && !player.shows(LayerId::Bar));
    assert_eq!(player.film(), "");
}

#[test]
fn opening_a_film_again_goes_on_where_it_was() {
    let mut player = Rehearsal::playing();
    player.key("Space");
    let done = player.key("F5");
    let again = done.iter().any(|effect| {
        matches!(effect, Effect::Open(_, Start::At { position_ns: Some(at), paused: Some(true) }) if *at > SECOND)
    });
    assert!(again, "{done:?}");
}

// The list on screen.

fn with_list(films: usize) -> Rehearsal {
    let mut player = Rehearsal::window();
    let names: Vec<String> = (1..=films).map(|n| format!("C:/film {n:02}.mkv")).collect();
    player.give(&names.iter().map(String::as_str).collect::<Vec<_>>());
    player.wait(1000);
    player.key("P");
    player
}

impl Rehearsal {
    fn row(&self, index: usize) -> Rect {
        self.ui.row_place(&self.ui.panel_places().unwrap(), index)
    }

    fn click_row(&mut self, index: usize) -> Vec<Effect> {
        self.click_on(self.row(index))
    }

    fn click_row_with(&mut self, index: usize, held: Modifiers) {
        let at = self.row(index).middle();
        self.send(Event::Pressed(at, held));
        self.release(at.x, at.y);
    }

    /// The chosen films by their last digits.
    fn chosen(&self) -> String {
        let chosen = self.ui.list.films().iter().filter(|(id, _)| self.ui.panel.is_chosen(*id));
        chosen.map(|(_, film)| film.name()[5..].to_string()).collect::<Vec<_>>().join(" ")
    }
}

#[test]
fn the_list_stands_at_the_right_and_stays() {
    let mut player = with_list(3);
    assert_eq!(player.text(LayerId::List), "再生リスト|3本");
    assert_eq!(player.rows(), ["2:15", "film 01", "film 02", "film 03"], "one length is known");
    let area = player.ui.panel_places().unwrap().area;
    assert_eq!((area.x0, area.x1), (1220.0, 1600.0));
    player.wait(5000);
    assert!(player.shows(LayerId::ListRows) && !player.shows(LayerId::Bar));
    player.key("P");
    assert!(!player.shows(LayerId::ListRows));
}

#[test]
fn a_double_click_plays_and_a_click_only_chooses() {
    let mut player = with_list(4);
    assert!(opened(&player.click_row(2)).is_empty());
    assert_eq!(player.chosen(), "03");
    assert_eq!(opened(&player.click_row(2)), ["film 03.mkv"]);
    assert!(!player.is_paused(), "the picture was not clicked");
    assert!(fullscreen_calls(&player.done).is_empty());
}

#[test]
fn ctrl_and_shift_choose_more_than_one() {
    let mut player = with_list(6);
    let (ctrl, shift) =
        (Modifiers { ctrl: true, ..Default::default() }, Modifiers { shift: true, ..Default::default() });
    player.click_row(1);
    player.click_row_with(4, shift);
    assert_eq!(player.chosen(), "02 03 04 05");
    player.click_row_with(2, ctrl);
    assert_eq!(player.chosen(), "02 04 05");
    player.key("Delete");
    assert_eq!(player.ui.list.len(), 3);
    assert_eq!(player.chosen(), "06", "the one that has moved up");
    player.key("Ctrl+A");
    assert_eq!(player.chosen(), "01 03 06");
}

#[test]
fn rows_can_be_dragged_to_another_place() {
    let mut player = with_list(5);
    let (from, to) = (player.row(0).middle(), player.row(3));
    player.move_to(from.x, from.y);
    player.press(from.x, from.y);
    player.move_to(from.x, to.y0 - 3.0);
    assert_eq!(player.ui.drop_line(), Some(3));
    player.release(from.x, to.y0 - 3.0);
    let names: Vec<String> = player.ui.list.films().iter().map(|(_, film)| film.name()).collect();
    assert_eq!(names, ["film 02", "film 03", "film 01", "film 04", "film 05"]);
    assert_eq!(player.film(), "film 01.mkv", "it plays on");
    player.command(Command::NeighbourFilm(1));
    assert_eq!(player.film(), "film 04.mkv");
}

#[test]
fn the_keys_belong_to_the_list_after_a_click_into_it() {
    let mut player = with_list(8);
    let before = player.volume();
    player.key("Up");
    assert_ne!(player.volume(), before, "not yet");
    player.click_row(1);
    let volume = player.volume();
    player.key("Down");
    player.key("Down");
    player.send(Event::Key { chord: super::super::keys::Chord::read("Shift+Down").unwrap(), repeat: false });
    assert_eq!((player.chosen().as_str(), player.volume()), ("04 05", volume));
    assert_eq!(opened(&player.key("Enter")), ["film 05.mkv"]);
    player.key("Esc");
    player.key("Down");
    assert_eq!(player.volume(), volume - 5, "and back to the player");
}

#[test]
fn while_the_list_has_the_keys_no_film_jumps() {
    let mut player = with_list(4);
    player.click_row(2);
    for key in ["Left", "Right", "Shift+Right"] {
        assert!(player.key(key).is_empty(), "{key}");
    }
    assert!(!player.key("Ctrl+Right").is_empty(), "that one means something else");
    player.key("Esc");
    assert!(player.key("Right").iter().any(|effect| matches!(effect, Effect::Seek(_))));
}

#[test]
fn a_held_enter_opens_the_film_once() {
    let mut player = with_list(4);
    player.click_row(2);
    assert_eq!(opened(&player.key("Enter")), ["film 03.mkv"]);
    let chord = super::super::keys::Chord::read("Enter").unwrap();
    for _ in 0..5 {
        assert!(player.send(Event::Key { chord, repeat: true }).is_empty());
    }
}

#[test]
fn a_film_that_leaves_the_list_leaves_its_place_there() {
    let mut player = with_list(3);
    player.command(Command::NeighbourFilm(1));
    player.click_row(1);
    player.key("Delete");
    assert_eq!((player.film().as_str(), player.ui.list.len()), ("film 02.mkv", 2), "it plays on");
    assert!(player.ui.can_change_film(1) && player.ui.can_change_film(-1));
    assert_eq!(opened(&player.command(Command::NeighbourFilm(1))), ["film 03.mkv"]);

    let mut player = with_list(2);
    player.command(Command::Repeat(Repeat::List));
    player.click_row(0);
    player.key("Delete");
    player.send(Event::HasNeighbours(true, true));
    assert_eq!(opened(&player.play_out()), ["film 02.mkv"], "the only one that is left");
    assert!(opened(&player.play_out()).is_empty() && !player.is_paused(), "and that one repeats");
    assert_eq!(player.film(), "film 02.mkv");
}

#[test]
fn an_emptied_list_does_not_go_on_with_the_folder() {
    let mut player = with_list(2);
    player.send(Event::HasNeighbours(true, true));
    player.command(Command::List(ListCommand::Clear));
    let done = player.command(Command::NeighbourFilm(1));
    assert!(!done.iter().any(|effect| matches!(effect, Effect::FindNeighbour(_) | Effect::Open(..))));
    assert_eq!(player.says(), "これが最後の動画です");
    assert!(!player.play_out().iter().any(|effect| matches!(effect, Effect::Open(..))));
}

/// Going through all films for every few lengths and every picture would take hours here.
#[test]
fn a_hundred_thousand_films_do_not_hold_the_window_up() {
    let begun = std::time::Instant::now();
    let mut player = Rehearsal::window();
    let films: Vec<Film> = (0..100_000).map(|n| Film::new(place(&format!("C:/f/{n}.mkv")))).collect();
    let lengths: Vec<(Place, i64)> = films.iter().map(|film| (film.place.clone(), SECOND)).collect();
    player.send(Event::Given(Box::new(Given { films, ..Given::default() })));
    player.wait(1000);
    player.key("P");
    player.key("Ctrl+A");
    let now = player.now();
    for (step, known) in lengths.chunks(24).enumerate() {
        player.ui.handle(now, Event::Lengths(known.to_vec()));
        assert!(begun.elapsed().as_secs() < 30, "{step} times 24 lengths in {:?}", begun.elapsed());
        if step % 10 == 0 {
            assert!(player.rows().len() < 100, "only what can be seen");
        }
    }
    assert!(
        player.text(LayerId::List).starts_with("再生リスト|100,000本  27:48:"),
        "{}",
        player.text(LayerId::List)
    );
}

#[test]
fn the_list_scrolls_and_follows_the_film() {
    let mut player = with_list(60);
    let first = |player: &Rehearsal| {
        let rows = player.rows();
        rows.iter().find(|text| text.starts_with("film")).cloned().unwrap()
    };
    assert_eq!(first(&player), "film 01");
    let row = player.row(5).middle();
    player.move_to(row.x, row.y);
    let volume = player.volume();
    player.wheel(-2.0);
    assert_eq!((first(&player).as_str(), player.volume()), ("film 07", volume));
    player.command(Command::NeighbourFilm(-1));
    let id = player.ui.list.films()[49].0;
    player.ui.list.pick(id);
    player.command(Command::NeighbourFilm(1));
    assert_eq!(first(&player), "film 07", "somebody looks at the list");
    player.move_to(PICTURE.0, PICTURE.1);
    player.command(Command::NeighbourFilm(1));
    assert!(player.rows().contains(&"film 52".to_string()));
}

#[test]
fn files_dropped_on_the_list_join_it_there() {
    let mut player = with_list(3);
    let at = player.row(1);
    let how = player.ui.drop_target(Point::new(at.x0 + 50.0, at.y0 + 3.0));
    assert_eq!(how, How::Join(Some(1)));
    assert_eq!(player.ui.drop_target(Point::new(300.0, 300.0)), How::Play);
    let films = vec![Film::new(place("C:/new.mkv"))];
    let done = player.send(Event::Given(Box::new(Given { films, how, ..Given::default() })));
    assert!(opened(&done).is_empty(), "the film goes on");
    let names: Vec<String> = player.ui.list.films().iter().map(|(_, film)| film.name()).collect();
    assert_eq!(names, ["film 01", "new", "film 02", "film 03"]);
    assert_eq!(player.says(), "再生リストに足しました  1本");
}

#[test]
fn what_the_menu_of_the_list_does() {
    let mut player = with_list(3);
    player.ui.list.lose(3);
    player.command(Command::List(ListCommand::Reverse));
    assert_eq!(player.rows()[0], "film 03");
    player.command(Command::List(ListCommand::RemoveMissing));
    assert_eq!(player.ui.list.len(), 2);
    player.click_row(0);
    let done = player.command(Command::List(ListCommand::ShowChosenInFolder));
    assert!(done.contains(&Effect::ShowInFolder(place("C:/film 02.mkv"))));
    player.command(Command::List(ListCommand::Clear));
    assert_eq!(player.text(LayerId::List), "再生リスト|0本|ここにドロップすると足せます");
    assert!(!player.is_paused() && player.film() == "film 01.mkv", "taking films out touches no film");
}

#[test]
fn the_list_has_room_in_a_small_window() {
    let mut player = Rehearsal::sized(426.0, 240.0);
    player.give(&["a.mkv", "b.mkv", "c.mkv"]);
    player.wait(1000);
    player.key("P");
    let places = player.ui.panel_places().unwrap();
    assert_eq!(places.area.w(), 213.0, "at most half of the window");
    assert!(places.rows.h() >= 34.0 && places.rows.y1 <= player.ui.bar().area.y0.max(96.0));
}

/// What the list is told about films that a playlist file names.
fn listed(player: &mut Rehearsal, files: &[&str]) -> Vec<String> {
    let film = |file: &&str| Film { unvisited: file.starts_with(r"\\"), ..Film::new(place(file)) };
    let films = files.iter().map(film).collect();
    opened(&player.send(Event::Given(Box::new(Given { films, ..Given::default() }))))
}

const WHY: &str = "別のコンピューター（evil.example）にある動画なので、再生リストで選ぶと接続して開きます。";

#[test]
fn a_list_leads_to_no_stranger_by_itself() {
    let mut player = Rehearsal::window();
    let files = [r"\\evil.example\films\film 01.mkv", r"\\evil.example\films\film 02.mkv"];
    assert!(listed(&mut player, &files).is_empty());
    assert_eq!((player.says().as_str(), player.chosen().as_str()), (WHY, "01"));
    assert_eq!(player.rows(), ["film 01", "film 02"], "they look like all others");
    let show = |player: &mut Rehearsal| {
        let done = player.send(Event::RightClicked(player.row(0).middle()));
        let menu = done.into_iter().find_map(|effect| match effect {
            Effect::OpenMenu(menu) => Some(menu.entries),
            _ => None,
        });
        let is_it = |entry: &Entry| matches!(entry, Entry::Item(item) if item.text == "場所を開く");
        menu.unwrap().iter().find(|entry| is_it(entry)).unwrap().is_possible()
    };
    assert!(!show(&mut player), "that is the same computer");
    player.key("Esc");
    for key in ["Enter", "Space", "Ctrl+PageDown", "Ctrl+PageUp"] {
        assert!(opened(&player.key(key)).is_empty(), "{key} was meant for the player");
    }
    player.click_row(0);
    assert_eq!(opened(&player.click_row(0)), ["film 01.mkv"]);
    assert!(show(&mut player));
    player.wait(1000);
    assert_eq!(opened(&player.play_out()), ["film 02.mkv"], "the viewer has been there");
}

#[test]
fn a_list_goes_on_without_strangers_and_says_so_at_its_end() {
    let mut player = Rehearsal::window();
    let computers = vec!["nas".into()];
    player.send(Event::Memories { recents: Vec::new(), favorites: Vec::new(), computers });
    let files = [
        r"\\evil.example\films\film 01.mkv",
        "C:/film 02.mkv",
        r"\\evil.example\films\film 03.mkv",
        r"\\nas\films\film 04.mkv",
        r"\\evil.example\films\film 05.mkv",
    ];
    assert_eq!(listed(&mut player, &files), ["film 02.mkv"]);
    player.wait(1000);
    assert_eq!(opened(&player.play_out()), ["film 04.mkv"], "the viewer has chosen that one before");
    player.wait(1000);
    assert!(opened(&player.play_out()).is_empty());
    assert_eq!((player.says().as_str(), player.chosen().as_str()), (WHY, "05"));
    assert_eq!(player.film(), "film 04.mkv", "its last picture stays");
    assert_eq!(opened(&player.command(Command::NeighbourFilm(-1))), ["film 02.mkv"]);
}

#[test]
fn whatever_the_viewer_opens_from_a_computer_chooses_it() {
    for server in ["evil.example", "nas", "192.168.1.5", "pc.local"] {
        let mut player = Rehearsal::playing();
        let file = format!(r"\\{server}\films\film 01.mkv");
        assert!(listed(&mut player, &[&file]).is_empty(), "{server} can be anybody");
        assert!(player.says().contains(&format!("（{server}）")));
        // It can be anything, also subtitles in which nothing can be read.
        let given = Given { unreadable: true, computers: vec![server.into()], ..Given::default() };
        player.send(Event::Given(Box::new(given)));
        assert_eq!(listed(&mut player, &[&file]), ["film 01.mkv"]);
    }
}

#[test]
fn a_film_that_plays_goes_on_while_a_list_of_a_stranger_waits() {
    let mut player = Rehearsal::playing_film("film 00.mkv");
    assert!(listed(&mut player, &[r"\\evil.example\films\film 01.mkv"]).is_empty());
    assert_eq!((player.film().as_str(), player.is_paused()), ("film 00.mkv", false));
    assert!(opened(&player.play_out()).is_empty());
    assert_eq!(player.says(), WHY);
    let files = [r"\\evil.example\films\film 02.mkv", "C:/film 03.mkv"];
    let films = files.iter().map(|file| Film { unvisited: true, ..Film::new(place(file)) }).collect();
    let more = Given { films, how: How::Join(None), ..Given::default() };
    assert!(opened(&player.send(Event::Given(Box::new(more)))).is_empty());
    assert_eq!(player.ui.list.len(), 3);
}

#[test]
fn a_sentence_has_as_many_lines_as_it_needs_and_a_name_has_one() {
    let mut player = Rehearsal::sized(640.0, 360.0);
    listed(&mut player, &[r"\\evil.example\films\film 01.mkv"]);
    let end = player.ui.panel_places().unwrap().area.x0;
    match &player.layer(LayerId::Toast).ops[..] {
        [.., Op::Block(block)] => assert!(block.text == WHY && block.rect.x1 <= end && block.rect.h() > 60.0),
        other => panic!("{other:?}"),
    }
    player.open(&format!("C:/{}.mkv", "とても長い名前の動画".repeat(5)));
    assert!(matches!(player.layer(LayerId::Toast).ops[..], [.., Op::Text(_)]), "it ends in an ellipsis");
}
