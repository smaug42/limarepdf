//! Stand-in certificate authorities and servers for the tests of checking whether certificates
//! were withdrawn (#252): core's own, and the app's and the command line's through the
//! `test-seams` feature. An authority has a P-256 key made as it starts; it issues certificates
//! naming the servers to ask, and signs OCSP answers and revocation lists as it is told. The
//! stand-in server, an HTTP server on 127.0.0.1, hands out what it is given at each path.

use crate::asn1::{self, ctx, der as tlv, der_octets, der_oid, der_seq, der_uint, Tlv};
use crate::cms_check::{oid, Cert, CertInfo, DigestAlg};
use crate::ids::UnlockedId;
use crate::revocation::{self, OnlineAnswers};
use crate::sig_verify::SignatureReport;
use crate::trust::{ext, TrustList};
use chrono::{DateTime, Datelike, TimeZone, Utc};
use der::asn1::ObjectIdentifier as Oid;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const OCSP: Oid = Oid::new_unwrap("1.3.6.1.5.5.7.48.1");
const CA_ISSUERS: Oid = Oid::new_unwrap("1.3.6.1.5.5.7.48.2");
const OCSP_BASIC: Oid = Oid::new_unwrap("1.3.6.1.5.5.7.48.1.1");
const CRL_NUMBER: Oid = Oid::new_unwrap("2.5.29.20");
const REASON_CODE: Oid = Oid::new_unwrap("2.5.29.21");
const DELTA_CRL: Oid = Oid::new_unwrap("2.5.29.27");
const ISSUING_POINT: Oid = Oid::new_unwrap("2.5.29.28");
const UNKNOWN: Oid = Oid::new_unwrap("1.3.6.1.4.1.99999.1");

/// A time, as tests write one: `"2026-06-01 12:00"`, UTC.
pub fn at(t: &str) -> DateTime<Utc> {
    let t = chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M").unwrap();
    Utc.from_utc_datetime(&t)
}

/// `hours` from now (before it, when negative).
pub fn from_now(hours: i64) -> DateTime<Utc> {
    Utc::now() + chrono::Duration::hours(hours)
}

/// What a certificate is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A certificate authority, which may issue certificates and sign revocation lists.
    Authority,
    /// The same, its key not allowed to sign revocation lists.
    AuthorityNoCrls,
    /// A signer of documents.
    Signer,
    /// A timestamp authority.
    Timestamps,
    /// An OCSP responder its issuer authorises.
    Responder,
    /// A signer of documents that claims to be an OCSP responder, without being allowed to.
    NotAResponder,
}

/// A certificate to issue.
#[derive(Clone, Debug)]
pub struct Issue {
    pub name: String,
    pub serial: u64,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub role: Role,
    /// Its OCSP server's address (authority information access).
    pub ocsp: Option<String>,
    /// Where its issuer's revocation list is (CRL distribution points).
    pub crl: Option<String>,
    /// Where its issuer's certificate is (authority information access).
    pub issuers: Option<String>,
    /// It says it needs no check (OCSP responders' `ocsp-nocheck`).
    pub no_check: bool,
}

impl Default for Issue {
    fn default() -> Self {
        Issue {
            name: "Stand-in".into(),
            serial: 2,
            from: at("2020-01-01 00:00"),
            to: at("2040-01-01 00:00"),
            role: Role::Signer,
            ocsp: None,
            crl: None,
            issuers: None,
            no_check: false,
        }
    }
}

/// What an OCSP answer or revocation list says of one certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    Good,
    /// Withdrawn then, with a reason code if one is given.
    Revoked(DateTime<Utc>, Option<u8>),
    /// The OCSP server doesn't know it.
    Unknown,
}

/// An OCSP answer to make.
#[derive(Clone, Debug)]
pub struct Ocsp {
    /// The certificates it is about, each with its issuer's certificate and what it says.
    pub about: Vec<(Vec<u8>, Vec<u8>, Says)>,
    pub produced: DateTime<Utc>,
    pub this_update: DateTime<Utc>,
    pub next_update: Option<DateTime<Utc>>,
    /// Name the responder by its key rather than its name.
    pub by_key: bool,
    /// Certificates it carries.
    pub carry: Vec<Vec<u8>>,
    /// Signed with SHA-1.
    pub sha1: bool,
    /// Its response status, 0 when it answers.
    pub status: u8,
    /// A critical extension no one knows.
    pub critical: bool,
    /// Flip a bit of its signature.
    pub corrupt: bool,
    /// A bare BasicOCSPResponse, as some signers store one.
    pub bare: bool,
}

impl Default for Ocsp {
    fn default() -> Self {
        Ocsp {
            about: Vec::new(),
            produced: at("2026-06-01 12:00"),
            this_update: at("2026-06-01 12:00"),
            next_update: Some(at("2026-06-08 12:00")),
            by_key: false,
            carry: Vec::new(),
            sha1: false,
            status: 0,
            critical: false,
            corrupt: false,
            bare: false,
        }
    }
}

/// A revocation list to make.
#[derive(Clone, Debug)]
pub struct Crl {
    /// The withdrawn certificates' serial numbers, each with when and a reason code.
    pub revoked: Vec<(u64, DateTime<Utc>, Option<u8>)>,
    pub this_update: DateTime<Utc>,
    pub next_update: Option<DateTime<Utc>>,
    /// A delta list.
    pub delta: bool,
    /// An indirect list (issuing distribution point).
    pub indirect: bool,
    /// For some reasons only (issuing distribution point).
    pub some_reasons: bool,
    /// The distribution point it covers (issuing distribution point).
    pub scope: Option<String>,
    /// A critical extension no one knows.
    pub critical: bool,
    /// Flip a bit of its signature.
    pub corrupt: bool,
}

impl Default for Crl {
    fn default() -> Self {
        Crl {
            revoked: Vec::new(),
            this_update: at("2026-06-01 12:00"),
            next_update: Some(at("2026-07-01 12:00")),
            delta: false,
            indirect: false,
            some_reasons: false,
            scope: None,
            critical: false,
            corrupt: false,
        }
    }
}

/// A stand-in certificate authority, or any holder of a key and a certificate.
#[derive(Clone)]
pub struct Ca {
    key: p256::ecdsa::SigningKey,
    cert: Vec<u8>,
}

fn new_key() -> p256::ecdsa::SigningKey {
    use getrandom::{rand_core::UnwrapErr, SysRng};
    use p256::elliptic_curve::Generate;
    p256::ecdsa::SigningKey::generate_from_rng(&mut UnwrapErr(SysRng))
}

impl Ca {
    /// A new root authority named `name`, valid 2020 to 2040.
    pub fn root(name: &str) -> Ca {
        let key = new_key();
        let i = Issue {
            name: name.into(),
            serial: 1,
            role: Role::Authority,
            ..Issue::default()
        };
        let cert = build(&key, &i, &key, &name_der(name), None);
        Ca { key, cert }
    }

    /// A certificate issued as `i` says, for a new key.
    pub fn issue(&self, i: &Issue) -> Ca {
        let key = new_key();
        let me = Cert::parse(&self.cert).unwrap();
        let subject = der::Encode::to_der(me.cert.tbs_certificate().subject()).unwrap();
        let cert = build(&key, i, &self.key, &subject, me.subject_key_id());
        Ca { key, cert }
    }

    /// The certificate, DER.
    pub fn cert(&self) -> Vec<u8> {
        self.cert.clone()
    }

    pub fn info(&self) -> CertInfo {
        Cert::parse(&self.cert).unwrap().info()
    }

    /// The key, PKCS#8.
    pub fn pkcs8(&self) -> Vec<u8> {
        use p256::pkcs8::EncodePrivateKey;
        self.key.to_pkcs8_der().unwrap().as_bytes().to_vec()
    }

    /// An ID to sign with, its chain `chain` (issuer first).
    pub fn id(&self, chain: &[&Ca]) -> UnlockedId {
        let chain = chain.iter().map(|c| c.info()).collect();
        crate::ids::stand_in_id(self.key.clone(), self.info(), chain)
    }

    /// A signature over `data`, with its algorithm identifier.
    fn sign(&self, data: &[u8], sha1: bool) -> (Vec<u8>, Vec<u8>) {
        sign(&self.key, data, sha1)
    }

    /// An OCSP answer signed with this key.
    pub fn ocsp(&self, o: &Ocsp) -> Vec<u8> {
        let gen = |t: DateTime<Utc>| written_time(asn1::GENERALIZED_TIME, "%Y%m%d%H%M%SZ", t);
        let me = Cert::parse(&self.cert).unwrap();
        let responder = if o.by_key {
            tlv(ctx(2), &der_octets(&DigestAlg::Sha1.hash(&[key_bits(&me)])))
        } else {
            let n = der::Encode::to_der(me.cert.tbs_certificate().subject()).unwrap();
            tlv(ctx(1), &n)
        };
        let singles: Vec<Vec<u8>> = (o.about.iter())
            .map(|(c, issuer, says)| {
                let (c, issuer) = (Cert::parse(c).unwrap(), Cert::parse(issuer).unwrap());
                let alg = der_seq(&[&der_oid(&oid::SHA1), &[asn1::NULL, 0]]);
                let serial = der::Encode::to_der(c.cert.tbs_certificate().serial_number()).unwrap();
                let id = der_seq(&[
                    &alg,
                    &der_octets(&DigestAlg::Sha1.hash(&[&issuer_name(&c)])),
                    &der_octets(&DigestAlg::Sha1.hash(&[key_bits(&issuer)])),
                    &serial,
                ]);
                let status = match says {
                    Says::Good => vec![0x80, 0],
                    Says::Unknown => vec![0x82, 0],
                    Says::Revoked(on, reason) => {
                        let mut r = gen(*on);
                        if let Some(code) = reason {
                            r.extend(tlv(ctx(0), &tlv(0x0a, &[*code])));
                        }
                        tlv(0xa1, &r)
                    }
                };
                let mut parts = vec![id, status, gen(o.this_update)];
                parts.extend(o.next_update.map(|n| tlv(ctx(0), &gen(n))));
                seq(&parts)
            })
            .collect();
        let mut data = vec![responder, gen(o.produced), seq(&singles)];
        if o.critical {
            let unknown = extension(UNKNOWN, true, &[asn1::NULL, 0]);
            data.push(tlv(ctx(1), &der_seq(&[&unknown])));
        }
        let tbs = seq(&data);
        let (mut sig, alg) = self.sign(&tbs, o.sha1);
        if o.corrupt {
            let n = sig.len() / 2;
            sig[n] ^= 1;
        }
        let mut basic = vec![tbs, alg, bits(&sig)];
        if !o.carry.is_empty() {
            basic.push(tlv(ctx(0), &seq(&o.carry)));
        }
        let basic = seq(&basic);
        if o.bare {
            return basic;
        }
        let status = tlv(0x0a, &[o.status]);
        if o.status != 0 {
            return der_seq(&[&status]);
        }
        let bytes = der_seq(&[&der_oid(&OCSP_BASIC), &der_octets(&basic)]);
        der_seq(&[&status, &tlv(ctx(0), &bytes)])
    }

    /// A revocation list signed with this key, as this authority's.
    pub fn crl(&self, l: &Crl) -> Vec<u8> {
        let me = Cert::parse(&self.cert).unwrap();
        let (_, alg) = self.sign(b"", false);
        let issuer = der::Encode::to_der(me.cert.tbs_certificate().subject()).unwrap();
        let mut tbs = vec![der_uint(1), alg, issuer, time(l.this_update)];
        tbs.extend(l.next_update.map(time));
        if !l.revoked.is_empty() {
            let entries: Vec<Vec<u8>> = (l.revoked.iter())
                .map(|(serial, on, reason)| {
                    let mut e = vec![der_uint(*serial), time(*on)];
                    if let Some(code) = reason {
                        let r = extension(REASON_CODE, false, &tlv(0x0a, &[*code]));
                        e.push(der_seq(&[&r]));
                    }
                    seq(&e)
                })
                .collect();
            tbs.push(seq(&entries));
        }
        let mut exts = vec![extension(CRL_NUMBER, false, &der_uint(1))];
        if let Some(k) = me.subject_key_id() {
            let aki = der_seq(&[&tlv(0x80, &k)]);
            exts.push(extension(ext::AUTHORITY_KEY_ID, false, &aki));
        }
        if l.delta {
            exts.push(extension(DELTA_CRL, true, &der_uint(1)));
        }
        if l.indirect || l.some_reasons || l.scope.is_some() {
            let mut idp = Vec::new();
            if let Some(s) = &l.scope {
                idp.extend(tlv(ctx(0), &tlv(ctx(0), &tlv(0x86, s.as_bytes()))));
            }
            if l.some_reasons {
                idp.extend(tlv(0x83, &[0x07, 0x80]));
            }
            if l.indirect {
                idp.extend(tlv(0x84, &[0xff]));
            }
            exts.push(extension(ISSUING_POINT, true, &tlv(asn1::SEQUENCE, &idp)));
        }
        if l.critical {
            exts.push(extension(UNKNOWN, true, &[asn1::NULL, 0]));
        }
        tbs.push(tlv(ctx(0), &seq(&exts)));
        let tbs = seq(&tbs);
        let (mut sig, alg) = self.sign(&tbs, false);
        if l.corrupt {
            let n = sig.len() / 2;
            sig[n] ^= 1;
        }
        der_seq(&[&tbs, &alg, &bits(&sig)])
    }
}

/// An ECDSA signature over `data` with `key` (SHA-256, or SHA-1), and its algorithm.
fn sign(key: &p256::ecdsa::SigningKey, data: &[u8], sha1: bool) -> (Vec<u8>, Vec<u8>) {
    use p256::ecdsa::signature::hazmat::PrehashSigner;
    let (digest, alg) = match sha1 {
        true => (DigestAlg::Sha1, oid::ECDSA_SHA1),
        false => (DigestAlg::Sha256, oid::ECDSA_SHA256),
    };
    let sig: p256::ecdsa::Signature = key.sign_prehash(&digest.hash(&[data])).unwrap();
    (sig.to_der().as_bytes().to_vec(), der_seq(&[&der_oid(&alg)]))
}

fn bits(b: &[u8]) -> Vec<u8> {
    tlv(asn1::BIT_STRING, &[&[0u8][..], b].concat())
}

/// A SEQUENCE of `parts`, each written already.
fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    der_seq(&parts.iter().map(Vec::as_slice).collect::<Vec<_>>())
}

/// `t` written as `format` says, under `tag`.
fn written_time(tag: u8, format: &str, t: DateTime<Utc>) -> Vec<u8> {
    tlv(tag, t.format(format).to_string().as_bytes())
}

/// A UTCTime, or a GeneralizedTime from 2050.
fn time(t: DateTime<Utc>) -> Vec<u8> {
    if (1950..2050).contains(&t.year()) {
        written_time(asn1::UTC_TIME, "%y%m%d%H%M%SZ", t)
    } else {
        written_time(asn1::GENERALIZED_TIME, "%Y%m%d%H%M%SZ", t)
    }
}

/// A name of one common name.
fn name_der(cn: &str) -> Vec<u8> {
    let atv = der_seq(&[&der_oid(&oid::COMMON_NAME), &tlv(0x0c, cn.as_bytes())]);
    der_seq(&[&tlv(asn1::SET, &atv)])
}

fn extension(o: Oid, critical: bool, value: &[u8]) -> Vec<u8> {
    match critical {
        true => der_seq(&[&der_oid(&o), &[0x01, 0x01, 0xff], &der_octets(value)]),
        false => der_seq(&[&der_oid(&o), &der_octets(value)]),
    }
}

fn key_bits(c: &Cert) -> &[u8] {
    let spki = c.cert.tbs_certificate().subject_public_key_info();
    spki.subject_public_key.raw_bytes()
}

/// The issuer's name in `c`, as written.
fn issuer_name(c: &Cert) -> Vec<u8> {
    let kids = Tlv::read_all(&c.raw).unwrap().children().unwrap();
    let tbs = kids[0].children().unwrap();
    let at = usize::from(tbs[0].tag == ctx(0));
    tbs[at + 2].raw.to_vec()
}

/// A certificate for `key` as `i` says, issued by `issuer` (named `issuer_name`, its key
/// identifier `issuer_key`).
fn build(
    key: &p256::ecdsa::SigningKey,
    i: &Issue,
    by: &p256::ecdsa::SigningKey,
    issuer_name: &[u8],
    issuer_key: Option<Vec<u8>>,
) -> Vec<u8> {
    let spki = spki::SubjectPublicKeyInfoOwned::from_key(key.verifying_key()).unwrap();
    let spki = der::Encode::to_der(&spki).unwrap();
    let (_, alg) = sign(by, b"", false);
    let ski = {
        let info = Tlv::read_all(&spki).unwrap().children().unwrap();
        DigestAlg::Sha1.hash(&[&info[1].body[1..]])
    };
    let ca = matches!(i.role, Role::Authority | Role::AuthorityNoCrls);
    let basic: &[&[u8]] = if ca { &[&[0x01, 0x01, 0xff]] } else { &[] };
    let mut exts = vec![extension(ext::BASIC_CONSTRAINTS, true, &der_seq(basic))];
    let usage: &[u8] = match i.role {
        Role::Authority => &[0x01, 0x06],
        Role::AuthorityNoCrls => &[0x02, 0x04],
        Role::Signer | Role::NotAResponder => &[0x06, 0xc0],
        Role::Timestamps => &[0x06, 0xc0],
        Role::Responder => &[0x07, 0x80],
    };
    let usage = tlv(asn1::BIT_STRING, usage);
    exts.push(extension(ext::KEY_USAGE, true, &usage));
    match i.role {
        Role::Timestamps => {
            let eku = der_seq(&[&der_oid(&ext::TIME_STAMPING)]);
            exts.push(extension(ext::EXT_KEY_USAGE, true, &eku));
        }
        Role::Responder => {
            let eku = der_seq(&[&der_oid(&ext::OCSP_SIGNING)]);
            exts.push(extension(ext::EXT_KEY_USAGE, false, &eku));
        }
        _ => {}
    }
    exts.push(extension(ext::SUBJECT_KEY_ID, false, &der_octets(&ski)));
    if let Some(k) = issuer_key {
        let aki = der_seq(&[&tlv(0x80, &k)]);
        exts.push(extension(ext::AUTHORITY_KEY_ID, false, &aki));
    }
    let mut access = Vec::new();
    if let Some(a) = &i.ocsp {
        access.push(der_seq(&[&der_oid(&OCSP), &tlv(0x86, a.as_bytes())]));
    }
    if let Some(a) = &i.issuers {
        access.push(der_seq(&[&der_oid(&CA_ISSUERS), &tlv(0x86, a.as_bytes())]));
    }
    if !access.is_empty() {
        exts.push(extension(ext::AUTHORITY_INFO, false, &seq(&access)));
    }
    if let Some(a) = &i.crl {
        let point = tlv(ctx(0), &tlv(ctx(0), &tlv(0x86, a.as_bytes())));
        let points = der_seq(&[&der_seq(&[&point])]);
        exts.push(extension(ext::CRL_POINTS, false, &points));
    }
    if i.no_check {
        exts.push(extension(ext::OCSP_NO_CHECK, false, &[asn1::NULL, 0]));
    }
    let tbs = der_seq(&[
        &tlv(ctx(0), &der_uint(2)),
        &der_uint(i.serial),
        &alg,
        issuer_name,
        &der_seq(&[&time(i.from), &time(i.to)]),
        &name_der(&i.name),
        &spki,
        &tlv(ctx(3), &seq(&exts)),
    ]);
    let (sig, alg) = sign(by, &tbs, false);
    der_seq(&[&tbs, &alg, &bits(&sig)])
}

/// [`SignatureReport::ask_online`] with each server given at most `limit`.
pub fn ask_within(report: &SignatureReport, list: &TrustList, limit: Duration) -> OnlineAnswers {
    let until = revocation::Until::after(revocation::ALL);
    revocation::ask(report, list, limit, until, &|| false)
}

/// [`crate::add_validation`], each server but the timestamp server given at most `limit`.
pub fn add_validation_within(
    original: &[u8],
    req: &crate::ValidationRequest,
    limit: Duration,
) -> crate::Result<crate::Validated> {
    let until = revocation::Until::after(revocation::ALL);
    let ask = |r: &_, l: &_| revocation::ask(r, l, limit, until, &|| false);
    crate::ltv::add_with(original, req, &|| false, &ask)
}

// ------------------------------------------------------------------ the stand-in server

/// How the stand-in answers at a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// This, with 200 OK.
    Body(Vec<u8>),
    /// This HTTP status, with a page.
    Status(u16),
    /// A redirect to this address.
    Redirect(String),
    /// An answer of this many bytes, more than LimarePDF reads.
    TooLong(usize),
    /// No answer: the connection is kept open until the stand-in is dropped.
    Silent,
}

/// A request the stand-in heard: its method, path and body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub method: String,
    pub path: String,
    pub body: Vec<u8>,
}

/// A stand-in server, serving until it is dropped. Paths it wasn't given answer 404.
pub struct StandIn {
    port: u16,
    routes: Arc<Mutex<Vec<(String, Reply)>>>,
    heard: Arc<Mutex<Vec<Heard>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl StandIn {
    pub fn start() -> StandIn {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let routes: Arc<Mutex<Vec<(String, Reply)>>> = Arc::default();
        let heard: Arc<Mutex<Vec<Heard>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (r, h, s) = (routes.clone(), heard.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            for conn in listener.incoming() {
                if s.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut conn) = conn else { continue };
                let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
                let Some(asked) = read_request(&mut conn) else {
                    continue;
                };
                let reply = (r.lock().unwrap().iter())
                    .find(|(p, _)| *p == asked.path)
                    .map(|(_, reply)| reply.clone())
                    .unwrap_or(Reply::Status(404));
                h.lock().unwrap().push(asked);
                if reply == Reply::Silent {
                    while !s.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    break;
                }
                let _ = conn.write_all(&answer(&reply));
            }
        });
        StandIn {
            port,
            routes,
            heard,
            stop,
            thread: Some(thread),
        }
    }

    /// The address of `path` on it.
    pub fn address(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// Answers `reply` at `path` from now on.
    pub fn serve(&self, path: &str, reply: Reply) {
        let mut routes = self.routes.lock().unwrap();
        routes.retain(|(p, _)| p != path);
        routes.push((path.into(), reply));
    }

    /// The requests it was sent, in order.
    pub fn heard(&self) -> Vec<Heard> {
        self.heard.lock().unwrap().clone()
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the thread waiting for a connection.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A request, read by its length once its head is.
fn read_request(conn: &mut TcpStream) -> Option<Heard> {
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        let n = conn.read(&mut buf).ok().filter(|&n| n > 0)?;
        got.extend_from_slice(&buf[..n]);
    };
    let head = String::from_utf8_lossy(&got[..head_end]).into_owned();
    let mut first = head.lines().next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let length = (head.lines())
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            let length = k.eq_ignore_ascii_case("content-length");
            length.then(|| v.trim().parse::<usize>().ok())?
        })
        .unwrap_or(0);
    while got.len() < head_end + length {
        let n = conn.read(&mut buf).ok().filter(|&n| n > 0)?;
        got.extend_from_slice(&buf[..n]);
    }
    let body = got[head_end..head_end + length].to_vec();
    Some(Heard { method, path, body })
}

fn answer(reply: &Reply) -> Vec<u8> {
    let page = |code: u16, words: &str, extra: &str| {
        let body = format!("<html>{code} {words}</html>");
        format!(
            "HTTP/1.1 {code} {words}\r\n{extra}Content-Type: text/html\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    };
    match reply {
        Reply::Body(b) => {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                b.len()
            );
            [head.as_bytes(), b].concat()
        }
        Reply::Status(404) => page(404, "Not Found", ""),
        Reply::Status(code) => page(*code, "Refused", ""),
        Reply::Redirect(to) => page(302, "Found", &format!("Location: {to}\r\n")),
        Reply::TooLong(n) => {
            let head = "HTTP/1.1 200 OK\r\nConnection: close\r\n";
            let head = format!("{head}Content-Length: {n}\r\n\r\n");
            [head.into_bytes(), vec![0x30; *n]].concat()
        }
        Reply::Silent => Vec::new(),
    }
}
