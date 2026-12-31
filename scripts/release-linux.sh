#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Makes a Linux release, for x86_64 or, when asked, aarch64: the AppImage, the .deb (Debian,
# Ubuntu), the .rpm (Fedora, openSUSE), the Arch package and the Flatpak, with their SHA-256
# sums. With --publish it then uploads them to the GitHub release of this version, the one
# scripts/release-macos.sh made from the same commit, or a new one, tagged on the commit they
# were built from.
#
#   scripts/release-linux.sh [--arch <arch>]             build and package, into dist/
#   scripts/release-linux.sh [--arch <arch>] --publish   the same, then upload
#
#   --arch x86_64|aarch64   default: x86_64. Each is a run of its own; the second to publish
#                           adds to the first one's release. No aarch64 package has been
#                           built or tried yet (docs/LINUX_RELEASE.md).
#
# Every architecture is built in an Ubuntu 22.04 container (packaging/linux/release.Dockerfile),
# from a clone of the commit in target/release-<arch>, so the packages need only its glibc, 2.35
# (build/deps.env's LINUX_RELEASE_GLIBC), whatever this machine runs; the Flatpak is built in the
# Flatpak SDK. This machine's architecture runs natively. Another one is built by its own
# compiler under QEMU, which takes hours; if the machine cannot run its programs yet, the script
# installs QEMU's user emulation (qemu-user-static, with apt and sudo).
#
# Nothing is signed: the sums say that a download is whole, not who made it. There is no update
# feed either (docs/LINUX_SUPPORT.md). When both systems are released, macOS goes first:
# release-macos.sh makes its release itself and stops at one that is already there.
#
# Needs, once per machine (docs/LINUX_RELEASE.md): Docker with buildx, usable by this user;
# flatpak and flatpak-builder; and gh, logged in, for --publish. linuxdeploy, nfpm and
# appstreamcli are in the container.
#
# Settings, from the environment:
#   ONY_RELEASES_REPO   where the release goes; default Sceptive/Ony (public)

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

die() { echo "error: $*" >&2; exit 1; }
step() { printf '\n==> %s\n' "$*"; }

publish=false
arches=(x86_64)
while [ $# -gt 0 ]; do
    case "$1" in
        --publish) publish=true ;;
        --arch)
            case "${2:-}" in
                x86_64|aarch64) arches=("$2"); shift ;;
                *) die "--arch is x86_64 or aarch64" ;;
            esac ;;
        -h|--help) sed -n '5,34p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) die "unknown option: $1" ;;
    esac
    shift
done

repo=${ONY_RELEASES_REPO:-Sceptive/Ony}

[ "$(uname -s)" = Linux ] || die "release-linux.sh runs on Linux"
[ -z "$(git status --porcelain)" ] || die "the working tree has changes: a release is made from a commit"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
build=$(git rev-list --count HEAD)
commit=$(git rev-parse HEAD)
short=$(git rev-parse --short "$commit")
here=$(uname -m)
# The newest glibc the packages may need (build/deps.env).
max_glibc=$(sed -n 's/^LINUX_RELEASE_GLIBC="\(.*\)"/\1/p' build/deps.env)
[ -n "$max_glibc" ] || die "build/deps.env has no LINUX_RELEASE_GLIBC"
tag="v$version"

# Docker's and Debian's name for an architecture.
other_name() { case "$1" in x86_64) echo amd64 ;; aarch64) echo arm64 ;; esac; }
packages_of() {
    echo "Ony-$version-$1.AppImage"
    echo "ony_${version}_$(other_name "$1").deb"
    echo "ony-$version.$1.rpm"
    echo "ony-$version-$1.pkg.tar.zst"
    echo "Ony-$version-$1.flatpak"
}
sums_of() { echo "Ony-$version-linux-$1.sha256"; }
files=()
for arch in "${arches[@]}"; do
    while IFS= read -r name; do files+=("$name"); done < <(packages_of "$arch"; sums_of "$arch")
done

# Whether the kernel hands this architecture's programs to QEMU, in containers and in the
# Flatpak sandbox too: there the emulator is not in sight, so it has to be opened beforehand,
# which is what the F flag says.
emulated() {
    local entry=/proc/sys/fs/binfmt_misc/qemu-$1
    [ -r "$entry" ] && grep -qx enabled "$entry" && grep -q '^flags:.*F' "$entry"
}

# What the container needs, before anything is built.
prepare_docker() {
    command -v docker >/dev/null && docker info >/dev/null 2>&1 \
        || die "Docker is needed to build the packages, and this user has to be able to use it"
    docker buildx version >/dev/null 2>&1 || die "Docker's buildx is needed to build the packages (docker-buildx)"
}

# What the other architecture needs, before anything is built.
prepare_emulation() {
    if ! emulated "$1"; then
        command -v apt-get >/dev/null \
            || die "install QEMU's static user emulation for $1, registered with binfmt_misc and the F flag"
        step "Installing QEMU's user emulation"
        sudo apt-get install -y -qq qemu-user-static
        emulated "$1" || die "QEMU is installed, but the kernel does not use it for $1 (/proc/sys/fs/binfmt_misc)"
    fi
}

# The packages of an architecture, all but the Flatpak, built in the container.
package_in_container() {
    local arch=$1 platform work
    platform=linux/$(other_name "$arch")
    work="$root/target/release-$arch"
    mkdir -p "$work/cargo"
    # A clone, so that the two builds do not share target/ and dist/. It stays, for the next
    # release to build on.
    [ -d "$work/src/.git" ] || git clone --quiet --no-checkout "$root" "$work/src"
    git -C "$work/src" fetch --quiet "$root" HEAD
    git -C "$work/src" checkout --quiet --force --detach "$commit"
    [ -z "$(git -C "$work/src" status --porcelain)" ] || die "$work/src has files that are not the commit's: remove it"
    rm -rf "${work:?}/src/dist"
    # The limit on open files: Docker gives a build a million, and apt closes every one of them
    # for each program it starts, which takes half an hour under QEMU.
    docker buildx build --load --ulimit nofile=1024:1024 --platform "$platform" -t "ony-release-$arch" \
        -f packaging/linux/release.Dockerfile .
    docker run --rm --init --platform "$platform" --user "$(id -u):$(id -g)" \
        -v "$work/src:/src" -v "$work/cargo:/cargo" -e CARGO_HOME=/cargo -e HOME=/tmp \
        -e ONY_REQUIRE_ALL=1 -e ONY_MAX_GLIBC="$max_glibc" -w /src "ony-release-$arch" scripts/package-linux.sh
    mkdir -p dist
    packages_of "$arch" | grep -v '\.flatpak$' | while IFS= read -r name; do
        cp "$work/src/dist/$name" dist/
    done
}

# What is at the release's address now: `new` when there is neither a tag nor a release, `add`
# when there is a release of this very commit without these files. Anything else stops.
where_it_goes() {
    local tagged assets name
    # An annotated tag's commit is on the ^{} line, after the tag's own.
    tagged=$(git ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}" | tail -1 | cut -f1)
    if assets=$(gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name' 2>/dev/null); then
        [ "$tagged" = "$commit" ] \
            || die "$repo has a release $tag, made from ${tagged:-no tag} and not from $commit: check that commit out, or set a new version in Cargo.toml"
        for name in "${files[@]}"; do
            ! grep -qxF "$name" <<<"$assets" || die "the release $tag already has $name"
        done
        echo add
    else
        [ -z "$tagged" ] || die "the tag $tag is already there without a release: set a new version in Cargo.toml"
        echo new
    fi
}

if $publish; then
    # Before the build, which takes a while: what would stop the end.
    step "Checking where $tag goes"
    command -v gh >/dev/null || die "gh is needed to publish (https://cli.github.com)"
    gh auth status >/dev/null 2>&1 || die "gh is not logged in (gh auth login)"
    [ "$(gh repo view "$repo" --json visibility --jq .visibility)" = PUBLIC ] \
        || die "$repo is not public: its downloads would need a GitHub login"
    git fetch --quiet origin
    [ -n "$(git branch -r --contains "$commit")" ] || die "$commit is not pushed: push it first"
    how=$(where_it_goes)
    if [ "$how" = add ]; then echo "adding to the release $tag in $repo, on $short"
    else echo "a new release $tag in $repo, on $short"; fi
fi

prepare_docker
for arch in "${arches[@]}"; do
    [ "$arch" = "$here" ] || prepare_emulation "$arch"
done

for arch in "${arches[@]}"; do
    if [ "$arch" = "$here" ]; then step "Building and packaging for $arch, on Ubuntu 22.04"
    else step "Building and packaging for $arch, on Ubuntu 22.04 under QEMU"; fi
    package_in_container "$arch"
    scripts/package-flatpak.sh "$arch"
done

[ "$(git rev-parse HEAD)" = "$commit" ] && [ -z "$(git status --porcelain)" ] \
    || die "the checkout changed while the packages were made: run this again"
for arch in "${arches[@]}"; do
    for name in $(packages_of "$arch"); do
        [ -s "dist/$name" ] || die "dist/$name was not made"
    done
    (cd dist && sha256sum $(packages_of "$arch") > "$(sums_of "$arch")")
done

if ! $publish; then
    step "Done, not published"
    for arch in "${arches[@]}"; do cat "dist/$(sums_of "$arch")"; done
    echo "To publish: scripts/release-linux.sh --publish"
    exit 0
fi

step "Publishing $tag to $repo"
# Asked again: the build took long enough for a release to be made meanwhile.
how=$(where_it_goes)
if [ "$how" = new ]; then
    # The tag is made by the release, on the commit the packages were built from.
    gh release create "$tag" --repo "$repo" --target "$commit" --title "Ony $version" \
        --notes "Ony $version (build $build, $short)."
fi
(cd dist && gh release upload "$tag" --repo "$repo" "${files[@]}")
git fetch --quiet --tags origin
echo "Published: https://github.com/$repo/releases/tag/$tag"
