// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Keeping a remote desktop awake: the small pointer moves that stop it locking itself while
//! the person is reading it rather than typing in it.
//!
//! Windows puts its inactivity timer back to zero on any input the session sends, so a move
//! of a pixel or two is enough. Only the pointer is moved: a click or a key could land on
//! something in the session, and a move with no button held cannot.
//!
//! When and where is decided here, with no session to send it to, so the rules can be read
//! and tested on their own. The RDP view asks [`KeepAwake::due`] on a timer and sends what
//! [`KeepAwake::nudge`] gives it.

use std::time::Duration;

/// How far a nudge moves the pointer, in the desktop's own pixels.
const STEP: i32 = 3;

/// Decides when the pointer is moved for the person, and where to.
#[derive(Debug)]
pub struct KeepAwake {
    idle_after: Duration,
    every: Duration,
    /// The gap being waited out: `every` plus up to half of it again, redrawn after every
    /// nudge so the moves are not the clockwork a glance at the session would show them as.
    gap: Duration,
    seed: u64,
}

impl KeepAwake {
    /// `idle_after`: how long the person's own input has to have stopped first. `every`: how
    /// often to move the pointer while it has.
    pub fn new(idle_after: Duration, every: Duration) -> KeepAwake {
        // The clock is randomness enough for a few pixels and a few seconds, and it keeps
        // the crate free of a dependency for it.
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| u64::from(d.subsec_nanos()) ^ d.as_secs());
        KeepAwake::with_seed(idle_after, every, seed)
    }

    /// With the randomness fixed, so a test can say what the next nudge will be.
    pub fn with_seed(idle_after: Duration, every: Duration, seed: u64) -> KeepAwake {
        let mut keep = KeepAwake { idle_after, every, gap: every, seed: seed | 1 };
        keep.gap = keep.draw_gap();
        keep
    }

    /// Whether to move the pointer now: the person's own input stopped `idle_for` ago, and
    /// the last move Ony made was `since_nudge` ago.
    pub fn due(&self, idle_for: Duration, since_nudge: Duration) -> bool {
        idle_for >= self.idle_after && since_nudge >= self.gap
    }

    /// Where to move the pointer: a few pixels from `from`, inside a desktop `desktop`
    /// pixels across. The gap to the next nudge is drawn here as well.
    ///
    /// Never the point it is already on, which would tell the server nothing happened —
    /// except on a desktop one pixel wide, where there is nowhere else to be.
    pub fn nudge(&mut self, from: (i32, i32), desktop: (u32, u32)) -> (i32, i32) {
        self.gap = self.draw_gap();
        let (width, height) = (desktop.0.max(1) as i32, desktop.1.max(1) as i32);
        let from = (from.0.clamp(0, width - 1), from.1.clamp(0, height - 1));
        for _ in 0..8 {
            let to = (
                (from.0 + self.between(-STEP, STEP)).clamp(0, width - 1),
                (from.1 + self.between(-STEP, STEP)).clamp(0, height - 1),
            );
            if to != from {
                return to;
            }
        }
        // Eight draws all landing on the same pixel: a desktop with nowhere to go.
        (if from.0 == 0 { width - 1 } else { 0 }, from.1)
    }

    /// xorshift64*, which is as much randomness as a nudge needs.
    fn random(&mut self) -> u64 {
        let mut x = self.seed;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number from `low` to `high`, both included.
    fn between(&mut self, low: i32, high: i32) -> i32 {
        let span = u64::try_from(i64::from(high) - i64::from(low) + 1).unwrap_or(1).max(1);
        low + (self.random() % span) as i32
    }

    fn draw_gap(&mut self) -> Duration {
        let spread = (self.every.as_millis() / 2) as u64;
        self.every + Duration::from_millis(self.random() % (spread + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keep() -> KeepAwake {
        KeepAwake::with_seed(Duration::from_secs(60), Duration::from_secs(40), 12345)
    }

    #[test]
    fn nothing_is_sent_while_the_person_is_there() {
        let k = keep();
        assert!(!k.due(Duration::from_secs(59), Duration::from_secs(600)), "still typing a moment ago");
        assert!(k.due(Duration::from_secs(60), Duration::from_secs(600)), "idle long enough");
    }

    #[test]
    fn the_gap_between_nudges_is_the_interval_and_a_little() {
        let mut k = keep();
        let idle = Duration::from_secs(600);
        for _ in 0..20 {
            // Never sooner than the interval, never more than half as long again.
            assert!(!k.due(idle, Duration::from_secs(39)), "a nudge came early");
            assert!(k.due(idle, Duration::from_secs(61)), "a nudge came late");
            k.nudge((100, 100), (1920, 1080));
        }
    }

    #[test]
    fn a_nudge_moves_a_few_pixels_and_stays_on_the_desktop() {
        let mut k = keep();
        let mut from = (0, 0);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let to = k.nudge(from, (1920, 1080));
            assert_ne!(to, from, "a nudge that moves nowhere says nothing to the server");
            assert!((0..1920).contains(&to.0) && (0..1080).contains(&to.1), "{to:?} is off the desktop");
            assert!((to.0 - from.0).abs() <= STEP && (to.1 - from.1).abs() <= STEP, "{from:?} to {to:?} is a jump");
            seen.insert(to);
            from = to;
        }
        assert!(seen.len() > 20, "the nudges keep landing on the same few pixels");
    }

    #[test]
    fn a_desktop_with_nowhere_to_go_is_not_a_panic() {
        let mut k = keep();
        assert_eq!(k.nudge((0, 0), (1, 1)), (0, 0));
        // A pointer the session left outside the desktop comes back onto it.
        let to = k.nudge((5000, 5000), (800, 600));
        assert!((0..800).contains(&to.0) && (0..600).contains(&to.1), "{to:?}");
    }
}
