# The fixtures

Files that `ony-core`'s tests read (`crates/ony-core/tests/common/mod.rs`); the fuzzers damage
copies of them.

## `confCons.xml`, the format Ony imports

`fixture_names()` walks these. Ony reads them and never writes over them.

| File | What it covers |
|---|---|
| `seed-2.5-legacy.xml` | mRemoteNG 1.75's encryption (CBC, MD5) |
| `seed-2.6.xml`, `seed-2.8.xml` | the schemas' attribute orders, escaping, PluginData, a gateway |
| `seed-2.6-fullfile.xml` | a file encrypted as a whole |
| `compat-2.6-oddities.xml` | duplicate and missing Ids, `True`/`False`, U+FEFF |
| `compat-2.7-extras.xml`, `compat-2.9-extras.xml` | 1Password references, `NXTJumpConnectionId`, `OnySSH*` and unknown attributes |
| `compat-2.8-resolved.xml` | inheritance two levels deep for every attribute that inherits, jump chains (two hops, a cycle, a folder, a missing Id, itself), default ports of every protocol, a port that is not a number, host names with whitespace |
| `mrnxt-saved-demo-2.6.xml` | mRemoteNXT's demo file as mRemoteNXT saves it |

## `.ony`, Ony's own format

`ony_fixture_names()` walks these. Their master password is `fixture password 1`.

| File | What it covers |
|---|---|
| `seed-2.6.ony` | hand-written, so the reader is held to YAML and not to the writer's habits: values with a colon, a hash, padding, a line break and a `~`, an empty string, quoted `"False"` on an inheritance flag, `pluginData`, a node with no attributes, an unknown protocol, and a connection that has a child of its own (which `confCons.xml` cannot carry) |
| `seed-2.8-fullfile.ony` | a file encrypted as a whole, written by Ony |
| `broken-node-key.ony` | a mistyped `children`, which the reader refuses rather than reading as an attribute and losing the subtree |
