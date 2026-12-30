// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What KOMA remembers, in `settings.txt` in the folder [`crate::program::memory`]: one `name value` pair per line for every setting, then one
//! line per film with its position, the time it was last open, and where it is. A name that this version does not know
//! is skipped, and so is a broken value.

use crate::core::Colors;
use crate::elsewhere;
use crate::export::Codec;
use crate::place::Place;
use crate::time::SECOND;
use crate::ui::choices::{Choices, Device, SETTINGS, Setting};
use crate::ui::keys::Layout;
use crate::ui::tracks::Kept;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// For people who open the file. Nothing looks at it, and older files begin with another name.
const FIRST_LINE: &str = "settings 1";
const FILES_KEPT: usize = 500;
const FAVORITES_KEPT: usize = 200;
const COMPUTERS_KEPT: usize = 50;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub choices: Choices,
    pub window: Option<WindowPlace>,
    /// The latest one first.
    pub files: Vec<FileMemory>,
    /// The newest one first.
    pub favorites: Vec<Favorite>,
    /// What the pages of video sites are called, by their addresses.
    titles: Vec<(String, String)>,
    /// Other computers that the viewer has chosen, and when that was in Unix time, the latest one first.
    computers: Vec<(String, u64)>,
    /// Films that were open before this second of Unix time are forgotten, in every window.
    pub cleared: u64,
}

/// The normal, not maximized, window in screen pixels, and the DPI those pixels were counted at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
    pub maximized: bool,
}

/// A film that was open.
#[derive(Clone, Debug, PartialEq)]
pub struct FileMemory {
    pub place: Place,
    /// Where to continue, 0 for the start.
    pub position_ns: i64,
    /// Unix time in seconds.
    pub opened: u64,
    pub taste: FilmTaste,
}

/// What the viewer has chosen for one film.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilmTaste {
    pub sound: Option<Kept>,
    pub subtitles: Option<Kept>,
    /// Milliseconds, positive for later.
    pub sound_delay: i32,
    pub subtitle_delay: i32,
}

/// A moment of a film that the viewer wants to come back to.
#[derive(Clone, Debug, PartialEq)]
pub struct Favorite {
    pub place: Place,
    pub position_ns: i64,
    pub sound: Option<Kept>,
    pub subtitles: Option<Kept>,
}

/// Now, in seconds.
pub fn unix_time() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// A file in the same folder with something added to its name.
fn beside(file: &Path, addition: &str) -> PathBuf {
    let mut name = file.file_name().map(OsString::from).unwrap_or_default();
    name.push(addition);
    file.with_file_name(name)
}

/// Wait until no other KOMA works on `file`. Dropping the handle lets the next one go on, and so does the end
/// of the program. The lock file itself stays, because deleting it would open a gap.
fn lock(file: &Path) -> io::Result<File> {
    let lock = File::options().write(true).create(true).truncate(false).open(beside(file, ".lock"))?;
    lock.lock()?;
    Ok(lock)
}

/// A choice of tracks as one word: `-` for none, `off`, a number, or `=` and the name of a file. A name has blanks, but
/// never a bar.
fn write_kept(kept: &Option<Kept>) -> String {
    match kept {
        None => "-".into(),
        Some(Kept::Off) => "off".into(),
        Some(Kept::Track(id)) => id.to_string(),
        Some(Kept::File(name)) => format!("={}", name.replace(' ', "|")),
    }
}

fn read_kept(word: &str) -> Option<Kept> {
    match word {
        "off" => Some(Kept::Off),
        _ => match word.strip_prefix('=') {
            Some(name) => Some(Kept::File(name.replace('|', " "))),
            None => word.parse().ok().map(Kept::Track),
        },
    }
}

impl Settings {
    pub fn load(file: &Path) -> Settings {
        Settings::read(file).unwrap_or_default()
    }

    fn read(file: &Path) -> io::Result<Settings> {
        match std::fs::read(file) {
            Ok(text) => Ok(Settings::parse(&String::from_utf8_lossy(&text))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e),
        }
    }

    /// Write everything down, together with what other KOMA windows have written since `before`, which is what this
    /// window read or wrote last. Reading that, joining it, and replacing the file are one step for all of them. A file
    /// that cannot be read is not replaced. Returns what is in the file now. `also` hears it while the others still wait,
    /// and can write what has to fit to it.
    pub fn save(&self, before: &Settings, file: &Path, also: impl FnOnce(&Settings)) -> io::Result<Settings> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let _lock = lock(file)?;
        let mut joined = self.clone();
        joined.join(before, Settings::read(file)?);
        koma_kit::replace(file, joined.to_text().as_bytes())?;
        also(&joined);
        Ok(joined)
    }

    fn join(&mut self, before: &Settings, theirs: Settings) {
        self.choices.follow(&before.choices, &theirs.choices);
        // A window that has not moved says nothing about where the next one belongs.
        if self.window == before.window {
            self.window = theirs.window;
        }
        let known = |one: &Favorite| before.favorites.contains(one);
        self.favorites.retain(|one| !known(one) || theirs.favorites.contains(one));
        let mut favorites = theirs.favorites;
        favorites.retain(|one| !known(one) && !self.favorites.contains(one));
        favorites.append(&mut self.favorites);
        favorites.truncate(FAVORITES_KEPT);
        self.favorites = favorites;
        for (address, title) in &theirs.titles {
            self.note_title(address, title);
        }
        self.cleared = self.cleared.max(theirs.cleared);
        self.add_files(theirs.files);
        self.add_computers(theirs.computers);
        self.forget_cleared();
    }

    /// Of two memories of the same film the later one counts.
    fn add_files(&mut self, others: Vec<FileMemory>) {
        for other in others {
            match self.files.iter_mut().find(|known| known.place.same(&other.place)) {
                Some(known) if known.opened < other.opened => *known = other,
                Some(_) => {}
                None => self.files.push(other),
            }
        }
        self.files.sort_by_key(|file| std::cmp::Reverse(file.opened));
        self.files.truncate(FILES_KEPT);
    }

    fn add_computers(&mut self, others: Vec<(String, u64)>) {
        for (name, chosen) in others {
            match self.computers.iter_mut().find(|(known, _)| *known == name) {
                Some((_, known)) => *known = chosen.max(*known),
                None => self.computers.push((name, chosen)),
            }
        }
        self.computers.sort_by_key(|(_, chosen)| std::cmp::Reverse(*chosen));
        self.computers.truncate(COMPUTERS_KEPT);
    }

    /// Take over what other windows have remembered, and what they have forgotten.
    pub fn take_over(&mut self, all: Settings) {
        self.cleared = self.cleared.max(all.cleared);
        self.add_files(all.files);
        self.add_computers(all.computers);
        self.forget_cleared();
    }

    /// Forget all films, here and in every other window. Favourites stay, because the viewer has made them.
    pub fn clear_history(&mut self, now: u64) {
        self.cleared = now;
        self.files.clear();
        self.computers.clear();
    }

    fn forget_cleared(&mut self) {
        let cleared = if self.choices.is(Setting::History) { self.cleared } else { u64::MAX };
        self.files.retain(|file| file.opened > cleared);
        self.computers.retain(|(_, chosen)| *chosen > cleared);
    }

    pub fn parse(text: &str) -> Settings {
        let mut settings = Settings::default();
        for line in text.lines() {
            // An action can have no keys, so a line may end after its name.
            let (name, value) = line.split_once(' ').unwrap_or((line, ""));
            settings.read_line(name, value);
        }
        settings
    }

    fn read_line(&mut self, name: &str, value: &str) {
        let choices = &mut self.choices;
        if let Some(row) = SETTINGS.iter().find(|row| row.name == name) {
            if let Ok(number) = value.trim().parse() {
                choices.set(row.setting, number);
            }
            return;
        }
        match name {
            "codec" => choices.codec = Codec::named(value.trim()).unwrap_or_default(),
            "colors" => choices.colors = read_colors(value).unwrap_or_default(),
            "device" => {
                let (id, name) = value.split_once(' ').unwrap_or((value, ""));
                choices.device = (!id.is_empty()).then(|| Device { id: id.into(), name: name.into() });
            }
            "font" => choices.font = Some(value.trim().to_string()).filter(|font| !font.is_empty()),
            "layout" => {
                let layout = Layout::ALL.iter().find(|(_, name, _)| *name == value.trim());
                choices.keys.layout = layout.map_or(Layout::default(), |(layout, ..)| *layout);
            }
            "key" => {
                let (action, keys) = value.split_once(' ').unwrap_or((value, ""));
                choices.keys.read_change(action, keys);
            }
            "window" => self.window = WindowPlace::parse(value),
            "cleared" => self.cleared = value.trim().parse().unwrap_or(0),
            "file" => self.files.extend(FileMemory::parse(value)),
            "tracks" => {
                if let Some((taste, place)) = FilmTaste::parse(value)
                    && let Some(file) = self.files.iter_mut().find(|file| file.place.same(&place))
                {
                    file.taste = taste;
                }
            }
            "favorite" => self.favorites.extend(Favorite::parse(value)),
            "computer" => {
                let (chosen, name) = value.split_once(' ').unwrap_or_default();
                if let Ok(chosen) = chosen.parse()
                    && !name.trim().is_empty()
                {
                    self.add_computers(vec![(name.trim().to_lowercase(), chosen)]);
                }
            }
            "title" => {
                if let Some((address, title)) = value.split_once(' ') {
                    self.note_title(address, title);
                }
            }
            _ => {}
        }
    }

    pub fn to_text(&self) -> String {
        let choices = &self.choices;
        let mut text = format!("{FIRST_LINE}\n");
        for row in &SETTINGS {
            let _ = writeln!(text, "{} {}", row.name, choices.get(row.setting));
        }
        let _ = writeln!(text, "codec {}", choices.codec.name());
        let Colors { brightness, contrast, saturation, hue, gamma } = choices.colors;
        let _ = writeln!(text, "colors {brightness} {contrast} {saturation} {hue} {gamma}");
        if let Some(device) = &choices.device {
            let _ = writeln!(text, "device {} {}", device.id, device.name);
        }
        if let Some(font) = &choices.font {
            let _ = writeln!(text, "font {font}");
        }
        for (_, name, _) in Layout::ALL.iter().filter(|(layout, ..)| *layout == choices.keys.layout) {
            let _ = writeln!(text, "layout {name}");
        }
        for (action, keys) in choices.keys.changes() {
            let _ = writeln!(text, "key {action} {keys}");
        }
        if let Some(w) = self.window {
            let _ = writeln!(
                text,
                "window {} {} {} {} {} {}",
                w.x, w.y, w.width, w.height, w.dpi, w.maximized as u32
            );
        }
        if self.cleared > 0 {
            let _ = writeln!(text, "cleared {}", self.cleared);
        }
        for one in &self.favorites {
            let (sound, subtitles) = (write_kept(&one.sound), write_kept(&one.subtitles));
            let _ = writeln!(text, "favorite {} {sound} {subtitles} {}", one.position_ns, one.place.text());
        }
        for file in &self.files {
            let _ = writeln!(text, "file {} {} {}", file.position_ns, file.opened, file.place.text());
            if file.taste != FilmTaste::default() {
                let _ = writeln!(text, "tracks {} {}", file.taste.to_text(), file.place.text());
            }
        }
        for (name, chosen) in &self.computers {
            let _ = writeln!(text, "computer {chosen} {name}");
        }
        // No title outlives what it belongs to.
        let places =
            || self.files.iter().map(|file| &file.place).chain(self.favorites.iter().map(|one| &one.place));
        for (address, title) in &self.titles {
            if places().any(|place| matches!(place, Place::Web(known) if known == address)) {
                let _ = writeln!(text, "title {address} {title}");
            }
        }
        text
    }

    /// What the viewer calls a place: the title of a page, or the name of a file.
    pub fn name(&self, place: &Place) -> String {
        let title = match place {
            Place::Web(address) => self.titles.iter().find(|(known, _)| known == address),
            Place::File(_) => None,
        };
        title.map_or_else(|| place.name(), |(_, title)| title.clone())
    }

    /// Remember what a page is called. The first title that is known stays.
    pub fn note_title(&mut self, address: &str, title: &str) {
        let is_new = self.titles.iter().all(|(known, _)| known != address);
        if is_new && !title.is_empty() && !address.contains(' ') {
            self.titles.push((address.to_string(), title.to_string()));
        }
    }

    /// What is known about a film that was open before.
    pub fn memory(&self, place: &Place) -> Option<&FileMemory> {
        self.files.iter().find(|file| file.place.same(place))
    }

    /// Where a film goes on.
    pub fn start_position(&self, place: &Place) -> i64 {
        let known = self.memory(place).filter(|_| self.choices.is(Setting::Resume));
        known.map_or(0, |file| file.position_ns)
    }

    /// Note that a film was open at `position_ns`. A position near either end counts as the start.
    pub fn remember(
        &mut self,
        place: &Place,
        position_ns: i64,
        duration_ns: i64,
        taste: FilmTaste,
        now: u64,
    ) {
        if !self.choices.is(Setting::History) {
            return;
        }
        let near_end = duration_ns > 0 && position_ns > duration_ns - 10 * SECOND;
        let position_ns = if position_ns < 5 * SECOND || near_end { 0 } else { position_ns };
        self.files.retain(|file| !file.place.same(place));
        self.files.insert(0, FileMemory { place: place.clone(), position_ns, opened: now, taste });
        self.files.truncate(FILES_KEPT);
        if let Some(server) = place.file().and_then(elsewhere::server_of) {
            self.note_computer(&server, now);
        }
    }

    /// Note that the viewer has chosen another computer. It belongs to the history, because it says where films were.
    pub fn note_computer(&mut self, name: &str, now: u64) {
        // An odd path that is a computer of its own would say which file it was.
        if self.choices.is(Setting::History) && !name.contains('\\') {
            self.add_computers(vec![(name.into(), now)]);
        }
    }

    /// The names of the computers that the viewer has chosen.
    pub fn computers(&self) -> impl Iterator<Item = &str> {
        self.computers.iter().map(|(name, _)| name.as_str())
    }

    pub fn add_favorite(&mut self, favorite: Favorite) {
        self.favorites.retain(|one| *one != favorite);
        self.favorites.insert(0, favorite);
        self.favorites.truncate(FAVORITES_KEPT);
    }
}

fn read_colors(value: &str) -> Option<Colors> {
    let numbers: Vec<i32> = value.split_whitespace().map(str::parse).collect::<Result<_, _>>().ok()?;
    let [brightness, contrast, saturation, hue, gamma] = numbers[..] else { return None };
    let permille = |value: i32| value.clamp(-1000, 1000);
    Some(Colors {
        brightness: permille(brightness),
        contrast: permille(contrast),
        saturation: permille(saturation),
        hue: hue.clamp(-1800, 1800),
        gamma: permille(gamma),
    })
}

impl WindowPlace {
    fn parse(value: &str) -> Option<WindowPlace> {
        let numbers: Vec<i32> = value.split_whitespace().map(str::parse).collect::<Result<_, _>>().ok()?;
        let [x, y, width, height, dpi, maximized] = numbers[..] else { return None };
        let sane =
            (100..20_000).contains(&width) && (100..20_000).contains(&height) && (48..1000).contains(&dpi);
        sane.then_some(WindowPlace { x, y, width, height, dpi: dpi as u32, maximized: maximized == 1 })
    }
}

impl FileMemory {
    fn parse(value: &str) -> Option<FileMemory> {
        let mut fields = value.splitn(3, ' ');
        let position_ns = fields.next()?.parse().ok()?;
        let opened = fields.next()?.parse().ok()?;
        let place = Place::read(fields.next()?)?;
        Some(FileMemory { place, position_ns, opened, taste: FilmTaste::default() })
    }
}

impl FilmTaste {
    fn parse(value: &str) -> Option<(FilmTaste, Place)> {
        let mut fields = value.splitn(5, ' ');
        let (sound, subtitles) = (read_kept(fields.next()?), read_kept(fields.next()?));
        let sound_delay = fields.next()?.parse().ok()?;
        let subtitle_delay = fields.next()?.parse().ok()?;
        Some((FilmTaste { sound, subtitles, sound_delay, subtitle_delay }, Place::read(fields.next()?)?))
    }

    fn to_text(&self) -> String {
        let (sound, subtitles) = (write_kept(&self.sound), write_kept(&self.subtitles));
        format!("{sound} {subtitles} {} {}", self.sound_delay, self.subtitle_delay)
    }
}

impl Favorite {
    fn parse(value: &str) -> Option<Favorite> {
        let mut fields = value.splitn(4, ' ');
        let position_ns = fields.next()?.parse().ok()?;
        let (sound, subtitles) = (read_kept(fields.next()?), read_kept(fields.next()?));
        Some(Favorite { place: Place::read(fields.next()?)?, position_ns, sound, subtitles })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::choices::after;
    use crate::ui::keys::Chord;

    fn place(text: &str) -> Place {
        Place::read(text).unwrap()
    }

    fn open(settings: &mut Settings, film: &str, seconds: i64, now: u64) {
        settings.remember(&place(film), seconds * SECOND, 0, FilmTaste::default(), now);
    }

    fn seconds(settings: &Settings, film: &str) -> i64 {
        settings.start_position(&place(film)) / SECOND
    }

    fn favorite(film: &str, seconds: i64) -> Favorite {
        Favorite { place: place(film), position_ns: seconds * SECOND, sound: None, subtitles: None }
    }

    fn example() -> Settings {
        let mut choices =
            Choices::default().with(Setting::Volume, 65).with(Setting::Muted, 1).with(Setting::Smooth, 3);
        choices.codec = Codec::Av1;
        choices.colors = Colors { brightness: -120, contrast: 40, saturation: 0, hue: 300, gamma: 15 };
        choices.device =
            Some(Device { id: "{0.0.0}.{abc}".into(), name: "スピーカー (USB DAC)".into() });
        choices.font = Some("BIZ UDPGothic".into());
        choices.keys.layout = Layout::Mpc;
        choices.keys.read_change("play", "Space Ctrl+Num+");
        choices.keys.read_change("mute", "");
        let window = WindowPlace { x: -1900, y: 40, width: 1616, height: 939, dpi: 144, maximized: true };
        let mut settings = Settings { choices, window: Some(window), ..Settings::default() };
        settings.add_favorite(favorite(r"M:\動画\夏  祭り (1).mkv", 75));
        settings.add_favorite(Favorite {
            sound: Some(Kept::Track(2)),
            subtitles: Some(Kept::File("夏 祭り.ja.ass".into())),
            ..favorite("https://example.org/a b.m3u8", 9)
        });
        let taste = FilmTaste {
            sound: Some(Kept::Track(2)),
            subtitles: Some(Kept::Off),
            sound_delay: 50,
            subtitle_delay: -100,
        };
        let film = place(r"M:\動画\夏  祭り (1).mkv");
        settings.remember(&film, 723 * SECOND, 5400 * SECOND, taste, 1_767_000_000);
        open(&mut settings, r"\\nas\share\a b.mp4", 0, 1_767_000_100);
        settings
    }

    #[test]
    fn everything_survives_a_round_trip() {
        let settings = example();
        assert_eq!(Settings::parse(&settings.to_text()), settings);
        assert_eq!(Settings::parse(&Settings::default().to_text()), Settings::default());
    }

    #[test]
    fn the_newest_computers_are_remembered_and_each_one_once() {
        let mut settings = Settings::default();
        let names = |settings: &Settings| settings.computers().map(str::to_string).collect::<Vec<_>>();
        for number in 1..=60 {
            open(&mut settings, &format!(r"\\PC-{number}\films\a.mkv"), 0, 1000 + number);
        }
        assert_eq!((names(&settings).len(), names(&settings)[0].as_str()), (50, "pc-60"));
        assert_eq!(names(&settings)[49], "pc-11");
        settings.note_computer("pc-20", 2000);
        open(&mut settings, r"C:\films\a.mkv", 0, 3000);
        open(&mut settings, r"\\?\GLOBALROOT\films\secret.mkv", 0, 3000);
        assert_eq!(names(&settings)[..2], ["pc-20", "pc-60"], "a drive is none, and neither is an odd path");
        assert_eq!(names(&settings).iter().filter(|name| *name == "pc-20").count(), 1);
        let again = Settings::parse(&settings.to_text());
        assert_eq!(names(&again), names(&settings));
        assert_eq!(
            names(&Settings::parse("computer 5 NAS\ncomputer x y\ncomputer 5\ncomputer 7 \n")),
            ["nas"]
        );
    }

    #[test]
    fn the_file_of_the_first_version_is_read() {
        let text = "KOMA settings 1\nvolume 65\nmuted 1\nsmooth 3\nupscale 0\nneural 2\nstats 1\ncodec av1\nwindow -1900 40 1616 939 144 1\nfile 723000000000 1767000000 M:\\動画\\夏  祭り (1).mkv\n";
        let settings = Settings::parse(text);
        let values = [Setting::Volume, Setting::Muted, Setting::Smooth, Setting::Upscale, Setting::Neural];
        assert_eq!(values.map(|setting| settings.choices.get(setting)), [65, 1, 3, 0, 2]);
        assert!(settings.choices.is(Setting::Stats) && settings.choices.codec == Codec::Av1);
        assert_eq!(settings.window.unwrap().width, 1616);
        assert_eq!(seconds(&settings, r"m:\動画\夏  祭り (1).MKV"), 723, "another spelling of the path");
        assert_eq!(settings.choices.get(Setting::Jump), 5, "what it did not know is as usual");
    }

    #[test]
    fn a_damaged_file_costs_only_the_damaged_lines() {
        let text = "KOMA settings 1\nvolume lots\nmuted 1\nsmooth 9\nupscale 2\nwindow 1 2 3\nfile x 1 C:\\a.mp4\nfile 6000000000 7 C:\\b.mp4\nfavorite 1\ncolors 1 2\nkey\nfuture thing\n\0\0\0";
        let settings = Settings::parse(text);
        let values = [Setting::Volume, Setting::Muted, Setting::Smooth, Setting::Upscale];
        assert_eq!(values.map(|setting| settings.choices.get(setting)), [100, 1, 2, 2]);
        assert_eq!(settings.window, None);
        assert_eq!((settings.files.len(), settings.favorites.len()), (1, 0));
        assert_eq!(seconds(&settings, "C:\\b.mp4"), 6);
    }

    #[test]
    fn positions_near_the_ends_mean_the_start() {
        let film = place(r"C:\film.mkv");
        let kept = |position: i64, duration: i64| {
            let mut settings = Settings::default();
            settings.remember(&film, position * SECOND, duration * SECOND, FilmTaste::default(), 1);
            settings.start_position(&film) / SECOND
        };
        assert_eq!([kept(4, 100), kept(5, 100), kept(90, 100), kept(91, 100)], [0, 5, 90, 0]);
        assert_eq!(kept(500, 0), 500, "unknown duration");
    }

    #[test]
    fn a_page_keeps_its_title_as_long_as_something_remembers_the_page() {
        let page = Place::Web("https://example.org/watch?v=1".into());
        let mut settings = Settings::default();
        settings.note_title("https://example.org/watch?v=1", "夏 祭り");
        settings.note_title("https://example.org/watch?v=2", "nobody has opened it");
        settings.remember(&page, 60 * SECOND, 0, FilmTaste::default(), 1);
        let text = settings.to_text();
        assert!(!text.contains("nobody"));
        let mut read = Settings::parse(&text);
        assert_eq!(read.name(&page), "夏 祭り");
        assert_eq!(read.name(&place("C:\\b.mp4")), "b.mp4");
        read.clear_history(2);
        assert!(!read.to_text().contains("夏"), "it goes with the history");
    }

    #[test]
    fn whoever_wants_no_continuation_gets_the_start() {
        let mut settings = Settings::default();
        open(&mut settings, "C:\\a.mp4", 60, 1);
        settings.choices.set(Setting::Resume, 0);
        assert_eq!(seconds(&settings, "C:\\a.mp4"), 0);
        settings.choices.set(Setting::Resume, 1);
        assert_eq!(seconds(&settings, "C:\\a.mp4"), 60, "it was only not used");
    }

    #[test]
    fn the_latest_file_comes_first_and_old_ones_are_dropped() {
        let mut settings = Settings::default();
        for n in 0..600u64 {
            open(&mut settings, &format!("C:\\{n}.mp4"), 60, n);
        }
        open(&mut settings, "C:\\300.mp4", 70, 600);
        assert_eq!(settings.files.len(), 500);
        assert_eq!(settings.files[0].place, place("C:\\300.mp4"));
        assert_eq!([seconds(&settings, "C:\\300.mp4"), seconds(&settings, "C:\\50.mp4")], [70, 0]);
    }

    /// A folder that is gone after the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let folder = std::env::temp_dir().join(format!("koma-settings-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        fn names(&self) -> Vec<String> {
            let entries = std::fs::read_dir(&self.0).unwrap().flatten();
            let mut names: Vec<String> =
                entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A KOMA window that has read the settings once and writes them now and then.
    struct Koma {
        mine: Settings,
        before: Settings,
    }

    impl Koma {
        fn start(file: &Path) -> Koma {
            let mine = Settings::load(file);
            Koma { before: mine.clone(), mine }
        }

        fn save(&mut self, file: &Path) {
            self.mine.save(&self.before, file, |_| {}).unwrap();
            self.before = self.mine.clone();
        }
    }

    #[test]
    fn two_windows_keep_each_others_films() {
        let folder = Folder::new("two");
        let file = folder.0.join("settings.txt");
        let (mut first, mut second) = (Koma::start(&file), Koma::start(&file));
        open(&mut first.mine, "C:\\a.mp4", 20, 10);
        open(&mut second.mine, "C:\\b.mp4", 30, 20);
        open(&mut second.mine, "C:\\a.mp4", 40, 30);
        second.save(&file);
        first.save(&file);
        let loaded = Settings::load(&file);
        assert_eq!(seconds(&loaded, "C:\\a.mp4"), 40, "the later visit counts");
        assert_eq!(seconds(&loaded, "C:\\b.mp4"), 30);
    }

    #[test]
    fn a_window_that_stays_does_not_undo_where_another_one_has_moved() {
        let folder = Folder::new("place");
        let file = folder.0.join("settings.txt");
        let place = |width| WindowPlace { x: 10, y: 20, width, height: 600, dpi: 96, maximized: false };
        let mut stays = Koma::start(&file);
        stays.mine.window = Some(place(800));
        stays.save(&file);
        let mut moves = Koma::start(&file);
        moves.mine.window = Some(place(1200));
        moves.save(&file);
        stays.mine.choices.set(Setting::Volume, 40);
        stays.save(&file);
        assert_eq!(Settings::load(&file).window, Some(place(1200)));
        stays.mine.window = Some(place(900));
        stays.save(&file);
        assert_eq!(Settings::load(&file).window, Some(place(900)), "the last one that moved counts");
    }

    #[test]
    fn a_window_that_plays_on_does_not_undo_what_another_one_has_set() {
        let folder = Folder::new("follow");
        let file = folder.0.join("settings.txt");
        let mut plays = Koma::start(&file);
        plays.mine.add_favorite(favorite("C:\\old.mp4", 1));
        plays.save(&file);
        let mut sets = Koma::start(&file);
        sets.mine.choices.set(Setting::After, after::NEXT);
        sets.mine.choices.keys.give(crate::ui::actions::named("stop").unwrap(), 0, Chord::read("X").unwrap());
        sets.mine.favorites.clear();
        sets.mine.add_favorite(favorite("C:\\new.mp4", 2));
        sets.save(&file);
        for volume in [40, 45] {
            plays.mine.choices.set(Setting::Volume, volume);
            plays.save(&file);
        }
        let loaded = Settings::load(&file);
        assert_eq!(loaded.choices.get(Setting::After), after::NEXT);
        assert_eq!(loaded.choices.get(Setting::Volume), 45);
        assert!(loaded.choices.keys.is_changed());
        assert_eq!(
            loaded.favorites,
            [favorite("C:\\new.mp4", 2)],
            "one was added there, and one was taken out"
        );
    }

    #[test]
    fn a_history_that_was_cleared_stays_empty() {
        let folder = Folder::new("clear");
        let file = folder.0.join("settings.txt");
        let (mut first, mut second) = (Koma::start(&file), Koma::start(&file));
        open(&mut first.mine, r"\\first\films\a.mp4", 20, 10);
        first.save(&file);
        open(&mut second.mine, r"\\second\films\b.mp4", 20, 20);
        second.mine.clear_history(30);
        open(&mut second.mine, r"\\third\films\c.mp4", 20, 40);
        second.save(&file);
        first.save(&file);
        let left = Settings::load(&file);
        let films: Vec<String> = left.files.iter().map(|film| film.place.name()).collect();
        assert_eq!(films, ["c.mp4"], "the other window has not brought anything back");
        assert_eq!(left.computers().collect::<Vec<_>>(), ["third"]);

        second.mine.choices.set(Setting::History, 0);
        open(&mut second.mine, r"\\fourth\films\d.mp4", 20, 50);
        second.mine.note_computer("fifth", 50);
        second.save(&file);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains(".mp4") && !text.contains("computer"),
            "nothing about films is written: {text}"
        );
    }

    #[test]
    fn favorites_stay_when_the_history_goes() {
        let page = |name: &str| format!("https://example.org/{name}?v=1");
        let mut settings = Settings::default();
        for name in ["seen", "loved"] {
            settings.note_title(&page(name), name);
            open(&mut settings, &page(name), 60, 1);
        }
        settings.add_favorite(favorite(&page("loved"), 42));
        settings.choices.set(Setting::History, 0);
        settings.clear_history(2);
        open(&mut settings, &page("seen"), 60, 3);
        let text = settings.to_text();
        assert!(!text.contains("seen"), "neither the page nor its title: {text}");
        let read = Settings::parse(&text);
        assert_eq!(read.favorites, settings.favorites);
        assert_eq!(read.name(&place(&page("loved"))), "loved");
    }

    #[test]
    fn many_windows_saving_at_once_lose_nothing() {
        const WINDOWS: u64 = 8;
        const SAVES: u64 = 12;
        let folder = Folder::new("many");
        let file = folder.0.join("settings.txt");
        std::thread::scope(|scope| {
            for window in 0..WINDOWS {
                let file = &file;
                scope.spawn(move || {
                    for save in 0..SAVES {
                        // Every save knows one film only, so the others survive in the file alone.
                        let mut settings = Settings::default();
                        open(&mut settings, &format!("C:\\{window}-{save}.mp4"), 60, 1 + window * 100 + save);
                        settings.save(&Settings::default(), file, |_| {}).unwrap();
                    }
                });
            }
        });
        let loaded = Settings::load(&file);
        assert_eq!(loaded.files.len() as u64, WINDOWS * SAVES);
        assert_eq!(folder.names(), ["settings.txt", "settings.txt.lock"], "nothing is left behind");
    }

    #[test]
    fn files_that_belong_to_others_are_left_alone() {
        let folder = Folder::new("others");
        let file = folder.0.join("player.txt");
        let others = ["player.new", "player.tmp", "player.txt.lock"];
        for name in others {
            std::fs::write(folder.0.join(name), "mine").unwrap();
        }
        let taken = format!("player.txt.{}-1.tmp", std::process::id());
        std::fs::write(folder.0.join(&taken), "mine").unwrap();
        let mut settings = Settings::default();
        settings.choices.set(Setting::Volume, 35);
        settings.save(&Settings::default(), &file, |_| {}).unwrap();
        assert_eq!(Settings::load(&file).choices.get(Setting::Volume), 35);
        for name in others.into_iter().chain([taken.as_str()]) {
            assert_eq!(std::fs::read_to_string(folder.0.join(name)).unwrap(), "mine", "{name}");
        }
        assert_eq!(folder.names().len(), 5);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_replaced() {
        let folder = Folder::new("unreadable");
        let file = folder.0.join("settings.txt");
        // A folder in the place of the file: it is there, but reading it fails.
        std::fs::create_dir(&file).unwrap();
        assert!(Settings::default().save(&Settings::default(), &file, |_| panic!()).is_err());
        assert!(file.is_dir());
        assert_eq!(folder.names(), ["settings.txt", "settings.txt.lock"]);
    }
}
