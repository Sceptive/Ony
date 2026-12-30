// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The sounds a terminal makes, in each style, and the voice that plays one.

use crate::synth::{Envelope, LowPass, Noise, Osc, Wave};

/// What happened on the screen that makes a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    /// A character printed.
    Tick,
    /// A space printed: a quieter tick.
    Space,
    /// A new line.
    Blip,
    /// The terminal's bell.
    Chime,
    /// A session started.
    Start,
    /// A session ended.
    End,
}

/// How the effects sound. *Chip* is the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Style {
    /// Square waves, as an old game console's.
    #[default]
    Chip,
    /// Rounded tones, quieter, for a long day.
    Soft,
    /// Clicks and a bell, as a typewriter's.
    Typewriter,
}

impl Style {
    pub const ALL: [Style; 3] = [Style::Chip, Style::Soft, Style::Typewriter];

    /// The name in the preferences.
    pub fn key(self) -> &'static str {
        match self {
            Style::Chip => "chip",
            Style::Soft => "soft",
            Style::Typewriter => "typewriter",
        }
    }

    /// From the preferences; anything else is the default.
    pub fn from_key(key: &str) -> Style {
        Style::ALL.into_iter().find(|s| s.key() == key).unwrap_or_default()
    }
}

/// A tone in a sound: a wave gliding from one frequency to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tone {
    wave: Wave,
    from_hz: f32,
    to_hz: f32,
    /// Seconds the glide takes; after it the tone stays at `to_hz`.
    glide: f32,
    env: Envelope,
    gain: f32,
}

/// Noise in a sound, through a low-pass filter whose cut-off moves from `from_hz` to `to_hz`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NoisePart {
    env: Envelope,
    from_hz: f32,
    to_hz: f32,
    gain: f32,
}

/// What a sound is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Recipe {
    tones: [Option<Tone>; 2],
    noise: Option<NoisePart>,
}

impl Recipe {
    fn length(&self) -> f32 {
        let tones = self.tones.iter().flatten().map(|t| t.env.length());
        let noise = self.noise.iter().map(|n| n.env.length());
        tones.chain(noise).fold(0.0, f32::max)
    }
}

const fn env(attack: f32, decay: f32) -> Envelope {
    Envelope { attack, decay, tau: 0.0 }
}

/// An envelope that falls evenly in decibels, by e every `tau` seconds, for `decay` seconds.
const fn ring(attack: f32, tau: f32, decay: f32) -> Envelope {
    Envelope { attack, decay, tau }
}

/// The harmonics of the tick in the video Ony's Chip style follows, measured there (2nd -34,
/// 3rd -18, 4th -26, 5th -28, 7th -31 dB), each set a little higher because the glide spreads
/// them when they are measured.
const TICK_HARMONICS: [(u8, f32); 6] = [(1, 1.0), (2, 0.020), (3, 0.178), (4, 0.079), (5, 0.063), (7, 0.056)];

const fn tone(wave: Wave, from_hz: f32, to_hz: f32, glide: f32, env: Envelope, gain: f32) -> Option<Tone> {
    Some(Tone { wave, from_hz, to_hz, glide, env, gain })
}

const fn noise(env: Envelope, from_hz: f32, to_hz: f32, gain: f32) -> Option<NoisePart> {
    Some(NoisePart { env, from_hz, to_hz, gain })
}

/// The recipe for `effect` in `style`. `pitch` moves a tick up or down a little (1.0 is as
/// written), so a line of text does not sound like one note repeated.
pub(crate) fn recipe(effect: Effect, style: Style, pitch: f32) -> Recipe {
    use Wave::*;
    let p = pitch;
    let (tones, noise) = match (style, effect) {
        // As the video: a click with a short pitched tail falling from about 800 Hz.
        // As measured in the video: 935 Hz falling to 690 Hz over 21 ms, rising in 3 ms and
        // falling 1.4 dB a millisecond, with a faint tail about 32 dB down to 45 ms and a very
        // short click at the start.
        (Style::Chip, Effect::Tick) => (
            [
                tone(Harmonics(&TICK_HARMONICS), 935.0 * p, 690.0 * p, 0.021, ring(0.003, 0.0062, 0.045), 0.3),
                tone(Harmonics(&TICK_HARMONICS), 700.0 * p, 680.0 * p, 0.04, ring(0.008, 0.03, 0.052), 0.021),
            ],
            noise(ring(0.0002, 0.0004, 0.004), 20_000.0, 20_000.0, 0.48),
        ),
        (Style::Chip, Effect::Space) => (
            [tone(Harmonics(&TICK_HARMONICS), 935.0 * p, 690.0 * p, 0.021, ring(0.003, 0.0062, 0.045), 0.2), None],
            None,
        ),
        // As measured in the video for each new line: a pure tone from 2569 Hz down to
        // 2411 Hz over 15 ms, rising in 2 ms and falling 2.2 dB a millisecond, as loud as a tick.
        (Style::Chip, Effect::Blip) => ([tone(Sine, 2569.0, 2411.0, 0.015, ring(0.002, 0.004, 0.03), 0.3), None], None),
        (Style::Chip, Effect::Chime) => (
            [
                tone(Pulse(0.5), 1318.5, 1318.5, 0.0, env(0.002, 0.25), 0.14),
                tone(Pulse(0.5), 1975.5, 1975.5, 0.0, env(0.002, 0.35), 0.1),
            ],
            None,
        ),
        // A low thump and the start beep at about 980 Hz.
        (Style::Chip, Effect::Start) => (
            [
                tone(Sine, 70.0, 40.0, 0.12, env(0.002, 0.18), 0.5),
                tone(Pulse(0.5), 980.0, 980.0, 0.0, env(0.004, 0.16), 0.14),
            ],
            None,
        ),
        (Style::Chip, Effect::End) => ([tone(Pulse(0.5), 660.0, 330.0, 0.25, env(0.004, 0.3), 0.16), None], None),

        (Style::Soft, Effect::Tick) => {
            ([tone(Triangle, 640.0 * p, 480.0 * p, 0.02, env(0.002, 0.03), 0.14), None], None)
        }
        (Style::Soft, Effect::Space) => {
            ([tone(Triangle, 520.0 * p, 420.0 * p, 0.02, env(0.002, 0.02), 0.06), None], None)
        }
        (Style::Soft, Effect::Blip) => ([tone(Sine, 1400.0, 1100.0, 0.05, env(0.004, 0.08), 0.12), None], None),
        (Style::Soft, Effect::Chime) => (
            [
                tone(Sine, 1046.5, 1046.5, 0.0, env(0.004, 0.6), 0.14),
                tone(Sine, 1568.0, 1568.0, 0.0, env(0.004, 0.8), 0.08),
            ],
            None,
        ),
        (Style::Soft, Effect::Start) => (
            [
                tone(Sine, 523.25, 523.25, 0.0, env(0.01, 0.3), 0.12),
                tone(Sine, 784.0, 784.0, 0.0, env(0.06, 0.35), 0.1),
            ],
            None,
        ),
        (Style::Soft, Effect::End) => ([tone(Sine, 784.0, 392.0, 0.3, env(0.01, 0.35), 0.12), None], None),

        (Style::Typewriter, Effect::Tick) => (
            [tone(Sine, 2200.0 * p, 1500.0 * p, 0.006, env(0.0003, 0.012), 0.1), None],
            noise(env(0.0003, 0.012), 5000.0 * p, 2500.0, 0.45),
        ),
        (Style::Typewriter, Effect::Space) => ([None, None], noise(env(0.0005, 0.02), 1800.0 * p, 900.0, 0.35)),
        (Style::Typewriter, Effect::Blip) => ([None, None], noise(env(0.01, 0.12), 900.0, 3500.0, 0.25)),
        // The bell at the end of the line.
        (Style::Typewriter, Effect::Chime) => (
            [
                tone(Sine, 2093.0, 2093.0, 0.0, env(0.001, 0.9), 0.16),
                tone(Sine, 4186.0, 4186.0, 0.0, env(0.001, 0.3), 0.04),
            ],
            None,
        ),
        (Style::Typewriter, Effect::Start) => (
            [tone(Sine, 2093.0, 2093.0, 0.0, env(0.001, 0.5), 0.12), None],
            noise(env(0.001, 0.03), 3000.0, 1500.0, 0.4),
        ),
        (Style::Typewriter, Effect::End) => ([None, None], noise(env(0.002, 0.08), 1200.0, 500.0, 0.5)),
    };
    Recipe { tones, noise }
}

/// One sound playing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Voice {
    recipe: Recipe,
    length: f32,
    /// Seconds into the sound; below zero while it waits to start.
    t: f32,
    gain: f32,
    oscs: [Osc; 2],
    noise: Noise,
    filter: LowPass,
}

impl Voice {
    /// `effect` in `style`, starting `delay` seconds from now.
    pub(crate) fn new(effect: Effect, style: Style, pitch: f32, delay: f32, gain: f32, seed: u32) -> Voice {
        let recipe = recipe(effect, style, pitch);
        Voice {
            recipe,
            length: recipe.length(),
            t: -delay.max(0.0),
            gain,
            oscs: [Osc::default(); 2],
            noise: Noise::new(seed),
            filter: LowPass::default(),
        }
    }

    /// The next sample; `None` once the sound is over.
    pub(crate) fn next(&mut self, rate: f32) -> Option<f32> {
        let t = self.t;
        self.t += 1.0 / rate;
        if t < 0.0 {
            return Some(0.0);
        }
        if t >= self.length {
            return None;
        }
        let mut out = 0.0;
        for (tone, osc) in self.recipe.tones.iter().zip(self.oscs.iter_mut()) {
            let Some(tone) = tone else { continue };
            let Some(level) = tone.env.level(t) else { continue };
            let along = if tone.glide > 0.0 { (t / tone.glide).min(1.0) } else { 1.0 };
            let hz = tone.from_hz + (tone.to_hz - tone.from_hz) * along;
            out += osc.next(tone.wave, hz, rate) * level * tone.gain;
        }
        if let Some(n) = self.recipe.noise {
            if let Some(level) = n.env.level(t) {
                let along = (t / n.env.length().max(1e-6)).min(1.0);
                let cutoff = n.from_hz + (n.to_hz - n.from_hz) * along;
                out += self.filter.next(self.noise.next(), cutoff, rate) * level * n.gain;
            }
        }
        Some(out * self.gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EFFECTS: [Effect; 6] = [Effect::Tick, Effect::Space, Effect::Blip, Effect::Chime, Effect::Start, Effect::End];

    fn render(effect: Effect, style: Style) -> Vec<f32> {
        let mut v = Voice::new(effect, style, 1.0, 0.0, 1.0, 9);
        std::iter::from_fn(|| v.next(48_000.0)).collect()
    }

    #[test]
    fn every_sound_in_every_style_is_heard_ends_and_never_clips() {
        for style in Style::ALL {
            for effect in EFFECTS {
                let out = render(effect, style);
                let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
                assert!(peak > 0.01, "{style:?} {effect:?} is silent");
                assert!(peak <= 1.0, "{style:?} {effect:?} peaks at {peak}");
                assert!(out.len() < 48_000 * 2, "{style:?} {effect:?} lasts {} samples", out.len());
            }
        }
    }

    #[test]
    fn a_tick_is_short_and_a_chime_rings() {
        let tick = render(Effect::Tick, Style::Chip).len() as f32 / 48_000.0;
        let chime = render(Effect::Chime, Style::Chip).len() as f32 / 48_000.0;
        // The video's tick, with its faint tail, lasts about 60 ms.
        assert!(tick < 0.07, "tick {tick} s");
        assert!(chime > 0.25, "chime {chime} s");
    }

    #[test]
    fn a_space_is_quieter_than_a_character() {
        for style in Style::ALL {
            let energy = |e| render(e, style).iter().map(|s| s * s).sum::<f32>();
            assert!(energy(Effect::Space) < energy(Effect::Tick), "{style:?}");
        }
    }

    #[test]
    fn the_same_sound_comes_out_the_same() {
        assert_eq!(render(Effect::Chime, Style::Chip), render(Effect::Chime, Style::Chip));
    }

    #[test]
    fn a_delayed_sound_waits_in_silence_then_plays_the_same() {
        let now = render(Effect::Blip, Style::Chip);
        let mut v = Voice::new(Effect::Blip, Style::Chip, 1.0, 0.01, 1.0, 9);
        let later: Vec<f32> = std::iter::from_fn(|| v.next(48_000.0)).collect();
        assert!(later[..479].iter().all(|s| *s == 0.0));
        assert_eq!(later.len(), now.len() + 480);
    }

    #[test]
    fn styles_come_back_from_their_preference_names() {
        for s in Style::ALL {
            assert_eq!(Style::from_key(s.key()), s);
        }
        assert_eq!(Style::from_key("loud"), Style::Chip);
    }
}
