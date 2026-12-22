#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts throwaway Samba servers for ony-smb's tests, then prints the lines that point the
# tests at them. `scripts/smb-test-server.sh stop` removes them, and the password.
#
#   ony-smb-test        127.0.0.1:55445, can encrypt (SMB 3), signing mandatory, with shares:
#                       enc (encryption required), signed (encryption off), public (guest
#                       only: to be refused), hostile (names made inside the container) and
#                       drop (where a test cuts its own connection off).
#   ony-smb-plain-test  127.0.0.1:55446, cannot encrypt at all: a NAS box without SMB 3
#                       encryption, refused unless the connection says `prefer` or `off`.
#
# One account, ony_test, with a random password kept in target/smb-test/password. Samba is
# only the test server, in a container; it is not linked to or shipped with Ony.
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/smb-test"

if [[ "${1:-}" == "stop" ]]; then
    docker rm -f ony-smb-test ony-smb-plain-test >/dev/null 2>&1 || true
    rm -rf "${DIR:?}"
    exit 0
fi

mkdir -p "$DIR"
[[ -s "$DIR/password" ]] || head -c 48 /dev/urandom | base64 | LC_ALL=C tr -dc 'A-Za-z0-9' | cut -c1-24 > "$DIR/password"

# $1 container, $2 port, $3 server smb encrypt (desired or off).
start() {
    local name=$1 port=$2 encrypt=$3
    docker ps --format '{{.Names}}' | grep -qx "$name" && return 0
    docker rm -f "$name" >/dev/null 2>&1 || true
    docker run -d --name "$name" -p "127.0.0.1:$port:445" -e "PW=$(cat "$DIR/password")" -e "ENC=$encrypt" \
        alpine:3 sh -c '
        apk add --no-cache -q samba >/dev/null || exit 1
        adduser -D -H -s /sbin/nologin ony_test
        printf "%s\n%s\n" "$PW" "$PW" | smbpasswd -a -s ony_test >/dev/null || exit 1
        mkdir -p /srv/enc /srv/signed /srv/public /srv/hostile /srv/drop
        echo "for everyone" > /srv/public/readme.txt
        cd /srv/hostile
        touch "trailing space " "trailing dot." "who?" "a:b" "star*" "quote\"" "pipe|" "lt<gt>" \
              "back\\slash" "..." " leading space" "$(printf "%0250d" 0)"
        mkdir -p "nested/deeper" && echo inside > "nested/deeper/file.txt"
        chown -R ony_test /srv/enc /srv/signed /srv/hostile /srv/drop
        cat > /etc/samba/smb.conf <<EOF
[global]
    server role = standalone server
    map to guest = bad user
    server min protocol = SMB2_10
    server signing = mandatory
    server smb encrypt = $ENC
    load printers = no
    printing = bsd
    printcap name = /dev/null
    disable spoolss = yes
    vfs objects = catia
    catia:mappings = 0x22:0xf020,0x2a:0xf021,0x3a:0xf022,0x3c:0xf023,0x3e:0xf024,0x3f:0xf025,0x5c:0xf026,0x7c:0xf027
[enc]
    path = /srv/enc
    read only = no
    server smb encrypt = $( [ "$ENC" = off ] && echo off || echo required )
[drop]
    path = /srv/drop
    read only = no
[signed]
    path = /srv/signed
    read only = no
    server smb encrypt = off
[public]
    path = /srv/public
    guest ok = yes
    guest only = yes
    read only = yes
[hostile]
    path = /srv/hostile
    read only = no
EOF
        exec smbd --foreground --no-process-group --debug-stdout -d 1' >/dev/null
}

start ony-smb-test 55445 desired
start ony-smb-plain-test 55446 off

for pair in ony-smb-test:55445 ony-smb-plain-test:55446; do
    name=${pair%:*} port=${pair#*:}
    ready=0
    for _ in $(seq 90); do
        docker logs "$name" 2>&1 | grep -q "^smbd version" && nc -z -w 2 127.0.0.1 "$port" 2>/dev/null \
            && ready=1 && break
        docker ps --format '{{.Names}}' | grep -qx "$name" || break
        sleep 1
    done
    if [[ "$ready" = 0 ]]; then
        echo "error: the Samba server $name did not start; its log ends:" >&2
        docker logs --tail 20 "$name" >&2 || true
        exit 1
    fi
done

echo "export ONY_TEST_SMB=\"127.0.0.1:55445\""
echo "export ONY_TEST_SMB_PLAIN=\"127.0.0.1:55446\""
echo "export ONY_TEST_SMB_USER=\"ony_test\""
echo "export ONY_TEST_SMB_PASSWORD_FILE=\"$DIR/password\""
echo "export ONY_TEST_SMB_CONTAINER=\"ony-smb-test\""
