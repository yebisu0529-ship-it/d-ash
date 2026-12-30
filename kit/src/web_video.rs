// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Films on the pages of video sites. `yt-dlp` knows how to find them, when the viewer has it.

use crate::playlist::MOST_SECONDS;
use crate::{places, text};
use std::io::Read;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME, WaitForSingleObject,
};
use windows::core::Result as WinResult;

/// Slow sites need half a minute. After this the program hangs.
const LONGEST_WAIT: Duration = Duration::from_secs(120);
/// How soon it notices that the viewer does not want to wait any longer.
const GLANCE: Duration = Duration::from_millis(30);
/// Much more than it ever has to say.
const LONGEST_ANSWER: u64 = 4 << 20;

/// What the program is asked for, one line each. `j` writes it as JSON, which has no line breaks and only plain letters.
const QUESTIONS: [&str; 6] = [
    "title %(title)j",
    "seconds %(duration)j",
    "address %(requested_formats.0.url,url)j",
    "sound %(requested_formats.1.url)j",
    "headers %(requested_formats.0.http_headers,http_headers)j",
    "cookies %(requested_formats.0.cookies,cookies)j",
];

const OPTIONS: [&str; 14] = [
    // The settings of the viewer are for downloading, and could write files or start programs.
    "--ignore-config",
    "--no-playlist",
    // Of a page with several films the first one.
    "--playlist-items",
    "1",
    "--no-warnings",
    "--no-progress",
    "--socket-timeout",
    "15",
    // Picture and sound on their own are the best ones, but not every site has them.
    "--format",
    "bv*+ba/b/bv*/ba",
    // Not more than 4K, and not HDR when the same picture is there in SDR.
    "--format-sort",
    "res:2160,fps,hdr:SDR",
    "--output-na-placeholder",
    "null",
];

/// Plays without help. Everything else on the web is a page.
const MEDIA: [&str; 45] = [
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "ts", "m2ts", "mts", "mpg", "mpeg", "m2v", "vob", "wmv",
    "asf", "flv", "f4v", "3gp", "3g2", "ogv", "ogm", "mxf", "divx", "rm", "rmvb", "mp3", "m4a", "m4b", "aac",
    "ac3", "eac3", "dts", "flac", "wav", "ogg", "oga", "opus", "wma", "mka", "aif", "aiff", "ape", "tta",
    "m3u8", "mpd",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub title: String,
    /// Not known for something that is live.
    pub seconds: Option<f64>,
    /// The film, or only its picture when there is `sound`.
    pub address: String,
    pub sound: Option<String>,
    /// Lines for HTTP, each ending in `\r\n`. The site refuses whoever comes without them.
    pub headers: String,
}

/// `yt-dlp.exe` beside the player, or else in one of the folders of `PATH`.
pub fn helper(program_folder: &Path) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    helper_in(std::iter::once(program_folder.to_path_buf()).chain(std::env::split_paths(&path)))
}

fn helper_in(folders: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    // A folder without its beginning would be looked for wherever the player was started.
    let programs = folders.filter(|folder| folder.is_absolute()).map(|folder| folder.join("yt-dlp.exe"));
    programs.into_iter().find(|program| program.is_file())
}

/// Whether the player can play what is at this address by itself, as far as the address tells. Only pages of the web need help.
pub fn is_media(address: &str) -> bool {
    let Some(scheme) = places::scheme(address) else { return false };
    if !is_web(scheme) {
        return true;
    }
    let path = address[scheme.len() + 3..].split(['?', '#']).next().unwrap_or_default();
    let name = path.split_once('/').and_then(|(_, path)| path.rsplit('/').next());
    let extension = name.and_then(|name| name.rsplit_once('.')).map(|(_, extension)| extension);
    extension.is_some_and(|extension| MEDIA.iter().any(|known| known.eq_ignore_ascii_case(extension)))
}

fn is_web(scheme: &str) -> bool {
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

/// Find the film on a page: its best picture and sound, up to 4K. Takes seconds, on a worker thread. Setting `stop` ends
/// it at once.
pub fn resolve(helper: &Path, address: &str, stop: &AtomicBool) -> Result<Found, String> {
    // The program would also take other things, such as words to search for.
    let page = places::address(address).filter(|address| places::scheme(address).is_some_and(is_web));
    let page = page.ok_or_else(|| without_secrets(&format!("{address} is not a web page")))?;
    let answer = ask(helper, &["--", &page], stop, LONGEST_WAIT)?;
    let found = if answer.status.success() { read(&answer.output) } else { None };
    found.ok_or_else(|| answer.complaint())
}

/// For the log. What stands behind the question mark of an address, or before the `@`, can open the account of the viewer.
fn without_secrets(text: &str) -> String {
    let edge = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>');
    let word = |word: &str| {
        let (address, after) = word.split_at(word.trim_end_matches(edge).len());
        let Some((scheme, rest)) = address.split_once("://") else { return word.to_string() };
        let shown = rest.split(['?', '#']).next().unwrap_or_default();
        let (host, path) = shown.split_at(shown.find('/').unwrap_or(shown.len()));
        let host = host.rsplit('@').next().unwrap_or_default();
        let cut = if shown.len() < rest.len() { "?..." } else { "" };
        format!("{scheme}://{host}{path}{cut}{after}")
    };
    text.split_inclusive(edge).map(word).collect()
}

struct Answer {
    output: String,
    errors: String,
    status: ExitStatus,
}

impl Answer {
    fn complaint(&self) -> String {
        let mut lines = self.errors.lines().map(str::trim).filter(|line| !line.is_empty());
        match lines.clone().rfind(|line| line.starts_with("ERROR:")).or_else(|| lines.next_back()) {
            Some(line) => without_secrets(line.trim_start_matches("ERROR:").trim()),
            None => format!("yt-dlp found nothing ({})", self.status),
        }
    }
}

/// Run the program, without a window, and take down what it says.
fn ask(helper: &Path, about: &[&str], stop: &AtomicBool, longest: Duration) -> Result<Answer, String> {
    let begin = || -> std::io::Result<(Child, OwnedHandle)> {
        let mut child = Command::new(helper)
            .args(OPTIONS)
            .args(QUESTIONS.iter().flat_map(|question| ["--print", question]))
            .args(about)
            .current_dir(helper.parent().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0)
            .spawn()?;
        match unsafe { let_run(&child) } {
            Ok(job) => Ok((child, job)),
            Err(e) => {
                let _ = child.kill();
                Err(e.into())
            }
        }
    };
    let (mut child, job) = begin().map_err(|e| format!("{} does not start: {e}", helper.display()))?;

    let listen = |pipe: Option<Box<dyn Read + Send>>| {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(LONGEST_ANSWER).read_to_end(&mut bytes);
        }
        text::unmarked(&bytes)
    };
    let (output, errors) = (child.stdout.take(), child.stderr.take());
    std::thread::scope(|scope| {
        let output = scope.spawn(move || listen(output.map(|pipe| Box::new(pipe) as _)));
        let errors = scope.spawn(move || listen(errors.map(|pipe| Box::new(pipe) as _)));
        let begun = Instant::now();
        let ended = loop {
            if let Ok(Some(status)) = child.try_wait() {
                break Ok(status);
            }
            if stop.load(Ordering::Relaxed) {
                break Err("stopped".to_string());
            }
            if begun.elapsed() > longest {
                break Err(format!("yt-dlp did not answer within {} seconds", longest.as_secs()));
            }
            unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), GLANCE.as_millis() as u32) };
        };
        // Whatever it has started ends as well. Before that nobody would hear the end of what it says.
        drop(job);
        let _ = child.wait();
        let said = |listener: std::thread::ScopedJoinHandle<String>| listener.join().unwrap_or_default();
        let (output, errors) = (said(output), said(errors));
        ended.map(|status| Answer { output, errors, status })
    })
}

/// The program often is only a starter for another one, which would go on when the first is ended. A job holds all of them
/// together, and ends with the last handle to it, also when the player crashes. So the program waits until it is in there.
unsafe fn let_run(child: &Child) -> WinResult<OwnedHandle> {
    let job = OwnedHandle::from_raw_handle(CreateJobObjectW(None, None)?.0);
    let mut rules = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    rules.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let (rules, size) = (&raw const rules as *const _, size_of_val(&rules) as u32);
    let handle = HANDLE(job.as_raw_handle());
    SetInformationJobObject(handle, JobObjectExtendedLimitInformation, rules, size)?;
    AssignProcessToJobObject(handle, HANDLE(child.as_raw_handle()))?;

    let threads = OwnedHandle::from_raw_handle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?.0);
    let threads = HANDLE(threads.as_raw_handle());
    let mut thread = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
    let mut next = Thread32First(threads, &mut thread);
    while next.is_ok() {
        if thread.th32OwnerProcessID == child.id() {
            let own = OwnedHandle::from_raw_handle(
                OpenThread(THREAD_SUSPEND_RESUME, false, thread.th32ThreadID)?.0,
            );
            ResumeThread(HANDLE(own.as_raw_handle()));
        }
        next = Thread32Next(threads, &mut thread);
    }
    Ok(job)
}

/// The answers to [`QUESTIONS`], or `None` when there is nothing to play among them.
fn read(output: &str) -> Option<Found> {
    let answer = |name: &str| {
        let mut lines = output.lines().filter_map(|line| line.split_once(' '));
        // Should there be several films after all, the first one counts.
        lines.find(|(word, _)| *word == name).map(|(_, value)| Json(value.trim()))
    };
    let text = |name| answer(name).and_then(|value| value.only(Json::text));
    let place = |name| text(name).and_then(|text| places::address(&text));
    let address = place("address")?;
    let headers = answer("headers").and_then(|value| value.only(Json::pairs)).unwrap_or_default();
    let headers = headers.iter().filter_map(|(name, value)| header_line(name, value));
    let cookies = text("cookies").unwrap_or_default();
    let seconds = answer("seconds").and_then(|value| value.0.parse().ok());
    Some(Found {
        title: text("title").unwrap_or_default(),
        seconds: seconds.filter(|seconds| *seconds > 0.0 && *seconds < MOST_SECONDS),
        address,
        sound: place("sound"),
        headers: headers.chain(cookie_lines(&cookies)).collect(),
    })
}

/// These say who the viewer is. A header goes along to every server that has a part in the film, and to wherever those lead, so
/// only cookies can be used, which say themselves where they belong.
const PERSONAL: [&str; 3] = ["Cookie", "Set-Cookie", "Authorization"];

/// A site must not be able to add lines of its own.
fn header_line(name: &str, value: &str) -> Option<String> {
    let good = !name.is_empty()
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        && !value.contains(char::is_control)
        && !PERSONAL.iter().any(|personal| name.eq_ignore_ascii_case(personal));
    good.then(|| format!("{name}: {value}\r\n"))
}

/// `a=1; Domain=.example; Path=/; Secure; Expires=1; b=2; Domain=.example` is about the cookies `a` and `b`. Each of them gets a
/// line, as a server would send it. One that does not say where it belongs is left out.
fn cookie_lines(text: &str) -> Vec<String> {
    // The cookie, where it belongs, and whether it can be understood.
    let mut cookies: Vec<(Vec<&str>, bool, bool)> = Vec::new();
    for part in text.split("; ") {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let is_cookie = part.contains('=') && !["Domain", "Path", "Expires", "Version"].contains(&name);
        if is_cookie {
            let is_good = !name.is_empty() && !part.contains(|c: char| c == ';' || c.is_control());
            cookies.push((vec![part], false, is_good));
            continue;
        }
        let Some((parts, has_home, is_good)) = cookies.last_mut() else { continue };
        *is_good &= !part.contains(|c: char| c == ';' || c.is_control());
        match name {
            "Domain" => {
                *has_home = !value.trim_matches('.').is_empty();
                parts.push(part);
            }
            "Path" | "Secure" => parts.push(part),
            "Expires" | "Version" => {}
            // The rest of a value with a semicolon in it.
            _ => *is_good = false,
        }
    }
    let good = cookies.into_iter().filter(|(_, has_home, is_good)| *has_home && *is_good);
    good.map(|(parts, ..)| format!("Set-Cookie: {}\r\n", parts.join("; "))).collect()
}

/// As much of JSON as the answers need. What is left to read.
struct Json<'a>(&'a str);

impl Json<'_> {
    /// A value with nothing behind it.
    fn only<T>(mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        read(&mut self).filter(|_| self.0.trim().is_empty())
    }

    fn skip(&mut self, sign: char) -> Option<()> {
        self.0 = self.0.trim_start().strip_prefix(sign)?;
        Some(())
    }

    fn text(&mut self) -> Option<String> {
        self.skip('"')?;
        // `\u` counts in units of UTF-16.
        let mut units = Vec::new();
        let mut letters = self.0.char_indices();
        while let Some((at, letter)) = letters.next() {
            let letter = match letter {
                '"' => {
                    self.0 = &self.0[at + 1..];
                    return Some(String::from_utf16_lossy(&units));
                }
                '\\' => match letters.next()?.1 {
                    'u' => {
                        units.push(u16::from_str_radix(self.0.get(at + 2..at + 6)?, 16).ok()?);
                        letters.nth(3)?;
                        continue;
                    }
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    itself => itself,
                },
                letter => letter,
            };
            units.extend_from_slice(letter.encode_utf16(&mut [0; 2]));
        }
        None
    }

    /// An object whose values are texts.
    fn pairs(&mut self) -> Option<Vec<(String, String)>> {
        self.skip('{')?;
        let mut pairs = Vec::new();
        while self.skip('}').is_none() {
            if !pairs.is_empty() {
                self.skip(',')?;
            }
            let name = self.text()?;
            self.skip(':')?;
            pairs.push((name, self.text()?));
        }
        Some(pairs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Scratch, example};
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};

    fn find(page: &str) -> Result<Found, String> {
        let address = format!("https://page.example/{page}");
        resolve(&example("yt_dlp"), &address, &AtomicBool::new(false))
    }

    #[test]
    fn a_page_gives_picture_and_sound() {
        let film = Found {
            title: "夏「祭り」 😀 \"quoted\" \\ back\nsecond line".into(),
            seconds: Some(83.5),
            address: "https://media.example/picture?a=1&b=2".into(),
            sound: Some("https://media.example/sound".into()),
            headers:
                "User-Agent: Mozilla/5.0 (X; \"Y\")\r\nAccept: */*\r\nReferer: https://page.example/\r\n\
                      Set-Cookie: domand_bid=0a1b; Domain=.media.example; Path=/; Secure\r\n\
                      Set-Cookie: other=\"x y\"; Domain=.media.example; Path=/\r\n"
                    .into(),
        };
        assert_eq!(find("film").as_ref(), Ok(&film));
        assert_eq!(find("list").as_ref(), Ok(&film), "the first of several");
        let single = Found {
            title: "Single".into(),
            seconds: None,
            address: "https://media.example/live.m3u8".into(),
            sound: None,
            headers: String::new(),
        };
        assert_eq!(find("single"), Ok(single));
    }

    #[test]
    fn a_page_cannot_name_files_or_add_headers() {
        let found = find("nasty").unwrap();
        let headers = "Good: 1\r\nSet-Cookie: kept=1; Domain=.media.example; Path=/films\r\n";
        assert_eq!((found.sound, found.headers.as_str()), (None, headers));
    }

    #[test]
    fn a_cookie_goes_nowhere_when_it_does_not_say_where_it_belongs() {
        for (told, lines) in [
            ("a=1; Domain=.a.example", &["Set-Cookie: a=1; Domain=.a.example\r\n"][..]),
            ("a=1", &[]),
            ("a=1; Path=/; Secure", &[]),
            ("a=1; Domain=; b=2; Domain=.", &[]),
            // What belongs to one of them says nothing about the others.
            ("a=1; b=2; Domain=b.example", &["Set-Cookie: b=2; Domain=b.example\r\n"]),
            ("a=1; 2; Domain=.a.example", &[]),
            ("a=1;2; Domain=.a.example", &[]),
            ("a=1; Domain=.a.example\r\nEvil: 1", &[]),
            ("a==; Domain=.a.example", &["Set-Cookie: a==; Domain=.a.example\r\n"]),
            ("Domain=.a.example; =1; Domain=.a.example", &[]),
            ("", &[]),
        ] {
            assert_eq!(cookie_lines(told), lines, "{told}");
        }
    }

    #[test]
    fn a_failure_says_why() {
        assert_eq!(find("gone").unwrap_err(), "[example] gone: Video unavailable");
        assert!(find("nothing").unwrap_err().contains("found nothing"));
        let told = find("fails").unwrap_err();
        assert_eq!(
            told, "[example] could not open 'https://media.example/film?...'",
            "although it had answered"
        );
        assert!(find("torn").unwrap_err().contains("found nothing"));
        let nowhere = Path::new(r"M:\nowhere\yt-dlp.exe");
        let missing = resolve(nowhere, "https://page.example/film", &AtomicBool::new(false));
        assert!(missing.unwrap_err().contains("does not start"));
    }

    #[test]
    fn a_length_that_cannot_be_is_none() {
        assert_eq!(find("endless").unwrap().seconds, None);
    }

    #[test]
    fn the_log_gets_no_secrets() {
        for (said, kept) in [
            ("nothing in it? no", "nothing in it? no"),
            ("open https://a.example/b/c", "open https://a.example/b/c"),
            (
                "\"https://me:word@a.example/b?session=1#x\" and 'http://b.example?k=2'\tagain",
                "\"https://a.example/b?...\" and 'http://b.example?...'\tagain",
            ),
            ("https://a.example/b@c", "https://a.example/b@c"),
        ] {
            assert_eq!(without_secrets(said), kept);
        }
    }

    /// The program would search for words, or take an option.
    #[test]
    fn only_web_pages_are_asked_about() {
        for address in ["ytsearch:cats", "--exec calc", "file:///C:/a.mkv", "rtmp://a.example/b", "", "a.mkv"]
        {
            let refused = resolve(&example("yt_dlp"), address, &AtomicBool::new(false)).unwrap_err();
            assert!(refused.contains("not a web page"), "{address}: {refused}");
        }
    }

    #[test]
    fn stopping_ends_it_at_once_with_everything_it_has_started() {
        let (folder, stop) = (Scratch::new("hangs"), AtomicBool::new(false));
        let page = format!("https://page.example/hangs?{}", folder.path().display());
        std::thread::scope(|scope| {
            let resolved = scope.spawn(|| resolve(&example("yt_dlp"), &page, &stop));
            let begun = Instant::now();
            while folder.names().len() < 2 && begun.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(5));
            }
            let running: Vec<OwnedHandle> = folder
                .names()
                .iter()
                .map(|name| name.strip_suffix(".pid").unwrap().parse().unwrap())
                .map(|id| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, id) }.unwrap())
                .map(|process| unsafe { OwnedHandle::from_raw_handle(process.0) })
                .collect();
            assert_eq!(running.len(), 2);
            let asked = Instant::now();
            stop.store(true, Ordering::Relaxed);
            assert_eq!(resolved.join().unwrap(), Err("stopped".into()));
            assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
            for process in &running {
                let ended = unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), 1000) };
                assert_eq!(ended, WAIT_OBJECT_0);
            }
        });
    }

    #[test]
    fn a_program_that_never_ends_is_ended() {
        let folder = Scratch::new("long");
        let page = format!("https://page.example/hangs-too?{}", folder.path().display());
        let short = Duration::from_millis(300);
        let answer = ask(&example("yt_dlp"), &["--", &page], &AtomicBool::new(false), short);
        assert!(answer.is_err_and(|e| e.contains("did not answer")));
        // This one does not stop talking, and nobody listens for that long.
        assert!(find("floods").is_err());
    }

    #[test]
    fn addresses_of_films_need_no_help() {
        for address in [
            "https://example.com/a/b.MP4?token=x.html#t",
            "http://example.com/live/index.m3u8",
            "https://example.com/夏.flac",
            "rtmp://example.com/live",
            "rtsp://192.168.0.2/1",
            "mms://example.com/x",
        ] {
            assert!(is_media(address), "{address}");
        }
        for address in [
            "https://www.youtube.com/watch?v=a.mp4",
            "https://example.ts",
            "https://example.com/",
            "https://example.com/a.mp4/about",
            "https://example.com/page.html",
            "M:\\a.mp4",
            "a.mp4",
        ] {
            assert!(!is_media(address), "{address}");
        }
    }

    #[test]
    fn the_helper_beside_the_player_comes_first() {
        let (own, path) = (Scratch::new("own"), Scratch::new("path"));
        let folders =
            || [Path::new("."), Path::new(""), own.path(), path.path()].map(PathBuf::from).into_iter();
        assert_eq!(helper_in(folders()), None);
        let second = path.file("yt-dlp.exe", "");
        assert_eq!(helper_in(folders()), Some(second));
        let first = own.file("yt-dlp.exe", "");
        assert_eq!(helper_in(folders()), Some(first.clone()));
        assert_eq!(helper(own.path()), Some(first));
    }

    /// The real program with a film from a file, so without the network.
    #[test]
    #[ignore = "needs yt-dlp in PATH"]
    fn the_real_program_understands_the_questions() {
        let helper = helper(Path::new("")).expect("yt-dlp in PATH");
        let folder = Scratch::new("real");
        let format = |id: &str, more: &str| {
            format!(
                r#"{{"format_id": "{id}", "url": "https://media.example/{id}", "ext": "mp4", "protocol": "https",
                    "http_headers": {{"Referer": "https://page.example/"}}, {more}}}"#
            )
        };
        let picture = |id, height, range| {
            let more = r#""vcodec": "vp9", "acodec": "none", "fps": 60"#;
            format(id, &format!(r#"{more}, "width": 9000, "height": {height}, "dynamic_range": "{range}""#))
        };
        let formats = [
            format("small", r#""vcodec": "avc1", "acodec": "mp4a", "width": 640, "height": 360"#),
            picture("sdr", 2160, "SDR"),
            picture("hdr", 2160, "HDR10"),
            picture("huge", 4320, "SDR"),
            format("sound", r#""vcodec": "none", "acodec": "opus", "abr": 130"#),
        ];
        let film = format!(
            r#"{{"id": "a", "title": "夏\n1", "duration": 83, "extractor": "test", "extractor_key": "Test", "formats": [{}]}}"#,
            formats.join(", ")
        );
        let file = folder.file("film.json", film);
        let about = ["--load-info-json", file.to_str().unwrap()];
        let answer = ask(&helper, &about, &AtomicBool::new(false), LONGEST_WAIT).unwrap();
        let found = read(&answer.output).unwrap_or_else(|| panic!("{}", answer.complaint()));
        assert_eq!((found.title.as_str(), found.seconds), ("夏\n1", Some(83.0)));
        assert_eq!(found.address, "https://media.example/sdr");
        assert_eq!(found.sound.as_deref(), Some("https://media.example/sound"));
        assert!(found.headers.contains("Referer: https://page.example/\r\n"), "{}", found.headers);
    }
}
