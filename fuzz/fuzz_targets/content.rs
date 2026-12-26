//! Fuzzed bytes as a page's content stream, read as the app reads a page: its text, its
//! editable objects and its paragraphs. After a line `%LimarePDF private`, the rest is the
//! page's private data for LimarePDF (`/PieceInfo /LimarePDF /Private`, #241): the frames
//! and the indents and spacing it kept for the page's paragraphs, by which they are found
//! and read. The first paragraph read is then written again with more space after it and
//! its lines 1.5 apart, as the app writes one, and the page's paragraphs found again.
//! Before that, a copy of the page is resized onto A5 sideways (#248), its content scaled
//! to fit inside margins or kept at its size as the input's length says, and read again,
//! the frames and guides the private data keeps moving with it.
#![no_main]

mod page;

use libfuzzer_sys::fuzz_target;
use limarepdf_core::{ContentFit, LineSpacing, PaperWay, ParagraphFormat, Pdf, Resize};

/// The line that ends the content stream and starts the private data (`seeds::content` in
/// core's tests writes it so).
const PRIVATE: &[u8] = b"\n%LimarePDF private\n";

fuzz_target!(|data: &[u8]| {
    let at = data.windows(PRIVATE.len()).position(|w| w == PRIVATE);
    let (content, private) = match at {
        Some(i) => (&data[..i], Some(&data[i + PRIVATE.len()..])),
        None => (data, None),
    };
    let Ok(mut pdf) = Pdf::from_bytes(&page::around_with(content, private), None) else {
        return;
    };
    let _ = pdf.page_text(0);
    let _ = pdf.page_objects(0);
    let mut resized = pdf.clone();
    let fit = match data.len() % 2 {
        0 => ContentFit::ScaleToFit,
        _ => ContentFit::KeepSize,
    };
    let r = Resize {
        paper: (595.0, 420.0),
        way: PaperWay::AsEachPage,
        fit,
        margins: [18.0, 9.0, 18.0, 9.0],
    };
    if resized.resize_pages(&[0], &r).is_ok() {
        let _ = resized.page_objects(0);
        let _ = resized.page_blocks(0);
        let _ = resized.guides(0);
    }
    let Ok(blocks) = pdf.page_blocks(0) else {
        return;
    };
    if private.is_none() {
        return;
    }
    // A few paragraphs read with what the data keeps of them, the first written again.
    let words = pdf.document_words();
    let mut first = None;
    for block in blocks.iter().take(4) {
        let Ok(para) = pdf.paragraph(0, block, &words) else {
            continue;
        };
        let Ok(setting) = pdf.paragraph_setting(&para) else {
            continue;
        };
        let format = setting.format();
        first.get_or_insert((para, setting, format));
    }
    let Some((para, setting, format)) = first else {
        return;
    };
    let format = ParagraphFormat {
        after: format.after + 6.0,
        line: LineSpacing::Multiple(1.5),
        ..format
    };
    let how = (setting.edges(), para.frame.align, &format);
    let edited = pdf.edit_paragraph_decorated(&setting, &para.parts(), how, &[]);
    if edited.is_ok() {
        let _ = pdf.page_blocks(0);
    }
});
