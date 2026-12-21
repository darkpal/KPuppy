#!/usr/bin/env python3
"""Copies the web app's interface strings into assets/i18n.tsv.

native/SPEC.md (section 6) asks for the same four languages as the web app,
with the strings taken from src/i18n/translations.ts. The native app does not
read the web app at build time; run this script when the web strings change
and commit the result:

    python3 native/scripts/import-translations.py

Output: one line per key, "key<TAB>en<TAB>ru<TAB>uk<TAB>de", sorted by key;
tabs and newlines inside strings are written as \\t and \\n.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
SOURCE = ROOT / "src" / "i18n" / "translations.ts"
TARGET = ROOT / "native" / "assets" / "i18n.tsv"
LANGS = ["en", "ru", "uk", "de"]

ENTRY = re.compile(r"""^\s+([A-Za-z0-9_]+):\s*(['"])(.*)\2,?\s*$""")


def unquote(body, quote):
    out, i = [], 0
    while i < len(body):
        c = body[i]
        if c == "\\" and i + 1 < len(body):
            n = body[i + 1]
            out.append({"n": "\n", "t": "\t", "\\": "\\", "'": "'", '"': '"'}.get(n, n))
            i += 2
            continue
        out.append(c)
        i += 1
    return "".join(out)


def block(text, lang):
    start = re.search(r"^const %s: Translations = \{$" % lang, text, re.M)
    if not start:
        sys.exit("no block for %s in %s" % (lang, SOURCE))
    end = text.index("\n}", start.end())
    entries = {}
    for line in text[start.end():end].splitlines():
        m = ENTRY.match(line)
        if m:
            entries[m.group(1)] = unquote(m.group(3), m.group(2))
        elif line.strip() and not line.strip().startswith("//"):
            sys.exit("cannot read line in %s block: %r" % (lang, line))
    return entries


def main():
    text = SOURCE.read_text(encoding="utf-8")
    tables = {lang: block(text, lang) for lang in LANGS}
    keys = sorted(set().union(*tables.values()))
    esc = lambda s: s.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n")
    lines = ["# Interface strings copied from src/i18n/translations.ts by scripts/import-translations.py.",
             "# key\ten\tru\tuk\tde"]
    for key in keys:
        lines.append("\t".join([key] + [esc(tables[lang].get(key, tables["en"].get(key, ""))) for lang in LANGS]))
    TARGET.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("%d keys written to %s" % (len(keys), TARGET.relative_to(ROOT)))


if __name__ == "__main__":
    main()
