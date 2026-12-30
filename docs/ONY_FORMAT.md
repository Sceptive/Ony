# The `.ony` file format

Revision 1. Normative. Written on 2026-12-11, and corrected against the implementation
on 2026-12-12.

`.ony` is Ony's own connection file: the same key/value tree as mRemoteNG's `confCons.xml`,
written as YAML. How Ony converts a `confCons.xml` to it, and why it never writes XML, is C8 in
the project plan, [ONY_DEVPLAN.md](ONY_DEVPLAN.md).

Ony reads `confCons.xml` and never writes it. Opening one converts it to `.ony` beside it and
leaves the original byte-for-byte unchanged.

## The document

A `.ony` file is a single YAML document whose root is a mapping.

```yaml
# Written by Ony. Comments and formatting are not preserved when Ony saves.
ony: 1
confVersion: 2.8
encryptionEngine: AES
blockCipherMode: GCM
kdfIterations: 1000
kdf: argon2id
kdfParameters: m=65536,t=3,p=1
keySalt: yMnKy8zNzs/Q0dLT1NXW1w==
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

### Header keys

| Key | Required | If absent | Meaning |
|---|---|---|---|
| `ony` | yes | refused | The format revision. `1` is this document; a greater number is read as `1`. |
| `confVersion` | no | empty | The confCons schema the tree follows: `2.5` to `2.9`. Governs attribute order on write and whether encryption is the legacy scheme (below `2.6`). An empty or unknown value is treated as `2.6` for ordering, and is **written back as it stands**, never filled in. |
| `encryptionEngine` | no | empty | `AES`, or `ChaCha20` with `blockCipherMode: Poly1305`. Carried as written. |
| `blockCipherMode` | no | empty | `GCM`, or `Poly1305`. Carried as written. |
| `kdfIterations` | no | `1000` | PBKDF2 iteration count, 1 to 50000 inclusive. A value outside that range is refused; the default matches the XML reader's. |
| `kdf` | no | `pbkdf2-sha1` | How keys come from the master password: `pbkdf2-sha1` (as mRemoteNG, per value, `kdfIterations` rounds) or `argon2id` (once per file, see Encryption). Anything else is refused by name. |
| `kdfParameters` | with `argon2id` | refused | `m=<KiB>,t=<passes>,p=<lanes>`: m from 8192 (8 MiB) to 1048576 (1 GiB), t 1 to 10, p 1 to 8. Outside those, refused. |
| `keySalt` | with `argon2id` | none | Base64 of 16 random bytes: the salt of the file key. A PBKDF2 file signed by Ony has one too. |
| `fullFileEncryption` | no | `false` | `true` or `false`, compared as lowercase. |
| `protected` | no | empty | The sealed marker that the master password opens. Empty means the file is unprotected, which Ony opens read-only. |
| `nodes` | unless `fullFileEncryption` | empty forest | A sequence of nodes. The tree is a forest: several top-level nodes are allowed. `[]` is an empty file. |
| `sealed` | when `fullFileEncryption` | — | The encrypted `nodes` sequence (see Encryption). |

Only `ony` is required, and it must come first in a file Ony writes. Every other header key may
be absent, and defaults exactly as the same attribute absent from a `confCons.xml` root does.
Two reasons: the same tree must read the same whichever format carries it, and a
`confCons.xml` with no `ConfVersion` has to be convertible -- if `confVersion` were required
here, Ony could not write a valid `.ony` for that file. An absent key is written back absent in
value: it does not gain one on the first save.

Header keys are lowerCamelCase, unlike the PascalCase of node attributes, so the reader and a
person can tell Ony's own container keys from the connection data. `nodes` and `sealed` are
mutually exclusive; both present is an error.

An **unknown top-level key is kept**, neither refused nor dropped. A newer Ony may add settings,
and a file it saved has to open in an older one, which keeps each such setting as its lines stood
(its own line and the indented ones under it) and writes it back after `protected` when it
saves. A reader does nothing with what it does not know, so a typo such as `kdfIteration:` leaves
the cost at its default rather than refusing the file. A file whose `ony` revision is greater
than the reader's is read as the reader's revision; a revision that is not a number is refused.
A newer Ony therefore adds settings rather than changing what existing ones mean.

`Name="Connections"` and `Export="false"`, which the XML root carries, are not written: the model
has nowhere to hold them and mRemoteNG does not act on them.

### Nodes

A node is a mapping with **exactly three legal keys**, all optional but at least `attributes`:

| Key | Meaning |
|---|---|
| `attributes` | A mapping of attribute name to value. Both are strings (see Scalars). |
| `children` | A sequence of nodes. Omitted when there are none; never written as `[]`. |
| `pluginData` | The text of the schema 2.8 `<PluginData>` child, carried so a save does not delete it. |

Any other key is an error. This is why attributes are nested rather than inline: a mistyped
`childern:` is then a named error with a line number, instead of an unknown attribute whose value
happens to be a sequence — which would make the whole subtree vanish on the next save.

Whether a node is a folder is decided **only** by its `Type` attribute being exactly `Container`,
case-sensitively, as `confCons.xml` decides it. `children` does not make a folder, and a node with
children is written with them whatever its `Type`.

Every attribute is kept, including ones Ony does not use and ones no schema knows. Attributes Ony
itself adds begin with `Ony` (`AGENTS.md`); that rule is about attribute names, not about the
header keys above.

### Attribute order

Attributes are written in the order of the `confVersion` schema's table, then the attributes no
schema knows, sorted. Order carries no meaning — the tree is a map — but a fixed order keeps a
saved file stable and its diffs readable.

Unlike the XML writer, `.ony` writes **every** attribute it holds, including `Inherit*` flags whose
value is not `true`. Dropping those is a confCons schema 2.7 compatibility rule with no purpose
here, and keeping them is what makes a `.ony` save read back as exactly the same document.

### Database connections

Ony adds five values of `Protocol`, spelled the way mRemoteNG spells its own: `SQLServer`,
`PostgreSQL`, `Oracle`, `SQLite` and `MySQL` (MySQL and MariaDB, which speak the same
protocol). They are text like every other protocol, so an Ony without
database support keeps them as they are, as it keeps any protocol it does not know. Ony never
writes `confCons.xml`, so mRemoteNG never sees them.

| Attribute | Meaning | Default |
|---|---|---|
| `OnyDbName` | SQL Server, PostgreSQL and MySQL: the database to start in; Oracle: the service name; SQLite: the file's path | none: the server's default |
| `OnyDbTls` | `require`, `prefer` or `off`; anything else reads as the default | `require`; `prefer` for Oracle, whose servers mostly listen without TLS |
| `OnyDbTrustCert` | `true`: accept a server certificate that does not verify | `false` |
| `OnyDbCertificate` | PostgreSQL with `OnyDbTrustCert`: the SHA-256, lower-case hex, of the certificate the server first showed; another is refused. Not inherited. Empty: the next one is remembered | none |
| `OnyDbReadOnly` | `true`: Ony asks before running anything that is not plainly a query, and the session refuses changes where the engine can | `false` |

Each has its `Inherit…` partner (`InheritOnyDbName` and so on), so a folder can set them for
everything in it. `Hostname`, `Port`, `Username` and `Password` are used as for any connection;
the default ports are 1433, 5432, 1521 and 3306, and a SQLite connection uses none of them.

### SMB file shares

`SMB` is one more value of `Protocol`: Windows shares, Samba and NAS boxes, opened in the file
manager. Releases before it keep the connection as text and show it as unsupported; saving
there keeps every attribute below (tested with v0.1.2-beta's code).

| Attribute | Meaning | Default |
|---|---|---|
| `OnySmbShare` | The share a pane starts in | none: the list of the server's shares |
| `OnySmbFolder` | A folder in that share to start in, `/` or `\` between its parts | the share's top |
| `OnySmbEncrypt` | `require`, `prefer` or `off`; anything else reads as the default | `require` |

Each has its `Inherit…` partner, so a folder of NAS connections can set them once.
`Hostname`, `Port` (445 by default), `Username`, `Domain` and `Password` are used as for RDP,
and a password manager fills `Username` and `Password` as for any connection.

### Terminal sound

| Attribute | Meaning | Default |
|---|---|---|
| `OnyTermSound` | `off`: the connection's terminal tabs make no sound effects and play no music. Anything else, or nothing, leaves it to Settings. | empty |

It has its `Inherit…` partner, so a folder can silence the connections under it. It can only
silence: a file cannot turn sound on for a computer whose Settings have it off. Releases before
it keep both attributes as they are and save them back unchanged (tested with v0.1.4-beta's
code).

### Passwords from a KeePass database

A connection can take its password from a KeePass database (`.kdbx`) instead of `Password`. It
names the manager and the entry in mRemoteNG's own pair of attributes, and the database in one
of Ony's:

| Attribute | Meaning |
|---|---|
| `ExternalCredentialProvider` | `KeePassXC` |
| `UserViaAPI` | `keepassxc://<uuid>/<title>`: the entry's uuid (32 hex digits, with or without dashes) and, for people reading the file only, its title. The uuid finds the entry, so renaming or moving it keeps the password. |
| `OnyKeePass` | The database: JSON `{"database": …, "keyFile": …, "password": …}`, sealed like `Password` and resealed with it. `database` and `keyFile` start with `~/` when they are in the home folder. |

`OnyKeePass` is on the connections that read from the database, or on a folder above them; the
nearest one counts. A file with none on its connections keeps it on its first top-level node.
It is an attribute rather than a header setting so that every Ony release keeps it, as it keeps
any attribute. A release that does not know it does not reseal it when the master password
changes, and Ony then asks for the database again.

A revision 2 file, which a test build of Ony wrote with the database in a `passwordManagers`
header setting, is read with the setting moved onto its connections like this, and saved as
revision 1.

### Passwords from 1Password

A connection can take its password, and its user name when it has none, from a 1Password item,
read through 1Password's command line tool `op` each time it opens. Nothing of 1Password's is
kept in the file.

| Attribute | Meaning |
|---|---|
| `ExternalCredentialProvider` | `OnePassword` |
| `UserViaAPI` | `op://<vault>/<item>[?account=<account>]`, as mRemoteNG writes and reads it: percent escapes, `+` for a space, and everything after the vault is the item. Ony writes 1Password's ids for the vault and the item, so renaming either keeps the password, and the account only when 1Password has several. A name works too. |
| `OnyEntryTitle` | What the item was called, and its vault, when it was chosen, for the editor to show. Never used to find the item. |

### Passwords from Bitwarden

A connection can take its password, and its user name when it has none, from a login item in
a Bitwarden vault, which Ony downloads and decrypts itself each time the connection opens.

| Attribute | Meaning |
|---|---|
| `ExternalCredentialProvider` | `Bitwarden` |
| `UserViaAPI` | `bitwarden://<item id>/<name>`: the item's id, which finds it, and for people reading the file only, its name. |
| `OnyBitwarden` | The account: JSON `{"server": …, "email": …, "clientId": …, "clientSecret": …, "password": …}`, sealed like `Password` and resealed with it. `server` is empty for bitwarden.com; `clientId` and `clientSecret` are the account's personal API key, `password` its master password. |

`OnyBitwarden` is kept, found and converted as `OnyKeePass` is: on the connections that read
from Bitwarden or a folder above them, else on the first top-level node.

### Passwords from Passbolt

A connection can take its password, and its user name when it has none, from a resource in
Passbolt, which Ony downloads and decrypts itself each time the connection opens.

| Attribute | Meaning |
|---|---|
| `ExternalCredentialProvider` | `Passbolt` |
| `UserViaAPI` | `passbolt://<resource id>/<name>`: the resource's id, which finds it, and for people reading the file only, its name. |
| `OnyPassbolt` | The account: JSON `{"server": …, "privateKey": …, "passphrase": …}`, sealed like `Password` and resealed with it. `privateKey` is the person's armored OpenPGP private key, still locked with `passphrase`. |

`OnyPassbolt` is kept, found and converted as `OnyKeePass` is: on the connections that read
from Passbolt or a folder above them, else on the first top-level node.

### Passwords from Proton Pass

A connection can take its password, and its user name when it has none, from a login item in
Proton Pass, which Ony asks Proton's command line tool, pass-cli, for each time the connection
opens. The file keeps nothing of the account: pass-cli keeps its own session.

| Attribute | Meaning |
|---|---|
| `ExternalCredentialProvider` | `ProtonPass` |
| `UserViaAPI` | `pass://<share id>/<item id>`: the item's vault (its share id) and the item's id, as pass-cli names them. |
| `OnyEntryTitle` | What the item was called, and its vault or folder, when it was chosen, for the editor to show. Never used to find the item. |

## Scalars

**Every value is a string.** The reader does not interpret types, so `Port: 22` reads as `"22"`
and `Expanded: true` reads as `"true"`, exactly as the same attributes read from XML. This is what
keeps the tree identical across the two formats, and it is why a plain, unquoted scalar is safe.

The writer emits a plain scalar when it reads back unchanged, and a double-quoted one otherwise.
A string is written plain only when all of the following hold:

- it is not empty;
- it holds no control character, tab, carriage return, line feed or U+FEFF;
- it does not begin with whitespace or with any of ``- ? : , [ ] { } # & * ! | > ' " % @ ` =``;
- it does not end with whitespace or `:`;
- it holds neither `": "` nor `" #"`;
- it is not `~`, `null`, `Null` or `NULL`.

Otherwise it is double-quoted, with `\\`, `\"`, `\t`, `\r`, `\n` and `\uXXXX` escapes. The same
rule applies to attribute **names**, because an imported name may hold characters that XML allows
and a plain YAML key does not.

Numbers and `true`/`false` are left plain: the reader never coerces them, and quoting every port
number would make the file unpleasant to read. The null-ish forms are quoted even though this
reader would not coerce them either, so that another YAML tool reading a `.ony` file cannot turn an
attribute into a null and appear to lose it.

## What the reader rejects

All of these are errors rather than something quietly repaired, because each one would otherwise
lose data without saying so:

- a duplicate mapping key — the later value does not win; an edit must not disappear;
- an anchor or an alias — they can give two nodes one `Id`, or expand without bound, and the writer
  cannot reproduce them, so a file using them would not survive a save;
- an explicit tag — `.ony` has no type system to tag;
- an attribute value that is not a scalar, or a node entry that is not a mapping;
- nesting deeper than 512.

Comments are read and **dropped**. Every file Ony writes says so on its first line.

## What the reader repairs

| Repair | Why |
|---|---|
| A duplicate `Id` is replaced with a fresh one, the first use keeping it, and the count is reported. | `Id` uniqueness is relied on throughout Ony. Copying a node by hand is the easiest way to break it. |
| A missing `Id` gets a fresh one; a missing `Name` shows as `(no name)`. | A hand-written file must open. |
| An `Inherit*` value of exactly `True` or `False` is lowercased. | These are read as `true` or not-`true`. `InheritUsername: True` read as off would cut a connection off from its folder's credentials. The domain is boolean, so nothing is lost. |

Each repair is idempotent: the repaired document saves, and reading that save repairs nothing.

Three things the XML reader does are deliberately **not** done here:

- **values are not whitespace-folded.** XML turns a tab or line break inside an attribute into a
  space; YAML carries them exactly, so a multi-line description typed into a `.ony` file survives.
- **U+FEFF is not stripped from values.** The XML reader strips it only because the XML writer
  discards it, so a value holding one would change on save. This writer keeps it, quoted.
- **`True`/`False` are not lowercased outside `Inherit*`.** A `Descr: True` is text the person
  wrote, and rewriting it would mean a saved file no longer matches what was read.

A byte-order mark at the very start of the file is skipped. Ony never writes one.

## Encryption

Two independent layers, both unchanged from `confCons.xml`.

**Stored passwords.** `Password`, `RDGatewayPassword`, `VNCProxyPassword` and
`RDGatewayAccessToken` hold base64 of `[salt 16][nonce][ciphertext][tag 16]`, each value with a
salt of its own. The cipher and the key depend on the header:

- **Cipher:** AES-256-GCM with a 16-byte nonce (`encryptionEngine: AES`, `blockCipherMode:
  GCM`, as mRemoteNG), or ChaCha20-Poly1305 with a 12-byte nonce (`ChaCha20`, `Poly1305`; see
  below).
- **Key:** with `kdf: pbkdf2-sha1` (or no `kdf`), PBKDF2-HMAC-SHA1(master password, the value's
  salt, `kdfIterations`), as mRemoteNG; with `kdf: argon2id`, derived from the file key (see
  Argon2id below), which is what new files use.

They are ordinary attribute values, so in a file mRemoteNG can read (AES-GCM, PBKDF2-SHA1) they
cross between the formats untouched, and nothing about them is specific to YAML. User names,
host names and everything else are plain text unless the whole file is encrypted (below).

**ChaCha20-Poly1305.** A `.ony` whose header says `encryptionEngine: ChaCha20` and
`blockCipherMode: Poly1305` seals the same values, the root `protected` and the `sealed` nodes
with ChaCha20-Poly1305 (RFC 8439) instead: base64 of `[salt 16][nonce 12][ciphertext][tag 16]`,
the key derived from the master password in the same way (PBKDF2-HMAC-SHA1, `kdfIterations`,
32 bytes, or from the file key with `kdf: argon2id`, below) and the salt again the associated
data. Any other pair of values means AES-GCM.
mRemoteNG does not read this scheme. Ony moves a file between the two with *Change
encryption…*, which seals every value again under the same master password.

**Whole-file encryption.** When `fullFileEncryption` is `true`, the `nodes` sequence is not
written. Ony sets it with *Change encryption…* (*The whole file*), and keeps it on a file
mRemoteNG saved with "Encrypt complete connection file". Instead `sealed` holds one single-line base64 scalar: the same encryption applied to the
serialised `nodes` text. Reading it decrypts and parses that text.

The plaintext inside a `.ony` `sealed` value is **YAML**, so it is not interchangeable with the
blob in a whole-file-encrypted `confCons.xml`, whose plaintext is XML. Converting between the
formats decrypts and re-encrypts.

**Argon2id.** With `kdf: argon2id`, the master password gives one 32-byte file key,
Argon2id(password, `keySalt`, `kdfParameters`), version 0x13. Each value's key is then
HMAC-SHA256(file key, `"ony secret v1"` ‖ the value's own salt), and the blobs are laid out as
above. New files use Argon2id at m=65536, t=3, p=1, with AES-GCM. mRemoteNG does not read these
files, and Ony does not write a `confCons.xml` from one. *Change encryption…* moves a file
between PBKDF2-SHA1 and Argon2id.

**Integrity.** The last line of a file Ony saved is `integrity: <base64>`, an HMAC-SHA256 of
every byte before that line, keyed with HMAC-SHA256(file key, `"ony integrity v1"`). For a
PBKDF2 file the file key is PBKDF2-HMAC-SHA1(password, `keySalt`, `kdfIterations`, 32 bytes). Its
`protected` marker then seals `ThisIsProtected;integrity=1`, so removing the line is noticed:
a file whose marker says it is signed and whose signature is missing or does not match, or
that has anything after the line, opens **read-only** and says it was changed outside Ony,
until it is accepted as it is (which signs it again). A file without the line and without that
marker (written by hand or by an older Ony) opens normally, and is signed when next saved.
Readers that only want the connections may ignore the line.

Ony never writes a file that would open with mRemoteNG's built-in password.

## Telling the formats apart

By content, never by file name, because files get renamed:

1. text that is only base64 and whitespace is a legacy whole-file-encrypted `confCons.xml`;
2. otherwise, if the first byte that is not a byte-order mark or whitespace is `<`, it is XML;
3. otherwise it is `.ony`.

A `.ony` file always begins with `ony:`, which holds a colon and so can never be read as base64,
and a sealed `.ony` still has its header in clear.
