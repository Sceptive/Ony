// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A terminal tab's nested tabs and splits, in the window (docs/ONY_TERMINAL_SPLIT_PLAN.md).
//! The local shell is `cat` here, after a line of its own: what is typed comes back only in
//! the pane that has the keyboard, and nothing connects anywhere.

use std::time::Duration;

use gpui_kit::test::{TestAppContextExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use ony_term::layout::{Rect, Side};

use crate::terminal_deck::{Deck, MAX_PANES};
use crate::ui_tests::{file_with_connection, open, setup};
use crate::workspace::{Body, Workspace};

const AREA: Rect = Rect { x: 0., y: 0., w: 1200., h: 800. };

/// A window with a local shell tab that runs `cat`, and the tab's id.
async fn shell(cx: &mut TestAppContext, name: &str) -> (AnyWindowHandle, Entity<Workspace>, u64) {
    setup(cx);
    crate::workspace::TEST_SHELL.with(|s| {
        *s.borrow_mut() = Some(ony_term::Command {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "echo ready; exec cat".into()],
            ..Default::default()
        })
    });
    let (path, _) = file_with_connection(name);
    let (window, ws) = open(cx, &path);
    cx.wait_for(window, Duration::from_secs(2), |_, cx| ws.read(cx).doc.is_some()).await;
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open_shell(window, cx))).unwrap();
    cx.run_until_parked();
    let tab = cx.update(|cx| ws.read(cx).active.expect("the shell's tab"));
    (window, ws, tab)
}

fn with_deck<R>(cx: &mut TestAppContext, ws: &Entity<Workspace>, tab: u64, f: impl FnOnce(&Deck) -> R) -> R {
    cx.update(|cx| match ws.read(cx).tabs.iter().find(|t| t.id == tab).map(|t| &t.body) {
        Some(Body::Terminal(deck)) => f(deck),
        _ => panic!("a terminal tab"),
    })
}

/// As `with_deck`, inside a wait.
fn with_deck_in<R>(cx: &gpui_kit::App, ws: &Entity<Workspace>, tab: u64, f: impl FnOnce(&Deck) -> R) -> R {
    match ws.read(cx).tabs.iter().find(|t| t.id == tab).map(|t| &t.body) {
        Some(Body::Terminal(deck)) => f(deck),
        _ => panic!("a terminal tab"),
    }
}

fn split(cx: &mut TestAppContext, window: AnyWindowHandle, ws: &Entity<Workspace>, side: Side) {
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.split_active(side, window, cx))).unwrap();
    cx.run_until_parked();
}

/// What the pane's screen shows.
fn screen(cx: &mut TestAppContext, ws: &Entity<Workspace>, tab: u64, pane: u64) -> String {
    let view = with_deck(cx, ws, tab, |d| d.pane(pane).unwrap().view.clone());
    cx.update(|cx| view.read(cx).screen().map(|s| s.text()).unwrap_or_default())
}

async fn wait_screen(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    ws: &Entity<Workspace>,
    tab: u64,
    pane: u64,
    text: &str,
) {
    let view = with_deck(cx, ws, tab, |d| d.pane(pane).unwrap().view.clone());
    let text = text.to_owned();
    cx.wait_for(window, Duration::from_secs(5), move |_, cx| {
        view.read(cx).screen().is_some_and(|s| s.text().contains(&text))
    })
    .await;
}

#[gpui_kit::test]
async fn each_split_puts_the_new_pane_on_its_side_and_keys_go_to_the_focused_one(cx: &mut TestAppContext) {
    let (window, ws, tab) = shell(cx, "deck-split.ony").await;
    let first = with_deck(cx, &ws, tab, |d| d.focused().id);

    for side in Side::ALL {
        split(cx, window, &ws, side);
        let (focused, rects) = with_deck(cx, &ws, tab, |d| (d.focused().id, d.shown().layout.rects(AREA)));
        assert_ne!(focused, first, "{side:?}: the new pane has the keyboard");
        let at = |id| rects.iter().find(|(p, _)| *p == id).unwrap().1;
        let (new, old) = (at(focused), at(first));
        let beside = match side {
            Side::Left => new.x + new.w <= old.x + 0.5,
            Side::Right => new.x >= old.x + old.w - 0.5,
            Side::Up => new.y + new.h <= old.y + 0.5,
            Side::Down => new.y >= old.y + old.h - 0.5,
        };
        assert!(beside, "{side:?}: {new:?} beside {old:?}");
        // Back to one pane, for the next side: Close Pane gives the space back.
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.close_focused(tab, window, cx))).unwrap();
        cx.run_until_parked();
        let (panes, layout) = with_deck(cx, &ws, tab, |d| (d.panes.len(), d.shown().layout.clone()));
        assert_eq!((panes, layout), (1, ony_term::layout::Layout::Pane(first)), "{side:?}");
    }

    // Keys reach the pane with the keyboard, and only it.
    split(cx, window, &ws, Side::Right);
    let second = with_deck(cx, &ws, tab, |d| d.focused().id);
    wait_screen(cx, window, &ws, tab, second, "ready").await;
    // Typed as keys, so it goes where the window's keyboard is.
    let press = |cx: &mut TestAppContext, keys: &[&str]| {
        cx.update_window(window, |_, w, cx| {
            for k in keys {
                w.press(k, cx);
            }
        })
        .unwrap();
        cx.run_until_parked();
    };
    press(cx, &["x", "y", "z", "enter"]);
    wait_screen(cx, window, &ws, tab, second, "xyz").await;
    assert!(!screen(cx, &ws, tab, first).contains("xyz"));

    // The keyboard moves left, to the first; nothing is to its left, so the key is the
    // terminal's then.
    let moved = cx
        .update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.focus_toward(Side::Left, window, cx)))
        .unwrap();
    assert!(moved);
    assert_eq!(with_deck(cx, &ws, tab, |d| d.focused().id), first);
    let none = cx
        .update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.focus_toward(Side::Left, window, cx)))
        .unwrap();
    assert!(!none);
    press(cx, &["q", "w", "e", "enter"]);
    wait_screen(cx, window, &ws, tab, first, "qwe").await;
    assert!(!screen(cx, &ws, tab, second).contains("qwe"));

    // The Close Tab shortcut closes a pane at a time, then the tab with its last one.
    for left in [1, 0] {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.close_focused(tab, window, cx))).unwrap();
        cx.run_until_parked();
        let there = cx.update(|cx| ws.read(cx).tabs.iter().any(|t| t.id == tab));
        assert_eq!(there, left > 0);
    }

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn new_tab_nests_a_tab_whose_bar_shows_from_two(cx: &mut TestAppContext) {
    let (window, ws, tab) = shell(cx, "deck-nested.ony").await;
    let bar = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, w, cx| {
            w.render_frame(cx);
            w.try_find(("nested-close", 1usize)).is_some()
        })
        .unwrap()
    };
    assert!(!bar(cx), "one nested tab: no bar");

    let new_tab = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.new_nested_tab(window, cx))).unwrap();
        cx.run_until_parked();
    };
    new_tab(cx);
    assert!(bar(cx), "two: the bar");
    assert_eq!(with_deck(cx, &ws, tab, |d| (d.nested.len(), d.shown)), (2, 1), "the new one shown");

    // Next and previous go round.
    for (back, shown) in [(false, 0), (false, 1), (true, 0)] {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.cycle_nested(back, window, cx))).unwrap();
        assert_eq!(with_deck(cx, &ws, tab, |d| d.shown), shown);
    }

    // Splits are each nested tab's own.
    split(cx, window, &ws, Side::Down);
    assert_eq!(
        with_deck(cx, &ws, tab, |d| (d.nested[0].layout.panes().len(), d.nested[1].layout.panes().len())),
        (2, 1)
    );

    // Closing the second nested tab's only pane closes it; the bar goes with the last but one.
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.close_nested(tab, 1, window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!(with_deck(cx, &ws, tab, |d| (d.nested.len(), d.shown, d.panes.len())), (1, 0, 2));
    assert!(!bar(cx));

    // No more than the most panes, however often it is asked for.
    for _ in 0..MAX_PANES + 4 {
        new_tab(cx);
    }
    assert_eq!(with_deck(cx, &ws, tab, |d| d.panes.len()), MAX_PANES);

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn a_question_goes_to_its_pane_and_cancel_ends_only_that_pane(cx: &mut TestAppContext) {
    let (window, ws, tab) = shell(cx, "deck-ask.ony").await;
    let first = with_deck(cx, &ws, tab, |d| d.focused().id);
    split(cx, window, &ws, Side::Right);
    let second = with_deck(cx, &ws, tab, |d| d.focused().id);

    // The first pane's ssh asks while the second has the keyboard: the first is shown with it.
    let (reply, answered) = std::sync::mpsc::channel();
    let ask =
        crate::connect::Ask { prompt: "Password:".into(), reply, visible: false, pane: Some((first, "Shell".into())) };
    cx.update(|cx| ws.read(cx).asks.unbounded_send((ask, tab)).unwrap());
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| ws.read(cx).pending.len()), 1);
    assert_eq!(with_deck(cx, &ws, tab, |d| d.focused().id), first, "the pane that asks");

    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.reply(false, window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!(answered.try_recv(), Ok(None), "refused");
    let panes = with_deck(cx, &ws, tab, |d| d.panes.iter().map(|p| p.id).collect::<Vec<_>>());
    assert_eq!(panes, vec![second], "only the pane that asked ends");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

/// What a new pane runs from now on in this test thread.
fn panes_run(script: &str) {
    crate::workspace::TEST_SHELL.with(|s| {
        *s.borrow_mut() = Some(ony_term::Command {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            ..Default::default()
        })
    });
}

#[gpui_kit::test]
async fn a_split_pane_that_exits_closes_and_one_that_fails_stays_to_reconnect(cx: &mut TestAppContext) {
    let (window, ws, tab) = shell(cx, "deck-reconnect.ony").await;
    let first = with_deck(cx, &ws, tab, |d| d.focused().id);

    // Ended by itself (cat at the end of its input, status 0): the pane goes, no question.
    split(cx, window, &ws, Side::Right);
    let done = with_deck(cx, &ws, tab, |d| d.focused().id);
    wait_screen(cx, window, &ws, tab, done, "ready").await;
    let view = with_deck(cx, &ws, tab, |d| d.pane(done).unwrap().view.clone());
    view.read_with(cx, |v, _| v.type_text("\u{4}"));
    cx.wait_for(window, Duration::from_secs(5), |_, cx| with_deck_in(cx, &ws, tab, |d| d.pane(done).is_none())).await;
    assert_eq!(with_deck(cx, &ws, tab, |d| d.shown().layout.panes()), vec![first]);

    // Failed (status 3, as ssh that cannot connect): it stays, and Reconnect starts it alone.
    panes_run("echo ready; read line; exit 3");
    split(cx, window, &ws, Side::Down);
    let second = with_deck(cx, &ws, tab, |d| d.focused().id);
    wait_screen(cx, window, &ws, tab, second, "ready").await;
    let views = |cx: &mut TestAppContext| {
        with_deck(cx, &ws, tab, |d| (d.pane(first).unwrap().view.clone(), d.pane(second).unwrap().view.clone()))
    };
    let (first_view, second_view) = views(cx);
    second_view.read_with(cx, |v, _| v.type_text("\r"));
    cx.wait_for(window, Duration::from_secs(5), |_, cx| second_view.read(cx).exited()).await;
    cx.run_until_parked();
    assert!(cx.update(|cx| ws.read(cx).tab_ended(tab, cx)), "the pane with the keyboard ended");
    assert_eq!(with_deck(cx, &ws, tab, |d| d.shown().layout.panes()), vec![first, second], "and stays");

    panes_run("echo ready; exec cat");
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.reconnect(tab, window, cx))).unwrap();
    cx.run_until_parked();
    let (first_after, second_after) = views(cx);
    assert!(first_after == first_view, "the running one is left alone");
    assert!(second_after != second_view, "the ended one is a new terminal, in its place");
    assert_eq!(with_deck(cx, &ws, tab, |d| d.shown().layout.panes()), vec![first, second]);
    wait_screen(cx, window, &ws, tab, second, "ready").await;

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn a_saved_layout_comes_back_and_older_preferences_give_one_pane(cx: &mut TestAppContext) {
    let (window, ws, tab) = shell(cx, "deck-restore.ony").await;
    let saved = crate::prefs::SavedLayout { tabs: vec!["r0.300(p,c0.500(p,p))".into(), "p".into()], shown: 1 };
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.apply_layout(tab, &saved, window, cx))).unwrap();
    cx.run_until_parked();
    let (panes, nested, shown, again) =
        with_deck(cx, &ws, tab, |d| (d.panes.len(), d.nested.len(), d.shown, d.saved()));
    assert_eq!((panes, nested, shown), (4, 2, 1));
    assert_eq!(again, Some(saved.clone()), "saved again as it came");

    // A layout this release cannot read, or one of too many panes, leaves a new tab one
    // terminal.
    let too_many = format!("r0.500({},p)", "c0.500(p,".repeat(MAX_PANES) + "p" + &")".repeat(MAX_PANES));
    for tabs in [vec!["z0.500(p,p)".to_owned()], vec![too_many]] {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open_shell(window, cx))).unwrap();
        cx.run_until_parked();
        let other = cx.update(|cx| ws.read(cx).active.unwrap());
        let bad = crate::prefs::SavedLayout { tabs, shown: 0 };
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.apply_layout(other, &bad, window, cx)))
            .unwrap();
        assert_eq!(with_deck(cx, &ws, other, |d| (d.panes.len(), d.nested.len())), (1, 1));
    }

    // The preferences: an item without a layout, as releases before it wrote, reads as one
    // pane; one with a layout reads in a release that knows nothing of it.
    let old = r#"{"nodeID":"n1","sftp":false,"panel":"General"}"#;
    let item: crate::prefs::SavedItem = serde_json::from_str(old).unwrap();
    assert_eq!(item.layout, None);
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct Before {
        #[serde(rename = "nodeID")]
        node_id: String,
        sftp: bool,
        panel: String,
    }
    let new = serde_json::to_string(&crate::prefs::SavedItem { layout: Some(saved), ..item }).unwrap();
    assert!(new.contains("\"layout\""), "{new}");
    let read: Before = serde_json::from_str(&new).expect("an older release reads it");
    assert_eq!(read.node_id, "n1");

    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}
