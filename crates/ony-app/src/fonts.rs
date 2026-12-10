// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The fonts Ony draws with, built into the executable (see `fonts/README.md`): IBM Plex
//! Sans for the interface, IBM Plex Mono for the terminal, Norwester for the logo.

use std::borrow::Cow;

use gpui_kit::component::Theme;
use gpui_kit::App;

/// The interface's font family.
pub const UI: &str = "IBM Plex Sans";
/// The terminal's font family.
pub const MONO: &str = "IBM Plex Mono";
/// The logo's font family.
pub const LOGO: &str = "Norwester";

macro_rules! fonts {
    ($($file:literal),* $(,)?) => {
        [$(include_bytes!(concat!("../fonts/", $file)) as &'static [u8]),*]
    };
}

const FILES: [&[u8]; 13] = fonts!(
    "IBMPlexSans-Regular.ttf",
    "IBMPlexSans-Italic.ttf",
    "IBMPlexSans-Medium.ttf",
    "IBMPlexSans-MediumItalic.ttf",
    "IBMPlexSans-SemiBold.ttf",
    "IBMPlexSans-SemiBoldItalic.ttf",
    "IBMPlexSans-Bold.ttf",
    "IBMPlexSans-BoldItalic.ttf",
    "IBMPlexMono-Regular.ttf",
    "IBMPlexMono-Italic.ttf",
    "IBMPlexMono-Bold.ttf",
    "IBMPlexMono-BoldItalic.ttf",
    "Norwester-Regular.otf",
);

/// Registers the fonts and makes them the theme's. Call right after `gpui_kit::init`: a
/// family named then keeps the theme from probing for the system font.
pub fn install(cx: &mut App) {
    if let Err(e) = cx.text_system().add_fonts(FILES.iter().map(|f| Cow::Borrowed(*f)).collect()) {
        // The theme's own defaults stay, which is better than no text.
        eprintln!("ony: could not load the built-in fonts: {e:#}");
        return;
    }
    Theme::update(cx, |theme| {
        theme.font_family = UI.into();
        theme.mono_font_family = MONO.into();
    });
}
