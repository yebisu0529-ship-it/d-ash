// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the windows of KOMA hear, turned into [`Input`], and what happens while Windows keeps the thread in a loop of its
//! own. What the inputs mean is decided elsewhere.

use super::{FRAMED, SMALLEST, WM_MAIL, frame, monitor_info, size_of_rect};
use crate::popup;
use crate::ui::Pointer;
use crate::ui::keys::{Chord, Modifiers};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MAPVK_VK_TO_CHAR, MapVirtualKeyW, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VIRTUAL_KEY, VK_CONTROL, VK_F4, VK_MENU, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, DragQueryPoint, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::HSTRING;

const TIMER: usize = 1;
/// Without a title bar the size can still be changed at the edges, this wide at 100 %.
const EDGE: i32 = 7;

#[derive(Debug)]
pub enum Input {
    Resized,
    /// The window stopped moving, or the monitors changed.
    Moved,
    /// Another window came to the front, or some window was put somewhere else.
    FrontChanged,
    /// Client pixels.
    PointerMoved(i32, i32),
    PointerLeft,
    Pressed(i32, i32, Modifiers),
    Released(i32, i32),
    RightClicked(i32, i32),
    /// The buttons at the side of the mouse: back is -1, forward 1.
    SideClicked(i32),
    /// Some button or wheel that does nothing here, or only something that Windows itself carries out.
    Touched,
    CaptureLost,
    Wheel(f32, Modifiers),
    KeyDown {
        chord: Chord,
        repeat: bool,
    },
    KeyUp(VIRTUAL_KEY),
    Typed(char),
    AppCommand(u32),
    FocusLost,
    /// Files, and where they were let go.
    Dropped(Vec<PathBuf>, (i32, i32)),
    Close,
    /// The same in the settings window.
    InSettings(Box<Input>),
}

type Work = Box<dyn Fn()>;

thread_local! {
    static INPUTS: RefCell<VecDeque<Input>> = const { RefCell::new(VecDeque::new()) };
    /// Run after messages while Windows keeps the thread in a loop of its own.
    static WORK: RefCell<Option<Work>> = const { RefCell::new(None) };
    static MODAL: Cell<u32> = const { Cell::new(0) };
    static POINTER: Cell<Pointer> = const { Cell::new(Pointer::Arrow) };
    static TRACKING: Tracking = const { Tracking::new() };
}

/// Whether the pointer is over a window, which wants to hear when it leaves.
pub struct Tracking(Cell<bool>);

impl Tracking {
    pub const fn new() -> Tracking {
        Tracking(Cell::new(false))
    }
}

pub fn push_input(input: Input) {
    INPUTS.with_borrow_mut(|inputs| inputs.push_back(input));
}

pub fn next_input() -> Option<Input> {
    INPUTS.with_borrow_mut(VecDeque::pop_front)
}

/// `work` runs while the user holds the title bar or a menu, when the program's own loop stands still.
pub fn set_work(work: impl Fn() + 'static) {
    WORK.set(Some(Box::new(work)));
}

/// Let go of everything `work` holds, while the threads it depends on are still alive.
pub fn clear_work() {
    WORK.set(None);
}

/// Run something in which Windows keeps the thread in a loop of its own, and keep the player running meanwhile.
pub fn while_modal<T>(hwnd: HWND, run: impl FnOnce() -> T) -> T {
    MODAL.set(MODAL.get() + 1);
    unsafe { SetTimer(Some(hwnd), TIMER, USER_TIMER_MINIMUM, None) };
    let result = run();
    let _ = unsafe { KillTimer(Some(hwnd), TIMER) };
    MODAL.set(MODAL.get() - 1);
    result
}

/// Something has come from another window of ours. While Windows keeps the thread in a loop of its own, nobody else
/// would look at it.
pub fn wake(_from: HWND) {
    work_if_modal();
}

fn work_if_modal() {
    if MODAL.get() > 0 {
        WORK.with_borrow(|work| {
            if let Some(work) = work {
                work();
            }
        });
    }
}

/// The pointer that belongs over the player from now on.
pub fn show_pointer(pointer: Pointer) {
    if POINTER.replace(pointer) != pointer && TRACKING.with(|tracking| tracking.0.get()) {
        apply_pointer(pointer);
    }
}

fn apply_pointer(pointer: Pointer) {
    unsafe {
        let cursor = match pointer {
            Pointer::Hidden => None,
            Pointer::Arrow => LoadCursorW(None, IDC_ARROW).ok(),
            Pointer::MoveSplit => LoadCursorW(None, IDC_SIZEWE).ok(),
        };
        SetCursor(cursor);
    }
}

fn modifiers() -> Modifiers {
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) } < 0;
    Modifiers { ctrl: down(VK_CONTROL), shift: down(VK_SHIFT), alt: down(VK_MENU) }
}

fn place_of(lparam: LPARAM) -> (i32, i32) {
    ((lparam.0 & 0xffff) as i16 as i32, (lparam.0 >> 16 & 0xffff) as i16 as i32)
}

/// What is printed on a key of this keyboard.
pub fn key_sign(key: VIRTUAL_KEY) -> Option<char> {
    let code = unsafe { MapVirtualKeyW(key.0 as u32, MAPVK_VK_TO_CHAR) };
    // The highest bit marks a key that only adds an accent.
    char::from_u32(code & 0x7fff_ffff).filter(|c| !c.is_control())
}

pub fn dropped_files(drop: HDROP) -> (Vec<PathBuf>, (i32, i32)) {
    unsafe {
        let mut at = POINT::default();
        let _ = DragQueryPoint(drop, &mut at);
        let count = DragQueryFileW(drop, u32::MAX, None);
        let files = (0..count).map(|index| {
            let length = DragQueryFileW(drop, index, None) as usize;
            let mut name = vec![0u16; length + 1];
            DragQueryFileW(drop, index, Some(&mut name));
            PathBuf::from(HSTRING::from_wide(&name[..length]).to_os_string())
        });
        let files = files.collect();
        DragFinish(drop);
        (files, (at.x, at.y))
    }
}

/// Which edge of a window without a title bar lies under a point of its client area.
fn edge_at(at: (i32, i32), client: (i32, i32), width: i32) -> u32 {
    let side = |at: i32, size: i32| {
        if at < width {
            -1
        } else if at >= size - width {
            1
        } else {
            0
        }
    };
    match (side(at.0, client.0), side(at.1, client.1)) {
        (-1, -1) => HTTOPLEFT,
        (0, -1) => HTTOP,
        (1, -1) => HTTOPRIGHT,
        (-1, 0) => HTLEFT,
        (1, 0) => HTRIGHT,
        (-1, 1) => HTBOTTOMLEFT,
        (0, 1) => HTBOTTOM,
        (1, 1) => HTBOTTOMRIGHT,
        _ => HTCLIENT,
    }
}

unsafe fn hit_test(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hit = DefWindowProcW(hwnd, message, wparam, lparam);
    let sizeable = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
    if FRAMED.get() || !sizeable || IsZoomed(hwnd).as_bool() {
        return hit;
    }
    let (mut corner, mut rect) = (POINT::default(), RECT::default());
    let _ = ClientToScreen(hwnd, &mut corner);
    let _ = GetClientRect(hwnd, &mut rect);
    let (x, y) = place_of(lparam);
    let width = EDGE * GetDpiForWindow(hwnd).max(48) as i32 / 96;
    LRESULT(edge_at((x - corner.x, y - corner.y), size_of_rect(rect), width) as isize)
}

/// The whole window is client area. Only a maximized one reaches beyond the monitor, by the width of its frame.
unsafe fn frameless_client(hwnd: HWND, lparam: LPARAM) {
    if IsZoomed(hwnd).as_bool() {
        let rect = &mut *(lparam.0 as *mut RECT);
        *rect = monitor_info(hwnd).rcWork;
    }
}

/// What every window of KOMA hears in the same way. `None` when the message is about something else.
pub unsafe fn hear(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    tracking: &Tracking,
) -> Option<Input> {
    Some(match message {
        WM_SIZE => Input::Resized,
        WM_MOUSEMOVE => {
            if !tracking.0.replace(true) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
            }
            let (x, y) = place_of(lparam);
            Input::PointerMoved(x, y)
        }
        WM_MOUSELEAVE => {
            tracking.0.set(false);
            Input::PointerLeft
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            let (x, y) = place_of(lparam);
            Input::Pressed(x, y, modifiers())
        }
        WM_LBUTTONUP => {
            let (x, y) = place_of(lparam);
            Input::Released(x, y)
        }
        WM_RBUTTONUP => {
            let (x, y) = place_of(lparam);
            Input::RightClicked(x, y)
        }
        WM_MOUSEWHEEL => Input::Wheel((wparam.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32, modifiers()),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let key = VIRTUAL_KEY(wparam.0 as u16);
            Input::KeyDown { chord: Chord { key, held: modifiers() }, repeat: lparam.0 >> 30 & 1 == 1 }
        }
        WM_KEYUP | WM_SYSKEYUP => Input::KeyUp(VIRTUAL_KEY(wparam.0 as u16)),
        WM_CHAR => Input::Typed(char::from_u32(wparam.0 as u32).filter(|c| !c.is_control())?),
        WM_CLOSE => Input::Close,
        _ => return None,
    })
}

/// Give the mouse back, once somebody has been told that the button came up. Doing it earlier would look like a drag that
/// was broken off.
pub fn let_go_of_mouse(message: u32) {
    if message == WM_LBUTTONUP {
        let _ = unsafe { ReleaseCapture() };
    }
}

/// Whether Windows itself has to see a key: Alt+F4 closes, and Alt+Space opens the menu of the title bar.
pub fn belongs_to_windows(message: u32, wparam: WPARAM) -> bool {
    let key = VIRTUAL_KEY(wparam.0 as u16);
    message != WM_SYSKEYDOWN && message != WM_SYSKEYUP || key == VK_F4 || key == VK_SPACE
}

/// Whether a message says nothing but that somebody is there.
pub fn is_touch(message: u32) -> bool {
    let on_the_frame = [WM_NCLBUTTONDOWN, WM_NCRBUTTONDOWN, WM_NCMBUTTONDOWN, WM_NCXBUTTONDOWN];
    message == WM_MBUTTONDOWN || message == WM_MOUSEHWHEEL || on_the_frame.contains(&message)
}

pub unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let done = LRESULT(0);
    let usual = || DefWindowProcW(hwnd, message, wparam, lparam);
    if is_touch(message) {
        push_input(Input::Touched);
    }
    let heard = TRACKING.with(|tracking| hear(hwnd, message, wparam, lparam, tracking));
    if let Some(input) = heard {
        push_input(input);
        let_go_of_mouse(message);
        let is_key = (WM_KEYFIRST..=WM_KEYLAST).contains(&message) && message != WM_CHAR;
        if is_key && belongs_to_windows(message, wparam) {
            return usual();
        }
        work_if_modal();
        return done;
    }
    match message {
        WM_EXITSIZEMOVE | WM_DISPLAYCHANGE => push_input(Input::Moved),
        WM_DPICHANGED => {
            let suggested = *(lparam.0 as *const RECT);
            let (w, h) = size_of_rect(suggested);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd, None, suggested.left, suggested.top, w, h, flags);
            push_input(Input::Resized);
            push_input(Input::Moved);
        }
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(hwnd).max(48);
            let (frame_w, frame_h) = frame(dpi);
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            info.ptMinTrackSize.x = SMALLEST.0 * dpi as i32 / 96 + frame_w;
            info.ptMinTrackSize.y = SMALLEST.1 * dpi as i32 / 96 + frame_h;
        }
        WM_NCCALCSIZE if !FRAMED.get() && wparam.0 != 0 => frameless_client(hwnd, lparam),
        WM_NCHITTEST => return hit_test(hwnd, message, wparam, lparam),
        WM_XBUTTONUP => {
            push_input(Input::SideClicked(if wparam.0 >> 16 & 0xffff == XBUTTON1 as usize { -1 } else { 1 }));
            work_if_modal();
            return LRESULT(1);
        }
        WM_CAPTURECHANGED => push_input(Input::CaptureLost),
        // Without this, every key with Alt would sound the bell. Alt+Space is the menu of the title bar.
        WM_SYSCHAR if wparam.0 != VK_SPACE.0 as usize => {}
        // A right click and the menu key have done their work already.
        WM_CONTEXTMENU => {}
        WM_MENUCHAR => return popup::typed(wparam, lparam).unwrap_or_else(usual),
        WM_APPCOMMAND => {
            let command = lparam.0 as u32 >> 16 & 0xfff;
            if !crate::app::knows_app_command(command) {
                return usual();
            }
            push_input(Input::AppCommand(command));
            work_if_modal();
            return LRESULT(1);
        }
        WM_KILLFOCUS => push_input(Input::FocusLost),
        WM_DROPFILES => {
            let (files, at) = dropped_files(HDROP(wparam.0 as *mut c_void));
            push_input(Input::Dropped(files, at));
        }
        WM_SETCURSOR if lparam.0 as u32 & 0xffff == HTCLIENT => {
            apply_pointer(POINTER.get());
            return LRESULT(1);
        }
        // Alt or F10 alone would take the next key away from the player.
        WM_SYSCOMMAND if wparam.0 as u32 & 0xfff0 == SC_KEYMENU && lparam.0 != VK_SPACE.0 as isize => {}
        WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_NCRBUTTONUP | WM_SYSCOMMAND => {
            return while_modal(hwnd, usual);
        }
        WM_DESTROY => PostQuitMessage(0),
        WM_TIMER | WM_MAIL => {}
        _ => return usual(),
    }
    work_if_modal();
    done
}
