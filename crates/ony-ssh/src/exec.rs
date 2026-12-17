// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Finding the programs Ony runs (ssh, ssh-keygen): the usual places of this
//! operating system first, then PATH. An app started from the macOS Finder gets a short
//! PATH that leaves out Homebrew, which is where some of them come from.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The places looked in before PATH.
pub fn usual_places() -> Vec<PathBuf> {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        vec![root.join("System32").join("OpenSSH"), root.join("System32")]
    } else if cfg!(target_os = "macos") {
        ["/usr/bin", "/opt/homebrew/bin", "/usr/local/bin"].iter().map(PathBuf::from).collect()
    } else {
        ["/usr/bin", "/bin", "/usr/local/bin"].iter().map(PathBuf::from).collect()
    }
}

/// Runs `command` without a console window of its own, which Windows would open for each ssh
/// that Ony, having no console, starts in the background. Elsewhere it changes nothing.
pub fn without_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
    }
    command
}

/// The first executable called `name` in the usual places, then on PATH.
pub fn find(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = usual_places().into_iter().chain(std::env::split_paths(&path));
    find_in(name, dirs)
}

pub fn find_in(name: &str, dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let file = if cfg!(windows) && !name.ends_with(".exe") { format!("{name}.exe") } else { name.to_owned() };
    dirs.into_iter().map(|d| d.join(&file)).find(|p| is_executable(p))
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}
