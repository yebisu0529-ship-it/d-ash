// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What opens over a part of the picture: the export, the colours, and what is known about the film. One at a time. The
//! film and the bar go on; Esc or a click on the picture closes it.

use super::export::{Order, Work};
use super::layout::reach;
use super::pointer::Grab;
use super::scene::{Point, Rect};
use super::{Effect, Ui};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sheet {
    /// What can be chosen for a new file.
    Export(Order),
    /// How far the export is, and the way to stop it.
    Working,
    Colors,
    /// How far it is scrolled.
    Info(f32),
    /// NVIDIA's libraries, and how far that is scrolled.
    Parts(f32),
}

impl Ui {
    fn close_or(&self, open: impl FnOnce(&Sheet) -> bool, new: Option<Sheet>) -> Option<Sheet> {
        if self.sheet.as_ref().is_some_and(open) { None } else { new }
    }

    pub(super) fn toggle_export(&mut self) {
        let new = if self.working.is_some() {
            Some(Sheet::Working)
        } else {
            let parts = !self.parts_are_missing();
            self.can_export().then(|| Sheet::Export(Order::new(&self.core, &self.choices, parts)))
        };
        self.sheet = self.close_or(|sheet| matches!(sheet, Sheet::Export(_) | Sheet::Working), new);
        self.typing = None;
    }

    pub(super) fn toggle_colors(&mut self) {
        self.sheet = self.close_or(|sheet| matches!(sheet, Sheet::Colors), Some(Sheet::Colors));
        self.typing = None;
    }

    pub(super) fn toggle_info(&mut self) {
        let new = self.is_open().then_some(Sheet::Info(0.0));
        self.sheet = self.close_or(|sheet| matches!(sheet, Sheet::Info(_)), new);
    }

    /// The choices for a new file belong to the film that was open.
    pub(super) fn forget_sheet(&mut self) {
        self.sheet.take_if(|sheet| matches!(sheet, Sheet::Export(_)));
    }

    pub(super) fn sheet_at_right(&self) -> bool {
        matches!(self.sheet, Some(Sheet::Export(_) | Sheet::Working | Sheet::Colors | Sheet::Parts(_)))
    }

    /// In a low window a sheet needs the place of the bar, which gives way then.
    pub(super) fn sheet_covers_bar(&self) -> bool {
        let area = self.sheet_area().filter(|_| self.sheet_at_right());
        area.is_some_and(|area| area.y1 > self.bar().area.y0 + 6.0)
    }

    /// Clicks here never reach the picture.
    pub(super) fn sheet_area(&self) -> Option<Rect> {
        match self.sheet? {
            Sheet::Export(_) | Sheet::Working => self.export_places().map(|places| places.area),
            Sheet::Colors => Some(self.colors_places()?.area),
            Sheet::Info(_) => Some(self.info_places()?.area),
            Sheet::Parts(_) => Some(self.parts_places()?.area),
        }
    }

    pub(super) fn over_sheet(&self, at: Point) -> bool {
        self.sheet_area().is_some_and(|area| area.contains(at))
    }

    /// A press on the sheet, on the line about the export, or beside an open sheet. `false` when it means something
    /// else.
    pub(super) fn press_sheet(&mut self, at: Point, out: &mut Vec<Effect>) -> bool {
        if self.toast_link().is_some_and(|place| reach(place).contains(at)) {
            self.toast = None;
            out.push(Effect::ShowExport);
        } else if self.over_sheet(at) {
            match self.sheet {
                Some(Sheet::Export(_) | Sheet::Working) => self.press_export(at, out),
                Some(Sheet::Colors) => self.press_colors(at, out),
                Some(Sheet::Info(_)) => self.press_info(at, out),
                Some(Sheet::Parts(_)) => self.press_parts(at, out),
                None => {}
            }
        } else if let Some(work) = self.work_at(at) {
            self.sheet = Some(match work {
                Work::Export => Sheet::Working,
                Work::Parts => Sheet::Parts(0.0),
            });
        } else if self.sheet.is_some() && !self.over_bar(at) && !self.over_panel(at) {
            self.sheet = None;
        } else {
            return false;
        }
        true
    }

    /// Whether the pointer holds something that keeps the bar on screen.
    pub(super) fn holds_control(&self) -> bool {
        matches!(self.grab, Some(Grab::Seek { .. } | Grab::Volume | Grab::Split | Grab::Color(_)))
    }
}
