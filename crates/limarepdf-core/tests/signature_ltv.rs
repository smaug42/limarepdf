//! Adding long-term validation (#252): the certificates of each trusted chain and the answers
//! saying whether each was withdrawn, from the document and the servers the certificates
//! name, written into the document's validation information with a `/VRI` entry for each
//! signature; then a document timestamp and its authority's own answers. The authorities,
//! their answers and their servers are stand-ins (`revocation_seam`, `timestamp_seam`), as in
//! `signature_revocation.rs`, whose chains these are; answers are made now, as a real
//! server's are when asked.

use crate::common::saved::Saved;
use crate::common::{seeds, tool};
use crate::sigkit::*;
use crate::signature_revocation::{
    about, alice, chain_of, heard, id_of, pairs, said, signed, stamped, trusted, with_validation,
    Chain,
};
use crate::signing::protect;
use limarepdf_core::revocation_seam::{self as seam, from_now, Ca, Issue, Reply, Role, StandIn};
use limarepdf_core::timestamp_seam::{Answer, StandIn as TsaStandIn};
use limarepdf_core::{
    add_validation_unless, sign_document, verify_signatures, Cipher, NothingToAdd, OfflineCheck,
    Pdf, Restrictions, SigKind, SigStatus, SignPlace, SignRequest, TimestampFailed,
    TimestampServer, TrustList, Validated, ValidationAdded, ValidationRequest,
};
use lopdf::{dictionary, Dictionary, Document, Object};
use sha1::Digest;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);

/// Alice's chain, its certificates naming servers on `server`: her OCSP server, and the
/// root's list for the intermediate.
fn served_chain(server: &StandIn) -> Chain {
    let inter = Issue {
        crl: Some(server.address("/root.crl")),
        ..Issue::default()
    };
    let leaf = Issue {
        ocsp: Some(server.address("/ocsp")),
        ..alice()
    };
    chain_of(inter, leaf)
}

/// `o`, made now.
fn fresh(o: seam::Ocsp) -> seam::Ocsp {
    seam::Ocsp {
        produced: from_now(0),
        this_update: from_now(-1),
        next_update: Some(from_now(24 * 7)),
        ..o
    }
}

fn fresh_list() -> seam::Crl {
    seam::Crl {
        this_update: from_now(-1),
        next_update: Some(from_now(24 * 30)),
        ..seam::Crl::default()
    }
}

/// `server` answering for `ch`: Alice's certificate good, the root's list withdrawing
/// nothing.
fn answering(server: &StandIn, ch: &Chain) {
    let good = fresh(about(&ch.leaf, &ch.inter, seam::Says::Good));
    server.serve("/ocsp", Reply::Body(ch.inter.ocsp(&good)));
    server.serve("/root.crl", Reply::Body(ch.root.crl(&fresh_list())));
}

/// A timestamp authority the intermediate issued, its OCSP server `/tsa-ocsp` on `server`
/// saying it is good, and a stand-in timestamp server signing with it (carrying the
/// intermediate's certificate); with its address.
fn timestamps(server: &StandIn, ch: &Chain) -> (Ca, TsaStandIn, TimestampServer) {
    let ca = ch.inter.issue(&Issue {
        name: "Stand-in Timestamps".into(),
        serial: 9,
        role: Role::Timestamps,
        ocsp: Some(server.address("/tsa-ocsp")),
        ..Issue::default()
    });
    let good = fresh(about(&ca, &ch.inter, seam::Says::Good));
    server.serve("/tsa-ocsp", Reply::Body(ch.inter.ocsp(&good)));
    let stand_in = TsaStandIn::start_as(vec![Answer::Grant], ca.id(&[&ch.inter]));
    let at = TimestampServer::parse(&stand_in.address()).unwrap();
    (ca, stand_in, at)
}

fn request<'a>(
    list: &'a TrustList,
    timestamp: Option<&'a TimestampServer>,
) -> ValidationRequest<'a> {
    ValidationRequest {
        password: None,
        trust: list,
        timestamp,
    }
}

/// `pdf` with long-term validation added as `req` says; it and the result kept as seeds for
/// the `add_validation` fuzz target, a first byte picking the password
/// (fuzz/fuzz_targets/add_validation.rs).
fn add(pdf: &[u8], req: &ValidationRequest) -> Validated {
    let v = seam::add_validation_within(pdf, req, LIMIT).unwrap();
    let pick = match req.password {
        None => 0,
        Some("open") => 1,
        Some(_) => 2,
    };
    for bytes in [pdf, &v.bytes] {
        seeds::seed("add_validation", &[&[pick][..], bytes].concat());
    }
    v
}

fn added(certs: usize, ocsps: usize, crls: usize) -> ValidationAdded {
    ValidationAdded { certs, ocsps, crls }
}

fn offline(field: &str, signer: &str, kind: SigKind) -> OfflineCheck {
    OfflineCheck {
        field: field.into(),
        signer: signer.into(),
        kind,
        not_offline: None,
    }
}

fn revisions(bytes: &[u8]) -> usize {
    bytes.windows(5).filter(|w| w == b"%%EOF").count()
}

/// The document's validation information.
fn dss(doc: &Document) -> Dictionary {
    let catalog = doc.catalog().unwrap();
    let dss = doc.dereference(catalog.get(b"DSS").unwrap()).unwrap().1;
    dss.as_dict().unwrap().clone()
}

/// The data of each stream the validation information's list `key` holds.
fn listed(doc: &Document, dss: &Dictionary, key: &[u8]) -> Vec<Vec<u8>> {
    let Ok(Object::Array(items)) = dss.get(key) else {
        return Vec::new();
    };
    (items.iter())
        .map(|o| {
            let s = doc.get_object(o.as_reference().unwrap()).unwrap();
            let s = s.as_stream().unwrap();
            s.decompressed_content().unwrap_or(s.content.clone())
        })
        .collect()
}

/// The signature dictionary of the field named `name`.
fn sig_of(doc: &Document, name: &str) -> Dictionary {
    let field = (doc.objects.values().filter_map(|o| o.as_dict().ok()))
        .find(|d| (d.get(b"T").and_then(Object::as_str)).is_ok_and(|t| t == name.as_bytes()));
    let id = field.unwrap().get(b"V").unwrap().as_reference().unwrap();
    doc.get_dictionary(id).unwrap().clone()
}

/// The `/VRI` entry of the signature in field `name`, found by its key worked out here: the
/// SHA-1 digest of the signature's `/Contents` as lopdf reads it, in capital hexadecimal.
fn vri_entry(doc: &Document, dss: &Dictionary, name: &str) -> Dictionary {
    let sig = sig_of(doc, name);
    let contents = sig.get(b"Contents").unwrap().as_str().unwrap();
    let digest = sha1::Sha1::digest(contents);
    let key: String = digest.iter().map(|b| format!("{b:02X}")).collect();
    let vri = dss.get(b"VRI").unwrap().as_dict().unwrap();
    let entry = vri
        .get(key.as_bytes())
        .unwrap_or_else(|_| panic!("{key} in {vri:?}"));
    entry.as_dict().unwrap().clone()
}

/// The signatures `v` says don't check offline.
fn not_offline(v: &Validated) -> Vec<&OfflineCheck> {
    let not = v.signatures.iter().filter(|s| s.not_offline.is_some());
    not.collect()
}

/// How many certificates, OCSP answers and lists a `/VRI` entry lists.
fn counts(entry: &Dictionary) -> (usize, usize, usize) {
    let n = |k: &[u8]| entry.get(k).map_or(0, |a| a.as_array().unwrap().len());
    (n(b"Cert"), n(b"OCSP"), n(b"CRL"))
}

/// Alice's chain answered by its servers: her certificate, the intermediate's, the root's and
/// the timestamp authority's (trusted itself) go in, with her OCSP answer and the root's
/// list, listed again in a `/VRI` entry keyed as PAdES keys it; each server asked once, the
/// result checks offline: the earlier bytes kept, her signature valid with nothing changed it
/// doesn't allow, and whether her certificates were withdrawn answered from the document.
#[test]
fn validation_is_added_and_checks_offline() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let pdf = signed(&ch, stamped());
    let list = trusted(&ch);
    let v = add(&pdf, &request(&list, None));
    assert!(v.bytes.starts_with(&pdf));
    assert_eq!(revisions(&v.bytes), revisions(&pdf) + 1);
    assert_eq!(v.timestamp, None);
    assert_eq!(v.added, added(4, 1, 1));
    let alice = offline("Signature1", "Alice", SigKind::Approval);
    assert_eq!(v.signatures, [alice]);
    let asked = pairs(&[("POST", "/ocsp"), ("GET", "/root.crl")]);
    assert_eq!(heard(&server), asked);

    let r = verify_signatures(&v.bytes, None, &list).unwrap();
    let s = &r.signatures[0];
    assert_eq!(s.status, SigStatus::Valid);
    assert!(s.changes_allowed(), "{:?}", s.changes);
    let answered = [
        "Alice: good, OCSP by Stand-in Intermediate",
        "Stand-in Intermediate: good, CRL by Stand-in Root",
    ];
    assert_eq!(said(&s.revocation), answered);

    let saved = Saved::new(v.bytes.clone());
    assert_eq!(saved.unreachable(), []);
    let d = dss(&saved.doc);
    let certs = listed(&saved.doc, &d, b"Certs");
    assert_eq!(certs.len(), 4);
    for c in [
        ch.leaf.cert(),
        ch.inter.cert(),
        ch.root.cert(),
        cert_der("tsa"),
    ] {
        assert!(certs.contains(&c));
    }
    assert_eq!(listed(&saved.doc, &d, b"OCSPs").len(), 1);
    assert_eq!(listed(&saved.doc, &d, b"CRLs").len(), 1);
    assert_eq!(d.get(b"VRI").unwrap().as_dict().unwrap().len(), 1);
    assert_eq!(counts(&vri_entry(&saved.doc, &d, "Signature1")), (4, 1, 1));
}

/// With a timestamp server set, a document timestamp follows in the same revision, and its
/// authority's own answers in one more: its certificate and its OCSP answer, with a `/VRI`
/// entry of its own listing its chain. Both check offline, every change allowed.
#[test]
fn a_document_timestamp_and_its_answers_follow() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let (_, stand_in, ts) = timestamps(&server, &ch);
    let pdf = signed(&ch, stamped());
    let list = trusted(&ch);
    let v = add(&pdf, &request(&list, Some(&ts)));
    assert_eq!(stand_in.requests().len(), 1);
    assert!(v.bytes.starts_with(&pdf));
    assert_eq!(revisions(&v.bytes), revisions(&pdf) + 2);
    assert_eq!(v.timestamp.as_deref(), Some("Timestamp1"));
    assert_eq!(v.added, added(5, 2, 1));
    let both = [
        offline("Signature1", "Alice", SigKind::Approval),
        offline(
            "Timestamp1",
            "Stand-in Timestamps",
            SigKind::DocumentTimestamp,
        ),
    ];
    assert_eq!(v.signatures, both);
    let asked = [
        ("POST", "/ocsp"),
        ("GET", "/root.crl"),
        ("POST", "/tsa-ocsp"),
    ];
    assert_eq!(heard(&server), pairs(&asked));

    let r = verify_signatures(&v.bytes, None, &list).unwrap();
    let (s, d) = (&r.signatures[0], &r.signatures[1]);
    assert!(s.changes_allowed(), "{:?}", s.changes);
    assert_eq!(d.kind, SigKind::DocumentTimestamp);
    assert_eq!(d.status, SigStatus::Valid);
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert!(d.changes_allowed(), "{:?}", d.changes);
    let answered = [
        "Stand-in Timestamps: good, OCSP by Stand-in Intermediate",
        "Stand-in Intermediate: good, CRL by Stand-in Root",
    ];
    assert_eq!(said(&d.revocation), answered);

    let saved = Saved::new(v.bytes.clone());
    assert_eq!(saved.unreachable(), []);
    let d = dss(&saved.doc);
    assert_eq!(listed(&saved.doc, &d, b"Certs").len(), 5);
    assert_eq!(listed(&saved.doc, &d, b"OCSPs").len(), 2);
    assert_eq!(counts(&vri_entry(&saved.doc, &d, "Signature1")), (4, 1, 1));
    assert_eq!(counts(&vri_entry(&saved.doc, &d, "Timestamp1")), (3, 1, 1));
    // Its field shows nothing: Acrobat's document timestamps are invisible too.
    let field = (saved.doc.objects.values().filter_map(|o| o.as_dict().ok()))
        .find(|f| f.get(b"T").and_then(Object::as_str).ok() == Some(b"Timestamp1"))
        .unwrap();
    let zero = vec![Object::Integer(0); 4];
    assert_eq!(field.get(b"Rect").unwrap().as_array().unwrap(), &zero);
}

/// Added again with a timestamp server when nothing else is missing, a new document
/// timestamp goes in all the same, in one revision, and nothing is asked of the certificates'
/// servers: that keeps a document checkable after the last timestamp's authority's
/// certificate expires. Everything checks offline still.
#[test]
fn adding_again_adds_a_new_document_timestamp() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let (_, stand_in, ts) = timestamps(&server, &ch);
    let pdf = signed(&ch, stamped());
    let list = trusted(&ch);
    let first = add(&pdf, &request(&list, Some(&ts)));
    let asked = heard(&server).len();
    let v = add(&first.bytes, &request(&list, Some(&ts)));
    assert_eq!(stand_in.requests().len(), 2);
    assert_eq!(heard(&server).len(), asked);
    assert!(v.bytes.starts_with(&first.bytes));
    assert_eq!(revisions(&v.bytes), revisions(&first.bytes) + 1);
    assert_eq!(v.timestamp.as_deref(), Some("Timestamp2"));
    assert_eq!(v.added, added(0, 0, 0));
    let stamp = |field| offline(field, "Stand-in Timestamps", SigKind::DocumentTimestamp);
    let all = [
        offline("Signature1", "Alice", SigKind::Approval),
        stamp("Timestamp1"),
        stamp("Timestamp2"),
    ];
    assert_eq!(v.signatures, all);
    let r = verify_signatures(&v.bytes, None, &list).unwrap();
    assert!((r.signatures.iter()).all(|s| s.changes_allowed()), "{r:?}");
}

/// What can't be had is said, signature by signature, and what could be had goes in; an
/// answer about other certificates doesn't. Added again once the server answers, the answer
/// alone goes in, to what the document holds, its `/VRI` entry too.
#[test]
fn what_cant_be_had_is_said_and_can_be_added_later() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let other = Ca::root("Somebody Else");
    let bob = other.issue(&Issue {
        name: "Bob".into(),
        ..Issue::default()
    });
    let about_bob = fresh(about(&bob, &other, seam::Says::Good));
    server.serve("/ocsp", Reply::Body(other.ocsp(&about_bob)));
    let pdf = signed(&ch, stamped());
    let list = trusted(&ch);
    let first = add(&pdf, &request(&list, None));
    assert_eq!(first.added, added(4, 0, 1));
    assert_eq!(
        first.signatures[0].not_offline.as_deref(),
        Some(
            "whether the certificate of \"Alice\" was withdrawn isn't known: the OCSP server \
             127.0.0.1 answered about other certificates"
        )
    );
    let saved = Saved::new(first.bytes.clone());
    let d = dss(&saved.doc);
    assert_eq!(listed(&saved.doc, &d, b"OCSPs").len(), 0);
    assert_eq!(counts(&vri_entry(&saved.doc, &d, "Signature1")), (4, 0, 1));

    let good = fresh(about(&ch.leaf, &ch.inter, seam::Says::Good));
    server.serve("/ocsp", Reply::Body(ch.inter.ocsp(&good)));
    let again = add(&first.bytes, &request(&list, None));
    assert_eq!(again.added, added(0, 1, 0));
    let alice = offline("Signature1", "Alice", SigKind::Approval);
    assert_eq!(again.signatures, [alice]);
    // The list the document holds answers for the intermediate.
    let asked = [("POST", "/ocsp"), ("GET", "/root.crl"), ("POST", "/ocsp")];
    assert_eq!(heard(&server), pairs(&asked));
    let saved = Saved::new(again.bytes.clone());
    let d = dss(&saved.doc);
    assert_eq!(listed(&saved.doc, &d, b"Certs").len(), 4);
    assert_eq!(listed(&saved.doc, &d, b"CRLs").len(), 1);
    assert_eq!(d.get(b"VRI").unwrap().as_dict().unwrap().len(), 1);
    assert_eq!(counts(&vri_entry(&saved.doc, &d, "Signature1")), (4, 1, 1));
}

/// With no timestamp server set and nothing to add, nothing is written, and each signature
/// says why: every one checks offline already, or none can be helped. A document with no
/// signatures has none to add for; with a server set, the document timestamp still goes in.
#[test]
fn nothing_to_add_says_why() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let list = trusted(&ch);
    let pdf = signed(&ch, stamped());
    let done = add(&pdf, &request(&list, None)).bytes;
    let nothing = |pdf: &[u8], list: &TrustList| {
        let e = seam::add_validation_within(pdf, &request(list, None), LIMIT).unwrap_err();
        let n = e
            .downcast_ref::<NothingToAdd>()
            .expect("a NothingToAdd")
            .clone();
        (n.signatures, e.to_string())
    };
    let (signatures, text) = nothing(&done, &list);
    let alice = offline("Signature1", "Alice", SigKind::Approval);
    assert_eq!(signatures, [alice]);
    assert_eq!(
        text,
        "every signature checks offline already from what the document holds, so there's \
         nothing to add"
    );
    assert_eq!(heard(&server).len(), 2);

    // Trusting nobody, no chain is trusted.
    let (signatures, text) = nothing(&pdf, &TrustList::default());
    let why = signatures[0].not_offline.clone().expect("why not");
    let whose = "the signature by \"Alice\" in \"Signature1\"";
    assert_eq!(text, format!("there's nothing to add ({whose}: {why})"));

    let e = seam::add_validation_within(&base_pdf(), &request(&list, None), LIMIT);
    assert_eq!(
        e.unwrap_err().to_string(),
        "the document has no digital signatures, so there's no validation information to add"
    );

    // With a server: the timestamp's certificate and its answer.
    let (_, _stand_in, ts) = timestamps(&server, &ch);
    let v = add(&done, &request(&list, Some(&ts)));
    assert_eq!(v.added, added(1, 1, 0));
    assert_eq!(v.signatures.len(), 2);
    let not = not_offline(&v);
    assert!(not.is_empty(), "{not:?}");
}

/// When a timestamp server is set and gives no timestamp, nothing is added: the error, a
/// [`TimestampFailed`], says why.
#[test]
fn without_the_timestamp_nothing_is_added() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let refusing = TsaStandIn::start(vec![Answer::Refuse]);
    let ts = TimestampServer::parse(&refusing.address()).unwrap();
    let list = trusted(&ch);
    let pdf = signed(&ch, stamped());
    let e = seam::add_validation_within(&pdf, &request(&list, Some(&ts)), LIMIT).unwrap_err();
    let failed = e
        .downcast_ref::<TimestampFailed>()
        .expect("a TimestampFailed");
    assert_eq!(failed.then, "no long-term validation was added");
    assert_eq!(
        e.to_string(),
        "no timestamp could be had, so no long-term validation was added: the timestamp \
         server 127.0.0.1 refused to give a timestamp: request not accepted; it doesn't take \
         the digest used"
    );
}

/// Stopped by the user (the window's Cancel), adding asks no server more, nor the timestamp
/// server once stopped before it, and adds nothing.
#[test]
fn stopped_it_asks_nothing_more_and_adds_nothing() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let (_ca, tsa, ts) = timestamps(&server, &ch);
    let list = trusted(&ch);
    let pdf = signed(&ch, stamped());
    let req = request(&list, Some(&ts));
    let stopped = "stopped as asked, so no long-term validation was added";
    // Stopped at once: nothing asked.
    let e = add_validation_unless(&pdf, &req, &|| true).unwrap_err();
    assert_eq!(e.to_string(), stopped);
    assert!(heard(&server).is_empty() && tsa.requests().is_empty());
    // Stopped once a server has answered: none more, and no timestamp asked for.
    let once = || !server.heard().is_empty();
    let e = add_validation_unless(&pdf, &req, &once).unwrap_err();
    assert_eq!(e.to_string(), stopped);
    assert_eq!(heard(&server).len(), 1);
    assert!(tsa.requests().is_empty());
}

/// What the document's validation information holds is kept and used: an answer it lists
/// isn't asked for or added again, and an entry of its `/VRI` for another signature stays.
#[test]
fn what_the_document_holds_is_kept() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let list = trusted(&ch);
    let held = ch.root.crl(&fresh_list());
    let lists = std::slice::from_ref(&held);
    let pdf = with_validation(&signed(&ch, stamped()), &[], lists, &[], false);
    let v = add(&pdf, &request(&list, None));
    assert_eq!(v.added, added(4, 1, 0));
    assert_eq!(heard(&server), pairs(&[("POST", "/ocsp")]));
    let saved = Saved::new(v.bytes.clone());
    let d = dss(&saved.doc);
    assert_eq!(listed(&saved.doc, &d, b"CRLs"), [held]);
    assert_eq!(counts(&vri_entry(&saved.doc, &d, "Signature1")), (4, 1, 1));

    let pdf = with_validation(&signed(&ch, stamped()), &[], &[], &[cert_der("tsa")], true);
    let v = add(&pdf, &request(&list, None));
    let saved = Saved::new(v.bytes.clone());
    let d = dss(&saved.doc);
    let vri = d.get(b"VRI").unwrap().as_dict().unwrap();
    assert_eq!(vri.len(), 2);
    let other = vri
        .get(b"0123456789ABCDEF0123456789ABCDEF01234567")
        .unwrap();
    assert_eq!(counts(other.as_dict().unwrap()), (1, 0, 0));
    assert_eq!(counts(&vri_entry(&saved.doc, &d, "Signature1")), (4, 1, 1));
}

fn doc_mdp(p: i64) -> Object {
    vec![Object::from(dictionary! {
        "Type" => "SigRef", "TransformMethod" => "DocMDP",
        "TransformParams" => dictionary! { "Type" => "TransformParams", "V" => "1.2", "P" => p },
    })]
    .into()
}

/// A certification allowing no changes allows validation information and a document
/// timestamp after it (ISO 32000-2, 12.8.2.2.2): both go in, and it reports nothing it
/// doesn't allow.
#[test]
fn a_certification_allowing_no_changes_allows_them() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let (_, _stand_in, ts) = timestamps(&server, &ch);
    let f = Field {
        reference: Some(doc_mdp(1)),
        perms: true,
        ..Field::default()
    };
    let o = Cms {
        extra_certs: vec![ch.inter.cert()],
        ..stamped()
    };
    let pdf = sign(&base_pdf(), &id_of(&ch.leaf), &f, &o);
    let list = trusted(&ch);
    let v = add(&pdf, &request(&list, Some(&ts)));
    let not = not_offline(&v);
    assert!(not.is_empty(), "{not:?}");
    let r = verify_signatures(&v.bytes, None, &list).unwrap();
    assert!(matches!(r.signatures[0].kind, SigKind::Certification(_)));
    for s in &r.signatures {
        assert!(s.changes_allowed(), "{:?}", s.changes);
    }
}

/// A password-protected document keeps its protection: what is added is encrypted as the
/// file is, and with the password it checks offline.
#[test]
fn a_protected_document_keeps_its_protection() {
    let server = StandIn::start();
    let ch = served_chain(&server);
    answering(&server, &ch);
    let (_, _stand_in, ts) = timestamps(&server, &ch);
    let alice = ch.leaf.id(&[&ch.inter]);
    let r = SignRequest {
        id: &alice,
        place: SignPlace::NewBox {
            page: 0,
            rect: [20.0, 10.0, 220.0, 60.0],
        },
        reason: None,
        location: None,
        certify: None,
        lock_document: false,
        art: None,
        accept_disallowed: false,
        password: Some("open"),
        timestamp: None,
    };
    let doc = protect(&base_pdf(), Cipher::Aes256, "open", Restrictions::default());
    let pdf = sign_document(&doc, None, &r).unwrap().bytes;
    let list = trusted(&ch);
    let req = ValidationRequest {
        password: Some("open"),
        ..request(&list, Some(&ts))
    };
    let v = add(&pdf, &req);
    let not = not_offline(&v);
    assert!(not.is_empty(), "{not:?}");
    assert!(Pdf::from_bytes(&v.bytes, None).is_err());
    let r = verify_signatures(&v.bytes, Some("open"), &list).unwrap();
    for s in &r.signatures {
        assert_eq!(s.status, SigStatus::Valid);
        assert!(s.changes_allowed(), "{:?}", s.changes);
    }

    let saved = Saved::protected(v.bytes.clone(), Some("open"));
    let d = dss(&saved.doc);
    let certs = listed(&saved.doc, &d, b"Certs");
    for c in [ch.leaf.cert(), ch.inter.cert(), ch.root.cert()] {
        assert!(certs.contains(&c));
    }
    let signature = &v.signatures[0].field;
    assert_eq!(counts(&vri_entry(&saved.doc, &d, signature)), (3, 1, 1));
    assert_eq!(counts(&vri_entry(&saved.doc, &d, "Timestamp1")), (3, 1, 1));
}

/// The length of the DER element at the start of `b`.
fn der_len(b: &[u8]) -> usize {
    let n = b[1];
    if n < 0x80 {
        return 2 + usize::from(n);
    }
    let k = usize::from(n & 0x7f);
    let len = (b[2..2 + k].iter()).fold(0, |a, &x| (a << 8) | usize::from(x));
    2 + k + len
}

/// OpenSSL, Poppler, qpdf and pyHanko on a document with long-term validation added, its
/// stand-in servers gone: `openssl ts -verify` checks the document timestamp, `openssl verify`
/// the chains from the certificates the validation information holds, `openssl ocsp` and
/// `openssl verify -crl_check` its answers; pdfsig finds the signature valid (it checks no
/// document timestamp), `qpdf --check` the file sound, and pyHanko's AdES check passes it
/// from what it holds alone, failing the signed file without it: `cargo test -p
/// limarepdf-core --test all -- --ignored signature_ltv::`.
#[test]
#[ignore]
fn cross_check_with_openssl_pdfsig_qpdf_and_pyhanko() {
    let dir = tool::Scratch::new("ltv-cross-check");
    // Signed without a timestamp of its own: the document timestamp's time is checked.
    let (ch, authority, pdf, bytes) = {
        let server = StandIn::start();
        let ch = served_chain(&server);
        answering(&server, &ch);
        let (authority, _stand_in, ts) = timestamps(&server, &ch);
        let pdf = signed(&ch, Cms::default());
        let v = add(&pdf, &request(&trusted(&ch), Some(&ts)));
        (ch, authority, pdf, v.bytes)
    };
    let write = |name: &str, label: &str, der: &[u8]| {
        let p = dir.join(name);
        let pem = der::pem::encode_string(label, der::pem::LineEnding::LF, der).unwrap();
        std::fs::write(&p, pem).unwrap();
        p
    };
    let root = write("root.pem", "CERTIFICATE", &ch.root.cert());
    let inter = write("inter.pem", "CERTIFICATE", &ch.inter.cert());
    let signers = [
        write("leaf.pem", "CERTIFICATE", &ch.leaf.cert()),
        write("tsa.pem", "CERTIFICATE", &authority.cert()),
    ];
    let path = dir.join("ltv.pdf");
    std::fs::write(&path, &bytes).unwrap();
    let run = |cmd: &mut Command| {
        let out = tool::output_within(cmd, Duration::from_secs(300)).expect("installed");
        let text = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).to_string();
        (out.status.success(), text)
    };

    // Poppler checks no document timestamp (`ETSI.RFC3161`), pyHanko's own neither: it reads
    // the signature, and leaves the timestamp to OpenSSL and pyHanko below.
    let (_, text) = run(Command::new("pdfsig").arg(&path));
    let valid = text
        .matches("Signature Validation: Signature is Valid.")
        .count();
    assert_eq!(valid, 1, "{text}");
    let unchecked = "Signature Validation: Signature has not yet been verified.";
    assert_eq!(text.matches(unchecked).count(), 1, "{text}");
    let (ok, text) = run(Command::new("qpdf").arg("--check").arg(&path));
    assert!(
        ok && text.contains("No syntax or stream encoding errors"),
        "{text}"
    );

    let doc = Document::load_mem(&bytes).unwrap();
    let r = verify_signatures(&bytes, None, &trusted(&ch)).unwrap();
    let [a, b, c, d] = r.signatures[1].byte_range.unwrap();
    let value = [&bytes[a..a + b], &bytes[c..c + d]].concat();
    std::fs::write(dir.join("value.bin"), value).unwrap();
    let sig = sig_of(&doc, "Timestamp1");
    let token = sig.get(b"Contents").unwrap().as_str().unwrap();
    std::fs::write(dir.join("token.der"), &token[..der_len(token)]).unwrap();
    let (ok, text) = run(Command::new("openssl")
        .current_dir(dir.path())
        .args([
            "ts",
            "-verify",
            "-data",
            "value.bin",
            "-in",
            "token.der",
            "-token_in",
        ])
        .arg("-CAfile")
        .arg(&root)
        .arg("-untrusted")
        .arg(&inter));
    assert!(ok && text.contains("Verification: OK"), "{text}");

    let dss = dss(&doc);
    let certs = listed(&doc, &dss, b"Certs");
    let pems = certs
        .iter()
        .map(|c| der::pem::encode_string("CERTIFICATE", der::pem::LineEnding::LF, c).unwrap());
    let held = dir.join("held.pem");
    std::fs::write(&held, pems.collect::<String>()).unwrap();
    for signer in &signers {
        let (ok, text) = run(Command::new("openssl")
            .arg("verify")
            .arg("-CAfile")
            .arg(&root)
            .arg("-untrusted")
            .arg(&held)
            .arg(signer));
        assert!(ok, "{signer:?}: {text}");
    }
    let mut answered = Vec::new();
    for (n, answer) in listed(&doc, &dss, b"OCSPs").iter().enumerate() {
        let file = dir.join(format!("answer{n}.der"));
        std::fs::write(&file, answer).unwrap();
        for signer in &signers {
            let (_, text) = run(Command::new("openssl")
                .args(["ocsp", "-respin"])
                .arg(&file)
                .arg("-issuer")
                .arg(&inter)
                .arg("-cert")
                .arg(signer)
                .arg("-CAfile")
                .arg(&root)
                .arg("-verify_other")
                .arg(&inter));
            let name = signer.file_name().unwrap().to_string_lossy().to_string();
            if text.contains("Response verify OK") && text.contains(&format!("{name}: good")) {
                answered.push(name);
            }
        }
    }
    answered.sort();
    assert_eq!(answered, ["leaf.pem", "tsa.pem"]);
    let lists = listed(&doc, &dss, b"CRLs");
    assert_eq!(lists.len(), 1);
    let list = write("list.pem", "X509 CRL", &lists[0]);
    let (ok, text) = run(Command::new("openssl")
        .args(["verify", "-crl_check", "-CAfile"])
        .arg(&root)
        .arg("-CRLfile")
        .arg(&list)
        .arg(&inter));
    assert!(ok && text.contains("inter.pem: OK"), "{text}");

    // pyHanko asks a certificate's OCSP server rather than use the answers held when it may
    // fetch, as it does checking at the current time; a validation time given, it fetches
    // nothing. The signed file alone fails, so what passes is what was added.
    let now = chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string();
    let signed_only = dir.join("signed.pdf");
    std::fs::write(&signed_only, &pdf).unwrap();
    let pyhanko = |file: &Path| {
        run(Command::new("pyhanko")
            .args(["sign", "adesverify", "--executive-summary"])
            .args(["--validation-time", &now, "--trust-replace", "--trust"])
            .arg(&root)
            .arg(file))
    };
    let (ok, text) = pyhanko(&signed_only);
    assert!(!ok && text.contains(":INVALID"), "{text}");
    let (ok, text) = pyhanko(&path);
    assert!(ok && text.contains(":VALID"), "{text}");
}
