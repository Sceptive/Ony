// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The interface theme, one and fixed: Tokyo Night, in its dark and its light variant, chosen
//! by the system's appearance unless Settings picks one (see [`apply`]). Both are in `resources/theme/tokyo-night.json`, in
//! gpui-component's theme format; the colours are Tokyo Night's and Tokyo Night Light's by
//! enkia (MIT, https://github.com/enkia/tokyo-night-vscode-theme), a few of the light ones
//! darkened so that text on every surface is readable (see the contrast test below). The
//! interface is set in IBM Plex Mono, as the terminal is.
//!
//! The spacing, sizes and corners every view lays out with are in [`ui`].

use std::rc::Rc;

use gpui_kit::component::theme::{ThemeConfig, ThemeSet};
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode};
use gpui_kit::{App, Hsla, Window};

const THEMES: &str = include_str!("../../../resources/theme/tokyo-night.json");

/// The dark and the light theme from the file.
fn configs() -> (Rc<ThemeConfig>, Rc<ThemeConfig>) {
    let set: ThemeSet = serde_json::from_str(THEMES).expect("resources/theme/tokyo-night.json is a theme set");
    let mut dark = None;
    let mut light = None;
    for config in set.themes {
        if config.mode.is_dark() {
            dark = Some(Rc::new(config));
        } else {
            light = Some(Rc::new(config));
        }
    }
    (dark.expect("a dark theme"), light.expect("a light theme"))
}

/// Registers both variants and paints the one the system's appearance asks for. Call once,
/// after `gpui_kit::init` and the fonts.
pub fn install(cx: &mut App) {
    let (dark, light) = configs();
    Theme::update(cx, |t| {
        t.dark_theme = dark;
        t.light_theme = light;
    });
    apply(None, cx);
}

/// What Settings › Appearance can choose: as the system, light, or dark.
pub const APPEARANCES: [&str; 3] = ["system", "light", "dark"];

/// Paints the variant the `appearance` setting asks for: the system's, or the one chosen.
pub fn apply(window: Option<&mut Window>, cx: &mut App) {
    // No preferences loaded (as in tests): the system's.
    let chosen = cx.try_global::<crate::prefs::Prefs>().map_or_else(|| "system".to_owned(), |p| p.appearance());
    match chosen.as_str() {
        "light" => Theme::change(ThemeMode::Light, window, cx),
        "dark" => Theme::change(ThemeMode::Dark, window, cx),
        _ => Theme::sync_system_appearance(window, cx),
    }
}

/// The system switched between light and dark: the interface follows, unless Settings chose.
pub fn follow_system(window: &mut Window, cx: &mut App) {
    apply(Some(window), cx);
}

/// A colour as 0xRRGGBB, without its alpha.
fn rgb(color: Hsla) -> u32 {
    let c = color.to_rgb();
    let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    (b(c.r) << 16) | (b(c.g) << 8) | b(c.b)
}

/// The painted theme's background, text and caret, as 0xRRGGBB, for the terminal's
/// "Implicit" colours.
pub fn terminal_colors(cx: &App) -> (u32, u32, u32) {
    let t = cx.theme();
    (rgb(t.background), rgb(t.foreground), rgb(t.caret))
}

/// The design's measures, so that every view spaces and sizes alike.
pub mod ui {
    use gpui_kit::{px, Pixels};

    /// Spacing: between an icon and its label, inside a row.
    pub const XS: Pixels = px(4.);
    /// Spacing: around controls in a bar, between rows of a form.
    pub const SM: Pixels = px(8.);
    /// Spacing: the padding of a panel.
    pub const MD: Pixels = px(12.);
    /// The height of a bar at the top of a pane: the toolbar, a tab bar.
    pub const HEADER: Pixels = px(36.);
    /// The height of the status bar.
    pub const STATUS_BAR: Pixels = px(22.);
    /// The height of a row in the connections list.
    pub const ROW: Pixels = px(24.);
    /// An icon in a row or a bar.
    pub const ICON: Pixels = px(14.);
    /// A connection's status dot.
    pub const DOT: Pixels = px(7.);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Hsla) -> f32 {
        let c = c.to_rgb();
        let ch = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    }

    fn ratio(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn the_file_has_a_dark_and_a_light_tokyo_night_in_ibm_plex_mono() {
        let (dark, light) = configs();
        assert_eq!((dark.name.as_ref(), light.name.as_ref()), ("Tokyo Night", "Tokyo Night Light"));
        for c in [&dark, &light] {
            assert_eq!(c.font_family.as_deref(), Some(crate::fonts::UI));
            assert_eq!(c.mono_font_family.as_deref(), Some(crate::fonts::MONO));
        }
        assert!(dark.mode.is_dark() && !light.mode.is_dark());
    }

    /// Text meets WCAG's contrast on every surface it is drawn on, in both variants: 7:1 for
    /// the main text, 4.5:1 for muted, coloured and link text and for text on filled
    /// buttons; the focus ring 3:1.
    #[gpui_kit::test]
    fn text_is_readable_on_every_surface_in_both_variants(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let (dark, light) = configs();
            for config in [dark, light] {
                Theme::global_mut(cx).apply_config(&config);
                let t = Theme::global(cx);
                let surfaces = [
                    ("background", t.background),
                    ("sidebar", t.sidebar),
                    ("hover", t.accent),
                    ("button", t.secondary),
                    ("tab bar", t.tab_bar),
                ];
                for (surface, bg) in surfaces {
                    let texts = [
                        ("foreground", t.foreground, 7.0),
                        ("muted", t.muted_foreground, 4.5),
                        ("link", t.link, 4.5),
                        ("red", t.red, 4.5),
                        ("green", t.green, 4.5),
                        ("yellow", t.yellow, 4.5),
                        ("blue", t.blue, 4.5),
                        ("magenta", t.magenta, 4.5),
                        ("cyan", t.cyan, 4.5),
                    ];
                    for (name, fg, min) in texts {
                        let got = ratio(fg, bg);
                        assert!(got >= min, "{}: {name} on {surface} is {got:.2}, needs {min}", config.name);
                    }
                }
                let fills = [
                    ("primary", t.primary_foreground, t.primary),
                    ("danger", t.danger_foreground, t.danger),
                    ("warning", t.warning_foreground, t.warning),
                    ("success", t.success_foreground, t.success),
                    ("info", t.info_foreground, t.info),
                ];
                for (name, fg, bg) in fills {
                    let got = ratio(fg, bg);
                    assert!(got >= 4.5, "{}: text on {name} is {got:.2}", config.name);
                }
                assert!(ratio(t.ring, t.background) >= 3.0, "{}: the focus ring", config.name);
            }
        });
    }

    /// The system's appearance picks the variant, and switching it switches the painting.
    #[gpui_kit::test]
    fn the_variant_follows_the_systems_appearance(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            install(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
            assert_eq!(rgb(cx.theme().background), 0x1a1b26);
            assert_eq!(cx.theme().theme_name().as_ref(), "Tokyo Night");
            Theme::change(gpui_kit::component::ThemeMode::Light, None, cx);
            assert_eq!(rgb(cx.theme().background), 0xe6e7ed);
            assert_eq!(terminal_colors(cx), (0xe6e7ed, 0x343b59, 0x343b59));
        });
    }
}
