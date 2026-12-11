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

/// Shows a page of the settings window (0 to 3), for the screenshot tool.
#[allow(dead_code)]
pub fn set_page(index: usize, cx: &mut App) {
    let Some(handle) = cx.try_global::<Open>().and_then(|o| o.0) else { return };
    let page = [Page::General, Page::Terminal, Page::Saving, Page::Tools].get(index).copied().unwrap_or(Page::General);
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
    Tools,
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
    fn new(window: &mut Window, cx: &mut Context<Self>) -> SettingsView {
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
        let mut view = SettingsView { page: Page::General, scrollback, tools: Vec::new(), _subs: subs };
        for tool in Prefs::global(cx).external_tools() {
            view.add_row(tool, window, cx);
        }
        view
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
        let appearance = p.appearance();
        let appearances = vec![
            ("system".to_owned(), t("Ony.Settings.Appearance.System").to_owned()),
            ("light".to_owned(), t("Ony.Settings.Appearance.Light").to_owned()),
            ("dark".to_owned(), t("Ony.Settings.Appearance.Dark").to_owned()),
        ];
        let shown_appearance =
            appearances.iter().find(|(v, _)| *v == appearance).map(|(_, l)| l.clone()).unwrap_or_default();
        let ui_theme = p.ui_theme();
        // The Material themes, then the palette pairs.
        let mut ui_themes: Vec<(String, String)> =
            crate::theme::themes().into_iter().map(|(v, n)| (v.to_owned(), n)).collect();
        ui_themes.push((String::new(), String::new()));
        ui_themes.extend(crate::theme::palettes().into_iter().map(|(v, n)| (v.to_owned(), n)));
        let palette = crate::theme::is_palette(&ui_theme);
        let shown_theme = ui_themes.iter().find(|(v, _)| *v == ui_theme).map(|(_, l)| l.clone()).unwrap_or_default();
        let ui_contrast = p.ui_contrast();
        let contrasts = vec![
            ("standard".to_owned(), t("Ony.Settings.Contrast.Standard").to_owned()),
            ("medium".to_owned(), t("Ony.Settings.Contrast.Medium").to_owned()),
            ("high".to_owned(), t("Ony.Settings.Contrast.High").to_owned()),
        ];
        let shown_contrast =
            contrasts.iter().find(|(v, _)| *v == ui_contrast).map(|(_, l)| l.clone()).unwrap_or_default();
        let reopen = if p.reopen_switches_to_tab() { "switch" } else { "new" }.to_owned();
        let reopen_options = vec![
            ("new".to_owned(), t("Settings.ReopenOpenConnection.NewTab").to_owned()),
            ("switch".to_owned(), t("Settings.ReopenOpenConnection.SwitchToTab").to_owned()),
        ];
        let reopen_shown =
            reopen_options.iter().find(|(v, _)| *v == reopen).map(|(_, l)| l.clone()).unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap_4()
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
            .child(row(
                t("Settings.Appearance"),
                choice("appearance", shown_appearance, appearances, appearance, |v, window, cx| {
                    let v = v.to_owned();
                    Prefs::update(cx, |p| p.set("appearance", v));
                    crate::app::apply_appearance(Some(window), cx);
                }),
                None,
                cx,
            ))
            .child(row(
                t("Ony.Settings.Theme"),
                choice("ui-theme", shown_theme, ui_themes, ui_theme, |v, window, cx| {
                    let v = v.to_owned();
                    Prefs::update(cx, |p| p.set("uiTheme", v));
                    crate::app::apply_appearance(Some(window), cx);
                }),
                Some(t("Ony.Settings.ThemeNote")),
                cx,
            ))
            .child(row(
                t("Ony.Settings.Contrast"),
                choice("ui-contrast", shown_contrast, contrasts, ui_contrast, |v, window, cx| {
                    let v = v.to_owned();
                    Prefs::update(cx, |p| p.set("uiContrast", v));
                    crate::app::apply_appearance(Some(window), cx);
                }),
                palette.then(|| t("Ony.Settings.ContrastPaletteNote")),
                cx,
            ))
            .child(row("", toggle("show-protocol", t("Settings.ShowProtocol"), "showProtocol", false, cx), None, cx))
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
            (Page::Tools, t("Settings.Tools")),
        ];
        let body = match self.page {
            Page::General => self.render_general(cx),
            Page::Terminal => self.render_terminal(cx),
            Page::Saving => self.render_saving(cx),
            Page::Tools => self.render_tools(cx),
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
