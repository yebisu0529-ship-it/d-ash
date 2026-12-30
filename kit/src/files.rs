// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Replacing a file in one step.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, ErrorKind, Write as _};
use std::path::Path;
use std::time::Duration;
use windows::Win32::Foundation::ERROR_SHARING_VIOLATION;

/// Whoever reads the file, and whatever fails in between, it is the old or the new version as a whole.
pub fn replace(file: &Path, contents: &[u8]) -> io::Result<()> {
    // A name of our own, and never a file that is already there.
    let names = (1..).map(|n| {
        let mut name = file.file_name().map(OsString::from).unwrap_or_default();
        name.push(format!(".{}-{n}.tmp", std::process::id()));
        file.with_file_name(name)
    });
    let mut made = names.map(|name| (File::create_new(&name), name));
    let (mut out, fresh) = loop {
        match made.next().expect("names never end") {
            (Ok(out), name) => break (out, name),
            (Err(e), _) if e.kind() == ErrorKind::AlreadyExists => {}
            (Err(e), _) => return Err(e),
        }
    };
    let written = out.write_all(contents).and_then(|()| out.sync_all());
    drop(out);
    let done = written.and_then(|()| patiently(|| std::fs::rename(&fresh, file)));
    if done.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
    done
}

/// A virus scanner or an indexer can hold a file for a moment, and the new one even more likely than the old one.
pub fn patiently(act: impl Fn() -> io::Result<()>) -> io::Result<()> {
    let held = |e: &io::Error| {
        e.kind() == ErrorKind::PermissionDenied || e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32)
    };
    for _ in 0..10 {
        match act() {
            Err(e) if held(&e) => std::thread::sleep(Duration::from_millis(30)),
            done => return done,
        }
    }
    act()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

    #[test]
    fn a_file_is_replaced_although_somebody_holds_it_for_a_moment() {
        let folder = Scratch::new("replace");
        let file = folder.file("list.txt", "old");
        let held = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(&file).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                drop(held);
            });
            replace(&file, b"new").unwrap();
        });
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert_eq!(folder.names(), ["list.txt"]);
    }

    #[test]
    fn a_new_file_that_is_being_scanned_is_waited_for() {
        let folder = Scratch::new("scanned");
        let (fresh, file) = (folder.file("fresh", "new"), folder.file("file", "old"));
        let held = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(&fresh).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                drop(held);
            });
            patiently(|| std::fs::rename(&fresh, &file)).unwrap();
        });
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
    }
}
