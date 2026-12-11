// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

use ony_platform::files::{back_up, head, is_backup_name, prune, save};

#[test]
fn backup_names_match_strictly() {
    assert!(is_backup_name("confCons-2026-12-09_101500.xml", "confCons", "xml"));
    assert!(!is_backup_name("confCons-2026-12-09_10150.xml", "confCons", "xml"));
    assert!(!is_backup_name("other-2026-12-09_101500.xml", "confCons", "xml"));
    assert!(!is_backup_name("confCons-copy-2026-12-09_101500.xml", "confCons", "xml"));
    assert!(!is_backup_name("confCons-2026-12-09_101500.xml.bak", "confCons", "xml"));
}

/// The extension is part of the name, so a save of one format never prunes the other's
/// backups and a restored backup holds what its name says.
#[test]
fn backup_names_are_told_apart_by_extension() {
    assert!(is_backup_name("connections-2026-12-09_101500.ony", "connections", "ony"));
    assert!(!is_backup_name("connections-2026-12-09_101500.ony", "connections", "xml"));
    assert!(!is_backup_name("connections-2026-12-09_101500.xml", "connections", "ony"));
    // A file with no extension at all is backed up without one.
    assert!(is_backup_name("notes-2026-12-09_101500", "notes", ""));
    assert!(!is_backup_name("notes-2026-12-09_101500.", "notes", ""));
    assert!(!is_backup_name("notes-2026-12-09_101500.ony", "notes", ""));
    // A base that is a prefix of another is not confused with it.
    assert!(!is_backup_name("connections-old-2026-12-09_101500.ony", "connections", "ony"));
}

#[test]
fn save_backs_up_prunes_and_replaces() {
    let dir = std::env::temp_dir().join(format!("ony-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("backups")).unwrap();
    let file = dir.join("confCons.xml");
    // Someone else's file in the folder, and another document's backup: never touched.
    std::fs::write(dir.join("backups/notes.txt"), "keep").unwrap();
    std::fs::write(dir.join("backups/other-2020-01-01_000000.xml"), "keep").unwrap();

    std::fs::write(&file, "v0").unwrap();
    for i in 1..=4 {
        back_up(&file, 3, format!("2026-01-0{i}_000000"));
    }
    let mut left: Vec<String> = std::fs::read_dir(dir.join("backups"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "confCons-2026-01-02_000000.xml",
            "confCons-2026-01-03_000000.xml",
            "confCons-2026-01-04_000000.xml",
            "notes.txt",
            "other-2020-01-01_000000.xml"
        ]
    );

    save(&file, "v1", 10).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "v1");
    // No temporary file left beside it.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    // keep 0: no new copy, and the old ones stay.
    let before = std::fs::read_dir(dir.join("backups")).unwrap().count();
    save(&file, "v2", 0).unwrap();
    assert_eq!(std::fs::read_dir(dir.join("backups")).unwrap().count(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A `.ony` save is backed up as `.ony`, and the two formats' backups in one folder are
/// pruned apart: converting a file must not delete the backups of what it was converted from.
#[test]
fn each_format_is_backed_up_and_pruned_under_its_own_extension() {
    let dir = std::env::temp_dir().join(format!("ony-files-ext-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // What a converted document leaves behind: the old XML backups.
    std::fs::create_dir_all(dir.join("backups")).unwrap();
    for i in 1..=4 {
        std::fs::write(dir.join(format!("backups/confCons-2025-01-0{i}_000000.xml")), "old").unwrap();
    }

    let file = dir.join("confCons.ony");
    std::fs::write(&file, "ony: 1\n").unwrap();
    for i in 1..=4 {
        back_up(&file, 2, format!("2026-01-0{i}_000000"));
    }
    let mut left: Vec<String> = std::fs::read_dir(dir.join("backups"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            // Every XML backup is still there: a different extension is a different series.
            "confCons-2025-01-01_000000.xml",
            "confCons-2025-01-02_000000.xml",
            "confCons-2025-01-03_000000.xml",
            "confCons-2025-01-04_000000.xml",
            // The .ony series is pruned to 2, newest kept.
            "confCons-2026-01-03_000000.ony",
            "confCons-2026-01-04_000000.ony",
        ]
    );
    // The copy holds what the file held, under a name that says so.
    assert_eq!(std::fs::read_to_string(dir.join("backups/confCons-2026-01-04_000000.ony")).unwrap(), "ony: 1\n");

    // Pruning the XML series alone leaves the .ony series untouched.
    prune(&dir.join("backups"), "confCons", "xml", 1);
    let mut after: Vec<String> = std::fs::read_dir(dir.join("backups"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    after.sort();
    assert_eq!(
        after,
        ["confCons-2025-01-04_000000.xml", "confCons-2026-01-03_000000.ony", "confCons-2026-01-04_000000.ony"]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn head_reads_at_most_what_was_asked_and_says_when_there_is_nothing() {
    let dir = std::env::temp_dir().join(format!("ony-files-head-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let file = dir.join("connections.ony");
    std::fs::write(&file, "ony: 1\n".repeat(1000)).unwrap();
    assert_eq!(head(&file, 6).unwrap(), b"ony: 1");
    // Asking for more than the file holds gives the file.
    let short = dir.join("short.ony");
    std::fs::write(&short, "ony: 1").unwrap();
    assert_eq!(head(&short, 4096).unwrap(), b"ony: 1");
    // An empty file reads as no bytes, which is not the same as nothing being there.
    let nothing = dir.join("empty.ony");
    std::fs::write(&nothing, "").unwrap();
    assert!(head(&nothing, 1024).unwrap().is_empty());
    // A file that is not there says so, so a caller can tell it apart from one it cannot open.
    assert_eq!(head(&dir.join("absent.ony"), 1024).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    std::fs::remove_dir_all(&dir).unwrap();
}
