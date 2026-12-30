// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! How the viewer has placed the picture: zoomed, moved, in another shape, turned, mirrored. All of it belongs to the
//! open film. How the picture fits the window is a setting and stays.

use super::choices::fit;
use crate::core::{Fit, Mirror, PixelRect, View};

/// The shapes in the menu, width to height.
pub const SHAPES: [(&str, Option<(u32, u32)>); 7] = [
    ("動画のまま", None),
    ("16:9", Some((16, 9))),
    ("4:3", Some((4, 3))),
    ("2.35:1", Some((235, 100))),
    ("1.85:1", Some((185, 100))),
    ("1:1", Some((1, 1))),
    ("9:16", Some((9, 16))),
];

const LEAST_ZOOM: f64 = 0.2;
const MOST_ZOOM: f64 = 10.0;
/// One step of `wider` and the others.
const STRETCH: f64 = 1.02;
/// One step of moving, as a share of the window.
const MOVE: f64 = 0.02;

/// What the core says about the picture as it lies now, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub window: (u32, u32),
    pub place: PixelRect,
    /// The picture as it is seen, at the resolution of the film.
    pub video: (u32, u32),
}

impl Frame {
    fn is_empty(&self) -> bool {
        self.place.width <= 0 || self.place.height <= 0 || self.window.0 == 0 || self.window.1 == 0
    }

    /// Whether parts of the picture are outside the window.
    pub fn is_cut(&self) -> bool {
        !self.is_empty()
            && (self.place.width > self.window.0 as i32 + 1 || self.place.height > self.window.1 as i32 + 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Width to height of the picture as it is seen, or that of the film.
    shape: Option<f64>,
    /// On top of the way it fits.
    zoom: f64,
    /// How far the middle of the picture is from that of the window, as shares of its size.
    off: (f64, f64),
    turn: u32,
    mirror: Mirror,
}

impl Default for Look {
    fn default() -> Look {
        Look { shape: None, zoom: 1.0, off: (0.0, 0.0), turn: 0, mirror: Mirror::default() }
    }
}

fn ratio(shape: (u32, u32)) -> f64 {
    shape.0 as f64 / shape.1.max(1) as f64
}

/// The farthest that the middle of a picture may be from that of the window, as a share of its size: a smaller one
/// stays inside, and a larger one leaves no black edge.
fn reach(window: u32, size: i32) -> f64 {
    (window as f64 - size as f64).abs() / 2.0 / size.max(1) as f64
}

impl Look {
    /// As the core wants it. `fitting` is the value of the setting.
    pub fn view(&self, fitting: i32) -> View {
        let (fit, base) = match fitting {
            fit::OUTSIDE => (Fit::Outside, 1.0),
            fit::STRETCH => (Fit::Stretch, 1.0),
            fit::PIXELS => (Fit::Pixels, 1.0),
            fit::HALF => (Fit::Pixels, 0.5),
            fit::DOUBLE => (Fit::Pixels, 2.0),
            _ => (Fit::Inside, 1.0),
        };
        let share = |off: f64| (off * 10_000.0).round() as i32;
        View {
            fit,
            shape: self.shape.map(|ratio| ((ratio * 10_000.0).round() as u32, 10_000)),
            zoom: (base * self.zoom * 1000.0).round().clamp(50.0, 20_000.0) as u32,
            off: (share(self.off.0), share(self.off.1)),
            turn: self.turn,
            mirror: self.mirror,
        }
    }

    pub fn mirror(&self) -> Mirror {
        self.mirror
    }

    /// Percent.
    pub fn zoom(&self) -> i32 {
        (self.zoom * 100.0).round() as i32
    }

    pub fn has_shape(&self, shape: Option<(u32, u32)>) -> bool {
        match (self.shape, shape) {
            (None, None) => true,
            (Some(mine), Some(other)) => (mine - ratio(other)).abs() < 0.002,
            _ => false,
        }
    }

    pub fn set_shape(&mut self, shape: Option<(u32, u32)>) {
        self.shape = shape.map(ratio);
    }

    /// The shape after the present one in the menu.
    pub fn next_shape(&self) -> (&'static str, Option<(u32, u32)>) {
        let present = SHAPES.iter().position(|(_, shape)| self.has_shape(*shape));
        SHAPES[present.map_or(0, |index| (index + 1) % SHAPES.len())]
    }

    /// `1.81:1`, or the name of a shape in the menu.
    pub fn shape_name(&self) -> String {
        let known = SHAPES.iter().find(|(_, shape)| self.has_shape(*shape)).map(|(name, _)| name.to_string());
        known.unwrap_or_else(|| format!("{:.2}:1", self.shape.unwrap_or(1.0)))
    }

    /// Zoom and place as at the beginning. Turning and mirroring stay.
    pub fn reset(&mut self) {
        *self = Look { turn: self.turn, mirror: self.mirror, ..Look::default() };
    }

    pub fn center(&mut self) {
        self.off = (0.0, 0.0);
    }

    pub fn is_moved(&self) -> bool {
        self.off != (0.0, 0.0)
    }

    /// Whether size, shape, or place differ from the beginning.
    pub fn is_changed(&self) -> bool {
        self.shape.is_some() || self.zoom != 1.0 || self.is_moved()
    }

    /// Enlarge by a factor. The point of the picture at `around`, a pixel of the window, stays where it is.
    pub fn zoom_by(&mut self, factor: f64, around: Option<(f64, f64)>, frame: &Frame) {
        let before = self.zoom;
        let wanted = (before * factor).clamp(LEAST_ZOOM, MOST_ZOOM);
        // The usual size lies on the way and must not be missed by a hair.
        let passes = (before < 1.0 && wanted > 1.0) || (before > 1.0 && wanted < 1.0);
        self.zoom = if passes || (wanted - 1.0).abs() < 0.005 { 1.0 } else { wanted };
        if frame.is_empty() {
            return;
        }
        let real = self.zoom / before;
        let axis = |off: f64, window: u32, start: i32, size: i32, at: Option<f64>| {
            let new_size = size as f64 * real;
            let at = at.unwrap_or(window as f64 / 2.0);
            // Where the point lies in the picture stays the same.
            let share = (at - start as f64) / size as f64;
            let middle = at - share * new_size + new_size / 2.0;
            let far = reach(window, new_size.round() as i32);
            if size == 0 { off } else { ((middle - window as f64 / 2.0) / new_size).clamp(-far, far) }
        };
        let PixelRect { x, y, width, height } = frame.place;
        self.off = (
            axis(self.off.0, frame.window.0, x, width, around.map(|at| at.0)),
            axis(self.off.1, frame.window.1, y, height, around.map(|at| at.1)),
        );
    }

    /// Move the picture by so many pixels of the window.
    pub fn move_by(&mut self, x: f64, y: f64, frame: &Frame) {
        if frame.is_empty() {
            return;
        }
        let PixelRect { width, height, .. } = frame.place;
        self.off.0 += x / width as f64;
        self.off.1 += y / height as f64;
        self.keep_inside(frame);
    }

    pub fn move_steps(&mut self, x: i32, y: i32, frame: &Frame) {
        let step = |steps: i32, window: u32| steps as f64 * MOVE * window as f64;
        self.move_by(step(x, frame.window.0), step(y, frame.window.1), frame);
    }

    /// Make the picture wider and higher on screen by so many steps, each side for itself.
    pub fn stretch(&mut self, x: i32, y: i32, fitting: i32, frame: &Frame) {
        if frame.is_empty() || fitting == fit::STRETCH {
            return;
        }
        let (wide, high) = (STRETCH.powi(x), STRETCH.powi(y));
        let ratio = frame.place.width as f64 / frame.place.height as f64 * wide / high;
        self.shape = Some(ratio.clamp(0.2, 5.0));
        // Another shape fits in another size, and the side that nobody has touched must not change.
        let height = frame.place.height as f64 * high;
        let plain = Look { zoom: 1.0, turn: 0, ..*self };
        let fitted = plain.view(fitting).place(frame.video, frame.window).height as f64;
        self.zoom = (height / fitted.max(1.0)).clamp(LEAST_ZOOM, MOST_ZOOM);
    }

    /// Turn by quarters, clockwise as the viewer sees it.
    pub fn turn_by(&mut self, quarters: i32) {
        // Behind one mirror everything turns the other way round.
        let seen = if self.mirror.sideways != self.mirror.upside_down { -quarters } else { quarters };
        self.turn = (self.turn as i32 + seen).rem_euclid(4) as u32;
        if quarters.rem_euclid(2) == 1 {
            self.shape = self.shape.map(|ratio| 1.0 / ratio);
        }
        for _ in 0..quarters.rem_euclid(4) {
            self.off = (-self.off.1, self.off.0);
        }
    }

    pub fn swap_sides(&mut self) {
        self.mirror.sideways = !self.mirror.sideways;
        self.off.0 = -self.off.0;
    }

    pub fn turn_over(&mut self) {
        self.mirror.upside_down = !self.mirror.upside_down;
        self.off.1 = -self.off.1;
    }

    /// The window or the picture has another size now: pull the picture back if it would leave an edge. Returns
    /// whether that was necessary.
    pub fn keep_inside(&mut self, frame: &Frame) -> bool {
        if frame.is_empty() {
            return false;
        }
        let far = (reach(frame.window.0, frame.place.width), reach(frame.window.1, frame.place.height));
        let before = self.off;
        self.off = (self.off.0.clamp(-far.0, far.0), self.off.1.clamp(-far.1, far.1));
        self.off != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: (u32, u32) = (1920, 1080);

    /// The answer of the core for a look.
    fn frame(look: &Look, fitting: i32, film: (u32, u32)) -> Frame {
        let window = (1600, 900);
        let view = look.view(fitting);
        Frame { window, place: view.place(film, window), video: view.seen(film) }
    }

    fn inside(look: &Look) -> Frame {
        frame(look, fit::INSIDE, FILM)
    }

    /// The point of the picture that lies at a pixel of the window, as shares.
    fn point_at(frame: &Frame, at: (f64, f64)) -> (f64, f64) {
        let PixelRect { x, y, width, height } = frame.place;
        ((at.0 - x as f64) / width as f64, (at.1 - y as f64) / height as f64)
    }

    #[test]
    fn the_point_under_the_pointer_stays_while_zooming() {
        let mut look = Look::default();
        let at = (400.0, 700.0);
        let before = point_at(&inside(&look), at);
        for _ in 0..12 {
            let now = inside(&look);
            look.zoom_by(1.1, Some(at), &now);
        }
        assert_eq!(look.zoom(), 314);
        let after = point_at(&inside(&look), at);
        assert!(
            (before.0 - after.0).abs() < 0.002 && (before.1 - after.1).abs() < 0.002,
            "{before:?} {after:?}"
        );
    }

    #[test]
    fn zooming_stops_at_its_ends_and_at_the_usual_size() {
        let mut look = Look::default();
        for _ in 0..100 {
            look.zoom_by(1.1, None, &Frame::default());
        }
        assert_eq!(look.zoom(), 1000);
        for _ in 0..24 {
            look.zoom_by(1.0 / 1.1, None, &Frame::default());
        }
        look.zoom_by(1.0 / 1.1, None, &Frame::default());
        assert_eq!(look.zoom(), 100, "not 97 or 92");
        for _ in 0..100 {
            look.zoom_by(1.0 / 1.05, None, &Frame::default());
        }
        assert_eq!(look.zoom(), 20);
    }

    #[test]
    fn a_large_picture_leaves_no_edge_and_a_small_one_stays_inside() {
        let mut look = Look::default();
        look.zoom_by(2.0, None, &inside(&look));
        let now = inside(&look);
        assert!(now.is_cut());
        look.move_by(-5000.0, 300.0, &now);
        let place = inside(&look).place;
        assert_eq!((place.x + place.width, place.y), (1600, -150), "the right edge, and where it was put");

        let mut small = Look::default();
        small.zoom_by(0.5, None, &inside(&small));
        let now = inside(&small);
        small.move_by(-5000.0, 5000.0, &now);
        let place = inside(&small).place;
        assert_eq!((place.x, place.y + place.height), (0, 900));
    }

    #[test]
    fn moving_goes_in_steps_of_the_window() {
        let mut look = Look::default();
        look.zoom_by(2.0, None, &inside(&look));
        let before = inside(&look);
        look.move_steps(1, -1, &before);
        let after = inside(&look);
        assert_eq!((after.place.x - before.place.x, after.place.y - before.place.y), (32, -18));
    }

    #[test]
    fn a_smaller_window_pulls_the_picture_back() {
        let mut look = Look::default();
        look.zoom_by(1.2, None, &inside(&look));
        look.move_by(-5000.0, 0.0, &inside(&look));
        assert!(!look.clone().keep_inside(&inside(&look)));
        let wide = (1920, 900);
        let place = look.view(fit::INSIDE).place(FILM, wide);
        let now = Frame { window: wide, place, video: FILM };
        assert!(look.keep_inside(&now));
        assert_eq!(look.view(fit::INSIDE).place(FILM, wide).x, 0);
    }

    #[test]
    fn wider_changes_the_width_and_taller_the_height() {
        for (film, fitting) in [(FILM, fit::INSIDE), ((1440, 1080), fit::INSIDE), (FILM, fit::PIXELS)] {
            let mut look = Look::default();
            let before = frame(&look, fitting, film).place;
            look.stretch(1, 0, fitting, &frame(&look, fitting, film));
            let wider = frame(&look, fitting, film).place;
            assert!((wider.width as f64 / before.width as f64 - 1.02).abs() < 0.002, "{film:?} {fitting}");
            assert!((wider.height - before.height).abs() <= 1, "{film:?} {fitting}");
            look.stretch(0, -1, fitting, &frame(&look, fitting, film));
            let flatter = frame(&look, fitting, film).place;
            assert!((flatter.height as f64 / before.height as f64 - 1.0 / 1.02).abs() < 0.002);
            assert!((flatter.width - wider.width).abs() <= 2);
        }
    }

    #[test]
    fn shapes_have_names() {
        let mut look = Look::default();
        assert_eq!(look.shape_name(), "動画のまま");
        let mut names = Vec::new();
        for _ in 0..7 {
            let (name, shape) = look.next_shape();
            look.set_shape(shape);
            names.push(look.shape_name());
            assert_eq!(look.shape_name(), name);
        }
        assert_eq!(names, ["16:9", "4:3", "2.35:1", "1.85:1", "1:1", "9:16", "動画のまま"]);
        look.stretch(3, 0, fit::INSIDE, &inside(&look));
        assert_eq!(look.shape_name(), "1.89:1");
        assert!(look.next_shape().1.is_none(), "back to the film");
    }

    /// Follow a corner of the film through turning and mirroring, as the core does it: first the turn, then the mirror.
    fn corner(look: &Look, mut at: (i32, i32)) -> (i32, i32) {
        for _ in 0..look.turn {
            at = (-at.1, at.0);
        }
        let Mirror { sideways, upside_down } = look.mirror;
        (if sideways { -at.0 } else { at.0 }, if upside_down { -at.1 } else { at.1 })
    }

    #[test]
    fn turning_goes_clockwise_also_behind_a_mirror() {
        for (sideways, upside_down) in [(false, false), (true, false), (false, true), (true, true)] {
            for before in 0..4 {
                let mirror = Mirror { sideways, upside_down };
                let mut look = Look { turn: before, mirror, ..Look::default() };
                for start in [(1, 2), (-1, 2)] {
                    let seen = corner(&look, start);
                    let mut turned = look;
                    turned.turn_by(1);
                    // With y pointing down, clockwise takes the right side to the bottom.
                    assert_eq!(corner(&turned, start), (-seen.1, seen.0), "{mirror:?} {before}");
                }
                look.turn_by(1);
                look.turn_by(-1);
                assert_eq!(look.turn, before);
            }
        }
    }

    #[test]
    fn what_is_in_the_middle_stays_there_while_turning() {
        let mut look = Look::default();
        look.zoom_by(3.0, Some((100.0, 100.0)), &inside(&look));
        look.set_shape(Some((4, 3)));
        let off = look.off;
        look.turn_by(1);
        assert_eq!(look.off, (-off.1, off.0));
        assert!(look.has_shape(Some((3, 4))), "an upright picture has the shape upright");
        look.swap_sides();
        assert_eq!(look.off, (off.1, off.0));
        for _ in 0..4 {
            look.turn_by(-1);
        }
        assert_eq!(look.off, (off.1, off.0));
    }
}
