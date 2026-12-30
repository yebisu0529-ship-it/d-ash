// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! With real devices, which only ever hear digital silence.

use super::*;
use std::time::Instant;

/// Queue a time of digital silence.
fn push(sound: &Sound, (rate, channels): (u32, u32), ms: u32, pts_ns: i64) -> u32 {
    let frames = rate * ms / 1000;
    let silence = vec![0.0f32; (frames * channels) as usize];
    unsafe { sound.push(silence.as_ptr(), frames, pts_ns, 1000) }
}

/// Digital silence on the real default device: inaudible, but the device clock is the real one.
#[test]
#[ignore = "uses the default sound device, silently"]
fn the_real_device_clock_runs_with_qpc_and_ignores_gaps() {
    let sound = Sound::new(|_| {}).unwrap();
    let Some(format) = sound.configure() else { return println!("no sound device") };
    println!("{} Hz, {} channels", format.0, format.1);
    push(&sound, format, 100, 0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(sound.clock(), None, "silent until the core starts the sound");
    sound.flush();
    sound.set_paused(false);
    assert_eq!(sound.clock(), None);

    // One second in small blocks. Like a decoder, the first ones come well ahead: a sleep can take 16 ms.
    let mut readings = Vec::new();
    for block in 0..100u32 {
        assert_eq!(push(&sound, format, 10, block as i64 * 10 * MS), format.0 / 100);
        if block >= 40 {
            std::thread::sleep(Duration::from_millis(8));
            readings.extend(sound.clock());
        }
    }
    while let Some(reading) = sound.clock() {
        readings.push(reading);
        std::thread::sleep(Duration::from_millis(5));
    }
    let (first, last) = (readings[2], *readings.last().unwrap());
    let (media, real) = (last.0 - first.0, last.1 - first.1);
    println!("{} readings, {} ms of media in {} ms", readings.len(), media / MS, real / MS);
    assert!((media - real).abs() < 3 * MS, "media {media} ns, real {real} ns");
    for pair in readings.windows(2) {
        // On a busy PC the device itself tells the time with a tremble of 2 ms, once in a while of more than 4. A
        // mistake of ours would be as long as a period of the device, 10 ms.
        let drift = (pair[1].0 - pair[0].0) - (pair[1].1 - pair[0].1);
        assert!(drift.abs() < 8 * MS, "one step differs by {drift} ns");
    }

    // The queue is dry now. Half a second later, sound with the next media time follows.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(sound.clock(), None, "nothing is audible in the gap");
    push(&sound, format, 300, 1000 * MS);
    let (media, qpc) = wait_for_clock(&sound);
    println!("after the gap: {} ms, read {} us after it was heard", media / MS, (time::now() - qpc) / 1000);
    assert!((1000 * MS..1060 * MS).contains(&media), "the gap shifted the clock to {media}");

    sound.set_paused(true);
    assert_eq!(sound.clock(), None);
    std::thread::sleep(Duration::from_millis(200));
    sound.set_paused(false);
    let (resumed, _) = wait_for_clock(&sound);
    assert!((media..media + 120 * MS).contains(&resumed), "resumed at {resumed}, paused near {media}");

    sound.flush();
    assert_eq!(sound.clock(), None);
    push(&sound, format, 100, 60 * SECOND);
    let (media, _) = wait_for_clock(&sound);
    assert!((60 * SECOND..60 * SECOND + 60 * MS).contains(&media));
}

/// What happens when headphones are plugged in: the stream is replaced in the middle of the sound.
#[test]
#[ignore = "uses the default sound device, silently"]
fn a_replaced_device_continues_at_the_same_media_time() {
    let sound = Sound::new(|_| {}).unwrap();
    let Some(format) = sound.configure() else { return };
    push(&sound, format, 1000, 5 * SECOND);
    sound.set_paused(false);
    std::thread::sleep(Duration::from_millis(300));
    let (before, _) = sound.clock().expect("playing");
    sound.shared.request(Request::ReplaceDevice);
    std::thread::sleep(Duration::from_millis(5));
    let replaced = Instant::now();
    let (after, _) = wait_for_clock(&sound);
    println!("{} ms, silent for {:?}, then {} ms", before / MS, replaced.elapsed(), after / MS);
    // The clock was read up to 15 ms before the change, and a little sound has played since.
    assert!((before - MS..before + 60 * MS).contains(&after), "from {before} to {after}");
}

/// The next file starts on another device that happens to have the same format.
#[test]
#[ignore = "uses the default sound device, silently"]
fn a_new_stream_for_the_next_file_starts_its_own_count() {
    let sound = Sound::new(|_| {}).unwrap();
    let Some(format) = sound.configure() else { return };
    push(&sound, format, 1000, 0);
    sound.set_paused(false);
    std::thread::sleep(Duration::from_millis(500));
    sound.shared.request(Request::DropStream);
    assert_eq!(sound.configure(), Some(format));
    push(&sound, format, 1000, 70 * SECOND);
    sound.set_paused(false);
    let started = Instant::now();
    let (media, _) = wait_for_clock(&sound);
    println!("clock after {:?} at {} ms", started.elapsed(), media / MS);
    assert!((70 * SECOND..70 * SECOND + 60 * MS).contains(&media));
}

fn wait_for_clock(sound: &Sound) -> (i64, i64) {
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(3) {
        if let Some(reading) = sound.clock() {
            return reading;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the clock did not start");
}

/// A sound output that nobody hears, and what it tells the shell.
fn silent() -> (Sound, std::sync::mpsc::Receiver<DeviceBack>) {
    let (tell, told) = std::sync::mpsc::channel();
    let device_back = move |back| tell.send(back).unwrap_or_default();
    (Sound::silent(device_back).unwrap(), told)
}

#[test]
fn a_silent_output_stays_silent_whatever_the_volume_is() {
    let (sound, _) = silent();
    for (percent, muted) in [(100, false), (40, true), (5, false)] {
        sound.set_volume(percent, muted);
        assert_eq!(sound.shared.output().gain, 0.0);
    }
    let audible = Sound::new(|_| {}).unwrap();
    audible.set_volume(50, false);
    assert_eq!(audible.shared.output().gain, 0.25);
}

/// A driver that hangs: every call succeeds, but nothing is played any more.
#[test]
#[ignore = "uses the default sound device, silently"]
fn a_device_that_stands_still_is_opened_again() {
    let (sound, told) = silent();
    let Some(format) = sound.configure() else { return println!("no sound device") };
    push(&sound, format, 1400, 5 * SECOND);
    sound.set_paused(false);
    std::thread::sleep(Duration::from_millis(300));
    let (before, _) = sound.clock().expect("playing");
    sound.shared.request(Request::StandStill);
    let stopped = Instant::now();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(sound.clock(), None, "the picture must not wait for a clock that stands still");
    let (after, _) = wait_for_clock(&sound);
    println!("{} ms, stood still for {:?}, then {} ms", before / MS, stopped.elapsed(), after / MS);
    assert!((before - MS..before + 80 * MS).contains(&after), "from {before} to {after}");
    assert_eq!(told.recv_timeout(Duration::from_secs(1)), Ok(DeviceBack::Queued), "the film went on");
}

#[test]
#[ignore = "uses the default sound device, silently"]
fn a_device_that_is_ready_too_late_is_not_forgotten() {
    let (sound, told) = silent();
    let Some(format) = sound.configure() else { return println!("no sound device") };
    let soon = Duration::from_millis(50);
    let late = Duration::from_millis(300);
    sound.shared.request(Request::BeBusy(late));
    assert_eq!(sound.configure_within(soon), None, "the core plays without sound");
    assert_eq!(told.recv_timeout(Duration::from_secs(3)), Ok(DeviceBack::Refused(1)));
    // The shell opens the film again. A device that is late every time must not make it do so forever.
    sound.shared.request(Request::BeBusy(late));
    assert_eq!(sound.configure_within(soon), None);
    assert!(told.recv_timeout(Duration::from_secs(1)).is_err());
    assert_eq!(sound.configure(), Some(format));
    push(&sound, format, 500, 0);
    sound.set_paused(false);
    wait_for_clock(&sound);
}

#[test]
fn every_device_has_an_id_and_a_name() {
    let devices = Sound::devices();
    for device in &devices {
        println!("{}{}", device.name, if device.usual { ", the usual one" } else { "" });
        assert!(!device.id.is_empty() && !device.name.is_empty());
    }
    assert!(devices.iter().filter(|device| device.usual).count() <= 1);
}

/// A film that nobody hears, and that is moved from device to device.
struct Moving {
    sound: Sound,
    told: std::sync::mpsc::Receiver<DeviceBack>,
    format: (u32, u32),
    pushed: i64,
}

impl Moving {
    fn start() -> Option<Moving> {
        let (sound, told) = silent();
        let format = sound.configure()?;
        let mut film = Moving { sound, told, format, pushed: 0 };
        film.go_on();
        film.sound.set_paused(false);
        film.go_on();
        Some(film)
    }

    fn go_on(&mut self) {
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_millis(150) {
            if push(&self.sound, self.format, 20, self.pushed) > 0 {
                self.pushed += 20 * MS;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn device(&self) -> String {
        let (reply, answer) = sync_channel(1);
        self.sound.shared.request(Request::Tell(reply));
        answer.recv_timeout(Duration::from_secs(5)).unwrap().expect("a stream is open")
    }

    /// After this has happened, the film plays on the expected device, in the same place.
    fn after(&mut self, what: &str, request: Request, expected: &Device) {
        let (before, at) = self.sound.clock().expect("playing");
        self.sound.shared.request(request);
        assert_eq!(self.device(), expected.id, "{what}: it should be {}", expected.name);
        let (after, _) = wait_for_clock(&self.sound);
        let moved = after - before;
        println!(
            "{what}: {} ms further after {} ms, on {}",
            moved / MS,
            (time::now() - at) / MS,
            expected.name
        );
        // What was on its way in the old device is played by the new one, and nothing is left out.
        assert!((-MS..150 * MS).contains(&moved), "{what}: from {before} to {after}");
        self.go_on();
    }
}

fn pretend(unplugged: Option<&Device>, usual: Option<&Device>) -> Request {
    let id = |device: Option<&Device>| device.map(|device| device.id.clone());
    Request::Pretend(devices::Pretend { unplugged: id(unplugged), usual: id(usual) })
}

fn usual_and_others() -> Option<(Device, Vec<Device>)> {
    let (mut usual, others): (Vec<_>, Vec<_>) = Sound::devices().into_iter().partition(|d| d.usual);
    Some((usual.pop()?, others))
}

#[test]
#[ignore = "uses all sound devices, silently"]
fn a_film_goes_on_in_the_same_place_on_every_device_that_is_chosen() {
    let Some((usual, others)) = usual_and_others() else { return println!("no sound device") };
    let mut film = Moving::start().expect("there is a device");
    for other in &others {
        film.after("chosen", Request::UseDevice(Some(other.id.clone())), other);
        film.after("as Windows wants", Request::UseDevice(None), &usual);
    }
    film.after("one that does not exist", Request::UseDevice(Some("{0.0.0}.nothing".into())), &usual);
    assert_eq!(film.sound.configure(), Some(film.format), "the next film");
    assert!(film.told.try_recv().is_err(), "nothing has to be opened again");
}

#[test]
#[ignore = "uses three sound devices, silently"]
fn the_chosen_device_plays_whenever_it_is_there_and_else_the_one_that_windows_uses() {
    let Some((first, others)) = usual_and_others() else { return println!("no sound device") };
    let [second, chosen, ..] = &others[..] else { return println!("fewer than three sound devices") };
    let mut film = Moving::start().expect("there is a device");
    film.after("Windows uses another one", pretend(None, Some(second)), second);
    film.after("and the first one again", pretend(None, None), &first);
    film.after("chosen", Request::UseDevice(Some(chosen.id.clone())), chosen);
    film.after("Windows uses another one", pretend(None, Some(second)), chosen);
    film.after("the chosen one is pulled out", pretend(Some(chosen), Some(second)), second);
    film.after("Windows uses the first one", pretend(Some(chosen), None), &first);
    film.after("the chosen one is back", pretend(None, None), chosen);
    assert!(film.told.try_recv().is_err(), "nothing has to be opened again");
}

/// The next film was opened while the device was still busy with the first one.
#[test]
#[ignore = "uses the default sound device, silently"]
fn a_late_device_does_not_matter_when_the_next_film_has_sound() {
    let (sound, told) = silent();
    let Some(format) = sound.configure() else { return println!("no sound device") };
    sound.shared.request(Request::BeBusy(Duration::from_millis(300)));
    assert_eq!(sound.configure_within(Duration::from_millis(50)), None);
    assert_eq!(sound.configure(), Some(format));
    assert!(told.recv_timeout(Duration::from_millis(500)).is_err());
}
