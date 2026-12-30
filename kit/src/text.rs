// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Text that other programs have written: UTF-8, UTF-16, or the Shift-JIS of old Japanese programs, and often nothing
//! in it says which.

use windows::Win32::Globalization::{
    MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar, WC_NO_BEST_FIT_CHARS, WideCharToMultiByte,
};
use windows::core::{BOOL, PCSTR};

const SHIFT_JIS: u32 = 932;

/// A whole file.
pub fn decode(bytes: &[u8]) -> String {
    match bytes {
        [0xEF, 0xBB, 0xBF, text @ ..] => String::from_utf8_lossy(text).into_owned(),
        [0xFF, 0xFE, text @ ..] => utf16(text, u16::from_le_bytes),
        [0xFE, 0xFF, text @ ..] => utf16(text, u16::from_be_bytes),
        _ => {
            // The other half of plain letters is zero in UTF-16. A few stray zeros do not make it that.
            let zeros = bytes.iter().filter(|byte| **byte == 0).count();
            // Every line has some of these signs. 一 and the wide space look like letters the wrong way round, but
            // hardly any character looks like one of them.
            let signs = |unit: fn([u8; 2]) -> u16| {
                let units = bytes.as_chunks::<2>().0.iter().map(|pair| unit(*pair));
                units.filter(|unit| matches!(unit, 0x2E | 0x2F | 0x3A | 0x5C | 0x0A | 0x0D)).count()
            };
            let (little, big) = (signs(u16::from_le_bytes), signs(u16::from_be_bytes));
            if zeros * 32 <= bytes.len() || little == big {
                unmarked(bytes)
            } else if little > big {
                utf16(bytes, u16::from_le_bytes)
            } else {
                utf16(bytes, u16::from_be_bytes)
            }
        }
    }
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|pair| unit(*pair));
    char::decode_utf16(units).map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// UTF-8 when most lines are that, else Shift-JIS. One damaged line says nothing about the others.
pub fn unmarked(bytes: &[u8]) -> String {
    if let Ok(text) = str::from_utf8(bytes) {
        return text.into();
    }
    let lines = || bytes.split_inclusive(|byte| *byte == b'\n');
    let (sound, damaged): (Vec<_>, Vec<_>) =
        lines().filter(|line| !line.is_ascii()).partition(|line| str::from_utf8(line).is_ok());
    if sound.len() > damaged.len() {
        lines().map(String::from_utf8_lossy).collect()
    } else {
        shift_jis(bytes)
    }
}

fn shift_jis(bytes: &[u8]) -> String {
    // No character needs more units than bytes.
    let mut units = vec![0; bytes.len()];
    let length =
        unsafe { MultiByteToWideChar(SHIFT_JIS, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut units)) };
    String::from_utf16_lossy(&units[..length.max(0) as usize])
}

/// `None` when Shift-JIS lacks one of the characters.
pub fn to_shift_jis(text: &str) -> Option<Vec<u8>> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut bytes = vec![0; units.len() * 2];
    let mut replaced = BOOL::default();
    let length = unsafe {
        let none = PCSTR::null();
        WideCharToMultiByte(
            SHIFT_JIS,
            WC_NO_BEST_FIT_CHARS,
            &units,
            Some(&mut bytes),
            none,
            Some(&mut replaced),
        )
    };
    bytes.truncate(length.max(0) as usize);
    (!bytes.is_empty() && !replaced.as_bool()).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINES: &str = "#EXTINF:5,夏の終わり\r\nM:\\動画\\第1話.mkv\r\n";

    #[test]
    fn every_usual_encoding_is_recognized() {
        let little: Vec<u8> = LINES.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let big: Vec<u8> = LINES.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let marked = |mark: &[u8], text: &[u8]| [mark, text].concat();
        for bytes in [
            LINES.as_bytes().to_vec(),
            marked(&[0xEF, 0xBB, 0xBF], LINES.as_bytes()),
            marked(&[0xFF, 0xFE], &little),
            marked(&[0xFE, 0xFF], &big),
            little,
            big,
            to_shift_jis(LINES).unwrap(),
        ] {
            assert_eq!(decode(&bytes), LINES, "{bytes:x?}");
        }
    }

    #[test]
    fn characters_that_look_like_letters_the_wrong_way_round() {
        for name in ["一.mkv", "第一話.mkv", "最　一　一.ts", "一\r\n一.mp4\r\n"] {
            let little: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let big: Vec<u8> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
            assert_eq!((decode(&little).as_str(), decode(&big).as_str()), (name, name));
        }
    }

    #[test]
    fn a_damaged_line_costs_only_itself() {
        let mut bytes = LINES.repeat(3).into_bytes();
        bytes.extend(b"\xE3\x81.mkv\0\r\n");
        bytes.extend(LINES.as_bytes());
        let text = decode(&bytes);
        assert_eq!(text.matches("夏の終わり").count(), 4);
        assert_eq!(text.lines().count(), 9);
    }

    #[test]
    fn text_that_shift_jis_cannot_hold_is_not_bent() {
        assert_eq!(to_shift_jis("한국.mkv"), None);
        assert_eq!(to_shift_jis("a\u{301C}b"), None, "a wave dash has only a look-alike there");
    }
}
