//! Finding a flat form's blanks and making fields there (#234): a page drawing the usual kinds
//! of blank (a line to write on, a run of underscores, boxes labelled at their top left, tick
//! boxes drawn and typed, a row of character boxes, a shaded area, a large box, a signature
//! line labelled below it, a dotted leader before an amount) and what isn't one (a title, a
//! box already filled in, the leader itself); places a field covers left out; the fields made
//! in one step, named from their labels as Duplicate names copies; a turned page; stopping;
//! XFA-only forms refused. The same form scanned: its text recognised first, specks of dust and
//! a tilt and all.

use crate::common;

use common::saved::{tools, Saved};
use common::scans::{self, Kind};
use limarepdf_core::{
    FieldKind, FieldValue, FoundField, FoundFields, KindProperties, NewField, Ocr, OcrResult, Pdf,
};
use lopdf::{dictionary, Dictionary, Object, Stream};

/// A US Letter page drawing `content`, with Helvetica as `/F1` and ZapfDingbats as `/F2`.
fn page_with(content: &str) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let f1 = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let f2 = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "ZapfDingbats",
    });
    let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = p.page_ids()[0];
    let res = dictionary! { "Font" => dictionary! { "F1" => f1, "F2" => f2 } };
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set("Resources", res);
    p
}

/// `text` in Helvetica at `size`, its baseline's left end at (`x`, `y`) (user space, y up).
fn words(x: f32, y: f32, size: f32, text: &str) -> String {
    format!("BT /F1 {size} Tf {x} {y} Td ({text}) Tj ET\n")
}

/// The flat form: each blank as the comment above it says, in user space (y up); the
/// displayed page's y is 792 less.
fn form_content() -> String {
    let mut c = String::new();
    // A title: text, not a blank.
    c += &words(72.0, 740.0, 16.0, "Site visit request");
    // A line to write on, labelled before it.
    c += &words(72.0, 700.0, 11.0, "Name:");
    c += "0.75 w 110 698 m 300 698 l S\n";
    // A run of underscores, a word of its own after its label.
    c += &words(320.0, 700.0, 11.0, "Phone: ______________________");
    // Underscores in the same word as their label.
    c += &words(320.0, 670.0, 11.0, "Date:_______________");
    // Two boxes side by side, each labelled small at its top left.
    c += "0.5 w 72 600 240 40 re S 312 600 228 40 re S\n";
    c += &words(75.0, 630.0, 8.0, "First name");
    c += &words(315.0, 630.0, 8.0, "Last name");
    // Tick boxes: two drawn squares and one typed in ZapfDingbats, each labelled after it.
    c += "0.5 w 72 560 10 10 re S 150 560 10 10 re S\n";
    c += &words(86.0, 561.0, 10.0, "Salary");
    c += &words(164.0, 561.0, 10.0, "Lump sum");
    c += "BT /F2 12 Tf 240 560 Td (q) Tj ET\n";
    c += &words(256.0, 561.0, 10.0, "Other");
    // A row of six character boxes.
    c += &words(72.0, 520.0, 10.0, "Postal code");
    for i in 0..6 {
        c += &format!("0.5 w {} 515 14 16 re S\n", 140 + 14 * i);
    }
    // A light grey area to write in.
    c += &words(72.0, 480.0, 10.0, "Email");
    c += "0.85 g 130 474 200 16 re f 0 g\n";
    // A large box labelled above it.
    c += &words(72.0, 450.0, 10.0, "Comments");
    c += "0.5 w 72 360 468 80 re S\n";
    // A signature line, its label under it.
    c += "0.75 w 72 320 m 260 320 l S\n";
    c += &words(72.0, 310.0, 8.0, "Signature of applicant");
    // A box already filled in: its text across the middle.
    c += "0.5 w 300 300 200 30 re S\n";
    c += &words(345.0, 311.0, 10.0, "Already filled in");
    // A dotted leader to an amount's line: the line is the blank, named from the text before
    // the leader.
    c += &words(72.0, 260.0, 10.0, "Total contributions");
    c += &words(170.0, 260.0, 10.0, &".".repeat(80));
    c += &words(395.0, 260.0, 10.0, "$");
    c += "0.75 w 405 258 m 520 258 l S\n";
    c
}

fn form() -> Pdf {
    page_with(&form_content())
}

fn detect(p: &mut Pdf) -> FoundFields {
    p.detect_form_fields(&[0], &|| false, &|_| {})
        .unwrap()
        .expect("not stopped")
}

fn named<'a>(found: &'a [FoundField], name: &str) -> &'a FoundField {
    let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
    (found.iter().find(|f| f.name == name)).unwrap_or_else(|| panic!("no {name} in {names:?}"))
}

/// `got` is within `by` points of `want` on each side.
fn near(got: [f32; 4], want: [f32; 4], by: f32) -> bool {
    got.iter().zip(want).all(|(g, w)| (g - w).abs() <= by)
}

/// A text field found on a line whose top is at displayed `y`, running from `x0` to `x1`: it
/// sits on the line, a line of text tall.
fn on_line(f: &FoundField, x0: f32, x1: f32, y: f32) {
    let r = f.rect;
    assert!(
        (r[0] - x0).abs() <= 3.0 && (r[2] - x1).abs() <= 3.0,
        "{} runs {}..{}, not {x0}..{x1}",
        f.name,
        r[0],
        r[2]
    );
    assert!(
        (r[3] - y).abs() <= 2.0,
        "{} ends at {}, not on the line at {y}",
        f.name,
        r[3]
    );
    let h = r[3] - r[1];
    assert!((9.0..=18.0).contains(&h), "{} is {h} tall", f.name);
}

#[test]
fn finds_the_blanks_of_a_flat_form() {
    let mut p = form();
    common::seeds::pdf(&p);
    let found = detect(&mut p).found;
    let mut names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Comments",
            "Date",
            "Email",
            "First name",
            "Last name",
            "Lump sum",
            "Name",
            "Other",
            "Phone",
            "Postal code",
            "Salary",
            "Signature of applicant",
            "Total contributions",
        ]
    );
    assert!(found.iter().all(|f| f.page == 0));

    let name = named(&found, "Name");
    assert_eq!((name.kind, name.label.as_str()), (NewField::Text, "Name:"));
    on_line(name, 110.0, 300.0, 94.0);
    // The underscores, past the label in their own word, and in the label's.
    on_line(named(&found, "Phone"), 358.0, 492.0, 93.0);
    on_line(named(&found, "Date"), 346.0, 437.0, 123.0);
    assert_eq!(named(&found, "Date").label, "Date:");

    // Below the labels, in the boxes, inside their borders.
    let first = named(&found, "First name");
    assert_eq!(first.kind, NewField::Text);
    assert!(
        near(first.rect, [73.0, 165.0, 311.0, 191.0], 2.5),
        "{:?}",
        first.rect
    );
    assert!(!first.multiline && first.comb.is_none());
    let last = named(&found, "Last name");
    assert!(
        near(last.rect, [313.0, 165.0, 539.0, 191.0], 2.5),
        "{:?}",
        last.rect
    );

    // Tick boxes, covering the squares drawn; the typed one where its glyph is.
    for (n, x) in [("Salary", 72.0), ("Lump sum", 150.0)] {
        let b = named(&found, n);
        assert_eq!(b.kind, NewField::Checkbox, "{n}");
        assert!(
            near(b.rect, [x, 222.0, x + 10.0, 232.0], 1.5),
            "{n} at {:?}",
            b.rect
        );
    }
    let other = named(&found, "Other");
    assert_eq!(other.kind, NewField::Checkbox);
    let r = other.rect;
    assert!(
        r[0] >= 239.0 && r[2] <= 254.0 && r[1] >= 218.0 && r[3] <= 234.0,
        "{r:?}"
    );

    // One field over the six boxes, a character in each.
    let code = named(&found, "Postal code");
    assert_eq!((code.kind, code.comb), (NewField::Text, Some(6)));
    assert!(
        near(code.rect, [140.0, 261.0, 224.0, 277.0], 1.5),
        "{:?}",
        code.rect
    );

    let email = named(&found, "Email");
    assert!(
        near(email.rect, [130.0, 302.0, 330.0, 318.0], 1.5),
        "{:?}",
        email.rect
    );

    let comments = named(&found, "Comments");
    assert!(comments.multiline);
    assert!(
        near(comments.rect, [73.0, 353.0, 539.0, 431.0], 2.5),
        "{:?}",
        comments.rect
    );

    let sign = named(&found, "Signature of applicant");
    assert_eq!(sign.kind, NewField::Signature);
    on_line(sign, 72.0, 260.0, 472.0);

    // The amount's line, named from the text before the leader; nothing on the leader.
    let total = named(&found, "Total contributions");
    on_line(total, 405.0, 520.0, 534.0);
}

#[test]
fn leaves_out_places_a_field_covers() {
    let mut p = form();
    p.add_form_field(0, NewField::Text, [110.0, 80.0, 300.0, 93.0], None)
        .unwrap();
    let found = detect(&mut p).found;
    assert!(found.iter().all(|f| f.name != "Name"), "{found:?}");
    assert_eq!(found.len(), 12);
}

#[test]
fn makes_the_fields_found_in_one_step() {
    let mut p = form();
    let found = detect(&mut p).found;
    let made = p.add_found_fields(&found).unwrap();
    assert_eq!(made.len(), found.len());
    let mut p = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    let fields = p.form_fields();
    assert_eq!(fields.len(), 13);
    let field = |n: &str| fields.iter().find(|f| f.name == n).unwrap();
    // Each where it was found, described by its label in full.
    for f in &found {
        let made = field(&f.name);
        assert!(near(made.widgets[0].bbox, f.rect, 0.05), "{}", f.name);
        assert_eq!(made.tooltip.as_deref().unwrap_or(""), f.label, "{}", f.name);
    }
    assert_eq!(field("Signature of applicant").kind, FieldKind::Signature);
    assert_eq!(field("Salary").kind, FieldKind::Check);
    let props = |p: &Pdf, n: &str| p.field_properties(field(n).widgets[0].id).unwrap();
    match props(&p, "Postal code").kind {
        KindProperties::Text {
            comb,
            max_len,
            multiline,
            ..
        } => {
            assert_eq!((comb, max_len, multiline), (true, Some(6), false))
        }
        k => panic!("{k:?}"),
    }
    match props(&p, "Comments").kind {
        KindProperties::Text {
            multiline, comb, ..
        } => assert!(multiline && !comb),
        k => panic!("{k:?}"),
    }
    // The page draws the tick box: the field draws no border of its own.
    assert_eq!(props(&p, "Salary").look.border_color, None);
    // Tab goes through them in rows, as they were made.
    let order: Vec<String> = (p.tab_order(0).into_iter())
        .map(|w| {
            fields
                .iter()
                .find(|f| f.widgets[0].id == w)
                .unwrap()
                .name
                .clone()
        })
        .collect();
    assert_eq!(&order[..3], ["Name", "Phone", "Date"]);
    assert_eq!(order.last().unwrap(), "Total contributions");
    // Filled in like any field.
    let code = FieldValue::Text("V8W1A1".into());
    p.set_field("Postal code", code.clone()).unwrap();
    assert_eq!(p.form_field("Postal code").unwrap().value, code);
}

#[test]
fn making_is_all_or_nothing() {
    let mut p = form();
    let mut found = detect(&mut p).found;
    found.last_mut().unwrap().page = 3;
    assert!(p.add_found_fields(&found).is_err());
    assert!(p.form_fields().is_empty());
    // Nothing on the page, and no form: the fields made before the one refused went too.
    let page = p.doc.get_dictionary(p.page_ids()[0]).unwrap();
    assert!(!page.has(b"Annots"));
    assert!(!p.doc.catalog().unwrap().has(b"AcroForm"));
}

#[test]
fn names_taken_are_numbered_as_duplicates_are() {
    let mut c = String::new();
    for (i, y) in [700.0, 650.0].into_iter().enumerate() {
        c += &words(72.0, y, 11.0, "Date:");
        c += &format!(
            "0.75 w 110 {} m {} {} l S\n",
            y - 2.0,
            250 + 10 * i,
            y - 2.0
        );
    }
    let mut p = page_with(&c);
    let found = detect(&mut p).found;
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|f| f.name == "Date"), "{found:?}");
    // A field named Date already.
    let w = p
        .add_form_field(0, NewField::Text, [300.0, 300.0, 400.0, 320.0], None)
        .unwrap();
    let mut props = p.field_properties(w).unwrap();
    props.name = "Date".into();
    p.set_field_properties(w, &props).unwrap();
    p.add_found_fields(&found).unwrap();
    let mut names: Vec<String> = p.form_fields().into_iter().map(|f| f.name).collect();
    names.sort();
    assert_eq!(names, ["Date", "Date2", "Date3"]);
}

#[test]
fn a_blank_without_a_label_is_named_by_its_kind() {
    let mut p = page_with("0.75 w 110 698 m 300 698 l S\n0.5 w 72 600 10 10 re S\n");
    let found = detect(&mut p).found;
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found
        .iter()
        .all(|f| f.name.is_empty() && f.label.is_empty()));
    p.add_found_fields(&found).unwrap();
    let mut names: Vec<String> = p.form_fields().into_iter().map(|f| f.name).collect();
    names.sort();
    assert_eq!(names, ["Checkbox1", "Text1"]);
}

/// Labels in a column of their own, their lines and box starting well right of them, and a
/// heavy rule under the title, as the guide's site visit request has them: each blank named
/// from its label, and nothing on the rule.
#[test]
fn labels_set_apart_name_their_blanks_and_heavy_rules_are_left_alone() {
    let mut c = words(380.0, 740.0, 9.0, "Northern Water Survey");
    c += "0.15 0.4 0.9 rg 72 716 468 3 re f 0 g\n";
    c += &words(72.0, 618.0, 11.0, "Your name");
    c += "0.75 w 180 612 m 540 612 l S\n";
    c += &words(72.0, 584.0, 11.0, "Organisation");
    c += "180 578 m 540 578 l S\n";
    c += &words(72.0, 550.0, 11.0, "Visit date");
    c += &words(330.0, 550.0, 11.0, "Visitors");
    c += "180 544 m 300 544 l S 400 544 m 460 544 l S\n";
    c += &words(72.0, 498.0, 11.0, "Notes");
    c += "180 450 360 62 re S\n";
    // Two lines on a row, the second's nearest word the first's label: not its label.
    c += &words(72.0, 410.0, 11.0, "Phone");
    c += "180 404 m 300 404 l S 340 404 m 460 404 l S\n";
    // A paragraph's last words far left of a line, and an item's number far left of another:
    // neither is a label.
    c += &words(72.0, 370.0, 11.0, "complete the schedule and enter the");
    c += "340 364 m 540 364 l S\n";
    c += &words(72.0, 330.0, 11.0, "1");
    c += "180 324 m 300 324 l S\n";
    let mut p = page_with(&c);
    let found = detect(&mut p).found;
    let mut names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "",
            "",
            "",
            "Notes",
            "Organisation",
            "Phone",
            "Visit date",
            "Visitors",
            "Your name"
        ],
        "{found:?}"
    );
    assert!(
        found.iter().all(|f| f.rect[1] > 80.0),
        "a field on the rule: {found:?}"
    );
    for want in [
        [340.0, 372.0, 460.0, 388.0],
        [340.0, 412.0, 540.0, 428.0],
        [180.0, 452.0, 300.0, 468.0],
    ] {
        let at = found.iter().find(|f| near(f.rect, want, 2.0));
        assert!(
            at.is_some_and(|f| f.name.is_empty()),
            "{want:?} in {found:?}"
        );
    }
}

/// A landscape form kept as a portrait page turned a quarter (`/Rotate 90`), drawn turned the
/// other way so it reads upright: found as it is shown.
#[test]
fn a_turned_page_is_read_as_it_is_shown() {
    // Drawn in the landscape page's own points (792 wide, 612 tall, y up).
    let landscape = words(72.0, 500.0, 11.0, "Name:") + "0.75 w 110 498 m 300 498 l S\n";
    let mut p = page_with(&format!("q 0 1 -1 0 612 0 cm {landscape} Q\n"));
    let page = p.page_ids()[0];
    p.doc.get_dictionary_mut(page).unwrap().set("Rotate", 90);
    let found = detect(&mut p).found;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].name, "Name");
    on_line(&found[0], 110.0, 300.0, 114.0);
    p.add_found_fields(&found).unwrap();
    let made = &p.form_fields()[0];
    assert!(
        near(made.widgets[0].bbox, found[0].rect, 0.05),
        "{:?}",
        made.widgets[0].bbox
    );
}

#[test]
fn stopping_finds_nothing_and_changes_nothing() {
    let mut p = form();
    let before = p.snapshot().unwrap();
    let pages_done = std::cell::Cell::new(0);
    let got = p
        .detect_form_fields(&[0], &|| true, &|n| pages_done.set(n))
        .unwrap();
    assert!(got.is_none());
    assert_eq!(pages_done.get(), 0);
    assert_eq!(p.snapshot().unwrap(), before);
    // Stopped after the first page: nothing either.
    let asked = std::cell::Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        asked.get() > 1
    };
    p.insert_blank(1, 612.0, 792.0).unwrap();
    let got = p.detect_form_fields(&[0, 1], &stop, &|_| {}).unwrap();
    assert!(got.is_none());
}

#[test]
fn says_how_many_pages_are_done() {
    let mut p = form();
    p.insert_blank(1, 612.0, 792.0).unwrap();
    let done = std::cell::RefCell::new(Vec::new());
    let got = (p.detect_form_fields(&[0, 1], &|| false, &|n| done.borrow_mut().push(n)))
        .unwrap()
        .unwrap();
    assert_eq!(*done.borrow(), [1, 2]);
    assert_eq!(got.found.len(), 13);
    assert!(got.skipped.is_empty());
    assert!(p.detect_form_fields(&[2], &|| false, &|_| {}).is_err());
}

#[test]
fn an_xfa_only_form_is_refused() {
    let mut p = form();
    let form = p.doc.add_object(dictionary! {
        "Fields" => Vec::<Object>::new(), "XFA" => Object::string_literal("<xdp/>"),
    });
    p.doc.catalog_mut().unwrap().set("AcroForm", form);
    let why = p.detect_form_fields(&[0], &|| false, &|_| {}).unwrap_err();
    assert!(format!("{why:#}").contains("XFA"), "{why:#}");
    let found = vec![FoundField {
        page: 0,
        kind: NewField::Text,
        rect: [10.0, 10.0, 100.0, 30.0],
        label: String::new(),
        name: String::new(),
        multiline: false,
        comb: None,
    }];
    assert!(p.add_found_fields(&found).is_err());
}

/// The flat form as a scanner gives it: drawn at `dpi`, turned `deg` degrees anticlockwise,
/// with specks of dust, its picture stored as `kind`, alone on a Letter page.
fn scanned_form(deg: f32, dpi: f32, kind: Kind) -> Pdf {
    let mut p = page_with(&scans::turned(&form_content(), deg, 612.0, 792.0));
    let img = scans::specked(scans::drawn(&mut p, 0, dpi), 300, 7);
    scans::scan_at(&img, kind, dpi)
}

/// Recognises the text of the scans among `p`'s pages, as Detect fields does first.
fn recognise(p: &mut Pdf) -> Vec<(usize, OcrResult)> {
    let pages: Vec<usize> = (0..p.page_count()).collect();
    let read = p.pages_to_recognise(&pages).unwrap();
    let ocr = Ocr::bundled().unwrap();
    (p.ocr_pages_stoppable(&read, &ocr, &|| false, &|_| {}))
        .unwrap()
        .expect("not stopped")
}

/// Where the middle of `r` (displayed-page points, y down) goes when a Letter page's content is
/// turned `deg` degrees anticlockwise about its middle ([`scans::turned`]).
fn turned_middle(r: [f32; 4], deg: f32) -> (f32, f32) {
    let (s, c) = deg.to_radians().sin_cos();
    let (cx, cy) = (306.0, 396.0);
    let (x, y) = ((r[0] + r[2]) / 2.0 - cx, (r[1] + r[3]) / 2.0 - cy);
    (cx + c * x + s * y, cy - s * x + c * y)
}

/// Each blank found on the flat form is found on the scan of it turned `deg` degrees, but those
/// named in `gone`, named the same, of its kind: a level field about its size, on the blank's
/// middle.
fn finds_the_flat_forms_blanks(scan: &FoundFields, deg: f32, gone: &[&str]) {
    let mut flat = detect(&mut form()).found;
    flat.retain(|f| !gone.contains(&f.name.as_str()));
    let mut names: Vec<&str> = scan.found.iter().map(|f| f.name.as_str()).collect();
    names.sort();
    let mut want: Vec<&str> = flat.iter().map(|f| f.name.as_str()).collect();
    want.sort();
    assert_eq!(names, want);
    for f in &flat {
        let got = named(&scan.found, &f.name);
        let kind = |f: &FoundField| (f.kind, f.multiline, f.comb);
        assert_eq!(kind(got), kind(f), "{}", f.name);
        let (x, y) = turned_middle(f.rect, deg);
        let r = got.rect;
        let (gx, gy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
        assert!(
            (gx - x).abs() <= 3.0 && (gy - y).abs() <= 3.0,
            "{} at {r:?}, its middle not ({x}, {y})",
            f.name
        );
        let size = |r: [f32; 4]| (r[2] - r[0], r[3] - r[1]);
        let ((gw, gh), (w, h)) = (size(r), size(f.rect));
        assert!(
            (gw - w).abs() <= 5.0 && (gh - h).abs() <= 4.0,
            "{} is {gw} x {gh}, not {w} x {h}",
            f.name
        );
    }
}

/// A scanned form, its text not recognised: recognised first, its blanks are found and named
/// as on the form printed, specks of dust and all, kept as a grey JPEG or in black and white.
/// In black and white the light grey area to write the email in is white: nothing shows it.
#[test]
fn a_scanned_form_is_read_once_its_text_is_recognised() {
    for (dpi, kind, gone) in [
        (200.0, Kind::Jpeg, &[][..]),
        (300.0, Kind::Ccitt, &["Email"][..]),
    ] {
        let mut p = scanned_form(0.0, dpi, kind);
        let read = recognise(&mut p);
        assert!(
            matches!(read[..], [(0, OcrResult::Added { .. })]),
            "{read:?}"
        );
        let found = detect(&mut p);
        finds_the_flat_forms_blanks(&found, 0.0, gone);
        assert!(found.tilted.is_empty(), "{:?}", found.tilted);
    }
}

/// A scan tilted a little has its fields found level, each on its blank's middle; tilted 2° or
/// more, the page is said to be, by how much (clockwise positive). Tilted half a degree, its
/// boxes' edges step a row in the picture straightened: still one line each. A small tilted
/// scan without text seeds the fuzz target, straightened and looked at there unread.
#[test]
fn a_tilted_scan_has_its_fields_on_their_blanks() {
    common::seeds::pdf(&scanned_form(1.2, 100.0, Kind::Ccitt));
    for deg in [0.5f32, 1.2, -2.5] {
        let mut p = scanned_form(deg, 200.0, Kind::Jpeg);
        recognise(&mut p);
        let found = detect(&mut p);
        finds_the_flat_forms_blanks(&found, deg, &[]);
        match found.tilted[..] {
            [] => assert!(deg.abs() < 2.0, "{deg}° not said"),
            [(0, a)] => assert!((a + deg).abs() <= 0.3, "said {a}° for {deg}°"),
            _ => panic!("{:?}", found.tilted),
        }
    }
}

/// Detect fields recognises the text of scans that have none: not of a form printed by a
/// computer, a blank page, or a scan whose text is recognised already.
#[test]
fn only_scans_without_text_are_recognised() {
    assert!(form().pages_to_recognise(&[0]).unwrap().is_empty());
    let mut p = scanned_form(0.0, 200.0, Kind::Jpeg);
    p.insert_blank(1, 612.0, 792.0).unwrap();
    assert_eq!(p.pages_to_recognise(&[0, 1]).unwrap(), [0]);
    recognise(&mut p);
    assert!(!p.page_words(0).unwrap().is_empty());
    assert!(p.pages_to_recognise(&[0, 1]).unwrap().is_empty());
    assert!(p.pages_to_recognise(&[2]).is_err());
}

/// Recognising for Detect fields is all or nothing: stopped before it starts, or after the
/// pages are read, nothing is added; how many pages are read is told as they are.
#[test]
fn stopping_recognition_changes_nothing() {
    let mut p = scanned_form(0.0, 200.0, Kind::Jpeg);
    // Its objects: a document put back keeps its highest object number (Pdf::go_back).
    let before = p.doc.objects.clone();
    let ocr = Ocr::bundled().unwrap();
    let got = p.ocr_pages_stoppable(&[0], &ocr, &|| true, &|_| {});
    assert!(got.unwrap().is_none());
    assert_eq!(p.doc.objects, before);
    let read = std::cell::Cell::new(0);
    let got = p.ocr_pages_stoppable(&[0], &ocr, &|| read.get() > 0, &|n| read.set(n));
    assert!(got.unwrap().is_none());
    assert_eq!(read.get(), 1);
    assert_eq!(p.doc.objects, before);
    assert!(p.page_words(0).unwrap().is_empty());
}

/// qpdf reads the fields made as the form's, its check finds nothing wrong, and Poppler draws
/// them.
#[test]
#[ignore = "runs qpdf and pdftoppm"]
fn cross_check_detected_fields_with_qpdf_and_poppler() {
    let mut p = form();
    let found = detect(&mut p).found;
    p.add_found_fields(&found).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let fields = tools::qpdf_fields(&bytes);
    let mut got: Vec<(&str, &str)> = (fields.iter())
        .map(|(n, k, _, page)| {
            assert_eq!(*page, 1);
            (n.as_str(), k.as_str())
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("Comments", "/Tx"),
            ("Date", "/Tx"),
            ("Email", "/Tx"),
            ("First name", "/Tx"),
            ("Last name", "/Tx"),
            ("Lump sum", "/Btn"),
            ("Name", "/Tx"),
            ("Other", "/Btn"),
            ("Phone", "/Tx"),
            ("Postal code", "/Tx"),
            ("Salary", "/Btn"),
            ("Signature of applicant", "/Sig"),
            ("Total contributions", "/Tx"),
        ]
    );
    let checked = tools::run("qpdf", &["--check", "{}"], &bytes);
    assert!(
        checked.contains("No syntax or stream encoding errors"),
        "{checked}"
    );
    // Filled in and drawn by Poppler: the postal code's characters land in its boxes.
    let mut p = Pdf::from_bytes(&bytes, None).unwrap();
    p.set_field("Postal code", FieldValue::Text("WWWWWW".into()))
        .unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let img = tools::pdftoppm(&bytes);
    let scale = img.width as f32 / 612.0;
    // Ink in the middle of each of the six boxes.
    for i in 0..6 {
        let (x0, x1) = (
            140.0 + 14.0 * i as f32 + 3.0,
            140.0 + 14.0 * i as f32 + 11.0,
        );
        let mut ink = 0;
        for y in (264.0 * scale) as usize..(274.0 * scale) as usize {
            for x in (x0 * scale) as usize..(x1 * scale) as usize {
                let k = 3 * (y * img.width + x);
                ink += usize::from(img.rgb[k] < 128);
            }
        }
        assert!(ink > 0, "box {i} is empty");
    }
}

/// A tilted scan recognised and detected: qpdf reads the fields made as the form's, named as
/// on the form printed by a computer, its check finds nothing wrong, and Poppler reads the
/// text recognised.
#[test]
#[ignore = "runs qpdf and pdftotext"]
fn cross_check_a_detected_scan_with_qpdf_and_poppler() {
    let mut p = scanned_form(1.2, 200.0, Kind::Jpeg);
    recognise(&mut p);
    let found = detect(&mut p).found;
    p.add_found_fields(&found).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let mut names: Vec<String> = (tools::qpdf_fields(&bytes).into_iter())
        .map(|(n, _, _, page)| {
            assert_eq!(page, 1);
            n
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Comments",
            "Date",
            "Email",
            "First name",
            "Last name",
            "Lump sum",
            "Name",
            "Other",
            "Phone",
            "Postal code",
            "Salary",
            "Signature of applicant",
            "Total contributions",
        ]
    );
    let checked = tools::run("qpdf", &["--check", "{}"], &bytes);
    assert!(
        checked.contains("No syntax or stream encoding errors"),
        "{checked}"
    );
    let text = tools::pdftotext(&bytes);
    let read = [
        "Postal code",
        "Signature of applicant",
        "Total contributions",
    ];
    for words in read {
        assert!(text.contains(words), "{words} not read:\n{text}");
    }
}

/// A field a real form's makers put on a page: what detection is measured against.
struct Made {
    page: usize,
    rect: [f32; 4],
    /// A checkbox or radio button.
    tick: bool,
    name: String,
    /// The page draws something there: a line under it, a box round it, or shading.
    drawn: bool,
}

/// The fields of `p`, each widget shown on screen, push buttons left out (they aren't found).
fn made_in(p: &Pdf) -> Vec<Made> {
    let mut out = Vec::new();
    for f in p.every_form_field() {
        let tick = match f.kind {
            FieldKind::Button => continue,
            FieldKind::Check | FieldKind::Radio => true,
            _ => false,
        };
        for w in f.widgets.iter().filter(|w| w.on_screen()) {
            if w.bbox[2] - w.bbox[0] < 2.0 || w.bbox[3] - w.bbox[1] < 2.0 {
                continue;
            }
            out.push(Made {
                page: w.page,
                rect: w.bbox,
                tick,
                name: f.tooltip.clone().unwrap_or_else(|| f.name.clone()),
                drawn: false,
            });
        }
    }
    out
}

/// Takes every widget off the pages of `p`, and its form: the page as it is printed blank.
fn take_fields_off(p: &mut Pdf) {
    for id in p.page_ids() {
        let annots = (p.doc.get_dictionary(id).ok())
            .and_then(|d| d.get(b"Annots").ok().cloned())
            .and_then(|a| p.doc.dereference(&a).ok().map(|(_, o)| o.clone()))
            .and_then(|a| a.as_array().ok().cloned())
            .unwrap_or_default();
        let kept: Vec<Object> = (annots.into_iter())
            .filter(|a| {
                let sub = (a.as_reference().ok())
                    .and_then(|r| p.doc.get_dictionary(r).ok())
                    .and_then(|d| d.get(b"Subtype").ok())
                    .and_then(|s| s.as_name().ok());
                sub != Some(b"Widget".as_slice())
            })
            .collect();
        p.doc.get_dictionary_mut(id).unwrap().set("Annots", kept);
    }
    if let Ok(c) = p.doc.catalog_mut() {
        c.remove(b"AcroForm");
    }
}

/// Marks each of `made` that the page draws something for, as Poppler draws the page: ink
/// along most of a line just under it, or along three of its sides, or shading in it.
fn mark_drawn(bytes: &[u8], made: &mut [Made], pages: usize) {
    for page in 0..pages {
        if !made.iter().any(|m| m.page == page) {
            continue;
        }
        let img = tools::pdftoppm_page(bytes, page + 1);
        let lum = |x: usize, y: usize| {
            let k = 3 * (y * img.width + x);
            (img.rgb[k] as u32 * 299 + img.rgb[k + 1] as u32 * 587 + img.rgb[k + 2] as u32 * 114)
                / 1000
        };
        let clamp = |v: f32, n: usize| (v.round().max(0.0) as usize).min(n.saturating_sub(1));
        // Of the columns x0..x1, how many have ink between rows y0 and y1, as a share.
        let row_ink = |x0: f32, x1: f32, y0: f32, y1: f32| {
            let (a, b) = (clamp(x0, img.width), clamp(x1, img.width));
            let (c, d) = (clamp(y0, img.height), clamp(y1, img.height));
            let n = (a..=b)
                .filter(|&x| (c..=d).any(|y| lum(x, y) < 200))
                .count();
            n as f32 / (b + 1 - a).max(1) as f32
        };
        let col_ink = |y0: f32, y1: f32, x0: f32, x1: f32| {
            let (a, b) = (clamp(y0, img.height), clamp(y1, img.height));
            let (c, d) = (clamp(x0, img.width), clamp(x1, img.width));
            let n = (a..=b)
                .filter(|&y| (c..=d).any(|x| lum(x, y) < 200))
                .count();
            n as f32 / (b + 1 - a).max(1) as f32
        };
        for m in made.iter_mut().filter(|m| m.page == page) {
            let r = m.rect;
            let near = 4.0;
            let under = row_ink(r[0], r[2], r[3] - 3.0, r[3] + near) >= 0.6;
            let sides = [
                row_ink(r[0], r[2], r[1] - near, r[1] + 2.0) >= 0.6,
                under,
                col_ink(r[1], r[3], r[0] - near, r[0] + 2.0) >= 0.6,
                col_ink(r[1], r[3], r[2] - 2.0, r[2] + near) >= 0.6,
            ];
            let (a, b) = (clamp(r[0] + 1.0, img.width), clamp(r[2] - 1.0, img.width));
            let (c, d) = (clamp(r[1] + 1.0, img.height), clamp(r[3] - 1.0, img.height));
            let (mut sum, mut n) = (0u64, 0u64);
            for y in c..=d {
                for x in a..=b {
                    sum += lum(x, y) as u64;
                    n += 1;
                }
            }
            let shaded = n > 0 && sum / n < 243;
            m.drawn = under || sides.iter().filter(|&&s| s).count() >= 3 || shaded;
        }
    }
}

fn iou(a: [f32; 4], b: [f32; 4]) -> f32 {
    let i = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let area = |r: [f32; 4]| (r[2] - r[0]) * (r[3] - r[1]);
    i / (area(a) + area(b) - i).max(f32::EPSILON)
}

/// Pairs of `made` and `found` of one kind (a tick box, or a field holding text) on one page
/// whose boxes overlap by `least` of their union or more, each once, the closest first.
fn pairs(made: &[Made], found: &[FoundField], least: f32) -> Vec<(usize, usize, f32)> {
    let mut all = Vec::new();
    for (i, m) in made.iter().enumerate() {
        for (j, f) in found.iter().enumerate() {
            let tick = f.kind == NewField::Checkbox;
            if f.page == m.page && tick == m.tick {
                let o = iou(m.rect, f.rect);
                if o >= least {
                    all.push((i, j, o));
                }
            }
        }
    }
    all.sort_by(|a, b| b.2.total_cmp(&a.2));
    let (mut used_m, mut used_f) = (vec![false; made.len()], vec![false; found.len()]);
    let mut out = Vec::new();
    for (i, j, o) in all {
        if !used_m[i] && !used_f[j] {
            (used_m[i], used_f[j]) = (true, true);
            out.push((i, j, o));
        }
    }
    out
}

/// Detection measured on real forms (#234): each fillable form in the folder `DETECT_FORMS`
/// with its fields taken off, its blanks found, and what was found set against where the
/// form's makers put fields: how many of theirs were found (of all, and of those the page
/// draws something for, as Poppler draws it), and how many of those found were theirs. A
/// field found matches one of theirs of its kind whose box it overlaps by half their union or
/// more. Each form's figures, and the pairs for checking names by hand, go to `DETECT_OUT`
/// (JSON lines) when it is set, and each form without its fields to the folder `DETECT_BLANKS`.
/// With `DETECT_SCAN` (`jpeg` or `bw`), each page is first printed by Poppler as a scan, in
/// grey at 200 dpi kept as JPEG or in black and white at 300 dpi kept as CCITT group 4,
/// turned 0.3° to 1.5° one way or the other and specked, and its text recognised; their
/// fields' middles turn with it, as each field found is level on its blank's middle. Each page
/// scanned, with the fields found on it, goes to the folder `DETECT_SCANS` when it is set, and
/// `DETECT_TILT` (degrees, anticlockwise) turns every page the same, to look at one case.
/// A measurement, not pass or fail.
#[test]
#[ignore = "reads forms that aren't committed (DETECT_FORMS), runs pdftoppm"]
fn measure_on_fillable_forms_with_their_fields_taken_off() {
    use std::io::Write;
    let dir = std::env::var("DETECT_FORMS").expect("DETECT_FORMS: a folder of fillable forms");
    let scan = std::env::var("DETECT_SCAN").ok().map(|s| match s.as_str() {
        "jpeg" => (Kind::Jpeg, 200),
        "bw" => (Kind::Ccitt, 300),
        _ => panic!("DETECT_SCAN: jpeg or bw, not {s}"),
    });
    let ocr = scan.map(|_| Ocr::bundled().unwrap());
    let one_tilt = (std::env::var("DETECT_TILT").ok()).map(|t| t.parse::<f32>().unwrap());
    let mut reading = std::time::Duration::ZERO;
    let mut files: Vec<std::path::PathBuf> = (std::fs::read_dir(&dir).unwrap())
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")))
        .collect();
    files.sort();
    let mut out = std::env::var("DETECT_OUT")
        .ok()
        .map(|p| std::fs::File::create(p).unwrap());
    // made, drawn, found, matched, matched of the drawn, ticks made, ticks matched
    let mut sum = [0usize; 7];
    let mut time = std::time::Duration::ZERO;
    let mut pages_read = 0;
    for (n, file) in files.into_iter().enumerate() {
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        let bytes = std::fs::read(&file).unwrap();
        let mut p = match Pdf::from_bytes(&bytes, None) {
            Ok(p) => p,
            Err(e) => {
                println!("{name}: not read ({e:#})");
                continue;
            }
        };
        if p.xfa_only() {
            println!("{name}: XFA only");
            continue;
        }
        let mut made = made_in(&p);
        if made.is_empty() {
            println!("{name}: no fields");
            continue;
        }
        take_fields_off(&mut p);
        let blank = p.snapshot().unwrap();
        if let Ok(d) = std::env::var("DETECT_BLANKS") {
            std::fs::write(std::path::Path::new(&d).join(&name), &blank).unwrap();
        }
        let pages = p.page_count();
        mark_drawn(&blank, &mut made, pages);
        let all: Vec<usize> = (0..pages).collect();
        let started = std::time::Instant::now();
        // The pages recognition turned upright, and how far.
        let mut turned = Vec::new();
        let found = match (scan, &ocr) {
            (Some((kind, dpi)), Some(ocr)) => {
                let mut found = FoundFields::default();
                for page in 0..pages {
                    // Tilted the same each run: 0.3° to 1.5°, one way then the other.
                    let k = 7 * n + page;
                    let way = if k % 2 == 0 { 1.0 } else { -1.0 };
                    let deg = one_tilt.unwrap_or((0.3 + 0.1 * ((5 * k) % 13) as f32) * way);
                    let img = tools::pdftoppm_page_at(&blank, page + 1, dpi);
                    let (w, h) = (img.width as u32, img.height as u32);
                    let grey = image::GrayImage::from_fn(w, h, |x, y| {
                        let k = 3 * (y as usize * img.width + x as usize);
                        let rgb = [img.rgb[k], img.rgb[k + 1], img.rgb[k + 2]];
                        let [r, g, b] = rgb.map(u32::from);
                        image::Luma([((r * 299 + g * 587 + b * 114) / 1000) as u8])
                    });
                    let grey = scans::specked(scans::tilted(&grey, deg), 150, k as u64 + 1);
                    let mut s = scans::scan_at(&grey, kind, dpi as f32);
                    let read = std::time::Instant::now();
                    for (_, r) in s.ocr_pages(&[0], ocr).unwrap() {
                        match r {
                            OcrResult::Added { turned: t, .. } if t != 0 => turned.push((page, t)),
                            _ => {}
                        }
                    }
                    reading += read.elapsed();
                    let one = (s.detect_form_fields(&[0], &|| false, &|_| {}))
                        .unwrap()
                        .unwrap();
                    if let Ok(d) = std::env::var("DETECT_SCANS") {
                        let mut kept = s.clone();
                        kept.add_found_fields(&one.found).unwrap();
                        let file = format!("{name}-{}.pdf", page + 1);
                        let path = std::path::Path::new(&d).join(file);
                        std::fs::write(path, kept.snapshot().unwrap()).unwrap();
                    }
                    let on_page = |f: FoundField| FoundField { page, ..f };
                    found.found.extend(one.found.into_iter().map(on_page));
                    let skipped = one.skipped.into_iter().map(|s| (page, s.1));
                    found.skipped.extend(skipped);
                    let tilted = one.tilted.into_iter().map(|t| (page, t.1));
                    found.tilted.extend(tilted);
                    // Theirs turned with the page, each level on its middle.
                    let to_points = 72.0 / dpi as f32;
                    let (w, h) = (w as f32 * to_points, h as f32 * to_points);
                    for m in made.iter_mut().filter(|m| m.page == page) {
                        let r = m.rect;
                        let middle = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
                        let (x, y) = scans::tilted_point(middle, deg, w, h);
                        let (hw, hh) = ((r[2] - r[0]) / 2.0, (r[3] - r[1]) / 2.0);
                        m.rect = [x - hw, y - hh, x + hw, y + hh];
                    }
                }
                found
            }
            _ => (p.detect_form_fields(&all, &|| false, &|_| {}))
                .unwrap()
                .unwrap(),
        };
        time += started.elapsed();
        pages_read += pages;
        let paired = pairs(&made, &found.found, 0.5);
        let drawn = made.iter().filter(|m| m.drawn).count();
        let matched_drawn = paired.iter().filter(|(i, _, _)| made[*i].drawn).count();
        let ticks = made.iter().filter(|m| m.tick).count();
        let ticks_matched = paired.iter().filter(|(i, _, _)| made[*i].tick).count();
        let row = [
            made.len(),
            drawn,
            found.found.len(),
            paired.len(),
            matched_drawn,
            ticks,
            ticks_matched,
        ];
        for (s, r) in sum.iter_mut().zip(row) {
            *s += r;
        }
        println!(
            "{name}: made {} (drawn {drawn}), found {}, matched {} (of the drawn {matched_drawn}), ticks {ticks_matched}/{ticks}, skipped {:?}, tilted {:?}, turned {turned:?}",
            made.len(),
            found.found.len(),
            paired.len(),
            found.skipped,
            found.tilted
        );
        if let Some(o) = out.as_mut() {
            let names: Vec<serde_json::Value> = (paired.iter())
                .map(|&(i, j, _)| serde_json::json!([made[i].name, found.found[j].name]))
                .collect();
            let missed: Vec<serde_json::Value> = (made.iter().enumerate())
                .filter(|(i, m)| m.drawn && !paired.iter().any(|p| p.0 == *i))
                .map(|(_, m)| serde_json::json!([m.page, m.rect, m.tick, m.name]))
                .collect();
            let wrong: Vec<serde_json::Value> = (found.found.iter().enumerate())
                .filter(|(j, _)| !paired.iter().any(|p| p.1 == *j))
                .map(|(_, f)| serde_json::json!([f.page, f.rect, format!("{:?}", f.kind), f.name]))
                .collect();
            let right: Vec<serde_json::Value> = (paired.iter())
                .map(|&(i, j, _)| {
                    let f = &found.found[j];
                    let kind = format!("{:?}", f.kind);
                    serde_json::json!([f.page, f.rect, kind, f.name, made[i].rect])
                })
                .collect();
            let line = serde_json::json!({
                "form": name, "pages": pages, "made": made.len(), "drawn": drawn,
                "found": found.found.len(), "matched": paired.len(),
                "matched_drawn": matched_drawn, "ticks": ticks, "ticks_matched": ticks_matched,
                "names": names, "missed": missed, "wrong": wrong, "right": right,
            });
            writeln!(o, "{line}").unwrap();
        }
    }
    let share = |a: usize, b: usize| 100.0 * a as f32 / b.max(1) as f32;
    println!(
        "ALL: made {} (drawn {}), found {}, matched {} (of the drawn {}); found of the drawn {:.1}%, of all {:.1}%; right {:.1}%; ticks {}/{}; {} pages in {:.1} s",
        sum[0],
        sum[1],
        sum[2],
        sum[3],
        sum[4],
        share(sum[4], sum[1]),
        share(sum[3], sum[0]),
        share(sum[3], sum[2]),
        sum[6],
        sum[5],
        pages_read,
        time.as_secs_f32()
    );
    if scan.is_some() {
        println!("of which recognising {:.1} s", reading.as_secs_f32());
    }
}

/// Fields detected on real scans, for looking at by hand (#234): each PDF in the folder
/// `DETECT_LOOK` has its scans' text recognised, as Detect fields does first, and its fields
/// detected and added, and goes to the folder `DETECT_SCANS` under its own name; each field
/// found (page, box in displayed-page points, kind, name) goes to `DETECT_OUT` (JSON lines)
/// when it is set. Not pass or fail.
#[test]
#[ignore = "reads scans that aren't committed (DETECT_LOOK)"]
fn look_at_fields_detected_on_scans() {
    use std::io::Write;
    let dir = std::env::var("DETECT_LOOK").expect("DETECT_LOOK: a folder of scans");
    let kept = std::env::var("DETECT_SCANS").expect("DETECT_SCANS: a folder for them");
    let mut out = std::env::var("DETECT_OUT")
        .ok()
        .map(|p| std::fs::File::create(p).unwrap());
    let mut files: Vec<std::path::PathBuf> = (std::fs::read_dir(&dir).unwrap())
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")))
        .collect();
    files.sort();
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        let mut p = Pdf::from_bytes(&std::fs::read(&file).unwrap(), None).unwrap();
        let read = recognise(&mut p);
        let all: Vec<usize> = (0..p.page_count()).collect();
        let found = (p.detect_form_fields(&all, &|| false, &|_| {}))
            .unwrap()
            .unwrap();
        p.add_found_fields(&found.found).unwrap();
        let path = std::path::Path::new(&kept).join(&name);
        std::fs::write(path, p.snapshot().unwrap()).unwrap();
        let ticks = (found.found.iter())
            .filter(|f| f.kind == NewField::Checkbox)
            .count();
        println!(
            "{name}: {} pages read, {} found ({ticks} tick boxes), skipped {:?}, tilted {:?}",
            read.len(),
            found.found.len(),
            found.skipped,
            found.tilted
        );
        if let Some(o) = out.as_mut() {
            let fields: Vec<serde_json::Value> = (found.found.iter())
                .map(|f| serde_json::json!([f.page, f.rect, format!("{:?}", f.kind), f.name]))
                .collect();
            let line = serde_json::json!({ "form": name, "found": fields });
            writeln!(o, "{line}").unwrap();
        }
    }
}
