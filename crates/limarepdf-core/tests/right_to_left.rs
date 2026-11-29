//! Right-to-left text as LibreOffice writes it (#228): in visual order, left to right, each
//! dotted Arabic letter drawn as a dot (a code with no ToUnicode entry) and a dotless base
//! the ToUnicode map reads as the whole letter, both in a stretch whose attached text
//! (`/ActualText`) is the letter. Reading takes the attached text in their place and the
//! words right to left, so the page reads, searches and highlights in logical order.

use limarepdf_core::{ObjectKind, Pdf};
use lopdf::{dictionary, Dictionary, Object, Stream};
use std::fmt::Write;

/// The font's codes: 1 the dot, then the letters ب ي ت ك ر, the space, 1, the comma and 0.
const LETTERS: [(u8, char); 9] = [
    (2, 'ب'),
    (3, 'ي'),
    (4, 'ت'),
    (5, 'ك'),
    (6, 'ر'),
    (7, ' '),
    (8, '1'),
    (9, ','),
    (10, '0'),
];

/// "بيت كبير" (a big house) at 12 points, baseline at y 100: كبير drawn first, ر ي ب ك
/// from x 100 to 124, then the space to 127 and ت ي ب to 145. Each dotted letter's dot is
/// drawn first, a point into its base and off the baseline, as LibreOffice places it.
const HOUSE: &str = "BT /F1 12 Tf \
    1 0 0 1 100 100 Tm <06> Tj \
    /Span <</ActualText <FEFF064A>>> BDC 1 0 0 1 107 98 Tm <01> Tj 1 0 0 1 106 100 Tm <03> Tj EMC \
    /Span <</ActualText <FEFF0628>>> BDC 1 0 0 1 113 98 Tm <01> Tj 1 0 0 1 112 100 Tm <02> Tj EMC \
    1 0 0 1 118 100 Tm <05> Tj \
    1 0 0 1 124 100 Tm <07> Tj \
    /Span <</ActualText <FEFF062A>>> BDC 1 0 0 1 128 102 Tm <01> Tj 1 0 0 1 127 100 Tm <04> Tj EMC \
    /Span <</ActualText <FEFF064A>>> BDC 1 0 0 1 134 98 Tm <01> Tj 1 0 0 1 133 100 Tm <03> Tj EMC \
    /Span <</ActualText <FEFF0628>>> BDC 1 0 0 1 140 98 Tm <01> Tj 1 0 0 1 139 100 Tm <02> Tj EMC \
    ET";

/// "بيت 1,000" (a house, 1,000) as [`HOUSE`] draws it: the number on the left, its digits
/// left to right from x 100 to 127, then the space to 130 and ت ي ب to 148.
const PRICE: &str = "BT /F1 12 Tf \
    1 0 0 1 100 100 Tm <08090A0A0A> Tj \
    1 0 0 1 127 100 Tm <07> Tj \
    /Span <</ActualText <FEFF062A>>> BDC 1 0 0 1 131 102 Tm <01> Tj 1 0 0 1 130 100 Tm <04> Tj EMC \
    /Span <</ActualText <FEFF064A>>> BDC 1 0 0 1 137 98 Tm <01> Tj 1 0 0 1 136 100 Tm <03> Tj EMC \
    /Span <</ActualText <FEFF0628>>> BDC 1 0 0 1 143 98 Tm <01> Tj 1 0 0 1 142 100 Tm <02> Tj EMC \
    ET";

/// A ToUnicode map reading one-byte `codes` as their characters.
fn to_unicode(codes: &[(u8, char)]) -> Stream {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<00> <FF>\nendcodespacerange\n",
    );
    let _ = writeln!(s, "{} beginbfchar", codes.len());
    for (code, c) in codes {
        let _ = writeln!(s, "<{code:02X}> <{:04X}>", u32::from(*c));
    }
    s.push_str("endbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    Stream::new(Dictionary::new(), s.into_bytes())
}

/// A 300 by 200 point page drawing `content` in `/F1`: a TrueType font with no program,
/// its letters and digits 500 units wide, the dot none, the space and the comma 250.
fn make(content: &str) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    let map = p.doc.add_object(to_unicode(&LETTERS));
    let widths: Vec<Object> = [0, 500, 500, 500, 500, 500, 250, 500, 250, 500]
        .into_iter()
        .map(Object::Integer)
        .collect();
    let font = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "LimareArabic",
        "FirstChar" => 1, "LastChar" => 10, "Widths" => widths, "ToUnicode" => map,
    });
    let s = p
        .doc
        .add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set(
        "Resources",
        dictionary! { "Font" => dictionary! { "F1" => font } },
    );
    p
}

/// Where the boxes of the one match of `query` on page 0 reach, from left to right: one
/// box a piece, and each letter here is placed by itself.
fn across(p: &Pdf, query: &str) -> (f32, f32) {
    let found = p.find_text_matches(0, query).unwrap();
    assert_eq!(found.len(), 1, "{query}: {found:?}");
    let boxes = &found[0];
    let left = boxes.iter().map(|b| b[0]).fold(f32::INFINITY, f32::min);
    let right = boxes.iter().map(|b| b[2]).fold(f32::NEG_INFINITY, f32::max);
    (left, right)
}

/// Whether both ends of `got` are within half a point of `want`'s.
fn near(got: (f32, f32), want: (f32, f32)) -> bool {
    (got.0 - want.0).abs() < 0.5 && (got.1 - want.1).abs() < 0.5
}

#[test]
fn the_page_reads_in_logical_order_with_whole_letters() {
    let p = make(HOUSE);
    assert_eq!(p.page_text(0), "بيت كبير");
}

/// The line edits as drawn: its letters as the shows draw them, dots and all.
#[test]
fn the_line_keeps_its_letters_as_drawn() {
    let p = make(HOUSE);
    let objs = p.page_objects(0).unwrap();
    let texts: Vec<_> = (objs.iter())
        .filter(|o| o.kind == ObjectKind::Text)
        .filter_map(|o| o.text.as_deref())
        .collect();
    assert_eq!(texts, ["ر\u{FFFD}ي\u{FFFD}بك \u{FFFD}ت\u{FFFD}ي\u{FFFD}ب"]);
}

/// Each word is found once, and its box covers its letters, bases and dots alike: كبير from
/// x 100 to 124, بيت from 127 to 145, its last letter's base past its dot.
#[test]
fn search_finds_each_word_with_a_box_over_its_letters() {
    let p = make(HOUSE);
    for (word, want) in [("كبير", (100.0, 124.0)), ("بيت", (127.0, 145.0))] {
        assert_eq!(p.search(word).unwrap().len(), 1, "{word}");
        let got = across(&p, word);
        assert!(near(got, want), "{word}: {got:?}");
    }
    assert_eq!(p.search("بيت كبير").unwrap().len(), 1);
}

/// A number in right-to-left text reads as it is drawn, its separator and all.
#[test]
fn a_number_keeps_its_digits_in_order() {
    let p = make(PRICE);
    assert_eq!(p.page_text(0), "بيت 1,000");
    for (word, want) in [("1,000", (100.0, 127.0)), ("بيت", (130.0, 148.0))] {
        let got = across(&p, word);
        assert!(near(got, want), "{word}: {got:?}");
    }
}
