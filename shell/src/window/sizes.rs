// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! How large the window becomes for a video, or when the viewer asks for a size.

use crate::ui::actions::WindowSize;
use windows::Win32::Foundation::RECT;

/// One step of making the window larger.
const STEP: f64 = 1.1;

/// Client size for what the viewer has asked for, or nothing when the window is right as it is.
pub fn sized(
    size: WindowSize,
    video: (u32, u32),
    now: (i32, i32),
    work: (i32, i32),
    frame: (i32, i32),
    smallest: (i32, i32),
) -> Option<(i32, i32)> {
    let steps = if let WindowSize::Steps(steps) = size { steps } else { 0 };
    // Without a picture only steps make sense, and the window keeps its shape.
    let shape = match video {
        (0, _) | (_, 0) if steps == 0 => return None,
        (0, _) | (_, 0) => now.0 as f64 / now.1.max(1) as f64,
        (w, h) => w as f64 / h as f64,
    };
    let room = ((work.0 - frame.0) as f64, (work.1 - frame.1) as f64);
    let widest = room.0.min(room.1 * shape);
    let wanted = match size {
        WindowSize::Share(percent) => video.0 as f64 * percent as f64 / 100.0,
        WindowSize::Fit | WindowSize::FitLarger => widest,
        WindowSize::Steps(steps) => (now.0 as f64 * now.1 as f64 * shape).sqrt() * STEP.powi(steps),
    };
    let w = wanted.max(smallest.0 as f64).max(smallest.1 as f64 * shape).min(widest);
    let new = (w.round() as i32, (w / shape).round() as i32);
    let smaller = new.0 < now.0 && new.1 < now.1;
    (size != WindowSize::FitLarger || !smaller).then_some(new)
}

/// The size with which the window opens the first time, as far as there is room for it. It keeps its shape.
pub fn first(wanted: (i32, i32), work: (i32, i32), frame: (i32, i32)) -> (i32, i32) {
    let share = |room: i32, frame: i32, wanted: i32| (room - frame) as f64 / wanted as f64;
    let share = share(work.0, frame.0, wanted.0).min(share(work.1, frame.1, wanted.1));
    // What has to be made smaller also gets some space around it.
    let share = if share < 1.0 { share * 0.94 } else { 1.0 };
    let scaled = |v: i32| (v as f64 * share).round() as i32;
    (scaled(wanted.0), scaled(wanted.1))
}

/// Where a window belongs that was at `place` the last time: there, but no larger than the work area, and with a title bar
/// that can be seen and held.
pub fn found_again(place: RECT, work: RECT) -> RECT {
    const HOLD: i32 = 120;
    let width = (place.right - place.left).min(work.right - work.left);
    let height = (place.bottom - place.top).min(work.bottom - work.top);
    let is_held = place.left + width >= work.left + HOLD
        && place.left <= work.right - HOLD
        && (work.top - 8..=work.bottom - HOLD / 2).contains(&place.top);
    let is_whole = (width, height) == (place.right - place.left, place.bottom - place.top);
    let (left, top) = if is_held && is_whole {
        (place.left, place.top)
    } else {
        (place.left.clamp(work.left, work.right - width), place.top.clamp(work.top, work.bottom - height))
    };
    RECT { left, top, right: left + width, bottom: top + height }
}

/// Client size for a video: its shape, about `area` pixels, at most 80 % of the work area.
pub fn fitted(
    video: (u32, u32),
    area: f64,
    work: (i32, i32),
    frame: (i32, i32),
    smallest: (i32, i32),
) -> (i32, i32) {
    let shape = video.0 as f64 / video.1 as f64;
    let wide = (area * shape).sqrt();
    let widest = work.0 as f64 * 0.8 - frame.0 as f64;
    let highest = work.1 as f64 * 0.8 - frame.1 as f64;
    let w = wide.max(smallest.0 as f64).max(smallest.1 as f64 * shape).min(widest).min(highest * shape);
    (w.round() as i32, (w / shape).round() as i32)
}
