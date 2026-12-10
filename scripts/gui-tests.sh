#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Runs the OculiX GUI suites (tests/gui) against a release build of Ony, on this Mac's
# real screen. Not in CI: run before a phase is signed off, and attach the report.
#
#   ONY_OCULIX_JAR_SHA256=<sha256> scripts/gui-tests.sh [robot options]
#
# Needs Java 11+ and Python 3.8+. The Terminal (or whatever runs this) needs Screen
# Recording and Accessibility in System Settings > Privacy & Security, since OculiX reads
# the screen and moves the mouse; leave the Mac alone while it runs.
#
# The OculiX engine, a Java program of about 160 MB, comes from the oculix-org/Operix
# releases on GitHub. It is downloaded here, once, into ~/.oculix/lib (where the oculix
# package looks for it) and used only when its SHA-256 is the one in ONY_OCULIX_JAR_SHA256,
# which you set after checking the release yourself.

set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
version=1.0.0
jar_name="operix-jvm-bridge-$version.jar"
jar_url="https://github.com/oculix-org/Operix/releases/download/jvm-bridge-$version/$jar_name"
jar="$HOME/.oculix/lib/$jar_name"

[ "$(uname)" = Darwin ] || { echo "The GUI suites run on macOS only for now."; exit 2; }
: "${ONY_OCULIX_JAR_SHA256:?set ONY_OCULIX_JAR_SHA256 to the SHA-256 of $jar_name, after checking the release}"
command -v java > /dev/null || { echo "Java 11 or newer is needed (brew install openjdk@11)."; exit 2; }

if [ ! -f "$jar" ]; then
    mkdir -p "$(dirname "$jar")"
    curl --fail --location --proto '=https' --output "$jar.part" "$jar_url"
    mv "$jar.part" "$jar"
fi
actual=$(shasum -a 256 "$jar" | cut -d' ' -f1)
if [ "$actual" != "$ONY_OCULIX_JAR_SHA256" ]; then
    echo "$jar has SHA-256 $actual, not the expected $ONY_OCULIX_JAR_SHA256: not running it."
    exit 1
fi

venv="$root/target/gui-venv"
[ -x "$venv/bin/python" ] || python3 -m venv "$venv"
"$venv/bin/python" -m pip install --quiet --require-hashes -r "$root/tests/gui/requirements.txt"

cargo build --release --manifest-path "$root/Cargo.toml" -p ony-app
report="$root/target/gui-report"
mkdir -p "$report"
ONY_GUI_BINARY="$root/target/release/ony" \
    "$venv/bin/python" -m robot --outputdir "$report" --pythonpath "$root/tests/gui" "$@" "$root/tests/gui"
echo "Report: $report/report.html"
