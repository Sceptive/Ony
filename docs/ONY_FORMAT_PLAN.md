# Ony's own file format: `.ony` (YAML)

Written on 2026-12-11 against `main` at 23ee2ed. The plan is
[ONY_DEVPLAN.md](ONY_DEVPLAN.md); this file is only about the new file format and is meant to be
folded into it, as `### C8` and a Phase 1 addendum, once the work is scheduled. The normative
description of the format itself is [ONY_FORMAT.md](ONY_FORMAT.md); this file is the plan for
building it.

## Context

Ony today reads and writes mRemoteNG's `confCons.xml`. Two of the three reasons for staying on
that format are already gone: **C2 (byte-identical writing) and C3 (mRemoteNXT and Ony on the
same file) were both dropped on 2026-12-11**, and `scripts/compat-check.sh` and the compat CI
job were deleted in `380fdd4`. What remains is XML's cost with none of its benefit: an attribute
order table per schema, `Inherit*` flags dropped on write, character-reference escaping so a
reparse returns tabs unchanged, and a file nobody can comfortably hand-edit or review in a diff.

This introduces Ony's own format: the **same key/value tree**, rendered as YAML, extension
`.ony`. An imported `confCons.xml` is **never written to** — Ony converts it to `.ony` on open and
leaves the original byte-for-byte intact, so the import is non-destructive and mRemoteNG keeps
working on its own file.

Intended outcome: Ony saves `.ony` and only `.ony`; existing users keep every connection and lose
nothing; the connection file becomes reviewable and hand-editable.

### Decisions taken (do not relitigate)

| | Decision |
|---|---|
| Save flow | **Convert silently on open.** Opening an `.xml` writes `<stem>.ony` beside it and works in that from then on. |
| XML writing | **None, ever.** `Document::save` can only emit `.ony`. `serializer::serialize` stays `pub` for `onyprobe`, tests and the fuzzer. No export command. |
| Node shape | **Attributes nested under `attributes:`**, with `children:`/`pluginData:` as siblings. |
| Default file | **`connections.ony`**, falling back to an existing `confCons.xml`. |
| Values | Every scalar is a `String` on read — no type coercion, no serde. `Port: 22` reads back as `"22"`. |
| Attribute order | The same per-schema order tables as the XML writer, unknown keys sorted after. |
| `Inherit*` | `.ony` writes **every** attribute present. The 2.7+ off-flag drop is an XML artefact. |
| Encryption | Per-attribute password blobs unchanged (they are ordinary attribute values). Whole-file encryption supported, encrypting the YAML body. |

## The format

```yaml
# Written by Ony. Comments and formatting are not preserved when Ony saves.
ony: 1
confVersion: 2.8
encryptionEngine: AES
blockCipherMode: GCM
kdfIterations: 1000
fullFileEncryption: false
protected: U2VhbGVkAAAA...
nodes:
  - attributes:
      Id: 0c1c5a5b-62b1-4b2e-8f6a-1d2b3c4d5e6f
      Name: Lab
      Type: Container
      Expanded: true
      Username: ""
      Descr: "Type: Container is what makes this a folder"
      InheritUsername: false
    pluginData: "<Plugin Name=\"x\" />"
    children:
      - attributes:
          Id: 7f2e9a10-0000-4000-8000-000000000001
          Name: web-01
          Type: Connection
          Hostname: 10.0.0.11
          Protocol: SSH2
          Port: 22
          Password: nZq1k8sVJ0...==
          OnySSHAuth: key
```

- `ony: 1` is first, is the format revision, and is the sniff token. At revision 1 an **unknown
  top-level key is a hard error**, so a typo'd `kdfIteration:` can never silently reset the KDF
  cost; `ony: 2` gets a distinct "written by a newer Ony" message.
- Header keys are lowerCamelCase, deliberately unlike mRemoteNG's PascalCase attribute names.
  The `Ony`-prefix rule in `AGENTS.md` governs node attributes added to the confCons schema, not
  the keys of Ony's own container format.
- `ConfCons`'s six stored fields map one-to-one. `repaired_duplicate_ids` is **not** written (it is
  a read-time count; writing it would break idempotence). `Name="Connections"` and
  `Export="false"` are XML root artefacts the model cannot hold and are not written.
- Whole-file encryption replaces `nodes` with `sealed:`, a single-line plain scalar holding the
  same `crypto::encrypt` base64. Both present is an error. **The plaintext is YAML, so a `.ony`
  blob is not interchangeable with a confCons blob** — state this in the spec.
- A node mapping has exactly three legal keys. `childern:` is a hard error with a line number,
  which is the whole reason for nesting attributes: with attributes inline, a misspelled
  structural key is an unknown attribute whose value is a sequence, and the subtree vanishes on
  the next save.
- `is_container` stays derived from `attributes["Type"] == "Container"`, byte-for-byte as
  `parser.rs:291` does. `children:` is not what makes a folder, and is emitted whenever the node
  has children **regardless of `Type`** — note `serializer.rs:556-570` writes ` />` for a
  non-container and so silently drops its children; `.ony` must not inherit that bug.
- `children: []` is never emitted; absent means none.
- **Detection is by content, never extension**: `legacy_file_blob` is `Some` → XML; else first
  non-BOM, non-space byte `<` → XML; else `.ony`. People rename files, and GPUI's picker has no
  extension filter.

## Code structure in `ony-core`

```
src/schema.rs          (moved out of serializer.rs) ORDER_26/27/28, order_29, Schema, schema(), ordered()
src/format.rs          (new) Format, detect/of_extension/extension, read(), writable_destination()
src/yaml.rs            (new) scalar quoting + escaping, with its unit tests
src/ony_parser.rs      (new) .ony -> ConfCons
src/ony_serializer.rs  (new) ConfCons -> .ony
src/document.rs        opened_as: Format; open() detects; save() emits .ony
```

Flat files mirroring the existing `parser.rs`/`serializer.rs` pair; the repo has no folder modules.

```rust
pub enum Format { Xml, Ony }
pub fn read(data: &[u8], password: &str) -> Result<ConfCons, ConfConsError>;
pub fn writable_destination(existing: Option<&[u8]>, new_text: &str) -> Result<(), Refusal>;

pub fn ony_parser::parse(data: &[u8], password: &str) -> Result<ConfCons, ConfConsError>;
pub fn ony_serializer::serialize(doc: &ConfCons, password: &str) -> Result<String, SerializeError>;
```

Signatures deliberately match `parser::parse`/`serializer::serialize` so `mutation.rs`'s `check()`
and `onyprobe` can be parameterised over a pair of function pointers rather than duplicated.

**`ConfConsError` is reused, not extended** — `Document::open` returns it and the app renders it
through `tf("Error.ParseFailed", …)`; a second enum means a second rendering path. The YAML reader
reports through `Malformed(String)` carrying granit's line/column. Amend its doc comment to say
the messages are per-format.

**`writable_destination` takes bytes, not a path**: `ony-core` stays filesystem-free, it is
unit-testable with no temp dirs, and it catches what a path check cannot — an XML confCons that
someone named `connections.ony`. The rule is symmetric: refuse any format change of an existing
file, in either direction. `existing == None` is allowed. The symmetry is what lets the guard land
as a provable no-op before the save-format flip.

### `Document`

`Document` gains `opened_as: Format` (provenance, never a save target), set from
`Format::detect(data)` in `open`. `save()` keeps its signature and both existing refusals, then
calls `ony_serializer::serialize`. **Nothing in `Document` can emit XML.** `SaveError` needs no new
variant and `ReadOnlyReason` is untouched — an imported document stays fully editable, because
"never overwrite the XML" is a destination rule, not a read-only state.

### Shared ordering

Move the order tables and `Schema` to `schema.rs` and extract from `serializer.rs:575-594`:

```rust
pub(crate) fn ordered<'a>(all: &'a BTreeMap<String, String>, schema: &Schema,
                          drop_off_inheritance: bool) -> Vec<(&'a str, &'a str)>;
```

`attribute_string` becomes a map/join over `ordered(all, schema, !schema.writes_off_inheritance)`;
the `.ony` writer calls `ordered(all, schema, false)`. Making the drop a **caller** argument is how
the `.ony` writer keeps `InheritOnySSH*="false"` while XML still drops it. `pub(crate)` suffices,
so the refactor changes no public API and must be byte-identical for existing tests.

### Read-time repairs, one by one

| Repair (XML) | In `.ony`? | Why |
|---|---|---|
| Whitespace folding, tab/newline → space (`parser.rs:343`) | **No** | Not a repair — XML attribute normalisation leaking into the model. YAML carries `\t\r\n` exactly; folding would destroy a multi-line `Descr` typed into a `.ony` file. |
| U+FEFF stripped from every value (`parser.rs:374`) | **No** | It exists *because the XML writer drops U+FEFF*, so an unstripped value would change on save. The `.ony` writer keeps it (quoted, as `﻿`), so the premise is gone and stripping would be the lossy act. A BOM at the start of the document is still stripped; the writer never emits one. |
| `"True"`/`"False"` → lowercase (`parser.rs:277`) | **Only for `Inherit*` keys** | Blanket lowercasing would rewrite user data (`Descr: True`). But `InheritUsername: True` read as off cuts a connection off from its folder's credentials, and `Inherit*` is strictly boolean, so normalising it is lossless and idempotent. |
| Duplicate `Id` repair (`parser.rs:284`) | **Yes, identical** | Id uniqueness is a model invariant (`find_by_id`, session restore by Id, `Workspace.nodes`). Copy-pasting a node is the likeliest hand-edit, so this matters *more* here. |
| Missing `Id` → `new_id()`, missing `Name` → `"(no name)"` | **Yes, identical** | A hand-written `.ony` must open. |
| `KdfIterations` range via `parser::kdf_iteration_count` | **Yes, mandatory** | Bounds the PBKDF2 cost; skipping it hands the UI a hang. Reuse the function verbatim. |
| `Type == "Container"` exact compare | **Yes, identical** | Keeps `is_container` the same fact in both formats. |

YAML strictness, all `Malformed`: duplicate mapping keys (never last-wins — an edit would silently
vanish); anchors and aliases (can duplicate a node and its `Id`, or expand unboundedly, and the
writer cannot reproduce them); explicit tags; non-scalar attribute values; non-mapping node
entries. Comments are accepted and dropped, with a banner comment in every written file saying so.
**Explicit stacks with a depth cap of 512 in both reader and writer** — the fuzzer will feed deep
nesting, and `serializer::write_node` is already recursive; do not add a second instance.

### The writer's scalar rule

`yaml.rs` holds `fn scalar(s: &str) -> Cow<'_, str>`, a conservative allowlist. Plain is used iff
the string is non-empty; contains no control char, `\t`, `\r`, `\n` or U+FEFF; does not begin with
whitespace or any of ``- ? : , [ ] { } # & * ! | > ' " % @ ` =``; does not end with whitespace or
`:`; contains neither `": "` nor `" #"`; and is not `~`, `null`, `Null` or `NULL`. Otherwise a
double-quoted scalar with `\\ \" \t \r \n \uXXXX` escapes.

Numbers and `true`/`false` stay plain — the reader never coerces, so they round-trip as strings,
and quoting every port would make the file unpleasant. Null-ish forms **are** quoted even though
our reader would not coerce them, so a third-party tool (`yq`) reading a `.ony` file cannot turn
`~` into a null. **The same function applies to keys**: XML names may contain `:`, so a weird
imported key must not be able to produce a broken line.

## Conversion on open, and the one choke point

`startup::open(path)` detects the format. For an `.xml`, the destination is retargeted to
`<stem>.ony` in the same folder, and `Workspace::after_open` (`workspace.rs:374`) converts. The
existing machinery does nearly all of it — `after_rekey` already does
`set_master_password` → `dirty = true` → `save_now`.

Three guards, each of which stops the conversion rather than destroying anything:

1. **A read-only (`mR3m`) document cannot be written at all.** `Document::save` refuses, as today.
   `after_open` already shows the protect dialog for these; if the person protects the file, the
   existing `after_rekey` → `save_now` writes the `.ony` and the conversion falls out for free. If
   they keep it read-only, **nothing is written** and the document stays read-only — correct, since
   nothing was going to be written anyway. Most mRemoteNG files are in this state, so this is the
   common path, not an edge case.
2. **An existing `<stem>.ony` is never clobbered.** Collision → no silent write; `dialogs::ask`
   offers "Open <stem>.ony instead" or "Save as…".
3. **An unwritable folder** reports through the existing error bar and leaves the document open
   with the XML still as its path; Save As is the escape hatch.

### The choke point

`ony-platform` does **not** depend on `ony-core`, so the decision cannot live in
`ony_platform::files::save` without a new layering edge. Add
`crates/ony-app/src/save.rs`:

```rust
/// The only place in Ony that writes a connection file.
pub fn write_document(path: &Path, text: &str, keep: usize) -> Result<(), String>
```

It reads at most 1 KiB of the destination through a new `ony_platform::files::head(path, n)`, calls
`ony_core::format::writable_destination`, then `files::save` (or `paths::write_new_private_file`
when the destination is absent). Both existing writers — `workspace.rs:445` and `startup.rs:131` —
route through it. Enforce it with `crates/ony-app/tests/writes.rs`, asserting `files::save` appears
in exactly one file under `crates/ony-app/src`; there is precedent for source-scanning tests
(`crates/ony-app/tests/strings.rs`), it is ten lines, and it is the only thing that keeps "one
choke point" true next year.

### Save As (the fallback, not the main path)

Needed for guards 2 and 3 and generally useful. New `SaveAs` action, `sk("cmd-shift-s",
"ctrl-shift-alt-s")`, menu item after `Menu.Save`. Suggested name `<stem>.ony`; a pure
`fn ony_destination(chosen: &Path) -> PathBuf` appends `.ony` unless already present, unit-tested
outside GPUI since GUI suites are not run in CI. If `writable_destination` refuses, show a dialog
and loop back to the prompt instead of writing.

### Path change: keychain and preferences

The crucial point: **the XML file survives and remains a valid, openable document with its own
master password**, so its keychain entry is not orphaned.

- `secrets::set_master_password(&new_path, …)` **adds** the entry for the `.ony` path.
  **Leave the old entry alone** — deleting it would lock the file the user kept. (There is no
  `forget_master_password` today, only `forget_key_passphrase`.)
- Write the keychain entry **before** the file and do not roll it back on failure, mirroring
  `startup::create_with`'s comment: a file whose password went nowhere is locked for good.
- `openSessions:<path>` (`prefs.rs:279`) **moves** — add `Prefs::move_saved_sessions(old, new)`,
  rewriting the stored `file` field too, since `saved_sessions` validates it.
- `openDocuments` and `lastOpenedFile` are updated to the new path, or the next launch reopens the
  `.xml` and runs the whole dance again.
- Keychain writes can fail (`Denied` on macOS, `Off` by preference). Surface it as
  `startup::Created.kept` already does, not silently.

### After a successful conversion

No persistent "imported" state remains, so no banner is needed — but say what happened once, in a
dismissible strip modelled on `master.rs::render_shown_password`: "Converted to connections.ony.
confCons.xml was left unchanged." The error bar stays reserved for real failures. The autosave tick
(`workspace.rs:294`) skips when the destination is not writable, setting no error — only reachable
in the guard cases, where the strip or the protect dialog already explains the state.

New `resources/en.lproj/Ony.strings` keys (all required, or `tests/strings.rs` fails):
`Ony.Menu.SaveAs`, `Ony.SaveAs.Prompt`, `Ony.SaveAs.Refused.Title`, `Ony.SaveAs.Refused.Body`,
`Ony.Import.Converted`, `Ony.Import.Collision.Title`, `Ony.Import.Collision.Body`,
`Ony.Import.OpenExisting`. Only `en.lproj` has `Ony.strings`; the rest fall back, as now.

## Everything else that must move

- **`ony-platform/src/files.rs`** — `back_up` hardcodes `.xml` (`:48`) and `is_backup_name` requires
  it (`:71`). Make both extension-aware: `{stem}-{stamp}.{ext}` from `path.extension()`, and
  `is_backup_name(name, base, ext)` / `prune(dir, base, ext, keep)`. `.xml` behaviour unchanged.
  Add `head()`. **Must land before the save-format flip**, or Ony writes YAML into files named
  `connections-…​.xml`, and a suffix mismatch would stop pruning so backups grow without limit.
  Update the strict tests in `ony-platform/tests/files.rs`.
- **`ony-platform/src/paths.rs:18`** — split into `CONNECTIONS_FILE = "connections.ony"` and
  `LEGACY_CONNECTIONS_FILE = "confCons.xml"`; add `legacy_connections_file()`.
- **`startup::open_default`** — `connections.ony` if it exists → else `confCons.xml` if it exists
  (converted on open) → else create `connections.ony`. This is what keeps existing installs working.
- **`app.rs:390`** — the `"confCons.xml"` suggested name becomes `paths::CONNECTIONS_FILE`, run
  through the same `ony_destination` coercion.
- **`ony-core/tests/common/mod.rs:25`** — do **not** loosen `fixture_names()`'s `.xml` filter;
  `legacy_encryption.rs` and `malformed_files.rs` iterate it and assume XML. Add a sibling
  `ony_fixtures()`.
- **`onyprobe/src/main.rs`** — use `format::read`, print the detected format in the banner, change
  the usage line from `<confCons.xml>` to `<file>`. ~10 lines of a 90-line read-only tool.
- **Packaging** — macOS `Info.plist.in`: a second `CFBundleDocumentTypes` dict for `ony` at
  `LSHandlerRank` `Owner` (the `xml` dict stays `Alternate`), plus a
  `UTExportedTypeDeclarations` entry for `app.ony.connections` conforming to `public.plain-text`.
  Linux: new `packaging/linux/app.ony.Ony.mime.xml` declaring
  `application/vnd.ony.connections+yaml` with `<glob pattern="*.ony"/>` and a magic match on
  `ony: `, installed from `scripts/package-linux.sh` and the Flatpak manifest; then change
  `app.ony.Ony.desktop:10` from `MimeType=application/xml;` — which claims every XML file on the
  machine and is already logged as defect 3.4 in `LINUX_SUPPORT.md:150`. Windows
  `main.wxs`: a `ProgId`/`Extension`/`Verb` trio for `.ony`, leaving `.xml` unassociated.
- **Docs** — new normative `docs/ONY_FORMAT.md`; in `ONY_DEVPLAN.md` a new
  `### C8. Ony never writes confCons.xml`, amendments to C1/C4/C5 and `## Status`; `README.md`
  (it still says Ony writes confCons byte-for-byte, already stale); `LINUX_SUPPORT.md` 3.4.

## Tests

- **`ony-core/tests/ony_format.rs`** — an `assert_same_document(a, b)` helper comparing the
  **model** (header fields, forest shape in order, and per node `id`, `is_container`, the whole
  attribute map, `plugin_data`). Comparing the model rather than the text is what catches the class
  of bug `mutation.rs`'s `plain_text` is blind to: two serialisations that both drop the same
  children compare equal. Then: every `.xml` fixture → `.ony` → back → same document (import
  fidelity); write twice → byte-identical; `.ony` → `.ony` is identity.
- **Scalar property test** — a hostile table (`""`, `" "`, `"\t"`, `"a "`, `"a:"`, `"a: b"`,
  `"a #b"`, `"- a"`, `"#c"`, `"*r"`, `"&a"`, `"!t"`, `"%y"`, `"@x"`, `` "`x`" ``, `"..."`, `"---"`,
  `"~"`, `"null"`, `"true"`, `"True"`, `"yes"`, `"0x10"`, `"1e9"`, `"\u{FEFF}"`, `"\r\n"`, 100 KiB,
  emoji) plus a generated corpus, each as both an attribute **value** and an attribute **key**,
  round-tripping to the identical `String`; and no emitted plain scalar is null-ish.
- **Error cases** — `ony: 2`; unknown header key; `childern:`; duplicate mapping key; alias; tagged
  scalar; `kdfIterations: 50001` → `KdfIterationsOutOfRange`; `nodes` and `sealed` together; depth
  10 000 → `Malformed`, not a stack overflow.
- **Repairs** — duplicate `Id` counted; missing `Id`/`Name` defaulted; `InheritUsername: True`
  normalised while `Descr: True` is not.
- **Whole-file encryption** — seal → `sealed` present and `nodes` absent → reopen with the password
  → same document; wrong password → `PasswordRequired(Sealed{..})`.
- **`ony-core/tests/mutation_ony.rs`** — a **sibling**, not an extension of `mutation.rs`: that file
  runs from a fixed seed through a fixed operator table, and adding to it silently changes every
  input it has ever tried and invalidates the regression history. Two legs: mutate `.xml` fixtures
  and check the `.ony` round trip of anything that parses; and mutate `.ony` text directly (bit
  flips, truncation, indentation damage, injected `&a`/`*a`/tabs/U+FEFF). Move `SplitMix64` into
  `common/mod.rs` so both share it.
- **New fixtures** — `seed-2.6.ony` (odd scalars, a non-container with a child, `PluginData`, an
  empty-string attribute, an `Ony*` attribute), `seed-2.8-fullfile.ony`, `broken-duplicate-id.ony`;
  documented in `tests/fixtures/README.md`. Every `.xml` fixture stays as the import corpus.
- **`writable_destination` truth table** — XML + YAML refused; XML + XML allowed (so the guard PR is
  provably inert); YAML + YAML allowed; YAML + XML refused; `None` + anything allowed; a legacy
  base64 confCons treated as XML and refused.
- **`document_policy.rs`** — `save()` output is `.ony`; `opened_as()` reports the source; the
  read-only and built-in-password refusals still fire before any serialisation.
- **App** — `writes.rs` choke-point scan; unit tests for the pure `ony_destination` and
  suggested-name functions. GUI suites are not run in CI, which is exactly why the Save As and
  conversion logic must be pure functions with the GPUI call reduced to "prompt, then call them".

## PR sequence

One logical change each, every intermediate state shippable. `scripts/build.sh --test` gates all.

| # | Branch | Touches |
|---|---|---|
| 0 | `docs/ony-format-spec` | `docs/ONY_FORMAT.md` — argue the shape before any code exists |
| 1 | `deps/ony-core-granit-parser` | `ony-core/Cargo.toml`, `Cargo.lock` |
| 2 | `fix/core-schema-module` | `schema.rs` (moved), `serializer.rs`, `lib.rs`, `common/mod.rs` — byte-identical output |
| 3 | `feat/core-ony-format` | `format.rs`, `yaml.rs`, `ony_parser.rs`, `ony_serializer.rs`, `tests/ony_format.rs`, fixtures — inert, nothing calls it |
| 4 | `test/core-ony-format-fuzz` | `tests/mutation_ony.rs` |
| 5 | `fix/platform-backup-extension` | `files.rs` (`back_up`, `is_backup_name`, `prune`, `head`), its tests |
| 6 | `feat/app-write-choke-point` | `save.rs` (new), `workspace.rs:445`, `startup.rs:131`, `tests/writes.rs` — provably inert today |
| 7 | `feat/ony-is-the-save-format` | `document.rs` (`opened_as`, `save()`); app: `SaveAs`, conversion in `after_open`, collision dialog, retarget, `prefs.rs`, `startup.rs`, `paths.rs`, `Ony.strings` |
| 8 | `feat/onyprobe-ony-format` | `onyprobe/src/main.rs` |
| 9 | `feat/packaging-ony-file-type` | macOS plist, Linux mime + desktop + Flatpak, Windows wxs, `package-linux.sh` |
| 10 | `docs/ony-format-status` | `ONY_DEVPLAN.md` (C8, C1, C4, C5, Status), `README.md`, `LINUX_SUPPORT.md` |

**PR 1 can stand alone**: there is no `unused_crate_dependencies` lint in the workspace (checked —
no `[lints]` anywhere, no inner attributes in `lib.rs`), so declaring the dependency before its
first consumer stays green. The lock diff adds **no new package and no new version**: `granit-parser`
1.3.0 and its only dependencies, `arraydeque` and `smallvec`, are already in `Cargo.lock` via
`rust-i18n-support → serde-saphyr`. Licence `MIT OR Apache-2.0`, compatible with GPL-2.0-or-later;
pure Rust, no `unsafe-libyaml`; it runs the official yaml-test-suite. Its `Event::Scalar(Cow<str>,
ScalarStyle, …)` hands over the post-escape string **plus its source style**, which is exactly what
a string-faithful reader needs — no serde, no type coercion. It is a parser only, so the writer is
hand-rolled, which we want anyway for exact control of quoting.

**Why PR 7 is one PR.** The flip must be atomic. If `save()` emitted `.ony` before the conversion
existed, XML users could not save; if the conversion landed first, it would write XML into a `.ony`
file (PR 6's guard only protects *existing* files). PRs 2, 3, 5 and 6 exist precisely to shrink
PR 7 to the flip itself. After PRs 0–6 Ony behaves exactly as today.

## Risks

Ordered by what they would cost a user:

1. **YAML written over `confCons.xml`.** Three independent defences: `Document::save` cannot emit
   XML at all (absent capability, not a policy to forget); `writable_destination` refuses any
   format change, judged from the destination's actual bytes rather than its name; and the CI scan
   keeping `files::save` reachable from one function. The guard lands before the flip.
2. **Backups named `.xml` holding YAML** — PR 5 before PR 7, or a user restoring "the last good XML
   backup" gets YAML, and a suffix mismatch silently stops pruning.
3. **A misspelled structural key swallowing a subtree** — why attributes are nested and unknown
   keys are rejected.
4. **Duplicate mapping keys with last-wins** — rejected instead; last-wins would make a hand edit
   vanish silently.
5. **Anchors/aliases** duplicating a node and its `Id`, or expanding unboundedly — rejected.
6. **A scalar that does not round-trip** (trailing space, leading `#`, U+FEFF, CRLF) — the property
   test over the hostile table plus the fuzzer.
7. **Comments and formatting lost on save** — unavoidable (parser only, no round-trip emitter).
   Announced by the banner comment in every written file and in the spec.
8. **Keychain**: never delete the old entry; write the new one before the file.
9. **Prefs pointing at the old path**, reopening the `.xml` next launch — migrated with the retarget.
10. **Stack overflow on deep input** — explicit stacks and a depth cap in the new code, fuzzed.
11. **Conversion-on-open writes a file the user did not ask for.** Accepted deliberately; bounded by
    the three guards, and nothing is written at all for the common read-only `mR3m` case until the
    person chooses to protect the file.

## Verification

- `scripts/build.sh --test` on this machine for every PR — fmt, clippy `-D warnings`, full suite
  (currently 219 tests). `cargo build --locked` after PR 1.
- The fuzzers at their fixed seeds, plus a long `ONY_FUZZ_SEED=random ONY_FUZZ_ROUNDS=…` run in
  `--release` (PBKDF2 makes them slow unoptimised).
- `onyprobe` against every `.xml` and `.ony` fixture, comparing node/folder/connection counts and
  the protocol histogram across formats.
- Manual end-to-end, the case that matters: copy a real `confCons.xml` aside, open it in Ony,
  confirm `confCons.ony` appears and `confCons.xml` is **byte-identical to the copy**
  (`cmp`), edit a connection, save, reopen, confirm the change persisted and the XML is still
  untouched. Then the `mR3m` path: open a built-in-password file, keep it read-only, confirm **no**
  `.ony` is written; protect it, confirm the `.ony` appears and the XML is unchanged.
- Collision: put a `confCons.ony` beside a `confCons.xml`, open the XML, confirm the existing
  `.ony` is not overwritten and the dialog appears.
- `desktop-file-validate` and `appstreamcli validate` plus a package build for PR 9.
- GUI suites under `tests/gui/` are run locally per `AGENTS.md`, not in CI.
