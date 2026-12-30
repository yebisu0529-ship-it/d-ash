// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! A small web server on this PC has two archives with three libraries. How it answers is up to the test.

use super::unpack::Sha256;
use super::*;
use crate::testing::Scratch;
use miniz_oxide::deflate::compress_to_vec;
use std::cell::RefCell;
use std::io::Read as _;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Barrier};
use std::thread::JoinHandle;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile,
};

const BIG: &str = "big.dll";
const SMALL: &str = "small.dll";
/// The only one in the second archive.
const OTHER: &str = "other.dll";
const NAMES: [&str; 3] = [BIG, OTHER, SMALL];

struct Good {
    name: &'static str,
    archive: String,
    at: usize,
    piece: Vec<u8>,
    contents: Vec<u8>,
    sha256: String,
}

struct Shop {
    folder: Scratch,
    goods: Vec<Good>,
    server: Server,
}

impl Shop {
    fn new(manners: impl Fn(&Request, &mut TcpStream) -> io::Result<()> + Send + Sync + 'static) -> Shop {
        Shop::with(&[(BIG, 0, 600_000), (SMALL, 0, 50_000), (OTHER, 1, 40_000)], manners)
    }

    /// Every library has a name, one of the two archives, and a size.
    fn with(
        goods: &[(&'static str, usize, usize)],
        manners: impl Fn(&Request, &mut TcpStream) -> io::Result<()> + Send + Sync + 'static,
    ) -> Shop {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut archives = [("/first.zip", vec![1; 1000]), ("/second.zip", vec![2; 100])];
        let good = |&(name, archive, length): &(&'static str, usize, usize)| {
            let (contents, (path, archive)) = (noise(length), &mut archives[archive]);
            let (at, piece) = (archive.len(), compress_to_vec(&contents, 6));
            archive.extend(&piece);
            archive.extend([3; 200]);
            let archive = format!("http://127.0.0.1:{port}{path}");
            Good { name, archive, at, piece, sha256: hash(&contents), contents }
        };
        let goods = goods.iter().map(good).collect();
        let server = Server::new(listener, archives.map(|(path, bytes)| (path, bytes.into())), manners);
        Shop { folder: Scratch::new("parts"), goods, server }
    }

    fn parts(&self) -> Vec<Part<'_>> {
        let parts = self.goods.iter().map(|good| Part {
            name: good.name,
            archive: &good.archive,
            at: good.at as u64,
            packed: good.piece.len() as u64,
            bytes: good.contents.len() as u64,
            sha256: &good.sha256,
        });
        parts.collect()
    }

    fn fetch(&self) -> Result<(), String> {
        job(&self.parts()).fetch(self.folder.path(), &|_, _| {}, &AtomicBool::new(false))
    }

    fn good(&self, name: &str) -> &Good {
        self.goods.iter().find(|good| good.name == name).unwrap()
    }

    /// Which bytes of a library the server was asked for.
    fn asked_for(&self, name: &str) -> Vec<(usize, usize)> {
        let good = self.good(name);
        let its = |(path, first, last): (String, usize, usize)| {
            let whose =
                good.archive.ends_with(&path) && (good.at..good.at + good.piece.len()).contains(&first);
            whose.then(|| (first - good.at, last + 1 - good.at))
        };
        self.server.asked().into_iter().filter_map(its).collect()
    }

    /// These are there, and whatever has the name of a library is the right thing.
    fn assert_there(&self, names: &[&str]) {
        for good in &self.goods {
            let there = std::fs::read(self.folder.path().join(good.name)).ok();
            assert_eq!(there.is_some(), names.contains(&good.name), "{}", good.name);
            assert!(there.is_none_or(|there| there == good.contents), "{} is not right", good.name);
        }
    }
}

fn job<'a>(parts: &'a [Part<'a>]) -> Job<'a> {
    let allowed = |place: &Address| place.host == "127.0.0.1";
    let (silence, pause) = (Duration::from_secs(5), Duration::from_millis(5));
    Job { parts, allowed, encrypted: false, silence, pause }
}

fn hash(bytes: &[u8]) -> String {
    let mut hash = Sha256::new().unwrap();
    hash.add(bytes).unwrap();
    hash.end().unwrap()
}

/// Can be compressed a little, as a library can.
fn noise(length: usize) -> Vec<u8> {
    let mut state = length as u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8 & 0x3F
    };
    (0..length).map(|_| next()).collect()
}

struct Request {
    path: String,
    first: usize,
    last: usize,
    /// How many came before this one.
    before: usize,
    archive: Arc<[u8]>,
}

impl Request {
    fn wanted(&self) -> &[u8] {
        &self.archive[self.first..=self.last]
    }

    fn head(&self) -> String {
        let (first, last, all) = (self.first, self.last, self.archive.len());
        let length = last + 1 - first;
        format!(
            "HTTP/1.1 206 Part\r\nContent-Range: bytes {first}-{last}/{all}\r\nContent-Length: {length}\r\n\r\n"
        )
    }

    /// As a good server does it.
    fn answer(&self, to: &mut TcpStream) -> io::Result<()> {
        to.write_all(self.head().as_bytes())?;
        to.write_all(self.wanted())
    }
}

/// Say nothing until the other side has had enough of that.
fn hang(stream: &mut TcpStream) -> io::Result<()> {
    stream.read(&mut [0]).map(|_| ())
}

struct Server {
    port: u16,
    /// Path, first and last byte.
    asked: Arc<Mutex<Vec<(String, usize, usize)>>>,
    closed: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn new(
        listener: TcpListener,
        archives: [(&'static str, Arc<[u8]>); 2],
        manners: impl Fn(&Request, &mut TcpStream) -> io::Result<()> + Send + Sync + 'static,
    ) -> Server {
        let port = listener.local_addr().unwrap().port();
        let (asked, closed, manners) =
            (Arc::<Mutex<Vec<_>>>::default(), Arc::<AtomicBool>::default(), Arc::new(manners));
        let (list, over) = (asked.clone(), closed.clone());
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming().take_while(|_| !over.load(Ordering::Relaxed)) {
                let (mut stream, archives) = (stream.unwrap(), archives.clone());
                let (list, manners) = (list.clone(), manners.clone());
                std::thread::spawn(move || {
                    let Some((path, first, last)) = heard(&mut stream) else { return };
                    let file = path.split('?').next().unwrap();
                    let (_, archive) = archives.into_iter().find(|(path, _)| file.ends_with(path)).unwrap();
                    let mut list = list.lock().unwrap();
                    let request = Request { path: path.clone(), first, last, before: list.len(), archive };
                    list.push((path, first, last));
                    drop(list);
                    // The other side can go at any time.
                    let _ = manners(&request, &mut stream);
                });
            }
        });
        Server { port, asked, closed, thread: Some(thread) }
    }

    fn asked(&self) -> Vec<(String, usize, usize)> {
        self.asked.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

fn heard(stream: &mut TcpStream) -> Option<(String, usize, usize)> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).ok()?;
        head.extend(byte);
        if !b"GET".starts_with(&head[..head.len().min(3)]) {
            let _ = stream.write_all(b"HTTP/1.1 400 What?\r\nContent-Length: 0\r\n\r\n");
            return None;
        }
    }
    let head = String::from_utf8(head).ok()?;
    let path = head.strip_prefix("GET ")?.split(' ').next()?;
    let (first, last) = head.split("Range: bytes=").nth(1)?.split("\r\n").next()?.split_once('-')?;
    Some((path.into(), first.parse().ok()?, last.parse().ok()?))
}

#[test]
fn everything_arrives_and_nothing_else_is_asked_for() {
    let shop = Shop::new(Request::answer);
    let (parts, folder) = (shop.parts(), shop.folder.path().join("not there").join("yet"));
    let (job, all) = (job(&parts), shop.goods.iter().map(|good| good.piece.len() as u64).sum());
    assert_eq!((job.are_there(&folder), job.missing_bytes(&folder)), (false, all));

    let told = RefCell::new(Vec::new());
    job.fetch(&folder, &|done, all| told.borrow_mut().push((done, all)), &AtomicBool::new(false)).unwrap();
    assert_eq!((job.are_there(&folder), job.missing_bytes(&folder)), (true, 0));
    let told = told.into_inner();
    assert!(told.is_sorted() && told.iter().all(|(_, of)| *of == all), "{told:?}");
    assert_eq!((told.first(), told.last()), (Some(&(0, all)), Some(&(all, all))));

    for good in &shop.goods {
        assert!(std::fs::read(folder.join(good.name)).unwrap() == good.contents, "{}", good.name);
        assert_eq!(shop.asked_for(good.name), [(0, good.piece.len())]);
    }
    assert_eq!(shop.server.asked().len(), 3);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3, "nothing else is left behind");
}

#[test]
fn what_is_there_is_checked_and_not_fetched_again() {
    let shop = Shop::new(Request::answer);
    shop.fetch().unwrap();
    shop.fetch().unwrap();
    assert_eq!(shop.server.asked().len(), 3);

    let mut damaged = shop.good(SMALL).contents.clone();
    damaged[20_000] ^= 1;
    shop.folder.file(SMALL, damaged);
    shop.fetch().unwrap();
    shop.assert_there(&NAMES);
    assert_eq!((shop.server.asked().len(), shop.asked_for(SMALL).len()), (4, 2));
}

#[test]
fn an_older_version_makes_way_for_the_new_one() {
    let shop = Shop::new(Request::answer);
    shop.fetch().unwrap();
    shop.folder.file(SMALL, "older, and shorter");
    assert!(!job(&shop.parts()).are_there(shop.folder.path()));
    shop.fetch().unwrap();
    shop.assert_there(&NAMES);
}

#[test]
fn what_has_arrived_without_being_unpacked_is_still_missing() {
    let shop = Shop::new(|request, to| request.answer(to));
    let (parts, folder) = (shop.parts(), shop.folder.path());
    for good in &shop.goods {
        let (name, bytes) =
            if good.name == SMALL { ("small.dll.part", &good.piece) } else { (good.name, &good.contents) };
        std::fs::write(folder.join(name), bytes).unwrap();
    }
    let job = job(&parts);
    assert_eq!((job.are_there(folder), job.missing_bytes(folder)), (false, 1));
    shop.fetch().unwrap();
    shop.assert_there(&NAMES);
    assert_eq!(shop.server.asked(), [], "nobody is asked for what is there");
    assert_eq!((job.are_there(folder), job.missing_bytes(folder)), (true, 0));
}

#[test]
fn a_connection_that_breaks_costs_nothing_that_has_arrived() {
    let shop = Shop::new(|request, stream| {
        stream.write_all(request.head().as_bytes())?;
        stream.write_all(request.wanted().chunks(150_000).next().unwrap())
    });
    shop.fetch().unwrap();
    shop.assert_there(&NAMES);
    let end = shop.good(BIG).piece.len();
    assert_eq!(shop.asked_for(BIG), [0, 150_000, 300_000, 450_000].map(|begin| (begin, end)));
}

#[test]
fn a_new_try_goes_on_where_the_last_one_was_stopped() {
    let slow = Arc::new(AtomicBool::new(true));
    let still = slow.clone();
    let shop = Shop::new(move |request, stream| {
        if !still.load(Ordering::Relaxed) {
            return request.answer(stream);
        }
        stream.write_all(request.head().as_bytes())?;
        request.wanted().chunks(1000).try_for_each(|some| {
            std::thread::sleep(Duration::from_millis(3));
            stream.write_all(some)
        })
    });
    let (parts, folder) = (shop.parts(), shop.folder.path());
    let (job, stop, stopped) = (job(&parts), AtomicBool::new(false), RefCell::new(None));
    let tell = |done, _| {
        if done > 150_000 {
            stop.store(true, Ordering::Relaxed);
            stopped.borrow_mut().get_or_insert_with(Instant::now);
        }
    };
    assert_eq!(job.fetch(folder, &tell, &stop), Err("stopped".into()));
    assert!(stopped.into_inner().unwrap().elapsed() < Duration::from_secs(1));
    assert!(!folder.join(BIG).exists());
    let missing = job.missing_bytes(folder);
    assert!(missing < job.all_bytes() - 150_000);

    slow.store(false, Ordering::Relaxed);
    let (before, told) = (shop.server.asked().len(), RefCell::new(Vec::new()));
    job.fetch(folder, &|done, _| told.borrow_mut().push(done), &AtomicBool::new(false)).unwrap();
    shop.assert_there(&NAMES);
    assert_eq!(told.borrow()[0], job.all_bytes() - missing);
    let fetched: usize = shop.server.asked()[before..].iter().map(|(_, first, last)| last + 1 - first).sum();
    assert_eq!(fetched as u64, missing);
}

#[test]
fn stopping_waits_for_nobody() {
    let hanging = Shop::new(|_, stream| hang(stream));
    let breaking = Shop::new(|_, _| Ok(()));
    for shop in [&hanging, &breaking] {
        let (parts, stop) = (shop.parts(), AtomicBool::new(false));
        let job = Job { pause: Duration::from_secs(10), ..job(&parts) };
        std::thread::scope(|scope| {
            let ending = scope.spawn(|| job.fetch(shop.folder.path(), &|_, _| {}, &stop));
            std::thread::sleep(Duration::from_millis(300));
            assert!(!ending.is_finished());
            let stopped = Instant::now();
            stop.store(true, Ordering::Relaxed);
            assert_eq!(ending.join().unwrap(), Err("stopped".into()));
            assert!(stopped.elapsed() < Duration::from_secs(1));
        });
    }
}

#[test]
fn what_a_crash_has_left_is_used_or_replaced() {
    let shop = Shop::new(Request::answer);
    let (big, other) = (shop.good(BIG), shop.good(OTHER));
    let mut half = big.piece[..200_000].to_vec();
    shop.folder.file("big.dll.part", &half);
    shop.folder.file("big.dll.new", "some of it");
    shop.folder.file(OTHER, &other.contents);
    shop.folder.file("other.dll.part", &other.piece);
    shop.folder.file(TURN, "");
    shop.fetch().unwrap();
    shop.assert_there(&NAMES);
    assert_eq!(shop.folder.names(), NAMES);
    assert_eq!(shop.asked_for(BIG), [(200_000, big.piece.len())]);
    assert_eq!(shop.asked_for(OTHER), []);

    // When the power fails, what was written last may be zeros. The other one is far too long.
    half[100_000..].fill(0);
    for left in [half, vec![0; 1_000_000]] {
        std::fs::remove_file(shop.folder.path().join(BIG)).unwrap();
        shop.folder.file("big.dll.part", left);
        shop.fetch().unwrap();
        shop.assert_there(&NAMES);
        assert_eq!(shop.folder.names(), NAMES);
    }
}

/// Fetches `other.dll` from a server with these manners, which does not work. Returns why, and how often the server was
/// asked.
fn failing(
    manners: impl Fn(&Request, &mut TcpStream) -> io::Result<()> + Send + Sync + 'static,
) -> (String, usize) {
    let shop = Shop::new(manners);
    let (parts, begun) = (shop.parts(), Instant::now());
    let job = Job { silence: Duration::from_millis(300), ..job(&parts[2..]) };
    let why = job.fetch(shop.folder.path(), &|_, _| {}, &AtomicBool::new(false)).unwrap_err();
    assert!(begun.elapsed() < Duration::from_secs(10), "{why}");
    shop.assert_there(&[]);
    (why.strip_prefix("other.dll: 127.0.0.1 ").expect(&why).into(), shop.server.asked().len())
}

const ALL_TRIES: usize = TRIES as usize;

#[test]
fn a_server_that_hangs_is_given_up() {
    let silent = ("says nothing any more".to_string(), ALL_TRIES);
    assert_eq!(failing(|_, stream| hang(stream)), silent);
    let after_the_head = |request: &Request, stream: &mut TcpStream| {
        stream.write_all(request.head().as_bytes())?;
        hang(stream)
    };
    assert_eq!(failing(after_the_head), silent);
    let drop_by_drop = |request: &Request, stream: &mut TcpStream| {
        stream.write_all(request.head().as_bytes())?;
        request.wanted().chunks(10).try_for_each(|some| {
            std::thread::sleep(Duration::from_millis(20));
            stream.write_all(some)
        })
    };
    assert_eq!(failing(drop_by_drop), silent);
}

#[test]
fn a_server_that_only_breaks_off_is_given_up() {
    assert_eq!(failing(|_, _| Ok(())), ("ends without a proper answer".into(), ALL_TRIES));
    let after_the_head =
        |request: &Request, stream: &mut TcpStream| stream.write_all(request.head().as_bytes());
    assert_eq!(failing(after_the_head), ("stops in the middle".into(), ALL_TRIES));
}

#[test]
fn a_server_that_has_no_time_now_is_asked_again() {
    let shop = Shop::new(|request, stream| match request.before {
        0 | 3 => stream.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\n\r\n"),
        1 | 4 => stream.write_all(b"HTTP/1.1 429 Too many\r\nContent-Length: 0\r\n\r\n"),
        _ => request.answer(stream),
    });
    shop.fetch().unwrap();
    shop.assert_there(&NAMES);
    let busy = |_: &Request, stream: &mut TcpStream| {
        stream.write_all(b"HTTP/1.1 500 No\r\nContent-Length: 0\r\n\r\n")
    };
    assert_eq!(failing(busy), ("answers 500".into(), ALL_TRIES));
}

#[test]
fn an_answer_that_is_of_no_use_is_the_last_one() {
    let saying =
        |answer: &'static str| move |_: &Request, stream: &mut TcpStream| stream.write_all(answer.as_bytes());
    let end = |why: &str| (why.to_string(), 1);
    assert_eq!(failing(saying("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n")), end("answers 404"));
    let whole = |request: &Request, stream: &mut TcpStream| {
        write!(stream, "HTTP/1.1 200 Yes\r\nContent-Length: {}\r\n\r\n", request.archive.len())?;
        stream.write_all(&request.archive)
    };
    assert_eq!(failing(whole), end("sends only whole files"));
    let another = "sends another part than it was asked for";
    assert_eq!(failing(saying("HTTP/1.1 206 Part\r\nContent-Length: 3\r\n\r\nabc")), end(another));
    let shifted = |request: &Request, stream: &mut TcpStream| {
        let Request { first, last, archive, .. } = request;
        Request { path: String::new(), first: first + 1, last: last + 1, before: 0, archive: archive.clone() }
            .answer(stream)
    };
    assert_eq!(failing(shifted), end(another));
    let less = |request: &Request, stream: &mut TcpStream| {
        let Request { first, last, archive, .. } = request;
        Request { path: String::new(), first: *first, last: last - 9, before: 0, archive: archive.clone() }
            .answer(stream)
    };
    assert_eq!(failing(less), end(another));
    assert_eq!(
        failing(saying("HTTP/1.1 302 There\r\nContent-Length: 0\r\n\r\n")),
        end("sends on to nowhere")
    );
    let round = "HTTP/1.1 302 There\r\nLocation: /second.zip\r\nContent-Length: 0\r\n\r\n";
    assert_eq!(failing(saying(round)), ("sends on and on".into(), 6));
}

#[test]
fn a_server_can_send_on_and_every_try_begins_with_the_first_address() {
    let shop = Shop::new(|request, stream| {
        if request.path == "/second.zip" {
            let to = "/store/second.zip?for=a%20b&until=9";
            return write!(stream, "HTTP/1.1 302 There\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n");
        }
        stream.write_all(request.head().as_bytes())?;
        stream.write_all(request.wanted().chunks(20_000).next().unwrap())
    });
    let parts = shop.parts();
    job(&parts[2..]).fetch(shop.folder.path(), &|_, _| {}, &AtomicBool::new(false)).unwrap();
    shop.assert_there(&[OTHER]);
    let (at, asked) = (shop.good(OTHER).at, shop.server.asked());
    let asked: Vec<_> = asked.iter().map(|(path, first, _)| (path.as_str(), first - at)).collect();
    let stored = "/store/second.zip?for=a%20b&until=9";
    assert_eq!(asked, [("/second.zip", 0), (stored, 0), ("/second.zip", 20_000), (stored, 20_000)]);
}

#[test]
fn nobody_is_asked_without_encryption() {
    let shop = Shop::new(Request::answer);
    let (parts, pause) = (shop.parts(), Duration::from_millis(5));
    let why = |job: Job| job.fetch(shop.folder.path(), &|_, _| {}, &AtomicBool::new(false)).unwrap_err();
    let refused = "other.dll: 127.0.0.1 may not be asked without encryption";
    assert_eq!(why(Job { parts: &parts[2..], pause, ..REAL }), refused);
    // Windows does not do it either.
    let denied = why(Job { parts: &parts[2..], pause, allowed: |_| true, ..REAL });
    assert_eq!(denied, "other.dll: the way to 127.0.0.1 fails with error 5");
    // Nor is a server believed that has none.
    let secure = parts[2].archive.replace("http:", "https:");
    let without = why(Job { parts: &[Part { archive: &secure, ..parts[2] }], pause, ..REAL });
    assert_eq!(without, "other.dll: 127.0.0.1 has no encryption that Windows trusts");
    assert_eq!(shop.server.asked(), []);

    let away = Shop::new(|_, stream| {
        let to = "http://localhost/second.zip?signature=secret";
        write!(stream, "HTTP/1.1 302 There\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n")
    });
    let why = job(&away.parts()[2..]).fetch(away.folder.path(), &|_, _| {}, &AtomicBool::new(false));
    assert_eq!(why, Err("other.dll: localhost may not be asked without encryption".into()));
}

#[test]
fn what_is_not_the_right_thing_never_gets_a_name() {
    let shop = Shop::new(Request::answer);
    let (right, something) = (shop.parts()[2], hash(b"something"));
    for wrong in [
        Part { sha256: &something, ..right },
        Part { bytes: right.bytes - 1, ..right },
        Part { bytes: right.bytes + 1, ..right },
        Part { packed: right.packed - 1, ..right },
        Part { at: right.at - 1, ..right },
    ] {
        let why = job(&[wrong]).fetch(shop.folder.path(), &|_, _| {}, &AtomicBool::new(false));
        assert_eq!(why, Err("other.dll: this is not the file it should be".into()));
        assert_eq!(shop.folder.names(), [""; 0]);
    }
}

#[test]
fn one_archive_that_is_gone_does_not_keep_the_other_one_from_arriving() {
    let back = Arc::new(AtomicBool::new(false));
    let here = back.clone();
    let of_second = ["1.dll", "2.dll", "3.dll", "4.dll", "5.dll"];
    let mut goods = of_second.map(|name| (name, 1, 9_000)).to_vec();
    goods.insert(0, (BIG, 0, 600_000));
    goods.push((SMALL, 0, 50_000));
    let shop = Shop::with(&goods, move |request, stream| match request.path.as_str() {
        _ if here.load(Ordering::Relaxed) => request.answer(stream),
        "/first.zip" => stream.write_all(b"HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n"),
        _ => {
            std::thread::sleep(Duration::from_millis(500));
            request.answer(stream)
        }
    });
    assert_eq!(shop.fetch(), Err("big.dll: 127.0.0.1 answers 404".into()));
    shop.assert_there(&of_second);
    assert_eq!(shop.asked_for(SMALL), [], "that archive is gone as well");
    back.store(true, Ordering::Relaxed);
    shop.fetch().unwrap();
    shop.assert_there(&[BIG, SMALL, "1.dll", "2.dll", "3.dll", "4.dll", "5.dll"]);
    assert_eq!(shop.server.asked().len(), 1 + of_second.len() + 2);
}

#[test]
fn several_libraries_arrive_at_the_same_time() {
    let all_three = Barrier::new(3);
    let shop = Shop::new(move |request, stream| {
        all_three.wait();
        request.answer(stream)
    });
    shop.fetch().unwrap();
    assert_eq!(shop.server.asked().len(), 3);
}

#[test]
fn a_line_may_break_as_often_as_it_likes_when_it_brings_something() {
    let shop = Shop::with(&[(BIG, 0, 9_000_000)], |request, stream| {
        stream.write_all(request.head().as_bytes())?;
        stream.write_all(request.wanted().chunks(1_100_000).next().unwrap())
    });
    shop.fetch().unwrap();
    shop.assert_there(&[BIG]);
    assert!(shop.server.asked().len() > ALL_TRIES);
}

#[test]
fn two_programs_at_once_fetch_everything_once() {
    let shop = Shop::new(|request, stream| {
        std::thread::sleep(Duration::from_millis(200));
        request.answer(stream)
    });
    std::thread::scope(|scope| {
        let both = [scope.spawn(|| shop.fetch()), scope.spawn(|| shop.fetch())];
        assert_eq!(both.map(|one| one.join().unwrap()), [Ok(()), Ok(())]);
    });
    shop.assert_there(&NAMES);
    assert_eq!(shop.server.asked().len(), 3);
    assert_eq!(shop.folder.names(), NAMES);
}

#[test]
fn while_another_program_fetches_this_one_tells_how_far_that_is() {
    let shop = Shop::new(Request::answer);
    let (parts, folder) = (shop.parts(), shop.folder.path());
    let (job, stop, told) = (job(&parts), AtomicBool::new(false), AtomicU64::new(u64::MAX));
    let another = take_turn(folder).unwrap();
    assert!(job.remove(folder).is_err());
    let wait_for = |bytes| {
        let begun = Instant::now();
        while told.load(Ordering::Relaxed) != bytes {
            assert!(begun.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let fetch = || job.fetch(folder, &|done, _| told.store(done, Ordering::Relaxed), &stop);
    std::thread::scope(|scope| {
        let waiting = scope.spawn(fetch);
        wait_for(0);
        shop.folder.file("big.dll.part", &shop.good(BIG).piece[..1234]);
        wait_for(1234);
        stop.store(true, Ordering::Relaxed);
        assert_eq!(waiting.join().unwrap(), Err("stopped".into()));

        // That program ends before it is done.
        stop.store(false, Ordering::Relaxed);
        told.store(0, Ordering::Relaxed);
        let waiting = scope.spawn(fetch);
        wait_for(1234);
        assert_eq!(shop.server.asked(), []);
        drop(another);
        assert_eq!(waiting.join().unwrap(), Ok(()));
    });
    shop.assert_there(&NAMES);
    assert_eq!(shop.asked_for(BIG), [(1234, shop.good(BIG).piece.len())]);
}

#[test]
fn without_room_nobody_is_asked() {
    let shop = Shop::new(Request::answer);
    let parts = [Part { bytes: 1 << 50, ..shop.parts()[2] }];
    let why = job(&parts).fetch(shop.folder.path(), &|_, _| {}, &AtomicBool::new(false)).unwrap_err();
    assert!(why.starts_with("1073741889 MB are needed on the disk, and "), "{why}");
    assert_eq!((shop.server.asked().len(), shop.folder.names().len()), (0, 0));
}

#[test]
fn removing_takes_only_what_was_fetched() {
    let shop = Shop::new(Request::answer);
    let (parts, folder) = (shop.parts(), shop.folder.path().join("libraries"));
    let job = job(&parts);
    let fetch = || job.fetch(&folder, &|_, _| {}, &AtomicBool::new(false)).unwrap();
    job.remove(&folder).unwrap();
    fetch();
    shop.folder.file("libraries/big.dll.part", "from a try");
    shop.folder.file("libraries/small.dll.new", "from a crash");
    job.remove(&folder).unwrap();
    assert!(!folder.exists());

    fetch();
    let notes = shop.folder.file("libraries/notes.txt", "of somebody");
    job.remove(&folder).unwrap();
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    assert_eq!(std::fs::read(notes).unwrap(), b"of somebody");
}

#[test]
fn as_long_as_somebody_uses_one_library_all_of_them_stay() {
    let shop = Shop::new(Request::answer);
    let (parts, folder) = (shop.parts(), shop.folder.path());
    let job = job(&parts);
    let last = folder.join(OTHER);
    let check = |how: &str, end: &dyn Fn()| {
        assert!(job.remove(folder).is_err(), "{how}");
        assert_eq!(shop.folder.names(), ["big.dll", "big.dll.part", "other.dll", "small.dll"], "{how}");
        end();
        job.remove(folder).unwrap();
        assert!(!folder.exists(), "{how}");
    };
    // The last one is a library that Windows can load.
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    let fill = || {
        shop.fetch().unwrap();
        shop.folder.file("big.dll.part", "from a try");
        std::fs::copy(system.join("version.dll"), &last).unwrap();
    };

    fill();
    let library =
        unsafe { LoadLibraryExW(&HSTRING::from(&*last), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.unwrap();
    check("loaded", &|| unsafe { FreeLibrary(library) }.unwrap());

    fill();
    let copying = RefCell::new(Some(File::options().read(true).share_mode(1).open(&last).unwrap()));
    check("being copied", &|| drop(copying.take()));

    // The file is closed, and still somebody reads it.
    fill();
    let file = File::open(&last).unwrap();
    let mapped = unsafe {
        let mapping =
            CreateFileMappingW(HANDLE(file.as_raw_handle()), None, PAGE_READONLY, 0, 0, None).unwrap();
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        CloseHandle(mapping).unwrap();
        view
    };
    drop(file);
    check("mapped", &|| unsafe { UnmapViewOfFile(mapped) }.unwrap());
}

#[test]
fn the_table_has_the_files_that_the_player_was_made_with() {
    let list = std::fs::read_to_string(repository().join("tools").join("fetch.py")).unwrap();
    let library = |line: &'_ str| {
        let (path, hash) = line.trim().strip_prefix('\'')?.split_once("': (NVIDIA, '")?;
        let (name, hash) = (path.rsplit('/').next()?, hash.split('\'').next()?);
        name.ends_with(".dll").then(|| (name.to_string(), hash.to_string()))
    };
    let mut known: Vec<_> = list.lines().filter_map(library).collect();
    let mut table: Vec<_> = PARTS.iter().map(|part| (part.name.into(), part.sha256.into())).collect();
    known.sort();
    table.sort();
    assert_eq!(table, known, "run tools/parts_table.py");
    assert!(PARTS.iter().all(|part| Address::parse(part.archive).is_some_and(|place| place.secure)));
}

/// Worth 622 MB only when the table or the transport has changed:
/// `cargo test --lib real_libraries -- --ignored --nocapture`
#[test]
#[ignore = "fetches 622 MB from NVIDIA"]
fn the_real_libraries_arrive_also_in_two_halves() {
    // Always the same, so that what a failed run has fetched is there for the next one.
    let folder = std::env::temp_dir().join("koma-kit-real-libraries");
    let (known, stop) = (repository().join("dist").join("nvidia"), AtomicBool::new(false));
    let (begun, second, stopped) = (Instant::now(), RefCell::new(0), RefCell::new(None));
    let tell = |done: u64, all: u64| {
        let now = begun.elapsed().as_secs();
        if second.replace(now) != now || done == all {
            println!(
                "{:5.1} s {:4} of {} MB",
                begun.elapsed().as_secs_f64(),
                done / 1_000_000,
                all / 1_000_000
            );
        }
        if done > all / 2 {
            stop.store(true, Ordering::Relaxed);
            stopped.borrow_mut().get_or_insert_with(Instant::now);
        }
    };
    assert_eq!(fetch(&folder, tell, &stop), Err("stopped".into()));
    let ended = stopped.borrow().unwrap().elapsed();
    println!("stopped after {ended:?}, {} bytes are missing", missing_bytes(&folder));
    assert!(ended < Duration::from_secs(1) && !are_there(&folder));
    assert!(missing_bytes(&folder) < REAL.all_bytes() / 2);

    fetch(&folder, tell, &AtomicBool::new(false)).unwrap();
    println!("there after {:?}", begun.elapsed());
    assert!(are_there(&folder));
    let checking = Instant::now();
    fetch(&folder, |_, _| {}, &AtomicBool::new(false)).unwrap();
    println!("checked in {:?}", checking.elapsed());
    for part in &PARTS {
        let (new, known) = (folder.join(part.name), known.join(part.name));
        assert!(std::fs::read(new).unwrap() == std::fs::read(known).unwrap(), "{}", part.name);
        println!("{} is the one of the player", part.name);
    }
    remove(&folder).unwrap();
    assert!(!folder.exists());
}

fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}
