// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Keys: how they are spelled, and which one does what. The table of actions gives every action its keys in two
//! layouts; a [`Keymap`] is one of them together with what the viewer has changed.

use super::actions::{ACTIONS, Action, Command, named};
use crate::program::NAME;
use std::collections::BTreeMap;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// An action has at most this many keys.
pub const KEYS_EACH: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// A key and what is held down with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub key: VIRTUAL_KEY,
    pub held: Modifiers,
}

/// What is printed on a key whose sign differs between keyboards.
pub type Sign = fn(VIRTUAL_KEY) -> Option<char>;

/// Spelling and look of the keys that are neither letters, digits, nor function keys.
const NAMED: [(VIRTUAL_KEY, &str, &str); 33] = [
    (VK_SPACE, "Space", "Space"),
    (VK_RETURN, "Enter", "Enter"),
    (VK_ESCAPE, "Esc", "Esc"),
    (VK_LEFT, "Left", "←"),
    (VK_RIGHT, "Right", "→"),
    (VK_UP, "Up", "↑"),
    (VK_DOWN, "Down", "↓"),
    (VK_HOME, "Home", "Home"),
    (VK_END, "End", "End"),
    (VK_PRIOR, "PageUp", "PageUp"),
    (VK_NEXT, "PageDown", "PageDown"),
    (VK_INSERT, "Insert", "Insert"),
    (VK_DELETE, "Delete", "Delete"),
    (VK_BACK, "Backspace", "Backspace"),
    (VK_TAB, "Tab", "Tab"),
    (VK_PAUSE, "Pause", "Pause"),
    (VK_SCROLL, "ScrollLock", "ScrollLock"),
    (VK_APPS, "Menu", "メニューキー"),
    (VK_NUMPAD0, "Num0", "Num 0"),
    (VK_NUMPAD1, "Num1", "Num 1"),
    (VK_NUMPAD2, "Num2", "Num 2"),
    (VK_NUMPAD3, "Num3", "Num 3"),
    (VK_NUMPAD4, "Num4", "Num 4"),
    (VK_NUMPAD5, "Num5", "Num 5"),
    (VK_NUMPAD6, "Num6", "Num 6"),
    (VK_NUMPAD7, "Num7", "Num 7"),
    (VK_NUMPAD8, "Num8", "Num 8"),
    (VK_NUMPAD9, "Num9", "Num 9"),
    (VK_ADD, "Num+", "Num +"),
    (VK_SUBTRACT, "Num-", "Num −"),
    (VK_MULTIPLY, "Num*", "Num ×"),
    (VK_DIVIDE, "Num/", "Num ÷"),
    (VK_DECIMAL, "Num.", "Num ."),
];

/// These carry other signs on other keyboards. They are spelled as on a US one.
const SIGNS: [(VIRTUAL_KEY, &str); 12] = [
    (VK_OEM_1, ";"),
    (VK_OEM_PLUS, "="),
    (VK_OEM_COMMA, ","),
    (VK_OEM_MINUS, "-"),
    (VK_OEM_PERIOD, "."),
    (VK_OEM_2, "/"),
    (VK_OEM_3, "`"),
    (VK_OEM_4, "["),
    (VK_OEM_5, "\\"),
    (VK_OEM_6, "]"),
    (VK_OEM_7, "'"),
    (VK_OEM_102, "Oem102"),
];

fn read_key(name: &str) -> Option<VIRTUAL_KEY> {
    let named = NAMED.iter().find(|(_, spelled, _)| spelled.eq_ignore_ascii_case(name)).map(|(key, ..)| *key);
    let sign = || SIGNS.iter().find(|(_, spelled)| spelled.eq_ignore_ascii_case(name)).map(|(key, _)| *key);
    let single = || {
        let byte = *name.as_bytes().first().filter(|b| name.len() == 1 && b.is_ascii_alphanumeric())?;
        Some(VIRTUAL_KEY(byte.to_ascii_uppercase() as u16))
    };
    let numbered = |prefix: &str, first: u16, most: u16| {
        let number = name.strip_prefix(prefix)?.parse::<u16>().ok()?;
        (1..=most).contains(&number).then(|| VIRTUAL_KEY(first + number - 1))
    };
    named
        .or_else(sign)
        .or_else(single)
        .or_else(|| numbered("F", VK_F1.0, 24))
        .or_else(|| numbered("Key", 1, 255))
}

impl Chord {
    pub const fn plain(key: VIRTUAL_KEY) -> Chord {
        Chord { key, held: Modifiers { ctrl: false, shift: false, alt: false } }
    }

    /// `Ctrl+Shift+Num+`, as in the table of actions and in the settings file.
    pub fn read(text: &str) -> Option<Chord> {
        let (mut held, mut rest) = (Modifiers::default(), text);
        while let Some((word, after)) = rest.split_once('+').filter(|(_, after)| !after.is_empty()) {
            match word.to_ascii_lowercase().as_str() {
                "ctrl" => held.ctrl = true,
                "shift" => held.shift = true,
                "alt" => held.alt = true,
                _ => break,
            }
            rest = after;
        }
        Some(Chord { key: read_key(rest)?, held })
    }

    fn with_held(self, key: String) -> String {
        let Modifiers { ctrl, shift, alt } = self.held;
        let held = [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")];
        held.iter().filter(|(down, _)| *down).map(|(_, name)| *name).collect::<String>() + &key
    }

    /// The number of a letter, a digit, or a function key as text.
    fn plain_name(self) -> Option<String> {
        match self.key.0 {
            code @ (0x30..=0x39 | 0x41..=0x5A) => Some((code as u8 as char).to_string()),
            code if (VK_F1.0..=VK_F24.0).contains(&code) => Some(format!("F{}", code - VK_F1.0 + 1)),
            _ => None,
        }
    }

    pub fn spell(self) -> String {
        let named =
            NAMED.iter().find(|(key, ..)| *key == self.key).map(|(_, spelled, _)| spelled.to_string());
        let sign = || SIGNS.iter().find(|(key, _)| *key == self.key).map(|(_, spelled)| spelled.to_string());
        let name = self.plain_name().or(named).or_else(sign).unwrap_or_else(|| format!("Key{}", self.key.0));
        self.with_held(name)
    }

    /// As the viewer sees it on this keyboard.
    pub fn show(self, sign: Sign) -> String {
        let named = NAMED.iter().find(|(key, ..)| *key == self.key).map(|(_, _, shown)| shown.to_string());
        let printed = || sign(self.key).map(|c| c.to_string());
        let name = self.plain_name().or(named).or_else(printed).unwrap_or_else(|| self.key_alone().spell());
        self.with_held(name)
    }

    fn key_alone(self) -> Chord {
        Chord::plain(self.key)
    }

    /// Whether this is only something that is held down with other keys.
    pub fn is_modifier(self) -> bool {
        let modifiers = [
            VK_SHIFT,
            VK_CONTROL,
            VK_MENU,
            VK_LSHIFT,
            VK_RSHIFT,
            VK_LCONTROL,
            VK_RCONTROL,
            VK_LMENU,
            VK_RMENU,
            VK_LWIN,
            VK_RWIN,
        ];
        modifiers.contains(&self.key)
    }
}

/// Keys as the table and the settings file list them.
pub fn read_list(text: &str) -> Vec<Chord> {
    text.split_whitespace().filter_map(Chord::read).take(KEYS_EACH).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Koma,
    /// The default keys of MPC-HC. What it does not know lies on keys that are free there.
    Mpc,
}

impl Layout {
    /// With their names in the settings file and on screen.
    pub const ALL: [(Layout, &str, &str); 2] = [(Layout::Koma, "koma", NAME), (Layout::Mpc, "mpc", "MPC")];

    fn keys(self, action: &Action) -> Vec<Chord> {
        read_list(match self {
            Layout::Koma => action.koma,
            Layout::Mpc => action.mpc,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keymap {
    pub layout: Layout,
    /// Actions that have other keys than in the layout, by name.
    changed: BTreeMap<&'static str, Vec<Chord>>,
}

impl Keymap {
    pub fn keys(&self, action: &Action) -> Vec<Chord> {
        if let Some(keys) = self.changed.get(action.name) {
            return keys.clone();
        }
        // A key that the viewer has given to another action is gone here.
        let given_away = |key: &Chord| self.changed.values().any(|keys| keys.contains(key));
        self.layout.keys(action).into_iter().filter(|key| !given_away(key)).collect()
    }

    pub fn action(&self, chord: Chord) -> Option<&'static Action> {
        ACTIONS.iter().find(|action| self.keys(action).contains(&chord))
    }

    /// The first key for a command, if there is an action for it and it has one.
    pub fn key_for(&self, command: Command) -> Option<Chord> {
        let action = ACTIONS.iter().find(|action| action.command == command)?;
        self.keys(action).first().copied()
    }

    fn change(&mut self, action: &'static Action, keys: Vec<Chord>) {
        self.changed.remove(action.name);
        if keys != self.keys(action) {
            self.changed.insert(action.name, keys);
        }
    }

    /// Put a key in the place of the one at `slot`, or add it when nothing is there. An action that has the key already
    /// keeps all of its keys. Returns the action that has lost it.
    pub fn give(&mut self, action: &'static Action, slot: usize, chord: Chord) -> Option<&'static Action> {
        let mut keys = self.keys(action);
        if keys.contains(&chord) {
            return None;
        }
        let loser = self.action(chord);
        if let Some(loser) = loser {
            let left = self.keys(loser).into_iter().filter(|key| *key != chord).collect();
            self.change(loser, left);
        }
        if slot < keys.len() {
            keys[slot] = chord;
        } else if keys.len() < KEYS_EACH {
            keys.push(chord);
        }
        self.change(action, keys);
        loser
    }

    pub fn take(&mut self, action: &'static Action, slot: usize) {
        let mut keys = self.keys(action);
        if slot < keys.len() {
            keys.remove(slot);
            self.change(action, keys);
        }
    }

    #[cfg(test)]
    pub fn is_changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// The name of every changed action and its keys, for the settings file.
    pub fn changes(&self) -> impl Iterator<Item = (&'static str, String)> {
        let spell = |keys: &Vec<Chord>| keys.iter().map(|key| key.spell()).collect::<Vec<_>>().join(" ");
        self.changed.iter().map(move |(name, keys)| (*name, spell(keys)))
    }

    /// Take over a line that [`Keymap::changes`] has written.
    pub fn read_change(&mut self, name: &str, keys: &str) {
        if let Some(action) = named(name) {
            self.changed.insert(action.name, read_list(keys));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::choices::Setting;
    use super::*;

    pub fn us_sign(key: VIRTUAL_KEY) -> Option<char> {
        SIGNS.iter().find(|(known, _)| *known == key).and_then(|(_, sign)| sign.chars().next())
    }

    fn command(layout: Layout, key: &str) -> Option<Command> {
        let keymap = Keymap { layout, ..Keymap::default() };
        keymap.action(Chord::read(key).unwrap()).map(|action| action.command)
    }

    #[test]
    fn keys_keep_their_spelling() {
        for text in
            ["Ctrl+Shift+Num+", "Num-", "Alt+`", "F11", "Ctrl+,", "\\", "Oem102", "Shift+A", "7", "Key93x"]
        {
            let chord = Chord::read(text);
            assert_eq!(chord.map(Chord::spell).as_deref(), (text != "Key93x").then_some(text));
        }
        assert_eq!(Chord::read("ctrl+pageup").unwrap().spell(), "Ctrl+PageUp");
        assert_eq!(Chord::read("Ctrl+"), None);
        assert_eq!(Chord::plain(VIRTUAL_KEY(0xE9)).spell(), "Key233");
        assert_eq!(Chord::read("Key233"), Some(Chord::plain(VIRTUAL_KEY(0xE9))));
    }

    #[test]
    fn keys_look_like_those_on_the_keyboard() {
        let japanese = |key| if key == VK_OEM_3 { Some('@') } else { us_sign(key) };
        let shown = |text: &str| Chord::read(text).unwrap().show(japanese);
        assert_eq!(
            [shown("Alt+`"), shown("Ctrl+Left"), shown("Num-"), shown("K")],
            ["Alt+@", "Ctrl+←", "Num −", "K"]
        );
    }

    #[test]
    fn every_key_in_the_table_exists_and_does_one_thing() {
        for layout in [Layout::Koma, Layout::Mpc] {
            let mut seen: Vec<(Chord, &str)> = Vec::new();
            for action in ACTIONS {
                let spelled = if layout == Layout::Koma { action.koma } else { action.mpc };
                assert_eq!(layout.keys(action).len(), spelled.split_whitespace().count(), "{}", action.name);
                for key in layout.keys(action) {
                    let other = seen.iter().find(|(known, _)| *known == key);
                    assert!(other.is_none(), "{layout:?} {}: {} and {other:?}", key.spell(), action.name);
                    seen.push((key, action.name));
                }
            }
        }
    }

    #[test]
    fn every_action_has_a_name_and_a_command_of_its_own() {
        for (index, action) in ACTIONS.iter().enumerate() {
            let others = || ACTIONS[index + 1..].iter();
            assert!(
                others().all(|other| other.name != action.name && other.label != action.label),
                "{}",
                action.name
            );
            assert!(others().all(|other| other.command != action.command), "{}", action.name);
        }
    }

    #[test]
    fn the_two_layouts() {
        use Layout::{Koma, Mpc};
        assert_eq!(command(Koma, "Left"), Some(Command::Jump(Setting::Jump, -1)));
        assert_eq!(command(Koma, "Ctrl+Left"), Some(Command::Jump(Setting::JumpLarge, -1)));
        assert_eq!(command(Mpc, "Ctrl+Left"), Some(Command::Step(-1)));
        assert_eq!(command(Koma, "S"), Some(Command::Next(Setting::Smooth)));
        assert_eq!(command(Mpc, "S"), Some(Command::NextSubtitles(1)));
        assert_eq!(command(Koma, "Delete"), None);
        assert_eq!(command(Koma, "Ctrl+F"), None, "a letter with Ctrl is not the letter");
    }

    #[test]
    fn a_key_that_goes_to_another_action_is_lost_to_the_first_one() {
        let (play, mute) = (named("play").unwrap(), named("mute").unwrap());
        let m = Chord::read("M").unwrap();
        let mut keymap = Keymap::default();
        assert_eq!(keymap.give(play, 1, m).map(|loser| loser.name), Some("mute"));
        assert_eq!(keymap.keys(play), read_list("Space M"));
        assert!(keymap.keys(mute).is_empty());
        assert_eq!(keymap.action(m).unwrap().name, "play");
        // One that was given a key of its own can lose it as well.
        let q = Chord::read("Q").unwrap();
        assert!(keymap.give(mute, 0, q).is_none());
        assert_eq!(keymap.give(play, 2, q).map(|loser| loser.name), Some("mute"));
        assert!(keymap.keys(mute).is_empty() && keymap.keys(play).len() == 3);
        assert!(keymap.give(play, 3, Chord::read("X").unwrap()).is_none());
        assert_eq!(keymap.keys(play).len(), 3, "no fourth key");
    }

    #[test]
    fn a_key_that_the_action_has_already_changes_nothing() {
        let play = named("play").unwrap();
        let mut keymap = Keymap::default();
        keymap.read_change("play", "Space K X");
        let before = keymap.clone();
        for slot in 0..3 {
            for key in ["Space", "K", "X"] {
                assert!(keymap.give(play, slot, Chord::read(key).unwrap()).is_none());
                assert_eq!(keymap, before, "{key} in place {slot}");
            }
        }
    }

    #[test]
    fn what_is_as_in_the_layout_again_is_no_change() {
        let stop = named("stop").unwrap();
        let mut keymap = Keymap::default();
        keymap.give(stop, 0, Chord::read("X").unwrap());
        assert_eq!(keymap.changes().collect::<Vec<_>>(), [("stop", "X".to_string())]);
        keymap.take(stop, 0);
        assert!(!keymap.is_changed());
        keymap.take(named("mute").unwrap(), 0);
        assert_eq!(keymap.changes().collect::<Vec<_>>(), [("mute", String::new())]);
        let mut read = Keymap::default();
        read.read_change("mute", "");
        read.read_change("no such action", "X");
        assert_eq!(read, keymap);
    }

    #[test]
    fn changes_stay_when_the_layout_changes() {
        let mut keymap = Keymap::default();
        keymap.give(named("export").unwrap(), 0, Chord::read("S").unwrap());
        keymap.layout = Layout::Mpc;
        assert_eq!(keymap.action(Chord::read("S").unwrap()).unwrap().name, "export");
        assert!(keymap.keys(named("next-subtitles").unwrap()).is_empty(), "S meant this in MPC");
    }
}
