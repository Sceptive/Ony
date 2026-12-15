// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The file manager in a headless window, with the test SFTP server of `ony-sftp` in place of
//! ssh: the keys, the panes, and what is done to files.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use ony_sftp::test_server::{connect, Faults};

use crate::files_view::FilesView;
use crate::ui_tests::{file_with_connection, open, profile, setup, wait_until};
use crate::workspace::{Body, Workspace};

/// A folder of the server's, made anew, with two folders and some files in it.
fn tree(name: &str) -> PathBuf {
    let root = profile().join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("assets").join("deep")).unwrap();
    std::fs::create_dir_all(root.join("logs")).unwrap();
    for (file, text) in [
        ("index.html", "<html>"),
        ("notes.txt", "n"),
        ("robots.txt", "robots"),
        (".env", "x"),
        ("assets/logo.svg", "<svg>"),
    ] {
        std::fs::write(root.join(file), text).unwrap();
    }
    root
}

struct Shown {
    window: AnyWindowHandle,
    ws: Entity<Workspace>,
    view: Entity<FilesView>,
}

impl Shown {
    /// The tab on a connection of the file, its left pane on a server over `left` and its
    /// right one on this computer's `right`.
    async fn new(cx: &mut TestAppContext, file: &str, left: &Path, faults: Faults, right: &Path) -> Shown {
        setup(cx);
        let (path, id) = file_with_connection(file);
        let (window, ws) = open(cx, &path);
        cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |w, cx| {
                let c = w.doc.as_ref().unwrap().cons();
                let node = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
                w.change(
                    |c| {
                        let n = c.get_mut(node).unwrap();
                        n.set_attr("Protocol", "SSH2");
                        // Nobody answers there: the tests put their own session in its place.
                        n.set_attr("Hostname", "127.0.0.1");
                        n.set_attr("Port", "9");
                    },
                    cx,
                );
                w.file_manager = true;
                w.open(node, true, window, cx);
            })
        })
        .unwrap();
        let view = cx.update(|cx| match &ws.read(cx).tabs.last().unwrap().body {
            Body::Files(v) => v.clone(),
            _ => panic!("SFTP opens the file manager"),
        });
        let s = Shown { window, ws, view };
        // ssh has given up by then, so it does not end the session that takes its place.
        wait_until(cx, window, 30, |cx| s.view.read(cx).down(0).is_some());
        let session = connect(left, faults).unwrap();
        let right = right.to_string_lossy().into_owned();
        s.update(cx, |v, window, cx| {
            v.attach(0, session, window, cx);
            v.show_folder(1, &right, window, cx);
        });
        wait_until(cx, window, 10, |cx| {
            let v = s.view.read(cx);
            v.names(0).is_some() && v.names(1).is_some() && v.folder(1) == right
        });
        s
    }

    fn update(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut FilesView, &mut gpui_kit::Window, &mut gpui_kit::Context<FilesView>),
    ) {
        cx.update_window(self.window, |_, window, cx| self.view.update(cx, |v, cx| f(v, window, cx))).unwrap();
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        for key in keys.split(' ') {
            cx.update_window(self.window, |_, w, cx| w.press(key, cx)).unwrap();
            cx.run_until_parked();
        }
    }

    /// Types into the dialog that is open, over what it offers, and presses Return.
    fn answer(&self, cx: &mut TestAppContext, text: &str) {
        self.dialog(cx, true);
        cx.update_window(self.window, |_, w, cx| w.input(text, cx)).unwrap();
        self.press(cx, "enter");
        self.dialog(cx, false);
    }

    fn dialog(&self, cx: &mut TestAppContext, there: bool) {
        for _ in 0..500 {
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
            let is = cx
                .update_window(self.window, |_, w, cx| {
                    w.render_frame(cx);
                    w.has_active_dialog(cx)
                })
                .unwrap();
            if is == there {
                return;
            }
        }
        panic!("a dialog {}", if there { "did not open" } else { "did not close" });
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) {
        let id = id.into();
        // A dialog on its way out still has its buttons.
        for _ in 0..200 {
            let shown = cx
                .update_window(self.window, |_, w, cx| {
                    w.render_frame(cx);
                    w.find_all(id.clone()).len()
                })
                .unwrap();
            if shown == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            cx.executor().advance_clock(Duration::from_millis(10));
            cx.run_until_parked();
        }
        cx.update_window(self.window, |_, w, cx| {
            w.render_frame(cx);
            w.click(id, cx)
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn names(&self, cx: &mut TestAppContext, side: usize, names: &[&str]) {
        wait_until(cx, self.window, 10, |cx| self.view.read(cx).names(side).is_some_and(|n| n == names));
    }

    fn read<T>(&self, cx: &mut TestAppContext, f: impl FnOnce(&FilesView) -> T) -> T {
        cx.update(|cx| f(self.view.read(cx)))
    }

    fn close(self, cx: &mut TestAppContext) {
        drop((self.ws, self.view));
        cx.update_window(self.window, |_, w, _| w.remove_window()).unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn the_panes_are_worked_from_the_keyboard(cx: &mut TestAppContext) {
    let (left, right) = (tree("keys-left"), tree("keys-right"));
    let s = Shown::new(cx, "files-keys.ony", &left, Faults::default(), &right).await;
    s.names(cx, 0, &["assets", "logs", "index.html", "notes.txt", "robots.txt"]);
    assert_eq!(s.read(cx, |v| (v.active_side(), v.folder(0), v.at_cursor(0))), (0, "/".into(), "assets".into()));

    // Into a folder and out of it: the cursor is back on it.
    s.press(cx, "down enter");
    s.names(cx, 0, &[]);
    assert_eq!(s.read(cx, |v| v.folder(0)), "/logs");
    s.press(cx, "backspace");
    s.names(cx, 0, &["assets", "logs", "index.html", "notes.txt", "robots.txt"]);
    assert_eq!(s.read(cx, |v| v.at_cursor(0)), "logs");

    // Ctrl-Right and Ctrl-Left change panes; Tab does not.
    s.press(cx, "ctrl-right");
    assert_eq!(s.read(cx, |v| v.active_side()), 1);
    s.press(cx, "down down");
    assert_eq!(s.read(cx, |v| (v.at_cursor(0), v.at_cursor(1))), ("logs".into(), "logs".into()));
    s.press(cx, "ctrl-left");
    assert_eq!(s.read(cx, |v| v.active_side()), 0);

    // Marking: Space and Insert go on to the next; the star turns it round; a pattern.
    s.press(cx, "home space insert");
    assert_eq!(s.read(cx, |v| v.chosen(0)), ["assets", "logs"]);
    s.press(cx, "*");
    assert_eq!(s.read(cx, |v| v.chosen(0)), ["index.html", "notes.txt", "robots.txt"]);
    s.press(cx, "-");
    s.answer(cx, "*.txt");
    assert_eq!(s.read(cx, |v| v.chosen(0)), ["index.html"]);
    s.press(cx, "+");
    s.answer(cx, "r*");
    assert_eq!(s.read(cx, |v| v.chosen(0)), ["index.html", "robots.txt"]);

    // Letters go to a name, and Esc ends that.
    s.press(cx, "n o");
    assert_eq!(s.read(cx, |v| v.at_cursor(0)), "notes.txt");
    s.press(cx, "escape r");
    assert_eq!(s.read(cx, |v| v.at_cursor(0)), "robots.txt");

    // Ctrl-U swaps the panes: the keyboard stays on its side.
    s.press(cx, "ctrl-u");
    assert_eq!(s.read(cx, |v| (v.active_side(), v.folder(1))), (0, "/".into()));

    // F9 is a menu, whose Esc gives the keyboard back; F10 closes the tab.
    s.press(cx, "f9");
    assert!(s.read(cx, |v| v.menu_open()));
    s.press(cx, "escape");
    assert!(!s.read(cx, |v| v.menu_open()));
    s.press(cx, "ctrl-right");
    assert_eq!(s.read(cx, |v| v.active_side()), 1);
    s.press(cx, "f10");
    assert!(cx.update(|cx| s.ws.read(cx).tabs.is_empty()));
    s.close(cx);
}

#[gpui_kit::test]
async fn folders_are_made_and_files_renamed_and_deleted(cx: &mut TestAppContext) {
    let left = tree("work-left");
    let s = Shown::new(cx, "files-work.ony", &left, Faults::default(), &left).await;

    // On the server, and the cursor is on what was made.
    s.press(cx, "f7");
    s.answer(cx, "new one");
    s.names(cx, 0, &["assets", "logs", "new one", "index.html", "notes.txt", "robots.txt"]);
    assert_eq!(s.read(cx, |v| v.at_cursor(0)), "new one");
    assert!(left.join("new one").is_dir());

    s.press(cx, "n o f6");
    s.answer(cx, "aaa.txt");
    s.names(cx, 0, &["assets", "logs", "new one", "aaa.txt", "index.html", "robots.txt"]);
    assert_eq!(s.read(cx, |v| v.at_cursor(0)), "aaa.txt");

    // A name that is taken, and one that is none: said, and nothing is done.
    s.press(cx, "f6");
    s.answer(cx, "index.html");
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).note(0).is_some());
    assert_eq!(std::fs::read(left.join("index.html")).unwrap(), b"<html>");
    s.press(cx, "escape f7");
    s.answer(cx, "../out");
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).note(0).is_some());
    assert!(!left.parent().unwrap().join("out").exists());

    // Delete asks; Esc keeps everything.
    s.press(cx, "escape home space delete");
    s.dialog(cx, true);
    s.press(cx, "escape");
    s.dialog(cx, false);
    assert!(left.join("assets").exists());
    // The marked folder goes with all that is in it, and nothing else does.
    s.press(cx, "f8");
    s.dialog(cx, true);
    s.click(cx, ("choice", 0usize));
    s.names(cx, 0, &["logs", "new one", "aaa.txt", "index.html", "robots.txt"]);
    assert!(!left.join("assets").exists() && left.join(".env").exists());

    // The same on this computer, on the other side.
    s.press(cx, "ctrl-right ctrl-r");
    s.names(cx, 1, &["logs", "new one", "aaa.txt", "index.html", "robots.txt"]);
    s.press(cx, "a a delete");
    s.dialog(cx, true);
    s.click(cx, ("choice", 0usize));
    s.names(cx, 1, &["logs", "new one", "index.html", "robots.txt"]);
    assert!(!left.join("aaa.txt").exists());
    s.close(cx);
}

#[gpui_kit::test]
async fn a_lost_server_leaves_the_other_pane_at_work_and_comes_back(cx: &mut TestAppContext) {
    let (left, right) = (tree("lost-left"), tree("lost-right"));
    let s = Shown::new(cx, "files-lost.ony", &left, Faults::default(), &right).await;
    s.press(cx, "home enter");
    s.names(cx, 0, &["deep", "logo.svg"]);
    assert!(cx.update(|cx| s.ws.read(cx).session_count(cx)) == 1);

    s.update(cx, |v, _, _| v.hang_up(0));
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).down(0).is_some());
    assert_eq!(cx.update(|cx| s.ws.read(cx).session_count(cx)), 0);
    // Nothing can be done there, and what was listed is still to be seen.
    s.press(cx, "f7");
    assert!(!cx.update_window(s.window, |_, w, cx| w.has_active_dialog(cx)).unwrap());
    assert_eq!(s.read(cx, |v| v.names(0)).unwrap(), ["deep", "logo.svg"]);
    s.press(cx, "ctrl-right home down enter");
    s.names(cx, 1, &["deep", "logo.svg"]);

    // Ctrl-R connects again, which fails here and says so in the pane; a server that is there
    // again shows the folder that was open.
    s.press(cx, "ctrl-left ctrl-r");
    assert!(s.read(cx, |v| v.down(0).is_none()), "ssh is being started");
    wait_until(cx, s.window, 30, |cx| s.view.read(cx).down(0).is_some());
    let session = connect(&left, Faults::default()).unwrap();
    s.update(cx, |v, window, cx| v.attach(0, session, window, cx));
    s.names(cx, 0, &["deep", "logo.svg"]);
    assert_eq!(s.read(cx, |v| v.folder(0)), "/assets");
    s.close(cx);
}

/// Cancelling a question of ssh's gives up its pane; the tab and the other pane stay.
#[gpui_kit::test]
async fn a_refused_question_gives_up_one_pane(cx: &mut TestAppContext) {
    let (left, right) = (tree("ask-left"), tree("ask-right"));
    let s = Shown::new(cx, "files-ask.ony", &left, Faults::default(), &right).await;
    let (reply, answer) = std::sync::mpsc::channel();
    cx.update_window(s.window, |_, window, cx| {
        s.ws.update(cx, |w, cx| {
            let pane = Some((0, "Box".to_owned()));
            let ask = crate::connect::Ask { prompt: "Password:".into(), reply, visible: false, pane };
            w.pending.push(crate::workspace::Pending { ask, tab: w.active.unwrap() });
            w.reply(false, window, cx);
        })
    })
    .unwrap();
    assert_eq!(answer.recv().unwrap(), None);
    assert!(s.read(cx, |v| v.down(0).is_some() && v.down(1).is_none()));
    assert_eq!(cx.update(|cx| s.ws.read(cx).tabs.len()), 1);
    // The keyboard is the panes' again.
    s.press(cx, "ctrl-right home down enter");
    s.names(cx, 1, &["deep", "logo.svg"]);
    s.close(cx);
}

#[gpui_kit::test]
async fn each_pane_shows_what_is_chosen_for_it(cx: &mut TestAppContext) {
    let (left, right) = (tree("place-left"), tree("place-right"));
    let s = Shown::new(cx, "files-place.ony", &left, Faults::default(), &right).await;

    // Alt-F2: the right pane's list, this computer first. The cursor goes with it.
    s.press(cx, "alt-f2");
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).menu_open());
    assert_eq!(s.read(cx, |v| v.active_side()), 1);
    s.press(cx, "escape alt-f1");
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).menu_open());
    s.press(cx, "down enter");
    // This computer's home, in place of the server.
    let home = cx.update(|_| ony_sftp::Place::home(&ony_sftp::Local).unwrap().display());
    wait_until(cx, s.window, 30, |cx| s.view.read(cx).folder(0) == home && s.view.read(cx).names(0).is_some());
    assert_eq!(cx.update(|cx| s.ws.read(cx).session_count(cx)), 0);

    // A folder that is not there is said, and the pane stays where it was.
    let missing = right.join("missing").to_string_lossy().into_owned();
    s.update(cx, |v, window, cx| v.show_folder(1, &missing, window, cx));
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).note(1).is_some());
    assert_eq!(s.read(cx, |v| v.folder(1)), right.to_string_lossy());

    // The mouse: a click puts the cursor there, two open a folder.
    s.click(cx, ("files-right", 3usize));
    assert_eq!(s.read(cx, |v| (v.active_side(), v.at_cursor(1))), (1, "index.html".into()));
    cx.update_window(s.window, |_, w, cx| w.double_click(("files-right", 1usize), cx)).unwrap();
    s.names(cx, 1, &["deep", "logo.svg"]);
    s.close(cx);
}
