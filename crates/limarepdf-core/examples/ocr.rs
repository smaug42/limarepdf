//! Print the text found in an image file, one line per text line.
//!
//! Usage: cargo run --release -p limarepdf-core --example ocr -- MODEL.onnx CHARACTERS.txt IMAGE
//! [LANGUAGE]
//!
//! MODEL.onnx is a PaddleOCR text recognition model, CHARACTERS.txt its characters, one a line.
//! LANGUAGE is the language whose characters are read: latin (the default), chinese, japanese,
//! korean, cyrillic, greek or arabic.

use limarepdf_core::OcrLanguage;

fn main() -> limarepdf_core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: ocr MODEL.onnx CHARACTERS.txt IMAGE [LANGUAGE]";
    let ([model, characters, image], language) = match &args[..] {
        [m, c, i] => ([m, c, i], OcrLanguage::Latin),
        [m, c, i, l] => match OcrLanguage::from_key(l) {
            Some(language) => ([m, c, i], language),
            None => anyhow::bail!("no language {l}"),
        },
        _ => anyhow::bail!("{usage}"),
    };
    let characters = std::fs::read_to_string(characters)?;
    let ocr = limarepdf_core::Ocr::new(std::fs::read(model)?, &characters, language)?;
    let img = image::open(image)?.to_luma8();
    for line in ocr.read(img.as_raw(), img.width(), img.height())? {
        println!("{}", line.text());
    }
    Ok(())
}
