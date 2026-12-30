// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the viewer sets once and what stays when the program ends. A row of [`SETTINGS`] says everything about one
//! setting: its name in the file, what it is called, and which values it can have. The file, the menu, the settings
//! window, and the messages on screen are all made from it.

use super::keys::Keymap;
use super::words::{LANGUAGE_WORDS, percent};
use crate::core::Colors;
use crate::export::Codec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Volume,
    Muted,
    Stats,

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

    Smooth,
    Upscale,
    Neural,
    MaxRate,
    Card,
    Deinterlace,
    Fit,

    Boost,
    EvenSound,
    Channels,
    Balance,
    SoundLanguage,
    SoundFiles,

    Subtitles,
    SubtitleLanguage,
    SubtitleSize,
    SubtitleRaise,
    SubtitleColor,
    SubtitleEdge,
    SubtitlePlain,

    OnTop,
    StartFull,
    FullMonitor,
    FitWindow,
    BarAlways,
    Toasts,

    MediaKeys,

    // Notes of the program itself.
    PartsOffered,
    PartsUnwanted,
}

/// Which values a setting can have.
#[derive(Clone, Copy)]
pub enum Values {
    Words(&'static [(i32, &'static str)]),
    /// Whole steps from the least to the most, and how a value is written.
    Number {
        least: i32,
        most: i32,
        step: i32,
        write: fn(i32) -> String,
    },
}

pub struct Row {
    pub setting: Setting,
    /// In the file.
    pub name: &'static str,
    /// Beside its values.
    pub label: &'static str,
    /// In a message, where nothing else says what it is about.
    pub said: &'static str,
    pub values: Values,
    pub usual: i32,
}

/// What happens after the last film.
pub mod after {
    pub const STAY: i32 = 0;
    pub const NEXT: i32 = 1;
    pub const CLOSE: i32 = 2;
}

pub mod speed_steps {
    pub const STAGES: i32 = 0;
    pub const TEN: i32 = 10;
    pub const QUARTER: i32 = 25;
}

/// Values of [`Setting::Fit`].
pub mod fit {
    pub const INSIDE: i32 = 0;
    pub const OUTSIDE: i32 = 1;
    pub const STRETCH: i32 = 2;
    pub const PIXELS: i32 = 3;
    pub const HALF: i32 = 4;
    pub const DOUBLE: i32 = 5;
}

pub mod channels {
    pub const AS_THEY_ARE: i32 = 0;
    pub const MONO: i32 = 1;
    pub const SWAPPED: i32 = 2;
    pub const LEFT_ONLY: i32 = 3;
    pub const RIGHT_ONLY: i32 = 4;
}

/// Whether subtitles show when a film opens.
pub mod subtitles {
    pub const BY_LANGUAGE: i32 = 0;
    pub const ALWAYS: i32 = 1;
    pub const NEVER: i32 = 2;
}

pub mod on_top {
    pub const NO: i32 = 0;
    pub const YES: i32 = 1;
    pub const PLAYING: i32 = 2;
}

const OFF_ON: Values = Values::Words(&[(0, "切"), (1, "入")]);
const DO: Values = Values::Words(&[(1, "する"), (0, "しない")]);

const fn row(setting: Setting, name: &'static str, label: &'static str, values: Values, usual: i32) -> Row {
    Row { setting, name, label, said: label, values, usual }
}

const fn said(said: &'static str, row: Row) -> Row {
    Row { said, ..row }
}

const fn number(least: i32, most: i32, step: i32, write: fn(i32) -> String) -> Values {
    Values::Number { least, most, step, write }
}

fn seconds(value: i32) -> String {
    format!("{value} 秒")
}

fn balance(value: i32) -> String {
    match value {
        0 => "中央".into(),
        1.. => format!("右へ {value}"),
        _ => format!("左へ {}", -value),
    }
}

/// In the order of [`Setting`].
pub static SETTINGS: [Row; 42] = {
    use Setting::*;
    use Values::Words;
    [
        row(Volume, "volume", "音量", number(0, 100, 5, |value| value.to_string()), 100),
        row(Muted, "muted", "消音", OFF_ON, 0),
        row(Stats, "stats", "数値の表示", OFF_ON, 0),
        row(StartPaused, "start-paused", "開いたら", Words(&[(0, "すぐ再生"), (1, "止めておく")]), 0),
        row(Resume, "resume", "前の続きから", DO, 1),
        row(
            After,
            "after",
            "終わったら",
            Words(&[
                (after::STAY, "そのまま止まる"),
                (after::NEXT, "次の動画へ"),
                (after::CLOSE, "プレーヤーを閉じる"),
            ]),
            after::STAY,
        ),
        row(JumpSmall, "jump-small", "小さい移動", number(1, 60, 1, seconds), 1),
        row(Jump, "jump", "ふつうの移動", number(1, 60, 1, seconds), 5),
        row(JumpLarge, "jump-large", "大きい移動", number(5, 600, 5, seconds), 30),
        row(
            SpeedSteps,
            "speed-steps",
            "速さの刻み",
            Words(&[
                (speed_steps::STAGES, "決まった段階"),
                (speed_steps::TEN, "10 %"),
                (speed_steps::QUARTER, "25 %"),
            ]),
            speed_steps::STAGES,
        ),
        row(
            NewWindow,
            "new-window",
            "ほかのファイル",
            Words(&[(0, "同じ窓で開く"), (1, "新しい窓で開く")]),
            0,
        ),
        row(History, "history", "履歴", Words(&[(1, "残す"), (0, "残さない")]), 1),
        row(KeepList, "keep-list", "前のリストを覚える", DO, 1),
        row(Smooth, "smooth", "補間", Words(&[(0, "切"), (1, "軽い"), (2, "標準"), (3, "高画質")]), 2),
        row(
            Upscale,
            "upscale",
            "超解像",
            Words(&[(0, "切"), (1, "標準"), (2, "強め"), (3, "高画質素材向け")]),
            1,
        ),
        row(Neural, "neural", "DLSS 5", Words(&[(0, "切"), (1, "弱め"), (2, "標準"), (3, "強め")]), 0),
        row(
            MaxRate,
            "max-rate",
            "毎秒のコマ数の上限",
            Words(&[(60, "60"), (120, "120"), (180, "180"), (240, "240")]),
            120,
        ),
        row(Card, "card", "処理するカード", Words(&[(0, "自動"), (1, "画面のカード"), (2, "もう1枚")]), 0),
        row(
            Deinterlace,
            "deinterlace",
            "インターレース解除",
            Words(&[(0, "しない"), (1, "自動"), (2, "いつも")]),
            1,
        ),
        row(
            Fit,
            "fit",
            "合わせ方",
            Words(&[
                (fit::INSIDE, "全体を見せる"),
                (fit::OUTSIDE, "画面いっぱいに（はみ出す）"),
                (fit::STRETCH, "引き伸ばす"),
                (fit::PIXELS, "等倍"),
                (fit::HALF, "半分"),
                (fit::DOUBLE, "2倍"),
            ]),
            fit::INSIDE,
        ),
        row(
            Boost,
            "boost",
            "増幅",
            Words(&[(100, "100 %"), (125, "125 %"), (150, "150 %"), (200, "200 %"), (300, "300 %")]),
            100,
        ),
        row(EvenSound, "even-sound", "音量をそろえる", OFF_ON, 0),
        row(
            Channels,
            "channels",
            "チャンネル",
            Words(&[
                (channels::AS_THEY_ARE, "そのまま"),
                (channels::MONO, "モノラル"),
                (channels::SWAPPED, "左右を入れ替える"),
                (channels::LEFT_ONLY, "左だけ"),
                (channels::RIGHT_ONLY, "右だけ"),
            ]),
            channels::AS_THEY_ARE,
        ),
        row(Balance, "balance", "左右のバランス", number(-100, 100, 10, balance), 0),
        row(SoundLanguage, "sound-language", "先に選ぶ言語", Words(&LANGUAGE_WORDS), 0),
        row(SoundFiles, "sound-files", "同じ名前の音声ファイル", Words(&[(1, "足す"), (0, "足さない")]), 1),
        row(
            Subtitles,
            "subtitles",
            "最初から",
            Words(&[
                (subtitles::BY_LANGUAGE, "言語で決める"),
                (subtitles::ALWAYS, "いつも出す"),
                (subtitles::NEVER, "出さない"),
            ]),
            subtitles::BY_LANGUAGE,
        ),
        row(SubtitleLanguage, "subtitle-language", "先に選ぶ言語", Words(&LANGUAGE_WORDS), 1),
        said("字幕の大きさ", row(SubtitleSize, "subtitle-size", "大きさ", number(50, 300, 10, percent), 100)),
        said("字幕の高さ", row(SubtitleRaise, "subtitle-raise", "高さ", number(0, 90, 2, percent), 0)),
        row(
            SubtitleColor,
            "subtitle-color",
            "文字の色",
            Words(&[(0, "白"), (1, "クリーム"), (2, "黄"), (3, "水色"), (4, "緑")]),
            0,
        ),
        row(
            SubtitleEdge,
            "subtitle-edge",
            "縁の太さ",
            Words(&[(0, "なし"), (1, "細い"), (2, "標準"), (3, "太い")]),
            2,
        ),
        row(
            SubtitlePlain,
            "subtitle-plain",
            "飾りのある字幕（ASS）",
            Words(&[(0, "作者の見た目"), (1, "この設定")]),
            0,
        ),
        row(
            OnTop,
            "on-top",
            "いつも手前",
            Words(&[(on_top::NO, "しない"), (on_top::YES, "する"), (on_top::PLAYING, "再生中だけ")]),
            on_top::NO,
        ),
        row(StartFull, "start-full", "開いたら全画面に", DO, 0),
        row(
            FullMonitor,
            "full-monitor",
            "全画面にするモニター",
            Words(&[(0, "今の"), (1, "1"), (2, "2")]),
            0,
        ),
        row(FitWindow, "fit-window", "窓の大きさ", Words(&[(1, "動画の形に合わせる"), (0, "変えない")]), 1),
        row(BarAlways, "bar-always", "操作バー", Words(&[(0, "動かした時だけ"), (1, "いつも")]), 0),
        row(Toasts, "toasts", "画面の文字", Words(&[(1, "出す"), (0, "出さない")]), 1),
        row(MediaKeys, "media-keys", "メディアキー", Words(&[(1, "使う"), (0, "使わない")]), 1),
        // The sheet about NVIDIA's libraries has been on screen. It comes by itself only once.
        row(PartsOffered, "parts-offered", "", DO, 0),
        // They were in use when the viewer wanted them to go, so that happens at the next start.
        row(PartsUnwanted, "parts-unwanted", "", DO, 0),
    ]
};

impl Setting {
    pub fn row(self) -> &'static Row {
        &SETTINGS[self as usize]
    }
}

impl Row {
    /// How a value is written on screen.
    pub fn write(&self, value: i32) -> String {
        match self.values {
            Values::Words(words) => words
                .iter()
                .find(|(known, _)| *known == value)
                .map_or(String::new(), |(_, word)| word.to_string()),
            Values::Number { write, .. } => write(value),
        }
    }

    /// A value of this setting that comes closest to what a file or a finger says.
    fn accept(&self, value: i32) -> Option<i32> {
        match self.values {
            Values::Words(words) => words.iter().any(|(known, _)| *known == value).then_some(value),
            Values::Number { least, most, .. } => Some(value.clamp(least, most)),
        }
    }
}

/// An output device for sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    values: [i32; SETTINGS.len()],
    /// Of the last export.
    pub codec: Codec,
    pub colors: Colors,
    /// Where the sound goes, if not where Windows sends it.
    pub device: Option<Device>,
    /// The family of the subtitles, if not that of the interface.
    pub font: Option<String>,
    pub keys: Keymap,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices {
            values: std::array::from_fn(|index| SETTINGS[index].usual),
            codec: Codec::default(),
            colors: Colors::default(),
            device: None,
            font: None,
            keys: Keymap::default(),
        }
    }
}

impl Choices {
    pub fn get(&self, setting: Setting) -> i32 {
        self.values[setting as usize]
    }

    /// For settings that are on or off.
    pub fn is(&self, setting: Setting) -> bool {
        self.get(setting) != 0
    }

    /// A value that does not exist changes nothing.
    pub fn set(&mut self, setting: Setting, value: i32) {
        if let Some(value) = setting.row().accept(value) {
            self.values[setting as usize] = value;
        }
    }

    #[cfg(test)]
    pub fn with(mut self, setting: Setting, value: i32) -> Choices {
        self.set(setting, value);
        self
    }

    pub fn write(&self, setting: Setting) -> String {
        setting.row().write(self.get(setting))
    }

    /// The value after the present one. The first one follows the last one.
    pub fn next(&self, setting: Setting) -> i32 {
        let value = self.get(setting);
        match setting.row().values {
            Values::Words(words) => {
                let present = words.iter().position(|(known, _)| *known == value).unwrap_or(0);
                words[(present + 1) % words.len()].0
            }
            Values::Number { least, most, step, .. } => {
                if value + step > most {
                    least
                } else {
                    value + step
                }
            }
        }
    }

    /// The value so many steps further. It ends at the first and the last one. A number between two steps goes to the
    /// next whole one first.
    pub fn further(&self, setting: Setting, steps: i32) -> i32 {
        let value = self.get(setting);
        match setting.row().values {
            Values::Words(words) => {
                let present = words.iter().position(|(known, _)| *known == value).unwrap_or(0);
                words[(present as i32 + steps).clamp(0, words.len() as i32 - 1) as usize].0
            }
            Values::Number { least, most, step, .. } => {
                let whole =
                    if steps > 0 { value.div_euclid(step) } else { (value + step - 1).div_euclid(step) };
                ((whole + steps) * step).clamp(least, most)
            }
        }
    }

    /// Take over what somebody else has changed since `before`, except where this one was changed as well.
    pub fn follow(&mut self, before: &Choices, theirs: &Choices) {
        for ((mine, before), theirs) in self.values.iter_mut().zip(before.values).zip(theirs.values) {
            if *mine == before {
                *mine = theirs;
            }
        }
        fn follow<T: PartialEq + Clone>(mine: &mut T, before: &T, theirs: &T) {
            if mine == before {
                *mine = theirs.clone();
            }
        }
        follow(&mut self.codec, &before.codec, &theirs.codec);
        follow(&mut self.colors, &before.colors, &theirs.colors);
        follow(&mut self.device, &before.device, &theirs.device);
        follow(&mut self.font, &before.font, &theirs.font);
        follow(&mut self.keys, &before.keys, &theirs.keys);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_has_its_own_row_and_a_usual_value_that_exists() {
        for (index, row) in SETTINGS.iter().enumerate() {
            assert_eq!(row.setting as usize, index, "{}", row.name);
            assert_eq!(row.accept(row.usual), Some(row.usual), "{}", row.name);
            assert!(!row.write(row.usual).is_empty(), "{}", row.name);
            assert_eq!(SETTINGS.iter().filter(|other| other.name == row.name).count(), 1, "{}", row.name);
        }
    }

    #[test]
    fn values_that_do_not_exist_change_nothing() {
        let mut choices = Choices::default();
        choices.set(Setting::Smooth, 9);
        choices.set(Setting::Boost, 110);
        choices.set(Setting::Volume, 300);
        let values = [Setting::Smooth, Setting::Boost, Setting::Volume].map(|setting| choices.get(setting));
        assert_eq!(values, [2, 100, 100], "a number goes to the nearest end");
    }

    #[test]
    fn steps_end_at_the_ends_and_the_next_one_goes_round() {
        let volume = |value| Choices::default().with(Setting::Volume, value);
        assert_eq!(volume(43).further(Setting::Volume, 1), 45);
        assert_eq!(volume(43).further(Setting::Volume, -1), 40);
        assert_eq!(volume(45).further(Setting::Volume, -1), 40);
        assert_eq!(volume(98).further(Setting::Volume, 1), 100);
        assert_eq!(volume(0).further(Setting::Volume, -1), 0);
        let boost = |value| Choices::default().with(Setting::Boost, value);
        assert_eq!(boost(150).further(Setting::Boost, 1), 200);
        assert_eq!(boost(300).further(Setting::Boost, 1), 300);
        assert_eq!(boost(300).next(Setting::Boost), 100);
        let lifted = Choices::default().with(Setting::Balance, -15);
        assert_eq!([lifted.further(Setting::Balance, 1), lifted.further(Setting::Balance, -1)], [-10, -20]);
    }

    #[test]
    fn two_windows_do_not_undo_each_others_changes() {
        let before = Choices::default();
        let mut mine = before.clone().with(Setting::Jump, 10).with(Setting::Smooth, 3);
        let theirs = before.clone().with(Setting::Smooth, 1).with(Setting::After, after::NEXT);
        mine.follow(&before, &theirs);
        assert_eq!(mine.get(Setting::Jump), 10, "only changed here");
        assert_eq!(mine.get(Setting::After), after::NEXT, "only changed there");
        assert_eq!(mine.get(Setting::Smooth), 3, "changed in both: the one that saves last");
    }
}
