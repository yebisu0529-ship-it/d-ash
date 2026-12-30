// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Who brings NVIDIA's libraries: the kit, from NVIDIA's own servers. Nobody but the viewer may start that, so while a script
//! runs, or somebody only wants to see what it looks like, a stand-in plays it.

use koma_kit::parts;
pub use koma_kit::parts::{RUNTIME, TERMS, Terms};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub trait Supplier: Send + Sync {
    /// How many bytes still have to be brought into the folder.
    fn missing(&self, folder: &Path) -> u64;
    /// Bring them, and tell the bytes that are there and those that there are in all. Takes minutes.
    fn fetch(&self, folder: &Path, tell: &dyn Fn(u64, u64), stop: &AtomicBool) -> Result<(), String>;
    /// All of them or none.
    fn remove(&self, folder: &Path) -> io::Result<()>;
    /// Whether this PC has Microsoft's C++ runtime, without which they do not work.
    fn has_runtime(&self) -> bool;
}

/// The real ones.
pub struct Nvidia;

impl Supplier for Nvidia {
    fn missing(&self, folder: &Path) -> u64 {
        parts::missing_bytes(folder)
    }

    fn fetch(&self, folder: &Path, tell: &dyn Fn(u64, u64), stop: &AtomicBool) -> Result<(), String> {
        parts::fetch(folder, tell, stop)
    }

    fn remove(&self, folder: &Path) -> io::Result<()> {
        parts::remove(folder)
    }

    fn has_runtime(&self) -> bool {
        parts::runtime_is_there()
    }
}

/// Nothing is loaded here. It takes a few seconds, and then the libraries of this PC are linked into the folder, if there
/// are any.
pub struct StandIn {
    source: Option<PathBuf>,
    arrived: AtomicU64,
    /// When Microsoft's runtime is there, as if the viewer had installed it by then.
    runtime_from: Instant,
}

impl StandIn {
    const ALL: u64 = 622_000_000;
    const STEPS: u64 = 40;
    const STEP: Duration = Duration::from_millis(if cfg!(test) { 5 } else { 80 });

    /// So long a PC without the runtime stays like that.
    const INSTALLING: Duration = Duration::from_secs(20);

    pub fn new(source: Option<PathBuf>, runtime: bool) -> StandIn {
        let runtime_from = Instant::now() + if runtime { Duration::ZERO } else { Self::INSTALLING };
        StandIn { source, arrived: AtomicU64::new(0), runtime_from }
    }

    /// Nothing is missing.
    pub fn with_everything() -> StandIn {
        StandIn { arrived: AtomicU64::new(Self::ALL), ..StandIn::new(None, true) }
    }

    /// Each library of this PC, and the link to it.
    fn links(&self, folder: &Path) -> io::Result<Vec<(PathBuf, PathBuf)>> {
        let Some(source) = &self.source else { return Ok(Vec::new()) };
        let files = std::fs::read_dir(source)?.flatten().filter(|file| file.path().is_file());
        Ok(files.map(|file| (file.path(), folder.join(file.file_name()))).collect())
    }

    fn link(&self, folder: &Path) -> io::Result<()> {
        std::fs::create_dir_all(folder)?;
        // One of the last time stays while some program uses the library.
        let missing = self.links(folder)?.into_iter().filter(|(_, link)| !link.exists());
        missing.into_iter().try_for_each(|(library, link)| std::fs::hard_link(library, link))
    }
}

impl Supplier for StandIn {
    fn missing(&self, _folder: &Path) -> u64 {
        Self::ALL - self.arrived.load(Ordering::Relaxed)
    }

    fn fetch(&self, folder: &Path, tell: &dyn Fn(u64, u64), stop: &AtomicBool) -> Result<(), String> {
        while self.missing(folder) > 0 {
            tell(self.arrived.load(Ordering::Relaxed), Self::ALL);
            std::thread::sleep(Self::STEP);
            if stop.load(Ordering::Relaxed) {
                return Err("stopped".into());
            }
            let step = (Self::ALL / Self::STEPS).min(self.missing(folder));
            self.arrived.fetch_add(step, Ordering::Relaxed);
        }
        self.link(folder).map_err(|e| format!("the disk says: {e}"))
    }

    /// Only the links go. When one of them cannot, the others come back.
    fn remove(&self, folder: &Path) -> io::Result<()> {
        if folder.is_dir() {
            let mut there =
                self.links(folder)?.into_iter().map(|(_, link)| link).filter(|link| link.exists());
            let gone = there.try_for_each(std::fs::remove_file).and_then(|()| std::fs::remove_dir(folder));
            if gone.is_err() {
                self.link(folder)?;
                return gone;
            }
        }
        self.arrived.store(0, Ordering::Relaxed);
        Ok(())
    }

    fn has_runtime(&self) -> bool {
        Instant::now() >= self.runtime_from
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn those_of_the_stand_in_go_together_or_not_at_all() {
        let place = std::env::temp_dir().join(format!("koma-parts-{}", std::process::id()));
        let (source, folder) = (place.join("source"), place.join("links"));
        std::fs::create_dir_all(&source).unwrap();
        for name in ["a.dll", "b.dll", "c.dll"] {
            std::fs::write(source.join(name), name).unwrap();
        }
        let stand_in = StandIn::new(Some(source.clone()), true);
        stand_in.fetch(&folder, &|_, _| {}, &AtomicBool::new(false)).unwrap();
        let count = |folder: &Path| std::fs::read_dir(folder).map_or(0, Iterator::count);
        for name in ["a.dll", "b.dll", "c.dll"] {
            let user = std::fs::File::options().read(true).share_mode(1).open(folder.join(name)).unwrap();
            assert!(stand_in.remove(&folder).is_err());
            assert_eq!((count(&folder), stand_in.missing(&folder)), (3, 0), "{name} is in use");
            drop(user);
        }
        stand_in.remove(&folder).unwrap();
        assert!(!folder.exists() && stand_in.missing(&folder) == StandIn::ALL);
        assert_eq!(count(&source), 3, "only the links go");
        let _ = std::fs::remove_dir_all(place);
    }
}
