// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! One program running in a pseudo-terminal (ConPTY on Windows), with alacritty_terminal
//! keeping the screen. The PTY is read on alacritty's own thread; the interface takes
//! snapshots and is woken when there is something new.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::Term;

use crate::keys::{self, Key, Modes, Modifiers};
use crate::mouse::{self, Action, Button, Reporting};
use crate::output::{CountingPty, OutputCounter};
use crate::screen::{snapshot, Screen, Theme};

/// What to run.
#[derive(Clone, Debug, Default)]
pub struct Command {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Added to the environment the app was started with.
    pub env: Vec<(String, String)>,
    pub working_directory: Option<PathBuf>,
    /// Windows: the arguments go on the command line as they are, not quoted for the C
    /// runtime. For `cmd.exe /C <line>`, which parses its command line itself and would take
    /// that quoting's `\"` as part of the line. No effect elsewhere.
    pub verbatim_args: bool,
}

/// The size of the terminal in cells, and of one cell in pixels (programs may ask).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: u16,
    pub lines: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines as usize
    }
    fn screen_lines(&self) -> usize {
        self.lines as usize
    }
    fn columns(&self) -> usize {
        self.columns as usize
    }
}

impl From<Size> for WindowSize {
    fn from(s: Size) -> WindowSize {
        WindowSize { num_lines: s.lines, num_cols: s.columns, cell_width: s.cell_width, cell_height: s.cell_height }
    }
}

/// How a drag selects: by character, by word (a double click), or by line (a triple click).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectKind {
    Simple,
    Word,
    Line,
}

/// What the interface hears about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Title(String),
    ResetTitle,
    Bell,
    /// The program asked to put text on the clipboard (OSC 52).
    Copy(String),
    /// The program has ended, with its exit code when there is one. The tab stays, showing
    /// the last screen, as mRemoteNXT's dead tabs do.
    Exited(Option<i32>),
}

/// Sends alacritty's events to the session, and wakes the interface.
#[derive(Clone)]
struct Listener {
    tx: Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.tx.send(event);
        (self.wake)();
    }
}

pub struct Session {
    term: Arc<FairMutex<Term<Listener>>>,
    notifier: Notifier,
    events: Receiver<Event>,
    output: Arc<OutputCounter>,
    size: Size,
    exited: bool,
    pub theme: Theme,
    pub alt_is_meta: bool,
}

impl Session {
    /// Starts `command`. `wake` is called, from the reading thread, whenever there is new
    /// output or a notice; the interface then calls [`Session::notices`] and redraws.
    pub fn spawn(
        command: &Command,
        size: Size,
        scrollback: usize,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Session> {
        let mut env: HashMap<String, String> = command.env.iter().cloned().collect();
        env.entry("TERM".into()).or_insert_with(|| "xterm-256color".into());
        env.entry("COLORTERM".into()).or_insert_with(|| "truecolor".into());
        let options = tty::Options {
            shell: Some(tty::Shell::new(command.program.display().to_string(), command.args.clone())),
            working_directory: command.working_directory.clone(),
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: !command.verbatim_args,
        };
        let output = Arc::new(OutputCounter::default());
        let pty = CountingPty::new(tty::new(&options, size.into(), 0)?, output.clone());
        let (tx, events) = channel();
        let listener = Listener { tx, wake };
        let config = Config { scrolling_history: scrollback, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();
        Ok(Session { term, notifier, events, output, size, exited: false, theme: Theme::default(), alt_is_meta: true })
    }

    /// What the program shows, counted for the terminal's sound; off until
    /// [`OutputCounter::set_counting`] turns it on.
    pub fn output(&self) -> &Arc<OutputCounter> {
        &self.output
    }

    /// Handles what alacritty asked for (answers to the program's queries go straight back to
    /// it) and returns what the interface should act on.
    pub fn notices(&mut self) -> Vec<Notice> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::PtyWrite(text) => self.notifier.notify(text.into_bytes()),
                Event::TextAreaSizeRequest(format) => {
                    let reply = format(self.size.into());
                    self.notifier.notify(reply.into_bytes());
                }
                Event::ColorRequest(index, format) => {
                    let theme = &self.theme;
                    let c = if index < 256 {
                        theme.indexed(index as u8)
                    } else if index == 256 {
                        theme.foreground
                    } else {
                        theme.background
                    };
                    let reply = format(alacritty_terminal::vte::ansi::Rgb { r: c.0, g: c.1, b: c.2 });
                    self.notifier.notify(reply.into_bytes());
                }
                Event::Title(t) => out.push(Notice::Title(t)),
                Event::ResetTitle => out.push(Notice::ResetTitle),
                Event::Bell => out.push(Notice::Bell),
                Event::ClipboardStore(_, text) => out.push(Notice::Copy(text)),
                Event::ChildExit(status) => {
                    if !self.exited {
                        self.exited = true;
                        out.push(Notice::Exited(status.code()));
                    }
                }
                Event::Exit => {
                    if !self.exited {
                        self.exited = true;
                        out.push(Notice::Exited(None));
                    }
                }
                // Reading the clipboard for the program (OSC 52 query) is refused: a remote
                // machine has no business reading this one's clipboard.
                Event::ClipboardLoad(..) | Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange => {}
            }
        }
        out
    }

    pub fn exited(&self) -> bool {
        self.exited
    }

    pub fn screen(&self) -> Screen {
        snapshot(&self.term.lock(), &self.theme)
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        if !self.exited {
            self.notifier.notify(bytes.into());
        }
    }

    /// A key press. Typing jumps back to the bottom of the scrollback, as terminals do.
    /// Returns whether anything was sent.
    pub fn key(&self, key: &Key, modifiers: Modifiers) -> bool {
        let modes = Modes { app_cursor: self.mode().contains(TermMode::APP_CURSOR), alt_is_meta: self.alt_is_meta };
        match keys::encode(key, modifiers, modes) {
            Some(bytes) => {
                self.term.lock().scroll_display(Scroll::Bottom);
                self.write(bytes);
                true
            }
            None => false,
        }
    }

    pub fn paste(&self, text: &str) {
        let bracketed = self.mode().contains(TermMode::BRACKETED_PASTE);
        self.term.lock().scroll_display(Scroll::Bottom);
        self.write(keys::paste(text, bracketed));
    }

    /// Scrolls the view through the history; positive is up, into older lines.
    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    /// In the alternate screen (vim, less) there is no history to scroll, so the wheel is sent
    /// to the program as arrow keys, as other terminals do.
    pub fn alternate_screen(&self) -> bool {
        self.mode().contains(TermMode::ALT_SCREEN)
    }

    pub fn resize(&mut self, size: Size) {
        if size == self.size || size.columns == 0 || size.lines == 0 {
            return;
        }
        self.size = size;
        self.term.lock().resize(size);
        self.notifier.on_resize(size.into());
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Changes how many lines of history are kept.
    pub fn set_scrollback(&self, lines: usize) {
        let config = Config { scrolling_history: lines, ..Config::default() };
        self.term.lock().set_options(config);
    }

    /// A point on the screen as shown (row 0 at the top of the view) in the grid's terms.
    fn grid_point(&self, line: usize, column: usize) -> Point {
        let term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let line = (line as i32).min(self.size.lines as i32 - 1) - offset;
        Point::new(Line(line), Column(column.min(self.size.columns.saturating_sub(1) as usize)))
    }

    /// Starts a selection at a cell; `right_half` says which half of it the pointer is on.
    pub fn select_start(&self, line: usize, column: usize, right_half: bool, kind: SelectKind) {
        let point = self.grid_point(line, column);
        let side = if right_half { Side::Right } else { Side::Left };
        let ty = match kind {
            SelectKind::Simple => SelectionType::Simple,
            SelectKind::Word => SelectionType::Semantic,
            SelectKind::Line => SelectionType::Lines,
        };
        self.term.lock().selection = Some(Selection::new(ty, point, side));
    }

    /// Extends the selection to a cell.
    pub fn select_update(&self, line: usize, column: usize, right_half: bool) {
        let point = self.grid_point(line, column);
        let side = if right_half { Side::Right } else { Side::Left };
        if let Some(s) = self.term.lock().selection.as_mut() {
            s.update(point, side);
        }
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    /// The selected text, if anything is selected.
    pub fn selection_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|s| !s.is_empty())
    }

    /// What the program asked to hear from the mouse.
    pub fn mouse_reporting(&self) -> Reporting {
        Reporting::from_mode(self.mode())
    }

    /// Sends a mouse event to the program, if it asked for such events. Returns whether it
    /// was sent.
    pub fn mouse(
        &self,
        button: Button,
        action: Action,
        line: usize,
        column: usize,
        held: Option<Button>,
        m: Modifiers,
    ) -> bool {
        match mouse::encode(self.mouse_reporting(), button, action, column, line, held, m) {
            Some(bytes) => {
                self.write(bytes);
                true
            }
            None => false,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}
