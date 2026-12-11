# The fixtures

mRemoteNG and mRemoteNXT `confCons.xml` files that `ony-core`'s tests read
(`crates/ony-core/tests/common/mod.rs`); the fuzzer in `mutation.rs` damages copies of them.

| File | What it covers |
|---|---|
| `seed-2.5-legacy.xml` | mRemoteNG 1.75's encryption (CBC, MD5) |
| `seed-2.6.xml`, `seed-2.8.xml` | the schemas' attribute orders, escaping, PluginData, a gateway |
| `seed-2.6-fullfile.xml` | a file encrypted as a whole |
| `compat-2.6-oddities.xml` | duplicate and missing Ids, `True`/`False`, U+FEFF |
| `compat-2.7-extras.xml`, `compat-2.9-extras.xml` | 1Password references, `NXTJumpConnectionId`, `OnySSH*` and unknown attributes |
| `compat-2.8-resolved.xml` | inheritance two levels deep for every attribute that inherits, jump chains (two hops, a cycle, a folder, a missing Id, itself), default ports of every protocol, a port that is not a number, host names with whitespace |
| `mrnxt-saved-demo-2.6.xml` | mRemoteNXT's demo file as mRemoteNXT saves it |
