// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

use ony_platform::files::{back_up, is_backup_name, save};

#[test]
fn backup_names_match_strictly() {
    assert!(is_backup_name("confCons-2026-12-09_101500.xml", "confCons"));
    assert!(!is_backup_name("confCons-2026-12-09_10150.xml", "confCons"));
    assert!(!is_backup_name("other-2026-12-09_101500.xml", "confCons"));
    assert!(!is_backup_name("confCons-copy-2026-12-09_101500.xml", "confCons"));
    assert!(!is_backup_name("confCons-2026-12-09_101500.xml.bak", "confCons"));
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
