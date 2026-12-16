# AGENTS.md

Context for AI coding agents working on Ony. The plan is
[docs/ONY_DEVPLAN.md](docs/ONY_DEVPLAN.md); where this file and the plan disagree, the plan wins.

## Rules

- Every source file starts with `// SPDX-License-Identifier: GPL-2.0-or-later`. A file ported
  from mRemoteNXT names the Swift file and keeps its copyright line.
- Build with `scripts/build.sh`, on the machine the build is for: no containers or VMs.
  The one exception is a Linux release for an architecture its machine is not, built in a
  container under QEMU (`scripts/release-linux.sh`).
  `scripts/build.sh --test` (format check, clippy, tests) passes before a change is proposed;
  `--test-servers` also runs the tests that need a database, SFTP or VNC server, against
  throwaway Docker containers (the only other use of containers). New build steps (the GPUI app,
  packaging) go into that script. There is no CI: builds, checks and releases are made
  locally, and the results pushed.
- Library versions are pinned exactly in the root `Cargo.toml` (`[workspace.dependencies]`) and
  `Cargo.lock`, Rust in `rust-toolchain.toml`, system prerequisites in `build/deps.env`. GPUI is
  before 1.0 and breaks its API between releases: a version change is a `deps/…` pull request.
- Each phase adds tests for what it adds: unit, integration, and an OculiX GUI suite under
  `tests/gui/` (run locally on macOS, Linux X11 and Windows, not in CI).
- Branch names `fix/…`, `feat/…`, `docs/…`, `test/…`, `ci/…`, `deps/…`; one change per pull request.

## Things that take time to find out

- **Saving is Ony's own.** The serializer started as a line-for-line port of mRemoteNXT's
  `ConfConsSerializer.swift` (attribute order rebuilt from per-schema lists, unknown
  attributes after them sorted, `Inherit*` flags that are not "true" dropped from 2.7 on).
  Since 2026-12-11 Ony does not promise that mRemoteNXT opens what Ony saves, and nothing
  compares Ony with mRemoteNXT. Ony's own tests still need a save to read back the same.
- **Parsing follows libxml2**, which is what mRemoteNXT's XMLParser uses. In attributes, raw tab
  and line break become spaces while `&#x9;`/`&#xA;` stay. Characters XML does not allow are
  errors, raw or as references. U+FEFF is dropped on read because a save drops it; otherwise
  the lowercasing of `True`/`False` and the duplicate-Id repair would differ after a save (the
  fuzz test found both).
- **Never `mR3m`.** The app writes only through `Document::save`, which refuses a read-only file
  and anything that opens with the built-in password; `serializer::serialize` refuses to encrypt
  a whole file with it. The raw serializer is for `onyprobe` and tests.
- **Attribute names.** New attributes Ony adds start with `Ony`. `NXTJumpConnectionId` is
  mRemoteNXT's and stays as it is, because existing files carry it.
- **The fuzz test is slow unoptimized**, because of PBKDF2. Dependencies are built with
  `opt-level = 3` even in dev builds (root `Cargo.toml`); use `--release` for long runs.
- **The interface is GPUI, the terminal `alacritty_terminal`, the web view `wry`.** Zed's
  `terminal_view` shows how to draw `alacritty_terminal` with GPUI, but it is GPL-3.0-or-later:
  read it, do not copy from it, so Ony's own files stay GPL-2.0-or-later.
