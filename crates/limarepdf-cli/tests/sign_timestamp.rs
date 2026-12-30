//! `sign --timestamp` (#249), with core's stand-in timestamp authority on 127.0.0.1
//! (`timestamp_seam`): the signed copy carries its timestamp and says so; when none can be
//! had nothing is written and the error says why; an https address is refused before
//! anything else is read.

use limarepdf_core::timestamp_seam::{Answer, StandIn};
use limarepdf_core::{verify_signatures, Pdf, SigStatus, TrustList};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn run(dir: &Path, args: &[&str]) -> Output {
    limarepdf_core::child_seam::output(
        Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"))
            .current_dir(dir)
            .env("HOME", dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .args(args),
    )
    .unwrap()
}

/// A folder with a digital ID imported (its password in `pw`) and a one-page `in.pdf`.
fn setup(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sign_timestamp")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p12 = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../limarepdf-core/tests/data/signatures/ids/p256.p12"
    );
    std::fs::copy(p12, dir.join("p256.p12")).unwrap();
    std::fs::write(dir.join("pw"), "mpe-test-password\n").unwrap();
    let import = [
        "id",
        "import",
        "p256.p12",
        "--password-file",
        "pw",
        "--id-folder",
        "ids",
    ];
    assert!(run(&dir, &import).status.success());
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 300.0, 200.0).unwrap();
    std::fs::write(dir.join("in.pdf"), pdf.to_bytes().unwrap()).unwrap();
    dir
}

/// `sign in.pdf -o signed.pdf` in a new box, timestamped by `server`, with `extra`.
fn sign(dir: &Path, server: &str, extra: &[&str]) -> Output {
    let mut args = vec![
        "sign",
        "in.pdf",
        "-o",
        "signed.pdf",
        "--page",
        "1",
        "--rect",
        "20,20,200,60",
        "--id-folder",
        "ids",
        "--timestamp",
        server,
    ];
    args.extend_from_slice(extra);
    run(dir, &args)
}

/// The signature carries the authority's timestamp, checks, and the output says who gave
/// it; the authority was asked once.
#[test]
fn a_signature_is_timestamped_by_the_server_given() {
    let dir = setup("granted");
    let authority = StandIn::start(vec![Answer::Grant]);
    let out = sign(&dir, &authority.address(), &["--password-file", "pw"]);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        said.contains(", with a timestamp from 127.0.0.1; wrote signed.pdf."),
        "{said}"
    );
    let bytes = std::fs::read(dir.join("signed.pdf")).unwrap();
    let rep = verify_signatures(&bytes, None, &TrustList::default()).unwrap();
    let s = &rep.signatures[0];
    assert_eq!(s.status, SigStatus::Valid);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let ts = s.timestamp.as_ref().expect("timestamped");
    assert_eq!(
        ts.authority.display_name(),
        "LimarePDF stand-in timestamp authority"
    );
    assert_eq!(authority.requests().len(), 1);
}

/// When the authority refuses, nothing is written and the error says why; an https address
/// is refused before the ID's password is even asked for.
#[test]
fn without_a_timestamp_nothing_is_signed() {
    let dir = setup("refused");
    let authority = StandIn::start(vec![Answer::Refuse]);
    let out = sign(&dir, &authority.address(), &["--password-file", "pw"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        err.contains(
            "no timestamp could be had, so nothing was signed: the timestamp server 127.0.0.1 \
             refused to give a timestamp: request not accepted"
        ),
        "{err}"
    );
    assert!(!dir.join("signed.pdf").exists());

    let out = sign(&dir, "https://tsa.example/tsr", &[]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(err.contains("plain HTTP only"), "{err}");
    assert!(!dir.join("signed.pdf").exists());
    assert_eq!(authority.requests().len(), 1);
}
