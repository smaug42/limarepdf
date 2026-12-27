//! How a redaction mark's area looks once applied (#253): its fill and its overlay text, as
//! kept in the mark for other apps to read, as drawn on the page when the marks are applied,
//! and as the mark shows it while the pointer is over it (`/AP /R`).

use crate::common;

use common::saved::{tools, Saved};
use limarepdf_core::{render, Align, Family, FontChoice, Pdf, RedactLook, Redaction};
use lopdf::{dictionary, Dictionary, Object, Stream};

const W: f32 = 300.0;
const H: f32 = 200.0;
/// Pixels a point, as the pages are drawn here.
const SCALE: f32 = 2.0;

/// A document with one 300×200 pt page per entry, each drawing that content with `/F1`
/// (Helvetica, no widths in the file); each content is kept as a seed for the `redact` fuzz
/// target, which redacts its page with a look too.
fn make(pages: &[&str]) -> Pdf {
    for c in pages {
        common::seeds::seed("redact", c.as_bytes());
    }
    let mut p = Pdf::new();
    for i in 0..pages.len() {
        p.insert_blank(i, W, H).unwrap();
    }
    let font = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    for (i, c) in pages.iter().enumerate() {
        let page = p.page_ids()[i];
        let s = p
            .doc
            .add_object(Stream::new(Dictionary::new(), c.as_bytes().to_vec()));
        let fonts = dictionary! { "Font" => dictionary! { "F1" => font } };
        let d = p.doc.get_dictionary_mut(page).unwrap();
        d.set("Contents", Object::Reference(s));
        d.set("Resources", fonts);
    }
    p
}

const ZEBRA: &str = "BT /F1 20 Tf 30 100 Td (Keep Zebra Keep) Tj ET";

/// A red area with white "(b)(6)" in Times bold at 10 points, on the left.
fn code_look() -> RedactLook {
    RedactLook {
        fill: Some([1.0, 0.0, 0.0]),
        text: "(b)(6)".into(),
        font: FontChoice {
            family: Family::Times,
            bold: true,
            italic: false,
        },
        size: 10.0,
        fit: false,
        color: [1.0; 3],
        align: Align::Left,
        repeat: false,
    }
}

/// The area "Zebra" takes on page 0.
fn zebra(p: &Pdf) -> [f32; 4] {
    let marks = p.find_redaction_marks("zebra").unwrap();
    assert_eq!(marks.len(), 1);
    marks[0].1
}

/// Area `area` of page 0, to be given look `look`.
fn on_first_page(area: [f32; 4], look: RedactLook) -> Redaction {
    Redaction {
        page: 0,
        area,
        look,
    }
}

/// Whether box `b` is inside area `a` (both y down), give or take half a point.
fn inside(b: [f32; 4], a: [f32; 4]) -> bool {
    b[0] >= a[0] - 0.5 && b[1] >= a[1] - 0.5 && b[2] <= a[2] + 0.5 && b[3] <= a[3] + 0.5
}

/// The colour of page 0 at point `(x, y)` (displayed, y down), as hayro draws it.
fn colour_at(p: &mut Pdf, (x, y): (f32, f32)) -> [u8; 3] {
    let hp = render::load(p.snapshot().unwrap(), None).unwrap();
    let b = render::Renderer::new(&hp).render(0, SCALE).unwrap();
    let (px, py) = ((x * SCALE) as usize, (y * SCALE) as usize);
    let i = (py * b.width + px) * 4;
    [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2]]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 8)
}

#[test]
fn a_look_is_kept_in_the_mark_as_other_apps_read_it() {
    let mut p = make(&[ZEBRA]);
    let area = zebra(&p);
    let look = code_look();
    let id = p
        .add_redaction_mark_looking(0, &[area], &look, "Sam")
        .unwrap();
    let d = p.doc.get_dictionary(id).unwrap().clone();
    let ic: Vec<f32> = (d.get(b"IC").unwrap().as_array().unwrap().iter())
        .map(|o| o.as_float().unwrap())
        .collect();
    assert_eq!(ic, [1.0, 0.0, 0.0]);
    assert_eq!(d.get(b"OverlayText").unwrap().as_str().unwrap(), b"(b)(6)");
    let da = String::from_utf8_lossy(d.get(b"DA").unwrap().as_str().unwrap()).into_owned();
    let words: Vec<&str> = da.split_whitespace().collect();
    let num = |i: usize| words[i].parse::<f32>().unwrap();
    let named = (words[0], words[2], words[6]);
    assert_eq!(named, ("/TiBo", "Tf", "rg"), "{da}");
    let numbers = [num(1), num(3), num(4), num(5)];
    assert_eq!(numbers, [10.0, 1.0, 1.0, 1.0], "{da}");
    assert_eq!(d.get(b"Q").unwrap().as_i64().unwrap(), 0);
    assert!(d.get(b"Repeat").is_err() && d.get(b"RO").is_err());
    // Drawn as a red outline, and as the look applied while the pointer is over it.
    let ap = d.get(b"AP").unwrap().as_dict().unwrap();
    assert!(ap.get(b"N").is_ok() && ap.get(b"R").is_ok(), "{ap:?}");
    assert_eq!(p.annotation(id).unwrap().redaction, Some(look.clone()));
    // Saved and opened again, it reads the same.
    let again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    let a = (again.annotations().into_iter())
        .find(|a| a.kind == limarepdf_core::AnnotKind::Redact)
        .unwrap();
    assert_eq!(a.redaction, Some(look));
}

#[test]
fn another_apps_mark_is_read_as_it_wrote_it_and_its_drawing_goes_with_a_new_look() {
    let mut p = make(&[ZEBRA]);
    let page = p.page_ids()[0];
    let square = b"0 g 0 0 10 10 re f".to_vec();
    let drawn = p.doc.add_object(Stream::new(Dictionary::new(), square));
    // No fill, blue text fitted to the area on the right, repeated; Acrobat's drawing of it.
    let mark = p.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Redact",
        "Rect" => vec![70.into(), 80.into(), 140.into(), 110.into()],
        "OverlayText" => Object::string_literal("Withheld"),
        "DA" => Object::string_literal("/Helv 0 Tf 0 0 1 rg"),
        "Q" => 2, "Repeat" => true, "RO" => Object::Reference(drawn),
        "P" => Object::Reference(page),
    });
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Annots", vec![Object::Reference(mark)]);
    let read = p.annotation(mark).unwrap().redaction.unwrap();
    let want = RedactLook {
        fill: None,
        text: "Withheld".into(),
        fit: true,
        color: [0.0, 0.0, 1.0],
        align: Align::Right,
        repeat: true,
        ..RedactLook::default()
    };
    assert_eq!(read, want);
    p.set_redaction_look(&[mark], &code_look()).unwrap();
    let d = p.doc.get_dictionary(mark).unwrap();
    let kept = d.get(b"RO").is_ok();
    assert!(!kept, "another app's drawing of the old look stays");
    assert_eq!(p.annotation(mark).unwrap().redaction, Some(code_look()));
    // Only redaction marks have a look once applied.
    let yellow = [1.0, 1.0, 0.0];
    let note = p.add_note(0, (10.0, 10.0), yellow, "Hi", "Sam").unwrap();
    assert!(p.set_redaction_look(&[mark, note], &code_look()).is_err());
}

#[test]
fn applying_fills_the_area_and_writes_the_text_inside_it() {
    let mut p = make(&[ZEBRA]);
    let area = zebra(&p);
    let look = RedactLook {
        fill: Some([1.0, 0.0, 0.0]),
        text: "REDACTED".into(),
        ..RedactLook::default()
    };
    p.add_redaction_mark_looking(0, &[area], &look, "Sam")
        .unwrap();
    let rep = p.apply_redactions().unwrap();
    assert!(rep.left.is_empty(), "{:?}", rep.left);
    let text = p.page_text(0);
    let written = text.contains("REDACTED") && !text.contains("Zebra");
    assert!(written, "{text}");
    // Fitted, the text spans the area less a point each side, and is inside it.
    let b = p.find_text_boxes(0, "REDACTED").unwrap();
    assert_eq!(b.len(), 1);
    assert!(inside(b[0], area), "{:?} in {area:?}", b[0]);
    let across = (b[0][2] - b[0][0]) / (area[2] - area[0] - 2.0);
    let tall = b[0][3] - b[0][1] > 0.6 * (area[3] - area[1]);
    assert!(across > 0.9 || tall, "{b:?}");
    // The fill is red where the text isn't, and the page is white outside the area.
    let corner = (area[0] + 0.3, area[1] + 0.3);
    assert!(near(colour_at(&mut p, corner), [255, 0, 0]));
    assert!(near(colour_at(&mut p, (area[0] - 3.0, 20.0)), [255; 3]));
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Zebra", "ebra"]);
    saved.assert_kept(&["Keep"]);
}

#[test]
fn no_fill_leaves_the_area_clear() {
    let mut p = make(&[ZEBRA]);
    let area = zebra(&p);
    let look = RedactLook {
        fill: None,
        ..RedactLook::default()
    };
    let rep = p.redact_with(&[on_first_page(area, look)]).unwrap();
    assert_eq!(rep.pages[0].chars, 5);
    let middle = ((area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0);
    assert!(near(colour_at(&mut p, middle), [255; 3]));
    assert!(!p.page_text(0).contains("Zebra"));
}

#[test]
fn repeated_text_fills_the_area_line_after_line() {
    let mut p = make(&["BT /F1 10 Tf 30 100 Td (Keep) Tj ET"]);
    let area = [40.0, 40.0, 260.0, 160.0];
    let look = RedactLook {
        text: "X1".into(),
        size: 10.0,
        fit: false,
        repeat: true,
        ..RedactLook::default()
    };
    p.redact_with(&[on_first_page(area, look)]).unwrap();
    let boxes = p.find_text_boxes(0, "X1").unwrap();
    // 120 points down at 12 a line, and many on each line.
    let lines: std::collections::BTreeSet<i32> =
        boxes.iter().map(|b| b[1].round() as i32).collect();
    assert!(lines.len() >= 8 && boxes.len() >= 8 * 10, "{}", boxes.len());
    assert!(boxes.iter().all(|&b| inside(b, area)), "{boxes:?}");
}

#[test]
fn several_areas_each_get_their_own_look() {
    let mut p = make(&["BT /F1 20 Tf 30 100 Td (Zebra Quokka) Tj ET"]);
    let a = p.find_redaction_marks("zebra").unwrap()[0].1;
    let b = p.find_redaction_marks("quokka").unwrap()[0].1;
    let courier = RedactLook {
        text: "B2".into(),
        font: FontChoice {
            family: Family::Courier,
            bold: false,
            italic: false,
        },
        fill: Some([0.0, 0.0, 1.0]),
        ..RedactLook::default()
    };
    let marks = [on_first_page(a, code_look()), on_first_page(b, courier)];
    p.redact_with(&marks).unwrap();
    let text = p.page_text(0);
    let gone = !text.contains("Zebra") && !text.contains("Quokka");
    assert!(gone, "{text}");
    let first = p.find_text_boxes(0, "(b)(6)").unwrap();
    let second = p.find_text_boxes(0, "B2").unwrap();
    let each = inside(first[0], a) && inside(second[0], b);
    assert!(each, "{first:?} {second:?}");
    let (top_left, bottom_right) = ((a[0] + 0.3, a[1] + 0.3), (b[2] - 0.3, b[3] - 0.3));
    assert!(near(colour_at(&mut p, top_left), [255, 0, 0]));
    assert!(near(colour_at(&mut p, bottom_right), [0, 0, 255]));
}

#[test]
fn turned_and_cropped_pages_get_their_text_upright_in_the_area() {
    let cropped = [20.0, 15.0, 10.0, 25.0];
    for (turn, crop) in [(90, [0.0; 4]), (270, [0.0; 4]), (0, cropped)] {
        let mut p = make(&[ZEBRA]);
        p.rotate_pages(&[0], turn).unwrap();
        p.set_crop_margins(0, crop).unwrap();
        let area = zebra(&p);
        let look = RedactLook {
            text: "REDACTED".into(),
            ..RedactLook::default()
        };
        p.redact_with(&[on_first_page(area, look)]).unwrap();
        let b = p.find_text_boxes(0, "REDACTED").unwrap();
        assert_eq!(b.len(), 1, "turned {turn}");
        assert!(inside(b[0], area), "turned {turn}: {:?} in {area:?}", b[0]);
        // Upright as the page is shown, across a tall area too (the word turned with the
        // page reads up or down it).
        let (w, h) = (b[0][2] - b[0][0], b[0][3] - b[0][1]);
        assert!(w > h, "turned {turn}: {b:?}");
    }
}

#[test]
fn characters_beyond_the_standard_fonts_are_written_in_an_embedded_font() {
    let mut p = make(&[ZEBRA]);
    let area = zebra(&p);
    let look = RedactLook {
        text: "Ω §".into(),
        ..RedactLook::default()
    };
    p.redact_with(&[on_first_page(area, look)]).unwrap();
    let text = p.page_text(0);
    assert!(text.contains("Ω") && !text.contains("Zebra"), "{text}");
}

#[test]
fn a_look_that_cant_be_written_is_refused_and_nothing_changes() {
    let mut p = make(&[ZEBRA]);
    let area = zebra(&p);
    let long = RedactLook {
        text: "x".repeat(limarepdf_core::MAX_OVERLAY + 1),
        ..RedactLook::default()
    };
    let tiny = RedactLook {
        text: "x".into(),
        size: 0.5,
        fit: false,
        ..RedactLook::default()
    };
    let before = p.page_text(0);
    for look in [long, tiny] {
        let added = p.add_redaction_mark_looking(0, &[area], &look, "Sam");
        assert!(added.is_err());
        assert!(p.redaction_marks().unwrap().is_empty());
        // Nor is it written straight away.
        assert!(p.redact_with(&[on_first_page(area, look)]).is_err());
        assert_eq!(p.page_text(0), before);
    }
    // Redacting with an area on a page there isn't changes none of the others.
    let marks = [
        on_first_page(area, code_look()),
        Redaction {
            page: 4,
            area,
            look: code_look(),
        },
    ];
    assert!(p.redact_with(&marks).is_err());
    assert_eq!(p.page_text(0), before);
}

#[test]
fn the_look_shown_while_pointing_at_the_mark_has_the_fill_and_the_text() {
    let mut p = make(&[ZEBRA]);
    let area = zebra(&p);
    let id = p
        .add_redaction_mark_looking(0, &[area], &code_look(), "Sam")
        .unwrap();
    let d = p.doc.get_dictionary(id).unwrap();
    let r = d.get(b"AP").unwrap().as_dict().unwrap().get(b"R").unwrap();
    let r = p.doc.get_object(r.as_reference().unwrap()).unwrap();
    let mut s = r.as_stream().unwrap().clone();
    let _ = s.decompress();
    let content = String::from_utf8_lossy(&s.content).into_owned();
    let red = content.lines().position(|l| {
        let w: Vec<&str> = l.split_whitespace().collect();
        let n = |i: usize| w.get(i).and_then(|x| x.parse::<f32>().ok());
        w.get(3) == Some(&"rg") && (n(0), n(1), n(2)) == (Some(1.0), Some(0.0), Some(0.0))
    });
    assert!(red.is_some(), "{content}");
    let text = content.contains("BT") && content.contains("Tf");
    assert!(text, "{content}");
    // Without text, it is only the fill.
    let small = [10.0, 10.0, 40.0, 30.0];
    let plain = p
        .add_redaction_mark_looking(0, &[small], &RedactLook::default(), "Sam")
        .unwrap();
    let d = p.doc.get_dictionary(plain).unwrap();
    let r = d.get(b"AP").unwrap().as_dict().unwrap().get(b"R").unwrap();
    let r = p.doc.get_object(r.as_reference().unwrap()).unwrap();
    let mut s = r.as_stream().unwrap().clone();
    let _ = s.decompress();
    assert!(!String::from_utf8_lossy(&s.content).contains("BT"));
}

/// The words poppler reads on the first page, each with its box (as shown, y down).
fn poppler_words(bytes: &[u8]) -> Vec<(String, [f32; 4])> {
    let html = tools::run("pdftotext", &["-bbox", "{}", "-"], bytes);
    let attr = |w: &str, k: &str| -> f32 {
        let v = &w[w.find(&format!("{k}=\"")).unwrap() + k.len() + 2..];
        v[..v.find('"').unwrap()].parse().unwrap()
    };
    let words = html.split("<word ").skip(1);
    let word = |w: &str| {
        let text = &w[w.find('>').unwrap() + 1..w.find("</word>").unwrap()];
        let b = ["xMin", "yMin", "xMax", "yMax"].map(|k| attr(w, k));
        (text.to_string(), b)
    };
    words.map(word).collect()
}

/// Other apps read and draw an applied look as LimarePDF wrote it: poppler reads the code
/// in the area where the word was, the rest kept, and draws the area red with the code in
/// white over it and the page white outside it; on a page turned 90 too, the code upright as
/// the page is shown. Opt-in: needs `pdftotext` and `pdftoppm`.
#[test]
#[ignore = "opt-in: needs poppler"]
fn cross_check_applied_looks_with_poppler() {
    let look = RedactLook {
        fit: true,
        ..code_look()
    };
    for turn in [0, 90] {
        let mut p = make(&[ZEBRA]);
        p.rotate_pages(&[0], turn).unwrap();
        let area = zebra(&p);
        p.add_redaction_mark_looking(0, &[area], &look, "Sam")
            .unwrap();
        assert!(p.apply_redactions().unwrap().left.is_empty());
        let bytes = Saved::of(&mut p).bytes;
        let mut words = poppler_words(&bytes);
        words.sort_by(|a, b| a.0.cmp(&b.0));
        let read: Vec<&str> = words.iter().map(|(w, _)| w.as_str()).collect();
        assert_eq!(read, ["(b)(6)", "Keep", "Keep"], "turned {turn}");
        let code = words[0].1;
        assert!(inside(code, area), "turned {turn}: {code:?} in {area:?}");
        let upright = code[2] - code[0] > code[3] - code[1];
        assert!(upright, "turned {turn}: {code:?}");
        // At 144 dpi, two pixels a point: inside the area, red and the code's white.
        let img = tools::pdftoppm_page_at(&bytes, 1, 144);
        let at = |(x, y): (f32, f32)| img.px((x * 2.0) as usize, (y * 2.0) as usize);
        let (mut red, mut white) = (0, 0);
        for y in (area[1] as usize + 1) * 2..(area[3] as usize) * 2 {
            for x in (area[0] as usize + 1) * 2..(area[2] as usize) * 2 {
                red += usize::from(near(img.px(x, y), [255, 0, 0]));
                white += usize::from(near(img.px(x, y), [255; 3]));
            }
        }
        let both = red > white && white > 20;
        assert!(both, "turned {turn}: {red} red, {white} white");
        let outside = at((area[0] - 3.0, area[1] - 3.0));
        assert!(near(outside, [255; 3]), "turned {turn}: {outside:?}");
    }
}
