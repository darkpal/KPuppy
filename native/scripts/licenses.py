#!/usr/bin/env python3
"""Writes the notices of the libraries inside the program: their licences ask
that every copy carries them. Goes into the package as licenses/THIRD-PARTY.txt.

    python3 scripts/licenses.py armv7-unknown-linux-gnueabi > THIRD-PARTY.txt
"""
import glob
import json
import os
import subprocess
import sys

# Whose files the licence texts of a crate are; the C libraries bring theirs
# in a folder of their own.
NAMES = ("LICENSE*", "LICENCE*", "COPYING*", "COPYRIGHT*", "NOTICE*", "PATENTS*")
FOLDERS = ("", "vendor", "vendor/*")
# Of a choice of licences one is enough: this one, if the crate offers it.
PREFERRED = "MIT"


def texts(folder):
    found = []
    for sub in FOLDERS:
        for name in NAMES:
            found += glob.glob(os.path.join(glob.escape(folder), sub, name))
    files = sorted({f for f in found if os.path.isfile(f)})
    mine = [f for f in files if os.path.dirname(f) == folder]
    if any(PREFERRED in os.path.basename(f).upper() for f in mine):
        others = [f for f in mine if PREFERRED not in os.path.basename(f).upper() and "APACHE" in os.path.basename(f).upper()]
        files = [f for f in files if f not in others]
    return files


def main():
    target = sys.argv[1]
    run = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target]
    data = json.loads(subprocess.run(run, check=True, stdout=subprocess.PIPE).stdout)
    packages = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    root = data["resolve"]["root"]
    # What the program is linked with: not the build scripts' and the
    # macros' own libraries.
    seen, todo = set(), [root]
    while todo:
        node = todo.pop()
        if node in seen or any("proc-macro" in t["kind"] for t in packages[node]["targets"]):
            continue
        seen.add(node)
        for dep in nodes[node]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    seen.discard(root)
    by_text, bare = {}, []
    for package in sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"])):
        name = "{} {}".format(package["name"], package["version"])
        files = texts(os.path.dirname(package["manifest_path"]))
        if not files:
            bare.append("{}: {}; {}".format(name, package["license"], ", ".join(package["authors"]) or package["repository"]))
        for f in files:
            with open(f, encoding="utf-8", errors="replace") as text:
                by_text.setdefault(text.read().strip(), []).append(name)
    if not by_text:
        sys.exit("no licence texts found")
    print("KPuppy Native contains these libraries. Their licences follow.")
    if bare:
        print("\nWithout a text of their own in the package they come in:\n")
        print("\n".join("  " + line for line in bare))
    for text, names in sorted(by_text.items(), key=lambda kv: kv[1][0]):
        print("\n" + "=" * 78 + "\n" + ", ".join(dict.fromkeys(names)) + "\n" + "-" * 78 + "\n" + text)


main()
