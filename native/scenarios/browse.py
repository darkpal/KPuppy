#!/usr/bin/env python3
"""Browsing scenario (stages 1 and 2): scrolls the home rows and a category
grid of a KPuppy Native test build over its control channel and checks the
focus and scroll positions, dropped frames, poster loading and memory
growth; then the pointer handing over to the keys, the channel rocker, Back
keeping a grid's place, and a filter with «Reset».

    # desktop, with the fake KinoPub server (scenarios/fake_kinopub.py):
    python3 scenarios/fake_kinopub.py --approve-after 1 &
    KPUPPY_API_BASE=http://127.0.0.1:8765 \\
        cargo run --release --features test-channel -- --windowed --size 1920x1080
    python3 scenarios/browse.py --code-file ~/.local/share/KPuppy/native/control-code \\
        --max-slow-frames 1000

The app must be signed in (on the TV the owner signs in once). Snapshots of
the TV show the owner's rows: they stay in the output folder on his
computer, which is not committed.

    # TV: code read over the TV's root SSH (native/README.md)
    python3 scenarios/browse.py --host <TV> --tv-ssh root@<TV> \\
        --tv-key native/.tv-access/id_ed25519 --code-path <journal folder>/control-code

Every phase reports the frames it took, how many were slower than one and a
half presentation intervals (a missed vsync) and the slowest frame. Slow
frames the TV held (the app had this frame and the one before ready within
half an interval, and the display gave the buffer back late) are reported
apart and do not fail the phase. The summary goes to <out>/summary.json with
the snapshots. Exit status: 0 if every check passed, 1 otherwise, 2 if the
app could not be reached.
"""

import argparse
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from kpuppy_control import PORT, Control, ControlError  # noqa: E402
from smoke import Scenario  # noqa: E402
from tv import TV  # noqa: E402

# The home screen's layout (native/src/browse.rs), base units: the focus
# goes to the fourth poster, then the row runs under it, until its last
# poster ends at the right margin.
ROW_LEFT = 144
CARD_STEP = 254
FOCUS_SLOT_X = ROW_LEFT + 3 * CARD_STEP
ROW_END_X = 1920 - 90 - 224


def near(x, want):
    """Springs come to rest on the pixel; the reply may catch the last ones."""
    return x is not None and abs(x - want) <= 3


def element(tree, role):
    return next((e for e in tree.get("elements", []) if e.get("role") == role), {})


class Browse(Scenario):
    def settle(self, timeout=3.0):
        """Waits until nothing moves on screen; returns the tree."""
        deadline = time.monotonic() + timeout
        tree = self.c.tree()
        while time.monotonic() < deadline:
            page = element(tree, "rows") or element(tree, "grid")
            if not page.get("moving"):
                break
            time.sleep(0.05)
            tree = self.c.tree()
        return tree

    def posters_idle(self, timeout=20.0):
        """Waits until every poster asked for is decoded and uploaded."""
        deadline = time.monotonic() + timeout
        stats = self.c.stats()
        while stats["posters"]["waiting"] > 0 and time.monotonic() < deadline:
            time.sleep(0.1)
            stats = self.c.stats()
        return stats

    def phase(self, name, presses, pause, allowed_slow):
        """Presses buttons at a pace and checks the frames of the phase."""
        time.sleep(0.3)
        before = self.c.stats()
        started = time.monotonic()
        for button in presses:
            self.c.press(button, pause=pause)
        tree = self.settle()
        time.sleep(0.3)
        after = self.c.stats()
        seconds = time.monotonic() - started
        frames = after["frames"] - before["frames"]
        # Frames the TV held (the app had them ready in time, the display
        # gave the buffer back late) are reported, not held against the app.
        held = after.get("held_frames_total", 0) - before.get("held_frames_total", 0)
        slow = after["slow_frames_total"] - before["slow_frames_total"] - held
        posters = after["posters"]
        result = {
            "phase": name,
            "presses": len(presses),
            "pause_s": pause,
            "seconds": round(seconds, 2),
            "frames": frames,
            "slow_frames": slow,
            "held_frames": held,
            "max_frame_ms_2s": after["frame_max_ms_2s"],
            "max_frame_ms_10s": after["frame_max_ms_10s"],
            "work_avg_ms_10s": after.get("work_avg_ms_10s"),
            "work_max_ms_10s": after.get("work_max_ms_10s"),
            "posters_decoded": posters["decoded"] - before["posters"]["decoded"],
            "posters_uploaded": posters["uploaded"] - before["posters"]["uploaded"],
            "texture_mb": round(posters["bytes"] / 1048576, 1),
            "rss_kb": after["rss_kb"],
        }
        self.phases.append(result)
        self.check(
            "no dropped frames: " + name,
            slow <= allowed_slow,
            "{} of {} frames late by the app (allowed {}), {} held by the TV, slowest {} ms, work {}/{} ms avg/max; {} posters decoded, {} MB of textures".format(
                slow,
                frames,
                allowed_slow,
                held,
                after["frame_max_ms_10s"],
                after.get("work_avg_ms_10s"),
                after.get("work_max_ms_10s"),
                result["posters_decoded"],
                result["texture_mb"],
            ),
        )
        return tree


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
    s = Browse(control, args.out)
    s.phases = []
    started = time.time()
    summary = {"host": args.host, "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(started))}
    slow = args.max_slow_frames
    try:
        info = control.info()
        summary["info"] = info
        control.screen("home")
        tree = s.wait_screen("home", timeout=20.0)
        s.check("home screen (signed in)", tree["stack"] == ["home"], "stack {}".format(tree["stack"]))
        deadline = time.monotonic() + 20.0
        while time.monotonic() < deadline and any(r["loading"] for r in element(tree, "rows").get("rows", [])):
            time.sleep(0.25)
            tree = control.tree()
        rows = element(tree, "rows").get("rows", [])
        s.check("home rows loaded", rows and not any(r["loading"] for r in rows), "{} rows: {}".format(len(rows), [r["items"] for r in rows]))
        stats = control.stats()
        deadline = time.monotonic() + 10.0
        while stats.get("presented_hz") is None and time.monotonic() < deadline:
            time.sleep(0.25)
            stats = control.stats()
        s.check("presentation rate measured", stats.get("presented_hz") is not None, "{} Hz".format(stats.get("presented_hz")))
        stats = s.posters_idle()
        p = stats["posters"]
        s.check(
            "first screen of posters loaded",
            p["waiting"] == 0 and p["textures"] >= 20 and p["failed"] == 0,
            "{} textures, {:.1f} MB, decode {:.1f} ms avg ({:.0f} max), upload {:.2f} ms avg ({:.1f} max)".format(
                p["textures"], p["bytes"] / 1048576, p["decode_ms_avg"], p["decode_ms_max"], p["upload_ms_avg"], p["upload_ms_max"]
            ),
        )
        s.snapshot("home", info)
        warm = control.stats()
        summary["stats_start"] = warm

        # Row 2 to its end and back, one card at a time; from the first row,
        # wherever another scenario has left the focus.
        for _ in range(element(s.settle(), "rows").get("row", 0)):
            control.press("Up", pause=0.3)
        first = element(s.settle(), "rows")
        control.press("Down", pause=0.3)
        tree = s.settle()
        rows = element(tree, "rows")
        s.check("Down moves to the next row", rows.get("row") == 1 and rows.get("column") == 0, json.dumps(rows)[:200])
        # What was begun needs no telling of what it is about.
        begun = first["rows"][0]["key"] == "categoryContinueWatching"
        s.check(
            "a story over the rows to choose from, none over «Continue watching»",
            first.get("story") is not begun and rows.get("story") is True,
            "{} then {}".format(first.get("story"), rows.get("story")),
        )
        n = next(r["items"] for i, r in enumerate(rows["rows"]) if i == 1)
        tree = s.phase("row: Right to the last card, 0.15 s apart", ["Right"] * (n - 1), 0.15, slow)
        rows = element(tree, "rows")
        s.check(
            "last card at the right margin",
            rows.get("column") == n - 1 and near(rows.get("card_x"), ROW_END_X),
            "column {} of {}, card at x {}".format(rows.get("column"), n, rows.get("card_x")),
        )
        s.snapshot("row-end", info)
        tree = s.phase("row: Left back to the first card", ["Left"] * (n - 1), 0.15, slow)
        rows = element(tree, "rows")
        s.check("first card at the row's edge", rows.get("column") == 0 and near(rows.get("card_x"), ROW_LEFT), "card at x {}".format(rows.get("card_x")))

        # Holding a key: presses faster than the row glides.
        far = min(20, n - 1 - 4)
        tree = s.phase("row: held Right, {} cards 0.05 s apart".format(far), ["Right"] * far, 0.05, slow)
        rows = element(tree, "rows")
        s.check("held Right lands in the slot", rows.get("column") == far and near(rows.get("card_x"), FOCUS_SLOT_X), "column {}, x {}".format(rows.get("column"), rows.get("card_x")))
        s.phase("row: held Left back", ["Left"] * far, 0.05, slow)

        # Rows down to the last and back up; each row keeps its column.
        control.press("Right", pause=0.2)
        control.press("Right", pause=0.2)
        row_count = len(rows["rows"])
        tree = s.phase("rows: Down to the last row", ["Down"] * (row_count - 2), 0.2, slow)
        rows = element(tree, "rows")
        s.check("reached the last row", rows.get("row") == row_count - 1, "row {}".format(rows.get("row")))
        s.snapshot("rows-bottom", info)
        tree = s.phase("rows: Up to the first row", ["Up"] * (row_count - 1), 0.2, slow)
        rows = element(tree, "rows")
        remembered = rows["rows"][1]["column"]
        s.check("rows remember their column", rows.get("row") == 0 and remembered == 2, "row 1 column {}".format(remembered))

        # A category grid.
        control.screen("movies")
        s.settle()
        s.posters_idle()
        s.snapshot("grid", info)
        tree = s.phase("grid: Down 30 rows", ["Down"] * 30, 0.15, slow)
        grid = element(tree, "grid")
        s.check("grid moved 30 rows down", grid.get("index") == 30 * grid.get("columns", 0), json.dumps(grid)[:200])
        s.snapshot("grid-row-30", info)
        tree = s.phase("grid: Up 30 rows", ["Up"] * 30, 0.15, slow)
        grid = element(tree, "grid")
        s.check("grid back at the top", grid.get("index") == 0 and grid.get("scroll_y") == 0, "index {}, scroll {}".format(grid.get("index"), grid.get("scroll_y")))
        s.phase("grid: held Down, 20 rows 0.05 s apart", ["Down"] * 20, 0.05, slow)
        s.phase("grid: held Right, 30 cards 0.05 s apart", ["Right"] * 30, 0.05, slow)

        # The menu: Left from the first column, the catalogue's pages, Series.
        control.screen("movies")
        tree = s.settle()
        grid = element(tree, "grid")
        index = grid.get("index", 0)
        columns = grid.get("columns", 6)
        for _ in range(index % columns):
            control.press("Left", pause=0.1)
        control.press("Left", pause=0.3)
        tree = control.tree()
        s.check("Left from the first column opens the menu", tree.get("focus") == "menu", "focus {}".format(tree.get("focus")))
        s.snapshot("menu", info)
        control.press("Right", pause=0.15)
        control.press("Down", pause=0.15)
        control.press("Ok", pause=0.3)
        tree = s.settle()
        grid = element(tree, "grid")
        s.check("OK in the menu opens Series", tree.get("screen") == "grid" and grid.get("section") == "series", "section {}".format(grid.get("section")))
        s.posters_idle()

        # Stage 2: the pointer hands the focus over to the keys.
        control.screen("home")
        tree = s.settle()
        rows = element(tree, "rows")
        target = rows["rows"][1]
        x = ROW_LEFT + 3 * CARD_STEP - target["scroll_x"] + 100
        y = target["y"] + 150
        control.call("POINTER {},{}".format(x - 300, y))
        control.call("POINTER {},{}".format(x, y))
        rows = element(control.tree(), "rows")
        s.check("the pointer takes the focus", rows.get("row") == 1 and rows.get("column") == 3, "row {}, column {}".format(rows.get("row"), rows.get("column")))
        before_x = rows.get("card_x")
        control.press("Down", pause=0.3)
        rows = element(s.settle(), "rows")
        s.check("Down after the pointer lands under it", rows.get("row") == 2 and abs(rows.get("card_x", 0) - before_x) < CARD_STEP / 2, "row {}, x {} (was {})".format(rows.get("row"), rows.get("card_x"), before_x))
        control.press("Right", pause=0.3)
        rows2 = element(s.settle(), "rows")
        s.check(
            "Right after the pointer does not jump",
            rows2.get("column") == rows.get("column") + 1
            and (near(rows2.get("card_x"), rows.get("card_x")) or near(rows2.get("card_x"), rows.get("card_x") + CARD_STEP)),
            "column {} → {}, x {} → {}".format(rows.get("column"), rows2.get("column"), rows.get("card_x"), rows2.get("card_x")),
        )
        control.call("POINTER {},{}".format(x + 12, y + 9))
        rows3 = element(control.tree(), "rows")
        s.check("a trembling pointer leaves the focus", rows3.get("column") == rows2.get("column") and rows3.get("row") == rows2.get("row"), "column {} → {}".format(rows2.get("column"), rows3.get("column")))

        # CH+ and CH−, and Back to the start of a grid.
        control.screen("movies")
        grid = element(s.settle(), "grid")
        start = grid.get("index", 0)
        columns = grid.get("columns", 6)
        control.press("ChannelDown", pause=0.3)
        grid = element(s.settle(), "grid")
        s.check("CH− (down arrow) pages the grid down", grid.get("index", 0) - start >= columns, "index {} → {}".format(start, grid.get("index")))
        control.press("ChannelDown", pause=0.3)
        control.press("ChannelDown", pause=0.3)
        deep = element(s.settle(), "grid")
        control.press("Back", pause=0.3)
        tree = control.tree()
        s.check("Back deep in a grid opens the menu", tree.get("focus") == "menu", "focus {}".format(tree.get("focus")))
        # Over the catalogue's pages back to the grid.
        control.press("Right", pause=0.2)
        control.press("Right", pause=0.3)
        grid = element(s.settle(), "grid")
        s.check("Right returns to the same card", grid.get("index") == deep.get("index") and grid.get("scroll_y") == deep.get("scroll_y"), "index {} → {}".format(deep.get("index"), grid.get("index")))
        control.press("ChannelUp", pause=0.3)
        grid = element(s.settle(), "grid")
        s.check("CH+ (up arrow) pages back up", grid.get("index", 0) < deep.get("index", 0), "index {} → {}".format(deep.get("index"), grid.get("index")))
        # Back keeps the grid's place now, so page up to the top before the
        # filters: as many CH+ presses as it takes (at most 40).
        control.screen("movies")
        grid, presses = element(control.tree(), "grid"), 0
        while grid.get("index", 0) >= grid.get("columns", 6) and presses < 40:
            control.press("ChannelUp", pause=0.15)
            grid, presses = element(control.tree(), "grid"), presses + 1
        grid = element(s.settle(), "grid")
        s.check("CH+ reaches the top row", grid.get("index", 99) < grid.get("columns", 6), "index {} after {} presses".format(grid.get("index"), presses))

        # A filter: quality 4K, then «Reset».
        control.press("Up", pause=0.3)
        grid = element(control.tree(), "grid")
        s.check("Up from the top row goes to the filters", grid.get("area") == "filters", "area {}".format(grid.get("area")))
        for _ in range(4 - grid.get("filter_focus", 0)):
            control.press("Right", pause=0.15)
        control.press("Ok", pause=0.3)
        grid = element(control.tree(), "grid")
        s.check("OK opens the quality list", (grid.get("dropdown") or {}).get("kind") == "Quality", json.dumps(grid.get("dropdown")))
        s.snapshot("filter-list", info)
        control.press("Down", pause=0.2)
        control.press("Ok", pause=0.3)
        deadline = time.monotonic() + 10.0
        grid = element(control.tree(), "grid")
        while grid.get("loading") and time.monotonic() < deadline:
            time.sleep(0.2)
            grid = element(control.tree(), "grid")
        s.check("4K only: the grid reloads", grid.get("filters_set", [])[4:5] == [True] and grid.get("items", 0) > 0 and grid.get("index") == 0, "{} of {} titles".format(grid.get("items"), grid.get("total_items")))
        s.posters_idle()
        s.snapshot("filter-4k", info)
        control.press("Up", pause=0.3)
        for _ in range(grid.get("chips", 8)):
            control.press("Right", pause=0.1)
        control.press("Ok", pause=0.3)
        grid = element(control.tree(), "grid")
        s.check("«Reset» clears the filters", not any(grid.get("filters_set", [True])), json.dumps(grid.get("filters_set")))
        control.screen("home")
        s.settle()
        time.sleep(1.0)
        end = s.posters_idle()
        summary["stats_end"] = end
        p = end["posters"]
        s.check(
            "posters within the texture budget",
            p["bytes"] <= args.texture_budget_mb * 1048576 and p["failed"] == 0,
            "{} textures, {:.1f} MB (budget {} MB), {} evicted, {} dropped, {} decoded, {} failed".format(
                p["textures"], p["bytes"] / 1048576, args.texture_budget_mb, p["evicted"], p["dropped"], p["decoded"], p["failed"]
            ),
        )
        summary["rss_growth_mb_whole_run"] = round((end["rss_kb"] - warm["rss_kb"]) / 1024, 1) if warm.get("rss_kb") else None
        # Once the texture budget is full, the same scrolling again must not
        # take more memory.
        control.screen("movies")
        s.settle()
        before = s.posters_idle()
        s.phase("repeat: grid Down 30 rows", ["Down"] * 30, 0.1, slow)
        s.phase("repeat: grid Up 30 rows", ["Up"] * 30, 0.1, slow)
        control.screen("home")
        s.settle()
        time.sleep(1.0)
        after = s.posters_idle()
        if before.get("rss_kb") and after.get("rss_kb"):
            growth = after["rss_kb"] - before["rss_kb"]
            s.check(
                "no memory growth when scrolling again",
                growth <= args.max_rss_growth_mb * 1024,
                "{:+.1f} MB (allowed {} MB), now {:.1f} MB, peak {:.1f} MB, {:+.1f} MB over the whole run".format(
                    growth / 1024,
                    args.max_rss_growth_mb,
                    after["rss_kb"] / 1024,
                    after["rss_peak_kb"] / 1024,
                    summary["rss_growth_mb_whole_run"] or 0,
                ),
            )
    except (OSError, ControlError, KeyError, ValueError, StopIteration) as e:
        s.check("scenario ran to the end", False, "{}: {}".format(type(e).__name__, e))
    finally:
        control.close()
    summary["seconds"] = round(time.time() - started, 1)
    summary["phases"] = s.phases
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
    p.add_argument("--max-slow-frames", type=int, default=0, help="allowed slow frames per phase (TV: 0)")
    p.add_argument("--max-rss-growth-mb", type=int, default=4, help="allowed memory growth when scrolling the grid again")
    p.add_argument("--texture-budget-mb", type=int, default=48)
    sys.exit(run(p.parse_args()))


if __name__ == "__main__":
    main()
