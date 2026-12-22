#!/usr/bin/env python3
"""The steps of a release that are not building it (native/README.md,
Releasing). Used by .github/workflows/native-release.yml:

    release.py version             the version to release, or nothing
    release.py notes <dist>        the text of the release on GitHub
    release.py feed <apps.json> <version>
                                   points the Homebrew Channel feed at it

A release is wanted when the first heading of CHANGELOG.md is the version of
Cargo.toml: "## 0.6.0 — 22 декабря 2026". While work goes on it is any other.
"""
import json
import re
import sys
from pathlib import Path

NATIVE = Path(__file__).resolve().parent.parent
APP = "com.kpuppy.native"
RELEASES = "https://github.com/darkpal/KPuppy/releases/download"


def cargo_version(native=NATIVE):
    return re.search(r'^version = "(\d+\.\d+\.\d+)"$', (native / "Cargo.toml").read_text("utf-8"), re.M).group(1)


def latest(native=NATIVE):
    """The first section of the changelog: its heading and its text."""
    parts = re.split(r"^## +(.+)$", (native / "CHANGELOG.md").read_text("utf-8"), maxsplit=2, flags=re.M)
    if len(parts) < 3:
        sys.exit("CHANGELOG.md has no section")
    return parts[1].strip(), parts[2].strip()


def wanted(native=NATIVE):
    """The version, if the changelog says that it is out."""
    heading = re.fullmatch(r"(\d+\.\d+\.\d+) — \S.*", latest(native)[0])
    if not heading:
        return None
    version = cargo_version(native)
    if heading.group(1) != version:
        sys.exit("CHANGELOG.md begins with {}, Cargo.toml says {}".format(heading.group(1), version))
    return version


def notes(dist, native=NATIVE):
    version = wanted(native)
    if version is None:
        sys.exit("CHANGELOG.md does not begin with a version")
    ipk = "{}_{}_arm.ipk".format(APP, version)
    sums = dict(reversed(line.split()) for line in (Path(dist) / "SHA256SUMS").read_text("utf-8").splitlines())
    manifest = json.loads((Path(dist) / (APP + ".manifest.json")).read_text("utf-8"))
    if (manifest["version"], manifest["ipkUrl"], manifest["ipkHash"]["sha256"]) != (version, ipk, sums[ipk]):
        sys.exit("the manifest is not about {}".format(ipk))
    return "\n".join([
        latest(native)[1],
        "",
        "**Как поставить.** Homebrew Channel → Settings → Add repository → `https://git.new/kpuppy`, затем "
        "KPuppy Native в списке. Кто уже ставил KPuppy, найдёт её там сразу. Подробнее — в "
        "[README](https://github.com/darkpal/KPuppy#kpuppy-native).",
        "",
        "Файл для ручной установки — `{}`, SHA-256 `{}`.".format(ipk, sums[ipk]),
        "",
    ])


def pointed(feed, version, native=NATIVE):
    """The text of the feed with this app at `version`; the rest as it was."""
    data = json.loads(feed)
    if json.dumps(data, indent=2) + "\n" != feed:
        sys.exit("the feed is not laid out as this script writes it: change it by hand")
    others = [p for p in data["packages"] if p["id"] != APP]
    entry = json.loads((native / "webos" / "homebrew.json").read_text("utf-8"))
    entry["manifestUrl"] = "{}/native-v{}/{}.manifest.json".format(RELEASES, version, APP)
    if entry["id"] != APP:
        sys.exit("webos/homebrew.json is about {}".format(entry["id"]))
    for package in data["packages"]:
        if package["id"] == APP:
            there = re.search(r"/native-v([\d.]+)/", package["manifestUrl"]).group(1)
            if [int(n) for n in there.split(".")] > [int(n) for n in version.split(".")]:
                sys.exit("the feed is at {} already".format(there))
    data["packages"] = others + [entry]
    return json.dumps(data, indent=2) + "\n"


def main(argv):
    if argv[:1] == ["version"] and len(argv) == 1:
        print(wanted() or "")
    elif argv[:1] == ["notes"] and len(argv) == 2:
        print(notes(argv[1]))
    elif argv[:1] == ["feed"] and len(argv) == 3:
        feed = Path(argv[1])
        text = pointed(feed.read_text("utf-8"), argv[2])
        feed.write_text(text, "utf-8")
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
