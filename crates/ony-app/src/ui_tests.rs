// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The interface in a headless window: Ony's own window and dialogs, driven by clicks and
//! key presses as a person would, through gpui-kit's test support. Every test uses one
//! profile folder (`ONY_TEST_PROFILE`), so the secret store is a file there and the
//! person's own keychain and settings are never touched.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, App, AppContext, Entity, TestAppContext};

#[cfg(unix)]
use gpui_kit::{point, px, ClipboardItem, MouseDownEvent};
use gpui_kit::{Modifiers, MouseButton, Pixels, Point};

use crate::dialogs::{self, Choice, Style};
use crate::prefs::Prefs;
use crate::strings::t;
use crate::workspace::{Body, Workspace};

pub(crate) const PASSWORD: &str = "ui-Test-Password-4r7q";

/// The tests' profile folder, set before anything reads it.
pub(crate) fn profile() -> &'static PathBuf {
    static PROFILE: OnceLock<PathBuf> = OnceLock::new();
    PROFILE.get_or_init(|| {
        // The tests run side by side, and each RDP session and test server holds sockets and
        // WinPR's event pipes: under macOS's default of 256 sessions could not be made.
        ony_platform::limits::raise_open_file_limit();
        let dir = std::env::temp_dir().join(format!("ony-ui-tests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a profile folder");
        std::env::set_var("ONY_TEST_PROFILE", &dir);
        // The secret store is on from the first moment. app::init sets the process-wide
        // switch from the preferences, which leave it off on macOS, so a test starting while
        // another ran would turn it off under that one, whose file then opened locked.
        let places = ony_platform::paths::Places::detect().expect("the test profile's places");
        std::fs::create_dir_all(&places.config).expect("a config folder");
        std::fs::write(places.config.join("preferences.json"), r#"{"useKeychain": true}"#).expect("preferences");
        dir
    })
}

pub(crate) fn setup(cx: &mut TestAppContext) {
    profile();
    // Ony does real work on threads of its own -- the terminal's PTY reader, the RDP engine,
    // a scan's connects -- and they wake the interface from there. GPUI's test scheduler
    // takes any wake from another thread for a mistake unless it is told the test does I/O,
    // and a wake that comes after the test has ended then aborts the whole run. This is it
    // being told.
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::fonts::install(cx);
        crate::app::init(cx);
    });
    // The tests' store is a file in the profile; on macOS Ony leaves it off by default.
    ony_platform::secrets::set_enabled(true);
}

/// A file under `PASSWORD` whose password is in no secret store: it opens locked.
fn locked_file(name: &str) -> PathBuf {
    let path = profile().join(name);
    let doc = ony_core::Document::new_empty_with(PASSWORD).expect("a strong password");
    std::fs::write(&path, doc.save().expect("saved")).expect("written");
    path
}

/// Ony's window on `path`, as the app opens it.
pub(crate) fn open(cx: &mut TestAppContext, path: &std::path::Path) -> (AnyWindowHandle, Entity<Workspace>) {
    let started = crate::startup::open(path);
    let mut view = None;
    let handle = cx.add_window(|window, cx| {
        let ws = cx.new(|cx| Workspace::new(started, window, cx));
        view = Some(ws.clone());
        Root::new(ws, window, cx)
    });
    (handle.into(), view.expect("the window's workspace"))
}

fn stored_master_password(path: &std::path::Path) -> Option<String> {
    ony_platform::secrets::master_password(path).ok().flatten()
}

#[gpui_kit::test]
async fn unlocking_with_remember_off_opens_the_file_and_stores_nothing(cx: &mut TestAppContext) {
    setup(cx);
    let path = locked_file("remember-off.xml");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    cx.update_window(window, |_, w, cx| {
        w.input(PASSWORD, cx);
        w.click("remember", cx);
        // Return with the focus off the password field (here moved on by Tab) went to the
        // dialog, whose default closed it without unlocking.
        w.press("tab", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.read(|cx| assert!(ws.read(cx).locked.is_none()));
    assert_eq!(stored_master_password(&path), None, "Remember was off");
}

#[gpui_kit::test]
async fn unlocking_with_remember_on_stores_the_password(cx: &mut TestAppContext) {
    setup(cx);
    let path = locked_file("remember-on.xml");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    cx.update_window(window, |_, w, cx| {
        w.input(PASSWORD, cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    assert_eq!(stored_master_password(&path).as_deref(), Some(PASSWORD));
}

#[gpui_kit::test]
async fn a_wrong_password_keeps_the_file_locked_and_the_dialog_open(cx: &mut TestAppContext) {
    setup(cx);
    let path = locked_file("wrong.xml");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    cx.update_window(window, |_, w, cx| {
        w.input("not-the-password", cx);
        w.click("unlock", cx);
    })
    .unwrap();
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.has_active_dialog(cx), "the dialog stays for another try");
    })
    .unwrap();
    cx.read(|cx| assert!(ws.read(cx).doc.is_none() && ws.read(cx).locked.is_some()));
    // The field was emptied; the right password now opens it.
    cx.update_window(window, |_, w, cx| {
        w.input(PASSWORD, cx);
        w.click("unlock", cx);
    })
    .unwrap();
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
}

#[gpui_kit::test]
async fn escape_in_a_question_is_its_cancel(cx: &mut TestAppContext) {
    setup(cx);
    let path = locked_file("escape.xml");
    let (window, _ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    let discarded = Rc::new(Cell::new(false));
    cx.update_window(window, |_, w, cx| {
        w.close_dialog(cx);
        let d = discarded.clone();
        dialogs::ask(
            w,
            cx,
            "Unsaved changes",
            "body",
            vec![Choice::new("Discard", Style::Danger, move |_, _| d.set(true)), Choice::cancel("Cancel")],
        );
    })
    .unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    cx.update_window(window, |_, w, cx| w.press("escape", cx)).unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| !w.has_active_dialog(cx)).await;
    assert!(!discarded.get(), "Escape is Cancel when there is one");

    // With only one answer, Escape gives it.
    let answered = Rc::new(Cell::new(false));
    cx.update_window(window, |_, w, cx| {
        let a = answered.clone();
        dialogs::ask(w, cx, "Notice", "body", vec![Choice::new("OK", Style::Primary, move |_, _| a.set(true))]);
    })
    .unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    cx.update_window(window, |_, w, cx| w.press("escape", cx)).unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| !w.has_active_dialog(cx)).await;
    assert!(answered.get());
}

/// Tab belongs to the program in the terminal, not to the window's focus order: gpui-base's
/// Root binds Tab and Shift+Tab to step through the controls, and GPUI dispatches an action
/// before any key listener, so without Ony's unbinding in the "Terminal" context the key
/// moved the keyboard to a toolbar button and the shell never saw it.
#[gpui_kit::test]
async fn tab_in_the_terminal_reaches_the_program_and_leaves_the_keyboard_there(cx: &mut TestAppContext) {
    setup(cx);
    // `cat` holds the pseudo-terminal open and types nothing of its own; the terminal's own
    // echo puts what is sent on the screen, so the cursor says a tab arrived. On Windows
    // `sort`, which reads to the end of its input before it writes, and the console echoes.
    let program = if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        root.join("System32").join("sort.exe")
    } else {
        PathBuf::from("/bin/cat")
    };
    let command = ony_term::Command { program, ..Default::default() };
    let mut view = None;
    let window: AnyWindowHandle = cx
        .add_window(|window, cx| {
            let v = cx.new(|cx| crate::terminal_view::TerminalView::new(command, cx));
            view = Some(v.clone());
            Root::new(v, window, cx)
        })
        .into();
    let view = view.unwrap();
    cx.update_window(window, |_, w, cx| {
        let focus = view.read(cx).focus_handle().clone();
        w.focus(&focus, cx);
    })
    .unwrap();

    cx.update_window(window, |_, w, cx| w.press("tab", cx)).unwrap();
    // The echoed tab moves the cursor to the next tab stop, the ninth column. wait_for
    // panics when it does not come, which is the failure this test is for.
    cx.wait_for(window, Duration::from_secs(5), |_, cx| view.read(cx).screen().is_some_and(|s| s.cursor.1 == 8)).await;
    cx.update_window(window, |_, w, cx| {
        assert!(view.read(cx).focus_handle().is_focused(w), "Tab moved the keyboard out of the terminal");
    })
    .unwrap();
    // Closed here, so the program and the thread reading it end with this test rather than in the
    // middle of another one.
    drop(view);
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// A window with a SQLite connection to `<name>.sqlite`, new and empty, open in a tab that
/// is ready for queries.
async fn sqlite_tab(cx: &mut TestAppContext, name: &str) -> (AnyWindowHandle, Entity<crate::db_view::DbView>) {
    setup(cx);
    let (path, id) = file_with_connection(&format!("{name}.ony"));
    let db = profile().join(format!("{name}.sqlite"));
    std::fs::write(&db, b"").unwrap();
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| {
        let c = ws.read(cx).doc.as_ref().unwrap().cons();
        c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
    });
    ws.update(cx, |w, cx| {
        w.change(
            |c| {
                let n = c.get_mut(node).unwrap();
                n.set_attr("Protocol", "SQLite");
                n.set_attr(ony_core::model::DB_NAME_ATTRIBUTE, db.to_string_lossy());
            },
            cx,
        )
    });
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
    let view = cx.update(|cx| match &ws.read(cx).tabs.last().unwrap().body {
        Body::Database(v) => v.clone(),
        _ => panic!("a SQLite connection opens a database tab"),
    });
    wait_until(cx, window, 10, |cx| view.read(cx).ready());
    (window, view)
}

/// The result grid's right-click menu copies a value, a row and every row as tab-separated
/// text, and the result exports as CSV.
#[gpui_kit::test]
async fn the_result_grid_copies_rows_and_exports_csv(cx: &mut TestAppContext) {
    let (window, view) = sqlite_tab(cx, "db-copy").await;
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_query("SELECT 1 AS id, 'a,b' AS name, NULL AS n UNION ALL SELECT 2, 'say \"hi\"', 3.5;", window, cx);
            v.run_now(window, cx);
        })
    })
    .unwrap();
    wait_until(cx, window, 10, |cx| !view.read(cx).running() && !view.read(cx).result_rows().is_empty());

    let clipboard = |cx: &mut TestAppContext| cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    // By element id, not `debug_selector`: GPUI records those only in debug builds.
    let cell = |cx: &mut TestAppContext, row: usize, col: usize| {
        cx.update_window(window, |_, w, cx| {
            w.render_frame(cx);
            w.find(("db-cell", row * 4096 + col)).bounds().center()
        })
        .unwrap()
    };

    let at = cell(cx, 0, 1);
    pick_from_menu(cx, window, at, 1);
    assert_eq!(clipboard(cx).as_deref(), Some("a,b"), "Copy value: the cell under the pointer");

    let at = cell(cx, 1, 0);
    pick_from_menu(cx, window, at, 2);
    assert_eq!(clipboard(cx).as_deref(), Some("2\t\"say \"\"hi\"\"\"\t3.5"), "Copy row");

    pick_from_menu(cx, window, at, 3);
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("id\tname\tn\n1\ta,b\tNULL\n2\t\"say \"\"hi\"\"\"\t3.5"),
        "Copy all rows, with the column names"
    );

    let csv = profile().join("db-copy.csv");
    cx.update_window(window, |_, window, cx| view.update(cx, |v, cx| v.export_csv_to(0, &csv, window, cx))).unwrap();
    assert_eq!(std::fs::read_to_string(&csv).unwrap(), "id,name,n\r\n1,\"a,b\",\r\n2,\"say \"\"hi\"\"\",3.5\r\n");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Typing in the query editor offers the session's names: after `o.` the columns of the
/// table `o` stands for, and Return puts the one chosen in place of what was typed.
#[gpui_kit::test]
async fn the_query_editor_completes_columns_after_an_alias(cx: &mut TestAppContext) {
    let (window, view) = sqlite_tab(cx, "db-complete").await;
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_query("CREATE TABLE orders (id INTEGER, customer TEXT, total REAL);", window, cx);
            v.run_now(window, cx);
        })
    })
    .unwrap();
    wait_until(cx, window, 10, |cx| !view.read(cx).running());
    let editor = cx.update(|cx| view.read(cx).editor().clone());
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.set_query("", window, cx));
        let focus = gpui_kit::Focusable::focus_handle(editor.read(cx), cx);
        window.focus(&focus, cx);
    })
    .unwrap();

    let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
    vcx.simulate_input("SELECT * FROM orders o WHERE o.cu");
    let offered = |cx: &mut App| {
        let menu = editor.read(cx).completion_menu_state();
        menu.items.iter().map(|i| i.label.clone()).collect::<Vec<_>>()
    };
    wait_until(cx, window, 10, |cx| offered(cx) == ["customer"]);
    let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
    vcx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| view.read(cx).query_text(cx)), "SELECT * FROM orders o WHERE o.customer");

    // In a string nothing is offered.
    let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
    vcx.simulate_input(" = 'o.c");
    wait_until(cx, window, 2, |_| true);
    assert!(cx.update(|cx| !editor.read(cx).completion_menu_state().open), "no menu inside a string");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// The completion menu is chosen from with the arrow keys, and with the mouse.
#[gpui_kit::test]
async fn the_completion_menu_is_chosen_from_with_keys_and_the_mouse(cx: &mut TestAppContext) {
    let (window, view) = sqlite_tab(cx, "db-complete-keys").await;
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_query("CREATE TABLE orders (id INTEGER, customer TEXT, total REAL);", window, cx);
            v.run_now(window, cx);
        })
    })
    .unwrap();
    wait_until(cx, window, 10, |cx| !view.read(cx).running());
    let editor = cx.update(|cx| view.read(cx).editor().clone());
    let offered = |cx: &mut App| {
        let menu = editor.read(cx).completion_menu_state();
        if menu.open {
            menu.items.iter().map(|i| i.label.clone()).collect::<Vec<_>>()
        } else {
            Vec::new()
        }
    };
    let type_in = |cx: &mut TestAppContext, text: &str| {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.set_query("", window, cx));
            let focus = gpui_kit::Focusable::focus_handle(editor.read(cx), cx);
            window.focus(&focus, cx);
        })
        .unwrap();
        gpui_kit::VisualTestContext::from_window(window, cx).simulate_input(text);
    };

    type_in(cx, "SELECT * FROM orders o WHERE o.");
    wait_until(cx, window, 10, |cx| offered(cx) == ["id", "customer", "total"]);
    // The chosen row is drawn as chosen: the first, to begin with.
    cx.update_window(window, |_, w, cx| {
        TestWindowExt::render_frame(w, cx);
        let chosen = |l| gpui_kit::test::TestQueryExt::find_by_label(w, l).selected();
        assert_eq!((chosen("id"), chosen("customer")), (Some(true), Some(false)));
    })
    .unwrap();
    gpui_kit::VisualTestContext::from_window(window, cx).simulate_keystrokes("down down up down");
    wait_until(cx, window, 2, |_| true);
    gpui_kit::VisualTestContext::from_window(window, cx).simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| view.read(cx).query_text(cx)),
        "SELECT * FROM orders o WHERE o.total",
        "Down, Down, Up, Down"
    );

    type_in(cx, "SELECT * FROM orders o WHERE o.");
    wait_until(cx, window, 10, |cx| offered(cx) == ["id", "customer", "total"]);
    let at = cx
        .update_window(window, |_, w, cx| {
            TestWindowExt::render_frame(w, cx);
            gpui_kit::test::TestQueryExt::find_by_label(w, "customer").bounds().center()
        })
        .unwrap();
    let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| view.read(cx).query_text(cx)), "SELECT * FROM orders o WHERE o.customer", "a click");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// A window that restores no tab starts with the keyboard in Quick Connect; a Quick Connect
/// tab saves as a connection of the file, with what its sign-in form was given, and the tab
/// is a Quick Connect tab again when the new connection is discarded.
#[gpui_kit::test]
async fn a_quick_connect_tab_saves_as_a_connection(cx: &mut TestAppContext) {
    setup(cx);
    let (path, _id) = file_with_connection("quick-save.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.run_until_parked();
    let quick_focused = cx
        .update_window(window, |_, w, cx| {
            gpui_kit::Focusable::focus_handle(ws.read(cx).quick_field.read(cx), cx).is_focused(w)
        })
        .unwrap();
    assert!(quick_focused, "Quick Connect has the keyboard at launch");

    // A database tab: it waits on its sign-in form, so nothing connects anywhere.
    cx.update_window(window, |_, window, cx| {
        ws.update(cx, |w, cx| w.quick_connect_text("mysql://ony_test@127.0.0.1:1/shop", window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    let tab = cx.update(|cx| ws.read(cx).active.expect("a tab"));
    assert!(cx.update(|cx| ws.read(cx).can_save_tab(tab)));
    let saved = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let w = ws.read(cx);
            let cons = w.doc.as_ref().unwrap().cons();
            cons.all_nodes().into_iter().find(|&n| cons.get(n).is_some_and(|x| x.attr("Protocol") == Some("MySQL")))
        })
    };
    let save = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.save_tab_as_connection(tab, window, cx)))
            .unwrap();
        cx.run_until_parked();
    };

    save(cx);
    let node = saved(cx).expect("the connection in the file");
    cx.update(|cx| {
        let w = ws.read(cx);
        let n = w.doc.as_ref().unwrap().cons().get(node).unwrap();
        assert_eq!(n.attr("Hostname"), Some("127.0.0.1"));
        assert_eq!(n.attr("Port"), Some("1"));
        assert_eq!(n.attr("Username"), Some("ony_test"));
        assert_eq!(n.attr(ony_core::model::DB_NAME_ATTRIBUTE), Some("shop"));
        assert!(w.editor_open, "the editor opens to name it");
        assert!(w.tabs.iter().any(|t| t.id == tab && t.source == crate::workspace::Source::File(node)));
        assert!(!w.can_save_tab(tab), "saved once");
    });

    // Discard: the connection goes, and the tab is Quick Connect's again.
    let editor = cx.update(|cx| ws.read(cx).editor.clone().and_then(|e| e.upgrade()).expect("the editor"));
    cx.update_window(window, |_, window, cx| editor.update(cx, |e, cx| e.discard(window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!(saved(cx), None);
    assert!(cx.update(|cx| ws.read(cx).can_save_tab(tab)), "a Quick Connect tab again");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// After the password, the window is there to connect somewhere too: once a locked file
/// opens, or a new one is made on the first run, Quick Connect has the keyboard.
#[gpui_kit::test]
async fn quick_connect_has_the_keyboard_after_the_password(cx: &mut TestAppContext) {
    setup(cx);
    let quick_focused = |cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>| {
        cx.update_window(window, |_, w, cx| {
            gpui_kit::Focusable::focus_handle(ws.read(cx).quick_field.read(cx), cx).is_focused(w)
        })
        .unwrap()
    };

    // A locked file: the unlock dialog's way, the password tried and the dialog closed.
    let path = locked_file("quick-after-unlock.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    assert!(!quick_focused(cx, window, &ws), "the password field has it while asked");
    cx.update_window(window, |_, window, cx| {
        assert!(ws.update(cx, |w, cx| w.try_unlock(PASSWORD, false, window, cx)));
        window.close_dialog(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| ws.read(cx).doc.is_some()));
    assert!(quick_focused(cx, window, &ws), "Quick Connect has the keyboard once the file opened");
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();

    // The first run: a new file, made with the password the dialog offers.
    let path = profile().join("quick-after-create.ony");
    let _ = std::fs::remove_file(&path);
    let started = crate::startup::create(&path);
    let mut view = None;
    let window: AnyWindowHandle = cx
        .add_window(|window, cx| {
            let ws = cx.new(|cx| Workspace::new(started, window, cx));
            view = Some(ws.clone());
            Root::new(ws, window, cx)
        })
        .into();
    let ws = view.expect("the window's workspace");
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    assert!(!quick_focused(cx, window, &ws), "the password field has it while asked");
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.accept_create_for_test(window, cx))).unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| ws.read(cx).doc.is_some()), "the file was made");
    assert!(quick_focused(cx, window, &ws), "Quick Connect has the keyboard in the new file");
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Cancel in the new-file dialog writes nothing. With other windows open, the new file's window
/// goes away; as the only window, as on first launch, it stays, empty, so Ony does not quit.
#[gpui_kit::test]
async fn cancelling_the_new_file_keeps_the_only_window(cx: &mut TestAppContext) {
    setup(cx);
    async fn new_file(cx: &mut TestAppContext, name: &str) -> (std::path::PathBuf, AnyWindowHandle, Entity<Workspace>) {
        let path = profile().join(name);
        let _ = std::fs::remove_file(&path);
        let started = crate::startup::create(&path);
        let mut view = None;
        let window: AnyWindowHandle = cx
            .add_window(|window, cx| {
                let ws = cx.new(|cx| Workspace::new(started, window, cx));
                view = Some(ws.clone());
                Root::new(ws, window, cx)
            })
            .into();
        cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
        (path, window, view.expect("the window's workspace"))
    }
    let cancel = |cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>| {
        cx.update_window(window, |_, window, cx| {
            if ws.update(cx, |w, cx| w.cancel_create(window, cx)) {
                window.close_dialog(cx);
            }
        })
        .unwrap();
        cx.run_until_parked();
    };

    // Another window is open: the new file's goes away.
    let (first, _) = open(cx, &locked_file("cancel-create-other.ony"));
    let (path, window, ws) = new_file(cx, "cancel-create-second.ony").await;
    cancel(cx, window, &ws);
    assert!(!path.exists(), "nothing written");
    assert!(cx.update_window(window, |_, _, _| ()).is_err(), "the new file's window is closed");
    cx.update_window(first, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 0);

    // The only window: it stays, with no file and no dialog.
    let (path, window, ws) = new_file(cx, "cancel-create-only.ony").await;
    cancel(cx, window, &ws);
    assert!(!path.exists(), "nothing written");
    assert_eq!(cx.update(|cx| cx.windows().len()), 1, "the window stays");
    assert!(!cx.update_window(window, |_, w, cx| w.has_active_dialog(cx)).unwrap(), "the dialog closed");
    assert!(cx.update(|cx| ws.read(cx).is_empty_window()), "an empty window, which a file opened next replaces");
    assert!(cx.update(|cx| !ws.read(cx).to_create), "not asked again");
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Quick Connect's tooltip names the ways in, and the Tabs that open the switcher as
/// Settings have them: twice, three times, or off.
#[::core::prelude::v1::test]
fn the_quick_connect_tooltip_follows_the_switcher_setting() {
    use crate::strings::t;
    let last = |tabs| *crate::workspace::quick_connect_tip_lines(tabs).last().unwrap();
    assert_eq!(last(2), t("Ony.QuickConnect.Tip.Switcher2"));
    assert_eq!(last(3), t("Ony.QuickConnect.Tip.Switcher3"));
    assert_eq!(last(0), t("Ony.QuickConnect.Tip.SwitcherOff"));
    assert!(last(3).contains("three times"));
    let lines = crate::workspace::quick_connect_tip_lines(2);
    assert!(lines[0].contains("10.0.0.5"), "an address");
    assert!(lines[1].contains("10.0.0.0/24"), "a network");
}

/// A terminal window running `script` in `sh`, focused, once `ready` is on its screen.
#[cfg(unix)]
async fn terminal_running(
    cx: &mut TestAppContext,
    script: &str,
    ready: &str,
) -> (AnyWindowHandle, Entity<crate::terminal_view::TerminalView>) {
    let command = ony_term::Command {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), script.into()],
        ..Default::default()
    };
    let mut view = None;
    let window: AnyWindowHandle = cx
        .add_window(|window, cx| {
            let v = cx.new(|cx| crate::terminal_view::TerminalView::new(command, cx));
            view = Some(v.clone());
            Root::new(v, window, cx)
        })
        .into();
    let view = view.unwrap();
    cx.update_window(window, |_, w, cx| {
        let focus = view.read(cx).focus_handle().clone();
        w.focus(&focus, cx);
    })
    .unwrap();
    let ready = ready.to_owned();
    cx.wait_for(window, Duration::from_secs(5), |_, cx| screen_has(&view, &ready, cx)).await;
    (window, view)
}

#[cfg(unix)]
fn screen_has(view: &Entity<crate::terminal_view::TerminalView>, text: &str, cx: &App) -> bool {
    view.read(cx)
        .screen()
        .is_some_and(|s| s.cells.iter().any(|row| row.iter().map(|c| c.c).collect::<String>().contains(text)))
}

/// Right-clicks at `at` and picks the `nth` item of the menu that opens, from the keyboard.
fn pick_from_menu(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>, nth: usize) {
    let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        _ = window.draw(cx);
    });
    let keys = vec!["down"; nth].join(" ") + " enter";
    vcx.simulate_keystrokes(&keys);
    vcx.run_until_parked();
}

/// The terminal's right-click menu: Copy puts the selection on the clipboard, Paste types the
/// clipboard into the program.
#[cfg(unix)]
#[gpui_kit::test]
async fn the_terminal_menu_copies_the_selection_and_pastes(cx: &mut TestAppContext) {
    setup(cx);
    let (window, view) = terminal_running(cx, "printf 'hello world\\n'; exec cat", "hello world").await;
    // A double click selects the word under it.
    let word = point(px(12.), px(10.));
    let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
    vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: word,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    vcx.simulate_mouse_up(word, MouseButton::Left, Modifiers::default());
    // Copy on select may have copied it already; the menu has to do it again.
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("before".to_owned())));

    pick_from_menu(cx, window, word, 1);
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), Some("hello"), "Copy, the menu's first item");

    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("pasted here".to_owned())));
    pick_from_menu(cx, window, point(px(200.), px(100.)), 2);
    cx.wait_for(window, Duration::from_secs(5), |_, cx| screen_has(&view, "pasted here", cx)).await;

    drop(view);
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// A program that takes the mouse gets the right click, and no menu opens over it: the keys
/// that would have picked Paste from a menu reach the program instead.
#[cfg(unix)]
#[gpui_kit::test]
async fn a_program_that_takes_the_mouse_keeps_the_right_click(cx: &mut TestAppContext) {
    setup(cx);
    // 1000: report presses and releases. The terminal's own echo shows what is sent back,
    // the escape as ^[.
    let (window, view) = terminal_running(cx, "printf '\\033[?1000hmouse on\\n'; exec cat", "mouse on").await;
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("not pasted".to_owned())));
    pick_from_menu(cx, window, point(px(12.), px(10.)), 2);
    // The press arrives as ESC [ M.
    cx.wait_for(window, Duration::from_secs(5), |_, cx| screen_has(&view, "^[[M", cx)).await;
    assert!(cx.update(|cx| !screen_has(&view, "not pasted", cx)), "a menu opened and pasted");

    drop(view);
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Cancel in the prompt bar gives up the connection that asked, not only the question:
/// ssh refused a password tries its next way of logging on and asks again, until the
/// server ends it with "Too many authentication failures". OK keeps the tab.
#[gpui_kit::test]
async fn cancelling_a_question_closes_the_tab_that_asked(cx: &mut TestAppContext) {
    setup(cx);
    let (path, id) = file_with_connection("cancel-ask.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| {
        let c = ws.read(cx).doc.as_ref().unwrap().cons();
        c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
    });
    // Any tab will do for the prompt bar; a web tab opens without a program behind it.
    ws.update(cx, |w, cx| w.change(|c| c.get_mut(node).unwrap().set_attr("Protocol", "HTTPS"), cx));
    let ask = |cx: &mut TestAppContext, tab: u64| {
        let (reply, answer) = std::sync::mpsc::channel();
        ws.update(cx, |w, _| {
            w.pending.push(crate::workspace::Pending {
                ask: crate::connect::Ask { prompt: "Password:".into(), reply, visible: false, pane: None },
                tab,
            })
        });
        answer
    };

    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
    let first = cx.update(|cx| ws.read(cx).tabs[0].id);
    let answer = ask(cx, first);
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.reply(true, window, cx))).unwrap();
    assert_eq!(answer.recv().unwrap(), Some(String::new()), "OK sends what was typed");
    assert_eq!(cx.update(|cx| ws.read(cx).tabs.len()), 1, "OK keeps the tab");

    let answer = ask(cx, first);
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.reply(false, window, cx))).unwrap();
    assert_eq!(answer.recv().unwrap(), None, "ssh is told the question was refused");
    cx.update(|cx| {
        let w = ws.read(cx);
        assert!(w.tabs.is_empty(), "Cancel closes the tab that asked");
        assert!(w.pending.is_empty());
    });
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Polls `f` with real waits between frames, for up to `seconds`: for work done on threads
/// of its own, as a database session's.
pub(crate) fn wait_until(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    seconds: u64,
    mut f: impl FnMut(&mut App) -> bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
        let _ = cx.update_window(window, |_, w, cx| TestWindowExt::render_frame(w, cx));
        if cx.update(|cx| f(cx)) {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "waited {seconds} s in vain");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A database tab: Run with text selected runs only that; query tabs are kept with the
/// connection, as the file saves them, and come back when it is opened again; a query tab
/// saves to and opens from a `.sql` file.
#[gpui_kit::test]
async fn a_database_tab_runs_the_selection_and_keeps_its_query_tabs(cx: &mut TestAppContext) {
    setup(cx);
    let (path, id) = file_with_connection("db-queries.ony");
    // An empty file is an empty SQLite database.
    let db = profile().join("db-queries.sqlite");
    std::fs::write(&db, b"").unwrap();
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| {
        let c = ws.read(cx).doc.as_ref().unwrap().cons();
        c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
    });
    ws.update(cx, |w, cx| {
        w.change(
            |c| {
                let n = c.get_mut(node).unwrap();
                n.set_attr("Protocol", "SQLite");
                n.set_attr(ony_core::model::DB_NAME_ATTRIBUTE, db.to_string_lossy());
            },
            cx,
        )
    });
    let open_tab = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
        let view = cx.update(|cx| match &ws.read(cx).tabs.last().unwrap().body {
            Body::Database(v) => v.clone(),
            _ => panic!("a SQLite connection opens a database tab"),
        });
        wait_until(cx, window, 10, |cx| view.read(cx).ready());
        view
    };
    let in_window = |cx: &mut TestAppContext,
                     f: &dyn Fn(
        &mut crate::db_view::DbView,
        &mut gpui_kit::Window,
        &mut gpui_kit::Context<crate::db_view::DbView>,
    )| {
        let view = cx.update(|cx| match &ws.read(cx).tabs.last().unwrap().body {
            Body::Database(v) => v.clone(),
            _ => unreachable!(),
        });
        cx.update_window(window, |_, window, cx| view.update(cx, |v, cx| f(v, window, cx))).unwrap();
    };
    let kept =
        |cx: &mut TestAppContext| cx.update(|cx| ws.read(cx).doc.as_ref().unwrap().cons().db_queries(node).to_owned());

    // Run with a selection: only the selected statement runs.
    let view = open_tab(cx);
    in_window(cx, &|v, window, cx| {
        v.set_query("SELECT 1 AS one;\nSELECT 2 AS two;", window, cx);
        v.select_in_query("SELECT 2 AS two", window, cx);
        v.run_now(window, cx);
    });
    wait_until(cx, window, 10, |cx| !view.read(cx).running() && !view.read(cx).result_rows().is_empty());
    assert_eq!(cx.update(|cx| view.read(cx).result_rows()), vec![vec![vec!["2".to_owned()]]]);

    // Shift-Return in the editor runs too, and types no new line over the selection.
    in_window(cx, &|v, window, cx| v.select_in_query("SELECT 1 AS one;", window, cx));
    cx.update_window(window, |_, w, cx| w.press("shift-enter", cx)).unwrap();
    wait_until(cx, window, 10, |cx| view.read(cx).result_rows() == vec![vec![vec!["1".to_owned()]]]);
    assert_eq!(cx.update(|cx| view.read(cx).query_text(cx)), "SELECT 1 AS one;\nSELECT 2 AS two;");

    // A second query tab; both are written into the connection once typing stops.
    in_window(cx, &|v, window, cx| {
        v.new_query(window, cx);
        v.set_query("SELECT 'second';", window, cx);
    });
    assert_eq!(cx.update(|cx| view.read(cx).query_names()), (vec!["Query 1".to_owned(), "Query 2".to_owned()], 1));
    wait_until(cx, window, 5, |cx| ws.read(cx).doc.as_ref().unwrap().cons().db_queries(node).contains("second"));
    let saved = crate::db_view::Saved::read(&kept(cx));
    assert_eq!(saved.active, 1);
    assert_eq!(saved.tabs.len(), 2);
    assert_eq!(saved.tabs[0].sql, "SELECT 1 AS one;\nSELECT 2 AS two;");
    assert!(cx.update(|cx| ws.read(cx).is_dirty()), "the queries are a change to the file, saved with it");
    assert!(!cx.update(|cx| ws.read(cx).tabs[0].stale), "keeping queries does not ask to reconnect");

    // To a .sql file: the tab takes the file's name.
    let sql_file = profile().join("second.sql");
    in_window(cx, &|v, window, cx| v.save_sql_to(1, &sql_file, window, cx));
    assert_eq!(std::fs::read_to_string(&sql_file).unwrap(), "SELECT 'second';");
    assert_eq!(cx.update(|cx| view.read(cx).query_names()).0[1], "second.sql");

    // Closing the tab and opening the connection again brings both query tabs back.
    let first = cx.update(|cx| ws.read(cx).tabs[0].id);
    ws.update(cx, |w, cx| w.close_id(first, cx));
    let view = open_tab(cx);
    assert_eq!(cx.update(|cx| view.read(cx).query_names()), (vec!["Query 1".to_owned(), "second.sql".to_owned()], 1));
    assert!(kept(cx).contains("second.sql"), "the file is kept with its tab");

    // Opening a .sql file adds a tab with its text.
    let other = profile().join("other.sql");
    std::fs::write(&other, "SELECT 3;").unwrap();
    in_window(cx, &|v, window, cx| v.open_sql(&other, window, cx));
    assert_eq!(cx.update(|cx| view.read(cx).query_names()).0, vec!["Query 1", "second.sql", "other.sql"]);
    // Closing a tab whose text is in its file asks nothing.
    in_window(cx, &|v, window, cx| v.close_query(2, window, cx));
    assert_eq!(cx.update(|cx| view.read(cx).query_names()).0.len(), 2);

    // With the setting off, nothing is written and nothing comes back.
    cx.update(|cx| Prefs::update(cx, |p| p.set("saveDbQueries", false)));
    let before = kept(cx);
    in_window(cx, &|v, window, cx| v.new_query(window, cx));
    let tab = cx.update(|cx| ws.read(cx).tabs[0].id);
    ws.update(cx, |w, cx| w.close_id(tab, cx));
    assert_eq!(kept(cx), before);
    let view = open_tab(cx);
    assert_eq!(cx.update(|cx| view.read(cx).query_names()).0, vec!["Query 1"]);
    cx.update(|cx| Prefs::update(cx, |p| p.set("saveDbQueries", true)));

    drop(view);
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Tab twice quickly: the switcher, over whatever has the keyboard -- here a query editor,
/// which still gets the first Tab. It searches, opens a connection no tab has, goes back to
/// the tab used before, and does nothing for two slow Tabs or with the setting off.
#[gpui_kit::test]
async fn tab_twice_opens_the_switcher_which_switches_and_opens(cx: &mut TestAppContext) {
    use crate::switcher::Pick;
    setup(cx);
    let (path, id) = file_with_connection("switcher.ony");
    let db = profile().join("switcher.sqlite");
    std::fs::write(&db, b"").unwrap();
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let (sqlite, web) = ws.update(cx, |w, cx| {
        let c = w.doc.as_ref().unwrap().cons();
        let sqlite = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
        let mut web = None;
        w.change(
            |c| {
                let n = c.get_mut(sqlite).unwrap();
                n.set_attr("Name", "orders-db");
                n.set_attr("Protocol", "SQLite");
                n.set_attr(ony_core::model::DB_NAME_ATTRIBUTE, db.to_string_lossy());
                let x = c.insert(ony_core::model::make_connection("intranet-web", "HTTPS", "web.example"));
                c.place(x, None, None);
                web = Some(x);
            },
            cx,
        );
        (sqlite, web.unwrap())
    });
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(sqlite, false, window, cx))).unwrap();
    let (db_tab, view) = cx.update(|cx| match &ws.read(cx).tabs[0] {
        crate::workspace::OpenTab { id, body: Body::Database(v), .. } => (*id, v.clone()),
        _ => panic!("a database tab"),
    });
    wait_until(cx, window, 10, |cx| view.read(cx).ready());
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_query("x", window, cx);
            v.select_in_query("", window, cx);
        })
    })
    .unwrap();
    let press = |cx: &mut TestAppContext, key: &str| cx.update_window(window, |_, w, cx| w.press(key, cx)).unwrap();
    let shown = |cx: &mut TestAppContext| cx.update(|cx| ws.read(cx).switcher_shown());

    press(cx, "tab");
    let indented = cx.update(|cx| view.read(cx).query_text(cx));
    assert_ne!(indented, "x", "the first Tab reaches the editor");
    assert!(shown(cx).is_none());
    press(cx, "tab");
    assert_eq!(cx.update(|cx| view.read(cx).query_text(cx)), indented, "the second Tab is the switcher's");
    let (cards, selected) = shown(cx).expect("the switcher is up");
    assert_eq!(
        cards,
        vec![("orders-db".to_owned(), Pick::Tab(db_tab)), ("intranet-web".to_owned(), Pick::Connection(web))]
    );
    assert_eq!(selected, 1, "the card after the tab showing");

    // Typing narrows; Return opens the connection no tab had, and shows it.
    cx.update_window(window, |_, w, cx| w.input("INTRA", cx)).unwrap();
    assert_eq!(shown(cx).unwrap(), (vec![("intranet-web".to_owned(), Pick::Connection(web))], 0));
    press(cx, "enter");
    let (tabs, active) = cx.update(|cx| (ws.read(cx).tabs.len(), ws.read(cx).active));
    assert!(shown(cx).is_none());
    assert_eq!(tabs, 2);
    assert_ne!(active, Some(db_tab));

    // Again: both are tabs now, the one showing first; Return goes back to the other.
    press(cx, "tab");
    press(cx, "tab");
    let (cards, selected) = shown(cx).expect("the switcher is up");
    assert_eq!(cards.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["intranet-web", "orders-db"]);
    assert_eq!(selected, 1);
    press(cx, "enter");
    assert_eq!(cx.update(|cx| ws.read(cx).active), Some(db_tab));

    // Arrows move, Esc puts it away and changes nothing.
    press(cx, "tab");
    press(cx, "tab");
    press(cx, "left");
    assert_eq!(shown(cx).unwrap().1, 0);
    press(cx, "escape");
    assert!(shown(cx).is_none());
    assert_eq!(cx.update(|cx| ws.read(cx).active), Some(db_tab));

    // Two slow Tabs are two Tabs.
    press(cx, "tab");
    std::thread::sleep(crate::switcher::QUICK_TAB + Duration::from_millis(100));
    press(cx, "tab");
    assert!(shown(cx).is_none());

    // The setting off: never.
    cx.update(|cx| Prefs::update(cx, |p| p.set("switcherTabs", 0u64)));
    press(cx, "tab");
    press(cx, "tab");
    assert!(shown(cx).is_none());

    // Set to three: two are not enough, the third opens it; a key between starts again.
    cx.update(|cx| Prefs::update(cx, |p| p.set("switcherTabs", 3u64)));
    press(cx, "tab");
    press(cx, "tab");
    assert!(shown(cx).is_none());
    press(cx, "tab");
    assert!(shown(cx).is_some(), "the third Tab opens it");
    press(cx, "escape");
    press(cx, "tab");
    press(cx, "tab");
    press(cx, "a");
    press(cx, "tab");
    assert!(shown(cx).is_none(), "a key between Tabs breaks the run");
    cx.update(|cx| Prefs::update(cx, |p| p.remove("switcherTabs")));

    drop(view);
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Change encryption…: the menu's action opens the dialog, and a change seals every stored
/// password again in the other cipher under the same master password, and saves the file.
#[gpui_kit::test]
async fn changing_the_encryption_reseals_and_saves_the_file(cx: &mut TestAppContext) {
    use ony_core::crypto::Scheme;
    setup(cx);
    let (path, _) = file_with_connection("encryption.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = ws.update(cx, |w, cx| {
        let n = w.doc.as_ref().unwrap().cons().roots()[0];
        let sealed = w.doc.as_ref().unwrap().encrypt_secret("s3cret").unwrap();
        w.change(|c| c.get_mut(n).unwrap().set_attr("Password", sealed), cx);
        n
    });

    // As from the menu bar, with the keyboard in the window.
    cx.update_window(window, |_, window, cx| {
        let focus = ws.read(cx).sidebar_focus.clone();
        window.focus(&focus, cx);
        window.dispatch_action(Box::new(crate::app::ChangeEncryption), cx)
    })
    .unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();

    cx.update_window(window, |_, window, cx| {
        ws.update(cx, |w, cx| {
            w.change_encryption(Scheme::ChaCha20Poly1305, ony_core::keys::Kdf::DEFAULT, false, window, cx)
        })
        .unwrap()
    })
    .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("encryptionEngine: ChaCha20\n") && text.contains("blockCipherMode: Poly1305\n"));
    let back = match ony_core::Document::open(text.as_bytes(), Some(PASSWORD)).unwrap() {
        ony_core::Opened::Ready(d) => d,
        ony_core::Opened::NeedsPassword(_) => panic!("the master password changed"),
    };
    let sealed = back.cons().encrypted_password(node).to_owned();
    let keys = ony_core::keys::Keys::derive(&back.cons().key_spec(), PASSWORD).unwrap();
    assert_eq!(keys.scheme(), Scheme::ChaCha20Poly1305);
    assert_eq!(keys.open(&sealed).as_deref(), Some("s3cret"));
    assert!(cx.update(|cx| !ws.read(cx).dirty), "saved");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// The whole file, from Change encryption: saved sealed, so its host names and user names are
/// no longer in the text, and opened with its password as before; then back to passwords only.
#[gpui_kit::test]
async fn the_whole_file_can_be_encrypted_and_back(cx: &mut TestAppContext) {
    use ony_core::crypto::Scheme;
    use ony_core::keys::Kdf;
    setup(cx);
    let (path, _) = file_with_connection("whole.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let host = cx.update(|cx| {
        let d = ws.read(cx).doc.as_ref().unwrap();
        d.cons().hostname(d.cons().roots()[0]).to_owned()
    });
    assert!(!host.is_empty() && std::fs::read_to_string(&path).unwrap().contains(&host));
    let change = |cx: &mut TestAppContext, whole: bool| {
        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |w, cx| w.change_encryption(Scheme::AesGcm, Kdf::DEFAULT, whole, window, cx)).unwrap()
        })
        .unwrap();
    };

    change(cx, true);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("fullFileEncryption: true\n") && text.contains("\nsealed: "), "{text}");
    assert!(!text.contains(&host), "the host name is sealed");
    match ony_core::Document::open(text.as_bytes(), Some(PASSWORD)).unwrap() {
        ony_core::Opened::Ready(d) => {
            assert!(d.whole_file_encrypted());
            assert_eq!(d.cons().hostname(d.cons().roots()[0]), host);
            assert_eq!(d.integrity(), ony_core::document::Integrity::Verified);
        }
        ony_core::Opened::NeedsPassword(_) => panic!("the master password changed"),
    }
    assert!(cx.update(|cx| ws.read(cx).doc.as_ref().unwrap().whole_file_encrypted()));

    change(cx, false);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("fullFileEncryption: false\n") && text.contains(&host), "readable again");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Ctrl-R on a terminal that still runs: the session's key while it answers; once what was
/// typed has gone unanswered for a while (a dropped link, a hung server), a question, and on
/// Reconnect a new session in the same tab.
#[gpui_kit::test]
async fn ctrl_r_offers_to_reconnect_a_terminal_that_does_not_answer(cx: &mut TestAppContext) {
    setup(cx);
    let (path, _) = file_with_connection("unanswered.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    // A program that prints once and then answers nothing, as a hung connection does. On
    // Windows ping is what waits: cmd has no sleep, and timeout needs a console to read.
    let quiet =
        if cfg!(windows) { "echo ready& ping -n 60 127.0.0.1 >nul" } else { "stty -echo; echo ready; sleep 60" };
    let tool = crate::prefs::ExternalTool { id: "T".into(), name: "Quiet".into(), command_line: quiet.into() };
    cx.update_window(window, |_, window, cx| {
        ws.update(cx, |w, cx| {
            let node = w.doc.as_ref().unwrap().cons().roots()[0];
            w.run_tool(&tool, node, None, window, cx);
        })
    })
    .unwrap();
    let view = |cx: &mut TestAppContext| {
        cx.update(|cx| match &ws.read(cx).tabs.first().map(|t| &t.body) {
            Some(Body::Terminal(deck)) => deck.focused().view.clone(),
            _ => panic!("a terminal tab"),
        })
    };
    let first = view(cx);
    wait_until(cx, window, 10, |cx| first.read(cx).screen().is_some_and(|s| s.text().contains("ready")));
    let press = |cx: &mut TestAppContext, key: &str| cx.update_window(window, |_, w, cx| w.press(key, cx)).unwrap();
    let dialog = |cx: &mut TestAppContext| cx.update_window(window, |_, w, cx| w.has_active_dialog(cx)).unwrap();

    // Answering (nothing typed, or typed just now): the key is the session's.
    assert_eq!(cx.update(|cx| first.read(cx).unanswered_for()), None);
    press(cx, "ctrl-r");
    assert!(!dialog(cx));
    first.update(cx, |v, _| v.unanswered_since_for_test(Duration::from_millis(500)));
    press(cx, "ctrl-r");
    assert!(!dialog(cx), "half a second is a slow link, not a hung one");

    // Unanswered for a while: asked; Keep waiting keeps the session.
    first.update(cx, |v, _| v.unanswered_since_for_test(Duration::from_secs(10)));
    press(cx, "ctrl-r");
    assert!(dialog(cx));
    press(cx, "escape");
    assert!(!dialog(cx));
    assert_eq!(view(cx).entity_id(), first.entity_id(), "kept waiting");

    // Reconnect: a new session in the same tab.
    press(cx, "ctrl-r");
    assert!(dialog(cx));
    cx.update_window(window, |_, w, cx| w.click(("choice", 1usize), cx)).unwrap();
    assert!(!dialog(cx));
    let second = view(cx);
    assert_ne!(second.entity_id(), first.entity_id(), "reconnected");
    assert_eq!(cx.update(|cx| ws.read(cx).tabs.len()), 1);

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// A file changed without its password (here, a host name) opens read-only with the question;
/// accepting it makes it editable and saves it signed again.
#[gpui_kit::test]
async fn a_file_changed_outside_ony_opens_read_only_until_accepted(cx: &mut TestAppContext) {
    use ony_core::document::Integrity;
    use ony_core::ReadOnlyReason;
    setup(cx);
    let (path, _) = file_with_connection("tampered.ony");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("old.example.test", "evil.example.test")).unwrap();

    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    cx.update(|cx| {
        let w = ws.read(cx);
        assert_eq!(w.read_only_because(), Some(ReadOnlyReason::Tampered));
        assert!(!w.editable());
        assert!(w.tabs.is_empty(), "nothing is reopened from it");
    });
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();

    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.accept_tampered(window, cx))).unwrap();
    assert!(cx.update(|cx| ws.read(cx).editable()));
    let saved = std::fs::read(&path).unwrap();
    match ony_core::Document::open(&saved, Some(PASSWORD)).unwrap() {
        ony_core::Opened::Ready(d) => assert_eq!(d.integrity(), Integrity::Verified),
        ony_core::Opened::NeedsPassword(_) => panic!("the password changed"),
    }
    assert!(String::from_utf8_lossy(&saved).contains("evil.example.test"), "accepted as it was");
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Locking: unsaved changes are saved first, the editor closes, the document goes, the tabs
/// stay behind the lock pane; Reconnect asks for the password; unlocking shows the same tabs
/// without reopening anything; being idle long enough locks it too.
#[gpui_kit::test]
async fn a_locked_file_keeps_its_tabs_and_forgets_its_password(cx: &mut TestAppContext) {
    setup(cx);
    let (path, _) = file_with_connection("lock.ony");
    let db = profile().join("lock.sqlite");
    std::fs::write(&db, b"").unwrap();
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = ws.update(cx, |w, cx| {
        let n = w.doc.as_ref().unwrap().cons().roots()[0];
        w.change(
            |c| {
                let x = c.get_mut(n).unwrap();
                x.set_attr("Protocol", "SQLite");
                x.set_attr(ony_core::model::DB_NAME_ATTRIBUTE, db.to_string_lossy());
            },
            cx,
        );
        n
    });
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
    assert!(cx.update(|cx| ws.read(cx).dirty), "an unsaved change");
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.edit_named("Box", window, cx))).unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;

    assert!(cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.lock_now(window, cx))).unwrap());
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        assert!(!window.has_active_dialog(cx), "the editor closed");
        let w = ws.read(cx);
        assert!(w.doc.is_none() && w.locked.is_some() && w.locked_over_sessions());
        assert!(!w.dirty && !w.editor_open);
        assert_eq!(w.tabs.len(), 1, "the session stays open");
    })
    .unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("SQLite"), "the change was saved before locking");

    // Reconnect wants the password first.
    let id = cx.update(|cx| ws.read(cx).tabs[0].id);
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.reconnect(id, window, cx))).unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    assert_eq!(cx.update(|cx| ws.read(cx).tabs[0].id), id, "nothing was reconnected");
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();

    assert!(cx
        .update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.try_unlock(PASSWORD, false, window, cx)))
        .unwrap());
    cx.run_until_parked();
    cx.update(|cx| {
        let w = ws.read(cx);
        assert!(w.doc.is_some() && w.locked.is_none() && !w.relocked);
        assert_eq!(w.tabs.len(), 1, "the same tab, nothing reopened");
        assert_eq!(w.tabs[0].id, id);
    });

    // Idle past the setting (15 minutes by default) locks it; less does not.
    let look = |cx: &mut TestAppContext, minutes: u64| {
        let seen = crate::security::Watch { idle: Duration::from_secs(minutes * 60), ..Default::default() };
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.check_lock(&seen, window, cx))).unwrap();
    };
    look(cx, 14);
    assert!(cx.update(|cx| ws.read(cx).locked.is_none()));
    look(cx, 15);
    assert!(cx.update(|cx| ws.read(cx).locked.is_some()));

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// S7: the window counts as showing a password while the connection editor (a dialog) is open,
/// and not once it has closed.
#[gpui_kit::test]
async fn the_editor_keeps_the_window_from_capture(cx: &mut TestAppContext) {
    setup(cx);
    let (path, id) = file_with_connection("capture.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let shows = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.may_show_password(window, cx))).unwrap()
    };
    assert!(!shows(cx), "nothing secret on screen");
    let node = cx.update(|cx| ws.read(cx).doc.as_ref().unwrap().cons().find_by_id(&id).unwrap());
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open_editor(node, false, window, cx))).unwrap();
    cx.run_until_parked();
    assert!(shows(cx), "the editor is open");
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();
    cx.run_until_parked();
    assert!(!shows(cx), "the editor closed");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Touch ID: declined, the file stays locked; proved, the master password kept for the file is
/// read and unlocks it. (The system is stood in for; the gate itself is a global flag the
/// other tests must not see, so the unlock is asked for directly.)
#[gpui_kit::test]
async fn touch_id_unlocks_with_the_kept_password_only_when_proved(cx: &mut TestAppContext) {
    setup(cx);
    let (path, _) = file_with_connection("owner.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    assert!(cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.lock_now(window, cx))).unwrap());

    ony_platform::owner::set_test_answer(Some(false));
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.unlock_as_owner(window, cx))).unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| ws.read(cx).locked.is_some()), "declined: still locked");

    ony_platform::owner::set_test_answer(Some(true));
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.unlock_as_owner(window, cx))).unwrap();
    cx.run_until_parked();
    ony_platform::owner::set_test_answer(None);
    assert!(cx.update(|cx| ws.read(cx).doc.is_some()), "proved: unlocked with the kept password");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Ctrl-W closes the tab, wherever the keyboard is; Ctrl-R reconnects a tab whose session
/// ended and leaves a running one's alone; both follow what Settings set them to.
#[gpui_kit::test]
async fn ctrl_w_closes_the_tab_and_ctrl_r_reconnects_an_ended_one(cx: &mut TestAppContext) {
    setup(cx);
    let (path, id) = file_with_connection("shortcuts.ony");
    let db = profile().join("shortcuts.sqlite");
    let _ = std::fs::remove_file(&db);
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = ws.update(cx, |w, cx| {
        let c = w.doc.as_ref().unwrap().cons();
        let n = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
        w.change(
            |c| {
                let x = c.get_mut(n).unwrap();
                x.set_attr("Protocol", "SQLite");
                x.set_attr(ony_core::model::DB_NAME_ATTRIBUTE, db.to_string_lossy());
            },
            cx,
        );
        n
    });
    let press = |cx: &mut TestAppContext, key: &str| cx.update_window(window, |_, w, cx| w.press(key, cx)).unwrap();
    let view = |cx: &mut TestAppContext| {
        cx.update(|cx| match &ws.read(cx).tabs.first().map(|t| &t.body) {
            Some(Body::Database(v)) => Some(v.clone()),
            _ => None,
        })
    };
    let open_it = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
    };

    // The file is not there: the tab fails, and Ctrl-R tries again once it is.
    open_it(cx);
    let first = view(cx).unwrap();
    wait_until(cx, window, 10, |cx| first.read(cx).failed());
    std::fs::write(&db, b"").unwrap();
    press(cx, "ctrl-r");
    let second = view(cx).unwrap();
    assert_ne!(first.entity_id(), second.entity_id(), "Ctrl-R on an ended tab connects again");
    wait_until(cx, window, 10, |cx| second.read(cx).ready());
    // Running: Ctrl-R is the session's, the tab stays as it is.
    press(cx, "ctrl-r");
    assert_eq!(view(cx).unwrap().entity_id(), second.entity_id());

    // Ctrl-W closes it, from inside the query editor.
    cx.update_window(window, |_, window, cx| second.update(cx, |v, cx| v.select_in_query("", window, cx))).unwrap();
    press(cx, "ctrl-w");
    assert!(cx.update(|cx| ws.read(cx).tabs.is_empty()));

    // Changed in Settings: the old one does nothing, the new one closes; none is none.
    cx.update(|cx| Prefs::update(cx, |p| p.set("closeTabShortcut", "ctrl-shift-x")));
    open_it(cx);
    press(cx, "ctrl-w");
    assert_eq!(cx.update(|cx| ws.read(cx).tabs.len()), 1);
    press(cx, "ctrl-shift-x");
    assert!(cx.update(|cx| ws.read(cx).tabs.is_empty()));
    cx.update(|cx| Prefs::update(cx, |p| p.set("closeTabShortcut", "")));
    open_it(cx);
    press(cx, "ctrl-w");
    press(cx, "ctrl-shift-x");
    assert_eq!(cx.update(|cx| ws.read(cx).tabs.len()), 1);
    cx.update(|cx| Prefs::update(cx, |p| p.remove("closeTabShortcut")));

    drop(first);
    drop(second);
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Recording a shortcut in Settings: the keys pressed are its, even those the window binds
/// (Cmd-W); a plain letter is not taken; Esc keeps the old one, Delete sets none.
#[gpui_kit::test]
fn a_shortcut_is_recorded_from_the_keys_pressed(cx: &mut TestAppContext) {
    setup(cx);
    let mut view = None;
    let window: AnyWindowHandle = cx
        .add_window(|window, cx| {
            let v = cx.new(|cx| crate::settings::SettingsView::new(window, cx));
            view = Some(v.clone());
            Root::new(v, window, cx)
        })
        .into();
    let view = view.unwrap();
    let press = |cx: &mut TestAppContext, key: &str| cx.update_window(window, |_, w, cx| w.press(key, cx)).unwrap();
    let kept = |cx: &mut TestAppContext| cx.update(|cx| crate::shortcuts::current(&crate::shortcuts::CLOSE_TAB, cx));
    let record = |cx: &mut TestAppContext| view.update(cx, |v, _| v.start_recording("closeTabShortcut"));

    assert_eq!(kept(cx), "ctrl-w");
    record(cx);
    press(cx, "q");
    assert_eq!(kept(cx), "ctrl-w", "a letter alone is not a shortcut");
    press(cx, "cmd-alt-k");
    assert_eq!(kept(cx), "alt-cmd-k");
    record(cx);
    press(cx, "escape");
    assert_eq!(kept(cx), "alt-cmd-k");
    record(cx);
    press(cx, "backspace");
    assert_eq!(kept(cx), "");
    record(cx);
    press(cx, "f5");
    assert_eq!(kept(cx), "f5");
    cx.update(|cx| Prefs::update(cx, |p| p.remove("closeTabShortcut")));
    assert_eq!(kept(cx), "ctrl-w");
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
}

/// The interface is Tokyo Night in IBM Plex Mono, whatever an older version left in the
/// preferences: the theme, contrast and appearance it saved are kept in the file, and read
/// by nothing.
#[gpui_kit::test]
fn the_interface_is_tokyo_night_whatever_the_old_preferences_say(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| {
        crate::prefs::Prefs::update(cx, |p| {
            p.set("uiTheme", "forest");
            p.set("appearance", "light");
            p.set("uiContrast", "high");
        });
        let t = gpui_kit::component::Theme::global(cx);
        assert!(t.theme_name().starts_with("Tokyo Night"), "{}", t.theme_name());
        assert_eq!(t.font_family.as_ref(), crate::fonts::UI);
        assert_eq!(t.mono_font_family.as_ref(), crate::fonts::MONO);
        assert_eq!(crate::prefs::Prefs::global(cx).string("uiTheme", ""), "forest", "kept, unread");
    });
}

/// A file with one VNC connection (set to go through a proxy, which Ony does not open, so
/// nothing connects and no program runs), its
/// master password in the tests' store: it opens unlocked. Ony's own format, which is what
/// `Document::save` writes; `confcons_xml` below makes the other kind.
pub(crate) fn file_with_connection(name: &str) -> (PathBuf, String) {
    let path = profile().join(name);
    let mut doc = ony_core::Document::new_empty_with(PASSWORD).expect("a strong password");
    let id = "4f1c2a52-6a8e-4c43-9a51-2d1f0a7e0b10".to_owned();
    let mut attributes = std::collections::BTreeMap::new();
    for (k, v) in
        [("Protocol", "VNC"), ("Hostname", "old.example.test"), ("Panel", "General"), ("VNCProxyType", "ProxyHTTP")]
    {
        attributes.insert(k.to_owned(), v.to_owned());
    }
    {
        let cons = doc.cons_mut().expect("editable");
        let n = cons.insert(ony_core::model::Node::new(id.clone(), "Box", false, attributes));
        assert!(cons.place(n, None, None));
    }
    std::fs::write(&path, doc.save().expect("saved")).expect("written");
    ony_platform::secrets::set_master_password(&path, PASSWORD).expect("kept");
    (path, id)
}

/// An HTTPS connection opens a web tab on its address, with the connection's logon, which
/// follows the connection's edits. The tests run off the main thread, where there is no web
/// view (ony-web's own test drives one), so the tab says the page cannot be shown.
#[gpui_kit::test]
async fn an_https_connection_opens_a_web_tab_with_its_address_and_logon(cx: &mut TestAppContext) {
    setup(cx);
    let (path, id) = file_with_connection("web-tab.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| {
        let w = ws.read(cx);
        let c = w.doc.as_ref().unwrap().cons();
        c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
    });
    ws.update(cx, |w, cx| {
        let sealed = w.doc.as_ref().unwrap().encrypt_secret("w3b-secret").unwrap();
        w.change(
            |c| {
                let n = c.get_mut(node).unwrap();
                n.set_attr("Protocol", "HTTPS");
                n.set_attr("Port", "8443");
                n.set_attr("Username", "admin");
                n.set_attr("Password", sealed);
            },
            cx,
        )
    });
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
    let web = cx.update(|cx| match &ws.read(cx).tabs[0].body {
        Body::Web(view) => view.clone(),
        _ => panic!("an HTTPS connection opens a web tab"),
    });
    cx.update(|cx| {
        let tab = web.read(cx);
        assert_eq!(tab.url().as_deref(), Some("https://old.example.test:8443"));
        assert_eq!(tab.problem(), Some(t("Ony.Web.Unavailable")));
        let logon = tab.logon();
        assert_eq!(
            (logon.host.as_str(), logon.user.as_str(), logon.password.as_str()),
            ("old.example.test", "admin", "w3b-secret")
        );
    });

    // A new password reaches the open page's logon.
    ws.update(cx, |w, cx| {
        let sealed = w.doc.as_ref().unwrap().encrypt_secret("n3w-secret").unwrap();
        w.change(|c| c.get_mut(node).unwrap().set_attr("Password", sealed), cx)
    });
    cx.update(|cx| assert_eq!(web.read(cx).logon().password, "n3w-secret"));

    // Trusted certificates: by host, any case, in mRemoteNXT's key.
    cx.update(|cx| {
        Prefs::update(cx, |p| p.trust_certificate("Router.LAN", "AB:CD"));
        let p = Prefs::global(cx);
        assert_eq!(p.trusted_certificate("router.lan").as_deref(), Some("AB:CD"));
        assert_eq!(p.trusted_certificate("other.lan"), None);
        assert_eq!(p.string("trustedCertificates", "?"), "?", "a map, not a string");
    });
}

/// A page's address can be one unbroken string thousands of characters long. The address
/// bar shortens it; it must not make the tab wider than the window, or the page is laid out
/// at that width and its right side cut off.
#[gpui_kit::test]
async fn a_long_web_address_keeps_the_tab_inside_the_window(cx: &mut TestAppContext) {
    setup(cx);
    let (path, id) = file_with_connection("web-long.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| {
        let w = ws.read(cx);
        let c = w.doc.as_ref().unwrap().cons();
        c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
    });
    let long = format!("old.example.test/dm/explore/?queryTermList={}", "%5B%7B%22term%22%3A".repeat(150));
    ws.update(cx, |w, cx| {
        w.change(
            |c| {
                let n = c.get_mut(node).unwrap();
                n.set_attr("Protocol", "HTTPS");
                n.set_attr("Hostname", &long);
            },
            cx,
        )
    });
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
    let (tab, room) = cx
        .update_window(window, |_, w, cx| {
            w.render_frame(cx);
            let tab = w.find_all("web-tab").into_iter().next().expect("the web tab").bounds();
            (tab, w.viewport_size().width)
        })
        .unwrap();
    assert!(tab.right() <= room, "the tab ends at {:?}, past the window's {:?}", tab.right(), room);
}

#[gpui_kit::test]
async fn an_open_tab_follows_its_connections_edits(cx: &mut TestAppContext) {
    setup(cx);
    let (path, id) = file_with_connection("follows-edits.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| {
        let w = ws.read(cx);
        let c = w.doc.as_ref().unwrap().cons();
        c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
    });
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
    let tab = || ws.clone();
    let state = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let t = &tab().read(cx).tabs[0];
            (t.name.to_string(), t.panel.clone(), t.stale)
        })
    };
    assert_eq!(state(cx), ("Box".into(), "General".into(), false));

    // A new name and panel follow at once; neither needs connecting again.
    ws.update(cx, |w, cx| {
        w.change(
            |c| {
                let n = c.get_mut(node).unwrap();
                n.set_attr("Name", "Server");
                n.set_attr("Panel", "Lab");
            },
            cx,
        )
    });
    assert_eq!(state(cx), ("Server".into(), "Lab".into(), false));

    // The host does: the tab says so, and says it no more once the host is back.
    let set_host =
        |host: &'static str| move |c: &mut ony_core::ConfCons| c.get_mut(node).unwrap().set_attr("Hostname", host);
    ws.update(cx, |w, cx| w.change(set_host("new.example.test"), cx));
    assert!(state(cx).2, "a changed host makes the tab stale");
    ws.update(cx, |w, cx| w.change(set_host("old.example.test"), cx));
    assert!(!state(cx).2, "back as it started");

    // A new password too; connecting again takes the new settings and clears it.
    ws.update(cx, |w, cx| {
        let sealed = w.doc.as_ref().unwrap().encrypt_secret("n3w-secret").unwrap();
        w.change(|c| c.get_mut(node).unwrap().set_attr("Password", sealed), cx)
    });
    assert!(state(cx).2, "a changed password makes the tab stale");
    let id = cx.update(|cx| tab().read(cx).tabs[0].id);
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.reconnect(id, window, cx))).unwrap();
    assert!(!state(cx).2, "reconnected with the new settings");
}

#[test]
fn the_same_password_sealed_again_is_the_same_setting() {
    let mut doc = ony_core::Document::new_empty_with(PASSWORD).expect("a strong password");
    let first = doc.encrypt_secret("same").unwrap();
    let again = doc.encrypt_secret("same").unwrap();
    assert_ne!(first, again, "a new salt each time");
    let cons = doc.cons_mut().unwrap();
    let n = cons.insert(ony_core::model::Node::new("a", "A", false, Default::default()));
    cons.place(n, None, None);
    cons.get_mut(n).unwrap().set_attr("Password", first);
    let before = crate::workspace::settings_fingerprint(&doc, n);
    doc.cons_mut().unwrap().get_mut(n).unwrap().set_attr("Password", again);
    assert_eq!(crate::workspace::settings_fingerprint(&doc, n), before);
    doc.cons_mut().unwrap().get_mut(n).unwrap().set_attr("Descr", "notes");
    assert_eq!(crate::workspace::settings_fingerprint(&doc, n), before, "a description is not a setting");
    // The open tab is told the new target at once, so this one asks for no reconnect.
    doc.cons_mut().unwrap().get_mut(n).unwrap().set_attr(ony_core::model::KEEP_AWAKE_ATTRIBUTE, "true");
    assert_eq!(
        crate::workspace::settings_fingerprint(&doc, n),
        before,
        "keeping the desktop awake reaches the session without reconnecting"
    );
}

/// An RDP tab against the tests' RDP server, in real time: the engine runs on its own thread.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod rdp {
    use std::sync::Arc;
    use std::time::Instant;

    use gpui_kit::{point, App, Bounds, Pixels};
    use ony_engines_sys::test_server as ts;

    use super::*;
    use crate::rdp_view::{RdpView, Target};

    struct Server(*mut ts::RDPTestServer);
    impl Drop for Server {
        fn drop(&mut self) {
            // SAFETY: the server's own destructor, once.
            unsafe { ts::rdptest_free(self.0) }
        }
    }

    /// Polls `f` with real waits between frames, for up to `seconds`.
    fn wait_real(
        cx: &mut TestAppContext,
        window: AnyWindowHandle,
        seconds: u64,
        mut f: impl FnMut(&mut App) -> bool,
    ) -> bool {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            cx.executor().advance_clock(Duration::from_millis(10));
            cx.run_until_parked();
            let _ = cx.update_window(window, |_, w, cx| TestWindowExt::render_frame(w, cx));
            if cx.update(|cx| f(cx)) {
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// "Keep remote desktops awake": with nobody using the tab, the pointer is moved in the
    /// session every so often, which is what stops the remote computer locking itself. Only
    /// the pointer: a click or a key could land on something there.
    /// A host a scan found with no name of its own: the RDP server's certificate is asked
    /// what the computer is called, and the label becomes that. The scan reaches this only
    /// when the resolver had nothing, which it cannot be made to do for the loopback, so
    /// the step itself is driven here.
    #[gpui_kit::test]
    async fn a_name_from_the_certificate_labels_what_the_scan_found(cx: &mut TestAppContext) {
        setup(cx);
        // SAFETY: the test server's own constructor.
        let server =
            Server(unsafe { ts::rdptest_start(ts::RDPTestServerOptions { modern: true, ..Default::default() }) });
        assert!(!server.0.is_null());
        let port = unsafe { ts::rdptest_port(server.0) } as u16;
        let (path, id) = file_with_connection("certificate-name.ony");
        let (window, ws) = open(cx, &path);
        cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
        let node = cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
        });

        cx.update_window(window, |_, _, cx| {
            ws.update(cx, |w, cx| w.name_from_certificate(node, "127.0.0.1".to_owned(), port, cx))
        })
        .unwrap();
        // The test server makes itself a certificate for "localhost".
        let named = wait_real(cx, window, 30, |cx| {
            ws.read(cx).doc.as_ref().and_then(|d| d.cons().get(node)).is_some_and(|n| n.name() == "localhost")
        });
        assert!(named, "the label did not become the name on the certificate");
        assert!(cx.update(|cx| ws.read(cx).dirty), "the rename is a change to the file");
    }

    /// An RDP connection without a user name or password (as Quick Connect makes them): both
    /// are asked for in the question bar, the user name shown as it is typed, and the tab
    /// signs in with them. The test server takes any logon (TLS, no NLA), so the engine never
    /// stops for want of one here, as it does toward an NLA server: the tab is made to say it.
    #[gpui_kit::test]
    async fn a_missing_account_is_asked_for_and_the_tab_signs_in(cx: &mut TestAppContext) {
        setup(cx);
        // SAFETY: the test server's own constructor.
        let server =
            Server(unsafe { ts::rdptest_start(ts::RDPTestServerOptions { modern: true, ..Default::default() }) });
        assert!(!server.0.is_null());
        let port = unsafe { ts::rdptest_port(server.0) } as u16;
        cx.update(|cx| crate::prefs::Prefs::update(cx, |p| p.set("rdpServerVerification", "acceptAll")));
        let (path, id) = file_with_connection("rdp-ask.ony");
        let (window, ws) = open(cx, &path);
        cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
        let node = cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
        });
        ws.update(cx, |w, cx| {
            w.change(
                |c| {
                    let n = c.get_mut(node).unwrap();
                    n.set_attr("Protocol", "RDP");
                    n.set_attr("Hostname", "127.0.0.1");
                    n.set_attr("Port", port.to_string());
                    n.set_attr("OnyRdpKeepAwake", "false");
                },
                cx,
            )
        });
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
        let up = wait_real(cx, window, 20, |_| unsafe { ts::rdptest_wait_for_desktop(server.0, 0.0) });
        assert!(up, "the first session did not come up");
        let view = cx.update(|cx| match &ws.read(cx).tabs[0].body {
            Body::Rdp(v) => v.clone(),
            _ => panic!("an RDP tab"),
        });
        view.update(cx, |_, cx| cx.emit(crate::rdp_view::RdpEvent::AccountWanted { user: true }));

        let asked = wait_real(cx, window, 20, |cx| ws.read(cx).pending.len() == 2);
        assert!(asked, "the user name and the password were not both asked for");
        cx.update(|cx| {
            let w = ws.read(cx);
            assert_eq!(w.pending[0].ask.prompt, "User name for 127.0.0.1:");
            assert!(w.pending[0].ask.visible, "a user name is shown as it is typed");
            assert_eq!(w.pending[1].ask.prompt, "Password for 127.0.0.1:");
            assert!(!w.pending[1].ask.visible);
        });
        for answer in ["tester", "s3cret"] {
            cx.update_window(window, |_, window, cx| {
                ws.update(cx, |w, cx| {
                    w.answer.update(cx, |s, cx| s.set_value(answer, window, cx));
                    w.reply(true, window, cx)
                })
            })
            .unwrap();
        }
        let mut logon: ts::RDPTestLogon = unsafe { std::mem::zeroed() };
        let signed_in = wait_real(cx, window, 20, |_| {
            // SAFETY: the server's own call; the user name is NUL-terminated in its array.
            let got = unsafe { ts::rdptest_logon(server.0, &mut logon) };
            got && unsafe { std::ffi::CStr::from_ptr(logon.user.as_ptr()) }.to_bytes() == b"tester"
        });
        assert!(signed_in, "the session did not sign in again with the answers");
        let text =
            |b: &[std::ffi::c_char]| unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned();
        assert_eq!((text(&logon.user), text(&logon.password)), ("tester".to_owned(), "s3cret".to_owned()));
    }

    /// Locking the window stops offering this computer's clipboard to its RDP sessions, which
    /// keep running behind the lock pane; unlocking starts it again.
    #[gpui_kit::test]
    async fn a_locked_window_offers_its_rdp_sessions_no_clipboard(cx: &mut TestAppContext) {
        setup(cx);
        // SAFETY: the test server's own constructor.
        let server =
            Server(unsafe { ts::rdptest_start(ts::RDPTestServerOptions { modern: true, ..Default::default() }) });
        assert!(!server.0.is_null());
        let port = unsafe { ts::rdptest_port(server.0) } as u16;
        cx.update(|cx| crate::prefs::Prefs::update(cx, |p| p.set("rdpServerVerification", "acceptAll")));
        let (path, id) = file_with_connection("rdp-lock.ony");
        let (window, ws) = open(cx, &path);
        cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
        let node = cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
        });
        ws.update(cx, |w, cx| {
            w.change(
                |c| {
                    let n = c.get_mut(node).unwrap();
                    n.set_attr("Protocol", "RDP");
                    n.set_attr("Hostname", "127.0.0.1");
                    n.set_attr("Port", port.to_string());
                    n.set_attr("Username", "tester");
                    n.set_attr("OnyRdpKeepAwake", "false");
                },
                cx,
            )
        });
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
        let up = wait_real(cx, window, 20, |_| unsafe { ts::rdptest_wait_for_desktop(server.0, 0.0) });
        assert!(up, "the session did not come up");
        let view = cx.update(|cx| match &ws.read(cx).tabs[0].body {
            Body::Rdp(v) => v.clone(),
            _ => panic!("an RDP tab"),
        });
        assert!(!cx.update(|cx| view.read(cx).clipboard_paused()));

        assert!(cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.lock_now(window, cx))).unwrap());
        assert!(cx.update(|cx| view.read(cx).clipboard_paused()), "locked: nothing offered");

        ony_platform::owner::set_test_answer(Some(true));
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.unlock_as_owner(window, cx))).unwrap();
        cx.run_until_parked();
        ony_platform::owner::set_test_answer(None);
        assert!(cx.update(|cx| ws.read(cx).doc.is_some()), "unlocked");
        assert!(!cx.update(|cx| view.read(cx).clipboard_paused()), "unlocked: offered again");
        cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    async fn an_idle_session_has_its_pointer_moved_so_the_remote_does_not_lock(cx: &mut TestAppContext) {
        setup(cx);
        // SAFETY: the test server's own constructor.
        let server =
            Server(unsafe { ts::rdptest_start(ts::RDPTestServerOptions { modern: true, ..Default::default() }) });
        assert!(!server.0.is_null());
        let port = unsafe { ts::rdptest_port(server.0) } as u16;
        cx.update(|cx| {
            crate::prefs::Prefs::update(cx, |p| p.set("rdpServerVerification", "acceptAll"));
            crate::prefs::Prefs::update(cx, |p| p.set("rdpKeepAwake", true));
        });
        let target = Target {
            name: "Test server".into(),
            config: ony_rdp::Config {
                host: "127.0.0.1".into(),
                port,
                user: "tester".into(),
                password: Some("s3cret".into()),
                ..Default::default()
            },
            resolution: "FitToWindow".into(),
            automatic_resize: true,
            authentication_level: String::new(),
            // The connection says nothing, so the setting set above decides.
            keep_awake: None,
            keyboard_layout: None,
            local_port: None,
        };
        let store = Arc::new(ony_rdp::trust::Store::in_memory());
        let window: AnyWindowHandle = cx
            .add_window(|window, cx| Root::new(cx.new(|cx| RdpView::new(target, store, window, cx)), window, cx))
            .into();
        let up = wait_real(cx, window, 20, |_| unsafe { ts::rdptest_wait_for_desktop(server.0, 0.0) });
        assert!(up, "the session did not come up");
        // Nothing has been done in this tab since it opened, so everything from here is Ony's.
        unsafe { ts::rdptest_take_input(server.0, [ts::RDPTestInput::default(); 1].as_mut_ptr(), 0) };

        let mut moves: Vec<(i32, i32)> = Vec::new();
        let nudged = wait_real(cx, window, 10, |_| {
            let mut buf = [ts::RDPTestInput::default(); 64];
            // SAFETY: the server's own call, filling as much of buf as it has.
            let n = unsafe { ts::rdptest_take_input(server.0, buf.as_mut_ptr(), 64) };
            for event in &buf[..n.max(0) as usize] {
                // 0x0800 is PTR_FLAGS_MOVE on its own: no button, no wheel.
                assert!(
                    event.kind == ts::RDPTEST_MOUSE && event.flags == 0x0800,
                    "an idle session was sent {event:?}, which is more than moving the pointer"
                );
                moves.push((i32::from(event.x), i32::from(event.y)));
            }
            moves.len() >= 2
        });
        assert!(nudged, "the pointer was not moved in an idle session (moves: {moves:?})");
        assert_ne!(moves[0], moves[1], "the pointer was moved to the same place twice, which says nothing");
    }

    #[gpui_kit::test]
    async fn an_rdp_tab_shows_the_desktop_at_its_size_and_clicks_land_where_they_point(cx: &mut TestAppContext) {
        setup(cx);
        // SAFETY: the test server's own constructor.
        let server =
            Server(unsafe { ts::rdptest_start(ts::RDPTestServerOptions { modern: true, ..Default::default() }) });
        assert!(!server.0.is_null());
        let port = unsafe { ts::rdptest_port(server.0) } as u16;
        // The test server's certificate is self-signed; asking is tested in ony-rdp.
        cx.update(|cx| crate::prefs::Prefs::update(cx, |p| p.set("rdpServerVerification", "acceptAll")));
        let target = Target {
            name: "Test server".into(),
            config: ony_rdp::Config {
                host: "127.0.0.1".into(),
                port,
                user: "tester".into(),
                password: Some("s3cret".into()),
                ..Default::default()
            },
            resolution: "FitToWindow".into(),
            automatic_resize: true,
            authentication_level: String::new(),
            // Nothing but this test may move the pointer here, whatever the setting says.
            keep_awake: Some(false),
            keyboard_layout: None,
            local_port: None,
        };
        let store = Arc::new(ony_rdp::trust::Store::in_memory());
        let mut view = None;
        let window: AnyWindowHandle = cx
            .add_window(|window, cx| {
                let v = cx.new(|cx| RdpView::new(target, store, window, cx));
                view = Some(v.clone());
                Root::new(v, window, cx)
            })
            .into();
        let view = view.unwrap();

        let up = wait_real(cx, window, 20, |_| unsafe { ts::rdptest_wait_for_desktop(server.0, 0.0) });
        assert!(up, "the session did not come up");
        // The desktop asked for is the tab's size in the window's pixels.
        let mut logon: ts::RDPTestLogon = unsafe { std::mem::zeroed() };
        assert!(unsafe { ts::rdptest_logon(server.0, &mut logon) });
        let scale = cx.update_window(window, |_, w, _| w.scale_factor()).unwrap();
        let (_, desktop, picture) = cx.update(|cx| view.read(cx).shown());
        assert_eq!((logon.width as u32, logon.height as u32), desktop);
        let expected = ony_rdp::fit_size(f32::from(picture.size.width) * scale, f32::from(picture.size.height) * scale);
        assert!(
            (desktop.0 as i32 - expected.0 as i32).abs() <= 2 && (desktop.1 as i32 - expected.1 as i32).abs() <= 2,
            "desktop {desktop:?}, tab {expected:?}"
        );

        // A picture from the server reaches the tab.
        let tile = [0x40u8; 16 * 16 * 4];
        assert!(unsafe { ts::rdptest_paint(server.0, 0, 0, 16, 16, tile.as_ptr()) });
        assert!(wait_real(cx, window, 10, |cx| view.read(cx).shown().0), "no picture");

        // A click a quarter of the way in lands a quarter of the way into the desktop.
        unsafe { ts::rdptest_take_input(server.0, [ts::RDPTestInput::default(); 1].as_mut_ptr(), 0) };
        let picture: Bounds<Pixels> = cx.update(|cx| view.read(cx).shown().2);
        let offset = point(picture.size.width / 4., picture.size.height / 4.);
        cx.update_window(window, |_, w, cx| {
            TestWindowExt::render_frame(w, cx);
            w.click_at("rdp", offset, cx)
        })
        .unwrap();
        let want = (desktop.0 as i32 / 4, desktop.1 as i32 / 4);
        let mut downs = Vec::new();
        let found = wait_real(cx, window, 10, |_| {
            let mut buf = [ts::RDPTestInput::default(); 64];
            let n = unsafe { ts::rdptest_take_input(server.0, buf.as_mut_ptr(), 64) };
            downs.extend(
                buf[..n.max(0) as usize]
                    .iter()
                    .filter(|e| e.kind == ts::RDPTEST_MOUSE && e.flags == 0x9000)
                    .map(|e| (e.x as i32, e.y as i32)),
            );
            !downs.is_empty()
        });
        assert!(found, "no click reached the server");
        let (x, y) = downs[0];
        assert!((x - want.0).abs() <= 2 && (y - want.1).abs() <= 2, "clicked at {x},{y}, wanted about {want:?}");
        drop(view);
    }
}

/// The icon colour from the editor's picker: stored as `#RRGGBB`, the picker following the
/// folder's while it inherits, and gone again with "Use theme colour".
#[gpui_kit::test]
async fn the_editors_colour_picker_sets_the_icons_colour(cx: &mut TestAppContext) {
    use gpui_kit::component::color_picker::ColorPickerEvent;
    use ony_core::model::{ICON_COLOR_ATTRIBUTE, INHERIT_ICON_COLOR_ATTRIBUTE};

    setup(cx);
    let (path, id) = file_with_connection("icon-colour.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.edit_named("Box", window, cx))).unwrap();
    let editor = cx.update(|cx| ws.read(cx).editor.as_ref().and_then(|e| e.upgrade()).expect("the editor"));
    let picker = cx.update(|cx| editor.read(cx).icon_color_picker());
    let own = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            let n = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
            (c.get(n).unwrap().attr(ICON_COLOR_ATTRIBUTE).map(str::to_owned), c.icon_color(n))
        })
    };
    assert_eq!(own(cx), (None, None));
    assert_eq!(cx.update(|cx| picker.read(cx).value()), None, "no colour: the theme's");

    // Picked from a swatch or typed as hex: the picker says Change with the colour.
    let green: gpui_kit::Hsla = gpui_kit::rgb(0x2e7d32).into();
    picker.update(cx, |_, cx| cx.emit(ColorPickerEvent::Change(Some(green))));
    assert_eq!(own(cx), (Some("#2E7D32".to_owned()), Some("#2E7D32".to_owned())));
    cx.update(|cx| {
        let c = ws.read(cx).doc.as_ref().unwrap().cons();
        let n = c.all_nodes()[0];
        assert_eq!(c.get(n).unwrap().attr(INHERIT_ICON_COLOR_ATTRIBUTE), Some("false"));
    });

    // Cleared: the attribute goes, and the theme's colour is back.
    picker.update(cx, |_, cx| cx.emit(ColorPickerEvent::Change(None)));
    assert_eq!(own(cx), (None, None));
    assert!(cx.update(|cx| ws.read(cx).dirty), "an edit");
}

/// SQL Server's Instance field: shown for SQL Server only, filled from `server\\INSTANCE` in
/// the host, and written back into it, with no attribute of its own; a `\\` typed in the Host
/// field moves to it, and another protocol keeps the server alone.
#[gpui_kit::test]
async fn the_editors_instance_field_keeps_the_instance_in_the_host(cx: &mut TestAppContext) {
    setup(cx);
    let (path, id) = file_with_connection("instance.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let host = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            let n = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
            (c.get(n).unwrap().attr("Hostname").unwrap_or("").to_owned(), c.get(n).unwrap().attributes.len())
        })
    };
    ws.update(cx, |w, cx| {
        let c = w.doc.as_ref().unwrap().cons();
        let n = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
        w.change(
            |c| {
                let x = c.get_mut(n).unwrap();
                x.set_attr("Protocol", "SQLServer");
                x.set_attr("Hostname", "sql01\\SQLEXPRESS");
            },
            cx,
        );
    });
    let attributes = host(cx).1;
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.edit_named("Box", window, cx))).unwrap();
    let editor = cx.update(|cx| ws.read(cx).editor.as_ref().and_then(|e| e.upgrade()).expect("the editor"));
    editor.update(cx, |e, cx| e.set_page(1, cx));
    let (host_input, instance_input) = cx.update(|cx| editor.read(cx).host_and_instance_inputs());
    let fields = |cx: &mut TestAppContext| {
        cx.update(|cx| (host_input.read(cx).value().to_string(), instance_input.read(cx).value().to_string()))
    };
    let shown = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update(|cx| editor.read(cx).shows_instance_row(cx))
    };
    // As a person does: into the field, everything in it selected and deleted, then the text.
    let type_in = |cx: &mut TestAppContext, input: &Entity<gpui_kit::component::input::InputState>, text: &str| {
        cx.update_window(window, |_, window, cx| {
            let focus = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
            window.focus(&focus, cx);
        })
        .unwrap();
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a backspace" } else { "ctrl-a backspace" });
        if !text.is_empty() {
            vcx.simulate_input(text);
        }
        cx.run_until_parked();
    };

    assert!(shown(cx), "the Instance row, for SQL Server");
    assert_eq!(fields(cx), ("sql01".to_owned(), "SQLEXPRESS".to_owned()), "split at the backslash");

    type_in(cx, &host_input, "sql02");
    assert_eq!(host(cx).0, "sql02\\SQLEXPRESS", "the instance stays after a new server");
    type_in(cx, &instance_input, "DEV");
    assert_eq!(host(cx).0, "sql02\\DEV");
    type_in(cx, &instance_input, "");
    assert_eq!(host(cx).0, "sql02", "no instance: the server alone");
    type_in(cx, &host_input, "sql03\\PROD");
    assert_eq!(host(cx).0, "sql03\\PROD", "a backslash typed in the Host field names the instance");
    assert_eq!(fields(cx).1, "PROD", "which the Instance field then shows");
    type_in(cx, &instance_input, "TEST");
    assert_eq!(host(cx).0, "sql03\\TEST");
    assert_eq!(fields(cx).0, "sql03", "the Host field shows the server alone again");
    assert_eq!(host(cx).1, attributes, "no attribute of its own");

    cx.update_window(window, |_, window, cx| editor.update(cx, |e, cx| e.choose_protocol("SSH2", window, cx))).unwrap();
    assert!(!shown(cx), "no Instance row for another protocol");
    assert_eq!(host(cx).0, "sql03", "another protocol keeps the server alone");
    assert_eq!(fields(cx).0, "sql03");
    cx.update_window(window, |_, window, cx| editor.update(cx, |e, cx| e.choose_protocol("SQLServer", window, cx)))
        .unwrap();
    assert!(shown(cx));
    assert_eq!(host(cx).0, "sql03\\TEST", "back to SQL Server, the instance in its field comes back");
    assert_eq!(fields(cx), ("sql03".to_owned(), "TEST".to_owned()));
}

/// A window that moved or changed size is kept in the settings, once it stops, with its
/// display; the next window opens there.
/// The connection's own answer about keeping its desktop awake: written when it is given,
/// gone when the connection defers to Settings again, and read back the way the session
/// reads it.
#[gpui_kit::test]
async fn a_connection_can_say_whether_its_desktop_is_kept_awake(cx: &mut TestAppContext) {
    use ony_core::model::{INHERIT_KEEP_AWAKE_ATTRIBUTE, KEEP_AWAKE_ATTRIBUTE};

    setup(cx);
    let (path, id) = file_with_connection("keep-awake.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.edit_named("Box", window, cx))).unwrap();
    let editor = cx.update(|cx| ws.read(cx).editor.as_ref().and_then(|e| e.upgrade()).expect("the editor"));
    let stored = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            let n = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
            let node = c.get(n).unwrap();
            (
                node.attr(KEEP_AWAKE_ATTRIBUTE).map(str::to_owned),
                node.attr(INHERIT_KEEP_AWAKE_ATTRIBUTE).map(str::to_owned),
                c.rdp_keep_awake(n),
            )
        })
    };
    assert_eq!(stored(cx), (None, None, None), "a new connection leaves it to Settings");

    editor.update(cx, |e, cx| e.choose_keep_awake("true", cx));
    assert_eq!(stored(cx), (Some("true".to_owned()), Some("false".to_owned()), Some(true)));

    editor.update(cx, |e, cx| e.choose_keep_awake("false", cx));
    assert_eq!(stored(cx), (Some("false".to_owned()), Some("false".to_owned()), Some(false)), "its own no");

    // Back to Settings: the attribute goes away rather than being written empty, so a file
    // that never used it saves as it loaded.
    editor.update(cx, |e, cx| e.choose_keep_awake("", cx));
    assert_eq!(stored(cx), (None, Some("false".to_owned()), None));
    assert!(cx.update(|cx| ws.read(cx).dirty), "an edit");
}

/// The connection's own keyboard layout: written when one is picked, gone when it defers to
/// Settings again, and what the RDP tab is given.
#[gpui_kit::test]
async fn a_connection_can_choose_its_keyboard_layout(cx: &mut TestAppContext) {
    use ony_core::model::{INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE, KEYBOARD_LAYOUT_ATTRIBUTE};
    use ony_rdp::keys::LayoutChoice;

    setup(cx);
    let (path, id) = file_with_connection("keyboard-layout.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.edit_named("Box", window, cx))).unwrap();
    let editor = cx.update(|cx| ws.read(cx).editor.as_ref().and_then(|e| e.upgrade()).expect("the editor"));
    let stored = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let doc = ws.read(cx).doc.as_ref().unwrap();
            let c = doc.cons();
            let n = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
            let node = c.get(n).unwrap();
            let local = crate::rdp_view::Local::of(Prefs::global(cx));
            (
                node.attr(KEYBOARD_LAYOUT_ATTRIBUTE).map(str::to_owned),
                node.attr(INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE).map(str::to_owned),
                crate::rdp_view::target(doc, n, &local).keyboard_layout,
            )
        })
    };
    assert_eq!(stored(cx), (None, None, None), "a new connection leaves it to Settings");

    editor.update(cx, |e, cx| e.choose_keyboard_layout("0001041F", cx));
    assert_eq!(
        stored(cx),
        (Some("0001041F".to_owned()), Some("false".to_owned()), Some(LayoutChoice::Layout(0x0001_041F))),
        "Turkish F"
    );

    editor.update(cx, |e, cx| e.choose_keyboard_layout("auto", cx));
    assert_eq!(stored(cx), (Some("auto".to_owned()), Some("false".to_owned()), Some(LayoutChoice::Automatic)));

    // Back to Settings: the attribute goes away rather than being written empty.
    editor.update(cx, |e, cx| e.choose_keyboard_layout("", cx));
    assert_eq!(stored(cx), (None, Some("false".to_owned()), None));
    assert!(cx.update(|cx| ws.read(cx).dirty), "an edit");
}

/// A connection's terminal sound: "Silent" written when picked, and From Settings taking the
/// attribute away and the folder's silence with it.
#[gpui_kit::test]
async fn a_connection_can_silence_its_terminals(cx: &mut TestAppContext) {
    use ony_core::model::{INHERIT_TERM_SOUND_ATTRIBUTE, TERM_SOUND_ATTRIBUTE};

    setup(cx);
    let (path, id) = file_with_connection("term-sound.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.edit_named("Box", window, cx))).unwrap();
    let editor = cx.update(|cx| ws.read(cx).editor.as_ref().and_then(|e| e.upgrade()).expect("the editor"));
    let stored = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            let n = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
            let node = c.get(n).unwrap();
            (
                node.attr(TERM_SOUND_ATTRIBUTE).map(str::to_owned),
                node.attr(INHERIT_TERM_SOUND_ATTRIBUTE).map(str::to_owned),
                c.term_sound_off(n),
            )
        })
    };
    assert_eq!(stored(cx), (None, None, false), "a new connection leaves it to Settings");

    editor.update(cx, |e, cx| e.choose_term_sound("off", cx));
    assert_eq!(stored(cx), (Some("off".to_owned()), Some("false".to_owned()), true));

    editor.update(cx, |e, cx| e.choose_term_sound("", cx));
    assert_eq!(stored(cx), (None, Some("false".to_owned()), false), "gone, not written empty");

    // Inheriting a folder's silence: From Settings stops inheriting it.
    ws.update(cx, |w, cx| {
        w.change(
            |c| {
                let n = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
                c.get_mut(n).unwrap().set_attr(INHERIT_TERM_SOUND_ATTRIBUTE, "true");
            },
            cx,
        )
    });
    editor.update(cx, |e, cx| e.choose_term_sound("", cx));
    assert_eq!(stored(cx), (None, Some("false".to_owned()), false));
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// A tab run for a silent connection counts nothing for sound, while one for any other
/// connection does once sound is on.
#[gpui_kit::test]
async fn a_tab_for_a_silent_connection_makes_no_sound(cx: &mut TestAppContext) {
    setup(cx);
    let (path, _) = file_with_connection("term-sound-tab.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalSoundEffects", true)));
    let quiet = if cfg!(windows) { "ping -n 5 127.0.0.1 >nul" } else { "sleep 5" };
    let tool = crate::prefs::ExternalTool { id: "Q".into(), name: "Quiet".into(), command_line: quiet.into() };
    let run = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |w, cx| {
                let node = w.doc.as_ref().unwrap().cons().roots()[0];
                w.run_tool(&tool, node, None, window, cx);
            })
        })
        .unwrap();
        cx.run_until_parked();
        cx.update(|cx| match &ws.read(cx).tabs.last().map(|t| &t.body) {
            Some(Body::Terminal(deck)) => deck.focused().view.read(cx).counting(),
            _ => panic!("a terminal tab"),
        })
    };
    assert!(run(cx), "an ordinary connection's tab counts for sound");
    ws.update(cx, |w, cx| {
        w.change(
            |c| {
                let n = c.roots()[0];
                c.get_mut(n).unwrap().set_attr(ony_core::model::TERM_SOUND_ATTRIBUTE, "off");
            },
            cx,
        )
    });
    assert!(!run(cx), "a silent one's does not");
    cx.update(|cx| Prefs::update(cx, |p| p.set("terminalSoundEffects", false)));
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// The RDP rows of the editor: on the Connection page of an RDP connection, each written as
/// mRemoteNG writes it, its own (not inherited), and read back as the session reads it; a
/// folder of its own makes RedirectDiskDrives "Custom" in a file of schema 2.8 or later.
#[gpui_kit::test]
async fn the_editor_sets_an_rdp_connections_display_and_resources(cx: &mut TestAppContext) {
    setup(cx);
    let (path, id) = file_with_connection("rdp-display.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| {
        let c = ws.read(cx).doc.as_ref().unwrap().cons();
        c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap()
    });
    ws.update(cx, |w, cx| w.change(|c| c.get_mut(node).unwrap().set_attr("Protocol", "RDP"), cx));
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.edit_named("Box", window, cx))).unwrap();
    ws.update(cx, |w, cx| w.editor_page(1, cx));
    cx.run_until_parked();
    let editor = cx.update(|cx| ws.read(cx).editor.as_ref().and_then(|e| e.upgrade()).expect("the editor"));
    let attr = |cx: &mut TestAppContext, k: &str| {
        cx.update(|cx| ws.read(cx).doc.as_ref().unwrap().cons().get(node).unwrap().attr(k).map(str::to_owned))
    };

    for (key, value) in [
        ("Colors", "Colors15Bit"),
        ("EnableFontSmoothing", "true"),
        ("DisplayWallpaper", "true"),
        ("RedirectClipboard", "false"),
        ("Resolution", "Res1920x1080"),
    ] {
        editor.update(cx, |e, cx| e.choose_rdp(key, value, cx));
        assert_eq!(attr(cx, key).as_deref(), Some(value), "{key}");
        assert_eq!(attr(cx, &format!("Inherit{key}")).as_deref(), Some("false"), "{key} is its own");
    }
    let display = cx.update(|cx| {
        let d = ws.read(cx).doc.as_ref().unwrap();
        crate::rdp_view::display(d.cons(), node, true)
    });
    assert_eq!(display.color_depth, 15);
    assert!(display.font_smoothing && display.wallpaper && !display.themes && !display.clipboard);

    // Drives: on, then a folder of its own.
    let enum_form =
        cx.update(|cx| !matches!(ws.read(cx).doc.as_ref().unwrap().cons().conf_version.as_str(), "2.6" | "2.7"));
    editor.update(cx, |e, cx| e.choose_rdp("RedirectDiskDrives", if enum_form { "Local" } else { "true" }, cx));
    editor.update(cx, |e, cx| e.set_shared_folder("/tmp/ony-share".into(), cx));
    assert_eq!(attr(cx, "RedirectDiskDrivesCustom").as_deref(), Some("/tmp/ony-share"));
    assert_eq!(attr(cx, "RedirectDiskDrives").as_deref(), Some(if enum_form { "Custom" } else { "true" }));
    let share = cx.update(|cx| {
        let d = ws.read(cx).doc.as_ref().unwrap();
        crate::rdp_view::target(d, node, &crate::rdp_view::Local::default()).config.share
    });
    assert_eq!(share, Some(std::path::PathBuf::from("/tmp/ony-share")));
    editor.update(cx, |e, cx| e.set_shared_folder(String::new(), cx));
    assert_eq!(attr(cx, "RedirectDiskDrives").as_deref(), Some(if enum_form { "Local" } else { "true" }));

    // Sound: on the local resources page, and what the session is started with.
    editor.update(cx, |e, cx| e.set_page(5, cx));
    let shown = cx
        .update_window(window, |_, w, cx| {
            w.render_frame(cx);
            w.try_find("rdp-sound").is_some()
        })
        .unwrap();
    assert!(shown, "the Sound row");
    for (value, sound) in [
        ("DoNotPlay", ony_rdp::Sound::None),
        ("LeaveAtRemoteComputer", ony_rdp::Sound::Remote),
        ("BringToThisComputer", ony_rdp::Sound::Local),
    ] {
        editor.update(cx, |e, cx| e.choose_rdp("RedirectSound", value, cx));
        assert_eq!(attr(cx, "InheritRedirectSound").as_deref(), Some("false"));
        let started = cx.update(|cx| {
            let d = ws.read(cx).doc.as_ref().unwrap();
            crate::rdp_view::target(d, node, &crate::rdp_view::Local::default()).config.sound
        });
        assert_eq!(started, sound, "{value}");
    }
    assert!(cx.update(|cx| ws.read(cx).dirty), "an edit");
}

/// A network typed into Quick Connect is scanned, and what answers on the protocol's port
/// becomes a connection in a folder of the open file. The listener here is on the loopback,
/// so nothing leaves the machine.
#[gpui_kit::test]
async fn quick_connect_scans_a_range_and_adds_what_answers(cx: &mut TestAppContext) {
    use std::net::TcpListener;

    setup(cx);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().unwrap().port();
    let (path, _id) = file_with_connection("scan.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;

    // One address, and the port typed after it rather than the protocol's own. Return asks
    // for the protocol; RDP is chosen in the question.
    let dialog = ask(cx, window, &ws, &format!("127.0.0.1/32:{port}"));
    assert_eq!(cx.update(|cx| dialog.read(cx).step), crate::quick_dialog::Step::Protocol);
    cx.update_window(window, |_, window, cx| dialog.update(cx, |d, cx| d.choose("RDP", window, cx))).unwrap();
    assert_eq!(cx.update(|cx| dialog.read(cx).step), crate::quick_dialog::Step::Scan);

    // The folder is named after the range and the protocol, and holds the address.
    let found = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let w = ws.read(cx);
            let cons = w.doc.as_ref().unwrap().cons();
            cons.all_nodes()
                .into_iter()
                .filter_map(|n| {
                    let node = cons.get(n)?;
                    let parent = cons.parent(n).and_then(|p| cons.get(p)).map(|p| p.name().to_owned());
                    Some((
                        node.name().to_owned(),
                        cons.protocol_type(n).to_owned(),
                        cons.port(n),
                        cons.hostname(n).to_owned(),
                        parent,
                    ))
                })
                .collect::<Vec<_>>()
        })
    };
    cx.wait_for(window, Duration::from_secs(20), |_, cx| {
        let w = ws.read(cx);
        let cons = w.doc.as_ref().unwrap().cons();
        cons.all_nodes().iter().any(|&n| cons.hostname(n) == "127.0.0.1")
    })
    .await;
    let nodes = found(cx);
    let (label, protocol, scanned_port, _host, parent) =
        nodes.iter().find(|(.., host, _)| host == "127.0.0.1").expect("the address that answered").clone();
    // The label is the name the resolver gives the address, whatever that is on this
    // machine, and the address when it has none; the connection itself always connects to
    // the address that answered.
    let resolved = ony_scan::reverse(std::net::Ipv4Addr::LOCALHOST).unwrap_or_else(|| "127.0.0.1".to_owned());
    assert_eq!(label, resolved, "the label is the resolver's name for the address");
    assert_eq!(protocol, "RDP", "the protocol chosen");
    assert_eq!(scanned_port, i64::from(port), "the port typed after the range");
    assert_eq!(parent.as_deref(), Some("127.0.0.1/32 (RDP)"), "in a folder named after the range");
    assert!(cx.update(|cx| ws.read(cx).dirty), "the file has something to save");
    // The folder is the first thing in the list, and open, so what it holds is in view.
    cx.update(|cx| {
        let w = ws.read(cx);
        let cons = w.doc.as_ref().unwrap().cons();
        let top = cons.roots()[0];
        assert_eq!(cons.get(top).unwrap().name(), "127.0.0.1/32 (RDP)", "at the top");
        assert!(w.expanded.contains(cons.get(top).unwrap().id()), "open");
    });

    // A scan that finds nothing adds nothing: the same range once the listener is gone.
    drop(listener);
    let before = found(cx).len();
    cx.wait_for(window, Duration::from_secs(20), |_, cx| ws.read(cx).scan_outcome.is_some()).await;
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();
    let dialog = ask(cx, window, &ws, &format!("127.0.0.2/32:{port}"));
    cx.update_window(window, |_, window, cx| dialog.update(cx, |d, cx| d.choose("RDP", window, cx))).unwrap();
    // The dialog says what the scan came to: nothing, and not stopped.
    cx.wait_for(window, Duration::from_secs(20), |_, cx| ws.read(cx).scan_outcome.is_some()).await;
    assert_eq!(cx.update(|cx| ws.read(cx).scan_outcome), Some((0, false)));
    assert_eq!(found(cx).len(), before, "a scan that found nothing added nothing");
}

/// Return in Quick Connect, for `text`: the questions it opens.
fn ask(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    text: &str,
) -> Entity<crate::quick_dialog::QuickDialog> {
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.quick_ask_text(text, window, cx))).unwrap();
    cx.run_until_parked();
    cx.update(|cx| ws.read(cx).quick_dialog.clone().and_then(|d| d.upgrade()).expect("the questions"))
}

/// A scan under way shows how far it got, and Stop (or Escape) ends it, saying so.
#[gpui_kit::test]
async fn a_scan_shows_its_progress_and_stops(cx: &mut TestAppContext) {
    setup(cx);
    let (path, _id) = file_with_connection("scan-stop.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;

    // Loopback only, on a port nothing listens on.
    let dialog = ask(cx, window, &ws, "127.0.0.0/22:1");
    cx.update_window(window, |_, window, cx| {
        dialog.update(cx, |d, cx| {
            d.choose("SSH2", window, cx);
            assert_eq!(d.step, crate::quick_dialog::Step::Scan);
        });
        let (done, total, _) = ws.read(cx).scan_progress().expect("under way");
        assert_eq!(total, 1022, "every host of the range, without its network and broadcast");
        assert!(done <= total);
        // Stopped at once, before it could end by itself.
        dialog.update(cx, |d, cx| d.stop(cx));
    })
    .unwrap();
    cx.update(|cx| {
        let w = ws.read(cx);
        assert!(w.scan_progress().is_none(), "stopped");
        assert_eq!(w.scan_outcome, Some((0, true)), "said to have been stopped");
    });

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// The protocol question starts on the protocol the address names, a standard port's, or the
/// last one, and a protocol in the text skips it.
#[gpui_kit::test]
async fn quick_connect_asks_for_the_protocol(cx: &mut TestAppContext) {
    use crate::quick_dialog::Step;
    setup(cx);
    let (path, _id) = file_with_connection("quick-ask.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.quick_choose_protocol("VNC", window, cx)))
        .unwrap();
    let asked = |cx: &mut TestAppContext, text: &str| {
        let d = ask(cx, window, &ws, text);
        let said = cx.update(|cx| (d.read(cx).step, d.read(cx).protocol.clone()));
        cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();
        (d, said)
    };

    assert_eq!(asked(cx, "10.1.2.3").1, (Step::Protocol, "VNC".to_owned()), "the last protocol");
    assert_eq!(asked(cx, "10.1.2.3:5432").1, (Step::Protocol, "PostgreSQL".to_owned()), "the port's");
    assert_eq!(asked(cx, "ssh://root@10.1.2.3").1, (Step::SignIn, "SSH2".to_owned()), "named: no question");

    // Choosing one goes on to its sign-in, with its port and the user typed.
    let d = ask(cx, window, &ws, "admin@10.1.2.3");
    cx.update_window(window, |_, window, cx| d.update(cx, |d, cx| d.choose("RDP", window, cx))).unwrap();
    cx.update(|cx| {
        let d = d.read(cx);
        assert_eq!((d.step, d.protocol.as_str()), (Step::SignIn, "RDP"));
        assert_eq!(d.port.read(cx).value().as_ref(), "3389");
        assert_eq!(d.user.read(cx).value().as_ref(), "admin");
    });
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// Connect keeps the connection out of the file; Save and Connect puts it in the file first,
/// in the selected folder, and opens it from there. Each password is sealed with the key of
/// the document it goes in. A database tab waits on nothing that leaves the machine: the
/// port is 1 on the loopback.
#[gpui_kit::test]
async fn connect_keeps_it_out_of_the_file_and_save_and_connect_puts_it_in(cx: &mut TestAppContext) {
    use crate::workspace::Source;
    setup(cx);
    let (path, _id) = file_with_connection("quick-connect.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let in_file = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let w = ws.read(cx);
            let cons = w.doc.as_ref().unwrap().cons();
            cons.all_nodes().into_iter().find(|&n| cons.get(n).is_some_and(|x| x.attr("Protocol") == Some("MySQL")))
        })
    };
    let fill = |cx: &mut TestAppContext, d: &Entity<crate::quick_dialog::QuickDialog>, password: &str| {
        cx.update_window(window, |_, window, cx| {
            d.update(cx, |d, cx| {
                d.password.update(cx, |s, cx| s.set_value(password.to_owned(), window, cx));
                d.database.update(cx, |s, cx| s.set_value("shop", window, cx));
            })
        })
        .unwrap();
    };

    // Connect.
    let d = ask(cx, window, &ws, "mysql://ony_test@127.0.0.1:1");
    assert!(cx.update(|cx| d.read(cx).savable));
    fill(cx, &d, "first secret");
    cx.update_window(window, |_, window, cx| d.update(cx, |d, cx| d.connect(false, window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!(in_file(cx), None, "Connect leaves the file alone");
    cx.update(|cx| {
        let w = ws.read(cx);
        assert!(!w.dirty);
        let tab = w.tabs.iter().find(|t| matches!(t.source, Source::Quick(_))).expect("a Quick Connect tab");
        let Source::Quick(node) = tab.source else { unreachable!() };
        let doc = w.quick_doc.as_ref().unwrap();
        let n = doc.cons().get(node).unwrap();
        assert_eq!(n.attr("Username"), Some("ony_test"));
        assert_eq!(n.attr(ony_core::model::DB_NAME_ATTRIBUTE), Some("shop"));
        assert_ne!(n.attr("Password"), Some("first secret"), "sealed");
        assert_eq!(doc.decrypt_secret(doc.cons().encrypted_password(node)).as_deref(), Some("first secret"));
        assert!(w.quick_history.iter().any(|h| h.address == "ony_test@127.0.0.1:1" && h.protocol == "MySQL"));
        assert!(w.quick_field.read(cx).value().is_empty(), "the field is emptied");
    });

    // Save and Connect.
    let d = ask(cx, window, &ws, "mysql://ony_test@127.0.0.1:1");
    fill(cx, &d, "second secret");
    cx.update_window(window, |_, window, cx| d.update(cx, |d, cx| d.connect(true, window, cx))).unwrap();
    cx.run_until_parked();
    let node = in_file(cx).expect("Save and Connect puts it in the file");
    cx.update(|cx| {
        let w = ws.read(cx);
        assert!(w.dirty, "the file has something to save");
        let doc = w.doc.as_ref().unwrap();
        let n = doc.cons().get(node).unwrap();
        assert_eq!(n.attr("Hostname"), Some("127.0.0.1"));
        assert_eq!(n.attr("Port"), Some("1"));
        assert_eq!(n.attr(ony_core::model::DB_TLS_ATTRIBUTE), Some("require"));
        assert_eq!(doc.decrypt_secret(doc.cons().encrypted_password(node)).as_deref(), Some("second secret"));
        assert!(w.tabs.iter().any(|t| t.source == Source::File(node)), "opened from the file");
    });

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// A file that cannot be changed: Save and Connect is refused, and so is a scan, before it
/// starts. Connect still works.
#[gpui_kit::test]
async fn a_read_only_file_takes_no_quick_connect_or_scan(cx: &mut TestAppContext) {
    setup(cx);
    let path = profile().join("quick-read-only.xml");
    let xml = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/seed-2.6.xml")).expect("read");
    std::fs::write(&path, &xml).expect("written");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    assert!(!cx.update(|cx| ws.read(cx).editable()));
    let nodes = |cx: &mut TestAppContext| cx.update(|cx| ws.read(cx).doc.as_ref().unwrap().cons().all_nodes().len());
    let before = nodes(cx);

    let d = ask(cx, window, &ws, "mysql://ony_test@127.0.0.1:1");
    assert!(!cx.update(|cx| d.read(cx).savable), "Save and Connect is off");
    cx.update_window(window, |_, window, cx| d.update(cx, |d, cx| d.connect(true, window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!(nodes(cx), before);
    assert!(cx.update(|cx| ws.read(cx).tabs.is_empty()), "nothing opened");
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();

    let d = ask(cx, window, &ws, "127.0.0.1/32:1");
    assert!(cx.update(|cx| d.read(cx).error.is_some()), "said before it starts");
    cx.update_window(window, |_, window, cx| d.update(cx, |d, cx| d.choose("RDP", window, cx))).unwrap();
    assert!(cx.update(|cx| ws.read(cx).scan_progress().is_none()), "no scan");
    cx.update_window(window, |_, window, cx| window.close_dialog(cx)).unwrap();

    // A range too wide is said at once, too.
    let d = ask(cx, window, &ws, "10.0.0.0/8");
    assert!(cx.update(|cx| d.read(cx).error.is_some()));

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn a_moved_window_is_remembered_for_the_next_one(cx: &mut TestAppContext) {
    setup(cx);
    let (path, _) = file_with_connection("window-frame.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update(|cx| Prefs::update(cx, |p| p.remove("mainWindowFrame")));
    cx.update_window(window, |_, window, cx| window.bounds_changed(cx)).unwrap();
    // Not while it is still moving.
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| Prefs::global(cx).main_window_frame()), None);
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    let saved = cx.update(|cx| Prefs::global(cx).main_window_frame()).expect("kept");
    let (display, content) = cx
        .update_window(window, |_, window, cx| {
            (window.display(cx).unwrap().uuid().unwrap().to_string(), window.viewport_size())
        })
        .unwrap();
    assert_eq!(saved.display, display);
    assert_eq!((saved.width, saved.height), (f32::from(content.width), f32::from(content.height)));
}

/// The connections list is resized by dragging its edge with the mouse, the width is kept
/// once the edge stops, and the next window opens with it. Past its limits it stops.
#[gpui_kit::test]
async fn the_connections_list_is_dragged_wider_and_remembered(cx: &mut TestAppContext) {
    use gpui_kit::{point, px, Modifiers, MouseButton, VisualTestContext};

    setup(cx);
    cx.update(|cx| Prefs::update(cx, |p| p.remove("sidebarWidth")));
    let (path, _) = file_with_connection("sidebar-width.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let width = |cx: &mut TestAppContext| cx.update(|cx| f32::from(ws.read(cx).sidebar_width));
    assert_eq!(width(cx), crate::prefs::SIDEBAR_WIDTH, "as wide as always until dragged");

    // Down on the edge, across, and up: the drag GPUI sees from a real mouse.
    let mut vcx = VisualTestContext::from_window(window, cx);
    let (none, left) = (Modifiers::default(), MouseButton::Left);
    let y = px(300.);
    vcx.simulate_mouse_down(point(px(260.), y), left, none);
    for x in [270., 300., 350., 380.] {
        vcx.simulate_mouse_move(point(px(x), y), left, none);
    }
    vcx.simulate_mouse_up(point(px(380.), y), left, none);
    assert_eq!(width(cx), 380., "the edge follows the mouse");

    // Kept once the edge has stopped, not on every move.
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| Prefs::global(cx).number("sidebarWidth", 0.)), 0.);
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| Prefs::global(cx).sidebar_width()), 380.);

    // The limits: never narrower than the least, never leaving the tabs without room.
    let room = cx.update_window(window, |_, window, _| window.viewport_size().width).unwrap();
    ws.update(cx, |w, cx| w.set_sidebar_width(px(20.), room, cx));
    assert_eq!(width(cx), crate::prefs::MIN_SIDEBAR);
    ws.update(cx, |w, cx| w.set_sidebar_width(px(5000.), room, cx));
    assert!(width(cx) <= f32::from(room) - 320., "the tabs keep their room");
    ws.update(cx, |w, cx| w.set_sidebar_width(px(380.), room, cx));
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();

    // The next window opens as wide as the last one was left.
    let (_second, ws2) = open(cx, &path);
    assert_eq!(cx.update(|cx| f32::from(ws2.read(cx).sidebar_width)), 380.);
}

/// A file with a folder "Office" of connections at these addresses, and an empty folder
/// "Archive" to move and copy into.
fn file_with_office(name: &str) -> PathBuf {
    use ony_core::model::{make_connection, make_container};
    let path = profile().join(name);
    let mut doc = ony_core::Document::new_empty_with(PASSWORD).expect("a strong password");
    {
        let cons = doc.cons_mut().expect("editable");
        let office = cons.insert(make_container("Office"));
        cons.place(office, None, None);
        for (name, host) in [("web", "10.0.0.10"), ("db", "10.0.0.9"), ("apps", "192.168.1.5"), ("mail", "10.0.0.200")]
        {
            let c = cons.insert(make_connection(name, "RDP", host));
            cons.place(c, Some(office), None);
        }
        let archive = cons.insert(make_container("Archive"));
        cons.place(archive, None, None);
    }
    std::fs::write(&path, doc.save().expect("saved")).expect("written");
    ony_platform::secrets::set_master_password(&path, PASSWORD).expect("kept");
    path
}

/// Rows picked with the mouse -- Cmd (Ctrl) to add one, Shift for a run -- are moved,
/// copied and deleted together, which is what the row menu offers when several are
/// selected; and a folder sorts by name or by IP.
#[gpui_kit::test]
async fn several_rows_move_copy_and_delete_together_and_a_folder_sorts(cx: &mut TestAppContext) {
    use gpui_kit::Modifiers;
    use ony_core::SortBy;

    setup(cx);
    let path = file_with_office("several.xml");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    ws.update(cx, |w, cx| w.set_all_expanded(true, cx));
    let named = |cx: &mut TestAppContext, name: &str| {
        cx.update(|cx| ws.read(cx).find_named(name).unwrap_or_else(|| panic!("{name} is in the file")))
    };
    let row_of = |cx: &mut TestAppContext, name: &str| {
        let n = named(cx, name);
        cx.update(|cx| ws.read(cx).order.iter().position(|o| *o == n).expect("shown"))
    };
    let names_in = |cx: &mut TestAppContext, folder: &str| {
        let f = named(cx, folder);
        cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            c.children(f).iter().map(|n| c.get(*n).unwrap().name().to_owned()).collect::<Vec<_>>()
        })
    };
    // A mouse click in the middle of the row: down and up, with the keys held.
    let click = |cx: &mut TestAppContext, name: &str, modifiers: Modifiers| {
        let ix = row_of(cx, name);
        let row = cx
            .update_window(window, |_, w, cx| {
                w.render_frame(cx);
                w.find_all(ix)
                    .into_iter()
                    .find(|s| s.path().iter().any(|p| format!("{p:?}").contains("list_item::ListItem")))
                    .expect("the row's list item")
                    .bounds()
            })
            .unwrap();
        let mut vcx = gpui_kit::VisualTestContext::from_window(window, cx);
        vcx.simulate_mouse_down(row.center(), gpui_kit::MouseButton::Left, modifiers);
        vcx.simulate_mouse_up(row.center(), gpui_kit::MouseButton::Left, modifiers);
    };
    let marked = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let w = ws.read(cx);
            let c = w.doc.as_ref().unwrap().cons();
            let mut v: Vec<String> = w.marked.iter().map(|n| c.get(*n).unwrap().name().to_owned()).collect();
            v.sort();
            v
        })
    };
    let add = if cfg!(target_os = "macos") { Modifiers::command() } else { Modifiers::control() };

    // Sorting first, so the rows below are in a known order.
    ws.update(cx, |w, cx| {
        let office = w.find_named("Office").unwrap();
        w.sort_folder(office, SortBy::Address, cx)
    });
    assert_eq!(names_in(cx, "Office"), ["db", "web", "mail", "apps"], "by IP, as numbers");
    ws.update(cx, |w, cx| {
        let office = w.find_named("Office").unwrap();
        w.sort_folder(office, SortBy::Name, cx)
    });
    assert_eq!(names_in(cx, "Office"), ["apps", "db", "mail", "web"], "by name");
    // The same choice on a folder in that order already turns it round, and back.
    for expected in [["web", "mail", "db", "apps"], ["apps", "db", "mail", "web"]] {
        ws.update(cx, |w, cx| {
            let office = w.find_named("Office").unwrap();
            w.sort_folder(office, SortBy::Name, cx)
        });
        assert_eq!(names_in(cx, "Office"), expected);
    }
    assert!(cx.update(|cx| ws.read(cx).dirty), "a sort is an edit, to save or discard");

    // A click, then Cmd-click: two rows, not one.
    click(cx, "apps", Modifiers::default());
    click(cx, "mail", add);
    assert_eq!(marked(cx), ["apps", "mail"]);
    // Cmd-click again takes one away.
    click(cx, "mail", add);
    assert_eq!(marked(cx), ["apps"]);
    // Shift-click takes the run from the last row clicked, as the Finder does.
    click(cx, "apps", Modifiers::default());
    click(cx, "mail", Modifiers::shift());
    assert_eq!(marked(cx), ["apps", "db", "mail"]);

    // Move to: all three go, and the one left behind stays.
    ws.update(cx, |w, cx| {
        let (apps, archive) = (w.find_named("apps").unwrap(), w.find_named("Archive").unwrap());
        let nodes = w.acting_on(apps);
        w.move_into(&nodes, Some(archive), cx)
    });
    assert_eq!(names_in(cx, "Archive"), ["apps", "db", "mail"]);
    assert_eq!(names_in(cx, "Office"), ["web"]);

    // Copy to: copies of all three, first in the folder, the originals where they were.
    ws.update(cx, |w, cx| {
        let (apps, office) = (w.find_named("apps").unwrap(), w.find_named("Office").unwrap());
        let nodes = w.acting_on(apps);
        w.copy_into(&nodes, Some(office), cx)
    });
    assert_eq!(names_in(cx, "Office"), ["apps", "db", "mail", "web"]);
    assert_eq!(names_in(cx, "Archive"), ["apps", "db", "mail"]);

    // Move to › Top Level: first at the top level, in their order. Then back.
    let roots = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            c.roots().iter().map(|n| c.get(*n).unwrap().name().to_owned()).collect::<Vec<_>>()
        })
    };
    let before = roots(cx);
    ws.update(cx, |w, cx| {
        let archive = w.find_named("Archive").unwrap();
        let c = w.doc.as_ref().unwrap().cons();
        let nodes = c.children(archive).to_vec();
        w.move_into(&nodes, None, cx)
    });
    let top = roots(cx);
    assert_eq!(top[..3], ["apps", "db", "mail"], "{top:?}");
    assert_eq!(top[3..], before[..]);
    ws.update(cx, |w, cx| {
        let archive = w.find_named("Archive").unwrap();
        let c = w.doc.as_ref().unwrap().cons();
        let nodes = c.roots()[..3].to_vec();
        w.move_into(&nodes, Some(archive), cx)
    });
    assert_eq!(names_in(cx, "Archive"), ["apps", "db", "mail"]);

    // Delete: one question for all three, and all three gone once it is answered.
    let archive_rows = names_in(cx, "Archive");
    assert_eq!(marked(cx), ["apps", "db", "mail"], "still the three in Archive");
    cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| {
            let apps = ws.marked[0];
            ws.confirm_delete(apps, w, cx)
        })
    })
    .unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    cx.update_window(window, |_, w, cx| w.press("enter", cx)).unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| !w.has_active_dialog(cx)).await;
    assert_eq!(archive_rows.len(), 3);
    assert!(names_in(cx, "Archive").is_empty(), "all three deleted");
    assert_eq!(names_in(cx, "Office"), ["apps", "db", "mail", "web"], "the copies stay");

    // A new folder in a selected folder: first in it.
    click(cx, "web", Modifiers::default());
    ws.update(cx, |w, cx| w.add_folder(cx));
    let office = names_in(cx, "Office");
    assert_eq!(office.len(), 5);
    assert_eq!(office[1..], ["apps", "db", "mail", "web"], "the new folder first: {office:?}");
}

/// Icon and colour for several rows: what is chosen in the dialog goes to every row picked,
/// folders included, as each row's own value, and to no other row.
#[gpui_kit::test]
async fn several_rows_get_one_icon_and_colour_from_the_dialog(cx: &mut TestAppContext) {
    use gpui_kit::component::color_picker::ColorPickerEvent;
    use gpui_kit::test::TestWindowExt as _;
    use ony_core::model::{ICON_COLOR_ATTRIBUTE, INHERIT_ICON_COLOR_ATTRIBUTE};

    setup(cx);
    let path = file_with_office("look.xml");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    ws.update(cx, |w, cx| w.set_all_expanded(true, cx));
    let picked = cx.update(|cx| {
        let w = ws.read(cx);
        ["web", "db", "Office"].map(|n| w.find_named(n).unwrap()).to_vec()
    });
    let others = cx.update(|cx| {
        let w = ws.read(cx);
        ["apps", "mail", "Archive"].map(|n| w.find_named(n).unwrap()).to_vec()
    });
    let attrs = |cx: &mut TestAppContext, nodes: &[ony_core::NodeId], key: &str| {
        cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            nodes.iter().map(|n| c.get(*n).unwrap().attr(key).map(str::to_owned)).collect::<Vec<_>>()
        })
    };
    let form = cx
        .update_window(window, |_, window, cx| crate::look::open(ws.downgrade(), picked.clone(), window, cx))
        .unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;

    // A colour, picked or typed: every row picked has it as its own.
    let picker = cx.update(|cx| form.read(cx).color_picker());
    let green: gpui_kit::Hsla = gpui_kit::rgb(0x2e7d32).into();
    picker.update(cx, |_, cx| cx.emit(ColorPickerEvent::Change(Some(green))));
    assert_eq!(attrs(cx, &picked, ICON_COLOR_ATTRIBUTE), vec![Some("#2E7D32".to_owned()); 3]);
    assert_eq!(attrs(cx, &picked, INHERIT_ICON_COLOR_ATTRIBUTE), vec![Some("false".to_owned()); 3]);

    // An icon tile, clicked: every row picked has that icon, inherited from nowhere.
    let icon = crate::assets::connection_icons()[0];
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        w.click(("look-icon", 1usize), cx)
    })
    .unwrap();
    assert_eq!(attrs(cx, &picked, "Icon"), vec![Some(icon.to_owned()); 3]);
    assert_eq!(attrs(cx, &picked, "InheritIcon"), vec![Some("false".to_owned()); 3]);
    // The first tile is the protocol's own picture, mRemoteNG's default value.
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        w.click(("look-icon", 0usize), cx)
    })
    .unwrap();
    assert_eq!(attrs(cx, &picked, "Icon"), vec![Some(crate::look::PROTOCOL_ICON.to_owned()); 3]);

    // Use theme colour: their own colour goes, so the theme's shows.
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        w.click("look-theme", cx)
    })
    .unwrap();
    assert_eq!(attrs(cx, &picked, ICON_COLOR_ATTRIBUTE), vec![None; 3]);

    // Nothing else was touched, and the file has something to save.
    assert_eq!(attrs(cx, &others, ICON_COLOR_ATTRIBUTE), vec![None; 3]);
    assert!(attrs(cx, &others, "Icon").iter().all(|i| i.as_deref() != Some(icon)));
    assert!(cx.update(|cx| ws.read(cx).dirty));

    // Done closes the dialog.
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        w.click("look-done", cx)
    })
    .unwrap();
    cx.wait_for(window, Duration::from_secs(2), |w, cx| !w.has_active_dialog(cx)).await;
}

// MARK: bringing a confCons.xml in

/// A real `confCons.xml`, written as mRemoteNG writes it, with its master password in the
/// tests' store so it opens unlocked. Returns the path and the bytes written, to compare
/// against afterwards.
fn confcons_xml(name: &str, password: &str) -> (PathBuf, Vec<u8>) {
    let path = profile().join(name);
    let mut doc = ony_core::Document::new_empty_with(password).expect("a strong password");
    let mut attributes = std::collections::BTreeMap::new();
    for (k, v) in [("Protocol", "SSH2"), ("Hostname", "imported.example.test"), ("Panel", "General")] {
        attributes.insert(k.to_owned(), v.to_owned());
    }
    {
        let cons = doc.cons_mut().expect("editable");
        let n = cons.insert(ony_core::model::Node::new("imported-1", "Imported", false, attributes));
        assert!(cons.place(n, None, None));
    }
    // As mRemoteNG makes it: PBKDF2, which is all a confCons.xml can say.
    doc.change_encryption(ony_core::crypto::Scheme::AesGcm, ony_core::keys::Kdf::Pbkdf2Sha1).expect("moved");
    // The XML writer, which only tests and onyprobe may use.
    let xml = ony_core::serializer::serialize(doc.cons(), password).expect("serialised");
    std::fs::write(&path, &xml).expect("written");
    ony_platform::secrets::set_master_password(&path, password).expect("kept");
    (path, xml.into_bytes())
}

/// Opening a confCons.xml writes `<stem>.ony` beside it and works in that from then on. The
/// XML is left byte for byte as it was, which is the whole promise of the import.
#[gpui_kit::test]
async fn opening_a_confcons_xml_converts_it_and_leaves_it_alone(cx: &mut TestAppContext) {
    setup(cx);
    let (xml_path, before) = confcons_xml("import-me.xml", PASSWORD);
    let ony_path = xml_path.with_extension("ony");
    let _ = std::fs::remove_file(&ony_path);

    let (window, ws) = open(cx, &xml_path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).path() == Some(ony_path.as_path())).await;
    assert_eq!(cx.update(|cx| ws.read(cx).path().map(|p| p.to_path_buf())), Some(ony_path.clone()));

    // The XML is untouched.
    assert_eq!(std::fs::read(&xml_path).expect("the xml is still there"), before, "the confCons.xml was written to");

    // The .ony is there, is Ony's own format, and holds the same connection.
    let written = std::fs::read(&ony_path).expect("the .ony was written");
    assert_eq!(ony_core::Format::detect(&written), ony_core::Format::Ony);
    let doc = match ony_core::Document::open(&written, Some(PASSWORD)).expect("opens") {
        ony_core::Opened::Ready(d) => d,
        ony_core::Opened::NeedsPassword(_) => panic!("the converted file asked for a password"),
    };
    let cons = doc.cons();
    let node = cons.roots()[0];
    assert_eq!(cons.get(node).unwrap().name(), "Imported");
    assert_eq!(cons.get(node).unwrap().attr("Hostname"), Some("imported.example.test"));

    cx.update(|cx| {
        let w = ws.read(cx);
        // Said once, and the person can dismiss it.
        assert!(w.converted.is_some(), "the conversion was not announced");
        assert!(w.save_error.is_none(), "{:?}", w.save_error);
        // The new path has the master password, and the old one keeps its own: the XML is
        // still a file the person can open.
        assert_eq!(stored_master_password(&ony_path).as_deref(), Some(PASSWORD));
        assert_eq!(stored_master_password(&xml_path).as_deref(), Some(PASSWORD));
    });

    // Saving again goes to the .ony and still never touches the XML.
    ws.update(cx, |w, cx| {
        w.dirty = true;
        assert!(w.save_now(cx), "the second save failed");
    });
    assert_eq!(std::fs::read(&xml_path).expect("still there"), before, "a later save wrote to the confCons.xml");

    // Nothing stored names the XML any more, so the next launch cannot reopen it and try to
    // convert it a second time. (What names the .ony is written at quit, as it always was;
    // the rename is what matters here, and prefs::tests cover it against a full set.)
    cx.update(|cx| {
        let p = crate::prefs::Prefs::global(cx);
        assert_ne!(p.last_opened_file().as_deref(), Some(xml_path.as_path()));
        assert!(!p.open_documents().contains(&xml_path), "{:?}", p.open_documents());
    });
}

/// A file under mRemoteNG's built-in password is read-only, and nothing at all is written for
/// it: no `.ony` appears until the person chooses to protect it. This is the common case for
/// a file coming from mRemoteNG, so it is the one that must not surprise anyone.
#[gpui_kit::test]
async fn a_read_only_confcons_xml_is_not_converted_until_it_is_protected(cx: &mut TestAppContext) {
    setup(cx);
    let path = profile().join("built-in.xml");
    let ony_path = path.with_extension("ony");
    let _ = std::fs::remove_file(&ony_path);
    // mRemoteNG's built-in password, which protects nothing: Ony opens such a file read-only.
    let xml = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/seed-2.6.xml")).expect("read");
    std::fs::write(&path, &xml).expect("written");

    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update(|cx| {
        let w = ws.read(cx);
        assert!(!w.editable(), "a built-in-password file is read-only");
        // Retargeted, so a save after protecting lands on the .ony...
        assert_eq!(w.path(), Some(ony_path.as_path()));
        // ...but nothing has been written, and nothing was said.
        assert!(w.converted.is_none());
    });
    assert!(!ony_path.exists(), "a read-only file was converted without being asked");
    assert_eq!(std::fs::read(&path).expect("still there"), xml, "a read-only confCons.xml was written to");
    // Nothing of a read-only file's built-in password goes into the secret store.
    assert_eq!(stored_master_password(&ony_path), None);

    // Now the person protects it, which is what the dialog's button does. The conversion
    // falls out of the save that follows: the .ony appears, the XML is still untouched.
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.protect_now(window, cx))).unwrap();
    cx.wait_for(window, Duration::from_secs(2), |_, cx| {
        ws.read(cx).doc.as_ref().is_some_and(|d| d.read_only().is_none())
    })
    .await;

    let written = std::fs::read(&ony_path).expect("protecting wrote the .ony");
    assert_eq!(ony_core::Format::detect(&written), ony_core::Format::Ony);
    assert_eq!(std::fs::read(&path).expect("still there"), xml, "protecting wrote to the confCons.xml");
    let password = stored_master_password(&ony_path).expect("the new password is kept against the .ony");
    assert_ne!(password, "mR3m");
    // It opens with it, and no longer with the built-in one.
    assert!(matches!(ony_core::Document::open(&written, Some(&password)), Ok(ony_core::Opened::Ready(_))));
    assert!(matches!(ony_core::Document::open(&written, None), Ok(ony_core::Opened::NeedsPassword(_))));
}

/// A `<stem>.ony` already beside the XML is never written over: nothing is written at all,
/// and the person is asked.
#[gpui_kit::test]
async fn an_existing_ony_beside_the_xml_is_not_clobbered(cx: &mut TestAppContext) {
    setup(cx);
    let (xml_path, xml_before) = confcons_xml("collide.xml", PASSWORD);
    let ony_path = xml_path.with_extension("ony");
    // Somebody else's file, with contents of its own.
    let ony_before = b"# not Ony's to overwrite\nony: 1\nnodes: []\n";
    std::fs::write(&ony_path, ony_before).expect("written");

    let (window, ws) = open(cx, &xml_path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    // Neither file changed, and the window still points at the XML it was asked to open.
    assert_eq!(std::fs::read(&ony_path).expect("still there"), ony_before, "the existing .ony was written over");
    assert_eq!(std::fs::read(&xml_path).expect("still there"), xml_before);
    cx.update(|cx| {
        let w = ws.read(cx);
        assert_eq!(w.path(), Some(xml_path.as_path()), "the destination moved despite the collision");
        assert!(w.converted.is_none());
    });
}

/// Save As from the collision dialog: the window gives up the `confCons.xml` and works in the
/// file it just wrote. Before the fix the dialog dispatched an action that nothing could
/// route -- the dialog had closed, so the window held no focus -- and the click did nothing.
#[gpui_kit::test]
async fn save_as_from_the_collision_dialog_switches_the_window_to_the_new_file(cx: &mut TestAppContext) {
    setup(cx);
    let (xml_path, xml_before) = confcons_xml("collide-saveas.xml", PASSWORD);
    let ony_path = xml_path.with_extension("ony");
    let ony_before = b"# not Ony's to overwrite\nony: 1\nnodes: []\n";
    std::fs::write(&ony_path, ony_before).expect("written");
    let elsewhere = profile().join("chosen-by-the-person.ony");
    let _ = std::fs::remove_file(&elsewhere);

    let (window, ws) = open(cx, &xml_path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    // The collision left the window on the XML, which is the state the dialog answers from.
    cx.update(|cx| assert_eq!(ws.read(cx).path(), Some(xml_path.as_path())));

    // What the dialog's "Save As…" button reaches, with the destination the person would
    // have picked in the chooser, which a test cannot drive.
    ws.update(cx, |w, cx| assert!(w.save_to(&elsewhere, cx), "{:?}", w.save_error));

    cx.update(|cx| {
        let w = ws.read(cx);
        // The window works in the new file, and the document no longer calls itself an
        // import, so nothing will try to convert it again.
        assert_eq!(w.path(), Some(elsewhere.as_path()));
        assert_eq!(w.doc.as_ref().unwrap().opened_as(), ony_core::Format::Ony);
    });
    // Neither file the person did not choose was touched.
    assert_eq!(std::fs::read(&ony_path).expect("still there"), ony_before);
    assert_eq!(std::fs::read(&xml_path).expect("still there"), xml_before);

    // And the window can now save, which is the point: on the XML every save was refused.
    ws.update(cx, |w, cx| {
        w.dirty = true;
        assert!(w.save_now(cx), "{:?}", w.save_error);
    });
    assert_eq!(ony_core::Format::detect(&std::fs::read(&elsewhere).unwrap()), ony_core::Format::Ony);
}

/// A window left on the `confCons.xml` cannot save: the destination holds another format and
/// the guard refuses it. That is why every answer to the collision dialog has to move the
/// window off the XML, Escape included.
#[gpui_kit::test]
async fn a_window_left_on_the_xml_cannot_save(cx: &mut TestAppContext) {
    setup(cx);
    let (xml_path, xml_before) = confcons_xml("stuck.xml", PASSWORD);
    std::fs::write(xml_path.with_extension("ony"), b"ony: 1\nnodes: []\n").expect("written");

    let (window, ws) = open(cx, &xml_path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    ws.update(cx, |w, cx| {
        w.dirty = true;
        assert!(!w.save_now(cx), "a save onto the confCons.xml was allowed");
        assert!(w.save_error.is_some(), "the refusal was not reported");
    });
    assert_eq!(std::fs::read(&xml_path).expect("still there"), xml_before, "the confCons.xml was written to");
}

/// `connections.ony` first, then mRemoteNG's `confCons.xml`, then a new file: what keeps an
/// install that predates Ony's own format working.
#[test]
fn the_default_file_prefers_onys_own_then_mremotengs() {
    let places = ony_platform::paths::Places::detect().expect("places");
    assert!(places.default_connections_file().ends_with("connections.ony"));
    assert!(places.legacy_connections_file().ends_with("confCons.xml"));
}

/// The VNC tab against the engine tests' VNC server (`FakeVNCServer.c`): the picture, where
/// clicks land, the tab's menu commands, view only and the clipboard.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod vnc {
    use std::ffi::{c_void, CString};
    use std::sync::Mutex;
    use std::time::Instant;

    use gpui_kit::{point, ClipboardItem};
    use ony_engines_sys::vnc::fake::*;

    use super::*;
    use crate::vnc_view::{Target, VncView};

    const W: i32 = 64;
    const H: i32 = 48;

    /// What the server heard, one line each: "pointer x,y mask", "key keysym down|up",
    /// "clipboard text".
    #[derive(Default)]
    struct Heard(Mutex<Vec<String>>);

    /// The server's side: no logon, a grey desktop of W x H, a clipboard text, then every
    /// message written down until the client goes.
    unsafe extern "C" fn scenario(s: *mut FakeVNC, ctx: *mut c_void) {
        let heard = &*(ctx as *const Heard);
        let mut client = [0 as std::ffi::c_char; 13];
        let version = CString::new("RFB 003.008\n").unwrap();
        let mut chosen = 0u8;
        let mut shared = 0u8;
        let name = CString::new("Test desktop").unwrap();
        if !fakevnc_version(s, version.as_ptr(), client.as_mut_ptr())
            || !fakevnc_offer(s, [1u8].as_ptr(), 1, &mut chosen)
            || !fakevnc_security_result(s, true, std::ptr::null())
            || !fakevnc_init(s, W, H, name.as_ptr(), &mut shared)
        {
            return;
        }
        let grey = vec![0x00808080u32; (W * H) as usize];
        let text = b"from the server";
        if !fakevnc_send_raw(s, 0, 0, W, H, grey.as_ptr())
            || !fakevnc_send_cut_text(s, text.as_ptr().cast(), text.len())
        {
            return;
        }
        let mut m = FakeVNCMessage::default();
        while fakevnc_next(s, &mut m) {
            let line = match m.kind {
                FAKEVNC_POINTER => format!("pointer {},{} {}", m.px, m.py, m.mask),
                FAKEVNC_KEY => format!("key {:x} {}", m.key, if m.down { "down" } else { "up" }),
                FAKEVNC_CUT_TEXT => {
                    let bytes: Vec<u8> = m.text[..m.text_length as usize].iter().map(|c| *c as u8).collect();
                    format!("clipboard {}", String::from_utf8_lossy(&bytes))
                }
                _ => continue,
            };
            heard.0.lock().unwrap().push(line);
        }
    }

    struct Server {
        server: *mut FakeVNC,
        heard: Box<Heard>,
    }

    impl Server {
        fn start() -> Server {
            Server::playing(scenario)
        }
        fn playing(scenario: FakeVNCScenario) -> Server {
            let heard = Box::new(Heard::default());
            // SAFETY: `heard` stays where it is until the server is freed (Drop).
            let server = unsafe { fakevnc_start(scenario, &*heard as *const Heard as *mut c_void) };
            assert!(!server.is_null(), "the test server did not start");
            Server { server, heard }
        }
        fn port(&self) -> u16 {
            // SAFETY: a live server.
            unsafe { fakevnc_port(self.server) as u16 }
        }
        /// What the server heard since last asked.
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.heard.0.lock().unwrap())
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            // SAFETY: started by `start`, freed once, before `heard` goes.
            unsafe { fakevnc_free(self.server) };
        }
    }

    /// Polls `f` with real waits between frames, for up to `seconds`.
    fn wait_real(
        cx: &mut TestAppContext,
        window: AnyWindowHandle,
        seconds: u64,
        mut f: impl FnMut(&mut App) -> bool,
    ) -> bool {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            cx.executor().advance_clock(Duration::from_millis(10));
            cx.run_until_parked();
            let _ = cx.update_window(window, |_, w, cx| TestWindowExt::render_frame(w, cx));
            if cx.update(|cx| f(cx)) {
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn target(port: u16, scaling: ony_core::vnc::Scaling) -> Target {
        Target {
            config: ony_vnc::Config {
                host: "127.0.0.1".into(),
                port,
                encodings: ony_core::vnc::Encoding::Hextile.libvnc_list(),
                ..Default::default()
            },
            settings: ony_core::vnc::Settings { scaling, ..Default::default() },
            local_port: None,
        }
    }

    fn open_tab(cx: &mut TestAppContext, target: Target) -> (AnyWindowHandle, Entity<VncView>) {
        let mut view = None;
        let window: AnyWindowHandle = cx
            .add_window(|window, cx| {
                let v = cx.new(|cx| VncView::new(target, window, cx));
                view = Some(v.clone());
                Root::new(v, window, cx)
            })
            .into();
        (window, view.unwrap())
    }

    /// Waits until the server has heard lines that `done` accepts; all it heard meanwhile.
    fn heard_until(
        cx: &mut TestAppContext,
        window: AnyWindowHandle,
        server: &Server,
        mut done: impl FnMut(&[String]) -> bool,
    ) -> Vec<String> {
        let mut all = Vec::new();
        wait_real(cx, window, 10, |_| {
            all.extend(server.take());
            done(&all)
        });
        all
    }

    #[gpui_kit::test]
    async fn a_vnc_tab_shows_the_desktop_and_clicks_land_where_they_point(cx: &mut TestAppContext) {
        setup(cx);
        let server = Server::start();
        let (window, view) = open_tab(cx, target(server.port(), ony_core::vnc::Scaling::Aspect));
        assert!(wait_real(cx, window, 20, |cx| view.read(cx).shown().0), "no picture");
        let (_, desktop, picture) = cx.update(|cx| view.read(cx).shown());
        assert_eq!(desktop, (W as u32, H as u32));
        // Fitted: the picture fills the tab one way at least, keeping its proportions.
        let ratio = f32::from(picture.size.width) / f32::from(picture.size.height);
        assert!((ratio - W as f32 / H as f32).abs() < 0.05, "picture {picture:?}");
        assert!(picture.size.width > gpui_kit::px(W as f32), "a desktop smaller than the tab is enlarged");

        // A click a quarter of the way in lands a quarter of the way into the desktop.
        server.take();
        // Clicks are placed from the tab's corner; the picture is letterboxed inside it.
        let area = cx.update(|cx| view.read(cx).area());
        let offset = point(
            picture.origin.x - area.origin.x + picture.size.width / 4.,
            picture.origin.y - area.origin.y + picture.size.height / 4.,
        );
        cx.update_window(window, |_, w, cx| {
            TestWindowExt::render_frame(w, cx);
            w.click_at("vnc", offset, cx)
        })
        .unwrap();
        let heard =
            heard_until(cx, window, &server, |h| h.iter().any(|l| l.ends_with(" 0") && l.starts_with("pointer")));
        let press = heard.iter().find(|l| l.starts_with("pointer") && l.ends_with(" 1")).expect("a press");
        let (x, y) = press["pointer ".len()..press.len() - 2].split_once(',').unwrap();
        let (x, y): (i32, i32) = (x.parse().unwrap(), y.parse().unwrap());
        assert!((x - W / 4).abs() <= 1 && (y - H / 4).abs() <= 1, "clicked at {x},{y}; heard {heard:?}");

        // Ctrl+Alt+Del from the tab's menu.
        view.update(cx, |v, _| v.send_ctrl_alt_del());
        let heard = heard_until(cx, window, &server, |h| h.len() >= 6);
        assert_eq!(
            heard,
            ["key ffe3 down", "key ffe9 down", "key ffff down", "key ffff up", "key ffe9 up", "key ffe3 up"]
        );
        drop(view);
    }

    /// One remote pixel per point: the desktop as large as it is, centred in a larger tab.
    /// Switched from the menu, it is fitted again.
    #[gpui_kit::test]
    async fn without_scaling_the_desktop_keeps_its_size(cx: &mut TestAppContext) {
        setup(cx);
        let server = Server::start();
        let (window, view) = open_tab(cx, target(server.port(), ony_core::vnc::Scaling::None));
        assert!(wait_real(cx, window, 20, |cx| view.read(cx).shown().0), "no picture");
        let picture = cx.update(|cx| view.read(cx).shown().2);
        assert_eq!((picture.size.width, picture.size.height), (gpui_kit::px(W as f32), gpui_kit::px(H as f32)));
        view.update(cx, |v, cx| v.set_fits(true, cx));
        assert!(wait_real(cx, window, 5, |cx| view.read(cx).shown().2.size.width > gpui_kit::px(W as f32)));
    }

    /// View only: the picture comes, nothing goes.
    #[gpui_kit::test]
    async fn view_only_sends_nothing(cx: &mut TestAppContext) {
        setup(cx);
        let server = Server::start();
        let mut t = target(server.port(), ony_core::vnc::Scaling::Aspect);
        t.settings.view_only = true;
        let (window, view) = open_tab(cx, t);
        assert!(wait_real(cx, window, 20, |cx| view.read(cx).shown().0), "no picture");
        let picture = cx.update(|cx| view.read(cx).shown().2);
        cx.update_window(window, |_, w, cx| {
            TestWindowExt::render_frame(w, cx);
            w.click_at("vnc", point(picture.size.width / 2., picture.size.height / 2.), cx)
        })
        .unwrap();
        view.update(cx, |v, _| v.send_ctrl_alt_del());
        wait_real(cx, window, 1, |_| false);
        let heard: Vec<String> = server.take().into_iter().filter(|l| !l.starts_with("clipboard")).collect();
        assert_eq!(heard, Vec::<String>::new());
        // Let go of view only: the next click goes.
        view.update(cx, |v, cx| v.set_view_only(false, cx));
        cx.update_window(window, |_, w, cx| {
            TestWindowExt::render_frame(w, cx);
            w.click_at("vnc", point(picture.size.width / 2., picture.size.height / 2.), cx)
        })
        .unwrap();
        let heard = heard_until(cx, window, &server, |h| h.iter().any(|l| l.starts_with("pointer")));
        assert!(heard.iter().any(|l| l.starts_with("pointer")), "heard {heard:?}");
    }

    /// The server's clipboard text arrives here; what is copied here goes to the server of
    /// the tab with the keyboard. Off in Settings, neither.
    #[gpui_kit::test]
    async fn the_clipboard_text_goes_both_ways(cx: &mut TestAppContext) {
        setup(cx);
        cx.update(|cx| Prefs::update(cx, |p| p.set("vncClipboard", true)));
        let server = Server::start();
        let (window, view) = open_tab(cx, target(server.port(), ony_core::vnc::Scaling::Aspect));
        assert!(wait_real(cx, window, 20, |cx| view.read(cx).shown().0), "no picture");
        let arrived = wait_real(cx, window, 10, |cx| {
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref() == Some("from the server")
        });
        assert!(arrived, "the server's clipboard did not arrive");

        cx.update_window(window, |_, w, cx| {
            w.activate_window();
            let focus = view.read(cx).focus_handle().clone();
            w.focus(&focus, cx);
            cx.write_to_clipboard(ClipboardItem::new_string("copied here".to_owned()));
        })
        .unwrap();
        let heard = heard_until(cx, window, &server, |h| h.iter().any(|l| l.starts_with("clipboard")));
        assert!(heard.contains(&"clipboard copied here".to_owned()), "heard {heard:?}");
    }

    /// Tab and Shift+Tab are the remote desktop's: gpui-base's Root steps through the window's
    /// controls with them, and the toolbar's buttons took the keyboard, and with it every key
    /// and the clipboard, which goes only to the tab with the keyboard.
    #[gpui_kit::test]
    async fn tab_stays_with_the_vnc_desktop(cx: &mut TestAppContext) {
        setup(cx);
        let server = Server::start();
        // A button beside the desktop, as the toolbar is: somewhere for Tab to go.
        use gpui_kit::{div, Context, IntoElement, ParentElement, Render, Styled, Window};
        struct WithButton(Entity<VncView>);
        impl Render for WithButton {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(gpui_kit::component::button::Button::new("beside").label("Beside"))
                    .child(div().flex_1().child(self.0.clone()))
            }
        }
        let mut view = None;
        let target = target(server.port(), ony_core::vnc::Scaling::Aspect);
        let window: AnyWindowHandle = cx
            .add_window(|window, cx| {
                let v = cx.new(|cx| VncView::new(target, window, cx));
                view = Some(v.clone());
                let outer = cx.new(|_| WithButton(v));
                Root::new(outer, window, cx)
            })
            .into();
        let view = view.unwrap();
        assert!(wait_real(cx, window, 20, |cx| view.read(cx).shown().0), "no picture");
        cx.update_window(window, |_, w, cx| {
            let focus = view.read(cx).focus_handle().clone();
            w.focus(&focus, cx);
        })
        .unwrap();
        for keys in ["tab", "shift-tab", "tab tab"] {
            cx.simulate_keystrokes(window, keys);
            cx.run_until_parked();
            let kept = cx.update_window(window, |_, w, cx| view.read(cx).focus_handle().is_focused(w)).unwrap();
            assert!(kept, "{keys} took the keyboard from the desktop");
        }
    }

    /// Keys as GPUI names them (Windows, Linux): typing goes as the character typed, a
    /// shortcut as the key's own character, and the keys that type nothing by name. (On a
    /// Mac the keys come from the system's key monitor, which the tests do not have.)
    #[cfg(not(target_os = "macos"))]
    #[gpui_kit::test]
    async fn keys_reach_the_server_as_keysyms(cx: &mut TestAppContext) {
        setup(cx);
        let server = Server::start();
        let (window, view) = open_tab(cx, target(server.port(), ony_core::vnc::Scaling::Aspect));
        assert!(wait_real(cx, window, 20, |cx| view.read(cx).shown().0), "no picture");
        cx.update_window(window, |_, w, cx| {
            let focus = view.read(cx).focus_handle().clone();
            w.focus(&focus, cx);
        })
        .unwrap();
        server.take();
        cx.simulate_keystrokes(window, "a->a shift-2->\" ctrl-c f5 enter");
        let heard = heard_until(cx, window, &server, |h| h.iter().filter(|l| l.ends_with("down")).count() >= 5);
        let downs: Vec<&str> = heard.iter().filter(|l| l.ends_with("down")).map(String::as_str).collect();
        assert!(downs.contains(&"key 61 down"), "a: {heard:?}");
        assert!(downs.contains(&"key 22 down"), "shift+2 types a quote on this layout: {heard:?}");
        assert!(downs.contains(&"key 63 down"), "ctrl+c goes as c, with ctrl held: {heard:?}");
        assert!(downs.contains(&"key ffc2 down"), "F5: {heard:?}");
        assert!(downs.contains(&"key ff0d down"), "Enter: {heard:?}");
    }

    /// A server asking for the VNC password: the challenge sent, and then, when `answered`,
    /// the client's 16-byte answer written down ("answer <hex>") and the logon accepted.
    unsafe fn password_server(s: *mut FakeVNC, ctx: *mut c_void, answered: bool) {
        let heard = &*(ctx as *const Heard);
        let mut client = [0 as std::ffi::c_char; 13];
        let version = CString::new("RFB 003.008\n").unwrap();
        let mut chosen = 0u8;
        if !fakevnc_version(s, version.as_ptr(), client.as_mut_ptr())
            || !fakevnc_offer(s, [2u8].as_ptr(), 1, &mut chosen)
        {
            return;
        }
        let challenge = [7u8; 16];
        if !fakevnc_send(s, challenge.as_ptr().cast(), 16) {
            return;
        }
        if !answered {
            fakevnc_wait_for_close(s, 10.0);
            return;
        }
        let mut answer = [0u8; 16];
        if !fakevnc_recv(s, answer.as_mut_ptr().cast(), 16) {
            return;
        }
        heard
            .0
            .lock()
            .unwrap()
            .push(format!("answer {}", answer.iter().map(|b| format!("{b:02x}")).collect::<String>()));
        let name = CString::new("Signed in").unwrap();
        let mut shared = 0u8;
        if fakevnc_security_result(s, true, std::ptr::null()) && fakevnc_init(s, W, H, name.as_ptr(), &mut shared) {
            fakevnc_wait_for_close(s, 30.0);
        }
    }
    unsafe extern "C" fn asks_for_a_password(s: *mut FakeVNC, ctx: *mut c_void) {
        password_server(s, ctx, false)
    }
    unsafe extern "C" fn takes_the_password(s: *mut FakeVNC, ctx: *mut c_void) {
        password_server(s, ctx, true)
    }

    /// A connection without a password to a server that wants one (as Quick Connect makes
    /// them): the window asks for it in the question bar, as it does for ssh, and the tab
    /// connects again with the answer. The fake server takes one client, so the second
    /// connection goes to a second one, the connection's port changed while the question waits.
    #[gpui_kit::test]
    async fn a_missing_password_is_asked_for_and_the_tab_connects_again(cx: &mut TestAppContext) {
        setup(cx);
        let first = Server::playing(asks_for_a_password);
        let second = Server::playing(takes_the_password);
        let (path, id) = file_with_connection("vnc-ask.ony");
        let (window, ws) = open(cx, &path);
        cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
        let node = cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
        });
        let port = |p: u16| {
            move |c: &mut ony_core::ConfCons| {
                let n = c.get_mut(node).unwrap();
                n.set_attr("Hostname", "127.0.0.1");
                n.set_attr("Port", p.to_string());
                n.set_attr("VNCProxyType", "");
            }
        };
        ws.update(cx, |w, cx| w.change(port(first.port()), cx));
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();

        let asked = wait_real(cx, window, 20, |cx| !ws.read(cx).pending.is_empty());
        assert!(asked, "no password was asked for");
        let prompt = cx.update(|cx| ws.read(cx).pending[0].ask.prompt.clone());
        assert_eq!(prompt, "Password for 127.0.0.1:");
        assert_eq!(cx.update(|cx| ws.read(cx).pending.len()), 1, "VNC's password logon takes no user name");

        ws.update(cx, |w, cx| w.change(port(second.port()), cx));
        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |w, cx| {
                w.answer.update(cx, |s, cx| s.set_value("typed-pw", window, cx));
                w.reply(true, window, cx)
            })
        })
        .unwrap();
        let view = cx.update(|cx| match &ws.read(cx).tabs[0].body {
            Body::Vnc(v) => v.clone(),
            _ => panic!("a VNC tab"),
        });
        assert!(wait_real(cx, window, 20, |cx| view.read(cx).connected_once()), "not connected with the answer");
        let heard = second.take();
        assert!(
            heard.iter().any(|l| l.starts_with("answer ") && l != &format!("answer {}", "00".repeat(16))),
            "{heard:?}"
        );
        // Typed in, never saved: the file has no password.
        cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            assert_eq!(c.get(node).unwrap().attr("Password").unwrap_or(""), "");
        });
    }

    /// A connection set to go through a proxy is not opened, and the tab says why.
    #[gpui_kit::test]
    async fn a_connection_through_a_proxy_is_not_opened(cx: &mut TestAppContext) {
        setup(cx);
        let (path, id) = file_with_connection("vnc-proxy.ony");
        let (window, ws) = open(cx, &path);
        cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
        let node = cx.update(|cx| {
            let c = ws.read(cx).doc.as_ref().unwrap().cons();
            c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).expect("the connection")
        });
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open(node, false, window, cx))).unwrap();
        let view = cx.update(|cx| match &ws.read(cx).tabs[0].body {
            Body::Vnc(view) => view.clone(),
            _ => panic!("a VNC connection opens a VNC tab"),
        });
        cx.update(|cx| {
            let v = view.read(cx);
            assert_eq!(v.status().as_deref(), Some(t("Ony.VNC.Reason.ProxyUnsupported")));
            assert!(v.ended() && !v.connected_once());
        });
    }
}

/// Return in a question gives the answer whose button has the keyboard, which starts on the
/// one that changes nothing, or on the primary one: never on Delete or Stop as the first
/// button. It used to go to the dialog, which closed with no answer, so that Return on "Stop
/// the work under way?" neither stopped the work nor closed the tab.
#[gpui_kit::test]
async fn return_in_a_question_gives_the_answer_with_the_keyboard(cx: &mut TestAppContext) {
    setup(cx);
    let path = locked_file("return.xml");
    let (window, _ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
    cx.update_window(window, |_, w, cx| w.close_dialog(cx)).unwrap();
    // Each round: the answers' styles, the keys pressed, and the answer they give.
    let rounds: [(&[Style], &[&str], usize); 3] = [
        (&[Style::Danger, Style::Plain], &["enter"], 2),
        (&[Style::Danger, Style::Plain], &["shift-tab", "enter"], 1),
        (&[Style::Plain, Style::Primary, Style::Plain], &["enter"], 2),
    ];
    for (styles, keys, expected) in rounds {
        let ran = Rc::new(Cell::new(0));
        cx.update_window(window, |_, w, cx| {
            let choices = styles
                .iter()
                .enumerate()
                .map(|(i, style)| {
                    let r = ran.clone();
                    let c = Choice::new(format!("Answer {i}"), *style, move |_, _| r.set(i + 1));
                    if *style == Style::Plain && styles.len() == 2 {
                        c.on_escape()
                    } else {
                        c
                    }
                })
                .collect();
            dialogs::ask(w, cx, "Question", "body", choices);
        })
        .unwrap();
        cx.wait_for(window, Duration::from_secs(2), |w, cx| w.has_active_dialog(cx)).await;
        cx.run_until_parked();
        for key in keys {
            cx.update_window(window, |_, w, cx| {
                w.render_frame(cx);
                w.press(key, cx)
            })
            .unwrap();
            cx.run_until_parked();
        }
        cx.wait_for(window, Duration::from_secs(2), |w, cx| !w.has_active_dialog(cx)).await;
        assert_eq!(ran.get(), expected, "{keys:?} with {} answers", styles.len());
    }
}

/// Unlocking reads the file again, which numbers its nodes afresh. The rows selected together
/// follow their connections: they kept their old numbers, which in the file read again were
/// other connections, so that Move, Copy or Delete of the selection acted on those.
#[gpui_kit::test]
async fn the_selected_rows_follow_their_connections_through_a_lock(cx: &mut TestAppContext) {
    setup(cx);
    let (path, _) = file_with_connection("selection-lock.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    // New connections placed before the first: their numbers come after it in memory, and
    // before it in the file as read again.
    let marked = ws.update(cx, |w, cx| {
        let mut made = Vec::new();
        w.change(
            |c| {
                for name in ["A", "B", "C"] {
                    let n = c.insert(ony_core::model::make_connection(name, "SSH2", "example.test"));
                    assert!(c.place(n, None, Some(0)));
                    made.push(n);
                }
            },
            cx,
        );
        w.marked = vec![made[0], made[2]];
        w.anchor = Some(made[2]);
        made
    });
    let names = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let w = ws.read(cx);
            let c = w.doc.as_ref().unwrap().cons();
            let name = |n: ony_core::NodeId| c.get(n).map(|x| x.name().to_owned()).unwrap_or_default();
            (w.marked.iter().map(|n| name(*n)).collect::<Vec<_>>(), w.anchor.map(name))
        })
    };
    assert_eq!(names(cx), (vec!["A".to_owned(), "C".to_owned()], Some("C".to_owned())));
    assert!(cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.lock_now(window, cx))).unwrap());
    cx.run_until_parked();
    assert!(cx
        .update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.try_unlock(PASSWORD, false, window, cx)))
        .unwrap());
    cx.run_until_parked();
    assert_ne!(cx.update(|cx| ws.read(cx).marked.clone()), [marked[0], marked[2]], "numbered afresh");
    assert_eq!(names(cx), (vec!["A".to_owned(), "C".to_owned()], Some("C".to_owned())));
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// A file's folders start closed, though the file marks them open as mRemoteNG saves them;
/// with Settings' Open folders as the file marks them, they start as it says. The file keeps
/// its marks either way.
#[gpui_kit::test]
async fn folders_start_closed_unless_settings_says_to_open_them_as_the_file_marks(cx: &mut TestAppContext) {
    setup(cx);
    let path = profile().join("folders-closed.ony");
    let mut doc = ony_core::Document::new_empty_with(PASSWORD).expect("a strong password");
    let folder_id = "6b0f3c1e-2d4a-4b8e-9c7f-1a2b3c4d5e6f".to_owned();
    {
        let cons = doc.cons_mut().expect("editable");
        let mut a = std::collections::BTreeMap::new();
        a.insert("Expanded".to_owned(), "true".to_owned());
        let folder = cons.insert(ony_core::model::Node::new(folder_id.clone(), "Servers", true, a));
        assert!(cons.place(folder, None, None));
        let mut a = std::collections::BTreeMap::new();
        a.insert("Protocol".to_owned(), "SSH2".to_owned());
        let n =
            cons.insert(ony_core::model::Node::new("7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e5f".to_owned(), "web", false, a));
        assert!(cons.place(n, Some(folder), None));
    }
    std::fs::write(&path, doc.save().expect("saved")).expect("written");
    ony_platform::secrets::set_master_password(&path, PASSWORD).expect("kept");

    for open_as_marked in [false, true] {
        cx.update(|cx| cx.global_mut::<Prefs>().set("openSavedFolders", open_as_marked));
        let (window, ws) = open(cx, &path);
        cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
        cx.update(|cx| {
            let w = ws.read(cx);
            assert_eq!(w.expanded.contains(&folder_id), open_as_marked, "open as marked: {open_as_marked}");
            let c = w.doc.as_ref().unwrap().cons();
            let folder = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == folder_id)).unwrap();
            assert!(c.expanded(folder), "the file keeps its mark");
        });
        cx.update_window(window, |_, window, _| window.remove_window()).unwrap();
    }
}
