#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts a throwaway Oracle Database Free for ony-db's tests in a container named
# ony-oracle-test, on 127.0.0.1:51521, with the user ony_test in the pluggable database
# FREEPDB1 and a random password kept in target/oracle-test/pw, then prints the line that
# points the tests at it. `scripts/oracle-test-server.sh stop` removes it.
#
# The image is gvenzl/oracle-free, which has an arm64 build, so it runs natively on Apple
# silicon. Only the test server is a container: Ony itself is built natively by
# scripts/build.sh.
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/oracle-test"
NAME=ony-oracle-test
PORT=51521
IMAGE=gvenzl/oracle-free:23-slim-faststart

if [[ "${1:-}" == "stop" ]]; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    rm -rf "$DIR"
    exit 0
fi

mkdir -p "$DIR"
if [[ ! -s "$DIR/pw" ]]; then
    (umask 077 && printf 'Ony%s9x\n' "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 20)" > "$DIR/pw")
fi
if ! docker ps --format '{{.Names}}' | grep -qx "$NAME"; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker run -d --name "$NAME" \
        -e "ORACLE_PASSWORD=$(cat "$DIR/pw")" -e APP_USER=ony_test -e "APP_USER_PASSWORD=$(cat "$DIR/pw")" \
        -p "127.0.0.1:$PORT:1521" "$IMAGE" >/dev/null
    # The image says so in its log once the database is open and the user made.
    for _ in $(seq 150); do
        docker logs "$NAME" 2>&1 | grep -q "DATABASE IS READY TO USE" && break
        sleep 2
    done
fi

echo "export ONY_TEST_ORACLE=\"ony_test:\$(cat $DIR/pw)@127.0.0.1:$PORT/FREEPDB1\""
