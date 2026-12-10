// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Builds the tables of built-in pictures: the connection icons (`resources/icons/*.svg`,
//! named by the `Icon` attribute's value) and the interface's own (`resources/ui-icons`:
//! protocols, folders).

use std::path::PathBuf;
use std::{env, fs};

fn table(name: &str, folder: &str, out: &mut String) {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../resources").join(folder);
    let dir = dir.canonicalize().unwrap();
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut icons: Vec<(String, PathBuf)> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "svg"))
        .map(|p| (p.file_stem().unwrap().to_string_lossy().into_owned(), p))
        .collect();
    icons.sort();
    out.push_str(&format!("static {name}: &[(&str, &[u8])] = &[\n"));
    for (name, path) in &icons {
        println!("cargo:rerun-if-changed={}", path.display());
        out.push_str(&format!("    ({name:?}, include_bytes!({:?})),\n", path.display().to_string()));
    }
    out.push_str("];\n");
}

fn main() {
    let mut out = String::new();
    table("CONNECTION_ICONS", "icons", &mut out);
    table("UI_ICONS", "ui-icons", &mut out);
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("connection_icons.rs"), out).unwrap();
}
