// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Terminal sound: effects for what a terminal shows, synthesised as they play. Nothing is
//! read from a file or the network.
//!
//! [`Sound`] is the handle the window holds. It sends [`Command`]s through a fixed-size queue
//! to the [`Engine`] on the audio thread, which never waits on the window. [`Pacer`] turns what
//! a terminal showed in a frame into the sounds that frame plays, and [`Mood`] with a seed
//! chooses the background music, which is made as it plays.
//!
//! For a recording of the window, [`Sound::recorded`] keeps every order with the moment it was
//! sent, and [`render`] plays them again into samples, as the audio thread would have.

mod effects;
mod engine;
mod music;
mod output;
mod pacer;
mod synth;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_queue::ArrayQueue;

pub use effects::{Effect, Style};
pub use engine::{Engine, VOICES};
pub use music::{Composer, Mood, Step, QUIET_AFTER};
pub use pacer::{Pacer, Plan, Shown, FLOOD_TICKS_PER_SECOND, TICKS_PER_SECOND};

/// An order for the audio thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// Play `effect`, starting `after` from when the audio thread reads this.
    Play {
        effect: Effect,
        after: Duration,
    },
    Style(Style),
    /// 0 to 1.
    EffectsVolume(f32),
    Mute(bool),
    /// The piece: it starts at the next eighth note.
    Music {
        mood: Mood,
        seed: u64,
    },
    /// Whether the music is heard: it fades in and out, and goes on where it left off.
    MusicPlaying(bool),
    /// 0 to 1.
    MusicVolume(f32),
    /// Settings' Play: the music sounds as it does while a terminal is busy. Whether it is heard
    /// is still [`Command::MusicPlaying`]'s.
    MusicPreview(bool),
    /// The terminal showed `chars` characters over `seconds`: the music follows how busy it is.
    Shown {
        chars: u32,
        seconds: f32,
    },
}

/// Orders waiting for the audio thread, at most. A frame sends a few dozen; one more than this
/// is dropped rather than waited for.
const QUEUE: usize = 1024;

/// The window's handle on the sound.
pub struct Sound {
    queue: Arc<ArrayQueue<Command>>,
    output: Option<output::Output>,
    /// With [`Sound::recorded`]: every order and when it was sent.
    log: Option<Mutex<Vec<(Instant, Command)>>>,
}

impl Sound {
    /// Opens the system's default audio output.
    pub fn open() -> Result<Sound, String> {
        let queue = Arc::new(ArrayQueue::new(QUEUE));
        let output = output::Output::start(queue.clone())?;
        Ok(Sound { queue, output: Some(output), log: None })
    }

    /// A handle with no audio output, whose orders wait to be read by [`Sound::sent`]: for tests.
    pub fn detached() -> Sound {
        Sound { queue: Arc::new(ArrayQueue::new(QUEUE)), output: None, log: None }
    }

    /// A handle with no audio output that keeps every order with the moment it was sent, for
    /// [`render`] to play them into a recording.
    pub fn recorded() -> Sound {
        Sound { log: Some(Mutex::new(Vec::new())), ..Sound::detached() }
    }

    /// The orders a [`Sound::recorded`] kept, and when each was sent.
    pub fn recording(&self) -> Vec<(Instant, Command)> {
        self.log.as_ref().map(|l| l.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap_or_default()
    }

    /// Whether this plays through the system's output.
    pub fn is_open(&self) -> bool {
        self.output.is_some()
    }

    pub fn send(&self, command: Command) {
        if let Some(log) = &self.log {
            log.lock().unwrap_or_else(|e| e.into_inner()).push((Instant::now(), command));
            return;
        }
        let _ = self.queue.push(command);
    }

    /// Sends what a frame plays.
    pub fn play(&self, plan: &Plan) {
        for (effect, after) in &plan.sounds {
            self.send(Command::Play { effect: *effect, after: *after });
        }
    }

    /// The orders sent and not yet read, which only a [`Sound::detached`] keeps.
    pub fn sent(&self) -> Vec<Command> {
        std::iter::from_fn(|| self.queue.pop()).collect()
    }
}

/// Plays `orders`, each at its time from the start, for `seconds`: the sound the audio thread
/// would have made of them, mono at `rate`.
pub fn render(orders: &[(Duration, Command)], seconds: f32, rate: f32) -> Vec<f32> {
    // Orders are read every 64 samples, about a millisecond, as the audio thread reads them
    // once a buffer.
    const STEP: usize = 64;
    let queue = Arc::new(ArrayQueue::new(QUEUE));
    let mut engine = Engine::new(rate, queue.clone());
    let mut orders: Vec<&(Duration, Command)> = orders.iter().collect();
    orders.sort_by_key(|(at, _)| *at);
    let mut out = vec![0.0; (seconds.max(0.0) * rate) as usize];
    let mut next = 0;
    for (i, block) in out.chunks_mut(STEP).enumerate() {
        let now = Duration::from_secs_f64((i * STEP) as f64 / f64::from(rate));
        while next < orders.len() && orders[next].0 <= now {
            let _ = queue.push(orders[next].1);
            next += 1;
        }
        engine.render(block, 1);
    }
    out
}

/// Mono samples as a 16-bit WAV file.
pub fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    wav
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs an audio output, which CI machines may lack: `cargo test -p ony-sound -- --ignored`.
    /// Muted, so it makes no sound.
    #[test]
    #[ignore]
    fn the_systems_output_opens_and_closes() {
        let sound = Sound::open().expect("the audio output");
        assert!(sound.is_open());
        sound.send(Command::Mute(true));
        sound.send(Command::Play { effect: Effect::Tick, after: Duration::ZERO });
        std::thread::sleep(Duration::from_secs(1));
        // The audio thread read the orders.
        assert!(sound.queue.is_empty());
        drop(sound);
    }

    /// Writes what each style and mood sounds like, as WAV files, for listening to by hand:
    /// `ONY_SOUND_SAMPLES=<folder> cargo test -p ony-sound -- --ignored write_samples`.
    #[test]
    #[ignore]
    fn write_samples() {
        let Some(dir) = std::env::var_os("ONY_SOUND_SAMPLES").map(std::path::PathBuf::from) else { return };
        std::fs::create_dir_all(&dir).unwrap();
        const RATE: usize = 48_000;
        const FRAME: f32 = 1.0 / 60.0;
        // A terminal session, a frame at a time: what it shows in each frame.
        let session = |frame: usize| -> Shown {
            let t = frame as f32 * FRAME;
            let mut s = Shown::default();
            match t {
                // A command typed at about 26 characters a second, and its new line.
                t if (0.6..1.6).contains(&t) => s.chars = u64::from(frame.is_multiple_of(2) || frame.is_multiple_of(7)),
                t if (1.6..1.62).contains(&t) => s.lines = 1,
                // Its answer, a line at a time.
                t if (1.8..4.0).contains(&t) && frame.is_multiple_of(9) => {
                    s.chars = 40;
                    s.spaces = 6;
                    s.lines = 1;
                }
                // `cat` of a large file.
                t if (4.5..5.5).contains(&t) => {
                    s.chars = 1_500;
                    s.lines = 20;
                }
                // The bell.
                t if (7.0..7.02).contains(&t) => s.bells = 1,
                _ => {}
            }
            s
        };
        let write = |name: &str, samples: &[f32]| std::fs::write(dir.join(name), wav(samples, RATE as u32)).unwrap();
        let run = |seconds: f32, setup: &[Command], music: bool| {
            let queue = Arc::new(ArrayQueue::new(QUEUE));
            let mut engine = Engine::new(RATE as f32, queue.clone());
            for c in setup {
                queue.push(*c).unwrap();
            }
            let mut pacer = Pacer::new();
            let per_frame = (RATE as f32 * FRAME) as usize;
            let mut out = Vec::new();
            let mut buf = vec![0.0; per_frame];
            let frames = (seconds / FRAME) as usize;
            for frame in 0..frames {
                let shown = session(frame % (10 * 60));
                if frame == 0 && !music {
                    let _ = queue.push(Command::Play { effect: Effect::Start, after: Duration::ZERO });
                }
                for c in plan_commands(&pacer.plan(shown, Duration::from_secs_f32(FRAME)), music, shown) {
                    let _ = queue.push(c);
                }
                engine.render(&mut buf, 1);
                out.extend_from_slice(&buf);
            }
            out
        };
        fn plan_commands(plan: &Plan, music: bool, shown: Shown) -> Vec<Command> {
            if music {
                return vec![Command::Shown { chars: shown.chars as u32, seconds: 1.0 / 60.0 }];
            }
            plan.sounds.iter().map(|(effect, after)| Command::Play { effect: *effect, after: *after }).collect()
        }
        for style in Style::ALL {
            let samples = run(10.0, &[Command::Style(style), Command::EffectsVolume(0.7)], false);
            write(&format!("effects-{}.wav", style.key()), &samples);
        }
        for mood in Mood::ALL {
            let setup = [Command::Music { mood, seed: 2026 }, Command::MusicVolume(0.6), Command::MusicPlaying(true)];
            let samples = run(45.0, &setup, true);
            write(&format!("music-{}.wav", mood.key()), &samples);
        }
    }

    #[test]
    fn a_recording_plays_each_order_at_its_time() {
        let sound = Sound::recorded();
        sound.send(Command::EffectsVolume(1.0));
        sound.send(Command::Play { effect: Effect::Blip, after: Duration::ZERO });
        let kept = sound.recording();
        assert_eq!(kept.len(), 2);
        assert!(sound.sent().is_empty(), "kept, not queued");
        let start = kept[0].0;
        let orders: Vec<(Duration, Command)> =
            kept.iter().map(|(at, c)| (at.duration_since(start) + Duration::from_millis(500), *c)).collect();
        let out = render(&orders, 1.0, 48_000.0);
        let loud = |r: std::ops::Range<usize>| out[r].iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert_eq!(loud(0..23_900), 0.0, "silent until the blip's time");
        assert!(loud(24_000..26_000) > 0.05, "the blip at half a second");
        let file = wav(&out, 48_000);
        assert_eq!(file.len(), 44 + out.len() * 2);
        assert_eq!(&file[..4], b"RIFF");
    }

    #[test]
    fn a_detached_handle_keeps_what_a_frame_sent() {
        let sound = Sound::detached();
        assert!(!sound.is_open());
        let plan = Plan { sounds: vec![(Effect::Blip, Duration::ZERO)] };
        sound.play(&plan);
        assert_eq!(sound.sent(), [Command::Play { effect: Effect::Blip, after: Duration::ZERO }]);
        assert!(sound.sent().is_empty());
    }
}
