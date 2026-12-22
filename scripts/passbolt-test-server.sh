#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts a throwaway Passbolt CE for ony-vault's tests, in a container named ony-passbolt-test
# (with its MariaDB in ony-passbolt-test-db), on https://127.0.0.1:55444 with a self-signed
# certificate, and sets up an administrator on it with scripts/passbolt-test-account.py: an
# OpenPGP key whose passphrase is random, kept in target/passbolt-test/pw, the shared metadata
# key, and a resource of each kind. Then it prints the line that points the tests at it.
# `scripts/passbolt-test-server.sh stop` removes it.
#
# Needs Docker, gpg and Python 3. Only the test server is a container.
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/passbolt-test"
NAME=ony-passbolt-test
NET=ony-passbolt-test
PORT=55444
EMAIL=admin@example.test

export MSYS2_ARG_CONV_EXCL='*'
if command -v cygpath >/dev/null; then DIR="$(cygpath -m "$DIR")"; fi

if [[ "${1:-}" == "stop" ]]; then
    docker rm -f "$NAME" "$NAME-db" >/dev/null 2>&1 || true
    docker network rm "$NET" >/dev/null 2>&1 || true
    rm -rf "${DIR:?}"
    exit 0
fi

command -v gpg >/dev/null || { echo "error: the Passbolt test server needs gpg" >&2; exit 1; }
mkdir -p "$DIR"
if ! grep -qx "$NAME" < <(docker ps --format '{{.Names}}'); then
    docker rm -f "$NAME" "$NAME-db" >/dev/null 2>&1 || true
    rm -rf "${DIR:?}"/*
    (umask 077 && printf 'Ony-%s-9x\n' "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 20)" > "$DIR/pw")
    (umask 077 && printf '%s' "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 24)" > "$DIR/dbpw")
    mkdir -p "$DIR/certs"
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=ony-passbolt-test" \
        -addext "subjectAltName=IP:127.0.0.1,DNS:localhost" -addext "basicConstraints=critical,CA:FALSE" \
        -keyout "$DIR/certs/certificate.key" -out "$DIR/certs/certificate.crt" 2>/dev/null
    docker network create "$NET" >/dev/null 2>&1 || true
    docker run -d --name "$NAME-db" --network "$NET" -e MYSQL_RANDOM_ROOT_PASSWORD=true \
        -e MYSQL_DATABASE=passbolt -e MYSQL_USER=passbolt -e "MYSQL_PASSWORD=$(cat "$DIR/dbpw")" mariadb:11 >/dev/null
    # Passbolt installs its tables once, as it starts: the database has to be up by then.
    for _ in $(seq 60); do
        docker exec "$NAME-db" healthcheck.sh --connect --innodb_initialized >/dev/null 2>&1 && break
        sleep 2
    done
    docker create --name "$NAME" --network "$NET" -p "127.0.0.1:$PORT:443" \
        -e "APP_FULL_BASE_URL=https://127.0.0.1:$PORT" -e "DATASOURCES_DEFAULT_HOST=$NAME-db" \
        -e DATASOURCES_DEFAULT_USERNAME=passbolt -e "DATASOURCES_DEFAULT_PASSWORD=$(cat "$DIR/dbpw")" \
        -e DATASOURCES_DEFAULT_DATABASE=passbolt passbolt/passbolt:latest-ce >/dev/null
    # Copied in rather than shared: Docker Desktop has shared files only just made as missing.
    # With them there, the image uses them instead of making its own.
    docker cp "$DIR/certs/certificate.crt" "$NAME:/etc/ssl/certs/certificate.crt" >/dev/null
    docker cp "$DIR/certs/certificate.key" "$NAME:/etc/ssl/certs/certificate.key" >/dev/null
    docker start "$NAME" >/dev/null
    # Registered once Passbolt has installed its tables: a try during the install can make the
    # user without printing the link, and the name is taken after that.
    url=""
    for _ in $(seq 120); do
        grep -q 'Enjoy!' < <(docker logs "$NAME" 2>&1) && break
        sleep 2
    done
    url=$(docker exec "$NAME" su -s /bin/bash -c \
        "/usr/share/php/passbolt/bin/cake passbolt register_user -u $EMAIL -f Ony -l Test -r admin" www-data 2>/dev/null \
        | grep -o "https://[^ ]*/setup/[^ ]*" | head -1) || true
    if [[ -z "$url" ]] || ! python3 -I scripts/passbolt-test-account.py "https://127.0.0.1:$PORT" "$url" "$EMAIL" "$DIR/pw" "$DIR"; then
        echo "error: Passbolt did not start; its log ends:" >&2
        docker logs --tail 20 "$NAME" >&2 || true
        docker rm -f "$NAME" "$NAME-db" >/dev/null 2>&1 || true
        exit 1
    fi
fi

echo "export ONY_TEST_PASSBOLT=\"https://127.0.0.1:$PORT $DIR\""
