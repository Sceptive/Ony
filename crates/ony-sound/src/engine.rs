// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! What runs on the audio thread: the sounds playing and the mix. It takes its
//! orders from a fixed-size queue and never waits, locks or allocates while it renders.

use std::sync::Arc;

use crossbeam_queue::ArrayQueue;

use crate::effects::{Style, Voice};
use crate::music::{Mood, Music};
use crate::synth::{Noise, Smooth};
use crate::Command;

/// Sounds playing at once, at most; one more is not played.
pub const VOICES: usize = 32;
/// Samples rendered at a time, in a buffer made once.
const BLOCK: usize = 1024;
/// Seconds the music takes to fade in or out.
const MUSIC_FADE: f32 = 1.5;

pub struct Engine {
    rate: f32,
    queue: Arc<ArrayQueue<Command>>,
    voices: [Option<Voice>; VOICES],
    style: Style,
    effects: Smooth,
    /// 0 when muted, 1 when not.
    master: Smooth,
    music: Music,
    /// 1 while the music is heard, 0 while it is not; between, it fades in a straight line.
    music_on: f32,
    music_wanted: bool,
    music_gain: Smooth,
    /// For the small changes of pitch between ticks, and the voices' noise.
    random: Noise,
    block: Box<[f32; BLOCK]>,
}

impl Engine {
    pub fn new(rate: f32, queue: Arc<ArrayQueue<Command>>) -> Engine {
        Engine {
            rate,
            queue,
            voices: [None; VOICES],
            style: Style::default(),
            effects: Smooth::new(gain(0.5)),
            master: Smooth::new(1.0),
            random: Noise::new(0xc0ffee),
            music: Music::new(rate, Mood::default(), 1),
            music_on: 0.0,
            music_wanted: false,
            music_gain: Smooth::new(gain(0.3)),
            block: Box::new([0.0; BLOCK]),
        }
    }

    /// Sounds playing now.
    pub fn playing(&self) -> usize {
        self.voices.iter().flatten().count()
    }

    fn take_orders(&mut self) {
        while let Some(c) = self.queue.pop() {
            match c {
                Command::Play { effect, after } => {
                    let Some(slot) = self.voices.iter_mut().find(|v| v.is_none()) else { continue };
                    let pitch = 0.94 + 0.12 * self.random.unit();
                    let seed = (self.random.unit() * u32::MAX as f32) as u32;
                    *slot = Some(Voice::new(effect, self.style, pitch, after.as_secs_f32(), 1.0, seed));
                }
                Command::Style(style) => self.style = style,
                Command::EffectsVolume(v) => self.effects.target = gain(v),
                Command::Mute(on) => self.master.target = if on { 0.0 } else { 1.0 },
                Command::Music { mood, seed } => self.music.set_piece(mood, seed),
                Command::MusicPlaying(on) => self.music_wanted = on,
                Command::MusicPreview(on) => self.music.set_preview(on),
                Command::MusicVolume(v) => self.music_gain.target = gain(v),
                Command::Shown { chars, seconds } => self.music.shown(chars, seconds),
            }
        }
    }

    /// Fills `out`, `channels` samples a frame, with the same sound in every channel.
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        self.render_with(out.len(), channels, |i, s| out[i] = s);
    }

    /// As [`Engine::render`], into any sample type, through `write(index, sample)`.
    pub fn render_with(&mut self, len: usize, channels: usize, mut write: impl FnMut(usize, f32)) {
        self.take_orders();
        let channels = channels.max(1);
        let frames = len / channels;
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(BLOCK);
            self.mix(n);
            for f in 0..n {
                let s = self.block[f];
                for c in 0..channels {
                    write((done + f) * channels + c, s);
                }
            }
            done += n;
        }
    }

    fn mix(&mut self, frames: usize) {
        let rate = self.rate;
        for f in 0..frames {
            let mut effects = 0.0;
            for slot in self.voices.iter_mut() {
                let Some(v) = slot else { continue };
                match v.next(rate) {
                    Some(s) => effects += s,
                    None => *slot = None,
                }
            }
            let effects_gain = self.effects.next(0.05, rate);
            let master = self.master.next(0.05, rate);
            // The music moves on only while it is heard, so it comes back where it left off.
            let step = 1.0 / (MUSIC_FADE * rate);
            self.music_on =
                if self.music_wanted { (self.music_on + step).min(1.0) } else { (self.music_on - step).max(0.0) };
            let music_gain = self.music_gain.next(0.05, rate);
            let music =
                if self.music_on > 0.0 { self.music.next() * self.music_on * self.music_on * music_gain } else { 0.0 };
            // A soft limit, so many sounds at once round off rather than crack.
            self.block[f] = ((effects * effects_gain + music) * master).tanh();
        }
    }
}

/// A volume from 0 to 1 as a gain: squared, so the middle of the slider sounds like the middle.
fn gain(volume: f32) -> f32 {
    let v = volume.clamp(0.0, 1.0);
    v * v
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::effects::Effect;

    fn engine() -> (Engine, Arc<ArrayQueue<Command>>) {
        let q = Arc::new(ArrayQueue::new(256));
        (Engine::new(48_000.0, q.clone()), q)
    }

    fn rms(out: &[f32]) -> f32 {
        (out.iter().map(|s| s * s).sum::<f32>() / out.len().max(1) as f32).sqrt()
    }

    #[test]
    fn silence_until_told_then_the_sound_then_silence_again() {
        let (mut e, q) = engine();
        let mut out = vec![1.0; 4_800 * 2];
        e.render(&mut out, 2);
        assert!(out.iter().all(|s| *s == 0.0));
        q.push(Command::EffectsVolume(1.0)).unwrap();
        q.push(Command::Play { effect: Effect::Blip, after: Duration::ZERO }).unwrap();
        e.render(&mut out, 2);
        assert!(rms(&out) > 0.01, "rms {}", rms(&out));
        // Both channels carry the same.
        assert!(out.chunks(2).all(|c| c[0] == c[1]));
        e.render(&mut out, 2);
        e.render(&mut out, 2);
        assert_eq!(e.playing(), 0);
        assert!(out.iter().all(|s| s.abs() < 1e-6));
    }

    #[test]
    fn a_flood_of_sounds_plays_the_first_voices_and_never_clips() {
        let (mut e, q) = engine();
        q.push(Command::EffectsVolume(1.0)).unwrap();
        for _ in 0..200 {
            let _ = q.push(Command::Play { effect: Effect::Start, after: Duration::ZERO });
        }
        let mut out = vec![0.0; 2_400];
        e.render(&mut out, 1);
        assert_eq!(e.playing(), VOICES);
        assert!(out.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn mute_and_volume_bring_it_down_smoothly() {
        let (mut e, q) = engine();
        q.push(Command::EffectsVolume(1.0)).unwrap();
        // Half a second of steady ticking, a tick every frame.
        let run = |e: &mut Engine| {
            let (mut out, mut all) = (vec![0.0; 800], Vec::new());
            for _ in 0..30 {
                q.push(Command::Play { effect: Effect::Tick, after: Duration::ZERO }).unwrap();
                e.render(&mut out, 1);
                all.extend_from_slice(&out);
            }
            all
        };
        let out = run(&mut e);
        let loud = rms(&out[12_000..]);
        q.push(Command::Mute(true)).unwrap();
        let out = run(&mut e);
        assert!(rms(&out[12_000..]) < loud * 0.01, "muted {} of {loud}", rms(&out[12_000..]));
        // No jump at the start of the fade: the first sample is near where it was.
        assert!(out[0].abs() <= 0.3);
        q.push(Command::Mute(false)).unwrap();
        q.push(Command::EffectsVolume(0.5)).unwrap();
        run(&mut e);
        let out = run(&mut e);
        let half = rms(&out[12_000..]);
        assert!(half < loud * 0.4 && half > loud * 0.1, "half volume {half} of {loud}");
    }

    /// How long a second of sound takes to make at its busiest: every voice playing. `cargo test --release -p ony-sound -- --ignored --nocapture render_cost`.
    #[test]
    #[ignore]
    fn render_cost() {
        let (mut e, q) = engine();
        q.push(Command::EffectsVolume(1.0)).unwrap();
        let mut out = vec![0.0; 512 * 2];
        let start = std::time::Instant::now();
        // A second at 48 kHz, in the 512-frame buffers a system asks for.
        for _ in 0..94 {
            while e.playing() < VOICES {
                q.push(Command::Play { effect: Effect::Chime, after: Duration::ZERO }).unwrap();
                e.take_orders();
            }
            e.render(&mut out, 2);
        }
        let took = start.elapsed();
        println!("a second of sound, {VOICES} voices: {took:?} ({:.2}% of one core)", took.as_secs_f64() * 100.0);
    }

    #[test]
    fn music_plays_only_while_heard_fades_and_goes_on_where_it_left_off() {
        let (mut e, q) = engine();
        let mut out = vec![0.0; 48_000];
        e.render(&mut out, 1);
        assert!(out.iter().all(|s| *s == 0.0), "not playing until told");
        q.push(Command::MusicVolume(1.0)).unwrap();
        q.push(Command::MusicPlaying(true)).unwrap();
        e.render(&mut out, 1);
        e.render(&mut out, 1);
        let heard = rms(&out);
        assert!(heard > 0.01, "heard {heard}");
        q.push(Command::MusicPlaying(false)).unwrap();
        e.render(&mut out, 1);
        // Fading: some at the start, nothing once the fade is over.
        assert!(rms(&out[..4_800]) > 0.001);
        e.render(&mut out, 1);
        e.render(&mut out, 1);
        assert!(out.iter().all(|s| *s == 0.0), "stopped");
        let paused_at = e.music.to_beat();
        e.render(&mut out, 1);
        assert_eq!(e.music.to_beat(), paused_at, "the piece waits while it is not heard");
        q.push(Command::Mute(true)).unwrap();
        q.push(Command::MusicPlaying(true)).unwrap();
        e.render(&mut out, 1);
        e.render(&mut out, 1);
        assert!(rms(&out) < 1e-4, "mute silences the music too");
    }

    #[test]
    fn a_long_buffer_is_rendered_in_blocks_without_a_seam() {
        let render = |len: usize| {
            let (mut e, q) = engine();
            q.push(Command::EffectsVolume(1.0)).unwrap();
            q.push(Command::Play { effect: Effect::Chime, after: Duration::ZERO }).unwrap();
            let mut out = vec![0.0; len];
            e.render(&mut out, 1);
            out
        };
        let whole = render(10_000);
        let start = render(BLOCK + 1);
        assert_eq!(whole[..BLOCK + 1], start[..]);
    }
}
