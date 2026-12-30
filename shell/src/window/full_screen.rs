// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Full screen: covering a monitor, and making room when somebody goes on working on it.

use super::{Input, STYLE, Window, monitor_info, monitors, push_input, size_of_rect};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The window that has the focus, seen from one in full screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Front {
    /// The player itself or one of its dialogs.
    Koma,
    SameMonitor,
    /// On another monitor, or none at all.
    Elsewhere,
}

/// Whether a window in full screen belongs above all others from now on.
pub fn belongs_above(above: bool, front: Front) -> bool {
    match front {
        Front::Koma => true,
        Front::SameMonitor => false,
        Front::Elsewhere => above,
    }
}

/// The desktop reaches over every monitor, so a click on it says nothing about one of them.
fn is_desktop(hwnd: HWND) -> bool {
    let mut name = [0u16; 16];
    let length = unsafe { GetClassNameW(hwnd, &mut name) }.max(0) as usize;
    let class = String::from_utf16_lossy(&name[..length]);
    hwnd == unsafe { GetShellWindow() } || matches!(class.as_str(), "Progman" | "WorkerW")
}

impl Window {
    /// Cover a whole monitor without a frame, or return to the window as it was. Monitors count from 1; 0 is the one
    /// that the window is on.
    pub fn set_fullscreen(&mut self, on: bool, monitor: usize) {
        if on == self.restore.is_some() {
            return;
        }
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
            let frame = STYLE.0 as isize;
            if on {
                let mut placement =
                    WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = GetWindowPlacement(self.hwnd, &mut placement);
                self.restore = Some(placement);
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, style & !frame);
                let other = monitor.checked_sub(1).and_then(|index| monitors().get(index).copied());
                let screen = other.map_or(monitor_info(self.hwnd), |other| other.monitorInfo).rcMonitor;
                let (w, h) = size_of_rect(screen);
                let flags = SWP_FRAMECHANGED | SWP_NOACTIVATE;
                let order = if self.background { HWND_BOTTOM } else { HWND_TOPMOST };
                let _ = SetWindowPos(self.hwnd, Some(order), screen.left, screen.top, w, h, flags);
                if !self.background {
                    self.above = true;
                    self.watch_front();
                }
            } else if let Some(placement) = self.restore.take() {
                self.stop_watching();
                self.above = false;
                SetWindowLongPtrW(self.hwnd, GWL_STYLE, style | frame);
                let _ = SetWindowPlacement(self.hwnd, &placement);
                // A window that is not on top of all others keeps its place among them.
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED | SWP_NOACTIVATE;
                let order = if self.on_top && !self.background { HWND_TOPMOST } else { HWND_NOTOPMOST };
                let _ = SetWindowPos(self.hwnd, Some(order), 0, 0, 0, 0, flags);
            }
        }
    }

    /// Hear of it when the focus goes to another window, and when a window has been dragged somewhere else.
    fn watch_front(&mut self) {
        unsafe extern "system" fn heard(
            _hook: HWINEVENTHOOK,
            _event: u32,
            _window: HWND,
            _object: i32,
            _child: i32,
            _thread: u32,
            _time: u32,
        ) {
            push_input(Input::FrontChanged);
        }
        let watch =
            |event| unsafe { SetWinEventHook(event, event, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT) };
        self.hooks = [EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND].map(watch).to_vec();
    }

    pub(super) fn stop_watching(&mut self) {
        for hook in self.hooks.drain(..) {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }

    /// In full screen: lie above everything while the player is in use, and make room when somebody goes on
    /// working on the same monitor.
    pub fn front_changed(&mut self) {
        self.make_room_for(unsafe { GetForegroundWindow() });
    }

    pub(super) fn make_room_for(&mut self, front: HWND) {
        let above = self.on_top || belongs_above(self.above, self.judge(front));
        if self.restore.is_none() || self.background || above == self.above {
            return;
        }
        self.above = above;
        unsafe {
            // A dialog in front brings the window it belongs to along.
            let owner = GetAncestor(front, GA_ROOTOWNER);
            let last = if IsWindowVisible(owner).as_bool() { owner } else { front };
            let always_on_top = GetWindowLongPtrW(last, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            let order = match (above, always_on_top) {
                (true, _) => HWND_TOPMOST,
                (false, true) => HWND_NOTOPMOST,
                (false, false) => last,
            };
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = SetWindowPos(self.hwnd, Some(order), 0, 0, 0, 0, flags);
        }
    }

    fn judge(&self, front: HWND) -> Front {
        unsafe {
            let monitor = |hwnd| MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if front.is_invalid() || is_desktop(front) {
                Front::Elsewhere
            } else if GetAncestor(front, GA_ROOTOWNER) == self.hwnd {
                Front::Koma
            } else if monitor(front) == monitor(self.hwnd) {
                Front::SameMonitor
            } else {
                Front::Elsewhere
            }
        }
    }
}
