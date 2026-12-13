#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts a throwaway PostgreSQL for ony-db's tests, under target/pg-test, on 127.0.0.1:55432
# with TLS (a self-signed certificate) and two databases, then prints the line that points the
# tests at it. `scripts/pg-test-server.sh stop` stops it and removes it.
#
# Needs PostgreSQL's server programs: `brew install postgresql@17` on macOS, the distribution's
# postgresql package on Linux (set PG_BIN to its bin folder if they are not on the PATH).
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/pg-test"
PORT=55432
PASSWORD=ony-test-pw
if [[ -z "${PG_BIN:-}" ]]; then
    for d in /opt/homebrew/opt/postgresql@17/bin /usr/local/opt/postgresql@17/bin /usr/lib/postgresql/*/bin; do
        [[ -x "$d/initdb" ]] && PG_BIN="$d" && break
    done
fi
PG_BIN="${PG_BIN:-$(dirname "$(command -v initdb)")}"

if [[ "${1:-}" == "stop" ]]; then
    [[ -d "$DIR/data" ]] && "$PG_BIN/pg_ctl" -D "$DIR/data" -m fast -w stop >/dev/null || true
    rm -rf "$DIR"
    exit 0
fi

if [[ ! -d "$DIR/data" ]]; then
    mkdir -p "$DIR"
    printf '%s\n' "$PASSWORD" > "$DIR/pw"
    "$PG_BIN/initdb" -D "$DIR/data" -U ony_admin --pwfile="$DIR/pw" -A scram-sha-256 >/dev/null
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=ony-test" \
        -keyout "$DIR/data/server.key" -out "$DIR/data/server.crt" 2>/dev/null
    chmod 600 "$DIR/data/server.key"
    cat >> "$DIR/data/postgresql.conf" <<EOF
port = $PORT
listen_addresses = '127.0.0.1'
ssl = on
unix_socket_directories = ''
EOF
    printf 'host all all 127.0.0.1/32 scram-sha-256\n' > "$DIR/data/pg_hba.conf"
    "$PG_BIN/pg_ctl" -D "$DIR/data" -l "$DIR/log" -w start >/dev/null
    PGPASSWORD="$PASSWORD" "$PG_BIN/psql" -q -h 127.0.0.1 -p $PORT -U ony_admin -d postgres <<EOF
CREATE ROLE ony_test LOGIN PASSWORD '$PASSWORD';
CREATE DATABASE shop OWNER ony_test;
CREATE DATABASE second OWNER ony_test;
EOF
elif ! "$PG_BIN/pg_ctl" -D "$DIR/data" status >/dev/null; then
    "$PG_BIN/pg_ctl" -D "$DIR/data" -l "$DIR/log" -w start >/dev/null
fi

echo "export ONY_TEST_POSTGRES=ony_test:$PASSWORD@127.0.0.1:$PORT/shop"
