//! Fuzzed bytes as a document's XMP metadata (#255), beside document information of its own:
//! read, changed as the app changes it (the title, a custom property, the first field that
//! can be changed, a field added) and saved. Read again, the document shows the change; a
//! packet that could be read still can, with the field added in it. What can't be read is
//! left as it is, the change going to the document information alone. The bytes are read as
//! a template too, and a template made of the document reads back. Core's metadata tests
//! seed it (`seeds::seed`).
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::metadata::{self as md, Field, Template, Value};
use limarepdf_core::Pdf;

/// The field added, with characters XML has to escape.
const SOURCE: &str = "fuzz <&> \"source\"";

/// A one-page PDF whose XMP metadata is `xmp`, stored as it is, with document information.
fn with_xmp(xmp: &[u8]) -> Vec<u8> {
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /Metadata 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".to_vec(),
        [
            format!(
                "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n",
                xmp.len()
            )
            .as_bytes(),
            xmp,
            b"\nendstream",
        ]
        .concat(),
        b"<< /Title (Old title) /Ref (A-7) /ModDate (D:20000101000000Z) >>".to_vec(),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend_from_slice(o);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    let size = objects.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for o in offsets {
        pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n")
            .as_bytes(),
    );
    pdf
}

fuzz_target!(|data: &[u8]| {
    let _ = Template::read(data);
    let Ok(mut p) = Pdf::from_bytes(&with_xmp(data), None) else {
        return;
    };
    let mut m = p.metadata();
    let readable = m.unreadable.is_none();
    m.info.title = Some("Fuzzed title".into());
    m.custom.retain(|(n, _)| n != "Fuzzed");
    m.custom.push(("Fuzzed".into(), "yes".into()));
    if let Some(f) = m.fields.iter_mut().find(|f| f.value.editable()) {
        f.value = f.value.with_shown("changed; twice");
    }
    m.fields.retain(|f| !(f.ns == md::DC && f.name == "source"));
    m.fields
        .push(Field::new(md::DC, "source", Value::Text(SOURCE.into())));
    // Whatever names the document has stay as they are, so a change to it is never refused.
    p.set_metadata(&m).expect("the change");
    p.stamp_modified().expect("the date");
    let bytes = p.to_bytes().expect("saved");
    let back = Pdf::from_bytes(&bytes, None).expect("opened again");
    let b = back.metadata();
    assert_eq!(b.info.title.as_deref(), Some("Fuzzed title"));
    assert!(
        b.custom.contains(&("Fuzzed".into(), "yes".into())),
        "{:?}",
        b.custom
    );
    if readable {
        assert_eq!(b.unreadable, None, "the packet written can't be read");
        let source = (b.fields.iter())
            .find(|f| f.ns == md::DC && f.name == "source")
            .expect("the field added");
        assert_eq!(source.value.shown(), SOURCE);
    }
    let t = back.template_of(&b);
    Template::read(&t.to_xmp()).expect("a template written reads");
});
