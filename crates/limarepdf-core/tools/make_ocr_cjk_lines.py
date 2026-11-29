"""Make the pictures of Chinese, Japanese and Korean lines the OCR tests read: tests/data/ocr/*.png.

Usage, from the repository: python3 -I crates/limarepdf-core/tools/make_ocr_cjk_lines.py [OUT]

Each tests/data/ocr/NAME.txt holds lines of text, one a line; NAME.png, written to OUT
(tests/data/ocr/ by default), is a picture of them as a page scanned at 300 dpi shows 12-point
print: black on white, 8-bit grey, in the face of Noto Sans CJK named in FACES. A space in a
line is drawn as a gap two characters wide, as between the words of a heading or a table's
cells, but in Korean (SPACED), written with spaces between its words, as the font's own space.
The tests can't draw them themselves: no font for Chinese, Japanese or Korean is on every
machine.

The font is Noto Sans CJK's collection, NotoSansCJK-Regular.ttc (Arch Linux's noto-fonts-cjk);
set NOTO_CJK to its path if it isn't in /usr/share/fonts/noto-cjk/. Needs Pillow. The output is
the same on every run with the same Pillow and font.
"""

import os
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

DATA = Path(__file__).resolve().parents[1] / "tests" / "data" / "ocr"
FONT = os.environ.get("NOTO_CJK", "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc")
# Each picture's face of the collection, by its family name.
FACES = {
    "chinese": "Noto Sans CJK SC",
    "chinese-traditional": "Noto Sans CJK TC",
    "japanese": "Noto Sans CJK JP",
    "han-words": "Noto Sans CJK SC",
    "korean": "Noto Sans CJK KR",
}
# The pictures whose spaces are drawn as the font's.
SPACED = {"korean"}
# 12 points at 300 dpi, in pixels; lines 1.6 of it apart, and a margin of 2 all round.
SIZE = 50
PITCH = 80
MARGIN = 100


def face(family):
    """The face of the collection named `family`."""
    for index in range(32):
        f = ImageFont.truetype(FONT, SIZE, index=index)
        if f.getname()[0] == family:
            return f
    sys.exit(f"no {family} in {FONT}")


def picture(lines, font, spaced):
    """`lines` drawn as a page shows them, each word a gap of two characters from the next,
    or with `spaced` the font's space."""
    gap = font.getlength(" ") if spaced else 2 * SIZE
    wide = max(sum(font.getlength(w) for w in l.split(" ")) + gap * l.count(" ") for l in lines)
    width = int(wide) + 2 * MARGIN
    height = PITCH * (len(lines) - 1) + SIZE + 2 * MARGIN
    img = Image.new("L", (width, height), 255)
    draw = ImageDraw.Draw(img)
    for i, line in enumerate(lines):
        x, y = MARGIN, MARGIN + SIZE + PITCH * i
        for word in line.split(" "):
            draw.text((x, y), word, font=font, fill=0, anchor="ls")
            x += font.getlength(word) + gap
    return img


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else DATA
    for name, family in FACES.items():
        lines = (DATA / f"{name}.txt").read_text(encoding="utf-8").splitlines()
        path = out / f"{name}.png"
        picture(lines, face(family), name in SPACED).save(path, optimize=True)
        print(path)


if __name__ == "__main__":
    main()
