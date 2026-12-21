# KeePass fixtures

Written by KeePassXC 2.7.9's `keepassxc-cli`, so the tests read databases as KeePassXC writes
them. They hold nothing real: the master password of both is `ony-fixture`.

- `servers.kdbx`: `Box` (admin), `Servers/Web/web-01` (ops, `ssh://web-01.example.test`), and
  `Retired`, deleted into the recycle bin.
- `keyed.kdbx`: opened by the password and the key file `servers.keyx` together; `Keyed` (k,
  `rdp://keyed.example.test`).
