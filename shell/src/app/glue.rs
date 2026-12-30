// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Between the words of the interface and those of the parts that carry them out.

use crate::folder::{SOUNDS, VIDEOS};
use crate::sound::{self, Channels, Shape, Sound};
use crate::ui::actions::{Command, PowerAction};
use crate::ui::choices::{Device, Setting, channels};
use crate::ui::events::SoundShape;
use koma_kit::media_controls::Key;
use koma_kit::{association, power};
use std::path::Path;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::SystemServices::*;

pub const POWER: [PowerAction; 6] = {
    use PowerAction::*;
    [Sleep, Hibernate, ShutDown, SignOut, Lock, MonitorOff]
};

pub fn power_action(action: PowerAction) -> power::Action {
    match action {
        PowerAction::Sleep => power::Action::Sleep,
        PowerAction::Hibernate => power::Action::Hibernate,
        PowerAction::ShutDown => power::Action::ShutDown,
        PowerAction::SignOut => power::Action::SignOut,
        PowerAction::Lock => power::Action::Lock,
        PowerAction::MonitorOff => power::Action::MonitorOff,
    }
}

/// Media keys the player handles itself. The volume keys belong to Windows.
pub fn app_command(command: u32) -> Option<Command> {
    Some(match APPCOMMAND_ID(command) {
        APPCOMMAND_MEDIA_PLAY_PAUSE => Command::TogglePlay,
        APPCOMMAND_MEDIA_PLAY => Command::Play,
        APPCOMMAND_MEDIA_PAUSE => Command::Pause,
        APPCOMMAND_MEDIA_STOP => Command::Stop,
        APPCOMMAND_MEDIA_NEXTTRACK => Command::Neighbour(1),
        APPCOMMAND_MEDIA_PREVIOUSTRACK => Command::Neighbour(-1),
        APPCOMMAND_MEDIA_FAST_FORWARD => Command::Jump(Setting::JumpLarge, 1),
        APPCOMMAND_MEDIA_REWIND => Command::Jump(Setting::JumpLarge, -1),
        _ => return None,
    })
}

/// The same keys as Windows' own media controls tell them. `None` for a place to jump to.
pub fn media_key(key: Key) -> Option<Command> {
    Some(match key {
        Key::Toggle => Command::TogglePlay,
        Key::Play => Command::Play,
        Key::Pause => Command::Pause,
        Key::Stop => Command::Stop,
        Key::Next => Command::Neighbour(1),
        Key::Previous => Command::Neighbour(-1),
        Key::Forward => Command::Jump(Setting::JumpLarge, 1),
        Key::Back => Command::Jump(Setting::JumpLarge, -1),
        Key::Seek(_) => return None,
    })
}

pub fn is_registered() -> bool {
    association::registered(HKEY_CURRENT_USER).is_some()
}

/// Offer the program for films, or take that back.
pub fn register(program: &Path, on: bool) -> Result<(), String> {
    if on {
        association::register(HKEY_CURRENT_USER, program, &VIDEOS, &SOUNDS)
    } else {
        association::unregister(HKEY_CURRENT_USER)
    }
}

/// What can play sound now. Can take a moment.
pub fn sound_devices() -> Vec<Device> {
    let device = |device: sound::Device| Device { id: device.id, name: device.name };
    Sound::devices().into_iter().map(device).collect()
}

/// Percent for the viewer, permille for the sound.
pub fn sound_shape(shape: SoundShape) -> Shape {
    let channels = match shape.channels {
        channels::MONO => Channels::Mono,
        channels::SWAPPED => Channels::Swapped,
        channels::LEFT_ONLY => Channels::LeftOnly,
        channels::RIGHT_ONLY => Channels::RightOnly,
        _ => Channels::AsTheyAre,
    };
    Shape { boost: 10 * shape.boost.max(100) as u32, balance: 10 * shape.balance, channels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_viewer_chooses_for_the_sound_arrives_in_its_units() {
        let plain = SoundShape { boost: 100, balance: 0, channels: channels::AS_THEY_ARE };
        assert_eq!(sound_shape(plain), Shape::default());
        let loud = SoundShape { boost: 300, balance: -25, channels: channels::LEFT_ONLY };
        assert_eq!(sound_shape(loud), Shape { boost: 3000, balance: -250, channels: Channels::LeftOnly });
    }
}
