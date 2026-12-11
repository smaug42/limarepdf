//! OCR text layers, with the bundled recognition model. Opt-in, Poppler reads the layer as
//! LimarePDF does: `cargo test -p limarepdf-core --test all -- --ignored ocr::cross_check`.

use crate::common;

use common::compare::cer;
use common::saved::{tools, Saved};
use image::{DynamicImage, GrayImage, Luma};
use limarepdf_core::print::{Orientation, PageSetup, Paper, PerSheet, Scale};
use limarepdf_core::{
    add_font_files, render, text_width, Family, FontChoice, ImageImport, LanguageFiles, ObjectKind,
    Ocr, OcrLanguage, OcrResult, PageObject, Pdf, ScanOptions, TextEdit,
};
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream};
use std::io::Cursor;
use std::sync::Once;

const LINES: [&str; 6] = [
    "Invoice 2026-0417, issued on 12 October 2026.",
    "Please pay the balance within 30 days.",
    "The committee met on Tuesday morning.",
    "Contact accounts@example.org for details.",
    "Shipping weight 14.7 kg, reference ZX-88.",
    "She quickly jumped over the fence.",
];

/// A 4 x 3 inch page of text rendered as a greyscale image at 300 dpi.
fn text_image() -> GrayImage {
    gray(&mut text_page(), 300.0 / 72.0)
}

/// A 4 x 3 inch page of LINES as text, in Helvetica.
fn text_page() -> Pdf {
    let mut content = String::from("BT /F1 12 Tf 16 190 Td 18 TL\n");
    for l in LINES {
        content.push_str(&format!("({l}) '\n"));
    }
    content.push_str("ET");
    helvetica_page(288.0, 216.0, content)
}

/// Lines as long as a page's. Tilted a few degrees, each drops past the next across the page.
const LONG: [&str; 6] = [
    "The harbour office opens at seven, and the first ferry leaves for the island at eight.",
    "Passengers with bicycles board first, then cars, then those travelling on foot alone.",
    "Tickets bought on board cost two euros more than those bought at the office window.",
    "In winter the last ferry back leaves at five, an hour earlier than it does in summer.",
    "Dogs travel free if kept on a lead, but they must stay on the open deck at all times.",
    "Lost property is kept at the office for a month, then given to the town's charities.",
];

/// An 8.5 x 4 inch page drawing `content`, which names Helvetica /F1, turned `deg` degrees
/// anticlockwise about its middle, as a greyscale image at 300 dpi: a scan a little tilted.
fn tilted(deg: f32, content: &str) -> GrayImage {
    let (s, c) = deg.to_radians().sin_cos();
    let (cx, cy) = (306.0, 144.0);
    let (e, f) = (cx - c * cx + s * cy, cy - s * cx - c * cy);
    let content = format!("q {c} {s} {} {c} {e} {f} cm {content} Q", -s);
    gray(&mut helvetica_page(612.0, 288.0, content), 300.0 / 72.0)
}

/// LONG, 11 pt on 14 pt, [`tilted`] `deg` degrees.
fn tilted_image(deg: f32) -> GrayImage {
    let mut content = String::from("BT /F1 11 Tf 60 200 Td 14 TL\n");
    for l in LONG {
        content.push_str(&format!("({l}) '\n"));
    }
    content.push_str("ET");
    tilted(deg, &content)
}

/// A long line, a short one and another long one.
const SHORT_AFTER_LONG: [&str; 3] = [LONG[0], "Shut on all bank days.", LONG[1]];
/// A table's rows, a cell in each of TABLE_AT.
const TABLE: [[&str; 5]; 3] = [
    ["Boat", "Leaves from", "Arrives", "Fare", "Deck"],
    ["Osprey", "Harbour Street", "Island", "four", "open"],
    ["Heron", "North Quay", "Mainland", "five", "shut"],
];
/// Where TABLE's columns start, as the OCR test sheet's do, in points.
const TABLE_AT: [u32; 5] = [68, 125, 284, 363, 435];

/// The lines of [`rows_image`]: SHORT_AFTER_LONG, then TABLE's rows.
fn rows() -> Vec<String> {
    let table = TABLE.iter().map(|r| r.join(" "));
    (SHORT_AFTER_LONG.iter().map(|l| l.to_string()))
        .chain(table)
        .collect()
}

/// SHORT_AFTER_LONG, 11 pt on 14 pt, and TABLE a line below, its rows 22 pt apart,
/// [`tilted`] `deg` degrees. Closer, LimarePDF reads its rows apart only just, and not with
/// the page straightened a little off.
fn rows_image(deg: f32) -> GrayImage {
    let mut content = String::from("BT /F1 11 Tf\n");
    for (i, l) in SHORT_AFTER_LONG.iter().enumerate() {
        content.push_str(&format!("1 0 0 1 60 {} Tm ({l}) Tj\n", 220 - 14 * i));
    }
    for (i, row) in TABLE.iter().enumerate() {
        let y = 164 - 22 * i;
        for (x, cell) in TABLE_AT.iter().zip(row) {
            content.push_str(&format!("1 0 0 1 {x} {y} Tm ({cell}) Tj\n"));
        }
    }
    content.push_str("ET");
    tilted(deg, &content)
}

/// A `w` x `h` point page drawing `content`, which names Helvetica /F1.
fn helvetica_page(w: f32, h: f32, content: String) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, w, h).unwrap();
    let page = p.page_ids()[0];
    let font = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding",
    });
    let cs = p
        .doc
        .add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", cs);
    d.set(
        "Resources",
        dictionary! { "Font" => dictionary! { "F1" => font } },
    );
    p
}

/// Lines in languages written with accented letters: French, Spanish, German, Polish, Czech
/// and Hungarian.
const ACCENTED: [&str; 6] = [
    "Le café ouvre à huit heures, près de la gare.",
    "El niño comió una manzana en el jardín.",
    "Die Brücke über den Fluss ist gesperrt, sagt Jörg.",
    "Łódź leży w środkowej Polsce, nad rzeką.",
    "Příliš žluťoučký kůň úpěl ďábelské ódy.",
    "Árvíztűrő tükörfúrógép és gyöngyös ősz.",
];

/// A 6 x 3 inch page of ACCENTED in a font LimarePDF embeds.
fn accented_page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 432.0, 216.0).unwrap();
    for (i, l) in ACCENTED.iter().enumerate() {
        let y = 40.0 + 26.0 * i as f32;
        p.add_text(0, (16.0, y), l, FontChoice::default(), 12.0, [0.0; 3])
            .unwrap();
    }
    p
}

/// [`accented_page`] as a greyscale image at 300 dpi.
fn accented_image() -> GrayImage {
    gray(&mut accented_page(), 300.0 / 72.0)
}

/// The words of `text` with a letter outside ASCII, end punctuation stripped.
fn accented_words(text: &str) -> Vec<String> {
    let strip = |w: &str| w.trim_matches(|c: char| ".,;:".contains(c)).to_string();
    (text.split_whitespace())
        .filter(|w| !w.is_ascii())
        .map(strip)
        .collect()
}

/// Whether `text` has four in five of ACCENTED's words with a letter outside ASCII. The
/// bundled model reads 22 of the 24: the font draws the carons of Czech ť and ď like
/// apostrophes, and they are read as t and d'.
fn reads_accented(text: &str) -> bool {
    let got = accented_words(text);
    let want = accented_words(&ACCENTED.join("\n"));
    let hits = want.iter().filter(|w| got.contains(w)).count();
    hits * 5 >= want.len() * 4
}

fn gray(p: &mut Pdf, scale: f32) -> GrayImage {
    let hp = render::load(p.snapshot().unwrap(), None).unwrap();
    let b = render::Renderer::new(&hp).render(0, scale).unwrap();
    GrayImage::from_fn(b.width as u32, b.height as u32, |x, y| {
        Luma([b.rgba[(y as usize * b.width + x as usize) * 4]])
    })
}

/// A scanned page: the image as the page's only content.
fn scanned(img: GrayImage) -> Pdf {
    scans(vec![img])
}

/// Scanned pages, each image a page's only content.
fn scans(imgs: Vec<GrayImage>) -> Pdf {
    scans_at(imgs, 300.0)
}

/// Pages scanned at `dpi`, each image a page's only content.
fn scans_at(imgs: Vec<GrayImage>, dpi: f32) -> Pdf {
    let pngs: Vec<Vec<u8>> = (imgs.into_iter())
        .map(|img| {
            let mut png = Cursor::new(Vec::new());
            DynamicImage::ImageLuma8(img)
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            png.into_inner()
        })
        .collect();
    let opts = ImageImport {
        dpi: Some(dpi),
        ..Default::default()
    };
    Pdf::from_images(&pngs, &opts).unwrap()
}

/// A white page, scanned.
fn blank_scan() -> Pdf {
    scanned(GrayImage::from_pixel(600, 600, Luma([255])))
}

/// A dictionary of page 1's resources, resolved.
fn resources(p: &Pdf, cat: &str) -> Dictionary {
    let page = p.page_ids()[0];
    let res = p.doc.get_dictionary(page).unwrap().get(b"Resources").ok();
    let dict = |o: Option<&Object>| {
        (o.and_then(|o| p.doc.dereference(o).ok()))
            .and_then(|(_, o)| o.as_dict().ok().cloned())
            .unwrap_or_default()
    };
    dict(dict(res).get(cat.as_bytes()).ok())
}

/// The names in page 1's resources of category `cat` (`Font`, `XObject`).
fn names(p: &Pdf, cat: &str) -> Vec<String> {
    (resources(p, cat).iter())
        .map(|(k, _)| String::from_utf8_lossy(k).into_owned())
        .collect()
}

/// `obj` put in page 1's resources of category `cat` as `name`.
fn set_resource(p: &mut Pdf, cat: &str, name: &str, obj: ObjectId) {
    let page = p.page_ids()[0];
    let mut d = resources(p, cat);
    d.set(name, obj);
    let mut res = Dictionary::new();
    for c in ["Font", "XObject"] {
        res.set(c, resources(p, c));
    }
    res.set(cat, d);
    let page = p.doc.get_dictionary_mut(page).unwrap();
    page.set("Resources", res);
}

fn helvetica(p: &mut Pdf) -> ObjectId {
    p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding",
    })
}

/// `content` drawn on top of page 1, which names Helvetica /LF1.
fn draw(p: &mut Pdf, content: &str) {
    let font = helvetica(p);
    set_resource(p, "Font", "LF1", font);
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
}

/// A form drawing `content`, which names Helvetica /LF1, and `xobjects`.
fn form(p: &mut Pdf, content: &str, xobjects: Dictionary) -> ObjectId {
    let font = helvetica(p);
    let dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 1000.into(), 1000.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "LF1" => font }, "XObject" => xobjects },
    };
    (p.doc).add_object(Stream::new(dict, content.as_bytes().to_vec()))
}

/// A page number, a Bates number or a stamp: text of the page's own at its foot.
const STAMP: &str = "BT /LF1 10 Tf 200 20 Td (LIM-000123) Tj ET";

fn skipped(r: &[(usize, OcrResult)], why: &str) -> bool {
    matches!(r, [(_, OcrResult::Skipped(w))] if w.contains(why))
}

/// Whether page 1 alone was read, to six lines, and left the way up it was.
fn six_lines(r: &[(usize, OcrResult)]) -> bool {
    matches!(r, [(0, OcrResult::Added { lines: 6, turned, .. })] if *turned == 0)
}

/// Share of the words in LINES found in `text`, ignoring end punctuation.
fn recall(text: &str) -> f32 {
    recall_of(&LINES, text)
}

/// Share of the words in `lines` found in `text`, ignoring end punctuation.
fn recall_of(lines: &[&str], text: &str) -> f32 {
    let strip = |w: &str| w.trim_matches(|c: char| ".,;:".contains(c)).to_string();
    let got: Vec<String> = text.split_whitespace().map(strip).collect();
    let want: Vec<String> = lines
        .iter()
        .flat_map(|l| l.split_whitespace())
        .map(strip)
        .collect();
    let hits = want.iter().filter(|w| got.contains(w)).count();
    hits as f32 / want.len() as f32
}

/// Page 1's turn on screen, clockwise (its `/Rotate`).
fn rotation(p: &Pdf) -> i64 {
    let page = p.doc.get_dictionary(p.page_ids()[0]).unwrap();
    page.get(b"Rotate").and_then(Object::as_i64).unwrap_or(0)
}

/// Whether the lines of `text` are LONG's, in order, each with four in five of its words.
fn long_lines_in_order(text: &str) -> bool {
    let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    read.len() == LONG.len()
        && (LONG.iter().zip(&read)).all(|(want, got)| recall_of(&[want], got) >= 0.8)
}

/// Whether the words of `text` are those of `lines`, in order, nine in ten in their place,
/// however its lines are broken: neither LimarePDF nor Poppler reads a table's row as one
/// line where its cells are far apart.
fn words_in_order(text: &str, lines: &[String]) -> bool {
    let strip = |w: &str| w.trim_matches(|c: char| ".,;:".contains(c)).to_string();
    let got: Vec<String> = text.split_whitespace().map(strip).collect();
    let want: Vec<String> = (lines.iter().flat_map(|l| l.split_whitespace()))
        .map(strip)
        .collect();
    let placed = got.iter().zip(&want).filter(|(g, w)| g == w).count();
    got.len() == want.len() && placed as f32 >= 0.9 * want.len() as f32
}

#[test]
fn adds_an_invisible_searchable_layer() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    let before = gray(&mut p, 1.0);
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(matches!(r[0].1, OcrResult::Added { lines: 6, .. }), "{r:?}");
    let text = p.page_text(0);
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
    let lines = text.lines().filter(|l| !l.trim().is_empty()).count();
    assert_eq!(lines, 6, "{text}");
    assert!(!p.search("committee").unwrap().is_empty());
    // Invisible: the page looks the same.
    let after = gray(&mut p, 1.0);
    assert_eq!(before.as_raw(), after.as_raw());
    // Survives a save and reload.
    let again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert!(recall(&again.page_text(0)) > 0.9);
}

#[test]
fn reads_accented_letters() {
    let ocr = Ocr::bundled().unwrap();
    let img = accented_image();
    let lines = ocr.read(img.as_raw(), img.width(), img.height()).unwrap();
    let read: Vec<String> = lines.iter().map(|l| l.text()).collect();
    assert_eq!(read.len(), 6, "{read:#?}");
    assert!(reads_accented(&read.join("\n")), "{read:#?}");
}

/// The accented letters read reach the text layer, those beyond Western European too: it
/// was written in WinAnsi, which has no Ł, ő or ř.
#[test]
fn accented_letters_reach_the_text_layer() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(accented_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    assert!(reads_accented(&text), "{text}");
    for c in ['Ł', 'ő', 'ř'] {
        assert!(text.contains(c), "{c}: {text}");
    }
    let again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert_eq!(again.page_text(0), text);
}

/// Poppler reads the accented page's text layer as LimarePDF does.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr::cross_check`.
#[test]
#[ignore]
fn cross_check_accented_text_layer_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(accented_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    let ours: Vec<String> = p.page_text(0).split_whitespace().map(Into::into).collect();
    let poppler = tools::pdftotext(&p.to_bytes().unwrap());
    let theirs: Vec<&str> = poppler.split_whitespace().collect();
    assert_eq!(theirs, ours, "{poppler}");
    assert!(poppler.contains('Ł') && poppler.contains('ő'), "{poppler}");
}

/// [`text_image`] with `word` of its (one of [`LINES`]') partly rubbed out: the top `share`
/// of its letters gone, and the box it was in, in the image's pixels.
fn rubbed(word: &str, share: f32) -> (GrayImage, [f32; 4]) {
    let mut img = text_image();
    let words = text_page().page_words(0).unwrap();
    let w = words.iter().find(|w| w.text == word).expect("the word");
    let b = w.bbox.map(|v| v * 300.0 / 72.0);
    let bottom = b[1] + (b[3] - b[1]) * share;
    for y in b[1] as u32..bottom as u32 {
        for x in b[0] as u32..b[2] as u32 {
            img.put_pixel(x, y, Luma([255]));
        }
    }
    (img, b)
}

/// The words marked uncertain on page 1 ([`PageObject::uncertain`]), as read, with their
/// lines' boxes.
fn marked_words(p: &Pdf) -> Vec<(String, [f32; 4])> {
    let objs = p.page_objects(0).unwrap();
    let mut out = Vec::new();
    for o in objs.iter().filter(|o| o.hidden) {
        let chars: Vec<char> = o.text.as_deref().unwrap_or_default().chars().collect();
        for &(a, b) in &o.uncertain {
            out.push((chars[a..b].iter().collect(), o.bbox));
        }
    }
    out
}

/// The page with [`rubbed`]'s word read, and the word's box in page points.
fn rubbed_read(ocr: &Ocr) -> (Pdf, [f32; 4]) {
    let (img, b) = rubbed("committee", 0.5);
    let mut p = scanned(img);
    p.ocr_pages(&[0], ocr).unwrap();
    (p, b.map(|v| v * 72.0 / 300.0))
}

/// #353: the words OCR is unsure of are marked for checking, and they only. On a clean
/// page none is; on the page with one word partly rubbed out, that word is, the report
/// counting it, and saved and opened again it still is. Read again, the marks are the new
/// reading's, none left of the one before.
#[test]
fn a_word_read_unsurely_is_marked() {
    let ocr = Ocr::bundled().unwrap();
    let mut clean = scanned(text_image());
    let r = clean.ocr_pages(&[0], &ocr).unwrap();
    assert!(
        matches!(r[0].1, OcrResult::Added { uncertain: 0, .. }),
        "{r:?}"
    );
    assert_eq!(clean.uncertain_count(), 0, "{:?}", marked_words(&clean));

    let (img, b) = rubbed("committee", 0.5);
    let mut p = scanned(img);
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let marked = marked_words(&p);
    let b = b.map(|v| v * 72.0 / 300.0);
    let there = |l: &[f32; 4]| l[1] < b[3] && b[1] < l[3];
    assert!(marked.len() == 1 && there(&marked[0].1), "{marked:?}");
    assert!(
        matches!(r[0].1, OcrResult::Added { uncertain: 1, .. }),
        "{r:?}"
    );
    let again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert_eq!(marked_words(&again), marked);
    p.ocr_pages_again(&[0], &ocr).unwrap();
    assert_eq!(marked_words(&p), marked);
    assert_eq!(p.uncertain_count(), 1, "the first reading's left");
}

/// A word marked uncertain redacted goes, its mark with it: nothing of either is left in
/// the file.
#[test]
fn a_redacted_uncertain_word_takes_its_mark() {
    let ocr = Ocr::bundled().unwrap();
    let (mut p, b) = rubbed_read(&ocr);
    let (word, _) = marked_words(&p).remove(0);
    p.redact(&[(0, b)]).unwrap();
    assert_eq!(p.uncertain_count(), 0);
    let saved = Saved::of(&mut p);
    saved.assert_gone(&[&word, "LimareUncertain"]);
    assert!(
        recall_of(&LINES[..2], &p.page_text(0)) > 0.9,
        "{}",
        p.page_text(0)
    );
}

/// Poppler reads a page with a word marked uncertain as it does the page with the mark
/// accepted, and as LimarePDF does: the mark holds no text.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr::cross_check`.
#[test]
#[ignore]
fn cross_check_uncertain_words_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    let (mut p, _) = rubbed_read(&ocr);
    assert_eq!(p.uncertain_count(), 1);
    let marked = tools::pdftotext(&p.to_bytes().unwrap());
    let line = p.page_objects(0).unwrap().into_iter();
    let o = line.into_iter().find(|o| !o.uncertain.is_empty()).unwrap();
    p.accept_uncertain(0, o.id, &o.uncertain).unwrap();
    assert_eq!(p.uncertain_count(), 0);
    let accepted = tools::pdftotext(&p.to_bytes().unwrap());
    assert_eq!(marked, accepted);
    let ours: Vec<String> = p.page_text(0).split_whitespace().map(Into::into).collect();
    let theirs: Vec<&str> = marked.split_whitespace().collect();
    assert_eq!(theirs, ours, "{marked}");
}

/// A fax's letters are a few pixels tall. Optimised with the default settings, its page was
/// made black and white, which took their accents and the dots of their i's, and so their
/// words (#321): a text page with letters that small stays grey.
#[test]
fn a_fax_optimised_keeps_its_accents() {
    let ocr = Ocr::bundled().unwrap();
    // ACCENTED as a fax sends it: grey at 100 dpi, its letters about 9 pixels tall.
    let fax = || scans_at(vec![gray(&mut accented_page(), 100.0 / 72.0)], 100.0);
    let mut p = fax();
    p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    assert!(reads_accented(&text), "as scanned:\n{text}");
    let mut p = fax();
    let r = p.optimize_scans(&[0], &ScanOptions::default()).unwrap();
    p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    assert!(reads_accented(&text), "{r:?}\n{text}");
}

#[test]
fn a_page_asked_twice_is_read_once() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    let r = p.ocr_pages(&[0, 0], &ocr).unwrap();
    assert!(
        matches!(r[..], [(0, OcrResult::Added { lines: 6, .. })]),
        "{r:?}"
    );
    assert_eq!(hidden_lines(&p).len(), 6);
}

/// The OCR (hidden) text lines of page 1, top to bottom.
fn hidden_lines(p: &Pdf) -> Vec<PageObject> {
    let mut v: Vec<PageObject> = p
        .page_objects(0)
        .unwrap()
        .into_iter()
        .filter(|o| o.kind == ObjectKind::Text)
        .collect();
    assert!(v.iter().all(|o| o.hidden), "OCR text should be hidden");
    v.sort_by(|a, b| a.bbox[1].total_cmp(&b.bbox[1]));
    v
}

/// Box of the topmost text line, in points from the top-left of the displayed page.
fn first_line_box(p: &mut Pdf) -> [f32; 4] {
    hidden_lines(p).first().expect("no text objects").bbox
}

#[test]
fn words_sit_where_they_are_printed() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    // The first line's baseline is at y = 190 - 18 = 172 pt (from the bottom), so its
    // text occupies roughly 32..46 pt from the top; it starts at x = 16 pt.
    let b = first_line_box(&mut p);
    assert!((b[0] - 16.0).abs() < 4.0, "{b:?}");
    assert!(b[1] > 26.0 && b[1] < 38.0, "{b:?}");
    assert!(b[3] > 40.0 && b[3] < 52.0, "{b:?}");
}

#[test]
fn rotated_page_is_read_upright() {
    let ocr = Ocr::bundled().unwrap();
    // Stored sideways, shown upright through /Rotate 90.
    let img = image::imageops::rotate270(&text_image());
    let mut p = scanned(img);
    let page = p.page_ids()[0];
    p.doc.get_dictionary_mut(page).unwrap().set("Rotate", 90);
    let (w, h) = p.page_size(0).unwrap();
    assert!((w - 288.0).abs() < 1.0, "{w} x {h}");
    assert!((h - 216.0).abs() < 1.0, "{w} x {h}");
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(six_lines(&r), "{r:?}");
    assert_eq!(rotation(&p), 90);
    let text = p.page_text(0);
    assert!(recall(&text) > 0.9, "{text}");
    let b = first_line_box(&mut p);
    assert!((b[0] - 16.0).abs() < 4.0, "{b:?}");
    assert!(b[1] > 26.0 && b[1] < 38.0, "{b:?}");
}

/// A scan lying on its side or upside down is turned upright on screen, as Pages > Rotate
/// turns a page, and read. The turn and the text are one undo step (#225).
#[test]
fn turned_scans_are_turned_upright() {
    let ocr = Ocr::bundled().unwrap();
    let img = text_image();
    // Each scan, and the turn that puts it upright, clockwise.
    let scans = [
        (image::imageops::rotate90(&img), 270),
        (image::imageops::rotate180(&img), 180),
        (image::imageops::rotate270(&img), 90),
    ];
    for (scan, turn) in scans {
        let mut p = scanned(scan);
        let before = p.before();
        let r = p.ocr_pages(&[0], &ocr).unwrap();
        let added =
            matches!(r[..], [(0, OcrResult::Added { lines: 6, turned, .. })] if turned == turn);
        assert!(added, "{turn}: {r:?}");
        assert_eq!(rotation(&p), turn as i64);
        let (w, h) = p.page_size(0).unwrap();
        let size = (w - 288.0).abs() < 1.0 && (h - 216.0).abs() < 1.0;
        assert!(size, "{turn}: {w} x {h}");
        let text = p.page_text(0);
        assert!(recall(&text) > 0.9, "{turn}: {text}");
        let b = first_line_box(&mut p);
        assert!((b[0] - 16.0).abs() < 4.0, "{turn}: {b:?}");
        assert!(b[1] > 26.0 && b[1] < 38.0, "{turn}: {b:?}");
        // Upright now, it is read again as it is.
        let mut again = p.clone();
        let r = again.ocr_pages_again(&[0], &ocr).unwrap();
        assert!(six_lines(&r), "{turn}: {r:?}");
        assert_eq!(rotation(&again), turn as i64);
        let saved = Saved::of(&mut p);
        assert_eq!(saved.unreachable(), [], "{turn}");
        let reopened = Pdf::from_bytes(&saved.bytes, None).unwrap();
        assert_eq!(rotation(&reopened), turn as i64);
        assert!(recall(&reopened.page_text(0)) > 0.9, "{turn}");
        p.restore(before.undo(&p));
        assert_eq!(rotation(&p), 0, "{turn}");
        assert_eq!(p.page_text(0).trim(), "", "{turn}");
    }
}

/// A page with a few words isn't turned, however it lies: there is too little to tell which
/// way up it is. On its side, it was turned round as if upside down.
#[test]
fn a_page_of_a_few_words_is_not_turned() {
    let ocr = Ocr::bundled().unwrap();
    let mut page = Pdf::new();
    page.insert_blank(0, 288.0, 216.0).unwrap();
    let font = FontChoice::default();
    page.add_text(0, (40.0, 100.0), "Total 42.00", font, 12.0, [0.0; 3])
        .unwrap();
    let img = gray(&mut page, 300.0 / 72.0);
    let turns = [
        (img.clone(), 0),
        (image::imageops::rotate90(&img), 90),
        (image::imageops::rotate180(&img), 180),
    ];
    for (scan, turn) in turns {
        let mut p = scanned(scan);
        let r = p.ocr_pages(&[0], &ocr).unwrap();
        let left = match r[..] {
            [(0, OcrResult::Added { turned, .. })] => turned == 0,
            [(0, OcrResult::Skipped(_))] => turn == 90,
            _ => false,
        };
        assert!(left, "{turn}: {r:?}");
        assert_eq!(rotation(&p), 0, "{turn}");
        if turn == 0 {
            assert!(p.page_text(0).contains("Total"), "{}", p.page_text(0));
        }
    }
}

/// A page scanned a little tilted is read line by line without optimising it first: its
/// long lines were read two at once, letters of each in turn (#320). Tilted under 1°, the
/// page is read as it is, each line straightened in its picture; more, it is straightened
/// first. Each line's text is written level, at the height the printed line crosses the
/// middle of the page's text: Poppler reads sloped text in pieces. Tilted 2° or more, where
/// that shows, the report says how much.
#[test]
fn tilted_pages_are_read_line_by_line() {
    let ocr = Ocr::bundled().unwrap();
    let mut level = scanned(tilted_image(0.0));
    level.ocr_pages(&[0], &ocr).unwrap();
    let level = hidden_lines(&level);
    for deg in [2.5f32, -4.5, 0.7] {
        let mut p = scanned(tilted_image(deg));
        let looks = gray(&mut p, 1.0);
        let r = p.ocr_pages(&[0], &ocr).unwrap();
        assert!(six_lines(&r), "{deg}°: {r:?}");
        // Turned anticlockwise, it is reported tilted the other way from 2°.
        let tilted = match r[..] {
            [(0, OcrResult::Added { tilted, .. })] => tilted,
            _ => None,
        };
        let reported = match tilted {
            Some(t) => (t + deg).abs() < 0.3,
            None => deg.abs() < 2.0,
        };
        assert!(reported, "{deg}°: {r:?}");
        let text = p.page_text(0);
        assert!(long_lines_in_order(&text), "{deg}°: {text}");
        let copied = limarepdf_core::words_text(&p.page_words(0).unwrap());
        assert!(long_lines_in_order(&copied), "{deg}°: {copied}");
        let middle = |word: &str| {
            let b = p.find_text_boxes(0, word).unwrap();
            assert_eq!(b.len(), 1, "{deg}°, {word}: {b:?}");
            (b[0][1] + b[0][3]) / 2.0
        };
        let (y0, y1) = (middle("harbour"), middle("eight"));
        assert!((y1 - y0).abs() < 0.5, "{deg}°: {y0} and {y1}");
        // Where the middle of each line of the level page went, turned anticlockwise about
        // the middle of the page (y down).
        let (s, c) = deg.to_radians().sin_cos();
        let lines = hidden_lines(&p);
        assert_eq!(lines.len(), level.len(), "{deg}°");
        let centre = |b: [f32; 4]| ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        for (l, at) in lines.iter().zip(&level) {
            let (x, y) = centre(at.bbox);
            let (x, y) = (x - 306.0, y - 144.0);
            let want = (306.0 + c * x + s * y, 144.0 - s * x + c * y);
            let got = centre(l.bbox);
            let near = (got.0 - want.0).abs() < 3.0 && (got.1 - want.1).abs() < 3.0;
            assert!(near, "{deg}°: {got:?}, not {want:?}: {l:?}");
            // As big as the 11 pt print, so lines 14 pt apart don't overlap.
            let (size, (dx, dy)) = (l.font_size.unwrap(), l.dir.unwrap());
            let fits = (9.0..13.0).contains(&size) && (dx - 1.0).abs() < 1e-3;
            assert!(fits && dy.abs() < 1e-3, "{deg}°: {size} pt, {l:?}");
        }
        assert_eq!(looks.as_raw(), gray(&mut p, 1.0).as_raw(), "{deg}°");
    }
}

/// Poppler reads the tilted page's text layer line by line, as LimarePDF does. Written
/// sloping with the lines, its ends came out as lines of their own, and its words in pieces.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr::cross_check`.
#[test]
#[ignore]
fn cross_check_tilted_text_layer_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    for deg in [2.5f32, -4.5, 0.7] {
        let mut p = scanned(tilted_image(deg));
        p.ocr_pages(&[0], &ocr).unwrap();
        let poppler = tools::pdftotext(&p.to_bytes().unwrap());
        assert!(long_lines_in_order(&poppler), "{deg}°: {poppler}");
    }
    for deg in [4.0f32, -4.0] {
        let mut p = scanned(rows_image(deg));
        p.ocr_pages(&[0], &ocr).unwrap();
        let poppler = tools::pdftotext(&p.to_bytes().unwrap());
        assert!(words_in_order(&poppler, &rows()), "{deg}°: {poppler}");
    }
}

/// A tilted page's lines are written at the height each crosses the middle of its text, so
/// they keep their order: each across its own middle, a short line after a long one came out
/// among the long one's words, and a table a column at a time (#320).
#[test]
fn tilted_short_lines_and_tables_keep_their_order() {
    let ocr = Ocr::bundled().unwrap();
    for deg in [0.0f32, 4.0, -4.0] {
        let mut p = scanned(rows_image(deg));
        p.ocr_pages(&[0], &ocr).unwrap();
        let text = p.page_text(0);
        assert!(words_in_order(&text, &rows()), "{deg}°: {text}");
        let copied = limarepdf_core::words_text(&p.page_words(0).unwrap());
        assert!(words_in_order(&copied, &rows()), "{deg}°: {copied}");
    }
}

/// A heading over two columns, as a gazette prints them.
const HEADING: &str = "Harbour Board Reports for July";
/// The columns' lines. Four have no letters reaching below the line.
const LEFT: [&str; 8] = [
    "The harbour board met on the first Monday of the",
    "month to hear the reports from the ferry office and",
    "the warden who looks after the moorings in the west",
    "basin. All the berths there were taken in the last",
    "season and the waiting list now runs to sixty names",
    "so the board will ask the town to fund a new pontoon",
    "at the north end where the water is still and deep.",
    "The harbour master wrote to the council last week",
];
const RIGHT: [&str; 8] = [
    "Repairs to the old slipway are due to start in April",
    "and should be done before the summer visitors come",
    "The cost is shared between the board and the fishing",
    "cooperative which has also offered to lend its crane",
    "for the heavy work on the old stone ramp at the end",
    "of the quay. Members are asked to move their boats",
    "from the inner basin while the work is carried out",
    "and to check the notices on the board at the gate.",
];
/// The columns' width, in points.
const COLUMN: f32 = 240.0;

/// The space between the words of `line` set justified COLUMN points wide in 10-point Helvetica.
fn spacing(line: &str) -> f32 {
    let words: Vec<&str> = line.split_whitespace().collect();
    let inked: f32 = words.iter().map(|w| text_width(w, 10.0)).sum();
    (COLUMN - inked) / (words.len() - 1) as f32
}

/// The gap between the columns `spaces` of their lines' middle space wide, in points.
fn gutter(spaces: f32) -> f32 {
    let mut gaps: Vec<f32> = LEFT.iter().chain(&RIGHT).map(|l| spacing(l)).collect();
    gaps.sort_by(f32::total_cmp);
    spaces * gaps[gaps.len() / 2]
}

/// HEADING in 16-point Helvetica over LEFT and RIGHT in 10-point on 13, each column justified
/// COLUMN points wide and [`gutter`] `spaces` apart, on an 8.5 x 3 inch page, as a greyscale
/// image at 300 dpi.
fn columns_image(spaces: f32) -> GrayImage {
    columns_page(spaces, &[])
}

/// [`columns_image`] with the lines of a paragraph `below` it across the page, the page a line
/// taller for each.
fn columns_page(spaces: f32, below: &[&str]) -> GrayImage {
    let mut p = Pdf::new();
    let height = 216.0 + 13.0 * below.len() as f32;
    p.insert_blank(0, 612.0, height).unwrap();
    let font = FontChoice::default();
    (p.add_text(0, (50.0, 44.0), HEADING, font, 16.0, [0.0; 3])).unwrap();
    let right = 50.0 + COLUMN + gutter(spaces);
    for (i, (l, r)) in LEFT.iter().zip(RIGHT).enumerate() {
        let y = 76.0 + 13.0 * i as f32;
        for (line, mut x) in [(*l, 50.0), (r, right)] {
            for w in line.split_whitespace() {
                (p.add_text(0, (x, y), w, font, 10.0, [0.0; 3])).unwrap();
                x += text_width(w, 10.0) + spacing(line);
            }
        }
    }
    for (i, l) in below.iter().enumerate() {
        let y = 76.0 + 13.0 * (LEFT.len() + i) as f32 + 6.0;
        (p.add_text(0, (50.0, y), l, font, 10.0, [0.0; 3])).unwrap();
    }
    gray(&mut p, 300.0 / 72.0)
}

/// HEADING, then LEFT, then RIGHT: the columns' lines in reading order.
fn columns() -> Vec<String> {
    let all = [HEADING].iter().chain(&LEFT).chain(&RIGHT);
    all.map(|l| l.to_string()).collect()
}

/// The two columns read, a heading and a line for each column's rows.
fn read_columns(spaces: f32) -> Pdf {
    let mut p = scanned(columns_image(spaces));
    let r = p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    assert!(lines_read(&r, 17), "{spaces} spaces: {r:?}");
    p
}

/// The lines of two columns are written at one size, and the heading over them at its own:
/// each line's size was taken from its own height, smaller without letters below the line,
/// and Poppler read lines of sizes apart out of order (#338).
#[test]
fn columns_are_written_at_one_size() {
    let p = read_columns(6.0);
    let text = p.page_text(0);
    assert!(words_in_order(&text, &columns()), "{text}");
    let sizes: Vec<f32> = hidden_lines(&p)
        .iter()
        .map(|l| l.font_size.unwrap())
        .collect();
    let (heading, body) = sizes.split_first().unwrap();
    let one = body.iter().all(|s| (s - body[0]).abs() < 0.01);
    assert!(one && *heading > 1.3 * body[0], "{sizes:?}");
}

/// Columns two of their spaces apart, as a gazette's narrow gutter, are read a column at a time:
/// too close for recognition to find, each row was read as one line across both (#339).
#[test]
fn columns_close_together_are_read_a_column_at_a_time() {
    let p = read_columns(2.0);
    let text = p.page_text(0);
    assert!(words_in_order(&text, &columns()), "{text}");
    let copied = limarepdf_core::words_text(&p.page_words(0).unwrap());
    assert!(words_in_order(&copied, &columns()), "{copied}");
    let middle = 50.0 + COLUMN + gutter(2.0) / 2.0;
    for l in hidden_lines(&p) {
        let one_side = l.bbox[2] < middle || l.bbox[0] > middle;
        assert!(one_side, "across the gutter at {middle}: {l:?}");
    }
}

/// A paragraph across the page under columns close together is written after both. Moved apart
/// while recognition grouped their lines, the right column was written after the paragraph,
/// which ran on from the left column's lines (#339); LimarePDF read them in order either way.
#[test]
fn a_paragraph_under_columns_close_together_is_read_after_them() {
    const BELOW: [&str; 2] = [
        "Notices for the autumn meeting are posted at the gate and in the ferry office, and all",
        "members who wish to speak are asked to give their names to the clerk by the end of June.",
    ];
    let mut p = scanned(columns_page(2.0, &BELOW));
    let r = p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    assert!(lines_read(&r, 19), "{r:?}");
    let mut lines = columns();
    lines.extend(BELOW.map(String::from));
    let text = p.page_text(0);
    assert!(words_in_order(&text, &lines), "{text}");
    let copied = limarepdf_core::words_text(&p.page_words(0).unwrap());
    assert!(words_in_order(&copied, &lines), "{copied}");
    let written: Vec<String> = (p.page_objects(0).unwrap().into_iter())
        .filter(|o| o.kind == ObjectKind::Text)
        .filter_map(|o| o.text)
        .collect();
    assert!(words_in_order(&written.join("\n"), &lines), "{written:?}");
}

/// Two columns of their own in part of the right column, close together, are written in their
/// place in it. Counted a gutter further right than the rest of the right column, the second
/// was written after the right column's lines under them (#339). Poppler and LimarePDF read
/// the two a row at a time, as they do printed text so close (LimarePDF's reading: #358).
#[test]
fn columns_within_a_column_are_written_in_their_place() {
    const INNER_LEFT: [&str; 4] = [
        "Moorings in the west basin",
        "are let for the whole year",
        "and the fee is paid to the",
        "harbour office in January",
    ];
    const INNER_RIGHT: [&str; 4] = [
        "Visitors at the north quay",
        "pay for each night they stay",
        "at the box beside the gate or",
        "to the warden in the evening",
    ];
    let mut page = Pdf::new();
    page.insert_blank(0, 612.0, 216.0).unwrap();
    let font = FontChoice::default();
    (page.add_text(0, (50.0, 44.0), HEADING, font, 16.0, [0.0; 3])).unwrap();
    let right = 50.0 + COLUMN + gutter(2.0);
    let widest = INNER_LEFT
        .map(|l| text_width(l, 10.0))
        .into_iter()
        .fold(0.0, f32::max);
    let inner = right + widest + gutter(2.0);
    for i in 0..LEFT.len() {
        let y = 76.0 + 13.0 * i as f32;
        let mut justified = vec![(LEFT[i], 50.0)];
        match i.checked_sub(2).filter(|&k| k < INNER_LEFT.len()) {
            Some(k) => {
                (page.add_text(0, (right, y), INNER_LEFT[k], font, 10.0, [0.0; 3])).unwrap();
                (page.add_text(0, (inner, y), INNER_RIGHT[k], font, 10.0, [0.0; 3])).unwrap();
            }
            None => justified.push((RIGHT[i], right)),
        }
        for (line, mut x) in justified {
            for w in line.split_whitespace() {
                (page.add_text(0, (x, y), w, font, 10.0, [0.0; 3])).unwrap();
                x += text_width(w, 10.0) + spacing(line);
            }
        }
    }
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    let r = p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    assert!(lines_read(&r, 21), "{r:?}");
    let right_column = RIGHT[..2]
        .iter()
        .chain(&INNER_LEFT)
        .chain(&INNER_RIGHT)
        .chain(&RIGHT[6..]);
    let all = [HEADING].iter().chain(&LEFT).chain(right_column);
    let lines: Vec<String> = all.map(|l| l.to_string()).collect();
    let written: Vec<String> = (p.page_objects(0).unwrap().into_iter())
        .filter(|o| o.kind == ObjectKind::Text)
        .filter_map(|o| o.text)
        .collect();
    assert!(words_in_order(&written.join("\n"), &lines), "{written:?}");
}

/// Poppler reads the columns a column at a time, as LimarePDF does, far apart and close.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr::cross_check`.
#[test]
#[ignore]
fn cross_check_columns_with_poppler() {
    for spaces in [6.0, 2.0] {
        let mut p = read_columns(spaces);
        let poppler = tools::pdftotext(&p.to_bytes().unwrap());
        assert!(words_in_order(&poppler, &columns()), "{spaces}: {poppler}");
    }
}

/// Rows whose halves are a space of theirs apart, as a river running down a justified column,
/// are read a row at a time: a gutter is wider than the spaces between words (a guard).
#[test]
fn a_river_down_a_column_is_not_a_gutter() {
    let mut p = scanned(columns_image(1.0));
    let r = p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    assert!(lines_read(&r, 9), "{r:?}");
    let rows = LEFT.iter().zip(RIGHT).map(|(l, r)| format!("{l} {r}"));
    let rows: Vec<String> = [HEADING.to_string()].into_iter().chain(rows).collect();
    let text = p.page_text(0);
    assert!(words_in_order(&text, &rows), "{text}");
}

/// Typewritten rows, a space in each at the same place as the letters of a fixed-width face
/// line up, are read a row at a time (a guard).
#[test]
fn typewritten_rows_whose_spaces_line_up_are_read_whole() {
    const TYPED: [&str; 6] = [
        "The ferry leaves at seven from the quay and the first bus",
        "Boats moored in the west basin pay the summer rate",
        "Tickets for the bus are sold at the office by the gate",
        "Lost keys are taken to the office and kept for a month",
        "Nets left on a wall are moved to the store each evening",
        "Fuel is sold at the pump beside the slipway until six",
    ];
    let mut page = Pdf::new();
    page.insert_blank(0, 612.0, 216.0).unwrap();
    let courier = FontChoice {
        family: Family::Courier,
        ..Default::default()
    };
    for (i, l) in TYPED.iter().enumerate() {
        let at = (40.0, 50.0 + 20.0 * i as f32);
        (page.add_text(0, at, l, courier, 12.0, [0.0; 3])).unwrap();
    }
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    let r = p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    assert!(six_lines(&r), "{r:?}");
    let text = p.page_text(0);
    let typed = TYPED.map(String::from);
    assert!(words_in_order(&text, &typed), "{text}");
}

/// A form's table, a label and four cells to a row, each two spaces from the next, is read a
/// line to a row, as recognition finds them: its cells line up down the rows like narrow
/// gutters, and a label with the cells beside it was taken for a column, each row read as
/// four lines (a guard).
#[test]
fn a_form_table_with_cells_close_together_is_read_a_row_at_a_time() {
    const LABELS: [&str; 5] = [
        "Mooring in the west basin",
        "Berth at the north quay",
        "Winter storage ashore",
        "Use of the slipway crane",
        "Visitors at the pontoon",
    ];
    const CELLS: [&str; 4] = ["Raise", "Lower", "For good", "For one season"];
    let mut page = Pdf::new();
    page.insert_blank(0, 612.0, 216.0).unwrap();
    let font = FontChoice::default();
    let width = |s: &str| text_width(s, 10.0);
    let y = |i: usize| 50.0 + 22.0 * i as f32;
    // The labels set against the cells.
    let mut x = 40.0 + LABELS.map(width).into_iter().fold(0.0, f32::max);
    for (i, l) in LABELS.iter().enumerate() {
        (page.add_text(0, (x - width(l), y(i)), l, font, 10.0, [0.0; 3])).unwrap();
    }
    for cell in CELLS {
        x += 2.0 * width(" ");
        for i in 0..LABELS.len() {
            (page.add_text(0, (x, y(i)), cell, font, 10.0, [0.0; 3])).unwrap();
        }
        x += width(cell);
    }
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    let r = p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    assert!(lines_read(&r, 5), "{r:?}");
    let rows = LABELS.map(|l| format!("{l} {}", CELLS.join(" ")));
    let text = p.page_text(0);
    assert!(words_in_order(&text, &rows), "{text}");
    let copied = limarepdf_core::words_text(&p.page_words(0).unwrap());
    assert!(words_in_order(&copied, &rows), "{copied}");
}

/// Lines in boxes, each [`BOXED`] line's 1-point border so many points above and below its
/// print and 6.5 at its ends, one box tinted, as a browser draws them.
const BOXED: [(&str, f32, Option<f32>); 5] = [
    ("Box 2 pt: quote order No. 48213 when you write.", 2.0, None),
    ("Box 4 pt: quote order No. 48213 when you write.", 4.0, None),
    ("Box 6 pt: please quote order No. 48213 in full.", 6.0, None),
    ("Box 8 pt: please quote order No. 48213 in full.", 8.0, None),
    (
        "Tinted box: the meeting starts at nine sharp.",
        4.0,
        Some(0.93),
    ),
];

/// A table's rows, ruled in grey as a browser draws one, its header and total rows tinted.
/// Not "11", which this Helvetica sets wide enough to be read as two words, nor a figure
/// alone in a cell, which may not be read on open paper either.
const RULED: [[&str; 3]; 4] = [
    ["Item", "Qty", "Price"],
    ["Paper, A4 ream", "40", "$22.00"],
    ["Toner cartridge", "12", "$96.50"],
    ["Amount due", "", "$528.50"],
];

/// A letter page of [`BOXED`]'s lines and [`RULED`]'s table in 11-point Helvetica, with their
/// tints, and with the boxes' borders and the table's rules if `ruled`, scanned at 300 dpi
/// and read. A whole page, as the binariser's window is a sixteenth of its long side.
fn read_boxes(ruled: bool) -> (Pdf, Vec<(usize, OcrResult)>) {
    // Helvetica's print reaches 0.905 of its size above the baseline and 0.212 below.
    let (up, down) = (0.905 * 11.0, 0.212 * 11.0);
    let (mut tints, mut rules, mut text) = (String::new(), String::new(), String::new());
    for (i, (line, room, tint)) in BOXED.iter().enumerate() {
        let y = 700.0 - 50.0 * i as f32;
        let (x0, y0) = (60.0 - 6.5, y - down - room - 0.5);
        let (w, h) = (text_width(line, 11.0) + 13.0, up + down + 2.0 * room + 1.0);
        if let Some(g) = tint {
            tints.push_str(&format!("{g} g {x0} {y0} {w} {h} re f\n"));
        }
        rules.push_str(&format!("{x0} {y0} {w} {h} re S\n"));
        text.push_str(&format!("BT /F1 11 Tf 60 {y} Td ({line}) Tj ET\n"));
    }
    // Cells 4 points above and below their print and 12 before it, ruled 0.75 points wide.
    let (lefts, right) = ([48.0, 152.0, 196.0], 258.0);
    let base = |r: usize| 420.0 - 21.0 * r as f32;
    let top = |r: usize| base(r) + up + 4.0;
    for (r, g) in [(0, 0.83), (3, 0.89)] {
        tints.push_str(&format!("{g} g 48 {} 210 21 re f\n", top(r) - 21.0));
    }
    let mut grid = String::from("Q q 0.47 G 0.75 w\n");
    for r in 0..=RULED.len() {
        grid.push_str(&format!("48 {0} m {right} {0} l S\n", top(r)));
    }
    for x in lefts.into_iter().chain([right]) {
        grid.push_str(&format!("{x} {} m {x} {} l S\n", top(0), top(RULED.len())));
    }
    rules.push_str(&grid);
    for (r, row) in RULED.iter().enumerate() {
        for (x, cell) in lefts.iter().zip(row) {
            let at = (x + 12.0, base(r));
            text.push_str(&format!(
                "BT /F1 11 Tf {} {} Td ({cell}) Tj ET\n",
                at.0, at.1
            ));
        }
    }
    let rules = match ruled {
        true => format!("q 0.2 G 1 w {rules}Q\n"),
        false => String::new(),
    };
    let content = format!("{tints}{rules}0 g\n{text}");
    let mut p = scanned(gray(
        &mut helvetica_page(612.0, 792.0, content),
        300.0 / 72.0,
    ));
    let r = p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    (p, r)
}

/// Lines in boxes with their borders close, and a table's ruled cells, as forms print them,
/// are read as they are on open paper, to the same text in the same place: the borders aren't
/// taken for print (#371: the borders 2 and 4 points away and the tinted box's made one word
/// with the words they held, read "Box 4 pt:quote" and "starts t ine sharp"; one 6 points away
/// was read again as a line of its own, "Ples quot re No. 41 e you writ" on the run's tight
/// page; and the table's grid as a word, "SE", read with its last two rows as one line).
#[test]
fn lines_in_boxes_and_ruled_tables_are_read_as_on_open_paper() {
    let (open, read) = read_boxes(false);
    let mut want: Vec<String> = BOXED.iter().map(|b| b.0.to_string()).collect();
    want.extend(RULED.iter().map(|r| r.join(" ")));
    let text = open.page_text(0);
    assert!(words_in_order(&text, &want), "on open paper: {text}");
    let (boxed, r) = read_boxes(true);
    assert_eq!(boxed.page_text(0), text);
    assert_eq!(r, read);
    let boxes = |p: &Pdf| {
        hidden_lines(p)
            .into_iter()
            .map(|o| o.bbox)
            .collect::<Vec<_>>()
    };
    for (a, b) in boxes(&boxed).into_iter().zip(boxes(&open)) {
        let off = (0..4).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max);
        assert!(
            off <= 1.0,
            "a line's box {a:?} where it is {b:?} on open paper"
        );
    }
}

/// Lines printed white on dark bands, as headings and table headers are, and on plain paper
/// round them, as [`REVERSED_AT`] prints them.
const REVERSED: [&str; 7] = [
    "Plain line before the bands, for comparison.",
    "Band navy: amount due by 30 June.",
    "Band black: total $1,284.50 paid.",
    "Header on blue: paper, toner and staples.",
    "Invoice summary on navy, white text",
    "Total due by 30 June: $1,284.50 including tax.",
    "Plain line after the bands, for comparison.",
];

/// A band behind a line: its grey, and how far it reaches above and below the print, in points.
type BandBehind = (f32, f32);

/// How each of [`REVERSED`]'s lines is printed: its baseline, the band starting behind it, if
/// one does, and whether the line is white. A band 0 points round its print is as tall as its
/// lines, as a word processor shades a paragraph: it holds the line after it too.
const REVERSED_AT: [(f32, Option<BandBehind>, bool); 7] = [
    (720.0, None, false),
    (680.0, Some((0.21, 10.0)), true),
    (630.0, Some((0.07, 10.0)), true),
    (580.0, Some((0.43, 4.0)), true),
    (530.0, Some((0.21, 0.0)), true),
    (517.7, None, true),
    (470.0, None, false),
];

/// A letter page of [`REVERSED`]'s lines in 11-point Helvetica on their bands, from 60 points
/// across, the bands from 12 points before the text and 525 wide, turned `deg` degrees
/// anticlockwise about its middle, scanned at `dpi` lying `turns` quarter turns clockwise from
/// upright, and read.
fn read_reversed(dpi: f32, deg: f32, turns: u8) -> Pdf {
    let (up, down) = (0.905 * 11.0, 0.212 * 11.0);
    let (mut bands, mut text) = (String::new(), String::new());
    for (i, (line, &(y, band, white))) in REVERSED.iter().zip(&REVERSED_AT).enumerate() {
        if let Some((g, room)) = band {
            let bottom = match room == 0.0 {
                true => REVERSED_AT[i + 1].0 - down,
                false => y - down - room,
            };
            let top = y + up + room;
            bands.push_str(&format!("{g} g 48 {bottom} 525 {} re f\n", top - bottom));
        }
        let ink = if white { 1 } else { 0 };
        text.push_str(&format!("{ink} g BT /F1 11 Tf 60 {y} Td ({line}) Tj ET\n"));
    }
    let (s, c) = deg.to_radians().sin_cos();
    let (cx, cy) = (306.0, 396.0);
    let (e, f) = (cx - c * cx + s * cy, cy - s * cx - c * cy);
    let content = format!("q {c} {s} {} {c} {e} {f} cm {bands}{text} Q", -s);
    let img = gray(&mut helvetica_page(612.0, 792.0, content), dpi / 72.0);
    let img = match turns {
        1 => image::imageops::rotate90(&img),
        2 => image::imageops::rotate180(&img),
        3 => image::imageops::rotate270(&img),
        _ => img,
    };
    let mut p = scans_at(vec![img], dpi);
    p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    p
}

/// Light letters on a dark band, navy's grey, black's and an office blue's, are read as dark
/// ones on paper are, in their place among the page's lines, at 300 and 150 dpi and on the
/// page tilted 0.6°; so are two lines on a band as tall as they are (#365: none of them were
/// read, the bands' letters taken for the paper between their ink; a first fix, judging a band
/// a block by its box, left the bands of the run's photocopied page, turned 0.6°, unread: the
/// paper past a page-wide band's sloping edges is a seventh of its box).
#[test]
fn light_letters_on_dark_bands_are_read() {
    let want: Vec<String> = REVERSED.iter().map(|l| l.to_string()).collect();
    for (dpi, deg) in [(300.0, 0.0), (150.0, 0.0), (300.0, 0.6)] {
        let text = read_reversed(dpi, deg, 0).page_text(0);
        assert!(words_in_order(&text, &want), "{deg}° at {dpi} dpi: {text}");
    }
}

/// [`read_reversed`]'s page tilted 0.6°, scanned lying on its side either way or upside down,
/// is read as it is upright, to the letter, its bands' lines too (#365: a first fix found the
/// bands on the page as it lay, before turning it upright, and on its side took a band running
/// down it, the paper beside its sloping sides in its box, for no band).
#[test]
fn light_letters_on_dark_bands_are_read_on_a_turned_scan() {
    let upright = read_reversed(300.0, 0.6, 0).page_text(0);
    for turns in [1, 2, 3] {
        let text = read_reversed(300.0, 0.6, turns).page_text(0);
        assert_eq!(text, upright, "{turns} quarter turns clockwise");
    }
}

/// A table's sizes, each word a letter or a digit.
const SIZES: [&str; 3] = ["4 x 6 m", "3 x 6 m", "2 x 4 m"];

/// Five of LEFT's lines over SIZES, a row to a line, all in 10-point Helvetica, read.
fn read_sizes() -> Pdf {
    let mut page = Pdf::new();
    page.insert_blank(0, 612.0, 216.0).unwrap();
    let font = FontChoice::default();
    let lines = LEFT[..5].iter().chain(&SIZES);
    for (i, l) in lines.enumerate() {
        let y = 44.0 + 14.0 * i as f32;
        (page.add_text(0, (50.0, y), l, font, 10.0, [0.0; 3])).unwrap();
    }
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    let r = p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    assert!(lines_read(&r, 8), "{r:?}");
    p
}

/// LEFT's five lines, then SIZES.
fn sizes() -> Vec<String> {
    let lines = LEFT[..5].iter().chain(&SIZES);
    lines.map(|l| l.to_string()).collect()
}

/// A line of one-letter words, a table's sizes written at the size of the text beside it, has
/// its words 0.4 em or more apart: Poppler takes such a line for letter-spaced text and runs
/// its words together where they are closer, and the sizes read "4x6 m" (#338).
#[test]
fn one_letter_words_are_written_apart() {
    let p = read_sizes();
    let text = p.page_text(0);
    assert!(words_in_order(&text, &sizes()), "{text}");
    let objects = p.page_objects(0).unwrap();
    let words = p.page_words(0).unwrap();
    let mut apart = 0;
    for pair in words.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.object == b.object && [a, b].iter().all(|w| w.text.chars().count() == 1) {
            let size = objects[a.object.unwrap()].font_size.unwrap();
            let gap = b.bbox[0] - a.bbox[2];
            assert!(gap >= 0.4 * size, "{gap} at {size}: {a:?} {b:?}");
            apart += 1;
        }
    }
    assert_eq!(apart, 9);
}

/// Poppler reads the sizes with their spaces.
#[test]
#[ignore]
fn cross_check_one_letter_words_with_poppler() {
    let mut p = read_sizes();
    let poppler = tools::pdftotext(&p.to_bytes().unwrap());
    assert!(words_in_order(&poppler, &sizes()), "{poppler}");
}

/// A table's rows, a cell to a column.
const PLOTS: [[&str; 5]; 5] = [
    ["Plot", "Holder", "Size", "Fee", "Paid"],
    ["A-12", "J. Okafor", "3 x 6 m", "$45.00", "Feb 11"],
    ["B-07", "M. Lindqvist", "3 x 3 m", "$25.00", "Mar 2"],
    ["C-03", "R. Thibodeau", "4 x 6 m", "$55.00", "no"],
    ["D-15", "S. Patel & K. Wong", "3 x 6 m", "$45.00", "Jan 28"],
];

/// LEFT's first four lines in 11-point Helvetica, PLOTS in 9-point, then LEFT's last four,
/// read.
fn read_plots() -> Pdf {
    let mut page = Pdf::new();
    page.insert_blank(0, 612.0, 300.0).unwrap();
    let font = FontChoice::default();
    let mut y = 44.0;
    for l in &LEFT[..4] {
        (page.add_text(0, (50.0, y), l, font, 11.0, [0.0; 3])).unwrap();
        y += 14.0;
    }
    for row in PLOTS {
        y += 18.0;
        for (cell, x) in row.iter().zip([50.0, 110.0, 230.0, 300.0, 370.0]) {
            (page.add_text(0, (x, y), cell, font, 9.0, [0.0; 3])).unwrap();
        }
    }
    y += 14.0;
    for l in &LEFT[4..] {
        y += 14.0;
        (page.add_text(0, (50.0, y), l, font, 11.0, [0.0; 3])).unwrap();
    }
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    p
}

/// LEFT's lines, PLOTS' rows between them.
fn plots() -> Vec<String> {
    let (above, below) = (LEFT[..4].iter(), LEFT[4..].iter());
    let rows = PLOTS.map(|r| r.join(" "));
    let lines = above.map(|l| l.to_string()).chain(rows);
    lines.chain(below.map(|l| l.to_string())).collect()
}

/// A table in print a little smaller than the text around it is read a row at a time: its
/// cells, written at the text's size, stood taller than their print, and its rows read as one
/// block, cut a column at a time (#338).
#[test]
fn a_table_in_smaller_print_is_read_a_row_at_a_time() {
    let p = read_plots();
    let text = p.page_text(0);
    assert!(words_in_order(&text, &plots()), "{text}");
    let copied = limarepdf_core::words_text(&p.page_words(0).unwrap());
    assert!(words_in_order(&copied, &plots()), "{copied}");
}

/// Poppler reads the table a row at a time.
#[test]
#[ignore]
fn cross_check_a_table_in_smaller_print_with_poppler() {
    let mut p = read_plots();
    let poppler = tools::pdftotext(&p.to_bytes().unwrap());
    assert!(words_in_order(&poppler, &plots()), "{poppler}");
}

/// A receipt's rows, a field to a column.
const RECEIPT: [[&str; 3]; 2] = [
    ["Receipt 20417", "Qty 12", "Total 45.00"],
    ["Ref: HSG/2026/A-12", "Date: 2026-02-11", "Paid in cash"],
];

/// LEFT's first four lines in 11-point Helvetica, RECEIPT in 9-point, its fields 18 points
/// apart, then LEFT's last four, read.
fn read_receipt() -> Pdf {
    let mut page = Pdf::new();
    page.insert_blank(0, 612.0, 216.0).unwrap();
    let font = FontChoice::default();
    let mut y = 44.0;
    for l in &LEFT[..4] {
        (page.add_text(0, (50.0, y), l, font, 11.0, [0.0; 3])).unwrap();
        y += 14.0;
    }
    for row in RECEIPT {
        let mut x = 50.0;
        for field in row {
            (page.add_text(0, (x, y), field, font, 9.0, [0.0; 3])).unwrap();
            x += text_width(field, 9.0) + 18.0;
        }
        y += 12.0;
    }
    for l in &LEFT[4..] {
        y += 14.0;
        (page.add_text(0, (50.0, y), l, font, 11.0, [0.0; 3])).unwrap();
    }
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    p
}

/// LEFT's lines, RECEIPT's rows between them.
fn receipt() -> Vec<String> {
    let (above, below) = (LEFT[..4].iter(), LEFT[4..].iter());
    let rows = RECEIPT.map(|r| r.join(" "));
    let lines = above.map(|l| l.to_string()).chain(rows);
    lines.chain(below.map(|l| l.to_string())).collect()
}

/// A table's row read as one line, its cells far apart, keeps its own size, as a row read a
/// line to a cell does: as long as half the text's lines, it was taken for the text and
/// written at its size, and on the test sheet Poppler read its cells apart from the row above,
/// written at its own (#338).
#[test]
fn a_row_read_as_one_line_keeps_its_size() {
    let p = read_receipt();
    let text = p.page_text(0);
    assert!(words_in_order(&text, &receipt()), "{text}");
    let lines = hidden_lines(&p);
    let size = |word: &str| {
        let mut all = lines.iter();
        let line = all.find(|l| l.text.as_deref().unwrap_or("").contains(word));
        line.and_then(|l| l.font_size).unwrap()
    };
    let text = size("harbour");
    for word in ["Receipt", "Ref:"] {
        let size = size(word);
        assert!(size < 0.9 * text, "{word} at {size} by {text}");
    }
}

/// Poppler reads the receipt a row at a time.
#[test]
#[ignore]
fn cross_check_a_row_read_as_one_line_with_poppler() {
    let mut p = read_receipt();
    let poppler = tools::pdftotext(&p.to_bytes().unwrap());
    assert!(words_in_order(&poppler, &receipt()), "{poppler}");
}

/// A form's rows, a label and its value, half with letters below the line.
const FORM: [[&str; 2]; 4] = [
    ["Holder", "R. Thibodeau"],
    ["Paying by", "cheque"],
    ["Plot", "C-03"],
    ["Signed", "yes"],
];

/// LEFT's first four lines in 11-point Helvetica, then FORM in the same print, each value two
/// ems after its label, read.
fn read_form() -> Pdf {
    let mut page = Pdf::new();
    page.insert_blank(0, 612.0, 216.0).unwrap();
    let font = FontChoice::default();
    let mut y = 44.0;
    for l in &LEFT[..4] {
        (page.add_text(0, (50.0, y), l, font, 11.0, [0.0; 3])).unwrap();
        y += 14.0;
    }
    for [label, value] in FORM {
        (page.add_text(0, (50.0, y), label, font, 11.0, [0.0; 3])).unwrap();
        let x = 50.0 + text_width(label, 11.0) + 22.0;
        (page.add_text(0, (x, y), value, font, 11.0, [0.0; 3])).unwrap();
        y += 14.0;
    }
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    p
}

/// A form's rows, each a label and a value far apart, are written at one size, as the text
/// is: each at its own, those without letters below the line were a fifth smaller than the
/// rest, and on a scanned form Poppler read the rows out of order (#338).
#[test]
fn the_rows_of_a_form_are_written_at_one_size() {
    let p = read_form();
    let text = p.page_text(0);
    let (above, form) = (LEFT[..4].iter(), FORM.map(|r| r.join(" ")));
    let lines: Vec<String> = above.map(|l| l.to_string()).chain(form).collect();
    assert!(words_in_order(&text, &lines), "{text}");
    let hidden = hidden_lines(&p);
    let size = |label: &str| {
        let mut all = hidden.iter();
        let line = all.find(|l| l.text.as_deref().unwrap_or("").starts_with(label));
        line.and_then(|l| l.font_size).unwrap()
    };
    let sizes = FORM.map(|[label, _]| size(label));
    assert!(sizes.iter().all(|&s| s == sizes[0]), "{sizes:?}");
}

/// A row of text cut in two by a wide gap, as a redaction leaves.
const CUT: [&str; 2] = ["The deed for", "was then filed"];

/// LEFT's first four lines in 11-point Helvetica, CUT's two pieces 100 points apart in the same
/// print, then LEFT's last four, read.
fn read_cut_row() -> Pdf {
    let mut page = Pdf::new();
    page.insert_blank(0, 612.0, 216.0).unwrap();
    let font = FontChoice::default();
    let mut y = 44.0;
    for l in &LEFT[..4] {
        (page.add_text(0, (50.0, y), l, font, 11.0, [0.0; 3])).unwrap();
        y += 14.0;
    }
    (page.add_text(0, (50.0, y), CUT[0], font, 11.0, [0.0; 3])).unwrap();
    let x = 50.0 + text_width(CUT[0], 11.0) + 100.0;
    (page.add_text(0, (x, y), CUT[1], font, 11.0, [0.0; 3])).unwrap();
    for l in &LEFT[4..] {
        y += 14.0;
        (page.add_text(0, (50.0, y), l, font, 11.0, [0.0; 3])).unwrap();
    }
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    p.ocr_pages(&[0], &Ocr::bundled().unwrap()).unwrap();
    p
}

/// A row of text cut in two by a wide gap is written at the text's size, as a table has two
/// rows or more: its pieces, each short with the other beside it, were taken for a table's
/// cells and written at a size of their own, without letters below the line a fifth smaller,
/// and Poppler read a court judgement's paragraph out of order (#338).
#[test]
fn a_row_cut_by_a_gap_is_written_at_the_texts_size() {
    let p = read_cut_row();
    let text = p.page_text(0);
    let (above, below) = (LEFT[..4].iter(), LEFT[4..].iter());
    let lines: Vec<String> = (above.chain(&CUT).chain(below))
        .map(|l| l.to_string())
        .collect();
    assert!(words_in_order(&text, &lines), "{text}");
    let hidden = hidden_lines(&p);
    let size = |word: &str| {
        let mut all = hidden.iter();
        let line = all.find(|l| l.text.as_deref().unwrap_or("").contains(word));
        line.and_then(|l| l.font_size).unwrap()
    };
    let text = size("harbour");
    for word in ["deed", "filed"] {
        assert_eq!(size(word), text, "{word}");
    }
}

/// Text another app wrote sloping with a tilted scan's lines, as Tesseract does, is read line
/// by line: tilted, the end of each line drops past the start of the next (#320).
#[test]
fn sloped_text_is_read_line_by_line() {
    for deg in [2.5f32, -4.5] {
        let (s, c) = deg.to_radians().sin_cos();
        let mut content = String::from("BT 3 Tr /F1 11 Tf\n");
        for (i, l) in LONG.iter().enumerate() {
            // Where tilted_image's line starts, turned anticlockwise about the page's middle.
            let (x, y) = (60.0 - 306.0, 200.0 - 14.0 * i as f32 - 144.0);
            let (x, y) = (306.0 + c * x - s * y, 144.0 + s * x + c * y);
            content.push_str(&format!("{c} {s} {} {c} {x} {y} Tm ({l}) Tj\n", -s));
        }
        content.push_str("ET");
        let p = helvetica_page(612.0, 288.0, content);
        let text = p.page_text(0);
        assert!(long_lines_in_order(&text), "{deg}°: {text}");
        let copied = limarepdf_core::words_text(&p.page_words(0).unwrap());
        assert!(long_lines_in_order(&copied), "{deg}°: {copied}");
    }
}

/// A tilted page's lines are edited, read again, saved, removed and undone as a straight
/// page's are (#320).
#[test]
fn tilted_text_is_edited_read_again_and_removed() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(tilted_image(2.5));
    let looks = gray(&mut p, 1.0);
    p.ocr_pages(&[0], &ocr).unwrap();
    let line = hidden_lines(&p)
        .into_iter()
        .find(|o| o.text.as_deref().unwrap_or("").contains("harbour"))
        .expect("no line with harbour");
    let edit = TextEdit {
        text: "The harbour office opens at nine.".into(),
        font: None,
        size: None,
        color: None,
        parts: Vec::new(),
    };
    p.edit_text(0, line.id, &edit).unwrap();
    let edited = (hidden_lines(&p).into_iter())
        .find(|o| o.text.as_deref() == Some(edit.text.as_str()))
        .expect("no edited line");
    assert_eq!(edited.dir, line.dir);
    let r = p.ocr_pages_again(&[0], &ocr).unwrap();
    assert!(six_lines(&r), "{r:?}");
    let text = p.page_text(0);
    assert!(long_lines_in_order(&text), "{text}");
    let words = ["harbour", "Passengers", "bicycles", "charities"];
    Saved::of(&mut p).assert_kept(&words);
    let again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    let again = again.page_text(0);
    assert!(long_lines_in_order(&again), "{again}");
    let before = p.before();
    let r = p.remove_recognised_text(&[0]).unwrap();
    assert_eq!(r, [(0, OcrResult::Removed { lines: 6 })]);
    assert_eq!(p.page_text(0).trim(), "");
    assert_eq!(looks.as_raw(), gray(&mut p, 1.0).as_raw());
    let saved = Saved::of(&mut p);
    saved.assert_gone(&words);
    assert_eq!(saved.unreachable(), []);
    p.restore(before.undo(&p));
    assert!(long_lines_in_order(&p.page_text(0)), "{}", p.page_text(0));
}

#[test]
fn recognised_pages_are_skipped() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(skipped(&r, "already has recognised text"), "{r:?}");
}

/// A page of text that isn't a scan has its text already.
#[test]
fn pages_of_text_alone_are_skipped() {
    let ocr = Ocr::bundled().unwrap();
    let r = text_page().ocr_pages(&[0], &ocr).unwrap();
    assert!(skipped(&r, "already has text"), "{r:?}");
}

/// A scan with a little text of its own, such as a Bates number, is read, and what the page
/// already has isn't added again (#223). Its text and the text read are read together: the
/// number at the foot of the page comes last.
#[test]
fn scans_with_some_text_are_read() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    draw(&mut p, STAMP);
    let before = gray(&mut p, 1.0);
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(six_lines(&r), "{r:?}");
    let text = p.page_text(0);
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
    let stamps = p.find_text_boxes(0, "LIM-000123").unwrap();
    assert_eq!(stamps.len(), 1, "{text}");
    assert!(text.trim_end().ends_with("fence.\nLIM-000123"), "{text}");
    let words = p.page_words(0).unwrap();
    let copied = limarepdf_core::words_text(&words);
    assert!(copied.contains("Invoice"), "{copied}");
    assert!(copied.ends_with("LIM-000123"), "{copied}");
    assert_eq!(before.as_raw(), gray(&mut p, 1.0).as_raw());
}

/// A page of text above bar charts is read: the bars, solid and holding more of the ink
/// than the letters, were taken for the page's letter size, and no text was found.
#[test]
fn text_beside_a_bar_chart_is_read() {
    let mut content = String::from("BT /F1 12 Tf 16 400 Td 18 TL\n");
    for l in LINES {
        content.push_str(&format!("({l}) '\n"));
    }
    content.push_str("ET\n");
    // Wide bars, and thin ones.
    for (i, h) in [25, 40, 55, 35, 60].iter().enumerate() {
        content.push_str(&format!("{} 40 40 {h} re f\n", 30 + 50 * i));
    }
    for i in 0..12 {
        content.push_str(&format!("{} 130 8 {} re f\n", 30 + 20 * i, 20 + 4 * i));
    }
    let mut page = helvetica_page(288.0, 432.0, content);
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(six_lines(&r), "{r:?}");
    let text = p.page_text(0);
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
}

/// Lines of dialogue, their dashes set apart by spaces, as Russian, French or Spanish print
/// them.
const DIALOGUE: [&str; 4] = [
    "— Where are you going? — she asked. — Home, before the rain.",
    "— Wait for me, then. I have an umbrella.",
    "He said nothing – and walked on alone.",
    "— ¿Vienes conmigo a la casa de la playa?",
];

/// Dashes set apart by spaces are read in their place: too flat for words and too wide for
/// specks, they were dropped, and the gap one left in a line split it in two, its end read
/// after the next line.
#[test]
fn spaced_dashes_are_read_in_their_lines() {
    let mut content = String::from("BT /F1 12 Tf 16 190 Td 18 TL\n");
    for l in DIALOGUE {
        // WinAnsiEncoding's em and en dashes, and its ¿.
        let l = l
            .replace('—', "\\227")
            .replace('–', "\\226")
            .replace('¿', "\\277");
        content.push_str(&format!("({l}) '\n"));
    }
    content.push_str("ET");
    let mut page = helvetica_page(432.0, 216.0, content);
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(read.len(), DIALOGUE.len(), "{text}");
    let dash = |w: &&str| ["—", "–"].contains(w);
    let dashes = |l: &str| l.split_whitespace().filter(dash).count();
    for (want, got) in DIALOGUE.iter().zip(&read) {
        assert_eq!(dashes(got), dashes(want), "{got}");
        assert!(recall_of(&[want], got) >= 0.9, "{got}");
    }
}

/// Lines of dialogue, each to open with a heavy dash.
const SAID: [&str; 4] = [
    "Where are you going, sir?",
    "Home, before the rain comes down.",
    "Wait for me, then. I have an umbrella.",
    "You are very kind to me.",
];

/// A heavy dash opening a line, as old books print dialogue's, is read: joined to the word
/// after it, the model read nothing in it, and it was dropped (#348).
#[test]
fn heavy_dashes_opening_lines_are_read() {
    // A bar a quarter of the capitals' height thick and more than one and a half as wide, at
    // the middle of the small letters, as an old Spanish book sets it.
    let mut content = String::new();
    for (i, l) in SAID.iter().enumerate() {
        let base = 190.0 - 18.0 * i as f32;
        content.push_str(&format!("16 {} 14 2.3 re f\n", base + 1.95));
        content.push_str(&format!("BT /F1 12 Tf 34.7 {base} Td ({l}) Tj ET\n"));
    }
    let mut page = helvetica_page(432.0, 216.0, content);
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(read.len(), SAID.len(), "{text}");
    for (want, got) in SAID.iter().zip(&read) {
        assert!(got.starts_with('—'), "{got}");
        assert!(recall_of(&[want], got) >= 0.9, "{got}");
    }
}

/// Lines with words letter-spaced: the text before them, the words, the text after.
const EMPHASIS: [[&str; 3]; 4] = [
    ["", "CHAPTER THREE", ""],
    ["He had never been so ", "happy", " in all his life,"],
    ["and the ", "morning", " came bright over the hills."],
    ["She said it was ", "nothing", " at all to her."],
];

/// Letter-spaced words, as old books set emphasis and running heads, are read as words:
/// the model read spaces among their letters (#348).
#[test]
fn letter_spaced_words_are_read_as_words() {
    // 2.5 points between the letters at 12 points, about a fifth of an em.
    let mut content = String::from("BT /F1 12 Tf 16 190 Td 18 TL\n");
    for [before, spaced, after] in EMPHASIS {
        content.push_str(&format!(
            "T* 0 Tc ({before}) Tj 2.5 Tc ({spaced}) Tj 0 Tc ({after}) Tj\n"
        ));
    }
    content.push_str("ET");
    let mut page = helvetica_page(432.0, 216.0, content);
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(read.len(), EMPHASIS.len(), "{text}");
    for (want, got) in EMPHASIS.iter().zip(&read) {
        assert_eq!(recall_of(&[want[1]], got), 1.0, "{got}");
        assert!(recall_of(&[&want.concat()], got) >= 0.9, "{got}");
    }
}

/// Lines full of ascenders and descenders.
const TOUCHING: [&str; 8] = [
    "The pilgrims kept a quiet journey through the hilly lands of the north.",
    "Kind people helped the ploughmen gather apples, plums and juniper berries.",
    "High in the valley the shepherd kept his flock beside the old pump house.",
    "Bright lights played upon the ledge while the gypsy band played lively jigs.",
    "Polished hulls of sloops glided past the lighthouse by the quayside.",
    "Hopeful pupils thought the play was full of gloomy yet playful delights.",
    "The lady kept a ledger of every apple, pear and quince picked by hand.",
    "Bold knights helped the people gather hay below the hills of Pembroke.",
];

/// Lines set so tight that their letters touch, a descender the ascender below, are read
/// line by line, upright or slanted as Helvetica-Oblique is: they were read as a few lines
/// of words from two, or not at all (#340). A line can be read in pieces side by side, as
/// ocrs chained them, each piece one row: the text has the lines as printed.
#[test]
fn lines_whose_letters_touch_are_read_line_by_line() {
    let ocr = Ocr::bundled().unwrap();
    for slant in [0.0, 0.2126] {
        // TOUCHING, 12 pt on 10.5 pt, on a letter-size page.
        let mut content = String::from("BT /F1 12 Tf\n");
        for (i, l) in TOUCHING.iter().enumerate() {
            let y = 700.0 - 10.5 * i as f32;
            content.push_str(&format!("1 0 {slant} 1 60 {y} Tm ({l}) Tj\n"));
        }
        content.push_str("ET");
        let mut page = helvetica_page(612.0, 792.0, content);
        let mut p = scanned(gray(&mut page, 300.0 / 72.0));
        let r = p.ocr_pages(&[0], &ocr).unwrap();
        let text = p.page_text(0);
        let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(read.len(), TOUCHING.len(), "{slant}: {r:?}\n{text}");
        for (want, got) in TOUCHING.iter().zip(&read) {
            let recall = recall_of(&[want], got);
            assert!(recall >= 0.9, "{slant}: {want}: recall {recall}\n{text}");
        }
        let recall = recall_of(&TOUCHING, &text);
        assert!(recall >= 0.95, "{slant}: recall {recall}\n{text}");
    }
}

/// A committee's minutes.
const MINUTES: [&str; 6] = [
    "The committee met on Tuesday to review the budget for the coming year.",
    "Members raised concerns about rising costs for heating and repairs.",
    "A motion to delay the vote until the March meeting was carried.",
    "The treasurer will circulate a revised estimate before that date.",
    "Questions about the parking survey should go to the secretary.",
    "The meeting closed at nine o'clock with thanks to the volunteers.",
];

/// A printer's line under MINUTES, in small print.
const IMPRINT: &str =
    "Printed by the Riverside Press. Figures are subject to audit and may change without notice.";

/// A line of small print under the text, as a printer's imprint or a footnote, 6 or 7 pt
/// under 12 pt, is read word for word: every size was judged against the text's letters, and
/// the small line's letters were dropped as specks or its words run together (#345).
#[test]
fn small_print_under_the_text_is_read() {
    let ocr = Ocr::bundled().unwrap();
    for pt in [6, 7] {
        // MINUTES in 12 pt on a letter-size page, 16 pt apart, and IMPRINT under them.
        let mut content = String::from("BT /F1 12 Tf\n");
        for (i, l) in MINUTES.iter().enumerate() {
            content.push_str(&format!("1 0 0 1 72 {} Tm ({l}) Tj\n", 700 - 16 * i));
        }
        content.push_str(&format!("/F1 {pt} Tf 1 0 0 1 72 598 Tm ({IMPRINT}) Tj ET"));
        let mut page = helvetica_page(612.0, 792.0, content);
        let mut p = scanned(gray(&mut page, 300.0 / 72.0));
        let r = p.ocr_pages(&[0], &ocr).unwrap();
        let text = p.page_text(0);
        assert!(lines_read(&r, 7), "{pt}: {r:?}\n{text}");
        let recall = recall_of(&MINUTES, &text);
        assert!(recall >= 0.95, "{pt}: recall {recall}\n{text}");
        let imprint = text.lines().find(|l| l.contains("Riverside"));
        let recall = recall_of(&[IMPRINT], imprint.unwrap_or_default());
        assert!(recall >= 0.9, "{pt}: imprint recall {recall}\n{text}");
    }
}

/// A notice in small print under MINUTES, set close.
const NOTICE: [&str; 4] = [
    "This notice is sent to every member of the association with the yearly accounts.",
    "Members who wish to object to any figure must write to the secretary.",
    "Objections received after that date will be held over until the following meeting.",
    "Copies of the full report may be had from the office on any weekday morning.",
];

/// A notice of several lines of small print, set close under the text, with a clause number
/// before one line, is read line by line: the number, its figures as tall as the text's letters,
/// made its line be read as tall as the text's lines, taking in the lines above and below it
/// (#348).
#[test]
fn small_print_set_close_with_a_number_is_read() {
    let ocr = Ocr::bundled().unwrap();
    // MINUTES in 12 pt, 16 pt apart, and NOTICE under them in 6 pt, 7 pt apart, its second line
    // numbered.
    let mut content = String::from("BT /F1 12 Tf\n");
    for (i, l) in MINUTES.iter().enumerate() {
        content.push_str(&format!("1 0 0 1 72 {} Tm ({l}) Tj\n", 700 - 16 * i));
    }
    content.push_str("/F1 6 Tf\n1 0 0 1 72 591 Tm (2027-02) Tj\n");
    for (i, l) in NOTICE.iter().enumerate() {
        let x = if i == 1 { 112 } else { 72 };
        content.push_str(&format!("1 0 0 1 {x} {} Tm ({l}) Tj\n", 598 - 7 * i));
    }
    content.push_str("ET");
    let mut page = helvetica_page(612.0, 792.0, content);
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    assert!(lines_read(&r, 10), "{r:?}\n{text}");
    let recall = recall_of(&MINUTES, &text);
    assert!(recall >= 0.95, "recall {recall}\n{text}");
    for l in NOTICE {
        let recall = (text.lines()).fold(0.0, |r, t| recall_of(&[l], t).max(r));
        assert!(recall >= 0.9, "recall {recall} of {l}\n{text}");
    }
}

/// A notice in small print, a third of its words with no letter taller than an x.
const SHORT_NOTICE: [&str; 3] = [
    "Members are reminded that oars, canoes and covers left near the moorings for a season are removed.",
    "Our rooms are open on weekday mornings; access to the rear gate is by card from the office.",
    "Anyone who wishes to rent a mooring for the summer season can write to the secretary.",
];

/// Small print is read when a quarter of its words or more have no letter taller than an x
/// (are, canoes, season): its words' heights were judged by the shortest quarter, which such
/// words fill, and all of a page's small print was taken for the scraps of a pattern, all of
/// a height. A fax's notice lost 55 words of 195 on that (#348).
#[test]
fn small_print_of_short_words_is_read() {
    let ocr = Ocr::bundled().unwrap();
    // MINUTES in 12 pt, 16 pt apart, and SHORT_NOTICE under them in 6 pt, 8 pt apart.
    let mut content = String::from("BT /F1 12 Tf\n");
    for (i, l) in MINUTES.iter().enumerate() {
        content.push_str(&format!("1 0 0 1 72 {} Tm ({l}) Tj\n", 700 - 16 * i));
    }
    content.push_str("/F1 6 Tf\n");
    for (i, l) in SHORT_NOTICE.iter().enumerate() {
        content.push_str(&format!("1 0 0 1 72 {} Tm ({l}) Tj\n", 598 - 8 * i));
    }
    content.push_str("ET");
    let mut page = helvetica_page(612.0, 792.0, content);
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    assert!(lines_read(&r, 9), "{r:?}\n{text}");
    let recall = recall_of(&MINUTES, &text);
    assert!(recall >= 0.95, "recall {recall}\n{text}");
    let recall = recall_of(&SHORT_NOTICE, &text);
    assert!(recall >= 0.9, "notice recall {recall}\n{text}");
}

/// Lines with dots in a row, at their end and set close between words.
const PAUSES: [&str; 4] = [
    "She stopped at the door and listened for a while...",
    "Nobody answered...not even the old dog by the fire.",
    "He said he would come back before dark, and then...",
    "The road was long...the night was cold and wet.",
];

/// Dots in a row after a word are read with it: specks, too far apart to join up, the dots
/// after the first were left out of a line's end and joined to the word after them, read
/// after a space (#348).
#[test]
fn dots_in_a_row_are_read_with_their_word() {
    let ocr = Ocr::bundled().unwrap();
    let mut content = String::from("BT /F1 12 Tf 16 190 Td 18 TL\n");
    for l in PAUSES {
        content.push_str(&format!("({l}) '\n"));
    }
    content.push_str("ET");
    let page = gray(&mut helvetica_page(432.0, 216.0, content), 300.0 / 72.0);
    let mut p = scanned(page);
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    assert!(lines_read(&r, 4), "{r:?}\n{text}");
    // The model can read three dots this close as two.
    let two = |w: &str| w.replace("...", "..");
    let dotted = (PAUSES.iter()).flat_map(|l| l.split_whitespace().filter(|w| w.contains("...")));
    for w in dotted {
        let read = text.split_whitespace().any(|t| two(t) == two(w));
        assert!(read, "{w}\n{text}");
    }
}

/// Words in `text` that `lines` haven't, ignoring end punctuation and words read in two
/// pieces: marks read as text.
fn junk(lines: &[&str], text: &str) -> Vec<String> {
    let strip = |w: &str| w.trim_matches(|c: char| ".,;:".contains(c)).to_string();
    let want: Vec<String> = (lines.iter())
        .flat_map(|l| l.split_whitespace())
        .map(strip)
        .collect();
    let read: Vec<String> = text.split_whitespace().map(strip).collect();
    let mut junk = Vec::new();
    let mut i = 0;
    while i < read.len() {
        if want.contains(&read[i]) {
            i += 1;
        } else if read
            .get(i + 1)
            .is_some_and(|n| want.contains(&(read[i].clone() + n)))
        {
            i += 2;
        } else {
            junk.push(read[i].clone());
            i += 1;
        }
    }
    junk
}

/// LINES printed over a background, as security printing lays text on cheques and
/// certificates: `background` draws it first, in grey.
fn over_background(background: &str) -> GrayImage {
    let mut content = format!("q {background} Q\nBT /F1 12 Tf 16 190 Td 18 TL\n");
    for l in LINES {
        content.push_str(&format!("({l}) '\n"));
    }
    content.push_str("ET");
    gray(&mut helvetica_page(288.0, 216.0, content), 300.0 / 72.0)
}

/// LINES are read over `background`, and it isn't read as text.
fn read_over(background: &str) {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(over_background(background));
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    assert!(six_lines(&r), "{r:?}: {text}");
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
    let junk = junk(&LINES, &text);
    assert!(junk.len() <= 1, "junk {junk:?}: {text}");
}

/// Crossing grey waves, a guilloche lattice, across a 288 x 216 point page.
fn wave_lattice() -> String {
    let mut waves = String::from("0.55 G 0.5 w\n");
    for sign in [1.0, -1.0] {
        for k in -2..76 {
            for i in 0..=144 {
                let x = i as f32 * 2.0;
                let a = x / 34.0 * std::f32::consts::TAU + k as f32 * 0.6;
                let y = k as f32 * 3.0 + sign * 2.0 * a.sin();
                let op = if i == 0 { "m" } else { "l" };
                waves.push_str(&format!("{x} {y:.2} {op}\n"));
            }
            waves.push_str("S\n");
        }
    }
    waves
}

/// Text printed over crossing grey waves, a guilloche lattice, is read: joined to the
/// letters, the waves made one group the size of the page, dropped with every letter in it
/// (#322).
#[test]
fn text_over_a_wave_lattice_is_read() {
    read_over(&wave_lattice());
}

/// Small print over a wave lattice, as a cheque's terms under its text, is read, and the
/// waves around it aren't read as small print (#345).
#[test]
fn small_print_over_a_wave_lattice_is_read() {
    let ocr = Ocr::bundled().unwrap();
    let terms = format!("BT /F1 6 Tf 16 60 Td ({}) Tj ET", TERMS[1]);
    let mut p = scanned(over_background(&format!("{} {terms}", wave_lattice())));
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    assert!(lines_read(&r, 7), "{r:?}: {text}");
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
    let recall = recall_of(&TERMS[1..2], &text);
    assert!(recall > 0.9, "terms recall {recall}: {text}");
    let junk = junk(&[&LINES[..], &TERMS[1..2]].concat(), &text);
    assert!(junk.len() <= 1, "junk {junk:?}: {text}");
}

/// Text printed over a grey dot screen is read: filling the gaps along rows joined the dots
/// into rules that tied the letters together (#322).
#[test]
fn text_over_a_dot_screen_is_read() {
    let mut dots = String::from("0.5 g\n");
    for j in 0..144 {
        for i in 0..192 {
            dots.push_str(&format!(
                "{} {} 0.5 0.5 re\n",
                i as f32 * 1.5,
                j as f32 * 1.5
            ));
        }
    }
    dots.push('f');
    read_over(&dots);
}

/// Rows of 3-point text in `grey` (0 black, 1 white) repeated across the 288 x 216 point
/// page, as some security forms print it under their text.
fn fine_print(grey: f32) -> String {
    let row = "SECURITY DOCUMENT ORIGINAL ".repeat(7);
    let mut s = format!("{grey} g BT /F1 3 Tf\n");
    for k in 0..51 {
        let x = -((k * 7) % 50) as f32;
        let y = k as f32 * 4.3;
        s.push_str(&format!("1 0 0 1 {x} {y:.1} Tm ({row}) Tj\n"));
    }
    s.push_str("ET");
    s
}

/// Text printed over grey fine print is read: on a sharp page the fine print came out black
/// with the letters, its rows read as lines of their own that cut through the page's (#335).
#[test]
fn text_over_grey_fine_print_is_read() {
    read_over(&fine_print(0.67));
}

/// Lines of grey 5-point print.
const TERMS: [&str; 4] = [
    "Members keep their plots tidy and their paths clear of tools.",
    "Water may be drawn from the tanks only before ten in the morning.",
    "Fees are due by the first of April and are not refunded.",
    "The committee may end the use of a plot left untended for a season.",
];

/// The text of a page drawing `content` read.
fn read_page(content: String) -> (Vec<(usize, OcrResult)>, String) {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(gray(
        &mut helvetica_page(288.0, 216.0, content),
        300.0 / 72.0,
    ));
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let text = p.page_text(0);
    (r, text)
}

/// Whether page 1 alone was read, to `n` lines, and left the way up it was.
fn lines_read(r: &[(usize, OcrResult)], n: usize) -> bool {
    matches!(r, [(0, OcrResult::Added { lines, turned: 0, .. })] if *lines == n)
}

/// Smaller grey print beside the text, as a caption under it, is read with it: only fine
/// print running under the text is left out (#335).
#[test]
fn a_grey_caption_beside_text_is_read() {
    let mut content = String::from("BT /F1 12 Tf 16 190 Td 18 TL\n");
    for l in LINES {
        content.push_str(&format!("({l}) '\n"));
    }
    content.push_str(&format!(
        "ET 0.6 g BT /F1 8 Tf 16 70 Td ({}) Tj ET",
        TERMS[0]
    ));
    let (r, text) = read_page(content);
    assert!(lines_read(&r, 7), "{r:?}: {text}");
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
    let caption = recall_of(&TERMS[..1], &text);
    assert!(caption > 0.9, "caption {caption}: {text}");
}

/// Grey small print under a black heading, as a form's terms, is read with it (#335).
#[test]
fn grey_terms_under_a_heading_are_read() {
    let mut content = String::from("BT /F1 12 Tf 16 180 Td (Terms of use) Tj ET\n");
    content.push_str("0.6 g BT /F1 5 Tf 16 160 Td 8 TL\n");
    for l in TERMS {
        content.push_str(&format!("({l}) '\n"));
    }
    content.push_str("ET");
    let (r, text) = read_page(content);
    assert!(lines_read(&r, 5), "{r:?}: {text}");
    assert!(text.contains("Terms of use"), "{text}");
    let terms = recall_of(&TERMS, &text);
    assert!(terms > 0.9, "terms {terms}: {text}");
}

/// A page printed all in grey is read.
#[test]
fn a_page_all_in_grey_is_read() {
    let mut content = String::from("0.6 g BT /F1 12 Tf 16 190 Td 18 TL\n");
    for l in LINES {
        content.push_str(&format!("({l}) '\n"));
    }
    content.push_str("ET");
    let (r, text) = read_page(content);
    assert!(six_lines(&r), "{r:?}: {text}");
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
}

/// Read again, a page's recognised text is replaced: a line corrected wrongly reads as the
/// page shows it once more (#224).
#[test]
fn pages_read_again_have_their_recognised_text_replaced() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    let before = gray(&mut p, 1.0);
    let line = hidden_lines(&p)
        .into_iter()
        .find(|o| o.text.as_deref().unwrap_or("").contains("Tuesday"))
        .expect("no line with Tuesday");
    let edit = TextEdit {
        text: "The committee met on Wednesday morning.".into(),
        font: None,
        size: None,
        color: None,
        parts: Vec::new(),
    };
    p.edit_text(0, line.id, &edit).unwrap();
    let r = p.ocr_pages_again(&[0], &ocr).unwrap();
    assert!(six_lines(&r), "{r:?}");
    let text = p.page_text(0);
    assert!(text.contains("Tuesday"), "{text}");
    assert!(!text.contains("Wednesday"), "{text}");
    assert_eq!(hidden_lines(&p).len(), 6);
    assert_eq!(before.as_raw(), gray(&mut p, 1.0).as_raw());
}

/// A page read again that gives nothing keeps the text it had: another app's, here.
#[test]
fn pages_read_again_to_no_avail_keep_their_text() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = blank_scan();
    draw(&mut p, "BT 3 Tr /LF1 12 Tf 20 100 Td (Hello there) Tj ET");
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(skipped(&r, "already has recognised text"), "{r:?}");
    let r = p.ocr_pages_again(&[0], &ocr).unwrap();
    assert!(skipped(&r, "no text found"), "{r:?}");
    assert_eq!(p.page_text(0).trim(), "Hello there");
}

/// Removing a page's recognised text leaves the page as it looks, with its own text, and
/// without the fonts only the recognised text used, and the saved file holds none of the
/// words read. The page can then be recognised again (#224).
#[test]
fn recognised_text_can_be_removed() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    draw(&mut p, STAMP);
    p.ocr_pages(&[0], &ocr).unwrap();
    let before = gray(&mut p, 1.0);
    let text = p.page_text(0);
    let words = long_words(&text);
    assert!(words.len() >= 8, "{words:?}");
    Saved::of(&mut p).assert_kept(&words);
    let r = p.remove_recognised_text(&[0]).unwrap();
    assert_eq!(r, [(0, OcrResult::Removed { lines: 6 })]);
    assert_eq!(p.page_text(0).trim(), "LIM-000123");
    assert_eq!(before.as_raw(), gray(&mut p, 1.0).as_raw());
    assert_eq!(names(&p, "Font"), ["LF1"]);
    let saved = Saved::of(&mut p);
    saved.assert_gone(&words);
    saved.assert_kept(&["LIM-000123"]);
    assert_eq!(saved.unreachable(), []);
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(six_lines(&r), "{r:?}");
}

/// Other apps' recognised text is removed too: invisible text in the page's content (as
/// Tesseract and Acrobat write it) and a form drawing only that (as ocrmypdf adds it). The
/// form goes from the page's resources. Invisible text that clips is kept: without it, what
/// it clips would show.
#[test]
fn other_apps_recognised_text_is_removed() {
    let mut p = blank_scan();
    let layer = form(
        &mut p,
        "BT 3 Tr /LF1 12 Tf 20 60 Td (Grafted words) Tj ET",
        Dictionary::new(),
    );
    set_resource(&mut p, "XObject", "OCR1", layer);
    draw(
        &mut p,
        "BT 3 Tr /LF1 12 Tf 20 100 Td (Invisible words) Tj ET q /OCR1 Do Q \
         BT 7 Tr /LF1 12 Tf 20 20 Td (Clip) Tj ET",
    );
    let r = p.remove_recognised_text(&[0]).unwrap();
    assert_eq!(r, [(0, OcrResult::Removed { lines: 2 })]);
    assert_eq!(p.page_text(0).trim(), "Clip");
    assert_eq!(names(&p, "XObject").len(), 1, "{:?}", names(&p, "XObject"));
    assert!(!names(&p, "XObject").contains(&"OCR1".into()));
    assert_eq!(names(&p, "Font"), ["LF1"]);
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Grafted", "Invisible"]);
    saved.assert_kept(&["Clip"]);
    let r = p.remove_recognised_text(&[0]).unwrap();
    assert!(skipped(&r, "no recognised text"), "{r:?}");
}

/// Poppler reads only the page's own text once the recognised text is removed.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr::cross_check`.
#[test]
#[ignore]
fn cross_check_removed_text_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    draw(&mut p, STAMP);
    p.ocr_pages(&[0], &ocr).unwrap();
    p.remove_recognised_text(&[0]).unwrap();
    let poppler = tools::pdftotext(&p.to_bytes().unwrap());
    let words: Vec<&str> = poppler.split_whitespace().collect();
    assert_eq!(words, ["LIM-000123"], "{poppler}");
}

/// Paper `size` points large with no margins, `pages` a sheet: one page as large prints as
/// it is.
fn paper(size: (f32, f32), pages: u8) -> PageSetup {
    PageSetup {
        paper: Paper {
            id: "page".into(),
            label: "page".into(),
            size,
            margins: Some([0.0; 4]),
        },
        orientation: Orientation::Automatic,
        scale: Scale::ShrinkOversized,
        per_sheet: PerSheet {
            pages,
            ..PerSheet::default()
        },
        booklet: None,
    }
}

/// `p`'s first page printed as it is, as an app arranging pages puts it: the sheet draws the
/// page, its scan and its recognised text, as a form.
fn printed(p: &Pdf) -> Pdf {
    p.print_sheets(&[0], &paper((288.0, 216.0), 1)).unwrap()
}

/// The words of six letters or more in `text`: what recognised text holds, to look for in a
/// saved file.
fn long_words(text: &str) -> Vec<&str> {
    (text.split_whitespace())
        .filter(|w| w.len() >= 6 && w.chars().all(char::is_alphabetic))
        .collect()
}

/// Recognised text inside a form that draws more, such as a whole page put in a form by an
/// app arranging pages, is removed (#327): the page draws a copy of the form without it. The
/// page looks as it did, and the saved file holds none of the words read, the form itself
/// gone with nothing else drawing it.
#[test]
fn recognised_text_in_a_form_drawing_more_is_removed() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    let mut p = printed(&p);
    let before = gray(&mut p, 1.0);
    let text = p.page_text(0);
    let words = long_words(&text);
    assert!(words.len() >= 8, "{words:?}");
    let r = p.remove_recognised_text(&[0]).unwrap();
    assert_eq!(r, [(0, OcrResult::Removed { lines: 6 })]);
    assert_eq!(p.page_text(0).trim(), "");
    assert_eq!(before.as_raw(), gray(&mut p, 1.0).as_raw());
    let saved = Saved::of(&mut p);
    saved.assert_gone(&words);
    assert_eq!(saved.unreachable(), []);
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(six_lines(&r), "{r:?}");
}

/// Poppler reads no words on a printed page once its recognised text is removed.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr::cross_check`.
#[test]
#[ignore]
fn cross_check_text_removed_from_a_form_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    let mut p = printed(&p);
    p.remove_recognised_text(&[0]).unwrap();
    let poppler = tools::pdftotext(&p.to_bytes().unwrap());
    assert_eq!(poppler.trim(), "", "{poppler}");
}

/// Read again, recognised text inside a form that draws more is replaced, not doubled: a
/// line corrected wrongly reads as the scan shows it once more (#327).
#[test]
fn recognised_text_in_a_form_drawing_more_is_read_again() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = printed(&misread_tuesday(&ocr));
    let before = gray(&mut p, 1.0);
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(skipped(&r, "already has recognised text"), "{r:?}");
    let r = p.ocr_pages_again(&[0], &ocr).unwrap();
    assert!(six_lines(&r), "{r:?}");
    let text = p.page_text(0);
    assert!(
        text.contains("Tuesday") && !text.contains("Wednesday"),
        "{text}"
    );
    let committee = p.find_text_boxes(0, "committee").unwrap();
    assert_eq!(committee.len(), 1, "{text}");
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
    assert_eq!(before.as_raw(), gray(&mut p, 1.0).as_raw());
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Wednesday"]);
    assert_eq!(saved.unreachable(), []);
}

/// Pages printed two to a sheet, each drawn as a form of its own, lose the recognised text
/// of both.
#[test]
fn pages_printed_two_to_a_sheet_lose_their_recognised_text() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scans(vec![text_image(), text_image()]);
    p.ocr_pages(&[0, 1], &ocr).unwrap();
    let mut p = p.print_sheets(&[0, 1], &paper((576.0, 216.0), 2)).unwrap();
    assert_eq!(p.page_count(), 1);
    let before = gray(&mut p, 1.0);
    let text = p.page_text(0);
    let words = long_words(&text);
    assert!(words.len() >= 16, "{words:?}");
    let r = p.remove_recognised_text(&[0]).unwrap();
    assert_eq!(r, [(0, OcrResult::Removed { lines: 12 })]);
    assert_eq!(p.page_text(0).trim(), "");
    assert_eq!(before.as_raw(), gray(&mut p, 1.0).as_raw());
    let saved = Saved::of(&mut p);
    saved.assert_gone(&words);
    assert_eq!(saved.unreachable(), []);
}

/// Page `i`'s name for picture or form `name`.
fn drawn(p: &Pdf, i: usize, name: &str) -> Option<ObjectId> {
    let page = p.doc.get_dictionary(p.page_ids()[i]).ok()?;
    let res = page.get_deref(b"Resources", &p.doc).ok()?.as_dict().ok()?;
    let xobjects = res.get_deref(b"XObject", &p.doc).ok()?.as_dict().ok()?;
    xobjects.get(name.as_bytes()).ok()?.as_reference().ok()
}

/// A form drawing page 1, [`text_image`]'s scan, and recognised text of its own: "Hidden
/// words".
fn scan_and_words(p: &mut Pdf) -> ObjectId {
    let page = p.page_ids()[0];
    let content = String::from_utf8(p.doc.get_page_content(page)).unwrap();
    let content = format!("{content}\nBT 3 Tr /LF1 12 Tf 20 100 Td (Hidden words) Tj ET");
    let xobjects = resources(p, "XObject");
    form(p, &content, xobjects)
}

/// `content` as page `i`'s, drawing `forms` by their names.
fn draw_forms(p: &mut Pdf, i: usize, content: &str, forms: &[(&str, ObjectId)]) {
    let page = p.page_ids()[i];
    let content = Stream::new(Dictionary::new(), content.as_bytes().to_vec());
    let content = p.doc.add_object(content);
    let mut xobjects = Dictionary::new();
    for &(name, id) in forms {
        xobjects.set(name, id);
    }
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", content);
    d.set("Resources", dictionary! { "XObject" => xobjects });
}

/// A form is copied only for the page its recognised text is taken off: drawn twice there,
/// both draw the copy, and another page drawing it keeps it as it was, text and all.
#[test]
fn a_form_drawn_elsewhere_too_keeps_its_recognised_text_there() {
    let mut p = scanned(text_image());
    let whole = scan_and_words(&mut p);
    let (w, h) = p.page_size(0).unwrap();
    p.insert_blank(1, w, h).unwrap();
    let twice = "q /Page1 Do Q q 0.5 0 0 0.5 0 0 cm /Page1 Do Q";
    draw_forms(&mut p, 0, twice, &[("Page1", whole)]);
    draw_forms(&mut p, 1, "q /Page1 Do Q", &[("Page1", whole)]);
    let original = p.doc.get_object(whole).unwrap().clone();
    let before = gray(&mut p, 1.0);
    let r = p.remove_recognised_text(&[0]).unwrap();
    assert_eq!(r, [(0, OcrResult::Removed { lines: 2 })]);
    assert_eq!(p.page_text(0).trim(), "");
    assert_eq!(p.page_text(1).trim(), "Hidden words");
    assert_eq!(before.as_raw(), gray(&mut p, 1.0).as_raw());
    assert_eq!(drawn(&p, 1, "Page1"), Some(whole));
    assert_eq!(p.doc.get_object(whole).unwrap(), &original);
    let saved = Saved::of(&mut p);
    saved.assert_kept(&["Hidden"]);
    assert_eq!(saved.unreachable(), []);
    let r = p.remove_recognised_text(&[1]).unwrap();
    assert_eq!(r, [(1, OcrResult::Removed { lines: 1 })]);
    assert_eq!(p.page_text(1).trim(), "");
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Hidden"]);
    assert_eq!(saved.unreachable(), []);
}

/// Form `id`'s resources.
fn form_res(p: &Pdf, id: ObjectId) -> &Dictionary {
    let s = p.doc.get_object(id).and_then(Object::as_stream).unwrap();
    let res = s.dict.get_deref(b"Resources", &p.doc);
    res.and_then(Object::as_dict).unwrap()
}

/// The names in form `id`'s resources of category `cat` (`Font`, `XObject`).
fn form_names(p: &Pdf, id: ObjectId, cat: &str) -> Vec<String> {
    let res = form_res(p, id);
    let d = (res.get_deref(cat.as_bytes(), &p.doc).ok()).and_then(|o| o.as_dict().ok());
    (d.into_iter().flat_map(|d| d.iter()))
        .map(|(k, _)| String::from_utf8_lossy(k).into_owned())
        .collect()
}

/// A blue square, drawn in a form beside its recognised text.
const SQUARE: &str = "0 0 1 rg 10 10 20 20 re f";

/// Recognised text is taken out of forms inside forms too: a form drawing nothing else isn't
/// drawn, and one drawing more is drawn as a copy, by the copy of the form drawing it. Each
/// copy keeps only the fonts and forms it still uses.
#[test]
fn recognised_text_in_forms_inside_forms_is_removed() {
    let mut p = scanned(text_image());
    let only = "BT 3 Tr /LF1 12 Tf 20 40 Td (Nested words) Tj ET";
    let only = form(&mut p, only, Dictionary::new());
    let more = format!("{SQUARE} BT 3 Tr /LF1 12 Tf 20 60 Td (Inner words) Tj ET");
    let more = form(&mut p, &more, Dictionary::new());
    let outer = "BT /LF1 12 Tf 20 120 Td (Visible words) Tj ET \
                 BT 3 Tr /LF2 12 Tf 20 100 Td (Hidden words) Tj ET q /Only Do Q q /More Do Q";
    let forms = dictionary! { "Only" => only, "More" => more };
    let outer = form(&mut p, outer, forms);
    let hidden = helvetica(&mut p);
    let s = p.doc.get_object_mut(outer).and_then(Object::as_stream_mut);
    let res = (s.unwrap().dict.get_mut(b"Resources").unwrap()).as_dict_mut();
    let res = res.unwrap();
    (res.get_mut(b"Font").unwrap().as_dict_mut().unwrap()).set("LF2", hidden);
    set_resource(&mut p, "XObject", "Outer", outer);
    draw(&mut p, "q /Outer Do Q");
    let before = gray(&mut p, 1.0);
    let r = p.remove_recognised_text(&[0]).unwrap();
    assert_eq!(r, [(0, OcrResult::Removed { lines: 3 })]);
    assert_eq!(p.page_text(0).trim(), "Visible words");
    assert_eq!(before.as_raw(), gray(&mut p, 1.0).as_raw());
    assert!(!names(&p, "XObject").contains(&"Outer".into()));
    let copy = (resources(&p, "XObject").iter())
        .filter_map(|(_, o)| o.as_reference().ok())
        .find(|&id| {
            let s = p.doc.get_object(id).and_then(Object::as_stream);
            s.unwrap().dict.has(b"Resources")
        })
        .expect("no copy of the outer form");
    assert_eq!(form_names(&p, copy, "Font"), ["LF1"]);
    let inner = form_names(&p, copy, "XObject");
    let renamed = matches!(&inner[..], [n] if n != "Only" && n != "More");
    assert!(renamed, "{inner:?}");
    let inner = drawn_by(&p, copy, &inner[0]);
    assert_eq!(form_names(&p, inner, "Font"), Vec::<String>::new());
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Hidden", "Nested", "Inner"]);
    saved.assert_kept(&["Visible"]);
    assert_eq!(saved.unreachable(), []);
}

/// Form `id`'s name for picture or form `name`.
fn drawn_by(p: &Pdf, id: ObjectId, name: &str) -> ObjectId {
    let xobjects = (form_res(p, id).get_deref(b"XObject", &p.doc)).and_then(Object::as_dict);
    let id = xobjects.unwrap().get(name.as_bytes());
    id.and_then(Object::as_reference).unwrap()
}

/// A form with no resources of its own, which draws with its page's, keeps drawing with them
/// copied without its recognised text.
#[test]
fn a_form_using_its_pages_resources_still_does_when_copied() {
    let mut p = scanned(text_image());
    let content = format!("{SQUARE} BT 3 Tr /LF1 12 Tf 20 80 Td (Borrowed words) Tj ET");
    let dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 1000.into(), 1000.into()],
    };
    let borrowing = p.doc.add_object(Stream::new(dict, content.into_bytes()));
    set_resource(&mut p, "XObject", "Borrowing", borrowing);
    draw(&mut p, "q /Borrowing Do Q");
    let before = gray(&mut p, 1.0);
    let r = p.remove_recognised_text(&[0]).unwrap();
    assert_eq!(r, [(0, OcrResult::Removed { lines: 1 })]);
    assert_eq!(p.page_text(0).trim(), "");
    assert_eq!(before.as_raw(), gray(&mut p, 1.0).as_raw());
    let copies: Vec<ObjectId> = (resources(&p, "XObject").iter())
        .filter_map(|(_, o)| o.as_reference().ok())
        .filter(|&id| id != borrowing && p.doc.get_object(id).unwrap().as_stream().is_ok())
        .filter(|&id| {
            let s = p.doc.get_object(id).unwrap().as_stream().unwrap();
            s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Form")
        })
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    let copy = p.doc.get_object(copies[0]).unwrap().as_stream().unwrap();
    assert!(!copy.dict.has(b"Resources"));
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Borrowed"]);
    assert_eq!(saved.unreachable(), []);
}

#[test]
fn blank_page_has_no_text() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(GrayImage::from_pixel(600, 600, Luma([255])));
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let none = matches!(&r[0].1, OcrResult::Skipped(w) if w.contains("no text"));
    assert!(none, "{r:?}");
}

#[test]
fn search_boxes_cover_recognised_words() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    // Line 3, "The committee met on Tuesday morning.", has its baseline at 136 pt from
    // the bottom of a 216 pt page: 80 pt from the top. "committee" starts after "The ",
    // about 38 pt from the left.
    let b = p.find_text_boxes(0, "COMMITTEE").unwrap();
    assert_eq!(b.len(), 1, "{b:?}");
    let b = b[0];
    assert!((b[0] - 38.0).abs() < 6.0, "{b:?}");
    assert!(b[1] > 64.0 && b[1] < 76.0, "{b:?}");
    assert!(b[3] > 78.0 && b[3] < 88.0, "{b:?}");
    assert!(p.find_text_boxes(0, "zebra").unwrap().is_empty());
}

#[test]
fn recognised_words_can_be_selected() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    let words = p.page_words(0).unwrap();
    let want: usize = LINES.iter().map(|l| l.split_whitespace().count()).sum();
    let found = words.len();
    assert!(found * 10 >= want * 9, "{found} of {want} words");
    let text = limarepdf_core::words_text(&words);
    assert_eq!(text.lines().count(), 6, "{text}");
    assert!(recall(&text) > 0.9, "{text}");
    // The first word starts the first line: x = 16 pt, about 32..46 pt from the top.
    let first = &words[0];
    assert!((first.bbox[0] - 16.0).abs() < 4.0, "{first:?}");
    assert!(first.bbox[1] > 26.0 && first.bbox[3] < 52.0, "{first:?}");
}

/// A tick box drawn beside a word, before it or after it, isn't the word's, though the model
/// reads nothing in it: the word's box holds its letters, so it is highlighted on them and
/// the box stays a form's to find (#234).
#[test]
fn a_box_beside_a_word_is_left_out_of_its_box() {
    let ocr = Ocr::bundled().unwrap();
    // 10 pt squares, one 4 pt before "Salary" (x 34 to 62) and one 4 pt after "Married" (x 150
    // to 184), and one between "Lump" and "sum" and the word before them.
    let content = "0.5 w 20 60 10 10 re S 70 60 10 10 re S 188 60 10 10 re S \
                   BT /F1 10 Tf 34 61 Td (Salary) Tj 50 0 Td (Lump sum) Tj 66 0 Td (Married) Tj \
                   ET"
    .to_string();
    let mut page = helvetica_page(288.0, 108.0, content);
    let mut p = scanned(gray(&mut page, 300.0 / 72.0));
    p.ocr_pages(&[0], &ocr).unwrap();
    let words = p.page_words(0).unwrap();
    let word = |t: &str| {
        let w = words.iter().find(|w| w.text == t);
        w.unwrap_or_else(|| panic!("no {t} in {words:?}")).bbox
    };
    // The first word, the middle one and the last, each beside a box.
    let first = word("Salary");
    assert!(first[0] > 32.0 && first[2] < 66.0, "the first at {first:?}");
    let middle = word("Lump");
    assert!(middle[0] > 82.0, "the middle at {middle:?}");
    let last = word("Married");
    assert!(last[2] < 187.0, "the last at {last:?}");
}

#[test]
fn correcting_recognised_text_keeps_it_invisible_and_in_place() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    p.ocr_pages(&[0], &ocr).unwrap();
    let before = gray(&mut p, 1.0);
    let line = hidden_lines(&p)
        .into_iter()
        .find(|o| o.text.as_deref().unwrap_or("").contains("Tuesday"))
        .expect("no line with Tuesday");
    // Non-ASCII text would take the "append new visible text" path for normal text; Ł
    // is beyond Western European.
    let edit = TextEdit {
        text: "The committee met on Wednesday morning, café, Łódź.".into(),
        font: None,
        size: None,
        color: None,
        parts: Vec::new(),
    };
    p.edit_text(0, line.id, &edit).unwrap();
    let after = gray(&mut p, 1.0);
    assert_eq!(before.as_raw(), after.as_raw(), "text became visible");
    assert!(p.page_text(0).contains("Wednesday"));
    assert!(p.page_text(0).contains("café, Łódź."));
    let lines = hidden_lines(&p);
    assert_eq!(lines.len(), 6);
    let w = p.find_text_boxes(0, "wednesday").unwrap();
    assert_eq!(w.len(), 1);
    // Still on the same line, and within the line's original extent.
    let (old, new) = (line.bbox, w[0]);
    let ends_inside = new[0] >= old[0] - 1.0 && new[2] <= old[2] + 1.0;
    assert!(ends_inside, "{old:?} {new:?}");
    let same_row = (new[1] + new[3] - old[1] - old[3]).abs() < 6.0;
    assert!(same_row, "{old:?} {new:?}");
}

/// Where [`page_with_a_picture`] shows LINES' picture: displayed-page points, y down.
const PICTURE_AT: [f32; 4] = [72.0, 144.0, 360.0, 360.0];

/// A letter-size page of a line of its own text and, under it, LINES' picture (4 x 3 inches,
/// at 300 dpi) at PICTURE_AT: a picture of text in an ordinary document.
fn page_with_a_picture() -> Pdf {
    let own = "BT /F1 14 Tf 72 720 Td (Quarterly report for the harbour board) Tj ET";
    let mut p = helvetica_page(612.0, 792.0, own.into());
    let mut png = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(text_image())
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    p.add_image(0, PICTURE_AT, &png.into_inner()).unwrap();
    p
}

/// A picture of text in an ordinary page, which isn't read with the whole page, is read in a
/// box drawn over it (#226): its lines are added as a page's are, in one undo step, and the
/// page's own text stays as it was.
#[test]
fn an_area_over_a_picture_of_text_is_read() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = page_with_a_picture();
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    assert!(skipped(&r, "already has text"), "{r:?}");
    let look = gray(&mut p, 1.0);
    let before = p.before();
    let r = p.ocr_areas(&[(0, PICTURE_AT)], &ocr).unwrap();
    assert!(six_lines(&r), "{r:?}");
    let text = p.page_text(0);
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
    assert!(text.starts_with("Quarterly report"), "{text}");
    assert_eq!(p.find_text_boxes(0, "harbour").unwrap().len(), 1, "{text}");
    // As in search_boxes_cover_recognised_words, the picture's top left at (72, 144).
    let b = p.find_text_boxes(0, "COMMITTEE").unwrap();
    assert_eq!(b.len(), 1, "{b:?}");
    let b = b[0];
    assert!((b[0] - 110.0).abs() < 6.0, "{b:?}");
    assert!(b[1] > 208.0 && b[1] < 220.0, "{b:?}");
    assert!(b[3] > 222.0 && b[3] < 232.0, "{b:?}");
    assert_eq!(look.as_raw(), gray(&mut p, 1.0).as_raw());
    let reopened = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert!(recall(&reopened.page_text(0)) > 0.9);
    p.restore(before.undo(&p));
    let own = "Quarterly report for the harbour board";
    assert_eq!(p.page_text(0).trim(), own);
}

/// A box over the page's own text adds nothing: the words are there already.
#[test]
fn an_area_over_the_pages_own_text_adds_nothing() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = page_with_a_picture();
    let r = p
        .ocr_areas(&[(0, [60.0, 50.0, 400.0, 100.0])], &ocr)
        .unwrap();
    assert!(skipped(&r, "no text found besides the page's own"), "{r:?}");
    let own = "Quarterly report for the harbour board";
    assert_eq!(p.page_text(0).trim(), own);
}

/// LINES' third and fourth lines on [`text_image`]'s page, and the left of them: their
/// baselines are 80 and 98 pt from the top.
const LINES_3_4: [f32; 4] = [8.0, 68.0, 280.0, 104.0];
const LEFT_OF_3_4: [f32; 4] = [8.0, 68.0, 100.0, 104.0];

/// [`text_image`] scanned and recognised, its third line corrected wrongly: Tuesday to
/// Wednesday.
fn misread_tuesday(ocr: &Ocr) -> Pdf {
    let mut p = scanned(text_image());
    p.ocr_pages(&[0], ocr).unwrap();
    let line = hidden_lines(&p)
        .into_iter()
        .find(|o| o.text.as_deref().unwrap_or("").contains("Tuesday"))
        .expect("no line with Tuesday");
    let edit = TextEdit {
        text: "The committee met on Wednesday morning.".into(),
        font: None,
        size: None,
        color: None,
        parts: Vec::new(),
    };
    p.edit_text(0, line.id, &edit).unwrap();
    p
}

/// Read in a box, a page's recognised lines wholly inside it are replaced; lines crossing its
/// edge are kept, and what is read on them isn't added again (#226, the user's B). The
/// saved file holds the replaced line no more.
#[test]
fn an_area_replaces_the_recognised_lines_inside_it() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = misread_tuesday(&ocr);
    let look = gray(&mut p, 1.0);
    let r = p.ocr_areas(&[(0, LEFT_OF_3_4)], &ocr).unwrap();
    assert!(skipped(&r, "no text found besides the page's own"), "{r:?}");
    assert!(p.page_text(0).contains("Wednesday"));
    let r = p.ocr_areas(&[(0, LINES_3_4)], &ocr).unwrap();
    let two = matches!(r[..], [(0, OcrResult::Added { lines: 2, .. })]);
    assert!(two, "{r:?}");
    let text = p.page_text(0);
    assert!(
        text.contains("Tuesday") && !text.contains("Wednesday"),
        "{text}"
    );
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
    assert_eq!(hidden_lines(&p).len(), 6);
    assert_eq!(look.as_raw(), gray(&mut p, 1.0).as_raw());
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Wednesday"]);
    saved.assert_kept(&["Tuesday", "committee"]);
    assert_eq!(saved.unreachable(), []);
}

/// Poppler reads a line replaced in a box as LimarePDF does.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr::cross_check`.
#[test]
#[ignore]
fn cross_check_area_text_with_poppler() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = misread_tuesday(&ocr);
    p.ocr_areas(&[(0, LINES_3_4)], &ocr).unwrap();
    let ours: Vec<String> = p.page_text(0).split_whitespace().map(Into::into).collect();
    let poppler = tools::pdftotext(&p.to_bytes().unwrap());
    let theirs: Vec<&str> = poppler.split_whitespace().collect();
    assert_eq!(theirs, ours, "{poppler}");
    assert!(
        poppler.contains("Tuesday") && !poppler.contains("Wednesday"),
        "{poppler}"
    );
}

/// Read in a box, recognised lines inside a form that draws more are replaced as a page's
/// are (#327): the page draws a copy of the form holding the rest of its lines.
#[test]
fn an_area_replaces_the_recognised_lines_inside_a_form() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = printed(&misread_tuesday(&ocr));
    let look = gray(&mut p, 1.0);
    let r = p.ocr_areas(&[(0, LINES_3_4)], &ocr).unwrap();
    let two = matches!(r[..], [(0, OcrResult::Added { lines: 2, .. })]);
    assert!(two, "{r:?}");
    let text = p.page_text(0);
    assert!(
        text.contains("Tuesday") && !text.contains("Wednesday"),
        "{text}"
    );
    let once = |w: &str| p.find_text_boxes(0, w).unwrap().len() == 1;
    assert!(once("committee") && once("Contact"), "{text}");
    assert!(recall(&text) > 0.9, "recall {}: {text}", recall(&text));
    assert_eq!(look.as_raw(), gray(&mut p, 1.0).as_raw());
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Wednesday"]);
    saved.assert_kept(&["Tuesday", "committee"]);
    assert_eq!(saved.unreachable(), []);
}

/// A form drawn twice side by side, read in a box over one drawing, has its lines replaced
/// there alone: that drawing draws a copy, and the other the form as it was.
#[test]
fn an_area_over_one_drawing_of_a_form_replaces_its_lines_there() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = printed(&misread_tuesday(&ocr));
    let whole = (resources(&p, "XObject").iter())
        .find_map(|(_, o)| o.as_reference().ok())
        .expect("the sheet draws no form");
    let twice = "q /Page Do Q q 1 0 0 1 288 0 cm /Page Do Q";
    draw_forms(&mut p, 0, twice, &[("Page", whole)]);
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    for b in ["MediaBox", "CropBox"] {
        d.set(b, vec![0.into(), 0.into(), 576.into(), 216.into()]);
    }
    let original = p.doc.get_object(whole).unwrap().clone();
    let look = gray(&mut p, 1.0);
    let r = p.ocr_areas(&[(0, LINES_3_4)], &ocr).unwrap();
    let two = matches!(r[..], [(0, OcrResult::Added { lines: 2, .. })]);
    assert!(two, "{r:?}");
    let text = p.page_text(0);
    let at = |w: &str| p.find_text_boxes(0, w).unwrap();
    let left = matches!(at("Tuesday")[..], [b] if b[2] < 288.0);
    let right = matches!(at("Wednesday")[..], [b] if b[0] > 288.0);
    assert!(left && right, "{text}");
    assert_eq!(at("committee").len(), 2, "{text}");
    assert_eq!(look.as_raw(), gray(&mut p, 1.0).as_raw());
    assert_eq!(drawn(&p, 0, "Page"), Some(whole));
    assert_eq!(p.doc.get_object(whole).unwrap(), &original);
    let saved = Saved::of(&mut p);
    saved.assert_kept(&["Tuesday", "Wednesday"]);
    assert_eq!(saved.unreachable(), []);
}

/// Boxes on one page that overlap read the lines they share once, and read again, a box
/// replaces what they read.
#[test]
fn overlapping_areas_read_their_lines_once() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    let top = [8.0, 30.0, 280.0, 104.0];
    let bottom = [8.0, 68.0, 280.0, 140.0];
    let r = p.ocr_areas(&[(0, top), (0, bottom)], &ocr).unwrap();
    let read = matches!(
        r[..],
        [
            (0, OcrResult::Added { lines: 4, .. }),
            (0, OcrResult::Added { lines: 2, .. })
        ]
    );
    assert!(read, "{r:?}");
    let once = |p: &Pdf, w: &str| p.find_text_boxes(0, w).unwrap().len() == 1;
    assert!(
        once(&p, "committee") && once(&p, "Contact"),
        "{}",
        p.page_text(0)
    );
    assert_eq!(hidden_lines(&p).len(), 6);
    assert!(recall(&p.page_text(0)) > 0.9, "{}", p.page_text(0));
    let r = p.ocr_areas(&[(0, bottom)], &ocr).unwrap();
    let four = matches!(r[..], [(0, OcrResult::Added { lines: 4, .. })]);
    assert!(four, "{r:?}");
    assert!(
        once(&p, "committee") && once(&p, "Contact"),
        "{}",
        p.page_text(0)
    );
    assert_eq!(hidden_lines(&p).len(), 6);
}

/// A box is read on the page as shown: here a scan stored sideways and shown upright.
#[test]
fn an_area_on_a_rotated_page_is_read_as_shown() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(image::imageops::rotate270(&text_image()));
    let page = p.page_ids()[0];
    p.doc.get_dictionary_mut(page).unwrap().set("Rotate", 90);
    let r = p.ocr_areas(&[(0, LINES_3_4)], &ocr).unwrap();
    let two = matches!(r[..], [(0, OcrResult::Added { lines: 2, .. })]);
    assert!(two, "{r:?}");
    let b = p.find_text_boxes(0, "COMMITTEE").unwrap();
    assert_eq!(b.len(), 1, "{b:?}");
    let b = b[0];
    assert!((b[0] - 38.0).abs() < 6.0, "{b:?}");
    assert!(b[1] > 64.0 && b[1] < 76.0, "{b:?}");
    assert!(b[3] > 78.0 && b[3] < 88.0, "{b:?}");
    assert_eq!(rotation(&p), 90);
}

/// Text lying on its side or upside down in a box isn't read: a box can't be turned upright
/// without its page. The page is left as it was, and the reason says how to read it.
#[test]
fn turned_text_in_an_area_is_left() {
    let ocr = Ocr::bundled().unwrap();
    let img = text_image();
    let turned = [
        (image::imageops::rotate90(&img), "on its side"),
        (image::imageops::rotate180(&img), "upside down"),
    ];
    for (scan, way) in turned {
        let mut p = scanned(scan);
        let (w, h) = p.page_size(0).unwrap();
        let r = p.ocr_areas(&[(0, [0.0, 0.0, w, h])], &ocr).unwrap();
        assert!(
            skipped(&r, way) && skipped(&r, "turn the page"),
            "{way}: {r:?}"
        );
        assert_eq!(rotation(&p), 0, "{way}");
        assert_eq!(p.page_text(0).trim(), "", "{way}");
    }
}

/// A box off the page reads nothing; a page that isn't there is an error.
#[test]
fn areas_off_the_page_read_nothing() {
    let ocr = Ocr::bundled().unwrap();
    let mut p = scanned(text_image());
    let r = p
        .ocr_areas(&[(0, [300.0, 0.0, 400.0, 50.0])], &ocr)
        .unwrap();
    assert!(skipped(&r, "outside the page"), "{r:?}");
    assert!(p.ocr_areas(&[(1, [0.0, 0.0, 10.0, 10.0])], &ocr).is_err());
    assert_eq!(p.page_text(0).trim(), "");
}

/// A picture of lines in tests/data/ocr/ and its lines (its README.md): Chinese, Japanese,
/// Korean and Arabic drawn in Noto fonts, as no font for them is on every machine.
fn cjk_picture(name: &str) -> (GrayImage, Vec<String>) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/ocr/");
    let img = image::open(format!("{dir}{name}.png")).unwrap().to_luma8();
    let text = std::fs::read_to_string(format!("{dir}{name}.txt")).unwrap();
    (img, text.lines().map(Into::into).collect())
}

/// The recogniser for `language`, read by the model built in: no language file is looked for.
fn built_in(language: OcrLanguage) -> Ocr {
    Ocr::for_language(language, &LanguageFiles::new(std::path::PathBuf::new())).unwrap()
}

/// Chinese, simplified and traditional, and Japanese are read by the model built in, each
/// line as one word: they are written without spaces. Numbers in circles, as ① to ⑩, are
/// read as they are, not as plain numbers. Read as Latin letters, they aren't.
#[test]
fn reads_chinese_and_japanese() {
    let pictures = [
        ("chinese", OcrLanguage::Chinese),
        ("chinese-traditional", OcrLanguage::Chinese),
        ("japanese", OcrLanguage::Japanese),
    ];
    for (name, language) in pictures {
        let (img, want) = cjk_picture(name);
        let ocr = built_in(language);
        assert_eq!(ocr.language(), language);
        let lines = ocr.read(img.as_raw(), img.width(), img.height()).unwrap();
        let read: Vec<String> = lines.iter().map(|l| l.text()).collect();
        assert_eq!(read.len(), want.len(), "{name}: {read:#?}");
        for (w, r) in want.iter().zip(&read) {
            assert!(cer(w, r) <= 0.1, "{name}: {r} for {w}");
            assert!(!r.contains(' '), "{name}: {r}");
            let circled =
                |s: &str| -> String { s.chars().filter(|c| ('①'..='⑳').contains(c)).collect() };
            assert_eq!(circled(r), circled(w), "{name}: {r} for {w}");
        }
    }
    let (img, _) = cjk_picture("chinese");
    let latin = Ocr::bundled().unwrap();
    let lines = latin.read(img.as_raw(), img.width(), img.height()).unwrap();
    let read: String = lines.iter().map(|l| l.text()).collect();
    assert!(read.chars().all(|c| (c as u32) < 0x3000), "{read}");
}

/// Limare Han Test, which has the characters of tests/data/ocr/han-words.txt, as an installed
/// font: the font recognised Chinese is written in where nothing else is installed.
fn han_font() {
    static ADDED: Once = Once::new();
    ADDED.call_once(|| {
        let han = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/fonts/LimareHanTest.ttf"
        );
        add_font_files(&[std::path::Path::new(han)]);
    });
}

/// Limare Arabic Test, which has the Arabic letters, as an installed font: the font
/// recognised Arabic is written in where nothing else is installed.
fn arabic_font() {
    static ADDED: Once = Once::new();
    ADDED.call_once(|| {
        let arabic = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/fonts/LimareArabicTest.ttf"
        );
        add_font_files(&[std::path::Path::new(arabic)]);
    });
}

/// Chinese read reaches the text layer, each run of characters between wide gaps a word: it
/// reads back and is found as written, without spaces inside a word.
#[test]
fn chinese_reaches_the_text_layer() {
    han_font();
    let (img, want) = cjk_picture("han-words");
    let mut p = scanned(img);
    let r = p.ocr_pages(&[0], &built_in(OcrLanguage::Chinese)).unwrap();
    let added = match r[..] {
        [(0, OcrResult::Added { lines, words, .. })] => (lines, words),
        _ => (0, 0),
    };
    assert_eq!(added, (2, 4), "{r:?}");
    let text = p.page_text(0);
    let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(read, want, "{text}");
    for word in ["中国文字", "日本語", "中文"] {
        assert_eq!(p.find_text_matches(0, word).unwrap().len(), 1, "{word}");
    }
    let again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert_eq!(again.page_text(0), text);
}

/// Poppler reads recognised Chinese as LimarePDF does, each word whole. Not in the same
/// order: it reads words this far apart as columns.
/// `cargo test -p limarepdf-core --test all -- --ignored ocr::cross_check`.
#[test]
#[ignore]
fn cross_check_chinese_text_layer_with_poppler() {
    han_font();
    let (img, want) = cjk_picture("han-words");
    let mut p = scanned(img);
    p.ocr_pages(&[0], &built_in(OcrLanguage::Chinese)).unwrap();
    let poppler = tools::pdftotext(&p.to_bytes().unwrap());
    let mut theirs: Vec<&str> = poppler.split_whitespace().collect();
    let mut ours: Vec<&str> = want.iter().flat_map(|l| l.split(' ')).collect();
    theirs.sort_unstable();
    ours.sort_unstable();
    assert_eq!(theirs, ours, "{poppler}");
}

/// The languages read with a language file.
fn filed() -> impl Iterator<Item = OcrLanguage> {
    OcrLanguage::ALL.into_iter().filter(|l| l.file().is_some())
}

/// The language files `tools/fetch-ocr-languages.sh` downloads, which aren't committed: the
/// tests reading them are group G7, run with
/// `cargo test -p limarepdf-core --test all -- --ignored ocr::language_files`.
fn fetched() -> LanguageFiles {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/ocr-languages");
    let files = LanguageFiles::new(dir);
    for l in filed() {
        let missing = format!("no {}.onnx in {dir}", l.key());
        assert!(files.has(l), "{missing}: run tools/fetch-ocr-languages.sh");
    }
    files
}

/// The files published for Korean, Cyrillic, Greek and Arabic are added, each known by what it
/// holds (all are downloaded as inference.onnx), and its language is read with it.
#[test]
#[ignore]
fn language_files_published_are_added() {
    let fetched = fetched();
    let dir = common::tool::Scratch::new("ocr-added");
    let added = LanguageFiles::new(dir.join("added"));
    let download = dir.join("inference.onnx");
    for l in filed() {
        assert!(!added.has(l));
        std::fs::copy(fetched.dir().join(format!("{}.onnx", l.key())), &download).unwrap();
        assert_eq!(added.add(&download).unwrap(), l);
        assert_eq!(Ocr::for_language(l, &added).unwrap().language(), l);
    }
}

/// Korean is read with its language file, its words a space apart as it is written, into the
/// text layer: it reads back and each word is found as read. A line was read twice, the
/// lower pieces of syllables such as 삼, one above the other, a line of their own.
#[test]
#[ignore]
fn language_files_read_korean() {
    han_font();
    let (img, want) = cjk_picture("korean");
    let ocr = Ocr::for_language(OcrLanguage::Korean, &fetched()).unwrap();
    let lines = ocr.read(img.as_raw(), img.width(), img.height()).unwrap();
    let read: Vec<String> = lines.iter().map(|l| l.text()).collect();
    assert_eq!(read.len(), want.len(), "{read:#?}");
    for (w, r) in want.iter().zip(&read) {
        assert!(cer(w, r) <= 0.05, "{r} for {w}");
    }
    let mut p = scanned(img);
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let three = matches!(r[..], [(0, OcrResult::Added { lines: 3, .. })]);
    assert!(three, "{r:?}");
    let text = p.page_text(0);
    let layer: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(layer, read, "{text}");
    let all = read.join("\n");
    for word in all.split_whitespace() {
        let found = p.find_text_matches(0, word).unwrap().len();
        assert_eq!(found, all.matches(word).count(), "{word}");
    }
}

/// Arabic is read with its language file right to left, each line in reading order, into
/// the text layer: it reads back and each word is found as read. Its numbers in Western
/// digits too, which the model leaves out of a line read whole: they are read alone.
#[test]
#[ignore]
fn language_files_read_arabic() {
    arabic_font();
    let (img, want) = cjk_picture("arabic");
    let ocr = Ocr::for_language(OcrLanguage::Arabic, &fetched()).unwrap();
    let lines = ocr.read(img.as_raw(), img.width(), img.height()).unwrap();
    let read: Vec<String> = lines.iter().map(|l| l.text()).collect();
    assert_eq!(read.len(), want.len(), "{read:#?}");
    let numbers = |s: &str| -> Vec<String> {
        let number = |w: &&str| w.chars().all(|c| c.is_ascii_digit());
        let words = s.split_whitespace();
        words.filter(number).map(String::from).collect()
    };
    for (w, r) in want.iter().zip(&read) {
        assert!(cer(w, r) <= 0.05, "{r} for {w}");
        assert_eq!(numbers(r), numbers(w), "{r}");
    }
    let mut p = scanned(img);
    let r = p.ocr_pages(&[0], &ocr).unwrap();
    let four = matches!(r[..], [(0, OcrResult::Added { lines: 4, .. })]);
    assert!(four, "{r:?}");
    let text = p.page_text(0);
    let layer: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(layer, read, "{text}");
    let all = read.join("\n");
    for word in all.split_whitespace() {
        let found = p.find_text_matches(0, word).unwrap().len();
        assert_eq!(found, all.matches(word).count(), "{word}");
    }
}

/// Short Arabic lines, as headings, read with long ones are read as they are alone, and words
/// of flat letters alone, as بعد and هذه, keep their lines whole. Padded white to the width of
/// the long lines read with them, the short lines were read as other letters; and the flat
/// words were lost, the words after them read as lines of their own.
#[test]
#[ignore]
fn language_files_read_short_arabic_lines_with_long_ones() {
    let (img, want) = cjk_picture("arabic-headings");
    let ocr = Ocr::for_language(OcrLanguage::Arabic, &fetched()).unwrap();
    let lines = ocr.read(img.as_raw(), img.width(), img.height()).unwrap();
    let read: Vec<String> = lines.iter().map(|l| l.text()).collect();
    assert_eq!(read.len(), want.len(), "{read:#?}");
    for (w, r) in want.iter().zip(&read) {
        assert!(cer(w, r) <= 0.05, "{r} for {w}");
    }
}

/// Cyrillic (Russian, Ukrainian, Serbian and Bulgarian) and modern Greek, printed in Liberation
/// Sans and scanned at 300 dpi, are read with their language files into the text layer.
#[test]
#[ignore]
fn language_files_read_cyrillic_and_greek() {
    let files = fetched();
    let pages: [(OcrLanguage, &[&str]); 2] = [
        (
            OcrLanguage::Cyrillic,
            &[
                "Заседание начнётся во вторник в десять утра.",
                "Рахунок слід сплатити протягом тридцяти днів.",
                "Їжак шукає їжу в ґрунті, а єнот спить.",
                "Њихова кућа је близу ђачког дома.",
                "Щастливи сме да ви видим отново.",
            ],
        ),
        (
            OcrLanguage::Greek,
            &[
                "Η συνεδρίαση αρχίζει την Τρίτη στις δέκα.",
                "Παρακαλούμε πληρώστε το τιμολόγιο σε τριάντα ημέρες.",
                "Ετοιμάσαμε καφέ και τσάι για όλους.",
                "Τον Μάιο έφαγαν παϊδάκια στο χωριό.",
            ],
        ),
    ];
    for (language, want) in pages {
        let mut page = Pdf::new();
        page.insert_blank(0, 432.0, 216.0).unwrap();
        for (i, l) in want.iter().enumerate() {
            let at = (16.0, 30.0 + 24.0 * i as f32);
            (page.add_text(0, at, l, FontChoice::default(), 12.0, [0.0; 3])).unwrap();
        }
        let mut p = scanned(gray(&mut page, 300.0 / 72.0));
        let ocr = Ocr::for_language(language, &files).unwrap();
        let r = p.ocr_pages(&[0], &ocr).unwrap();
        assert!(matches!(r[0].1, OcrResult::Added { .. }), "{r:?}");
        let text = p.page_text(0);
        let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(read.len(), want.len(), "{}: {text}", language.key());
        for (w, r) in want.iter().zip(&read) {
            assert!(cer(w, r) <= 0.05, "{r} for {w}");
        }
    }
}
