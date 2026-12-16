# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
"""Robot Framework keywords for driving Ony on the real screen through OculiX.

Ony runs from ONY_GUI_BINARY with a fresh profile per test (ONY_TEST_PROFILE): its own
preferences, a file-backed secret store, light Baseline theme, English unless a test asks,
so what is on screen is the same on every run. Controls are found by their text (OCR),
never by pictures. An sshd started here, on a free local port, accepts one generated key.
"""

import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from xml.sax.saxutils import quoteattr

from oculix import Key, Pattern, Screen

ROOT = Path(__file__).resolve().parents[2]
MAC = sys.platform == "darwin"


class OnyLibrary:
    ROBOT_LIBRARY_SCOPE = "TEST"

    def __init__(self):
        self.binary = os.environ.get("ONY_GUI_BINARY", str(ROOT / "target" / "release" / "ony"))
        self.work = Path(tempfile.mkdtemp(prefix="ony-gui-"))
        self.profile = self.work / "profile"
        self.process = None
        self.sshd = None
        self.screen = Screen()

    # --- Ony ---------------------------------------------------------------------------

    def start_ony(self, file=None, language="en", **prefs):
        """Starts Ony on `file` (a path, or a fixture name from tests/fixtures)."""
        config = self.profile / "config"
        config.mkdir(parents=True, exist_ok=True)
        values = {
            "appearance": "light",
            "uiTheme": "baseline",
            "uiContrast": "standard",
            "languageChoice": language,
            "restoreWindows": False,
            "reopenSessions": False,
        }
        values.update(prefs)
        (config / "preferences.json").write_text(json.dumps(values, indent=2))
        args = [self.binary]
        if file:
            path = Path(file)
            if not path.is_absolute() and (ROOT / "tests" / "fixtures" / file).exists():
                path = self.work / file
                shutil.copy(ROOT / "tests" / "fixtures" / file, path)
            elif not path.is_absolute():
                path = self.work / file
            args.append(str(path))
        env = dict(os.environ, ONY_TEST_PROFILE=str(self.profile))
        self.process = subprocess.Popen(args, env=env)
        return str(args[-1]) if file else ""

    def stop_ony(self):
        if self.process and self.process.poll() is None:
            self.process.send_signal(signal.SIGTERM)
            try:
                self.process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.process.kill()
        if self.sshd:
            self.sshd.kill()
            self.sshd.wait()
        shutil.rmtree(self.work, ignore_errors=True)

    def ony_should_still_run(self):
        assert self.process.poll() is None, f"Ony exited with {self.process.returncode}"

    def file_should_not_have_changed(self, name):
        """A fixture copied by Start Ony is byte for byte the original."""
        original = (ROOT / "tests" / "fixtures" / name).read_bytes()
        assert (self.work / name).read_bytes() == original, f"{name} was changed"

    def file_should_exist(self, path):
        assert Path(path).exists(), f"{path} was not written"

    # --- the screen --------------------------------------------------------------------

    def wait_for_text(self, text, timeout=15):
        self.screen.wait(text, float(timeout))

    def text_should_not_be_shown(self, text, timeout=2):
        assert not self.screen.exists(text, float(timeout)), f"{text!r} is on screen"

    def click_text(self, text, timeout=10):
        self.screen.wait(text, float(timeout))
        self.screen.click(text)

    def click_image(self, name, timeout=10):
        """An icon with no text, from tests/gui/images/macos (cut from Ony's own screenshot
        in the suite's light Baseline theme, at Retina scale)."""
        pattern = Pattern(str(ROOT / "tests" / "gui" / "images" / "macos" / name)).similar(0.85)
        self.screen.wait(pattern, float(timeout))
        self.screen.click(pattern)

    def double_click_text(self, text, timeout=10):
        self.screen.wait(text, float(timeout))
        self.screen.doubleClick(text)

    def right_click_text(self, text, timeout=10):
        self.screen.wait(text, float(timeout))
        self.screen.rightClick(text)

    def drag_text(self, text, onto, timeout=10):
        self.screen.wait(text, float(timeout))
        self.screen.wait(onto, float(timeout))
        self.screen.dragDrop(text, onto)

    def type_text(self, text):
        self.screen.type(text)

    def press_return(self):
        self.screen.type(Key.ENTER)

    def press_escape(self):
        self.screen.type(Key.ESC)

    def press_tab(self):
        self.screen.type(Key.TAB)

    def press_shortcut(self, key, modifier="cmd"):
        """`key` with Command (or ctrl, alt, shift) held."""
        mods = {"cmd": Key.CMD, "ctrl": Key.CTRL, "alt": Key.ALT, "shift": Key.SHIFT}
        self.screen.keyDown(mods[modifier])
        self.screen.type(key)
        self.screen.keyUp(mods[modifier])

    def press_function_key(self, number):
        """F5 to F9 of the file manager. Macs often send media keys for those, so there it is
        Command and the number, as a person would press it."""
        if MAC:
            self.press_shortcut(str(number), "cmd")
        else:
            self.screen.type(getattr(Key, f"F{number}"))

    def go_to_pane(self, side):
        """The `left` or `right` pane of the file manager."""
        self.press_shortcut({"left": Key.LEFT, "right": Key.RIGHT}[side], "cmd" if MAC else "ctrl")

    def type_into_field_after(self, label, text):
        """Clicks the field to the right of `label` and types `text` in it."""
        self.screen.wait(label, 10.0)
        field = self.screen.find(label).right(400)
        field.click()
        self.screen.type(text)

    def screen_text_should_contain(self, text, timeout=15):
        """For the terminal: OCR of the whole screen, until `text` shows."""
        end = time.time() + float(timeout)
        while time.time() < end:
            if text in self.screen.text():
                return
            time.sleep(0.5)
        raise AssertionError(f"{text!r} did not show on screen")

    # --- the file manager --------------------------------------------------------------

    def start_ony_with_two_servers(self):
        """Starts Ony on a file with the SSH connections `alpha` and `bravo` in the folder
        `Lab`. Both are the test sshd, each in a folder of its own, so that nothing here
        touches the person's files. The file manager opens there and, for this computer, in
        `here`: the folders are given as those of last time. The host key is known already."""
        port, key, user = self.start_test_sshd("")
        host_key = (self.work / "keys" / "hostkey.pub").read_text().split()
        data = self.profile / "data"
        data.mkdir(parents=True, exist_ok=True)
        (data / "known_hosts").write_text(f"[127.0.0.1]:{port} {host_key[0]} {host_key[1]}\n")
        folders = {"": str(self.work / "here")}
        nodes = ""
        for name in ("alpha", "bravo"):
            node = f"gui-{name}"
            folders[node] = str(self.work / name)
            nodes += (f'<Node Name="{name}" Type="Connection" Id="{node}" Protocol="SSH2" '
                      f'Hostname="127.0.0.1" Port="{port}" Username={quoteattr(user)} '
                      f'OnySSHAuth="key" OnySSHIdentityFile={quoteattr(key)} />')
        for folder in folders.values():
            Path(folder).mkdir(exist_ok=True)
        # The header of a fixture, for its check of the built-in password. Opened read-only.
        fixture = (ROOT / "tests" / "fixtures" / "seed-2.6.xml").read_text(encoding="utf-8")
        header = fixture[:fixture.index("<Node ")]
        file = self.work / "lab.xml"
        file.write_text(f'{header}<Node Name="Lab" Type="Container" Expanded="true" Id="gui-lab">'
                        f"{nodes}</Node></mrng:Connections>\n", encoding="utf-8")
        self.start_ony(str(file), filesLastFolders=folders)

    def put_file(self, path, text):
        """A file in the test's own folder, such as alpha/report.txt."""
        file = self.work / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def file_should_become(self, path, text, timeout=15):
        """Waits until the file is there and says `text`."""
        file, end = self.work / path, time.time() + float(timeout)
        while time.time() < end:
            if file.exists() and file.read_text() == text:
                return
            time.sleep(0.2)
        raise AssertionError(f"{path}: {file.read_text()!r}" if file.exists() else f"{path} was not written")

    def file_should_be_gone(self, path, timeout=15):
        file, end = self.work / path, time.time() + float(timeout)
        while time.time() < end:
            if not file.exists():
                return
            time.sleep(0.2)
        raise AssertionError(f"{path} is still there")

    # --- an sshd for the SSH scenarios -------------------------------------------------

    def start_test_sshd(self, passphrase):
        """An sshd on a free port that accepts one new ed25519 key with `passphrase`.
        Returns (port, key path, user)."""
        keys = self.work / "keys"
        keys.mkdir(parents=True, exist_ok=True)
        key, host = keys / "id_ed25519", keys / "hostkey"
        for path, phrase in ((key, passphrase), (host, "")):
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", phrase, "-C", "ony-gui", "-f", str(path)],
                           check=True)
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        config = keys / "sshd_config"
        config.write_text(
            f"Port {port}\nListenAddress 127.0.0.1\nHostKey {host}\nPidFile {keys / 'sshd.pid'}\n"
            f"UsePAM no\nStrictModes no\nAuthorizedKeysFile {key}.pub\nPasswordAuthentication no\n"
            "KbdInteractiveAuthentication no\nSubsystem sftp internal-sftp\n")
        self.sshd = subprocess.Popen(["/usr/sbin/sshd", "-D", "-f", str(config), "-E", str(keys / "sshd.log")])
        for _ in range(100):
            try:
                socket.create_connection(("127.0.0.1", port), timeout=0.1).close()
                break
            except OSError:
                time.sleep(0.05)
        else:
            raise AssertionError("the test sshd did not start")
        user = os.environ.get("USER") or os.environ.get("LOGNAME")
        return str(port), str(key), user
