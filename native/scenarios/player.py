#!/usr/bin/env python3
"""Stage 4 scenario (native/SPEC.md): finds a film and a series, opens
their cards, plays them through the TV's media server and checks what the
stage promises: start, seek, quality, voice, subtitles, pause, saved
progress, «Continue» or «From the start», the seasons screen, CH+ and CH−,
the next episode card and the move to the next episode. It can also watch
whether the screensaver comes up while a series plays.

    # TV, with the made-up KinoPub of the test build (src/fake.rs): the app
    # is restarted once in that mode, and again normally at the end
    python3 scenarios/player.py --host <TV> --tv-ssh root@<TV> --tv-key <key> \\
        --code-path <app folder>/control-code --kinopub fake

    # TV, the owner's account: only titles rated above 0 and below 5 on
    # IMDb are opened and played (the owner's rule, 21 Dec 2026)
    python3 scenarios/player.py ... --kinopub real

    # desktop: KPUPPY_FAKE=1 cargo run --release --features test-channel
    python3 scenarios/player.py --host 127.0.0.1 \\
        --code-file ~/.local/share/KPuppy/native/control-code --kinopub fake

Before anything else on the TV it checks that no other app is in front
(the owner may be watching something) and that the TV has at least 500 MB
free; it stops if free memory falls below 300 MB. Snapshots and the
summary (<out>/summary.json) stay on the computer that runs it; the
summary holds no titles. Exit status: 0 if every check passed, 1
otherwise, 2 if the app could not be reached or a guard stopped the run.
"""

import argparse
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from kpuppy_control import PORT, Control, ControlError  # noqa: E402
from smoke import Scenario  # noqa: E402
from tv import APP_ID, TV  # noqa: E402

# Apps that may be in front when the run starts: this one, live TV, the
# home launcher, or nothing.
FREE_TO_USE = ("", APP_ID, "com.webos.app.livetv", "com.webos.app.home")
START_FREE_MB = 500
STOP_FREE_MB = 300
# The player's progress bar in 1920×1080 units (native/src/player_ui.rs).
BAR_LEFT, BAR_RIGHT, BAR_Y = 90, 1830, 865


class Stop(Exception):
    """A guard stopped the run."""


def element(tree, role):
    return next((e for e in tree.get("elements", []) if e.get("role") == role), {})


class PlayerRun(Scenario):
    def __init__(self, control, out, tv, real):
        super().__init__(control, out)
        self.tv = tv
        self.real = real
        self.memory = []
        self.tried = set()
        # The card last opened was checked: rated below 5 on IMDb.
        self.checked_card = False

    # ---- Guards ----

    def guard(self, where):
        if not self.tv:
            return
        free = self.tv.mem_available_mb()
        self.memory.append({"at": where, "free_mb": free})
        if free is not None and free < STOP_FREE_MB:
            raise Stop("{} MB free at {}: below {} MB".format(free, where, STOP_FREE_MB))

    # ---- Reading the app ----

    def player(self):
        return self.c.player().get("player") or {}

    def wait_player(self, test, timeout, what):
        deadline = time.monotonic() + timeout
        p = self.player()
        while not test(p) and time.monotonic() < deadline:
            time.sleep(0.2)
            p = self.player()
        return p

    def card(self):
        return element(self.c.tree(), "card")

    def wait_card(self, timeout=10.0):
        deadline = time.monotonic() + timeout
        c = self.card()
        while not (c.get("loaded") or c.get("failed")) and time.monotonic() < deadline:
            time.sleep(0.2)
            c = self.card()
        return c

    def press(self, button, pause=0.25):
        self.c.press(button, pause=pause)

    # ---- Finding a title ----

    def open_title(self, section, nth=0):
        """Opens a card of `section` (movies, series): in the owner's account
        one rated above 0 and below 5 on IMDb, else the first one, or the
        `nth` of them. Returns
        the card element, or None."""
        self.c.screen(section)
        deadline = time.monotonic() + 15.0
        grid = element(self.c.tree(), "grid")
        while (grid.get("loading") or not grid.get("items")) and time.monotonic() < deadline:
            time.sleep(0.3)
            grid = element(self.c.tree(), "grid")
        if not grid.get("items"):
            self.check(section + ": the grid loaded", False, json.dumps(grid)[:200])
            return None
        target = nth
        for _ in range(12):
            low = grid.get("imdb_below_5") or []
            if len(low) > nth:
                target = low[nth]
                break
            if not self.real:
                break
            # Further down: more pages load as the focus nears the end.
            columns = max(1, grid.get("columns", 1))
            for _ in range(max(1, grid["items"] // columns)):
                self.press("Down", pause=0.08)
            time.sleep(1.5)
            grid = element(self.c.tree(), "grid")
        else:
            low = []
        if self.real and not low:
            self.check(section + ": a title rated below 5 on IMDb", False, "none among {} titles".format(grid["items"]))
            return None
        columns = max(1, grid.get("columns", 1))
        index = grid.get("index", 0)
        row, col = divmod(index, columns)
        to_row, to_col = divmod(target, columns)
        for _ in range(abs(to_row - row)):
            self.press("Down" if to_row > row else "Up", pause=0.12)
        for _ in range(abs(to_col - col)):
            self.press("Right" if to_col > col else "Left", pause=0.12)
        time.sleep(0.4)
        grid = element(self.c.tree(), "grid")
        if grid.get("index") != target:
            self.check(section + ": focus on the chosen title", False, "index {} not {}".format(grid.get("index"), target))
            return None
        self.press("OK")
        card = self.wait_card()
        allowed = card.get("imdb_below_5") is True
        self.checked_card = allowed
        self.check(
            section + ": the card opened",
            card.get("loaded") and (allowed or not self.real),
            "IMDb below 5: {}".format(card.get("imdb_below_5")),
        )
        if self.real and not allowed:
            raise Stop("the opened card is not rated below 5 on IMDb")
        return card if card.get("loaded") else None

    def play_allowed(self):
        """In the owner's account: what plays must be a title rated below 5
        on IMDb: the card in front says so, or the seasons in front belong
        to the card that said so."""
        if not self.real:
            return
        tree = self.c.tree()
        if tree["screen"] == "card":
            ok = element(tree, "card").get("imdb_below_5") is True
        else:
            ok = tree["screen"] == "seasons" and tree["stack"][-2:] == ["card", "seasons"] and self.checked_card
        if not ok:
            raise Stop("refusing to play: not a title rated below 5 on IMDb")

    # ---- Phases ----

    def start_playing(self, label, focus_wait=1.0):
        """OK on «Watch» after the focus rested on it (fast start, proposal
        13); returns seconds to the first picture or None."""
        self.play_allowed()
        time.sleep(focus_wait)
        t0 = time.monotonic()
        self.press("OK", pause=0.05)
        p = self.wait_player(lambda p: p.get("phase") in ("playing", "failed"), 30.0, "playing")
        took = time.monotonic() - t0
        ok = p.get("phase") == "playing"
        self.check(label + ": playback started", ok, "{:.1f} s, {} {}".format(took, p.get("stream"), p.get("quality")))
        return took if ok else None

    def position_moves(self, label, seconds=3.0):
        # A start from a saved place first seeks there, which takes the
        # media server a few seconds.
        a = self.player().get("position", 0)
        p = self.wait_player(lambda p: p.get("position", 0) - a >= seconds * 0.5, seconds + 10.0, "moving")
        b = p.get("position", 0)
        return self.check(label + ": the position moves", b - a >= seconds * 0.5, "{:.1f} → {:.1f}".format(a, b))

    def seek_keys(self, label):
        p = self.player()
        before = p.get("position", 0)
        self.press("Right", pause=0.1)
        p = self.wait_player(lambda p: p.get("position", 0) >= before + 8, 6.0, "seek")
        self.check(label + ": → seeks 10 s ahead", p.get("position", 0) >= before + 8, "{:.0f} → {:.0f}".format(before, p.get("position", 0)))
        before = p.get("position", 0)
        self.press("Left", pause=0.1)
        p = self.wait_player(lambda p: p.get("position", 0) <= before - 6, 6.0, "seek back")
        self.check(label + ": ← seeks 10 s back", p.get("position", 0) <= before - 6, "{:.0f} → {:.0f}".format(before, p.get("position", 0)))

    def choose(self, label, key, field, panel):
        """Opens a panel with a colour key, moves one choice on and chooses."""
        p = self.player()
        before, position = p.get(field), p.get("position", 0)
        opened = False
        # The list opens on the current choice: one down, or up when that is
        # the last one (a voice remembered from an earlier run).
        for step in ("Down", "Up"):
            self.press(key, pause=0.5)
            opened = opened or self.player().get("panel") == panel
            self.press(step, pause=0.2)
            self.press("OK", pause=0.5)
            p = self.wait_player(lambda p: p.get("phase") == "playing" and p.get(field) != before, 15.0 if step == "Up" else 4.0, field)
            if p.get(field) != before:
                break
            if self.player().get("panel") not in (None, "none"):
                self.press("Back", pause=0.3)
        changed = p.get(field) != before
        near = abs(p.get("position", 0) - position) < 15
        self.check(
            "{}: {} changed in its panel".format(label, field),
            opened and changed and p.get("phase") == "playing" and near,
            "panel {}, {} → {}, position {:.0f} → {:.0f}".format(opened, before, p.get(field), position, p.get("position", 0)),
        )
        if self.player().get("panel") not in (None, "none"):
            self.press("Back", pause=0.3)
        return p

    def try_panels(self, label):
        """Quality, voice and subtitles, each once in the run, where the
        title has a choice."""
        p = self.player()
        if "quality" not in self.tried and p.get("qualities", 0) > 1:
            self.tried.add("quality")
            self.choose(label, "Red", "quality", "quality")
        if "audio" not in self.tried and p.get("audios", 0) > 1:
            self.tried.add("audio")
            p = self.choose(label, "Green", "audio", "audio")
            print("  {}: {} voices listed, the media server reports {} tracks ({})".format(label, p.get("audios"), p.get("tracks"), p.get("stream")))
            self.summary["audio_tracks"] = {"listed": p.get("audios"), "media_server": p.get("tracks"), "stream": p.get("stream")}
        if "subtitles" not in self.tried and p.get("subtitles"):
            self.tried.add("subtitles")
            self.subtitles(label)

    def subtitles(self, label):
        p = self.player()
        if not p.get("subtitles"):
            print("  {}: no subtitles".format(label))
            return
        self.press("Yellow", pause=0.5)
        self.press("Down", pause=0.2)
        self.press("OK", pause=0.3)
        p = self.wait_player(lambda p: p.get("subtitle") is not None and p.get("cues", 0) > 0, 10.0, "cues")
        self.check(label + ": subtitles on", p.get("subtitle") is not None and p.get("cues", 0) > 0, "{} cues".format(p.get("cues")))
        if self.player().get("panel") not in (None, "none"):
            self.press("Back", pause=0.3)

    def pause_screen(self, label):
        self.press("Pause", pause=0.3)
        p = self.wait_player(lambda p: p.get("phase") == "paused", 5.0, "paused")
        self.check(label + ": Pause pauses", p.get("phase") == "paused", p.get("phase"))
        p = self.wait_player(lambda p: p.get("pause_screen"), 8.0, "pause screen")
        self.check(label + ": the pause screen after 5 s", p.get("pause_screen") is True, "")
        self.snapshot("pause-screen", self.info)
        self.press("Play", pause=0.3)
        p = self.wait_player(lambda p: p.get("phase") == "playing", 8.0, "playing")
        self.check(label + ": Play goes on", p.get("phase") == "playing" and not p.get("pause_screen"), p.get("phase"))

    def away(self, label):
        """Another app comes to the front and takes the decoder (off the TV;
        on it the app only believes to be in the background): the film is
        there again, paused, when this one is back."""
        before = self.player().get("position", 0)
        self.c.call("AWAY")
        if not self.tv:
            self.c.call("LOSE 1")
        time.sleep(2.0)
        self.c.call("BACK")
        p = self.wait_player(lambda p: p.get("phase") == "paused", 12.0, "paused")
        self.check(
            label + ": back from another app, the film stands where it was",
            p.get("phase") == "paused" and abs(p.get("position", 0) - before) < 5,
            "{}, position {:.0f} → {:.0f}".format(p.get("phase"), before, p.get("position", 0)),
        )
        self.press("Play", pause=0.3)
        p = self.wait_player(lambda p: p.get("phase") == "playing", 8.0, "playing")
        self.check(label + ": and plays on", p.get("phase") == "playing", p.get("phase"))

    def info_box(self, label):
        self.press("0", pause=0.4)
        shown = self.player().get("info") is True
        if shown:
            self.snapshot("stream-info", self.info)
        self.press("0", pause=0.3)
        self.check(label + ": 0 shows and hides the stream details", shown and self.player().get("info") is False, "")

    def leave(self, label, screen):
        # Back first closes what is over the picture: the «Continue» prompt
        # of an episode that was started before, a panel, the next card.
        p = self.player()
        over = p.get("resume_prompt") or p.get("next_card") is not None or p.get("panel") not in (None, "none")
        if over:
            self.press("Back", pause=0.6)
        self.press("Back", pause=0.6)
        tree = self.wait_screen(screen, timeout=6.0)
        detail = "stack {}{}".format(tree["stack"], ", after closing what was over the picture" if over else "")
        return self.check(label + ": Back leaves the player", tree["screen"] == screen, detail)

    # ---- Only the start ----

    def start(self):
        """A film's start alone: how long to the picture, that it goes on,
        and Back (in the owner's account a title rated below 5 on IMDb)."""
        label = "start"
        if not self.open_title("movies"):
            return
        took = self.start_playing(label)
        if took is None:
            return
        self.summary["start_s"] = round(took, 1)
        self.guard("start playing")
        self.position_moves(label)
        self.leave(label, "card")

    # ---- A stream that its server does not give ----

    def refused(self):
        """The server that has the stream does not give it, as one did to a
        TV in Russia (23 December 2026). New addresses are asked for: once
        without a word, then by «Retry». Only with the made-up KinoPub, which
        names files on a server of the test build that answers as it is told."""
        label = "refused"
        if self.real:
            return
        left = lambda: (self.c.call("FAKE state").get("fake") or {}).get("refuse")
        # Media servers have words of their own for each of these; 200 is a
        # page in place of the playlist. Titles that the other parts did not
        # play: good addresses are kept a while.
        for section, status in (("docs", 403), ("concerts", 404), ("3d", 200)):
            name = "{} {}".format(label, status)
            self.c.call("FAKE refuse:1:{}".format(status))
            if self.open_title(section) and self.start_playing(name) is not None:
                self.check(name + ": new addresses are asked for without a word", left() == 0, "{} refusals left".format(left()))
                self.position_moves(name, seconds=2.0)
            self.leave(name, "card")
            self.press("Back", pause=0.5)
        self.c.call("FAKE refuse:1000:403")
        if not self.open_title("tvshows"):
            return
        time.sleep(1.0)
        t0 = time.monotonic()
        self.press("OK", pause=0.05)
        p = self.wait_player(lambda p: str(p.get("phase")).startswith("failed"), 30.0, "failed")
        self.check(label + ": it is told why", p.get("phase") == "failed-refused-403", "{} after {:.1f} s".format(p.get("phase"), time.monotonic() - t0))
        self.check(label + ": new addresses and the other servers were tried", left() == 996, "{} refusals left".format(left()))
        time.sleep(0.8)
        self.snapshot("refused", self.info)
        self.c.call("FAKE refuse:0")
        self.start_playing(label + ", «Retry»")
        self.leave(label, "card")
        self.press("Back", pause=0.5)

    def silent(self):
        """The server that has the stream does not answer: there is none, or
        it takes the connection and says nothing. Media servers wait long for
        such a one, or for ever; the page is to tell in three quarters of a
        minute, with a line on the screen of what is being tried."""
        label = "silent"
        if self.real:
            return
        for nth, (status, what) in enumerate(((1, "no server"), (0, "a silent server"))):
            name = "{}, {}".format(label, what)
            self.c.call("FAKE refuse:1000:{}".format(status))
            if not self.open_title("docs", nth + 1):
                return
            time.sleep(1.0)
            t0 = time.monotonic()
            self.press("OK", pause=0.05)
            if status == 0:
                p = self.wait_player(lambda p: p.get("trying"), 35.0, "another server")
                self.check(name + ": the screen tells that another is tried", bool(p.get("trying")), str(p.get("trying")))
                time.sleep(0.5)
                self.snapshot("silent-trying", self.info)
            # The server that has given films is asked twice, the two others
            # once each.
            p = self.wait_player(lambda p: str(p.get("phase")).startswith("failed"), 60.0, "failed")
            took = time.monotonic() - t0
            self.check(name + ": it is told", p.get("phase") == "failed-silent" and took < 48, "{} after {:.1f} s".format(p.get("phase"), took))
            time.sleep(0.8)
            self.snapshot("silent-{}".format(status), self.info)
            self.c.call("FAKE refuse:0")
            self.start_playing(name + ", «Retry»")
            self.leave(name, "card")
            self.press("Back", pause=0.5)

    def rough(self):
        """A poor network, like that of a viewer's TV (26 December 2026). A
        quality that does not come gives way to the one that played. A server
        that has given films and is silent for once is asked once more, and
        the device keeps it. From then on the film goes on while another
        quality is waited for. Requests to KinoPub itself that get no answer
        are sent once more (another viewer's TV, 30 December 2026); if that
        does not help, the page tells of the connection and has «Retry»."""
        label = "rough"
        if self.real:
            return
        state = lambda: self.c.call("FAKE state").get("fake") or {}
        had = state().get("server")
        if not self.open_title("concerts", 1) or self.start_playing(label) is None:
            return
        best = self.player().get("quality")
        # So that the server is known for one that gives films.
        self.position_moves(label, seconds=2.0)
        self.leave(label, "card")
        self.press("Back", pause=0.5)
        self.c.call("FAKE only:0:{}".format(best.rstrip("p")))

        def other():
            self.press("Red", pause=0.5)
            self.press("Down", pause=0.2)
            self.press("OK", pause=0.1)
            return time.monotonic()

        name = label + ", another quality"
        if self.open_title("3d", 1) and self.start_playing(name) is not None:
            time.sleep(1.0)
            place = self.player().get("position", 0)
            t0 = other()
            loading = self.wait_player(lambda p: p.get("phase") == "loading", 3.0, "loading").get("phase") == "loading"
            p = self.wait_player(lambda p: p.get("phase") != "loading", 25.0, "back")
            took = time.monotonic() - t0
            back = p.get("phase") == "playing" and p.get("quality") == best and abs(p.get("position", 0) - place) < 10
            self.check(name + ": what played comes back", loading and back and took < 18, "{} {} at {:.0f} s, was at {:.0f} s; {:.1f} s".format(p.get("phase"), p.get("quality"), p.get("position", 0), place, took))
            time.sleep(0.6)
            self.check(name + ": a line tells of it", self.player().get("note") == "kept", str(self.player().get("note")))
            self.snapshot("rough-kept", self.info)
        self.leave(name, "card")
        self.press("Back", pause=0.5)

        name = label + ", the server"
        self.c.call("FAKE refuse:1:0")
        if not self.open_title("concerts", 2):
            return
        time.sleep(1.0)
        # KinoPub itself is slow there, too: time to see the line.
        self.c.call("FAKE slow:2000")
        t0 = time.monotonic()
        self.press("OK", pause=0.05)
        p = self.wait_player(lambda p: p.get("once_more"), 20.0, "once more")
        self.check(name + ": it is asked once more", p.get("once_more") is True, "after {:.1f} s".format(time.monotonic() - t0))
        time.sleep(0.8)
        self.snapshot("rough-once-more", self.info)
        p = self.wait_player(lambda p: p.get("phase") == "playing", 10.0, "playing")
        self.c.call("FAKE slow:0")
        self.check(name + ": it gives the film", p.get("phase") == "playing" and state().get("server") == had, "{} after {:.1f} s, server {}".format(p.get("phase"), time.monotonic() - t0, state().get("server")))
        name = label + ", the film goes on"
        time.sleep(1.0)
        place, t0, seen = self.player().get("position", 0), other(), set()
        while time.monotonic() - t0 < 30 and "kept" not in seen:
            p = self.player()
            seen |= {p.get("phase"), p.get("note")}
            if p.get("note") == "coming" and "looked at" not in seen:
                seen.add("looked at")
                time.sleep(0.4)
                self.snapshot("rough-coming", self.info)
            time.sleep(0.2)
        took = time.monotonic() - t0
        went = self.player().get("position", 0) - place
        self.check(name + ": the new quality is waited for", {"coming", "kept"} <= seen, " ".join(sorted(str(x) for x in seen)))
        self.check(name + " meanwhile", "loading" not in seen and took - 3 < went < took + 3, "{:.1f} s of the film in {:.1f} s".format(went, took))
        self.c.call("FAKE only")
        self.c.call("FAKE refuse:0")
        self.leave(name, "card")
        self.press("Back", pause=0.5)

        # The first two that a card sends: the film's addresses and its place.
        name = label + ", lost requests"
        self.c.call("FAKE hang:2")
        if not self.open_title("docs", 6):
            return
        took = self.start_playing(name)
        self.check(name + ": they are sent once more", took is not None and took < 8 and state().get("hang") == 0, "{} s, {} left".format(took and round(took, 1), state().get("hang")))
        self.leave(name, "card")
        self.press("Back", pause=0.5)
        name = label + ", no answer"
        self.c.call("FAKE hang:1000")
        if not self.open_title("docs", 7):
            return
        time.sleep(1.0)
        t0 = time.monotonic()
        self.press("OK", pause=0.05)
        p = self.wait_player(lambda p: str(p.get("phase")).startswith("failed"), 30.0, "failed")
        took = time.monotonic() - t0
        self.check(name + ": the page tells of the connection", p.get("phase") == "failed-noconnection" and took < 22, "{} after {:.1f} s".format(p.get("phase"), took))
        time.sleep(0.8)
        self.snapshot("rough-no-answer", self.info)
        self.c.call("FAKE hang:0")
        self.start_playing(name + ", «Retry»")
        self.leave(name, "card")
        self.press("Back", pause=0.5)

    def servers(self):
        """The server of Kino.watch that the device is set to gives no video,
        another one does, as with two TVs in Russia (23 December 2026): the
        player finds it, and the device keeps it. If none does, the device
        keeps the one it had."""
        label = "servers"
        if self.real:
            return
        state = lambda: self.c.call("FAKE state").get("fake") or {}
        first = state().get("server")
        self.c.call("FAKE servers:403:{}".format(first))
        if self.open_title("docs", 3) and self.start_playing(label) is not None:
            time.sleep(0.5)
            found = state().get("server")
            self.check(label + ": another one is kept", found not in (None, first), "{} after {}".format(found, first))
            moved = self.player().get("moved")
            self.check(label + ": the screen tells of it", moved is True, str(moved))
            self.snapshot("servers", self.info)
            self.leave(label, "card")
            self.press("Back", pause=0.5)
            if self.open_title("docs", 4) and self.start_playing(label + ", the next film") is not None:
                self.check(label + ": the next film asks no other", state().get("server") == found, str(state().get("server")))
            self.leave(label, "card")
            self.press("Back", pause=0.5)
        had = state().get("server")
        self.c.call("FAKE servers:403:7:8:9")
        if not self.open_title("docs", 5):
            return
        time.sleep(1.0)
        t0 = time.monotonic()
        self.press("OK", pause=0.05)
        p = self.wait_player(lambda p: str(p.get("phase")).startswith("failed"), 40.0, "failed")
        self.check(label + ": none gives it", p.get("phase") == "failed-refused-403", "{} after {:.1f} s".format(p.get("phase"), time.monotonic() - t0))
        time.sleep(1.0)
        self.check(label + ": the device keeps the one it had", state().get("server") == had, "{} was {}".format(state().get("server"), had))
        self.snapshot("servers-none", self.info)
        self.c.call("FAKE servers:403")
        self.press("Back", pause=0.8)
        self.press("Back", pause=0.5)

    def account(self):
        """All servers refuse, as the subscription is not active: that is
        told instead of a search. Else the page tells of too many devices."""
        label = "account"
        if self.real:
            return
        state = lambda: self.c.call("FAKE state").get("fake") or {}
        for section, account, expected in (("concerts", "0:2", "failed-unpaid"), ("3d", "1:7", "failed-refused-403")):
            name = "{} {}".format(label, account)
            self.c.call("FAKE account:" + account)
            self.c.call("FAKE servers:403:7:8:9")
            had = state().get("server")
            if not self.open_title(section, 2):
                return
            time.sleep(1.0)
            t0 = time.monotonic()
            self.press("OK", pause=0.05)
            p = self.wait_player(lambda p: str(p.get("phase")).startswith("failed"), 40.0, "failed")
            took = time.monotonic() - t0
            self.check(name + ": it is told", p.get("phase") == expected and took < 10, "{} after {:.1f} s".format(p.get("phase"), took))
            time.sleep(1.0)
            self.snapshot("account-" + account.replace(":", "-"), self.info)
            self.check(name + ": the device keeps its server", state().get("server") == had, str(state().get("server")))
            self.c.call("FAKE servers:403")
            self.c.call("FAKE account:1:2")
            self.start_playing(name + ", «Retry»")
            self.leave(name, "card")
            self.press("Back", pause=0.5)

    # ---- The film ----

    def film(self):
        label = "film"
        if not self.open_title("movies"):
            return
        self.snapshot("film-card", self.info)
        took = self.start_playing(label)
        if took is None:
            return
        self.summary["film_start_s"] = round(took, 1)
        self.guard("film playing")
        self.snapshot("film-playing", self.info)
        self.position_moves(label)
        # The media server gives the buffer ahead in seconds (it once read
        # as milliseconds, so the bar and the info box showed none).
        buffered = self.player().get("buffered", 0)
        self.check(label + ": the buffer ahead is known", buffered >= 1.0, "{:.1f} s".format(buffered))
        time.sleep(6.0)
        self.check(label + ": the controls hide by themselves", self.player().get("controls") is False, "")
        self.seek_keys(label)
        self.try_panels(label)
        self.pause_screen(label)
        self.away(label)
        self.info_box(label)
        # Somewhere in the middle, so the place is kept.
        self.c.call("POINTER {},{}".format((BAR_LEFT + BAR_RIGHT) // 2, BAR_Y))
        self.c.call("CLICK")
        p = self.wait_player(lambda p: p.get("position", 0) > p.get("duration", 1) * 0.4, 8.0, "middle")
        place = p.get("position", 0)
        time.sleep(2.0)
        self.guard("film before leaving")
        if not self.leave(label, "card"):
            return
        # The card's button says where from and asks nothing; «From the
        # start» is the button beside it.
        time.sleep(1.0)
        buttons = self.card().get("buttons", [])
        self.check(label + ": the card offers the place and the start", self.card().get("position") and buttons[:2] == ["play", "from-start"], " ".join(buttons))
        took = self.start_playing(label + " again")
        if took is None:
            return
        p = self.player()
        self.check(
            label + ": continues from the place it was left",
            not p.get("resume_prompt") and abs(p.get("start", 0) - place) < 15,
            "start {} after leaving at {:.0f}".format(p.get("start"), place),
        )
        self.leave(label, "card")
        self.press("Right", pause=0.3)
        self.check(label + ": the focus is on «From the start»", self.card().get("focus") == "from-start", str(self.card().get("focus")))
        if self.start_playing(label + " from the start") is not None:
            p = self.player()
            self.check(label + ": «From the start»", p.get("position", 99) < 20 and p.get("start") == 0, "position {:.0f}".format(p.get("position", 0)))
            self.leave(label, "card")
        self.press("Back", pause=0.5)

    # ---- The series ----

    def series(self, screensaver_minutes):
        label = "series"
        card = self.open_title("series")
        if not card:
            return
        self.snapshot("series-card", self.info)
        # «Seasons» is right of «Watch».
        self.press("Right", pause=0.3)
        self.press("OK", pause=0.5)
        tree = self.wait_screen("seasons", timeout=8.0)
        seasons = element(tree, "seasons")
        self.check(label + ": the seasons screen", tree["screen"] == "seasons" and seasons.get("loaded"), json.dumps(seasons))
        self.snapshot("seasons", self.info)
        took = self.start_playing(label, focus_wait=0.3)
        if took is None:
            return
        self.guard("series playing")
        p = self.player()
        first = (p.get("season"), p.get("video"))
        if p.get("has_next"):
            self.press("ChannelUp", pause=0.5)
            p = self.wait_player(lambda p: (p.get("season"), p.get("video")) != first and p.get("phase") == "playing", 20.0, "CH+")
            self.check(label + ": CH+ plays the next episode", (p.get("season"), p.get("video")) != first, "{} → {}".format(first, (p.get("season"), p.get("video"))))
            self.press("ChannelDown", pause=0.5)
            p = self.wait_player(lambda p: (p.get("season"), p.get("video")) == first and p.get("phase") == "playing", 20.0, "CH−")
            self.check(label + ": CH− plays the previous one", (p.get("season"), p.get("video")) == first, "")
        self.try_panels(label)
        if screensaver_minutes > 0 and self.tv:
            self.screensaver(label, screensaver_minutes)
        # The last seconds: the next episode card, then the next episode.
        p = self.player()
        if p.get("has_next"):
            # 25 s before the end: the card comes 20 s before it.
            share = max(0.5, (p.get("duration", 0) - 25) / max(p.get("duration", 1), 1))
            self.c.call("POINTER {},{}".format(BAR_LEFT + int((BAR_RIGHT - BAR_LEFT) * share), BAR_Y))
            self.c.call("CLICK")
            p = self.wait_player(lambda p: p.get("next_card") is not None, 30.0, "next card")
            self.check(label + ": the next episode card", p.get("next_card") is not None, "position {:.0f} of {:.0f}".format(p.get("position", 0), p.get("duration", 0)))
            self.snapshot("next-card", self.info)
            here = (p.get("season"), p.get("video"))
            p = self.wait_player(lambda p: (p.get("season"), p.get("video")) != here and p.get("phase") == "playing", 40.0, "next episode")
            self.check(label + ": on to the next episode", (p.get("season"), p.get("video")) != here, "{} → {}".format(here, (p.get("season"), p.get("video"))))
        # An episode left in the middle, chosen from the list, asks where from.
        # (This one may be asking too: its place was saved by CH+ above.)
        if self.player().get("resume_prompt"):
            self.press("OK")
        time.sleep(1.0)  # the bar is out
        self.c.call("POINTER {},{}".format((BAR_LEFT + BAR_RIGHT) // 2, BAR_Y))
        self.c.call("CLICK")
        self.wait_player(lambda p: p.get("position", 0) > p.get("duration", 1) * 0.4, 8.0, "middle")
        time.sleep(1.5)
        self.guard("series before leaving")
        if self.leave(label, "seasons") and self.start_playing(label + " again") is not None:
            p = self.wait_player(lambda p: p.get("resume_prompt"), 3.0, "prompt")
            self.check(label + ": an episode from the list asks where from", p.get("resume_prompt") is True, "start {}".format(p.get("start")))
            self.snapshot("resume-prompt", self.info)
            self.press("Right", pause=0.2)
            self.press("OK", pause=1.0)
            p = self.player()
            self.check(label + ": «From the start» in the prompt", p.get("position", 999) < 20, "position {:.0f}".format(p.get("position", 0)))
            self.leave(label, "seasons")
        self.press("Back", pause=0.4)
        self.press("Back", pause=0.4)

    def screensaver(self, label, minutes):
        """Plays without a key for `minutes` and watches the app in front."""
        print("  {} min of playback without a key: watching for the screensaver".format(minutes), flush=True)
        seen = set()
        deadline = time.monotonic() + minutes * 60
        while time.monotonic() < deadline:
            time.sleep(20.0)
            seen.add(self.tv.foreground())
            self.guard("screensaver watch")
        p = self.player()
        others = sorted(a for a in seen if a != APP_ID)
        self.check(
            "{}: no screensaver in {} min of playback".format(label, minutes),
            not others and p.get("phase") == "playing",
            "in front: {}; {}".format(", ".join(sorted(seen)) or "-", p.get("phase")),
        )


def pair(args, tv, old_code=None, timeout=20.0):
    """Reads the code (a new one after a restart) and pairs."""
    deadline = time.monotonic() + timeout
    while True:
        code = args.code
        if not code and args.code_file:
            with open(os.path.expanduser(args.code_file)) as f:
                code = f.read().strip()
        if not code and tv and args.code_path:
            code = tv.read_app_file(args.code_path).strip()
        if code and code != old_code:
            try:
                control = Control(args.host, args.port)
                control.call("PING")
                control.pair(code)
                return control, code
            except (OSError, ControlError):
                if time.monotonic() > deadline:
                    raise
        elif time.monotonic() > deadline:
            raise ControlError("no new pairing code")
        time.sleep(1.0)


def run(args):
    os.makedirs(args.out, exist_ok=True)
    tv = TV(ssh=args.tv_ssh, identity=args.tv_key) if args.tv_ssh else None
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
        s = PlayerRun(control, args.out, tv, real=args.kinopub == "real")
        s.summary = summary
        s.info = control.info()
        summary["info"] = {k: s.info.get(k) for k in ("version", "package_version", "drawable")}
        s.guard("start")
        try:
            if "start" in args.parts:
                s.start()
            if "film" in args.parts:
                s.film()
            if "series" in args.parts:
                s.series(args.screensaver_minutes)
            if "refused" in args.parts:
                s.refused()
            if "rough" in args.parts:
                s.rough()
            if "silent" in args.parts:
                s.silent()
            if "servers" in args.parts:
                s.servers()
            if "account" in args.parts:
                s.account()
        except Stop as e:
            s.check("guard", False, str(e))
        except ControlError as e:
            s.check("control channel", False, str(e))
        for what in ("quality", "audio", "subtitles"):
            if what not in s.tried:
                print("  not tried: {} (no title with a choice)".format(what))
        summary["tried"] = sorted(s.tried)
        if args.kinopub == "fake":
            state = control.call("FAKE state").get("fake") or {}
            summary["fake"] = state
            if not args.parts <= {"rough", "silent", "servers", "account"}:
                s.check("progress reached KinoPub", state.get("marks", 0) > 0, "{} marks".format(state.get("marks")))
        summary["checks"] = s.checks
        summary["memory"] = s.memory
    finally:
        control.close()
        if restarted and tv:
            # Back to the owner's KinoPub (the made-up one lasts one launch),
            # or closed if it was not in front before the run.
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
    ap.add_argument("--parts", default="film,series")
    ap.add_argument("--screensaver-minutes", type=float, default=0.0)
    ap.add_argument("--out", default="player-out")
    args = ap.parse_args()
    args.parts = set(args.parts.split(","))
    sys.exit(run(args))


if __name__ == "__main__":
    main()
