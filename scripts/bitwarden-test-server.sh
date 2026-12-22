#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts a throwaway Vaultwarden (a Bitwarden server) for ony-vault's tests in a container named
# ony-bitwarden-test, on https://127.0.0.1:55443 with a self-signed certificate, and makes an
# account on it with scripts/bitwarden-test-account.py: a random master password kept in
# target/bitwarden-test/pw, its API key in target/bitwarden-test/apikey, an organization and a
# few items. Then it prints the line that points the tests at it.
# `scripts/bitwarden-test-server.sh stop` removes it.
#
# Needs Docker, and Python 3 with the cryptography package. Only the test server is a container.
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/bitwarden-test"
NAME=ony-bitwarden-test
PORT=55443
EMAIL=ony@example.test

export MSYS2_ARG_CONV_EXCL='*'
if command -v cygpath >/dev/null; then DIR="$(cygpath -m "$DIR")"; fi

if [[ "${1:-}" == "stop" ]]; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    rm -rf "${DIR:?}"
    exit 0
fi

python3 -c 'import cryptography' 2>/dev/null \
    || { echo "error: the Bitwarden test server needs Python 3 with the cryptography package" >&2; exit 1; }
mkdir -p "$DIR"
if ! grep -qx "$NAME" < <(docker ps --format '{{.Names}}'); then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    rm -f "$DIR/pw" "$DIR/apikey"
    (umask 077 && printf 'Ony-%s-9x\n' "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 20)" > "$DIR/pw")
    mkdir -p "$DIR/certs"
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=ony-bitwarden-test" \
        -addext "subjectAltName=IP:127.0.0.1,DNS:localhost" -addext "basicConstraints=critical,CA:FALSE" \
        -keyout "$DIR/certs/server.key" -out "$DIR/certs/server.crt" 2>/dev/null
    # Read by the container's own user. A folder is shared with the container rather than the
    # two files: Docker Desktop has failed to share files only just made.
    chmod 644 "$DIR/certs/server.key"
    docker run -d --name "$NAME" -p "127.0.0.1:$PORT:443" \
        -v "$DIR/certs:/certs:ro" \
        -e ROCKET_PORT=443 -e 'ROCKET_TLS={certs="/certs/server.crt",key="/certs/server.key"}' \
        -e SIGNUPS_ALLOWED=true -e SIGNUPS_VERIFY=false -e WEB_VAULT_ENABLED=false \
        -e I_REALLY_WANT_VOLATILE_STORAGE=true -e "DOMAIN=https://127.0.0.1:$PORT" \
        vaultwarden/server:1.38.0 >/dev/null
    ready=0
    for _ in $(seq 60); do
        curl -sf -m 2 --cacert "$DIR/certs/server.crt" "https://127.0.0.1:$PORT/alive" >/dev/null && ready=1 && break
        sleep 1
    done
    if [[ "$ready" = 0 ]] || ! SSL_CERT_FILE="$DIR/certs/server.crt" python3 -I scripts/bitwarden-test-account.py \
        "https://127.0.0.1:$PORT" "$EMAIL" "$DIR/pw" "$DIR"; then
        echo "error: Vaultwarden did not start; its log ends:" >&2
        docker logs --tail 20 "$NAME" >&2 || true
        docker rm -f "$NAME" >/dev/null 2>&1 || true
        exit 1
    fi
fi

echo "export ONY_TEST_BITWARDEN=\"https://127.0.0.1:$PORT $EMAIL $DIR\""
