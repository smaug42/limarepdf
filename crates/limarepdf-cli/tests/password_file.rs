//! A protected input's password read from a file (`--document-password-file`), so that it
//! needn't be given on the command line, where other users of the computer can see it while
//! the command runs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "limarepdf-cli-password-file-{name}-{}",
        std::process::id()
    ));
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

/// `dir/locked.pdf`: two pages, protected with the user password "open sesame".
fn locked(dir: &Path) {
    let mut p = limarepdf_core::Pdf::from_bytes(
        b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
          2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n\
          3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>\nendobj\n\
          4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>\nendobj\n\
          trailer\n<< /Root 1 0 R /Size 5 >>\n%%EOF\n",
        None,
    )
    .unwrap();
    p.save(dir.join("plain.pdf")).unwrap();
    encrypt(dir, "plain.pdf", "locked.pdf");
}

/// `dir/form.pdf`: a one-page form whose text field Name says Walrus, protected as
/// [`locked`]'s is.
fn locked_form(dir: &Path) {
    let mut p = limarepdf_core::Pdf::from_bytes(
        b"%PDF-1.7\n\
          1 0 obj\n<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>\nendobj\n\
          2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
          3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>\n\
          endobj\n\
          4 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /V (Walrus) \
          /Rect [20 20 180 40] /P 3 0 R >>\nendobj\n\
          trailer\n<< /Root 1 0 R /Size 5 >>\n%%EOF\n",
        None,
    )
    .unwrap();
    p.save(dir.join("plain-form.pdf")).unwrap();
    encrypt(dir, "plain-form.pdf", "form.pdf");
}

/// `dir/to`: `dir/from` protected with the user password "open sesame".
fn encrypt(dir: &Path, from: &str, to: &str) {
    let res = run(
        dir,
        &[
            "encrypt",
            from,
            "-o",
            to,
            "--user-password",
            "open sesame",
            "--owner-password",
            "the owner's",
        ],
    );
    let err = String::from_utf8_lossy(&res.stderr);
    assert!(res.status.success(), "{err}");
}

/// Commands that read a protected input open it with the password in the file: one that
/// only reads, one that writes one file, one that writes several, and checking signatures,
/// which reads the file's bytes itself. The option goes before or after the command.
#[test]
fn a_protected_input_opens_with_the_password_in_a_file() {
    let dir = folder("opens");
    locked(&dir);
    std::fs::write(dir.join("pw"), "open sesame\nnot this line\n").unwrap();
    let file = ["--document-password-file", "pw"];
    let cases: [&[&str]; 4] = [
        &["info", "locked.pdf"],
        &[
            "rotate",
            "locked.pdf",
            "-o",
            "turned.pdf",
            "--degrees",
            "90",
        ],
        &["split", "locked.pdf", "--out-dir", "parts", "--overwrite"],
        &["verify", "locked.pdf"],
    ];
    for case in cases {
        let res = run(&dir, case);
        assert_eq!(res.status.code(), Some(1), "{case:?} opened it");
        for args in [[&file[..], case].concat(), [case, &file[..]].concat()] {
            let res = run(&dir, &args);
            let err = String::from_utf8_lossy(&res.stderr);
            assert!(res.status.success(), "{args:?}: {err}");
        }
    }
    assert!(dir.join("turned.pdf").exists());
    assert_eq!(std::fs::read_dir(dir.join("parts")).unwrap().count(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Commands reading several protected inputs open each with the one password given, on the
/// command line or in a file: merging documents and gathering forms' values. Without it,
/// merging is refused and gathering leaves the form out, so nothing is written.
#[test]
fn several_protected_inputs_open_with_the_password_given() {
    let dir = folder("several");
    locked(&dir);
    locked_form(&dir);
    std::fs::copy(dir.join("locked.pdf"), dir.join("again.pdf")).unwrap();
    std::fs::write(dir.join("pw"), "open sesame\n").unwrap();
    let merge = ["merge", "locked.pdf", "again.pdf", "-o", "both.pdf"];
    let gather = ["form", "gather", "form.pdf", "-o", "sheet.csv"];
    for cmd in [&merge[..], &gather[..]] {
        let res = run(&dir, cmd);
        assert_eq!(res.status.code(), Some(1), "{cmd:?} opened them");
        let given = [
            ["--password", "open sesame"],
            ["--document-password-file", "pw"],
        ];
        for how in given {
            let args = [cmd, &how[..]].concat();
            let res = run(&dir, &args);
            let err = String::from_utf8_lossy(&res.stderr);
            assert!(res.status.success() && err.is_empty(), "{args:?}: {err}");
        }
    }
    let both = std::fs::read(dir.join("both.pdf")).unwrap();
    let merged = limarepdf_core::Pdf::from_bytes(&both, None).unwrap();
    assert_eq!(merged.page_count(), 4);
    let sheet = std::fs::read_to_string(dir.join("sheet.csv")).unwrap();
    assert!(sheet.contains("Walrus"), "{sheet}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A file with the wrong password opens nothing; a file that isn't there is said by name;
/// and with `--password` as well the command is refused, as one of the two would go unused.
#[test]
fn a_password_file_that_cannot_be_used_is_said() {
    let dir = folder("refused");
    locked(&dir);
    std::fs::write(dir.join("pw"), "open sesame\n").unwrap();
    std::fs::write(dir.join("wrong"), "open says me\n").unwrap();
    let cases: [(&[&str], &str); 4] = [
        (&["--document-password-file", "wrong"], "password"),
        (&["--document-password-file", "missing"], "missing"),
        (
            &[
                "--document-password-file",
                "pw",
                "--password",
                "open sesame",
            ],
            "not both",
        ),
        (
            &["--document-password-file", "pw", "--password=open sesame"],
            "not both",
        ),
    ];
    for (more, said) in cases {
        let args = [&["info", "locked.pdf"], more].concat();
        let res = run(&dir, &args);
        let err = String::from_utf8_lossy(&res.stderr);
        assert_eq!(res.status.code(), Some(1), "{args:?}: {err}");
        assert!(err.contains(said), "{args:?}: {err}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
