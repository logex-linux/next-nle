#!/usr/bin/env python3
"""Reproducible font build for the next-nle motion engine.

Inputs are pinned upstream OFL sources from github.com/google/fonts (commit in
FONT_SOURCE_COMMIT). Outputs are subset/instanced WOFF2 files plus a TypeScript
metrics table used for deterministic, DOM-free text layout.

Usage (requires fonttools + brotli):
  python3 packages/motion-engine/tools/build-fonts.py --src /path/to/downloaded/ttf
The --src directory must contain Inter-VF.ttf, NotoSansSC-VF.ttf,
JetBrainsMono-VF.ttf (names as downloaded by the command in FONTS.md).
"""
import argparse
import hashlib
import io
import json
import pathlib
import sys

from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
from fontTools import subset

FONT_SOURCE_COMMIT = "1179807583d55291a13604e30b6affd988d08bb4"
EXPECTED_SHA256 = {
    "Inter-VF.ttf": "29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031",
    "NotoSansSC-VF.ttf": "a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da",
    "JetBrainsMono-VF.ttf": "48715a42ec242c21e9f02692891e147d022299a52e48d5e413e1a942193ffeda",
}

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT_DIR = ROOT / "fonts"
METRICS_TS = ROOT / "src" / "text" / "font-metrics.generated.ts"

# Latin coverage shared by the Inter and JetBrains Mono subsets.
LATIN_RANGES = [
    (0x0020, 0x007E),  # ASCII
    (0x00A0, 0x00FF),  # Latin-1 supplement
    (0x0131, 0x0131), (0x0152, 0x0153), (0x0160, 0x0161), (0x0178, 0x0178), (0x017D, 0x017E),
    (0x2010, 0x2027),  # dashes, quotes, bullets, ellipsis
    (0x2030, 0x203A),
    (0x20AC, 0x20AC),  # euro
    (0x2122, 0x2122),
    (0x2190, 0x2199),  # arrows
    (0x2212, 0x2212), (0x2248, 0x2248), (0x2260, 0x2265),
    (0x2713, 0x2713), (0x2715, 0x2715),
    (0x25CF, 0x25CF), (0x25CB, 0x25CB), (0x25A0, 0x25A1),
]
MONO_EXTRA = [(0x2500, 0x257F)]  # box drawing for code/terminal shots

# CJK coverage: full GB2312 (6763 hanzi + symbol rows) plus modern extras.
CJK_EXTRA_CHARS = "啰喽嗯哟噢咩喵嘞叻妳瞭锃屌兹钜甯昇珏堃槃燊犇淼鑫焱垚喆赟玥琰琮珺璟晔昀翀骐彧"
CJK_PUNCT_RANGES = [(0x3000, 0x303F), (0xFF01, 0xFF5E), (0xFFE0, 0xFFE6), (0x2014, 0x2014), (0x2018, 0x2019),
                    (0x201C, 0x201D), (0x2026, 0x2026), (0x00B7, 0x00B7), (0x2027, 0x2027)]

INTER_FACES = [
    # (file stem, css family, weight, opsz)
    ("NLE-Display-600", "NLE Display", 600, 32),
    ("NLE-Display-700", "NLE Display", 700, 32),
    ("NLE-Display-800", "NLE Display", 800, 32),
    ("NLE-Text-400", "NLE Text", 400, 14),
    ("NLE-Text-500", "NLE Text", 500, 14),
    ("NLE-Text-600", "NLE Text", 600, 14),
]
LAYOUT_FEATURES = ["kern", "liga", "calt", "tnum", "ccmp", "locl", "mark", "mkmk", "case", "zero", "vert", "halt", "palt"]


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def gb2312_codepoints():
    cps = set()
    for b1 in list(range(0xA1, 0xA4)) + list(range(0xB0, 0xF8)):
        for b2 in range(0xA1, 0xFF):
            try:
                ch = bytes([b1, b2]).decode("gb2312")
            except UnicodeDecodeError:
                continue
            cps.add(ord(ch))
    return cps


def expand(ranges):
    cps = set()
    for lo, hi in ranges:
        cps.update(range(lo, hi + 1))
    return cps


def materialize(font):
    """Round-trip through bytes so partially instanced variable tables are fully loaded."""
    font.recalcTimestamp = False
    buf = io.BytesIO()
    font.save(buf)
    buf.seek(0)
    return TTFont(buf, lazy=False, recalcTimestamp=False)


def do_subset(font, codepoints):
    font = materialize(font)
    options = subset.Options()
    options.layout_features = LAYOUT_FEATURES
    options.name_IDs = ["*"]
    options.name_languages = ["*"]
    options.notdef_outline = True
    options.recalc_bounds = True
    options.flavor = "woff2"
    options.hinting = False
    options.desubroutinize = True
    sub = subset.Subsetter(options=options)
    sub.populate(unicodes=sorted(codepoints))
    sub.subset(font)
    return font


def save_woff2(font, stem):
    font.flavor = "woff2"
    font.recalcTimestamp = False
    buf = io.BytesIO()
    font.save(buf)
    data = buf.getvalue()
    path = OUT_DIR / f"{stem}.woff2"
    path.write_bytes(data)
    return path, data


def vertical(font):
    os2 = font["OS/2"]
    upm = font["head"].unitsPerEm
    return {
        "unitsPerEm": upm,
        "ascender": os2.sTypoAscender,
        "descender": os2.sTypoDescender,
        "capHeight": getattr(os2, "sCapHeight", 0) or 0,
        "xHeight": getattr(os2, "sxHeight", 0) or 0,
    }


def tnum_digit_advance(font):
    cmap = font.getBestCmap()
    hmtx = font["hmtx"]
    if "GSUB" not in font:
        return None
    gsub = font["GSUB"].table
    digit_glyph = cmap.get(ord("0"))
    for rec in gsub.FeatureList.FeatureRecord:
        if rec.FeatureTag != "tnum":
            continue
        for li in rec.Feature.LookupListIndex:
            lookup = gsub.LookupList.Lookup[li]
            for st in lookup.SubTable:
                mapping = getattr(st, "mapping", None)
                if mapping is None and hasattr(st, "ExtSubTable"):
                    mapping = getattr(st.ExtSubTable, "mapping", None)
                if mapping and digit_glyph in mapping:
                    return hmtx[mapping[digit_glyph]][0]
    return hmtx[digit_glyph][0]


def advances(font, codepoints=None):
    cmap = font.getBestCmap()
    hmtx = font["hmtx"]
    out = {}
    for cp, glyph in cmap.items():
        if codepoints is not None and cp not in codepoints:
            continue
        out[cp] = hmtx[glyph][0]
    return out


def encode_pairs(adv):
    """Delta-encode sorted (codepoint, advance) pairs as compact base36 tokens."""
    parts = []
    prev = 0
    for cp in sorted(adv):
        parts.append(f"{format(cp - prev, 'x')}:{format(adv[cp], 'x')}")
        prev = cp
    return ",".join(parts)


def encode_set(cps, default_adv, adv):
    """Coverage set as run-length ranges; exceptions to the default advance listed separately."""
    ranges = []
    for cp in sorted(cps):
        if ranges and ranges[-1][1] == cp - 1:
            ranges[-1][1] = cp
        else:
            ranges.append([cp, cp])
    prev = 0
    tokens = []
    for lo, hi in ranges:
        tokens.append(f"{format(lo - prev, 'x')}+{format(hi - lo, 'x')}")
        prev = hi
    exceptions = {cp: a for cp, a in adv.items() if a != default_adv}
    return ",".join(tokens), encode_pairs(exceptions)


def kerning_pairs(font, codepoints):
    """GPOS `kern` pair adjustments (XAdvance) between the given code points.

    Mirrors OpenType lookup semantics: within a lookup the first subtable that
    covers the first glyph decides; values from successive lookups add up.
    The font must already be a static instance so values carry no variations.
    """
    if "GPOS" not in font:
        return {}
    cmap = font.getBestCmap()
    glyph_of = {cp: cmap[cp] for cp in codepoints if cp in cmap}
    gpos = font["GPOS"].table
    lookup_ids = []
    for rec in gpos.FeatureList.FeatureRecord:
        if rec.FeatureTag == "kern":
            for li in rec.Feature.LookupListIndex:
                if li not in lookup_ids:
                    lookup_ids.append(li)
    lookup_ids.sort()
    pairs = {}
    items = sorted(glyph_of.items())
    for li in lookup_ids:
        lookup = gpos.LookupList.Lookup[li]
        subtables = []
        for st in lookup.SubTable:
            if lookup.LookupType == 9:
                st = st.ExtSubTable
            if hasattr(st, "Coverage"):
                glyphs = st.Coverage.glyphs
                index = {g: i for i, g in enumerate(glyphs)}
                second = None
                if st.Format == 1:
                    second = [
                        {rec.SecondGlyph: (rec.Value1.XAdvance if rec.Value1 is not None and hasattr(rec.Value1, "XAdvance") else 0) for rec in ps.PairValueRecord}
                        for ps in st.PairSet
                    ]
                subtables.append((st, index, second))
        for cp1, g1 in items:
            for cp2, g2 in items:
                for st, index, second in subtables:
                    if g1 not in index:
                        continue
                    value = None
                    if st.Format == 1:
                        value = second[index[g1]].get(g2)
                        if value is None:
                            continue  # Format 1 only matches listed pairs; try the next subtable.
                    else:
                        c1 = st.ClassDef1.classDefs.get(g1, 0)
                        c2 = st.ClassDef2.classDefs.get(g2, 0)
                        rec = st.Class1Record[c1].Class2Record[c2]
                        value = rec.Value1.XAdvance if rec.Value1 is not None and hasattr(rec.Value1, "XAdvance") else 0
                    if value:
                        pairs[(cp1, cp2)] = pairs.get((cp1, cp2), 0) + value
                    break
    return {k: v for k, v in pairs.items() if v}


KERN_RANGES = [(0x0020, 0x007E), (0x00C0, 0x00FF), (0x2018, 0x201D)]


def encode_kerning(pairs):
    """Sorted (first, second, value) triples; first/second delta-encoded per first glyph."""
    by_first = {}
    for (a, b), v in pairs.items():
        by_first.setdefault(a, []).append((b, v))
    parts = []
    for a in sorted(by_first):
        seconds = ",".join(f"{format(b, 'x')}:{v}" for b, v in sorted(by_first[a]))
        parts.append(f"{format(a, 'x')}={seconds}")
    return ";".join(parts)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--src", required=True)
    args = parser.parse_args()
    src = pathlib.Path(args.src)
    for name, digest in EXPECTED_SHA256.items():
        actual = sha256(src / name)
        if actual != digest:
            sys.exit(f"{name}: sha256 mismatch {actual} != {digest}")
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    manifest = {"sourceCommit": FONT_SOURCE_COMMIT, "inputs": EXPECTED_SHA256, "faces": []}
    metrics = {"faces": {}}
    latin = expand(LATIN_RANGES)

    for stem, family, weight, opsz in INTER_FACES:
        vf = TTFont(src / "Inter-VF.ttf")
        static = instancer.instantiateVariableFont(vf, {"wght": weight, "opsz": opsz}, updateFontNames=False)
        static = do_subset(static, latin)
        path, data = save_woff2(static, stem)
        reloaded = TTFont(io.BytesIO(data))
        key = f"{'display' if family == 'NLE Display' else 'text'}-{weight}"
        metrics["faces"][key] = {
            "family": family, "weight": weight, **vertical(reloaded),
            "tnumDigit": tnum_digit_advance(reloaded),
            "advances": encode_pairs(advances(reloaded)),
            "kerning": encode_kerning(kerning_pairs(reloaded, expand(KERN_RANGES))),
        }
        manifest["faces"].append({"file": path.name, "family": family, "weight": weight, "opsz": opsz,
                                  "source": "Inter-VF.ttf", "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()})

    mono_vf = TTFont(src / "JetBrainsMono-VF.ttf")
    mono = instancer.instantiateVariableFont(mono_vf, {"wght": (400, 800)}, updateFontNames=False)
    mono = do_subset(mono, latin | expand(MONO_EXTRA))
    path, data = save_woff2(mono, "NLE-Mono-VF")
    reloaded = TTFont(io.BytesIO(data))
    metrics["faces"]["mono"] = {"family": "NLE Mono", "weight": "400 800", **vertical(reloaded),
                                "tnumDigit": tnum_digit_advance(reloaded), "advances": encode_pairs(advances(reloaded))}
    manifest["faces"].append({"file": path.name, "family": "NLE Mono", "weight": "400 800", "source": "JetBrainsMono-VF.ttf",
                              "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()})

    cjk_cps = gb2312_codepoints() | expand(CJK_PUNCT_RANGES) | {ord(c) for c in CJK_EXTRA_CHARS}
    cjk_vf = TTFont(src / "NotoSansSC-VF.ttf")
    cjk = instancer.instantiateVariableFont(cjk_vf, {"wght": (400, 900)}, updateFontNames=False)
    cjk = do_subset(cjk, cjk_cps)
    path, data = save_woff2(cjk, "NLE-CJK-VF")
    reloaded = TTFont(io.BytesIO(data))
    cjk_adv = advances(reloaded)
    upm = reloaded["head"].unitsPerEm
    coverage, exceptions = encode_set(set(cjk_adv), upm, cjk_adv)
    metrics["faces"]["cjk"] = {"family": "NLE CJK", "weight": "400 900", **vertical(reloaded),
                               "tnumDigit": None, "defaultAdvance": upm, "coverage": coverage, "advanceExceptions": exceptions}
    manifest["faces"].append({"file": path.name, "family": "NLE CJK", "weight": "400 900", "source": "NotoSansSC-VF.ttf",
                              "glyphCodepoints": len(cjk_adv), "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()})

    (OUT_DIR / "fonts.manifest.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    header = ("/* AUTO-GENERATED by packages/motion-engine/tools/build-fonts.py. Do not edit by hand. */\n"
              "/* Advances are font units; see ./metrics.ts for the decoder. */\n\n")
    body = "export const FONT_METRICS_SOURCE = " + json.dumps(manifest["sourceCommit"]) + " as const;\n\n"
    body += "export const RAW_FONT_METRICS = " + json.dumps(metrics, indent=2, ensure_ascii=False) + " as const;\n"
    METRICS_TS.parent.mkdir(parents=True, exist_ok=True)
    METRICS_TS.write_text(header + body, encoding="utf-8")
    for face in manifest["faces"]:
        print(f"{face['file']:<24} {face['bytes']:>9} bytes  sha256:{face['sha256']}")


if __name__ == "__main__":
    main()
