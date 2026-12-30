// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! NVIDIA's libraries arrive or go while somebody watches a film. A stand-in plays their server.

use super::*;
use crate::cli::Pretence;
use crate::core::{Opt, Stage};
use crate::parts::Supplier;
use crate::ui::events::PartsEvent;
use std::io;
use std::sync::atomic::AtomicU32;
use std::sync::{Mutex, Weak};

fn without_parts(films: &[&str]) -> App {
    let places = films.iter().map(|film| place(film)).collect();
    started(Orders { places, pretend: Some(Pretence::NoParts), ..Orders::default() })
}

fn core(app: &App) -> Arc<dyn Core> {
    app.core.get().unwrap().clone()
}

fn works(app: &App) -> bool {
    app.film_ready && app.core.get().is_some_and(|core| core.snapshot().smooth != Stage::Unavailable)
}

/// Everything that the viewer has chosen for the film, as far as the core knows it.
fn choices(app: &App) -> impl PartialEq + std::fmt::Debug + use<> {
    use Opt::*;
    let options = [Smooth, Upscale, Neural, Compare, CompareAt, Speed, Loop, SoundDelay, SubtitleDelay];
    let core = core(app);
    (options.map(|option| core.get_option(option)), chosen(app), core.snapshot().place)
}

fn has_ended(app: &App) -> bool {
    !unsafe { IsWindow(Some(app.window.hwnd)) }.as_bool()
}

#[test]
fn when_they_have_come_the_film_goes_on_as_it_was() {
    on_hidden_desktop(|| {
        let mut app = without_parts(&["C:/film.mkv"]);
        until(&mut app, |app| app.film_ready);
        assert_eq!(core(&app).snapshot().smooth, Stage::Unavailable);
        press(&mut app, "A");
        app.perform(Effect::AddTracks {
            files: vec![(TrackKind::Subtitle, "C:/a.ass".into())],
            by_viewer: true,
        });
        until(&mut app, |app| chosen(app) == [Some(2), Some(1000)]);
        for command in [Command::Zoom(3), Command::Speed(1500), Command::SoundDelay(Some(5)), Command::Pause]
        {
            app.tell(Event::Command(command));
        }
        app.tell(Event::SeekTo(60 * SECOND));
        until(&mut app, |app| core(app).get_option(Opt::SoundDelay) == 50);
        let (before, first) = (choices(&app), Arc::downgrade(&core(&app)));

        press(&mut app, "S");
        assert!(app.click_on("同意して入れる"));
        until(&mut app, |app| works(app) && chosen(app) == [Some(2), Some(1000)]);
        assert!(first.upgrade().is_none(), "only a new core finds them, and there is one at a time");
        assert_eq!(choices(&app), before);
        assert_eq!((app.ui.position(), app.ui.playing()), (60 * SECOND, false));
        assert_eq!(app.ui.toast_text(), "NVIDIAの部品が入りました");
        press(&mut app, "Space");
        until(&mut app, |app| app.ui.position() > 60 * SECOND);
    });
}

#[test]
fn a_part_that_is_repeated_stays_the_same_part() {
    on_hidden_desktop(|| {
        let mut app = without_parts(&["C:/film.mkv"]);
        until(&mut app, |app| app.film_ready);
        let (from, to) = (60 * SECOND, 60 * SECOND + 400 * MS);
        for (at, mark) in [(from, Command::MarkA), (to, Command::MarkB)] {
            app.tell(Event::SeekTo(at));
            work(&mut app, 3);
            app.tell(Event::Command(mark));
        }
        app.perform(Effect::FetchParts);
        until(&mut app, works);
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_millis(1200) {
            work(&mut app, 1);
            let at = app.ui.position();
            assert!((from - 50 * MS..to + 300 * MS).contains(&at), "{at} is outside of the part");
        }
    });
}

#[test]
fn whatever_happens_meanwhile_counts() {
    on_hidden_desktop(|| {
        // The viewer opens another film while there is no core.
        let mut app = without_parts(&["C:/1.mkv"]);
        until(&mut app, |app| app.film_ready);
        app.tell(Event::SeekTo(60 * SECOND));
        app.perform(Effect::FetchParts);
        until(&mut app, |app| app.core.get().is_none());
        app.follow(Orders { places: vec![place("C:/2.mkv")], ..Orders::default() }, time::now());
        until(&mut app, |app| film(app) == "2.mkv" && works(app));
        assert!(app.ui.position() < 10 * SECOND, "it begins at its beginning");

        // The first core is still on its way.
        let mut app = without_parts(&["C:/film.mkv"]);
        assert!(app.core.get().is_none());
        app.parts.supplier = Arc::new(crate::parts::StandIn::with_everything());
        app.inbox.post(Mail::Parts(PartsEvent::Arrived { runtime: true }));
        until(&mut app, works);
        work(&mut app, 100);
        assert!(works(&app), "it stays with that core");

        // Nothing is open.
        let mut app = without_parts(&[]);
        until(&mut app, |app| app.core.get().is_some());
        app.perform(Effect::FetchParts);
        until(&mut app, |app| app.parts.are_there() && app.core.get().is_some());
        app.follow(Orders { places: vec![place("C:/film.mkv")], ..Orders::default() }, time::now());
        until(&mut app, works);
    });
}

#[test]
fn the_program_can_end_at_any_moment_of_it() {
    on_hidden_desktop(|| {
        let moments: [fn(&App) -> bool; 3] = [
            |app| app.parts.stop.is_some(),
            |app| app.core.get().is_none(),
            |app| app.parts.are_there() && works(app),
        ];
        for moment in moments {
            let mut app = without_parts(&["C:/film.mkv"]);
            until(&mut app, |app| app.film_ready);
            app.perform(Effect::FetchParts);
            until(&mut app, moment);
            app.close();
            until(&mut app, has_ended);
        }
    });
}

#[test]
fn stopping_ends_it_and_nothing_else_happens() {
    on_hidden_desktop(|| {
        let mut app = without_parts(&["C:/film.mkv"]);
        until(&mut app, |app| app.film_ready);
        let first = core(&app);
        app.perform(Effect::FetchParts);
        work(&mut app, 5);
        app.perform(Effect::StopFetching);
        work(&mut app, 60);
        assert!(!app.parts.are_there() && Arc::ptr_eq(&core(&app), &first));
        assert_eq!(app.ui.toast_text(), "film.mkv", "the viewer knows that it was stopped");
    });
}

/// Libraries that are there, and that cannot be deleted before the program ends. Notes who has tried what.
#[derive(Default)]
struct InUse {
    no_runtime: AtomicBool,
    fetched: AtomicU32,
    removed: AtomicU32,
    /// The core that has loaded them.
    user: Mutex<Option<Weak<dyn Core>>>,
}

impl Supplier for InUse {
    fn missing(&self, _folder: &Path) -> u64 {
        0
    }
    fn fetch(
        &self,
        _folder: &Path,
        _tell: &dyn Fn(u64, u64),
        _stop: &AtomicBool,
    ) -> std::result::Result<(), String> {
        self.fetched.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn remove(&self, _folder: &Path) -> io::Result<()> {
        let is_gone = |user: &Weak<dyn Core>| user.upgrade().is_none();
        assert!(self.user.lock().unwrap().as_ref().is_none_or(is_gone), "NVIDIA's code would crash");
        self.removed.fetch_add(1, Ordering::Relaxed);
        Err(io::ErrorKind::PermissionDenied.into())
    }
    fn has_runtime(&self) -> bool {
        !self.no_runtime.load(Ordering::Relaxed)
    }
}

#[test]
fn without_the_runtime_of_microsoft_no_core_hears_of_them() {
    on_hidden_desktop(|| {
        let mut app = without_parts(&["C:/film.mkv"]);
        until(&mut app, |app| app.film_ready);
        let parts = Arc::new(InUse { no_runtime: true.into(), ..InUse::default() });
        app.parts.supplier = parts.clone();
        app.look_for_parts();
        assert_ne!(app.parts.usable(), app.parts.folder);
        let first = core(&app);
        press(&mut app, "S");
        assert!(app.click_on("使う"));
        work(&mut app, 20);
        assert!(Arc::ptr_eq(&core(&app), &first), "nothing has changed");
        drop(first);

        parts.no_runtime.store(false, Ordering::Relaxed);
        assert!(app.click_on("使う"));
        until(&mut app, works);
        assert_eq!(app.ui.toast_text(), "NVIDIAの部品が入りました");
    });
}

#[test]
fn what_is_in_use_goes_at_the_next_start() {
    on_hidden_desktop(|| {
        let folder = Folder::new("unwanted");
        let settings = Some(folder.0.join("settings.txt"));
        let orders = || Orders {
            places: vec![place("C:/film.mkv")],
            pretend: Some(Pretence::NoParts),
            settings: settings.clone(),
            ..Orders::default()
        };
        let mut app = started(orders());
        until(&mut app, |app| app.film_ready);
        let user = Mutex::new(Some(Arc::downgrade(&core(&app))));
        app.parts.supplier = Arc::new(InUse { user, ..InUse::default() });
        app.look_for_parts();
        assert_eq!(app.parts.usable(), app.parts.folder);
        press(&mut app, "Ctrl+,");
        until(&mut app, |app| app.settings_window.is_some());
        for word in ["映像", "消す…", "消す"] {
            assert!(app.click_on(word), "{word}");
        }
        until(&mut app, |app| app.ui.toast_text().contains("次に開いた時"));
        assert_eq!(app.parts.usable(), app.parts.folder);
        until(&mut app, works);
        app.close();
        until(&mut app, has_ended);

        let kept = Settings::load(settings.as_deref().unwrap());
        assert!(kept.choices.is(Setting::PartsUnwanted));
        let mut again = opened(kept, orders(), Arc::default());
        assert!(!again.ui.choices().is(Setting::PartsUnwanted), "now they are gone");
        until(&mut again, |app| app.film_ready);
        assert_eq!(core(&again).snapshot().smooth, Stage::Unavailable);
    });
}

#[test]
fn those_that_belong_to_the_program_stay_whatever_was_wished() {
    on_hidden_desktop(|| {
        let mut app = without_parts(&["C:/film.mkv"]);
        until(&mut app, |app| app.film_ready);
        let parts = Arc::new(InUse::default());
        (app.parts.supplier, app.parts.removable) = (parts.clone(), false);
        // Yesterday the viewer had others, which were in use.
        app.tell(Event::Parts(PartsEvent::Removed { at_once: false }));
        assert!(app.ui.choices().is(Setting::PartsUnwanted));
        let first = core(&app);
        app.finish_removal();
        app.perform(Effect::RemoveParts);
        work(&mut app, 20);
        assert_eq!(parts.removed.load(Ordering::Relaxed), 0);
        assert!(Arc::ptr_eq(&core(&app), &first), "the film goes on");
        assert!(app.ui.choices().is(Setting::PartsUnwanted), "the others still have to go");
    });
}

#[test]
fn a_script_leaves_the_real_ones_alone() {
    on_hidden_desktop(|| {
        let mut settings = Settings::default();
        settings.choices.set(Setting::PartsUnwanted, 1);
        let mut app = opened(settings, Orders::default(), Arc::default());
        assert!(app.parts.are_there(), "also when the settings say that they shall go");
        let parts = Arc::new(InUse::default());
        app.parts.supplier = parts.clone();
        app.perform(Effect::FetchParts);
        app.perform(Effect::RemoveParts);
        work(&mut app, 20);
        assert_eq!([&parts.fetched, &parts.removed].map(|count| count.load(Ordering::Relaxed)), [0, 0]);
    });
}
