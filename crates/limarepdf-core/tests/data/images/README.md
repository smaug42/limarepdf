# Test pictures

Made-up pictures and colour profiles for the tests of pictures LimarePDF places, reads, saves and optimises, and
of scans whose text it makes editable; not in the binaries. Part of LimarePDF
under its own licence.

| File | What | Made with | sha256 |
| --- | --- | --- | --- |
| cmyk-cyan-red.jpg | A 16 × 8 CMYK JPEG, cyan on the left and red on the right, with Adobe's marker (samples stored inverted), as print work writes them | `magick -size 8x8 xc:cyan -size 8x8 xc:red +append -colorspace CMYK -strip -quality 95 cmyk-cyan-red.jpg` (ImageMagick 7.1.2) | `fb0a452131acddd12b9ce98d5da3c5b4ccc357e63617cfb33f33629eaf6ea50a` |
| linear-rgb.icc | An RGB colour profile (ICC version 2, display) with sRGB's primaries and straight-line tone curves (gamma 1.0): 128 shows as about 188 in sRGB (Pillow 13's ImageCms: 128 grey → 188, (64, 160, 32) → (137, 208, 99)); its device model isn't "sRGB" | `tools/make_test_icc_profiles.py` (standard library only) | `c07c86e609618f8b099811fcb33cf851011e835df2cb29d4cd7273cc1bcb1a5f` |
| linear-gray.icc | A grey colour profile (ICC version 2, display) with a straight-line tone curve: 128 shows as about 188 (Pillow 13: 128 → 188, 64 → 137) | `tools/make_test_icc_profiles.py` | `b2032b4cf031072fa80fcd064cc82621a7dbcaf5b7d0aff8f492a8727675d139` |
| serif-lines.jp2 | A 1200 × 300 grey JPEG 2000 picture, a 4 × 1 inch scan at 300 dpi of two lines of 12-point Liberation Serif, black on white: "The harbour office opens at seven." on baseline 110 and "Tickets cost two euros more." on 190, from x 60 (pixels) | `magick -size 1200x300 xc:white -font Liberation-Serif -pointsize 50 -fill black -annotate +60+110 'The harbour office opens at seven.' -annotate +60+190 'Tickets cost two euros more.' -colorspace Gray -depth 8 scan.pgm` (ImageMagick 7.1.2, Arch Linux's `ttf-liberation` 2.1.5), then `opj_compress -i scan.pgm -o serif-lines.jp2 -r 20` (OpenJPEG 2.5.4) | `a39dce4f63c8a67614b8a18bf86902ab9c85f867f8530a9037e793ea4e8d7939` |
