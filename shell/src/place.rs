// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Where a film is: in a file, or at an address.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    File(PathBuf),
    Web(String),
}

impl Place {
    /// What the viewer or a file has written down. `None` when it is empty.
    pub fn read(text: &str) -> Option<Place> {
        let text = text.trim();
        match text.split_once("://") {
            _ if text.is_empty() => None,
            // A letter alone is a drive, and `file:` is an address for something on this PC.
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("file") => {
                Some(Place::File(rest.trim_start_matches('/').replace('/', "\\").into()))
            }
            Some((scheme, _)) if scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric()) => {
                Some(Place::Web(text.into()))
            }
            _ => Some(Place::File(text.into())),
        }
    }

    pub fn file(&self) -> Option<&Path> {
        match self {
            Place::File(path) => Some(path),
            Place::Web(_) => None,
        }
    }

    /// As the core and the settings file want it.
    pub fn text(&self) -> String {
        match self {
            Place::File(path) => path.to_string_lossy().into_owned(),
            Place::Web(address) => address.clone(),
        }
    }

    /// The name of the file, or the part of an address that says most.
    pub fn name(&self) -> String {
        match self {
            Place::File(path) => name_of(path),
            Place::Web(address) => {
                let (_, rest) = address.split_once("://").unwrap_or(("", address));
                let path = rest.split(['?', '#']).next().unwrap_or(rest).trim_end_matches('/');
                let last = path.rsplit('/').next().unwrap_or(path);
                let query = || address.split_once('?').map_or(path, |_| rest);
                // `watch?v=...`: without what is asked for, the name says nothing.
                if last.contains('.') || !address.contains('?') { last.into() } else { query().into() }
            }
        }
    }

    /// The name without the extension of a file.
    pub fn title(&self) -> String {
        match self {
            Place::File(path) => {
                path.file_stem().map_or_else(|| name_of(path), |stem| stem.to_string_lossy().into_owned())
            }
            Place::Web(_) => self.name(),
        }
    }

    /// The same for every way to write the same film. Windows does not care about capital letters in file names.
    pub fn key(&self) -> String {
        match self {
            Place::File(path) => path.to_string_lossy().to_lowercase(),
            Place::Web(address) => address.clone(),
        }
    }

    pub fn same(&self, other: &Place) -> bool {
        self.key() == other.key()
    }
}

impl From<PathBuf> for Place {
    fn from(path: PathBuf) -> Place {
        Place::File(path)
    }
}

pub fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_addresses_are_told_apart() {
        let file = |text: &str| Some(Place::File(text.into()));
        assert_eq!(Place::read(r"C:\動画\夏.mkv"), file(r"C:\動画\夏.mkv"));
        assert_eq!(Place::read(r"\\nas\a b.mp4"), file(r"\\nas\a b.mp4"));
        assert_eq!(Place::read("file:///C:/a/b.mp4"), file(r"C:\a\b.mp4"));
        assert_eq!(
            Place::read(" https://example.org/a.mp4 "),
            Some(Place::Web("https://example.org/a.mp4".into()))
        );
        assert_eq!(Place::read("  "), None);
    }

    #[test]
    fn names_say_what_it_is() {
        let name = |text: &str| Place::read(text).unwrap().name();
        assert_eq!(name(r"C:\動画\夏 1.mkv"), "夏 1.mkv");
        assert_eq!(name("https://example.org/films/a.mp4?token=1"), "a.mp4");
        assert_eq!(name("https://www.youtube.com/watch?v=abc"), "www.youtube.com/watch?v=abc");
        assert_eq!(Place::read(r"C:\夏.祭り.mkv").unwrap().title(), "夏.祭り");
    }

    #[test]
    fn capital_letters_make_no_other_file() {
        let place = |text: &str| Place::read(text).unwrap();
        assert!(place(r"C:\A.MKV").same(&place(r"c:\a.mkv")));
        assert!(!place("https://a.org/A").same(&place("https://a.org/a")));
    }
}
