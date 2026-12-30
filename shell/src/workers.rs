// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Work that would make the window wait: disks, slow calls into the core, dialogs. Other threads do it and
//! answer by mail.

use crate::core::{Core, Host, NoCore, Picture, TrackKind, event};
use crate::export::{Export, News};
use crate::place::{Place, name_of};
use crate::saver::Saved;
use crate::sound::DeviceBack;
use crate::subtitles::{self, Cue};
use crate::time::SECOND;
use crate::ui::choices::{Device, Setting};
use crate::ui::events::{Abilities, Given, PartsEvent, Refusal};
use crate::ui::playlist::Film;
use crate::ui::scene::Span;
use crate::ui::tracks::SubtitleFile;
use crate::ui::words;
use crate::window::WM_MAIL;
use crate::{disk, elsewhere, folder, lengths, log};
use koma_kit::media_controls::Key;
use koma_kit::web_video::{self, Found};
use koma_kit::{playlist, power};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{Sender, TryRecvError, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const VIDEO_HELPER: &str = "yt-dlp.exe";
/// A preview that takes longer is worth a line in the log.
const SLOW_PREVIEW: Duration = Duration::from_millis(500);
/// So many files are asked about before the list hears how long they are.
const LENGTHS_AT_ONCE: usize = 24;

/// What other threads have to say. `film` is the number of the film an answer is about, `request` the number
/// of what the viewer asked for.
pub enum Mail {
    Core(Result<Arc<dyn Core>, NoCore>),
    Cue {
        track: i32,
        cue: Cue,
    },
    Preview {
        film: u32,
        at_ns: i64,
        picture: Picture,
    },
    Given {
        request: u32,
        film: u32,
        given: Box<Given>,
    },
    /// Nothing came of what the viewer asked for, and this is what to say about it.
    NothingGiven {
        request: u32,
        why: String,
    },
    Neighbour {
        request: u32,
        forward: bool,
        found: Option<Film>,
    },
    /// What lies beside a film: subtitles, files whose tracks the core can add, and whether there are films before and
    /// after it.
    Beside {
        film: u32,
        subtitles: Vec<SubtitleFile>,
        tracks: Vec<(TrackKind, PathBuf)>,
        neighbours: (bool, bool),
    },
    TracksJoined {
        film: u32,
        /// Which time the core had opened something by then.
        opening: u32,
        /// The first track of every file.
        from: Vec<(i32, PathBuf)>,
        by_viewer: bool,
    },
    NotOpened {
        film: u32,
        exists: bool,
        error: String,
    },
    /// The film behind an address, or why there is none.
    Resolved {
        film: u32,
        found: Result<Found, String>,
    },
    /// How long files are, as far as Windows knows it.
    Lengths(Vec<(Place, Option<i64>)>),
    LastList(usize),
    /// How work goes on that has no end yet.
    Progress(Vec<Span>),
    Notice(Vec<Span>),
    /// The new file and the program that writes it, or why it did not start. `None` when the viewer has
    /// thought better of it. News come after this.
    ExportBegun(Option<Result<Export, String>>),
    ExportNews(News),
    /// What is in the settings file after this window has written it.
    Remembered(Box<Saved>),
    SoundBack(DeviceBack),
    Devices(Vec<Device>),
    Abilities(Abilities),
    /// A key of the keyboard or a headset, or a button of Windows.
    MediaKey(Key),
    /// Another KOMA was started with these arguments and has left them to this one.
    HandedOver {
        words: Vec<String>,
        at: i64,
    },
    Captured,
    /// NVIDIA's libraries.
    Parts(PartsEvent),
    /// The core cannot do this, and why.
    Refused(Setting, Refusal),
    /// A core has ended, and another one takes its place.
    CoreLeft,
    /// The core has ended, and the program does too.
    CoreGone,
}

/// Letterbox between other threads and the window thread.
#[derive(Default)]
pub struct Inbox {
    /// The window whose thread takes the mail out. None yet while the program starts.
    hwnd: AtomicIsize,
    mail: Mutex<Vec<Mail>>,
    /// The core has said that something about the open file is new.
    media: AtomicBool,
}

impl Inbox {
    pub fn belongs_to(&self, hwnd: HWND) {
        self.hwnd.store(hwnd.0 as isize, Ordering::Release);
    }

    /// Whether tracks or chapters may have changed since the last question.
    pub fn media_changed(&self) -> bool {
        self.media.swap(false, Ordering::Relaxed)
    }

    fn wake(&self) {
        let hwnd = self.hwnd.load(Ordering::Acquire);
        if hwnd != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_MAIL, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn post(&self, mail: Mail) {
        self.mail.lock().unwrap_or_else(|e| e.into_inner()).push(mail);
        self.wake();
    }

    pub fn take(&self) -> Vec<Mail> {
        std::mem::take(&mut *self.mail.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Host for Inbox {
    /// Most of what has changed is in the next snapshot, so it is enough to look.
    fn notify(&self, events: u32) {
        if events & event::MEDIA != 0 {
            self.media.store(true, Ordering::Relaxed);
        }
        self.wake();
    }

    fn subtitle(&self, track: i32, start_ns: i64, end_ns: i64, text: &str) {
        if let Some(cue) = subtitles::embedded_cue(start_ns, end_ns, text) {
            self.post(Mail::Cue { track, cue });
        }
    }

    fn log(&self, level: i32, line: &str) {
        if let Some((setting, why)) = refusal(line).filter(|_| level == 0) {
            self.post(Mail::Refused(setting, why));
        }
        match level {
            0 => log::error(line),
            1 => log::warn(line),
            _ => log::info(line),
        }
    }
}

/// What the core says when it could not start one of the three. The words are those of `effects.cpp` and `neural.cpp`.
fn refusal(line: &str) -> Option<(Setting, Refusal)> {
    let (what, why) = line.split_once(": ")?;
    let setting = match what {
        "frame generation" => Setting::Smooth,
        "super resolution" => Setting::Upscale,
        "DLSS 5" => Setting::Neural,
        _ => return None,
    };
    let refusal = if why.contains("needs a newer driver") {
        Refusal::OldDriver
    } else if why.contains("not available on this card") {
        Refusal::Card
    } else {
        Refusal::Unknown
    };
    Some((setting, refusal))
}

pub fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(work) {
        log::error(&format!("thread {name} did not start: {e}"));
    }
}

/// Numbers what the viewer asks for. Slow disks can bring the answers in another order, and then an old one
/// must not undo a newer one.
#[derive(Default)]
pub struct Requests {
    last: u32,
    served: u32,
}

impl Requests {
    pub fn next(&mut self) -> u32 {
        self.last += 1;
        self.last
    }

    /// The viewer has done something else. Answers to what was asked for before come too late now.
    pub fn overtake(&mut self) {
        self.served = self.last;
    }

    /// Which answers count, to be put back after something that the viewer has not asked for just now.
    pub fn served(&self) -> u32 {
        self.served
    }

    pub fn put_back(&mut self, served: u32) {
        self.served = served;
    }

    /// Whether the last request still waits for its answer.
    pub fn waiting(&self) -> bool {
        self.last > self.served
    }

    /// The answer to this request is here. `false` when a newer one has been served already.
    pub fn serve(&mut self, request: u32) -> bool {
        let counts = request > self.served;
        self.served = self.served.max(request);
        counts
    }
}

/// The other computers on which some of these files are.
pub fn computers_of<'a>(files: impl IntoIterator<Item = &'a Path>) -> Vec<String> {
    let mut names: Vec<String> = files.into_iter().filter_map(elsewhere::server_of).collect();
    names.sort();
    names.dedup();
    names
}

/// Find out what the viewer has dropped, chosen, or named in the command line. Reads files and folders.
pub fn look_through(places: Vec<Place>) -> Given {
    let computers = computers_of(places.iter().filter_map(Place::file));
    let mut given = Given { computers, ..Given::default() };
    let mut files = Vec::new();
    let mut listed = Vec::new();
    for place in places {
        let Place::File(path) = place else {
            listed.push(Film::new(place));
            continue;
        };
        if subtitles::is_read_here(&path) {
            match load_subtitles(&path) {
                Some(subtitles) => given.subtitles.push(subtitles),
                None => given.unreadable = true,
            }
        } else if subtitles::is_subtitles(&path) {
            let track = (TrackKind::Subtitle, subtitles::with_index(path));
            if !given.tracks.contains(&track) {
                given.tracks.push(track);
            }
        } else if playlist::is_playlist(&path) {
            listed.extend(read_list(&path));
        } else {
            files.push(path);
        }
    }
    given.films = folder::play_order(files).into_iter().map(film_of).collect();
    given.films.extend(listed);
    given
}

/// A file as it stands in the list. Asks the disk.
pub fn film_of(path: PathBuf) -> Film {
    let about = disk::about(&path);
    let changed = about.as_ref().ok().and_then(|about| about.modified().ok());
    let changed =
        changed.and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |age| age.as_secs());
    Film { changed, missing: about.is_err(), ..Film::new(Place::File(path)) }
}

/// The films of a playlist file. One that cannot be read has none.
pub fn read_list(path: &Path) -> Vec<Film> {
    let entries = playlist::read(path).unwrap_or_else(|e| {
        log::error(&format!("a list could not be read: {e}"));
        Vec::new()
    });
    // A drive can be a folder of another computer.
    let place = std::fs::canonicalize(path).unwrap_or(path.into());
    films_of(entries, elsewhere::server_of(&place))
}

/// `home` is the computer of the list when it is another one. Nobody asks yet about films on any other.
fn films_of(entries: Vec<playlist::Entry>, home: Option<String>) -> Vec<Film> {
    let film = |entry: playlist::Entry| {
        let film = match entry.place {
            playlist::Place::File(path) => {
                let server = elsewhere::server_of(&path);
                if server.is_none() || server == home {
                    film_of(path)
                } else {
                    Film { unvisited: true, ..Film::new(Place::File(path)) }
                }
            }
            playlist::Place::Web(address) => Film::new(Place::Web(address)),
        };
        let length_ns = entry.seconds.filter(|seconds| *seconds > 0.0).map(|seconds| (seconds * 1e9) as i64);
        Film { title: entry.title.map(|title| words::one_line(&title)), length_ns, ..film }
    };
    entries.into_iter().map(film).collect()
}

/// How many films a list has, without looking for any of them.
pub fn count_list(path: &Path) -> usize {
    playlist::read(path).map_or(0, |entries| entries.len())
}

pub fn write_list(path: &Path, films: &[Film]) -> std::io::Result<()> {
    let entry = |film: &Film| playlist::Entry {
        place: match &film.place {
            Place::File(path) => playlist::Place::File(path.clone()),
            Place::Web(address) => playlist::Place::Web(address.clone()),
        },
        title: film.title.clone(),
        seconds: film.length_ns.map(|ns| ns as f64 / 1e9),
    };
    playlist::write(path, &films.iter().map(entry).collect::<Vec<_>>())
}

/// Everything beside a film that belongs to it.
pub fn beside(film: &Path, with_sound: bool) -> (Vec<SubtitleFile>, Vec<(TrackKind, PathBuf)>) {
    let (here, core): (Vec<PathBuf>, Vec<PathBuf>) =
        subtitles::beside(film).into_iter().partition(|path| subtitles::is_read_here(path));
    let mut tracks: Vec<(TrackKind, PathBuf)> =
        core.into_iter().map(|path| (TrackKind::Subtitle, path)).collect();
    if with_sound {
        tracks.extend(folder::dubs_beside(film).into_iter().map(|path| (TrackKind::Audio, path)));
    }
    (here.iter().filter_map(|path| load_subtitles(path)).collect(), tracks)
}

fn load_subtitles(path: &Path) -> Option<SubtitleFile> {
    subtitles::load(path).map(|cues| (name_of(path), cues))
}

/// The program that finds the films on pages, if the viewer has it: beside this one, in `bin`, or in `PATH`.
pub fn video_helper() -> Option<PathBuf> {
    let folder = crate::program::folder();
    let in_bin = || Some(folder.join("bin").join(VIDEO_HELPER)).filter(|file| file.is_file());
    let beside = Some(folder.join(VIDEO_HELPER)).filter(|file| file.is_file());
    beside.or_else(in_bin).or_else(|| web_video::helper(folder))
}

/// What this PC can do besides playing. Asks Windows and looks for programs.
pub fn abilities() -> Abilities {
    use crate::app::glue::{POWER, power_action};
    Abilities {
        power: POWER.into_iter().filter(|action| power::possible(power_action(*action))).collect(),
        web_helper: video_helper().is_some(),
        registered: crate::app::glue::is_registered(),
        licenses: crate::program::licenses().is_dir(),
    }
}

/// Fetches small pictures one at a time. Only the latest wish counts.
pub struct PreviewWorker {
    wish: Arc<(Mutex<Wish>, Condvar)>,
}

pub enum Wish {
    Nothing,
    Picture { core: Arc<dyn Core>, film: u32, at_ns: i64, width: u32 },
    Stop,
}

impl PreviewWorker {
    pub fn new(inbox: Arc<Inbox>) -> PreviewWorker {
        let wish = Arc::new((Mutex::new(Wish::Nothing), Condvar::new()));
        let for_thread = wish.clone();
        spawn("koma previews", move || {
            loop {
                let (lock, changed) = &*for_thread;
                let mut wish = lock.lock().unwrap_or_else(|e| e.into_inner());
                while matches!(*wish, Wish::Nothing) {
                    wish = changed.wait(wish).unwrap_or_else(|e| e.into_inner());
                }
                let Wish::Picture { core, film, at_ns, width } = std::mem::replace(&mut *wish, Wish::Nothing)
                else {
                    return;
                };
                drop(wish);
                let asked = Instant::now();
                let picture = core.thumbnail(at_ns, width);
                let time = asked.elapsed();
                if time > SLOW_PREVIEW {
                    log::warn(&format!("a preview at {} s took {} ms", at_ns / SECOND, time.as_millis()));
                }
                if let Some(picture) = picture {
                    inbox.post(Mail::Preview { film, at_ns, picture });
                }
            }
        });
        PreviewWorker { wish }
    }

    pub fn ask(&self, wish: Wish) {
        *self.wish.0.lock().unwrap_or_else(|e| e.into_inner()) = wish;
        self.wish.1.notify_one();
    }
}

/// Finds out how long files are, some at a time. A new question takes the place of whatever is still open of the last one.
pub struct LengthWorker(Sender<Vec<PathBuf>>);

impl LengthWorker {
    pub fn new(inbox: Arc<Inbox>) -> LengthWorker {
        let (ask, questions) = channel::<Vec<PathBuf>>();
        spawn("koma lengths", move || {
            let mut open = VecDeque::new();
            loop {
                let newer = if open.is_empty() {
                    questions.recv().map_err(TryRecvError::from)
                } else {
                    questions.try_recv()
                };
                match newer {
                    Ok(files) => open = files.into(),
                    Err(TryRecvError::Disconnected) => return,
                    Err(TryRecvError::Empty) => {
                        let files: Vec<PathBuf> = open.drain(..open.len().min(LENGTHS_AT_ONCE)).collect();
                        inbox.post(Mail::Lengths(lengths::of(files)));
                    }
                }
            }
        });
        LengthWorker(ask)
    }

    pub fn ask(&self, files: Vec<PathBuf>) {
        let _ = self.0.send(files);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_says_what_a_card_does_not_offer() {
        for (line, heard) in [
            ("frame generation: NvVFX_CreateEffect failed", Some((Setting::Smooth, Refusal::Unknown))),
            ("DLSS 5: DLSS 5 needs a newer driver", Some((Setting::Neural, Refusal::OldDriver))),
            ("DLSS 5: DLSS 5 is not available on this card", Some((Setting::Neural, Refusal::Card))),
            ("sound: the device is gone", None),
        ] {
            assert_eq!(refusal(line), heard, "{line}");
        }
    }

    #[test]
    fn a_late_answer_does_not_undo_a_newer_one() {
        let mut requests = Requests::default();
        let (slow, fast) = (requests.next(), requests.next());
        assert!(requests.serve(fast));
        assert!(!requests.serve(slow), "the viewer has something newer already");
        assert!(!requests.waiting());
        let (first, second) = (requests.next(), requests.next());
        assert!(requests.serve(first));
        assert!(requests.waiting());
        assert!(requests.serve(second), "in order, both count");
        let slow = requests.next();
        requests.overtake();
        assert!(!requests.serve(slow) && !requests.waiting());
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let folder = std::env::temp_dir().join(format!("koma-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            std::fs::write(self.0.join(name), text).unwrap();
            self.0.join(name)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const ONE_LINE: &str = "1\n00:00:01,000 --> 00:00:02,000\n海\n";

    fn names(given: &Given) -> Vec<String> {
        given.films.iter().map(|film| film.place.name()).collect()
    }

    #[test]
    fn dropped_files_are_told_apart() {
        let folder = Folder::new("files");
        folder.write("b 9.mkv", "");
        let files = ["b 10.mkv", "夏.srt", "b 9.mkv", "empty.srt", "signs.ass", "dvd.sub", "dvd.idx"];
        folder.write("夏.srt", ONE_LINE);
        folder.write("empty.srt", "");
        folder.write("dvd.idx", "");
        let mut places: Vec<Place> = files.iter().map(|name| Place::File(folder.0.join(name))).collect();
        places.push(Place::Web("https://example.org/a.mp4".into()));
        let given = look_through(places);
        assert_eq!(names(&given), ["b 9.mkv", "b 10.mkv", "a.mp4"]);
        assert_eq!(given.films.iter().map(|film| film.missing).collect::<Vec<_>>(), [false, true, false]);
        assert!(given.films[0].changed > 1_700_000_000);
        assert_eq!(given.subtitles.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["夏.srt"]);
        assert!(given.unreadable, "there is no line in empty.srt");
        let tracks = ["signs.ass", "dvd.idx"].map(|name| (TrackKind::Subtitle, folder.0.join(name)));
        assert_eq!(given.tracks, tracks, "the two files of a DVD are one");
    }

    #[test]
    fn a_playlist_becomes_its_films_and_comes_back() {
        let folder = Folder::new("list");
        folder.write("a.mkv", "");
        let film = |name: &str, length: Option<i64>| Film {
            length_ns: length,
            title: Some(format!("題 {name}")),
            ..film_of(folder.0.join(name))
        };
        let web = Film { title: Some("海".into()), ..Film::new(Place::Web("https://example.org/a".into())) };
        let films = [film("a.mkv", Some(90 * SECOND)), film("gone.mkv", None), web];
        let list = folder.0.join("前の.m3u8");
        write_list(&list, &films).unwrap();
        let given = look_through(vec![Place::File(list)]);
        assert_eq!(given.films, films);
    }

    #[test]
    fn a_list_asks_only_the_computer_on_which_it_is() {
        let files =
            [r"\\Nas\films\a.mkv", r"\\?\UNC\nas\films\b.mkv", r"\\stranger\films\c.mkv", r"C:\gone\d.mkv"];
        let entry = |file: &str| playlist::Entry {
            place: playlist::Place::File(file.into()),
            title: None,
            seconds: Some(5.0),
        };
        let read = |home: Option<&str>| {
            let films = films_of(files.map(entry).into(), home.map(str::to_string));
            assert!(
                films.iter().all(|film| film.length_ns == Some(5 * SECOND)),
                "that is in the list itself"
            );
            films.iter().map(|film| (film.unvisited, film.missing)).collect::<Vec<_>>()
        };
        let (waits, was_asked) = ((true, false), (false, true));
        assert_eq!(read(None), [waits, waits, waits, was_asked]);
        assert_eq!(read(Some("nas")), [was_asked, was_asked, waits, was_asked]);
        assert_eq!(disk::tests::asked("nas"), [Path::new(files[0]), Path::new(files[1])]);
        assert!(disk::tests::asked("stranger").is_empty());
    }

    #[test]
    fn what_lies_beside_a_film_is_sorted_by_who_reads_it() {
        let folder = Folder::new("beside");
        let film = folder.write("夏.mkv", "");
        folder.write("夏.ja.srt", ONE_LINE);
        folder.write("夏.ass", "");
        folder.write("夏.mka", "");
        let (subtitles, tracks) = beside(&film, true);
        assert_eq!(subtitles.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["夏.ja.srt"]);
        let expected =
            [(TrackKind::Subtitle, folder.0.join("夏.ass")), (TrackKind::Audio, folder.0.join("夏.mka"))];
        assert_eq!(tracks, expected);
        assert_eq!(beside(&film, false).1.len(), 1);
    }
}
