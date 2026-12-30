// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Lists that name films on other computers. Windows would sign in there as soon as anybody asks about one of them, so the
//! whole program must not ask before the viewer goes there. [`asked`] knows who has.

use super::*;
use crate::disk::tests::asked;
use crate::lengths::tests::silence;
use crate::ui::actions::ListCommand;
use crate::ui::keys::Modifiers;
use crate::ui::scene::Point;

/// The program with a list that names four films on the computer `server`, each in another way, the odd name of a film
/// beside the list, and a sound of a second.
fn with_strangers(folder: &Folder, server: &str) -> App {
    std::fs::write(folder.0.join("here.wav"), silence()).unwrap();
    let list = format!(
        "#EXTM3U\n\\\\{server}\\d\\films\\1.mkv\n//{server}/d/films/2.mkv\nfile://{server}/d/films/3.mkv\n\
         \\\\?\\UNC\\{server}\\d\\films\\4.mkv\n%5C%5C{server}%5Cd%5Cfilms%5C5.mkv\nhere.wav\n"
    );
    let list = Place::File(folder.write("list.m3u8", &list));
    let settings = Some(folder.0.join("settings.txt"));
    let mut app = started(Orders { places: vec![list], settings, ..Orders::default() });
    // The lengths are asked for in the order of the list, so by then nobody is interested in the others.
    until(&mut app, |app| listed(app).last().is_some_and(|film| film.length_ns == Some(SECOND)));
    app
}

/// A double click on a film of the list.
fn play(app: &mut App, name: &str) {
    if app.ui.row_of_list(0) == Point::default() {
        press(app, "P");
    }
    let row = listed(app).iter().position(|film| film.name() == name).unwrap();
    for _ in 0..2 {
        let at = app.ui.row_of_list(row);
        app.tell(Event::Pressed(at, Modifiers::default()));
        app.tell(Event::Released(at));
    }
    until(app, |app| app.ui.film().is_some_and(|film| film.title() == name) && app.film_ready);
}

#[test]
fn nobody_asks_another_computer_before_the_viewer_goes_there() {
    on_hidden_desktop(|| {
        let folder = Folder::new("strangers");
        let mut app = with_strangers(&folder, "evil.example");
        let films = listed(&app);
        assert_eq!(films.len(), 6);
        assert!(films[..4].iter().all(|film| !film.missing && film.length_ns.is_none()), "{films:?}");
        until(&mut app, |app| app.film_ready);
        // Whatever the viewer does with the player: keys, the end of the film, more files, the menu of the list.
        press(&mut app, "Ctrl+PageUp");
        press(&mut app, "Ctrl+PageUp");
        assert!(app.ui.toast_text().contains("（evil.example）"), "{}", app.ui.toast_text());
        app.tell(Event::Ended);
        app.input(Input::Dropped(vec![folder.write("more.mkv", "")], (0, 0)));
        until(&mut app, |app| film(app) == "more.mkv" && app.film_ready);
        app.input(Input::Dropped(vec![folder.0.join("list.m3u8")], (0, 0)));
        until(&mut app, |app| listed(app).len() == 6 && app.film_ready);
        for command in [ListCommand::Reverse, ListCommand::RemoveMissing, ListCommand::Mix] {
            app.tell(Event::Command(Command::List(command)));
        }
        app.save_settings();
        work(&mut app, 60);
        assert_eq!(asked("evil.example"), [""; 0].map(PathBuf::from));

        // Now the viewer goes there.
        play(&mut app, "2");
        until(&mut app, |_| !asked("evil.example").is_empty());
        work(&mut app, 60);
        let wanted = asked("evil.example");
        let of_this_one = |file: &PathBuf| file.ends_with("films") || file.ends_with("2.mkv");
        assert!(
            wanted.iter().all(of_this_one),
            "what lies beside it, and nothing about the others: {wanted:?}"
        );
    });
}

/// Whether this list begins to play when it is dropped.
fn begins(app: &mut App, folder: &Folder, server: &str) -> bool {
    let list =
        folder.write(&format!("{server}.m3u8"), &format!("\\\\{server}\\d\\a.mkv\n\\\\{server}\\d\\b.mkv\n"));
    app.input(Input::Dropped(vec![list], (0, 0)));
    until(app, |app| !app.requests.waiting());
    assert!(listed(app).iter().all(|film| film.server().as_deref() == Some(server)));
    let first = Place::File(format!(r"\\{server}\d\a.mkv").into());
    app.ui.film() == Some(&first)
}

#[test]
fn a_computer_that_was_chosen_once_is_chosen_the_next_time_too() {
    on_hidden_desktop(|| {
        let folder = Folder::new("chosen once");
        let settings = folder.0.join("settings.txt");
        let orders = || Orders { settings: Some(settings.clone()), ..Orders::default() };
        let mut app = started(orders());
        until(&mut app, |app| app.core.get().is_some());
        assert!(!begins(&mut app, &folder, "nas-a") && !begins(&mut app, &folder, "nas-b"));
        assert!(!begins(&mut app, &folder, "nas-c"));
        // One film is played in the list, and from another one comes a file that is no film.
        play(&mut app, "b");
        app.input(Input::Dropped(vec![r"\\NAS-B\d\notes.srt".into()], (0, 0)));
        until(&mut app, |app| app.ui.toast_text().contains("字幕"));
        assert!(begins(&mut app, &folder, "nas-c"));
        app.close();
        until(&mut app, |app| !unsafe { IsWindow(Some(app.window.hwnd)) }.as_bool());

        let mut again = opened(Settings::load(&settings), orders(), Arc::default());
        until(&mut again, |app| app.core.get().is_some());
        assert!(begins(&mut again, &folder, "nas-b") && begins(&mut again, &folder, "nas-c"));
        assert!(!begins(&mut again, &folder, "nas-a"), "nobody has gone there");
    });
}

#[test]
fn the_list_of_the_last_session_comes_back_without_asking() {
    on_hidden_desktop(|| {
        let folder = Folder::new("strangers of yesterday");
        let mut app = with_strangers(&folder, "yesterday.example");
        play(&mut app, "1");
        app.close();
        until(&mut app, |app| !unsafe { IsWindow(Some(app.window.hwnd)) }.as_bool());

        let settings = folder.0.join("settings.txt");
        let stranger = "\n\\\\other.example\\d\\films\\9.mkv\n";
        let list = std::fs::read_to_string(folder.0.join("playlist.m3u8")).unwrap();
        std::fs::write(folder.0.join("playlist.m3u8"), list + stranger).unwrap();
        let before = asked("yesterday.example").len();
        let orders = Orders { settings: Some(settings.clone()), ..Orders::default() };
        let mut again = opened(Settings::load(&settings), orders, Arc::default());
        until(&mut again, |app| app.ui.offers_last_list());
        work(&mut again, 40);
        assert_eq!(asked("yesterday.example").len(), before, "it is only offered");
        again.tell(Event::Command(Command::OpenLastList));
        until(&mut again, |app| film(app) == "1.mkv" && app.film_ready);
        until(&mut again, |app| listed(app).iter().any(|film| film.length_ns == Some(SECOND)));
        work(&mut again, 60);
        let wanted = asked("yesterday.example");
        assert!(
            wanted[before..].iter().all(|file| file.ends_with("films") || file.ends_with("1.mkv")),
            "{wanted:?}"
        );
        assert!(wanted.len() > before && asked("other.example").is_empty());
        assert_eq!(listed(&again).iter().filter(|film| film.unvisited).count(), 4);
    });
}
