// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Carrying out what the viewer asks for, whether it came from a key, the menu, the bar, or the settings window.

use super::actions::{Command, WindowSize};
use super::choices::{Setting, fit, on_top};
use super::events::{Dialog, SoundShape, Start};
use super::keys::Chord;
use super::menu::Menu;
use super::messages::{Answer, NAME_TIME};
use super::playlist::Repeat;
use super::scene::Point;
use super::sheet::Sheet;
use super::{Effect, NEURAL_STRENGTH, Ui, words};
use crate::core::{Opt, TrackKind};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const KEY_ZOOM: f64 = 1.05;

impl Ui {
    // Keys.

    /// A key that goes down. What is open comes first, then the table of actions.
    pub(super) fn key(&mut self, chord: Chord, repeat: bool, out: &mut Vec<Effect>) {
        if chord.is_modifier() {
            return;
        }
        self.input_at = self.now;
        self.key_was_used = true;
        if self.asks_recycle.is_some() {
            match chord.key {
                // A held key must not answer.
                VK_RETURN | VK_DELETE => return,
                VK_ESCAPE => return self.answer(Answer::No, out),
                _ => {}
            }
        }
        if self.typing.is_some() && self.key_while_typing(chord, out) {
            return;
        }
        if self.key_in_panel(chord, repeat, out) {
            return;
        }
        if !repeat && chord == Chord::plain(VK_ESCAPE) && self.close_something(out) {
            return;
        }
        if !repeat && chord == Chord::plain(VK_RETURN) && matches!(self.sheet, Some(Sheet::Export(_))) {
            return self.start_export(out);
        }
        match self.choices.keys.action(chord) {
            Some(action) if action.repeats || !repeat => {
                if action.command == Command::HoldOriginal(true) {
                    self.held_key = Some(chord.key);
                }
                self.command(action.command, out);
            }
            Some(_) => {}
            None => self.key_was_used = false,
        }
    }

    pub(super) fn key_up(&mut self, key: VIRTUAL_KEY, out: &mut Vec<Effect>) {
        if self.held_key == Some(key) {
            self.held_key = None;
            self.hold_original(false, out);
        }
    }

    /// `false` when the key has nothing to do with the line that is being typed.
    fn key_while_typing(&mut self, chord: Chord, out: &mut Vec<Effect>) -> bool {
        match chord.key {
            VK_RETURN => self.go_to_typed(out),
            VK_ESCAPE => self.typing = None,
            VK_BACK => self.erase(),
            // Characters come on their own. A key that makes none does what it always does.
            _ if chord.held.ctrl || chord.held.alt => return false,
            key if (VK_F1.0..=VK_F24.0).contains(&key.0) || (VK_PRIOR.0..=VK_DOWN.0).contains(&key.0) => {
                return false;
            }
            _ => self.key_was_used = false,
        }
        true
    }

    /// Close whatever is open. `false` when nothing was.
    fn close_something(&mut self, out: &mut Vec<Effect>) -> bool {
        if self.resolving {
            out.push(Effect::StopResolving);
        } else if self.typing.take().is_none() && self.sheet.take().is_none() {
            return false;
        }
        true
    }

    // Commands.

    pub(super) fn command(&mut self, command: Command, out: &mut Vec<Effect>) {
        if self.is_in_vain(command) {
            return;
        }
        if self.lacks_pictures(command) {
            return self.notice("映像がありません");
        }
        if self.waits_for_parts(command) {
            // A level that was chosen in the menu is kept for the time when they are there.
            if let Command::Set(setting, level) = command {
                self.choices.set(setting, level);
                self.act_on(setting, out);
            }
            return self.open_parts();
        }
        if let Some(why) = self.refusal_of(command) {
            return self.notice(why);
        }
        match command {
            Command::Open => out.push(Effect::Ask(Dialog::OpenFilms)),
            Command::OpenFolder => out.push(Effect::Ask(Dialog::OpenFolder)),
            Command::OpenClipboard => out.push(Effect::ReadClipboard),
            Command::OpenRecent(index) => {
                if let Some(recent) = self.recents.get(index) {
                    self.open_place(recent.place.clone(), Start::AsUsual, out);
                }
            }
            Command::ForgetHistory => out.push(Effect::ForgetHistory),
            Command::ShowRecents => {
                let entries = self.recents_menu();
                self.open_menu(entries, out);
            }
            Command::OpenLastList => {
                self.expecting = true;
                out.push(Effect::OpenLastList);
            }
            Command::Reopen => {
                if let Some(film) = self.film.as_ref().map(|film| film.place.clone()) {
                    let start = match self.is_open() {
                        true => {
                            Start::At { position_ns: Some(self.position()), paused: Some(!self.playing()) }
                        }
                        false => Start::AsUsual,
                    };
                    let known = self.list.present().and_then(|id| self.list.get(id));
                    let film = known.cloned().unwrap_or_else(|| super::playlist::Film::new(film));
                    out.push(Effect::Open(film, start));
                }
            }
            Command::CloseFilm => self.close_film(out),
            Command::Recycle => {
                if self.film().is_some_and(|film| film.file().is_some()) {
                    self.ask_recycle();
                }
            }
            Command::ToggleInfo => self.toggle_info(),
            Command::ShowInFolder => {
                let file = self.film().filter(|film| film.file().is_some());
                out.extend(file.cloned().map(Effect::ShowInFolder));
            }
            Command::SavePicture if self.is_open() => out.push(Effect::SavePicture),
            Command::CopyPicture if self.is_open() => out.push(Effect::CopyPicture),
            Command::ContactSheet if self.has_previews() => out.push(Effect::ContactSheet),
            Command::SavePicture | Command::CopyPicture | Command::ContactSheet => {}
            Command::ToggleExport => self.toggle_export(),
            Command::ToggleParts => self.toggle_parts(),
            Command::AddFavorite => {
                if let Some(favorite) = self.favorite() {
                    let time = words::clock(favorite.position_ns, self.core.duration_ns);
                    out.push(Effect::AddFavorite(favorite));
                    self.say("お気に入りに登録しました", &time);
                }
            }
            Command::OpenFavorite(index) => {
                if let Some((_, favorite)) = self.favorites.get(index).cloned() {
                    self.open_favorite(favorite, out);
                }
            }
            Command::RemoveFavorite(index) => out.push(Effect::RemoveFavorite(index)),
            Command::Quit => out.push(Effect::Quit),

            Command::TogglePlay => self.toggle_play(out),
            Command::Play if !self.playing() => self.toggle_play(out),
            Command::Pause if self.playing() => self.toggle_play(out),
            Command::Play | Command::Pause => {}
            Command::Stop => self.stop(out),
            Command::Slower => self.change_speed(false, out),
            Command::Faster => self.change_speed(true, out),
            Command::Speed(permille) => self.set_speed(permille, out),
            Command::Repeat(repeat) => self.set_repeat(repeat, out),
            Command::ToggleRepeat => {
                let next = if self.list.repeat == Repeat::Film { Repeat::No } else { Repeat::Film };
                self.set_repeat(next, out);
            }
            Command::ToggleShuffle => {
                self.list.set_mixed(!self.list.is_mixed());
                self.say("順番を混ぜる", words::on_off(self.list.is_mixed()));
            }
            Command::MarkA => self.mark(false, out),
            Command::MarkB => self.mark(true, out),
            Command::ClearMarks => self.clear_marks(out),
            Command::NextMark => match self.marks {
                (None, None) => self.mark(false, out),
                (Some(_), Some(_)) => self.clear_marks(out),
                (None, Some(_)) => self.mark(false, out),
                (Some(_), None) => self.mark(true, out),
            },
            Command::AtTheEnd(action) => self.set_at_the_end(action),
            Command::TogglePlaylist => self.toggle_panel(),
            Command::List(command) => self.list_command(command, out),

            Command::Jump(seconds, direction) => {
                let seconds = self.choices.get(seconds) as i64 * direction as i64;
                self.jump(self.position() + seconds * crate::time::SECOND, out);
            }
            Command::SeekStart => self.jump(0, out),
            Command::SeekNearEnd => {
                if self.core.duration_ns > 0 {
                    self.jump(self.core.duration_ns - 5 * crate::time::SECOND, out);
                }
            }
            Command::Step(frames) => self.step(frames, out),
            Command::SkipKey(direction) => self.skip_key(direction, out),
            Command::SubtitleLine(direction) => self.subtitle_line(direction, out),
            Command::Neighbour(offset) => self.neighbour(offset, out),
            Command::NeighbourFilm(offset) => self.neighbour_film(offset, out),
            Command::Chapter(index) => self.go_to_chapter(index, out),
            Command::GoTo => self.toggle_typing(),

            Command::Set(setting, value) => self.set(setting, value, out),
            Command::Next(setting) => self.set(setting, self.choices.next(setting), out),
            Command::Change(setting, steps) => self.set(setting, self.choices.further(setting, steps), out),

            Command::Compare(compare) => self.set_compare(compare, out),
            Command::ToggleSplit => self.set_compare((self.compare != 1) as u32, out),
            Command::HoldOriginal(held) => self.hold_original(held, out),
            Command::Shape(shape) => {
                if self.change_look(|look, _, _| look.set_shape(shape), out) {
                    self.say("縦横比", &self.look.shape_name());
                }
            }
            Command::NextShape => self.command(Command::Shape(self.look.next_shape().1), out),
            Command::Zoom(steps) => self.zoom(KEY_ZOOM.powi(steps), None, out),
            Command::Stretch(x, y) => {
                if self.choices.get(Setting::Fit) == fit::STRETCH {
                    // There the window alone says how wide and high the picture is.
                    self.say_setting(Setting::Fit);
                } else if self.change_look(|look, frame, fitting| look.stretch(x, y, fitting, frame), out) {
                    self.say("縦横比", &self.look.shape_name());
                }
            }
            Command::Move(x, y) => {
                self.change_look(|look, frame, _| look.move_steps(x, y, frame), out);
            }
            Command::Center => {
                self.change_look(|look, _, _| look.center(), out);
            }
            Command::ResetView => {
                if self.change_look(|look, _, _| look.reset(), out) {
                    self.say("拡大と位置", "元どおり");
                }
            }
            Command::Turn(quarters) => {
                if self.change_look(|look, _, _| look.turn_by(quarters), out) && !self.fullscreen {
                    out.push(Effect::ShapeWindow);
                }
            }
            Command::Mirror => {
                if self.change_look(|look, _, _| look.swap_sides(), out) {
                    self.say("左右を反転", words::on_off(self.look.mirror().sideways));
                }
            }
            Command::Flip => {
                if self.change_look(|look, _, _| look.turn_over(), out) {
                    self.say("上下を反転", words::on_off(self.look.mirror().upside_down));
                }
            }
            Command::ToggleColors => self.toggle_colors(),
            Command::ShowVideoTrack(id) => {
                self.tracks.show_video(id);
                out.push(Effect::SelectTrack(TrackKind::Video, id));
            }

            Command::ToggleMute => {
                self.set_volume(self.choices.get(Setting::Volume), !self.choices.is(Setting::Muted), out);
                self.say_volume();
            }
            Command::PlaySoundTrack(id) => self.play_sound(id, out),
            Command::NextSoundTrack(offset) => self.next_sound(offset, out),
            Command::SoundDelay(steps) => self.delay_sound(steps),
            Command::UseDevice(index) => {
                self.choices.device = index.and_then(|index| self.devices.get(index).cloned());
                let device = self.choices.device.clone();
                let name = device.as_ref().map_or("Windowsの設定に従う", |device| &device.name);
                self.say("出力先", name);
                out.push(Effect::UseDevice(device.map(|device| device.id)));
            }
            Command::AddSound if self.is_open() => out.push(Effect::Ask(Dialog::AddSound)),
            Command::AddSubtitles if self.is_open() => out.push(Effect::Ask(Dialog::AddSubtitles)),
            Command::AddSound | Command::AddSubtitles => {}
            Command::ShowSubtitles(shown) => self.choose_subtitles(Some(shown), out),
            Command::NextSubtitles(offset) => self.choose_subtitles(self.tracks.next_subtitles(offset), out),
            Command::ToggleSubtitles => {
                let language = self.choices.get(Setting::SubtitleLanguage);
                self.choose_subtitles(self.tracks.switched(language), out);
            }
            Command::SubtitleDelay(steps) => self.delay_subtitles(steps),
            Command::UseFont(index) => {
                self.choices.font = index.and_then(|index| self.fonts.get(index).cloned());
            }

            Command::ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                out.push(Effect::Fullscreen(self.fullscreen));
            }
            Command::Enter => match self.sheet {
                Some(Sheet::Export(_)) => self.start_export(out),
                // A running export is too easy to stop with this key.
                Some(Sheet::Working) => {}
                _ => self.command(Command::ToggleFullscreen, out),
            },
            Command::Escape => {
                if !self.close_something(out) && self.fullscreen {
                    self.command(Command::ToggleFullscreen, out);
                }
            }
            Command::WindowSize(size) => self.size_window(size, out),
            Command::ToggleFrame => {
                self.framed = !self.framed;
                out.push(Effect::Frame(self.framed));
            }
            Command::ToggleOnTop => {
                let next =
                    if self.choices.get(Setting::OnTop) == on_top::NO { on_top::YES } else { on_top::NO };
                self.set(Setting::OnTop, next, out);
            }
            Command::Hide => {
                if self.playing() {
                    self.toggle_play(out);
                }
                out.push(Effect::Minimize);
            }
            Command::ShowMenu => {
                let entries = self.main_menu();
                self.open_menu(entries, out);
            }
            Command::ToggleSettings => self.toggle_settings(),
            Command::ToggleStats => {
                self.choices.set(Setting::Stats, self.choices.next(Setting::Stats));
                self.drift.clear();
                self.stats = None;
            }
            Command::ShowName => {
                if let Some(film) = &self.film {
                    self.show(words::notice(film.name.clone()), NAME_TIME);
                }
            }
            Command::ShowTime => {
                if self.is_open() {
                    self.show(words::position(self.position(), self.core.duration_ns), NAME_TIME);
                }
            }
        }
    }

    /// A menu that no click has asked for opens at the pointer, or in the corner.
    fn open_menu(&mut self, entries: Vec<super::menu::Entry>, out: &mut Vec<Effect>) {
        let at = self.pointer.unwrap_or(Point::new(super::layout::MARGIN, super::layout::MARGIN));
        out.push(Effect::OpenMenu(Menu { entries, at, leftwards: false, upwards: false }));
    }

    fn size_window(&mut self, size: WindowSize, out: &mut Vec<Effect>) {
        if self.fullscreen {
            self.command(Command::ToggleFullscreen, out);
        }
        out.push(Effect::SizeWindow(size));
    }

    // Settings.

    /// Change a setting, act on it, and say so.
    pub(super) fn set(&mut self, setting: Setting, value: i32, out: &mut Vec<Effect>) {
        if setting == Setting::Volume {
            self.set_volume(value, false, out);
            return self.say_volume();
        }
        self.choices.set(setting, value);
        self.act_on(setting, out);
        self.has_asked(setting);
        if self.pages.is_none() {
            self.say_setting(setting);
        }
    }

    /// What has to happen outside when a setting has another value.
    pub(super) fn act_on(&mut self, setting: Setting, out: &mut Vec<Effect>) {
        if let Some((option, value)) = self.option_of(setting) {
            out.push(Effect::SetOption(option, value));
        }
        match setting {
            Setting::Volume | Setting::Muted => out.push(self.volume()),
            Setting::Boost | Setting::Balance | Setting::Channels => out.push(self.sound_shape()),
            Setting::Fit => self.send_view(out),
            Setting::MediaKeys => out.push(Effect::UseMediaKeys(self.choices.is(Setting::MediaKeys))),
            // The last thing that the viewer has said about it counts.
            Setting::After => self.arm(None),
            Setting::History if !self.choices.is(Setting::History) => out.push(Effect::ForgetHistory),
            Setting::KeepList if !self.choices.is(Setting::KeepList) => self.last_list = None,
            _ => {}
        }
    }

    /// The option of the core that a setting stands for.
    fn option_of(&self, setting: Setting) -> Option<(Opt, i32)> {
        let value = self.choices.get(setting);
        Some(match setting {
            Setting::Smooth => (Opt::Smooth, value),
            Setting::Upscale => (Opt::Upscale, value),
            Setting::Neural => (Opt::Neural, NEURAL_STRENGTH[value as usize]),
            Setting::MaxRate => (Opt::SmoothMaxHz, value),
            Setting::Card => (Opt::Gpu, value),
            Setting::Deinterlace => (Opt::Deinterlace, value),
            Setting::EvenSound => (Opt::SoundEven, value),
            Setting::SubtitleSize => (Opt::SubtitleSize, value * 10),
            Setting::SubtitleRaise => (Opt::SubtitleRaise, value * 10),
            Setting::SubtitlePlain => (Opt::SubtitlePlain, value),
            _ => return None,
        })
    }

    fn volume(&self) -> Effect {
        let percent = self.choices.get(Setting::Volume) as u32;
        Effect::Volume { percent, muted: self.choices.is(Setting::Muted) }
    }

    fn sound_shape(&self) -> Effect {
        let value = |setting| self.choices.get(setting);
        Effect::ShapeSound(SoundShape {
            boost: value(Setting::Boost),
            balance: value(Setting::Balance),
            channels: value(Setting::Channels),
        })
    }

    /// Everything a core has to be told when it starts.
    pub fn greet_core(&self) -> Vec<Effect> {
        let settings = super::choices::SETTINGS.iter().filter_map(|row| self.option_of(row.setting));
        let present = [
            (Opt::Compare, if self.holding_original { 2 } else { self.compare as i32 }),
            (Opt::CompareAt, self.split as i32),
            (Opt::Speed, self.speed as i32),
            (Opt::Loop, (self.list.repeat == Repeat::Film) as i32),
            (Opt::SoundDelay, self.delays.sound),
            (Opt::SubtitleDelay, self.delays.subtitles),
        ];
        let mut out: Vec<Effect> =
            settings.chain(present).map(|(option, value)| Effect::SetOption(option, value)).collect();
        out.push(Effect::SetColors(self.choices.colors));
        self.send_view(&mut out);
        out
    }

    /// Everything the sound output has to be told when the program starts.
    pub fn greet_sound(&self) -> Vec<Effect> {
        let device = self.choices.device.as_ref().map(|device| device.id.clone());
        vec![self.volume(), self.sound_shape(), Effect::UseDevice(device)]
    }

    pub(super) fn set_volume(&mut self, percent: i32, muted: bool, out: &mut Vec<Effect>) {
        let before = self.volume();
        self.choices.set(Setting::Volume, percent);
        self.choices.set(Setting::Muted, muted as i32);
        let now = self.volume();
        if now != before {
            out.push(now);
        }
    }

    fn say_volume(&mut self) {
        if self.choices.is(Setting::Muted) {
            self.say_spans(words::notice("消音"));
        } else {
            self.say_setting(Setting::Volume);
        }
    }

    fn set_compare(&mut self, compare: u32, out: &mut Vec<Effect>) {
        self.compare = compare;
        out.push(Effect::SetOption(Opt::Compare, compare as i32));
        self.say(words::COMPARE, words::COMPARE_LEVELS[compare as usize]);
    }

    pub(super) fn hold_original(&mut self, held: bool, out: &mut Vec<Effect>) {
        if self.holding_original != held {
            self.holding_original = held;
            out.push(Effect::SetOption(Opt::Compare, if held { 2 } else { self.compare as i32 }));
        }
    }
}
