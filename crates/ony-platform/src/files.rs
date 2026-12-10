// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Saving a connection file, the way mRemoteNXT's `AppModel.save` does: a copy of the old
//! file into `backups/` beside it first, then the new text written atomically.

use std::path::{Path, PathBuf};

/// How many backups are kept per file unless the preferences say otherwise: mRemoteNXT's
/// default `backupKeepCount`.
pub const DEFAULT_BACKUP_KEEP: usize = 10;

/// Writes `text` over `path`: backed up first (see [`back_up`]), then through a temporary
/// file in the same folder renamed over it, so a crash leaves the old file or the new one,
/// never half of one. The file keeps its permissions.
pub fn save(path: &Path, text: &str, keep: usize) -> std::io::Result<()> {
    back_up(path, keep, chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string());
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.ony-{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let result = (|| {
        crate::paths::write_new_private_file(&tmp, text.as_bytes())?;
        if let Ok(meta) = std::fs::metadata(path) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Copies the file aside before it is overwritten, then drops the oldest copies beyond
/// `keep`: `backups/<file name without extension>-yyyy-MM-dd_HHmmss.xml`. Same shape as
/// mRemoteNG (FileBackupCreator + FileBackupPruner), with mRemoteNXT's difference: a count of
/// 0 only stops new copies, it does not delete the ones already there. Failures are ignored,
/// as there: a backup that cannot be made does not stop the save.
pub fn back_up(path: &Path, keep: usize, stamp: String) {
    if keep == 0 || !path.is_file() {
        return;
    }
    let backups = backups_dir(path);
    let _ = std::fs::create_dir_all(&backups);
    // Named after the file being saved, not a fixed "confCons": several documents can live
    // in one folder and share this backups directory.
    let base = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let _ = std::fs::copy(path, backups.join(format!("{base}-{stamp}.xml")));
    prune(&backups, &base, keep);
}

pub fn backups_dir(path: &Path) -> PathBuf {
    path.parent().unwrap_or(Path::new(".")).join("backups")
}

/// Deletes all but the newest `keep` backups of `base`. Only names that match the backup
/// naming exactly are candidates, so nothing else kept in that folder is ever deleted.
pub fn prune(dir: &Path, base: &str, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut mine: Vec<String> =
        entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| is_backup_name(n, base)).collect();
    // The stamp sorts lexicographically, so descending by name is newest first.
    mine.sort_by(|a, b| b.cmp(a));
    for name in mine.into_iter().skip(keep) {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// `^<base>-\d{4}-\d{2}-\d{2}_\d{6}\.xml$`
pub fn is_backup_name(name: &str, base: &str) -> bool {
    let Some(rest) = name.strip_prefix(base).and_then(|r| r.strip_prefix('-')).and_then(|r| r.strip_suffix(".xml"))
    else {
        return false;
    };
    let b = rest.as_bytes();
    b.len() == 17
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'_',
            _ => c.is_ascii_digit(),
        })
}
