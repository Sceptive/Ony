// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Ony's terminal, without the interface: a program in a pseudo-terminal, kept by
//! alacritty_terminal; keys and pastes as bytes; and snapshots of the screen to draw.

pub mod keys;
pub mod layout;
pub mod mouse;
pub mod screen;
pub mod session;
pub mod themes;

pub use keys::{Key, Modifiers, Named};
pub use screen::{Cell, CursorStyle, Rgb8, Screen, Theme};
pub use session::{Command, Notice, SelectKind, Session, Size};
pub use themes::{implicit, theme, theme_for, THEME_NAMES};
