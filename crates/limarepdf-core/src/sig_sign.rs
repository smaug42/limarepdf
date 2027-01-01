//! Signing with a digital ID: an ordinary (approval) signature or a certification, in an
//! empty signature field or a new box, written as Acrobat writes it (`adbe.pkcs7.detached`,
//! SHA-256 or SHA-384) in a revision appended to the file (see [`crate::incremental`]),
//! so signatures already in it stay valid. See docs/signatures-in-depth.md.
//!
//! The document's own rules are honoured: a certification that allows no changes, or one
//! that allows only signing in existing fields, and fields locked by earlier signers. A
//! field whose `/Lock` names other fields locks them, as Acrobat does. Before the result is
//! handed out LimarePDF checks it like any signed file: the new signature must be valid and
//! cover the whole file, and every earlier signature must check as it did before.

use crate::annots::{LOCKED, PRINT};
use crate::cms_check::CertInfo;
use crate::cms_write;
use crate::doc::encode_text;
use crate::embed::unwritable;
use crate::form_ap::nums;
use crate::forms::{FieldKind, Reach, READ_ONLY};
use crate::ids::UnlockedId;
use crate::incremental;
use crate::layout::Setter;
use crate::matrix as mx;
use crate::sig_verify::{empty_signature_fields, Lexer, Tok};
use crate::sign::{signature_art, typed_signature};
use crate::tsa;
use crate::{
    verify_signatures, FieldLock, FontChoice, InkColor, Pdf, Permissions, Result, SigKind,
    SigStatus, SignArt, SignRole, SignStyle, SignatureReport, TimestampServer, TrustList,
};
use anyhow::{anyhow, bail, Context};
use chrono::{DateTime, FixedOffset, Utc};
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream, StringFormat};
use std::collections::HashSet;

/// Where a digital signature goes.
#[derive(Clone, Debug, PartialEq)]
pub enum SignPlace {
    /// An empty signature field in the document, by its full name.
    Field(String),
    /// A new signature field: a box on page `page` (zero-based), in displayed-page points
    /// with y down, like [`crate::Widget::bbox`].
    NewBox { page: usize, rect: [f32; 4] },
}

/// A digital signature to add with [`sign_document`].
pub struct SignRequest<'a> {
    pub id: &'a UnlockedId,
    pub place: SignPlace,
    /// Why and where it was signed, as the signer states them (shown by every reader).
    pub reason: Option<String>,
    pub location: Option<String>,
    /// Certify the document (allowed only before anyone has signed it), with what it
    /// allows afterwards, instead of an ordinary signature.
    pub certify: Option<Permissions>,
    /// Lock the document after signing, as Acrobat's "Lock document after signing" does
    /// (#429): every field locked and no changes after, written in the field's lock and in
    /// the signature. Refused when certifying, and while another signature field is empty
    /// (it couldn't be signed after).
    pub lock_document: bool,
    /// The left part of the signature's look: the signer's own signature. `None` writes
    /// the ID's name in handwriting.
    pub art: Option<SignArt<'a>>,
    /// The caller showed the signer that their edits will show as disallowed changes to
    /// earlier signatures, and the signer went ahead. Without it, such signing is refused.
    pub accept_disallowed: bool,
    /// The document's password, for a password-protected file: its open password, or its
    /// permissions password, which also lifts its security settings (see
    /// [`signing_not_allowed`]). The signed file keeps the protection (#251).
    pub password: Option<&'a str>,
    /// A timestamp authority to ask for a timestamp over the signature (#249), which then
    /// shows when it was signed whatever the signer's clock says. When none can be had,
    /// nothing is signed: the error is a [`TimestampFailed`](crate::TimestampFailed).
    pub timestamp: Option<&'a TimestampServer>,
}

/// What signing at a place locks, as signing reads it from the document as edited (#429).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignLocks {
    /// The field's own lock, when the place is a signature field that has one.
    pub field: Option<FieldLock>,
    /// Another signature field still empty: while there is one, signing can't lock the
    /// document, as that field couldn't be signed after.
    pub empty_field: Option<String>,
}

/// What signing `pdf` (the document as edited) at `place` locks, and whether it can lock
/// the document: the rule signing follows, for the app to say before signing.
pub fn sign_locks(pdf: &Pdf, place: &SignPlace) -> Result<SignLocks> {
    let empty = empty_signature_fields(pdf, &pdf.whole_form()?);
    let own = match place {
        SignPlace::Field(name) => Some(name.as_str()),
        SignPlace::NewBox { .. } => None,
    };
    let field = (empty.iter())
        .find(|f| Some(f.name.as_str()) == own)
        .and_then(|f| f.lock.clone());
    let empty_field = (empty.into_iter())
        .find(|f| Some(f.name.as_str()) != own)
        .map(|f| f.name);
    Ok(SignLocks { field, empty_field })
}

/// A signed document.
#[derive(Clone, Debug)]
pub struct SignedDocument {
    pub bytes: Vec<u8>,
    /// The full name of the field signed.
    pub field: String,
    /// Fill-and-sign items drawn into the pages. When the document already had signatures
    /// they are locked in place instead (drawing them in would change page content).
    pub finished_items: usize,
    /// The document had no signatures and its structure couldn't be added to (LimarePDF repaired
    /// it to open it, or other PDF apps may read it differently from LimarePDF), so it was
    /// written out in full before the signature was added.
    pub rewritten: bool,
}

/// What `/ByteRange` holds until the real range is known: wide enough for files up to
/// 10 GB.
const PLACEHOLDER: i64 = 9_999_999_999;
/// The smallest box a signature can be put in, in points.
pub const MIN_SIGNATURE_BOX: f32 = 12.0;
/// Room left in `/Contents` beyond a trial signature's size, for ECDSA values a few bytes
/// longer than the trial's.
const ROOM_MARGIN: usize = 256;
/// Room kept in `/Contents` for a timestamp token: real authorities' are 3 to 8 KB with
/// their certificates. One larger is asked for again, with room for it.
pub(crate) const TOKEN_ROOM: usize = 16 << 10;
/// Room left beyond such a token when it is asked for again, as the next may be a little
/// longer.
pub(crate) const TOKEN_SLACK: usize = 1 << 10;
/// The handwriting a name is written in when the signer gives no signature of their own.
const NAME_STYLE: SignStyle = SignStyle::Caveat;
/// The appearance's resource names.
const FONT: &str = "Helv";
const ART: &str = "Sig";

/// What signing without the timestamp asked for leaves: no signature at all (#249).
const SIGNED_NOTHING: &str = "nothing was signed";

const PASSWORD_SET: &str =
    "a password is set for it to be saved with, and signing adds to the file as it is now; \
     save it with the password and sign the saved copy, or take the password off";

/// Signs `original` (the file as it was opened, read with the request's password when it
/// is password-protected) with the request's digital ID. `edited` is the document as
/// edited since it was opened, if it was; its edits go into the same revision as the
/// signature. A protected file stays protected, its revision encrypted as the file is. The
/// result has been checked as a signed file before it is returned; nothing is ever
/// returned that didn't check.
pub fn sign_document(
    original: &[u8],
    edited: Option<&Pdf>,
    req: &SignRequest,
) -> Result<SignedDocument> {
    sign_document_unless(original, edited, req, &|| false)
}

/// [`sign_document`], asking `stop` before the timestamp server is asked: once it says to
/// stop, the server isn't asked and nothing is signed (an error).
pub fn sign_document_unless(
    original: &[u8],
    edited: Option<&Pdf>,
    req: &SignRequest,
    stop: &dyn Fn() -> bool,
) -> Result<SignedDocument> {
    let now = chrono::Local::now().fixed_offset();
    sign_at(original, edited, req, now, stop)
}

pub(crate) fn sign_at(
    original: &[u8],
    edited: Option<&Pdf>,
    req: &SignRequest,
    now: DateTime<FixedOffset>,
    stop: &dyn Fn() -> bool,
) -> Result<SignedDocument> {
    check_id(&req.id.cert, now.with_timezone(&Utc))?;
    let opened = incremental::open_base(original, req.password)?;
    if edited.is_some_and(|p| p.encryption.is_some()) {
        bail!("{PASSWORD_SET}");
    }
    let before = verify_signatures(original, req.password, &TrustList::default())?;
    check_rules(&before, &opened, req)?;
    if let Some(why) = signing_not_allowed(&opened, req.password, &req.place, req.certify.is_some())
    {
        bail!("{why}");
    }

    let problem = incremental::base_problem(original, &opened);
    let mut pdf = edited.cloned().unwrap_or(opened);
    let mut base = std::borrow::Cow::Borrowed(original);
    let mut rewritten = false;
    if let Some(why) = problem {
        if !before.signatures.is_empty() {
            bail!(
                "{why}, so LimarePDF can't add a signature without breaking the ones already in it"
            );
        }
        base = std::borrow::Cow::Owned(pdf.to_bytes_keeping_protection()?);
        pdf = Pdf::from_bytes(&base, req.password)?;
        rewritten = true;
    }
    // Read from the document as edited, so a lock just chosen is the one signed.
    let locks = sign_locks(&pdf, &req.place)?;
    if let Some(name) = locks.empty_field.as_ref().filter(|_| req.lock_document) {
        bail!(
            "the signature field \"{name}\" is still empty, and locking the document would keep \
             it from being signed"
        );
    }

    let earlier = !before.signatures.is_empty();
    let finished_items = if earlier {
        pdf.lock_sign_items()?;
        0
    } else {
        settle_appearances(&mut pdf)?;
        pdf.finish_signing()?
    };
    let utc = now.with_timezone(&Utc);
    let mut room = cms_write::signed_data(req.id, &[b""], utc)?.len() + ROOM_MARGIN;
    if req.timestamp.is_some() {
        room += TOKEN_ROOM;
    }
    // The document before the signature goes in, for a token too large for its room.
    let mut again = req.timestamp.map(|_| pdf.clone());
    loop {
        let (field, sig_id) = place_signature(&mut pdf, locks.field.clone(), req, room, now)?;
        let appended = incremental::append_revision_with(&base, &pdf.doc, req.password)?;
        let unfilled = Unfilled::new(appended, sig_id, room)?;
        let signed = cms_write::sign(req.id, &unfilled.signed(), utc)?;
        let token = match req.timestamp {
            Some(_) if stop() => bail!("stopped as asked, so {SIGNED_NOTHING}"),
            Some(server) => Some(tsa::timestamp(server, &[signed.value()], SIGNED_NOTHING)?),
            None => None,
        };
        let cms = signed.finish(token.as_deref());
        let Some(bytes) = unfilled.finish(&cms) else {
            match again.take().filter(|_| token.is_some()) {
                Some(before_signature) => {
                    pdf = before_signature;
                    room = cms.len() + TOKEN_SLACK;
                    continue;
                }
                None => bail!("the signature came out larger than the room kept for it"),
            }
        };

        self_check(&base, &bytes, &before, &field, req)?;
        return Ok(SignedDocument {
            bytes,
            field,
            finished_items,
            rewritten,
        });
    }
}

/// LimarePDF signs only with an ID valid at the signing time.
fn check_id(cert: &CertInfo, now: DateTime<Utc>) -> Result<()> {
    let day = |t: DateTime<Utc>| t.format("%Y-%m-%d").to_string();
    if now > cert.not_after {
        bail!(
            "the digital ID expired on {}; LimarePDF doesn't sign with expired IDs (make or import a \
             new one)",
            day(cert.not_after)
        );
    }
    if now < cert.not_before {
        bail!(
            "the digital ID isn't valid until {} (check this computer's clock)",
            day(cert.not_before)
        );
    }
    Ok(())
}

/// Refuses what the document's signatures and certification don't allow, with why.
/// Why the document `rep` checked can't be signed at all, as signing refuses it: its
/// certification allows no changes, or a signature locked it (#429). `None` when it can be,
/// in some place. The app asks before its signing window opens.
pub fn signing_refused(rep: &SignatureReport) -> Option<String> {
    let certified = rep.certification().map(|(_, p)| p);
    if certified == Some(Permissions::NoChanges) {
        let why = "the author certified this document allowing no changes, so it can't be signed";
        return Some(why.into());
    }
    let s = rep
        .signatures
        .iter()
        .find(|s| s.locks.as_ref().is_some_and(FieldLock::locks_document))?;
    let why = "locked the document when signing, so it can't be signed again";
    Some(format!("{} {why}", signer_name(s)))
}

/// Why the security settings of the password-protected document `pdf` don't allow signing
/// it at `place`, or certifying it, as signing refuses it; `None` when they do (#251). They
/// bind only when it was opened with its open password, or none, rather than with its
/// permissions password (`password`), which lifts them. As Acrobat reads them (ISO 32000-1,
/// table 22): signing an empty signature field needs filling in forms allowed (or
/// commenting, which allows it too); a new signature box or a certification needs changes
/// allowed as well.
pub fn signing_not_allowed(
    pdf: &Pdf,
    password: Option<&str>,
    place: &SignPlace,
    certify: bool,
) -> Option<String> {
    use lopdf::Permissions as P;
    let (allowed, revision) = pdf.binding_permissions(password)?;
    // Revision 2 has no separate bit for filling in forms: commenting covers it.
    let fill = allowed.contains(P::ANNOTABLE) || (revision >= 3 && allowed.contains(P::FILLABLE));
    let change = allowed.contains(P::MODIFIABLE) && allowed.contains(P::ANNOTABLE);
    let what = match place {
        _ if certify && !change => "certifying it",
        SignPlace::NewBox { .. } if !change => "adding a signature box to it",
        SignPlace::Field(_) if !fill => "signing its signature fields",
        _ => return None,
    };
    Some(format!(
        "the document's security settings don't allow {what}; its permissions password lifts \
         them"
    ))
}

fn check_rules(rep: &SignatureReport, pdf: &Pdf, req: &SignRequest) -> Result<()> {
    let signed = rep.signatures.len();
    if req.certify.is_some() && signed > 0 {
        bail!(
            "a document can be certified only before anyone signs it, and this one has {signed} \
             signature{}",
            if signed == 1 { "" } else { "s" }
        );
    }
    if let Some(why) = signing_refused(rep) {
        bail!("{why}");
    }
    if rep.certification().is_some() && matches!(req.place, SignPlace::NewBox { .. }) {
        bail!(
            "the author certified this document, which allows signing only in the signature \
             fields it already has"
        );
    }
    if req.lock_document && req.certify.is_some() {
        bail!(
            "a certification says what the document allows after it, so it can't also lock the \
             document"
        );
    }
    match &req.place {
        SignPlace::Field(name) => {
            if rep.signatures.iter().any(|s| s.fields.contains(name)) {
                bail!("the field \"{name}\" is already signed");
            }
            let Some((field, _)) = pdf.whole_form()?.into_iter().find(|(f, _)| &f.name == name)
            else {
                bail!("the document has no field named \"{name}\"");
            };
            if field.kind != FieldKind::Signature {
                bail!("\"{name}\" isn't a signature field");
            }
            if field.read_only {
                bail!("the signature field \"{name}\" is read-only");
            }
            if let Some(s) = rep
                .signatures
                .iter()
                .find(|s| s.locks.as_ref().is_some_and(|l| l.locks(name)))
            {
                bail!(
                    "{} locked the field \"{name}\" when signing, so it can't be signed",
                    signer_name(s)
                );
            }
        }
        SignPlace::NewBox { page, rect } => {
            let page_id = pdf.page_id_at(*page)?;
            let (_, vw, vh) = pdf.vis_down(page_id);
            let [x0, y0, x1, y1] = *rect;
            if !rect.iter().all(|v| v.is_finite())
                || x1 - x0 < MIN_SIGNATURE_BOX
                || y1 - y0 < MIN_SIGNATURE_BOX
            {
                bail!("a signature box must be at least {MIN_SIGNATURE_BOX} points wide and high");
            }
            let slack = 0.5;
            if x0 < -slack || y0 < -slack || x1 > vw + slack || y1 > vh + slack {
                bail!("the signature box must be on the page");
            }
        }
    }
    Ok(())
}

fn signer_name(s: &crate::DigitalSignature) -> String {
    match s.signer.as_ref().map(|c| c.display_name().to_string()) {
        Some(n) => format!("\"{n}\""),
        None => "an earlier signer".into(),
    }
}

/// When the form asks readers to draw fields themselves (`/NeedAppearances`), each reader
/// shows the fields its own way, so what is signed would look different in each. LimarePDF
/// draws them and turns the request off, so every reader shows what LimarePDF showed.
fn settle_appearances(pdf: &mut Pdf) -> Result<()> {
    let asks = pdf
        .acro_form()
        .and_then(|f| f.get(b"NeedAppearances").ok())
        .and_then(|o| pdf.doc.dereference(o).ok())
        .is_some_and(|(_, o)| o.as_bool().unwrap_or(false));
    if asks {
        pdf.refresh_reaching(Reach::Every);
        let form = pdf.acro_form_id()?;
        pdf.doc.get_dictionary_mut(form)?.remove(b"NeedAppearances");
    }
    Ok(())
}

/// Writes the signature dictionary (with placeholders), its field or widget and its
/// appearance, locks and certification; `own` is the field's own lock. Returns the field's
/// name and the dictionary's id.
fn place_signature(
    pdf: &mut Pdf,
    own: Option<FieldLock>,
    req: &SignRequest,
    room: usize,
    now: DateTime<FixedOffset>,
) -> Result<(String, ObjectId)> {
    let root = pdf.doc.trailer.get(b"Root")?.as_reference()?;
    let mut refs: Vec<Object> = Vec::new();
    if let Some(p) = req.certify {
        refs.push(
            dictionary! {
                "Type" => "SigRef",
                "TransformMethod" => "DocMDP",
                "TransformParams" => dictionary! {
                    "Type" => "TransformParams",
                    "P" => p.number(),
                    "V" => Object::Name(b"1.2".to_vec()),
                },
            }
            .into(),
        );
    }
    let name = match &req.place {
        SignPlace::Field(n) => n.clone(),
        SignPlace::NewBox { .. } => pdf.free_field_name("Signature")?,
    };
    // Fields this signature locks: from the field's `/Lock`, or the document's lock, which
    // is written in the field's lock too, as Acrobat writes it.
    let document = req.lock_document.then(FieldLock::document);
    let lock = document.clone().or(own);
    let field_lock = document.map(|l| pdf.doc.add_object(l.field_dict()));
    if let Some(lock) = lock {
        let mut params = lock.entries();
        params.set("Type", "TransformParams");
        params.set("V", Object::Name(b"1.2".to_vec()));
        refs.push(
            dictionary! {
                "Type" => "SigRef",
                "TransformMethod" => "FieldMDP",
                "TransformParams" => params,
                "Data" => root,
            }
            .into(),
        );
        // Read-only in every reader, as Acrobat does. Signature fields stay as they are:
        // the lock itself covers signing them.
        for (field, node) in pdf.whole_form()? {
            if field.name != name
                && field.kind != FieldKind::Signature
                && !field.read_only
                && lock.locks(&field.name)
            {
                let ff = effective_ff(pdf, node.id);
                pdf.doc
                    .get_dictionary_mut(node.id)?
                    .set("Ff", ff | READ_ONLY);
            }
        }
    }

    let cert = &req.id.cert;
    let (byte_range, contents) = placeholder_entries(room);
    let mut sig = dictionary! {
        "Type" => "Sig",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => "adbe.pkcs7.detached",
        "ByteRange" => byte_range,
        "Contents" => contents,
        "M" => Object::string_literal(pdf_date(now)),
        "Name" => text_object(cert.display_name()),
        "Prop_Build" => prop_build(),
    };
    for (key, value) in [("Reason", &req.reason), ("Location", &req.location)] {
        if let Some(v) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            if v.chars().any(char::is_control) {
                bail!(
                    "the {} can't hold line breaks or control characters",
                    key.to_lowercase()
                );
            }
            sig.set(key, text_object(v));
        }
    }
    if !refs.is_empty() {
        sig.set("Reference", refs);
    }
    let sig_id = pdf.doc.add_object(sig);

    let shown = shown_name(cert);
    match &req.place {
        SignPlace::Field(_) => {
            let (_, node) = pdf
                .whole_form()?
                .into_iter()
                .find(|(f, _)| f.name == name)
                .ok_or_else(|| anyhow!("the field \"{name}\" disappeared"))?;
            if node.widgets.is_empty() {
                bail!("the signature field \"{name}\" isn't shown anywhere, so it can't be signed");
            }
            let d = pdf.doc.get_dictionary_mut(node.id)?;
            d.set("V", sig_id);
            if let Some(l) = field_lock {
                d.set("Lock", l);
            }
            for w in node.widgets {
                let d = pdf.doc.get_dictionary(w)?;
                let r = d
                    .get(b"Rect")
                    .ok()
                    .and_then(|o| pdf.rect(o))
                    .ok_or_else(|| anyhow!("the signature field \"{name}\" has no place"))?;
                let rot = d
                    .get(b"MK")
                    .ok()
                    .and_then(|o| pdf.dict_of(o))
                    .and_then(|mk| mk.get(b"R").ok())
                    .and_then(|o| pdf.int_value(o))
                    .unwrap_or(0)
                    .rem_euclid(360);
                let ap = appearance(
                    pdf,
                    (r[2] - r[0]).abs(),
                    (r[3] - r[1]).abs(),
                    rot,
                    &shown,
                    req.art,
                    now,
                )?;
                let d = pdf.doc.get_dictionary_mut(w)?;
                let flags = d.get(b"F").and_then(Object::as_i64).unwrap_or(0);
                d.set("F", flags | LOCKED);
                d.set("AP", dictionary! { "N" => ap });
            }
        }
        SignPlace::NewBox { page, rect } => {
            let page_id = pdf.page_id_at(*page)?;
            let (to_user, _, _) = pdf.vis_down(page_id);
            let r = mx::transform_rect(to_user, *rect);
            let rot = pdf.page_rotation(page_id).rem_euclid(360);
            let ap = appearance(pdf, r[2] - r[0], r[3] - r[1], rot, &shown, req.art, now)?;
            let mut widget = dictionary! {
                "Type" => "Annot",
                "Subtype" => "Widget",
                "FT" => "Sig",
                "T" => text_object(&name),
                "V" => sig_id,
                "F" => PRINT | LOCKED,
                "Rect" => nums(&r),
                "P" => page_id,
                "AP" => dictionary! { "N" => ap },
            };
            if rot != 0 {
                widget.set("MK", dictionary! { "R" => rot });
            }
            if let Some(l) = field_lock {
                widget.set("Lock", l);
            }
            let widget = pdf.doc.add_object(widget);
            pdf.push_annot(page_id, widget)?;
            pdf.add_to_fields(widget)?;
        }
    }
    let form = pdf.acro_form_id()?;
    let form = pdf.doc.get_dictionary_mut(form)?;
    let flags = form.get(b"SigFlags").and_then(Object::as_i64).unwrap_or(0);
    form.set("SigFlags", flags | 3);
    if req.certify.is_some() {
        set_perms(pdf, root, sig_id)?;
    }
    Ok((name, sig_id))
}

/// What a signature dictionary says made it: LimarePDF and its version, as Acrobat's
/// `/Prop_Build` names the app.
pub(crate) fn prop_build() -> Dictionary {
    dictionary! {
        "App" => dictionary! {
            "Name" => "LimarePDF",
            "REx" => Object::string_literal(env!("CARGO_PKG_VERSION")),
        },
        "Filter" => dictionary! { "Name" => "Adobe.PPKLite" },
    }
}

/// A text string: plain when it is ASCII, UTF-16 otherwise.
pub(crate) fn text_object(s: &str) -> Object {
    Object::String(encode_text(s), StringFormat::Literal)
}

/// A field flags value as it applies to a field, inherited from its parents when it has
/// none of its own.
fn effective_ff(pdf: &Pdf, mut id: ObjectId) -> i64 {
    for _ in 0..64 {
        let Ok(d) = pdf.doc.get_dictionary(id) else {
            break;
        };
        if let Some(ff) = d.get(b"Ff").ok().and_then(|o| pdf.int_value(o)) {
            return ff;
        }
        match d.get(b"Parent").and_then(Object::as_reference) {
            Ok(p) => id = p,
            Err(_) => break,
        }
    }
    0
}

/// Points the catalog's `/Perms /DocMDP` at the certification signature.
fn set_perms(pdf: &mut Pdf, root: ObjectId, sig: ObjectId) -> Result<()> {
    let current = pdf.doc.get_dictionary(root)?.get(b"Perms").ok().cloned();
    match current {
        Some(Object::Reference(r)) if pdf.doc.get_dictionary(r).is_ok() => {
            pdf.doc.get_dictionary_mut(r)?.set("DocMDP", sig);
        }
        Some(Object::Dictionary(mut d)) => {
            d.set("DocMDP", sig);
            pdf.doc.get_dictionary_mut(root)?.set("Perms", d);
        }
        None => pdf
            .doc
            .get_dictionary_mut(root)?
            .set("Perms", dictionary! { "DocMDP" => sig }),
        Some(_) => bail!("the document's permissions are damaged"),
    }
    Ok(())
}

/// A PDF date in the signer's time zone, as Acrobat writes it: `D:20261016142305-04'00'`.
pub(crate) fn pdf_date(t: DateTime<FixedOffset>) -> String {
    format!("D:{}{}", t.format("%Y%m%d%H%M%S"), zone(t))
}

/// The time zone as Adobe writes it: `-04'00'`.
fn zone(t: DateTime<FixedOffset>) -> String {
    let secs = t.offset().local_minus_utc();
    let sign = if secs < 0 { '-' } else { '+' };
    let m = secs.unsigned_abs() / 60;
    format!("{sign}{:02}'{:02}'", m / 60, m % 60)
}

/// The signer's name as the appearance writes it, or `None` when it has characters no font
/// can show (the appearance's, Helvetica or its embedded face, and those it falls back
/// to): the line then leaves the name out rather than show it wrongly. Readers show the
/// full name from the certificate.
fn shown_name(cert: &CertInfo) -> Option<String> {
    let n = cert.display_name().trim();
    let shows = unwritable(FontChoice::default(), n).is_empty();
    (shows && !n.is_empty()).then(|| n.to_string())
}

// ---------------------------------------------------------------- appearance

/// The signature's look in a `w` by `h` widget turned `rot` degrees: on the left (or top,
/// in a tall box) the signer's signature, or their name in handwriting; on the right
/// "Digitally signed by NAME" and the date, as Acrobat shows them.
fn appearance(
    pdf: &mut Pdf,
    w: f32,
    h: f32,
    rot: i64,
    name: &Option<String>,
    art: Option<SignArt>,
    now: DateTime<FixedOffset>,
) -> Result<ObjectId> {
    let (w, h, matrix) = match rot {
        90 => (h, w, Some([0.0, 1.0, -1.0, 0.0, 0.0, 0.0])),
        180 => (w, h, Some([-1.0, 0.0, 0.0, -1.0, 0.0, 0.0])),
        270 => (h, w, Some([0.0, -1.0, 1.0, 0.0, 0.0, 0.0])),
        _ => (w, h, None),
    };
    let mut form = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => nums(&[0.0, 0.0, w, h]),
    };
    if let Some(m) = matrix {
        form.set("Matrix", nums(&m));
    }
    if w < 1.0 || h < 1.0 {
        // An invisible signature field: nothing to draw.
        form.set("Resources", Dictionary::new());
        return Ok(pdf.doc.add_object(Stream::new(form, Vec::new())));
    }

    let typed;
    let art = match art {
        Some(a) => Some(a),
        None => match name.as_deref().map(|n| typed_signature(n, NAME_STYLE)) {
            Some(Ok(t)) => {
                typed = t;
                Some(SignArt::Typed {
                    text: &typed,
                    style: NAME_STYLE,
                })
            }
            _ => None,
        },
    };
    const PAD: f32 = 2.0;
    let (art_box, text_box) = match art {
        None => (None, [PAD, PAD, w - PAD, h - PAD]),
        Some(_) if w >= 1.6 * h => (
            Some([PAD, PAD, w / 2.0 - PAD, h - PAD]),
            [w / 2.0 + PAD, PAD, w - PAD, h - PAD],
        ),
        Some(_) => (
            Some([PAD, h / 2.0 + PAD, w - PAD, h - PAD]),
            [PAD, PAD, w - PAD, h / 2.0 - PAD],
        ),
    };

    let mut ops = String::new();
    let mut res = Dictionary::new();
    if let (Some(a), Some([x0, y0, x1, y1])) = (art, art_box) {
        let drawn = signature_art(&a, SignRole::Signature, InkColor::Black, false)?;
        let (aw, ah) = (drawn.w, drawn.h);
        let k = ((x1 - x0) / aw).min((y1 - y0) / ah);
        if k > 0.0 && k.is_finite() {
            let tx = x0 + ((x1 - x0) - aw * k) / 2.0;
            let ty = y0 + ((y1 - y0) - ah * k) / 2.0;
            let id = pdf.add_art(drawn);
            ops += &format!(
                "q {} 0 0 {} {} {} cm /{ART} Do Q\n",
                f(k),
                f(k),
                f(tx),
                f(ty)
            );
            res.set("XObject", dictionary! { ART => id });
        }
    }

    let first = match name {
        Some(n) => format!("Digitally signed by {n}"),
        None => "Digitally signed".to_string(),
    };
    let date = format!("Date: {} {}", now.format("%Y.%m.%d %H:%M:%S"), zone(now));
    let [x0, y0, x1, y1] = text_box;
    let (tw, th) = (x1 - x0, y1 - y0);
    if tw > 2.0 && th > 2.0 {
        let setter = pdf.setter(FontChoice::default(), &format!("{first}{date}"));
        let (size, lines) = fit_text(&setter, &[&first, &date], tw, th);
        let lead = size * LEADING;
        let block = lead * lines.len() as f32;
        let mut y = y0 + (th + block) / 2.0 - size * ASCENT;
        let shown: Vec<&str> = lines.iter().map(String::as_str).collect();
        let pen = pdf.pen_with(&setter, &shown)?;
        let names = pen.names(FONT);
        ops += &format!("0 g BT /{FONT} {} Tf\n", f(size));
        for i in 0..lines.len() {
            let shows = pen.content(i, size, &names);
            ops += &format!("1 0 0 1 {} {} Tm {shows}\n", f(x0), f(y));
            y -= lead;
        }
        ops += "ET\n";
        res.set("Font", pen.font_dict(&names));
    }
    form.set("Resources", res);
    Ok(pdf.doc.add_object(Stream::new(form, ops.into_bytes())))
}

/// Line spacing and the height above the baseline, as shares of the text size.
const LEADING: f32 = 1.15;
const ASCENT: f32 = 0.8;

/// The largest text size (at most 10 points, at least 3) at which `paras`, each broken into
/// lines as `setter` breaks them, fit in `w` by `h` with no word broken, and the lines.
fn fit_text(setter: &Setter, paras: &[&str], w: f32, h: f32) -> (f32, Vec<String>) {
    let mut size = 10.0;
    loop {
        let lines: Vec<String> = (paras.iter())
            .flat_map(|p| setter.lines(p, w, size))
            .collect();
        let words_fit = (paras.iter().flat_map(|p| p.split_whitespace()))
            .all(|word| setter.width(word, size) <= w);
        let fits = lines.len() as f32 * size * LEADING <= h && words_fit;
        if fits || size <= 3.0 {
            return (size, lines);
        }
        size -= 0.25;
    }
}

/// A number for a content stream.
fn f(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

// ---------------------------------------------------------------- finishing

/// What a signature dictionary's `/ByteRange` and `/Contents` hold until its revision is
/// written: the range's placeholder, and `room` bytes of zeros for the signature value. A
/// signature and a document timestamp (`ltv.rs`) are written with these, and finished by
/// [`Unfilled`].
pub(crate) fn placeholder_entries(room: usize) -> (Object, Object) {
    let p = Object::Integer(PLACEHOLDER);
    let range = vec![0.into(), p.clone(), p.clone(), p];
    let contents = Object::String(vec![0; room], StringFormat::Hexadecimal);
    (Object::Array(range), contents)
}

/// A revision written with a signature dictionary's placeholders ([`placeholder_entries`]),
/// its `/ByteRange` filled in: what is to be signed is [`signed`](Self::signed), and
/// [`finish`](Self::finish) writes the signature value into `/Contents`.
pub(crate) struct Unfilled {
    bytes: Vec<u8>,
    /// Where the `/Contents` hex string is, its brackets included.
    contents: (usize, usize),
}

impl Unfilled {
    /// The revision `appended`, holding signature dictionary `id` written with `room` bytes
    /// of room, its byte range filled in to cover the whole file but `/Contents`.
    pub(crate) fn new(
        appended: incremental::Appended,
        id: ObjectId,
        room: usize,
    ) -> Result<Unfilled> {
        let mut bytes = appended.bytes;
        let at = *appended
            .offsets
            .get(&id)
            .context("the signature wasn't written")?;
        let spots = placeholders(&bytes, at, id, room)
            .context("the signature's placeholders weren't found where they were written")?;
        let (b, c) = spots.contents;
        let range = format!("0 {b} {c} {}", bytes.len() - c);
        let slot = spots.byte_range.1 - spots.byte_range.0 - 2;
        if range.len() > slot {
            bail!("the file is too large to sign");
        }
        bytes[spots.byte_range.0 + 1..spots.byte_range.1 - 1]
            .copy_from_slice(format!("{range:<slot$}").as_bytes());
        Ok(Unfilled {
            bytes,
            contents: spots.contents,
        })
    }

    /// The bytes the byte range covers: the file before `/Contents` and after it.
    pub(crate) fn signed(&self) -> [&[u8]; 2] {
        let (b, c) = self.contents;
        [&self.bytes[..b], &self.bytes[c..]]
    }

    /// The file with `value` written into `/Contents`; `None` when `value` is larger than
    /// the room kept for it.
    pub(crate) fn finish(mut self, value: &[u8]) -> Option<Vec<u8>> {
        let (b, c) = self.contents;
        if 2 * value.len() > c - b - 2 {
            return None;
        }
        let hex: String = value.iter().map(|x| format!("{x:02X}")).collect();
        self.bytes[b + 1..b + 1 + hex.len()].copy_from_slice(hex.as_bytes());
        Some(self.bytes)
    }
}

/// Where the placeholders of the signature dictionary written at `at` are: the
/// `/Contents` hex string and the `/ByteRange` array, each as start and end.
struct Spots {
    contents: (usize, usize),
    byte_range: (usize, usize),
}

fn placeholders(bytes: &[u8], at: usize, id: ObjectId, room: usize) -> Option<Spots> {
    let mut lx = Lexer::new(bytes, at);
    let num = |t: Option<(usize, Tok, usize)>| match t {
        Some((_, Tok::Word(w), _)) => std::str::from_utf8(w).ok()?.parse::<u32>().ok(),
        _ => None,
    };
    if num(lx.next())? != id.0 || num(lx.next())? != u32::from(id.1) {
        return None;
    }
    if !matches!(lx.next()?, (_, Tok::Word(b"obj"), _))
        || !matches!(lx.next()?, (_, Tok::DictOpen, _))
    {
        return None;
    }
    let (mut contents, mut byte_range) = (None, None);
    let mut depth = 1usize;
    let mut last_name: Option<&[u8]> = None;
    while depth > 0 {
        let (start, tok, end) = lx.next()?;
        match tok {
            Tok::Hex if depth == 1 && last_name == Some(b"Contents") => {
                contents = Some((start, end));
            }
            Tok::ArrayOpen if depth == 1 && last_name == Some(b"ByteRange") => {
                let mut close = None;
                while let Some((_, t, e)) = lx.next() {
                    match t {
                        Tok::ArrayClose => {
                            close = Some(e);
                            break;
                        }
                        Tok::Word(_) => {}
                        _ => return None,
                    }
                }
                byte_range = Some((start, close?));
            }
            Tok::DictOpen | Tok::ArrayOpen => depth += 1,
            Tok::DictClose | Tok::ArrayClose => depth -= 1,
            _ => {}
        }
        last_name = match tok {
            Tok::Name(n) if depth == 1 => Some(n),
            _ => None,
        };
    }
    let (contents, byte_range) = (contents?, byte_range?);
    let hex_ok = contents.1 - contents.0 == 2 * room + 2
        && bytes[contents.0 + 1..contents.1 - 1]
            .iter()
            .all(|&b| b == b'0');
    let range_text = format!("[0 {PLACEHOLDER} {PLACEHOLDER} {PLACEHOLDER}]");
    let range_ok = &bytes[byte_range.0..byte_range.1] == range_text.as_bytes();
    (hex_ok && range_ok).then_some(Spots {
        contents,
        byte_range,
    })
}

/// Checks the signed file as any signed file is checked, before it is handed out: the new
/// signature valid, of the kind asked for, by the ID's certificate, covering the whole
/// file with nothing changed, and every earlier signature as it was.
fn self_check(
    base: &[u8],
    bytes: &[u8],
    before: &SignatureReport,
    field: &str,
    req: &SignRequest,
) -> Result<()> {
    let fail = |why: String| {
        anyhow!("the signed document didn't check correctly ({why}); nothing was written")
    };
    if !bytes.starts_with(base) {
        return Err(fail("earlier bytes changed".into()));
    }
    let after = verify_signatures(bytes, req.password, &TrustList::default())
        .map_err(|e| fail(format!("{e:#}")))?;
    if after.signatures.len() != before.signatures.len() + 1 {
        return Err(fail("it doesn't have exactly one more signature".into()));
    }
    let new = after
        .signatures
        .iter()
        .find(|s| s.fields.iter().any(|f| f == field))
        .ok_or_else(|| fail("the new signature wasn't found".into()))?;
    if new.status != SigStatus::Valid {
        return Err(fail(format!("the new signature is {:?}", new.status)));
    }
    if !new.covers_whole_file || !new.changes.is_empty() || !new.warnings.is_empty() {
        return Err(fail(format!(
            "the new signature has warnings or later changes: {:?} {:?}",
            new.warnings, new.changes
        )));
    }
    if new.signer.as_ref().map(|c| &c.der) != Some(&req.id.cert.der) {
        return Err(fail("the new signature names another certificate".into()));
    }
    let kind = match req.certify {
        Some(p) => SigKind::Certification(p),
        None => SigKind::Approval,
    };
    if new.kind != kind {
        return Err(fail(format!("the new signature is a {:?}", new.kind)));
    }
    let locks_document = new.locks.as_ref().is_some_and(FieldLock::locks_document);
    if req.lock_document && !locks_document {
        return Err(fail("the new signature doesn't lock the document".into()));
    }
    let disallowed = newly_disallowed(before, &after).map_err(fail)?;
    if !disallowed.is_empty() && !req.accept_disallowed {
        return Err(DisallowedChanges {
            signers: disallowed,
        }
        .into());
    }
    Ok(())
}

/// Compares the earlier signatures (`before`) with the same signatures in a later version
/// of the file (`after`): each must be there and check as it did. Returns each signer
/// whose signature reports changes it doesn't allow that it didn't report before, with
/// those changes. `Err` says which signature didn't check as before.
pub(crate) fn newly_disallowed(
    before: &SignatureReport,
    after: &SignatureReport,
) -> std::result::Result<Vec<(String, Vec<String>)>, String> {
    let mut out = Vec::new();
    for old in &before.signatures {
        let now = after
            .signatures
            .iter()
            .find(|s| s.fields == old.fields && s.byte_range == old.byte_range)
            .ok_or_else(|| format!("the signature by {} is missing", signer_name(old)))?;
        if now.status != old.status {
            return Err(format!(
                "the signature by {} changed from {:?} to {:?}",
                signer_name(old),
                old.status,
                now.status
            ));
        }
        let known: HashSet<String> = old
            .changes
            .iter()
            .filter(|c| !c.allowed())
            .map(|c| c.to_string())
            .collect();
        let mut new: Vec<String> = Vec::new();
        for c in now.changes.iter().filter(|c| !c.allowed()) {
            let c = c.to_string();
            if !known.contains(&c) && !new.contains(&c) {
                new.push(c);
            }
        }
        if !new.is_empty() {
            out.push((signer_name(old), new));
        }
    }
    Ok(out)
}

/// Signing was refused because the edits going into the signed revision would make
/// earlier signatures report changes they don't allow. Nothing was written. The caller
/// can tell the signer, and sign again with [`SignRequest::accept_disallowed`] if they
/// go ahead. Found with `error.downcast_ref::<DisallowedChanges>()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisallowedChanges {
    /// Each earlier signer (quoted name, or "an earlier signer") and the changes their
    /// signature would report.
    pub signers: Vec<(String, Vec<String>)>,
}

impl std::fmt::Display for DisallowedChanges {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let parts: Vec<String> = self
            .signers
            .iter()
            .map(|(who, what)| format!("{who}'s signature would report {}", what.join("; ")))
            .collect();
        write!(
            f,
            "signing now would make earlier signatures report changes they don't allow ({}); \
             nothing was written",
            parts.join(", and ")
        )
    }
}

impl std::error::Error for DisallowedChanges {}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn dates_are_written_as_acrobat_writes_them() {
        let west = FixedOffset::west_opt(4 * 3600).unwrap();
        let t = west.with_ymd_and_hms(2026, 10, 16, 14, 23, 5).unwrap();
        assert_eq!(pdf_date(t), "D:20261016142305-04'00'");
        let east = FixedOffset::east_opt(5 * 3600 + 30 * 60).unwrap();
        let t = east.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        assert_eq!(pdf_date(t), "D:20260102030405+05'30'");
        assert_eq!(
            zone(
                Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                    .unwrap()
                    .fixed_offset()
            ),
            "+00'00'"
        );
    }

    #[test]
    fn text_is_wrapped_and_sized_to_fit() {
        let paras = ["Digitally signed by Jane Doe", "Date: 2026.10.16"];
        let setter = Setter::new(FontChoice::default(), &paras.concat(), None);
        let (size, lines) = fit_text(&setter, &paras, 80.0, 40.0);
        assert!(lines.len() >= 2, "{lines:?}");
        assert!((3.0..=10.0).contains(&size));
        assert!(lines.iter().all(|l| setter.width(l, size) <= 80.0));
        assert!(lines.len() as f32 * size * LEADING <= 40.0);
        // Too little room: the smallest size, as many lines as needed.
        let (size, _) = fit_text(&setter, &paras[..1], 20.0, 4.0);
        assert_eq!(size, 3.0);
        // A word too wide shrinks the text before it is broken.
        let (size, lines) = fit_text(&setter, &["Doe"], 12.0, 40.0);
        assert!(size < 10.0 && lines == ["Doe"], "{size} {lines:?}");
    }

    #[test]
    fn names_the_font_cant_show_are_left_out() {
        let cert = |name: &str| CertInfo {
            subject: String::new(),
            common_name: Some(name.into()),
            organisation: None,
            email: None,
            issuer: String::new(),
            issuer_common_name: None,
            serial: String::new(),
            not_before: Utc::now(),
            not_after: Utc::now(),
            sha256: String::new(),
            self_issued: true,
            key: String::new(),
            key_bits: 0,
            der: Vec::new(),
        };
        assert_eq!(
            shown_name(&cert("Zoë Müller")).as_deref(),
            Some("Zoë Müller")
        );
        // Beyond WinAnsi, in the embedded face.
        assert_eq!(
            shown_name(&cert("Šárka Dvořák")).as_deref(),
            Some("Šárka Dvořák")
        );
        assert_eq!(shown_name(&cert("Ζωή")).as_deref(), Some("Ζωή"));
        assert_eq!(shown_name(&cert("Юлия")).as_deref(), Some("Юлия"));
        // Characters no font has, scripts not written yet, control characters and emoji
        // sequences. (Characters the face lacks go to another installed font.)
        assert_eq!(shown_name(&cert("Jo \u{2FFFE}")), None);
        assert_eq!(shown_name(&cert("שרה")), None);
        assert_eq!(shown_name(&cert("Jo\u{7}e")), None);
        assert_eq!(shown_name(&cert("Jo 👍🏽")), None);
    }

    #[test]
    fn only_the_placeholders_in_the_signature_object_are_found() {
        let room = 4;
        let zeros = "0".repeat(2 * room);
        let range = format!("[0 {PLACEHOLDER} {PLACEHOLDER} {PLACEHOLDER}]");
        let decoy = format!("5 0 obj\n<</ByteRange{range}/Contents<{zeros}>>>\nendobj\n");
        let real = format!(
            "6 0 obj\n<</Type/Sig/Reference[<</Contents<{zeros}>>>]/ByteRange{range}/Contents<{zeros}>/M(x)>>\nendobj\n"
        );
        let bytes = format!("{decoy}{real}").into_bytes();
        let at = decoy.len();
        let s = placeholders(&bytes, at, (6, 0), room).unwrap();
        // The top-level entries, not the decoy object's or the nested dictionary's.
        let top = at + real.rfind("/Contents<").unwrap() + "/Contents".len();
        assert_eq!(s.contents, (top, top + 2 * room + 2));
        let br = at + real.find("/ByteRange[").unwrap() + "/ByteRange".len();
        assert_eq!(s.byte_range, (br, br + range.len()));
        // The wrong object, or the wrong size: not found.
        assert!(placeholders(&bytes, 0, (6, 0), room).is_none());
        assert!(placeholders(&bytes, at, (6, 0), room + 1).is_none());
    }
}
