// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The interface text, ported from mRemoteNXT's `Localization.swift`.
//!
//! Each language is a folder `resources/<language>.lproj` with string tables in Apple's
//! `.strings` format, built into the executable. `Localizable.strings` is mRemoteNXT's,
//! copied unchanged so its translations carry over; `Ony.strings` holds the keys Ony adds.
//! A key a language lacks falls back to English, and a key English lacks shows as itself.

mod format;
mod parse;

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, RwLock};

pub use format::{format, specifiers};
pub use parse::{parse, ParseError};

include!(concat!(env!("OUT_DIR"), "/bundled.rs"));

/// The preference value meaning "the system's language".
pub const AUTO: &str = "auto";
/// The language every key has.
pub const ENGLISH: &str = "en";

type Table = HashMap<String, &'static str>;

/// The languages built in, sorted by code.
pub fn languages() -> Vec<&'static str> {
    BUNDLED.iter().map(|(code, _)| *code).collect()
}

/// The raw tables of `language`, by table name, for checks.
pub fn bundled_tables(language: &str) -> Option<&'static [(&'static str, &'static str)]> {
    BUNDLED.iter().find(|(code, _)| *code == language).map(|(_, tables)| *tables)
}

/// The language a choice means: `auto` takes the first preferred language that is built
/// in, matching `pt-BR` exactly or `pt` to the first `pt-…`, and English otherwise; any
/// other choice is used when built in.
pub fn resolve(choice: &str, preferred: &[String]) -> String {
    let bundled = languages();
    if choice != AUTO {
        if bundled.contains(&choice) {
            return choice.to_owned();
        }
        return ENGLISH.to_owned();
    }
    let Some(first) = preferred.first() else { return ENGLISH.to_owned() };
    let first = first.replace('_', "-");
    if let Some(exact) = bundled.iter().find(|b| b.eq_ignore_ascii_case(&first)) {
        return (*exact).to_owned();
    }
    let base: String = first.chars().take(2).collect::<String>().to_lowercase();
    bundled
        .iter()
        .find(|b| b.to_lowercase() == base || b.to_lowercase().starts_with(&format!("{base}-")))
        .map(|b| (*b).to_owned())
        .unwrap_or_else(|| ENGLISH.to_owned())
}

/// The system's preferred languages, most preferred first.
pub fn system_languages() -> Vec<String> {
    sys_locale::get_locales().collect()
}

/// A language's name in that language, as the language menu shows it.
pub fn display_name(code: &str) -> String {
    let name = match code {
        "cs" => "Čeština",
        "de" => "Deutsch",
        "en" => "English",
        "es" => "Español",
        "fr" => "Français",
        "it" => "Italiano",
        "ja" => "日本語",
        "nl" => "Nederlands",
        "pl" => "Polski",
        "pt-BR" => "Português (Brasil)",
        "ro" => "Română",
        "ru" => "Русский",
        "tr" => "Türkçe",
        "uk" => "Українська",
        "zh-Hans" => "简体中文",
        _ => return code.to_uppercase(),
    };
    name.to_owned()
}

fn load(language: &str) -> &'static Table {
    static LOADED: OnceLock<Mutex<HashMap<String, &'static Table>>> = OnceLock::new();
    let mut loaded = LOADED.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = loaded.get(language) {
        return t;
    }
    let mut table = Table::new();
    for (_, text) in bundled_tables(language).unwrap_or(&[]) {
        // A table that does not parse is caught by the tests; here it only loses its keys.
        if let Ok(pairs) = parse(text) {
            for (k, v) in pairs {
                table.insert(k, Box::leak(v.into_boxed_str()));
            }
        }
    }
    // Loaded once per language and kept for the life of the process, so the text can be
    // handed out as `&'static str`.
    let table: &'static Table = Box::leak(Box::new(table));
    loaded.insert(language.to_owned(), table);
    table
}

static CURRENT: RwLock<Option<String>> = RwLock::new(None);

/// Switches the interface to `choice` (a language code or [`AUTO`]) and returns the
/// language it resolves to.
pub fn set_language(choice: &str) -> String {
    let language = resolve(choice, &system_languages());
    load(&language);
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(language.clone());
    language
}

/// The language in use.
pub fn language() -> String {
    CURRENT.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| ENGLISH.to_owned())
}

/// The text for `key` in the current language, English when it has none there, and the key
/// itself when English has none either.
pub fn t(key: &str) -> &'static str {
    let language = language();
    if let Some(v) = load(&language).get(key) {
        return v;
    }
    if let Some(v) = load(ENGLISH).get(key) {
        return v;
    }
    Box::leak(key.to_owned().into_boxed_str())
}

/// [`t`] with `%@`, `%d` and `%1$@` filled from `args`.
pub fn tf(key: &str, args: &[&str]) -> String {
    format(t(key), args)
}
