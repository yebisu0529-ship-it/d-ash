// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Pieces of files from the web, through WinHTTP, which knows the proxy of the PC and checks certificates.
//!
//! Windows works on threads of its own and reports what came of it. That is the only way of using it in which a wait
//! can be ended at any moment, whatever the server does.

use super::Trouble;
use crate::NAME;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_CANNOT_CONNECT, ERROR_WINHTTP_CONNECTION_ERROR, ERROR_WINHTTP_INVALID_SERVER_RESPONSE,
    ERROR_WINHTTP_NAME_NOT_RESOLVED, ERROR_WINHTTP_SECURE_FAILURE, ERROR_WINHTTP_TIMEOUT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ASYNC_RESULT, WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING,
    WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE, WINHTTP_CALLBACK_STATUS_READ_COMPLETE,
    WINHTTP_CALLBACK_STATUS_REQUEST_ERROR, WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE,
    WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_ASYNC, WINHTTP_FLAG_SECURE,
    WINHTTP_FLAG_SECURE_DEFAULTS, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_CONTEXT_VALUE,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_IPV6_FAST_FALLBACK, WINHTTP_QUERY_CONTENT_RANGE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle,
    WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetStatusCallback,
};
use windows::core::{Error, HRESULT, HSTRING, Result as WinResult, w};

/// Windows reports when so much is there. A server that sends less in the time that it may say nothing counts as
/// silent.
const BLOCK: usize = 1 << 15;
const REDIRECTS: usize = 5;
/// How soon a wait notices that it has to end.
const GLANCE: Duration = Duration::from_millis(50);

/// `https://host:port/path?query`, taken apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub secure: bool,
    pub host: String,
    port: u16,
    path: String,
}

impl Address {
    pub fn parse(text: &str) -> Option<Address> {
        let (scheme, rest) = text.split_once("://")?;
        let secure = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let rest = rest.split('#').next()?;
        let (server, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        let (host, port) = match server.split_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (server, if secure { 443 } else { 80 }),
        };
        // No names and passwords, and nothing that Windows could understand in another way than this.
        let usual = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
        let good = !host.is_empty() && host.chars().all(usual) && !path.contains(|c: char| c.is_control());
        let path = if path.starts_with('/') { path.into() } else { format!("/{path}") };
        good.then(|| Address { secure, host: host.to_ascii_lowercase(), port, path })
    }

    /// Where a server sends on to.
    fn follow(&self, to: &str) -> Option<Address> {
        let scheme = if self.secure { "https" } else { "http" };
        if to.contains("://") {
            Address::parse(to)
        } else if to.starts_with("//") {
            Address::parse(&format!("{scheme}:{to}"))
        } else if to.starts_with('/') {
            Address::parse(&format!("{scheme}://{}:{}{to}", self.host, self.port))
        } else {
            None
        }
    }
}

pub struct Web {
    session: Handle,
    /// Which places are asked at all, also when a server sends there.
    allowed: fn(&Address) -> bool,
    /// How long a server may say nothing.
    silence: Duration,
}

impl Web {
    /// With `encrypted` Windows itself refuses everything else, and whatever is older than TLS 1.2.
    pub fn open(allowed: fn(&Address) -> bool, encrypted: bool, silence: Duration) -> Result<Web, Trouble> {
        let open = || unsafe {
            let flags = if encrypted { WINHTTP_FLAG_SECURE_DEFAULTS } else { WINHTTP_FLAG_ASYNC };
            let proxy = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
            let session = Handle::new(WinHttpOpen(&HSTRING::from(NAME), proxy, None, None, flags))?;
            // Where IPv6 is broken, it does not take a minute until IPv4 is tried. Older versions do not know this.
            let on = 1u32.to_ne_bytes();
            let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_IPV6_FAST_FALLBACK, Some(&on));
            let wanted = WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
                | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
                | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
                | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
                | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING;
            let before = WinHttpSetStatusCallback(session.0, Some(report), wanted, 0);
            if before.is_some_and(|before| before as usize == usize::MAX) {
                return Err(Error::from_thread());
            }
            Ok(session)
        };
        let session =
            open().map_err(|e| Trouble::Lasting(format!("Windows gives no way to the web: {e}")))?;
        Ok(Web { session, allowed, silence })
    }

    /// The bytes `first` to `last` of the file at this address, in order. `take` gets exactly these when all goes well,
    /// and some of the first ones otherwise.
    pub fn piece(
        &self,
        address: &str,
        (first, last): (u64, u64),
        stop: &AtomicBool,
        take: &mut dyn FnMut(&[u8]) -> Result<(), Trouble>,
    ) -> Result<(), Trouble> {
        let mut place = Address::parse(address).ok_or(Trouble::Lasting("this is no address".into()))?;
        for _ in 0..=REDIRECTS {
            let host = place.host.clone();
            if !(self.allowed)(&place) {
                return Err(Trouble::Lasting(format!("{host} may not be asked without encryption")));
            }
            let answer = self.ask(&place, (first, last), stop)?;
            match answer.status()? {
                206 => return answer.read((first, last), take),
                301 | 302 | 303 | 307 | 308 => {
                    let next = answer.header(WINHTTP_QUERY_LOCATION).and_then(|to| place.follow(&to));
                    place = next.ok_or(Trouble::Lasting(format!("{host} sends on to nowhere")))?;
                }
                200 => return Err(Trouble::Lasting(format!("{host} sends only whole files"))),
                status @ (408 | 429 | 500..=599) => {
                    return Err(Trouble::Passing(format!("{host} answers {status}")));
                }
                status => return Err(Trouble::Lasting(format!("{host} answers {status}"))),
            }
        }
        Err(Trouble::Lasting(format!("{} sends on and on", place.host)))
    }

    fn ask<'a>(
        &'a self,
        place: &Address,
        (first, last): (u64, u64),
        stop: &'a AtomicBool,
    ) -> Result<Answer<'a>, Trouble> {
        let line = Arc::new(Line::new());
        let begin = || unsafe {
            let server =
                Handle::new(WinHttpConnect(self.session.0, &HSTRING::from(&place.host), place.port, 0))?;
            let flags = if place.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
            let path = HSTRING::from(&place.path);
            let request =
                Handle::new(WinHttpOpenRequest(server.0, w!("GET"), &path, None, None, null(), flags))?;
            // Where a server sends on to is looked at before anybody goes there.
            let off = (WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES).to_ne_bytes();
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off))?;
            // Windows holds on to the line, and lets go of it with its last report.
            let held = Arc::into_raw(line.clone());
            let context = (held as usize).to_ne_bytes();
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_CONTEXT_VALUE, Some(&context))
                .inspect_err(|_| drop(Arc::from_raw(held)))?;
            Ok((request, server))
        };
        let (request, server) = begin().map_err(|e| self::trouble(&place.host, e))?;
        let context = Arc::as_ptr(&line) as usize;
        let host = place.host.clone();
        let answer = Answer { request, _server: server, line, host, stop, silence: self.silence };
        let range: Vec<u16> = format!("Range: bytes={first}-{last}\r\n").encode_utf16().collect();
        answer.run(|request| unsafe { WinHttpSendRequest(request, Some(&range), None, 0, 0, context) })?;
        answer.run(|request| unsafe { WinHttpReceiveResponse(request, null_mut()) })?;
        Ok(answer)
    }
}

/// A request that is under way, and its answer. Dropping it ends both.
struct Answer<'a> {
    // Closed in this order.
    request: Handle,
    _server: Handle,
    line: Arc<Line>,
    host: String,
    stop: &'a AtomicBool,
    silence: Duration,
}

impl Answer<'_> {
    /// Begin something and wait until Windows reports that it is done. Returns how many bytes that brought.
    fn run(&self, begin: impl FnOnce(*mut c_void) -> WinResult<()>) -> Result<usize, Trouble> {
        begin(self.request.0).map_err(|e| trouble(&self.host, e))?;
        let begun = Instant::now();
        let mut news = self.line.news.lock().unwrap_or_else(|e| e.into_inner());
        while !self.stop.load(Ordering::Relaxed) {
            match news.take() {
                Some(News::Done(bytes)) => return Ok(bytes),
                Some(News::Failed(code)) => return Err(trouble(&self.host, Error::from_hresult(of(code)))),
                None if begun.elapsed() > self.silence => {
                    return Err(Trouble::Passing(format!("{} says nothing any more", self.host)));
                }
                None => {}
            }
            news = self.line.bell.wait_timeout(news, GLANCE).unwrap_or_else(|e| e.into_inner()).0;
        }
        Err(Trouble::Stopped)
    }

    fn status(&self) -> Result<u32, Trouble> {
        let (mut status, mut size) = (0u32, 4);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let to = Some(&raw mut status as *mut c_void);
        unsafe { WinHttpQueryHeaders(self.request.0, what, None, to, &mut size, null_mut()) }
            .map_err(|e| trouble(&self.host, e))?;
        Ok(status)
    }

    fn header(&self, which: u32) -> Option<String> {
        let mut bytes = 0;
        unsafe {
            // The first question only tells how long the answer is.
            let _ = WinHttpQueryHeaders(self.request.0, which, None, None, &mut bytes, null_mut());
            let mut units = vec![0u16; bytes as usize / 2 + 1];
            let to = Some(units.as_mut_ptr() as *mut c_void);
            WinHttpQueryHeaders(self.request.0, which, None, to, &mut bytes, null_mut()).ok()?;
            Some(String::from_utf16_lossy(&units[..bytes as usize / 2]))
        }
    }

    fn read(
        &self,
        (first, last): (u64, u64),
        take: &mut dyn FnMut(&[u8]) -> Result<(), Trouble>,
    ) -> Result<(), Trouble> {
        let range = self.header(WINHTTP_QUERY_CONTENT_RANGE).unwrap_or_default();
        if !range.starts_with(&format!("bytes {first}-{last}/")) {
            return Err(Trouble::Lasting(format!("{} sends another part than it was asked for", self.host)));
        }
        let mut left = last - first + 1;
        while left > 0 {
            let want = left.min(BLOCK as u64) as u32;
            let buffer = self.line.buffer.get();
            let to = unsafe { (*buffer).as_mut_ptr() } as *mut c_void;
            let got = self.run(|request| unsafe { WinHttpReadData(request, to, want, null_mut()) })?;
            if got == 0 {
                return Err(Trouble::Passing(format!("{} stops in the middle", self.host)));
            }
            // Windows does not touch it any more, until it is asked again.
            take(unsafe { &(&(*buffer))[..got] })?;
            left -= got as u64;
        }
        Ok(())
    }
}

/// What Windows and whoever waits for it share.
struct Line {
    news: Mutex<Option<News>>,
    bell: Condvar,
    /// Belongs to Windows from the beginning of a read until its report, and for good when nobody waits for that.
    buffer: UnsafeCell<Box<[u8]>>,
}

unsafe impl Send for Line {}
unsafe impl Sync for Line {}

enum News {
    Done(usize),
    Failed(u32),
}

impl Line {
    fn new() -> Line {
        let buffer = UnsafeCell::new(vec![0; BLOCK].into_boxed_slice());
        Line { news: Mutex::new(None), bell: Condvar::new(), buffer }
    }
}

/// Windows calls this on any thread. The last call about a request is that it is closed.
unsafe extern "system" fn report(_: *mut c_void, context: usize, what: u32, about: *mut c_void, length: u32) {
    let line = context as *const Line;
    if line.is_null() {
        return;
    }
    let news = match what {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => {
            News::Done(0)
        }
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => News::Done(length as usize),
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => {
            News::Failed((*(about as *const WINHTTP_ASYNC_RESULT)).dwError)
        }
        WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => return drop(Arc::from_raw(line)),
        _ => return,
    };
    *(*line).news.lock().unwrap_or_else(|e| e.into_inner()) = Some(news);
    (*line).bell.notify_all();
}

struct Handle(*mut c_void);

// Windows allows using them on any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    fn new(handle: *mut c_void) -> WinResult<Handle> {
        if handle.is_null() { Err(Error::from_thread()) } else { Ok(Handle(handle)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn of(code: u32) -> HRESULT {
    HRESULT::from_win32(code)
}

/// In plain words, because Windows has none for these numbers.
fn trouble(host: &str, error: Error) -> Trouble {
    let code = error.code();
    let words = [
        (ERROR_WINHTTP_NAME_NOT_RESOLVED, "cannot be found"),
        (ERROR_WINHTTP_CANNOT_CONNECT, "cannot be reached"),
        (ERROR_WINHTTP_TIMEOUT, "does not answer"),
        (ERROR_WINHTTP_CONNECTION_ERROR, "has ended the connection"),
        (ERROR_WINHTTP_INVALID_SERVER_RESPONSE, "ends without a proper answer"),
    ];
    if code == of(ERROR_WINHTTP_SECURE_FAILURE) {
        return Trouble::Lasting(format!("{host} has no encryption that Windows trusts"));
    }
    match words.iter().find(|(known, _)| of(*known) == code) {
        Some((_, words)) => Trouble::Passing(format!("{host} {words}")),
        None => Trouble::Passing(format!("the way to {host} fails with error {}", code.0 & 0xFFFF)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_taken_apart() {
        let parse =
            |text: &str| Address::parse(text).map(|place| (place.secure, place.host, place.port, place.path));
        let expected = |secure, host: &str, port, path: &str| Some((secure, host.into(), port, path.into()));
        assert_eq!(
            parse("https://Example.com/a%20b?c=d/e#f"),
            expected(true, "example.com", 443, "/a%20b?c=d/e")
        );
        assert_eq!(parse("http://127.0.0.1:8080"), expected(false, "127.0.0.1", 8080, "/"));
        assert_eq!(parse("https://example.com?a"), expected(true, "example.com", 443, "/?a"));
        for bad in [
            "ftp://example.com/",
            "example.com/a",
            "https:///a",
            "https://user@example.com/",
            "https://example.com:x/",
            "https://example.com\\@other.example/",
            "https://example.com/a\nb",
            "",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_server_can_send_on_to_another_place() {
        let place = Address::parse("https://example.com:444/a/b").unwrap();
        let follow = |to: &str| {
            place
                .follow(to)
                .map(|place| format!("{} {} {}{}", place.secure, place.host, place.port, place.path))
        };
        assert_eq!(follow("https://other.example/c?d").as_deref(), Some("true other.example 443/c?d"));
        assert_eq!(follow("http://other.example/").as_deref(), Some("false other.example 80/"));
        assert_eq!(follow("//other.example/c").as_deref(), Some("true other.example 443/c"));
        assert_eq!(follow("/c").as_deref(), Some("true example.com 444/c"));
        assert_eq!(follow("c"), None);
        assert_eq!(follow("file:///C:/a"), None);
    }
}
