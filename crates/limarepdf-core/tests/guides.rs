//! Guides (#242) kept with the document: saved and opened again, going with a page
//! extracted or inserted, and taken away by Remove hidden data's private data.

use crate::common::saved::Saved;
use limarepdf_core::{Guide, Hidden, Pdf};

fn up(at: f32) -> Guide {
    Guide { upright: true, at }
}

fn level(at: f32) -> Guide {
    Guide { upright: false, at }
}

/// Two Letter pages, the second with two guides.
fn with_guides() -> Pdf {
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    pdf.insert_blank(1, 612.0, 792.0).unwrap();
    pdf.set_guides(1, &[up(72.0), level(144.5)]).unwrap();
    pdf
}

#[test]
fn guides_are_saved_and_opened_again() {
    let mut pdf = with_guides();
    let saved = Saved::of(&mut pdf);
    let again = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert!(again.guides(0).unwrap().is_empty());
    assert_eq!(again.guides(1).unwrap(), [up(72.0), level(144.5)]);
    assert_eq!(again.pages_with_guides(), [1]);
}

/// A page extracted, or inserted into another document, takes its guides with it; the
/// other pages keep none.
#[test]
fn guides_go_with_a_page_extracted_or_inserted() {
    let pdf = with_guides();
    let part = pdf.extract(&[1]).unwrap();
    assert_eq!(part.guides(0).unwrap(), [up(72.0), level(144.5)]);
    let mut other = Pdf::new();
    other.insert_blank(0, 595.0, 842.0).unwrap();
    other.insert_pages(0, vec![part]).unwrap();
    assert_eq!(other.page_count(), 2);
    assert_eq!(other.guides(0).unwrap(), [up(72.0), level(144.5)]);
    assert!(other.guides(1).unwrap().is_empty());
}

/// Remove hidden data's private data takes them away; removing other kinds leaves them.
#[test]
fn remove_hidden_data_takes_them_away() {
    let mut pdf = with_guides();
    pdf.remove_hidden(&[Hidden::Metadata]).unwrap();
    assert_eq!(pdf.guides(1).unwrap(), [up(72.0), level(144.5)]);
    pdf.remove_hidden(&[Hidden::PrivateData]).unwrap();
    assert!(pdf.guides(1).unwrap().is_empty());
    let saved = Saved::of(&mut pdf);
    saved.assert_gone(&["Guides"]);
}
