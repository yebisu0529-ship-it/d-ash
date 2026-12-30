// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The Windows dialogs for files, the file manager, and known folders.

use crate::folder::{SOUNDS, VIDEOS, pattern};
use crate::subtitles;
use koma_kit::playlist::WRITTEN;
use std::ffi::{OsStr, c_void};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_Pictures, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog,
    IFileSaveDialog, ILCreateFromPathW, ILFree, IShellItem, KNOWN_FOLDER_FLAG, SHCreateItemFromParsingName,
    SHGetKnownFolderPath, SHOpenFolderAndSelectItems, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{GUID, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

/// Which files are to be chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Films,
    Subtitles,
    Sound,
    Lists,
}

/// What kind of file is to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewFile {
    Film,
    List,
    Picture,
}

/// Names of file types and the extensions behind them.
type Types = Vec<(String, String)>;

impl Wanted {
    fn types(self) -> Types {
        let kind = |name: &str, pattern: String| (name.to_string(), pattern);
        let mut types = match self {
            Wanted::Films => {
                let films = [&VIDEOS[..], &SOUNDS[..]].concat();
                vec![
                    kind("動画と音声", pattern(&films)),
                    kind("動画", pattern(&VIDEOS)),
                    kind("音声", pattern(&SOUNDS)),
                ]
            }
            Wanted::Subtitles => vec![kind("字幕", subtitles::pattern())],
            Wanted::Sound => vec![kind("音声", pattern(&[&SOUNDS[..], &["mp4", "mkv"]].concat()))],
            Wanted::Lists => {
                let others = ["asx", "wpl", "xspf", "cue"];
                vec![kind("再生リスト", pattern(&[&WRITTEN[..], &others[..]].concat()))]
            }
        };
        types.push(kind("すべてのファイル", "*.*".into()));
        types
    }
}

impl NewFile {
    fn types(self) -> Types {
        match self {
            NewFile::Film => vec![("MP4 動画".into(), "*.mp4".into())],
            NewFile::Picture => vec![("PNG 画像".into(), "*.png".into())],
            NewFile::List => {
                WRITTEN.iter().map(|e| (format!("再生リスト ({e})"), format!("*.{e}"))).collect()
            }
        }
    }

    fn extension(self) -> &'static str {
        match self {
            NewFile::Film => "mp4",
            NewFile::Picture => "png",
            NewFile::List => WRITTEN[0],
        }
    }
}

unsafe fn set_types(dialog: &IFileDialog, types: &Types) -> Result<()> {
    let texts: Vec<(HSTRING, HSTRING)> =
        types.iter().map(|(name, pattern)| (HSTRING::from(name), HSTRING::from(pattern))).collect();
    let specs: Vec<COMDLG_FILTERSPEC> = texts
        .iter()
        .map(|(name, pattern)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(pattern.as_ptr()),
        })
        .collect();
    dialog.SetFileTypes(&specs)
}

/// Take over a string that Windows allocated.
unsafe fn owned(text: PWSTR) -> PathBuf {
    let path = PathBuf::from(HSTRING::from_wide(text.as_wide()).to_os_string());
    CoTaskMemFree(Some(text.0 as *const c_void));
    path
}

/// Everything here talks to the shell of Windows, which wants an apartment of its own on the thread.
fn with_shell<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let done = work();
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    done
}

/// Ask for one or more files. Blocks until the dialog is closed, so it runs on a thread of its own.
pub fn choose_files(owner: HWND, wanted: Wanted, folder: Option<&Path>) -> Option<Vec<PathBuf>> {
    let chosen = with_shell(|| unsafe { choose(owner, &prepare(wanted, folder)?) }).ok();
    chosen.filter(|paths| !paths.is_empty())
}

/// Ask for a folder. Blocks like [`choose_files`].
pub fn choose_folder(owner: HWND, folder: Option<&Path>) -> Option<PathBuf> {
    let chosen = with_shell(|| unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)?;
        begin_in(&dialog.cast()?, folder)?;
        choose(owner, &dialog)
    });
    chosen.ok()?.pop()
}

/// Ask where to write a new file, and under which name. Blocks like [`choose_files`]. Windows itself asks
/// before a file is replaced.
pub fn choose_new_file(owner: HWND, kind: NewFile, proposal: &Path) -> Option<PathBuf> {
    with_shell(|| unsafe {
        let dialog = prepare_new(kind, proposal)?;
        dialog.Show(Some(owner))?;
        Ok(owned(dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?))
    })
    .ok()
}

/// Open the folder of a file in the file manager, with the file selected.
pub fn show_in_folder(file: &Path) {
    let shown = with_shell(|| unsafe {
        let item = ILCreateFromPathW(&HSTRING::from(file));
        if item.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        let opened = SHOpenFolderAndSelectItems(item, None, 0);
        ILFree(Some(item));
        opened
    });
    if let Err(e) = shown {
        crate::log::error(&format!("a file could not be shown in its folder: {e}"));
    }
}

/// Let Windows open an address in the browser, or a folder in the file manager.
pub fn open(place: impl AsRef<OsStr>) {
    let opened = with_shell(|| unsafe {
        let place = HSTRING::from(place.as_ref());
        let answer = ShellExecuteW(None, w!("open"), &place, None, None, SW_SHOWNORMAL);
        // Everything up to 32 is an error.
        if answer.0 as isize > 32 { Ok(()) } else { Err(windows::core::Error::from_thread()) }
    });
    if let Err(e) = opened {
        crate::log::error(&format!("Windows has not opened a page or a folder: {e}"));
    }
}

unsafe fn prepare_new(kind: NewFile, proposal: &Path) -> Result<IFileSaveDialog> {
    let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
    set_types(&dialog.cast()?, &kind.types())?;
    dialog.SetDefaultExtension(&HSTRING::from(kind.extension()))?;
    dialog.SetOptions(FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM)?;
    begin_in(&dialog.cast()?, proposal.parent())?;
    dialog.SetFileName(&HSTRING::from(proposal.file_name().unwrap_or_default()))?;
    Ok(dialog)
}

unsafe fn begin_in(dialog: &IFileDialog, folder: Option<&Path>) -> Result<()> {
    if let Some(folder) = folder
        && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None)
    {
        dialog.SetFolder(&item)?;
    }
    Ok(())
}

unsafe fn choose(owner: HWND, dialog: &IFileOpenDialog) -> Result<Vec<PathBuf>> {
    dialog.Show(Some(owner))?;
    let items = dialog.GetResults()?;
    (0..items.GetCount()?)
        .map(|index| Ok(owned(items.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH)?)))
        .collect()
}

unsafe fn prepare(wanted: Wanted, folder: Option<&Path>) -> Result<IFileOpenDialog> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
    set_types(&dialog.cast()?, &wanted.types())?;
    dialog.SetOptions(FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
    begin_in(&dialog.cast()?, folder)?;
    Ok(dialog)
}

pub fn pictures_folder() -> Option<PathBuf> {
    known_folder(&FOLDERID_Pictures)
}

/// One of the folders that Windows has for everybody.
pub fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok().map(|path| owned(path)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::Duration;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowTextLengthW, IDCANCEL, IsWindowVisible, PostMessageW, WM_COMMAND,
    };

    /// Everything up to showing the dialog, which would take the focus.
    #[test]
    fn the_dialog_starts_in_the_folder_of_the_last_video() {
        let folder = folder();
        let shown = with_shell(|| unsafe {
            let dialog = prepare(Wanted::Films, Some(&folder))?;
            assert!(dialog.GetOptions()?.contains(FOS_ALLOWMULTISELECT));
            Ok(owned(dialog.GetFolder()?.GetDisplayName(SIGDN_FILESYSPATH)?))
        });
        assert_eq!(lower(&shown.unwrap()), lower(&folder));
    }

    #[test]
    fn a_new_film_is_proposed_beside_the_old_one() {
        let proposal = folder().join("夏 祭り 1440p 60fps.mp4");
        let (shown, name) = with_shell(|| unsafe {
            let dialog = prepare_new(NewFile::Film, &proposal)?;
            assert!(dialog.GetOptions()?.contains(FOS_OVERWRITEPROMPT), "nothing is replaced by accident");
            Ok((owned(dialog.GetFolder()?.GetDisplayName(SIGDN_FILESYSPATH)?), owned(dialog.GetFileName()?)))
        })
        .unwrap();
        assert_eq!(lower(&shown), lower(&folder()));
        assert_eq!(name, Path::new("夏 祭り 1440p 60fps.mp4"));
    }

    /// The real dialog, on a desktop that nobody sees, and somebody who thinks better of it.
    #[test]
    fn a_dialog_that_is_cancelled_names_no_file() {
        use crate::hidden::{on_hidden_desktop, on_this_desktop};
        on_hidden_desktop(|| {
            let (is_open, closed) = channel::<()>();
            let viewer = on_this_desktop(move || unsafe {
                let mut seen = 0;
                // The first dialog after the start of Windows can take long, and it stays until somebody cancels it.
                while closed.recv_timeout(Duration::from_millis(50)) == Err(RecvTimeoutError::Timeout) {
                    if let Ok(dialog) = FindWindowW(w!("#32770"), None)
                        && IsWindowVisible(dialog).as_bool()
                    {
                        seen = seen.max(GetWindowTextLengthW(dialog));
                        let cancel = WPARAM(IDCANCEL.0 as usize);
                        let _ = PostMessageW(Some(dialog), WM_COMMAND, cancel, LPARAM(0));
                    }
                }
                seen
            });
            assert_eq!(choose_new_file(HWND::default(), NewFile::Film, &folder().join("a.mp4")), None);
            drop(is_open);
            assert!(viewer.join().unwrap() > 0, "there was a dialog with a title");
        });
    }

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().canonicalize().unwrap();
        PathBuf::from(folder.to_string_lossy().trim_start_matches(r"\\?\"))
    }

    fn lower(path: &Path) -> String {
        path.to_string_lossy().to_lowercase()
    }
}
