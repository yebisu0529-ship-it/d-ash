// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Moving a file into the recycle bin.

use crate::NAME;
use crate::com::with_com;
use std::cell::Cell;
use std::fs::File;
use std::io::ErrorKind;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::Foundation::{E_ABORT, E_FAIL, E_INVALIDARG, HANDLE, HWND};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, GetFileInformationByHandle, MOVE_FILE_FLAGS, MoveFileExW,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance};
use windows::Win32::UI::Shell::{
    FILEOPERATION_FLAGS, FOF_NO_UI, FOFX_ADDUNDORECORD, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE,
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows::core::{Error, HRESULT, HSTRING, PCWSTR, Ref, Result as WinResult, implement};

/// The file is not in the recycle bin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotRecycled {
    /// For the log, without the name of the file.
    pub why: String,
    /// Where it is now, when it could not get its old name back. The viewer has to know that.
    pub now: Option<PathBuf>,
}

impl From<Error> for NotRecycled {
    fn from(e: Error) -> Self {
        NotRecycled { why: format!("{} ({:#010x})", e.message(), e.code().0), now: None }
    }
}

impl From<std::io::Error> for NotRecycled {
    fn from(e: std::io::Error) -> Self {
        NotRecycled { why: e.to_string(), now: None }
    }
}

/// Move a file into the recycle bin, from where the viewer can bring it back, also with Ctrl+Z in Explorer. Never deletes
/// for good: when the place has no recycle bin, the file is larger than the bin, or the disk does not know hard links, this
/// fails and the file stays. Can take long, for example while a disk wakes up.
pub fn recycle(owner: HWND, file: &Path) -> Result<(), NotRecycled> {
    recycle_with(owner, file, FOFX_ADDUNDORECORD)
}

fn recycle_with(owner: HWND, file: &Path, more: FILEOPERATION_FLAGS) -> Result<(), NotRecycled> {
    let owner = owner.0 as isize;
    // Windows does this only on a thread with an apartment of its own.
    std::thread::scope(|scope| {
        let work = || {
            with_com(COINIT_APARTMENTTHREADED, || unsafe { move_to_bin(HWND(owner as *mut _), file, more) })
        };
        scope.spawn(work).join().unwrap_or_else(|_| Err(Error::from(E_FAIL).into()))
    })
}

unsafe fn move_to_bin(owner: HWND, file: &Path, more: FILEOPERATION_FLAGS) -> Result<(), NotRecycled> {
    // A folder would take everything in it along.
    if !std::fs::symlink_metadata(file)?.is_file() {
        return Err(Error::new(E_INVALIDARG, "this is not a file").into());
    }
    let file = std::path::absolute(file)?;
    let second_name = SecondName::of(&file)?;
    let moved = ask_windows(owner, &file, more);
    match second_name.end(&file)? {
        Fate::Safe => Ok(moved?),
        Fate::Restored => Ok(moved.and(Err(Error::new(E_ABORT, "Windows would have deleted it for good")))?),
    }
}

/// `Ok` means that the file is in the bin. With an error it can be gone.
unsafe fn ask_windows(owner: HWND, file: &Path, more: FILEOPERATION_FLAGS) -> WinResult<()> {
    let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(file), None)?;
    let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
    // Without a word from Windows, which would offer to delete for good.
    work.SetOperationFlags(FOF_NO_UI | FOFX_EARLYFAILURE | FOFX_RECYCLEONDELETE | more)?;
    if !owner.is_invalid() {
        work.SetOwnerWindow(owner)?;
    }
    let outcome = Rc::new(Cell::new(None));
    let watcher: IFileOperationProgressSink = Watcher { outcome: outcome.clone() }.into();
    work.DeleteItem(&item, &watcher)?;
    let performed = work.PerformOperations();
    match outcome.get() {
        Some(Outcome::InTheBin) => Ok(()),
        Some(Outcome::NoBin) => Err(Error::new(E_ABORT, "there is no recycle bin for it")),
        Some(Outcome::Failed(code)) if code.is_err() => Err(code.into()),
        Some(Outcome::Failed(_)) => Err(Error::new(E_ABORT, "it does not fit into the recycle bin")),
        None => performed.and(Err(Error::new(E_FAIL, "Windows did nothing"))),
    }
}

/// Windows deletes a file that is larger than the bin for good, and says so only afterwards. So for as long as it works,
/// the file has a second name in its folder, and what is in it is safe.
struct SecondName {
    name: PathBuf,
    /// So many names the file has then. Moving it into the bin does not change that, and deleting it does.
    names: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    /// The file has all of its own names, be it in the bin or where it was.
    Safe,
    /// Its own name was gone, and it has it again.
    Restored,
}

/// All that others may do with a file while it is looked at.
const ANYBODY: u32 = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0;

fn names_of(file: &Path) -> WinResult<u32> {
    let file = File::options().access_mode(FILE_READ_ATTRIBUTES.0).share_mode(ANYBODY).open(file)?;
    let mut told = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut told)? };
    Ok(told.nNumberOfLinks)
}

/// Fails when somebody has that name already, where the one in the standard library would replace it.
fn rename_only(from: &Path, to: &Path) -> WinResult<()> {
    unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), MOVE_FILE_FLAGS(0)) }
}

impl SecondName {
    fn of(file: &Path) -> WinResult<SecondName> {
        // While somebody has the file open, it could not lose a name again.
        drop(File::options().access_mode(DELETE.0).share_mode(ANYBODY).open(file)?);
        for number in 1.. {
            let name = file.with_file_name(format!("{NAME}-{}-{number}.keep", std::process::id()));
            match std::fs::hard_link(file, &name) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(Error::new(E_ABORT, format!("it cannot be kept safe here: {e}"))),
                Ok(()) => {
                    let names =
                        names_of(&name).inspect_err(|_| std::fs::remove_file(&name).unwrap_or_default())?;
                    return Ok(SecondName { name, names });
                }
            }
        }
        unreachable!("numbers never end")
    }

    /// Take the second name away when the file has all the others. When one is missing, the file was deleted for good, and
    /// the second name becomes the first one. Should another file be there by now, both stay: this never takes the last
    /// name from anything.
    fn end(self, file: &Path) -> Result<Fate, NotRecycled> {
        let finish = || -> WinResult<Fate> {
            if names_of(&self.name)? >= self.names.max(2) {
                std::fs::remove_file(&self.name)?;
                Ok(Fate::Safe)
            } else {
                rename_only(&self.name, file).map(|()| Fate::Restored)
            }
        };
        // A virus scanner can hold the file for a moment.
        let mut done = finish();
        for _ in 0..20 {
            if done.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            done = finish();
        }
        done.map_err(|e| {
            let NotRecycled { why, .. } = e.into();
            NotRecycled {
                why: format!("the name for the time in between stays: {why}"),
                now: Some(self.name),
            }
        })
    }
}

#[derive(Clone, Copy)]
enum Outcome {
    InTheBin,
    NoBin,
    /// Also with a code for success. Then the file was deleted for good.
    Failed(HRESULT),
}

/// Windows tells it what it is going to do, and what came of it.
#[implement(IFileOperationProgressSink)]
struct Watcher {
    outcome: Rc<Cell<Option<Outcome>>>,
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Watcher_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> WinResult<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.outcome.set(Some(Outcome::NoBin));
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        in_the_bin: Ref<IShellItem>,
    ) -> WinResult<()> {
        if self.outcome.get().is_none() {
            let there = result.is_ok() && !in_the_bin.is_null();
            self.outcome.set(Some(if there { Outcome::InTheBin } else { Outcome::Failed(result) }));
        }
        Ok(())
    }

    fn StartOperations(&self) -> WinResult<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> WinResult<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> WinResult<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> WinResult<()> {
        Ok(())
    }
}

/// Only with files that the test itself has made. They are taken out of the bin again, and never come there at all while
/// it holds so much that Windows could make room by deleting something of the owner.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Scratch, in_unseen_process};
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;
    use windows::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};

    /// Without the note for Ctrl+Z, which the owner would find in the way of what they have done themselves.
    fn bin(file: &Path) -> Result<(), NotRecycled> {
        recycle_with(HWND::default(), file, FILEOPERATION_FLAGS(0))
    }

    fn drive(file: &Path) -> PathBuf {
        file.components().take(2).collect()
    }

    fn bytes_in_bin(file: &Path) -> i64 {
        let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        unsafe { SHQueryRecycleBinW(&HSTRING::from(drive(file).as_path()), &mut info) }.unwrap();
        info.i64Size
    }

    /// What lies in the bin for this file: the file itself, and the note where it was.
    fn in_bin(file: &Path) -> Vec<(PathBuf, PathBuf)> {
        let name: Vec<u8> = file.to_str().unwrap().encode_utf16().flat_map(u16::to_le_bytes).collect();
        let folders = std::fs::read_dir(drive(file).join("$Recycle.Bin")).unwrap().flatten();
        let notes = folders.flat_map(|folder| std::fs::read_dir(folder.path())).flatten().flatten();
        notes
            .map(|note| note.path())
            .filter(|note| note.file_name().unwrap().to_string_lossy().starts_with("$I"))
            .filter(|note| {
                std::fs::read(note).is_ok_and(|text| text.windows(name.len()).any(|part| part == name))
            })
            .map(|note| {
                let moved = note.file_name().unwrap().to_string_lossy().replacen("$I", "$R", 1);
                (note.with_file_name(moved), note)
            })
            .collect()
    }

    /// What Windows can have done with a film by the time its second name is not needed any more.
    #[test]
    fn whatever_windows_does_the_film_keeps_a_name() {
        let folder = Scratch::new("names");
        let read = |file: &Path| std::fs::read_to_string(file).unwrap();
        let film = folder.file("film.mkv", "the film");
        let begin = || SecondName::of(&film).unwrap();

        let nothing = begin();
        assert_eq!(folder.names().len(), 2);
        assert_eq!(nothing.end(&film), Ok(Fate::Safe));
        assert_eq!((folder.names(), read(&film).as_str()), (vec!["film.mkv".into()], "the film"));

        let deleted = begin();
        std::fs::remove_file(&film).unwrap();
        assert_eq!(deleted.end(&film), Ok(Fate::Restored));
        assert_eq!((folder.names(), read(&film).as_str()), (vec!["film.mkv".into()], "the film"));

        let moved = begin();
        let bin = film.with_file_name("in the bin.mkv");
        std::fs::rename(&film, &bin).unwrap();
        std::fs::write(&film, "a new film").unwrap();
        assert_eq!(moved.end(&film), Ok(Fate::Safe), "also when there is another film by now");
        assert_eq!((read(&film).as_str(), read(&bin).as_str()), ("a new film", "the film"));

        // Somebody has the film under two names. One of them was lost.
        let other = film.with_file_name("other name.mkv");
        std::fs::hard_link(&film, &other).unwrap();
        let deleted = begin();
        std::fs::remove_file(&film).unwrap();
        assert_eq!(deleted.end(&film), Ok(Fate::Restored));
        assert_eq!(folder.names().len(), 3);

        // Deleted, and another film is in its place. Neither may be lost.
        std::fs::remove_file(&other).unwrap();
        let deleted = begin();
        std::fs::remove_file(&film).unwrap();
        std::fs::write(&film, "the next film").unwrap();
        let told = deleted.end(&film).unwrap_err();
        assert_eq!(read(&film), "the next film");
        let kept = told.now.expect("the viewer is told where the film is");
        assert_eq!(read(&kept), "a new film");
        assert!(!told.why.contains("film.mkv") && !told.why.contains(".keep"), "{}", told.why);
    }

    #[test]
    fn a_film_goes_into_the_bin_and_nothing_is_ever_deleted_for_good() {
        let name = "recycle::tests::a_film_goes_into_the_bin_and_nothing_is_ever_deleted_for_good";
        in_unseen_process(name, || {
            let folder = Scratch::new("ごみ箱");
            let film = folder.file("夏 祭り.mkv", "the film");
            if bytes_in_bin(&film) > 1 << 30 {
                return println!("the bin of the owner is in use");
            }
            bin(&film).unwrap();
            assert!(folder.names().is_empty());
            let [(moved, note)] = &in_bin(&film)[..] else { panic!("it is not in the bin") };
            assert_eq!(std::fs::read_to_string(moved).unwrap(), "the film");
            std::fs::remove_file(moved).unwrap();
            std::fs::remove_file(note).unwrap();

            println!("{:?}", bin(&film).unwrap_err());
            let inner = folder.file("folder/in it.mkv", "");
            println!("{:?}", bin(inner.parent().unwrap()).unwrap_err());
            assert!(inner.exists());

            // The player itself has it open.
            let film = folder.file("open.mkv", "open");
            let held = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(&film).unwrap();
            println!("{:?}", bin(&film).unwrap_err());
            drop(held);
            assert_eq!(folder.names(), ["folder", "open.mkv"]);

            // The same folder as somebody else in the network would see it. There is no bin.
            let far = PathBuf::from(format!(r"\\localhost\{}", film.to_str().unwrap().replacen(':', "$", 1)));
            if far.exists() {
                println!("{:?}", bin(&far).unwrap_err());
                assert_eq!(folder.names(), ["folder", "open.mkv"]);
            } else {
                println!("this PC cannot be reached like one in the network");
            }

            // A film of this size does not fit into any bin. It takes no room, because nothing is in it.
            const SIZE: u64 = 8 << 40;
            let large = folder.file("large.mkv", "");
            let file = File::options().write(true).open(&large).unwrap();
            let handle = HANDLE(file.as_raw_handle());
            unsafe { DeviceIoControl(handle, FSCTL_SET_SPARSE, None, 0, None, 0, None, None) }.unwrap();
            file.set_len(SIZE).unwrap();
            let made = file.metadata().unwrap().created().unwrap();
            drop(file);
            if bytes_in_bin(&large) > 0 {
                return println!("the bin of the owner is in use");
            }
            println!("{:?}", bin(&large).unwrap_err());
            assert_eq!(folder.names(), ["folder", "large.mkv", "open.mkv"]);
            let kept = large.metadata().unwrap();
            assert_eq!((kept.len(), kept.created().unwrap()), (SIZE, made), "the same file as before");
        });
    }
}
