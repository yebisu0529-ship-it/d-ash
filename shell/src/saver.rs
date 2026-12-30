// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Writing down what KOMA remembers: the settings, and beside them the list that the next session offers. Other windows
//! write the same two files. So both are one step under one lock, and what all windows together have chosen decides.

use crate::log;
use crate::settings::Settings;
use crate::ui::choices::Setting;
use crate::ui::playlist::Film;
use crate::workers::write_list;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

/// What could not be written is tried again after this time, unless something newer comes before.
const AGAIN_AFTER: Duration = Duration::from_millis(if cfg!(test) { 40 } else { 2000 });
/// The end of the program does not wait that long.
const AGAIN_AT_THE_END: Duration = Duration::from_millis(200);
const ATTEMPTS: u32 = 5;

/// What is new about the list for the next session.
#[derive(Debug, Default)]
pub enum LastList {
    #[default]
    Nothing,
    Forget,
    Keep(Vec<Film>),
}

/// What is in the file after it was written.
pub struct Saved {
    pub all: Settings,
    /// Another window has switched the history off, and this one does not know it yet.
    pub history_is_off: bool,
}

/// Writes one version after the other, on a thread of its own.
pub struct Saver {
    file: Option<PathBuf>,
    versions: Option<Sender<(Settings, LastList)>>,
    thread: Option<JoinHandle<()>>,
}

impl Saver {
    /// `loaded` is what this window has read at its start. Without a file nothing is written: a test must not touch the
    /// settings of the owner. `tell` hears what is in the file after every time it was written.
    pub fn new(file: Option<PathBuf>, loaded: Settings, tell: impl Fn(Saved) + Send + 'static) -> Saver {
        let Some(file) = file else { return Saver { file: None, versions: None, thread: None } };
        let (versions, waiting) = channel();
        let list = KeptList { file: list_beside(&file), films: Vec::new(), is_new: false };
        let writer = Writer { file: file.clone(), before: loaded, unsaved: None, list, tell };
        let thread =
            std::thread::Builder::new().name("koma settings".into()).spawn(move || writer.run(waiting));
        Saver { file: Some(file), versions: Some(versions), thread: thread.ok() }
    }

    /// Where the list of the last session lies.
    pub fn list_file(&self) -> Option<PathBuf> {
        self.file.as_deref().map(list_beside)
    }

    pub fn save(&self, settings: Settings, list: LastList) {
        if let Some(versions) = &self.versions {
            let _ = versions.send((settings, list));
        }
    }

    /// No more versions follow. The thread ends when the last one is on the disk.
    pub fn finish(&mut self) -> Option<JoinHandle<()>> {
        self.versions = None;
        self.thread.take()
    }
}

fn list_beside(settings: &Path) -> PathBuf {
    settings.with_file_name("playlist.m3u8")
}

struct Writer<T> {
    file: PathBuf,
    /// What this window has read or written last. What differs from it was changed here.
    before: Settings,
    unsaved: Option<Settings>,
    list: KeptList,
    tell: T,
}

impl<T: Fn(Saved)> Writer<T> {
    fn run(mut self, versions: Receiver<(Settings, LastList)>) {
        let mut attempts = 0;
        loop {
            let waits = self.unsaved.is_none() || attempts >= ATTEMPTS;
            let newest = if waits {
                versions.recv().map_err(RecvTimeoutError::from)
            } else {
                versions.recv_timeout(AGAIN_AFTER)
            };
            match newest {
                Ok(first) => {
                    // Every version holds everything, so of several that wait only the last one matters.
                    for (settings, list) in std::iter::once(first).chain(versions.try_iter()) {
                        self.unsaved = Some(settings);
                        self.list.take(list);
                    }
                    attempts = 0;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            // The same trouble is worth one line, not one for each attempt.
            if let Err(e) = self.write()
                && attempts == 0
            {
                log::error(&format!("settings or list were not saved: {e}"));
            }
            attempts += 1;
        }
        for _ in 0..ATTEMPTS {
            if self.unsaved.is_none() {
                return;
            }
            std::thread::sleep(AGAIN_AT_THE_END);
            let _ = self.write();
        }
    }

    /// Write down what is not saved yet. What cannot be written stays unsaved.
    fn write(&mut self) -> io::Result<()> {
        let Some(mine) = self.unsaved.take() else { return Ok(()) };
        let mut kept = Ok(());
        match mine.save(&self.before, &self.file, |all| kept = self.list.write(all)) {
            Ok(all) => {
                let is_on = |settings: &Settings| settings.choices.is(Setting::History);
                (self.tell)(Saved { history_is_off: is_on(&mine) && !is_on(&all), all });
                self.unsaved = kept.is_err().then(|| mine.clone());
                self.before = mine;
                kept
            }
            Err(e) => {
                self.unsaved = Some(mine);
                Err(e)
            }
        }
    }
}

struct KeptList {
    file: PathBuf,
    /// What is in the list of this window.
    films: Vec<Film>,
    /// The file does not say so yet.
    is_new: bool,
}

impl KeptList {
    fn take(&mut self, news: LastList) {
        self.films = match news {
            LastList::Nothing => return,
            LastList::Forget => Vec::new(),
            LastList::Keep(films) => films,
        };
        self.is_new = true;
    }

    /// `all` is what every window together has chosen, and no other window can write now.
    fn write(&mut self, all: &Settings) -> io::Result<()> {
        let is_wanted = all.choices.is(Setting::History) && all.choices.is(Setting::KeepList);
        if is_wanted && !self.is_new {
            return Ok(());
        }
        // One film alone is no list.
        if is_wanted && self.films.len() > 1 {
            match write_list(&self.file, &self.films) {
                // Too large, and it would be so every time.
                Err(e) if e.kind() == ErrorKind::InvalidInput => remove(&self.file)?,
                done => done?,
            }
        } else {
            remove(&self.file)?;
        }
        // Whoever wants lists again gets the present one.
        self.is_new = !is_wanted && !self.films.is_empty();
        Ok(())
    }
}

fn remove(file: &Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Place;
    use crate::settings::FilmTaste;
    use crate::time::SECOND;
    use crate::workers::read_list;

    /// A folder with the settings of a KOMA. It is gone after the test.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Home {
            let folder = std::env::temp_dir().join(format!("koma-saver-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Home(folder)
        }

        fn settings(&self) -> PathBuf {
            self.0.join("settings.txt")
        }

        fn load(&self) -> Settings {
            Settings::load(&self.settings())
        }

        fn window(&self) -> Saver {
            Saver::new(Some(self.settings()), self.load(), |_| {})
        }

        /// The names of the films that the next session is offered.
        fn list(&self) -> Option<Vec<String>> {
            let list = list_beside(&self.settings());
            list.exists().then(|| read_list(&list).iter().map(|film| film.place.name()).collect())
        }

        /// Nobody can write as long as a folder stands in the place of the lock.
        fn block(&self) -> PathBuf {
            let lock = self.0.join("settings.txt.lock");
            let _ = std::fs::remove_file(&lock);
            std::fs::create_dir(&lock).unwrap();
            lock
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn place(name: &str) -> Place {
        Place::File(format!("C:/{name}.mkv").into())
    }

    fn films(names: &[&str]) -> LastList {
        LastList::Keep(names.iter().map(|name| Film::new(place(name))).collect())
    }

    fn with(setting: Setting, value: i32) -> Settings {
        let mut settings = Settings::default();
        settings.choices.set(setting, value);
        settings
    }

    fn end(mut saver: Saver) {
        saver.finish().unwrap().join().unwrap();
    }

    #[test]
    fn what_another_window_has_remembered_comes_back() {
        let home = Home::new("history");
        let open = |settings: &mut Settings, name: &str, now: u64| {
            settings.remember(&place(name), 60 * SECOND, 0, FilmTaste::default(), now);
        };
        let mut other = Settings::default();
        open(&mut other, "other", 20);
        other.save(&Settings::default(), &home.settings(), |_| {}).unwrap();

        let (tell, told) = channel();
        let saver = Saver::new(Some(home.settings()), Settings::default(), move |saved| {
            tell.send(saved).unwrap();
        });
        let mut mine = Settings::default();
        open(&mut mine, "mine", 10);
        saver.save(mine, LastList::Nothing);
        let saved = told.recv().unwrap();
        let all: Vec<Place> = saved.all.files.into_iter().map(|film| film.place).collect();
        assert_eq!(all, [place("other"), place("mine")]);
        assert!(!saved.history_is_off);
        end(saver);
    }

    #[test]
    fn the_last_version_is_on_the_disk_at_the_end() {
        let home = Home::new("last");
        let saver = home.window();
        for volume in 0..=80 {
            saver.save(with(Setting::Volume, volume), LastList::Nothing);
        }
        end(saver);
        assert_eq!(home.load().choices.get(Setting::Volume), 80);
    }

    #[test]
    fn the_list_lies_beside_the_settings_until_it_is_forgotten() {
        let home = Home::new("list");
        let saver = home.window();
        saver.save(Settings::default(), films(&["a", "b"]));
        end(saver);
        assert_eq!(home.list().unwrap(), ["a.mkv", "b.mkv"]);
        let saver = home.window();
        saver.save(Settings::default(), LastList::Nothing);
        end(saver);
        assert!(home.list().is_some(), "a window without films has no say");
        for news in [LastList::Forget, films(&["alone"])] {
            let saver = home.window();
            saver.save(Settings::default(), films(&["a", "b"]));
            saver.save(Settings::default(), news);
            end(saver);
            assert_eq!(home.list(), None);
        }
    }

    #[test]
    fn what_could_not_be_written_is_not_lost() {
        let home = Home::new("again");
        let (tell, told) = channel();
        let saver = Saver::new(Some(home.settings()), home.load(), move |_| tell.send(()).unwrap());
        let lock = home.block();
        saver.save(with(Setting::Volume, 31), films(&["a", "b"]));
        std::thread::sleep(2 * AGAIN_AFTER);
        assert!(told.try_recv().is_err() && home.list().is_none());
        std::fs::remove_dir(&lock).unwrap();
        // It is tried again without being asked.
        told.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(home.load().choices.get(Setting::Volume), 31);
        assert_eq!(home.list().unwrap(), ["a.mkv", "b.mkv"]);
        // While that was open, another window has changed the volume. Nobody has touched it here since then.
        with(Setting::Volume, 55).save(&with(Setting::Volume, 31), &home.settings(), |_| {}).unwrap();
        saver.save(with(Setting::Volume, 31), LastList::Nothing);
        end(saver);
        assert_eq!(home.load().choices.get(Setting::Volume), 55);
    }

    #[test]
    fn a_change_survives_when_the_next_version_is_the_first_that_is_written() {
        let home = Home::new("next");
        let saver = home.window();
        let lock = home.block();
        saver.save(with(Setting::Volume, 31), films(&["a", "b"]));
        std::thread::sleep(AGAIN_AFTER * (ATTEMPTS + 3));
        std::fs::remove_dir(&lock).unwrap();
        saver.save(with(Setting::Volume, 31), LastList::Nothing);
        end(saver);
        assert_eq!(home.load().choices.get(Setting::Volume), 31);
        assert_eq!(home.list().unwrap(), ["a.mkv", "b.mkv"]);
    }

    #[test]
    fn the_end_of_the_program_is_no_reason_to_give_up_at_once() {
        let home = Home::new("end");
        let mut saver = home.window();
        let lock = home.block();
        saver.save(with(Setting::Volume, 31), LastList::Nothing);
        let thread = saver.finish().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        std::fs::remove_dir(&lock).unwrap();
        thread.join().unwrap();
        assert_eq!(home.load().choices.get(Setting::Volume), 31);
    }

    #[test]
    fn a_list_that_cannot_be_written_waits_and_the_settings_do_not() {
        let home = Home::new("half");
        let list = list_beside(&home.settings());
        // A folder that is not empty can neither be replaced nor removed as a file.
        std::fs::create_dir(&list).unwrap();
        std::fs::write(list.join("x"), "").unwrap();
        let (tell, told) = channel();
        let saver = Saver::new(Some(home.settings()), home.load(), move |_| tell.send(()).unwrap());
        saver.save(with(Setting::Volume, 31), films(&["a", "b"]));
        told.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(home.load().choices.get(Setting::Volume), 31);
        std::fs::remove_dir_all(&list).unwrap();
        end(saver);
        assert_eq!(home.list().unwrap(), ["a.mkv", "b.mkv"]);
    }

    #[test]
    fn a_history_that_was_switched_off_in_one_window_is_off_in_all() {
        let home = Home::new("off");
        let (tell, told) = channel();
        let saver = Saver::new(Some(home.settings()), home.load(), move |saved: Saved| {
            tell.send(saved.history_is_off).unwrap();
        });
        let mut mine = Settings::default();
        mine.remember(&place("secret"), 60 * SECOND, 0, FilmTaste::default(), 10);
        saver.save(mine.clone(), films(&["secret", "secret 2"]));
        assert!(!told.recv().unwrap());
        assert!(home.list().is_some());
        // The other window.
        with(Setting::History, 0).save(&home.load(), &home.settings(), |_| {}).unwrap();
        saver.save(mine, films(&["secret", "secret 3"]));
        assert!(told.recv().unwrap(), "this window hears of it");
        end(saver);
        assert_eq!(home.list(), None);
        assert!(!std::fs::read_to_string(home.settings()).unwrap().contains("secret"));
    }

    #[test]
    fn whoever_wants_lists_again_gets_the_present_one() {
        let home = Home::new("wanted");
        let saver = home.window();
        saver.save(with(Setting::KeepList, 0), films(&["a", "b"]));
        end(saver);
        assert_eq!(home.list(), None);
        let (tell, told) = channel();
        let saver = Saver::new(Some(home.settings()), home.load(), move |_| tell.send(()).unwrap());
        saver.save(with(Setting::KeepList, 0), films(&["a", "b"]));
        told.recv().unwrap();
        assert_eq!(home.list(), None);
        saver.save(with(Setting::KeepList, 1), LastList::Nothing);
        end(saver);
        assert_eq!(home.list().unwrap(), ["a.mkv", "b.mkv"]);
    }
}
