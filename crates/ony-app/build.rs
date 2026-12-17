// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Builds the tables of built-in pictures: the connection icons (`resources/icons/*.svg`,
//! named by the `Icon` attribute's value) and the interface's own (`resources/ui-icons`:
//! protocols, folders). On Windows also puts Ony's icon into `ony.exe`.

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

/// The icon of `ony.exe`, for Explorer, the taskbar and the title bars: GPUI gives its windows
/// the icon that has the number 1.
#[cfg(windows)]
fn windows_icon(out_dir: &std::path::Path) {
    let icon = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../packaging/windows/Ony.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let script = out_dir.join("ony.rc");
    fs::write(&script, format!("1 ICON \"{}\"\n", icon.display().to_string().replace('\\', "/"))).unwrap();
    embed_resource::compile(&script, embed_resource::NONE).manifest_required().unwrap();
}

fn main() {
    let mut out = String::new();
    table("CONNECTION_ICONS", "icons", &mut out);
    table("UI_ICONS", "ui-icons", &mut out);
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out_dir.join("connection_icons.rs"), out).unwrap();
    #[cfg(windows)]
    windows_icon(&out_dir);
}
