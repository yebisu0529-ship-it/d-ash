// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The window of the settings. It belongs to the player window, so it lies above that one, also in full screen. What it
//! shows is a scene like that of the player, and [`Overlay`] shows both.

use crate::draw::text::Type;
use crate::overlay::Overlay;
use crate::program::NAME;
use crate::ui::pages::WINDOW;
use crate::ui::scene::Layer;
use crate::window::{self, Icons, Input, Tracking, Window, darken, push_input};
use std::rc::Rc;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::Ime::{HIMC, ImmAssociateContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_THICKFRAME.0);
/// Smallest client size at 100 %.
const SMALLEST: (i32, i32) = (640, 420);

thread_local! {
    static TRACKING: Tracking = const { Tracking::new() };
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    overlay: Overlay,
    icons: Icons,
}

/// The size of a window with this client area.
fn outer(client: (i32, i32), dpi: u32) -> (i32, i32) {
    let scaled = |v: i32| v * dpi as i32 / 96;
    let mut rect = RECT { left: 0, top: 0, right: scaled(client.0), bottom: scaled(client.1) };
    let _ = unsafe { AdjustWindowRectExForDpi(&mut rect, STYLE, false, WINDOW_EX_STYLE(0), dpi) };
    (rect.right - rect.left, rect.bottom - rect.top)
}

impl SettingsWindow {
    pub fn open(player: &Window, text: Rc<Type>) -> Result<SettingsWindow> {
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hIcon: LoadIconW(None, IDI_APPLICATION)?,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                lpszClassName: w!("KOMA settings"),
                ..Default::default()
            };
            RegisterClassExW(&class);
            let mut around = RECT::default();
            let _ = GetWindowRect(player.hwnd, &mut around);
            // In the middle of the player, but not beyond the monitor.
            let work = player.work_area();
            let (w, h) = outer(WINDOW, player.dpi());
            let (w, h) = (w.min(work.right - work.left), h.min(work.bottom - work.top));
            let place = |from: i32, to: i32, size: i32, first: i32, last: i32| {
                ((from + to - size) / 2).min(last - size).max(first)
            };
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("KOMA settings"),
                &HSTRING::from(format!("{NAME} の設定")),
                STYLE,
                place(around.left, around.right, w, work.left, work.right),
                place(around.top, around.bottom, h, work.top, work.bottom),
                w,
                h,
                Some(player.hwnd),
                None,
                Some(instance),
                None,
            )?;
            darken(hwnd);
            ImmAssociateContext(hwnd, HIMC::default());
            if player.is_in_background() {
                let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
                let _ = SetWindowPos(player.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            }
            let mut window =
                SettingsWindow { hwnd, overlay: Overlay::new(hwnd, text), icons: Icons::default() };
            window.icons.fit(hwnd);
            Ok(window)
        }
    }

    pub fn scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd) }.max(48) as f32 / 96.0
    }

    pub fn client(&self) -> (i32, i32) {
        let mut rect = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
        (rect.right, rect.bottom)
    }

    pub fn show(&mut self, scene: &[Layer], now: i64) {
        self.overlay.show(scene, self.scale(), now);
    }

    /// The window may be on another monitor now.
    pub fn check_monitor(&mut self) {
        self.icons.fit(self.hwnd);
        self.overlay.check_monitor();
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let usual = || DefWindowProcW(hwnd, message, wparam, lparam);
    // The buttons at the side of the mouse belong to the player.
    if window::is_touch(message) || message == WM_XBUTTONDOWN {
        push_input(Input::Touched);
    }
    if let Some(input) = TRACKING.with(|tracking| window::hear(hwnd, message, wparam, lparam, tracking)) {
        push_input(Input::InSettings(Box::new(input)));
        window::let_go_of_mouse(message);
        window::wake(hwnd);
        let is_key = (WM_KEYFIRST..=WM_KEYLAST).contains(&message) && message != WM_CHAR;
        return if is_key && window::belongs_to_windows(message, wparam) { usual() } else { LRESULT(0) };
    }
    match message {
        WM_DPICHANGED => {
            let suggested = *(lparam.0 as *const RECT);
            let (w, h) = (suggested.right - suggested.left, suggested.bottom - suggested.top);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd, None, suggested.left, suggested.top, w, h, flags);
            push_input(Input::InSettings(Box::new(Input::Resized)));
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let (w, h) = outer(SMALLEST, GetDpiForWindow(hwnd).max(48));
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            (info.ptMinTrackSize.x, info.ptMinTrackSize.y) = (w, h);
            LRESULT(0)
        }
        WM_SYSCHAR => LRESULT(0),
        WM_NCLBUTTONDOWN | WM_SYSCOMMAND => window::while_modal(hwnd, usual),
        WM_TIMER => {
            window::wake(hwnd);
            LRESULT(0)
        }
        _ => usual(),
    }
}
