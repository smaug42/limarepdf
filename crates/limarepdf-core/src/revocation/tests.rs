//! The rules, on answers the stand-in authorities make (`revocation_seam.rs`): a root,
//! an intermediate and Alice's certificate (serial 1001), checked at 2026-06-01 12:00.
use super::*;
use crate::revocation_seam::{self as seam, at, Ca, Issue, Reply, Role, StandIn};
use RevocationStatus as St;

const AT: &str = "2026-06-01 12:00";
const INTER: &str = "Stand-in Intermediate";

struct Chain {
    root: Ca,
    inter: Ca,
    leaf: Ca,
}

fn chain_with(leaf: Issue) -> Chain {
    let root = Ca::root("Stand-in Root");
    let inter = root.issue(&Issue {
        name: "Stand-in Intermediate".into(),
        role: Role::Authority,
        ..Issue::default()
    });
    let leaf = inter.issue(&leaf);
    Chain { root, inter, leaf }
}

fn chain() -> Chain {
    chain_with(alice())
}

fn alice() -> Issue {
    Issue {
        name: "Alice".into(),
        serial: 1001,
        ..Issue::default()
    }
}

fn cert(c: &Ca) -> Cert {
    Cert::parse(&c.cert()).unwrap()
}

fn pool(found: &[(AnswerKind, Vec<u8>)], certs: &[&Ca]) -> Pool {
    let mut a = Answers::default();
    for (k, raw) in found {
        a.push(*k, raw);
    }
    let certs = certs.iter().map(|c| cert(c)).collect();
    Pool::new(&a, &OnlineAnswers::default(), certs)
}

fn ocsp(raw: Vec<u8>) -> (AnswerKind, Vec<u8>) {
    (AnswerKind::Ocsp, raw)
}

fn crl(raw: Vec<u8>) -> (AnswerKind, Vec<u8>) {
    (AnswerKind::Crl, raw)
}

/// An OCSP answer saying `says` of `c`, issued by `issuer`, made at [`AT`].
fn about(c: &Ca, issuer: &Ca, says: seam::Says) -> seam::Ocsp {
    seam::Ocsp {
        about: vec![(c.cert(), issuer.cert(), says)],
        ..seam::Ocsp::default()
    }
}

/// What `found` says of Alice at [`AT`], which a trusted timestamp gives.
fn alice_status(ch: &Chain, found: &[(AnswerKind, Vec<u8>)]) -> RevocationStatus {
    pool(found, &[]).status(&cert(&ch.leaf), &cert(&ch.inter), at(AT), true, 0)
}

#[track_caller]
fn not_checked(s: &RevocationStatus, part: &str) {
    match s {
        St::NotChecked(why) => assert!(why.contains(part), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[track_caller]
fn good(s: &RevocationStatus, kind: AnswerKind, by: &str) -> AnswerInfo {
    match s {
        St::Good(a) if a.kind == kind && a.by == by => a.clone(),
        other => panic!("{other:?}"),
    }
}

/// An OCSP answer from the issuer counts, however it names itself and however it is
/// stored; one about another certificate, or that doesn't know it, doesn't.
#[test]
fn ocsp_answers_from_the_issuer() {
    let ch = chain();
    let says = |s| about(&ch.leaf, &ch.inter, s);
    let answer = good(
        &alice_status(&ch, &[ocsp(ch.inter.ocsp(&says(seam::Says::Good)))]),
        AnswerKind::Ocsp,
        "Stand-in Intermediate",
    );
    assert_eq!((answer.made, answer.online), (at(AT), false));
    for o in [
        seam::Ocsp {
            by_key: true,
            ..says(seam::Says::Good)
        },
        seam::Ocsp {
            bare: true,
            ..says(seam::Says::Good)
        },
    ] {
        let s = alice_status(&ch, &[ocsp(ch.inter.ocsp(&o))]);
        good(&s, AnswerKind::Ocsp, "Stand-in Intermediate");
    }
    let unknown = ch.inter.ocsp(&says(seam::Says::Unknown));
    not_checked(&alice_status(&ch, &[ocsp(unknown)]), "doesn't know it");
    // Bob's certificate, and one with Alice's serial number from another issuer.
    let bob = ch.inter.issue(&Issue {
        name: "Bob".into(),
        serial: 1002,
        ..Issue::default()
    });
    let other = ch.root.issue(&alice());
    for (c, issuer) in [(&bob, &ch.inter), (&other, &ch.root)] {
        let o = issuer.ocsp(&about(c, issuer, seam::Says::Good));
        not_checked(&alice_status(&ch, &[ocsp(o)]), NO_ANSWER);
    }
    not_checked(&alice_status(&ch, &[]), NO_ANSWER);
    let junk = ocsp(b"not an answer".to_vec());
    not_checked(&alice_status(&ch, &[junk]), NO_ANSWER);
}

/// Withdrawn at or before the time checked, it is withdrawn; after it, only when a
/// trusted timestamp gives the time. The earliest withdrawal counts, from either kind
/// of answer, over any answer saying it wasn't.
#[test]
fn withdrawn_before_or_after() {
    let ch = chain();
    let revoked = |on: &str, reason| {
        let o = seam::Ocsp {
            produced: at("2026-06-05 00:00"),
            this_update: at("2026-06-05 00:00"),
            next_update: Some(at("2026-06-12 00:00")),
            ..about(&ch.leaf, &ch.inter, seam::Says::Revoked(at(on), reason))
        };
        ocsp(ch.inter.ocsp(&o))
    };
    for on in ["2026-05-30 00:00", AT] {
        match alice_status(&ch, &[revoked(on, Some(1))]) {
            St::Revoked(r) => {
                assert_eq!((r.on, r.reason), (at(on), Some("its key was compromised")));
                assert_eq!(r.answer.kind, AnswerKind::Ocsp);
            }
            other => panic!("{other:?}"),
        }
    }
    let after = revoked("2026-06-02 00:00", None);
    let cert_of = |c: &Ca| cert(c);
    let status = |found: &[(AnswerKind, Vec<u8>)], proven| {
        pool(found, &[]).status(&cert_of(&ch.leaf), &cert_of(&ch.inter), at(AT), proven, 0)
    };
    match status(std::slice::from_ref(&after), true) {
        St::RevokedAfter(r) => assert_eq!((r.on, r.reason), (at("2026-06-02 00:00"), None)),
        other => panic!("{other:?}"),
    }
    let unproven = status(std::slice::from_ref(&after), false);
    assert!(matches!(unproven, St::Revoked(_)), "{unproven:?}");
    // A list saying it wasn't withdrawn loses to an answer saying it was; the earlier of
    // two withdrawals counts.
    let list = crl(ch.inter.crl(&seam::Crl::default()));
    let earlier = crl(ch.inter.crl(&seam::Crl {
        revoked: vec![(1001, at("2026-05-20 00:00"), Some(4))],
        ..seam::Crl::default()
    }));
    match status(&[list, after, earlier], true) {
        St::Revoked(r) => {
            assert_eq!(r.on, at("2026-05-20 00:00"));
            assert_eq!(r.reason, Some("it was replaced"));
            assert_eq!(r.answer.kind, AnswerKind::Crl);
        }
        other => panic!("{other:?}"),
    }
}

/// The check of a chain covers each certificate but the trusted authority's, and says
/// why the signer can't be trusted when one was withdrawn too early.
#[test]
fn chains_are_checked_up_to_the_authority() {
    let ch = chain();
    let trust = Trust::Authority {
        label: "Stand-in Root".into(),
        chain: vec![ch.leaf.info(), ch.inter.info(), ch.root.info()],
    };
    let good_leaf = ch.inter.ocsp(&about(&ch.leaf, &ch.inter, seam::Says::Good));
    let p = pool(&[ocsp(good_leaf)], &[]);
    let check = check_chain(&p, &trust, Some(at(AT)), Utc::now()).unwrap();
    assert_eq!((check.at, check.proven), (at(AT), true));
    let names: Vec<&str> = check.certs.iter().map(|c| c.cert.display_name()).collect();
    assert_eq!(names, ["Alice", "Stand-in Intermediate"]);
    good(&check.certs[0].status, AnswerKind::Ocsp, INTER);
    not_checked(&check.certs[1].status, NO_ANSWER);
    assert_eq!((check.withdrawn(), check.failure()), (None, None));

    let revoked = ch.inter.crl(&seam::Crl {
        revoked: vec![(1001, at("2026-05-30 00:00"), Some(1))],
        ..seam::Crl::default()
    });
    let p = pool(&[crl(revoked)], &[]);
    let check = check_chain(&p, &trust, Some(at(AT)), Utc::now()).unwrap();
    assert_eq!(
        check.failure().unwrap(),
        "the certificate of \"Alice\" was withdrawn by its issuer on 2026-05-30 00:00 UTC (its \
             key was compromised), before the time a trusted timestamp gives"
    );
    let now = at("2026-12-01 00:00");
    let check = check_chain(&p, &trust, None, now).unwrap();
    assert_eq!((check.at, check.proven), (now, false));
    let why = "and no trusted timestamp shows it was signed before that";
    assert!(check.failure().unwrap().ends_with(why));

    let signer = Trust::Signer {
        label: "Alice".into(),
    };
    let check = check_chain(&p, &signer, None, now).unwrap();
    assert!(check.certs.is_empty());
    let unknown = Trust::Unknown("no".into());
    assert_eq!(check_chain(&p, &unknown, None, now), None);
}

/// An OCSP responder counts only when the issuer authorised it, its certificate valid and
/// itself not withdrawn, unless it says it needs no check.
#[test]
fn responders_the_issuer_authorised() {
    let ch = chain();
    let responder = |i: &Issue| {
        ch.inter.issue(&Issue {
            name: "Stand-in Responder".into(),
            serial: 7,
            role: Role::Responder,
            ..i.clone()
        })
    };
    let checked = responder(&Issue::default());
    let unchecked = responder(&Issue {
        no_check: true,
        ..Issue::default()
    });
    let signed_by = |r: &Ca, carry: bool| {
        let o = seam::Ocsp {
            carry: if carry { vec![r.cert()] } else { Vec::new() },
            ..about(&ch.leaf, &ch.inter, seam::Says::Good)
        };
        ocsp(r.ocsp(&o))
    };
    let status = |found: &[(AnswerKind, Vec<u8>)], certs: &[&Ca]| {
        pool(found, certs).status(&cert(&ch.leaf), &cert(&ch.inter), at(AT), true, 0)
    };
    let by_responder = |s| good(&s, AnswerKind::Ocsp, "Stand-in Responder");
    by_responder(status(&[signed_by(&unchecked, true)], &[]));
    by_responder(status(&[signed_by(&unchecked, false)], &[&unchecked]));
    not_checked(
        &status(&[signed_by(&unchecked, false)], &[]),
        "responder's certificate isn't in it",
    );
    // Its own certificate needs an answer, from the issuer.
    not_checked(
        &status(&[signed_by(&checked, true)], &[]),
        "own certificate couldn't be checked",
    );
    let on_responder = |says| ocsp(ch.inter.ocsp(&about(&checked, &ch.inter, says)));
    let fine = [signed_by(&checked, true), on_responder(seam::Says::Good)];
    good(&status(&fine, &[]), AnswerKind::Ocsp, "Stand-in Responder");
    let withdrawn = seam::Says::Revoked(at("2026-05-01 00:00"), None);
    let found = [signed_by(&checked, true), on_responder(withdrawn)];
    not_checked(&status(&found, &[]), "certificate was withdrawn");
    // An answer about the responder from itself, or from another responder, doesn't do.
    let about_itself = seam::Ocsp {
        carry: vec![checked.cert()],
        ..about(&checked, &ch.inter, seam::Says::Good)
    };
    let found = [signed_by(&checked, true), ocsp(checked.ocsp(&about_itself))];
    not_checked(&status(&found, &[]), "own certificate couldn't be checked");
    // Not allowed to answer: no OCSP signing, issued by another authority, or not valid
    // when it answered.
    let not_one = ch.inter.issue(&Issue {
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
    for r in [&not_one, &elsewhere] {
        not_checked(
            &status(&[signed_by(r, true)], &[]),
            "a responder its issuer didn't authorise",
        );
    }
    let expired = responder(&Issue {
        no_check: true,
        to: at("2026-05-01 00:00"),
        ..Issue::default()
    });
    not_checked(
        &status(&[signed_by(&expired, true)], &[]),
        "wasn't valid when it was made",
    );
}

/// An answer saying a certificate wasn't withdrawn counts when it was current at the time
/// checked, or made after it while the certificate was in date; the best is a current
/// one, the latest made, else the one made soonest after.
#[test]
fn current_and_later_answers() {
    let ch = chain_with(Issue {
        to: at("2026-06-10 00:00"),
        ..alice()
    });
    let made = |this: &str, next: Option<&str>| {
        let o = seam::Ocsp {
            produced: at(this),
            this_update: at(this),
            next_update: next.map(at),
            ..about(&ch.leaf, &ch.inter, seam::Says::Good)
        };
        ocsp(ch.inter.ocsp(&o))
    };
    let said = |this: &str, next: Option<&str>| alice_status(&ch, &[made(this, next)]);
    let stale = made("2026-05-01 00:00", Some("2026-05-08 00:00"));
    let s = alice_status(&ch, std::slice::from_ref(&stale));
    not_checked(&s, "had run out by the time a trusted timestamp gives");
    let s = pool(&[stale], &[]).status(&cert(&ch.leaf), &cert(&ch.inter), at(AT), false, 0);
    let why = "no trusted timestamp shows it was signed while they were current";
    not_checked(&s, why);
    not_checked(&said("2026-05-01 00:00", None), "run out");
    // Made after the time checked: while Alice's certificate was in date, it counts.
    let made_at = |s: &St| good(s, AnswerKind::Ocsp, INTER).made;
    let s = said("2026-06-03 00:00", None);
    assert_eq!(made_at(&s), at("2026-06-03 00:00"));
    not_checked(&said("2026-06-20 00:00", None), "run out");
    // One that gives no next update is current for a day after it was made (newer
    // information is there all the time, RFC 6960 4.2.2.1), with no trusted timestamp too;
    // more than a day before, it has run out.
    let fresh = made("2026-05-31 18:00", None);
    let s = alice_status(&ch, std::slice::from_ref(&fresh));
    assert_eq!(made_at(&s), at("2026-05-31 18:00"));
    let s = pool(&[fresh], &[]).status(&cert(&ch.leaf), &cert(&ch.inter), at(AT), false, 0);
    assert_eq!(made_at(&s), at("2026-05-31 18:00"));
    not_checked(&said("2026-05-31 11:00", None), "run out");
    // Which counts.
    let current = [
        made("2026-05-31 00:00", Some("2026-06-07 00:00")),
        made("2026-06-01 06:00", Some("2026-06-08 00:00")),
    ];
    let later = [
        made("2026-06-05 00:00", None),
        made("2026-06-03 00:00", None),
    ];
    let mixed = [&later[0], &current[0], &current[1], &later[1]];
    let s = alice_status(&ch, &mixed.map(Clone::clone));
    assert_eq!(made_at(&s), at("2026-06-01 06:00"));
    let s = alice_status(&ch, &later);
    assert_eq!(made_at(&s), at("2026-06-03 00:00"));
    // One that runs out before it starts.
    let s = said(AT, Some("2026-05-01 00:00"));
    not_checked(&s, "runs out before it starts");
}

/// Answers that can't be relied on don't count: a broken signature, SHA-1, a critical
/// extension no one knows, a refusal, one made while the issuer wasn't valid.
#[test]
fn ocsp_answers_that_dont_count() {
    let ch = chain();
    let o = |o: seam::Ocsp| alice_status(&ch, &[ocsp(ch.inter.ocsp(&o))]);
    let said = || about(&ch.leaf, &ch.inter, seam::Says::Good);
    // A good answer, changed.
    let good_but = |change: &dyn Fn(&mut seam::Ocsp)| {
        let mut a = said();
        change(&mut a);
        o(a)
    };
    not_checked(&good_but(&|a| a.corrupt = true), "doesn't match");
    not_checked(&good_but(&|a| a.sha1 = true), "SHA-1");
    not_checked(&good_but(&|a| a.critical = true), "critical extension");
    not_checked(&good_but(&|a| a.status = 3), NO_ANSWER);
    let early = seam::Ocsp {
        produced: at("2019-06-01 00:00"),
        ..said()
    };
    not_checked(&o(early), "issuer's certificate wasn't valid");
    // Withdrawn, said with SHA-1: that still counts.
    let withdrawn = seam::Says::Revoked(at("2026-05-01 00:00"), None);
    let revoked = seam::Ocsp {
        sha1: true,
        ..about(&ch.leaf, &ch.inter, withdrawn)
    };
    let s = o(revoked);
    assert!(matches!(s, St::Revoked(_)), "{s:?}");
}

/// A revocation list counts when its issuer signed it whole and it covers the
/// certificate; delta, indirect and partial lists, and ones with critical extensions no one
/// knows, don't.
#[test]
fn revocation_lists() {
    let ch = chain_with(Issue {
        crl: Some("http://crl.example/inter.crl".into()),
        ..alice()
    });
    let l = |l: seam::Crl| alice_status(&ch, &[crl(ch.inter.crl(&l))]);
    let others = seam::Crl {
        revoked: vec![
            (5, at("2026-01-01 00:00"), None),
            (1002, at("2026-02-01 00:00"), Some(1)),
        ],
        ..seam::Crl::default()
    };
    let a = good(&l(others), AnswerKind::Crl, INTER);
    assert_eq!(a.made, at(AT));
    match l(seam::Crl {
        revoked: vec![(1001, at("2026-05-01 00:00"), None)],
        ..seam::Crl::default()
    }) {
        St::Revoked(r) => assert_eq!((r.on, r.reason), (at("2026-05-01 00:00"), None)),
        other => panic!("{other:?}"),
    }
    let scope = |s: &str| seam::Crl {
        scope: Some(s.into()),
        ..seam::Crl::default()
    };
    let s = l(scope("http://crl.example/inter.crl"));
    good(&s, AnswerKind::Crl, INTER);
    not_checked(&l(scope("http://crl.example/other.crl")), NO_ANSWER);
    // A list, changed.
    let list = |change: &dyn Fn(&mut seam::Crl)| {
        let mut c = seam::Crl::default();
        change(&mut c);
        l(c)
    };
    not_checked(&list(&|c| c.delta = true), "delta");
    not_checked(&list(&|c| c.indirect = true), "indirect");
    not_checked(&list(&|c| c.some_reasons = true), "some reasons");
    not_checked(&list(&|c| c.critical = true), "critical extension");
    not_checked(&list(&|c| c.corrupt = true), "doesn't match");
    let s = list(&|c| c.next_update = Some(at("2026-05-01 00:00")));
    not_checked(&s, "runs out before it starts");
    // From another authority, even of the same name.
    let namesake = ch.root.issue(&Issue {
        name: "Stand-in Intermediate".into(),
        role: Role::Authority,
        ..Issue::default()
    });
    for other in [&ch.root, &namesake] {
        let s = alice_status(&ch, &[crl(other.crl(&seam::Crl::default()))]);
        not_checked(&s, NO_ANSWER);
    }
    // An issuer whose key may not sign them.
    let no_crls = ch.root.issue(&Issue {
        name: "Stand-in Intermediate".into(),
        role: Role::AuthorityNoCrls,
        ..Issue::default()
    });
    let leaf = no_crls.issue(&alice());
    let theirs = crl(no_crls.crl(&seam::Crl::default()));
    let s = pool(&[theirs], &[]).status(&cert(&leaf), &cert(&no_crls), at(AT), true, 0);
    not_checked(&s, "doesn't allow its key to sign revocation lists");
}

/// The fuzz target's input is read as the target says, as far as checking goes.
#[test]
fn fuzz_input_is_checked() {
    let ch = chain();
    let answer = ch.inter.ocsp(&about(&ch.leaf, &ch.inter, seam::Says::Good));
    let len = |b: &[u8]| u16::try_from(b.len()).unwrap().to_be_bytes();
    let (c, i) = (ch.leaf.cert(), ch.inter.cert());
    let input = [&len(&c)[..], &c, &len(&i), &i, &answer].concat();
    let said = fuzz_answer(&input).unwrap();
    assert_eq!(said.len(), 2);
    for s in &said {
        good(s, AnswerKind::Ocsp, "Stand-in Intermediate");
    }
    assert_eq!(fuzz_answer(&input[..3]), None);
}

/// A check stops asking by itself once its time is up, saying so, however many servers are
/// left: 64 that never answer would otherwise take half an hour (the user's 2 minutes in
/// all, 2026-12-31).
#[test]
fn a_check_stops_asking_when_its_time_is_up() {
    let silent: Vec<StandIn> = (0..3)
        .map(|_| {
            let s = StandIn::start();
            s.serve("/ocsp", Reply::Silent);
            s
        })
        .collect();
    let start = Instant::now();
    let until = Until::after(Duration::from_millis(1500));
    let mut fetcher = Fetcher::new(Duration::from_secs(1), until, &|| false);
    let got: Vec<String> = (silent.iter())
        .map(|s| fetcher.get(&s.address("/ocsp"), Ask::Ocsp, Some(b"asked".to_vec())))
        .map(|got| got.unwrap_err())
        .collect();
    let took = start.elapsed();
    assert!(took < Duration::from_millis(2300), "{took:?} {got:?}");
    let own = "the OCSP server 127.0.0.1 didn't answer";
    assert!(got[0].starts_with(own), "{}", got[0]);
    let up = "LimarePDF already asked for as long as it does in one check, 2 seconds";
    assert_eq!(got[1..], [up, up]);
    assert!(silent[2].heard().is_empty());
    // As the app says it.
    let words = [ALL, Duration::from_secs(60), Duration::from_millis(900)].map(in_words);
    assert_eq!(words, ["2 minutes", "1 minute", "1 second"]);
}

/// Once the user stops a check (the window's Cancel), no server more is asked.
#[test]
fn a_stopped_check_asks_nothing_more() {
    let server = StandIn::start();
    server.serve("/a.crl", Reply::Body(b"a list".to_vec()));
    let stopped = std::cell::Cell::new(false);
    let stop = || stopped.get();
    let mut fetcher = Fetcher::new(Duration::from_secs(2), Until::after(ALL), &stop);
    let a = fetcher.get(&server.address("/a.crl"), Ask::Crl, None);
    assert_eq!(a.unwrap(), b"a list");
    stopped.set(true);
    let b = fetcher.get(&server.address("/b.crl"), Ask::Crl, None);
    assert_eq!(b.unwrap_err(), "the check was stopped");
    assert_eq!(server.heard().len(), 1);
}

/// Fetching follows no redirect, asks over plain HTTP only, and says why nothing came.
#[test]
fn fetching_says_why_nothing_came() {
    let server = StandIn::start();
    server.serve("/a.crl", Reply::Body(b"a list".to_vec()));
    let elsewhere = "http://elsewhere.example/a.crl";
    server.serve("/moved", Reply::Redirect(elsewhere.into()));
    server.serve("/refused", Reply::Status(500));
    server.serve("/long", Reply::TooLong(MOST_OCSP + 10));
    server.serve("/silent", Reply::Silent);
    let limit = Duration::from_secs(2);
    let get = |path: &str, ask| fetch(&server.address(path), ask, None, limit);
    assert_eq!(get("/a.crl", Ask::Crl).unwrap(), b"a list");
    let posted = fetch(&server.address("/a.crl"), Ask::Ocsp, Some(b"asked"), limit);
    assert_eq!(posted.unwrap(), b"a list");
    let heard = server.heard();
    assert_eq!(heard[0].method, "GET");
    assert_eq!(heard[0].path, "/a.crl");
    assert_eq!(heard[1].method, "POST");
    assert_eq!(heard[1].body, b"asked");
    let why = |r: Fetched| r.unwrap_err();
    assert_eq!(
        why(get("/moved", Ask::Crl)),
        "the CRL server 127.0.0.1 sent LimarePDF to http://elsewhere.example/a.crl, which isn't \
             followed"
    );
    let refused = why(get("/refused", Ask::Ocsp));
    let said = "the OCSP server 127.0.0.1 answered “HTTP/1.1 500";
    assert!(refused.starts_with(said), "{refused}");
    assert!(why(get("/nothing", Ask::Issuer)).contains("404"));
    let long = why(get("/long", Ask::Ocsp));
    assert!(long.contains("the OCSP server 127.0.0.1"), "{long}");
    let silent = why(get("/silent", Ask::Crl));
    assert!(silent.contains("the CRL server 127.0.0.1"), "{silent}");
    let https = why(fetch("https://ocsp.example/", Ask::Ocsp, Some(b""), limit));
    assert!(https.contains("HTTPS"), "{https}");
    let ldap = why(fetch("ldap://ldap.example/cn=CA", Ask::Crl, None, limit));
    assert!(ldap.contains("of a kind LimarePDF doesn't ask"), "{ldap}");
    // What isn't an answer at all.
    let a = server.address("/a.crl");
    assert_eq!(
        answer_problem(&a, Ask::Ocsp, b"junk").unwrap(),
        "the OCSP server 127.0.0.1 sent something that isn't an OCSP answer"
    );
    let busy = chain().inter.ocsp(&seam::Ocsp {
        status: 3,
        ..seam::Ocsp::default()
    });
    assert_eq!(
        answer_problem(&a, Ask::Ocsp, &busy).unwrap(),
        "the OCSP server 127.0.0.1 answered that it is busy, to try later"
    );
    let junk = answer_problem(&a, Ask::Crl, b"junk").unwrap();
    assert!(junk.ends_with("isn't a revocation list"), "{junk}");
}

/// A request names the certificate by its serial number and its issuer's name and key
/// digests, and nothing else.
#[test]
fn requests_say_only_which_certificate() {
    let ch = chain();
    let (leaf, inter) = (cert(&ch.leaf), cert(&ch.inter));
    let r = ocsp_request(&leaf, &inter).unwrap();
    // OCSPRequest { TBSRequest { requestList { Request { CertID } } } }
    let t = Tlv::read_all(&r).unwrap();
    let tbs = t.children().unwrap();
    assert_eq!(tbs.len(), 1);
    let list = tbs[0].children().unwrap();
    assert_eq!(list.len(), 1);
    let requests = list[0].children().unwrap();
    assert_eq!(requests.len(), 1);
    let request = requests[0].children().unwrap();
    assert_eq!(request.len(), 1);
    let id = request[0].children().unwrap();
    assert_eq!(id[3].uint().unwrap(), 1001);
    let name = issuer_name_der(&leaf).unwrap();
    assert_eq!(id[1].octets().unwrap(), DigestAlg::Sha1.hash(&[name]));
    let key = key_bits(&inter);
    assert_eq!(id[2].octets().unwrap(), DigestAlg::Sha1.hash(&[key]));
    // A good answer to it, from the issuer, is about the certificate.
    let answer = ch.inter.ocsp(&about(&ch.leaf, &ch.inter, seam::Says::Good));
    let s = alice_status(&ch, &[ocsp(answer)]);
    good(&s, AnswerKind::Ocsp, INTER);
}
