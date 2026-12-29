//! `encrypt`: the permissions password may be left out, and a random one is then written, so
//! the empty password is never the owner's; one given empty with permissions withdrawn is
//! refused, with nothing written.

use limarepdf_core::Pdf;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A one-page PDF at `dir/in.pdf`.
fn make_pdf(dir: &Path) -> PathBuf {
    let path = dir.join("in.pdf");
    let mut p = Pdf::new();
    p.insert_blank(0, 200.0, 200.0).unwrap();
    p.save(&path).unwrap();
    path
}

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("encrypt")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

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

/// Whether `password` is the permissions (owner) password of the file at `path`, which
/// needs a password to open: lopdf leaves such a file as written.
fn is_owner(path: &Path, password: &str) -> bool {
    let d = lopdf::Document::load(path).unwrap();
    assert!(d.is_encrypted(), "opened without a password");
    d.authenticate_owner_password(password).is_ok()
}

/// Without `--owner-password` the file is protected all the same: it opens only with the
/// open password, which isn't the owner's, and nor is the empty one. The option was
/// required before.
#[test]
fn the_owner_password_may_be_left_out() {
    let dir = folder("left-out");
    make_pdf(&dir);
    let out = dir.join("out.pdf");
    let args = ["encrypt", "in.pdf", "-o", "out.pdf", "--no-copy"];
    let res = run(&dir, &[&args[..], &["--user-password", "open"]].concat());
    let err = String::from_utf8_lossy(&res.stderr);
    assert!(res.status.success(), "{err}");
    assert!(Pdf::open(&out, None).is_err(), "opened without a password");
    assert!(Pdf::open(&out, Some("open")).is_ok());
    assert!(!is_owner(&out, "open") && !is_owner(&out, ""));
    // One given is the one written.
    let both = ["--user-password", "open", "--owner-password", "own"];
    let res = run(&dir, &[&args[..], &both].concat());
    let err = String::from_utf8_lossy(&res.stderr);
    assert!(res.status.success(), "{err}");
    assert!(is_owner(&out, "own") && !is_owner(&out, "open"));
}

/// `--owner-password ""` with a permission withdrawn is refused, saying why and what to do,
/// and nothing is written. Before, the file was written with the empty password as the
/// owner's, which also opened it without the open password.
#[test]
fn an_empty_owner_password_with_permissions_withdrawn_is_refused() {
    let dir = folder("empty");
    make_pdf(&dir);
    let out = dir.join("out.pdf");
    let args = ["encrypt", "in.pdf", "-o", "out.pdf", "--owner-password", ""];
    for no in ["--no-print", "--no-copy", "--no-modify"] {
        let res = run(
            &dir,
            &[&args[..], &["--user-password", "open", no]].concat(),
        );
        let err = String::from_utf8_lossy(&res.stderr);
        assert_eq!(res.status.code(), Some(1), "{no}: {err}");
        assert!(
            err.contains("an empty --owner-password") && err.contains("leave --owner-password out"),
            "{no}: {err}"
        );
        assert!(!out.exists(), "{no}: written all the same");
    }
    // With nothing withdrawn there is nothing to give back: it is as one left out.
    let res = run(&dir, &[&args[..], &["--user-password", "open"]].concat());
    let err = String::from_utf8_lossy(&res.stderr);
    assert!(res.status.success(), "{err}");
    assert!(Pdf::open(&out, None).is_err(), "opened without a password");
    assert!(!is_owner(&out, "") && !is_owner(&out, "open"));
}
