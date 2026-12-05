//! Recognised text made editable (#229): each line whose print matches a font closely is
//! written as ordinary text in that font, at its size and in its colour, where it was printed,
//! and its print is taken out of the scan; a line that can't be is left recognised, with why.
//! Opt-in, Poppler reads the text once and finds the print gone:
//! `cargo test -p limarepdf-core --test all -- --ignored ocr_editable::cross_check`.

use crate::common;

use common::compare::cer;
use common::saved::{tools, Saved};
use common::tool::Scratch;
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, GrayImage, Luma};
use limarepdf_core::{
    add_font_files, render, text_width, typeface, EditableFonts, Family, FontChoice, LanguageFiles,
    ObjectKind, Ocr, OcrLanguage, OcrResult, PageObject, Pdf, TextEdit, Tilt,
};
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream};
use std::io::Write;
use std::sync::OnceLock;

/// The lines of [`sheet_page`], printed in standard fonts, which hayro draws in Foxit's faces,
/// not in Liberation's: each one's font as written, its size, its baseline from the page's top
/// and its text, from x 24.
const SHEET: [(&str, f32, f32, &str); 6] = [
    ("Helvetica-Bold", 14.0, 36.0, "Harbour Office Notice"),
    (
        "Times-Roman",
        12.0,
        64.0,
        "The harbour office opens at seven every morning,",
    ),
    (
        "Times-Roman",
        12.0,
        80.0,
        "and the first ferry leaves for the island at eight.",
    ),
    (
        "Times-Roman",
        12.0,
        96.0,
        "Tickets bought on board cost two euros more.",
    ),
    ("Courier", 10.0, 122.0, "Ref. HX-2207, valid until 30 June."),
    (
        "Helvetica",
        11.0,
        146.0,
        "Lost property is kept for a month.",
    ),
];

/// A 5 x 2.5 inch page of SHEET, a rule under its heading and a black square at its right: a
/// logo, which isn't text.
fn sheet_page() -> Pdf {
    let mut content = String::from("0 g 24 135.6 312 0.8 re f 290 20 50 50 re f\n");
    for (font, size, y, text) in SHEET {
        let y = 180.0 - y;
        content.push_str(&format!("BT /{font} {size} Tf 24 {y} Td ({text}) Tj ET\n"));
    }
    let fonts = ["Helvetica-Bold", "Times-Roman", "Courier", "Helvetica"];
    page_in(360.0, 180.0, &fonts, content)
}

/// A `w` x `h` point page drawing `content`, which names each of `fonts` (standard fonts) by
/// its own name.
fn page_in(w: f32, h: f32, fonts: &[&str], content: String) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, w, h).unwrap();
    let mut res = Dictionary::new();
    for &f in fonts {
        res.set(f, standard(&mut p, f));
    }
    let cs = (p.doc).add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", cs);
    d.set("Resources", dictionary! { "Font" => res });
    p
}

fn standard(p: &mut Pdf, font: &str) -> ObjectId {
    p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => font, "Encoding" => "WinAnsiEncoding",
    })
}

/// Page `page` of `p` (0-based) as hayro draws it at 300 dpi, in grey.
fn gray(p: &mut Pdf, page: usize) -> GrayImage {
    let hp = render::load(p.snapshot().unwrap(), None).unwrap();
    let b = render::Renderer::new(&hp)
        .render(page, 300.0 / 72.0)
        .unwrap();
    luma(&b)
}

fn luma(b: &render::Bitmap) -> GrayImage {
    GrayImage::from_fn(b.width as u32, b.height as u32, |x, y| {
        Luma([b.rgba[(y as usize * b.width + x as usize) * 4]])
    })
}

/// How a scan's picture is stored.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Flate,
    Jpeg,
    /// Black and white, darker than 128 black: CCITT group 4.
    Ccitt,
    /// Black and white, darker than 128 black: JBIG2, a generic region coded MMR.
    Jbig2,
}

/// [`sheet_page`] scanned at 300 dpi as a picture of `kind`.
fn sheet_scan(kind: Kind) -> Pdf {
    let mut sheet = sheet_page();
    scan_of(&gray(&mut sheet, 0), kind)
}

/// `img` scanned at 300 dpi: a page drawing it alone, as a picture of `kind`.
fn scan_of(img: &GrayImage, kind: Kind) -> Pdf {
    scan_at(img, kind, 300.0)
}

/// `img` scanned at `dpi`, as [`scan_of`].
fn scan_at(img: &GrayImage, kind: Kind, dpi: f32) -> Pdf {
    let (w, h) = img.dimensions();
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
        "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
    };
    let black = |p: &Luma<u8>| p[0] < 128;
    let data = match kind {
        Kind::Flate => {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
            z.write_all(img.as_raw()).unwrap();
            dict.set("Filter", "FlateDecode");
            z.finish().unwrap()
        }
        Kind::Jpeg => {
            let mut out = Vec::new();
            JpegEncoder::new_with_quality(&mut out, 75)
                .encode(img.as_raw(), w, h, ExtendedColorType::L8)
                .unwrap();
            dict.set("Filter", "DCTDecode");
            out
        }
        Kind::Ccitt => {
            dict.set("BitsPerComponent", 1);
            dict.set("Filter", "CCITTFaxDecode");
            let parms = dictionary! { "K" => -1, "Columns" => w as i64, "Rows" => h as i64 };
            dict.set("DecodeParms", parms);
            mmr(img, black)
        }
        Kind::Jbig2 => {
            dict.set("BitsPerComponent", 1);
            dict.set("Filter", "JBIG2Decode");
            jbig2(w, h, &mmr(img, black))
        }
    };
    picture_page(w, h, dpi, Stream::new(dict, data))
}

/// A page drawing `picture`, `w` x `h` pixels, alone at `dpi`, named Im1 in its resources.
fn picture_page(w: u32, h: u32, dpi: f32, picture: Stream) -> Pdf {
    let (pw, ph) = (w as f32 * 72.0 / dpi, h as f32 * 72.0 / dpi);
    let mut p = Pdf::new();
    p.insert_blank(0, pw, ph).unwrap();
    let pic = p.doc.add_object(picture);
    let content = format!("q {pw} 0 0 {ph} 0 0 cm /Im1 Do Q");
    let cs = (p.doc).add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", cs);
    d.set(
        "Resources",
        dictionary! { "XObject" => dictionary! { "Im1" => pic } },
    );
    p
}

/// `img` coded MMR (CCITT group 4), black where `black` says.
fn mmr(img: &GrayImage, black: impl Fn(&Luma<u8>) -> bool) -> Vec<u8> {
    let mut enc = fax::encoder::Encoder::new(fax::VecWriter::new());
    for y in 0..img.height() {
        let pels = (0..img.width()).map(|x| match black(img.get_pixel(x, y)) {
            true => fax::Color::Black,
            false => fax::Color::White,
        });
        enc.encode_line(pels, img.width()).unwrap();
    }
    enc.finish().unwrap().finish()
}

/// A JBIG2 page as PDF holds one, with no file header: its page information and one
/// immediate generic region, `w` x `h`, of `mmr`.
fn jbig2(w: u32, h: u32, mmr: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // Page information: size, no resolution, flags, not striped.
    let mut info = [w.to_be_bytes(), h.to_be_bytes(), [0; 4], [0; 4]].concat();
    info.extend([0, 0, 0]);
    segment(&mut out, 0, 48, &info);
    // The region: size, at 0,0, drawn over the page with OR; coded MMR.
    let mut region = [w.to_be_bytes(), h.to_be_bytes(), [0; 4], [0; 4]].concat();
    region.extend([0, 1]);
    region.extend(mmr);
    segment(&mut out, 1, 38, &region);
    out
}

/// A JBIG2 segment, number `n`, of type `kind`, on page 1, referring to none.
fn segment(out: &mut Vec<u8>, n: u32, kind: u8, data: &[u8]) {
    out.extend(n.to_be_bytes());
    out.extend([kind, 0, 1]);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
}

/// The objects of the pictures page `page` (0-based) names in its resources.
fn pictures(p: &Pdf, page: usize) -> Vec<ObjectId> {
    let id = p.page_ids()[page];
    let dict = |o: &Object| p.doc.dereference(o).unwrap().1.as_dict().unwrap().clone();
    let res = dict(p.doc.get_dictionary(id).unwrap().get(b"Resources").unwrap());
    let xobjects = dict(res.get(b"XObject").unwrap());
    (xobjects.iter())
        .filter_map(|(_, o)| o.as_reference().ok())
        .collect()
}

/// How page 1's one picture is stored: its filter.
fn filter(p: &Pdf) -> String {
    let pics = pictures(p, 0);
    assert_eq!(pics.len(), 1, "{pics:?}");
    let s = p.doc.get_object(pics[0]).unwrap().as_stream().unwrap();
    let f = s.dict.get(b"Filter").unwrap();
    let f = match f {
        Object::Array(a) => &a[0],
        f => f,
    };
    String::from_utf8_lossy(f.as_name().unwrap()).into_owned()
}

/// Page 1's picture at its own pixels, as it shows.
fn picture(p: &Pdf) -> GrayImage {
    let objs = p.page_objects(0).unwrap();
    let pic = objs.iter().find(|o| o.kind == ObjectKind::Image);
    luma(&p.picture_pixels(0, pic.expect("the scan").id).unwrap())
}

/// Page 1's lines of text, seen and not.
fn lines(p: &Pdf) -> Vec<PageObject> {
    let objs = p.page_objects(0).unwrap();
    objs.into_iter()
        .filter(|o| o.kind == ObjectKind::Text)
        .collect()
}

/// The text seen in `lines` across baseline `y` (from the page's top), of print `size`.
fn row(lines: &[PageObject], y: f32, size: f32) -> Vec<&PageObject> {
    let mid = y - 0.3 * size;
    (lines.iter())
        .filter(|o| !o.hidden && o.bbox[1] < mid && o.bbox[3] > mid)
        .collect()
}

/// A font's family, as one of the standard ones its face is metric-compatible with, and
/// whether it is bold and italic, from its name: standard or Liberation's.
fn style(name: &str) -> (&'static str, bool, bool) {
    let family = match name {
        n if n.contains("Times") || n.contains("Serif") => "Times",
        n if n.contains("Courier") || n.contains("Mono") => "Courier",
        n if n.contains("Helvetica") || n.contains("Sans") => "Helvetica",
        _ => "another",
    };
    let italic = name.contains("Italic") || name.contains("Oblique");
    (family, name.contains("Bold"), italic)
}

/// Share of the words in `lines` found in `text`, ignoring end punctuation.
fn recall_of(lines: &[&str], text: &str) -> f32 {
    let strip = |w: &str| w.trim_matches(|c: char| ".,;:".contains(c)).to_string();
    let got: Vec<String> = text.split_whitespace().map(strip).collect();
    let want: Vec<String> = (lines.iter().flat_map(|l| l.split_whitespace()))
        .map(strip)
        .collect();
    let hits = want.iter().filter(|w| got.contains(w)).count();
    hits as f32 / want.len() as f32
}

/// Whether `r` is page 1's alone, `lines` made editable and none left.
fn all_converted(r: &[(usize, OcrResult)], lines: usize) -> bool {
    matches!(r, [(0, OcrResult::Converted { lines: l, left, .. })] if *l == lines && left.is_empty())
}

/// The boxes of line `o`'s characters but its spaces, in points.
fn glyph_boxes(o: &PageObject) -> Vec<[f32; 4]> {
    let (x, b) = (o.baseline.unwrap().0, o.bbox);
    let chars = o
        .text
        .as_deref()
        .unwrap_or("")
        .chars()
        .zip(o.stops.windows(2));
    (chars.filter(|(c, _)| !c.is_whitespace()))
        .map(|(_, s)| [x + s[0], b[1], x + s[1], b[3]])
        .collect()
}

/// That page 1's picture, which was `before`, has no ink (darker than 128) left under its text
/// seen, in the box of any character but a space (ink between words, which recognition left
/// out, is kept), and is as it was elsewhere: away from the lines' boxes by 2 points, exactly
/// when `exact` (a picture stored without loss), else within JPEG's error.
fn print_gone(p: &Pdf, before: &GrayImage, exact: bool) {
    let now = picture(p);
    let seen: Vec<PageObject> = lines(p).into_iter().filter(|o| !o.hidden).collect();
    let glyphs: Vec<[f32; 4]> = seen.iter().flat_map(glyph_boxes).collect();
    let ink = (now.enumerate_pixels())
        .filter(|&(x, y, px)| px[0] < 128 && inside(&glyphs, x, y, 0.0))
        .count();
    assert_eq!(ink, 0, "ink left in the lines' boxes");
    same_away(p, before, exact);
}

/// Whether the pixel `x`, `y` of a picture drawn at 300 dpi over a page is in one of `boxes`
/// (points) grown by `grow` points.
fn inside(boxes: &[[f32; 4]], x: u32, y: u32, grow: f32) -> bool {
    let k = 300.0 / 72.0;
    let (x, y) = (x as f32 / k, y as f32 / k);
    (boxes.iter())
        .any(|b| x >= b[0] - grow && x <= b[2] + grow && y >= b[1] - grow && y <= b[3] + grow)
}

/// That page 1's picture, which was `before`, is as it was away from the lines of text seen
/// by 2 points: exactly when `exact`, else within JPEG's error.
fn same_away(p: &Pdf, before: &GrayImage, exact: bool) {
    let now = picture(p);
    assert_eq!(now.dimensions(), before.dimensions());
    let seen: Vec<PageObject> = lines(p).into_iter().filter(|o| !o.hidden).collect();
    let lines: Vec<[f32; 4]> = seen.iter().map(|o| o.bbox).collect();
    let (mut away, mut off, mut most) = (0u64, 0u64, 0u8);
    for (x, y, px) in now.enumerate_pixels() {
        if !inside(&lines, x, y, 2.0) {
            let d = px[0].abs_diff(before.get_pixel(x, y)[0]);
            away += 1;
            off += d as u64;
            most = most.max(d);
        }
    }
    match exact {
        true => assert_eq!(most, 0, "the picture changed away from the lines"),
        false => {
            let mean = off as f64 / away as f64;
            assert!(
                mean <= 2.0,
                "the picture changed away from the lines: {mean} a pixel"
            );
        }
    }
}

/// Share of `a`'s ink (darker than 128) with ink of `b` within 2 pixels: 0.5 points at 300
/// dpi.
fn near(a: &GrayImage, b: &GrayImage) -> f32 {
    let dark = |x: i64, y: i64| {
        let inside = x >= 0 && y >= 0 && x < b.width() as i64 && y < b.height() as i64;
        inside && b.get_pixel(x as u32, y as u32)[0] < 128
    };
    let (mut ink, mut met) = (0, 0);
    for (x, y, _) in a.enumerate_pixels().filter(|(_, _, px)| px[0] < 128) {
        ink += 1;
        let (x, y) = (x as i64, y as i64);
        if (-2..=2).any(|dy| (-2..=2).any(|dx| dark(x + dx, y + dy))) {
            met += 1;
        }
    }
    met as f32 / ink as f32
}

/// A scan's lines, read first, are written as ordinary text in the font they were printed in
/// (family and weight), within 5% of its size, in black, each line one line of text where it
/// was printed, so that the page looks as the scan did; a paragraph's lines at one size, as
/// editing it as one needs. Their print is gone from the picture, the rest of it (a rule, a
/// logo, the paper) exactly as it was; no recognised text is left; a line can be edited.
#[test]
fn a_scans_lines_are_written_in_their_font_where_they_were_printed() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = sheet_scan(Kind::Flate);
    let scan = gray(&mut p, 0);
    let before = picture(&p);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 6), "{r:?}");
    let all = lines(&p);
    assert!(!all.iter().any(|o| o.hidden), "recognised text left");
    let mut paragraph = Vec::new();
    for (font, size, y, text) in SHEET {
        let row = row(&all, y, size);
        assert_eq!(row.len(), 1, "{text:?} isn't one line: {row:?}");
        let o = row[0];
        let read = o.text.as_deref().unwrap_or("");
        assert!(recall_of(&[text], read) >= 0.8, "{text:?} read {read:?}");
        let name = o.font_name.as_deref().unwrap_or("");
        assert_eq!(style(name), style(font), "{text:?} in {name}");
        let got = o.font_size.unwrap();
        assert!(
            (got - size).abs() <= 0.05 * size,
            "{text:?} at {got}, not {size}"
        );
        let fill = o.fill.unwrap();
        assert!(fill.iter().all(|&c| c < 0.15), "{text:?} in {fill:?}");
        if font == "Times-Roman" {
            paragraph.push(got);
        }
    }
    assert!(paragraph.windows(2).all(|w| w[0] == w[1]), "{paragraph:?}");
    print_gone(&p, &before, true);
    let now = gray(&mut p, 0);
    let (was_kept, is_was) = (near(&scan, &now), near(&now, &scan));
    assert!(was_kept >= 0.85, "{was_kept} of the scan's print is drawn");
    assert!(
        is_was >= 0.85,
        "{is_was} of what is drawn is the scan's print"
    );

    let line = row(&all, 64.0, 12.0)[0].clone();
    let edit = TextEdit {
        text: "The harbour office opens at six every morning,".into(),
        font: None,
        size: None,
        color: None,
        parts: Vec::new(),
    };
    p.edit_text(0, line.id, &edit).unwrap();
    let edited = lines(&p)
        .into_iter()
        .find(|o| o.text.as_deref() == Some(&edit.text));
    assert!(edited.is_some_and(|o| !o.hidden), "{:?}", lines(&p));
}

/// The strings the first page of `saved`, one page, shows in its content while it draws text
/// invisibly (`3 Tr`), as lopdf reads the content.
fn shown_invisibly(saved: &Saved) -> Vec<Vec<u8>> {
    let doc = &saved.doc;
    let pages = doc.catalog().unwrap().get(b"Pages").unwrap();
    let pages = doc.get_dictionary(pages.as_reference().unwrap()).unwrap();
    let kids = pages.get(b"Kids").unwrap().as_array().unwrap();
    let content = doc.get_page_content(kids[0].as_reference().unwrap());
    let ops = lopdf::content::Content::decode(&content)
        .unwrap()
        .operations;
    let (mut mode, mut stack, mut out) = (0.0, Vec::new(), Vec::new());
    for op in ops {
        match op.operator.as_str() {
            "q" => stack.push(mode),
            "Q" => mode = stack.pop().unwrap_or(0.0),
            "Tr" => mode = op.operands[0].as_float().unwrap(),
            "Tj" | "TJ" | "'" | "\"" if mode == 3.0 => {
                for o in &op.operands {
                    match o {
                        Object::String(s, _) => out.push(s.clone()),
                        Object::Array(a) => out.extend(a.iter().filter_map(|o| match o {
                            Object::String(s, _) => Some(s.clone()),
                            _ => None,
                        })),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Saved and read again, a page made editable shows none of its recognised text (drawn
/// invisibly, which it did before) and holds one picture, the one the page shows, its print
/// taken out: the picture as it was isn't left in the file, reachable or not.
#[test]
fn the_saved_file_keeps_neither_recognised_text_nor_the_print() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = sheet_scan(Kind::Flate);
    let before = picture(&p);
    p.ocr_pages(&[0], &ocr).unwrap();
    let old = pictures(&p, 0)[0];
    let was = p.doc.get_object(old).unwrap().as_stream().unwrap();
    let was = was.content.clone();
    let holds = |s: &Saved| s.bytes.windows(was.len()).any(|w| w == was);
    let saved = Saved::of(&mut p);
    assert!(!shown_invisibly(&saved).is_empty(), "no recognised text");
    assert!(holds(&saved), "the scan isn't saved as it was stored");

    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 6), "{r:?}");
    print_gone(&p, &before, true);
    let saved = Saved::of(&mut p);
    let left = shown_invisibly(&saved);
    assert!(left.is_empty(), "recognised text left: {left:?}");
    assert_eq!(saved.unreachable(), []);
    assert!(!holds(&saved), "the scan as it was is still in the file");
    let image = |s: &&Stream| {
        let kind = s.dict.get(b"Subtype").and_then(Object::as_name);
        matches!(kind, Ok(b"Image"))
    };
    let pics: Vec<&Stream> = (saved.doc.objects.values())
        .filter_map(|o| o.as_stream().ok())
        .filter(image)
        .collect();
    assert_eq!(pics.len(), 1, "pictures in the file");
    let samples = pics[0].decompressed_content().unwrap();
    assert!(
        samples == picture(&p).into_raw(),
        "the saved picture isn't the one shown"
    );
}

/// Two columns of 11-point Helvetica, an em and a half apart, stay apart, a line each a row:
/// recognition's pieces of a row are joined into one line only where no column starts
/// between them, as the sheet's Courier line is.
#[test]
fn columns_close_together_stay_apart() {
    const LEFT: [&str; 5] = [
        "The ferry runs daily from",
        "the harbour to the island",
        "and back again at noon on",
        "weekdays, and twice a day",
        "in the summer months too.",
    ];
    const RIGHT: [&str; 5] = [
        "Tickets are sold on board",
        "or at the office by the",
        "quay, which opens at seven",
        "every morning of the week",
        "but not on public holidays.",
    ];
    let size = 11.0;
    let widest = LEFT.iter().map(|t| text_width(t, size)).fold(0.0, f32::max);
    let right = 24.0 + widest + 1.5 * size;
    let mut content = String::new();
    for (i, (l, r)) in LEFT.iter().zip(RIGHT).enumerate() {
        let y = 180.0 - (40.0 + 16.0 * i as f32);
        content.push_str(&format!("BT /Helvetica {size} Tf 24 {y} Td ({l}) Tj ET\n"));
        content.push_str(&format!(
            "BT /Helvetica {size} Tf {right} {y} Td ({r}) Tj ET\n"
        ));
    }
    let mut page = page_in(360.0, 180.0, &["Helvetica"], content);
    let mut p = scan_of(&gray(&mut page, 0), Kind::Flate);
    let r = (p.ocr_to_text(&[0], &Ocr::bundled().unwrap(), EditableFonts::Any)).unwrap();
    assert!(all_converted(&r, 10), "{r:?}");
    let all = lines(&p);
    for i in 0..5 {
        let row = row(&all, 40.0 + 16.0 * i as f32, size);
        assert_eq!(row.len(), 2, "{row:?}");
    }
}

/// Rows of 12-point Courier recognised in pieces, split at a space where a piece of another row
/// three lines down starts too, as a fixed-width face's letters line up: each row is one line
/// all the same. Only a gap wider than words leave is a column's gutter.
#[test]
fn a_fixed_width_rows_pieces_are_joined_where_others_line_up() {
    fixed_width_rows(0.0);
}

/// The same rows printed tilted a degree, up or down to the right: a piece's words lie higher
/// or lower than the one before's, though not where they meet. Each row is one line.
#[test]
fn a_tilted_rows_pieces_are_joined() {
    fixed_width_rows(1.0);
    fixed_width_rows(-1.0);
}

/// Rows of 12-point Courier, printed tilted `tilt` degrees up to the right, and the long ones
/// recognised in two pieces, as LimarePDF's OCR writes a tilted page's lines.
fn fixed_width_rows(tilt: f32) {
    const ROWS: [&str; 4] = [
        "Please wipe your boots before coming inside.",
        "Tickets are sold on board.",
        "Lost keys are kept.",
        "Several gulls argued over the drying nets.",
    ];
    let (s, c) = tilt.to_radians().sin_cos();
    let y = |i: usize| 40.0 + 14.0 * i as f32;
    let mut content = String::new();
    for (i, text) in ROWS.iter().enumerate() {
        content.push_str(&format!(
            "BT /Courier 12 Tf {c} {s} {} {c} 16 {} Tm ({text}) Tj ET\n",
            -s,
            144.0 - y(i)
        ));
    }
    let mut p = scan_of(
        &gray(&mut page_in(360.0, 144.0, &["Courier"], content), 0),
        Kind::Flate,
    );
    // The long rows recognised in two pieces, the second from the 38th letter, each row level
    // where it crosses the text's middle.
    let middle = 7.2 * ROWS[0].len() as f32 / 2.0;
    let mut layer = String::new();
    for (i, text) in ROWS.iter().enumerate() {
        let pieces = match text.len() > 37 {
            true => vec![(0, &text[..36]), (37, &text[37..])],
            false => vec![(0, *text)],
        };
        for (at, piece) in pieces {
            let x = 16.0 + 7.2 * at as f32 * c;
            layer.push_str(&format!(
                "BT 3 Tr /R 12 Tf {x} {} Td ({piece}) Tj ET\n",
                144.0 - y(i) + middle * s / c
            ));
        }
    }
    let font = standard(&mut p, "Courier");
    recognised(&mut p, &layer, &[("R", font)]);
    let r = (p.ocr_to_text(&[0], &Ocr::bundled().unwrap(), EditableFonts::Any)).unwrap();
    assert!(all_converted(&r, 4), "{tilt}°: {r:?}");
    let all = lines(&p);
    for (i, text) in ROWS.iter().enumerate() {
        let row = row(&all, y(i), 12.0);
        assert!(
            matches!(&row[..], [o] if o.text.as_deref() == Some(*text)),
            "{tilt}°, {text:?}: {row:?}"
        );
    }
}

/// The lines of [`wide_page`], as [`SHEET`]'s: each one's font, size, baseline from the page's
/// top and text, from x 24, across most of the page.
const WIDE: [(&str, f32, f32, &str); 6] = [
    (
        "Helvetica-Bold",
        14.0,
        36.0,
        "Harbour Office Notice for the Summer Season",
    ),
    (
        "Times-Roman",
        12.0,
        64.0,
        "The harbour office opens at seven every morning, and the first ferry leaves at eight.",
    ),
    (
        "Times-Roman",
        12.0,
        80.0,
        "Tickets bought on board cost two euros more than those bought at the office window.",
    ),
    (
        "Times-Roman",
        12.0,
        96.0,
        "Bicycles travel free on the morning ferries, but they must stay on the lower deck.",
    ),
    (
        "Helvetica",
        11.0,
        124.0,
        "Lost property is kept at the office for a month, then given to the island school.",
    ),
    (
        "Helvetica",
        11.0,
        140.0,
        "Timetables for the winter are printed in October and posted on the quay.",
    ),
];

/// An 8 x 2.5 inch page of [`WIDE`], turned `tilt` degrees anticlockwise about its middle.
fn wide_page(tilt: f32) -> Pdf {
    let mut content = String::new();
    for (font, size, y, text) in WIDE {
        let y = 180.0 - y;
        content.push_str(&format!("BT /{font} {size} Tf 24 {y} Td ({text}) Tj ET\n"));
    }
    let fonts = ["Helvetica-Bold", "Times-Roman", "Helvetica"];
    let mut p = page_in(576.0, 180.0, &fonts, content);
    turned(&mut p, tilt);
    p
}

/// That page 1 of `p` has each of [`WIDE`] written as one line seen where it was printed before
/// its page was turned: from x 24 on its baseline, within a point, its words as printed.
fn wide_lines_level(p: &Pdf, what: &str) {
    let all = lines(p);
    for (_, size, y, text) in WIDE {
        let row = row(&all, y, size);
        let [o] = &row[..] else {
            panic!("{what}, {text:?}: {row:?}");
        };
        let read = o.text.as_deref().unwrap_or("");
        let found = recall_of(&[text], read) >= 0.8;
        assert!(found, "{what}: {text:?} read {read:?}");
        let (x, b) = o.baseline.unwrap();
        assert!(
            (x - 24.0).abs() <= 1.0 && (b - y).abs() <= 1.0,
            "{what}: {text:?} written from {x}, {b}, not 24, {y}"
        );
    }
}

/// How page 1 was tilted, as `r` tells it made editable.
fn tilt_of(r: &[(usize, OcrResult)]) -> Option<Tilt> {
    match r {
        [(0, OcrResult::Converted { tilt, .. })] => tilt.clone(),
        _ => None,
    }
}

/// The quantisation tables of the JPEG `data`: its DQT segments' contents.
fn quantisation(data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 2;
    while i + 4 <= data.len() && data[i] == 0xFF && data[i + 1] != 0xDA {
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if data[i + 1] == 0xDB {
            out.push(data[i + 4..i + 2 + len].to_vec());
        }
        i += 2 + len;
    }
    out
}

/// The quantisation tables of a grey JPEG written at `quality`.
fn tables_at(quality: u8) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode(&[128; 64], 8, 8, ExtendedColorType::L8)
        .unwrap();
    quantisation(&out)
}

/// [`wide_page`] tilted `tilt` degrees and scanned as a picture of `kind`, read and made
/// editable: straightened first, each line is written where its print is then, level, where it
/// was printed before the page was turned, and no print is left in the picture, a piece of a
/// line's beside it, say. The picture is written once, as it was stored: a JPEG at the quality a
/// JPEG of its own is written back at, 5 more than its 75, CCITT as CCITT. Saved, it is the
/// only picture in the file.
fn straightened(kind: Kind, tilt: f32) {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scan_of(&gray(&mut wide_page(tilt), 0), kind);
    let what = format!("{kind:?}, {tilt}°");
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 6), "{what}: {r:?}");
    // Tilted anticlockwise, its lines run up to the right.
    match tilt_of(&r) {
        Some(Tilt::Straightened(a)) => assert!((a + tilt).abs() <= 0.15, "{what}: {a}°"),
        t => panic!("{what}: {t:?}"),
    }
    wide_lines_level(&p, &what);
    let ink = picture(&p).pixels().filter(|px| px[0] < 128).count();
    assert_eq!(ink, 0, "{what}: print left");
    let pic = pictures(&p, 0)[0];
    let stored = &p.doc.get_object(pic).unwrap().as_stream().unwrap().content;
    match kind {
        Kind::Jpeg => {
            assert_eq!(filter(&p), "DCTDecode", "{what}");
            let once = quantisation(stored) == tables_at(80);
            assert!(once, "{what}: written twice");
        }
        _ => assert_eq!(filter(&p), "CCITTFaxDecode", "{what}"),
    }
    let saved = Saved::of(&mut p);
    assert_eq!(saved.unreachable(), [], "{what}");
    let image = |s: &&Stream| {
        let subtype = s.dict.get(b"Subtype").and_then(Object::as_name);
        subtype.is_ok_and(|n| n == b"Image")
    };
    let images = (saved.doc.objects.values())
        .filter_map(|o| o.as_stream().ok())
        .filter(image)
        .count();
    assert_eq!(images, 1, "{what}: pictures in the file");
}

/// #352: a scan tilted 2.5° either way, its lines across most of the page, is straightened as
/// Optimise straightens it before its text is made editable.
#[test]
fn a_tilted_scan_is_straightened_and_its_lines_written_level() {
    straightened(Kind::Jpeg, 2.5);
    straightened(Kind::Ccitt, -2.5);
}

/// [`wide_page`] tilted 2.5° and scanned lying on its side, read and made editable: turned
/// upright on screen when it is read, it is straightened too, and each line written level where
/// it was printed.
#[test]
fn a_tilted_scan_on_its_side_is_straightened() {
    let ocr = Ocr::bundled().unwrap();
    let side = image::imageops::rotate90(&gray(&mut wide_page(2.5), 0));
    let mut p = scan_of(&side, Kind::Flate);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 6), "{r:?}");
    let straightened =
        matches!(tilt_of(&r), Some(Tilt::Straightened(a)) if (a + 2.5).abs() <= 0.15);
    assert!(straightened, "{r:?}");
    let (w, h) = p.page_size(0).unwrap();
    let kept = (w - 576.0).abs() < 0.5 && (h - 180.0).abs() < 0.5;
    assert!(kept, "{w} x {h}");
    wide_lines_level(&p, "on its side");
    let ink = picture(&p).pixels().filter(|px| px[0] < 128).count();
    assert_eq!(ink, 0, "print left");
}

/// [`wide_page`] tilted 2.5°, with a line of text of its own, as a page number, isn't
/// straightened: its own text would no longer be where it shows. It is made editable as it is,
/// its picture not turned and its own text where it was, and the report says how far it is
/// tilted and why it was left so.
#[test]
fn a_tilted_page_with_text_of_its_own_is_left_tilted() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scan_of(&gray(&mut wide_page(2.5), 0), Kind::Flate);
    let font = FontChoice::default();
    p.add_text(0, (520.0, 170.0), "Page 3", font, 8.0, [0.0; 3])
        .unwrap();
    let before = picture(&p);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    match tilt_of(&r) {
        Some(Tilt::Left(a, why)) => {
            assert!((a + 2.5).abs() <= 0.15, "{a}°");
            assert_eq!(why, "the page has text of its own");
        }
        t => panic!("{t:?}: {r:?}"),
    }
    not_turned(&p, &before);
    let all = lines(&p);
    let own = all.iter().find(|o| o.text.as_deref() == Some("Page 3"));
    let (x, y) = own.and_then(|o| o.baseline).expect("its own text");
    let kept = (x - 520.0).abs() < 0.1 && (y - 170.0).abs() < 0.1;
    assert!(kept, "moved to {x}, {y}");
}

/// That page 1's picture, which was `before`, wasn't turned: print was taken out of it, and
/// nothing is dark where nothing was.
fn not_turned(p: &Pdf, before: &GrayImage) {
    let now = picture(p);
    assert_eq!(now.dimensions(), before.dimensions());
    let dark = |px: &Luma<u8>| px[0] < 128;
    let new = (now.enumerate_pixels())
        .filter(|&(x, y, px)| dark(px) && !dark(before.get_pixel(x, y)))
        .count();
    assert_eq!(new, 0, "ink where there was none");
}

/// [`wide_page`] tilted 0.6°, under the tilt recognition straightens a page at, is straightened
/// all the same, as Optimise would: measured, a 0.6° turn written level gains more lines than
/// the turn's resampling costs (photocopies of the CJK sheets, 20 more; a 100-dpi fax tilted 0.3°,
/// 1 to 3 fewer) (#352).
#[test]
fn a_page_tilted_under_a_degree_is_straightened_too() {
    straightened(Kind::Jpeg, 0.6);
}

/// [`wide_page`] tilted 2.5° and recognised by another app as LimarePDF writes a tilted page's
/// lines, each level where it crosses the middle of the page's text, its fifth line in a font
/// that reads as Arabic, which LimarePDF can't write seen. Straightened, that line is left
/// recognised, its text as it was (nothing is read again, so a correction made to it stays), and
/// moved with its print, on it where it was printed; the others are written there.
#[test]
fn a_line_left_recognised_moves_with_its_print() {
    let tilt = 2.5f32;
    let mut p = scan_of(&gray(&mut wide_page(tilt), 0), Kind::Flate);
    let (latin, arabic) = (standard(&mut p, "Helvetica"), reads_arabic(&mut p));
    // Where a point of the page, from its top, is printed turned: in PDF's space, y up.
    let (s, c) = tilt.to_radians().sin_cos();
    let at = |x: f32, y: f32| {
        let (dx, dy) = (x - 288.0, 90.0 - y);
        (288.0 + c * dx - s * dy, 90.0 + s * dx + c * dy)
    };
    // Where each line's print starts and ends on the page level, as a recogniser finds it.
    let level = gray(&mut wide_page(0.0), 0);
    let k = 300.0 / 72.0;
    let ends = WIDE.map(|(_, size, y, _)| {
        let rows = ((y - size) * k) as u32..((y + 0.3 * size) * k) as u32;
        (level.enumerate_pixels())
            .filter(|&(_, py, px)| rows.contains(&py) && px[0] < 128)
            .fold((f32::MAX, f32::MIN), |(lo, hi), (x, ..)| {
                (lo.min(x as f32 / k), hi.max((x + 1) as f32 / k))
            })
    });
    let middle = (ends.iter().map(|e| e.0).fold(f32::MAX, f32::min)
        + ends.iter().map(|e| e.1).fold(f32::MIN, f32::max))
        / 2.0;
    let mut layer = String::new();
    for (i, ((_, size, y, text), (x0, x1))) in WIDE.into_iter().zip(ends).enumerate() {
        // Level, across its print as the print runs, where it crosses the middle.
        let ((from, _), (to, _), (_, crosses)) = (at(x0, y), at(x1, y), at(middle, y));
        let (font, text) = match i {
            4 => ("A", "abcde dfa"),
            _ => ("L", text),
        };
        let tz = 100.0 * (to - from) / text_width(text, size);
        layer.push_str(&format!(
            "BT 3 Tr /{font} {size} Tf {tz} Tz {from} {crosses} Td ({text}) Tj ET\n"
        ));
    }
    recognised(&mut p, &layer, &[("L", latin), ("A", arabic)]);
    let r = (p.ocr_to_text(&[0], &Ocr::bundled().unwrap(), EditableFonts::Any)).unwrap();
    let [(0, OcrResult::Converted { lines: 5, left, .. })] = &r[..] else {
        panic!("{r:?}");
    };
    assert!(
        matches!(&left[..], [(text, why)] if text.contains('م') && why.contains("right-to-left")),
        "{left:?}"
    );
    let all = lines(&p);
    let kept: Vec<&PageObject> = all.iter().filter(|o| o.hidden).collect();
    let [o] = &kept[..] else {
        panic!("{kept:?}");
    };
    assert!(o.text.as_deref().unwrap_or("").contains('م'), "{o:?}");
    let (x, b) = o.baseline.unwrap();
    let (x0, y) = (ends[4].0, WIDE[4].2);
    assert!(
        (x - x0).abs() <= 1.0 && (b - y).abs() <= 1.0,
        "left from {x}, {b}, not {x0}, {y}"
    );
    let seen: Vec<&PageObject> = all.iter().filter(|o| !o.hidden).collect();
    for (i, (_, size, y, text)) in WIDE.into_iter().enumerate().filter(|&(i, _)| i != 4) {
        let row = row(&all, y, size);
        let [o] = &row[..] else {
            panic!("{text:?} ({i}): {row:?}, {seen:?}");
        };
        let (x, b) = o.baseline.unwrap();
        assert!(
            (x - 24.0).abs() <= 1.0 && (b - y).abs() <= 1.0,
            "{text:?} written from {x}, {b}"
        );
    }
}

/// The test font `name`, added to the computer's own as tests/text_pipeline.rs adds them.
fn installed(name: &str) -> Family {
    static NUMBERS: OnceLock<Vec<u16>> = OnceLock::new();
    let numbers = NUMBERS.get_or_init(|| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/fonts/");
        let files = [
            format!("{dir}SourceSerif4-Regular.otf"),
            format!("{dir}Cantarell-VF.otf"),
            format!("{dir}LimareSansCJKTest.otf"),
            format!("{dir}LimareSerifCJKTest.otf"),
            format!("{dir}LimareHanTest.ttf"),
        ];
        let paths: Vec<&std::path::Path> = files.iter().map(std::path::Path::new).collect();
        add_font_files(&paths)
    });
    let n = (numbers.iter().copied())
        .find(|&n| typeface(n).unwrap().name == name)
        .unwrap_or_else(|| panic!("{name} among the test fonts"));
    Family::Installed(n)
}

/// Lines printed in fonts that aren't Liberation's look-alikes (Source Serif 4, Cantarell,
/// regular and bold), 12 points, each as its family, weight, baseline from the page's top and
/// text, from x 24.
const OTHER: [(&str, bool, f32, &str); 4] = [
    (
        "Source Serif 4",
        false,
        40.0,
        "The harbour office opens at seven every morning,",
    ),
    (
        "Source Serif 4",
        false,
        58.0,
        "and the first ferry leaves for the island at eight.",
    ),
    (
        "Cantarell",
        false,
        90.0,
        "Tickets bought on board cost two euros more.",
    ),
    (
        "Cantarell",
        true,
        120.0,
        "Lost property is kept for a month.",
    ),
];

/// [`OTHER`] scanned and made editable in `fonts`, and the report.
fn other_print(fonts: EditableFonts) -> (Pdf, Vec<(usize, OcrResult)>) {
    let mut page = Pdf::new();
    page.insert_blank(0, 360.0, 180.0).unwrap();
    for (name, bold, y, text) in OTHER {
        let font = FontChoice {
            family: installed(name),
            bold,
            italic: false,
        };
        page.add_text(0, (24.0, y), text, font, 12.0, [0.0; 3])
            .unwrap();
    }
    let mut p = scan_of(&gray(&mut page, 0), Kind::Flate);
    let r = p.ocr_to_text(&[0], &Ocr::bundled().unwrap(), fonts);
    (p, r.unwrap())
}

/// [`OTHER`] in the standard fonts only: each line written in the nearest family, in its
/// print's own weight, never a bolder or lighter one (a bold face, filling out another font's
/// strokes, can match its print best); most of them written.
#[test]
fn print_in_another_font_keeps_its_weight() {
    let (p, r) = other_print(EditableFonts::Standard);
    let all = lines(&p);
    let mut written = 0;
    for (name, bold, y, text) in OTHER {
        let family = if name == "Cantarell" {
            "Helvetica"
        } else {
            "Times"
        };
        for o in row(&all, y, 12.0) {
            let font = o.font_name.as_deref().unwrap_or("");
            assert_eq!(
                style(font),
                (family, bold, false),
                "{text:?} in {name} written in {font}"
            );
            written += 1;
        }
    }
    assert!(written >= 3, "{written} of 4 written: {r:?}");
}

/// [`OTHER`] in any font (#349): each line written in the family it was printed in, in its
/// weight, embedded; most of them written, and the report names the families.
#[test]
fn print_in_another_font_is_written_in_it() {
    let (mut p, r) = other_print(EditableFonts::Any);
    let all = lines(&p);
    let mut written = 0;
    for (name, bold, y, text) in OTHER {
        for o in row(&all, y, 12.0) {
            let font = o.font_name.as_deref().unwrap_or("");
            assert!(
                font.contains(&name.replace(' ', "")) && font.contains("Bold") == bold,
                "{text:?} in {name} written in {font}"
            );
            written += 1;
        }
    }
    assert!(written >= 3, "{written} of 4 written: {r:?}");
    let [(0, OcrResult::Converted { fonts, .. })] = &r[..] else {
        panic!("{r:?}");
    };
    let mut fonts = fonts.clone();
    fonts.sort();
    assert_eq!(fonts, ["Cantarell", "Source Serif 4"]);
    // Saved, each font is in the file.
    let saved = Saved::of(&mut p);
    let files = (saved.doc.objects.values())
        .filter_map(|o| o.as_dict().ok())
        .filter(|d| d.has(b"FontFile2") || d.has(b"FontFile3"))
        .count();
    assert!(files >= 2, "{files} fonts embedded");
}

/// Lines mixing weights and a slant, as forms, invoices and letters print them: each line's
/// parts and the standard font each is in, at 11 points from x 24, a line every 24 points
/// from 40 down.
const MIXED: [&[(&str, &str)]; 5] = [
    &[
        ("Helvetica-Bold", "Name:"),
        ("Helvetica", " Margaret Ellison, 14 Quay Street"),
    ],
    &[
        ("Helvetica-Bold", "Invoice number"),
        ("Helvetica", " 2207-B issued on 14 March 2026"),
    ],
    &[
        ("Helvetica-Bold", "Account:"),
        ("Helvetica", " 4471, "),
        ("Helvetica-Bold", "Terms:"),
        ("Helvetica", " net thirty days from the date shown"),
    ],
    &[
        ("Helvetica", "Regular start of the line, then "),
        ("Helvetica-Bold", "bold words at the end"),
    ],
    &[
        ("Helvetica", "Payment is due "),
        ("Helvetica-Oblique", "within thirty days"),
        ("Helvetica", " of the invoice."),
    ],
];

/// A line mixing bold and regular, or regular and oblique, is written so: each word in the
/// weight and slant of its print, the line at one size (#370: each line was written in one
/// face, "Name: Margaret Ellison, 14 Quay Street" all regular, "Invoice number 2207-B issued on
/// 14 March 2026" all bold).
#[test]
fn a_line_mixing_weights_is_written_in_them() {
    let mut content = String::from("0 g\n");
    for (i, parts) in MIXED.iter().enumerate() {
        let y = 300.0 - (40.0 + 24.0 * i as f32);
        content.push_str(&format!("BT 24 {y} Td"));
        for (font, text) in parts.iter() {
            content.push_str(&format!(" /{font} 11 Tf ({text}) Tj"));
        }
        content.push_str(" ET\n");
    }
    let fonts = ["Helvetica", "Helvetica-Bold", "Helvetica-Oblique"];
    let mut page = page_in(400.0, 300.0, &fonts, content);
    let mut p = scan_of(&gray(&mut page, 0), Kind::Flate);
    let r = p.ocr_to_text(&[0], &Ocr::bundled().unwrap(), EditableFonts::Any);
    let r = r.unwrap();
    assert!(
        matches!(&r[..], [(0, OcrResult::Converted { left, .. })] if left.is_empty()),
        "{r:?}"
    );
    let all = lines(&p);
    for (i, parts) in MIXED.iter().enumerate() {
        // The line, written as one line or in pieces, as recognition read it.
        let mut row = row(&all, 40.0 + 24.0 * i as f32, 11.0);
        row.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
        let text = |o: &PageObject| o.text.clone().unwrap_or_default();
        let texts: Vec<String> = row.iter().map(|o| text(o)).collect();
        assert!(!row.is_empty(), "line {i} not written: {all:?}");
        for o in &row {
            let size = o.font_size.unwrap();
            assert!((size - 11.0).abs() <= 0.55, "{texts:?} at {size}");
            let sizes = o.spans.iter().map(|s| s.font_size);
            assert!(sizes.into_iter().all(|s| s == size), "{texts:?}: {o:?}");
        }
        // Each word printed, found in order in what is written, in the face it is written in.
        let (mut k, mut from, mut words, mut found) = (0, 0, 0, 0);
        for (font, part) in parts.iter() {
            for word in part.split_whitespace() {
                words += 1;
                let hit = (k..row.len()).find_map(|j| {
                    let start = if j == k { from } else { 0 };
                    Some((j, start + text(row[j])[start..].find(word)?))
                });
                let Some((j, at)) = hit else {
                    continue;
                };
                (k, from) = (j, at + word.len());
                found += 1;
                let c = text(row[j])[..at].chars().count();
                let span = (row[j].spans.iter()).find(|s| s.chars.0 <= c && c < s.chars.1);
                let span = span.unwrap_or_else(|| panic!("{word:?} in no part: {:?}", row[j]));
                assert_eq!(
                    style(&span.font_name),
                    style(font),
                    "{word:?} of {texts:?} in {}",
                    span.font_name
                );
            }
        }
        let most = 5 * found >= 4 * words;
        assert!(most, "{found} of {words} words of {texts:?}");
    }
}

/// [`OTHER`] made editable in any font, read by poppler: each family embedded as a subset,
/// with no message, and the words read.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr_editable::cross_check`.
#[test]
#[ignore]
fn cross_check_embedded_fonts_with_poppler() {
    let (mut p, _) = other_print(EditableFonts::Any);
    let bytes = p.to_bytes().unwrap();
    let fonts = tools::run("pdffonts", &["{}"], &bytes);
    for name in ["SourceSerif4", "Cantarell"] {
        let row = (fonts.lines()).find(|r| r.contains(name));
        let row = row.unwrap_or_else(|| panic!("{name} in {fonts}"));
        let flags: Vec<&str> = row.split_whitespace().rev().skip(2).take(3).collect();
        assert_eq!(flags, ["yes", "yes", "yes"], "{row}");
    }
    let text = tools::pdftotext(&bytes);
    for word in ["harbour", "ferry", "Tickets", "property"] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

/// A font whose licence forbids embedding it (`OS/2 fsType` 2, restricted) isn't offered, so
/// no line is ever written in it: Source Serif 4 so marked adds no family.
#[test]
fn a_font_forbidding_embedding_is_never_offered() {
    let dir = Scratch::new("forbidden-font");
    let file = dir.join("SourceSerif4-Restricted.otf");
    let mut data = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/fonts/SourceSerif4-Regular.otf"
    ))
    .unwrap();
    let tables = u16::from_be_bytes([data[4], data[5]]) as usize;
    let os2 = (0..tables)
        .map(|i| 12 + 16 * i)
        .find(|&r| &data[r..r + 4] == b"OS/2")
        .map(|r| u32::from_be_bytes(data[r + 8..r + 12].try_into().unwrap()) as usize)
        .unwrap();
    data[os2 + 8..os2 + 10].copy_from_slice(&2u16.to_be_bytes());
    std::fs::write(&file, &data).unwrap();
    assert_eq!(add_font_files(&[file.as_path()]), Vec::<u16>::new());
    // As it was, it is.
    assert!(matches!(installed("Source Serif 4"), Family::Installed(_)));
}

/// A scan of `kind` read and made editable: all its lines, its print gone, the rest of its
/// picture as it was, the picture written as `written`.
fn converts(kind: Kind, written: &str) {
    let ocr = Ocr::bundled().unwrap();
    let mut p = sheet_scan(kind);
    let before = picture(&p);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 6), "{kind:?}: {r:?}");
    print_gone(&p, &before, kind != Kind::Jpeg);
    assert_eq!(filter(&p), written, "{kind:?}");
}

#[test]
fn a_jpeg_scan_is_written_back_as_jpeg() {
    converts(Kind::Jpeg, "DCTDecode");
}

#[test]
fn a_ccitt_scan_is_written_back_as_ccitt() {
    converts(Kind::Ccitt, "CCITTFaxDecode");
}

/// JBIG2, which LimarePDF reads but doesn't write, is written as CCITT group 4, without loss.
#[test]
fn a_jbig2_scan_is_written_back_as_ccitt() {
    converts(Kind::Jbig2, "CCITTFaxDecode");
}

/// JPEG 2000, which LimarePDF reads but doesn't write, is written as JPEG: tests/data/images'
/// serif-lines.jp2, two lines of 12-point Liberation Serif.
#[test]
fn a_jpeg_2000_scan_is_written_back_as_jpeg() {
    let ocr = Ocr::bundled().unwrap();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/images/serif-lines.jp2"
    );
    let dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => 1200, "Height" => 300,
        "Filter" => "JPXDecode",
    };
    let data = std::fs::read(path).unwrap();
    let mut p = picture_page(1200, 300, 300.0, Stream::new(dict, data));
    let before = picture(&p);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 2), "{r:?}");
    print_gone(&p, &before, false);
    assert_eq!(filter(&p), "DCTDecode");
    for o in lines(&p) {
        let name = o.font_name.unwrap_or_default();
        assert_eq!(
            style(&name),
            ("Times", false, false),
            "{:?} in {name}",
            o.text
        );
    }
}

/// A picture page 2 draws too, through the same resources and content, is kept for page 2:
/// page 1 draws a picture of its own, without the print, and page 2 shows as it did.
#[test]
fn a_picture_another_page_draws_too_is_kept_there() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = sheet_scan(Kind::Flate);
    let first = p.page_ids()[0];
    let d = p.doc.get_dictionary(first).unwrap().clone();
    let res = p.doc.add_object(d.get(b"Resources").unwrap().clone());
    p.doc
        .get_dictionary_mut(first)
        .unwrap()
        .set("Resources", res);
    p.insert_blank(1, 360.0, 180.0).unwrap();
    let second = p.page_ids()[1];
    let s = p.doc.get_dictionary_mut(second).unwrap();
    s.set("Resources", res);
    s.set("Contents", d.get(b"Contents").unwrap().clone());
    let pic = pictures(&p, 1)[0];
    let data = p
        .doc
        .get_object(pic)
        .unwrap()
        .as_stream()
        .unwrap()
        .content
        .clone();
    let shown = gray(&mut p, 1);

    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 6), "{r:?}");
    assert_eq!(pictures(&p, 1), [pic]);
    assert_ne!(pictures(&p, 0), [pic]);
    let kept = p.doc.get_object(pic).unwrap().as_stream().unwrap();
    assert!(kept.content == data, "the picture changed");
    assert_eq!(gray(&mut p, 1).as_raw(), shown.as_raw(), "page 2 changed");
    let again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert_eq!(again.page_text(1), "", "page 2 has text");
}

/// The lines of [`two_lines`]: on baselines 40 and 100 from the page's top, from x 16.
const TWO: [&str; 2] = [
    "The parcel left Ottawa on Friday.",
    "It weighs 12 kilograms.",
];

/// A 4 x 2 inch page of TWO in 12-point Helvetica, at 300 dpi; with `photo`, the second line
/// printed over a photo (squares of greys at random, 30 to 225, from 8 to 280 points across
/// and 70 to 130 down).
fn two_lines(photo: bool) -> GrayImage {
    let content = format!(
        "BT /Helvetica 12 Tf 16 104 Td ({}) Tj ET BT /Helvetica 12 Tf 16 44 Td ({}) Tj ET",
        TWO[0], TWO[1]
    );
    let mut img = gray(&mut page_in(288.0, 144.0, &["Helvetica"], content), 0);
    if photo {
        for (x, y, px) in img.enumerate_pixels_mut() {
            if PHOTO_X.contains(&x) && PHOTO_Y.contains(&y) {
                let h = (x / 8).wrapping_mul(73856093) ^ (y / 8).wrapping_mul(19349663);
                let grey = 30 + h.wrapping_mul(2654435761) % 196;
                px[0] = (px[0] as u32 * grey / 255) as u8;
            }
        }
    }
    img
}

/// Where [`two_lines`]' photo is, in pixels.
const PHOTO_X: std::ops::Range<u32> = 33..1167;
const PHOTO_Y: std::ops::Range<u32> = 292..542;

/// `content`, which names `fonts` by their names, drawn over page 1: recognised text, as
/// another app's OCR writes it.
fn recognised(p: &mut Pdf, content: &str, fonts: &[(&str, ObjectId)]) {
    let page = p.page_ids()[0];
    let more = Stream::new(Dictionary::new(), content.as_bytes().to_vec());
    let more = p.doc.add_object(more);
    let d = p.doc.get_dictionary_mut(page).unwrap();
    let mut contents = match d.get(b"Contents").unwrap().clone() {
        Object::Array(a) => a,
        one => vec![one],
    };
    contents.push(more.into());
    d.set("Contents", contents);
    let res = d.get_mut(b"Resources").unwrap().as_dict_mut().unwrap();
    let mut named = Dictionary::new();
    for &(name, font) in fonts {
        named.set(name, font);
    }
    res.set("Font", named);
}

/// Line `i` of TWO, recognised as `text` in `font` (12 points) where it is printed.
fn recognised_line(i: usize, font: &str, text: &str) -> String {
    let y = [104, 44][i];
    format!("BT 3 Tr /{font} 12 Tf 16 {y} Td ({text}) Tj ET\n")
}

/// The text of page 1's recognised lines.
fn still_recognised(p: &Pdf) -> Vec<String> {
    (lines(p).into_iter())
        .filter(|o| o.hidden)
        .filter_map(|o| o.text)
        .collect()
}

/// Whether `img`'s pixels are `was`'s in `[x0, x1) x [y0, y1)`.
fn kept(
    img: &GrayImage,
    was: &GrayImage,
    xs: std::ops::Range<u32>,
    ys: std::ops::Range<u32>,
) -> bool {
    (ys.clone()).all(|y| {
        xs.clone()
            .all(|x| img.get_pixel(x, y) == was.get_pixel(x, y))
    })
}

/// Words printed over a photo have no plain paper around them to fill their print with: their
/// line is left, recognised, with why, its pixels kept; the line on plain paper is converted.
#[test]
fn a_line_over_a_photo_is_left_recognised() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scan_of(&two_lines(true), Kind::Flate);
    let font = standard(&mut p, "Helvetica");
    let layer = [
        recognised_line(0, "R", TWO[0]),
        recognised_line(1, "R", TWO[1]),
    ]
    .concat();
    recognised(&mut p, &layer, &[("R", font)]);
    let before = picture(&p);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    let [(0, OcrResult::Converted { lines: 1, left, .. })] = &r[..] else {
        panic!("{r:?}");
    };
    assert!(
        matches!(&left[..], [(text, why)] if text == TWO[1] && why.contains("plain paper")),
        "{left:?}"
    );
    assert_eq!(still_recognised(&p), [TWO[1]]);
    let seen = lines(&p).into_iter().filter(|o| !o.hidden);
    let seen: Vec<String> = seen.filter_map(|o| o.text).collect();
    assert_eq!(seen, [TWO[0]]);
    assert!(
        kept(&picture(&p), &before, PHOTO_X, PHOTO_Y),
        "the photo changed"
    );
}

/// The baseline of [`tinted`]'s line, from the page's bottom, where it starts, and its print's
/// top and bottom as a browser draws a background behind it (Liberation Sans' ascent and
/// descent, 0.905 and 0.212 of 11 points).
const TINT_LINE: (f32, f32, [f32; 2]) = (740.0, 43.0, [737.67, 749.96]);

/// A letter page of `text` in 11-point Helvetica on [`TINT_LINE`], about 0.6 inch from its top
/// left, over `under` (content drawn first: a tint, a box), scanned at `dpi` and recognised
/// by another app as printed; and the page as it would be scanned without the text (#351). A
/// whole page, as the binariser's window is a sixteenth of its long side.
fn tinted(under: &str, text: &str, dpi: f32) -> (Pdf, GrayImage) {
    tinted_in(("Helvetica", 11.0, 1.0), (under, "0 g"), text, dpi)
}

/// [`tinted`] with the line in `font` at `size` points and in `ink` (a colour operator),
/// recognised `tall` times as tall as printed and as long, as a recognising app's boxes may be.
fn tinted_in(
    (font, size, tall): (&str, f32, f32),
    (under, ink): (&str, &str),
    text: &str,
    dpi: f32,
) -> (Pdf, GrayImage) {
    let (y, x, _) = TINT_LINE;
    let (mut p, blank) = printed_on((font, size), (under, ink), text, dpi);
    let font = standard(&mut p, font);
    let (said, z) = (size * tall, 100.0 / tall);
    let layer = format!("BT 3 Tr /R {said} Tf {z} Tz {x} {y} Td ({text}) Tj ET\n");
    recognised(&mut p, &layer, &[("R", font)]);
    (p, blank)
}

/// A letter page of `text` in `font` at `size` points and in `ink` on [`TINT_LINE`] over
/// `under`, scanned at `dpi` and not read yet; and the page as it would be scanned without the
/// text.
fn printed_on(
    (font, size): (&str, f32),
    (under, ink): (&str, &str),
    text: &str,
    dpi: f32,
) -> (Pdf, GrayImage) {
    let (y, x, _) = TINT_LINE;
    let line = format!("{ink} BT /{font} {size} Tf {x} {y} Td ({text}) Tj ET");
    let page = |content: String| {
        let mut d = page_in(612.0, 792.0, &[font], content);
        let hp = render::load(d.snapshot().unwrap(), None).unwrap();
        luma(&render::Renderer::new(&hp).render(0, dpi / 72.0).unwrap())
    };
    let p = scan_at(&page(format!("{under}\n{line}")), Kind::Flate, dpi);
    (p, page(under.to_string()))
}

/// That `p`'s line, recognised as `text`, was made editable and its print filled with the
/// paper under it: its picture is `blank`, the page scanned without the text, within 40 of a
/// 255 a pixel, and the tint or box it was on still there. But for where `blank` has an edge
/// within 2 pixels, up or down: a letter reaching past the edge of the tint it is on, as a g's
/// tail past a highlight, is filled with its word's paper. Saved, the file passes the checker
/// with no recognised text left and nothing unreachable.
fn made_editable_on(p: &mut Pdf, blank: &GrayImage, text: &str, what: &str) {
    let ocr = Ocr::bundled().unwrap();
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 1), "{what}: {r:?}");
    let seen = lines(p).into_iter().filter(|o| !o.hidden);
    let seen: Vec<String> = seen.filter_map(|o| o.text).collect();
    assert_eq!(seen, [text], "{what}");
    let now = picture(p);
    let edge = |x: u32, y: u32, b: u8| {
        let (y0, y1) = (y.saturating_sub(2), (y + 2).min(blank.height() - 1));
        (y0..=y1).any(|y| blank.get_pixel(x, y)[0].abs_diff(b) > 40)
    };
    let off: Vec<(u32, u32, u8, u8)> = (now.enumerate_pixels())
        .map(|(x, y, px)| (x, y, px[0], blank.get_pixel(x, y)[0]))
        .filter(|&(x, y, a, b)| a.abs_diff(b) > 40 && !edge(x, y, b))
        .collect();
    assert!(
        off.is_empty(),
        "{what}: {} pixels not as on the page without its text (x, y, now, without), such as {:?}",
        off.len(),
        &off[..off.len().min(12)]
    );
    let saved = Saved::of(p);
    assert_eq!(shown_invisibly(&saved), Vec::<Vec<u8>>::new(), "{what}");
    assert_eq!(saved.unreachable(), [], "{what}");
}

/// A highlight behind some of a line's words, 20%, 24% (light steel blue's grey) and 35% grey,
/// from the first's advance to the last's, as a browser draws one, scanned at 300 and 150 dpi:
/// the paper is judged word by word, each word's print filled with the paper round it, the
/// highlight's or the page's (#351; all failed on f680341, left "its print isn't on plain
/// paper"; the highlight's last word failed on the first fix too, the white just past it taken
/// for its paper, and at 150 dpi 24% on the next, its letters too close together to judge
/// between, the white over the highlight taken with it).
#[test]
fn a_line_with_a_highlight_is_made_editable() {
    let text = "Plain text with a highlight steel over these words in it.";
    let (_, x, [b, t]) = TINT_LINE;
    let x0 = x + text_width("Plain text with a ", 11.0);
    let x1 = x + text_width("Plain text with a highlight steel over these words", 11.0);
    for dpi in [300.0, 150.0] {
        for grey in [0.8, 0.76, 0.65] {
            let under = format!("{grey} g {x0} {b} {} {} re f", x1 - x0, t - b);
            let (mut p, blank) = tinted(&under, text, dpi);
            made_editable_on(&mut p, &blank, text, &format!("grey {grey} at {dpi} dpi"));
        }
    }
}

/// A line on a band of 35%, 50% and 60% grey across the page, 10 points of it round the text
/// and 12 before it: its ink found against the band, which the binariser, its window across
/// the band's edge, takes for ink within about 10 points of it (#351; 50% and 60% failed on
/// f680341, "its print isn't on plain paper").
#[test]
fn a_line_on_a_dark_band_is_made_editable() {
    let text = "Band grey 50: Total $1,284.50 by 30 June.";
    let (_, x, [b, t]) = TINT_LINE;
    for grey in [0.65, 0.5, 0.4] {
        let (y0, h) = (b - 10.0, t - b + 20.0);
        let under = format!("{grey} g {} {y0} 525 {h} re f", x - 12.0);
        let (mut p, blank) = tinted(&under, text, 300.0);
        made_editable_on(&mut p, &blank, text, &format!("band grey {grey}"));
    }
}

/// A bold 13-point heading on a band of 24% grey reaching 5 points above it, as a browser draws
/// a band's padding, recognised as tall as printed and a fifth taller: its bold letters close
/// together leave little paper between them, and round them, too far for a word's paper, is
/// the white above the band (#351; a guard, passing on the fix before it too: a browser's
/// heading of this on the run's tight tint page failed there, the paper between its "steel"'s
/// ends a twelfth of its box where a tenth was asked, and wrote with a twentieth).
#[test]
fn a_bold_heading_on_a_close_band_is_made_editable() {
    let text = "Invoice summary on steel";
    let (y, x, _) = TINT_LINE;
    let (top, bottom) = (y + 0.905 * 13.0 + 5.2, y - 0.212 * 13.0 - 20.0);
    let under = format!("0.76 g {} {bottom} 525 {} re f", x - 8.0, top - bottom);
    for tall in [1.0, 1.2] {
        let font = ("Helvetica-Bold", 13.0, tall);
        let (mut p, blank) = tinted_in(font, (&under, "0 g"), text, 300.0);
        made_editable_on(&mut p, &blank, text, &format!("recognised {tall} as tall"));
    }
}

/// A white line on a band of navy's grey, black's and an office blue's, 10 points of it round
/// the text and 12 before it, and on navy as tall as the line, as a word processor shades a
/// paragraph: recognised by another app or not read yet, it is made editable, written white,
/// and its print filled with the band (#365: failed on 90b8ad8, recognised elsewhere left as
/// "its print isn't on plain paper"; there such lines weren't read at all).
#[test]
fn a_white_line_on_a_dark_band_is_made_editable_in_white() {
    let text = "Band navy: Total $1,284.50 by 30 June.";
    let (_, x, [b, t]) = TINT_LINE;
    for (grey, room) in [(0.21, 10.0), (0.07, 10.0), (0.43, 10.0), (0.21, 0.0)] {
        let (y0, h) = (b - room, t - b + 2.0 * room);
        let under = format!("{grey} g {} {y0} 525 {h} re f", x - 12.0);
        for elsewhere in [true, false] {
            let (mut p, blank) = match elsewhere {
                true => tinted_in(("Helvetica", 11.0, 1.0), (&under, "1 g"), text, 300.0),
                false => printed_on(("Helvetica", 11.0), (&under, "1 g"), text, 300.0),
            };
            let what = format!("band {grey}, {room} pt round, recognised elsewhere: {elsewhere}");
            made_editable_on(&mut p, &blank, text, &what);
            let written = lines(&p).into_iter().find(|o| !o.hidden);
            let fill = written.and_then(|o| o.fill);
            assert!(
                fill.is_some_and(|c| c.iter().all(|&v| v > 0.9)),
                "{what}: written in {fill:?}"
            );
        }
    }
}

/// A line in a box, its 1-point border 2 and 4 points above and below the text and 6 at its
/// ends: the border is left in the scan, not taken for the line's print (#351; a guard, passed
/// on f680341: a line in a box recognised right is written, and #371's misreads leave it).
#[test]
fn a_line_in_a_box_is_made_editable_and_the_box_kept() {
    let text = "Box: quote order No. 48113 when you write.";
    let (_, x, [b, t]) = TINT_LINE;
    let w = text_width(text, 11.0);
    for room in [2.0, 4.0] {
        let (x0, y0) = (x - 6.5, b - room - 0.5);
        let (bw, bh) = (w + 13.0, t - b + 2.0 * room + 1.0);
        let under = format!("0.2 G 1 w {x0} {y0} {bw} {bh} re S");
        let (mut p, blank) = tinted(&under, text, 300.0);
        made_editable_on(&mut p, &blank, text, &format!("{room} pt of room"));
    }
}

/// A line in a box not read yet, as [`a_line_in_a_box_is_made_editable_and_the_box_kept`]'s
/// and in a tinted one: Make text editable reads it as on open paper, and writes it, the box
/// left in the scan (#371: the border was made one word with the line's, and the line was
/// misread or written nowhere near its print, "doesn't match a font closely enough"). Not
/// "11", which this Helvetica sets wide enough to be read as two words on open paper too.
#[test]
fn a_line_in_a_box_read_here_is_made_editable_and_the_box_kept() {
    let text = "Box: quote order No. 48213 when you write.";
    let (_, x, [b, t]) = TINT_LINE;
    let w = text_width(text, 11.0);
    for (room, tint) in [(2.0, None), (4.0, None), (4.0, Some(0.93))] {
        let (x0, y0) = (x - 6.5, b - room - 0.5);
        let (bw, bh) = (w + 13.0, t - b + 2.0 * room + 1.0);
        let fill = tint.map(|g| format!("{g} g {x0} {y0} {bw} {bh} re f\n"));
        let under = format!(
            "{}0.2 G 1 w {x0} {y0} {bw} {bh} re S",
            fill.unwrap_or_default()
        );
        let (mut p, blank) = printed_on(("Helvetica", 11.0), (&under, "0 g"), text, 300.0);
        let what = format!("{room} pt of room, tint {tint:?}");
        made_editable_on(&mut p, &blank, text, &what);
    }
}

/// A line over a light dot screen, 25% grey dots a point across every 2 points, lighter than
/// ink: no plain paper beside its letters to fill their print with, so it is left recognised,
/// its picture as it was (#351: a pattern still left with the paper judged word by word; a
/// guard, written with the code).
#[test]
fn a_line_on_a_pattern_is_left_recognised() {
    let text = "Pay to the order of Margaret Ellison.";
    let mut dots = String::from("0.75 g");
    for i in 0..306 {
        for j in 350..396 {
            dots.push_str(&format!(" {} {} 1 1 re", i * 2, j * 2));
        }
    }
    dots.push_str(" f");
    let (mut p, _) = tinted(&dots, text, 300.0);
    let before = picture(&p);
    let ocr = Ocr::bundled().unwrap();
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    let [(0, OcrResult::Converted { lines: 0, left, .. })] = &r[..] else {
        panic!("{r:?}");
    };
    assert!(
        matches!(&left[..], [(t, why)] if t == text && why.contains("plain paper")),
        "{left:?}"
    );
    assert_eq!(picture(&p), before, "the picture changed");
}

/// [`two_lines`] with `marks` drawn black, each as x and y ranges in pixels, recognised by
/// another app at 15 points, as wide as its 12-point print and taller: a line at the size its
/// page's text shares, as LimarePDF writes it (#338). Made editable: what it did, and the
/// picture before and after.
fn marked(
    marks: &[(std::ops::Range<u32>, std::ops::Range<u32>)],
) -> (Vec<(usize, OcrResult)>, GrayImage, GrayImage) {
    let ocr = Ocr::bundled().unwrap();
    let mut img = two_lines(false);
    for (xs, ys) in marks {
        for y in ys.clone() {
            for x in xs.clone() {
                img.put_pixel(x, y, Luma([0]));
            }
        }
    }
    let mut p = scan_of(&img, Kind::Flate);
    let font = standard(&mut p, "Helvetica");
    let layer: String = (TWO.iter().zip([104, 44]))
        .map(|(text, y)| format!("BT 3 Tr /R 15 Tf 80 Tz 16 {y} Td ({text}) Tj ET\n"))
        .collect();
    recognised(&mut p, &layer, &[("R", font)]);
    let before = picture(&p);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    (r, before, picture(&p))
}

/// Marks of toner a little larger than a full stop, 5 to 6 points under the first line's words
/// (within a third of their recognised height): each word's print is found without them, and
/// the marks are kept.
#[test]
fn marks_under_a_line_are_not_taken_for_its_print() {
    // Under "The", "left", "Ottawa" and "on", whose baseline is 167 pixels down.
    let marks = [100..106, 345..351, 470..476, 595..601].map(|xs| (xs, 188..194));
    let (r, before, after) = marked(&marks);
    assert!(all_converted(&r, 2), "{r:?}");
    for (xs, ys) in marks {
        assert!(kept(&after, &before, xs, ys), "a mark was taken out");
    }
}

/// Single specks of toner in the first line's words' boxes, under the start of their print:
/// each word's print is matched without them.
#[test]
fn specks_in_a_words_box_are_left_out_of_its_print() {
    // Under the start of "The", "left", "Ottawa" and "on", 3 points under their baseline.
    let marks = [67..68, 317..318, 397..398, 570..571].map(|xs| (xs, 179..180));
    let (r, _, _) = marked(&marks);
    assert!(all_converted(&r, 2), "{r:?}");
}

/// A font that reads as Arabic: Helvetica, its codes a to f read as م ر ح ب ا ك.
fn reads_arabic(p: &mut Pdf) -> ObjectId {
    let cmap = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
                /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
                /CMapName /Adobe-Identity-UCS def /CMapType 2 def\n\
                1 begincodespacerange <00> <FF> endcodespacerange\n\
                7 beginbfchar <20> <0020> <61> <0645> <62> <0631> <63> <062D> <64> <0628>\n\
                <65> <0627> <66> <0643> endbfchar\n\
                endcmap CMapName currentdict /CMap defineresource pop end end";
    let cmap = (p.doc).add_object(Stream::new(Dictionary::new(), cmap.as_bytes().to_vec()));
    p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding", "ToUnicode" => cmap,
    })
}

/// A recognised line of Arabic, a script written right to left, which LimarePDF can't write
/// seen, is left, recognised, with why, the print under it kept; the line of Latin letters
/// is converted.
#[test]
fn a_right_to_left_line_is_left_recognised() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scan_of(&two_lines(false), Kind::Flate);
    let (latin, arabic) = (standard(&mut p, "Helvetica"), reads_arabic(&mut p));
    // "مرحبا بكم", in the codes that read as it, over the second line's print.
    let layer = [
        recognised_line(0, "L", TWO[0]),
        recognised_line(1, "R", "abcde dfa"),
    ]
    .concat();
    recognised(&mut p, &layer, &[("L", latin), ("R", arabic)]);
    let before = picture(&p);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    let [(0, OcrResult::Converted { lines: 1, left, .. })] = &r[..] else {
        panic!("{r:?}");
    };
    assert!(
        matches!(&left[..], [(text, why)] if text.contains('م') && why.contains("right-to-left")),
        "{left:?}"
    );
    let kept_text = still_recognised(&p);
    assert!(
        matches!(&kept_text[..], [t] if t.contains('م')),
        "{kept_text:?}"
    );
    // The second line's print, 70 to 105 points down.
    assert!(
        kept(&picture(&p), &before, 0..1200, 292..438),
        "its print changed"
    );
}

/// Poppler reads the converted text once, no recognised copy under it, and finds no print
/// in the lines' boxes in the picture.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr_editable::cross_check`.
#[test]
#[ignore]
fn cross_check_converted_text_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = sheet_scan(Kind::Flate);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 6), "{r:?}");
    let bytes = p.to_bytes().unwrap();
    let text = tools::pdftotext(&bytes);
    for word in ["Harbour", "ferry", "seven", "property"] {
        assert_eq!(text.matches(word).count(), 1, "{word}: {text}");
    }
    let pics = tools::pdfimages(&bytes, 1);
    assert_eq!(pics.len(), 1, "pictures");
    let img = image::load_from_memory(&pics[0]).unwrap().to_luma8();
    let k = 300.0 / 72.0;
    for o in lines(&p) {
        for b in glyph_boxes(&o) {
            let b = b.map(|v| (v * k) as u32);
            let ink = (b[1]..b[3]).flat_map(|y| (b[0]..b[2]).map(move |x| (x, y)));
            let ink = ink.filter(|&(x, y)| img.get_pixel(x, y)[0] < 128).count();
            assert_eq!(ink, 0, "{:?}", o.text);
        }
    }
}

/// Poppler reads a tilted scan's text straightened and made editable (#352) once, line by line
/// in order, and finds one picture.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr_editable::cross_check`.
#[test]
#[ignore]
fn cross_check_straightened_text_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scan_of(&gray(&mut wide_page(2.5), 0), Kind::Jpeg);
    let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
    assert!(all_converted(&r, 6), "{r:?}");
    let bytes = p.to_bytes().unwrap();
    let text = tools::pdftotext(&bytes);
    let mut from = 0;
    for word in ["Notice", "seven", "Tickets", "Bicycles", "Lost", "winter"] {
        assert_eq!(text.matches(word).count(), 1, "{word}: {text}");
        let at = text.find(word).unwrap();
        assert!(at > from, "{word} out of order: {text}");
        from = at;
    }
    assert_eq!(tools::pdfimages(&bytes, 1).len(), 1, "pictures");
}

/// Lines on a tint made editable (#351), under a highlight over two of its words and on a 50%
/// grey band, and in white on a band of navy's grey (#365): Poppler's `pdftotext` reads each of
/// the line's words once, no recognised copy under it, and `pdfimages` finds one picture.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr_editable::cross_check`.
#[test]
#[ignore]
fn cross_check_tinted_lines_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    let text = "Plain text with a highlight steel over these words in it.";
    let (_, x, [b, t]) = TINT_LINE;
    let x0 = x + text_width("Plain text with a ", 11.0);
    let x1 = x + text_width("Plain text with a highlight steel", 11.0);
    let (y0, h) = (b - 10.0, t - b + 20.0);
    let highlight = format!("0.76 g {x0} {b} {} {} re f", x1 - x0, t - b);
    let band = format!("0.5 g {} {y0} 525 {h} re f", x - 12.0);
    let navy = format!("0.21 g {} {y0} 525 {h} re f", x - 12.0);
    for (under, ink) in [(highlight, "0 g"), (band, "0 g"), (navy, "1 g")] {
        let font = ("Helvetica", 11.0, 1.0);
        let (mut p, _) = tinted_in(font, (&under, ink), text, 300.0);
        let r = p.ocr_to_text(&[0], &ocr, EditableFonts::Any).unwrap();
        assert!(all_converted(&r, 1), "{under}: {r:?}");
        let bytes = p.to_bytes().unwrap();
        let read = tools::pdftotext(&bytes);
        for word in ["Plain", "highlight", "steel", "words"] {
            assert_eq!(read.matches(word).count(), 1, "{under}: {word}: {read}");
        }
        assert_eq!(tools::pdfimages(&bytes, 1).len(), 1, "{under}: pictures");
    }
}

/// The CJK test fonts' families, cut from Noto Sans CJK and Noto Serif CJK
/// (`tests/data/fonts/README.md`).
const SANS_CJK: &str = "Limare Sans CJK Test";
const SERIF_CJK: &str = "Limare Serif CJK Test";

/// A line printed in a CJK test font: its family, size, baseline from the page's top and text,
/// from x 24.
type Printed = (&'static str, f32, f32, &'static str);

/// Chinese printed in sans, a heading and two lines, then in serif (#350).
const CHINESE: [Printed; 5] = [
    (SANS_CJK, 16.0, 36.0, "港口办公室通知"),
    (SANS_CJK, 12.0, 64.0, "港口办公室每天早上七点开门，"),
    (SANS_CJK, 12.0, 82.0, "第一班渡轮八点开往岛上。"),
    (SERIF_CJK, 12.0, 112.0, "船上买票要多付两欧元。"),
    (SERIF_CJK, 12.0, 130.0, "失物保留一个月。"),
];

const JAPANESE: [Printed; 2] = [
    (SANS_CJK, 12.0, 40.0, "港の事務所は毎朝七時に開きます。"),
    (SERIF_CJK, 12.0, 70.0, "最初のフェリーは八時に島へ出ます。"),
];

/// Korean, its words spaced.
const KOREAN: [Printed; 2] = [
    (
        SANS_CJK,
        12.0,
        40.0,
        "항구 사무소는 매일 아침 일곱 시에 엽니다.",
    ),
    (SERIF_CJK, 12.0, 70.0, "첫 배는 여덟 시에 섬으로 떠납니다."),
];

/// A 5 x 2.5 inch page of `printed`.
fn cjk_print(printed: &[Printed]) -> Pdf {
    let mut page = Pdf::new();
    page.insert_blank(0, 360.0, 180.0).unwrap();
    for &(name, size, y, text) in printed {
        let font = FontChoice {
            family: installed(name),
            bold: false,
            italic: false,
        };
        page.add_text(0, (24.0, y), text, font, size, [0.0; 3])
            .unwrap();
    }
    page
}

/// `page` scanned at 300 dpi, read by the model built in for `language` and made editable in
/// `fonts`: the scan, its picture before, and the report.
fn cjk_editable(
    page: &mut Pdf,
    language: OcrLanguage,
    fonts: EditableFonts,
) -> (Pdf, GrayImage, Vec<(usize, OcrResult)>) {
    let mut p = scan_of(&gray(page, 0), Kind::Flate);
    let before = picture(&p);
    let files = LanguageFiles::new(std::path::PathBuf::new());
    let ocr = Ocr::for_language(language, &files).unwrap();
    let r = p.ocr_to_text(&[0], &ocr, fonts).unwrap();
    (p, before, r)
}

/// That `r`, page 1 of `p` made editable, wrote each of `printed` as one line where it was
/// printed: from x 24, in the face it was printed in, regular (as the CJK test fonts or Noto's,
/// which they are cut from, name it), within 5% of its size, its text as printed but for
/// `misread` of its characters at most, with no space put in where it has none. No recognised
/// text is left, and the report names both families.
fn written_as_printed(p: &Pdf, r: &[(usize, OcrResult)], printed: &[Printed], misread: f32) {
    assert!(all_converted(r, printed.len()), "{r:?}");
    assert_eq!(still_recognised(p), Vec::<String>::new());
    let all = lines(p);
    for &(name, size, y, text) in printed {
        let row = row(&all, y, size);
        let [o] = &row[..] else {
            panic!("{text:?}: {row:?}");
        };
        let font = o.font_name.as_deref().unwrap_or("");
        let design = if name == SANS_CJK {
            "SansCJK"
        } else {
            "SerifCJK"
        };
        assert!(
            font.contains(design) && !font.contains("Bold"),
            "{text:?} in {name} written in {font}"
        );
        let x = o.baseline.unwrap().0;
        assert!((x - 24.0).abs() <= 1.0, "{text:?} written from {x}, not 24");
        let written = o.font_size.unwrap_or(0.0);
        assert!(
            (written - size).abs() <= 0.05 * size,
            "{text:?} at {size} written at {written}"
        );
        let read = o.text.as_deref().unwrap_or("");
        assert!(
            cer(text, read) <= misread && (text.contains(' ') || !read.contains(' ')),
            "{text:?} written as {read:?}"
        );
    }
    let [(0, OcrResult::Converted { fonts, .. })] = r else {
        panic!("{r:?}");
    };
    let has = |design: &str| fonts.iter().any(|f| f.contains(design));
    assert!(
        fonts.len() == 2 && has("Sans CJK") && has("Serif CJK"),
        "{fonts:?}"
    );
}

/// That `p` saved and opened again shows the text it did, and the fonts it is written in are
/// in the file.
fn reads_back(p: &mut Pdf) {
    let seen = |p: &Pdf| -> Vec<String> {
        (lines(p).into_iter())
            .filter(|o| !o.hidden)
            .filter_map(|o| o.text)
            .collect()
    };
    let before = seen(p);
    let saved = Saved::of(p);
    let again = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(seen(&again), before);
    let files = (saved.doc.objects.values())
        .filter_map(|o| o.as_dict().ok())
        .filter(|d| d.has(b"FontFile2") || d.has(b"FontFile3"))
        .count();
    assert!(files >= 2, "{files} fonts embedded");
}

/// Chinese printed in Noto Sans CJK and Noto Serif CJK, read by the model built in and made
/// editable (#350): each line written as printed, in its face, at its size, embedded; its print
/// gone, the rest of the picture as it was; saved, it reads back.
#[test]
fn chinese_print_is_written_in_its_font() {
    let page = &mut cjk_print(&CHINESE);
    let (mut p, before, r) = cjk_editable(page, OcrLanguage::Chinese, EditableFonts::Any);
    written_as_printed(&p, &r, &CHINESE, 0.1);
    print_gone(&p, &before, true);
    reads_back(&mut p);
}

/// Japanese, kana among the ideographs, the same.
#[test]
fn japanese_print_is_written_in_its_font() {
    let page = &mut cjk_print(&JAPANESE);
    let (mut p, before, r) = cjk_editable(page, OcrLanguage::Japanese, EditableFonts::Any);
    written_as_printed(&p, &r, &JAPANESE, 0.1);
    print_gone(&p, &before, true);
    reads_back(&mut p);
}

/// Long lines of Chinese, printed in sans and in serif.
const LONG: [Printed; 2] = [
    (
        SANS_CJK,
        12.0,
        60.0,
        "港口办公室每天早上七点开门，第一班渡轮八点开往岛上。",
    ),
    (
        SERIF_CJK,
        12.0,
        110.0,
        "船上买票要多付两欧元。失物保留一个月。港口办公室通知",
    ),
];

/// Page 1 of `p` drawn turned `degrees` anticlockwise about its middle.
fn turned(p: &mut Pdf, degrees: f32) {
    let (w, h) = p.page_size(0).unwrap();
    let (cx, cy) = (w / 2.0, h / 2.0);
    let (s, c) = degrees.to_radians().sin_cos();
    let (tx, ty) = (cx - cx * c + cy * s, cy - cx * s - cy * c);
    let mut stream =
        |content: String| (p.doc).add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let (open, close) = (
        stream(format!("q {c} {s} {} {c} {tx} {ty} cm\n", -s)),
        stream("Q\n".into()),
    );
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    let mut contents = match d.get(b"Contents").unwrap().clone() {
        Object::Array(a) => a,
        one => vec![one],
    };
    contents.insert(0, open.into());
    contents.push(close.into());
    d.set("Contents", contents);
}

/// [`LONG`] printed tilted `tilt` degrees, up to the right: the text layer writes each line
/// level, so its ends are off their print by most of an em. Made editable, the page is
/// straightened first (#352), each line written where it was printed before the page was
/// turned, and no print is left.
fn tilted_chinese(tilt: f32) {
    let page = &mut cjk_print(&LONG);
    turned(page, tilt);
    let (p, _, r) = cjk_editable(page, OcrLanguage::Chinese, EditableFonts::Any);
    written_as_printed(&p, &r, &LONG, 0.1);
    let straightened =
        matches!(tilt_of(&r), Some(Tilt::Straightened(a)) if (a + tilt).abs() <= 0.15);
    assert!(straightened, "{tilt}°: {r:?}");
    let ink = picture(&p).pixels().filter(|px| px[0] < 128).count();
    assert_eq!(ink, 0, "{tilt}°: ink left");
}

#[test]
fn tilted_chinese_print_is_written() {
    tilted_chinese(3.0);
    tilted_chinese(-3.0);
}

/// A font that reads as `chars`, codes A on, each an em wide: Helvetica, with a map to Unicode
/// and widths of its own, as another app's OCR writes a script the standard fonts lack.
fn reads_as(p: &mut Pdf, chars: &[char]) -> ObjectId {
    let pairs: String = (chars.iter().enumerate())
        .map(|(i, &c)| format!("<{:02X}> <{:04X}> ", 0x41 + i, c as u32))
        .collect();
    let cmap = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def /CMapType 2 def\n\
         1 begincodespacerange <00> <FF> endcodespacerange\n\
         {} beginbfchar {pairs}endbfchar\n\
         endcmap CMapName currentdict /CMap defineresource pop end end",
        chars.len()
    );
    let cmap = (p.doc).add_object(Stream::new(Dictionary::new(), cmap.into_bytes()));
    let widths: Vec<Object> = vec![1000.into(); chars.len()];
    p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "FirstChar" => 0x41, "LastChar" => 0x40 + chars.len() as i64, "Widths" => widths,
        "ToUnicode" => cmap,
    })
}

/// `printed`, as `page` prints it, recognised by another app: each word shown in font `K`, which
/// reads as `chars` ([`reads_as`]), from where its print starts and as wide, at its size, no
/// space between the words.
fn recognised_words(page: &Pdf, printed: &[Printed], chars: &[char]) -> String {
    let all = lines(page);
    let mut layer = String::new();
    for &(_, size, _, text) in printed {
        let o = all.iter().find(|o| o.text.as_deref() == Some(text));
        let o = o.unwrap_or_else(|| panic!("{text:?} printed: {all:?}"));
        assert_eq!(o.stops.len(), text.chars().count() + 1, "{text:?}");
        let (x, y) = o.baseline.unwrap();
        layer.push_str(&format!("BT 3 Tr /K {size} Tf\n"));
        let mut start = 0;
        for word in text.split(' ') {
            let n = word.chars().count();
            let (x0, x1) = (x + o.stops[start], x + o.stops[start + n]);
            let codes: String = (word.chars())
                .map(|c| format!("{:02X}", 0x41 + chars.iter().position(|&k| k == c).unwrap()))
                .collect();
            let tz = 100.0 * (x1 - x0) / (n as f32 * size);
            layer.push_str(&format!(
                "{tz:.1} Tz 1 0 0 1 {x0:.2} {:.2} Tm <{codes}> Tj\n",
                180.0 - y
            ));
            start += n + 1;
        }
        layer.push_str("ET\n");
    }
    layer
}

/// The characters of `text` but spaces, each once.
fn each_once(text: &str) -> Vec<char> {
    let mut chars = Vec::new();
    for c in text.chars().filter(|&c| c != ' ') {
        if !chars.contains(&c) {
            chars.push(c);
        }
    }
    chars
}

/// Korean, which LimarePDF doesn't read, recognised by another app word by word: made editable,
/// each line is written as printed, its spaces kept, in its face, at its size; its print gone.
#[test]
fn korean_print_is_written_word_by_word() {
    let mut page = cjk_print(&KOREAN);
    let mut p = scan_of(&gray(&mut page, 0), Kind::Flate);
    let chars = each_once(&KOREAN.map(|l| l.3).concat());
    let font = reads_as(&mut p, &chars);
    recognised(
        &mut p,
        &recognised_words(&page, &KOREAN, &chars),
        &[("K", font)],
    );
    let before = picture(&p);
    let r = p.ocr_to_text(&[0], &Ocr::bundled().unwrap(), EditableFonts::Any);
    let r = r.unwrap();
    written_as_printed(&p, &r, &KOREAN, 0.0);
    print_gone(&p, &before, true);
}

/// Chinese made editable in the standard fonts only, which have no Chinese: each line left
/// recognised, with why, and the picture as it was.
#[test]
fn chinese_print_in_the_standard_fonts_is_left_recognised() {
    let page = &mut cjk_print(&CHINESE);
    let (p, before, r) = cjk_editable(page, OcrLanguage::Chinese, EditableFonts::Standard);
    let [(0, OcrResult::Converted { lines: 0, left, .. })] = &r[..] else {
        panic!("{r:?}");
    };
    assert_eq!(left.len(), CHINESE.len(), "{left:?}");
    for (text, why) in left {
        assert!(
            why.contains("Liberation's fonts don't have"),
            "{text:?}: {why}"
        );
    }
    assert_eq!(still_recognised(&p).len(), CHINESE.len());
    assert!(picture(&p) == before, "the picture changed");
}

/// Korean whose print matches no font installed closely, boxes: left recognised, with why, its
/// print kept.
#[test]
fn print_no_font_matches_is_left_recognised() {
    installed(SANS_CJK);
    // 한국어 printed as boxes 0.9 em across, 12 points an em, on baseline 40.
    let boxes: String = (0..3)
        .map(|i| format!("{} 138.8 10.8 10.8 re ", 24.6 + 12.0 * i as f32))
        .collect();
    let mut page = page_in(360.0, 180.0, &[], format!("0 g {boxes}f"));
    let mut p = scan_of(&gray(&mut page, 0), Kind::Flate);
    let font = reads_as(&mut p, &each_once("한국어"));
    let layer = "BT 3 Tr /K 12 Tf 24 140 Td <414243> Tj ET\n";
    recognised(&mut p, layer, &[("K", font)]);
    let before = picture(&p);
    let r = p.ocr_to_text(&[0], &Ocr::bundled().unwrap(), EditableFonts::Any);
    let r = r.unwrap();
    let [(0, OcrResult::Converted { lines: 0, left, .. })] = &r[..] else {
        panic!("{r:?}");
    };
    assert!(
        matches!(&left[..], [(text, why)] if text == "한국어" && why.contains("closely")),
        "{left:?}"
    );
    assert_eq!(still_recognised(&p), ["한국어"]);
    assert!(picture(&p) == before, "its print changed");
}

/// [`CHINESE`] made editable, read by poppler: each face embedded as a subset, with a map to
/// Unicode, and each line read as written.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr_editable::cross_check`.
#[test]
#[ignore]
fn cross_check_cjk_fonts_with_poppler() {
    let page = &mut cjk_print(&CHINESE);
    let (mut p, _, r) = cjk_editable(page, OcrLanguage::Chinese, EditableFonts::Any);
    assert!(all_converted(&r, CHINESE.len()), "{r:?}");
    let bytes = p.to_bytes().unwrap();
    let fonts = tools::run("pdffonts", &["{}"], &bytes);
    for name in ["SansCJK", "SerifCJK"] {
        let row = (fonts.lines()).find(|r| r.contains(name));
        let row = row.unwrap_or_else(|| panic!("{name} in {fonts}"));
        let flags: Vec<&str> = row.split_whitespace().rev().skip(2).take(3).collect();
        assert_eq!(flags, ["yes", "yes", "yes"], "{row}");
    }
    let text: String = tools::pdftotext(&bytes).split_whitespace().collect();
    for o in lines(&p).into_iter().filter(|o| !o.hidden) {
        let line: String = o.text.unwrap_or_default().split_whitespace().collect();
        assert!(text.contains(&line), "{line:?}: {text}");
    }
}

/// Where [`pictures_page`] shows its two pictures of text, in displayed-page points (y down):
/// [`sheet_page`]'s, and under it [`two_lines`]', each at 300 dpi.
const SHEET_AT: [f32; 4] = [36.0, 108.0, 396.0, 288.0];
const TWO_AT: [f32; 4] = [36.0, 324.0, 324.0, 468.0];
/// [`pictures_page`]'s own line of text, above its pictures.
const OWN: &str = "Quarterly report for the harbour board";

/// A letter page of a line of its own text, [`OWN`] in 14-point Helvetica 52 points from its
/// top, and two pictures of text under it, at [`SHEET_AT`] and [`TWO_AT`] (#369).
fn pictures_page() -> Pdf {
    let own = format!("BT /Helvetica 14 Tf 36 740 Td ({OWN}) Tj ET");
    let mut p = page_in(612.0, 792.0, &["Helvetica"], own);
    let sheet = gray(&mut sheet_page(), 0);
    for (img, at) in [(sheet, SHEET_AT), (two_lines(false), TWO_AT)] {
        let mut png = std::io::Cursor::new(Vec::new());
        (image::DynamicImage::ImageLuma8(img))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        p.add_image(0, at, &png.into_inner()).unwrap();
    }
    p
}

/// Page 1's picture shown at `at`, at its own pixels.
fn picture_at(p: &Pdf, at: [f32; 4]) -> GrayImage {
    let objs = p.page_objects(0).unwrap();
    let there = |o: &&PageObject| {
        o.kind == ObjectKind::Image && (o.bbox.iter().zip(at)).all(|(a, b)| (a - b).abs() < 0.5)
    };
    let o = objs.iter().find(there).expect("the picture");
    luma(&p.picture_pixels(0, o.id).unwrap())
}

/// The text of page 1's lines inside `at`: recognised, `hidden`, or seen.
fn texts_in(p: &Pdf, at: [f32; 4], hidden: bool) -> Vec<String> {
    let inside =
        |b: [f32; 4]| b[0] >= at[0] - 1.0 && b[1] >= at[1] && b[2] <= at[2] + 1.0 && b[3] <= at[3];
    (lines(p).into_iter())
        .filter(|o| o.hidden == hidden && inside(o.bbox))
        .filter_map(|o| o.text)
        .collect()
}

/// Whether page 1's own line is there as it was, seen.
fn own_kept(p: &Pdf) -> bool {
    let own = (lines(p).into_iter()).filter(|o| o.text.as_deref() == Some(OWN));
    matches!(&own.collect::<Vec<_>>()[..], [o] if !o.hidden)
}

/// The samples of the pictures page 1 names, by their width in pixels.
fn stored(p: &Pdf) -> Vec<(i64, Vec<u8>)> {
    (pictures(p, 0).into_iter())
        .map(|id| samples(p.doc.get_object(id).unwrap().as_stream().unwrap()))
        .collect()
}

/// A picture's width in pixels and its samples.
fn samples(s: &Stream) -> (i64, Vec<u8>) {
    let width = s.dict.get(b"Width").unwrap().as_i64().unwrap();
    let samples = s.decompressed_content();
    (width, samples.unwrap_or_else(|_| s.content.clone()))
}

/// A picture's text made editable on a page with text of its own (#369): only the lines
/// recognised in the box asked are written, their print taken out of the picture under them;
/// another picture's recognised lines, and that picture, and the page's own line are left as
/// they were. One step to undo; saved, the picture as it was isn't kept in the file.
#[test]
fn an_areas_lines_are_made_editable_and_the_pages_others_left() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = pictures_page();
    let r = p.ocr_areas(&[(0, SHEET_AT), (0, TWO_AT)], &ocr).unwrap();
    let read = |r: &(usize, OcrResult)| matches!(r.1, OcrResult::Added { .. });
    assert!(r.iter().all(read), "{r:?}");
    let (sheet, two) = (picture_at(&p, SHEET_AT), picture_at(&p, TWO_AT));
    let two_read = texts_in(&p, TWO_AT, true);
    assert_eq!(two_read.len(), 2, "{two_read:?}");
    assert!(!texts_in(&p, SHEET_AT, true).is_empty());
    let was = stored(&p);
    let text_was = p.page_text(0);
    let before = p.before();

    let r = p
        .ocr_areas_to_text(&[(0, SHEET_AT)], &ocr, EditableFonts::Any)
        .unwrap();
    assert!(all_converted(&r, 6), "{r:?}");
    let seen = texts_in(&p, SHEET_AT, false);
    assert_eq!(seen.len(), 6, "{seen:?}");
    let recall = recall_of(&SHEET.map(|l| l.3), &seen.join(" "));
    assert!(recall >= 0.9, "{recall}: {seen:?}");
    assert_eq!(texts_in(&p, SHEET_AT, true), Vec::<String>::new());
    let changed = picture_at(&p, SHEET_AT) != sheet;
    assert!(changed, "the print is still in the picture");
    assert_eq!(texts_in(&p, TWO_AT, true), two_read);
    assert_eq!(texts_in(&p, TWO_AT, false), Vec::<String>::new());
    assert!(picture_at(&p, TWO_AT) == two, "the other picture changed");
    assert!(own_kept(&p), "{:?}", lines(&p));

    let saved = Saved::of(&mut p);
    assert_eq!(saved.unreachable(), []);
    let image = |s: &&Stream| {
        let subtype = s.dict.get(b"Subtype").and_then(Object::as_name);
        matches!(subtype, Ok(b"Image"))
    };
    let held: Vec<(i64, Vec<u8>)> = (saved.doc.objects.values())
        .filter_map(|o| o.as_stream().ok())
        .filter(image)
        .map(samples)
        .collect();
    assert_eq!(held.len(), 2, "pictures in the file");
    for picture in &was {
        let (width, kept) = (picture.0, held.contains(picture));
        assert_eq!(kept, width != 1500, "the picture {width} pixels wide");
    }

    p.restore(before.undo(&p));
    assert_eq!(p.page_text(0), text_was);
    assert!(picture_at(&p, SHEET_AT) == sheet, "Undo left it changed");
    assert_eq!(texts_in(&p, SHEET_AT, false), Vec::<String>::new());
}

/// A box with no recognised text in it is read first, as Recognise text reads it, then its
/// lines are made editable; another picture on the page isn't read. Read and written are one
/// step to undo. A box given corner to corner the other way is the same box.
#[test]
fn an_area_not_read_yet_is_read_first() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = pictures_page();
    let before = p.before();
    let [x0, y0, x1, y1] = TWO_AT;
    let r = p
        .ocr_areas_to_text(&[(0, [x1, y1, x0, y0])], &ocr, EditableFonts::Any)
        .unwrap();
    assert!(all_converted(&r, 2), "{r:?}");
    let seen = texts_in(&p, TWO_AT, false);
    let recall = recall_of(&TWO, &seen.join(" "));
    assert!(recall >= 0.9, "{recall}: {seen:?}");
    assert!(!lines(&p).iter().any(|o| o.hidden), "{:?}", lines(&p));
    assert_eq!(texts_in(&p, SHEET_AT, false), Vec::<String>::new());
    assert!(own_kept(&p));
    p.restore(before.undo(&p));
    assert_eq!(p.page_text(0).trim(), OWN);
}

/// Boxes on one page are made editable each in turn, with a result each, in the order asked: a
/// box asked again has nothing left to write, and reading it again finds only the page's text.
#[test]
fn areas_on_one_page_are_made_editable_in_turn() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = pictures_page();
    let areas = [(0, SHEET_AT), (0, TWO_AT), (0, TWO_AT)];
    let r = p
        .ocr_areas_to_text(&areas, &ocr, EditableFonts::Any)
        .unwrap();
    let [(0, a), (0, b), (0, again)] = &r[..] else {
        panic!("{r:?}");
    };
    assert!(all_converted(&[(0, a.clone())], 6), "{a:?}");
    assert!(all_converted(&[(0, b.clone())], 2), "{b:?}");
    let own = "no text found besides the page's own";
    assert!(
        matches!(again, OcrResult::Skipped(why) if why == own),
        "{again:?}"
    );
    assert_eq!(texts_in(&p, SHEET_AT, false).len(), 6);
    assert_eq!(texts_in(&p, TWO_AT, false).len(), 2);
    assert!(!lines(&p).iter().any(|o| o.hidden), "{:?}", lines(&p));
}

/// A box on no page, or that isn't one, is refused, and one off the page or over the page's
/// own text makes nothing editable, with why: the document is left as it was.
#[test]
fn an_area_off_the_page_or_over_its_own_text_changes_nothing() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = pictures_page();
    let was = p.to_bytes().unwrap();
    let fonts = EditableFonts::Any;
    let e = (p.ocr_areas_to_text(&[(1, SHEET_AT)], &ocr, fonts)).unwrap_err();
    assert!(e.to_string().contains("no page 2"), "{e}");
    let e = (p.ocr_areas_to_text(&[(0, [0.0, 0.0, f32::NAN, 9.0])], &ocr, fonts)).unwrap_err();
    assert!(e.to_string().contains("isn't a box"), "{e}");
    let own = "no text found besides the page's own";
    for (area, why) in [
        ([700.0, 0.0, 800.0, 100.0], "the area is outside the page"),
        ([30.0, 36.0, 420.0, 60.0], own),
    ] {
        let r = p.ocr_areas_to_text(&[(0, area)], &ocr, fonts).unwrap();
        assert!(
            matches!(&r[..], [(0, OcrResult::Skipped(w))] if w == why),
            "{area:?}: {r:?}"
        );
    }
    assert!(p.to_bytes().unwrap() == was, "the document changed");
}

/// A picture's text made editable on a page with text of its own (#369), read by Poppler: the
/// page's own line, the picture's lines in order, each once, and the other picture's recognised
/// lines; two pictures still.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr_editable::cross_check`.
#[test]
#[ignore]
fn cross_check_an_areas_text_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = pictures_page();
    p.ocr_areas(&[(0, TWO_AT)], &ocr).unwrap();
    let r = p
        .ocr_areas_to_text(&[(0, SHEET_AT)], &ocr, EditableFonts::Any)
        .unwrap();
    assert!(all_converted(&r, 6), "{r:?}");
    let bytes = p.to_bytes().unwrap();
    let text = tools::pdftotext(&bytes);
    let mut from = 0;
    let words = ["Quarterly", "Notice", "seven", "Tickets", "Lost", "Ottawa"];
    for word in words.into_iter().chain(["kilograms"]) {
        assert_eq!(text.matches(word).count(), 1, "{word}: {text}");
        let at = text.find(word).unwrap();
        assert!(at >= from, "{word} out of order: {text}");
        from = at;
    }
    assert_eq!(tools::pdfimages(&bytes, 1).len(), 2, "pictures");
}
