"""Check whether the bundled UI font maps Hangul code points. Run: uv run --with fonttools python font-hangul-check.py <repo>"""
import sys, pathlib
from fontTools.ttLib import TTFont
repo = pathlib.Path(sys.argv[1])
for p in sorted((repo/"apps/arca/ArcaVoice/Resources/Fonts").glob("*.ttf")):
    cmap = TTFont(p, lazy=True).getBestCmap()
    syll = sum(1 for cp in cmap if 0xAC00 <= cp <= 0xD7A3)
    jamo = sum(1 for cp in cmap if 0x1100 <= cp <= 0x11FF or 0x3130 <= cp <= 0x318F)
    print(p.name, "codepoints", len(cmap), "hangul_syllables", syll, "hangul_jamo", jamo, "has_U+AC00", 0xAC00 in cmap, "has_A", 0x41 in cmap)
