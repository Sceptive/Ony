// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The application: its menus and shortcuts, the windows (one per connection file), opening
//! and creating files, and quitting. mRemoteNXT's `MRemoteApp.swift` and
//! `WindowManagement.swift`.

use std::path::{Path, PathBuf};

use futures::StreamExt as _;
use gpui_kit::*;

use crate::dialogs::{self, Choice, Style};
use crate::prefs::{Prefs, SavedFrame};
use crate::startup::{self, Startup};
use crate::strings::{t, tf};
use crate::workspace::Workspace;

actions!(
    ony,
    [
        NewWindow,
        NewFile,
        OpenFile,
        CloseTab,
        CloseWindow,
        Save,
        SaveAs,
        SaveTabAsConnection,
        ShowSettings,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        NextTab,
        PreviousTab,
        ToggleTabBars,
        ToggleSoundMute,
        ChangeMasterPassword,
        ChangeEncryption,
        LockFile,
        ImportSshConfig,
        Quit,
        EditSelected,
        DeleteSelected,
        Copy,
        Paste,
        About,
        CheckForUpdates,
        SendCtrlAltDel,
        ToggleVncScale,
        ToggleVncViewOnly,
        NewTerminalTab,
        SplitLeft,
        SplitRight,
        SplitUp,
        SplitDown,
        ClosePane,
    ]
);

/// The windows open, each with its file's workspace.
#[derive(Default)]
pub struct OpenWindows {
    list: Vec<(AnyWindowHandle, WeakEntity<Workspace>)>,
}

impl Global for OpenWindows {}

/// The workspaces of the open windows, in the order they were opened.
pub fn workspaces(cx: &App) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
    cx.try_global::<OpenWindows>()
        .map(|w| w.list.iter().filter_map(|(h, ws)| Some((*h, ws.upgrade()?))).collect())
        .unwrap_or_default()
}

/// A shortcut with Cmd on a Mac and Ctrl+Shift elsewhere, where Ctrl alone belongs to the
/// terminal (Ctrl+W, Ctrl+S and Ctrl+O mean something to the shell).
fn sk(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(Prefs::load());
    // Before any file opens: it decides whether its master password comes from the store.
    ony_platform::secrets::set_enabled(Prefs::global(cx).use_keychain());
    crate::startup::set_owner_gate(Prefs::global(cx).unlock_with_owner());
    cx.set_global(OpenWindows::default());
    ony_i18n::set_language(&Prefs::global(cx).language_choice());
    crate::theme::install(cx);
    crate::rdp_view::init(cx);
    crate::vnc_view::init(&crate::connect::Paths::detect().data, cx);
    crate::db_view::init(cx);
    crate::switcher::init(cx);
    crate::term_sound::init(cx);

    let ws = Some("Workspace");
    cx.bind_keys([
        KeyBinding::new(sk("cmd-n", "ctrl-shift-n"), NewWindow, None),
        KeyBinding::new(sk("cmd-shift-n", "ctrl-alt-n"), NewFile, None),
        KeyBinding::new(sk("cmd-o", "ctrl-shift-o"), OpenFile, None),
        KeyBinding::new(sk("cmd-q", "ctrl-shift-q"), Quit, None),
        KeyBinding::new(sk("cmd-,", "ctrl-,"), ShowSettings, None),
        KeyBinding::new(sk("cmd-s", "ctrl-shift-s"), Save, ws),
        KeyBinding::new(sk("cmd-shift-s", "ctrl-shift-alt-s"), SaveAs, ws),
        KeyBinding::new(sk("cmd-w", "ctrl-shift-w"), CloseTab, ws),
        KeyBinding::new(sk("cmd-shift-w", "ctrl-shift-alt-w"), CloseWindow, ws),
        KeyBinding::new(sk("ctrl-cmd-l", "ctrl-alt-l"), LockFile, ws),
        KeyBinding::new(sk("cmd-=", "ctrl-="), ZoomIn, ws),
        KeyBinding::new(sk("cmd-+", "ctrl-+"), ZoomIn, ws),
        KeyBinding::new(sk("cmd--", "ctrl--"), ZoomOut, ws),
        KeyBinding::new(sk("cmd-0", "ctrl-0"), ZoomReset, ws),
        KeyBinding::new(sk("cmd-shift-]", "ctrl-tab"), NextTab, ws),
        KeyBinding::new(sk("cmd-shift-[", "ctrl-shift-tab"), PreviousTab, ws),
        KeyBinding::new(sk("cmd-alt-t", "ctrl-shift-alt-t"), ToggleTabBars, ws),
        KeyBinding::new(sk("cmd-shift-m", "ctrl-shift-alt-m"), ToggleSoundMute, None),
        KeyBinding::new(sk("cmd-c", "ctrl-shift-c"), Copy, Some("Terminal")),
        KeyBinding::new(sk("cmd-v", "ctrl-shift-v"), Paste, Some("Terminal")),
        // gpui-base's Root binds Tab and Shift+Tab to step through the window's controls,
        // and off macOS Ctrl+C to copy the window's selection. In a terminal or a remote
        // desktop those keys are the program's: Tab completes a file name, Ctrl+C interrupts.
        // GPUI dispatches an action before any key listener, so without these the keys never
        // reach the view. Unbinding them in the deeper context wins over Root's binding and
        // leaves them to the view's own key handling, which sends \t, ESC [ Z and ^C, as
        // xterm does. Copying and pasting in a terminal are the two shortcuts above.
        KeyBinding::new("tab", NoAction, Some("Terminal")),
        KeyBinding::new("shift-tab", NoAction, Some("Terminal")),
        KeyBinding::new("ctrl-c", NoAction, Some("Terminal")),
        KeyBinding::new("tab", NoAction, Some("Rdp")),
        KeyBinding::new("shift-tab", NoAction, Some("Rdp")),
        KeyBinding::new("tab", NoAction, Some("Vnc")),
        KeyBinding::new("shift-tab", NoAction, Some("Vnc")),
        KeyBinding::new("enter", EditSelected, Some("Sidebar")),
        KeyBinding::new("backspace", DeleteSelected, Some("Sidebar")),
        KeyBinding::new("delete", DeleteSelected, Some("Sidebar")),
    ]);

    // Terminal sound: muted or not, kept as a preference; the menu says which it would do.
    cx.on_action(|_: &ToggleSoundMute, cx| {
        Prefs::update(cx, |p| {
            let muted = p.sound_muted();
            p.set("terminalSoundMuted", !muted);
        });
        set_menus(cx);
    });
    cx.on_action(|_: &NewWindow, cx| {
        open_window(Startup::empty(), cx).detach();
    });
    cx.on_action(|_: &NewFile, cx| new_file(cx));
    cx.on_action(|_: &OpenFile, cx| open_file(cx));
    cx.on_action(|_: &Quit, cx| quit(cx));
    cx.on_action(|_: &ShowSettings, cx| crate::settings::show(cx));
    cx.on_action(|_: &About, cx| about(cx));
    cx.on_action(|_: &CheckForUpdates, _| ony_update::check_now());
    // Only in a package made with an update feed; see ony-update.
    start_updates(cx);
    // The last window closed: Ony quits, unless the settings keep it running. Checked a moment
    // later, as a window replaced by another closes after the new one opens.
    cx.on_window_closed(|cx, _| {
        cx.defer(|cx| {
            if cx.windows().is_empty() && Prefs::global(cx).quit_after_last_window() {
                cx.quit();
            }
        });
    })
    .detach();
    cx.on_app_quit(|cx| {
        // With no window left, the list was written when the last one closed.
        if !workspaces(cx).is_empty() {
            remember_open_documents(cx);
        }
        ony_update::stop();
        async {}
    })
    .detach();
    set_menus(cx);
}

/// What the updater asks from its own thread.
enum UpdaterAsks {
    CanQuit(std::sync::mpsc::Sender<bool>),
    Quit,
}

/// Starts the updater, and answers it on the main thread when it installs an update.
fn start_updates(cx: &mut App) {
    let (tell, mut asked) = futures::channel::mpsc::unbounded();
    let tell_quit = tell.clone();
    ony_update::start(ony_update::Host {
        can_quit: Box::new(move || {
            let (reply, answer) = std::sync::mpsc::channel();
            // Not for ever: quitting stops the updater, and would wait for this thread.
            tell.unbounded_send(UpdaterAsks::CanQuit(reply)).is_ok()
                && answer.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(false)
        }),
        quit: Box::new(move || {
            let _ = tell_quit.unbounded_send(UpdaterAsks::Quit);
        }),
    });
    cx.spawn(async move |cx| {
        while let Some(asks) = asked.next().await {
            cx.update(|cx| match asks {
                // With work open the update waits: the installer is not to run beside a question.
                UpdaterAsks::CanQuit(reply) => {
                    let _ = reply.send(open_work(cx) == (0, false));
                }
                UpdaterAsks::Quit => quit(cx),
            });
        }
    })
    .detach();
}

/// The menu bar, in the current language. Called again when the language changes.
pub fn set_menus(cx: &mut App) {
    cx.set_menus(vec![
        Menu {
            name: "Ony".into(),
            items: vec![MenuItem::action(t("Ony.Menu.About"), About)]
                .into_iter()
                .chain(
                    ony_update::available().then(|| MenuItem::action(t("Ony.Menu.CheckForUpdates"), CheckForUpdates)),
                )
                .chain([
                    MenuItem::separator(),
                    MenuItem::action(t("Ony.Menu.Settings"), ShowSettings),
                    MenuItem::separator(),
                    MenuItem::action(t("Ony.Menu.Quit"), Quit),
                ])
                .collect(),
            disabled: false,
        },
        Menu {
            name: t("Ony.Menu.File").into(),
            items: vec![
                MenuItem::action(t("Menu.NewWindow"), NewWindow),
                MenuItem::action(t("Menu.NewFile"), NewFile),
                MenuItem::action(t("Ony.Menu.OpenFile"), OpenFile),
                MenuItem::action(t("Ony.Menu.ImportSshConfig"), ImportSshConfig),
                MenuItem::separator(),
                MenuItem::action(t("Menu.Save"), Save),
                MenuItem::action(t("Ony.Menu.SaveAs"), SaveAs),
                MenuItem::action(t("Ony.Menu.SaveTabAsConnection"), SaveTabAsConnection),
                MenuItem::action(t("Ony.Menu.ChangeMasterPassword"), ChangeMasterPassword),
                MenuItem::action(t("Ony.Menu.ChangeEncryption"), ChangeEncryption),
                MenuItem::action(t("Ony.Menu.Lock"), LockFile),
                MenuItem::separator(),
                MenuItem::action(t("Menu.CloseTab"), CloseTab),
                MenuItem::action(t("Menu.CloseWindow"), CloseWindow),
            ],
            disabled: false,
        },
        Menu {
            name: t("Ony.Menu.Edit").into(),
            items: vec![
                MenuItem::os_action(t("Ony.Menu.Copy"), Copy, OsAction::Copy),
                MenuItem::os_action(t("Ony.Menu.Paste"), Paste, OsAction::Paste),
            ],
            disabled: false,
        },
        Menu {
            name: t("Ony.Menu.View").into(),
            items: vec![
                MenuItem::action(t("Menu.ZoomIn"), ZoomIn),
                MenuItem::action(t("Menu.ZoomOut"), ZoomOut),
                MenuItem::action(t("Ony.Menu.ZoomReset"), ZoomReset),
                MenuItem::separator(),
                MenuItem::action(t("Menu.NextTab"), NextTab),
                MenuItem::action(t("Menu.PreviousTab"), PreviousTab),
                MenuItem::action(t("Ony.Menu.ToggleTabBars"), ToggleTabBars),
                MenuItem::action(
                    t(if Prefs::global(cx).sound_muted() { "Ony.Menu.UnmuteSound" } else { "Ony.Menu.MuteSound" }),
                    ToggleSoundMute,
                ),
                MenuItem::separator(),
                // An RDP or VNC tab with the keyboard takes it; elsewhere it does nothing.
                MenuItem::action(t("Context.SendCtrlAltDel"), SendCtrlAltDel),
                // A VNC tab with the keyboard: for the open tab only.
                MenuItem::action(t("Context.VNCScale"), ToggleVncScale),
                MenuItem::action(t("Context.VNCViewOnly"), ToggleVncViewOnly),
                MenuItem::separator(),
                // A terminal tab: its nested tabs and splits.
                MenuItem::action(t("Ony.Terminal.NewTab"), NewTerminalTab),
                MenuItem::action(t("Ony.Terminal.SplitLeft"), SplitLeft),
                MenuItem::action(t("Ony.Terminal.SplitRight"), SplitRight),
                MenuItem::action(t("Ony.Terminal.SplitUp"), SplitUp),
                MenuItem::action(t("Ony.Terminal.SplitDown"), SplitDown),
                MenuItem::action(t("Ony.Terminal.ClosePane"), ClosePane),
            ],
            disabled: false,
        },
    ]);
}

/// The windows to open at start: the file named on the command line; otherwise those open
/// when Ony last quit (when the setting is on); otherwise the default file.
pub fn open_at_start(given: Option<PathBuf>, cx: &mut App) {
    if let Some(path) = given {
        open_window(startup::open(&path), cx).detach();
        return;
    }
    let restore = Prefs::global(cx).restore_windows();
    let mut previous: Vec<PathBuf> = if restore { Prefs::global(cx).open_documents() } else { Vec::new() };
    previous.retain(|p| p.exists());
    if previous.is_empty() {
        if let Some(last) = Prefs::global(cx).last_opened_file().filter(|p| p.exists()) {
            previous.push(last);
        }
    }
    if previous.is_empty() {
        open_window(startup::open_default(), cx).detach();
    } else {
        for path in previous {
            open_window(startup::open(&path), cx).detach();
        }
    }
}

/// Opens a window on a file, or brings forward the window that has it already.
pub fn open_path(path: &Path, cx: &mut App) {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    for (handle, ws) in workspaces(cx) {
        if ws.read(cx).path() == Some(path.as_path()) {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            return;
        }
    }
    open_window(startup::open(&path), cx).detach();
}

/// Opens a window for what start-up gave, and closes an empty window it replaces.
pub fn open_window(started: Startup, cx: &mut App) -> Task<Result<(AnyWindowHandle, Entity<Workspace>)>> {
    let replaces: Vec<AnyWindowHandle> = if started.path.is_some() {
        workspaces(cx).into_iter().filter(|(_, ws)| ws.read(cx).is_empty_window()).map(|(h, _)| h).collect()
    } else {
        Vec::new()
    };
    let title = window_title(started.path.as_deref(), false);
    let offset = px(28.) * workspaces(cx).len() as f32;
    // Where the window was last, when that display is still there and the window's title
    // bar would be on it; otherwise centred on the main display. A second window steps down
    // and right of the first.
    let displays: Vec<(String, DisplayId, Bounds<Pixels>)> = cx
        .displays()
        .into_iter()
        .filter_map(|d| Some((d.uuid().ok()?.to_string(), d.id(), d.visible_bounds())))
        .collect();
    let placed = Prefs::global(cx).main_window_frame().and_then(|f| {
        let screens: Vec<(String, Bounds<Pixels>)> = displays.iter().map(|(u, _, b)| (u.clone(), *b)).collect();
        place_window(&f, &screens, offset).map(|(ix, b)| (displays[ix].1, b))
    });
    let (display_id, bounds) = match placed {
        Some((id, b)) => (Some(id), b),
        None => {
            let mut bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
            bounds.origin += point(offset, offset);
            (None, bounds)
        }
    };
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions { title: Some(title.into()), ..Default::default() }),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        ..Default::default()
    };
    let task = gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| Workspace::new(started, window, cx)));
    cx.spawn(async move |cx| {
        let (handle, ws) = task.await?;
        cx.update(|cx| {
            cx.global_mut::<OpenWindows>().list.push((handle, ws.downgrade()));
            for old in replaces {
                let _ = old.update(cx, |_, window, _| window.remove_window());
            }
            forget_closed(cx);
            remember_open_documents(cx);
        });
        Ok((handle, ws))
    })
}

/// Where a window opens from a saved frame, moved `offset` down and right: on the display
/// it was on, no larger than that display's usable area, and only when at least 120 points
/// of its title bar would be on that area, so that it can be grabbed and moved. None: the
/// display is gone or the frame no longer fits it, and the window opens as new.
pub fn place_window(
    saved: &SavedFrame,
    displays: &[(String, Bounds<Pixels>)],
    offset: Pixels,
) -> Option<(usize, Bounds<Pixels>)> {
    let ix = displays.iter().position(|(uuid, _)| *uuid == saved.display)?;
    let area = displays[ix].1;
    if !(saved.width.is_finite() && saved.height.is_finite() && saved.x.is_finite() && saved.y.is_finite()) {
        return None;
    }
    let width = px(saved.width.max(480.)).min(area.size.width);
    let height = px(saved.height.max(320.)).min(area.size.height);
    let origin = point(px(saved.x), px(saved.y)) + point(offset, offset);
    let title_bar = Bounds { origin, size: size(width, px(28.)) };
    let seen = title_bar.intersect(&area);
    if seen.size.width < px(120.) || seen.size.height < px(8.) {
        return None;
    }
    Some((ix, Bounds { origin, size: size(width, height) }))
}

/// Where the main window is, to keep once it stops moving or resizing: the top left of
/// its frame, and the size of what is inside it, as a window is opened with (the frame
/// GPUI reports includes the title bar, and saving that would grow the window a little at
/// every start). Nothing while it is full screen: it comes back to where it was before.
pub fn remember_window_frame(window: &Window, cx: &App) -> Option<SavedFrame> {
    let WindowBounds::Windowed(bounds) = window.window_bounds() else { return None };
    let content = window.viewport_size();
    let display = window.display(cx)?.uuid().ok()?.to_string();
    Some(SavedFrame {
        display,
        x: bounds.origin.x.into(),
        y: bounds.origin.y.into(),
        width: content.width.into(),
        height: content.height.into(),
    })
}

/// "Ony — connections.ony", with a dot while there are unsaved changes.
pub fn window_title(path: Option<&Path>, dirty: bool) -> String {
    let name = path.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    match (name, dirty) {
        (Some(n), true) => format!("Ony — {n} •"),
        (Some(n), false) => format!("Ony — {n}"),
        (None, _) => "Ony".to_owned(),
    }
}

/// Drops windows that are gone from the list.
pub fn forget_closed(cx: &mut App) {
    let live: Vec<AnyWindowHandle> = cx.windows();
    cx.global_mut::<OpenWindows>().list.retain(|(h, ws)| live.contains(h) && ws.upgrade().is_some());
}

/// Called when a window is closed by the person: it is no longer reopened at start. The
/// last one is, when closing it quits Ony: closing the window was the way to quit, as on
/// Windows, and its file opens again at the next start.
pub fn window_closed(handle: AnyWindowHandle, cx: &mut App) {
    cx.global_mut::<OpenWindows>().list.retain(|(h, _)| *h != handle);
    if workspaces(cx).is_empty() && Prefs::global(cx).quit_after_last_window() {
        return;
    }
    remember_open_documents(cx);
}

/// Writes the list of open files, reopened at the next start.
pub fn remember_open_documents(cx: &mut App) {
    let paths: Vec<PathBuf> =
        workspaces(cx).iter().filter_map(|(_, ws)| ws.read(cx).path().map(Path::to_path_buf)).collect();
    let last = paths.last().cloned();
    Prefs::update(cx, |p| {
        p.set_open_documents(&paths);
        if let Some(last) = &last {
            p.set_last_opened_file(Some(last));
        }
    });
}

/// File › New configuration: a new file with a random master password, in a new window.
pub fn new_file(cx: &mut App) {
    let dir = ony_platform::paths::Places::detect().map(|p| p.config).unwrap_or_else(std::env::temp_dir);
    let chosen = cx.prompt_for_new_path(&dir, Some(ony_platform::paths::CONNECTIONS_FILE));
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(path))) = chosen.await {
            // Whatever name came back, the file Ony makes is Ony's own format, so the name
            // says so: a connections.xml that then refused to save would be a trap.
            let path = crate::save::ony_destination(&path);
            cx.update(|cx| {
                open_window(startup::create(&path), cx).detach();
            });
        }
    })
    .detach();
}

/// File › Open: one window per file chosen.
pub fn open_file(cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(t("Ony.Open.Prompt").into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = chosen.await {
            cx.update(|cx| {
                for p in paths {
                    open_path(&p, cx);
                }
            });
        }
    })
    .detach();
}

/// How many connections are open, and whether a file has unsaved changes.
fn open_work(cx: &App) -> (usize, bool) {
    let all = workspaces(cx);
    (all.iter().map(|(_, ws)| ws.read(cx).session_count(cx)).sum(), all.iter().any(|(_, ws)| ws.read(cx).is_dirty()))
}

/// Quit: asks first when connections are open or a file has unsaved changes, as
/// mRemoteNXT does.
pub fn quit(cx: &mut App) {
    let all = workspaces(cx);
    let (sessions, unsaved) = open_work(cx);
    for (_, ws) in &all {
        ws.update(cx, |w, cx| w.persist_sessions(cx));
    }
    if sessions == 0 && !unsaved {
        remember_open_documents(cx);
        cx.quit();
        return;
    }
    let mut body = match (sessions > 0, unsaved) {
        (true, true) => tf("Quit.BodyBoth", &[&sessions.to_string()]),
        (true, false) => tf("Quit.BodySessions", &[&sessions.to_string()]),
        _ => t("Quit.BodyUnsaved").to_owned(),
    };
    if all.iter().any(|(_, ws)| ws.read(cx).files_busy(cx)) {
        body = format!("{body}\n\n{}", t("Ony.Files.Stop.Body"));
    }
    let Some((handle, _)) =
        cx.active_window().and_then(|a| all.iter().find(|(h, _)| *h == a).cloned()).or(all.first().cloned())
    else {
        cx.quit();
        return;
    };
    let mut choices = Vec::new();
    if unsaved {
        choices.push(Choice::new(t("Quit.SaveAndQuit"), Style::Primary, |_, cx| {
            let mut failed = false;
            for (_, ws) in workspaces(cx) {
                failed |= !ws.update(cx, |w, cx| w.save_now(cx));
            }
            if !failed {
                remember_open_documents(cx);
                cx.quit();
            }
        }));
    }
    choices.push(Choice::new(t("Quit.Confirm"), if unsaved { Style::Danger } else { Style::Primary }, |_, cx| {
        remember_open_documents(cx);
        cx.quit();
    }));
    choices.push(Choice::cancel(t("Delete.Cancel")));
    let _ = handle.update(cx, |_, window, cx| dialogs::ask(window, cx, t("Ony.Quit.Title"), body, choices));
}

fn about(cx: &mut App) {
    let Some(handle) = cx.active_window().or_else(|| workspaces(cx).first().map(|(h, _)| *h)) else { return };
    let text = format!("{}\n\n{}", tf("Ony.About.Version", &[env!("CARGO_PKG_VERSION")]), t("Ony.About.Body"),);
    let _ = handle.update(cx, |_, window, cx| {
        dialogs::ask(window, cx, "Ony", text, vec![Choice::new("OK", Style::Primary, |_, _| {})])
    });
}

#[cfg(test)]
mod window_place_tests {
    use super::*;

    fn frame(display: &str, x: f32, y: f32, w: f32, h: f32) -> SavedFrame {
        SavedFrame { display: display.into(), x, y, width: w, height: h }
    }

    fn area(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) }
    }

    /// The window returns to the display and place it was on, when it still fits there.
    #[::core::prelude::v1::test]
    fn a_window_opens_where_it_was_when_that_is_still_on_screen() {
        let screens =
            vec![("main".to_owned(), area(0., 25., 1512., 920.)), ("side".to_owned(), area(0., 0., 2560., 1440.))];

        let (ix, b) = place_window(&frame("side", 300., 200., 1400., 900.), &screens, px(0.)).unwrap();
        assert_eq!(ix, 1);
        assert_eq!(b, area(300., 200., 1400., 900.));

        // A second window steps down and right.
        let (_, b) = place_window(&frame("side", 300., 200., 1400., 900.), &screens, px(28.)).unwrap();
        assert_eq!(b.origin, point(px(328.), px(228.)));

        // A display that went away, or a smaller one: the window opens as new, or shrinks.
        assert!(place_window(&frame("gone", 300., 200., 1400., 900.), &screens, px(0.)).is_none());
        let (_, b) = place_window(&frame("main", 0., 25., 2000., 1400.), &screens, px(0.)).unwrap();
        assert_eq!(b.size, size(px(1512.), px(920.)));

        // Its title bar off the display (moved past an edge, or a display rearranged).
        assert!(place_window(&frame("main", 1450., 100., 800., 600.), &screens, px(0.)).is_none());
        assert!(place_window(&frame("main", 100., 1000., 800., 600.), &screens, px(0.)).is_none());
        assert!(place_window(&frame("main", 100., -400., 800., 600.), &screens, px(0.)).is_none());
        assert!(place_window(&frame("main", f32::NAN, 0., 800., 600.), &screens, px(0.)).is_none());
        // Partly off, with enough of the title bar to grab it: kept.
        assert!(place_window(&frame("main", 1300., 100., 800., 600.), &screens, px(0.)).is_some());
    }
}
