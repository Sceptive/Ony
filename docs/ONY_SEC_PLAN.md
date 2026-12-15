# Ony security plan

**Status (2026-12-14): S1 to S7 are done** (`60bb567`), and the encryption, the signature and
the Security page are in the README. What is left:

- **S4's Keychain access-control list.** It waited for a signed build with a team; Ony now has
  one (Developer ID, team GBWF586RFG), so the data protection Keychain is possible.
- **S3 off macOS:** no screen-lock detection on Linux or Windows; only idle time and sleep lock
  a file there.
- **S4 off macOS:** Touch ID is macOS only; Windows Hello is not planned yet.
- **S6 for SQL Server and Oracle:** their drivers do not expose the server's certificate, so
  only PostgreSQL remembers it.

Seven changes that make a stolen file, an unattended Mac and a hostile network cost an attacker
more. Each one says what is wrong today, what changes, how it is checked, and what it does not
cover. They are listed in the order they are built; the numbers are used in commit subjects.

What already holds and is not touched here: the master-password rules (no built-in password, a
random one by default, at least 40 bits for a chosen one), RDP certificate trust (system trust,
then a remembered certificate, then the person), database TLS that checks the certificate unless
told not to, backups before every save, private file modes for new files and ssh's helper files,
and the secret store being a choice.

## S1. Argon2id for `.ony` files

**Today.** Every key comes from PBKDF2-HMAC-SHA1 with 1,000 rounds, per stored value, because
that is what mRemoteNG does. A chosen password of 40 bits falls to one GPU in about a day.

**Change.** A `.ony` can say how its key is made:

```yaml
kdf: argon2id
kdfParameters: m=65536,t=3,p=1
keySalt: <base64 of 16 random bytes>
```

- The **file key** is Argon2id(master password, `keySalt`, m KiB, t passes, p lanes), 32 bytes,
  computed once when the file opens and kept, zeroed on drop, while it is open.
- Each stored value keeps its layout and its own 16-byte salt; its cipher key is
  HMAC-SHA256(file key, `"ony secret v1"` ‖ salt). One Argon2 run per open, not per password.
- `kdfParameters` are held to m 8 MiB to 1 GiB, t 1 to 10, p 1 to 8, as `kdfIterations` is held
  to 1 to 50,000: a damaged or hostile file cannot make opening take forever.
- Without `kdf`, a file is PBKDF2-SHA1 as before and every older file reads unchanged. An older
  Ony refuses a file with `kdf`, by name, rather than misreading it.
- **New files** get Argon2id. **Existing files** move with *Change encryption…*, which now
  chooses the key derivation as well as the cipher, both under the same master password.
- `argon2` is built optimised in debug builds too, or the tests would wait seconds per file.

**Checked by.** A known-answer vector from Python's `argon2-cffi` and `cryptography`;
round trips; the parameter limits; moving a file PBKDF2 → Argon2id → PBKDF2 with every secret,
the password check and whole-file encryption.

## S2. Tamper protection

**Today.** Anyone who can write the file can change a connection's host name without the
password. The person then connects and sends the stored password to the attacker's machine.

**Change.** Every save ends the file with

```yaml
integrity: <base64 of HMAC-SHA256>
```

over every byte before that line. The key is HMAC-SHA256(file key, `"ony integrity v1"`); for a
PBKDF2 file the file key is PBKDF2-SHA1(password, `keySalt`, `kdfIterations`), so every file Ony
saves gets a `keySalt`.

- **Stripping the line** does not turn the check off: the root `protected` value, which only the
  password can make, holds `ThisIsProtected;integrity=1` in a signed file. A file whose marker
  says signed and whose line is missing or wrong is tampered with.
- **On a mismatch** the file opens read-only and the window says so, naming what can be done:
  keep it read-only, or (after checking the connections) accept the file as it is, which signs it
  on the next save.
- **Older files** carry no line and no marker; they are signed from their next save on.
- **Not covered:** replacing the whole file with an older signed copy of itself (a backup), which
  is genuine. Ony keeps its own backups; a rollback by someone who can write the folder is
  outside what a file signature can tell.

**Checked by.** One changed byte anywhere (header, a node, the signature) is caught; a removed
line is caught; an unsigned old file opens and is signed on save; accepting re-signs.

## S3. Lock when idle, on screen lock and on sleep

**Today.** An open file stays open until its window closes, with its master password in memory
and every stored password a click away in the editor.

**Change.**

- **Settings › Security › Lock the file** after 1, 5, 15, 30 or 60 minutes without input on the
  Mac (`CGEventSourceSecondsSinceLastEventType`), or never; default 15 minutes. Separately,
  **lock when the screen locks or the Mac sleeps**, default on: the screen lock is read from
  `CGSessionCopyCurrentDictionary`, a sleep from the wall clock jumping past the monotonic one
  between two checks. Other systems use Ony's own last key press for idle, and lock on sleep.
- **File › Lock** (⌃⌘L) locks now.
- **Locking** saves unsaved changes first (a failed save does not lock, and says why), closes the
  connection editor and any open dialog, drops the document (the master password and file key are
  zeroed) and keeps only the file's bytes. **Open sessions keep running** behind a lock pane that
  hides them until the file is unlocked; reconnecting asks for the password first. Unlocking does not reopen last session's tabs a second time.

**Checked by.** UI tests: lock now with unsaved changes saves then locks; the editor closes;
tabs survive; unlocking brings the tree back; the idle and sleep rules as unit tests.

## S4. Touch ID

**Today.** On macOS the secret store is off by default, so the master password is typed every
time, which pushes people towards short ones.

**Change.** **Settings › Security › Unlock with Touch ID** (macOS, needs the secret store). With
it on, Ony reads a file's master password from the Keychain only after LocalAuthentication's
`deviceOwnerAuthentication` succeeds: Touch ID, an Apple Watch, or the Mac's own password. The
unlock dialog asks for it at once and has a button to ask again; typing the master password
still works. It covers opening a file and unlocking after S3.

**Not covered.** This is a gate in Ony, not a Keychain access-control list: a program running
as the person can still ask the Keychain for the item. An access-control list needs the data
protection Keychain, which needs a signed build with a team entitlement; that is a follow-up.

## S5. Passwords on the clipboard expire

**Today.** *Copy password* in the editor, *Copy* on a new master password and the key-generator
put the text on the clipboard until something replaces it; clipboard managers keep it and
Universal Clipboard sends it to the person's other devices.

**Change.** A password Ony copies is

- marked `org.nspasteboard.ConcealedType` and `org.nspasteboard.TransientType`, which clipboard
  managers skip, and kept to this Mac (`NSPasteboardContentsCurrentHostOnly`);
- **cleared after 30 seconds** (Settings › Security: 10, 30, 60, 120 seconds or never) if the
  clipboard still holds it, judged by the change counter, so a later copy is left alone.

**Also.** The master password, file keys and derived cipher keys are zeroed when dropped
(`zeroize`), instead of being left in freed memory.

## S6. Asking before trusting a host key

**Today.** ssh runs with `StrictHostKeyChecking=accept-new`: a machine's first key is accepted
without a word, and a changed key ends the session in ssh's own warning text.

**Change.**

- ssh runs with `StrictHostKeyChecking=ask`, for the target and every jump host. Its question
  already reaches Ony through the askpass broker; the prompt bar now shows the host and the
  key's fingerprint with **Trust and connect** and **Don't connect** instead of a text box.
- **A changed key**: when an ssh tab ends and its screen holds OpenSSH's "REMOTE HOST
  IDENTIFICATION HAS CHANGED", the tab says so, with the fingerprint now offered, and offers
  **Forget the old key and reconnect** (`ssh-keygen -R` on Ony's known_hosts), which then asks
  about the new key as above.
- **Databases.** A PostgreSQL connection set to trust the server's certificate no longer trusts
  any certificate: it remembers the first one's SHA-256 (`OnyDbCertificate`, in the file, so S2
  covers it) and refuses a different one, saying so; clearing the field in the editor accepts
  the next. The other database drivers do not expose the certificate and keep their behaviour.

## S7. Hiding Ony's windows while passwords are shown

**Today.** A screen share or a screenshot shows whatever Ony shows, passwords included.

**Change.** While a window shows a password, it is excluded from screen capture: on macOS
`NSWindow.sharingType = .none`, on Windows `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`.
"Shows a password": the one-time master-password notice, the master-password dialogs (create,
change, unlock), and the connection editor. The window comes back to capture when they close.
**Settings › Security › Hide windows from screen capture**: while passwords are shown (default),
always, or never.

**Not covered.** macOS 15 and later let ScreenCaptureKit, which most screen-sharing tools use
now, capture such windows anyway; `sharingType` still keeps them out of screenshots and older
capture paths. A camera pointed at the screen is out of scope.

## Settings

A new **Security** page in Settings holds S3, S4, S5 and S7; the secret store toggle moves there
from Saving. Every label goes through `t()` in `en.lproj/Ony.strings`.

## Order of work

1. S1 and S2 together: they share the file key.
2. S5's zeroizing as part of 1; its clipboard half on its own.
3. S3, then S4, which unlocks what S3 locks.
4. S6.
5. S7.
6. `cargo fmt`, both clippy runs, the whole workspace's tests, screenshots of the Security page
   and the new prompts.
