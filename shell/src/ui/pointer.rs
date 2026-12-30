// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the mouse does: clicks, double clicks, drags, and the wheel.

use super::actions::Command;
use super::choices::Setting;
use super::events::Start;
use super::keys::Modifiers;
use super::layout::{self, reach, share};
use super::menu::Menu;
use super::playlist::Id;
use super::scene::Point;
use super::{Effect, Pointer, SCRUB_EVERY, Ui};
use crate::core::Opt;
use crate::time::MS;

/// Movement below this is still a click.
const CLICK_SLACK: f32 = 5.0;
const SPLIT_REACH: f32 = 12.0;
const WHEEL_ZOOM: f64 = 1.1;

/// What a pressed mouse button holds on to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Grab {
    Seek {
        play_after: bool,
        at_ns: i64,
        sent: i64,
        sent_ns: i64,
    },
    Volume,
    Split,
    /// The picture: a click if it is let go here, a drag otherwise.
    Picture {
        from: Point,
        pressed: i64,
    },
    /// A picture that is larger than the window, held at this point.
    Inside(Point),
    /// Rows of the playlist. `plain` was pressed without Ctrl and Shift.
    Rows {
        from: Point,
        moved: bool,
        row: Id,
        plain: bool,
    },
    /// A line on the sheet of the colours.
    Color(usize),
}

/// The click on the picture that a double click would undo.
#[derive(Clone, Copy, Debug)]
pub(super) struct Click {
    /// When the button went down.
    pressed: i64,
    place: Point,
    was_playing: bool,
    /// Where the video had ended, if the click started it again.
    ended_at: Option<i64>,
}

impl Ui {
    pub fn pointer_shape(&self) -> Pointer {
        let free = |at: Point| !self.over_bar(at) && !self.over_sheet(at) && !self.over_panel(at);
        let on_split = || self.pointer.is_some_and(|at| self.near_split(at) && free(at));
        let resting = !self.bar_visible() && self.pointer.is_none_or(free);
        if self.grab == Some(Grab::Split) || self.grab.is_none() && on_split() {
            Pointer::MoveSplit
        } else if self.fullscreen && self.is_open() && resting && self.question().is_none() {
            Pointer::Hidden
        } else {
            Pointer::Arrow
        }
    }

    pub(super) fn over_bar(&self, at: Point) -> bool {
        self.bar_visible() && self.bar().area.contains(at)
    }

    pub(super) fn split_visible(&self) -> bool {
        self.compare == 1 && !self.holding_original && self.is_open() && self.core.traits.video
    }

    pub(super) fn near_split(&self, at: Point) -> bool {
        self.split_visible() && (at.x - self.split_x()).abs() <= SPLIT_REACH
    }

    pub(super) fn pointer_moved(&mut self, to: Point, out: &mut Vec<Effect>) {
        // Windows repeats the last position when a window appears or changes under a still pointer.
        if self.pointer.is_some_and(|from| from.distance(to) < 0.5 / self.scale) {
            return;
        }
        self.pointer = Some(to);
        self.moved_at = self.now;
        self.input_at = self.now;
        match self.grab {
            Some(Grab::Seek { .. }) => self.scrub(to),
            Some(Grab::Volume) => self.drag_volume(to, out),
            Some(Grab::Split) => self.drag_split(to, out),
            Some(Grab::Color(row)) => self.drag_color(row, to, out),
            Some(Grab::Picture { from, .. }) if from.distance(to) > CLICK_SLACK => {
                self.grab = None;
                if self.split_visible() {
                    self.grab = Some(Grab::Split);
                    self.drag_split(to, out);
                } else if self.is_open() && self.frame().is_cut() {
                    self.grab = Some(Grab::Inside(from));
                    self.drag_inside(to, out);
                } else if !self.fullscreen {
                    out.push(Effect::DragWindow);
                }
            }
            Some(Grab::Inside(_)) => self.drag_inside(to, out),
            Some(Grab::Rows { from, moved, row, plain }) => {
                let moved = moved || from.distance(to) > CLICK_SLACK;
                self.grab = Some(Grab::Rows { from, moved, row, plain });
                if moved {
                    self.drag_rows(to);
                }
            }
            Some(Grab::Picture { .. }) | None => {}
        }
    }

    pub(super) fn pressed(&mut self, at: Point, held: Modifiers, out: &mut Vec<Effect>) {
        self.input_at = self.now;
        self.pointer = Some(at);
        if self.press_lack(at, out)
            || self.press_question(at, out)
            || self.press_sheet(at, out)
            || self.press_typing(at)
            || self.press_panel(at, held, out)
            || self.press_empty(at, out)
        {
            self.click = None;
        } else if self.over_bar(at) {
            self.click = None;
            self.press_bar(at, out);
        } else if self.near_split(at) {
            self.grab = Some(Grab::Split);
        } else {
            self.press_picture(at, out);
        }
    }

    /// The first click pauses when the button comes up. A second press right after it was a double click all along, so
    /// it takes the pause back and switches full screen instead.
    fn press_picture(&mut self, at: Point, out: &mut Vec<Effect>) {
        let since = self.now - self.double_click;
        let second = |first: &Click| first.pressed >= since && first.place.distance(at) <= CLICK_SLACK;
        match self.click.take().filter(second) {
            Some(first) => {
                if self.is_open() {
                    self.set_playing(first.was_playing, out);
                    if let Some(end) = first.ended_at {
                        self.seek(end, out);
                    }
                }
                self.command(Command::ToggleFullscreen, out);
            }
            None => self.grab = Some(Grab::Picture { from: at, pressed: self.now }),
        }
    }

    fn press_typing(&mut self, at: Point) -> bool {
        let over =
            self.typing_places(&self.bar(), &*self.measure).is_some_and(|places| places.area.contains(at));
        if self.typing.is_none() || self.over_bar(at) {
            return false;
        }
        if !over {
            self.typing = None;
        }
        true
    }

    /// A press on a row of the empty window.
    fn press_empty(&mut self, at: Point, out: &mut Vec<Effect>) -> bool {
        let Some(empty) = self.empty() else { return false };
        let Some(row) = empty.rows.iter().position(|row| row.contains(at)) else { return false };
        let lists = self.last_list.is_some() as usize;
        if row < lists {
            self.command(Command::OpenLastList, out);
        } else if let Some(recent) = self.recents.get(row - lists) {
            self.open_place(recent.place.clone(), Start::AsUsual, out);
        }
        true
    }

    fn press_bar(&mut self, at: Point, out: &mut Vec<Effect>) {
        let bar = self.bar();
        let on =
            |icon: Option<super::scene::Rect>| icon.is_some_and(|icon| layout::near_icon(icon).contains(at));
        if bar.seek_hit.contains(at) {
            if self.can_jump() && self.core.duration_ns > 0 {
                let play_after = self.playing() && !self.ended();
                self.grab =
                    Some(Grab::Seek { play_after, at_ns: 0, sent: self.now - SCRUB_EVERY, sent_ns: -1 });
                if play_after {
                    out.push(Effect::SetPaused(true));
                }
                self.scrub(at);
            }
        } else if layout::near_icon(bar.play).contains(at) {
            self.toggle_play(out);
        } else if on(bar.previous) {
            self.command(Command::Neighbour(-1), out);
        } else if on(bar.next) {
            self.command(Command::Neighbour(1), out);
        } else if on(bar.export) {
            self.command(Command::ToggleExport, out);
        } else if on(bar.list) {
            self.command(Command::TogglePlaylist, out);
        } else if layout::near_icon(bar.speaker).contains(at) {
            self.command(Command::ToggleMute, out);
        } else if bar.volume.is_some_and(|line| line.grown(8.0, 14.0).contains(at)) {
            self.grab = Some(Grab::Volume);
            self.drag_volume(at, out);
        } else if layout::near_icon(bar.menu).contains(at) {
            let at = Point::new(bar.menu.x1, bar.menu.y0 - 8.0);
            out.push(Effect::OpenMenu(Menu {
                entries: self.main_menu(),
                at,
                leftwards: true,
                upwards: true,
            }));
        } else if layout::near_icon(bar.fullscreen).contains(at) {
            self.command(Command::ToggleFullscreen, out);
        } else if let Some(word) = bar.words.and_then(|w| w.iter().position(|w| reach(*w).contains(at))) {
            match word {
                0 => self.command(Command::Next(Setting::Smooth), out),
                1 => self.command(Command::Next(Setting::Upscale), out),
                2 => self.command(Command::Next(Setting::Neural), out),
                _ => self.command(Command::Compare((self.compare + 1) % 3), out),
            }
        }
    }

    pub(super) fn right_clicked(&mut self, at: Point, out: &mut Vec<Effect>) {
        (self.input_at, self.pointer) = (self.now, Some(at));
        self.click = None;
        if self.grab.is_none() && !self.right_click_panel(at, out) {
            out.push(Effect::OpenMenu(Menu {
                entries: self.main_menu(),
                at,
                leftwards: false,
                upwards: false,
            }));
        }
    }

    pub(super) fn released(&mut self, at: Point, out: &mut Vec<Effect>) {
        match self.grab {
            Some(Grab::Picture { from, pressed }) => {
                self.grab = None;
                self.click = Some(Click {
                    pressed,
                    place: from,
                    was_playing: self.playing(),
                    ended_at: self.ended().then_some(self.core.position_ns),
                });
                self.toggle_play(out);
            }
            Some(Grab::Rows { moved, row, plain, .. }) => {
                self.grab = None;
                self.release_rows(at, row, moved, plain);
            }
            _ => self.let_go(out),
        }
        if !self.window().contains(at) {
            self.pointer = None;
        }
    }

    /// The drag is over, wherever it was.
    pub(super) fn let_go(&mut self, out: &mut Vec<Effect>) {
        let Some(Grab::Seek { play_after, at_ns, sent_ns, .. }) = self.grab.take() else { return };
        if at_ns != sent_ns {
            out.push(Effect::Seek(at_ns));
        }
        self.seek_wish = self.wish(at_ns);
        if play_after {
            self.set_playing(true, out);
        }
    }

    fn scrub(&mut self, to: Point) {
        let duration = self.core.duration_ns;
        let target = (self.bar().seek_share(to.x) as f64 * duration as f64) as i64;
        if let Some(Grab::Seek { at_ns, .. }) = &mut self.grab {
            *at_ns = target.min(duration - 50 * MS).max(0);
        }
    }

    /// While the mouse is still, the last place of a drag is told a moment later.
    pub(super) fn send_scrub(&mut self, out: &mut Vec<Effect>) {
        let now = self.now;
        if let Some(Grab::Seek { at_ns, sent, sent_ns, .. }) = &mut self.grab
            && at_ns != sent_ns
            && now - *sent >= SCRUB_EVERY
        {
            (*sent, *sent_ns) = (now, *at_ns);
            out.push(Effect::Seek(*at_ns));
        }
    }

    fn drag_volume(&mut self, to: Point, out: &mut Vec<Effect>) {
        let Some(line) = self.bar().volume else { return };
        let percent = (share(line, to.x) * 100.0).round() as i32;
        self.set_volume(percent, false, out);
    }

    fn drag_split(&mut self, to: Point, out: &mut Vec<Effect>) {
        let split = (share(self.visible_picture(), to.x) * 1000.0).round() as u32;
        if split != self.split {
            self.split = split;
            out.push(Effect::SetOption(Opt::CompareAt, split as i32));
        }
    }

    fn drag_inside(&mut self, to: Point, out: &mut Vec<Effect>) {
        let Some(Grab::Inside(from)) = self.grab else { return };
        self.grab = Some(Grab::Inside(to));
        let way = |to: f32, from: f32| ((to - from) * self.scale) as f64;
        let (x, y) = (way(to.x, from.x), way(to.y, from.y));
        let frame = self.frame();
        self.look.move_by(x, y, &frame);
        self.send_view(out);
    }

    pub(super) fn wheel(&mut self, notches: f32, held: Modifiers, out: &mut Vec<Effect>) {
        self.input_at = self.now;
        let at = self.pointer;
        if at.is_some_and(|at| self.over_panel(at)) {
            return self.wheel_panel(notches);
        }
        if at.is_some_and(|at| self.scroll_info(at, -notches) || self.scroll_parts(at, -notches)) {
            return;
        }
        if held.shift {
            let pixel = |v: f32| (v * self.scale) as f64;
            let around = at.map(|at| (pixel(at.x), pixel(at.y)));
            return self.zoom(WHEEL_ZOOM.powf(notches as f64), around, out);
        }
        self.wheel += notches;
        let whole = self.wheel.trunc();
        self.wheel -= whole;
        if whole != 0.0 {
            let command = if held.ctrl {
                Command::Jump(Setting::Jump, whole as i32)
            } else {
                Command::Change(Setting::Volume, whole as i32)
            };
            self.command(command, out);
        }
    }
}
