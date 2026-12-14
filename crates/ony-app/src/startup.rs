// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Which connection file a window opens, and its master password.
//!
//! Without a path, Ony opens `connections.ony` in its configuration folder (see
//! `ony_platform::paths`); failing that, mRemoteNG's `confCons.xml` in the same folder,
//! which opening converts, so an install that predates Ony's own format keeps working. When
//! neither is there, Ony creates `connections.ony`, empty and
//! protected with a new random master password: never mRemoteNG's built-in one. The
//! password goes into the system's secret store and is shown once, because mRemoteNG and
//! mRemoteNXT ask for it when they open the file.

use std::path::{Path, PathBuf};

use ony_core::{Document, Opened};
use ony_platform::{paths, secrets};

/// A master password shown once: for a file just created, or protected anew.
pub struct Created {
    pub password: String,
    /// Whether the secret store kept the password, or why not.
    pub kept: Result<(), String>,
}

/// What opening a file gave.
// Made once per window opened and unpacked at once: boxing the document would only add a step.
#[allow(clippy::large_enum_variant)]
pub enum Loaded {
    Ready(Document),
    /// The file has a master password Ony does not have: the window asks for it.
    Locked(Vec<u8>),
    Failed(String),
    /// No file: a window with New and Open.
    Empty,
    /// A new file at the path, not written yet: the window asks for its master password,
    /// offering a random one, and then makes it.
    ToCreate,
}

pub struct Startup {
    pub path: Option<PathBuf>,
    pub loaded: Loaded,
    pub created: Option<Created>,
}

impl Startup {
    pub fn empty() -> Startup {
        Startup { path: None, loaded: Loaded::Empty, created: None }
    }
}

/// The default file, created on first start.
pub fn open_default() -> Startup {
    let Some(places) = paths::Places::detect() else {
        return Startup {
            path: None,
            loaded: Loaded::Failed("No home folder: start Ony with the path of a connection file.".into()),
            created: None,
        };
    };
    // Ony's own file; then mRemoteNG's, which opening converts, so an install that predates
    // Ony's format keeps working; then a new file of Ony's own.
    let path = places.default_connections_file();
    if path.exists() {
        return open(&path);
    }
    let legacy = places.legacy_connections_file();
    if legacy.exists() {
        return open(&legacy);
    }
    create(&path)
}

/// Whether a master password is read from the secret store only after the person has proved
/// they own the computer (Touch ID; see `ony_platform::owner`). Set at launch and from Settings.
static OWNER_GATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_owner_gate(on: bool) {
    OWNER_GATE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether unlocking goes through the owner check first: asked for, and possible here.
pub fn owner_gate() -> bool {
    OWNER_GATE.load(std::sync::atomic::Ordering::Relaxed) && secrets::enabled() && ony_platform::owner::available()
}

/// Opens a file, with its master password from ONY_PASSWORD or the secret store when
/// there is one. With the owner check on, the store is not read here: the window asks first.
pub fn open(path: &Path) -> Startup {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let loaded = match std::fs::read(&path) {
        Err(e) => Loaded::Failed(format!("Could not read {}: {e}", path.display())),
        Ok(data) => {
            let password = match std::env::var("ONY_PASSWORD") {
                Ok(p) => Some(p),
                Err(_) if owner_gate() => None,
                Err(_) => secrets::master_password(&path).unwrap_or_else(|e| {
                    eprintln!("ony: {e}");
                    None
                }),
            };
            match Document::open(&data, password.as_deref()) {
                Ok(Opened::Ready(doc)) => Loaded::Ready(doc),
                Ok(Opened::NeedsPassword(_)) => Loaded::Locked(data),
                Err(e) => Loaded::Failed(crate::strings::tf("Error.ParseFailed", &[&e.to_string()])),
            }
        }
    };
    Startup { path: Some(path), loaded, created: None }
}

/// Unlocks a file with a typed password. `None` when it is not the file's.
pub fn unlock(data: &[u8], password: &str) -> Option<Document> {
    let typed = password.trim_end_matches(['\r', '\n']);
    // A generated password may come back with the dashes it was shown with.
    let ungrouped = ony_core::master_password::ungroup(typed);
    for candidate in [typed, ungrouped.as_str()] {
        if let Ok(Opened::Ready(doc)) = Document::open(data, Some(candidate)) {
            // A file under the built-in password is not unlocked by it; one whose signature
            // failed is, and says so once it is open.
            if doc.read_only() != Some(ony_core::ReadOnlyReason::BuiltInPassword) {
                return Some(doc);
            }
        }
    }
    None
}

/// A new, empty file at `path`, with a new random master password.
/// A window for a new file at `path`. Nothing is written until the person has settled on
/// its master password ([`create_with`]).
pub fn create(path: &Path) -> Startup {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    Startup { path: Some(path), loaded: Loaded::ToCreate, created: None }
}

/// Makes the new file with `password`: checked against the rules, kept in the secret store,
/// then written (an existing file goes to backups/ first).
pub fn create_with(path: &Path, password: &str) -> Result<(Document, Created), String> {
    let fail = |what: &str, e: &dyn std::fmt::Display| format!("Could not create {}: {what}: {e}", path.display());
    let doc = Document::new_empty_with(password).map_err(|e| match e {
        ony_core::document::ProtectError::Policy(p) => crate::master::policy_text(&p),
        e => fail("no master password", &e),
    })?;
    let password = password.to_owned();
    let text = doc.save().map_err(|e| fail("could not write the file", &e))?;
    if let Some(dir) = path.parent() {
        paths::create_private_dir(dir).map_err(|e| fail("could not create the folder", &e))?;
    }
    // The password is kept before the file exists: a file whose password went nowhere would
    // be locked for good if the window never showed it.
    let kept = secrets::set_master_password(path, &password).map_err(|e| e.to_string());
    // An existing file was chosen in a save dialog that asked to replace it, and goes to
    // backups/ first; write_document sorts that out, and refuses to change its format.
    crate::save::write_document(path, &text, ony_platform::files::DEFAULT_BACKUP_KEEP)
        .map_err(|e| fail("could not write the file", &e))?;
    Ok((doc, Created { password, kept }))
}
