#!/bin/sh
# Downloads the language files OCR reads Korean, Cyrillic, Greek and Arabic with into
# tests/data/ocr-languages, each named as LimarePDF keeps it (korean.onnx), for the tests of
# group G7 (tests/ocr.rs). They are not committed: 37 MB, and LimarePDF's users add them
# themselves. The folder is git-ignored. Each is the file src/ocr_languages.rs pins, at its
# revision (a test checks the list below against it). Files already there with the right
# SHA-256 are kept; a file whose download doesn't match its SHA-256 is deleted and reported.
#
# Usage, from crates/limarepdf-core: sh tools/fetch-ocr-languages.sh
# Exits with 2 when some files couldn't be downloaded (each named, then a count); with 1 on
# any other error.
set -eu
cd "$(dirname "$0")/.."
out=tests/data/ocr-languages

if command -v sha256sum >/dev/null 2>&1; then
    sha() { sha256sum "$1" | cut -d' ' -f1; }
else
    sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
fi

mkdir -p "$out"
failed=0
# Each language's key, its file's address and its SHA-256.
while read -r key url sum; do
    path=$out/$key.onnx
    if [ -f "$path" ] && [ "$(sha "$path")" = "$sum" ]; then
        continue
    fi
    if curl -sfL --retry 2 -o "$path.part" "$url" && [ "$(sha "$path.part")" = "$sum" ]; then
        mv "$path.part" "$path"
    else
        rm -f "$path.part" "$path"
        echo "failed: $url" >&2
        failed=$((failed + 1))
    fi
done <<EOF
korean https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/resolve/5c6f574b8e2230adf4287b33e736d71b9fabd28e/inference.onnx 92f0b7785e64fc9090106a241cf4c1eb97472824558272751b88a2a4476d3a08
cyrillic https://huggingface.co/PaddlePaddle/cyrillic_PP-OCRv5_mobile_rec_onnx/resolve/2cef88145434beb8afa9dd82d77d799eb1ad7b29/inference.onnx 5371ee1ddaa7983cc62d0818d99e982b6804638c85e4f960d59a574094e172e5
greek https://huggingface.co/PaddlePaddle/el_PP-OCRv5_mobile_rec_onnx/resolve/8152b89d2ee0e1d4c92decab75fe75e5e3d836b6/inference.onnx 2acf17fcaea2bc81b878e311e6263b8885f48bb03796f75f9f30ed3242bbaa6d
arabic https://huggingface.co/PaddlePaddle/arabic_PP-OCRv5_mobile_rec_onnx/resolve/14aaedcd75825982689ecf5cd64ab33ee083215a/inference.onnx 799113ebf267fbe742deb99eb36e8d42c9ddc5291ceacf92add41b4d52a59110
EOF
echo "$((4 - failed)) of 4 language files in $out"
if [ "$failed" -gt 0 ]; then
    echo "$failed language files missing: their downloads failed (above)" >&2
    exit 2
fi
