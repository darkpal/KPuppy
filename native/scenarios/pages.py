#!/usr/bin/env python3
"""Stage 5 scenario (native/SPEC.md): the side menu's pages — «I'm
watching», history, bookmarks, collections, search with the on-screen
keyboard and a person's search from a card, settings, live TV — and the
TV's own keyboard for voice input (proposal 16).

    # TV, with the made-up KinoPub of the test build (src/fake.rs): the app
    # is restarted once in that mode, and again normally at the end
    python3 scenarios/pages.py --host <TV> --tv-ssh root@<TV> --tv-key <key> \\
        --code-path <app folder>/control-code --kinopub fake

    # TV, the owner's account: pages are only looked at — nothing is
    # removed, created, changed or played
    python3 scenarios/pages.py ... --kinopub real

    # … and, only with the owner's leave, one live channel (by its place
    # on the page) watched for a while: how far the media server gets,
    # each second; no names, no addresses
    python3 scenarios/pages.py ... --kinopub real --parts live --play-live 0

    # desktop: KPUPPY_FAKE=1 cargo run --release --features test-channel
    python3 scenarios/pages.py --host 127.0.0.1 \\
        --code-file ~/.local/share/KPuppy/native/control-code --kinopub fake

--parts picks some of: menu, genre, watching, history, bookmarks, collections, search,
settings, newer, live, voice, moves (all by default), and tvplayer — only when
named, with the owner's leave: «Native (webOS)» in the settings hands a made-up
film to the TV's «Photo & Video» app, which is closed after. The same
guards as player.py: no
other app in front, 500 MB free to start, a stop below 300 MB. Snapshots,
the TV's screen pictures and summary.json (no titles, no search words)
stay on the computer that runs it. Exit status: 0 if every check passed, 1
otherwise, 2 if the app could not be reached or a guard stopped the run.
"""

import argparse
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from kpuppy_control import PORT, ControlError  # noqa: E402
from player import FREE_TO_USE, START_FREE_MB, STOP_FREE_MB, Stop, element, pair  # noqa: E402
from smoke import Scenario  # noqa: E402
from tv import APP_ID, TV, TV_PLAYER  # noqa: E402

PARTS = ("menu", "genre", "watching", "history", "bookmarks", "collections", "search", "settings", "newer", "live", "voice", "moves", "tvplayer")
# tvplayer opens another app: only when asked for by name.
DEFAULT_PARTS = PARTS[:-1]


class PagesRun(Scenario):
    def __init__(self, control, out, tv, real, app_dir):
        super().__init__(control, out)
        self.tv = tv
        self.real = real
        self.app_dir = app_dir
        self.memory = []
        # --play-live: a channel's place, and for how long.
        self.play_live = None
        self.live_seconds = 60.0
        self.extra = {}

    def guard(self, where):
        if not self.tv:
            return
        free = self.tv.mem_available_mb()
        self.memory.append({"at": where, "free_mb": free})
        if free is not None and free < STOP_FREE_MB:
            raise Stop("{} MB free at {}: below {} MB".format(free, where, STOP_FREE_MB))

    def press(self, button, times=1, pause=0.25):
        for _ in range(times):
            self.c.press(button, pause=pause)

    def page(self, role):
        return element(self.c.tree(), role)

    def wait(self, role, test, timeout=10.0):
        deadline = time.monotonic() + timeout
        e = self.page(role)
        while not test(e) and time.monotonic() < deadline:
            time.sleep(0.25)
            e = self.page(role)
        return e

    def fake(self):
        return (self.c.call("FAKE state").get("fake") or {}) if not self.real else {}

    def open(self, name, role, loaded):
        self.c.screen(name, pause=0.4)
        e = self.wait(role, loaded, timeout=15.0)
        tree = self.c.tree()
        self.check(name + ": the page opens", tree.get("focus") == name, "focus {}".format(tree.get("focus")))
        return e

    def picture(self, name):
        """The TV's whole screen (overlays included), else the app's frame."""
        path = os.path.join(self.out, name + (".jpg" if self.tv else ".png"))
        try:
            if self.tv and self.app_dir:
                size = self.tv.capture_screen(self.app_dir, path)
            else:
                size = self.c.snapshot(path)[2]
            self.check("picture " + name, size > 0, path)
        except (RuntimeError, ControlError) as e:
            self.check("picture " + name, False, str(e)[:200])

    # ---- Movements ----

    def move(self, name, keys, pause=0.9):
        """Presses the keys and counts the frames that came late on the way."""
        time.sleep(0.5)
        before = self.c.stats()
        for key in keys:
            self.c.press(key, pause=pause)
        after = self.c.stats()
        frames = after["frames"] - before["frames"]
        held = after["held_frames_total"] - before["held_frames_total"]
        late = after["slow_frames_total"] - before["slow_frames_total"] - held
        painted = after.get("overdraw_max")
        self.extra.setdefault("moves", []).append(
            {"name": name, "frames": frames, "late": late, "held": held, "painted": painted, "slowest_ms": after["frame_max_ms_2s"]}
        )
        # A computer without a video chip is late with every frame.
        self.check(
            "moves: " + name,
            late == 0 or not self.tv,
            "{} of {} frames late by the app, {} held by the TV, slowest {} ms, painted {} screens at most".format(
                late, frames, held, after["frame_max_ms_2s"], painted
            ),
        )

    def moves(self):
        """What moves in the interface, each thing three times: with the
        made-up KinoPub only."""
        if self.real:
            print("  only with --kinopub fake")
            return
        there_and_back = ["Ok", "Back"] * 3
        self.c.screen("home", pause=1.5)
        self.move("along a row", ["Right"] * 6 + ["Left"] * 6, pause=0.3)
        self.move("down the rows", ["Down", "Down", "Up", "Up"] * 2, pause=0.4)
        self.move("a card from the home screen", there_and_back)
        self.c.screen("movies", pause=1.5)
        self.move("a card from a grid", there_and_back)
        self.c.press("Ok", pause=1.2)
        self.move("the full information", ["Down", "Back"] * 3)
        self.c.press("Back", pause=1.0)
        self.c.press("Up", pause=0.6)
        self.move("the list of a filter", there_and_back)
        self.c.press("Up", pause=0.6)
        self.move("from tab to tab", ["Right", "Left"] * 3)
        self.c.press("Down", pause=0.6)
        self.c.screen("series", pause=1.5)
        self.c.press("Ok", pause=1.2)
        self.c.press("Right", pause=0.5)
        self.move("the episodes of a series", there_and_back)
        self.c.press("Ok", pause=1.2)
        self.move("from season to season", ["ChannelUp", "ChannelDown"] * 3)
        self.c.press("Back", pause=1.0)
        self.c.press("Back", pause=1.0)
        self.c.screen("collections", pause=2.0)
        self.move("a collection", there_and_back)
        self.c.press("Ok", pause=1.5)
        self.move("a collection sorted", ["Yellow"] * 4)
        self.c.press("Back", pause=1.0)
        self.move("the menu", ["Back", "Right"] * 3)
        self.c.screen("bookmarks", pause=2.0)
        self.move("a folder of bookmarks", there_and_back)
        self.move("a dialog", ["Red", "Back"] * 3)
        self.c.screen("history", pause=1.5)
        self.move("the history", there_and_back)
        self.c.press("Up", pause=0.6)
        self.move("the tabs of the history", ["Right", "Right", "Left", "Left"] * 2)

    # ---- Pages ----

    def menu(self):
        """Seven sections and the profile; a section's pages as tabs."""
        self.c.screen("home", pause=0.8)
        self.press("Left", times=2)
        self.check("menu: Left opens it", self.page("menu").get("open") is True)
        seen = [self.page("menu").get("focus")]
        for _ in range(7):
            self.press("Down")
            seen.append(self.page("menu").get("focus"))
        want = ["home", "search", "history", "catalog", "mine", "live", "settings", "profile"]
        self.check("menu: seven sections and the profile", seen == want, " ".join(map(str, seen)))
        self.press("Up", times=4)
        self.press("Right")
        e = self.page("menu")
        self.check("menu: Right goes to the section's pages", e.get("in_pages") and e.get("focus") == "catalog", str(e.get("page")))
        self.press("Down")
        page = self.page("menu").get("page")
        self.press("Ok", pause=1.0)
        e = self.page("menu")
        self.check("menu: OK opens the page", not e.get("open") and e.get("selected") == page, str(e.get("selected")))
        self.press("Up", times=3)
        self.check("tabs: Up from the page reaches them", self.page("menu").get("tabs") is True)
        self.press("Right", pause=0.8)
        e = self.page("menu")
        self.check("tabs: Right opens the neighbour", e.get("tabs") and e.get("selected") != page, str(e.get("selected")))
        self.snapshot("tabs", self.info)
        self.press("Down")
        self.check("tabs: Down returns to the page", self.page("menu").get("tabs") is False)

    def watching(self):
        e = self.open("watching", "watching", lambda e: not e.get("grid", {}).get("loading", True))
        g = e.get("grid", {})
        self.check("watching: loaded without errors", not g.get("failed"), json.dumps(g)[:160])
        if not self.real:
            self.check("watching: series with new episodes", g.get("items", 0) > 0, "{} cards".format(g.get("items")))
            # The owner's own lists are not photographed.
            self.snapshot("watching", self.info)
        self.press("Left")
        self.check("watching: Left opens the menu", self.c.tree().get("focus") == "menu")

    def genre(self):
        """A genre chosen on a card opens its catalogue, and Back brings the
        card back as it was, then the page it was opened from."""
        self.c.screen("home", pause=1.0)
        self.press("Down", pause=0.5)
        place = {k: self.page("rows").get(k) for k in ("row", "column")}
        self.press("Ok", pause=1.5)
        for _ in range(6):
            if self.page("card").get("focus") == "genres":
                break
            self.press("Down", pause=0.6)
        e = self.page("card")
        if not self.check("genre: the card's full information has some", e.get("focus") == "genres", str(e.get("focus"))):
            return
        self.press("Ok", pause=1.2)
        t = self.c.tree()
        self.check("genre: its catalogue opens", len(t.get("stack", [])) == 1, "stack {}".format(t.get("stack")))
        self.press("Back", pause=1.2)
        e = self.page("card")
        self.check("genre: Back returns to the card, to that genre", e.get("focus") == "genres" and e.get("expanded"), "")
        for _ in range(8):
            if self.c.tree().get("focus") == "home":
                break
            self.press("Back", pause=0.6)
        now = {k: self.page("rows").get(k) for k in ("row", "column")}
        self.check("genre: and then to the place of the home screen", now == place, "{} → {}".format(place, now))

    def history(self):
        """One feed by days; the tabs leave the series or the films of it."""
        e = self.open("history", "history", lambda e: not e.get("loading", True))
        self.check("history: loaded without errors", not e.get("failed"), "")
        total, series, films = e.get("grid", {}).get("items", 0), e.get("series", 0), e.get("films", 0)
        self.check("history: series and films in one feed", total == series + films and (total > 0 or self.real), "{} = {} + {}".format(total, series, films))
        if total == 0:
            return
        self.check("history: by days", e.get("days", 0) > 0, "{} days".format(e.get("days")))
        if not self.real:
            self.snapshot("history", self.info)
            before = self.fake().get("history_cleared", 0)
            self.press("Red", pause=0.8)
            after = self.page("history")
            left = after.get("grid", {}).get("items", 0), after.get("series", 0) + after.get("films", 0)
            self.check(
                "history: Red removes the title",
                self.fake().get("history_cleared", 0) == before + 1 and left == (total - 1, total - 1),
                "{} → {}".format(total, left[0]),
            )
        # Down a row and back: the tabs are above the first one.
        self.press("Down", pause=0.6)
        down = self.page("history").get("grid", {}).get("index", 0)
        self.check("history: Down goes to the next row", down > 0, "title {}".format(down))
        self.press("Up", times=2)
        self.press("Right", pause=0.8)
        e = self.page("history")
        self.check("history: the second tab has the series", e.get("part") == "series" and e["grid"]["items"] == e.get("series"), str(e.get("part")))
        self.press("Right", pause=0.8)
        e = self.page("history")
        self.check("history: the third one the films", e.get("part") == "films" and e["grid"]["items"] == e.get("films"), str(e.get("part")))
        if not self.real:
            self.snapshot("history-films", self.info)
        self.press("Left", times=2, pause=0.6)
        self.press("Down")
        e = self.page("history")
        self.check("history: and back to all of it", e.get("part") == "all" and e["grid"]["items"] >= e.get("films", 0), str(e.get("part")))

    def bookmarks(self):
        e = self.open("bookmarks", "bookmarks", lambda e: not e.get("loading", True))
        self.check("bookmarks: folders loaded", not e.get("failed"), "{} folders".format(e.get("folders")))
        if not self.real:
            self.snapshot("bookmarks", self.info)
        folders = e.get("folders", 0)
        if folders > 0:
            self.press("Ok", pause=1.0)
            e = self.wait("bookmarks", lambda e: not e.get("grid", {}).get("loading", True))
            self.check("bookmarks: a folder opens", e.get("open") is True, json.dumps(e.get("grid"))[:160])
            self.press("Back")
            self.check("bookmarks: Back returns to the folders", self.page("bookmarks").get("open") is False)
        if self.real:
            return
        # A folder made and deleted (the made-up KinoPub only).
        self.press("Down", times=folders)
        self.press("Ok", pause=0.5)
        e = self.page("bookmarks")
        self.check("bookmarks: «Create folder» asks for a name", (e.get("dialog") or {}).get("kind") == "create")
        self.press("Ok")
        self.check(
            "bookmarks: the name takes the on-screen keyboard",
            (self.page("bookmarks").get("dialog") or {}).get("keyboard") is not None,
        )
        self.press("Back")
        self.press("Right", times=2)
        self.press("Ok", pause=1.0)
        state = self.fake()
        self.check("bookmarks: the folder is made", state.get("folders") == folders + 1, "{}".format(state.get("folders")))
        e = self.wait("bookmarks", lambda e: e.get("folders") == folders + 1)
        self.press("Up", times=max(0, e.get("index", 0) - folders))
        self.press("Red", pause=0.4)
        self.check("bookmarks: Red asks to delete", (self.page("bookmarks").get("dialog") or {}).get("kind") == "delete")
        self.press("Ok", pause=1.0)
        self.check("bookmarks: the folder is deleted", self.fake().get("folders") == folders)

    def collections(self):
        e = self.open("collections", "collections", lambda e: not e.get("loading", True))
        self.check("collections: loaded", e.get("items", 0) > 0 and not e.get("failed"), "{}".format(e.get("items")))
        self.snapshot("collections", self.info)
        if not e.get("items"):
            return
        self.press("Ok", pause=1.0)
        e = self.wait("collections", lambda e: not e.get("grid", {}).get("loading", True))
        self.check("collections: one opens with titles", e.get("open") and e.get("grid", {}).get("items", 0) > 0)
        self.press("Yellow")
        self.check("collections: yellow sorts by year", self.page("collections").get("sort") == "Year")
        self.snapshot("collection", self.info)
        self.press("Back")
        e = self.page("collections")
        self.check("collections: Back returns to the list", e.get("open") is False)
        if not self.real:
            self.press("Red", pause=2.0)
            e = self.wait("collections", lambda e: not e.get("has_more"), timeout=10.0)
            self.check("collections: red loads all and sorts", not e.get("has_more"), "{}".format(e.get("items")))

    def search(self):
        e = self.open("search", "search", lambda e: e.get("types", 0) > 0)
        self.check("search: the type filter's list arrived", e.get("types", 0) > 0, "{} types".format(e.get("types")))
        self.check("search: the keyboard has the focus", e.get("area") == "query" and e.get("keyboard", "").startswith("key"))
        # «ма» (or «ma») typed on the on-screen keyboard; the search follows.
        m_column = {"EN": 1, "UK": 5}.get(e.get("layout"), 2)
        self.press("Down")
        self.press("Right", times=m_column)
        self.press("Ok")
        self.press("Up")
        self.press("Left", times=m_column)
        self.press("Ok", pause=1.2)
        e = self.wait("search", lambda e: e.get("searched") and not e.get("searching"))
        self.check("search: two letters search", e.get("query_chars") == 2 and e.get("searched"), "")
        self.snapshot("search", self.info)
        self.press("Down", times=5)
        e = self.page("search")
        items = e.get("grid", {}).get("items", 0)
        self.check("search: Down past the keyboard reaches the results", e.get("area") in ("results", "query"))
        if self.real or items == 0 or e.get("area") != "results":
            return
        self.press("Ok", pause=1.0)
        card = self.wait("card", lambda c: c.get("loaded") or c.get("failed"))
        self.check("search: a result opens its card", card.get("loaded") is True)
        # The people of the card, its two directors first: a search over the
        # card.
        for _ in range(4):
            if self.page("card").get("focus") == "cast":
                break
            self.press("Down", pause=0.6)
        for field in ("director", "actor"):
            if self.page("card").get("focus") != "cast":
                break
            self.press("Ok", pause=1.2)
            e = self.wait("search", lambda e: e.get("searched"))
            self.check(
                "search: the {} of the card is searched for".format(field),
                e.get("over_card") and e.get("field") == field and e.get("grid", {}).get("items", 0) > 0,
                json.dumps({k: e.get(k) for k in ("over_card", "field", "area")}),
            )
            self.snapshot("search-" + field, self.info)
            self.press("Back", pause=0.6)
            self.check("search: Back returns to the card", self.c.tree().get("screen") == "card")
            self.press("Right", times=2)
        # Back from the full information, then from the card.
        self.press("Back", pause=0.6)
        self.press("Back", times=2, pause=0.5)
        self.check("search: and Back again to the search", self.c.tree().get("focus") == "search")
        # What was searched for waits beside the empty keyboard, on this TV only.
        self.c.screen("home", pause=0.4)
        self.c.screen("search", pause=0.6)
        self.check("search: the search is remembered", self.page("search").get("recent", 0) > 0)

    def settings(self):
        e = self.open("settings", "settings", lambda e: not e.get("loading", True))
        self.check("settings: the device's settings arrived", e.get("device") is True)
        rows = {r["name"]: r["value"] for r in e.get("rows", [])}
        self.check("settings: both columns", "support4k" in rows and "language" in rows, ", ".join(rows)[:200])
        self.snapshot("settings", self.info)
        if self.real:
            return
        self.to_row("support4k")
        before = list(self.fake().get("device_toggles", []))
        self.press("Ok", pause=0.8)
        after = list(self.fake().get("device_toggles", []))
        self.check("settings: 4K is saved on the server at once", before[:1] != after[:1], "{} → {}".format(before, after))
        self.press("Ok", pause=0.8)
        self.check("settings: and back", list(self.fake().get("device_toggles", [])) == before)
        # The server list.
        self.to_row("server")
        self.press("Ok", pause=0.4)
        e = self.page("settings")
        self.check("settings: the server list opens", (e.get("dropdown") or {}).get("row") == "server")
        server = self.fake().get("server")
        self.press("Down")
        self.press("Ok", pause=0.8)
        self.check("settings: another server is saved", self.fake().get("server") != server)
        # The list opens on the chosen one: Up to the first again.
        self.press("Ok", pause=0.3)
        self.press("Up")
        self.press("Ok", pause=0.8)
        self.check("settings: and the first one again", self.fake().get("server") == server)
        # «Continue watching» off hides the home row; on again.
        self.to_row("continue")
        self.press("Ok", pause=0.5)
        self.c.screen("home", pause=0.8)
        rows = element(self.c.tree(), "rows").get("rows", [])
        self.check(
            "settings: «Continue watching» off hides its row",
            not any(r.get("key") == "categoryContinueWatching" for r in rows),
            ", ".join(r.get("key", "") for r in rows)[:200],
        )
        self.c.screen("settings", pause=0.8)
        self.to_row("continue")
        self.press("Ok", pause=0.5)
        # The menu kept open: a picture, then back.
        self.to_row("pin")
        self.press("Ok", pause=0.6)
        self.check("settings: the menu stays open", self.row_value("pin") is True, str(self.row_value("pin")))
        self.snapshot("settings-pinned", self.info)
        self.press("Ok", pause=0.4)
        self.c.screen("home", pause=0.8)
        rows = element(self.c.tree(), "rows").get("rows", [])
        self.check(
            "settings: «Continue watching» is back",
            any(r.get("key") == "categoryContinueWatching" for r in rows),
            "",
        )
        # A report: to a stand-in for Sentry, which answers after a moment.
        self.c.screen("settings", pause=0.8)
        self.to_row("crashes")
        self.press("Ok", pause=0.4)
        self.check("settings: crashes can be kept quiet", self.row_value("crashes") is False)
        self.press("Ok", pause=0.4)
        self.to_row("report")
        self.press("Ok", pause=0.3)
        report = self.page("settings").get("report") or {}
        self.check("settings: a report is on its way", report.get("state") == "going", str(report))
        time.sleep(1.6)
        report = self.page("settings").get("report") or {}
        self.check(
            "settings: it is sent and its number shows",
            report.get("state") == "sent" and len(report.get("id", "")) == 6 and self.row_value("report") == report["id"],
            str(report),
        )
        self.snapshot("settings-report", self.info)

    def newer(self):
        """A newer version in the list of Homebrew Channel (src/newest.rs):
        one message a day on the home screen, a dot at the settings in the
        menu, the first line of the settings. On a TV Homebrew Channel is
        not opened: it is another app."""
        if self.real:
            return
        said = lambda: element(self.c.tree(), "toast").get("text") or ""
        marked = lambda e: e.get("newer") is True
        quiet = lambda e: e.get("newer") is False
        self.c.screen("home", pause=0.8)
        self.check("newer: this version is the newest", quiet(self.page("menu")) and not said(), said())
        self.c.screen("movies", pause=0.4)
        self.c.call("FAKE newest:0:99:0")
        self.check("newer: the settings are marked in the menu", marked(self.wait("menu", marked)))
        time.sleep(0.5)
        self.check("newer: no message but on the home screen", "0.99.0" not in said(), said())
        self.c.screen("home", pause=0.8)
        self.wait("toast", lambda e: e.get("text"), timeout=3.0)
        self.check("newer: the home screen tells of it", "0.99.0" in said(), said())
        self.picture("newer-home")
        self.wait("toast", lambda e: not e.get("text"))
        self.c.screen("movies", pause=0.6)
        self.c.screen("home", pause=1.2)
        self.check("newer: once a day", not said() and marked(self.page("menu")), said())
        e = self.open("settings", "settings", lambda e: not e.get("loading", True))
        self.check("newer: the settings begin with it", e.get("focus") == "update" and self.row_value("update") == "0.99.0")
        self.picture("newer-settings")
        if not self.tv:
            self.press("Ok", pause=0.4)
            self.check("newer: without Homebrew Channel, where else to get it", "github.com/darkpal/KPuppy" in said(), said())
        self.to_row("newer")
        self.press("Ok", pause=0.4)
        e = self.page("settings")
        self.check(
            "newer: switched off, there is no trace of it",
            quiet(self.page("menu")) and self.row_value("update") is None and e.get("focus") == "newer",
            "focus {}".format(e.get("focus")),
        )
        self.press("Ok", pause=0.4)
        e = self.page("settings")
        self.check("newer: and on again", marked(self.page("menu")) and e.get("focus") == "newer", "focus {}".format(e.get("focus")))
        self.c.call("FAKE newest")
        self.check("newer: updated, nothing is said", quiet(self.wait("menu", quiet)) and self.row_value("update") is None)

    def live(self):
        e = self.open("livetv", "livetv", lambda e: not e.get("loading", True))
        self.check("live TV: channels", e.get("channels", 0) > 0 and not e.get("failed"), "{}".format(e.get("channels")))
        self.snapshot("livetv", self.info)
        if self.real:
            if self.play_live is not None and e.get("channels"):
                self.watch_channel(self.play_live, self.live_seconds)
            return
        if not e.get("channels"):
            return
        # The made-up channels: a film as a channel (third). The public
        # test live stream (first) loads but never starts in the TV's media
        # server, while KinoPub's channels do (21 December 2026): live
        # playback is checked in the owner's account, with --play-live.
        self.play_channel(2, "a film as a channel plays", "live-film")

    def play_channel(self, index, what, picture):
        self.guard("before " + picture)
        e = self.page("livetv")
        self.press("Left" if e.get("index", 0) > index else "Right", times=abs(e.get("index", 0) - index))
        self.press("Ok", pause=1.0)
        deadline = time.monotonic() + 20.0
        p = self.c.player().get("player") or {}
        while p.get("phase") not in ("playing", "paused") and not str(p.get("phase", "")).startswith("failed"):
            if time.monotonic() > deadline:
                break
            time.sleep(0.5)
            p = self.c.player().get("player") or {}
        self.check("live TV: " + what, p.get("phase") == "playing", "phase {}".format(p.get("phase")))
        time.sleep(2.0)
        self.picture(picture)
        self.guard(picture)
        self.press("Back", pause=0.5)
        if self.c.tree().get("screen") == "player":
            self.press("Back", pause=0.5)
        self.check("live TV: Back returns to the channels", self.c.tree().get("focus") == "livetv")

    def watch_channel(self, index, seconds):
        """One channel of the owner's account (his leave): the player's
        phase, position and buffer each second, and the media server's
        first events (addresses taken out). Nothing names the channel."""
        self.guard("before the channel")
        e = self.page("livetv")
        self.press("Left" if e.get("index", 0) > index else "Right", times=abs(e.get("index", 0) - index))
        e = self.page("livetv")
        self.check("live TV: the channel's place", e.get("index") == index, "index {}".format(e.get("index")))
        t0 = time.monotonic()
        self.press("Ok", pause=0.2)
        samples = []
        started = None
        pictured = False
        p = {}
        while time.monotonic() - t0 < seconds:
            p = self.c.player().get("player") or {}
            t = round(time.monotonic() - t0, 1)
            samples.append({
                "t": t,
                "phase": p.get("phase"),
                "position": p.get("position"),
                "buffered": p.get("buffered"),
                "buffering": p.get("buffering"),
                "video": "{}x{}".format(p.get("video_width"), p.get("video_height")),
            })
            if p.get("phase") == "playing" and started is None:
                started = t
            if not p or str(p.get("phase", "")).startswith("failed"):
                break
            if not pictured and ((started is not None and t - started >= 8) or (started is None and t >= 25)):
                self.picture("live-channel")
                pictured = True
                self.guard("live channel")
            if started is None and t >= 30:
                break
            time.sleep(1.0)
        playing = [x for x in samples if x["phase"] == "playing"]
        moved = (playing[-1]["position"] or 0) - (playing[0]["position"] or 0) if len(playing) > 1 else 0
        span = playing[-1]["t"] - playing[0]["t"] if len(playing) > 1 else 0
        self.extra["live"] = {"index": index, "started_s": started, "samples": samples, "events": p.get("events")}
        last = samples[-1]["t"] if samples else 0
        self.check(
            "live TV: the channel plays",
            started is not None,
            "playing from {} s".format(started) if started is not None else "phase {} after {:.0f} s".format(p.get("phase"), last),
        )
        if started is not None:
            self.check("live TV: and goes on", span > 5 and moved >= span * 0.5, "{:.0f} s of picture in {:.0f} s".format(moved, span))
        self.press("Back", pause=0.5)
        if self.c.tree().get("screen") == "player":
            self.press("Back", pause=0.5)
        self.check("live TV: Back returns to the channels", self.c.tree().get("focus") == "livetv")

    def tvplayer(self):
        """«Native (webOS)» hands a made-up film to the TV's «Photo & Video»
        app, as the web app does (launchNativePlayer); it is closed after,
        the app comes back and the built-in player is chosen again."""
        if self.real or not self.tv:
            return
        self.open("settings", "settings", lambda e: not e.get("loading", True))
        before = self.row_value("player")
        self.to_row("player")
        self.check("TV player: the player's row", self.page("settings").get("focus") == "player")
        self.press("Ok", pause=0.4)
        self.press("Up")
        self.press("Ok", pause=0.6)
        chosen = self.row_value("player")
        self.check("TV player: «Native (webOS)» chosen", chosen != before and "webOS" in str(chosen), "{} → {}".format(before, chosen))
        self.c.screen("movies", pause=0.4)
        grid = self.wait("grid", lambda g: not g.get("loading", True) and g.get("items"), timeout=15.0)
        self.check("TV player: a made-up film", bool(grid.get("items")))
        self.press("Ok", pause=0.4)
        card = self.wait("card", lambda c: c.get("loaded"), timeout=15.0)
        self.check("TV player: its card", card.get("loaded") is True)
        self.guard("before the TV's player")
        time.sleep(1.0)
        self.press("Ok", pause=0.2)
        # While «Photo & Video» is in front only the TV is asked (the app
        # is in the background); it is closed whatever happens.
        opened = False
        front = ""
        try:
            deadline = time.monotonic() + 15.0
            while time.monotonic() < deadline:
                front = self.tv.foreground()
                if front == TV_PLAYER:
                    opened = True
                    break
                time.sleep(0.5)
            self.check("TV player: «Photo & Video» opens", opened, "front {}".format(front))
            if opened:
                time.sleep(8.0)
                self.picture("tv-player")
                self.guard("TV player")
                self.extra["tvplayer_front_after_8s"] = self.tv.foreground()
        finally:
            if opened or self.tv.foreground() == TV_PLAYER:
                self.tv.close_tv_player()
        deadline = time.monotonic() + 10.0
        while time.monotonic() < deadline:
            front = self.tv.foreground()
            if front not in (TV_PLAYER, ""):
                break
            time.sleep(0.5)
        self.extra["tvplayer_front_after_close"] = front
        if front != APP_ID:
            self.tv.launch()
            time.sleep(2.0)
            front = self.tv.foreground()
        self.check("TV player: the app is in front again", front == APP_ID, "front {}".format(front))
        tree = self.c.tree()
        self.check("TV player: the app's own player stayed shut", tree.get("screen") == "card", "screen {}".format(tree.get("screen")))
        self.open("settings", "settings", lambda e: not e.get("loading", True))
        self.to_row("player")
        self.press("Ok", pause=0.4)
        self.press("Down")
        self.press("Ok", pause=0.6)
        self.check("TV player: the built-in player again", self.row_value("player") == before, str(self.row_value("player")))

    def to_row(self, name):
        """Moves the focus of the settings to a line, wherever it is."""
        for way in ("Down", "Up"):
            for _ in range(24):
                at = self.page("settings")
                if at.get("focus") == name:
                    return True
                self.press(way, pause=0.12)
                after = self.page("settings")
                if (after.get("col"), after.get("row")) == (at.get("col"), at.get("row")):
                    break
        return False

    def row_value(self, name):
        rows = {r["name"]: r["value"] for r in self.page("settings").get("rows", [])}
        return rows.get(name)

    def voice(self):
        """The microphone key and the green one listen, the red one clears.
        The made-up KinoPub hears three letters without a microphone; with
        the real one the owner tries it himself."""
        self.open("search", "search", lambda e: e.get("types", 0) > 0)
        self.press("Down", times=4)
        self.press("Right", times=2)
        e = self.page("search")
        self.check("voice: the microphone key", e.get("keyboard") == "voice", "focus {}".format(e.get("keyboard")))
        if self.real:
            return
        self.press("Ok", pause=0.3)
        self.picture("voice-listens")
        heard = lambda e: e.get("searched") and not e.get("hearing") and e.get("query_chars") == 3
        e = self.wait("search", heard)
        self.check("voice: what was said is searched", bool(e and heard(e)), "")
        self.picture("voice-found")
        clear = lambda e: e.get("query_chars") == 0 and not e.get("searched") and e.get("area") == "query"
        self.press("Red", pause=0.6)
        self.check("search: the red key starts a new one from the results", clear(self.page("search")), "")
        self.press("Up", times=2)
        self.press("Ok", times=2, pause=0.1)
        self.press("Red", pause=0.4)
        self.check("search: the red key clears the words", clear(self.page("search")), "")
        self.press("Green", pause=0.3)
        e = self.wait("search", heard)
        self.check("voice: the green key from another key", bool(e and heard(e)), "")
        self.press("Red", pause=0.6)
        self.picture("voice-cleared")


def run(args):
    os.makedirs(args.out, exist_ok=True)
    tv = TV(ssh=args.tv_ssh, identity=args.tv_key) if args.tv_ssh else None
    app_dir = os.path.dirname(args.code_path) if args.code_path else None
    summary = {"kinopub": args.kinopub, "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
    if tv:
        front = tv.foreground()
        free = tv.mem_available_mb()
        summary["before"] = {"front": front, "free_mb": free}
        if front not in FREE_TO_USE:
            print("another app is in front ({}): not now".format(front), file=sys.stderr)
            return 2
        if free is not None and free < START_FREE_MB:
            print("{} MB free: below {} MB, not now".format(free, START_FREE_MB), file=sys.stderr)
            return 2
        if front != APP_ID:
            tv.launch()
            time.sleep(3.0)
    try:
        control, code = pair(args, tv)
    except (OSError, ControlError) as e:
        print("cannot reach or pair with the app: {}".format(e), file=sys.stderr)
        return 2
    restarted = False
    try:
        fake = control.call("FAKE state").get("fake")
        if args.kinopub == "fake" and fake is None:
            if not tv:
                print("start the desktop app with KPUPPY_FAKE=1", file=sys.stderr)
                return 2
            control.call("FAKE next")
            control.close()
            tv.close()
            time.sleep(2.0)
            tv.launch()
            restarted = True
            time.sleep(3.0)
            control, code = pair(args, tv, old_code=code)
            fake = control.call("FAKE state").get("fake")
        if (args.kinopub == "fake") != (fake is not None):
            print("the app is not in the asked KinoPub mode", file=sys.stderr)
            return 2
        s = PagesRun(control, args.out, tv, real=args.kinopub == "real", app_dir=app_dir)
        s.play_live = args.play_live
        s.live_seconds = args.live_seconds
        s.info = control.info()
        summary["info"] = {k: s.info.get(k) for k in ("version", "package_version", "drawable")}
        s.guard("start")
        try:
            for part in PARTS:
                if part in args.parts:
                    print("— " + part, flush=True)
                    getattr(s, part)()
                    s.guard(part)
        except Stop as e:
            s.check("guard", False, str(e))
        except ControlError as e:
            s.check("control channel", False, str(e))
        summary["checks"] = s.checks
        summary["memory"] = s.memory
        summary.update(s.extra)
        if args.kinopub == "fake":
            summary["fake"] = control.call("FAKE state").get("fake") or {}
    finally:
        control.close()
        if restarted and tv:
            tv.close()
            if summary.get("before", {}).get("front") == APP_ID:
                time.sleep(2.0)
                tv.launch()
    with open(os.path.join(args.out, "summary.json"), "w") as f:
        json.dump(summary, f, ensure_ascii=False, indent=2)
    failed = [c for c in summary.get("checks", []) if not c["ok"]]
    print("\n{} checks, {} failed".format(len(summary.get("checks", [])), len(failed)))
    return 0 if not failed else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", required=True)
    ap.add_argument("--port", type=int, default=PORT)
    ap.add_argument("--code")
    ap.add_argument("--code-file")
    ap.add_argument("--tv-ssh", help="root@<TV>: guards, restarts and the code over the TV's root SSH")
    ap.add_argument("--tv-key")
    ap.add_argument("--code-path", help="the app's control-code file on the TV")
    ap.add_argument("--kinopub", choices=("fake", "real"), default="fake")
    ap.add_argument("--parts", default=",".join(DEFAULT_PARTS))
    ap.add_argument("--play-live", type=int, help="the owner's account, with his leave: watch the channel at this place")
    ap.add_argument("--live-seconds", type=float, default=60.0)
    ap.add_argument("--out", default="pages-out")
    args = ap.parse_args()
    args.parts = set(args.parts.split(","))
    unknown = args.parts - set(PARTS)
    if unknown:
        ap.error("unknown parts: " + ", ".join(sorted(unknown)))
    sys.exit(run(args))


if __name__ == "__main__":
    main()
