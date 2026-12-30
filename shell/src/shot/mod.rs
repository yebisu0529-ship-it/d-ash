// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! `--ui-shot <folder> [state ...]`: the interface in its important states as PNG files, drawn by the real code over
//! painted pictures. Everything runs in software, so the graphics cards are left alone.

mod menus;
mod states;

use crate::cli::Shots;
use crate::core::demo::DemoFile;
use crate::core::painting::{self, Scene};
use crate::core::{Core, Opt, Picture};
use crate::draw::offscreen::Offscreen;
use crate::draw::text::{PREFERRED, Type};
use crate::ui::Event;
use crate::ui::events::PartsEvent;
use crate::ui::pages::{Page, PagesEvent, WINDOW};
use crate::ui::rehearsal::Rehearsal;
use crate::ui::scene::{Point, Size};
use crate::ui::view;
use crate::window::key_sign;
use states::Behind::{Black, Film};
use states::{SHOTS, film_at_home};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use windows::core::Result;

const WINDOWS: [(u32, u32, f32); 2] = [(1600, 900, 1.0), (2560, 1440, 1.5)];
/// The smallest window there is, for what has to find room in it.
const SMALL: (u32, u32, f32) = (640, 360, 1.0);
const SCENES: [(&str, Scene); 2] = [("bright", Scene::Coast), ("dark", Scene::City)];

type Setup = fn(&mut Rehearsal, &Type);

/// The pages of the settings window.
const PAGES: [(&str, Page); 8] = [
    ("settings-play", Page::Play),
    ("settings-picture", Page::Picture),
    ("settings-sound", Page::Sound),
    ("settings-subtitles", Page::Subtitles),
    ("settings-screen", Page::Screen),
    ("settings-keys", Page::Keys),
    ("settings-windows", Page::Windows),
    ("settings-about", Page::About),
];

pub fn run(Shots { folder, font, states }: &Shots) -> Result<()> {
    std::fs::create_dir_all(folder).map_err(windows::core::Error::from)?;
    let wanted = |name: &str| states.is_empty() || states.iter().any(|state| state == name);
    let text = || Type::preferring(font.as_deref().unwrap_or(PREFERRED));
    // Every size and scene is painted for itself, so they need not wait for each other.
    std::thread::scope(|scope| {
        let mut parts = Vec::new();
        for window in WINDOWS.into_iter().chain([SMALL]) {
            for scene in SCENES {
                parts.push(scope.spawn(move || shoot(folder, text()?, window, scene, &wanted)));
            }
        }
        parts.push(scope.spawn(move || shoot_pages(folder, text()?, &wanted)));
        parts.push(scope.spawn(move || menus::shoot(folder, text()?, &wanted)));
        parts.into_iter().try_for_each(|part| part.join().unwrap_or(Ok(())))
    })
}

fn save(folder: &Path, name: &str, picture: &Picture) -> Result<()> {
    let file = folder.join(format!("{name}-{}x{}.png", picture.width, picture.height));
    crate::png::write(&file, picture)?;
    println!("{}", file.display());
    Ok(())
}

fn shoot(
    folder: &Path,
    text: Type,
    (width, height, scale): (u32, u32, f32),
    (scene_name, scene): (&str, Scene),
    wanted: &dyn Fn(&str) -> bool,
) -> Result<()> {
    let text = Rc::new(text);
    let mut canvas = Offscreen::new(text.clone())?;
    let video = painting::paint(scene, width, height, 34.0, 1.0);
    let original = painting::paint(scene, width, height, 34.0, 0.22);
    for (name, behind, setup) in SHOTS {
        if !wanted(name) || behind == Black && scene != Scene::Coast {
            continue;
        }
        let size = Size { w: width as f32 / scale, h: height as f32 / scale };
        let file = DemoFile { scene, with_parts: !name.starts_with("parts"), ..DemoFile::default() };
        let mut rehearsal = Rehearsal::new(text.clone(), key_sign, size, scale, file);
        setup(&mut rehearsal, &text);
        let picture = (behind == Film).then(|| match rehearsal.core.get_option(Opt::Compare) {
            1 => half_and_half(&original, &video),
            _ => video.clone(),
        });
        let layers = view::scene(&rehearsal.ui);
        let picture = canvas.render(&layers, picture.as_ref(), (width, height), scale)?;
        let suffix = if behind == Film { format!("-{scene_name}") } else { String::new() };
        save(folder, &format!("{name}{suffix}"), &picture)?;
    }
    Ok(())
}

fn shoot_pages(folder: &Path, text: Type, wanted: &dyn Fn(&str) -> bool) -> Result<()> {
    let text = Rc::new(text);
    let mut canvas = Offscreen::new(text.clone())?;
    let size = Size { w: WINDOW.0 as f32, h: WINDOW.1 as f32 };
    for scale in [1.0, 1.5] {
        for (name, page) in PAGES.into_iter().filter(|(name, _)| wanted(name)) {
            let mut player = Rehearsal::new(text.clone(), key_sign, size, scale, DemoFile::default());
            film_at_home(&mut player, &text);
            player.send(Event::Fonts(text.japanese_families()?));
            let icon = crate::window::icon((crate::ui::pages::ICON * scale) as u32);
            player.send(Event::Icon(Arc::new(icon.expect("the program has an icon"))));
            player.send(Event::Parts(PartsEvent::Found { missing: 0, removable: true, runtime: true }));
            player.ui.show_page(page);
            player.send(Event::Pages(PagesEvent::Resize { size, scale }));
            player.send(Event::Pages(PagesEvent::PointerMoved(Point::new(470.0, 80.0))));
            let pixels = ((size.w * scale) as u32, (size.h * scale) as u32);
            let picture = canvas.render(&view::pages::scene(&player.ui), None, pixels, scale)?;
            save(folder, name, &picture)?;
        }
    }
    Ok(())
}

fn half_and_half(left: &Picture, right: &Picture) -> Picture {
    let mut mixed = right.clone();
    let row = (right.width * 4) as usize;
    for (to, from) in mixed.bgra.chunks_exact_mut(row).zip(left.bgra.chunks_exact(row)) {
        to[..row / 2].copy_from_slice(&from[..row / 2]);
    }
    mixed
}
