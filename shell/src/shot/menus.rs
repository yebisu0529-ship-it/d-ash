// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The menus as Windows draws them. They open one after another on a desktop that nobody sees.

use super::states::{at_home, film_at_home};
use super::{Setup, save};
use crate::core::Picture;
use crate::core::demo::DemoFile;
use crate::draw::text::Type;
use crate::hidden::{on_hidden_desktop, on_this_desktop};
use crate::ui::menu::{Entry, Menu};
use crate::ui::rehearsal::Rehearsal;
use crate::ui::scene::{Point, Size};
use crate::window::{Window, key_sign};
use crate::{capture, popup};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN};
use windows::core::{Error, Result};

const MENUS: [(&str, Setup); 2] = [("menu", film_at_home), ("menu-empty", at_home)];
/// A picture gets no wider than this, and menus keep this distance.
const WIDEST: u32 = 2400;
const GAP: u32 = 14;
const BEHIND: [u8; 4] = [96, 96, 96, 255];

pub fn shoot(folder: &Path, text: Type, wanted: &dyn Fn(&str) -> bool) -> Result<()> {
    let text = Rc::new(text);
    for (name, setup) in MENUS.into_iter().filter(|(name, _)| wanted(name)) {
        let size = Size { w: 1280.0, h: 720.0 };
        let mut player = Rehearsal::new(text.clone(), key_sign, size, 1.0, DemoFile::default());
        setup(&mut player, &text);
        let mut menus = vec![player.ui.main_menu()];
        with_those_inside(&mut menus, 0);
        if name == "menu" {
            menus.extend([player.ui.list_menu(), player.ui.row_menu(true)]);
        }
        let pictures =
            on_hidden_desktop(move || menus.into_iter().map(picture_of).collect::<Result<Vec<_>>>())?;
        save(folder, name, &side_by_side(&pictures))?;
    }
    Ok(())
}

/// Put every menu inside of the one at `index`, and those inside of them, behind the others.
fn with_those_inside(menus: &mut Vec<Vec<Entry>>, index: usize) {
    let inside: Vec<Vec<Entry>> = menus[index]
        .iter()
        .filter_map(|entry| match entry {
            Entry::Sub { entries, .. } if entry.is_possible() => Some(entries.clone()),
            _ => None,
        })
        .collect();
    for entries in inside {
        menus.push(entries);
        with_those_inside(menus, menus.len() - 1);
    }
}

/// Open a menu, take its picture, and close it.
fn picture_of(entries: Vec<Entry>) -> Result<Picture> {
    popup::prefer_dark();
    let window = Window::create(None)?;
    window.show(false);
    let viewer = on_this_desktop(|| {
        let menu = popup::on_screen(Duration::from_secs(60)).ok_or_else(Error::empty)?;
        // It fades in.
        std::thread::sleep(Duration::from_millis(250));
        let picture = capture::whole(menu);
        unsafe { PostMessageW(Some(menu), WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0))? };
        picture
    });
    let at = Point::new(0.0, 0.0);
    popup::choose(window.hwnd, &Menu { entries, at, leftwards: false, upwards: false }, 1.0);
    viewer.join().unwrap()
}

fn side_by_side(pictures: &[Picture]) -> Picture {
    let (mut places, mut at, mut row, mut width) = (Vec::new(), (GAP, GAP), 0, 0);
    for picture in pictures {
        if at.0 + picture.width + GAP > WIDEST && at.0 > GAP {
            at = (GAP, at.1 + row + GAP);
            row = 0;
        }
        places.push(at);
        at.0 += picture.width + GAP;
        row = row.max(picture.height);
        width = width.max(at.0);
    }
    let height = at.1 + row + GAP;
    let mut all = Picture { width, height, bgra: BEHIND.repeat((width * height) as usize) };
    for (picture, (left, top)) in pictures.iter().zip(places) {
        for (y, line) in (top..).zip(picture.bgra.chunks_exact(picture.width as usize * 4)) {
            let start = (y * width + left) as usize * 4;
            all.bgra[start..start + line.len()].copy_from_slice(line);
        }
    }
    // Windows leaves the fourth byte of its menus empty.
    all.bgra.iter_mut().skip(3).step_by(4).for_each(|alpha| *alpha = 255);
    all
}
