#!/usr/bin/env python3
"""Smoke scenario: drives a KPuppy Native test build over its control
channel and checks the screens behind the diagnostics combination (the
diagnostics screen, the report pager, the probe screen), snapshots,
dropped frames and memory growth. Stage 1's rows and grids have their own
scenario, browse.py.

Works the same against the TV and against a desktop test build:

    # desktop: cargo run --features test-channel -- --windowed
    python3 scenarios/smoke.py --host 127.0.0.1 \\
        --code-file ~/.local/share/KPuppy/native/control-code

    # TV (after the owner's consent, native/README.md): code from the screen
    python3 scenarios/smoke.py --host <TV address> --code 123456

The summary is printed and written to <out>/summary.json together with the
snapshots. Exit status: 0 if every check passed, 1 otherwise, 2 if the app
could not be reached or paired.
"""

import argparse
import json
import os
import socket
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from kpuppy_control import PORT, Control, ControlError, png_size  # noqa: E402
from tv import TV  # noqa: E402

COMBO = ["Up", "Up", "Down", "Down", "Left", "Right", "Left", "Right"]


class Scenario:
    def __init__(self, control, out):
        self.c = control
        self.out = out
        self.checks = []
        self.snapshots = []

    def check(self, name, ok, detail=""):
        self.checks.append({"check": name, "ok": bool(ok), "detail": detail})
        print("{} {}{}".format("PASS" if ok else "FAIL", name, " — " + detail if detail else ""), flush=True)
        return ok

    def wait_screen(self, name, timeout=3.0):
        """Waits until the app shows the screen; returns the last tree."""
        deadline = time.monotonic() + timeout
        tree = self.c.tree()
        while tree["screen"] != name and time.monotonic() < deadline:
            time.sleep(0.05)
            tree = self.c.tree()
        return tree

    def snapshot(self, name, info):
        path = os.path.join(self.out, name + ".png")
        width, height, size = self.c.snapshot(path)
        file_size = png_size(path)
        expected = tuple(info["drawable"])
        self.snapshots.append(path)
        return self.check(
            "snapshot " + name,
            (width, height) == expected == file_size and size > 0,
            "{}x{}, {} KB, {}".format(width, height, size // 1024, path),
        )

    def open_diagnostics_with_keys(self):
        for button in COMBO:
            self.c.press(button, pause=0.05)
        return self.wait_screen("diagnostics")

    def close_to_home(self):
        self.c.press("Back", pause=0.05)
        return self.wait_screen("home")


def stats_line(s):
    return "fps {fps}, frame avg/max 10 s {frame_avg_ms_10s}/{frame_max_ms_10s} ms, slow total {slow_frames_total}, rss {rss_kb} KB".format(
        **s
    )


def run(args):
    os.makedirs(args.out, exist_ok=True)
    code = args.code
    if not code and args.code_file:
        with open(os.path.expanduser(args.code_file)) as f:
            code = f.read().strip()
    if not code and args.tv_ssh and args.code_path:
        code = TV(ssh=args.tv_ssh, identity=args.tv_key).read_app_file(args.code_path).strip()
    if not code:
        print("no pairing code: pass --code, --code-file or --tv-ssh with --code-path", file=sys.stderr)
        return 2
    try:
        control = Control(args.host, args.port)
        control.call("PING")
        control.pair(code)
    except (OSError, ControlError) as e:
        print("cannot reach or pair with the app at {}:{}: {}".format(args.host, args.port, e), file=sys.stderr)
        return 2
    s = Scenario(control, args.out)
    started = time.time()
    summary = {"host": args.host, "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(started))}
    try:
        info = control.info()
        summary["info"] = info
        patch = int(info["package_version"].split(".")[2])
        s.check(
            "test build",
            info["kind"] == "test" and info["version"].endswith("-test") and patch >= 9000,
            "version {}, package {}".format(info["version"], info["package_version"]),
        )
        print("  journal and control-code folder: {}".format(info.get("journal")))
        s.check("player state answered", control.player().get("player", "missing") is None, "no player before stage 3")
        tree = s.wait_screen("home")
        s.check("starts on the home screen", tree["stack"] == ["home"], "stack {}".format(tree["stack"]))
        # Slow frames count only once the app has measured how often frames
        # are presented (the reported refresh rate can be the panel's).
        stats = control.stats()
        deadline = time.monotonic() + 10.0
        while stats.get("presented_hz") is None and time.monotonic() < deadline:
            time.sleep(0.25)
            stats = control.stats()
        s.check(
            "presentation rate measured",
            stats.get("presented_hz") is not None,
            "frames presented at {} Hz, display reports {} Hz".format(stats.get("presented_hz"), info.get("refresh_hz")),
        )
        summary["stats_start"] = stats
        print("  " + stats_line(stats))

        # Screens by name.
        control.screen("diagnostics")
        tree = s.wait_screen("diagnostics")
        s.check("SCREEN diagnostics", tree["stack"] == ["home", "diagnostics"], "stack {}".format(tree["stack"]))
        control.screen("probe")
        tree = s.wait_screen("probe")
        s.check("SCREEN probe", tree["stack"] == ["home", "diagnostics", "probe"], "stack {}".format(tree["stack"]))
        s.snapshot("probe", info)
        control.screen("home")
        tree = s.wait_screen("home")
        s.check("SCREEN home", tree["stack"] == ["home"], "stack {}".format(tree["stack"]))

        # The remote's way in: the combo, then the report and its pages.
        tree = s.open_diagnostics_with_keys()
        s.check(
            "combo opens diagnostics",
            tree["screen"] == "diagnostics" and tree["focus"] == "send-report",
            "focus {}".format(tree["focus"]),
        )
        s.snapshot("diagnostics", info)
        control.press("Ok")
        tree = s.wait_screen("report")
        pager = tree["elements"][0] if tree["screen"] == "report" else {}
        pages = pager.get("pages", 0)
        s.check("OK shows the report", tree["screen"] == "report" and pages >= 1, "report {}, {} pages".format(pager.get("id"), pages))
        s.snapshot("report-page-1", info)
        if pages >= 2:
            control.press("Right")
            page = control.tree()["elements"][0]["page"]
            s.check("Right turns the page", page == 2, "page {}".format(page))
            s.snapshot("report-page-2", info)
            control.press("Left")
            page = control.tree()["elements"][0]["page"]
            s.check("Left turns back", page == 1, "page {}".format(page))
        control.press("Back")
        tree = s.wait_screen("diagnostics")
        s.check("Back closes the report", tree["stack"] == ["home", "diagnostics"], "stack {}".format(tree["stack"]))
        tree = s.close_to_home()
        s.check("Back closes diagnostics", tree["stack"] == ["home"], "stack {}".format(tree["stack"]))

        # Open and close diagnostics many times: dropped frames, memory, state.
        s.open_diagnostics_with_keys()
        s.close_to_home()
        time.sleep(0.5)
        before = control.stats()
        failures = 0
        for _ in range(args.cycles):
            if s.open_diagnostics_with_keys()["screen"] != "diagnostics":
                failures += 1
            if s.close_to_home()["screen"] != "home":
                failures += 1
        time.sleep(0.5)
        after = control.stats()
        summary["stats_before_cycles"] = before
        summary["stats_after_cycles"] = after
        print("  before: " + stats_line(before))
        print("  after:  " + stats_line(after))
        s.check("{} open/close cycles".format(args.cycles), failures == 0, "{} wrong screens".format(failures))
        # Frames the TV held (the app had them ready in time) are reported
        # but not held against the app.
        held = after.get("held_frames_total", 0) - before.get("held_frames_total", 0)
        slow = after["slow_frames_total"] - before["slow_frames_total"] - held
        frames = after["frames"] - before["frames"]
        s.check(
            "slow frames during the cycles",
            slow <= args.max_slow_frames,
            "{} of {} frames late by the app, slower than 1.5 intervals at {} Hz (allowed {}); {} held by the TV; max frame {} ms".format(
                slow, frames, after.get("presented_hz"), args.max_slow_frames, held, after["frame_max_ms_10s"]
            ),
        )
        if before["rss_kb"] is not None and after["rss_kb"] is not None:
            growth = after["rss_kb"] - before["rss_kb"]
            s.check(
                "memory growth during the cycles",
                growth <= args.max_rss_growth_kb,
                "{:+d} KB (allowed {} KB), peak {} KB".format(growth, args.max_rss_growth_kb, after["rss_peak_kb"]),
            )
        tree = control.tree()
        s.check("ends on the home screen", tree["stack"] == ["home"], "stack {}".format(tree["stack"]))

        # Back goes to the menu, then Back twice closes the app.
        if args.exit_at_end:
            control.screen("home")
            control.press("Back", pause=0.2)
            control.press("Back", pause=0.2)
            try:
                control.press("Back", pause=0.0)
            except (OSError, ControlError):
                pass  # the app may close before the answer is written
            gone = False
            deadline = time.monotonic() + 5.0
            while time.monotonic() < deadline and not gone:
                time.sleep(0.25)
                try:
                    socket.create_connection((args.host, args.port), timeout=1.0).close()
                except OSError:
                    gone = True
            s.check("Back twice in the menu closes the app", gone, "port {} {}".format(args.port, "closed" if gone else "still open"))
    except (OSError, ControlError, KeyError, ValueError) as e:
        s.check("scenario ran to the end", False, "{}: {}".format(type(e).__name__, e))
    finally:
        control.close()
    summary["seconds"] = round(time.time() - started, 1)
    summary["checks"] = s.checks
    summary["snapshots"] = s.snapshots
    summary["passed"] = all(c["ok"] for c in s.checks)
    with open(os.path.join(args.out, "summary.json"), "w") as f:
        json.dump(summary, f, indent=2, ensure_ascii=False)
    print("{}: {} of {} checks passed in {} s; {}".format(
        "PASSED" if summary["passed"] else "FAILED",
        sum(c["ok"] for c in s.checks),
        len(s.checks),
        summary["seconds"],
        os.path.join(args.out, "summary.json"),
    ))
    return 0 if summary["passed"] else 1


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--host", default="127.0.0.1", help="the TV's address, or 127.0.0.1 for a desktop build")
    p.add_argument("--port", type=int, default=PORT)
    p.add_argument("--code", help="the pairing code shown on the screen")
    p.add_argument("--code-file", help="read the code from this file (desktop: <data dir>/control-code)")
    p.add_argument("--tv-ssh", help="user@host of the TV's root SSH, to read the code file there")
    p.add_argument("--code-path", help="path of control-code on the TV (shown in diagnostics as the journal place)")
    p.add_argument("--tv-key", help="SSH key for the TV, e.g. native/.tv-access/id_ed25519")
    p.add_argument("--out", default="scenario-out", help="folder for snapshots and summary.json")
    p.add_argument("--cycles", type=int, default=10, help="how many times to open and close diagnostics")
    p.add_argument("--max-slow-frames", type=int, default=0, help="allowed slow frames during the cycles")
    p.add_argument("--max-rss-growth-kb", type=int, default=1024, help="allowed memory growth during the cycles")
    p.add_argument("--keep-running", dest="exit_at_end", action="store_false", help="do not close the app at the end")
    sys.exit(run(p.parse_args()))


if __name__ == "__main__":
    main()
