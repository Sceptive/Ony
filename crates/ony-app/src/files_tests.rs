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
use crate::prefs::{Prefs, LAST_FOLDERS};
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
        // The tests share a preferences file, and the connection's id is the same in all of them:
        // without this a pane begins in the folder another test was in last. Only in this test's
        // copy, which was read by `setup`.
        cx.update(|cx| cx.global_mut::<Prefs>().remove(LAST_FOLDERS));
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

    s.press(cx, "n o shift-f6");
    s.answer(cx, "aaa.txt");
    s.names(cx, 0, &["assets", "logs", "new one", "aaa.txt", "index.html", "robots.txt"]);
    assert_eq!(s.read(cx, |v| v.at_cursor(0)), "aaa.txt");

    // A name that is taken, and one that is none: said, and nothing is done.
    s.press(cx, "shift-f6");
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

    // Chosen with the mouse, the keyboard is the panes' again all the same.
    s.click(cx, ("files-place", 0usize));
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).menu_open());
    cx.update_window(s.window, |_, w, cx| {
        w.render_frame(cx);
        let first = w.find("popup-menu").bounds().origin + gpui_kit::point(gpui_kit::px(30.), gpui_kit::px(18.));
        w.drag(first, first, cx);
    })
    .unwrap();
    wait_until(cx, s.window, 10, |cx| !s.view.read(cx).menu_open());
    wait_until(cx, s.window, 30, |cx| s.view.read(cx).folder(0) == home && s.view.read(cx).names(0).is_some());
    assert_eq!(s.read(cx, |v| v.active_side()), 0);
    s.press(cx, "ctrl-right");
    assert_eq!(s.read(cx, |v| v.active_side()), 1);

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

impl Shown {
    /// Transfers reach the left pane's server too.
    fn serve(&self, cx: &mut TestAppContext, root: &Path, faults: Faults) {
        self.update(cx, |v, _, _| {
            let to = v.source(0).unwrap();
            v.serve(to, root, faults);
        });
    }

    /// Presses Return in the dialog that is open: what it offers is taken.
    fn accept(&self, cx: &mut TestAppContext) {
        self.dialog(cx, true);
        self.press(cx, "enter");
        self.dialog(cx, false);
    }

    fn asked(&self, cx: &mut TestAppContext, about: &str) {
        wait_until(cx, self.window, 10, |cx| self.view.read(cx).question().is_some_and(|q| q.ends_with(about)));
    }

    fn idle(&self, cx: &mut TestAppContext) {
        wait_until(cx, self.window, 10, |cx| !self.view.read(cx).busy());
    }

    /// As `idle`, for a copy that may take longer: to and from Samba, whose every file is
    /// synced to a slow disk, while the other tests run.
    fn idle_for(&self, cx: &mut TestAppContext, seconds: u64) {
        wait_until(cx, self.window, seconds, |cx| !self.view.read(cx).busy());
    }
}

fn text(path: PathBuf) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[gpui_kit::test]
async fn files_are_copied_and_moved_to_the_other_pane(cx: &mut TestAppContext) {
    let (left, right) = (tree("copy-left"), tree("copy-right"));
    for f in ["index.html", "notes.txt", "robots.txt"] {
        std::fs::write(right.join(f), "mine").unwrap();
    }
    let s = Shown::new(cx, "files-copy.ony", &left, Faults::default(), &right).await;
    s.serve(cx, &left, Faults::default());

    // All three are there already: one replaced, one kept beside, one left alone.
    s.press(cx, "+");
    s.answer(cx, "*.*");
    s.press(cx, "f5");
    s.accept(cx);
    s.asked(cx, "index.html");
    s.press(cx, "alt-1");
    s.asked(cx, "notes.txt");
    s.click(cx, ("files-answer", 2usize));
    s.asked(cx, "robots.txt");
    s.press(cx, "alt-2");
    s.idle(cx);
    assert_eq!(text(right.join("index.html")), "<html>");
    assert_eq!(text(right.join("notes.txt")), "mine");
    assert_eq!(text(right.join("robots.txt")), "mine");
    let both = std::fs::read_dir(&right).unwrap().filter(|e| {
        let name = e.as_ref().unwrap().file_name().to_string_lossy().into_owned();
        name.starts_with("notes") && name != "notes.txt"
    });
    assert_eq!(both.count(), 1);
    // What was left out is said, and Esc puts that away.
    assert!(s.read(cx, |v| v.report()).is_some_and(|r| r.contains("robots.txt")));
    s.press(cx, "escape");
    assert_eq!(s.read(cx, |v| v.report()), None);

    // One answer for all of them.
    s.press(cx, "ctrl-r");
    s.names(cx, 0, &["assets", "logs", "index.html", "notes.txt", "robots.txt"]);
    for f in ["index.html", "notes.txt", "robots.txt"] {
        std::fs::write(right.join(f), "mine").unwrap();
    }
    s.press(cx, "+");
    s.answer(cx, "*.*");
    s.press(cx, "f5");
    s.accept(cx);
    s.asked(cx, "index.html");
    s.press(cx, "alt-0 alt-1");
    s.idle(cx);
    assert_eq!(text(right.join("robots.txt")), "robots");

    // F6 the other way, into a folder that is typed: gone here, there over there.
    s.press(cx, "ctrl-right escape r o f6");
    s.answer(cx, "/logs");
    s.idle(cx);
    assert!(!right.join("robots.txt").exists());
    assert_eq!(text(left.join("logs/robots.txt")), "robots");
    assert_eq!(s.read(cx, |v| v.report()), None);
    s.close(cx);
}

#[gpui_kit::test]
async fn files_go_from_one_server_to_another(cx: &mut TestAppContext) {
    let (left, right) = (tree("remote-left"), tree("remote-right"));
    let s = Shown::new(cx, "files-remote.ony", &left, Faults::default(), &right).await;
    s.serve(cx, &left, Faults::default());
    s.update(cx, |v, window, cx| {
        let Some(crate::workspace::Source::File(n)) = v.source(0) else { panic!("a connection of the file") };
        v.attach_server(1, crate::workspace::Source::Quick(n), &right, window, cx);
    });
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).folder(1) == "/" && s.view.read(cx).names(1).is_some());
    std::fs::remove_dir_all(right.join("assets")).unwrap();

    s.press(cx, "home f5");
    s.accept(cx);
    s.idle(cx);
    assert_eq!(text(right.join("assets/logo.svg")), "<svg>");
    assert!(right.join("assets/deep").is_dir() && left.join("assets/logo.svg").exists());
    // And moved, into a folder: the same name on another server is another file.
    s.press(cx, "n o f6");
    s.answer(cx, "/logs");
    s.idle(cx);
    assert_eq!(text(right.join("logs/notes.txt")), "n");
    assert!(!left.join("notes.txt").exists());
    assert_eq!(s.read(cx, |v| v.report()), None);
    s.close(cx);
}

/// What was not copied is named, and tried again over a new connection.
#[gpui_kit::test]
async fn a_copy_that_fails_can_be_tried_again(cx: &mut TestAppContext) {
    let (left, right) = (tree("again-left"), tree("again-right"));
    std::fs::remove_file(right.join("index.html")).unwrap();
    let s = Shown::new(cx, "files-again.ony", &left, Faults::default(), &right).await;

    // ssh cannot be opened a second time.
    s.press(cx, "i n f5");
    s.accept(cx);
    wait_until(cx, s.window, 30, |cx| s.view.read(cx).report().is_some());
    assert!(!s.read(cx, |v| v.busy()));
    // Then it is, and ends in the middle.
    s.serve(cx, &left, Faults { hang_up_at: Some(3), ..Faults::default() });
    s.click(cx, "files-again");
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).report().is_some_and(|r| r.contains("index.html")));
    assert!(!right.join("index.html").exists());
    assert!(s.read(cx, |v| v.down(0).is_none()), "the pane has a connection of its own");
    // And at last it works.
    s.serve(cx, &left, Faults::default());
    s.click(cx, "files-again");
    s.idle(cx);
    assert_eq!(text(right.join("index.html")), "<html>");
    assert_eq!(s.read(cx, |v| v.report()), None);
    s.close(cx);
}

#[gpui_kit::test]
async fn closing_the_tab_asks_while_files_are_copied(cx: &mut TestAppContext) {
    let (left, right) = (tree("closing-left"), tree("closing-right"));
    std::fs::write(right.join("index.html"), "mine").unwrap();
    let s = Shown::new(cx, "files-closing.ony", &left, Faults::default(), &right).await;
    s.serve(cx, &left, Faults::default());
    s.press(cx, "i n f5");
    s.accept(cx);
    s.asked(cx, "index.html");
    let label = cx.update(|cx| {
        let w = s.ws.read(cx);
        w.tab_label(&w.tabs[0], cx).to_string()
    });
    assert!(label.ends_with("a question"), "{label}");

    // Go on: nothing is stopped.
    s.press(cx, "f10");
    s.dialog(cx, true);
    s.click(cx, ("choice", 1usize));
    s.dialog(cx, false);
    assert!(s.read(cx, |v| v.busy()));
    assert_eq!(cx.update(|cx| s.ws.read(cx).tabs.len()), 1);
    // The window asks too.
    let handle = s.window;
    let closes = cx
        .update_window(s.window, |_, window, cx| s.ws.update(cx, |w, cx| w.request_close(handle, window, cx)))
        .unwrap();
    assert!(!closes);
    s.dialog(cx, true);
    cx.update_window(s.window, |_, window, cx| window.close_dialog(cx)).unwrap();
    s.dialog(cx, false);

    s.press(cx, "f10");
    s.dialog(cx, true);
    s.click(cx, ("choice", 0usize));
    assert!(cx.update(|cx| s.ws.read(cx).tabs.is_empty()));
    assert_eq!(text(right.join("index.html")), "mine");
    s.close(cx);
}

/// The folders are remembered outside the connection file, and a file numbered anew by
/// unlocking does not give a pane another connection.
#[gpui_kit::test]
async fn folders_are_remembered_and_a_lock_keeps_the_connections_apart(cx: &mut TestAppContext) {
    let (left, right) = (tree("kept-left"), tree("kept-right"));
    let s = Shown::new(cx, "files-kept.ony", &left, Faults::default(), &right).await;
    s.press(cx, "home enter");
    s.names(cx, 0, &["deep", "logo.svg"]);
    let id = cx.update_window(s.window, |_, window, cx| {
        s.ws.update(cx, |w, cx| {
            let c = w.doc.as_ref().unwrap().cons();
            let id = c.get(c.roots()[0]).unwrap().id().to_owned();
            // Another connection, before this one in the file.
            w.change(
                |c| {
                    let other = ony_core::model::Node::new("other".to_owned(), "Other", false, Default::default());
                    let n = c.insert(other);
                    assert!(c.place(n, None, Some(0)));
                },
                cx,
            );
            assert!(w.lock_now(window, cx));
            assert!(w.try_unlock(crate::ui_tests::PASSWORD, false, window, cx));
            id
        })
    });
    let id = id.unwrap();
    let now = cx.update(|cx| s.ws.read(cx).doc.as_ref().unwrap().cons().find_by_id(&id).unwrap());
    let now = crate::workspace::Source::File(now);
    assert!(s.read(cx, |v| v.source(0)) == Some(now) && cx.update(|cx| s.ws.read(cx).tabs[0].source) == now);

    let tab = cx.update(|cx| s.ws.read(cx).tabs[0].id);
    s.ws.update(cx, |w, cx| w.close_id(tab, cx));
    let (there, here) = cx.update(|cx| {
        let p = crate::prefs::Prefs::global(cx);
        (p.last_folder(Some(&id)), p.last_folder(None))
    });
    assert_eq!((there.as_deref(), here), (Some("/assets"), Some(right.to_string_lossy().into_owned())));
    s.close(cx);
}

impl Shown {
    fn drag(&self, cx: &mut TestAppContext, from: (&'static str, usize), to: (&'static str, usize)) {
        cx.update_window(self.window, |_, w, cx| w.drag_to(from, to, cx)).unwrap();
        cx.run_until_parked();
    }

    /// Files of another program, dropped on an element.
    fn drop_on(&self, cx: &mut TestAppContext, paths: &[PathBuf], to: (&'static str, usize)) {
        use gpui_kit::{ExternalPaths, FileDropEvent, InputEvent};
        let at = cx.update_window(self.window, |_, w, cx| {
            w.render_frame(cx);
            let position = w.find(to).bounds().center();
            let paths = ExternalPaths(paths.iter().cloned().collect());
            w.dispatch_event(FileDropEvent::Entered { position, paths }.to_platform_input(), cx);
            position
        });
        let position = at.unwrap();
        cx.run_until_parked();
        cx.update_window(self.window, |_, w, cx| {
            w.render_frame(cx);
            w.dispatch_event(FileDropEvent::Submit { position }.to_platform_input(), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn rows_are_dragged_to_the_other_pane_and_into_folders(cx: &mut TestAppContext) {
    let (left, right) = (tree("drag-left"), tree("drag-right"));
    std::fs::remove_file(right.join("notes.txt")).unwrap();
    let s = Shown::new(cx, "files-drag.ony", &left, Faults::default(), &right).await;
    s.serve(cx, &left, Faults::default());

    // On the server: assets, logs, index.html, notes.txt, robots.txt; here `..` comes first.
    // A drag takes the row it began on, not what is marked elsewhere, and the mark stays.
    s.press(cx, "home space");
    s.drag(cx, ("files-left", 3), ("files-rows", 1));
    s.idle(cx);
    assert_eq!(text(right.join("notes.txt")), "n");
    assert!(left.join("notes.txt").exists(), "a drag copies");
    s.names(cx, 0, &["assets", "logs", "index.html", "notes.txt", "robots.txt"]);
    assert_eq!(s.read(cx, |v| v.chosen(0)), ["assets"]);

    // From a marked row, all the marked ones, and into the folder under the pointer.
    s.press(cx, "home space +");
    s.answer(cx, "*.*");
    assert_eq!(s.read(cx, |v| v.chosen(0)), ["index.html", "notes.txt", "robots.txt"]);
    s.names(cx, 1, &["assets", "logs", "index.html", "notes.txt", "robots.txt"]);
    s.drag(cx, ("files-left", 2), ("files-right", 2));
    s.idle(cx);
    assert_eq!(text(right.join("logs/robots.txt")), "robots");
    assert_eq!(text(right.join("logs/index.html")), "<html>");
    assert!(!right.join("logs/assets").exists());

    // Within a pane: onto a folder copies into it, beside the rows does nothing, and neither
    // does a folder onto itself.
    s.names(cx, 1, &["assets", "logs", "index.html", "notes.txt", "robots.txt"]);
    s.drag(cx, ("files-right", 4), ("files-right", 1));
    s.idle(cx);
    assert_eq!(text(right.join("assets/notes.txt")), "n");
    s.names(cx, 1, &["assets", "logs", "index.html", "notes.txt", "robots.txt"]);
    s.drag(cx, ("files-right", 4), ("files-rows", 1));
    assert!(!s.read(cx, |v| v.busy()));
    s.drag(cx, ("files-right", 1), ("files-right", 1));
    assert!(!s.read(cx, |v| v.busy()));
    assert_eq!(s.read(cx, |v| v.report()), None);
    s.close(cx);
}

#[gpui_kit::test]
async fn files_of_another_program_are_dropped_into_a_pane(cx: &mut TestAppContext) {
    let (left, right) = (tree("drop-left"), tree("drop-right"));
    let s = Shown::new(cx, "files-drop.ony", &left, Faults::default(), &right).await;
    s.serve(cx, &left, Faults::default());
    let other = tree("drop-other");
    std::fs::write(other.join("notes.txt"), "theirs").unwrap();
    std::fs::create_dir(other.join("photos")).unwrap();
    std::fs::write(other.join("photos/one.jpg"), "1").unwrap();

    // Uploaded, a folder with what is in it; what is there already is asked about.
    s.press(cx, "ctrl-right");
    s.drop_on(cx, &[other.join("photos"), other.join("notes.txt")], ("files-rows", 0));
    assert_eq!(s.read(cx, |v| v.active_side()), 0);
    s.asked(cx, "notes.txt");
    s.press(cx, "alt-1");
    s.idle(cx);
    assert_eq!(text(left.join("photos/one.jpg")), "1");
    assert_eq!(text(left.join("notes.txt")), "theirs");
    s.names(cx, 0, &["assets", "logs", "photos", "index.html", "notes.txt", "robots.txt"]);

    // Onto `..` of this computer's pane: the folder above.
    let lone = other.join("photos/one.jpg");
    let above = right.parent().unwrap().join("one.jpg");
    let _ = std::fs::remove_file(&above);
    s.drop_on(cx, &[lone], ("files-right", 0));
    s.idle(cx);
    assert_eq!(text(above), "1");

    // A pane whose server is gone takes nothing.
    s.update(cx, |v, _, _| v.hang_up(0));
    wait_until(cx, s.window, 10, |cx| s.view.read(cx).down(0).is_some());
    s.drop_on(cx, &[other.join("robots.txt")], ("files-rows", 0));
    assert!(!s.read(cx, |v| v.busy()));
    s.close(cx);
}

/// The Samba of scripts/smb-test-server.sh, when it runs: where it is, and the account.
fn samba() -> Option<ony_smb::Config> {
    let (Ok(addr), Ok(user), Ok(file)) = (
        std::env::var("ONY_TEST_SMB"),
        std::env::var("ONY_TEST_SMB_USER"),
        std::env::var("ONY_TEST_SMB_PASSWORD_FILE"),
    ) else {
        eprintln!("skipped: ONY_TEST_SMB is not set (see scripts/smb-test-server.sh)");
        return None;
    };
    let (host, port) = addr.rsplit_once(':')?;
    Some(ony_smb::Config {
        host: host.into(),
        port: port.parse().ok()?,
        username: user,
        password: std::fs::read_to_string(file).ok()?.trim().to_owned(),
        ..Default::default()
    })
}

/// An SMB connection of the file in a tab of its own: the tab, and the folder made for the
/// test in the share `enc`, which holds `from-smb.txt`. With `password`, the file has it.
async fn smb_tab(
    cx: &mut TestAppContext,
    file: &str,
    config: &ony_smb::Config,
    with_password: bool,
) -> (Shown, std::sync::Arc<ony_smb::Smb>, String) {
    use ony_sftp::{Place, PlacePath, WriteMode};
    let smb = std::sync::Arc::new(ony_smb::Smb::connect(config).expect("Samba"));
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let folder = format!("app-{}-{nonce}", file.trim_end_matches(".ony"));
    smb.make_folder(&PlacePath::new(&format!("/enc/{folder}"))).unwrap();
    let mut w = smb.write(&PlacePath::new(&format!("/enc/{folder}/from-smb.txt")), WriteMode::New, None).unwrap();
    w.write(b"on the share").unwrap();
    w.finish(true).unwrap();

    setup(cx);
    cx.update(|cx| cx.global_mut::<Prefs>().remove(LAST_FOLDERS));
    let (path, id) = file_with_connection(file);
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let config = config.clone();
    let folder_attr = folder.clone();
    cx.update_window(window, |_, window, cx| {
        ws.update(cx, |w, cx| {
            let c = w.doc.as_ref().unwrap().cons();
            let node = c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap();
            let sealed = w.doc.as_ref().unwrap().encrypt_secret(&config.password).unwrap();
            w.change(
                |c| {
                    let n = c.get_mut(node).unwrap();
                    for (k, v) in [
                        ("Protocol", "SMB"),
                        ("Hostname", config.host.as_str()),
                        ("Port", &config.port.to_string()),
                        ("Username", config.username.as_str()),
                        ("Password", if with_password { sealed.as_str() } else { "" }),
                        (ony_core::model::SMB_SHARE_ATTRIBUTE, "enc"),
                        (ony_core::model::SMB_FOLDER_ATTRIBUTE, folder_attr.as_str()),
                    ] {
                        n.set_attr(k, v);
                    }
                },
                cx,
            );
            w.open(node, false, window, cx);
        })
    })
    .unwrap();
    let (view, name) = cx.update(|cx| {
        let tab = ws.read(cx).tabs.last().unwrap();
        match &tab.body {
            Body::Files(v) => (v.clone(), tab.name.clone()),
            _ => panic!("SMB opens the file manager"),
        }
    });
    assert_eq!(name, "Box", "no terminal to tell it from");
    (Shown { window, ws, view }, smb, folder)
}

#[gpui_kit::test]
async fn an_smb_connection_opens_its_share_and_copies_to_and_from_this_computer(cx: &mut TestAppContext) {
    use ony_sftp::{Place, PlacePath};
    let Some(config) = samba() else { return };
    let here = tree("smb-here");
    let (s, smb, folder) = smb_tab(cx, "files-smb.ony", &config, true).await;
    let here_text = here.to_string_lossy().into_owned();
    s.update(cx, |v, window, cx| v.show_folder(1, &here_text, window, cx));
    wait_until(cx, s.window, 20, |cx| s.view.read(cx).names(0).is_some() || s.view.read(cx).down(0).is_some());
    assert_eq!(s.read(cx, |v| (v.down(0), v.note(0))), (None, None));
    s.names(cx, 0, &["from-smb.txt"]);
    assert_eq!(s.read(cx, |v| v.folder(0)), format!("/enc/{folder}"));

    // To this computer.
    s.press(cx, "+");
    s.answer(cx, "*.*");
    s.press(cx, "f5");
    s.accept(cx);
    s.idle_for(cx, 30);
    assert_eq!(text(here.join("from-smb.txt")), "on the share");

    // From it, folders and all; what came from the share is not sent back.
    std::fs::remove_file(here.join("from-smb.txt")).unwrap();
    s.press(cx, "ctrl-right escape ctrl-r");
    s.names(cx, 1, &["assets", "logs", "index.html", "notes.txt", "robots.txt"]);
    s.press(cx, "+");
    s.answer(cx, "*");
    s.press(cx, "f5");
    s.accept(cx);
    s.idle_for(cx, 30);
    assert_eq!(s.read(cx, |v| v.report()), None);
    let on = |rest: &str| PlacePath::new(&format!("/enc/{folder}/{rest}"));
    let size = |rest: &str| smb.stat(&on(rest), false).map(|e| e.size);
    assert_eq!(size("index.html").ok(), Some(6));
    assert_eq!(size("assets/logo.svg").ok(), Some(5));

    // Up from the share is the list of the server's shares.
    s.update(cx, |v, window, cx| v.show_folder(0, "/", window, cx));
    wait_until(cx, s.window, 10, |cx| {
        s.view
            .read(cx)
            .names(0)
            .is_some_and(|n| ["enc", "signed", "hostile"].iter().all(|x| n.contains(&x.to_string())))
    });

    let job = ony_sftp::Job::delete(smb.clone(), vec![PlacePath::new(&format!("/enc/{folder}"))]);
    let (tx, done) = std::sync::mpsc::channel();
    let transfers = ony_sftp::Transfers::new(move |_, e| {
        if let ony_sftp::Event::Done(_) = e {
            let _ = tx.send(());
        }
    });
    transfers.add(job);
    done.recv_timeout(Duration::from_secs(30)).unwrap();
    s.close(cx);
}

#[gpui_kit::test]
async fn an_smb_password_the_file_lacks_is_asked_for_in_the_tab(cx: &mut TestAppContext) {
    let Some(config) = samba() else { return };
    let (s, smb, folder) = smb_tab(cx, "files-smb-ask.ony", &config, false).await;
    wait_until(cx, s.window, 10, |cx| s.ws.read(cx).pending.first().is_some_and(|p| p.ask.pane.is_some()));
    let prompt = cx.update(|cx| s.ws.read(cx).pending[0].ask.prompt.clone());
    assert!(prompt.contains(&config.username) && prompt.contains(&config.host), "{prompt}");
    // Meanwhile the pane is under glass, saying what it waits for, and its keys wait too.
    let waiting = |cx: &mut TestAppContext| {
        cx.update_window(s.window, |_, w, cx| {
            w.render_frame(cx);
            w.try_find(("files-waiting", 0usize)).is_some()
        })
        .unwrap()
    };
    assert!(waiting(cx), "the glass over the pane");
    assert_eq!(s.read(cx, |v| v.waiting(0)), Some(ony_i18n::tf("Ony.Files.Connecting", &["Box"])));
    // Straight to the pane: the keyboard is in the question meanwhile.
    s.update(cx, |v, window, cx| {
        let _ = v.key(&gpui_kit::Keystroke::parse("x").unwrap(), window, cx);
    });
    assert_eq!(s.read(cx, |v| v.typed_so_far(0)), "", "no name to jump to in a list on its way out");
    let password = config.password.clone();
    cx.update_window(s.window, |_, window, cx| {
        s.ws.update(cx, |w, cx| {
            w.answer.update(cx, |a, cx| a.set_value(password.clone(), window, cx));
            w.reply(true, window, cx);
        })
    })
    .unwrap();
    s.names(cx, 0, &["from-smb.txt"]);
    assert!(!waiting(cx) && s.read(cx, |v| v.waiting(0)).is_none(), "the glass goes with the wait");

    use ony_sftp::Place;
    let _ = smb.remove_file(&ony_sftp::PlacePath::new(&format!("/enc/{folder}/from-smb.txt")));
    let _ = smb.remove_folder(&ony_sftp::PlacePath::new(&format!("/enc/{folder}")));
    s.close(cx);
}

/// The editor's List shares: signed in as the connection says, it lists the server's shares,
/// and one picked fills the Share field. Without a password, or with a wrong one, it says
/// what to change.
#[gpui_kit::test]
async fn the_editor_lists_an_smb_servers_shares_and_one_picked_is_the_share(cx: &mut TestAppContext) {
    use ony_core::model::SMB_SHARE_ATTRIBUTE;
    let Some(config) = samba() else { return };
    setup(cx);
    let (path, id) = file_with_connection("smb-shares.ony");
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    let node = cx.update(|cx| {
        let c = ws.read(cx).doc.as_ref().unwrap().cons();
        c.all_nodes().into_iter().find(|&n| c.get(n).is_some_and(|x| x.id() == id)).unwrap()
    });
    let set = |cx: &mut TestAppContext, password: Option<&str>| {
        let config = config.clone();
        let password = password.map(str::to_owned);
        cx.update(|cx| {
            ws.update(cx, |w, cx| {
                let sealed = password.map(|p| w.doc.as_ref().unwrap().encrypt_secret(&p).unwrap()).unwrap_or_default();
                w.change(
                    |c| {
                        let n = c.get_mut(node).unwrap();
                        for (k, v) in [
                            ("Protocol", "SMB".to_owned()),
                            ("Hostname", config.host.clone()),
                            ("Port", config.port.to_string()),
                            ("Username", config.username.clone()),
                            ("Password", sealed),
                        ] {
                            n.set_attr(k, v);
                        }
                    },
                    cx,
                );
            })
        });
    };
    let list = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.edit_named("Box", window, cx))).unwrap();
        let editor = cx.update(|cx| ws.read(cx).editor.as_ref().and_then(|e| e.upgrade()).expect("the editor"));
        cx.update_window(window, |_, window, cx| editor.update(cx, |e, cx| e.list_shares(window, cx))).unwrap();
        let mut found = None;
        wait_until(cx, window, 20, |cx| {
            found = editor.read(cx).shares_found();
            found.is_some()
        });
        (editor, found.unwrap())
    };

    set(cx, None);
    let (_, found) = list(cx);
    assert_eq!(found, Err(ony_i18n::t("Ony.Editor.Smb.NeedsPassword").to_owned()));

    set(cx, Some("not the password"));
    let (_, found) = list(cx);
    assert_eq!(found, Err(ony_i18n::t("Ony.Files.Smb.SignIn").to_owned()));

    set(cx, Some(&config.password));
    let (editor, found) = list(cx);
    let mut names = found.expect("the shares");
    names.sort();
    assert_eq!(names, ["drop", "enc", "hostile", "public", "signed"]);
    cx.update_window(window, |_, window, cx| editor.update(cx, |e, cx| e.pick_share("enc", window, cx))).unwrap();
    cx.update(|cx| {
        let c = ws.read(cx).doc.as_ref().unwrap().cons();
        assert_eq!(c.smb_share(node), "enc");
        assert_eq!(c.get(node).unwrap().attr(SMB_SHARE_ATTRIBUTE), Some("enc"));
    });
}

/// A folder that takes a while to list: its pane is under dark glass meanwhile, with a spinner
/// and what it reads, and its keys wait, Escape aside; the glass goes when the folder is there.
#[gpui_kit::test]
async fn a_pane_reading_a_folder_is_under_glass_until_it_is_read(cx: &mut TestAppContext) {
    let (left, right) = (tree("glass-left"), tree("glass-right"));
    let slow = Faults { list_delay: Some(Duration::from_millis(700)), ..Faults::default() };
    let s = Shown::new(cx, "files-glass.ony", &left, slow, &right).await;
    let glass = |cx: &mut TestAppContext| {
        cx.update_window(s.window, |_, w, cx| {
            w.render_frame(cx);
            w.try_find(("files-waiting", 0usize)).is_some()
        })
        .unwrap()
    };
    assert!(!glass(cx) && s.read(cx, |v| v.waiting(0)).is_none(), "a pane that shows its folder");

    s.press(cx, "a enter");
    assert!(glass(cx), "the glass while assets is read");
    assert!(s.read(cx, |v| v.waiting(0)).is_some_and(|w| w.starts_with("Reading")));
    // `l` would go to logs in the list under the glass.
    s.update(cx, |v, window, cx| {
        let _ = v.key(&gpui_kit::Keystroke::parse("l").unwrap(), window, cx);
    });
    assert_eq!(s.read(cx, |v| v.typed_so_far(0)), "", "keys wait");

    s.names(cx, 0, &["deep", "logo.svg"]);
    assert!(!glass(cx) && s.read(cx, |v| v.waiting(0)).is_none(), "the glass goes with the reading");
    s.close(cx);
}
