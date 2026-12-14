// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The pictures: gpui-kit's default icon set, the Lucide icons Ony's toolbar and editor use
//! that the default set leaves out, the connection icons (`resources/icons`) under
//! `connection-icons/<Icon value>.svg`, and the protocol and folder icons
//! (`resources/ui-icons`) under `ui-icons/<name>.svg`. Only these are built in.
//!
//! The connection, protocol and folder icons are filled, one colour, `currentColor`: GPUI
//! paints them in the text colour around them, so they follow the theme (light on a dark
//! one, dark on a light one) and a selected row's colours.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    OnyIcons,
    [
        Link,
        Save,
        SavePlus,
        FolderPlus,
        ClipboardPaste,
        ChevronsDownUp,
        ArrowUpDown,
        SlidersHorizontal,
        Settings,
        Menu,
        KeyRound,
        Wrench,
        Image,
        Copy,
        SquarePlus,
        SquareTerminal,
        Maximize2,
        Minimize2
    ]
);

/// The icons as `Icon::new` takes them.
pub use gpui_kit::assets::IconName as Lucide;

include!(concat!(env!("OUT_DIR"), "/connection_icons.rs"));

/// The `Icon` values Ony has a picture for, sorted.
pub fn connection_icons() -> Vec<&'static str> {
    CONNECTION_ICONS.iter().map(|(n, _)| *n).collect()
}

pub fn connection_icon_exists(name: &str) -> bool {
    CONNECTION_ICONS.iter().any(|(n, _)| *n == name)
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix("connection-icons/").and_then(|p| p.strip_suffix(".svg")) {
            return Ok(CONNECTION_ICONS.iter().find(|(n, _)| *n == name).map(|(_, b)| Cow::Borrowed(*b)));
        }
        if let Some(name) = path.strip_prefix("ui-icons/").and_then(|p| p.strip_suffix(".svg")) {
            return Ok(UI_ICONS.iter().find(|(n, _)| *n == name).map(|(_, b)| Cow::Borrowed(*b)));
        }
        if let Some(bytes) = OnyIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(OnyIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// mRemoteNG's names keep a picture, and every picture is one colour, the text's, so
    /// that it follows the theme.
    #[::core::prelude::v1::test]
    fn the_icons_cover_mremotengs_names_and_follow_the_text_colour() {
        for name in [
            "Anti Virus",
            "Backup",
            "Build Server",
            "Database",
            "Domain Controller",
            "ESX",
            "Fax",
            "File Server",
            "Finance",
            "Firewall",
            "Linux",
            "Log",
            "Mail Server",
            "PuTTY",
            "Remote Desktop",
            "Router",
            "SharePoint",
            "SSH",
            "Switch",
            "Tel",
            "Telnet",
            "Terminal Server",
            "Test Server",
            "Virtual Machine",
            "Web Server",
            "WiFi",
            "Windows",
            "Workstation",
        ] {
            assert!(connection_icon_exists(name), "{name}");
        }
        for (name, bytes) in CONNECTION_ICONS.iter().chain(UI_ICONS) {
            let svg = std::str::from_utf8(bytes).unwrap();
            assert!(svg.starts_with("<svg ") && svg.contains("currentColor"), "{name}");
            for attr in ["fill=\"", "stroke=\""] {
                for value in svg.split(attr).skip(1).map(|r| r.split('"').next().unwrap_or_default()) {
                    assert!(value == "currentColor" || value == "none", "{name}: {attr}{value}");
                }
            }
        }
        let assets = Assets;
        assert!(assets.load("connection-icons/Router.svg").unwrap().is_some());
        assert!(assets.load("ui-icons/protocol-https.svg").unwrap().is_some());
        // The PNGs are gone.
        assert!(!matches!(assets.load("connection-icons/Router.png"), Ok(Some(_))));
    }
}
