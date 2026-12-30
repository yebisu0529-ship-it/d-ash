// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! From a compressed piece to a file, whose hash says whether it is the right one.

use super::{Part, Trouble};
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
    BCryptHashData,
};
use windows::core::Result as WinResult;

/// So much is written before it has to be on the disk. More would make stopping wait for a slow one.
const FLUSH: u64 = 8 << 20;

/// Unpack a piece into a new file. `false` means that this is not the file it should be.
pub fn unpack(piece: &Path, to: &Path, part: &Part, stop: &AtomicBool) -> Result<bool, Trouble> {
    let (mut input, mut output) = (File::open(piece)?, File::create(to)?);
    let (mut packed, mut real) = (vec![0; 1 << 18], vec![0; 1 << 20]);
    let (mut from, mut until, mut written, mut flushed) = (0, 0, 0u64, 0);
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut hash = Sha256::new()?;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Trouble::Stopped);
        }
        if from == until {
            (from, until) = (0, input.read(&mut packed)?);
        }
        let step = inflate(&mut state, &packed[from..until], &mut real, MZFlush::None);
        from += step.bytes_consumed;
        let block = &real[..step.bytes_written];
        written += block.len() as u64;
        if written > part.bytes {
            return Ok(false);
        }
        hash.add(block)?;
        output.write_all(block)?;
        match step.status {
            Ok(MZStatus::StreamEnd) => break,
            Ok(_) => {}
            // Damaged, or the end is missing.
            Err(_) => return Ok(false),
        }
        if written - flushed > FLUSH {
            output.sync_data()?;
            flushed = written;
        }
    }
    // It must not get its real name before all of it is on the disk.
    output.sync_all()?;
    Ok(written == part.bytes && hash.end()? == part.sha256)
}

pub fn hash_of(file: &Path, stop: &AtomicBool) -> Result<String, Trouble> {
    let (mut file, mut hash, mut block) = (File::open(file)?, Sha256::new()?, vec![0; 1 << 20]);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Trouble::Stopped);
        }
        match file.read(&mut block)? {
            0 => return Ok(hash.end()?),
            read => hash.add(&block[..read])?,
        }
    }
}

/// The one in Windows uses what the processor has for it.
pub struct Sha256(BCRYPT_HASH_HANDLE);

impl Sha256 {
    pub fn new() -> WinResult<Sha256> {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0) }.ok()?;
        Ok(Sha256(hash))
    }

    pub fn add(&mut self, bytes: &[u8]) -> WinResult<()> {
        unsafe { BCryptHashData(self.0, bytes, 0) }.ok()
    }

    pub fn end(self) -> WinResult<String> {
        let mut digest = [0; 32];
        unsafe { BCryptFinishHash(self.0, &mut digest, 0) }.ok()?;
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}
