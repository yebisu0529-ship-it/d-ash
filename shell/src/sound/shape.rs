// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! What happens to sound on its way from the queue to the device: which speaker plays what, the balance, and a boost
//! that never cuts loud parts off.
//!
//! Four times as much would lift the loud parts far beyond what a device can play, so for them the boost becomes smaller,
//! before they begin. That needs no delay: the queue always knows the next 5 ms, because it holds them back for a fade.
//! How the boost follows the sound decides what it does to it:
//!
//! - The smallest boost that any frame of the next 5 ms and the last 25 ms allows is the one that counts. So it stands
//!   still while a tone goes on, down to 20 Hz, and does not bend it.
//! - It recovers within a tenth of a second, so that a single bang is over soon. While loud parts follow each other
//!   closely, a slow memory keeps it down, so that it does not go up and down with every beat.
//! - The average of 5 ms of that is what the sound gets. Each of these values is allowed for all frames that it touches,
//!   so the result is as well, and it never jumps.

use std::collections::VecDeque;
use std::time::Duration;

/// Just below the loudest a device can play. Above this Windows has a limiter of its own, which is less careful.
const CEILING: f32 = 0.98;
const HOLD: Duration = Duration::from_millis(25);
const RECOVER: Duration = Duration::from_millis(80);
/// How the slow memory learns that it is loud all the time, and forgets it again.
const LEARN: Duration = Duration::from_millis(500);
const FORGET: Duration = Duration::from_secs(2);
/// 1.0 in whole numbers, whose sum stays exact however long a film is.
const ONE: u32 = 1 << 28;

/// Which channel is heard. With more than two speakers this is about each pair of them, front, side and back. The middle
/// and the bass stay as they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channels {
    #[default]
    AsTheyAre,
    /// Both speakers play both.
    Mono,
    Swapped,
    /// Both speakers play the left channel, for films with a language on each side.
    LeftOnly,
    RightOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Permille, 1000 to 4000.
    pub boost: u32,
    /// From -1000, only the left speakers, to 1000, only the right ones.
    pub balance: i32,
    pub channels: Channels,
}

impl Default for Shape {
    fn default() -> Self {
        Shape { boost: 1000, balance: 0, channels: Channels::AsTheyAre }
    }
}

/// How the two speakers of a pair are fed: left from left, left from right, right from left, right from right.
type Mix = [f32; 4];
const PLAIN: Mix = [1.0, 0.0, 0.0, 1.0];

impl Shape {
    fn mix(self) -> Mix {
        let [a, b, c, d] = match self.channels {
            Channels::AsTheyAre => PLAIN,
            Channels::Mono => [0.5; 4],
            Channels::Swapped => [0.0, 1.0, 1.0, 0.0],
            Channels::LeftOnly => [1.0, 0.0, 1.0, 0.0],
            Channels::RightOnly => [0.0, 1.0, 0.0, 1.0],
        };
        // The same law as for the volume.
        let side = |toward: i32| {
            let level = 1.0 - toward.clamp(0, 1000) as f32 / 1000.0;
            level * level
        };
        let (left, right) = (side(self.balance), side(-self.balance));
        [a * left, b * left, c * right, d * right]
    }
}

/// Left and right speakers in the usual order of channels.
fn pairs(channels: usize) -> &'static [(usize, usize)] {
    match channels {
        0 | 1 => &[],
        4 => &[(0, 1), (2, 3)],
        5 => &[(0, 1), (3, 4)],
        6 => &[(0, 1), (4, 5)],
        7 => &[(0, 1), (5, 6)],
        8 => &[(0, 1), (4, 5), (6, 7)],
        _ => &[(0, 1)],
    }
}

pub struct Shaper {
    pairs: &'static [(usize, usize)],
    /// Frames that a change of the channels takes, because a jump would be a click.
    change: u32,
    mix: Mix,
    wanted: Mix,
    step: Mix,
    steps_left: u32,
    limiter: Limiter,
}

impl Shaper {
    /// `look` is how many frames are known in advance, `change` how many a change takes.
    pub fn new(rate: u32, channels: usize, look: usize, change: u32) -> Shaper {
        Shaper {
            pairs: pairs(channels),
            change: change.max(1),
            mix: PLAIN,
            wanted: PLAIN,
            step: [0.0; 4],
            steps_left: 0,
            limiter: Limiter::new(rate, look.max(1)),
        }
    }

    /// Every sample passes as it is.
    pub fn is_plain(&self) -> bool {
        !self.limiter.works && self.steps_left == 0 && self.mix == PLAIN
    }

    pub fn set(&mut self, shape: Shape) {
        self.limiter.set(shape.boost.clamp(1000, 4000) as f32 / 1000.0);
        let wanted = shape.mix();
        if wanted != self.wanted {
            self.wanted = wanted;
            self.steps_left = self.change;
            self.step = std::array::from_fn(|n| (wanted[n] - self.mix[n]) / self.change as f32);
        }
    }

    /// Sound begins after silence. Nothing that was before matters, and nobody hears a jump.
    pub fn begin(&mut self, frame: u64) {
        self.mix = self.wanted;
        self.steps_left = 0;
        self.limiter.begin(frame);
    }

    /// Frames from this one on have to be looked at once more, because they will be louder than it seemed.
    pub fn look_again(&mut self, frame: u64) {
        self.limiter.look_again(frame);
    }

    /// The next frame to look at. Before a frame is shaped, as many as `new` was told have to be looked at, or all there
    /// are.
    pub fn looks_at(&self) -> Option<u64> {
        self.limiter.watches().then_some(self.limiter.seen)
    }

    pub fn look(&mut self, samples: &[f32], volume: f32) {
        let loudest = |mix: &Mix| {
            let paired = self.pairs.iter().map(|&(l, r)| {
                let (l, r) = (samples[l], samples[r]);
                (mix[0] * l + mix[1] * r).abs().max((mix[2] * l + mix[3] * r).abs())
            });
            let alone = (0..samples.len()).filter(|n| !self.pairs.iter().any(|&(l, r)| l == *n || r == *n));
            paired.chain(alone.map(|n| samples[n].abs())).fold(0.0, f32::max)
        };
        let loudest = if self.steps_left > 0 {
            loudest(&self.wanted).max(loudest(&self.mix))
        } else {
            loudest(&self.wanted)
        };
        self.limiter.look(loudest * volume);
    }

    /// Bring one frame into shape and to its volume.
    pub fn shape(&mut self, frame: u64, samples: &mut [f32], gain: f32) {
        if self.steps_left > 0 {
            self.steps_left -= 1;
            self.mix = std::array::from_fn(|n| self.mix[n] + self.step[n]);
            if self.steps_left == 0 {
                self.mix = self.wanted;
            }
        }
        if self.mix != PLAIN {
            for &(l, r) in self.pairs {
                let (left, right) = (samples[l], samples[r]);
                samples[l] = self.mix[0] * left + self.mix[1] * right;
                samples[r] = self.mix[2] * left + self.mix[3] * right;
            }
        }
        if self.limiter.works {
            let boost = self.limiter.boost_for(frame);
            samples.iter_mut().for_each(|sample| *sample = rounded(*sample * gain * boost));
        } else {
            samples.iter_mut().for_each(|sample| *sample *= gain);
        }
    }
}

/// For the few frames of a sudden change that nobody could see coming: above the ceiling it gets steadily harder to get
/// louder, and never as loud as 1. What a broken file brings that is no number is silence.
fn rounded(sample: f32) -> f32 {
    let above = sample.abs() - CEILING;
    if above <= 0.0 {
        return sample;
    }
    if !above.is_finite() {
        return 0.0;
    }
    const ROOM: f32 = 1.0 - CEILING;
    (CEILING + ROOM * above / (above + ROOM)).copysign(sample)
}

struct Limiter {
    boost: f32,
    /// The boost has an effect, or its end is not over yet.
    works: bool,
    look: usize,
    hold: u64,
    recover: f64,
    learn: f64,
    forget: f64,
    /// The next frame to look at.
    seen: u64,
    /// The frames that allow less than all that follow them, and how much they allow.
    limits: VecDeque<(u64, f32)>,
    quick: f64,
    slow: f64,
    /// The last values, in parts of [`ONE`], and their sum.
    recent: VecDeque<u32>,
    sum: u64,
}

impl Limiter {
    fn new(rate: u32, look: usize) -> Limiter {
        let share = |time: Duration| -(-1.0 / (rate as f64 * time.as_secs_f64())).exp_m1();
        Limiter {
            boost: 1.0,
            works: false,
            look,
            hold: (rate as f64 * HOLD.as_secs_f64()) as u64,
            recover: share(RECOVER),
            learn: share(LEARN),
            forget: share(FORGET),
            seen: 0,
            limits: VecDeque::new(),
            quick: 1.0,
            slow: 1.0,
            recent: VecDeque::with_capacity(look),
            sum: 0,
        }
    }

    fn watches(&self) -> bool {
        self.boost > 1.0
    }

    fn set(&mut self, boost: f32) {
        if boost == self.boost {
            return;
        }
        if !self.works {
            // So far every value was 1.
            self.recent = std::iter::repeat_n(ONE, self.look).collect();
            self.sum = self.look as u64 * ONE as u64;
        }
        (self.boost, self.quick, self.slow, self.works) = (boost, boost as f64, boost as f64, true);
        if !self.watches() {
            self.limits.clear();
        }
    }

    fn begin(&mut self, frame: u64) {
        (self.quick, self.slow, self.works) = (self.boost as f64, self.boost as f64, self.watches());
        self.limits.clear();
        self.seen = frame;
        self.recent.clear();
        self.sum = 0;
    }

    fn look_again(&mut self, frame: u64) {
        self.limits.retain(|(at, _)| *at < frame);
        self.seen = frame;
    }

    fn look(&mut self, loudness: f32) {
        let audible = loudness > 0.0 && loudness.is_finite();
        let allows = if audible { CEILING / loudness } else { f32::INFINITY };
        while self.limits.back().is_some_and(|(_, other)| *other >= allows) {
            self.limits.pop_back();
        }
        self.limits.push_back((self.seen, allows));
        self.seen += 1;
    }

    fn boost_for(&mut self, frame: u64) -> f32 {
        while self.limits.front().is_some_and(|(at, _)| at + self.hold < frame) {
            self.limits.pop_front();
        }
        let allowed = self.limits.front().map_or(self.boost, |(_, allows)| allows.min(self.boost)) as f64;
        self.quick = allowed.min(self.quick + (allowed - self.quick) * self.recover);
        let speed = if self.quick < self.slow { self.learn } else { self.forget };
        self.slow += (self.quick - self.slow) * speed;

        let value = (self.quick.min(self.slow) * ONE as f64) as u32;
        if self.recent.len() == self.look {
            self.sum -= self.recent.pop_front().unwrap_or(0) as u64;
        }
        self.recent.push_back(value);
        self.sum += value as u64;
        let all_ones = self.recent.len() as u64 * ONE as u64;
        if !self.watches() && self.sum == all_ones {
            self.works = false;
        }
        (self.sum as f64 / all_ones as f64) as f32
    }
}

/// What the device gets, through the queue as in the player.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::queue::SoundQueue;
    use crate::sound::queue::tests::{Device, largest_step};
    use std::f32::consts::TAU;

    const RATE: u32 = 48_000;
    /// Frames of the fade at both ends.
    const FADE: usize = 240;

    fn boost(boost: u32) -> Shape {
        Shape { boost, ..Shape::default() }
    }

    /// Play all of it, and let `during` change something before every 10 ms.
    fn play(channels: usize, samples: &[f32], mut during: impl FnMut(usize, &mut SoundQueue)) -> Vec<f32> {
        let mut queue = SoundQueue::new(RATE, channels as u32);
        let (mut device, mut pushed) = (Device::new(), 0);
        for tick in 0.. {
            during(tick, &mut queue);
            pushed += queue.push(&samples[pushed..], 0, 1000) as usize * channels;
            if pushed == samples.len() {
                queue.finish();
            }
            let before = device.output.len();
            device.tick(&mut queue);
            if pushed == samples.len() && device.output.len() == before && !queue.paused() {
                break;
            }
        }
        device.output
    }

    fn shaped(channels: usize, samples: &[f32], shape: Shape) -> Vec<f32> {
        play(channels, samples, |tick, queue| {
            if tick == 0 {
                queue.set_shape(shape);
            }
        })
    }

    fn tone(hertz: f32, level: f32, seconds: f32) -> Vec<f32> {
        // Whole periods and exact phases, however long it is.
        let period = RATE as f32 / hertz;
        let frames = (seconds * RATE as f32) as usize;
        (0..frames).map(|n| level * (TAU * (n as f32 % period) / period).sin()).collect()
    }

    /// Any numbers, but the same every time.
    fn noise(level: f32, frames: usize) -> Vec<f32> {
        let mut state = 1u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
        };
        (0..frames).map(|_| next()).collect()
    }

    fn loudest(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |loudest, sample| loudest.max(sample.abs()))
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|sample| sample.to_bits()).collect()
    }

    #[test]
    fn nothing_changes_unless_somebody_wants_it() {
        // Louder than full scale, as decoders deliver it now and then.
        let source = noise(1.3, RATE as usize);
        let middle = FADE..source.len() - FADE;
        let plain = shaped(1, &source, Shape::default());
        assert!(bits(&plain[middle.clone()]) == bits(&source[middle]));

        // The boost was tried, and is off again.
        let tried = play(1, &source, |tick, queue| match tick {
            10 => queue.set_shape(boost(4000)),
            30 => queue.set_shape(Shape::default()),
            _ => {}
        });
        // At most 30 ms were on the device at that moment, and 5 ms go back to normal.
        let after = 30 * 480 + 1440 + FADE..source.len() - FADE;
        assert!(bits(&tried[after.clone()]) == bits(&source[after]));
        assert!(bits(&tried[FADE..4800]) == bits(&source[FADE..4800]));
    }

    #[test]
    fn quiet_sound_gets_all_of_the_boost_and_loud_sound_is_never_cut() {
        let quiet = noise(0.2, 24_000);
        let four = shaped(1, &quiet, boost(4000));
        let expected: Vec<f32> = quiet.iter().map(|sample| sample * 4.0).collect();
        assert!(four[FADE..23_000] == expected[FADE..23_000]);
        for source in [noise(1.0, 48_000), noise(2.5, 48_000), tone(60.0, 1.0, 1.0), vec![1.0; 48_000]] {
            for permille in [1250, 2000, 4000] {
                let loud = loudest(&shaped(1, &source, boost(permille)));
                assert!((0.9..=0.9801).contains(&loud), "{permille}: {loud}");
            }
        }
    }

    /// The part of a tone that is not the tone itself, in proportion to it.
    fn bent(samples: &[f32], hertz: f32) -> f32 {
        let angle = |n: usize| TAU as f64 * hertz as f64 * n as f64 / RATE as f64;
        let sum = |wave: fn(f64) -> f64| -> f64 {
            samples.iter().enumerate().map(|(n, sample)| *sample as f64 * wave(angle(n))).sum()
        };
        let half = samples.len() as f64 / 2.0;
        let (sine, cosine) = (sum(f64::sin) / half, sum(f64::cos) / half);
        let rest = samples
            .iter()
            .enumerate()
            .map(|(n, sample)| (*sample as f64 - sine * angle(n).sin() - cosine * angle(n).cos()).powi(2));
        (rest.sum::<f64>() / half / (sine * sine + cosine * cosine)).sqrt() as f32
    }

    #[test]
    fn a_loud_tone_stays_a_clean_tone() {
        for hertz in [25.0, 100.0, 440.0, 8000.0] {
            let four = shaped(1, &tone(hertz, 1.0, 2.0), boost(4000));
            let bent = bent(&four[48_000..86_400], hertz);
            assert!(bent < 0.0005, "{hertz} Hz: {bent}");
        }
    }

    /// How much louder a steady quiet tone is made around this moment.
    fn gain(samples: &[f32], second: f32, level: f32) -> f32 {
        let at = (second * RATE as f32) as usize;
        loudest(&samples[at..at + 48]) / level
    }

    #[test]
    fn a_single_bang_is_over_soon() {
        let mut film = tone(1000.0, 0.03, 3.0);
        film[48_000..49_440].copy_from_slice(&noise(1.0, 1440));
        let four = shaped(1, &film, boost(4000));
        let gain = |second| gain(&four, second, 0.03);
        assert!(gain(0.99) > 3.99, "it does not begin early");
        assert!(gain(1.23) > 3.2, "a fifth of a second later: {}", gain(1.23));
        assert!(gain(2.9) > 3.6);
    }

    #[test]
    fn dense_sound_does_not_make_the_quiet_parts_pump() {
        // A beat of 40 ms four times a second.
        let mut film = tone(1000.0, 0.03, 6.0);
        for beat in 0..24 {
            film[beat * 12_000..][..1920].copy_from_slice(&noise(1.0, 1920));
        }
        let four = shaped(1, &film, boost(4000));
        let after_beat = |beat: usize| gain(&four, beat as f32 * 0.25 + 0.24, 0.03);
        assert!(after_beat(0) > 1.4 * after_beat(20), "{} and {}", after_beat(0), after_beat(20));
        assert!(after_beat(20) > 1.2, "still louder than without a boost");
    }

    #[test]
    fn no_change_is_heard_as_a_click() {
        let steady: Vec<f32> = [0.2, -0.1].repeat(48_000);
        let swapped = Shape { channels: Channels::Swapped, ..Shape::default() };
        let changes = [
            boost(4000),
            boost(1000),
            swapped,
            Shape { balance: 1000, ..swapped },
            Shape { boost: 2000, balance: -1000, channels: Channels::Mono },
            Shape::default(),
        ];
        let heard = play(2, &steady, |tick, queue| {
            if tick % 7 == 5 && tick / 7 < changes.len() {
                queue.set_shape(changes[tick / 7]);
            }
        });
        for side in 0..2 {
            let side: Vec<f32> = heard.iter().skip(side).step_by(2).copied().collect();
            // Three times as loud within 5 ms.
            assert!(largest_step(&side) < 0.6 / 240.0 * 1.05, "{}", largest_step(&side));
        }
    }

    #[test]
    fn sudden_changes_never_reach_full_scale() {
        let source = noise(1.0, 96_000);
        let heard = play(1, &source, |tick, queue| match tick {
            0 => {
                queue.set_volume(0.25);
                queue.set_shape(boost(4000));
            }
            40 => queue.set_volume(1.0),
            60 => queue.set_paused(true),
            70 => queue.set_paused(false),
            90 => queue.set_shape(boost(1250)),
            100 => queue.set_shape(boost(4000)),
            _ => {}
        });
        assert!(heard.len() > 90_000);
        assert!(loudest(&heard) < 1.0, "{}", loudest(&heard));
    }

    /// The volume can jump further than the boost could follow. What is left of that is rounded, not cut.
    #[test]
    fn a_sudden_volume_does_not_bend_a_loud_tone() {
        let source = tone(440.0, 1.0, 1.0);
        let heard = play(1, &source, |tick, queue| match tick {
            0 => {
                queue.set_volume(0.25);
                queue.set_shape(boost(4000));
            }
            40 => queue.set_volume(1.0),
            _ => {}
        });
        // How much each frame is turned up, where that can be seen, and how much that changes from one to the next.
        let gains =
            heard.iter().zip(&source).map(|(heard, sound)| (sound.abs() > 0.3).then(|| heard / sound));
        let gains: Vec<Option<f32>> = gains.skip(FADE).take(40_000).collect();
        let steps = gains.windows(2).filter_map(|pair| Some((pair[1]? / pair[0]? - 1.0).abs()));
        let largest = steps.fold(0.0, f32::max);
        assert!(largest < 0.03, "{largest}");
        assert!((0.98..1.0).contains(&loudest(&heard)), "{}", loudest(&heard));
    }

    /// The limiter has already looked at it when the volume changes.
    #[test]
    fn a_bang_right_after_a_change_of_the_volume_is_not_cut() {
        let mut film = vec![0.01; 48_000];
        // 4 ms after the last frame that the device has got before the 40th request.
        film[1440 + 39 * 480 + 192] = 1.0;
        let heard = play(1, &film, |tick, queue| match tick {
            0 => {
                queue.set_volume(0.25);
                queue.set_shape(boost(4000));
            }
            40 => queue.set_volume(1.0),
            _ => {}
        });
        assert!((0.5..CEILING).contains(&loudest(&heard)), "{}", loudest(&heard));
    }

    #[test]
    fn a_new_device_begins_in_the_middle_of_loud_sound() {
        let mut queue = SoundQueue::new(RATE, 1);
        queue.set_shape(boost(4000));
        queue.push(&tone(440.0, 1.0, 1.0), 0, 1000);
        let (mut first, mut second) = (Device::new(), Device::new());
        (0..20).for_each(|_| first.tick(&mut queue));
        queue.reopened(Some(first.played));
        (0..20).for_each(|_| second.tick(&mut queue));
        assert!((0.9..=0.9801).contains(&loudest(&second.output)), "{}", loudest(&second.output));
    }

    /// What the volume leaves free is there for the boost.
    #[test]
    fn a_low_volume_makes_room_for_the_boost() {
        let source = tone(440.0, 1.0, 1.0);
        let heard = play(1, &source, |tick, queue| {
            if tick == 0 {
                queue.set_volume(0.2);
                queue.set_shape(boost(4000));
            }
        });
        let expected: Vec<f32> = source.iter().map(|sample| sample * 0.2 * 4.0).collect();
        assert!(heard[FADE..40_000] == expected[FADE..40_000]);
    }

    /// The last frame of a second of the same frame.
    fn steady(frame: &[f32], shape: Shape) -> Vec<f32> {
        let heard = shaped(frame.len(), &frame.repeat(24_000), shape);
        heard[12_000 * frame.len()..][..frame.len()].to_vec()
    }

    #[test]
    fn channels_and_balance_do_what_they_say() {
        let frame = [0.5, 0.25];
        let channels = |channels| steady(&frame, Shape { channels, ..Shape::default() });
        assert_eq!(channels(Channels::Mono), [0.375, 0.375]);
        assert_eq!(channels(Channels::Swapped), [0.25, 0.5]);
        assert_eq!(channels(Channels::LeftOnly), [0.5, 0.5]);
        assert_eq!(channels(Channels::RightOnly), [0.25, 0.25]);
        let balance = |balance| steady(&frame, Shape { balance, ..Shape::default() });
        assert_eq!(balance(-1000), [0.5, 0.0]);
        assert_eq!(balance(1000), [0.0, 0.25]);
        assert_eq!(balance(500), [0.125, 0.25]);
        assert_eq!(balance(i32::MIN + 1), [0.5, 0.0], "not further than all the way");
        let all = Shape { boost: 2000, balance: 1000, channels: Channels::LeftOnly };
        let [left, right] = steady(&frame, all)[..] else { panic!() };
        assert_eq!(left, 0.0, "the balance is about speakers, not channels");
        assert!((right - 0.98).abs() < 0.001, "{right}");
    }

    #[test]
    fn with_more_speakers_each_pair_changes_and_the_middle_stays() {
        // Front, middle, bass, back.
        let frame = [0.5, 0.25, 0.75, 0.125, 0.0, 0.5];
        let channels = |channels| steady(&frame, Shape { channels, ..Shape::default() });
        assert_eq!(channels(Channels::Swapped), [0.25, 0.5, 0.75, 0.125, 0.5, 0.0]);
        assert_eq!(channels(Channels::Mono), [0.375, 0.375, 0.75, 0.125, 0.25, 0.25]);
        assert_eq!(channels(Channels::LeftOnly), [0.5, 0.5, 0.75, 0.125, 0.0, 0.0]);
        let left = steady(&frame, Shape { balance: -1000, ..Shape::default() });
        assert_eq!(left, [0.5, 0.0, 0.75, 0.125, 0.0, 0.0]);
        // One speaker has nothing to change, and the loudest speaker decides about the boost of all.
        assert_eq!(
            steady(&[0.5], Shape { balance: 1000, channels: Channels::Mono, ..Shape::default() }),
            [0.5]
        );
        let boosted = steady(&frame, boost(2000));
        for (sample, before) in boosted.iter().zip(frame) {
            assert!((sample - before * 0.98 / 0.75).abs() < 0.001, "{boosted:?}");
        }
    }

    #[test]
    fn the_clock_and_every_sample_are_where_they_were() {
        let mut film = vec![0.0; 48_000];
        film[30_000] = 0.1;
        let everything = Shape { boost: 4000, balance: 200, channels: Channels::Mono };
        let heard = shaped(1, &film, everything);
        assert_eq!(heard.iter().position(|sample| *sample != 0.0), Some(30_000));

        let (mut plain, mut shaped) = (SoundQueue::new(RATE, 2), SoundQueue::new(RATE, 2));
        shaped.set_shape(everything);
        let (mut one, mut other) = (Device::new(), Device::new());
        for tick in 0..200i64 {
            let block = noise(1.0, 960);
            for queue in [&mut plain, &mut shaped] {
                assert_eq!(queue.push(&block, tick * 10_000_000, 1000), 480);
            }
            one.tick(&mut plain);
            other.tick(&mut shaped);
            assert_eq!(plain.media_time(one.played), shaped.media_time(other.played), "tick {tick}");
        }
    }

    #[test]
    fn a_broken_sample_does_not_silence_what_follows() {
        let mut film = vec![0.1; 48_000];
        (film[12_000], film[12_001], film[12_002]) = (f32::NAN, f32::INFINITY, f32::NEG_INFINITY);
        let heard = shaped(1, &film, boost(2000));
        assert_eq!(heard[12_000..12_004], [0.0, 0.0, 0.0, 0.2]);
        assert!(heard[12_003..40_000].iter().all(|sample| *sample == 0.2));
    }
}
