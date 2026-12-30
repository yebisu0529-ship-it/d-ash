// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! 補間, 超解像 or DLSS 5 can be missing on this PC although NVIDIA's libraries are there, because of the card or its driver.
//! The word is struck through then, and whoever wants it hears why.

use super::choices::Setting;
use super::{Command, Effect, Ui, words};
use crate::core::Stage;
use crate::time::SECOND;

/// An answer that takes longer is no answer to what the viewer has just asked for. DLSS 5 needs ten seconds and more.
const ANSWER: i64 = 60 * SECOND;

/// Why the core cannot do it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    OldDriver,
    Card,
    /// One of the two, or something else.
    Unknown,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Refusals {
    told: Vec<(Setting, Refusal)>,
    /// The viewer has switched it on at this time.
    asked: Option<(Setting, i64)>,
}

/// What NVIDIA's libraries do.
pub(super) fn is_theirs(setting: Setting) -> bool {
    matches!(setting, Setting::Smooth | Setting::Upscale | Setting::Neural)
}

impl Ui {
    fn stage(&self, setting: Setting) -> Stage {
        match setting {
            Setting::Smooth => self.core.smooth,
            Setting::Upscale => self.core.upscale,
            _ => self.core.neural,
        }
    }

    fn why_not(&self, setting: Setting) -> String {
        let told = self.refusals.told.iter().find(|(known, _)| *known == setting);
        words::refused(setting, told.map_or(Refusal::Unknown, |(_, why)| *why), &self.core.work_gpu)
    }

    /// What to say instead of switching on something that this PC does not offer.
    pub(super) fn refusal_of(&self, command: Command) -> Option<String> {
        let (Command::Next(setting) | Command::Set(setting, 1..)) = command else { return None };
        let is_refused = is_theirs(setting) && self.stage(setting) == Stage::Unavailable;
        (is_refused && self.pages.is_none()).then(|| self.why_not(setting))
    }

    /// The viewer has chosen a level.
    pub(super) fn has_asked(&mut self, setting: Setting) {
        if is_theirs(setting) {
            self.refusals.asked = self.choices.is(setting).then_some((setting, self.now));
        }
    }

    /// The core has tried it in vain.
    pub(super) fn refused(&mut self, setting: Setting, why: Refusal, out: &mut Vec<Effect>) {
        self.refusals.told.retain(|(known, _)| *known != setting);
        self.refusals.told.push((setting, why));
        let is_answer = |asked: &mut (Setting, i64)| asked.0 == setting && self.now - asked.1 < ANSWER;
        if self.refusals.asked.take_if(is_answer).is_none() || self.parts_are_missing() {
            return;
        }
        self.notice(self.why_not(setting));
        // It takes long to find that out, and the core would try it again with every film.
        if setting == Setting::Neural && why != Refusal::Unknown {
            self.choices.set(setting, 0);
            self.act_on(setting, out);
        }
    }
}
