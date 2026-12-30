// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! PNG files through the Windows Imaging Component.

use crate::core::Picture;
use std::path::Path;
use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR, IWICImagingFactory,
    WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    STATFLAG_NONAME, STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::Result;

/// Write an opaque picture. Works on any thread. When it fails, a file that was there before is still there.
pub fn write(path: &Path, picture: &Picture) -> Result<()> {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let encoded = encode(picture);
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    Ok(koma_kit::replace(path, &encoded?)?)
}

fn encode(picture: &Picture) -> Result<Vec<u8>> {
    let bgr: Vec<u8> =
        picture.bgra.as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = SHCreateMemStream(None).ok_or(E_OUTOFMEMORY)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.expect("CreateNewFrame succeeded");
        frame.Initialize(options.as_ref())?;
        frame.SetSize(picture.width, picture.height)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat24bppBGR.clone())?;
        frame.WritePixels(picture.height, picture.width * 3, &bgr)?;
        frame.Commit()?;
        encoder.Commit()?;

        let mut about = Default::default();
        stream.Stat(&mut about, STATFLAG_NONAME)?;
        let mut png = vec![0; about.cbSize as usize];
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        stream.Read(png.as_mut_ptr().cast(), png.len() as u32, None).ok()?;
        Ok(png)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_cannot_be_written_leaves_the_old_one() {
        let folder = std::env::temp_dir().join(format!("koma-png-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("scene.png");
        let good = Picture { width: 2, height: 1, bgra: vec![200; 8] };
        write(&file, &good).unwrap();
        let before = std::fs::read(&file).unwrap();
        assert!(before.starts_with(b"\x89PNG") && before.ends_with(b"IEND\xAE\x42\x60\x82"));

        let none = Picture { width: 0, height: 0, bgra: Vec::new() };
        assert!(write(&file, &none).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing half done is left");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
