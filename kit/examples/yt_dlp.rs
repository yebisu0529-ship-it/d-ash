// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! A stand-in for `yt-dlp.exe` that never uses the network. It takes the options that the kit gives and answers its
//! questions as the real program does. The tests of `src/web_video.rs` run it.
//!
//! The address says what happens: `film` has picture and sound on their own, `single` has both in one and is live,
//! `list` has two films, `nasty` tries to do harm, `endless` has a length that no number holds, the address of `torn` is
//! damaged, `gone` is an error, `fails` is one after everything was said, `nothing` says nothing at all, `floods` never stops
//! talking, `hangs?<folder>` starts a second program that hangs as well and writes the numbers of both into that folder.

use std::process::{Command, ExitCode};
use std::time::Duration;

const FILM: &[(&str, &str)] = &[
    ("title", r#""\u590f\u300c\u796d\u308a\u300d \ud83d\ude00 \"quoted\" \\ back\nsecond line""#),
    ("duration", "83.5"),
    ("requested_formats.0.url", r#""https://media.example/picture?a=1&b=2""#),
    ("requested_formats.1.url", r#""https://media.example/sound""#),
    (
        "requested_formats.0.http_headers",
        r#"{"User-Agent": "Mozilla/5.0 (X; \"Y\")", "Accept": "*/*", "Referer": "https://page.example/"}"#,
    ),
    (
        "requested_formats.0.cookies",
        r#""domand_bid=0a1b; Domain=.media.example; Path=/; Secure; Expires=1798700000; other=\"x y\"; Domain=.media.example; Path=/""#,
    ),
];
const SINGLE: &[(&str, &str)] =
    &[("title", r#""Single""#), ("url", r#""https://media.example/live.m3u8""#), ("http_headers", "{}")];
const SECOND: &[(&str, &str)] = &[("title", r#""Second""#), ("url", r#""https://media.example/second""#)];
const NASTY: &[(&str, &str)] = &[
    ("title", r#""Nasty""#),
    ("url", r#""https://media.example/film""#),
    ("requested_formats.1.url", r#""file://///evil.example/share/a.mkv""#),
    (
        "http_headers",
        r#"{"Good": "1", "Bad": "1\r\nEvil: 2", "Worse\r\n": "3", "": "4", "cookie": "a=1", "Authorization": "x", "SET-COOKIE": "b=1"}"#,
    ),
    (
        "cookies",
        r#""homeless=1; Path=/; line=\r\n; Domain=.media.example; Path=/; kept=1; Domain=.media.example; Path=/films; Version=1""#,
    ),
];

const ENDLESS: &[(&str, &str)] = &[("url", r#""https://media.example/film""#), ("duration", "1e400")];
const TORN: &[(&str, &str)] = &[("url", r#""https://media.example/film" and more"#)];

/// `word %(first.choice,second)j`
fn answer(question: &str, film: &[(&str, &str)], missing: &str) {
    let (word, fields) = question.split_once(" %(").expect("a question");
    let fields = fields.strip_suffix(")j").expect("an answer as JSON");
    let known = fields.split(',').find_map(|field| film.iter().find(|(name, _)| *name == field));
    println!("{word} {}", known.map_or(missing, |(_, value)| value));
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let (mut questions, mut missing, mut only_first, mut address) = (Vec::new(), "NA".into(), false, None);
    while let Some(option) = arguments.next() {
        let mut value = || arguments.next().expect("a value");
        match option.as_str() {
            "--ignore-config" | "--no-playlist" | "--no-warnings" | "--no-progress" => {}
            "--socket-timeout" | "--format" | "--format-sort" => drop(value()),
            "--playlist-items" => only_first = value() == "1",
            "--output-na-placeholder" => missing = value(),
            "--print" => questions.push(value()),
            "--" => address = arguments.next(),
            other => {
                eprintln!("Usage: yt-dlp [OPTIONS] URL [URL...]\n\nyt-dlp: error: no such option: {other}");
                return ExitCode::from(2);
            }
        }
    }
    let address = address.expect("an address");
    let page = address.strip_prefix("https://page.example/").expect("a page");
    let films: &[_] = match page {
        "film" => &[FILM],
        "single" => &[SINGLE],
        "list" if only_first => &[FILM],
        "list" => &[FILM, SECOND],
        "nasty" => &[NASTY],
        "endless" => &[ENDLESS],
        "torn" => &[TORN],
        "fails" => &[FILM],
        "gone" => {
            eprintln!("WARNING: something else\nERROR: [example] gone: Video unavailable\n");
            return ExitCode::FAILURE;
        }
        "floods" => loop {
            println!("{}", "word ".repeat(1000));
        },
        _ if page.starts_with("hangs") => {
            // The real program is started by a small one that only waits for it.
            let (_, folder) = page.split_once('?').expect("a folder");
            std::fs::write(format!("{folder}/{}.pid", std::process::id()), "").unwrap();
            if page.starts_with("hangs?") {
                let page = address.replace("hangs?", "hangs-too?");
                let _ = Command::new(std::env::current_exe().unwrap()).args(["--", &page]).status();
            }
            std::thread::sleep(Duration::from_secs(60));
            &[]
        }
        _ => &[],
    };
    for film in films {
        questions.iter().for_each(|question| answer(question, film, &missing));
    }
    if page == "fails" {
        eprintln!("ERROR: [example] could not open 'https://media.example/film?session=1'");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
