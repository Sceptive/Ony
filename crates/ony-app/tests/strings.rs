// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Every key the interface asks for with `t("…")` or `tf("…")` has English text: a key
//! without it shows as the key.

use std::collections::BTreeSet;

#[test]
fn every_key_in_the_code_has_english_text() {
    let english: BTreeSet<String> = ony_i18n::bundled_tables("en")
        .unwrap()
        .iter()
        .flat_map(|(_, text)| ony_i18n::parse(text).unwrap())
        .map(|(k, _)| k)
        .collect();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut missing = BTreeSet::new();
    for entry in std::fs::read_dir(src).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for call in ["t(\"", "tf(\""] {
            for (i, _) in text.match_indices(call) {
                // Not `format!("…{m}")` style keys, and not an identifier ending in t/tf.
                let before = text[..i].chars().last();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let rest = &text[i + call.len()..];
                let key = &rest[..rest.find('"').unwrap()];
                if !english.contains(key) {
                    missing.insert(format!("{key} ({})", path.file_name().unwrap().to_string_lossy()));
                }
            }
        }
    }
    assert!(missing.is_empty(), "keys without English text:\n{}", missing.into_iter().collect::<Vec<_>>().join("\n"));
}
