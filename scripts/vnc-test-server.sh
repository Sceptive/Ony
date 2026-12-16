#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts a throwaway TigerVNC server for ony-vnc's VeNCrypt tests, in a container named
# ony-vnc-test: TLSPlain (the account inside anonymous TLS) on 127.0.0.1:55911, and X509Plain
# (inside TLS with a certificate for "vnc.ony.test") on 127.0.0.1:55912. The account is
# ony_test with a random password kept in target/vnc-test/pw; the certificate's authority is
# target/vnc-test/ca.pem. Then it prints the lines that point the tests at it.
# `scripts/vnc-test-server.sh stop` removes it.
#
# Needs Docker (OrbStack or Docker Desktop). Only the test server is a container: Ony itself is
# built natively by scripts/build.sh.
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/vnc-test"
NAME=ony-vnc-test

# Git Bash on Windows rewrites arguments that look like Unix paths (/CN=..., the container's side
# of -v) before openssl and docker see them: leave them alone, and give DIR as C:/...
export MSYS2_ARG_CONV_EXCL='*'
if command -v cygpath >/dev/null; then DIR="$(cygpath -m "$DIR")"; fi

if [[ "${1:-}" == "stop" ]]; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    rm -rf "$DIR"
    exit 0
fi

mkdir -p "$DIR"
if [[ ! -s "$DIR/pw" ]]; then
    (umask 077 && printf 'Ony-%s-9x\n' "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 20)" > "$DIR/pw")
fi
if [[ ! -s "$DIR/ca.pem" ]]; then
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=Ony test CA" \
        -keyout "$DIR/ca.key" -out "$DIR/ca.pem" 2>/dev/null
    openssl req -newkey rsa:2048 -nodes -subj "/CN=vnc.ony.test" \
        -keyout "$DIR/server.key" -out "$DIR/server.csr" 2>/dev/null
    printf 'subjectAltName=DNS:vnc.ony.test\n' > "$DIR/san.ext"
    openssl x509 -req -in "$DIR/server.csr" -CA "$DIR/ca.pem" -CAkey "$DIR/ca.key" -CAcreateserial \
        -days 30 -extfile "$DIR/san.ext" -out "$DIR/server.pem" 2>/dev/null
fi

if ! docker ps --format '{{.Names}}' | grep -qx "$NAME"; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker run -d --name "$NAME" -p 127.0.0.1:55911:5911 -p 127.0.0.1:55912:5912 \
        -v "$DIR/server.pem:/certs/server.pem:ro" -v "$DIR/server.key:/certs/server.key:ro" \
        -e "PW=$(cat "$DIR/pw")" debian:stable-slim sh -c '
        apt-get update -qq && apt-get install -y -qq tigervnc-standalone-server >/dev/null 2>&1 &&
        useradd -m ony_test && echo "ony_test:$PW" | chpasswd || exit 1
        Xtigervnc :11 -rfbport 5911 -SecurityTypes TLSPlain -PlainUsers ony_test -pam_service login \
            -localhost=0 -geometry 640x480 &
        Xtigervnc :12 -rfbport 5912 -SecurityTypes X509Plain -PlainUsers ony_test -pam_service login \
            -X509Cert /certs/server.pem -X509Key /certs/server.key -localhost=0 -geometry 640x480 &
        wait' >/dev/null
    for _ in $(seq 120); do
        docker exec "$NAME" grep -qi ":1718 " /proc/net/tcp \
            >/dev/null 2>&1 && break
        sleep 2
    done
fi

echo "export ONY_TEST_VNC_TLSPLAIN=\"ony_test:\$(cat $DIR/pw)@127.0.0.1:55911\""
echo "export ONY_TEST_VNC_X509=\"ony_test:\$(cat $DIR/pw)@127.0.0.1:55912\""
echo "export ONY_TEST_VNC_CA=\"$DIR/ca.pem\""
