// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The menus as data: what they offer in which state.

use super::super::events::Recent;
use super::super::menu::{Entry, Item, Mark, Menu};
use super::*;
use crate::place::Place;

/// An item as `text [key]`, with `•` or `✓` before it when it is chosen, and in brackets when it is grey.
fn line(entry: &Entry) -> String {
    match entry {
        Entry::Line => "───".into(),
        Entry::Sub { text, .. } => {
            if entry.is_possible() {
                format!("{text} ▸")
            } else {
                format!("({text} ▸)")
            }
        }
        Entry::Item(Item { text, keys, mark, possible, .. }) => {
            let mark = match mark {
                Mark::None => "",
                Mark::Dot => "• ",
                Mark::Tick => "✓ ",
            };
            let keys = if keys.is_empty() { String::new() } else { format!(" [{keys}]") };
            if *possible { format!("{mark}{text}{keys}") } else { format!("({mark}{text}{keys})") }
        }
    }
}

fn lines(entries: &[Entry]) -> Vec<String> {
    entries.iter().map(line).collect()
}

/// The entries behind a way like `映像/合わせ方`.
fn inside(entries: &[Entry], way: &str) -> Vec<Entry> {
    way.split('/').fold(entries.to_vec(), |entries, name| {
        let is_it = |entry: &Entry| matches!(entry, Entry::Sub { text, .. } if text.starts_with(name));
        match entries.iter().find(|entry| is_it(entry)) {
            Some(Entry::Sub { entries, .. }) => entries.clone(),
            _ => panic!("no {name} in {:?}", lines(&entries)),
        }
    })
}

/// The command behind an item.
fn command(entries: &[Entry], text: &str) -> Command {
    let found = entries.iter().find_map(|entry| match entry {
        Entry::Item(item) if item.text == text && item.possible => Some(item.command),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no {text} in {:?}", lines(entries)))
}

impl Rehearsal {
    fn menu(&self, way: &str) -> Vec<String> {
        lines(&inside(&self.ui.main_menu(), way))
    }

    fn choose(&mut self, way: &str, text: &str) -> Vec<Effect> {
        let entries = self.ui.main_menu();
        let entries = if way.is_empty() { entries } else { inside(&entries, way) };
        self.command(command(&entries, text))
    }
}

#[test]
fn a_right_click_opens_the_menu_at_the_pointer() {
    let mut player = Rehearsal::playing();
    let done = player.send(Event::RightClicked(Point::new(500.0, 300.0)));
    let [Effect::OpenMenu(Menu { entries, at, leftwards: false, upwards: false })] = &done[..] else {
        panic!("{done:?}");
    };
    assert_eq!(*at, Point::new(500.0, 300.0));
    assert_eq!(
        lines(entries),
        [
            "開く… [O]",
            "フォルダーを開く…",
            "クリップボードから開く [Ctrl+V]",
            "(最近の動画 ▸)",
            "お気に入り ▸",
            "再生リスト [P]",
            "───",
            "一時停止 [Space]",
            "停止",
            "(前へ [PageUp])",
            "次へ [PageDown]",
            "移動 ▸",
            "速さ ▸",
            "くり返し ▸",
            "終わったら ▸",
            "───",
            "映像 ▸",
            "音声 ▸",
            "字幕 ▸",
            "ウィンドウ ▸",
            "───",
            "画像を保存 [Ctrl+S]",
            "画像をコピー [Ctrl+C]",
            "場面の一覧を保存…",
            "動画に書き出す… [Ctrl+E]",
            "ファイル ▸",
            "───",
            "設定… [Ctrl+,]",
            "終了 [Alt+X]",
        ]
    );
    assert!(!player.is_paused(), "the film goes on");
}

#[test]
fn the_dots_on_the_bar_and_the_menu_key_open_it_too() {
    let mut player = Rehearsal::playing();
    player.move_to(300.0, 300.0);
    let dots = player.ui.bar().menu;
    let done = player.click_on(dots);
    let opens =
        |effect: &Effect| matches!(effect, Effect::OpenMenu(menu) if menu.upwards && menu.at.y < dots.y0);
    assert!(done.iter().any(opens));
    let done = player.key("Menu");
    assert!(done.iter().any(|effect| matches!(effect, Effect::OpenMenu(_))));
}

#[test]
fn without_a_film_most_of_it_is_grey() {
    let player = Rehearsal::window();
    let menu = lines(&player.ui.main_menu());
    let grey: Vec<&str> =
        menu.iter().filter(|line| line.starts_with('(')).map(|line| line.as_str()).collect();
    assert_eq!(
        grey,
        [
            "(最近の動画 ▸)",
            "(お気に入り ▸)",
            "(再生 [Space])",
            "(停止)",
            "(前へ [PageUp])",
            "(次へ [PageDown])",
            "(移動 ▸)",
            "(画像を保存 [Ctrl+S])",
            "(画像をコピー [Ctrl+C])",
            "(場面の一覧を保存…)",
            "(動画に書き出す… [Ctrl+E])",
            "(ファイル ▸)"
        ]
    );
    assert_eq!(player.menu("映像/合わせ方")[0], "• 全体を見せる", "settings can always be chosen");
    assert_eq!(player.menu("映像")[3], "(比較 ▸)");
}

#[test]
fn what_is_chosen_has_a_mark() {
    let mut player = Rehearsal::playing();
    assert_eq!(player.menu("映像/補間"), ["切", "軽い", "• 標準", "高画質"]);
    player.choose("映像/補間", "高画質");
    assert_eq!(player.menu("映像/補間")[3], "• 高画質");
    player.choose("速さ", "1.5倍");
    assert_eq!(player.menu("速さ")[5], "• 1.5倍");
    player.choose("映像/縦横比", "4:3");
    assert_eq!(player.menu("映像/縦横比")[..3], ["動画のまま", "16:9", "• 4:3"]);
    player.choose("映像/回転と反転", "左右を反転");
    assert_eq!(player.menu("映像/回転と反転")[3], "✓ 左右を反転 [Alt+Num 4]");
    player.choose("くり返し", "順番を混ぜる");
    assert_eq!(player.menu("くり返し")[8], "✓ 順番を混ぜる");
    player.choose("", "再生リスト");
    assert!(lines(&player.ui.main_menu()).contains(&"✓ 再生リスト [P]".to_string()));
}

#[test]
fn tracks_chapters_and_films_of_before_are_in_the_menu() {
    let mut player = Rehearsal::playing();
    assert_eq!(player.menu("音声")[..3], ["• 日本語", "英語  Commentary", "音声ファイルを足す…"]);
    assert_eq!(player.menu("字幕")[..3], ["出さない", "• 日本語", "日本語  すべてのせりふ"]);
    assert_eq!(
        player.menu("移動/チャプター"),
        ["• 0:00  はじまり", "0:26  海へ", "1:04  夕立", "1:49  帰り道"]
    );
    player.choose("移動/チャプター", "1:04  夕立");
    assert!((player.seconds() - 64.0).abs() < 0.1);
    let recents = (1..=25).map(|n| {
        let name = format!("{n}.mkv");
        Recent { place: Place::read(&name).unwrap(), name, from: String::new(), width: 100.0 }
    });
    player.send(Event::Memories { recents: recents.collect(), favorites: Vec::new(), computers: Vec::new() });
    let recents = player.menu("最近の動画");
    assert_eq!((recents.len(), recents[19].as_str(), recents[21].as_str()), (22, "20.mkv", "履歴を消す"));
    assert!(player.choose("最近の動画", "履歴を消す").contains(&Effect::ForgetHistory));
}

#[test]
fn delays_and_sizes_say_their_value() {
    let mut player = Rehearsal::playing();
    player.choose("音声/ずれ", "10 ms 遅らせる");
    assert_eq!(player.menu("音声")[5], "ずれ  +10 ms ▸");
    player.choose("音声/ずれ", "元に戻す");
    assert_eq!(player.menu("音声")[5], "ずれ ▸");
    player.choose("字幕/大きさ", "大きく");
    assert!(player.menu("字幕").contains(&"大きさ  110 % ▸".to_string()));
}

#[test]
fn a_device_that_is_gone_stays_named() {
    let mut player = Rehearsal::playing();
    let device = |name: &str| Device { id: name.into(), name: name.into() };
    player.send(Event::Devices(vec![device("DAC"), device("TV")]));
    let done = player.choose("音声/出力先", "TV");
    assert!(done.contains(&Effect::UseDevice(Some("TV".into()))));
    assert_eq!(player.menu("音声/出力先"), ["Windowsの設定に従う", "───", "DAC", "• TV"]);
    player.send(Event::Devices(vec![device("DAC")]));
    assert_eq!(player.menu("音声/出力先")[3], "(• TV（つながっていません）)");
}

#[test]
fn the_keys_in_the_menu_are_those_of_the_layout() {
    let mut player = Rehearsal::playing();
    player.ui.choices.keys.layout = super::super::keys::Layout::Mpc;
    let menu = lines(&player.ui.main_menu());
    assert!(
        menu.contains(&"停止 [.]".to_string()) || menu.contains(&"停止 [Key190]".to_string()),
        "{menu:?}"
    );
    assert!(menu.contains(&"設定… [O]".to_string()));
}

#[test]
fn only_sound_has_nothing_about_pictures() {
    let mut player = Rehearsal::playing_film("song.flac");
    assert_eq!(
        player.menu("映像")[4..9],
        ["───", "(縦横比 ▸)", "合わせ方 ▸", "(拡大と位置 ▸)", "(回転と反転 ▸)"]
    );
    assert!(player.menu("移動")[5].starts_with('('), "no pictures to step through");
    player.send(Event::Facts(Box::default()));
    assert_eq!(player.menu("音声")[0], "(音声はありません)");
}
