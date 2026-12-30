// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the program asks Windows about films and the files beside them. All of it goes through here, because a question
//! about a file on another computer is more than a question (see [`crate::elsewhere`]), and tests have to see that nobody
//! asks one too early.

use std::fs::Metadata;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// Whether Windows is asked about this file.
#[cfg(not(test))]
pub fn may_ask(_file: &Path) -> bool {
    true
}

/// Tests have no other computers. What somebody wants to know about files there is noted, and nobody finds them.
#[cfg(test)]
pub fn may_ask(file: &Path) -> bool {
    let is_here = crate::elsewhere::server_of(file).is_none();
    if !is_here {
        tests::ASKED.lock().unwrap().push(file.into());
    }
    is_here
}

pub fn about(file: &Path) -> Result<Metadata> {
    if may_ask(file) { std::fs::metadata(file) } else { Err(Error::from(ErrorKind::NotFound)) }
}

pub fn exists(file: &Path) -> bool {
    about(file).is_ok()
}

pub fn read(file: &Path) -> Result<Vec<u8>> {
    if may_ask(file) { std::fs::read(file) } else { Err(Error::from(ErrorKind::NotFound)) }
}

/// What lies in a folder. Nothing when it cannot be opened.
pub fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries =
        Some(folder).filter(|folder| may_ask(folder)).and_then(|folder| std::fs::read_dir(folder).ok());
    entries.into_iter().flatten().flatten().map(|entry| entry.path()).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    pub(super) static ASKED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    /// About which files on this computer somebody has asked. Tests run side by side, so each has a computer of its own.
    pub fn asked(server: &str) -> Vec<PathBuf> {
        let is_there = |file: &&PathBuf| crate::elsewhere::server_of(file).as_deref() == Some(server);
        ASKED.lock().unwrap().iter().filter(is_there).cloned().collect()
    }

    #[test]
    fn a_question_about_another_computer_is_noted_and_not_asked() {
        let file = Path::new(r"\\noted.example\films\a.mkv");
        assert!(!exists(file) && read(file).is_err() && files_in(file.parent().unwrap()).is_empty());
        assert_eq!(asked("noted.example"), [file, file, file.parent().unwrap()]);
        assert!(exists(&std::env::temp_dir()) && asked("other.example").is_empty());
    }
}
