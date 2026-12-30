// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Steps of a script, which plays through the program while somebody works at the PC.

use super::{App, Exporting};
use crate::rehearse::Step;
use crate::time::{self, MS};
use crate::ui::keys::Modifiers;
use crate::ui::menu::{Entry, Mark};
use crate::ui::scene::Layer;
use crate::ui::{Event, view};
use crate::window::Input;
use crate::workers::{Mail, spawn};
use crate::{capture, png, window};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, ShowWindow};

/// The menu that would open now, one entry per line.
pub(super) fn print_menu(entries: &[Entry], depth: usize) {
    let space = "  ".repeat(depth);
    for entry in entries {
        match entry {
            Entry::Line => println!("{space}---"),
            Entry::Item(item) => {
                let mark = match item.mark {
                    Mark::None => " ",
                    Mark::Dot => "•",
                    Mark::Tick => "✓",
                };
                let grey = if item.possible { "" } else { "  (grey)" };
                println!("{space}{mark} {}  {}{grey}", item.text, item.keys);
            }
            Entry::Sub { text, entries } => {
                println!("{space}  {text} >");
                print_menu(entries, depth + 1);
            }
        }
    }
}

impl App {
    pub(super) fn run_script(&mut self) {
        let is_there = self.film_ready || self.ui.has_problem();
        if let Some(script) = self.script.as_mut().filter(|_| is_there) {
            script.film_is_there(time::now());
        }
        let is_done = matches!(self.export, Exporting::No);
        if let Some(script) = self.script.as_mut().filter(|_| is_done) {
            script.nothing_is_exported(time::now());
        }
        while let Some(step) = self.script.as_mut().and_then(|script| script.due(time::now())) {
            match step {
                Step::Input(input) => {
                    self.input(input);
                    // A program that reacts to the pointer also hears when it is gone.
                    while let Some(input) = window::next_input() {
                        self.input(input);
                    }
                }
                Step::Command(command) => self.tell(Event::Command(command)),
                Step::Choose(way) => match self.ui.find_in_menu(&way) {
                    Some(command) => self.tell(Event::Command(command)),
                    None => println!("the menu has no {way} now"),
                },
                Step::Word(text) => {
                    if !self.click_on(&text) {
                        println!("no {text} on screen");
                    }
                }
                Step::Minimize(on) => {
                    let show = if on { SW_SHOWMINNOACTIVE } else { SW_SHOWNOACTIVATE };
                    let _ = unsafe { ShowWindow(self.window.hwnd, show) };
                }
                Step::Capture { file, settings } => {
                    let hwnd = match &self.settings_window {
                        Some(window) if settings => window.hwnd,
                        _ => self.window.hwnd,
                    };
                    let (inbox, hwnd) = (self.inbox.clone(), hwnd.0 as isize);
                    spawn("koma capture", move || {
                        if let Err(e) = capture::inside(HWND(hwnd as *mut _))
                            .and_then(|picture| png::write(&file, &picture))
                        {
                            println!("no capture: {e}");
                        }
                        inbox.post(Mail::Captured);
                    });
                }
                Step::Report => self.report(),
                Step::Ready | Step::Exported => {}
            }
        }
    }

    /// Click on something that is written in one of the two windows. `false` when it is not there.
    pub(super) fn click_on(&mut self, text: &str) -> bool {
        let place = |layers: Vec<Layer>, scale: f32| {
            let at = layers.iter().find_map(|layer| layer.place_of(text))?;
            Some(((at.x * scale).round() as i32, (at.y * scale).round() as i32))
        };
        let click = |(x, y): (i32, i32)| {
            let held = Modifiers::default();
            [Input::PointerMoved(x, y), Input::Pressed(x, y, held), Input::Released(x, y)]
        };
        if let Some(settings) = &self.settings_window
            && let Some(at) = place(view::pages::scene(&self.ui), settings.scale())
        {
            for input in click(at) {
                self.input(Input::InSettings(Box::new(input)));
            }
            return true;
        }
        let Some(at) = place(view::scene(&self.ui), self.window.dpi() as f32 / 96.0) else { return false };
        for input in click(at) {
            self.input(input);
        }
        true
    }

    fn report(&self) {
        println!("{:#?}", self.core.get().map(|core| core.snapshot()));
        let (redraws, attached) = self.overlay.work_done();
        let list = self.ui.list();
        let number = list.present().and_then(|id| list.index_of(id));
        println!("film {:?}, number {number:?} of {} in the list", self.ui.film(), list.len());
        println!("tracks {:?}", self.ui.taste());
        println!(
            "woken {} times, {redraws} layers drawn, overlay {}, sound clock {:?}",
            self.wakes,
            if attached { "attached" } else { "detached" },
            self.sound.clock().map(|(media, _)| media / MS)
        );
    }
}
