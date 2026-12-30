//! `verify` says whether the trusted signers' certificates were withdrawn (#252), from the
//! answers the file holds and, with `--online`, from the servers the certificates name: core's
//! stand-in authorities and server on 127.0.0.1 (`revocation_seam`). Alice signs now, without a
//! timestamp, so her certificates are checked as of now.

use limarepdf_core::revocation_seam::{self as seam, from_now, Ca, Issue, Reply, Role, StandIn};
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
/// and `trust.txt` trusting the root; her certificate names the stand-in's OCSP server, the
/// intermediate's its revocation list, neither answering yet.
fn setup(name: &str) -> Setup {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("verify_revocation")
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
    let crl = root.crl(&seam::Crl {
        this_update: from_now(-24),
        next_update: Some(from_now(30 * 24)),
        ..seam::Crl::default()
    });
    server.serve("/root.crl", Reply::Body(crl));
    Setup {
        dir,
        server,
        inter,
        leaf,
    }
}

impl Setup {
    /// The OCSP server's answer about Alice from now on: `says`, made an hour ago.
    fn answer(&self, says: seam::Says) {
        let o = seam::Ocsp {
            about: vec![(self.leaf.cert(), self.inter.cert(), says)],
            produced: from_now(-1),
            this_update: from_now(-1),
            next_update: Some(from_now(7 * 24)),
            ..seam::Ocsp::default()
        };
        self.server.serve("/ocsp", Reply::Body(self.inter.ocsp(&o)));
    }

    /// `verify signed.pdf --trust-file trust.txt` with `args`: its exit status and output.
    fn verify(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = limarepdf_core::child_seam::output(
            Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"))
                .current_dir(&self.dir)
                .env("HOME", &self.dir)
                .env("XDG_CONFIG_HOME", self.dir.join("config"))
                .args(["verify", "signed.pdf", "--trust-file", "trust.txt"])
                .args(args),
        )
        .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let errors = String::from_utf8_lossy(&out.stderr);
        (out.status.code(), text + &errors)
    }
}

/// Without `--online`, nothing is asked: each certificate is said not to be checked, with
/// the command that would ask.
#[test]
fn without_online_nothing_is_asked() {
    let s = setup("offline");
    s.answer(seam::Says::Good);
    let (code, text) = s.verify(&[]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("   Revocation:  Alice: not checked: no answer for it was found\n")
            && text.contains("Stand-in Intermediate: not checked: no answer for it was found\n"),
        "{text}"
    );
    let ask = "limarepdf-cli verify \"signed.pdf\" --online";
    assert!(text.contains(ask), "{text}");
    assert!(s.server.heard().is_empty());
}

/// `--online` asks Alice's OCSP server and the intermediate's list, and says so; the JSON
/// gives each answer.
#[test]
fn online_the_servers_are_asked() {
    let s = setup("online");
    s.answer(seam::Says::Good);
    let (code, text) = s.verify(&["--online", "--require-trusted"]);
    assert_eq!(code, Some(0), "{text}");
    for line in [
        "   Revocation:  Alice: not withdrawn: OCSP answer from Stand-in Intermediate, ",
        "Stand-in Intermediate: not withdrawn: certificate revocation list from Stand-in Root, ",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    assert_eq!(text.matches(", fetched online\n").count(), 2, "{text}");
    assert!(!text.contains("--online\n"), "{text}");
    let heard = s.server.heard().into_iter().map(|h| (h.method, h.path));
    let heard: Vec<(String, String)> = heard.collect();
    let want = [("POST", "/ocsp"), ("GET", "/root.crl")];
    assert_eq!(heard, want.map(|(m, p)| (m.to_string(), p.to_string())));

    let (code, json) = s.verify(&["--online", "--json"]);
    assert_eq!(code, Some(0), "{json}");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let r = &v["signatures"][0]["revocation"];
    assert_eq!(r["proven"], false);
    let alice = &r["certificates"][0];
    assert_eq!(alice["certificate"]["common_name"], "Alice");
    assert_eq!(alice["status"], "good");
    assert_eq!(alice["source"], "ocsp");
    assert_eq!(alice["by"], "Stand-in Intermediate");
    assert_eq!(alice["online"], true);
    assert_eq!(r["certificates"][1]["source"], "crl");
}

/// Withdrawn, with no trusted timestamp to show it was signed before: the signer isn't
/// trusted, and `--require-trusted` fails.
#[test]
fn a_withdrawn_certificate_isnt_trusted() {
    let s = setup("withdrawn");
    s.answer(seam::Says::Revoked(from_now(-2), Some(1)));
    let (code, text) = s.verify(&["--online", "--require-trusted"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains(
            "   Trust:       NOT TRUSTED: the certificate of \"Alice\" was withdrawn by its issuer on "
        ) && text.contains(
            " (its key was compromised), and no trusted timestamp shows it was signed before that"
        ),
        "{text}"
    );
    let withdrawn = "   Revocation:  Alice: WITHDRAWN on ";
    assert!(text.contains(withdrawn), "{text}");
    let (_, json) = s.verify(&["--online", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let alice = &v["signatures"][0]["revocation"]["certificates"][0];
    assert_eq!(alice["status"], "withdrawn");
    assert_eq!(alice["reason"], "its key was compromised");
    assert_eq!(v["signatures"][0]["trust"]["status"], "failed");
}
