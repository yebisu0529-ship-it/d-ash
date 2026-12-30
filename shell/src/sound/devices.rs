// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Which devices can play sound, and which of them does.

use std::ffi::c_void;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, MMDeviceEnumerator, eConsole,
    eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    STGM_READ,
};
use windows::core::{HSTRING, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// As Windows calls it. It stays the same after a restart and in another socket.
    pub id: String,
    /// For the viewer.
    pub name: String,
    /// The one that Windows uses when nobody chooses.
    pub usual: bool,
}

/// All devices that can play now.
pub fn list() -> Result<Vec<Device>> {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let found = Devices::new().and_then(|devices| unsafe { devices.list() });
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    found
}

pub struct Devices {
    enumerator: IMMDeviceEnumerator,
    /// What the viewer has chosen, whether it is there or not.
    pub chosen: Option<String>,
    #[cfg(test)]
    pub pretend: Pretend,
}

/// What a test cannot do for real, because it is the PC of somebody.
#[cfg(test)]
#[derive(Default)]
pub struct Pretend {
    /// This device was pulled out.
    pub unplugged: Option<String>,
    /// Windows uses this one when nobody chooses.
    pub usual: Option<String>,
}

impl Devices {
    pub fn new() -> Result<Devices> {
        Ok(Devices {
            enumerator: unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? },
            chosen: None,
            #[cfg(test)]
            pretend: Pretend::default(),
        })
    }

    pub fn watch(&self, watcher: &IMMNotificationClient) {
        let _ = unsafe { self.enumerator.RegisterEndpointNotificationCallback(watcher) };
    }

    pub fn forget(&self, watcher: &IMMNotificationClient) {
        let _ = unsafe { self.enumerator.UnregisterEndpointNotificationCallback(watcher) };
    }

    /// The devices to play on, with their ids, the best one first: the chosen one when it is there, and the usual one of
    /// Windows.
    pub fn to_try(&self) -> Result<Vec<(IMMDevice, String)>> {
        let mut devices: Vec<_> = self.chosen().into_iter().collect();
        match unsafe { self.usual() } {
            Ok(usual) if devices.iter().all(|(_, id)| *id != usual.1) => devices.push(usual),
            Err(e) if devices.is_empty() => return Err(e),
            _ => {}
        }
        Ok(devices)
    }

    fn chosen(&self) -> Option<(IMMDevice, String)> {
        let id = self.chosen.as_ref()?;
        #[cfg(test)]
        if self.pretend.unplugged.as_ref() == Some(id) {
            return None;
        }
        let device = unsafe { self.enumerator.GetDevice(&HSTRING::from(id)) }.ok()?;
        let there = unsafe { device.GetState() }.is_ok_and(|state| state == DEVICE_STATE_ACTIVE);
        there.then(|| (device, id.clone()))
    }

    unsafe fn usual(&self) -> Result<(IMMDevice, String)> {
        #[cfg(test)]
        if let Some(id) = &self.pretend.usual {
            return Ok((self.enumerator.GetDevice(&HSTRING::from(id))?, id.clone()));
        }
        let device = self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let id = id_of(&device)?;
        Ok((device, id))
    }

    unsafe fn list(&self) -> Result<Vec<Device>> {
        let usual = self.usual().map(|(_, id)| id).ok();
        let there = self.enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let describe = |index| -> Result<Device> {
            let device = there.Item(index)?;
            let id = id_of(&device)?;
            let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            Ok(Device { usual: usual.as_ref() == Some(&id), id, name })
        };
        // One that goes away in this moment is left out.
        Ok((0..there.GetCount()?).filter_map(|index| describe(index).ok()).collect())
    }
}

unsafe fn id_of(device: &IMMDevice) -> Result<String> {
    let id = device.GetId()?;
    let name = id.to_string().unwrap_or_default();
    CoTaskMemFree(Some(id.0 as *const c_void));
    Ok(name)
}
