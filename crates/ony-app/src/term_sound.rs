// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The terminal's sound (README.md, "Terminal sound"): the audio output, open only while a
//! sound setting is on, and the settings sent to it. A terminal view sends what it showed with
//! [`frame`]; which terminal may be heard is the view's to decide (terminal_view.rs). Each
//! window says with [`music_here`] whether a terminal is on screen in it, and the music plays
//! while one is, or while Settings plays it with [`set_preview`].

use std::time::Duration;

use gpui_kit::{App, Global, WindowId};
use ony_sound::{Command, Mood, Plan, Sound, Style};

use crate::prefs::Prefs;

#[derive(Clone, Copy, PartialEq)]
struct Applied {
    style: Style,
    effects_volume: f32,
    muted: bool,
    mood: Mood,
    seed: u64,
    music_volume: f32,
}

pub(crate) struct TermSound {
    sound: Option<Sound>,
    /// For the tests: a handle with no audio output, kept whatever the settings say, whose
    /// orders the tests read.
    detached: bool,
    /// The output did not open. Tried again once sound has been turned off and on.
    failed: bool,
    applied: Option<Applied>,
    /// The windows that said a terminal is on screen in them, and whether one is.
    here: Vec<(WindowId, bool)>,
    /// Whether the music was last told to play.
    playing: Option<bool>,
    /// Settings' Play is on: the music plays with no terminal on screen.
    preview: bool,
}

impl Global for TermSound {}

/// In the tests, with no audio output, whatever the settings say: what would be played waits
/// for [`sent`]. The tests run side by side and share a preferences file, so one turning sound
/// on must not make another open the computer's speakers.
///
/// A screenshot run with `ONY_SCREENSHOT_SOUND` keeps the orders instead, for the recording.
pub(crate) fn init(cx: &mut App) {
    let recording = cfg!(feature = "screenshot") && std::env::var_os("ONY_SCREENSHOT_SOUND").is_some();
    let detached = cfg!(test) || recording;
    cx.set_global(TermSound {
        sound: if recording { Some(Sound::recorded()) } else { detached.then(Sound::detached) },
        detached,
        failed: false,
        applied: None,
        here: Vec::new(),
        playing: None,
        preview: false,
    });
    cx.observe_global::<Prefs>(apply).detach();
    apply(cx);
}

/// Whether terminals count what they show for sound: a sound setting is on.
pub(crate) fn wanted(cx: &App) -> bool {
    let p = Prefs::global(cx);
    p.sound_effects() || p.music()
}

fn apply(cx: &mut App) {
    let p = Prefs::global(cx);
    let on = p.sound_effects() || p.music();
    let music = p.music();
    let applied = Applied {
        style: p.sound_style(),
        effects_volume: p.sound_effects_volume(),
        muted: p.sound_muted(),
        mood: p.music_mood(),
        seed: p.music_seed(),
        music_volume: p.music_volume(),
    };
    let s = cx.global_mut::<TermSound>();
    if !music && s.preview {
        // Music turned off: the preview stops with it, and is not on when music comes back.
        s.preview = false;
        if let Some(sound) = &s.sound {
            sound.send(Command::MusicPreview(false));
        }
    }
    if !s.detached {
        if !on {
            // Off: no stream at all, so Ony uses no audio device and no time on it.
            s.sound = None;
            s.failed = false;
            s.applied = None;
            s.playing = None;
            return;
        }
        if s.sound.is_none() && !s.failed {
            match Sound::open() {
                Ok(sound) => s.sound = Some(sound),
                Err(e) => {
                    eprintln!("ony: terminal sound: {e}");
                    s.failed = true;
                }
            }
        }
    }
    let Some(sound) = &s.sound else { return };
    let before = s.applied;
    if before != Some(applied) {
        sound.send(Command::Style(applied.style));
        sound.send(Command::EffectsVolume(applied.effects_volume));
        sound.send(Command::Mute(applied.muted));
        sound.send(Command::MusicVolume(applied.music_volume));
        if before.is_none_or(|b| (b.mood, b.seed) != (applied.mood, applied.seed)) {
            sound.send(Command::Music { mood: applied.mood, seed: applied.seed });
        }
        s.applied = Some(applied);
    }
    tell_playing(s, music);
}

/// Tells the music whether to play: it is on, and a terminal is on screen in a window or
/// Settings is playing it.
fn tell_playing(s: &mut TermSound, music: bool) {
    let playing = music && (s.preview || s.here.iter().any(|(_, here)| *here));
    if let Some(sound) = &s.sound {
        if s.playing != Some(playing) {
            sound.send(Command::MusicPlaying(playing));
            s.playing = Some(playing);
        }
    }
}

/// A window says whether a terminal that may be heard is on screen in it; a window closing
/// says no.
pub(crate) fn music_here(window: WindowId, here: bool, cx: &mut App) {
    let music = Prefs::global(cx).music();
    let Some(s) = cx.try_global::<TermSound>() else { return };
    if s.here.iter().any(|(w, h)| *w == window && *h == here) {
        return;
    }
    let s = cx.global_mut::<TermSound>();
    match s.here.iter_mut().find(|(w, _)| *w == window) {
        Some(entry) => entry.1 = here,
        None => s.here.push((window, here)),
    }
    s.here.retain(|(_, here)| *here);
    tell_playing(s, music);
}

/// Whether Settings is playing the music.
pub(crate) fn previewing(cx: &App) -> bool {
    cx.try_global::<TermSound>().is_some_and(|s| s.preview)
}

/// Settings' Play and Stop: the music plays, with no terminal on screen, as it does while a
/// terminal shows some text. Only while music is on.
pub(crate) fn set_preview(on: bool, cx: &mut App) {
    let music = Prefs::global(cx).music();
    let on = on && music;
    let Some(s) = cx.try_global::<TermSound>() else { return };
    if s.preview == on {
        return;
    }
    let s = cx.global_mut::<TermSound>();
    s.preview = on;
    if let Some(sound) = &s.sound {
        sound.send(Command::MusicPreview(on));
    }
    tell_playing(s, music);
}

/// Plays what a frame of a terminal on screen showed: its effects while they are on, and how
/// busy it is to the music while that is.
pub(crate) fn frame(plan: &Plan, chars: u64, seconds: Duration, cx: &App) {
    let p = Prefs::global(cx);
    let (effects, music) = (p.sound_effects(), p.music());
    let Some(sound) = cx.try_global::<TermSound>().and_then(|t| t.sound.as_ref()) else { return };
    if effects && !plan.sounds.is_empty() {
        sound.play(plan);
    }
    if music && chars > 0 {
        sound.send(Command::Shown { chars: chars.min(u64::from(u32::MAX)) as u32, seconds: seconds.as_secs_f32() });
    }
}

/// For a recording: every order sent, and when.
#[cfg(feature = "screenshot")]
pub(crate) fn recording(cx: &App) -> Vec<(std::time::Instant, Command)> {
    cx.try_global::<TermSound>().and_then(|t| t.sound.as_ref()).map(Sound::recording).unwrap_or_default()
}

/// For the tests: what was sent since the last call.
#[cfg(test)]
pub(crate) fn sent(cx: &App) -> Vec<Command> {
    cx.try_global::<TermSound>().and_then(|t| t.sound.as_ref()).map(Sound::sent).unwrap_or_default()
}
