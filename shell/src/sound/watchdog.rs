// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Notices a sound device that has sound to play but stands still, although every call into it succeeds.

use crate::time::{MS, SECOND};

/// No device plays in steps as long as this one.
const STANDING_NS: i64 = 150 * MS;
/// Then it is opened again.
const PATIENCE_NS: i64 = SECOND;
/// A device that needs long to start must not be interrupted forever, so every try gets twice the time.
const LONGEST_PATIENCE_NS: i64 = 16 * SECOND;

pub struct Watchdog {
    position: u64,
    /// Since when the position should have moved.
    since: Option<i64>,
    patience: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// The position says nothing about what is being heard.
    pub standing: bool,
    /// It has been standing for so long that the device has to be opened again.
    pub too_long_since: Option<i64>,
}

impl Watchdog {
    pub fn new() -> Watchdog {
        Watchdog { position: 0, since: None, patience: PATIENCE_NS }
    }

    /// A new stream on the device counts from zero.
    pub fn new_stream(&mut self) {
        self.position = 0;
        self.since = None;
    }

    /// `owes_sound` means that the device runs and has sound that it has not played yet.
    pub fn look(&mut self, position: u64, owes_sound: bool, now: i64) -> Verdict {
        let moved = position != self.position;
        self.position = position;
        if moved {
            self.patience = PATIENCE_NS;
        }
        if moved || !owes_sound {
            self.since = None;
        }
        if !owes_sound {
            return Verdict { standing: false, too_long_since: None };
        }
        let since = *self.since.get_or_insert(now);
        let too_long = now - since >= self.patience;
        if too_long {
            self.patience = (self.patience * 2).min(LONGEST_PATIENCE_NS);
            self.since = None;
        }
        Verdict { standing: now - since >= STANDING_NS, too_long_since: too_long.then_some(since) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINE: Verdict = Verdict { standing: false, too_long_since: None };
    const STANDING: Verdict = Verdict { standing: true, too_long_since: None };

    #[test]
    fn a_device_that_plays_is_left_alone() {
        let mut dog = Watchdog::new();
        for step in 0..1000 {
            assert_eq!(dog.look(step * 480, true, step as i64 * 10 * MS), FINE);
        }
    }

    #[test]
    fn a_device_that_stands_still_is_opened_again_after_a_second() {
        let mut dog = Watchdog::new();
        dog.look(4800, true, 0);
        assert_eq!(dog.look(4800, true, 100 * MS), FINE);
        assert_eq!(dog.look(4800, true, 200 * MS), STANDING);
        assert_eq!(dog.look(4800, true, 900 * MS), STANDING);
        assert_eq!(dog.look(4800, true, 1000 * MS).too_long_since, Some(0));
    }

    #[test]
    fn a_pause_and_an_empty_device_are_no_standstill() {
        let mut dog = Watchdog::new();
        dog.look(4800, true, 0);
        assert_eq!(dog.look(4800, false, 5 * SECOND), FINE);
        assert_eq!(dog.look(4800, true, 60 * SECOND), FINE, "the time counts from here");
        assert_eq!(dog.look(4800, true, 60 * SECOND + 500 * MS), STANDING);
    }

    #[test]
    fn a_device_that_starts_slowly_gets_more_time_with_every_try() {
        let mut dog = Watchdog::new();
        let mut now = 0;
        let mut tries = Vec::new();
        for _ in 0..6 {
            dog.new_stream();
            let started = now;
            while dog.look(0, true, now).too_long_since.is_none() {
                now += 100 * MS;
            }
            tries.push((now - started) / SECOND);
        }
        assert_eq!(tries, [1, 2, 4, 8, 16, 16]);
        dog.look(480, true, now);
        let after_a_second = dog.look(480, true, now + SECOND).too_long_since;
        assert_eq!(after_a_second, Some(now), "once it has played, the first patience counts again");
    }
}
