//! Whether signers' certificates were withdrawn (#252): the answers a document holds, in its
//! validation data or its signatures, checked at the time a trusted timestamp gives, and the
//! servers the certificates name asked when the user says so. The authorities, their answers
//! and their servers are stand-ins (`revocation_seam`); Alice's signatures are made on
//! 2026-06-01 at 12:00, with sigkit's timestamp authority's timestamp at 12:05 unless noted.

use crate::common::{seeds, tool};
use crate::sigkit::*;
use limarepdf_core::revocation_seam::{self as seam, at, Ca, Issue, Reply, Role, StandIn};
use limarepdf_core::{
    verify_signatures, AnswerKind, RevocationCheck, RevocationStatus as St, SigKind, SigStatus,
    SignatureReport, TimeSource, Trust, TrustList, TrustRole,
};
use lopdf::{dictionary, Object, Stream};
use std::time::Duration;

/// A root authority, an intermediate it issued, and Alice's certificate the intermediate
/// issued (also for `signature_ltv.rs`).
pub(crate) struct Chain {
    pub(crate) root: Ca,
    pub(crate) inter: Ca,
    pub(crate) leaf: Ca,
}

pub(crate) fn alice() -> Issue {
    Issue {
        name: "Alice".into(),
        serial: 1001,
        ..Issue::default()
    }
}

/// A root, an intermediate (as `inter` says) and Alice's certificate (as `leaf` says).
pub(crate) fn chain_of(inter: Issue, leaf: Issue) -> Chain {
    let root = Ca::root("Stand-in Root");
    let inter = root.issue(&Issue {
        name: "Stand-in Intermediate".into(),
        role: Role::Authority,
        ..inter
    });
    let leaf = inter.issue(&leaf);
    Chain { root, inter, leaf }
}

fn chain() -> Chain {
    chain_of(Issue::default(), alice())
}

/// sigkit's ID of a stand-in's key and certificate.
pub(crate) fn id_of(c: &Ca) -> Id {
    Id {
        key: key_from_pkcs8(&c.pkcs8()),
        cert: c.cert(),
    }
}

/// The stand-in root, and sigkit's timestamp authority.
pub(crate) fn trusted(ch: &Chain) -> TrustList {
    let mut l = TrustList::default();
    l.add(&ch.root.cert(), TrustRole::Authority, None).unwrap();
    l.add(&cert_der("tsa"), TrustRole::Signer, None).unwrap();
    l
}

/// With sigkit's timestamp at 12:05.
pub(crate) fn stamped() -> Cms {
    Cms {
        timestamp: Some(("20260601120500Z", false)),
        ..Cms::default()
    }
}

/// Alice's signature, carrying the intermediate's certificate, made as `o` says.
pub(crate) fn signed(ch: &Chain, o: Cms) -> Vec<u8> {
    let o = Cms {
        extra_certs: vec![ch.inter.cert()],
        ..o
    };
    sign(&base_pdf(), &id_of(&ch.leaf), &Field::default(), &o)
}

fn doc_timestamp_field() -> Field {
    Field {
        name: "Timestamp1",
        sub_filter: "ETSI.RFC3161",
        doc_timestamp: true,
        invisible: true,
        m: None,
        reason: None,
        ..Field::default()
    }
}

/// `pdf` with validation data added in a revision of its own: `/DSS` listing `ocsps`,
/// `crls` and `certs`, or, with `vri`, an entry of its `/VRI` listing them.
pub(crate) fn with_validation(
    pdf: &[u8],
    ocsps: &[Vec<u8>],
    crls: &[Vec<u8>],
    certs: &[Vec<u8>],
    vri: bool,
) -> Vec<u8> {
    append_update(pdf, |inc| {
        let prev = inc.get_prev_documents();
        let root_id = prev.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let mut catalog = prev.get_dictionary(root_id).unwrap().clone();
        let new = &mut inc.new_document;
        let mut refs = |items: &[Vec<u8>]| -> Object {
            let streams = items.iter().map(|b| {
                let s = Stream::new(lopdf::Dictionary::new(), b.clone());
                Object::from(new.add_object(s))
            });
            Object::Array(streams.collect())
        };
        let (o, c, k) = (refs(ocsps), refs(crls), refs(certs));
        let dss = if vri {
            // Keyed by the signature value's SHA-1 digest; every entry is read.
            let entry = dictionary! { "OCSP" => o, "CRL" => c, "Cert" => k };
            dictionary! { "VRI" => dictionary! { "0123456789ABCDEF0123456789ABCDEF01234567" => entry } }
        } else {
            dictionary! { "OCSPs" => o, "CRLs" => c, "Certs" => k }
        };
        catalog.set("DSS", dss);
        new.set_object(root_id, Object::Dictionary(catalog));
    })
}

fn report(pdf: &[u8], list: &TrustList) -> SignatureReport {
    let r = verify_signatures(pdf, None, list).unwrap();
    for s in &r.signatures {
        assert_eq!(s.status, SigStatus::Valid, "{s:#?}");
    }
    r
}

/// An OCSP answer saying `says` of `c`, issued by `issuer`, made at 12:00.
pub(crate) fn about(c: &Ca, issuer: &Ca, says: seam::Says) -> seam::Ocsp {
    seam::Ocsp {
        about: vec![(c.cert(), issuer.cert(), says)],
        ..seam::Ocsp::default()
    }
}

/// What a check said, a line for each certificate.
pub(crate) fn said(check: &Option<RevocationCheck>) -> Vec<String> {
    let Some(check) = check else {
        panic!("a trusted signer's certificates are checked")
    };
    let day = |t: chrono::DateTime<chrono::Utc>| t.format("%Y-%m-%d %H:%M").to_string();
    (check.certs.iter())
        .map(|r| {
            let n = r.cert.display_name();
            match &r.status {
                St::Good(a) => {
                    let kind = match a.kind {
                        AnswerKind::Ocsp => "OCSP",
                        AnswerKind::Crl => "CRL",
                    };
                    let online = if a.online { ", online" } else { "" };
                    format!("{n}: good, {kind} by {}{online}", a.by)
                }
                St::RevokedAfter(w) => format!("{n}: withdrawn after, on {}", day(w.on)),
                St::Revoked(w) => format!("{n}: withdrawn, on {}", day(w.on)),
                St::NotChecked(why) => format!("{n}: not checked: {why}"),
            }
        })
        .collect()
}

#[track_caller]
fn failed(t: &Option<Trust>, part: &str) {
    match t {
        Some(Trust::Failed(why)) => assert!(why.contains(part), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[track_caller]
fn authority(t: &Option<Trust>) {
    assert!(matches!(t, Some(Trust::Authority { .. })), "{t:?}");
}

/// Keeps `answer`, about `c` issued by `issuer`, as a seed for the `revocation` fuzz target,
/// as `revocation.rs`'s `fuzz_answer` reads it.
fn seed_answer(c: &Ca, issuer: &Ca, answer: &[u8]) {
    let len = |b: &[u8]| u16::try_from(b.len()).unwrap().to_be_bytes();
    let (c, i) = (c.cert(), issuer.cert());
    let seed = [&len(&c)[..], &c, &len(&i), &i, answer].concat();
    seeds::seed("revocation", &seed);
}

const NONE_FOUND: &str = "not checked: no answer for it was found";

/// Answers count wherever the document holds them: its validation data, an entry of it for
/// the signature, the signature's own revocation information, and Acrobat's attribute.
#[test]
fn answers_the_document_holds_count() {
    let ch = chain();
    let ocsp = ch.inter.ocsp(&about(&ch.leaf, &ch.inter, seam::Says::Good));
    let list = ch.root.crl(&seam::Crl::default());
    let choice = ctx(1, &[oid("1.3.6.1.5.5.7.16.2"), ocsp.clone()].concat());
    let archive = seq(&[&ctx(0, &seq(&[&list])), &ctx(1, &seq(&[&ocsp]))]);
    seed_answer(&ch.leaf, &ch.inter, &ocsp);
    seed_answer(&ch.inter, &ch.root, &list);
    seed_answer(&ch.leaf, &ch.inter, &choice);
    seed_answer(&ch.leaf, &ch.inter, &archive);
    let pdf = signed(&ch, stamped());
    let (answers, lists) = ([ocsp.clone()], [list.clone()]);
    let both = |vri| with_validation(&pdf, &answers, &lists, &[], vri);
    let in_cms = Cms {
        revocation_info: vec![list.clone(), choice.clone()],
        ..stamped()
    };
    let in_attribute = Cms {
        archive: Some(archive.clone()),
        ..stamped()
    };
    let places = [
        ("/DSS", both(false)),
        ("/VRI", both(true)),
        ("the CMS", signed(&ch, in_cms)),
        ("Acrobat's attribute", signed(&ch, in_attribute)),
    ];
    for (place, pdf) in places {
        let r = report(&pdf, &trusted(&ch));
        let s = &r.signatures[0];
        authority(&s.trust);
        assert_eq!(
            said(&s.revocation),
            [
                "Alice: good, OCSP by Stand-in Intermediate",
                "Stand-in Intermediate: good, CRL by Stand-in Root"
            ],
            "{place}"
        );
        let check = s.revocation.as_ref().unwrap();
        let when = (check.at, check.proven);
        assert_eq!(when, (at("2026-06-01 12:05"), true), "{place}");
        // The timestamp authority is trusted itself: its certificate needs no answer.
        let ts = s.timestamp.as_ref().unwrap();
        assert!(ts.trust.as_ref().unwrap().is_trusted());
        assert!(said(&ts.revocation).is_empty());
    }
}

/// Validation data's certificates complete a chain, its `/VRI` entries' too.
#[test]
fn validation_certificates_complete_the_chain() {
    let ch = chain();
    let bare = sign(&base_pdf(), &id_of(&ch.leaf), &Field::default(), &stamped());
    let r = report(&bare, &trusted(&ch));
    assert!(matches!(r.signatures[0].trust, Some(Trust::Unknown(_))));
    for vri in [false, true] {
        let pdf = with_validation(&bare, &[], &[], &[ch.inter.cert(), ch.inter.cert()], vri);
        let r = report(&pdf, &trusted(&ch));
        assert_eq!(r.validation_certs.len(), 1, "each once");
        authority(&r.signatures[0].trust);
    }
}

/// Withdrawn before the time a trusted timestamp gives, the signer isn't trusted; after it,
/// that is said and the signer is; with no trusted time, it isn't.
#[test]
fn withdrawn_before_or_after_the_trusted_time() {
    let ch = chain();
    let revoked_on = |on: &str| {
        ch.inter.crl(&seam::Crl {
            revoked: vec![(1001, at(on), Some(1))],
            ..seam::Crl::default()
        })
    };
    let root_list = ch.root.crl(&seam::Crl::default());
    let with = |o: Cms, on: &str| {
        let lists = [revoked_on(on), root_list.clone()];
        with_validation(&signed(&ch, o), &[], &lists, &[], false)
    };
    let r = report(&with(stamped(), "2026-05-30 00:00"), &trusted(&ch));
    let s = &r.signatures[0];
    failed(
        &s.trust,
        "the certificate of \"Alice\" was withdrawn by its issuer on 2026-05-30 00:00 UTC (its key \
         was compromised), before the time a trusted timestamp gives",
    );
    let lines = said(&s.revocation);
    assert_eq!(lines[0], "Alice: withdrawn, on 2026-05-30 00:00");
    let withdrawn = s.revocation.as_ref().unwrap().withdrawn().unwrap();
    assert_eq!(withdrawn.cert.display_name(), "Alice");

    let r = report(&with(stamped(), "2026-06-02 00:00"), &trusted(&ch));
    let s = &r.signatures[0];
    authority(&s.trust);
    assert_eq!(
        said(&s.revocation),
        [
            "Alice: withdrawn after, on 2026-06-02 00:00",
            "Stand-in Intermediate: good, CRL by Stand-in Root"
        ]
    );
    assert_eq!(s.revocation.as_ref().unwrap().withdrawn(), None);

    // Only the signer's clock says when; then the timestamp authority untrusted.
    let unstamped = with(Cms::default(), "2026-06-02 00:00");
    let mut only_root = TrustList::default();
    let root = ch.root.cert();
    only_root.add(&root, TrustRole::Authority, None).unwrap();
    for (pdf, list) in [
        (unstamped, trusted(&ch)),
        (with(stamped(), "2026-06-02 00:00"), only_root),
    ] {
        let r = report(&pdf, &list);
        let s = &r.signatures[0];
        let why = "and no trusted timestamp shows it was signed before that";
        failed(&s.trust, why);
        let check = s.revocation.as_ref().unwrap();
        assert!(!check.proven);
        let now = check.at;
        assert!(now > at("2026-12-01 00:00"), "checked now: {now}");
    }
}

/// With no answer, a certificate isn't checked, and trust stays as it was.
#[test]
fn without_answers_trust_stays() {
    let ch = chain();
    let r = report(&signed(&ch, stamped()), &trusted(&ch));
    let s = &r.signatures[0];
    authority(&s.trust);
    assert_eq!(
        said(&s.revocation),
        [
            format!("Alice: {NONE_FOUND}"),
            format!("Stand-in Intermediate: {NONE_FOUND}")
        ]
    );
    // Untrusted signers aren't checked; their certificates' answers don't make them trusted.
    let r = report(&signed(&ch, stamped()), &TrustList::default());
    assert!(r.signatures[0].revocation.is_none());
}

/// A trusted document timestamp shows that the signatures before it existed by its time.
#[test]
fn a_document_timestamp_vouches_for_the_signatures_before_it() {
    let ch = chain();
    let stamped = sign_with(&signed(&ch, Cms::default()), &doc_timestamp_field(), |r| {
        timestamp_token(&tsa(), r, "20260601130000Z", Hash::Sha256)
    });
    for (on, trusted_now) in [("2026-06-02 00:00", true), ("2026-06-01 12:30", false)] {
        let list = ch.inter.crl(&seam::Crl {
            revoked: vec![(1001, at(on), None)],
            ..seam::Crl::default()
        });
        let pdf = with_validation(&stamped, &[], &[list], &[], false);
        let r = report(&pdf, &trusted(&ch));
        let (s, d) = (&r.signatures[0], &r.signatures[1]);
        assert_eq!(d.kind, SigKind::DocumentTimestamp);
        assert!(d.trust.as_ref().unwrap().is_trusted());
        let check = s.revocation.as_ref().unwrap();
        let when = (check.at, check.proven);
        assert_eq!(when, (at("2026-06-01 13:00"), true), "{on}");
        assert_eq!(s.trust.as_ref().unwrap().is_trusted(), trusted_now, "{on}");
    }
}

/// A timestamp authority's own certificate is checked too, at a later trusted timestamp's
/// time or else now: withdrawn, its timestamp shows nothing, and the signature before it is
/// checked now.
#[test]
fn timestamp_authorities_are_checked_too() {
    let ch = chain();
    let authority_ca = ch.root.issue(&Issue {
        name: "Stand-in Timestamps".into(),
        serial: 9,
        role: Role::Timestamps,
        ..Issue::default()
    });
    let stamped = sign_with(&signed(&ch, Cms::default()), &doc_timestamp_field(), |r| {
        timestamp_token(&id_of(&authority_ca), r, "20260601130000Z", Hash::Sha256)
    });
    let now = chrono::Utc::now();
    let current = |revoked| {
        ch.root.crl(&seam::Crl {
            revoked,
            this_update: now - chrono::Duration::days(1),
            next_update: Some(now + chrono::Duration::days(30)),
            ..seam::Crl::default()
        })
    };
    let pdf = with_validation(&stamped, &[], &[current(vec![])], &[], false);
    let r = report(&pdf, &trusted(&ch));
    let (s, d) = (&r.signatures[0], &r.signatures[1]);
    authority(&d.trust);
    let lines = said(&d.revocation);
    assert_eq!(lines, ["Stand-in Timestamps: good, CRL by Stand-in Root"]);
    assert!(!d.revocation.as_ref().unwrap().proven);
    assert_eq!(s.revocation.as_ref().unwrap().at, at("2026-06-01 13:00"));

    let withdrawn = current(vec![(9, at("2026-06-15 00:00"), Some(1))]);
    let pdf = with_validation(&stamped, &[], &[withdrawn], &[], false);
    let r = report(&pdf, &trusted(&ch));
    let (s, d) = (&r.signatures[0], &r.signatures[1]);
    let why = "the certificate of \"Stand-in Timestamps\" was withdrawn";
    failed(&d.trust, why);
    assert_eq!(d.time.unwrap().source, TimeSource::UnconfirmedTimestamp);
    let check = s.revocation.as_ref().unwrap();
    assert!(!check.proven, "{check:?}");
    assert!(check.at > at("2026-12-01 00:00"), "{check:?}");
}

/// pyHanko's long-term sample, its root trusted: Alice's certificate answered by an OCSP
/// responder, the intermediate's and the timestamp authority's by the root's list, each
/// current at the time the timestamps give; the document timestamp's own authority checked
/// now, when that list has run out.
#[test]
fn the_pyhanko_sample_is_answered() {
    let file = data_dir().join("pyhanko/pades-lta-dss-indirect-arrs-test.pdf");
    let bytes = std::fs::read(file).unwrap();
    let first = report(&bytes, &TrustList::default());
    let root = (first.validation_certs.iter())
        .find(|c| c.display_name() == "Root CA")
        .expect("the root is in the validation data");
    let mut list = TrustList::default();
    list.add(&root.der, TrustRole::Authority, None).unwrap();
    let r = report(&bytes, &list);
    let (s, d) = (&r.signatures[0], &r.signatures[1]);
    authority(&s.trust);
    assert_eq!(
        said(&s.revocation),
        [
            "Alice: good, OCSP by OCSP responder",
            "Intermediate CA: good, CRL by Root CA"
        ]
    );
    let check = s.revocation.as_ref().unwrap();
    assert_eq!((check.at, check.proven), (at("2020-11-01 00:00"), true));
    let ts = s.timestamp.as_ref().unwrap();
    let lines = said(&ts.revocation);
    assert_eq!(lines, ["Time Stamping Authority: good, CRL by Root CA"]);
    authority(&d.trust);
    assert_eq!(
        said(&d.revocation),
        [
            "Time Stamping Authority: not checked: its answers have run out, and no trusted \
             timestamp shows it was signed while they were current"
        ]
    );
}

// ------------------------------------------------------------------ asked online

/// The trust list for `ch`, and what checking `pdf` gives with it.
fn checked(ch: &Chain, pdf: &[u8]) -> (TrustList, SignatureReport) {
    let list = trusted(ch);
    let r = report(pdf, &list);
    (list, r)
}

pub(crate) fn heard(s: &StandIn) -> Vec<(String, String)> {
    (s.heard().into_iter())
        .map(|h| (h.method, h.path))
        .collect()
}

pub(crate) fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
    p.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

/// Asked to, LimarePDF asks each certificate's OCSP server, else its list's; what they
/// answer is kept with the report, never written into the document, and is taken again by a
/// later check of it.
#[test]
fn asking_online_finds_what_the_document_lacks() {
    let server = StandIn::start();
    let inter = Issue {
        crl: Some(server.address("/root.crl")),
        ..Issue::default()
    };
    let leaf = Issue {
        ocsp: Some(server.address("/ocsp")),
        ..alice()
    };
    let ch = chain_of(inter, leaf);
    let good = ch.inter.ocsp(&about(&ch.leaf, &ch.inter, seam::Says::Good));
    server.serve("/ocsp", Reply::Body(good));
    server.serve("/root.crl", Reply::Body(ch.root.crl(&seam::Crl::default())));
    let pdf = signed(&ch, stamped());
    let (list, mut r) = checked(&ch, &pdf);
    let nothing = [
        format!("Alice: {NONE_FOUND}"),
        format!("Stand-in Intermediate: {NONE_FOUND}"),
    ];
    assert_eq!(said(&r.signatures[0].revocation), nothing);
    let online = seam::ask_within(&r, &list, Duration::from_secs(10));
    assert!(!online.is_empty());
    let asked = pairs(&[("POST", "/ocsp"), ("GET", "/root.crl")]);
    assert_eq!(heard(&server), asked);
    // The request names the certificate and nothing of the document.
    let first = server.heard().remove(0);
    assert!(first.body.len() < 100, "{:?}", first.body);
    r.add_online(online, &list);
    let answered = [
        "Alice: good, OCSP by Stand-in Intermediate, online",
        "Stand-in Intermediate: good, CRL by Stand-in Root, online",
    ];
    assert_eq!(said(&r.signatures[0].revocation), answered);
    let (_, mut again) = checked(&ch, &pdf);
    assert_eq!(said(&again.signatures[0].revocation), nothing);
    again.add_online(r.online_answers().clone(), &list);
    assert_eq!(said(&again.signatures[0].revocation), answered);
}

/// When the OCSP server gives nothing, the list is asked; what gives nothing says why.
#[test]
fn servers_that_give_nothing_say_why() {
    let server = StandIn::start();
    let other = Ca::root("Somebody Else");
    let bob = other.issue(&Issue {
        name: "Bob".into(),
        ..Issue::default()
    });
    server.serve("/broken", Reply::Status(500));
    let elsewhere = "http://elsewhere.example/ocsp";
    server.serve("/moved", Reply::Redirect(elsewhere.into()));
    let about_bob = other.ocsp(&about(&bob, &other, seam::Says::Good));
    server.serve("/other", Reply::Body(about_bob));
    let inter = Issue {
        ocsp: Some(server.address("/other")),
        ..Issue::default()
    };
    let leaf = Issue {
        ocsp: Some(server.address("/broken")),
        crl: Some(server.address("/inter.crl")),
        ..alice()
    };
    let ch = chain_of(inter, leaf);
    let inter_list = ch.inter.crl(&seam::Crl::default());
    server.serve("/inter.crl", Reply::Body(inter_list));
    let (list, mut r) = checked(&ch, &signed(&ch, stamped()));
    let online = seam::ask_within(&r, &list, Duration::from_secs(10));
    r.add_online(online, &list);
    assert_eq!(
        said(&r.signatures[0].revocation),
        [
            "Alice: good, CRL by Stand-in Intermediate, online",
            "Stand-in Intermediate: not checked: the OCSP server 127.0.0.1 answered about other \
             certificates"
        ]
    );
    assert_eq!(
        heard(&server),
        pairs(&[
            ("POST", "/broken"),
            ("GET", "/inter.crl"),
            ("POST", "/other")
        ])
    );

    // A redirect isn't followed, HTTPS isn't asked, and with no server there is none to ask.
    let leaf = Issue {
        ocsp: Some(server.address("/moved")),
        crl: Some("https://crl.example/inter.crl".into()),
        ..alice()
    };
    let ch = chain_of(Issue::default(), leaf);
    let (list, mut r) = checked(&ch, &signed(&ch, stamped()));
    let online = seam::ask_within(&r, &list, Duration::from_secs(10));
    r.add_online(online, &list);
    let lines = said(&r.signatures[0].revocation);
    assert_eq!(
        lines[0],
        "Alice: not checked: the OCSP server 127.0.0.1 sent LimarePDF to \
         http://elsewhere.example/ocsp, which isn't followed; its address \
         https://crl.example/inter.crl is an HTTPS one, and LimarePDF asks over plain HTTP only \
         (what these servers answer is signed)"
    );
    assert_eq!(
        lines[1],
        "Stand-in Intermediate: not checked: it names no server to ask"
    );
    authority(&r.signatures[0].trust);
}

/// A signer whose chain lacks an issuer's certificate has it fetched from where its
/// certificate says, and is then judged with it.
#[test]
fn missing_issuers_are_fetched() {
    let server = StandIn::start();
    let leaf = Issue {
        issuers: Some(server.address("/inter.cer")),
        ..alice()
    };
    let ch = chain_of(Issue::default(), leaf);
    server.serve("/inter.cer", Reply::Body(ch.inter.cert()));
    let pdf = sign(&base_pdf(), &id_of(&ch.leaf), &Field::default(), &stamped());
    let (list, mut r) = checked(&ch, &pdf);
    assert!(matches!(r.signatures[0].trust, Some(Trust::Unknown(_))));
    let online = seam::ask_within(&r, &list, Duration::from_secs(10));
    assert_eq!(heard(&server), pairs(&[("GET", "/inter.cer")]));
    r.add_online(online, &list);
    authority(&r.signatures[0].trust);
    assert_eq!(
        said(&r.signatures[0].revocation),
        [
            "Alice: not checked: it names no server to ask",
            "Stand-in Intermediate: not checked: it names no server to ask"
        ]
    );
}

/// An issuer's certificate that can't be fetched is recorded as asked for and why, once,
/// though each round of looking asks for it again: the check isn't one that asked nothing.
#[test]
fn a_failed_fetch_of_an_issuer_is_recorded() {
    let server = StandIn::start();
    let leaf = Issue {
        issuers: Some(server.address("/inter.cer")),
        ..alice()
    };
    let ch = chain_of(Issue::default(), leaf);
    let pdf = sign(&base_pdf(), &id_of(&ch.leaf), &Field::default(), &stamped());
    let (list, r) = checked(&ch, &pdf);
    let online = seam::ask_within(&r, &list, Duration::from_secs(10));
    assert_eq!(heard(&server), pairs(&[("GET", "/inter.cer")]));
    assert!(!online.is_empty());
    let failed: Vec<&str> = online.failures().collect();
    assert_eq!(failed.len(), 1, "{failed:?}");
    let from = failed[0].starts_with("the certificate server 127.0.0.1");
    assert!(from && failed[0].contains("404"), "{failed:?}");
}

// ------------------------------------------------------------------ cross-checked

/// LimarePDF's verdicts on OCSP answers and revocation lists about Alice's certificate
/// against OpenSSL's on the same ones, at 12:05: `openssl ocsp` reading each answer, and
/// `openssl verify -crl_check` checking her certificate with each list:
/// `cargo test -p limarepdf-core --test all -- --ignored signature_revocation::`.
#[test]
#[ignore]
fn cross_check_answers_with_openssl() {
    let dir = tool::Scratch::new("revocation-openssl");
    let write = |name: &str, label: &str, der: &[u8]| {
        let p = dir.join(name);
        let pem = der::pem::encode_string(label, der::pem::LineEnding::LF, der).unwrap();
        std::fs::write(&p, pem).unwrap();
        p
    };
    let point = "http://crl.example/inter.crl";
    let leaf = Issue {
        crl: Some(point.into()),
        ..alice()
    };
    let ch = chain_of(Issue::default(), leaf);
    let (root, inter, leaf) = (
        write("root.pem", "CERTIFICATE", &ch.root.cert()),
        write("inter.pem", "CERTIFICATE", &ch.inter.cert()),
        write("leaf.pem", "CERTIFICATE", &ch.leaf.cert()),
    );
    let limarepdf = |kind: AnswerKind, answer: &[u8]| -> &'static str {
        let one = vec![answer.to_vec()];
        let (ocsps, crls) = match kind {
            AnswerKind::Ocsp => (one, Vec::new()),
            AnswerKind::Crl => (Vec::new(), one),
        };
        let pdf = with_validation(&signed(&ch, stamped()), &ocsps, &crls, &[], false);
        let r = report(&pdf, &trusted(&ch));
        match &r.signatures[0].revocation.as_ref().unwrap().certs[0].status {
            St::Good(_) => "good",
            St::Revoked(_) | St::RevokedAfter(_) => "revoked",
            St::NotChecked(why) if why.contains("doesn't know it") => "unknown",
            St::NotChecked(_) => "not used",
        }
    };
    let run = |cmd: &mut std::process::Command| {
        let out = tool::output(cmd).expect("openssl installed");
        [out.stdout, out.stderr].concat()
    };

    let says = |s| about(&ch.leaf, &ch.inter, s);
    let authorised = ch.inter.issue(&Issue {
        name: "Stand-in Responder".into(),
        role: Role::Responder,
        no_check: true,
        ..Issue::default()
    });
    let not_allowed = ch.inter.issue(&Issue {
        name: "Stand-in Responder".into(),
        role: Role::NotAResponder,
        no_check: true,
        ..Issue::default()
    });
    let elsewhere = ch.root.issue(&Issue {
        name: "Stand-in Responder".into(),
        role: Role::Responder,
        no_check: true,
        ..Issue::default()
    });
    let carried = |by: &Ca| {
        by.ocsp(&seam::Ocsp {
            carry: vec![by.cert()],
            ..says(seam::Says::Good)
        })
    };
    // Left out, where LimarePDF is stricter by design: a responder whose own certificate
    // isn't checked (OpenSSL doesn't check it), and answers that have run out (OpenSSL warns
    // and still says what they say).
    // A good answer by the intermediate, changed.
    let good = |change: &dyn Fn(&mut seam::Ocsp)| {
        let mut o = says(seam::Says::Good);
        change(&mut o);
        ch.inter.ocsp(&o)
    };
    let revoked = seam::Says::Revoked(at("2026-05-30 00:00"), Some(1));
    let ocsp_cases = [
        ("good", good(&|_| {})),
        ("by key", good(&|o| o.by_key = true)),
        ("revoked", ch.inter.ocsp(&says(revoked))),
        ("unknown", ch.inter.ocsp(&says(seam::Says::Unknown))),
        ("authorised responder", carried(&authorised)),
        ("responder not allowed", carried(&not_allowed)),
        ("responder from elsewhere", carried(&elsewhere)),
        ("corrupt", good(&|o| o.corrupt = true)),
        ("try later", good(&|o| o.status = 3)),
    ];
    for (case, answer) in &ocsp_cases {
        let file = dir.join("answer.der");
        std::fs::write(&file, answer).unwrap();
        let out = run(std::process::Command::new("openssl")
            .args(["ocsp", "-respin"])
            .arg(&file)
            .arg("-issuer")
            .arg(&inter)
            .arg("-cert")
            .arg(&leaf)
            .arg("-CAfile")
            .arg(&root)
            .arg("-verify_other")
            .arg(&inter));
        let text = String::from_utf8_lossy(&out);
        // The status follows the certificate's file name, after any warning about times.
        let status = ["good", "revoked", "unknown"].into_iter().find(|w| {
            let after_name = format!("leaf.pem: {w}");
            (text.lines()).any(|l| l.trim() == *w || l.trim_end().ends_with(&after_name))
        });
        let openssl = match status {
            _ if !text.contains("Response verify OK") => "not used",
            Some(w) => w,
            None => panic!("{case}: {text}"),
        };
        let ours = limarepdf(AnswerKind::Ocsp, answer);
        assert_eq!(ours, openssl, "{case}: {text}");
    }

    // The intermediate's list, changed.
    let list = |change: &dyn Fn(&mut seam::Crl)| {
        let mut l = seam::Crl::default();
        change(&mut l);
        ch.inter.crl(&l)
    };
    let others = vec![(5, at("2026-01-01 00:00"), None)];
    let withdrawn = vec![(1001, at("2026-05-30 00:00"), Some(1))];
    let another = "http://crl.example/other.crl";
    let crl_cases = [
        ("empty", list(&|_| {})),
        ("others withdrawn", list(&|l| l.revoked = others.clone())),
        ("withdrawn", list(&|l| l.revoked = withdrawn.clone())),
        ("its point", list(&|l| l.scope = Some(point.into()))),
        ("another point", list(&|l| l.scope = Some(another.into()))),
        ("indirect", list(&|l| l.indirect = true)),
        ("critical", list(&|l| l.critical = true)),
        ("corrupt", list(&|l| l.corrupt = true)),
    ];
    for (case, l) in &crl_cases {
        let file = write("list.pem", "X509 CRL", l);
        let out = run(std::process::Command::new("openssl")
            .args(["verify", "-attime", "1780315500", "-crl_check", "-CAfile"])
            .arg(&root)
            .arg("-untrusted")
            .arg(&inter)
            .arg("-CRLfile")
            .arg(&file)
            .arg(&leaf));
        let text = String::from_utf8_lossy(&out);
        let openssl = if text.contains("leaf.pem: OK") {
            "good"
        } else if text.contains("certificate revoked") {
            "revoked"
        } else {
            "not used"
        };
        assert_eq!(limarepdf(AnswerKind::Crl, l), openssl, "{case}: {text}");
    }
}
