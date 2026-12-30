// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Sound output: WASAPI shared mode on its own thread, fed from [`SoundQueue`].
//!
//! Core threads push samples and read the clock. The device thread owns every WASAPI object, hands sound to
//! the device, and notes which device frame was heard at which QPC time.

mod devices;
pub mod queue;
mod shape;
mod watchdog;

pub use devices::Device;
pub use shape::{Channels, Shape};

use crate::core::ffi::KomaAudioSink;
use crate::log;
use crate::time::{self, MS, SECOND};
use devices::Devices;
use queue::{DeviceFill, SoundQueue};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::Duration;
use watchdog::Watchdog;
use windows::Win32::Foundation::{CloseHandle, HANDLE, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, DEVICE_STATE, EDataFlow, ERole, IAudioClient, IAudioClock,
    IAudioRenderClient, IMMDevice, IMMNotificationClient, IMMNotificationClient_Impl, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, eConsole, eRender,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
};
use windows::core::{Error, PCWSTR, Result, implement, w};

/// Sound handed to the device ahead of time. Three device periods survive a busy PC.
const BUFFER_100NS: i64 = 300_000;
/// A position older than this says nothing about the present.
const STALE_NS: i64 = 150 * MS;
/// The stream keeps running this long without sound, so that a seek does not restart the device.
const LINGER_NS: i64 = 2 * SECOND;
/// Without a device for longer than this, the picture has moved on and the queue is out of date.
const LONG_GAP_NS: i64 = SECOND;
/// A device that takes longer to open leaves the core without sound at first.
const ANSWER_TIME: Duration = Duration::from_secs(3);
/// A better device that does not open is tried again after a second, and then after twice as long each time. Every try
/// can be heard as a gap, so after the longest pause it waits until something changes.
const FIRST_PAUSE_NS: i64 = SECOND;
const LONGEST_PAUSE_NS: i64 = 16 * SECOND;

/// Sent to the shell when sound works again after a long time without a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceBack {
    /// The core has a sound track running: a seek to the present position brings both together.
    Queued,
    /// The core was told that there is no device: the file has to be opened again to get sound. The number of that
    /// question, see [`Sound::asked`].
    Refused(u32),
}

type DeviceBackCall = Box<dyn Fn(DeviceBack) + Send + Sync>;

struct Output {
    queue: Option<SoundQueue>,
    /// Device frame and the QPC time at which it was heard.
    position: Option<(u64, i64)>,
    gain: f32,
    shape: Shape,
}

enum Request {
    /// The number of the question, and where the answer goes.
    Configure(u32, SyncSender<Option<(u32, u32)>>),
    DevicesChanged,
    UseDevice(Option<String>),
    #[cfg(test)]
    Pretend(devices::Pretend),
    /// On which device it plays.
    #[cfg(test)]
    Tell(SyncSender<Option<String>>),
    #[cfg(test)]
    ReplaceDevice,
    #[cfg(test)]
    DropStream,
    /// The device takes sound but does not play it.
    #[cfg(test)]
    StandStill,
    #[cfg(test)]
    BeBusy(Duration),
    Quit,
}

struct Shared {
    /// How many times the core has asked for a device.
    asked: AtomicU32,
    output: Mutex<Output>,
    requests: Mutex<Vec<Request>>,
    wake: Event,
    device_back: DeviceBackCall,
}

impl Shared {
    fn output(&self) -> MutexGuard<'_, Output> {
        self.output.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn requests(&self) -> MutexGuard<'_, Vec<Request>> {
        self.requests.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn request(&self, request: Request) {
        self.requests().push(request);
        self.wake.set();
    }
}

/// An auto-reset event.
struct Event(HANDLE);

unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    fn new() -> Result<Self> {
        unsafe { CreateEventW(None, false, false, None) }.map(Event)
    }

    fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub struct Sound {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// Nothing is ever audible, whatever volume is asked for.
    silent: bool,
}

impl Sound {
    pub fn new(device_back: impl Fn(DeviceBack) + Send + Sync + 'static) -> Result<Self> {
        Sound::start(false, device_back)
    }

    /// Sound for a test: everything works, but nobody can hear it.
    pub fn silent(device_back: impl Fn(DeviceBack) + Send + Sync + 'static) -> Result<Self> {
        Sound::start(true, device_back)
    }

    fn start(silent: bool, device_back: impl Fn(DeviceBack) + Send + Sync + 'static) -> Result<Self> {
        let gain = if silent { 0.0 } else { 1.0 };
        let shared = Arc::new(Shared {
            asked: AtomicU32::new(0),
            output: Mutex::new(Output { queue: None, position: None, gain, shape: Shape::default() }),
            requests: Mutex::new(Vec::new()),
            wake: Event::new()?,
            device_back: Box::new(device_back),
        });
        let for_thread = shared.clone();
        let thread = std::thread::Builder::new()
            .name("koma sound".into())
            .spawn(move || DeviceThread::run(for_thread))
            .map_err(windows::core::Error::from)?;
        Ok(Sound { shared, thread: Some(thread), silent })
    }

    /// The number of the last question of the core for a device. It asks once for every film that has sound.
    pub fn asked(&self) -> u32 {
        self.shared.asked.load(Ordering::Relaxed)
    }

    /// As if the core had asked, and had been told that there is no device. Returns the number of that question.
    #[cfg(test)]
    pub fn refuse(&self) -> u32 {
        self.shared.asked.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn configure(&self) -> Option<(u32, u32)> {
        self.configure_within(ANSWER_TIME)
    }

    fn configure_within(&self, time: Duration) -> Option<(u32, u32)> {
        // Without room in between, an answer is either taken here or handed back to the device thread, which
        // then knows that the core plays without sound.
        let (reply, answer) = sync_channel(0);
        let number = self.shared.asked.fetch_add(1, Ordering::Relaxed) + 1;
        self.shared.request(Request::Configure(number, reply));
        answer.recv_timeout(time).ok().flatten()
    }

    /// Queue `frames` interleaved frames and return how many were taken. Without a device all of them are:
    /// nobody will hear them, and the core must not wait.
    ///
    /// # Safety
    /// `samples` must point to `frames` frames in the format that `configure` returned last.
    pub unsafe fn push(&self, samples: *const f32, frames: u32, pts_ns: i64, rate_permille: u32) -> u32 {
        let mut output = self.shared.output();
        let Some(queue) = &mut output.queue else { return frames };
        if samples.is_null() || frames == 0 {
            return 0;
        }
        let samples = std::slice::from_raw_parts(samples, frames as usize * queue.channels() as usize);
        let taken = queue.push(samples, pts_ns, rate_permille.max(1));
        // A stopped device asks for nothing. Once sound is playing, its own requests are enough.
        let silent = queue.silent();
        drop(output);
        if silent {
            self.shared.wake.set();
        }
        taken
    }

    fn change(&self, change: impl FnOnce(&mut SoundQueue)) {
        if let Some(queue) = &mut self.shared.output().queue {
            change(queue);
        }
        self.shared.wake.set();
    }

    pub fn finish(&self) {
        self.change(SoundQueue::finish);
    }

    pub fn flush(&self) {
        self.change(SoundQueue::flush);
    }

    pub fn set_paused(&self, paused: bool) {
        self.change(|queue| queue.set_paused(paused));
    }

    /// The media time being heard, and the QPC time it was heard at.
    pub fn clock(&self) -> Option<(i64, i64)> {
        let output = self.shared.output();
        let (heard, qpc_ns) = output.position?;
        if time::now() - qpc_ns > STALE_NS {
            return None;
        }
        Some((output.queue.as_ref()?.media_time(heard)?, qpc_ns))
    }

    /// `percent` 0 to 100. Loudness grows faster than linear, as hearing does.
    pub fn set_volume(&self, percent: u32, muted: bool) {
        let level = percent.min(100) as f32 / 100.0;
        let gain = if muted || self.silent { 0.0 } else { level * level };
        let mut output = self.shared.output();
        output.gain = gain;
        if let Some(queue) = &mut output.queue {
            queue.set_volume(gain);
        }
    }

    /// Boost, balance and channels of this film and all that follow.
    pub fn set_shape(&self, shape: Shape) {
        let mut output = self.shared.output();
        output.shape = shape;
        if let Some(queue) = &mut output.queue {
            queue.set_shape(shape);
        }
    }

    /// The devices that can play now. Can take a moment.
    pub fn devices() -> Vec<Device> {
        devices::list().unwrap_or_else(|e| {
            log::warn(&format!("the sound devices cannot be listed: {e}"));
            Vec::new()
        })
    }

    /// Play on the device with this id, or on the usual one of Windows, whichever that is. While the chosen device is not
    /// there, the usual one plays. A film that is open goes on at the same place.
    pub fn use_device(&self, id: Option<String>) {
        self.shared.request(Request::UseDevice(id));
    }

    /// The table the core calls. The core must be destroyed before this `Sound` is dropped.
    pub fn sink(&self) -> KomaAudioSink {
        KomaAudioSink {
            ctx: self as *const Sound as *mut c_void,
            configure: sink::configure,
            push: sink::push,
            finish: sink::finish,
            flush: sink::flush,
            set_paused: sink::set_paused,
            clock: sink::clock,
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.shared.request(Request::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

mod sink {
    use super::*;

    unsafe fn sound<'a>(ctx: *mut c_void) -> &'a Sound {
        &*(ctx as *const Sound)
    }

    pub unsafe extern "C" fn configure(ctx: *mut c_void, rate: *mut u32, channels: *mut u32) -> i32 {
        match sound(ctx).configure() {
            Some((r, c)) => {
                *rate = r;
                *channels = c;
                1
            }
            None => 0,
        }
    }

    pub unsafe extern "C" fn push(
        ctx: *mut c_void,
        samples: *const f32,
        frames: u32,
        pts_ns: i64,
        rate_permille: u32,
    ) -> u32 {
        sound(ctx).push(samples, frames, pts_ns, rate_permille)
    }

    pub unsafe extern "C" fn finish(ctx: *mut c_void) {
        sound(ctx).finish();
    }

    pub unsafe extern "C" fn flush(ctx: *mut c_void) {
        sound(ctx).flush();
    }

    pub unsafe extern "C" fn set_paused(ctx: *mut c_void, paused: i32) {
        sound(ctx).set_paused(paused != 0);
    }

    pub unsafe extern "C" fn clock(ctx: *mut c_void, media_ns: *mut i64, qpc_ns: *mut i64) -> i32 {
        match sound(ctx).clock() {
            Some((media, qpc)) => {
                *media_ns = media;
                *qpc_ns = qpc;
                1
            }
            None => 0,
        }
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatcher {
    shared: Weak<Shared>,
}

impl DeviceWatcher {
    fn tell(&self) -> Result<()> {
        if let Some(shared) = self.shared.upgrade() {
            shared.request(Request::DevicesChanged);
        }
        Ok(())
    }
}

impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
    fn OnDeviceStateChanged(&self, _device: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        self.tell()
    }

    fn OnDeviceAdded(&self, _device: &PCWSTR) -> Result<()> {
        self.tell()
    }

    fn OnDeviceRemoved(&self, _device: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _device: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole { self.tell() } else { Ok(()) }
    }

    fn OnPropertyValueChanged(&self, _device: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Everything that belongs to the thread `koma sound`.
struct DeviceThread {
    shared: Arc<Shared>,
    devices: Devices,
    stream: Option<Stream>,
    /// There is a better device than the present one, but it did not open: when to try again, and the pause before that.
    again: Option<(i64, i64)>,
    watchdog: Watchdog,
    /// Since when there has been no device although the core wants to play sound.
    lost_since: Option<i64>,
    refused: Refused,
    /// The number of the last question.
    question: u32,
    /// The device was ready, but only after the core had stopped waiting.
    late: Late,
}

/// Whether the core plays without sound because no device was there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Refused {
    No,
    Yes,
    /// The shell knows that there is a device now. Plugging one in is reported several times, and the film must not be
    /// opened again for each of them.
    Told,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Late {
    No,
    /// The shell has to hear of it.
    Untold,
    /// The next answer came too late as well. Opening the film once more would not help such a device.
    Told,
}

impl DeviceThread {
    fn run(shared: Arc<Shared>) {
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut task = 0;
        if let Err(e) = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) } {
            log::warn(&format!("sound thread runs without multimedia priority: {e}"));
        }
        match Devices::new() {
            Ok(devices) => {
                let watcher: IMMNotificationClient = DeviceWatcher { shared: Arc::downgrade(&shared) }.into();
                devices.watch(&watcher);
                let mut thread = DeviceThread {
                    shared,
                    devices,
                    stream: None,
                    again: None,
                    watchdog: Watchdog::new(),
                    lost_since: None,
                    refused: Refused::No,
                    question: 0,
                    late: Late::No,
                };
                thread.serve();
                thread.devices.forget(&watcher);
            }
            Err(e) => log::error(&format!("no sound device enumerator: {e}")),
        }
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
    }

    fn serve(&mut self) {
        loop {
            let wake = self.shared.wake.0;
            let (handles, timeout) = match &self.stream {
                Some(stream) => (vec![wake, stream.ready.0], if stream.running { 100 } else { INFINITE }),
                None => (vec![wake], if self.lost_since.is_some() { 500 } else { INFINITE }),
            };
            let timeout = self
                .again
                .map_or(timeout, |(when, _)| timeout.min(((when - time::now()).max(0) / MS) as u32 + 1));
            unsafe { WaitForMultipleObjects(&handles, false, timeout) };

            let requests = std::mem::take(&mut *self.shared.requests());
            for request in requests {
                match request {
                    Request::Configure(number, reply) => {
                        self.question = number;
                        let format = self.configure();
                        let taken = reply.send(format).is_ok();
                        self.note_answer(format.is_some(), taken);
                    }
                    Request::DevicesChanged => self.follow_devices(),
                    Request::UseDevice(id) => {
                        self.devices.chosen = id;
                        if self.refused == Refused::Told {
                            self.refused = Refused::Yes;
                        }
                        self.follow_devices();
                    }
                    #[cfg(test)]
                    Request::Pretend(pretend) => {
                        self.devices.pretend = pretend;
                        self.follow_devices();
                    }
                    #[cfg(test)]
                    Request::Tell(reply) => {
                        let _ = reply.send(self.stream.as_ref().map(|stream| stream.device.clone()));
                    }
                    #[cfg(test)]
                    Request::ReplaceDevice => self.reopen(),
                    #[cfg(test)]
                    Request::DropStream => self.stream = None,
                    #[cfg(test)]
                    Request::StandStill => {
                        let _ = self.stream.as_ref().map(|stream| unsafe { stream.client.Stop() });
                    }
                    #[cfg(test)]
                    Request::BeBusy(time) => std::thread::sleep(time),
                    Request::Quit => return,
                }
            }
            // The next film may be asking already, and then it gets its sound at once.
            if self.late == Late::Untold && self.shared.requests().is_empty() {
                self.late = Late::Told;
                self.refused = Refused::Told;
                log::warn("the sound device was ready too late, so the film has to be opened again");
                (self.shared.device_back)(DeviceBack::Refused(self.question));
            }
            if self.stream.is_none() && self.lost_since.is_some() {
                self.reopen();
            }
            if self.again.is_some_and(|(when, _)| time::now() >= when) {
                self.follow_devices();
            }
            let Some(stream) = &mut self.stream else { continue };
            match stream.service(&self.shared, &mut self.watchdog) {
                Ok(None) => {}
                Ok(Some(since)) => {
                    log::warn("the sound device stands still although it has sound to play");
                    self.lost_since.get_or_insert(since);
                    self.reopen();
                }
                Err(e) => {
                    log::warn(&format!("sound device stopped: {e}"));
                    self.reopen();
                }
            }
        }
    }

    /// The core heard the answer to `configure`, or had stopped waiting and plays without sound.
    fn note_answer(&mut self, works: bool, taken: bool) {
        if taken {
            self.late = Late::No;
        } else if works {
            self.refused = Refused::Yes;
            if self.late == Late::No {
                self.late = Late::Untold;
            }
        }
    }

    /// Open the best device in its own mix format. A stream that already fits is kept running.
    fn configure(&mut self) -> Option<(u32, u32)> {
        self.lost_since = None;
        self.again = None;
        let opened = self.devices.to_try().and_then(|devices| {
            let mut opened = Err(Error::empty());
            for (device, id) in devices {
                opened = self.prepare(&device, id);
                if opened.is_ok() {
                    break;
                }
                self.try_again_later();
            }
            opened
        });
        match opened {
            Ok((format, kept)) => {
                self.refused = Refused::No;
                let mut output = self.shared.output();
                output.position = None;
                let (gain, shape) = (output.gain, output.shape);
                // A queue counts the frames of one stream, so a new stream needs a new queue.
                let mut queue = match output.queue.take().filter(|_| kept) {
                    Some(mut queue) => {
                        queue.flush();
                        queue
                    }
                    None => SoundQueue::new(format.rate, format.channels),
                };
                queue.set_volume(gain);
                queue.set_shape(shape);
                // The core fills the queue first and starts the sound together with its first picture.
                queue.set_paused(true);
                output.queue = Some(queue);
                Some((format.rate, format.channels))
            }
            Err(e) => {
                log::warn(&format!("no usable sound device: {e}"));
                self.stream = None;
                self.again = None;
                self.refused = Refused::Yes;
                self.shared.output().queue = None;
                None
            }
        }
    }

    /// A stream on this device for the next film, and whether it is the present one.
    fn prepare(&mut self, device: &IMMDevice, id: String) -> Result<(Format, bool)> {
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };
        let format = Format::mix_of(&client)?;
        let kept = self.stream.as_ref().is_some_and(|s| s.device == id && s.format == format);
        if !kept {
            self.stream = None;
            self.watchdog = Watchdog::new();
            self.stream = Some(Stream::open(client, id, format)?);
        }
        Ok((format, kept))
    }

    /// Go over to the best device there is. The present one plays on until that one is ready.
    fn follow_devices(&mut self) {
        let best = self.devices.to_try().ok().and_then(|devices| devices.into_iter().next());
        let Some((device, id)) = best else { return };
        if self.refused != Refused::No {
            if self.refused == Refused::Yes {
                self.refused = Refused::Told;
                (self.shared.device_back)(DeviceBack::Refused(self.question));
            }
            return;
        }
        let Some(format) =
            self.queue_format().filter(|_| self.stream.as_ref().is_some_and(|s| s.device != id))
        else {
            self.again = None;
            return;
        };
        match Stream::open_on(&device, id, format) {
            Ok(stream) => {
                self.again = None;
                self.leave_stream();
                self.go_on_with(stream);
            }
            Err(e) => {
                log::warn(&format!("the better sound device does not open: {e}"));
                self.try_again_later();
            }
        }
    }

    fn try_again_later(&mut self) {
        let pause = self.again.map_or(FIRST_PAUSE_NS, |(_, pause)| pause * 2);
        self.again = (pause <= LONGEST_PAUSE_NS).then(|| (time::now() + pause, pause));
    }

    /// The present stream has failed, or there is none. Continue on the best device that works.
    fn reopen(&mut self) {
        self.leave_stream();
        let Some(format) = self.queue_format() else {
            self.lost_since = None;
            return;
        };
        self.again = None;
        for (device, id) in self.devices.to_try().unwrap_or_default() {
            if let Ok(stream) = Stream::open_on(&device, id, format) {
                return self.go_on_with(stream);
            }
            self.try_again_later();
        }
    }

    /// The format that the core delivers, whatever device plays it.
    fn queue_format(&self) -> Option<Format> {
        let output = self.shared.output();
        output.queue.as_ref().map(|queue| Format::standard(queue.rate(), queue.channels()))
    }

    /// What was not heard from the present stream belongs to the next one.
    fn leave_stream(&mut self) {
        let Some(stream) = self.stream.take() else { return };
        // A device that was pulled out does not know it any more, and then what was noted last has to do.
        let fresh = stream.position().ok();
        let mut output = self.shared.output();
        let heard = fresh.or(output.position).map(|(heard, _)| heard);
        output.position = None;
        if let Some(queue) = &mut output.queue {
            queue.reopened(heard);
        }
        self.lost_since.get_or_insert(time::now());
    }

    fn go_on_with(&mut self, stream: Stream) {
        log::info(&format!("sound continues on {}", stream.device));
        self.watchdog.new_stream();
        self.stream = Some(stream);
        // A stream that has not started asks for nothing.
        self.shared.wake.set();
        if self.lost_since.take().is_some_and(|since| time::now() - since > LONG_GAP_NS) {
            (self.shared.device_back)(DeviceBack::Queued);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Format {
    rate: u32,
    channels: u32,
    mask: u32,
}

impl Format {
    fn mix_of(client: &IAudioClient) -> Result<Format> {
        unsafe {
            let mix = client.GetMixFormat()?;
            let base = *mix;
            let mut format = Format::standard(base.nSamplesPerSec, base.nChannels as u32);
            if base.wFormatTag as u32 == WAVE_FORMAT_EXTENSIBLE {
                format.mask = (*(mix as *const WAVEFORMATEXTENSIBLE)).dwChannelMask;
            }
            CoTaskMemFree(Some(mix as *const c_void));
            Ok(format)
        }
    }

    /// The usual speaker layout for a number of channels.
    fn standard(rate: u32, channels: u32) -> Format {
        let mask = match channels {
            1 => 0x4,
            2 => 0x3,
            4 => 0x33,
            6 => 0x3f,
            8 => 0x63f,
            _ => 0,
        };
        Format { rate, channels, mask }
    }

    fn wave(self) -> WAVEFORMATEXTENSIBLE {
        let frame = self.channels as u16 * 4;
        WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                nChannels: self.channels as u16,
                nSamplesPerSec: self.rate,
                nAvgBytesPerSec: self.rate * frame as u32,
                nBlockAlign: frame,
                wBitsPerSample: 32,
                cbSize: 22,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: 32 },
            dwChannelMask: self.mask,
            SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        }
    }
}

struct Stream {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    ready: Event,
    device: String,
    format: Format,
    buffer: u32,
    period: u64,
    /// Units of the clock per second.
    frequency: u64,
    running: bool,
    quiet_since: Option<i64>,
}

impl Stream {
    fn open_on(device: &IMMDevice, id: String, format: Format) -> Result<Stream> {
        Stream::open(unsafe { device.Activate(CLSCTX_ALL, None)? }, id, format)
    }

    fn open(client: IAudioClient, device: String, format: Format) -> Result<Stream> {
        unsafe {
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            let wave = format.wave();
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_100NS, 0, &wave.Format, None)?;
            let ready = Event::new()?;
            client.SetEventHandle(ready.0)?;
            let mut period = 0i64;
            client.GetDevicePeriod(Some(&mut period), None)?;
            let clock: IAudioClock = client.GetService()?;
            Ok(Stream {
                render: client.GetService()?,
                frequency: clock.GetFrequency()?.max(1),
                clock,
                ready,
                device,
                format,
                buffer: client.GetBufferSize()?,
                period: format.rate as u64 * period.max(1) as u64 / 10_000_000,
                running: false,
                quiet_since: None,
                client,
            })
        }
    }

    /// The frame that is being heard, and since when.
    fn position(&self) -> Result<(u64, i64)> {
        let (mut position, mut qpc) = (0u64, 0u64);
        unsafe { self.clock.GetPosition(&mut position, Some(&mut qpc))? };
        let heard = (position as u128 * self.format.rate as u128 / self.frequency as u128) as u64;
        Ok((heard, qpc as i64 * 100))
    }

    /// Note the position, hand over sound, and start or stop the device. Returns since when the device has been
    /// standing still if it has done so for too long.
    fn service(&mut self, shared: &Shared, watchdog: &mut Watchdog) -> Result<Option<i64>> {
        unsafe {
            let (heard, heard_at) = self.position()?;
            let waiting = self.client.GetCurrentPadding()?;
            let room = self.buffer.saturating_sub(waiting);
            let data = if room > 0 { self.render.GetBuffer(room)? as *mut f32 } else { std::ptr::null_mut() };

            let mut output = shared.output();
            output.position = self.running.then_some((heard, heard_at));
            let (mut got, mut idle) = (0, true);
            if let Some(queue) = &mut output.queue {
                if room > 0 {
                    let out = std::slice::from_raw_parts_mut(data, room as usize * queue.channels() as usize);
                    let fill = DeviceFill { heard, waiting: waiting as u64, period: self.period };
                    got = queue.pull(out, fill);
                }
                idle = queue.idle();
            }
            let paused = output.queue.as_ref().is_some_and(SoundQueue::paused);
            let owes_sound = self.running && !paused && waiting > 0;
            let verdict = watchdog.look(heard, owes_sound, time::now());
            if verdict.standing {
                // The picture must not wait for a clock that stands still.
                output.position = None;
            }
            drop(output);

            if room > 0 {
                self.render.ReleaseBuffer(got as u32, 0)?;
            }
            if got > 0 {
                self.quiet_since = None;
                if !self.running {
                    self.client.Start()?;
                    self.running = true;
                }
            } else if self.running && idle && waiting == 0 {
                let now = time::now();
                let since = *self.quiet_since.get_or_insert(now);
                if paused || now - since > LINGER_NS {
                    self.client.Stop()?;
                    self.running = false;
                    shared.output().position = None;
                }
            }
            Ok(verdict.too_long_since)
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

#[cfg(test)]
mod tests;
