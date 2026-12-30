// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The interface driven through its events, against the demo core and a clock that only moves when told to.

mod ending;
mod export;
mod films;
mod keys;
mod lack;
mod menu;
mod pages;
mod parts;
mod picture;
mod playing;
mod pointer;
mod sheets;
mod tracks;

use super::actions::Command;
use super::choices::Setting;
use super::events::{Effect, Event};
use super::keys::Modifiers;
use super::rehearsal::Rehearsal;
use super::scene::{Layer, LayerId, Op, Point, Rect, RoughMeasure, Size};
use super::view::scene;
use super::*;
use crate::core::demo::DemoFile;
use crate::core::{Core, PlayState};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_OEM_3, VK_OEM_4, VK_OEM_6};

/// The signs of an American keyboard, as far as the tests need them.
fn sign(key: VIRTUAL_KEY) -> Option<char> {
    [(VK_OEM_3, '`'), (VK_OEM_4, '['), (VK_OEM_6, ']')]
        .iter()
        .find(|(known, _)| *known == key)
        .map(|(_, c)| *c)
}

impl Rehearsal {
    fn sized(w: f32, h: f32) -> Rehearsal {
        Rehearsal::new(Rc::new(RoughMeasure), sign, Size { w, h }, 1.0, DemoFile::default())
    }

    /// A window of 1600 x 900 with the pointer outside.
    fn window() -> Rehearsal {
        Rehearsal::sized(1600.0, 900.0)
    }

    /// Two seconds into a video of 2:15 that plays.
    fn playing() -> Rehearsal {
        Rehearsal::playing_film("demo.mkv")
    }

    fn playing_film(name: &str) -> Rehearsal {
        let mut player = Rehearsal::window();
        player.open(name);
        player.wait(2120);
        player
    }

    fn layer(&self, id: LayerId) -> Layer {
        scene(&self.ui).into_iter().find(|layer| layer.id == id).unwrap()
    }

    fn shows(&self, id: LayerId) -> bool {
        self.layer(id).opacity > 0.0
    }

    fn text(&self, id: LayerId) -> String {
        let words = |op: &Op| match op {
            Op::Text(text) => Some(text.spans.iter().map(|span| span.text.clone()).collect::<String>()),
            Op::Paragraph(paragraph) => Some(paragraph.text.clone()),
            Op::Block(block) => Some(block.text.clone()),
            _ => None,
        };
        self.layer(id).ops.iter().filter_map(words).collect::<Vec<_>>().join("|")
    }

    /// What the line at the top left says.
    fn says(&self) -> String {
        self.text(LayerId::Toast)
    }

    fn click(&mut self, x: f32, y: f32) -> Vec<Effect> {
        let mut effects = self.move_to(x, y);
        effects.extend(self.press(x, y));
        effects.extend(self.wait(60));
        effects.extend(self.release(x, y));
        effects
    }

    fn click_on(&mut self, place: Rect) -> Vec<Effect> {
        let at = place.middle();
        self.click(at.x, at.y)
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) -> Vec<Effect> {
        let mut effects = self.move_to(from.0, from.1);
        effects.extend(self.press(from.0, from.1));
        for step in 1..=10 {
            let share = step as f32 / 10.0;
            let at = (from.0 + (to.0 - from.0) * share, from.1 + (to.1 - from.1) * share);
            effects.extend(self.move_to(at.0, at.1));
            effects.extend(self.wait(20));
        }
        effects.extend(self.release(to.0, to.1));
        effects
    }

    fn wheel(&mut self, notches: f32) -> Vec<Effect> {
        self.send(Event::Wheel(notches, Modifiers::default()))
    }

    fn is_paused(&self) -> bool {
        self.core.snapshot().state == PlayState::Paused
    }

    fn seconds(&self) -> f64 {
        self.ui.position() as f64 / 1e9
    }

    fn volume(&self) -> i32 {
        self.ui.choices().get(Setting::Volume)
    }

    /// The name of the film that was opened last.
    fn film(&self) -> String {
        self.ui.film().map(|film| film.name()).unwrap_or_default()
    }
}

fn fullscreen_calls(effects: &[Effect]) -> Vec<bool> {
    effects.iter().filter_map(|e| if let Effect::Fullscreen(on) = e { Some(*on) } else { None }).collect()
}

const PICTURE: (f32, f32) = (800.0, 400.0);
