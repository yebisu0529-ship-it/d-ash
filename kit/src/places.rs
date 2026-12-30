// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What a piece of text can name: a file or an address.

use crate::text;

/// Windows has no longer names, and nobody serves longer addresses.
const LONGEST: usize = 32_767;
/// The beginnings of addresses that lead to a server. FFmpeg knows others, like `cache:` and `concat:`, and behind those
/// can be any file, also one on another computer.
const SERVERS: [&str; 19] = [
    "http", "https", "ftp", "rtmp", "rtmpe", "rtmps", "rtmpt", "rtmpte", "rtmpts", "rtsp", "rtsps", "rtp",
    "srtp", "udp", "tcp", "tls", "mms", "mmsh", "mmst",
];

/// The `https` of `https://...`. The letter of a drive is none.
pub fn scheme(text: &str) -> Option<&str> {
    let (scheme, rest) = text.split_once("://")?;
    let usual = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    let named = scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(usual)
        && !rest.is_empty();
    named.then_some(scheme)
}

/// An address of something on a server, ready to be asked for.
pub fn address(text: &str) -> Option<String> {
    let scheme = scheme(text)?;
    let on_server = SERVERS.iter().any(|known| scheme.eq_ignore_ascii_case(known));
    let good = on_server && text.len() <= LONGEST && !text.contains(char::is_control);
    good.then(|| text.replace(' ', "%20"))
}

/// The name of the file that `file:///M:/a%20b.mkv` means, in the way Windows writes it.
pub fn of_file_address(text: &str) -> Option<String> {
    let head = text.get(..5).filter(|head| head.eq_ignore_ascii_case("file:"))?;
    let path = percent_decoded(&text[head.len()..]).replace('/', "\\");
    let name = path.trim_start_matches('\\');
    let slashes = path.len() - name.len();
    let here = name.split_once('\\').filter(|(host, _)| host.eq_ignore_ascii_case("localhost"));
    let name = here.map_or(name, |(_, name)| name);
    let [drive, b':' | b'|', ..] = name.as_bytes() else {
        // `file://server/share` has two slashes. Some programs write the two of Windows behind them.
        let server = here.is_none() && matches!(slashes, 2 | 4..);
        return Some(format!("{}{name}", if server { r"\\" } else { r"\" }));
    };
    drive.is_ascii_alphabetic().then(|| format!("{}:{}", *drive as char, &name[2..]))
}

/// Whether a file could be called that.
pub fn is_possible(name: &str) -> bool {
    let name = name.strip_prefix(r"\\?\").unwrap_or(name);
    let forbidden = |c: char| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*');
    let only_dots = name.trim_matches(['.', '\\', '/', ' ']).is_empty();
    // The only colon follows the letter of the drive.
    !only_dots && !name.contains(forbidden) && name.rfind(':').is_none_or(|at| at == 1)
}

/// `a b` becomes `a%20b`, for a place in an address.
pub fn percent_encoded(text: &str) -> String {
    let usual = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~');
    text.bytes()
        .map(|byte| if usual(byte) { (byte as char).into() } else { format!("%{byte:02X}") })
        .collect()
}

/// `%41` becomes `A`. A lone `%` stays.
pub fn percent_decoded(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        let digit = |at: usize| after.get(at).and_then(|digit| (*digit as char).to_digit(16));
        if let (b'%', Some(high), Some(low)) = (first, digit(0), digit(1)) {
            bytes.push((high * 16 + low) as u8);
            rest = &after[2..];
        } else {
            bytes.push(*first);
            rest = after;
        }
    }
    text::unmarked(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_other_places_are_addresses() {
        assert_eq!(address("https://example.com/a b.mp4").as_deref(), Some("https://example.com/a%20b.mp4"));
        assert_eq!(address("rtmp://example.com/live").as_deref(), Some("rtmp://example.com/live"));
        for other in
            ["C://a.mkv", "file:///C:/a.mkv", "://a", "https://", "a b://c", "https://a/\nb", "a.mkv"]
        {
            assert_eq!(address(other), None, "{other}");
        }
        // FFmpeg would open `//example.com/films/a.mkv`, and that is a file.
        for other in ["cache", "concat", "async", "shared", "crypto", "subfile", "data", "fd", "pipe"] {
            assert_eq!(address(&format!("{other}://example.com/films/a.mkv")), None, "{other}");
        }
    }

    #[test]
    fn every_way_of_writing_a_file_address_means_the_same_file() {
        for text in [
            "file:///M:/%E5%8B%95%E7%94%BB/a%20b.mkv",
            "file:///M:/%93%AE%89%E6/a b.mkv",
            "file://localhost/M:/動画/a b.mkv",
            "FILE:/M|/動画/a b.mkv",
            "file://M:\\動画\\a b.mkv",
        ] {
            assert_eq!(of_file_address(text).as_deref(), Some("M:\\動画\\a b.mkv"), "{text}");
        }
        for text in ["file://nas/films/a.mkv", "file:////nas/films/a.mkv", "file://///nas/films/a.mkv"] {
            assert_eq!(of_file_address(text).as_deref(), Some(r"\\nas\films\a.mkv"), "{text}");
        }
        assert_eq!(of_file_address("file:///home/a.mkv").as_deref(), Some(r"\home\a.mkv"));
        assert_eq!(of_file_address("fil"), None);
        assert_eq!(of_file_address("動画.mkv"), None);
    }

    #[test]
    fn what_was_encoded_is_the_same_again() {
        assert_eq!(percent_encoded("D-ash 2&x=夏%"), "D-ash%202%26x%3D%E5%A4%8F%25");
        assert_eq!(percent_decoded(&percent_encoded("D-ash 2&x=夏%")), "D-ash 2&x=夏%");
    }

    #[test]
    fn a_lone_percent_sign_stays() {
        assert_eq!(percent_decoded("100%.mkv %4 %zz %41%"), "100%.mkv %4 %zz A%");
    }
}
