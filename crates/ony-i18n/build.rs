// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Builds the table of languages from `resources/<language>.lproj/*.strings` at the top of
//! the repository: a new language is a folder there and no code.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../resources");
    let root = root.canonicalize().expect("resources/ at the top of the repository");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut languages: Vec<(String, Vec<PathBuf>)> = Vec::new();
    for entry in fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(code) = name.strip_suffix(".lproj") else { continue };
        println!("cargo:rerun-if-changed={}", path.display());
        let mut tables: Vec<PathBuf> = fs::read_dir(&path)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "strings"))
            .collect();
        tables.sort();
        for t in &tables {
            println!("cargo:rerun-if-changed={}", t.display());
        }
        languages.push((code.to_owned(), tables));
    }
    languages.sort();
    let mut out = String::from("pub(crate) static BUNDLED: &[(&str, &[(&str, &str)])] = &[\n");
    for (code, tables) in &languages {
        let _ = writeln!(out, "    ({code:?}, &[");
        for t in tables {
            let table = t.file_stem().unwrap().to_str().unwrap();
            let _ = writeln!(out, "        ({table:?}, include_str!({:?})),", t.display().to_string());
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\n");
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("bundled.rs"), out).unwrap();
}
