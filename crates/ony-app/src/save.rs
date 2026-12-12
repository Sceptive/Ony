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

/// Where a document read from `path` is saved. A `confCons.xml` becomes `<stem>.ony` beside
/// it, so the import is non-destructive: mRemoteNG keeps its own file, untouched.
///
/// Pure, and tested as such, because the conversion it decides cannot be reached by the GUI
/// suites that are not run in CI.
pub fn destination(path: &Path, opened_as: format::Format) -> std::path::PathBuf {
    match opened_as {
        format::Format::Xml => ony_destination(path),
        format::Format::Ony => path.to_path_buf(),
    }
}

/// `path` with Ony's extension: `confCons.xml` becomes `confCons.ony`, and a name that has no
/// extension gains one. A name that is already `.ony` is returned as it is, so going through
/// here twice cannot give `connections.ony.ony`.
pub fn ony_destination(path: &Path) -> std::path::PathBuf {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(format::Format::Ony.extension())) {
        return path.to_path_buf();
    }
    path.with_extension(format::Format::Ony.extension())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use ony_core::Format;

    use super::{destination, ony_destination};

    #[test]
    fn an_imported_file_is_saved_beside_itself_as_ony() {
        assert_eq!(destination(Path::new("/c/confCons.xml"), Format::Xml), PathBuf::from("/c/confCons.ony"));
        // A native file is saved where it is.
        assert_eq!(destination(Path::new("/c/connections.ony"), Format::Ony), PathBuf::from("/c/connections.ony"));
        // The folder is kept, whatever it is called.
        assert_eq!(
            destination(Path::new("/home/a/My Files/work.xml"), Format::Xml),
            PathBuf::from("/home/a/My Files/work.ony")
        );
    }

    #[test]
    fn the_extension_is_added_once_and_only_once() {
        assert_eq!(ony_destination(Path::new("notes")), PathBuf::from("notes.ony"));
        assert_eq!(ony_destination(Path::new("notes.ony")), PathBuf::from("notes.ony"));
        assert_eq!(ony_destination(Path::new("notes.ONY")), PathBuf::from("notes.ONY"));
        assert_eq!(ony_destination(Path::new("notes.xml")), PathBuf::from("notes.ony"));
        // Dots inside the name are not extensions.
        assert_eq!(ony_destination(Path::new("my.work.xml")), PathBuf::from("my.work.ony"));
        assert_eq!(ony_destination(Path::new("/a/b/c")), PathBuf::from("/a/b/c.ony"));
    }

    /// An imported file and its destination never collide by construction, so the collision
    /// the app asks about is a file that was already there.
    #[test]
    fn an_imported_file_is_never_its_own_destination() {
        for name in ["confCons.xml", "a.XML", "b", "c.yaml"] {
            let p = PathBuf::from("/c").join(name);
            assert_ne!(destination(&p, Format::Xml), p, "{name}");
        }
    }
}
