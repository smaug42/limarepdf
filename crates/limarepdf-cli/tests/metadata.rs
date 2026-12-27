//! `limarepdf-cli metadata`, `info` and `set-info` (#255): custom properties and XMP fields
//! set, listed and removed; templates saved and put on other documents; and every file the
//! CLI writes saying when it was changed.

use limarepdf_core::metadata::Value;
use limarepdf_core::render::{encode, Bitmap, ImageFormat};
use limarepdf_core::Pdf;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A date long before any test runs.
const OLD: &str = "D:20000101000000Z";

/// A one-page PDF at `dir/name` whose document information is `info`'s entries (none at
/// all when `info` is empty).
fn make_pdf(dir: &Path, name: &str, info: &str) -> PathBuf {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] >>".into(),
    ];
    if !info.is_empty() {
        objects.push(format!("<< {info} >>"));
    }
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
    let info_ref = if info.is_empty() { "" } else { " /Info 4 0 R" };
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {n} /Root 1 0 R{info_ref} >>\nstartxref\n{xref}\n%%EOF\n")
            .as_bytes(),
    );
    let path = dir.join(name);
    std::fs::write(&path, pdf).unwrap();
    path
}

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("metadata")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> Output {
    limarepdf_core::child_seam::output(
        Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"))
            .current_dir(dir)
            .args(args),
    )
    .unwrap()
}

/// The command's output, once it succeeded.
fn ok(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {err}");
    String::from_utf8(out.stdout).unwrap()
}

/// The command's message, once it failed.
fn refused(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert_eq!(out.status.code(), Some(1), "{args:?}");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn open(path: &Path) -> Pdf {
    Pdf::open(path, None).unwrap()
}

/// The document information's `key`, as written.
fn info_entry(p: &Pdf, key: &str) -> Option<String> {
    let id = p.doc.trailer.get(b"Info").ok()?.as_reference().ok()?;
    let d = p.doc.get_dictionary(id).ok()?;
    let s = d.get(key.as_bytes()).ok()?.as_str().ok()?;
    Some(String::from_utf8_lossy(s).into_owned())
}

fn has_xmp(p: &Pdf) -> bool {
    p.doc.catalog().unwrap().has(b"Metadata")
}

#[test]
fn custom_properties_and_fields_are_set_listed_and_removed() {
    let dir = folder("set");
    make_pdf(&dir, "in.pdf", &format!("/Title (Report) /ModDate ({OLD})"));
    ok(
        &dir,
        &[
            "metadata",
            "set",
            "in.pdf",
            "-o",
            "a.pdf",
            "--custom",
            "Project=Alpha",
            "--custom",
            "my car=Red",
            "--field",
            "xmpRights:WebStatement=https://example.com/rights",
            "--field",
            "dc:rights=© 2026 Walrus Ltd",
            "--field",
            "dc:contributor=Ann; Bo",
        ],
    );
    let m = open(&dir.join("a.pdf")).metadata();
    assert_eq!(m.info.title.as_deref(), Some("Report"));
    let custom = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect()
    };
    assert_eq!(m.custom, custom(&[("Project", "Alpha"), ("my car", "Red")]));
    let value = |label: &str| {
        m.fields
            .iter()
            .find(|f| f.label() == label)
            .map(|f| f.value.clone())
    };
    assert_eq!(
        value("xmpRights:WebStatement"),
        Some(Value::Text("https://example.com/rights".into()))
    );
    // Each field of the kind XMP gives it.
    assert_eq!(
        value("dc:rights"),
        Some(Value::Lang(vec![(
            "x-default".into(),
            "© 2026 Walrus Ltd".into()
        )]))
    );
    assert_eq!(
        value("dc:contributor"),
        Some(Value::List {
            ordered: false,
            items: vec!["Ann".into(), "Bo".into()]
        })
    );
    assert_ne!(m.modified.as_deref(), Some(OLD));

    let list = ok(&dir, &["metadata", "list", "a.pdf"]);
    for line in [
        "title: Report",
        "custom properties:\n  Project: Alpha\n  my car: Red\n",
        "Rights:\n  xmpRights:WebStatement: https://example.com/rights\n",
        "  dc:rights: © 2026 Walrus Ltd\n",
        "  dc:contributor: Ann; Bo\n",
        "\nmodified: ",
    ] {
        assert!(list.contains(line), "{line:?} in:\n{list}");
    }
    let json: serde_json::Value =
        serde_json::from_str(&ok(&dir, &["metadata", "list", "a.pdf", "--json"])).unwrap();
    assert_eq!(json["title"], "Report");
    assert_eq!(json["author"], serde_json::Value::Null);
    assert_eq!(json["custom"][1]["name"], "my car");
    assert_eq!(json["custom"][1]["value"], "Red");
    assert_eq!(json["modified"].as_str(), m.modified.as_deref());
    let fields = json["fields"].as_array().unwrap();
    let web = fields
        .iter()
        .find(|f| f["field"] == "xmpRights:WebStatement")
        .unwrap();
    assert_eq!(web["group"], "Rights");
    assert_eq!(web["namespace"], "http://ns.adobe.com/xap/1.0/rights/");
    assert_eq!(web["editable"], true);
    assert_eq!(json["xmp_unreadable"], serde_json::Value::Null);

    let info = ok(&dir, &["info", "a.pdf"]);
    for line in [
        "title: Report\n",
        "custom Project: Alpha\n",
        "custom my car: Red\n",
    ] {
        assert!(info.contains(line), "{line:?} in:\n{info}");
    }
    assert!(info.contains("\nmodified: "), "{info}");

    ok(
        &dir,
        &[
            "metadata",
            "set",
            "a.pdf",
            "-o",
            "b.pdf",
            "--remove-custom",
            "Project",
            "--custom",
            "my car=Blue",
            "--remove-field",
            "dc:contributor",
            "--field",
            "dc:rights=Public",
        ],
    );
    let m = open(&dir.join("b.pdf")).metadata();
    assert_eq!(m.custom, custom(&[("my car", "Blue")]));
    let labels: Vec<String> = m.fields.iter().map(|f| f.label()).collect();
    assert!(!labels.contains(&"dc:contributor".into()), "{labels:?}");
    let rights = m.fields.iter().find(|f| f.label() == "dc:rights").unwrap();
    assert_eq!(rights.value.shown(), "Public");

    // set-info's two new properties, in both copies.
    ok(
        &dir,
        &[
            "set-info",
            "b.pdf",
            "-o",
            "c.pdf",
            "--creator",
            "Walrus Writer",
            "--producer",
            "Walrus PDF",
        ],
    );
    let p = open(&dir.join("c.pdf"));
    assert_eq!(info_entry(&p, "Creator").as_deref(), Some("Walrus Writer"));
    assert_eq!(info_entry(&p, "Producer").as_deref(), Some("Walrus PDF"));
    let info = ok(&dir, &["info", "c.pdf"]);
    assert!(
        info.contains("creator: Walrus Writer\nproducer: Walrus PDF\n"),
        "{info}"
    );
}

#[test]
fn what_cant_be_set_is_refused_and_nothing_is_written() {
    let dir = folder("refused");
    make_pdf(&dir, "in.pdf", "/Title (Report)");
    for (args, why) in [
        (&["--custom", "Project"][..], "give NAME=VALUE"),
        (
            &["--custom", "Title=Other"],
            "one of the document's own properties",
        ),
        (&["--custom", "=Nameless"], "a custom property needs a name"),
        (&["--field", "foo:Bar=1"], "doesn't know the prefix foo"),
        (
            &["--field", "WebStatement=1"],
            "give a field as PREFIX:NAME",
        ),
        (
            &["--field", "dc:title=Other"],
            "the document's own properties or dates",
        ),
        (&["--field", "xmp:ModifyDate=2026"], "the dates are set as"),
        (&["--field", "pdfx:Project=Alpha"], "is a custom property"),
        (
            &["--field", "dc:bad name=1"],
            "can't be the name of an XMP field",
        ),
        (&["--remove-custom", "Nope"], "no custom property \"Nope\""),
        (
            &["--remove-field", "xmpRights:Marked"],
            "has no field xmpRights:Marked",
        ),
        (&[], "nothing to change"),
    ] {
        let mut all = vec!["metadata", "set", "in.pdf", "-o", "out.pdf"];
        all.extend(args);
        let err = refused(&dir, &all);
        assert!(err.contains(why), "{args:?}: {err}");
        assert!(!dir.join("out.pdf").exists(), "{args:?}");
    }
}

#[test]
fn templates_carry_what_documents_share() {
    let dir = folder("templates");
    make_pdf(
        &dir,
        "firm.pdf",
        "/Title (Firm report) /Author (Walrus Ltd) /Keywords (alpha, beta)",
    );
    ok(
        &dir,
        &[
            "metadata",
            "set",
            "firm.pdf",
            "-o",
            "source.pdf",
            "--custom",
            "Client=Acme",
            "--field",
            "xmpRights:WebStatement=https://example.com/rights",
        ],
    );
    ok(
        &dir,
        &["metadata", "save-template", "source.pdf", "-o", "firm.xmp"],
    );
    let xmp = std::fs::read_to_string(dir.join("firm.xmp")).unwrap();
    assert!(xmp.contains("Acme") && xmp.contains("Walrus Ltd"), "{xmp}");
    // Never the title nor the dates.
    assert!(!xmp.contains("Firm report"), "{xmp}");
    assert!(
        !xmp.contains("ModifyDate") && !xmp.contains("CreateDate"),
        "{xmp}"
    );

    make_pdf(&dir, "plain.pdf", "/Title (Other) /Author (Someone)");
    ok(
        &dir,
        &[
            "metadata",
            "set",
            "plain.pdf",
            "-o",
            "other.pdf",
            "--custom",
            "Client=Old",
            "--custom",
            "Kept=Yes",
        ],
    );
    ok(
        &dir,
        &[
            "metadata",
            "apply-template",
            "other.pdf",
            "-o",
            "out.pdf",
            "--template",
            "firm.xmp",
        ],
    );
    let m = open(&dir.join("out.pdf")).metadata();
    assert_eq!(m.info.title.as_deref(), Some("Other"));
    assert_eq!(m.info.author.as_deref(), Some("Walrus Ltd"));
    assert_eq!(m.info.keywords.as_deref(), Some("alpha, beta"));
    let custom: Vec<(&str, &str)> = (m.custom.iter())
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    assert_eq!(custom, [("Client", "Acme"), ("Kept", "Yes")]);
    assert!(m
        .fields
        .iter()
        .any(|f| f.label() == "xmpRights:WebStatement"));

    // A file that isn't a template, and a document without anything one holds.
    std::fs::write(dir.join("not.xmp"), "not XML at all").unwrap();
    let err = refused(
        &dir,
        &[
            "metadata",
            "apply-template",
            "other.pdf",
            "-o",
            "none.pdf",
            "--template",
            "not.xmp",
        ],
    );
    assert!(err.contains("can't read this template"), "{err}");
    assert!(!dir.join("none.pdf").exists());
    make_pdf(&dir, "titled.pdf", "/Title (A title alone)");
    let err = refused(
        &dir,
        &["metadata", "save-template", "titled.pdf", "-o", "none.xmp"],
    );
    assert!(err.contains("has nothing a template holds"), "{err}");
    assert!(!dir.join("none.xmp").exists());
}

#[test]
fn every_file_written_says_when_it_was_changed() {
    let dir = folder("modified");
    let info = format!("/Title (Report) /CreationDate ({OLD}) /ModDate ({OLD})");
    make_pdf(&dir, "in.pdf", &info);
    ok(
        &dir,
        &[
            "metadata", "set", "in.pdf", "-o", "xmp.pdf", "--custom", "Kept=Yes",
        ],
    );
    let png = encode(
        &Bitmap {
            width: 4,
            height: 4,
            rgba: [200, 20, 20, 255].repeat(16),
        },
        ImageFormat::Png,
        72.0,
    )
    .unwrap();
    std::fs::write(dir.join("red.png"), png).unwrap();
    let parts = dir.join("parts");
    for (args, out) in [
        (
            &["rotate", "in.pdf", "-o", "rotated.pdf", "--degrees", "90"][..],
            "rotated.pdf",
        ),
        (
            &["rotate", "xmp.pdf", "-o", "both.pdf", "--degrees", "90"],
            "both.pdf",
        ),
        (
            &["merge", "in.pdf", "in.pdf", "-o", "merged.pdf"],
            "merged.pdf",
        ),
        (
            &["sanitise", "in.pdf", "-o", "kept.pdf", "--keep", "metadata"],
            "kept.pdf",
        ),
        (
            &["split", "in.pdf", "--out-dir", parts.to_str().unwrap()],
            "parts/in-001.pdf",
        ),
    ] {
        ok(&dir, args);
        let p = open(&dir.join(out));
        let m = p.metadata();
        // As written, from before.
        assert_eq!(m.created.as_deref(), Some(OLD), "{args:?}");
        let modified = m.modified.clone().unwrap();
        assert_ne!(modified, OLD, "{args:?}");
        assert_eq!(info_entry(&p, "ModDate"), Some(modified), "{args:?}");
        assert_eq!(m.info.title.as_deref(), Some("Report"), "{args:?}");
        // XMP isn't made for a document that has none.
        assert_eq!(has_xmp(&p), out == "both.pdf", "{args:?}");
    }
    // Kept in the XMP too.
    let custom = &open(&dir.join("both.pdf")).metadata().custom;
    assert_eq!(custom, &[("Kept".to_string(), "Yes".to_string())]);

    // Removed metadata isn't made again, nor is any for a document without it.
    make_pdf(&dir, "bare.pdf", "");
    for (args, out) in [
        (&["sanitise", "in.pdf", "-o", "clean.pdf"][..], "clean.pdf"),
        (
            &[
                "rotate",
                "bare.pdf",
                "-o",
                "bare-out.pdf",
                "--degrees",
                "90",
            ],
            "bare-out.pdf",
        ),
    ] {
        ok(&dir, args);
        let p = open(&dir.join(out));
        assert!(!p.doc.trailer.has(b"Info"), "{args:?}");
        assert!(!has_xmp(&p), "{args:?}");
    }

    // A document made from images says when it was made.
    ok(&dir, &["images", "red.png", "-o", "made.pdf"]);
    let m = open(&dir.join("made.pdf")).metadata();
    assert!(m.created.as_deref().is_some_and(|d| d != OLD), "{m:?}");
    assert_eq!(m.created, m.modified);
}
