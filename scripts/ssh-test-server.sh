#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts a throwaway OpenSSH server for ony-sftp's tests in a container named ony-ssh-test, on
# 127.0.0.1:55022. It has one account, ony_test, which only the key made in
# target/ssh-test/key opens (no passphrase). Then it prints the lines that point the tests at
# it. `scripts/ssh-test-server.sh stop` removes it, and the key.
#
# Needs Docker, and OpenSSH's ssh and ssh-keygen here. Only the test server is a container: Ony
# itself is built natively by scripts/build.sh.
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/ssh-test"
NAME=ony-ssh-test
PORT=55022

if [[ "${1:-}" == "stop" ]]; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    rm -rf "${DIR:?}"
    exit 0
fi

mkdir -p "$DIR"
[[ -s "$DIR/key" ]] || ssh-keygen -q -t ed25519 -N "" -C ony-test -f "$DIR/key"

if ! docker ps --format '{{.Names}}' | grep -qx "$NAME"; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker run -d --name "$NAME" -p "127.0.0.1:$PORT:22" -e "KEY=$(cat "$DIR/key.pub")" \
        debian:stable-slim sh -c '
        apt-get update -qq && apt-get install -y -qq openssh-server >/dev/null 2>&1 &&
        useradd -m -s /bin/sh ony_test && install -d -o ony_test -m 700 /home/ony_test/.ssh &&
        printf "%s\n" "$KEY" > /home/ony_test/.ssh/authorized_keys &&
        chown ony_test /home/ony_test/.ssh/authorized_keys && mkdir -p /run/sshd || exit 1
        exec /usr/sbin/sshd -D -e -o PasswordAuthentication=no -o PermitRootLogin=no' >/dev/null
    ready=0
    for _ in $(seq 60); do
        ssh -F none -i "$DIR/key" -p "$PORT" -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=5 \
            -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null ony_test@127.0.0.1 true \
            </dev/null >/dev/null 2>&1 && ready=1 && break
        sleep 2
    done
    if [[ "$ready" = 0 ]]; then
        echo "error: the SSH server did not start; its log ends:" >&2
        docker logs --tail 20 "$NAME" >&2 || true
        docker rm -f "$NAME" >/dev/null 2>&1 || true
        exit 1
    fi
fi

echo "export ONY_TEST_SFTP=\"ony_test@127.0.0.1:$PORT\""
echo "export ONY_TEST_SFTP_KEY=\"$DIR/key\""
