// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The `screenshot` feature: renders the window to a PNG and quits.
//! - ONY_SCREENSHOT_OPEN: the names of connections to open first, separated by commas
//!   ("Shell" for a local shell, "name (SFTP)" for its files).
//! - ONY_SCREENSHOT_SELECT: names of rows to select together, separated by commas, as
//!   Cmd-clicks would (folders open so the rows show).
//! - ONY_SCREENSHOT_LANGUAGE: the interface language (a code such as "ro").
//! - ONY_SCREENSHOT_DIALOG: "change" (master password), "encryption" (Change encryption),
//!   "keygen" (with the editor open),
//!   "protect", "look" (Icon and colour, for the rows of ONY_SCREENSHOT_SELECT),
//!   "import-ssh" (which SSH configuration to import), "import-ssh:<path>" (imports it),
//!   "switcher" (the connection switcher, as Tab twice puts it up), "switcher:<text>" (with
//!   that typed into it), or
//!   "settings" (renders the settings window instead, on ONY_SCREENSHOT_PAGE).
//! - ONY_SCREENSHOT_EDIT: the name of a connection or folder to open the editor on ("+"
//!   for New connection); ONY_SCREENSHOT_PAGE picks its page (0 to 3; the settings
//!   window's 0 to 5).
//! - ONY_SCREENSHOT_QUICK: typed into Quick Connect, then Return.
//! - ONY_SCREENSHOT_SAVE: save the file before rendering.
//! - ONY_SCREENSHOT_ANSWER: the answer to the first question ssh asks (a passphrase).
//! - ONY_SCREENSHOT_INPUT: typed into the active terminal, with \n as Enter.
//! - ONY_SCREENSHOT_PANE: `<side>:<name>`, the connection a file manager's pane shows (side 0
//!   left, 1 right), as its header's menu would choose it.
//! - ONY_SCREENSHOT_UNLOCK: typed into the unlock dialog, then Unlock; ONY_SCREENSHOT_REMEMBER=0
//!   unticks "Remember" first.
//! - ONY_SCREENSHOT_CHANGE: `Name:Attribute=Value`, set on that connection after the tabs
//!   open, as an edit in the editor would; several separated by `;`. A `Password` is sealed
//!   with the file's key, as the editor seals it.
//! - ONY_SCREENSHOT_APPEARANCE: "light" or "dark", over the system's, for Tokyo Night Light or
//!   Tokyo Night.
//! - ONY_SCREENSHOT_DB_PASSWORD: put in the active database tab's sign-in form, then Connect;
//!   with ONY_SCREENSHOT_DB_TRUST=1 the server's certificate is trusted.
//! - ONY_SCREENSHOT_SQL: run in the active database tab once it has connected, with \n as
//!   a line break.
//! - ONY_SCREENSHOT_SQL_SELECT: with ONY_SCREENSHOT_SQL, the part of it to select instead of
//!   running it (ONY_SCREENSHOT_KEYS then runs it, as a person would).
//! - ONY_SCREENSHOT_KEYS: keystrokes sent to the window last, comma-separated, such as
//!   "cmd-enter" or "escape".
//! - ONY_SCREENSHOT_DELAY_MS: how long to wait before rendering (default 2000).
//! - ONY_SCREENSHOT_RECORD: a folder; with ONY_SCREENSHOT_SCRIPT, frames for an animation
//!   are written there (frame-NNNN.png and frames.ffconcat, which ffmpeg reads with the time
//!   each frame stays) while the script runs, after everything above and before the final
//!   picture. The script is steps separated by `|`: `wait:<ms>`, `key:<keystroke>`,
//!   `type:<text>` (one character at a time, \n as Enter), `open:<name>`, `quick:<text>`, `ask:<text>` (typed into Quick Connect, then Return: its questions), `hover:<x>,<y>` (the pointer there, in window points), `click:<x>,<y>` (a left click there),
//!   `protocol:<name>` (Quick Connect's protocol), `expand` (every folder), `switcher`, `sql:<text>` (put in the database tab
//!   and run), `pref:<key>=<value>` (a preference changed, as Settings would: `true`, `false`,
//!   a number or text).
//! - ONY_SCREENSHOT_FRAME_MS: with ONY_SCREENSHOT_RECORD, how often `wait` writes a frame
//!   (default 100).
//! - ONY_SCREENSHOT_SOUND: a WAV file; with ONY_SCREENSHOT_RECORD, the terminal sound of the
//!   recording is written there, from the start of its first frame to the end of its last, as
//!   Ony would have played it with the preferences of the run. The audio device is not used.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::*;

use crate::workspace::Workspace;

/// One picture of the window as it is now, drawn first so that it is current.
fn frame(window: AnyWindowHandle, cx: &mut AsyncApp) -> anyhow::Result<image::RgbaImage> {
    window.update(cx, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        window.render_to_image()
    })?
}

/// Runs a script of steps (see the module's comment), writing a frame every 100 ms while it
/// does, and after each step.
async fn record(
    window: AnyWindowHandle,
    view: Entity<Workspace>,
    dir: PathBuf,
    script: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(&dir)?;
    let mut frames: Vec<(PathBuf, std::time::Instant)> = Vec::new();
    // Frames are saved on other threads, so that the window keeps its pace while they are.
    let mut saving = Vec::new();
    let mut shoot = |cx: &mut AsyncApp| -> anyhow::Result<()> {
        let at = std::time::Instant::now();
        let image = frame(window, cx)?;
        let path = dir.join(format!("frame-{:04}.png", frames.len()));
        let to = path.clone();
        saving.push(std::thread::spawn(move || image.save(to)));
        frames.push((path, at));
        Ok(())
    };
    let frame_ms = std::env::var("ONY_SCREENSHOT_FRAME_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(100);
    let tick = Duration::from_millis(frame_ms);
    shoot(cx)?;
    for step in script.split('|') {
        let (verb, arg) = step.split_once(':').unwrap_or((step, ""));
        let arg = arg.replace("\\n", "\n");
        match verb.trim() {
            "wait" => {
                let ms: u64 = arg.trim().parse().unwrap_or(500);
                let until = std::time::Instant::now() + Duration::from_millis(ms);
                while std::time::Instant::now() < until {
                    cx.background_executor().timer(tick).await;
                    shoot(cx)?;
                }
            }
            "key" => {
                let key: &'static str = Box::leak(arg.trim().to_owned().into_boxed_str());
                if let Ok(keystroke) = gpui_kit::Keystroke::parse(key) {
                    window.update(cx, |_, window, cx| window.dispatch_keystroke(keystroke, cx))?;
                }
            }
            "hover" => {
                // The pointer moved to x,y (window points), for tooltips and hover states.
                let (x, y) = arg.trim().split_once(',').unwrap_or(("0", "0"));
                let at = point(px(x.trim().parse().unwrap_or(0.)), px(y.trim().parse().unwrap_or(0.)));
                let event =
                    gpui_kit::MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() };
                window.update(cx, |_, window, cx| {
                    window.dispatch_event(gpui_kit::PlatformInput::MouseMove(event), cx);
                })?;
            }
            "click" => {
                // A left click at x,y (window points): a button, or a menu and then its item.
                let (x, y) = arg.trim().split_once(',').unwrap_or(("0", "0"));
                let at = point(px(x.trim().parse().unwrap_or(0.)), px(y.trim().parse().unwrap_or(0.)));
                let modifiers = gpui_kit::Modifiers::default();
                let button = gpui_kit::MouseButton::Left;
                window.update(cx, |_, window, cx| {
                    let moved = gpui_kit::MouseMoveEvent { position: at, pressed_button: None, modifiers };
                    window.dispatch_event(gpui_kit::PlatformInput::MouseMove(moved), cx);
                    let down = gpui_kit::MouseDownEvent {
                        button,
                        position: at,
                        modifiers,
                        click_count: 1,
                        first_mouse: false,
                    };
                    window.dispatch_event(gpui_kit::PlatformInput::MouseDown(down), cx);
                    let up = gpui_kit::MouseUpEvent { button, position: at, modifiers, click_count: 1 };
                    window.dispatch_event(gpui_kit::PlatformInput::MouseUp(up), cx);
                })?;
            }
            "type" => {
                for c in arg.chars() {
                    window.update(cx, |_, window, cx| {
                        if c == '\n' {
                            if let Ok(k) = gpui_kit::Keystroke::parse("enter") {
                                window.dispatch_keystroke(k, cx);
                            }
                        } else {
                            gpui_kit::test::TestWindowExt::input(window, &c.to_string(), cx);
                        }
                    })?;
                    cx.background_executor().timer(Duration::from_millis(60)).await;
                    shoot(cx)?;
                }
            }
            "open" => {
                window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.open_named(arg.trim(), window, cx)))?;
            }
            "quick" => {
                window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.quick_connect_text(&arg, window, cx)))?;
            }
            "ask" => {
                window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.quick_ask_text(&arg, window, cx)))?;
            }
            "protocol" => {
                window.update(cx, |_, window, cx| {
                    view.update(cx, |w, cx| w.quick_choose_protocol(arg.trim(), window, cx))
                })?;
            }
            "expand" => {
                view.update(cx, |w, cx| w.set_all_expanded(true, cx));
            }
            "pref" => {
                let (key, value) = arg.split_once('=').unwrap_or((arg.as_str(), ""));
                let value: serde_json::Value = match value.trim() {
                    "true" => true.into(),
                    "false" => false.into(),
                    v => v.parse::<f64>().map_or_else(|_| v.into(), Into::into),
                };
                let key = key.trim().to_owned();
                cx.update(|cx| crate::prefs::Prefs::update(cx, |p| p.set(&key, value)));
            }
            "switcher" => {
                window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.open_switcher(window, cx)))?;
            }
            "sql" => {
                for _ in 0..100 {
                    let ran = window.update(cx, |_, window, cx| {
                        view.update(cx, |w, cx| w.run_sql_for_screenshot(&arg, None, window, cx))
                    })?;
                    if ran {
                        break;
                    }
                    cx.background_executor().timer(tick).await;
                }
            }
            other => eprintln!("screenshot: unknown step {other}"),
        }
        cx.background_executor().timer(Duration::from_millis(30)).await;
        shoot(cx)?;
    }
    for s in saving {
        s.join().map_err(|_| anyhow::anyhow!("a frame was not saved"))??;
    }
    if let (Some(wav), Some((_, start))) = (std::env::var_os("ONY_SCREENSHOT_SOUND"), frames.first()) {
        let start = *start;
        let length = frames.last().map_or(0.0, |(_, at)| at.duration_since(start).as_secs_f32()) + 1.5;
        let orders: Vec<(Duration, ony_sound::Command)> = cx
            .update(|cx| crate::term_sound::recording(cx))
            .into_iter()
            .map(|(at, command)| (at.saturating_duration_since(start), command))
            .collect();
        let samples = ony_sound::render(&orders, length, 48_000.0);
        std::fs::write(&wav, ony_sound::wav(&samples, 48_000))?;
        eprintln!("screenshot: {} orders, {length:.1} s of sound in {}", orders.len(), PathBuf::from(wav).display());
    }
    // How long each frame stays: until the next one; the last one a second and a half.
    let mut list = String::from("ffconcat version 1.0\n");
    for (i, (path, at)) in frames.iter().enumerate() {
        let stay = frames.get(i + 1).map_or(1.5, |(_, next)| next.duration_since(*at).as_secs_f64());
        list.push_str(&format!("file '{}'\nduration {stay:.3}\n", path.file_name().unwrap().to_string_lossy()));
    }
    if let Some((last, _)) = frames.last() {
        list.push_str(&format!("file '{}'\n", last.file_name().unwrap().to_string_lossy()));
    }
    std::fs::write(dir.join("frames.ffconcat"), list)?;
    eprintln!("screenshot: {} frames in {}", frames.len(), dir.display());
    Ok(())
}

pub fn after_start(opened: Task<Result<(AnyWindowHandle, Entity<Workspace>)>>, path: PathBuf, cx: &mut App) {
    let delay = std::env::var("ONY_SCREENSHOT_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2000);
    let open = std::env::var("ONY_SCREENSHOT_OPEN").ok();
    let input = std::env::var("ONY_SCREENSHOT_INPUT").ok();
    let answer = std::env::var("ONY_SCREENSHOT_ANSWER").ok();
    let edit = std::env::var("ONY_SCREENSHOT_EDIT").ok();
    let save = std::env::var_os("ONY_SCREENSHOT_SAVE").is_some();
    let quick = std::env::var("ONY_SCREENSHOT_QUICK").ok();
    let page = std::env::var("ONY_SCREENSHOT_PAGE").ok().and_then(|p| p.parse::<usize>().ok());
    let select = std::env::var("ONY_SCREENSHOT_SELECT").ok();
    let dialog = std::env::var("ONY_SCREENSHOT_DIALOG").ok();
    let appearance = std::env::var("ONY_SCREENSHOT_APPEARANCE").ok();
    if let Ok(language) = std::env::var("ONY_SCREENSHOT_LANGUAGE") {
        ony_i18n::set_language(&language);
        crate::app::set_menus(cx);
    }
    cx.spawn(async move |cx| {
        let result: anyhow::Result<()> = async {
            let (window, view) = opened.await?;
            if let Some(mode) = appearance.as_deref() {
                let mode = if mode == "light" {
                    gpui_kit::component::ThemeMode::Light
                } else {
                    gpui_kit::component::ThemeMode::Dark
                };
                cx.update(|cx| gpui_kit::component::Theme::change(mode, None, cx));
            }
            // Unlocked first: a locked file has no connections to open yet.
            if let Ok(password) = std::env::var("ONY_SCREENSHOT_UNLOCK") {
                let remember = std::env::var("ONY_SCREENSHOT_REMEMBER").map_or(true, |v| v != "0");
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let found = window
                    .update(cx, |_, window, cx| crate::master::unlock_for_test(&password, remember, window, cx))?;
                eprintln!("screenshot: unlock dialog found: {found}");
            }
            if let Some(names) = open {
                for name in names.split(',') {
                    window
                        .update(cx, |_, window, cx| view.update(cx, |w, cx| w.open_named(name.trim(), window, cx)))?;
                }
            }
            if let Some((side, name)) =
                std::env::var("ONY_SCREENSHOT_PANE").ok().as_deref().and_then(|p| p.split_once(':'))
            {
                let side = usize::from(side.trim() == "1");
                let name = name.trim().to_owned();
                window.update(cx, |_, _, cx| {
                    view.update(cx, |w, cx| {
                        let Some(node) = w.find_named(&name) else { return };
                        if let Some(crate::workspace::Body::Files(files)) = w.active_tab().map(|t| &t.body) {
                            let to = crate::workspace::Source::File(node);
                            files.clone().update(cx, |v, cx| v.show_server(side, to, name, cx));
                        }
                    })
                })?;
            }
            let changes: Vec<(String, String, String)> = std::env::var("ONY_SCREENSHOT_CHANGE")
                .unwrap_or_default()
                .split(';')
                .filter_map(|c| {
                    let (name, rest) = c.split_once(':')?;
                    let (k, v) = rest.split_once('=')?;
                    Some((name.trim().to_owned(), k.trim().to_owned(), v.to_owned()))
                })
                .collect();
            for (name, k, v) in changes {
                window.update(cx, |_, _, cx| {
                    view.update(cx, |w, cx| {
                        let Some(n) = w.find_named(&name) else { return };
                        let v = if k == "Password" {
                            match w.doc.as_ref().map(|d| d.encrypt_secret(&v)) {
                                Some(Ok(sealed)) => sealed,
                                _ => return,
                            }
                        } else {
                            v
                        };
                        w.change(
                            move |c| {
                                let node = c.get_mut(n).unwrap();
                                if k == "Password" {
                                    node.set_attr("InheritPassword", "false");
                                }
                                node.set_attr(k, v);
                            },
                            cx,
                        );
                    })
                })?;
            }
            if let Ok(error) = std::env::var("ONY_SCREENSHOT_ERROR") {
                window.update(cx, |_, _, cx| {
                    view.update(cx, |w, cx| {
                        w.save_error = Some(error.clone());
                        cx.notify();
                    })
                })?;
            }
            if let Ok(prompt) = std::env::var("ONY_SCREENSHOT_ASK") {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.simulate_ask(&prompt, window, cx)))?;
            }
            if let Some(names) = select {
                view.update(cx, |w, cx| {
                    w.set_all_expanded(true, cx);
                    let nodes: Vec<_> = names.split(',').filter_map(|n| w.find_named(n.trim())).collect();
                    if let Some(first) = nodes.first() {
                        w.select(*first, cx);
                    }
                    w.marked = nodes;
                    cx.notify();
                });
            }
            if let Some(text) = quick {
                window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.quick_connect_text(&text, window, cx)))?;
            }
            if let Some(name) = edit {
                window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.edit_named(&name, window, cx)))?;
                if let Some(page) = page {
                    view.update(cx, |w, cx| w.editor_page(page, cx));
                }
            }
            let mut window = window;
            match dialog.as_deref() {
                Some("change") => {
                    window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.ask_change_password(window, cx)))?;
                }
                Some("encryption") => {
                    window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.ask_change_encryption(window, cx)))?;
                }
                Some("create") => {
                    // Accepts the new-file dialog as it is, with its random password.
                    window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.accept_create_for_test(window, cx)))?;
                }
                Some("import-ssh") => {
                    window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.ask_import_ssh_config(window, cx)))?;
                }
                // `import-ssh:<path>`: imports that configuration, showing what was added.
                Some(d) if d.starts_with("import-ssh:") => {
                    let path = std::path::PathBuf::from(&d["import-ssh:".len()..]);
                    window
                        .update(cx, |_, window, cx| view.update(cx, |w, cx| w.import_ssh_config(&path, window, cx)))?;
                }
                Some(d) if d == "switcher" || d.starts_with("switcher:") => {
                    let text = d.strip_prefix("switcher:").unwrap_or("").to_owned();
                    window.update(cx, |_, window, cx| {
                        view.update(cx, |w, cx| w.open_switcher(window, cx));
                        if !text.is_empty() {
                            gpui_kit::test::TestWindowExt::input(window, &text, cx);
                        }
                    })?;
                }
                Some("protect") => {
                    window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.ask_protect(window, cx)))?;
                }
                Some("look") => {
                    window.update(cx, |_, window, cx| {
                        let nodes = view.read(cx).marked.clone();
                        crate::look::open(view.downgrade(), nodes, window, cx);
                    })?;
                }
                Some("keygen") => {
                    window.update(cx, |_, window, cx| view.update(cx, |w, cx| w.editor_keygen(window, cx)))?;
                }
                Some("settings") => {
                    cx.update(crate::settings::show);
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    if let Some(h) = cx.update(|cx| crate::settings::handle(cx)) {
                        if let Some(page) = page {
                            cx.update(|cx| crate::settings::set_page(page, cx));
                        }
                        window = h;
                    }
                }
                _ => {}
            }
            cx.background_executor().timer(Duration::from_millis(700)).await;
            if let Some(answer) = answer {
                // Wait up to five seconds for the question.
                for _ in 0..50 {
                    let done = window
                        .update(cx, |_, window, cx| view.update(cx, |w, cx| w.answer_pending(&answer, window, cx)))?;
                    if done {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                }
                cx.background_executor().timer(Duration::from_millis(1500)).await;
            }
            if let Ok(password) = std::env::var("ONY_SCREENSHOT_DB_PASSWORD") {
                let trust = std::env::var("ONY_SCREENSHOT_DB_TRUST").is_ok_and(|v| v == "1");
                cx.background_executor().timer(Duration::from_millis(300)).await;
                window.update(cx, |_, window, cx| {
                    view.update(cx, |w, cx| w.sign_in_for_screenshot(&password, trust, window, cx))
                })?;
            }
            if let Ok(sql) = std::env::var("ONY_SCREENSHOT_SQL") {
                let sql = sql.replace("\\n", "\n");
                let select = std::env::var("ONY_SCREENSHOT_SQL_SELECT").ok().map(|s| s.replace("\\n", "\n"));
                // Wait up to ten seconds for the connection and its list.
                for _ in 0..100 {
                    let ran = window.update(cx, |_, window, cx| {
                        view.update(cx, |w, cx| w.run_sql_for_screenshot(&sql, select.as_deref(), window, cx))
                    })?;
                    if ran {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                }
            }
            if let Ok(keys) = std::env::var("ONY_SCREENSHOT_KEYS") {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                // Keystroke::parse wants text that lives as long as the program; this is
                // read once, in a screenshot run.
                let keys: &'static str = Box::leak(keys.into_boxed_str());
                for key in keys.split(',') {
                    let Ok(keystroke) = gpui_kit::Keystroke::parse(key.trim()) else { continue };
                    let handled = window.update(cx, |_, window, cx| window.dispatch_keystroke(keystroke, cx))?;
                    eprintln!("screenshot: key {key}: handled {handled}");
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                }
            }
            if let Some(text) = input {
                view.update(cx, |w, cx| w.type_into_active(&text.replace("\\n", "\r"), cx));
            }
            if let (Some(dir), Ok(script)) =
                (std::env::var_os("ONY_SCREENSHOT_RECORD"), std::env::var("ONY_SCREENSHOT_SCRIPT"))
            {
                record(window, view.clone(), PathBuf::from(dir), &script, cx).await?;
            }
            cx.background_executor().timer(Duration::from_millis(delay)).await;
            if save {
                view.update(cx, |w, cx| w.save_now(cx));
            }
            window.update(cx, |_, window, _| window.refresh())?;
            cx.background_executor().timer(Duration::from_millis(100)).await;
            // The last frame on screen may be old: a window in the background is not redrawn
            // until it is shown again, and animations (a dialog closing) only move on as frames
            // are drawn. Draw frames for half a second, then capture the last.
            for _ in 0..10 {
                window.update(cx, |_, window, cx| window.draw(cx).clear(cx))?;
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            let image = window.update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.render_to_image()
            })??;
            image.save(&path)?;
            eprintln!("screenshot: {} ({}x{})", path.display(), image.width(), image.height());
            Ok(())
        }
        .await;
        if let Err(e) = result {
            eprintln!("screenshot failed: {e:#}");
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}
