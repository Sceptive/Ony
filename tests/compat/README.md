# Compatibility with mRemoteNXT

`scripts/compat-check.sh <mrngprobe>` (or `scripts/build.sh --compat <mrngprobe>`) runs
every file in `tests/fixtures` through Ony's `onyprobe` and mRemoteNXT's `mrngprobe`, built
with `swift build --product mrngprobe` in a checkout of mRemoteNXT that has
`--dump-resolved` (branch `test/probe-resolved-dump`). CI does this on macOS from a pinned
commit.

| Check | Plan item | How |
|---|---|---|
| Both apps save a file they opened byte for byte the same | C2 | `onyprobe in out` and `mrngprobe in out`, `cmp` |
| Each app saves the other's save unchanged | C2, C3 | each probe on the other's output |
| A file encrypted as a whole: same content | C1 | `--plain` saves compared |
| Every node resolves to the same values (inheritance, default ports, trimmed host names, jump chains, gateway, secrets by SHA-256) | C4 | `--dump-resolved` from both, `cmp` |
| Ony protects the file with its own password; mRemoteNXT, given it, resolves the same | C3, C7 | `onyprobe --protect` with `ONY_NEW_PASSWORD`, then `MRNG_PASSWORD` |
| Protecting keeps every secret's plain text | C7 | dumps before and after, by hash |
| After mRemoteNXT saves Ony's protected file, Ony sees it unchanged, `Ony*` attributes included | C3 | Ony's dump before and after |

Nodes without an Id, or with a duplicate, get a fresh random Id in both apps; when the
reference reports such a repair the Ids are masked in the comparison, and only then.

## The fixtures

| File | What it covers |
|---|---|
| `seed-2.5-legacy.xml` | mRemoteNG 1.75's encryption (CBC, MD5) |
| `seed-2.6.xml`, `seed-2.8.xml` | the schemas' attribute orders, escaping, PluginData, a gateway |
| `seed-2.6-fullfile.xml` | a file encrypted as a whole |
| `compat-2.6-oddities.xml` | duplicate and missing Ids, `True`/`False`, U+FEFF |
| `compat-2.7-extras.xml`, `compat-2.9-extras.xml` | 1Password references, `NXTJumpConnectionId`, `OnySSH*` and unknown attributes |
| `compat-2.8-resolved.xml` | inheritance two levels deep for every attribute that inherits, jump chains (two hops, a cycle, a folder, a missing Id, itself), default ports of every protocol, a port that is not a number, host names with whitespace |
| `mrnxt-saved-demo-2.6.xml` | mRemoteNXT's demo file as mRemoteNXT saves it |
