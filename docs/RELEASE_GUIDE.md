# Releasing Ony on macOS, Linux and Windows

One release is built on three machines and published once, with
`scripts/release_all_workflow.sh`:

1. `start`, on one machine, takes the version, tags it and makes a **draft** release.
2. `build`, on the Mac, the Linux machine and the Windows computer, builds from that tag and
   uploads to the draft. Nobody sees the draft but the people who can write to the repository.
3. `finish`, on the Mac, checks what was uploaded, publishes the release, and only then adds it to
   the update feeds, so an installed copy is never offered a download that is not there yet.

Two repositories take part:

| | Production | Test |
|---|---|---|
| Releases (public: the updaters download without logging in) | [Sceptive/Ony](https://github.com/Sceptive/Ony) | [esurharun/ony-release-test](https://github.com/esurharun/ony-release-test) |
| Feeds, served by GitHub Pages | [Sceptive/Ony-releases](https://github.com/Sceptive/Ony-releases) | [esurharun/ony-feed-test](https://github.com/esurharun/ony-feed-test) |
| Feed addresses | `https://sceptive.github.io/Ony-releases/appcast.xml` and `appcast-windows.xml` | `https://esurharun.github.io/ony-feed-test/appcast.xml` and `appcast-windows.xml` |

`ONY_RELEASES_REPO` and `ONY_FEED_REPO` choose them; without them, it is production.

## Once per machine

What each platform needs to build and sign is in its own guide; follow its "Once per" section:
[macOS](MACOS_RELEASE.md#once-per-mac), [Linux](LINUX_RELEASE.md#once-per-machine),
[Windows](WINDOWS_RELEASE.md#once-per-computer). Then, on every machine:

- **git**, with a clone of the repository, and the **GitHub CLI** logged in to an account that
  can make releases in the releases repository: `gh auth login`. On Windows, the commands run in
  **Git Bash**, and `gh` has to be found there (`gh --version`).
- On the machine that runs `start` (the Mac): an **SSH key that can push** to the releases
  repository. `start` pushes the version commit and the tag.
- On the machine that runs `finish` (the Mac):
  - an **SSH key that can push** to the feed repository;
  - **xmllint**;
  - **OpenSSL 4** from Homebrew (`brew install openssl@4`). macOS's own LibreSSL cannot check
    Ed25519 signatures, and `finish` looks for Homebrew's `openssl@4`, or an OpenSSL 3 or newer
    on the `PATH`.

The Windows MSI is not Authenticode-signed for now: Windows warns when it is opened. It has an
update check and a feed entry only when the WinSparkle key is on the Windows computer
([WINDOWS_RELEASE.md](WINDOWS_RELEASE.md#once-per-computer)); without it, `finish` publishes the
MSI and says that no update is offered for Windows.

## The version

`start` asks for it and suggests one. Return takes the suggestion.

- **Raise the number itself, not only what follows the dash.** Windows Installer compares the
  three numbers only, so `0.1.0-dev.3` does not replace an installed `0.1.0-dev.2`, but
  `0.1.1-dev` does. The suggestion always does this.
- A version that is tagged or released already is refused, so a version is never reused, not
  even after `abort`.
- A version with a suffix (`-dev`, `-beta.1`) is published as an ordinary release, so that
  `releases/latest` finds it.

## A production release

1. **On the Mac**, bring `main` up to date, and check it. Every check on the commit that is
   released has to pass:

       git checkout main && git pull --ff-only
       cargo fmt --all --check
       cargo clippy -q --workspace --all-targets -- -D warnings
       cargo test -q --workspace

   The Linux and Windows machines run their own tests in step 3, before building
   ([LINUX_RELEASE.md](LINUX_RELEASE.md#each-release)).

2. **On the Mac, start:**

       scripts/release_all_workflow.sh start

   It asks for the version, lists what it will do, and asks `Go on?`. Then it:
   - opens the release notes in your editor, as git opens a commit message (`GIT_EDITOR`,
     `core.editor`, `VISUAL`, `EDITOR`, else `vi`). See [Release notes](#release-notes). Save and
     close it to go on; left as the template, start stops there, having changed nothing;
   - writes the version into `Cargo.toml` and `Cargo.lock`, and commits "Version X";
   - tags the commit `vX`;
   - pushes `main` and the tag to Sceptive/Ony;
   - makes the draft release `vX`, with the notes.

   It stops, changing nothing, if:
   - the working tree has changes;
   - Sceptive/Ony has commits on `main` that the Mac does not have;
   - the feed already lists this build;
   - for Windows, the version would not install over the last one.

   A release without one of the platforms is said with
   `--platforms macos,linux`, here and for `status` and `finish`.

3. **On each machine, build.** Any order, at the same time if you like:

       git fetch --tags origin && git checkout --detach vX
       scripts/release_all_workflow.sh build

   - **Mac:** builds, signs and notarizes the DMG, and uploads it, its SHA-256 and its feed entry.
   - **Linux:** run the tests first (`scripts/build.sh --test`). `build` then builds the packages
     in an Ubuntu 22.04 container, so they run on systems as old as that, and uploads them and
     their SHA-256 sums. The first time, making the container's image takes a while longer. For aarch64 as well, run it again with `--arch aarch64`
     ([LINUX_RELEASE.md](LINUX_RELEASE.md#aarch64-optional)).
   - **Windows, in Git Bash:** builds the MSI and uploads it, its SHA-256 and, with the
     WinSparkle key, its feed entry.

   `build` refuses a checkout that is not on the draft's commit, and a platform that is in the
   draft already (`--clobber` replaces it). If a build stopped after building but before
   uploading, `--skip-build` uploads what it left in `dist/`.

4. **Anywhere, see what the draft has:**

       scripts/release_all_workflow.sh status

5. **Try the draft.** On [the releases page](https://github.com/Sceptive/Ony/releases), download
   each package and try it: open a file, connect over SSH and over RDP. To change the notes:

       scripts/release_all_workflow.sh notes

   opens them in the editor again and copies them to the draft. Edit the notes file this way,
   not on GitHub: on the machine that has the file, finish takes the file.

6. **On the Mac, finish:**

       scripts/release_all_workflow.sh finish

   It checks that every platform is there and that each feed entry's EdDSA signature matches the
   uploaded file and the public key shipped in the app. It shows the notes and asks
   `Publish vX with these notes? [y/N/e to edit]`; `e` opens them in the editor once more. Then it
   publishes the release with the notes, marked latest, and pushes `appcast.xml`, and
   `appcast-windows.xml` when there is a Windows entry, to Sceptive/Ony-releases, each entry with
   the notes. If it stops after publishing, run it again: it goes on with the feeds.

7. **Afterwards:**
   - Put the Linux and Windows machines back on their branch: `git checkout main && git pull`.
   - Once GitHub Pages has the feed, which takes a minute or two, *Check for Updates…* in an
     installed copy offers the new version.

**If a build shows a fault in Ony** before `finish`:

1. `scripts/release_all_workflow.sh abort` deletes the draft. The tag stays. The notes are kept
   in `target/release-all/release-notes-vX.md`.
2. Fix the fault on `main`.
3. `start` again, with the next version. To keep the notes, copy them to that version's notes
   file, `target/release-all/v<next>/release-notes.md`, before it: start goes on with a file
   that is there.

## Release notes

The notes are a Markdown file, `target/release-all/vX/release-notes.md`, on the machine that ran
`start`. People see them in two places: on the release page, and in the update window of an
installed copy, on macOS (Sparkle) and on Windows (WinSparkle). Write them for the people who
use Ony, not as a list of commits.

- `start` makes the file. The commits since the last release are in a `<!-- -->` comment at its
  top to pick from. Comments are left out of the notes.
- `finish` turns the notes into HTML with GitHub's own Markdown rendering, so the update window
  shows them as the release page does, in light and dark mode. It puts that HTML into each feed
  entry as its `<description>`. Copies that are installed already show the notes at their next
  check: nothing in the app changes.
- `finish` does not publish while the notes are empty or the template is unchanged.
  `--no-notes` publishes without notes, on purpose.
- `finish` on another machine, without the file, takes the draft's notes into the file:
  `start` and `notes` keep the draft's notes the same as the file.

## A test release, on the test repositories

Everything is as in production, with two differences.

**The two settings go into every command, on every machine.** They choose the repositories, and
the Mac and Windows builds also write the feed address into the app. A test build without them
would check the production feed, and `start` or `finish` without them would make a production
release. Put them in every shell you use for the test, Git Bash on Windows included:

    export ONY_RELEASES_REPO=esurharun/ony-release-test
    export ONY_FEED_REPO=esurharun/ony-feed-test

**The test is made on a branch of its own**, `release-test`, so that the version commit `start`
makes stays out of `main` and never reaches Sceptive/Ony.

1. **On the Mac**, in a shell with the two settings, make the branch from what you want to test,
   and make the test repository's copy of it the same, whatever earlier tests left there:

       git checkout main && git pull --ff-only
       git checkout -B release-test
       git push --force git@github.com:esurharun/ony-release-test.git release-test

2. **On the Mac, start:**

       scripts/release_all_workflow.sh start

   It suggests the next version that is free in the test repository and in your clone, and
   pushes `release-test` and the tag to esurharun/ony-release-test, not to Sceptive/Ony.

3. **On each machine, build** from the test repository. Use a clone of it, kept for tests:

       git clone https://github.com/esurharun/ony-release-test.git ony-release-test   # the first time
       cd ony-release-test
       git fetch --tags origin && git checkout --detach vX
       scripts/release_all_workflow.sh build

   On the Mac, build in the clone you started from: `git checkout --detach vX` there.

4. **Status, try, finish**, as in production, with the two settings:

       scripts/release_all_workflow.sh status
       scripts/release_all_workflow.sh finish

   The release appears on
   [esurharun/ony-release-test](https://github.com/esurharun/ony-release-test/releases), and the
   feeds at `https://esurharun.github.io/ony-feed-test/`.

5. **To try an update**, install this test version, make a second test release with the next
   version, and use *Check for Updates…* in the installed copy: it reads the test feed. Uninstall
   the test copy afterwards: it keeps reading the test feed, not the production one.

6. **Clean up the Mac**:

       git checkout main && git branch -D release-test && git tag -d vX

   On the other machines, leave the test clone, or delete it. The test repositories can keep their
   releases. To delete one:

       gh release delete vX --repo esurharun/ony-release-test --cleanup-tag --yes

   A feed entry left in esurharun/ony-feed-test is harmless: no copy but a test one reads it.

## Upstream builds of every push

`scripts/upstream_build.sh` builds what is pushed to `main` and uploads it to a rolling
**prerelease**, for trying out each push before a release. Each machine runs one copy and builds
its own platform: the Mac macOS, the Linux machine Linux, the Windows computer Windows (in Git
Bash). Start it in a terminal (or tmux, or a Git Bash window) and leave it there:

```bash
scripts/upstream_build.sh v0.1.2-upstream
```

- **The tag** names the release and the version the builds carry: `v0.1.2-upstream` builds
  `0.1.2-upstream`. It must have something after the dash, so that it is never a release's tag.
- **Every 60 seconds** (`--interval`) it asks GitHub for `main`'s commit (`--branch` for another
  branch). When this machine has not built that commit for the tag, it checks it out in a clone
  of its own, `target/upstream/<tag>/src`, commits the tag's version there (never pushed), and
  builds with the same release script as a release: `release-macos.sh` (signed and notarized),
  `release-linux.sh` (`--arch` as for it) or `release_windows.ps1`, without `--publish`.
- **The upload** replaces this platform's files in the release, deletes those the build no longer
  makes, and writes the platform's line in the notes: which commit it was built from, and when.
  The release is made as a prerelease the first time, so the latest release stays the latest,
  and the tag follows the newest commit built. No update feed is changed: installed copies are
  never offered these builds.
- **A failed build** is logged and not tried again until `main` moves on, or the script is
  started again. Every build's output is in `target/upstream/<tag>/logs/<commit>.log`.
- `--once` looks once, builds if there is something new, and stops: for a single build, or for
  trying it out. One copy runs for a tag on a machine at a time; Ctrl-C stops it.
- A machine that is asleep or off builds nothing; when it is back, it builds the newest commit
  only.

Each machine needs what its release script needs ([Once per machine](#once-per-machine)), and
`gh` logged in with the right to upload to the repository: a fine-grained token with
**Contents: read and write** on [Sceptive/Ony](https://github.com/Sceptive/Ony) only is enough.
`--repo` (or `ONY_RELEASES_REPO`) uploads elsewhere, such as the test repository.

After an upload the script deletes what the build left in the clone, its `target` and `dist`
(about 2 GB on the Mac), so every build is made from scratch and takes as long as a release
build; the clone and the logs stay. `--keep-build` keeps them, for quicker builds at the cost of
the room. A failed build's files are kept, to look into. On the Mac, the build signs with your login keychain, so it works while you are logged
in; the first time, macOS may ask to let `codesign` use the key ("Always Allow").
