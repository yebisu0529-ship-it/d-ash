// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! "Open with": what Windows has to know so that it offers the player for files with certain extensions. Which program is
//! the usual one is decided by the viewer alone, in the settings of Windows.
//!
//! | Below the root | What it is for |
//! |---|---|
//! | `Software\Classes\<name>.Video`, `<name>.Sound` | how files are opened, and under which name the player is offered |
//! | `Software\Classes\.mkv\OpenWithProgids` | the menu "Open with" of such files |
//! | `Software\<name>\Capabilities` | its page in the settings of Windows |
//! | `Software\RegisteredApplications` | that there is such a page |
//! | `Software\<name>`, value `Made` | the keys that were not there before, for [`unregister`] |

use crate::com::with_com;
use crate::{NAME, places};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{
    E_INVALIDARG, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_MULTI_SZ, REG_OPTION_NON_VOLATILE,
    REG_ROUTINE_FLAGS, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteKeyExW, RegDeleteValueW, RegEnumValueW, RegGetValueW, RegOpenKeyExW,
    RegQueryInfoKeyW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Error, HSTRING, PWSTR, Result as WinResult, w};

const VIDEO: &str = concat!(name!(), ".Video");
const SOUND: &str = concat!(name!(), ".Sound");
const CLASSES: &str = r"Software\Classes";
const OWN: &str = concat!(r"Software\", name!());
const CAPABILITIES: &str = concat!(r"Software\", name!(), r"\Capabilities");
const EXTENSIONS: &str = concat!(r"Software\", name!(), r"\Capabilities\FileAssociations");
const APPLICATIONS: &str = r"Software\RegisteredApplications";
const MADE: &str = "Made";

/// Offer `program` for files with these extensions, `mkv` or `.mkv`. What was registered before is replaced. After a
/// failure nothing is registered.
pub fn register(root: HKEY, program: &Path, videos: &[&str], sounds: &[&str]) -> Result<(), String> {
    let done = remove(root).and_then(|()| {
        let written = write(root, program, videos, sounds);
        written.inspect_err(|_| remove(root).unwrap_or_default())
    });
    tell_explorer(root);
    done.map_err(|e| format!("{NAME} could not be registered: {e}"))
}

/// Take back exactly what [`register`] has written. Fine when there is nothing.
pub fn unregister(root: HKEY) -> Result<(), String> {
    let done = remove(root);
    tell_explorer(root);
    done.map_err(|e| format!("{NAME} is still registered: {e}"))
}

/// The program that Windows offers under this name.
pub fn registered(root: HKEY) -> Option<PathBuf> {
    let command = Key::open(root, &format!(r"{CLASSES}\{VIDEO}\shell\open\command")).ok()??.text("")?;
    let (program, _) = command.strip_prefix('"')?.split_once('"')?;
    Some(program.into())
}

/// The page of the Windows settings where the viewer can make the player the usual program.
pub fn open_windows_settings() {
    let page = settings_page(build_of_windows());
    with_com(COINIT_APARTMENTTHREADED, || unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(page), None, None, SW_SHOWNORMAL)
    });
}

/// Windows 11 knows an address for the page of a single program. Nobody says what Windows 10 makes of it, so that shows the
/// page with all programs.
fn settings_page(build: Option<u32>) -> String {
    let all = "ms-settings:defaultapps";
    match build {
        Some(22_000..) => format!("{all}?registeredAppUser={}", places::percent_encoded(NAME)),
        _ => all.into(),
    }
}

fn build_of_windows() -> Option<u32> {
    let (key, name) = (w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"), w!("CurrentBuildNumber"));
    let mut units = [0u16; 16];
    let (start, mut bytes) = (Some(units.as_mut_ptr() as *mut _), size_of_val(&units) as u32);
    let read =
        unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, None, start, Some(&mut bytes)) };
    read.ok().ok()?;
    String::from_utf16_lossy(&units).trim_end_matches('\0').parse().ok()
}

/// Explorer keeps icons and menus until it hears of a change. It has nothing to do with the keys of a test.
fn tell_explorer(root: HKEY) {
    if root == HKEY_CURRENT_USER {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

/// A value: the key it is in, its name, and what it says.
type Value = (String, String, String);

/// Everything there is to write. The command that [`registered`] looks for comes last, when all the rest is there.
fn values(program: &str, videos: &[&str], sounds: &[&str]) -> Vec<Value> {
    let value = |key: &str, name: &str, text: &str| (key.to_string(), name.to_string(), text.to_string());
    let mut values = vec![
        value(CAPABILITIES, "ApplicationName", NAME),
        value(CAPABILITIES, "ApplicationDescription", NAME),
    ];
    let kinds = [(videos, VIDEO), (sounds, SOUND)];
    let mut known = BTreeSet::new();
    for (extension, kind) in
        kinds.iter().flat_map(|(names, kind)| names.iter().map(move |name| (name, *kind)))
    {
        let extension = format!(".{}", extension.trim_start_matches('.').to_lowercase());
        if known.insert(extension.clone()) {
            values.push(value(EXTENSIONS, &extension, kind));
            values.push(value(&format!(r"{CLASSES}\{extension}\OpenWithProgids"), kind, ""));
        }
    }
    values.push(value(APPLICATIONS, NAME, CAPABILITIES));
    for kind in [SOUND, VIDEO] {
        let class = format!(r"{CLASSES}\{kind}");
        values.push(value(&format!(r"{class}\Application"), "ApplicationName", NAME));
        // Without this, Explorer opens nothing at all when more than 15 files are selected.
        values.push(value(&format!(r"{class}\shell\open"), "MultiSelectModel", "Player"));
        values.push(value(&format!(r"{class}\shell\open\command"), "", &format!("\"{program}\" \"%1\"")));
    }
    values
}

/// The path as Explorer writes it.
fn usual(path: &str) -> String {
    match path.strip_prefix(r"\\?\") {
        Some(path) => match path.strip_prefix(r"UNC\") {
            Some(server) => format!(r"\\{server}"),
            None => path.into(),
        },
        None => path.into(),
    }
}

fn write(root: HKEY, program: &Path, videos: &[&str], sounds: &[&str]) -> WinResult<()> {
    let program = program.to_str().filter(|_| program.is_absolute()).map(usual);
    let program =
        program.ok_or_else(|| Error::new(E_INVALIDARG, "the whole path of the program is needed"))?;
    if videos.iter().chain(sounds).any(|name| name.trim_start_matches('.').is_empty() || name.contains('\\'))
    {
        return Err(Error::new(E_INVALIDARG, "not an extension"));
    }
    let values = values(&program, videos, sounds);
    note_missing_keys(root, &values)?;
    put(root, &values)
}

/// Before anything is made, so that all of it can be found again, wherever this ends.
fn note_missing_keys(root: HKEY, values: &[Value]) -> WinResult<()> {
    let mut missing = BTreeSet::new();
    for path in values.iter().map(|(key, _, _)| key.as_str()).chain([OWN]) {
        let ends = path.match_indices('\\').map(|(at, _)| at).chain([path.len()]);
        for part in ends.map(|end| &path[..end]) {
            if !missing.contains(part) && Key::open(root, part)?.is_none() {
                missing.insert(part.to_string());
            }
        }
    }
    let list: String = missing.iter().map(|key| format!("{key}\0")).collect();
    Key::create(root, OWN)?.set(MADE, REG_MULTI_SZ, &list)
}

fn put(root: HKEY, values: &[Value]) -> WinResult<()> {
    values.iter().try_for_each(|(key, name, text)| Key::create(root, key)?.set(name, REG_SZ, text))
}

/// Goes on after a failure, and reports the first one.
fn remove(root: HKEY) -> WinResult<()> {
    let mut result = Ok(());
    let mut note = |done: WinResult<()>| {
        if result.is_ok() {
            result = done;
        }
    };
    // Nothing is registered without this list, and then whatever has these names belongs to somebody else.
    let Some(own) = Key::open(root, OWN)? else { return Ok(()) };
    let Some(made) = own.list(MADE) else { return Ok(()) };
    if let Some(extensions) = Key::open(root, EXTENSIONS)? {
        for extension in extensions.names() {
            let key = Key::open(root, &format!(r"{CLASSES}\{extension}\OpenWithProgids"));
            note(key.and_then(|key| key.map_or(Ok(()), |key| key.forget(VIDEO).and(key.forget(SOUND)))));
            note(extensions.forget(&extension));
        }
    }
    for (path, name, text) in values("", &[], &[]) {
        let key = Key::open(root, &path);
        note(key.and_then(|key| match key {
            // Another program can have the same name there by now.
            Some(key) if path != APPLICATIONS || key.text(&name).as_ref() == Some(&text) => key.forget(&name),
            _ => Ok(()),
        }));
    }
    // The inner ones first, and the one with the list after all others. What somebody else has put something into stays.
    let (around_list, others): (Vec<_>, Vec<_>) =
        made.iter().rev().partition(|key| OWN.starts_with(key.as_str()));
    for key in others {
        note(delete_if_empty(root, key));
    }
    note(own.forget(MADE));
    drop(own);
    for key in around_list {
        note(delete_if_empty(root, key));
    }
    result
}

fn delete_if_empty(root: HKEY, path: &str) -> WinResult<()> {
    match Key::open(root, path)? {
        Some(key) if key.is_empty()? => {
            drop(key);
            there(unsafe { RegDeleteKeyExW(root, &HSTRING::from(path), 0, None) })
        }
        _ => Ok(()),
    }
}

/// What is not there does not have to be removed.
fn there(code: WIN32_ERROR) -> WinResult<()> {
    if code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND { Ok(()) } else { code.ok() }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(root: HKEY, path: &str) -> WinResult<Option<Key>> {
        let mut key = HKEY::default();
        let code = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ | KEY_WRITE, &mut key) };
        there(code)?;
        Ok((code == ERROR_SUCCESS).then_some(Key(key)))
    }

    fn create(root: HKEY, path: &str) -> WinResult<Key> {
        let (path, mut key) = (HSTRING::from(path), HKEY::default());
        let (lasting, access) = (REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE);
        unsafe { RegCreateKeyExW(root, &path, None, None, lasting, access, None, &mut key, None) }.ok()?;
        Ok(Key(key))
    }

    fn set(&self, name: &str, kind: REG_VALUE_TYPE, text: &str) -> WinResult<()> {
        let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, kind, Some(&bytes)) }.ok()
    }

    fn forget(&self, name: &str) -> WinResult<()> {
        there(unsafe { RegDeleteValueW(self.0, &HSTRING::from(name)) })
    }

    fn text(&self, name: &str) -> Option<String> {
        self.get(name, RRF_RT_REG_SZ).map(|text| text.trim_end_matches('\0').into())
    }

    fn list(&self, name: &str) -> Option<Vec<String>> {
        let list = self.get(name, RRF_RT_REG_MULTI_SZ)?;
        Some(list.split('\0').filter(|part| !part.is_empty()).map(String::from).collect())
    }

    fn get(&self, name: &str, kind: REG_ROUTINE_FLAGS) -> Option<String> {
        let (name, mut bytes) = (HSTRING::from(name), 0u32);
        unsafe {
            RegGetValueW(self.0, None, &name, kind, None, None, Some(&mut bytes)).ok().ok()?;
            let mut units = vec![0u16; bytes.div_ceil(2) as usize];
            let start = Some(units.as_mut_ptr() as *mut _);
            RegGetValueW(self.0, None, &name, kind, None, start, Some(&mut bytes)).ok().ok()?;
            Some(String::from_utf16_lossy(&units[..bytes as usize / 2]))
        }
    }

    /// The names of all values.
    fn names(&self) -> Vec<String> {
        let next = |index: u32| unsafe {
            // The longest name of a value has 16,383 characters.
            let mut name = vec![0u16; 1 << 14];
            let mut length = name.len() as u32;
            let start = Some(PWSTR(name.as_mut_ptr()));
            let code = RegEnumValueW(self.0, index, start, &mut length, None, None, None, None);
            (code == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..length as usize]))
        };
        (0..).map_while(next).collect()
    }

    fn is_empty(&self) -> WinResult<bool> {
        let (mut keys, mut values) = (0, 0);
        let (keys_at, values_at) = (Some(&raw mut keys), Some(&raw mut values));
        unsafe {
            RegQueryInfoKeyW(self.0, None, None, None, keys_at, None, None, values_at, None, None, None, None)
        }
        .ok()?;
        Ok(keys == 0 && values == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Hive;
    use windows::Win32::System::Registry::RegEnumKeyExW;

    const PROGRAM: &str = r"M:\Tools\動画 プレーヤー\player.exe";
    const VIDEOS: [&str; 3] = ["mkv", ".MP4", "avi"];
    const SOUNDS: [&str; 2] = ["mp3", "mkv"];

    /// All keys below this one, and all values as `key|name = text`.
    fn everything(root: HKEY, path: &str) -> Vec<String> {
        let Some(key) = Key::open(root, path).unwrap() else { return Vec::new() };
        let mut found: Vec<String> = key
            .names()
            .iter()
            .map(|name| {
                let text = key.text(name).unwrap_or_else(|| key.list(name).unwrap_or_default().join(", "));
                format!("{path}|{name} = {text}")
            })
            .collect();
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            let start = Some(PWSTR(name.as_mut_ptr()));
            if unsafe { RegEnumKeyExW(key.0, index, start, &mut length, None, None, None, None) }
                != ERROR_SUCCESS
            {
                break;
            }
            let below = format!(r"{path}\{}", String::from_utf16_lossy(&name[..length as usize]));
            found.push(below.clone());
            found.extend(everything(root, &below));
        }
        found.sort();
        found
    }

    /// `<name>` in these tests is whatever the program is called.
    fn named(text: &str) -> String {
        text.replace("<name>", NAME)
    }

    fn put_there(root: HKEY, key: &str, name: &str, text: &str) {
        Key::create(root, &named(key)).unwrap().set(&named(name), REG_SZ, &named(text)).unwrap();
    }

    /// A registry as other programs leave it, also with things that they have forgotten.
    fn used_registry() -> Hive {
        let hive = Hive::new();
        put_there(hive.root, r"Software\Classes\.mkv", "", "VLC.mkv");
        put_there(hive.root, r"Software\Classes\.mkv\OpenWithProgids", "VLC.mkv", "");
        put_there(hive.root, r"Software\Classes\VLC.mkv\shell\open\command", "", "vlc.exe \"%1\"");
        put_there(hive.root, r"Software\RegisteredApplications", "VLC", r"Software\VLC\Capabilities");
        Key::create(hive.root, r"Software\Classes\.avi\OpenWithProgids").unwrap();
        hive
    }

    #[test]
    fn windows_learns_how_to_open_the_files() {
        let hive = used_registry();
        assert_eq!(registered(hive.root), None);
        register(hive.root, Path::new(PROGRAM), &VIDEOS, &SOUNDS).unwrap();
        assert_eq!(registered(hive.root).as_deref(), Some(Path::new(PROGRAM)));
        let known = everything(hive.root, "Software");
        for expected in [
            r#"Software\Classes\<name>.Video\shell\open\command| = "M:\Tools\動画 プレーヤー\player.exe" "%1""#,
            r#"Software\Classes\<name>.Sound\shell\open\command| = "M:\Tools\動画 プレーヤー\player.exe" "%1""#,
            r"Software\Classes\.mkv\OpenWithProgids|<name>.Video = ",
            r"Software\Classes\.mp4\OpenWithProgids|<name>.Video = ",
            r"Software\Classes\.mp3\OpenWithProgids|<name>.Sound = ",
            r"Software\<name>\Capabilities\FileAssociations|.mkv = <name>.Video",
            r"Software\<name>\Capabilities\FileAssociations|.mp3 = <name>.Sound",
            r"Software\RegisteredApplications|<name> = Software\<name>\Capabilities",
            r"Software\Classes\.mkv\OpenWithProgids|VLC.mkv = ",
            r"Software\Classes\.mkv| = VLC.mkv",
        ] {
            assert!(known.contains(&named(expected)), "{expected} is missing in {known:#?}");
        }
    }

    #[test]
    fn exactly_what_was_registered_is_removed() {
        for hive in [Hive::new(), used_registry()] {
            let before = everything(hive.root, "Software");
            register(hive.root, Path::new(PROGRAM), &VIDEOS, &SOUNDS).unwrap();
            register(hive.root, Path::new(r"D:\moved\player.exe"), &["mkv", "webm"], &[]).unwrap();
            assert_eq!(registered(hive.root).as_deref(), Some(Path::new(r"D:\moved\player.exe")));
            let known = everything(hive.root, "Software");
            assert!(!known.iter().any(|line| line.contains(".mp3") || line.contains("Tools")), "{known:#?}");
            unregister(hive.root).unwrap();
            assert_eq!(everything(hive.root, "Software"), before);
            assert_eq!(registered(hive.root), None);
            unregister(hive.root).unwrap();
            assert_eq!(everything(hive.root, "Software"), before);
        }
    }

    #[test]
    fn what_others_have_added_meanwhile_stays() {
        let hive = Hive::new();
        register(hive.root, Path::new(PROGRAM), &VIDEOS, &SOUNDS).unwrap();
        put_there(hive.root, r"Software\Classes\.mkv\OpenWithProgids", "VLC.mkv", "");
        put_there(
            hive.root,
            r"Software\Classes\<name>.Video\shell\OtherPlayer\command",
            "",
            "other.exe \"%1\"",
        );
        put_there(hive.root, r"Software\<name>", "later", "something it keeps here one day");
        put_there(hive.root, r"Software\RegisteredApplications", "<name>", r"Software\Other\Capabilities");
        unregister(hive.root).unwrap();
        let mut left = [
            r"Software\Classes",
            r"Software\Classes\.mkv",
            r"Software\Classes\.mkv\OpenWithProgids",
            r"Software\Classes\.mkv\OpenWithProgids|VLC.mkv = ",
            r"Software\Classes\<name>.Video",
            r"Software\Classes\<name>.Video\shell",
            r"Software\Classes\<name>.Video\shell\OtherPlayer",
            r"Software\Classes\<name>.Video\shell\OtherPlayer\command",
            r#"Software\Classes\<name>.Video\shell\OtherPlayer\command| = other.exe "%1""#,
            r"Software\<name>",
            r"Software\<name>|later = something it keeps here one day",
            r"Software\RegisteredApplications",
            r"Software\RegisteredApplications|<name> = Software\Other\Capabilities",
        ]
        .map(named);
        left.sort();
        assert_eq!(everything(hive.root, "Software"), left);
    }

    #[test]
    fn nothing_is_taken_back_that_was_never_registered() {
        let hive = Hive::new();
        put_there(hive.root, r"Software\Classes\<name>.Video\shell\open\command", "", "other.exe \"%1\"");
        put_there(hive.root, r"Software\<name>\Capabilities", "ApplicationName", "another <name>");
        let before = everything(hive.root, "Software");
        unregister(hive.root).unwrap();
        assert_eq!(everything(hive.root, "Software"), before);
    }

    #[test]
    fn a_path_is_written_the_way_explorer_does_it() {
        let hive = Hive::new();
        for (given, written) in [
            (
                r"\\?\UNC\server\share\動画 プレーヤー\player.exe",
                r"\\server\share\動画 プレーヤー\player.exe",
            ),
            (r"\\server\share\player.exe", r"\\server\share\player.exe"),
            (r"\\?\M:\Tools\player.exe", r"M:\Tools\player.exe"),
        ] {
            register(hive.root, Path::new(given), &VIDEOS, &SOUNDS).unwrap();
            assert_eq!(registered(hive.root).as_deref(), Some(Path::new(written)));
        }
    }

    /// The PC loses its power in the middle. Whatever was written by then can be taken back.
    #[test]
    fn a_registration_that_was_interrupted_leaves_nothing_behind() {
        let values = values(PROGRAM, &VIDEOS, &SOUNDS);
        for written in 0..values.len() {
            let hive = used_registry();
            let before = everything(hive.root, "Software");
            note_missing_keys(hive.root, &values).unwrap();
            put(hive.root, &values[..written]).unwrap();
            assert_eq!(registered(hive.root), None, "not before all of it is there");
            unregister(hive.root).unwrap();
            assert_eq!(everything(hive.root, "Software"), before, "after {written} values");
        }
    }

    #[test]
    fn nothing_is_registered_when_something_is_wrong() {
        let hive = used_registry();
        let before = everything(hive.root, "Software");
        assert!(
            register(hive.root, Path::new("player.exe"), &VIDEOS, &SOUNDS).is_err(),
            "not the whole path"
        );
        assert!(register(hive.root, Path::new(PROGRAM), &["mkv", r"..\Other.Video"], &[]).is_err());
        assert_eq!(everything(hive.root, "Software"), before);
    }

    #[test]
    fn every_windows_gets_a_page_that_it_knows() {
        let name = places::percent_encoded(NAME);
        assert_eq!(settings_page(Some(19_045)), "ms-settings:defaultapps");
        assert_eq!(settings_page(Some(22_631)), format!("ms-settings:defaultapps?registeredAppUser={name}"));
        assert!(build_of_windows().is_some_and(|build| build >= 10_240));
    }
}
