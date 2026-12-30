// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
use super::*;
use std::time::{Duration, Instant};

fn film(name: &str) -> Film {
    Film::new(Place::File(format!("C:/films/{name}.mkv").into()))
}

fn list(names: &[&str]) -> Playlist {
    let mut list = Playlist::new(7);
    list.replace(names.iter().map(|name| film(name)).collect(), 0);
    list
}

fn name(list: &Playlist, id: Option<Id>) -> String {
    id.and_then(|id| list.get(id)).map_or("-".into(), Film::name)
}

fn present(list: &Playlist) -> String {
    name(list, list.present())
}

fn names(list: &Playlist) -> String {
    list.films().iter().map(|(_, film)| film.name()).collect::<Vec<_>>().join(" ")
}

fn ids(list: &Playlist, wanted: &[&str]) -> Vec<Id> {
    list.films()
        .iter()
        .filter(|(_, film)| wanted.contains(&film.name().as_str()))
        .map(|(id, _)| *id)
        .collect()
}

/// Step so many times and note what plays.
fn walk(list: &mut Playlist, offset: i32, steps: usize) -> String {
    let step = |_| {
        let id = list.step(offset);
        name(list, id)
    };
    (0..steps).map(step).collect::<Vec<_>>().join(" ")
}

fn sorted(films: &str) -> Vec<&str> {
    let mut films: Vec<&str> = films.split(' ').collect();
    films.sort();
    films
}

#[test]
fn films_play_in_their_order_and_stop_at_the_ends() {
    let mut list = list(&["a", "b", "c"]);
    assert_eq!(walk(&mut list, 1, 3), "b c -");
    assert_eq!(walk(&mut list, -1, 3), "b a -");
    assert!(list.has_neighbour(1) && !list.has_neighbour(-1));
    assert_eq!(present(&list), "a", "looking for a neighbour changes nothing");
}

#[test]
fn a_list_that_repeats_goes_round() {
    let mut list = list(&["a", "b", "c"]);
    list.repeat = Repeat::List;
    assert_eq!(walk(&mut list, 1, 4), "b c a b");
    assert_eq!(walk(&mut list, -1, 3), "a c b");
}

#[test]
fn a_mixed_list_plays_every_film_once_and_goes_back_the_way_it_came() {
    let mut list = list(&["a", "b", "c", "d", "e", "f"]);
    list.step(1);
    list.set_mixed(true);
    let there = walk(&mut list, 1, 6);
    let mut way: Vec<&str> = there.split(' ').collect();
    assert_eq!(way.pop(), Some("-"));
    assert_eq!(sorted(&way.join(" ")), ["a", "c", "d", "e", "f"]);
    way.insert(0, "b");
    let back: Vec<&str> = way.iter().rev().skip(1).copied().chain(["-"]).collect();
    assert_eq!(walk(&mut list, -1, 6), back.join(" "), "to the film that played when it was mixed");
    assert_eq!(walk(&mut list, 1, 6), there, "and the same way again");
    assert_eq!(names(&list), "a b c d e f", "the list itself stays");
}

#[test]
fn after_a_mixed_round_comes_another_one() {
    for seed in 1..40 {
        let mut list = Playlist::new(seed);
        list.repeat = Repeat::List;
        list.set_mixed(true);
        list.replace(["a", "b", "c"].map(film).to_vec(), 0);
        let rounds = format!("a {}", walk(&mut list, 1, 8));
        let films: Vec<&str> = rounds.split(' ').collect();
        for round in films.chunks(3) {
            assert_eq!(sorted(&round.join(" ")), ["a", "b", "c"], "{rounds}");
        }
        assert!(films.windows(2).all(|pair| pair[0] != pair[1]), "never twice in a row: {rounds}");
        // `previous` leads back through all rounds.
        let back: Vec<&str> = films.iter().rev().skip(1).copied().chain(["-"]).collect();
        assert_eq!(walk(&mut list, -1, 9), back.join(" "), "seed {seed}");
    }
}

#[test]
fn every_mixed_round_has_an_order_of_its_own() {
    let mut list = list(&["a", "b", "c", "d", "e", "f", "g", "h"]);
    list.repeat = Repeat::List;
    list.set_mixed(true);
    let mut round = |steps| {
        let next = |_| {
            let id = list.go_on();
            name(&list, id)
        };
        (0..steps).map(next).collect::<Vec<_>>().join(" ")
    };
    round(7);
    let (second, third) = (round(8), round(8));
    assert_eq!(sorted(&second), sorted(&third));
    assert_ne!(second, third);
}

#[test]
fn a_film_that_was_picked_does_not_cost_the_others_their_turn() {
    let mut list = list(&["a", "b", "c", "d"]);
    list.set_mixed(true);
    let first = list.step(1).unwrap();
    let other = ids(&list, &["b", "c", "d"]).into_iter().find(|id| *id != first).unwrap();
    list.pick(other);
    let rest = walk(&mut list, 1, 2);
    assert!(rest.ends_with(" -") && !rest.contains(&name(&list, Some(other))), "{rest}");
    let back = walk(&mut list, -1, 3);
    assert_eq!(back, format!("{} {} a", name(&list, Some(other)), name(&list, Some(first))));
}

#[test]
fn taking_out_the_film_that_plays_goes_on_with_the_one_behind_it() {
    let mut films = list(&["a", "b", "c", "d"]);
    films.step(1);
    films.remove(&ids(&films, &["b"]));
    assert_eq!(films.present(), None);
    assert!(films.has_neighbour(1) && films.has_neighbour(-1));
    assert_eq!(walk(&mut films.clone(), 1, 2), "c d");
    assert_eq!(walk(&mut films.clone(), -1, 1), "a");
    films.remove(&ids(&films, &["c", "d"]));
    assert_eq!(walk(&mut films.clone(), 1, 1), "-");
    films.insert(1, vec![film("e")]);
    assert_eq!(walk(&mut films, 1, 1), "e", "it came while the film without a place still played");
}

#[test]
fn a_film_that_was_taken_out_does_not_come_back() {
    for mixed in [false, true] {
        let mut list = list(&["a", "b", "c"]);
        list.repeat = Repeat::List;
        list.set_mixed(mixed);
        list.remove(&ids(&list, &["a"]));
        assert!(!list.is_alone());
        let films = walk(&mut list, 1, 6);
        assert_eq!(sorted(&films), ["b", "b", "b", "c", "c", "c"], "{films}");
    }
}

#[test]
fn only_the_film_that_plays_is_alone() {
    let mut list = list(&["a", "b"]);
    assert!(!list.is_alone());
    list.remove(&ids(&list, &["b"]));
    assert!(list.is_alone());
    list.insert(1, vec![film("c")]);
    list.remove(&ids(&list, &["a"]));
    assert!(!list.is_alone(), "c is there, but a plays");
    list.step(1);
    assert!(list.is_alone());
    list.remove(&ids(&list, &["c"]));
    assert!(!list.is_alone());
}

#[test]
fn films_move_together_to_the_place_they_are_dropped_on() {
    let moved = |wanted: &[&str], at: usize| {
        let mut list = list(&["a", "b", "c", "d", "e"]);
        list.move_to(&ids(&list, wanted), at);
        names(&list)
    };
    assert_eq!(moved(&["b", "d"], 5), "a c e b d");
    assert_eq!(moved(&["b", "d"], 0), "b d a c e");
    assert_eq!(moved(&["b", "d"], 3), "a c b d e");
    assert_eq!(moved(&["c"], 2), "a b c d e", "on its own place");
    assert_eq!(moved(&["c"], 3), "a b c d e");
}

#[test]
fn what_shall_play_next_does() {
    let mut list = list(&["a", "b", "c", "d"]);
    let [c, d] = ids(&list, &["c", "d"])[..] else { panic!() };
    list.play_next(&[d, c]);
    assert_eq!(names(&list), "a c d b", "in the order of the list, not in that of the clicks");
    assert_eq!(walk(&mut list, 1, 3), "c d b");
    list.pick(ids(&list, &["a"])[0]);
    list.set_mixed(true);
    list.play_next(&ids(&list, &["b"]));
    assert_eq!(walk(&mut list, 1, 1), "b");
}

#[test]
fn films_that_join_a_mixed_list_still_get_their_turn() {
    let mut places = HashSet::new();
    for seed in 1..60 {
        let mut list = Playlist::new(seed);
        list.replace(["a", "b"].map(film).to_vec(), 0);
        list.set_mixed(true);
        list.insert(2, vec![film("c"), film("d")]);
        assert_eq!(names(&list), "a b c d");
        let rest = walk(&mut list, 1, 4);
        assert_eq!(sorted(&rest), ["-", "b", "c", "d"]);
        places.insert(rest.find('b'));
    }
    assert_eq!(places.len(), 3, "before, between and behind the one that waited already");
}

#[test]
fn sorting() {
    let with = |name: &str, folder: &str, changed, length: Option<i64>| Film {
        changed,
        length_ns: length,
        ..Film::new(Place::File(format!("C:/{folder}/{name}.mkv").into()))
    };
    let films =
        vec![with("第10話", "a", 30, Some(5)), with("第2話", "b", 10, None), with("第1話", "c", 20, Some(9))];
    let sorted = |by| {
        let mut list = Playlist::new(1);
        list.replace(films.clone(), 0);
        list.sort(by);
        assert_eq!(present(&list), "第10話", "the same film plays on");
        assert_eq!(
            list.index_of(list.present().unwrap()),
            names(&list).split(' ').position(|n| n == "第10話")
        );
        names(&list)
    };
    assert_eq!(sorted(SortBy::Name), "第1話 第2話 第10話");
    assert_eq!(sorted(SortBy::Folder), "第10話 第2話 第1話");
    assert_eq!(sorted(SortBy::Date), "第2話 第1話 第10話");
    assert_eq!(sorted(SortBy::Length), "第10話 第1話 第2話", "unknown lengths at the end");
}

#[test]
fn what_cannot_be_played_is_passed_over_once() {
    let mut list = list(&["a", "b", "c", "d"]);
    list.lose(ids(&list, &["b"])[0]);
    let next = list.go_on();
    assert_eq!(name(&list, next), "c");
    list.has_failed();
    let next = list.go_on();
    assert_eq!(name(&list, next), "d");
    list.has_failed();
    assert_eq!(list.go_on(), None);
    assert_eq!(present(&list), "d", "it stays with the last one");

    list.repeat = Repeat::List;
    list.pick(ids(&list, &["a"])[0]);
    for _ in 0..4 {
        list.has_failed();
        list.go_on();
    }
    assert_eq!(list.go_on(), None, "all of them failed, so it does not go round for ever");
    list.has_opened();
    assert!(list.go_on().is_some());
}

#[test]
fn a_new_round_finds_the_one_film_that_plays_well() {
    for seed in 1..60 {
        for mixed in [false, true] {
            let mut list = Playlist::new(seed);
            list.repeat = Repeat::List;
            list.replace(["good", "gone 1", "gone 2", "gone 3"].map(film).to_vec(), 0);
            list.set_mixed(mixed);
            list.has_opened();
            for id in ids(&list, &["gone 1", "gone 2", "gone 3"]) {
                list.lose(id);
            }
            for _ in 0..5 {
                let next = list.go_on();
                assert_eq!(name(&list, next), "good", "seed {seed}, mixed: {mixed}");
            }
        }
    }
}

#[test]
fn a_new_round_does_not_begin_with_the_film_that_was_last() {
    for seed in 1..60 {
        let mut list = Playlist::new(seed);
        list.repeat = Repeat::List;
        list.replace(["a", "b", "gone 1", "gone 2"].map(film).to_vec(), 0);
        list.set_mixed(true);
        for id in ids(&list, &["gone 1", "gone 2"]) {
            list.lose(id);
        }
        let mut way = present(&list);
        for _ in 0..9 {
            list.has_opened();
            let next = list.go_on();
            way = format!("{way} {}", name(&list, next));
        }
        assert_eq!(way, "a b a b a b a b a b", "seed {seed}");
    }
}

#[test]
fn a_list_that_begins_in_the_middle_has_no_way_back_from_there() {
    let mut list = Playlist::new(5);
    list.set_mixed(true);
    list.replace(["a", "b", "c"].map(film).to_vec(), 1);
    assert_eq!(present(&list), "b");
    assert!(!list.has_neighbour(-1), "nothing has played before it");
    assert_eq!(sorted(&walk(&mut list, 1, 3)), ["-", "a", "c"]);
}

#[test]
fn whether_anything_of_the_list_has_played() {
    let mut list = list(&["a", "b"]);
    list.has_failed();
    list.go_on();
    assert!(!list.has_played());
    list.has_opened();
    assert!(list.has_played());
    list.replace_around_present(vec![film("b"), film("c")]);
    assert!(list.has_played(), "the film that plays is one of them");
    list.replace(vec![film("d")], 0);
    assert!(!list.has_played());
}

#[test]
fn the_whole_length_is_known_when_every_length_is() {
    let mut list = list(&["a", "b", "a"]);
    let place = |name: &str| film(name).place;
    list.note_lengths(&[(place("B"), 7), (place("z"), 1)]);
    assert_eq!(list.length_ns(), None);
    list.note_lengths(&[(place("a"), 5)]);
    assert_eq!(list.length_ns(), Some(17), "the same file is there twice");
    list.set_length(1, 6);
    assert_eq!(list.length_ns(), Some(18));
    list.remove(&[1]);
    assert_eq!(list.length_ns(), Some(12));
    list.insert(0, vec![film("c")]);
    assert_eq!(list.length_ns(), None);
}

#[test]
fn what_a_file_would_hold_has_another_number_after_every_change() {
    let mut list = list(&["a", "b", "c"]);
    let mut editions = HashSet::from([list.edition()]);
    let mut changed = |list: &Playlist| editions.insert(list.edition());
    list.set_length(1, 5);
    assert!(changed(&list));
    list.set_title(2, "B".into());
    assert!(changed(&list));
    list.reverse();
    assert!(changed(&list));
    list.remove(&[1]);
    assert!(changed(&list));
    let members = list.members();
    list.step(1);
    list.set_mixed(true);
    assert!(!changed(&list), "what plays is not written");
    list.move_to(&[2], 2);
    assert_eq!(list.members(), members, "nobody came or went");
    list.insert(0, vec![film("d")]);
    assert_ne!(list.members(), members);
}

/// Whatever a viewer does with a list of a hundred thousand films, the window has to answer. Going through all films
/// for each of them takes minutes here.
#[test]
fn a_very_large_list_answers_at_once() {
    const FILMS: usize = 100_000;
    let start = Instant::now();
    let in_time = || assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
    let films: Vec<Film> = (0..FILMS).map(|number| film(&format!("{number}"))).collect();
    let places: Vec<(Place, i64)> = films.iter().map(|film| (film.place.clone(), 10)).collect();
    let mut list = Playlist::new(3);
    list.repeat = Repeat::List;
    list.set_mixed(true);
    let all = list.replace(films, 0);
    for known in places.chunks(24) {
        assert_eq!(list.length_ns(), None);
        list.note_lengths(known);
        in_time();
    }
    assert_eq!(list.length_ns(), Some(10 * FILMS as i64));
    for id in all.clone().skip(1) {
        list.lose(id);
    }
    assert_eq!(list.go_on(), Some(all.start), "after all the others");
    for _ in 0..FILMS {
        assert!(list.has_neighbour(1) && list.get(all.start).is_some());
        in_time();
    }
    list.sort(SortBy::Name);
    let half: Vec<Id> = all.clone().filter(|id| id % 2 == 0).collect();
    list.move_to(&half, 7);
    list.play_next(&half);
    list.remove(&half);
    assert_eq!(list.len(), FILMS / 2);
    in_time();
}

/// A film on another computer, as a playlist file names it.
fn elsewhere(name: &str, server: &str) -> Film {
    let place = Place::File(format!(r"\\{server}\films\{name}.mkv").into());
    Film { unvisited: true, ..Film::new(place) }
}

/// Two films of a stranger, x and y, and one from a computer that the viewer has chosen before.
fn with_strangers(seed: i64, mixed: bool) -> Playlist {
    let mut list = Playlist::new(seed);
    list.set_mixed(mixed);
    list.choose_computers(vec!["nas".into()]);
    let [x, y] = ["x", "y"].map(|name| elsewhere(name, "evil.example"));
    list.replace(vec![film("a"), x, film("b"), elsewhere("n", "nas"), y], 0);
    list
}

#[test]
fn films_of_a_stranger_wait_until_the_viewer_goes_there() {
    let mut list = with_strangers(7, false);
    assert_eq!(walk(&mut list, 1, 3), "b n -");
    assert_eq!(name(&list, list.waiting(true)), "y");
    assert_eq!(walk(&mut list, -1, 3), "b a -");
    let mut by_itself = || {
        let id = list.go_on();
        name(&list, id)
    };
    assert_eq!([by_itself(), by_itself(), by_itself()], ["b", "n", "-"]);

    list.pick(ids(&list, &["x"])[0]);
    assert_eq!(list.visit().map(|film| film.unvisited), Some(false));
    assert_eq!(walk(&mut list, 1, 4), "b n y -", "the other film from there comes along");

    let mut list = with_strangers(7, false);
    list.play_next(&ids(&list, &["y"]));
    assert_eq!(walk(&mut list, 1, 3), "y x b", "the viewer has said so");
}

#[test]
fn a_list_that_repeats_leaves_strangers_out() {
    let mut list = with_strangers(7, false);
    list.repeat = Repeat::List;
    assert_eq!(walk(&mut list, 1, 4), "b n a b");
    assert_eq!(walk(&mut list, -1, 4), "a n b a");
    list.remove(&ids(&list, &["b", "n"]));
    assert_eq!(walk(&mut list, 1, 1), "-", "nobody wants to see the same film again");
    assert_eq!((list.go_on(), present(&list)), (list.present(), "a".into()), "but by itself it repeats");
}

#[test]
fn in_a_mixed_list_strangers_keep_their_turn() {
    for seed in 1..40 {
        let mut list = with_strangers(seed, true);
        let step = |list: &mut Playlist| if seed % 2 == 0 { list.go_on() } else { list.step(1) };
        let mut played = vec![present(&list)];
        while let Some(id) = step(&mut list) {
            played.push(name(&list, Some(id)));
            assert!(played.len() < 9, "{played:?}");
        }
        assert_eq!(sorted(&played.join(" ")), ["a", "b", "n"]);
        list.pick(ids(&list, &["x"])[0]);
        list.visit();
        let last = step(&mut list);
        assert_eq!(name(&list, last), "y");
        assert_eq!(step(&mut list), None);
        assert_eq!(sorted(&walk(&mut list, -1, 4)), ["a", "b", "n", "x"], "and back through all of them");
    }
}
