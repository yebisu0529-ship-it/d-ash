// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The way to the core. It loads on another thread while the window is already open, and what it says can
//! still be about the film before.

use super::{Core, PlayState, Snapshot, Source};
use std::sync::Arc;

type Call = Box<dyn FnOnce(&dyn Core)>;

enum Stage {
    /// Commands given before the core is there run in order as soon as it is.
    Loading(Vec<Call>),
    Ready(Arc<dyn Core>),
    Broken,
}

pub struct CoreLink {
    stage: Stage,
    /// Calls of `open` so far. The core counts them too and names one with every state.
    opens: u32,
    /// Nothing about the film opened last matters any more.
    left: bool,
    /// The state in which the film opened last was seen last.
    seen: PlayState,
}

/// A state of the film opened last, and what is new about it.
#[derive(Debug)]
pub struct Look {
    pub snapshot: Snapshot,
    /// Its size, duration, and tracks are known from now on.
    pub ready: bool,
    pub ended: bool,
    pub failed: bool,
}

/// What the program has to wait for before it can end.
pub enum Taken {
    Core(Arc<dyn Core>),
    /// It is still loading and will arrive or fail.
    Later,
    Nothing,
}

impl CoreLink {
    /// The link to a core that is about to load and counts from the beginning.
    pub fn new() -> CoreLink {
        CoreLink { stage: Stage::Loading(Vec::new()), opens: 0, left: false, seen: PlayState::Empty }
    }

    pub fn send(&mut self, call: impl FnOnce(&dyn Core) + 'static) {
        match &mut self.stage {
            Stage::Loading(waiting) => waiting.push(Box::new(call)),
            Stage::Ready(core) => call(&**core),
            Stage::Broken => {}
        }
    }

    pub fn open(&mut self, source: Source) {
        self.opens += 1;
        self.left = false;
        self.seen = PlayState::Empty;
        self.send(move |core| core.open(&source));
    }

    /// Another film takes the place of the present one. Until it is opened, the core still speaks of the old one.
    pub fn leave(&mut self) {
        self.left = true;
    }

    pub fn close(&mut self) {
        self.leave();
        self.send(|core| core.close());
    }

    pub fn arrived(&mut self, core: Arc<dyn Core>) {
        if let Stage::Loading(waiting) = std::mem::replace(&mut self.stage, Stage::Ready(core.clone())) {
            for call in waiting {
                call(&*core);
            }
        }
    }

    pub fn failed(&mut self) {
        self.stage = Stage::Broken;
    }

    pub fn is_broken(&self) -> bool {
        matches!(self.stage, Stage::Broken)
    }

    pub fn get(&self) -> Option<&Arc<dyn Core>> {
        match &self.stage {
            Stage::Ready(core) => Some(core),
            _ => None,
        }
    }

    /// The present state, unless it says nothing about the film opened last.
    ///
    /// While the core opens a film there is nothing to see of it. That also happens in the middle of one, for
    /// another sound track: then the state before stays valid until the film goes on.
    pub fn look(&mut self) -> Option<Look> {
        if self.left {
            return None;
        }
        let snapshot = self.get()?.snapshot();
        let state = snapshot.state;
        if snapshot.file != self.opens || matches!(state, PlayState::Empty | PlayState::Opening) {
            return None;
        }
        let before = std::mem::replace(&mut self.seen, state);
        let failed = state == PlayState::Failed;
        if failed && before == PlayState::Failed {
            return None;
        }
        Some(Look {
            ready: before == PlayState::Empty && !failed,
            ended: state == PlayState::Ended && before != PlayState::Ended,
            failed,
            snapshot,
        })
    }

    /// Hand the core out for shutdown. Later commands go nowhere.
    pub fn take(&mut self) -> Taken {
        match std::mem::replace(&mut self.stage, Stage::Broken) {
            Stage::Loading(_) => Taken::Later,
            Stage::Ready(core) => Taken::Core(core),
            Stage::Broken => Taken::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Chapter, Colors, Detail, Opt, Picture, Track, TrackKind, View};
    use super::*;
    use std::path::Path;
    use std::sync::Mutex;

    /// Says what the test tells it to, and notes which films it was asked to open.
    #[derive(Default)]
    struct Puppet {
        says: Mutex<Snapshot>,
        opened: Mutex<Vec<String>>,
    }

    impl Puppet {
        fn is(&self, file: u32, state: PlayState) {
            *self.says.lock().unwrap() = Snapshot { file, state, ..Snapshot::default() };
        }
    }

    impl Core for Puppet {
        fn open(&self, source: &Source) {
            self.opened.lock().unwrap().push(source.path.clone());
        }
        fn snapshot(&self) -> Snapshot {
            self.says.lock().unwrap().clone()
        }
        fn close(&self) {}
        fn set_paused(&self, _paused: bool) {}
        fn seek(&self, _position_ns: i64) {}
        fn step(&self, _frames: i32) {}
        fn skip_key(&self, _direction: i32) {}
        fn set_range(&self, _from_ns: Option<i64>, _to_ns: Option<i64>) {}
        fn resize(&self, _width: u32, _height: u32) {}
        fn set_view(&self, _view: &View) {}
        fn set_colors(&self, _colors: &Colors) {}
        fn set_option(&self, _option: Opt, _value: i32) {}
        fn get_option(&self, _option: Opt) -> i32 {
            0
        }
        fn tracks(&self, _kind: TrackKind) -> Vec<Track> {
            Vec::new()
        }
        fn select_track(&self, _kind: TrackKind, _id: i32) {}
        fn add_tracks(&self, _kind: TrackKind, _path: &Path) -> Option<i32> {
            None
        }
        fn chapters(&self) -> Vec<Chapter> {
            Vec::new()
        }
        fn details(&self) -> Vec<Detail> {
            Vec::new()
        }
        fn save_png(&self, _path: &Path) -> bool {
            false
        }
        fn thumbnail(&self, _position_ns: i64, _max_width: u32) -> Option<Picture> {
            None
        }
    }

    fn film(name: &str) -> Source {
        Source { path: name.into(), ..Source::default() }
    }

    fn linked() -> (CoreLink, Arc<Puppet>) {
        let (mut link, core) = (CoreLink::new(), Arc::new(Puppet::default()));
        link.arrived(core.clone());
        (link, core)
    }

    /// What is new: ready, ended, failed.
    fn news(link: &mut CoreLink) -> Option<(bool, bool, bool)> {
        link.look().map(|look| (look.ready, look.ended, look.failed))
    }

    const NOTHING_NEW: Option<(bool, bool, bool)> = Some((false, false, false));
    const READY: Option<(bool, bool, bool)> = Some((true, false, false));
    const ENDED: Option<(bool, bool, bool)> = Some((false, true, false));
    const FAILED: Option<(bool, bool, bool)> = Some((false, false, true));

    #[test]
    fn the_failure_of_the_film_before_is_not_that_of_the_next_one() {
        let (mut link, core) = linked();
        link.open(film("broken.mkv"));
        core.is(1, PlayState::Opening);
        assert_eq!(news(&mut link), None);
        link.open(film("good.mkv"));
        core.is(1, PlayState::Failed);
        assert_eq!(news(&mut link), None, "that was the first one");
        core.is(2, PlayState::Opening);
        assert_eq!(news(&mut link), None);
        core.is(2, PlayState::Playing);
        assert_eq!(news(&mut link), READY);
        assert_eq!(news(&mut link), NOTHING_NEW);
    }

    #[test]
    fn the_end_of_the_film_before_does_not_end_the_next_one() {
        let (mut link, core) = linked();
        link.open(film("a.mkv"));
        core.is(1, PlayState::Playing);
        assert_eq!(news(&mut link), READY);
        link.open(film("b.mkv"));
        core.is(1, PlayState::Ended);
        assert_eq!(news(&mut link), None);
        core.is(2, PlayState::Playing);
        assert_eq!(news(&mut link), READY);
        core.is(2, PlayState::Ended);
        assert_eq!(news(&mut link), ENDED);
        assert_eq!(news(&mut link), NOTHING_NEW, "an end is told once");
        core.is(2, PlayState::Playing);
        assert_eq!(news(&mut link), NOTHING_NEW);
        core.is(2, PlayState::Ended);
        assert_eq!(news(&mut link), ENDED, "and again after the film went on");
    }

    #[test]
    fn a_failure_is_told_once() {
        let (mut link, core) = linked();
        link.open(film("broken.mkv"));
        core.is(1, PlayState::Failed);
        assert_eq!(news(&mut link), FAILED);
        assert_eq!(news(&mut link), None);
    }

    /// The core opens the film again for another sound track, under the same number.
    #[test]
    fn a_film_that_opens_again_keeps_its_state_meanwhile() {
        let (mut link, core) = linked();
        link.open(film("a.mkv"));
        core.is(1, PlayState::Paused);
        assert_eq!(news(&mut link), READY);
        core.is(1, PlayState::Opening);
        assert_eq!(news(&mut link), None);
        core.is(1, PlayState::Paused);
        assert_eq!(news(&mut link), NOTHING_NEW, "not ready a second time");
    }

    #[test]
    fn nothing_more_is_heard_of_a_film_that_was_closed() {
        let (mut link, core) = linked();
        link.open(film("a.mkv"));
        core.is(1, PlayState::Playing);
        assert_eq!(news(&mut link), READY);
        link.close();
        assert_eq!(news(&mut link), None, "the core may not have closed it yet");
        link.open(film("a.mkv"));
        core.is(2, PlayState::Playing);
        assert_eq!(news(&mut link), READY);
    }

    #[test]
    fn films_opened_while_the_core_loads_are_counted_like_the_core_counts() {
        let (mut link, core) = (CoreLink::new(), Arc::new(Puppet::default()));
        link.open(film("a.mkv"));
        link.open(film("b.mkv"));
        link.arrived(core.clone());
        assert_eq!(*core.opened.lock().unwrap(), ["a.mkv", "b.mkv"]);
        core.is(1, PlayState::Failed);
        assert_eq!(news(&mut link), None);
        core.is(2, PlayState::Playing);
        assert_eq!(news(&mut link), READY);
    }

    #[test]
    fn the_end_of_the_program_knows_that_a_core_is_still_to_come() {
        assert!(matches!(CoreLink::new().take(), Taken::Later));
        assert!(matches!(linked().0.take(), Taken::Core(_)));
        let mut broken = CoreLink::new();
        broken.failed();
        assert!(matches!(broken.take(), Taken::Nothing));
    }
}
