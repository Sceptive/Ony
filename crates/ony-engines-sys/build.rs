// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Compiles the RDP engine (c/rdp) against FreeRDP 3: Homebrew's `freerdp` on macOS and the
//! distribution's packages on Linux, found with pkg-config, and on Windows the static
//! libraries vcpkg builds from vcpkg.json (build/deps.env), found through their .pc files
//! read here. The sound backend differs: macOS plays through AudioQueue (RDPSound.c),
//! elsewhere FreeRDP's own backends do and nothing is registered (RDPSoundNone.c).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=c");
    println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");
    println!("cargo:rerun-if-env-changed=ONY_VCPKG_INSTALLED");
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let apple = target == "macos";
    let windows = target == "windows";
    if !apple && target != "linux" && !windows {
        // Elsewhere the crate is empty and Ony has no RDP.
        return;
    }
    let probe = std::env::var_os("CARGO_FEATURE_TEST_SERVER").is_some();

    // libjpeg and zlib are the VNC engine's: Tight's JPEG rectangles and the zlib encodings.
    let mut libs = vec!["freerdp3", "freerdp-client3", "winpr3", "openssl", "libjpeg", "zlib"];
    if probe {
        libs.push("freerdp-server3");
    }
    let includes = if windows { vcpkg(&libs) } else { pkg_config(&libs, apple) };

    let mut build = cc::Build::new();
    build
        .includes(&includes)
        .include("c/rdp")
        .include("c/common")
        // The sources are mRemoteNXT's, kept as they are; their warnings are theirs.
        .warnings(false);
    if windows {
        // MSVC: C11 with its atomics (stdatomic.h), and the POSIX names the engine uses
        // (unlink, strdup, fileno) without the deprecation notices.
        build
            .flag("/std:c11")
            .flag("/experimental:c11atomics")
            .define("_CRT_NONSTDC_NO_DEPRECATE", None)
            .define("_CRT_SECURE_NO_WARNINGS", None);
    } else {
        build.flag("-std=gnu11").flag("-fno-strict-aliasing");
    }
    if probe {
        // RDPProbe.c includes RDPCore.c itself.
        build.file("c/test/RDPProbe.c").file("c/test/RDPTestServer.c").include("c/test");
    } else {
        build.file("c/rdp/RDPCore.c");
    }
    build.file(if apple { "c/rdp/RDPSound.c" } else { "c/rdp/RDPSoundNone.c" });
    build.compile("ony_engines");

    vnc(&includes, windows, probe);
    if apple {
        for framework in ["CoreFoundation", "AudioToolbox", "CoreAudio"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}

/// The VNC engine: VNCCore.c over the client half of LibVNCServer 0.9.15 (c/libvncclient,
/// mRemoteNXT's copy, configured by its hand-written include/rfb/rfbconfig.h), with the fake
/// server for the tests. Its own library, so upstream's code builds with its own include
/// paths and defines.
fn vnc(includes: &[PathBuf], windows: bool, probe: bool) {
    let mut build = cc::Build::new();
    build
        .includes(includes)
        .include("c/libvncclient/include")
        .include("c/libvncclient/src/common")
        .include("c/vnc")
        .include("c/common")
        .warnings(false);
    if windows {
        // Upstream's own test for Windows, made before rfbconfig.h is read; and Winsock 2
        // without the old winsock.h that windows.h would otherwise bring in first.
        build
            .flag("/std:c11")
            .flag("/experimental:c11atomics")
            .define("WIN32", None)
            .define("WIN32_LEAN_AND_MEAN", None)
            .define("_WIN32_WINNT", "0x0A00")
            .define("_CRT_NONSTDC_NO_DEPRECATE", None)
            .define("_CRT_SECURE_NO_WARNINGS", None)
            .define("_WINSOCK_DEPRECATED_NO_WARNINGS", None);
    } else {
        build.flag("-std=gnu11").flag("-fno-strict-aliasing");
    }
    // The files compiled alone; rre.c, corre.c, hextile.c, ultra.c, zlib.c, tight.c, trle.c,
    // zrle.c, zywrletemplate.c and vncauth.c are pulled into rfbclient.c and vncviewer.c with
    // #include, as upstream's CMake list has it.
    for file in [
        "libvncclient/cursor.c",
        "libvncclient/listen.c",
        "libvncclient/rfbclient.c",
        "libvncclient/sockets.c",
        "libvncclient/tls_openssl.c",
        "libvncclient/vncviewer.c",
        "common/crypto_openssl.c",
        "common/minilzo.c",
        "common/sockets.c",
        "common/turbojpeg.c",
    ] {
        build.file(format!("c/libvncclient/src/{file}"));
    }
    build.file("c/vnc/VNCCore.c");
    if probe {
        build.file("c/test/FakeVNCServer.c").include("c/test");
    }
    build.compile("ony_vnc");

    if !windows {
        // zlib: the zlib encodings, and the RDP diagnostic log's rotated files, which are
        // gzipped. pkg-config named it, and libjpeg, already; listed again here so that the
        // link order puts them after this library. On Windows they are among what the .pc
        // files name (vcpkg's libraries), linked by name in the final link.
        println!("cargo:rustc-link-lib=jpeg");
        println!("cargo:rustc-link-lib=z");
    }
}

/// macOS and Linux: pkg-config, which also tells Cargo what to link.
fn pkg_config(libs: &[&str], apple: bool) -> Vec<PathBuf> {
    let mut includes = Vec::new();
    for lib in libs {
        let found = pkg_config::Config::new().cargo_metadata(true).probe(lib).unwrap_or_else(|e| {
            let how = if apple { "brew install freerdp" } else { "scripts/install-deps.sh" };
            panic!("{lib} not found with pkg-config ({how}): {e}")
        });
        includes.extend(found.include_paths);
    }
    includes
}

/// Windows: vcpkg's static libraries. `ONY_VCPKG_INSTALLED` (scripts/build.sh sets it) or
/// vcpkg_installed/<triplet> at the workspace root.
fn vcpkg(libs: &[&str]) -> Vec<PathBuf> {
    let root = std::env::var_os("ONY_VCPKG_INSTALLED").map(PathBuf::from).unwrap_or_else(|| {
        let workspace = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
        workspace.join("vcpkg_installed").join(triplet())
    });
    let pc_dir = root.join("lib").join("pkgconfig");
    assert!(
        pc_dir.is_dir(),
        "FreeRDP's libraries are not in {}: run scripts/build.sh, which installs vcpkg.json (build/deps.env)",
        root.display()
    );
    println!("cargo:rerun-if-changed={}", pc_dir.display());
    let mut found = Found::default();
    for lib in libs {
        found.read(&pc_dir, lib);
    }
    for dir in &found.lib_dirs {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
    // The .pc files are written for Unix: they name -ldl, -lpthread, -lrt and -lm, and
    // channel libraries that a static build has inside freerdp-client3. Only the libraries
    // that are there are linked, and the Windows ones they leave out are added below.
    for lib in &found.libs {
        if found.lib_dirs.iter().any(|d| d.join(format!("{lib}.lib")).is_file()) {
            // In the final link by name (-bundle), not copied into this crate's rlib: the
            // MSVC linker then finds each symbol whatever the order the libraries come in.
            println!("cargo:rustc-link-lib=static:-bundle={lib}");
        }
    }
    for lib in WINDOWS_SYSTEM_LIBS {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
    found.includes
}

/// What the static WinPR, FreeRDP and OpenSSL call in Windows itself, which no .pc file says.
const WINDOWS_SYSTEM_LIBS: &[&str] = &[
    "advapi32", "bcrypt", "credui", "crypt32", "dbghelp", "gdi32", "iphlpapi", "ncrypt", "ntdsapi", "ole32",
    "oleaut32", "rpcrt4", "secur32", "shell32", "shlwapi", "user32", "userenv", "winmm", "ws2_32", "wtsapi32",
];

/// The triplet of the target's architecture, as build/deps.env names it.
fn triplet() -> String {
    let deps = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/deps.env"))
        .expect("build/deps.env");
    deps.lines()
        .find_map(|l| l.strip_prefix("WINDOWS_VCPKG_TRIPLET="))
        .map(|v| v.trim_matches('"').to_owned())
        .expect("WINDOWS_VCPKG_TRIPLET in build/deps.env")
}

/// What the .pc files say, gathered the way `pkg-config --static --cflags --libs` does:
/// every package once, the ones each requires after it, libraries in the order they come.
#[derive(Default)]
struct Found {
    seen: HashSet<String>,
    includes: Vec<PathBuf>,
    lib_dirs: Vec<PathBuf>,
    libs: Vec<String>,
}

impl Found {
    fn read(&mut self, dir: &Path, package: &str) {
        if !self.seen.insert(package.to_owned()) {
            return;
        }
        let path = dir.join(format!("{package}.pc"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut vars: HashMap<String, String> = HashMap::new();
        // pcfiledir is pkg-config's own: the folder the file is in.
        vars.insert("pcfiledir".into(), dir.display().to_string().replace('\\', "/"));
        let mut fields: HashMap<String, String> = HashMap::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let assignment = line.find('=');
            let field = line.find(':');
            match (assignment, field) {
                (Some(a), f) if f.is_none_or(|f| a < f) => {
                    let value = expand(line[a + 1..].trim(), &vars);
                    vars.insert(line[..a].trim().to_owned(), value);
                }
                (_, Some(f)) => {
                    fields.insert(line[..f].trim().to_owned(), expand(line[f + 1..].trim(), &vars));
                }
                _ => {}
            }
        }
        let field = |name: &str| fields.get(name).cloned().unwrap_or_default();
        for token in words(&field("Cflags")) {
            if let Some(include) = token.strip_prefix("-I") {
                let include = PathBuf::from(include);
                if !self.includes.contains(&include) {
                    self.includes.push(include);
                }
            }
        }
        // Static libraries: what this one uses itself comes after it, as the linker wants.
        for token in words(&format!("{} {}", field("Libs"), field("Libs.private"))) {
            if let Some(dir) = token.strip_prefix("-L") {
                let dir = PathBuf::from(dir);
                if !self.lib_dirs.contains(&dir) {
                    self.lib_dirs.push(dir);
                }
            } else if let Some(lib) = token.strip_prefix("-l") {
                if !self.libs.iter().any(|l| l == lib) {
                    self.libs.push(lib.to_owned());
                }
            } else if let Some(lib) = token.strip_suffix(".lib") {
                // Some .pc files on Windows name a library as a file: ws2_32.lib.
                let lib = lib.rsplit(['/', '\\']).next().unwrap_or(lib);
                if !self.libs.iter().any(|l| l == lib) {
                    self.libs.push(lib.to_owned());
                }
            }
        }
        for required in format!("{} {}", field("Requires"), field("Requires.private")).split([',', ' ']) {
            // A name, possibly with a version after it ("winpr3 >= 3.0"); the version is
            // vcpkg's to keep, as the manifest pins it.
            let name = required.trim();
            if name.is_empty() || name.starts_with(['<', '>', '=']) || name.starts_with(|c: char| c.is_ascii_digit()) {
                continue;
            }
            self.read(dir, name);
        }
    }
}

/// `${name}` replaced by the variable's value.
fn expand(value: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &rest[start + 2..start + end];
        out.push_str(vars.get(name).map(String::as_str).unwrap_or(""));
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    out
}

/// A .pc value split into words as a shell splits it: at spaces outside double quotes, with
/// the quotes taken out (`"-L${libdir}"`, `-I"${includedir}"`).
fn words(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in value.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(word);
    }
    out
}
