// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

// Windows opens a console for a program that is not built for its own windows. A debug build
// keeps it, for what it prints.
#![cfg_attr(all(windows, not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod app;
mod assets;
mod connect;
mod db_view;
mod dialogs;
mod editor;
mod files_list;
mod files_view;
mod fonts;
mod git_sync;
mod keygen;
mod lock;
mod look;
mod master;
mod prefs;
mod quick_dialog;
mod rdp_view;
mod save;
#[cfg(feature = "screenshot")]
mod screenshot;
mod security;
mod settings;
mod shortcuts;
mod sidebar;
mod sql_complete;
mod ssh_import;
mod startup;
mod strings;
mod switcher;
mod term_sound;
mod terminal_deck;
mod terminal_view;
mod theme;
mod tools;
mod vault;
mod vault_bitwarden;
mod vault_passbolt;
mod vault_protonpass;
mod vnc_view;
mod web_view;
mod workspace;

#[cfg(test)]
mod files_tests;
#[cfg(test)]
mod git_sync_tests;
#[cfg(all(test, unix))]
mod term_sound_tests;
#[cfg(test)]
mod terminal_deck_tests;
#[cfg(test)]
mod ui_tests;
#[cfg(test)]
mod vault_bitwarden_tests;
#[cfg(test)]
mod vault_passbolt_tests;
#[cfg(test)]
mod vault_protonpass_tests;
#[cfg(test)]
mod vault_tests;

/// `ony [file.xml]`: without a file, the files open when Ony last quit, or the default one
/// in Ony's configuration folder, created on first start.
fn main() {
    // Before anything opens a file; the shells in terminal tabs inherit it.
    ony_platform::limits::raise_open_file_limit();
    let args: Vec<String> = std::env::args().collect();
    // ssh runs this executable as its askpass program, with only the prompt as argument.
    if std::env::var_os(connect::ASKPASS_MODE).is_some() || args.get(1).map(String::as_str) == Some("--askpass") {
        let rest: Vec<String> = args.iter().filter(|a| *a != "--askpass").cloned().collect();
        std::process::exit(ony_ssh::askpass::client_main(&rest));
    }
    // A path as first argument; macOS adds -psn_… when started from the Finder.
    let given = args.get(1).filter(|a| !a.starts_with('-')).map(std::path::PathBuf::from);

    let application = gpui_kit::application().with_assets(assets::Assets);
    // A Mac app stays open with no window; the Dock icon brings one back.
    application.on_reopen(|cx| {
        if app::workspaces(cx).is_empty() {
            app::open_window(startup::open_default(), cx).detach();
        }
    });
    // Files opened from the Finder or the command line of a running Ony.
    application.on_open_urls(|urls| {
        let _ = urls;
    });
    application.run(move |cx| {
        gpui_kit::init(cx);
        fonts::install(cx);
        app::init(cx);
        #[cfg(feature = "screenshot")]
        if let Some(path) = std::env::var_os("ONY_SCREENSHOT") {
            let started = match &given {
                Some(p) => startup::open(p),
                None => startup::open_default(),
            };
            let opened = app::open_window(started, cx);
            screenshot::after_start(opened, path.into(), cx);
            return;
        }
        app::open_at_start(given.clone(), cx);
        // Ony comes to the front at start, so its window is the key one and typing goes to
        // it: the master-password field of the last file, focused, takes the password at
        // once. Started from a terminal, macOS would otherwise leave the terminal in front.
        cx.activate(true);
    });
}
