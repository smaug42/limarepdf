# OCR models

`text-recognition.onnx` is PaddleOCR's text recognition model `PP-OCRv6_small_rec`, by
PaddlePaddle. `text-recognition-chars.txt` is its list of characters, one a line in the order of
the model's classes. Both are built into `limarepdf-core` and used for OCR.

- Source: <https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx>, revision
  `b8f84f0b80c529de40b4fbb3544b84fa7233a513` (last modified 2026-06-18)
- Model: the file `inference.onnx`, 21,159,378 bytes, SHA-256
  `5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634`
- Characters: `PostProcess.character_dict` of the same revision's `inference.yml`, one a line, in
  its order (18,708 lines)
- Licence: [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0), the licence's text in
  `LICENSE-APACHE` at the top of this repository and in release archives
- Changes: none. The model is distributed exactly as published (only renamed); the characters are
  the list as `inference.yml` gives it, written out one a line.

The model reads Chinese, Japanese and many other scripts. LimarePDF reads with it the language
chosen: Latin letters, Chinese or Japanese. For each, only that language's characters, and Latin
letters, digits and signs, are read (see `readable` in `src/ocr.rs`); the other characters' classes
are left out, so a Latin letter isn't read as a Greek or Cyrillic one that looks the same.

LimarePDF itself is MIT OR Apache-2.0.

## Language files

Korean, Cyrillic, Greek and Arabic are read with PaddleOCR's PP-OCRv5 mobile recognition models for
them, by PaddlePaddle, which aren't bundled: users download them and add them
(`src/ocr_languages.rs`, which pins each file by its size and SHA-256;
`tools/fetch-ocr-languages.sh` fetches them for the tests). Their characters are here, each its
model's `PostProcess.character_dict` from the same revision's `inference.yml`, one a line, in its
order, unchanged: a unit test checks each list's line count and SHA-256.

| Language | Source (Hugging Face, `PaddlePaddle/…`) | Revision (last modified) | `inference.onnx` | Characters |
| --- | --- | --- | --- | --- |
| Korean | [`korean_PP-OCRv5_mobile_rec_onnx`](https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx) | `5c6f574b8e2230adf4287b33e736d71b9fabd28e` (2026-05-26) | 13,418,787 bytes, SHA-256 `92f0b7785e64fc9090106a241cf4c1eb97472824558272751b88a2a4476d3a08` | `korean-chars.txt`, 11,945 lines |
| Cyrillic | [`cyrillic_PP-OCRv5_mobile_rec_onnx`](https://huggingface.co/PaddlePaddle/cyrillic_PP-OCRv5_mobile_rec_onnx) | `2cef88145434beb8afa9dd82d77d799eb1ad7b29` (2026-05-26) | 8,048,799 bytes, SHA-256 `5371ee1ddaa7983cc62d0818d99e982b6804638c85e4f960d59a574094e172e5` | `cyrillic-chars.txt`, 850 lines |
| Greek | [`el_PP-OCRv5_mobile_rec_onnx`](https://huggingface.co/PaddlePaddle/el_PP-OCRv5_mobile_rec_onnx) | `8152b89d2ee0e1d4c92decab75fe75e5e3d836b6` (2026-05-26) | 7,808,735 bytes, SHA-256 `2acf17fcaea2bc81b878e311e6263b8885f48bb03796f75f9f30ed3242bbaa6d` | `greek-chars.txt`, 354 lines |
| Arabic | [`arabic_PP-OCRv5_mobile_rec_onnx`](https://huggingface.co/PaddlePaddle/arabic_PP-OCRv5_mobile_rec_onnx) | `14aaedcd75825982689ecf5cd64ab33ee083215a` (2026-05-26) | 7,998,947 bytes, SHA-256 `799113ebf267fbe742deb99eb36e8d42c9ddc5291ceacf92add41b4d52a59110` | `arabic-chars.txt`, 747 lines |

- Licence: [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0), each model's and so
  its characters'; the licence's text in `LICENSE-APACHE` at the top of this repository and in
  release archives. The models aren't distributed with LimarePDF; their character lists are.
- As with the bundled model, only the language's own characters and Latin letters, digits and signs
  are read. Arabic's are read only where an installed font has them, as the text layer is written
  in installed fonts, and not the forms letters take joined (presentation forms) that its list has.

PaddleOCR's text *detection* model is not included: LimarePDF finds words with its own image
processing, and groups them into lines with [ocrs](https://github.com/robertknight/ocrs)' layout
analysis (see `src/ocr.rs`).
