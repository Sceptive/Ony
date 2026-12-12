// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! That Ony still has one place that writes a connection file.
//!
//! `save::write_document` is what refuses to write one format over another, so the guarantee
//! is only as good as it being the only writer. A scan is a blunt instrument, but it is the
//! only thing that keeps this true against a change made a year from now that reaches for
//! `files::save` because it is `pub` and to hand.

use std::collections::BTreeSet;

/// Files allowed to call the writing functions directly: the choke point itself, and nothing
/// else. Add to this list only with a reason that survives being read out loud.
const ALLOWED: &[(&str, &str)] = &[("save.rs", "files::save"), ("save.rs", "write_new_private_file")];

#[test]
fn only_one_place_writes_a_connection_file() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = BTreeSet::new();
    for entry in std::fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        for call in ["files::save", "write_new_private_file"] {
            for (i, _) in text.match_indices(call) {
                // Not a mention in a comment or a doc comment, which is where the reason for
                // the one choke point is written down.
                let line_start = text[..i].rfind('\n').map_or(0, |n| n + 1);
                if text[line_start..i].trim_start().starts_with("//") {
                    continue;
                }
                if !ALLOWED.contains(&(name.as_str(), call)) {
                    found.insert(format!("{name} calls {call}"));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "a connection file is written outside save::write_document:\n{}\n\nRoute it through \
         save::write_document, which is what refuses to write one format over another.",
        found.into_iter().collect::<Vec<_>>().join("\n")
    );
}

/// The scan is worth nothing if it cannot see a call, so hold it to finding a planted one.
#[test]
fn the_scan_would_notice_a_new_writer() {
    let text = "fn sneaky() {\n    ony_platform::files::save(p, t, 10).unwrap();\n}\n";
    let mut hits = 0;
    for (i, _) in text.match_indices("files::save") {
        let line_start = text[..i].rfind('\n').map_or(0, |n| n + 1);
        if !text[line_start..i].trim_start().starts_with("//") {
            hits += 1;
        }
    }
    assert_eq!(hits, 1);
    // And that it does not trip over the mention in a comment.
    let commented = "// never call files::save from here\n";
    let i = commented.find("files::save").unwrap();
    assert!(commented[..i].trim_start().starts_with("//"));
}
