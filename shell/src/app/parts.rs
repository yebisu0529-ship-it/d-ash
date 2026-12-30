// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! NVIDIA's libraries on this PC: what is there, how they come and go, and the core that begins anew afterwards.

use super::App;
use crate::cli::Pretence;
use crate::core::link::Taken;
use crate::core::{Core, Source};
use crate::parts::{Nvidia, StandIn, Supplier};
use crate::ui::choices::Setting;
use crate::ui::events::PartsEvent;
use crate::ui::{Event, words};
use crate::workers::{Mail, spawn};
use crate::{log, program};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Where the libraries are or belong, and who brings them.
pub(super) struct Parts {
    pub folder: PathBuf,
    pub supplier: Arc<dyn Supplier>,
    /// The viewer has had them fetched, so they can go again. Those beside the program belong to it, and they stay even when
    /// the viewer has wished some others away.
    pub removable: bool,
    /// Set to stop loading them.
    pub stop: Option<Arc<AtomicBool>>,
    /// They go as soon as no core uses them.
    leaving: bool,
}

impl Parts {
    /// Whoever only pretends that they are missing, or has a simulated core, which needs none, gets a stand-in with a folder
    /// of its own beside `settings`.
    pub fn new(pretend: Option<Pretence>, demo: bool, settings: Option<&Path>) -> Parts {
        let real = program::nvidia();
        let pretends = matches!(pretend, Some(Pretence::NoParts | Pretence::NoRuntime));
        if !pretends && !demo {
            let removable = !program::is_delivered(&real);
            return Parts { folder: real, supplier: Arc::new(Nvidia), removable, stop: None, leaving: false };
        }
        let scratch = settings.map(|file| file.with_file_name("koma-stand-in"));
        let folder = scratch
            .unwrap_or_else(|| std::env::temp_dir().join(format!("koma-stand-in-{}", std::process::id())));
        let source = Some(real).filter(|real| !demo && real.is_dir());
        let runtime = pretend != Some(Pretence::NoRuntime);
        let stand_in = if pretends { StandIn::new(source, runtime) } else { StandIn::with_everything() };
        Parts { folder, supplier: Arc::new(stand_in), removable: true, stop: None, leaving: false }
    }

    fn missing(&self) -> u64 {
        self.supplier.missing(&self.folder)
    }

    /// With all that they need.
    pub fn are_there(&self) -> bool {
        self.missing() == 0 && self.supplier.has_runtime()
    }

    /// The folder for the core and the export. NVIDIA's code ends the program when it finds only some of its libraries, so
    /// nobody is told where they are before all of them are there.
    pub fn usable(&self) -> PathBuf {
        if self.are_there() { self.folder.clone() } else { self.folder.join("incomplete") }
    }

    fn found(&self) -> PartsEvent {
        let (missing, removable, runtime) = (self.missing(), self.removable, self.supplier.has_runtime());
        PartsEvent::Found { missing, removable, runtime }
    }
}

impl App {
    /// Nobody but the viewer has them loaded or deleted. A script may do that with a stand-in only.
    pub(super) fn may_change_parts(&self) -> bool {
        !self.testing() || matches!(self.pretend, Some(Pretence::NoParts | Pretence::NoRuntime))
    }

    /// They were in use when the viewer wanted them to go. Now nobody uses them yet.
    pub(super) fn finish_removal(&mut self) {
        let is_wanted = self.ui.choices().is(Setting::PartsUnwanted) && self.parts.removable;
        if !is_wanted || !self.may_change_parts() {
            return;
        }
        match self.parts.supplier.remove(&self.parts.folder) {
            Ok(()) => self.tell(Event::Parts(PartsEvent::Removed { at_once: true })),
            Err(e) => log::warn(&format!("NVIDIA's libraries are still there: {e}")),
        }
    }

    /// Tell the interface what is in the folder.
    pub(super) fn look_for_parts(&mut self) {
        let found = self.parts.found();
        self.tell(Event::Parts(found));
    }

    /// The viewer says that Microsoft's runtime is there now.
    pub(super) fn look_for_runtime(&mut self) {
        if self.parts.are_there() {
            self.parts_told(PartsEvent::Arrived { runtime: true });
        } else {
            let (why, missing) = (Some(words::NO_RUNTIME_YET.into()), self.parts.missing());
            self.tell(Event::Parts(PartsEvent::Ended { why, missing }));
        }
    }

    pub(super) fn fetch_parts(&mut self) {
        let stop = Arc::new(AtomicBool::new(false));
        self.parts.stop = Some(stop.clone());
        let (inbox, supplier, folder) =
            (self.inbox.clone(), self.parts.supplier.clone(), self.parts.folder.clone());
        log::info("the viewer has agreed to NVIDIA's terms, and the libraries are being fetched");
        spawn("koma parts", move || {
            let tell = |done, of| inbox.post(Mail::Parts(PartsEvent::Progress { done, of }));
            let done = supplier.fetch(&folder, &tell, &stop);
            let wanted = stop.load(Ordering::Relaxed);
            inbox.post(Mail::Parts(match done {
                Ok(()) => PartsEvent::Arrived { runtime: supplier.has_runtime() },
                Err(e) => {
                    log::warn(&format!("NVIDIA's libraries have not come: {e}"));
                    let why = (!wanted).then(|| words::parts_failure(&e));
                    PartsEvent::Ended { why, missing: supplier.missing(&folder) }
                }
            }));
        });
    }

    pub(super) fn stop_fetching(&mut self) {
        if let Some(stop) = self.parts.stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn parts_told(&mut self, event: PartsEvent) {
        let can_work = event == PartsEvent::Arrived { runtime: true };
        if !matches!(event, PartsEvent::Progress { .. }) {
            self.parts.stop = None;
        }
        self.tell(Event::Parts(event));
        if can_work {
            self.renew_core();
        }
    }

    /// The core that uses them goes first, because NVIDIA's code may just be loading one of them, and with it the film stops
    /// for a moment. Windows keeps those that it has loaded until the program ends.
    pub(super) fn remove_parts(&mut self) {
        if !self.parts.removable {
            return self.look_for_parts();
        }
        self.parts.leaving = true;
        self.renew_core();
    }

    // The core anew.

    /// The core looks for the libraries only when it begins. So another one takes its place, and the film goes on where it
    /// is. Everything that is said to the core meanwhile waits for the new one.
    pub(super) fn renew_core(&mut self) {
        let start_ns = if self.film_ready { self.ui.position() } else { self.start_ns };
        let paused = !self.ui.playing();
        let film = self.source.clone().filter(|_| !self.ui.has_problem());
        let before = self.core.take();
        self.expect_core();
        if let Some(source) = film {
            self.tell(Event::OpeningAgain);
            self.play(Source { start_ns, paused, ..source });
        }
        match before {
            Taken::Core(core) => self.let_go(core),
            Taken::Later => self.one_too_many = true,
            Taken::Nothing => self.core_has_left(),
        }
    }

    /// Nobody uses the libraries now.
    pub(super) fn core_has_left(&mut self) {
        if std::mem::take(&mut self.parts.leaving) {
            let removed = self.parts.supplier.remove(&self.parts.folder);
            if let Err(e) = &removed {
                log::info(&format!("NVIDIA's libraries are in use and go later: {e}"));
            }
            self.tell(Event::Parts(PartsEvent::Removed { at_once: removed.is_ok() }));
            self.look_for_parts();
        }
        self.start_core();
    }

    /// Two cores cannot share a window, so the next one starts when this one is gone.
    pub(super) fn let_go(&mut self, core: Arc<dyn Core>) {
        let inbox = self.inbox.clone();
        spawn("koma old core", move || {
            end_of(core);
            inbox.post(Mail::CoreLeft);
        });
    }
}

/// Wait until nobody uses the core any more, and end it. Destroying it under a running call would crash.
pub(super) fn end_of(core: Arc<dyn Core>) {
    while Arc::strong_count(&core) > 1 {
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(core);
}
