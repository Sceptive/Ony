// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Terminal sound in the window (term_sound.rs, terminal_view.rs): which terminal is heard,
//! and that a key pressed alone makes no sound. The sound goes to a handle with no audio
//! output, whose orders the tests read. Unix only: the programs are shell scripts.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use ony_sound::{Command, Effect};

use crate::prefs::Prefs;
use crate::terminal_view::TerminalView;
use crate::ui_tests::setup;

fn sh(script: &str) -> ony_term::Command {
    ony_term::Command {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), script.into()],
        ..Default::default()
    }
}

/// A window with a terminal running `script`, sound on and the window in front unless
/// `active` is false.
fn terminal(cx: &mut TestAppContext, script: &str, active: bool) -> (AnyWindowHandle, Entity<TerminalView>) {
    setup(cx);
    cx.update(|cx| {
        Prefs::update(cx, |p| {
            p.set("terminalSoundEffects", true);
            p.set("terminalSoundMuted", false);
            p.set("terminalSoundOnlyWhileActive", true);
        });
        crate::term_sound::sent(cx);
    });
    let command = sh(script);
    let mut view = None;
    let window: AnyWindowHandle = cx
        .add_window(|window, cx| {
            let v = cx.new(|cx| TerminalView::new(command, cx));
            view = Some(v.clone());
            Root::new(v, window, cx)
        })
        .into();
    if active {
        cx.update_window(window, |_, w, _| w.activate_window()).unwrap();
    }
    cx.run_until_parked();
    (window, view.unwrap())
}

/// Long enough to hear what a program prints every tenth of a second.
const QUIET: Duration = Duration::from_millis(800);
const LONG: Duration = Duration::from_secs(5);

fn played(commands: &[Command]) -> Vec<Effect> {
    commands
        .iter()
        .filter_map(|c| match c {
            Command::Play { effect, .. } => Some(*effect),
            _ => None,
        })
        .collect()
}

fn close(cx: &mut TestAppContext, window: AnyWindowHandle, view: Entity<TerminalView>) {
    drop(view);
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalSoundEffects", false)));
    cx.run_until_parked();
}

/// Collects what was sent while `done` does not hold, for up to `max`.
async fn listen(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<TerminalView>,
    max: Duration,
    mut done: impl FnMut(&[Command]) -> bool,
) -> Vec<Command> {
    let mut all = Vec::new();
    let start = std::time::Instant::now();
    loop {
        // A redraw, as the window makes one a frame while the screen changes.
        cx.update_window(window, |_, w, cx| {
            view.update(cx, |_, cx| cx.notify());
            w.refresh();
        })
        .unwrap();
        cx.run_until_parked();
        all.extend(cx.update(|cx| crate::term_sound::sent(cx)));
        if done(&all) || start.elapsed() > max {
            return all;
        }
        cx.background_executor.timer(Duration::from_millis(30)).await;
    }
}

#[gpui_kit::test]
async fn what_the_program_shows_ticks_and_a_key_alone_is_silent(cx: &mut TestAppContext) {
    // No echo: the key reaches the program and nothing appears until it answers.
    let (window, view) = terminal(cx, "stty -echo; read line; printf 'hi there\\n'; sleep 5", true);
    let first = listen(cx, window, &view, LONG, |c| played(c).contains(&Effect::Start)).await;
    assert!(played(&first).contains(&Effect::Start), "the start sound: {first:?}");

    cx.update_window(window, |_, w, cx| {
        let focus = view.read(cx).focus_handle().clone();
        w.focus(&focus, cx);
        w.press("x", cx);
    })
    .unwrap();
    let after_key = listen(cx, window, &view, QUIET, |_| false).await;
    assert!(played(&after_key).is_empty(), "a key alone made {:?}", played(&after_key));

    cx.update_window(window, |_, w, cx| w.press("enter", cx)).unwrap();
    let answer = listen(cx, window, &view, LONG, |c| played(c).contains(&Effect::Blip)).await;
    let effects = played(&answer);
    assert!(effects.contains(&Effect::Tick), "the answer ticks: {effects:?}");
    assert!(effects.contains(&Effect::Blip), "and its new line blips: {effects:?}");
    close(cx, window, view);
}

/// The keys typed make no sound even when the program echoes them, as a shell does: only what
/// it prints in answer ticks and blips.
#[gpui_kit::test]
async fn typing_is_silent_even_when_echoed(cx: &mut TestAppContext) {
    let (window, view) = terminal(cx, "read line; sleep 0.6; printf 'hi there\\n'; sleep 5", true);
    let first = listen(cx, window, &view, LONG, |c| played(c).contains(&Effect::Start)).await;
    assert!(played(&first).contains(&Effect::Start), "the start sound: {first:?}");

    cx.update_window(window, |_, w, cx| {
        let focus = view.read(cx).focus_handle().clone();
        w.focus(&focus, cx);
        for key in ["e", "c", "h", "o", "space", "m", "e", "backspace", "e"] {
            w.press(key, cx);
        }
    })
    .unwrap();
    let echoed = listen(cx, window, &view, QUIET, |_| false).await;
    assert!(played(&echoed).is_empty(), "the echo of keys made {:?}", played(&echoed));

    cx.update_window(window, |_, w, cx| w.press("enter", cx)).unwrap();
    let enter = listen(cx, window, &view, Duration::from_millis(400), |_| false).await;
    assert!(played(&enter).is_empty(), "the echo of Enter made {:?}", played(&enter));

    let answer = listen(cx, window, &view, LONG, |c| played(c).contains(&Effect::Blip)).await;
    let effects = played(&answer);
    assert!(effects.contains(&Effect::Tick), "the answer ticks: {effects:?}");
    assert!(effects.contains(&Effect::Blip), "and its new line blips: {effects:?}");
    close(cx, window, view);
}

#[gpui_kit::test]
async fn a_window_not_in_front_is_silent_unless_settings_say_otherwise(cx: &mut TestAppContext) {
    let (window, view) = terminal(cx, "while true; do printf 'tick '; sleep 0.1; done", false);
    let heard = listen(cx, window, &view, QUIET, |_| false).await;
    assert!(played(&heard).is_empty(), "behind another window: {:?}", played(&heard));

    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalSoundOnlyWhileActive", false)));
    let heard = listen(cx, window, &view, LONG, |c| played(c).contains(&Effect::Tick)).await;
    assert!(played(&heard).contains(&Effect::Tick), "any window, once Settings allow it");
    close(cx, window, view);
}

#[gpui_kit::test]
async fn a_silent_connection_and_sound_turned_off_make_nothing(cx: &mut TestAppContext) {
    let (window, view) = terminal(cx, "while true; do printf 'tick\\n'; sleep 0.1; done", true);
    let heard = listen(cx, window, &view, LONG, |c| played(c).contains(&Effect::Tick)).await;
    assert!(played(&heard).contains(&Effect::Tick), "heard while on: {heard:?}");

    view.update(cx, |v, cx| v.set_silent(true, cx));
    cx.update(|cx| crate::term_sound::sent(cx));
    let heard = listen(cx, window, &view, QUIET, |_| false).await;
    assert!(played(&heard).is_empty(), "OnyTermSound off: {:?}", played(&heard));
    assert!(!view.read_with(cx, |v, _| v.counting()), "and nothing is counted");

    view.update(cx, |v, cx| v.set_silent(false, cx));
    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalSoundEffects", false)));
    cx.update(|cx| crate::term_sound::sent(cx));
    let heard = listen(cx, window, &view, QUIET, |_| false).await;
    assert!(played(&heard).is_empty(), "Settings off: {:?}", played(&heard));
    assert!(!view.read_with(cx, |v, _| v.counting()), "and nothing is counted");
    close(cx, window, view);
}

#[gpui_kit::test]
async fn mute_is_sent_to_the_sound(cx: &mut TestAppContext) {
    let (window, view) = terminal(cx, "sleep 5", true);
    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalSoundMuted", true)));
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert!(sent.contains(&Command::Mute(true)), "{sent:?}");
    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalSoundStyle", "typewriter")));
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert!(sent.contains(&Command::Style(ony_sound::Style::Typewriter)), "{sent:?}");
    close(cx, window, view);
}

/// Whether the music was last told to play, from what was sent.
fn music_playing(commands: &[Command]) -> Option<bool> {
    commands.iter().rev().find_map(|c| match c {
        Command::MusicPlaying(on) => Some(*on),
        _ => None,
    })
}

#[gpui_kit::test]
async fn the_music_plays_while_a_terminal_tab_is_on_screen_in_front(cx: &mut TestAppContext) {
    use crate::ui_tests::{file_with_connection, open};

    setup(cx);
    cx.update(|cx| {
        Prefs::update(cx, |p| {
            p.set("terminalMusic", true);
            p.set("terminalSoundOnlyWhileActive", true);
        })
    });
    crate::workspace::TEST_SHELL.with(|s| *s.borrow_mut() = Some(sh("exec cat")));
    let (path, _) = file_with_connection("music.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update_window(window, |_, w, _| w.activate_window()).unwrap();
    cx.run_until_parked();
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert_ne!(music_playing(&sent), Some(true), "no terminal tab yet: {sent:?}");
    let music = sent.iter().find(|c| matches!(c, Command::Music { .. }));
    assert!(music.is_some(), "the piece from Settings: {sent:?}");

    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open_shell(window, cx))).unwrap();
    cx.run_until_parked();
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert_eq!(music_playing(&sent), Some(true), "a terminal on screen: {sent:?}");

    // Generate: a new piece, sent as such.
    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalMusicSeed", 77)));
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert!(sent.iter().any(|c| matches!(c, Command::Music { seed: 77, .. })), "{sent:?}");

    let tab = cx.update(|cx| ws.read(cx).active.expect("the shell's tab"));
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.close_focused(tab, window, cx))).unwrap();
    cx.run_until_parked();
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert_eq!(music_playing(&sent), Some(false), "no terminal tab: {sent:?}");

    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalMusic", false)));
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Settings' Play: the music plays with no terminal on screen, and stops with Stop, when the
/// settings window closes, and when music is turned off.
#[gpui_kit::test]
fn settings_plays_the_music_until_stopped_or_closed(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| {
        Prefs::update(cx, |p| p.set("terminalMusic", true));
        crate::term_sound::sent(cx);
    });
    let open_settings = |cx: &mut TestAppContext| -> AnyWindowHandle {
        cx.add_window(|window, cx| {
            let v = cx.new(|cx| crate::settings::SettingsView::new(window, cx));
            Root::new(v, window, cx)
        })
        .into()
    };
    let window = open_settings(cx);
    cx.run_until_parked();
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert_ne!(music_playing(&sent), Some(true), "no terminal and no Play: {sent:?}");

    cx.update(|cx| crate::term_sound::set_preview(true, cx));
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert!(sent.contains(&Command::MusicPreview(true)), "{sent:?}");
    assert_eq!(music_playing(&sent), Some(true), "Play: {sent:?}");
    assert!(cx.update(|cx| crate::term_sound::previewing(cx)));

    cx.update(|cx| crate::term_sound::set_preview(false, cx));
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert_eq!(music_playing(&sent), Some(false), "Stop: {sent:?}");

    cx.update(|cx| crate::term_sound::set_preview(true, cx));
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert_eq!(music_playing(&sent), Some(false), "Settings closed: {sent:?}");
    assert!(!cx.update(|cx| crate::term_sound::previewing(cx)));

    let _window = open_settings(cx);
    cx.update(|cx| crate::term_sound::set_preview(true, cx));
    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalMusic", false)));
    let sent = cx.update(|cx| crate::term_sound::sent(cx));
    assert!(sent.contains(&Command::MusicPreview(false)), "music off: {sent:?}");
    assert_eq!(music_playing(&sent), Some(false), "music off: {sent:?}");
    assert!(!cx.update(|cx| crate::term_sound::previewing(cx)));
}
