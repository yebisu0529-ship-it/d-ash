// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The player window: creating it, its size, and its place on the desktop. What it hears comes as [`Input`]; what that
//! means is decided elsewhere. The settings window reads its messages through the same functions.

use crate::program::NAME;
use crate::settings::WindowPlace;
use crate::ui::Pointer;
use crate::ui::actions::WindowSize;
use std::cell::Cell;
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, EnumDisplayMonitors, GetMonitorInfoW, GetStockObject, HBRUSH, HDC, HMONITOR,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MONITORINFOEXW, MonitorFromRect,
    MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::Ime::{HIMC, ImmAssociateContext};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Result, w};

mod full_screen;
mod icon;
mod messages;
mod sizes;
#[cfg(test)]
mod tests;

pub use icon::{Icons, picture as icon};
pub use messages::{
    Input, Tracking, belongs_to_windows, clear_work, hear, is_touch, key_sign, let_go_of_mouse, next_input,
    push_input, set_work, wake, while_modal,
};

/// Sent by other threads when they have put something into the inbox.
pub const WM_MAIL: u32 = WM_APP + 1;
const STYLE: WINDOW_STYLE = WS_OVERLAPPEDWINDOW;
/// Smallest and first client size at 100 %.
const SMALLEST: (i32, i32) = (426, 240);
const FIRST: (i32, i32) = (1120, 630);

thread_local! {
    /// The player window has its title bar.
    static FRAMED: Cell<bool> = const { Cell::new(true) };
}

pub struct Window {
    pub hwnd: HWND,
    /// Where to return to after full screen.
    restore: Option<WINDOWPLACEMENT>,
    /// A test window never comes in front of the others.
    background: bool,
    /// In full screen the window lies above every other one at the moment, also above those that are always on top.
    above: bool,
    /// The viewer wants it above the others, also when it is not in full screen.
    on_top: bool,
    hooks: Vec<HWINEVENTHOOK>,
    icons: Icons,
}

fn monitor_info(hwnd: HWND) -> MONITORINFO {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    info
}

fn size_of_rect(rect: RECT) -> (i32, i32) {
    (rect.right - rect.left, rect.bottom - rect.top)
}

/// The monitors in the order Windows numbers them.
fn monitors() -> Vec<MONITORINFOEXW> {
    unsafe extern "system" fn note(monitor: HMONITOR, _dc: HDC, _place: *mut RECT, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<HMONITOR>)).push(monitor);
        true.into()
    }
    let mut found: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(note), LPARAM(&raw mut found as isize));
    }
    let info = |monitor: HMONITOR| {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool().then_some(info)
    };
    let mut infos: Vec<MONITORINFOEXW> = found.into_iter().filter_map(info).collect();
    infos.sort_by_key(|info| info.szDevice);
    infos
}

/// Title bar and borders around a client area.
fn frame(dpi: u32) -> (i32, i32) {
    if !FRAMED.get() {
        return (0, 0);
    }
    let mut rect = RECT::default();
    let _ = unsafe { AdjustWindowRectExForDpi(&mut rect, STYLE, false, WINDOW_EX_STYLE(0), dpi) };
    size_of_rect(rect)
}

/// A black title bar continues the black around the picture.
pub fn darken(hwnd: HWND) {
    let set = |attribute: DWMWINDOWATTRIBUTE, value: u32| unsafe {
        let _ = DwmSetWindowAttribute(hwnd, attribute, &value as *const u32 as *const c_void, 4);
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    set(DWMWA_CAPTION_COLOR, COLORREF(0).0);
}

impl Window {
    /// Create the window without showing it.
    pub fn create(place: Option<WindowPlace>) -> Result<Window> {
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(messages::window_proc),
                hInstance: instance,
                hIcon: LoadIconW(None, IDI_APPLICATION)?,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                lpszClassName: w!("KOMA"),
                ..Default::default()
            };
            RegisterClassExW(&class);
            // A saved place is only used while a monitor is there to show it.
            let place = place.filter(|p| {
                let rect = RECT { left: p.x, top: p.y, right: p.x + p.width, bottom: p.y + p.height };
                !MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_invalid()
            });
            let (x, y) = place.map_or((CW_USEDEFAULT, CW_USEDEFAULT), |p| (p.x, p.y));
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("KOMA"),
                &HSTRING::from(NAME),
                STYLE,
                x,
                y,
                100,
                100,
                None,
                None,
                Some(instance),
                None,
            )?;
            let (hooks, icons) = (Vec::new(), Icons::default());
            let mut window =
                Window { hwnd, restore: None, background: false, above: false, on_top: false, hooks, icons };
            window.check_monitor();
            FRAMED.set(true);
            darken(hwnd);
            let dpi = GetDpiForWindow(hwnd);
            match place {
                Some(p) => {
                    let scaled = |v: i32| v * dpi as i32 / p.dpi as i32;
                    let (right, bottom) = (p.x + scaled(p.width), p.y + scaled(p.height));
                    let place = RECT { left: p.x, top: p.y, right, bottom };
                    let place = sizes::found_again(place, monitor_info(hwnd).rcWork);
                    let (w, h) = size_of_rect(place);
                    let _ =
                        SetWindowPos(hwnd, None, place.left, place.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                None => {
                    let scaled = |v: i32| v * dpi as i32 / 96;
                    let work = size_of_rect(monitor_info(hwnd).rcWork);
                    let (w, h) = sizes::first((scaled(FIRST.0), scaled(FIRST.1)), work, frame(dpi));
                    window.center_client(w, h);
                }
            }
            DragAcceptFiles(hwnd, true);
            // Letters are commands here, so a Japanese input method must not collect them.
            ImmAssociateContext(hwnd, HIMC::default());
            Ok(window)
        }
    }

    pub fn show(&self, maximized: bool) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if maximized { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        }
    }

    /// For tests: visible, but behind every other window and without the focus.
    pub fn show_in_background(&mut self) {
        self.background = true;
        unsafe {
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
            let _ = SetWindowPos(self.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(self.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
        }
    }

    /// The part of the monitor that windows can use.
    pub fn work_area(&self) -> RECT {
        monitor_info(self.hwnd).rcWork
    }

    /// Nobody can see the window or a menu of it, so nothing may come in front of anybody's work.
    pub fn is_in_background(&self) -> bool {
        self.background
    }

    pub fn minimize(&self) {
        // The usual way hands the focus to another window.
        let how = if self.background { SW_SHOWMINNOACTIVE } else { SW_MINIMIZE };
        let _ = unsafe { ShowWindow(self.hwnd, how) };
    }

    /// Come to the front with what another program has handed over.
    pub fn come_forward(&self) {
        if !self.background {
            unsafe {
                if self.minimized() {
                    let _ = ShowWindow(self.hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
    }

    /// Let the window follow the mouse, whose button is down. Windows does that by itself, in a loop of its own, so it
    /// begins only with the next message.
    pub fn drag(&self) {
        unsafe {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let _ = ReleaseCapture();
            let place = LPARAM((at.x & 0xffff | (at.y & 0xffff) << 16) as isize);
            let _ = PostMessageW(Some(self.hwnd), WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), place);
        }
    }

    /// The window may be on another monitor now.
    pub fn check_monitor(&mut self) {
        self.icons.fit(self.hwnd);
    }

    pub fn set_title(&self, title: &str) {
        let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(title)) };
    }

    pub fn dpi(&self) -> u32 {
        unsafe { GetDpiForWindow(self.hwnd) }.max(48)
    }

    pub fn client(&self) -> (i32, i32) {
        let mut rect = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut rect) };
        size_of_rect(rect)
    }

    pub fn minimized(&self) -> bool {
        unsafe { IsIconic(self.hwnd) }.as_bool()
    }

    fn maximized(&self) -> bool {
        unsafe { IsZoomed(self.hwnd) }.as_bool()
    }

    fn normal(&self) -> bool {
        self.restore.is_none() && !self.minimized() && !self.maximized()
    }

    /// Take the shape of a video and keep the size the window has. `keep_size` is false for a window that
    /// nobody has sized yet: then the video's own size counts.
    pub fn fit(&self, video: (u32, u32), keep_size: bool) {
        if video.0 == 0 || video.1 == 0 || !self.normal() {
            return;
        }
        let (w, h) = self.client();
        let area = if keep_size { w as f64 * h as f64 } else { video.0 as f64 * video.1 as f64 };
        let work = size_of_rect(monitor_info(self.hwnd).rcWork);
        let dpi = self.dpi();
        let smallest = (SMALLEST.0 * dpi as i32 / 96, SMALLEST.1 * dpi as i32 / 96);
        let (w, h) = sizes::fitted(video, area, work, frame(dpi), smallest);
        self.center_client(w, h);
    }

    /// Give the window a size that the viewer has asked for. `video` is the picture as it is seen.
    pub fn size_to(&self, size: WindowSize, video: (u32, u32)) {
        if self.restore.is_some() || self.minimized() {
            return;
        }
        if self.maximized() {
            let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
        }
        let work = size_of_rect(monitor_info(self.hwnd).rcWork);
        let dpi = self.dpi();
        let smallest = (SMALLEST.0 * dpi as i32 / 96, SMALLEST.1 * dpi as i32 / 96);
        if let Some((w, h)) = sizes::sized(size, video, self.client(), work, frame(dpi), smallest) {
            self.center_client(w, h);
        }
    }

    /// Give the picture this size, in pixels, at most the work area.
    pub fn set_client(&self, w: i32, h: i32) {
        let work = size_of_rect(monitor_info(self.hwnd).rcWork);
        let (frame_w, frame_h) = frame(self.dpi());
        self.center_client(w.clamp(SMALLEST.0, work.0 - frame_w), h.clamp(SMALLEST.1, work.1 - frame_h));
    }

    /// Take the title bar away or bring it back. The picture stays where it is, as far as the frame allows.
    pub fn set_framed(&self, framed: bool) {
        let (w, h) = self.client();
        FRAMED.set(framed);
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        let _ = unsafe { SetWindowPos(self.hwnd, None, 0, 0, 0, 0, flags) };
        if self.normal() {
            self.center_client(w, h);
        }
    }

    /// Lie above the other windows, or among them.
    pub fn set_on_top(&mut self, on_top: bool) {
        if self.on_top == on_top {
            return;
        }
        self.on_top = on_top;
        if self.restore.is_none() && !self.background {
            let order = if on_top { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = unsafe { SetWindowPos(self.hwnd, Some(order), 0, 0, 0, 0, flags) };
        }
    }

    /// Give the client area a new size around the present middle of the window.
    fn center_client(&self, w: i32, h: i32) {
        let work = monitor_info(self.hwnd).rcWork;
        let (frame_w, frame_h) = frame(self.dpi());
        let (w, h) = (w + frame_w, h + frame_h);
        let mut rect = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut rect);
            let first = size_of_rect(rect) == (100, 100);
            let middle = if first {
                ((work.left + work.right) / 2, (work.top + work.bottom) / 2)
            } else {
                ((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2)
            };
            let x = (middle.0 - w / 2).clamp(work.left, (work.right - w).max(work.left));
            let y = (middle.1 - h / 2).clamp(work.top, (work.bottom - h).max(work.top));
            let _ = SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    /// The place to come back to next time.
    pub fn place(&self) -> Option<WindowPlace> {
        let mut now = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe { GetWindowPlacement(self.hwnd, &mut now) }.ok()?;
        let placement = self.restore.unwrap_or(now);
        // The stored rectangle counts from the work area, not from the monitor.
        let info = monitor_info(self.hwnd);
        let (dx, dy) = (info.rcWork.left - info.rcMonitor.left, info.rcWork.top - info.rcMonitor.top);
        let rect = placement.rcNormalPosition;
        let (width, height) = size_of_rect(rect);
        Some(WindowPlace {
            x: rect.left + dx,
            y: rect.top + dy,
            width,
            height,
            dpi: self.dpi(),
            maximized: placement.showCmd == SW_SHOWMAXIMIZED.0 as u32,
        })
    }

    pub fn set_pointer(&self, pointer: Pointer) {
        messages::show_pointer(pointer);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.stop_watching();
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// Hand all waiting messages to their windows.
    pub fn dispatch_messages() {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
    }
}
