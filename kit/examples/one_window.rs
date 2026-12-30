// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the player does with its arguments, without a window: the first program listens, the others hand over what they
//! were started with. The tests of `src/single.rs` start many of these at once.
//!
//! `one_window <name> <folder> <how many> <argument>`. The one that listens waits until it knows that many arguments,
//! and writes them into `<folder>\heard-<process>.txt`. One that nobody listens to writes `alone-<process>.txt`.
//! `how many` 0 listens until it is ended, and says so in `listening.txt`.

use koma_kit::single::{listen, tell};
use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [name, folder, count, own @ ..] = &arguments[..] else { panic!("too few arguments") };
    let folder = Path::new(folder);
    let count: usize = count.parse().unwrap();
    let write = |what: &str, lines: &[String]| {
        std::fs::write(folder.join(format!("{what}-{}.txt", std::process::id())), lines.join("\n")).unwrap();
    };

    let (heard, news) = channel();
    let again = heard.clone();
    let mut listener = listen(name, move |more| heard.send(more).unwrap()).unwrap();
    if listener.is_none() {
        if tell(name, own) {
            return;
        }
        listener = listen(name, move |more| again.send(more).unwrap()).unwrap();
    }
    if listener.is_none() {
        return write("alone", own);
    }
    if count == 0 {
        std::fs::write(folder.join("listening.txt"), "").unwrap();
    }
    let mut known = own.to_vec();
    while count == 0 || known.len() < count {
        match news.recv_timeout(Duration::from_secs(30)) {
            Ok(more) => known.extend(more),
            Err(_) => break,
        }
    }
    // Something that is heard twice comes right after the first time.
    while let Ok(more) = news.recv_timeout(Duration::from_millis(500)) {
        known.extend(more);
    }
    write("heard", &known);
}
