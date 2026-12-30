// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The program itself: what it is called, what was delivered with it, and where it keeps things.

use crate::dialog;
pub use koma_kit::{HOME, NAME};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::UI::Shell::FOLDERID_Profile;

/// What the program was called first.
const BEFORE: &str = "KOMA";
/// What is worth taking along from there. The favourites and the history are in the settings.
const KEPT: [&str; 2] = ["settings.txt", "playlist.m3u8"];

/// The file that was started.
static FILE: LazyLock<PathBuf> = LazyLock::new(|| std::env::current_exe().unwrap_or_default());

/// What that file is called, for sentences that say where something belongs. Tests are started from a file with a name
/// that nobody ever sees.
pub fn file_name() -> String {
    let started = FILE.file_name().filter(|_| !cfg!(test));
    started.map_or_else(|| format!("{NAME}.exe"), |name| name.to_string_lossy().into_owned())
}

pub fn folder() -> &'static Path {
    FILE.parent().unwrap_or(Path::new("."))
}

/// Something that was delivered with the program.
pub fn part(name: &str) -> PathBuf {
    part_in(folder(), name)
}

/// The folder with the texts of all licences.
pub fn licenses() -> PathBuf {
    folder().join("LICENSES")
}

/// Whoever gets the program finds its libraries in `bin`. Where it is made they lie beside it.
fn part_in(folder: &Path, name: &str) -> PathBuf {
    let in_bin = folder.join("bin").join(name);
    if in_bin.exists() { in_bin } else { folder.join(name) }
}

/// The folder with NVIDIA's libraries: one beside the core, as where the program is made, or that into which the viewer
/// has them fetched.
pub fn nvidia() -> PathBuf {
    let beside = delivered_nvidia();
    if beside.is_dir() { beside } else { koma_kit::parts::folder() }
}

fn delivered_nvidia() -> PathBuf {
    part("koma_core.dll").with_file_name("nvidia")
}

/// Whether this folder with NVIDIA's libraries belongs to the program.
pub fn is_delivered(nvidia: &Path) -> bool {
    nvidia == delivered_nvidia()
}

/// NVIDIA's driver makes code for the card when it is used the first time, and keeps it in the folder that these name. The
/// core takes them over, and the export inherits them. To be called before there is a second thread.
pub fn keep_gpu_code() {
    const FOLDER: &str = "CUDA_CACHE_PATH";
    if std::env::var_os(FOLDER).is_none() {
        let folder = store().join("gpu-code");
        let _ = std::fs::create_dir_all(&folder);
        unsafe {
            std::env::set_var(FOLDER, folder);
            std::env::set_var("CUDA_CACHE_MAXSIZE", "268435456");
        }
    }
}

fn below(variable: &str) -> PathBuf {
    std::env::var_os(variable).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// What the viewer wants to keep: settings, the last list, and the log.
pub fn memory() -> PathBuf {
    below("APPDATA").join(NAME)
}

/// Whoever has used the program under its first name keeps what it has remembered. That happens once, because the new
/// folder is there afterwards, and the old one stays as it is. To be called before anything is read or written there.
pub fn take_over() -> io::Result<bool> {
    take_over_from(&below("APPDATA").join(BEFORE), &memory())
}

/// Everything is put together beside its place and gets there in one step. So of several programs that start at the same
/// moment one is the first, and none of them ever sees half of it.
fn take_over_from(old: &Path, new: &Path) -> io::Result<bool> {
    static ATTEMPTS: AtomicU32 = AtomicU32::new(0);
    if new.exists() || !old.is_dir() {
        return Ok(false);
    }
    let attempt = ATTEMPTS.fetch_add(1, Ordering::Relaxed);
    let making = new.with_file_name(format!("{NAME}.{}-{attempt}.tmp", std::process::id()));
    let copy = |name: &&str| match std::fs::copy(old.join(name), making.join(name)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done.map(|_| ()),
    };
    let made = std::fs::create_dir_all(&making)
        .and_then(|()| KEPT.iter().try_for_each(copy))
        .and_then(|()| std::fs::rename(&making, new));
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&making);
        if new.exists() {
            return Ok(false);
        }
    }
    made.map(|()| true)
}

/// The folder of the person at this PC: where Windows has it, and where programs are told that it is.
pub fn profiles() -> Vec<PathBuf> {
    [dialog::known_folder(&FOLDERID_Profile), std::env::home_dir()].into_iter().flatten().collect()
}

/// What can be made or fetched again.
pub fn store() -> PathBuf {
    below("LOCALAPPDATA").join(NAME)
}

/// The name of the log file.
pub fn log_name() -> String {
    format!("{NAME}.log")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder like `%APPDATA%`. It is gone after the test.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Home {
            let folder = std::env::temp_dir().join(format!("koma-home-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Home(folder)
        }

        /// What the first version has left there.
        fn with_the_old(name: &str) -> Home {
            let home = Home::new(name);
            std::fs::create_dir(home.old()).unwrap();
            for (file, text) in
                [("settings.txt", "volume 31\n"), ("playlist.m3u8", "a.mkv\n"), ("koma.log", "x")]
            {
                std::fs::write(home.old().join(file), text).unwrap();
            }
            home
        }

        fn old(&self) -> PathBuf {
            self.0.join("KOMA")
        }

        fn new_one(&self) -> PathBuf {
            self.0.join("new name")
        }

        fn take_over(&self) -> bool {
            take_over_from(&self.old(), &self.new_one()).unwrap()
        }

        fn names(folder: &Path) -> Vec<String> {
            let entries = std::fs::read_dir(folder).unwrap().flatten();
            let mut names: Vec<String> =
                entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_was_kept_under_the_old_name_comes_along_once() {
        let home = Home::with_the_old("once");
        assert!(home.take_over());
        assert_eq!(
            Home::names(&home.new_one()),
            ["playlist.m3u8", "settings.txt"],
            "the log is not worth it"
        );
        assert_eq!(std::fs::read_to_string(home.new_one().join("settings.txt")).unwrap(), "volume 31\n");
        assert_eq!(
            Home::names(&home.old()),
            ["koma.log", "playlist.m3u8", "settings.txt"],
            "nothing is moved"
        );
        std::fs::write(home.new_one().join("settings.txt"), "volume 50\n").unwrap();
        assert!(!home.take_over(), "from then on the new one counts");
        assert_eq!(std::fs::read_to_string(home.new_one().join("settings.txt")).unwrap(), "volume 50\n");
        assert_eq!(Home::names(&home.0).len(), 2, "nothing is left behind");
    }

    #[test]
    fn whoever_has_nothing_old_begins_with_nothing() {
        let home = Home::new("nothing");
        assert!(!home.take_over() && !home.new_one().exists());
        std::fs::create_dir(home.old()).unwrap();
        std::fs::write(home.old().join("settings.txt"), "").unwrap();
        assert!(home.take_over(), "a list is not there, and that is no fault");
    }

    #[test]
    fn several_programs_at_once_do_not_disturb_it() {
        for round in 0..20 {
            let home = Home::with_the_old(&format!("many-{round}"));
            let begin = std::sync::Barrier::new(8);
            let firsts = std::thread::scope(|scope| {
                let start = || {
                    begin.wait();
                    let is_first = home.take_over();
                    // Whoever comes back from it finds all of it, whoever has made it.
                    assert_eq!(Home::names(&home.new_one()), ["playlist.m3u8", "settings.txt"]);
                    is_first
                };
                let threads = [(); 8].map(|()| scope.spawn(start));
                threads.into_iter().map(|thread| thread.join().unwrap()).filter(|first| *first).count()
            });
            assert_eq!(firsts, 1);
            assert_eq!(Home::names(&home.0), ["KOMA", "new name"]);
        }
    }

    #[test]
    fn what_was_delivered_lies_in_bin_or_beside_the_program() {
        let folder = std::env::temp_dir().join(format!("koma-program-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        std::fs::write(folder.join("both.dll"), "").unwrap();
        assert_eq!(part_in(&folder, "both.dll"), folder.join("both.dll"));
        std::fs::write(folder.join("bin/both.dll"), "").unwrap();
        assert_eq!(part_in(&folder, "both.dll"), folder.join("bin").join("both.dll"));
        assert_eq!(part_in(&folder, "neither.dll"), folder.join("neither.dll"), "where a message can look");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
