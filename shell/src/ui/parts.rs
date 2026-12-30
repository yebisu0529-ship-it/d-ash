// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! NVIDIA's libraries. Without them everything plays, only 補間, 超解像 and DLSS 5 do nothing. They come from NVIDIA's own
//! servers, and nobody but the viewer starts that: on a sheet that says what it is about and where NVIDIA's terms are.

use super::choices::Setting;
use super::layout::{MARGIN, TEXT};
use super::refusals::is_theirs;
use super::scene::{Point, Rect};
use super::sheet::Sheet;
use super::{Command, Effect, Ui, words};
use crate::core::{Snapshot, Stage};
use crate::parts::{RUNTIME, TERMS, Terms};
use crate::time::SECOND;

pub(super) const TITLE: f32 = 19.0;
const WIDTH: f32 = 540.0;
/// Height of a line with something to press.
const ROW: f32 = 27.0;
const GAP: f32 = 16.0;
/// Between the words that end the sheet.
const WORD_GAP: f32 = 34.0;
/// Around what stands on the sheet.
const AROUND: f32 = 20.0;
const PER_NOTCH: f32 = 60.0;
/// The sheet comes by itself this long after the last film has ended.
const REST: i64 = 2 * SECOND;
/// The label for Microsoft's runtime beside NVIDIA's parts.
const ONE_MORE: &str = "あと1つ";

/// What the program finds out about them.
#[derive(Clone, Debug, PartialEq)]
pub enum PartsEvent {
    /// So many bytes are missing. The others are `removable` when the viewer has had them fetched. They work only when
    /// Microsoft's C++ `runtime` is there as well, which the viewer has to install.
    Found { missing: u64, removable: bool, runtime: bool },
    /// Bytes that are there, and that there are in all.
    Progress { done: u64, of: u64 },
    /// All of them are there.
    Arrived { runtime: bool },
    /// It has ended before everything was there, because the viewer wanted that or for a reason in one sentence.
    Ended { why: Option<String>, missing: u64 },
    /// They are gone, or somebody uses them, and they go when the program starts again.
    Removed { at_once: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Loading {
    done: u64,
    of: u64,
    stopping: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Supply {
    /// Bytes that are missing. Nobody has looked yet when it is not known.
    missing: Option<u64>,
    removable: bool,
    /// Microsoft's runtime is not there.
    no_runtime: bool,
    loading: Option<Loading>,
    /// Why the last attempt has failed.
    failure: Option<String>,
    /// In the settings: whether they shall really go.
    asks_removal: bool,
    /// They are about to go.
    leaving: bool,
}

/// Something that the sheet can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PartsPress {
    Agree,
    Later,
    Stop,
    /// Microsoft's runtime is there now.
    LookAgain,
    /// Show a page in the browser.
    Read(Terms),
}

/// What stands on the sheet, from top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Item {
    Title(&'static str),
    Prose(String),
    /// A label and what it is about.
    Fact(&'static str, String),
    /// The share of the work that is done.
    Line(f32),
    /// A page, with a label before the first one of its kind.
    Link(&'static str, Terms),
}

pub(super) struct PartsPlaces {
    /// Clicks here never reach the picture.
    pub area: Rect,
    /// The part of the items that is seen. The rest is scrolled in a low window.
    pub seen: Rect,
    items: Vec<(Item, Rect)>,
    /// What ends the sheet, always in sight below the items.
    pub foot: Vec<(PartsPress, &'static str, Rect)>,
    deepest: f32,
}

impl PartsPlaces {
    /// Only whole items, because half a line looks like a fault.
    pub fn shown(&self) -> impl Iterator<Item = &(Item, Rect)> {
        let Rect { y0, y1, .. } = self.seen;
        self.items.iter().filter(move |(_, rect)| rect.y0 >= y0 - 1.0 && rect.y1 <= y1 + 1.0)
    }

    pub fn press_at(&self, at: Point) -> Option<PartsPress> {
        let on = |rect: &Rect| rect.grown(12.0, 0.0).contains(at);
        let link = self.shown().find_map(|(item, rect)| match item {
            Item::Link(_, page) if on(rect) => Some(PartsPress::Read(*page)),
            _ => None,
        });
        link.or_else(|| self.foot.iter().find(|(.., rect)| on(rect)).map(|(press, ..)| *press))
    }

    /// Height of all items and how far they are scrolled.
    pub fn scrolled(&self) -> (f32, f32) {
        let top = self.items.first().map_or(self.seen.y0, |(_, rect)| rect.y0);
        (self.seen.h() + self.deepest, self.seen.y0 - top)
    }
}

impl Ui {
    /// Something is missing without which they do not work.
    pub(super) fn parts_are_missing(&self) -> bool {
        self.supply.missing.is_some_and(|bytes| bytes > 0 || self.supply.no_runtime)
    }

    /// Whether a command from the player window is about something that only the libraries can do.
    pub(super) fn waits_for_parts(&self, command: Command) -> bool {
        let (Command::Next(setting) | Command::Set(setting, 1..)) = command else { return false };
        is_theirs(setting) && self.pages.is_none() && self.parts_are_missing()
    }

    pub(super) fn toggle_parts(&mut self) {
        if matches!(self.sheet, Some(Sheet::Parts(_))) {
            self.sheet = None;
        } else if self.parts_are_missing() {
            self.open_parts();
        }
    }

    pub(super) fn open_parts(&mut self) {
        self.sheet = Some(Sheet::Parts(0.0));
        self.typing = None;
        // It would lie above the sheet.
        self.pages = None;
        self.choices.set(Setting::PartsOffered, 1);
    }

    /// The sheet comes by itself once, but never in front of a film that somebody is watching.
    pub(super) fn offer_parts(&mut self) {
        let is_free = self.sheet.is_none() && self.typing.is_none() && self.pages.is_none();
        let says_something = self.problem.is_some() || self.question().is_some();
        if is_free && !says_something && self.parts_offered_at().is_some_and(|time| self.now >= time) {
            self.open_parts();
        }
    }

    /// When it is time for that, as far as it is known.
    pub(super) fn parts_offered_at(&self) -> Option<i64> {
        if !self.parts_are_missing() || self.choices.is(Setting::PartsOffered) {
            None
        } else if self.film.is_some() {
            self.rests_since.filter(|_| self.ended()).map(|since| since + REST)
        } else {
            (!self.expecting).then_some(self.now)
        }
    }

    pub(super) fn parts_told(&mut self, event: PartsEvent) {
        let supply = &mut self.supply;
        match event {
            PartsEvent::Found { missing, removable, runtime } => {
                (supply.missing, supply.removable, supply.no_runtime) = (Some(missing), removable, !runtime);
                supply.leaving = false;
            }
            PartsEvent::Progress { done, of } => {
                let stopping = supply.loading.is_some_and(|loading| loading.stopping);
                supply.loading = Some(Loading { done, of, stopping });
            }
            PartsEvent::Arrived { runtime } => {
                let (removable, no_runtime) = (supply.removable, !runtime);
                *supply = Supply { missing: Some(0), removable, no_runtime, ..Supply::default() };
                self.choices.set(Setting::PartsUnwanted, 0);
                if runtime {
                    // Until the new core says how it is.
                    let Snapshot { smooth, upscale, neural, .. } = &mut self.core;
                    (*smooth, *upscale, *neural) = (Stage::Loading, Stage::Loading, Stage::Loading);
                    self.close_parts();
                    self.notice("NVIDIAの部品が入りました");
                } else if !matches!(self.sheet, Some(Sheet::Parts(_))) {
                    self.notice("あと1つ、MicrosoftのVisual C++ランタイムが要ります");
                }
            }
            PartsEvent::Ended { why, missing } => {
                (supply.loading, supply.missing) = (None, Some(missing));
                supply.failure = why;
                if let (Some(failure), None) = (&supply.failure, &self.sheet) {
                    let failure = failure.clone();
                    self.notice(failure);
                }
            }
            PartsEvent::Removed { at_once } => {
                supply.leaving = false;
                self.choices.set(Setting::PartsUnwanted, !at_once as i32);
                self.notice(if at_once {
                    "NVIDIAの部品を消しました"
                } else {
                    "NVIDIAの部品は、次に開いた時に全部消えます"
                });
            }
        }
    }

    pub(super) fn close_parts(&mut self) {
        self.sheet.take_if(|sheet| matches!(sheet, Sheet::Parts(_)));
    }

    /// How far loading is, for the line at the top right.
    pub(super) fn parts_progress(&self) -> Option<(u64, u64)> {
        self.supply.loading.map(|loading| (loading.done, loading.of))
    }

    // The sheet.

    /// What stands on it from top to bottom, and what ends it.
    fn parts_content(&self) -> (Vec<Item>, Vec<(PartsPress, &'static str)>) {
        let Supply { missing, loading, failure, no_runtime, .. } = &self.supply;
        let runtime = Terms { name: "MicrosoftのVisual C++ランタイム", ..RUNTIME };
        if let Some(Loading { done, of, stopping }) = loading {
            let mut items = vec![
                Item::Title("NVIDIAの部品をダウンロードしています"),
                Item::Prose(
                    "ダウンロード中も動画を見られます。終わると、自動で使えるようになります。".into(),
                ),
                Item::Line(*done as f32 / (*of).max(1) as f32),
                Item::Fact("", words::parts_progress(*done, *of)),
            ];
            items.extend(no_runtime.then_some(Item::Link(ONE_MORE, runtime)));
            return (items, (!stopping).then_some((PartsPress::Stop, words::STOP)).into_iter().collect());
        }
        let about = "動きをなめらかにし、映像をきれいにする機能です。\nNVIDIAの部品を使うので、NVIDIAから直接ダウンロードします。\nなくても動画は再生できます。";
        let prose = |about: &str| {
            let failure = failure.as_ref().map(|failure| failure.replace("ので、", "ので、\n"));
            Item::Prose(failure.unwrap_or_else(|| about.into()))
        };
        let title = Item::Title("補間、超解像、DLSS 5を使うには");
        if *missing == Some(0) {
            let next = "あと1つ、MicrosoftのVisual C++ランタイムが要ります。\n下のリンクから入れて、終わったら「使う」を押してください。";
            let items = vec![title, prose(next), Item::Link("", runtime)];
            return (items, vec![(PartsPress::LookAgain, "使う"), (PartsPress::Later, "あとで")]);
        }
        let with_runtime = format!("{about}\nNVIDIAの部品には、MicrosoftのVisual C++ランタイムも要ります。");
        let mut items = vec![
            title,
            prose(if *no_runtime { &with_runtime } else { about }),
            Item::Fact("ダウンロード", format!("{} MB", words::megabytes(missing.unwrap_or(0)))),
            Item::Fact("ディスク", "約830 MB（入れるときは1.4 GB）".into()),
        ];
        let label = |text: usize| if text == 0 { "利用条件" } else { "" };
        items.extend(TERMS.into_iter().enumerate().map(|(index, terms)| Item::Link(label(index), terms)));
        items.extend(no_runtime.then_some(Item::Link(ONE_MORE, runtime)));
        let agree = if failure.is_some() { "同意してもう一度" } else { "同意して入れる" };
        (items, vec![(PartsPress::Agree, agree), (PartsPress::Later, "あとで")])
    }

    /// In the middle of an empty window, and like the other sheets at the right above the bar when a film is open.
    pub(super) fn parts_places(&self) -> Option<PartsPlaces> {
        let Some(Sheet::Parts(scrolled)) = self.sheet else { return None };
        let measure = &*self.measure;
        let width = WIDTH.min(self.size.w - 2.0 * MARGIN).max(200.0);
        let (items, foot) = self.parts_content();
        let label = |item: &Item| match item {
            Item::Fact("", _) | Item::Link("", _) => 0.0,
            Item::Fact(label, _) | Item::Link(label, _) => measure.text_width(label, TEXT) + 24.0,
            _ => 0.0,
        };
        let labels = items.iter().map(label).fold(0.0, f32::max);

        // First from 0 on, each item below the one before.
        let mut y = 0.0;
        let mut before = None;
        let mut below = |item: Item| {
            let place = match &item {
                Item::Title(text) => Rect::new(0.0, y, width, measure.block_height(text, TITLE, width, 2)),
                Item::Prose(text) => {
                    Rect::new(0.0, y + GAP * 0.6, width, measure.block_height(text, TEXT, width, 9))
                }
                Item::Line(_) => Rect::new(0.0, y + GAP + 6.0, width, 3.0),
                Item::Fact("", _) => Rect::new(0.0, y + 8.0, width, ROW),
                Item::Fact(..) => {
                    let gap = if matches!(before, Some(Item::Fact(..))) { 0.0 } else { GAP * 0.7 };
                    Rect::new(labels, y + gap, width - labels, ROW)
                }
                Item::Link(_, page) => {
                    let gap = if matches!(before, Some(Item::Prose(_))) { GAP * 0.7 } else { 0.0 };
                    let name = measure.text_width(page.name, TEXT);
                    Rect::new(labels, y + gap, name.min(width - labels), ROW)
                }
            };
            y = place.y1;
            before = Some(item.clone());
            (item, place)
        };
        let mut items: Vec<(Item, Rect)> = items.into_iter().map(&mut below).collect();
        let below_items = GAP + ROW;
        let height = y;

        let (left, bottom) = if self.is_open() {
            (self.size.w - MARGIN - width, self.bar().area.y0 - 6.0)
        } else {
            ((self.size.w - width) / 2.0, self.size.h)
        };
        // In a low window the sheet covers the bar, and what is still too much is scrolled.
        let bottom = bottom.max((height + below_items + 2.0 * AROUND).min(self.size.h));
        let room = bottom - 2.0 * AROUND - below_items;
        let free = (room - height).max(0.0);
        let left = left.max(8.0);
        let top = AROUND + if self.is_open() { free } else { free * 0.46 };
        let seen = Rect::new(left, top, width, height.min(room));
        let deepest = height - seen.h();
        for (_, place) in &mut items {
            *place = place.moved(left, top - scrolled.min(deepest));
        }
        let mut x = left;
        let beside = |(press, word): (PartsPress, &'static str)| {
            let place = Rect::new(x, seen.y1 + GAP, measure.text_width(word, TEXT), ROW);
            x = place.x1 + WORD_GAP;
            (press, word, place)
        };
        let foot = foot.into_iter().map(beside).collect();
        let area = Rect { y1: seen.y1 + below_items, ..seen }.grown(AROUND, AROUND);
        Some(PartsPlaces { area, seen, items, foot, deepest })
    }

    pub(super) fn press_parts(&mut self, at: Point, out: &mut Vec<Effect>) {
        match self.parts_places().and_then(|places| places.press_at(at)) {
            None => {}
            Some(PartsPress::Agree) => {
                let missing = self.supply.missing.unwrap_or(0);
                self.supply.loading = Some(Loading { done: 0, of: missing, stopping: false });
                self.supply.failure = None;
                out.push(Effect::FetchParts);
            }
            Some(PartsPress::Later) => self.sheet = None,
            Some(PartsPress::Stop) => self.stop_parts(out),
            Some(PartsPress::LookAgain) => out.push(Effect::LookForRuntime),
            Some(PartsPress::Read(page)) => out.push(Effect::OpenPage(page.address)),
        }
    }

    fn stop_parts(&mut self, out: &mut Vec<Effect>) {
        if let Some(loading) = &mut self.supply.loading {
            loading.stopping = true;
            out.push(Effect::StopFetching);
        }
    }

    /// The wheel over a sheet that is too high for the window. `false` when it was somewhere else.
    pub(super) fn scroll_parts(&mut self, at: Point, notches: f32) -> bool {
        let Some(places) = self.parts_places().filter(|places| places.area.contains(at)) else {
            return false;
        };
        if let Some(Sheet::Parts(scrolled)) = &mut self.sheet {
            *scrolled = (scrolled.min(places.deepest) + notches * PER_NOTCH).clamp(0.0, places.deepest);
        }
        true
    }

    // The settings.

    /// What the settings say about them, and what can be done there.
    pub(super) fn parts_state(&self) -> (String, Vec<(&'static str, PartsChange)>) {
        let Supply { missing, removable, loading, asks_removal, no_runtime, .. } = &self.supply;
        match (loading, missing) {
            (Some(Loading { done, of, stopping }), _) => {
                let stop = (!stopping).then_some((words::STOP, PartsChange::Stop));
                (words::parts_progress(*done, *of), stop.into_iter().collect())
            }
            (None, None) => (String::new(), Vec::new()),
            _ if self.supply.leaving => ("消しています".into(), Vec::new()),
            _ if *removable && self.choices.is(Setting::PartsUnwanted) => {
                ("次に開いた時に消えます".into(), vec![("消さない", PartsChange::Keep)])
            }
            (None, Some(0)) if *asks_removal => {
                let answers = vec![("消す", PartsChange::Remove), (words::STOP, PartsChange::Keep)];
                ("本当に消しますか".into(), answers)
            }
            (None, Some(0)) => {
                let remove = removable.then_some(("消す…", PartsChange::AskRemoval));
                if *no_runtime {
                    let rest = [("入れる…", PartsChange::Open)].into_iter().chain(remove);
                    return ("あと1つ、Microsoftのランタイムが要ります".into(), rest.collect());
                }
                ("入っています".into(), remove.into_iter().collect())
            }
            (None, Some(_)) => ("まだありません".into(), vec![("入れる…", PartsChange::Open)]),
        }
    }

    pub(super) fn change_parts(&mut self, change: PartsChange, out: &mut Vec<Effect>) {
        self.supply.asks_removal = change == PartsChange::AskRemoval;
        match change {
            PartsChange::Open => self.open_parts(),
            PartsChange::Stop => self.stop_parts(out),
            PartsChange::Remove => {
                // If the program ends before that is done, the next start finishes it.
                self.choices.set(Setting::PartsUnwanted, 1);
                self.supply.leaving = true;
                out.push(Effect::RemoveParts);
            }
            PartsChange::Keep => {
                self.choices.set(Setting::PartsUnwanted, 0);
            }
            PartsChange::AskRemoval => {}
        }
    }
}

/// What the settings can do about the libraries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PartsChange {
    Open,
    Stop,
    AskRemoval,
    Remove,
    Keep,
}
