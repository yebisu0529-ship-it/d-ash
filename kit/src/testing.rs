// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the tests of several modules share.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::thread::JoinHandle;
use windows::Win32::Foundation::{
    GENERIC_ALL, HANDLE, HANDLE_FLAG_INHERIT, HWND, LPARAM, SetHandleInformation, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::System::Registry::{
    HKEY, KEY_ALL_ACCESS, REG_PROCESS_APPKEY, RegCloseKey, RegLoadAppKeyW,
};
use windows::Win32::System::StationsAndDesktops::{
    CreateDesktopW, DESKTOP_CONTROL_FLAGS, EnumDesktopWindows, GetThreadDesktop, GetUserObjectInformationW,
    HDESK, SetThreadDesktop, UOI_NAME,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, GetCurrentThreadId, GetExitCodeProcess, INFINITE, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetClassNameW, GetMessageW, GetWindowThreadProcessId, IsWindowVisible,
    MSG, PostThreadMessageW, WINDOW_EX_STYLE, WM_QUIT, WS_POPUP,
};
use windows::core::{BOOL, HSTRING, PWSTR, w};

/// A folder that is gone after the test.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("koma-kit-{name}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // The folder of temporary files can be written in the short way of old programs, `C:\Users\SOMEBO~1`.
        let long = folder.canonicalize().unwrap();
        Scratch(PathBuf::from(long.to_str().unwrap().trim_start_matches(r"\\?\")))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Write a file and return its path.
    pub fn file(&self, name: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, contents).unwrap();
        path
    }

    pub fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).unwrap().flatten();
        let mut names: Vec<String> =
            entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One of the programs in `examples/`, which `cargo test` builds along with the tests unless it is given a filter.
pub fn example(name: &str) -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let mut places = test.ancestors().map(|folder| folder.join("examples").join(name).with_extension("exe"));
    places.find(|program| program.is_file()).expect("run `cargo build --examples` first")
}

/// Run a test on a desktop of its own. Its windows are real, but nobody sees them and they take no focus.
pub fn on_hidden_desktop(test: impl FnOnce() + Send + 'static) {
    let name = HSTRING::from(format!("kit test {:?}", std::thread::current().id()));
    let ran = std::thread::spawn(move || unsafe {
        let desktop =
            CreateDesktopW(&name, None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None).unwrap();
        SetThreadDesktop(desktop).unwrap();
        test();
    });
    if let Err(panic) = ran.join() {
        std::panic::resume_unwind(panic);
    }
}

/// A window that is never shown, on the desktop of the thread that creates it. A thread of its own handles its messages,
/// as that of the player does.
pub struct UnseenWindow {
    pub hwnd: HWND,
    thread: Option<JoinHandle<()>>,
}

impl UnseenWindow {
    pub fn new() -> UnseenWindow {
        let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.unwrap().0 as isize;
        let (tell, told) = channel();
        let thread = std::thread::spawn(move || unsafe {
            SetThreadDesktop(HDESK(desktop as *mut _)).unwrap();
            let (style, name) = (WINDOW_EX_STYLE(0), w!("kit test"));
            let hwnd =
                CreateWindowExW(style, w!("STATIC"), name, WS_POPUP, 0, 0, 1, 1, None, None, None, None)
                    .unwrap();
            tell.send(hwnd.0 as isize).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        });
        UnseenWindow { hwnd: HWND(told.recv().unwrap() as *mut _), thread: Some(thread) }
    }
}

impl Drop for UnseenWindow {
    fn drop(&mut self) {
        let thread = unsafe { GetWindowThreadProcessId(self.hwnd, None) };
        unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

/// A registry in a file of its own. It is never a part of that of the owner.
pub struct Hive {
    pub root: HKEY,
    folder: Scratch,
}

impl Hive {
    pub fn new() -> Hive {
        let folder = Scratch::new("hive");
        let (file, mut root) = (HSTRING::from(folder.path().join("hive").as_path()), HKEY::default());
        let access = KEY_ALL_ACCESS.0;
        unsafe { RegLoadAppKeyW(&file, &mut root, access, REG_PROCESS_APPKEY, None) }.ok().unwrap();
        Hive { root, folder }
    }
}

impl Drop for Hive {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.root) };
        // Windows writes the file a last time after that.
        for _ in 0..100 {
            if std::fs::remove_dir_all(self.folder.path()).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

/// Run a test in a process of its own on a hidden desktop. Windows itself can open windows for a program, on threads of its
/// own, and these stay unseen only in this way. The test fails when one of them would have been visible, or when it is
/// not over in a minute because a dialog waits for an answer. `name` is the whole name of the test.
pub fn in_unseen_process(name: &str, test: impl FnOnce()) {
    const HIDDEN: &str = "kit unseen";
    if desktop_name().starts_with(HIDDEN) {
        return test();
    }
    let scratch = Scratch::new("unseen");
    let output = std::fs::File::create(scratch.path().join("output.txt")).unwrap();
    let desktop_name = HSTRING::from(format!("{HIDDEN} {}", std::process::id()));
    let program = std::env::current_exe().unwrap();
    let command = format!("\"{}\" --exact {name} --nocapture", program.display());
    let mut command: Vec<u16> = command.encode_utf16().chain([0]).collect();
    unsafe {
        let desktop =
            CreateDesktopW(&desktop_name, None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None).unwrap();
        let output = HANDLE(output.as_raw_handle());
        SetHandleInformation(output, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT).unwrap();
        let start = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop_name.as_ptr() as *mut _),
            dwFlags: STARTF_USESTDHANDLES,
            hStdOutput: output,
            hStdError: output,
            ..Default::default()
        };
        let (line, mut child) = (Some(PWSTR(command.as_mut_ptr())), PROCESS_INFORMATION::default());
        CreateProcessW(None, line, None, None, true, CREATE_NO_WINDOW, None, None, &start, &mut child)
            .unwrap();
        let process = OwnedHandle::from_raw_handle(child.hProcess.0);
        drop(OwnedHandle::from_raw_handle(child.hThread.0));
        let (begun, mut seen) = (std::time::Instant::now(), Vec::<String>::new());
        let process = HANDLE(process.as_raw_handle());
        while WaitForSingleObject(process, 20) == WAIT_TIMEOUT {
            let list = LPARAM(&raw mut seen as isize);
            let _ = EnumDesktopWindows(Some(desktop), Some(note_visible), list);
            if begun.elapsed() > std::time::Duration::from_secs(60) {
                TerminateProcess(process, 1).unwrap();
                WaitForSingleObject(process, INFINITE);
            }
        }
        let mut code = 1;
        GetExitCodeProcess(process, &mut code).unwrap();
        let said = std::fs::read(scratch.path().join("output.txt")).unwrap();
        println!("{}", String::from_utf8_lossy(&said));
        assert_eq!(seen, [""; 0], "nothing may be shown");
        assert_eq!(code, 0, "see above");
    }
}

fn desktop_name() -> String {
    let mut name = [0u16; 256];
    unsafe {
        let desktop = HANDLE(GetThreadDesktop(GetCurrentThreadId()).unwrap().0);
        let start = Some(name.as_mut_ptr() as *mut _);
        GetUserObjectInformationW(desktop, UOI_NAME, start, size_of_val(&name) as u32, None).unwrap();
    }
    String::from_utf16_lossy(&name).trim_end_matches('\0').into()
}

unsafe extern "system" fn note_visible(hwnd: HWND, seen: LPARAM) -> BOOL {
    if IsWindowVisible(hwnd).as_bool() {
        let mut class = [0u16; 128];
        let length = GetClassNameW(hwnd, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        let seen = &mut *(seen.0 as *mut Vec<String>);
        if !seen.contains(&class) {
            seen.push(class);
        }
    }
    true.into()
}
