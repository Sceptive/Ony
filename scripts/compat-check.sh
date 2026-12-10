#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Ony against mRemoteNXT, on every file in tests/fixtures (plan, compatibility C1 to C3):
#
#   1. Each app reads the file and saves it: the two saves have to be the same bytes.
#   2. Each app reads the other's save and saves it again: unchanged, both ways.
#   3. A file encrypted as a whole: both saves decrypt to the same content.
#   4. C4: both apps resolve the same values for every node (`--dump-resolved`: inheritance,
#      defaults, the jump chain, and the secrets, compared by hash).
#   5. C3: Ony protects the file with a password of its own (`onyprobe --protect`):
#      mRemoteNXT, given that password, resolves exactly what Ony does; every secret still
#      opens to the same plain text; and after mRemoteNXT saves Ony's file again, Ony sees
#      every node as before.
#
# Needs mRemoteNXT's mrngprobe, built with `swift build --product mrngprobe` in a checkout
# of mRemoteNXT. Usage: scripts/compat-check.sh /path/to/mrngprobe
#
# Nodes without an Id, and duplicates, get a fresh random Id in both apps; those are
# masked when the reference says it repaired some, and only then.

set -euo pipefail

ref=${1:?usage: compat-check.sh /path/to/mrngprobe}
# Checks 4 and 5 need `mrngprobe --dump-resolved` (mRemoteNXT branch test/probe-resolved-dump).
# An older mrngprobe would take the flag for an output path, so ask its usage first.
if ! "$ref" 2>&1 | grep -q -- '--dump-resolved'; then
    echo "mrngprobe at $ref has no --dump-resolved: build it from a mRemoteNXT commit that has it."
    exit 2
fi
root=$(cd "$(dirname "$0")/.." && pwd)
cargo build --quiet --manifest-path "$root/Cargo.toml" -p onyprobe
ony="$root/target/debug/onyprobe"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failures=0
fail() { echo "FAIL  $1: $2"; failures=$((failures + 1)); }

mask_ids() { sed -E 's/ Id="[^"]*"//g' "$1"; }
# The first column of a dump is the node's Id.
mask_dump_ids() { cut -f2- "$1"; }
# A strong password, as the app's rules require; test data only.
new_password='compat-Check-7f3a-Kq9z'

# Checks 4 and 5 for one file. $2: whether fresh Ids have to be masked.
resolved_checks() {
    local file=$1 name=$2 repaired=$3 dumps="$work/$2.dump"
    mkdir -p "$dumps"
    "$ref" "$file" --dump-resolved > "$dumps/ref" 2>&1 || { fail "$name" "mrngprobe --dump-resolved: $(cat "$dumps/ref")"; return; }
    "$ony" "$file" --dump-resolved > "$dumps/ony" 2>&1 || { fail "$name" "onyprobe --dump-resolved: $(cat "$dumps/ony")"; return; }
    if [ "$repaired" = yes ]; then
        cmp -s <(mask_dump_ids "$dumps/ref") <(mask_dump_ids "$dumps/ony")
    else
        cmp -s "$dumps/ref" "$dumps/ony"
    fi || { fail "$name" "the resolved values differ: diff $dumps/ref $dumps/ony"; return; }

    # Ony protects it; every check below reads that one file.
    ONY_NEW_PASSWORD=$new_password "$ony" "$file" "$work/$name.protected.xml" --protect > "$dumps/protect" 2>&1 \
        || { fail "$name" "onyprobe --protect: $(cat "$dumps/protect")"; return; }
    MRNG_PASSWORD=$new_password "$ref" "$work/$name.protected.xml" --dump-resolved > "$dumps/ref.protected" 2>&1
    ONY_PASSWORD=$new_password "$ony" "$work/$name.protected.xml" --dump-resolved > "$dumps/ony.protected" 2>&1
    head -1 "$dumps/ref.protected" | grep -q $'\tgiven$' \
        || { fail "$name" "mRemoteNXT does not take the password Ony protected the file with"; return; }
    cmp -s "$dumps/ref.protected" "$dumps/ony.protected" \
        || { fail "$name" "the protected file resolves differently: diff $dumps/ref.protected $dumps/ony.protected"; return; }
    # The same nodes, and the same plain text behind every secret (Ids as the protected file
    # has them: a repair gave fresh ones).
    cmp -s <(tail -n +2 "$dumps/ony" | mask_dump_ids /dev/stdin) <(tail -n +2 "$dumps/ony.protected" | mask_dump_ids /dev/stdin) \
        || { fail "$name" "protecting changed what the nodes resolve to: diff $dumps/ony $dumps/ony.protected"; return; }
    # mRemoteNXT saves Ony's file again; Ony sees the same.
    MRNG_PASSWORD=$new_password "$ref" "$work/$name.protected.xml" "$work/$name.protected.ref.xml" > /dev/null 2>&1 \
        || { fail "$name" "mRemoteNXT could not save Ony's protected file"; return; }
    ONY_PASSWORD=$new_password "$ony" "$work/$name.protected.ref.xml" --dump-resolved > "$dumps/ony.resaved" 2>&1
    cmp -s "$dumps/ony.protected" "$dumps/ony.resaved" \
        || { fail "$name" "after mRemoteNXT saved Ony's file, Ony sees it differently: diff $dumps/ony.protected $dumps/ony.resaved"; return; }
    echo "OK    $name: resolved values, and Ony's protected file in mRemoteNXT"
}

for file in "$root"/tests/fixtures/*.xml; do
    name=$(basename "$file" .xml)
    ref_log=$("$ref" "$file" "$work/$name.ref.xml" 2>&1) || { fail "$name" "mrngprobe: $ref_log"; continue; }
    if ! "$ony" "$file" "$work/$name.ony.xml" > "$work/$name.ony.log" 2>&1; then
        if grep -q 'FullFileEncryption="true"' "$file"; then
            # Ony refuses to encrypt with the built-in password: compare by content instead.
            "$ony" "$file" "$work/$name.ony.plain.xml" --plain > /dev/null
            "$ony" "$work/$name.ref.xml" "$work/$name.ref.plain.xml" --plain > /dev/null
            if cmp -s "$work/$name.ony.plain.xml" "$work/$name.ref.plain.xml"; then
                echo "OK    $name (encrypted as a whole: same content)"
            else
                fail "$name" "the decrypted content of the two saves differs"
            fi
            resolved_checks "$file" "$name" no
            continue
        fi
        fail "$name" "onyprobe: $(cat "$work/$name.ony.log")"
        continue
    fi

    if echo "$ref_log" | grep -q "Repaired on load"; then
        same() { cmp -s <(mask_ids "$1") <(mask_ids "$2"); }
        note=" (fresh Ids masked)"
    else
        same() { cmp -s "$1" "$2"; }
        note=""
    fi

    same "$work/$name.ref.xml" "$work/$name.ony.xml" \
        || { fail "$name" "the saves differ: diff $work/$name.ref.xml $work/$name.ony.xml"; continue; }
    "$ony" "$work/$name.ref.xml" "$work/$name.ony2.xml" > /dev/null
    "$ref" "$work/$name.ony.xml" "$work/$name.ref2.xml" > /dev/null
    cmp -s "$work/$name.ref.xml" "$work/$name.ony2.xml" \
        || { fail "$name" "Ony changed mRemoteNXT's save when saving it again"; continue; }
    cmp -s "$work/$name.ony.xml" "$work/$name.ref2.xml" \
        || { fail "$name" "mRemoteNXT changed Ony's save when saving it again"; continue; }
    echo "OK    $name$note"
    resolved_checks "$file" "$name" "$([ -n "$note" ] && echo yes || echo no)"
done

if [ "$failures" -gt 0 ]; then
    trap - EXIT
    echo "$failures file(s) failed; outputs kept in $work"
    exit 1
fi
echo "All fixtures compatible."
