// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Films from the clipboard, and text and pictures into it.
//!
//! The clipboard belongs to the viewer. It is held only as long as copying takes, and what is in it goes only when
//! everything that replaces it is ready.

use crate::com::with_com;
use crate::places;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::{E_OUTOFMEMORY, GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat24bppBGR, IWICImagingFactory, WICBitmapTransformFlipVertical,
    WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Error, Result as WinResult, w};

/// Nobody copies the names of more films. Longer text is something else, and is not searched.
const LONGEST_TEXT: usize = 1 << 20;
const MOST_LINES: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Files(Vec<PathBuf>),
    Address(String),
    Nothing,
}

/// What there is to open in the clipboard: files, or text that is an address or names files that exist, one per line. Can
/// wait for the program that has copied it, and for a slow disk.
pub fn read(owner: HWND) -> Content {
    let text = {
        let Ok(_open) = Open::by(owner) else { return Content::Nothing };
        let data = |format: CLIPBOARD_FORMAT| unsafe { GetClipboardData(format.0 as u32) }.ok();
        let files = data(CF_HDROP).map_or(Vec::new(), |memory| unsafe { files_of(HDROP(memory.0)) });
        if !files.is_empty() {
            return Content::Files(files);
        }
        data(CF_UNICODETEXT).map(|memory| unsafe { text_of(HGLOBAL(memory.0)) })
    };
    text.map_or(Content::Nothing, |text| meaning(&text))
}

/// `owner` has to be a window of this program.
pub fn copy_text(owner: HWND, text: &str) -> Result<(), String> {
    put(owner, &[(CF_UNICODETEXT.0 as u32, &text_block(text))])
        .map_err(|e| format!("the text could not be copied: {e}"))
}

/// As the file itself for programs that know "PNG", and as a bitmap for all others. `owner` has to be a window of this
/// program. Takes a moment.
pub fn copy_png(owner: HWND, png: &Path) -> Result<(), String> {
    let copy = || -> WinResult<()> {
        let file = std::fs::read(png)?;
        let bitmap = with_com(COINIT_MULTITHREADED, || bitmap(&file))?;
        let format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        put(owner, &[(format, &file), (CF_DIB.0 as u32, &bitmap)])
    };
    copy().map_err(|e| format!("{} could not be copied: {e}", png.display()))
}

fn meaning(text: &str) -> Content {
    let mut files = Vec::new();
    for line in text.lines().take(MOST_LINES) {
        // Explorer copies paths with quotes around them.
        let line = line.trim().trim_matches('"');
        let address =
            places::address(line).filter(|_| files.is_empty() && !line.contains(char::is_whitespace));
        if let Some(address) = address {
            return Content::Address(address);
        }
        let name = places::of_file_address(line).unwrap_or(line.into());
        if places::is_possible(&name)
            && Path::new(&name).is_absolute()
            && let Ok(path) = std::path::absolute(&name)
            && path.exists()
        {
            files.push(path);
        }
    }
    if files.is_empty() { Content::Nothing } else { Content::Files(files) }
}

unsafe fn files_of(dropped: HDROP) -> Vec<PathBuf> {
    let count = DragQueryFileW(dropped, u32::MAX, None);
    let name = |index| {
        let mut name = vec![0; DragQueryFileW(dropped, index, None) as usize + 1];
        let length = DragQueryFileW(dropped, index, Some(&mut name));
        PathBuf::from(OsString::from_wide(&name[..length as usize]))
    };
    (0..count).map(name).collect()
}

/// Up to the zero, or to the end of the memory when that is missing.
unsafe fn text_of(memory: HGLOBAL) -> String {
    let start = GlobalLock(memory) as *const u16;
    if start.is_null() {
        return String::new();
    }
    let units = std::slice::from_raw_parts(start, (GlobalSize(memory) / 2).min(LONGEST_TEXT));
    let text = String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default());
    let _ = GlobalUnlock(memory);
    text
}

/// As `CF_UNICODETEXT` wants it: line breaks of Windows, and a zero at the end and nowhere before.
fn text_block(text: &str) -> Vec<u8> {
    let text = text.replace('\0', "").replace("\r\n", "\n").replace('\n', "\r\n");
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// As `CF_DIB` wants it: a header, then the rows from the bottom up, blue, green and red, each filled up to four bytes.
fn bitmap(png: &[u8]) -> WinResult<Vec<u8>> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(png)?;
        let file =
            factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let picture = WICConvertBitmapSource(&GUID_WICPixelFormat24bppBGR, &file.GetFrame(0)?)?;
        let flipped = factory.CreateBitmapFlipRotator()?;
        flipped.Initialize(&picture, WICBitmapTransformFlipVertical)?;

        let (mut width, mut height) = (0, 0);
        flipped.GetSize(&mut width, &mut height)?;
        let row = (width as u64 * 3).next_multiple_of(4);
        let pixels = u32::try_from(row * height as u64).map_err(|_| Error::from(E_OUTOFMEMORY))?;
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: height as i32,
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB.0,
            biSizeImage: pixels,
            ..Default::default()
        };
        let start = std::slice::from_raw_parts(&raw const header as *const u8, size_of_val(&header));
        let mut block = start.to_vec();
        block.resize(start.len() + pixels as usize, 0);
        flipped.CopyPixels(std::ptr::null(), row as u32, &mut block[start.len()..])?;
        Ok(block)
    }
}

/// Replace what is in the clipboard with the same thing in several formats, the best one first.
fn put(owner: HWND, formats: &[(u32, &[u8])]) -> WinResult<()> {
    let ready: Vec<(u32, Memory)> = formats
        .iter()
        .map(|(format, bytes)| Ok((*format, Memory::with(bytes)?)))
        .collect::<WinResult<_>>()?;
    let _open = Open::by(owner)?;
    unsafe { EmptyClipboard() }?;
    for (format, memory) in ready {
        unsafe { SetClipboardData(format, Some(HANDLE(memory.0.0))) }?;
        // It belongs to Windows now.
        std::mem::forget(memory);
    }
    Ok(())
}

/// The clipboard, closed to all others.
struct Open;

impl Open {
    fn by(owner: HWND) -> WinResult<Open> {
        // Whenever something was copied, several programs look at it for a moment.
        for _ in 0..20 {
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Ok(Open);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        unsafe { OpenClipboard(Some(owner)) }.map(|()| Open)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// Memory that can be handed to Windows.
struct Memory(HGLOBAL);

impl Memory {
    fn with(bytes: &[u8]) -> WinResult<Memory> {
        unsafe {
            let memory = Memory(GlobalAlloc(GMEM_MOVEABLE, bytes.len())?);
            let start = GlobalLock(memory.0) as *mut u8;
            if start.is_null() {
                return Err(Error::from_thread());
            }
            start.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            let _ = GlobalUnlock(memory.0);
            Ok(memory)
        }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        let _ = unsafe { GlobalFree(Some(self.0)) };
    }
}

/// `tests/clipboard.rs` tries the rest, with a clipboard that is not that of the owner.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;
    use std::ffi::c_void;
    use windows::Win32::Graphics::Gdi::{
        BITMAPINFO, CBM_INIT, CreateCompatibleDC, CreateDIBitmap, DIB_RGB_COLORS, DeleteDC, DeleteObject,
        GetDC, GetPixel, ReleaseDC, SelectObject,
    };

    #[test]
    fn only_addresses_and_files_that_exist_mean_something() {
        let folder = Scratch::new("copied");
        let (one, two) = (folder.file("夏 1.mkv", ""), folder.file("2.mkv", ""));
        let address = |text: &str| Content::Address(text.into());
        let files =
            |files: &[&PathBuf]| Content::Files(files.iter().map(|file| file.to_path_buf()).collect());
        let (one_text, two_text) = (one.display(), two.display());
        for (text, expected) in [
            ("  https://example.com/watch?v=1  \r\n".into(), address("https://example.com/watch?v=1")),
            (
                "A title\nhttps://example.com/a.mp4\nhttps://example.com/b.mp4".into(),
                address("https://example.com/a.mp4"),
            ),
            (one_text.to_string(), files(&[&one])),
            // "Copy as path" in Explorer.
            (format!("\"{one_text}\"\r\n\"{two_text}\"\r\n"), files(&[&one, &two])),
            (one_text.to_string().replace('\\', "/"), files(&[&one])),
            (format!("file:///{two_text}"), files(&[&two])),
            (format!("{one_text}\nhttps://example.com/"), files(&[&one])),
            (format!("{one_text}.gone"), Content::Nothing),
            ("see https://example.com/ for more".into(), Content::Nothing),
            ("2.mkv".into(), Content::Nothing),
            ("a|b?\0\u{1}\n\n\"".into(), Content::Nothing),
            (String::new(), Content::Nothing),
        ] {
            assert_eq!(meaning(&text), expected, "{text:?}");
        }
    }

    #[test]
    fn text_gets_the_line_breaks_of_windows() {
        let units = |text: &str| -> Vec<u16> {
            text_block(text).as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect()
        };
        let expected: Vec<u16> = "形式\r\nMKV\r\n\0".encode_utf16().collect();
        assert_eq!(units("形式\nMKV\r\n"), expected);
        assert_eq!(units("形\0式\nMKV\n"), expected, "a zero would end it early");
    }

    /// As Paint and every other program does it, let Windows make a bitmap of it and look at that.
    #[test]
    fn a_picture_arrives_with_its_colours_and_the_right_way_up() {
        let file = include_bytes!("../tests/flags.png");
        let block = with_com(COINIT_MULTITHREADED, || bitmap(file)).unwrap();
        let colours = unsafe {
            let screen = GetDC(None);
            let header = block.as_ptr() as *const BITMAPINFOHEADER;
            let pixels = Some(block[size_of::<BITMAPINFOHEADER>()..].as_ptr() as *const c_void);
            let info = header as *const BITMAPINFO;
            let made =
                CreateDIBitmap(screen, Some(header), CBM_INIT as u32, pixels, Some(info), DIB_RGB_COLORS);
            let paper = CreateCompatibleDC(Some(screen));
            let old = SelectObject(paper, made.into());
            let colours: Vec<u32> = (0..6).map(|n| GetPixel(paper, n % 3, n / 3).0).collect();
            SelectObject(paper, old);
            let _ = DeleteObject(made.into());
            let _ = DeleteDC(paper);
            ReleaseDC(None, screen);
            colours
        };
        // Red, green, blue; white, black, and nearly black. Windows writes blue first.
        assert_eq!(colours, [0x0000FF, 0x00FF00, 0xFF0000, 0xFFFFFF, 0x000000, 0x030201]);
        assert!(with_com(COINIT_MULTITHREADED, || bitmap(&file[..40])).is_err());
    }
}
