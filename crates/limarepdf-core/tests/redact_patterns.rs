//! Text found by its form to redact (#254): the built-in kinds, shapes and regular
//! expressions, searched for as words are ([`Pdf::search_query`]), across a page break too,
//! and marked and removed.

use crate::common;

use common::saved::Saved;
use limarepdf_core::{Pattern, PatternKind, Pdf, Query};
use lopdf::{dictionary, Dictionary, Object, Stream};

/// A document with one 400×200 pt page per entry, each drawing that content with `/F1`
/// (Helvetica, no widths in the file).
fn make(pages: &[&str]) -> Pdf {
    let mut p = Pdf::new();
    for i in 0..pages.len() {
        p.insert_blank(i, 400.0, 200.0).unwrap();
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

const LETTER: &str = "BT /F1 11 Tf 20 150 Td (Call 613-555-0123 or mail sam@example.com) Tj \
                      0 -20 Td (Seen 26/12/2026, card 4111 1111 1111 1111, SIN 130 692 544.) Tj ET";

fn kinds(k: &[PatternKind]) -> Query {
    Query::patterns(k.iter().map(|&k| Pattern::Kind(k)).collect())
}

/// What a search for `q` finds, as the snippets show it.
fn found(p: &Pdf, q: &Query) -> Vec<String> {
    (p.search_query(q).unwrap().into_iter())
        .map(|h| h.snippet.found)
        .collect()
}

/// Keeps `p`'s text, pages one after the other, as a seed for the `patterns` fuzz target,
/// as it reads one: `pick` (which kinds, and whether `source` is a shape or an expression),
/// `source`, a zero byte, then the text.
fn seed(p: &Pdf, pick: u8, source: &str) {
    let pages: Vec<String> = (0..p.page_count()).map(|i| p.page_text(i)).collect();
    let text = pages.join(" ");
    let bytes = [&[pick], source.as_bytes(), &[0], text.as_bytes()].concat();
    common::seeds::seed("patterns", &bytes);
}

#[test]
fn each_kind_finds_its_text_on_the_page() {
    let p = make(&[LETTER]);
    seed(&p, 0x1f, "");
    let all = kinds(&PatternKind::ALL);
    assert_eq!(
        found(&p, &all),
        [
            "613-555-0123",
            "sam@example.com",
            "26/12/2026",
            "4111 1111 1111 1111",
            "130 692 544"
        ]
    );
    let email = kinds(&[PatternKind::Email]);
    assert_eq!(found(&p, &email), ["sam@example.com"]);
    assert_eq!(found(&p, &kinds(&[PatternKind::Identity])), ["130 692 544"]);
    // Each match is boxed where it is drawn.
    for h in p.search_query(&all).unwrap() {
        assert!(!h.boxes.is_empty() && h.boxes.iter().all(|(page, _)| *page == 0));
    }
}

#[test]
fn shapes_and_expressions_find_what_they_describe() {
    let p = make(&["BT /F1 12 Tf 20 150 Td (Plates AB-1234 and cd-5678; file X-99-Q) Tj ET"]);
    seed(&p, 0x20, "@@-####");
    seed(&p, 0x40, r"X-\d+-[A-Z]");
    let shape = Query::patterns(vec![Pattern::shape("@@-####").unwrap()]);
    assert_eq!(found(&p, &shape), ["AB-1234", "cd-5678"]);
    let expr = Query::patterns(vec![Pattern::regex(r"X-\d+-[A-Z]").unwrap()]);
    assert_eq!(found(&p, &expr), ["X-99-Q"]);
    // Several at once, in the order they are on the page.
    let both = Query::patterns(vec![
        Pattern::regex(r"X-\d+-[A-Z]").unwrap(),
        Pattern::shape("@@-####").unwrap(),
    ]);
    assert_eq!(found(&p, &both), ["AB-1234", "cd-5678", "X-99-Q"]);
}

#[test]
fn a_number_running_on_to_the_next_page_is_found_whole() {
    let p = make(&[
        "BT /F1 12 Tf 20 30 Td (Please call 613 555) Tj ET",
        "BT /F1 12 Tf 20 170 Td (0123 today) Tj ET",
    ]);
    // Looked for in the middle, as a page is with the next page's start after it.
    seed(&p, 0x81, "");
    let hits = p.search_query(&kinds(&[PatternKind::Phone])).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].page, 0);
    assert_eq!(hits[0].snippet.found, "613 555 0123");
    let pages: Vec<usize> = hits[0].boxes.iter().map(|(p, _)| *p).collect();
    assert!(pages.contains(&0) && pages.contains(&1), "{pages:?}");
}

#[test]
fn matches_are_marked_and_removed_and_the_rest_stays() {
    let mut p = make(&[LETTER]);
    let q = kinds(&[PatternKind::Phone, PatternKind::Card]);
    let marks = p.find_redaction_marks_of(&q).unwrap();
    assert_eq!(marks.len(), 2, "{marks:?}");
    let rep = p.redact(&marks).unwrap();
    assert!(rep.left.is_empty(), "{:?}", rep.left);
    let text = p.page_text(0);
    let gone = !text.contains("613-555") && !text.contains("4111");
    let kept = text.contains("sam@example.com") && text.contains("26/12/2026");
    assert!(gone && kept, "{text}");
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["613-555-0123", "4111 1111"]);
    saved.assert_kept(&["sam@example.com"]);
}

#[test]
fn no_patterns_find_nothing() {
    let p = make(&[LETTER]);
    let none = Query::patterns(Vec::new());
    assert!(none.is_empty());
    assert!(p.search_query(&none).unwrap().is_empty());
    assert!(p.find_redaction_marks_of(&none).unwrap().is_empty());
}
