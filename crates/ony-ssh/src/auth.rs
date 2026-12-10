// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! How a connection logs on to SSH, as the connection file says (Ony's own attributes, kept
//! by the file format's passthrough of attributes it does not know).

use std::path::{Path, PathBuf};

use ony_core::{ConfCons, NodeId};

/// `auto`, `password`, `key` or `agent`. Inheritable with [`INHERIT_AUTH_ATTRIBUTE`].
pub const AUTH_ATTRIBUTE: &str = "OnySSHAuth";
pub const INHERIT_AUTH_ATTRIBUTE: &str = "InheritOnySSHAuth";
/// Path of the private key for `key`, as the person typed it (`~` allowed).
pub const IDENTITY_FILE_ATTRIBUTE: &str = "OnySSHIdentityFile";
pub const INHERIT_IDENTITY_FILE_ATTRIBUTE: &str = "InheritOnySSHIdentityFile";

/// How ssh should authenticate to one machine.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum SshAuth {
    /// What ssh does by itself: the agent and the usual keys, then a password. mRemoteNXT's
    /// behaviour, and the default for every connection that says nothing.
    #[default]
    Auto,
    /// A password only: no keys are offered, so a server that allows few attempts does not
    /// spend them on keys first.
    Password,
    /// This private key and no other.
    Key { identity_file: PathBuf },
    /// Keys from an agent: the one in `SSH_AUTH_SOCK`, or the socket given.
    Agent { socket: Option<PathBuf> },
}

impl SshAuth {
    /// The value written into the connection file.
    pub fn attribute_value(&self) -> &'static str {
        match self {
            SshAuth::Auto => "auto",
            SshAuth::Password => "password",
            SshAuth::Key { .. } => "key",
            SshAuth::Agent { .. } => "agent",
        }
    }
}

/// The authentication a connection uses, following inheritance. A `key` mode with no key file
/// falls back to `auto` rather than failing: ssh's own defaults are what the person had before.
pub fn auth_for(cons: &ConfCons, node: NodeId, home: Option<&Path>) -> SshAuth {
    let mode = cons.resolved(node, AUTH_ATTRIBUTE, INHERIT_AUTH_ATTRIBUTE).unwrap_or("").trim().to_lowercase();
    match mode.as_str() {
        "password" => SshAuth::Password,
        "agent" => SshAuth::Agent { socket: None },
        "key" => {
            let file =
                cons.resolved(node, IDENTITY_FILE_ATTRIBUTE, INHERIT_IDENTITY_FILE_ATTRIBUTE).unwrap_or("").trim();
            if file.is_empty() {
                SshAuth::Auto
            } else {
                SshAuth::Key { identity_file: expand_home(file, home) }
            }
        }
        _ => SshAuth::Auto,
    }
}

/// Writes a connection's authentication into its attributes. `identity_file` is stored as
/// given, so a path typed with `~` stays portable between machines.
pub fn set_auth(cons: &mut ConfCons, node: NodeId, mode: &str, identity_file: Option<&str>) {
    if let Some(n) = cons.get_mut(node) {
        n.set_attr(AUTH_ATTRIBUTE, mode);
        if let Some(f) = identity_file {
            n.set_attr(IDENTITY_FILE_ATTRIBUTE, f);
        }
    }
}

/// `~` and `~/…` become the home folder; anything else is left alone.
pub fn expand_home(path: &str, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix('~'), home) {
        (Some(""), Some(h)) => h.to_path_buf(),
        (Some(rest), Some(h)) if rest.starts_with('/') || rest.starts_with('\\') => h.join(&rest[1..]),
        _ => PathBuf::from(path),
    }
}

/// The home folder from the environment: HOME, or USERPROFILE on Windows.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}
