//! Checking digital signatures: valid signatures of every supported kind, the published
//! attack classes (universal forgery, signature wrapping, incremental saving, copied and
//! spoofed signatures), malformed input, and third-party samples with the verdict each
//! should get. Shadow attacks are stage 3's (allowed-changes analysis).

// lopdf's page list, of files made here (clippy.toml).
#![allow(clippy::disallowed_methods)]

use crate::common::tool;
use crate::sigkit;

use limarepdf_core::{
    verify_signatures, DigitalSignature, LockAction, Permissions, SigKind, SigStatus, SigWarning,
    SignatureReport, TimeSource, TrustList,
};
use lopdf::{dictionary, Object};
use sigkit::*;

/// Checks with an empty trust list.
fn verify(b: &[u8]) -> limarepdf_core::Result<SignatureReport> {
    verify_signatures(b, None, &TrustList::default())
}

fn report(b: &[u8]) -> SignatureReport {
    verify(b).unwrap()
}

fn only(b: &[u8]) -> DigitalSignature {
    let r = report(b);
    assert_eq!(r.signatures.len(), 1, "{:#?}", r.signatures);
    r.signatures.into_iter().next().unwrap()
}

#[track_caller]
fn assert_valid(s: &DigitalSignature) {
    assert_eq!(s.status, SigStatus::Valid, "{s:#?}");
}

#[track_caller]
fn assert_broken(s: &DigitalSignature, why: &str) {
    match &s.status {
        SigStatus::Broken(w) => assert!(w.contains(why), "broken, but for {w:?}, not {why:?}"),
        o => panic!("expected broken ({why}), got {o:?}"),
    }
}

#[track_caller]
fn assert_cant(s: &DigitalSignature, why: &str) {
    match &s.status {
        SigStatus::CantCheck(w) => {
            assert!(w.contains(why), "can't check, but for {w:?}, not {why:?}")
        }
        o => panic!("expected can't check ({why}), got {o:?}"),
    }
}

fn sha256_colons(b: &[u8]) -> String {
    Hash::Sha256
        .of(&[b])
        .iter()
        .map(|x| format!("{x:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Rewrites the last byte range in `bytes` to `[0 b c d]`, keeping the file's length.
fn set_range(bytes: &mut [u8], new: [i64; 4]) {
    let [_, b, c, d] = last_range(bytes);
    let old = format!("0 {b} {c} {d}");
    let new = format!("{} {} {} {}", new[0], new[1], new[2], new[3]);
    let pos = bytes
        .windows(old.len())
        .rposition(|w| w == old.as_bytes())
        .unwrap();
    // The placeholder left padding spaces after the numbers.
    let end = pos + bytes[pos..].iter().position(|&x| x == b']').unwrap();
    let room = end - pos;
    assert!(new.len() <= room);
    bytes[pos..end].copy_from_slice(format!("{new:<room$}").as_bytes());
}

// ---------------------------------------------------------------- valid signatures

#[test]
fn rsa_3072_signature_is_valid() {
    let s = only(&signed());
    assert_valid(&s);
    assert!(s.covers_whole_file);
    assert_eq!(s.kind, SigKind::Approval);
    assert_eq!(s.fields, ["Signature1"]);
    assert_eq!(s.page, Some(0));
    assert_eq!(s.sub_filter, "adbe.pkcs7.detached");
    assert_eq!(s.digest, Some("SHA-256"));
    assert_eq!(s.algorithm, Some("RSA PKCS#1 v1.5"));
    assert_eq!(s.reason.as_deref(), Some("Testing"));
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let c = s.signer.as_ref().unwrap();
    assert_eq!(c.common_name.as_deref(), Some("Test Signer RSA-3072"));
    assert_eq!(c.organisation.as_deref(), Some("MPE Tests"));
    assert_eq!(c.email.as_deref(), Some("rsa3072@example.com"));
    assert_eq!(c.key, "RSA 3072-bit");
    assert_eq!(c.key_bits, 3072);
    assert!(c.self_issued);
    assert_eq!(c.sha256, sha256_colons(&cert_der("rsa3072")));
    assert_eq!(c.not_before.to_rfc3339(), "2026-01-01T00:00:00+00:00");
    assert_eq!(c.not_after.to_rfc3339(), "2036-01-01T00:00:00+00:00");
    let t = s.time.unwrap();
    assert_eq!(t.source, TimeSource::SignerClock);
    assert_eq!(t.time.to_rfc3339(), "2026-06-01T12:00:00+00:00");
    assert_eq!(s.certificates.len(), 1);
}

#[test]
fn ec_signatures_are_valid() {
    for (name, hash, key) in [
        ("p256", Hash::Sha256, "ECDSA P-256"),
        ("p384", Hash::Sha384, "ECDSA P-384"),
        ("p256", Hash::Sha512, "ECDSA P-256"),
    ] {
        let o = Cms {
            hash,
            ..Cms::default()
        };
        let s = only(&sign(&base_pdf(), &id(name), &Field::default(), &o));
        assert_valid(&s);
        assert_eq!(s.algorithm, Some("ECDSA"));
        assert_eq!(s.signer.unwrap().key, key);
    }
}

#[test]
fn every_rsa_digest_and_padding() {
    for (hash, pss) in [
        (Hash::Sha256, true),
        (Hash::Sha384, false),
        (Hash::Sha512, false),
        (Hash::Sha512, true),
        (Hash::Sha1, false),
        (Hash::Sha1, true),
    ] {
        let o = Cms {
            hash,
            pss,
            ..Cms::default()
        };
        let s = only(&sign(&base_pdf(), &id("rsa3072"), &Field::default(), &o));
        assert_valid(&s);
        assert_eq!(
            s.algorithm,
            Some(if pss { "RSA-PSS" } else { "RSA PKCS#1 v1.5" })
        );
        let weak = s.warnings.contains(&SigWarning::WeakDigest("SHA-1"));
        assert_eq!(weak, hash == Hash::Sha1, "{hash:?}: {:?}", s.warnings);
    }
}

/// A certificate from the test CA for `key`'s RSA key (an ID name), its algorithm
/// identifier replaced by `key_alg` (RFC 4055 section 1.2); `None` keeps a plain RSA key.
fn rsa_cert(key: &str, key_alg: Option<&[u8]>) -> Vec<u8> {
    make_cert_with(
        &id("ca"),
        &CertSpec {
            key_of: &cert_der(key),
            cn: "Restricted Signer",
            not_before: "260101000000Z",
            not_after: "360101000000Z",
            extensions: vec![ext_signing_key_usage()],
            inner_alg: None,
        },
        key_alg,
        false,
    )
}

/// RSA-PSS-only keys (RFC 4055 sections 1.2 and 3.1) against the signatures made with
/// them, then signatures' own RSA-PSS parameters: (name, document, verdict). The first five
/// are the third audit's.
fn pss_cases() -> Vec<(&'static str, Vec<u8>, Want)> {
    use Hash::*;
    let restricted = |h: Hash, m: Hash, salt: u64| {
        pss_alg(Some(&pss_params(Some(h), Some(m), Some(salt), None)))
    };
    let pss = |hash: Hash, salt: usize| Cms {
        hash,
        pss: true,
        pss_salt: Some(salt),
        ..Cms::default()
    };
    let case = |name: &'static str, key_alg: Option<Vec<u8>>, o: Cms, want: Want| {
        let signer = Id {
            key: id("rsa3072").key,
            cert: rsa_cert("rsa3072", key_alg.as_deref()),
        };
        (
            name,
            sign(&base_pdf(), &signer, &Field::default(), &o),
            want,
        )
    };
    let defaults = pss_alg(Some(&seq(&[])));
    // Signed with RSA-PSS's defaults (SHA-1, salt 20), naming `alg`.
    let defaults_alg = defaults.clone();
    let sha1_pss = |alg: Vec<u8>| Cms {
        sig_alg: Some(alg),
        ..pss(Sha1, 20)
    };
    vec![
        case("rsa_pkcs_control", None, Cms::default(), Want::Valid),
        case(
            "pss_unrestricted_pkcs",
            Some(pss_alg(None)),
            Cms::default(),
            Want::Broken("allows its key only for RSA-PSS signatures"),
        ),
        case(
            "pss_match_control",
            Some(restricted(Sha256, Sha256, 32)),
            pss(Sha256, 32),
            Want::Valid,
        ),
        case(
            "pss_wrong_hash",
            Some(restricted(Sha384, Sha384, 32)),
            pss(Sha256, 32),
            Want::Broken("only for RSA-PSS with SHA-384"),
        ),
        case(
            "pss_short_salt",
            Some(restricted(Sha256, Sha256, 64)),
            pss(Sha256, 32),
            Want::Broken("salt of at least 64 bytes"),
        ),
        // A salt longer than the key's minimum is allowed.
        case(
            "pss_longer_salt",
            Some(restricted(Sha256, Sha256, 20)),
            pss(Sha256, 32),
            Want::Valid,
        ),
        // Absent parameters allow any RSA-PSS signature; present ones, even empty, mean
        // their defaults (SHA-1, MGF1 with SHA-1, salt 20).
        case(
            "pss_unrestricted_pss",
            Some(pss_alg(None)),
            pss(Sha256, 32),
            Want::Valid,
        ),
        case(
            "pss_explicit_defaults",
            Some(defaults.clone()),
            pss(Sha256, 32),
            Want::Broken("only for RSA-PSS with SHA-1"),
        ),
        case(
            "pss_explicit_defaults_sha1",
            Some(defaults),
            pss(Sha1, 20),
            Want::Valid,
        ),
        case(
            "pss_wrong_mask",
            Some(restricted(Sha256, Sha384, 32)),
            pss(Sha256, 32),
            Want::Broken("mask function uses SHA-384"),
        ),
        // Limits LimarePDF can't read are never dropped. Trailer field 1 is the only one
        // RFC 4055 defines.
        case(
            "pss_unknown_trailer",
            Some(pss_alg(Some(&pss_params(
                Some(Sha256),
                Some(Sha256),
                Some(32),
                Some(2),
            )))),
            pss(Sha256, 32),
            Want::Cant("trailer field 2"),
        ),
        case(
            "pss_null_params",
            Some(pss_alg(Some(&null()))),
            pss(Sha256, 32),
            Want::Cant("RSA-PSS key limits can't be read"),
        ),
        case(
            "pss_garbled_params",
            Some(pss_alg(Some(&seq(&[&ctx(2, &octets(b"x"))])))),
            pss(Sha256, 32),
            Want::Cant("RSA-PSS key limits can't be read"),
        ),
        // A signature's own RSA-PSS algorithm must carry its parameters (RFC 4055 section
        // 3.1): left out or NULL, they aren't read as the defaults, which the value was
        // made with here. Empty, they are the defaults.
        case(
            "pss_signature_defaults",
            None,
            sha1_pss(defaults_alg.clone()),
            Want::Valid,
        ),
        case(
            "pss_signature_without_params",
            None,
            sha1_pss(pss_alg(None)),
            Want::Cant("leaves out its RSA-PSS parameters"),
        ),
        case(
            "pss_signature_null_params",
            None,
            sha1_pss(pss_alg(Some(&null()))),
            Want::Cant("leaves out its RSA-PSS parameters"),
        ),
    ]
}

#[test]
fn rsa_pss_only_keys() {
    for (name, pdf, want) in pss_cases() {
        let s = only(&pdf);
        match (&s.status, want) {
            (SigStatus::Valid, Want::Valid) => {}
            (SigStatus::Broken(w), Want::Broken(why))
            | (SigStatus::CantCheck(w), Want::Cant(why))
                if w.contains(why) => {}
            (got, _) => panic!("{name}: got {got:?}"),
        }
    }
    let (_, pdf, _) = pss_cases()
        .into_iter()
        .find(|c| c.0 == "pss_unrestricted_pss")
        .unwrap();
    let s = only(&pdf);
    assert_eq!(s.algorithm, Some("RSA-PSS"));
    assert_eq!(s.signer.unwrap().key, "RSA-PSS 3072-bit");

    // The older signature kinds with an RSA-PSS-only key: a bare PKCS#1 v1.5 value...
    let pss_only = rsa_cert("rsa2048", Some(&pss_alg(None)));
    let f = Field {
        sub_filter: "adbe.x509.rsa_sha1",
        cert: Some(pss_only.clone()),
        ..Field::default()
    };
    let b = sign_with(&base_pdf(), &f, |r| {
        rsa_sha1_value(&id("rsa2048"), r, Hash::Sha256)
    });
    assert_broken(&only(&b), "allows its key only for RSA-PSS signatures");
    // ...and a document timestamp whose authority signs with PKCS#1 v1.5.
    let f = Field {
        name: "Timestamp1",
        sub_filter: "ETSI.RFC3161",
        doc_timestamp: true,
        m: None,
        reason: None,
        ..Field::default()
    };
    let authority = Id {
        key: id("rsa2048").key,
        cert: pss_only,
    };
    let b = sign_with(&base_pdf(), &f, |r| {
        timestamp_token(&authority, r, "20260601130000Z", Hash::Sha256)
    });
    assert_broken(&only(&b), "allows its key only for RSA-PSS signatures");
}

#[test]
fn cades_subfilter() {
    let f = Field {
        sub_filter: "ETSI.CAdES.detached",
        ..Field::default()
    };
    assert_valid(&only(&sign(
        &base_pdf(),
        &id("rsa2048"),
        &f,
        &Cms::default(),
    )));
}

#[test]
fn without_signed_attributes_the_time_comes_from_the_dictionary() {
    let o = Cms {
        signed_attrs: false,
        ..Cms::default()
    };
    let s = only(&sign(&base_pdf(), &id("rsa3072"), &Field::default(), &o));
    assert_valid(&s);
    let t = s.time.unwrap();
    assert_eq!(t.source, TimeSource::Dictionary);
    assert_eq!(t.time.to_rfc3339(), "2026-06-01T12:00:00+02:00");
}

#[test]
fn signed_attributes_are_checked_as_written() {
    // Out of DER order: re-encoding them before checking would give a false "broken".
    let o = Cms {
        unsorted: true,
        ..Cms::default()
    };
    assert_valid(&only(&sign(
        &base_pdf(),
        &id("p256"),
        &Field::default(),
        &o,
    )));
}

#[test]
fn ber_encoded_signature() {
    let o = Cms {
        ber: true,
        ..Cms::default()
    };
    assert_valid(&only(&sign(
        &base_pdf(),
        &id("rsa3072"),
        &Field::default(),
        &o,
    )));
}

#[test]
fn signer_named_by_key_identifier() {
    let o = Cms {
        ski: true,
        ..Cms::default()
    };
    assert_valid(&only(&sign(
        &base_pdf(),
        &id("p384"),
        &Field::default(),
        &o,
    )));
}

#[test]
fn adbe_pkcs7_sha1() {
    let f = Field {
        sub_filter: "adbe.pkcs7.sha1",
        ..Field::default()
    };
    let signer = id("rsa2048");
    let good = sign_with(&base_pdf(), &f, |ranges| {
        let digest = Hash::Sha1.of(ranges);
        cms(
            &signer,
            &[&digest],
            &Cms {
                econtent: Some(digest.clone()),
                ..Cms::default()
            },
        )
    });
    let s = only(&good);
    assert_valid(&s);
    // The document is digested with SHA-1 whatever the signer uses (SHA-256 here).
    assert_eq!(
        (s.digest, s.signature_digest),
        (Some("SHA-1"), Some("SHA-256"))
    );
    assert_eq!(
        s.digest_text().as_deref(),
        Some("SHA-1 for the document, SHA-256 for the signature")
    );
    assert_eq!(s.warnings, [SigWarning::WeakDigest("SHA-1")]);
    let wrong = sign_with(&base_pdf(), &f, |_| {
        let digest = Hash::Sha1.of(&[b"another document"]);
        cms(
            &signer,
            &[&digest],
            &Cms {
                econtent: Some(digest.clone()),
                ..Cms::default()
            },
        )
    });
    assert_broken(&only(&wrong), "digest doesn't match");
}

#[test]
fn adbe_x509_rsa_sha1() {
    let f = Field {
        sub_filter: "adbe.x509.rsa_sha1",
        cert: Some(cert_der("rsa2048")),
        ..Field::default()
    };
    for (hash, weak) in [(Hash::Sha1, true), (Hash::Sha256, false)] {
        let b = sign_with(&base_pdf(), &f, |r| rsa_sha1_value(&id("rsa2048"), r, hash));
        let s = only(&b);
        assert_valid(&s);
        assert_eq!(s.warnings.contains(&SigWarning::WeakDigest("SHA-1")), weak);
        assert_eq!(s.digest, s.signature_digest);
        assert_eq!(
            s.digest_text().as_deref(),
            Some(if weak { "SHA-1" } else { "SHA-256" })
        );
        assert_eq!(
            s.signer.unwrap().common_name.as_deref(),
            Some("Test Signer RSA-2048")
        );
    }
    // Signed by another key than /Cert's.
    let b = sign_with(&base_pdf(), &f, |r| {
        rsa_sha1_value(&id("rsa3072"), r, Hash::Sha1)
    });
    assert_broken(&only(&b), "doesn't match");
    let no_cert = Field { cert: None, ..f };
    let b = sign_with(&base_pdf(), &no_cert, |r| {
        rsa_sha1_value(&id("rsa2048"), r, Hash::Sha1)
    });
    assert_cant(&only(&b), "/Cert");
}

#[test]
fn embedded_timestamp() {
    let o = Cms {
        timestamp: Some(("20260601120500Z", false)),
        ..Cms::default()
    };
    let s = only(&sign(&base_pdf(), &id("rsa3072"), &Field::default(), &o));
    assert_valid(&s);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let ts = s.timestamp.as_ref().unwrap();
    assert_eq!(ts.time.to_rfc3339(), "2026-06-01T12:05:00+00:00");
    assert_eq!(
        ts.authority.common_name.as_deref(),
        Some("Test Timestamp Authority")
    );
    assert_eq!((ts.digest, ts.signature_digest), ("SHA-256", "SHA-256"));
    assert_eq!(ts.digest_text(), "SHA-256");
    // The empty list doesn't trust the authority, so the time is the signer's own.
    let t = s.time.unwrap();
    assert_eq!(
        (t.time.to_rfc3339(), t.source),
        ("2026-06-01T12:00:00+00:00".into(), TimeSource::SignerClock)
    );
    assert_eq!(s.signer_time, Some(t));

    // A timestamp for other data doesn't make the signature invalid, but isn't used.
    let o = Cms {
        timestamp: Some(("20260601120500Z", true)),
        ..Cms::default()
    };
    let s = only(&sign(&base_pdf(), &id("rsa3072"), &Field::default(), &o));
    assert_valid(&s);
    assert!(s.timestamp.is_none());
    assert_eq!(s.time.unwrap().source, TimeSource::SignerClock);
    assert!(
        matches!(&s.warnings[..], [SigWarning::TimestampProblem(w)] if w.contains("different data"))
    );
}

/// The field of a document timestamp.
fn timestamp_field() -> Field {
    Field {
        name: "Timestamp1",
        sub_filter: "ETSI.RFC3161",
        doc_timestamp: true,
        m: None,
        reason: None,
        ..Field::default()
    }
}

#[test]
fn document_timestamp() {
    let f = timestamp_field();
    let b = sign_with(&signed(), &f.clone(), |r| {
        timestamp_token(&tsa(), r, "20260601130000Z", Hash::Sha256)
    });
    let r = report(&b);
    assert_eq!(r.signatures.len(), 2);
    assert_valid(&r.signatures[0]);
    let s = &r.signatures[1];
    assert_valid(s);
    assert_eq!(s.kind, SigKind::DocumentTimestamp);
    // The empty list doesn't trust the authority.
    assert_eq!(s.time.unwrap().source, TimeSource::UnconfirmedTimestamp);
    assert_eq!(
        s.time.unwrap().time.to_rfc3339(),
        "2026-06-01T13:00:00+00:00"
    );
    assert_eq!(
        s.signer.as_ref().unwrap().common_name.as_deref(),
        Some("Test Timestamp Authority")
    );
    assert_eq!(
        (s.digest, s.signature_digest),
        (Some("SHA-256"), Some("SHA-256"))
    );
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    // An authority without the timestamping purpose.
    let b = sign_with(&base_pdf(), &f, |r| {
        timestamp_token(&id("rsa2048"), r, "20260601130000Z", Hash::Sha256)
    });
    assert_eq!(
        only(&b).warnings,
        [SigWarning::NotATimestampAuthority(
            "the timestamp authority's certificate isn't meant for timestamps".into()
        )]
    );
    // A token for other data.
    let b = sign_with(&base_pdf(), &f, |_| {
        timestamp_token(&tsa(), &[b"other"], "20260601130000Z", Hash::Sha256)
    });
    assert_broken(&only(&b), "different data");
}

#[test]
fn second_signature_keeps_the_first_valid() {
    let f = Field {
        name: "Signature2",
        ..Field::default()
    };
    let b = sign(&signed(), &id("p256"), &f, &Cms::default());
    let r = report(&b);
    assert!(r.all_valid());
    let [first, second] = &r.signatures[..] else {
        panic!()
    };
    assert_eq!(first.fields, ["Signature1"]);
    assert!(!first.covers_whole_file);
    assert_eq!(second.fields, ["Signature2"]);
    assert!(second.covers_whole_file);
}

#[test]
fn signature_dictionary_inside_the_field() {
    let f = Field {
        direct: true,
        ..Field::default()
    };
    assert_valid(&only(&sign(
        &base_pdf(),
        &id("rsa3072"),
        &f,
        &Cms::default(),
    )));
}

fn doc_mdp(p: Option<i64>) -> Object {
    let mut params = dictionary! { "Type" => "TransformParams", "V" => "1.2" };
    if let Some(p) = p {
        params.set("P", p);
    }
    vec![Object::from(dictionary! {
        "Type" => "SigRef", "TransformMethod" => "DocMDP", "TransformParams" => params,
    })]
    .into()
}

#[test]
fn certification() {
    for (p, perms) in [
        (Some(1), Permissions::NoChanges),
        (Some(2), Permissions::FormFilling),
        (None, Permissions::FormFilling),
        (Some(3), Permissions::FormFillingAndComments),
    ] {
        let f = Field {
            reference: Some(doc_mdp(p)),
            perms: true,
            ..Field::default()
        };
        let r = report(&sign(&base_pdf(), &id("rsa3072"), &f, &Cms::default()));
        let (s, level) = r.certification().unwrap();
        assert_valid(s);
        assert_eq!(level, perms);
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    }
    // Not registered in the catalog's /Perms.
    let f = Field {
        reference: Some(doc_mdp(Some(1))),
        ..Field::default()
    };
    let s = only(&sign(&base_pdf(), &id("rsa3072"), &f, &Cms::default()));
    assert_eq!(s.warnings, [SigWarning::CertificationNotRegistered]);
    // A certification after an approval signature.
    let f = Field {
        name: "Signature2",
        reference: Some(doc_mdp(Some(2))),
        perms: true,
        ..Field::default()
    };
    let r = report(&sign(&signed(), &id("p256"), &f, &Cms::default()));
    assert_eq!(
        r.signatures[1].warnings,
        [SigWarning::CertificationNotFirst]
    );
}

#[test]
fn field_locks() {
    let lock = dictionary! {
        "Type" => "SigRef", "TransformMethod" => "FieldMDP",
        "TransformParams" => dictionary! {
            "Type" => "TransformParams", "V" => "1.2", "Action" => "Include",
            "Fields" => vec![Object::string_literal("Name"), Object::string_literal("Date")],
        },
    };
    let f = Field {
        reference: Some(vec![Object::from(lock)].into()),
        ..Field::default()
    };
    let s = only(&sign(&base_pdf(), &id("rsa3072"), &f, &Cms::default()));
    let l = s.locks.unwrap();
    assert_eq!(l.action, LockAction::Include);
    assert_eq!(l.fields, ["Name", "Date"]);

    // An empty signature field that will lock everything.
    let b = append_update(&signed(), |inc| {
        let prev = inc.get_prev_documents();
        let root = prev.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let mut catalog = prev.get_object(root).unwrap().as_dict().unwrap().clone();
        let mut form = catalog.get(b"AcroForm").unwrap().as_dict().unwrap().clone();
        let mut fields = form.get(b"Fields").unwrap().as_array().unwrap().clone();
        let page = *prev.get_pages().get(&1).unwrap();
        let empty = inc.new_document.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig",
            "T" => Object::string_literal("Approver"),
            "Rect" => vec![0.into(), 0.into(), 50.into(), 20.into()], "P" => page,
            "Lock" => dictionary! { "Type" => "SigFieldLock", "Action" => "All" },
        });
        fields.push(empty.into());
        form.set("Fields", fields);
        catalog.set("AcroForm", form);
        inc.new_document
            .set_object(root, Object::Dictionary(catalog));
    });
    let r = report(&b);
    assert_eq!(r.signatures.len(), 1);
    let [e] = &r.empty_fields[..] else {
        panic!("{:?}", r.empty_fields)
    };
    assert_eq!(e.name, "Approver");
    assert_eq!(e.lock.as_ref().unwrap().action, LockAction::All);
}

#[test]
fn warnings() {
    let s = only(&sign(
        &base_pdf(),
        &id("rsa1024"),
        &Field::default(),
        &Cms::default(),
    ));
    assert_valid(&s);
    assert_eq!(s.warnings, [SigWarning::ShortKey(1024)]);
    // Shorter than the `rsa` crate reads by itself: still checked.
    let s = only(&sign(
        &base_pdf(),
        &id("rsa512"),
        &Field::default(),
        &Cms::default(),
    ));
    assert_valid(&s);
    assert_eq!(s.warnings, [SigWarning::ShortKey(512)]);
    let s = only(&sign(
        &base_pdf(),
        &id_with_cert("rsa2048", "expired"),
        &Field::default(),
        &Cms::default(),
    ));
    assert_valid(&s);
    assert_eq!(s.warnings, [SigWarning::CertificateNotValidAtSigning]);
    let s = only(&sign(
        &base_pdf(),
        &id_with_cert("rsa2048", "keyenc"),
        &Field::default(),
        &Cms::default(),
    ));
    assert_valid(&s);
    assert_eq!(s.warnings, [SigWarning::KeyNotForSigning]);
    // Meant for websites only: the same rule as the trust verdict's, whatever the list.
    let s = only(&sign(
        &base_pdf(),
        &id_with_cert("t-leaf", "t-leaf-server"),
        &Field::default(),
        &Cms::default(),
    ));
    assert_valid(&s);
    assert_eq!(s.warnings, [SigWarning::KeyNotForSigning]);
    // An embedded timestamp from an authority with a short key isn't used.
    let short = make_cert(
        &id_with_cert("ca", "ca"),
        &CertSpec {
            key_of: &cert_der("rsa1024"),
            cn: "Short Key Timestamp Authority",
            not_before: "260101000000Z",
            not_after: "360101000000Z",
            extensions: vec![
                ext("2.5.29.15", true, &[0x03, 0x02, 0x07, 0x80]),
                ext("2.5.29.37", true, &seq(&[&oid("1.3.6.1.5.5.7.3.8")])),
            ],
            inner_alg: None,
        },
    );
    let o = Cms {
        timestamp: Some(("20260601120500Z", false)),
        timestamp_by: Some(Stamper {
            key: "rsa1024",
            cert: short,
            carrying: Vec::new(),
        }),
        ..Cms::default()
    };
    let s = only(&sign(&base_pdf(), &id("rsa3072"), &Field::default(), &o));
    assert_valid(&s);
    assert_eq!(
        s.warnings,
        [SigWarning::TimestampProblem(
            "the timestamp authority uses a short 1024-bit RSA key; 2048 bits is the minimum \
             considered safe"
                .into()
        )]
    );
    assert_eq!(s.time.unwrap().source, TimeSource::SignerClock);
}

#[test]
fn certificate_issued_by_an_authority() {
    let o = Cms {
        extra_certs: vec![cert_der("ca")],
        ..Cms::default()
    };
    let s = only(&sign(
        &base_pdf(),
        &id_with_cert("p256", "issued"),
        &Field::default(),
        &o,
    ));
    assert_valid(&s);
    let c = s.signer.as_ref().unwrap();
    assert!(!c.self_issued);
    assert_eq!(c.issuer_common_name.as_deref(), Some("Test Root CA"));
    assert_eq!(s.certificates.len(), 2);
}

#[test]
fn signature_shared_by_two_fields() {
    let f = Field {
        share_with: Some("Copy"),
        ..Field::default()
    };
    let s = only(&sign(&base_pdf(), &id("rsa3072"), &f, &Cms::default()));
    assert_valid(&s);
    assert_eq!(s.fields, ["Signature1", "Copy"]);
    assert_eq!(s.warnings, [SigWarning::SharedByFields]);
}

#[test]
fn signature_value_padding() {
    let good = signed();
    let [_, _, c, _] = last_range(&good);
    // White space in the hex string is allowed; it hides nothing.
    let mut b = good.clone();
    b[c - 5..c - 1].copy_from_slice(b" \n00");
    assert_valid(&only(&b));
    // Something other than zeros after the signature value.
    let mut b = good.clone();
    b[c - 3..c - 1].copy_from_slice(b"11");
    let s = only(&b);
    assert_valid(&s);
    assert_eq!(s.warnings, [SigWarning::DataAfterSignature]);
}

#[test]
fn unsigned_document_has_no_signatures() {
    let r = report(&base_pdf());
    assert!(r.signatures.is_empty() && r.empty_fields.is_empty());
    assert!(r.all_valid());
}

// ---------------------------------------------------------------- digests

/// A file signed by `key`, naming `hash` as the digest algorithm but signed with `sig_hash`.
fn mixed_pdf(key: &str, hash: Hash, sig_hash: Hash, signed_attrs: bool, pss: bool) -> Vec<u8> {
    let o = Cms {
        hash,
        sig_hash: Some(sig_hash),
        signed_attrs,
        pss,
        ..Cms::default()
    };
    sign(&base_pdf(), &id(key), &Field::default(), &o)
}

/// The signature of [`mixed_pdf`], checked.
fn mixed(key: &str, hash: Hash, sig_hash: Hash, signed_attrs: bool, pss: bool) -> DigitalSignature {
    only(&mixed_pdf(key, hash, sig_hash, signed_attrs, pss))
}

#[test]
fn signature_made_with_another_digest_than_it_names() {
    // The signature is made over a digest made with the one named (RFC 5652 sections 5.4 and
    // 5.5), so the two must agree: with signed attributes, which hold that digest (RFC 8933
    // section 3); either way round, RSA or RSA-PSS.
    let s = mixed("rsa3072", Hash::Sha256, Hash::Sha1, true, false);
    assert_cant(
        &s,
        "the signature names SHA-256 for what it signs but is made with SHA-1, a mix the \
         standards don't allow",
    );
    let s = mixed("rsa3072", Hash::Sha1, Hash::Sha256, true, false);
    assert_cant(&s, "names SHA-1 for what it signs but is made with SHA-256");
    let s = mixed("rsa3072", Hash::Sha256, Hash::Sha1, true, true);
    assert_cant(&s, "names SHA-256 for what it signs but is made with SHA-1");
    // ECDSA always (RFC 5753 section 2.1.1).
    for attrs in [true, false] {
        let s = mixed("p256", Hash::Sha256, Hash::Sha1, attrs, false);
        assert_cant(&s, "names SHA-256 for what it signs but is made with SHA-1");
    }

    // And RSA without them, over the document's digest itself, as pdfsig and OpenSSL hold
    // too (PB-117).
    for pss in [false, true] {
        let s = mixed("rsa3072", Hash::Sha256, Hash::Sha1, false, pss);
        assert_cant(&s, "names SHA-256 for what it signs but is made with SHA-1");
        let s = mixed("rsa3072", Hash::Sha1, Hash::Sha256, false, pss);
        assert_cant(&s, "names SHA-1 for what it signs but is made with SHA-256");
    }
}

#[test]
fn timestamp_digests() {
    // Each pair: the imprint's (what is stamped) and the token's own.
    let pairs = [
        (Hash::Sha256, Hash::Sha1, ("SHA-256", "SHA-1")),
        (Hash::Sha1, Hash::Sha256, ("SHA-1", "SHA-256")),
    ];
    for (imprint, token, (d, sd)) in pairs {
        let digests = StampDigests {
            imprint,
            token,
            sig: None,
        };
        // A document timestamp: its digests are the signature's.
        let b = sign_with(&base_pdf(), &timestamp_field(), |r| {
            timestamp_token_with(&tsa(), r, "20260601130000Z", digests, Vec::new())
        });
        let s = only(&b);
        assert_valid(&s);
        assert_eq!((s.digest, s.signature_digest), (Some(d), Some(sd)));
        assert_eq!(
            s.digest_text().unwrap(),
            format!("{d} for the document, {sd} for the signature")
        );
        assert_eq!(s.warnings, [SigWarning::WeakDigest("SHA-1")]);

        // An embedded one: shown with the timestamp, warned for apart from the signature's.
        let o = Cms {
            timestamp: Some(("20260601120500Z", false)),
            timestamp_digests: digests,
            ..Cms::default()
        };
        let s = only(&sign(&base_pdf(), &id("rsa3072"), &Field::default(), &o));
        assert_valid(&s);
        assert_eq!(
            (s.digest, s.signature_digest),
            (Some("SHA-256"), Some("SHA-256"))
        );
        let ts = s.timestamp.as_ref().unwrap();
        assert_eq!((ts.digest, ts.signature_digest), (d, sd));
        assert_eq!(
            ts.digest_text(),
            format!("{d} for the signature it stamps, {sd} for its own signature")
        );
        assert_eq!(s.warnings, [SigWarning::WeakTimestampDigest("SHA-1")]);
        assert_eq!(
            s.warnings[0].to_string(),
            "the embedded timestamp uses SHA-1, which is no longer safe against forgery"
        );
    }

    // A token signed with another digest than it names is refused like any signature.
    let digests = StampDigests {
        sig: Some(Hash::Sha1),
        ..StampDigests::default()
    };
    let b = sign_with(&base_pdf(), &timestamp_field(), |r| {
        timestamp_token_with(&tsa(), r, "20260601130000Z", digests, Vec::new())
    });
    assert_cant(
        &only(&b),
        "names SHA-256 for what it signs but is made with SHA-1",
    );
    let o = Cms {
        timestamp: Some(("20260601120500Z", false)),
        timestamp_digests: digests,
        ..Cms::default()
    };
    let s = only(&sign(&base_pdf(), &id("rsa3072"), &Field::default(), &o));
    assert_valid(&s);
    assert!(s.timestamp.is_none());
    assert_eq!(s.time.unwrap().source, TimeSource::SignerClock);
    assert!(
        matches!(&s.warnings[..], [SigWarning::TimestampProblem(w)]
            if w.contains("names SHA-256 for what it signs but is made with SHA-1")),
        "{:?}",
        s.warnings
    );
}

// ---------------------------------------------------------------- byte range attacks

#[test]
fn changed_byte_breaks_the_signature() {
    let good = signed();
    // Before the signature value (the file header) and after it (the reason).
    let mut b = good.clone();
    replace_once(&mut b, b"%PDF-1.7", b"%PDF-1.6");
    assert_broken(&only(&b), "digest doesn't match");
    let mut b = good.clone();
    replace_once(&mut b, b"(Testing)", b"(Tasting)");
    assert_broken(&only(&b), "digest doesn't match");
}

#[test]
fn universal_signature_forgery() {
    let good = signed();
    let [_, b, c, d] = last_range(&good);
    // The value replaced by zeros, or emptied.
    let mut x = good.clone();
    x[b + 1..c - 1].fill(b'0');
    assert_cant(&only(&x), "malformed");
    // No byte range.
    let mut x = good.clone();
    replace_once(&mut x, b"/ByteRange", b"/ByteRangX");
    assert_broken(&only(&x), "no byte range");
    // Byte ranges that cover nothing, overlap, run past the end or are negative.
    for (range, why) in [
        ([0, 0, 0, 0], "out of order"),
        ([0, c as i64, b as i64, d as i64], "out of order"),
        ([0, b as i64, c as i64, d as i64 + 1], "past the end"),
        ([0, b as i64, c as i64, -1], "negative"),
        ([1, b as i64, c as i64, d as i64], "beginning"),
    ] {
        let mut x = good.clone();
        set_range(&mut x, range);
        assert_broken(&only(&x), why);
    }
    // /Contents renamed: the value no longer belongs to the dictionary.
    let mut x = good.clone();
    replace_once(&mut x, b"/Contents<", b"/Contentz<");
    assert_broken(&only(&x), "isn't inside");
}

#[test]
fn signature_wrapping() {
    let good = signed();
    let [_, _, c, _] = last_range(&good);
    // An entry written into the unsigned gap, in the value's zero padding: the file keeps
    // its length and still parses, and the signed bytes are untouched.
    let evil = b">/Evil<";
    let mut x = good.clone();
    x[c - 21 - evil.len()..c - 21].copy_from_slice(evil);
    assert_broken(&only(&x), "something other than the signature value");
    // Content inserted after the value, shifting the rest: the signed bytes no longer
    // match (or the file no longer opens at all).
    let mut x = good[..c].to_vec();
    x.extend_from_slice(b"\n99 0 obj\n(injected)\nendobj\n");
    x.extend_from_slice(&good[c..]);
    if let Ok(r) = verify(&x) {
        assert!(r.signatures.iter().all(|s| s.status != SigStatus::Valid));
    }
}

#[test]
fn signed_part_must_end_a_version() {
    let mut x = signed();
    let [_, b, c, d] = last_range(&x);
    set_range(&mut x, [0, b as i64, c as i64, d as i64 - 3]);
    assert_broken(&only(&x), "doesn't end where a version");
}

#[test]
fn copied_signature_is_refused() {
    let good = signed();
    let original = sig_id(&good, "Signature1");
    let b = append_update(&good, |inc| {
        let prev = inc.get_prev_documents();
        let copy = prev.get_object(original).unwrap().clone();
        let root = prev.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let mut catalog = prev.get_object(root).unwrap().as_dict().unwrap().clone();
        let mut form = catalog.get(b"AcroForm").unwrap().as_dict().unwrap().clone();
        let page = *prev.get_pages().get(&1).unwrap();
        let sig = inc.new_document.add_object(copy);
        let field = inc.new_document.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig",
            "T" => Object::string_literal("Forged"), "V" => sig,
            "Rect" => vec![0.into(), 0.into(), 0.into(), 0.into()], "P" => page,
        });
        form.set("Fields", vec![Object::from(field)]);
        catalog.set("AcroForm", form);
        inc.new_document
            .set_object(root, Object::Dictionary(catalog));
    });
    let s = only(&b);
    assert_eq!(s.fields, ["Forged"]);
    assert_broken(&s, "added after the version");
}

#[test]
fn replaced_signature_details_are_shown_as_signed() {
    let good = signed();
    let id = sig_id(&good, "Signature1");
    let b = append_update(&good, |inc| {
        let mut d = inc
            .get_prev_documents()
            .get_object(id)
            .unwrap()
            .as_dict()
            .unwrap()
            .clone();
        d.set("Reason", Object::string_literal("Forged"));
        inc.new_document.set_object(id, Object::Dictionary(d));
    });
    let s = only(&b);
    assert_valid(&s);
    assert!(!s.covers_whole_file);
    assert_eq!(s.reason.as_deref(), Some("Testing"));
    assert_eq!(s.warnings, [SigWarning::DetailsChangedAfterSigning]);
}

#[test]
fn incremental_update_keeps_the_signature_and_is_reported() {
    let good = signed();
    let b = append_update(&good, |inc| {
        let prev = inc.get_prev_documents();
        let page = *prev.get_pages().get(&1).unwrap();
        let mut d = prev.get_object(page).unwrap().as_dict().unwrap().clone();
        d.set("Rotate", 90);
        inc.new_document.set_object(page, Object::Dictionary(d));
    });
    let s = only(&b);
    assert_valid(&s);
    assert!(!s.covers_whole_file);
    assert_eq!(s.byte_range.map(|[_, _, c, d]| c + d), Some(good.len()));
}

// ---------------------------------------------------------------- CMS attacks

#[test]
fn cms_tampering() {
    let md5 = seq(&[&oid("1.2.840.113549.2.5"), &null()]);
    let cases: Vec<(Cms, Result<(), &str>)> = vec![
        (
            Cms {
                corrupt: true,
                ..Cms::default()
            },
            Err("broken: doesn't match the signer's certificate"),
        ),
        (
            Cms {
                message_digest: Md::Wrong,
                ..Cms::default()
            },
            Err("broken: digest doesn't match"),
        ),
        (
            Cms {
                message_digest: Md::Missing,
                ..Cms::default()
            },
            Err("broken: doesn't hold the digest"),
        ),
        (
            Cms {
                message_digest: Md::Twice,
                ..Cms::default()
            },
            Err("broken: more than once"),
        ),
        (
            Cms {
                content_type: None,
                ..Cms::default()
            },
            Err("broken: no content type"),
        ),
        (
            Cms {
                content_type: Some(TST_INFO),
                ..Cms::default()
            },
            Err("broken: another kind of content"),
        ),
        (
            Cms {
                ess: Ess::Wrong,
                ..Cms::default()
            },
            Err("broken: names a different certificate"),
        ),
        (
            Cms {
                ess: Ess::None,
                ..Cms::default()
            },
            Ok(()),
        ),
        (
            Cms {
                include_cert: false,
                ..Cms::default()
            },
            Err("cant: isn't in the signature"),
        ),
        (
            Cms {
                second_signer: true,
                ..Cms::default()
            },
            Err("cant: 2 signers"),
        ),
        (
            Cms {
                econtent: Some(b"other".to_vec()),
                ..Cms::default()
            },
            Err("broken: content other than this document"),
        ),
        (
            Cms {
                digest_alg: Some(md5),
                ..Cms::default()
            },
            Err("cant: MD5"),
        ),
        (
            Cms {
                sig_alg: Some(seq(&[&oid("1.2.3.4")])),
                ..Cms::default()
            },
            Err("cant: doesn't know"),
        ),
        (
            Cms {
                sig_alg: Some(seq(&[&oid("1.2.840.10045.4.3.2")])),
                ..Cms::default()
            },
            Err("broken: doesn't fit"),
        ),
    ];
    for (o, want) in cases {
        let s = only(&sign(&base_pdf(), &id("rsa2048"), &Field::default(), &o));
        match want {
            Ok(()) => assert_valid(&s),
            Err(w) => match w.split_once(": ").unwrap() {
                ("broken", why) => assert_broken(&s, why),
                (_, why) => assert_cant(&s, why),
            },
        }
    }
    // The detached content held in the signature is fine when it is exactly the ranges.
    let b = sign_with(&base_pdf(), &Field::default(), |r| {
        cms(
            &id("rsa2048"),
            r,
            &Cms {
                econtent: Some(r.concat()),
                ..Cms::default()
            },
        )
    });
    assert_valid(&only(&b));
    // Signed with one key, carrying another's certificate.
    let o = Cms {
        ess: Ess::None,
        ..Cms::default()
    };
    let s = only(&sign(
        &base_pdf(),
        &id_with_cert("rsa3072", "rsa2048"),
        &Field::default(),
        &o,
    ));
    assert_broken(&s, "doesn't match");
    // A key on a curve LimarePDF doesn't check.
    let s = only(&sign(
        &base_pdf(),
        &id_with_cert("p256", "p521"),
        &Field::default(),
        &o,
    ));
    assert_cant(&s, "elliptic curve");
}

#[test]
fn unknown_or_missing_kind() {
    let f = Field {
        sub_filter: "x.unknown",
        ..Field::default()
    };
    assert_cant(
        &only(&sign(&base_pdf(), &id("rsa2048"), &f, &Cms::default())),
        "doesn't know this kind",
    );
    let mut b = signed();
    replace_once(&mut b, b"/SubFilter", b"/SubFiltex");
    assert_cant(&only(&b), "no /SubFilter");
}

// ---------------------------------------------------------------- malformed input

#[test]
fn truncated_files_never_pass() {
    let good = signed();
    let cuts = (1..good.len())
        .step_by(61)
        .chain(good.len() - 40..good.len());
    for cut in cuts {
        if let Ok(r) = verify(&good[..cut]) {
            assert!(
                r.signatures.iter().all(|s| s.status != SigStatus::Valid),
                "valid after cutting at {cut}"
            );
        }
    }
}

#[test]
fn changed_signature_values_never_pass() {
    let good = signed();
    let [_, b, c, _] = last_range(&good);
    let hex = &good[b + 1..c - 1];
    let used = hex.iter().rposition(|&x| x != b'0').unwrap() + 1;
    // The signature value is the last 384 bytes (768 hex digits) of the CMS; the signed
    // attributes hold the document digest.
    let value = (used - 768)..used;
    let digest_hex: String = Hash::Sha256
        .of(&[&good[..b], &good[c..]])
        .iter()
        .map(|x| format!("{x:02X}"))
        .collect();
    let at = hex
        .windows(64)
        .position(|w| w == digest_hex.as_bytes())
        .unwrap();
    let flip = |i: usize, must_fail: bool| {
        let mut x = good.clone();
        let p = b + 1 + i;
        x[p] = if x[p] == b'0' { b'1' } else { b'0' };
        let r = verify(&x).unwrap();
        if must_fail {
            assert!(
                r.signatures.iter().all(|s| s.status != SigStatus::Valid),
                "valid after changing hex digit {i}"
            );
        }
    };
    // Every digit is tried for panics; those the signature covers must never pass.
    for i in 0..used {
        flip(i, value.contains(&i) || (at..at + 64).contains(&i));
    }
}

#[test]
fn hostile_numbers_and_structures() {
    let good = signed();
    let [_, b, c, _] = last_range(&good);
    let mut x = good.clone();
    set_range(&mut x, [0, b as i64, c as i64, 99_999_999_999]);
    assert_broken(&only(&x), "past the end");
    // A length field claiming four gigabytes, at the start of the value.
    let mut x = good.clone();
    x[b + 1..b + 13].copy_from_slice(b"3084FFFFFFFF");
    assert_cant(&only(&x), "malformed");
    // The value deeply nested.
    let mut x = good.clone();
    let deep = "3080".repeat(1000);
    x[b + 1..b + 1 + deep.len()].copy_from_slice(deep.as_bytes());
    assert_cant(&only(&x), "malformed");
}

#[test]
fn too_many_signed_versions_are_not_all_opened() {
    // Signatures that each borrow the real one's value and end at a different `%%EOF`
    // hidden in a stream, so each needs another version of the file opened.
    let good = signed();
    let [_, b, c, _] = last_range(&good);
    let doc = lopdf::Document::load_mem(&good).unwrap();
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let catalog = doc.get_dictionary(root).unwrap();
    let pages = catalog.get(b"Pages").unwrap().as_reference().unwrap();
    let mut fields: Vec<String> = catalog
        .get(b"AcroForm")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Fields")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|f| format!("{} 0 R", f.as_reference().unwrap().0))
        .collect();
    let page = doc.page_iter().next().unwrap();
    let n = 105u32;
    let first = doc.max_id + 1;
    let pad = "%%EOF\n".repeat(n as usize);
    let mut objects = vec![(
        first,
        format!("<< /Length {} >>\nstream\n{pad}\nendstream", pad.len()),
    )];
    let placeholder = |i: u32| 9_000_000_000u64 + u64::from(i);
    for i in 0..n {
        let (sig, field) = (first + 1 + 2 * i, first + 2 + 2 * i);
        objects.push((
            sig,
            format!(
                "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
                 /ByteRange [0 {b} {c} {}] /Contents <00> >>",
                placeholder(i)
            ),
        ));
        objects.push((
            field,
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Fake{i}) /V {sig} 0 R \
                 /Rect [0 0 0 0] /P {} 0 R >>",
                page.0
            ),
        ));
        fields.push(format!("{field} 0 R"));
    }
    objects.push((
        root.0,
        format!(
            "<< /Type /Catalog /Pages {} 0 R /AcroForm << /Fields [{}] /SigFlags 3 >> >>",
            pages.0,
            fields.join(" ")
        ),
    ));
    let refs: Vec<(u32, &[u8])> = objects.iter().map(|(n, b)| (*n, b.as_bytes())).collect();
    let mut x = append_raw(&good, &refs, &[], &[], "");
    let data = x.windows(12).position(|w| w == b"%%EOF\n%%EOF\n").unwrap();
    for i in 0..n {
        let end = data + 6 * i as usize + 5;
        replace_once(
            &mut x,
            placeholder(i).to_string().as_bytes(),
            format!("{:010}", end - c).as_bytes(),
        );
    }
    let r = report(&x);
    assert_eq!(r.signatures.len(), n as usize + 1);
    let limited = r
        .signatures
        .iter()
        .filter(
            |s| matches!(&s.status, SigStatus::CantCheck(w) if w.contains("more signed versions")),
        )
        .count();
    // The real signature's version and 99 others are opened.
    assert_eq!(
        limited,
        n as usize + 1 - 100,
        "{:#?}",
        r.signatures[..3].to_vec()
    );
}

#[test]
fn encrypt_null_is_not_encryption() {
    // `/Encrypt null` in the last trailer (a classic one or a cross-reference stream's
    // dictionary) means not encrypted; such files must open and check. The DSS spoofing
    // sample has it.
    let with_null = |b: &[u8]| {
        let o = match b.windows(7).rposition(|w| w == b"trailer") {
            Some(t) => t + b[t..].windows(2).position(|w| w == b"<<").unwrap() + 2,
            None => b.windows(10).rposition(|w| w == b"/Type/XRef").unwrap() + 10,
        };
        [&b[..o], b"/Encrypt null ".as_slice(), &b[o..]].concat()
    };
    assert!(limarepdf_core::Pdf::from_bytes(&with_null(&base_pdf()), None).is_ok());
    let updated = append_update(&signed(), |inc| {
        let prev = inc.get_prev_documents();
        let page = *prev.get_pages().get(&1).unwrap();
        let mut d = prev.get_object(page).unwrap().as_dict().unwrap().clone();
        d.set("Rotate", 90);
        inc.new_document.set_object(page, Object::Dictionary(d));
    });
    let s = only(&with_null(&updated));
    assert_valid(&s);
    assert!(!s.covers_whole_file);
}

// ---------------------------------------------------------------- third-party samples

#[derive(Debug)]
enum Want {
    Valid,
    Broken(&'static str),
    Cant(&'static str),
}

fn check_sample(path: &std::path::Path, want: &[Want], why: &str) {
    let bytes = std::fs::read(path).unwrap();
    let r = verify(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let got: Vec<&SigStatus> = r.signatures.iter().map(|s| &s.status).collect();
    assert_eq!(got.len(), want.len(), "{} ({why}): {got:?}", path.display());
    for (g, w) in got.iter().zip(want) {
        let ok = match (g, w) {
            (SigStatus::Valid, Want::Valid) => true,
            (SigStatus::Broken(g), Want::Broken(w)) | (SigStatus::CantCheck(g), Want::Cant(w)) => {
                g.contains(w)
            }
            _ => false,
        };
        assert!(ok, "{} ({why}): got {g:?}, want {w:?}", path.display());
    }
}

/// Trusts each timestamp authority in the samples in `dirs` as itself, one at a time, and
/// checks it passes RFC 3161's profile (embedded timestamps and document timestamps).
/// Prints each verdict (`-- --nocapture`) and returns how many authorities there were.
fn sample_authorities_pass(dirs: &[std::path::PathBuf]) -> usize {
    use limarepdf_core::TrustRole;
    let mut files: Vec<std::path::PathBuf> = dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).unwrap())
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "pdf"))
        .collect();
    files.sort();
    let mut seen: Vec<Vec<u8>> = Vec::new();
    let mut refused = Vec::new();
    for path in files {
        let Ok(mut r) = verify(&std::fs::read(&path).unwrap()) else {
            continue;
        };
        for i in 0..r.signatures.len() {
            let s = &r.signatures[i];
            let document = s.kind == SigKind::DocumentTimestamp;
            let authority = if document {
                s.signer.clone()
            } else {
                s.timestamp.as_ref().map(|t| t.authority.clone())
            };
            let Some(a) = authority.filter(|_| s.status == SigStatus::Valid) else {
                continue;
            };
            if seen.contains(&a.der) {
                continue;
            }
            seen.push(a.der.clone());
            let mut list = TrustList::default();
            list.add(&a.der, TrustRole::Signer, None).unwrap();
            r.apply_trust(&list);
            let s = &r.signatures[i];
            let verdict = if document {
                s.trust.clone()
            } else {
                s.timestamp.as_ref().and_then(|t| t.trust.clone())
            };
            let name = path.file_name().unwrap().to_string_lossy();
            println!("{name} #{}: \"{}\": {verdict:?}", i + 1, a.display_name());
            if !verdict
                .as_ref()
                .is_some_and(limarepdf_core::Trust::is_trusted)
            {
                refused.push(format!("{name} #{}: {verdict:?}", i + 1));
            }
        }
    }
    assert!(refused.is_empty(), "{refused:#?}");
    seen.len()
}

/// What changed after a signature, as expected in a sample.
#[derive(Debug)]
enum Chg {
    Nothing,
    Allowed,
    /// Refused, with part of the refused kind's name.
    Refused(&'static str),
}

/// Checks the changes after each signature: `Nothing` for every signature unless the
/// file is listed in `table`.
fn check_changes(path: &std::path::Path, table: &[(&str, &[Chg], &str)]) {
    let r = report(&std::fs::read(path).unwrap());
    let name = path.file_name().unwrap().to_str().unwrap();
    let listed = table.iter().find(|(f, _, _)| *f == name);
    for (i, s) in r.signatures.iter().enumerate() {
        let want = listed.map_or(&Chg::Nothing, |(_, w, _)| &w[i]);
        let refused: Vec<String> = s
            .changes
            .iter()
            .filter(|c| !c.allowed())
            .map(|c| format!("{:?}", c.kind))
            .collect();
        let ok = match want {
            Chg::Nothing => s.changes.is_empty(),
            Chg::Allowed => !s.changes.is_empty() && refused.is_empty(),
            Chg::Refused(k) => refused.iter().any(|r| r.contains(k)),
        };
        assert!(
            ok,
            "{name} signature {}: want {want:?}, got {:#?}",
            i + 1,
            s.changes
        );
    }
}

#[test]
fn pyhanko_and_node_signpdf_samples() {
    use Want::*;
    let dir = data_dir();
    let samples: &[(&str, &[Want], &str)] = &[
        (
            "pyhanko/certified-with-indirect-refs-in-dir.pdf",
            &[Valid],
            "certification",
        ),
        (
            "pyhanko/minimal-two-fields-signed-twice.pdf",
            &[Valid, Valid],
            "two signatures",
        ),
        (
            "pyhanko/one-byterange.pdf",
            &[Broken("four whole numbers")],
            "one range only",
        ),
        (
            "pyhanko/pades-lta-dss-indirect-arrs-test.pdf",
            &[Valid, Valid],
            "PAdES and a document timestamp",
        ),
        (
            "pyhanko/pades-with-old-style-signing-cert-attr.pdf",
            &[Valid],
            "ESS signing certificate v1",
        ),
        // pyHanko refuses it too ("detached ... encapsulated"); pdfsig accepts it.
        (
            "pyhanko/pdf-sig-with-econtent.pdf",
            &[Broken("content other than this document")],
            "content in a detached signature",
        ),
        // pdfsig accepts these three; pyHanko and LimarePDF refuse the coverage.
        (
            "pyhanko/signature-gap-too-big.pdf",
            &[Broken("something other than the signature value")],
            "gap too big",
        ),
        (
            "pyhanko/tail-uncovered.pdf",
            &[Broken("doesn't end where a version")],
            "unsigned tail",
        ),
        (
            "pyhanko/weird-byterange.pdf",
            &[Broken("something other than the signature value")],
            "weird range",
        ),
        (
            "pyhanko/sig-no-signed-attrs.pdf",
            &[Valid],
            "no signed attributes",
        ),
        // pdfsig calls this invalid; it can't find signers named by key identifier.
        (
            "pyhanko/sig-with-ski-sid.pdf",
            &[Valid],
            "signer by key identifier",
        ),
        (
            "node-signpdf/signed.pdf",
            &[Valid],
            "signed attributes not in DER order",
        ),
        (
            "node-signpdf/incrementally_signed.pdf",
            &[Valid],
            "signed in an appended revision",
        ),
    ];
    // Changes after signing; every other signature has none.
    let changes: &[(&str, &[Chg], &str)] = &[
        (
            "minimal-two-fields-signed-twice.pdf",
            &[Chg::Allowed, Chg::Nothing],
            "Acrobat Reader signs the second field, locking its widget",
        ),
        (
            "pades-lta-dss-indirect-arrs-test.pdf",
            &[Chg::Allowed, Chg::Allowed],
            "document timestamp, then validation data",
        ),
    ];
    for (file, want, why) in samples {
        check_sample(&dir.join(file), want, why);
        check_changes(&dir.join(file), changes);
    }
    let r = report(
        &std::fs::read(dir.join("pyhanko/certified-with-indirect-refs-in-dir.pdf")).unwrap(),
    );
    assert!(r.certification().is_some());
    let r =
        report(&std::fs::read(dir.join("pyhanko/pades-lta-dss-indirect-arrs-test.pdf")).unwrap());
    assert_eq!(r.signatures[1].kind, SigKind::DocumentTimestamp);
    let n = sample_authorities_pass(&[dir.join("pyhanko"), dir.join("node-signpdf")]);
    assert!(n > 0);
}

/// The EU DSS samples: `sh tools/fetch-dss-samples.sh`, then
/// `cargo test -p limarepdf-core --test all -- --ignored signatures::dss`.
#[test]
#[ignore]
fn dss_samples() {
    use Want::*;
    let dir = data_dir().join("dss");
    assert!(
        dir.join("pades-bes.pdf").exists(),
        "run sh tools/fetch-dss-samples.sh first"
    );
    let samples: &[(&str, &[Want], &str)] = &[
        (
            "adbe_crl_signed.pdf",
            &[Valid, Valid, Valid],
            "Adobe-style, embedded CRLs",
        ),
        (
            "adbe_ocsp_signed.pdf",
            &[Valid],
            "Adobe-style, embedded OCSP",
        ),
        (
            "BadEncodedCMS.pdf",
            &[Cant("can't be read")],
            "certificate not DER-encoded",
        ),
        ("certified-changes-permitted.pdf", &[Valid], "certified"),
        ("certified-no-change-permitted.pdf", &[Valid], "certified"),
        (
            "doc-firmado.pdf",
            &[Valid, Valid],
            "signature and document timestamp",
        ),
        // pdfsig calls it invalid.
        (
            "fieldmdp-include.pdf",
            &[Valid],
            "certified with field locks",
        ),
        (
            "hello_signed_INCSAVE_signed.pdf",
            &[Valid, Valid],
            "two signatures",
        ),
        (
            "hello_signed_INCSAVE_signed_EDITED.pdf",
            &[Valid, Broken("added after the version")],
            "copied signature",
        ),
        // Shadow hide: the version it signs holds a metadata stream (object 6) whose
        // /Length runs past its endstream, so Poppler reads it on past where LimarePDF's
        // library ends it, and the signature can't be checked (since 475c32c).
        (
            "hide.pdf",
            &[Cant("this signature covers differently")],
            "shadow hide",
        ),
        // Shadow and incremental attacks: crypto intact; stage 3 judges the changes.
        ("replace.pdf", &[Valid], "shadow replace"),
        (
            "modified_after_signature.pdf",
            &[Valid],
            "changed afterwards",
        ),
        (
            "pdf-signed-added-page.pdf",
            &[Valid],
            "page added afterwards",
        ),
        (
            "pades-alter-signature-appearance-modify-stream.pdf",
            &[Valid, Valid],
            "appearance changed",
        ),
        ("pades-signed-annot-added.pdf", &[Valid], "comment added"),
        (
            "malformed-rsa-digestinfo.pdf",
            &[Broken("doesn't match")],
            "malformed DigestInfo",
        ),
        // The document timestamp covers the whole file, whose last two revisions point at
        // cross-references that aren't there, so it opens only repaired (DSS repairs it too and
        // calls all six valid).
        (
            "pades-5-signatures-and-1-document-timestamp.pdf",
            &[Valid, Valid, Valid, Valid, Valid, Cant("rebuilt it")],
            "six",
        ),
        (
            "pades-bes-no-certificates.pdf",
            &[Cant("isn't in the signature")],
            "no certificate",
        ),
        ("pades-bes.pdf", &[Valid], "PAdES"),
        // DSS: valid, but not ETSI-conformant (the content is held in the signature).
        ("pades-enveloping-cms.pdf", &[Valid], "enveloping"),
        (
            "pades-enveloping-other-pdf.pdf",
            &[Valid, Valid],
            "another PDF held",
        ),
        (
            "pades-signed-filled-form.pdf",
            &[Valid],
            "form filled afterwards",
        ),
        (
            "pades-spoofing-replaced-reason.pdf",
            &[Valid],
            "reason replaced afterwards",
        ),
        (
            "pades-unsupported-signature-algorithm.pdf",
            &[Cant("signature algorithm")],
            "curve as algorithm",
        ),
        (
            "pdf-byterange-overlap.pdf",
            &[Valid, Broken("something other than the signature value")],
            "overlap",
        ),
        // pdfsig accepts it.
        (
            "pdf-double-signer-info.pdf",
            &[Cant("2 signers")],
            "two signers",
        ),
        (
            "pdf-eof.pdf",
            &[Broken("past the end")],
            "range past the end",
        ),
        (
            "pdf-signed-corrupted.pdf",
            &[Broken("past the end")],
            "truncated",
        ),
        ("pdf-signed-original.pdf", &[Valid], "plain"),
        (
            "pdf-signed-out-of-byteRange.pdf",
            &[Broken("past the end")],
            "range outside",
        ),
        (
            "pdf-spoofing-attack.pdf",
            &[Broken("added after the version")],
            "copied signature, /Encrypt null",
        ),
        (
            "pkcs7-no-message-digest.pdf",
            &[Valid],
            "no signed attributes",
        ),
        ("pkcs7.pdf", &[Valid], "adbe.pkcs7.detached"),
        ("pkcs7_sha1.pdf", &[Valid, Valid], "adbe.pkcs7.sha1"),
        (
            "Signature-P-IT_ADO-1 (HASH_FAILURE) (ECDSA).pdf",
            &[Valid],
            "ECDSA (DSS: valid)",
        ),
        ("Signature-P-PK7-2.pdf", &[Valid], "PKCS#7"),
        (
            "signature-referenced-from-multiple-fields.pdf",
            &[Valid],
            "shared",
        ),
        // Brainpool, not supported (nor by pdfsig).
        (
            "TeleSec_PKS_eIDAS_QES_CA_1-baseline-b.pdf",
            &[Cant("elliptic curve")],
            "brainpool",
        ),
        (
            "wrong-digest-algo.pdf",
            &[Valid, Valid, Valid, Valid],
            "signature OID as digest",
        ),
    ];
    use Chg::{Allowed as A, Nothing as N, Refused as R};
    let changes: &[(&str, &[Chg], &str)] = &[
        (
            "adbe_crl_signed.pdf",
            &[A, A, N],
            "timestamps, validation data",
        ),
        (
            "doc-firmado.pdf",
            &[A, N],
            "timestamp, validation data, form fonts",
        ),
        (
            "hello_signed_INCSAVE_signed.pdf",
            &[A, N],
            "second signature",
        ),
        // The added signature is the copied one, reported broken on its own.
        (
            "hello_signed_INCSAVE_signed_EDITED.pdf",
            &[A, N],
            "second signature",
        ),
        // Shadow hide's changes aren't judged: its signature can't be checked (above).
        ("hide.pdf", &[N], "shadow hide"),
        // An appended object no reader can parse (-1.#INF).
        (
            "modified_after_signature.pdf",
            &[R("Malformed")],
            "unreadable object",
        ),
        // The last two revisions' /Prev point where no cross-reference is; DSS (PDFBox)
        // repairs the file and calls all six valid.
        (
            "pades-5-signatures-and-1-document-timestamp.pdf",
            &[
                R("Malformed"),
                R("Malformed"),
                R("Malformed"),
                R("Malformed"),
                R("Malformed"),
                N,
            ],
            "broken revision chain",
        ),
        (
            "pades-alter-signature-appearance-modify-stream.pdf",
            &[R("SignatureChanged"), R("SignatureChanged")],
            "appearance changed",
        ),
        ("pades-enveloping-other-pdf.pdf", &[A, N], "timestamp"),
        ("pades-signed-annot-added.pdf", &[A], "Acrobat comment"),
        (
            "pades-signed-filled-form.pdf",
            &[A],
            "form filled, Reader rights kept",
        ),
        (
            "pades-spoofing-replaced-reason.pdf",
            &[R("SignatureChanged")],
            "reason replaced",
        ),
        ("pdf-byterange-overlap.pdf", &[A, N], "second signature"),
        (
            "pdf-signed-added-page.pdf",
            &[R("PagesChanged")],
            "page added",
        ),
        ("pkcs7_sha1.pdf", &[A, N], "iText adds a signature"),
        // Shadow replace: a text field missing from the form's field list.
        ("replace.pdf", &[R("AnnotationChanged")], "shadow replace"),
        ("wrong-digest-algo.pdf", &[A, A, A, N], "timestamps"),
    ];
    for (file, want, why) in samples {
        check_sample(&dir.join(file), want, why);
        check_changes(&dir.join(file), changes);
    }
    // Not even openable: lopdf can't parse it.
    assert!(verify(&std::fs::read(dir.join("malformed-pades.pdf")).unwrap()).is_err());
    let warn = |file: &str| -> Vec<SigWarning> {
        let r = report(&std::fs::read(dir.join(file)).unwrap());
        r.signatures.into_iter().flat_map(|s| s.warnings).collect()
    };
    assert!(warn("pades-spoofing-replaced-reason.pdf")
        .contains(&SigWarning::DetailsChangedAfterSigning));
    assert!(
        warn("signature-referenced-from-multiple-fields.pdf").contains(&SigWarning::SharedByFields)
    );
    assert!(
        warn("pades-signed-filled-form.pdf").contains(&SigWarning::CertificateNotValidAtSigning)
    );
    // Embedded timestamps signed with SHA-1; the first's signature itself uses SHA-256.
    for (file, weak) in [
        ("certified-no-change-permitted.pdf", false),
        ("pkcs7_sha1.pdf", true),
        ("wrong-digest-algo.pdf", true),
    ] {
        let w = warn(file);
        assert!(
            w.contains(&SigWarning::WeakTimestampDigest("SHA-1")),
            "{file}: {w:?}"
        );
        assert_eq!(
            w.contains(&SigWarning::WeakDigest("SHA-1")),
            weak,
            "{file}: {w:?}"
        );
    }
    let r = report(&std::fs::read(dir.join("fieldmdp-include.pdf")).unwrap());
    assert!(r.signatures[0].locks.is_some() || r.certification().is_some());
    assert!(sample_authorities_pass(&[dir]) > 0);
}

// ---------------------------------------------------------------- cross-checks

/// The length of the DER element at the start of `b` (a short or long definite length).
fn der_len(b: &[u8]) -> usize {
    match b[1] {
        n if n < 0x80 => 2 + usize::from(n),
        n => {
            let k = usize::from(n & 0x7f);
            2 + k
                + b[2..2 + k]
                    .iter()
                    .fold(0, |a, &x| (a << 8) | usize::from(x))
        }
    }
}

/// LimarePDF's verdicts on its test files against poppler's pdfsig and OpenSSL, where they can
/// judge: `cargo test -p limarepdf-core --test all -- --ignored signatures::cross_check`.
#[test]
#[ignore]
fn cross_check_with_pdfsig_and_openssl() {
    let dir = tool::Scratch::new("sig-cross");
    let mut changed = signed();
    replace_once(&mut changed, b"(Testing)", b"(Tasting)");
    let files: Vec<(&str, Vec<u8>, &str)> = vec![
        ("rsa3072.pdf", signed(), "Signature is Valid."),
        (
            "p256.pdf",
            sign(&base_pdf(), &id("p256"), &Field::default(), &Cms::default()),
            "Signature is Valid.",
        ),
        (
            "p384.pdf",
            sign(
                &base_pdf(),
                &id("p384"),
                &Field::default(),
                &Cms {
                    hash: Hash::Sha384,
                    ..Cms::default()
                },
            ),
            "Signature is Valid.",
        ),
        (
            "pss.pdf",
            sign(
                &base_pdf(),
                &id("rsa3072"),
                &Field::default(),
                &Cms {
                    pss: true,
                    ..Cms::default()
                },
            ),
            "Signature is Valid.",
        ),
        (
            "unsorted.pdf",
            sign(
                &base_pdf(),
                &id("rsa2048"),
                &Field::default(),
                &Cms {
                    unsorted: true,
                    ..Cms::default()
                },
            ),
            "Signature is Valid.",
        ),
        ("changed.pdf", changed, "Digest Mismatch."),
        (
            "corrupt.pdf",
            sign(
                &base_pdf(),
                &id("rsa2048"),
                &Field::default(),
                &Cms {
                    corrupt: true,
                    ..Cms::default()
                },
            ),
            "Signature is Invalid.",
        ),
    ];
    for (name, bytes, pdfsig_says) in &files {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let out = tool::output(std::process::Command::new("pdfsig").arg(&path))
            .expect("pdfsig installed");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains(pdfsig_says), "{name}: pdfsig said {text}");
        let limarepdf_valid = report(bytes).all_valid();
        assert_eq!(
            limarepdf_valid,
            *pdfsig_says == "Signature is Valid.",
            "{name}"
        );
        assert_eq!(
            openssl_accepts(dir.path(), bytes),
            limarepdf_valid,
            "{name}: openssl and LimarePDF disagree"
        );
    }
}

/// What pdfsig and OpenSSL make of signatures made with another digest than they name, beside
/// LimarePDF's verdict. Only reported, as the standards decide these, not the other tools:
/// `cargo test -p limarepdf-core --test all -- --ignored --nocapture
/// signatures::cross_check_mixed`.
#[test]
#[ignore]
fn cross_check_mixed_digests_with_pdfsig_and_openssl() {
    let dir = tool::Scratch::new("sig-mixed-digests");
    let (s256, s1) = (Hash::Sha256, Hash::Sha1);
    let token = StampDigests {
        sig: Some(s1),
        ..StampDigests::default()
    };
    let files: Vec<(&str, Vec<u8>, bool)> = vec![
        (
            "rsa-attrs.pdf",
            mixed_pdf("rsa3072", s256, s1, true, false),
            false,
        ),
        (
            "rsa-attrs-reverse.pdf",
            mixed_pdf("rsa3072", s1, s256, true, false),
            false,
        ),
        (
            "pss-attrs.pdf",
            mixed_pdf("rsa3072", s256, s1, true, true),
            false,
        ),
        (
            "p256-attrs.pdf",
            mixed_pdf("p256", s256, s1, true, false),
            false,
        ),
        (
            "p256-no-attrs.pdf",
            mixed_pdf("p256", s256, s1, false, false),
            false,
        ),
        (
            "rsa-no-attrs.pdf",
            mixed_pdf("rsa3072", s256, s1, false, false),
            false,
        ),
        (
            "timestamp-token.pdf",
            sign_with(&base_pdf(), &timestamp_field(), |r| {
                timestamp_token_with(&tsa(), r, "20260601130000Z", token, Vec::new())
            }),
            false,
        ),
    ];
    for (name, bytes, valid) in &files {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let s = only(bytes);
        assert_eq!(
            s.status == SigStatus::Valid,
            *valid,
            "{name}: {:?}",
            s.status
        );
        let out = tool::output(std::process::Command::new("pdfsig").arg(&path))
            .expect("pdfsig installed");
        let text = String::from_utf8_lossy(&out.stdout);
        let pdfsig = text
            .lines()
            .find(|l| l.contains("Signature Validation:"))
            .map_or("(no verdict)", str::trim);
        // A document timestamp holds its content, so it isn't checked against the ranges.
        let openssl = match s.kind {
            SigKind::DocumentTimestamp => "not checked",
            _ if openssl_accepts(dir.path(), bytes) => "accepts",
            _ => "refuses",
        };
        println!(
            "{name}: LimarePDF {:?}; pdfsig {pdfsig}; OpenSSL {openssl}",
            s.status
        );
    }
}

/// Whether OpenSSL accepts the CMS of the last signature in `bytes` over its signed
/// ranges, without judging trust (`-noverify`). Works in `dir`.
fn openssl_accepts(dir: &std::path::Path, bytes: &[u8]) -> bool {
    let [_, b, c, d] = last_range(bytes);
    let hex = &bytes[b + 1..c - 1];
    let raw: Vec<u8> = hex
        .chunks(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect();
    std::fs::write(dir.join("sig.der"), &raw[..der_len(&raw)]).unwrap();
    std::fs::write(
        dir.join("data.bin"),
        [&bytes[..b], &bytes[c..c + d]].concat(),
    )
    .unwrap();
    tool::output(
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
    .success()
}

/// The RSA-PSS-only key cases against OpenSSL's check of the same CMS, which applies the
/// key's limits: `cargo test -p limarepdf-core --test all -- --ignored signatures::cross_check`.
#[test]
#[ignore]
fn cross_check_rsa_pss_keys_with_openssl() {
    let dir = tool::Scratch::new("pss-cross");
    // Left out because LimarePDF is stricter by design: OpenSSL 3.6 ignores the key's
    // trailer field, which RFC 4055 allows only to be 1.
    let stricter = ["pss_unknown_trailer"];
    for (name, pdf, _) in pss_cases() {
        if stricter.contains(&name) {
            continue;
        }
        assert_eq!(
            openssl_accepts(dir.path(), &pdf),
            report(&pdf).all_valid(),
            "{name}: openssl and LimarePDF disagree"
        );
    }
}
