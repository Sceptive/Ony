#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts the throwaway servers that some tests need, each in a Docker container on 127.0.0.1,
# through its own script (scripts/<name>-test-server.sh). Without them those tests skip
# themselves and count as passed. `scripts/build.sh --test-servers` does all of this itself.
#
#   scripts/test-servers.sh [start] [name...]   start them, and write target/test-servers/env
#   scripts/test-servers.sh stop [name...]      remove them, with their passwords and keys
#   scripts/test-servers.sh stop --started      remove only those the last start had to start
#   scripts/test-servers.sh check               exit 1 if Docker cannot be used
#
# Names: pg mysql mssql oracle vnc ssh smb bitwarden passbolt (default: all; mysql is MySQL and MariaDB). To run the
# tests by hand against them:
#
#   scripts/test-servers.sh && . target/test-servers/env && cargo test --workspace
#
# The first start downloads several GB of images. SQL Server and Oracle want about 2 GB of
# memory each. Starting SQL Server accepts Microsoft's EULA for the Developer edition.
set -euo pipefail

cd "$(dirname "$0")/.."
dir="$PWD/target/test-servers"
all=(pg mysql mssql oracle vnc ssh smb bitwarden passbolt)

die() { echo "error: $*" >&2; exit 1; }

# The containers a server's script makes.
containers() {
    case "$1" in
        mysql) echo "ony-mysql-test ony-mariadb-test" ;;
        passbolt) echo "ony-passbolt-test ony-passbolt-test-db" ;;
        smb) echo "ony-smb-test ony-smb-plain-test" ;;
        *) echo "ony-$1-test" ;;
    esac
}

running() {
    local c names
    names=$(docker ps --format '{{.Names}}')
    for c in $(containers "$1"); do
        grep -qx "$c" <<<"$names" || return 1
    done
}

check() {
    command -v docker >/dev/null || die "the test servers need Docker, and there is no docker command"
    docker info >/dev/null 2>&1 \
        || die "docker cannot reach its daemon: is it running, and may this user use it (the docker group on Linux)?"
}

action=start
case "${1:-}" in
    start|stop|check) action=$1; shift ;;
    -h|--help) sed -n '5,20p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
esac

only_started=0
if [ "$action" = stop ] && [ "${1:-}" = --started ]; then
    only_started=1
    shift
fi

names=("$@")
[ ${#names[@]} -gt 0 ] || names=("${all[@]}")
for name in "${names[@]}"; do
    case " ${all[*]} " in
        *" $name "*) ;;
        *) die "no test server named $name (there are: ${all[*]})" ;;
    esac
done

check
case "$action" in
    check) ;;
    start)
        mkdir -p "$dir"
        : > "$dir/started"
        : > "$dir/env"
        for name in "${names[@]}"; do
            if running "$name"; then
                echo "$name: already running"
            else
                echo "$name: starting"
                # Noted first, so a start that fails halfway is cleaned up as well.
                echo "$name" >> "$dir/started"
            fi
            lines=$("scripts/$name-test-server.sh") || die "the $name test server did not start"
            # A script that gave up waiting still prints its lines, so look again.
            running "$name" || die "the $name test server stopped again; see: docker logs ony-$name-test"
            printf '%s\n' "$lines" >> "$dir/env"
        done
        echo "Ready. To point the tests at them: . target/test-servers/env"
        ;;
    stop)
        if [ "$only_started" = 1 ]; then
            names=()
            [ ! -f "$dir/started" ] || while IFS= read -r name; do names+=("$name"); done < "$dir/started"
        fi
        for name in ${names[@]+"${names[@]}"}; do
            "scripts/$name-test-server.sh" stop
            echo "$name: removed"
        done
        ;;
esac
