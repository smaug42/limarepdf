//! `limarepdf-cli form fill`: a field past the 10,000 LimarePDF lists is filled by name, as
//! any other (PB-174). It was refused as not there. The values `form list --json` prints are
//! taken back with a read-only field among them (PB-207). `form export` writes form data (FDF
//! or XFDF), which `form fill --values` takes back; values that don't fit are each listed,
//! and filled around with `--partial` (#233). A field's standard format and checks are done
//! for `--set` (#232). A hybrid form keeps its XFA part, unless a value can't be kept in it,
//! which a note says; an XFA-only form's answers are listed and exported as JSON, read only
//! (#236). `form export` writes sheets (CSV, tab-delimited text) too, `form gather` puts many
//! forms into one, and `form fill --values` takes a sheet's row (#428).

use limarepdf_core::{FieldValue, Pdf};
use std::path::{Path, PathBuf};
use std::process::Output;

/// How many fields LimarePDF lists.
const LISTED: usize = 10_000;

/// A stream object of `dict`'s entries holding `data`, not compressed.
fn stream(dict: &str, data: &str) -> String {
    format!(
        "<< {dict} /Length {} >>\nstream\n{data}\nendstream",
        data.len()
    )
}

/// A one-page PDF at `dir/in.pdf`, 300 by 200 points, with a form of [`LISTED`] empty text
/// fields sharing one drawing, then `last`, with none; each field is its own widget on the
/// page.
fn make_pdf(dir: &Path) -> PathBuf {
    const FIRST: usize = 7;
    let ids: Vec<String> = (0..=LISTED).map(|i| format!("{} 0 R", FIRST + i)).collect();
    let ids = ids.join(" ");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Annots [{ids}] >>"),
        format!("<< /Fields [{ids}] /DA (/Helv 10 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >>"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 10 10]", ""),
    ];
    for i in 0..LISTED {
        objects.push(format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (f{i}) /F 4 /Rect [0 0 10 10] \
             /P 3 0 R /AP << /N 6 0 R >> >>"
        ));
    }
    objects.push(
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (last) /F 4 /Rect [10 150 160 170] \
         /P 3 0 R >>"
            .into(),
    );
    write_pdf(dir, &objects)
}

/// A one-page PDF at `dir/in.pdf` with a form of one field titled with 64 KiB of `a`, and
/// under it `kids` text fields `k0`, `k1`..., each holding `v`, none with a widget.
fn make_titled(dir: &Path, kids: usize) -> PathBuf {
    const FIRST: usize = 5;
    let ids: Vec<String> = (0..kids).map(|i| format!("{} 0 R", FIRST + i)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] >>".into(),
        format!(
            "<< /T ({}) /Kids [{}] >>",
            "a".repeat(65_536),
            ids.join(" ")
        ),
    ];
    objects.extend((0..kids).map(|i| format!("<< /FT /Tx /T (k{i}) /V (v) /Parent 4 0 R >>")));
    write_pdf(dir, &objects)
}

/// A one-page PDF at `dir/in.pdf` with the line "Unrelated" and a form of two text fields:
/// `Reference`, read-only, holding "A-100", and `Name`, holding "Ann".
fn make_read_only(dir: &Path) -> PathBuf {
    let objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] \
         /DA (/Helv 10 Tf 0 g) /DR << /Font << /Helv 7 0 R >> >> >> >>"
            .to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 6 0 R \
         /Resources << /Font << /F1 7 0 R >> >> /Annots [4 0 R 5 0 R] >>"
            .into(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Reference) /Ff 1 /V (A-100) /F 4 \
         /Rect [25 100 170 120] /P 3 0 R >>"
            .into(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /V (Ann) /F 4 \
         /Rect [25 70 170 90] /P 3 0 R >>"
            .into(),
        stream("", "BT /F1 12 Tf 25 30 Td (Unrelated) Tj ET"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    write_pdf(dir, &objects)
}

/// `objects`, numbered from 1, the first the catalog, written as `dir/in.pdf`.
fn write_pdf(dir: &Path, objects: &[String]) -> PathBuf {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    let size = objects.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for o in offsets {
        pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    let path = dir.join("in.pdf");
    std::fs::write(&path, pdf).unwrap();
    path
}

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("form")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> Output {
    limarepdf_core::child_seam::output(
        std::process::Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"))
            .current_dir(dir)
            .env("HOME", dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .args(args),
    )
    .unwrap()
}

#[test]
fn fill_sets_a_field_past_those_listed() {
    let dir = folder("past-listed");
    make_pdf(&dir);
    let res = run(
        &dir,
        &[
            "form",
            "fill",
            "in.pdf",
            "--set",
            "last=Jane Doe",
            "-o",
            "out.pdf",
        ],
    );
    let out = String::from_utf8_lossy(&res.stdout);
    let err = String::from_utf8_lossy(&res.stderr);
    assert_eq!(res.status.code(), Some(0), "{err}");
    assert!(out.starts_with("filled 1 field(s); wrote "), "{out}");

    let pdf = Pdf::open(dir.join("out.pdf"), None).unwrap();
    let last = pdf.every_form_field().pop().unwrap();
    assert_eq!(last.name, "last");
    assert_eq!(last.value, FieldValue::Text("Jane Doe".into()));
}

/// A form whose 1,100 fields share a 64 KiB title holds more than LimarePDF reads of one
/// (2²⁶ steps, the bytes of their names among them): `form fill` naming a field past those
/// read says so, writing nothing. It said there was no such field. Among 1,000, read whole,
/// a field that isn't there is not there, named by its name's two ends (#233). The name is
/// given in a values file, looked up as `--set`'s are: Windows takes a command line of 32,767
/// characters at most.
#[test]
fn fill_says_a_field_past_what_is_read_may_be_there() {
    let title = "a".repeat(65_536);
    let values = format!("{{\"{title}.k1099\": \"x\"}}");
    for (kids, says) in [
        (
            1_100,
            "reading the form's fields would take more than 67108864 steps",
        ),
        // The name's end and what is said of it shown, its middle left out.
        (1_000, "a.k1099\" isn't a field of this form"),
    ] {
        let dir = folder(&format!("past-read-{kids}"));
        make_titled(&dir, kids);
        std::fs::write(dir.join("values.json"), &values).unwrap();
        let res = run(
            &dir,
            &[
                "form",
                "fill",
                "in.pdf",
                "--values",
                "values.json",
                "-o",
                "out.pdf",
            ],
        );
        let err = String::from_utf8_lossy(&res.stderr).replace(&title, "<title>");
        assert!(!res.status.success(), "{kids}");
        assert!(err.contains(says), "{kids}: {err}");
        assert!(!dir.join("out.pdf").exists(), "{kids}");
    }
}

/// The values `form list --json` prints, one changed, fill the form in again though a
/// read-only field is among them: its value is left as it is, and the report says so
/// (PB-207). Filling stopped at it, writing nothing. Given as it is with `--set`, it is left
/// too; any other value for it is still refused, writing nothing.
#[test]
fn fill_takes_back_the_values_listed() {
    let dir = folder("round-trip");
    make_read_only(&dir);
    let listed = run(&dir, &["form", "list", "in.pdf", "--json"]);
    assert_eq!(listed.status.code(), Some(0));
    let mut values: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(values["Reference"], "A-100");
    values["Name"] = "Bert".into();
    std::fs::write(dir.join("values.json"), values.to_string()).unwrap();
    let fill = |args: &[&str], output: &str| {
        let res = run(
            &dir,
            &[&["form", "fill", "in.pdf"], args, &["-o", output]].concat(),
        );
        let out = String::from_utf8_lossy(&res.stdout).into_owned();
        let err = String::from_utf8_lossy(&res.stderr).into_owned();
        (res.status.code(), out, err)
    };

    let (code, out, err) = fill(&["--values", "values.json"], "out.pdf");
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.starts_with("filled 1 field(s); left 1 read-only field(s) as they were; wrote "),
        "{out}"
    );
    let pdf = Pdf::open(dir.join("out.pdf"), None).unwrap();
    let value = |name: &str| {
        let fields = pdf.form_fields();
        fields.into_iter().find(|f| f.name == name).unwrap().value
    };
    assert_eq!(value("Name"), FieldValue::Text("Bert".into()));
    assert_eq!(value("Reference"), FieldValue::Text("A-100".into()));
    assert!(pdf.page_text(0).contains("Unrelated"));

    let (code, out, err) = fill(&["--set", "Reference=A-100"], "same.pdf");
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.starts_with("filled 0 field(s); left 1 read-only field(s) as they were; wrote "),
        "{out}"
    );

    values["Reference"] = "A-200".into();
    std::fs::write(dir.join("changed.json"), values.to_string()).unwrap();
    for args in [&["--values", "changed.json"], &["--set", "Reference=A-200"]] {
        let (code, out, err) = fill(args, "changed.pdf");
        assert_eq!(code, Some(1), "{args:?}");
        assert_eq!(out, "", "{args:?}");
        assert!(
            err.contains("the field \"Reference\" is read-only"),
            "{args:?}: {err}"
        );
        assert!(!dir.join("changed.pdf").exists(), "{args:?}");
    }
}

/// A field's format and checks, Acrobat's standard ones, are done (#232): a value --set is
/// checked as typing it is and drawn formatted, kept plain; a values file is data, taken as
/// it is.
#[test]
fn set_values_are_checked_and_drawn_formatted() {
    let dir = folder("formatted");
    let objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] \
         /DA (/Helv 10 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (amount) /F 4 /Rect [25 100 170 120] \
         /P 3 0 R /AA << \
         /F << /S /JavaScript /JS (AFNumber_Format(2, 0, 0, 0, \"$\", true);) >> \
         /K << /S /JavaScript /JS (AFNumber_Keystroke(2, 0, 0, 0, \"$\", true);) >> >> >>"
            .into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    write_pdf(&dir, &objects);
    let fill = |args: &[&str]| said(&run(&dir, &[&["form", "fill", "in.pdf"], args].concat()));

    let (code, out, err) = fill(&["--set", "amount=12 dollars", "-o", "no.pdf"]);
    assert_eq!((code, out.as_str()), (Some(1), ""), "{err}");
    assert!(
        err.contains("- \"amount\" takes a number, such as 1234.56\nNothing was written."),
        "{err}"
    );
    assert!(!dir.join("no.pdf").exists());

    let (code, _, err) = fill(&["--set", "amount=1234.5", "-o", "out.pdf"]);
    assert_eq!(code, Some(0), "{err}");
    let pdf = Pdf::open(dir.join("out.pdf"), None).unwrap();
    let value = pdf.form_field("amount").unwrap().value;
    assert_eq!(value, FieldValue::Text("1234.5".into()));
    let drawn = pdf.doc.objects.values().filter_map(|o| o.as_stream().ok());
    let drawn: Vec<String> = drawn
        .map(|s| s.decompressed_content().unwrap_or(s.content.clone()))
        .map(|c| String::from_utf8_lossy(&c).into_owned())
        .collect();
    assert!(
        drawn.iter().any(|c| c.contains("($1,234.50) Tj")),
        "{drawn:?}"
    );

    std::fs::write(dir.join("values.json"), r#"{"amount": "about 12"}"#).unwrap();
    let (code, _, err) = fill(&["--values", "values.json", "-o", "data.pdf"]);
    assert_eq!(code, Some(0), "{err}");
    let pdf = Pdf::open(dir.join("data.pdf"), None).unwrap();
    let value = pdf.form_field("amount").unwrap().value;
    assert_eq!(value, FieldValue::Text("about 12".into()));
}

/// The form's calculations are worked out after the values given: one given to a field the
/// form works out is replaced, which a warning says, and a field LimarePDF can't work out is
/// noted, and emptied, being read-only (#232).
#[test]
fn values_given_to_fields_worked_out_are_replaced_with_a_warning() {
    let dir = folder("calculated");
    let widget = |name: &str, y: u32, extra: &str| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /F 4 /Rect [25 {y} 170 {}] \
             /P 3 0 R {extra} >>",
            y + 20
        )
    };
    let calc = |js: &str| format!("/Ff 1 /AA << /C << /S /JavaScript /JS ({js}) >> >>");
    let objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R 6 0 R 7 0 R] \
         /CO [6 0 R 7 0 R] /DA (/Helv 10 Tf 0 g) /DR << /Font << /Helv 8 0 R >> >> >> >>"
            .to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R 5 0 R 6 0 R 7 0 R] >>"
            .into(),
        widget("Line1", 160, ""),
        widget("Line2", 130, ""),
        widget(
            "Total",
            100,
            &calc("AFSimple_Calculate(\"SUM\", new Array(\"Line1\", \"Line2\"));"),
        ),
        widget(
            "Age",
            70,
            &format!("/V (42) {}", calc("event.value = util.printf(\"%d\", 42);")),
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    write_pdf(&dir, &objects);
    let mut args = vec!["form", "fill", "in.pdf", "-o", "out.pdf"];
    for set in ["Line1=2", "Line2=0,5", "Total=999"] {
        args.extend(["--set", set]);
    }
    let res = run(&dir, &args);
    let (code, _, err) = said(&res);
    assert_eq!(code, Some(0), "{err}");
    let replaced = "warning: the form works out \"Total\" from other fields, so the value given \
                    for it was replaced: it holds \"2.5\"";
    assert!(err.contains(replaced), "{err}");
    let noted = "note: LimarePDF can't work out \"Age\": its script does more than LimarePDF reads";
    assert!(err.contains(noted), "{err}");
    let pdf = Pdf::open(dir.join("out.pdf"), None).unwrap();
    let text = |name: &str| pdf.form_field(name).unwrap().value;
    assert_eq!(text("Total"), FieldValue::Text("2.5".into()));
    assert_eq!(text("Age"), FieldValue::Text(String::new()));
}

/// A one-page hybrid form at `dir/in.pdf` (#236), as Adobe's form designer makes them: the
/// text fields `form1[0].Page1[0].Name[0]`, which its XFA part's data keeps, and
/// `form1[0].Page1[0].Note[0]`, which it keeps no value for.
fn make_hybrid(dir: &Path) -> PathBuf {
    let template = "<template xmlns=\"http://www.xfa.org/schema/xfa-template/3.3/\">\
        <subform name=\"form1\"><subform name=\"Page1\">\
        <field name=\"Name\"><ui><textEdit/></ui></field>\
        <field name=\"Note\"><ui><textEdit/></ui><bind match=\"none\"/></field>\
        </subform></subform></template>";
    let data = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\">\
        <xfa:data><form1><Page1><Name/></Page1></form1></xfa:data></xfa:datasets>";
    let widget = |name: &str, y: u32| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (form1[0].Page1[0].{name}[0]) /F 4 \
             /Rect [10 {y} 160 {}] /P 3 0 R >>",
            y + 20
        )
    };
    let objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Annots [6 0 R 7 0 R] >>".into(),
        "<< /Fields [6 0 R 7 0 R] /DA (/Helv 10 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> \
         /XFA [(preamble) 8 0 R (template) 9 0 R (datasets) 10 0 R (postamble) 11 0 R] >>"
            .into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        widget("Name", 150),
        widget("Note", 110),
        stream("", "<xdp:xdp xmlns:xdp=\"http://ns.adobe.com/xdp/\">"),
        stream("", template),
        stream("", data),
        stream("", "</xdp:xdp>"),
    ];
    write_pdf(dir, &objects)
}

/// #236: a hybrid form keeps its XFA part when filled in, its values written into it, which
/// `form list` says (not with `--json`, which only lists); a value the part can't keep takes
/// it away, and a note says why.
#[test]
fn a_hybrid_form_keeps_its_xfa_part_unless_a_value_cant_be_kept() {
    let dir = folder("hybrid");
    make_hybrid(&dir);
    let (code, _, err) = said(&run(&dir, &["form", "list", "in.pdf"]));
    assert_eq!(code, Some(0), "{err}");
    let listed = "note: the form also has an XFA part, for Adobe Reader; values filled in are \
                  written into it too";
    assert!(err.contains(listed), "{err}");
    let (code, _, err) = said(&run(&dir, &["form", "list", "in.pdf", "--json"]));
    assert_eq!((code, err.as_str()), (Some(0), ""));

    let name = "form1[0].Page1[0].Name[0]=Ada";
    let args = ["form", "fill", "in.pdf", "-o", "kept.pdf", "--set", name];
    let (code, _, err) = said(&run(&dir, &args));
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("XFA"), "{err}");
    let args = ["form", "reset", "kept.pdf", "-o", "reset.pdf"];
    let (code, _, err) = said(&run(&dir, &args));
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("XFA"), "{err}");
    for file in ["kept.pdf", "reset.pdf"] {
        let pdf = Pdf::open(dir.join(file), None).unwrap();
        assert!(pdf.has_xfa(), "{file}");
    }

    let note = "form1[0].Page1[0].Note[0]=x";
    let args = ["form", "fill", "in.pdf", "-o", "gone.pdf", "--set", note];
    let (code, _, err) = said(&run(&dir, &args));
    assert_eq!(code, Some(0), "{err}");
    let why = "note: the form's XFA part, for Adobe Reader, was removed, as it keeps no value for \
               the field \"form1[0].Page1[0].Note[0]\"";
    assert!(err.contains(why), "{err}");
    let pdf = Pdf::open(dir.join("gone.pdf"), None).unwrap();
    assert!(!pdf.has_xfa());
    assert_eq!(
        pdf.form_field("form1[0].Page1[0].Note[0]").unwrap().value,
        FieldValue::Text("x".into())
    );
}

/// A one-page form at `dir/in.pdf` made for Adobe Reader alone (an XFA form, #236): no
/// fields of its own, its XFA part's template, data and what Adobe Reader saved of its state
/// (the `form` packet), as Adobe's form designer and Reader write them.
fn make_xfa_only(dir: &Path) -> PathBuf {
    let template = "<template xmlns=\"http://www.xfa.org/schema/xfa-template/3.3/\">\
        <subform name=\"form1\"><subform name=\"Applicant\">\
        <field name=\"Name\"><ui><textEdit/></ui><caption><value><text>Your name</text>\
        </value></caption></field>\
        <field name=\"Pin\"><ui><passwordEdit/></ui></field>\
        <field name=\"Agree\"><ui><checkButton/></ui><items><text>1</text><text>0</text>\
        </items><assist><toolTip>I agree</toolTip></assist></field>\
        <exclGroup name=\"Size\"><field><ui><checkButton shape=\"round\"/></ui><items>\
        <text>S</text></items><caption><value><text>Small</text></value></caption></field>\
        <field><ui><checkButton shape=\"round\"/></ui><items><text>L</text></items><caption>\
        <value><text>Large</text></value></caption></field></exclGroup>\
        <field name=\"Note\"><ui><textEdit/></ui><bind match=\"none\"/></field></subform>\
        <subform name=\"Kids\"><subform name=\"Kid\"><occur min=\"1\" max=\"-1\"/>\
        <field name=\"First\"><ui><textEdit/></ui></field></subform></subform>\
        </subform></template>";
    let data = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"><xfa:data>\
        <form1><Applicant><Name>Ada</Name><Pin>1234</Pin><Agree>1</Agree><Size>L</Size>\
        </Applicant><Kids><Kid><First>Bo</First></Kid><Kid><First>Cy</First></Kid></Kids>\
        </form1></xfa:data></xfa:datasets>";
    let state = "<form xmlns=\"http://www.xfa.org/schema/xfa-form/2.8/\"><subform name=\"form1\">\
        <subform name=\"Applicant\"><field name=\"Note\"><value><text>kept aside</text></value>\
        </field></subform></subform></form>";
    let objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R /NeedsRendering true >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] >>".into(),
        "<< /Fields [] /XFA [(preamble) 5 0 R (template) 6 0 R (datasets) 7 0 R (form) 8 0 R \
         (postamble) 9 0 R] >>"
            .into(),
        stream("", "<xdp:xdp xmlns:xdp=\"http://ns.adobe.com/xdp/\">"),
        stream("", template),
        stream("", data),
        stream("", state),
        stream("", "</xdp:xdp>"),
    ];
    write_pdf(dir, &objects)
}

/// #236: an XFA-only form's answers are listed read only, the question each asks beside it,
/// and exported as JSON, the password's left out, as a data file leaves them; FDF and XFDF,
/// which fill fields LimarePDF can't, are refused, as filling it in is. `form list` listed
/// no fields.
#[test]
fn an_xfa_only_form_s_answers_are_listed_and_exported_read_only() {
    let dir = folder("xfa-only");
    make_xfa_only(&dir);
    let (code, out, err) = said(&run(&dir, &["form", "list", "in.pdf"]));
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "form1[0].Applicant[0].Name[0] [text] = \"Ada\" (\"Your name\")\n\
         form1[0].Applicant[0].Pin[0] [password] = \"1234\" (\"Pin\")\n\
         form1[0].Applicant[0].Agree[0] [checkbox] = on (\"I agree\")\n\
         form1[0].Applicant[0].Size[0] [radio] = \"Large\" (\"Size\")\n\
         form1[0].Applicant[0].Note[0] [text] = \"kept aside\" (\"Note\", kept by Adobe Reader \
         outside the form's data)\n\
         form1[0].Kids[0].Kid[0].First[0] [text] = \"Bo\" (\"First\")\n\
         form1[0].Kids[0].Kid[1].First[0] [text] = \"Cy\" (\"First\")\n"
    );
    let note = "note: this form was made for Adobe Reader (an XFA form): its answers are listed \
                from its data, read only";
    assert!(err.contains(note), "{err}");

    let (code, out, err) = said(&run(&dir, &["form", "list", "in.pdf", "--json"]));
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let listed: serde_json::Value = serde_json::from_str(&out).unwrap();
    let want = serde_json::json!({
        "form1[0].Applicant[0].Name[0]": "Ada",
        "form1[0].Applicant[0].Pin[0]": "1234",
        "form1[0].Applicant[0].Agree[0]": true,
        "form1[0].Applicant[0].Size[0]": "L",
        "form1[0].Applicant[0].Note[0]": "kept aside",
        "form1[0].Kids[0].Kid[0].First[0]": "Bo",
        "form1[0].Kids[0].Kid[1].First[0]": "Cy",
    });
    assert_eq!(listed, want);

    for (args, file) in [
        (&["-o", "answers.json"][..], "answers.json"),
        (&["-o", "answers.txt", "--format", "json"], "answers.txt"),
    ] {
        let res = run(&dir, &[&["form", "export", "in.pdf"], args].concat());
        let (code, out, err) = said(&res);
        assert_eq!(code, Some(0), "{file}: {err}");
        assert_eq!(out, format!("exported 6 answer(s) as JSON to {file}\n"));
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        let mut without = want.clone();
        let pin = "form1[0].Applicant[0].Pin[0]";
        without.as_object_mut().unwrap().remove(pin);
        let got: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(got, without);
    }

    for (args, says) in [
        (
            &["form", "export", "in.pdf", "-o", "data.fdf"][..],
            "its answers can be exported only as JSON",
        ),
        (
            &["form", "fill", "in.pdf", "--set", "x=y", "-o", "out.pdf"],
            "LimarePDF can't fill them in or change them; `form list` lists its answers, read only",
        ),
    ] {
        let (code, out, err) = said(&run(&dir, args));
        assert_eq!((code, out.as_str()), (Some(1), ""), "{args:?}");
        assert!(err.contains(says), "{args:?}: {err}");
    }
    assert!(!dir.join("data.fdf").exists());
    assert!(!dir.join("out.pdf").exists());
}

/// `res`'s exit code, standard output and standard error.
fn said(res: &Output) -> (Option<i32>, String, String) {
    let out = String::from_utf8_lossy(&res.stdout).into_owned();
    let err = String::from_utf8_lossy(&res.stderr).into_owned();
    (res.status.code(), out, err)
}

/// `form export` writes the form's values as FDF or XFDF, naming the PDF by its name alone,
/// or as JSON (#236), by the output's ending or `--format`, and `form fill --values` takes
/// each back, told apart by what it holds; the read-only field given the value it holds is
/// left (#233). JSON leaves a password field out, as a data file does. An ending that names
/// no format, without `--format`, is refused.
#[test]
fn exported_values_fill_the_form_back_in_each_format() {
    let dir = folder("export");
    make_read_only(&dir);
    let res = run(
        &dir,
        &[
            "form",
            "fill",
            "in.pdf",
            "--set",
            "Name=Bert",
            "-o",
            "bert.pdf",
        ],
    );
    assert_eq!(res.status.code(), Some(0), "{}", said(&res).2);
    for (args, file, starts) in [
        (&["-o", "data.fdf"][..], "data.fdf", "%FDF-1.2"),
        (&["-o", "data.xfdf"], "data.xfdf", "<?xml"),
        // What a file holds goes before its name.
        (&["-o", "data.txt", "--format", "xfdf"], "data.txt", "<?xml"),
        (&["-o", "data.json"], "data.json", "{"),
        (&["-o", "data.out", "--format", "json"], "data.out", "{"),
        // Sheets (#428): a row of names, then one of values.
        (
            &["-o", "data.csv"],
            "data.csv",
            "\u{FEFF}Reference,Name\r\n",
        ),
        (
            &["-o", "tabs.txt"],
            "tabs.txt",
            "\u{FEFF}Reference\tName\r\n",
        ),
        // Read back by the delimiter its first row has, whatever its name.
        (
            &["-o", "tabs.csv", "--format", "text"],
            "tabs.csv",
            "\u{FEFF}Reference\tName\r\n",
        ),
        (
            &["-o", "commas.txt", "--format", "csv"],
            "commas.txt",
            "\u{FEFF}Reference,Name\r\n",
        ),
    ] {
        let res = run(&dir, &[&["form", "export", "bert.pdf"], args].concat());
        let (code, out, err) = said(&res);
        assert_eq!(code, Some(0), "{file}: {err}");
        assert!(out.starts_with("exported 2 field value(s) as "), "{out}");
        let bytes = std::fs::read(dir.join(file)).unwrap();
        assert!(bytes.starts_with(starts.as_bytes()), "{file}");
        // Form data names the PDF its values are for; JSON and sheets are values alone.
        assert_eq!(
            String::from_utf8_lossy(&bytes).contains("bert.pdf"),
            starts.starts_with(['%', '<']),
            "{file}"
        );
        let filled = format!("from-{file}.pdf");
        let res = run(
            &dir,
            &["form", "fill", "in.pdf", "--values", file, "-o", &filled],
        );
        let (code, out, err) = said(&res);
        assert_eq!(code, Some(0), "{file}: {err}");
        assert!(
            out.starts_with("filled 1 field(s); left 1 read-only field(s) as they were; wrote "),
            "{file}: {out}"
        );
        let pdf = Pdf::open(dir.join(&filled), None).unwrap();
        let name = pdf.form_field("Name").unwrap();
        assert_eq!(name.value, FieldValue::Text("Bert".into()), "{file}");
    }
    let res = run(&dir, &["form", "export", "bert.pdf", "-o", "data.dat"]);
    let (code, _, err) = said(&res);
    assert_eq!(code, Some(1));
    assert!(
        err.contains("give --format fdf, xfdf, csv, text or json"),
        "{err}"
    );
    assert!(!dir.join("data.dat").exists());

    let objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R 5 0 R] >>".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (User) /V (ada) /F 4 \
         /Rect [25 100 170 120] /P 3 0 R >>"
            .into(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Secret) /Ff 8192 /V (pw) /F 4 \
         /Rect [25 70 170 90] /P 3 0 R >>"
            .into(),
    ];
    write_pdf(&dir, &objects);
    let res = run(&dir, &["form", "export", "in.pdf", "-o", "secret.json"]);
    let (code, out, err) = said(&res);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(out, "exported 1 field value(s) as JSON to secret.json\n");
    let text = std::fs::read_to_string(dir.join("secret.json")).unwrap();
    assert_eq!(text, "{\n  \"User\": \"ada\"\n}");
}

/// Values that don't fit are each listed and nothing is written, unless `--partial`, which
/// fills the others in and lists those it didn't. What a data file holds besides values is
/// said and not taken. A `--set` takes the place of the file's value for its field (#233).
#[test]
fn values_that_dont_fit_are_listed_and_partial_fills_the_rest() {
    let dir = folder("partial");
    make_read_only(&dir);
    let xfdf = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <xfdf xmlns=\"http://ns.adobe.com/xfdf/\"><fields>\
        <field name=\"Name\"><value>Cy</value></field>\
        <field name=\"Phone\"><value>555-0100</value></field>\
        <field name=\"Reference\"><value>A-200</value></field>\
        </fields><annots><text page=\"0\" rect=\"0,0,10,10\"/></annots></xfdf>";
    std::fs::write(dir.join("data.xfdf"), xfdf).unwrap();
    let fill = |extra: &[&str]| {
        let args = [&["form", "fill", "in.pdf", "--values", "data.xfdf"], extra].concat();
        said(&run(&dir, &args))
    };
    let note = "note: data.xfdf: It holds a comment, which wasn't imported";

    let (code, out, err) = fill(&["-o", "out.pdf"]);
    assert_eq!(code, Some(1), "{err}");
    assert_eq!(out, "");
    assert!(
        err.contains(
            "2 values couldn't be filled in:\n  - \"Phone\" isn't a field of this form\n  - the \
             field \"Reference\" is read-only\nNothing was written. Add --partial"
        ),
        "{err}"
    );
    assert!(err.contains(note), "{err}");
    assert!(!dir.join("out.pdf").exists());

    let (code, out, err) = fill(&["--partial", "-o", "out.pdf"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.starts_with("filled 1 field(s); wrote "), "{out}");
    assert!(
        err.contains("warning: 2 values weren't filled in:\n  - \"Phone\""),
        "{err}"
    );
    assert!(err.contains(note), "{err}");
    let pdf = Pdf::open(dir.join("out.pdf"), None).unwrap();
    let value = |name: &str| pdf.form_field(name).unwrap().value;
    assert_eq!(value("Name"), FieldValue::Text("Cy".into()));
    assert_eq!(value("Reference"), FieldValue::Text("A-100".into()));
    assert!(pdf.annotations().is_empty(), "no comment taken");

    // The file's value for Reference set aside for --set's, its own given as it is.
    let (code, out, err) = fill(&["--set", "Reference=A-100", "--partial", "-o", "set.pdf"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.starts_with("filled 1 field(s); left 1 read-only field(s) as they were; wrote "),
        "{out}"
    );
    assert!(
        err.contains("warning: 1 value wasn't filled in:\n  - \"Phone\""),
        "{err}"
    );
    assert!(!err.contains("read-only"), "{err}");
}

/// A values file of no kind LimarePDF reads, a PDF among them, is refused naming the kinds
/// it takes, and a document without a form has no values to export (#233).
#[test]
fn other_files_and_documents_without_a_form_are_refused() {
    let dir = folder("refused");
    make_read_only(&dir);
    std::fs::write(dir.join("values.dat"), "Name,Bert\n").unwrap();
    std::fs::copy(dir.join("in.pdf"), dir.join("other.pdf")).unwrap();
    for values in ["values.dat", "other.pdf"] {
        let res = run(
            &dir,
            &[
                "form", "fill", "in.pdf", "--values", values, "-o", "out.pdf",
            ],
        );
        let (code, _, err) = said(&res);
        assert_eq!(code, Some(1), "{values}");
        assert!(err.contains("holds no values LimarePDF reads"), "{err}");
        assert!(
            err.contains("a JSON object") && err.contains("FDF or XFDF"),
            "{err}"
        );
        assert!(!dir.join("out.pdf").exists(), "{values}");
    }
    // A sheet named so, but a row of names alone (#428).
    std::fs::write(dir.join("values.csv"), "Name,Bert\n").unwrap();
    let args = ["form", "fill", "in.pdf", "--values", "values.csv"];
    let res = run(&dir, &[&args[..], &["-o", "out.pdf"]].concat());
    let (code, _, err) = said(&res);
    assert_eq!(code, Some(1));
    assert!(err.contains("values.csv holds no values"), "{err}");
    assert!(!dir.join("out.pdf").exists());
    write_pdf(
        &dir,
        &[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".into(),
        ],
    );
    let res = run(&dir, &["form", "export", "in.pdf", "-o", "data.fdf"]);
    let (code, _, err) = said(&res);
    assert_eq!(code, Some(1));
    assert!(err.contains("has no form fields"), "{err}");
    assert!(!dir.join("data.fdf").exists());
}

/// `form gather` puts filled-in forms' values into one sheet, a row each, the files that
/// aren't forms listed and left out, and adds to a sheet with `--append`; `form fill --values`
/// takes a sheet's row, `--row` choosing among several, which are listed to choose from when
/// none is chosen (#428).
#[test]
fn gathered_forms_make_a_sheet_whose_rows_fill_the_form_in() {
    let dir = folder("gather");
    make_read_only(&dir);
    for name in ["Bert", "Cy"] {
        let set = format!("Name={name}");
        let out = format!("{}.pdf", name.to_lowercase());
        let res = run(&dir, &["form", "fill", "in.pdf", "--set", &set, "-o", &out]);
        assert_eq!(res.status.code(), Some(0), "{}", said(&res).2);
    }
    std::fs::write(dir.join("notes.pdf"), "not a document").unwrap();
    let gather = |args: &[&str]| said(&run(&dir, &[&["form", "gather"], args].concat()));

    let (code, out, err) = gather(&["bert.pdf", "notes.pdf", "cy.pdf", "-o", "answers.csv"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "gathered 2 form(s) into answers.csv, which holds 2 row(s)\n"
    );
    assert!(
        err.starts_with("warning: notes.pdf was left out: it isn't a PDF"),
        "{err}"
    );
    let sheet = std::fs::read_to_string(dir.join("answers.csv")).unwrap();
    assert_eq!(
        sheet,
        "\u{FEFF}File,Reference,Name\r\nbert.pdf,A-100,Bert\r\ncy.pdf,A-100,Cy\r\n"
    );

    let fill = |args: &[&str]| {
        let args = [&["form", "fill", "in.pdf", "--values", "answers.csv"], args].concat();
        said(&run(&dir, &args))
    };
    let (code, _, err) = fill(&["-o", "out.pdf"]);
    assert_eq!(code, Some(1));
    assert!(
        err.contains(
            "answers.csv has 2 rows of values: choose one with --row N\n  1: bert.pdf, A-100, \
             Bert\n  2: cy.pdf, A-100, Cy"
        ),
        "{err}"
    );
    let (code, _, err) = fill(&["--row", "3", "-o", "out.pdf"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("--row takes 1 to 2, not 3"), "{err}");
    assert!(!dir.join("out.pdf").exists());
    let (code, out, err) = fill(&["--row", "2", "-o", "out.pdf"]);
    assert_eq!(code, Some(0), "{err}");
    // The File column names the file the row came from: not a field, so nothing to say.
    assert_eq!(err, "");
    assert!(
        out.starts_with("filled 1 field(s); left 1 read-only field(s) as they were; wrote "),
        "{out}"
    );
    let pdf = Pdf::open(dir.join("out.pdf"), None).unwrap();
    assert_eq!(
        pdf.form_field("Name").unwrap().value,
        FieldValue::Text("Cy".into())
    );
    // --row is for sheets.
    let res = run(&dir, &["form", "export", "bert.pdf", "-o", "bert.fdf"]);
    assert_eq!(res.status.code(), Some(0));
    let res = run(
        &dir,
        &[
            "form", "fill", "in.pdf", "--values", "bert.fdf", "--row", "1", "-o", "x.pdf",
        ],
    );
    let (code, _, err) = said(&res);
    assert_eq!(code, Some(1));
    assert!(err.contains("--row chooses a row of a sheet"), "{err}");

    // Added to: its rows first; a new sheet when there is none, tab-delimited by its name.
    let (code, out, err) = gather(&["in.pdf", "-o", "answers.csv", "--append"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "gathered 1 form(s) into answers.csv, which holds 3 row(s)\n"
    );
    let sheet = std::fs::read_to_string(dir.join("answers.csv")).unwrap();
    assert!(
        sheet.ends_with("cy.pdf,A-100,Cy\r\nin.pdf,A-100,Ann\r\n"),
        "{sheet:?}"
    );
    let (code, _, err) = gather(&["in.pdf", "-o", "new.txt", "--append"]);
    assert_eq!(code, Some(0), "{err}");
    let sheet = std::fs::read_to_string(dir.join("new.txt")).unwrap();
    assert_eq!(
        sheet,
        "\u{FEFF}File\tReference\tName\r\nin.pdf\tA-100\tAnn\r\n"
    );

    // Nothing gathered: nothing written. A sheet is named .csv or .txt.
    let (code, _, err) = gather(&["notes.pdf", "-o", "none.csv"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("warning: notes.pdf was left out"), "{err}");
    assert!(
        err.contains("no form's values were gathered, so none.csv wasn't written"),
        "{err}"
    );
    assert!(!dir.join("none.csv").exists());
    let (code, _, err) = gather(&["bert.pdf", "-o", "sheet.pdf"]);
    assert_eq!(code, Some(1));
    assert!(
        err.contains("a sheet is written as CSV (a name ending in .csv)"),
        "{err}"
    );
    assert!(!dir.join("sheet.pdf").exists());
    // Nor is it one of the forms gathered.
    std::fs::copy(dir.join("answers.csv"), dir.join("copy.csv")).unwrap();
    let before = std::fs::read(dir.join("copy.csv")).unwrap();
    let (code, _, err) = gather(&["bert.pdf", "copy.csv", "-o", "./copy.csv"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("must be saved to another file"), "{err}");
    assert_eq!(std::fs::read(dir.join("copy.csv")).unwrap(), before);
}
