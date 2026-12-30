// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Asks Windows itself what it offers under "Open with" once the player is registered. This is a program of its own, because
//! it makes the whole process see another registry: one in a temporary file, which is never a part of the owner's.

use koma_kit::NAME;
use koma_kit::association::{register, unregister};
use std::path::Path;
use std::process::Command;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_PROCESS_APPKEY, RegCloseKey,
    RegCreateKeyW, RegLoadAppKeyW, RegOverridePredefKey,
};
use windows::Win32::UI::Shell::{ASSOC_FILTER_NONE, IAssocHandler, SHAssocEnumHandlers};
use windows::core::{HSTRING, PWSTR, w};

unsafe fn owned(text: PWSTR) -> String {
    let copy = text.to_string().unwrap();
    CoTaskMemFree(Some(text.0 as *const _));
    copy
}

/// Path and name of every program that Windows offers for files with this extension.
unsafe fn offered(extension: &str) -> Vec<(String, String)> {
    let handlers = SHAssocEnumHandlers(&HSTRING::from(extension), ASSOC_FILTER_NONE).unwrap();
    std::iter::from_fn(|| {
        let mut next: [Option<IAssocHandler>; 1] = [None];
        handlers.Next(&mut next, None).ok()?;
        next[0].take()
    })
    .map(|handler| (owned(handler.GetName().unwrap()), owned(handler.GetUIName().unwrap())))
    .collect()
}

/// Windows keeps the file of the registry open until the program ends that has asked it, so that is a second one.
#[test]
fn windows_offers_the_player_by_its_name() {
    const FOLDER: &str = "KOMA_KIT_OPEN_WITH";
    if let Some(folder) = std::env::var_os(FOLDER) {
        return ask_windows(Path::new(&folder));
    }
    let folder = std::env::temp_dir().join(format!("koma-kit-open-with-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut second = Command::new(std::env::current_exe().unwrap());
    second.args(["--exact", "windows_offers_the_player_by_its_name", "--nocapture"]).env(FOLDER, &folder);
    let told = second.output().unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let said = [told.stdout, told.stderr].concat();
    assert!(told.status.success(), "{}", String::from_utf8_lossy(&said));
}

fn ask_windows(folder: &Path) {
    // A real program, because Windows leaves out those that do not exist.
    let program = std::env::current_exe().unwrap();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let file = HSTRING::from(folder.join("hive").as_path());
        let (mut root, mut classes) = (HKEY::default(), HKEY::default());
        RegLoadAppKeyW(&file, &mut root, KEY_ALL_ACCESS.0, REG_PROCESS_APPKEY, None).ok().unwrap();
        register(root, &program, &["kittest"], &["kitsound"]).unwrap();
        RegCreateKeyW(root, w!(r"Software\Classes"), &mut classes).ok().unwrap();
        RegOverridePredefKey(HKEY_CURRENT_USER, Some(root)).ok().unwrap();
        RegOverridePredefKey(HKEY_CLASSES_ROOT, Some(classes)).ok().unwrap();

        let player = |extension| {
            let programs = offered(extension);
            println!("{extension}: {programs:?}");
            programs.into_iter().find(|(path, _)| Path::new(path) == program).map(|(_, name)| name)
        };
        let (video, sound, other) = (player(".kittest"), player(".kitsound"), player(".kitother"));
        unregister(root).unwrap();
        let after = player(".kittest");

        RegOverridePredefKey(HKEY_CLASSES_ROOT, None).ok().unwrap();
        RegOverridePredefKey(HKEY_CURRENT_USER, None).ok().unwrap();
        let _ = RegCloseKey(classes);
        let _ = RegCloseKey(root);
        assert_eq!(video.as_deref(), Some(NAME));
        assert_eq!(sound.as_deref(), Some(NAME));
        assert_eq!((other, after), (None, None));
    }
}
