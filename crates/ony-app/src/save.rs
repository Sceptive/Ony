// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The one place in Ony that writes a connection file.
//!
//! Having exactly one is what makes "Ony never writes over an imported confCons.xml" a fact
//! about the program rather than a rule each caller has to remember. The decision cannot live
//! in `ony_platform::files::save`, because `ony-platform` does not depend on `ony-core` and
//! giving it that edge to reach the format check would be the wrong trade. So it lives here,
//! and `tests/writes.rs` holds the count of callers at one.

use std::path::Path;

use ony_core::format;
use ony_platform::{files, paths};

/// Writes `text` over `path`, refusing to change the format of a file that is already there.
///
/// The refusal is judged from the destination's own first bytes, not from its name: a
/// confCons.xml that someone renamed to connections.ony is still a confCons.xml, and the
/// picker Ony uses cannot filter by extension anyway. An absent destination is allowed, and
/// so is writing the same format as what is there, which is why this can land before Ony
/// saves anything new and change nothing.
///
/// A destination that is there but cannot be read is refused rather than written over. That
/// is a change, small and deliberate: its format cannot be checked, and the whole point here
/// is not to write over a file whose contents are not known.
pub fn write_document(path: &Path, text: &str, keep: usize) -> Result<(), String> {
    // 1 KiB is far more than format detection reads, and avoids pulling a large file into
    // memory to answer a question about its first byte.
    let existing = match files::head(path, 1024) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    format::writable_destination(existing.as_deref(), text).map_err(|r| r.to_string())?;
    match existing {
        // An existing file goes to backups/ first; a new one is created private.
        Some(_) => files::save(path, text, keep).map_err(|e| e.to_string()),
        None => paths::write_new_private_file(path, text.as_bytes()).map_err(|e| e.to_string()),
    }
}
