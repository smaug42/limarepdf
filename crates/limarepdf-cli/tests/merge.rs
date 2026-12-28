//! `limarepdf-cli merge` and form fields: every input's fields stay fillable (#235), a name
//! an earlier input has renamed; `--flatten-forms` draws the later inputs' fields onto their
//! pages instead (BUG-19). And every input's bookmarks are kept (ENH-18).

use limarepdf_core::{FieldValue, Pdf};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A one-page PDF at `dir/name` whose objects after the page tree are `rest` (from object
/// 4 on), with `catalog` added to its catalog and `annots` to its page.
fn make_pdf(dir: &Path, name: &str, catalog: &str, annots: &str, rest: &[&str]) -> PathBuf {
    let head = [
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] {annots} >>"),
    ];
    let objects: Vec<String> = head
        .into_iter()
        .chain(rest.iter().map(|s| s.to_string()))
        .collect();
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    let n = objects.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {n}\n0000000000 65535 f \n").as_bytes());
    for o in offsets {
        pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    let path = dir.join(name);
    std::fs::write(&path, pdf).unwrap();
    path
}

/// A form whose text field Name holds `answer` (a PDF string) with no drawing of its own,
/// as apps that leave the drawing to the reader save it.
fn form_pdf(dir: &Path, name: &str, answer: &str) -> PathBuf {
    let field = format!(
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /V {answer} \
         /Rect [10 150 160 170] /P 3 0 R /F 4 >>"
    );
    make_pdf(
        dir,
        name,
        "/AcroForm << /Fields [4 0 R] /NeedAppearances true /DA (/Helv 0 Tf 0 g) \
         /DR << /Font << /Helv 5 0 R >> >> >>",
        "/Annots [4 0 R]",
        &[
            &field,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        ],
    )
}

fn merge(dir: &Path, inputs: &[&Path], extra: &[&str]) -> Output {
    limarepdf_core::child_seam::output(
        Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"))
            .arg("merge")
            .args(inputs)
            .arg("-o")
            .arg(dir.join("out.pdf"))
            .args(extra),
    )
    .unwrap()
}

fn values(m: &Pdf) -> Vec<(String, FieldValue)> {
    m.form_fields()
        .into_iter()
        .map(|f| (f.name, f.value))
        .collect()
}

/// Every input's form fields stay fillable (#235): a later input's top-level field named as
/// an earlier one's renamed `-2`, and said; one with an answer LimarePDF can't draw left for
/// other readers to draw. An input made for Adobe Reader alone (XFA) is refused, naming it.
#[test]
fn merge_keeps_every_inputs_form_fields_fillable() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("merge-forms-kept");
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.pdf");
    let _ = std::fs::remove_file(&out);
    let plain = make_pdf(&dir, "plain.pdf", "", "", &[]);
    let ada = form_pdf(&dir, "ada.pdf", "(Ada Lovelace)");
    let grace = form_pdf(&dir, "grace.pdf", "(Grace Hopper)");
    let text = |s: &str| FieldValue::Text(s.into());

    let r = merge(&dir, &[&ada, &plain, &grace], &[]);
    let said = String::from_utf8_lossy(&r.stdout);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert!(
        said.contains(
            "grace.pdf, as an earlier input has fields of the same names: \"Name\" to \
             \"Name-2\""
        ),
        "{said}"
    );
    let mut m = Pdf::open(&out, None).unwrap();
    let want = [
        ("Name".to_string(), text("Ada Lovelace")),
        ("Name-2".to_string(), text("Grace Hopper")),
    ];
    assert_eq!(values(&m), want);
    // Drawn as it joined: the file left drawing it to the reader.
    let w = m.form_fields()[1].widgets[0].id;
    assert!(m.doc.get_dictionary(w).unwrap().has(b"AP"), "not drawn");
    m.set_field("Name-2", text("Linus")).unwrap();
    assert_eq!(values(&m)[0], want[0]);

    // שלום, which LimarePDF can't write in a field yet (right to left): other readers draw it.
    let foreign = form_pdf(&dir, "foreign.pdf", "<FEFF05E905DC05D505DD>");
    let r = merge(&dir, &[&plain, &foreign], &[]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let m = Pdf::open(&out, None).unwrap();
    assert_eq!(values(&m), [("Name".to_string(), text("שלום"))]);
    std::fs::remove_file(&out).unwrap();

    let xfa_form = "/AcroForm << /Fields [] /XFA (<xdp/>) >>";
    let xfa = make_pdf(&dir, "xfa.pdf", xfa_form, "", &[]);
    let r = merge(&dir, &[&ada, &xfa], &[]);
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(!r.status.success());
    assert!(
        err.contains("xfa.pdf is a form made for Adobe Reader") && err.contains("Nothing was"),
        "{err}"
    );
    assert!(!out.exists(), "written anyway");

    // Fields can't join a form made for Adobe Reader alone, unless drawn.
    let r = merge(&dir, &[&xfa, &ada], &[]);
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(!r.status.success());
    assert!(
        err.contains("ada.pdf can't join") && err.contains("--flatten-forms"),
        "{err}"
    );
    assert!(!out.exists(), "written anyway");
    let r = merge(&dir, &[&xfa, &ada], &["--flatten-forms"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
}

/// `--flatten-forms` draws the form fields of the inputs after the first onto their pages
/// instead (BUG-19), refusing an answer LimarePDF can't draw.
#[test]
fn merge_draws_the_form_fields_of_later_inputs_when_asked() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("merge-forms");
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.pdf");
    let _ = std::fs::remove_file(&out);
    let plain = make_pdf(&dir, "plain.pdf", "", "", &[]);
    let form = form_pdf(&dir, "form.pdf", "(Ada Lovelace)");
    // שלום, which LimarePDF can't write in a field yet (right to left).
    let foreign = form_pdf(&dir, "foreign.pdf", "<FEFF05E905DC05D505DD>");

    let r = merge(&dir, &[&plain, &foreign], &["--flatten-forms"]);
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(!r.status.success());
    assert!(
        err.contains("\"Name\" in") && err.contains("Nothing was written."),
        "{err}"
    );
    assert!(!out.exists(), "written anyway");

    let r = merge(&dir, &[&plain, &form], &["--flatten-forms"]);
    let said = String::from_utf8_lossy(&r.stdout);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert!(said.contains("drew the form fields of"), "{said}");
    let m = Pdf::open(&out, None).unwrap();
    assert!(m.page_text(1).contains("Ada Lovelace"));
    assert!(m.form_fields().is_empty());

    // The first input's form is kept as it is, fillable.
    let r = merge(&dir, &[&form, &plain], &[]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let m = Pdf::open(&out, None).unwrap();
    assert_eq!(m.form_fields().len(), 1);
}

/// A one-page PDF with one bookmark, `title`, to its page.
fn bookmarked_pdf(dir: &Path, name: &str, title: &str) -> PathBuf {
    make_pdf(
        dir,
        name,
        "/Outlines 4 0 R",
        "",
        &[
            "<< /Type /Outlines /First 5 0 R /Last 5 0 R /Count 1 >>",
            &format!("<< /Title ({title}) /Parent 4 0 R /Dest [3 0 R /Fit] >>"),
        ],
    )
}

#[test]
fn merge_keeps_every_inputs_bookmarks() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("merge-bookmarks");
    std::fs::create_dir_all(&dir).unwrap();
    let a = bookmarked_pdf(&dir, "a.pdf", "Summary");
    let plain = make_pdf(&dir, "plain.pdf", "", "", &[]);
    let b = bookmarked_pdf(&dir, "b.pdf", "Appendix");
    let r = merge(&dir, &[&a, &plain, &b], &[]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let m = Pdf::open(dir.join("out.pdf"), None).unwrap();
    let marks: Vec<(String, Option<usize>)> =
        m.outline().into_iter().map(|i| (i.title, i.page)).collect();
    assert_eq!(
        marks,
        [("Summary".into(), Some(0)), ("Appendix".into(), Some(2))]
    );
}

/// Runs the CLI in `dir` and returns what it printed, having succeeded.
fn ok(dir: &Path, args: &str) -> String {
    let res = limarepdf_core::child_seam::output(
        Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"))
            .current_dir(dir)
            .env("HOME", dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .args(args.split(' ')),
    )
    .unwrap();
    let err = String::from_utf8_lossy(&res.stderr);
    assert!(res.status.success(), "{args}: {err}");
    String::from_utf8_lossy(&res.stdout).into_owned()
}

/// A signed first input's signature is drawn onto its page and said, as a later input's is:
/// the file is written whole, which no signature of an input covers. Before, the signature
/// field stayed, nothing was said, and `verify` then read the output's signature as broken.
#[test]
fn merge_draws_a_signed_first_inputs_signature_onto_its_page() {
    let dir = std::env::temp_dir().join(format!("limarepdf-merge-signed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p12 = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../limarepdf-core/tests/data/signatures/ids/p256.p12"
    );
    std::fs::copy(p12, dir.join("p256.p12")).unwrap();
    std::fs::write(dir.join("pw"), "mpe-test-password\n").unwrap();
    ok(
        &dir,
        "id import p256.p12 --password-file pw --id-folder ids",
    );
    for name in ["plain.pdf", "other.pdf"] {
        let mut pdf = Pdf::new();
        pdf.insert_blank(0, 300.0, 200.0).unwrap();
        std::fs::write(dir.join(name), pdf.to_bytes().unwrap()).unwrap();
    }
    ok(
        &dir,
        "sign plain.pdf -o signed.pdf --id 1 --page 1 --rect 20,100,200,60 \
         --password-file pw --id-folder ids",
    );
    let before = ok(&dir, "verify signed.pdf");
    assert!(before.contains("Signature1"), "{before}");

    let said = ok(&dir, "merge signed.pdf other.pdf -o out.pdf");
    assert!(
        said.contains("drew the signed signature fields of signed.pdf onto its pages")
            && said.contains("\"Signature1\""),
        "{said}"
    );
    let m = Pdf::open(dir.join("out.pdf"), None).unwrap();
    assert_eq!((m.page_count(), m.signature_count()), (2, 0));
    assert!(m.form_fields().is_empty());
    // Still drawn where it was signed.
    assert!(!m.page_objects(0).unwrap().is_empty(), "nothing is drawn");
    // The signed input is as it was.
    assert_eq!(ok(&dir, "verify signed.pdf"), before);
    std::fs::remove_dir_all(dir).unwrap();
}
