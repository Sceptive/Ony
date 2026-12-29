# GUI suites (OculiX)

`tests/gui/phase1.robot` is the plan's Phase 1 GUI suite, run with Robot Framework and
[OculiX](https://github.com/oculix-org/Oculix) on this Mac's real screen:

| Test | What a person would see |
|---|---|
| An mRemoteNG file asks to be protected | the protect question, Keep read-only, the read-only banner, and the file unchanged on disk |
| A new file starts from a random master password | the New configuration file dialog, Create, the file written |
| An SSH connection with a key | a new SSH2 connection made in the editor with a key file, the passphrase asked in the tab, a command run in the terminal |
| Quick Connect signs in with its key | Quick Connect to a local sshd with the key it remembers, the passphrase, the terminal |
| Switching the language | Settings, Interface language, Română, the interface in Romanian at once |

`tests/gui/sftp.robot` is the file manager's ([README](../../README.md#file-manager-sftp-and-smb-in-two-panes)):

| Test | What a person would see |
|---|---|
| Files are downloaded and uploaded from the keyboard | a name typed, F5, the folder offered, Return; the file on the other side |
| A file that is already there is asked about | the question under the panes, nothing changed until Replace |
| Closing the tab during a copy asks first | "Stop the work under way?", then the tab gone and the file as it was |
| Files go from one server to another | the second server chosen in the right pane, F5 and F6 |
| A row is dragged into a folder of the other pane | the file in that folder, and still where it was |

Its two servers are one sshd, each with a folder of its own in the test's temporary folder. It
has no pictures, and its keys are those of the system it runs on, so it is ready for Linux and
Windows once the script is. **Not run yet**: checked with Robot's `--dryrun` only.

`scripts/gui-tests.sh` builds Ony in release, installs the pinned packages
(`requirements.txt`, by hash) into `target/gui-venv`, and writes the report to
`target/gui-report`. Each test gets a fresh profile (`ONY_TEST_PROFILE`): its own
preferences, a file-backed secret store, light Baseline theme, English. The SSH tests start
their own sshd on a free local port that accepts one generated key.

Controls are found by their text. Icons without text are pictures in `images/macos`, cut
from Ony's own screenshot (`ONY_SCREENSHOT`) in the same theme at Retina scale; cut them
again when the toolbar's look changes.

Before the first run: give the program that runs the script (Terminal, iTerm) Screen
Recording and Accessibility in System Settings > Privacy & Security, check the OculiX
engine release, and pass its SHA-256 as `ONY_OCULIX_JAR_SHA256`. The script downloads the
engine once into `~/.oculix/lib` and runs it only when the hash matches.
