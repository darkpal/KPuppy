#!/usr/bin/env python3
"""A TV before webOS 5 on a computer: the desktop test build with a made-up
media server on the bus and a made-up libAcbAPI (old_tv/bus.c, acb.c), which
keep to what others measured on webOS 3.4 and 4.10. The films of the made-up
KinoPub go through the app's real path, src/media.rs and src/acb.rs, and the
stand-ins write down what they are told and whether a picture would be seen.

    cargo build --release --features test-channel
    python3 scenarios/old_tv.py                # every part
    python3 scenarios/old_tv.py film kill      # some of them
    python3 scenarios/old_tv.py --player       # and scenarios/player.py so

Needs gcc, the headers of GLib 2 and Xvfb. Nothing of it runs on a TV.
Exit status: 0 if every check passed, 1 otherwise.
"""

import argparse
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from kpuppy_control import PORT, Control, ControlError  # noqa: E402
from player import PlayerRun  # noqa: E402

APP = os.path.join(HERE, "..", "target", "release", "kpuppy-native")


def build(folder):
    glib = subprocess.run(["pkg-config", "--cflags", "--libs", "glib-2.0"], capture_output=True, text=True, check=True)
    common = ["gcc", "-Wall", "-Wextra", "-Werror", "-shared", "-fPIC", "-o"]
    bus, acb = os.path.join(folder, "libluna-service2.so.3"), os.path.join(folder, "libAcbAPI.so.1")
    subprocess.run(common + [bus, os.path.join(HERE, "old_tv", "bus.c")] + glib.stdout.split(), check=True)
    subprocess.run(common + [acb, os.path.join(HERE, "old_tv", "acb.c"), "-lpthread"], check=True)


class OldTv:
    """One launch of the app on such a TV."""

    def __init__(self, folder, display, out, app=APP, wants="plain", **env):
        self.folder, self.out = folder, out
        self.log_path = os.path.join(folder, "calls.log")
        self.registry = os.path.join(folder, "registered")
        open(self.log_path, "w").close()
        self.data = os.path.join(folder, "data")
        environment = dict(
            os.environ,
            DISPLAY=display,
            TZ="Europe/Kyiv",
            LD_LIBRARY_PATH=folder,
            XDG_DATA_HOME=self.data,
            KPUPPY_FAKE="1",
            KPUPPY_MEDIA_SERVER="1",
            OLD_TV_LOG=self.log_path,
            OLD_TV_REGISTRY=self.registry,
            OLD_TV_WANTS=wants,
            # The smallest TVs of webOS 4 have a Mali-4xx: OpenGL ES 2.0,
            # and half precision for every pixel.
            KPUPPY_HALF_FLOATS="1",
            MESA_GLES_VERSION_OVERRIDE="2.0",
            **env
        )
        self.output = open(os.path.join(out, "app.log"), "a")
        self.process = subprocess.Popen(
            [app, "--windowed", "--size", "1920x1080"],
            env=environment, stdout=self.output, stderr=subprocess.STDOUT, start_new_session=True,
        )
        self.control = self.pair()
        self.run = PlayerRun(self.control, out, None, False)
        self.run.info = self.control.info()
        self.run.summary = {}

    @property
    def code_file(self):
        return os.path.join(self.data, "KPuppy", "native", "control-code")

    def pair(self):
        deadline = time.monotonic() + 20
        while True:
            try:
                with open(self.code_file) as f:
                    code = f.read()
                control = Control("127.0.0.1", PORT)
                control.pair(code)
                return control
            except (OSError, ControlError):
                if time.monotonic() > deadline or self.process.poll() is not None:
                    raise
                time.sleep(0.3)

    def calls(self, who="acb"):
        """What that stand-in was told, without the times."""
        with open(self.log_path) as f:
            lines = [line.split(" ", 2) for line in f.read().splitlines()]
        return [rest for _, name, rest in lines if name == who]

    def times(self, what):
        with open(self.log_path) as f:
            return [int(line.split(" ", 1)[0]) for line in f if what in line]

    def wait_for(self, what, since=0, timeout=8.0, who="acb"):
        """Whether such a call comes, after the first `since` of them."""
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if any(c.startswith(what) for c in self.calls(who)[since:]):
                return True
            time.sleep(0.05)
        return False

    def journal(self):
        path = os.path.join(self.data, "KPuppy", "native", "journal.log")
        with open(path, encoding="utf-8") as f:
            return f.read()

    def end(self, how=signal.SIGTERM, timeout=8.0):
        """Ends the app; how long it took, or None if it had to be killed."""
        self.control.close()
        began = time.monotonic()
        if self.process.poll() is None:
            self.process.send_signal(how)
        try:
            self.process.wait(timeout)
            return time.monotonic() - began
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
            return None
        finally:
            self.output.close()

    def clean(self):
        for path in (self.data, self.registry):
            if os.path.isdir(path):
                shutil.rmtree(path)
            elif os.path.exists(path):
                os.unlink(path)


class Parts:
    def __init__(self, launch, extra):
        self.launch, self.extra = launch, extra
        self.checks = []

    def check(self, name, ok, detail=""):
        self.checks.append(bool(ok))
        print("{} {}{}".format("PASS" if ok else "FAIL", name, " — " + detail if detail else ""), flush=True)
        return ok

    def start_film(self, tv, label):
        run = tv.run
        run.check = self.check
        if not run.open_title("movies") or run.start_playing(label) is None:
            return False
        return self.check(label + ": a picture is seen", tv.wait_for("PICTURE"), "; ".join(tv.calls()[-3:]))

    def let_go(self, tv, label, since=0):
        """The plane is given back whole, and nothing stays registered."""
        gone = tv.wait_for("destroy", since)
        calls = tv.calls()[since:]
        order = [c.split()[0] for c in calls if c.split()[0] in ("unloaded", "NO", "finalize", "destroy")]
        self.check(
            label + ": the plane is given back",
            gone and order[-4:] == ["unloaded", "NO", "finalize", "destroy"] and not os.path.exists(tv.registry),
            " ".join(order),
        )

    # ---- The parts ----

    def film(self):
        """Start, pause, seek and Back, call by call."""
        tv = self.launch()
        tv.clean_after = True
        if self.start_film(tv, "film"):
            calls = [c for c in tv.calls() if not c.startswith("sink")]
            names = [c.split()[0] for c in calls]
            self.check(
                "film: the calls are the measured ones",
                names[:9] == ["create", "initialize", "stream", "loaded", "connect", "picture", "sound", "window", "playing"],
                " ".join(names),
            )
            self.check("film: none came too soon", not any("too soon" in c or "ERROR" in c or "BLACK" in c for c in calls), "")
            loaded, seen = tv.times("bus play")[0], tv.times("PICTURE")[0]
            self.check("film: the picture comes soon after", seen - loaded < 2500, "{} ms after «play»".format(seen - loaded))
            asked = tv.calls("bus")
            self.check("film: asked for as measured", asked[1:3] == ["load typed=0 window=1", "notifyForeground 1"], "; ".join(asked[:4]))
            tv.run.press("Pause", pause=0.8)
            self.check("film: a pause is told", tv.calls()[-1].startswith("paused"), tv.calls()[-1])
            tv.run.press("Play", pause=0.8)
            self.check("film: and playing on", [c.split()[0] for c in tv.calls()[-2:]] == ["playing", "window"], "; ".join(tv.calls()[-2:]))
            tv.run.seek_keys("film")
            # After half a minute of it the owner is told that films play here.
            told = "that a film plays was sent ("
            deadline = time.monotonic() + 45
            while told not in tv.journal() and time.monotonic() < deadline:
                time.sleep(1.0)
            self.check("film: that it plays is told", tv.journal().count(told) == 1, "")
            since = len(tv.calls())
            tv.run.leave("film", "card")
            self.let_go(tv, "film", since)
            journal = tv.journal()
            self.check(
                "film: the journal tells of it",
                all(w in journal for w in ("Picture of a film: on the TV's video plane", "stream 1, loaded 1, connect 1, picture 1", "media server: videoInfo", "asked for without the kind of transport")),
                "",
            )
        self.over(tv)

    def series(self):
        """Another episode: the plane goes from one stream to the next."""
        tv = self.launch()
        tv.run.check = self.check
        if tv.run.open_title("series") and tv.run.start_playing("series") is not None and tv.wait_for("PICTURE"):
            since = len(tv.calls())
            tv.run.press("ChannelUp", pause=0.3)
            self.check("series: the next episode is seen", tv.wait_for("PICTURE", since), "")
            names = [c.split()[0] for c in tv.calls()[since:]]
            self.check(
                "series: the first is given back before the next takes it",
                "destroy" in names and names.index("destroy") < names.index("create") and "refused" not in " ".join(tv.calls()),
                " ".join(names),
            )
            since = len(tv.calls())
            tv.run.leave("series", "card")
            self.let_go(tv, "series", since)
        self.over(tv)

    def away(self):
        """Another app in front: the plane is free for it, the place kept."""
        tv = self.launch()
        if self.start_film(tv, "away"):
            tv.run.seek_keys("away")
            before = tv.run.player().get("position", 0)
            since = len(tv.calls())
            tv.control.call("AWAY")
            self.let_go(tv, "away", since)
            since = len(tv.calls())
            time.sleep(1.0)
            self.check("away: nothing plays there", len(tv.calls()) == since, "; ".join(tv.calls()[since:]))
            tv.control.call("BACK")
            p = tv.run.wait_player(lambda p: p.get("phase") == "paused", 12.0, "paused")
            self.check(
                "away: back again the film stands where it was",
                p.get("phase") == "paused" and abs(p.get("position", 0) - before) < 5 and tv.wait_for("PICTURE", since),
                "{}, {:.0f} → {:.0f}".format(p.get("phase"), before, p.get("position", 0)),
            )
            tv.run.press("Play", pause=0.3)
            p = tv.run.wait_player(lambda p: p.get("phase") == "playing", 8.0, "playing")
            self.check("away: and plays on", p.get("phase") == "playing" and tv.wait_for("playing", since), p.get("phase"))
        self.over(tv)

    def term(self):
        """The TV ends the app in the middle of a film."""
        tv = self.launch()
        if self.start_film(tv, "term"):
            since = len(tv.calls())
            took = tv.end(signal.SIGTERM)
            self.check("term: the app ends by itself", took is not None and took < 4, "{:.1f} s".format(took or -1))
            self.let_go(tv, "term", since)
        self.over(tv)

    def crash(self):
        """A crash in the middle of a film."""
        tv = self.launch(KPUPPY_TEST_CRASH="segv", KPUPPY_TEST_CRASH_FRAME="900")
        if self.start_film(tv, "crash"):
            deadline = time.monotonic() + 40
            # Every key makes frames; the count is reached sooner or later.
            while tv.process.poll() is None and time.monotonic() < deadline:
                try:
                    tv.run.press("Left", pause=0.2)
                except (OSError, ControlError):
                    break
            code = tv.process.wait(5) if time.monotonic() < deadline else tv.process.poll()
            self.check("crash: it crashed", code == -signal.SIGSEGV, str(code))
            self.check("crash: the plane is given back all the same", "finalize" in " ".join(tv.calls()[-2:]) and not os.path.exists(tv.registry), "; ".join(tv.calls()[-2:]))
        self.over(tv)

    def kill(self):
        """Killed without a word, the app leaves the plane registered; the
        next run gets it all the same."""
        tv = self.launch()
        if self.start_film(tv, "kill"):
            tv.end(signal.SIGKILL)
            self.check("kill: the service still has it registered", os.path.exists(tv.registry), "")
            tv = self.launch()
            self.start_film(tv, "kill, the next run")
            calls = tv.calls()
            self.check("kill: it was refused at first", any("left by another run" in c for c in calls), "")
            since = len(calls)
            tv.run.leave("kill", "card")
            self.let_go(tv, "kill", since)
        self.over(tv)

    def typed(self):
        """A TV that wants the kind of transport named, as webOS 5 does."""
        tv = self.launch(wants="typed")
        if self.start_film(tv, "typed"):
            loads = [c for c in tv.calls("bus") if c.startswith("load")]
            self.check("typed: asked for in one way, then in the other", loads == ["load typed=0 window=1", "load typed=1 window=1"], "; ".join(loads))
            tv.run.leave("typed", "card")
            time.sleep(1.0)
            tv.run.start_playing("typed again")
            loads = [c for c in tv.calls("bus") if c.startswith("load")]
            self.check("typed: the next time in the right one at once", loads[2:] == ["load typed=1 window=1"], "; ".join(loads[2:]))
        self.over(tv)

    def silent(self):
        """A media server that takes the stream and never fetches it."""
        tv = self.launch(wants="never")
        tv.run.check = self.check
        if tv.run.open_title("movies"):
            time.sleep(1.0)
            tv.run.press("OK", pause=0.05)
            p = tv.run.wait_player(lambda p: str(p.get("phase")).startswith("failed"), 40.0, "failed")
            loads = [c for c in tv.calls("bus") if c.startswith("load")]
            self.check("silent: both ways, then a message", str(p.get("phase")).startswith("failed") and len(loads) == 2, "{}; {}".format(p.get("phase"), "; ".join(loads)))
            self.check("silent: the plane is given back", tv.wait_for("destroy") and not os.path.exists(tv.registry), "")
            self.check("silent: the owner is told", "says nothing of it" in tv.journal(), "")
            # The error waits for what the stream is made of, and takes it along.
            told = lambda: tv.journal().split("inside the stream: HLS")[1:] and "was sent (" in tv.journal().split("inside the stream: HLS")[-1]
            deadline = time.monotonic() + 8
            while not told() and time.monotonic() < deadline:
                time.sleep(0.2)
            self.check("silent: and what the stream is made of", bool(told()), "")
        self.over(tv)

    def refused(self):
        """The TV refuses a call: no picture, and the owner hears why."""
        tv = self.launch(OLD_TV_REFUSES="picture data")
        tv.run.check = self.check
        if tv.run.open_title("movies") and tv.run.start_playing("refused") is not None:
            time.sleep(1.5)
            self.check("refused: there is no picture, as on such a TV", "PICTURE" not in tv.calls(), "")
            journal = tv.journal()
            self.check("refused: the journal tells why", "video plane refuses: event 1: {context=\"\" errorCode=ERROR_06 errorText=Invalid argument" in journal, "")
            self.check("refused: the owner is told", "was sent (" in journal.split("video plane refuses")[-1], "")
        self.over(tv)

    def over(self, tv):
        if tv.process.poll() is None:
            tv.end()
        tv.clean()

    ALL = ("film", "series", "away", "term", "crash", "kill", "typed", "silent", "refused")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("parts", nargs="*", help="of " + ", ".join(Parts.ALL))
    parser.add_argument("--app", default=APP)
    parser.add_argument("--out", default="old-tv-out")
    parser.add_argument("--player", action="store_true", help="run scenarios/player.py on such a TV as well")
    args = parser.parse_args()
    unknown = [p for p in args.parts if p not in Parts.ALL]
    if unknown:
        parser.error("no such part: " + ", ".join(unknown))
    os.makedirs(args.out, exist_ok=True)
    folder = tempfile.mkdtemp(prefix="old-tv-")
    build(folder)
    display = ":97"
    screen = subprocess.Popen(["Xvfb", display, "-screen", "0", "1920x1080x24"], stderr=subprocess.DEVNULL)
    time.sleep(1.0)

    def launch(wants="plain", **env):
        return OldTv(folder, display, args.out, app=args.app, wants=wants, **env)

    parts = Parts(launch, args)
    status = 0
    try:
        for name in args.parts or Parts.ALL:
            print("== {}".format(name), flush=True)
            getattr(parts, name)()
        if args.player:
            print("== player.py", flush=True)
            tv = launch()
            tv.control.close()
            command = [sys.executable, "-u", os.path.join(HERE, "player.py"), "--host", "127.0.0.1", "--code-file", tv.code_file, "--kinopub", "fake", "--out", args.out]
            status = subprocess.run(command).returncode
            calls = tv.calls()
            parts.check("player.py: a picture each time", not any("BLACK" in c or "too soon" in c or "ERROR" in c for c in calls), "{} streams".format(sum(c == "PICTURE" for c in calls)))
            parts.over(tv)
    finally:
        screen.terminate()
        shutil.rmtree(folder, ignore_errors=True)
    print("{} of {} passed".format(sum(parts.checks), len(parts.checks)))
    return 0 if all(parts.checks) and status == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
