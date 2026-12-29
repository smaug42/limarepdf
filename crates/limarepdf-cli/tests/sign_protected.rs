//! `sign` and the edit commands with a password-protected input (#251): the signature and
//! the changes after it are added in revisions encrypted as the file is, so it keeps its
//! password; its own security settings bind unless its permissions password is given.

use limarepdf_core::{verify_signatures, Pdf, SigStatus, TrustList};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sign_protected")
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

#[track_caller]
fn ok(dir: &Path, args: &[&str]) -> String {
    let res = run(dir, args);
    let err = String::from_utf8_lossy(&res.stderr).into_owned();
    assert!(res.status.success(), "{args:?}: {err}");
    err
}

#[track_caller]
fn fails(dir: &Path, args: &[&str]) -> String {
    let res = run(dir, args);
    assert!(!res.status.success(), "{args:?} should fail");
    String::from_utf8_lossy(&res.stderr).into_owned()
}

/// A folder with a digital ID imported (its password in `pw`) and a one-page `in.pdf`.
fn setup(name: &str) -> PathBuf {
    let dir = folder(name);
    let p12 = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../limarepdf-core/tests/data/signatures/ids/p256.p12"
    );
    std::fs::copy(p12, dir.join("p256.p12")).unwrap();
    std::fs::write(dir.join("pw"), "mpe-test-password\n").unwrap();
    ok(
        &dir,
        &[
            "id",
            "import",
            "p256.p12",
            "--password-file",
            "pw",
            "--id-folder",
            "ids",
        ],
    );
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 300.0, 200.0).unwrap();
    std::fs::write(dir.join("in.pdf"), pdf.to_bytes().unwrap()).unwrap();
    dir
}

/// `sign` in a new box, from `input` to `output`, with `extra` arguments.
fn sign<'a>(input: &'a str, output: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "sign",
        input,
        "-o",
        output,
        "--page",
        "1",
        "--rect",
        "20,20,200,60",
        "--id-folder",
        "ids",
    ];
    args.extend_from_slice(extra);
    args
}

/// `file` in `dir` has `n` signatures, read with `password`, each valid; the newest covers
/// the whole file unless changes were saved after it.
#[track_caller]
fn valid(dir: &Path, file: &str, password: Option<&str>, n: usize) {
    let bytes = std::fs::read(dir.join(file)).unwrap();
    let rep = verify_signatures(&bytes, password, &TrustList::default()).unwrap();
    assert_eq!(rep.signatures.len(), n, "{file}");
    for s in &rep.signatures {
        assert_eq!(s.status, SigStatus::Valid, "{file}: {:?}", s.status);
    }
    let newest = rep.signatures.last().unwrap();
    assert_eq!(
        newest.covers_whole_file,
        newest.changes.is_empty(),
        "{file}"
    );
}

/// Whether `file` in `dir` needs a password to open.
fn needs_password(dir: &Path, file: &str) -> bool {
    let bytes = std::fs::read(dir.join(file)).unwrap();
    Pdf::from_bytes(&bytes, None).is_err()
}

#[test]
fn a_protected_input_is_signed_and_edited_keeping_its_password() {
    let dir = setup("password");
    let lock = "encrypt in.pdf -o locked.pdf --user-password secret --owner-password owner";
    ok(&dir, &lock.split(' ').collect::<Vec<_>>());
    let e = fails(
        &dir,
        &sign("locked.pdf", "x.pdf", &["--password-file", "pw"]),
    );
    assert!(e.contains("password"), "{e}");
    assert!(!dir.join("x.pdf").exists());

    let pw = ["--password", "secret", "--password-file", "pw"];
    ok(&dir, &sign("locked.pdf", "signed.pdf", &pw));
    assert!(needs_password(&dir, "signed.pdf"));
    valid(&dir, "signed.pdf", Some("secret"), 1);
    // The global --document-password-file is taken too.
    std::fs::write(dir.join("doc-pw"), "secret\n").unwrap();
    let from_file = [
        "--document-password-file",
        "doc-pw",
        "--password-file",
        "pw",
    ];
    ok(&dir, &sign("locked.pdf", "signed-2.pdf", &from_file));
    valid(&dir, "signed-2.pdf", Some("secret"), 1);

    // Changes saved after signing are added after it, still protected.
    let set = "set-info signed.pdf -o edited.pdf --title Contract --password secret";
    let note = ok(&dir, &set.split(' ').collect::<Vec<_>>());
    assert!(note.contains("the signatures stay"), "{note}");
    assert!(needs_password(&dir, "edited.pdf"));
    valid(&dir, "edited.pdf", Some("secret"), 1);
    let edited = std::fs::read(dir.join("edited.pdf")).unwrap();
    let back = Pdf::from_bytes(&edited, Some("owner")).unwrap();
    assert_eq!(back.info().title.as_deref(), Some("Contract"));
}

#[test]
fn a_protected_inputs_settings_bind_unless_its_permissions_password_is_given() {
    let dir = setup("settings");
    let lock = "encrypt in.pdf -o no-changes.pdf --owner-password owner --no-modify";
    ok(&dir, &lock.split(' ').collect::<Vec<_>>());
    // Said before the ID's password is asked for: none is given here.
    let e = fails(&dir, &sign("no-changes.pdf", "x.pdf", &[]));
    assert!(
        e.contains("security settings don't allow adding a signature box")
            && e.contains("--password"),
        "{e}"
    );
    assert!(!dir.join("x.pdf").exists());
    let owner = ["--password", "owner", "--password-file", "pw"];
    ok(&dir, &sign("no-changes.pdf", "signed.pdf", &owner));
    assert!(!needs_password(&dir, "signed.pdf"));
    let bytes = std::fs::read(dir.join("signed.pdf")).unwrap();
    assert!(Pdf::from_bytes(&bytes, None).unwrap().encrypted());
    valid(&dir, "signed.pdf", None, 1);
}
