#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Builds Ony on this machine, for this machine: macOS, Linux, or Windows under Git Bash/MSYS2.
# Nothing is built in a container or VM; the target is the host Rust reports (`rustc -vV`).
#
#   scripts/build.sh [options]
#
#   --install-deps       first install the missing system prerequisites in build/deps.env
#                        (scripts/install-deps.sh; on Linux with apt, dnf, pacman or zypper
#                        and sudo). Without it, a missing prerequisite stops the build,
#                        unless ONY_SKIP_DEPS_CHECK=1.
#   --debug              debug build (default: release)
#   --test               also run fmt check, clippy and the test suites
#   --test-servers       --test, with the tests that need a server (databases, SFTP, VNC's TLS)
#                        run against throwaway ones in Docker (scripts/test-servers.sh);
#                        without it those tests skip themselves
#   --clean              remove target/ and dist/ first
#   --package            then package for this OS (scripts/package-<os>.sh; release only)
#   -h, --help           this text
#
# Result: dist/<target>/ with the binaries and BUILDINFO (version, commit, toolchain, and the
# source fingerprint the package scripts check, so they never bundle a build of older code).
# Packaging settings (signing, update feed) are read from the environment by the package scripts.
#
# On macOS, ONY_SIGN_IDENTITY (a certificate in the keychain, e.g. "Developer ID Application:
# …" or "Apple Development: …") also signs the binaries in dist/. The keychain ties the
# passwords Ony stores to the program's signature: unsigned builds get a new one each time, so
# every rebuild is refused the passwords an earlier build stored. Signed with one certificate,
# every build keeps access.

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

profile=release
run_tests=0
test_servers=0
clean=0
install_deps=0
package=0

usage() { sed -n '4,21p' "$0" | sed 's/^# \{0,1\}//'; }

while [ $# -gt 0 ]; do
    case "$1" in
        --install-deps) install_deps=1 ;;
        --debug) profile=debug ;;
        --test) run_tests=1 ;;
        --test-servers) run_tests=1; test_servers=1 ;;
        --clean) clean=1 ;;
        --package) package=1 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done

step() { printf '\n==> %s\n' "$*"; }
die() { echo "error: $*" >&2; exit 1; }

# --- The environment -------------------------------------------------------------------------

command -v cargo >/dev/null || die "cargo not found; install Rust from https://rustup.rs"
command -v rustc >/dev/null || die "rustc not found; install Rust from https://rustup.rs"

target=$(rustc -vV | sed -n 's/^host: //p')
[ -n "$target" ] || die "could not read the host target from rustc -vV"

case "$target" in
    *-apple-darwin) os=macos ;;
    *-linux-*) os=linux ;;
    *-windows-*) os=windows ;;
    *) die "unsupported host $target" ;;
esac
exe=""
[ "$os" = windows ] && exe=.exe

# Rust's minimum version, from Cargo.toml.
need=$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)
have=$(rustc --version | awk '{print $2}')
if [ -n "$need" ] && [ "$(printf '%s\n%s\n' "$need" "$have" | sort -V | head -1)" != "$need" ]; then
    die "Rust $have is older than the $need Ony needs; run: rustup update"
fi

# --- System prerequisites (build/deps.env) ---------------------------------------------------

if [ "$install_deps" = 1 ]; then
    step "Installing prerequisites"
    scripts/install-deps.sh
elif [ -n "${ONY_SKIP_DEPS_CHECK:-}" ]; then
    step "Prerequisites"
    echo "(skipped: ONY_SKIP_DEPS_CHECK is set)"
else
    step "Prerequisites"
    # The app is built with GPUI now, so a missing prerequisite is a failed build later.
    # install-deps.sh only reports what is not needed yet (the web view's packages, and the
    # run-time Vulkan driver and desktop portal), so a non-zero exit stops the build here.
    scripts/install-deps.sh --check \
        || die "missing prerequisites (above); run scripts/build.sh --install-deps, or set ONY_SKIP_DEPS_CHECK=1 to build anyway"
fi

# Asked now, rather than after the whole build.
[ "$test_servers" = 0 ] || scripts/test-servers.sh check

# --- Windows: the RDP engine's C libraries (vcpkg.json) --------------------------------------

if [ "$os" = windows ]; then
    step "C libraries (vcpkg)"
    # shellcheck source=../build/deps.env
    . build/deps.env
    vcpkg="${VCPKG_ROOT:+$VCPKG_ROOT/vcpkg.exe}"
    [ -n "$vcpkg" ] && [ -x "$vcpkg" ] || vcpkg=$(command -v vcpkg 2>/dev/null || true)
    [ -n "$vcpkg" ] || die "vcpkg not found: set VCPKG_ROOT (see build/deps.env)"
    # Quick when nothing changed; the first time it builds FreeRDP and OpenSSL.
    "$vcpkg" install --triplet "$WINDOWS_VCPKG_TRIPLET" --x-install-root=vcpkg_installed --no-print-usage
    # Where crates/ony-engines-sys/build.rs finds them.
    export ONY_VCPKG_INSTALLED="$root/vcpkg_installed/$WINDOWS_VCPKG_TRIPLET"
fi

cargo_flags=()
[ "$profile" = release ] && cargo_flags+=(--release)

echo "Ony build: $target ($os), $profile, rustc $have"

if [ "$clean" = 1 ]; then
    step "Cleaning"
    cargo clean
    rm -rf dist
fi

# --- Build -----------------------------------------------------------------------------------

# What the build is made from, taken before it starts: a file changed while it compiles then
# fails the package scripts' check (scripts/ensure-build.sh) rather than slipping through.
source_fingerprint=$(scripts/source-fingerprint.sh)

step "Building the Rust workspace"
cargo build --locked --workspace ${cargo_flags[@]+"${cargo_flags[@]}"}

# Collected now: `cargo test` rebuilds the binaries with the dev-dependencies' features (the
# RDP test server among them), and those builds are not the ones to ship.
step "Collecting dist/$target"
out="dist/$target"
rm -rf "$out"
mkdir -p "$out"
binaries=(ony onyprobe ony-askpass)
for bin in "${binaries[@]}"; do
    cp "target/$profile/$bin$exe" "$out/"
done
# The RDP test server (ony-engines-sys' test-server feature) must never reach a binary that
# is shipped: it listens, and it is only ever wanted inside `cargo test`.
case "$os" in
    macos) links=$(otool -L "$out/ony" 2>/dev/null || true) ;;
    linux) links=$(ldd "$out/ony" 2>/dev/null || true) ;;
    *) links="" ;;
esac
if printf '%s' "$links" | grep -q freerdp-server; then
    die "dist/$target/ony links the RDP test server: a test build was collected"
fi
# On Windows FreeRDP is inside ony.exe, so there is no library to see: the test server's
# own message is looked for instead (c/test/RDPTestServer.c).
if [ "$os" = windows ] && grep -aq 'rdptest: could not make the certificate' "$out/ony$exe"; then
    die "dist/$target/ony$exe contains the RDP test server: a test build was collected"
fi

# --- Checks ----------------------------------------------------------------------------------

if [ "$run_tests" = 1 ]; then
    step "Format check"
    cargo fmt --all --check
    step "Clippy"
    cargo clippy --locked --workspace --all-targets ${cargo_flags[@]+"${cargo_flags[@]}"} -- -D warnings
    if [ "$test_servers" = 1 ]; then
        step "Test servers"
        # Whatever happens next, the servers started here go; ones already running stay.
        trap 'scripts/test-servers.sh stop --started' EXIT
        scripts/test-servers.sh start
        # shellcheck source=/dev/null
        . target/test-servers/env
    fi
    step "Tests"
    cargo test --locked --workspace ${cargo_flags[@]+"${cargo_flags[@]}"}
    if [ "$test_servers" = 1 ]; then
        step "Removing the test servers"
        trap - EXIT
        scripts/test-servers.sh stop --started
    fi
fi

# --- Output ----------------------------------------------------------------------------------


if [ "$os" = macos ] && [ -n "${ONY_SIGN_IDENTITY:-}" ]; then
    step "Signing with $ONY_SIGN_IDENTITY"
    for bin in "${binaries[@]}"; do
        # One identifier for all of them: the keychain item stays Ony's, whichever runs.
        codesign --force --options runtime --identifier "${ONY_BUNDLE_ID:-com.sceptive.ony}" \
            --sign "$ONY_SIGN_IDENTITY" "$out/$bin"
    done
elif [ "$os" = macos ]; then
    echo "(ONY_SIGN_IDENTITY not set: dist/ binaries are signed ad hoc, so each rebuild is a new"
    echo " program to the keychain and must be allowed again to use the passwords Ony stored)"
fi

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
commit=$(git rev-parse --short HEAD 2>/dev/null || echo "none")
dirty=""
[ -n "$(git status --porcelain 2>/dev/null)" ] && dirty=" (uncommitted changes)"
{
    echo "version:   $version"
    echo "commit:    $commit$dirty"
    echo "target:    $target"
    echo "profile:   $profile"
    echo "toolchain: $(rustc --version)"
    echo "source:    $source_fingerprint"
    echo "built:     $(date -u +%Y-%m-%dT%H:%M:%SZ)"
} > "$out/BUILDINFO"

echo
cat "$out/BUILDINFO"
echo "Binaries:  $(cd "$out" && ls | grep -v BUILDINFO | tr '\n' ' ')"

if [ "$package" = 1 ]; then
    [ "$profile" = release ] || die "--package needs a release build (leave out --debug)"
    case "$os" in
        macos) scripts/package-macos.sh ;;
        linux) scripts/package-linux.sh ;;
        windows) powershell -NoProfile -ExecutionPolicy Bypass -File scripts/package-windows.ps1 ;;
    esac
fi
