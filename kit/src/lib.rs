// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the player has to do with Windows and with other programs, without any interface of its own: no text for the viewer
//! and no window that is seen. `docs/CONTRACT.md`, section 5, says what each module promises.
//!
//! Errors are English texts for the log. Functions that can take long say so and belong on a worker thread.

/// The one place where the name of the program stands. A macro, so that other names can be put together from it before the
/// program runs.
macro_rules! name {
    () => {
        "D-ash"
    };
}

/// What the program is called. Everything that a viewer sees or that Windows keeps takes the name from here.
pub const NAME: &str = name!();
/// Where its source is, and new versions.
pub const HOME: &str = "https://github.com/yebisu0529-ship-it/d-ash";

pub mod association;
pub mod clipboard;
pub mod media_controls;
pub mod parts;
pub mod playlist;
pub mod power;
pub mod single;
pub mod web_video;

mod com;
mod files;
mod places;
mod recycle;
mod text;

pub use files::replace;
pub use recycle::{NotRecycled, recycle};

#[cfg(test)]
mod testing;
