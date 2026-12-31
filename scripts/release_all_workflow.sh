#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# One release of Ony for macOS, Linux and Windows, made on three machines, published once.
# Each machine builds and signs with its own release script, without --publish, and uploads to a
# draft release; nobody sees anything until `finish`, which publishes the draft and only then
# pushes the update feeds, so an installed copy is never offered a download that is not there.
#
#   1. Once, on the branch the release is made from, with a clean working tree:
#                           scripts/release_all_workflow.sh start
#        asks for the version (Return takes the one it suggests), opens the release notes in your
#        editor (below), writes the version into Cargo.toml and Cargo.lock and commits that, tags
#        the commit v<version>, pushes the branch and the tag to ONY_RELEASES_REPO, and makes the
#        draft release v<version> on it, with the notes.
#   2. On each machine, on that tag (any order, at the same time if you like):
#        Mac (Apple silicon):  scripts/release_all_workflow.sh build
#        Linux:                scripts/release_all_workflow.sh build [--arch aarch64]
#        Windows, Git Bash:    scripts/release_all_workflow.sh build
#      runs release-macos.sh, release-linux.sh or release_windows.ps1 (without --publish), then
#      uploads the packages, their SHA-256 sums and, for macOS and Windows, the new feed entry.
#      The Windows MSI is not Authenticode-signed for now; it has an update check, and a feed
#      entry, only when WinSparkle's key is on that machine (docs/WINDOWS_RELEASE.md).
#   3. Anywhere:            scripts/release_all_workflow.sh status
#        what the draft has and what it still lacks.
#   4. Look at the draft on GitHub; download and try the packages. Change the notes any time:
#                           scripts/release_all_workflow.sh notes
#   5. One machine, with SSH access to the feed repository:
#                           scripts/release_all_workflow.sh finish
#        checks that every platform is there and that each feed entry's EdDSA signature matches
#        the uploaded file and the public key shipped in the app; shows the notes and asks
#        (e to edit them once more); publishes the draft with them, and pushes appcast.xml, and
#        appcast-windows.xml when there is a Windows entry, each entry with the notes.
#
# The release notes are the file target/release-all/v<version>/release-notes.md, in Markdown:
# what the release page shows, and what the update window shows on macOS (Sparkle) and Windows
# (WinSparkle), as HTML rendered by GitHub. start makes it, with the commits since the last
# release in a comment to pick from (<!-- --> comments are left out), and opens it in git's
# editor (GIT_EDITOR, core.editor, VISUAL, EDITOR, else vi); notes opens it again and copies it
# to the draft. finish does not publish while the notes are empty or the template unchanged. A
# machine without the file takes the draft's notes into it, so finish can run on any machine.
#
#   scripts/release_all_workflow.sh abort      deletes the draft, before it is published; the
#                                              tag stays, so the next start takes a new version.
#                                              The notes are kept, in
#                                              target/release-all/release-notes-v<version>.md
#
# Options:
#   --version <version>               for start: the version, instead of asking for it. Without
#                                     a terminal it is needed, and start goes on without asking
#   --platforms macos,linux,windows   for start, status and finish: what the release has;
#                                     default all three. A release without one platform is
#                                     a decision, so it is said here and not guessed.
#   --arch x86_64|aarch64             for build on Linux, passed to release-linux.sh
#   --clobber                         for build: replace this platform's files in the draft
#   --skip-build                      for build: upload what the last run left in dist/
#   --no-notes                        for finish: publish with "Ony <version>" for notes, and
#                                     none in the update window
#
# Needs: git and gh, logged in to an account that can make releases in ONY_RELEASES_REPO, on
# every machine; what each platform's script needs (docs/MACOS_RELEASE.md, LINUX_RELEASE.md,
# WINDOWS_RELEASE.md); for finish, an openssl with Ed25519 (Homebrew's openssl@4, or Git for
# Windows'), xmllint, and SSH access to ONY_FEED_REPO. Only the machine that runs finish pushes
# the feeds: the others need no access to the feed repository.
#
# Settings, from the environment:
#   ONY_RELEASES_REPO   where the release goes; default Sceptive/Ony (public)
#   ONY_FEED_REPO       where the feeds go; default Sceptive/Ony-releases

set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

die() { echo "error: $*" >&2; exit 1; }
step() { printf '\n==> %s\n' "$*"; }
# The comment at the top, from its first sentence to the end.
usage() { awk 'NR > 4 && /^#/ { sub(/^# ?/, ""); print; next } NR > 4 { exit }' "$0"; }

command=${1:-}
[ -n "$command" ] || { usage; exit 1; }
shift
platforms=macos,linux,windows
arch=
new_version=
clobber=false
skip_build=false
no_notes=false
while [ $# -gt 0 ]; do
    case "$1" in
        --platforms) platforms=${2:-}; shift ;;
        --version) new_version=${2:-}; shift ;;
        --arch) arch=${2:-}; shift ;;
        --clobber) clobber=true ;;
        --skip-build) skip_build=true ;;
        --no-notes) no_notes=true ;;
        -h|--help) usage; exit 0 ;;
        *) die "unknown option: $1" ;;
    esac
    shift
done
for p in ${platforms//,/ }; do
    case "$p" in macos|linux|windows) ;; *) die "--platforms: $p is not macos, linux or windows" ;; esac
done

repo=${ONY_RELEASES_REPO:-Sceptive/Ony}
feed_repo=${ONY_FEED_REPO:-Sceptive/Ony-releases}
[ -z "$new_version" ] || [ "$command" = start ] || die "--version is for start"

# The release's version, from Cargo.toml; start may change it.
use_version() {
    version=$1
    tag="v$version"
    # Where finish keeps what it downloaded, so that a finish that stopped can be run again.
    work="$root/target/release-all/$tag"
    notes_file="$work/release-notes.md"
}
cargo_version() { sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"/\1/p' Cargo.toml | head -1; }
use_version "$(cargo_version)"
[ -n "$version" ] || die "no version in Cargo.toml"

command -v gh >/dev/null || die "gh is needed (https://cli.github.com)"

# This machine's platform, by its own name for the release's files.
this_platform() {
    case "$(uname -s)" in
        Darwin) echo macos ;;
        Linux) echo linux ;;
        MINGW*|MSYS*|CYGWIN*) echo windows ;;
        *) die "unknown system $(uname -s)" ;;
    esac
}

# "<hash>  <file>" lines. sha256sum in Git Bash writes "<hash> *<file>" (binary mode), which
# sha256sum -c also reads; the usual form is written here, the same on every platform.
sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi | sed 's/ \*/  /'
}

# The file name of a "<hash>  <file>" or "<hash> *<file>" line, read with `read -r _ name`.
sums_file() { local f=${1%$'\r'}; echo "${f#\*}"; }

# The draft's state: "draft <commit>", "published <commit>" or nothing. The commit is the tag's,
# which start pushes: a release made on a tag that is there may record the default branch as its
# target. A draft made before its tag existed has the commit as its target.
release_state() {
    local state commit
    state=$(gh release view "$tag" --repo "$repo" --json isDraft,targetCommitish \
        --jq '(if .isDraft then "draft" else "published" end) + " " + .targetCommitish' 2>/dev/null) || true
    [ -n "$state" ] || return 0
    commit=$(gh api "repos/$repo/commits/$tag" --jq .sha 2>/dev/null) || commit=
    echo "${state%% *} ${commit:-${state#* }}"
}

assets() {
    gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name'
}

# The sums file a platform uploads: it names the platform's packages, so the packages need no
# list of their own here.
sums_pattern() {
    case "$1" in
        macos) echo "^Ony-$version-macos-[^ ]*\\.sha256\$" ;;
        linux) echo "^Ony-$version-linux-[^ ]*\\.sha256\$" ;;
        windows) echo "^Ony-$version-windows-[^ ]*\\.sha256\$" ;;
    esac
}
# The feed entry a platform uploads, which finish puts into the feed and removes from the release.
item_name() { echo "appcast-item-$1.xml"; }
feed_file() { case "$1" in macos) echo appcast.xml ;; windows) echo appcast-windows.xml ;; esac; }
has_feed() { [ "$1" = macos ] || [ "$1" = windows ]; }
# macOS always has an update check; Windows only when its MSI was built with WinSparkle's key.
needs_feed() { [ "$1" = macos ]; }

# The <item> of the feed file $1 whose sparkle:version is $2.
item_of_build() {
    awk -v build="<sparkle:version>$2</sparkle:version>" '
        /^ *<item>/ { block = ""; inside = 1 }
        inside { block = block $0 "\n" }
        /^ *<\/item>/ { inside = 0; if (index(block, build)) { printf "%s", block; found = 1 } }
        END { exit found ? 0 : 1 }' "$1"
}

attr() { sed -n "s/.*$1=\"\\([^\"]*\\)\".*/\\1/p" | head -1; }

# The three numbers of a version, which Windows Installer compares.
msi_numbers() { echo "${1%%-*}"; }

# --- release notes --------------------------------------------------------------------------------

# What a draft says while its notes are not written; finish takes it for no notes.
notes_pending="The release notes are not written yet."
notes_template_body=$'## What\'s new\n\n- '
# The template as notes_text gives it back, without the space that ends it.
notes_template_text=$'## What\'s new\n\n-'

# The notes file without its <!-- --> comments and the blank lines around it.
notes_text() {
    perl -0777 -pe 's/<!--.*?-->//gs; s/\A\s+//; s/\s+\z/\n/' "$1"
}

# Whether the notes file $1 has notes: not empty, not the template, not the draft's placeholder.
notes_written() {
    local text
    text=$(notes_text "$1")
    [ -n "$text" ] && [ "$text" != "$notes_template_text" ] && [ "$text" != "$notes_pending" ]
}

# A new notes file: the template, and the commits since the last release in a comment.
write_notes_template() {
    local last range
    mkdir -p "$work"
    last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' --exclude '*-upstream' HEAD 2>/dev/null || true)
    [ -n "$last" ] && range="$last..HEAD" || range=HEAD
    {
        echo "<!--"
        echo "Release notes for Ony $version, in Markdown: the release page, and the update window on"
        echo "macOS and Windows. Write them for the people who use Ony. Comments like this one are left"
        echo "out. Save and close the editor to go on; leave the template as it is to stop."
        echo
        if [ -n "$last" ]; then echo "Commits since $last:"; else echo "Commits so far:"; fi
        git log --no-merges --format='  %s' "$range" | sed 's/-->/- ->/g' | head -200
        echo "-->"
        printf '%s\n' "$notes_template_body"
    } > "$notes_file"
}

# Opens the notes file in git's editor, as git opens a commit message.
edit_notes() {
    local editor
    [ -t 0 ] && [ -t 1 ] || die "there is no terminal to edit the notes on: edit $notes_file, then scripts/release_all_workflow.sh notes"
    editor=$(git var GIT_EDITOR) || die "git names no editor: set EDITOR"
    echo "Opening $notes_file in $editor"
    eval "$editor \"\$notes_file\"" || die "the editor ($editor) failed; the notes are in $notes_file"
}

# The draft's notes into the notes file, when this machine has none.
fetch_notes() {
    [ -f "$notes_file" ] && return 0
    local body
    body=$(gh release view "$tag" --repo "$repo" --json body --jq .body) || die "cannot read the notes of $tag"
    mkdir -p "$work"
    if [ -n "$body" ] && [ "$body" != "$notes_pending" ]; then
        printf '%s\n' "$body" | tr -d '\r' > "$notes_file"
        echo "The notes are $tag's on GitHub, now in $notes_file"
    else
        write_notes_template
    fi
}

# What the draft shows: the notes, or the placeholder while there are none.
draft_notes_file() {
    if notes_written "$notes_file"; then notes_text "$notes_file"; else echo "$notes_pending"; fi > "$work/draft-notes.md"
    echo "$work/draft-notes.md"
}

# The notes as the page the update window shows: GitHub's own rendering of them.
notes_html() {
    local html
    notes_text "$notes_file" > "$work/notes-text.md"
    html=$(gh api markdown -f mode=gfm -f context="$repo" -F text=@"$work/notes-text.md") \
        || die "GitHub did not render the notes (gh api markdown)"
    cat <<HTML
<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="color-scheme" content="light dark">
<style>
body { font: 13px/1.45 -apple-system, "Segoe UI", system-ui, sans-serif; margin: 10px 14px; color: #1f2328; background: #fff; }
a { color: #0969da; }
h1, h2, h3 { font-size: 1.1em; margin: 1em 0 .4em; }
h1:first-child, h2:first-child, h3:first-child { margin-top: 0; }
ul, ol { padding-left: 1.4em; }
code { font: 12px ui-monospace, Menlo, Consolas, monospace; background: rgba(127,127,127,.15); padding: 0 .25em; border-radius: 3px; }
img { max-width: 100%; }
@media (prefers-color-scheme: dark) { body { color: #e6edf3; background: #1e1e1e; } a { color: #4493f8; } }
</style></head><body>
$html
</body></html>
HTML
}

# The feed entry $1 with the notes as its <description>, before the <enclosure>, where both
# updaters read it. The entry's signature is the file's, so the entry may take more.
item_with_notes() {
    local html
    html=$(sed 's/]]>/]]]]><![CDATA[>/g' "$work/notes.html")
    # From the environment: awk -v would read the backslashes in the HTML as escapes.
    NOTES_HTML=$html awk '
        /^ *<description>/ { skip = 1 }
        skip { if (/<\/description>/) skip = 0; next }
        !done && /^ *<enclosure / { printf "      <description><![CDATA[%s]]></description>\n", ENVIRON["NOTES_HTML"]; done = 1 }
        { print }
        END { exit done ? 0 : 1 }' "$1"
}

notes_command() {
    local state
    state=$(release_state)
    case "$state" in
        draft\ *) ;;
        published\ *) die "$tag is published: change its notes on GitHub; the update feeds keep theirs" ;;
        *) die "there is no draft release $tag in $repo: scripts/release_all_workflow.sh start" ;;
    esac
    fetch_notes
    edit_notes
    gh release edit "$tag" --repo "$repo" --notes-file "$(draft_notes_file)" >/dev/null
    if notes_written "$notes_file"; then echo "The draft $tag has the notes"; else echo "The notes are still the template: finish will not publish"; fi
}

# --- start ----------------------------------------------------------------------------------------

# The git remote that is ONY_RELEASES_REPO, or its SSH address when no remote is.
releases_remote() {
    local r url want
    want=$(echo "$repo" | tr '[:upper:]' '[:lower:]')
    for r in $(git remote); do
        url=$(git remote get-url "$r" | tr '[:upper:]' '[:lower:]')
        url=${url%/}
        url=${url%.git}
        case "$url" in *github.com[:/]"$want") echo "$r"; return ;; esac
    done
    echo "git@github.com:$repo.git"
}

# Whether the version $1 is taken: a tag here or in the releases repository, or a release there.
taken() {
    git rev-parse --quiet --verify "refs/tags/v$1" >/dev/null && return 0
    git ls-remote --exit-code --tags "$remote" "refs/tags/v$1" >/dev/null 2>&1 && return 0
    gh release view "v$1" --repo "$repo" >/dev/null 2>&1
}

# The version after $1: the last of the three numbers raised, so that Windows Installer takes it,
# and the word after the dash kept without its number (0.1.0-dev.2 -> 0.1.1-dev).
next_version() {
    local numbers=${1%%-*} label='' major minor patch
    [ "$numbers" = "$1" ] || label=${1#*-}
    label=${label%%.*}
    IFS=. read -r major minor patch <<<"$numbers"
    echo "$major.$minor.$((patch + 1))${label:+-$label}"
}

start() {
    [ -z "$(git status --porcelain)" ] || die "the working tree has changes: a release is made from a commit"
    local branch current suggested answer build commit short ok
    branch=$(git symbolic-ref --quiet --short HEAD) \
        || die "HEAD is detached: check out the branch the release is made from"
    [ "$(gh repo view "$repo" --json visibility --jq .visibility)" = PUBLIC ] \
        || die "$repo is not public: its downloads would need a GitHub login, which the updaters have not"
    remote=$(releases_remote)

    step "Checking $branch against $repo"
    local rc=0
    git ls-remote --exit-code "$remote" "refs/heads/$branch" >/dev/null 2>&1 || rc=$?
    case $rc in
        0) git fetch --quiet "$remote" "refs/heads/$branch"
           git merge-base --is-ancestor FETCH_HEAD HEAD \
               || die "$repo has commits on $branch that are not here: pull them first" ;;
        2) echo "note: $repo has no branch $branch yet; it is pushed there" ;;
        *) die "cannot read $repo with git ($remote)" ;;
    esac

    step "Choosing the version"
    current=$version
    suggested=$current
    if taken "$current"; then
        echo "Cargo.toml has $current, which is tagged or released already."
        suggested=$(next_version "$current")
        while taken "$suggested"; do suggested=$(next_version "$suggested"); done
    fi
    if [ -n "$new_version" ]; then
        answer=$new_version
    elif [ -t 0 ]; then
        read -r -p "Version to release [$suggested]: " answer
        answer=${answer:-$suggested}
    else
        die "there is no terminal to ask on: give --version <version>"
    fi
    [[ $answer =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$ ]] \
        || die "$answer is not a version such as 0.2.0 or 0.2.0-beta.1"
    ! taken "$answer" || die "v$answer is taken already: a tag here or in $repo, or a release there"
    [ "$(printf '%s\n%s\n' "$(msi_numbers "$current")" "$(msi_numbers "$answer")" | sort -V | tail -1)" \
        = "$(msi_numbers "$answer")" ] || die "$answer is lower than $current"
    use_version "$answer"
    case "$version" in
        *-*) echo "note: $version has a suffix; it is published as an ordinary release, so that releases/latest finds it" ;;
    esac
    build=$(git rev-list --count HEAD)
    [ "$version" = "$current" ] || build=$((build + 1))

    # Read from GitHub Pages, as the installed copies read them: what would stop finish.
    local owner name pages p url feed
    owner=${feed_repo%%/*}
    name=${feed_repo#*/}
    pages="https://$(echo "$owner" | tr '[:upper:]' '[:lower:]').github.io/$name"
    for p in ${platforms//,/ }; do
        has_feed "$p" || continue
        url="$pages/$(feed_file "$p")"
        feed=$(curl -fsSL "$url" 2>/dev/null || true)
        if [ -z "$feed" ]; then
            echo "note: $url is not there yet; finish starts it"
            continue
        fi
        ! grep -q "<sparkle:version>$build</sparkle:version>" <<<"$feed" || die "$url already lists build $build"
        if [ "$p" = windows ]; then
            check_windows_numbers <<<"$feed"
        fi
    done

    step "Releasing $tag (build $build)"
    [ "$version" = "$current" ] || echo "  Cargo.toml and Cargo.lock: $current -> $version, committed on $branch"
    echo "  the tag $tag on that commit"
    echo "  $branch and $tag pushed to $repo ($remote)"
    echo "  the draft release $tag in $repo"
    if [ -t 0 ]; then
        read -r -p "Go on? [y/N] " ok
        [[ $ok =~ ^[Yy] ]] || die "stopped; nothing was changed"
    fi

    step "Release notes"
    if [ -f "$notes_file" ]; then echo "Going on with $notes_file"; else write_notes_template; fi
    if [ -t 0 ] && [ -t 1 ]; then
        edit_notes
        notes_written "$notes_file" || die "the notes are the template still: stopped; nothing was changed but $notes_file"
    else
        echo "note: no terminal to edit them on; finish will not publish until $notes_file is written (scripts/release_all_workflow.sh notes)"
    fi

    if [ "$version" != "$current" ]; then
        command -v cargo >/dev/null || die "cargo is needed, to write the version into Cargo.lock"
        sed "/^\[workspace\.package\]/,/^\[/ s/^version = \"$current\"/version = \"$version\"/" Cargo.toml >Cargo.toml.new
        mv Cargo.toml.new Cargo.toml
        cargo update --workspace --offline --quiet
        # Only the version lines may change.
        if [ "$(cargo_version)" != "$version" ] \
            || [ "$(git status --porcelain | awk '{ print $2 }' | sort | tr '\n' ' ')" != "Cargo.lock Cargo.toml " ] \
            || grep -qvx -e "-version = \"$current\"" -e "+version = \"$version\"" \
                <<<"$(git diff -U0 Cargo.toml Cargo.lock | grep '^[-+][^-+]')"; then
            git diff --stat
            git checkout -- Cargo.toml Cargo.lock
            die "writing the version changed more than the version lines: put back"
        fi
        git commit --quiet -m "Version $version" -- Cargo.toml Cargo.lock
    fi
    commit=$(git rev-parse HEAD)
    short=$(git rev-parse --short HEAD)
    git tag -a "$tag" -m "Ony $version" "$commit"
    if ! git push --atomic --quiet "$remote" "$commit:refs/heads/$branch" "refs/tags/$tag"; then
        echo "error: the push failed: the tag $tag$([ "$version" = "$current" ] || echo " and the commit $short") are only here." >&2
        echo "  push again:  git push --atomic $remote $branch $tag" >&2
        echo "  or undo:     git tag -d $tag$([ "$version" = "$current" ] || echo " && git reset --hard HEAD~1")" >&2
        exit 1
    fi
    echo "Pushed $branch ($short) and $tag to $repo"

    step "Making the draft release $tag in $repo"
    gh release create "$tag" --repo "$repo" --draft --verify-tag --title "Ony $version" \
        --notes-file "$(draft_notes_file)" \
        || die "the tag $tag is pushed, but the draft was not made: gh release create $tag --repo $repo --draft --verify-tag --title \"Ony $version\""
    echo
    echo "The draft is on $tag ($commit). On each machine:"
    echo "    git fetch --tags && git checkout --detach $tag"
    echo "    scripts/release_all_workflow.sh build"
    echo "Then: scripts/release_all_workflow.sh status, and finish. The notes: $notes_file (notes to change them)."
}

# Windows Installer replaces an installed copy only when the three numbers are higher.
check_windows_numbers() {
    local new old
    new=$(msi_numbers "$version")
    while IFS= read -r old; do
        [ -n "$old" ] || continue
        old=$(msi_numbers "$old")
        [ "$(printf '%s\n%s\n' "$old" "$new" | sort -V | tail -1)" = "$new" ] && [ "$old" != "$new" ] \
            || die "the Windows feed has $old: Windows Installer would not replace it with $new. Raise the number in Cargo.toml, not only what follows the dash"
    done < <(sed -n 's/.*<sparkle:shortVersionString>\([^<]*\)<.*/\1/p')
}

# --- build ----------------------------------------------------------------------------------------

build() {
    local platform state commit build files=() item="" target buildinfo built_in=""
    platform=$(this_platform)
    [ -z "$arch" ] || [ "$platform" = linux ] || die "--arch is for Linux"
    state=$(release_state)
    case "$state" in
        draft\ *) commit=${state#draft } ;;
        published\ *) die "$tag is published already: nothing can be added to it" ;;
        *) die "there is no draft release $tag in $repo: scripts/release_all_workflow.sh start" ;;
    esac
    [ "$(git rev-parse HEAD)" = "$commit" ] || die "the draft is on $commit and this checkout is on $(git rev-parse HEAD): git checkout --detach $commit"
    [ -z "$(git status --porcelain)" ] || die "the working tree has changes: a release is made from a commit"
    build=$(git rev-list --count HEAD)

    # What this platform already has in the draft: a second upload is asked for, not assumed.
    local existing
    existing=$(assets | grep -E "$(sums_pattern "$platform")" || true)
    if [ "$platform" = linux ]; then
        existing=$(grep -E "linux-${arch:-x86_64}\\.sha256\$" <<<"$existing" || true)
    fi
    [ -z "$existing" ] || $clobber || die "the draft already has $existing: --clobber to replace it"

    step "Building and signing for $platform"
    case "$platform" in
        macos)
            [ "$(uname -m)" = arm64 ] || die "macOS releases are made on Apple silicon"
            # The script adds the entry to what it finds there; a stale file would carry this build.
            $skip_build || { rm -f target/ony-releases/appcast.xml; scripts/release-macos.sh; }
            files=("dist/Ony-$version-macos-arm64.dmg")
            xcrun stapler validate "${files[0]}" >/dev/null || die "${files[0]} is not notarized"
            item=target/ony-releases/appcast.xml
            target=aarch64-apple-darwin
            ;;
        linux)
            local a=${arch:-x86_64} sums
            $skip_build || scripts/release-linux.sh --arch "$a"
            sums="dist/Ony-$version-linux-$a.sha256"
            [ -s "$sums" ] || die "$sums was not made"
            while read -r _ name; do files+=("dist/$(sums_file "$name")"); done < "$sums"
            # Built in release-linux.sh's container, from its clone of the commit.
            target=$a-unknown-linux-gnu
            built_in="target/release-$a/src/"
            [ -f "${built_in}dist/$target/BUILDINFO" ] || die "${built_in}dist/$target/BUILDINFO was not made"
            ;;
        windows)
            $skip_build || {
                rm -f target/ony-releases/appcast-windows.xml
                powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/release_windows.ps1
            }
            files=("dist/Ony-$version-windows-x64.msi")
            # Not Authenticode-signed for now: Windows warns when it is opened (SmartScreen).
            [ "$(powershell.exe -NoProfile -Command "(Get-AuthenticodeSignature -LiteralPath '${files[0]}').Status" | tr -d '\r')" = Valid ] \
                || echo "note: ${files[0]} is not Authenticode-signed"
            item=target/ony-releases/appcast-windows.xml
            if [ ! -s "$item" ]; then
                echo "note: no WinSparkle key here, so this MSI has no update check and there is no feed entry"
                item=
            fi
            target=x86_64-pc-windows-msvc
            ;;
    esac
    for f in "${files[@]}"; do [ -s "$f" ] || die "$f was not made"; done

    # Made from this commit, and nothing else: the build says so.
    buildinfo="${built_in}dist/$target/BUILDINFO"
    if [ -n "$target" ] && [ -f "$buildinfo" ]; then
        local built
        built=$(sed -n 's/^commit: *//p' "$buildinfo")
        # By prefix: a clone (release-linux.sh's) may shorten hashes to another length.
        [ -n "$built" ] && [[ "$(git rev-parse HEAD)" == "$built"* ]] || die "$buildinfo says it was built from '$built', not from $(git rev-parse --short HEAD)"
    fi

    mkdir -p "$work"
    local upload=("${files[@]}")
    if [ "$platform" != linux ]; then
        local sums_name
        sums_name="Ony-$version-${files[0]#dist/Ony-$version-}"
        sums_name="${sums_name%.*}.sha256"
        (cd dist && sha256 "${files[@]#dist/}") > "$work/$sums_name"
        upload+=("$work/$sums_name")
    else
        upload+=("dist/Ony-$version-linux-${arch:-x86_64}.sha256")
    fi
    if [ -n "$item" ]; then
        item_of_build "$item" "$build" > "$work/$(item_name "$platform")" \
            || die "$item has no entry for build $build"
        # The entry names the file as the release will serve it.
        local url
        url=$(attr url < "$work/$(item_name "$platform")")
        [ "$url" = "https://github.com/$repo/releases/download/$tag/$(basename "${files[0]}")" ] \
            || die "the feed entry points at $url, not at this release's $(basename "${files[0]}")"
        upload+=("$work/$(item_name "$platform")")
    fi

    step "Uploading to the draft $tag"
    local flags=()
    $clobber && flags+=(--clobber)
    gh release upload "$tag" --repo "$repo" ${flags[@]+"${flags[@]}"} "${upload[@]}"
    echo "Uploaded $(printf '%s ' "${upload[@]##*/}")"
    echo "When every platform is in: scripts/release_all_workflow.sh status, then finish"
}

# --- status ---------------------------------------------------------------------------------------

# Prints what each platform has; true when every platform asked for is complete.
check_assets() {
    local list p sums name complete=true
    list=$(assets)
    for p in ${platforms//,/ }; do
        sums=$(grep -E "$(sums_pattern "$p")" <<<"$list" || true)
        if [ -z "$sums" ]; then
            echo "  $p: nothing yet"
            complete=false
            continue
        fi
        for name in $sums; do
            local missing=()
            while read -r _ file; do
                file=$(sums_file "$file")
                grep -qxF "$file" <<<"$list" || missing+=("$file")
            done < <(gh release download "$tag" --repo "$repo" --pattern "$name" --output - 2>/dev/null)
            if needs_feed "$p" && ! grep -qxF "$(item_name "$p")" <<<"$list" && [ ! -s "$work/$(item_name "$p")" ]; then
                missing+=("$(item_name "$p")")
            fi
            if [ ${#missing[@]} -eq 0 ]; then
                echo "  $p: $name, complete"
            else
                echo "  $p: $name, missing ${missing[*]}"
                complete=false
            fi
        done
    done
    $complete
}

status() {
    local state
    state=$(release_state)
    [ -n "$state" ] || die "there is no release $tag in $repo"
    echo "$tag in $repo: ${state% *}, on ${state#* }"
    if check_assets; then echo "Every platform is in."; else echo "Not every platform is in yet."; fi
    if [ -f "$notes_file" ]; then
        notes_written "$notes_file" && echo "Notes: $notes_file" || echo "Notes: not written yet ($notes_file)"
    else
        echo "Notes: on GitHub only; finish or notes takes them here"
    fi
}

# --- finish ---------------------------------------------------------------------------------------

# An openssl that verifies Ed25519 signatures of whole files (LibreSSL, macOS's own, does not).
find_openssl() {
    local c
    for c in "$(brew --prefix openssl@4 2>/dev/null)/bin/openssl" /opt/homebrew/opt/openssl@4/bin/openssl \
        /usr/bin/openssl /mingw64/bin/openssl "$(command -v openssl 2>/dev/null)"; do
        [ -x "$c" ] && "$c" version 2>/dev/null | grep -q '^OpenSSL [3-9]' && { echo "$c"; return; }
    done
    die "an OpenSSL 3 or newer is needed to check the signatures (brew install openssl@4)"
}

# Whether $2 (base64) is the Ed25519 signature of the file $1 by the public key $3 (base64).
ed_verify() {
    local dir=$work/ed ok=0
    mkdir -p "$dir"
    # SubjectPublicKeyInfo for Ed25519: a fixed header, then the key's 32 bytes.
    { printf '\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00'; base64 -d <<<"$3"; } > "$dir/key.der"
    base64 -d <<<"$2" > "$dir/sig"
    "$openssl" pkeyutl -verify -pubin -keyform DER -inkey "$dir/key.der" -rawin -in "$1" -sigfile "$dir/sig" >/dev/null 2>&1 || ok=1
    rm -rf "$dir"
    return $ok
}

finish() {
    local state commit build
    state=$(release_state)
    case "$state" in
        draft\ *|published\ *) commit=${state#* } ;;
        *) die "there is no release $tag in $repo" ;;
    esac
    build=$(git rev-list --count "$commit" 2>/dev/null) || die "$commit is not here: git fetch origin"
    mkdir -p "$work"
    local openssl
    openssl=$(find_openssl)
    command -v xmllint >/dev/null || die "xmllint is needed"

    local p name file
    if [ "${state%% *}" = draft ]; then
        step "Checking the draft"
        check_assets || die "not every platform is in (scripts/release_all_workflow.sh status), or --platforms"
        local list
        list=$(assets)
        for p in ${platforms//,/ }; do
            has_feed "$p" || continue
            name=$(item_name "$p")
            if grep -qxF "$name" <<<"$list"; then
                gh release download "$tag" --repo "$repo" --pattern "$name" --dir "$work" --clobber
            fi
            if [ ! -s "$work/$name" ]; then
                needs_feed "$p" && die "no $name"
                echo "  $p: no feed entry, so no update is offered"
                continue
            fi
            # The entry's file, its length, and its signature by the key the shipped app has.
            local entry url key_file key
            entry=$(cat "$work/$name")
            url=$(attr url <<<"$entry")
            file=${url##*/}
            grep -q "<sparkle:version>$build</sparkle:version>" <<<"$entry" || die "$name is not for build $build"
            [ "$url" = "https://github.com/$repo/releases/download/$tag/$file" ] || die "$name points at $url"
            grep -qxF "$file" <<<"$list" || die "$name names $file, which the draft does not have"
            gh release download "$tag" --repo "$repo" --pattern "$file" --dir "$work" --clobber
            [ "$(wc -c < "$work/$file" | tr -d ' ')" = "$(attr length <<<"$entry")" ] || die "$file's length is not the one in $name"
            case "$p" in
                macos) key_file=packaging/macos/sparkle-public-key ;;
                windows) key_file=packaging/windows/winsparkle-public-key ;;
            esac
            key=$(git show "$commit:$key_file" 2>/dev/null | tr -d '[:space:]') || die "$key_file is not in $commit"
            [ -n "$key" ] || die "$key_file is empty in $commit"
            ed_verify "$work/$file" "$(attr 'sparkle:edSignature' <<<"$entry")" "$key" \
                || die "$file's signature in $name is not by the key in $key_file: installed copies would refuse it"
            echo "  $file: length and signature match ($key_file)"
            rm -f "$work/$file"
        done

        step "Release notes"
        if $no_notes; then
            echo "  --no-notes: the release and the update window have none"
        else
            fetch_notes
            local answer=
            while :; do
                if ! notes_written "$notes_file"; then
                    [ -t 0 ] && [ -t 1 ] || die "the notes are not written: $notes_file, or --no-notes"
                    echo "The notes are not written yet."
                    edit_notes
                    notes_written "$notes_file" || die "the notes are not written: nothing was published"
                fi
                notes_html > "$work/notes.html"
                [ -t 0 ] && [ -t 1 ] || break
                printf '\n%s\n\n' "$(notes_text "$notes_file")"
                echo "(as the update window shows them: $work/notes.html)"
                read -r -p "Publish $tag with these notes? [y/N/e to edit] " answer
                case "$answer" in
                    [Yy]*) break ;;
                    [Ee]*) edit_notes ;;
                    *) die "stopped; nothing was published. The notes are in $notes_file" ;;
                esac
            done
        fi

        step "Publishing $tag"
        # The feed entries are for finish, not for people.
        for p in ${platforms//,/ }; do
            has_feed "$p" || continue
            ! grep -qxF "$(item_name "$p")" <<<"$list" || gh release delete-asset "$tag" "$(item_name "$p")" --repo "$repo" --yes
        done
        local notes_flags
        if $no_notes; then notes_flags=(--notes "Ony $version"); else notes_flags=(--notes-file "$(draft_notes_file)"); fi
        gh release edit "$tag" --repo "$repo" "${notes_flags[@]}" --draft=false --latest
        git fetch --quiet --tags origin || echo "note: the tag $tag could not be fetched here: git fetch --tags"
    else
        echo "$tag is published already; the feeds follow"
        if ! $no_notes; then
            fetch_notes
            notes_written "$notes_file" || die "the notes are not written: $notes_file, or --no-notes"
            notes_html > "$work/notes.html"
        fi
    fi

    step "Pushing the feeds to $feed_repo"
    local clone=$work/feeds
    rm -rf "$clone"
    # Over SSH, as this repository is pushed: the gh login may not be the one that can push.
    git clone --quiet --depth 1 "git@github.com:$feed_repo.git" "$clone"
    local changed=()
    for p in ${platforms//,/ }; do
        has_feed "$p" || continue
        file=$(feed_file "$p")
        if [ ! -s "$work/$(item_name "$p")" ]; then
            needs_feed "$p" && die "no $(item_name "$p") in $work: it was not downloaded before the draft was published"
            continue
        fi
        if [ -f "$clone/$file" ] && grep -q "<sparkle:version>$build</sparkle:version>" "$clone/$file"; then
            echo "  $file lists build $build already"
            continue
        fi
        [ "$p" != windows ] || [ ! -f "$clone/$file" ] || check_windows_numbers < "$clone/$file"
        local entry
        entry=$work/$(item_name "$p")
        if ! $no_notes; then
            item_with_notes "$entry" > "$work/with-notes-$(item_name "$p")" || die "$(item_name "$p") has no <enclosure> for the notes"
            entry=$work/with-notes-$(item_name "$p")
        fi
        add_item "$clone/$file" "$entry" "$p"
        xmllint --noout "$clone/$file"
        changed+=("$file")
    done
    if [ ${#changed[@]} -gt 0 ]; then
        git -C "$clone" add "${changed[@]}"
        git -C "$clone" commit -q -m "Ony $version (build $build)"
        git -C "$clone" push -q
    fi
    echo "Published: https://github.com/$repo/releases/tag/$tag${changed[*]:+; feeds ${changed[*]}}"
}

# Puts the entry $2 at the top of the feed $1, making the feed when it is not there.
add_item() {
    local feed=$1 entry=$2 title owner name pages
    if [ ! -f "$feed" ]; then
        owner=${feed_repo%%/*}
        name=${feed_repo#*/}
        pages="https://$(echo "$owner" | tr '[:upper:]' '[:lower:]').github.io/$name"
        [ "$3" = windows ] && title="Ony for Windows" || title="Ony"
        printf '%s\n' '<?xml version="1.0" encoding="utf-8"?>' \
            '<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">' \
            '  <channel>' "    <title>$title</title>" "    <link>$pages/$(basename "$feed")</link>" \
            '  </channel>' '</rss>' > "$feed"
    fi
    # Newest first: before the first <item>, or before </channel> when there is none.
    awk -v entry="$entry" '
        !done && (/^ *<item>/ || /^ *<\/channel>/) {
            while ((getline line < entry) > 0) print line
            done = 1
        }
        { print }' "$feed" > "$feed.new"
    mv "$feed.new" "$feed"
}

# --- abort ----------------------------------------------------------------------------------------

abort() {
    local state answer
    state=$(release_state)
    case "$state" in
        draft\ *) ;;
        published\ *) die "$tag is published: it is not deleted from here" ;;
        *) die "there is no draft $tag in $repo" ;;
    esac
    read -r -p "Delete the draft release $tag in $repo and everything uploaded to it? Type $tag to confirm: " answer
    [ "$answer" = "$tag" ] || die "not deleted"
    gh release delete "$tag" --repo "$repo" --yes
    local kept=
    if [ -f "$notes_file" ]; then
        kept="$root/target/release-all/release-notes-$tag.md"
        mv "$notes_file" "$kept"
    fi
    rm -rf "$work"
    echo "Deleted the draft $tag${kept:+; its notes are in $kept}"
}

case "$command" in
    start) start ;;
    build) build ;;
    status) status ;;
    finish) finish ;;
    abort) abort ;;
    notes) notes_command ;;
    -h|--help|help) usage ;;
    *) die "unknown command: $command (start, build, notes, status, finish, abort)" ;;
esac
