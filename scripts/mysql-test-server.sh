#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts throwaway MySQL 8.4 and MariaDB 11.4 servers for ony-db's tests, in containers named
# ony-mysql-test (127.0.0.1:53306) and ony-mariadb-test (127.0.0.1:53307), with a random
# password kept in target/mysql-test/pw, a user ony_test and two databases, shop and second.
# Both make a self-signed certificate of their own and offer TLS with it. Then it prints the
# lines that point the tests at them. `scripts/mysql-test-server.sh stop` removes them.
#
# Needs Docker (OrbStack or Docker Desktop). Only the test servers are containers: Ony itself is
# built natively by scripts/build.sh.
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/mysql-test"

if [[ "${1:-}" == "stop" ]]; then
    docker rm -f ony-mysql-test ony-mariadb-test >/dev/null 2>&1 || true
    rm -rf "$DIR"
    exit 0
fi

mkdir -p "$DIR"
if [[ ! -s "$DIR/pw" ]]; then
    (umask 077 && printf 'Ony-%s-9x\n' "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 20)" > "$DIR/pw")
fi
PASSWORD="$(cat "$DIR/pw")"
SETUP="CREATE DATABASE IF NOT EXISTS shop; CREATE DATABASE IF NOT EXISTS second;
GRANT ALL ON shop.* TO 'ony_test'@'%'; GRANT ALL ON second.* TO 'ony_test'@'%';"

# name, port, image, client program, environment prefix
start() {
    local name=$1 port=$2 image=$3 client=$4 env=$5
    if ! docker ps --format '{{.Names}}' | grep -qx "$name"; then
        docker rm -f "$name" >/dev/null 2>&1 || true
        docker run -d --name "$name" -p "127.0.0.1:$port:3306" \
            -e "${env}_ROOT_PASSWORD=$PASSWORD" -e "${env}_USER=ony_test" -e "${env}_PASSWORD=$PASSWORD" \
            "$image" >/dev/null
        # The image starts a server of its own to set up, stops it and starts the real one:
        # wait until a login works over TCP, which only the real one takes.
        for _ in $(seq 90); do
            docker exec -e "MYSQL_PWD=$PASSWORD" "$name" "$client" -h 127.0.0.1 -uroot -e "SELECT 1" \
                >/dev/null 2>&1 && break
            sleep 2
        done
        docker exec -e "MYSQL_PWD=$PASSWORD" "$name" "$client" -h 127.0.0.1 -uroot -e "$SETUP"
    fi
}

start ony-mysql-test 53306 mysql:8.4 mysql MYSQL
start ony-mariadb-test 53307 mariadb:11.4 mariadb MARIADB

echo "export ONY_TEST_MYSQL=\"ony_test:\$(cat $DIR/pw)@127.0.0.1:53306/shop\""
echo "export ONY_TEST_MARIADB=\"ony_test:\$(cat $DIR/pw)@127.0.0.1:53307/shop\""
