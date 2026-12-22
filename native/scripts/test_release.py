#!/usr/bin/env python3
"""Tests of release.py: python3 scripts/test_release.py"""
import json
import tempfile
import unittest
from pathlib import Path

import release

FEED = Path(__file__).resolve().parents[2] / "homebrew" / "apps.json"


def folder(heading, version="1.2.3"):
    """A native/ with a changelog that begins with this heading."""
    native = Path(tempfile.mkdtemp())
    (native / "webos").mkdir()
    (native / "Cargo.toml").write_text('[package]\nname = "x"\nversion = "{}"\n'.format(version), "utf-8")
    (native / "CHANGELOG.md").write_text(
        "# Что нового\n\nВступление.\n\n## {}\n\nНовое.\n\n### Ещё\n\n- раз\n\n## 1.0.0 — вчера\n\nСтарое.\n".format(heading),
        "utf-8")
    (native / "webos" / "homebrew.json").write_text(json.dumps({"id": release.APP, "title": "T"}), "utf-8")
    return native


class Release(unittest.TestCase):
    def test_a_heading_with_the_version_asks_for_a_release(self):
        self.assertEqual(release.wanted(folder("1.2.3 — 22 декабря 2026")), "1.2.3")
        self.assertIsNone(release.wanted(folder("Следующая версия")))
        self.assertIsNone(release.wanted(folder("1.2.3")), "without a day it is not out")
        with self.assertRaises(SystemExit):
            release.wanted(folder("1.2.4 — 22 декабря 2026"))

    def test_the_notes_are_the_section_and_the_package(self):
        native, dist = folder("1.2.3 — сегодня"), Path(tempfile.mkdtemp())
        ipk = "com.kpuppy.native_1.2.3_arm.ipk"
        manifest = {"version": "1.2.3", "ipkUrl": ipk, "ipkHash": {"sha256": "ab" * 32}}
        (dist / "com.kpuppy.native.manifest.json").write_text(json.dumps(manifest), "utf-8")
        (dist / "SHA256SUMS").write_text("{}  {}\n{}  other\n".format("ab" * 32, ipk, "cd" * 32), "utf-8")
        text = release.notes(dist, native)
        self.assertTrue(text.startswith("Новое.\n\n### Ещё\n\n- раз\n\n**Как поставить.**"), text)
        self.assertIn("ab" * 32, text)
        self.assertNotIn("Старое", text)
        (dist / "SHA256SUMS").write_text("{}  {}\n".format("cd" * 32, ipk), "utf-8")
        with self.assertRaises(SystemExit):
            release.notes(dist, native)

    def test_the_feed_gets_this_app_and_keeps_the_others(self):
        native, before = folder("1.2.3 — сегодня"), FEED.read_text("utf-8")
        after = release.pointed(before, "1.2.3", native)
        one, two = json.loads(before)["packages"], json.loads(after)["packages"]
        self.assertEqual([p for p in one if p["id"] != release.APP], two[:-1])
        self.assertEqual(two[-1]["manifestUrl"], "https://github.com/darkpal/KPuppy/releases/download/"
                                                 "native-v1.2.3/com.kpuppy.native.manifest.json")
        # The web app's part of the file, letter by letter.
        web = before[:before.index('"id": "com.kpuppy.app"')] + before[before.index('"id": "com.kpuppy.app"'):].split("}")[0]
        self.assertTrue(after.startswith(web))
        self.assertEqual(release.pointed(after, "1.2.3", native), after, "twice is as good as once")
        self.assertIn("/native-v1.10.0/", release.pointed(after, "1.10.0", native))
        with self.assertRaises(SystemExit):
            release.pointed(after, "1.2.2", native)

    def test_the_repository_is_ready_for_one(self):
        entry = json.loads((release.NATIVE / "webos" / "homebrew.json").read_text("utf-8"))
        self.assertEqual(sorted(entry), ["iconUri", "id", "shortDescription", "title"])
        self.assertEqual(entry["id"], release.APP)
        heading, text = release.latest()
        # Right after a release there is nothing to tell of the next one yet.
        self.assertTrue(text or heading == "Следующая версия")
        release.wanted()


if __name__ == "__main__":
    unittest.main()
