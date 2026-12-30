// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! NVIDIA's libraries: the sheet about them, how they come, and what the settings say.

use super::super::pages::Page;
use super::super::parts::PartsPress;
use super::*;
use crate::core::Opt;
use crate::parts::{RUNTIME, TERMS, Terms};
use crate::ui::events::{PartsEvent, Refusal};
use crate::ui::export::ExportEvent;

const ALL: u64 = 622_000_000;
const BAR_WORDS: [&str; 3] = ["補間", "超解像", "DLSS 5"];

impl Rehearsal {
    /// A window of this size with nothing in it, on a PC without the libraries.
    fn without_parts(w: f32, h: f32) -> Rehearsal {
        let file = DemoFile { with_parts: false, ..DemoFile::default() };
        Rehearsal::new(Rc::new(RoughMeasure), sign, Size { w, h }, 1.0, file)
    }

    /// The program has looked into the folder.
    fn miss(&mut self, missing: u64) {
        self.send(Event::Parts(PartsEvent::Found { missing, removable: true, runtime: true }));
    }

    /// As if the sheet had come by itself some day, with a film that plays now.
    fn without_parts_playing() -> Rehearsal {
        let mut player = Rehearsal::without_parts(1600.0, 900.0);
        player.miss(ALL);
        player.key("Esc");
        player.open("film.mkv");
        player.wait(2120);
        player
    }

    fn sheet(&self) -> String {
        self.text(LayerId::Sheet)
    }

    fn sheet_is_open(&self) -> bool {
        self.ui.parts_places().is_some()
    }

    fn place_of(&self, press: PartsPress) -> Point {
        let places = self.ui.parts_places().expect("the sheet is open");
        let Rect { x0, y0, x1, y1 } = places.area;
        let points = (y0 as i32..y1 as i32)
            .step_by(4)
            .flat_map(|y| (x0 as i32..x1 as i32).step_by(8).map(move |x| (x, y)));
        let mut points = points.map(|(x, y)| Point::new(x as f32, y as f32));
        points
            .find(|at| places.press_at(*at) == Some(press))
            .unwrap_or_else(|| panic!("no {press:?} on the sheet"))
    }

    fn press_part(&mut self, press: PartsPress) -> Vec<Effect> {
        let at = self.place_of(press);
        self.click(at.x + 1.0, at.y + 1.0)
    }

    fn progress(&mut self, done: u64) {
        self.send(Event::Parts(PartsEvent::Progress { done, of: ALL }));
    }

    fn line(&self) -> String {
        self.text(LayerId::Working)
    }
}

// When the sheet comes.

#[test]
fn it_comes_by_itself_once() {
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.wait(1000);
    assert!(!player.sheet_is_open(), "nobody has looked yet");
    player.miss(ALL);
    let text = player.sheet();
    for part in [
        "補間、超解像、DLSS 5",
        "直接ダウンロード",
        "622 MB",
        "約830 MB（入れるときは1.4 GB）",
        "同意して入れる",
        "あとで",
    ] {
        assert!(text.contains(part), "{part} is missing in {text}");
    }
    assert!(!player.text(LayerId::Center).contains("ドロップ"), "one thing at a time");

    assert!(player.press_part(PartsPress::Later).is_empty(), "nothing is loaded");
    assert!(!player.sheet_is_open() && player.shows(LayerId::Center));
    player.wait(5000);
    player.miss(ALL);
    assert!(!player.sheet_is_open(), "it has been there");

    // The next start knows that.
    let choices = player.ui.choices().clone();
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.ui.choices = choices;
    player.miss(ALL);
    player.wait(5000);
    assert!(!player.sheet_is_open());
}

#[test]
fn nobody_sees_it_who_has_everything() {
    let mut player = Rehearsal::window();
    player.miss(0);
    player.wait(1000);
    assert!(!player.sheet_is_open());
    player.command(Command::ToggleParts);
    assert!(!player.sheet_is_open());
}

#[test]
fn it_never_comes_in_front_of_a_film() {
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.open("film.mkv");
    player.miss(ALL);
    player.wait(3000);
    assert!(!player.sheet_is_open());
    player.key("Space");
    player.wait(5000);
    assert!(!player.sheet_is_open(), "a pause is not the end");
    player.command(Command::CloseFilm);
    assert!(player.sheet_is_open(), "the film is closed");
}

#[test]
fn it_comes_when_the_film_has_been_over_for_a_moment() {
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.open("film.mkv");
    player.miss(ALL);
    player.wait(1000);
    player.command(Command::SeekNearEnd);
    let steps = (0..1000).take_while(|_| {
        player.wait(10);
        !player.ui.ended()
    });
    assert!(steps.count() < 1000, "the film does not end");
    player.wait(1000);
    assert!(!player.sheet_is_open(), "the last picture is still being looked at");
    let next = player.ui.next_change().unwrap() - player.now();
    assert!(next <= SECOND, "the program wakes up in time, not in {next} ns");
    player.wait(1100);
    assert!(player.sheet_is_open());

    // It does not come when the next film begins.
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.give(&["1.mkv", "2.mkv"]);
    player.miss(ALL);
    player.wait(1000);
    player.command(Command::SeekNearEnd);
    player.wait(12_000);
    assert_eq!(player.film(), "2.mkv");
    assert!(!player.sheet_is_open());
}

#[test]
fn a_struck_through_word_and_its_key_lead_to_it() {
    let mut player = Rehearsal::without_parts_playing();
    player.move_to(800.0, 400.0);
    let struck = |player: &Rehearsal| {
        let word = |op: &Op| match op {
            Op::Text(text) if text.struck => Some(text.spans[0].text.clone()),
            _ => None,
        };
        player.layer(LayerId::Bar).ops.iter().filter_map(word).collect::<Vec<_>>()
    };
    assert_eq!(struck(&player), BAR_WORDS, "also what is switched off or not needed now");
    for (index, key) in ["S", "U", "D"].into_iter().enumerate() {
        let chosen = player.ui.choices().clone();
        player.key(key);
        assert!(player.sheet_is_open(), "{key}");
        player.key("Esc");
        assert!(!player.sheet_is_open());
        player.move_to(800.0, 850.0);
        let word = player.ui.bar().words.unwrap()[index];
        player.click_on(word);
        assert!(player.sheet_is_open(), "{}", BAR_WORDS[index]);
        assert!(player.ui.choices() == &chosen, "nothing is switched that does nothing");
        player.key("Esc");
    }

    // A level from the menu is kept for later, and in the settings nothing gets in the way.
    player.command(Command::Set(Setting::Smooth, 3));
    assert!(player.sheet_is_open() && player.ui.choices().get(Setting::Smooth) == 3);
    player.key("Ctrl+,");
    player.key("Esc");
    player.ui.show_page(Page::Picture);
    player.press_word("強め");
    assert!(player.ui.shows_settings() && player.ui.choices().get(Setting::Upscale) == 2);

    // With the libraries they do what they always do.
    let mut player = Rehearsal::playing();
    player.miss(0);
    player.move_to(800.0, 400.0);
    assert!(struck(&player).is_empty());
    let before = player.ui.choices().get(Setting::Smooth);
    player.key("S");
    assert!(!player.sheet_is_open() && player.ui.choices().get(Setting::Smooth) != before);
}

#[test]
fn an_export_can_do_without_them_and_says_what_it_cannot() {
    let mut player = Rehearsal::without_parts_playing();
    player.command(Command::ToggleExport);
    let word =
        |player: &Rehearsal, row: usize, word: usize| player.ui.export_places().unwrap().rows[row].1[word];
    for (row, index) in [(0, 1), (1, 1), (2, 2)] {
        let place = word(&player, row, index);
        assert!(player.click_on(place).is_empty() && player.sheet_is_open(), "row {row}");
        player.key("Esc");
        player.command(Command::ToggleExport);
    }
    player.click_on(word(&player, 3, 1));
    assert!(!player.sheet_is_open(), "HEVC needs nothing");
    let done = player.command(Command::Enter);
    let [Effect::Export { recipe, .. }] = &done[..] else { panic!("{done:?}") };
    assert_eq!((recipe.size, recipe.rate, recipe.neural), (0, 0, 0));
}

#[test]
fn the_menu_has_it_as_long_as_something_is_missing() {
    let named = |player: &Rehearsal| format!("{:?}", player.ui.main_menu()).contains("NVIDIAの部品");
    let mut player = Rehearsal::without_parts_playing();
    assert!(named(&player));
    player.command(Command::ToggleParts);
    assert!(player.sheet_is_open());
    player.command(Command::ToggleParts);
    assert!(!player.sheet_is_open());
    player.send(Event::Parts(PartsEvent::Arrived { runtime: true }));
    assert!(!named(&player));
}

// What is on it.

#[test]
fn every_text_that_is_agreed_to_can_be_read_first() {
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.miss(ALL);
    for terms in &TERMS {
        assert!(player.sheet().contains(terms.name));
        assert_eq!(player.press_part(PartsPress::Read(*terms)), [Effect::OpenPage(terms.address)]);
        assert!(player.sheet_is_open(), "it waits for the answer");
    }
}

#[test]
fn only_agreeing_starts_it() {
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.miss(ALL);
    for key in ["Enter", "Space", "S"] {
        assert!(!player.key(key).contains(&Effect::FetchParts), "{key}");
    }
    player.command(Command::ToggleParts);
    if !player.sheet_is_open() {
        player.command(Command::ToggleParts);
    }
    assert_eq!(player.press_part(PartsPress::Agree), [Effect::FetchParts]);
    assert!(player.sheet().contains("0 / 622 MB"), "{}", player.sheet());
}

#[test]
fn the_film_goes_on_while_they_come() {
    let mut player = Rehearsal::without_parts_playing();
    player.key("S");
    player.press_part(PartsPress::Agree);
    player.progress(311_000_000);
    assert!(player.sheet().contains("311 / 622 MB"));
    assert!(player.line().is_empty(), "the sheet says it already");

    // Without the sheet a line says it, as long as the bar is there.
    let before = player.seconds();
    player.key("Esc");
    player.move_to(800.0, 400.0);
    player.wait(1000);
    assert!(player.seconds() > before + 0.9);
    assert!(player.line().contains("311 / 622 MB"), "{}", player.line());
    player.wait(4000);
    assert!(!player.shows(LayerId::Working), "only the film is on screen");

    // A click on the line brings the sheet back.
    player.move_to(800.0, 401.0);
    let (.., place) = player.ui.works()[0];
    player.click_on(place);
    assert!(player.sheet().contains("311 / 622 MB"));

    // Another film closes it, and loading goes on.
    player.open("another.mkv");
    player.wait(500);
    assert!(!player.sheet_is_open());
    player.progress(400_000_000);
    player.move_to(800.0, 402.0);
    assert!(player.line().contains("400 / 622 MB"));
}

#[test]
fn an_export_beside_it_has_its_own_line() {
    let mut player = Rehearsal::without_parts_playing();
    player.move_to(800.0, 400.0);
    player.send(Event::Export(ExportEvent::Started));
    player.progress(100_000_000);
    let works = player.ui.works();
    assert_eq!(works.len(), 2);
    assert!(works[0].2.intersection(works[1].2).h() <= 0.0, "one below the other");
    for (index, opens) in [(0, "書き出"), (1, "NVIDIAの部品")] {
        player.click_on(works[index].2);
        assert!(player.sheet().contains(opens), "{}", player.sheet());
        player.key("Esc");
        player.move_to(800.0, 400.0 + index as f32);
    }
}

#[test]
fn in_an_empty_window_the_line_stays() {
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.miss(ALL);
    player.press_part(PartsPress::Agree);
    player.key("Esc");
    player.wait(5000);
    assert!(player.line().contains("0 / 622 MB") && player.shows(LayerId::Center));
}

#[test]
fn it_can_be_stopped() {
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.miss(ALL);
    player.press_part(PartsPress::Agree);
    player.progress(311_000_000);
    assert_eq!(player.press_part(PartsPress::Stop), [Effect::StopFetching]);
    // Until it has really ended nothing can be started.
    player.progress(312_000_000);
    assert!(player.ui.parts_places().unwrap().foot.is_empty());
    player.send(Event::Parts(PartsEvent::Ended { why: None, missing: 310_000_000 }));
    let text = player.sheet();
    assert!(
        text.contains("310 MB") && text.contains("同意して入れる"),
        "what is there is not loaded again: {text}"
    );
    assert!(player.says().is_empty(), "the viewer knows");
}

#[test]
fn a_failure_says_what_to_do_and_can_be_tried_again() {
    let why = "NVIDIAのサーバーにつながらないので、接続を確かめてからもう一度試してください。";
    let ended = || Event::Parts(PartsEvent::Ended { why: Some(why.into()), missing: 200_000_000 });
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.miss(ALL);
    player.press_part(PartsPress::Agree);
    player.send(ended());
    let text = player.sheet().replace('\n', "");
    assert!(text.contains(why) && text.contains("200 MB"), "{text}");
    assert_eq!(player.press_part(PartsPress::Agree), [Effect::FetchParts]);
    assert!(!player.sheet().contains("接続"));

    // Whoever has closed the sheet hears of it all the same, and finds it there again.
    player.key("Esc");
    player.send(ended());
    assert_eq!(player.says(), why);
    player.key("S");
    assert!(player.sheet().contains("接続"));
}

#[test]
fn when_all_is_there_the_sheet_goes() {
    let mut player = Rehearsal::without_parts_playing();
    player.key("U");
    player.press_part(PartsPress::Agree);
    player.progress(ALL);
    player.core.bring_parts();
    player.send(Event::Parts(PartsEvent::Arrived { runtime: true }));
    assert!(!player.sheet_is_open() && player.ui.works().is_empty());
    assert!(player.says().contains("NVIDIAの部品が入りました"));
    let before = player.ui.choices().get(Setting::Upscale);
    player.key("U");
    assert!(!player.sheet_is_open() && player.ui.choices().get(Setting::Upscale) != before);
}

#[test]
fn a_fresh_windows_hears_what_else_it_needs() {
    let mut player = Rehearsal::without_parts_playing();
    player.send(Event::Parts(PartsEvent::Found { missing: ALL, removable: true, runtime: false }));
    player.key("S");
    assert!(player.sheet().contains("あと1つ|MicrosoftのVisual C++ランタイム"), "{}", player.sheet());
    player.press_part(PartsPress::Agree);
    // It can be installed while the libraries are on their way.
    let link = PartsPress::Read(Terms { name: "MicrosoftのVisual C++ランタイム", ..RUNTIME });
    assert_eq!(player.press_part(link), [Effect::OpenPage(RUNTIME.address)]);
    player.progress(ALL);
    player.send(Event::Parts(PartsEvent::Arrived { runtime: false }));
    let text = player.sheet();
    assert!(
        text.contains("終わったら「使う」を") && !text.contains("同意") && !text.contains("MB"),
        "{text}"
    );
    assert_eq!(player.press_part(link), [Effect::OpenPage(RUNTIME.address)]);
    assert_eq!(player.press_part(PartsPress::LookAgain), [Effect::LookForRuntime]);
    let why = "まだ見つからないので、もう一度押してください。";
    player.send(Event::Parts(PartsEvent::Ended { why: Some(why.into()), missing: 0 }));
    assert!(player.sheet().contains("まだ見つからない") && player.sheet().contains("使う"));

    // Until then the words are struck through and lead here, and the settings say it.
    player.key("Esc");
    player.key("U");
    assert!(player.sheet_is_open());
    player.key("Ctrl+,");
    player.ui.show_page(Page::Picture);
    assert!(player.page_text().contains("Microsoft"));
    player.press_word("入れる…");
    assert!(player.sheet().contains("使う"));
    player.core.bring_parts();
    player.send(Event::Parts(PartsEvent::Arrived { runtime: true }));
    assert!(!player.sheet_is_open());
    player.key("U");
    assert!(!player.sheet_is_open());

    // Whoever has closed the sheet hears it when the libraries are there.
    let mut player = Rehearsal::without_parts_playing();
    player.key("S");
    player.press_part(PartsPress::Agree);
    player.key("Esc");
    player.send(Event::Parts(PartsEvent::Arrived { runtime: false }));
    assert!(player.says().contains("Microsoft"));
}

// Every window.

#[test]
fn what_ends_it_is_in_sight_in_every_window() {
    for (w, h) in [(1600.0, 900.0), (1120.0, 630.0), (640.0, 360.0), (426.0, 240.0), (300.0, 900.0)] {
        for film in [false, true] {
            let mut player = Rehearsal::without_parts(w, h);
            player.miss(ALL);
            if film {
                player.key("Esc");
                player.open("film.mkv");
                player.wait(500);
                player.command(Command::ToggleParts);
            }
            let window = Rect::new(0.0, 0.0, w, h);
            let inside = |rect: Rect| rect.intersection(window) == rect;
            let places = player.ui.parts_places().unwrap();
            assert_eq!(places.foot.len(), 2);
            assert!(places.foot.iter().all(|(.., rect)| inside(*rect)), "{w} x {h}");
            assert!(places.shown().all(|(_, rect)| rect.y0 >= 0.0 && rect.y1 <= places.foot[0].2.y0));
            // The bar and the sheet are never drawn over each other.
            let bar = player.ui.bar().area;
            assert!(!player.shows(LayerId::Bar) || places.area.intersection(bar).h() <= 0.0, "{w} x {h}");
            assert_eq!(player.shows(LayerId::Bar), film && h > 400.0, "{w} x {h}");
        }
    }
}

#[test]
fn a_low_window_shows_the_rest_with_the_wheel() {
    let mut player = Rehearsal::without_parts(426.0, 240.0);
    player.miss(ALL);
    let last = TERMS.last().unwrap().name;
    assert!(!player.sheet().contains(last) && player.sheet().contains("補間"));
    player.move_to(200.0, 100.0);
    player.wheel(-20.0);
    assert!(player.sheet().contains(last) && !player.sheet().contains("補間"));
    assert_eq!(player.press_part(PartsPress::Read(TERMS[3])), [Effect::OpenPage(TERMS[3].address)]);
    player.wheel(20.0);
    assert!(player.sheet().contains("補間"));
    assert_eq!(player.volume(), 80, "the wheel means the sheet");
}

#[test]
fn subtitles_give_way_to_a_sheet_that_needs_the_whole_window() {
    for (height, stays) in [(360.0, false), (900.0, true)] {
        let mut player = Rehearsal::without_parts(640.0, height);
        player.miss(ALL);
        player.key("Esc");
        player.open("film.mkv");
        player.wait(2120);
        assert!(player.shows(LayerId::CaptionBottom));
        player.command(Command::ToggleParts);
        assert_eq!(player.shows(LayerId::CaptionBottom), stays, "{height}");
    }
}

/// The pieces have arrived, and the program ended before it could put them in their places.
#[test]
fn a_little_that_is_left_is_not_nothing() {
    let mut player = Rehearsal::without_parts(1600.0, 900.0);
    player.miss(1);
    assert!(player.sheet().contains("ダウンロード|1 MB"), "{}", player.sheet());
    assert_eq!(player.press_part(PartsPress::Agree), [Effect::FetchParts]);
}

// What the PC does not offer.

#[test]
fn a_word_that_this_pc_does_not_offer_says_why() {
    let mut player = Rehearsal::playing();
    player.miss(0);
    player.core.set_without_upscaling();
    player.wait(100);
    let before = player.ui.choices().clone();
    player.move_to(800.0, 850.0);
    let word = player.ui.bar().words.unwrap()[1];
    player.click_on(word);
    assert_eq!(player.says(), "超解像は、このグラフィックカードかドライバーでは使えません。");
    assert!(!player.sheet_is_open() && player.ui.choices() == &before);
    player.send(Event::Refused(Setting::Upscale, Refusal::OldDriver));
    player.key("U");
    assert!(player.says().contains("新しいドライバーが要るので"), "{}", player.says());
}

#[test]
fn whoever_has_switched_it_on_hears_when_it_does_not_work() {
    let mut player = Rehearsal::playing();
    player.miss(0);
    // Nobody has asked for what is tried when the program starts.
    player.send(Event::Refused(Setting::Smooth, Refusal::Unknown));
    assert!(!player.says().contains("使えません"));

    player.key("D");
    player.wait(12_000);
    let done = player.send(Event::Refused(Setting::Neural, Refusal::Card));
    assert_eq!(player.says(), "DLSS 5は、このグラフィックカードでは使えません。");
    assert_eq!(player.ui.choices().get(Setting::Neural), 0, "no film tries it again");
    assert!(done.contains(&Effect::SetOption(Opt::Neural, 0)));

    // An error an hour later is not the answer.
    player.key("D");
    player.wait(61_000);
    player.send(Event::Refused(Setting::Neural, Refusal::Unknown));
    assert!(player.says().is_empty(), "{}", player.says());
}

// The settings.

#[test]
fn the_settings_say_whether_they_are_there() {
    let mut player = Rehearsal::without_parts_playing();
    player.key("Ctrl+,");
    player.ui.show_page(Page::Picture);
    assert!(player.page_text().contains("まだありません"));
    player.press_word("入れる…");
    assert!(player.sheet_is_open() && !player.ui.shows_settings(), "the sheet is in front");
    player.press_part(PartsPress::Agree);
    player.progress(311_000_000);

    player.key("Ctrl+,");
    player.ui.show_page(Page::Picture);
    assert!(player.page_text().contains("311 / 622 MB"));
    assert_eq!(player.press_word("やめる"), [Effect::StopFetching]);
}

#[test]
fn they_go_only_after_a_question() {
    let mut player = Rehearsal::playing();
    player.miss(0);
    player.key("Ctrl+,");
    player.ui.show_page(Page::Picture);
    assert!(player.page_text().contains("入っています"));
    assert!(player.press_word("消す…").is_empty());
    assert!(player.page_text().contains("本当に消しますか"));
    assert!(player.press_word("やめる").is_empty());
    assert!(player.page_text().contains("入っています"));
    player.press_word("消す…");
    assert_eq!(player.press_word("消す"), [Effect::RemoveParts]);
    assert!(player.page_text().contains("消しています"));
    assert!(player.ui.choices().is(Setting::PartsUnwanted), "also if the program ends now");

    player.send(Event::Parts(PartsEvent::Removed { at_once: false }));
    assert!(player.says().contains("次に開いた時"));
    assert!(player.ui.choices().is(Setting::PartsUnwanted), "the next start finishes it");
    assert!(player.page_text().contains("次に開いた時に消えます"));
    // The viewer thinks better of it, or has them fetched again.
    player.press_word("消さない");
    assert!(player.page_text().contains("入っています"));
    assert!(!player.ui.choices().is(Setting::PartsUnwanted));
    player.send(Event::Parts(PartsEvent::Removed { at_once: false }));
    player.send(Event::Parts(PartsEvent::Arrived { runtime: true }));
    assert!(!player.ui.choices().is(Setting::PartsUnwanted));

    player.send(Event::Parts(PartsEvent::Removed { at_once: true }));
    player.miss(ALL);
    assert!(player.says().contains("消しました") && player.page_text().contains("まだありません"));

    // Those that belong to the program stay, also when some others had to go and when the viewer has completed them.
    player.send(Event::Parts(PartsEvent::Removed { at_once: false }));
    for event in [
        PartsEvent::Found { missing: 0, removable: false, runtime: true },
        PartsEvent::Arrived { runtime: true },
    ] {
        player.send(Event::Parts(event));
        let text = player.page_text();
        assert!(text.contains("入っています") && !text.contains("消"), "{text}");
    }
}
