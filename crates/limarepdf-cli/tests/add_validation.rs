//! `add-validation` (#252), with core's stand-in authorities, servers and timestamp authority
//! on 127.0.0.1 (`revocation_seam`, `timestamp_seam`): the copy holds the answers and a
//! document timestamp, says which signatures check offline, and checks offline with
//! `verify`; when nothing can be added, or no timestamp had, nothing is written and the error
//! says why. Alice signs now, without a timestamp of her own.

use limarepdf_core::revocation_seam::{self as seam, from_now, Ca, Issue, Reply, Role, StandIn};
use limarepdf_core::timestamp_seam::{Answer, StandIn as TsaStandIn};
use limarepdf_core::{sign_document, Pdf, SignPlace, SignRequest, TrustList, TrustRole};
use std::path::{Path, PathBuf};
use std::process::Command;

struct Setup {
    dir: PathBuf,
    server: StandIn,
    inter: Ca,
    leaf: Ca,
}

/// A folder holding `signed.pdf`, Alice's signature under a stand-in root and intermediate,
/// `trust.txt` trusting the root and `nobody.txt` trusting nobody; her certificate names the
/// stand-in's OCSP server, which says she is good, the intermediate's its revocation list.
fn setup(name: &str) -> Setup {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("add_validation")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let server = StandIn::start();
    let root = Ca::root("Stand-in Root");
    let inter = root.issue(&Issue {
        name: "Stand-in Intermediate".into(),
        role: Role::Authority,
        crl: Some(server.address("/root.crl")),
        ..Issue::default()
    });
    let leaf = inter.issue(&Issue {
        name: "Alice".into(),
        serial: 1001,
        ocsp: Some(server.address("/ocsp")),
        ..Issue::default()
    });
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 300.0, 200.0).unwrap();
    let id = leaf.id(&[&inter]);
    let req = SignRequest {
        id: &id,
        place: SignPlace::NewBox {
            page: 0,
            rect: [20.0, 20.0, 200.0, 60.0],
        },
        reason: None,
        location: None,
        certify: None,
        lock_document: false,
        art: None,
        accept_disallowed: false,
        password: None,
        timestamp: None,
    };
    let signed = sign_document(&pdf.to_bytes().unwrap(), None, &req).unwrap();
    std::fs::write(dir.join("signed.pdf"), signed.bytes).unwrap();
    let mut list = TrustList::default();
    list.add(&root.cert(), TrustRole::Authority, None).unwrap();
    list.save(&dir.join("trust.txt")).unwrap();
    TrustList::default().save(&dir.join("nobody.txt")).unwrap();
    let crl = root.crl(&seam::Crl {
        this_update: from_now(-24),
        next_update: Some(from_now(30 * 24)),
        ..seam::Crl::default()
    });
    server.serve("/root.crl", Reply::Body(crl));
    let s = Setup {
        dir,
        server,
        inter,
        leaf,
    };
    s.answer(&s.leaf);
    s
}

impl Setup {
    /// An OCSP answer saying `c`, issued by the intermediate, is good, made an hour ago.
    fn good(&self, c: &Ca) -> Vec<u8> {
        self.inter.ocsp(&seam::Ocsp {
            about: vec![(c.cert(), self.inter.cert(), seam::Says::Good)],
            produced: from_now(-1),
            this_update: from_now(-1),
            next_update: Some(from_now(7 * 24)),
            ..seam::Ocsp::default()
        })
    }

    /// Alice's OCSP server answering about `c` from now on.
    fn answer(&self, c: &Ca) {
        self.server.serve("/ocsp", Reply::Body(self.good(c)));
    }

    /// A stand-in timestamp authority the intermediate issued, its own OCSP server saying
    /// it is good, answering `answers`.
    fn authority(&self, answers: Vec<Answer>) -> TsaStandIn {
        let ca = self.inter.issue(&Issue {
            name: "Stand-in Timestamps".into(),
            serial: 9,
            role: Role::Timestamps,
            ocsp: Some(self.server.address("/tsa-ocsp")),
            ..Issue::default()
        });
        self.server.serve("/tsa-ocsp", Reply::Body(self.good(&ca)));
        TsaStandIn::start_as(answers, ca.id(&[&self.inter]))
    }

    /// The CLI with `args`, in the folder: its exit status and output.
    fn run(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = limarepdf_core::child_seam::output(
            Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"))
                .current_dir(&self.dir)
                .env("HOME", &self.dir)
                .env("XDG_CONFIG_HOME", self.dir.join("config"))
                .args(args),
        )
        .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let errors = String::from_utf8_lossy(&out.stderr);
        (out.status.code(), text + &errors)
    }

    /// `add-validation signed.pdf -o ltv.pdf` with `args`.
    fn add(&self, args: &[&str]) -> (Option<i32>, String) {
        let mut all = vec!["add-validation", "signed.pdf", "-o", "ltv.pdf"];
        all.extend_from_slice(args);
        self.run(&all)
    }
}

/// The answers for Alice's chain and a document timestamp go in, with the timestamp
/// authority's own answers; both signatures are said to check offline, and `verify` finds
/// them answered from the file, Alice's at the time the document timestamp vouches for.
#[test]
fn validation_and_a_timestamp_are_added() {
    let s = setup("added");
    let authority = s.authority(vec![Answer::Grant]);
    let address = authority.address();
    let (code, text) = s.add(&["--trust-file", "trust.txt", "--timestamp", &address]);
    assert_eq!(code, Some(0), "{text}");
    for line in [
        "Added 4 certificates, 2 OCSP answers, 1 revocation list and a document timestamp from \
         127.0.0.1; wrote ltv.pdf.\n",
        " by \"Alice\": checks offline.\n",
        "2. Document timestamp in field \"Timestamp1\" by \"Stand-in Timestamps\": checks \
         offline.\n",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    assert_eq!(authority.requests().len(), 1);

    let check = [
        "verify",
        "ltv.pdf",
        "--trust-file",
        "trust.txt",
        "--require-trusted",
    ];
    let (code, text) = s.run(&check);
    assert_eq!(code, Some(0), "{text}");
    let answered =
        "   Revocation:  Alice: not withdrawn when signed: OCSP answer from Stand-in Intermediate, ";
    assert!(text.contains(answered), "{text}");
    assert!(!text.contains("fetched online"), "{text}");
}

/// What can't be had is said for the signature it leaves unchecked: an OCSP answer about
/// another certificate isn't added.
#[test]
fn what_cant_be_had_is_said() {
    let s = setup("partly");
    let other = Ca::root("Somebody Else");
    s.answer(&other);
    let (code, text) = s.add(&["--trust-file", "trust.txt"]);
    assert_eq!(code, Some(0), "{text}");
    let added = "Added 3 certificates and 1 revocation list; wrote ltv.pdf.\n";
    assert!(text.contains(added), "{text}");
    let why = " by \"Alice\": won't check offline: whether the certificate of \"Alice\" was \
               withdrawn isn't known: ";
    assert!(text.contains(why), "{text}");
}

/// Trusting nobody, there is nothing to add; a timestamp server that refuses leaves nothing
/// added. Either way nothing is written, and the error says why.
#[test]
fn when_nothing_can_be_added_nothing_is_written() {
    let s = setup("nothing");
    let (code, text) = s.add(&["--trust-file", "nobody.txt"]);
    assert_eq!(code, Some(1), "{text}");
    let why = "there's nothing to add (the signature by \"Alice\" in \"Signature1\": ";
    assert!(text.contains(why), "{text}");
    assert!(!s.dir.join("ltv.pdf").exists());

    let refusing = TsaStandIn::start(vec![Answer::Refuse]);
    let address = refusing.address();
    let (code, text) = s.add(&["--trust-file", "trust.txt", "--timestamp", &address]);
    assert_eq!(code, Some(1), "{text}");
    let why = "no timestamp could be had, so no long-term validation was added: the timestamp \
               server 127.0.0.1 refused to give a timestamp";
    assert!(text.contains(why), "{text}");
    assert!(!s.dir.join("ltv.pdf").exists());
}
