// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The command line. Options begin with `--` or, as in MPC, with `/`. A KOMA that is already open understands the same
//! words when another one hands them over.

use crate::core::Lack;
use crate::place::Place;
use crate::program::{self, NAME};
use crate::time::{MS, SECOND};
use crate::ui::actions::PowerAction;
use crate::ui::choices::after;
use crate::ui::events::Ending;
use std::path::{Path, PathBuf};

pub fn help() -> String {
    format!(
        "\
{} [options] [file, folder, list or address ...]

  --play, --pause                begin playing (usual), or stand still
  --full-screen, --minimized
  --monitor <n>                  full screen on this monitor
  --size <w>x<h>                 size of the picture in the window
  --start <ms>, --start-at <hh:mm:ss>
  --sub <file>, --dub <file>     subtitles or sound for the film
  --add                          behind the list of the open window
  --new                          a window of its own
  --close, --next, --sleep, --hibernate, --shutdown, --sign-out, --lock, --monitor-off
                                 after the end, this time only
  --settings <file>              keep the settings there instead of in %APPDATA%\\{NAME}
  --actions                      every action with its keys, one per line
  --demo                         a simulated film instead of the real core
  --pretend <what>               as if this PC had no-card, an old-driver, an old-card, an old-cpu, no-parts
                                 or no-runtime
  --ui-shot <folder> [--font <family>] [state ...]
                                 draw the interface into PNG files, without a window
  --script <steps>               run steps in a silent window in the background, then close it

Options can be written with / as well: /fullscreen, /startpos, /standby, /logoff, /monitoroff, /playnext ...",
        program::file_name()
    )
}

#[derive(Debug, PartialEq)]
pub enum Call {
    Player(Orders),
    Shots(Shots),
    Actions,
    Help,
}

/// Pictures of the interface.
#[derive(Debug, PartialEq)]
pub struct Shots {
    pub folder: PathBuf,
    /// Another font than the usual one.
    pub font: Option<String>,
    /// None means all.
    pub states: Vec<String>,
}

/// What this PC shall look like, to see what is said then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pretence {
    Lacks(Lack),
    /// NVIDIA's libraries are not there, and the viewer can have them fetched by a stand-in.
    NoParts,
    /// Microsoft's C++ runtime, which they need, is not there either.
    NoRuntime,
}

impl Pretence {
    fn named(name: &str) -> Option<Pretence> {
        Some(match name {
            "no-card" => Pretence::Lacks(Lack::Card),
            "old-driver" => Pretence::Lacks(Lack::NewDriver),
            "old-card" => Pretence::Lacks(Lack::NewCard),
            "old-cpu" => Pretence::Lacks(Lack::Processor),
            "no-parts" => Pretence::NoParts,
            "no-runtime" => Pretence::NoRuntime,
            _ => return None,
        })
    }
}

/// What a player shall do, whether it has just been started or is open already.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Orders {
    pub places: Vec<Place>,
    pub subtitles: Vec<PathBuf>,
    pub sound: Vec<PathBuf>,
    pub paused: Option<bool>,
    pub start_ns: Option<i64>,
    pub full_screen: bool,
    pub minimized: bool,
    pub monitor: Option<usize>,
    pub size: Option<(u32, u32)>,
    pub ending: Option<Ending>,
    pub add: bool,
    pub new_window: bool,
    pub demo: bool,
    pub pretend: Option<Pretence>,
    pub settings: Option<PathBuf>,
    pub script: Option<String>,
}

/// Names of an option without the signs before it. Those of MPC come last.
const NAMES: [(&str, &[&str]); 28] = [
    ("play", &[]),
    ("pause", &["open"]),
    ("full-screen", &["fullscreen"]),
    ("minimized", &[]),
    ("monitor", &[]),
    ("size", &["fixedsize"]),
    ("start", &[]),
    ("start-at", &["startpos"]),
    ("sub", &[]),
    ("dub", &[]),
    ("add", &[]),
    ("new", &[]),
    ("close", &[]),
    ("next", &["playnext"]),
    ("sleep", &["standby"]),
    ("hibernate", &[]),
    ("shutdown", &[]),
    ("sign-out", &["logoff"]),
    ("lock", &[]),
    ("monitor-off", &["monitoroff"]),
    ("settings", &[]),
    ("actions", &[]),
    ("demo", &[]),
    ("pretend", &[]),
    ("ui-shot", &[]),
    ("script", &[]),
    ("from", &[]),
    ("help", &["?", "h"]),
];

/// The option that a word stands for, or nothing when it is a file. A path can begin with `/` as well.
fn option(word: &str) -> Option<Result<&'static str, String>> {
    let known = |name: &str| {
        let is_it = |(first, others): &&(&str, &[&str])| {
            first.eq_ignore_ascii_case(name) || others.iter().any(|other| other.eq_ignore_ascii_case(name))
        };
        NAMES.iter().find(is_it).map(|(first, _)| *first)
    };
    match word.strip_prefix("--") {
        Some(name) => Some(known(name).ok_or(format!("unknown option {word}"))),
        None => known(word.strip_prefix('/')?).map(Ok),
    }
}

/// `1:02:03.5`, `90` or `1:30` in nanoseconds.
fn moment(text: &str) -> Option<i64> {
    let mut ns = 0i64;
    for part in text.split(':') {
        let seconds: f64 = part.parse().ok().filter(|seconds| (0.0..1e6).contains(seconds))?;
        ns = ns.checked_mul(60)?.checked_add((seconds * 1e9) as i64)?;
    }
    Some(ns)
}

/// Read the words after the name of the program. Relative names count from `folder`.
pub fn parse(words: &[String], folder: &Path) -> Result<Call, String> {
    let mut orders = Orders::default();
    let mut folder = folder.to_path_buf();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let Some(option) = option(word) else {
            orders.places.extend(place(word, &folder));
            continue;
        };
        let option = option?;
        let mut value = || words.next().ok_or(format!("{word} needs something after it"));
        match option {
            "play" => orders.paused = Some(false),
            "pause" => orders.paused = Some(true),
            "full-screen" => orders.full_screen = true,
            "minimized" => orders.minimized = true,
            "monitor" => {
                let number = value()?.parse::<usize>().ok().filter(|number| (1..=16).contains(number));
                orders.monitor = Some(number.ok_or("--monitor needs a number from 1")?);
            }
            "size" => {
                let text = value()?;
                let sides = text.split_once([',', 'x']).and_then(|(w, h)| w.parse().ok().zip(h.parse().ok()));
                orders.size = Some(sides.ok_or("--size needs a width and a height, like 1280x720")?);
            }
            "start" => {
                let ms = value()?.parse::<i64>().ok().filter(|ms| (0..1_000_000_000).contains(ms));
                orders.start_ns = Some(ms.ok_or("--start needs milliseconds")? * MS);
            }
            "start-at" => {
                orders.start_ns = Some(moment(value()?).ok_or("--start-at needs a time, like 1:02:03")?);
            }
            "sub" => orders.subtitles.push(whole(value()?, &folder)),
            "dub" => orders.sound.push(whole(value()?, &folder)),
            "add" => orders.add = true,
            "new" => orders.new_window = true,
            "close" => orders.ending = Some(Ending::After(after::CLOSE)),
            "next" => orders.ending = Some(Ending::After(after::NEXT)),
            "sleep" => orders.ending = Some(Ending::Power(PowerAction::Sleep)),
            "hibernate" => orders.ending = Some(Ending::Power(PowerAction::Hibernate)),
            "shutdown" => orders.ending = Some(Ending::Power(PowerAction::ShutDown)),
            "sign-out" => orders.ending = Some(Ending::Power(PowerAction::SignOut)),
            "lock" => orders.ending = Some(Ending::Power(PowerAction::Lock)),
            "monitor-off" => orders.ending = Some(Ending::Power(PowerAction::MonitorOff)),
            "settings" => orders.settings = Some(whole(value()?, &folder)),
            "demo" => orders.demo = true,
            "pretend" => {
                let what = value()?;
                orders.pretend = Some(Pretence::named(what).ok_or(format!("nobody can pretend {what}"))?);
            }
            "script" => orders.script = Some(value()?.clone()),
            "actions" => return Ok(Call::Actions),
            "ui-shot" => {
                let folder = whole(value()?, &folder);
                let mut states: Vec<String> = words.cloned().collect();
                let has_font = states.first().is_some_and(|word| word == "--font") && states.len() > 1;
                let font = if has_font { states.drain(..2).nth(1) } else { None };
                return Ok(Call::Shots(Shots { folder, font, states }));
            }
            // The folder in which another program was started.
            "from" => folder = value()?.into(),
            _ => return Ok(Call::Help),
        }
    }
    if orders.demo && orders.places.is_empty() {
        orders.places.extend(place("demo.mkv", &folder));
    }
    Ok(Call::Player(orders))
}

fn place(word: &str, folder: &Path) -> Option<Place> {
    Some(match Place::read(word)? {
        Place::File(path) => Place::File(whole(path, folder)),
        web => web,
    })
}

/// A path as Windows writes it, from its root on.
fn whole(path: impl AsRef<Path>, folder: &Path) -> PathBuf {
    let path = folder.join(path);
    std::path::absolute(&path).unwrap_or(path)
}

/// The words to hand over to a player that is open already.
pub fn handed_over(words: &[String], folder: &Path) -> Vec<String> {
    let from = ["--from".to_string(), folder.to_string_lossy().into_owned()];
    from.into_iter().chain(words.iter().cloned()).collect()
}

/// Orders that shall go to a window of their own whatever the settings say, because they are about one.
impl Orders {
    pub fn wants_own_window(&self) -> bool {
        let trial = self.demo || self.pretend.is_some() || self.script.is_some();
        self.new_window || trial || self.settings.is_some()
    }

    pub fn start(&self) -> Option<i64> {
        self.start_ns.map(|ns| ns.min(i64::MAX / SECOND * SECOND))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Call, String> {
        let words: Vec<String> =
            line.split(' ').filter(|word| !word.is_empty()).map(str::to_string).collect();
        parse(&words, Path::new(r"C:\films"))
    }

    fn orders(line: &str) -> Orders {
        match read(line) {
            Ok(Call::Player(orders)) => orders,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn files_and_addresses_in_their_order() {
        let places = orders(r"a.mkv D:\b.mkv https://example.org/c ..\d").places;
        let file = |path: &str| Place::File(path.into());
        let web = Place::Web("https://example.org/c".into());
        assert_eq!(places, [file(r"C:\films\a.mkv"), file(r"D:\b.mkv"), web, file(r"C:\d")]);
    }

    #[test]
    fn options_work_with_two_strokes_and_like_in_mpc() {
        for line in [
            "a.mkv --full-screen --start-at 1:30 --sub a.srt",
            "/fullscreen /startpos 00:01:30 /sub a.srt a.mkv",
        ] {
            let orders = orders(line);
            assert!(orders.full_screen && orders.places.len() == 1, "{line}");
            assert_eq!(orders.start(), Some(90 * SECOND), "{line}");
            assert_eq!(orders.subtitles, [PathBuf::from(r"C:\films\a.srt")]);
        }
        assert_eq!(orders("/standby").ending, Some(Ending::Power(PowerAction::Sleep)));
        assert_eq!(orders("/logoff").ending, Some(Ending::Power(PowerAction::SignOut)));
        assert_eq!(orders("/playnext /add").ending, Some(Ending::After(after::NEXT)));
        assert_eq!(orders("--start 1500 --pause").start(), Some(1500 * MS));
        assert_eq!(
            (orders("--size 1280x720").size, orders("--monitor 2").monitor),
            (Some((1280, 720)), Some(2))
        );
    }

    #[test]
    fn a_path_with_a_stroke_is_no_option() {
        assert_eq!(orders("/unknown.mkv").places.len(), 1);
    }

    #[test]
    fn mistakes_are_named() {
        assert!(read("--fulscreen").is_err_and(|e| e.contains("--fulscreen")));
        for line in ["--start soon", "--start-at", "--size 10", "--monitor 0", "--sub"] {
            assert!(read(line).is_err(), "{line}");
        }
        assert_eq!(read("/?"), Ok(Call::Help));
    }

    #[test]
    fn orders_for_another_window_count_from_where_they_were_given() {
        let words = handed_over(&["a.mkv".into(), "--add".into()], Path::new(r"E:\new"));
        let Ok(Call::Player(orders)) = parse(&words, Path::new(r"C:\")) else { panic!("{words:?}") };
        assert_eq!(orders.places, [Place::File(r"E:\new\a.mkv".into())]);
        assert!(orders.add && !orders.wants_own_window());
    }

    #[test]
    fn a_demo_has_a_film_of_its_own() {
        assert_eq!(orders("--demo").places[0].name(), "demo.mkv");
        assert_eq!(orders("--demo song.flac").places[0].name(), "song.flac");
    }
}
