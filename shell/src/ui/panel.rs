// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The playlist at the right over the picture: which rows are on screen, which ones are chosen, and how they are
//! dragged. What is in the list and what follows is in [`super::playlist`].

use super::actions::ListCommand;
use super::events::{Dialog, How, Start};
use super::keys::{Chord, Modifiers};
use super::layout::MARGIN;
use super::menu::Menu;
use super::playlist::Id;
use super::pointer::Grab;
use super::scene::{Point, Rect};
use super::{Effect, Ui, words};
use std::collections::HashSet;
use std::ops::Range;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub(super) const ROW: f32 = 34.0;
const WIDTH: f32 = 380.0;
/// Above the first row: the title of the list.
const HEAD: f32 = 62.0;
/// Below the last row: the time over the seek bar.
const FOOT: f32 = 26.0;
const ROWS_PER_NOTCH: f32 = 3.0;

#[derive(Clone, Debug, Default)]
pub(super) struct Panel {
    open: bool,
    /// How much of the list is above the first row on screen.
    scroll: f32,
    chosen: HashSet<Id>,
    /// Where a range of chosen rows begins.
    anchor: Option<Id>,
    /// The row that the arrows move from.
    lead: Option<Id>,
    /// Arrows, Enter, and Delete belong to the list.
    pub has_keys: bool,
    /// The last press on a row, for a double click.
    pressed: Option<(i64, Id)>,
}

impl Panel {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_chosen(&self, id: Id) -> bool {
        self.chosen.contains(&id)
    }
}

pub(super) struct PanelPlaces {
    /// Clicks here never reach the picture.
    pub area: Rect,
    /// Left end and middle of the title.
    pub title: Point,
    /// The three dots.
    pub menu: Rect,
    /// The part of the list that is on screen.
    pub rows: Rect,
}

impl Ui {
    /// Whether the list is on screen. What opens at the same side covers it for a while.
    pub(super) fn panel_visible(&self) -> bool {
        self.panel.open && !self.sheet_at_right()
    }

    pub(super) fn panel_places(&self) -> Option<PanelPlaces> {
        if !self.panel_visible() {
            return None;
        }
        let (w, h) = (self.size.w, self.size.h);
        let left = w - WIDTH.min(w / 2.0);
        let bottom = self.bar().area.y0.max(HEAD + ROW + FOOT).min(h);
        let right = w - MARGIN;
        Some(PanelPlaces {
            area: Rect { x0: left, y0: 0.0, x1: w, y1: bottom },
            title: Point::new(left + 18.0, MARGIN + 9.0),
            menu: Rect::centered(right - 10.0, MARGIN + 9.0, 20.0, 20.0),
            rows: Rect { x0: left, y0: HEAD, x1: w, y1: bottom - FOOT },
        })
    }

    /// The left edge of the list, for what must not run into it.
    pub(super) fn panel_edge(&self) -> Option<f32> {
        self.panel_places().map(|places| places.area.x0)
    }

    pub(super) fn over_panel(&self, at: Point) -> bool {
        self.panel_places().is_some_and(|places| places.area.contains(at))
    }

    /// The place of a row, which can be off screen.
    pub(super) fn row_place(&self, places: &PanelPlaces, index: usize) -> Rect {
        let top = places.rows.y0 + index as f32 * ROW - self.panel.scroll;
        Rect { y0: top, y1: top + ROW, ..places.rows }
    }

    /// The rows of which something can be seen.
    pub(super) fn rows_on_screen(&self, places: &PanelPlaces) -> Range<usize> {
        let first = (self.panel.scroll / ROW) as usize;
        let last = ((self.panel.scroll + places.rows.h()) / ROW).ceil() as usize;
        first..last.min(self.list.len())
    }

    fn row_at(&self, at: Point) -> Option<usize> {
        let places = self.panel_places().filter(|places| places.rows.contains(at))?;
        let index = ((at.y - places.rows.y0 + self.panel.scroll) / ROW) as usize;
        (index < self.list.len()).then_some(index)
    }

    /// Before which film something lands that is let go here.
    fn drop_index(&self, at: Point) -> usize {
        let Some(places) = self.panel_places() else { return self.list.len() };
        let row = (at.y - places.rows.y0 + self.panel.scroll) / ROW;
        (row.round().max(0.0) as usize).min(self.list.len())
    }

    /// Where the line shows while rows are dragged.
    pub(super) fn drop_line(&self) -> Option<usize> {
        match (self.grab, self.pointer) {
            (Some(Grab::Rows { moved: true, .. }), Some(at)) => Some(self.drop_index(at)),
            _ => None,
        }
    }

    /// What becomes of files that are dropped here.
    pub fn drop_target(&self, at: Point) -> How {
        if self.over_panel(at) { How::Join(Some(self.drop_index(at))) } else { How::Play }
    }

    fn deepest_scroll(&self) -> f32 {
        let height = self.panel_places().map_or(0.0, |places| places.rows.h());
        (self.list.len() as f32 * ROW - height + 8.0).max(0.0)
    }

    fn scroll_panel(&mut self, by: f32) {
        self.panel.scroll = (self.panel.scroll + by).clamp(0.0, self.deepest_scroll());
    }

    /// Bring a row on screen, in the middle when it was off.
    fn show_row(&mut self, id: Id) {
        let (Some(index), Some(places)) = (self.list.index_of(id), self.panel_places()) else { return };
        let (top, height) = (index as f32 * ROW, places.rows.h());
        let seen = self.panel.scroll..=self.panel.scroll + height - ROW;
        if !seen.contains(&top) {
            self.panel.scroll = (top - (height - ROW) / 2.0).clamp(0.0, self.deepest_scroll());
        }
    }

    /// The film that plays has changed. Whoever has the pointer on the list is looking for something else.
    pub(super) fn follow_present(&mut self) {
        let looking = self.pointer.is_some_and(|at| self.over_panel(at));
        if let Some(present) = self.list.present().filter(|_| !looking) {
            self.show_row(present);
        }
    }

    /// The list or the window has become shorter.
    pub(super) fn settle_panel(&mut self) {
        let list = &self.list;
        let there = |id: &Id| list.index_of(*id).is_some();
        self.panel.chosen.retain(there);
        self.panel.anchor.take_if(|id| !there(id));
        self.panel.lead.take_if(|id| !there(id));
        self.scroll_panel(0.0);
    }

    pub(super) fn toggle_panel(&mut self) {
        self.panel.open = !self.panel.open;
        self.panel.has_keys = false;
        if self.panel.open {
            // Two things at one side would cover each other.
            if self.sheet_at_right() {
                self.sheet = None;
            }
            self.panel.scroll = 0.0;
            if let Some(present) = self.list.present() {
                self.show_row(present);
            }
        }
    }

    /// Open the list with one row chosen. Its keys stay with the player, because the viewer has not come here by themselves.
    pub(super) fn show_in_panel(&mut self, id: Id) {
        if !self.panel_visible() {
            self.panel.open = false;
            self.toggle_panel();
        }
        self.choose_only(id);
        self.show_row(id);
    }

    // Choosing.

    fn choose_only(&mut self, id: Id) {
        self.panel.chosen = HashSet::from([id]);
        (self.panel.anchor, self.panel.lead) = (Some(id), Some(id));
    }

    fn choose_range(&mut self, to: Id) {
        let from = self.panel.anchor.unwrap_or(to);
        let (Some(a), Some(b)) = (self.list.index_of(from), self.list.index_of(to)) else { return };
        let films = &self.list.films()[a.min(b)..=a.max(b)];
        self.panel.chosen = films.iter().map(|(id, _)| *id).collect();
        (self.panel.anchor, self.panel.lead) = (Some(from), Some(to));
    }

    /// The chosen films in the order of the list.
    fn chosen(&self) -> Vec<Id> {
        self.list.films().iter().map(|(id, _)| *id).filter(|id| self.panel.is_chosen(*id)).collect()
    }

    // Pointer.

    /// A press on the list. `false` when it was somewhere else.
    pub(super) fn press_panel(&mut self, at: Point, held: Modifiers, out: &mut Vec<Effect>) -> bool {
        let Some(places) = self.panel_places().filter(|places| places.area.contains(at)) else {
            self.panel.has_keys = false;
            return false;
        };
        self.panel.has_keys = true;
        if places.menu.grown(10.0, 10.0).contains(at) {
            out.push(Effect::OpenMenu(self.menu_below(places.menu)));
            return true;
        }
        let Some(index) = self.row_at(at) else {
            self.panel.chosen.clear();
            return true;
        };
        let id = self.list.films()[index].0;
        let again = self
            .panel
            .pressed
            .take()
            .is_some_and(|(when, row)| row == id && self.now - when < self.double_click);
        if held.shift {
            self.choose_range(id);
        } else if held.ctrl {
            if self.panel.is_chosen(id) {
                self.panel.chosen.remove(&id);
            } else {
                self.panel.chosen.insert(id);
            }
            (self.panel.anchor, self.panel.lead) = (Some(id), Some(id));
        } else if again {
            self.choose_only(id);
            self.play(id, Start::AsUsual, out);
            return true;
        } else if !self.panel.is_chosen(id) {
            // One of several chosen rows may be the beginning of a drag, so they stay chosen until it is let go.
            self.choose_only(id);
        }
        self.panel.pressed = Some((self.now, id));
        self.grab = Some(Grab::Rows { from: at, moved: false, row: id, plain: !held.shift && !held.ctrl });
        true
    }

    fn menu_below(&self, icon: Rect) -> Menu {
        let at = Point::new(icon.x1, icon.y1 + 8.0);
        Menu { entries: self.list_menu(), at, leftwards: true, upwards: false }
    }

    /// Rows are being dragged near an edge: the list moves along.
    pub(super) fn drag_rows(&mut self, at: Point) {
        let Some(places) = self.panel_places() else { return };
        const EDGE: f32 = 16.0;
        if at.y < places.rows.y0 + EDGE {
            self.scroll_panel(-ROW / 4.0);
        } else if at.y > places.rows.y1 - EDGE {
            self.scroll_panel(ROW / 4.0);
        }
    }

    pub(super) fn release_rows(&mut self, at: Point, row: Id, moved: bool, plain: bool) {
        if moved {
            self.panel.pressed = None;
            if self.over_panel(at) {
                let (chosen, index) = (self.chosen(), self.drop_index(at));
                self.list.move_to(&chosen, index);
            }
        } else if plain {
            self.choose_only(row);
        }
    }

    /// A right click on the list. `false` when it was somewhere else.
    pub(super) fn right_click_panel(&mut self, at: Point, out: &mut Vec<Effect>) -> bool {
        if !self.over_panel(at) {
            return false;
        }
        self.panel.has_keys = true;
        let entries = match self.row_at(at).map(|index| self.list.films()[index].0) {
            Some(id) => {
                if !self.panel.is_chosen(id) {
                    self.choose_only(id);
                }
                let chosen = self.chosen();
                let file = |id: &Id| self.list.get(*id).is_some_and(|film| film.place.file().is_some());
                // The folder is on the same computer as the film.
                let has_folder = |id: &Id| file(id) && self.list.may_go_to(*id);
                self.row_menu(chosen.len() == 1 && chosen.iter().all(has_folder))
            }
            None => self.list_menu(),
        };
        out.push(Effect::OpenMenu(Menu { entries, at, leftwards: false, upwards: false }));
        true
    }

    pub(super) fn wheel_panel(&mut self, notches: f32) {
        self.scroll_panel(-notches * ROWS_PER_NOTCH * ROW);
    }

    // Keys.

    /// A key while they belong to the list. `false` when it means nothing here.
    pub(super) fn key_in_panel(&mut self, chord: Chord, repeat: bool, out: &mut Vec<Effect>) -> bool {
        if !self.panel.has_keys || !self.panel_visible() {
            return false;
        }
        let Chord { key, held } = chord;
        if held.alt || held.ctrl {
            if chord == (Chord { key: VK_A, held: Modifiers { ctrl: true, ..Modifiers::default() } }) {
                self.panel.chosen = self.list.films().iter().map(|(id, _)| *id).collect();
                return true;
            }
            return false;
        }
        let page = self.panel_places().map_or(1, |places| (places.rows.h() / ROW) as i32 - 1).max(1);
        let far = self.list.len() as i32;
        let steps = match key {
            VK_UP => -1,
            VK_DOWN => 1,
            VK_PRIOR => -page,
            VK_NEXT => page,
            VK_HOME => -far,
            VK_END => far,
            VK_RETURN => {
                if !repeat {
                    self.list_command(ListCommand::PlayChosen, out);
                }
                return true;
            }
            // Beside Up and Down they are pressed by mistake, and the film must not jump then.
            VK_LEFT | VK_RIGHT => return true,
            VK_DELETE => {
                self.list_command(ListCommand::RemoveChosen, out);
                return true;
            }
            VK_ESCAPE => {
                self.panel.has_keys = false;
                return true;
            }
            _ => return false,
        };
        if far > 0 {
            let present = self.panel.lead.or(self.list.present()).and_then(|id| self.list.index_of(id));
            // The first arrow chooses the row where the eye is, and only the next one moves on.
            let begin = if self.panel.chosen.is_empty() { present.map_or(0, |at| at as i32) } else { -1 };
            let from = present.map_or(0, |at| at as i32);
            let to = if begin >= 0 && steps.abs() == 1 { begin } else { (from + steps).clamp(0, far - 1) };
            let id = self.list.films()[to as usize].0;
            if held.shift {
                self.choose_range(id)
            } else {
                self.choose_only(id)
            }
            self.show_row(id);
        }
        true
    }

    // What the list can do.

    pub(super) fn list_command(&mut self, command: ListCommand, out: &mut Vec<Effect>) {
        let chosen = self.chosen();
        match command {
            ListCommand::PlayChosen => {
                let wanted =
                    self.panel.lead.filter(|id| self.panel.is_chosen(*id)).or(chosen.first().copied());
                if let Some(id) = wanted {
                    self.play(id, Start::AsUsual, out);
                }
            }
            ListCommand::ChosenNext => self.list.play_next(&chosen),
            ListCommand::ShowChosenInFolder => {
                let film = chosen.first().and_then(|id| self.list.get(*id));
                out.extend(film.map(|film| Effect::ShowInFolder(film.place.clone())));
            }
            ListCommand::RemoveChosen => {
                // The row that comes into the place of the last one is the next to go.
                let last = chosen.last().and_then(|id| self.list.index_of(*id));
                self.list.remove(&chosen);
                self.settle_panel();
                if let Some(last) = last.filter(|_| self.list.len() > 0) {
                    let index = (last + 1).saturating_sub(chosen.len()).min(self.list.len() - 1);
                    self.choose_only(self.list.films()[index].0);
                }
            }
            ListCommand::AddFiles => out.push(Effect::Ask(Dialog::AddFilms(How::Join(None)))),
            ListCommand::AddFolder => out.push(Effect::Ask(Dialog::AddFolder(How::Join(None)))),
            ListCommand::OpenList => out.push(Effect::Ask(Dialog::OpenList)),
            ListCommand::SaveList => out.push(Effect::Ask(Dialog::SaveList)),
            ListCommand::Sort(by) => self.list.sort(by),
            ListCommand::Reverse => self.list.reverse(),
            ListCommand::Mix => self.list.mix_list(),
            ListCommand::RemoveMissing => {
                let missing = self.list.films().iter().filter(|(_, film)| film.missing).map(|(id, _)| *id);
                let missing: Vec<Id> = missing.collect();
                self.list.remove(&missing);
                self.settle_panel();
            }
            ListCommand::Clear => {
                let all: Vec<Id> = self.list.films().iter().map(|(id, _)| *id).collect();
                self.list.remove(&all);
                self.settle_panel();
            }
        }
        if matches!(command, ListCommand::Sort(_) | ListCommand::Reverse | ListCommand::Mix) {
            self.follow_present();
        }
    }

    /// `12本 1:23:45`
    pub(super) fn list_summary(&self) -> String {
        let length = self.list.length_ns().filter(|_| self.list.len() > 0);
        let count = words::films(self.list.len());
        length.map_or(count.clone(), |ns| format!("{count}  {}", words::clock(ns, 0)))
    }
}
