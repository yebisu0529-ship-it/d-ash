// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The program of the KOMA video player: window, input, overlay, sound output, subtitles, and settings. What a viewer reads
//! as its name stands in [`koma_kit::NAME`].

#![windows_subsystem = "windows"]

mod app;
mod capture;
mod cli;
mod contact;
mod core;
mod dialog;
mod disk;
mod draw;
mod elsewhere;
mod export;
mod folder;
mod hidden;
mod lengths;
mod log;
mod overlay;
mod parts;
mod place;
mod png;
mod popup;
mod program;
mod rehearse;
mod saver;
mod settings;
mod settings_window;
mod shot;
mod sound;
mod subtitles;
mod time;
mod ui;
mod window;
mod workers;

use cli::Call;
use std::process::ExitCode;
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

fn main() -> ExitCode {
    let words: Vec<String> =
        std::env::args_os().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
    let folder = std::env::current_dir().unwrap_or_default();
    let result = match cli::parse(&words, &folder) {
        Ok(Call::Player(orders)) => {
            // The log makes the folder, so this comes before it.
            let inherited = if orders.script.is_none() { program::take_over() } else { Ok(false) };
            match (&orders.script, &orders.settings) {
                (None, _) => log::start(program::memory().join(program::log_name())),
                (Some(_), Some(scratch)) => log::start(scratch.with_file_name(program::log_name())),
                (Some(_), None) => {}
            }
            match inherited {
                Ok(false) => {}
                Ok(true) => log::info("settings and list of the first version were taken over"),
                Err(e) => log::error(&format!("nothing of the first version could be taken over: {e}")),
            }
            if orders.script.is_some() {
                show_output();
            }
            program::keep_gpu_code();
            app::run(orders, &words)
        }
        Ok(Call::Shots(shots)) => {
            show_output();
            shot::run(&shots).map_err(|e| e.to_string())
        }
        Ok(Call::Actions) => {
            show_output();
            print!("{}", ui::actions::as_text());
            Ok(())
        }
        Ok(Call::Help) => {
            show_output();
            println!("{}", cli::help());
            Ok(())
        }
        Err(problem) => {
            show_output();
            eprintln!("{problem}\n\n{}", cli::help());
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::error(&e);
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// A program with a window has no console of its own, but can write to the one it was started from.
fn show_output() {
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}
