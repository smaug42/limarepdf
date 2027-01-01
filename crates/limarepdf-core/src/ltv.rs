//! Adding long-term validation to a signed document (#252), as Acrobat's "Add verification
//! information" and PAdES's long-term formats do: the certificates of each trusted signer's
//! and timestamp authority's chain, and the answers saying whether each was withdrawn, from the
//! document and from asking the servers the certificates name (`revocation.rs`), written into
//! the document's validation information (`/DSS`, with a `/VRI` entry for each signature);
//! then a document timestamp from the timestamp server set, and a second revision with that
//! authority's own answers. The signatures can then be checked offline, and, with the
//! timestamp, after their certificates expire.
//!
//! Everything is added in revisions appended to the file (`incremental.rs`), so every
//! signature stays valid: validation information and document timestamps are what the rules
//! allow after any signature, a certification allowing no changes too. Before the result is
//! handed out it is checked like any signed file: every earlier signature as it was, the
//! document timestamp valid, and each signature the answers had covered checking offline from
//! what the result holds alone. Nothing that didn't check is ever handed out.
//!
//! What can be had is added (#252's Q4 A), and each signature says whether it will check
//! offline; with no timestamp server set, the validation information goes in alone (Q5 B).

use crate::annots::{LOCKED, PRINT};
use crate::cms_check::{Cert, CertInfo, DigestAlg};
use crate::incremental;
use crate::revocation::{self, AnswerKind, OnlineAnswers, RevocationCheck, RevocationStatus};
use crate::sig_sign::{
    newly_disallowed, placeholder_entries, prop_build, text_object, Unfilled, TOKEN_ROOM,
    TOKEN_SLACK,
};
use crate::sig_verify::{DigitalSignature, SigKind, SigStatus, SignatureReport};
use crate::trust::{Trust, TrustList};
use crate::tsa::{self, TimestampServer};
use crate::{verify_signatures, Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream};
use std::collections::HashMap;

/// The most of the validation information's streams read to know what it holds already,
/// each and together: as checking reads them.
const MOST_STREAM: usize = 20 << 20;
const MOST_STREAMS: usize = 64 << 20;
/// What adding long-term validation leaves when no timestamp can be had.
const ADDED_NOTHING: &str = "no long-term validation was added";

/// What adding long-term validation needs besides the document.
pub struct ValidationRequest<'a> {
    /// The document's password, for a password-protected file: its open password, or its
    /// permissions password. The result keeps the protection.
    pub password: Option<&'a str>,
    /// Whom the user trusts: answers are fetched and added for the chains of the signers and
    /// timestamp authorities it vouches for.
    pub trust: &'a TrustList,
    /// The timestamp server for the document timestamp that makes the information last after
    /// the certificates expire; with none, the validation information is added alone. When a
    /// server is set and no timestamp can be had, nothing is added: the error is a
    /// [`TimestampFailed`](crate::TimestampFailed).
    pub timestamp: Option<&'a TimestampServer>,
}

/// A document with long-term validation added, checked, not yet saved.
#[derive(Clone, Debug)]
pub struct Validated {
    pub bytes: Vec<u8>,
    /// Each signature and document timestamp the result holds, in signing order (the
    /// document timestamp added, if one was, last), with whether it checks offline.
    pub signatures: Vec<OfflineCheck>,
    /// The field holding the document timestamp added, if one was.
    pub timestamp: Option<String>,
    /// What was added to the validation information.
    pub added: ValidationAdded,
}

/// What was added to a document's validation information: how many certificates, OCSP
/// answers and certificate revocation lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ValidationAdded {
    pub certs: usize,
    pub ocsps: usize,
    pub crls: usize,
}

impl ValidationAdded {
    fn is_empty(&self) -> bool {
        *self == ValidationAdded::default()
    }
}

/// Whether a signature checks offline from what its document holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfflineCheck {
    /// The field holding it.
    pub field: String,
    /// Its signer's name; the timestamp authority's, for a document timestamp.
    pub signer: String,
    pub kind: SigKind,
    /// `None` when it checks offline: valid, its signer trusted, and whether each certificate
    /// of its chains (and of its timestamp's, when that is trusted) was withdrawn shown by
    /// answers the document holds. Else why not, in words.
    pub not_offline: Option<String>,
}

/// Adding long-term validation found nothing to add, and no timestamp server was set: every
/// signature checks offline already, or none could be helped. Each signature says why.
/// Nothing was written. Found with `error.downcast_ref::<NothingToAdd>()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NothingToAdd {
    pub signatures: Vec<OfflineCheck>,
}

impl std::fmt::Display for NothingToAdd {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let not: Vec<String> = (self.signatures.iter())
            .filter_map(|s| Some(format!("{}: {}", who(s), s.not_offline.as_ref()?)))
            .collect();
        if not.is_empty() {
            write!(
                f,
                "every signature checks offline already from what the document holds, so \
                 there's nothing to add"
            )
        } else {
            write!(f, "there's nothing to add ({})", not.join("; "))
        }
    }
}

impl std::error::Error for NothingToAdd {}

/// A signature, as messages name it.
fn who(s: &OfflineCheck) -> String {
    let what = match s.kind {
        SigKind::DocumentTimestamp => "the document timestamp",
        _ => "the signature",
    };
    format!("{what} by \"{}\" in \"{}\"", s.signer, s.field)
}

/// Adds long-term validation to `original` (the file as it was opened, read with the
/// request's password when it is protected): asks the servers its trusted chains'
/// certificates name (over plain HTTP, no proxy, each at most 30 seconds, as
/// [`SignatureReport::ask_online`] says, and 2 minutes in all, its second round for the
/// document timestamp's authority included), and the timestamp server for a document
/// timestamp. Blocks: run it off the UI thread. The result has been checked before it is
/// returned.
pub fn add_validation(original: &[u8], req: &ValidationRequest) -> Result<Validated> {
    add_validation_unless(original, req, &|| false)
}

/// [`add_validation`], asking `stop` before each request and before the timestamp: once it
/// says to stop, nothing more is asked and nothing is added (an error).
pub fn add_validation_unless(
    original: &[u8],
    req: &ValidationRequest,
    stop: &dyn Fn() -> bool,
) -> Result<Validated> {
    let until = revocation::Until::after(revocation::ALL);
    add_with(original, req, stop, &|report, list| {
        revocation::ask(report, list, revocation::LIMIT, until, stop)
    })
}

/// Nothing more is done once `stop` says so: an error, nothing added.
fn unless_stopped(stop: &dyn Fn() -> bool) -> Result<()> {
    if stop() {
        bail!("stopped as asked, so {ADDED_NOTHING}");
    }
    Ok(())
}

/// The servers adding long-term validation to the document `report` checked asks first,
/// by host, besides the timestamp server. The certificates fetched may name more.
pub fn validation_servers(report: &SignatureReport) -> Vec<String> {
    revocation::servers(report)
}

/// [`add_validation_unless`], asking the servers with `ask` (the tests' stand-ins, the fuzz
/// target's nothing).
pub(crate) fn add_with(
    original: &[u8],
    req: &ValidationRequest,
    stop: &dyn Fn() -> bool,
    ask: &dyn Fn(&SignatureReport, &TrustList) -> OnlineAnswers,
) -> Result<Validated> {
    let before = verify_signatures(original, req.password, req.trust)?;
    if before.signatures.is_empty() {
        bail!(
            "the document has no digital signatures, so there's no validation information to add"
        );
    }
    if !(before.signatures.iter()).any(|s| s.status == SigStatus::Valid) {
        bail!(
            "none of the document's signatures is valid, so there's no validation information \
             to add for them"
        );
    }
    let opened = incremental::open_base(original, req.password)?;
    if let Some(why) = incremental::base_problem(original, &opened) {
        bail!("{why}, so LimarePDF can't add to it without breaking its signatures");
    }

    // The first revision: what the document and the servers hold for every trusted chain,
    // and the document timestamp.
    let online = ask(&before, req.trust);
    unless_stopped(stop)?;
    let mut work = before.clone();
    work.add_online(online.clone(), req.trust);
    let mut expected = offline_checks(&work);
    let mut pdf = opened;
    let mut dss = Dss::read(&pdf);
    let mut added = dss.gather(&mut pdf, original, &work, &online);
    if added.is_empty() && req.timestamp.is_none() {
        let signatures = expected;
        return Err(NothingToAdd { signatures }.into());
    }
    dss.write(&mut pdf)?;
    let (mut bytes, field) = match req.timestamp {
        Some(server) => {
            unless_stopped(stop)?;
            let (bytes, field) = stamp(original, &pdf, req.password, server)?;
            (bytes, Some(field))
        }
        None => {
            let appended = incremental::append_revision_with(original, &pdf.doc, req.password)?;
            (appended.bytes, None)
        }
    };

    // The second: the answers for the document timestamp's own authority, which it can't
    // carry itself.
    if let Some(field) = &field {
        let mut stamped = verify_signatures(&bytes, req.password, req.trust)?;
        (stamped.signatures).retain(|s| s.fields.iter().any(|f| f == field));
        let online = ask(&stamped, req.trust);
        unless_stopped(stop)?;
        stamped.add_online(online.clone(), req.trust);
        expected.extend(offline_checks(&stamped));
        let mut pdf = incremental::open_base(&bytes, req.password)?;
        let mut dss = Dss::read(&pdf);
        let more = dss.gather(&mut pdf, &bytes, &stamped, &online);
        if !more.is_empty() {
            dss.write(&mut pdf)?;
            bytes = incremental::append_revision_with(&bytes, &pdf.doc, req.password)?.bytes;
            added.certs += more.certs;
            added.ocsps += more.ocsps;
            added.crls += more.crls;
        }
    }

    let signatures = self_check(original, &bytes, &before, &expected, field.as_deref(), req)?;
    Ok(Validated {
        bytes,
        signatures,
        timestamp: field,
        added,
    })
}

/// The `add_validation` fuzz target: long-term validation added to `data`, read with
/// `password`, every certificate its signatures and validation information carry trusted
/// (as an authority, else as a signer), nothing asked online and no timestamp. Adding again
/// to what was written finds nothing to add: everything it gathered is known by then.
#[cfg(fuzzing)]
pub(crate) fn fuzz_add(data: &[u8], password: Option<&str>) {
    use crate::trust::TrustRole;
    let Ok(report) = verify_signatures(data, password, &TrustList::default()) else {
        return;
    };
    let mut trust = TrustList::default();
    let carried = report.signatures.iter().flat_map(|s| &s.certificates);
    for c in carried.chain(&report.validation_certs) {
        if trust.add(&c.der, TrustRole::Authority, None).is_err() {
            let _ = trust.add(&c.der, TrustRole::Signer, None);
        }
    }
    let req = ValidationRequest {
        password,
        trust: &trust,
        timestamp: None,
    };
    let nothing = |_: &SignatureReport, _: &TrustList| OnlineAnswers::default();
    let Ok(v) = add_with(data, &req, &|| false, &nothing) else {
        return;
    };
    match add_with(&v.bytes, &req, &|| false, &nothing) {
        Err(e) if e.downcast_ref::<NothingToAdd>().is_some() => {}
        Err(e) => panic!("adding again failed: {e:#}"),
        Ok(again) => panic!("adding again added {:?}", again.added),
    }
}

/// Whether each of `report`'s signatures checks offline, as [`OfflineCheck`] says.
pub(crate) fn offline_checks(report: &SignatureReport) -> Vec<OfflineCheck> {
    report.signatures.iter().map(offline_check).collect()
}

fn offline_check(s: &DigitalSignature) -> OfflineCheck {
    let signer = (s.signer.as_ref())
        .map(|c| c.display_name().to_string())
        .unwrap_or_else(|| "an unknown signer".into());
    OfflineCheck {
        field: s.fields.first().cloned().unwrap_or_default(),
        signer,
        kind: s.kind,
        not_offline: not_offline(s),
    }
}

/// Why `s` doesn't check offline, if it doesn't.
fn not_offline(s: &DigitalSignature) -> Option<String> {
    if s.status != SigStatus::Valid {
        return Some("it isn't valid".into());
    }
    match &s.trust {
        Some(Trust::Unknown(why) | Trust::Failed(why)) => return Some(why.clone()),
        None => return Some("its signer isn't one you trust".into()),
        Some(_) => {}
    }
    let unknown = |check: &Option<RevocationCheck>| {
        let certs = check.iter().flat_map(|c| &c.certs);
        certs.into_iter().find_map(|c| match &c.status {
            RevocationStatus::NotChecked(why) => Some(format!(
                "whether the certificate of \"{}\" was withdrawn isn't known: {why}",
                c.cert.display_name()
            )),
            _ => None,
        })
    };
    if let Some(why) = unknown(&s.revocation) {
        return Some(why);
    }
    let stamp = s.timestamp.as_ref();
    let trusted = stamp.filter(|t| t.trust.as_ref().is_some_and(Trust::is_trusted));
    trusted.and_then(|t| unknown(&t.revocation))
}

/// The certificates of a trusted chain: from the signer's up to the trusted authority's, or
/// the signer's own (`own`) when it is trusted itself; none when nothing trusted vouches.
fn trusted_chain(trust: &Option<Trust>, own: Option<&CertInfo>) -> Vec<Cert> {
    let certs: Vec<&CertInfo> = match trust {
        Some(Trust::Authority { chain, .. }) => chain.iter().collect(),
        Some(Trust::Signer { .. }) => own.into_iter().collect(),
        _ => Vec::new(),
    };
    (certs.into_iter())
        .filter_map(|c| Cert::parse(&c.der).ok())
        .collect()
}

// ------------------------------------------------------------------ the validation information

/// A document's validation information (`/DSS`) as it is added to: what it held is kept as it
/// was, its streams known by their digests so that nothing is added twice.
struct Dss {
    /// Its own object, when it is one; else it is written as a new one.
    id: Option<ObjectId>,
    /// Its entries but the lists, kept as they were.
    rest: Dictionary,
    certs: Vec<Object>,
    ocsps: Vec<Object>,
    crls: Vec<Object>,
    vri: Dictionary,
    /// Each stream the lists hold or that was added, by the SHA-256 digest of its data.
    known: HashMap<Vec<u8>, ObjectId>,
}

/// The validation information's lists.
#[derive(Clone, Copy)]
enum List {
    Certs,
    Ocsps,
    Crls,
}

/// What a `/VRI` entry lists: certificates, OCSP answers and revocation lists, each once.
#[derive(Default)]
struct Vri {
    certs: Vec<ObjectId>,
    ocsps: Vec<ObjectId>,
    crls: Vec<ObjectId>,
}

impl Vri {
    fn is_empty(&self) -> bool {
        self.certs.is_empty() && self.ocsps.is_empty() && self.crls.is_empty()
    }
}

/// `id`, once in `list`.
fn once(list: &mut Vec<ObjectId>, id: ObjectId) {
    if !list.contains(&id) {
        list.push(id);
    }
}

impl Dss {
    /// The validation information `pdf` holds: an entry that isn't what the standard says
    /// (a list that isn't a list) is left out and written afresh.
    fn read(pdf: &Pdf) -> Dss {
        let resolve = |o: &Object| pdf.doc.dereference(o).ok().map(|(_, o)| o.clone());
        let at = pdf.doc.catalog().ok().and_then(|c| c.get(b"DSS").ok());
        let found = at.and_then(resolve).and_then(|o| o.as_dict().ok().cloned());
        let id = match at {
            Some(Object::Reference(id)) if found.is_some() => Some(*id),
            _ => None,
        };
        let mut dss = Dss {
            id,
            rest: Dictionary::new(),
            certs: Vec::new(),
            ocsps: Vec::new(),
            crls: Vec::new(),
            vri: Dictionary::new(),
            known: HashMap::new(),
        };
        let Some(found) = found else {
            return dss;
        };
        let mut read = revocation::Streams::new(MOST_STREAM, MOST_STREAMS);
        for (key, value) in found.iter() {
            let list = match key.as_slice() {
                b"Certs" => &mut dss.certs,
                b"OCSPs" => &mut dss.ocsps,
                b"CRLs" => &mut dss.crls,
                b"VRI" => {
                    if let Some(Object::Dictionary(v)) = resolve(value) {
                        dss.vri = v;
                    }
                    continue;
                }
                _ => {
                    dss.rest.set(key.clone(), value.clone());
                    continue;
                }
            };
            if let Some(Object::Array(items)) = resolve(value) {
                *list = items;
            }
            for (id, data) in read.of_objects(pdf, value) {
                dss.known.entry(digest(&data)).or_insert(id);
            }
        }
        dss
    }

    /// Adds `data` as a stream to list `to`, counted in `added`, unless the information holds
    /// it already; gives its object either way.
    fn add(
        &mut self,
        pdf: &mut Pdf,
        to: List,
        data: &[u8],
        added: &mut ValidationAdded,
    ) -> ObjectId {
        let key = digest(data);
        if let Some(id) = self.known.get(&key) {
            return *id;
        }
        let mut s = Stream::new(Dictionary::new(), data.to_vec());
        let _ = s.compress();
        let id = pdf.doc.add_object(s);
        self.known.insert(key, id);
        let (list, count) = match to {
            List::Certs => (&mut self.certs, &mut added.certs),
            List::Ocsps => (&mut self.ocsps, &mut added.ocsps),
            List::Crls => (&mut self.crls, &mut added.crls),
        };
        list.push(Object::Reference(id));
        *count += 1;
        id
    }

    /// Adds what `work` (a check of the document `bytes`, with what asking `online` found)
    /// holds for each valid signature's trusted chains, and its trusted timestamp's: their
    /// certificates, and every answer about one of them, from the document or the servers,
    /// with a `/VRI` entry for the signature listing them; and the issuers' certificates the
    /// servers gave. Gives what it added.
    fn gather(
        &mut self,
        pdf: &mut Pdf,
        bytes: &[u8],
        work: &SignatureReport,
        online: &OnlineAnswers,
    ) -> ValidationAdded {
        let mut added = ValidationAdded::default();
        let answers: Vec<(AnswerKind, &[u8])> =
            work.answers.each().chain(online.answers()).collect();
        for c in &online.certs {
            self.add(pdf, List::Certs, &c.der, &mut added);
        }
        let valid = (work.signatures.iter()).filter(|s| s.status == SigStatus::Valid);
        for s in valid {
            let mut vri = Vri::default();
            let own = [(&s.trust, s.signer.as_ref())];
            let stamp = (s.timestamp.iter()).map(|t| (&t.trust, Some(&t.authority)));
            for (trust, signer) in own.into_iter().chain(stamp) {
                let chain = trusted_chain(trust, signer);
                for c in &chain {
                    let id = self.add(pdf, List::Certs, &c.raw, &mut added);
                    once(&mut vri.certs, id);
                }
                for w in chain.windows(2) {
                    for &(kind, raw) in &answers {
                        if !revocation::concerns(kind, raw, &w[0], &w[1]) {
                            continue;
                        }
                        let (to, into) = match kind {
                            AnswerKind::Ocsp => (List::Ocsps, &mut vri.ocsps),
                            AnswerKind::Crl => (List::Crls, &mut vri.crls),
                        };
                        once(into, self.add(pdf, to, raw, &mut added));
                    }
                }
            }
            if let (false, Some(key)) = (vri.is_empty(), vri_key(bytes, s)) {
                self.add_vri(key, vri);
            }
        }
        added
    }

    /// Adds `vri` under `key`, to what an entry there lists already.
    fn add_vri(&mut self, key: Vec<u8>, vri: Vri) {
        let mut entry = match self.vri.get(&key) {
            Ok(Object::Dictionary(d)) => d.clone(),
            _ => Dictionary::new(),
        };
        let lists = [
            (&b"Cert"[..], vri.certs),
            (b"OCSP", vri.ocsps),
            (b"CRL", vri.crls),
        ];
        for (name, ids) in lists {
            if ids.is_empty() {
                continue;
            }
            let mut list = match entry.get(name) {
                Ok(Object::Array(a)) => a.clone(),
                _ => Vec::new(),
            };
            for id in ids {
                if !list.contains(&Object::Reference(id)) {
                    list.push(Object::Reference(id));
                }
            }
            entry.set(name, list);
        }
        self.vri.set(key, entry);
    }

    /// Writes the information into `pdf`: into its own object when it had one, else as a new
    /// one the catalog names.
    fn write(self, pdf: &mut Pdf) -> Result<()> {
        let mut d = self.rest;
        let lists = [
            (&b"Certs"[..], self.certs),
            (b"OCSPs", self.ocsps),
            (b"CRLs", self.crls),
        ];
        for (key, list) in lists {
            if !list.is_empty() {
                d.set(key, list);
            }
        }
        if !self.vri.is_empty() {
            d.set("VRI", self.vri);
        }
        match self.id {
            Some(id) => {
                pdf.doc.objects.insert(id, Object::Dictionary(d));
            }
            None => {
                let id = pdf.doc.add_object(d);
                pdf.doc.catalog_mut()?.set("DSS", id);
            }
        }
        Ok(())
    }
}

fn digest(data: &[u8]) -> Vec<u8> {
    DigestAlg::Sha256.hash(&[data])
}

/// The key of `s`'s `/VRI` entry: the SHA-1 digest of its `/Contents` string (its padding
/// included), in capital hexadecimal, as PAdES and Acrobat key it. `None` when its byte
/// range doesn't give where the string is.
fn vri_key(bytes: &[u8], s: &DigitalSignature) -> Option<Vec<u8>> {
    let [_, b, c, _] = s.byte_range?;
    let hex = bytes.get(b..c)?.strip_prefix(b"<")?.strip_suffix(b">")?;
    let digits: Vec<u8> = (hex.iter())
        .filter(|x| !x.is_ascii_whitespace())
        .map(|x| char::from(*x).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let mut contents = Vec::with_capacity(digits.len() / 2 + 1);
    for pair in digits.chunks(2) {
        // An odd last digit is followed by 0 (ISO 32000-1, 7.3.4.3).
        contents.push((pair[0] << 4) | pair.get(1).copied().unwrap_or(0));
    }
    let sha1 = DigestAlg::Sha1.hash(&[&contents]);
    let key: String = sha1.iter().map(|x| format!("{x:02X}")).collect();
    Some(key.into_bytes())
}

// ------------------------------------------------------------------ the document timestamp

/// `base` with `pdf`'s changes and a document timestamp from `server` appended in one
/// revision; gives the file and the timestamp's field.
fn stamp(
    base: &[u8],
    pdf: &Pdf,
    password: Option<&str>,
    server: &TimestampServer,
) -> Result<(Vec<u8>, String)> {
    let mut room = TOKEN_ROOM;
    loop {
        let mut p = pdf.clone();
        let (field, id) = place_timestamp(&mut p, room)?;
        let appended = incremental::append_revision_with(base, &p.doc, password)?;
        let unfilled = Unfilled::new(appended, id, room)?;
        let token = tsa::timestamp(server, &unfilled.signed(), ADDED_NOTHING)?;
        match unfilled.finish(&token) {
            Some(bytes) => return Ok((bytes, field)),
            // A token larger than the room kept is asked for again, with room for it.
            None if room == TOKEN_ROOM => room = token.len() + TOKEN_SLACK,
            None => bail!("the timestamp came out larger than the room kept for it"),
        }
    }
}

/// Writes a document timestamp's dictionary (with placeholders, `room` bytes for the token)
/// in a new invisible signature field on the first page, as Acrobat writes one. Gives the
/// field's name and the dictionary's object.
fn place_timestamp(pdf: &mut Pdf, room: usize) -> Result<(String, ObjectId)> {
    let (byte_range, contents) = placeholder_entries(room);
    let id = pdf.doc.add_object(dictionary! {
        "Type" => "DocTimeStamp",
        "Filter" => "Adobe.PPKLite",
        "SubFilter" => "ETSI.RFC3161",
        "ByteRange" => byte_range,
        "Contents" => contents,
        "Prop_Build" => prop_build(),
    });
    let name = pdf.free_field_name("Timestamp")?;
    let page = pdf.page_id_at(0)?;
    let zero = || vec![Object::Integer(0); 4];
    let look = Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => zero() },
        Vec::new(),
    );
    let look = pdf.doc.add_object(look);
    let widget = pdf.doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Sig",
        "T" => text_object(&name),
        "V" => id,
        "F" => PRINT | LOCKED,
        "Rect" => zero(),
        "P" => page,
        "AP" => dictionary! { "N" => look },
    });
    pdf.push_annot(page, widget)?;
    pdf.add_to_fields(widget)?;
    let form = pdf.acro_form_id()?;
    let form = pdf.doc.get_dictionary_mut(form)?;
    let flags = form.get(b"SigFlags").and_then(Object::as_i64).unwrap_or(0);
    form.set("SigFlags", flags | 3);
    Ok((name, id))
}

// ------------------------------------------------------------------ checking the result

/// Checks the result `bytes` as any signed file is checked, before it is handed out: the
/// earlier bytes kept; every earlier signature there, checking as it did, with no change it
/// doesn't allow; the document timestamp added (in `field`) valid; and each signature
/// `expected` said checks offline with the answers had checking offline from `bytes` alone.
/// Gives whether each signature checks offline: for one that doesn't, why, as asking the
/// servers found (what the result alone says is only that it holds no answer).
fn self_check(
    base: &[u8],
    bytes: &[u8],
    before: &SignatureReport,
    expected: &[OfflineCheck],
    field: Option<&str>,
    req: &ValidationRequest,
) -> Result<Vec<OfflineCheck>> {
    let fail = |why: String| {
        anyhow!(
            "the document with long-term validation added didn't check correctly ({why}); \
             nothing was written"
        )
    };
    if !bytes.starts_with(base) {
        return Err(fail("earlier bytes changed".into()));
    }
    let after = verify_signatures(bytes, req.password, req.trust);
    let after = after.map_err(|e| fail(format!("{e:#}")))?;
    let more = usize::from(field.is_some());
    if after.signatures.len() != before.signatures.len() + more {
        return Err(fail("it doesn't hold the signatures it should".into()));
    }
    let disallowed = newly_disallowed(before, &after).map_err(fail)?;
    if let Some((who, what)) = disallowed.first() {
        let what = what.join("; ");
        return Err(fail(format!("{who}'s signature would report {what}")));
    }
    if let Some(field) = field {
        let new = (after.signatures.iter())
            .find(|s| s.fields.iter().any(|f| f == field))
            .ok_or_else(|| fail("the document timestamp wasn't found".into()))?;
        if new.status != SigStatus::Valid || new.kind != SigKind::DocumentTimestamp {
            return Err(fail(format!("the document timestamp is {:?}", new.status)));
        }
        if !new.warnings.is_empty() || !new.changes_allowed() {
            return Err(fail(format!(
                "the document timestamp has warnings or later changes: {:?} {:?}",
                new.warnings, new.changes
            )));
        }
    }
    let mut checks = offline_checks(&after);
    for c in checks.iter_mut().filter(|c| c.not_offline.is_some()) {
        let asked = expected.iter().find(|e| e.field == c.field);
        if let Some(why) = asked.and_then(|e| e.not_offline.clone()) {
            c.not_offline = Some(why);
        }
    }
    for e in expected.iter().filter(|e| e.not_offline.is_none()) {
        match checks.iter().find(|c| c.field == e.field) {
            Some(c) if c.not_offline.is_none() => {}
            Some(c) => {
                let why = c.not_offline.as_deref().unwrap_or_default();
                return Err(fail(format!(
                    "{} doesn't check offline from what was added: {why}",
                    who(c)
                )));
            }
            None => return Err(fail(format!("{} is missing", who(e)))),
        }
    }
    Ok(checks)
}
