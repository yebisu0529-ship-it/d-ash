// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! One window for all files. The first program under a name listens, later ones hand their arguments over.
//!
//! Explorer starts one program per file, all at the same moment. Windows decides which of them is the first, so there is
//! exactly one, and it can be told from the moment [`listen`] returns:
//!
//! ```no_run
//! use koma_kit::NAME;
//! use koma_kit::single::{listen, tell};
//! # fn open(_: Vec<String>) {}
//! # let arguments: Vec<String> = Vec::new();
//! let mut listener = listen(NAME, open);
//! if let Ok(None) = listener {
//!     if tell(NAME, &arguments) {
//!         return;
//!     }
//!     // The other one has just closed, or it hangs, and then this is a window of its own.
//!     listener = listen(NAME, open);
//! }
//! ```
//!
//! They talk through a named pipe. Names of pipes belong to the whole PC, so each side looks at whom it talks to: only
//! programs of the same user, in the same session and with the same rights hear each other. A player that was started
//! as administrator is a world of its own.

use crate::NAME;
use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    E_INVALIDARG, ERROR_ACCESS_DENIED, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    ACL, GetAce, GetTokenInformation, LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SYSTEM_MANDATORY_LABEL_ACE, TOKEN_INFORMATION_CLASS,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER, TokenIntegrityLevel, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
    FILE_SHARE_NONE, FILE_WRITE_DATA, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, READ_CONTROL, ReadFile,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, SYNCHRONIZE, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, WaitNamedPipeW,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemServices::SYSTEM_MANDATORY_LABEL_ACE_TYPE;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, INFINITE, OpenProcessToken, SetEvent,
    WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::{Error, HSTRING, PWSTR, Result as WinResult};

/// More than any command line holds.
const LARGEST: usize = 1 << 20;
/// A program says everything at once and confirms at once. One that hangs in the middle must not keep the others waiting.
const PATIENCE: Duration = Duration::from_secs(1);
const TELL_TIMES: TellTimes = TellTimes { turn: Duration::from_secs(5), answer: Duration::from_secs(3) };

/// How long a program tries to hand its arguments over.
#[derive(Clone, Copy)]
struct TellTimes {
    /// While others are being heard.
    turn: Duration,
    /// A listener that takes longer hangs.
    answer: Duration,
}

/// Stops listening when dropped. After that nothing is heard any more, and the name is free. A window that closes drops
/// this first, and then still has to deal with everything it has heard: whoever said it relies on that.
pub struct Listener {
    stop: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(raw(&self.stop)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Listen under `name`, or `None` when somebody does already. `heard` is called for one program after the other on a
/// thread of its own. It has to return soon, and must not wait for the thread that drops the listener.
pub fn listen(name: &str, heard: impl Fn(Vec<String>) + Send + 'static) -> Result<Option<Listener>, String> {
    let begin = || -> WinResult<Option<Listener>> {
        let rights = Rights::own()?;
        let Some(pipe) = rights.first_pipe(&rights.path(name)?)? else { return Ok(None) };
        let stop = Arc::new(event()?);
        let pipe = End { pipe, done: event()?, stop: Some(stop.clone()) };
        let thread =
            std::thread::Builder::new().name(format!("{NAME} listener")).spawn(move || pipe.serve(heard));
        Ok(Some(Listener { stop, thread: Some(thread?) }))
    };
    begin().map_err(|e| format!("nobody can listen as {name}: {e}"))
}

/// Hand arguments to the program that listens under `name`, and let its window come to the front. `true` means that it
/// has taken them. With `false` they are still the caller's: nobody listens, or not within a few seconds. Names of files
/// have to be whole, because the listener has another current folder.
pub fn tell(name: &str, arguments: &[String]) -> bool {
    hand_over(name, arguments, TELL_TIMES).is_ok()
}

fn hand_over(name: &str, arguments: &[String], times: TellTimes) -> WinResult<()> {
    let rights = Rights::own()?;
    let pipe = connect(&rights.path(name)?, times.turn)?;
    rights.check(&pipe)?;
    // Only a program that was just started by the viewer may do this. When that is not so, the window stays behind.
    let mut listener = 0;
    unsafe {
        GetNamedPipeServerProcessId(raw(&pipe), &mut listener)?;
        let _ = AllowSetForegroundWindow(listener);
    }
    let pipe = End { pipe, done: event()?, stop: None };
    let until = Instant::now() + times.answer;
    pipe.write(&packed(arguments), until)?;
    pipe.read(&mut [0], until)?;
    pipe.write(&[1], until)
}

fn connect(path: &HSTRING, turn: Duration) -> WinResult<OwnedHandle> {
    let until = Instant::now() + turn;
    let access = FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE;
    // Whoever is at the other end must not act in the name of this program.
    let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
    loop {
        match unsafe { CreateFileW(path, access.0, FILE_SHARE_NONE, None, OPEN_EXISTING, flags, None) } {
            Err(e) if is(&e, ERROR_PIPE_BUSY) && Instant::now() < until => {
                // Why this fails is seen at the next try.
                let _ = unsafe { WaitNamedPipeW(path, milliseconds(until).max(1)) };
            }
            opened => return opened.map(owned),
        }
    }
}

/// The length of the whole, then every argument with its length.
fn packed(arguments: &[String]) -> Vec<u8> {
    let length = |bytes: usize| (bytes as u32).to_le_bytes();
    let all: Vec<u8> =
        arguments.iter().flat_map(|text| [&length(text.len()), text.as_bytes()].concat()).collect();
    [&length(all.len())[..], &all].concat()
}

/// `None` when it cannot come from [`packed`].
fn unpacked(mut bytes: &[u8]) -> Option<Vec<String>> {
    let mut arguments = Vec::new();
    while !bytes.is_empty() {
        let (length, rest) = bytes.split_first_chunk::<4>()?;
        let (text, rest) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        arguments.push(String::from_utf8(text.into()).ok()?);
        bytes = rest;
    }
    Some(arguments)
}

/// One end of a pipe. Whoever is at the other one may hang, so nothing here waits without a limit.
struct End {
    pipe: OwnedHandle,
    done: OwnedHandle,
    /// Set when the listener has to stop.
    stop: Option<Arc<OwnedHandle>>,
}

impl End {
    fn serve(self, heard: impl Fn(Vec<String>)) {
        while !self.has_to_stop() && self.wait_for_program().is_ok() {
            let arguments = self.receive();
            // Also from one that still holds its end, which would keep the name otherwise.
            self.hang_up();
            if let Some(arguments) = arguments {
                heard(arguments);
            }
        }
    }

    fn has_to_stop(&self) -> bool {
        self.stop.as_ref().is_some_and(|stop| unsafe { WaitForSingleObject(raw(stop), 0) } == WAIT_OBJECT_0)
    }

    fn hang_up(&self) {
        let _ = unsafe { DisconnectNamedPipe(raw(&self.pipe)) };
    }

    fn wait_for_program(&self) -> WinResult<()> {
        loop {
            match self.run(None, |state| unsafe { ConnectNamedPipe(raw(&self.pipe), Some(state)) }) {
                Err(e) if is(&e, ERROR_PIPE_CONNECTED) => return Ok(()),
                // It came and went.
                Err(e) if is(&e, ERROR_NO_DATA) => self.hang_up(),
                connected => return connected.map(drop),
            }
        }
    }

    /// What a program says. It gets an answer, and is heard only when it confirms to have that one. Until then either side
    /// can give up, and both know it: the program opens its files itself, and they do not open twice.
    fn receive(&self) -> Option<Vec<String>> {
        let until = Instant::now() + PATIENCE;
        let mut length = [0; 4];
        self.read(&mut length, until).ok()?;
        let length = Some(u32::from_le_bytes(length) as usize).filter(|length| *length <= LARGEST)?;
        let mut message = vec![0; length];
        self.read(&mut message, until).ok()?;
        let arguments = unpacked(&message)?;
        self.write(&[1], until).ok()?;
        self.read(&mut [0], until).ok()?;
        Some(arguments)
    }

    fn read(&self, mut buffer: &mut [u8], until: Instant) -> WinResult<()> {
        while !buffer.is_empty() {
            let read = self.run(Some(until), |state| unsafe {
                ReadFile(raw(&self.pipe), Some(buffer), None, Some(state))
            })?;
            buffer = &mut buffer[read..];
        }
        Ok(())
    }

    fn write(&self, mut bytes: &[u8], until: Instant) -> WinResult<()> {
        while !bytes.is_empty() {
            let written = self.run(Some(until), |state| unsafe {
                WriteFile(raw(&self.pipe), Some(bytes), None, Some(state))
            })?;
            bytes = &bytes[written..];
        }
        Ok(())
    }

    /// Begin something and wait until it is done or `until` is over. Only what has no such limit ends when the listener
    /// stops: a program that was heard still gets its answer. Returns the bytes moved.
    fn run(
        &self,
        until: Option<Instant>,
        begin: impl FnOnce(*mut OVERLAPPED) -> WinResult<()>,
    ) -> WinResult<usize> {
        let mut state = OVERLAPPED { hEvent: raw(&self.done), ..Default::default() };
        let state = &raw mut state;
        if let Err(e) = begin(state)
            && !is(&e, ERROR_IO_PENDING)
        {
            return Err(e);
        }
        let stop = self.stop.as_deref().filter(|_| until.is_none());
        let events: Vec<HANDLE> = std::iter::once(&self.done).chain(stop).map(raw).collect();
        let mut moved = 0;
        unsafe {
            let time = until.map_or(INFINITE, milliseconds);
            if WaitForMultipleObjects(&events, false, time) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(raw(&self.pipe), Some(state));
            }
            // Until this returns, Windows can still write into `state` and the buffer.
            GetOverlappedResult(raw(&self.pipe), state, &mut moved, true)?;
        }
        Ok(moved as usize)
    }
}

/// As whom this program runs.
struct Rights {
    user: String,
    /// `S-1-16-8192` for usual programs, more for those started as administrator.
    level: String,
    session: u32,
}

impl Rights {
    fn own() -> WinResult<Rights> {
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
            let token = owned(token);
            let mut session = 0;
            ProcessIdToSessionId(GetCurrentProcessId(), &mut session)?;
            Ok(Rights {
                user: token_text(&token, TokenUser, |user: &TOKEN_USER| user.User.Sid)?,
                level: token_text(&token, TokenIntegrityLevel, |level: &TOKEN_MANDATORY_LABEL| {
                    level.Label.Sid
                })?,
                session,
            })
        }
    }

    /// The number counts versions of what is said through the pipe.
    fn path(&self, name: &str) -> WinResult<HSTRING> {
        let path = format!(r"\\.\pipe\{name}-2-{}-{}-{}", self.session, self.level, self.user);
        if name.contains('\\') || path.encode_utf16().count() > 256 {
            return Err(Error::new(E_INVALIDARG, "no name for a pipe"));
        }
        Ok(path.into())
    }

    /// Create the pipe, or `None` when there is one already.
    fn first_pipe(&self, path: &HSTRING) -> WinResult<Option<OwnedHandle>> {
        // For this user alone, not from the network, and not for programs with fewer rights.
        let (user, level) = (&self.user, &self.level);
        let who = HSTRING::from(format!("O:{user}D:P(D;;GA;;;NU)(A;;GA;;;{user})S:(ML;;NRNW;;;{level})"));
        unsafe {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &who,
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let access = PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED;
            let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS;
            let pipe = CreateNamedPipeW(path, access, mode, 1, 64, 1 << 16, 0, Some(&security));
            let created = if pipe.is_invalid() { Err(Error::from_thread()) } else { Ok(Some(owned(pipe))) };
            LocalFree(Some(HLOCAL(descriptor.0)));
            match created {
                Err(e) if is(&e, ERROR_ACCESS_DENIED) || is(&e, ERROR_PIPE_BUSY) => Ok(None),
                created => created,
            }
        }
    }

    /// Anybody can create a pipe with any name. Who owns it, and with which rights, is written down by Windows.
    fn check(&self, pipe: &OwnedHandle) -> WinResult<()> {
        let (mut owner, mut labels) = (PSID::default(), std::ptr::null_mut::<ACL>());
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            GetSecurityInfo(
                raw(pipe),
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION,
                Some(&mut owner),
                None,
                None,
                Some(&mut labels),
                Some(&mut descriptor),
            )
            .ok()?;
            let same = || -> WinResult<bool> {
                let mut label = std::ptr::null_mut::<c_void>();
                GetAce(labels, 0, &mut label)?;
                let label = label as *const SYSTEM_MANDATORY_LABEL_ACE;
                let level = PSID(&raw const (*label).SidStart as *mut c_void);
                let is_label = (*label).Header.AceType as u32 == SYSTEM_MANDATORY_LABEL_ACE_TYPE;
                Ok(is_label && sid_text(owner)? == self.user && sid_text(level)? == self.level)
            };
            let same = !labels.is_null() && same().unwrap_or(false);
            LocalFree(Some(HLOCAL(descriptor.0)));
            if same { Ok(()) } else { Err(ERROR_ACCESS_DENIED.into()) }
        }
    }
}

/// One of the things a token knows, which all begin with the address of what is wanted.
unsafe fn token_text<T>(
    token: &OwnedHandle,
    class: TOKEN_INFORMATION_CLASS,
    sid: impl Fn(&T) -> PSID,
) -> WinResult<String> {
    // Longer than the longest of them, and at an address that suits them all.
    let mut buffer = [0u64; 32];
    let mut length = 0;
    let start = buffer.as_mut_ptr() as *mut c_void;
    GetTokenInformation(raw(token), class, Some(start), size_of_val(&buffer) as u32, &mut length)?;
    sid_text(sid(&*(start as *const T)))
}

unsafe fn sid_text(sid: PSID) -> WinResult<String> {
    let mut text = PWSTR::null();
    ConvertSidToStringSidW(sid, &mut text)?;
    let copy = String::from_utf16_lossy(text.as_wide());
    LocalFree(Some(HLOCAL(text.0 as *mut c_void)));
    Ok(copy)
}

fn event() -> WinResult<OwnedHandle> {
    unsafe { CreateEventW(None, true, false, None) }.map(owned)
}

fn owned(handle: HANDLE) -> OwnedHandle {
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn is(error: &Error, code: WIN32_ERROR) -> bool {
    error.code() == code.to_hresult()
}

fn milliseconds(until: Instant) -> u32 {
    until.saturating_duration_since(Instant::now()).as_millis() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Scratch, example};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use std::sync::mpsc::{Receiver, channel};
    use windows::Win32::Security::{
        DuplicateTokenEx, ImpersonateLoggedOnUser, RevertToSelf, SID_AND_ATTRIBUTES, SecurityImpersonation,
        SetTokenInformation, TOKEN_ALL_ACCESS, TokenPrimary,
    };
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;

    /// A name that no other test and no running player uses.
    fn name(test: &str) -> String {
        format!("test {test} {}", std::process::id())
    }

    fn words(text: &str) -> Vec<String> {
        text.split('|').map(String::from).collect()
    }

    fn listening(name: &str) -> (Listener, Receiver<Vec<String>>) {
        let (heard, news) = channel();
        let listener = listen(name, move |arguments| heard.send(arguments).unwrap()).unwrap();
        (listener.expect("nobody else has this name"), news)
    }

    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn the_first_one_hears_what_the_others_were_started_with() {
        let name = name("first");
        let (_listener, news) = listening(&name);
        assert!(listen(&name, |_| panic!("there is a listener already")).unwrap().is_none());
        for arguments in [words("M:\\動画\\夏 1.mkv|--add||\"quoted\" 😀"), vec![], vec!["x".repeat(500_000)]]
        {
            assert!(tell(&name, &arguments));
            assert_eq!(news.recv_timeout(SOON).unwrap(), arguments);
        }
        assert!(news.try_recv().is_err(), "once each");
    }

    #[test]
    fn nobody_is_told_when_nobody_listens() {
        let asked = Instant::now();
        assert!(!tell(&name("nobody"), &words("a.mkv")));
        assert!(asked.elapsed() < Duration::from_secs(1));
        assert!(listen("not\\possible", |_| {}).is_err());
        assert!(!tell("not\\possible", &[]));
    }

    #[test]
    fn a_listener_that_has_gone_leaves_its_name() {
        let name = name("gone");
        let (listener, news) = listening(&name);
        assert!(tell(&name, &words("a.mkv")));
        // Somebody who still holds the other end must not keep the name.
        let _held = connect(&Rights::own().unwrap().path(&name).unwrap(), SOON).unwrap();
        drop(listener);
        assert_eq!(news.iter().count(), 1, "what was said before is known");
        assert!(!tell(&name, &words("b.mkv")));
        let (_listener, news) = listening(&name);
        assert!(tell(&name, &words("c.mkv")));
        assert_eq!(news.recv_timeout(SOON).unwrap(), words("c.mkv"));
    }

    /// Otherwise both would open the same files, or nobody. This program is slow to look for its answer.
    #[test]
    fn a_window_that_closes_still_hears_who_talks_to_it_at_that_moment() {
        let name = name("closes");
        let (listener, news) = listening(&name);
        let slow = stranger(&name);
        let until = Instant::now() + SOON;
        slow.write(&packed(&words("a.mkv")), until).unwrap();
        slow.read(&mut [0], until).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| drop(listener));
            std::thread::sleep(Duration::from_millis(100));
            slow.write(&[1], until).expect("somebody waits for it");
        });
        assert_eq!(news.recv_timeout(SOON).unwrap(), words("a.mkv"));
    }

    /// This one was asleep for longer than the listener waits, once before its answer and once after it.
    #[test]
    fn a_program_that_is_too_slow_knows_that_it_was_not_heard() {
        let name = name("slow");
        let (_listener, news) = listening(&name);
        for reads_first in [false, true] {
            let slow = stranger(&name);
            let until = Instant::now() + SOON;
            slow.write(&packed(&words("a.mkv")), until).unwrap();
            let read = |slow: &End| slow.read(&mut [0], until);
            if reads_first {
                read(&slow).unwrap();
            }
            // On a busy PC the listener is late as well, and then it still hears what comes in time for it.
            std::thread::sleep(PATIENCE * 2);
            let answered = if reads_first { Ok(()) } else { read(&slow) };
            assert!(answered.and_then(|()| slow.write(&[1], until)).is_err());
            assert!(news.try_recv().is_err());
        }
        assert!(tell(&name, &words("b.mkv")));
        assert_eq!(news.recv_timeout(SOON).unwrap(), words("b.mkv"));
    }

    #[test]
    fn a_window_that_takes_long_to_open_a_film_has_heard_it_all_the_same() {
        let name = name("busy");
        let (heard, news) = channel();
        let (go_on, wait) = channel::<()>();
        let busy = move |arguments| {
            wait.recv().unwrap_or_default();
            heard.send(arguments).unwrap();
        };
        let _listener = listen(&name, busy).unwrap().unwrap();
        let go_on = go_on;
        let asked = Instant::now();
        assert!(tell(&name, &words("a.mkv")));
        assert!(asked.elapsed() < Duration::from_secs(1));
        drop(go_on);
        assert_eq!(news.recv_timeout(SOON).unwrap(), words("a.mkv"));
    }

    #[test]
    fn a_listener_that_hangs_does_not_hang_the_others() {
        let name = name("hangs");
        let (go_on, wait) = channel::<()>();
        let _listener = listen(&name, move |_| wait.recv().unwrap_or_default()).unwrap().unwrap();
        // Dropped before the listener, also when an assertion fails.
        let go_on = go_on;
        let times = TellTimes { turn: Duration::from_millis(400), answer: Duration::from_millis(300) };
        std::thread::scope(|scope| {
            let all: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        let asked = Instant::now();
                        let told = hand_over(&name, &words("a.mkv"), times).is_ok();
                        assert!(asked.elapsed() < Duration::from_secs(3), "{:?}", asked.elapsed());
                        told
                    })
                })
                .collect();
            let told = all.into_iter().map(|one| one.join().unwrap()).filter(|told| *told);
            assert_eq!(told.count(), 1, "the one that was heard before it began to hang");
        });
        drop(go_on);
    }

    /// Another end of the pipe that does not behave like [`tell`].
    fn stranger(name: &str) -> End {
        let pipe = connect(&Rights::own().unwrap().path(name).unwrap(), SOON).unwrap();
        End { pipe, done: event().unwrap(), stop: None }
    }

    #[test]
    fn a_program_that_hangs_or_talks_nonsense_does_not_disturb_the_others() {
        let name = name("nonsense");
        let (_listener, news) = listening(&name);
        let until = Instant::now() + SOON;
        let nonsense: [&[u8]; 6] = [
            b"",
            b"\x05",
            b"\xFF\xFF\xFF\xFF",
            b"\x02\0\0\0ab",
            b"\x06\0\0\0\xFF\0\0\0ab",
            b"\x05\0\0\0\x01\0\0\0\xFF",
        ];
        for bytes in nonsense {
            let stranger = stranger(&name);
            stranger.write(bytes, until).unwrap();
            assert!(tell(&name, &words("after|that")), "{bytes:x?}");
            assert_eq!(news.recv_timeout(SOON).unwrap(), words("after|that"));
        }
        assert!(news.try_recv().is_err());
    }

    /// It opens its files itself, and they must not open twice.
    #[test]
    fn a_program_that_has_given_up_waiting_is_not_heard_later() {
        let name = name("given up");
        let (heard, news) = channel();
        let (go_on, wait) = channel::<()>();
        let busy = move |arguments| {
            heard.send(arguments).unwrap();
            wait.recv().unwrap_or_default();
        };
        let _listener = listen(&name, busy).unwrap().unwrap();
        let go_on = go_on;
        std::thread::scope(|scope| {
            scope.spawn(|| tell(&name, &words("first")));
            assert_eq!(news.recv_timeout(SOON).unwrap(), words("first"));
            go_on.send(()).unwrap();
            // It says everything and is gone before anybody could listen to it.
            stranger(&name).write(&packed(&words("impatient")), Instant::now() + SOON).unwrap();
            drop(go_on);
            assert!(tell(&name, &words("last")));
        });
        assert_eq!(news.recv_timeout(SOON).unwrap(), words("last"));
    }

    /// Run something with the rights that browsers give to the programs of web pages.
    fn with_few_rights<T: Send>(work: impl FnOnce() -> T + Send) -> T {
        let work = || unsafe {
            let (mut own, mut weak) = (HANDLE::default(), HANDLE::default());
            OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own).unwrap();
            let own = owned(own);
            DuplicateTokenEx(
                raw(&own),
                TOKEN_ALL_ACCESS,
                None,
                SecurityImpersonation,
                TokenPrimary,
                &mut weak,
            )
            .unwrap();
            let weak = owned(weak);
            // S-1-16-4096
            let mut low = windows::Win32::Security::SID {
                Revision: 1,
                SubAuthorityCount: 1,
                IdentifierAuthority: windows::Win32::Security::SID_IDENTIFIER_AUTHORITY {
                    Value: [0, 0, 0, 0, 0, 16],
                },
                SubAuthority: [4096],
            };
            let label = SID_AND_ATTRIBUTES { Sid: PSID(&raw mut low as *mut c_void), Attributes: 0x20 };
            let label = TOKEN_MANDATORY_LABEL { Label: label };
            let size = size_of_val(&label) as u32;
            SetTokenInformation(raw(&weak), TokenIntegrityLevel, &raw const label as *const c_void, size)
                .unwrap();
            ImpersonateLoggedOnUser(raw(&weak)).unwrap();
            let done = work();
            RevertToSelf().unwrap();
            done
        };
        std::thread::scope(|scope| scope.spawn(work).join().unwrap())
    }

    #[test]
    fn a_program_with_fewer_rights_is_not_heard() {
        let name = name("weak speaker");
        let (_listener, news) = listening(&name);
        let path = Rights::own().unwrap().path(&name).unwrap();
        let refused = with_few_rights(|| connect(&path, Duration::ZERO).unwrap_err());
        assert_eq!(refused.code(), ERROR_ACCESS_DENIED.to_hresult());
        assert!(news.try_recv().is_err());
        assert!(tell(&name, &words("a.mkv")), "one with the same rights is");
    }

    #[test]
    fn nothing_is_told_to_a_listener_with_fewer_rights() {
        let name = name("weak listener");
        let path = Rights::own().unwrap().path(&name).unwrap();
        // It has the right name and the right user, and lets everybody in.
        let pipe = with_few_rights(|| unsafe {
            let access = PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED;
            let pipe = CreateNamedPipeW(&path, access, PIPE_TYPE_BYTE, 1, 64, 1 << 16, 0, None);
            assert!(!pipe.is_invalid(), "{}", Error::from_thread());
            owned(pipe)
        });
        let stop = Arc::new(event().unwrap());
        let weak = End { pipe, done: event().unwrap(), stop: Some(stop.clone()) };
        std::thread::scope(|scope| {
            let learned = scope.spawn(|| {
                weak.wait_for_program()?;
                weak.read(&mut [0], Instant::now() + SOON)
            });
            assert!(!tell(&name, &words("M:\\private\\film.mkv")));
            unsafe { SetEvent(raw(&stop)) }.unwrap();
            assert!(learned.join().unwrap().is_err());
        });
        assert!(listen(&name, |_| {}).unwrap().is_none(), "the name is taken all the same");
    }

    fn start(name: &str, folder: &Scratch, count: usize, argument: &str) -> Child {
        let mut program = Command::new(example("one_window"));
        program.arg(name).arg(folder.path()).arg(count.to_string()).arg(argument);
        program.creation_flags(CREATE_NO_WINDOW.0).spawn().unwrap()
    }

    /// Forty files are selected in Explorer and opened together.
    #[test]
    fn of_many_programs_started_at_once_one_opens_all_files() {
        const PROGRAMS: usize = 40;
        let (name, folder) = (name("storm"), Scratch::new("storm"));
        let films: Vec<String> = (0..PROGRAMS).map(|n| format!("M:\\動画\\第{n:02}話.mkv")).collect();
        let programs: Vec<Child> = films.iter().map(|film| start(&name, &folder, PROGRAMS, film)).collect();
        for mut program in programs {
            assert!(program.wait().unwrap().success());
        }
        let [list] = &folder.names()[..] else { panic!("{:?}", folder.names()) };
        assert!(list.starts_with("heard-"));
        let heard = std::fs::read_to_string(folder.path().join(list)).unwrap();
        let mut heard: Vec<&str> = heard.lines().collect();
        heard.sort();
        assert_eq!(heard, films);
    }

    #[test]
    fn a_listener_that_dies_makes_room_at_once() {
        let (name, folder) = (name("dies"), Scratch::new("dies"));
        let mut program = start(&name, &folder, 0, "a.mkv");
        let begun = Instant::now();
        while folder.names().is_empty() && begun.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(tell(&name, &words("b.mkv")), "it listens");
        program.kill().unwrap();
        program.wait().unwrap();
        assert!(!tell(&name, &words("c.mkv")));
        listening(&name);
    }
}
