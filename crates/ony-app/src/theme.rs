// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The interface theme: Material 3 through gpui-kit-material. Its 20 built-in themes, each
//! in a light and a dark scheme at three contrast levels, are projected onto gpui-component's
//! theme, which Ony's controls paint with. The settings choose the theme (`uiTheme`), the
//! contrast (`uiContrast`) and light, dark or as the system (`appearance`); a change
//! cross-fades with Material's motion. Ony keeps IBM Plex for text: the projection names
//! Material's Roboto, so the fonts are put back after each step. The terminal's "Implicit"
//! theme takes its background, text and cursor from the scheme painted.
//!
//! Besides the 20 themes the settings offer the crate's palettes (Paper and Ink, Nord,
//! Tokyo, Catppuccin) as pairs, one palette for light and one for dark, so they follow the
//! appearance setting as the themes do; a palette has one contrast.
//!
//! The crate's projection names only Material's generic colours (surface, primary, outline
//! and so on). The window's chrome, the sidebar, the title bar, the tabs, the lists, the
//! buttons of each kind, is painted from gpui-component's own fields, which kept the
//! component library's defaults, the same in every theme. [`adjust`] fills those from the
//! scheme's roles, with Material's state layers for hover and pressed.

use gpui_kit::component::Theme;
use gpui_kit::{App, Window};
use gpui_kit_material::color::themes::{self, Contrast, ThemeId, ThemeMode};
use gpui_kit_material::color::{ColorRole, PaletteId, Scheme};
use gpui_kit_material::theme as material;

use crate::prefs::Prefs;

/// Material's 1 rem, which `scale` multiplies.
const MATERIAL_REM: f32 = 14.;
/// Ony's ordinary text (labels, buttons, fields) is gpui's small text, this share of a rem.
const BODY_REMS: f32 = 0.875;
/// IBM Plex Sans's capital height: 698 of 1000 units.
const PLEX_CAP_HEIGHT: f32 = 0.698;

/// The interface's size against Material's 14 px rem, chosen so that Ony's ordinary text
/// has capitals as tall as the system's default font (SF Pro 13 pt on macOS, Segoe UI 9 pt on
/// Windows, the desktop's font on Linux): on a Mac 1 rem is then 15 px and the text 13.1 px.
/// Spacing and control heights follow the rem, so they grow with it. Read once.
fn scale() -> f32 {
    static SCALE: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *SCALE.get_or_init(|| match ony_platform::system_font::system_font() {
        Some((size, cap)) => scale_for(size, cap),
        None => 1.,
    })
}

fn scale_for(system_size: f32, system_cap: f32) -> f32 {
    let rem = system_size * system_cap / (PLEX_CAP_HEIGHT * BODY_REMS);
    (rem / MATERIAL_REM).clamp(0.75, 2.5)
}

/// The theme a fresh install starts with.
pub const DEFAULT_THEME: &str = "baseline";

/// The palette pairs, as (preference value, light palette, dark palette). The values cannot
/// be confused with a theme's name.
const PALETTES: [(&str, PaletteId, PaletteId); 6] = [
    ("palette:paper-ink", PaletteId::Paper, PaletteId::Ink),
    ("palette:nord", PaletteId::NordSnow, PaletteId::Nord),
    ("palette:tokyo", PaletteId::TokyoDay, PaletteId::TokyoNight),
    ("palette:catppuccin-frappe", PaletteId::CatppuccinLatte, PaletteId::CatppuccinFrappe),
    ("palette:catppuccin-macchiato", PaletteId::CatppuccinLatte, PaletteId::CatppuccinMacchiato),
    ("palette:catppuccin-mocha", PaletteId::CatppuccinLatte, PaletteId::CatppuccinMocha),
];

/// Every built-in theme, as (preference value, name shown).
pub fn themes() -> Vec<(&'static str, String)> {
    themes::ALL.iter().map(|id| (id.name(), display_name(*id))).collect()
}

/// The palette pairs, as (preference value, name shown): "Nord Snow / Nord".
pub fn palettes() -> Vec<(&'static str, String)> {
    PALETTES.iter().map(|(value, light, dark)| (*value, format!("{} / {}", light.name(), dark.name()))).collect()
}

/// Whether the theme preference names a palette pair, which has one contrast.
pub fn is_palette(value: &str) -> bool {
    palette(value).is_some()
}

fn palette(value: &str) -> Option<(PaletteId, PaletteId)> {
    PALETTES.iter().find(|(v, _, _)| *v == value).map(|(_, light, dark)| (*light, *dark))
}

/// "fruit-salad" as "Fruit salad", "sageivory" as "Sage ivory": the crate's names are
/// identifiers.
fn display_name(id: ThemeId) -> String {
    let spaced = match id.name() {
        "brownbeige" => "brown beige",
        "fruit-salad" => "fruit salad",
        "highcontrast" => "high contrast",
        "sageivory" => "sage ivory",
        "tealcaramel" => "teal caramel",
        other => other,
    };
    let mut c = spaced.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn theme_id(name: &str) -> ThemeId {
    themes::ALL.iter().copied().find(|id| id.name() == name).unwrap_or_default()
}

fn contrast(name: &str) -> Contrast {
    match name {
        "medium" => Contrast::Medium,
        "high" => Contrast::High,
        _ => Contrast::Standard,
    }
}

/// The scheme the settings ask for, with the system's mode for "as the system".
fn wanted(cx: &App) -> Scheme {
    let p = Prefs::global(cx);
    let dark = match p.appearance().as_str() {
        "light" => false,
        "dark" => true,
        _ => material::system_dark(cx),
    };
    let theme = p.ui_theme();
    if let Some((light, night)) = palette(&theme) {
        return Scheme::from_palette(if dark { night } else { light });
    }
    let mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    theme_id(&theme).scheme(mode, contrast(&p.ui_contrast()))
}

/// Paints the settings' scheme before the first window. Call once, after `gpui_kit::init`.
pub fn install(cx: &mut App) {
    material::init_component_theme(wanted(cx), scale(), cx);
    adjust(cx);
}

/// Moves to the settings' scheme (a changed setting, or the system switching between light
/// and dark), cross-fading over the next frames. Without a window it changes at once.
pub fn apply_appearance(window: Option<&mut Window>, cx: &mut App) {
    match window {
        Some(window) => step(window, cx),
        None => install(cx),
    }
    cx.refresh_windows();
}

fn step(window: &mut Window, cx: &mut App) {
    let running = material::advance_component_theme(wanted(cx), scale(), window, cx);
    adjust(cx);
    if running {
        window.on_next_frame(step);
    }
}

/// What Ony changes in the projection, after each step of it:
/// - IBM Plex for the interface and the monospaced text, over Material's Roboto;
/// - the secondary colours. gpui-component paints ghost buttons' text (the toolbar's) with
///   the secondary foreground, straight on the surface, as well as text on secondary
///   buttons; the projection's on-secondary-container is meant only for the second, and in
///   high-contrast dark schemes it is dark, so the toolbar vanished. A neutral container
///   with the surface's text reads in both places;
/// - every other colour the components and Ony's views paint with, from [`chrome`].
fn adjust(cx: &mut App) {
    let t = Theme::global(cx);
    let mut colors = t.colors;
    chrome(&mut colors, &material::color);
    let done = t.font_family.as_ref() == crate::fonts::UI
        && t.mono_font_family.as_ref() == crate::fonts::MONO
        && t.colors == colors;
    if !done {
        Theme::update(cx, |t| {
            t.font_family = crate::fonts::UI.into();
            t.mono_font_family = crate::fonts::MONO.into();
            t.colors = colors;
        });
    }
}

/// Material's state layers: the content colour over a container, 8 % under the pointer and
/// 10 % pressed.
const HOVER: f32 = 0.08;
const PRESSED: f32 = 0.10;

/// Writes the colours of the window's chrome from the scheme's roles. Surfaces step up from
/// the content (surface) to the sidebar and the bars (the containers), as Material lays out a
/// window; selection is the secondary container, as in Material's navigation and lists.
fn chrome(c: &mut gpui_kit::component::ThemeColor, role: &dyn Fn(ColorRole) -> gpui_kit::Rgba) {
    use ColorRole as R;
    let get = |r: R| -> gpui_kit::Hsla { role(r).into() };
    let at = |r: R, a: f32| -> gpui_kit::Hsla { gpui_kit::Rgba { a: role(r).a * a, ..role(r) }.into() };
    // A container with its content's state layer over it.
    let state = |bg: R, fg: R, t: f32| -> gpui_kit::Hsla { material::blend(role(bg), role(fg), t).into() };

    // Ony's own: the toolbar groups, the search field, the tag on the tab bar.
    c.secondary = get(R::SURFACE_CONTAINER_HIGH);
    c.secondary_hover = get(R::SURFACE_CONTAINER_HIGHEST);
    c.secondary_active = get(R::OUTLINE_VARIANT);
    c.secondary_foreground = get(R::ON_SURFACE);

    c.primary_hover = state(R::PRIMARY, R::ON_PRIMARY, HOVER);
    c.primary_active = state(R::PRIMARY, R::ON_PRIMARY, PRESSED);
    c.danger_hover = state(R::ERROR, R::ON_ERROR, HOVER);
    c.danger_active = state(R::ERROR, R::ON_ERROR, PRESSED);
    c.success = get(R::SUCCESS);
    c.success_foreground = get(R::ON_SUCCESS);
    c.success_hover = state(R::SUCCESS, R::ON_SUCCESS, HOVER);
    c.success_active = state(R::SUCCESS, R::ON_SUCCESS, PRESSED);
    c.warning = get(R::WARNING);
    c.warning_foreground = get(R::ON_WARNING);
    c.warning_hover = state(R::WARNING, R::ON_WARNING, HOVER);
    c.warning_active = state(R::WARNING, R::ON_WARNING, PRESSED);
    c.info = get(R::INFO);
    c.info_foreground = get(R::ON_INFO);
    c.info_hover = state(R::INFO, R::ON_INFO, HOVER);
    c.info_active = state(R::INFO, R::ON_INFO, PRESSED);
    c.link_hover = state(R::PRIMARY, R::ON_SURFACE, 0.2);
    c.link_active = state(R::PRIMARY, R::ON_SURFACE, 0.3);

    // Buttons of each kind.
    c.button = get(R::SURFACE_CONTAINER_HIGH);
    c.button_hover = state(R::SURFACE_CONTAINER_HIGH, R::ON_SURFACE, HOVER);
    c.button_active = state(R::SURFACE_CONTAINER_HIGH, R::ON_SURFACE, PRESSED);
    c.button_foreground = get(R::ON_SURFACE);
    c.button_primary = get(R::PRIMARY);
    c.button_primary_hover = c.primary_hover;
    c.button_primary_active = c.primary_active;
    c.button_primary_foreground = get(R::ON_PRIMARY);
    c.button_secondary = c.secondary;
    c.button_secondary_hover = c.secondary_hover;
    c.button_secondary_active = c.secondary_active;
    c.button_secondary_foreground = c.secondary_foreground;
    c.button_danger = get(R::ERROR);
    c.button_danger_hover = c.danger_hover;
    c.button_danger_active = c.danger_active;
    c.button_danger_foreground = get(R::ON_ERROR);
    c.button_success = c.success;
    c.button_success_hover = c.success_hover;
    c.button_success_active = c.success_active;
    c.button_success_foreground = c.success_foreground;
    c.button_warning = c.warning;
    c.button_warning_hover = c.warning_hover;
    c.button_warning_active = c.warning_active;
    c.button_warning_foreground = c.warning_foreground;
    c.button_info = c.info;
    c.button_info_hover = c.info_hover;
    c.button_info_active = c.info_active;
    c.button_info_foreground = c.info_foreground;

    // The sidebar (the connection tree).
    c.sidebar = get(R::SURFACE_CONTAINER_LOW);
    c.sidebar_foreground = get(R::ON_SURFACE);
    c.sidebar_border = get(R::OUTLINE_VARIANT);
    c.sidebar_accent = get(R::SECONDARY_CONTAINER);
    c.sidebar_accent_foreground = get(R::ON_SECONDARY_CONTAINER);
    c.sidebar_primary = get(R::PRIMARY);
    c.sidebar_primary_foreground = get(R::ON_PRIMARY);

    // The toolbar, the tab bar and the status bar.
    c.title_bar = get(R::SURFACE_CONTAINER);
    c.title_bar_border = get(R::OUTLINE_VARIANT);
    c.status_bar = get(R::SURFACE_CONTAINER);
    c.status_bar_border = get(R::OUTLINE_VARIANT);
    c.tab_bar = get(R::SURFACE_CONTAINER);
    c.tab_bar_segmented = get(R::SURFACE_CONTAINER_HIGH);
    c.tab = get(R::SURFACE_CONTAINER);
    c.tab_foreground = get(R::ON_SURFACE_VARIANT);
    c.tab_active = get(R::SURFACE);
    c.tab_active_foreground = get(R::ON_SURFACE);

    // Lists, trees and tables.
    c.list = get(R::SURFACE_CONTAINER_LOW);
    c.list_even = get(R::SURFACE_CONTAINER_LOW);
    c.list_head = get(R::SURFACE_CONTAINER);
    c.list_hover = state(R::SURFACE_CONTAINER_LOW, R::ON_SURFACE, HOVER);
    c.list_active = get(R::SECONDARY_CONTAINER);
    c.list_active_border = get(R::PRIMARY);
    c.list_highlight_foreground = get(R::PRIMARY);
    c.table = get(R::SURFACE);
    c.table_even = get(R::SURFACE_CONTAINER_LOWEST);
    c.table_hover = state(R::SURFACE, R::ON_SURFACE, HOVER);
    c.table_active = get(R::SECONDARY_CONTAINER);
    c.table_active_border = get(R::PRIMARY);
    c.table_foot = get(R::SURFACE_CONTAINER);
    c.table_foot_foreground = get(R::ON_SURFACE);
    c.table_row_border = get(R::OUTLINE_VARIANT);
    c.description_list_label = get(R::SURFACE_CONTAINER);
    c.description_list_label_foreground = get(R::ON_SURFACE_VARIANT);

    // Everything else that has a surface.
    c.accordion = get(R::SURFACE_CONTAINER_LOW);
    c.group_box = get(R::SURFACE_CONTAINER_LOW);
    c.group_box_foreground = get(R::ON_SURFACE);
    c.skeleton = get(R::SURFACE_CONTAINER_HIGHEST);
    c.switch = get(R::SURFACE_CONTAINER_HIGHEST);
    c.switch_thumb = get(R::OUTLINE);
    c.slider_bar = get(R::PRIMARY);
    c.slider_thumb = get(R::PRIMARY);
    c.progress_bar = get(R::PRIMARY);
    c.drag_border = get(R::PRIMARY);
    c.drop_target = at(R::PRIMARY, 0.16);
    c.overlay = at(R::SCRIM, 0.32);
    c.window_border = get(R::OUTLINE_VARIANT);
    c.chart_1 = get(R::PRIMARY);
    c.chart_2 = get(R::TERTIARY);
    c.chart_3 = get(R::SECONDARY);
    c.chart_4 = get(R::INFO);
    c.chart_5 = get(R::WARNING);
    c.chart_bullish = get(R::SUCCESS);
    c.chart_bearish = get(R::ERROR);
    c.chart_grid = get(R::OUTLINE_VARIANT);
}

/// The painted scheme's surface, text and primary colours, as 0xRRGGBB, for the terminal.
pub fn terminal_colors() -> (u32, u32, u32) {
    let hex = |role: ColorRole| {
        let c = material::color(role);
        let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
        (b(c.r) << 16) | (b(c.g) << 8) | b(c.b)
    };
    (hex(ColorRole::SURFACE), hex(ColorRole::ON_SURFACE), hex(ColorRole::PRIMARY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_theme_is_listed_and_found_by_its_name() {
        let all = themes();
        assert_eq!(all.len(), 20);
        assert!(all.iter().any(|(v, n)| *v == "fruit-salad" && n == "Fruit salad"));
        for (value, _) in &all {
            assert_eq!(theme_id(value).name(), *value);
        }
        assert!(all.iter().any(|(v, n)| *v == "sageivory" && n == "Sage ivory"));
        assert_eq!(theme_id("no such").name(), DEFAULT_THEME);
        assert!(matches!(contrast("high"), Contrast::High));
        assert!(matches!(contrast(""), Contrast::Standard));
        // The palette pairs: none named like a theme, each a light and a dark palette.
        let pairs = palettes();
        assert_eq!(pairs.len(), 6);
        assert!(pairs.iter().any(|(v, n)| *v == "palette:nord" && n == "Nord Snow / Nord"));
        for (value, _) in &pairs {
            assert!(is_palette(value));
            assert!(!all.iter().any(|(v, _)| v == value));
            let (light, dark) = palette(value).unwrap();
            assert!(!light.is_dark() && dark.is_dark(), "{value}");
        }
        assert!(!is_palette("forest"));
    }

    /// The chrome follows the scheme: two themes paint the sidebar, the bars, the tabs and the
    /// buttons differently, and each from the role it names.
    #[test]
    fn the_windows_chrome_is_painted_from_the_scheme() {
        let paint = |scheme: Scheme| {
            let mut c = gpui_kit::component::ThemeColor::default();
            chrome(&mut c, &|r| material::rgba(scheme.get(r)));
            c
        };
        let hsla = |scheme: &Scheme, r: ColorRole| -> gpui_kit::Hsla { material::rgba(scheme.get(r)).into() };
        let forest = theme_id("forest").scheme(ThemeMode::Dark, Contrast::Standard);
        let nord = Scheme::from_palette(PaletteId::Nord);
        let (a, b) = (paint(forest), paint(nord));
        assert_eq!(a.sidebar, hsla(&forest, ColorRole::SURFACE_CONTAINER_LOW));
        assert_eq!(a.title_bar, hsla(&forest, ColorRole::SURFACE_CONTAINER));
        assert_eq!(a.tab_active, hsla(&forest, ColorRole::SURFACE));
        assert_eq!(a.list_active, hsla(&forest, ColorRole::SECONDARY_CONTAINER));
        assert_eq!(a.button_primary, hsla(&forest, ColorRole::PRIMARY));
        for (x, y) in [(a.sidebar, b.sidebar), (a.title_bar, b.title_bar), (a.tab_bar, b.tab_bar), (a.button, b.button)]
        {
            assert_ne!(x, y);
        }
        // The state layers lie between the container and its content.
        assert_ne!(a.button_hover, a.button);
        assert_ne!(a.button_active, a.button_hover);
    }

    #[test]
    fn ordinary_text_has_the_system_fonts_capital_height() {
        // SF Pro 13 pt: a 15 px rem, so the small text's capitals are SF's 9.16 px.
        let s = scale_for(13., 0.7046);
        assert!((s * MATERIAL_REM - 15.0).abs() < 0.05, "{s}");
        let cap = s * MATERIAL_REM * BODY_REMS * PLEX_CAP_HEIGHT;
        assert!((cap - 13. * 0.7046).abs() < 0.01);
        // Segoe UI 12 px.
        assert!((scale_for(12., 0.700) * MATERIAL_REM - 13.75).abs() < 0.05);
    }
}
