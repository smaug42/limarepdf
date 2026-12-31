//! Signing with a digital ID: approval signatures and certification, in new boxes and in
//! empty fields, locks, the document's own rules, edits that ride along, saving signed
//! documents without breaking them, unusual files, and the check every signed file gets
//! before it is handed out. The IDs are the
//! OpenSSL-made test files in `tests/data/signatures/ids` (password "mpe-test-password").

// lopdf's page list, of files made here (clippy.toml).
#![allow(clippy::disallowed_methods)]

use crate::common::saved::Saved;
use crate::common::tool;
use crate::sigkit;

use limarepdf_core::timestamp_seam::{Answer, StandIn};
use limarepdf_core::{
    append_edits, sign_document, sign_document_unless, sign_locks, signing_not_allowed,
    signing_refused, verify_signatures, AnnotKind, AppendedEdits, ChangeKind, Cipher, DataValue,
    DisallowedChanges, Encryption, FieldLock, FieldValue, FormData, IdStore, Info, InkColor,
    LockAction, NewField, NewId, Pdf, Permissions, Restrictions, ReviewState, Shape, ShapeLook,
    SigKind, SigStatus, SignArt, SignLocks, SignPlace, SignRequest, SignRole, SignStyle,
    SignatureReport, SignedDocument, Stamp, StampPlace, TextStyle, TimestampFailed,
    TimestampServer, Trust, TrustList, TrustRole, UnlockedId,
};
use lopdf::{
    dictionary, Dictionary, Document, EncryptionState, EncryptionVersion, Object, ObjectId, Stream,
    StringFormat,
};
use sigkit::*;
use std::sync::OnceLock;

const PASSWORD: &str = "mpe-test-password";

/// The test ID file `name`, imported into a scratch folder and opened.
fn unlocked(name: &str) -> UnlockedId {
    let dir = tool::Scratch::new(&format!("signing-{name}"));
    let store = IdStore::new(dir.join("ids"));
    let file = std::fs::read(data_dir().join("ids").join(format!("{name}.p12"))).unwrap();
    let id = store.import(&file, PASSWORD, None).unwrap().id;
    store.unlock(&id, PASSWORD).unwrap()
}

macro_rules! test_id {
    ($f:ident, $file:literal) => {
        fn $f() -> &'static UnlockedId {
            static ID: OnceLock<UnlockedId> = OnceLock::new();
            ID.get_or_init(|| unlocked($file))
        }
    };
}
test_id!(rsa, "modern");
test_id!(p256, "p256");
test_id!(p384, "p384");
test_id!(issued, "chain");

/// A new ID whose owner's name is beyond Western European, made in a scratch folder.
fn czech() -> &'static UnlockedId {
    static ID: OnceLock<UnlockedId> = OnceLock::new();
    ID.get_or_init(|| {
        let dir = tool::Scratch::new("signing-czech");
        let store = IdStore::new(dir.join("ids"));
        let new = NewId {
            name: "Šárka Dvořák".into(),
            ..NewId::default()
        };
        let id = store.create(&new, PASSWORD).unwrap().id;
        store.unlock(&id, PASSWORD).unwrap()
    })
}

/// The ToUnicode maps of the fonts LimarePDF embedded in `bytes`.
fn embedded_maps(bytes: &[u8]) -> Vec<String> {
    let p = Pdf::from_bytes(bytes, None).unwrap();
    p.doc
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .filter(|d| d.has(b"LimarePDF"))
        .map(|d| {
            let id = d.get(b"ToUnicode").unwrap().as_reference().unwrap();
            let s = p.doc.get_object(id).unwrap().as_stream().unwrap();
            String::from_utf8(s.decompressed_content().unwrap_or(s.content.clone())).unwrap()
        })
        .collect()
}

fn req(id: &UnlockedId, place: SignPlace) -> SignRequest<'_> {
    SignRequest {
        id,
        place,
        reason: None,
        location: None,
        certify: None,
        lock_document: false,
        art: None,
        accept_disallowed: false,
        password: None,
        timestamp: None,
    }
}

/// A new box on the base page (300 by 200 points); `n` picks one of three places.
fn new_box(n: usize) -> SignPlace {
    let y = 10.0 + 60.0 * n as f32;
    SignPlace::NewBox {
        page: 0,
        rect: [20.0, y, 220.0, y + 50.0],
    }
}

fn field(name: &str) -> SignPlace {
    SignPlace::Field(name.into())
}

fn sign(bytes: &[u8], r: &SignRequest) -> SignedDocument {
    sign_document(bytes, None, r).unwrap()
}

fn report(b: &[u8]) -> SignatureReport {
    verify_signatures(b, None, &TrustList::default()).unwrap()
}

#[track_caller]
fn refused<T: std::fmt::Debug>(r: limarepdf_core::Result<T>, part: &str) {
    let e = format!("{:#}", r.expect_err("must be refused"));
    assert!(e.contains(part), "{e:?} should say {part:?}");
}

/// The newest signature checks as a perfect one by `id`.
#[track_caller]
fn newest_is_good(bytes: &[u8], id: &UnlockedId) -> SignatureReport {
    let rep = report(bytes);
    let s = rep.signatures.last().unwrap();
    assert_eq!(s.status, SigStatus::Valid, "{:?}", s.status);
    assert!(s.covers_whole_file);
    assert!(s.changes.is_empty(), "{:?}", s.changes);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    assert_eq!(s.signer.as_ref().unwrap().der, id.cert.der);
    assert_eq!(s.sub_filter, "adbe.pkcs7.detached");
    rep
}

/// The base page with a text field "Name" and an empty signature field for each of
/// `sigs` (with its `/Lock`, if any), and the form's `/NeedAppearances` set as given.
fn form_doc(sigs: &[(&str, Option<Dictionary>)], need_appearances: bool) -> Vec<u8> {
    let mut p = Pdf::from_bytes(&base_pdf(), None).unwrap();
    let doc = &mut p.doc;
    let page = doc.page_iter().next().unwrap();
    let rect =
        |y: i64, h: i64| -> Vec<Object> { vec![20.into(), y.into(), 200.into(), (y + h).into()] };
    let mut fields: Vec<ObjectId> = vec![doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx",
        "T" => Object::string_literal("Name"), "V" => Object::string_literal(""),
        "DA" => Object::string_literal("/Helv 10 Tf 0 g"),
        "Rect" => rect(150, 20), "P" => page, "F" => 4,
    })];
    for (i, (name, lock)) in sigs.iter().enumerate() {
        let mut d = dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig",
            "T" => Object::string_literal(*name),
            "Rect" => rect(20 + 60 * i as i64, 50), "P" => page, "F" => 4,
        };
        if let Some(l) = lock {
            d.set("Lock", l.clone());
        }
        fields.push(doc.add_object(d));
    }
    let refs: Vec<Object> = fields.iter().map(|&f| f.into()).collect();
    doc.get_dictionary_mut(page)
        .unwrap()
        .set("Annots", refs.clone());
    let helv = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let mut form = dictionary! {
        "Fields" => refs,
        "DA" => Object::string_literal("/Helv 0 Tf 0 g"),
        "DR" => dictionary! { "Font" => dictionary! { "Helv" => helv } },
    };
    if need_appearances {
        form.set("NeedAppearances", true);
    }
    doc.catalog_mut().unwrap().set("AcroForm", form);
    p.snapshot().unwrap()
}

fn lock(action: &str, fields: &[&str]) -> Dictionary {
    let mut d = dictionary! { "Type" => "SigFieldLock", "Action" => action };
    if !fields.is_empty() {
        let f: Vec<Object> = fields.iter().map(|f| Object::string_literal(*f)).collect();
        d.set("Fields", f);
    }
    d
}

/// The dictionary of the widget whose `/T` is `name`.
fn widget(bytes: &[u8], name: &str) -> Dictionary {
    let p = Pdf::from_bytes(bytes, None).unwrap();
    p.doc
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .find(|d| {
            d.get(b"T")
                .and_then(Object::as_str)
                .is_ok_and(|t| t == name.as_bytes())
        })
        .cloned()
        .unwrap_or_else(|| panic!("no widget {name}"))
}

/// The content of the normal appearance of the widget named `name`.
fn appearance(bytes: &[u8], name: &str) -> (Dictionary, String) {
    let p = Pdf::from_bytes(bytes, None).unwrap();
    let w = widget(bytes, name);
    let ap = w.get(b"AP").unwrap().as_dict().unwrap();
    let id = ap.get(b"N").unwrap().as_reference().unwrap();
    let s = p.doc.get_object(id).unwrap().as_stream().unwrap();
    (
        s.dict.clone(),
        String::from_utf8_lossy(&s.content).into_owned(),
    )
}

fn kinds(rep: &SignatureReport, i: usize) -> Vec<ChangeKind> {
    rep.signatures[i]
        .changes
        .iter()
        .map(|c| c.kind.clone())
        .collect()
}

// ------------------------------------------------------------------ signing

#[test]
fn signs_with_rsa_and_ec_ids() {
    let base = base_pdf();
    for (id, digest) in [(rsa(), "SHA-256"), (p256(), "SHA-256"), (p384(), "SHA-384")] {
        let mut r = req(id, new_box(0));
        r.reason = Some("I approve".into());
        r.location = Some("Montréal".into());
        let s = sign(&base, &r);
        assert!(s.bytes.starts_with(&base), "earlier bytes kept");
        assert_eq!(s.field, "Signature1");
        assert_eq!((s.finished_items, s.rewritten), (0, false));
        let rep = newest_is_good(&s.bytes, id);
        let sig = &rep.signatures[0];
        assert_eq!(rep.signatures.len(), 1);
        assert_eq!(sig.kind, SigKind::Approval);
        assert_eq!(sig.fields, ["Signature1"]);
        assert_eq!(sig.page, Some(0));
        assert_eq!(sig.digest, Some(digest));
        assert_eq!(sig.reason.as_deref(), Some("I approve"));
        assert_eq!(sig.location.as_deref(), Some("Montréal"));
        assert_eq!(sig.name.as_deref(), Some(id.cert.display_name()));
        // The box is where it was asked for (displayed-page points, y down).
        let [x0, y0, x1, y1] = sig.bbox.unwrap();
        assert!(
            (x0 - 20.0).abs() < 0.01 && (y0 - 10.0).abs() < 0.01,
            "{x0} {y0}"
        );
        assert!(
            (x1 - 220.0).abs() < 0.01 && (y1 - 60.0).abs() < 0.01,
            "{x1} {y1}"
        );
    }
}

#[test]
fn the_look_and_the_dates_follow_acrobat() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0)));
    let w = widget(&s.bytes, "Signature1");
    // Printed and locked, as Acrobat writes signed widgets.
    assert_eq!(w.get(b"F").unwrap().as_i64().unwrap(), 4 | 128);
    let (dict, text) = appearance(&s.bytes, "Signature1");
    // What the shows show, in Helvetica's one-byte codes: kerning splits a line's strings.
    let content = lopdf::content::Content::decode(text.as_bytes()).unwrap();
    let shown: Vec<String> = (content.operations.iter())
        .filter(|o| o.operator == "TJ")
        .map(|o| {
            let items = o.operands[0].as_array().unwrap();
            let strings = items.iter().filter_map(|i| i.as_str().ok());
            strings.map(String::from_utf8_lossy).collect()
        })
        .collect();
    assert!(shown[0].starts_with("Digitally signed"), "{shown:?}");
    assert!(shown.iter().any(|l| l.starts_with("Date: ")), "{shown:?}");
    assert!(text.contains("/Sig Do"), "the name in handwriting: {text}");
    let bbox = dict.get(b"BBox").unwrap().as_array().unwrap();
    assert_eq!(bbox.len(), 4);
    // `/M` in Adobe's form, D:YYYYMMDDHHmmSS+HH'mm'.
    let p = Pdf::from_bytes(&s.bytes, None).unwrap();
    let sig_id = w.get(b"V").unwrap().as_reference().unwrap();
    let sig = p.doc.get_dictionary(sig_id).unwrap();
    let m = String::from_utf8(sig.get(b"M").unwrap().as_str().unwrap().to_vec()).unwrap();
    let ok = m.len() == 23
        && m.starts_with("D:")
        && m[2..16].bytes().all(|b| b.is_ascii_digit())
        && matches!(&m[16..17], "+" | "-")
        && &m[19..20] == "'"
        && m.ends_with('\'');
    assert!(ok, "{m}");
    assert_eq!(
        sig.get(b"Filter").unwrap().as_name().unwrap(),
        b"Adobe.PPKLite"
    );
}

#[test]
fn a_picture_signature_is_drawn_beside_the_text() {
    let png = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/icon.png"),
    )
    .unwrap();
    let mut r = req(rsa(), new_box(0));
    r.art = Some(SignArt::Picture {
        bytes: &png,
        clear_paper: false,
        crop: None,
    });
    let s = sign(&base_pdf(), &r);
    newest_is_good(&s.bytes, rsa());
    let (_, text) = appearance(&s.bytes, "Signature1");
    assert!(text.contains("/Sig Do"), "{text}");
}

#[test]
fn a_second_signature_keeps_the_first_valid() {
    let s1 = sign(&base_pdf(), &req(rsa(), new_box(0)));
    let s2 = sign(&s1.bytes, &req(p256(), new_box(1)));
    assert_eq!(s2.field, "Signature2");
    assert!(s2.bytes.starts_with(&s1.bytes));
    let rep = newest_is_good(&s2.bytes, p256());
    assert_eq!(rep.signatures.len(), 2);
    let first = &rep.signatures[0];
    assert_eq!(first.status, SigStatus::Valid);
    assert!(!first.covers_whole_file);
    assert!(first.changes_allowed(), "{:?}", first.changes);
    assert!(kinds(&rep, 0).contains(&ChangeKind::Signed("Signature2".into())));
    // And a third, on a document with two.
    let s3 = sign(&s2.bytes, &req(p384(), new_box(2)));
    let rep = newest_is_good(&s3.bytes, p384());
    assert!(rep.signatures.iter().all(|s| s.changes_allowed()));
}

/// A name beyond Western European is shown, in an embedded font. Signing again makes a
/// font of its own rather than grow the first, which the first signature covers.
#[test]
fn a_name_beyond_western_european_is_shown_and_signing_again_keeps_the_first_valid() {
    let s1 = sign(&base_pdf(), &req(czech(), new_box(0)));
    newest_is_good(&s1.bytes, czech());
    let maps = embedded_maps(&s1.bytes);
    assert_eq!(maps.len(), 1);
    // ř is U+0159, Š U+0160.
    assert!(
        maps[0].contains("<0159>") && maps[0].contains("<0160>"),
        "{}",
        maps[0]
    );
    let s2 = sign(&s1.bytes, &req(czech(), new_box(1)));
    let rep = newest_is_good(&s2.bytes, czech());
    assert!(
        rep.signatures[0].changes_allowed(),
        "{:?}",
        rep.signatures[0].changes
    );
    assert_eq!(embedded_maps(&s2.bytes).len(), 2);
}

/// Text boxes beyond Western European added to a signed document, in two saves: each is
/// a comment the signature allows, and the second doesn't rewrite the first's font.
#[test]
fn text_beyond_western_european_added_after_signing_keeps_the_signature_valid() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let style = limarepdf_core::TextStyle::default();
    let add = |t: &'static str| {
        move |p: &mut Pdf| {
            p.add_text_box(0, [20.0, 120.0, 280.0, 160.0], t, &style, "Jane")
                .unwrap();
        }
    };
    let a = save(&s, add("Съешь же ещё этих"));
    assert!(a.disallowed.is_none(), "{:?}", a.disallowed);
    let b = save(&a.bytes, add("Zażółć gęślą jaźń"));
    assert!(b.disallowed.is_none(), "{:?}", b.disallowed);
    assert!(b.bytes.starts_with(&a.bytes));
    let rep = report(&b.bytes);
    assert_eq!(rep.signatures[0].status, SigStatus::Valid);
    assert!(
        rep.signatures[0].changes_allowed(),
        "{:?}",
        rep.signatures[0].changes
    );
    assert_eq!(embedded_maps(&b.bytes).len(), 2);
}

/// PB-07: text added after going back to an earlier copy (as undo does) grows the font this
/// session embedded instead of starting another, and the signature still allows the edits.
#[test]
fn going_back_to_an_earlier_copy_keeps_growing_the_sessions_font() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let style = limarepdf_core::TextStyle::default();
    let mut p = Pdf::from_bytes(&s, None).unwrap();
    let add = |p: &mut Pdf, t: &str, y: f32| {
        p.add_text_box(0, [20.0, y, 280.0, y + 40.0], t, &style, "Jane")
            .unwrap();
    };
    add(&mut p, "Съешь же", 120.0);
    let earlier = p.snapshot().unwrap();
    add(&mut p, "ещё этих", 60.0);
    p.reopen(&earlier).unwrap();
    add(&mut p, "Zażółć gęślą jaźń", 60.0);
    let a = append_edits(&s, &p, None).unwrap();
    assert!(a.disallowed.is_none(), "{:?}", a.disallowed);
    let rep = report(&a.bytes);
    assert_eq!(rep.signatures[0].status, SigStatus::Valid);
    assert!(
        rep.signatures[0].changes_allowed(),
        "{:?}",
        rep.signatures[0].changes
    );
    assert_eq!(embedded_maps(&a.bytes).len(), 1);
}

/// Fields made in a signed document are saved with it, each signature reporting them as a
/// change it doesn't allow, as Acrobat's rules have it (#231).
#[test]
fn fields_made_after_signing_are_reported_as_not_allowed() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let mut p = Pdf::from_bytes(&s, None).unwrap();
    let rect = [20.0, 120.0, 220.0, 140.0];
    p.add_form_field(0, NewField::Text, rect, None).unwrap();
    let a = append_edits(&s, &p, None).unwrap();
    assert!(a.disallowed.is_some());
    let rep = report(&a.bytes);
    assert_eq!(rep.signatures[0].status, SigStatus::Valid);
    assert!(kinds(&rep, 0).contains(&ChangeKind::FieldAdded("Text1".into())));
    assert!(!rep.signatures[0].changes_allowed());
}

/// Pages with form fields added to a signed document are saved after what was signed: the
/// signature still valid, their field reported as added, which it doesn't allow (#235).
#[test]
fn form_fields_of_pages_added_after_signing_are_reported_as_added() {
    let s = sign(&form_doc(&[], false), &req(rsa(), new_box(0))).bytes;
    let mut p = Pdf::from_bytes(&s, None).unwrap();
    let other = Pdf::from_bytes(&form_doc(&[], false), None).unwrap();
    let joined = p.append(vec![other]).unwrap();
    let renamed = ("Name".to_string(), "Name-2".to_string());
    assert_eq!(joined[0].renamed, [renamed]);
    let a = append_edits(&s, &p, None).unwrap();
    assert!(a.disallowed.is_some());
    let rep = report(&a.bytes);
    assert_eq!(rep.signatures[0].status, SigStatus::Valid);
    let added = ChangeKind::FieldAdded("Name-2".into());
    assert!(kinds(&rep, 0).contains(&added), "{:?}", kinds(&rep, 0));
    assert!(!rep.signatures[0].changes_allowed());
}

/// A signed file added to another document: its signature covers only its own file, so it
/// is drawn onto its page and its field goes; its other fields join the document's (#235).
#[test]
fn a_signed_file_added_has_its_signature_drawn_onto_its_page() {
    let doc = form_doc(&[("Approver", None)], false);
    let s = sign(&doc, &req(rsa(), field("Approver"))).bytes;
    let added = Pdf::from_bytes(&s, None).unwrap();
    assert_eq!(added.signature_count(), 1);
    let mut p = Pdf::from_bytes(&form_doc(&[], false), None).unwrap();
    let joined = p.append(vec![added]).unwrap();
    assert_eq!(joined[0].signatures_drawn, ["Approver"]);
    let renamed = ("Name".to_string(), "Name-2".to_string());
    assert_eq!(joined[0].renamed, [renamed]);
    assert_eq!(p.signature_count(), 0);
    let names: Vec<String> = p.form_fields().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["Name", "Name-2"]);
    assert!(report(&p.to_bytes().unwrap()).signatures.is_empty());
}

/// A field signed over, copied to another page after signing as the same field or as a
/// separate one, is saved with it, each signature reporting the copy as a change it doesn't
/// allow: the same field changed beyond its value, or a field added (#402).
#[test]
fn fields_copied_to_other_pages_after_signing_are_reported_as_not_allowed() {
    let mut p = Pdf::from_bytes(&base_pdf(), None).unwrap();
    p.insert_blank(1, 300.0, 200.0).unwrap();
    let rect = [20.0, 120.0, 220.0, 140.0];
    let t = p.add_form_field(0, NewField::Text, rect, None).unwrap();
    let s = sign(&p.to_bytes().unwrap(), &req(rsa(), new_box(0))).bytes;
    for (same, want) in [
        (true, ChangeKind::FieldChanged("Text1".into())),
        (false, ChangeKind::FieldAdded("Text2".into())),
    ] {
        let mut p = Pdf::from_bytes(&s, None).unwrap();
        p.copy_fields_to_pages(&[t], &[1], same).unwrap();
        let a = append_edits(&s, &p, None).unwrap();
        assert!(a.disallowed.is_some(), "same {same}");
        let rep = report(&a.bytes);
        assert_eq!(rep.signatures[0].status, SigStatus::Valid, "same {same}");
        assert!(kinds(&rep, 0).contains(&want), "{:?}", kinds(&rep, 0));
        assert!(!rep.signatures[0].changes_allowed(), "same {same}");
    }
}

#[test]
fn signs_an_empty_signature_field() {
    let doc = form_doc(&[("Approver", None)], false);
    let s = sign(&doc, &req(rsa(), field("Approver")));
    assert_eq!(s.field, "Approver");
    let rep = newest_is_good(&s.bytes, rsa());
    assert_eq!(rep.signatures[0].fields, ["Approver"]);
    assert!(rep.empty_fields.is_empty());
    let w = widget(&s.bytes, "Approver");
    assert_eq!(w.get(b"F").unwrap().as_i64().unwrap(), 4 | 128);
    assert!(w.has(b"AP"));
}

/// `bytes`, a document [`form_doc`] made, with the field `name` split in two: the field,
/// and its widget a kid of its own.
fn kid_widget(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut p = Pdf::from_bytes(bytes, None).unwrap();
    let w = named(&p, name);
    let widget = p.doc.get_dictionary_mut(w).unwrap();
    let ft = widget.remove(b"FT").unwrap();
    let t = widget.remove(b"T").unwrap();
    let field = dictionary! { "FT" => ft, "T" => t, "Kids" => vec![w.into()] };
    let f = p.doc.add_object(field);
    p.doc.get_dictionary_mut(w).unwrap().set("Parent", f);
    let form = form_of(&mut p);
    let mut fields = form.get(b"Fields").unwrap().as_array().unwrap().clone();
    for e in &mut fields {
        if e.as_reference().ok() == Some(w) {
            *e = f.into();
        }
    }
    form.set("Fields", fields);
    p.snapshot().unwrap()
}

/// A signature field whose widget is a kid of its own is signed after an approval and after
/// a certification allowing form filling, the earlier signature allowing it; a later change
/// to the widget's drawing changes the signature. Before, the widget locked and drawn in
/// signing were taken for changes to an unsigned field, and the signing refused.
#[test]
fn signs_a_field_whose_widget_is_a_kid() {
    let doc = kid_widget(&form_doc(&[("Approver", None)], false), "Approver");
    let approved = sign(&doc, &req(rsa(), new_box(2))).bytes;
    let mut r = req(rsa(), new_box(2));
    r.certify = Some(Permissions::FormFilling);
    let certified = sign(&doc, &r).bytes;
    for first in [approved, certified] {
        let s = sign(&first, &req(p256(), field("Approver")));
        let rep = newest_is_good(&s.bytes, p256());
        assert_eq!(rep.signatures[1].fields, ["Approver"]);
        let changes = &rep.signatures[0].changes;
        assert!(rep.signatures[0].changes_allowed(), "{changes:?}");
        assert_eq!(kinds(&rep, 0), [ChangeKind::Signed("Approver".into())]);

        // The signed drawing redrawn, in place or replaced.
        for in_place in [true, false] {
            let later = save(&s.bytes, |p| {
                let page = p.page_ids()[0];
                let annots = p.doc.get_dictionary(page).unwrap().get(b"Annots").unwrap();
                let kid = (annots.as_array().unwrap().iter())
                    .filter_map(|a| a.as_reference().ok())
                    .find(|&a| p.doc.get_dictionary(a).unwrap().has(b"Parent"))
                    .unwrap();
                let ap = p.doc.get_dictionary(kid).unwrap().get(b"AP").unwrap();
                let look = ap.as_dict().unwrap().get(b"N").unwrap();
                let look = look.as_reference().unwrap();
                let content = b"0 0 10 10 re f".to_vec();
                if in_place {
                    let s = p.doc.get_object_mut(look).unwrap().as_stream_mut().unwrap();
                    s.set_content(content);
                } else {
                    let s = p.doc.get_object(look).unwrap().as_stream().unwrap();
                    let new = lopdf::Stream::new(s.dict.clone(), content);
                    let new = p.doc.add_object(new);
                    let kid = p.doc.get_dictionary_mut(kid).unwrap();
                    kid.set("AP", dictionary! { "N" => new });
                }
            });
            let rep = report(&later.bytes);
            let changed = ChangeKind::SignatureChanged("Approver".into());
            let got = kinds(&rep, 1);
            assert!(got.contains(&changed), "in place {in_place}: {got:?}");
            assert!(!rep.signatures[1].changes_allowed());
        }
    }
}

#[test]
fn refuses_fields_it_cant_sign() {
    let doc = form_doc(&[("Approver", None)], false);
    refused(
        sign_document(&doc, None, &req(rsa(), field("Nope"))),
        "no field named \"Nope\"",
    );
    refused(
        sign_document(&doc, None, &req(rsa(), field("Name"))),
        "isn't a signature field",
    );
    let s = sign(&doc, &req(rsa(), field("Approver")));
    refused(
        sign_document(&s.bytes, None, &req(p256(), field("Approver"))),
        "already signed",
    );
}

#[test]
fn refuses_bad_boxes() {
    let base = base_pdf();
    let at = |page, rect| SignPlace::NewBox { page, rect };
    refused(
        sign_document(&base, None, &req(rsa(), at(0, [10.0, 10.0, 15.0, 60.0]))),
        "at least",
    );
    refused(
        sign_document(&base, None, &req(rsa(), at(0, [250.0, 10.0, 400.0, 60.0]))),
        "on the page",
    );
    refused(
        sign_document(&base, None, &req(rsa(), at(3, [10.0, 10.0, 100.0, 60.0]))),
        "no page 4",
    );
    refused(
        sign_document(
            &base,
            None,
            &req(rsa(), at(0, [f32::NAN, 10.0, 100.0, 60.0])),
        ),
        "at least",
    );
}

#[test]
fn refuses_expired_ids() {
    let expired = unlocked("expired");
    refused(
        sign_document(&base_pdf(), None, &req(&expired, new_box(0))),
        "expired on",
    );
}

const CIPHERS: [Cipher; 4] = [
    Cipher::Rc4_40,
    Cipher::Rc4_128,
    Cipher::Aes128,
    Cipher::Aes256,
];

/// `bytes` password-protected with `cipher`: opening with `open` ("" for a file that opens
/// without a password, protected by its permissions password, "owner", alone), with
/// `settings`.
pub(crate) fn protect(bytes: &[u8], cipher: Cipher, open: &str, settings: Restrictions) -> Vec<u8> {
    let mut p = Pdf::from_bytes(bytes, None).unwrap();
    p.set_encryption(Some(Encryption {
        user_password: open.into(),
        owner_password: "owner".into(),
        cipher,
        restrictions: settings,
    }));
    p.to_bytes().unwrap()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Keeps `bytes`, protected by [`protect`] with `open`, as seeds for the `sign` fuzz target,
/// a first byte picking how it is signed (fuzz/fuzz_targets/sign.rs): with `open` (none for
/// "") in a new box, and in its first signature field; with the permissions password,
/// certified, a comment added first.
fn sign_seeds(bytes: &[u8], open: &str) {
    let password = u8::from(!open.is_empty());
    for pick in [password, password + 3, 2 + 6 + 12] {
        crate::common::seeds::seed("sign", &[&[pick][..], bytes].concat());
    }
}

/// `bytes` has `n` signatures, read with `password`, each valid; the newest covers the
/// whole file and reports no changes.
#[track_caller]
fn all_valid(bytes: &[u8], password: Option<&str>, n: usize) {
    let rep = verify_signatures(bytes, password, &TrustList::default()).unwrap();
    assert_eq!(rep.signatures.len(), n);
    for s in &rep.signatures {
        assert_eq!(s.status, SigStatus::Valid, "{:?}", s.status);
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    }
    let newest = rep.signatures.last().unwrap();
    assert!(newest.covers_whole_file && newest.changes.is_empty());
}

/// A password-protected document is signed in a revision encrypted as the file is, so it
/// keeps its protection: it opens with the same password, holds nothing of the signature's
/// text in plain words, and stays protected when signed again and when edits are saved
/// after; every signature stays valid (#251).
#[test]
fn signs_protected_documents_keeping_their_protection() {
    let form = form_doc(&[("Approver", None)], false);
    for cipher in CIPHERS {
        for open in ["open", ""] {
            let password = Some(open).filter(|p| !p.is_empty());
            let doc = protect(&form, cipher, open, Restrictions::default());
            let r = SignRequest {
                password,
                reason: Some("Agreed in full".into()),
                ..req(rsa(), field("Approver"))
            };
            let s = sign_document(&doc, None, &r)
                .unwrap_or_else(|e| panic!("{cipher:?} {open:?}: {e:#}"));
            sign_seeds(&doc, open);
            sign_seeds(&s.bytes, open);
            assert!(
                s.bytes.starts_with(&doc) && !s.rewritten,
                "{cipher:?} {open:?}"
            );
            let saved = Saved::protected(s.bytes.clone(), password);
            saved.assert_not_in_the_clear(&["Agreed in full", "Approver"]);
            saved.assert_kept(&["Agreed in full", "Approver"]);
            assert!(Pdf::from_bytes(&s.bytes, password).unwrap().encrypted());
            if password.is_some() {
                assert!(Pdf::from_bytes(&s.bytes, None).is_err(), "{cipher:?}");
            }
            all_valid(&s.bytes, password, 1);
            let rep = verify_signatures(&s.bytes, password, &TrustList::default()).unwrap();
            assert_eq!(rep.signatures[0].reason.as_deref(), Some("Agreed in full"));

            let again = SignRequest {
                password,
                ..req(p256(), new_box(1))
            };
            let s2 = sign_document(&s.bytes, None, &again).unwrap();
            all_valid(&s2.bytes, password, 2);
            let mut p = Pdf::from_bytes(&s2.bytes, password).unwrap();
            p.set_info(&Info {
                title: Some("Contract".into()),
                ..Default::default()
            })
            .unwrap();
            let a = append_edits(&s2.bytes, &p, password).unwrap();
            assert!(
                a.objects > 0 && a.disallowed.is_none(),
                "{cipher:?} {open:?}"
            );
            let saved = Saved::protected(a.bytes.clone(), password);
            saved.assert_not_in_the_clear(&["Contract", "Agreed in full", "Approver"]);
            saved.assert_kept(&["Contract"]);
            let back = Pdf::from_bytes(&a.bytes, password).unwrap();
            assert_eq!(back.info().title.as_deref(), Some("Contract"));
            let rep = verify_signatures(&a.bytes, password, &TrustList::default()).unwrap();
            assert_eq!(rep.signatures.len(), 2);
            assert!(rep.signatures.iter().all(|s| s.status == SigStatus::Valid));
        }
    }
}

/// A protected document that had no signatures, edited since it was opened and written out
/// in full first (as the app signs such a one), keeps its protection too.
#[test]
fn a_protected_document_written_out_before_signing_keeps_its_protection() {
    let doc = protect(&base_pdf(), Cipher::Aes256, "open", Restrictions::default());
    let mut p = Pdf::from_bytes(&doc, Some("open")).unwrap();
    p.set_info(&Info {
        title: Some("Edited first".into()),
        ..Default::default()
    })
    .unwrap();
    let base = p.to_bytes_keeping_protection().unwrap();
    let r = SignRequest {
        password: Some("open"),
        ..req(rsa(), new_box(0))
    };
    let s = sign_document(&base, None, &r).unwrap();
    all_valid(&s.bytes, Some("open"), 1);
    let saved = Saved::protected(s.bytes.clone(), Some("open"));
    saved.assert_not_in_the_clear(&["Edited first"]);
    saved.assert_kept(&["Edited first"]);
    let back = Pdf::from_bytes(&s.bytes, Some("owner")).unwrap();
    assert_eq!(back.info().title.as_deref(), Some("Edited first"));
    assert!(Pdf::from_bytes(&s.bytes, None).is_err());
}

/// [`form_doc`] with a signature field "Approver", the line "Body text" on its page and the
/// title "Plain title" (in the XMP as well as the document information): a string, a stream
/// and metadata, each of which a protected file encrypts, to look for.
fn marked_form() -> Vec<u8> {
    let mut p = Pdf::from_bytes(&form_doc(&[("Approver", None)], false), None).unwrap();
    p.set_info(&Info {
        title: Some("Plain title".into()),
        ..Default::default()
    })
    .unwrap();
    let doc = &mut p.doc;
    let page = doc.page_iter().next().unwrap();
    let text = b"BT /Helv 10 Tf 20 100 Td (Body text) Tj ET".to_vec();
    let text = doc.add_object(Stream::new(Dictionary::new(), text));
    doc.get_dictionary_mut(page).unwrap().set("Contents", text);
    p.snapshot().unwrap()
}

/// The encryption `cipher` gives `doc` (whose identifier its keys are made from), opening
/// with `open` and the permissions password "owner", with nothing restricted; with AES, its
/// metadata encrypted or left in the clear as `metadata` says.
fn encryption(doc: &Document, cipher: Cipher, open: &str, metadata: bool) -> EncryptionState {
    use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
    use std::collections::BTreeMap;
    use std::sync::Arc;
    let permissions = lopdf::Permissions::all();
    let filters = |f: Arc<dyn CryptFilter>| BTreeMap::from([(b"StdCF".to_vec(), f)]);
    let version = match cipher {
        Cipher::Rc4_40 => EncryptionVersion::V1 {
            document: doc,
            owner_password: "owner",
            user_password: open,
            permissions,
        },
        Cipher::Rc4_128 => EncryptionVersion::V2 {
            document: doc,
            owner_password: "owner",
            user_password: open,
            key_length: 128,
            permissions,
        },
        Cipher::Aes128 => EncryptionVersion::V4 {
            document: doc,
            encrypt_metadata: metadata,
            crypt_filters: filters(Arc::new(Aes128CryptFilter)),
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: open,
            permissions,
        },
        Cipher::Aes256 => EncryptionVersion::V5 {
            encrypt_metadata: metadata,
            crypt_filters: filters(Arc::new(Aes256CryptFilter)),
            file_encryption_key: &[7; 32],
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: open,
            permissions,
        },
    };
    EncryptionState::try_from(version).unwrap()
}

/// A file identifier for the files made here, which their keys are made from.
fn file_id() -> Object {
    let id = Object::String(b"limarepdf-test-id".to_vec(), StringFormat::Hexadecimal);
    vec![id.clone(), id].into()
}

/// `bytes` password-protected with `cipher` (AES), opening with `open`, its metadata left
/// in the clear (`/EncryptMetadata false`), as other apps may write a file and LimarePDF
/// never does; strings in hexadecimal, as LimarePDF writes ciphertext.
fn with_metadata_in_the_clear(bytes: &[u8], cipher: Cipher, open: &str) -> Vec<u8> {
    let mut d = Document::load_mem(bytes).unwrap();
    d.trailer.set("ID", file_id());
    let state = encryption(&d, cipher, open, false);
    d.encrypt(&state).unwrap();
    fn hex(o: &mut Object) {
        match o {
            Object::String(_, f) => *f = StringFormat::Hexadecimal,
            Object::Array(a) => a.iter_mut().for_each(hex),
            Object::Dictionary(d) => d.iter_mut().for_each(|(_, v)| hex(v)),
            Object::Stream(s) => s.dict.iter_mut().for_each(|(_, v)| hex(v)),
            _ => {}
        }
    }
    d.objects.values_mut().for_each(hex);
    let mut out = Vec::new();
    d.save_to(&mut out).unwrap();
    out
}

/// `bytes` password-protected with `cipher`, opening with `open`, as other apps write such a
/// file and LimarePDF never does (lopdf can't encrypt an object stream it makes): every
/// object but the streams packed into one object stream, encrypted as a whole; the streams
/// each encrypted beside it; the encryption dictionary, and a cross-reference stream naming
/// it, in the clear.
fn packed_and_protected(bytes: &[u8], cipher: Cipher, open: &str) -> Vec<u8> {
    use std::io::Write;
    let mut d = Document::load_mem(bytes).unwrap();
    d.trailer.set("ID", file_id());
    let state = encryption(&d, cipher, open, true);
    let (stm, enc, xref) = (d.max_id + 1, d.max_id + 2, d.max_id + 3);
    let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    // Each object's cross-reference entry: its kind and two fields (`/W [1 4 2]`).
    type Entries = std::collections::BTreeMap<u32, (u8, u32, u16)>;
    let mut entries = Entries::from([(0, (0, 0, 65535))]);
    let put = |out: &mut Vec<u8>, entries: &mut Entries, id: ObjectId, mut o: Object| {
        lopdf::encryption::encrypt_object(&state, id, &mut o).unwrap();
        let s = o.as_stream_mut().unwrap();
        s.dict.set("Length", s.content.len() as i64);
        entries.insert(id.0, (1, out.len() as u32, id.1));
        out.extend_from_slice(format!("{} {} obj\n", id.0, id.1).as_bytes());
        write_pdf(out, &Object::Dictionary(s.dict.clone()));
        out.extend_from_slice(b"\nstream\n");
        out.extend_from_slice(&s.content);
        out.extend_from_slice(b"\nendstream\nendobj\n");
    };
    let (mut head, mut body, mut n) = (Vec::new(), Vec::new(), 0);
    for (id, o) in d.objects.iter().filter(|(_, o)| o.as_stream().is_err()) {
        head.extend_from_slice(format!("{} {} ", id.0, body.len()).as_bytes());
        write_pdf(&mut body, o);
        body.push(b'\n');
        entries.insert(id.0, (2, stm, n));
        n += 1;
    }
    let first = head.len() as i64;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&[head, body].concat()).unwrap();
    let packed = Stream::new(
        dictionary! {
            "Type" => "ObjStm", "N" => i64::from(n), "First" => first, "Filter" => "FlateDecode",
        },
        z.finish().unwrap(),
    );
    put(&mut out, &mut entries, (stm, 0), Object::Stream(packed));
    for (id, o) in d.objects.iter().filter(|(_, o)| o.as_stream().is_ok()) {
        put(&mut out, &mut entries, *id, o.clone());
    }
    entries.insert(enc, (1, out.len() as u32, 0));
    out.extend_from_slice(format!("{enc} 0 obj\n").as_bytes());
    write_pdf(&mut out, &Object::Dictionary(state.encode().unwrap()));
    out.extend_from_slice(b"\nendobj\n");
    let at = out.len();
    entries.insert(xref, (1, at as u32, 0));
    let mut rows = Vec::new();
    for n in 0..=xref {
        let (kind, f1, f2) = entries.get(&n).copied().unwrap_or((0, 0, 0));
        rows.push(kind);
        rows.extend_from_slice(&f1.to_be_bytes());
        rows.extend_from_slice(&f2.to_be_bytes());
    }
    let size = i64::from(xref + 1);
    let mut dict = dictionary! {
        "Type" => "XRef", "Size" => size, "Index" => vec![0.into(), size.into()],
        "W" => vec![1.into(), 4.into(), 2.into()], "Root" => d.trailer.get(b"Root").unwrap().clone(),
        "ID" => file_id(), "Encrypt" => (enc, 0), "Length" => rows.len() as i64,
    };
    if let Ok(info) = d.trailer.get(b"Info") {
        dict.set("Info", info.clone());
    }
    out.extend_from_slice(format!("{xref} 0 obj\n").as_bytes());
    write_pdf(&mut out, &Object::Dictionary(dict));
    out.extend_from_slice(b"\nstream\n");
    out.extend_from_slice(&rows);
    out.extend_from_slice(b"\nendstream\nendobj\n");
    out.extend_from_slice(format!("startxref\n{at}\n%%EOF\n").as_bytes());
    out
}

/// `o` written as PDF, strings in hexadecimal: enough for the objects made here. A stream
/// is written by its caller.
fn write_pdf(out: &mut Vec<u8>, o: &Object) {
    let name = |out: &mut Vec<u8>, n: &[u8]| {
        out.push(b'/');
        for &c in n {
            if c.is_ascii_graphic() && !b"()<>[]{}/%#".contains(&c) {
                out.push(c);
            } else {
                out.extend_from_slice(format!("#{c:02x}").as_bytes());
            }
        }
    };
    match o {
        Object::Null => out.extend_from_slice(b"null"),
        Object::Boolean(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Object::Integer(i) => out.extend_from_slice(i.to_string().as_bytes()),
        Object::Real(r) => out.extend_from_slice(r.to_string().as_bytes()),
        Object::Name(n) => name(out, n),
        Object::String(s, _) => {
            out.push(b'<');
            s.iter()
                .for_each(|b| out.extend_from_slice(format!("{b:02x}").as_bytes()));
            out.push(b'>');
        }
        Object::Array(a) => {
            out.push(b'[');
            for x in a {
                write_pdf(out, x);
                out.push(b' ');
            }
            out.push(b']');
        }
        Object::Dictionary(d) => {
            out.extend_from_slice(b"<<");
            for (k, v) in d.iter() {
                name(out, k);
                out.push(b' ');
                write_pdf(out, v);
                out.push(b' ');
            }
            out.extend_from_slice(b">>");
        }
        Object::Reference((n, g)) => out.extend_from_slice(format!("{n} {g} R").as_bytes()),
        Object::Stream(_) => panic!("a stream is written by its caller"),
    }
}

/// The XMP and the document information of `s` as the file writes them, raw: a protected
/// file's encrypted unless left in the clear.
fn metadata_as_written(s: &Saved) -> (Vec<u8>, Vec<u8>) {
    let catalog = s.doc.catalog().unwrap();
    let xmp = catalog.get(b"Metadata").unwrap().as_reference().unwrap();
    let info = s.doc.trailer.get(b"Info").unwrap().as_reference().unwrap();
    let raw = |id| s.raw_object(id).unwrap().to_vec();
    (raw(xmp), raw(info))
}

/// A protected document whose metadata is in the clear (`/EncryptMetadata false`) is signed,
/// edited, and written out whole before signing (as the app signs such a document when it
/// was edited first), keeping it so: the XMP, which changes with the title, stays readable
/// without the password, and everything else, the title's other copy too, is encrypted;
/// every signature stays valid (#251).
#[test]
fn a_protected_documents_metadata_left_in_the_clear_stays_so_when_signed_and_edited() {
    let form = marked_form();
    for cipher in [Cipher::Aes128, Cipher::Aes256] {
        for open in ["open", ""] {
            let password = Some(open).filter(|p| !p.is_empty());
            let doc = with_metadata_in_the_clear(&form, cipher, open);
            // The shape: the XMP in the clear, the information's title not.
            let (xmp, info) = metadata_as_written(&Saved::protected(doc.clone(), password));
            assert!(contains(&xmp, b"Plain title") && !contains(&info, b"Plain title"));
            sign_seeds(&doc, open);
            let r = SignRequest {
                password,
                reason: Some("Agreed in full".into()),
                ..req(rsa(), field("Approver"))
            };
            let s = sign_document(&doc, None, &r)
                .unwrap_or_else(|e| panic!("{cipher:?} {open:?}: {e:#}"));
            sign_seeds(&s.bytes, open);
            assert!(s.bytes.starts_with(&doc) && !s.rewritten);
            all_valid(&s.bytes, password, 1);
            let saved = Saved::protected(s.bytes.clone(), password);
            saved.assert_not_in_the_clear(&["Agreed in full", "Approver", "Body text"]);
            saved.assert_kept(&["Agreed in full", "Approver", "Body text"]);

            let mut p = Pdf::from_bytes(&s.bytes, password).unwrap();
            p.set_info(&Info {
                title: Some("Contract".into()),
                ..Default::default()
            })
            .unwrap();
            let a = append_edits(&s.bytes, &p, password).unwrap();
            assert!(a.objects > 0 && a.disallowed.is_none());
            let saved = Saved::protected(a.bytes.clone(), password);
            let (xmp, info) = metadata_as_written(&saved);
            assert!(contains(&xmp, b"Contract"), "{cipher:?} {open:?}");
            assert!(!contains(&info, b"Contract"), "{cipher:?} {open:?}");
            saved.assert_not_in_the_clear(&["Agreed in full", "Approver", "Body text"]);
            saved.assert_kept(&["Contract"]);
            let back = Pdf::from_bytes(&a.bytes, password).unwrap();
            assert_eq!(back.info().title.as_deref(), Some("Contract"));
            let rep = verify_signatures(&a.bytes, password, &TrustList::default()).unwrap();
            assert_eq!(rep.signatures[0].status, SigStatus::Valid);

            let mut p = Pdf::from_bytes(&doc, password).unwrap();
            p.set_info(&Info {
                title: Some("Edited first".into()),
                ..Default::default()
            })
            .unwrap();
            let whole = p.to_bytes_keeping_protection().unwrap();
            let s = sign_document(&whole, None, &r).unwrap();
            all_valid(&s.bytes, password, 1);
            let saved = Saved::protected(s.bytes.clone(), password);
            let (xmp, info) = metadata_as_written(&saved);
            assert!(contains(&xmp, b"Edited first"), "{cipher:?} {open:?}");
            assert!(!contains(&info, b"Edited first"), "{cipher:?} {open:?}");
            saved.assert_not_in_the_clear(&["Agreed in full", "Approver", "Body text"]);
        }
    }
}

/// A protected document packed in object streams, as other apps write one, is signed and
/// edited keeping its protection: each revision added is encrypted beside the encrypted
/// object stream, and every signature stays valid (#251).
#[test]
fn a_protected_document_packed_in_object_streams_is_signed_keeping_its_protection() {
    let form = marked_form();
    let marks = ["Approver", "Body text", "Plain title"];
    for cipher in CIPHERS {
        for open in ["open", ""] {
            let password = Some(open).filter(|p| !p.is_empty());
            let doc = packed_and_protected(&form, cipher, open);
            // The shape: no cross-reference table, the objects packed, all of it encrypted.
            assert!(!contains(&doc, b"\nxref\n") && contains(&doc, b"/ObjStm"));
            let base = Saved::protected(doc.clone(), password);
            base.assert_not_in_the_clear(&marks);
            base.assert_kept(&marks);
            sign_seeds(&doc, open);
            let r = SignRequest {
                password,
                reason: Some("Agreed in full".into()),
                ..req(rsa(), field("Approver"))
            };
            let s = sign_document(&doc, None, &r)
                .unwrap_or_else(|e| panic!("{cipher:?} {open:?}: {e:#}"));
            sign_seeds(&s.bytes, open);
            assert!(s.bytes.starts_with(&doc) && !s.rewritten);
            all_valid(&s.bytes, password, 1);
            let saved = Saved::protected(s.bytes.clone(), password);
            saved.assert_not_in_the_clear(&marks);
            saved.assert_not_in_the_clear(&["Agreed in full"]);
            saved.assert_kept(&["Agreed in full"]);

            let mut p = Pdf::from_bytes(&s.bytes, password).unwrap();
            p.set_info(&Info {
                title: Some("Contract".into()),
                ..Default::default()
            })
            .unwrap();
            let a = append_edits(&s.bytes, &p, password).unwrap();
            assert!(a.objects > 0 && a.disallowed.is_none());
            let again = SignRequest {
                password,
                ..req(p256(), new_box(1))
            };
            let s2 = sign_document(&a.bytes, None, &again).unwrap();
            let rep = verify_signatures(&s2.bytes, password, &TrustList::default()).unwrap();
            assert_eq!(rep.signatures.len(), 2);
            assert!(rep.signatures.iter().all(|s| s.status == SigStatus::Valid));
            assert!(rep.signatures[1].covers_whole_file);
            let saved = Saved::protected(s2.bytes.clone(), password);
            saved.assert_not_in_the_clear(&marks);
            saved.assert_not_in_the_clear(&["Agreed in full", "Contract"]);
            saved.assert_kept(&["Contract"]);
            let back = Pdf::from_bytes(&s2.bytes, password).unwrap();
            assert_eq!(back.info().title.as_deref(), Some("Contract"));
            if password.is_some() {
                assert!(Pdf::from_bytes(&s2.bytes, None).is_err(), "{cipher:?}");
            }
        }
    }
}

#[test]
fn a_protected_document_needs_its_password_and_a_new_one_waits_for_a_save() {
    let doc = protect(&base_pdf(), Cipher::Aes128, "open", Restrictions::default());
    refused(
        sign_document(&doc, None, &req(rsa(), new_box(0))),
        "needs its password",
    );
    let wrong = SignRequest {
        password: Some("closed"),
        ..req(rsa(), new_box(0))
    };
    refused(sign_document(&doc, None, &wrong), "needs its password");
    // A password set to be saved with: only writing the whole file can add it.
    let mut p = Pdf::from_bytes(&base_pdf(), None).unwrap();
    p.set_encryption(Some(Encryption {
        user_password: String::new(),
        owner_password: "owner".into(),
        cipher: Cipher::Aes128,
        restrictions: Restrictions::default(),
    }));
    refused(
        sign_document(&base_pdf(), Some(&p), &req(rsa(), new_box(0))),
        "password is set",
    );
}

/// A protected document's own security settings bind when it was opened with its open
/// password, or none: an empty signature field needs filling in forms allowed, a new box
/// or a certification changes too, as Acrobat reads them; its permissions password lifts
/// them (#251).
#[test]
fn a_protected_documents_settings_bind_unless_its_permissions_password_is_given() {
    let form = form_doc(&[("Approver", None)], false);
    let nothing = Restrictions {
        modify: false,
        annotate: false,
        fill_forms: false,
        ..Default::default()
    };
    let filling = Restrictions {
        modify: false,
        annotate: false,
        ..Default::default()
    };
    let certify = |password| SignRequest {
        password,
        certify: Some(Permissions::FormFilling),
        ..req(rsa(), field("Approver"))
    };
    for cipher in [Cipher::Rc4_128, Cipher::Aes128, Cipher::Aes256] {
        let doc = protect(&form, cipher, "", nothing);
        refused(
            sign_document(&doc, None, &req(rsa(), field("Approver"))),
            "don't allow signing its signature fields",
        );
        refused(
            sign_document(&doc, None, &req(rsa(), new_box(1))),
            "don't allow adding a signature box",
        );
        refused(sign_document(&doc, None, &certify(None)), "certifying it");
        let opened = Pdf::from_bytes(&doc, None).unwrap();
        assert!(signing_not_allowed(&opened, None, &field("Approver"), false).is_some());
        assert!(signing_not_allowed(&opened, Some("owner"), &new_box(1), true).is_none());
        let s = sign_document(&doc, None, &certify(Some("owner"))).unwrap();
        all_valid(&s.bytes, None, 1);

        let doc = protect(&form, cipher, "", filling);
        all_valid(&sign(&doc, &req(rsa(), field("Approver"))).bytes, None, 1);
        refused(
            sign_document(&doc, None, &req(rsa(), new_box(1))),
            "don't allow adding a signature box",
        );
    }
    // 40-bit RC4's settings have no bit of their own for filling in forms: commenting
    // allows it.
    let doc = protect(&form, Cipher::Rc4_40, "", filling);
    refused(
        sign_document(&doc, None, &req(rsa(), field("Approver"))),
        "signing its signature fields",
    );
    let commenting = Restrictions {
        modify: false,
        fill_forms: false,
        ..Default::default()
    };
    let doc = protect(&form, Cipher::Rc4_40, "", commenting);
    all_valid(&sign(&doc, &req(rsa(), field("Approver"))).bytes, None, 1);
    // Unprotected documents have no settings to honour.
    let plain = Pdf::from_bytes(&form, None).unwrap();
    assert!(signing_not_allowed(&plain, None, &new_box(1), true).is_none());
}

#[test]
fn an_id_from_an_authority_carries_its_chain() {
    let s = sign(&base_pdf(), &req(issued(), new_box(0)));
    let rep = newest_is_good(&s.bytes, issued());
    assert_eq!(rep.signatures[0].certificates.len(), 2);
    let mut list = TrustList::default();
    list.add(&cert_der("ca"), TrustRole::Authority, None)
        .unwrap();
    let rep = verify_signatures(&s.bytes, None, &list).unwrap();
    assert!(
        matches!(rep.signatures[0].trust, Some(Trust::Authority { .. })),
        "{:?}",
        rep.signatures[0].trust
    );
}

// ------------------------------------------------------------------ certification

#[test]
fn certifies_at_each_level() {
    let doc = form_doc(&[("Approver", None)], false);
    for p in [
        Permissions::NoChanges,
        Permissions::FormFilling,
        Permissions::FormFillingAndComments,
    ] {
        let mut r = req(rsa(), new_box(2));
        r.certify = Some(p);
        let s = sign(&doc, &r);
        let rep = newest_is_good(&s.bytes, rsa());
        assert_eq!(rep.signatures[0].kind, SigKind::Certification(p));
        assert_eq!(rep.certification().map(|(_, q)| q), Some(p));
    }
}

#[test]
fn a_certification_allows_only_what_it_says() {
    let doc = form_doc(&[("Approver", None)], false);
    let certify = |p| {
        let mut r = req(rsa(), new_box(2));
        r.certify = Some(p);
        sign(&doc, &r).bytes
    };
    // Form filling and signing: the existing field can be signed, a new box can't.
    let forms = certify(Permissions::FormFilling);
    let s = sign(&forms, &req(p256(), field("Approver")));
    let rep = newest_is_good(&s.bytes, p256());
    assert!(
        rep.signatures[0].changes_allowed(),
        "{:?}",
        rep.signatures[0].changes
    );
    refused(
        sign_document(&forms, None, &req(p256(), new_box(0))),
        "only in the signature fields it already has",
    );
    // No changes: nothing.
    let none = certify(Permissions::NoChanges);
    refused(
        sign_document(&none, None, &req(p256(), field("Approver"))),
        "allowing no changes",
    );
    // Said before signing, as the app asks; signing in a field is allowed with forms.
    let why = signing_refused(&report(&none));
    assert!(why.is_some_and(|why| why.contains("allowing no changes")));
    assert_eq!(signing_refused(&report(&forms)), None);
    // Certification comes first or not at all.
    let signed = sign(&doc, &req(rsa(), field("Approver"))).bytes;
    let mut r = req(p256(), new_box(2));
    r.certify = Some(Permissions::FormFilling);
    refused(sign_document(&signed, None, &r), "only before anyone signs");
}

// ------------------------------------------------------------------ locks

#[test]
fn a_field_lock_makes_the_named_fields_read_only() {
    let doc = form_doc(
        &[
            ("Approver", Some(lock("Include", &["Name"]))),
            ("Other", None),
        ],
        false,
    );
    let s1 = sign(&doc, &req(p256(), field("Other")));
    let s2 = sign(&s1.bytes, &req(rsa(), field("Approver")));
    let rep = newest_is_good(&s2.bytes, rsa());
    let approver = rep
        .signatures
        .iter()
        .find(|s| s.fields == ["Approver"])
        .unwrap();
    let locks = approver.locks.as_ref().expect("FieldMDP written");
    assert_eq!(locks.action, LockAction::Include);
    assert_eq!(locks.fields, ["Name"]);
    let p = Pdf::from_bytes(&s2.bytes, None).unwrap();
    let name = p
        .form_fields()
        .into_iter()
        .find(|f| f.name == "Name")
        .unwrap();
    assert!(name.read_only);
    // The earlier signature sees the field made read-only as part of signing: allowed.
    let other = &rep.signatures[0];
    assert!(other.changes_allowed(), "{:?}", other.changes);
    assert!(other
        .changes
        .iter()
        .any(|c| c.kind == ChangeKind::FieldMadeReadOnly("Name".into())));
}

#[test]
fn fields_locked_by_a_signer_cant_be_signed() {
    let doc = form_doc(
        &[("Approver", Some(lock("All", &[]))), ("Other", None)],
        false,
    );
    let s = sign(&doc, &req(rsa(), field("Approver")));
    refused(
        sign_document(&s.bytes, None, &req(p256(), field("Other"))),
        "locked the field \"Other\"",
    );
    // A new signature field counts as a change to the locked form.
    refused(
        sign_document(&s.bytes, None, &req(p256(), new_box(2))),
        "don't allow",
    );
}

/// A form with a text field Name, Approver locking Name when signed, and Other, Other
/// signed: Approver is the last signature field left.
fn one_field_left() -> Vec<u8> {
    let lock = Some(lock("Include", &["Name"]));
    let doc = form_doc(&[("Approver", lock), ("Other", None)], false);
    sign(&doc, &req(p256(), field("Other"))).bytes
}

/// `id` signing at `place` and locking the document.
fn locking(id: &UnlockedId, place: SignPlace) -> SignRequest<'_> {
    let mut r = req(id, place);
    r.lock_document = true;
    r
}

/// The dictionary `o` refers to in `bytes`.
fn object_in(bytes: &[u8], o: &Object) -> Dictionary {
    let p = Pdf::from_bytes(bytes, None).unwrap();
    let id = o.as_reference().expect("an object of its own");
    p.doc.get_dictionary(id).unwrap().clone()
}

/// Locking the document while signing (#429), as Acrobat's "Lock document after signing":
/// the field's lock written as Acrobat writes it (an object of its own, every field, no
/// changes after) and the signature's FieldMDP the same. Every field is read-only, the
/// earlier signature takes it all as part of signing, and the document can't be signed
/// again; a change after shows to the locking signature as one it doesn't allow.
#[test]
fn locking_the_document_locks_every_field_and_keeps_earlier_signatures_valid() {
    let s = sign(&one_field_left(), &locking(rsa(), field("Approver"))).bytes;
    let rep = newest_is_good(&s, rsa());
    let approver = rep.signatures.iter().find(|s| s.fields == ["Approver"]);
    assert_eq!(approver.unwrap().locks, Some(FieldLock::document()));
    let other = &rep.signatures[0];
    assert!(other.changes_allowed(), "{:?}", other.changes);

    let w = widget(&s, "Approver");
    let l = object_in(&s, w.get(b"Lock").unwrap());
    let name = |d: &Dictionary, k: &[u8]| d.get(k).unwrap().as_name().unwrap().to_vec();
    assert_eq!(name(&l, b"Type"), b"SigFieldLock");
    assert_eq!(name(&l, b"Action"), b"All");
    assert_eq!(l.get(b"P").unwrap().as_i64().unwrap(), 1);
    assert!(!l.has(b"Fields"));
    let v = object_in(&s, w.get(b"V").unwrap());
    let r = &v.get(b"Reference").unwrap().as_array().unwrap()[0];
    let params = r.as_dict().unwrap().get(b"TransformParams").unwrap();
    let params = params.as_dict().unwrap();
    assert_eq!(name(params, b"Action"), b"All");
    assert_eq!(params.get(b"P").unwrap().as_i64().unwrap(), 1);
    let p = Pdf::from_bytes(&s, None).unwrap();
    let fields = p.form_fields();
    let name_field = fields.iter().find(|f| f.name == "Name").unwrap();
    assert!(name_field.read_only);

    let locked = "locked the document when signing";
    refused(sign_document(&s, None, &req(p256(), new_box(2))), locked);
    // Said before signing, as the app asks; not before the lock.
    assert!(signing_refused(&rep).is_some_and(|why| why.contains(locked)));
    assert_eq!(signing_refused(&report(&one_field_left())), None);
    let later = report(&save(&s, note).bytes);
    let approver = later.signatures.iter().find(|s| s.fields == ["Approver"]);
    assert!(!approver.unwrap().changes_allowed());
}

/// The document is locked only by its last signature (#429): while another signature field
/// is empty, also one added since the file was opened, signing refuses to lock it, as
/// [`sign_locks`] says before; a new box locks it when no field is left. Certifying can't
/// lock it too.
#[test]
fn the_document_is_locked_only_by_its_last_signature() {
    let lock = Some(lock("Include", &["Name"]));
    let doc = form_doc(&[("Approver", lock), ("Other", None)], false);
    let p = Pdf::from_bytes(&doc, None).unwrap();
    let include = |f: &str| FieldLock {
        action: LockAction::Include,
        fields: vec![f.into()],
        permissions: None,
    };
    let want = SignLocks {
        field: Some(include("Name")),
        empty_field: Some("Other".into()),
    };
    assert_eq!(sign_locks(&p, &field("Approver")).unwrap(), want);
    let in_field = sign_document(&doc, None, &locking(rsa(), field("Approver")));
    refused(in_field, "the signature field \"Other\" is still empty");
    let boxed = sign_document(&doc, None, &locking(rsa(), new_box(2)));
    refused(boxed, "the signature field \"Approver\" is still empty");

    // The last one left: allowed, and by a new box when none is left.
    let s = one_field_left();
    let p = Pdf::from_bytes(&s, None).unwrap();
    let locks = sign_locks(&p, &field("Approver")).unwrap();
    assert_eq!(locks.empty_field, None);
    let mut certify = locking(rsa(), field("Approver"));
    certify.certify = Some(Permissions::FormFilling);
    let certified = sign_document(&doc, None, &certify);
    refused(certified, "can't also lock the document");
    let s = sign(&s, &req(rsa(), field("Approver"))).bytes;
    let boxed = sign(&s, &locking(issued(), new_box(2))).bytes;
    let rep = newest_is_good(&boxed, issued());
    assert_eq!(rep.signatures[2].locks, Some(FieldLock::document()));
    let w = rep.signatures[2].fields[0].clone();
    let l = object_in(&boxed, widget(&boxed, &w).get(b"Lock").unwrap());
    assert_eq!(l.get(b"P").unwrap().as_i64().unwrap(), 1);

    // A signature field added since opening counts.
    let mut edited = Pdf::from_bytes(&one_field_left(), None).unwrap();
    let (rect, kind) = ([220.0, 20.0, 290.0, 60.0], NewField::Signature);
    edited.add_form_field(0, kind, rect, None).unwrap();
    let added = sign_document(
        &one_field_left(),
        Some(&edited),
        &locking(rsa(), field("Approver")),
    );
    refused(added, "is still empty");
}

/// Locking the document in a field that has a lock already gives the field a new lock
/// object (#429) and leaves the old one as it was, for another field may share it; the
/// earlier signature takes the new lock as part of signing.
#[test]
fn locking_the_document_gives_a_locked_field_a_new_lock() {
    for shared in [false, true] {
        let doc = form_doc(&[("Approver", None), ("Other", None)], false);
        let mut p = Pdf::from_bytes(&doc, None).unwrap();
        let l = p.doc.add_object(lock("Include", &["Name"]));
        for name in ["Approver", "Other"].iter().take(1 + usize::from(shared)) {
            let id = named(&p, name);
            p.doc.get_dictionary_mut(id).unwrap().set("Lock", l);
        }
        let doc = p.snapshot().unwrap();
        let s = sign(&doc, &req(p256(), field("Other"))).bytes;
        let locked = sign(&s, &locking(rsa(), field("Approver"))).bytes;
        let rep = newest_is_good(&locked, rsa());
        let first = &rep.signatures[0];
        assert!(first.changes_allowed(), "{:?}", first.changes);
        let approver = widget(&locked, "Approver");
        let now = approver.get(b"Lock").unwrap().as_reference().unwrap();
        assert_ne!(now, l, "shared: {shared}");
        let written = object_in(&locked, &Object::Reference(now));
        assert_eq!(written.get(b"P").unwrap().as_i64().unwrap(), 1);
        let kept = object_in(&locked, &Object::Reference(l));
        assert!(!kept.has(b"P") && kept.get(b"Action").unwrap().as_name().unwrap() == b"Include");
        let other = widget(&locked, "Other");
        let other = other.get(b"Lock").and_then(Object::as_reference).ok();
        assert_eq!(other == Some(l), shared, "shared: {shared}");
    }
}

/// A field's lock is read from the document as edited (#429): one chosen since the file
/// was opened is the one signed, and the earlier signature takes it as part of signing.
#[test]
fn a_lock_chosen_since_opening_is_the_one_signed() {
    let doc = form_doc(&[("Approver", None), ("Other", None)], false);
    let s = sign(&doc, &req(p256(), field("Other"))).bytes;
    let mut edited = Pdf::from_bytes(&s, None).unwrap();
    let approver = named(&edited, "Approver");
    let l = edited.doc.add_object(lock("Include", &["Name"]));
    let d = edited.doc.get_dictionary_mut(approver).unwrap();
    d.set("Lock", l);
    let signed = sign_document(&s, Some(&edited), &req(rsa(), field("Approver")));
    let rep = newest_is_good(&signed.unwrap().bytes, rsa());
    let locks = rep.signatures[1].locks.as_ref().unwrap();
    assert_eq!(locks.action, LockAction::Include);
    assert_eq!(locks.fields, ["Name"]);
    let other = &rep.signatures[0];
    assert!(other.changes_allowed(), "{:?}", other.changes);
}

// ------------------------------------------------------------------ past the fields listed

/// How many fields LimarePDF lists.
const LISTED: usize = 10_000;

/// The object whose `/T` is `name`.
fn named(p: &Pdf, name: &str) -> ObjectId {
    let found = p.doc.objects.iter().find(|(_, o)| {
        o.as_dict()
            .and_then(|d| d.get(b"T"))
            .and_then(Object::as_str)
            .is_ok_and(|t| t == name.as_bytes())
    });
    *found.unwrap_or_else(|| panic!("no field {name}")).0
}

/// The form of `p`, a document [`form_doc`] made.
fn form_of(p: &mut Pdf) -> &mut Dictionary {
    let form = p.doc.catalog().unwrap().get(b"AcroForm").unwrap();
    match form.as_reference() {
        Ok(id) => p.doc.get_dictionary_mut(id).unwrap(),
        Err(_) => (p.doc.catalog_mut().unwrap().get_mut(b"AcroForm").unwrap())
            .as_dict_mut()
            .unwrap(),
    }
}

/// `bytes`, a document [`form_doc`] made, with [`LISTED`] empty text fields on its page,
/// sharing one drawing, listed in its form after the fields named in `first` and before
/// the rest, which so come past those LimarePDF lists.
fn crowded(bytes: &[u8], first: &[&str]) -> Vec<u8> {
    let mut p = Pdf::from_bytes(bytes, None).unwrap();
    let small = || -> Object { vec![0.into(), 0.into(), 10.into(), 10.into()].into() };
    let look = p.doc.add_object(lopdf::Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => small() },
        Vec::new(),
    ));
    let fillers: Vec<Object> = (0..LISTED)
        .map(|i| {
            let d = dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx",
                "T" => Object::string_literal(format!("f{i}")), "F" => 4, "Rect" => small(),
                "AP" => dictionary! { "N" => look },
            };
            p.doc.add_object(d).into()
        })
        .collect();
    let first: Vec<ObjectId> = first.iter().map(|n| named(&p, n)).collect();
    let form = form_of(&mut p);
    let rest = (form.get(b"Fields").unwrap().as_array().unwrap().iter())
        .filter(|f| !f.as_reference().is_ok_and(|f| first.contains(&f)))
        .cloned();
    let mut fields: Vec<Object> = first.iter().map(|&f| f.into()).collect();
    fields.extend(fillers.iter().cloned().chain(rest));
    form.set("Fields", fields);
    let page = p.page_ids()[0];
    let page = p.doc.get_dictionary_mut(page).unwrap();
    let mut annots = page.get(b"Annots").unwrap().as_array().unwrap().clone();
    annots.extend(fillers);
    page.set("Annots", annots);
    p.snapshot().unwrap()
}

/// A signature field past those LimarePDF lists is signed by name, and its signature
/// checked. It wasn't found.
#[test]
fn signs_a_field_past_those_listed() {
    let doc = crowded(&form_doc(&[("Approver", None)], false), &[]);
    let s = sign(&doc, &req(rsa(), field("Approver")));
    assert_eq!(s.field, "Approver");
    let rep = newest_is_good(&s.bytes, rsa());
    assert_eq!(rep.signatures[0].fields, ["Approver"]);
}

/// A signer's field lock makes a field past those listed read-only too. It was left
/// fillable.
#[test]
fn a_field_lock_reaches_past_the_fields_listed() {
    let doc = form_doc(&[("Approver", Some(lock("Include", &["Name"])))], false);
    let doc = crowded(&doc, &["Approver"]);
    let s = sign(&doc, &req(rsa(), field("Approver")));
    newest_is_good(&s.bytes, rsa());
    let w = widget(&s.bytes, "Name");
    assert_eq!(w.get(b"Ff").map_or(0, |f| f.as_i64().unwrap()) & 1, 1);
}

/// A new signature field doesn't take the name of one past those listed, here
/// "Signature1" inside a field of no name. It did, so two fields had one name.
#[test]
fn a_new_signature_field_is_named_apart_from_those_past_the_fields_listed() {
    let mut p = Pdf::from_bytes(&form_doc(&[("Signature1", None)], false), None).unwrap();
    let sig = named(&p, "Signature1");
    let top = p.doc.add_object(dictionary! { "Kids" => vec![sig.into()] });
    p.doc.get_dictionary_mut(sig).unwrap().set("Parent", top);
    let form = form_of(&mut p);
    let mut fields = form.get(b"Fields").unwrap().as_array().unwrap().clone();
    fields.retain(|f| f.as_reference().ok() != Some(sig));
    fields.push(top.into());
    form.set("Fields", fields);
    let doc = crowded(&p.snapshot().unwrap(), &[]);

    let s = sign(&doc, &req(rsa(), new_box(2)));
    assert_eq!(s.field, "Signature2");
    newest_is_good(&s.bytes, rsa());
}

/// Signing draws the fields past those listed when the form asks readers to draw its
/// fields, as it does the others, before it stops asking. They were left without a
/// drawing, showing nothing.
#[test]
fn fields_past_those_listed_are_drawn_before_signing_when_the_form_asks() {
    let doc = crowded(&form_doc(&[], true), &[]);
    let s = sign(&doc, &req(rsa(), new_box(2)));
    newest_is_good(&s.bytes, rsa());
    assert!(widget(&s.bytes, "Name").has(b"AP"));
}

// ------------------------------------------------------------------ edits

#[test]
fn form_values_filled_since_opening_ride_along() {
    let doc = form_doc(&[("Other", None)], false);
    let s1 = sign(&doc, &req(p256(), field("Other")));
    let mut p = Pdf::from_bytes(&s1.bytes, None).unwrap();
    p.set_field("Name", FieldValue::Text("Jane Doe".into()))
        .unwrap();
    let s2 = sign_document(&s1.bytes, Some(&p), &req(rsa(), new_box(2))).unwrap();
    let rep = newest_is_good(&s2.bytes, rsa());
    assert!(rep.signatures[0].changes_allowed());
    assert!(kinds(&rep, 0).contains(&ChangeKind::FieldFilled("Name".into())));
    let filled = Pdf::from_bytes(&s2.bytes, None).unwrap();
    let name = filled
        .form_fields()
        .into_iter()
        .find(|f| f.name == "Name")
        .unwrap();
    assert_eq!(name.value, FieldValue::Text("Jane Doe".into()));
}

/// A form filled from a data file (#233) after it was signed is filled in, as by hand: a
/// change the signature allows.
#[test]
fn form_values_imported_since_signing_are_filled_in_as_by_hand() {
    let doc = form_doc(&[("Other", None)], false);
    let s1 = sign(&doc, &req(p256(), field("Other")));
    let mut p = Pdf::from_bytes(&s1.bytes, None).unwrap();
    let data = FormData {
        values: vec![("Name".into(), DataValue::Text("Jane Doe".into()))],
        ..Default::default()
    };
    assert_eq!(p.import_form_data(&data, false).unwrap().filled, 1);
    let s2 = sign_document(&s1.bytes, Some(&p), &req(rsa(), new_box(2))).unwrap();
    let rep = newest_is_good(&s2.bytes, rsa());
    assert!(rep.signatures[0].changes_allowed());
    assert!(kinds(&rep, 0).contains(&ChangeKind::FieldFilled("Name".into())));
}

#[test]
fn disallowed_edits_need_the_signers_consent() {
    let s1 = sign(&base_pdf(), &req(rsa(), new_box(0)));
    let mut p = Pdf::from_bytes(&s1.bytes, None).unwrap();
    p.rotate_pages(&[0], 90).unwrap();
    let e = sign_document(&s1.bytes, Some(&p), &req(p256(), new_box(1))).unwrap_err();
    assert!(format!("{e:#}").contains("don't allow"), "{e:#}");
    // The app tells the signer who will see what, from the error itself.
    let d = e
        .downcast_ref::<DisallowedChanges>()
        .expect("a DisallowedChanges error");
    assert_eq!(d.signers.len(), 1);
    assert!(!d.signers[0].1.is_empty());
    let mut r = req(p256(), new_box(1));
    r.accept_disallowed = true;
    let s2 = sign_document(&s1.bytes, Some(&p), &r).unwrap();
    let rep = newest_is_good(&s2.bytes, p256());
    assert!(!rep.signatures[0].changes_allowed());
}

#[test]
fn fill_and_sign_items_are_finished_or_locked() {
    let stamp = |p: &mut Pdf| {
        let art = SignArt::Typed {
            text: "Jane Doe",
            style: SignStyle::Caveat,
        };
        let s = Stamp::Signature {
            art,
            role: SignRole::Signature,
            color: InkColor::Blue,
            date: false,
        };
        p.add_stamp(0, &s, StampPlace::Centre(200.0, 150.0), "Jane")
            .unwrap();
    };
    // Unsigned: drawn into the page before signing.
    let base = base_pdf();
    let mut p = Pdf::from_bytes(&base, None).unwrap();
    stamp(&mut p);
    let s = sign_document(&base, Some(&p), &req(rsa(), new_box(0))).unwrap();
    assert_eq!(s.finished_items, 1);
    newest_is_good(&s.bytes, rsa());
    assert_eq!(Pdf::from_bytes(&s.bytes, None).unwrap().sign_items(), 0);
    // Signed before: locked in place, which the first signature allows as a comment.
    let s1 = sign(&base, &req(rsa(), new_box(0)));
    let mut p = Pdf::from_bytes(&s1.bytes, None).unwrap();
    stamp(&mut p);
    let s2 = sign_document(&s1.bytes, Some(&p), &req(p256(), new_box(1))).unwrap();
    assert_eq!(s2.finished_items, 0);
    let rep = newest_is_good(&s2.bytes, p256());
    assert!(
        rep.signatures[0].changes_allowed(),
        "{:?}",
        rep.signatures[0].changes
    );
    let after = Pdf::from_bytes(&s2.bytes, None).unwrap();
    assert_eq!(after.sign_items(), 1);
    let locked = after
        .doc
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .filter(|d| {
            d.get(b"Subtype")
                .and_then(Object::as_name)
                .is_ok_and(|s| s == b"Stamp")
        })
        .all(|d| d.get(b"F").and_then(Object::as_i64).unwrap_or(0) & 128 != 0);
    assert!(locked);
}

/// PB-02: a fill-and-sign item past the first 10,000 annotations of its page, which the
/// app shows, is counted, drawn in, and locked like any other.
#[test]
fn fill_and_sign_items_past_the_annotations_shown_are_counted_and_locked() {
    let crowd = |p: &mut Pdf| {
        let page = p.page_ids()[0];
        let had = p.doc.get_dictionary(page).unwrap().get(b"Annots");
        let mut notes = had.map_or(Vec::new(), |a| a.as_array().unwrap().clone());
        notes.extend((0..10_000).map(|_| {
            p.doc
                .add_object(dictionary! {
                    "Type" => "Annot", "Subtype" => "Text",
                    "Rect" => vec![0.into(), 0.into(), 5.into(), 5.into()],
                })
                .into()
        }));
        p.doc.get_dictionary_mut(page).unwrap().set("Annots", notes);
        p.add_sign_text(0, (200.0, 150.0), "Jane Doe", InkColor::Blue, "Jane")
            .unwrap()
    };
    let base = base_pdf();
    let mut p = Pdf::from_bytes(&base, None).unwrap();
    crowd(&mut p);
    assert_eq!(p.sign_items(), 1);
    let s = sign_document(&base, Some(&p), &req(rsa(), new_box(0))).unwrap();
    assert_eq!(s.finished_items, 1);
    // Signed before: locked in place.
    let s1 = sign(&base, &req(rsa(), new_box(0)));
    let mut p = Pdf::from_bytes(&s1.bytes, None).unwrap();
    let item = crowd(&mut p);
    assert_eq!(p.sign_items(), 1);
    let s2 = sign_document(&s1.bytes, Some(&p), &req(p256(), new_box(1))).unwrap();
    newest_is_good(&s2.bytes, p256());
    let after = Pdf::from_bytes(&s2.bytes, None).unwrap();
    let flags = after.doc.get_dictionary(item).unwrap().get(b"F");
    assert!(flags.and_then(Object::as_i64).unwrap_or(0) & 128 != 0);
}

/// PB-112: a fill-and-sign item whose drawing has lost its box (the file changed in another
/// app after it was put down) can't be drawn in, so Finish signing, and Sign digitally, which
/// finishes first, refuse with nothing changed rather than remove it undrawn.
#[test]
fn fill_and_sign_items_that_cannot_be_drawn_in_are_refused_not_removed() {
    // A signature on each of two pages; with `broken`, page 2's drawing without its box.
    let two_pages = |broken: bool| {
        let mut p = Pdf::new();
        p.insert_blank(0, 300.0, 200.0).unwrap();
        p.insert_blank(1, 300.0, 200.0).unwrap();
        let mut drawings = Vec::new();
        for (page, text) in [(0, "Jane Doe"), (1, "J. Doe")] {
            let art = SignArt::Typed {
                text,
                style: SignStyle::Caveat,
            };
            let s = Stamp::Signature {
                art,
                role: SignRole::Signature,
                color: InkColor::Blue,
                date: false,
            };
            let id = p
                .add_stamp(page, &s, StampPlace::Centre(150.0, 100.0), "Jane")
                .unwrap();
            let ap = p.doc.get_dictionary(id).unwrap().get(b"AP").unwrap();
            drawings.push(
                ap.as_dict()
                    .unwrap()
                    .get(b"N")
                    .unwrap()
                    .as_reference()
                    .unwrap(),
            );
        }
        assert_ne!(drawings[0], drawings[1]);
        if broken {
            let s = p.doc.get_object_mut(drawings[1]).unwrap();
            assert!(s.as_stream_mut().unwrap().dict.remove(b"BBox").is_some());
        }
        p.snapshot().unwrap()
    };
    let refused = "LimarePDF can't draw the fill-and-sign item on page 2, so it would be lost; \
                   nothing was changed";
    let bytes = two_pages(true);
    let mut p = Pdf::from_bytes(&bytes, None).unwrap();
    assert_eq!(p.sign_items(), 2);
    let before = p.state_before();
    let finished = p.finish_signing().map_err(|e| format!("{e:#}"));
    let signed = sign_document(&bytes, None, &req(rsa(), new_box(0)))
        .map(|s| s.finished_items)
        .map_err(|e| format!("{e:#}"));
    // Finish signing's result and the items left; Sign digitally's, nothing signed.
    let refusal = Err(refused.to_string());
    assert_eq!(
        (finished, p.sign_items(), signed),
        (refusal.clone(), 2, refusal)
    );
    assert_eq!(p.state_since(&before), []);
    // Control: with their drawings, both are drawn in, on both paths.
    let bytes = two_pages(false);
    let mut p = Pdf::from_bytes(&bytes, None).unwrap();
    assert_eq!(p.finish_signing().unwrap(), 2);
    assert_eq!(p.sign_items(), 0);
    let s = sign_document(&bytes, None, &req(rsa(), new_box(0))).unwrap();
    assert_eq!(s.finished_items, 2);
    newest_is_good(&s.bytes, rsa());
    assert_eq!(Pdf::from_bytes(&s.bytes, None).unwrap().sign_items(), 0);
}

#[test]
fn fields_are_drawn_before_signing_when_the_form_asks_readers_to() {
    let doc = form_doc(&[("Approver", None)], true);
    let s = sign(&doc, &req(rsa(), field("Approver")));
    newest_is_good(&s.bytes, rsa());
    let p = Pdf::from_bytes(&s.bytes, None).unwrap();
    let form = p.doc.catalog().unwrap().get(b"AcroForm").unwrap();
    let form = match form {
        Object::Reference(id) => p.doc.get_dictionary(*id).unwrap(),
        o => o.as_dict().unwrap(),
    };
    assert!(!form.has(b"NeedAppearances"));
    assert!(widget(&s.bytes, "Name").has(b"AP"));
}

// ------------------------------------------------------------------ saving signed documents

/// `bytes` edited by `edit` and saved as the app saves a signed document.
fn save(bytes: &[u8], edit: impl FnOnce(&mut Pdf)) -> AppendedEdits {
    let mut p = Pdf::from_bytes(bytes, None).unwrap();
    edit(&mut p);
    append_edits(bytes, &p, None).unwrap()
}

fn note(p: &mut Pdf) {
    p.add_note(0, (40.0, 40.0), [1.0, 0.8, 0.0], "A comment", "Jane")
        .unwrap();
}

#[test]
fn saving_without_changes_adds_nothing() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let a = save(&s, |_| {});
    assert_eq!(a.objects, 0);
    assert_eq!(a.bytes, s);
    assert!(a.disallowed.is_none());
    // Nor after an undo, which reads the document back from a copy LimarePDF wrote itself.
    let mut p = Pdf::from_bytes(&s, None).unwrap();
    let copy = p.snapshot().unwrap();
    let back = Pdf::from_bytes(&copy, None).unwrap();
    assert_eq!(append_edits(&s, &back, None).unwrap().objects, 0);
}

/// Removing the document information, a change to the trailer alone, is saved after what
/// was signed (R02): the earlier revisions stay byte for byte and the signature valid.
#[test]
fn a_trailer_only_change_is_added_after_what_was_signed() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let titled = Info {
        title: Some("Report".into()),
        ..Info::default()
    };
    // The document information alone, which `set_info` would write into XMP too.
    let a = save(&s, |p| {
        let info = p
            .doc
            .add_object(dictionary! { "Title" => Object::string_literal("Report") });
        p.doc.trailer.set("Info", info);
    });
    assert_eq!(Pdf::from_bytes(&a.bytes, None).unwrap().info(), titled);
    let b = save(&a.bytes, |p| {
        p.doc.trailer.remove(b"Info");
    });
    assert!(b.bytes.len() > a.bytes.len() && b.bytes.starts_with(&a.bytes));
    assert_eq!(
        Pdf::from_bytes(&b.bytes, None).unwrap().info(),
        Info::default()
    );
    assert_eq!(report(&b.bytes).signatures[0].status, SigStatus::Valid);
    // Saving it again adds nothing.
    let again = save(&b.bytes, |p| {
        p.doc.trailer.remove(b"Info");
    });
    assert_eq!(again.bytes, b.bytes);
}

/// Metadata changed after signing (#255): a title, a custom property and the date of the
/// save, in the document information and in XMP made for a document that had none, added
/// after what was signed; the signature stays valid and reports no change it doesn't allow.
#[test]
fn metadata_changes_are_added_after_what_was_signed() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let a = save(&s, |p| {
        let mut m = p.metadata();
        m.info.title = Some("Signed report".into());
        m.custom.push(("Reviewed".into(), "Yes".into()));
        p.set_metadata(&m).unwrap();
        p.stamp_modified().unwrap();
    });
    assert!(a.bytes.starts_with(&s));
    assert!(a.disallowed.is_none());
    let m = Pdf::from_bytes(&a.bytes, None).unwrap().metadata();
    assert_eq!(m.info.title.as_deref(), Some("Signed report"));
    assert_eq!(m.custom, vec![("Reviewed".to_string(), "Yes".to_string())]);
    assert!(m.modified.is_some());
    let r = report(&a.bytes);
    assert_eq!(r.signatures[0].status, SigStatus::Valid);
    assert_eq!(report(&s).signatures[0].status, SigStatus::Valid);
}

#[test]
fn allowed_edits_are_added_after_what_was_signed() {
    let doc = form_doc(&[("Approver", None)], false);
    let s = sign(&doc, &req(rsa(), field("Approver"))).bytes;
    let a = save(&s, |p| {
        note(p);
        p.set_field("Name", FieldValue::Text("Jane Doe".into()))
            .unwrap();
    });
    assert!(a.disallowed.is_none());
    assert!(a.objects > 0 && a.bytes.starts_with(&s));
    let rep = report(&a.bytes);
    let sig = &rep.signatures[0];
    assert_eq!(sig.status, SigStatus::Valid);
    assert!(!sig.covers_whole_file);
    assert!(sig.changes_allowed(), "{:?}", sig.changes);
    let k = kinds(&rep, 0);
    assert!(k.contains(&ChangeKind::CommentAdded), "{k:?}");
    assert!(k.contains(&ChangeKind::FieldFilled("Name".into())), "{k:?}");
    // The saved file is what the next save adds to.
    let b = save(&a.bytes, note);
    assert!(b.disallowed.is_none());
    assert!(b.bytes.starts_with(&a.bytes));
    assert!(report(&b.bytes).signatures[0].changes_allowed());
}

/// [`form_doc`] with a signature field "Approver" and two more text fields in fonts LimarePDF
/// can't write all text in: "City" in Helvetica with no `/Encoding` (ASCII only), and "Sub" in
/// a subset TrueType font, as forms exported from Word or LibreOffice have (none).
fn unwritable_fonts_doc() -> Vec<u8> {
    let mut p = Pdf::from_bytes(&form_doc(&[("Approver", None)], false), None).unwrap();
    let doc = &mut p.doc;
    let page = doc.page_iter().next().unwrap();
    let plain = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let sub = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "ABCDEF+ArialMT",
        "Encoding" => "WinAnsiEncoding", "FirstChar" => 32, "LastChar" => 255,
        "Widths" => vec![Object::Integer(500); 224],
    });
    let mut refs: Vec<Object> = vec![];
    for (name, font, y) in [("City", "Plain", 115), ("Sub", "Sub", 85)] {
        refs.push(
            doc.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx",
                "T" => Object::string_literal(name), "V" => Object::string_literal(""),
                "DA" => Object::string_literal(format!("/{font} 10 Tf 0 g")),
                "Rect" => vec![20.into(), y.into(), 200.into(), (y + 20).into()],
                "P" => page, "F" => 4,
            })
            .into(),
        );
    }
    let annots = doc.get_dictionary_mut(page).unwrap().get_mut(b"Annots");
    annots.unwrap().as_array_mut().unwrap().extend(refs.clone());
    let form = doc.catalog_mut().unwrap().get_mut(b"AcroForm").unwrap();
    let form = form.as_dict_mut().unwrap();
    let fields = form.get_mut(b"Fields").unwrap().as_array_mut().unwrap();
    fields.extend(refs);
    let dr = form.get_mut(b"DR").unwrap().as_dict_mut().unwrap();
    let fonts = dr.get_mut(b"Font").unwrap().as_dict_mut().unwrap();
    fonts.set("Plain", plain);
    fonts.set("Sub", sub);
    p.snapshot().unwrap()
}

/// A fill on a signed form in a field whose own font can't write the text is still only a
/// fill (D-16): the text is written in a standard font named in the appearance alone, and the
/// field's font setting (`/DA`) and the form's fonts (`/DR`) stay as signed.
#[test]
fn a_fill_in_a_standard_font_is_only_a_fill_when_signed() {
    let s = sign(&unwritable_fonts_doc(), &req(rsa(), field("Approver"))).bytes;
    let form_fonts = |b: &[u8]| {
        let p = Pdf::from_bytes(b, None).unwrap();
        let get = |d: &Dictionary, k: &[u8]| -> Dictionary {
            let o = p.doc.dereference(d.get(k).unwrap()).unwrap().1;
            o.as_dict().unwrap().clone()
        };
        let form = get(p.doc.catalog().unwrap(), b"AcroForm");
        format!("{:?}", get(&get(&form, b"DR"), b"Font"))
    };
    for (name, text, font) in [
        ("City", "Montréal", "LimareHelvetica"),
        ("Sub", "Jane Doe", "LimareHelvetica"),
        ("Sub", "Montréal", "LimareHelvetica"),
        // A control: the field's own font takes the text.
        ("Name", "Montréal", "Helv"),
    ] {
        let a = save(&s, |p| {
            p.set_field(name, FieldValue::Text(text.into())).unwrap();
        });
        assert!(a.disallowed.is_none(), "{name} {text}: {:?}", a.disallowed);
        let rep = report(&a.bytes);
        assert_eq!(rep.signatures[0].status, SigStatus::Valid, "{name} {text}");
        let k = kinds(&rep, 0);
        assert_eq!(k, [ChangeKind::FieldFilled(name.into())], "{name} {text}");
        let da = |b: &[u8]| format!("{:?}", widget(b, name).get(b"DA").unwrap());
        assert_eq!(da(&a.bytes), da(&s), "{name} {text}");
        assert_eq!(form_fonts(&a.bytes), form_fonts(&s), "{name} {text}");
        let p = Pdf::from_bytes(&a.bytes, None).unwrap();
        let f = p.form_fields().into_iter().find(|f| f.name == name);
        assert_eq!(f.unwrap().value, FieldValue::Text(text.into()));
        // The appearance writes it in `font`, named in its own resources.
        let w = widget(&a.bytes, name);
        let ap = w.get(b"AP").unwrap().as_dict().unwrap().get(b"N").unwrap();
        let ap = p.doc.get_object(ap.as_reference().unwrap()).unwrap();
        let ap = ap.as_stream().unwrap();
        let content = ap.decompressed_content().unwrap_or(ap.content.clone());
        let content = String::from_utf8_lossy(&content);
        assert!(content.contains(&format!("/{font} 10.0 Tf")), "{content}");
        let res = ap.dict.get(b"Resources").unwrap().as_dict().unwrap();
        let fonts = res.get(b"Font").unwrap().as_dict().unwrap();
        assert!(fonts.has(font.as_bytes()), "{name} {text}: {fonts:?}");
    }
}

/// [`a_fill_in_a_standard_font_is_only_a_fill_when_signed`] in a form whose `LimareHelvetica`
/// is a Symbol font (A-05): the text is still written in Helvetica, under a name of its own in
/// the drawing's resources, and the form stays as signed.
#[test]
fn a_signed_fill_doesnt_use_another_font_under_the_fallback_name() {
    let mut p = Pdf::from_bytes(&unwritable_fonts_doc(), None).unwrap();
    let symbol = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Symbol",
    });
    let form = p.doc.catalog_mut().unwrap().get_mut(b"AcroForm").unwrap();
    let dr = form.as_dict_mut().unwrap().get_mut(b"DR").unwrap();
    let fonts = dr.as_dict_mut().unwrap().get_mut(b"Font").unwrap();
    fonts.as_dict_mut().unwrap().set("LimareHelvetica", symbol);
    let s = sign(&p.snapshot().unwrap(), &req(rsa(), field("Approver"))).bytes;
    let form_fonts = |b: &[u8]| {
        let p = Pdf::from_bytes(b, None).unwrap();
        let get = |d: &Dictionary, k: &[u8]| -> Dictionary {
            let o = p.doc.dereference(d.get(k).unwrap()).unwrap().1;
            o.as_dict().unwrap().clone()
        };
        let form = get(p.doc.catalog().unwrap(), b"AcroForm");
        format!("{:?}", get(&get(&form, b"DR"), b"Font"))
    };
    let a = save(&s, |p| {
        let text = FieldValue::Text("Montréal".into());
        p.set_field("City", text).unwrap();
    });
    assert!(a.disallowed.is_none(), "{:?}", a.disallowed);
    let rep = report(&a.bytes);
    assert_eq!(rep.signatures[0].status, SigStatus::Valid);
    assert_eq!(kinds(&rep, 0), [ChangeKind::FieldFilled("City".into())]);
    let da = |b: &[u8]| format!("{:?}", widget(b, "City").get(b"DA").unwrap());
    assert_eq!(da(&a.bytes), da(&s));
    assert_eq!(form_fonts(&a.bytes), form_fonts(&s));
    let p = Pdf::from_bytes(&a.bytes, None).unwrap();
    let f = p.form_fields().into_iter().find(|f| f.name == "City");
    assert_eq!(f.unwrap().value, FieldValue::Text("Montréal".into()));
    // The drawing writes it in Helvetica as LimarePDF adds it, under the next name.
    let w = widget(&a.bytes, "City");
    let ap = w.get(b"AP").unwrap().as_dict().unwrap().get(b"N").unwrap();
    let ap = p.doc.get_object(ap.as_reference().unwrap()).unwrap();
    let ap = ap.as_stream().unwrap();
    let content = ap.decompressed_content().unwrap_or(ap.content.clone());
    let content = String::from_utf8_lossy(&content);
    assert!(content.contains("/LimareHelvetica1 10.0 Tf"), "{content}");
    assert!(!content.contains("/LimareHelvetica "), "{content}");
    let res = ap.dict.get(b"Resources").unwrap().as_dict().unwrap();
    let fonts = res.get(b"Font").unwrap().as_dict().unwrap();
    let font = p.doc.dereference(fonts.get(b"LimareHelvetica1").unwrap());
    let helvetica = dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    };
    assert_eq!(font.unwrap().1.as_dict().unwrap(), &helvetica);
}

#[test]
fn disallowed_edits_are_named_before_saving() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let a = save(&s, |p| p.rotate_pages(&[0], 90).unwrap());
    let d = a.disallowed.as_ref().expect("the signer is named");
    assert_eq!(d.signers.len(), 1);
    assert!(d.signers[0].0.starts_with('"'), "{:?}", d.signers);
    assert!(!d.signers[0].1.is_empty());
    // Saved anyway: the signature stays valid for what was signed and reports the change.
    let rep = report(&a.bytes);
    assert_eq!(rep.signatures[0].status, SigStatus::Valid);
    assert!(!rep.signatures[0].changes_allowed());
    // A change the signature already reports isn't named again.
    let b = save(&a.bytes, |p| p.rotate_pages(&[0], 90).unwrap());
    assert!(b.disallowed.is_none(), "{:?}", b.disallowed);
    // A new kind of change is.
    let c = save(&a.bytes, |p| p.insert_blank(1, 300.0, 200.0).unwrap());
    assert!(c.disallowed.is_some());
}

#[test]
fn a_certification_decides_what_saving_may_add() {
    for (level, comments) in [
        (Permissions::NoChanges, false),
        (Permissions::FormFilling, false),
        (Permissions::FormFillingAndComments, true),
    ] {
        let mut r = req(rsa(), new_box(0));
        r.certify = Some(level);
        let s = sign(&form_doc(&[], false), &r).bytes;
        let a = save(&s, note);
        assert_eq!(a.disallowed.is_none(), comments, "{level:?}");
        let fill = save(&s, |p| {
            p.set_field("Name", FieldValue::Text("Jane".into()))
                .unwrap()
        });
        assert_eq!(
            fill.disallowed.is_none(),
            level != Permissions::NoChanges,
            "{level:?}"
        );
    }
}

#[test]
fn a_signed_documents_fields_are_drawn_for_display_only() {
    let s = sign(
        &form_doc(&[("Approver", None)], false),
        &req(rsa(), field("Approver")),
    )
    .bytes;
    assert!(!widget(&s, "Name").has(b"AP"));
    let mut p = Pdf::from_bytes(&s, None).unwrap();
    let shown = p.app_snapshot().unwrap();
    assert!(widget(&shown, "Name").has(b"AP"));
    // Showing it changed nothing to save.
    assert_eq!(append_edits(&s, &p, None).unwrap().objects, 0);
}

#[test]
fn a_deleted_comment_stays_deleted_without_being_written_again() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let a = save(&s, note);
    let mut p = Pdf::from_bytes(&a.bytes, None).unwrap();
    assert_eq!(
        p.remove_annotations(None, |x| x.kind == AnnotKind::Note)
            .unwrap(),
        1
    );
    let b = append_edits(&a.bytes, &p, None).unwrap();
    assert!(b.disallowed.is_none());
    assert!(Pdf::from_bytes(&b.bytes, None)
        .unwrap()
        .annotations()
        .iter()
        .all(|x| x.kind != AnnotKind::Note));
    // Saving the same document again adds nothing: the note was already written as gone.
    assert_eq!(append_edits(&b.bytes, &p, None).unwrap().objects, 0);
}

#[test]
fn edits_that_cant_be_added_after_the_signatures_are_refused() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    // A password set: only writing the whole file can add one.
    let mut p = Pdf::from_bytes(&s, None).unwrap();
    p.set_encryption(Some(Encryption {
        user_password: String::new(),
        owner_password: "owner".into(),
        cipher: Cipher::Aes128,
        restrictions: Restrictions::default(),
    }));
    refused(append_edits(&s, &p, None), "password");
    // A protected signed file, without its password.
    let enc = protect(&s, Cipher::Aes128, "open", Restrictions::default());
    let mut opened = Pdf::from_bytes(&enc, Some("open")).unwrap();
    note(&mut opened);
    refused(append_edits(&enc, &opened, None), "needs its password");
    // A damaged one, unless nothing changed.
    let damaged = misplace_startxref(&sign(&table_pdf(), &req(rsa(), new_box(0))).bytes);
    let mut p = Pdf::from_bytes(&damaged, None).unwrap();
    assert_eq!(append_edits(&damaged, &p, None).unwrap().bytes, damaged);
    note(&mut p);
    refused(append_edits(&damaged, &p, None), "damaged");
    // Edits that take a signature away.
    let s = sign(
        &form_doc(&[("Approver", None)], false),
        &req(rsa(), field("Approver")),
    )
    .bytes;
    let mut p = Pdf::from_bytes(&s, None).unwrap();
    p.flatten_form(None).unwrap();
    refused(append_edits(&s, &p, None), "remove 1 of its signatures");
}

/// A one-page document with an empty signature field, written by hand the way some
/// writers write numbers: `300.0`, which lopdf writes back as `300`.
fn handmade_pdf() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0.0 0.0 300.0 200.0] /Contents 4 0 R \
         /Resources << >> /Annots [5 0 R] >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Sig1) /Rect [20.0 20.0 220.0 70.0] \
         /P 3 0 R /F 4 >>",
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for at in offsets {
        out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

#[test]
fn numbers_written_again_without_their_decimals_are_no_change() {
    let s = sign(&handmade_pdf(), &req(rsa(), field("Sig1"))).bytes;
    // The signed version still has the page as written by hand.
    let signed = Pdf::from_bytes(&s, None).unwrap();
    let page = signed.page_ids()[0];
    let media = signed
        .doc
        .get_dictionary(page)
        .unwrap()
        .get(b"MediaBox")
        .unwrap();
    assert!(matches!(media.as_array().unwrap()[2], Object::Real(_)));
    let a = save(&s, note);
    assert!(a.disallowed.is_none());
    assert_eq!(kinds(&report(&a.bytes), 0), [ChangeKind::CommentAdded]);
}

/// A status or a tick set on a comment after signing is a comment change, which an approval
/// signature allows (#244).
#[test]
fn a_status_set_after_signing_is_a_comment_change() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let commented = save(&s, note).bytes;
    let a = save(&commented, |p| {
        let id = p.annotations()[0].id;
        p.set_status(id, ReviewState::Accepted, "Bob").unwrap();
        p.set_ticked(id, true, "Bob").unwrap();
    });
    assert!(a.disallowed.is_none());
    let rep = report(&a.bytes);
    assert_eq!(rep.signatures[0].status, SigStatus::Valid);
    let k = kinds(&rep, 0);
    assert!(
        k.iter().all(|k| *k == ChangeKind::CommentAdded) && !k.is_empty(),
        "{k:?}"
    );
}

/// A polygon, a cloud and a polyline drawn after signing, then a polygon's corner moved,
/// are comment changes, which an approval signature allows (#243).
#[test]
fn polygons_drawn_after_signing_are_comment_changes() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let corners = [(40.0, 40.0), (90.0, 40.0), (60.0, 80.0)];
    let drawn = save(&s, |p| {
        let cloud = ShapeLook {
            cloudy: true,
            ..ShapeLook::default()
        };
        let red = Some([1.0, 0.0, 0.0]);
        for (closed, look) in [
            (true, ShapeLook::default()),
            (true, cloud),
            (false, ShapeLook::default()),
        ] {
            p.add_polygon(0, &corners, closed, red, &look, "Jane")
                .unwrap();
        }
    });
    let moved = save(&drawn.bytes, |p| {
        let id = p.annotations()[0].id;
        p.set_vertices(0, id, &[(40.0, 40.0), (95.0, 45.0), (60.0, 80.0)])
            .unwrap();
    });
    for a in [&drawn, &moved] {
        assert!(a.disallowed.is_none());
        let rep = report(&a.bytes);
        assert_eq!(rep.signatures[0].status, SigStatus::Valid);
        let k = kinds(&rep, 0);
        assert!(
            k.iter().all(|k| *k == ChangeKind::CommentAdded) && !k.is_empty(),
            "{k:?}"
        );
    }
}

/// Rectangles and ellipses turned, and callouts made and changed, after signing are
/// comment changes the signature allows (#247, #243).
#[test]
fn turned_shapes_and_callouts_after_signing_are_comment_changes() {
    let s = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let made = save(&s, |p| {
        let red = Some([1.0, 0.0, 0.0]);
        let look = ShapeLook::default();
        for shape in [Shape::Rect, Shape::Ellipse] {
            let r = [40.0, 40.0, 120.0, 90.0];
            let id = p
                .add_shape_annotation(0, shape, r, red, &look, "Jane")
                .unwrap();
            p.rotate_annotation(0, id, 30.0).unwrap();
        }
        let style = TextStyle::default();
        let box_ = [100.0, 120.0, 180.0, 150.0];
        p.add_callout(0, (40.0, 160.0), box_, "Here", &style, true, "Jane")
            .unwrap();
    });
    let changed = save(&made.bytes, |p| {
        let all = p.annotations();
        let callout = all.iter().find(|a| a.callout.is_some()).unwrap().id;
        p.rotate_annotation(0, all[0].id, 15.0).unwrap();
        p.set_callout_box(0, callout, [110.0, 100.0, 190.0, 130.0])
            .unwrap();
        p.rotate_annotation(0, callout, 90.0).unwrap();
    });
    for a in [&made, &changed] {
        assert!(a.disallowed.is_none());
        let rep = report(&a.bytes);
        assert_eq!(rep.signatures[0].status, SigStatus::Valid);
        let k = kinds(&rep, 0);
        assert!(
            k.iter().all(|k| *k == ChangeKind::CommentAdded) && !k.is_empty(),
            "{k:?}"
        );
    }
}

// ------------------------------------------------------------------ unusual files

/// The base page written with a classic cross-reference table (the test files are
/// otherwise written with cross-reference streams).
fn table_pdf() -> Vec<u8> {
    let mut doc = lopdf::Document::load_mem(&base_pdf()).unwrap();
    doc.reference_table.cross_reference_type = lopdf::xref::XrefType::CrossReferenceTable;
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    assert!(out.windows(6).any(|w| w == b"\nxref\n"));
    out
}

#[test]
fn signs_files_with_cross_reference_tables() {
    let table = table_pdf();
    let s1 = sign(&table, &req(rsa(), new_box(0)));
    let tail = String::from_utf8_lossy(&s1.bytes[table.len()..]).into_owned();
    assert!(
        tail.contains("\nxref\n") && tail.contains("trailer"),
        "a table is appended"
    );
    newest_is_good(&s1.bytes, rsa());
    let s2 = sign(&s1.bytes, &req(p256(), new_box(1)));
    let rep = newest_is_good(&s2.bytes, p256());
    assert!(rep.signatures[0].changes_allowed());
}

#[test]
fn signs_files_with_object_streams() {
    let mut doc = lopdf::Document::load_mem(&base_pdf()).unwrap();
    let mut modern = Vec::new();
    doc.save_modern(&mut modern).unwrap();
    let s1 = sign(&modern, &req(rsa(), new_box(0)));
    let tail = String::from_utf8_lossy(&s1.bytes[modern.len()..]).into_owned();
    assert!(
        tail.contains("/XRef"),
        "a cross-reference stream is appended"
    );
    newest_is_good(&s1.bytes, rsa());
    let s2 = sign(&s1.bytes, &req(p256(), new_box(1)));
    let rep = newest_is_good(&s2.bytes, p256());
    assert!(rep.signatures[0].changes_allowed());
}

/// `b` with its `startxref` a few bytes off: lopdf finds the table nearby and opens the
/// file.
fn misplace_startxref(b: &[u8]) -> Vec<u8> {
    let at = b.windows(9).rposition(|w| w == b"startxref").unwrap() + 10;
    let n: usize = std::str::from_utf8(&b[at..])
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let mut out = b[..at].to_vec();
    out.extend_from_slice(format!("{}\n%%EOF\n", n - 3).as_bytes());
    out
}

#[test]
fn a_damaged_file_is_written_out_in_full_unless_signed() {
    let damage = misplace_startxref;
    let damaged = damage(&table_pdf());
    let s = sign(&damaged, &req(rsa(), new_box(0)));
    assert!(s.rewritten);
    newest_is_good(&s.bytes, rsa());
    let signed = sign(&table_pdf(), &req(rsa(), new_box(0))).bytes;
    refused(
        sign_document(&damage(&signed), None, &req(p256(), new_box(1))),
        "damaged",
    );
}

#[test]
fn signatures_on_turned_pages_read_upright() {
    let mut p = Pdf::from_bytes(&base_pdf(), None).unwrap();
    p.rotate_pages(&[0], 90).unwrap();
    let turned = p.snapshot().unwrap();
    // Shown turned, the page is 200 wide and 300 high.
    let place = SignPlace::NewBox {
        page: 0,
        rect: [10.0, 200.0, 190.0, 260.0],
    };
    let s = sign(&turned, &req(rsa(), place));
    let rep = newest_is_good(&s.bytes, rsa());
    let [x0, y0, x1, y1] = rep.signatures[0].bbox.unwrap();
    assert!((x0 - 10.0).abs() < 0.01 && (y0 - 200.0).abs() < 0.01);
    assert!((x1 - 190.0).abs() < 0.01 && (y1 - 260.0).abs() < 0.01);
    let w = widget(&s.bytes, "Signature1");
    let mk = w.get(b"MK").unwrap().as_dict().unwrap();
    assert_eq!(mk.get(b"R").unwrap().as_i64().unwrap(), 90);
    let (dict, _) = appearance(&s.bytes, "Signature1");
    assert!(dict.has(b"Matrix"));
}

// ------------------------------------------------------------------ hidden content

#[track_caller]
fn shows_one_million(text: &str, what: impl std::fmt::Debug) {
    assert!(
        text.contains("Pay one million") && !text.contains("hundred"),
        "{what:?}: {text:?}"
    );
}

/// LimarePDF drops object 5 in every [`HIDES`] file, as apps following the specification do,
/// and says other apps may show the file differently. lopdf on its own drops the freed ones
/// (since 0.47), and holds the unlisted one.
#[test]
fn limarepdf_shows_what_other_apps_show() {
    let control = Pdf::from_bytes(&hidden_payment(Hide::Not), None).unwrap();
    assert!(control.page_text(0).contains("Pay one hundred"));
    assert_eq!(control.differs(), None);
    for hide in HIDES {
        let bytes = hidden_payment(hide);
        let lopdf = lopdf::Document::load_mem(&bytes).unwrap();
        let unlisted = hide == Hide::StrayUnlisted;
        assert_eq!(lopdf.objects.contains_key(&(5, 0)), unlisted, "{hide:?}");
        let pdf = Pdf::from_bytes(&bytes, None).unwrap();
        assert!(!pdf.doc.objects.contains_key(&(5, 0)), "{hide:?}");
        // The app and the CLI say so.
        assert!(pdf.differs().is_some(), "{hide:?}");
        shows_one_million(&pdf.page_text(0), hide);
    }
}

/// Object 5 listed only by an older hybrid revision's cross-reference stream: lopdf reads that
/// stream as other apps do (0.45 didn't), so LimarePDF shows what they show, signs on top of
/// the file, and checks another app's signature of it.
#[test]
fn an_older_hybrid_revision_reads_as_other_apps_read_it() {
    let bytes = hidden_payment(Hide::OlderHybrid);
    let lopdf = lopdf::Document::load_mem(&bytes).unwrap();
    assert!(lopdf.objects.contains_key(&(5, 0)));
    let pdf = Pdf::from_bytes(&bytes, None).unwrap();
    assert_eq!(pdf.differs(), None);
    assert!(pdf.page_text(0).contains("Pay one hundred"));

    let s = sign(&bytes, &req(rsa(), field("Sign here")));
    assert!(!s.rewritten);
    assert!(s.bytes.starts_with(&bytes));
    newest_is_good(&s.bytes, rsa());

    let signed = sigkit::sign(&bytes, &id("rsa3072"), &Field::default(), &Cms::default());
    let rep = report(&signed);
    let [s] = &rep.signatures[..] else {
        panic!("{} signatures", rep.signatures.len());
    };
    assert!(matches!(s.status, SigStatus::Valid), "{:?}", s.status);
}

/// Signing doesn't build on a file other apps read differently: it writes what LimarePDF shows
/// out in full first, so the signature covers that.
#[test]
fn hidden_content_is_written_out_in_full_before_signing() {
    for hide in HIDES {
        let s = sign(&hidden_payment(hide), &req(rsa(), field("Sign here")));
        assert!(s.rewritten, "{hide:?}");
        newest_is_good(&s.bytes, rsa());
        let back = Pdf::from_bytes(&s.bytes, None).unwrap();
        shows_one_million(&back.page_text(0), hide);
    }
    let s = sign(&hidden_payment(Hide::Not), &req(rsa(), field("Sign here")));
    assert!(!s.rewritten);
}

/// An ordinary deletion: a later revision frees an object nothing uses. Other apps read
/// the file as LimarePDF does, so signing builds on it.
#[test]
fn an_unused_freed_object_doesnt_stop_signing_on_top() {
    let base = hidden_payment(Hide::Not);
    let added = append_raw(&base, &[(9, b"<< /Unused true >>")], &[], &[], "");
    let freed = append_raw(&added, &[], &[9], &[], "");
    assert_eq!(Pdf::from_bytes(&freed, None).unwrap().differs(), None);
    let s = sign(&freed, &req(rsa(), field("Sign here")));
    assert!(!s.rewritten);
    assert!(s.bytes.starts_with(&freed));
    newest_is_good(&s.bytes, rsa());
}

/// The same files signed by another app, which signed the bytes as they are: LimarePDF can't
/// vouch for what that signature covers, and won't add to the file.
#[test]
fn signed_hidden_content_cant_be_checked_or_added_to() {
    for hide in HIDES {
        let signed = sigkit::sign(
            &hidden_payment(hide),
            &id("rsa3072"),
            &Field::default(),
            &Cms::default(),
        );
        let rep = report(&signed);
        let [s] = &rep.signatures[..] else {
            panic!("{hide:?}: {} signatures", rep.signatures.len());
        };
        assert!(
            matches!(&s.status, SigStatus::CantCheck(w) if w.contains("differently")),
            "{hide:?}: {:?}",
            s.status
        );
        refused(
            sign_document(&signed, None, &req(rsa(), field("Sign here"))),
            "differently",
        );
        let mut p = Pdf::from_bytes(&signed, None).unwrap();
        note(&mut p);
        refused(append_edits(&signed, &p, None), "differently");
    }
}

/// Puts a field titled with 64 KiB first in `p`'s form, with `kids` text fields sharing the
/// title: each kid's name holds it, so past 1,024 kids the form holds more than is read of
/// one (2²⁶ steps), and the fields after are left out.
fn large_form_first(p: &mut Pdf, kids: usize) {
    let parent = p.doc.new_object_id();
    let kids: Vec<Object> = (0..kids)
        .map(|i| {
            let t = Object::string_literal(format!("k{i}"));
            let kid = dictionary! { "FT" => "Tx", "T" => t, "V" => "v", "Parent" => parent };
            p.doc.add_object(kid).into()
        })
        .collect();
    let title = Object::string_literal("a".repeat(65_536));
    let field = dictionary! { "T" => title, "Kids" => kids };
    p.doc.objects.insert(parent, field.into());
    let form = p.doc.catalog_mut().unwrap().get_mut(b"AcroForm").unwrap();
    let fields = form.as_dict_mut().unwrap().get_mut(b"Fields").unwrap();
    fields.as_array_mut().unwrap().insert(0, parent.into());
}

/// A form holding more than is read of one may list signatures after what is read:
/// checking its signatures is refused with a typed reason, and so are saving edits on top
/// and signing, in a field or a new box, and with edits that make the form so. Checking
/// found no signature in a signed file, saving took the file for unsigned, and signing went
/// ahead, or failed for a field it took for gone. Read whole, the file checks and signs.
#[test]
fn signatures_past_what_is_read_of_a_form_are_refused() {
    use limarepdf_core::TooComplex;
    let with_form = |kids| {
        let mut p = Pdf::from_bytes(&form_doc(&[("s", None)], false), None).unwrap();
        large_form_first(&mut p, kids);
        p
    };
    let too_complex = |r: limarepdf_core::Result<()>| {
        let e = r.expect_err("must be refused");
        let too = (e.downcast_ref::<TooComplex>()).unwrap_or_else(|| panic!("{e:#}"));
        assert_eq!(
            (too.what, too.limit),
            ("reading the form's fields", 1 << 26)
        );
    };
    for (kids, whole) in [(1_000, true), (1_100, false)] {
        let unsigned = with_form(kids).snapshot().unwrap();
        let signed = sigkit::sign(
            &unsigned,
            &id("rsa3072"),
            &Field::default(),
            &Cms::default(),
        );
        let checked = verify_signatures(&signed, None, &TrustList::default());
        let mut p = Pdf::from_bytes(&signed, None).unwrap();
        note(&mut p);
        let saved = append_edits(&signed, &p, None);
        let in_field = sign_document(&unsigned, None, &req(rsa(), field("s")));
        let in_box = sign_document(&unsigned, None, &req(rsa(), new_box(1)));
        if whole {
            let s = checked.unwrap().signatures;
            assert_eq!(s.len(), 1);
            assert_eq!(s[0].status, SigStatus::Valid, "{:?}", s[0].status);
            saved.unwrap();
            in_field.unwrap();
            in_box.unwrap();
        } else {
            too_complex(checked.map(drop));
            too_complex(saved.map(drop));
            too_complex(in_field.map(drop));
            too_complex(in_box.map(drop));
        }
    }
    let mut grown = with_form(1_000);
    let whole = grown.snapshot().unwrap();
    large_form_first(&mut grown, 100);
    too_complex(sign_document(&whole, Some(&grown), &req(rsa(), field("s"))).map(drop));
    too_complex(sign_document(&whole, Some(&grown), &req(rsa(), new_box(1))).map(drop));
}

// ------------------------------------------------------------------ cross-checks

/// LimarePDF's signatures as poppler's pdfsig and OpenSSL judge them:
/// `cargo test -p limarepdf-core --test all -- --ignored signing::cross_check`.
#[test]
#[ignore]
fn cross_check_with_pdfsig_and_openssl() {
    let dir = tool::Scratch::new("signing-cross");
    let doc = form_doc(&[("Approver", None)], false);
    let rsa1 = sign(&base_pdf(), &req(rsa(), new_box(0))).bytes;
    let mut certified = req(p384(), new_box(2));
    certified.certify = Some(Permissions::FormFilling);
    let cert = sign(&doc, &certified).bytes;
    let files: Vec<(&str, Vec<u8>, usize)> = vec![
        ("rsa.pdf", rsa1.clone(), 1),
        (
            "p256.pdf",
            sign(&base_pdf(), &req(p256(), new_box(0))).bytes,
            1,
        ),
        (
            "issued.pdf",
            sign(&base_pdf(), &req(issued(), new_box(0))).bytes,
            1,
        ),
        ("two.pdf", sign(&rsa1, &req(p384(), new_box(1))).bytes, 2),
        ("certified.pdf", cert.clone(), 1),
        // Saved with a comment and a filled field added after the signature.
        (
            "saved.pdf",
            save(&sign(&doc, &req(rsa(), field("Approver"))).bytes, |p| {
                note(p);
                p.set_field("Name", FieldValue::Text("Jane Doe".into()))
                    .unwrap();
            })
            .bytes,
            1,
        ),
        (
            "certified-then-signed.pdf",
            sign(&cert, &req(rsa(), field("Approver"))).bytes,
            2,
        ),
        // The last signature locking the document (#429).
        (
            "locked.pdf",
            sign(&one_field_left(), &locking(rsa(), field("Approver"))).bytes,
            2,
        ),
    ];
    for (name, bytes, count) in &files {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let out = tool::output(std::process::Command::new("pdfsig").arg(&path))
            .expect("pdfsig installed");
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            text.matches("Signature Validation: Signature is Valid.")
                .count(),
            *count,
            "{name}: {text}"
        );
        openssl_verifies(&dir, bytes, name);
    }
}

/// OpenSSL checks the newest signature's CMS in `bytes` over its byte ranges, with files
/// in `dir`; `name` says which file fails.
#[track_caller]
fn openssl_verifies(dir: &tool::Scratch, bytes: &[u8], name: &str) {
    let [_, b, c, d] = last_range(bytes);
    let raw: Vec<u8> = bytes[b + 1..c - 1]
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect();
    let len = der_len(&raw);
    assert!(
        raw[len..].iter().all(|&x| x == 0),
        "{name}: zero padding only"
    );
    std::fs::write(dir.join("sig.der"), &raw[..len]).unwrap();
    std::fs::write(
        dir.join("data.bin"),
        [&bytes[..b], &bytes[c..c + d]].concat(),
    )
    .unwrap();
    let ok = tool::output(
        std::process::Command::new("openssl")
            .args([
                "cms",
                "-verify",
                "-binary",
                "-noverify",
                "-inform",
                "DER",
                "-in",
            ])
            .arg(dir.join("sig.der"))
            .arg("-content")
            .arg(dir.join("data.bin"))
            .args(["-out", "/dev/null"]),
    )
    .expect("openssl installed")
    .status
    .success();
    assert!(ok, "{name}: openssl cms -verify failed");
}

/// Password-protected documents (#251), protected by LimarePDF and by qpdf with each
/// cipher, with an open password and with only a permissions password: signed, signed
/// again, then saved with a comment added, as poppler's pdfsig and pdftotext, qpdf and
/// OpenSSL read each step. Each keeps the protection it had, its password opening it;
/// every signature is valid, the newest covering the whole file until the comment is
/// saved; qpdf finds no errors and, decrypting it, reads the reason and the comment; and
/// OpenSSL checks the newest CMS:
/// `cargo test -p limarepdf-core --test all -- --ignored signing::cross_check_protected`.
#[test]
#[ignore]
fn cross_check_protected_documents_with_pdfsig_qpdf_and_openssl() {
    use std::process::Command;
    let dir = tool::Scratch::new("signing-protected");
    let path = dir.join("doc.pdf");
    let (plain, protected) = (dir.join("plain.pdf"), dir.join("qpdf.pdf"));
    let mut text = Pdf::from_text("Protected needle", (300.0, 200.0)).unwrap();
    let text = text.to_bytes().unwrap();
    std::fs::write(&plain, &text).unwrap();
    let ran = |c: &mut Command, at: &str| {
        let out = tool::output(c).unwrap_or_else(|e| panic!("{at}: {e}"));
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let errors = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{at}: {said}{errors}");
        said
    };
    // Protected by qpdf: 40 and 128 bits with RC4 are weak, so qpdf has to be told.
    let by_qpdf = |cipher: Cipher, open: &str| {
        let (bits, aes) = match cipher {
            Cipher::Rc4_40 => ("40", ""),
            Cipher::Rc4_128 => ("128", "--use-aes=n"),
            Cipher::Aes128 => ("128", "--use-aes=y"),
            Cipher::Aes256 => ("256", ""),
        };
        let mut c = Command::new("qpdf");
        c.args(["--allow-weak-crypto", "--encrypt", open, "owner", bits]);
        c.args(Some(aes).filter(|a| !a.is_empty())).arg("--");
        ran(c.arg(&plain).arg(&protected), "qpdf --encrypt");
        std::fs::read(&protected).unwrap()
    };
    for cipher in CIPHERS {
        for open in ["open", ""] {
            let password = Some(open).filter(|p| !p.is_empty());
            let made = [
                (
                    "LimarePDF",
                    protect(&text, cipher, open, Restrictions::default()),
                ),
                ("qpdf", by_qpdf(cipher, open)),
            ];
            for (maker, doc) in made {
                let at = format!("{maker}, {cipher:?}, {open:?}");
                let signed = |bytes: &[u8], r: SignRequest| {
                    let r = SignRequest { password, ..r };
                    let s = sign_document(bytes, None, &r);
                    s.unwrap_or_else(|e| panic!("{at}: {e:#}")).bytes
                };
                let reason = SignRequest {
                    reason: Some("Agreed in full".into()),
                    ..req(rsa(), new_box(0))
                };
                let once = signed(&doc, reason);
                let twice = signed(&once, req(p384(), new_box(1)));
                let mut p = Pdf::from_bytes(&twice, password).unwrap();
                note(&mut p);
                let saved = append_edits(&twice, &p, password);
                let saved = saved.unwrap_or_else(|e| panic!("{at}: {e:#}")).bytes;
                // qpdf with the password, reading `path`, writing what `to` names.
                let qpdf = |args: &[&str], to: &[&std::path::Path], at: &str| {
                    let mut c = Command::new("qpdf");
                    c.arg(format!("--password={open}")).args(args).arg(&path);
                    ran(c.args(to), at)
                };
                std::fs::write(&path, &doc).unwrap();
                let protection = qpdf(&["--show-encryption"], &[], &at);
                let steps = [
                    ("signed", &once, 1, true),
                    ("signed again", &twice, 2, true),
                    ("saved", &saved, 2, false),
                ];
                for (step, bytes, count, whole) in steps {
                    let at = format!("{at}, {step}");
                    std::fs::write(&path, bytes).unwrap();
                    let sigs = ran(Command::new("pdfsig").args(["-upw", open]).arg(&path), &at);
                    let valid = sigs.matches("Signature Validation: Signature is Valid.");
                    assert_eq!(valid.count(), count, "{at}: {sigs}");
                    let wholly = sigs.matches("- Total document signed").count();
                    assert_eq!(wholly, usize::from(whole), "{at}: {sigs}");
                    let page = ran(
                        Command::new("pdftotext")
                            .args(["-upw", open])
                            .arg(&path)
                            .arg("-"),
                        &at,
                    );
                    assert!(page.contains("Protected needle"), "{at}: {page:?}");
                    let shown = qpdf(&["--show-encryption"], &[], &at);
                    assert_eq!(shown, protection, "{at}");
                    let checked = qpdf(&["--check"], &[], &at);
                    let fine = checked.contains("No syntax or stream encoding errors");
                    assert!(fine, "{at}: {checked}");
                    let clear = dir.join("clear.pdf");
                    let decrypt = ["--decrypt", "--qdf", "--object-streams=disable"];
                    qpdf(&decrypt, &[clear.as_path()], &at);
                    let read = std::fs::read(&clear).unwrap();
                    assert!(contains(&read, b"Agreed in full"), "{at}: no reason");
                    let commented = contains(&read, b"A comment");
                    assert_eq!(commented, step == "saved", "{at}: the comment");
                    openssl_verifies(&dir, bytes, &at);
                }
            }
        }
    }
}

/// The [`Hide`] files as poppler reads them, before and after LimarePDF signs them:
/// `cargo test -p limarepdf-core --test all -- --ignored signing::cross_check`.
#[test]
#[ignore]
fn cross_check_hidden_content_with_poppler() {
    let dir = tool::Scratch::new("signing-hidden");
    let run = |program: &str, path: &std::path::Path| {
        let extra: &[&str] = if program == "pdftotext" { &["-"] } else { &[] };
        let out = tool::output(std::process::Command::new(program).arg(path).args(extra))
            .expect("poppler installed");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    for hide in HIDES.into_iter().chain([Hide::OlderHybrid]) {
        let path = dir.join(format!("{hide:?}.pdf"));
        // Apps disagree on the hiding originals: poppler 26 follows the specification for the
        // cross-reference stream, but for the others it rebuilds the cross-reference by
        // scanning and shows "Pay one hundred". So LimarePDF vouches for none of them as they
        // are; what it signs reads the same everywhere. The hybrid file poppler reads as
        // LimarePDF does, "Pay one hundred", and LimarePDF signs on top of it.
        let original = hidden_payment(hide);
        let signed = sign(&original, &req(rsa(), field("Sign here"))).bytes;
        std::fs::write(&path, &signed).unwrap();
        let text = run("pdftotext", &path);
        if hide == Hide::OlderHybrid {
            assert!(text.contains("Pay one hundred"), "{text:?}");
        } else {
            shows_one_million(&text, hide);
        }
        let sigs = run("pdfsig", &path);
        assert_eq!(
            sigs.matches("Signature Validation: Signature is Valid.")
                .count(),
            1,
            "{hide:?}: {sigs}"
        );
    }
}

// ---------------------------------------------------------------- timestamps (#249)

/// A stand-in timestamp authority answering with `answers`, and the server it is, as a
/// signer sets it.
fn authority(answers: Vec<Answer>) -> (StandIn, TimestampServer) {
    let s = StandIn::start(answers);
    let server = TimestampServer::parse(&s.address()).unwrap();
    (s, server)
}

/// The elements of `b`, DER one after another: each one's tag, its contents and the whole.
fn elements(mut b: &[u8]) -> Vec<(u8, &[u8], &[u8])> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let head = if b[1] < 0x80 {
            2
        } else {
            2 + usize::from(b[1] & 0x7f)
        };
        let len = der_len(b);
        out.push((b[0], &b[head..len], &b[..len]));
        b = &b[len..];
    }
    out
}

/// Keeps what the stand-in was asked the `n`th time and answered as seeds for the
/// `timestamp_reply` fuzz target, with `value`, the signature value asked for
/// (`StandIn::fuzz_inputs`, fuzz/README.md).
fn seed_reply(stand_in: &StandIn, n: usize, value: &[u8]) {
    for input in stand_in.fuzz_inputs(n, value) {
        crate::common::seeds::seed("timestamp_reply", &input);
    }
}

/// The newest signature's value in `bytes` and the timestamp token its CMS carries.
fn value_and_token(bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let [_, b, c, _] = last_range(bytes);
    let raw: Vec<u8> = bytes[b + 1..c - 1]
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect();
    let info = elements(elements(&raw[..der_len(&raw)])[0].1);
    let signed_data = elements(elements(info[1].1)[0].1);
    let signer = elements(elements(signed_data.last().unwrap().1)[0].1);
    let value = signer.iter().find(|e| e.0 == 0x04).unwrap().1.to_vec();
    let unsigned = signer.iter().find(|e| e.0 == 0xa1).expect("a timestamp");
    let attr = elements(elements(unsigned.1)[0].1);
    (value, elements(attr[1].1)[0].2.to_vec())
}

/// A signature asked to be timestamped carries the authority's token over its value: it
/// stays valid with nothing to warn of, shows the authority's time, and stays so as more
/// signatures are added. The authority is sent the digest of the value and a number,
/// nothing of the document.
#[test]
fn a_signature_is_timestamped_by_the_server_set() {
    let (stand_in, server) = authority(vec![Answer::Grant]);
    let mut bytes = base_pdf();
    for (n, id) in [rsa(), p256(), p384()].into_iter().enumerate() {
        let r = SignRequest {
            timestamp: Some(&server),
            ..req(id, new_box(n))
        };
        let before = chrono::Utc::now() - chrono::Duration::seconds(1);
        bytes = sign(&bytes, &r).bytes;
        let after = chrono::Utc::now() + chrono::Duration::seconds(1);
        all_valid(&bytes, None, n + 1);
        let rep = report(&bytes);
        for (k, s) in rep.signatures.iter().enumerate() {
            let ts = s
                .timestamp
                .as_ref()
                .unwrap_or_else(|| panic!("{n} {k}: timestamped"));
            assert_eq!(
                ts.authority.display_name(),
                "LimarePDF stand-in timestamp authority"
            );
        }
        let ts = rep.signatures.last().unwrap().timestamp.as_ref().unwrap();
        assert!((before..after).contains(&ts.time.to_utc()), "{}", ts.time);
        let (value, _) = value_and_token(&bytes);
        let asked = &stand_in.requests()[n];
        assert!(asked.windows(32).any(|w| w == Hash::Sha256.of(&[&value])));
        assert!(asked.len() < 80, "{} bytes asked", asked.len());
        seed_reply(&stand_in, n, &value);
    }
}

/// A token larger than the room kept for it is asked for again with room for it, over the
/// new signature's value; the signature holds the second token, and checks.
#[test]
fn a_timestamp_larger_than_its_room_is_asked_for_again() {
    let (stand_in, server) = authority(vec![Answer::GrantCarrying(50)]);
    let r = SignRequest {
        timestamp: Some(&server),
        ..req(rsa(), new_box(0))
    };
    let signed = sign(&base_pdf(), &r);
    all_valid(&signed.bytes, None, 1);
    let asked = stand_in.requests();
    assert_eq!(asked.len(), 2);
    assert_ne!(asked[0], asked[1]);
    let (value, token) = value_and_token(&signed.bytes);
    assert!(token.len() > 16 << 10, "{} bytes", token.len());
    let rep = report(&signed.bytes);
    let ts = rep.signatures[0].timestamp.as_ref().unwrap();
    assert_eq!(ts.certificates.len(), 51);
    // Only the second was asked over the value the signature holds.
    seed_reply(&stand_in, 1, &value);
}

/// When no timestamp can be had nothing is signed, and the error, a [`TimestampFailed`],
/// says why.
#[test]
fn without_a_timestamp_nothing_is_signed() {
    let (stand_in, server) = authority(vec![Answer::Refuse]);
    let r = SignRequest {
        timestamp: Some(&server),
        ..req(rsa(), new_box(0))
    };
    let e = sign_document(&base_pdf(), None, &r).unwrap_err();
    seed_reply(&stand_in, 0, &[]);
    let failed = e
        .downcast_ref::<TimestampFailed>()
        .expect("a TimestampFailed");
    assert_eq!(failed.server, "127.0.0.1");
    assert_eq!(
        e.to_string(),
        "no timestamp could be had, so nothing was signed: the timestamp server 127.0.0.1 \
         refused to give a timestamp: request not accepted; it doesn't take the digest used"
    );
}

/// Stopped by the user (the window's Cancel) before the timestamp server is asked, it isn't
/// asked and nothing is signed.
#[test]
fn stopped_signing_asks_for_no_timestamp() {
    let (stand_in, server) = authority(vec![Answer::Grant]);
    let r = SignRequest {
        timestamp: Some(&server),
        ..req(rsa(), new_box(0))
    };
    let e = sign_document_unless(&base_pdf(), None, &r, &|| true).unwrap_err();
    assert_eq!(e.to_string(), "stopped as asked, so nothing was signed");
    assert!(stand_in.requests().is_empty());
}

/// OpenSSL checks the token in timestamped signatures as RFC 3161's (`openssl ts -verify`,
/// trusting the stand-in authority), and Poppler still finds them valid.
#[test]
#[ignore]
fn cross_check_timestamps_with_openssl_and_pdfsig() {
    let dir = tool::Scratch::new("signing-timestamps");
    let (_stand_in, server) = authority(vec![Answer::Grant]);
    for (name, id) in [("rsa", rsa()), ("p256", p256())] {
        let r = SignRequest {
            timestamp: Some(&server),
            ..req(id, new_box(0))
        };
        let bytes = sign(&base_pdf(), &r).bytes;
        let path = dir.join(format!("{name}.pdf"));
        std::fs::write(&path, &bytes).unwrap();
        let out = tool::output(std::process::Command::new("pdfsig").arg(&path))
            .expect("pdfsig installed");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains("Signature Validation: Signature is Valid."),
            "{name}: {text}"
        );
        openssl_verifies(&dir, &bytes, name);

        let (value, token) = value_and_token(&bytes);
        let rep = report(&bytes);
        let authority = &rep.signatures[0].timestamp.as_ref().unwrap().authority;
        std::fs::write(dir.join("value.bin"), &value).unwrap();
        std::fs::write(dir.join("token.der"), &token).unwrap();
        std::fs::write(dir.join("tsa.der"), &authority.der).unwrap();
        let openssl = |args: &[&str]| {
            let mut cmd = std::process::Command::new("openssl");
            cmd.current_dir(dir.path()).args(args);
            tool::output(&mut cmd).expect("openssl installed")
        };
        let pem = openssl(&[
            "x509", "-inform", "DER", "-in", "tsa.der", "-out", "tsa.pem",
        ]);
        assert!(pem.status.success());
        let out = openssl(&[
            "ts",
            "-verify",
            "-data",
            "value.bin",
            "-in",
            "token.der",
            "-token_in",
            "-CAfile",
            "tsa.pem",
        ]);
        let said = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && said.contains("Verification: OK"),
            "{name}: {said}"
        );
    }
}

/// The length of the DER element at the start of `b`.
fn der_len(b: &[u8]) -> usize {
    let n = b[1];
    if n < 0x80 {
        2 + usize::from(n)
    } else {
        let k = usize::from(n & 0x7f);
        2 + k
            + b[2..2 + k]
                .iter()
                .fold(0, |a, &x| (a << 8) | usize::from(x))
    }
}
