// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! QueryPerformanceCounter in nanoseconds, the clock every part of KOMA shares.

use std::sync::OnceLock;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub const MS: i64 = 1_000_000;
pub const SECOND: i64 = 1_000 * MS;

pub fn now() -> i64 {
    static FREQUENCY: OnceLock<i64> = OnceLock::new();
    let frequency = *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // Documented to succeed on every system since Windows XP.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        frequency.max(1)
    });
    let mut count = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut count) };
    (count as i128 * SECOND as i128 / frequency as i128) as i64
}
