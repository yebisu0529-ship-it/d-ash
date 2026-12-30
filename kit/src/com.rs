// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! COM on the present thread, for as long as something needs it.

use windows::Win32::System::Com::{COINIT, CoInitializeEx, CoUninitialize};

/// A thread that has COM of another kind already keeps that.
pub fn with_com<T>(kind: COINIT, work: impl FnOnce() -> T) -> T {
    let begun = unsafe { CoInitializeEx(None, kind) };
    let done = work();
    if begun.is_ok() {
        unsafe { CoUninitialize() };
    }
    done
}
