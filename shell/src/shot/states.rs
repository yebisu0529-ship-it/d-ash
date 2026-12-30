// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! How to get to every state that has a picture.

use super::Setup;
use crate::core::{Core, Lack, TrackKind};
use crate::draw::text::Type;
use crate::place::Place;
use crate::settings::Favorite;
use crate::time::SECOND;
use crate::ui::actions::{Command, PowerAction};
use crate::ui::choices::{Device, Setting};
use crate::ui::events::{Abilities, Facts, Given, PartsEvent, Recent};
use crate::ui::export::ExportEvent;
use crate::ui::rehearsal::Rehearsal;
use crate::ui::view::PREVIEW_WIDTH;
use crate::ui::{Effect, Event, playlist, words};
use std::path::Path;
use std::sync::Arc;

/// Whether a picture lies behind the interface.
#[derive(Clone, Copy, PartialEq)]
pub enum Behind {
    Film,
    Black,
}
use Behind::{Black, Film};

/// Name, what lies behind it, and how to get there.
pub const SHOTS: [(&str, Behind, Setup); 38] = [
    ("empty", Black, empty),
    ("bar", Film, bar),
    ("hover", Film, hover),
    ("compare", Film, compare),
    ("stats", Film, stats),
    ("subtitle", Film, subtitle),
    ("error", Black, error),
    ("no-card", Black, no_card),
    ("old-driver", Black, old_driver),
    ("old-card", Black, old_card),
    ("old-cpu", Black, old_cpu),
    ("parts", Black, parts),
    ("parts-film", Film, parts_over_a_film),
    ("parts-loading", Film, parts_loading),
    ("parts-line", Film, parts_line),
    ("parts-failed", Black, parts_failed),
    ("parts-and-runtime", Black, parts_and_runtime),
    ("parts-runtime", Film, parts_runtime),
    ("toast", Film, toast),
    ("switches", Film, switches),
    ("export", Film, export),
    ("export-other-sound", Film, export_other_sound),
    ("exporting", Film, exporting),
    ("exporting-sheet", Film, exporting_sheet),
    ("exported", Film, exported),
    ("marks", Film, marks),
    ("go-to", Film, go_to),
    ("list", Film, list),
    ("list-drag", Film, list_drag),
    ("list-empty", Black, list_empty),
    ("list-elsewhere", Black, list_elsewhere),
    ("info", Film, info),
    ("colors", Film, colors),
    ("recycle", Film, recycle),
    ("countdown", Film, countdown),
    ("song", Black, song),
    ("album", Film, album),
    ("waiting", Black, waiting),
];

/// Open the demo video and let it play until its stages are ready.
fn play(rehearsal: &mut Rehearsal) {
    rehearsal.open("C:/動画/夏の終わり 第3話.mkv");
    rehearsal.send(Event::HasNeighbours(true, true));
    rehearsal.wait(2500);
    rehearsal.command(Command::Jump(Setting::JumpLarge, 1));
    rehearsal.command(Command::Jump(Setting::Jump, 1));
    rehearsal.wait(2000);
}

/// Move the pointer over the picture, away from everything that reacts.
fn show_bar(rehearsal: &mut Rehearsal) {
    let size = rehearsal.ui.size();
    rehearsal.move_to(size.w * 0.3, size.h * 0.4);
}

fn empty(rehearsal: &mut Rehearsal, text: &Type) {
    let files = [
        ("夏の終わり 第3話.mkv", 723),
        ("京都 夜の散歩 4K.mp4", 0),
        ("Night Drive - Official Music Video (2160p).webm", 41),
        ("打ち合わせの録画 2026-12-18.mp4", 3845),
        ("試し撮り_0042.mov", 0),
    ];
    let recent = |(name, seconds): (&str, i64)| {
        Recent::new(Place::File(name.into()), name.into(), seconds * SECOND, text)
    };
    let place = Place::File("C:/動画/京都 夜の散歩 4K.mp4".into());
    let favorite = Favorite { place, position_ns: 723 * SECOND, sound: None, subtitles: None };
    let favorites = vec![(files[1].0.to_string(), favorite)];
    rehearsal.send(Event::Memories { recents: files.map(recent).to_vec(), favorites, computers: Vec::new() });
    rehearsal.send(Event::LastList(12));
}

fn bar(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    show_bar(rehearsal);
}

fn hover(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    show_bar(rehearsal);
    let at = rehearsal.ui.seek_bar_at(0.62);
    let effects = rehearsal.move_to(at.x, at.y);
    let width = (PREVIEW_WIDTH * rehearsal.ui.scale()) as u32;
    for effect in effects {
        if let Effect::Preview(at_ns) = effect {
            let picture =
                Arc::new(rehearsal.core.thumbnail(at_ns, width).expect("the demo core has pictures"));
            rehearsal.send(Event::Preview { at_ns, picture });
        }
    }
}

fn compare(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    rehearsal.command(Command::ToggleSplit);
    rehearsal.wait(1500);
    show_bar(rehearsal);
}

fn stats(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    rehearsal.command(Command::Set(Setting::Neural, 2));
    rehearsal.command(Command::ToggleStats);
    rehearsal.wait(11_000);
}

fn no_card(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.send(Event::Lacks(Lack::Card));
}

fn old_driver(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.send(Event::Lacks(Lack::NewDriver));
}

fn old_card(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.send(Event::Lacks(Lack::NewCard));
}

fn old_cpu(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.send(Event::Lacks(Lack::Processor));
}

const PARTS: u64 = 622_000_000;

fn parts(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.send(Event::Parts(PartsEvent::Found { missing: PARTS, removable: true, runtime: true }));
    rehearsal.wait(100);
}

fn parts_over_a_film(rehearsal: &mut Rehearsal, text: &Type) {
    play(rehearsal);
    parts(rehearsal, text);
    rehearsal.command(Command::ToggleParts);
    show_bar(rehearsal);
}

fn parts_loading(rehearsal: &mut Rehearsal, text: &Type) {
    parts_over_a_film(rehearsal, text);
    rehearsal.send(Event::Parts(PartsEvent::Progress { done: PARTS / 2, of: PARTS }));
}

/// The same while the sheet is closed, beside an export.
fn parts_line(rehearsal: &mut Rehearsal, text: &Type) {
    exporting(rehearsal, text);
    rehearsal.send(Event::Parts(PartsEvent::Progress { done: PARTS / 2, of: PARTS }));
}

/// A fresh Windows: with NVIDIA's libraries Microsoft's runtime is needed.
fn parts_and_runtime(rehearsal: &mut Rehearsal, _text: &Type) {
    let found = PartsEvent::Found { missing: PARTS, removable: true, runtime: false };
    rehearsal.send(Event::Parts(found));
}

fn parts_runtime(rehearsal: &mut Rehearsal, text: &Type) {
    parts_over_a_film(rehearsal, text);
    rehearsal.send(Event::Parts(PartsEvent::Arrived { runtime: false }));
}

fn parts_failed(rehearsal: &mut Rehearsal, text: &Type) {
    parts(rehearsal, text);
    let why = Some(words::parts_failure("the way to pypi.nvidia.com fails"));
    rehearsal.send(Event::Parts(PartsEvent::Ended { why, missing: PARTS / 2 }));
}

/// Forty seconds into the film somebody speaks.
fn subtitle(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    rehearsal.command(Command::SubtitleLine(1));
    rehearsal.wait(2000);
    show_bar(rehearsal);
}

fn error(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.open("broken.mkv");
    rehearsal.wait(2500);
    let message = rehearsal.core.snapshot().error;
    let film = Place::File("C:/動画/夏の終わり 第3話.mkv".into());
    let (text, detail) = words::open_failure(&film, true, false, &message);
    rehearsal.send(Event::Problem(text, detail));
}

fn toast(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    rehearsal.command(Command::Next(Setting::Smooth));
}

/// Every look a switch can have: lowered under load, unavailable, loading, and off. Paused and muted.
fn switches(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.core.set_overloaded(true);
    rehearsal.core.set_without_upscaling();
    play(rehearsal);
    rehearsal.command(Command::TogglePlay);
    rehearsal.command(Command::ToggleMute);
    rehearsal.command(Command::Set(Setting::Neural, 1));
    rehearsal.wait(1500);
}

/// The sheet with the pointer on one of its words, and a subtitle that has made room.
fn export(rehearsal: &mut Rehearsal, text: &Type) {
    subtitle(rehearsal, text);
    rehearsal.command(Command::ToggleExport);
    let word = rehearsal.ui.word_on_sheet(2, 3);
    rehearsal.move_to(word.x, word.y);
}

/// With an added sound from who knows where.
fn export_other_sound(rehearsal: &mut Rehearsal, text: &Type) {
    export(rehearsal, text);
    let dub = rehearsal.core.add_tracks(TrackKind::Audio, Path::new("C:/吹き替え.mka")).unwrap_or_default();
    rehearsal.send(Event::Facts(Box::new(Facts::of(&*rehearsal.core))));
    rehearsal.command(Command::PlaySoundTrack(dub));
}

fn exporting(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    show_bar(rehearsal);
    rehearsal.send(Event::Export(ExportEvent::Started));
    rehearsal.send(Event::Export(ExportEvent::Progress { permille: 423, seconds_left: Some(80) }));
}

fn exporting_sheet(rehearsal: &mut Rehearsal, text: &Type) {
    exporting(rehearsal, text);
    rehearsal.command(Command::ToggleExport);
}

fn exported(rehearsal: &mut Rehearsal, text: &Type) {
    exporting(rehearsal, text);
    rehearsal.send(Event::PointerLeft);
    rehearsal
        .send(Event::Export(ExportEvent::Done { name: "夏の終わり 第3話 1440p 60fps.mp4".into() }));
}

/// A repeated part from before the present place to behind it, across the beginning of a chapter.
fn marks(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    rehearsal.command(Command::Chapter(2));
    rehearsal.command(Command::Jump(Setting::JumpLarge, 1));
    rehearsal.command(Command::MarkB);
    rehearsal.command(Command::Chapter(1));
    rehearsal.command(Command::MarkA);
    rehearsal.command(Command::Jump(Setting::JumpLarge, 1));
    show_bar(rehearsal);
}

fn go_to(rehearsal: &mut Rehearsal, text: &Type) {
    subtitle(rehearsal, text);
    rehearsal.command(Command::GoTo);
    "1:30.5".chars().for_each(|c| drop(rehearsal.send(Event::Typed(c))));
}

fn fill_list(rehearsal: &mut Rehearsal) {
    let mut names: Vec<String> = (1..=12).map(|n| format!("C:/動画/夏の終わり 第{n}話.mkv")).collect();
    names.push("C:/動画/Night Drive - Official Music Video (2160p) [remastered].webm".into());
    names.push("https://example.org/live/harbour.m3u8".into());
    rehearsal.give(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let lengths = names
        .iter()
        .take(13)
        .enumerate()
        .map(|(index, name)| (Place::File(name.into()), (1290 + index as i64 * 7) * SECOND));
    rehearsal.send(Event::Lengths(lengths.collect()));
    rehearsal.ui.lose_film(5);
    rehearsal.wait(2500);
    rehearsal.command(Command::NeighbourFilm(1));
    rehearsal.command(Command::NeighbourFilm(1));
    rehearsal.wait(3000);
    rehearsal.command(Command::TogglePlaylist);
}

/// The list with some rows chosen, over a film with a subtitle.
fn list(rehearsal: &mut Rehearsal, _text: &Type) {
    fill_list(rehearsal);
    rehearsal.command(Command::SubtitleLine(1));
    rehearsal.wait(1500);
    let row = rehearsal.ui.row_of_list(6);
    rehearsal.move_to(row.x, row.y);
    rehearsal.press(row.x, row.y);
    rehearsal.release(row.x, row.y);
}

fn list_drag(rehearsal: &mut Rehearsal, text: &Type) {
    list(rehearsal, text);
    rehearsal.wait(1000);
    let (from, to) = (rehearsal.ui.row_of_list(6), rehearsal.ui.row_of_list(1));
    rehearsal.press(from.x, from.y);
    rehearsal.move_to(to.x, to.y - 12.0);
}

/// A playlist file that names films on another computer has just been opened.
fn list_elsewhere(rehearsal: &mut Rehearsal, _text: &Type) {
    let film = |number: u32| {
        let place = format!(r"\\media.example.com\d\夏の終わり 第{number}話.mkv");
        playlist::Film { unvisited: true, ..playlist::Film::new(Place::File(place.into())) }
    };
    let films = (1..=12).map(film).collect();
    rehearsal.send(Event::Given(Box::new(Given { films, ..Given::default() })));
}

fn list_empty(rehearsal: &mut Rehearsal, text: &Type) {
    empty(rehearsal, text);
    rehearsal.command(Command::TogglePlaylist);
}

fn info(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    rehearsal.command(Command::ToggleInfo);
}

fn colors(rehearsal: &mut Rehearsal, text: &Type) {
    subtitle(rehearsal, text);
    rehearsal.command(Command::ToggleColors);
    for (row, share) in [(0, 0.58), (2, 0.7), (3, 0.44)] {
        let at = rehearsal.ui.color_at(row, share);
        rehearsal.press(at.x, at.y);
        rehearsal.release(at.x, at.y);
    }
}

fn recycle(rehearsal: &mut Rehearsal, _text: &Type) {
    play(rehearsal);
    rehearsal.command(Command::Recycle);
}

fn countdown(rehearsal: &mut Rehearsal, _text: &Type) {
    use crate::ui::actions::PowerAction;
    play(rehearsal);
    rehearsal.command(Command::AtTheEnd(Some(PowerAction::ShutDown)));
    rehearsal.command(Command::SeekNearEnd);
    rehearsal.wait(8000);
}

fn song(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.open("C:/音楽/02 song.flac");
    rehearsal.send(Event::HasNeighbours(true, true));
    rehearsal.wait(2500);
    show_bar(rehearsal);
}

fn album(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.open("C:/音楽/02 album.flac");
    rehearsal.wait(2500);
    show_bar(rehearsal);
}

fn waiting(rehearsal: &mut Rehearsal, _text: &Type) {
    rehearsal.open("https://example.org/slow.mp4");
    rehearsal.wait(3000);
}

/// What a longer session with this PC has brought: sound devices, films, and favourites.
pub fn at_home(rehearsal: &mut Rehearsal, text: &Type) {
    empty(rehearsal, text);
    let device = |name: &str| Device { id: name.into(), name: name.into() };
    rehearsal.send(Event::Devices(vec![device("スピーカー (USB DAC)"), device("モニター (HDMI)")]));
    use PowerAction::{Lock, MonitorOff, ShutDown, SignOut, Sleep};
    let power = vec![Sleep, ShutDown, SignOut, Lock, MonitorOff];
    rehearsal.send(Event::Abilities(Abilities {
        power,
        web_helper: true,
        registered: false,
        licenses: true,
    }));
}

pub fn film_at_home(rehearsal: &mut Rehearsal, text: &Type) {
    at_home(rehearsal, text);
    play(rehearsal);
}
