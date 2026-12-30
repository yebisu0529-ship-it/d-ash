// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The program: feeds window input, core states, and time into the interface and carries out what it asks
//! for. Everything here runs on the window's thread; slow work goes to [`crate::workers`].

mod effects;
mod files;
mod films;
pub mod glue;
mod mail;
mod parts;
mod script;
#[cfg(test)]
mod tests;

use crate::cli::{Orders, Pretence};
use crate::core::demo::{DemoCore, DemoFile};
use crate::core::link::{CoreLink, Taken};
use crate::core::real::RealCore;
use crate::core::{Core, NoCore, Source, TrackKind};
use crate::draw::text::Type;
use crate::export::Export;
use crate::log;
use crate::overlay::Overlay;
use crate::place::Place;
use crate::rehearse::Script;
use crate::saver::Saver;
use crate::settings::{Settings, WindowPlace};
use crate::settings_window::SettingsWindow;
use crate::sound::Sound;
use crate::time::{self, MS, SECOND};
use crate::ui::actions::Command;
use crate::ui::choices::{Choices, Setting};
use crate::ui::menu::Menu;
use crate::ui::pages::PagesEvent;
use crate::ui::scene::{Point, Size};
use crate::ui::{Event, Ui, view};
use crate::window::{self, Input, Window};
use crate::workers::{Inbox, LengthWorker, Mail, PreviewWorker, Requests, Wish, abilities, spawn};
use crate::{popup, program};
use koma_kit::media_controls::Controls;
use koma_kit::single;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, EXECUTION_STATE, SetThreadExecutionState,
};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

/// A test window is small and lies behind the others.
const TEST_PLACE: WindowPlace =
    WindowPlace { x: 40, y: 40, width: 976, height: 579, dpi: 96, maximized: false };
/// Time for everything that has to happen between the last sight of the window and the end of the program. While
/// other programs keep the graphics cards busy, the core alone can need several seconds to stop.
const LONGEST_END: Duration = Duration::from_secs(20);
/// Positions survive a crash or a power cut up to this age.
const SAVE_EVERY: i64 = 30 * SECOND;
/// Mouse movement at 1000 Hz must not redraw 1000 times a second.
const DRAW_EVERY: i64 = 4 * MS;
/// The same media key can come from the window and from Windows' own media controls.
const SAME_KEY: i64 = 400 * MS;

struct App {
    window: Window,
    ui: Ui,
    text: Rc<Type>,
    overlay: Overlay,
    settings_window: Option<SettingsWindow>,
    /// A menu that opens as soon as nobody holds the player any more. `true` for one in the settings window.
    menu: Option<(Menu, bool)>,
    menu_is_open: bool,
    /// Every thread that shows a dialog of Windows has a copy.
    dialogs: Arc<()>,
    core: CoreLink,
    /// A simulated core instead of the real one.
    demo: bool,
    /// What this PC shall look like.
    pretend: Option<Pretence>,
    /// A core is still loading that nobody wants any more.
    one_too_many: bool,
    parts: parts::Parts,
    sound: Arc<Sound>,
    inbox: Arc<Inbox>,
    previews: PreviewWorker,
    controls: Option<Controls>,
    /// What Windows' media controls show, so that they are only told what is new.
    controls_show: Option<mail::Showing>,
    /// The last media key and which way it came.
    last_media_key: Option<(Command, i64, bool)>,
    /// While it is there, later calls of KOMA leave their files here.
    listener: Option<single::Listener>,

    settings: Settings,
    saver: Saver,
    saved_at: i64,
    /// The edition of the list that the saver has.
    kept_list: Option<u64>,

    /// Counts the films, so that late answers about an earlier one are recognized.
    film_number: u32,
    /// Where the open film was asked to start.
    start_ns: i64,
    /// What the core was asked to open. Behind an address of a page is another one with the film.
    source: Option<Source>,
    /// How often the core had asked for a sound device before that.
    asked_before: u32,
    /// The film is open, and its size, duration, and tracks are known.
    film_ready: bool,
    /// Files whose tracks belong to the open film, and whether the viewer has added them.
    joined: Vec<(TrackKind, PathBuf, bool)>,
    /// Which file the tracks from this id on are from.
    origins: Vec<(i32, PathBuf)>,
    /// How often the core has been told to open something, also the same film once more.
    opening: Arc<AtomicU32>,
    /// Set to give up looking for the film behind an address.
    resolving: Option<Arc<AtomicBool>>,
    requests: Requests,
    /// The film from which the last request goes through the folder, and how many files further.
    way: Option<(PathBuf, i32)>,
    /// Files that other programs hand over one by one, and how long more of them belong together.
    batch: Option<films::Batch>,
    /// The film is at its end, and the program with it.
    quits: bool,
    /// Full screen goes to this monitor, whatever the settings say.
    monitor: Option<usize>,
    /// Nothing was open before the present film.
    first_film: bool,
    /// How the film behind an address shall begin when it is found.
    resolved_paused: bool,
    length_worker: LengthWorker,
    /// How long files are, by [`Place::key`], also those whose length Windows does not know.
    lengths: HashMap<String, Option<i64>>,
    /// The members of the list whose lengths were looked for last.
    measured: u64,

    /// The program that writes films into files.
    exporter: PathBuf,
    export: Exporting,
    /// The last file that was exported.
    exported: Option<PathBuf>,

    /// The window has a size somebody chose, by hand or by opening a film.
    sized: bool,
    pixels: (i32, i32),
    drawn_at: i64,
    /// Something may have changed since the last drawing.
    undrawn: bool,
    awake: EXECUTION_STATE,
    script: Option<Script>,
    closing: bool,
    wakes: u64,
}

/// One export at a time.
enum Exporting {
    No,
    /// The viewer is being asked for a name, or the program is starting.
    Beginning,
    Running {
        export: Export,
    },
}

pub fn knows_app_command(command: u32) -> bool {
    glue::app_command(command).is_some()
}

/// Which window plays what this program was started with.
enum Player {
    /// One that is open already.
    Another,
    /// A new one. With the listener it also takes what later calls of KOMA bring.
    New(Option<single::Listener>),
}

/// The viewer wants one window for everything, unless the settings or the orders say something else. Explorer starts one
/// program for each file, all at the same moment, so this is settled before there is a window.
fn choose_player(
    name: &str,
    orders: &Orders,
    settings: &Settings,
    words: &[String],
    inbox: &Arc<Inbox>,
) -> Player {
    if orders.wants_own_window() {
        return Player::New(None);
    }
    let leaves = orders.add || !settings.choices.is(Setting::NewWindow);
    // The other one can be closing just now. Then this one takes its place.
    for _ in 0..2 {
        let inbox = inbox.clone();
        let heard = move |words| inbox.post(Mail::HandedOver { words, at: time::now() });
        match single::listen(name, heard) {
            Ok(None) if leaves => {
                let folder = std::env::current_dir().unwrap_or_default();
                if single::tell(name, &crate::cli::handed_over(words, &folder)) {
                    return Player::Another;
                }
            }
            Ok(listener) => return Player::New(listener),
            Err(e) => {
                log::warn(&format!("other calls open windows of their own: {e}"));
                break;
            }
        }
    }
    Player::New(None)
}

/// `words` are the orders as they were written.
pub fn run(orders: Orders, words: &[String]) -> std::result::Result<(), String> {
    let begun = time::now();
    let script = orders.script.as_deref().map(Script::parse).transpose()?;
    let testing = script.is_some();
    let owners = || program::memory().join("settings.txt");
    let settings_file = orders.settings.clone().or_else(|| (!testing).then(owners));
    let settings = settings_file.as_deref().map_or_else(Settings::default, Settings::load);
    let inbox = Arc::new(Inbox::default());
    match choose_player(program::NAME, &orders, &settings, words, &inbox) {
        Player::Another => Ok(()),
        Player::New(listener) => {
            let begin = Begin { orders, begun, script, inbox, listener };
            show(begin, settings, settings_file).map_err(|e| e.to_string())
        }
    }
}

/// What a player starts with.
struct Begin {
    orders: Orders,
    begun: i64,
    script: Option<Script>,
    inbox: Arc<Inbox>,
    listener: Option<single::Listener>,
}

fn show(begin: Begin, mut settings: Settings, settings_file: Option<PathBuf>) -> Result<()> {
    let Begin { orders, begun, script, inbox, listener } = begin;
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    if script.is_some() {
        settings.window = Some(TEST_PLACE);
    }
    popup::prefer_dark();
    let mut window = Window::create(settings.window)?;
    if script.is_some() {
        window.show_in_background();
    } else if orders.minimized {
        window.minimize();
    } else {
        window.show(settings.window.is_some_and(|place| place.maximized));
    }
    log::info(&format!("window visible after {} ms", (time::now() - begun) / MS));

    let trial = Trial { demo: orders.demo, pretend: orders.pretend, script };
    let mut app = App::new(window, inbox, settings, settings_file, trial)?;
    app.listener = listener;
    app.follow(orders, begun);
    let app = Rc::new(RefCell::new(app));
    let for_messages = app.clone();
    // Messages can arrive in the middle of this work, for example when it resizes the window. They are
    // queued, and the work that is already running takes them up.
    window::set_work(move || {
        if let Ok(mut app) = for_messages.try_borrow_mut() {
            app.work();
        }
    });
    let timer = unsafe {
        CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)?
    };
    loop {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    window::clear_work();
                    return Ok(());
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        app.borrow_mut().work();
        open_menu(&app);
        let deadline = app.borrow().deadline();
        wait(timer, deadline);
    }
}

/// Open the menu that somebody has asked for. Windows keeps the thread until it is closed, and the player works on
/// between its messages, so nobody may hold it here.
fn open_menu(app: &RefCell<App>) {
    let Some((menu, hwnd, scale)) = app.borrow_mut().menu_to_open() else { return };
    let chosen = popup::choose(hwnd, &menu, scale);
    let mut app = app.borrow_mut();
    app.menu_is_open = false;
    // What was asked for meanwhile is out of date.
    app.menu = None;
    if let Some(command) = chosen {
        app.tell(Event::Command(command));
    }
}

/// Sleep until a message arrives or the time has come.
fn wait(timer: HANDLE, deadline: i64) {
    let left = (deadline - time::now()).max(0);
    // Negative means relative, in units of 100 ns.
    let due = -(left / 100).max(1);
    unsafe {
        let _ = SetWaitableTimer(timer, &due, 0, None, None, false);
        MsgWaitForMultipleObjectsEx(Some(&[timer]), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
}

/// When the program has to draw again by itself. A minimized window draws nothing, so nothing there is due, not
/// even the end of a fade that has begun before. Two drawings are at least [`DRAW_EVERY`] apart.
fn next_drawing(minimized: bool, undrawn: bool, drawn_at: i64, changes: [Option<i64>; 2]) -> Option<i64> {
    let soonest = drawn_at + DRAW_EVERY;
    if minimized {
        None
    } else if undrawn {
        Some(soonest)
    } else {
        changes.into_iter().flatten().min().map(|change| change.max(soonest))
    }
}

/// What is not real while somebody tries the program out.
#[derive(Default)]
struct Trial {
    /// A simulated core.
    demo: bool,
    pretend: Option<Pretence>,
    /// Steps that run by themselves, in a window that nobody has to see or hear.
    script: Option<Script>,
}

impl App {
    fn new(
        window: Window,
        inbox: Arc<Inbox>,
        settings: Settings,
        settings_file: Option<PathBuf>,
        trial: Trial,
    ) -> Result<App> {
        let Trial { demo, pretend, script } = trial;
        let hwnd = window.hwnd;
        inbox.belongs_to(hwnd);
        let (for_sound, for_saver) = (inbox.clone(), inbox.clone());
        let device_back = move |back| for_sound.post(Mail::SoundBack(back));
        // Whatever a script does to the volume, it must not be heard.
        let sound = if script.is_some() { Sound::silent(device_back) } else { Sound::new(device_back) }?;
        let text = Rc::new(Type::new()?);
        let double_click = unsafe { GetDoubleClickTime() } as i64 * MS;
        let choices: Choices = settings.choices.clone();
        let tell = move |saved| for_saver.post(Mail::Remembered(Box::new(saved)));
        let mut app = App {
            ui: Ui::new(time::now(), text.clone(), window::key_sign, choices, double_click),
            overlay: Overlay::new(hwnd, text.clone()),
            settings_window: None,
            menu: None,
            menu_is_open: false,
            dialogs: Arc::default(),
            text,
            core: CoreLink::new(),
            demo,
            pretend,
            one_too_many: false,
            parts: parts::Parts::new(pretend, demo, settings_file.as_deref()),
            sound: Arc::new(sound),
            previews: PreviewWorker::new(inbox.clone()),
            length_worker: LengthWorker::new(inbox.clone()),
            controls: None,
            controls_show: None,
            last_media_key: None,
            listener: None,
            inbox,
            sized: settings.window.is_some(),
            saver: Saver::new(settings_file, settings.clone(), tell),
            settings,
            saved_at: time::now(),
            kept_list: None,
            film_number: 0,
            start_ns: 0,
            source: None,
            asked_before: 0,
            film_ready: false,
            joined: Vec::new(),
            origins: Vec::new(),
            opening: Arc::default(),
            resolving: None,
            requests: Requests::default(),
            way: None,
            batch: None,
            quits: false,
            monitor: None,
            first_film: true,
            resolved_paused: false,
            lengths: HashMap::new(),
            measured: 0,
            exporter: program::part("koma_export.exe"),
            export: Exporting::No,
            exported: None,
            pixels: (0, 0),
            drawn_at: 0,
            undrawn: false,
            awake: ES_CONTINUOUS,
            script,
            closing: false,
            wakes: 0,
            window,
        };
        app.resized();
        app.finish_removal();
        app.load_core();
        for effect in app.ui.greet_sound() {
            app.perform(effect);
        }
        app.show_memories();
        app.look_around();
        Ok(app)
    }

    /// Nothing outside the player may be changed: a script runs while somebody works.
    fn testing(&self) -> bool {
        self.script.is_some()
    }

    /// Find out what this PC can do and what is left of the last session. The window does not wait for it.
    fn look_around(&mut self) {
        let inbox = self.inbox.clone();
        let list = self.last_list();
        spawn("koma look around", move || {
            if let Some(list) = list.filter(|list| list.is_file()) {
                inbox.post(Mail::LastList(crate::workers::count_list(&list)));
            }
            inbox.post(Mail::Abilities(abilities()));
            inbox.post(Mail::Devices(glue::sound_devices()));
        });
        self.use_media_keys(self.ui.choices().is(Setting::MediaKeys));
    }

    fn load_core(&mut self) {
        self.expect_core();
        self.start_core();
    }

    /// Tell the next core everything it has to know. Commands wait for it in the link.
    fn expect_core(&mut self) {
        self.core = CoreLink::new();
        for effect in self.ui.greet_core() {
            self.perform(effect);
        }
        self.tell_size();
    }

    fn start_core(&mut self) {
        let (inbox, sound, demo) = (self.inbox.clone(), self.sound.clone(), self.demo);
        if let Some(Pretence::Lacks(lack)) = self.pretend {
            return inbox.post(Mail::Core(Err(NoCore::Lacks(lack))));
        }
        let (runtime, with_parts) = (self.parts.usable(), self.parts.are_there());
        let hwnd = self.window.hwnd.0 as isize;
        spawn("koma loader", move || {
            let hwnd = HWND(hwnd as *mut _);
            let started = Instant::now();
            let core: std::result::Result<Arc<dyn Core>, NoCore> = if demo {
                Ok(DemoCore::start(inbox.clone(), hwnd, DemoFile { with_parts, ..DemoFile::default() }))
            } else {
                let core = RealCore::load(&runtime, hwnd, inbox.clone(), sound);
                core.map(|core| Arc::new(core) as Arc<dyn Core>)
            };
            log::info(&format!("core ready after {} ms", started.elapsed().as_millis()));
            inbox.post(Mail::Core(core));
        });
    }

    /// Take up everything that has happened, then draw.
    fn work(&mut self) {
        self.wakes += 1;
        // While nothing is on screen the last look at the core can be half a minute old, and a key that
        // seeks counts from the present position.
        self.look_at_core();
        loop {
            let mut idle = true;
            while let Some(input) = window::next_input() {
                self.input(input);
                idle = false;
            }
            for mail in self.inbox.take() {
                self.mail(mail);
                idle = false;
            }
            if idle {
                break;
            }
        }
        if self.closing {
            return;
        }
        self.run_script();
        // Keys and clicks go to an open menu or dialog then, and nobody here hears of them.
        let is_elsewhere = self.menu_is_open || Arc::strong_count(&self.dialogs) > 1;
        if is_elsewhere && self.ui.counts_down() {
            self.tell(Event::Touched);
        }
        self.tell(Event::Tick);
        self.look_at_core();
        self.sync_with_windows();
        self.save_now_and_then();
        if self.quits {
            return self.close();
        }

        let now = time::now();
        self.undrawn = now - self.drawn_at < DRAW_EVERY;
        if !self.undrawn {
            self.drawn_at = now;
            if !self.window.minimized() {
                self.overlay.show(&view::scene(&self.ui), self.scale(), now);
            }
            if let Some(settings) = &mut self.settings_window {
                settings.show(&view::pages::scene(&self.ui), now);
            }
        }
    }

    fn deadline(&self) -> i64 {
        let now = time::now();
        if self.closing {
            return now + SECOND;
        }
        let changes = [self.ui.next_change(), self.overlay.next_change(now)];
        let drawing = next_drawing(self.window.minimized(), self.undrawn, self.drawn_at, changes);
        let step = self.script.as_ref().and_then(Script::next_step);
        let times = [Some(self.saved_at + SAVE_EVERY), drawing, step, self.ui.next_deed()];
        times.into_iter().flatten().min().unwrap_or(now + SECOND)
    }

    fn scale(&self) -> f32 {
        self.window.dpi() as f32 / 96.0
    }

    /// Hand an event to the interface and do what it asks for.
    fn tell(&mut self, event: Event) {
        for effect in self.ui.handle(time::now(), event) {
            self.perform(effect);
        }
    }

    // Input.

    fn input(&mut self, input: Input) {
        if self.closing {
            return;
        }
        let scale = self.scale();
        let point = |x: i32, y: i32| Point::new(x as f32 / scale, y as f32 / scale);
        match input {
            Input::Resized => self.resized(),
            Input::Moved => {
                self.window.check_monitor();
                self.overlay.check_monitor();
                if let Some(settings) = &mut self.settings_window {
                    settings.check_monitor();
                }
            }
            Input::FrontChanged => self.window.front_changed(),
            Input::PointerMoved(x, y) => self.tell(Event::PointerMoved(point(x, y))),
            Input::PointerLeft => self.tell(Event::PointerLeft),
            Input::Pressed(x, y, held) => self.tell(Event::Pressed(point(x, y), held)),
            Input::Released(x, y) => self.tell(Event::Released(point(x, y))),
            Input::RightClicked(x, y) => self.tell(Event::RightClicked(point(x, y))),
            Input::SideClicked(offset) => self.tell(Event::Button(Command::Neighbour(offset))),
            Input::Touched => self.tell(Event::Touched),
            Input::CaptureLost => self.tell(Event::CaptureLost),
            Input::Wheel(notches, held) => self.tell(Event::Wheel(notches, held)),
            Input::KeyDown { chord, repeat } => self.tell(Event::Key { chord, repeat }),
            Input::KeyUp(key) => self.tell(Event::KeyUp(key)),
            Input::Typed(c) => self.tell(Event::Typed(c)),
            Input::AppCommand(command) => {
                if let Some(command) = glue::app_command(command) {
                    self.media_command(command, false);
                }
            }
            Input::FocusLost => self.tell(Event::FocusLost),
            Input::Dropped(paths, (x, y)) => {
                // Reading what it is can take a while.
                self.tell(Event::Touched);
                let how = self.ui.drop_target(point(x, y));
                self.look_through(paths.into_iter().map(Place::File).collect(), how);
            }
            Input::Close => self.close(),
            Input::InSettings(input) => self.settings_input(*input),
        }
    }

    fn settings_input(&mut self, input: Input) {
        let Some(settings) = &self.settings_window else { return };
        let (scale, (w, h)) = (settings.scale(), settings.client());
        let point = |x: i32, y: i32| Point::new(x as f32 / scale, y as f32 / scale);
        let event = match input {
            Input::Resized => {
                PagesEvent::Resize { size: Size { w: w as f32 / scale, h: h as f32 / scale }, scale }
            }
            Input::PointerMoved(x, y) => PagesEvent::PointerMoved(point(x, y)),
            Input::PointerLeft => PagesEvent::PointerLeft,
            Input::Pressed(x, y, _) => PagesEvent::Pressed(point(x, y)),
            Input::Wheel(notches, _) => PagesEvent::Wheel(notches),
            Input::KeyDown { chord, repeat } => PagesEvent::Key { chord, repeat },
            Input::KeyUp(key) => return self.tell(Event::KeyUp(key)),
            Input::RightClicked(..) | Input::Touched => return self.tell(Event::Touched),
            Input::Close => PagesEvent::Closed,
            _ => return,
        };
        self.tell(Event::Pages(event));
    }

    fn resized(&mut self) {
        let (w, h) = self.window.client();
        if self.window.minimized() || w == 0 || h == 0 {
            return;
        }
        // The core answers at once where the picture is in the new window, so it has to hear of it first.
        if self.pixels != (w, h) {
            self.pixels = (w, h);
            self.tell_size();
        }
        let scale = self.scale();
        self.tell(Event::Resize { size: Size { w: w as f32 / scale, h: h as f32 / scale }, scale });
    }

    fn tell_size(&mut self) {
        let (w, h) = self.pixels;
        self.core.send(move |core| core.resize(w as u32, h as u32));
    }

    /// Bring everything outside in line with what the interface wants now.
    fn sync_with_windows(&mut self) {
        self.window.set_pointer(self.ui.pointer_shape());
        self.window.set_on_top(self.ui.wants_on_top());
        self.keep_awake();
        self.show_controls();
        match (self.ui.shows_settings(), self.settings_window.is_some()) {
            (true, false) => self.open_settings(),
            (false, true) => self.settings_window = None,
            _ => {}
        }
    }

    fn open_settings(&mut self) {
        match SettingsWindow::open(&self.window, self.text.clone()) {
            Ok(settings) => {
                self.settings_window = Some(settings);
                self.settings_input(Input::Resized);
                let side =
                    crate::ui::pages::ICON * self.settings_window.as_ref().map_or(1.0, SettingsWindow::scale);
                if let Some(icon) = window::icon(side.round() as u32) {
                    self.tell(Event::Icon(Arc::new(icon)));
                }
                let fonts = self.text.japanese_families().unwrap_or_default();
                self.tell(Event::Fonts(fonts));
                self.ask_for_devices();
            }
            Err(e) => {
                log::error(&format!("the settings window did not open: {e}"));
                self.tell(Event::Pages(PagesEvent::Closed));
            }
        }
    }

    /// The menu that shall open now, and where. A script has nobody who could choose something, and a menu always
    /// comes in front of everything else.
    fn menu_to_open(&mut self) -> Option<(Menu, HWND, f32)> {
        let (menu, in_settings) = self.menu.take()?;
        if self.testing() {
            script::print_menu(&menu.entries, 0);
            return None;
        }
        self.ask_for_devices();
        self.menu_is_open = true;
        match self.settings_window.as_ref().filter(|_| in_settings) {
            Some(settings) => Some((menu, settings.hwnd, settings.scale())),
            None => Some((menu, self.window.hwnd, self.scale())),
        }
    }

    /// The monitor stays on while a video plays, and the PC also while there is only sound.
    fn keep_awake(&mut self) {
        let playing = self.film_ready && self.ui.playing() && !self.ui.has_problem();
        let needed = match (playing, self.ui.has_pictures()) {
            (false, _) => EXECUTION_STATE::default(),
            (true, true) => ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
            (true, false) => ES_SYSTEM_REQUIRED,
        };
        if self.awake != ES_CONTINUOUS | needed {
            self.awake = ES_CONTINUOUS | needed;
            unsafe { SetThreadExecutionState(self.awake) };
        }
    }

    // The end.

    /// The window disappears at once. What has to be finished then is finished on other threads.
    fn close(&mut self) {
        if std::mem::replace(&mut self.closing, true) {
            return;
        }
        self.save_settings();
        self.stop_resolving();
        self.stop_fetching();
        self.settings_window = None;
        self.controls = None;
        // Whoever comes from now on gets a window of its own.
        self.listener = None;
        let _ = unsafe { ShowWindow(self.window.hwnd, SW_HIDE) };
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        self.previews.ask(Wish::Stop);
        self.length_worker.ask(Vec::new());
        spawn("koma close guard", || {
            std::thread::sleep(LONGEST_END);
            log::error("the program did not come to its end in time");
            std::process::exit(1);
        });
        match self.core.take() {
            Taken::Core(core) => self.stop(Some(core)),
            // The loader may be about to make things for the window. Its core comes by mail and is stopped then.
            Taken::Later => {}
            Taken::Nothing => self.stop(None),
        }
    }

    /// Wait for the last version of the settings and for the core. The core can still need this thread to answer
    /// window messages, so it stops on another one. The window goes last.
    fn stop(&mut self, core: Option<Arc<dyn Core>>) {
        let (saving, inbox) = (self.saver.finish(), self.inbox.clone());
        spawn("koma close", move || {
            if let Some(saving) = saving {
                let _ = saving.join();
            }
            if let Some(core) = core {
                let stopping = Instant::now();
                parts::end_of(core);
                log::info(&format!("core stopped after {} ms", stopping.elapsed().as_millis()));
            }
            inbox.post(Mail::CoreGone);
        });
    }

    fn stop_resolving(&mut self) {
        if let Some(stop) = self.resolving.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }
}
