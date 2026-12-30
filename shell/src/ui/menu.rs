// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The menus as plain data: the big one behind a right click, and the small ones of the list and the settings. What
//! they offer comes from the state of the interface, and the keys they name from the present layout.

use super::actions::{Command, ListCommand, WindowSize};
use super::choices::{Setting, Values};
use super::ending::Ending;
use super::look::SHAPES;
use super::playlist::{Repeat, SortBy};
use super::scene::Point;
use super::tracks::Shown;
use super::{Ui, words};

/// Longer names lose their middle.
const LONGEST_NAME: usize = 56;
/// More films than this make a menu too long.
pub const RECENTS: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    /// One of several is chosen.
    Dot,
    /// Something is switched on.
    Tick,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A line between two groups.
    Line,
    Item(Item),
    Sub {
        text: String,
        entries: Vec<Entry>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub text: String,
    /// The key that does the same.
    pub keys: String,
    pub mark: Mark,
    pub possible: bool,
    pub command: Command,
}

/// A menu that opens at a place of the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub entries: Vec<Entry>,
    pub at: Point,
    /// It grows to the left and upwards from that place, not to the right and down.
    pub leftwards: bool,
    pub upwards: bool,
}

impl Entry {
    /// Grey when it cannot be done now. A group is grey when all of it is.
    fn when(self, possible: bool) -> Entry {
        match self {
            Entry::Item(item) => Entry::Item(Item { possible: item.possible && possible, ..item }),
            Entry::Sub { text, entries } => {
                Entry::Sub { text, entries: entries.into_iter().map(|entry| entry.when(possible)).collect() }
            }
            Entry::Line => Entry::Line,
        }
    }

    fn marked(self, mark: Mark, on: bool) -> Entry {
        match self {
            Entry::Item(item) if on => Entry::Item(Item { mark, ..item }),
            entry => entry,
        }
    }

    /// One of several choices.
    fn chosen(self, chosen: bool) -> Entry {
        self.marked(Mark::Dot, chosen)
    }

    fn on(self, on: bool) -> Entry {
        self.marked(Mark::Tick, on)
    }

    /// Whether anything in it can be done.
    pub fn is_possible(&self) -> bool {
        match self {
            Entry::Line => false,
            Entry::Item(item) => item.possible,
            Entry::Sub { entries, .. } => entries.iter().any(Entry::is_possible),
        }
    }
}

fn sub(text: impl Into<String>, entries: Vec<Entry>) -> Entry {
    Entry::Sub { text: text.into(), entries }
}

impl Ui {
    pub(super) fn item(&self, text: impl Into<String>, command: Command) -> Entry {
        let keys = self.choices.keys.key_for(command).map_or(String::new(), |key| key.show(self.sign));
        Entry::Item(Item {
            text: words::shortened(&text.into(), LONGEST_NAME),
            keys,
            mark: Mark::None,
            possible: !self.lacks_pictures(command) && !self.is_in_vain(command),
            command,
        })
    }

    /// The values of a setting, with a dot at the present one.
    fn values(&self, setting: Setting) -> Vec<Entry> {
        let Values::Words(words) = setting.row().values else { return Vec::new() };
        let present = self.choices.get(setting);
        let entry = |(value, word): &(i32, &str)| {
            self.item(*word, Command::Set(setting, *value)).chosen(*value == present)
        };
        words.iter().map(entry).collect()
    }

    fn setting(&self, setting: Setting) -> Entry {
        sub(setting.row().label, self.values(setting))
    }

    fn switch(&self, setting: Setting) -> Entry {
        self.item(setting.row().label, Command::Next(setting)).on(self.choices.is(setting))
    }

    /// The menu of the player.
    pub fn main_menu(&self) -> Vec<Entry> {
        use Command as C;
        if self.lacks.is_some() {
            return self.menu_without_films();
        }
        let open = self.is_open();
        vec![
            self.item("開く…", C::Open),
            self.item("フォルダーを開く…", C::OpenFolder),
            self.item("クリップボードから開く", C::OpenClipboard),
            sub("最近の動画", self.recents_menu()),
            sub("お気に入り", self.favorites_menu()),
            self.item("再生リスト", C::TogglePlaylist).on(self.panel.is_open()),
            Entry::Line,
            self.item(if self.playing() { "一時停止" } else { "再生" }, C::TogglePlay).when(open),
            self.item("停止", C::Stop).when(open),
            self.item("前へ", C::Neighbour(-1)).when(self.can_go(-1)),
            self.item("次へ", C::Neighbour(1)).when(self.can_go(1)),
            sub("移動", self.move_menu()).when(open && self.can_jump()),
            sub("速さ", self.speed_menu()),
            sub("くり返し", self.repeat_menu()),
            sub("終わったら", self.after_menu()),
            Entry::Line,
            sub("映像", self.picture_menu()),
            sub("音声", self.sound_menu()),
            sub("字幕", self.subtitles_menu()),
            sub("ウィンドウ", self.window_menu()),
            Entry::Line,
            self.item("画像を保存", C::SavePicture).when(open),
            self.item("画像をコピー", C::CopyPicture).when(open),
            self.item("場面の一覧を保存…", C::ContactSheet).when(self.has_previews()),
            self.item("動画に書き出す…", C::ToggleExport).when(self.can_export() || self.working.is_some()),
            sub("ファイル", self.file_menu()),
            Entry::Line,
            self.item("設定…", C::ToggleSettings).on(self.pages.is_some()),
            self.item("終了", C::Quit),
        ]
    }

    /// The command behind a way through the menu, like `映像/補間/高画質`, if it can be chosen now.
    pub fn find_in_menu(&self, way: &str) -> Option<Command> {
        let mut entries = self.main_menu();
        let mut names = way.split('/').peekable();
        while let Some(name) = names.next() {
            let last = names.peek().is_none();
            let found = entries.into_iter().find(|entry| match entry {
                Entry::Item(item) => last && item.possible && item.text.trim_end_matches('…') == name,
                Entry::Sub { text, .. } => !last && text.starts_with(name),
                Entry::Line => false,
            });
            match found? {
                Entry::Item(item) => return Some(item.command),
                Entry::Sub { entries: inside, .. } => entries = inside,
                Entry::Line => return None,
            }
        }
        None
    }

    pub fn recents_menu(&self) -> Vec<Entry> {
        let recents = self.recents.iter().take(RECENTS).enumerate();
        let mut entries: Vec<Entry> =
            recents.map(|(index, recent)| self.item(&*recent.name, Command::OpenRecent(index))).collect();
        if entries.is_empty() {
            return vec![self.item("まだありません", Command::ForgetHistory).when(false)];
        }
        entries.extend([Entry::Line, self.item("履歴を消す", Command::ForgetHistory)]);
        entries
    }

    fn favorites_menu(&self) -> Vec<Entry> {
        let name = |index: usize| {
            let (name, favorite) = &self.favorites[index];
            format!("{}  {name}", words::clock(favorite.position_ns, 0))
        };
        let all = || 0..self.favorites.len();
        let mut entries = vec![self.item("この場面を登録", Command::AddFavorite).when(self.is_open())];
        if !self.favorites.is_empty() {
            entries.push(Entry::Line);
            entries.extend(all().map(|index| self.item(name(index), Command::OpenFavorite(index))));
            entries.push(Entry::Line);
            let remove = all().map(|index| self.item(name(index), Command::RemoveFavorite(index)));
            entries.push(sub("整理（選ぶと外れます）", remove.collect()));
        }
        entries
    }

    fn move_menu(&self) -> Vec<Entry> {
        use Command as C;
        let seconds = self.choices.get(Setting::Jump);
        let line = |direction| self.tracks.line_beside(self.subtitle_time(), direction).is_some();
        let mut entries = vec![
            self.item("時刻を指定…", C::GoTo),
            self.item("最初へ", C::SeekStart),
            Entry::Line,
            self.item(format!("{seconds}秒戻る"), C::Jump(Setting::Jump, -1)),
            self.item(format!("{seconds}秒進む"), C::Jump(Setting::Jump, 1)),
            self.item("1コマ戻る", C::Step(-1)),
            self.item("1コマ進む", C::Step(1)),
            self.item("前のキーフレームへ", C::SkipKey(-1)),
            self.item("次のキーフレームへ", C::SkipKey(1)),
            self.item("前の字幕へ", C::SubtitleLine(-1)).when(line(-1)),
            self.item("次の字幕へ", C::SubtitleLine(1)).when(line(1)),
        ];
        if !self.chapters.is_empty() {
            let present = self.present_chapter();
            let chapter = |(index, chapter): (usize, &crate::core::Chapter)| {
                let time = words::clock(chapter.start_ns, self.core.duration_ns);
                let name = words::chapter(index, &chapter.title);
                self.item(format!("{time}  {name}"), C::Chapter(index)).chosen(present == Some(index))
            };
            entries.push(Entry::Line);
            entries.push(sub("チャプター", self.chapters.iter().enumerate().map(chapter).collect()));
        }
        entries
    }

    fn speed_menu(&self) -> Vec<Entry> {
        let speeds = [250, 500, 750, 1000, 1250, 1500, 2000, 3000, 4000];
        speeds
            .map(|speed| self.item(words::speed(speed), Command::Speed(speed)).chosen(self.speed == speed))
            .to_vec()
    }

    fn repeat_menu(&self) -> Vec<Entry> {
        use Command as C;
        let repeat =
            |text: &str, repeat| self.item(text, C::Repeat(repeat)).chosen(self.list.repeat == repeat);
        let marks = self.is_open() && self.can_jump();
        vec![
            repeat("しない", Repeat::No),
            repeat("この動画", Repeat::Film),
            repeat("リスト全体", Repeat::List),
            Entry::Line,
            self.item("ここをAに", C::MarkA).when(marks),
            self.item("ここをBに", C::MarkB).when(marks),
            self.item("A-Bを解除", C::ClearMarks).when(self.marks != (None, None)),
            Entry::Line,
            self.item("順番を混ぜる", C::ToggleShuffle).on(self.list.is_mixed()),
        ]
    }

    fn after_menu(&self) -> Vec<Entry> {
        let mut entries = self.values(Setting::After);
        let this_time = self.this_time();
        let once = |ending: Ending| {
            let (chosen, word) = match ending {
                Ending::After(value) => (None, Setting::After.row().write(value)),
                Ending::Power(action) => (Some(action), words::power(action).into()),
            };
            let is_chosen = this_time == Some(ending);
            let command = Command::AtTheEnd(chosen.filter(|_| !is_chosen));
            self.item(format!("今回だけ: {word}"), command).chosen(is_chosen)
        };
        // Only the command line can say this, but the viewer has to see it, and to take it back.
        let ordered = this_time.filter(|ending| matches!(ending, Ending::After(_)));
        let actions = self.abilities.power.iter().map(|action| Ending::Power(*action));
        let endings: Vec<Entry> = ordered.into_iter().chain(actions).map(once).collect();
        if !endings.is_empty() {
            entries.push(Entry::Line);
            entries.extend(endings);
        }
        entries
    }

    fn picture_menu(&self) -> Vec<Entry> {
        use Command as C;
        let compare =
            |(level, word): (u32, &&str)| self.item(*word, C::Compare(level)).chosen(self.compare == level);
        let shape = |(name, shape): &(&str, Option<(u32, u32)>)| {
            self.item(*name, C::Shape(*shape)).chosen(self.look.has_shape(*shape))
        };
        let place = vec![
            self.item("拡大", C::Zoom(1)),
            self.item("縮小", C::Zoom(-1)),
            Entry::Line,
            self.item("幅を広く", C::Stretch(1, 0)),
            self.item("幅を狭く", C::Stretch(-1, 0)),
            self.item("高さを高く", C::Stretch(0, 1)),
            self.item("高さを低く", C::Stretch(0, -1)),
            Entry::Line,
            self.item("左へ", C::Move(-1, 0)),
            self.item("右へ", C::Move(1, 0)),
            self.item("上へ", C::Move(0, -1)),
            self.item("下へ", C::Move(0, 1)),
            self.item("中央へ", C::Center).when(self.look.is_moved()),
            Entry::Line,
            self.item("元に戻す", C::ResetView).when(self.look.is_changed()),
        ];
        // What belongs to the film is grey without one. The settings are for the next one as well.
        let film = self.is_open();
        let mirror = self.look.mirror();
        let turn = vec![
            self.item("左へ90度回す", C::Turn(-1)),
            self.item("右へ90度回す", C::Turn(1)),
            Entry::Line,
            self.item("左右を反転", C::Mirror).on(mirror.sideways),
            self.item("上下を反転", C::Flip).on(mirror.upside_down),
        ];
        let mut entries = vec![
            self.setting(Setting::Smooth),
            self.setting(Setting::Upscale),
            self.setting(Setting::Neural),
            sub(words::COMPARE, (0..).zip(&words::COMPARE_LEVELS).map(compare).collect()).when(film),
            Entry::Line,
            sub("縦横比", SHAPES.iter().map(shape).collect()).when(film),
            self.setting(Setting::Fit),
            sub("拡大と位置", place).when(film),
            sub("回転と反転", turn).when(film),
            Entry::Line,
            self.item("色の調整…", C::ToggleColors).on(self.choices.colors != Default::default()),
            self.setting(Setting::Deinterlace),
        ];
        if self.parts_are_missing() {
            entries.insert(3, self.item("NVIDIAの部品を入れる…", C::ToggleParts));
        }
        let video = self.tracks.video();
        if video.len() > 1 {
            let track = |track: &crate::core::Track| {
                self.item(words::track(track), C::ShowVideoTrack(track.id)).chosen(track.selected)
            };
            entries.push(sub("映像トラック", video.iter().map(track).collect()));
        }
        entries
    }

    fn sound_menu(&self) -> Vec<Entry> {
        use Command as C;
        let track = |track: &crate::core::Track| {
            self.item(self.tracks.name_of(track), C::PlaySoundTrack(track.id)).chosen(track.selected)
        };
        let mut entries: Vec<Entry> = self.tracks.sound().iter().map(track).collect();
        if entries.is_empty() {
            entries.push(self.item("音声はありません", C::AddSound).when(false));
        }
        entries.extend([
            self.item("音声ファイルを足す…", C::AddSound).when(self.is_open()),
            Entry::Line,
            sub("出力先", self.device_menu()),
            self.delay_menu(self.delays.sound, C::SoundDelay, "10 ms").when(self.is_open()),
            self.setting(Setting::Boost),
            self.switch(Setting::EvenSound),
            self.setting(Setting::Channels),
        ]);
        entries
    }

    pub fn device_menu(&self) -> Vec<Entry> {
        let present = self.choices.device.as_ref();
        let usual = self.item("Windowsの設定に従う", Command::UseDevice(None)).chosen(present.is_none());
        let devices = self.devices.iter().enumerate().map(|(index, device)| {
            let chosen = present.is_some_and(|present| present.id == device.id);
            self.item(&*device.name, Command::UseDevice(Some(index))).chosen(chosen)
        });
        let mut entries: Vec<Entry> = [usual, Entry::Line].into_iter().chain(devices).collect();
        // It plays again when it comes back.
        if let Some(gone) = present.filter(|one| self.devices.iter().all(|device| device.id != one.id)) {
            let text = format!("{}（つながっていません）", gone.name);
            entries.push(self.item(text, Command::UseDevice(None)).chosen(true).when(false));
        }
        if entries.len() == 2 {
            entries.pop();
        }
        entries
    }

    /// The languages one can prefer.
    pub fn language_menu(&self, setting: Setting) -> Vec<Entry> {
        self.values(setting)
    }

    pub fn font_menu(&self) -> Vec<Entry> {
        let present = self.choices.font.as_ref();
        let usual = self.item(words::USUAL_FONT, Command::UseFont(None)).chosen(present.is_none());
        let fonts = self.fonts.iter().enumerate().map(|(index, font)| {
            self.item(&**font, Command::UseFont(Some(index))).chosen(present == Some(font))
        });
        [usual, Entry::Line].into_iter().chain(fonts).collect()
    }

    fn delay_menu(&self, now: i32, command: fn(Option<i32>) -> Command, step: &str) -> Entry {
        let title = if now == 0 { "ずれ".to_string() } else { format!("ずれ  {}", words::delay(now)) };
        let entries = vec![
            self.item(format!("{step} 早める"), command(Some(-1))),
            self.item(format!("{step} 遅らせる"), command(Some(1))),
            Entry::Line,
            self.item("元に戻す", command(None)).when(now != 0),
        ];
        sub(title, entries)
    }

    fn subtitles_menu(&self) -> Vec<Entry> {
        use Command as C;
        let shown = self.tracks.shown();
        let open = self.is_open();
        let track = |one: super::tracks::Candidate| {
            self.item(one.name, C::ShowSubtitles(one.shown)).chosen(one.shown == shown)
        };
        let mut entries =
            vec![self.item("出さない", C::ShowSubtitles(Shown::Off)).chosen(shown == Shown::Off).when(open)];
        entries.extend(self.tracks.candidates().into_iter().map(track));
        let numbers = |setting: Setting, more: &str, less: &str| {
            let title = format!("{}  {}", setting.row().label, self.choices.write(setting));
            let changed = self.choices.get(setting) != setting.row().usual;
            sub(
                title,
                vec![
                    self.item(more, C::Change(setting, 1)),
                    self.item(less, C::Change(setting, -1)),
                    Entry::Line,
                    self.item("元に戻す", C::Set(setting, setting.row().usual)).when(changed),
                ],
            )
        };
        entries.extend([
            self.item("字幕ファイルを足す…", C::AddSubtitles).when(open),
            Entry::Line,
            self.delay_menu(self.delays.subtitles, C::SubtitleDelay, "100 ms").when(open),
            numbers(Setting::SubtitleSize, "大きく", "小さく"),
            numbers(Setting::SubtitleRaise, "上へ", "下へ"),
        ]);
        entries
    }

    fn window_menu(&self) -> Vec<Entry> {
        use Command as C;
        let picture = self.is_open() && self.core.video.0 > 0;
        let share = |percent| {
            self.item(format!("{percent} %"), C::WindowSize(WindowSize::Share(percent))).when(picture)
        };
        vec![
            self.item("全画面", C::ToggleFullscreen).on(self.fullscreen),
            share(50),
            share(100),
            share(200),
            self.item("画面に合わせる", C::WindowSize(WindowSize::Fit)).when(picture),
            Entry::Line,
            self.setting(Setting::OnTop),
            self.item("枠を消す", C::ToggleFrame).on(!self.framed),
        ]
    }

    fn file_menu(&self) -> Vec<Entry> {
        use Command as C;
        let there = self.film.is_some();
        let file = self.film.as_ref().is_some_and(|film| film.place.file().is_some());
        vec![
            self.item("情報", C::ToggleInfo).when(self.is_open()),
            self.item("場所を開く", C::ShowInFolder).when(file),
            self.item("開き直す", C::Reopen).when(there),
            self.item("ごみ箱へ…", C::Recycle).when(file),
            self.item("閉じる", C::CloseFilm).when(there),
        ]
    }

    /// The three dots of the list.
    pub fn list_menu(&self) -> Vec<Entry> {
        let list = |text: &str, command| self.item(text, Command::List(command));
        let sort = |text: &str, by| list(text, ListCommand::Sort(by));
        let any = self.list.len() > 0;
        let several = self.list.len() > 1;
        let missing = self.list.films().iter().any(|(_, film)| film.missing);
        vec![
            list("ファイルを足す…", ListCommand::AddFiles),
            list("フォルダーを足す…", ListCommand::AddFolder),
            list("リストを開く…", ListCommand::OpenList),
            list("リストを保存…", ListCommand::SaveList).when(any),
            Entry::Line,
            sub(
                "並べ替え",
                vec![
                    sort("名前", SortBy::Name),
                    sort("場所", SortBy::Folder),
                    sort("日付", SortBy::Date),
                    sort("長さ", SortBy::Length),
                    Entry::Line,
                    list("逆にする", ListCommand::Reverse),
                    list("混ぜる", ListCommand::Mix),
                ],
            )
            .when(several),
            Entry::Line,
            list("見つからない動画を外す", ListCommand::RemoveMissing).when(missing),
            list("全部外す", ListCommand::Clear).when(any),
            Entry::Line,
            self.switch(Setting::KeepList),
        ]
    }

    /// A right click on the films that are chosen in the list.
    pub fn row_menu(&self, one_file: bool) -> Vec<Entry> {
        let list = |text: &str, command| self.item(text, Command::List(command));
        vec![
            list("再生", ListCommand::PlayChosen),
            list("次に再生", ListCommand::ChosenNext),
            list("場所を開く", ListCommand::ShowChosenInFolder).when(one_file),
            list("リストから外す", ListCommand::RemoveChosen),
        ]
    }
}
