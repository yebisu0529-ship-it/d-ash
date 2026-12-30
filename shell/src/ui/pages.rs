// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The settings window: pages of rows, and what a click on their words does. Every change acts at once.

use super::actions::{ACTIONS, Action, Command, Group};
use super::choices::{Choices, Setting, Values};
use super::keys::{Chord, KEYS_EACH, Layout};
use super::menu::{Entry, Menu};
use super::parts::PartsChange;
use super::scene::{Measure, Point, Rect, Size};
use super::{Effect, Ui, words};
use crate::program::{self, HOME, NAME};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// At 100 %.
pub const WINDOW: (i32, i32) = (860, 620);
pub(super) const TEXT: f32 = 15.0;
const MARGIN: f32 = 28.0;
/// The column of pages.
const NAMES: f32 = 158.0;
const NAME_ROW: f32 = 36.0;
const LABELS: f32 = 214.0;
const ACTION_LABELS: f32 = 300.0;
const TOP: f32 = 26.0;
const LINE: f32 = 30.0;
const ROW_GAP: f32 = 8.0;
const GROUP_GAP: f32 = 16.0;
const WORD_GAP: f32 = 24.0;
/// The sample of a subtitle, or a remark about a key.
pub(super) const FOOT: f32 = 104.0;
const REMARK: f32 = 44.0;
const PER_NOTCH: f32 = 96.0;
/// The icon on the page about the program.
pub const ICON: f32 = 64.0;
pub(super) const MOST_LINES: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Play,
    Picture,
    Sound,
    Subtitles,
    Screen,
    Keys,
    Windows,
    About,
}

impl Page {
    pub const ALL: [Page; 8] = {
        use Page::*;
        [Play, Picture, Sound, Subtitles, Screen, Keys, Windows, About]
    };

    pub fn name(self) -> &'static str {
        match self {
            Page::Play => "再生",
            Page::Picture => "映像",
            Page::Sound => "音声",
            Page::Subtitles => "字幕",
            Page::Screen => "画面",
            Page::Keys => "キー",
            Page::Windows => "Windows",
            Page::About => "このソフトについて",
        }
    }

    /// The settings of a page that are in the table, in their order.
    fn settings(self) -> &'static [Setting] {
        use Setting::*;
        match self {
            Page::Play => &[
                StartPaused,
                Resume,
                After,
                JumpSmall,
                Jump,
                JumpLarge,
                SpeedSteps,
                NewWindow,
                History,
                KeepList,
            ],
            Page::Picture => &[Smooth, Upscale, Neural, MaxRate, Card, Deinterlace, Fit],
            Page::Sound => &[Boost, EvenSound, Channels, Balance, SoundLanguage, SoundFiles],
            Page::Subtitles => &[
                Subtitles,
                SubtitleLanguage,
                SubtitleSize,
                SubtitleRaise,
                SubtitleColor,
                SubtitleEdge,
                SubtitlePlain,
            ],
            Page::Screen => &[OnTop, StartFull, FullMonitor, FitWindow, BarAlways, Toasts],
            Page::Keys | Page::About => &[],
            Page::Windows => &[MediaKeys],
        }
    }
}

/// What happens in the settings window.
#[derive(Clone, Copy, Debug)]
pub enum PagesEvent {
    Resize { size: Size, scale: f32 },
    PointerMoved(Point),
    PointerLeft,
    Pressed(Point),
    Wheel(f32),
    Key { chord: Chord, repeat: bool },
    Closed,
}

/// What a click on a word does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Press {
    Do(Command),
    /// Open a menu with all values.
    PickLanguage(Setting),
    PickDevice,
    PickFont,
    Layout(Layout),
    /// The next key that is pressed takes this place among the keys of an action.
    Catch(&'static str, usize),
    ResetPage,
    Register(bool),
    WindowsSettings,
    Parts(PartsChange),
    Source,
    Licenses,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Word {
    pub text: String,
    /// `None` is only something to read.
    pub press: Option<Press>,
    pub chosen: bool,
    pub possible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    pub label: String,
    /// In the weak strength behind the label.
    pub hint: String,
    pub words: Vec<Word>,
    /// It begins a group.
    pub is_title: bool,
    /// The program itself, with its icon.
    pub is_head: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Pages {
    pub page: Page,
    pub size: Size,
    pub scale: f32,
    pub pointer: Option<Point>,
    scroll: f32,
    catching: Option<(&'static str, usize)>,
    pub remark: String,
}

pub(super) struct PagePlaces {
    pub names: Vec<(Page, Rect)>,
    /// The part of the rows that is on screen.
    pub rows: Rect,
    /// Left end and middle of the label, and the words, for every row.
    pub placed: Vec<(Point, Vec<Rect>)>,
    /// Below the rows: a sample or a remark.
    pub foot: Rect,
    deepest: f32,
}

fn word(text: impl Into<String>, press: Press, chosen: bool) -> Word {
    Word { text: text.into(), press: Some(press), chosen, possible: true }
}

fn reading(text: impl Into<String>) -> Word {
    Word { text: text.into(), press: None, chosen: true, possible: true }
}

fn row(label: impl Into<String>, words: Vec<Word>) -> Row {
    Row { label: label.into(), hint: String::new(), words, is_title: false, is_head: false }
}

impl Ui {
    pub(super) fn toggle_settings(&mut self) {
        self.pages = match self.pages {
            Some(_) => None,
            None => Some(Pages {
                page: self.last_page,
                size: Size { w: WINDOW.0 as f32, h: WINDOW.1 as f32 },
                scale: self.scale,
                pointer: None,
                scroll: 0.0,
                catching: None,
                remark: String::new(),
            }),
        };
    }

    /// Whether the settings window belongs on screen.
    pub fn shows_settings(&self) -> bool {
        self.pages.is_some()
    }

    /// Open the settings at a page.
    pub fn show_page(&mut self, page: Page) {
        self.last_page = page;
        if self.pages.is_none() {
            self.toggle_settings();
        }
        if let Some(pages) = &mut self.pages {
            (pages.page, pages.scroll, pages.catching) = (page, 0.0, None);
            pages.remark.clear();
        }
    }

    // What stands on a page.

    fn row_of(&self, setting: Setting) -> Row {
        let table = setting.row();
        let value = self.choices.get(setting);
        let words = match table.values {
            // So many that a menu shows them better.
            Values::Words(words) if words.len() > 6 => {
                vec![word(table.write(value), Press::PickLanguage(setting), true)]
            }
            Values::Words(words) => words
                .iter()
                .map(|(one, text)| word(*text, Press::Do(Command::Set(setting, *one)), *one == value))
                .collect(),
            Values::Number { least, most, .. } => {
                let step = |sign: &str, steps: i32, possible: bool| Word {
                    possible,
                    ..word(sign, Press::Do(Command::Change(setting, steps)), false)
                };
                vec![step("−", -1, value > least), reading(table.write(value)), step("＋", 1, value < most)]
            }
        };
        let key =
            |command| self.choices.keys.key_for(command).map_or(String::new(), |key| key.show(self.sign));
        let hint = match setting {
            Setting::JumpSmall | Setting::Jump | Setting::JumpLarge => key(Command::Jump(setting, 1)),
            Setting::Card => "次の動画から".into(),
            _ => String::new(),
        };
        Row { hint, ..row(table.label, words) }
    }

    pub(super) fn page_rows(&self, page: Page) -> Vec<Row> {
        let mut rows: Vec<Row> = page.settings().iter().map(|setting| self.row_of(*setting)).collect();
        match page {
            Page::Sound => {
                let name =
                    self.choices.device.as_ref().map_or("Windowsの設定に従う", |device| &device.name);
                let text = words::shortened(name, 30);
                rows.insert(0, row("出力先", vec![word(text, Press::PickDevice, true)]));
            }
            Page::Subtitles => {
                let font = self.choices.font.as_deref().unwrap_or(words::USUAL_FONT);
                rows.insert(2, row("書体", vec![word(font, Press::PickFont, true)]));
            }
            Page::Keys => rows = self.key_rows(),
            Page::Windows => {
                let registered = self.abilities.registered;
                let register = if registered { "登録を消す" } else { "登録する" };
                let mut files = vec![word(register, Press::Register(!registered), true)];
                if registered {
                    files.push(word("Windowsの設定を開く", Press::WindowsSettings, true));
                }
                let how = if registered {
                    "Windowsの設定で、ふだん使うアプリに選べます。".into()
                } else {
                    format!("登録すると、Windowsの設定で{NAME}を選べます。")
                };
                rows.push(row("動画ファイル", files));
                rows.push(row("", vec![Word { chosen: false, ..reading(how) }]));
                let helper = if self.abilities.web_helper {
                    "yt-dlpが見つかったので、ページのURLも開けます。".into()
                } else {
                    format!("yt-dlp.exeを{}の隣に置くと、URLも開けます。", program::file_name())
                };
                rows.push(row("動画サイト", vec![Word { chosen: false, ..reading(helper) }]));
            }
            Page::Picture => {
                let (state, changes) = self.parts_state();
                let change = |(text, change): (&str, PartsChange)| word(text, Press::Parts(change), true);
                let mut words = vec![Word { chosen: false, ..reading(state) }];
                words.extend(changes.into_iter().map(change));
                rows.push(row("NVIDIAの部品", words));
            }
            Page::About => return self.about_rows(),
            _ => {}
        }
        let changed = self.page_is_changed(page);
        let reset =
            Word { possible: changed, ..word("このページを元に戻す", Press::ResetPage, changed) };
        rows.push(row("", vec![reset]));
        rows
    }

    /// What the program is, who has made it, and what it uses of others.
    fn about_rows(&self) -> Vec<Row> {
        let told = |text: &str| Word { chosen: false, ..reading(text) };
        let texts =
            Word { possible: self.abilities.licenses, ..word("全文を開く", Press::Licenses, true) };
        let version = format!("動画プレーヤー  {}", env!("CARGO_PKG_VERSION"));
        vec![
            Row { is_head: true, ..row(NAME, vec![told(&version)]) },
            row("作り方", vec![told("このソフトは、AI（Claude）に書かせて作りました。")]),
            row("ソースコード", vec![word(HOME, Press::Source, true)]),
            row("ライセンス", vec![told("GPL-3.0-or-later"), texts]),
            row("NVIDIAの技術", vec![told(words::ABOUT_NVIDIA)]),
        ]
    }

    fn key_rows(&self) -> Vec<Row> {
        let layouts = Layout::ALL
            .map(|(layout, _, name)| word(name, Press::Layout(layout), self.choices.keys.layout == layout));
        let mut rows = vec![row("並べ方", layouts.to_vec())];
        let catching = self.pages.as_ref().and_then(|pages| pages.catching);
        for group in Group::ALL {
            rows.push(Row { is_title: true, ..row(group.label(), Vec::new()) });
            for action in ACTIONS.iter().filter(|action| action.group == group) {
                rows.push(self.key_row(action, catching));
            }
        }
        rows
    }

    fn key_row(&self, action: &'static Action, catching: Option<(&'static str, usize)>) -> Row {
        let keys = self.choices.keys.keys(action);
        let is_caught = |slot: usize| catching == Some((action.name, slot));
        let text =
            |slot: usize, text: String| if is_caught(slot) { "キーを押す…".into() } else { text };
        let mut words: Vec<Word> = keys
            .iter()
            .enumerate()
            .map(|(slot, key)| word(text(slot, key.show(self.sign)), Press::Catch(action.name, slot), true))
            .collect();
        if keys.len() < KEYS_EACH {
            let add = Press::Catch(action.name, keys.len());
            words.push(word(text(keys.len(), "＋".into()), add, is_caught(keys.len())));
        }
        row(action.label, words)
    }

    fn page_is_changed(&self, page: Page) -> bool {
        let differs = |setting: &Setting| self.choices.get(*setting) != setting.row().usual;
        page.settings().iter().any(differs)
            || match page {
                Page::Sound => self.choices.device.is_some(),
                Page::Subtitles => self.choices.font.is_some(),
                Page::Keys => self.choices.keys != Choices::default().keys,
                _ => false,
            }
    }

    // Places.

    pub(super) fn page_places(&self, pages: &Pages, rows: &[Row], measure: &dyn Measure) -> PagePlaces {
        let Size { w, h } = pages.size;
        let foot = match pages.page {
            Page::Subtitles => FOOT,
            Page::Keys if !pages.remark.is_empty() => REMARK,
            _ => 0.0,
        };
        let names = Page::ALL.iter().enumerate().map(|(index, page)| {
            (*page, Rect::new(0.0, TOP - 6.0 + index as f32 * NAME_ROW, NAMES + 10.0, NAME_ROW))
        });
        let window = Rect { x0: NAMES + MARGIN, y0: TOP - 10.0, x1: w, y1: h - foot - 6.0 };
        let (left, right) = (window.x0, w - MARGIN);
        // Actions have longer names than settings, and keys are short.
        let labels = if pages.page == Page::Keys { ACTION_LABELS } else { LABELS };
        let words_from = left + labels.min((right - left) * 0.5);
        let mut y = 0.0;
        let mut placed = Vec::new();
        for row in rows {
            if row.is_title {
                y += GROUP_GAP;
            }
            if row.is_head {
                let x = left + ICON + 20.0;
                let words = |word: &Word| Rect::new(x, y + 38.0, measure.text_width(&word.text, TEXT), 24.0);
                placed.push((Point::new(x, y + 20.0), row.words.iter().map(words).collect()));
                y += ICON + GROUP_GAP;
                continue;
            }
            let label = Point::new(left, y + LINE / 2.0);
            // A label that has nothing to its right can be as long as it wants.
            let mut x = words_from;
            let mut rects = Vec::new();
            for word in &row.words {
                let width = measure.text_width(&word.text, TEXT);
                if word.press.is_none() && width > right - words_from {
                    // Running text takes as many lines as it needs.
                    let height = measure.block_height(&word.text, TEXT, right - words_from, MOST_LINES);
                    rects.push(Rect::new(words_from, y + 4.0, right - words_from, height));
                    y += (height + 8.0 - LINE).max(0.0);
                    continue;
                }
                if x > words_from && x + width > right {
                    x = words_from;
                    y += LINE;
                }
                rects.push(Rect::new(x, y + (LINE - 24.0) / 2.0, width.min(right - x), 24.0));
                x += width + WORD_GAP;
            }
            placed.push((label, rects));
            y += LINE + ROW_GAP;
        }
        let deepest = (y + 14.0 - window.h()).max(0.0);
        let top = window.y0 + 6.0 - pages.scroll.min(deepest);
        for (label, rects) in &mut placed {
            label.y += top;
            for rect in rects {
                *rect = Rect { y0: rect.y0 + top, y1: rect.y1 + top, ..*rect };
            }
        }
        PagePlaces {
            names: names.collect(),
            rows: window,
            placed,
            foot: Rect { x0: window.x0, y0: h - foot, x1: w, y1: h },
            deepest,
        }
    }

    /// The word under a point, as row and place in the row.
    pub(super) fn page_word_at(&self, places: &PagePlaces, at: Point) -> Option<(usize, usize)> {
        if !places.rows.contains(at) {
            return None;
        }
        places.placed.iter().enumerate().find_map(|(row, (_, rects))| {
            rects.iter().position(|rect| rect.grown(WORD_GAP / 2.0, 3.0).contains(at)).map(|word| (row, word))
        })
    }

    // Events.

    pub(super) fn pages_event(&mut self, event: PagesEvent, out: &mut Vec<Effect>) {
        let Some(pages) = &mut self.pages else { return };
        match event {
            PagesEvent::Resize { size, scale } => (pages.size, pages.scale) = (size, scale),
            PagesEvent::PointerMoved(to) => pages.pointer = Some(to),
            PagesEvent::PointerLeft => pages.pointer = None,
            PagesEvent::Pressed(at) => self.press_page(at, out),
            PagesEvent::Wheel(notches) => self.scroll_page(-notches),
            PagesEvent::Key { chord, repeat } => self.key_in_pages(chord, repeat, out),
            PagesEvent::Closed => self.pages = None,
        }
    }

    fn scroll_page(&mut self, notches: f32) {
        let Some(pages) = &self.pages else { return };
        let rows = self.page_rows(pages.page);
        let deepest = self.page_places(pages, &rows, &*self.measure).deepest;
        if let Some(pages) = &mut self.pages {
            pages.scroll = (pages.scroll.min(deepest) + notches * PER_NOTCH).clamp(0.0, deepest);
        }
    }

    fn press_page(&mut self, at: Point, out: &mut Vec<Effect>) {
        let Some(pages) = &self.pages else { return };
        let rows = self.page_rows(pages.page);
        let places = self.page_places(pages, &rows, &*self.measure);
        if let Some((page, _)) = places.names.iter().find(|(_, rect)| rect.contains(at)) {
            return self.show_page(*page);
        }
        let hit = self.page_word_at(&places, at);
        let below = hit.map(|(row, word)| {
            let rect = places.placed[row].1[word];
            Point::new(rect.x0, rect.y1 + 4.0)
        });
        let press = hit
            .and_then(|(row, word)| rows[row].words[word].press.filter(|_| rows[row].words[word].possible));
        if let Some(pages) = &mut self.pages {
            pages.catching = None;
            pages.remark.clear();
        }
        if let (Some(press), Some(below)) = (press, below) {
            self.press_word(press, below, out);
        }
    }

    fn press_word(&mut self, press: Press, below: Point, out: &mut Vec<Effect>) {
        let menu = |entries: Vec<Entry>| {
            Effect::OpenSettingsMenu(Menu { entries, at: below, leftwards: false, upwards: false })
        };
        match press {
            Press::Do(command) => self.command(command, out),
            Press::PickLanguage(setting) => out.push(menu(self.language_menu(setting))),
            Press::PickDevice => out.push(menu(self.device_menu())),
            Press::PickFont => out.push(menu(self.font_menu())),
            Press::Layout(layout) => self.choices.keys.layout = layout,
            Press::Catch(action, slot) => {
                if let Some(pages) = &mut self.pages {
                    pages.catching = Some((action, slot));
                    pages.remark = "新しいキーを押してください。BackSpaceで外し、Escでやめます。".into();
                }
            }
            Press::ResetPage => self.reset_page(out),
            Press::Register(on) => out.push(Effect::Register(on)),
            Press::WindowsSettings => out.push(Effect::OpenWindowsSettings),
            Press::Parts(change) => self.change_parts(change, out),
            Press::Source => out.push(Effect::OpenPage(HOME)),
            Press::Licenses => out.push(Effect::OpenLicenses),
        }
    }

    fn reset_page(&mut self, out: &mut Vec<Effect>) {
        let Some(page) = self.pages.as_ref().map(|pages| pages.page) else { return };
        for setting in page.settings() {
            if self.choices.get(*setting) != setting.row().usual {
                self.set(*setting, setting.row().usual, out);
            }
        }
        match page {
            Page::Sound if self.choices.device.is_some() => self.command(Command::UseDevice(None), out),
            Page::Subtitles => self.choices.font = None,
            Page::Keys => self.choices.keys = Choices::default().keys,
            _ => {}
        }
    }

    fn key_in_pages(&mut self, chord: Chord, repeat: bool, out: &mut Vec<Effect>) {
        let Some(pages) = &mut self.pages else { return };
        let Some((name, slot)) = pages.catching else {
            if chord == Chord::plain(VK_ESCAPE) {
                self.pages = None;
            } else {
                // The film goes on, and so do its keys.
                self.key(chord, repeat, out);
            }
            return;
        };
        if chord.is_modifier() || repeat {
            return;
        }
        pages.catching = None;
        pages.remark.clear();
        let Some(action) = super::actions::named(name) else { return };
        match chord.key {
            VK_ESCAPE => {}
            VK_BACK => self.choices.keys.take(action, slot),
            _ => {
                let loser = self.choices.keys.give(action, slot, chord);
                if let (Some(loser), Some(pages)) = (loser, &mut self.pages) {
                    let key = chord.show(self.sign);
                    pages.remark =
                        format!("{key} は「{}」のキーでした。そちらからは外れました。", loser.label);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::choices::SETTINGS;
    use super::*;

    #[test]
    fn every_setting_that_is_set_once_stands_on_a_page() {
        let notes = [Setting::PartsOffered, Setting::PartsUnwanted];
        let elsewhere = [&[Setting::Volume, Setting::Muted, Setting::Stats][..], &notes].concat();
        for row in &SETTINGS {
            let pages = Page::ALL.iter().filter(|page| page.settings().contains(&row.setting)).count();
            assert_eq!(pages, !elsewhere.contains(&row.setting) as usize, "{}", row.name);
        }
    }
}
