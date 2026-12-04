"""Cut the Chinese, Japanese and Korean fonts the tests of print made editable read from Noto
Sans CJK and Noto Serif CJK: tests/data/fonts/LimareSansCJKTest.otf and LimareSerifCJKTest.otf.

Usage, from the repository: python3 crates/limarepdf-core/tools/make_cjk_test_fonts.py [FOLDER]

FOLDER holds NotoSansCJK-Regular.ttc and NotoSerifCJK-Regular.ttc (Noto Sans CJK 2.004 and
Noto Serif CJK 2.003; Arch Linux's noto-fonts-cjk 20240730 by default). Each font is the
collection's Simplified Chinese face cut down to the characters of the lines
tests/ocr_editable.rs prints (TEXT), the samples LimarePDF knows a language's fonts by
(国, あ, 한) and Latin letters and punctuation, which LimarePDF offers a font for, with their
outlines, advances and layout as Noto's. It has no digits: the matching of Latin print
(src/ocr_fonts.rs) profiles only fonts with them, so it leaves these out, as it leaves out the
installed CJK fonts, too large to match, and adding them for some tests changes no other's.
Each is renamed, so the text pipeline never takes it for the Noto fonts it falls back to
(src/layout.rs): those tests mean the same with these fonts added or not.

The output is the same on every run (the source's timestamps kept). Needs fontTools.
"""

import string
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

FONTS = Path(__file__).resolve().parents[1] / "tests" / "data" / "fonts"
SOURCE = Path("/usr/share/fonts/noto-cjk")
# The collections' Simplified Chinese face.
SC = 2
# The lines tests/ocr_editable.rs prints, in Chinese, Japanese and Korean.
TEXT = (
    "港口办公室通知" "港口办公室每天早上七点开门，" "第一班渡轮八点开往岛上。"
    "船上买票要多付两欧元。" "失物保留一个月。"
    "港の事務所は毎朝七時に開きます。" "最初のフェリーは八時に島へ出ます。"
    "항구 사무소는 매일 아침 일곱 시에 엽니다." "첫 배는 여덟 시에 섬으로 떠납니다."
)
SAMPLES = "国あ한"
LATIN = string.ascii_letters + string.punctuation + " "
# Source file, output, family name.
CUTS = [
    ("NotoSansCJK-Regular.ttc", "LimareSansCJKTest.otf", "Limare Sans CJK Test"),
    ("NotoSerifCJK-Regular.ttc", "LimareSerifCJKTest.otf", "Limare Serif CJK Test"),
]


def rename(font, family):
    """Name `font` `family`, regular, keeping its copyright and licence."""
    ps = family.replace(" ", "") + "-Regular"
    name = font["name"]
    kept = [r for r in name.names if r.nameID in (0, 13, 14)]
    name.names = kept
    names = {
        1: family,
        2: "Regular",
        3: f"{ps};LimarePDF test cut",
        4: family,
        5: "Version 1.000",
        6: ps,
        10: "Cut from Noto CJK's Simplified Chinese face for LimarePDF's tests",
    }
    for n, s in names.items():
        name.setName(s, n, 3, 1, 0x409)
        name.setName(s, n, 1, 0, 0)
    cff = font["CFF "].cff
    old = cff.fontNames[0]
    cff.fontNames = [ps]
    top = cff[ps]
    top.FullName = family
    top.FamilyName = family
    for fd in getattr(top, "FDArray", []):
        fd.FontName = fd.FontName.replace(old, ps)


def main():
    source = Path(sys.argv[1]) if len(sys.argv) > 1 else SOURCE
    chars = sorted(set(TEXT + SAMPLES + LATIN))
    for src, out, family in CUTS:
        font = TTFont(source / src, fontNumber=SC, recalcTimestamp=False)
        options = subset.Options()
        options.name_IDs = ["*"]
        options.name_languages = ["*"]
        options.notdef_outline = True
        cut = subset.Subsetter(options)
        cut.populate(unicodes=[ord(c) for c in chars])
        cut.subset(font)
        rename(font, family)
        font.save(FONTS / out)
        print(FONTS / out)


if __name__ == "__main__":
    main()
