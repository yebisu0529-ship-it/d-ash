// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The export in the interface: the sheet with what can be chosen for a film, the line that says how far the
//! work is, and what is said at its end.

use super::choices::{Choices, Setting};
use super::layout;
use super::messages::toast_place;
use super::scene::{Point, Rect, Span};
use super::sheet::Sheet;
use super::{Effect, NEURAL_STRENGTH, Ui, words};
use crate::core::{Snapshot, Stage};
use crate::export::{Codec, Recipe};
use crate::time::SECOND;

pub use super::layout::Sheet as Places;

/// The line about the work shows this long after the start, even without the bar.
const START_SHOWN: i64 = 3 * SECOND;
const DONE_TIME: i64 = 4 * SECOND;
/// A sentence takes longer to read, and nobody should miss it.
const FAILED_TIME: i64 = 8 * SECOND;
/// From one line at the top right to the next one.
const WORK_ROW: f32 = 30.0;
/// H.264 ends at this many pixels on both sides.
const H264_LIMIT: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Short side in pixels, 0 for that of the film.
    Size(u32),
    /// Pictures per second, 0 for those of the film.
    Rate(u32),
    /// Setting of DLSS 5, as on the bar.
    Neural(u32),
    Codec(Codec),
    /// Whether the export goes before all other work on the graphics card.
    Hurry(bool),
}

/// A choice as it stands on the sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub choice: Choice,
    pub text: &'static str,
    /// What it means for this film.
    pub detail: String,
    pub chosen: bool,
    pub possible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub words: Vec<Word>,
}

/// What is chosen for the new file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    /// Width, height, and pictures per 1000 seconds of the film.
    film: (u32, u32, u32),
    /// What this PC can do with NVIDIA's libraries: more pictures, larger ones, DLSS 5.
    able: Able,
    size: u32,
    rate: u32,
    neural: u32,
    /// What the viewer wants wherever it is possible.
    codec: Codec,
    hurry: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Able {
    rate: bool,
    size: bool,
    neural: bool,
}

impl Order {
    /// Begin with what is on screen. `parts`: NVIDIA's libraries are there.
    pub(super) fn new(core: &Snapshot, choices: &Choices, parts: bool) -> Order {
        let level = |setting| choices.get(setting) as u32;
        let able = |stage| parts && stage != Stage::Unavailable;
        let able = Able { rate: able(core.smooth), size: able(core.upscale), neural: able(core.neural) };
        let mut order = Order {
            film: (core.video.0, core.video.1, core.source_mhz),
            able,
            size: 0,
            rate: 0,
            neural: if able.neural { level(Setting::Neural) } else { 0 },
            codec: choices.codec,
            hurry: false,
        };
        if level(Setting::Upscale) > 0 && order.sizes().any(|size| size == 1440) {
            order.choose(Choice::Size(1440));
        }
        if level(Setting::Smooth) > 0 && order.rates().any(|rate| rate == 60) {
            order.choose(Choice::Rate(60));
        }
        order
    }

    /// Only a larger picture than that of the film makes sense.
    fn sizes(&self) -> impl Iterator<Item = u32> + use<> {
        let short = self.film.0.min(self.film.1);
        [1440, 2160].into_iter().filter(move |size| *size > short)
    }

    /// Only more pictures than the film has make sense. 59.94 is 60 for everybody.
    fn rates(&self) -> impl Iterator<Item = u32> + use<> {
        let film = self.film.2 as f64 / 1000.0;
        [60, 120].into_iter().filter(move |rate| *rate as f64 > film * 1.01)
    }

    /// Width and height of the new picture, as the export program rounds them.
    fn picture(&self) -> [u32; 2] {
        let short = self.film.0.min(self.film.1).max(1);
        let grow = self.size.max(short) as f64 / short as f64;
        [self.film.0, self.film.1].map(|side| (side as f64 * grow / 2.0).round() as u32 * 2)
    }

    fn fits(&self, codec: Codec) -> bool {
        codec != Codec::H264 || self.picture().iter().all(|side| *side <= H264_LIMIT)
    }

    /// The wanted format, or the next best one while the picture is too large for it.
    fn codec(&self) -> Codec {
        if self.fits(self.codec) { self.codec } else { Codec::Hevc }
    }

    fn can(&self, choice: Choice) -> bool {
        match choice {
            Choice::Size(size) => size == 0 || self.able.size,
            Choice::Rate(rate) => rate == 0 || self.able.rate,
            Choice::Neural(level) => level == 0 || self.able.neural,
            Choice::Codec(codec) => self.fits(codec),
            Choice::Hurry(_) => true,
        }
    }

    fn choose(&mut self, choice: Choice) {
        match choice {
            _ if !self.can(choice) => {}
            Choice::Size(size) => self.size = size,
            Choice::Rate(rate) => self.rate = rate,
            Choice::Neural(level) => self.neural = level,
            Choice::Codec(codec) => self.codec = codec,
            Choice::Hurry(hurry) => self.hurry = hurry,
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        let word = |choice, text, detail: String, chosen| {
            let possible = self.can(choice);
            Word { choice, text, detail, chosen, possible }
        };
        let (width, height, mhz) = self.film;

        let mut sizes = vec![word(Choice::Size(0), words::KEEP, format!("{width}×{height}"), self.size == 0)];
        for size in self.sizes() {
            sizes.push(word(Choice::Size(size), words::size(size), String::new(), self.size == size));
        }
        let own = if mhz > 0 { words::rate(mhz) } else { String::new() };
        let mut rates = vec![word(Choice::Rate(0), words::KEEP, own, self.rate == 0)];
        for rate in self.rates() {
            let text = if rate == 60 { "60" } else { "120" };
            rates.push(word(Choice::Rate(rate), text, String::new(), self.rate == rate));
        }
        let neural = words::NEURAL_LEVELS
            .iter()
            .zip(0..)
            .map(|(text, level)| word(Choice::Neural(level), text, String::new(), self.neural == level));
        let codecs = Codec::ALL.map(|codec| {
            word(Choice::Codec(codec), words::codec(codec), String::new(), self.codec() == codec)
        });
        let first = [(false, words::OTHERS_FIRST), (true, words::EXPORT_FIRST)]
            .map(|(hurry, text)| word(Choice::Hurry(hurry), text, String::new(), self.hurry == hurry));
        vec![
            Row { label: words::SIZE, words: sizes },
            Row { label: words::RATE, words: rates },
            Row { label: words::NEURAL, words: neural.collect() },
            Row { label: words::FORMAT, words: codecs.to_vec() },
            Row { label: words::FIRST, words: first.to_vec() },
        ]
    }

    /// `upscale` is the setting of 超解像. On the way to a file there is time for the strong one.
    fn recipe(&self, upscale: u32) -> Recipe {
        Recipe {
            size: self.size,
            upscale: upscale.max(2),
            rate: self.rate,
            neural: NEURAL_STRENGTH[self.neural as usize] as u32,
            codec: self.codec(),
            hurry: self.hurry,
        }
    }

    /// `kyoto 1440p 60fps.mp4`: the name of the film and what is different about the new one.
    fn file_name(&self, film: &str) -> String {
        let stem = film.rsplit_once('.').map_or(film, |(stem, _)| stem);
        let mut parts = vec![stem.to_string()];
        if self.size > 0 {
            parts.push(words::size(self.size).to_string());
        }
        if self.rate > 0 {
            parts.push(format!("{}fps", self.rate));
        }
        if self.neural > 0 {
            parts.push("DLSS5".to_string());
        }
        if parts.len() == 1 {
            parts.push(words::codec(self.codec()).to_string());
        }
        format!("{}.mp4", parts.join(" "))
    }
}

/// What can go on beside the film.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Work {
    Export,
    /// NVIDIA's libraries are being loaded.
    Parts,
}

/// An export that is running.
#[derive(Clone, Debug)]
pub struct Working {
    /// Nothing is known before the first picture.
    pub permille: Option<u32>,
    pub seconds_left: Option<u32>,
    pub stopping: bool,
    shown_until: i64,
}

/// What the program tells the interface about it.
#[derive(Debug)]
pub enum ExportEvent {
    Started,
    Progress {
        permille: u32,
        seconds_left: Option<u32>,
    },
    /// Under this name, which can be another one than at the start.
    Done {
        name: String,
    },
    Stopped,
    /// In one sentence.
    Failed(String),
}

impl Ui {
    /// The export needs moving pictures from a file.
    pub fn can_export(&self) -> bool {
        let traits = self.core.traits;
        self.is_open() && traits.video && !traits.remote && !traits.live && self.core.video.0 > 0
    }

    #[cfg(test)]
    pub fn is_exporting(&self) -> bool {
        self.working.is_some()
    }

    #[cfg(test)]
    pub fn toast_text(&self) -> String {
        let spans = self.toast.iter().flat_map(|toast| &toast.spans);
        spans.map(|span| span.text.as_str()).collect()
    }

    /// Start with what the sheet says. It stays open until the work has begun, because the viewer can still
    /// think better of it when asked for a name.
    pub(super) fn start_export(&mut self, out: &mut Vec<Effect>) {
        if let (Some(Sheet::Export(order)), Some(film)) = (self.sheet, &self.film) {
            self.choices.codec = order.codec;
            let upscale = self.choices.get(Setting::Upscale) as u32;
            let (recipe, name) = (order.recipe(upscale), order.file_name(&film.name));
            out.push(Effect::Export { recipe, name });
        }
    }

    fn stop_export(&mut self, out: &mut Vec<Effect>) {
        if let Some(working) = self.working.as_mut().filter(|working| !working.stopping) {
            working.stopping = true;
            out.push(Effect::StopExport);
        }
    }

    pub(super) fn export_told(&mut self, event: ExportEvent) {
        if let ExportEvent::Progress { permille, seconds_left } = event {
            if let Some(working) = &mut self.working {
                (working.permille, working.seconds_left) = (Some(permille), seconds_left);
            }
            return;
        }
        self.sheet.take_if(|sheet| matches!(sheet, Sheet::Export(_) | Sheet::Working));
        self.working = None;
        match event {
            ExportEvent::Started => {
                let shown_until = self.now + START_SHOWN;
                let (permille, seconds_left, stopping) = (None, None, false);
                self.working = Some(Working { permille, seconds_left, stopping, shown_until });
            }
            ExportEvent::Done { name } => {
                self.show(words::setting("書き出しました", &name), DONE_TIME).opens_folder = true;
            }
            ExportEvent::Stopped => {
                self.notice("書き出しをやめました");
            }
            ExportEvent::Failed(sentence) => {
                self.explain(sentence, FAILED_TIME);
            }
            ExportEvent::Progress { .. } => {}
        }
    }

    // Places. What is drawn there and what reacts there is the same.

    pub(super) fn sheet_rows(&self) -> Vec<Row> {
        match &self.sheet {
            Some(Sheet::Export(order)) => order.rows(),
            _ => Vec::new(),
        }
    }

    /// The word that starts or stops the work, and what stands left of it.
    pub(super) fn sheet_action(&self) -> (Vec<Span>, &'static str) {
        match (&self.sheet, &self.working) {
            (Some(Sheet::Working), Some(working)) => {
                (words::working(working), if working.stopping { "" } else { words::STOP })
            }
            _ if !self.tracks.sound_can_be_exported() => (words::notice(words::OTHER_SOUND), words::EXPORT),
            _ => (Vec::new(), words::EXPORT),
        }
    }

    pub(super) fn export_places(&self) -> Option<Places> {
        self.sheet.filter(|sheet| matches!(sheet, Sheet::Export(_) | Sheet::Working))?;
        let (line, action) = self.sheet_action();
        Some(Places::new(self.size, &self.sheet_rows(), &line, action, &*self.measure))
    }

    /// The lines at the top right about what goes on beside the film, and where they are. An open sheet says the same as its
    /// line, which is left out then.
    pub(super) fn works(&self) -> Vec<(Work, Vec<Span>, Rect)> {
        let export = self.working.as_ref().filter(|_| !matches!(self.sheet, Some(Sheet::Working)));
        let export = export.filter(|working| self.bar_visible() || self.now < working.shown_until);
        let parts = self.parts_progress().filter(|_| !matches!(self.sheet, Some(Sheet::Parts(_))));
        let parts = parts.filter(|_| self.bar_visible() || self.film.is_none());
        let lines = [
            export.map(|working| (Work::Export, words::working(working))),
            parts.map(|(done, of)| (Work::Parts, words::parts_working(done, of))),
        ];
        let end = self.panel_edge().unwrap_or(self.size.w);
        let place = |(index, (work, line)): (usize, (Work, Vec<Span>))| {
            let width = layout::spans_width(&line, layout::TEXT, &*self.measure);
            (work, line, layout::top_right(end, width).moved(0.0, index as f32 * WORK_ROW))
        };
        lines.into_iter().flatten().enumerate().map(place).collect()
    }

    /// The line about some work under a point.
    pub(super) fn work_at(&self, at: Point) -> Option<Work> {
        let under =
            |(.., place): &&(Work, Vec<Span>, Rect)| place.grown(10.0, WORK_ROW / 2.0 - 9.0).contains(at);
        self.works().iter().find(under).map(|(work, ..)| *work)
    }

    /// Where a click on the toast shows the new file in its folder.
    pub(super) fn toast_link(&self) -> Option<Rect> {
        let free = !self.holding_original && self.question().is_none();
        let toast = self.toast.as_ref().filter(|toast| toast.opens_folder && free)?;
        Some(toast_place(&toast.spans, self.right_end(), &*self.measure))
    }

    pub(super) fn working_until(&self) -> Option<i64> {
        self.working.as_ref().map(|working| working.shown_until)
    }

    pub(super) fn press_export(&mut self, at: Point, out: &mut Vec<Effect>) {
        let Some(places) = self.export_places() else { return };
        if places.action_reach().contains(at) {
            match self.sheet {
                Some(Sheet::Export(_)) => self.start_export(out),
                _ => self.stop_export(out),
            }
            return;
        }
        let word =
            places.word_at(at).and_then(|(row, word)| Some(self.sheet_rows().get(row)?.words[word].choice));
        let (Some(choice), Some(Sheet::Export(order))) = (word, &mut self.sheet) else { return };
        let is_about_parts = matches!(choice, Choice::Size(_) | Choice::Rate(_) | Choice::Neural(_));
        if is_about_parts && !order.can(choice) && self.parts_are_missing() {
            self.open_parts();
        } else if let Some(Sheet::Export(order)) = &mut self.sheet {
            order.choose(choice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices(smooth: i32, upscale: i32, neural: i32) -> Choices {
        let choices = Choices::default().with(Setting::Smooth, smooth).with(Setting::Upscale, upscale);
        choices.with(Setting::Neural, neural)
    }

    fn film(width: u32, height: u32, mhz: u32) -> Snapshot {
        Snapshot { video: (width, height), source_mhz: mhz, ..Snapshot::default() }
    }

    fn order(film: Snapshot) -> Order {
        Order::new(&film, &choices(2, 1, 0), true)
    }

    /// The words of a row, the chosen one in brackets, impossible ones struck through.
    fn row(order: &Order, index: usize) -> String {
        let row = order.rows().swap_remove(index);
        let words = row.words.iter().map(|word| {
            let text = format!("{} {}", word.text, word.detail).trim_end().to_string();
            match (word.chosen, word.possible) {
                (true, _) => format!("[{text}]"),
                (_, false) => format!("~{text}~"),
                _ => text,
            }
        });
        let words: Vec<String> = words.collect();
        words.join("  ")
    }

    #[test]
    fn the_sheet_begins_with_what_is_on_screen() {
        let order = Order::new(&film(1920, 1080, 23_976), &choices(2, 1, 2), true);
        assert_eq!(row(&order, 0), "元のまま 1920×1080  [1440p]  4K");
        assert_eq!(row(&order, 1), "元のまま 23.976  [60]  120");
        assert_eq!(row(&order, 2), "切  弱め  [標準]  強め");
        assert_eq!(row(&order, 3), "[H.264]  HEVC  AV1");
        let plain = Order::new(&film(1920, 1080, 24_000), &choices(0, 0, 0), true);
        assert_eq!(row(&plain, 0), "[元のまま 1920×1080]  1440p  4K");
        assert_eq!(row(&plain, 1), "[元のまま 24]  60  120");
    }

    #[test]
    fn sizes_and_rates_of_the_film_and_below_are_left_out() {
        let sharp = order(film(2560, 1440, 59_940));
        assert_eq!(row(&sharp, 0), "[元のまま 2560×1440]  4K");
        assert_eq!(row(&sharp, 1), "[元のまま 59.94]  120");
        let best = order(film(3840, 2160, 120_000));
        assert_eq!(row(&best, 0), "[元のまま 3840×2160]");
        assert_eq!(row(&best, 1), "[元のまま 120]");
        assert_eq!(row(&order(film(1080, 1920, 30_000)), 0), "元のまま 1080×1920  [1440p]  4K", "upright");
    }

    #[test]
    fn h264_is_struck_through_where_the_picture_is_too_large_for_it() {
        let mut wide = order(film(1920, 800, 24_000));
        assert_eq!(wide.picture(), [3456, 1440]);
        assert_eq!(row(&wide, 3), "[H.264]  HEVC  AV1");
        wide.choose(Choice::Size(2160));
        assert_eq!(row(&wide, 3), "~H.264~  [HEVC]  AV1", "5184 pixels wide");
        wide.choose(Choice::Codec(Codec::H264));
        assert_eq!(wide.recipe(1).codec, Codec::Hevc, "a click on it changes nothing");
        wide.choose(Choice::Size(1440));
        assert_eq!(wide.recipe(1).codec, Codec::H264, "what was wanted comes back");
        let mut normal = order(film(1920, 1080, 24_000));
        normal.choose(Choice::Size(2160));
        assert_eq!(row(&normal, 3), "[H.264]  HEVC  AV1", "3840 pixels wide");
    }

    #[test]
    fn a_card_without_dlss_5_offers_none() {
        let core = Snapshot { neural: Stage::Unavailable, ..film(1920, 1080, 24_000) };
        let mut order = Order::new(&core, &choices(2, 1, 3), true);
        order.choose(Choice::Neural(2));
        assert_eq!(row(&order, 2), "[切]  ~弱め~  ~標準~  ~強め~");
        assert_eq!(order.recipe(1).neural, 0);
    }

    #[test]
    fn without_the_libraries_the_film_keeps_its_size_and_its_pictures() {
        // An older card has the other two, but makes no pictures in between.
        let older = Snapshot { smooth: Stage::Unavailable, ..film(1920, 1080, 24_000) };
        for (core, parts, sizes) in [
            (&film(1920, 1080, 24_000), false, "[元のまま 1920×1080]  ~1440p~  ~4K~"),
            (&older, true, "元のまま 1920×1080  [1440p]  4K"),
        ] {
            let mut order = Order::new(core, &choices(2, 1, 0), parts);
            order.choose(Choice::Rate(120));
            assert_eq!((&*row(&order, 0), &*row(&order, 1)), (sizes, "[元のまま 24]  ~60~  ~120~"));
            assert_eq!(order.recipe(1).rate, 0);
        }
    }

    #[test]
    fn the_new_name_says_what_is_different() {
        let mut order = order(film(1920, 1080, 24_000));
        assert_eq!(order.file_name("kyoto.mp4"), "kyoto 1440p 60fps.mp4");
        order.choose(Choice::Size(2160));
        order.choose(Choice::Neural(1));
        assert_eq!(order.file_name("夏の終わり 第3話.mkv"), "夏の終わり 第3話 4K 60fps DLSS5.mp4");
        for choice in [Choice::Size(0), Choice::Rate(0), Choice::Neural(0), Choice::Codec(Codec::Av1)] {
            order.choose(choice);
        }
        assert_eq!(order.file_name("kyoto.mp4"), "kyoto AV1.mp4", "never the name of the film itself");
        assert_eq!(order.file_name("no extension"), "no extension AV1.mp4");
    }

    #[test]
    fn the_order_becomes_what_the_export_program_understands() {
        let mut order = order(film(1920, 1080, 24_000));
        order.choose(Choice::Neural(2));
        let recipe =
            Recipe { size: 1440, upscale: 2, rate: 60, neural: 700, codec: Codec::H264, hurry: false };
        assert_eq!(order.recipe(1), recipe);
        assert_eq!(row(&order, 4), "[ほかの作業]  書き出し");
        order.choose(Choice::Hurry(true));
        assert!(order.recipe(1).hurry);
        assert_eq!(order.recipe(3).upscale, 3, "the setting for clean films stays");
    }
}
