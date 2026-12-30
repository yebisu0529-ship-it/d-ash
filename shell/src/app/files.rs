// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Files that the player writes: pictures, lists, and films with the effects. Dialogs that ask for files are here as
//! well.

use super::{App, Exporting};
use crate::contact::{self, About};
use crate::core::{ADDED_TRACKS, TrackKind};
use crate::dialog::{self, NewFile, Wanted};
use crate::export::{self, Export, Job, News, Outcome, Recipe, Sound};
use crate::log;
use crate::place::{Place, name_of};
use crate::program::NAME;
use crate::ui::events::{Dialog, Given, How};
use crate::ui::export::ExportEvent;
use crate::ui::playlist::Film;
use crate::ui::{Event, words};
use crate::workers::{self, Mail, spawn};
use koma_kit::clipboard;
use koma_kit::playlist::WRITTEN;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HWND;

/// A name in a folder that nothing has yet.
fn free_name(folder: &Path, stem: &str, extension: &str) -> Option<PathBuf> {
    let names = (1..).map(|n| if n == 1 { String::new() } else { format!(" ({n})") });
    names.map(|suffix| folder.join(format!("{stem}{suffix}.{extension}"))).find(|file| !file.exists())
}

impl App {
    /// The folder in which a dialog begins.
    fn dialog_folder(&self) -> Option<PathBuf> {
        let file = |place: &Place| place.file().and_then(Path::parent).map(Path::to_path_buf);
        self.ui
            .film()
            .and_then(file)
            .or_else(|| self.settings.files.iter().find_map(|film| file(&film.place)))
    }

    /// Open a dialog of Windows on a thread of its own, so that it does not stop the player.
    pub(super) fn ask(&mut self, asked: Dialog) {
        if asked == Dialog::SaveList {
            return self.save_list();
        }
        let (inbox, owner) = (self.inbox.clone(), self.window.hwnd.0 as isize);
        let folder = self.dialog_folder();
        self.way = None;
        let (request, film) = (self.requests.next(), self.film_number);
        let open = self.dialogs.clone();
        spawn("koma dialog", move || {
            let _open = open;
            let (owner, folder) = (HWND(owner as *mut _), folder.as_deref());
            let files = |wanted| dialog::choose_files(owner, wanted, folder);
            let (chosen, how) = match asked {
                Dialog::OpenFilms => (files(Wanted::Films), How::Play),
                Dialog::AddFilms(how) => (files(Wanted::Films), how),
                Dialog::OpenList => (files(Wanted::Lists), How::Play),
                Dialog::AddSubtitles => (files(Wanted::Subtitles), How::Play),
                Dialog::AddSound => (files(Wanted::Sound), How::Play),
                Dialog::OpenFolder => (dialog::choose_folder(owner, folder).map(|one| vec![one]), How::Play),
                Dialog::AddFolder(how) => (dialog::choose_folder(owner, folder).map(|one| vec![one]), how),
                Dialog::SaveList => (None, How::Play),
            };
            let Some(chosen) = chosen else { return };
            let given = if asked == Dialog::AddSound {
                // Here a sound file is no film of its own.
                let computers = workers::computers_of(chosen.iter().map(PathBuf::as_path));
                let tracks = chosen.into_iter().map(|file| (TrackKind::Audio, file)).collect();
                Given { tracks, computers, ..Given::default() }
            } else {
                Given { how, ..workers::look_through(chosen.into_iter().map(Place::File).collect()) }
            };
            inbox.post(Mail::Given { request, film, given: Box::new(given) });
        });
    }

    fn save_list(&mut self) {
        let films: Vec<Film> = self.ui.list().films().iter().map(|(_, film)| film.clone()).collect();
        let (inbox, owner) = (self.inbox.clone(), self.window.hwnd.0 as isize);
        let folder = self.dialog_folder().unwrap_or_default();
        let open = self.dialogs.clone();
        spawn("koma dialog", move || {
            let _open = open;
            let name = folder
                .file_name()
                .map_or("再生リスト".into(), |name| name.to_string_lossy().into_owned());
            let proposal = folder.join(format!("{name}.{}", WRITTEN[0]));
            let Some(file) = dialog::choose_new_file(HWND(owner as *mut _), NewFile::List, &proposal) else {
                return;
            };
            inbox.post(Mail::Notice(match workers::write_list(&file, &films) {
                Ok(()) => words::setting("リストを保存しました", &name_of(&file)),
                Err(e) => {
                    log::error(&format!("a list was not written: {e}"));
                    words::notice("リストを保存できませんでした")
                }
            }));
        });
    }

    // Pictures.

    /// Where pictures go. A test keeps them beside its settings.
    fn pictures_folder(&self) -> Option<PathBuf> {
        if self.testing() {
            return Some(self.saver.list_file()?.with_file_name("Pictures"));
        }
        dialog::pictures_folder().map(|pictures| pictures.join(NAME))
    }

    pub(super) fn save_picture(&mut self) {
        let (Some(core), Some(film)) = (self.core.get().cloned(), self.ui.film()) else { return };
        let time = words::clock(self.ui.position(), 0).replace(':', "-");
        let stem = format!("{} {time}", words::file_name(&film.title()));
        let (inbox, folder) = (self.inbox.clone(), self.pictures_folder());
        spawn("koma picture", move || {
            let saved = folder.and_then(|folder| {
                std::fs::create_dir_all(&folder).ok()?;
                let file = free_name(&folder, &stem, "png")?;
                core.save_png(&file).then(|| name_of(&file))
            });
            drop(core);
            inbox.post(Mail::Notice(match saved {
                Some(name) => words::setting("画像を保存しました", &format!("ピクチャ\\{NAME}\\{name}")),
                None => words::notice("画像を保存できませんでした"),
            }));
        });
    }

    pub(super) fn copy_picture(&mut self) {
        let Some(core) = self.core.get().cloned() else { return };
        let (inbox, owner) = (self.inbox.clone(), self.window.hwnd.0 as isize);
        spawn("koma copy picture", move || {
            let file = std::env::temp_dir().join(format!("koma-picture-{}.png", std::process::id()));
            let copied = if core.save_png(&file) {
                clipboard::copy_png(HWND(owner as *mut _), &file)
            } else {
                Err("the core wrote no picture".into())
            };
            drop(core);
            let _ = std::fs::remove_file(&file);
            inbox.post(Mail::Notice(words::notice(match copied {
                Ok(()) => "画像をコピーしました",
                Err(e) => {
                    log::error(&format!("no picture for the clipboard: {e}"));
                    "画像をコピーできませんでした"
                }
            })));
        });
    }

    /// Ask for a name, take pictures all over the film, and put them on one sheet.
    pub(super) fn contact_sheet(&mut self) {
        let (Some(core), Some(Place::File(film))) = (self.core.get().cloned(), self.ui.film().cloned())
        else {
            return;
        };
        let (inbox, owner) = (self.inbox.clone(), self.window.hwnd.0 as isize);
        let about = About::new(&film, self.ui.details(), self.ui.duration());
        // A script has nobody who could answer.
        let folder = self.testing().then(|| self.pictures_folder()).flatten();
        let open = self.dialogs.clone();
        spawn("koma contact sheet", move || {
            let name = format!("{} 一覧.png", Place::File(film.clone()).title());
            let target = match folder {
                Some(folder) => std::fs::create_dir_all(&folder).ok().map(|()| folder.join(name)),
                None => {
                    let proposal = film.with_file_name(name);
                    dialog::choose_new_file(HWND(owner as *mut _), NewFile::Picture, &proposal)
                }
            };
            drop(open);
            let Some(target) = target else { return };
            let tell = |done: usize, of: usize| {
                inbox.post(Mail::Progress(words::setting("場面の一覧", &format!("{done} / {of}"))));
            };
            let written = contact::write(&*core, &about, &target, tell);
            drop(core);
            inbox.post(Mail::Notice(match written {
                Ok(()) => words::setting("場面の一覧を保存しました", &name_of(&target)),
                Err(e) => {
                    log::error(&format!("no contact sheet: {e}"));
                    words::notice("場面の一覧を保存できませんでした")
                }
            }));
        });
    }

    // The export.

    /// Ask for a name and start the work.
    pub(super) fn export(&mut self, recipe: Recipe, name: String) {
        let (Exporting::No, Some(Place::File(film))) = (&self.export, self.ui.film().cloned()) else {
            return;
        };
        self.export = Exporting::Beginning;
        let sound = self.sound_for_export();
        let (inbox, owner, program) =
            (self.inbox.clone(), self.window.hwnd.0 as isize, self.exporter.clone());
        let runtime = self.parts.usable();
        // A script has nobody who could answer.
        let ask = !self.testing();
        let open = self.dialogs.clone();
        spawn("koma export dialog", move || {
            let proposal = film.with_file_name(name);
            let target = if ask {
                dialog::choose_new_file(HWND(owner as *mut _), NewFile::Film, &proposal)
            } else {
                Some(proposal)
            };
            // The dialog has asked about the file that is there now, and about no other one.
            let replaces = target.as_deref().map_or(0, export::written_at);
            drop(open);
            let Some(target) = target else { return inbox.post(Mail::ExportBegun(None)) };
            let job = Job { film, target, replaces, runtime, recipe, sound };
            match export::start(&program, &job) {
                Ok((export, work)) => {
                    inbox.post(Mail::ExportBegun(Some(Ok(export))));
                    work.follow(|news| inbox.post(Mail::ExportNews(news)));
                }
                Err(e) => inbox.post(Mail::ExportBegun(Some(Err(e.to_string())))),
            }
        });
    }

    /// What is heard now. When nobody knows which file it is from, the sheet has said that the sound of the film takes its
    /// place.
    fn sound_for_export(&self) -> Sound {
        let tracks = self.core.get().map(|core| core.tracks(TrackKind::Audio)).unwrap_or_default();
        let Some(heard) = tracks.iter().find(|track| track.selected) else { return Sound::Usual };
        if !heard.added {
            return Sound::OfFilm(heard.id);
        }
        let is_its_file = |(first, _): &&(i32, PathBuf)| first / ADDED_TRACKS == heard.id / ADDED_TRACKS;
        let file = self.origins.iter().find(is_its_file).and_then(|(_, file)| std::path::absolute(file).ok());
        file.map_or(Sound::Usual, |file| Sound::Of(file, heard.id % ADDED_TRACKS))
    }

    pub(super) fn export_begun(&mut self, begun: Option<Result<Export, String>>) {
        self.export = Exporting::No;
        match begun {
            None => {}
            Some(Ok(export)) => {
                log::info("an export begins");
                self.tell(Event::Export(ExportEvent::Started));
                self.export = Exporting::Running { export };
            }
            Some(Err(e)) => {
                log::error(&format!("koma_export.exe did not start: {e}"));
                self.tell(Event::Export(ExportEvent::Failed(words::part_is_missing("koma_export.exe"))));
            }
        }
    }

    pub(super) fn export_news(&mut self, news: News) {
        let event = match news {
            News::Progress { permille, seconds_left } => ExportEvent::Progress { permille, seconds_left },
            News::Over(outcome) => {
                let ended = std::mem::replace(&mut self.export, Exporting::No);
                match (outcome, ended) {
                    (Outcome::Done(file), Exporting::Running { .. }) => {
                        log::info("the export is done");
                        let name = name_of(&file);
                        self.exported = Some(file);
                        ExportEvent::Done { name }
                    }
                    (Outcome::Done(_) | Outcome::Stopped, _) => {
                        log::info("the export was stopped");
                        ExportEvent::Stopped
                    }
                    (Outcome::Failed(reason), _) => ExportEvent::Failed(words::export_failure(&reason)),
                }
            }
        };
        self.tell(Event::Export(event));
    }
}
