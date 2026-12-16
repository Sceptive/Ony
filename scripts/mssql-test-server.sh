#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Starts a throwaway SQL Server 2022 for ony-db's tests in a container named ony-mssql-test,
# on 127.0.0.1:51433, with a random sa password kept in target/mssql-test/pw, then prints the
# line that points the tests at it. `scripts/mssql-test-server.sh stop` removes it.
#
# SQL Server has no macOS build, so this needs Docker (OrbStack or Docker Desktop); on Apple
# silicon the x86_64 image runs under Rosetta. Only the test server is a container: Ony itself
# is built natively by scripts/build.sh.
set -euo pipefail

cd "$(dirname "$0")/.."
DIR="$PWD/target/mssql-test"
NAME=ony-mssql-test
PORT=51433

# Git Bash on Windows rewrites arguments that look like Unix paths, and sqlcmd's is the
# container's: leave them alone.
export MSYS2_ARG_CONV_EXCL='*'

if [[ "${1:-}" == "stop" ]]; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    rm -rf "$DIR"
    exit 0
fi

mkdir -p "$DIR"
if [[ ! -s "$DIR/pw" ]]; then
    (umask 077 && printf 'Ony-%s-9x\n' "$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 20)" > "$DIR/pw")
fi
if ! docker ps --format '{{.Names}}' | grep -qx "$NAME"; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker run -d --name "$NAME" --platform linux/amd64 \
        -e ACCEPT_EULA=Y -e MSSQL_PID=Developer -e "MSSQL_SA_PASSWORD=$(cat "$DIR/pw")" \
        -p "127.0.0.1:$PORT:1433" mcr.microsoft.com/mssql/server:2022-latest >/dev/null
    # "Ready for client connections" comes a few seconds before a login works: until the
    # password policy is set up, SQL Server refuses every password with "An error occurred
    # while evaluating the password". So wait for a login.
    for _ in $(seq 90); do
        docker exec -e "SQLCMDPASSWORD=$(cat "$DIR/pw")" "$NAME" /opt/mssql-tools18/bin/sqlcmd \
            -S localhost -U sa -C -b -Q "SELECT 1" >/dev/null 2>&1 && break
        sleep 2
    done
fi

echo "export ONY_TEST_SQLSERVER=\"sa:\$(cat $DIR/pw)@127.0.0.1:$PORT/master\""
