// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! What a terminal shows, counted for its sound. The pseudo-terminal is wrapped in
//! [`CountingPty`], whose reader hands alacritty every byte unchanged and, while counting is on,
//! runs a copy through `vte`'s parser. The counts go into atomic integers, which the interface
//! takes once a frame with [`OutputCounter::take`]. Nothing that was printed is kept.
//!
//! The keys typed make no sound: the interface says what was typed with
//! [`OutputCounter::typed`], and its echo, the same characters printed back in order, is not
//! counted. Anything else printed is, and ends the wait for the echo.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite};
use alacritty_terminal::vte::{Params, Parser, Perform};
use polling::{Event, PollMode, Poller};

/// What was shown since the last [`OutputCounter::take`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// Characters printed, spaces included. Colours, cursor moves and other escape sequences are
    /// not characters.
    pub chars: u64,
    /// Of those, spaces.
    pub spaces: u64,
    /// Line feeds.
    pub lines: u64,
    /// The screen cleared: `CSI 2 J`, `CSI 3 J` or a reset, `ESC c`.
    pub clears: u64,
    /// The alternate screen taken or given back, as `vim`, `less` and `htop` do: `CSI ? 1049 h`
    /// and `l`, and the older 47 and 1047.
    pub screens: u64,
    pub bells: u64,
}

impl Shown {
    pub fn is_empty(&self) -> bool {
        *self == Shown::default()
    }
}

/// A key typed, for its echo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Text: echoed as the same character.
    Char(char),
    /// Return: echoed as a new line.
    Enter,
    /// A key that edits the line, such as an arrow, Tab, Backspace or a Control key: what it
    /// draws again on the line is its echo, up to the next new line.
    Edit,
}

/// How long the echo of a key is waited for, even from a server far away.
pub const ECHO_WAIT: Duration = Duration::from_secs(1);

/// The echo still expected of the keys typed.
#[derive(Debug, Default)]
struct Echo {
    expect: VecDeque<Typed>,
    /// An editing key was typed: what is printed is its echo until a new line.
    editing: bool,
    until: Option<Instant>,
}

impl Echo {
    fn expire(&mut self, now: Instant) {
        if self.until.is_some_and(|u| now >= u) {
            *self = Echo::default();
        }
    }

    fn waiting(&self) -> bool {
        self.editing || !self.expect.is_empty()
    }

    /// Whether `c`, printed, is the echo of a key.
    fn printed(&mut self, c: char) -> bool {
        if self.expect.front() == Some(&Typed::Char(c)) {
            self.expect.pop_front();
            return true;
        }
        if self.editing {
            return true;
        }
        // Not the echo: the program is printing, and the keys will not be echoed.
        self.expect.clear();
        false
    }

    /// Whether a new line is the echo of Return.
    fn new_line(&mut self) -> bool {
        self.editing = false;
        match self.expect.iter().position(|t| *t == Typed::Enter) {
            Some(at) => {
                self.expect.drain(..=at);
                true
            }
            None => {
                self.expect.clear();
                false
            }
        }
    }
}

/// The counts of one terminal, shared between its reading thread and the interface.
#[derive(Debug, Default)]
pub struct OutputCounter {
    on: AtomicBool,
    /// Set while an echo is expected, so the reader takes the lock only then.
    echo_expected: AtomicBool,
    echo: Mutex<Echo>,
    chars: AtomicU64,
    spaces: AtomicU64,
    lines: AtomicU64,
    clears: AtomicU64,
    screens: AtomicU64,
    bells: AtomicU64,
}

impl OutputCounter {
    /// Off, the reader only checks this flag: nothing is parsed or counted.
    pub fn set_counting(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on {
            self.take();
        }
    }

    pub fn is_counting(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Keys were typed: their echo, printed within [`ECHO_WAIT`], is not counted.
    pub fn typed(&self, keys: &[Typed]) {
        if keys.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut echo = self.echo.lock().unwrap_or_else(|e| e.into_inner());
        echo.expire(now);
        for key in keys {
            match key {
                Typed::Edit => echo.editing = true,
                key => echo.expect.push_back(*key),
            }
        }
        echo.until = Some(now + ECHO_WAIT);
        self.echo_expected.store(true, Ordering::Release);
    }

    /// What was shown since the last call, and zero from now.
    pub fn take(&self) -> Shown {
        Shown {
            chars: self.chars.swap(0, Ordering::Relaxed),
            spaces: self.spaces.swap(0, Ordering::Relaxed),
            lines: self.lines.swap(0, Ordering::Relaxed),
            clears: self.clears.swap(0, Ordering::Relaxed),
            screens: self.screens.swap(0, Ordering::Relaxed),
            bells: self.bells.swap(0, Ordering::Relaxed),
        }
    }

    fn add(&self, s: Shown) {
        if s.is_empty() {
            return;
        }
        self.chars.fetch_add(s.chars, Ordering::Relaxed);
        self.spaces.fetch_add(s.spaces, Ordering::Relaxed);
        self.lines.fetch_add(s.lines, Ordering::Relaxed);
        self.clears.fetch_add(s.clears, Ordering::Relaxed);
        self.screens.fetch_add(s.screens, Ordering::Relaxed);
        self.bells.fetch_add(s.bells, Ordering::Relaxed);
    }
}

/// Counts one block of bytes into a [`Shown`], which is added to the shared counts once a read,
/// leaving out the echo of keys typed.
struct Count<'a>(&'a mut Shown, Option<&'a mut Echo>);

impl Perform for Count<'_> {
    fn print(&mut self, c: char) {
        if self.1.as_mut().is_some_and(|e| e.printed(c)) {
            return;
        }
        self.0.chars += 1;
        if c == ' ' {
            self.0.spaces += 1;
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            b'\n' => {
                if !self.1.as_mut().is_some_and(|e| e.new_line()) {
                    self.0.lines += 1;
                }
            }
            0x07 => self.0.bells += 1,
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], _ignore: bool, action: char) {
        let first = |p: &Params| p.iter().next().and_then(|v| v.first().copied()).unwrap_or(0);
        match (intermediates, action) {
            ([], 'J') if matches!(first(params), 2 | 3) => self.0.clears += 1,
            ([b'?'], 'h' | 'l') if params.iter().any(|p| matches!(p.first(), Some(1049 | 1047 | 47))) => {
                self.0.screens += 1;
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        if intermediates.is_empty() && byte == b'c' {
            self.0.clears += 1;
        }
    }
}

/// Counts bytes, keeping the parser's place between reads, so a sequence split over two reads
/// is still one sequence.
pub(crate) struct Counting {
    counter: Arc<OutputCounter>,
    /// Made when counting starts, dropped when it stops, so a sequence half-read when it stopped
    /// does not confuse the next count.
    parser: Option<Parser>,
}

impl Counting {
    pub(crate) fn new(counter: Arc<OutputCounter>) -> Counting {
        Counting { counter, parser: None }
    }

    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        if !self.counter.is_counting() {
            self.parser = None;
            return;
        }
        let mut shown = Shown::default();
        let parser = self.parser.get_or_insert_with(Parser::new);
        if self.counter.echo_expected.load(Ordering::Acquire) {
            let mut echo = self.counter.echo.lock().unwrap_or_else(|e| e.into_inner());
            echo.expire(Instant::now());
            parser.advance(&mut Count(&mut shown, Some(&mut echo)), bytes);
            if !echo.waiting() {
                self.counter.echo_expected.store(false, Ordering::Release);
            }
        } else {
            parser.advance(&mut Count(&mut shown, None), bytes);
        }
        self.counter.add(shown);
    }
}

/// The reader alacritty reads the terminal through.
pub struct Tee {
    pty: tty::Pty,
    counting: Counting,
}

impl Read for Tee {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.pty.reader().read(buf)?;
        self.counting.feed(&buf[..n]);
        Ok(n)
    }
}

/// The system's pseudo-terminal with a counting reader; everything else goes straight to it.
pub struct CountingPty {
    tee: Tee,
}

impl CountingPty {
    pub fn new(pty: tty::Pty, counter: Arc<OutputCounter>) -> CountingPty {
        CountingPty { tee: Tee { pty, counting: Counting::new(counter) } }
    }
}

impl EventedReadWrite for CountingPty {
    type Reader = Tee;
    type Writer = <tty::Pty as EventedReadWrite>::Writer;

    unsafe fn register(&mut self, poller: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        // SAFETY: the pty is registered for as long as alacritty registers this, which owns it.
        unsafe { self.tee.pty.register(poller, event, mode) }
    }

    fn reregister(&mut self, poller: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        self.tee.pty.reregister(poller, event, mode)
    }

    fn deregister(&mut self, poller: &Arc<Poller>) -> io::Result<()> {
        self.tee.pty.deregister(poller)
    }

    fn reader(&mut self) -> &mut Tee {
        &mut self.tee
    }

    fn writer(&mut self) -> &mut Self::Writer {
        self.tee.pty.writer()
    }
}

impl EventedPty for CountingPty {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.tee.pty.next_child_event()
    }
}

impl OnResize for CountingPty {
    fn on_resize(&mut self, size: WindowSize) {
        self.tee.pty.on_resize(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(chunks: &[&[u8]]) -> Shown {
        let counter = Arc::new(OutputCounter::default());
        counter.set_counting(true);
        let mut c = Counting::new(counter.clone());
        for chunk in chunks {
            c.feed(chunk);
        }
        counter.take()
    }

    fn count_typed(typed: &[Typed], chunks: &[&[u8]]) -> Shown {
        let counter = Arc::new(OutputCounter::default());
        counter.set_counting(true);
        counter.typed(typed);
        let mut c = Counting::new(counter.clone());
        for chunk in chunks {
            c.feed(chunk);
        }
        counter.take()
    }

    #[test]
    fn the_echo_of_keys_typed_is_not_counted_but_the_answer_is() {
        use Typed::{Char, Edit, Enter};
        // A shell echoes "ls" and the new line, then prints the answer.
        let s = count_typed(&[Char('l'), Char('s'), Enter], &[b"l", b"\x1b[0ms\r\n", b"a b\r\n"]);
        assert_eq!((s.chars, s.spaces, s.lines), (3, 1, 1), "{s:?}");
        // No echo (a password, or `stty -echo`): the answer is all counted.
        let s = count_typed(&[Char('x'), Enter], &[b"hi there\r\n"]);
        assert_eq!((s.chars, s.lines), (8, 1), "{s:?}");
        // Backspace draws the line again; the next key and Return are still its echo.
        let s = count_typed(&[Char('a'), Edit, Char('b'), Enter], &[b"a\x08 \x08b\r\nok\r\n"]);
        assert_eq!((s.chars, s.lines), (2, 1), "{s:?}");
        // Control-C: "^C" and the new line are its, the prompt after them the shell's.
        let s = count_typed(&[Edit], &[b"^C\r\n$ "]);
        assert_eq!((s.chars, s.lines), (2, 1), "{s:?}");
    }

    #[test]
    fn the_echo_is_waited_for_only_so_long() {
        let counter = Arc::new(OutputCounter::default());
        counter.set_counting(true);
        counter.typed(&[Typed::Char('a')]);
        counter.echo.lock().unwrap().until = Some(Instant::now() - Duration::from_millis(1));
        let mut c = Counting::new(counter.clone());
        c.feed(b"a");
        assert_eq!(counter.take().chars, 1);
    }

    #[test]
    fn printed_characters_and_spaces_are_counted_and_colours_are_not() {
        let s = count(&[b"\x1b[1;31mhello\x1b[0m wide \xe2\x96\x88\x1b[10;5H!"]);
        // "hello" 5, " " 1, "wide" 4, " " 1, the block 1, "!" 1.
        assert_eq!(s.chars, 13);
        assert_eq!(s.spaces, 2);
        assert_eq!(Shown { chars: 0, spaces: 0, ..s }, Shown::default());
    }

    #[test]
    fn line_feeds_and_bells_are_counted_and_a_title_is_not_a_bell() {
        let s = count(&[b"one\r\ntwo\r\n\x07\x1b]0;title\x07"]);
        assert_eq!((s.lines, s.bells, s.chars), (2, 1, 6));
    }

    #[test]
    fn clears_and_the_alternate_screen_are_counted() {
        let s = count(&[b"\x1b[2J\x1b[H\x1b[3J\x1b[J\x1b[1J\x1bc"]);
        assert_eq!(s.clears, 3, "2J, 3J and ESC c; not J or 1J");
        let s = count(&[b"\x1b[?1049h\x1b[?25l\x1b[?1049l\x1b[?47h\x1b[?1;1047l"]);
        assert_eq!(s.screens, 4, "1049 twice, 47 and 1047; not 25");
    }

    #[test]
    fn a_sequence_split_over_two_reads_is_one_sequence() {
        let s = count(&[b"ab\x1b[3", b"1mcd\x1b[?10", b"49h\xe2\x96", b"\x88"]);
        assert_eq!(s.chars, 5, "a b c d and the block");
        assert_eq!(s.screens, 1);
    }

    #[test]
    fn take_empties_the_counts() {
        let counter = Arc::new(OutputCounter::default());
        counter.set_counting(true);
        let mut c = Counting::new(counter.clone());
        c.feed(b"abc\n");
        assert_eq!(counter.take().chars, 3);
        assert_eq!(counter.take(), Shown::default());
    }

    #[test]
    fn off_nothing_is_counted_and_a_half_read_sequence_is_forgotten() {
        let counter = Arc::new(OutputCounter::default());
        let mut c = Counting::new(counter.clone());
        c.feed(b"abc\n");
        assert_eq!(counter.take(), Shown::default());
        counter.set_counting(true);
        c.feed(b"x\x1b[");
        counter.set_counting(false);
        // Turned off: what it had counted goes too.
        assert_eq!(counter.take(), Shown::default());
        c.feed(b"31m");
        counter.set_counting(true);
        // "2J" alone is text, not the end of the sequence started while it was on.
        c.feed(b"2J");
        assert_eq!(counter.take(), Shown { chars: 2, ..Shown::default() });
    }
}
