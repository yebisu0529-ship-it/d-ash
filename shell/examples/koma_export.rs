// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! A stand-in for `koma_export.exe` that follows `docs/CONTRACT.md`, section 3, but only copies the names of its
//! arguments into the new file. The tests of `src/export.rs` run it, and beside `koma.exe` it makes the whole
//! interface work without a graphics card.
//!
//! The name of the film says what happens: `fails` ends in an error, `dies` crashes in the middle, `nameless` cannot give
//! the finished file its name, `taken` sees somebody else write a file with that name meanwhile, `hangs` hears nothing,
//! `slow` takes twenty seconds instead of a quarter of one.

use std::io::{BufRead, Write};
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static STOPPED: AtomicBool = AtomicBool::new(false);

/// Nobody may be listening any more, and that does not matter.
fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn check(name: &str, value: &str) -> Result<(), String> {
    let number = value.parse::<i64>().ok();
    let good = match name {
        "--size" => matches!(number, Some(0 | 1440 | 2160)),
        "--rate" => matches!(number, Some(0 | 60 | 120)),
        "--smooth" => matches!(number, Some(1..=3)),
        "--upscale" => matches!(number, Some(0..=3)),
        "--neural" => matches!(number, Some(0..=1000)),
        "--codec" => ["h264", "hevc", "av1"].contains(&value),
        "--hurry" => matches!(number, Some(0 | 1)),
        "--sound" => number.is_some_and(|track| track >= -1),
        "--replaces" => value.parse::<u64>().is_ok(),
        "--runtime" | "--sound-file" => !value.is_empty(),
        _ => return Err(format!("unknown option {name}")),
    };
    if good { Ok(()) } else { Err(format!("{name} cannot be {value}")) }
}

fn written_at(file: &str) -> Option<u64> {
    std::fs::metadata(file).ok().map(|about| about.last_write_time())
}

fn work() -> Result<ExitCode, String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [film, target, options @ ..] = &arguments[..] else {
        return Err("a film and a new file are needed".into());
    };
    let (options, rest) = options.as_chunks::<2>();
    if let [name] = rest {
        return Err(format!("{name} needs a value"));
    }
    for [name, value] in options {
        check(name, value)?;
    }
    if !PathBuf::from(film).is_file() {
        return Err("open: No such file or directory".into());
    }
    let mood = |word: &str| film.contains(word);
    let replaces =
        options.iter().find(|[name, _]| name == "--replaces").and_then(|[_, time]| time.parse().ok());
    let replaces: u64 = replaces.or(written_at(target)).unwrap_or(0);

    let names = (0..).map(|n| if n == 0 { format!("{target}.part") } else { format!("{target}.{n}.part") });
    let mut made = names.map(|name| (std::fs::File::create_new(&name), name));
    let (mut out, part) = loop {
        match made.next().expect("names never end") {
            (Ok(out), name) => break (out, name),
            (Err(e), _) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            (Err(e), _) => return Err(format!("write: {e}")),
        }
    };
    say(&format!("part {part}"));
    say(&format!("note this is the stand-in at work with {}", arguments.join(", ")));
    let steps = 50;
    let pause = Duration::from_millis(if mood("slow") || mood("hangs") { 400 } else { 5 });
    for step in 0..steps {
        if STOPPED.load(Ordering::Relaxed) && !mood("hangs") {
            drop(out);
            let _ = std::fs::remove_file(&part);
            return Ok(ExitCode::from(2));
        }
        if step == steps / 2 && mood("dies") {
            // Like an access violation, but without a crash report.
            std::process::exit(0xC000_0005_u32 as i32);
        }
        if step == steps / 2 && mood("fails") {
            drop(out);
            let _ = std::fs::remove_file(&part);
            return Err("encoder: No space left on device".into());
        }
        let left = if step == 0 { -1 } else { ((steps - step) * pause.as_millis() as i32 + 999) / 1000 };
        say(&format!("progress {} 240.0 {left}", step * 1000 / steps));
        std::thread::sleep(pause);
    }
    say("progress 999 0 -1");
    out.write_all(arguments.join("\n").as_bytes()).map_err(|e| format!("write: {e}"))?;
    drop(out);
    if mood("nameless") {
        return Err(format!("the finished file could not get its name (32) and is now called {part}"));
    }
    if mood("taken") {
        std::fs::write(target, "of somebody else").map_err(|e| format!("write: {e}"))?;
    }
    let names = (2..).map(|n| target.replace(".mp4", &format!(" ({n}).mp4")));
    let is_free =
        |name: &String| written_at(name).is_none_or(|time| *name == *target && time == replaces && time != 0);
    let name = std::iter::once(target.clone()).chain(names).find(is_free).expect("names never end");
    std::fs::rename(&part, &name).map_err(|e| format!("the finished file could not get its name ({e})"))?;
    if name != *target {
        say(&format!("named {name}"));
        say(&format!("note its name was taken, so it is {name} and not {target}"));
    }
    say(&format!("done {}", std::fs::metadata(&name).map_or(0, |data| data.len())));
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    std::thread::spawn(|| {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line.trim() == "stop" {
                STOPPED.store(true, Ordering::Relaxed);
            }
        }
    });
    work().unwrap_or_else(|reason| {
        say(&format!("failed {reason}"));
        ExitCode::FAILURE
    })
}
