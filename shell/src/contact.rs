// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! A contact sheet: scenes from all over a film on one picture, each with its time, and above them what is known about
//! the film.

use crate::core::{Core, Detail, Picture};
use crate::draw::offscreen::Offscreen;
use crate::draw::text::Type;
use crate::ui::scene::{
    Align, Color, LABEL, Layer, LayerId, Motion, Op, Point, Rect, Size, Span, Text, VALUE,
};
use crate::ui::words;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

const COLUMNS: usize = 4;
const ROWS: usize = 5;
const SCENE_WIDTH: u32 = 480;
const GAP: f32 = 12.0;
const MARGIN: f32 = 28.0;
const HEAD: f32 = 116.0;

/// What stands above the scenes.
pub struct About {
    name: String,
    facts: String,
    duration_ns: i64,
}

impl About {
    pub fn new(film: &Path, details: &[Detail], duration_ns: i64) -> About {
        let find = |group: &str, name: &str| {
            let is_it = |detail: &&Detail| detail.group == group && detail.name == name;
            details.iter().find(is_it).map(|detail| detail.value.clone())
        };
        let video = |name: &str| find("video#1", name);
        let size = find("file", "bytes").and_then(|bytes| bytes.parse().ok()).map(words::bytes);
        let shape = video("width").zip(video("height")).map(|(w, h)| format!("{w}×{h}"));
        let rate = video("rate").map(|rate| format!("{rate} fps"));
        let length = Some(words::clock(duration_ns, 0));
        let codec = |group: &str| find(group, "codec").map(|name| words::codec_name(&name).to_string());
        let facts = [size, length, shape, rate, codec("video#1"), codec("audio#1")];
        About {
            name: crate::place::name_of(film),
            facts: facts.into_iter().flatten().collect::<Vec<_>>().join("   "),
            duration_ns,
        }
    }

    /// The middles of equal parts of the film, so that neither the first nor the last picture is one of them.
    fn moments(&self) -> impl Iterator<Item = i64> {
        let count = (COLUMNS * ROWS) as i64;
        let length = self.duration_ns;
        (0..count).map(move |index| (length as i128 * (2 * index + 1) as i128 / (2 * count) as i128) as i64)
    }
}

/// The sheet as something to draw. A scene that could not be had stays empty.
fn sheet(about: &About, scenes: &[(i64, Option<Arc<Picture>>)]) -> (Layer, (u32, u32)) {
    let shape = scenes
        .iter()
        .find_map(|(_, scene)| scene.as_ref())
        .map_or(9.0 / 16.0, |scene| scene.height as f32 / scene.width.max(1) as f32);
    let (w, h) = (SCENE_WIDTH as f32, (SCENE_WIDTH as f32 * shape).round());
    let size = Size {
        w: 2.0 * MARGIN + COLUMNS as f32 * w + (COLUMNS - 1) as f32 * GAP,
        h: HEAD + ROWS as f32 * (h + GAP) - GAP + MARGIN,
    };
    let text = |text: &str, size: f32, color: Color, x: f32, y: f32, align: Align, width: f32| {
        let (spans, at) = (vec![Span::new(text, color)], Point::new(x, y));
        Op::Text(Text { spans, size, at, align, max_width: Some(width), struck: false })
    };
    let width = size.w - 2.0 * MARGIN;
    let mut ops = vec![
        text(&about.name, 30.0, VALUE, MARGIN, 52.0, Align::Left, width),
        text(&about.facts, 19.0, LABEL, MARGIN, 88.0, Align::Left, width),
    ];
    for (index, (at_ns, scene)) in scenes.iter().enumerate() {
        let (column, row) = (index % COLUMNS, index / COLUMNS);
        let place = Rect::new(MARGIN + column as f32 * (w + GAP), HEAD + row as f32 * (h + GAP), w, h);
        match scene {
            Some(picture) => ops.push(Op::Picture { rect: place, picture: picture.clone() }),
            None => ops.push(Op::Fill { rect: place, color: Color::white(0.08) }),
        }
        // Within a minute there are several scenes of the same second.
        let time = words::clock(*at_ns, about.duration_ns);
        let short = (1..60_000_000_000).contains(&about.duration_ns);
        let time = if short { format!("{time}.{}", at_ns / 100_000_000 % 10) } else { time };
        let corner = Point::new(place.x1, place.y1);
        ops.push(Op::Glow { center: corner, radius: Size { w: 150.0, h: 64.0 }, strength: 0.75 });
        ops.push(text(&time, 20.0, Color::white(1.0), place.x1 - 12.0, place.y1 - 12.0, Align::Right, w));
    }
    let frame = Rect::new(0.0, 0.0, size.w, size.h);
    let layer = Layer { id: LayerId::Center, frame, opacity: 1.0, motion: Motion::Cut, ops };
    (layer, (size.w as u32, size.h as u32))
}

/// Take the scenes from the core and write the sheet. Blocks, and tells how far it is.
pub fn write(
    core: &dyn Core,
    about: &About,
    target: &Path,
    tell: impl Fn(usize, usize),
) -> Result<(), String> {
    let count = COLUMNS * ROWS;
    let mut scenes = Vec::new();
    for at_ns in about.moments() {
        tell(scenes.len(), count);
        scenes.push((at_ns, core.thumbnail(at_ns, SCENE_WIDTH).map(Arc::new)));
    }
    if scenes.iter().all(|(_, scene)| scene.is_none()) {
        return Err("the core has no pictures of this film".into());
    }
    let (layer, size) = sheet(about, &scenes);
    let draw = || {
        let picture = Offscreen::new(Rc::new(Type::new()?))?.render(&[layer], None, size, 1.0)?;
        crate::png::write(target, &picture)
    };
    draw().map_err(|e: windows::core::Error| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::read_details;

    fn about() -> About {
        let details = "file\tbytes\t182452224\nvideo#1\tcodec\th264\nvideo#1\twidth\t1920\nvideo#1\theight\t1080\nvideo#1\trate\t23.976\naudio#1\tcodec\taac";
        About::new(Path::new("C:/夏 祭り.mkv"), &read_details(details), 200_000_000_000)
    }

    #[test]
    fn the_head_says_what_the_film_is_like() {
        assert_eq!(about().name, "夏 祭り.mkv");
        assert_eq!(about().facts, "174 MB   3:20   1920×1080   23.976 fps   H.264   AAC");
    }

    #[test]
    fn scenes_come_from_all_over_the_film() {
        let moments: Vec<i64> = about().moments().map(|ns| ns / 1_000_000_000).collect();
        assert_eq!((moments.len(), moments[0], moments[1], moments[19]), (20, 5, 15, 195));
    }

    #[test]
    fn scenes_of_a_short_film_have_times_of_their_own() {
        let short = About { duration_ns: 12_000_000_000, ..about() };
        let scenes: Vec<_> = short.moments().map(|at| (at, None)).collect();
        let (layer, _) = sheet(&short, &scenes);
        let times: Vec<&str> = layer
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Text(text) if text.align == Align::Right => Some(text.spans[0].text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!((times[0], times[1], times[19]), ("0:00.3", "0:00.9", "0:11.7"));
    }

    #[test]
    fn every_scene_has_its_place_and_its_time() {
        let picture = Arc::new(Picture { width: 480, height: 200, bgra: vec![0; 480 * 200 * 4] });
        let mut scenes: Vec<_> = about().moments().map(|at| (at, Some(picture.clone()))).collect();
        scenes[7].1 = None;
        let (layer, (width, height)) = sheet(&about(), &scenes);
        assert_eq!((width, height), (2012, 116 + 5 * 212 - 12 + 28));
        let places: Vec<Rect> = layer
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Picture { rect, .. } | Op::Fill { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(places.len(), 20);
        for (index, place) in places.iter().enumerate() {
            assert!(place.x0 >= 28.0 && place.x1 <= 1984.0 && place.y1 <= height as f32 - 28.0);
            let apart =
                |other: &Rect| place.intersection(*other).w() == 0.0 || place.intersection(*other).h() == 0.0;
            assert!(places[index + 1..].iter().all(apart));
        }
        let times = layer.ops.iter().filter(|op| matches!(op, Op::Text(text) if text.align == Align::Right));
        assert_eq!(times.count(), 20);
    }
}
