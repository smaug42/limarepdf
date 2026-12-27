//! A one-page PDF around fuzzed content, shared by the `content`, `draw` and `redact`
//! targets: the page is 200 × 200 points, so drawing it stays small whatever the content says
//! (US Letter with private data, which is never drawn), and its resources name a standard
//! font (`/F1`) and a small picture (`/Im1`) for the content to use.

// `draw` and `redact` call this; `content` calls [`around_with`] alone, and each target builds
// this file.
#[allow(dead_code)]
pub fn around(content: &[u8]) -> Vec<u8> {
    around_with(content, None)
}

/// [`around`], the page keeping `private` as LimarePDF's private data
/// (`/PieceInfo /LimarePDF /Private`, a dictionary as a PDF writes one) when there is some
/// (#241's `content` target); the page is US Letter then, as the core tests that seed it
/// make theirs, so that the places the data keeps are the page's. Never drawn.
pub fn around_with(content: &[u8], private: Option<&[u8]>) -> Vec<u8> {
    let (size, piece) = match private {
        None => (&b"200 200"[..], Vec::new()),
        Some(p) => (
            &b"612 792"[..],
            [&b" /PieceInfo << /LimarePDF << /Private "[..], p, b" >> >>"].concat(),
        ),
    };
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        [
            &b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 "[..],
            size,
            b"] /Contents 4 0 R \
              /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >>",
            &piece,
            b" >>",
        ]
        .concat(),
        [
            format!("<< /Length {} >>\nstream\n", content.len()).as_bytes(),
            content,
            b"\nendstream",
        ]
        .concat(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        b"<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
           /BitsPerComponent 8 /Length 4 >>\nstream\n\x00\x40\x80\xff\nendstream"
            .to_vec(),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend_from_slice(o);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    let size = objects.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for o in offsets {
        pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}
