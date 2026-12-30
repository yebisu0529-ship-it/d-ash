// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What can be drawn. A scene is plain data, so it can be compared with the last one and only changed layers
//! are drawn again. Lengths are device independent pixels.

use crate::core::Picture;
use crate::subtitles::{Lines, Side};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Point { x, y }
    }

    pub fn distance(self, other: Point) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x0: x, y0: y, x1: x + w, y1: y + h }
    }

    pub fn centered(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect::new(x - w / 2.0, y - h / 2.0, w, h)
    }

    pub fn w(self) -> f32 {
        self.x1 - self.x0
    }

    pub fn h(self) -> f32 {
        self.y1 - self.y0
    }

    pub fn middle(self) -> Point {
        Point::new((self.x0 + self.x1) / 2.0, (self.y0 + self.y1) / 2.0)
    }

    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x0 && p.x < self.x1 && p.y >= self.y0 && p.y < self.y1
    }

    /// What both have in common, without any size when that is nothing.
    pub fn intersection(self, other: Rect) -> Rect {
        let (x0, y0) = (self.x0.max(other.x0), self.y0.max(other.y0));
        Rect { x0, y0, x1: self.x1.min(other.x1).max(x0), y1: self.y1.min(other.y1).max(y0) }
    }

    pub fn moved(self, x: f32, y: f32) -> Rect {
        Rect { x0: self.x0 + x, y0: self.y0 + y, x1: self.x1 + x, y1: self.y1 + y }
    }

    pub fn grown(self, x: f32, y: f32) -> Rect {
        Rect { x0: self.x0 - x, y0: self.y0 - y, x1: self.x1 + x, y1: self.y1 + y }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// White at the strengths of the specification: values, labels, and things that are off.
pub const VALUE: Color = Color::white(0.92);
pub const LABEL: Color = Color::white(0.62);
pub const OFF: Color = Color::white(0.38);
/// The line behind the played part and behind the volume.
pub const TRACK: Color = Color::white(0.24);
/// #3CBFA4, for the played part of the seek bar and the split line only.
pub const ACCENT: Color = Color { r: 60.0 / 255.0, g: 191.0 / 255.0, b: 164.0 / 255.0, a: 1.0 };

impl Color {
    pub const fn white(a: f32) -> Color {
        Color { r: 1.0, g: 1.0, b: 1.0, a }
    }

    pub const fn black(a: f32) -> Color {
        Color { r: 0.0, g: 0.0, b: 0.0, a }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub color: Color,
}

impl Span {
    pub fn new(text: impl Into<String>, color: Color) -> Span {
        Span { text: text.into(), color }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// One line of text. Digits always take the same width.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub spans: Vec<Span>,
    pub size: f32,
    /// Left edge, middle, or right edge, and the baseline.
    pub at: Point,
    pub align: Align,
    /// Longer text ends in an ellipsis.
    pub max_width: Option<f32>,
    pub struck: bool,
}

/// Several lines of running text around a vertical axis.
#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    pub text: String,
    pub size: f32,
    pub color: Color,
    pub rect: Rect,
}

/// Running text from the left. What does not fit into so many lines ends in an ellipsis.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub text: String,
    pub size: f32,
    pub color: Color,
    pub rect: Rect,
    pub lines: u32,
}

/// Subtitle text with a black outline, standing on the bottom edge of `rect` or hanging from its top.
#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    pub lines: Lines,
    pub size: f32,
    pub side: Side,
    pub rect: Rect,
    /// A family of its own, if it is not that of the interface.
    pub font: Option<String>,
    pub color: Color,
    /// Width of the outline as a share of the size, 0 for none.
    pub edge: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Replay,
    Previous,
    Next,
    Speaker,
    SpeakerOff,
    Export,
    List,
    /// Three dots.
    Menu,
    EnterFullscreen,
    LeaveFullscreen,
}

/// The side on which a shade is darkest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Fill {
        rect: Rect,
        color: Color,
    },
    Disc {
        center: Point,
        radius: f32,
        color: Color,
    },
    /// Black that grows softly from nothing to `strength` on its way to one edge. The way is `soft` long, and the rest of
    /// the shade is level.
    Shade {
        rect: Rect,
        strength: f32,
        edge: Edge,
        soft: f32,
    },
    /// Black that is strongest in the middle of an ellipse and gets weaker all the way to its edge. Without a
    /// level part, the eye finds no outline.
    Glow {
        center: Point,
        radius: Size,
        strength: f32,
    },
    Text(Text),
    Paragraph(Paragraph),
    Block(Block),
    Caption(Caption),
    Icon {
        icon: Icon,
        rect: Rect,
        color: Color,
    },
    Picture {
        rect: Rect,
        picture: Arc<Picture>,
    },
    Curve {
        points: Vec<Point>,
        width: f32,
        color: Color,
    },
}

/// Parts of the interface that appear, move, and fade on their own. [`super::view::scene`] lists them from
/// back to front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayerId {
    /// Title and artist of a film without pictures.
    Song,
    Split,
    SplitNames,
    // The shades lie behind everything that can be read or pressed.
    SheetShade,
    BarShade,
    List,
    ListRows,
    Info,
    InfoRows,
    Bar,
    CaptionTop,
    CaptionBottom,
    Preview,
    Stats,
    Toast,
    Working,
    Typing,
    Sheet,
    Center,
    // The settings window.
    PageNames,
    PageRows,
    PageFoot,
}

/// How a layer changes from one opacity or place to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// 120 ms in, 250 ms out.
    Fade,
    /// Appears and disappears at once, but glides when it moves up or down.
    Glide,
    /// Appears, disappears, and moves at once.
    Cut,
}

/// A layer that is hidden has opacity 0 and no operations: its last picture fades out.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: LayerId,
    /// Place in the window. Operations count from its top left corner.
    pub frame: Rect,
    pub opacity: f32,
    pub motion: Motion,
    pub ops: Vec<Op>,
}

impl Layer {
    /// Place and size in pixels of the window.
    pub fn pixels(&self, scale: f32) -> (i32, i32, u32, u32) {
        let place = |v: f32| (v * scale).round() as i32;
        let (x, y) = (place(self.frame.x0), place(self.frame.y0));
        let (right, bottom) = (place(self.frame.x1), place(self.frame.y1));
        (x, y, (right - x).max(1) as u32, (bottom - y).max(1) as u32)
    }

    /// A point of the window on this line of text, if it can be seen here.
    pub fn place_of(&self, line: &str) -> Option<Point> {
        let text = self.ops.iter().filter(|_| self.opacity > 0.0).find_map(|op| match op {
            Op::Text(text) if text.spans.iter().map(|span| &*span.text).eq([line]) => Some(text),
            _ => None,
        })?;
        let inwards = match text.align {
            Align::Left => 3.0,
            Align::Center => 0.0,
            Align::Right => -3.0,
        };
        Some(Point::new(self.frame.x0 + text.at.x + inwards, self.frame.y0 + text.at.y - text.size * 0.3))
    }

    pub fn hidden(id: LayerId, motion: Motion) -> Layer {
        Layer { id, frame: Rect::default(), opacity: 0.0, motion, ops: Vec::new() }
    }
}

/// Text sizes come from DirectWrite in the program and from a simple rule in tests.
pub trait Measure {
    /// Width of one line in which every digit takes the same width.
    fn text_width(&self, text: &str, size: f32) -> f32;
    /// Height of wrapped text without outline.
    fn paragraph_height(&self, text: &str, size: f32, width: f32) -> f32;
    /// Height of a [`Block`].
    fn block_height(&self, text: &str, size: f32, width: f32, lines: u32) -> f32;
    fn caption_height(&self, lines: &Lines, size: f32, width: f32, font: Option<&str>) -> f32;
}

#[cfg(test)]
pub struct RoughMeasure;

#[cfg(test)]
impl Measure for RoughMeasure {
    fn text_width(&self, text: &str, size: f32) -> f32 {
        text.chars().map(|c| if c.is_ascii() { 0.6 } else { 1.0 }).sum::<f32>() * size
    }

    fn paragraph_height(&self, text: &str, size: f32, width: f32) -> f32 {
        (self.text_width(text, size) / width).ceil() * size * 1.6
    }

    fn block_height(&self, text: &str, size: f32, width: f32, lines: u32) -> f32 {
        (self.text_width(text, size) / width).ceil().clamp(1.0, lines as f32) * size * 1.45
    }

    fn caption_height(&self, lines: &Lines, size: f32, _width: f32, _font: Option<&str>) -> f32 {
        lines.len() as f32 * size * 1.3
    }
}
