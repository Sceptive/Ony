// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The pieces every sound is made of: oscillators, noise, an envelope and a filter. Plain
//! arithmetic on `f32`, with no allocation, so the audio thread can run it.

use std::f32::consts::TAU;

/// The shape of an oscillator's wave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wave {
    Sine,
    Triangle,
    /// A pulse whose high part is this share of the period: 0.5 is a square.
    Pulse(f32),
    /// Sine harmonics at set levels: (harmonic, level against the fundamental). Scaled so the
    /// sum stays within full scale.
    Harmonics(&'static [(u8, f32)]),
}

/// A wave at a frequency, kept as its phase, 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Osc {
    phase: f32,
}

impl Osc {
    /// The next sample, from -1 to 1, of `wave` at `hz` for a stream at `rate`.
    pub fn next(&mut self, wave: Wave, hz: f32, rate: f32) -> f32 {
        let p = self.phase;
        self.phase = (p + hz / rate).fract();
        match wave {
            Wave::Sine => (p * TAU).sin(),
            Wave::Triangle => 1.0 - 4.0 * (p - 0.5).abs(),
            Wave::Pulse(duty) => {
                if p < duty.clamp(0.05, 0.95) {
                    1.0
                } else {
                    -1.0
                }
            }
            Wave::Harmonics(parts) => {
                let (mut sum, mut most) = (0.0, 0.0);
                for &(k, level) in parts {
                    sum += level * (p * TAU * f32::from(k)).sin();
                    most += level.abs();
                }
                sum / f32::max(most, 1e-6)
            }
        }
    }
}

/// White noise, from a fixed seed: the same seed gives the same noise, which the tests need.
#[derive(Clone, Copy, Debug)]
pub struct Noise {
    state: u32,
}

impl Noise {
    pub fn new(seed: u32) -> Noise {
        Noise { state: seed.max(1) }
    }

    /// The next sample, from -1 to 1 (xorshift32).
    pub fn next(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// A number from 0 to 1.
    pub fn unit(&mut self) -> f32 {
        (self.next() + 1.0) * 0.5
    }
}

/// How loud a sound is over its life: a straight rise over `attack` seconds, then a fall to
/// silence over `decay` seconds. With `tau` 0 the fall is a squared curve; otherwise it falls
/// evenly in decibels, by a factor of e every `tau` seconds, as a struck thing dies away, and
/// fades out over its last moments so that it ends without a click.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Envelope {
    pub attack: f32,
    pub decay: f32,
    pub tau: f32,
}

impl Envelope {
    /// The level at `t` seconds into the sound; `None` once it is over.
    pub fn level(&self, t: f32) -> Option<f32> {
        if t < self.attack {
            return Some(t / self.attack.max(1e-6));
        }
        let since = t - self.attack;
        let into = since / self.decay.max(1e-6);
        if into >= 1.0 {
            return None;
        }
        if self.tau > 0.0 {
            let fade = (self.decay * 0.3).clamp(1e-6, 0.015);
            let last = ((self.decay - since) / fade).min(1.0);
            return Some((-since / self.tau).exp() * last);
        }
        let left = 1.0 - into;
        Some(left * left)
    }

    pub fn length(&self) -> f32 {
        self.attack + self.decay
    }
}

/// A one-pole low-pass filter: lets through what is below `hz`, and softens what is above.
#[derive(Clone, Copy, Debug, Default)]
pub struct LowPass {
    last: f32,
}

impl LowPass {
    pub fn next(&mut self, input: f32, hz: f32, rate: f32) -> f32 {
        let a = 1.0 - (-TAU * hz.clamp(10.0, rate * 0.45) / rate).exp();
        self.last += a * (input - self.last);
        self.last
    }
}

/// A value that moves towards a target over about `seconds`, so that changes do not click.
#[derive(Clone, Copy, Debug)]
pub struct Smooth {
    pub value: f32,
    pub target: f32,
}

impl Smooth {
    pub fn new(value: f32) -> Smooth {
        Smooth { value, target: value }
    }

    pub fn next(&mut self, seconds: f32, rate: f32) -> f32 {
        let a = 1.0 - (-1.0 / (seconds.max(1e-4) * rate)).exp();
        self.value += a * (self.target - self.value);
        self.value
    }
}

/// A frequency from a MIDI note number (69 is A at 440 Hz).
pub fn note_hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wave_stays_within_full_scale_and_repeats_at_its_frequency() {
        for wave in [Wave::Sine, Wave::Triangle, Wave::Pulse(0.5), Wave::Pulse(0.25)] {
            let mut osc = Osc::default();
            let first: Vec<f32> = (0..100).map(|_| osc.next(wave, 480.0, 48_000.0)).collect();
            assert!(first.iter().all(|s| (-1.0..=1.0).contains(s)), "{wave:?}");
            // 480 Hz at 48 kHz: a period is 100 samples, so the next 100 are the same.
            let again: Vec<f32> = (0..100).map(|_| osc.next(wave, 480.0, 48_000.0)).collect();
            // The phase adds up in f32, so a pulse's edge may move by a sample.
            let differ = first.iter().zip(&again).filter(|(a, b)| (*a - *b).abs() > 1e-3).count();
            assert!(differ <= 2, "{wave:?}: {differ} of 100 samples differ");
        }
    }

    #[test]
    fn a_pulse_spends_its_duty_high() {
        let mut osc = Osc::default();
        let high = (0..1000).filter(|_| osc.next(Wave::Pulse(0.25), 480.0, 48_000.0) > 0.0).count();
        assert!((240..=260).contains(&high), "{high} of 1000");
    }

    #[test]
    fn noise_is_the_same_from_the_same_seed_and_spread_over_the_range() {
        let a: Vec<f32> = {
            let mut n = Noise::new(7);
            (0..10_000).map(|_| n.next()).collect()
        };
        let b: Vec<f32> = {
            let mut n = Noise::new(7);
            (0..10_000).map(|_| n.next()).collect()
        };
        assert_eq!(a, b);
        let mean = a.iter().sum::<f32>() / a.len() as f32;
        assert!(mean.abs() < 0.05, "mean {mean}");
        assert!(a.iter().any(|s| *s > 0.9) && a.iter().any(|s| *s < -0.9));
    }

    #[test]
    fn an_envelope_rises_falls_and_ends() {
        let e = Envelope { attack: 0.01, decay: 0.1, tau: 0.0 };
        assert_eq!(e.level(0.0), Some(0.0));
        assert!((e.level(0.01).unwrap() - 1.0).abs() < 1e-3);
        assert!(e.level(0.06).unwrap() < e.level(0.02).unwrap());
        assert_eq!(e.level(0.111), None);
    }

    #[test]
    fn an_even_decay_falls_the_same_decibels_every_millisecond_and_ends_quietly() {
        let e = Envelope { attack: 0.001, decay: 0.05, tau: 0.005 };
        let db = |t: f32| 20.0 * e.level(t).unwrap().log10();
        let per_ms = [db(0.005) - db(0.004), db(0.015) - db(0.014), db(0.025) - db(0.024)];
        for d in per_ms {
            assert!((d - per_ms[0]).abs() < 0.05, "{per_ms:?}");
        }
        assert!((per_ms[0] + 8.686 * 0.001 / 0.005).abs() < 0.05, "{}", per_ms[0]);
        assert!(e.level(0.0509).unwrap() < 1e-4, "fades out at the end");
        assert_eq!(e.level(0.052), None);
    }

    #[test]
    fn harmonics_are_where_they_are_asked_for() {
        const PARTS: [(u8, f32); 2] = [(1, 1.0), (3, 0.25)];
        let mut osc = Osc::default();
        let out: Vec<f32> = (0..4800).map(|_| osc.next(Wave::Harmonics(&PARTS), 480.0, 48_000.0)).collect();
        assert!(out.iter().all(|s| s.abs() <= 1.0));
        let at = |hz: f32| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, s) in out.iter().enumerate() {
                let a = TAU * hz * i as f32 / 48_000.0;
                re += s * a.cos();
                im += s * a.sin();
            }
            (re * re + im * im).sqrt()
        };
        let ratio = at(1440.0) / at(480.0);
        assert!((ratio - 0.25).abs() < 0.01, "third at {ratio} of the fundamental");
        assert!(at(960.0) / at(480.0) < 0.01, "no second");
    }

    #[test]
    fn the_low_pass_lets_a_low_tone_through_and_softens_a_high_one() {
        let rms = |hz: f32| {
            let (mut osc, mut lp) = (Osc::default(), LowPass::default());
            let out: Vec<f32> =
                (0..48_000).map(|_| lp.next(osc.next(Wave::Sine, hz, 48_000.0), 500.0, 48_000.0)).collect();
            (out[24_000..].iter().map(|s| s * s).sum::<f32>() / 24_000.0).sqrt()
        };
        assert!(rms(100.0) > 0.6, "100 Hz: {}", rms(100.0));
        assert!(rms(8_000.0) < 0.1, "8 kHz: {}", rms(8_000.0));
    }

    #[test]
    fn notes_are_tuned_to_a_440() {
        assert!((note_hz(69.0) - 440.0).abs() < 1e-3);
        assert!((note_hz(81.0) - 880.0).abs() < 1e-2);
        assert!((note_hz(60.0) - 261.63).abs() < 0.01);
    }
}
