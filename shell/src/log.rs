// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! A small log file beside the settings. Writing happens on its own thread, so that core threads
//! and the sound thread never wait for the disk.
//!
//! No line says which film, folder, list, or address it is about. The viewer can switch the history off, and then nothing
//! may tell what somebody has watched. No line says who sits at this PC either: people attach this file to reports that
//! everybody can read, and the path of their own folder has their name in it.

use crate::program;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Storage::FileSystem::GetShortPathNameW;
use windows::core::HSTRING;

const LIMIT_BYTES: u64 = 1_000_000;

/// Stands for the folder of the person at this PC.
const PROFILE: &str = "%USERPROFILE%";

static LINES: OnceLock<Sender<String>> = OnceLock::new();

/// Start writing to `file`. Without this call, lines go nowhere.
pub fn start(file: PathBuf) {
    let (sender, lines) = channel::<String>();
    if LINES.set(sender).is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("koma log".into()).spawn(move || {
        if let Some(folder) = file.parent() {
            let _ = fs::create_dir_all(folder);
        }
        if fs::metadata(&file).is_ok_and(|m| m.len() > LIMIT_BYTES) {
            let _ = fs::rename(&file, file.with_extension("old.log"));
        }
        let Ok(mut out) = fs::OpenOptions::new().create(true).append(true).open(&file) else { return };
        let profiles: Vec<String> = program::profiles().iter().flat_map(|folder| spellings(folder)).collect();
        for line in lines {
            let _ = writeln!(out, "{}", without_profile(&line, &profiles));
        }
    });
}

/// How a line can name a folder: as it is, with the short names that Windows makes for old programs, and both of them
/// behind something else than the letter of the drive.
fn spellings(folder: &Path) -> Vec<String> {
    let mut short = [0; 1024];
    let length = unsafe { GetShortPathNameW(&HSTRING::from(folder), Some(&mut short)) } as usize;
    let short = OsString::from_wide(short.get(..length).unwrap_or_default());
    let whole = [folder.as_os_str(), &short].map(|path| path.to_string_lossy().into_owned());
    let behind_the_drive =
        whole.iter().filter_map(|path| path.split_once(":\\")).map(|(_, rest)| rest.into());
    // One name alone is that of a drive or an ordinary word.
    behind_the_drive.chain(whole.clone()).filter(|path| names(path).count() > 1).collect()
}

fn is_separator(letter: char) -> bool {
    letter == '\\' || letter == '/'
}

fn names(path: &str) -> impl Iterator<Item = &str> {
    path.split(is_separator).filter(|name| !name.is_empty())
}

fn without_profile(line: &str, profiles: &[String]) -> String {
    let mut written = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(letter) = rest.chars().next() {
        if let Some(after) = profiles.iter().find_map(|folder| behind(rest, folder)) {
            written.push_str(PROFILE);
            rest = after;
        } else {
            written.push(letter);
            rest = &rest[letter.len_utf8()..];
        }
    }
    written
}

/// What follows `folder` when `line` begins with it, in capital letters or not, with `\`, `/`, or `\\` between the names.
fn behind<'a>(line: &'a str, folder: &str) -> Option<&'a str> {
    let mut rest = line;
    for (index, name) in names(folder).enumerate() {
        if index > 0 {
            rest = rest.strip_prefix(is_separator)?.trim_start_matches(is_separator);
        }
        for wanted in name.chars() {
            let letter =
                rest.chars().next().filter(|letter| letter.to_lowercase().eq(wanted.to_lowercase()))?;
            rest = &rest[letter.len_utf8()..];
        }
    }
    Some(rest)
}

/// What another program says, without the names of the files it works on.
pub fn nameless(line: &str, files: &[&Path]) -> String {
    let mut line = line.to_string();
    for file in files {
        let whole = file.to_string_lossy();
        for part in [
            Some(whole.as_ref()),
            Some(&whole.replace('\\', "/")),
            file.file_name().and_then(|name| name.to_str()),
        ]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        {
            line = line.replace(part, "…");
        }
    }
    line
}

fn write(level: &str, line: &str) {
    if let Some(lines) = LINES.get() {
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = lines.send(format!("{seconds} {level} {line}"));
    }
}

pub fn error(line: &str) {
    write("error", line);
}

pub fn warn(line: &str) {
    write("warn ", line);
}

pub fn info(line: &str) {
    write("info ", line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_reads_the_log_does_not_learn_who_sits_at_the_pc() {
        let profiles = ["C:\\Users\\山田 Taro", "Users\\山田 Taro", "C:\\Users\\TARO~1", "Users\\TARO~1"];
        let profiles = profiles.map(String::from);
        for (line, written) in [
            (
                r"C:\Users\山田 Taro\AppData\Local\D-ash\nvidia\a.dll",
                r"%USERPROFILE%\AppData\Local\D-ash\nvidia\a.dll",
            ),
            ("two: c:/users/山田 taro/a, C:\\USERS\\山田 TARO", "two: %USERPROFILE%/a, %USERPROFILE%"),
            (r#"cannot open "C:\\Users\\taro~1\\a.dll""#, r#"cannot open "%USERPROFILE%\\a.dll""#),
            (r"\\?\C:\Users\TARO~1\a.dll", r"\\?\%USERPROFILE%\a.dll"),
            (
                r"\Device\HarddiskVolume3\Users\山田 Taro\a.dll",
                r"\Device\HarddiskVolume3\%USERPROFILE%\a.dll",
            ),
            (r"C:\Users\Public\a.dll and D:\山田", r"C:\Users\Public\a.dll and D:\山田"),
            ("Users", "Users"),
            ("", ""),
        ] {
            assert_eq!(without_profile(line, &profiles), written);
        }
        assert_eq!(without_profile(r"\\pc\home\Taro\a", &[r"\\pc\home\Taro".into()]), r"\\%USERPROFILE%\a");
    }

    #[test]
    fn a_folder_is_known_by_its_short_name_and_behind_any_drive() {
        let folder = std::env::temp_dir().join(format!("koma log of somebody {}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let known = spellings(&folder);
        let _ = fs::remove_dir_all(&folder);
        let whole = folder.to_str().unwrap();
        assert!(
            known.iter().any(|path| path == whole) && known.iter().any(|path| path == &whole[3..]),
            "{known:?}"
        );
        // A drive can do without short names.
        assert!(
            known.len() == 2 || known.iter().filter(|path| path.contains("KOMALO~")).count() == 2,
            "{known:?}"
        );
        assert_eq!(spellings(Path::new("C:\\")), [""; 0], "that is everybody's");
    }
}
