// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Builds the tables of built-in pictures: the connection icons (`resources/icons/*.svg`,
//! named by the `Icon` attribute's value) and the interface's own (`resources/ui-icons`:
//! protocols, folders). On Windows also puts Ony's icon into `ony.exe`. Also gives the code the
//! commit it is built from, as `ONY_COMMIT`.

use std::path::PathBuf;
use std::process::Command;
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

/// The commit being built, as its short id: `ONY_COMMIT` when set (an upstream build gives
/// the branch's commit, not the one it adds for the version), otherwise the checkout's HEAD;
/// "unknown" outside a git checkout, such as a build from a source archive.
fn commit() -> String {
    println!("cargo:rerun-if-env-changed=ONY_COMMIT");
    if let Ok(given) = env::var("ONY_COMMIT") {
        let given = given.trim();
        if !given.is_empty() {
            return given.chars().take(7).collect();
        }
    }
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(&dir)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    // Built again when HEAD moves: a checkout, a commit, a pull. Only files that are there, as
    // cargo runs this every time for one that is not.
    let watch = |path: &str| {
        let path = dir.join(path);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    };
    if let Some(head) = git(&["rev-parse", "--git-path", "HEAD"]) {
        watch(&head);
    }
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        if let Some(path) = git(&["rev-parse", "--git-path", &branch]) {
            watch(&path);
        }
        if let Some(path) = git(&["rev-parse", "--git-path", "packed-refs"]) {
            watch(&path);
        }
    }
    git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".to_owned())
}

fn main() {
    println!("cargo:rustc-env=ONY_COMMIT={}", commit());
    let mut out = String::new();
    table("CONNECTION_ICONS", "icons", &mut out);
    table("UI_ICONS", "ui-icons", &mut out);
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out_dir.join("connection_icons.rs"), out).unwrap();
    #[cfg(windows)]
    windows_icon(&out_dir);
}
