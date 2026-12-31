// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The settings window, mRemoteNXT's (`SettingsView.swift`) for what Ony has so far:
//! appearance and language, the terminal, saving, and the external tools. Every change is
//! written at once and open windows follow it. RDP and VNC settings come with those phases;
//! their values in `preferences.json` are kept meanwhile.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::FontWeight;
use gpui_kit::*;

use crate::prefs::{ExternalTool, Prefs};
use crate::strings::{t, tf};

/// The one settings window, while it is open.
#[derive(Default)]
struct Open(Option<WindowHandle<gpui_kit::base::Root>>);

impl Global for Open {}

/// Shows the settings window, bringing it forward when it is open.
pub fn show(cx: &mut App) {
    if let Some(handle) = cx.try_global::<Open>().and_then(|o| o.0) {
        if handle.update(cx, |_, window, _| window.activate_window()).is_ok() {
            return;
        }
    }
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions { title: Some(t("Settings.Title").into()), ..Default::default() }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(720.), px(560.)), cx))),
        ..Default::default()
    };
    let task = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| SettingsView::new(window, cx)));
    cx.spawn(async move |cx| {
        if let Ok((handle, _)) = task.await {
            cx.update(|cx| cx.set_global(Open(handle.downcast())));
        }
    })
    .detach();
}

/// The settings window, for the screenshot tool.
#[allow(dead_code)]
pub fn handle(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<Open>().and_then(|o| o.0).map(Into::into)
}

/// Shows a page of the settings window (0 to 5), for the screenshot tool.
#[allow(dead_code)]
pub fn set_page(index: usize, cx: &mut App) {
    let Some(handle) = cx.try_global::<Open>().and_then(|o| o.0) else { return };
    let page = [Page::General, Page::Terminal, Page::Saving, Page::Security, Page::Tools, Page::Advanced]
        .get(index)
        .copied()
        .unwrap_or(Page::General);
    let _ = handle.update(cx, |root, _, cx| {
        if let Ok(view) = root.view().clone().downcast::<SettingsView>() {
            view.update(cx, |v, cx| {
                v.page = page;
                cx.notify();
            });
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Terminal,
    Saving,
    Security,
    Tools,
    Advanced,
}

struct ToolRow {
    id: String,
    name: Entity<InputState>,
    command: Entity<InputState>,
}

pub struct SettingsView {
    page: Page,
    scrollback: Entity<InputState>,
    tools: Vec<ToolRow>,
    /// The shortcut waiting for its new keys, by preference.
    recording: Option<&'static str>,
    _subs: Vec<Subscription>,
}

/// A row: label on the left, the control, and a note under it.
fn row(label: impl Into<SharedString>, control: impl IntoElement, note: Option<&str>, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().w(px(220.)).flex_none().text_sm().child(label.into()))
                .child(div().flex_1().min_w_0().max_w(px(320.)).child(control)),
        )
        .when_some(note, |d, n| {
            d.child(
                div()
                    .pl(px(232.))
                    .pr_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_normal()
                    .child(n.to_owned()),
            )
        })
}

/// A checkbox bound to a boolean preference.
fn toggle(id: &'static str, label: &str, key: &'static str, default: bool, cx: &App) -> impl IntoElement {
    let on = Prefs::global(cx).bool(key, default);
    Checkbox::new(id).label(label.to_owned()).checked(on).on_click(move |checked: &bool, _, cx| {
        let v = *checked;
        Prefs::update(cx, |p| p.set(key, v));
    })
}

/// A menu button listing values; `apply` runs on the one chosen. An empty value is a
/// separator.
/// A time in milliseconds as Settings shows it: "250 ms", "1.5 s", "2 s".
fn seconds(ms: u64) -> String {
    if ms < 1000 {
        tf("Ony.Settings.Milliseconds", &[&ms.to_string()])
    } else if ms.is_multiple_of(1000) {
        tf("Ony.Settings.Seconds", &[&(ms / 1000).to_string()])
    } else {
        tf("Ony.Settings.Seconds", &[&format!("{:.1}", ms as f64 / 1000.)])
    }
}

/// A new seed for the music, 1 to 999999 and never `now`: short enough to read and to tell
/// apart, so that a piece someone likes can be told by its number.
fn new_seed(now: u64) -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    let seed = 1 + h.finish() % 999_999;
    if seed == now {
        seed % 999_999 + 1
    } else {
        seed
    }
}

/// The name a mood is shown by.
fn mood_label(mood: ony_sound::Mood) -> &'static str {
    match mood {
        ony_sound::Mood::Calm => "Ony.Settings.MusicMood.Calm",
        ony_sound::Mood::Focus => "Ony.Settings.MusicMood.Focus",
        ony_sound::Mood::Night => "Ony.Settings.MusicMood.Night",
    }
}

/// The name a style is shown by.
fn style_label(style: ony_sound::Style) -> &'static str {
    match style {
        ony_sound::Style::Chip => "Ony.Settings.SoundStyle.Chip",
        ony_sound::Style::Soft => "Ony.Settings.SoundStyle.Soft",
        ony_sound::Style::Typewriter => "Ony.Settings.SoundStyle.Typewriter",
    }
}

fn choice(
    id: &'static str,
    shown: String,
    options: Vec<(String, String)>,
    current: String,
    apply: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let apply = std::rc::Rc::new(apply);
    let long = options.len() > 12;
    Button::new(id).outline().small().label(shown).dropdown_menu(
        move |mut menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            if long {
                // The 20 themes: the menu scrolls rather than running off the window.
                menu = menu.max_h(px(380.)).scrollable(true);
            }
            for (value, label) in &options {
                if value.is_empty() {
                    menu = menu.separator();
                    continue;
                }
                let (value, apply) = (value.clone(), apply.clone());
                menu = menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(*value == current)
                        .on_click(move |_, window, cx| apply(&value, window, cx)),
                );
            }
            menu
        },
    )
}

impl SettingsView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> SettingsView {
        let mut subs = Vec::new();
        let scrollback = cx.new(|cx| InputState::new(window, cx));
        let lines = Prefs::global(cx).scrollback_lines().to_string();
        scrollback.update(cx, |s, cx| s.set_value(lines, window, cx));
        subs.push(cx.subscribe(&scrollback, |_, state, e: &InputEvent, cx| {
            if let InputEvent::Change = e {
                if let Ok(n) = state.read(cx).value().trim().parse::<u64>() {
                    Prefs::update(cx, |p| p.set("scrollbackLines", n.min(1_000_000)));
                }
            }
        }));
        subs.push(cx.observe_global::<Prefs>(|_, cx| cx.notify()));
        // Settings' Play stops when the window closes: the music it started is not left playing.
        subs.push(cx.on_release(|_, cx| crate::term_sound::set_preview(false, cx)));
        // While a shortcut is being recorded, the keys pressed are its, before anything
        // else in the window takes them (Cmd-W would close it).
        let me = cx.entity().downgrade();
        let this_window = window.window_handle();
        subs.push(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != this_window {
                return;
            }
            let _ = me.update(cx, |v, cx| {
                if v.record(&event.keystroke, cx) {
                    cx.stop_propagation();
                }
            });
        }));
        let mut view =
            SettingsView { page: Page::General, scrollback, tools: Vec::new(), recording: None, _subs: subs };
        for tool in Prefs::global(cx).external_tools() {
            view.add_row(tool, window, cx);
        }
        view
    }

    /// For tests: records the shortcut kept in `pref`, as clicking its button does.
    #[cfg(test)]
    pub(crate) fn start_recording(&mut self, pref: &'static str) {
        self.recording = Some(pref);
    }

    /// A key pressed while a shortcut is recorded: Esc gives up, Delete (Backspace) sets
    /// none, a key with Control, Option, Command or Fn (or a function key) is the new one;
    /// other keys are ignored. True when the key was taken.
    fn record(&mut self, k: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(pref) = self.recording else { return false };
        if k.is_modifier_key() {
            return false;
        }
        let plain = !k.modifiers.modified();
        if plain && k.key == "escape" {
            self.recording = None;
        } else if plain && (k.key == "backspace" || k.key == "delete") {
            self.recording = None;
            Prefs::update(cx, |p| p.set(pref, ""));
        } else if crate::shortcuts::usable(k) {
            self.recording = None;
            let text = crate::shortcuts::text(k);
            Prefs::update(cx, |p| p.set(pref, text));
        }
        cx.notify();
        true
    }

    /// The terminals' nested tabs and splits: one row each, the note on the first.
    fn terminal_shortcut_rows(&self, cx: &mut Context<Self>) -> Vec<Div> {
        use crate::shortcuts::*;
        let rows: [(&str, &'static Shortcut); 11] = [
            ("Ony.Terminal.NewTab", &NEW_TERMINAL_TAB),
            ("Ony.Terminal.SplitLeft", &SPLIT_LEFT),
            ("Ony.Terminal.SplitRight", &SPLIT_RIGHT),
            ("Ony.Terminal.SplitUp", &SPLIT_UP),
            ("Ony.Terminal.SplitDown", &SPLIT_DOWN),
            ("Ony.Terminal.FocusLeft", &FOCUS_LEFT),
            ("Ony.Terminal.FocusRight", &FOCUS_RIGHT),
            ("Ony.Terminal.FocusUp", &FOCUS_UP),
            ("Ony.Terminal.FocusDown", &FOCUS_DOWN),
            ("Ony.Terminal.NextTab", &NEXT_NESTED),
            ("Ony.Terminal.PreviousTab", &PREVIOUS_NESTED),
        ];
        rows.into_iter()
            .enumerate()
            .map(|(i, (label, shortcut))| {
                let note = if i == 0 { t("Ony.Settings.TerminalShortcutsNote") } else { "" };
                self.shortcut_row(t(label), shortcut, note, cx)
            })
            .collect()
    }

    /// A shortcut's row: what it is now (a click records a new one) and Default.
    fn shortcut_row(
        &self,
        label: &str,
        shortcut: &'static crate::shortcuts::Shortcut,
        note: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let recording = self.recording == Some(shortcut.pref);
        let now = crate::shortcuts::current(shortcut, cx);
        let shown = if recording { t("Ony.Shortcut.Press").to_owned() } else { crate::shortcuts::display(&now) };
        let control = div()
            .flex()
            .items_center()
            .gap_2()
            .child(Button::new(shortcut.pref).outline().small().when(recording, |b| b.primary()).label(shown).on_click(
                cx.listener(move |v, _, _, cx| {
                    v.recording = if v.recording == Some(shortcut.pref) { None } else { Some(shortcut.pref) };
                    cx.notify();
                }),
            ))
            .when(now != shortcut.default, |d| {
                d.child(
                    Button::new(SharedString::from(format!("{}-default", shortcut.pref)))
                        .ghost()
                        .small()
                        .label(t("Ony.Shortcut.Default"))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.recording = None;
                            Prefs::update(cx, |p| p.remove(shortcut.pref));
                        })),
                )
            });
        row(label.to_owned(), control, Some(note).filter(|n| !n.is_empty()), cx)
    }

    fn add_row(&mut self, tool: ExternalTool, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(t("Settings.ToolNamePlaceholder")));
        let command = cx.new(|cx| InputState::new(window, cx).placeholder(t("Settings.ToolCommandPlaceholder")));
        name.update(cx, |s, cx| s.set_value(tool.name.clone(), window, cx));
        command.update(cx, |s, cx| s.set_value(tool.command_line.clone(), window, cx));
        for input in [&name, &command] {
            self._subs.push(cx.subscribe(input, |this, _, e: &InputEvent, cx| {
                if let InputEvent::Change = e {
                    this.store_tools(cx);
                }
            }));
        }
        self.tools.push(ToolRow { id: tool.id, name, command });
    }

    fn store_tools(&self, cx: &mut Context<Self>) {
        let tools: Vec<ExternalTool> = self
            .tools
            .iter()
            .map(|r| ExternalTool {
                id: r.id.clone(),
                name: r.name.read(cx).value().to_string(),
                command_line: r.command.read(cx).value().to_string(),
            })
            .collect();
        Prefs::update(cx, |p| p.set_external_tools(&tools));
    }

    fn render_general(&self, cx: &mut Context<Self>) -> Div {
        let p = Prefs::global(cx);
        let choice_now = p.language_choice();
        let mut languages = vec![(ony_i18n::AUTO.to_owned(), t("Language.Auto").to_owned())];
        languages.extend(ony_i18n::languages().into_iter().map(|l| (l.to_owned(), ony_i18n::display_name(l))));
        let shown = languages.iter().find(|(v, _)| *v == choice_now).map(|(_, l)| l.clone()).unwrap_or_default();
        let reopen = if p.reopen_switches_to_tab() { "switch" } else { "new" }.to_owned();
        let reopen_options = vec![
            ("new".to_owned(), t("Settings.ReopenOpenConnection.NewTab").to_owned()),
            ("switch".to_owned(), t("Settings.ReopenOpenConnection.SwitchToTab").to_owned()),
        ];
        let reopen_shown =
            reopen_options.iter().find(|(v, _)| *v == reopen).map(|(_, l)| l.clone()).unwrap_or_default();
        let switcher_now = p.switcher_tabs().to_string();
        let switcher_options: Vec<(String, String)> = [
            ("2", "Ony.Settings.Switcher.Two"),
            ("3", "Ony.Settings.Switcher.Three"),
            ("0", "Ony.Settings.Switcher.Off"),
        ]
        .iter()
        .map(|(v, k)| (v.to_string(), t(k).to_owned()))
        .collect();
        let switcher_shown =
            switcher_options.iter().find(|(v, _)| *v == switcher_now).map(|(_, l)| l.clone()).unwrap_or_default();
        // The keyboard layout of RDP sessions: Automatic, then the Windows layouts by name.
        let layout_now = ony_rdp::keys::LayoutChoice::parse(&p.rdp_keyboard_layout())
            .unwrap_or(ony_rdp::keys::LayoutChoice::Automatic)
            .value();
        let mut layouts: Vec<(String, String)> = ony_rdp::keys::WINDOWS_LAYOUTS
            .iter()
            .map(|(klid, name)| (ony_rdp::keys::LayoutChoice::Layout(*klid).value(), (*name).to_owned()))
            .collect();
        layouts.sort_by(|a, b| a.1.cmp(&b.1));
        // An empty value is a separator in `choice`.
        let mut layout_options =
            vec![("auto".to_owned(), t("Ony.Keyboard.Automatic").to_owned()), (String::new(), String::new())];
        layout_options.extend(layouts);
        let layout_shown =
            layout_options.iter().find(|(v, _)| *v == layout_now).map(|(_, l)| l.clone()).unwrap_or_default();
        let appearance = p.appearance();
        let appearances: Vec<(String, String)> = crate::theme::APPEARANCES
            .iter()
            .map(|a| (a.to_string(), t(&format!("Ony.Settings.Appearance.{a}")).to_owned()))
            .collect();
        let appearance_shown =
            appearances.iter().find(|(v, _)| *v == appearance).map(|(_, l)| l.clone()).unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(row(
                t("Ony.Settings.Appearance"),
                choice("appearance", appearance_shown, appearances, appearance, |v, _, cx| {
                    let v = v.to_owned();
                    Prefs::update(cx, |p| p.set("appearance", v.clone()));
                    crate::theme::apply(None, cx);
                    cx.refresh_windows();
                }),
                None,
                cx,
            ))
            .child(row(
                t("Settings.LanguagePicker"),
                choice("language", shown, languages, choice_now, |v, _, cx| {
                    let v = v.to_owned();
                    Prefs::update(cx, |p| p.set("languageChoice", v.clone()));
                    ony_i18n::set_language(&v);
                    crate::app::set_menus(cx);
                    cx.refresh_windows();
                }),
                None,
                cx,
            ))
            .child(row("", toggle("show-protocol", t("Settings.ShowProtocol"), "showProtocol", false, cx), None, cx))
            .child(row(
                "",
                toggle("open-saved-folders", t("Ony.Settings.OpenSavedFolders"), "openSavedFolders", false, cx),
                Some(t("Ony.Settings.OpenSavedFoldersNote")),
                cx,
            ))
            .child(row(
                "",
                toggle("restore-windows", t("Settings.RestoreWindows"), "restoreWindows", true, cx),
                Some(t("Settings.RestoreWindowsNote")),
                cx,
            ))
            .child(row(
                "",
                toggle(
                    "quit-after-last-window",
                    t("Ony.Settings.QuitAfterLastWindow"),
                    "quitAfterLastWindowClosed",
                    true,
                    cx,
                ),
                Some(t("Ony.Settings.QuitAfterLastWindowNote")),
                cx,
            ))
            .child(row(
                "",
                toggle("restore-sessions", t("Settings.RestoreSessions"), "restoreSessions", true, cx),
                None,
                cx,
            ))
            .child(row(
                t("Settings.ReopenOpenConnection"),
                choice("reopen", reopen_shown, reopen_options, reopen, |v, _, cx| {
                    let on = v == "switch";
                    Prefs::update(cx, |p| p.set("reopenSwitchesToTab", on));
                }),
                None,
                cx,
            ))
            .child(row(
                "",
                toggle(
                    "cmd-w",
                    if cfg!(target_os = "macos") {
                        t("Settings.CommandWClosesTab")
                    } else {
                        t("Ony.Settings.CtrlShiftWClosesTab")
                    },
                    "commandWClosesTab",
                    true,
                    cx,
                ),
                None,
                cx,
            ))
            .child(row(
                "",
                toggle("rdp-keep-awake", t("Ony.Settings.KeepRemoteAwake"), "rdpKeepAwake", false, cx),
                Some(t("Ony.Settings.KeepRemoteAwakeNote")),
                cx,
            ))
            .child(row(
                "",
                toggle(
                    "rdp-color-depth",
                    t("Ony.Settings.RdpUseConnectionColorDepth"),
                    "rdpUseConnectionColorDepth",
                    false,
                    cx,
                ),
                Some(t("Ony.Settings.RdpUseConnectionColorDepthNote")),
                cx,
            ))
            .child(row(
                t("Ony.Settings.RdpKeyboardLayout"),
                choice("rdp-keyboard-layout", layout_shown, layout_options, layout_now, |v, _, cx| {
                    let v = v.to_owned();
                    Prefs::update(cx, |p| p.set("rdpKeyboardLayout", v.clone()));
                }),
                Some(t("Ony.Settings.RdpKeyboardLayoutNote")),
                cx,
            ))
            .child(row(
                "",
                toggle("vnc-clipboard", t("Settings.VNCClipboard"), "vncClipboard", true, cx),
                Some(t("Ony.Settings.VNCClipboardNote")),
                cx,
            ))
            .child(row(
                t("Ony.Settings.Switcher"),
                choice("switcher-tabs", switcher_shown, switcher_options, switcher_now, |v, _, cx| {
                    let n: u64 = v.parse().unwrap_or(2);
                    Prefs::update(cx, |p| p.set("switcherTabs", n));
                }),
                Some(t("Ony.Settings.SwitcherNote")),
                cx,
            ))
            .child(self.shortcut_row(
                t("Ony.Settings.CloseTabShortcut"),
                &crate::shortcuts::CLOSE_TAB,
                t("Ony.Settings.CloseTabShortcutNote"),
                cx,
            ))
            .child(self.shortcut_row(
                t("Ony.Settings.ReconnectShortcut"),
                &crate::shortcuts::RECONNECT,
                t("Ony.Settings.ReconnectShortcutNote"),
                cx,
            ))
            .children(self.terminal_shortcut_rows(cx))
            .child(row(
                "",
                toggle("save-db-queries", t("Ony.Settings.SaveDbQueries"), "saveDbQueries", true, cx),
                Some(t("Ony.Settings.SaveDbQueriesNote")),
                cx,
            ))
    }

    /// Settings few need: for now, how Quick Connect scans a network.
    fn render_advanced(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Settings.ScanHeading")))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(t("Ony.Settings.ScanHeadingNote")))
            .child(self.render_scan_pace(cx))
    }

    /// How a network typed into Quick Connect is scanned: how long each address is given,
    /// and how many are tried at once. Slow or guarded networks -- a VPN, a firewall that
    /// drops a burst -- need a longer time and fewer at once.
    fn render_scan_pace(&self, cx: &mut Context<Self>) -> Div {
        let pace = Prefs::global(cx).scan_pace();
        let ms = pace.timeout.as_millis() as u64;
        let mut timeouts: Vec<(String, String)> =
            [250u64, 500, 1000, 1500, 2000, 3000, 5000, 10000].iter().map(|m| (m.to_string(), seconds(*m))).collect();
        if !timeouts.iter().any(|(v, _)| *v == ms.to_string()) {
            timeouts.push((ms.to_string(), seconds(ms)));
        }
        let mut counts: Vec<(String, String)> =
            [1usize, 4, 8, 16, 32, 64, 128].iter().map(|n| (n.to_string(), n.to_string())).collect();
        if !counts.iter().any(|(v, _)| *v == pace.at_once.to_string()) {
            counts.push((pace.at_once.to_string(), pace.at_once.to_string()));
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(row(
                t("Ony.Settings.ScanTimeout"),
                choice("scan-timeout", seconds(ms), timeouts, ms.to_string(), |v, _, cx| {
                    let m: u64 = v.parse().unwrap_or(3000);
                    Prefs::update(cx, |p| p.set("scanTimeoutMs", m));
                }),
                Some(t("Ony.Settings.ScanTimeoutNote")),
                cx,
            ))
            .child(row(
                t("Ony.Settings.ScanAtOnce"),
                choice("scan-at-once", pace.at_once.to_string(), counts, pace.at_once.to_string(), |v, _, cx| {
                    let n: u64 = v.parse().unwrap_or(16);
                    Prefs::update(cx, |p| p.set("scanConnectionsAtOnce", n));
                }),
                Some(t("Ony.Settings.ScanAtOnceNote")),
                cx,
            ))
    }

    fn render_terminal(&self, cx: &mut Context<Self>) -> Div {
        let p = Prefs::global(cx);
        let theme = p.terminal_theme();
        let themes: Vec<(String, String)> =
            ony_term::THEME_NAMES.iter().map(|n| (n.to_string(), n.to_string())).collect();
        let size = p.terminal_font_size() as i64;
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(row(
                t("Settings.TerminalTheme"),
                choice("theme", theme.clone(), themes, theme, |v, _, cx| {
                    let v = v.to_owned();
                    Prefs::update(cx, |p| p.set("terminalTheme", v));
                }),
                None,
                cx,
            ))
            .child(row(
                tf("Settings.TerminalFontSize", &[&size.to_string()]),
                div()
                    .flex()
                    .gap_1()
                    .child(Button::new("font-smaller").small().outline().icon(IconName::Minus).on_click(|_, _, cx| {
                        Prefs::update(cx, |p| {
                            let s = (p.terminal_font_size() as f64 - 1.0).max(crate::prefs::MIN_FONT);
                            p.set("terminalFontSize", s)
                        })
                    }))
                    .child(Button::new("font-larger").small().outline().icon(IconName::Plus).on_click(|_, _, cx| {
                        Prefs::update(cx, |p| {
                            let s = (p.terminal_font_size() as f64 + 1.0).min(crate::prefs::MAX_FONT);
                            p.set("terminalFontSize", s)
                        })
                    })),
                None,
                cx,
            ))
            .child(row(
                t("Settings.Scrollback"),
                div().w(px(140.)).child(Input::new(&self.scrollback).small()),
                Some(t("Settings.ScrollbackNote")),
                cx,
            ))
            .when(cfg!(target_os = "macos"), |d| {
                d.child(row(
                    "",
                    toggle("option-meta", t("Settings.OptionAsMeta"), "optionAsMetaKey", false, cx),
                    Some(t("Settings.OptionAsMetaNote")),
                    cx,
                ))
            })
            .child(row(
                "",
                toggle("copy-on-select", t("Ony.Settings.CopyOnSelect"), "copyOnSelect", false, cx),
                None,
                cx,
            ))
            .child(row(
                "",
                toggle("tab-title", t("Settings.UpdateTabTitleFromTerminal"), "updateTabTitleFromTerminal", true, cx),
                None,
                cx,
            ))
            .child(row(
                "",
                toggle("close-on-end", t("Ony.Settings.CloseTabOnDisconnect"), "closeTabOnDisconnect", false, cx),
                None,
                cx,
            ))
            .child(self.render_sound(cx))
    }

    /// Settings › Terminal › Sound. Everything is off until turned on.
    fn render_sound(&self, cx: &mut Context<Self>) -> Div {
        let p = Prefs::global(cx);
        let on = p.sound_effects();
        let style = p.sound_style();
        let styles: Vec<(String, String)> =
            ony_sound::Style::ALL.iter().map(|s| (s.key().to_owned(), t(style_label(*s)).to_owned())).collect();
        let music = p.music();
        let mood = p.music_mood();
        let moods: Vec<(String, String)> =
            ony_sound::Mood::ALL.iter().map(|m| (m.key().to_owned(), t(mood_label(*m)).to_owned())).collect();
        let music_volume = (p.music_volume() * 100.0).round() as u32;
        let volume = (p.sound_effects_volume() * 100.0).round() as u32;
        let percent = |v: u32| tf("Ony.Settings.Percent", &[&v.to_string()]);
        let volumes: Vec<(String, String)> = (1..=10).map(|i| ((i * 10).to_string(), percent(i * 10))).collect();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .pt_2()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Settings.Sound").to_owned()))
            .child(row(
                "",
                toggle("sound-effects", t("Ony.Settings.SoundEffects"), "terminalSoundEffects", false, cx),
                Some(t("Ony.Settings.SoundEffectsNote")),
                cx,
            ))
            .when(on, |d| {
                d.child(row(
                    t("Ony.Settings.SoundStyle"),
                    choice(
                        "sound-style",
                        t(style_label(style)).to_owned(),
                        styles,
                        style.key().to_owned(),
                        |v, _, cx| {
                            let v = v.to_owned();
                            Prefs::update(cx, |p| p.set("terminalSoundStyle", v));
                        },
                    ),
                    None,
                    cx,
                ))
                .child(row(
                    t("Ony.Settings.SoundEffectsVolume"),
                    choice("sound-volume", percent(volume), volumes, volume.to_string(), |v, _, cx| {
                        let v = v.parse::<f64>().unwrap_or(50.0) / 100.0;
                        Prefs::update(cx, |p| p.set("terminalSoundEffectsVolume", v));
                    }),
                    None,
                    cx,
                ))
            })
            .child(row(
                "",
                toggle("music", t("Ony.Settings.Music"), "terminalMusic", false, cx),
                Some(t("Ony.Settings.MusicNote")),
                cx,
            ))
            .when(music, |d| {
                let volumes: Vec<(String, String)> =
                    (1..=10).map(|i| ((i * 10).to_string(), percent(i * 10))).collect();
                let seed = p.music_seed();
                let previewing = crate::term_sound::previewing(cx);
                d.child(row(
                    t("Ony.Settings.MusicMood"),
                    choice("music-mood", t(mood_label(mood)).to_owned(), moods, mood.key().to_owned(), |v, _, cx| {
                        let v = v.to_owned();
                        Prefs::update(cx, |p| p.set("terminalMusicMood", v));
                    }),
                    None,
                    cx,
                ))
                .child(row(
                    t("Ony.Settings.MusicSeed"),
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("music-seed")
                                .min_w(px(64.))
                                .text_sm()
                                .font_family(cx.theme().mono_font_family.clone())
                                .child(seed.to_string()),
                        )
                        .child(
                            Button::new("music-new-seed")
                                .small()
                                .outline()
                                .label(t("Ony.Settings.MusicNewSeed"))
                                .on_click(move |_, _, cx| {
                                    let seed = new_seed(seed);
                                    Prefs::update(cx, |p| p.set("terminalMusicSeed", seed));
                                }),
                        )
                        .child(
                            Button::new("music-preview")
                                .small()
                                .when(previewing, |b| b.primary())
                                .when(!previewing, |b| b.outline())
                                .label(t(if previewing { "Ony.Settings.MusicStop" } else { "Ony.Settings.MusicPlay" }))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    crate::term_sound::set_preview(!previewing, cx);
                                    cx.notify();
                                })),
                        ),
                    Some(t("Ony.Settings.MusicSeedNote")),
                    cx,
                ))
                .child(row(
                    t("Ony.Settings.MusicVolume"),
                    choice("music-volume", percent(music_volume), volumes, music_volume.to_string(), |v, _, cx| {
                        let v = v.parse::<f64>().unwrap_or(30.0) / 100.0;
                        Prefs::update(cx, |p| p.set("terminalMusicVolume", v));
                    }),
                    None,
                    cx,
                ))
            })
            .when(on || music, |d| {
                d.child(row(
                    "",
                    toggle(
                        "sound-only-active",
                        t("Ony.Settings.SoundOnlyWhileActive"),
                        "terminalSoundOnlyWhileActive",
                        true,
                        cx,
                    ),
                    Some(t("Ony.Settings.SoundOnlyWhileActiveNote")),
                    cx,
                ))
            })
    }

    fn render_saving(&self, cx: &mut Context<Self>) -> Div {
        let p = Prefs::global(cx);
        let minutes = p.autosave_minutes();
        let autosave: Vec<(String, String)> = [0u64, 1, 2, 5, 10, 15, 30, 60]
            .iter()
            .map(|m| {
                let label = if *m == 0 {
                    t("Settings.AutosaveOff").to_owned()
                } else {
                    tf("Settings.AutosaveMinutes", &[&m.to_string()])
                };
                (m.to_string(), label)
            })
            .collect();
        let shown = autosave
            .iter()
            .find(|(v, _)| *v == minutes.to_string())
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| minutes.to_string());
        let keep = p.backup_keep_count();
        let keeps: Vec<(String, String)> = [0usize, 3, 5, 10, 20, 50, 100]
            .iter()
            .map(|k| {
                let label = if *k == 0 {
                    t("Settings.BackupKeepOff").to_owned()
                } else {
                    tf("Settings.BackupKeepCount", &[&k.to_string()])
                };
                (k.to_string(), label)
            })
            .collect();
        let shown_keep = keeps
            .iter()
            .find(|(v, _)| *v == keep.to_string())
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| keep.to_string());
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(row(
                t("Settings.Autosave"),
                choice("autosave", shown, autosave, minutes.to_string(), |v, _, cx| {
                    let m: u64 = v.parse().unwrap_or(0);
                    Prefs::update(cx, |p| p.set("autosaveMinutes", m));
                }),
                Some(t("Settings.AutosaveNote")),
                cx,
            ))
            .child(row(
                t("Settings.BackupKeep"),
                choice("backups", shown_keep, keeps, keep.to_string(), |v, _, cx| {
                    let k: u64 = v.parse().unwrap_or(10);
                    Prefs::update(cx, |p| p.set("backupKeepCount", k));
                }),
                Some(t("Settings.BackupKeepNote")),
                cx,
            ))
    }

    fn render_security(&self, cx: &mut Context<Self>) -> Div {
        let prefs = Prefs::global(cx);
        let lock = prefs.lock_after_minutes();
        let lock_options: Vec<(String, String)> = crate::security::LOCK_CHOICES
            .iter()
            .map(|&m| {
                (
                    m.to_string(),
                    if m == 0 {
                        t("Ony.Settings.Never").to_owned()
                    } else {
                        tf("Ony.Settings.Minutes", &[&m.to_string()])
                    },
                )
            })
            .collect();
        let lock_shown = lock_options
            .iter()
            .find(|(v, _)| *v == lock.to_string())
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| tf("Ony.Settings.Minutes", &[&lock.to_string()]));
        let clear = prefs.clipboard_clear_seconds();
        let clear_options: Vec<(String, String)> = crate::security::CLEAR_CHOICES
            .iter()
            .map(|&s| {
                (
                    s.to_string(),
                    if s == 0 {
                        t("Ony.Settings.Never").to_owned()
                    } else {
                        tf("Ony.Settings.AfterSeconds", &[&s.to_string()])
                    },
                )
            })
            .collect();
        let clear_shown = clear_options
            .iter()
            .find(|(v, _)| *v == clear.to_string())
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| tf("Ony.Settings.AfterSeconds", &[&clear.to_string()]));
        let sleep_label =
            if cfg!(target_os = "macos") { t("Ony.Settings.LockOnScreenLock") } else { t("Ony.Settings.LockOnSleep") };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(row(
                t("Ony.Settings.LockAfter"),
                choice("lock-after", lock_shown, lock_options, lock.to_string(), |v, _, cx| {
                    let m: u64 = v.parse().unwrap_or(15);
                    Prefs::update(cx, |p| p.set("lockAfterMinutes", m));
                }),
                Some(t("Ony.Settings.LockAfterNote")),
                cx,
            ))
            .child(row("", toggle("lock-screen", sleep_label, "lockOnScreenLock", true, cx), None, cx))
            .child(row(
                t("Ony.Settings.ClipboardClear"),
                choice("clipboard-clear", clear_shown, clear_options, clear.to_string(), |v, _, cx| {
                    let s: u64 = v.parse().unwrap_or(30);
                    Prefs::update(cx, |p| p.set("clipboardClearSeconds", s));
                }),
                Some(t("Ony.Settings.ClipboardClearNote")),
                cx,
            ))
            .child({
                let hide = prefs.hide_from_capture();
                let options: Vec<(String, String)> = ["shown", "always", "never"]
                    .iter()
                    .map(|v| (v.to_string(), t(&format!("Ony.Settings.HideCapture.{v}")).to_owned()))
                    .collect();
                let shown = options.iter().find(|(v, _)| *v == hide).map(|(_, l)| l.clone()).unwrap_or_default();
                row(
                    t("Ony.Settings.HideCapture"),
                    choice("hide-capture", shown, options, hide, |v, _, cx| {
                        let v = v.to_owned();
                        Prefs::update(cx, |p| p.set("hideFromCapture", v));
                        cx.refresh_windows();
                    }),
                    Some(t("Ony.Settings.HideCaptureNote")),
                    cx,
                )
            })
            .child(row(
                "",
                {
                    let on = Prefs::global(cx).use_keychain();
                    let label = if cfg!(target_os = "macos") {
                        t("Ony.Settings.UseKeychain")
                    } else {
                        t("Ony.Settings.UseSecretStore")
                    };
                    Checkbox::new("use-keychain").label(label.to_owned()).checked(on).on_click(
                        |checked: &bool, _, cx| {
                            let on = *checked;
                            Prefs::update(cx, |p| p.set("useKeychain", on));
                            ony_platform::secrets::set_enabled(on);
                        },
                    )
                },
                Some(t("Ony.Settings.UseKeychainNote")),
                cx,
            ))
            .when(ony_platform::owner::available(), |d| {
                let on = Prefs::global(cx).unlock_with_owner();
                let store = ony_platform::secrets::enabled();
                d.child(row(
                    "",
                    Checkbox::new("touch-id")
                        .label(t("Ony.Settings.TouchId").to_owned())
                        .checked(on && store)
                        .disabled(!store)
                        .on_click(|checked: &bool, _, cx| {
                            let on = *checked;
                            Prefs::update(cx, |p| p.set("unlockWithTouchId", on));
                            crate::startup::set_owner_gate(on);
                        }),
                    Some(t("Ony.Settings.TouchIdNote")),
                    cx,
                ))
            })
            .child(row(
                t("Settings.MasterPassword"),
                Button::new("change-master").small().outline().label(t("Settings.MasterPasswordChange")).on_click(
                    |_, _, cx| {
                        // The frontmost file's window, as mRemoteNXT's setting applies to it.
                        if let Some((handle, ws)) = crate::app::workspaces(cx).into_iter().last() {
                            let _ = handle.update(cx, |_, window, cx| {
                                window.activate_window();
                                ws.update(cx, |w, cx| w.ask_change_password(window, cx));
                            });
                        }
                    },
                ),
                Some(t("Ony.Settings.MasterPasswordNote")),
                cx,
            ))
    }

    fn render_tools(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(t("Settings.ToolsMacros")))
            .children(self.tools.iter().enumerate().map(|(i, r)| {
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(div().w(px(160.)).child(Input::new(&r.name).small()))
                    .child(div().flex_1().child(Input::new(&r.command).small()))
                    .child(
                        Button::new(("tool-delete", i))
                            .small()
                            .ghost()
                            .icon(IconName::Delete)
                            .tooltip(t("Settings.ToolDelete"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if i < this.tools.len() {
                                    this.tools.remove(i);
                                    this.store_tools(cx);
                                    cx.notify();
                                }
                            })),
                    )
            }))
            .child(div().child(
                Button::new("tool-add").small().outline().icon(IconName::Plus).label(t("Settings.ToolAdd")).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.add_row(ExternalTool::new("", ""), window, cx);
                        this.store_tools(cx);
                        cx.notify();
                    }),
                ),
            ))
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pages = [
            (Page::General, t("Settings.Appearance")),
            (Page::Terminal, t("Settings.Page.Terminal")),
            (Page::Saving, t("Settings.Page.Saving")),
            (Page::Security, t("Ony.Settings.Page.Security")),
            (Page::Tools, t("Settings.Tools")),
            (Page::Advanced, t("Ony.Settings.Page.Advanced")),
        ];
        let body = match self.page {
            Page::General => self.render_general(cx),
            Page::Terminal => self.render_terminal(cx),
            Page::Saving => self.render_saving(cx),
            Page::Security => self.render_security(cx),
            Page::Tools => self.render_tools(cx),
            Page::Advanced => self.render_advanced(cx),
        };
        div()
            .size_full()
            .flex()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .w(px(170.))
                    .h_full()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .bg(cx.theme().sidebar)
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .children(pages.into_iter().enumerate().map(|(i, (page, label))| {
                        Button::new(("page", i))
                            .ghost()
                            .small()
                            .w_full()
                            .selected(self.page == page)
                            .label(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.page = page;
                                cx.notify();
                            }))
                    })),
            )
            .child(
                div()
                    .id("settings-body")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .p_4()
                    .overflow_y_scroll()
                    .child(body)
                    .child(Label::new("")),
            )
    }
}
