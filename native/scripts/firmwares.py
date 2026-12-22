#!/usr/bin/env python3
"""Whether the TVs' own libraries have what KPuppy Native needs, by version of
webOS: what the executable is linked with, and the functions that src/*.rs
look up by name, against the lists of libraries and symbols of real firmwares
that webosbrew keeps in dev-toolbox-cli. Reads files and runs nothing of them.

    git clone --depth 1 https://github.com/webosbrew/dev-toolbox-cli
    python3 scripts/firmwares.py <executable> dev-toolbox-cli/common/data

Exit status: 0 if every firmware from webOS 3 on has all that is required.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

SRC = Path(__file__).resolve().parent.parent / "src"
ACB = "libAcbAPI.so.1"


def linked(executable):
    """Its libraries, and its undefined symbols as (name, version)."""
    command = ["readelf", "-dW", "--dyn-syms", str(executable)]
    out = subprocess.run(command, check=True, capture_output=True, text=True).stdout
    libraries = re.findall(r"\(NEEDED\)\s+Shared library: \[(.*?)\]", out)
    symbols = []
    for line in out.splitlines():
        p = line.split()
        if len(p) >= 8 and p[0].endswith(":") and p[6] == "UND" and p[4] != "WEAK":
            name, _, version = p[7].partition("@")
            symbols.append((name, version.lstrip("@")))
    return libraries, symbols


def looked_up():
    """What the sources ask of each library: (required, optional) names."""
    sdl, luna, acb = ((SRC / name).read_text(encoding="utf-8") for name in ("sdl.rs", "luna.rs", "acb.rs"))
    return {
        "libSDL2-2.0.so.0": (re.findall(r'required!\("(\w+)"\)', sdl), re.findall(r'optional!\("(\w+)"\)', sdl)),
        "libluna-service2.so.3": (re.findall(r'symbol\(ls, "(\w+)"\)', luna), []),
        "libglib-2.0.so.0": (re.findall(r'symbol\(glib, "(\w+)"\)', luna), []),
        "libwayland-client.so.0": ([], re.findall(r'c"(wl_\w+)"', sdl)),
        ACB: (re.findall(r'symbol\(handle, c"(\w+)"\)\?', acb), re.findall(r'symbol\(handle, c"(\w+)"\),', acb)),
    }


class Firmware:
    def __init__(self, folder):
        self.libraries, self.release = {}, None
        for path in folder.glob("*.json"):
            j = json.loads(path.read_text(encoding="utf-8"))
            if isinstance(j, dict) and "symbols" in j:
                for name in (j["name"], path.name[: -len(".json")]):
                    self.libraries.setdefault(name, j)
            elif isinstance(j, dict) and "release" in j:
                self.release = tuple(int(x) for x in j["release"].split("."))

    def symbols(self, library):
        """Of the library alone, without versions."""
        return {str(s).split("@")[0] for s in self.libraries[library]["symbols"]}

    def missing(self, libraries, symbols):
        """Of what the executable is linked with, the libraries' own
        libraries counted in."""
        lost = [name for name in libraries if name not in self.libraries]
        with_version, names = set(), set()
        todo, seen = list(libraries), set()
        while todo:
            name = todo.pop()
            if name in seen or name not in self.libraries:
                continue
            seen.add(name)
            todo += self.libraries[name]["needed"]
            for s in self.libraries[name]["symbols"]:
                with_version.add(str(s))
                names.add(str(s).split("@")[0])
        for name, version in symbols:
            if version and "{}@{}".format(name, version) not in with_version or not version and name not in names:
                lost.append("{}@{}".format(name, version) if version else name)
        return lost


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    libraries, symbols = linked(sys.argv[1])
    asked = looked_up()
    print("linked with {}; {} symbols".format(", ".join(libraries), len(symbols)))
    firmwares = [f for f in map(Firmware, sorted(Path(sys.argv[2]).iterdir())) if f.release]
    good = bool(firmwares)
    for fw in sorted(firmwares, key=lambda f: f.release):
        lost, absent = fw.missing(libraries, symbols), []
        for library, (required, optional) in asked.items():
            if library not in fw.libraries:
                # From webOS 5 on films have windows of their own.
                (absent if library == ACB else lost).append(library)
                continue
            has = fw.symbols(library)
            lost += [n for n in required if n not in has]
            absent += [n for n in optional if n not in has]
        good &= not lost or fw.release < (3,)
        print(
            "webOS {:<7} {}{}".format(
                ".".join(map(str, fw.release)),
                "MISSING " + ", ".join(lost) if lost else "has all that is required",
                "; without " + ", ".join(absent) if absent else "",
            )
        )
    return 0 if good else 1


if __name__ == "__main__":
    sys.exit(main())
