// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Carrying out what the interface asks for.

use super::{App, Exporting, glue};
use crate::core::Opt;
use crate::place::Place;
use crate::ui::actions::Command;
use crate::ui::choices::Setting;
use crate::ui::events::Effect;
use crate::ui::view::PREVIEW_WIDTH;
use crate::ui::{Event, words};
use crate::workers::{Mail, Wish, abilities, spawn};
use crate::{dialog, log, program};
use koma_kit::{association, clipboard, power};
use windows::Win32::Foundation::HWND;

impl App {
    pub(super) fn perform(&mut self, effect: Effect) {
        if self.testing() && self.touches_the_pc(&effect) {
            return println!("not in a test: {effect:?}");
        }
        match effect {
            Effect::SetPaused(paused) => self.core.send(move |core| core.set_paused(paused)),
            Effect::Seek(ns) => self.core.send(move |core| core.seek(ns)),
            Effect::Step(frames) => self.core.send(move |core| core.step(frames)),
            Effect::SkipKey(direction) => self.core.send(move |core| core.skip_key(direction)),
            Effect::SetRange(from, to) => self.core.send(move |core| core.set_range(from, to)),
            Effect::SetOption(option, value) => {
                self.core.send(move |core| core.set_option(option, value));
                // Who draws which subtitles is a fact about the film.
                if option == Opt::SubtitlePlain && self.film_ready {
                    self.tell_facts();
                }
            }
            Effect::SetView(view) => {
                self.core.send(move |core| core.set_view(&view));
                // The core says at once where the picture is now, and the next movement counts from there.
                self.look_at_core();
            }
            Effect::SetColors(colors) => self.core.send(move |core| core.set_colors(&colors)),
            Effect::SelectTrack(kind, id) => self.core.send(move |core| core.select_track(kind, id)),
            Effect::AddTracks { files, by_viewer } => self.add_tracks(files, by_viewer),
            Effect::Preview(at_ns) => {
                if let Some(core) = self.core.get().cloned() {
                    let width = (PREVIEW_WIDTH * self.scale()).round() as u32;
                    self.previews.ask(Wish::Picture { core, film: self.film_number, at_ns, width });
                }
            }

            Effect::Open(film, start) => self.open(film, start),
            Effect::Close => self.close_film(),
            Effect::FindNeighbour(offset) => self.find_neighbour(offset),
            Effect::OpenLastList => self.open_last_list(),
            Effect::ReadClipboard => self.read_clipboard(),
            Effect::Recycle(place) => self.recycle(place),
            Effect::ShowInFolder(place) => {
                if let Place::File(file) = place {
                    spawn("koma folder", move || dialog::show_in_folder(&file));
                }
            }
            Effect::Ask(dialog) => self.ask(dialog),
            Effect::ForgetHistory => self.forget_history(),
            Effect::AddFavorite(favorite) => {
                self.settings.add_favorite(favorite);
                self.show_memories();
                self.save_settings();
            }
            Effect::RemoveFavorite(index) => {
                if index < self.settings.favorites.len() {
                    self.settings.favorites.remove(index);
                }
                self.show_memories();
                self.save_settings();
            }
            Effect::StopResolving => {
                self.stop_resolving();
                self.tell(Event::Resolving(false));
                self.tell(Event::Command(Command::CloseFilm));
            }

            Effect::Volume { percent, muted } => self.sound.set_volume(percent, muted),
            Effect::ShapeSound(shape) => self.sound.set_shape(glue::sound_shape(shape)),
            Effect::UseDevice(id) => self.sound.use_device(id),

            Effect::Fullscreen(on) => {
                let setting = self.ui.choices().get(Setting::FullMonitor);
                self.window.set_fullscreen(on, self.monitor.unwrap_or(setting as usize));
                self.overlay.check_monitor();
            }
            Effect::SizeWindow(size) => {
                self.window.size_to(size, self.ui.picture_size());
                self.sized = true;
            }
            Effect::ShapeWindow => {
                self.look_at_core();
                self.window.fit(self.ui.picture_size(), true);
            }
            Effect::DragWindow => self.window.drag(),
            Effect::Frame(on) => self.window.set_framed(on),
            Effect::Minimize => self.window.minimize(),
            Effect::OpenMenu(menu) => self.menu = Some((menu, false)),
            Effect::OpenSettingsMenu(menu) => self.menu = Some((menu, true)),
            Effect::UseMediaKeys(on) => self.use_media_keys(on),
            Effect::Register(on) => {
                let inbox = self.inbox.clone();
                let program = std::env::current_exe().unwrap_or_default();
                spawn("koma registration", move || {
                    match glue::register(&program, on) {
                        Ok(()) if on => association::open_windows_settings(),
                        Ok(()) => {}
                        Err(e) => {
                            log::error(&format!("the registration failed: {e}"));
                            inbox.post(Mail::Notice(words::notice("Windowsに登録できませんでした")));
                        }
                    }
                    inbox.post(Mail::Abilities(abilities()));
                });
            }
            Effect::OpenPage(address) => spawn("koma page", move || dialog::open(address)),
            Effect::OpenLicenses => spawn("koma licenses", || dialog::open(program::licenses())),
            Effect::OpenWindowsSettings => {
                spawn("koma settings of windows", association::open_windows_settings)
            }
            Effect::Power(action) => {
                self.save_settings();
                let inbox = self.inbox.clone();
                spawn("koma power", move || {
                    if let Err(e) = power::perform(glue::power_action(action)) {
                        log::error(&format!("{action:?} failed: {e}"));
                        let text = format!("{}できませんでした", words::power(action));
                        inbox.post(Mail::Notice(words::notice(text)));
                    }
                });
            }
            Effect::Quit => self.quits = true,

            Effect::SavePicture => self.save_picture(),
            Effect::CopyPicture => self.copy_picture(),
            Effect::ContactSheet => self.contact_sheet(),
            Effect::CopyText(text) => {
                let (inbox, owner) = (self.inbox.clone(), self.window.hwnd.0 as isize);
                spawn("koma clipboard", move || {
                    if let Err(e) = clipboard::copy_text(HWND(owner as *mut _), &text) {
                        log::error(&format!("the clipboard took no text: {e}"));
                        inbox.post(Mail::Notice(words::notice("コピーできませんでした")));
                    }
                });
            }
            Effect::Export { recipe, name } => self.export(recipe, name),
            Effect::StopExport => {
                if let Exporting::Running { export, .. } = &mut self.export {
                    export.stop();
                }
            }
            Effect::FetchParts => self.fetch_parts(),
            Effect::StopFetching => self.stop_fetching(),
            Effect::RemoveParts => self.remove_parts(),
            Effect::LookForRuntime => self.look_for_runtime(),
            Effect::ShowExport => {
                if let Some(file) = self.exported.clone() {
                    spawn("koma folder", move || dialog::show_in_folder(&file));
                }
            }
        }
    }

    /// What must never happen while a script runs, because somebody works at the PC meanwhile.
    fn touches_the_pc(&self, effect: &Effect) -> bool {
        if matches!(effect, Effect::FetchParts | Effect::RemoveParts) {
            return !self.may_change_parts();
        }
        matches!(
            effect,
            Effect::ReadClipboard
                | Effect::Recycle(_)
                | Effect::ShowInFolder(_)
                | Effect::Ask(_)
                | Effect::DragWindow
                | Effect::UseMediaKeys(_)
                | Effect::Register(_)
                | Effect::OpenWindowsSettings
                | Effect::OpenPage(_)
                | Effect::OpenLicenses
                | Effect::Power(_)
                | Effect::CopyPicture
                | Effect::CopyText(_)
                | Effect::ShowExport
        )
    }
}
