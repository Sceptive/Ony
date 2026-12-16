#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts a throwaway PostgreSQL 17 for ony-db's tests in a container named ony-pg-test, on
# 127.0.0.1:55432, with TLS (a self-signed certificate), a random password kept in
# target/pg-test/pw, a user ony_test and two databases, shop and second. Then it prints the
# line that points the tests at it. `scripts/pg-test-server.sh stop` removes it.
#
# Needs Docker. Only the test server is a container: Ony itself is built natively by
# scripts/build.sh.
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/pg-test"
NAME=ony-pg-test
PORT=55432

# Git Bash on Windows rewrites arguments that look like Unix paths (/CN=..., the container's side
# of -v) before openssl and docker see them: leave them alone, and give DIR as C:/...
export MSYS2_ARG_CONV_EXCL='*'
if command -v cygpath >/dev/null; then DIR="$(cygpath -m "$DIR")"; fi

if [[ "${1:-}" == "stop" ]]; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    rm -rf "${DIR:?}"
    exit 0
fi

mkdir -p "$DIR"
if [[ ! -s "$DIR/pw" ]]; then
    (umask 077 && printf 'Ony-%s-9x\n' "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 20)" > "$DIR/pw")
fi
if [[ ! -s "$DIR/server.crt" ]]; then
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=ony-test" \
        -keyout "$DIR/server.key" -out "$DIR/server.crt" 2>/dev/null
fi
PASSWORD="$(cat "$DIR/pw")"

# As the administrator, over TCP: the image sets up with a server of its own that listens only
# on a socket, so a login over TCP means the real one is up.
sql() { docker exec -i -e "PGPASSWORD=$PASSWORD" "$NAME" psql -q -v ON_ERROR_STOP=1 -h 127.0.0.1 -U ony_admin -d postgres; }

if ! docker ps --format '{{.Names}}' | grep -qx "$NAME"; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    # PostgreSQL refuses a key that is not its own user's, so it gets a copy.
    docker run -d --name "$NAME" -p "127.0.0.1:$PORT:5432" \
        -v "$DIR/server.crt:/certs/server.crt:ro" -v "$DIR/server.key:/certs/server.key:ro" \
        -e POSTGRES_USER=ony_admin -e POSTGRES_DB=postgres -e "POSTGRES_PASSWORD=$PASSWORD" \
        postgres:17 bash -c '
        install -o postgres -g postgres -m 600 /certs/server.crt /certs/server.key /var/lib/postgresql/ &&
        exec docker-entrypoint.sh postgres -c ssl=on \
            -c ssl_cert_file=/var/lib/postgresql/server.crt -c ssl_key_file=/var/lib/postgresql/server.key' >/dev/null
    ready=0
    for _ in $(seq 60); do
        echo "SELECT 1" | sql >/dev/null 2>&1 && ready=1 && break
        sleep 1
    done
    if [[ "$ready" = 0 ]] || ! sql <<SQL
CREATE ROLE ony_test LOGIN PASSWORD '$PASSWORD';
CREATE DATABASE shop OWNER ony_test;
CREATE DATABASE second OWNER ony_test;
SQL
    then
        echo "error: PostgreSQL did not start; its log ends:" >&2
        docker logs --tail 20 "$NAME" >&2 || true
        docker rm -f "$NAME" >/dev/null 2>&1 || true
        exit 1
    fi
fi

echo "export ONY_TEST_POSTGRES=\"ony_test:\$(cat '$DIR/pw')@127.0.0.1:$PORT/shop\""
