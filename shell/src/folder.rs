// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Which files are films, and which come before and after one another: the order Explorer shows names in.

use crate::disk;
use std::cmp::Ordering;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::HSTRING;

pub const VIDEOS: [&str; 24] = [
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "ts", "m2ts", "mts", "mpg", "mpeg", "m2v", "vob", "wmv",
    "asf", "flv", "f4v", "3gp", "3g2", "ogv", "mxf", "y4m", "divx", "rmvb",
];
pub const SOUNDS: [&str; 18] = [
    "mp3", "flac", "m4a", "aac", "ogg", "opus", "oga", "wav", "wma", "ac3", "eac3", "dts", "mka", "ape",
    "wv", "tta", "aif", "aiff",
];
/// Sound that joins a film with the same name.
const DUBS: [&str; 9] = ["mka", "m4a", "aac", "ac3", "flac", "wav", "mp3", "opus", "ogg"];

fn is_one_of(path: &Path, extensions: &[&str]) -> bool {
    let extension = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    extension.is_some_and(|e| extensions.contains(&e.as_str()))
}

pub fn is_video(path: &Path) -> bool {
    is_one_of(path, &VIDEOS)
}

pub fn is_sound(path: &Path) -> bool {
    is_one_of(path, &SOUNDS)
}

/// Extensions for a file dialog: `*.mp4;*.mkv;...`
pub fn pattern(extensions: &[&str]) -> String {
    extensions.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
}

/// A name as Explorer sorts it: digits count as numbers, letter case does not matter.
#[derive(Debug)]
pub struct AsInExplorer(HSTRING);

impl AsInExplorer {
    pub fn new(name: impl AsRef<OsStr>) -> AsInExplorer {
        AsInExplorer(name.as_ref().into())
    }
}

impl Ord for AsInExplorer {
    fn cmp(&self, other: &AsInExplorer) -> Ordering {
        unsafe { StrCmpLogicalW(&self.0, &other.0) }.cmp(&0)
    }
}

impl PartialOrd for AsInExplorer {
    fn partial_cmp(&self, other: &AsInExplorer) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Eq for AsInExplorer {}

impl PartialEq for AsInExplorer {
    fn eq(&self, other: &AsInExplorer) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

fn files_in(folder: &Path, wanted: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut files = disk::files_in(folder);
    files.retain(|path| wanted(path));
    files.sort_by_cached_key(|file| AsInExplorer::new(file));
    files
}

/// The films of a folder. One without any is an album.
pub fn films_in(folder: &Path) -> Vec<PathBuf> {
    let videos = files_in(folder, is_video);
    if videos.is_empty() { files_in(folder, is_sound) } else { videos }
}

/// The films of the folder of `current`, and where that one stands among them or would stand. A song has songs beside
/// it, and a video videos.
fn around(current: &Path) -> Option<(Vec<PathBuf>, usize, bool)> {
    let films = files_in(current.parent()?, if is_sound(current) { is_sound } else { is_video });
    let current = AsInExplorer::new(current);
    let at = films.partition_point(|film| AsInExplorer::new(film) < current);
    let is_there = films.get(at).is_some_and(|film| AsInExplorer::new(film) == current);
    Some((films, at, is_there))
}

/// The film `offset` places after `current` in its folder. The file itself need not exist any more.
pub fn neighbour(current: &Path, offset: isize) -> Option<PathBuf> {
    let (films, at, is_there) = around(current)?;
    let step = if offset > 0 && !is_there { offset - 1 } else { offset };
    films.get(at.checked_add_signed(step)?).cloned()
}

/// Whether the folder has films before and after this one.
pub fn has_neighbours(current: &Path) -> (bool, bool) {
    around(current)
        .map_or((false, false), |(films, at, is_there)| (at > 0, at + (is_there as usize) < films.len()))
}

/// Sound files with the name of a video, or with a language added to it.
pub fn dubs_beside(video: &Path) -> Vec<PathBuf> {
    let (Some(folder), Some(stem), true) = (video.parent(), video.file_stem(), is_video(video)) else {
        return Vec::new();
    };
    let stem = stem.to_string_lossy().to_lowercase();
    files_in(folder, |path| {
        let name = path.file_stem().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
        let rest = name.strip_prefix(&stem);
        is_one_of(path, &DUBS) && rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    })
}

/// What was dropped, ready to play in order: files as Explorer sorts them, folders with their films.
pub fn play_order(dropped: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut dropped = dropped;
    dropped.sort_by_cached_key(|path| AsInExplorer::new(path));
    let is_folder = |path: &Path| disk::about(path).is_ok_and(|about| about.is_dir());
    dropped.into_iter().flat_map(|path| if is_folder(&path) { films_in(&path) } else { vec![path] }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn with(names: &[&str]) -> Folder {
            use std::sync::atomic::{AtomicU32, Ordering};
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let folder = std::env::temp_dir().join(format!("koma-folder-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            for name in names {
                std::fs::write(folder.join(name), "").unwrap();
            }
            Folder(folder)
        }

        fn neighbour(&self, name: &str, offset: isize) -> Option<String> {
            super::neighbour(&self.0.join(name), offset).map(|p| name_of(&p))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn name_of(path: &Path) -> String {
        path.file_name().unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn numbers_sort_by_value_and_other_files_are_left_out() {
        let folder =
            Folder::with(&["第10話.mp4", "第2話.mkv", "Bonus.mov", "bonus 2.MP4", "第2話.srt", "cover.jpg"]);
        let names: Vec<_> = films_in(&folder.0).iter().map(|p| name_of(p)).collect();
        // Explorer compares whole names, and a space comes before the dot of the extension.
        assert_eq!(names, ["bonus 2.MP4", "Bonus.mov", "第2話.mkv", "第10話.mp4"]);
    }

    #[test]
    fn previous_and_next_stop_at_the_ends() {
        let folder = Folder::with(&["1.mp4", "2.mp4", "10.mp4"]);
        assert_eq!(folder.neighbour("2.mp4", 1).as_deref(), Some("10.mp4"));
        assert_eq!(folder.neighbour("2.mp4", -1).as_deref(), Some("1.mp4"));
        assert_eq!(folder.neighbour("10.mp4", 1), None);
        assert_eq!(folder.neighbour("1.mp4", -1), None);
    }

    #[test]
    fn whether_there_is_anything_before_and_after() {
        let folder = Folder::with(&["1.mp4", "3.mp4", "song.mp3"]);
        let around = |name: &str| has_neighbours(&folder.0.join(name));
        assert_eq!([around("1.mp4"), around("3.mp4")], [(false, true), (true, false)]);
        assert_eq!([around("2.mp4"), around("9.mp4")], [(true, true), (true, false)], "not there any more");
        assert_eq!(around("song.mp3"), (false, false), "a song has no videos beside it");
    }

    #[test]
    fn a_folder_without_videos_is_an_album() {
        let album = Folder::with(&["02 b.flac", "01 a.flac", "cover.jpg"]);
        let names: Vec<_> = films_in(&album.0).iter().map(|p| name_of(p)).collect();
        assert_eq!(names, ["01 a.flac", "02 b.flac"]);
        assert_eq!(album.neighbour("01 a.flac", 1).as_deref(), Some("02 b.flac"));
        let mixed = Folder::with(&["a.mkv", "a.mka", "b.mp3"]);
        assert_eq!(films_in(&mixed.0).len(), 1);
    }

    #[test]
    fn sound_with_the_name_of_the_film_belongs_to_it() {
        let folder = Folder::with(&["夏.mkv", "夏.mka", "夏.en.ac3", "夏祭り.mp3", "夏.srt", "夏.mp3"]);
        let names: Vec<_> = dubs_beside(&folder.0.join("夏.mkv")).iter().map(|p| name_of(p)).collect();
        assert_eq!(names, ["夏.en.ac3", "夏.mka", "夏.mp3"]);
        assert!(dubs_beside(&folder.0.join("夏.mp3")).is_empty(), "a song is no film");
    }

    #[test]
    fn a_deleted_file_still_has_neighbours() {
        let folder = Folder::with(&["1.mp4", "3.mp4"]);
        assert_eq!(folder.neighbour("2.mp4", 1).as_deref(), Some("3.mp4"));
        assert_eq!(folder.neighbour("2.mp4", -1).as_deref(), Some("1.mp4"));
    }

    #[test]
    fn dropped_files_play_in_name_order_and_folders_open_up() {
        let folder = Folder::with(&["b2.mp4", "b10.mp4"]);
        let dropped = vec![PathBuf::from("Z:/x/c 11.mp4"), folder.0.clone(), PathBuf::from("Z:/x/c 9.mp4")];
        let names: Vec<_> = play_order(dropped).iter().map(|p| name_of(p)).collect();
        assert_eq!(names, ["b2.mp4", "b10.mp4", "c 9.mp4", "c 11.mp4"]);
    }
}
