#!/usr/bin/env python3
"""Makes the fonts of assets/fonts from the whole Fira Sans families.

    python3 scripts/cut-fonts.py <folder with the .ttf files of Google Fonts>

The sources are ofl/firasans and ofl/firasanscondensed of
github.com/google/fonts (SIL Open Font License). What it does:

- keeps the letters titles are written in (Latin, Greek, Cyrillic) and the
  signs of the interface;
- puts the digits of equal width at U+E000..U+E009 (text::even_digits);
- writes the kerning as a plain `kern` table, which the font library of the
  app reads (it does not know GPOS);
- drops hinting and the rest of OpenType.

Needs fontTools (pip install fonttools).
"""

import os
import sys

from fontTools import subset
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0

FONTS = [
    "FiraSans-Regular",
    "FiraSans-Medium",
    "FiraSans-SemiBold",
    "FiraSansCondensed-Medium",
    "FiraSansCondensed-SemiBold",
]

KEPT = [
    (0x20, 0x7E), (0xA0, 0x24F), (0x2B0, 0x2FF), (0x300, 0x36F), (0x370, 0x3FF), (0x400, 0x52F),
    (0x1E00, 0x1EFF), (0x200B, 0x200B), (0x2010, 0x2027), (0x2030, 0x205E), (0x2070, 0x209F), (0x20A0, 0x20CF),
    (0x2100, 0x218F), (0x2190, 0x2193), (0x2200, 0x22FF), (0xE000, 0xE009),
]

# Pairs of these are kerned: the letters of the app's languages, digits and
# the signs next to them. Smaller corrections than LEAST (thousandths of the
# size) nobody sees.
KERNED = [(0x21, 0x7E), (0xAB, 0xAB), (0xBB, 0xBB), (0xC0, 0xFF), (0x401, 0x45F), (0x490, 0x491),
          (0x2013, 0x2014), (0x2018, 0x201E), (0x2026, 0x2026)]
LEAST = 6


def characters(ranges):
    return [c for a, b in ranges for c in range(a, b + 1)]


def even_digits(font):
    """The glyphs of the `tnum` feature for 0 to 9."""
    table, mapping = font["GSUB"].table, {}
    for record in table.FeatureList.FeatureRecord:
        if record.FeatureTag == "tnum":
            for index in record.Feature.LookupListIndex:
                for sub in table.LookupList.Lookup[index].SubTable:
                    mapping.update(getattr(getattr(sub, "ExtSubTable", sub), "mapping", {}))
    names = font.getBestCmap()
    return [mapping.get(names[0x30 + i], names[0x30 + i]) for i in range(10)]


def kerning(font, glyphs):
    """GPOS pair kerning between `glyphs`, as {(left, right): units}."""
    table = font["GPOS"].table
    lookups = sorted({
        index
        for record in table.FeatureList.FeatureRecord if record.FeatureTag == "kern"
        for index in record.Feature.LookupListIndex
    })
    pairs = {}
    for index in lookups:
        subs = [getattr(s, "ExtSubTable", s) for s in table.LookupList.Lookup[index].SubTable]
        subs = [s for s in subs if s.LookupType == 2]
        covered = [set(s.Coverage.glyphs) for s in subs]
        for left in glyphs:
            wanted = set(glyphs)
            for sub, coverage in zip(subs, covered):
                if left not in coverage:
                    continue
                if sub.Format == 1:
                    records = sub.PairSet[sub.Coverage.glyphs.index(left)].PairValueRecord
                    found = {r.SecondGlyph: r.Value1 for r in records if r.SecondGlyph in wanted}
                else:
                    row = sub.Class1Record[sub.ClassDef1.classDefs.get(left, 0)].Class2Record
                    classes = sub.ClassDef2.classDefs
                    found = {right: row[classes.get(right, 0)].Value1 for right in wanted}
                for right, value in found.items():
                    units = getattr(value, "XAdvance", 0) if value else 0
                    if units:
                        pairs[(left, right)] = pairs.get((left, right), 0) + units
                # The first subtable that has the pair decides it.
                wanted -= set(found)
                if not wanted:
                    break
    return {pair: units for pair, units in pairs.items() if abs(units) >= LEAST}


def cut(source, target):
    font = TTFont(source)
    names = font.getBestCmap()
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap.update({0xE000 + i: glyph for i, glyph in enumerate(even_digits(font))})
    letters = sorted({names[c] for c in characters(KERNED) if c in names})
    pairs = kerning(font, letters)
    options = subset.Options()
    options.layout_features = []
    options.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14]
    options.hinting = False
    options.notdef_outline = True
    options.glyph_names = True
    options.drop_tables += ["GSUB", "GPOS", "GDEF", "DSIG"]
    cutter = subset.Subsetter(options)
    cutter.populate(unicodes=characters(KEPT))
    cutter.subset(font)
    # All in one subtable: the app's font library reads the first one only.
    table = KernTable_format_0()
    table.apple, table.coverage, table.version, table.tupleIndex = False, 1, 0, None
    table.kernTable = pairs
    font["kern"] = kern = newTable("kern")
    kern.version, kern.kernTables = 0, [table]
    font["post"].formatType = 3.0
    font.save(target)
    print("{}: {} characters, {} pairs, {} KB".format(
        os.path.basename(target), len(font.getBestCmap()), len(pairs), os.path.getsize(target) // 1024))


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "fonts")
    for name in FONTS:
        cut(os.path.join(sys.argv[1], name + ".ttf"), os.path.join(folder, name + ".ttf"))


if __name__ == "__main__":
    main()
