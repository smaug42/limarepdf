"""Make the made-up font the tests of Arabic text layers write in: tests/data/fonts/LimareArabicTest.ttf.

Usage, from the repository: python3 crates/limarepdf-core/tools/make_arabic_test_font.py

"Limare Arabic Test" is a TrueType font with the Arabic letters, harakat, digits and
punctuation (plain boxes, each of its own shape) and no Latin letters, so LimarePDF doesn't
offer it in font lists: Arabic recognised by OCR is written invisible in it (`src/ocr.rs`),
on any machine, with or without an installed font for Arabic. It has no shaping tables: the
text layer writes each character's own glyph.

The output is the same on every run (fixed timestamps). Needs fontTools.
"""

from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

OUT = Path(__file__).resolve().parents[1] / "tests" / "data" / "fonts" / "LimareArabicTest.ttf"
EM = 1000
# 2024-01-01, in seconds since 1904 as `head` gives dates.
WHEN = 3786825600
# The characters it has: the Arabic comma, semicolon and question mark, the letters from hamza
# to yeh with tatweel, the harakat to sukun, the Arabic-Indic digits and superscript alef.
ARABIC = (
    [0x060C, 0x061B, 0x061F]
    + list(range(0x0621, 0x063B))
    + list(range(0x0640, 0x0653))
    + list(range(0x0660, 0x066A))
    + [0x0670]
)
# The harakat and superscript alef: marks drawn over or under the letter before, no advance.
MARKS = set(range(0x064B, 0x0653)) | {0x0670}


def box(x0, y0, x1, y1):
    """A glyph that is a filled rectangle."""
    pen = TTGlyphPen(None)
    pen.moveTo((x0, y0))
    pen.lineTo((x0, y1))
    pen.lineTo((x1, y1))
    pen.lineTo((x1, y0))
    pen.closePath()
    return pen.glyph()


def empty():
    return TTGlyphPen(None).glyph()


def main():
    glyphs = {".notdef": (box(50, 0, 450, 700), 500), "space": (empty(), 250)}
    cmap = {0x20: "space"}
    for i, u in enumerate(ARABIC):
        name = f"uni{u:04X}"
        # Each its own shape, so a glyph drawn for another shows.
        inset, lift = 10 * (i % 12), 20 * (i // 12)
        if u in MARKS:
            glyphs[name] = (box(-300 + inset, 750, -100, 850 + lift), 0)
        else:
            glyphs[name] = (box(40 + inset, -100 + lift, 460, 700), 500)
        cmap[u] = name

    order = list(glyphs)
    fb = FontBuilder(EM, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf({n: g for n, (g, _) in glyphs.items()})
    metrics = {}
    for n, (g, w) in glyphs.items():
        g.recalcBounds(fb.font["glyf"])
        metrics[n] = (w, getattr(g, "xMin", 0))
    fb.setupHorizontalMetrics(metrics)
    fb.setupHorizontalHeader(ascent=900, descent=-200)
    fb.setupNameTable(
        {
            "familyName": "Limare Arabic Test",
            "styleName": "Regular",
            "uniqueFontIdentifier": "LimareArabicTest-Regular",
            "fullName": "Limare Arabic Test",
            "psName": "LimareArabicTest-Regular",
            "version": "Version 1.000",
        }
    )
    # Embedding allowed (fsType 0), as LimarePDF writes only such fonts.
    fb.setupOS2(
        fsType=0,
        sTypoAscender=900,
        sTypoDescender=-200,
        usWinAscent=900,
        usWinDescent=200,
        sCapHeight=700,
        sxHeight=500,
        achVendID="NONE",
    )
    fb.setupPost()
    fb.setupHead(unitsPerEm=EM, created=WHEN, modified=WHEN)
    fb.font.recalcTimestamp = False
    fb.save(str(OUT))
    print(OUT)


if __name__ == "__main__":
    main()
