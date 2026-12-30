// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! A desktop of its own that nobody sees, for the windows of tests and for pictures of menus. Windows on it are real, but
//! they cannot cover anything or take the keyboard from the person at the PC.

use std::panic::resume_unwind;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::GENERIC_ALL;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::core::HSTRING;

/// Nobody can close what stays open where nobody sees it, so whatever takes longer than this would never end.
const LONGEST: Duration = Duration::from_secs(120);

/// Work on a new desktop. Panics when the work does not come to its end.
pub fn on_hidden_desktop<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    within(LONGEST, work)
}

fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> T {
    let name = format!("KOMA unseen {} {:?}", std::process::id(), std::thread::current().id());
    let done = std::thread::spawn(move || {
        unsafe {
            let flags = DESKTOP_CONTROL_FLAGS(0);
            let desktop =
                CreateDesktopW(&HSTRING::from(name), None, None, flags, GENERIC_ALL.0, None).unwrap();
            SetThreadDesktop(desktop).unwrap();
        }
        work()
    });
    let begun = Instant::now();
    while !done.is_finished() {
        assert!(begun.elapsed() < limit, "something on a hidden desktop does not come to its end");
        std::thread::sleep(Duration::from_millis(5));
    }
    done.join().unwrap_or_else(|panic| resume_unwind(panic))
}

/// Another thread on the desktop of this one.
pub fn on_this_desktop<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> std::thread::JoinHandle<T> {
    let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.unwrap().0 as isize;
    std::thread::spawn(move || {
        unsafe { SetThreadDesktop(HDESK(desktop as *mut _)) }.unwrap();
        work()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "does not come to its end")]
    fn what_stalls_fails() {
        within(Duration::from_millis(200), || std::thread::sleep(Duration::from_secs(3600)));
    }
}
