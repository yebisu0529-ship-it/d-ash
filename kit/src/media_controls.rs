// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The media keys of keyboards and headsets, and Windows' own media controls. They work while another window has the
//! focus, too.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
    SystemMediaTransportControls, SystemMediaTransportControlsButton,
    SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::core::{HSTRING, Ref, Result as WinResult};

/// Windows lets the position run on by itself. It wants to hear the real one about this often.
const REMINDER: Duration = Duration::from_secs(5);
/// A position that is further off was not reached by playing.
const JUMP_NS: i64 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Play,
    Pause,
    /// Only the window itself gets this one, with `WM_APPCOMMAND`. Windows' controls know what plays, and say
    /// [`Key::Play`] or [`Key::Pause`] for the same key.
    Toggle,
    Stop,
    Next,
    Previous,
    Forward,
    Back,
    /// To this position, in nanoseconds.
    Seek(i64),
}

/// What is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Now {
    pub title: String,
    /// Empty for a film.
    pub artist: String,
    pub playing: bool,
    pub position_ns: i64,
    /// 0 when it is not known.
    pub duration_ns: i64,
    /// Whether there is something to go to.
    pub next: bool,
    pub previous: bool,
}

/// The place of one window among the media controls. Can be used on any thread.
pub struct Controls {
    controls: SystemMediaTransportControls,
    buttons: i64,
    seeks: i64,
    shown: Mutex<Shown>,
}

#[derive(Default)]
struct Shown {
    told: Option<Told>,
    /// Windows gives the keys to this program, or may do so: not everything that was said has to have arrived.
    enabled: bool,
}

/// What Windows knows, and since when.
struct Told {
    now: Now,
    at: Instant,
}

impl Told {
    /// Whether Windows shows the right position without being told.
    fn position_fits(&self, now: &Now, at: Instant) -> bool {
        let passed = at.duration_since(self.at);
        let moved = if self.now.playing { passed.as_nanos() as i64 } else { 0 };
        let off = now.position_ns.saturating_sub(self.now.position_ns.saturating_add(moved));
        off.unsigned_abs() < JUMP_NS as u64
            && now.playing == self.now.playing
            && now.duration_ns == self.now.duration_ns
            && !(now.playing && passed >= REMINDER)
    }
}

impl Controls {
    /// `pressed` is called on threads of Windows. Nothing is shown and no key comes before [`Controls::show`].
    pub fn new(hwnd: HWND, pressed: impl Fn(Key) + Send + Sync + 'static) -> Result<Controls, String> {
        Controls::of_window(hwnd, Arc::new(pressed)).map_err(|e| format!("no media controls: {e}"))
    }

    fn of_window(hwnd: HWND, pressed: Arc<dyn Fn(Key) + Send + Sync>) -> WinResult<Controls> {
        // So that threads without COM can use it as well, from now on until the program ends.
        unsafe { CoIncrementMTAUsage()? };
        let windows =
            windows::core::factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls = unsafe { windows.GetForWindow(hwnd)? };
        controls.SetIsEnabled(false)?;
        let press = pressed.clone();
        let buttons = controls.ButtonPressed(&TypedEventHandler::new(
            move |_, event: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
                if let Some(key) = key(event.ok()?.Button()?) {
                    press(key);
                }
                Ok(())
            },
        ))?;
        let seeks = controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(
            move |_, event: Ref<PlaybackPositionChangeRequestedEventArgs>| {
                let position = event.ok()?.RequestedPlaybackPosition()?.Duration;
                pressed(Key::Seek(position.saturating_mul(100).max(0)));
                Ok(())
            },
        ))?;
        Ok(Controls { controls, buttons, seeks, shown: Mutex::default() })
    }

    /// What Windows shows, and `None` while nothing is open: then the keys belong to other programs. What Windows knows
    /// already is not said again, so this can be called whenever the position has moved.
    pub fn show(&self, now: Option<&Now>) {
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        let told = shown.told.take();
        // The film goes on without this, so there is nobody to complain to. What did not arrive is said again.
        if let Some(now) = now {
            shown.enabled = true;
            shown.told = self.tell(told, now).ok();
        } else if shown.enabled {
            shown.enabled = self.tell_nothing().is_err();
        }
    }

    fn tell(&self, told: Option<Told>, now: &Now) -> WinResult<Told> {
        let at = Instant::now();
        let known = told.as_ref().map(|told| &told.now);
        let controls = &self.controls;
        if known.is_none() {
            controls.SetIsPlayEnabled(true)?;
            controls.SetIsPauseEnabled(true)?;
            controls.SetIsStopEnabled(true)?;
            controls.SetIsFastForwardEnabled(true)?;
            controls.SetIsRewindEnabled(true)?;
            controls.SetIsEnabled(true)?;
        }
        if known.is_none_or(|known| (known.next, known.previous) != (now.next, now.previous)) {
            controls.SetIsNextEnabled(now.next)?;
            controls.SetIsPreviousEnabled(now.previous)?;
        }
        if known.is_none_or(|known| (&known.title, &known.artist) != (&now.title, &now.artist)) {
            self.tell_title(now)?;
        }
        if known.is_none_or(|known| known.playing != now.playing) {
            let status = if now.playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused };
            controls.SetPlaybackStatus(status)?;
        }
        if let Some(told) = told.filter(|told| told.position_fits(now, at)) {
            // The clock of Windows goes on from what it was told then.
            return Ok(Told { now: Now { position_ns: told.now.position_ns, ..now.clone() }, at: told.at });
        }
        let duration = now.duration_ns.max(0);
        let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
        timeline.SetEndTime(span(duration))?;
        timeline.SetMaxSeekTime(span(duration))?;
        timeline.SetPosition(span(now.position_ns.clamp(0, duration)))?;
        controls.UpdateTimelineProperties(&timeline)?;
        Ok(Told { now: now.clone(), at })
    }

    fn tell_title(&self, now: &Now) -> WinResult<()> {
        let display = self.controls.DisplayUpdater()?;
        display.ClearAll()?;
        if now.artist.is_empty() {
            display.SetType(MediaPlaybackType::Video)?;
            display.VideoProperties()?.SetTitle(&HSTRING::from(&now.title))?;
        } else {
            display.SetType(MediaPlaybackType::Music)?;
            let music = display.MusicProperties()?;
            music.SetTitle(&HSTRING::from(&now.title))?;
            music.SetArtist(&HSTRING::from(&now.artist))?;
        }
        display.Update()
    }

    fn tell_nothing(&self) -> WinResult<()> {
        let cleared = || {
            self.controls.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
            let display = self.controls.DisplayUpdater()?;
            display.ClearAll()?;
            display.Update()
        };
        // The keys belong to other programs again, whatever becomes of the title.
        let _ = cleared();
        self.controls.SetIsEnabled(false)
    }
}

impl Drop for Controls {
    fn drop(&mut self) {
        let _ = self.controls.RemoveButtonPressed(self.buttons);
        let _ = self.controls.RemovePlaybackPositionChangeRequested(self.seeks);
        self.show(None);
    }
}

fn span(ns: i64) -> TimeSpan {
    TimeSpan { Duration: ns / 100 }
}

fn key(button: SystemMediaTransportControlsButton) -> Option<Key> {
    Some(match button {
        SystemMediaTransportControlsButton::Play => Key::Play,
        SystemMediaTransportControlsButton::Pause => Key::Pause,
        SystemMediaTransportControlsButton::Stop => Key::Stop,
        SystemMediaTransportControlsButton::Next => Key::Next,
        SystemMediaTransportControlsButton::Previous => Key::Previous,
        SystemMediaTransportControlsButton::FastForward => Key::Forward,
        SystemMediaTransportControlsButton::Rewind => Key::Back,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{UnseenWindow, on_hidden_desktop};
    use std::sync::mpsc::channel;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };

    const SECOND: i64 = 1_000_000_000;

    fn film() -> Now {
        Now {
            title: format!("{} 試験 {}", crate::NAME, std::process::id()),
            artist: String::new(),
            playing: true,
            position_ns: 60 * SECOND,
            duration_ns: 5400 * SECOND,
            next: true,
            previous: false,
        }
    }

    #[test]
    fn windows_is_told_the_position_only_when_it_shows_another_one() {
        let at = Instant::now();
        let told = Told { now: film(), at };
        let after = |ms: u64, now: Now| told.position_fits(&now, at + Duration::from_millis(ms));
        let position = |seconds: i64| Now { position_ns: seconds * SECOND, ..film() };
        assert!(after(0, film()) && after(3000, position(63)), "it plays on");
        assert!(!after(3000, position(60)), "it did not move");
        assert!(!after(1000, position(120)) && !after(1000, position(0)), "a jump");
        assert!(!after(5000, position(65)), "a reminder now and then");
        assert!(!after(0, Now { playing: false, ..film() }), "a pause stops the clock of Windows");
        assert!(!after(0, Now { duration_ns: 0, ..film() }));

        let told = Told { now: Now { playing: false, ..film() }, at };
        let paused = |seconds| Now { playing: false, ..position(seconds) };
        assert!(told.position_fits(&paused(60), at + Duration::from_secs(600)), "nothing moves in a pause");
        assert!(!told.position_fits(&paused(62), at));
    }

    /// Without showing anything, because that would appear among the owner's media controls.
    #[test]
    fn a_plain_window_gets_controls() {
        on_hidden_desktop(|| {
            let window = UnseenWindow::new();
            let controls = Controls::new(window.hwnd, |_| {}).unwrap();
            controls.show(None);
            assert!(!controls.controls.IsEnabled().unwrap(), "no keys while nothing is open");
        });
        assert!(Controls::new(HWND::default(), |_| {}).is_err());
    }

    /// Asks Windows what it shows, and presses the buttons there. No key is touched, and the window is never shown, but
    /// it has to be on the desktop of the owner: Windows leaves out those on other desktops.
    #[test]
    #[ignore = "appears among the media controls of Windows for two seconds"]
    fn windows_shows_what_plays_and_brings_the_keys() {
        let (press, pressed) = channel();
        let window = UnseenWindow::new();
        let controls = Controls::new(window.hwnd, move |key| press.send(key).unwrap()).unwrap();
        let now = film();
        controls.show(Some(&now));
        let session = session(&now.title).expect("Windows knows the film");

        let timeline = session.GetTimelineProperties().unwrap();
        assert_eq!(timeline.Position().unwrap().Duration, 60 * SECOND / 100);
        assert_eq!(timeline.MaxSeekTime().unwrap().Duration, 5400 * SECOND / 100);
        let state = session.GetPlaybackInfo().unwrap();
        assert_eq!(state.PlaybackStatus().unwrap(), Status::Playing);
        let possible = state.Controls().unwrap();
        assert!(possible.IsNextEnabled().unwrap() && !possible.IsPreviousEnabled().unwrap());
        assert!(possible.IsPauseEnabled().unwrap() && possible.IsPlaybackPositionEnabled().unwrap());

        let expect = |sent: bool, key: Key| {
            assert!(sent, "{key:?} is taken");
            assert_eq!(pressed.recv_timeout(Duration::from_secs(3)), Ok(key));
        };
        expect(session.TryPauseAsync().unwrap().join().unwrap(), Key::Pause);
        expect(session.TrySkipNextAsync().unwrap().join().unwrap(), Key::Next);
        expect(session.TryFastForwardAsync().unwrap().join().unwrap(), Key::Forward);
        expect(session.TryRewindAsync().unwrap().join().unwrap(), Key::Back);
        let half_past = 1800 * SECOND;
        let asked = session.TryChangePlaybackPositionAsync(half_past / 100).unwrap();
        expect(asked.join().unwrap(), Key::Seek(half_past));
        expect(session.TryStopAsync().unwrap().join().unwrap(), Key::Stop);

        controls.show(Some(&Now { playing: false, next: false, previous: true, ..now.clone() }));
        std::thread::sleep(Duration::from_millis(300));
        let state = session.GetPlaybackInfo().unwrap();
        assert_eq!(state.PlaybackStatus().unwrap(), Status::Paused);
        assert!(state.Controls().unwrap().IsPreviousEnabled().unwrap());
        expect(session.TryPlayAsync().unwrap().join().unwrap(), Key::Play);
        expect(session.TrySkipPreviousAsync().unwrap().join().unwrap(), Key::Previous);

        let song = Now { title: format!("{} の歌", now.title), artist: "だれか".into(), ..now.clone() };
        controls.show(Some(&song));
        let shown = self::session(&song.title).unwrap();
        let shown = shown.TryGetMediaPropertiesAsync().unwrap().join().unwrap();
        assert_eq!(shown.Artist().unwrap().to_string(), "だれか");

        controls.show(None);
        std::thread::sleep(Duration::from_millis(300));
        assert!(self::session(&song.title).is_none(), "nothing is open");
    }

    /// What Windows shows under this title, when that comes within a second.
    fn session(title: &str) -> Option<Session> {
        let manager =
            GlobalSystemMediaTransportControlsSessionManager::RequestAsync().unwrap().join().unwrap();
        let has_title = |session: &Session| {
            let shown = session.TryGetMediaPropertiesAsync().and_then(|shown| shown.join());
            shown.and_then(|shown| shown.Title()).is_ok_and(|shown| shown == title)
        };
        (0..20).find_map(|_| {
            std::thread::sleep(Duration::from_millis(50));
            manager.GetSessions().unwrap().into_iter().find(has_title)
        })
    }
}
