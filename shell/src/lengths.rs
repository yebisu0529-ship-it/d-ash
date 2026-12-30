// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! How long films are, as Windows knows it from their files. Good enough for a list, and without opening them.

use crate::place::Place;
use crate::{disk, folder};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::PropertiesSystem::{
    GPS_DEFAULT, IPropertyStore, SHGetPropertyStoreFromParsingName,
};
use windows::core::{GUID, HSTRING};

/// `System.Media.Duration`, in units of 100 ns.
const DURATION: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x64440490_4c8b_11d1_8b70_080036b11a03), pid: 3 };

/// The lengths of files in nanoseconds, as far as Windows knows them. Reads the files, so it belongs on a worker thread.
pub fn of(files: Vec<PathBuf>) -> Vec<(Place, Option<i64>)> {
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let asked = |file: PathBuf| {
        let length = length(&file);
        (Place::File(file), length)
    };
    let found = files.into_iter().map(asked).collect();
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    found
}

fn length(file: &Path) -> Option<i64> {
    // For other files Windows may ask programs that go wherever the file says.
    let is_film = folder::is_video(file) || folder::is_sound(file);
    if !is_film || !disk::may_ask(file) {
        return None;
    }
    let units = unsafe {
        let store: IPropertyStore =
            SHGetPropertyStoreFromParsingName(&HSTRING::from(file), None, GPS_DEFAULT).ok()?;
        u64::try_from(&store.GetValue(&DURATION).ok()?).ok()?
    };
    i64::try_from(units).ok()?.checked_mul(100).filter(|ns| *ns > 0)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A second of silence, small enough to be written down here.
    pub fn silence() -> Vec<u8> {
        let (rate, bytes) = (8000u32, 8000u32);
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        for field in [16u32.to_le_bytes(), [1, 0, 1, 0], rate.to_le_bytes(), rate.to_le_bytes(), [1, 0, 8, 0]]
        {
            wav.extend(field);
        }
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(wav.len() + bytes as usize, 128);
        wav
    }

    #[test]
    fn windows_is_asked_about_films_and_sound_only() {
        let there = |name: &str| PathBuf::from(format!(r"\\lengths.example\d\{name}"));
        of(["a.mkv", "b.library-ms", "c.url", "d.mp3"].map(there).to_vec());
        assert_eq!(disk::tests::asked("lengths.example"), ["a.mkv", "d.mp3"].map(there));
    }

    #[test]
    fn windows_knows_how_long_a_sound_file_is() {
        let file = std::env::temp_dir().join(format!("koma-length-{}.wav", std::process::id()));
        std::fs::write(&file, silence()).unwrap();
        let missing = file.with_extension("mp4");
        let found = of(vec![file.clone(), missing.clone()]);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(found, [(Place::File(file), Some(1_000_000_000)), (Place::File(missing), None)]);
    }
}
