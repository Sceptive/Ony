#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Builds what is pushed to main, on this machine, and uploads it to a rolling prerelease, such as
# v0.1.2-upstream: for trying out each push on macOS, Linux and Windows, one machine for each,
# each running this. It is not a release: no update feed ever offers these builds, and the
# release stays a prerelease, so the latest release stays the latest.
#
#   scripts/upstream_build.sh <tag> [options]
#
# The tag names the release and the version the builds carry: v0.1.2-upstream builds 0.1.2-upstream.
# It needs something after the dash, so that it is never a release's tag. Every --interval
# seconds the script asks the repository for the branch's commit (git ls-remote); when it is one
# this machine has not built for the tag, it:
#   1. checks it out in a clone of its own, target/upstream/<tag>/src, so the checkout the script
#      runs from is never touched, and commits the tag's version there (Cargo.toml and
#      Cargo.lock; that commit is never pushed);
#   2. builds with this system's release script, without --publish: release-macos.sh (signed and
#      notarized), release-linux.sh or release_windows.ps1;
#   3. uploads the packages and their SHA-256 sums to the release, made as a prerelease when it
#      is not there, replacing this platform's earlier ones (and deleting those this build no
#      longer makes); writes this platform's line in the release's notes, saying which commit it
#      was built from; and moves the tag to that commit when it is newer than the tag's.
#   4. deletes what the build left in the clone, its target/ and dist/ (gigabytes for each build),
#      keeping the clone itself and the logs; --keep-build keeps them.
# A build that fails is logged and not tried again until the branch moves on, or the script is
# started again; what it left is kept, to look into. Each build's output is in
# target/upstream/<tag>/logs/<commit>.log.
#
# Options:
#   --interval <seconds>   how often the branch is looked at; default 60
#   --branch <name>        default main
#   --repo <owner/name>    where the branch is read and the release goes; default
#                          ONY_RELEASES_REPO, or Sceptive/Ony
#   --arch <arch>          Linux: x86_64 or aarch64, as release-linux.sh takes it
#   --once                 look once, build if there is something new, and stop; the exit status
#                          says whether that build failed
#   --keep-build           keep the clone's target/ and dist/ after an upload, so the next build
#                          is quicker, at the cost of the room they take
#
# Needs: what this system's release script needs (docs/MACOS_RELEASE.md, LINUX_RELEASE.md,
# WINDOWS_RELEASE.md), and gh logged in with the right to upload to the repository. One copy
# runs for a tag on a machine at a time.
#
# For testing this script, two settings stand in for the release scripts: ONY_UPSTREAM_BUILD, a
# command run in the clone instead of the release script, with VERSION set, that leaves the
# packages in dist/ as the release script would; and, with it, ONY_UPSTREAM_PLATFORM, the
# platform to make them for (macos, linux or windows) instead of this machine's.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)

die() { echo "error: $*" >&2; exit 1; }
say() { printf '%s  %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*"; }
usage() { awk 'NR > 4 && /^#/ { sub(/^# ?/, ""); print; next } NR > 4 { exit }' "$0"; }

tag=
interval=60
branch=main
repo=${ONY_RELEASES_REPO:-Sceptive/Ony}
arch=
once=false
keep_build=false
while [ $# -gt 0 ]; do
    case "$1" in
        --interval) interval=${2:-}; shift ;;
        --branch) branch=${2:-}; shift ;;
        --repo) repo=${2:-}; shift ;;
        --arch) arch=${2:-}; shift ;;
        --once) once=true ;;
        --keep-build) keep_build=true ;;
        -h|--help) usage; exit 0 ;;
        -*) die "unknown option: $1" ;;
        *) [ -z "$tag" ] || die "one tag, not '$tag' and '$1'"; tag=$1 ;;
    esac
    shift
done
[ -n "$tag" ] || { usage; exit 1; }
# v<major>.<minor>.<patch>-<something>: never a release's own tag.
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+-[0-9A-Za-z][0-9A-Za-z.-]*$ ]] \
    || die "$tag is not a prerelease tag such as v0.1.2-upstream: a release is made with release_all_workflow.sh"
version=${tag#v}
[[ $interval =~ ^[0-9]+$ ]] && [ "$interval" -ge 1 ] || die "--interval takes a number of seconds"
[[ $repo =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]] || die "--repo takes owner/name"
[ -n "$branch" ] || die "--branch takes a name"

# This machine's platform, by its name in the release's files; a stand-in build may say another.
this_platform() {
    case "$(uname -s)" in
        Darwin) echo macos ;;
        Linux) echo linux ;;
        MINGW*|MSYS*|CYGWIN*) echo windows ;;
        *) die "unknown system $(uname -s)" ;;
    esac
}
stand_in=${ONY_UPSTREAM_BUILD:-}
platform=${ONY_UPSTREAM_PLATFORM:-}
if [ -n "$platform" ]; then
    [ -n "$stand_in" ] || die "ONY_UPSTREAM_PLATFORM is for a stand-in build (ONY_UPSTREAM_BUILD) only"
    case "$platform" in macos|linux|windows) ;; *) die "ONY_UPSTREAM_PLATFORM: $platform is not macos, linux or windows" ;; esac
else
    platform=$(this_platform)
fi
[ -z "$arch" ] || [ "$platform" = linux ] || die "--arch is for Linux"
[ -z "$arch" ] || [ "$arch" = x86_64 ] || [ "$arch" = aarch64 ] || die "--arch takes x86_64 or aarch64"
# What the platform is called in the release's notes, and the name of its sums file.
case "$platform" in
    macos) label="macOS arm64"; sums_name="Ony-$version-macos-arm64.sha256" ;;
    linux) label="Linux ${arch:-x86_64}"; sums_name="Ony-$version-linux-${arch:-x86_64}.sha256" ;;
    windows) label="Windows x64"; sums_name="Ony-$version-windows-x64.sha256" ;;
esac
marker="<!-- upstream:$platform${arch:+-$arch} -->"

command -v gh >/dev/null || die "gh is needed (https://cli.github.com)"
command -v git >/dev/null || die "git is needed"
url="https://github.com/$repo.git"
home="$root/target/upstream/$tag"
src="$home/src"
logs="$home/logs"
built_file="$home/built-$platform${arch:+-$arch}"
mkdir -p "$logs"

# "<hash>  <file>" lines, the same on every system (Git Bash's sha256sum writes "<hash> *<file>").
sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi | sed 's/ \*/  /'
}
# The file name of a sums line.
sums_file() { local f=${1%$'\r'}; f=${f#\*}; echo "$f"; }

# --- one copy at a time ----------------------------------------------------------------------------

lock="$home/lock-$platform${arch:+-$arch}"
if ! mkdir "$lock" 2>/dev/null; then
    other=$(cat "$lock/pid" 2>/dev/null || true)
    if [ -n "$other" ] && kill -0 "$other" 2>/dev/null; then
        die "another copy (process $other) is building $tag here; stop it first"
    fi
    # Left by a copy that was killed.
    rm -rf "$lock"
    mkdir "$lock" || die "could not take $lock"
fi
echo $$ > "$lock/pid"
trap 'rm -rf "$lock"' EXIT
trap 'echo; say "stopped"; exit 130' INT TERM

# --- GitHub ----------------------------------------------------------------------------------------

gh auth status >/dev/null 2>&1 || die "gh is not logged in: gh auth login"
[ "$(gh api "repos/$repo" --jq .permissions.push 2>/dev/null)" = true ] \
    || die "gh's account cannot upload to $repo (it needs Contents: read and write there)"

# The release's state: "none", "prerelease", or what else it is, which this script leaves alone.
release_kind() {
    local kind
    kind=$(gh release view "$tag" --repo "$repo" --json isDraft,isPrerelease \
        --jq 'if .isDraft then "draft" elif .isPrerelease then "prerelease" else "release" end' 2>/dev/null) || kind=none
    echo "$kind"
}

# The commit the tag is on in the repository, or nothing.
tag_commit() {
    local sha
    # On an error gh still prints GitHub's answer: only a commit's id counts.
    sha=$(gh api "repos/$repo/commits/$tag" --jq .sha 2>/dev/null) || sha=
    [[ $sha =~ ^[0-9a-f]{40}$ ]] && echo "$sha" || true
}

# Puts the tag on `commit` in the repository: made when it is not there, moved when it is.
set_tag() {
    local commit=$1
    if [ -z "$(tag_commit)" ]; then
        gh api "repos/$repo/git/refs" -f "ref=refs/tags/$tag" -f "sha=$commit" >/dev/null
    else
        gh api -X PATCH "repos/$repo/git/refs/tags/$tag" -f "sha=$commit" -F force=true >/dev/null
    fi
}

# The notes, with this platform's line put in (or replaced), as one file.
notes_with_line() {
    local line=$1 body
    body=$(gh release view "$tag" --repo "$repo" --json body --jq .body 2>/dev/null || true)
    if [ -z "$body" ]; then
        body="Builds of \`$branch\` as it is pushed, one for each platform, for trying out. Not a release: no update feed offers them."
    fi
    printf '%s\n' "$body" | tr -d '\r' | grep -vF "$marker" || true
    printf -- '- %s %s\n' "$line" "$marker"
}

# A release that is there must be a prerelease: found out now, not after a build.
case "$(release_kind)" in
    none|prerelease) ;;
    *) die "$tag in $repo is a $(release_kind), not a prerelease: this script leaves it alone" ;;
esac

# --- one build -------------------------------------------------------------------------------------

# The clone, on `commit`, with the tag's version committed there.
prepare() {
    local commit=$1 current
    if [ ! -d "$src/.git" ]; then
        git clone --quiet --no-checkout "$url" "$src"
    fi
    git -C "$src" fetch --quiet --force "$url" "+refs/heads/$branch:refs/remotes/upstream/$branch"
    git -C "$src" reset --quiet --hard
    git -C "$src" checkout --quiet --force --detach "$commit"
    git -C "$src" clean --quiet -fd
    [ -z "$(git -C "$src" status --porcelain)" ] || die "$src has files that are not the commit's"
    current=$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"/\1/p' "$src/Cargo.toml" | head -1)
    [ -n "$current" ] || die "no version in $commit's Cargo.toml"
    if [ "$current" != "$version" ]; then
        # The crates the commit's Cargo.lock names, before the version changes it: offline, Cargo
        # cannot resolve the lock file again while one of them is missing from this machine's
        # cache, as each newly added one is.
        (cd "$src" && cargo fetch --locked --quiet)
        sed "/^\[workspace\.package\]/,/^\[/ s/^version = \"$current\"/version = \"$version\"/" "$src/Cargo.toml" > "$src/Cargo.toml.new"
        mv "$src/Cargo.toml.new" "$src/Cargo.toml"
        (cd "$src" && cargo update --workspace --offline --quiet)
        # Only the version lines may change.
        if grep -qvx -e "-version = \"$current\"" -e "+version = \"$version\"" \
            <<<"$(git -C "$src" diff -U0 Cargo.toml Cargo.lock | grep '^[-+][^-+]')"; then
            die "writing the version $version changed more than the version lines of Cargo.toml and Cargo.lock"
        fi
        git -C "$src" -c user.name="Ony upstream build" -c user.email="upstream-build@localhost" \
            commit --quiet -m "Version $version, for an upstream build of $commit" -- Cargo.toml Cargo.lock
    fi
}

# Builds in the clone, and writes the files to upload into $home/packages, the sums file last.
# Not run in $(...), where bash leaves set -e off: a step that fails ends the build there.
make_packages() {
    local files=() name
    # The build shows the branch's commit (Ony's status bar), not the one added for the version.
    export ONY_COMMIT=$commit_built
    rm -rf "$src/dist"
    case "$platform" in
        macos)
            if [ -n "$stand_in" ]; then
                (cd "$src" && VERSION=$version bash -c "$stand_in")
            else
                [ "$(uname -m)" = arm64 ] || die "macOS builds are made on Apple silicon"
                rm -f "$src/target/ony-releases/appcast.xml"
                (cd "$src" && scripts/release-macos.sh)
            fi
            files=("dist/Ony-$version-macos-arm64.dmg")
            if [ -z "$stand_in" ]; then
                xcrun stapler validate "$src/${files[0]}" >/dev/null || die "${files[0]} is not notarized"
            fi
            ;;
        linux)
            if [ -n "$stand_in" ]; then
                (cd "$src" && VERSION=$version ARCH=${arch:-x86_64} bash -c "$stand_in")
            else
                (cd "$src" && scripts/release-linux.sh --arch "${arch:-x86_64}")
            fi
            [ -s "$src/dist/$sums_name" ] || die "dist/$sums_name was not made"
            while read -r _ name; do
                [ -n "$name" ] && files+=("dist/$(sums_file "$name")")
            done < "$src/dist/$sums_name"
            ;;
        windows)
            if [ -n "$stand_in" ]; then
                (cd "$src" && VERSION=$version bash -c "$stand_in")
            else
                rm -f "$src/target/ony-releases/appcast-windows.xml"
                (cd "$src" && powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/release_windows.ps1)
            fi
            files=("dist/Ony-$version-windows-x64.msi")
            ;;
    esac
    [ ${#files[@]} -gt 0 ] || die "the build made no packages"
    for name in "${files[@]}"; do [ -s "$src/$name" ] || die "$name was not made"; done
    if [ "$platform" != linux ]; then
        (cd "$src/dist" && sha256 "${files[@]#dist/}") > "$src/dist/$sums_name"
    fi
    printf '%s\n' "${files[@]}" "dist/$sums_name" > "$home/packages"
}

# Uploads, deletes this platform's packages that this build no longer makes, writes the notes'
# line, and moves the tag.
publish() {
    local commit=$1 short=$2 upload=() kind old name keep tmp
    while IFS= read -r name; do upload+=("$src/$name"); done
    kind=$(release_kind)
    case "$kind" in
        none)
            set_tag "$commit"
            gh release create "$tag" --repo "$repo" --prerelease --verify-tag --title "Ony $version" \
                --notes "Builds of \`$branch\` as it is pushed, one for each platform, for trying out. Not a release: no update feed offers them." >/dev/null
            ;;
        prerelease) ;;
        *) die "$tag in $repo is a $kind, not a prerelease: this script leaves it alone" ;;
    esac

    # What the last build of this platform uploaded, by its sums file.
    tmp=$(mktemp -d "$home/old.XXXXXX")
    old=()
    if gh release download "$tag" --repo "$repo" --pattern "$sums_name" --dir "$tmp" >/dev/null 2>&1; then
        while read -r _ name; do [ -n "$name" ] && old+=("$(sums_file "$name")"); done < "$tmp/$sums_name"
    fi
    rm -rf "$tmp"

    gh release upload "$tag" --repo "$repo" --clobber "${upload[@]}" >/dev/null
    for name in ${old[@]+"${old[@]}"}; do
        keep=false
        for u in "${upload[@]}"; do [ "$(basename "$u")" = "$name" ] && keep=true; done
        $keep || gh release delete-asset "$tag" "$name" --repo "$repo" --yes >/dev/null 2>&1 || true
    done

    notes_with_line "$label: built from $short on $(date -u '+%Y-%m-%d %H:%M') UTC" > "$home/notes.md"
    gh release edit "$tag" --repo "$repo" --notes-file "$home/notes.md" >/dev/null

    # The tag follows the newest build: it moves only forward along the branch.
    local at
    at=$(tag_commit)
    if [ -z "$at" ] || [ "$at" = "$commit" ] \
        || git -C "$src" merge-base --is-ancestor "$at" "$commit" 2>/dev/null; then
        [ "$at" = "$commit" ] || set_tag "$commit"
    fi
}

# Builds `commit` and uploads it; the log has everything the build said.
build_commit() {
    local commit=$1 short=${1:0:7} log="$logs/${1:0:12}.log"
    commit_built=$short
    say "$branch is on $short: building $version for $label (log: ${log#"$root"/})"
    {
        prepare "$commit"
        make_packages
        echo "Uploading: $(tr '\n' ' ' < "$home/packages")"
        publish "$commit" "$short" < "$home/packages"
    } > "$log" 2>&1
}

# --- the loop --------------------------------------------------------------------------------------

failed=
say "watching $branch of $repo for $tag ($label), every ${interval}s$($once && echo ", once")"
while :; do
    head=$(git ls-remote "$url" "refs/heads/$branch" 2>/dev/null | cut -f1) || head=
    if [ -z "$head" ]; then
        say "could not read $branch from $repo; trying again later"
        $once && exit 1
    elif [ "$head" = "$(cat "$built_file" 2>/dev/null || true)" ]; then
        $once && { say "$branch is on ${head:0:7}, built already"; exit 0; }
    elif [ "$head" != "$failed" ]; then
        # In a subshell of its own and not in a condition, where set -e would be off: any step
        # that fails ends the build.
        set +e
        (set -e; build_commit "$head")
        status=$?
        set -e
        if [ "$status" -eq 0 ]; then
            echo "$head" > "$built_file"
            failed=
            say "uploaded ${head:0:7} for $label to $tag"
            if ! $keep_build; then
                rm -rf "$src/target" "$src/dist"
                say "deleted the build's target/ and dist/ (--keep-build keeps them)"
            fi
            $once && exit 0
        else
            failed=$head
            say "the build of ${head:0:7} failed; it is tried again when $branch moves on. The end of its log:"
            tail -n 15 "$logs/${head:0:12}.log" | sed 's/^/    /'
            $once && exit 1
        fi
    fi
    sleep "$interval"
done
