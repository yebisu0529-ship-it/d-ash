// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! `--script`: play a list of steps in a real window that stays behind the others, takes no focus, makes no
//! sound, and closes by itself. Pictures of it come from the compositor, never from the screen.
//!
//! Steps are separated by `;` and count client pixels and milliseconds:
//! `ready; wait 500; move 300 200; click 300 200; right 300 200; wheel -1; leave; key S; key ctrl+E; type 1:30;
//! do next-film; menu 映像/補間/高画質; word あとで; drop a.mkv|b.mkv; minimize; restore; capture bar.png;
//! capture-settings a.png; report`
//!
//! `ready` waits for the film, and `exported` until no export runs. `do` takes the name of an action, and `menu` a way through the menu. `word` clicks on what
//! is written on screen, first in the window of the settings if that is open.

use crate::time::{self, MS, SECOND};
use crate::ui::actions::{Command, named};
use crate::ui::keys::{Chord, Modifiers};
use crate::window::Input;
use std::collections::VecDeque;
use std::path::PathBuf;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

/// A script that gets stuck must not leave a window behind.
const LONGEST: i64 = 90 * SECOND;

pub enum Step {
    Input(Input),
    Command(Command),
    /// The names of menus and of an entry in them.
    Choose(String),
    /// Click on this text.
    Word(String),
    Minimize(bool),
    Capture {
        file: PathBuf,
        /// The settings window instead of the player.
        settings: bool,
    },
    /// Print the state of the core.
    Report,
    /// Wait until the film is open, or until it is clear that it does not open.
    Ready,
    /// Wait until no export runs.
    Exported,
}

enum Line {
    Wait(i64),
    Step(Step),
}

pub struct Script {
    lines: VecDeque<Line>,
    /// `None` while a picture is being taken or a film opens.
    ready_at: Option<i64>,
    awaits_film: bool,
    awaits_export: bool,
    ends_at: i64,
}

impl Script {
    pub fn parse(text: &str) -> Result<Script, String> {
        let mut lines = VecDeque::new();
        for step in text.split(';').map(str::trim).filter(|step| !step.is_empty()) {
            let words: Vec<&str> = step.split_whitespace().collect();
            let number = |index: usize| words.get(index).and_then(|word| word.parse::<i32>().ok());
            let place = || number(1).zip(number(2)).ok_or(format!("two numbers are missing: {step}"));
            let mut input = |input: Input| lines.push_back(Line::Step(Step::Input(input)));
            match words[0] {
                "wait" => {
                    let ms = number(1).ok_or(format!("the time is missing: {step}"))?;
                    lines.push_back(Line::Wait(ms as i64 * MS));
                }
                "move" => place().map(|(x, y)| input(Input::PointerMoved(x, y)))?,
                "leave" => input(Input::PointerLeft),
                "press" => place().map(|(x, y)| input(Input::Pressed(x, y, Modifiers::default())))?,
                "release" => place().map(|(x, y)| input(Input::Released(x, y)))?,
                "right" => place().map(|(x, y)| input(Input::RightClicked(x, y)))?,
                "wheel" => {
                    let notches = number(1).ok_or(format!("a number is missing: {step}"))?;
                    input(Input::Wheel(notches as f32, Modifiers::default()));
                }
                "click" => {
                    let (x, y) = place()?;
                    input(Input::PointerMoved(x, y));
                    input(Input::Pressed(x, y, Modifiers::default()));
                    input(Input::Released(x, y));
                }
                "key" => {
                    let name = words.get(1).ok_or(format!("the key is missing: {step}"))?;
                    let chord = Chord::read(name).ok_or(format!("unknown key: {name}"))?;
                    input(Input::KeyDown { chord, repeat: false });
                    input(Input::KeyUp(chord.key));
                }
                "type" => {
                    for c in step["type".len()..].trim().chars() {
                        // A letter comes after the press of its key.
                        let chord = Chord::read(&c.to_string()).unwrap_or(Chord::plain(VIRTUAL_KEY(0)));
                        input(Input::KeyDown { chord, repeat: false });
                        input(Input::Typed(c));
                        input(Input::KeyUp(chord.key));
                    }
                }
                "do" => {
                    let action = words.get(1).and_then(|name| named(name));
                    let action = action.ok_or(format!("unknown action: {step}"))?;
                    lines.push_back(Line::Step(Step::Command(action.command)));
                }
                "menu" => {
                    lines.push_back(Line::Step(Step::Choose(step["menu".len()..].trim().to_string())));
                }
                "word" => {
                    lines.push_back(Line::Step(Step::Word(step["word".len()..].trim().to_string())));
                }
                "drop" => {
                    let files = step["drop".len()..].split('|').map(|file| PathBuf::from(file.trim()));
                    // On the picture, not on the list.
                    input(Input::Dropped(files.collect(), (1, 1)));
                }
                "minimize" | "restore" => {
                    lines.push_back(Line::Step(Step::Minimize(words[0] == "minimize")));
                }
                "capture" | "capture-settings" => {
                    let file = PathBuf::from(step[words[0].len()..].trim());
                    let settings = words[0] == "capture-settings";
                    lines.push_back(Line::Step(Step::Capture { file, settings }));
                }
                "report" => lines.push_back(Line::Step(Step::Report)),
                "ready" => lines.push_back(Line::Step(Step::Ready)),
                "exported" => lines.push_back(Line::Step(Step::Exported)),
                other => return Err(format!("unknown step: {other}")),
            }
        }
        lines.push_back(Line::Step(Step::Input(Input::Close)));
        let now = time::now();
        let (awaits_film, awaits_export) = (false, false);
        Ok(Script { lines, ready_at: Some(now), awaits_film, awaits_export, ends_at: now + LONGEST })
    }

    /// The next step, if its time has come.
    pub fn due(&mut self, now: i64) -> Option<Step> {
        if now >= self.ends_at {
            self.ends_at = i64::MAX;
            return Some(Step::Input(Input::Close));
        }
        while self.ready_at.is_some_and(|at| at <= now) {
            match self.lines.pop_front()? {
                Line::Wait(ns) => self.ready_at = Some(now + ns),
                Line::Step(step) => {
                    self.awaits_film = matches!(step, Step::Ready);
                    self.awaits_export = matches!(step, Step::Exported);
                    if self.awaits_film || self.awaits_export || matches!(step, Step::Capture { .. }) {
                        self.ready_at = None;
                    }
                    return Some(step);
                }
            }
        }
        None
    }

    pub fn next_step(&self) -> Option<i64> {
        Some(self.ready_at.unwrap_or(self.ends_at).min(self.ends_at))
    }

    pub fn captured(&mut self, now: i64) {
        self.ready_at = Some(now);
    }

    /// The film is open, or it has a problem.
    pub fn film_is_there(&mut self, now: i64) {
        if std::mem::take(&mut self.awaits_film) {
            self.ready_at = Some(now);
        }
    }

    /// No export runs.
    pub fn nothing_is_exported(&mut self, now: i64) {
        if std::mem::take(&mut self.awaits_export) {
            self.ready_at = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn steps_run_in_order_and_the_window_closes_at_the_end() {
        let mut script = Script::parse("move 10 20; wait 100; key S; capture C:/x/a b.png").unwrap();
        let now = script.ready_at.unwrap();
        assert!(matches!(script.due(now), Some(Step::Input(Input::PointerMoved(10, 20)))));
        assert!(script.due(now).is_none(), "waiting");
        let later = now + 100 * MS;
        let s = Chord::read("S").unwrap();
        assert!(matches!(script.due(later), Some(Step::Input(Input::KeyDown { chord, .. })) if chord == s));
        assert!(matches!(script.due(later), Some(Step::Input(Input::KeyUp(key))) if key == s.key));
        let Some(Step::Capture { file, settings: false }) = script.due(later) else { panic!("no picture") };
        assert_eq!(file, Path::new("C:/x/a b.png"));
        assert!(script.due(later + SECOND).is_none(), "until the picture is there");
        script.captured(later + SECOND);
        assert!(matches!(script.due(later + SECOND), Some(Step::Input(Input::Close))));
    }

    #[test]
    fn a_script_can_wait_for_the_film() {
        let mut script = Script::parse("ready; report").unwrap();
        let now = script.ready_at.unwrap();
        assert!(matches!(script.due(now), Some(Step::Ready)));
        assert!(script.due(now + SECOND).is_none());
        script.film_is_there(now + SECOND);
        assert!(matches!(script.due(now + SECOND), Some(Step::Report)));
    }

    #[test]
    fn a_script_can_wait_for_an_export() {
        let mut script = Script::parse("exported; report").unwrap();
        let now = script.ready_at.unwrap();
        assert!(matches!(script.due(now), Some(Step::Exported)));
        script.film_is_there(now + SECOND);
        assert!(script.due(now + SECOND).is_none(), "that is something else");
        script.nothing_is_exported(now + SECOND);
        assert!(matches!(script.due(now + SECOND), Some(Step::Report)));
    }

    #[test]
    fn mistakes_are_named() {
        assert!(Script::parse("jump 3").is_err_and(|e| e.contains("jump")));
        assert!(Script::parse("move 3").is_err());
        assert!(Script::parse("key F99").is_err());
        assert!(Script::parse("do nothing-at-all").is_err());
    }

    #[test]
    fn keys_can_be_combined_and_files_dropped() {
        let mut script = Script::parse("key ctrl+E; drop C:/夏 1.mkv | C:/b.srt; menu 映像/補間/切").unwrap();
        let now = script.ready_at.unwrap();
        let Some(Step::Input(Input::KeyDown { chord, .. })) = script.due(now) else { panic!("no key") };
        assert_eq!(chord.spell(), "Ctrl+E");
        script.due(now);
        let Some(Step::Input(Input::Dropped(files, _))) = script.due(now) else { panic!("nothing dropped") };
        assert_eq!(files, ["C:/夏 1.mkv", "C:/b.srt"].map(PathBuf::from));
        assert!(matches!(script.due(now), Some(Step::Choose(way)) if way == "映像/補間/切"));
    }
}
