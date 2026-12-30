// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What happens once no film follows: what the settings say, something else this one time, or something that Windows does
//! to the whole PC. Before that last one a countdown runs, and any sign of the viewer calls it off.

use super::actions::PowerAction;
use super::choices::{Setting, after};
use super::pages::PagesEvent;
use super::playlist::Id;
use super::{Effect, Event, Ui, words};
use crate::time::SECOND;
use std::ops::Range;

/// Time to think better of what Windows is about to do.
const COUNTDOWN: i64 = 30 * SECOND;

/// What comes after the last film, this one time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// A value of the setting 終わったら.
    After(i32),
    Power(PowerAction),
}

/// The ending that counts this time. No other place knows of it, so whoever takes it away here has called it off.
#[derive(Clone, Copy, Debug)]
pub(super) struct Armed {
    ending: Ending,
    /// It came with films, and goes when another list begins.
    with_films: bool,
    /// The end of the countdown, once it runs.
    at: Option<i64>,
}

/// An ending that came with films. It counts from the moment in which one of them is open.
#[derive(Clone, Debug)]
pub(super) struct Promise {
    films: Range<Id>,
    ending: Ending,
}

impl Ui {
    /// This comes after the end, whatever was to come before.
    pub(super) fn arm(&mut self, ending: Option<Ending>) {
        self.promise = None;
        self.armed = ending.map(|ending| Armed { ending, with_films: false, at: None });
    }

    /// The viewer has chosen it in the menu.
    pub(super) fn set_at_the_end(&mut self, action: Option<PowerAction>) {
        self.arm(action.map(Ending::Power));
        match action {
            Some(action) => self.say("終わったら", words::power(action)),
            None => self.say_setting(Setting::After),
        }
    }

    /// The ending that counts this time instead of the setting.
    pub(super) fn this_time(&self) -> Option<Ending> {
        self.armed.map(|armed| armed.ending)
    }

    /// Films have come with an ending or without one. What came with others before is gone.
    pub(super) fn promise(&mut self, films: Range<Id>, ending: Option<Ending>) {
        self.armed.take_if(|armed| armed.with_films);
        self.promise = ending.map(|ending| Promise { films, ending });
    }

    /// A film is open.
    pub(super) fn keep_promise(&mut self) {
        let Some(present) = self.list.present() else { return };
        if let Some(promise) = self.promise.take_if(|promise| promise.films.contains(&present)) {
            self.armed = Some(Armed { ending: promise.ending, with_films: true, at: None });
        }
    }

    /// No film follows any more.
    pub(super) fn list_is_over(&mut self, out: &mut Vec<Effect>) {
        if let Some(Armed { ending: Ending::Power(_), at, .. }) = &mut self.armed {
            at.get_or_insert(self.now + COUNTDOWN);
            return;
        }
        let this_time = self.armed.take().map(|armed| armed.ending);
        let after = match this_time {
            Some(Ending::After(after)) => after,
            _ => self.choices.get(Setting::After),
        };
        match after {
            after::CLOSE => out.push(Effect::Quit),
            after::NEXT if self.list.is_alone() && self.can_change_film(1) => {
                out.push(Effect::FindNeighbour(1))
            }
            _ => {
                self.rests_since = Some(self.now);
                if let Some(waiting) = self.list.waiting(true) {
                    self.ask_to_choose(waiting);
                }
            }
        }
    }

    // The countdown.

    /// What Windows is going to do, and when.
    pub(super) fn countdown(&self) -> Option<(PowerAction, i64)> {
        match self.armed? {
            Armed { ending: Ending::Power(action), at: Some(at), .. } => Some((action, at)),
            _ => None,
        }
    }

    pub fn counts_down(&self) -> bool {
        self.countdown().is_some()
    }

    /// Whoever does anything is there, so nothing happens to the PC. `true` when the event has said no more than that.
    pub(super) fn calls_off(&mut self, event: &Event) -> bool {
        use Event as E;
        use PagesEvent as P;
        if !self.counts_down() {
            return false;
        }
        let is_all = match event {
            E::Key { .. } | E::Pressed(..) | E::RightClicked(_) | E::Wheel(..) => true,
            E::Pages(P::Key { .. } | P::Pressed(_) | P::Wheel(_)) => true,
            E::Button(_) | E::SeekTo(_) | E::Touched => true,
            // These are wanted besides. A button that comes up has gone down before the countdown.
            E::Released(_) | E::Pages(P::Closed) => false,
            E::Command(_) | E::Ending(_) | E::Expecting | E::Given(_) | E::Opening(_) => false,
            _ => return false,
        };
        self.arm(None);
        self.notice("やめました");
        if is_all {
            self.input_at = self.now;
            // The letter of the key, and a second click, would mean something of their own.
            (self.key_was_used, self.click) = (true, None);
        }
        is_all
    }

    /// Nobody was there up to the end. This runs only when time passes and nothing else has happened: every other event
    /// that has arrived by then comes first.
    pub(super) fn end_countdown(&mut self, out: &mut Vec<Effect>) {
        if let Some((action, _)) = self.countdown().filter(|(_, at)| *at <= self.now) {
            self.armed = None;
            out.push(Effect::Power(action));
        }
    }
}
