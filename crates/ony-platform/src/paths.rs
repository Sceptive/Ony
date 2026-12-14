// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Configuration and data folders, by the conventions of each OS:
//!
//! | OS | configuration (the connection file) | data (known_hosts) |
//! |---|---|---|
//! | macOS | `~/Library/Application Support/Ony` | the same |
//! | Windows | `%APPDATA%\Ony` | the same |
//! | Linux and others | `$XDG_CONFIG_HOME/ony`, else `~/.config/ony` | `$XDG_DATA_HOME/ony`, else `~/.local/share/ony` |
//!
//! `ONY_TEST_PROFILE=<folder>` puts both in that folder, so tests leave the person's own
//! files alone.

use std::path::{Path, PathBuf};

/// The name of the connection file Ony makes and opens when none is given.
pub const CONNECTIONS_FILE: &str = "connections.ony";

/// mRemoteNG's name for its own file. Ony opens this when it has no `connections.ony` of its
/// own, which is what keeps an install that predates Ony's format working, and converts it.
pub const LEGACY_CONNECTIONS_FILE: &str = "confCons.xml";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Windows,
    Other,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Other
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    pub config: PathBuf,
    pub data: PathBuf,
}

impl Places {
    /// The places for this machine and user, or None without a home folder.
    pub fn detect() -> Option<Places> {
        places(Os::current(), |k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from))
    }

    /// The connection file used when none is given.
    pub fn default_connections_file(&self) -> PathBuf {
        self.config.join(CONNECTIONS_FILE)
    }

    /// mRemoteNG's file in the same folder, opened when there is no `connections.ony`.
    pub fn legacy_connections_file(&self) -> PathBuf {
        self.config.join(LEGACY_CONNECTIONS_FILE)
    }
}

/// The places for `os`, reading the environment through `env`.
pub fn places(os: Os, env: impl Fn(&str) -> Option<PathBuf>) -> Option<Places> {
    if let Some(profile) = env("ONY_TEST_PROFILE") {
        return Some(Places { config: profile.join("config"), data: profile.join("data") });
    }
    let home = env("HOME").or_else(|| if os == Os::Windows { env("USERPROFILE") } else { None });
    match os {
        Os::MacOs => {
            let dir = home?.join("Library/Application Support/Ony");
            Some(Places { config: dir.clone(), data: dir })
        }
        Os::Windows => {
            let dir = env("APPDATA").or_else(|| home.map(|h| h.join("AppData").join("Roaming")))?.join("Ony");
            Some(Places { config: dir.clone(), data: dir })
        }
        Os::Other => {
            // XDG: relative values are invalid and ignored. Absolute in XDG's sense, a POSIX
            // path from the root, whatever system the code runs on.
            let absolute = |p: PathBuf| p.has_root().then_some(p);
            let config =
                env("XDG_CONFIG_HOME").and_then(absolute).or_else(|| home.as_ref().map(|h| h.join(".config")))?;
            let data =
                env("XDG_DATA_HOME").and_then(absolute).or_else(|| home.as_ref().map(|h| h.join(".local/share")))?;
            Some(Places { config: config.join("ony"), data: data.join("ony") })
        }
    }
}

/// Creates a folder, private to the user where the OS has modes.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

/// Writes a new file, private to the user, refusing to replace one that exists.
pub fn write_new_private_file(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    let written = file.write_all(contents).and_then(|_| file.sync_all());
    if written.is_err() {
        // Leave no half-written file behind to be mistaken for a connection file.
        let _ = std::fs::remove_file(path);
    }
    written
}
