// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! A PC on which nothing can be played: what it lacks, and what to do about it. Nothing is offered then that would need a
//! film.

use super::layout::{MARGIN, TEXT};
use super::menu::Entry;
use super::scene::{Point, Rect};
use super::{Command, Effect, Ui, words};
use crate::core::Lack;

pub(super) const SENTENCE: f32 = 19.0;
/// Where the drivers are, in Japanese.
const DRIVERS: &str = "https://www.nvidia.com/ja-jp/drivers/";

/// Where the sentence stands, and the way to the drivers below it.
pub(super) struct LackPlaces {
    pub text: Rect,
    pub link: Option<Rect>,
}

impl Ui {
    /// The core has found out that it cannot work here. Whatever was about to open will not.
    pub(super) fn cannot_play(&mut self, lack: Lack) {
        self.closed();
        self.lacks = Some(lack);
        self.sheet = None;
    }

    /// Whether a command would need something that this PC does not have.
    pub(super) fn is_in_vain(&self, command: Command) -> bool {
        self.lacks.is_some() && !command.works_without_films()
    }

    pub(super) fn lack_places(&self) -> Option<LackPlaces> {
        let lack = self.lacks?;
        let width = (self.size.w - 2.0 * MARGIN).clamp(100.0, 680.0);
        let height = self.measure.paragraph_height(words::lack(lack), SENTENCE, width);
        let top = (self.size.h - height - 50.0).max(0.0) * 0.46;
        let text = Rect::new((self.size.w - width) / 2.0, top, width, height);
        // Whoever has no driver at all looks like somebody without a card.
        let link = matches!(lack, Lack::Card | Lack::NewDriver).then(|| {
            let width = self.measure.text_width(words::DRIVERS, TEXT);
            Rect::centered(self.size.w / 2.0, text.y1 + 34.0, width, 20.0)
        });
        Some(LackPlaces { text, link })
    }

    pub(super) fn drivers_at(&self, at: Point) -> bool {
        let link = self.lack_places().and_then(|places| places.link);
        link.is_some_and(|link| link.grown(16.0, 8.0).contains(at))
    }

    /// A press while there is nothing but the sentence.
    pub(super) fn press_lack(&mut self, at: Point, out: &mut Vec<Effect>) -> bool {
        if self.drivers_at(at) {
            out.push(Effect::OpenPage(DRIVERS));
        }
        self.lacks.is_some()
    }

    /// The menu of the player, as far as it makes sense.
    pub(super) fn menu_without_films(&self) -> Vec<Entry> {
        vec![self.item("設定…", Command::ToggleSettings), self.item("終了", Command::Quit)]
    }
}
