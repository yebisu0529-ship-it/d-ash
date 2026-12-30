// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The icon of the program in the sizes in which Windows shows it on the monitor of a window: small in the title bar,
//! large in the taskbar and behind Alt+Tab. A single size would be blurred everywhere else.

use crate::core::Picture;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GdiFlush, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

/// Its number in `build.rs`.
const NUMBER: usize = 1;

/// The icons that a window shows at the moment. They have to last as long as that window.
#[derive(Default)]
pub struct Icons {
    dpi: u32,
    icons: Vec<HICON>,
}

impl Icons {
    /// Show the icon in the right sizes. Does nothing as long as the window stays on monitors of the same kind.
    pub fn fit(&mut self, hwnd: HWND) {
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(48);
        if dpi == self.dpi {
            return;
        }
        let sizes = [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)];
        let fresh = sizes.map(|(which, side)| {
            let side = unsafe { GetSystemMetricsForDpi(side, dpi) };
            let icon = load(side)?;
            let (which, handle) = (WPARAM(which as usize), LPARAM(icon.0 as isize));
            unsafe { SendMessageW(hwnd, WM_SETICON, Some(which), Some(handle)) };
            Some(icon)
        });
        self.forget();
        (self.dpi, self.icons) = (dpi, fresh.into_iter().flatten().collect());
    }

    fn forget(&mut self) {
        for icon in self.icons.drain(..) {
            let _ = unsafe { DestroyIcon(icon) };
        }
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        self.forget();
    }
}

/// The icon as large as this in pixels, from the next larger picture in the program.
fn load(side: i32) -> Option<HICON> {
    unsafe {
        let program = GetModuleHandleW(None).ok()?;
        let name = PCWSTR(NUMBER as *const u16);
        LoadImageW(Some(program.into()), name, IMAGE_ICON, side, side, LR_DEFAULTCOLOR)
            .ok()
            .map(|icon| HICON(icon.0))
    }
}

/// The icon on black, for a place inside of a window.
pub fn picture(side: u32) -> Option<Picture> {
    let icon = load(side as i32)?;
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: side as i32,
        // The first row is the uppermost one.
        biHeight: -(side as i32),
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    unsafe {
        let screen = CreateCompatibleDC(None);
        let mut pixels = std::ptr::null_mut();
        let drawn =
            CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut pixels, None, 0).ok().map(|bitmap| {
                let before = SelectObject(screen, bitmap.into());
                let _ = DrawIconEx(screen, 0, 0, icon, side as i32, side as i32, 0, None, DI_NORMAL);
                let _ = GdiFlush();
                let bgra =
                    std::slice::from_raw_parts(pixels as *const u8, (side * side * 4) as usize).to_vec();
                SelectObject(screen, before);
                let _ = DeleteObject(bitmap.into());
                Picture { width: side, height: side, bgra }
            });
        let _ = DeleteDC(screen);
        let _ = DestroyIcon(icon);
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{BITMAP, GetObjectW};

    #[test]
    fn its_picture_has_the_green_sign_in_the_middle() {
        let picture = picture(64).unwrap();
        let pixel = |x: usize, y: usize| picture.bgra[(y * 64 + x) * 4..][..3].to_vec();
        assert_eq!(pixel(33, 32), [164, 191, 60], "the accent of the interface");
        assert_eq!(pixel(0, 0), [0, 0, 0], "black around it");
    }

    #[test]
    fn the_program_has_its_icon_in_every_size() {
        for side in [16, 20, 24, 32, 40, 48, 64, 256] {
            let icon = load(side).expect("build.rs has put it in");
            let (mut about, mut picture) = (ICONINFO::default(), BITMAP::default());
            unsafe {
                GetIconInfo(icon, &mut about).unwrap();
                let size = size_of::<BITMAP>() as i32;
                assert!(GetObjectW(about.hbmColor.into(), size, Some(&raw mut picture as *mut _)) > 0);
                let _ = (DeleteObject(about.hbmColor.into()), DeleteObject(about.hbmMask.into()));
                DestroyIcon(icon).unwrap();
            }
            assert_eq!((picture.bmWidth, picture.bmHeight, picture.bmBitsPixel), (side, side, 32));
        }
    }
}
