// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Pictures of windows as they are on screen, also of those that others cover.

use crate::core::Picture;
use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect};
use windows::core::Result;

/// `PW_CLIENTONLY | PW_RENDERFULLCONTENT`: with what the compositor adds.
const CLIENT_WITH_FULL_CONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(3);

/// The inside of a window.
pub fn inside(hwnd: HWND) -> Result<Picture> {
    let mut rect = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rect)? };
    print(hwnd, rect, CLIENT_WITH_FULL_CONTENT)
}

/// A window with its frame, as it draws itself.
pub fn whole(hwnd: HWND) -> Result<Picture> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect)? };
    print(hwnd, rect, PRINT_WINDOW_FLAGS(0))
}

fn print(hwnd: HWND, rect: RECT, flags: PRINT_WINDOW_FLAGS) -> Result<Picture> {
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let before = SelectObject(dc, bitmap.into());
        let printed = PrintWindow(hwnd, dc, flags);
        let _ = GdiFlush();
        let bgra = std::slice::from_raw_parts(bits as *const u8, (width * height * 4) as usize).to_vec();
        SelectObject(dc, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        printed.ok()?;
        Ok(Picture { width: width as u32, height: height as u32, bgra })
    }
}
