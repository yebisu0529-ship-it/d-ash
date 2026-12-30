// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Places that the pictures of the interface put the pointer on.

use super::Ui;
use super::scene::Point;

impl Ui {
    /// The place on the seek bar that belongs to a share of the video.
    pub fn seek_bar_at(&self, share: f32) -> Point {
        let seek = self.bar().seek;
        Point::new(seek.x0 + seek.w() * share, seek.middle().y)
    }

    /// The middle of a word on the sheet of the export.
    pub fn word_on_sheet(&self, row: usize, word: usize) -> Point {
        self.export_places().map_or(Point::default(), |places| places.rows[row].1[word].middle())
    }

    pub fn row_of_list(&self, index: usize) -> Point {
        self.panel_places().map_or(Point::default(), |places| self.row_place(&places, index).middle())
    }

    /// A place on one of the lines of the colours.
    pub fn color_at(&self, row: usize, share: f32) -> Point {
        let line = self.colors_places().map(|places| places.rows[row].1).unwrap_or_default();
        Point::new(line.x0 + line.w() * share, line.middle().y)
    }

    /// Pretend that a film of the list was not found.
    pub fn lose_film(&mut self, id: super::playlist::Id) {
        self.list.lose(id);
    }
}
