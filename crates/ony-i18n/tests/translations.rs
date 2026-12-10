// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The checks of mRemoteNXT's `scripts/check-translations.py`, on the tables built in:
//! every table parses, repeats no key, has no key English lacks, and reads the same format
//! arguments as English. A missing key only falls back to English, so it is allowed.

use std::collections::{HashMap, HashSet};

use ony_i18n::{bundled_tables, languages, parse, specifiers};

fn table(language: &str) -> HashMap<String, String> {
    let mut all = HashMap::new();
    for (name, text) in bundled_tables(language).unwrap() {
        let pairs = parse(text).unwrap_or_else(|e| panic!("{language}.lproj/{name}.strings: {e}"));
        let mut seen = HashSet::new();
        for (k, v) in pairs {
            assert!(seen.insert(k.clone()), "{language}.lproj/{name}.strings repeats \"{k}\"");
            assert!(all.insert(k.clone(), v).is_none(), "{language}.lproj: \"{k}\" is in two tables");
        }
    }
    all
}

#[test]
fn every_translation_matches_english() {
    let english = table("en");
    assert!(english.len() > 500);
    for language in languages() {
        for (key, value) in table(language) {
            let Some(en) = english.get(&key) else { panic!("{language}.lproj has \"{key}\", which English does not") };
            assert_eq!(
                specifiers(&value),
                specifiers(en),
                "{language}.lproj \"{key}\" reads other arguments than English"
            );
        }
    }
}

#[test]
fn auto_picks_the_system_language() {
    use ony_i18n::resolve;
    let p = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(resolve("auto", &p(&["ro-RO", "en"])), "ro");
    assert_eq!(resolve("auto", &p(&["pt-PT"])), "pt-BR");
    assert_eq!(resolve("auto", &p(&["pt-BR"])), "pt-BR");
    assert_eq!(resolve("auto", &p(&["ja-JP"])), "en");
    assert_eq!(resolve("fr", &p(&["ro"])), "fr");
    assert_eq!(resolve("xx", &p(&["ro"])), "en");
}

#[test]
fn falls_back_to_english_then_the_key() {
    ony_i18n::set_language("ro");
    assert_eq!(ony_i18n::t("Toolbar.NewFolder"), "Folder nou");
    assert_eq!(ony_i18n::t("No.Such.Key"), "No.Such.Key");
}
