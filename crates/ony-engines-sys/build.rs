// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Compiles the RDP engine (c/rdp) against FreeRDP 3, found with pkg-config: Homebrew's
//! `freerdp` on macOS. Phase 2 is macOS only; Linux and Windows come with their own builds.

fn main() {
    println!("cargo:rerun-if-changed=c");
    println!("cargo:rerun-if-env-changed=PKG_CONFIG_PATH");
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target != "macos" {
        // Built nowhere else yet: the crate is empty there and Ony has no RDP.
        return;
    }
    let probe = std::env::var_os("CARGO_FEATURE_TEST_SERVER").is_some();

    let mut libs = vec!["freerdp3", "freerdp-client3", "winpr3", "openssl"];
    if probe {
        libs.push("freerdp-server3");
    }
    let mut includes = Vec::new();
    for lib in libs {
        let found = pkg_config::Config::new()
            .cargo_metadata(true)
            .probe(lib)
            .unwrap_or_else(|e| panic!("{lib} not found with pkg-config (brew install freerdp): {e}"));
        includes.extend(found.include_paths);
    }

    let mut build = cc::Build::new();
    build
        .includes(&includes)
        .include("c/rdp")
        .flag("-std=gnu11")
        .flag("-fno-strict-aliasing")
        // The sources are mRemoteNXT's, kept as they are; their warnings are theirs.
        .warnings(false);
    if probe {
        // RDPProbe.c includes RDPCore.c itself.
        build.file("c/test/RDPProbe.c").file("c/test/RDPTestServer.c").include("c/test");
    } else {
        build.file("c/rdp/RDPCore.c");
    }
    build.file("c/rdp/RDPSound.c").compile("ony_engines");

    // zlib: the diagnostic log's rotated files are gzipped.
    println!("cargo:rustc-link-lib=z");
    for framework in ["CoreFoundation", "AudioToolbox", "CoreAudio"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
