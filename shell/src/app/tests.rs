// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The whole program with a simulated core, in real windows on a desktop that nobody sees.

mod elsewhere;
mod parts;

use super::*;
use crate::cli;
use crate::core::{Host, Lack, PlayState};
use crate::export::tests::{Studio, stand_in};
use crate::hidden::{on_hidden_desktop, on_this_desktop};
use crate::settings::unix_time;
use crate::sound::DeviceBack;
use crate::ui::actions::{PowerAction, WindowSize};
use crate::ui::events::{Effect, Given};
use crate::ui::keys::Chord;
use crate::ui::menu::Entry;
use crate::ui::pages::Page;
use crate::ui::playlist::Film;
use crate::ui::tracks::{Kept, Shown};
use crate::window::testing::dispatch_messages;
use koma_kit::web_video::Found;
use std::path::Path;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_MENU, VK_SHIFT};

fn place(path: &str) -> Place {
    Place::File(path.into())
}

/// The program with these films. It has a script, so that nothing outside of it can be touched.
fn started(orders: Orders) -> App {
    opened(Settings::default(), orders, Arc::default())
}

fn opened(settings: Settings, orders: Orders, inbox: Arc<Inbox>) -> App {
    let begun = time::now();
    let mut window = Window::create(None).unwrap();
    window.show_in_background();
    let script = Some(Script::parse("wait 60000").unwrap());
    let trial = Trial { demo: true, pretend: orders.pretend, script };
    let mut app = App::new(window, inbox, settings, orders.settings.clone(), trial).unwrap();
    app.follow(orders, begun);
    app
}

fn playing(films: &[&str]) -> App {
    let places = films.iter().map(|film| place(film)).collect();
    let mut app = started(Orders { places, ..Orders::default() });
    until(&mut app, |app| app.film_ready);
    app
}

/// Let the program work until something has happened.
#[track_caller]
fn until(app: &mut App, happened: impl Fn(&App) -> bool) {
    let begun = Instant::now();
    while !happened(app) {
        assert!(begun.elapsed() < Duration::from_secs(10), "it does not happen");
        dispatch_messages();
        app.work();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn work(app: &mut App, times: usize) {
    for _ in 0..times {
        dispatch_messages();
        app.work();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn press(app: &mut App, key: &str) {
    app.input(Input::KeyDown { chord: Chord::read(key).unwrap(), repeat: false });
}

fn chosen(app: &App) -> [Option<i32>; 2] {
    let core = app.core.get().unwrap();
    [TrackKind::Audio, TrackKind::Subtitle]
        .map(|kind| core.tracks(kind).iter().find(|track| track.selected).map(|track| track.id))
}

fn film(app: &App) -> String {
    app.ui.film().map(Place::name).unwrap_or_default()
}

/// The films of the list.
fn listed(app: &App) -> Vec<Film> {
    app.ui.list().films().iter().map(|(_, film)| film.clone()).collect()
}

/// A folder that is gone after the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let folder = std::env::temp_dir().join(format!("koma-app-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        std::fs::write(self.0.join(name), text).unwrap();
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn what_the_viewer_chose_stays_when_the_sound_comes_back() {
    on_hidden_desktop(|| {
        let mut app = playing(&["C:/film.mkv"]);
        press(&mut app, "A");
        press(&mut app, "W");
        assert_eq!(chosen(&app), [Some(2), None], "the other sound track, and no subtitles");
        app.perform(Effect::AddTracks {
            files: vec![(TrackKind::Subtitle, "C:/a.ass".into())],
            by_viewer: true,
        });
        until(&mut app, |app| chosen(app) == [Some(2), Some(1000)]);
        let size = app.window.client();
        app.perform(Effect::Seek(60 * SECOND));
        app.inbox.post(Mail::SoundBack(DeviceBack::Refused(app.sound.refuse())));
        until(&mut app, |app| {
            let state = app.core.get().unwrap().snapshot();
            state.file == 2 && state.state == PlayState::Playing && chosen(app) == [Some(2), Some(1000)]
        });
        assert!((60 * SECOND..70 * SECOND).contains(&app.ui.position()), "at the same place");
        assert_eq!(app.window.client(), size);
    });
}

#[test]
fn files_that_come_with_a_film_join_it_once() {
    on_hidden_desktop(|| {
        let orders = Orders {
            places: vec![place("C:/film.mkv")],
            subtitles: vec!["C:/signs.ass".into()],
            sound: vec!["C:/dub.mka".into()],
            ..Orders::default()
        };
        let mut app = started(orders);
        let added = |app: &App| {
            let core = app.core.get().unwrap();
            let kinds = [TrackKind::Audio, TrackKind::Subtitle];
            kinds.map(|kind| core.tracks(kind).iter().filter(|track| track.added).count())
        };
        until(&mut app, |app| app.film_ready && added(app).iter().all(|count| *count > 0));
        work(&mut app, 40);
        assert_eq!(added(&app), [1, 1]);
        // The sound device was not ready yet, so the film opens again.
        app.inbox.post(Mail::SoundBack(DeviceBack::Refused(app.sound.refuse())));
        let of_before = vec![(3000, "C:/before.mka".into())];
        app.inbox.post(Mail::TracksJoined {
            film: app.film_number,
            opening: 1,
            from: of_before,
            by_viewer: true,
        });
        until(&mut app, |app| app.core.get().unwrap().snapshot().file == 2 && app.origins.len() == 2);
        work(&mut app, 40);
        assert_eq!(added(&app), [1, 1]);
        let mut known: Vec<String> =
            app.origins.iter().map(|(_, file)| crate::place::name_of(file)).collect();
        known.sort();
        assert_eq!(known, ["dub.mka", "signs.ass"], "what belongs to the first opening is over");
    });
}

#[test]
fn subtitles_that_lie_beside_the_film_and_are_dropped_with_it_are_there_once() {
    on_hidden_desktop(|| {
        let folder = Folder::new("together");
        let line = "1\n00:00:01,000 --> 00:00:02,000\n海\n";
        folder.write("夏.mka", "");
        let files = [("夏.mkv", ""), ("夏.ass", ""), ("夏.srt", line)];
        let files = files.map(|(name, text)| folder.write(name, text));
        let mut app = started(Orders::default());
        until(&mut app, |app| app.core.get().is_some());
        app.input(Input::Dropped(files.to_vec(), (0, 0)));
        until(&mut app, |app| app.film_ready && app.origins.len() >= 2);
        work(&mut app, 60);
        let said = |app: &App, group: &str| {
            let menu = app.ui.main_menu();
            let is_it = |entry: &&Entry| matches!(entry, Entry::Sub { text, .. } if text == group);
            let Some(Entry::Sub { entries, .. }) = menu.iter().find(is_it).cloned() else {
                panic!("{menu:?}")
            };
            let text = |entry: Entry| if let Entry::Item(item) = entry { item.text } else { String::new() };
            entries.into_iter().map(text).filter(|text| text.starts_with('夏')).collect::<Vec<_>>()
        };
        assert_eq!(said(&app, "音声"), ["夏.mka"]);
        assert_eq!(said(&app, "字幕"), ["夏.srt", "夏.ass"]);

        // Whoever drops one of them again wants to see it.
        let signs = app.origins.iter().find(|(_, file)| *file == files[1]).map(|(id, _)| *id);
        app.tell(Event::Command(Command::ShowSubtitles(Shown::Off)));
        assert_eq!(chosen(&app)[1], None);
        app.input(Input::Dropped(vec![files[1].clone()], (0, 0)));
        until(&mut app, |app| chosen(app)[1] == signs);
        app.input(Input::Dropped(vec![files[2].clone()], (0, 0)));
        until(&mut app, |app| app.ui.taste().subtitles == Some(Kept::File("夏.srt".into())));
        assert_eq!(said(&app, "字幕"), ["夏.srt", "夏.ass"]);
    });
}

#[test]
fn sound_that_comes_back_opens_what_was_found_and_not_the_page() {
    on_hidden_desktop(|| {
        let mut app = playing(&["C:/page.mkv"]);
        // As if the film had been behind the address of a page.
        app.resolving = Some(Arc::default());
        app.film_ready = false;
        let found = Found {
            title: String::new(),
            seconds: None,
            address: "https://cdn.example.org/film.mkv".into(),
            sound: Some("https://cdn.example.org/film.m4a".into()),
            headers: "Referer: https://example.org/\r\n".into(),
        };
        app.resolved(app.film_number, Ok(found));
        until(&mut app, |app| app.film_ready);
        app.tell(Event::SeekTo(60 * SECOND));
        let first = app.source.clone().unwrap();
        app.inbox.post(Mail::SoundBack(DeviceBack::Refused(app.sound.refuse())));
        let now = |app: &App| app.core.get().unwrap().snapshot();
        until(&mut app, |app| now(app).file == 3 && now(app).state == PlayState::Playing);
        assert!(now(&app).traits.remote, "from the net, like before");
        let again = app.source.clone().unwrap();
        assert!((60 * SECOND..70 * SECOND).contains(&again.start_ns));
        assert_eq!(Source { start_ns: first.start_ns, ..again }, first);
    });
}

#[test]
fn a_film_that_never_waited_for_sound_is_not_opened_again() {
    on_hidden_desktop(|| {
        let mut app = playing(&["C:/a.mkv", "C:/b.mkv"]);
        let waited = app.sound.refuse();
        press(&mut app, "Ctrl+PageDown");
        until(&mut app, |app| film(app) == "b.mkv" && app.film_ready);
        let opened = |app: &App| app.core.get().unwrap().snapshot().file;
        let before = opened(&app);
        app.inbox.post(Mail::SoundBack(DeviceBack::Refused(waited)));
        work(&mut app, 10);
        assert_eq!(opened(&app), before, "the first film has waited, not this one");
        let refused = app.sound.refuse();
        let answered = app.sound.refuse();
        app.inbox.post(Mail::SoundBack(DeviceBack::Refused(refused)));
        work(&mut app, 10);
        assert_eq!(opened(&app), before, "the core has asked once more since then");
        app.inbox.post(Mail::SoundBack(DeviceBack::Refused(answered)));
        until(&mut app, |app| opened(app) == before + 1);
    });
}

#[test]
fn an_export_goes_from_the_key_to_the_file() {
    on_hidden_desktop(|| {
        let studio = Studio::new("夏 祭り.mkv");
        let mut app = playing(&[studio.film.to_str().unwrap()]);
        app.exporter = stand_in();
        press(&mut app, "Ctrl+E");
        press(&mut app, "Enter");
        until(&mut app, |app| app.exported.is_some());
        assert_eq!(studio.files(), ["夏 祭り 1440p 60fps.mp4"]);
        let new = app.exported.take().unwrap();
        let asked = || std::fs::read_to_string(&new).unwrap();
        assert!(asked().ends_with("--codec\nh264\n--sound\n1"), "{}", asked());
        assert!(asked().contains("--replaces\n0\n"), "nothing was there");
        assert!(matches!(app.export, Exporting::No), "ready for the next one");

        let before = crate::export::written_at(&new);
        press(&mut app, "Ctrl+E");
        press(&mut app, "Enter");
        until(&mut app, |app| app.exported.is_some());
        assert_eq!(studio.files().len(), 1, "it takes the place of the first one");
        assert!(asked().contains(&format!("--replaces\n{before}\n")), "{}", asked());
    });
}

#[test]
fn an_export_has_the_sound_that_is_heard_even_from_another_file() {
    on_hidden_desktop(|| {
        let studio = Studio::new("夏 祭り.mkv");
        let next = studio.folder.join("次.mkv");
        std::fs::write(&next, "another film").unwrap();
        let mut app = playing(&[studio.film.to_str().unwrap(), next.to_str().unwrap()]);
        app.exporter = stand_in();
        let add = |app: &mut App, names: &[&str]| {
            let files = names.iter().map(|name| (TrackKind::Audio, studio.folder.join(name))).collect();
            app.perform(Effect::AddTracks { files, by_viewer: true });
            until(app, |app| chosen(app)[0].is_some_and(|id| id >= 1000));
        };
        let check = |app: &mut App, id: i32, name: &str| {
            app.exported = None;
            app.tell(Event::Command(Command::PlaySoundTrack(id)));
            until(app, |app| chosen(app)[0] == Some(id));
            press(app, "Ctrl+E");
            press(app, "Enter");
            until(app, |app| app.exported.is_some());
            let asked = std::fs::read_to_string(app.exported.as_ref().unwrap()).unwrap();
            let file = studio.folder.join(name);
            assert!(asked.ends_with(&format!("--sound\n0\n--sound-file\n{}", file.display())), "{asked}");
        };
        add(&mut app, &["副音声.mka", "吹き替え.mka"]);
        check(&mut app, 1000, "副音声.mka");
        check(&mut app, 2000, "吹き替え.mka");
        press(&mut app, "Ctrl+PageDown");
        until(&mut app, |app| film(app) == "次.mkv" && app.film_ready);
        add(&mut app, &["歌.mka"]);
        check(&mut app, 1000, "歌.mka");
    });
}

#[test]
fn what_is_shown_of_an_export_is_the_file_that_it_became() {
    on_hidden_desktop(|| {
        let studio = Studio::new("taken.mkv");
        let mut app = playing(&[studio.film.to_str().unwrap()]);
        app.exporter = stand_in();
        press(&mut app, "Ctrl+E");
        press(&mut app, "Enter");
        until(&mut app, |app| app.exported.is_some());
        assert_eq!(app.exported, Some(studio.folder.join("taken 1440p 60fps (2).mp4")));
        assert_eq!(studio.files().len(), 2);
        assert_eq!(app.ui.toast_text(), "書き出しました  taken 1440p 60fps (2).mp4");
    });
}

#[test]
fn an_export_that_fails_at_once_does_not_look_like_one_that_runs() {
    on_hidden_desktop(|| {
        let studio = Studio::new("gone.mkv");
        let mut app = playing(&[studio.film.to_str().unwrap()]);
        app.exporter = stand_in();
        std::fs::remove_file(&studio.film).unwrap();
        press(&mut app, "Ctrl+E");
        press(&mut app, "Enter");
        // Beginning and end can arrive together, so only what stays can be waited for.
        until(&mut app, |app| app.ui.toast_text().starts_with("書き出しが途中で止まった"));
        work(&mut app, 20);
        assert!(matches!(app.export, Exporting::No) && !app.ui.is_exporting());
        assert!(app.exported.is_none());
    });
}

#[test]
fn the_program_waits_for_a_core_that_is_still_loading() {
    on_hidden_desktop(|| {
        let mut app = playing(&["C:/film.mkv"]);
        let hwnd = app.window.hwnd;
        let there = move || unsafe { IsWindow(Some(hwnd)) }.as_bool();
        app.core = CoreLink::new();
        app.close();
        // What was still on its way must not begin anything.
        let films = vec![Film::new(place("C:/next.mkv"))];
        let given = Box::new(Given { films, ..Given::default() });
        app.inbox.post(Mail::Given { request: 99, film: 1, given });
        app.input(Input::Dropped(vec!["C:/another.mkv".into()], (0, 0)));
        work(&mut app, 20);
        assert!(there(), "the loader may be working on the window");
        assert_eq!(app.film_number, 1);
        assert!(!app.requests.waiting());
        let late = Arc::new(DemoCore::new(app.inbox.clone(), Arc::new(time::now), DemoFile::default()));
        let core = Arc::downgrade(&late);
        app.inbox.post(Mail::Core(Ok(late)));
        until(&mut app, |_| !there());
        assert!(core.upgrade().is_none(), "the core went before the window");
    });
}

#[test]
fn a_minimized_window_waits_for_nothing_that_is_drawn() {
    let fade_ended = Some(90 * MS);
    assert_eq!(next_drawing(true, false, 80 * MS, [None, fade_ended]), None);
    assert_eq!(next_drawing(true, true, 80 * MS, [None, fade_ended]), None);
    assert_eq!(next_drawing(false, false, 80 * MS, [None, fade_ended]), fade_ended);
}

#[test]
fn drawings_keep_their_distance() {
    let soonest = Some(80 * MS + DRAW_EVERY);
    assert_eq!(next_drawing(false, true, 80 * MS, [None, None]), soonest);
    assert_eq!(next_drawing(false, false, 80 * MS, [Some(70 * MS), None]), soonest, "overdue");
    assert_eq!(next_drawing(false, false, 80 * MS, [Some(200 * MS), Some(150 * MS)]), Some(150 * MS));
    assert_eq!(next_drawing(false, false, 80 * MS, [None, None]), None);
}

#[test]
fn a_film_brings_what_lies_beside_it() {
    on_hidden_desktop(|| {
        let folder = Folder::new("beside");
        let film = folder.write("silent 2.mkv", "");
        folder.write("silent 2.ja.srt", "1\n00:00:00,100 --> 00:01:00,000\n隣の字幕\n");
        folder.write("silent 2.mka", "");
        folder.write("silent 10.mkv", "");
        let mut app = playing(&[film.to_str().unwrap()]);
        until(&mut app, |app| chosen(app)[0].is_some());
        until(&mut app, |app| app.ui.taste().sound.is_none() && app.ui.bar_layout().next.is_some());
        press(&mut app, "Ctrl+PageDown");
        until(&mut app, |app| self::film(app) == "silent 10.mkv" && app.film_ready);
        press(&mut app, "Ctrl+PageDown");
        until(&mut app, |app| app.ui.toast_text() == "これが最後の動画です");
    });
}

#[test]
fn later_calls_leave_their_files_to_the_window_that_is_open() {
    let name = format!("KOMA test {}", std::process::id());
    let (first, second) = (Arc::new(Inbox::default()), Arc::new(Inbox::default()));
    let one = Settings::default();
    let mut each = Settings::default();
    each.choices.set(Setting::NewWindow, 1);
    let call = |settings: &Settings, words: &[&str], inbox: &Arc<Inbox>| {
        let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
        let Ok(cli::Call::Player(orders)) = cli::parse(&words, Path::new("C:/")) else { panic!("{words:?}") };
        choose_player(&name, &orders, settings, &words, inbox)
    };
    // The listener hands it on from a thread of its own.
    let heard = || {
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_secs(10) {
            if let Some(Mail::HandedOver { words, .. }) = first.take().pop() {
                return words.last().cloned().unwrap();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("nothing came");
    };
    let Player::New(Some(listener)) = call(&one, &["a.mkv"], &first) else { panic!("the first one") };
    assert!(matches!(call(&one, &["b.mkv"], &second), Player::Another));
    assert_eq!(heard(), "b.mkv");
    assert!(matches!(call(&each, &["c.mkv"], &second), Player::New(None)), "a window for each file");
    assert!(matches!(call(&each, &["--add", "d.mkv"], &second), Player::Another));
    assert_eq!(heard(), "d.mkv");
    assert!(matches!(call(&one, &["--new", "e.mkv"], &second), Player::New(None)));
    drop(listener);
    assert!(matches!(call(&one, &["f.mkv"], &second), Player::New(Some(_))), "the next one takes the place");
}

#[test]
fn orders_from_another_call_are_followed() {
    on_hidden_desktop(|| {
        // Explorer starts one program for each of the files that are opened together, and the first of them has no
        // window yet when the others come.
        let inbox = Arc::new(Inbox::default());
        let hand_over = |words: &[&str]| {
            let words = ["--from", "C:/films"].iter().chain(words).map(|word| word.to_string()).collect();
            inbox.post(Mail::HandedOver { words, at: time::now() });
        };
        for name in ["10.mkv", "2.mkv", "1.mkv"] {
            hand_over(&[name]);
        }
        let orders = Orders { places: vec![place(r"C:\films\3.mkv")], ..Orders::default() };
        let mut app = opened(Settings::default(), orders, inbox.clone());
        until(&mut app, |app| app.ui.list().len() == 4 && self::film(app) == "1.mkv");
        let names: Vec<String> = listed(&app).iter().map(|film| film.place.name()).collect();
        assert_eq!(names, ["1.mkv", "2.mkv", "3.mkv", "10.mkv"], "as Explorer shows them");
        hand_over(&["--add", "4.mkv"]);
        until(&mut app, |app| app.ui.list().len() == 5);
        assert_eq!(listed(&app)[4].place.name(), "4.mkv");
        assert_eq!(film(&app), "1.mkv");
    });
}

#[test]
fn what_another_call_wants_at_the_end_belongs_to_its_films() {
    on_hidden_desktop(|| {
        let mut app = playing(&["C:/a.mkv"]);
        let hand_over = |app: &App, words: &[&str]| {
            let words = ["--from", "C:/"].iter().chain(words).map(|word| word.to_string()).collect();
            app.inbox.post(Mail::HandedOver { words, at: time::now() });
        };
        // Some time later, so that it is not one of several files that were opened together.
        app.batch = None;
        hand_over(&app, &["--shutdown", "b.mkv"]);
        until(&mut app, |app| film(app) == "b.mkv" && app.film_ready);
        run_out(&mut app);
        until(&mut app, |app| app.ui.counts_down());
        // Whoever starts KOMA once more is there.
        hand_over(&app, &["--close"]);
        until(&mut app, |app| !app.ui.counts_down());
        run_out(&mut app);
        until(&mut app, |app| app.quits);
    });
}

/// Jump to the last moment of the film.
fn run_out(app: &mut App) {
    app.tell(Event::SeekTo(app.ui.duration() - 200 * MS));
}

/// The program at the end of a film, just before Windows switches the PC off.
fn counting() -> App {
    let mut app = playing(&["C:/film.mkv"]);
    app.tell(Event::Command(Command::AtTheEnd(Some(PowerAction::ShutDown))));
    run_out(&mut app);
    until(&mut app, |app| app.ui.counts_down());
    app
}

#[test]
fn every_key_and_button_in_both_windows_keeps_the_pc_on() {
    on_hidden_desktop(|| {
        let mut app = counting();
        press(&mut app, "Esc");
        press(&mut app, "Ctrl+,");
        until(&mut app, |app| app.settings_window.is_some());
        let settings = app.settings_window.as_ref().unwrap().hwnd;
        let play = (14 << 16) as isize;
        // The side buttons, and the notches of the wheel, are in the upper half.
        let upper = |value: usize| value << 16;
        let nowhere = HTNOWHERE as usize;
        let shared = [
            (WM_KEYDOWN, VK_SHIFT.0 as usize, 0),
            (WM_SYSKEYDOWN, VK_MENU.0 as usize, 0),
            (WM_LBUTTONDOWN, 0, 0),
            (WM_RBUTTONUP, 0, 0),
            (WM_MBUTTONDOWN, 0, 0),
            (WM_MOUSEWHEEL, upper(120), 0),
            (WM_MOUSEHWHEEL, upper(120), 0),
            (WM_NCLBUTTONDOWN, nowhere, 0),
            (WM_NCRBUTTONDOWN, nowhere, 0),
        ];
        let player = [(WM_XBUTTONUP, upper(1), 0), (WM_APPCOMMAND, 0, play)];
        let in_settings = [(WM_XBUTTONDOWN, upper(1), 0)];
        let all = [(app.window.hwnd, &player[..]), (settings, &in_settings[..])];
        for (window, own) in all {
            for (message, wparam, lparam) in shared.iter().chain(own) {
                app.tell(Event::Command(Command::AtTheEnd(Some(PowerAction::ShutDown))));
                app.tell(Event::Ended);
                work(&mut app, 1);
                assert!(app.ui.counts_down());
                unsafe { SendMessageW(window, *message, Some(WPARAM(*wparam)), Some(LPARAM(*lparam))) };
                app.work();
                assert!(!app.ui.counts_down(), "message {message:#x} in {window:?}");
            }
        }
        assert_eq!(film(&app), "film.mkv", "none of them did anything else");
    });
}

#[test]
fn a_menu_or_a_dialog_that_is_open_keeps_the_pc_on() {
    on_hidden_desktop(|| {
        let mut app = counting();
        app.menu_is_open = true;
        app.work();
        assert!(!app.ui.counts_down());
        app.menu_is_open = false;
        app.tell(Event::Command(Command::AtTheEnd(Some(PowerAction::ShutDown))));
        app.tell(Event::Ended);
        work(&mut app, 3);
        assert!(app.ui.counts_down());
        let dialog = app.dialogs.clone();
        app.work();
        assert!(!app.ui.counts_down());
        drop(dialog);
    });
}

#[test]
fn a_countdown_ends_in_time_also_in_a_window_that_nobody_sees() {
    on_hidden_desktop(|| {
        let mut app = counting();
        app.window.minimize();
        assert!(app.window.minimized());
        app.saved_at = time::now() + 3600 * SECOND;
        assert!(app.deadline() <= time::now() + 30 * SECOND);
    });
}

#[test]
fn what_the_viewer_gives_counts_also_when_a_film_ends_before_it_was_read() {
    on_hidden_desktop(|| {
        let folder = Folder::new("asleep");
        let films = ["a.mkv", "b.mkv"].map(|name| folder.write(name, "").to_string_lossy().into_owned());
        let mut app = playing(&films.each_ref().map(String::as_str));
        // What is given now lies on a disk that sleeps.
        let request = app.requests.next();
        app.tell(Event::SeekTo(app.ui.duration() - 200 * MS));
        until(&mut app, |app| film(app) == "b.mkv");
        let given = Given { films: vec![Film::new(place("C:/c.mkv"))], ..Given::default() };
        app.inbox.post(Mail::Given { request, film: 1, given: Box::new(given) });
        until(&mut app, |app| film(app) == "c.mkv");
    });
}

#[test]
fn a_new_film_takes_nothing_over_from_the_one_before() {
    on_hidden_desktop(|| {
        let folder = Folder::new("lengths");
        let films = ["a.mkv", "b live.mkv"].map(|name| folder.write(name, "").to_string_lossy().into_owned());
        let mut app = playing(&films.each_ref().map(String::as_str));
        // The view belongs to the film, so changing the film also changes the view.
        app.tell(Event::Command(Command::Turn(1)));
        press(&mut app, "Ctrl+PageDown");
        until(&mut app, |app| film(app) == "b live.mkv" && app.film_ready);
        let lengths: Vec<Option<i64>> = listed(&app).iter().map(|film| film.length_ns).collect();
        assert_eq!(lengths, [Some(135 * SECOND), None]);
    });
}

#[test]
fn a_list_says_how_long_its_films_are_also_when_it_is_opened_again() {
    on_hidden_desktop(|| {
        let folder = Folder::new("measured");
        let films: Vec<PathBuf> = ["1.wav", "2.wav", "3.wav"].map(|name| folder.0.join(name)).to_vec();
        for film in &films {
            std::fs::write(film, crate::lengths::tests::silence()).unwrap();
        }
        let names: Vec<&str> = films.iter().map(|film| film.to_str().unwrap()).collect();
        let mut app = playing(&names);
        // The simulated core says how long the first one is, and Windows the others.
        let is_known = |app: &App| app.ui.list().length_ns() == Some((135 + 1 + 1) * SECOND);
        until(&mut app, is_known);
        for _ in 0..2 {
            app.input(Input::Dropped(films.clone(), (0, 0)));
            let before = app.film_number;
            until(&mut app, |app| app.film_number > before && app.film_ready);
            until(&mut app, is_known);
        }
    });
}

#[test]
fn the_log_does_not_tell_what_somebody_watches() {
    on_hidden_desktop(|| {
        let folder = Folder::new("log");
        let film = |name: &str| folder.write(name, "").to_string_lossy().into_owned();
        let log = folder.0.join(program::log_name());
        crate::log::start(log.clone());
        let mut app = playing(&[&film("秘密 taken.mkv")]);
        app.exporter = stand_in();
        let dub = (TrackKind::Audio, film("秘密の音.mka").into());
        app.perform(Effect::AddTracks { files: vec![dub], by_viewer: true });
        until(&mut app, |app| chosen(app)[0] == Some(1000));
        press(&mut app, "Ctrl+E");
        press(&mut app, "Enter");
        until(&mut app, |app| app.exported.is_some());
        app.input(Input::Dropped(vec![film("秘密の字幕.sup").into(), film("秘密の曲.m3u8").into()], (0, 0)));
        app.input(Input::Dropped(vec![r"\\秘密のnas\d\秘密 broken.mkv".into()], (0, 0)));
        until(&mut app, |app| app.ui.has_problem());
        let written = || std::fs::read_to_string(&log).unwrap_or_default();
        until(&mut app, |_| written().contains("a film did not open"));
        assert!(written().contains("export: note its name was taken"), "the export talks about its files");
        let home = std::env::home_dir().unwrap();
        Host::log(&*app.inbox, 2, &format!("loaded: {}", home.join("AppData/Local/a.dll").display()));
        until(&mut app, |_| written().contains("loaded: %USERPROFILE%\\AppData/Local/a.dll"));
        let whose = home.file_name().unwrap().to_string_lossy().to_lowercase();
        let folders = written().to_lowercase().replace('/', "\\");
        assert!(!folders.contains(&format!("\\{whose}\\")), "{}", written());
        assert!(
            !written().contains("秘密") && !written().contains(folder.0.to_str().unwrap()),
            "{}",
            written()
        );
    });
}

#[test]
fn a_pc_that_cannot_play_says_so_and_nothing_more() {
    on_hidden_desktop(|| {
        let orders = Orders {
            places: vec![place("C:/film.mkv")],
            pretend: Some(cli::Pretence::Lacks(Lack::NewDriver)),
            ..Orders::default()
        };
        let mut app = started(orders);
        until(&mut app, |app| app.core.is_broken());
        app.input(Input::Dropped(vec!["C:/another.mkv".into()], (0, 0)));
        press(&mut app, "Ctrl+V");
        work(&mut app, 30);
        assert!(app.ui.film().is_none() && app.core.is_broken(), "nobody tries again");
        press(&mut app, "Ctrl+,");
        until(&mut app, |app| app.settings_window.is_some());
    });
}

#[test]
fn a_film_begins_as_the_command_line_says() {
    on_hidden_desktop(|| {
        let orders = Orders {
            places: vec![place("C:/film.mkv")],
            paused: Some(true),
            start_ns: Some(50 * SECOND),
            full_screen: true,
            ..Orders::default()
        };
        let mut app = started(orders);
        until(&mut app, |app| app.film_ready);
        work(&mut app, 5);
        let state = app.core.get().unwrap().snapshot();
        assert_eq!((state.state, state.position_ns), (PlayState::Paused, 50 * SECOND));
        assert!(app.ui.is_fullscreen());
    });
}

#[test]
fn films_and_the_list_are_remembered_for_the_next_time() {
    on_hidden_desktop(|| {
        let folder = Folder::new("memory");
        let settings = Some(folder.0.join("settings.txt"));
        let films: Vec<Place> =
            ["a.mkv", "b.mkv"].iter().map(|name| Place::File(folder.write(name, ""))).collect();
        let mut app =
            started(Orders { places: films.clone(), settings: settings.clone(), ..Orders::default() });
        until(&mut app, |app| app.film_ready);
        press(&mut app, "Ctrl+PageDown");
        until(&mut app, |app| film(app) == "b.mkv" && app.film_ready);
        app.tell(Event::SeekTo(70 * SECOND));
        work(&mut app, 5);
        app.close();
        until(&mut app, |app| !unsafe { IsWindow(Some(app.window.hwnd)) }.as_bool());

        let kept = Settings::load(settings.as_deref().unwrap());
        assert!((70..75).contains(&(kept.start_position(&films[1]) / SECOND)));
        let mut again = opened(kept, Orders { settings, ..Orders::default() }, Arc::default());
        until(&mut again, |app| app.ui.offers_last_list());
        again.tell(Event::Command(Command::OpenLastList));
        until(&mut again, |app| app.film_ready);
        let list = again.ui.list();
        let number = list.present().and_then(|id| list.index_of(id));
        assert_eq!((film(&again), number), ("b.mkv".into(), Some(1)), "where it was");
        work(&mut again, 5);
        assert!(again.ui.position() >= 70 * SECOND);
    });
}

#[test]
fn a_film_that_was_closed_goes_on_where_it_was() {
    on_hidden_desktop(|| {
        let folder = Folder::new("closed");
        let file = folder.0.join("settings.txt");
        let place = Place::File(folder.write("film.mkv", ""));
        let orders =
            Orders { places: vec![place.clone()], settings: Some(file.clone()), ..Orders::default() };
        let mut app = started(orders);
        until(&mut app, |app| app.film_ready);
        app.tell(Event::SeekTo(70 * SECOND));
        press(&mut app, "A");
        app.tell(Event::Command(Command::SoundDelay(Some(1))));
        work(&mut app, 5);
        press(&mut app, "Ctrl+W");
        assert_eq!(film(&app), "");
        let kept = |file: &Path| Settings::load(file).memory(&place).cloned();
        until(&mut app, |_| kept(&file).is_some_and(|film| film.position_ns >= 70 * SECOND));
        let taste = kept(&file).unwrap().taste;
        assert_eq!((taste.sound, taste.sound_delay), (Some(Kept::Track(2)), 10));
    });
}

#[test]
fn whoever_wants_no_history_is_offered_no_list() {
    on_hidden_desktop(|| {
        let folder = Folder::new("no history");
        let file = folder.0.join("settings.txt");
        folder.write("playlist.m3u8", "a.mkv\nb.mkv\n");
        let with = |history| {
            let mut settings = Settings::default();
            settings.choices.set(Setting::History, history);
            opened(settings, Orders { settings: Some(file.clone()), ..Orders::default() }, Arc::default())
        };
        until(&mut with(1), |app| app.ui.offers_last_list());
        let mut app = with(0);
        app.tell(Event::Command(Command::OpenLastList));
        until(&mut app, |app| app.ui.toast_text() == "動画が見つかりません");
        work(&mut app, 40);
        assert!(!app.ui.offers_last_list() && film(&app).is_empty());
    });
}

#[test]
fn a_history_that_ends_in_one_window_ends_in_the_other() {
    on_hidden_desktop(|| {
        let folder = Folder::new("two windows");
        let file = folder.0.join("settings.txt");
        let films: Vec<Place> =
            ["a.mkv", "b.mkv"].iter().map(|name| Place::File(folder.write(name, ""))).collect();
        let mut app = started(Orders { places: films, settings: Some(file.clone()), ..Orders::default() });
        until(&mut app, |app| app.film_ready);
        app.save_settings();
        let list = folder.0.join("playlist.m3u8");
        until(&mut app, |_| list.exists());
        // What another window writes.
        let mut other = Settings::load(&file);
        let before = other.clone();
        assert_eq!(before.files.len(), 1);
        other.choices.set(Setting::History, 0);
        other.clear_history(unix_time());
        other.save(&before, &file, |_| {}).unwrap();
        app.save_settings();
        until(&mut app, |app| !app.ui.choices().is(Setting::History));
        app.save_settings();
        app.close();
        until(&mut app, |app| !unsafe { IsWindow(Some(app.window.hwnd)) }.as_bool());
        assert!(!list.exists() && app.settings.files.is_empty());
        assert!(!std::fs::read_to_string(&file).unwrap().contains(".mkv"));
    });
}

#[test]
fn the_window_takes_the_size_and_shape_that_are_asked_for() {
    on_hidden_desktop(|| {
        let mut app = playing(&["C:/film.mkv"]);
        app.tell(Event::Command(Command::WindowSize(WindowSize::Share(50))));
        let (w, h) = app.window.client();
        assert_eq!((w, h), (960, 540));
        app.tell(Event::Command(Command::Turn(1)));
        work(&mut app, 3);
        let (w, h) = app.window.client();
        assert!((w as f64 / h as f64 - 9.0 / 16.0).abs() < 0.01, "{w}x{h}");
        let place = app.core.get().unwrap().snapshot().place;
        assert!((place.width - w).abs() <= 2 && (place.height - h).abs() <= 2, "{place:?} in {w}x{h}");
    });
}

/// The text of a menu entry in Windows.
fn text_of(entry: &Entry) -> String {
    match entry {
        Entry::Item(item) => item.text.clone(),
        Entry::Sub { text, .. } => text.clone(),
        Entry::Line => String::new(),
    }
}

#[test]
fn the_player_works_on_while_its_menu_is_open() {
    on_hidden_desktop(|| {
        let app = Rc::new(RefCell::new(playing(&["C:/film.mkv"])));
        let for_messages = app.clone();
        window::set_work(move || {
            if let Ok(mut app) = for_messages.try_borrow_mut() {
                app.work();
            }
        });
        let hwnd = app.borrow().window.hwnd;
        let menu = Menu {
            entries: app.borrow().ui.main_menu(),
            at: Point::new(100.0, 100.0),
            leftwards: false,
            upwards: false,
        };
        let play = menu.entries.iter().position(|entry| text_of(entry) == "一時停止").unwrap();
        let (wakes, position) = (app.borrow().wakes, app.borrow().ui.position());
        let viewer = on_this_desktop(move || {
            let menu = popup::testing::open_menu();
            std::thread::sleep(Duration::from_millis(400));
            popup::testing::choose_entry(menu, play as u32);
        });
        let chosen = popup::choose(hwnd, &menu, 1.0);
        viewer.join().unwrap();
        window::clear_work();
        assert_eq!(chosen, Some(Command::TogglePlay));
        let app = app.borrow();
        assert!(app.wakes > wakes + 10, "woken {} times", app.wakes - wakes);
        assert!(app.ui.position() - position > 300 * MS, "the film went on");
    });
}

#[test]
fn the_settings_window_belongs_to_the_player_and_acts_at_once() {
    on_hidden_desktop(|| {
        let mut app = playing(&["C:/film.mkv"]);
        press(&mut app, "Ctrl+,");
        until(&mut app, |app| app.settings_window.is_some());
        let settings = app.settings_window.as_ref().unwrap().hwnd;
        assert_eq!(unsafe { GetAncestor(settings, GA_ROOTOWNER) }, app.window.hwnd);
        app.ui.show_page(Page::Picture);
        work(&mut app, 60);
        let send = |message: u32, key: u16| unsafe {
            SendMessageW(settings, message, Some(WPARAM(key as usize)), Some(LPARAM(0)))
        };
        send(WM_KEYDOWN, VK_ESCAPE.0);
        until(&mut app, |app| app.settings_window.is_none());
        assert!(!unsafe { IsWindow(Some(settings)) }.as_bool());
    });
}
