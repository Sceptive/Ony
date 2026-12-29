// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Git sync in the window: a file in a clone of a bare repository, and Alice's clone beside
//! it pushing changes the window then pulls. Nothing goes over the network. Skipped where
//! git is not installed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use ony_core::{Document, Opened};
use ony_git::Git;

use crate::git_sync::SyncState;
use crate::prefs::Prefs;
use crate::ui_tests::{open, profile, setup, wait_until, PASSWORD};
use crate::workspace::Workspace;

const FILE: &str = "team.ony";

struct Team {
    git: Git,
    alice: PathBuf,
    remote: PathBuf,
    /// The file the window opens, in its own clone.
    mine: PathBuf,
}

fn run(git: &Git, dir: &Path, args: &[&str]) -> String {
    let out = git.command().args(args).current_dir(dir).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn configure(git: &Git, dir: &Path, who: &str) {
    run(git, dir, &["config", "user.name", who]);
    run(git, dir, &["config", "user.email", &format!("{}@example.test", who.to_lowercase())]);
    run(git, dir, &["config", "commit.gpgsign", "false"]);
}

/// A remote holding the file with one connection, Alice's clone, and the window's clone,
/// whose file's password is in the tests' store. None of the person's own Git configuration
/// applies.
fn team(name: &str) -> Option<Team> {
    let empty = profile().join("empty-gitconfig");
    std::fs::write(&empty, "").unwrap();
    let git = Git::find()?.with_env("GIT_CONFIG_GLOBAL", &empty.to_string_lossy()).with_env("GIT_CONFIG_NOSYSTEM", "1");
    crate::git_sync::use_git_for_tests(git.clone());
    let root = profile().join(format!("git-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let root = ony_git::real_path(&root).unwrap();
    let (remote, alice, mine_dir) = (root.join("remote.git"), root.join("alice"), root.join("mine"));
    run(&git, &root, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    run(&git, &root, &["init", "-q", "-b", "main", "alice"]);
    configure(&git, &alice, "Alice");
    let mut doc = Document::new_empty_with(PASSWORD).expect("a strong password");
    add(&mut doc, "Box");
    std::fs::write(alice.join(FILE), doc.save().unwrap()).unwrap();
    run(&git, &alice, &["add", FILE]);
    run(&git, &alice, &["commit", "-q", "-m", "first"]);
    run(&git, &alice, &["remote", "add", "origin", &remote.to_string_lossy()]);
    run(&git, &alice, &["push", "-q", "-u", "origin", "main"]);
    run(&git, &root, &["clone", "-q", &remote.to_string_lossy(), "mine"]);
    configure(&git, &mine_dir, "Me");
    let mine = mine_dir.join(FILE);
    ony_platform::secrets::set_master_password(&mine, PASSWORD).expect("kept");
    Some(Team { git, alice, remote, mine })
}

fn add(doc: &mut Document, name: &str) {
    let cons = doc.cons_mut().expect("editable");
    let mut attributes = std::collections::BTreeMap::new();
    attributes.insert("Protocol".to_owned(), "SSH2".to_owned());
    let id = format!("00000000-0000-4000-8000-{:012x}", name.bytes().fold(0u64, |h, b| h * 31 + b as u64) % (1 << 48));
    let n = cons.insert(ony_core::model::Node::new(id, name, false, attributes));
    assert!(cons.place(n, None, None));
}

fn names_in(path: &Path) -> Vec<String> {
    let data = std::fs::read(path).unwrap();
    let Ok(Opened::Ready(doc)) = Document::open(&data, Some(PASSWORD)) else { panic!("opens") };
    let c = doc.cons();
    c.all_nodes().into_iter().filter_map(|n| Some(c.get(n)?.name().to_owned())).collect()
}

/// Alice adds a connection and pushes.
fn alice_adds(team: &Team, name: &str) {
    run(&team.git, &team.alice, &["pull", "-q"]);
    let data = std::fs::read(team.alice.join(FILE)).unwrap();
    let Ok(Opened::Ready(mut doc)) = Document::open(&data, Some(PASSWORD)) else { panic!("opens") };
    add(&mut doc, name);
    std::fs::write(team.alice.join(FILE), doc.save().unwrap()).unwrap();
    run(&team.git, &team.alice, &["commit", "-q", "-am", &format!("Alice adds {name}")]);
    run(&team.git, &team.alice, &["push", "-q"]);
}

fn names_open(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Vec<String> {
    cx.update(|cx| {
        let c = ws.read(cx).doc.as_ref().expect("open").cons();
        c.all_nodes().into_iter().filter_map(|n| Some(c.get(n)?.name().to_owned())).collect()
    })
}

fn state(cx: &mut TestAppContext, ws: &Entity<Workspace>) -> Option<SyncState> {
    cx.update(|cx| ws.read(cx).git.as_ref().map(|g| g.state.clone()))
}

fn opened(cx: &mut TestAppContext, team: &Team) -> (AnyWindowHandle, Entity<Workspace>) {
    let (window, ws) = open(cx, &team.mine);
    wait_until(cx, window, 20, |cx| ws.read(cx).doc.is_some() && ws.read(cx).git.is_some());
    (window, ws)
}

fn sync(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.sync_now(window, cx))).unwrap();
}

fn wait_done(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>) {
    let ws2 = ws.clone();
    wait_until(cx, window, 30, move |cx| {
        matches!(ws2.read(cx).git.as_ref().map(|g| &g.state), Some(SyncState::Done(_) | SyncState::Failed(_)))
    });
    let s = state(cx, ws);
    assert!(matches!(s, Some(SyncState::Done(_))), "synced: {s:?}");
}

fn add_here(cx: &mut TestAppContext, ws: &Entity<Workspace>, name: &str) {
    let name = name.to_owned();
    ws.update(cx, |w, cx| {
        w.change(
            |c| {
                let id = "11111111-0000-4000-8000-000000000001".to_owned();
                let n = c.insert(ony_core::model::Node::new(id, &name, false, Default::default()));
                assert!(c.place(n, None, None));
            },
            cx,
        )
    });
}

/// A file in a working copy has Sync: what Alice pushed comes into the open window, which
/// keeps its tabs and folders, and what is changed here goes to the remote, committed alone.
#[gpui_kit::test]
async fn a_file_in_a_git_working_copy_syncs_both_ways(cx: &mut TestAppContext) {
    setup(cx);
    let Some(team) = team("both") else {
        eprintln!("git is not installed: skipped");
        return;
    };
    let (window, ws) = opened(cx, &team);
    let tip = cx.update(|cx| ws.read(cx).git_status_text(cx)).expect("a Sync button");
    assert!(tip.contains("origin/main"), "{tip}");
    let shown = cx
        .update_window(window, |_, w, cx| {
            w.render_frame(cx);
            w.try_find("git-sync").is_some()
        })
        .unwrap();
    assert!(shown, "the Sync button is in the toolbar");

    alice_adds(&team, "from-alice");
    sync(cx, window, &ws);
    wait_done(cx, window, &ws);
    assert!(names_open(cx, &ws).contains(&"from-alice".to_owned()), "the window read the file again");

    add_here(cx, &ws, "from-me");
    sync(cx, window, &ws);
    wait_done(cx, window, &ws);
    assert!(!cx.update(|cx| ws.read(cx).dirty), "saved before the commit");
    let subject = run(&team.git, &team.remote, &["log", "-1", "--format=%s %an", "main"]);
    assert!(subject.starts_with("Ony: team.ony from ") && subject.trim().ends_with(" Me"), "{subject}");
    run(&team.git, &team.alice, &["pull", "-q"]);
    assert!(names_in(&team.alice.join(FILE)).contains(&"from-me".to_owned()));
}

/// Changed here and on the remote: the window asks, and Keep mine sends this file, Alice's
/// staying in the history.
#[gpui_kit::test]
async fn changed_on_both_sides_asks_and_keeps_mine(cx: &mut TestAppContext) {
    setup(cx);
    let Some(team) = team("keep") else { return };
    let (window, ws) = opened(cx, &team);
    alice_adds(&team, "from-alice");
    add_here(cx, &ws, "from-me");
    sync(cx, window, &ws);
    let ws2 = ws.clone();
    wait_until(cx, window, 30, move |cx| ws2.read(cx).git.as_ref().is_some_and(|g| g.state == SyncState::Conflict));
    cx.update_window(window, |_, w, cx| {
        assert!(w.has_active_dialog(cx), "the question");
        w.click(("choice", 2usize), cx);
    })
    .unwrap();
    wait_done(cx, window, &ws);
    run(&team.git, &team.alice, &["pull", "-q"]);
    let names = names_in(&team.alice.join(FILE));
    assert!(names.contains(&"from-me".to_owned()) && !names.contains(&"from-alice".to_owned()), "{names:?}");
    let history = run(&team.git, &team.remote, &["log", "--format=%s", "main"]);
    assert!(history.contains("Alice adds from-alice"), "{history}");
}

/// Take theirs: the window reads the remote's file, and this one's change is gone from it.
#[gpui_kit::test]
async fn changed_on_both_sides_takes_theirs(cx: &mut TestAppContext) {
    setup(cx);
    let Some(team) = team("theirs") else { return };
    let (window, ws) = opened(cx, &team);
    alice_adds(&team, "from-alice");
    add_here(cx, &ws, "from-me");
    sync(cx, window, &ws);
    let ws2 = ws.clone();
    wait_until(cx, window, 30, move |cx| ws2.read(cx).git.as_ref().is_some_and(|g| g.state == SyncState::Conflict));
    cx.update_window(window, |_, w, cx| w.click(("choice", 1usize), cx)).unwrap();
    wait_done(cx, window, &ws);
    let names = names_open(cx, &ws);
    assert!(names.contains(&"from-alice".to_owned()) && !names.contains(&"from-me".to_owned()), "{names:?}");
}

/// Every 5 minutes, as the menu sets it for this file: the computer's choice, kept in the
/// preferences, and the timer syncs by itself.
#[gpui_kit::test]
async fn sync_every_few_minutes_pulls_by_itself(cx: &mut TestAppContext) {
    setup(cx);
    let Some(team) = team("timer") else { return };
    let (window, ws) = opened(cx, &team);
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.set_git_sync_minutes(5, window, cx))).unwrap();
    assert_eq!(cx.update(|cx| Prefs::global(cx).git_sync_minutes(&team.mine)), 5);
    alice_adds(&team, "from-alice");
    cx.executor().advance_clock(Duration::from_secs(5 * 60 + 1));
    let ws2 = ws.clone();
    wait_until(cx, window, 30, move |cx| {
        ws2.read(cx).doc.as_ref().is_some_and(|d| {
            let c = d.cons();
            c.all_nodes().into_iter().any(|n| c.get(n).is_some_and(|x| x.name() == "from-alice"))
        })
    });
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.set_git_sync_minutes(0, window, cx))).unwrap();
    assert_eq!(cx.update(|cx| Prefs::global(cx).git_sync_minutes(&team.mine)), 0, "back to by hand");
}
