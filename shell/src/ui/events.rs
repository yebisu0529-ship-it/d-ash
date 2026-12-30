// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the interface hears, and what it asks the program around it to do.

use super::actions::{Command, PowerAction, WindowSize};
use super::choices::{Device, Setting};
pub use super::ending::Ending;
use super::export::ExportEvent;
use super::keys::{Chord, Modifiers};
use super::menu::Menu;
use super::pages::PagesEvent;
pub use super::parts::PartsEvent;
use super::playlist::Film;
pub use super::refusals::Refusal;
use super::scene::{Measure, Point, Size, Span};
use super::tracks::{Kept, SubtitleFile};
use super::{layout, words};
use crate::core::{Chapter, Colors, Core, Detail, Lack, Opt, Picture, Snapshot, Track, TrackKind, View};
use crate::export::Recipe;
use crate::place::Place;
use crate::settings::{Favorite, FilmTaste};
use crate::subtitles::Cue;
use std::path::PathBuf;
use std::sync::Arc;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

#[derive(Debug)]
pub enum Event {
    /// Nothing happened, but time has passed.
    Tick,
    Resize {
        size: Size,
        scale: f32,
    },
    PointerMoved(Point),
    PointerLeft,
    Pressed(Point, Modifiers),
    Released(Point),
    /// The system took the mouse away in the middle of a drag.
    CaptureLost,
    RightClicked(Point),
    /// Notches, positive away from the hand.
    Wheel(f32, Modifiers),
    Key {
        chord: Chord,
        repeat: bool,
    },
    KeyUp(VIRTUAL_KEY),
    Typed(char),
    /// Something was chosen in a menu.
    Command(Command),
    /// A button that means the same everywhere: at the side of the mouse, on a headset, or a media key.
    Button(Command),
    /// Something that means nothing by itself, but says that the viewer is there.
    Touched,
    FocusLost,
    /// Something in the settings window.
    Pages(PagesEvent),

    /// The viewer has given something, and what it is will show in a moment.
    Expecting,
    Given(Box<Given>),
    /// What comes after the film that is open already, this one time.
    Ending(Ending),
    /// A film was handed to the core.
    Opening(Box<Opening>),
    /// The film is gone from the core, and what is to be remembered of it is written down.
    Closed,
    /// The same film is opened once more, because there is a sound device now.
    OpeningAgain,
    /// The film is open and this is known about it, or something about that has changed.
    Facts(Box<Facts>),
    /// Tracks of other files have joined the film, with the names of the files.
    TracksJoined {
        facts: Box<Facts>,
        from: Vec<(i32, String)>,
        by_viewer: bool,
    },
    /// Subtitles that lie beside the film.
    SubtitlesFound(Vec<SubtitleFile>),
    Cue(i32, Cue),
    Core(Box<Snapshot>),
    Ended,
    /// A film before or after the open one in its folder, or none in that direction.
    Neighbour {
        found: Option<Film>,
        forward: bool,
    },
    /// Whether the folder of the film has others before and after it.
    HasNeighbours(bool, bool),
    /// The film behind an address has a name.
    Titled {
        title: String,
        length_ns: Option<i64>,
    },
    /// Windows' own controls have moved the film.
    SeekTo(i64),
    /// A failure in one sentence, with an optional technical detail.
    Problem(String, String),
    /// Nothing can be played on this PC, because it does not have this.
    Lacks(Lack),
    /// Somebody else is asked where the film is, and that can take a while.
    Resolving(bool),
    Preview {
        at_ns: i64,
        picture: Arc<Picture>,
    },
    /// Lengths of films in the list.
    Lengths(Vec<(Place, i64)>),

    Notice(Vec<Span>),
    Export(ExportEvent),
    /// Something about NVIDIA's libraries.
    Parts(PartsEvent),
    /// The core cannot do what this setting switches on.
    Refused(Setting, Refusal),
    /// How far some other work is. It ends with a notice.
    Progress(Vec<Span>),

    /// What was open lately, and the favourites.
    Memories {
        recents: Vec<Recent>,
        /// With what the menu calls them.
        favorites: Vec<(String, Favorite)>,
        /// Other computers that the viewer has chosen before.
        computers: Vec<String>,
    },
    /// The icon of the program, for the page about it.
    Icon(Arc<Picture>),
    /// How many films the last session has left in its list.
    LastList(usize),
    /// The viewer has switched the history off in another window.
    HistoryIsOff,
    Devices(Vec<Device>),
    Fonts(Vec<String>),
    Abilities(Abilities),
}

/// What this PC can do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Abilities {
    pub power: Vec<PowerAction>,
    /// The program that finds films on pages of video sites is there.
    pub web_helper: bool,
    /// KOMA is offered for video files.
    pub registered: bool,
    /// The texts of all licences lie beside the program.
    pub licenses: bool,
}

/// What the viewer has dropped, chosen, or named in the command line, looked through.
#[derive(Debug, Default)]
pub struct Given {
    /// In the order they play.
    pub films: Vec<Film>,
    /// Subtitle files that the shell has read.
    pub subtitles: Vec<SubtitleFile>,
    /// Files whose tracks the core can add to a film.
    pub tracks: Vec<(TrackKind, PathBuf)>,
    /// There was a subtitle file in which nothing can be read.
    pub unreadable: bool,
    /// Other computers on which some of this lies, whatever it is. The viewer has chosen them with it.
    pub computers: Vec<String>,
    pub how: How,
    /// Which film plays first.
    pub first: usize,
    pub start: Start,
    /// What comes after them, this one time.
    pub ending: Option<Ending>,
    /// More of what was given a moment ago, and all of that again. When the first film plays already, it plays on.
    pub more: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    /// The films become the list, and the first one plays.
    #[default]
    Play,
    /// They join the list at a place, or at its end.
    Join(Option<usize>),
}

/// Where a film begins.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Start {
    /// Where it was left, if the viewer wants that.
    #[default]
    AsUsual,
    /// At a moment, playing or not. What is missing is as usual.
    At { position_ns: Option<i64>, paused: Option<bool> },
    /// At a moment and with the tracks of a favourite.
    Favorite { position_ns: i64, sound: Option<Kept>, subtitles: Option<Kept> },
}

#[derive(Debug)]
pub struct Opening {
    pub place: Place,
    pub name: String,
    /// What was chosen for this film before.
    pub taste: FilmTaste,
    pub paused: bool,
}

/// What the core knows about an open film.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub sound: Vec<Track>,
    pub video: Vec<Track>,
    pub subtitles: Vec<Track>,
    pub chapters: Vec<Chapter>,
    pub details: Vec<Detail>,
}

impl Facts {
    pub fn of(core: &dyn Core) -> Facts {
        Facts {
            sound: core.tracks(TrackKind::Audio),
            video: core.tracks(TrackKind::Video),
            subtitles: core.tracks(TrackKind::Subtitle),
            chapters: core.chapters(),
            details: core.details(),
        }
    }
}

/// A film that was open lately.
#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub place: Place,
    pub name: String,
    /// `12:03 から`, or empty.
    pub from: String,
    /// Width of its row in the empty window, measured by the caller.
    pub width: f32,
}

impl Recent {
    pub fn new(place: Place, name: String, position_ns: i64, measure: &dyn Measure) -> Recent {
        let from = if position_ns > 0 { words::continue_from(position_ns) } else { String::new() };
        let gap = if from.is_empty() { 0.0 } else { measure.text_width(&from, 13.0) + 32.0 };
        Recent { width: measure.text_width(&name, layout::TEXT) + gap + 1.0, place, name, from }
    }
}

/// How the sound is changed on its way to the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundShape {
    /// Percent.
    pub boost: i32,
    /// -100 left to 100 right.
    pub balance: i32,
    /// A value of the setting.
    pub channels: i32,
}

/// Something to ask the viewer in a dialog of Windows.
#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    OpenFilms,
    OpenFolder,
    AddFilms(How),
    AddFolder(How),
    OpenList,
    SaveList,
    AddSubtitles,
    AddSound,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    // The core.
    SetPaused(bool),
    Seek(i64),
    Step(i32),
    SkipKey(i32),
    SetRange(Option<i64>, Option<i64>),
    SetOption(Opt, i32),
    SetView(View),
    SetColors(Colors),
    SelectTrack(TrackKind, i32),
    AddTracks {
        files: Vec<(TrackKind, PathBuf)>,
        by_viewer: bool,
    },
    /// Fetch a small picture of the video at this time.
    Preview(i64),

    // Films.
    Open(Film, Start),
    /// Close the film. The interface knows it until [`Event::Closed`], because its place and its tracks are remembered.
    Close,
    /// Find the film so many places further in the folder of the open one.
    FindNeighbour(i32),
    OpenLastList,
    /// Look into the clipboard for a film.
    ReadClipboard,
    /// Put the film into the recycle bin.
    Recycle(Place),
    ShowInFolder(Place),
    Ask(Dialog),
    ForgetHistory,
    AddFavorite(Favorite),
    RemoveFavorite(usize),
    /// Give up looking for the film behind an address.
    StopResolving,

    // Sound.
    Volume {
        percent: u32,
        muted: bool,
    },
    ShapeSound(SoundShape),
    UseDevice(Option<String>),

    // The window and Windows.
    Fullscreen(bool),
    SizeWindow(WindowSize),
    /// The picture has another shape now, and the window follows.
    ShapeWindow,
    /// The viewer drags the window by the picture.
    DragWindow,
    Frame(bool),
    Minimize,
    OpenMenu(Menu),
    /// The same in the settings window.
    OpenSettingsMenu(Menu),
    UseMediaKeys(bool),
    /// Offer KOMA for video files, or take that back.
    Register(bool),
    OpenWindowsSettings,
    /// Show an address in the browser.
    OpenPage(&'static str),
    /// Show the folder with the texts of all licences.
    OpenLicenses,
    Power(PowerAction),
    Quit,

    // Pictures and files.
    SavePicture,
    CopyPicture,
    ContactSheet,
    CopyText(String),
    /// Write the film into a new file. The viewer can still change the proposed name.
    Export {
        recipe: Recipe,
        name: String,
    },
    StopExport,
    /// Show the exported file in its folder.
    ShowExport,

    // NVIDIA's libraries. The viewer has agreed to their terms.
    FetchParts,
    StopFetching,
    RemoveParts,
    /// The viewer has installed Microsoft's runtime.
    LookForRuntime,
}
