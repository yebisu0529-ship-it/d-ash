// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Playlist files, also those of other players.
//!
//! A list can come from anywhere, so nothing in it is taken for granted. What can be neither a file nor an address is
//! left out, and a broken line costs only itself.

use crate::{files, places, text};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, ErrorKind, Read as _};
use std::path::{Component, Path, PathBuf};

/// Nobody has a larger list. A film with the wrong extension is larger, and is not read into memory.
const MOST_BYTES: u64 = 16 << 20;
const MOST_ENTRIES: usize = 100_000;
/// Titles are for one line on the screen.
const LONGEST_TITLE: usize = 500;
/// 31 years. More is a mistake, and would not fit into nanoseconds some day.
pub(crate) const MOST_SECONDS: f64 = 1e9;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    File(PathBuf),
    /// An address like `https://...`.
    Web(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub place: Place,
    pub title: Option<String>,
    pub seconds: Option<f64>,
}

#[derive(Clone, Copy)]
enum Kind {
    M3u8,
    M3u,
    Pls,
    Mpcpl,
    Asx,
    Wpl,
    Xspf,
    Cue,
}

impl Kind {
    fn of(path: &Path) -> Option<Kind> {
        Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "m3u8" => Kind::M3u8,
            "m3u" => Kind::M3u,
            "pls" => Kind::Pls,
            "mpcpl" => Kind::Mpcpl,
            "asx" => Kind::Asx,
            "wpl" => Kind::Wpl,
            "xspf" => Kind::Xspf,
            "cue" => Kind::Cue,
            _ => return None,
        })
    }
}

/// The extensions that [`write`] knows, the usual one first.
pub const WRITTEN: [&str; 4] = ["m3u8", "m3u", "pls", "mpcpl"];

/// Whether [`read`] knows files with this extension. Looks at nothing but the name.
pub fn is_playlist(path: &Path) -> bool {
    Kind::of(path).is_some()
}

/// What a list holds, in its order, and at most 100,000 films. Whether they exist is not looked at. An `.m3u8` can also
/// be a stream (HLS) and no list: then the only entry is the file itself, or none when it leads to another computer. May
/// take long.
pub fn read(path: &Path) -> io::Result<Vec<Entry>> {
    let kind = Kind::of(path).ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "not a playlist"))?;
    let list = std::path::absolute(path)?;
    let mut bytes = Vec::new();
    File::open(&list)?.take(MOST_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(io::Error::new(ErrorKind::InvalidData, "too large for a playlist"));
    }
    Ok(entries(kind, &list, &text::decode(&bytes), &|file| file.exists()))
}

/// `exists` is asked about files in or near the folder of the list only.
fn entries(kind: Kind, list: &Path, text: &str, exists: &dyn Fn(&Path) -> bool) -> Vec<Entry> {
    let drafts: Box<dyn Iterator<Item = Draft>> = match kind {
        Kind::M3u8 | Kind::M3u if is_stream(text) => {
            let stream = Entry { place: Place::File(list.into()), title: None, seconds: None };
            return if pieces_of(text).all(stays_here) { vec![stream] } else { Vec::new() };
        }
        Kind::M3u8 | Kind::M3u => Box::new(m3u(text)),
        Kind::Pls => Box::new(pls(text)),
        Kind::Mpcpl => Box::new(mpcpl(text)),
        // What Windows Media servers send under this name.
        Kind::Asx if !text.contains('<') => Box::new(pls(text)),
        Kind::Asx | Kind::Wpl | Kind::Xspf => Box::new(xml(text)),
        Kind::Cue => Box::new(cue(text)),
    };
    let folder = list.parent().unwrap_or(list);
    drafts.filter_map(|draft| draft.finish(folder, exists)).take(MOST_ENTRIES).collect()
}

/// What a list says about one film, in its own words.
#[derive(Default)]
struct Draft {
    place: String,
    title: String,
    seconds: Option<f64>,
}

impl Draft {
    fn finish(self, folder: &Path, exists: &dyn Fn(&Path) -> bool) -> Option<Entry> {
        let title = one_line(&self.title);
        Some(Entry {
            place: place(&self.place, folder, exists)?,
            title: (!title.is_empty()).then_some(title),
            seconds: self.seconds,
        })
    }
}

fn place(written: &str, folder: &Path, exists: &dyn Fn(&Path) -> bool) -> Option<Place> {
    // Only what surely does not belong to the name: Japanese names can begin with a wide space.
    let name = written.trim_matches(|c: char| c == ' ' || c.is_control());
    let name = name.strip_prefix('"').and_then(|name| name.strip_suffix('"')).unwrap_or(name);
    if let Some(address) = places::address(name) {
        return Some(Place::Web(address));
    }
    if let Some(name) = places::of_file_address(name) {
        return file(&name, folder).map(Place::File);
    }
    let path = file(name, folder)?;
    // VLC writes `a%20b.mkv` for a film beside its list, but a film can be called that as well.
    let decoded = places::percent_decoded(name);
    if decoded != name
        && begins_beside_the_list(name)
        && begins_beside_the_list(&decoded)
        && !exists(&path)
        && let Some(other) = file(&decoded, folder).filter(|other| exists(other))
    {
        return Some(Place::File(other));
    }
    Some(Place::File(path))
}

/// Everything else can be on another computer. Windows signs in there when it is asked about a file, so nobody asks here.
fn begins_beside_the_list(name: &str) -> bool {
    !matches!(Path::new(name).components().next(), Some(Component::Prefix(_) | Component::RootDir))
}

fn file(name: &str, folder: &Path) -> Option<PathBuf> {
    if !places::is_possible(name) {
        return None;
    }
    let path = std::path::absolute(folder.join(name.replace('/', "\\"))).ok()?;
    // `CON` and `COM1` are devices, wherever they are said to be.
    (!path.as_os_str().to_string_lossy().starts_with(r"\\.\")).then_some(path)
}

fn one_line(title: &str) -> String {
    let title: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    title.trim().chars().take(LONGEST_TITLE).collect()
}

/// `83.5`, `1:23` or `0:01:23`. All players write 0 or -1 for a length they do not know.
fn seconds(text: &str) -> Option<f64> {
    let mut total = 0.0;
    for part in text.trim().split(':') {
        let part = part.parse::<f64>().ok().filter(|part| *part >= 0.0)?;
        total = total * 60.0 + part;
    }
    (total > 0.0 && total < MOST_SECONDS).then_some(total)
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    let lines = text.split(['\r', '\n']).map(|line| line.trim_start_matches([' ', '\t', '\u{feff}']));
    lines.filter(|line| !line.is_empty())
}

/// A stream cut into pieces comes as the same kind of file, and is a film.
fn is_stream(text: &str) -> bool {
    let marks = ["#EXT-X-STREAM-INF", "#EXT-X-TARGETDURATION", "#EXT-X-MEDIA-SEQUENCE"];
    lines(text).any(|line| marks.iter().any(|mark| line.starts_with(mark)))
}

/// Everything that a stream names, some of it in the middle of a line: `#EXT-X-MAP:URI="first.mp4",BYTERANGE=...`. What
/// follows the name comes along.
fn pieces_of(stream: &str) -> impl Iterator<Item = &str> {
    lines(stream).flat_map(|line| {
        let is_name = !line.starts_with('#');
        let inside = line.split("URI=").skip(1).map(|rest| rest.trim_start_matches([' ', '"']));
        is_name.then_some(line).into_iter().chain(inside)
    })
}

/// Whether a piece of a stream lies on the web, beside the stream, or on a drive. FFmpeg opens all of them when the stream
/// plays, and `//server/a.ts` or `file://server/a.ts` would make Windows sign in on another computer.
fn stays_here(piece: &str) -> bool {
    let first = piece.split(['/', '\\']).next().unwrap_or_default();
    let scheme = first.split_once(':').map_or("", |(scheme, _)| scheme);
    let on_web = ["http", "https", "data"].iter().any(|known| scheme.eq_ignore_ascii_case(known));
    let leads_away = scheme.len() > 1 || matches!(piece.as_bytes(), [b'/' | b'\\', b'/' | b'\\', ..]);
    on_web || !leads_away
}

fn m3u(text: &str) -> impl Iterator<Item = Draft> {
    let mut about = Draft::default();
    lines(text).filter_map(move |line| {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            // Lists of television stations have `name="a, b"` between the length and the title.
            let mut quoted = false;
            let comma = info.find(|c| {
                quoted ^= c == '"';
                c == ',' && !quoted
            });
            let (length, title) = info.split_at(comma.or_else(|| info.find(',')).unwrap_or(info.len()));
            about.seconds = seconds(length.split(' ').next().unwrap_or_default());
            about.title = title.trim_start_matches(',').into();
            return None;
        }
        (!line.starts_with('#')).then(|| Draft { place: line.into(), ..std::mem::take(&mut about) })
    })
}

/// `File1=...`, `Title1=...`, `Length1=...`
fn pls(text: &str) -> impl Iterator<Item = Draft> {
    let mut films = BTreeMap::<u64, Draft>::new();
    for (key, value) in lines(text).filter_map(|line| line.split_once('=')) {
        let key = key.trim();
        let name = key.trim_end_matches(|c: char| c.is_ascii_digit());
        let Ok(number) = key[name.len()..].parse() else { continue };
        let film = films.entry(number).or_default();
        match name.to_ascii_lowercase().as_str() {
            "file" | "ref" => film.place = value.into(),
            "title" => film.title = value.into(),
            "length" => film.seconds = seconds(value),
            _ => {}
        }
    }
    films.into_values()
}

/// `1,filename,...`, `1,label,...`
fn mpcpl(text: &str) -> impl Iterator<Item = Draft> {
    let mut films = BTreeMap::<u64, Draft>::new();
    for line in lines(text) {
        let mut parts = line.splitn(3, ',');
        let (Some(number), Some(name), Some(value)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Ok(number) = number.trim().parse() else { continue };
        let film = films.entry(number).or_default();
        match name.trim() {
            // The second file of a film only has other sound.
            "filename" if film.place.is_empty() => film.place = value.into(),
            // The page of a video site. The address of the film itself was good for some hours only.
            "ydlSourceURL" => film.place = value.into(),
            "label" => film.title = value.into(),
            "time" => film.seconds = seconds(value),
            _ => {}
        }
    }
    films.into_values()
}

/// The `FILE` lines of a cue sheet: `FILE "a.flac" WAVE`, or without the quotes.
fn cue(text: &str) -> impl Iterator<Item = Draft> {
    lines(text).filter_map(|line| {
        let (word, rest) = line.split_once([' ', '\t'])?;
        let name = match rest.trim().strip_prefix('"') {
            Some(quoted) => quoted.split_once('"')?.0,
            None => rest.trim().rsplit_once([' ', '\t'])?.0,
        };
        word.eq_ignore_ascii_case("file").then(|| Draft { place: name.into(), ..Draft::default() })
    })
}

/// The three lists made of tags. Their names for things do not get in each other's way.
///
/// - ASX: `<entry><title>...</title><ref href="..."/><duration value="0:01:23"/></entry>`
/// - WPL: `<media src="..."/>`
/// - XSPF: `<track><location>...</location><title>...</title><duration>83000</duration></track>`
fn xml(text: &str) -> impl Iterator<Item = Draft> {
    let mut film: Option<Draft> = None;
    let mut words = String::new();
    let milliseconds = |text: &str| seconds(text).map(|number| number / 1000.0);
    // The end of the file is also that of a film without an end.
    pieces(text).map(Some).chain([None]).filter_map(move |piece| match piece {
        None => film.take(),
        Some(Piece::Words(more)) => {
            words.push_str(&more);
            None
        }
        Some(Piece::Begin(name, rest)) => {
            words.clear();
            let value = |name: &str| attribute(rest, name).unwrap_or_default();
            match (name.to_ascii_lowercase().as_str(), &mut film) {
                ("entry" | "track", film) => return film.replace(Draft::default()),
                ("entryref", _) => return Some(Draft { place: value("href"), ..Draft::default() }),
                ("media", _) => {
                    let seconds = milliseconds(&value("duration"));
                    return Some(Draft { place: value("src"), title: value("trackTitle"), seconds });
                }
                // More than one are other places of the same film.
                ("ref", Some(film)) if film.place.is_empty() => film.place = value("href"),
                ("duration", Some(film)) => film.seconds = seconds(&value("value")),
                _ => {}
            }
            None
        }
        Some(Piece::End(name)) => {
            let words = std::mem::take(&mut words);
            match (name.to_ascii_lowercase().as_str(), &mut film) {
                ("entry" | "track", film) => return film.take(),
                ("title", Some(film)) => film.title = words,
                ("location", Some(film)) if film.place.is_empty() => {
                    film.place = if places::scheme(words.trim()).is_some() {
                        words
                    } else {
                        places::percent_decoded(&words)
                    };
                }
                ("duration", Some(film)) => film.seconds = milliseconds(&words).or(film.seconds),
                _ => {}
            }
            None
        }
    })
}

enum Piece<'a> {
    /// The name of a tag, and what else is in it.
    Begin(&'a str, &'a str),
    End(&'a str),
    Words(Cow<'a, str>),
}

/// Every character is looked at once or twice, whatever is missing or never ends.
fn pieces(text: &str) -> impl Iterator<Item = Piece<'_>> {
    fn up_to<'a>(text: &'a str, end: &str) -> (&'a str, &'a str) {
        text.split_once(end).unwrap_or((text, ""))
    }
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            let Some(tag) = rest.strip_prefix('<') else {
                let (words, next) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
                rest = next;
                return (!words.is_empty()).then(|| Piece::Words(plain(words)));
            };
            if let Some(comment) = tag.strip_prefix("!--") {
                rest = up_to(comment, "-->").1;
            } else if let Some(raw) = tag.strip_prefix("![CDATA[") {
                let (words, next) = up_to(raw, "]]>");
                rest = next;
                return Some(Piece::Words(words.into()));
            } else if tag.starts_with(['?', '!']) {
                rest = up_to(tag, ">").1;
            } else {
                let (inside, next) = inside_of_tag(tag);
                rest = next;
                let (inside, ends) = inside.strip_prefix('/').map_or((inside, false), |name| (name, true));
                let inside = inside.trim_end().trim_end_matches('/');
                let (name, more) = inside.split_once(char::is_whitespace).unwrap_or((inside, ""));
                // `vlc:id` is an `id`.
                let name = name.rsplit(':').next().unwrap_or(name);
                return Some(if ends { Piece::End(name) } else { Piece::Begin(name, more) });
            }
        }
    })
}

/// Up to the `>`, and what follows it. A `<` before that means that something is missing here.
fn inside_of_tag(text: &str) -> (&str, &str) {
    let mut quote = None;
    for (at, byte) in text.bytes().enumerate() {
        match (quote, byte) {
            (_, b'<') => return (&text[..at], &text[at..]),
            (None, b'>') => return (&text[..at], &text[at + 1..]),
            (None, b'"' | b'\'') => quote = Some(byte),
            (Some(open), _) if open == byte => quote = None,
            _ => {}
        }
    }
    (text, "")
}

/// The value of `name = "value"`.
fn attribute(tag: &str, wanted: &str) -> Option<String> {
    let mut rest = tag;
    while let Some((before, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let (value, next) = match after.chars().next() {
            Some(quote @ ('"' | '\'')) => after[1..].split_once(quote).unwrap_or((&after[1..], "")),
            _ => after.split_once(char::is_whitespace).unwrap_or((after, "")),
        };
        if before.split_whitespace().next_back().is_some_and(|name| name.eq_ignore_ascii_case(wanted)) {
            return Some(plain(value).into());
        }
        rest = next;
    }
    None
}

/// `&amp;` is `&`. Many programs write the bare character, and that stays.
fn plain(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return text.into();
    }
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        plain.push_str(before);
        let end = after.bytes().take(10).position(|byte| byte == b';');
        let letter = end.and_then(|end| Some((entity(&after[..end])?, &after[end + 1..])));
        let (letter, next) = letter.unwrap_or(('&', after));
        plain.push(letter);
        rest = next;
    }
    plain.push_str(rest);
    plain.into()
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hexadecimal) => u32::from_str_radix(hexadecimal, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)?
        }
    })
}

/// Write a list of the kind that the extension of `path` says, in one step: whatever fails, it is the old or the new
/// file. Films in or below the folder of the list are named from there, so that both can move together. A list that is too
/// large for [`read`] is not written.
pub fn write(path: &Path, entries: &[Entry]) -> io::Result<()> {
    let too_large = || io::Error::new(ErrorKind::InvalidInput, "too large for a playlist");
    if entries.len() > MOST_ENTRIES {
        return Err(too_large());
    }
    let list = std::path::absolute(path)?;
    let folder = list.parent().unwrap_or(&list);
    let contents = match Kind::of(&list) {
        Some(Kind::M3u8) => m3u_of(entries, folder).into_bytes(),
        Some(Kind::M3u) => for_old_programs(&m3u_of(entries, folder)),
        Some(Kind::Pls) => for_old_programs(&pls_of(entries, folder)),
        Some(Kind::Mpcpl) => marked(&mpcpl_of(entries, folder)),
        _ => return Err(io::Error::new(ErrorKind::InvalidInput, "no playlist that can be written")),
    };
    if contents.len() as u64 > MOST_BYTES {
        return Err(too_large());
    }
    files::replace(&list, &contents)
}

/// Shift-JIS, which old players expect, as long as that says the same.
fn for_old_programs(text: &str) -> Vec<u8> {
    text::to_shift_jis(text).filter(|bytes| text::decode(bytes) == text).unwrap_or_else(|| marked(text))
}

/// With the mark that Media Player Classic writes and needs.
fn marked(text: &str) -> Vec<u8> {
    ["\u{feff}", text].concat().into_bytes()
}

impl Entry {
    fn written_place(&self, folder: &Path) -> String {
        match &self.place {
            // Browsers leave line breaks out of addresses, too.
            Place::Web(address) => address.chars().filter(|c| !c.is_control()).collect(),
            Place::File(file) => {
                let file = std::path::absolute(file).unwrap_or_else(|_| file.clone());
                let name = file.strip_prefix(folder).unwrap_or(&file).to_string_lossy().into_owned();
                // The name of a film must not look like a remark, or lose the blank at its beginning.
                if name.starts_with(['#', ' ', '"']) { format!(r".\{name}") } else { name }
            }
        }
    }

    fn written_title(&self) -> Option<String> {
        self.title.as_deref().map(one_line).filter(|title| !title.is_empty())
    }

    fn whole_seconds(&self) -> Option<u64> {
        let known = self.seconds.filter(|seconds| (0.0..MOST_SECONDS).contains(seconds) && *seconds > 0.0);
        known.map(|seconds| seconds.round().max(1.0) as u64)
    }
}

fn m3u_of(entries: &[Entry], folder: &Path) -> String {
    let mut text = String::from("#EXTM3U\r\n");
    for entry in entries {
        let (title, seconds) = (entry.written_title(), entry.whole_seconds());
        if title.is_some() || seconds.is_some() {
            let seconds = seconds.map_or("-1".into(), |seconds| seconds.to_string());
            let _ = write!(text, "#EXTINF:{seconds},{}\r\n", title.unwrap_or_default());
        }
        let _ = write!(text, "{}\r\n", entry.written_place(folder));
    }
    text
}

fn pls_of(entries: &[Entry], folder: &Path) -> String {
    let mut text = String::from("[playlist]\r\n");
    for (number, entry) in (1..).zip(entries) {
        let _ = write!(text, "File{number}={}\r\n", entry.written_place(folder));
        if let Some(title) = entry.written_title() {
            let _ = write!(text, "Title{number}={title}\r\n");
        }
        if let Some(seconds) = entry.whole_seconds() {
            let _ = write!(text, "Length{number}={seconds}\r\n");
        }
    }
    let _ = write!(text, "NumberOfEntries={}\r\nVersion=2\r\n", entries.len());
    text
}

fn mpcpl_of(entries: &[Entry], folder: &Path) -> String {
    let mut text = String::from("MPCPLAYLIST\r\n");
    for (number, entry) in (1..).zip(entries) {
        let _ = write!(text, "{number},type,0\r\n");
        if let Some(title) = entry.written_title() {
            let _ = write!(text, "{number},label,{title}\r\n");
        }
        if let Some(seconds) = entry.whole_seconds() {
            let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
            let _ = write!(text, "{number},time,{hours:02}:{minutes:02}:{seconds:02}\r\n");
        }
        let _ = write!(text, "{number},filename,{}\r\n", entry.written_place(folder));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    fn film(path: impl Into<PathBuf>) -> Entry {
        Entry { place: Place::File(path.into()), title: None, seconds: None }
    }

    fn web(address: &str) -> Entry {
        Entry { place: Place::Web(address.into()), title: None, seconds: None }
    }

    fn about(entry: Entry, title: &str, seconds: f64) -> Entry {
        Entry { title: Some(title.into()), seconds: (seconds > 0.0).then_some(seconds), ..entry }
    }

    /// What a list in the folder `M:\lists` says.
    fn list(name: &str, text: &str) -> Vec<Entry> {
        let path = Path::new(r"M:\lists").join(name);
        entries(Kind::of(&path).unwrap(), &path, text, &|_| false)
    }

    fn files(entries: &[Entry]) -> Vec<String> {
        let name = |entry: &Entry| match &entry.place {
            Place::File(path) => path.to_str().unwrap().to_string(),
            Place::Web(address) => address.clone(),
        };
        entries.iter().map(name).collect()
    }

    #[test]
    fn lists_are_known_by_their_extension() {
        for name in ["a.m3u8", "a.M3U", "a.pls", "a.mpcpl", "a.asx", "a.wpl", "a.xspf", "夏.CUE"] {
            assert!(is_playlist(Path::new(name)), "{name}");
        }
        for name in ["a.mkv", "m3u", "a.m3u.mkv", ""] {
            assert!(!is_playlist(Path::new(name)), "{name}");
        }
        assert!(read(Path::new("a.mkv")).is_err());
        assert!(WRITTEN.iter().all(|extension| is_playlist(&Path::new("a").with_extension(extension))));
    }

    #[test]
    fn a_list_of_mpc_is_read_with_its_titles() {
        let text = "MPCPLAYLIST\r\n\
            1,type,0\r\n1,label,夏祭り, 第1話\r\n1,filename,M:\\動画\\夏 1.mkv\r\n1,filename,M:\\動画\\other sound.mka\r\n\
            1,subtitle,M:\\動画\\夏 1.srt\r\n\
            2,type,0\r\n2,label,A page\r\n2,filename,https://cdn.example/x?expires=1\r\n2,ydlSourceURL,https://site.example/watch?v=1\r\n\
            3,type,2\r\n3,video,@device:pnp:\\\\?\\usb\r\n3,vinput,-1\r\n\
            10,type,0\r\n10,filename,below\\ten.mkv\r\n4,type,0\r\n4,time,00:01:23\r\n4,filename,..\\four.mkv\r\n";
        assert_eq!(
            list("a.mpcpl", text),
            [
                about(film(r"M:\動画\夏 1.mkv"), "夏祭り, 第1話", 0.0),
                about(web("https://site.example/watch?v=1"), "A page", 0.0),
                Entry { seconds: Some(83.0), ..film(r"M:\four.mkv") },
                film(r"M:\lists\below\ten.mkv"),
            ]
        );
    }

    /// Without a mark, in the encoding of the system, and with nothing but the names.
    #[test]
    fn a_list_of_an_old_mpc_is_read_from_shift_jis() {
        let folder = Scratch::new("old-mpc");
        let text =
            "MPCPLAYLIST\r\n1,type,0\r\n1,filename,M:\\動画\\表示.avi\r\n2,type,0\r\n2,filename,ソ連.avi\r\n";
        let path = folder.file("default.mpcpl", text::to_shift_jis(text).unwrap());
        assert_eq!(read(&path).unwrap(), [film(r"M:\動画\表示.avi"), film(folder.path().join("ソ連.avi"))]);
    }

    #[test]
    fn lists_of_winamp_and_of_television_stations_are_read() {
        let text = "#EXTM3U\r\n#EXTINF:83,Artist - Title, live\r\nC:\\Music\\a.mp3\r\n\
            #EXTINF:-1 tvg-id=\"a,b\" group-title=\"ニュース\",Channel 1\r\nhttp://tv.example/1 a.ts\r\n\
            #PLAYLIST:my list\r\n#EXTVLCOPT:network-caching=1000\r\n\
            #EXTINF:12.5\r\n\\\\nas\\films\\b.mkv\r\n\"D:\\quoted name.mp4\"\r\n/films/c.mkv\r\n";
        assert_eq!(
            list("a.m3u", text),
            [
                about(film(r"C:\Music\a.mp3"), "Artist - Title, live", 83.0),
                about(web("http://tv.example/1%20a.ts"), "Channel 1", 0.0),
                Entry { seconds: Some(12.5), ..film(r"\\nas\films\b.mkv") },
                film(r"D:\quoted name.mp4"),
                film(r"M:\films\c.mkv"),
            ]
        );
        let text = "[playlist]\nNumberOfEntries=3\nfile2 = \"b.mkv\"\nTitle1=One = 1\nLength1=61\nFile1=a.mkv\nLength2=-1\nTitle9=nothing\nVersion=2";
        assert_eq!(
            list("a.pls", text),
            [about(film(r"M:\lists\a.mkv"), "One = 1", 61.0), film(r"M:\lists\b.mkv")]
        );
    }

    #[test]
    fn lists_made_of_tags_are_read() {
        let asx = r#"<ASX version = "3.0"><TITLE>The list</TITLE>
            <Entry><Ref href = "M:\a & b's.mkv"/><REF HREF="http://second.example/"/></Entry>
            <!-- <entry><ref href="hidden.mkv"/></entry> -->
            <ENTRY><TITLE>Rock &amp; Roll &#12354;</TITLE><DURATION VALUE="00:01:23.5" /><ref HREF='C:\1 > 0?.mkv'/></ENTRY>
            <entry><title>good</title><duration value="1:00"/><ref href=plain.mkv></entry>
            <entryref href="https://example.com/more.asx"/></ASX>"#;
        assert_eq!(
            list("a.asx", asx),
            [
                film(r"M:\a & b's.mkv"),
                about(film(r"M:\lists\plain.mkv"), "good", 60.0),
                web("https://example.com/more.asx"),
            ]
        );
        assert_eq!(
            list("a.asx", "[Reference]\r\nRef1=http://a.example/1.asf\r\n"),
            [web("http://a.example/1.asf")]
        );

        let wpl = r#"<?wpl version="1.0"?><smil><head><meta name="Generator" content="WMP"/><title>x</title></head>
            <body><seq><media src="..\Music\01 &apos;a&apos;.mp3" cid="{1}"/>
            <media albumTitle="z" src="C:\b.wma" trackTitle="B &amp; b" duration="83000"/></seq></body></smil>"#;
        assert_eq!(
            list("a.wpl", wpl),
            [film(r"M:\Music\01 'a'.mp3"), about(film(r"C:\b.wma"), "B & b", 83.0)]
        );

        let xspf = r#"<?xml version="1.0" encoding="UTF-8"?><playlist xmlns="http://xspf.org/ns/0/" xmlns:vlc="v">
            <title>Playlist</title><trackList>
            <track><location>file:///M:/%E5%8B%95%E7%94%BB/a%20b.mkv</location><title><![CDATA[<夏>]]> 1</title>
            <duration>83500</duration><extension application="vlc"><vlc:id>0</vlc:id></extension></track>
            <track><location>
              sub/c%23d.mkv</location><location>other.mkv</location><title></title></track>
            <track><location>https://example.com/?a=1&amp;b=%20</location></track>
            <track><title>no place</title></track></trackList></playlist>"#;
        assert_eq!(
            list("a.xspf", xspf),
            [
                about(film(r"M:\動画\a b.mkv"), "<夏> 1", 83.5),
                film(r"M:\lists\sub\c#d.mkv"),
                web("https://example.com/?a=1&b=%20"),
            ]
        );
    }

    #[test]
    fn a_cue_sheet_names_its_files() {
        let text = "REM GENRE Rock\nPERFORMER \"A\"\nTITLE \"FILE\"\nFILE \"disc 1.flac\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\nfile C:\\my disc.wav WAVE\nFILE \"broken.wav\n";
        assert_eq!(files(&list("a.cue", text)), [r"M:\lists\disc 1.flac", r"C:\my disc.wav"]);
    }

    #[test]
    fn a_broken_line_costs_only_itself() {
        let text = "first.mkv\n#EXTINF:nonsense\na|b.mkv\n#EXTINF\n..\\..\\\nwhat?.mkv\n\u{1}\nsome: thing\n<html>\n\\\\.\\PhysicalDrive0\nfile://\nfile:///Z:/\0.mkv\nlast.mkv\n";
        assert_eq!(files(&list("a.m3u", text)), [r"M:\lists\first.mkv", r"M:\lists\last.mkv"]);
        let text = "x,y\n1\n,,\n1,filename\n1,filename,a.mkv\n99999999999999999999,filename,b.mkv\n-2,filename,c.mkv\n2,filename,d.mkv";
        assert_eq!(files(&list("a.mpcpl", text)), [r"M:\lists\a.mkv", r"M:\lists\d.mkv"]);
        let text = "<entry><ref href=\"a.mkv/></entry><entry><ref href=\"b.mkv\"/></entry><entry <entry><ref href='c.mkv'/>";
        assert_eq!(files(&list("a.asx", text)), [r"M:\lists\b.mkv", r"M:\lists\c.mkv"]);
    }

    #[test]
    fn a_stream_is_a_film_and_no_list() {
        let folder = Scratch::new("stream");
        let path = folder
            .file("live.m3u8", "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\n0.ts\n");
        assert_eq!(read(&path).unwrap(), [film(path)]);
    }

    #[test]
    fn a_stream_with_pieces_on_another_computer_is_none() {
        let stream = |line: &str| {
            list("live.m3u8", &format!("#EXTM3U\n#EXT-X-TARGETDURATION:6\n{line}\n1.ts\n")).len()
        };
        for good in [
            "0.ts",
            r"below\0.ts",
            r"C:\streams\0.ts",
            "/streams/0.ts",
            "https://cdn.example/a//0.ts",
            "#EXT-X-KEY:METHOD=AES-128,URI=\"data:text/plain;base64,AAAA\"",
            "#EXT-X-MAP:URI=\"first.mp4\",BYTERANGE=\"718@0\"",
            "# See //evil.example/a.ts",
        ] {
            assert_eq!(stream(good), 1, "{good}");
        }
        for bad in [
            "//evil.example/d/0.ts",
            r"\\evil.example\d\0.ts",
            r"/\evil.example\d\0.ts",
            "  //evil.example/d/0.ts",
            "file://evil.example/d/0.ts",
            r"FILE:\\evil.example\d\0.ts",
            "crypto+file://evil.example/d/0.ts",
            "#EXT-X-MAP:URI=\"//evil.example/d/first.mp4\"",
            "#EXT-X-KEY:METHOD=AES-128,URI=\"file://evil.example/d/key\"",
        ] {
            assert_eq!(stream(bad), 0, "{bad}");
        }
    }

    /// VLC writes names like the path of an address. A film can be called that way as well.
    #[test]
    fn nobody_asks_another_computer_about_the_films_of_a_list() {
        let asked = RefCell::new(Vec::new());
        let look = |file: &Path| {
            asked.borrow_mut().push(file.to_str().unwrap().to_string());
            file.ends_with("a b.mkv")
        };
        let read = |written: &str| {
            let found = entries(Kind::M3u8, Path::new(r"M:\lists\a.m3u8"), written, &look);
            (files(&found).concat(), asked.take())
        };
        for (written, meant) in [
            (r"\\evil.example\films\a%20b.mkv", r"\\evil.example\films\a%20b.mkv"),
            ("//evil.example/films/a%20b.mkv", r"\\evil.example\films\a%20b.mkv"),
            (r"\\?\UNC\evil.example\films\a%20b.mkv", r"\\?\UNC\evil.example\films\a%20b.mkv"),
            ("file://evil.example/films/a%20b.mkv", r"\\evil.example\films\a b.mkv"),
            ("cache://evil.example/films/a%20b.mkv", ""),
            // These hide it, and then it is only the odd name of a film beside the list.
            (r"%5C%5Cevil.example%5Cfilms%5Ca%20b.mkv", r"M:\lists\%5C%5Cevil.example%5Cfilms%5Ca%20b.mkv"),
            ("%2F%2Fevil.example/films/a%20b.mkv", r"M:\lists\%2F%2Fevil.example\films\a%20b.mkv"),
            (
                "%5c%5c%3f%5cUNC%5cevil.example%5ca%20b.mkv",
                r"M:\lists\%5c%5c%3f%5cUNC%5cevil.example%5ca%20b.mkv",
            ),
        ] {
            assert_eq!(read(written), (meant.into(), Vec::new()), "{written}");
        }
        let (meant, asked) = read("below%5Ca%20b.mkv");
        assert_eq!(meant, r"M:\lists\below\a b.mkv");
        assert_eq!(asked, [r"M:\lists\below%5Ca%20b.mkv", r"M:\lists\below\a b.mkv"]);
    }

    #[test]
    fn percent_signs_are_resolved_only_when_that_names_a_film() {
        let folder = Scratch::new("percent");
        for name in ["a b.mkv", "c%20d.mkv", "c d.mkv"] {
            folder.file(name, "");
        }
        let path = folder.file("list.m3u8", "#EXTM3U\na%20b.mkv\nc%20d.mkv\ngone%20.mkv\n");
        let expected = ["a b.mkv", "c%20d.mkv", "gone%20.mkv"].map(|name| film(folder.path().join(name)));
        assert_eq!(read(&path).unwrap(), expected);
    }

    /// Names that have something in them that a list uses itself.
    fn difficult(folder: &Path) -> Vec<Entry> {
        let beside = |name: &str| film(folder.join(name));
        vec![
            about(beside("#1, a = b.mkv"), "Title, with = everything #", 83.0),
            beside(" blank.mkv"),
            beside("　全角.mkv"),
            beside("100%25.mkv"),
            about(film(r"M:\動画\ｶﾀｶﾅ 表示 ソ.mkv"), "表示, ソ", 3725.0),
            Entry { seconds: Some(7.0), ..film(r"\\nas\films\below\b.mkv") },
            about(web("https://example.com/watch?v=1&t=2#x"), "A film", 0.0),
        ]
    }

    #[test]
    fn what_is_written_is_read_again() {
        let folder = Scratch::new("written");
        let korean = film(r"M:\한국\1.mkv");
        for extension in WRITTEN {
            for more in [None, Some(korean.clone())] {
                let path = folder.path().join("動画").join("list").with_extension(extension);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                let mut entries = difficult(path.parent().unwrap());
                entries.extend(more);
                write(&path, &entries).unwrap();
                assert_eq!(read(&path).unwrap(), entries, "{extension}");
            }
        }
        write(&folder.path().join("empty.m3u8"), &[]).unwrap();
        assert_eq!(read(&folder.path().join("empty.m3u8")).unwrap(), []);
    }

    #[test]
    fn films_beside_the_list_can_move_together_with_it() {
        let (old, new) = (Scratch::new("old-place"), Scratch::new("new-place"));
        let entries = [film(old.path().join(r"sub\a.mkv")), film(r"Z:\elsewhere\b.mkv")];
        write(&old.path().join("a.m3u8"), &entries).unwrap();
        std::fs::copy(old.path().join("a.m3u8"), new.path().join("a.m3u8")).unwrap();
        let moved = [film(new.path().join(r"sub\a.mkv")), film(r"Z:\elsewhere\b.mkv")];
        assert_eq!(read(&new.path().join("a.m3u8")).unwrap(), moved);
    }

    #[test]
    fn a_title_or_an_address_cannot_smuggle_lines_into_a_list() {
        let folder = Scratch::new("smuggled");
        let entry = about(web("https://a.example/\r\nevil.mkv"), "a\r\nevil.mkv\r\n2,filename,evil.mkv", 1.0);
        for extension in WRITTEN {
            let path = folder.path().join("list").with_extension(extension);
            write(&path, std::slice::from_ref(&entry)).unwrap();
            let read = read(&path).unwrap();
            assert_eq!(files(&read), ["https://a.example/evil.mkv"], "{extension}");
        }
    }

    /// Such a list could be written, and never be opened again.
    #[test]
    fn a_list_that_is_too_large_leaves_the_old_one() {
        let folder = Scratch::new("too large");
        let path = folder.path().join("list.m3u8");
        write(&path, &[film(r"M:\\old.mkv")]).unwrap();
        let titled = |title: &str| Entry { title: Some(title.into()), ..film(r"M:\\動画\\film.mkv") };
        for entries in [vec![film(r"M:\\a.mkv"); MOST_ENTRIES + 1], vec![titled(&"長".repeat(500)); 11_000]]
        {
            assert_eq!(write(&path, &entries).unwrap_err().kind(), ErrorKind::InvalidInput);
            assert_eq!(read(&path).unwrap(), [film(r"M:\\old.mkv")]);
        }
        let most = vec![titled("長い題"); MOST_ENTRIES];
        write(&path, &most).unwrap();
        assert_eq!(read(&path).unwrap().len(), MOST_ENTRIES);
    }

    #[test]
    fn a_list_that_cannot_be_written_leaves_the_old_one() {
        let folder = Scratch::new("kept");
        let path = folder.file("list.m3u8", "old.mkv");
        // A folder in the place of the list is one way to fail at the last step.
        std::fs::create_dir(folder.path().join("list.pls")).unwrap();
        assert!(write(&folder.path().join("list.pls"), &[film("M:\\a.mkv")]).is_err());
        assert!(write(&folder.path().join("list.xspf"), &[]).is_err(), "not one of the written kinds");
        assert_eq!(folder.names(), ["list.m3u8", "list.pls"], "nothing is left behind");
        write(&path, &[film("M:\\new.mkv")]).unwrap();
        assert_eq!(files(&read(&path).unwrap()), ["M:\\new.mkv"]);
        assert_eq!(folder.names(), ["list.m3u8", "list.pls"]);
    }

    const EXTENSIONS: [&str; 8] = ["m3u8", "m3u", "pls", "mpcpl", "asx", "wpl", "xspf", "cue"];

    /// The same numbers every time, so that a failure can be repeated.
    struct Dice(u64);

    impl Dice {
        fn throw(&mut self, sides: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % sides as u64) as usize
        }
    }

    #[test]
    fn no_file_whatever_is_in_it_brings_the_reader_down() {
        let pieces: [&[u8]; 28] = [
            b"#EXTINF:",
            b"1,filename,",
            b"File1=",
            b"<entry>",
            b"</track>",
            b"<ref href=\"",
            b"<location>",
            b"&#x",
            b"&#1114112;",
            b"<![CDATA[",
            b"<!--",
            b"-->",
            b"file:///",
            b"%",
            b"%E3%81",
            b"\\\\?\\",
            b"\\\\.\\",
            b":",
            b"\"",
            b"'",
            b"=",
            b",",
            b"\n",
            b"\r",
            b"\0",
            b"\xFF\xFE",
            b"\xE5\x8B\x95",
            b"a.mkv",
        ];
        let mut dice = Dice(0x4B4F4D41);
        for _ in 0..4000 {
            let mut bytes = Vec::new();
            for _ in 0..dice.throw(40) {
                match dice.throw(4) {
                    0 => bytes.push(dice.throw(256) as u8),
                    _ => bytes.extend(pieces[dice.throw(pieces.len())]),
                }
            }
            for extension in EXTENSIONS {
                let path = Path::new(r"Z:\lists\list").with_extension(extension);
                let found = entries(Kind::of(&path).unwrap(), &path, &text::decode(&bytes), &|_| false);
                // What is read can also be written.
                m3u_of(&found, Path::new(r"Z:\lists"));
            }
        }
    }

    #[test]
    fn a_long_file_without_any_end_is_read_in_time() {
        for piece in ["<", "&", "<a \"", "<!--", "<entry>", "\"", ",", "a\n", "%41", "1=", "<ref href='"] {
            let text = piece.repeat((2 << 20) / piece.len());
            for extension in EXTENSIONS {
                let path = Path::new(r"Z:\lists\list").with_extension(extension);
                let begun = Instant::now();
                let found = entries(Kind::of(&path).unwrap(), &path, &text, &|_| false);
                assert!(found.len() <= MOST_ENTRIES);
                assert!(
                    begun.elapsed() < Duration::from_secs(5),
                    "{piece} in {extension}: {:?}",
                    begun.elapsed()
                );
            }
        }
    }

    #[test]
    fn a_film_with_the_wrong_extension_is_not_read_into_memory() {
        let folder = Scratch::new("large");
        let path = folder.file("film.m3u8", "");
        File::options().write(true).open(&path).unwrap().set_len(MOST_BYTES + 1).unwrap();
        assert_eq!(read(&path).unwrap_err().kind(), ErrorKind::InvalidData);
    }
}
