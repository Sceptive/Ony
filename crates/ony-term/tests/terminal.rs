// SPDX-License-Identifier: GPL-2.0-or-later
// Ony: the terminal without an interface. Key encoding against xterm's, and real programs in a
// pseudo-terminal.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ony_term::keys::{encode, paste, Modes};
use ony_term::{Command, Key, Modifiers, Named, Notice, Rgb8, Session, Size};

fn m(shift: bool, alt: bool, control: bool) -> Modifiers {
    Modifiers { shift, alt, control }
}
const NONE: Modifiers = Modifiers { shift: false, alt: false, control: false };
const NORMAL: Modes = Modes { app_cursor: false, alt_is_meta: true };

fn enc(key: Key, mods: Modifiers) -> Vec<u8> {
    encode(&key, mods, NORMAL).unwrap()
}

#[test]
fn text_and_control_keys() {
    assert_eq!(enc(Key::Text("a".into()), NONE), b"a");
    assert_eq!(enc(Key::Text("é".into()), NONE), "é".as_bytes());
    assert_eq!(enc(Key::Text("c".into()), m(false, false, true)), [0x03]);
    assert_eq!(enc(Key::Text("C".into()), m(true, false, true)), [0x03]);
    assert_eq!(enc(Key::Text("[".into()), m(false, false, true)), [0x1b]);
    assert_eq!(enc(Key::Text(" ".into()), m(false, false, true)), [0x00]);
    // Option/Alt as Meta: ESC first. Without it, the typed character as is.
    assert_eq!(enc(Key::Text("b".into()), m(false, true, false)), b"\x1bb");
    let no_meta = Modes { alt_is_meta: false, ..NORMAL };
    assert_eq!(encode(&Key::Text("∫".into()), m(false, true, false), no_meta).unwrap(), "∫".as_bytes());
    assert_eq!(encode(&Key::Text(String::new()), NONE, NORMAL), None);
}

#[test]
fn named_keys_follow_xterm() {
    let k = |n| enc(Key::Named(n), NONE);
    assert_eq!(k(Named::Enter), b"\r");
    assert_eq!(k(Named::Backspace), [0x7f]);
    assert_eq!(enc(Key::Named(Named::Backspace), m(false, false, true)), [0x08]);
    assert_eq!(k(Named::Tab), b"\t");
    assert_eq!(enc(Key::Named(Named::Tab), m(true, false, false)), b"\x1b[Z");
    assert_eq!(k(Named::Up), b"\x1b[A");
    assert_eq!(encode(&Key::Named(Named::Up), NONE, Modes { app_cursor: true, ..NORMAL }).unwrap(), b"\x1bOA");
    assert_eq!(enc(Key::Named(Named::Right), m(false, false, true)), b"\x1b[1;5C");
    assert_eq!(enc(Key::Named(Named::Left), m(true, true, false)), b"\x1b[1;4D");
    assert_eq!(k(Named::Home), b"\x1b[H");
    assert_eq!(k(Named::Delete), b"\x1b[3~");
    assert_eq!(enc(Key::Named(Named::PageUp), m(true, false, false)), b"\x1b[5;2~");
    assert_eq!(k(Named::F(1)), b"\x1bOP");
    assert_eq!(k(Named::F(5)), b"\x1b[15~");
    assert_eq!(k(Named::F(12)), b"\x1b[24~");
    assert_eq!(encode(&Key::Named(Named::F(13)), NONE, NORMAL), None);
}

#[test]
fn bracketed_paste_cannot_be_escaped() {
    assert_eq!(paste("ls\nrm -rf x\r\n", false), b"ls\rrm -rf x\r");
    assert_eq!(paste("a\x1b[201~; evil\n", true), b"\x1b[200~a[201~; evil\r\x1b[201~");
}

// --- Real programs ---------------------------------------------------------------------------

fn size(columns: u16, lines: u16) -> Size {
    Size { columns, lines, cell_width: 8, cell_height: 16 }
}

fn sh(script: &str) -> Command {
    if cfg!(windows) {
        Command { program: "cmd.exe".into(), args: vec!["/C".into(), script.into()], ..Command::default() }
    } else {
        Command { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()], ..Command::default() }
    }
}

fn start(cmd: &Command, s: Size) -> (Session, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let session = Session::spawn(
        cmd,
        s,
        1000,
        Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .unwrap();
    (session, wakes)
}

/// Collects notices until `done` holds, for up to five seconds.
fn wait(session: &mut Session, mut done: impl FnMut(&Session, &[Notice]) -> bool) -> Vec<Notice> {
    let start = Instant::now();
    let mut all = Vec::new();
    loop {
        all.extend(session.notices());
        if done(session, &all) {
            return all;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timed out; screen:\n{}\nnotices: {all:?}",
            session.screen().text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
#[test]
fn output_colours_title_and_exit() {
    let (mut s, wakes) = start(
        &sh(r#"printf '\033]0;my title\007hello \033[31mred\033[0m \033[1;38;2;1;2;3mrgb\033[0m'; exit 3"#),
        size(40, 5),
    );
    let notices = wait(&mut s, |_, n| n.iter().any(|x| matches!(x, Notice::Exited(_))));
    assert!(notices.contains(&Notice::Title("my title".into())), "{notices:?}");
    assert!(notices.contains(&Notice::Exited(Some(3))), "{notices:?}");
    assert!(wakes.load(Ordering::SeqCst) > 0, "the interface was woken");

    let screen = s.screen();
    assert_eq!(screen.row_text(0), "hello red rgb");
    let row = &screen.cells[0];
    assert_eq!(row[6].c, 'r');
    assert_eq!(row[6].fg, Rgb8(0xcd, 0, 0), "ANSI red from the theme");
    assert_eq!(row[10].fg, Rgb8(1, 2, 3), "true colour");
    assert!(row[10].bold);
    assert_eq!(row[0].fg, s.theme.foreground);
    assert!(s.exited());
    // Writing to an ended program is ignored, not an error.
    s.write(b"ignored".to_vec());
}

#[cfg(unix)]
#[test]
fn typed_keys_reach_the_program() {
    // `cat` echoes what it reads; the terminal echoes what is typed.
    let (mut s, _) = start(&sh("stty -echo; cat"), size(40, 5));
    std::thread::sleep(Duration::from_millis(200));
    assert!(s.key(&Key::Text("h".into()), NONE));
    s.key(&Key::Text("i".into()), NONE);
    s.key(&Key::Named(Named::Enter), NONE);
    wait(&mut s, |s, _| s.screen().text().contains("hi"));
    // Control-D at the start of a line ends cat.
    s.key(&Key::Text("d".into()), m(false, false, true));
    wait(&mut s, |_, n| n.iter().any(|x| matches!(x, Notice::Exited(Some(0)))));
}

#[cfg(unix)]
#[test]
fn resize_reaches_the_program_and_wide_characters_take_two_cells() {
    let (mut s, _) = start(&sh("sleep 0.3; stty size; printf '漢x'; sleep 5"), size(40, 5));
    s.resize(size(72, 9));
    wait(&mut s, |s, _| s.screen().text().contains("9 72"));
    let screen = s.screen();
    assert_eq!((screen.columns, screen.lines), (72, 9));
    let line = (0..screen.lines).find(|&l| screen.row_text(l).contains('漢')).unwrap();
    let col = screen.cells[line].iter().position(|c| c.c == '漢').unwrap();
    assert!(screen.cells[line][col].wide);
    assert_eq!(screen.cells[line][col + 2].c, 'x', "the wide character took two cells");
}

#[cfg(unix)]
#[test]
fn scrollback_and_alternate_screen() {
    let (mut s, _) = start(&sh("seq 1 30; printf '\\033[?1049h'; sleep 5"), size(20, 5));
    wait(&mut s, |s, _| s.alternate_screen());
    assert!(s.alternate_screen());
    let (mut s, _) = start(&sh("seq 1 30; sleep 5"), size(20, 5));
    wait(&mut s, |s, _| s.screen().text().contains("30"));
    s.scroll(10);
    let screen = s.screen();
    assert_eq!(screen.display_offset, 10);
    assert!(screen.text().contains("17"), "{}", screen.text());
    // Typing returns to the bottom.
    s.key(&Key::Text("x".into()), NONE);
    assert_eq!(s.screen().display_offset, 0);
}

#[cfg(unix)]
#[test]
fn the_program_asking_for_the_cursor_position_is_answered() {
    // DSR 6: the terminal answers ESC [ row ; col R on the program's input; `read` gets it.
    let script =
        r#"stty -echo raw; printf 'ab\033[6n'; dd bs=1 count=6 2>/dev/null | od -An -c | tr -d ' \n'; sleep 5"#;
    let (mut s, _) = start(&sh(script), size(40, 5));
    wait(&mut s, |s, _| s.screen().text().contains("033[1;3R"));
}

#[test]
fn selection_by_drag_word_and_line_and_mouse_reports() {
    use ony_term::mouse::{Action, Button};
    use ony_term::SelectKind;
    let (mut s, _) =
        start(&sh("printf 'hello brave world\\n'; printf '\\033[?1000h\\033[?1006h'; sleep 5"), size(40, 5));
    wait(&mut s, |s, _| s.screen().text().contains("hello brave world") && s.mouse_reporting().active());
    s.select_start(0, 6, false, SelectKind::Simple);
    s.select_update(0, 10, true);
    assert_eq!(s.selection_text().as_deref(), Some("brave"));
    s.select_start(0, 13, false, SelectKind::Word);
    assert_eq!(s.selection_text().as_deref(), Some("world"));
    s.select_start(0, 2, false, SelectKind::Line);
    assert_eq!(s.selection_text().as_deref().map(str::trim_end), Some("hello brave world"));
    s.clear_selection();
    assert_eq!(s.selection_text(), None);
    // The program asked for SGR reports (1000 + 1006): a click is sent to it.
    let r = s.mouse_reporting();
    assert!(r.clicks && r.sgr && !r.motion);
    assert!(s.mouse(Button::Left, Action::Press, 1, 2, None, NONE));
    assert!(!s.mouse(Button::None, Action::Motion, 1, 3, None, NONE));
}
