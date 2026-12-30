// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A terminal tab: draws an `ony_term::Session`'s screen with GPUI and sends it the keys,
//! pastes, mouse and wheel. The colours, font size, scrollback and Option-as-Meta come from
//! the settings and follow them while the tab runs.
//!
//! The mouse selects text (double click: a word; triple click: a line), copied at once when
//! "Copy on select" is on. A program that asks for the mouse (vim, htop, tmux) gets it
//! instead; Shift held selects anyway, as in other terminals. Typed text arrives through
//! the platform's text input, so input methods (Chinese, Japanese, dead keys) work; the
//! text being composed shows at the cursor until it is committed.
//!
//! With terminal sound on, what the program shows is counted (ony_term::output) and played
//! when the view is drawn (term_sound.rs). Only a terminal on screen is drawn, so a background
//! tab, a locked window and, while "only while active" is on, another window make no sound. A
//! key pressed makes none of its own: its character ticks when the program shows it.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::mpsc;
use futures::StreamExt;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ony_term::mouse::{Action, Button};
use ony_term::{Command, CursorStyle, Key, Named, Notice, Rgb8, Screen, SelectKind, Session, Size, Typed};

use crate::app::{Copy, Paste};
use crate::prefs::Prefs;
use crate::strings::t;
use crate::term_sound;

/// Font and cell metrics, from the font and size.
#[derive(Clone)]
struct Metrics {
    font: Font,
    bold: Font,
    italic: Font,
    bold_italic: Font,
    size: Pixels,
    cell_width: Pixels,
    line_height: Pixels,
}

impl Metrics {
    /// The face for a cell's bold and italic attributes.
    fn font_for(&self, bold: bool, italic: bool) -> &Font {
        match (bold, italic) {
            (false, false) => &self.font,
            (true, false) => &self.bold,
            (false, true) => &self.italic,
            (true, true) => &self.bold_italic,
        }
    }
}

/// What a terminal tab tells its window.
pub enum TerminalEvent {
    /// The program set or reset the title.
    Title,
    /// The program has ended.
    Exited,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

/// The settings a terminal follows, as last applied.
#[derive(Clone, PartialEq)]
struct Applied {
    theme: String,
    /// The interface's surface, text and primary colours, which "Implicit" follows.
    colors: (u32, u32, u32),
    scrollback: usize,
    meta: bool,
}

pub struct TerminalView {
    session: Option<Session>,
    failed: Option<String>,
    focus: FocusHandle,
    title: Option<String>,
    exited: Option<Option<i32>>,
    scroll_remainder: f32,
    metrics: Option<Metrics>,
    applied: Option<Applied>,
    /// Where the grid was last drawn, for turning pointer positions into cells.
    grid_bounds: Bounds<Pixels>,
    /// The button the program was told is held.
    reported_button: Option<Button>,
    /// A selection in progress.
    selecting: bool,
    /// Text an input method is composing, shown at the cursor.
    marked: Option<String>,
    /// When input was first sent that the program has not answered since: no output came
    /// after it. A connection that has stopped answering (a dropped network, a hung server)
    /// echoes nothing back.
    unanswered_since: Option<Instant>,
    heard: Heard,
}

/// Counts a hidden tab saved up are older than this when it is shown again, and are not played.
const STALE: Duration = Duration::from_millis(250);
/// A tab first drawn this soon after it started plays the start sound; one restored in the
/// background and looked at later does not.
const START_SOUND_WITHIN: Duration = Duration::from_secs(2);

/// What this terminal showed for its sound and has not played yet.
struct Heard {
    pacer: ony_sound::Pacer,
    pending: ony_sound::Shown,
    /// When the first of `pending` came.
    since: Option<Instant>,
    /// When a frame last played.
    last: Option<Instant>,
    created: Instant,
    /// A frame was heard: the start sound played then, if it was soon enough.
    started: bool,
    /// The program ended, and the end sound waits to play.
    ended: bool,
    /// Its connection says `OnyTermSound: off`.
    silent: bool,
}

impl Heard {
    fn new() -> Heard {
        Heard {
            pacer: ony_sound::Pacer::new(),
            pending: ony_sound::Shown::default(),
            since: None,
            last: None,
            created: Instant::now(),
            started: false,
            ended: false,
            silent: false,
        }
    }

    fn add(&mut self, s: ony_term::Shown) {
        let p = &mut self.pending;
        p.chars += s.chars;
        p.spaces += s.spaces;
        p.lines += s.lines;
        p.bells += s.bells;
        self.since.get_or_insert_with(Instant::now);
    }

    /// The sounds of one frame, drawn now, with the characters shown and the time they took;
    /// `None` when this terminal may not be heard. What waited is gone either way.
    fn frame(&mut self, audible: bool, now: Instant) -> Option<(ony_sound::Plan, u64, Duration)> {
        let dt = self.last.map_or(Duration::from_millis(16), |l| now.saturating_duration_since(l));
        self.last = Some(now);
        let fresh = self.since.is_some_and(|s| now.saturating_duration_since(s) < STALE);
        let shown = std::mem::take(&mut self.pending);
        self.since = None;
        let ended = std::mem::take(&mut self.ended);
        if !audible {
            // A window is drawn once before it comes to the front: the start sound waits for
            // the first frame that is heard.
            return None;
        }
        let start = !self.started && now.saturating_duration_since(self.created) < START_SOUND_WITHIN;
        self.started = true;
        let shown = if fresh { shown } else { ony_sound::Shown::default() };
        let mut plan = self.pacer.plan(shown, dt);
        if start {
            plan.sounds.insert(0, (ony_sound::Effect::Start, Duration::ZERO));
        }
        if ended && fresh {
            plan.sounds.push((ony_sound::Effect::End, Duration::ZERO));
        }
        Some((plan, shown.chars, dt))
    }
}

/// Text typed or pasted, for its echo: a line break echoes as a new line.
fn typed_text(text: &str) -> Vec<Typed> {
    let mut typed = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                typed.push(Typed::Enter);
            }
            '\t' => typed.push(Typed::Edit),
            c if c.is_control() => {}
            c => typed.push(Typed::Char(c)),
        }
    }
    typed
}

impl TerminalView {
    pub fn new(command: Command, cx: &mut Context<Self>) -> TerminalView {
        let (tx, mut rx) = mpsc::unbounded::<()>();
        let wake = Arc::new(move || {
            let _ = tx.unbounded_send(());
        });
        let initial = Size { columns: 80, lines: 24, cell_width: 8, cell_height: 16 };
        let scrollback = Prefs::global(cx).scrollback_lines();
        let (session, failed) = match Session::spawn(&command, initial, scrollback, wake) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(format!("Could not start {}: {e}", command.program.display()))),
        };
        // Woken from the reading thread; many wakes in a burst become one redraw.
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                if this.update(cx, |view, cx| view.on_wake(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe_global::<Prefs>(|view, cx| {
            view.metrics = None;
            view.apply_prefs(cx);
            cx.notify();
        })
        .detach();
        // The interface's theme changed: "Implicit" follows it.
        cx.observe_global::<gpui_kit::component::Theme>(|view, cx| {
            view.apply_prefs(cx);
            cx.notify();
        })
        .detach();
        let mut view = TerminalView {
            session,
            failed,
            focus: cx.focus_handle(),
            title: None,
            exited: None,
            scroll_remainder: 0.0,
            metrics: None,
            applied: None,
            grid_bounds: Bounds::default(),
            reported_button: None,
            selecting: false,
            marked: None,
            unanswered_since: None,
            heard: Heard::new(),
        };
        view.apply_prefs(cx);
        view
    }

    /// The theme, scrollback and Option-as-Meta of the settings.
    fn apply_prefs(&mut self, cx: &mut Context<Self>) {
        self.count_for_sound(cx);
        let p = Prefs::global(cx);
        let wanted = Applied {
            theme: p.terminal_theme(),
            colors: crate::theme::terminal_colors(cx),
            scrollback: p.scrollback_lines(),
            meta: p.option_as_meta(),
        };
        if self.applied.as_ref() == Some(&wanted) {
            return;
        }
        if let Some(s) = &mut self.session {
            let (background, foreground, cursor) = wanted.colors;
            s.theme = ony_term::theme_for(&wanted.theme, background, foreground, cursor);
            // Option types characters on a Mac (Option-E, é) unless it is set to be Meta;
            // Alt is Meta elsewhere, as in other terminals there.
            s.alt_is_meta = if cfg!(target_os = "macos") { wanted.meta } else { true };
            if self.applied.as_ref().is_none_or(|a| a.scrollback != wanted.scrollback) {
                s.set_scrollback(wanted.scrollback);
            }
        }
        self.applied = Some(wanted);
    }

    /// The program's output is counted while a sound setting is on and its connection does
    /// not silence it.
    fn count_for_sound(&mut self, cx: &App) {
        let on = term_sound::wanted(cx) && !self.heard.silent;
        if let Some(s) = &self.session {
            s.output().set_counting(on);
        }
        if !on {
            self.heard.pending = ony_sound::Shown::default();
            self.heard.since = None;
        }
    }

    /// `OnyTermSound: off` on its connection, or a folder it inherits from.
    pub fn set_silent(&mut self, silent: bool, cx: &mut Context<Self>) {
        self.heard.silent = silent;
        self.count_for_sound(cx);
    }

    /// Whether the program's output is being counted for sound, for the tests.
    #[cfg(test)]
    pub(crate) fn counting(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.output().is_counting())
    }

    /// Plays what was shown since the last frame, if this terminal may be heard now.
    fn sound_frame(&mut self, window: &Window, cx: &App) {
        let audible = term_sound::wanted(cx)
            && !self.heard.silent
            && self.session.is_some()
            && (window.is_window_active() || !Prefs::global(cx).sound_only_while_active());
        if let Some((plan, chars, dt)) = self.heard.frame(audible, Instant::now()) {
            term_sound::frame(&plan, chars, dt, cx);
        }
    }

    /// Its connection silences it.
    pub(crate) fn silent(&self) -> bool {
        self.heard.silent
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// The screen as it is now: what the program last printed, for reading ssh's refusal of a
    /// changed host key once it has ended, and for the tests.
    pub(crate) fn screen(&self) -> Option<Screen> {
        self.session.as_ref().map(Session::screen)
    }

    /// The title the program set.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Whether the program has ended.
    pub fn exited(&self) -> bool {
        self.exited.is_some() || self.session.is_none()
    }

    /// Whether the program ended by itself, with status 0: an `exit` typed, not a connection
    /// refused or lost.
    pub fn exited_cleanly(&self) -> bool {
        self.exited == Some(Some(0))
    }

    /// How long input sent to the program has gone unanswered, if it has: nothing came back
    /// since it was sent.
    pub fn unanswered_for(&self) -> Option<Duration> {
        self.unanswered_since.map(|since| since.elapsed())
    }

    /// Input went to the program: it is unanswered until the program prints something.
    fn sent_input(&mut self) {
        self.unanswered_since.get_or_insert_with(Instant::now);
    }

    /// For the tests: input sent `ago`, still unanswered.
    #[cfg(test)]
    pub(crate) fn unanswered_since_for_test(&mut self, ago: Duration) {
        self.unanswered_since = Some(Instant::now() - ago);
    }

    /// Sends text to the program as if typed. For the screenshot tool and tests.
    #[allow(dead_code)]
    pub fn type_text(&self, text: &str) {
        if let Some(s) = &self.session {
            s.write(text.as_bytes().to_vec());
        }
    }

    fn on_wake(&mut self, cx: &mut Context<Self>) {
        // The program printed something (or ended): it is answering.
        self.unanswered_since = None;
        let Some(session) = &mut self.session else { return };
        let shown = session.output().take();
        if !shown.is_empty() {
            self.heard.add(shown);
        }
        for notice in session.notices() {
            match notice {
                Notice::Title(t) => {
                    self.title = Some(t);
                    cx.emit(TerminalEvent::Title);
                }
                Notice::ResetTitle => {
                    self.title = None;
                    cx.emit(TerminalEvent::Title);
                }
                Notice::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
                Notice::Exited(code) => {
                    self.exited = Some(code);
                    if session.output().is_counting() {
                        self.heard.ended = true;
                        self.heard.since.get_or_insert_with(Instant::now);
                    }
                    cx.emit(TerminalEvent::Exited);
                }
                Notice::Bell => {}
            }
        }
        cx.notify();
    }

    fn metrics(&mut self, window: &Window, cx: &App) -> Metrics {
        if let Some(m) = &self.metrics {
            return m.clone();
        }
        let size = px(Prefs::global(cx).terminal_font_size());
        let font = font(crate::fonts::MONO);
        let bold = Font { weight: FontWeight::BOLD, ..font.clone() };
        let italic = Font { style: FontStyle::Italic, ..font.clone() };
        let bold_italic = Font { style: FontStyle::Italic, ..bold.clone() };
        let ts = window.text_system();
        let id = ts.resolve_font(&font);
        let cell_width = ts.advance(id, size, 'm').map(|s| s.width).unwrap_or(px(8.));
        let m = Metrics { font, bold, italic, bold_italic, size, cell_width, line_height: (size * 1.25).round() };
        self.metrics = Some(m.clone());
        m
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let ks = &event.keystroke;
        if ks.modifiers.platform || self.marked.is_some() {
            // Command/Super shortcuts belong to the app; while an input method composes,
            // the keys are its.
            return;
        }
        let mods =
            ony_term::Modifiers { shift: ks.modifiers.shift, alt: ks.modifiers.alt, control: ks.modifiers.control };
        let key = match named(&ks.key) {
            Some(n) => Key::Named(n),
            // Control and Meta combinations go by the key, not by what the layout would type
            // with Option held (option-b types "∫" on a Mac).
            None if ks.modifiers.control || (ks.modifiers.alt && session.alt_is_meta) => {
                Key::Text(if ks.key == "space" { " ".into() } else { ks.key.clone() })
            }
            // Plain text comes through the text input (replace_text_in_range), so input
            // methods can compose it.
            None => return,
        };
        // The keys typed make no sound, even echoed: Return echoes a new line; the other named
        // keys and Control or Meta ones edit the line. Said before the key is sent, which its
        // echo may follow at once.
        let typed = if key == Key::Named(Named::Enter) { Typed::Enter } else { Typed::Edit };
        session.output().typed(&[typed]);
        if session.key(&key, mods) {
            session.clear_selection();
            self.sent_input();
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.session.as_ref().and_then(Session::selection_text) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let (Some(s), Some(text)) = (&self.session, cx.read_from_clipboard().and_then(|c| c.text())) {
            s.clear_selection();
            s.output().typed(&typed_text(&text));
            s.paste(&text);
            self.sent_input();
            cx.notify();
        }
    }

    /// The cell under a point, and whether the point is on its right half.
    fn cell_at(&self, position: Point<Pixels>) -> Option<(usize, usize, bool)> {
        let m = self.metrics.as_ref()?;
        let s = self.session.as_ref()?.size();
        let x = (position.x - self.grid_bounds.origin.x).max(px(0.));
        let y = (position.y - self.grid_bounds.origin.y).max(px(0.));
        let col_f = x / m.cell_width;
        let col = (col_f.floor() as usize).min(s.columns.saturating_sub(1) as usize);
        let line = ((y / m.line_height).floor() as usize).min(s.lines.saturating_sub(1) as usize);
        Some((line, col, col_f.fract() > 0.5))
    }

    /// Whether the program gets the mouse: it asked, and Shift is not held.
    fn reports_mouse(&self, modifiers: &Modifiers) -> bool {
        !modifiers.shift && self.session.as_ref().is_some_and(|s| s.mouse_reporting().active())
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some((line, col, right)) = self.cell_at(event.position) else { return };
        let Some(session) = &self.session else { return };
        let button = match event.button {
            MouseButton::Left => Button::Left,
            MouseButton::Middle => Button::Middle,
            MouseButton::Right => Button::Right,
            _ => return,
        };
        if self.reports_mouse(&event.modifiers) {
            if session.mouse(button, Action::Press, line, col, None, mods(&event.modifiers)) {
                self.reported_button = Some(button);
            }
            // The program has the right button, so the menu does not open.
            cx.stop_propagation();
            return;
        }
        match event.button {
            MouseButton::Left => {
                let kind = match event.click_count {
                    2 => SelectKind::Word,
                    n if n >= 3 => SelectKind::Line,
                    _ => SelectKind::Simple,
                };
                session.select_start(line, col, right, kind);
                self.selecting = true;
                if kind != SelectKind::Simple {
                    self.finish_selection(cx);
                }
                cx.notify();
            }
            // The middle button pastes, as on Linux.
            MouseButton::Middle => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    session.paste(&text);
                    self.sent_input();
                }
            }
            _ => {}
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((line, col, right)) = self.cell_at(event.position) else { return };
        let Some(session) = &self.session else { return };
        if self.reports_mouse(&event.modifiers) {
            let held = self.reported_button.filter(|_| event.pressed_button.is_some());
            session.mouse(Button::None, Action::Motion, line, col, held, mods(&event.modifiers));
            return;
        }
        if self.selecting && event.pressed_button == Some(MouseButton::Left) {
            session.select_update(line, col, right);
            cx.notify();
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((line, col, _)) = self.cell_at(event.position) else { return };
        if let Some(button) = self.reported_button.take() {
            if let Some(s) = &self.session {
                s.mouse(button, Action::Release, line, col, None, mods(&event.modifiers));
            }
            return;
        }
        if self.selecting {
            self.finish_selection(cx);
        }
    }

    /// The end of a selection: copied when "Copy on select" is on.
    fn finish_selection(&mut self, cx: &mut Context<Self>) {
        self.selecting = false;
        if Prefs::global(cx).copy_on_select() {
            if let Some(text) = self.session.as_ref().and_then(Session::selection_text) {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let line_height = self.metrics.as_ref().map(|m| m.line_height).unwrap_or(px(16.));
        let lines = match event.delta {
            ScrollDelta::Lines(p) => p.y,
            ScrollDelta::Pixels(p) => p.y / line_height,
        } + self.scroll_remainder;
        let whole = lines.trunc();
        self.scroll_remainder = lines - whole;
        let n = whole as i32;
        if n == 0 {
            return;
        }
        let at = self.cell_at(event.position);
        let report = self.reports_mouse(&event.modifiers);
        let Some(session) = &self.session else { return };
        if report {
            // A program with the mouse gets the wheel too.
            let (line, col, _) = at.unwrap_or((0, 0, false));
            let button = if n > 0 { Button::WheelUp } else { Button::WheelDown };
            for _ in 0..n.unsigned_abs() {
                session.mouse(button, Action::Press, line, col, None, mods(&event.modifiers));
            }
        } else if session.alternate_screen() {
            // vim, less: the wheel becomes arrow keys.
            let key = Key::Named(if n > 0 { Named::Up } else { Named::Down });
            for _ in 0..n.unsigned_abs() {
                session.key(&key, ony_term::Modifiers::default());
            }
        } else {
            session.scroll(n);
        }
        cx.notify();
    }
}

fn mods(m: &Modifiers) -> ony_term::Modifiers {
    ony_term::Modifiers { shift: m.shift, alt: m.alt, control: m.control }
}

fn named(key: &str) -> Option<Named> {
    Some(match key {
        "enter" => Named::Enter,
        "backspace" => Named::Backspace,
        "tab" => Named::Tab,
        "escape" => Named::Escape,
        "up" => Named::Up,
        "down" => Named::Down,
        "left" => Named::Left,
        "right" => Named::Right,
        "home" => Named::Home,
        "end" => Named::End,
        "pageup" => Named::PageUp,
        "pagedown" => Named::PageDown,
        "insert" => Named::Insert,
        "delete" => Named::Delete,
        f if f.len() >= 2 && f.starts_with('f') => Named::F(f[1..].parse().ok()?),
        _ => return None,
    })
}

fn hsla(c: Rgb8) -> Hsla {
    rgb(((c.0 as u32) << 16) | ((c.1 as u32) << 8) | c.2 as u32).into()
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The platform's text input: what is typed, and what an input method composes. The
/// terminal has no text of its own to offer, so the ranges are those of the composition.
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        self.marked.clone()
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let len = self.marked.as_ref().map(|m| m.encode_utf16().count()).unwrap_or(0);
        Some(UTF16Selection { range: len..len, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|m| 0..m.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        if let Some(s) = &self.session {
            if !text.is_empty() {
                s.output().typed(&typed_text(text));
                s.key(&Key::Text(text.to_owned()), ony_term::Modifiers::default());
                s.clear_selection();
                self.sent_input();
            }
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!text.is_empty()).then(|| text.to_owned());
        cx.notify();
    }

    /// Where the input method's window goes: at the cursor.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let m = self.metrics.as_ref()?;
        let s = self.session.as_ref()?;
        let (line, col) = s.screen().cursor;
        let origin = self.grid_bounds.origin + point(m.cell_width * col as f32, m.line_height * line as f32);
        Some(Bounds::new(origin, gpui_kit::size(m.cell_width, m.line_height)))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    #[allow(refining_impl_trait)]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.sound_frame(window, cx);
        let m = self.metrics(window, cx);
        let Some(session) = &self.session else {
            let text = self.failed.clone().unwrap_or_default();
            return div()
                .track_focus(&self.focus)
                .size_full()
                .p_4()
                .text_color(cx.theme().danger)
                .child(text)
                .into_any_element();
        };
        let screen = session.screen();
        let focused = self.focus.is_focused(window);
        let entity = cx.entity();
        let exited = self.exited;
        let background = hsla(screen.background);
        let marked = self.marked.clone();
        let focus = self.focus.clone();

        let grid = canvas(
            {
                let m = m.clone();
                let entity = entity.clone();
                move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                    // The size follows the space the tab has.
                    let columns = (bounds.size.width / m.cell_width).floor().max(1.) as u16;
                    let lines = (bounds.size.height / m.line_height).floor().max(1.) as u16;
                    let size = Size {
                        columns,
                        lines,
                        cell_width: f32::from(m.cell_width) as u16,
                        cell_height: f32::from(m.line_height) as u16,
                    };
                    let changed = entity.update(cx, |view, _| {
                        view.grid_bounds = bounds;
                        let Some(session) = &mut view.session else { return false };
                        let changed = session.size() != size;
                        session.resize(size);
                        changed
                    });
                    if changed {
                        window.refresh();
                    }
                }
            },
            move |bounds, (), window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                paint(&screen, &m, bounds, focused, marked.as_deref(), window, cx)
            },
        )
        .size_full();

        div()
            .id("terminal")
            .track_focus(&self.focus)
            .key_context("Terminal")
            .on_key_down(cx.listener(Self::key_down))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_scroll(cx.listener(Self::scroll))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .cursor(gpui_kit::CursorStyle::IBeam)
            .size_full()
            .bg(background)
            .p_1()
            .flex()
            .flex_col()
            .child(div().flex_1().overflow_hidden().child(grid))
            .when_some(exited, |d, code| {
                let text = match code {
                    Some(c) => crate::strings::tf("Ony.Tab.EndedCode", &[&c.to_string()]),
                    None => crate::strings::t("Ony.Tab.Ended").to_owned(),
                };
                // The status bar's colours: the line belongs to the tab, not to the screen.
                d.child(
                    div()
                        .px_2()
                        .py_1()
                        .bg(cx.theme().status_bar)
                        .border_t_1()
                        .border_color(cx.theme().status_bar_border)
                        .text_color(cx.theme().muted_foreground)
                        .text_sm()
                        .child(text),
                )
            })
            .context_menu(context_menu(cx.entity().downgrade(), self.focus.clone()))
            .into_any_element()
    }
}

/// The menu of a right click (or Shift-F10): Copy, when something is selected, and Paste, when
/// the clipboard holds text; then the nested tab and the splits. A program that takes the mouse (htop, vim) gets the right click
/// instead, unless Shift is held, as for selecting.
fn context_menu(
    view: WeakEntity<TerminalView>,
    focus: FocusHandle,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, cx| {
        let selected = view
            .upgrade()
            .and_then(|v| v.read(cx).session.as_ref().and_then(Session::selection_text))
            .is_some_and(|t| !t.is_empty());
        let pastable = cx.read_from_clipboard().and_then(|c| c.text()).is_some_and(|t| !t.is_empty());
        // The splits go to the workspace, which knows the tab this terminal is in.
        menu.action_context(focus.clone())
            .menu_with_disabled(t("Ony.Menu.Copy"), Box::new(Copy), !selected)
            .menu_with_disabled(t("Ony.Menu.Paste"), Box::new(Paste), !pastable)
            .separator()
            .menu(t("Ony.Terminal.NewTab"), Box::new(crate::app::NewTerminalTab))
            .menu(t("Ony.Terminal.SplitLeft"), Box::new(crate::app::SplitLeft))
            .menu(t("Ony.Terminal.SplitRight"), Box::new(crate::app::SplitRight))
            .menu(t("Ony.Terminal.SplitUp"), Box::new(crate::app::SplitUp))
            .menu(t("Ony.Terminal.SplitDown"), Box::new(crate::app::SplitDown))
            .separator()
            .menu(t("Ony.Terminal.ClosePane"), Box::new(crate::app::ClosePane))
    }
}

/// Paints the screen: backgrounds, then text run by run, then the cursor.
fn paint(
    screen: &Screen,
    m: &Metrics,
    bounds: Bounds<Pixels>,
    focused: bool,
    marked: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let origin = bounds.origin;
    let cell =
        |line: usize, col: usize| point(origin.x + m.cell_width * col as f32, origin.y + m.line_height * line as f32);
    let selection = hsla(Rgb8(0x44, 0x5a, 0x7a));

    for (line, row) in screen.cells.iter().enumerate() {
        // Backgrounds, merged into runs of one colour.
        let mut col = 0;
        while col < row.len() {
            let bg = if row[col].selected { selection } else { hsla(row[col].bg) };
            let start = col;
            while col < row.len() && (if row[col].selected { selection } else { hsla(row[col].bg) }) == bg {
                col += 1;
            }
            if bg != hsla(screen.background) {
                let size = gpui_kit::size(m.cell_width * (col - start) as f32, m.line_height);
                window.paint_quad(fill(Bounds::new(cell(line, start), size), bg));
            }
        }

        // Text: segments of one-cell characters share a shaped line, forced onto the grid;
        // a wide character is shaped on its own across its two cells.
        let mut seg_start = 0;
        let mut text = String::new();
        let mut runs: Vec<TextRun> = Vec::new();
        let flush = |start: usize, text: &mut String, runs: &mut Vec<TextRun>, window: &mut Window, cx: &mut App| {
            if !text.trim().is_empty() {
                let shaped = window.text_system().shape_line(text.clone().into(), m.size, runs, Some(m.cell_width));
                let _ = shaped.paint(cell(line, start), m.line_height, TextAlign::Left, None, window, cx);
            }
            text.clear();
            runs.clear();
        };
        let mut col = 0;
        while col < row.len() {
            let c = &row[col];
            let run = TextRun {
                len: c.c.len_utf8(),
                font: m.font_for(c.bold, c.italic).clone(),
                color: hsla(c.fg),
                background_color: None,
                underline: c.underline.then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(hsla(c.fg)),
                    wavy: false,
                }),
                strikethrough: c.strikeout.then(|| StrikethroughStyle { thickness: px(1.), color: Some(hsla(c.fg)) }),
            };
            if c.wide {
                flush(seg_start, &mut text, &mut runs, window, cx);
                let shaped = window.text_system().shape_line(c.c.to_string().into(), m.size, &[run], None);
                let _ = shaped.paint(cell(line, col), m.line_height, TextAlign::Left, None, window, cx);
                col += 2;
                seg_start = col;
                continue;
            }
            text.push(c.c);
            match runs.last_mut() {
                Some(last)
                    if last.font == run.font
                        && last.color == run.color
                        && last.underline == run.underline
                        && last.strikethrough == run.strikethrough =>
                {
                    last.len += run.len
                }
                _ => runs.push(run),
            }
            col += 1;
        }
        flush(seg_start, &mut text, &mut runs, window, cx);
    }

    // The cursor: a block when the tab has the keyboard, an outline when it does not.
    let (line, col) = screen.cursor;
    if screen.cursor_style != CursorStyle::Hidden && line < screen.lines && col < screen.columns {
        let at = cell(line, col);
        let color = hsla(screen.cursor_color);
        let width = if screen.cells[line][col].wide { m.cell_width * 2. } else { m.cell_width };
        let block = Bounds::new(at, gpui_kit::size(width, m.line_height));
        match (screen.cursor_style, focused) {
            (CursorStyle::Block, true) => {
                window.paint_quad(fill(block, color));
                let c = &screen.cells[line][col];
                if c.c != ' ' {
                    let run = TextRun {
                        len: c.c.len_utf8(),
                        font: m.font_for(c.bold, c.italic).clone(),
                        color: hsla(screen.background),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = window.text_system().shape_line(c.c.to_string().into(), m.size, &[run], None);
                    let _ = shaped.paint(at, m.line_height, TextAlign::Left, None, window, cx);
                }
            }
            (CursorStyle::Underline, _) => window.paint_quad(fill(
                Bounds::new(point(at.x, at.y + m.line_height - px(2.)), gpui_kit::size(width, px(2.))),
                color,
            )),
            (CursorStyle::Bar, _) => {
                window.paint_quad(fill(Bounds::new(at, gpui_kit::size(px(2.), m.line_height)), color))
            }
            _ => window.paint_quad(outline(block, color, BorderStyle::Solid)),
        }
    }

    // Text an input method is composing, underlined at the cursor.
    if let Some(text) = marked {
        let at = cell(line.min(screen.lines.saturating_sub(1)), col.min(screen.columns.saturating_sub(1)));
        let fg = screen.cells.first().and_then(|r| r.first()).map(|c| c.fg).unwrap_or(Rgb8(0xe5, 0xe5, 0xe5));
        let run = TextRun {
            len: text.len(),
            font: m.font.clone(),
            color: hsla(fg),
            background_color: Some(hsla(screen.background)),
            underline: Some(UnderlineStyle { thickness: px(1.), color: Some(hsla(fg)), wavy: false }),
            strikethrough: None,
        };
        let shaped = window.text_system().shape_line(text.to_owned().into(), m.size, &[run], None);
        let _ = shaped.paint(at, m.line_height, TextAlign::Left, None, window, cx);
    }
}
