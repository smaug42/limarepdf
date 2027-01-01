//! Whether certificates were withdrawn (revoked) by their issuers (#252): OCSP answers (RFC
//! 6960) and certificate revocation lists, CRLs (RFC 5280), read and checked. The answers come
//! from the document: its validation information (`/DSS`, with its `/VRI` entries) and what
//! each signature and timestamp carries (RFC 5652's revocation information, Acrobat's
//! `adbe-revocationInfoArchival` attribute). Only when the user asks are the servers each
//! certificate names asked too ([`ask`]); what they answer is kept with the open document and
//! never written into it.
//!
//! An answer counts only for what its issuer signed, wherever it was found: an OCSP answer
//! signed by the certificate's issuer, or by an OCSP responder the issuer authorised (whose own
//! certificate is checked too, unless it says it needs no check); a CRL signed by the issuer and
//! complete for the certificate (not a delta, not indirect, not limited to some reasons or to
//! other certificates).
//!
//! The rules, set with #252's plan, security first. The time checked is the earliest trusted
//! timestamp showing the signature existed (`sig_verify.rs` finds it), else the time of
//! checking. An answer saying a certificate wasn't withdrawn counts when it was current then,
//! or was made after it while the certificate was still in date (issuers may drop expired
//! certificates from their lists). A certificate withdrawn at or before the time checked can't
//! be trusted; one withdrawn after it is said, but is trusted only when a trusted timestamp
//! gives that time (a stolen key could claim any time). With no usable answer it is "not
//! checked", and trust stays as it was.

use crate::asn1::{self, ctx, der_octets, der_oid, der_seq, Tlv};
use crate::cms_check::{self, oid, strip_zeros, Cert, CertInfo, DigestAlg, Fail};
use crate::http;
use crate::sig_verify::{SigStatus, SignatureReport};
use crate::trust::{self, ext, Trust};
use crate::{Pdf, Result};
use anyhow::{anyhow, bail};
use chrono::{DateTime, Utc};
use der::asn1::ObjectIdentifier as Oid;
use der::Decode;
use lopdf::Object;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long asking one server may take, connecting included.
pub(crate) const LIMIT: Duration = Duration::from_secs(30);
/// How long one check may go on asking in all (the user, 2026-12-31): it stops then, saying
/// so for each certificate left without an answer.
pub(crate) const ALL: Duration = Duration::from_secs(120);
/// The longest OCSP answer or certificate read.
const MOST_OCSP: usize = 1 << 20;
/// The longest CRL read, fetched or from the document.
const MOST_CRL: usize = 20 << 20;
/// The most answers read from one document, and the most of their bytes together.
const MAX_FOUND: usize = 1000;
const MAX_FOUND_BYTES: usize = 64 << 20;
/// How deep OCSP responders' own certificates are checked: the answers about a responder
/// must come from the issuer itself.
const MAX_DEPTH: u8 = 1;
/// The most servers one online check asks, and the longest chain it follows up.
const MAX_ASKS: usize = 64;
const MAX_CHAIN: usize = 10;

mod id {
    use der::asn1::ObjectIdentifier as Oid;
    pub const OCSP_BASIC: Oid = Oid::new_unwrap("1.3.6.1.5.5.7.48.1.1");
    pub const OCSP_NONCE: Oid = Oid::new_unwrap("1.3.6.1.5.5.7.48.1.2");
    pub const RI_OCSP_RESPONSE: Oid = Oid::new_unwrap("1.3.6.1.5.5.7.16.2");
    pub const AD_OCSP: Oid = Oid::new_unwrap("1.3.6.1.5.5.7.48.1");
    pub const AD_CA_ISSUERS: Oid = Oid::new_unwrap("1.3.6.1.5.5.7.48.2");
    pub const CRL_NUMBER: Oid = Oid::new_unwrap("2.5.29.20");
    pub const REASON_CODE: Oid = Oid::new_unwrap("2.5.29.21");
    pub const HOLD_CODE: Oid = Oid::new_unwrap("2.5.29.23");
    pub const INVALIDITY_DATE: Oid = Oid::new_unwrap("2.5.29.24");
    pub const DELTA_CRL: Oid = Oid::new_unwrap("2.5.29.27");
    pub const ISSUING_POINT: Oid = Oid::new_unwrap("2.5.29.28");
    pub const CERT_ISSUER: Oid = Oid::new_unwrap("2.5.29.29");
    pub const EXPIRED_ON_CRL: Oid = Oid::new_unwrap("2.5.29.60");
}

// ------------------------------------------------------------------ what checking found

/// Whether a signature's or a timestamp's certificates were withdrawn by their issuers, as
/// the answers had show: worked out for each trusted signer and timestamp authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevocationCheck {
    /// The time checked: the earliest trusted timestamp showing the signature existed, else
    /// when the check was made.
    pub at: DateTime<Utc>,
    /// Whether a trusted timestamp gives [`at`](Self::at).
    pub proven: bool,
    /// Each certificate of the trusted chain but the trusted authority's own, the signer's
    /// first. Empty when the signer's own certificate is trusted: it needs no answer.
    pub certs: Vec<CertRevocation>,
}

impl RevocationCheck {
    /// The first certificate withdrawn too early for the signer to be trusted, if any.
    pub fn withdrawn(&self) -> Option<&CertRevocation> {
        (self.certs.iter()).find(|c| matches!(c.status, RevocationStatus::Revoked(_)))
    }

    /// Why the signer can't be trusted for a withdrawn certificate, if it can't.
    pub(crate) fn failure(&self) -> Option<String> {
        let c = self.withdrawn()?;
        let RevocationStatus::Revoked(r) = &c.status else {
            return None;
        };
        let why = r.reason.map(|w| format!(" ({w})")).unwrap_or_default();
        let name = c.cert.display_name();
        let on = when(r.on);
        Some(if self.proven {
            format!(
                "the certificate of \"{name}\" was withdrawn by its issuer on {on}{why}, before \
                 the time a trusted timestamp gives"
            )
        } else {
            format!(
                "the certificate of \"{name}\" was withdrawn by its issuer on {on}{why}, and no \
                 trusted timestamp shows it was signed before that"
            )
        })
    }
}

/// What the answers say of one certificate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertRevocation {
    pub cert: CertInfo,
    pub status: RevocationStatus,
}

impl CertRevocation {
    /// What the answers say, in words, as the app's Details and the command line give it;
    /// `proven` when a trusted timestamp gives the time checked ([`RevocationCheck::proven`]).
    pub fn text(&self, proven: bool) -> String {
        let from = |a: &AnswerInfo| {
            let online = if a.online { ", fetched online" } else { "" };
            format!("{} from {}, {}{online}", a.kind.name(), a.by, when(a.made))
        };
        let reason = |r: &Revoked| r.reason.map(|w| format!(" ({w})")).unwrap_or_default();
        match &self.status {
            RevocationStatus::Good(a) if proven => {
                format!("not withdrawn when signed: {}", from(a))
            }
            RevocationStatus::Good(a) => format!("not withdrawn: {}", from(a)),
            RevocationStatus::RevokedAfter(r) => format!(
                "withdrawn on {}{}, after it was signed: {}",
                when(r.on),
                reason(r),
                from(&r.answer)
            ),
            RevocationStatus::Revoked(r) => {
                let (on, why) = (when(r.on), reason(r));
                format!("withdrawn on {on}{why}: {}", from(&r.answer))
            }
            RevocationStatus::NotChecked(why) => format!("not checked: {why}"),
        }
    }
}

/// Whether a certificate was withdrawn, at the time checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevocationStatus {
    /// Not withdrawn at the time checked, as this answer shows.
    Good(AnswerInfo),
    /// Withdrawn after the time checked, which a trusted timestamp gives: trust holds.
    RevokedAfter(Revoked),
    /// Withdrawn at or before the time checked, or with no trusted time showing it was signed
    /// before: the signer isn't trusted.
    Revoked(Revoked),
    /// No answer shows either, with why; trust stays as it was.
    NotChecked(String),
}

/// A withdrawal, as an answer gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revoked {
    pub on: DateTime<Utc>,
    /// Why, in words, when the answer says (such as "its key was compromised").
    pub reason: Option<&'static str>,
    pub answer: AnswerInfo,
}

/// The answer a status comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnswerInfo {
    pub kind: AnswerKind,
    /// Who signed it: the issuer, or the OCSP responder the issuer authorised.
    pub by: String,
    /// When it was made (its this-update time).
    pub made: DateTime<Utc>,
    /// Fetched online by an asked-for check rather than found in the document.
    pub online: bool,
}

/// The kinds of answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerKind {
    Ocsp,
    Crl,
}

impl AnswerKind {
    /// Its name, as messages say it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ocsp => "OCSP answer",
            Self::Crl => "certificate revocation list",
        }
    }

    fn a_name(self) -> &'static str {
        match self {
            Self::Ocsp => "an OCSP answer",
            Self::Crl => "a certificate revocation list",
        }
    }
}

fn when(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%d %H:%M UTC").to_string()
}

/// What a CRL reason code (RFC 5280 5.3.1) says, in words; none for "unspecified" and the
/// codes that say nothing more.
fn reason_words(code: u64) -> Option<&'static str> {
    Some(match code {
        1 => "its key was compromised",
        2 => "its certificate authority was compromised",
        3 => "its holder's details changed",
        4 => "it was replaced",
        5 => "it is no longer used",
        6 => "it is on hold",
        9 => "its rights were withdrawn",
        10 => "its attribute authority was compromised",
        _ => return None,
    })
}

// ------------------------------------------------------------------ answers found

/// An answer as found, not yet read.
#[derive(Clone)]
pub(crate) struct Found {
    kind: AnswerKind,
    raw: Arc<[u8]>,
}

impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?} ({} bytes)", self.kind, self.raw.len())
    }
}

/// Answers found, each once, up to a count and a size.
#[derive(Clone, Debug, Default)]
pub(crate) struct Answers {
    found: Vec<Found>,
    bytes: usize,
}

impl Answers {
    fn push(&mut self, kind: AnswerKind, raw: &[u8]) {
        if self.found.len() >= MAX_FOUND
            || self.bytes + raw.len() > MAX_FOUND_BYTES
            || self.found.iter().any(|f| *f.raw == *raw)
        {
            return;
        }
        self.bytes += raw.len();
        self.found.push(Found {
            kind,
            raw: raw.into(),
        });
    }

    fn take(&mut self, other: &Answers) {
        for f in &other.found {
            self.push(f.kind, &f.raw);
        }
    }

    /// RFC 5652's revocation information (`RevocationInfoChoice`s, each as written): CRLs,
    /// and OCSP answers named as such (RFC 5940); other kinds are left out.
    pub(crate) fn add_choices(&mut self, choices: &[Vec<u8>]) {
        for c in choices {
            let Ok(t) = Tlv::read_all(c) else {
                continue;
            };
            match t.tag {
                asn1::SEQUENCE => self.push(AnswerKind::Crl, t.raw),
                // [1] IMPLICIT OtherRevocationInfoFormat: the format, then the answer.
                0xa1 => {
                    if let Ok([format, answer]) = t.children().as_deref() {
                        if format.oid().ok() == Some(id::RI_OCSP_RESPONSE) {
                            self.push(AnswerKind::Ocsp, answer.raw);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Acrobat's `adbe-revocationInfoArchival` value: `[0]` CRLs and `[1]` OCSP answers.
    pub(crate) fn add_archive(&mut self, value: &[u8]) {
        let parts =
            (Tlv::read_all(value)).and_then(|t| t.expect(asn1::SEQUENCE, "archive")?.children());
        for part in parts.unwrap_or_default() {
            let kind = match part.tag {
                0xa0 => AnswerKind::Crl,
                0xa1 => AnswerKind::Ocsp,
                _ => continue,
            };
            let list = Tlv::read_all(part.body).and_then(|l| l.children());
            for item in list.unwrap_or_default() {
                self.push(kind, item.raw);
            }
        }
    }

    /// The document's validation information: `/DSS`'s `/OCSPs` and `/CRLs`, and those its
    /// `/VRI` entries list.
    pub(crate) fn add_document(&mut self, pdf: &Pdf) {
        let Some(dss) = dss(pdf) else {
            return;
        };
        let mut lists: Vec<(AnswerKind, Object)> = Vec::new();
        for (key, kind) in [
            (&b"OCSPs"[..], AnswerKind::Ocsp),
            (b"CRLs", AnswerKind::Crl),
        ] {
            lists.extend(dss.get(key).ok().map(|o| (kind, o.clone())));
        }
        for vri in vri_entries(pdf, &dss) {
            for (key, kind) in [(&b"OCSP"[..], AnswerKind::Ocsp), (b"CRL", AnswerKind::Crl)] {
                lists.extend(vri.get(key).ok().map(|o| (kind, o.clone())));
            }
        }
        let mut read = Streams::new(MOST_CRL, MAX_FOUND_BYTES);
        for (kind, list) in lists {
            for data in read.of(pdf, &list) {
                self.push(kind, &data);
            }
        }
    }
}

/// The document's `/DSS` dictionary, if it has one.
pub(crate) fn dss(pdf: &Pdf) -> Option<lopdf::Dictionary> {
    let resolve = |o: &Object| pdf.doc.dereference(o).ok().map(|(_, o)| o.clone());
    let dss = resolve(pdf.doc.catalog().ok()?.get(b"DSS").ok()?)?;
    dss.as_dict().ok().cloned()
}

/// The dictionaries `/DSS /VRI` holds, at most [`MAX_FOUND`] of them.
pub(crate) fn vri_entries(pdf: &Pdf, dss: &lopdf::Dictionary) -> Vec<lopdf::Dictionary> {
    let resolve = |o: &Object| pdf.doc.dereference(o).ok().map(|(_, o)| o.clone());
    let Some(Object::Dictionary(vri)) = dss.get(b"VRI").ok().and_then(resolve) else {
        return Vec::new();
    };
    (vri.iter().take(MAX_FOUND))
        .filter_map(|(_, v)| resolve(v)?.as_dict().ok().cloned())
        .collect()
}

/// Reads the streams validation information lists: each object once, each up to a size,
/// all of them up to a total, so that a crafted `/DSS` can't make reading it run long.
pub(crate) struct Streams {
    each: usize,
    left: usize,
    count: usize,
    seen: std::collections::HashSet<lopdf::ObjectId>,
}

impl Streams {
    pub(crate) fn new(each: usize, total: usize) -> Streams {
        Streams {
            each,
            left: total,
            count: 0,
            seen: Default::default(),
        }
    }

    /// The data of each stream the array `list` holds by reference and that wasn't read
    /// before, unpacked; at most [`MAX_FOUND`] streams in all.
    pub(crate) fn of(&mut self, pdf: &Pdf, list: &Object) -> Vec<Vec<u8>> {
        let read = self.of_objects(pdf, list);
        read.into_iter().map(|(_, d)| d).collect()
    }

    /// [`of`](Self::of), each stream's data with its object.
    pub(crate) fn of_objects(
        &mut self,
        pdf: &Pdf,
        list: &Object,
    ) -> Vec<(lopdf::ObjectId, Vec<u8>)> {
        let resolve = |o: &Object| pdf.doc.dereference(o).ok().map(|(_, o)| o.clone());
        let Some(Object::Array(items)) = resolve(list) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for o in &items {
            if self.count >= MAX_FOUND || self.left == 0 {
                break;
            }
            let Object::Reference(id) = o else {
                continue;
            };
            if !self.seen.insert(*id) {
                continue;
            }
            self.count += 1;
            let Ok(Object::Stream(s)) = pdf.doc.get_object(*id) else {
                continue;
            };
            let Ok(data) = s.get_plain_content_with_limit(self.each.min(self.left)) else {
                continue;
            };
            self.left -= data.len();
            out.push((*id, data));
        }
        out
    }
}

// ------------------------------------------------------------------ reading OCSP answers

struct Ocsp {
    /// Its status: 0 when it answers, else why it doesn't (RFC 6960 4.2.1).
    status: u64,
    basic: Option<Basic>,
}

/// A BasicOCSPResponse.
struct Basic {
    tbs: Vec<u8>,
    alg: Vec<u8>,
    sig: Vec<u8>,
    responder: Responder,
    produced: DateTime<Utc>,
    singles: Vec<Single>,
    certs: Vec<Cert>,
    /// A critical extension of the answer's LimarePDF doesn't know.
    unknown: Option<Oid>,
}

enum Responder {
    Name(x509_cert::name::Name),
    /// The SHA-1 digest of the responder's public key.
    Key(Vec<u8>),
}

/// One SingleResponse: what an OCSP answer says of one certificate.
struct Single {
    hash: Oid,
    name_hash: Vec<u8>,
    key_hash: Vec<u8>,
    /// The serial number's contents, without zero bytes in front.
    serial: Vec<u8>,
    says: Says,
    this_update: DateTime<Utc>,
    next_update: Option<DateTime<Utc>>,
    unknown: Option<Oid>,
}

#[derive(Clone, Copy)]
enum Says {
    Good,
    /// Withdrawn then, with the reason code if it gives one.
    Revoked(DateTime<Utc>, Option<u64>),
    Unknown,
}

fn utc(t: &Tlv) -> Result<DateTime<Utc>> {
    Ok(t.time()?.with_timezone(&Utc))
}

/// An ENUMERATED's value.
fn enumerated(t: &Tlv) -> Result<u64> {
    if t.tag != 0x0a {
        bail!("expected an enumerated value, found tag {:#04x}", t.tag);
    }
    Tlv {
        tag: asn1::INTEGER,
        ..*t
    }
    .uint()
}

/// Extensions as written: each one's identifier, whether it is critical, and its value.
fn read_extensions<'a>(t: &Tlv<'a>) -> Result<Vec<(Oid, bool, &'a [u8])>> {
    let items = t.expect(asn1::SEQUENCE, "extensions")?.children()?;
    items
        .iter()
        .map(|e| {
            let kids = e.expect(asn1::SEQUENCE, "extension")?.children()?;
            let (o, critical, v) = match &kids[..] {
                [o, v] => (o, false, v),
                [o, c, v] if c.tag == 0x01 => (o, c.body.iter().any(|&b| b != 0), v),
                _ => bail!("malformed extension"),
            };
            let value = v.expect(asn1::OCTET_STRING, "extension value")?.body;
            Ok((o.oid()?, critical, value))
        })
        .collect()
}

/// An OCSP answer: an OCSPResponse, or a bare BasicOCSPResponse as some signers store one.
fn read_ocsp(raw: &[u8]) -> Result<Ocsp> {
    let top = Tlv::read_all(raw)?.expect(asn1::SEQUENCE, "OCSP answer")?;
    let kids = top.children()?;
    match kids.first().map(|k| k.tag) {
        Some(0x0a) => {
            let status = enumerated(&kids[0])?;
            if status != 0 {
                return Ok(Ocsp {
                    status,
                    basic: None,
                });
            }
            let bytes = (kids.get(1).ok_or_else(|| anyhow!("no answer")))?
                .expect(ctx(0), "response bytes")?;
            let rb = Tlv::read_all(bytes.body)?.children()?;
            let [kind, value] = &rb[..] else {
                bail!("malformed response bytes");
            };
            let kind = kind.oid()?;
            if kind != id::OCSP_BASIC {
                bail!("an OCSP answer of a kind LimarePDF doesn't know ({kind})");
            }
            Ok(Ocsp {
                status: 0,
                basic: Some(read_basic(&value.octets()?)?),
            })
        }
        Some(asn1::SEQUENCE) => Ok(Ocsp {
            status: 0,
            basic: Some(read_basic(raw)?),
        }),
        _ => bail!("not an OCSP answer"),
    }
}

fn read_basic(raw: &[u8]) -> Result<Basic> {
    let kids = Tlv::read_all(raw)?
        .expect(asn1::SEQUENCE, "basic OCSP answer")?
        .children()?;
    let [tbs, alg, sig, rest @ ..] = &kids[..] else {
        bail!("the OCSP answer is too short");
    };
    let mut certs = Vec::new();
    match rest {
        [] => {}
        [c] => {
            let list = Tlv::read_all(c.expect(ctx(0), "certificates")?.body)?.children()?;
            certs.extend(list.iter().filter_map(|c| Cert::parse(c.raw).ok()));
        }
        _ => bail!("unexpected data after the OCSP answer's certificates"),
    }
    let data = tbs.expect(asn1::SEQUENCE, "response data")?.children()?;
    let mut it = data.iter().peekable();
    if let Some(v) = it.next_if(|t| t.tag == ctx(0)) {
        if Tlv::read_all(v.body)?.uint()? != 0 {
            bail!("an OCSP answer version LimarePDF doesn't know");
        }
    }
    let responder = match it.next() {
        Some(t) if t.tag == ctx(1) => {
            Responder::Name(x509_cert::name::Name::from_der(Tlv::read_all(t.body)?.raw)?)
        }
        Some(t) if t.tag == ctx(2) => Responder::Key(Tlv::read_all(t.body)?.octets()?),
        _ => bail!("the OCSP answer doesn't name its responder"),
    };
    let produced = it.next().ok_or_else(|| anyhow!("no time"))?;
    let produced = utc(&produced.expect(asn1::GENERALIZED_TIME, "time")?)?;
    let singles = (it.next().ok_or_else(|| anyhow!("no responses")))?
        .expect(asn1::SEQUENCE, "responses")?
        .children()?;
    let singles = singles
        .iter()
        .map(read_single)
        .collect::<Result<Vec<_>>>()?;
    let mut unknown = None;
    if let Some(e) = it.next_if(|t| t.tag == ctx(1)) {
        for (o, critical, _) in read_extensions(&Tlv::read_all(e.body)?)? {
            if critical && o != id::OCSP_NONCE {
                unknown.get_or_insert(o);
            }
        }
    }
    if it.next().is_some() {
        bail!("unexpected data in the OCSP answer");
    }
    Ok(Basic {
        tbs: tbs.raw.to_vec(),
        alg: alg.raw.to_vec(),
        sig: sig.raw.to_vec(),
        responder,
        produced,
        singles,
        certs,
        unknown,
    })
}

fn read_single(t: &Tlv) -> Result<Single> {
    let kids = t.expect(asn1::SEQUENCE, "single response")?.children()?;
    let [cert_id, status, this, rest @ ..] = &kids[..] else {
        bail!("a single response is too short");
    };
    let idk = cert_id
        .expect(asn1::SEQUENCE, "certificate ID")?
        .children()?;
    let [alg, name_hash, key_hash, serial] = &idk[..] else {
        bail!("malformed certificate ID");
    };
    let hash = (alg.children()?.first().ok_or_else(|| anyhow!("no digest")))?.oid()?;
    let says = match status.tag {
        0x80 => Says::Good,
        0xa1 => {
            let r = status.children()?;
            let on = r.first().ok_or_else(|| anyhow!("no time withdrawn"))?;
            let on = utc(&on.expect(asn1::GENERALIZED_TIME, "time withdrawn")?)?;
            let reason = match r.get(1) {
                Some(t) => {
                    let code = Tlv::read_all(t.expect(ctx(0), "reason")?.body)?;
                    Some(enumerated(&code)?)
                }
                None => None,
            };
            Says::Revoked(on, reason)
        }
        0x82 => Says::Unknown,
        t => bail!("a certificate status LimarePDF doesn't know ({t:#04x})"),
    };
    let this_update = utc(&this.expect(asn1::GENERALIZED_TIME, "this update")?)?;
    let (mut next_update, mut unknown) = (None, None);
    for r in rest {
        match r.tag {
            0xa0 if next_update.is_none() => {
                let t = Tlv::read_all(r.body)?;
                next_update = Some(utc(&t.expect(asn1::GENERALIZED_TIME, "next update")?)?);
            }
            0xa1 => {
                for (o, critical, _) in read_extensions(&Tlv::read_all(r.body)?)? {
                    if critical {
                        unknown.get_or_insert(o);
                    }
                }
            }
            t => bail!("unexpected part of a single response ({t:#04x})"),
        }
    }
    Ok(Single {
        hash,
        name_hash: name_hash.octets()?,
        key_hash: key_hash.octets()?,
        serial: strip_zeros(serial.expect(asn1::INTEGER, "serial number")?.body).to_vec(),
        says,
        this_update,
        next_update,
        unknown,
    })
}

// ------------------------------------------------------------------ reading CRLs

/// A certificate revocation list, its entries left as written and read when needed: a list
/// can hold hundreds of thousands.
struct Crl {
    raw: Arc<[u8]>,
    tbs: Range<usize>,
    alg: Range<usize>,
    sig: Range<usize>,
    issuer: x509_cert::name::Name,
    this_update: DateTime<Utc>,
    next_update: Option<DateTime<Utc>>,
    /// The entries' SEQUENCE contents, if it has any.
    entries: Option<Range<usize>>,
    /// The issuer's key identifier, when the list names it.
    key_id: Option<Vec<u8>>,
    scope: Option<x509_cert::ext::pkix::crl::IssuingDistributionPoint>,
    /// Why it can't be used for any certificate, if so.
    unusable: Option<String>,
}

/// Where `part`, a slice of `whole`, is in it.
fn span(whole: &[u8], part: &[u8]) -> Range<usize> {
    let start = part.as_ptr() as usize - whole.as_ptr() as usize;
    start..start + part.len()
}

fn read_crl(raw: Arc<[u8]>) -> Result<Crl> {
    let r: &[u8] = &raw;
    let kids = (Tlv::read_all(r)?.expect(asn1::SEQUENCE, "revocation list"))?.children()?;
    let [tbs, alg, sig] = &kids[..] else {
        bail!("the revocation list has {} parts", kids.len());
    };
    let parts = tbs
        .expect(asn1::SEQUENCE, "revocation list contents")?
        .children()?;
    let mut it = parts.iter().peekable();
    if let Some(v) = it.next_if(|t| t.tag == asn1::INTEGER) {
        if v.uint()? != 1 {
            bail!("a revocation list version LimarePDF doesn't know");
        }
    }
    let missing = || anyhow!("the revocation list is too short");
    let mut next = |what| it.next().ok_or_else(missing)?.expect(asn1::SEQUENCE, what);
    let inner_alg = next("algorithm")?;
    let issuer = next("issuer")?;
    let issuer = x509_cert::name::Name::from_der(issuer.raw)?;
    let this_update = utc(it.next().ok_or_else(missing)?)?;
    let is_time = |t: &&Tlv| matches!(t.tag, asn1::UTC_TIME | asn1::GENERALIZED_TIME);
    let next_update = it.next_if(is_time).map(utc).transpose()?;
    let entries = it
        .next_if(|t| t.tag == asn1::SEQUENCE)
        .map(|e| span(r, e.body));
    let mut exts = Vec::new();
    if let Some(e) = it.next() {
        exts = read_extensions(&Tlv::read_all(e.expect(ctx(0), "extensions")?.body)?)?;
    }
    if it.next().is_some() {
        bail!("unexpected data in the revocation list");
    }
    let mut unusable: Option<String> = None;
    if inner_alg.raw != alg.raw {
        unusable = Some("its two signature algorithms differ".into());
    }
    let mut key_id: Option<Vec<u8>> = None;
    let mut scope: Option<x509_cert::ext::pkix::crl::IssuingDistributionPoint> = None;
    for (i, (o, critical, v)) in exts.iter().enumerate() {
        if exts[..i].iter().any(|p| p.0 == *o) {
            unusable.get_or_insert(format!("it repeats an extension ({o})"));
        }
        match *o {
            id::DELTA_CRL => {
                unusable.get_or_insert("it is a delta list, which LimarePDF doesn't use".into());
            }
            id::ISSUING_POINT => match Decode::from_der(v) {
                Ok(p) => scope = Some(p),
                Err(_) => {
                    unusable.get_or_insert("what it covers can't be read".into());
                }
            },
            ext::AUTHORITY_KEY_ID => {
                let kid = (Tlv::read_all(v).and_then(|t| t.children()).ok())
                    .and_then(|k| k.iter().find(|t| t.tag == 0x80).map(|t| t.body.to_vec()));
                key_id = kid;
            }
            id::CRL_NUMBER | ext::FRESHEST_CRL | ext::AUTHORITY_INFO | id::EXPIRED_ON_CRL => {}
            o if *critical => {
                unusable.get_or_insert(format!(
                    "it has a critical extension LimarePDF doesn't know ({o})"
                ));
            }
            _ => {}
        }
    }
    if let Some(s) = &scope {
        if s.indirect_crl {
            unusable.get_or_insert("it is an indirect list, which LimarePDF doesn't use".into());
        }
        if s.only_some_reasons.is_some() {
            unusable.get_or_insert("it lists certificates withdrawn for some reasons only".into());
        }
    }
    let mut crl = Crl {
        tbs: span(r, tbs.raw),
        alg: span(r, alg.raw),
        sig: span(r, sig.raw),
        issuer,
        this_update,
        next_update,
        entries,
        key_id,
        scope,
        unusable,
        raw: raw.clone(),
    };
    // Every entry readable, and none with a critical extension LimarePDF doesn't know: such
    // an entry makes the whole list unusable (RFC 5280 5.3).
    let mut problem = None;
    crl.each_entry(|e| {
        if let Err(why) = e {
            problem.get_or_insert(why);
        }
        false
    })?;
    if let Some(p) = problem {
        crl.unusable.get_or_insert(p);
    }
    Ok(crl)
}

/// One entry of a CRL: the serial number's contents, when it was withdrawn, and why.
type Entry<'a> = (&'a [u8], DateTime<Utc>, Option<u64>);

impl Crl {
    fn bytes(&self, r: &Range<usize>) -> &[u8] {
        &self.raw[r.clone()]
    }

    /// Calls `each` with each entry, or why it can't be used, until it returns true. Fails
    /// when the entries can't be read apart.
    fn each_entry(
        &self,
        mut each: impl FnMut(std::result::Result<Entry, String>) -> bool,
    ) -> Result<()> {
        let Some(range) = &self.entries else {
            return Ok(());
        };
        let mut rest = self.bytes(range);
        while !rest.is_empty() {
            let e = Tlv::read(rest)?;
            rest = &rest[e.raw.len()..];
            if each(read_entry(&e)) {
                break;
            }
        }
        Ok(())
    }

    /// The entry for the serial number `serial` (contents, zero bytes in front stripped).
    fn entry(&self, serial: &[u8]) -> Option<(DateTime<Utc>, Option<u64>)> {
        let mut found = None;
        let _ = self.each_entry(|e| match e {
            Ok((s, on, reason)) if strip_zeros(s) == serial => {
                found = Some((on, reason));
                true
            }
            _ => false,
        });
        found
    }

    /// Whether the list is about `c`: its issuer's, covering certificates like `c` and the
    /// distribution point `c` names, when it says which it covers.
    fn about(&self, c: &Cert, issuer: &Cert) -> bool {
        use x509_cert::ext::pkix::{name::DistributionPointName, BasicConstraints};
        if !trust::same_name(&self.issuer, c.cert.tbs_certificate().issuer()) {
            return false;
        }
        if let (Some(k), Some(have)) = (&self.key_id, issuer.subject_key_id()) {
            if *k != have {
                return false;
            }
        }
        let Some(s) = &self.scope else {
            return true;
        };
        let ca = c.extension::<BasicConstraints>().is_some_and(|b| b.ca);
        if s.only_contains_attribute_certs
            || (s.only_contains_user_certs && ca)
            || (s.only_contains_ca_certs && !ca)
        {
            return false;
        }
        match &s.distribution_point {
            None => true,
            Some(DistributionPointName::FullName(names)) => {
                (crl_points(c).iter()).any(|n| names.contains(n))
            }
            Some(DistributionPointName::NameRelativeToCRLIssuer(_)) => false,
        }
    }
}

fn read_entry<'a>(e: &Tlv<'a>) -> std::result::Result<Entry<'a>, String> {
    let bad = |e: anyhow::Error| format!("an entry can't be read ({e})");
    let kids = e
        .expect(asn1::SEQUENCE, "entry")
        .and_then(|e| e.children())
        .map_err(bad)?;
    let (serial, on, exts) = match &kids[..] {
        [s, t] => (s, t, None),
        [s, t, x] => (s, t, Some(x)),
        _ => return Err("an entry can't be read".into()),
    };
    let serial = serial.expect(asn1::INTEGER, "serial number");
    let serial = serial.map_err(bad)?.body;
    let on = utc(on).map_err(bad)?;
    let mut reason = None;
    let exts = exts.map(read_extensions).transpose().map_err(bad)?;
    for (o, critical, v) in exts.unwrap_or_default() {
        match o {
            id::REASON_CODE => {
                reason = Some(Tlv::read_all(v).and_then(|t| enumerated(&t)).map_err(bad)?)
            }
            id::INVALIDITY_DATE | id::HOLD_CODE => {}
            id::CERT_ISSUER => {
                return Err("it is an indirect list, which LimarePDF doesn't use".into())
            }
            o if critical => {
                return Err(format!(
                    "an entry has a critical extension LimarePDF doesn't know ({o})"
                ))
            }
            _ => {}
        }
    }
    Ok((serial, on, reason))
}

// ------------------------------------------------------------------ certificates' parts

/// The issuer's name in `c`, as written.
fn issuer_name_der(c: &Cert) -> Option<&[u8]> {
    let kids = Tlv::read_all(&c.raw).ok()?.children().ok()?;
    let tbs = kids.first()?.children().ok()?;
    let at = usize::from(tbs.first()?.tag == ctx(0));
    Some(tbs.get(at + 2)?.raw)
}

/// The bits of `c`'s public key, which key hashes digest.
fn key_bits(c: &Cert) -> &[u8] {
    let spki = c.cert.tbs_certificate().subject_public_key_info();
    spki.subject_public_key.raw_bytes()
}

/// The serial number's contents, without zero bytes in front.
fn serial(c: &Cert) -> &[u8] {
    strip_zeros(c.cert.tbs_certificate().serial_number().as_bytes())
}

/// The addresses `c` names for `method` (its authority information access).
fn access_addresses(c: &Cert, method: Oid) -> Vec<String> {
    use x509_cert::ext::pkix::{name::GeneralName, AuthorityInfoAccessSyntax};
    let Some(a) = c.extension::<AuthorityInfoAccessSyntax>() else {
        return Vec::new();
    };
    (a.0.into_iter())
        .filter(|d| d.access_method == method)
        .filter_map(|d| match d.access_location {
            GeneralName::UniformResourceIdentifier(u) => Some(u.to_string()),
            _ => None,
        })
        .collect()
}

/// The names of the distribution points `c` says its issuer's complete lists are at: those
/// for every reason, from the issuer itself.
fn crl_points(c: &Cert) -> Vec<x509_cert::ext::pkix::name::GeneralName> {
    use x509_cert::ext::pkix::{name::DistributionPointName, CrlDistributionPoints};
    let Some(points) = c.extension::<CrlDistributionPoints>() else {
        return Vec::new();
    };
    (points.0.into_iter())
        .filter(|p| p.reasons.is_none() && p.crl_issuer.is_none())
        .filter_map(|p| match p.distribution_point {
            Some(DistributionPointName::FullName(names)) => Some(names),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The addresses of the lists [`crl_points`] names.
fn crl_addresses(c: &Cert) -> Vec<String> {
    use x509_cert::ext::pkix::name::GeneralName;
    (crl_points(c).into_iter())
        .filter_map(|n| match n {
            GeneralName::UniformResourceIdentifier(u) => Some(u.to_string()),
            _ => None,
        })
        .collect()
}

// ------------------------------------------------------------------ checking

/// Why a certificate is not checked when nothing at all was found for it.
const NO_ANSWER: &str = "no answer for it was found";

/// How long an OCSP answer that gives no next update counts as current after it was made:
/// its server has newer information all the time (RFC 6960 4.2.2.1), so it says how things
/// stood then, not for how long.
const NO_NEXT_UPDATE: chrono::TimeDelta = chrono::TimeDelta::days(1);

/// What one answer says of one certificate, once it is checked.
struct Verdict {
    info: AnswerInfo,
    says: Says,
    this_update: DateTime<Utc>,
    /// When it runs out, if it says; an OCSP answer giving none, a day after it was made
    /// ([`NO_NEXT_UPDATE`]).
    next_update: Option<DateTime<Utc>>,
    /// Signed with SHA-1: what it says of a withdrawal counts, not that there was none.
    weak: bool,
}

/// The answers a check reads, each read once.
pub(crate) struct Pool {
    ocsp: Vec<(Ocsp, bool)>,
    crls: Vec<(Crl, bool)>,
    /// Certificates an OCSP responder's may be among, besides those its answer carries.
    certs: Vec<Cert>,
    /// Why asking online gave no usable answer, for each certificate asked about (its
    /// SHA-256 fingerprint).
    failed: Vec<(String, String)>,
}

impl Pool {
    /// The answers of `document` and of `online`, with `certs` to find responders among.
    pub(crate) fn new(document: &Answers, online: &OnlineAnswers, certs: Vec<Cert>) -> Pool {
        let mut pool = Pool {
            ocsp: Vec::new(),
            crls: Vec::new(),
            certs,
            failed: online.failed.clone(),
        };
        for (answers, online) in [(document, false), (&online.answers, true)] {
            for f in &answers.found {
                match f.kind {
                    AnswerKind::Ocsp => {
                        let read = read_ocsp(&f.raw).ok();
                        pool.ocsp.extend(read.map(|o| (o, online)));
                    }
                    AnswerKind::Crl => {
                        let read = read_crl(f.raw.clone()).ok();
                        pool.crls.extend(read.map(|c| (c, online)));
                    }
                }
            }
        }
        pool
    }

    /// What the answers say of `c`, issued by `issuer`, at `at`; `proven` when a trusted
    /// timestamp gives `at`. `depth` counts the responders' certificates being checked.
    pub(crate) fn status(
        &self,
        c: &Cert,
        issuer: &Cert,
        at: DateTime<Utc>,
        proven: bool,
        depth: u8,
    ) -> RevocationStatus {
        let mut good: Option<(bool, AnswerInfo)> = None;
        let mut revoked: Option<Revoked> = None;
        let mut why: Vec<String> = Vec::new();
        let not_after = c.info().not_after;
        let mut weigh = |v: std::result::Result<Verdict, String>, kind: AnswerKind| {
            let v = match v {
                Ok(v) => v,
                Err(e) => {
                    why.push(format!("{} for it can't be used: {e}", kind.a_name()));
                    return;
                }
            };
            match v.says {
                Says::Revoked(on, code) => {
                    if revoked.as_ref().is_none_or(|r| on < r.on) {
                        revoked = Some(Revoked {
                            on,
                            reason: code.and_then(reason_words),
                            answer: v.info,
                        });
                    }
                }
                Says::Unknown => why.push("its OCSP server says it doesn't know it".into()),
                Says::Good if v.weak => why.push(format!(
                    "{} for it is signed with SHA-1, which is no longer safe against forgery",
                    kind.a_name()
                )),
                Says::Good => {
                    let current = v.this_update <= at && v.next_update.is_some_and(|n| at <= n);
                    let after = at <= v.this_update && v.this_update <= not_after;
                    if !current && !after {
                        why.push(if proven {
                            "its answers had run out by the time a trusted timestamp gives".into()
                        } else {
                            "its answers have run out, and no trusted timestamp shows it was \
                             signed while they were current"
                                .into()
                        });
                        return;
                    }
                    // An answer current then is best; else the one made soonest after.
                    let better = match &good {
                        None => true,
                        Some((true, g)) => current && v.info.made > g.made,
                        Some((false, g)) => current || v.info.made < g.made,
                    };
                    if better {
                        good = Some((current, v.info));
                    }
                }
            }
        };
        for (o, online) in &self.ocsp {
            let Some(b) = &o.basic else {
                continue;
            };
            for s in b.singles.iter().filter(|s| about(s, c, issuer)) {
                let verdict = self.ocsp_verdict(b, s, issuer, *online, depth);
                weigh(verdict, AnswerKind::Ocsp);
            }
        }
        for (l, online) in &self.crls {
            if l.about(c, issuer) {
                weigh(crl_verdict(l, c, issuer, *online), AnswerKind::Crl);
            }
        }
        if let Some(r) = revoked {
            return if r.on <= at || !proven {
                RevocationStatus::Revoked(r)
            } else {
                RevocationStatus::RevokedAfter(r)
            };
        }
        if let Some((_, g)) = good {
            return RevocationStatus::Good(g);
        }
        let sha = c.info().sha256;
        let mut said: Vec<String> = (self.failed.iter())
            .filter(|(s, _)| *s == sha)
            .map(|(_, w)| w.clone())
            .collect();
        for w in why {
            if !said.contains(&w) {
                said.push(w);
            }
        }
        if said.is_empty() {
            said.push(NO_ANSWER.into());
        }
        RevocationStatus::NotChecked(said.join("; "))
    }

    /// Checks OCSP answer `b`'s single response `s` (which is about a certificate `issuer`
    /// issued): its signature, by the issuer or a responder the issuer authorised.
    fn ocsp_verdict(
        &self,
        b: &Basic,
        s: &Single,
        issuer: &Cert,
        online: bool,
        depth: u8,
    ) -> std::result::Result<Verdict, String> {
        if let Some(o) = b.unknown.or(s.unknown) {
            return Err(format!(
                "it has a critical extension LimarePDF doesn't know ({o})"
            ));
        }
        if s.next_update.is_some_and(|n| n < s.this_update) {
            return Err("it runs out before it starts".into());
        }
        let signer = if responds(&b.responder, issuer) {
            if !issuer.valid_at(b.produced.into()) {
                return Err("it was made while its issuer's certificate wasn't valid".into());
            }
            issuer.clone()
        } else {
            self.responder(b, issuer, depth)?
        };
        let whose = if signer.raw == issuer.raw {
            "issuer's"
        } else {
            "responder's"
        };
        let (alg, sig) = (Tlv::read_all(&b.alg), Tlv::read_all(&b.sig));
        let (Ok(alg), Ok(sig)) = (alg, sig) else {
            return Err("it can't be read".into());
        };
        let digest = cms_check::check_signed(&b.tbs, alg, sig, &signer, whose, "the OCSP answer")
            .map_err(|(Fail::Broken(w) | Fail::CantCheck(w))| w)?;
        Ok(Verdict {
            info: AnswerInfo {
                kind: AnswerKind::Ocsp,
                by: signer.info().display_name().to_string(),
                made: s.this_update,
                online,
            },
            says: s.says,
            this_update: s.this_update,
            next_update: Some(s.next_update.unwrap_or(s.this_update + NO_NEXT_UPDATE)),
            weak: digest == DigestAlg::Sha1,
        })
    }

    /// The OCSP responder that signed `b` for `issuer`, once it is shown the issuer
    /// authorised it (RFC 6960 4.2.2.2): issued by the issuer for OCSP signing, valid when
    /// the answer was made, and itself not withdrawn unless it says it needs no check.
    fn responder(&self, b: &Basic, issuer: &Cert, depth: u8) -> std::result::Result<Cert, String> {
        use x509_cert::ext::pkix::ExtendedKeyUsage;
        let r = (b.certs.iter().chain(&self.certs))
            .find(|c| responds(&b.responder, c))
            .ok_or("its responder's certificate isn't in it")?;
        let issued = names_issuer(issuer, r) && cms_check::check_cert_signature(r, issuer).is_ok();
        let usage = r.extension::<ExtendedKeyUsage>();
        let for_ocsp = usage.is_some_and(|u| u.0.contains(&ext::OCSP_SIGNING));
        if !issued || !for_ocsp {
            return Err("it is signed by a responder its issuer didn't authorise".into());
        }
        if !r.valid_at(b.produced.into()) {
            return Err("its responder's certificate wasn't valid when it was made".into());
        }
        if let Some(p) = trust::cert_problem(r, b.produced) {
            return Err(format!("its responder can't be used: {p}"));
        }
        if !r.key_usage_allows_signing() {
            return Err("its responder's certificate doesn't allow its key to sign".into());
        }
        if trust::raw_extension(r, ext::OCSP_NO_CHECK).is_some() {
            return Ok(r.clone());
        }
        if depth >= MAX_DEPTH {
            return Err("its responder's own certificate can't be checked".into());
        }
        match self.status(r, issuer, b.produced, true, depth + 1) {
            RevocationStatus::Good(_) => Ok(r.clone()),
            RevocationStatus::NotChecked(_) => {
                Err("its responder's own certificate couldn't be checked".into())
            }
            _ => Err("its responder's certificate was withdrawn".into()),
        }
    }
}

/// Whether `r` names `c` as the responder.
fn responds(r: &Responder, c: &Cert) -> bool {
    match r {
        Responder::Name(n) => trust::same_name(n, c.cert.tbs_certificate().subject()),
        Responder::Key(k) => *k == DigestAlg::Sha1.hash(&[key_bits(c)]),
    }
}

/// Whether `s` is about `c`, issued by `issuer` (RFC 6960's CertID).
fn about(s: &Single, c: &Cert, issuer: &Cert) -> bool {
    let Ok(d) = DigestAlg::from_oid(s.hash) else {
        return false;
    };
    let Some(name) = issuer_name_der(c) else {
        return false;
    };
    s.serial == serial(c)
        && s.name_hash == d.hash(&[name])
        && s.key_hash == d.hash(&[key_bits(issuer)])
}

/// Checks CRL `l`, which is about `c`: signed by `issuer`, which may sign such lists and was
/// valid when it was made.
fn crl_verdict(
    l: &Crl,
    c: &Cert,
    issuer: &Cert,
    online: bool,
) -> std::result::Result<Verdict, String> {
    use x509_cert::ext::pkix::KeyUsage;
    if let Some(u) = &l.unusable {
        return Err(u.clone());
    }
    if l.next_update.is_some_and(|n| n < l.this_update) {
        return Err("it runs out before it starts".into());
    }
    let usage = issuer.extension::<KeyUsage>();
    if usage.is_some_and(|k| !k.crl_sign()) {
        return Err(
            "its issuer's certificate doesn't allow its key to sign revocation lists".into(),
        );
    }
    if !issuer.valid_at(l.this_update.into()) {
        return Err("it was made while its issuer's certificate wasn't valid".into());
    }
    let (alg, sig) = (l.bytes(&l.alg), l.bytes(&l.sig));
    let (Ok(alg), Ok(sig)) = (Tlv::read_all(alg), Tlv::read_all(sig)) else {
        return Err("it can't be read".into());
    };
    let digest = cms_check::check_signed(
        l.bytes(&l.tbs),
        alg,
        sig,
        issuer,
        "issuer's",
        "the revocation list",
    )
    .map_err(|(Fail::Broken(w) | Fail::CantCheck(w))| w)?;
    let says = match l.entry(serial(c)) {
        Some((on, code)) => Says::Revoked(on, code),
        None => Says::Good,
    };
    Ok(Verdict {
        info: AnswerInfo {
            kind: AnswerKind::Crl,
            by: issuer.info().display_name().to_string(),
            made: l.this_update,
            online,
        },
        says,
        this_update: l.this_update,
        next_update: l.next_update,
        weak: digest == DigestAlg::Sha1,
    })
}

/// The revocation check of `trust`'s chain at `proof` (a trusted timestamp's time), else at
/// `now`; `None` unless the signer is trusted.
pub(crate) fn check_chain(
    pool: &Pool,
    trust: &Trust,
    proof: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Option<RevocationCheck> {
    let (at, proven) = (proof.unwrap_or(now), proof.is_some());
    let certs = match trust {
        Trust::Signer { .. } => Vec::new(),
        Trust::Authority { chain, .. } => {
            let chain = parsed(chain);
            (chain.windows(2))
                .map(|w| CertRevocation {
                    cert: w[0].info(),
                    status: pool.status(&w[0], &w[1], at, proven, 0),
                })
                .collect()
        }
        Trust::Unknown(_) | Trust::Failed(_) => return None,
    };
    Some(RevocationCheck { at, proven, certs })
}

// ------------------------------------------------------------------ asking online

/// What asking the servers found, kept with the open document and never written into it:
/// answers, issuers' certificates, and why some certificates got no answer.
#[derive(Clone, Debug, Default)]
pub struct OnlineAnswers {
    answers: Answers,
    pub(crate) certs: Vec<CertInfo>,
    /// For each certificate asked about (its SHA-256 fingerprint), why no usable answer came:
    /// one entry for each reason.
    failed: Vec<(String, String)>,
}

impl OnlineAnswers {
    /// Whether nothing was found or tried.
    pub fn is_empty(&self) -> bool {
        self.answers.found.is_empty() && self.certs.is_empty() && self.failed.is_empty()
    }

    /// Why asking gave nothing usable, in order, each reason once for each certificate: for
    /// a certificate checked, or one whose issuer's certificate was fetched.
    pub fn failures(&self) -> impl Iterator<Item = &str> {
        self.failed.iter().map(|(_, why)| why.as_str())
    }

    /// Adds what a later check found: its failures replace those of the same certificates.
    pub fn merge(&mut self, other: OnlineAnswers) {
        self.answers.take(&other.answers);
        for c in other.certs {
            if !self.certs.iter().any(|o| o.sha256 == c.sha256) {
                self.certs.push(c);
            }
        }
        let again = |s: &String| other.failed.iter().any(|(o, _)| o == s);
        self.failed.retain(|(s, _)| !again(s));
        self.failed.extend(other.failed);
    }

    /// The certificates the servers gave.
    pub(crate) fn certs(&self) -> Vec<Cert> {
        parsed(&self.certs)
    }
}

/// The certificates of `cs` that can be read.
fn parsed(cs: &[CertInfo]) -> Vec<Cert> {
    cs.iter().filter_map(|c| Cert::parse(&c.der).ok()).collect()
}

/// Whether `issuer`'s name is the one `c` names as its issuer.
fn names_issuer(issuer: &Cert, c: &Cert) -> bool {
    let subject = issuer.cert.tbs_certificate().subject();
    trust::same_name(subject, c.cert.tbs_certificate().issuer())
}

/// How an address is fetched, and how its server is named.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Ocsp,
    Crl,
    Issuer,
}

/// An OCSP request (RFC 6960 4.1) for `c`, issued by `issuer`: its serial number and the
/// SHA-1 digests of the issuer's name and key, as every OCSP server takes, and no nonce, so
/// that answers made ahead are given (a replayed answer can only say what was so after the
/// signing time, which is all that counts).
fn ocsp_request(c: &Cert, issuer: &Cert) -> Option<Vec<u8>> {
    let alg = der_seq(&[&der_oid(&oid::SHA1), &[asn1::NULL, 0]]);
    let serial = der::Encode::to_der(c.cert.tbs_certificate().serial_number()).ok()?;
    let cert_id = der_seq(&[
        &alg,
        &der_octets(&DigestAlg::Sha1.hash(&[issuer_name_der(c)?])),
        &der_octets(&DigestAlg::Sha1.hash(&[key_bits(issuer)])),
        &serial,
    ]);
    let request = der_seq(&[&der_seq(&[&der_seq(&[&cert_id])])]);
    Some(der_seq(&[&request]))
}

/// Why `address` isn't asked, in words.
fn not_asked(n: http::NotAsked, address: &str) -> String {
    let a = crate::display_line(address, 100);
    match n {
        http::NotAsked::Https => format!(
            "its address {a} is an HTTPS one, and LimarePDF asks over plain HTTP only (what \
             these servers answer is signed)"
        ),
        http::NotAsked::Scheme(_) => {
            format!("its address {a} is of a kind LimarePDF doesn't ask")
        }
        _ => format!("its address {a} can't be read"),
    }
}

/// How a server is named in messages.
fn server_name(host: &str, ask: Ask) -> String {
    let host = crate::display_line(host, 80);
    match ask {
        Ask::Ocsp => format!("the OCSP server {host}"),
        Ask::Crl => format!("the CRL server {host}"),
        Ask::Issuer => format!("the certificate server {host}"),
    }
}

/// Why what `address` sent isn't an answer at all, if it isn't.
fn answer_problem(address: &str, ask: Ask, bytes: &[u8]) -> Option<String> {
    let host = http::Address::parse(address, false)
        .map(|a| a.host)
        .unwrap_or_default();
    let who = server_name(&host, ask);
    match ask {
        Ask::Ocsp => match read_ocsp(bytes) {
            Err(_) => Some(format!("{who} sent something that isn't an OCSP answer")),
            Ok(o) if o.status != 0 => Some(format!(
                "{who} answered that it {}",
                match o.status {
                    1 => "can't read the request",
                    2 => "had an internal error",
                    3 => "is busy, to try later",
                    5 => "answers signed requests only",
                    6 => "doesn't answer for this certificate",
                    _ => "can't answer",
                }
            )),
            Ok(_) => None,
        },
        Ask::Crl => (read_crl(bytes.into()).is_err())
            .then(|| format!("{who} sent something that isn't a revocation list")),
        Ask::Issuer => None,
    }
}

/// What a server sent, or why nothing came, in words.
type Fetched = std::result::Result<Vec<u8>, String>;

/// What is at `address` (with `body`, an OCSP request posted), or why not, in words.
fn fetch(address: &str, ask: Ask, body: Option<&[u8]>, limit: Duration) -> Fetched {
    let a = http::Address::parse(address, false).map_err(|n| not_asked(n, address))?;
    let who = server_name(&a.host, ask);
    let most = match ask {
        Ask::Crl => MOST_CRL,
        Ask::Ocsp | Ask::Issuer => MOST_OCSP,
    };
    let server = a.server();
    let answer = match body {
        Some(body) => http::post(&http::Post {
            who: &who,
            server: &server,
            path: &a.path,
            content_type: "application/ocsp-request",
            body,
            limit,
            most,
        }),
        None => http::get(&http::Get {
            who: &who,
            server: &server,
            path: &a.path,
            limit,
            most,
        }),
    }
    .map_err(|e| format!("{e:#}"))?;
    match answer.code {
        200 => Ok(answer.body),
        301 | 302 | 303 | 307 | 308 => Err(format!(
            "{who} sent LimarePDF to {}, which isn't followed",
            crate::display_line(answer.header("Location").unwrap_or("another address"), 80)
        )),
        _ => Err(format!(
            "{who} answered “{}”",
            crate::display_line(&answer.status_line, 80)
        )),
    }
}

/// An address, and the OCSP request posted to it if there is one.
type Request = (String, Option<Vec<u8>>);

/// When a check stops asking by itself: [`ALL`] (or a test's time) after it started.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Until {
    at: Instant,
    all: Duration,
}

impl Until {
    /// `all` from now.
    pub(crate) fn after(all: Duration) -> Until {
        Until {
            at: Instant::now() + all,
            all,
        }
    }

    /// Why nothing more is asked once it has passed.
    fn reached(&self) -> String {
        format!(
            "LimarePDF already asked for as long as it does in one check, {}",
            in_words(self.all)
        )
    }
}

/// Fetches, keeping what each address gave so it is asked once.
struct Fetcher<'a> {
    /// What each server is given, and when the check stops asking.
    limit: Duration,
    until: Until,
    /// Asked before each request: the user stopped the work (the window's Cancel).
    stop: &'a dyn Fn() -> bool,
    asked: usize,
    kept: Vec<(Request, Fetched)>,
}

impl<'a> Fetcher<'a> {
    fn new(limit: Duration, until: Until, stop: &'a dyn Fn() -> bool) -> Fetcher<'a> {
        Fetcher {
            limit,
            until,
            stop,
            asked: 0,
            kept: Vec::new(),
        }
    }

    fn get(&mut self, address: &str, ask: Ask, body: Option<Vec<u8>>) -> Fetched {
        let key = (address.to_string(), body);
        if let Some((_, got)) = self.kept.iter().find(|(k, _)| *k == key) {
            return got.clone();
        }
        if (self.stop)() {
            return Err("the check was stopped".into());
        }
        let left = self.until.at.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(self.until.reached());
        }
        if self.asked >= MAX_ASKS {
            return Err("LimarePDF already asked as many servers as it does in one check".into());
        }
        self.asked += 1;
        let cut = left < self.limit;
        let mut got = fetch(address, ask, key.1.as_deref(), self.limit.min(left));
        // A wait cut short by the check's end can end a moment before it.
        let slack = Duration::from_millis(50);
        if got.is_err() && cut && Instant::now() + slack >= self.until.at {
            got = Err(self.until.reached());
        }
        self.kept.push((key, got.clone()));
        got
    }
}

/// `d` in words, to the nearest second: "2 minutes", "90 seconds", "1 second".
fn in_words(d: Duration) -> String {
    let s = (d.as_millis() + 500) / 1000;
    match (s / 60, s % 60) {
        (1, 0) => "1 minute".into(),
        (m, 0) if m > 1 => format!("{m} minutes"),
        (0, 1) => "1 second".into(),
        _ => format!("{s} seconds"),
    }
}

/// Asks the servers the certificates of `report`'s signatures name, as the user asked
/// (`SignatureReport::ask_online`): first, for each signer and timestamp authority nothing
/// trusted vouches for, the certificates of issuers missing from its chain (its issuer's
/// CA-issuers address); then, for each certificate of a trusted chain no answer covers, its
/// OCSP server, else its CRL. Each server is asked once, over plain HTTP, within `limit`,
/// none once `until` has passed or `stop` says to.
pub(crate) fn ask(
    report: &SignatureReport,
    list: &trust::TrustList,
    limit: Duration,
    until: Until,
    stop: &dyn Fn() -> bool,
) -> OnlineAnswers {
    let mut got = OnlineAnswers::default();
    let mut fetcher = Fetcher::new(limit, until, stop);
    let mut work = report.clone();
    for _ in 0..MAX_CHAIN {
        let mut added = false;
        for c in missing_issuers(&work) {
            // Why none of its addresses gave a certificate, kept unless one did.
            let (mut fails, mut came) = (Vec::new(), false);
            for address in access_addresses(&c, id::AD_CA_ISSUERS) {
                let bytes = match fetcher.get(&address, Ask::Issuer, None) {
                    Ok(bytes) => bytes,
                    Err(why) => {
                        fails.push(why);
                        continue;
                    }
                };
                let read = trust::read_certificates(&bytes).unwrap_or_default();
                if read.is_empty() {
                    let host = http::Address::parse(&address, false).map(|a| a.host);
                    let who = server_name(&host.unwrap_or_default(), Ask::Issuer);
                    fails.push(format!("{who} sent no certificate LimarePDF can read"));
                }
                for i in read {
                    came = true;
                    if !got.certs.iter().any(|o| o.sha256 == i.sha256) {
                        got.certs.push(i);
                        added = true;
                    }
                }
            }
            // Each round of looking asks again (answered from what was kept): said once.
            let sha = c.info().sha256;
            for why in fails.into_iter().filter(|_| !came) {
                if !got.failed.iter().any(|(s, w)| *s == sha && *w == why) {
                    got.failed.push((sha.clone(), why));
                }
            }
        }
        if !added {
            break;
        }
        work.add_online(got.clone(), list);
    }
    work.add_online(got.clone(), list);
    let mut responders = work.pool_certs();
    responders.extend(got.certs());
    for (c, issuer, at, proven) in not_checked(&work) {
        let mut fails: Vec<String> = Vec::new();
        let ocsp = access_addresses(&c, id::AD_OCSP);
        let crls = crl_addresses(&c);
        if ocsp.is_empty() && crls.is_empty() {
            fails.push("it names no server to ask".into());
        }
        let mut done = false;
        let sources = [(Ask::Ocsp, ocsp), (Ask::Crl, crls)];
        'sources: for (kind, addresses) in sources {
            for address in addresses {
                let body = match kind {
                    Ask::Ocsp => match ocsp_request(&c, &issuer) {
                        Some(b) => Some(b),
                        None => continue,
                    },
                    _ => None,
                };
                let bytes = match fetcher.get(&address, kind, body) {
                    Ok(bytes) => bytes,
                    // Said once, though each address left gives it (the check's end).
                    Err(why) if fails.contains(&why) => continue,
                    Err(why) => {
                        fails.push(why);
                        continue;
                    }
                };
                if let Some(why) = answer_problem(&address, kind, &bytes) {
                    fails.push(why);
                    continue;
                }
                let found = if kind == Ask::Ocsp {
                    AnswerKind::Ocsp
                } else {
                    AnswerKind::Crl
                };
                let mut one = Answers::default();
                one.push(found, &bytes);
                got.answers.push(found, &bytes);
                let pool = Pool::new(&one, &OnlineAnswers::default(), responders.clone());
                match pool.status(&c, &issuer, at, proven, 0) {
                    // Why it can't be used is said again from the answer kept.
                    RevocationStatus::NotChecked(why) if why == NO_ANSWER => {
                        let host = http::Address::parse(&address, false).map(|a| a.host);
                        let who = server_name(&host.unwrap_or_default(), kind);
                        fails.push(format!("{who} answered about other certificates"));
                    }
                    RevocationStatus::NotChecked(_) => {}
                    _ => {
                        done = true;
                        break 'sources;
                    }
                }
            }
        }
        if !done {
            let sha = c.info().sha256;
            got.failed.retain(|(s, _)| *s != sha);
            let fails = fails.into_iter().map(|f| (sha.clone(), f));
            got.failed.extend(fails);
        }
    }
    got
}

/// The first certificate up each untrusted chain whose issuer LimarePDF doesn't have: one for
/// each valid signature's signer, and its timestamp's authority, that nothing trusted vouches
/// for.
fn missing_issuers(r: &SignatureReport) -> Vec<Cert> {
    let known = r.pool_certs();
    let mut out: Vec<Cert> = Vec::new();
    for s in r.signatures.iter().filter(|s| s.status == SigStatus::Valid) {
        let mut starts: Vec<(&CertInfo, &[CertInfo])> = Vec::new();
        if let (Some(Trust::Unknown(_)), Some(c)) = (&s.trust, &s.signer) {
            starts.push((c, &s.certificates));
        }
        let stamp = s.timestamp.as_ref();
        if let Some(ts) = stamp.filter(|t| matches!(t.trust, Some(Trust::Unknown(_)))) {
            starts.push((&ts.authority, &ts.certificates));
        }
        for (signer, carried) in starts {
            let mut pool = parsed(carried);
            pool.extend(known.iter().cloned());
            let Ok(mut c) = Cert::parse(&signer.der) else {
                continue;
            };
            for _ in 0..MAX_CHAIN {
                if trust::self_issued(&c) {
                    break;
                }
                let up = pool
                    .iter()
                    .find(|p| p.raw != c.raw && names_issuer(p, &c) && trust::key_ids_agree(p, &c));
                match up {
                    Some(p) => c = p.clone(),
                    None => {
                        if !out.iter().any(|o| o.raw == c.raw) {
                            out.push(c);
                        }
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Each certificate of a trusted chain no answer covers, once: with its issuer, the time it
/// is checked at and whether a trusted timestamp gives it.
fn not_checked(r: &SignatureReport) -> Vec<(Cert, Cert, DateTime<Utc>, bool)> {
    let mut out: Vec<(Cert, Cert, DateTime<Utc>, bool)> = Vec::new();
    for s in r.signatures.iter().filter(|s| s.status == SigStatus::Valid) {
        let stamp = s.timestamp.as_ref().map(|t| (&t.trust, &t.revocation));
        for (trust, check) in [(&s.trust, &s.revocation)].into_iter().chain(stamp) {
            let (Some(Trust::Authority { chain, .. }), Some(check)) = (trust, check) else {
                continue;
            };
            let chain = parsed(chain);
            for (k, cr) in check.certs.iter().enumerate() {
                let (Some(c), Some(i)) = (chain.get(k), chain.get(k + 1)) else {
                    continue;
                };
                if matches!(cr.status, RevocationStatus::NotChecked(_))
                    && !out.iter().any(|(o, ..)| o.raw == c.raw)
                {
                    out.push((c.clone(), i.clone(), check.at, check.proven));
                }
            }
        }
    }
    out
}

// ------------------------------------------------------------------ adding them to documents

impl Answers {
    /// Each answer, with its kind, as it was found.
    pub(crate) fn each(&self) -> impl Iterator<Item = (AnswerKind, &[u8])> {
        self.found.iter().map(|f| (f.kind, &*f.raw))
    }
}

impl OnlineAnswers {
    /// Each answer the servers gave, with its kind, as it came (`ltv.rs` writes them).
    pub(crate) fn answers(&self) -> impl Iterator<Item = (AnswerKind, &[u8])> {
        self.answers.each()
    }
}

/// Whether `raw`, an answer of kind `kind`, is about `c`, issued by `issuer`: an OCSP answer
/// saying something of it, or a revocation list of its issuer's covering it. Whether what it
/// says can be used is checking's to say.
pub(crate) fn concerns(kind: AnswerKind, raw: &[u8], c: &Cert, issuer: &Cert) -> bool {
    match kind {
        AnswerKind::Ocsp => (read_ocsp(raw).ok().and_then(|o| o.basic))
            .is_some_and(|b| b.singles.iter().any(|s| about(s, c, issuer))),
        AnswerKind::Crl => read_crl(raw.into()).is_ok_and(|l| l.about(c, issuer)),
    }
}

/// The servers an online check of `report` asks first ([`ask`]), each host once: those
/// holding issuers' certificates that untrusted chains lack, then the OCSP and CRL servers of
/// the certificates of trusted chains no answer covers. The issuers' certificates fetched may
/// name more. Addresses that aren't asked (HTTPS ones) are left out.
pub(crate) fn servers(report: &SignatureReport) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |address: String| {
        if let Ok(a) = http::Address::parse(&address, false) {
            if !out.contains(&a.host) {
                out.push(a.host);
            }
        }
    };
    for c in missing_issuers(report) {
        access_addresses(&c, id::AD_CA_ISSUERS)
            .into_iter()
            .for_each(&mut add);
    }
    for (c, ..) in not_checked(report) {
        let ocsp = access_addresses(&c, id::AD_OCSP);
        ocsp.into_iter().chain(crl_addresses(&c)).for_each(&mut add);
    }
    out
}

/// What the `revocation` fuzz target reads (#252): `data` is a certificate and its issuer's
/// (each its length in 2 bytes, then the certificate), then an answer. The answer is read as
/// an OCSP answer, as a CRL, and as the places signatures carry them, then checked for the
/// certificate at a time, with and without a trusted timestamp. Gives what it said, for the
/// tests that the target's seeds go as far as checking does.
#[cfg(any(fuzzing, test))]
pub(crate) fn fuzz_answer(data: &[u8]) -> Option<Vec<RevocationStatus>> {
    let take = |d: &[u8]| -> Option<(Vec<u8>, usize)> {
        let (len, rest) = d.split_first_chunk::<2>()?;
        let n = usize::from(u16::from_be_bytes(*len));
        Some((rest.get(..n)?.to_vec(), 2 + n))
    };
    let (cert, a) = take(data)?;
    let (issuer, b) = take(&data[a..])?;
    let answer = &data[a + b..];
    let mut found = Answers::default();
    found.push(AnswerKind::Ocsp, answer);
    found.push(AnswerKind::Crl, answer);
    found.add_choices(&[answer.to_vec()]);
    found.add_archive(answer);
    let (cert, issuer) = (Cert::parse(&cert).ok()?, Cert::parse(&issuer).ok()?);
    let pool = Pool::new(&found, &OnlineAnswers::default(), vec![issuer.clone()]);
    let at = DateTime::from_timestamp(1_780_315_200, 0)?;
    Some(
        [true, false]
            .iter()
            .map(|&proven| pool.status(&cert, &issuer, at, proven, 0))
            .collect(),
    )
}

#[cfg(test)]
mod tests;
