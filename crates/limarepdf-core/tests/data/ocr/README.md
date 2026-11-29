# OCR test pictures

Lines of Chinese, Japanese, Korean and Arabic for the tests of recognising them (`tests/ocr.rs`'s
`reads_chinese_and_japanese`, `chinese_reaches_the_text_layer`, `cross_check_chinese_text_layer_with_poppler` and,
with the language files, `language_files_read_korean`, `language_files_read_arabic` and
`language_files_read_short_arabic_lines_with_long_ones`): no font for them is on
every machine, so the tests can't draw them themselves. Each `NAME.txt` holds a picture's lines, one a line;
`NAME.png` is a picture of them as a page scanned at 300 dpi shows 12-point print, black on white, 8-bit grey, a
space drawn as a gap two characters wide (in Korean and Arabic, which are written with spaces, as the font's own
space). `tools/make_ocr_cjk_lines.py` draws them (Pillow 13.0.0, with raqm), the same files on every run, in a face
of Noto Sans CJK's `NotoSansCJK-Regular.ttc` (Arch Linux's `noto-fonts-cjk` 20240730-1), and Arabic right to left
in `NotoSansArabic-Regular.ttf` (Arch Linux's `noto-fonts` 2026.11.01-1), its letters joined. The text is
LimarePDF's own, and so are the pictures, under its licence (MIT or Apache-2.0): the SIL Open Font License 1.1 covers
the fonts, not what is drawn with them.

| File | Face | Lines | sha256 |
| --- | --- | --- | --- |
| chinese.png | Noto Sans CJK SC | 5, simplified, with full-width punctuation, Latin letters and digits, and numbers in circles | `82345c67aaae4847173a98b967dfa738fb75ae950536d015431c2b8c7d8e29b4` |
| chinese-traditional.png | Noto Sans CJK TC | 2, traditional | `ef83cb09b3c99d6362ddadc8979422e528089f1c763b5b0108f035ce3a8e79b8` |
| japanese.png | Noto Sans CJK JP | 4, kanji with hiragana, katakana, and numbers in circles | `2ecf805e702ebc7e9b7ca8e4b413a7b89557046f9ed777a1e168bb25e7fef255` |
| han-words.png | Noto Sans CJK SC | 2, of words two characters apart, as in a heading or a table | `c99291a1b76a9e384a5c0d49e5b1b9c9f1b89b6237f005f826bb000999cd61df` |
| korean.png | Noto Sans CJK KR | 3, Hangul with spaces between words | `015d67879c97c437f41fd106b5ebed03697853566b5528e3c301e3bd7f9fee55` |
| arabic.png | Noto Sans Arabic | 4, right to left, three with a number in Western digits | `279ac23f8b70d493c004b326a4d53ab07b033ac19a0c09fe25aeed7789e442f4` |
| arabic-headings.png | Noto Sans Arabic | 7, right to left, short ones (headings) among long ones with words of flat letters | `3349059392de878329f75b7ac2b219319aec7e05404c0db1f5525c49d82599ef` |
