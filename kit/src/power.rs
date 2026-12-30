// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What Windows can do when a film is over.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::Win32::Foundation::{
    ERROR_NOT_ALL_ASSIGNED, ERROR_SUCCESS, GetLastError, HANDLE, LPARAM, LUID, WPARAM,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::{
    IsPwrHibernateAllowed, IsPwrShutdownAllowed, IsPwrSuspendAllowed, SetSuspendState,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, EWX_POWEROFF, EWX_SHUTDOWN, EXIT_WINDOWS_FLAGS, ExitWindowsEx, LockWorkStation,
    SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_APPLICATION,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, SC_MONITORPOWER, WINDOW_EX_STYLE, WM_SYSCOMMAND, WS_POPUP,
};
use windows::core::{Error, Result as WinResult, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Sleep,
    Hibernate,
    ShutDown,
    SignOut,
    Lock,
    MonitorOff,
}

/// Whether this PC can do it, and this user may.
pub fn possible(action: Action) -> bool {
    let may = || Privilege::to_shut_down().is_ok();
    unsafe {
        match action {
            Action::Sleep => IsPwrSuspendAllowed() && may(),
            Action::Hibernate => IsPwrHibernateAllowed() && may(),
            Action::ShutDown => IsPwrShutdownAllowed() && may(),
            Action::Lock => !locking_is_forbidden(),
            Action::SignOut | Action::MonitorOff => true,
        }
    }
}

/// Do it now. Sleeping and hibernating return when the PC is awake again, so they belong on a worker thread. Shutting
/// down and signing out return at once. Then every program is asked to close, the player as well, and one with unsaved work can
/// ask the viewer first or stop it all.
pub fn perform(action: Action) -> Result<(), String> {
    let done = unsafe {
        match action {
            Action::Sleep => suspend(false),
            Action::Hibernate => suspend(true),
            Action::ShutDown => leave(EWX_SHUTDOWN | EWX_POWEROFF),
            Action::SignOut => leave(EWX_LOGOFF),
            Action::Lock => LockWorkStation(),
            Action::MonitorOff => monitor_off(),
        }
    };
    done.map_err(|e| format!("Windows refused {action:?}: {e}"))
}

unsafe fn suspend(hibernate: bool) -> WinResult<()> {
    let _privilege = Privilege::to_shut_down()?;
    if SetSuspendState(hibernate, false, false) { Ok(()) } else { Err(Error::from_thread()) }
}

/// Without `EWX_FORCE`, which would close other programs with everything that is unsaved in them.
unsafe fn leave(how: EXIT_WINDOWS_FLAGS) -> WinResult<()> {
    let _privilege = Privilege::to_shut_down()?;
    ExitWindowsEx(how, SHTDN_REASON_MAJOR_APPLICATION | SHTDN_REASON_FLAG_PLANNED)
}

/// Any window can ask for this. One of our own cannot hang, and nobody sees it.
unsafe fn monitor_off() -> WinResult<()> {
    const OFF: LPARAM = LPARAM(2);
    let style = WINDOW_EX_STYLE(0);
    let hwnd = CreateWindowExW(style, w!("STATIC"), None, WS_POPUP, 0, 0, 0, 0, None, None, None, None)?;
    DefWindowProcW(hwnd, WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), OFF);
    DestroyWindow(hwnd)
}

fn locking_is_forbidden() -> bool {
    let (mut forbidden, mut size) = (0u32, 4u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Policies\System"),
            w!("DisableLockWorkstation"),
            RRF_RT_REG_DWORD,
            None,
            Some(&raw mut forbidden as *mut _),
            Some(&mut size),
        )
    };
    read == ERROR_SUCCESS && forbidden != 0
}

/// The right to shut the PC down. Programs have it, but have to switch it on. Dropping this switches it off again.
struct Privilege {
    token: OwnedHandle,
    before: TOKEN_PRIVILEGES,
}

impl Privilege {
    fn to_shut_down() -> WinResult<Privilege> {
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)?;
            let token = OwnedHandle::from_raw_handle(token.0);
            let mut name = LUID::default();
            LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut name)?;
            let on = LUID_AND_ATTRIBUTES { Luid: name, Attributes: SE_PRIVILEGE_ENABLED };
            let on = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [on] };
            let mut before = TOKEN_PRIVILEGES::default();
            let (size, mut needed) = (size_of_val(&before) as u32, 0);
            let handle = HANDLE(token.as_raw_handle());
            AdjustTokenPrivileges(handle, false, Some(&on), size, Some(&mut before), Some(&mut needed))?;
            // It also succeeds without having done anything.
            if GetLastError() == ERROR_NOT_ALL_ASSIGNED {
                return Err(ERROR_NOT_ALL_ASSIGNED.into());
            }
            Ok(Privilege { token, before })
        }
    }
}

impl Drop for Privilege {
    fn drop(&mut self) {
        let token = HANDLE(self.token.as_raw_handle());
        let _ = unsafe { AdjustTokenPrivileges(token, false, Some(&self.before), 0, None, None) };
    }
}

/// Nothing here may do what it is about: this is the PC of somebody who works on it.
#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::{
        DuplicateToken, PRIVILEGE_SET, PrivilegeCheck, SecurityIdentification, TOKEN_DUPLICATE,
    };
    use windows::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES};

    #[test]
    fn what_the_pc_cannot_do_is_not_offered() {
        let mut pc = SYSTEM_POWER_CAPABILITIES::default();
        assert!(unsafe { GetPwrCapabilities(&mut pc) });
        assert!(!possible(Action::Sleep) || pc.SystemS1 || pc.SystemS2 || pc.SystemS3);
        assert!(!possible(Action::Hibernate) || pc.SystemS4 && pc.HiberFilePresent);
        assert_eq!(possible(Action::ShutDown), pc.SystemS5);
        assert!(possible(Action::SignOut) && possible(Action::MonitorOff));
    }

    #[test]
    fn the_right_to_shut_down_is_there_only_while_it_is_needed() {
        fn enabled() -> bool {
            unsafe {
                let (mut token, mut copy, mut name) = (HANDLE::default(), HANDLE::default(), LUID::default());
                OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE, &mut token).unwrap();
                let token = OwnedHandle::from_raw_handle(token.0);
                // Windows answers this only about a copy.
                DuplicateToken(HANDLE(token.as_raw_handle()), SecurityIdentification, &mut copy).unwrap();
                let copy = OwnedHandle::from_raw_handle(copy.0);
                LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut name).unwrap();
                let one = LUID_AND_ATTRIBUTES { Luid: name, ..Default::default() };
                let mut wanted = PRIVILEGE_SET { PrivilegeCount: 1, Control: 1, Privilege: [one] };
                let mut answer = windows::core::BOOL::default();
                PrivilegeCheck(HANDLE(copy.as_raw_handle()), &mut wanted, &mut answer).unwrap();
                answer.as_bool()
            }
        }
        let before = enabled();
        let privilege = Privilege::to_shut_down().unwrap();
        assert!(enabled());
        drop(privilege);
        assert_eq!(enabled(), before);
    }
}
