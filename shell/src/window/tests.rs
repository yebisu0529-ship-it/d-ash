// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Windows on a desktop that nobody sees, and the rules for their sizes.

use super::full_screen::{Front, belongs_above};
use super::messages::dropped_files;
use super::sizes::{first, fitted, found_again, sized};
use super::testing::dispatch_messages;
use super::*;
use crate::hidden::on_hidden_desktop;
use std::path::PathBuf;
use windows::Win32::Foundation::{LRESULT, POINT};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Shell::{DROPFILES, HDROP};

/// The memory block Explorer hands over with a drop.
#[test]
fn a_drop_from_explorer_is_read_completely() {
    let names = ["M:\\動画\\夏 1.mkv", "C:\\b.mp4"];
    let mut list: Vec<u16> = names.iter().flat_map(|name| name.encode_utf16().chain([0])).collect();
    list.push(0);
    let header = size_of::<DROPFILES>();
    let files = unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, header + list.len() * 2).unwrap();
        let start = GlobalLock(memory) as *mut u8;
        let pt = POINT { x: 30, y: 40 };
        let drop = DROPFILES { pFiles: header as u32, pt, fWide: true.into(), ..Default::default() };
        (start as *mut DROPFILES).write_unaligned(drop);
        std::ptr::copy_nonoverlapping(list.as_ptr() as *const u8, start.add(header), list.len() * 2);
        let _ = GlobalUnlock(memory);
        dropped_files(HDROP(memory.0))
    };
    assert_eq!(files, (names.map(PathBuf::from).to_vec(), (30, 40)));
}

#[test]
fn only_work_on_the_same_monitor_ends_lying_above() {
    for above in [false, true] {
        assert!(belongs_above(above, Front::Koma));
        assert!(!belongs_above(above, Front::SameMonitor));
        assert_eq!(belongs_above(above, Front::Elsewhere), above);
    }
}

/// Some other program's window.
fn other_window(place: RECT, style: WINDOW_EX_STYLE) -> HWND {
    let (w, h) = size_of_rect(place);
    let popup = WS_POPUP | WS_VISIBLE;
    unsafe {
        CreateWindowExW(
            style,
            w!("STATIC"),
            w!("other"),
            popup,
            place.left,
            place.top,
            w,
            h,
            None,
            None,
            None,
            None,
        )
    }
    .unwrap()
}

/// Whether `upper` is in front of `lower`.
fn is_above(upper: HWND, lower: HWND) -> bool {
    let next = |hwnd: &HWND| unsafe { GetWindow(*hwnd, GW_HWNDNEXT) }.ok();
    std::iter::successors(Some(upper), next).skip(1).any(|hwnd| hwnd == lower)
}

#[test]
fn full_screen_lies_above_the_bar_until_somebody_works_on_the_same_monitor() {
    on_hidden_desktop(|| {
        let mut koma = Window::create(None).unwrap();
        koma.show(false);
        let screen = monitor_info(koma.hwnd).rcMonitor;
        let bar = other_window(RECT { top: screen.bottom - 48, ..screen }, WS_EX_TOPMOST);
        let page = other_window(RECT { bottom: screen.top + 600, ..screen }, WINDOW_EX_STYLE(0));
        assert!(is_above(bar, koma.hwnd));

        koma.set_fullscreen(true, 0);
        assert!(is_above(koma.hwnd, bar), "above a window that is always on top");
        koma.make_room_for(page);
        assert!(is_above(page, koma.hwnd), "somebody works on this monitor");
        assert!(is_above(bar, koma.hwnd));
        koma.make_room_for(HWND::default());
        assert!(is_above(page, koma.hwnd), "nobody has the focus for a moment");
        koma.make_room_for(koma.hwnd);
        assert!(is_above(koma.hwnd, bar) && is_above(koma.hwnd, page), "KOMA is in use again");

        koma.make_room_for(bar);
        assert!(is_above(bar, koma.hwnd), "the bar itself was clicked");
        assert!(is_above(koma.hwnd, page), "other windows stay behind the film");
        koma.make_room_for(koma.hwnd);

        // A dialog of the player belongs to it, and one of another program brings its window along.
        let dialog = other_window(screen, WINDOW_EX_STYLE(0));
        unsafe { SetWindowLongPtrW(dialog, GWLP_HWNDPARENT, koma.hwnd.0 as isize) };
        koma.make_room_for(dialog);
        assert!(is_above(koma.hwnd, bar));
        let question = other_window(screen, WINDOW_EX_STYLE(0));
        unsafe { SetWindowLongPtrW(question, GWLP_HWNDPARENT, page.0 as isize) };
        koma.make_room_for(question);
        assert!(is_above(question, page) && is_above(page, koma.hwnd));

        koma.make_room_for(koma.hwnd);
        koma.set_fullscreen(false, 0);
        assert!(is_above(bar, koma.hwnd), "a normal window again");
        koma.make_room_for(koma.hwnd);
        assert!(is_above(bar, koma.hwnd), "the rule is for full screen only");
    });
}

#[test]
fn a_window_that_is_always_on_top_stays_there_also_in_full_screen() {
    on_hidden_desktop(|| {
        let mut koma = Window::create(None).unwrap();
        koma.show(false);
        let screen = monitor_info(koma.hwnd).rcMonitor;
        let page = other_window(RECT { bottom: screen.top + 600, ..screen }, WINDOW_EX_STYLE(0));
        assert!(is_above(page, koma.hwnd));
        koma.set_on_top(true);
        assert!(is_above(koma.hwnd, page));
        koma.set_fullscreen(true, 0);
        koma.make_room_for(page);
        assert!(is_above(koma.hwnd, page), "that is what the viewer has asked for");
        koma.set_fullscreen(false, 0);
        assert!(is_above(koma.hwnd, page));
        koma.set_on_top(false);
        let later = other_window(screen, WINDOW_EX_STYLE(0));
        assert!(is_above(later, koma.hwnd), "among the others again");
    });
}

#[test]
fn without_its_frame_the_window_is_all_picture_and_can_still_be_sized() {
    on_hidden_desktop(|| {
        let mut koma = Window::create(None).unwrap();
        koma.show(false);
        let outer = |koma: &Window| {
            let mut rect = RECT::default();
            unsafe { GetWindowRect(koma.hwnd, &mut rect) }.unwrap();
            rect
        };
        let before = koma.client();
        assert!(size_of_rect(outer(&koma)).1 > before.1);
        koma.set_framed(false);
        let rect = outer(&koma);
        assert_eq!((size_of_rect(rect), koma.client()), (before, before), "the picture keeps its size");
        let hit = |x: i32, y: i32| {
            let place = LPARAM((x & 0xffff | (y & 0xffff) << 16) as isize);
            unsafe { SendMessageW(koma.hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(place)) }.0 as u32
        };
        assert_eq!(hit(rect.left + 2, (rect.top + rect.bottom) / 2), HTLEFT);
        assert_eq!(hit(rect.right - 2, rect.bottom - 2), HTBOTTOMRIGHT);
        assert_eq!(hit((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2), HTCLIENT);
        koma.set_fullscreen(true, 0);
        let screen = monitor_info(koma.hwnd).rcMonitor;
        assert_eq!(koma.client(), size_of_rect(screen));
        koma.set_fullscreen(false, 0);
        assert_eq!(koma.client(), before);
        koma.set_framed(true);
        assert_eq!(koma.client(), before);
    });
}

#[test]
fn full_screen_can_go_to_a_certain_monitor() {
    on_hidden_desktop(|| {
        let all = monitors();
        let mut koma = Window::create(None).unwrap();
        koma.show(false);
        for (index, monitor) in all.iter().enumerate() {
            let screen = monitor.monitorInfo.rcMonitor;
            koma.set_fullscreen(true, index + 1);
            assert_eq!(monitor_info(koma.hwnd).rcMonitor, screen, "monitor {}", index + 1);
            koma.set_fullscreen(false, 0);
        }
        koma.set_fullscreen(true, 9);
        assert!(koma.restore.is_some(), "one that is not there is replaced by the present one");
    });
}

#[test]
fn sizes_that_the_viewer_asks_for() {
    use WindowSize::{Fit, FitLarger, Share, Steps};
    let film = (1920, 1080);
    let size = |size, now| sized(size, film, now, WORK, FRAME, SMALLEST);
    assert_eq!(size(Share(50), (700, 700)), Some((960, 540)));
    assert_eq!(size(Share(100), (700, 700)), Some((1920, 1080)));
    let (w, h) = size(Share(200), (700, 700)).unwrap();
    assert!(w + FRAME.0 <= WORK.0 && h + FRAME.1 == WORK.1, "at most the work area: {w}x{h}");
    assert_eq!(size(Fit, (700, 700)), Some((w, h)));
    assert_eq!(size(FitLarger, (700, 700)), Some((w, h)));
    assert_eq!(size(FitLarger, (2560, 1390)), None, "never smaller");
    assert_eq!(size(Steps(1), (960, 540)), Some((1056, 594)));
    assert_eq!(size(Steps(-1), (1056, 594)), Some((960, 540)));
    assert_eq!(size(Share(25), (700, 700)), Some((480, 270)));
    assert_eq!(sized(Share(100), (0, 0), (700, 700), WORK, FRAME, SMALLEST), None);
    assert_eq!(sized(Steps(1), (0, 0), (800, 400), WORK, FRAME, SMALLEST), Some((880, 440)));
}

#[test]
fn work_on_another_monitor_changes_nothing() {
    on_hidden_desktop(|| {
        let mut koma = Window::create(None).unwrap();
        koma.show(false);
        koma.set_fullscreen(true, 0);
        let screen = monitor_info(koma.hwnd).rcMonitor;
        let bar = other_window(RECT { top: screen.bottom - 48, ..screen }, WS_EX_TOPMOST);
        koma.make_room_for(koma.hwnd);
        // The desktop of Windows and that of another shell reach over all monitors.
        unsafe extern "system" fn plain(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            DefWindowProcW(hwnd, message, w, l)
        }
        let desktop = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(plain),
            lpszClassName: w!("Progman"),
            ..Default::default()
        };
        unsafe { RegisterClassExW(&desktop) };
        let size = [SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|index| unsafe { GetSystemMetrics(index) });
        let (w, h) = (size[0], size[1]);
        let desktop = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("Progman"),
                None,
                WS_POPUP,
                0,
                0,
                w,
                h,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let before = is_above(koma.hwnd, bar);
        koma.make_room_for(desktop);
        assert_eq!(is_above(koma.hwnd, bar), before);
        assert!(is_above(koma.hwnd, desktop));

        let Some(other) = another_monitor(screen) else { return println!("only one monitor") };
        koma.make_room_for(other_window(other, WINDOW_EX_STYLE(0)));
        assert_eq!(is_above(koma.hwnd, bar), before);
    });
}

/// The place of a monitor that is not `this` one.
fn another_monitor(this: RECT) -> Option<RECT> {
    let beside = [
        (this.left - 100, this.top + 100),
        (this.right + 100, this.top + 100),
        (this.left + 100, this.top - 100),
        (this.left + 100, this.bottom + 100),
    ];
    beside.into_iter().find_map(|(x, y)| {
        let rect = RECT { left: x, top: y, right: x + 50, bottom: y + 50 };
        (!unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) }.is_invalid()).then_some(rect)
    })
}

#[test]
fn full_screen_hears_when_another_window_comes_to_the_front() {
    use windows::Win32::UI::Accessibility::NotifyWinEvent;
    on_hidden_desktop(|| {
        let mut koma = Window::create(None).unwrap();
        let hwnd = koma.hwnd;
        let inputs = || {
            dispatch_messages();
            std::iter::from_fn(next_input).collect::<Vec<Input>>()
        };
        let heard = |event: u32| {
            inputs();
            unsafe { NotifyWinEvent(event, hwnd, OBJID_WINDOW.0, 0) };
            std::thread::sleep(std::time::Duration::from_millis(50));
            inputs().iter().any(|input| matches!(input, Input::FrontChanged))
        };
        assert!(!heard(EVENT_SYSTEM_FOREGROUND), "nobody listens in a window");
        koma.set_fullscreen(true, 0);
        assert!(heard(EVENT_SYSTEM_FOREGROUND));
        assert!(heard(EVENT_SYSTEM_MOVESIZEEND), "a window can be dragged onto the film");
        koma.set_fullscreen(false, 0);
        assert!(!heard(EVENT_SYSTEM_FOREGROUND), "and nobody listens afterwards");
    });
}

const WORK: (i32, i32) = (2560, 1392);
const FRAME: (i32, i32) = (16, 39);
const SMALLEST: (i32, i32) = (426, 240);

#[test]
fn a_window_takes_the_shape_of_the_video_and_keeps_its_size() {
    let area = 1280.0 * 720.0;
    let (w, h) = fitted((1440, 1080), area, WORK, FRAME, SMALLEST);
    assert!((w as f64 / h as f64 - 4.0 / 3.0).abs() < 0.01);
    assert!(((w * h) as f64 / area - 1.0).abs() < 0.01);
    assert_eq!(fitted((1920, 1080), (w * h) as f64, WORK, FRAME, SMALLEST), (1280, 720), "and back");
}

#[test]
fn the_first_window_fits_every_monitor() {
    let opened = |work: (i32, i32), percent: i32| {
        let scaled = |v: i32| v * percent / 100;
        let frame = (scaled(16), scaled(39));
        (first((scaled(FIRST.0), scaled(FIRST.1)), work, frame), frame)
    };
    assert_eq!(opened((1366, 728), 100).0, FIRST);
    assert_eq!(opened((3840, 2088), 150).0, (1680, 945));
    // Monitors that are too small for that, beside their taskbars.
    let small = [((1366, 718), 125), ((1920, 1000), 150), ((1280, 680), 125), ((1080, 1872), 100)];
    for (work, percent) in small {
        let ((w, h), frame) = opened(work, percent);
        assert!(w + frame.0 < work.0 && h + frame.1 < work.1, "{w} x {h} on {work:?}");
        assert!((w as f64 / h as f64 - 16.0 / 9.0).abs() < 0.01, "{w} x {h}");
        assert!(w > SMALLEST.0 * percent / 100, "{w} x {h}");
    }
}

#[test]
fn a_window_comes_back_to_where_it_can_be_reached() {
    let work = RECT { left: 0, top: 0, right: 1920, bottom: 1032 };
    let back = |x: i32, y: i32, w: i32, h: i32| {
        let place = found_again(RECT { left: x, top: y, right: x + w, bottom: y + h }, work);
        (place.left, place.top, place.right - place.left, place.bottom - place.top)
    };
    // Also with a part of it outside, as the viewer has left it.
    for (x, y) in [(100, 100), (1500, 300), (-300, 0), (200, 900)] {
        assert_eq!(back(x, y, 976, 579), (x, y, 976, 579));
    }
    assert_eq!(back(200, 200, 2400, 1400), (0, 0, 1920, 1032), "the monitor is a smaller one now");
    assert_eq!(back(1900, 300, 976, 579), (944, 300, 976, 579), "its title bar could not be held");
    assert_eq!(back(100, 1020, 976, 579), (100, 453, 976, 579));
    assert_eq!(back(100, -500, 976, 579), (100, 0, 976, 579));
}

#[test]
fn at_most_eighty_percent_of_the_work_area() {
    for video in [(3840, 2160), (1080, 1920), (3840, 1600), (100, 100)] {
        for area in [1.0e3, 1.0e6, 1.0e7] {
            let (w, h) = fitted(video, area, WORK, FRAME, SMALLEST);
            assert!(w + FRAME.0 <= 2049 && h + FRAME.1 <= 1114, "{video:?} {area}: {w}x{h}");
            assert!(w >= 200 && h >= 239, "{video:?} {area}: {w}x{h}");
        }
    }
}

#[test]
fn the_window_shows_the_icon_of_the_program() {
    on_hidden_desktop(|| {
        let window = Window::create(None).unwrap();
        for which in [ICON_SMALL, ICON_BIG] {
            let which = Some(WPARAM(which as usize));
            let icon = unsafe { SendMessageW(window.hwnd, WM_GETICON, which, None) };
            assert_ne!(icon.0, 0, "not only that of its class, which is the same for every program");
        }
    });
}
