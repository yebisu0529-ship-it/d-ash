// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The clipboard as a whole. Each window station has one of its own, and this program begins by moving into a new one, so
//! nothing here can see or change that of the owner. Desktops of the same station would share it.

use koma_kit::clipboard::{Content, copy_png, copy_text, read};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::{GENERIC_ALL, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, GetPixel, HBITMAP, SelectObject};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_BITMAP, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::StationsAndDesktops::{
    CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, GetProcessWindowStation,
    GetUserObjectInformationW, HDESK, SetProcessWindowStation, SetThreadDesktop, UOI_NAME,
};
use windows::Win32::UI::Shell::DROPFILES;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP};
use windows::core::w;

/// Leave the station of the owner, and create a window in the new one.
unsafe fn move_out() -> (HWND, HDESK) {
    let station = CreateWindowStationW(None, 0, GENERIC_ALL.0, None).unwrap();
    SetProcessWindowStation(station).unwrap();
    let mut name = [0u16; 128];
    let present = HANDLE(GetProcessWindowStation().unwrap().0);
    let start = Some(name.as_mut_ptr() as *mut _);
    GetUserObjectInformationW(present, UOI_NAME, start, size_of_val(&name) as u32, None).unwrap();
    let name = String::from_utf16_lossy(&name);
    assert!(!name.trim_end_matches('\0').eq_ignore_ascii_case("WinSta0"), "this is the owner's clipboard");
    let desktop = CreateDesktopW(w!("test"), None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None);
    let desktop = desktop.unwrap();
    SetThreadDesktop(desktop).unwrap();
    let style = WINDOW_EX_STYLE(0);
    let window = CreateWindowExW(style, w!("STATIC"), None, WS_POPUP, 0, 0, 1, 1, None, None, None, None);
    (window.unwrap(), desktop)
}

unsafe fn bytes_of(owner: HWND, format: u32) -> Vec<u8> {
    OpenClipboard(Some(owner)).unwrap();
    let memory = HGLOBAL(GetClipboardData(format).unwrap().0);
    let bytes = std::slice::from_raw_parts(GlobalLock(memory) as *const u8, GlobalSize(memory)).to_vec();
    let _ = GlobalUnlock(memory);
    CloseClipboard().unwrap();
    bytes
}

/// What Explorer puts into the clipboard for files.
unsafe fn copy_files(owner: HWND, files: &[&str]) {
    let names: Vec<u16> = files.iter().flat_map(|name| name.encode_utf16().chain([0])).chain([0]).collect();
    let header = size_of::<DROPFILES>();
    let memory = GlobalAlloc(GMEM_MOVEABLE, header + names.len() * 2).unwrap();
    let start = GlobalLock(memory) as *mut u8;
    let drop = DROPFILES { pFiles: header as u32, fWide: true.into(), ..Default::default() };
    (start as *mut DROPFILES).write_unaligned(drop);
    std::ptr::copy_nonoverlapping(names.as_ptr() as *const u8, start.add(header), names.len() * 2);
    let _ = GlobalUnlock(memory);
    OpenClipboard(Some(owner)).unwrap();
    EmptyClipboard().unwrap();
    SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(memory.0))).unwrap();
    CloseClipboard().unwrap();
}

#[test]
fn what_is_copied_can_be_used_by_every_program() {
    let (owner, desktop) = unsafe { move_out() };
    unsafe {
        // The station has the name of the login, and can still be there from the last time.
        OpenClipboard(Some(owner)).unwrap();
        EmptyClipboard().unwrap();
        CloseClipboard().unwrap();
    }
    assert_eq!(read(owner), Content::Nothing, "an empty clipboard");

    copy_text(owner, "https://example.com/夏").unwrap();
    assert_eq!(read(owner), Content::Address("https://example.com/夏".into()));
    copy_text(owner, "形式\nMKV").unwrap();
    let text = unsafe { bytes_of(owner, CF_UNICODETEXT.0 as u32) };
    let units: Vec<u16> = text.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    assert_eq!(String::from_utf16_lossy(&units).trim_end_matches('\0'), "形式\r\nMKV");
    assert_eq!(read(owner), Content::Nothing, "text that names nothing");

    unsafe { copy_files(owner, &["M:\\動画\\夏 1.mkv", "C:\\b.mp4"]) };
    let files = ["M:\\動画\\夏 1.mkv", "C:\\b.mp4"].map(PathBuf::from).to_vec();
    assert_eq!(read(owner), Content::Files(files.clone()));

    let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/flags.png");
    assert!(copy_png(owner, &picture.with_extension("gone")).is_err());
    assert_eq!(read(owner), Content::Files(files), "a failure leaves what was there");
    copy_png(owner, &picture).unwrap();
    unsafe {
        let format = RegisterClipboardFormatW(w!("PNG"));
        let file = std::fs::read(&picture).unwrap();
        assert!(bytes_of(owner, format).starts_with(&file));
        // Windows makes this one from the bitmap, for programs that know nothing else.
        OpenClipboard(Some(owner)).unwrap();
        let paper = CreateCompatibleDC(None);
        let old = SelectObject(paper, HBITMAP(GetClipboardData(CF_BITMAP.0 as u32).unwrap().0).into());
        let corners = [(0, 0), (2, 0), (0, 1), (2, 1)].map(|(x, y)| GetPixel(paper, x, y).0);
        SelectObject(paper, old);
        let _ = DeleteDC(paper);
        CloseClipboard().unwrap();
        assert_eq!(corners, [0x0000FF, 0xFF0000, 0xFFFFFF, 0x030201]);
    }

    // Another program has it open for a moment.
    let (open, opened) = std::sync::mpsc::channel();
    let desktop = desktop.0 as isize;
    let other = std::thread::spawn(move || unsafe {
        SetThreadDesktop(HDESK(desktop as *mut _)).unwrap();
        OpenClipboard(None).unwrap();
        open.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        CloseClipboard().unwrap();
    });
    opened.recv().unwrap();
    copy_text(owner, "https://example.com/late").unwrap();
    other.join().unwrap();
    assert_eq!(read(owner), Content::Address("https://example.com/late".into()));
}
