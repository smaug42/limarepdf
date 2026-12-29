//! Document banners: short notices above the pages about something LimarePDF noticed when the
//! document was opened, each with its actions, at most two, and a way to dismiss it.

use crate::actions::Act;
use crate::icon;
use crate::theme::Tone;
use limarepdf_core::render::{self, Missing};
use limarepdf_core::short_list as list;
use limarepdf_core::{FieldKind, Pdf};
use std::collections::BTreeSet;

/// Pages looked at for scans; enough to tell, and quick when opening a large file.
const SCAN_PAGES: usize = 20;
/// A document with more pages than this, or a file larger than this, is large.
const LARGE_PAGES: usize = 500;
const LARGE_BYTES: u64 = 100_000_000;

/// What a banner is about, in order of importance.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    /// The document's digital signatures: being checked, or how they checked.
    Signatures,
    /// Something else changed the file after LimarePDF last read or saved it.
    ChangedOnDisk,
    /// The document was restored from a recovery copy.
    Recovered,
    /// A recovery copy made before content was removed couldn't be deleted.
    LeftoverCopy,
    /// Recovery copies of the document can't be written right now.
    NoCopies,
    /// The file was damaged, and LimarePDF repaired it to open it.
    Repaired,
    /// Other PDF apps may show the file differently from LimarePDF (see `Pdf::differs`).
    OtherApps,
    /// The file was encrypted: saving drops the protection unless it is set again.
    Protected,
    /// Areas are marked for redaction but nothing under them is removed yet.
    Redactions,
    /// Signatures and other fill-and-sign items can still be moved.
    Signing,
    /// An XFA-only form: only Adobe software builds its pages.
    Xfa,
    /// Pages have more annotations than LimarePDF shows.
    ManyAnnotations,
    /// Parts of pages couldn't be drawn.
    Missing,
    /// Fonts the document names aren't installed: which, and what to install.
    Fonts,
    /// Pages are images without text.
    Scanned,
    /// The document has form fields.
    Forms,
    /// Many pages or a big file.
    Large,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Banner {
    pub kind: Kind,
    pub text: String,
    /// Colours the banner by how good or bad its news is (signatures only).
    pub tone: Tone,
}

impl Banner {
    /// A banner in the usual colours.
    fn plain(kind: Kind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            tone: Tone::Neutral,
        }
    }

    pub fn icon(&self) -> &'static str {
        match self.kind {
            Kind::Signatures => match self.tone {
                Tone::Good => icon::SEAL_CHECK,
                Tone::Caution => icon::SEAL_QUESTION,
                Tone::Bad => icon::SEAL_WARNING,
                Tone::Neutral => icon::SEAL,
            },
            Kind::ChangedOnDisk => icon::ARROWS_CLOCKWISE,
            Kind::Recovered => icon::LIFEBUOY,
            Kind::LeftoverCopy => icon::FILE_X,
            Kind::NoCopies => icon::WARNING_CIRCLE,
            Kind::Repaired => icon::WRENCH,
            Kind::OtherApps => icon::NOT_EQUALS,
            Kind::Protected => icon::LOCK_KEY,
            Kind::Redactions => icon::EYE_SLASH,
            Kind::Signing => icon::SIGNATURE,
            Kind::Xfa => icon::WARNING,
            Kind::ManyAnnotations => icon::CHATS,
            Kind::Missing => icon::IMAGE_BROKEN,
            Kind::Fonts => icon::TEXT_AA,
            Kind::Scanned => icon::SCAN,
            Kind::Forms => icon::TEXTBOX,
            Kind::Large => icon::STACK,
        }
    }

    /// The buttons the banner offers, in order: each one's label and command.
    pub fn actions(&self) -> &'static [(&'static str, Act)] {
        match self.kind {
            Kind::Signatures => &[("Signatures", Act::Signatures)],
            Kind::ChangedOnDisk => &[("Reload", Act::Reload)],
            Kind::Protected => &[("Password security", Act::Security)],
            Kind::Redactions => &[("Apply redactions…", Act::ApplyRedactions)],
            Kind::Signing => &[("Finish signing…", Act::FinishSigning)],
            // Searchable, or editable as well (#347).
            Kind::Scanned => &[
                ("Recognise text", Act::Ocr),
                ("Make text editable", Act::OcrToText),
            ],
            Kind::Forms => &[("Highlight fields", Act::ToggleFields)],
            Kind::Repaired | Kind::Recovered | Kind::OtherApps => &[("Save as…", Act::SaveAs)],
            Kind::NoCopies => &[("Save", Act::Save)],
            Kind::LeftoverCopy => &[("Show file", Act::ShowRecoveryFile)],
            // Its answers, read only, in the Form fields view (#236).
            Kind::Xfa => &[("Show answers", Act::FormFieldsView)],
            Kind::ManyAnnotations | Kind::Missing | Kind::Fonts | Kind::Large => &[],
        }
    }
}

/// The notice on a document restored from a recovery copy made at `time` (local time);
/// `signed`: it holds digital signatures, which aren't checked (the design's section 7).
pub fn recovered(time: &str, signed: bool) -> Banner {
    let mut text = format!(
        "Recovered copy, as it was at {time}, before LimarePDF stopped without closing \
         normally. It isn't saved: save it to keep it."
    );
    if signed {
        text.push_str(
            " Its digital signatures can't be checked here, because they cover the original \
             file, not this copy. Open the original to check them. Saving this copy makes them \
             invalid.",
        );
    }
    Banner::plain(Kind::Recovered, text)
}

/// The notice when another app or tab changed the file after LimarePDF last read or saved
/// it (BUG-06).
pub fn changed_on_disk() -> Banner {
    Banner::plain(
        Kind::ChangedOnDisk,
        "The file was changed by another app or tab since LimarePDF opened or saved it. \
         Reload to see it as it is now; saving asks before replacing it.",
    )
}

/// The notice when a recovery copy of the document can't be written (`why`).
pub fn no_copies(why: &str) -> Banner {
    Banner::plain(
        Kind::NoCopies,
        format!(
            "Recovery copies of this document can't be kept right now ({}). Save it to keep \
             your changes.",
            limarepdf_core::display_line(why, 200)
        ),
    )
}

/// The notice when a recovery copy made before content was removed couldn't be deleted,
/// with where it is.
pub fn leftover_copy(file: &std::path::Path) -> Banner {
    Banner::plain(
        Kind::LeftoverCopy,
        format!(
            "An earlier recovery copy of this document, made before the change, couldn't be \
             deleted. It can't be offered for recovery, but its file is still on disk at {} \
             until LimarePDF manages to delete it, or you do.",
            file.display()
        ),
    )
}

/// The banner for `marks` redaction marks not yet applied (a mark over several lines is
/// one, PB-40). Unlike the others it follows the document as it changes (see
/// `Tab::refresh_marks_banner`).
pub fn redactions(marks: usize) -> Banner {
    Banner::plain(
        Kind::Redactions,
        if marks == 1 {
            "A mark for redaction (outlined in red) isn't applied yet: nothing under it has \
             been removed."
                .to_string()
        } else {
            format!(
                "{marks} marks for redaction (outlined in red) aren't applied yet: nothing \
                 under them has been removed."
            )
        },
    )
}

/// The banner for `items` signatures, marks and other fill-and-sign items that can still
/// be moved; it follows the document as the redaction banner does.
pub fn signing(items: usize) -> Banner {
    Banner::plain(
        Kind::Signing,
        format!(
            "{} can still be moved or removed. Finish signing to draw {} into the pages for \
             good.",
            // Items, whatever they are: a signature, a date and a tick are 3 (PB-40).
            if items == 1 {
                "A signature or other item you put down".to_string()
            } else {
                format!("{items} items you put down")
            },
            if items == 1 { "it" } else { "them" }
        ),
    )
}

/// The banner for a signed document's digital signatures, coloured by `tone`.
pub fn signatures(tone: Tone, text: String) -> Banner {
    Banner {
        kind: Kind::Signatures,
        text,
        tone,
    }
}

/// The banners for what the renderer couldn't draw as the file asks, found as pages are
/// drawn: one about other parts that couldn't be drawn, and one about fonts that aren't
/// installed, saying what to install ([`render::notices`], shared with the CLI).
pub fn missing(what: &BTreeSet<Missing>) -> Vec<Banner> {
    let n = render::notices(what);
    let mut v = Vec::new();
    v.extend(n.parts.map(|t| Banner::plain(Kind::Missing, t)));
    v.extend(n.fonts.map(|t| Banner::plain(Kind::Fonts, t)));
    v
}

/// The banners for a document just opened, most important first. `bytes` is the file's
/// size, when it came from a file.
pub fn detect(pdf: &Pdf, bytes: Option<u64>) -> Vec<Banner> {
    let mut v = Vec::new();
    if pdf.repaired() {
        let signed = if pdf.signature_count() > 0 {
            " Its signatures can't vouch for what is shown, and saving the repaired copy breaks \
             them."
        } else {
            ""
        };
        v.push(Banner::plain(
            Kind::Repaired,
            format!(
                "This file is damaged, and LimarePDF repaired it to open it; some content may \
                 be missing. The original stays as it is unless you choose to replace it when \
                 saving.{signed}"
            ),
        ));
    } else if pdf.differs().is_some() && pdf.signature_count() == 0 {
        // A signed file's signatures banner says why they can't be checked instead.
        v.push(Banner::plain(
            Kind::OtherApps,
            "This file isn't put together quite as the PDF format asks, so other PDF apps may \
             show it differently from LimarePDF: some content could be missing or different in \
             them. Saving a copy writes it the way LimarePDF shows it, without the parts other \
             apps may read differently.",
        ));
    }
    if pdf.doc.was_encrypted() {
        let (what, it) = if pdf.password_needed() {
            ("This document was password-protected.", "the protection")
        } else {
            (
                "This document opens without a password, but it has a permissions password, \
                 which can limit printing, copying or changing it.",
                "that password",
            )
        };
        // Signing keeps the protection, and so do a signed document's saves, which add to
        // its file (#251).
        let saving = if pdf.signature_count() > 0 {
            format!(
                "Saving keeps {it}, as your changes are added after what was signed; only \
                 writing the whole file again, which breaks the signatures, removes it."
            )
        } else {
            format!(
                "Saving removes {it} unless you set it again; signing it with a digital ID \
                 keeps it."
            )
        };
        v.push(Banner::plain(Kind::Protected, format!("{what} {saving}")));
    }
    let xfa = pdf.xfa_only();
    if xfa {
        v.push(Banner::plain(
            Kind::Xfa,
            "This form was made for Adobe Reader (an XFA form). Only Adobe software can show \
             or fill it in; what you see is the placeholder page the file contains. Its answers \
             can be read here.",
        ));
    }
    let crowded: Vec<String> = pdf
        .pages_past_annotation_limit()
        .iter()
        .map(|p| (p + 1).to_string())
        .collect();
    if !crowded.is_empty() {
        let names: Vec<&str> = crowded.iter().map(String::as_str).collect();
        let (pages, have) = match names.len() {
            1 => ("Page", "has"),
            _ => ("Pages", "have"),
        };
        let shown = limarepdf_core::MAX_ANNOTS;
        v.push(Banner::plain(
            Kind::ManyAnnotations,
            format!(
                "{pages} {} {have} more annotations than LimarePDF shows ({},{:03}), so some \
                 can't be seen or chosen here. Removing comments or redacting still deals with \
                 all of them.",
                list(&names),
                shown / 1000,
                shown % 1000
            ),
        ));
    }
    v.extend(scanned(pdf));
    if !xfa && has_form_fields(pdf) {
        v.push(Banner::plain(
            Kind::Forms,
            "This document has a form. Click a field to fill it in, or press Tab.",
        ));
    }
    let pages = pdf.page_count();
    let big = bytes.is_some_and(|b| b > LARGE_BYTES);
    if pages > LARGE_PAGES || big {
        let size = bytes.map_or(String::new(), |b| {
            format!(", {:.0} MB", b as f64 / 1_000_000.0)
        });
        v.push(Banner::plain(
            Kind::Large,
            format!("Large document ({pages} pages{size}): some operations may take a while."),
        ));
    }
    v
}

/// The banner for a document with pages that are scans without text, if it has any: as it
/// opens, and as a page's text is made editable (#347).
pub fn scanned(pdf: &Pdf) -> Option<Banner> {
    let scans = scanned_pages(pdf);
    if scans == 0 {
        return None;
    }
    let what = if scans == pdf.page_count() {
        "Its pages are"
    } else {
        "Some of its pages are"
    };
    Some(Banner::plain(
        Kind::Scanned,
        format!("{what} scans without text, so they cannot be searched or copied."),
    ))
}

/// How many of the first pages are scans: no text (visible or recognised) and an image
/// covering at least half the page. A page whose picture can't be read isn't one: text
/// recognition couldn't read it either, and the missing-picture notice covers it.
fn scanned_pages(pdf: &Pdf) -> usize {
    (0..pdf.page_count().min(SCAN_PAGES))
        .filter(|&i| {
            !pdf.page_has_text(i)
                && pdf.page_has_large_picture(i)
                && !pdf.page_has_unreadable_picture(i)
        })
        .count()
}

/// Whether the document's form has fields to fill in. Signature fields don't count: the
/// signatures banner and the Sign tool cover them.
fn has_form_fields(pdf: &Pdf) -> bool {
    pdf.form_fields()
        .iter()
        .any(|f| f.kind != FieldKind::Signature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use limarepdf_core::render::Language;
    use limarepdf_core::{Cipher, Encryption, ImageImport, Restrictions};
    use lopdf::{dictionary, Object};

    fn kinds(pdf: &Pdf, bytes: Option<u64>) -> Vec<Kind> {
        detect(pdf, bytes).iter().map(|b| b.kind).collect()
    }

    fn blank(pages: usize) -> Pdf {
        let mut p = Pdf::new();
        for i in 0..pages {
            p.insert_blank(i, 300.0, 300.0).unwrap();
        }
        p
    }

    /// A 1 x 1 pixel grey PNG.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x00, 0x00, 0x00, 0x00, 0x3A,
        0x7E, 0x9B, 0x55, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x68,
        0x00, 0x00, 0x00, 0x82, 0x00, 0x81, 0x77, 0xCD, 0x72, 0xB6, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn plain_documents_get_no_banner() {
        assert!(kinds(&blank(3), Some(1000)).is_empty());
    }

    #[test]
    fn repaired_files_say_so() {
        // A line after the header moves every object away from where the table says.
        let mut bytes = blank(1).to_bytes().unwrap();
        let line = bytes.iter().position(|&c| c == b'\n').unwrap() + 1;
        bytes.splice(line..line, format!("%{}\n", " ".repeat(200)).into_bytes());
        let p = Pdf::from_bytes(&bytes, None).unwrap();
        assert_eq!(kinds(&p, None), [Kind::Repaired]);
        let b = &detect(&p, None)[0];
        assert!(b.text.contains("repaired"));
        assert_eq!(b.actions(), [("Save as…", Act::SaveAs)]);
    }

    /// Data after the end-of-file marker, which apps find the newest revision past in
    /// different ways.
    fn with_data_after_its_end() -> Vec<u8> {
        let mut bytes = blank(1).to_bytes().unwrap();
        bytes.extend_from_slice(b"\n3 0 obj\n<< /Pages 9 0 R >>\nendobj\n");
        bytes
    }

    #[test]
    fn files_other_apps_may_show_differently_say_so() {
        let p = Pdf::from_bytes(&with_data_after_its_end(), None).unwrap();
        assert!(p.differs().is_some());
        assert_eq!(kinds(&p, None), [Kind::OtherApps]);
        let b = &detect(&p, None)[0];
        assert!(
            b.text.contains("other PDF apps may show it differently"),
            "{}",
            b.text
        );
        assert_eq!(b.actions(), [("Save as…", Act::SaveAs)]);
        // Once saved, nothing is left that other apps may read differently.
        let saved = Pdf::from_bytes(&p.clone().to_bytes().unwrap(), None).unwrap();
        assert!(kinds(&saved, None).is_empty());
    }

    /// A scan's banner offers to make its text searchable, or editable as well (#347).
    #[test]
    fn image_pages_are_scans() {
        let p = Pdf::from_images(&[PNG.to_vec()], &ImageImport::default()).unwrap();
        assert_eq!(kinds(&p, None), [Kind::Scanned]);
        let b = &detect(&p, None)[0];
        assert!(b.text.starts_with("Its pages are"), "{}", b.text);
        let acts: Vec<Act> = b.actions().iter().map(|a| a.1).collect();
        assert_eq!(acts, [Act::Ocr, Act::OcrToText]);
    }

    /// #355: the scan notice follows the pages: gone once they have text, back when Undo
    /// leaves them scans again, gone again on Redo, saying so when some are left; not back
    /// once dismissed.
    #[test]
    fn the_scan_notice_comes_back_when_pages_are_scans_again() {
        let ctx = eframe::egui::Context::default();
        let png = || PNG.to_vec();
        let pdf = Pdf::from_images(&[png(), png()], &ImageImport::default()).unwrap();
        let colours = crate::worker::Colours::default();
        let mut t = crate::tab::Tab::new(&ctx, 1, pdf, None, colours).unwrap();
        let said = |t: &crate::tab::Tab| {
            (t.banners.iter())
                .find(|b| b.kind == Kind::Scanned)
                .map(|b| b.text.clone())
        };
        let all = |s: Option<String>| s.is_some_and(|s| s.starts_with("Its pages are"));
        assert!(all(said(&t)));
        // Text on the pages, as recognising it adds.
        let f = limarepdf_core::FontChoice::default();
        let text = |p: &mut Pdf, i| p.add_text(i, (0.1, 0.5), "Seal", f, 0.2, [0.0; 3]);
        assert!(t.edit(&ctx, |p| text(p, 0).and_then(|_| text(p, 1))));
        t.rescan(true);
        assert_eq!(said(&t), None);
        t.undo(&ctx);
        assert!(all(said(&t)), "{:?}", said(&t));
        t.redo(&ctx);
        assert_eq!(said(&t), None);
        // One page left a scan.
        t.undo(&ctx);
        assert!(t.edit(&ctx, |p| text(p, 0)));
        t.rescan(true);
        let some = said(&t).unwrap_or_default();
        assert!(some.starts_with("Some of its pages are"), "{some}");
        let i = (t.banners.iter().position(|b| b.kind == Kind::Scanned)).unwrap();
        t.dismiss(i);
        t.undo(&ctx);
        assert_eq!(said(&t), None);
    }

    #[test]
    fn pages_with_unreadable_pictures_are_not_scans() {
        let mut p = Pdf::from_images(&[PNG.to_vec()], &ImageImport::default()).unwrap();
        let mut doc = lopdf::Document::load_mem(&p.to_bytes().unwrap()).unwrap();
        for o in doc.objects.values_mut() {
            if let Object::Stream(s) = o {
                if s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image") {
                    s.dict.set("Filter", "FlateDecode");
                    s.set_content((0..400u32).map(|i| (i * 37 + 11) as u8).collect());
                }
            }
        }
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let p = Pdf::from_bytes(&bytes, None).unwrap();
        assert!(p.page_has_unreadable_picture(0));
        assert!(!kinds(&p, None).contains(&Kind::Scanned));
    }

    #[test]
    fn encrypted_files_are_flagged() {
        let mut p = blank(1);
        p.set_encryption(Some(Encryption {
            user_password: "user".into(),
            owner_password: "owner".into(),
            cipher: Cipher::Aes128,
            restrictions: Restrictions::default(),
        }));
        let bytes = p.to_bytes().unwrap();
        let opened = Pdf::from_bytes(&bytes, Some("user")).unwrap();
        assert_eq!(kinds(&opened, None), [Kind::Protected]);
        assert!(detect(&opened, None)[0]
            .text
            .starts_with("This document was password-protected"));
        // With only a permissions password, it doesn't read as if one had been typed.
        p.set_encryption(Some(Encryption {
            user_password: "".into(),
            owner_password: "owner".into(),
            cipher: Cipher::Aes128,
            restrictions: Restrictions::default(),
        }));
        let open = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
        assert_eq!(kinds(&open, None), [Kind::Protected]);
        let text = &detect(&open, None)[0].text;
        assert!(
            text.starts_with("This document opens without a password"),
            "{text}"
        );
        // A copy saved without protection is no longer flagged.
        let plain = Pdf::from_bytes(&blank(1).to_bytes().unwrap(), None).unwrap();
        assert!(kinds(&plain, None).is_empty());
    }

    #[test]
    fn form_fields_are_found() {
        let mut p = blank(1);
        let name = Object::string_literal("name");
        let field = p.doc.add_object(dictionary! { "FT" => "Tx", "T" => name });
        let fields = vec![Object::Reference(field)];
        let form = p.doc.add_object(dictionary! { "Fields" => fields });
        let catalog = p.doc.catalog_mut().unwrap();
        catalog.set("AcroForm", Object::Reference(form));
        assert_eq!(kinds(&p, None), [Kind::Forms]);
        // Nor is a form of signature fields alone: there is nothing to fill in.
        let mut s = blank(1);
        let name = Object::string_literal("sig");
        let field = s.doc.add_object(dictionary! { "FT" => "Sig", "T" => name });
        let fields = vec![Object::Reference(field)];
        let form = s.doc.add_object(dictionary! { "Fields" => fields });
        let catalog = s.doc.catalog_mut().unwrap();
        catalog.set("AcroForm", Object::Reference(form));
        assert!(kinds(&s, None).is_empty());
        // An empty form is not.
        let mut q = blank(1);
        let empty: Vec<Object> = Vec::new();
        let catalog = q.doc.catalog_mut().unwrap();
        catalog.set("AcroForm", dictionary! { "Fields" => empty });
        assert!(kinds(&q, None).is_empty());
    }

    #[test]
    fn xfa_only_forms_are_explained() {
        let mut p = blank(1);
        let empty: Vec<Object> = Vec::new();
        let xfa = Object::string_literal("<xdp:xdp/>");
        let catalog = p.doc.catalog_mut().unwrap();
        catalog.set("AcroForm", dictionary! { "Fields" => empty, "XFA" => xfa });
        assert_eq!(kinds(&p, None), [Kind::Xfa]);
    }

    #[test]
    fn pages_with_more_annotations_than_shown_say_so() {
        let mut p = blank(3);
        let note = dictionary! {
            "Type" => "Annot", "Subtype" => "Text",
            "Rect" => vec![0.into(), 0.into(), 5.into(), 5.into()],
        };
        let mut list: Vec<Object> = (0..limarepdf_core::MAX_ANNOTS)
            .map(|_| p.doc.add_object(note.clone()).into())
            .collect();
        // Exactly as many as are shown: no banner.
        let first = p.page_ids()[0];
        let page = p.doc.get_dictionary_mut(first).unwrap();
        page.set("Annots", list.clone());
        assert!(kinds(&p, None).is_empty());
        // One more on the second page.
        list.push(p.doc.add_object(note).into());
        let second = p.page_ids()[1];
        let page = p.doc.get_dictionary_mut(second).unwrap();
        page.set("Annots", list);
        assert_eq!(kinds(&p, None), [Kind::ManyAnnotations]);
        let b = &detect(&p, None)[0];
        assert!(
            b.text
                .starts_with("Page 2 has more annotations than LimarePDF shows (10,000)"),
            "{}",
            b.text
        );
        assert!(b.actions().is_empty());
    }

    #[test]
    fn large_by_pages_or_size() {
        assert_eq!(kinds(&blank(LARGE_PAGES + 1), None), [Kind::Large]);
        let big = detect(&blank(2), Some(LARGE_BYTES + 1));
        assert_eq!(big[0].kind, Kind::Large);
        assert!(big[0].text.contains("100 MB"), "{}", big[0].text);
    }

    #[test]
    fn missing_parts_are_listed() {
        let b = missing(&[Missing::Picture, Missing::Font(None)].into());
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].kind, Kind::Missing);
        assert!(b[0].text.contains("(a font, a picture)"), "{}", b[0].text);
        assert!(b[0].actions().is_empty());
        assert!(missing(&BTreeSet::new()).is_empty());
    }

    #[test]
    fn fonts_say_what_to_install() {
        let stand_in = |f: &str| Missing::StandIn(Some(f.into()), "Liberation Sans".into());
        let b = missing(&[stand_in("Tahoma"), Missing::Picture].into());
        assert_eq!(b.len(), 2);
        assert_eq!(b[1].kind, Kind::Fonts);
        assert_eq!(
            b[1].text,
            "The font Tahoma isn't installed, so a similar font is shown in its place and \
             some text may not look right. Install Tahoma to see the document as it was made."
        );

        let b = missing(&[stand_in("Tahoma"), stand_in("Verdana"), stand_in("Calibri")].into());
        let start = "The fonts Calibri, Tahoma and Verdana aren't installed";
        assert!(b[0].text.starts_with(start), "{}", b[0].text);

        let japanese = Missing::Language(Language::Japanese, Some("MS-Mincho".into()));
        let b = missing(&[japanese].into());
        assert_eq!(
            b[0].text,
            "This document has Japanese text, but no Japanese font is installed, so that text \
             can't be shown. Install a Japanese font, such as Noto Sans CJK JP, to read it."
        );
        let b = missing(
            &[
                Missing::Language(Language::Japanese, None),
                Missing::Language(Language::Korean, None),
            ]
            .into(),
        );
        assert!(
            b[0].text.contains("Japanese and Korean text")
                && b[0].text.contains("Noto Sans CJK JP and Noto Sans CJK KR"),
            "{}",
            b[0].text
        );

        let b = missing(&[Missing::Font(Some("Tahoma".into()))].into());
        assert_eq!(b[0].kind, Kind::Fonts);
        assert!(b[0].text.contains("Install it"), "{}", b[0].text);
    }

    #[test]
    fn long_lists_are_cut() {
        let six = ["A", "B", "C", "D", "E", "F"];
        assert_eq!(list(&six), "A, B, C, D and 2 more");
        assert_eq!(list(&["A", "B"]), "A and B");
    }
}
