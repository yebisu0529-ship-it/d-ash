// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Subtitles that the shell draws: where they stand, and in which type.

use super::*;
use crate::subtitles::{Anchor, Cue, Lines, Row};

/// The colours of the setting, in its order.
const COLORS: [(f32, f32, f32); 5] =
    [(1.0, 1.0, 1.0), (1.0, 0.95, 0.80), (1.0, 0.87, 0.20), (0.62, 0.90, 1.0), (0.68, 0.98, 0.66)];
/// Width of the outline as a share of the size, in the order of the setting.
const EDGES: [f32; 4] = [0.0, 0.08, 0.13, 0.2];
/// Size of a line as a share of the height of the picture.
const SIZE: f32 = 0.047;

/// How the viewer wants subtitles to look.
pub(super) struct Style {
    pub font: Option<String>,
    pub color: Color,
    pub edge: f32,
    /// 1 is the usual size.
    pub size: f32,
}

impl Style {
    pub fn of(ui: &Ui) -> Style {
        let value = |setting| ui.choices.get(setting);
        let (r, g, b) = COLORS[value(Setting::SubtitleColor) as usize % COLORS.len()];
        Style {
            font: ui.choices.font.clone(),
            color: Color { r, g, b, a: 1.0 },
            edge: EDGES[value(Setting::SubtitleEdge) as usize % EDGES.len()],
            size: value(Setting::SubtitleSize) as f32 / 100.0,
        }
    }
}

pub(super) fn captions(ui: &Ui, measure: &dyn Measure, id: LayerId) -> Layer {
    let bottom = id == LayerId::CaptionBottom;
    let lines = ui.tracks.on_screen().iter();
    let mut cues: Vec<&Cue> = lines.filter(|cue| (cue.anchor.row == Row::Bottom) == bottom).collect();
    if cues.is_empty() || !ui.is_open() {
        return Layer::hidden(id, Motion::Glide);
    }
    // They stay inside the part of the picture that is seen, and beside an open list.
    let mut picture = ui.visible_picture();
    if let Some(edge) = ui.panel_edge() {
        picture.x1 = picture.x1.min(edge).max(picture.x0 + 120.0);
    }
    let style = Style::of(ui);
    // Zooming enlarges the picture, not the words.
    let unzoomed = ui.picture().h() * 100.0 / ui.look.zoom() as f32;
    let size = (unzoomed.min(ui.size.h) * SIZE).clamp(17.0, 80.0) * style.size;
    let width = picture.w() * 0.92;
    let margin = picture.h() * 0.055;
    let raise = picture.h() * ui.choices.get(Setting::SubtitleRaise) as f32 / 100.0;

    // Cues at the same place form one block, the earlier one above.
    cues.sort_by_key(|cue| cue.anchor);
    let blocks: Vec<(Anchor, Lines, f32)> = cues
        .chunk_by(|a, b| a.anchor == b.anchor)
        .map(|group| {
            let lines: Lines = group.iter().flat_map(|cue| cue.lines.iter().cloned()).collect();
            let height = measure.caption_height(&lines, size, width, style.font.as_deref());
            (group[0].anchor, lines, height)
        })
        .collect();

    let outline = whole(ui, size * 0.12) + 1.0;
    let mut lowest = picture.y1 - margin - raise;
    if bottom && ui.bar_visible() {
        lowest = lowest.min(ui.bar().area.y0 - outline - 4.0);
    }
    if bottom && let Some(area) = ui.sheet_area().filter(|_| ui.sheet_at_right()) {
        lowest = lowest.min(area.y0 - outline);
        if lowest < picture.y0 + size {
            // What the viewer has opened leaves no room.
            return Layer::hidden(id, Motion::Glide);
        }
    }
    if bottom && let Some(places) = ui.typing_places(&ui.bar(), measure) {
        lowest = lowest.min(places.area.y0 - outline);
    }
    let x = picture.middle().x - width / 2.0;
    let rect = |anchor: Anchor, height: f32| {
        let y = match anchor.row {
            Row::Bottom => (lowest - height).max(picture.y0),
            Row::Middle => picture.middle().y - height / 2.0,
            Row::Top => picture.y0 + margin,
        };
        Rect::new(x, whole(ui, y), width, height)
    };
    let mut frame = rect(blocks[0].0, blocks[0].2);
    for (anchor, _, height) in &blocks {
        let next = rect(*anchor, *height);
        frame = Rect { y0: frame.y0.min(next.y0), y1: frame.y1.max(next.y1), ..frame };
    }
    let mut canvas = Canvas::new(ui.scale, frame.grown(outline, outline));
    for (anchor, lines, height) in blocks {
        let rect = canvas.rect(rect(anchor, height));
        let Style { font, color, edge, .. } = Style::of(ui);
        canvas.ops.push(Op::Caption(Caption { lines, size, side: anchor.side, rect, font, color, edge }));
    }
    canvas.layer(id, 1.0, Motion::Glide)
}
