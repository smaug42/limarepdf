//! LimarePDF's own data on a page, or on an annotation: ISO 32000's page-piece dictionary,
//! `/PieceInfo /LimarePDF`, whose `/Private` holds each kind under a key of its own (a page's
//! `/Frames`, the frames of the paragraphs LimarePDF set, [`crate::para_frames`]; its
//! `/Guides`, the guides, [`crate::guides`]; an annotation's `/Shape`, what a turned rectangle
//! or ellipse is, [`crate::annot_turn`]), with the date of its change, and on a page the
//! page's, the standard asks for beside it (an annotation dates its own changes, `/M`). Other
//! apps leave it alone, and their own entries in the page-piece dictionary stay as they are.
//! Remove hidden data's private data takes it away.

use crate::{Pdf, Result};
use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};

/// LimarePDF's key in the page's `/PieceInfo`.
const KEY: &[u8] = b"LimarePDF";

/// The dictionary `o` is or refers to in `doc`.
fn dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    doc.dereference(o).ok()?.1.as_dict().ok()
}

/// A copy of the dictionary `o` is or refers to in `doc`, empty where there is none.
fn owned(doc: &Document, o: Option<&Object>) -> Dictionary {
    (o.and_then(|o| dict(doc, o)).cloned()).unwrap_or_default()
}

impl Pdf {
    /// What LimarePDF keeps on page `page` under `key`, the object referred to where it is a
    /// reference; `None` where it is missing or a dictionary on the way to it isn't one.
    pub(crate) fn page_data(&self, page: ObjectId, key: &[u8]) -> Option<&Object> {
        self.piece_data(page, key)
    }

    /// What LimarePDF keeps in the page or annotation `holder` under `key`, as
    /// [`Pdf::page_data`] reads it.
    pub(crate) fn piece_data(&self, holder: ObjectId, key: &[u8]) -> Option<&Object> {
        self.piece_in(self.doc.get_dictionary(holder).ok()?, key)
    }

    /// [`Pdf::piece_data`] of the dictionary `holder` itself.
    pub(crate) fn piece_in<'a>(&'a self, holder: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
        let doc = &self.doc;
        let pieces = dict(doc, holder.get(b"PieceInfo").ok()?)?;
        let ours = dict(doc, pieces.get(KEY).ok()?)?;
        let private = dict(doc, ours.get(b"Private").ok()?)?;
        Some(doc.dereference(private.get(key).ok()?).ok()?.1)
    }

    /// Keep `value` on page `page` under `key`, or take what is there away (`None`), and date
    /// the page's change. LimarePDF's other kinds and other apps' data stay as they were;
    /// with nothing of LimarePDF's left, its entry goes, and the page-piece dictionary with
    /// it when nothing else is in it. Taking away what isn't there changes nothing.
    pub(crate) fn set_page_data(
        &mut self,
        page: ObjectId,
        key: &[u8],
        value: Option<Object>,
    ) -> Result<()> {
        if self.set_piece_data(page, key, value)? {
            let now = Object::String(
                crate::annot_write::pdf_now().into_bytes(),
                StringFormat::Literal,
            );
            self.doc.get_dictionary_mut(page)?.set("LastModified", now);
        }
        Ok(())
    }

    /// [`Pdf::set_page_data`] in the page or annotation `holder`, which isn't dated: an
    /// annotation dates its changes itself. Returns whether anything changed.
    pub(crate) fn set_piece_data(
        &mut self,
        holder: ObjectId,
        key: &[u8],
        value: Option<Object>,
    ) -> Result<bool> {
        if value.is_none() && self.piece_data(holder, key).is_none() {
            return Ok(false);
        }
        let doc = &self.doc;
        let mut pieces = owned(doc, doc.get_dictionary(holder)?.get(b"PieceInfo").ok());
        let mut ours = owned(doc, pieces.get(KEY).ok());
        let mut private = owned(doc, ours.get(b"Private").ok());
        match value {
            Some(v) => private.set(key, v),
            None => {
                private.remove(key);
            }
        }
        let now = Object::String(
            crate::annot_write::pdf_now().into_bytes(),
            StringFormat::Literal,
        );
        if private.is_empty() {
            pieces.remove(KEY);
        } else {
            ours.set("LastModified", now);
            ours.set("Private", private);
            pieces.set(KEY, ours);
        }
        let holder = self.doc.get_dictionary_mut(holder)?;
        if pieces.is_empty() {
            holder.remove(b"PieceInfo");
        } else {
            holder.set("PieceInfo", pieces);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    /// A one-page document, its page's object.
    fn one_page() -> (Pdf, ObjectId) {
        let mut pdf = Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        let page = pdf.page_ids()[0];
        (pdf, page)
    }

    /// Each kind is kept beside the others and another app's data, each change dated; the
    /// last of LimarePDF's taken away, its entry goes, the other app's staying; taking away
    /// what isn't there doesn't touch the page.
    #[test]
    fn each_kind_is_kept_beside_the_others() {
        let (mut pdf, page) = one_page();
        pdf.set_page_data(page, b"Gone", None).unwrap();
        assert!(!pdf.doc.get_dictionary(page).unwrap().has(b"LastModified"));
        let theirs = dictionary! { "Private" => 7 };
        let d = pdf.doc.get_dictionary_mut(page).unwrap();
        d.set("PieceInfo", dictionary! { "Illustrator" => theirs.clone() });
        pdf.set_page_data(page, b"Frames", Some(Object::Integer(1)))
            .unwrap();
        pdf.set_page_data(page, b"Guides", Some(Object::Integer(2)))
            .unwrap();
        assert_eq!(pdf.page_data(page, b"Frames"), Some(&Object::Integer(1)));
        assert_eq!(pdf.page_data(page, b"Guides"), Some(&Object::Integer(2)));
        let d = pdf.doc.get_dictionary(page).unwrap();
        assert!(d.has(b"LastModified"));
        let pieces = d.get(b"PieceInfo").unwrap().as_dict().unwrap();
        let kept = pieces.get(b"Illustrator").unwrap().as_dict().unwrap();
        assert_eq!(kept, &theirs);
        let ours = pieces.get(KEY).unwrap().as_dict().unwrap();
        assert!(ours.has(b"LastModified"));
        pdf.set_page_data(page, b"Frames", None).unwrap();
        assert_eq!(pdf.page_data(page, b"Frames"), None);
        assert_eq!(pdf.page_data(page, b"Guides"), Some(&Object::Integer(2)));
        pdf.set_page_data(page, b"Guides", None).unwrap();
        let d = pdf.doc.get_dictionary(page).unwrap();
        let pieces = d.get(b"PieceInfo").unwrap().as_dict().unwrap();
        assert!(!pieces.has(KEY) && pieces.has(b"Illustrator"));
        // Nothing else there, the page-piece dictionary goes too.
        let (mut pdf, page) = one_page();
        pdf.set_page_data(page, b"Guides", Some(Object::Integer(2)))
            .unwrap();
        pdf.set_page_data(page, b"Guides", None).unwrap();
        assert!(!pdf.doc.get_dictionary(page).unwrap().has(b"PieceInfo"));
    }

    /// A page-piece dictionary, LimarePDF's entry or its private data held as objects of
    /// their own are read through, and written back on the page with the rest kept; one
    /// that isn't a dictionary is read as nothing there.
    #[test]
    fn data_held_in_objects_of_their_own_is_read_and_kept() {
        let (mut pdf, page) = one_page();
        let frames = pdf.doc.add_object(Object::Integer(5));
        let private = pdf.doc.add_object(dictionary! { "Frames" => frames });
        let ours = pdf.doc.add_object(dictionary! { "Private" => private });
        let pieces = pdf.doc.add_object(dictionary! { "LimarePDF" => ours });
        let d = pdf.doc.get_dictionary_mut(page).unwrap();
        d.set("PieceInfo", pieces);
        assert_eq!(pdf.page_data(page, b"Frames"), Some(&Object::Integer(5)));
        pdf.set_page_data(page, b"Guides", Some(Object::Integer(6)))
            .unwrap();
        assert_eq!(pdf.page_data(page, b"Frames"), Some(&Object::Integer(5)));
        assert_eq!(pdf.page_data(page, b"Guides"), Some(&Object::Integer(6)));
        let d = pdf.doc.get_dictionary_mut(page).unwrap();
        d.set("PieceInfo", dictionary! { "LimarePDF" => 3 });
        assert_eq!(pdf.page_data(page, b"Frames"), None);
        pdf.set_page_data(page, b"Guides", Some(Object::Integer(6)))
            .unwrap();
        assert_eq!(pdf.page_data(page, b"Guides"), Some(&Object::Integer(6)));
    }
}
