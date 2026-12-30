// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! NVIDIA's libraries for super resolution, frame generation and DLSS 5, from NVIDIA's own servers. They are not in the
//! package, and without them the player lacks only these three. Whoever calls [`fetch`] has the viewer's agreement to
//! all of [`TERMS`].
//!
//! Every library is a piece of an archive on a server. It arrives as `<name>.part`, which a later try continues, is
//! unpacked into `<name>.new`, and gets its real name only when its hash is the right one. So whatever has a real name
//! is complete.

mod table;
mod unpack;
mod web;

#[cfg(test)]
mod tests;

use crate::{NAME, files};
use std::ffi::{OsString, c_void};
use std::fs::File;
use std::io::{self, ErrorKind, Write as _};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use table::PARTS;
use unpack::{hash_of, unpack};
use web::{Address, Web};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, FreeLibrary, HANDLE};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_DELETE_ON_CLOSE, FILE_GENERIC_WRITE, FileDispositionInfo,
    GetDiskFreeSpaceExW, SetFileInformationByHandle,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::{HSTRING, w};

/// Gentle to the servers, and enough to fill a usual line.
const AT_ONCE: usize = 4;
/// So many tries in a row may bring nothing worth mentioning. The pauses between them are long enough for a laptop that
/// wakes up to find its network again.
const TRIES: u32 = 5;
const WORTH_MENTIONING: u64 = 1 << 20;
/// Room on the disk that is left to others.
const SPARE: u64 = 64 << 20;
/// A virus scanner may look at a library for so long before it gets its real name.
const SCAN: Duration = Duration::from_secs(10);
/// How often it is told how far the work is, and how soon it notices that it has to end.
const GLANCE: Duration = Duration::from_millis(100);
/// Held by the program that is fetching, and gone with it.
const TURN: &str = "fetching";

/// A text that the viewer agrees to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terms {
    pub name: &'static str,
    pub address: &'static str,
}

/// The first two are about the libraries for super resolution and frame generation, the third one about the models in
/// them, the last one about DLSS 5.
pub const TERMS: [Terms; 4] = [
    Terms {
        name: "NVIDIA Software License Agreement",
        address: "https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-software-license-agreement/",
    },
    Terms {
        name: "Product-Specific Terms for NVIDIA AI Products",
        address: "https://www.nvidia.com/en-us/agreements/enterprise-software/product-specific-terms-for-ai-products/",
    },
    Terms {
        name: "NVIDIA Open Model License",
        address: "https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/",
    },
    Terms {
        name: "NVIDIA RTX SDKs License",
        address: "https://github.com/NVIDIA/DLSS/blob/v310.9.16/LICENSE.txt",
    },
];

/// Some of the libraries need Microsoft's C++ runtime, which a fresh Windows does not have. This is its installer.
pub const RUNTIME: Terms = Terms {
    name: "Microsoft Visual C++ 再頒布可能パッケージ (x64)",
    address: "https://aka.ms/vc14/vc_redist.x64.exe",
};

/// Whether that runtime is installed. Quick.
pub fn runtime_is_there() -> bool {
    [w!("msvcp140.dll"), w!("vcruntime140.dll")].into_iter().all(|name| unsafe {
        let library = LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32);
        library.map(|library| _ = FreeLibrary(library)).is_ok()
    })
}

/// Where the libraries belong: `%LOCALAPPDATA%\<name>\nvidia`.
pub fn folder() -> PathBuf {
    let local = unsafe {
        SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok().map(|path| {
            let copy = OsString::from_wide(path.as_wide());
            CoTaskMemFree(Some(path.0 as *const c_void));
            PathBuf::from(copy)
        })
    };
    local.unwrap_or_else(std::env::temp_dir).join(NAME).join("nvidia")
}

/// Whether all libraries are there, by their names and sizes. Quick.
pub fn are_there(folder: &Path) -> bool {
    REAL.are_there(folder)
}

/// How much [`fetch`] still has to bring, and 0 only when all libraries are there. Quick.
pub fn missing_bytes(folder: &Path) -> u64 {
    REAL.missing_bytes(folder)
}

/// Bring what is missing, and check what is there. Takes minutes, so it belongs on a worker thread. `tell` is called on
/// that thread, up to ten times a second, with the bytes that are there and those that there are in all. It begins with
/// what an earlier try has left, and goes back when some of that turns out to be damaged.
///
/// Setting `stop` ends it within a second, with an error as after any other failure. What has arrived stays in both
/// cases, and the next call goes on from there. While another program fetches into the same folder, this one waits for
/// it and tells how far that is.
pub fn fetch(folder: &Path, tell: impl Fn(u64, u64), stop: &AtomicBool) -> Result<(), String> {
    REAL.fetch(folder, &tell, stop)
}

/// Delete the libraries and what is left of a try, but nothing else, and the folder when it is empty then. All of them go
/// or none, because NVIDIA's code crashes when it finds only some of them. So it fails and changes nothing while a
/// program, this one or another, uses one of them or is fetching.
pub fn remove(folder: &Path) -> io::Result<()> {
    REAL.remove(folder)
}

/// A library: a piece of an archive on a server, compressed, and what has to come out of it.
#[derive(Clone, Copy)]
struct Part<'a> {
    name: &'a str,
    archive: &'a str,
    /// Where the piece begins in the archive, and how long it is.
    at: u64,
    packed: u64,
    bytes: u64,
    sha256: &'a str,
}

/// What is fetched, and how. The tests have others.
struct Job<'a> {
    parts: &'a [Part<'a>],
    /// Which places may be asked.
    allowed: fn(&Address) -> bool,
    /// Windows refuses everything else as well.
    encrypted: bool,
    /// How long a server may say nothing.
    silence: Duration,
    /// Before a new try. Twice as long before the next one.
    pause: Duration,
}

const REAL: Job<'static> = Job {
    parts: &PARTS,
    allowed: |place| place.secure,
    encrypted: true,
    silence: Duration::from_secs(15),
    pause: Duration::from_secs(1),
};

/// Why something did not work, for the log. The shell looks for some of these words, to say it in Japanese.
#[derive(Debug)]
enum Trouble {
    Stopped,
    /// A new try can help.
    Passing(String),
    Lasting(String),
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Self {
        Trouble::Lasting(match e.kind() {
            ErrorKind::StorageFull => "the disk is full".into(),
            _ => format!("the disk says: {e}"),
        })
    }
}

impl From<windows::core::Error> for Trouble {
    fn from(e: windows::core::Error) -> Self {
        Trouble::Lasting(e.to_string())
    }
}

/// The work that the threads share.
struct Work<'a> {
    next: usize,
    /// Archives that cannot be read now. The others go on.
    given_up: Vec<&'a str>,
    trouble: Option<String>,
}

fn length(file: &Path) -> Option<u64> {
    std::fs::metadata(file).ok().filter(|told| told.is_file()).map(|told| told.len())
}

impl Part<'_> {
    fn file(&self, folder: &Path) -> PathBuf {
        folder.join(self.name)
    }

    fn piece(&self, folder: &Path) -> PathBuf {
        folder.join(format!("{}.part", self.name))
    }

    fn fresh(&self, folder: &Path) -> PathBuf {
        folder.join(format!("{}.new", self.name))
    }

    fn is_there(&self, folder: &Path) -> bool {
        length(&self.file(folder)) == Some(self.bytes)
    }

    /// How much of the piece is there. A longer one is something else.
    fn begun(&self, folder: &Path) -> u64 {
        length(&self.piece(folder)).filter(|length| *length <= self.packed).unwrap_or(0)
    }

    /// What does not have to be fetched any more.
    fn arrived(&self, folder: &Path) -> u64 {
        if self.is_there(folder) { self.packed } else { self.begun(folder) }
    }
}

impl Job<'_> {
    fn all_bytes(&self) -> u64 {
        self.parts.iter().map(|part| part.packed).sum()
    }

    fn arrived(&self, folder: &Path) -> u64 {
        self.parts.iter().map(|part| part.arrived(folder)).sum()
    }

    fn missing_bytes(&self, folder: &Path) -> u64 {
        let missing = self.parts.iter().filter(|part| !part.is_there(folder));
        // A piece can have arrived without being unpacked, when the program was ended just then.
        missing.map(|part| (part.packed - part.begun(folder)).max(1)).sum()
    }

    fn are_there(&self, folder: &Path) -> bool {
        self.parts.iter().all(|part| part.is_there(folder))
    }

    fn fetch(&self, folder: &Path, tell: &dyn Fn(u64, u64), stop: &AtomicBool) -> Result<(), String> {
        std::fs::create_dir_all(folder).map_err(|e| format!("the folder cannot be made: {e}"))?;
        let _turn = self.wait_for_turn(folder, tell, stop)?;
        self.check_room(folder)?;
        let web =
            Web::open(self.allowed, self.encrypted, self.silence).map_err(|trouble| trouble.to_string())?;

        let all = self.all_bytes();
        let arrived: Vec<_> = self.parts.iter().map(|part| AtomicU64::new(part.arrived(folder))).collect();
        let work = Mutex::new(Work { next: 0, given_up: Vec::new(), trouble: None });
        let next = || {
            let work = &mut *work.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                let (part, arrived) = (self.parts.get(work.next)?, &arrived[work.next]);
                work.next += 1;
                if !work.given_up.contains(&part.archive) {
                    return Some((part, arrived));
                }
            }
        };
        let bring_all = || {
            while let Some((part, arrived)) = next() {
                let Err(trouble) = self.bring(&web, folder, part, arrived, stop) else { continue };
                let mut work = work.lock().unwrap_or_else(|e| e.into_inner());
                work.given_up.push(part.archive);
                work.trouble.get_or_insert_with(|| match trouble {
                    Trouble::Stopped => trouble.to_string(),
                    _ => format!("{}: {trouble}", part.name),
                });
            }
        };
        std::thread::scope(|scope| {
            let threads: Vec<_> =
                (0..AT_ONCE.min(self.parts.len())).map(|_| scope.spawn(bring_all)).collect();
            let mut told = None;
            while threads.iter().any(|thread| !thread.is_finished()) {
                let now = arrived.iter().map(|part| part.load(Ordering::Relaxed)).sum();
                if told != Some(now) {
                    tell(now, all);
                    told = Some(now);
                }
                std::thread::sleep(GLANCE);
            }
        });
        if let Some(trouble) = work.into_inner().unwrap_or_else(|e| e.into_inner()).trouble {
            return Err(trouble);
        }
        tell(all, all);
        Ok(())
    }

    /// Only one program works in a folder. The file that says so is opened for nobody else, and Windows deletes it when
    /// that program is done, or gone.
    fn wait_for_turn(
        &self,
        folder: &Path,
        tell: &dyn Fn(u64, u64),
        stop: &AtomicBool,
    ) -> Result<File, String> {
        let mut told = None;
        let mut denied = None;
        loop {
            match take_turn(folder) {
                Ok(turn) => return Ok(turn),
                Err(e) if is(&e, ERROR_SHARING_VIOLATION.0) => denied = None,
                // For a moment after it was let go. Later it means that nothing may be written here.
                Err(e) if is(&e, ERROR_ACCESS_DENIED.0) => {
                    if denied.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(3) {
                        return Err(format!("nothing can be written into the folder: {e}"));
                    }
                }
                Err(e) => return Err(format!("nothing can be written into the folder: {e}")),
            }
            if stop.load(Ordering::Relaxed) {
                return Err(Trouble::Stopped.to_string());
            }
            let now = self.arrived(folder);
            if told != Some(now) {
                tell(now, self.all_bytes());
                told = Some(now);
            }
            std::thread::sleep(GLANCE);
        }
    }

    /// Room for all that is missing, and for as many pieces as can be under way at once.
    fn check_room(&self, folder: &Path) -> Result<(), String> {
        let missing: Vec<&Part> = self.parts.iter().filter(|part| !part.is_there(folder)).collect();
        let mut pieces: Vec<u64> = missing.iter().map(|part| part.packed - part.arrived(folder)).collect();
        pieces.sort_unstable_by(|a, b| b.cmp(a));
        let whole: u64 = missing.iter().map(|part| part.bytes).sum();
        let needed = whole + pieces.iter().take(AT_ONCE).sum::<u64>();
        let mut free = 0;
        let asked =
            unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.is_ok();
        if asked && needed > 0 && free < needed + SPARE {
            let mb = |bytes: u64| bytes.div_ceil(1 << 20);
            return Err(format!(
                "{} MB are needed on the disk, and {} MB are free",
                mb(needed + SPARE),
                mb(free)
            ));
        }
        Ok(())
    }

    /// Bring one library to its place, or see that it is there and the right one.
    fn bring(
        &self,
        web: &Web,
        folder: &Path,
        part: &Part,
        arrived: &AtomicU64,
        stop: &AtomicBool,
    ) -> Result<(), Trouble> {
        let (file, piece, fresh) = (part.file(folder), part.piece(folder), part.fresh(folder));
        if part.is_there(folder) && hash_of(&file, stop)? == part.sha256 {
            // The program can have been ended before it came to this.
            let _ = std::fs::remove_file(&piece);
            return Ok(());
        }
        // A piece from an earlier try can be damaged, for example when the PC lost its power. That deserves a second
        // one.
        let mut from_before = part.begun(folder) > 0;
        loop {
            self.download(web, folder, part, arrived, stop)?;
            let right = unpack(&piece, &fresh, part, stop);
            if !matches!(right, Ok(true)) {
                let _ = std::fs::remove_file(&fresh);
            }
            if right? {
                let done = Instant::now();
                while let Err(e) = files::patiently(|| std::fs::rename(&fresh, &file)) {
                    if done.elapsed() > SCAN {
                        return Err(e.into());
                    }
                    wait(GLANCE, stop)?;
                }
                let _ = files::patiently(|| std::fs::remove_file(&piece));
                return Ok(());
            }
            files::patiently(|| std::fs::remove_file(&piece))?;
            arrived.store(0, Ordering::Relaxed);
            if !std::mem::take(&mut from_before) {
                return Err(Trouble::Lasting("this is not the file it should be".into()));
            }
        }
    }

    /// Fetch what is missing of a piece. New tries go on where the last one ended.
    fn download(
        &self,
        web: &Web,
        folder: &Path,
        part: &Part,
        arrived: &AtomicU64,
        stop: &AtomicBool,
    ) -> Result<(), Trouble> {
        let mut there = part.begun(folder);
        let mut file = File::options()
            .append(there > 0)
            .write(true)
            .create(true)
            .truncate(there == 0)
            .open(part.piece(folder))?;
        arrived.store(there, Ordering::Relaxed);
        let mut tries = 0;
        while there < part.packed {
            let before = there;
            let wanted = (part.at + there, part.at + part.packed - 1);
            let mut take = |block: &[u8]| {
                file.write_all(block)?;
                there += block.len() as u64;
                arrived.store(there, Ordering::Relaxed);
                Ok(())
            };
            match web.piece(part.archive, wanted, stop, &mut take) {
                Err(Trouble::Passing(why)) => {
                    tries = if there - before >= WORTH_MENTIONING { 1 } else { tries + 1 };
                    if tries >= TRIES {
                        return Err(Trouble::Passing(why));
                    }
                    wait(self.pause * (1 << (tries - 1)), stop)?;
                }
                done => done?,
            }
        }
        Ok(())
    }

    fn remove(&self, folder: &Path) -> io::Result<()> {
        if !folder.is_dir() {
            return Ok(());
        }
        let turn = take_turn(folder)?;
        let mut held = Vec::new();
        for part in self.parts {
            for file in [part.file(folder), part.piece(folder), part.fresh(folder)] {
                match hold(&file) {
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    file => held.push(file?),
                }
            }
        }
        if let Err(e) = held.iter().try_for_each(|file| goes(file, true)) {
            for file in &held {
                let _ = goes(file, false);
            }
            return Err(e);
        }
        // This is when they go.
        drop(held);
        drop(turn);
        match std::fs::remove_dir(folder) {
            Err(e) if !matches!(e.kind(), ErrorKind::DirectoryNotEmpty | ErrorKind::NotFound) => Err(e),
            _ => Ok(()),
        }
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::Stopped => f.write_str("stopped"),
            Trouble::Passing(why) | Trouble::Lasting(why) => f.write_str(why),
        }
    }
}

/// Open a file to write into it and to delete it. Windows refuses that while a program has it loaded, and as long as it is
/// open here, no program can load it.
fn hold(file: &Path) -> io::Result<File> {
    File::options().access_mode(FILE_GENERIC_WRITE.0 | DELETE.0).open(file)
}

/// Whether an open file is deleted when it is closed.
fn goes(file: &File, goes: bool) -> io::Result<()> {
    let wish = FILE_DISPOSITION_INFO { DeleteFile: goes };
    let (file, size) = (HANDLE(file.as_raw_handle()), size_of_val(&wish) as u32);
    unsafe { SetFileInformationByHandle(file, FileDispositionInfo, (&raw const wish).cast(), size)? };
    Ok(())
}

fn take_turn(folder: &Path) -> io::Result<File> {
    File::options()
        .write(true)
        .create(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(folder.join(TURN))
}

fn is(error: &io::Error, code: u32) -> bool {
    error.raw_os_error() == Some(code as i32)
}

fn wait(time: Duration, stop: &AtomicBool) -> Result<(), Trouble> {
    let begun = Instant::now();
    while begun.elapsed() < time {
        if stop.load(Ordering::Relaxed) {
            return Err(Trouble::Stopped);
        }
        std::thread::sleep(GLANCE.min(time));
    }
    Ok(())
}
