"""Access to the owner's TV for scenario tests (native/SPEC.md, section 9).

Only actions that section 9 allows are possible here: install, launch,
close and remove com.kpuppy.native, read the app's own files, and read the
system's memory and load figures. Anything else is refused in code.

Verified on an LG OLED55GX3LA (webOS 5.4.1) with Homebrew Channel's root
SSH server (dropbear 2022.83): ares-install fails there right after the
upload ("Unable to exec"), so everything goes over SSH and luna-send.
luna-send needs stdin from /dev/null in a non-interactive SSH session, or
it exits without a reply. Removing the app is not verified yet. Every
command is printed before it runs; dry_run=True only prints.

Standard library only; Python 3.8+.
"""

import json
import os
import posixpath
import shlex
import subprocess

APP_ID = "com.kpuppy.native"
# The TV's «Photo & Video» app: the player «Native (webOS)» hands streams to.
TV_PLAYER = "com.webos.app.photovideo"
# Files the app writes in its own data folder (native/src/journal.rs,
# native/src/main.rs); nothing else may be read.
APP_FILES = ("control-code", "journal.log", "journal.prev.log", "session", "last-report.json")
# Folder names that mark the app's data folder (see choose_data_dir in
# main.rs; on the TV it is the app's own folder).
APP_FOLDER_MARKS = ("KPuppy", ".kpuppy-native", "kpuppy-native", APP_ID)
SYSTEM_FILES = ("/proc/meminfo", "/proc/loadavg")
INSTALL_SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "install-on-tv.sh")


class NotAllowed(Exception):
    pass


def check_app_file(path):
    """Returns the normalised path if it is one of the app's own files."""
    if not path.startswith("/") or ".." in path.split("/"):
        raise NotAllowed("not an absolute, plain path: " + path)
    norm = posixpath.normpath(path)
    folder, name = posixpath.split(norm)
    if name not in APP_FILES or not any(mark in folder.split("/") for mark in APP_FOLDER_MARKS):
        raise NotAllowed("not a file of com.kpuppy.native: " + path)
    return norm


class TV:
    def __init__(self, ssh, identity=None, dry_run=False):
        """ssh: root@<address> of the TV's root SSH (Homebrew Channel);
        identity: the key made for the TV (native/.tv-access/)."""
        self.ssh = ssh
        self.identity = identity
        self.dry_run = dry_run
        self.commands = []

    def _run(self, argv, env=None):
        self.commands.append(" ".join(shlex.quote(a) for a in argv))
        print("$", self.commands[-1], flush=True)
        if self.dry_run:
            return ""
        done = subprocess.run(argv, capture_output=True, text=True, timeout=180, env=env)
        if done.returncode != 0:
            raise RuntimeError("{} failed: {}".format(argv[0], (done.stderr or done.stdout).strip()))
        return done.stdout

    def _ssh(self, command):
        argv = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]
        if self.identity:
            argv += ["-i", self.identity, "-o", "IdentitiesOnly=yes"]
        return self._run(argv + [self.ssh, command])

    def _luna(self, uri):
        message = '{"id":"%s"}' % APP_ID
        return self._ssh("luna-send -n 1 {} {} </dev/null".format(uri, shlex.quote(message)))

    # The app's lifecycle: com.kpuppy.native only.
    def install(self, ipk):
        if not posixpath.basename(ipk).startswith(APP_ID + "_") or not ipk.endswith(".ipk"):
            raise NotAllowed("only com.kpuppy.native packages may be installed")
        env = dict(os.environ, TV=self.ssh.split("@")[-1])
        if self.identity:
            env["KEY"] = self.identity
        return self._run(["bash", INSTALL_SCRIPT, ipk], env=env)

    def launch(self):
        return self._luna("luna://com.webos.applicationManager/launch")

    def close(self):
        return self._luna("luna://com.webos.applicationManager/closeByAppId")

    def close_tv_player(self):
        """Closes the TV's own player, which «Native (webOS)» in the app's
        settings opens (pages.py --parts tvplayer, with the owner's leave):
        that app only."""
        message = '{"id":"%s"}' % TV_PLAYER
        return self._ssh("luna-send -n 1 luna://com.webos.applicationManager/closeByAppId {} </dev/null".format(shlex.quote(message)))

    def remove(self):
        """Not verified on the TV yet."""
        return self._luna("luna://com.webos.appInstallService/dev/remove")

    def app_info(self):
        """Whether, and which version, is installed (read-only)."""
        return self._luna("luna://com.webos.applicationManager/getAppInfo")

    # Reading only: the app's own files and two system figures.
    def _cat(self, path):
        if path not in SYSTEM_FILES:
            path = check_app_file(path)
        return self._ssh("cat " + shlex.quote(path))

    def read_app_file(self, path):
        return self._cat(path)

    def meminfo(self):
        return self._cat("/proc/meminfo")

    def loadavg(self):
        return self._cat("/proc/loadavg")

    def mem_available_mb(self):
        """MemAvailable of /proc/meminfo in MB, or None."""
        for line in self.meminfo().splitlines():
            if line.startswith("MemAvailable:"):
                return int(line.split()[1]) // 1024
        return None

    def capture_screen(self, app_dir, local_path):
        """A picture of the whole screen, video and the TV's own overlays
        included (com.webos.service.capture): written in the app's own
        folder, copied here and removed there."""
        if not any(mark in app_dir.split("/") for mark in APP_FOLDER_MARKS):
            raise NotAllowed("not the app's folder: " + app_dir)
        remote = posixpath.join(posixpath.normpath(app_dir), "tv-capture.jpg")
        message = json.dumps(
            {"path": remote, "method": "DISPLAY", "width": 960, "height": 540, "format": "JPG"}, separators=(",", ":")
        )
        self._ssh(
            "luna-send -n 1 -w 8000 luna://com.webos.service.capture/executeOneShot {} </dev/null".format(
                shlex.quote(message)
            )
        )
        argv = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]
        if self.identity:
            argv += ["-i", self.identity, "-o", "IdentitiesOnly=yes"]
        argv += [self.ssh, "cat {0} && rm -f {0}".format(shlex.quote(remote))]
        self.commands.append(" ".join(shlex.quote(a) for a in argv))
        print("$", self.commands[-1], flush=True)
        if self.dry_run:
            return 0
        done = subprocess.run(argv, capture_output=True, timeout=60)
        if done.returncode != 0 or not done.stdout:
            raise RuntimeError("capture failed: " + done.stderr.decode(errors="replace").strip())
        with open(local_path, "wb") as f:
            f.write(done.stdout)
        return len(done.stdout)

    def foreground(self):
        """The id of the app in front (read-only), "" if none is reported."""
        out = self._ssh("luna-send -n 1 luna://com.webos.applicationManager/getForegroundAppInfo '{}' </dev/null")
        try:
            return json.loads(out).get("appId") or ""
        except ValueError:
            return ""
