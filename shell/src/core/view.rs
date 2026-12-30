// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! How the picture lies in the window, and the rule for its place.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Fit {
    /// As large as the window allows.
    #[default]
    Inside = 0,
    /// The window is full; what does not fit is cut off.
    Outside = 1,
    /// Exactly the window, whatever that does to the shape.
    Stretch = 2,
    /// One pixel of the film is one of the monitor.
    Pixels = 3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mirror {
    /// Left and right are swapped.
    pub sideways: bool,
    /// Top and bottom are swapped.
    pub upside_down: bool,
}

/// What the viewer wants. By default the picture is as large as fits, in the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub fit: Fit,
    /// Width to height of the whole picture as it is seen, or the shape that the file gives it.
    pub shape: Option<(u32, u32)>,
    /// Permille on top of `fit`, 50 to 20000.
    pub zoom: u32,
    /// How far the middle of the picture lies right of and below that of the window, in 1/10000 of its size.
    pub off: (i32, i32),
    /// Quarter turns clockwise.
    pub turn: u32,
    /// After turning.
    pub mirror: Mirror,
}

impl Default for View {
    fn default() -> View {
        View { fit: Fit::Inside, shape: None, zoom: 1000, off: (0, 0), turn: 0, mirror: Mirror::default() }
    }
}

/// A place in the window, in pixels. Parts can lie outside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl View {
    /// The size of the whole picture as it is seen, at the resolution of the file. `film` is the picture as the file
    /// means it.
    pub fn seen(&self, film: (u32, u32)) -> (u32, u32) {
        let (w, h) = self.shaped(film);
        (w.round() as u32, h.round() as u32)
    }

    fn shaped(&self, film: (u32, u32)) -> (f64, f64) {
        let (w, h) = if self.turn % 2 == 1 { (film.1, film.0) } else { film };
        let (w, h) = (w as f64, h as f64);
        match self.shape {
            Some((across, down)) if across > 0 && down > 0 => (h * across as f64 / down as f64, h),
            _ => (w, h),
        }
    }

    /// The rule of `docs/CONTRACT.md`, section 2.1. The real core follows it by itself and tells the result with
    /// every snapshot; this is for the simulated one, and for finding out what a change would do.
    pub fn place(&self, film: (u32, u32), window: (u32, u32)) -> PixelRect {
        let (w, h) = self.shaped(film);
        if w <= 0.0 || h <= 0.0 {
            return PixelRect::default();
        }
        let (across, down) = (window.0 as f64 / w, window.1 as f64 / h);
        let (across, down) = match self.fit {
            Fit::Inside => (across.min(down), across.min(down)),
            Fit::Outside => (across.max(down), across.max(down)),
            Fit::Stretch => (across, down),
            Fit::Pixels => (1.0, 1.0),
        };
        let zoom = self.zoom as f64 / 1000.0;
        let size = |v: f64| (v * zoom).round().max(2.0) as i32;
        let (width, height) = (size(w * across), size(h * down));
        let start = |window: u32, size: i32, off: i32| {
            (window as i32 - size).div_euclid(2) + (off as f64 * size as f64 / 10_000.0).round() as i32
        };
        PixelRect {
            x: start(window.0, width, self.off.0),
            y: start(window.1, height, self.off.1),
            width,
            height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: (u32, u32) = (1600, 900);

    fn place(view: View, film: (u32, u32)) -> [i32; 4] {
        let PixelRect { x, y, width, height } = view.place(film, WINDOW);
        [x, y, width, height]
    }

    #[test]
    fn every_way_to_fit() {
        let film = (1440, 1080);
        let fitted = |fit| place(View { fit, ..View::default() }, film);
        assert_eq!(fitted(Fit::Inside), [200, 0, 1200, 900]);
        assert_eq!(fitted(Fit::Outside), [0, -150, 1600, 1200]);
        assert_eq!(fitted(Fit::Stretch), [0, 0, 1600, 900]);
        assert_eq!(fitted(Fit::Pixels), [80, -90, 1440, 1080]);
    }

    #[test]
    fn zoom_and_distance_count_from_the_middle() {
        let view = View { zoom: 2000, off: (2500, -5000), ..View::default() };
        assert_eq!(place(view, (1920, 1080)), [0, -1350, 3200, 1800]);
    }

    #[test]
    fn a_turned_film_and_another_shape() {
        let turned = View { turn: 1, ..View::default() };
        assert_eq!(turned.seen((1920, 1080)), (1080, 1920));
        assert_eq!(place(turned, (1920, 1080)), [547, 0, 506, 900]);
        let shaped = View { shape: Some((4, 3)), ..View::default() };
        assert_eq!(shaped.seen((1920, 1080)), (1440, 1080));
        assert_eq!(place(shaped, (1920, 1080)), [200, 0, 1200, 900]);
    }

    #[test]
    fn without_a_picture_there_is_no_place() {
        assert_eq!(place(View::default(), (0, 0)), [0; 4]);
    }
}
