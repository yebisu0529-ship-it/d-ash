// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Everything the viewer can ask for, and the one table that gives it a name and keys. Keys, menu, settings window,
//! and `docs/MPC.md` all go through [`ACTIONS`].

use super::choices::Setting;
use super::playlist::{Repeat, SortBy};
use super::tracks::Shown;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    // Files.
    Open,
    OpenFolder,
    OpenClipboard,
    /// One of the films that were open lately.
    OpenRecent(usize),
    ForgetHistory,
    /// The menu of films that were open lately.
    ShowRecents,
    /// The list of the last session.
    OpenLastList,
    Reopen,
    CloseFilm,
    /// Ask whether the film may go into the recycle bin.
    Recycle,
    ToggleInfo,
    ShowInFolder,
    SavePicture,
    CopyPicture,
    ContactSheet,
    /// Open or close the sheet of the export.
    ToggleExport,
    /// The sheet about NVIDIA's libraries.
    ToggleParts,
    AddFavorite,
    OpenFavorite(usize),
    RemoveFavorite(usize),
    Quit,

    // Playing.
    TogglePlay,
    Play,
    Pause,
    Stop,
    Slower,
    Faster,
    /// Permille.
    Speed(u32),
    Repeat(Repeat),
    ToggleRepeat,
    ToggleShuffle,
    MarkA,
    MarkB,
    ClearMarks,
    /// A, then B, then neither.
    NextMark,
    /// What Windows does after the last film, this time only.
    AtTheEnd(Option<PowerAction>),
    TogglePlaylist,
    List(ListCommand),

    // Moving through the film.
    /// By the seconds that one of the three settings says, in a direction.
    Jump(Setting, i32),
    SeekStart,
    SeekNearEnd,
    Step(i32),
    SkipKey(i32),
    SubtitleLine(i32),
    /// The chapter before or after, else the film.
    Neighbour(i32),
    NeighbourFilm(i32),
    Chapter(usize),
    GoTo,

    // Settings.
    Set(Setting, i32),
    /// The next value. The first one follows the last one.
    Next(Setting),
    /// So many steps further.
    Change(Setting, i32),

    // The picture.
    /// 0 off, 1 side by side, 2 the original.
    Compare(u32),
    ToggleSplit,
    HoldOriginal(bool),
    /// Width to height, or that of the film.
    Shape(Option<(u32, u32)>),
    NextShape,
    Zoom(i32),
    /// Steps by which the picture gets wider and higher on screen.
    Stretch(i32, i32),
    /// Steps to the right and down.
    Move(i32, i32),
    Center,
    ResetView,
    /// Quarter turns clockwise.
    Turn(i32),
    Mirror,
    Flip,
    ToggleColors,
    ShowVideoTrack(i32),

    // Sound and subtitles.
    ToggleMute,
    PlaySoundTrack(i32),
    NextSoundTrack(i32),
    /// Steps of 10 ms, or none at all.
    SoundDelay(Option<i32>),
    /// A device from the list, or the usual one of Windows.
    UseDevice(Option<usize>),
    AddSound,
    ShowSubtitles(Shown),
    NextSubtitles(i32),
    ToggleSubtitles,
    /// Steps of 100 ms, or none at all.
    SubtitleDelay(Option<i32>),
    UseFont(Option<usize>),
    AddSubtitles,

    // The window.
    ToggleFullscreen,
    /// Start the export while its sheet is open, else switch full screen.
    Enter,
    /// Close what is open, else leave full screen.
    Escape,
    WindowSize(WindowSize),
    ToggleFrame,
    ToggleOnTop,
    /// Stop and get out of sight.
    Hide,
    ShowMenu,
    ToggleSettings,
    ToggleStats,
    ShowName,
    ShowTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    Sleep,
    Hibernate,
    ShutDown,
    SignOut,
    Lock,
    MonitorOff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowSize {
    /// The picture gets so many percent of the film's own pixels.
    Share(u32),
    /// As large as the work area allows.
    Fit,
    /// The same, but never smaller than now.
    FitLarger,
    /// So many steps larger or smaller.
    Steps(i32),
}

impl Command {
    /// Whether it still means something on a PC that cannot play anything.
    pub(super) fn works_without_films(self) -> bool {
        use Command::*;
        matches!(
            self,
            ToggleSettings
                | Quit
                | ShowMenu
                | ToggleFullscreen
                | Enter
                | Escape
                | Hide
                | ToggleFrame
                | ToggleOnTop
                | Set(..)
                | Next(_)
                | Change(..)
                | ToggleMute
                | UseDevice(_)
                | UseFont(_)
        )
    }

    /// Whether it does something with the pictures of the open film, which a file with only sound does not have.
    pub(super) fn needs_pictures(self) -> bool {
        use Command::*;
        matches!(
            self,
            SavePicture
                | CopyPicture
                | ContactSheet
                | ToggleExport
                | Step(_)
                | SkipKey(_)
                | Next(Setting::Smooth | Setting::Upscale | Setting::Neural)
                | Compare(_)
                | ToggleSplit
                | HoldOriginal(true)
                | Shape(_)
                | NextShape
                | Zoom(_)
                | Stretch(..)
                | Move(..)
                | Center
                | ResetView
                | Turn(_)
                | Mirror
                | Flip
        )
    }
}

/// What the playlist can do with its films. "Chosen" are those that are selected in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListCommand {
    PlayChosen,
    /// Behind the one that plays.
    ChosenNext,
    ShowChosenInFolder,
    RemoveChosen,
    AddFiles,
    AddFolder,
    OpenList,
    SaveList,
    Sort(SortBy),
    Reverse,
    Mix,
    RemoveMissing,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    File,
    Play,
    Move,
    Picture,
    Sound,
    Subtitles,
    Window,
}

impl Group {
    pub const ALL: [Group; 7] = {
        use Group::*;
        [File, Play, Move, Picture, Sound, Subtitles, Window]
    };

    pub fn label(self) -> &'static str {
        match self {
            Group::File => "ファイル",
            Group::Play => "再生",
            Group::Move => "移動",
            Group::Picture => "映像",
            Group::Sound => "音声",
            Group::Subtitles => "字幕",
            Group::Window => "ウィンドウ",
        }
    }
}

pub struct Action {
    /// In the settings file and in `docs/MPC.md`.
    pub name: &'static str,
    pub label: &'static str,
    pub group: Group,
    pub command: Command,
    /// A key that is held goes on doing it.
    pub repeats: bool,
    /// Its keys in the two layouts, spelled as [`super::keys::Chord::read`] wants them, with blanks between them.
    pub koma: &'static str,
    pub mpc: &'static str,
}

const fn once(
    name: &'static str,
    label: &'static str,
    group: Group,
    command: Command,
    koma: &'static str,
    mpc: &'static str,
) -> Action {
    Action { name, label, group, command, repeats: false, koma, mpc }
}

const fn step(
    name: &'static str,
    label: &'static str,
    group: Group,
    command: Command,
    koma: &'static str,
    mpc: &'static str,
) -> Action {
    Action { repeats: true, ..once(name, label, group, command, koma, mpc) }
}

pub static ACTIONS: &[Action] = {
    use Command as C;
    use Group::*;
    use WindowSize::{Fit, FitLarger, Share, Steps};
    &[
        once("open", "開く", File, C::Open, "O Ctrl+O", "Ctrl+O Ctrl+Q"),
        once("open-folder", "フォルダーを開く", File, C::OpenFolder, "", ""),
        once("open-clipboard", "クリップボードから開く", File, C::OpenClipboard, "Ctrl+V", "Ctrl+V"),
        once("history", "最近の動画", File, C::ShowRecents, "", ""),
        once("favorite", "この場面をお気に入りに登録", File, C::AddFavorite, "Ctrl+D", "Shift+Q"),
        once("reopen", "開き直す", File, C::Reopen, "F5", "Ctrl+E"),
        once("close-film", "閉じる", File, C::CloseFilm, "Ctrl+W", "Ctrl+C"),
        once("recycle", "ごみ箱へ", File, C::Recycle, "", "Delete"),
        once("info", "情報", File, C::ToggleInfo, "Shift+F10", "Shift+F10"),
        once("show-in-folder", "場所を開く", File, C::ShowInFolder, "Ctrl+Shift+F10", "Ctrl+Shift+F10"),
        once("save-picture", "画像を保存", File, C::SavePicture, "Ctrl+S", "Alt+I F5"),
        once("copy-picture", "画像をコピー", File, C::CopyPicture, "Ctrl+C", ""),
        once("contact-sheet", "場面の一覧を保存", File, C::ContactSheet, "", ""),
        once("export", "動画に書き出す", File, C::ToggleExport, "Ctrl+E", "Ctrl+Shift+E"),
        once("quit", "終了", File, C::Quit, "Alt+X Ctrl+Q", "Alt+X"),
        once("play", "再生 / 一時停止", Play, C::TogglePlay, "Space K", "Space"),
        once("stop", "止めて最初へ", Play, C::Stop, "", "."),
        step("slower", "遅く", Play, C::Slower, "[ Ctrl+Down", "Ctrl+Down"),
        step("faster", "速く", Play, C::Faster, "] Ctrl+Up", "Ctrl+Up"),
        // A Japanese keyboard has the backslash twice, as ¥ and as ろ.
        once("normal-speed", "ふつうの速さ", Play, C::Speed(1000), "\\ Oem102 Ctrl+R", "Ctrl+R"),
        once("repeat", "この動画をくり返す", Play, C::ToggleRepeat, "L", ""),
        once("marks", "A-Bくり返し（A、B、解除の順）", Play, C::NextMark, "R", ""),
        once("mark-a", "ここをAに", Play, C::MarkA, "", "["),
        once("mark-b", "ここをBに", Play, C::MarkB, "", "]"),
        once("clear-marks", "A-Bを解除", Play, C::ClearMarks, "", ""),
        once("shuffle", "順番を混ぜる", Play, C::ToggleShuffle, "", ""),
        once("after-film", "終わったら", Play, C::Next(Setting::After), "", ""),
        once("playlist", "再生リスト", Play, C::TogglePlaylist, "P Ctrl+7", "Ctrl+7"),
        step("back", "戻る", Move, C::Jump(Setting::Jump, -1), "Left", "Left"),
        step("forward", "進む", Move, C::Jump(Setting::Jump, 1), "Right", "Right"),
        step("back-small", "少し戻る", Move, C::Jump(Setting::JumpSmall, -1), "Shift+Left", ""),
        step("forward-small", "少し進む", Move, C::Jump(Setting::JumpSmall, 1), "Shift+Right", ""),
        step("back-large", "大きく戻る", Move, C::Jump(Setting::JumpLarge, -1), "Ctrl+Left", ""),
        step("forward-large", "大きく進む", Move, C::Jump(Setting::JumpLarge, 1), "Ctrl+Right", ""),
        step("step-back", "1コマ戻る", Move, C::Step(-1), ",", "Ctrl+Left"),
        step("step-forward", "1コマ進む", Move, C::Step(1), ".", "Ctrl+Right"),
        step("key-back", "前のキーフレームへ", Move, C::SkipKey(-1), "Ctrl+Shift+Left", "Shift+Left"),
        step("key-forward", "次のキーフレームへ", Move, C::SkipKey(1), "Ctrl+Shift+Right", "Shift+Right"),
        step("line-back", "前の字幕へ", Move, C::SubtitleLine(-1), "Y", "Y"),
        step("line-forward", "次の字幕へ", Move, C::SubtitleLine(1), "Shift+Y", "U"),
        once("previous", "前へ（チャプター、なければ動画）", Move, C::Neighbour(-1), "PageUp", "PageUp"),
        once("next", "次へ（チャプター、なければ動画）", Move, C::Neighbour(1), "PageDown", "PageDown"),
        once("previous-film", "前の動画へ", Move, C::NeighbourFilm(-1), "Ctrl+PageUp", "Ctrl+PageUp"),
        once("next-film", "次の動画へ", Move, C::NeighbourFilm(1), "Ctrl+PageDown", "Ctrl+PageDown"),
        once("start", "最初へ", Move, C::SeekStart, "Home", "Home"),
        once("end", "終わりの5秒前へ", Move, C::SeekNearEnd, "End", "End"),
        once("go-to", "時刻を指定", Move, C::GoTo, "Ctrl+G", "Ctrl+G"),
        once("smooth", "補間", Picture, C::Next(Setting::Smooth), "S", "F6"),
        once("upscale", "超解像", Picture, C::Next(Setting::Upscale), "U", "F7"),
        once("neural", "DLSS 5", Picture, C::Next(Setting::Neural), "D", "F8"),
        once("compare", "左右で比べる", Picture, C::ToggleSplit, "V", "F9"),
        once("original", "元の映像（押している間）", Picture, C::HoldOriginal(true), "C", "C"),
        once("next-shape", "縦横比", Picture, C::NextShape, "", ""),
        once("next-fit", "合わせ方", Picture, C::Next(Setting::Fit), "", ""),
        step("zoom-in", "拡大", Picture, C::Zoom(1), "Num9", "Num9"),
        step("zoom-out", "縮小", Picture, C::Zoom(-1), "Num1", "Num1"),
        step("wider", "幅を広く", Picture, C::Stretch(1, 0), "Num6", "Num6"),
        step("narrower", "幅を狭く", Picture, C::Stretch(-1, 0), "Num4", "Num4"),
        step("taller", "高さを高く", Picture, C::Stretch(0, 1), "Num8", "Num8"),
        step("flatter", "高さを低く", Picture, C::Stretch(0, -1), "Num2", "Num2"),
        once("view-reset", "拡大と位置を元に戻す", Picture, C::ResetView, "Num5", "Num5"),
        step("move-left", "左へ動かす", Picture, C::Move(-1, 0), "Ctrl+Num4", "Ctrl+Num4"),
        step("move-right", "右へ動かす", Picture, C::Move(1, 0), "Ctrl+Num6", "Ctrl+Num6"),
        step("move-up", "上へ動かす", Picture, C::Move(0, -1), "Ctrl+Num8", "Ctrl+Num8"),
        step("move-down", "下へ動かす", Picture, C::Move(0, 1), "Ctrl+Num2", "Ctrl+Num2"),
        step("move-up-left", "左上へ動かす", Picture, C::Move(-1, -1), "Ctrl+Num7", "Ctrl+Num7"),
        step("move-up-right", "右上へ動かす", Picture, C::Move(1, -1), "Ctrl+Num9", "Ctrl+Num9"),
        step("move-down-left", "左下へ動かす", Picture, C::Move(-1, 1), "Ctrl+Num1", "Ctrl+Num1"),
        step("move-down-right", "右下へ動かす", Picture, C::Move(1, 1), "Ctrl+Num3", "Ctrl+Num3"),
        once("view-center", "中央へ", Picture, C::Center, "Ctrl+Num5", "Ctrl+Num5"),
        once("turn-left", "左へ90度回す", Picture, C::Turn(-1), "Alt+Num1", "Alt+Num1"),
        once("turn-right", "右へ90度回す", Picture, C::Turn(1), "Alt+Num3", "Alt+Num3"),
        once("flip", "上下を反転", Picture, C::Flip, "Alt+Num8 Alt+Num2", "Alt+Num8 Alt+Num2"),
        once("mirror", "左右を反転", Picture, C::Mirror, "Alt+Num4 Alt+Num6", "Alt+Num4 Alt+Num6"),
        once("colors", "色の調整", Picture, C::ToggleColors, "", ""),
        step("louder", "音量を上げる", Sound, C::Change(Setting::Volume, 1), "Up", "Up"),
        step("quieter", "音量を下げる", Sound, C::Change(Setting::Volume, -1), "Down", "Down"),
        once("mute", "消音", Sound, C::ToggleMute, "M", "Ctrl+M"),
        step("boost-more", "増幅を上げる", Sound, C::Change(Setting::Boost, 1), "Shift+Up", "Shift+Up"),
        step("boost-less", "増幅を下げる", Sound, C::Change(Setting::Boost, -1), "Shift+Down", "Shift+Down"),
        once("even-sound", "音量をそろえる", Sound, C::Next(Setting::EvenSound), "", ""),
        once("channels", "チャンネル", Sound, C::Next(Setting::Channels), "", ""),
        once("next-sound", "次の音声", Sound, C::NextSoundTrack(1), "A", "A"),
        once("previous-sound", "前の音声", Sound, C::NextSoundTrack(-1), "Shift+A", "Shift+A"),
        step("sound-earlier", "音を早める", Sound, C::SoundDelay(Some(-1)), "Num-", "Num-"),
        step("sound-later", "音を遅らせる", Sound, C::SoundDelay(Some(1)), "Num+", "Num+"),
        once("add-sound", "音声ファイルを足す", Sound, C::AddSound, "", ""),
        once("subtitles", "字幕を出す / 消す", Subtitles, C::ToggleSubtitles, "W", "W"),
        once("next-subtitles", "次の字幕", Subtitles, C::NextSubtitles(1), "B", "S"),
        once("previous-subtitles", "前の字幕", Subtitles, C::NextSubtitles(-1), "Shift+B", "Shift+S"),
        step("subtitles-earlier", "字幕を早める", Subtitles, C::SubtitleDelay(Some(-1)), "F1", "F1"),
        step("subtitles-later", "字幕を遅らせる", Subtitles, C::SubtitleDelay(Some(1)), "F2", "F2"),
        step(
            "subtitles-smaller",
            "字幕を小さく",
            Subtitles,
            C::Change(Setting::SubtitleSize, -1),
            "Ctrl+Num-",
            "Ctrl+Num-",
        ),
        step(
            "subtitles-larger",
            "字幕を大きく",
            Subtitles,
            C::Change(Setting::SubtitleSize, 1),
            "Ctrl+Num+",
            "Ctrl+Num+",
        ),
        step(
            "subtitles-down",
            "字幕を下へ",
            Subtitles,
            C::Change(Setting::SubtitleRaise, -1),
            "Ctrl+Shift+Num-",
            "Ctrl+Shift+Num-",
        ),
        step(
            "subtitles-up",
            "字幕を上へ",
            Subtitles,
            C::Change(Setting::SubtitleRaise, 1),
            "Ctrl+Shift+Num+",
            "Ctrl+Shift+Num+",
        ),
        once("add-subtitles", "字幕ファイルを足す", Subtitles, C::AddSubtitles, "Ctrl+L", "Ctrl+L"),
        once("full-screen", "全画面", Window, C::ToggleFullscreen, "F Alt+Enter F11", "Alt+Enter F11"),
        once("enter", "全画面、または開いている面の決定", Window, C::Enter, "Enter", ""),
        once("escape", "閉じる、全画面をやめる", Window, C::Escape, "Esc", "Esc"),
        once("window-25", "窓を25 %に", Window, C::WindowSize(Share(25)), "Alt+`", "Alt+`"),
        once("window-50", "窓を50 %に", Window, C::WindowSize(Share(50)), "Alt+1", "Alt+1"),
        once("window-100", "窓を100 %に", Window, C::WindowSize(Share(100)), "Alt+2", "Alt+2"),
        once("window-200", "窓を200 %に", Window, C::WindowSize(Share(200)), "Alt+3", "Alt+3"),
        once("window-fit", "窓を画面に合わせる", Window, C::WindowSize(Fit), "Alt+4", "Alt+4"),
        once(
            "window-fit-larger",
            "窓を画面に合わせる（大きくする時だけ）",
            Window,
            C::WindowSize(FitLarger),
            "Alt+5",
            "Alt+5",
        ),
        step("window-larger", "窓を大きく", Window, C::WindowSize(Steps(1)), "", ""),
        step("window-smaller", "窓を小さく", Window, C::WindowSize(Steps(-1)), "", ""),
        once("on-top", "いつも手前", Window, C::ToggleOnTop, "Ctrl+A T", "Ctrl+A"),
        once("frame", "枠を消す", Window, C::ToggleFrame, "Ctrl+0", "Ctrl+0"),
        once("hide", "止めて最小化", Window, C::Hide, "", "B"),
        once("menu", "メニュー", Window, C::ShowMenu, "Menu", "Menu"),
        once("settings", "設定", Window, C::ToggleSettings, "Ctrl+,", "O"),
        once("stats", "数値の表示", Window, C::ToggleStats, "I", "Ctrl+J Ctrl+4"),
        once("show-name", "動画の名前を出す", Window, C::ShowName, "N", "N"),
        once("show-time", "時刻を出す", Window, C::ShowTime, "Ctrl+I", "Ctrl+I"),
    ]
};

pub fn named(name: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|action| action.name == name)
}

/// The table as `--actions` prints it: name, label, and the keys of both layouts, with tabulators between them.
pub fn as_text() -> String {
    ACTIONS
        .iter()
        .map(|action| format!("{}\t{}\t{}\t{}\n", action.name, action.label, action.koma, action.mpc))
        .collect()
}
