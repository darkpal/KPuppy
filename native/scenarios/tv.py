"""Access to the owner's TV for scenario tests (native/SPEC.md, section 9).

Only actions that section 9 allows are possible here: install, launch,
close and remove com.kpuppy.native, read the app's own files, and read the
system's memory and load figures. Anything else is refused in code. Which
commands work on the owner's model is not verified yet; every command is
printed before it runs, and dry_run=True only prints.

Standard library only; Python 3.8+.
"""

import posixpath
import shlex
import subprocess

APP_ID = "com.kpuppy.native"
# Files the app writes in its own data folder (native/src/journal.rs,
# native/src/main.rs); nothing else may be read.
APP_FILES = ("control-code", "journal.log", "journal.prev.log", "session", "last-report.json")
# Folder names that mark the app's data folder (see choose_data_dir in main.rs).
APP_FOLDER_MARKS = ("KPuppy", ".kpuppy-native", "kpuppy-native", APP_ID)
SYSTEM_FILES = ("/proc/meminfo", "/proc/loadavg")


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
    def __init__(self, device=None, ssh=None, identity=None, dry_run=False):
        """device: the ares-cli device name; ssh: user@host for the TV's root
        SSH (Homebrew Channel); identity: the key made for the TV
        (native/.tv-access/), if not the default one."""
        self.device = device
        self.ssh = ssh
        self.identity = identity
        self.dry_run = dry_run
        self.commands = []

    def _run(self, argv):
        self.commands.append(" ".join(shlex.quote(a) for a in argv))
        print("$", self.commands[-1], flush=True)
        if self.dry_run:
            return ""
        done = subprocess.run(argv, capture_output=True, text=True, timeout=180)
        if done.returncode != 0:
            raise RuntimeError("{} failed: {}".format(argv[0], (done.stderr or done.stdout).strip()))
        return done.stdout

    def _ares(self, tool, *args):
        argv = [tool] + list(args)
        if self.device:
            argv += ["--device", self.device]
        return self._run(argv)

    # The app's lifecycle: com.kpuppy.native only.
    def install(self, ipk):
        if not posixpath.basename(ipk).startswith(APP_ID + "_") or not ipk.endswith(".ipk"):
            raise NotAllowed("only com.kpuppy.native packages may be installed")
        return self._ares("ares-install", ipk)

    def remove(self):
        return self._ares("ares-install", "--remove", APP_ID)

    def launch(self):
        return self._ares("ares-launch", APP_ID)

    def close(self):
        return self._ares("ares-launch", "--close", APP_ID)

    def list_apps(self):
        """Installed app ids (read-only)."""
        return self._ares("ares-install", "--list")

    # Reading only: the app's own files and two system figures.
    def _cat(self, path):
        if not self.ssh:
            raise NotAllowed("no SSH target given")
        if path not in SYSTEM_FILES:
            path = check_app_file(path)
        argv = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]
        if self.identity:
            argv += ["-i", self.identity, "-o", "IdentitiesOnly=yes"]
        argv += [self.ssh, "cat " + shlex.quote(path)]
        return self._run(argv)

    def read_app_file(self, path):
        return self._cat(path)

    def meminfo(self):
        return self._cat("/proc/meminfo")

    def loadavg(self):
        return self._cat("/proc/loadavg")
