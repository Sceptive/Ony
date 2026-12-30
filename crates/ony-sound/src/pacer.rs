// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! From what a terminal showed in one frame to the sounds that frame makes. A flood of output
//! does not become a flood of ticks: at most [`TICKS_PER_SECOND`] are played, spread evenly
//! over the frame, and while more is shown than that, ticks slow to [`FLOOD_TICKS_PER_SECOND`].

use std::time::Duration;

use crate::effects::Effect;

/// What a terminal showed since the last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// Characters printed, spaces included.
    pub chars: u64,
    /// Of those, spaces.
    pub spaces: u64,
    pub lines: u64,
    pub bells: u64,
}

impl Shown {
    pub fn is_empty(&self) -> bool {
        *self == Shown::default()
    }
}

/// Ticks a second, at most: the video's typing runs at 24, never closer than 40 ms.
pub const TICKS_PER_SECOND: f32 = 24.0;
/// The video blips a new line at most every 100 ms.
const BLIPS_PER_SECOND: f32 = 10.0;
const BELLS_PER_SECOND: f32 = 4.0;
/// A frame's ticks are spread over at most this long: after a pause, three characters typed
/// in a moment tick in a moment, not over the whole pause.
const SPREAD: Duration = Duration::from_micros(33_333);
/// Ticks a second while a flood of output is shown, more than [`TICKS_PER_SECOND`] can follow,
/// such as `cat` of a large file.
pub const FLOOD_TICKS_PER_SECOND: f32 = 8.0;
/// Output is a flood once it has been more than the ticks can follow for this long: one burst,
/// such as a line printed at once, is not.
const FLOOD_AFTER: f32 = 0.25;
/// A flood goes on this long after the last frame that showed more than the ticks could follow,
/// so that a flood read in pieces stays one.
const FLOOD_HOLD: f32 = 0.25;

/// A bucket that fills at `rate` a second up to `burst`, and from which each sound takes one.
#[derive(Clone, Copy, Debug)]
struct Bucket {
    tokens: f32,
    rate: f32,
    burst: f32,
}

impl Bucket {
    fn new(rate: f32, burst: f32) -> Bucket {
        Bucket { tokens: burst, rate, burst }
    }

    fn fill(&mut self, dt: f32) {
        self.tokens = (self.tokens + self.rate * dt).min(self.burst);
    }

    /// Takes up to `wanted`, and says how many it gave.
    fn take(&mut self, wanted: u64) -> u64 {
        let given = (wanted as f32).min(self.tokens.floor()).max(0.0);
        self.tokens -= given;
        given as u64
    }
}

/// What one frame plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Each sound, and how far into the frame it starts.
    pub sounds: Vec<(Effect, Duration)>,
}

/// One per terminal on screen.
#[derive(Clone, Debug)]
pub struct Pacer {
    ticks: Bucket,
    flood: Bucket,
    /// Seconds since the pacer was made.
    clock: f32,
    /// Since when, and until when last, output has been more than the ticks could follow.
    over_since: Option<f32>,
    over_last: f32,
    blips: Bucket,
    bells: Bucket,
}

impl Default for Pacer {
    fn default() -> Pacer {
        Pacer::new()
    }
}

impl Pacer {
    pub fn new() -> Pacer {
        Pacer {
            ticks: Bucket::new(TICKS_PER_SECOND, 3.0),
            flood: Bucket::new(FLOOD_TICKS_PER_SECOND, 1.0),
            clock: 0.0,
            over_since: None,
            over_last: 0.0,
            blips: Bucket::new(BLIPS_PER_SECOND, 2.0),
            bells: Bucket::new(BELLS_PER_SECOND, 1.0),
        }
    }

    /// The sounds for what was shown over the last `dt`.
    pub fn plan(&mut self, shown: Shown, dt: Duration) -> Plan {
        let spread = dt.min(SPREAD);
        let secs = dt.as_secs_f32().clamp(1e-3, 1.0);
        self.ticks.fill(secs);
        self.flood.fill(secs);
        self.clock += secs;
        self.blips.fill(secs);
        self.bells.fill(secs);
        let mut sounds = Vec::new();
        if shown.bells > 0 && self.bells.take(1) == 1 {
            sounds.push((Effect::Chime, Duration::ZERO));
        }
        // More than the ticks can follow for a while: a flood, which ticks more slowly while it
        // lasts and for a moment after. The ticks' own count goes on during a flood, so that it
        // still tells when the output is more than they could follow.
        let could = self.ticks.take(shown.chars);
        if could < shown.chars {
            self.over_since.get_or_insert(self.clock);
            self.over_last = self.clock;
        } else if self.clock - self.over_last > FLOOD_HOLD {
            self.over_since = None;
        }
        let flooding = self.over_since.is_some_and(|since| self.over_last - since >= FLOOD_AFTER);
        let ticks = if flooding { self.flood.take(shown.chars) } else { could };
        // The spaces' share of the ticks, so a line of words sounds like one.
        let spaces = (ticks * shown.spaces.min(shown.chars)).checked_div(shown.chars).unwrap_or(0);
        for i in 0..ticks {
            let at = spread.mul_f32(i as f32 / ticks as f32);
            // Spaces spread among the characters rather than bunched at the end.
            let space = spaces > 0 && (i * spaces / ticks) != ((i + 1) * spaces / ticks);
            sounds.push((if space { Effect::Space } else { Effect::Tick }, at));
        }
        let blips = self.blips.take(shown.lines);
        for i in 0..blips {
            sounds.push((Effect::Blip, spread.mul_f32(i as f32 / blips as f32)));
        }
        Plan { sounds }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_micros(16_667);

    fn count(plan: &Plan, effect: Effect) -> usize {
        plan.sounds.iter().filter(|(e, _)| *e == effect).count()
    }

    #[test]
    fn typing_ticks_once_a_character() {
        let mut p = Pacer::new();
        // One character a frame: 60 a second, more than the ticks can follow, so a flood after
        // a quarter of a second: no more than the limit, and in the second second the flood's.
        let mut ticks = [0; 2];
        for f in 0..120 {
            ticks[f / 60] += count(&p.plan(Shown { chars: 1, ..Shown::default() }, FRAME), Effect::Tick);
        }
        assert!(ticks[0] <= 27, "{ticks:?} ticks");
        assert!((7..=10).contains(&ticks[1]), "{ticks:?} ticks");
        // At typing speed, ten a second, every character ticks.
        let mut p = Pacer::new();
        let mut ticks = 0;
        for i in 0..60 {
            let chars = u64::from(i % 6 == 0);
            ticks += count(&p.plan(Shown { chars, ..Shown::default() }, FRAME), Effect::Tick);
        }
        assert_eq!(ticks, 10);
    }

    #[test]
    fn a_flood_ticks_eight_times_a_second_and_typing_speed_again_after() {
        let mut p = Pacer::new();
        let mut ticks = [0; 2];
        for f in 0..120 {
            let plan = p.plan(Shown { chars: 2_000, lines: 25, ..Shown::default() }, FRAME);
            ticks[f / 60] += count(&plan, Effect::Tick);
            assert!(plan.sounds.iter().all(|(_, at)| *at < FRAME));
        }
        // The first quarter of a second at the ticks' pace, then the flood's.
        assert!(ticks[0] <= 24, "{ticks:?} ticks");
        assert_eq!(ticks[1], 8, "{ticks:?} ticks");
        // The flood over, a quiet moment, and typing speed comes back.
        for _ in 0..30 {
            assert!(p.plan(Shown::default(), FRAME).sounds.is_empty());
        }
        let mut ticks = 0;
        for i in 0..60 {
            ticks += count(&p.plan(Shown { chars: u64::from(i % 6 == 0), ..Shown::default() }, FRAME), Effect::Tick);
        }
        assert_eq!(ticks, 10);
    }

    #[test]
    fn output_just_under_the_limit_ticks_every_character() {
        // 20 characters a second, arriving unevenly over frames of 45 ms, as a program
        // printing a character at a time does.
        let mut p = Pacer::new();
        let (mut shown, mut ticks, mut due) = (0, 0, 0.0f32);
        let frame = Duration::from_millis(45);
        for f in 0..200 {
            due += 20.0 * 0.045;
            let chars = due.floor() as u64 + u64::from(f % 7 == 3);
            due -= chars as f32;
            shown += chars;
            ticks += count(&p.plan(Shown { chars, ..Shown::default() }, frame), Effect::Tick);
        }
        assert!(ticks as u64 >= shown * 9 / 10, "{ticks} ticks for {shown} characters");
    }

    #[test]
    fn a_line_that_starts_with_a_burst_is_not_a_flood() {
        // Lines as a program prints them: a tag of 7 characters at once, then 20 one at a time
        // at 20 a second, in frames of 45 ms.
        let mut p = Pacer::new();
        let frame = Duration::from_millis(45);
        let (mut ticks, mut letters) = (0, 0);
        for _ in 0..6 {
            ticks += count(&p.plan(Shown { chars: 7, ..Shown::default() }, frame), Effect::Tick);
            for _ in 0..20 {
                let plan = p.plan(Shown { chars: 1, ..Shown::default() }, frame);
                ticks += count(&plan, Effect::Tick);
                letters += 1;
            }
        }
        // Each tag ticks a burst of 2 or 3, and every letter after it ticks.
        assert!(ticks >= letters + 6 * 2, "{ticks} ticks for {letters} letters and 6 tags");
    }

    #[test]
    fn a_small_burst_ticks_every_character() {
        let mut p = Pacer::new();
        let plan = p.plan(Shown { chars: 3, ..Shown::default() }, FRAME);
        assert_eq!(count(&plan, Effect::Tick), 3);
    }

    #[test]
    fn spaces_tick_quietly_in_their_share() {
        let mut p = Pacer::new();
        let plan = p.plan(Shown { chars: 3, spaces: 1, ..Shown::default() }, FRAME);
        assert_eq!(count(&plan, Effect::Space), 1);
        assert_eq!(count(&plan, Effect::Tick), 2);
    }

    #[test]
    fn lines_blip_and_bells_chime_within_their_limits() {
        let mut p = Pacer::new();
        let (mut blips, mut chimes) = (0, 0);
        for _ in 0..60 {
            let plan = p.plan(Shown { lines: 10, bells: 3, ..Shown::default() }, FRAME);
            blips += count(&plan, Effect::Blip);
            chimes += count(&plan, Effect::Chime);
        }
        assert!((10..=13).contains(&blips), "{blips} blips");
        assert!((4..=6).contains(&chimes), "{chimes} chimes");
    }

    #[test]
    fn after_a_pause_a_few_characters_tick_close_together() {
        let mut p = Pacer::new();
        let plan = p.plan(Shown { chars: 3, ..Shown::default() }, Duration::from_secs(10));
        assert!(plan.sounds.iter().all(|(_, at)| *at < SPREAD), "{:?}", plan.sounds);
    }

    #[test]
    fn nothing_shown_is_silence() {
        let mut p = Pacer::new();
        assert_eq!(p.plan(Shown::default(), FRAME), Plan::default());
    }
}
