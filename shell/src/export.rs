// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Writing a film with the effects into a new file. `koma_export.exe` does the work, in a process of its own
//! that outlives this one. How it is called and what it says is in `docs/CONTRACT.md`, section 3.

use crate::workers::spawn;
use crate::{disk, log};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::Duration;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, TerminateProcess, WaitForSingleObject,
};

/// After `stop` the program finishes the picture it is working on. One that hangs is ended by force.
const STOP_TIME: Duration = Duration::from_secs(10);
/// Exit code of a program that was stopped.
const STOPPED: i32 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Codec {
    #[default]
    H264,
    Hevc,
    Av1,
}

impl Codec {
    pub const ALL: [Codec; 3] = [Codec::H264, Codec::Hevc, Codec::Av1];

    /// As the program and the settings file spell it.
    pub fn name(self) -> &'static str {
        match self {
            Codec::H264 => "h264",
            Codec::Hevc => "hevc",
            Codec::Av1 => "av1",
        }
    }

    pub fn named(name: &str) -> Option<Codec> {
        Codec::ALL.into_iter().find(|codec| codec.name() == name)
    }
}

/// What the new file is like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recipe {
    /// Short side of the picture in pixels, 0 for the size of the film.
    pub size: u32,
    /// Quality of the enlarged picture, as `KOMA_OPT_UPSCALE`.
    pub upscale: u32,
    /// Pictures per second, 0 for those of the film.
    pub rate: u32,
    /// Strength of DLSS 5 in permille.
    pub neural: u32,
    pub codec: Codec,
    /// Go before all other work on the graphics card.
    pub hurry: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub film: PathBuf,
    pub target: PathBuf,
    /// [`written_at`] of the file that the new one may replace, as it was when the viewer agreed to that.
    pub replaces: u64,
    /// The folder with NVIDIA's libraries.
    pub runtime: PathBuf,
    pub recipe: Recipe,
    pub sound: Sound,
}

/// When a file was written last, in units of 100 ns, or 0 when there is none.
pub fn written_at(file: &Path) -> u64 {
    disk::about(file).map_or(0, |about| about.last_write_time())
}

/// The track that the new file gets, by its id in the file that it is in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Sound {
    /// The one of the film that plays first.
    #[default]
    Usual,
    OfFilm(i32),
    /// The viewer has added this file to the film.
    Of(PathBuf, i32),
}

impl Job {
    fn arguments(&self) -> Vec<OsString> {
        let Recipe { size, upscale, rate, neural, codec, hurry } = self.recipe;
        let mut arguments = vec![self.film.clone().into(), self.target.clone().into()];
        arguments.extend(["--runtime".into(), self.runtime.clone().into()]);
        let mut add = |name: &str, value: &dyn std::fmt::Display| {
            arguments.extend([OsString::from(name), OsString::from(value.to_string())]);
        };
        add("--replaces", &self.replaces);
        add("--size", &size);
        add("--rate", &rate);
        add("--upscale", &upscale);
        add("--neural", &neural);
        add("--codec", &codec.name());
        if hurry {
            add("--hurry", &1);
        }
        if let Sound::OfFilm(track) | Sound::Of(_, track) = &self.sound {
            add("--sound", track);
        }
        if let Sound::Of(file, _) = &self.sound {
            arguments.extend(["--sound-file".into(), file.clone().into()]);
        }
        arguments
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Progress {
        permille: u32,
        seconds_left: Option<u32>,
    },
    /// The last news.
    Over(Outcome),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The new file, which can have another name than it was to have.
    Done(PathBuf),
    Stopped,
    /// Why, in the words of the program.
    Failed(String),
}

/// A line the program has written.
#[derive(Debug, PartialEq)]
enum Line<'a> {
    /// What the file is called while it is not complete.
    Part(&'a str),
    Progress {
        permille: u32,
        seconds_left: Option<u32>,
    },
    /// Somebody has taken the name meanwhile, and the new file is called this.
    Named(&'a str),
    Done,
    Failed(&'a str),
    /// For the log.
    Other(&'a str),
}

impl Line<'_> {
    fn read(line: &str) -> Line<'_> {
        let line = line.trim();
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "part" => Line::Part(rest),
            "progress" => {
                let mut numbers = rest.split_whitespace().map(|number| number.parse::<f64>().ok());
                let permille = numbers.next().flatten();
                let seconds = numbers.nth(1).flatten().filter(|seconds| *seconds >= 0.0);
                match permille {
                    Some(permille) => Line::Progress {
                        permille: permille.clamp(0.0, 1000.0) as u32,
                        seconds_left: seconds.map(|seconds| seconds.round() as u32),
                    },
                    None => Line::Other(line),
                }
            }
            "named" => Line::Named(rest),
            "done" => Line::Done,
            "failed" => Line::Failed(rest),
            _ => Line::Other(line),
        }
    }
}

/// Start `program`. The first half can stop it, the second one tells what it says.
pub fn start(program: &Path, job: &Job) -> std::io::Result<(Export, Work)> {
    let mut child = begin(program, job)?;
    let export = Export { input: child.stdin.take(), process: child.as_handle().try_clone_to_owned()? };
    let mut others = vec![job.film.clone()];
    if let Sound::Of(file, _) = &job.sound {
        others.push(file.clone());
    }
    Ok((export, Work { child, part: None, target: job.target.clone(), others }))
}

/// A program at work. Dropping this leaves it alone.
pub struct Export {
    input: Option<ChildStdin>,
    process: OwnedHandle,
}

impl Export {
    /// Ask the program to end. Its last news comes when it has.
    pub fn stop(&mut self) {
        self.stop_within(STOP_TIME);
    }

    fn stop_within(&mut self, time: Duration) {
        let (Some(mut input), Ok(process)) = (self.input.take(), self.process.try_clone()) else { return };
        spawn("koma export stop", move || {
            let asked = input.write_all(b"stop\n").and_then(|()| input.flush());
            let process = HANDLE(process.as_raw_handle());
            unsafe {
                if WaitForSingleObject(process, time.as_millis() as u32) == WAIT_TIMEOUT {
                    log::error(&format!("the export did not stop by itself ({asked:?}) and was ended"));
                    let _ = TerminateProcess(process, STOPPED as u32);
                }
            }
        });
    }
}

/// Some programs that start KOMA hold everything together in a job that ends with them. The export leaves it,
/// if it may.
fn begin(program: &Path, job: &Job) -> std::io::Result<Child> {
    let run = |flags: u32| {
        Command::new(program)
            .args(job.arguments())
            // The folder in which KOMA was started must not be held for as long as the export takes.
            .current_dir(program.parent().unwrap_or(Path::new(".")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    match run(CREATE_NO_WINDOW.0 | CREATE_BREAKAWAY_FROM_JOB.0) {
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED.0 as i32) => run(CREATE_NO_WINDOW.0),
        started => started,
    }
}

/// What the program says, up to its end.
pub struct Work {
    child: Child,
    part: Option<PathBuf>,
    /// What the new file is called.
    target: PathBuf,
    /// The other files of this work, whose names do not belong into the log either.
    others: Vec<PathBuf>,
}

impl Work {
    /// Listen until the program is gone, so on a thread of its own.
    pub fn follow(mut self, tell: impl Fn(News)) {
        let (outcome, said_why) = self.listen(&tell);
        if let Outcome::Failed(reason) = &outcome {
            log::error(&format!("the export failed: {}", self.nameless(reason)));
        }
        // A program that was ended or has crashed could not clean up after itself. One that says why it failed has,
        // and what it leaves then is meant to stay.
        if !matches!(outcome, Outcome::Done(_))
            && !said_why
            && let Some(part) = &self.part
        {
            let _ = std::fs::remove_file(part);
        }
        tell(News::Over(outcome));
    }

    fn nameless(&self, line: &str) -> String {
        let files: Vec<&Path> = self.others.iter().chain([&self.target]).map(PathBuf::as_path).collect();
        log::nameless(line, &files)
    }

    /// How it ended, and whether the program itself gave a reason.
    fn listen(&mut self, tell: &impl Fn(News)) -> (Outcome, bool) {
        let mut reason = None;
        let mut output = self.child.stdout.take().map(BufReader::new);
        let mut line = Vec::new();
        while output
            .as_mut()
            .is_some_and(|output| output.read_until(b'\n', &mut line).is_ok_and(|read| read > 0))
        {
            match Line::read(&String::from_utf8_lossy(&line)) {
                Line::Part(path) => self.part = Some(path.into()),
                Line::Progress { permille, seconds_left } => tell(News::Progress { permille, seconds_left }),
                Line::Named(path) => {
                    log::info("export: its name was taken meanwhile, so it has another one");
                    self.others.push(std::mem::replace(&mut self.target, path.into()));
                }
                Line::Done => {}
                Line::Failed(text) => reason = Some(text.to_string()),
                Line::Other(text) => log::info(&format!("export: {}", self.nameless(text))),
            }
            line.clear();
        }
        let said_why = reason.is_some();
        let outcome = match (self.child.wait().ok().and_then(|status| status.code()), reason) {
            (Some(0), _) => Outcome::Done(self.target.clone()),
            (Some(STOPPED), _) => Outcome::Stopped,
            (_, Some(reason)) => Outcome::Failed(reason),
            (code, None) => {
                Outcome::Failed(format!("the program ended by itself, code {:#x}", code.unwrap_or(-1)))
            }
        };
        (outcome, said_why)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    /// The stand-in, which `cargo test` builds along with the tests.
    pub fn stand_in() -> PathBuf {
        let test = std::env::current_exe().unwrap();
        let mut places = test.ancestors().map(|folder| folder.join("examples/koma_export.exe"));
        places.find(|program| program.is_file()).expect("run `cargo build --example koma_export` first")
    }

    /// A folder with a film in it, gone after the test.
    pub struct Studio {
        pub folder: PathBuf,
        pub film: PathBuf,
    }

    impl Studio {
        pub fn new(film: &str) -> Studio {
            let folder =
                std::env::temp_dir().join(format!("koma 書き出し {}", std::process::id())).join(film);
            std::fs::create_dir_all(&folder).unwrap();
            let film = folder.join(film);
            std::fs::write(&film, "a film").unwrap();
            Studio { folder, film }
        }

        fn job(&self) -> Job {
            let recipe =
                Recipe { size: 1440, upscale: 2, rate: 60, neural: 700, codec: Codec::Hevc, hurry: true };
            let target = self.folder.join("新しい 動画 1440p 60fps.mp4");
            let (replaces, runtime) = (written_at(&target), "C:/libraries".into());
            Job { film: self.film.clone(), target, replaces, runtime, recipe, sound: Sound::OfFilm(1) }
        }

        fn start(&self) -> (Export, Receiver<News>) {
            let (tell, told) = channel();
            let (export, work) = start(&stand_in(), &self.job()).unwrap();
            std::thread::spawn(move || work.follow(|news| tell.send(news).unwrap_or_default()));
            (export, told)
        }

        /// The files beside the film.
        pub fn files(&self) -> Vec<String> {
            let entries = std::fs::read_dir(&self.folder).unwrap().flatten().map(|entry| entry.path());
            let others = entries.filter(|path| *path != self.film);
            others.map(|path| path.file_name().unwrap().to_string_lossy().into_owned()).collect()
        }
    }

    impl Drop for Studio {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
            // The folder around it goes with the last test.
            let _ = self.folder.parent().map(std::fs::remove_dir);
        }
    }

    /// Everything the export tells, up to its end.
    fn listen(told: &Receiver<News>) -> (Vec<News>, Outcome) {
        let mut progress = Vec::new();
        loop {
            match told.recv_timeout(Duration::from_secs(20)).expect("the export has to end") {
                News::Over(outcome) => return (progress, outcome),
                news => progress.push(news),
            }
        }
    }

    #[test]
    fn a_film_is_written_with_what_was_asked_for() {
        let studio = Studio::new("夏の終わり 第3話.mkv");
        let (_export, told) = studio.start();
        let (progress, outcome) = listen(&told);
        assert_eq!(outcome, Outcome::Done(studio.job().target));
        assert_eq!(progress[0], News::Progress { permille: 0, seconds_left: None });
        assert_eq!(progress.last(), Some(&News::Progress { permille: 999, seconds_left: None }));
        assert!(progress.contains(&News::Progress { permille: 500, seconds_left: Some(1) }));
        assert_eq!(studio.files(), ["新しい 動画 1440p 60fps.mp4"]);
        // The stand-in writes its arguments down, and they have to survive spaces and Japanese names.
        let target = studio.job().target;
        let heard = std::fs::read_to_string(&target).unwrap();
        let options = "--runtime C:/libraries --replaces 0 --size 1440 --rate 60 --upscale 2 --neural 700 --codec hevc \
                       --hurry 1 --sound 1";
        let expected =
            format!("{}\n{}\n{}", studio.film.display(), target.display(), options.replace(' ', "\n"));
        assert_eq!(heard, expected);
    }

    #[test]
    fn the_log_hears_no_names() {
        let (film, target) = (PathBuf::from("C:\\動画\\夏.mkv"), PathBuf::from("D:\\新\\夏 4K.mp4"));
        let line = "D:/新/夏 4K.mp4: disk full while reading C:\\動画\\夏.mkv, 夏.mkv ends here";
        assert_eq!(log::nameless(line, &[&film, &target]), "…: disk full while reading …, … ends here");
    }

    #[test]
    fn a_failure_brings_its_reason_and_leaves_nothing_behind() {
        let studio = Studio::new("it fails.mkv");
        let (_export, told) = studio.start();
        assert_eq!(listen(&told).1, Outcome::Failed("encoder: No space left on device".into()));
        assert!(studio.files().is_empty());
    }

    #[test]
    fn a_program_that_dies_in_the_middle_is_a_failure() {
        let studio = Studio::new("it dies.mkv");
        let (_export, told) = studio.start();
        let (progress, outcome) = listen(&told);
        assert!(progress.len() > 10);
        assert_eq!(outcome, Outcome::Failed("the program ended by itself, code 0xc0000005".into()));
        assert!(studio.files().is_empty(), "the part it left is removed");
    }

    /// Such a file can be anything, even the film itself.
    #[test]
    fn a_file_that_only_looks_like_the_unfinished_one_stays() {
        let studio = Studio::new("dies.mkv");
        let mine = "新しい 動画 1440p 60fps.mp4.part";
        std::fs::write(studio.folder.join(mine), "mine").unwrap();
        let (_export, told) = studio.start();
        assert!(matches!(listen(&told).1, Outcome::Failed(_)));
        assert_eq!(studio.files(), [mine]);
        assert_eq!(std::fs::read_to_string(studio.folder.join(mine)).unwrap(), "mine");
    }

    #[test]
    fn a_finished_film_without_its_name_stays() {
        let studio = Studio::new("nameless.mkv");
        let (_export, told) = studio.start();
        let Outcome::Failed(reason) = listen(&told).1 else { panic!("it has no name") };
        assert!(reason.contains("is now called"), "{reason}");
        assert_eq!(studio.files(), ["新しい 動画 1440p 60fps.mp4.part"]);
    }

    #[test]
    fn stopping_ends_it_early() {
        let studio = Studio::new("slow.mkv");
        let (mut export, told) = studio.start();
        assert_eq!(told.recv().unwrap(), News::Progress { permille: 0, seconds_left: None });
        let asked = Instant::now();
        export.stop();
        export.stop();
        assert_eq!(listen(&told).1, Outcome::Stopped);
        assert!(asked.elapsed() < Duration::from_secs(3));
        assert!(studio.files().is_empty());
    }

    #[test]
    fn a_program_that_does_not_listen_is_ended_by_force() {
        let studio = Studio::new("hangs.mkv");
        let (mut export, told) = studio.start();
        told.recv().unwrap();
        export.stop_within(Duration::from_millis(300));
        assert_eq!(listen(&told).1, Outcome::Stopped);
        assert!(studio.files().is_empty());
    }

    #[test]
    fn a_file_with_the_same_name_is_replaced_only_at_the_end() {
        let old = |studio: &Studio| std::fs::read_to_string(studio.job().target).unwrap() == "the old one";
        for (film, stays) in [("it fails twice.mkv", true), ("good.mkv", false)] {
            let studio = Studio::new(film);
            std::fs::write(studio.job().target, "the old one").unwrap();
            let (_export, told) = studio.start();
            told.recv().unwrap();
            assert!(old(&studio), "while the work goes on");
            listen(&told);
            assert_eq!(old(&studio), stays);
        }
    }

    #[test]
    fn the_work_goes_on_when_nobody_holds_it_any_more() {
        let studio = Studio::new("left alone.mkv");
        let (export, told) = studio.start();
        drop(export);
        assert!(matches!(listen(&told).1, Outcome::Done(_)));
    }

    #[test]
    fn a_film_whose_name_was_taken_meanwhile_is_found_under_its_new_one() {
        let studio = Studio::new("taken.mkv");
        let (_export, told) = studio.start();
        let named = ["新しい 動画 1440p 60fps (2).mp4", "新しい 動画 1440p 60fps.mp4"];
        assert_eq!(listen(&told).1, Outcome::Done(studio.folder.join(named[0])));
        assert_eq!(studio.files(), named);
        assert_eq!(std::fs::read_to_string(studio.folder.join(named[1])).unwrap(), "of somebody else");
    }

    #[test]
    fn only_the_file_that_the_viewer_has_seen_is_lost() {
        let studio = Studio::new("replaced.mkv");
        let target = studio.job().target;
        assert_eq!(studio.job().replaces, 0, "nothing is there yet");
        std::fs::write(&target, "seen").unwrap();
        let seen = studio.job();
        // By the time the work begins, somebody has written it anew.
        std::fs::write(&target, "newer").unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options().write(true).open(&target).unwrap().set_modified(later).unwrap();
        let export = |job: &Job| {
            let (tell, told) = channel();
            let (_export, work) = start(&stand_in(), job).unwrap();
            work.follow(|news| tell.send(news).unwrap_or_default());
            listen(&told).1
        };
        let beside = |number: u32| studio.folder.join(format!("新しい 動画 1440p 60fps ({number}).mp4"));
        assert_eq!(export(&seen), Outcome::Done(beside(2)));
        assert_eq!(export(&Job { replaces: 0, ..seen }), Outcome::Done(beside(3)));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "newer");
        assert_eq!(export(&studio.job()), Outcome::Done(target.clone()));
        assert!(
            std::fs::read_to_string(&target).unwrap().contains("--replaces"),
            "now the viewer has seen it"
        );
    }

    #[test]
    fn the_sound_of_another_file_is_named_with_its_own_track() {
        let sound = Sound::Of("C:/動画/吹き替え 1.mka".into(), 0);
        let job = Job { sound, ..Studio::new("dubbed.mkv").job() };
        let arguments = job.arguments();
        assert_eq!(
            arguments[arguments.len() - 4..],
            ["--sound", "0", "--sound-file", "C:/動画/吹き替え 1.mka"]
        );
    }

    #[test]
    fn a_missing_program_is_told_at_once() {
        let studio = Studio::new("film.mkv");
        assert!(start(&studio.folder.join("koma_export.exe"), &studio.job()).is_err());
    }

    #[test]
    fn lines_are_read_as_the_contract_says() {
        assert_eq!(
            Line::read("progress 423 118.2 80\r\n"),
            Line::Progress { permille: 423, seconds_left: Some(80) }
        );
        assert_eq!(Line::read("progress 999 0 -1"), Line::Progress { permille: 999, seconds_left: None });
        assert_eq!(Line::read("part D:/動画 1/a b.mp4.part\r\n"), Line::Part("D:/動画 1/a b.mp4.part"));
        assert_eq!(Line::read("done 123456"), Line::Done);
        assert_eq!(Line::read("named D:/動画 1/a b (2).mp4\r\n"), Line::Named("D:/動画 1/a b (2).mp4"));
        assert_eq!(Line::read("failed no decoder for av1"), Line::Failed("no decoder for av1"));
        assert_eq!(Line::read("note the sound is converted"), Line::Other("note the sound is converted"));
        assert_eq!(Line::read("progress soon"), Line::Other("progress soon"));
    }
}
