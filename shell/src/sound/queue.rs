// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What the core queued, what the device was given, and which media time is being heard.
//!
//! A *queue index* counts every frame the core pushed. A *device frame* counts frames handed to the open
//! stream. `segments` give queue indices their media time, `spans` tie device frames to queue indices.
//! Only sound from the queue is ever handed to the device, never filler silence. When the queue runs dry the
//! device idles between two spans, so a gap cannot shift the media time of what follows.

use super::shape::{Shape, Shaper};
use std::collections::VecDeque;

/// Longest amount of sound waiting to be handed to the device.
const CAPACITY_MS: u64 = 1500;
/// Sound already on the device but not heard yet stays available this long, for a change of the device.
const HISTORY_MS: u64 = 300;
/// After silence, playback starts once this much is waiting, so that it does not stutter.
const START_MS: u64 = 40;
/// Sound that starts or stops is faded this long, because a cut is audible as a click.
const FADE_MS: u64 = 5;
/// A change of the volume takes this long.
const VOLUME_MS: u64 = 10;

/// Frames pushed with a common start time and speed.
struct Segment {
    start: u64,
    pts_ns: i64,
    rate_permille: u32,
}

/// Consecutive device frames that carry consecutive queue frames.
struct Span {
    device: u64,
    frames: u64,
    queue: u64,
}

/// The open stream at the moment it asks for more sound.
#[derive(Clone, Copy, Debug)]
pub struct DeviceFill {
    /// Device frame being heard.
    pub heard: u64,
    /// Frames handed over but not played yet.
    pub waiting: u64,
    /// Frames the device plays between two requests.
    pub period: u64,
}

pub struct SoundQueue {
    rate: u32,
    channels: usize,
    ring: Vec<f32>,
    ring_frames: u64,
    segments: VecDeque<Segment>,
    /// Oldest frame still in the ring, next frame for the device, next frame from the core.
    kept: u64,
    next: u64,
    end: u64,
    spans: VecDeque<Span>,
    written: u64,
    paused: bool,
    finished: bool,
    /// Nothing is playing and the start amount has not arrived yet.
    filling: bool,
    volume: f32,
    volume_target: f32,
    volume_step: f32,
    shaper: Shaper,
    /// 0 while silent, 1 while playing, between them during a fade.
    edge: f32,
    /// Last frame handed over, and how many frames of its decay are still to be written.
    last: Vec<f32>,
    decay_left: u64,
}

impl SoundQueue {
    pub fn new(rate: u32, channels: u32) -> Self {
        let channels = channels as usize;
        let ring_frames = rate as u64 * (CAPACITY_MS + HISTORY_MS) / 1000;
        let frames = |ms: u64| (rate as u64 * ms / 1000) as u32;
        SoundQueue {
            rate,
            channels,
            ring: vec![0.0; ring_frames as usize * channels],
            ring_frames,
            segments: VecDeque::new(),
            kept: 0,
            next: 0,
            end: 0,
            spans: VecDeque::new(),
            written: 0,
            paused: false,
            finished: false,
            filling: true,
            volume: 1.0,
            volume_target: 1.0,
            volume_step: 0.0,
            // As much as is held back for a fade is always known in advance.
            shaper: Shaper::new(rate, channels, frames(FADE_MS) as usize, frames(VOLUME_MS)),
            edge: 0.0,
            last: vec![0.0; channels],
            decay_left: 0,
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn channels(&self) -> u32 {
        self.channels as u32
    }

    fn frames(&self, ms: u64) -> u64 {
        self.rate as u64 * ms / 1000
    }

    /// Take as many frames as fit and return their number.
    pub fn push(&mut self, samples: &[f32], pts_ns: i64, rate_permille: u32) -> u32 {
        let offered = (samples.len() / self.channels) as u64;
        let waiting = self.end - self.next;
        let room =
            self.frames(CAPACITY_MS).saturating_sub(waiting).min(self.ring_frames - (self.end - self.kept));
        let taken = offered.min(room);
        if taken == 0 {
            return 0;
        }
        self.segments.push_back(Segment { start: self.end, pts_ns, rate_permille });
        for (index, frame) in samples.chunks_exact(self.channels).take(taken as usize).enumerate() {
            let at = self.ring_index(self.end + index as u64);
            self.ring[at..at + self.channels].copy_from_slice(frame);
        }
        self.end += taken;
        self.finished = false;
        taken as u32
    }

    fn ring_index(&self, queue: u64) -> usize {
        (queue % self.ring_frames) as usize * self.channels
    }

    pub fn finish(&mut self) {
        self.finished = true;
    }

    /// Forget everything queued and the clock. What the device already has plays out and decays.
    pub fn flush(&mut self) {
        self.segments.clear();
        self.spans.clear();
        self.next = self.end;
        self.kept = self.end;
        self.finished = false;
        self.fall_silent();
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Nothing is being handed over at the moment.
    pub fn silent(&self) -> bool {
        self.edge == 0.0
    }

    /// Nothing more to hand over until something changes.
    pub fn idle(&self) -> bool {
        self.decay_left == 0 && (self.paused && self.edge == 0.0 || self.next == self.end)
    }

    pub fn set_volume(&mut self, gain: f32) {
        self.volume_target = gain;
        self.volume_step = (gain - self.volume) / self.frames(VOLUME_MS).max(1) as f32;
        self.shaper.look_again(self.next);
    }

    pub fn set_shape(&mut self, shape: Shape) {
        self.shaper.set(shape);
        self.shaper.look_again(self.next);
    }

    fn fall_silent(&mut self) {
        if self.edge > 0.0 && self.last.iter().any(|&s| s != 0.0) {
            self.decay_left = self.frames(FADE_MS);
        }
        self.edge = 0.0;
        self.filling = true;
    }

    /// The stream was replaced. Continue on the new one with the first frame that was not heard.
    pub fn reopened(&mut self, heard: Option<u64>) {
        if let Some(heard) = heard {
            self.forget_heard(heard);
        }
        self.next = self.kept;
        self.spans.clear();
        self.written = 0;
        self.edge = 0.0;
        self.decay_left = 0;
    }

    /// Fill `out` with sound and return the number of frames, which can be less than asked for.
    pub fn pull(&mut self, out: &mut [f32], device: DeviceFill) -> usize {
        self.forget_heard(device.heard);
        // Some drivers let the position run on while the stream has nothing to play.
        self.written = self.written.max(device.heard);

        let done = self.write_decay(out);
        let room = (out.len() / self.channels - done) as u64;
        let on_device = device.waiting + done as u64;
        let (take, ends) = self.next_amount(room, on_device, device.period);
        if take == 0 {
            return done;
        }
        self.write_sound(&mut out[done * self.channels..], take, ends);
        self.filling = ends;
        done + take as usize
    }

    /// How many frames to hand over now, and whether sound stops after them.
    fn next_amount(&self, room: u64, on_device: u64, period: u64) -> (u64, bool) {
        let fade = self.frames(FADE_MS);
        let waiting = self.end - self.next;
        if room == 0 || waiting == 0 {
            return (0, false);
        }
        if self.paused {
            let faded = (self.edge * fade as f32).ceil() as u64;
            return (faded.min(room).min(waiting), true);
        }
        if self.filling && !self.finished && waiting < self.frames(START_MS) {
            return (0, false);
        }
        // Hold the last frames back while more may come, so that running dry can still be faded.
        let steady = waiting.saturating_sub(fade).min(room);
        let runs_dry = on_device + steady < 2 * period;
        if waiting <= room && (self.finished || runs_dry) { (waiting, true) } else { (steady, false) }
    }

    /// Let the last frame before a cut fall to zero.
    fn write_decay(&mut self, out: &mut [f32]) -> usize {
        let total = self.frames(FADE_MS) as f32;
        let frames = self.decay_left.min((out.len() / self.channels) as u64);
        for frame in out.chunks_exact_mut(self.channels).take(frames as usize) {
            let left = self.decay_left as f32 / total;
            for (sample, last) in frame.iter_mut().zip(&self.last) {
                *sample = last * left * left;
            }
            self.decay_left -= 1;
        }
        self.written += frames;
        frames as usize
    }

    fn write_sound(&mut self, out: &mut [f32], take: u64, ends: bool) {
        let known = self.frames(FADE_MS);
        // A sound that is over at once has shorter fades, or nothing would be heard of it.
        let fade = if ends && self.edge == 0.0 { known.min(take / 2).max(1) } else { known };
        let fade_from = if ends { take.saturating_sub(fade) } else { take };
        let mut fall = 0.0;
        if self.edge == 0.0 {
            self.volume = self.volume_target;
            self.shaper.begin(self.next);
        }
        let plain = self.shaper.is_plain();
        for index in 0..take {
            if (self.volume_target - self.volume).abs() <= self.volume_step.abs() {
                self.volume = self.volume_target;
            } else {
                self.volume += self.volume_step;
            }
            if index < fade_from {
                self.edge = (self.edge + 1.0 / fade as f32).min(1.0);
            } else {
                if index == fade_from {
                    fall = self.edge / (take - fade_from) as f32;
                }
                self.edge = (self.edge - fall).max(0.0);
            }
            let gain = self.volume * self.edge;
            let from = self.ring_index(self.next + index);
            let to = index as usize * self.channels;
            if plain {
                for channel in 0..self.channels {
                    out[to + channel] = self.ring[from + channel] * gain;
                }
            } else {
                self.look_ahead(self.next + index + known);
                let frame = &mut out[to..to + self.channels];
                frame.copy_from_slice(&self.ring[from..from + self.channels]);
                self.shaper.shape(self.next + index, frame, gain);
            }
        }
        if ends {
            self.edge = 0.0;
        }
        let end = take as usize * self.channels;
        self.last.copy_from_slice(&out[end - self.channels..end]);

        match self.spans.back_mut() {
            Some(span)
                if span.device + span.frames == self.written && span.queue + span.frames == self.next =>
            {
                span.frames += take;
            }
            _ => self.spans.push_back(Span { device: self.written, frames: take, queue: self.next }),
        }
        self.next += take;
        self.written += take;
    }

    /// Show the shaper what comes, up to `until` or the last frame there is.
    fn look_ahead(&mut self, until: u64) {
        let volume = self.volume.max(self.volume_target);
        while let Some(frame) = self.shaper.looks_at().filter(|frame| *frame < until.min(self.end)) {
            let at = self.ring_index(frame);
            self.shaper.look(&self.ring[at..at + self.channels], volume);
        }
    }

    /// Drop everything before the device frame that is being heard.
    fn forget_heard(&mut self, heard: u64) {
        while self.spans.front().is_some_and(|span| span.device + span.frames <= heard) {
            self.spans.pop_front();
        }
        self.kept = match self.spans.front() {
            Some(span) => span.queue + heard.saturating_sub(span.device),
            None => self.next,
        };
        while self.segments.get(1).is_some_and(|following| following.start <= self.kept) {
            self.segments.pop_front();
        }
    }

    /// Media time of the frame the device plays now. `None` while that is not sound from the queue.
    pub fn media_time(&self, heard: u64) -> Option<i64> {
        if self.paused {
            return None;
        }
        // At the first frame of a span the device has not moved yet, so nothing is audible.
        let span = self.spans.iter().find(|span| heard > span.device && heard < span.device + span.frames)?;
        let queue = span.queue + (heard - span.device);
        let segment = self.segments.iter().rev().find(|segment| segment.start <= queue)?;
        let frames = (queue - segment.start) as i128;
        let ns = frames * segment.rate_permille as i128 * 1_000_000 / self.rate as i128;
        Some(segment.pts_ns + ns as i64)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const PERIOD: u64 = 480;
    const MS: i64 = 1_000_000;

    /// A stand-in for a WASAPI stream: 30 ms buffer, one request per 10 ms.
    pub struct Device {
        pub played: u64,
        written: u64,
        /// Whether the position runs on while the stream has nothing to play.
        runs_on: bool,
        pub output: Vec<f32>,
    }

    impl Device {
        pub fn new() -> Self {
            Device { played: 0, written: 0, runs_on: false, output: Vec::new() }
        }

        /// Ask the queue for sound, then play for 10 ms.
        pub fn tick(&mut self, queue: &mut SoundQueue) {
            self.written = self.written.max(self.played);
            let waiting = self.written - self.played;
            let channels = queue.channels() as usize;
            let mut out = vec![0.0; (3 * PERIOD - waiting) as usize * channels];
            let fill = DeviceFill { heard: self.played, waiting, period: PERIOD };
            let got = queue.pull(&mut out, fill);
            self.output.extend_from_slice(&out[..got * channels]);
            self.written += got as u64;
            self.played =
                if self.runs_on { self.played + PERIOD } else { (self.played + PERIOD).min(self.written) };
        }

        fn run(&mut self, queue: &mut SoundQueue, ticks: usize) {
            for _ in 0..ticks {
                self.tick(queue);
            }
        }
    }

    fn mono() -> SoundQueue {
        SoundQueue::new(RATE, 1)
    }

    fn sound(ms: usize) -> Vec<f32> {
        vec![0.5; RATE as usize * ms / 1000]
    }

    fn at(queue: &SoundQueue, device: &Device) -> Option<i64> {
        queue.media_time(device.played).map(|ns| ns / MS)
    }

    #[test]
    fn clock_follows_the_frame_being_played() {
        let mut queue = mono();
        let mut device = Device::new();
        assert_eq!(at(&queue, &device), None, "nothing queued");
        queue.push(&sound(500), 10_000 * MS, 1000);
        assert_eq!(at(&queue, &device), None, "queued but not audible yet");
        device.run(&mut queue, 10);
        assert_eq!(at(&queue, &device), Some(10_100));
        device.run(&mut queue, 20);
        assert_eq!(at(&queue, &device), Some(10_300));
    }

    #[test]
    fn a_sound_of_a_moment_is_heard() {
        for (frames, loudest) in [(2, 0.4), (120, 0.45), (240, 0.45), (480, 0.45), (2000, 0.5)] {
            let (mut queue, mut device) = (mono(), Device::new());
            queue.push(&vec![0.5; frames], 0, 1000);
            queue.finish();
            device.run(&mut queue, 10);
            let peak = device.output.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
            assert!(peak >= loudest, "{frames} frames: {peak}");
            assert_eq!(device.output.len(), frames, "and nothing is added to it");
            assert!(device.output.last().unwrap().abs() < 0.02 || frames == 2, "it fades out");
        }
    }

    #[test]
    fn segments_carry_their_own_start_time() {
        let mut queue = mono();
        let mut device = Device::new();
        queue.push(&sound(100), 0, 1000);
        queue.push(&sound(100), 5_000 * MS, 1000);
        device.run(&mut queue, 15);
        assert_eq!(at(&queue, &device), Some(5_050));
    }

    #[test]
    fn a_dry_queue_does_not_shift_the_clock() {
        for runs_on in [false, true] {
            let mut queue = mono();
            let mut device = Device { runs_on, ..Device::new() };
            queue.push(&sound(100), 0, 1000);
            device.run(&mut queue, 40);
            assert_eq!(at(&queue, &device), None, "nothing is audible in the gap");
            queue.push(&sound(200), 100 * MS, 1000);
            device.run(&mut queue, 5);
            assert_eq!(at(&queue, &device), Some(150), "runs_on = {runs_on}");
        }
    }

    #[test]
    fn a_dry_queue_waits_for_a_reserve_before_it_starts_again() {
        let mut queue = mono();
        let mut device = Device::new();
        queue.push(&sound(100), 0, 1000);
        device.run(&mut queue, 20);
        queue.push(&sound(10), 100 * MS, 1000);
        device.run(&mut queue, 2);
        assert_eq!(device.played, device.written, "10 ms alone would only stutter");
        queue.push(&sound(100), 110 * MS, 1000);
        device.run(&mut queue, 3);
        assert_eq!(at(&queue, &device), Some(130));
    }

    #[test]
    fn flush_forgets_the_clock_and_the_sound() {
        let mut queue = mono();
        let mut device = Device::new();
        queue.push(&sound(1000), 0, 1000);
        device.run(&mut queue, 10);
        queue.flush();
        assert_eq!(at(&queue, &device), None);
        queue.push(&sound(500), 60_000 * MS, 1000);
        assert_eq!(at(&queue, &device), None, "what the device still plays is from before the flush");
        device.run(&mut queue, 13);
        // 20 ms from before the flush and 5 ms of decay play first.
        assert_eq!(at(&queue, &device), Some(60_105));
    }

    #[test]
    fn pause_stops_the_clock_and_resume_continues_it() {
        let mut queue = mono();
        let mut device = Device::new();
        queue.push(&sound(1000), 0, 1000);
        device.run(&mut queue, 10);
        let before = at(&queue, &device).unwrap();
        queue.set_paused(true);
        assert_eq!(at(&queue, &device), None);
        device.run(&mut queue, 50);
        assert_eq!(device.played, device.written, "a paused queue hands nothing over");
        assert!(queue.idle());
        queue.set_paused(false);
        device.run(&mut queue, 1);
        let after = at(&queue, &device).unwrap();
        // 20 ms were on the device and 5 ms faded out before the pause, 10 ms played since.
        assert_eq!(after, before + 20 + 5 + 10);
    }

    #[test]
    fn stretched_sound_moves_media_time_at_the_playback_speed() {
        for (rate, expected) in [(2000, 400), (500, 100), (1250, 250)] {
            let mut queue = mono();
            let mut device = Device::new();
            queue.push(&sound(1000), 0, rate);
            device.run(&mut queue, 20);
            assert_eq!(at(&queue, &device), Some(expected), "speed {rate}");
        }
    }

    #[test]
    fn a_change_of_speed_applies_from_the_first_stretched_frame() {
        let mut queue = mono();
        let mut device = Device::new();
        queue.push(&sound(100), 0, 1000);
        queue.push(&sound(500), 100 * MS, 2000);
        device.run(&mut queue, 20);
        assert_eq!(at(&queue, &device), Some(300));
    }

    #[test]
    fn finished_sound_plays_out_and_ends_the_clock() {
        let mut queue = mono();
        let mut device = Device::new();
        queue.push(&sound(20), 0, 1000);
        device.run(&mut queue, 3);
        assert_eq!(device.output.len(), 0, "still waiting for the start amount");
        queue.finish();
        device.run(&mut queue, 1);
        assert_eq!(at(&queue, &device), Some(10));
        device.run(&mut queue, 5);
        assert_eq!(device.output.len(), RATE as usize * 20 / 1000);
        assert_eq!(at(&queue, &device), None, "played out");
    }

    #[test]
    fn a_full_queue_takes_only_what_fits() {
        let mut queue = mono();
        assert_eq!(queue.push(&sound(1000), 0, 1000), 48_000);
        assert_eq!(queue.push(&sound(1000), 1000 * MS, 1000), 24_000);
        assert_eq!(queue.push(&sound(1000), 1500 * MS, 1000), 0);
    }

    #[test]
    fn long_playback_through_the_ring_keeps_samples_and_time() {
        let mut queue = SoundQueue::new(RATE, 2);
        let mut device_frame = 0u64;
        let (mut pushed, mut pulled) = (0u32, 0u32);
        let mut out = vec![0.0f32; 960];
        for _ in 0..1000 {
            let block: Vec<f32> = (pushed..pushed + 480).flat_map(|i| [i as f32, -(i as f32)]).collect();
            assert_eq!(queue.push(&block, pushed as i64 * 1_000_000_000 / RATE as i64, 1000), 480);
            pushed += 480;
            let fill = DeviceFill { heard: device_frame, waiting: 960, period: PERIOD };
            let got = queue.pull(&mut out, fill);
            for frame in out[..got * 2].as_chunks::<2>().0 {
                if pulled > 240 {
                    assert_eq!(*frame, [pulled as f32, -(pulled as f32)]);
                }
                pulled += 1;
            }
            device_frame += got as u64;
        }
        assert!(pulled > 470_000);
    }

    #[test]
    fn a_new_device_continues_with_the_first_unheard_frame() {
        let mut queue = mono();
        let mut device = Device::new();
        queue.push(&sound(1000), 0, 1000);
        device.run(&mut queue, 20);
        assert_eq!(at(&queue, &device), Some(200));
        queue.reopened(Some(device.played));
        let mut second = Device::new();
        assert_eq!(at(&queue, &second), None);
        second.run(&mut queue, 1);
        assert_eq!(at(&queue, &second), Some(210));
    }

    pub fn largest_step(samples: &[f32]) -> f32 {
        samples.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn nothing_that_starts_or_stops_makes_a_click() {
        // A constant signal shows every cut as a step. A 5 ms fade over 0.5 moves 0.0021 per frame.
        let mut queue = mono();
        let mut device = Device::new();
        queue.push(&sound(300), 0, 1000);
        device.run(&mut queue, 10);
        queue.set_paused(true);
        device.run(&mut queue, 10);
        queue.set_paused(false);
        device.run(&mut queue, 5);
        queue.flush();
        device.run(&mut queue, 5);
        queue.push(&sound(100), 0, 1000);
        device.run(&mut queue, 30);
        let mut heard = vec![0.0];
        heard.extend_from_slice(&device.output);
        heard.push(0.0);
        assert!(largest_step(&heard) < 0.006, "step of {}", largest_step(&heard));
    }

    #[test]
    fn a_new_volume_is_reached_smoothly_within_ten_milliseconds() {
        let mut queue = mono();
        let mut device = Device::new();
        queue.push(&sound(500), 0, 1000);
        device.run(&mut queue, 10);
        queue.set_volume(0.0);
        let before = device.output.len();
        device.run(&mut queue, 5);
        let after = &device.output[before..];
        assert!(largest_step(after) <= 0.5 / 480.0 * 1.01);
        assert!(after[482..].iter().all(|&s| s == 0.0), "silent after 10 ms");
        assert!(after[240] > 0.2 && after[240] < 0.3, "halfway after 5 ms");
    }
}
