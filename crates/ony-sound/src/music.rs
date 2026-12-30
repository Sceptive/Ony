// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Background music, made as it plays. A seed and a mood decide the piece: the seed drives a
//! random-number generator, so the same seed and mood always give the same notes, and the mood
//! sets the range every choice is made from (tempo, scale, how often chords change, how busy
//! the melody is, the sound).
//!
//! [`Composer`] chooses the notes an eighth note at a time: chords from a table of which may
//! follow which, a bass on the chord's root, and a melody from the scale that moves mostly by
//! step. How busy the melody is follows what the terminal shows; after half a minute of quiet
//! only the pad is left. [`Music`] plays the composer's notes: a pad of detuned square waves
//! through a low-pass filter, a triangle bass and a lead with an echo.

use crate::synth::{note_hz, Envelope, LowPass, Osc, Smooth, Wave};

/// The mood of the music. *Calm* is the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mood {
    #[default]
    Calm,
    Focus,
    Night,
}

impl Mood {
    pub const ALL: [Mood; 3] = [Mood::Calm, Mood::Focus, Mood::Night];

    /// The name in the preferences.
    pub fn key(self) -> &'static str {
        match self {
            Mood::Calm => "calm",
            Mood::Focus => "focus",
            Mood::Night => "night",
        }
    }

    /// From the preferences; anything else is the default.
    pub fn from_key(key: &str) -> Mood {
        Mood::ALL.into_iter().find(|m| m.key() == key).unwrap_or_default()
    }

    fn params(self) -> &'static Params {
        match self {
            Mood::Calm => &CALM,
            Mood::Focus => &FOCUS,
            Mood::Night => &NIGHT,
        }
    }
}

/// What a mood allows.
#[derive(Debug)]
struct Params {
    /// Beats a minute, lowest and highest.
    bpm: (f32, f32),
    /// Semitones above the key's root that the melody uses.
    scale: &'static [i32],
    /// The chords, as semitones above the root, and which may follow which.
    chords: &'static [[i32; 3]],
    follows: &'static [&'static [usize]],
    bars_per_chord: u32,
    /// The share of melody notes played when the terminal is quiet, and when it is busiest.
    melody: (f32, f32),
    lead: Wave,
    lead_decay: f32,
    /// The pad's filter, opened further by activity.
    pad_cutoff: f32,
    /// The lead's echo: seconds, and how much of it comes back.
    echo: (f32, f32),
    /// The lowest key root (a MIDI note); the seed adds up to an octave.
    root: i32,
}

/// Major: I ii iii IV V vi.
const MAJOR_CHORDS: [[i32; 3]; 6] = [[0, 4, 7], [2, 5, 9], [4, 7, 11], [5, 9, 12], [7, 11, 14], [9, 12, 16]];
const MAJOR_FOLLOWS: [&[usize]; 6] = [&[3, 4, 5, 1], &[4, 3], &[5, 3], &[0, 4, 1], &[0, 5], &[3, 1, 4]];
/// Minor: i III iv v VI VII.
const MINOR_CHORDS: [[i32; 3]; 6] = [[0, 3, 7], [3, 7, 10], [5, 8, 12], [7, 10, 14], [8, 12, 15], [10, 14, 17]];
const MINOR_FOLLOWS: [&[usize]; 6] = [&[4, 2, 5, 1], &[4, 5], &[0, 3, 5], &[0, 4], &[1, 5, 2], &[0, 1]];

const CALM: Params = Params {
    bpm: (60.0, 75.0),
    scale: &[0, 2, 4, 7, 9],
    chords: &MAJOR_CHORDS,
    follows: &MAJOR_FOLLOWS,
    bars_per_chord: 2,
    melody: (0.12, 0.45),
    lead: Wave::Triangle,
    lead_decay: 0.9,
    pad_cutoff: 1100.0,
    echo: (0.375, 0.3),
    root: 55,
};

const FOCUS: Params = Params {
    bpm: (90.0, 110.0),
    scale: &[0, 3, 5, 7, 10],
    chords: &MINOR_CHORDS,
    follows: &MINOR_FOLLOWS,
    bars_per_chord: 1,
    melody: (0.25, 0.95),
    lead: Wave::Pulse(0.25),
    lead_decay: 0.3,
    pad_cutoff: 1800.0,
    echo: (0.25, 0.2),
    root: 57,
};

const NIGHT: Params = Params {
    bpm: (50.0, 65.0),
    scale: &[0, 2, 3, 5, 7, 8, 10],
    chords: &MINOR_CHORDS,
    follows: &MINOR_FOLLOWS,
    bars_per_chord: 4,
    melody: (0.06, 0.3),
    lead: Wave::Sine,
    lead_decay: 1.4,
    pad_cutoff: 650.0,
    echo: (0.5, 0.45),
    root: 50,
};

/// Rhythms a bar's melody may follow: a set bit is an eighth note that may sound.
const RHYTHMS: [u8; 6] = [0b1010_1010, 0b1001_0010, 0b1011_0110, 0b1000_1000, 0b1101_1010, 0b1111_1111];
/// Seconds of quiet after which only the pad plays.
pub const QUIET_AFTER: f32 = 30.0;
/// How busy the music is in Settings' preview: a terminal showing a little text.
const PREVIEW_ACTIVITY: f32 = 0.35;

/// The random numbers a piece is made from (splitmix64): the same seed, the same numbers.
#[derive(Clone, Copy, Debug)]
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// From 0 to 1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// What one eighth note brings. Notes are MIDI numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// A new chord starts.
    pub chord: Option<[i32; 3]>,
    pub bass: Option<i32>,
    pub lead: Option<i32>,
}

/// Chooses the notes.
#[derive(Clone, Debug)]
pub struct Composer {
    params: &'static Params,
    random: Random,
    pub bpm: f32,
    /// The key's root, a MIDI note.
    pub root: i32,
    chord: usize,
    rhythm: u8,
    /// The melody's place in the scale, counted across octaves.
    degree: i32,
    eighth: u32,
    bar: u64,
    /// A section without melody, for a while.
    thin: bool,
}

impl Composer {
    pub fn new(mood: Mood, seed: u64) -> Composer {
        let params = mood.params();
        let mut random = Random(seed ^ 0x6f6e_795f_6d75_7369);
        let bpm = params.bpm.0 + (params.bpm.1 - params.bpm.0) * random.unit();
        let root = params.root + random.below(12) as i32;
        let rhythm = RHYTHMS[random.below(RHYTHMS.len())];
        Composer {
            params,
            random,
            bpm,
            root,
            chord: 0,
            rhythm,
            degree: params.scale.len() as i32,
            eighth: 0,
            bar: 0,
            thin: false,
        }
    }

    /// Seconds an eighth note lasts.
    pub fn eighth_seconds(&self) -> f32 {
        30.0 / self.bpm
    }

    /// Eighth notes left until the next beat (a quarter note), this one included.
    pub fn eighths_to_beat(&self) -> u32 {
        if self.eighth.is_multiple_of(2) {
            0
        } else {
            1
        }
    }

    /// Whether `note` is in this piece's key.
    pub fn in_key(&self, note: i32) -> bool {
        let p = self.params;
        let pc = (note - self.root).rem_euclid(12);
        p.scale.contains(&pc) || p.chords.iter().flatten().any(|c| c.rem_euclid(12) == pc)
    }

    /// The next eighth note. `activity` is how busy the terminal is, 0 to 1; `quiet` is how
    /// long it has shown nothing, in seconds.
    pub fn step(&mut self, activity: f32, quiet: f32) -> Step {
        let p = self.params;
        let mut step = Step::default();
        let slot = self.eighth % 8;
        if slot == 0 {
            if self.bar.is_multiple_of(u64::from(p.bars_per_chord)) {
                if self.bar > 0 {
                    let next = p.follows[self.chord];
                    self.chord = next[self.random.below(next.len())];
                }
                step.chord = Some(p.chords[self.chord].map(|n| self.root + n));
            }
            // A new section every eight bars: now and then a rest from the melody, or a new
            // rhythm.
            if self.bar.is_multiple_of(8) && self.bar > 0 {
                self.thin = self.random.unit() < 0.25;
                if self.random.unit() < 0.5 {
                    self.rhythm = RHYTHMS[self.random.below(RHYTHMS.len())];
                }
            }
        }
        let chord = p.chords[self.chord];
        // The bass on the chord's root at the bar's start, and halfway when the music is busy.
        if slot == 0 || (slot == 4 && p.bars_per_chord == 1) {
            step.bass = Some(self.root - 24 + chord[0].rem_euclid(12));
        }
        let activity = activity.clamp(0.0, 1.0);
        let share =
            if quiet >= QUIET_AFTER || self.thin { 0.0 } else { p.melody.0 + (p.melody.1 - p.melody.0) * activity };
        // Draws the same numbers whatever the activity, so a piece is the same piece at any pace.
        let (play, stepping, jump) = (self.random.unit(), self.random.unit(), self.random.unit());
        let may = self.rhythm & (0x80 >> slot) != 0;
        if may && play < share {
            let len = p.scale.len() as i32;
            let mv = if jump < 0.12 {
                if stepping < 0.5 {
                    -3
                } else {
                    3
                }
            } else {
                [-1, -1, 0, 1, 1, 2][(stepping * 6.0) as usize % 6]
            };
            // Between the root and two octaves up, turning back at the edges.
            self.degree = (self.degree + mv).clamp(0, 2 * len);
            let octave = self.degree.div_euclid(len);
            let note = self.root + 12 * octave + p.scale[self.degree.rem_euclid(len) as usize];
            step.lead = Some(note);
        }
        self.eighth += 1;
        if slot == 7 {
            self.bar += 1;
        }
        step
    }
}

/// A note of the lead.
#[derive(Clone, Copy, Debug, Default)]
struct Lead {
    osc: Osc,
    hz: f32,
    t: f32,
    on: bool,
}

/// A pad voice: one note of a chord on two detuned square waves.
#[derive(Clone, Copy, Debug)]
struct Pad {
    osc: [Osc; 2],
    hz: f32,
    level: Smooth,
}

impl Default for Pad {
    fn default() -> Pad {
        Pad { osc: [Osc::default(); 2], hz: 0.0, level: Smooth::new(0.0) }
    }
}

/// Plays a piece.
pub struct Music {
    rate: f32,
    composer: Composer,
    /// A piece asked for, which starts at the next eighth note.
    next: Option<Composer>,
    /// Settings' Play: the music sounds as it does while a terminal is busy, with no terminal.
    preview: bool,
    /// Samples until the next eighth note.
    until: f32,
    /// The chord playing and the one fading out, three notes each.
    pads: [Pad; 6],
    current: usize,
    pad_filter: LowPass,
    cutoff: Smooth,
    bass: Osc,
    bass_hz: f32,
    bass_t: f32,
    leads: [Lead; 4],
    echo: Vec<f32>,
    echo_at: usize,
    /// How busy the terminal is: what it last showed, falling away, and that smoothed.
    activity_raw: f32,
    activity: Smooth,
    quiet: f32,
}

impl Music {
    /// Makes everything it needs now: playing never allocates.
    pub fn new(rate: f32, mood: Mood, seed: u64) -> Music {
        Music {
            rate,
            composer: Composer::new(mood, seed),
            next: None,
            until: 0.0,
            pads: [Pad::default(); 6],
            current: 0,
            pad_filter: LowPass::default(),
            cutoff: Smooth::new(mood.params().pad_cutoff),
            bass: Osc::default(),
            bass_hz: 0.0,
            bass_t: 10.0,
            leads: [Lead::default(); 4],
            echo: vec![0.0; rate.max(1.0) as usize],
            echo_at: 0,
            activity_raw: 0.0,
            activity: Smooth::new(0.0),
            quiet: QUIET_AFTER,
            preview: false,
        }
    }

    /// A new piece, at once: from the next eighth note, so that a new seed is heard as soon as
    /// it is chosen. The chord playing fades into the new piece's first.
    pub fn set_piece(&mut self, mood: Mood, seed: u64) {
        self.next = Some(Composer::new(mood, seed));
    }

    /// While on, the music plays as it does for a terminal showing some text, so that the
    /// whole piece can be heard from Settings.
    pub fn set_preview(&mut self, on: bool) {
        self.preview = on;
    }

    /// The terminal showed `chars` characters over `seconds`.
    pub fn shown(&mut self, chars: u32, seconds: f32) {
        if chars == 0 {
            return;
        }
        let per_second = chars as f32 / seconds.max(0.016);
        self.activity_raw = self.activity_raw.max((per_second / 40.0).min(1.0));
        self.quiet = 0.0;
    }

    /// Seconds until the next beat: where the piece is.
    #[cfg(test)]
    pub fn to_beat(&self) -> f32 {
        let eighth = self.composer.eighth_seconds();
        self.until / self.rate + eighth * self.composer.eighths_to_beat() as f32
    }

    #[cfg(test)]
    pub fn activity(&self) -> f32 {
        self.activity.value
    }

    fn on_eighth(&mut self) {
        if let Some(next) = self.next.take() {
            self.composer = next;
        }
        let step = self.composer.step(self.activity.value, self.quiet);
        if let Some(chord) = step.chord {
            // The chord playing fades; the new one rises in the other half.
            for p in &mut self.pads[self.current * 3..self.current * 3 + 3] {
                p.level.target = 0.0;
            }
            self.current = 1 - self.current;
            for (p, n) in self.pads[self.current * 3..self.current * 3 + 3].iter_mut().zip(chord) {
                p.hz = note_hz(n as f32);
                p.level.target = 1.0;
            }
        }
        if let Some(b) = step.bass {
            self.bass_hz = note_hz(b as f32);
            self.bass_t = 0.0;
        }
        if let Some(n) = step.lead {
            // The quietest voice, or one that has ended, takes the note.
            let slot = self.leads.iter().position(|l| !l.on).unwrap_or_else(|| {
                let mut oldest = 0;
                for (i, l) in self.leads.iter().enumerate() {
                    if l.t > self.leads[oldest].t {
                        oldest = i;
                    }
                }
                oldest
            });
            self.leads[slot] = Lead { osc: Osc::default(), hz: note_hz(n as f32), t: 0.0, on: true };
        }
        self.until += self.composer.eighth_seconds() * self.rate;
    }

    /// The next sample, before the music's volume.
    pub fn next(&mut self) -> f32 {
        let rate = self.rate;
        if self.until <= 0.0 {
            self.on_eighth();
        }
        self.until -= 1.0;
        if self.preview {
            self.activity_raw = self.activity_raw.max(PREVIEW_ACTIVITY);
            self.quiet = 0.0;
        }
        // Activity falls away over a second and is followed over two.
        self.activity_raw *= 1.0 - 1.0 / rate;
        self.activity.target = self.activity_raw;
        let activity = self.activity.next(2.0, rate);
        if self.activity_raw < 0.02 {
            self.quiet = (self.quiet + 1.0 / rate).min(QUIET_AFTER * 2.0);
        }
        let p = self.composer.params;

        let mut pad = 0.0;
        for v in &mut self.pads {
            let level = v.level.next(1.2, rate);
            if level < 1e-4 || v.hz == 0.0 {
                continue;
            }
            let detune = 1.0035;
            pad += (v.osc[0].next(Wave::Pulse(0.5), v.hz, rate) + v.osc[1].next(Wave::Pulse(0.5), v.hz * detune, rate))
                * 0.5
                * level;
        }
        self.cutoff.target = p.pad_cutoff * (1.0 + 1.5 * activity);
        let cutoff = self.cutoff.next(1.5, rate);
        let pad = self.pad_filter.next(pad, cutoff, rate);

        let bass_env = Envelope { attack: 0.02, decay: self.composer.eighth_seconds() * 7.0, tau: 0.0 };
        let mut bass = 0.0;
        if let Some(level) = bass_env.level(self.bass_t) {
            bass = self.bass.next(Wave::Triangle, self.bass_hz, rate) * level;
        }
        self.bass_t += 1.0 / rate;

        let lead_env = Envelope { attack: 0.01, decay: p.lead_decay, tau: 0.0 };
        let mut lead = 0.0;
        for l in &mut self.leads {
            if !l.on {
                continue;
            }
            match lead_env.level(l.t) {
                Some(level) => lead += l.osc.next(p.lead, l.hz, rate) * level,
                None => l.on = false,
            }
            l.t += 1.0 / rate;
        }
        let delay = ((p.echo.0 * rate) as usize).clamp(1, self.echo.len() - 1);
        let read = (self.echo_at + self.echo.len() - delay) % self.echo.len();
        let echoed = self.echo[read];
        self.echo[self.echo_at] = lead + echoed * p.echo.1;
        self.echo_at = (self.echo_at + 1) % self.echo.len();

        pad * 0.14 + bass * 0.2 + (lead + echoed * 0.6) * 0.09
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(mood: Mood, seed: u64, n: usize, activity: f32, quiet: f32) -> Vec<Step> {
        let mut c = Composer::new(mood, seed);
        (0..n).map(|_| c.step(activity, quiet)).collect()
    }

    fn leads(s: &[Step]) -> usize {
        s.iter().filter(|s| s.lead.is_some()).count()
    }

    #[test]
    fn the_same_seed_and_mood_give_the_same_piece_and_another_seed_another() {
        for mood in Mood::ALL {
            assert_eq!(steps(mood, 42, 512, 0.5, 0.0), steps(mood, 42, 512, 0.5, 0.0));
            assert_ne!(steps(mood, 42, 512, 0.5, 0.0), steps(mood, 43, 512, 0.5, 0.0));
        }
        let mut a = Music::new(48_000.0, Mood::Focus, 7);
        let mut b = Music::new(48_000.0, Mood::Focus, 7);
        for _ in 0..48_000 {
            assert_eq!(a.next(), b.next());
        }
    }

    #[test]
    fn every_note_is_in_the_key() {
        for mood in Mood::ALL {
            for seed in 0..20 {
                let c = Composer::new(mood, seed);
                for s in steps(mood, seed, 2_000, 0.8, 0.0) {
                    let notes = s.chord.into_iter().flatten().chain(s.bass).chain(s.lead);
                    for n in notes {
                        assert!(c.in_key(n), "{mood:?} seed {seed}: {n} not in the key of {}", c.root);
                    }
                }
            }
        }
    }

    #[test]
    fn each_mood_keeps_to_its_tempo() {
        for mood in Mood::ALL {
            let (low, high) = mood.params().bpm;
            for seed in 0..50 {
                let bpm = Composer::new(mood, seed).bpm;
                assert!((low..=high).contains(&bpm), "{mood:?} {bpm}");
            }
        }
        assert!(Composer::new(Mood::Focus, 1).bpm > Composer::new(Mood::Night, 1).bpm);
    }

    #[test]
    fn more_output_brings_more_melody_and_quiet_leaves_only_the_pad() {
        for mood in Mood::ALL {
            let calm = leads(&steps(mood, 5, 4_000, 0.0, 0.0));
            let busy = leads(&steps(mood, 5, 4_000, 1.0, 0.0));
            assert!(busy > calm * 2, "{mood:?}: {calm} quiet, {busy} busy");
            let after_quiet = steps(mood, 5, 4_000, 0.0, QUIET_AFTER);
            assert_eq!(leads(&after_quiet), 0, "{mood:?}");
            assert!(after_quiet.iter().any(|s| s.chord.is_some()), "the chords go on");
        }
    }

    #[test]
    fn chords_change_as_often_as_the_mood_says() {
        for (mood, bars) in [(Mood::Calm, 2), (Mood::Focus, 1), (Mood::Night, 4)] {
            let s = steps(mood, 3, 8 * 16, 0.5, 0.0);
            let at: Vec<usize> = s.iter().enumerate().filter(|(_, s)| s.chord.is_some()).map(|(i, _)| i).collect();
            assert_eq!(at.len(), 16 / bars, "{mood:?}");
            assert!(at.windows(2).all(|w| w[1] - w[0] == 8 * bars), "{mood:?}: {at:?}");
        }
    }

    #[test]
    fn the_music_is_heard_stays_below_full_scale_and_follows_activity() {
        for mood in Mood::ALL {
            let mut m = Music::new(48_000.0, mood, 11);
            let quiet: Vec<f32> = (0..48_000 * 4).map(|_| m.next()).collect();
            let peak = quiet.iter().fold(0.0f32, |a, s| a.max(s.abs()));
            assert!(peak > 0.02, "{mood:?} is silent");
            assert!(peak < 0.9, "{mood:?} peaks at {peak}");
            for _ in 0..48_000 * 2 {
                m.shown(200, 0.016);
                m.next();
            }
            assert!(m.activity() > 0.5, "{mood:?}: activity {}", m.activity());
        }
    }

    #[test]
    fn a_new_piece_starts_at_the_next_eighth_note() {
        let mut m = Music::new(48_000.0, Mood::Calm, 1);
        for _ in 0..1000 {
            m.next();
        }
        m.set_piece(Mood::Focus, 2);
        let eighth = (m.composer.eighth_seconds() * 48_000.0) as usize;
        for _ in 0..=eighth {
            m.next();
        }
        assert_eq!(m.composer.bpm, Composer::new(Mood::Focus, 2).bpm, "within an eighth note");
    }

    #[test]
    fn the_preview_plays_the_whole_piece_without_a_terminal() {
        // Past the quiet time with no terminal, only the pad is left; the preview keeps the
        // melody (the composer drops it once `quiet` reaches QUIET_AFTER).
        let after = |preview: bool| {
            let mut m = Music::new(48_000.0, Mood::Focus, 3);
            m.set_preview(preview);
            for _ in 0..48_000 * 40 {
                m.next();
            }
            (m.quiet, m.activity())
        };
        let (quiet, _) = after(false);
        assert!(quiet >= QUIET_AFTER, "with no terminal, the music goes quiet: {quiet}");
        let (quiet, activity) = after(true);
        assert!(quiet < 0.1, "the preview is never quiet: {quiet}");
        assert!(activity > 0.25, "and a little busy: {activity}");
    }

    #[test]
    fn moods_come_back_from_their_preference_names() {
        for m in Mood::ALL {
            assert_eq!(Mood::from_key(m.key()), m);
        }
        assert_eq!(Mood::from_key("loud"), Mood::Calm);
    }
}
