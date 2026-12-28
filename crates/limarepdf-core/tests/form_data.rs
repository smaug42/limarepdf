//! Form data files (#233): FDF and XFDF written and read again, files as other programs write
//! them, what is left out of them, and what is refused.

use crate::common;

use common::saved::{tools, Saved};
use limarepdf_core::{
    write_form_data, DataFormat, DataLeftOut, DataValue, FieldProperties, FieldValue, FillRefused,
    FormData, KindProperties, NewField, Pdf, MAX_DATA_BYTES,
};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};

/// Reads `bytes` as a data file, keeping them as a seed for the `form_data` fuzz target.
fn parse(bytes: &[u8]) -> limarepdf_core::Result<(DataFormat, FormData)> {
    common::seeds::seed("form_data", bytes);
    limarepdf_core::read_form_data(bytes)
}

fn text(s: &str) -> DataValue {
    DataValue::Text(s.to_string())
}

fn values(d: &FormData) -> Vec<(&str, &DataValue)> {
    d.values.iter().map(|(n, v)| (n.as_str(), v)).collect()
}

/// A value of every kind, nested names, and text that needs escaping in both formats.
fn every_kind() -> FormData {
    FormData {
        values: vec![
            ("name".into(), text("Ada Lovelace")),
            ("address.city".into(), text("Montréal")),
            ("address.street".into(), text("1 (Main) St \\ back")),
            ("address.unit.number".into(), text("4")),
            (
                "notes".into(),
                text("line one\r\nline two\rthree\n\tend <&>\"' )("),
            ),
            ("agree".into(), DataValue::State("Yes".into())),
            ("colour".into(), DataValue::State("Off".into())),
            (
                "state with space".into(),
                DataValue::State("Oui merci#".into()),
            ),
            (
                "toppings".into(),
                DataValue::Choices(vec!["Cheese".into(), "Olives".into()]),
            ),
            ("nothing".into(), DataValue::Choices(vec![])),
            ("cjk".into(), text("東京 🙂")),
            ("empty".into(), text("")),
        ],
        file: Some("form (2).pdf".into()),
        ids: Some([vec![0xA1, 0x00, 0xFF], vec![0x01, 0x02]]),
        ..Default::default()
    }
}

#[test]
fn fdf_carries_every_kind_of_value_both_ways() {
    let data = every_kind();
    let written = write_form_data(&data, DataFormat::Fdf).unwrap();
    assert!(written.left_out.is_empty(), "{:?}", written.left_out);
    assert!(written.bytes.starts_with(b"%FDF-1.2"));
    assert!(written.bytes.trim_ascii_end().ends_with(b"%%EOF"));
    let (format, read) = parse(&written.bytes).unwrap();
    assert_eq!(format, DataFormat::Fdf);
    assert_eq!(read, data);
}

#[test]
fn xfdf_carries_every_kind_of_value_both_ways() {
    let data = every_kind();
    let written = write_form_data(&data, DataFormat::Xfdf).unwrap();
    assert!(written.left_out.is_empty(), "{:?}", written.left_out);
    let (format, read) = parse(&written.bytes).unwrap();
    assert_eq!(format, DataFormat::Xfdf);
    // XFDF can't tell a state from text, and writes no choices as one empty value.
    let mut want = data.clone();
    for (_, v) in &mut want.values {
        match v {
            DataValue::State(s) => *v = DataValue::Text(s.clone()),
            DataValue::Choices(c) if c.is_empty() => *v = text(""),
            _ => {}
        }
    }
    assert_eq!(read, want);
}

#[test]
fn an_fdf_file_nests_names_by_their_parts() {
    let written = write_form_data(&every_kind(), DataFormat::Fdf).unwrap();
    let mut bytes = written.bytes;
    bytes[..5].copy_from_slice(b"%PDF-");
    let doc = Document::load_mem(&bytes).unwrap();
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let fdf = doc.get_dictionary(root).unwrap().get(b"FDF").unwrap();
    let fields = fdf
        .as_dict()
        .unwrap()
        .get(b"Fields")
        .unwrap()
        .as_array()
        .unwrap();
    let name = |o: &Object| {
        o.as_dict()
            .unwrap()
            .get(b"T")
            .unwrap()
            .as_str()
            .unwrap()
            .to_vec()
    };
    let address = fields.iter().find(|f| name(f) == b"address").unwrap();
    let kids = address
        .as_dict()
        .unwrap()
        .get(b"Kids")
        .unwrap()
        .as_array()
        .unwrap();
    let kid_names: Vec<Vec<u8>> = kids.iter().map(name).collect();
    assert_eq!(kid_names, [&b"city"[..], b"street", b"unit"]);
    assert!(!address.as_dict().unwrap().has(b"V"));
    // A state is a name, so that a checkbox's "on" reads as its state in every reader.
    let agree = fields.iter().find(|f| name(f) == b"agree").unwrap();
    let v = agree.as_dict().unwrap().get(b"V").unwrap();
    assert_eq!(v.as_name().unwrap(), b"Yes");
}

#[test]
fn an_xfdf_file_nests_names_by_their_parts() {
    let written = write_form_data(&every_kind(), DataFormat::Xfdf).unwrap();
    let s = String::from_utf8(written.bytes).unwrap();
    assert!(
        s.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"),
        "{s}"
    );
    assert!(s.contains("<xfdf xmlns=\"http://ns.adobe.com/xfdf/\" xml:space=\"preserve\">"));
    assert!(s.contains("<f href=\"form (2).pdf\"/>"), "{s}");
    assert!(
        s.contains("<ids original=\"A100FF\" modified=\"0102\"/>"),
        "{s}"
    );
    assert!(s.contains("<field name=\"address\">\n<field name=\"city\"><value>Montréal</value>"));
    assert!(s.contains("<value>line one&#13;&#10;line two&#13;three&#10;&#9;end &lt;&amp;&gt;"));
}

/// An FDF file as text, with a cross-reference table giving each object's place.
fn fdf_with_table(objects: &[&str], trailer: &str) -> Vec<u8> {
    let mut out = b"%FDF-1.2\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for a in at {
        out.extend(format!("{a:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n{trailer}\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

/// What Acrobat writes for a form's data: the fields nested, states as names, the PDF's
/// file name and identifier.
const ACROBAT_FDF: &str = "<</FDF<</F(applicant.pdf)/Fields[<</T(agree)/V/Yes>>\
    <</Kids[<</T(city)/V(Victoria)>><</T(postal code)/V(V8W 1A1)>>]/T(address)>>\
    <</T(name)/V(Ada \\(Countess\\) Lovelace)>><</T(toppings)/V[(Cheese)(Olives)]>>\
    <</T(choice)/V/1>>]/ID[<7A0631678ED475F0898815F0A818CFA1><BEF7724317B311718E8675B677EF9B4E>]\
    /UF(applicant.pdf)>>/Type/Catalog>>";

fn acrobat_values() -> Vec<(&'static str, DataValue)> {
    vec![
        ("agree", DataValue::State("Yes".into())),
        ("address.city", text("Victoria")),
        ("address.postal code", text("V8W 1A1")),
        ("name", text("Ada (Countess) Lovelace")),
        (
            "toppings",
            DataValue::Choices(vec!["Cheese".into(), "Olives".into()]),
        ),
        ("choice", DataValue::State("1".into())),
    ]
}

#[test]
fn reads_an_fdf_file_as_acrobat_writes_it() {
    let bytes = fdf_with_table(&[ACROBAT_FDF], "<</Root 1 0 R>>");
    let (format, data) = parse(&bytes).unwrap();
    assert_eq!(format, DataFormat::Fdf);
    let want = acrobat_values();
    let want: Vec<(&str, &DataValue)> = want.iter().map(|(n, v)| (*n, v)).collect();
    assert_eq!(values(&data), want);
    assert_eq!(data.file.as_deref(), Some("applicant.pdf"));
    let ids = data.ids.unwrap();
    assert_eq!(ids[0][..2], [0x7A, 0x06]);
    assert_eq!(ids[1][..2], [0xBE, 0xF7]);
    assert!(data.left_out.is_empty(), "{:?}", data.left_out);
    assert!(data.unreadable.is_empty());
}

#[test]
fn reads_an_fdf_file_without_a_table() {
    // As many programs that write FDF leave it: no table, the trailer only.
    let bytes =
        format!("%FDF-1.2\n1 0 obj\n{ACROBAT_FDF}\nendobj\ntrailer\n<</Root 1 0 R>>\n%%EOF\n");
    let (_, data) = parse(bytes.as_bytes()).unwrap();
    assert_eq!(data.values.len(), acrobat_values().len());
    // And with something before its header, as PDF readers allow.
    let late = format!("\r\n\n{bytes}");
    assert_eq!(parse(late.as_bytes()).unwrap().1, data);
}

#[test]
fn only_values_are_taken_from_an_fdf_file() {
    let fdf = "<</FDF<</Fields[\
        <</T(name)/V(Ada)/A<</S/JavaScript/JS(app.alert\\(1\\))>>>>\
        <</T(total)/V(12)/AA<</K<</S/JavaScript/JS(1)>>>>/Ff 1>>\
        <</T(look)/V(x)/AP<</N 2 0 R>>/SetFf 4/ClrF 2>>\
        <</T(options)/V(b)/Opt[(a)(b)]>>\
        <</T(styled)/RV(<?xml version=\"1.0\"?><body xmlns=\"http://www.w3.org/1999/xhtml\">\
            <p>First</p><p>Second</p></body>)>>\
        <</T(both)/V(plain)/RV(<body><p>plain</p></body>)>>]\
        /JavaScript<</Doc 3 0 R>>/Annots[4 0 R 5 0 R]/Pages[6 0 R]/Status(Thanks)>>>>";
    let bytes = fdf_with_table(
        &[
            fdf,
            "<</Length 0>>stream\n\nendstream",
            "[(Alert)(app.alert\\(2\\))]",
            "<</Type/Annot/Subtype/Text/Page 0/Rect[0 0 10 10]/Contents(hi)>>",
            "<</Type/Annot/Subtype/Square/Page 0/Rect[0 0 10 10]>>",
            "<</Templates[]>>",
        ],
        "<</Root 1 0 R>>",
    );
    let (_, data) = parse(&bytes).unwrap();
    let names: Vec<&str> = values(&data).iter().map(|v| v.0).collect();
    assert_eq!(
        names,
        ["name", "total", "look", "options", "styled", "both"]
    );
    assert_eq!(data.values[4].1, text("First\rSecond"));
    assert_eq!(data.values[5].1, text("plain"));
    assert_eq!(
        data.left_out,
        DataLeftOut {
            scripts: 3,
            comments: 2,
            field_changes: 3,
            styled: 2,
            other: 1,
        }
    );
    let said = data.left_out.sentences().join(" ");
    for part in ["scripts", "2 comments", "3 fields", "2 values had", "pages"] {
        assert!(said.contains(part), "{said}");
    }
    let one = DataLeftOut {
        comments: 1,
        field_changes: 1,
        styled: 1,
        ..Default::default()
    };
    assert_eq!(
        one.sentences(),
        [
            "It holds a comment, which wasn't imported: only form values are.",
            "It would change how a field looks or works; only its value was taken.",
            "One value had text styling, which wasn't kept.",
        ]
    );
}

#[test]
fn text_in_another_encoding_is_named_not_misread() {
    let fdf = "<</FDF<</Encoding/Shift-JIS/Fields[<</T(city)/V(\\223\\214\\213\\236)>>\
        <</T(code)/V(ABC)>><</T(unicode)/V<FEFF6771>>>]>>>>";
    let bytes = fdf_with_table(&[fdf], "<</Root 1 0 R>>");
    let (_, data) = parse(&bytes).unwrap();
    assert_eq!(
        values(&data),
        [("code", &text("ABC")), ("unicode", &text("東"))]
    );
    assert_eq!(data.unreadable.len(), 1);
    assert_eq!(data.unreadable[0].0, "city");
    assert!(data.unreadable[0].1.contains("encoding"));
}

#[test]
fn values_of_no_kind_a_field_takes_are_named() {
    let fdf = "<</FDF<</Fields[<</T(a)/V true>><</T(b)/V[(x) 3]>><</V(no name)>><</T(c)/V 7>>]>>>>";
    let bytes = fdf_with_table(&[fdf], "<</Root 1 0 R>>");
    let (_, data) = parse(&bytes).unwrap();
    assert_eq!(values(&data), [("c", &text("7"))]);
    let named: Vec<&str> = data.unreadable.iter().map(|u| u.0.as_str()).collect();
    assert_eq!(named, ["a", "b", ""]);
}

#[test]
fn an_encrypted_fdf_file_is_refused() {
    let bytes = fdf_with_table(
        &[
            "<</FDF<</Fields[<</T(a)/V(secret)>>]>>>>",
            "<</Filter/Standard/V 1/R 2/P -4\
             /O<0000000000000000000000000000000000000000000000000000000000000000>\
             /U<1111111111111111111111111111111111111111111111111111111111111111>>>",
        ],
        "<</Root 1 0 R/Encrypt 2 0 R/ID[<01><01>]>>",
    );
    let e = parse(&bytes).unwrap_err().to_string();
    assert!(e.contains("encrypted"), "{e}");
}

#[test]
fn a_damaged_fdf_file_is_refused_saying_so() {
    let e = parse(b"%FDF-1.2\nnothing here\n%%EOF\n")
        .unwrap_err()
        .to_string();
    assert!(e.contains("damaged"), "{e}");
}

/// An FDF file whose fields are `levels` deep, one in each, the last with a value.
fn nested_fdf(levels: usize) -> Vec<u8> {
    let mut field = "<</T(f)/V(x)>>".to_string();
    for _ in 1..levels {
        field = format!("<</T(f)/Kids[{field}]>>");
    }
    fdf_with_table(
        &[&format!("<</FDF<</Fields[{field}]>>>>")],
        "<</Root 1 0 R>>",
    )
}

#[test]
fn fields_nested_too_deeply_are_refused() {
    let (_, data) = parse(&nested_fdf(32)).unwrap();
    assert_eq!(data.values[0].0, vec!["f"; 32].join("."));
    let e = parse(&nested_fdf(40)).unwrap_err().to_string();
    assert!(e.contains("nested more than 32 levels"), "{e}");
    let mut xml = "<field name=\"f\"><value>x</value></field>".to_string();
    for _ in 1..40 {
        xml = format!("<field name=\"f\">{xml}</field>");
    }
    let xfdf = format!("<xfdf xmlns=\"http://ns.adobe.com/xfdf/\"><fields>{xml}</fields></xfdf>");
    let e = parse(xfdf.as_bytes()).unwrap_err().to_string();
    assert!(e.contains("nested more than 32 levels"), "{e}");
}

#[test]
fn fields_that_share_their_kids_over_and_over_are_refused() {
    // Thirty levels, each field's two kids the same field: a billion fields to follow.
    let mut doc = Document::new();
    let mut kid = doc.add_object(
        dictionary! { "T" => Object::string_literal("a"), "V" => Object::string_literal("x") },
    );
    for _ in 0..30 {
        kid = doc.add_object(dictionary! {
            "Kids" => vec![Object::Reference(kid), Object::Reference(kid)],
        });
    }
    let fdf = dictionary! { "Fields" => vec![Object::Reference(kid)] };
    let root = doc.add_object(dictionary! { "FDF" => fdf });
    doc.trailer.set("Root", root);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes[..5].copy_from_slice(b"%FDF-");
    let e = parse(&bytes).unwrap_err().to_string();
    assert!(
        e.contains("too complex") || e.contains("more than 10000 fields"),
        "{e}"
    );
}

#[test]
fn more_values_than_a_form_holds_are_refused() {
    let many = |n: usize| FormData {
        values: (0..n).map(|i| (format!("f{i}"), text("x"))).collect(),
        ..Default::default()
    };
    for format in [DataFormat::Fdf, DataFormat::Xfdf] {
        let fits = write_form_data(&many(10_000), format).unwrap();
        assert_eq!(parse(&fits.bytes).unwrap().1.values.len(), 10_000);
        let over = write_form_data(&many(10_001), format).unwrap();
        let e = parse(&over.bytes).unwrap_err().to_string();
        assert!(e.contains("more than 10000 fields"), "{format:?}: {e}");
    }
}

#[test]
fn a_file_larger_than_any_forms_data_is_refused() {
    let mut big = b"%FDF-1.2\n".to_vec();
    big.resize(MAX_DATA_BYTES + 1, b' ');
    let e = parse(&big).unwrap_err().to_string();
    assert!(e.contains("larger than LimarePDF reads"), "{e}");
}

/// What Acrobat writes for a form's data as XFDF.
const ACROBAT_XFDF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<xfdf xmlns="http://ns.adobe.com/xfdf/" xml:space="preserve"><fields><field name="address"><field name="city"><value>Victoria</value></field>
<field name="postal code"><value>V8W 1A1</value></field>
</field>
<field name="agree"><value>Yes</value></field>
<field name="notes"><value>one&#13;two
three</value></field>
<field name="toppings"><value>Cheese</value><value>Olives</value></field>
<field name="styled"><value-richtext><body xmlns="http://www.w3.org/1999/xhtml"><p>First <span style="font-weight:bold">bold</span></p><p>Second</p></body></value-richtext></field>
<field name="flat.dotted"><value>yes</value></field>
<field name="empty"/>
</fields>
<annots><text page="0" rect="0,0,10,10"/><square page="0" rect="0,0,10,10"/></annots>
<f href="applicant.pdf"/>
<ids original="7A0631678ED475F0" modified="BEF7724317B31171"/>
</xfdf>
"#;

#[test]
fn reads_an_xfdf_file_as_acrobat_writes_it() {
    let (format, data) = parse(ACROBAT_XFDF.as_bytes()).unwrap();
    assert_eq!(format, DataFormat::Xfdf);
    assert_eq!(
        values(&data),
        [
            ("address.city", &text("Victoria")),
            ("address.postal code", &text("V8W 1A1")),
            ("agree", &text("Yes")),
            // A written line break is a line feed in XML; a carriage return is kept as written.
            ("notes", &text("one\rtwo\nthree")),
            (
                "toppings",
                &DataValue::Choices(vec!["Cheese".into(), "Olives".into()])
            ),
            ("styled", &text("First bold\rSecond")),
            ("flat.dotted", &text("yes")),
        ]
    );
    assert_eq!(data.file.as_deref(), Some("applicant.pdf"));
    assert_eq!(
        data.ids.as_ref().unwrap()[0],
        [0x7A, 0x06, 0x31, 0x67, 0x8E, 0xD4, 0x75, 0xF0]
    );
    assert_eq!(
        data.left_out,
        DataLeftOut {
            comments: 2,
            styled: 1,
            ..Default::default()
        }
    );
}

#[test]
fn xfdf_is_read_without_its_namespace_and_in_utf16() {
    let plain = r#"<xfdf><fields><field name="a"><value>Ünïcödé</value></field></fields></xfdf>"#;
    let (_, data) = parse(plain.as_bytes()).unwrap();
    assert_eq!(values(&data), [("a", &text("Ünïcödé"))]);
    for be in [false, true] {
        let mut utf16 = if be {
            vec![0xFE, 0xFF]
        } else {
            vec![0xFF, 0xFE]
        };
        for u in plain.encode_utf16() {
            utf16.extend(if be { u.to_be_bytes() } else { u.to_le_bytes() });
        }
        assert_eq!(parse(&utf16).unwrap().1, data);
    }
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend(plain.bytes());
    assert_eq!(parse(&bom).unwrap().1, data);
}

#[test]
fn xfdf_with_a_document_type_declaration_is_refused() {
    // A file that would grow to gigabytes if its entities were expanded.
    let laughs = r#"<?xml version="1.0"?>
<!DOCTYPE xfdf [
 <!ENTITY a "aaaaaaaaaa">
 <!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">
 <!ENTITY c "&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;">
 <!ENTITY d "&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;">
]>
<xfdf><fields><field name="a"><value>&d;</value></field></fields></xfdf>"#;
    let e = parse(laughs.as_bytes()).unwrap_err().to_string();
    assert!(e.contains("document type declaration"), "{e}");
}

#[test]
fn broken_or_other_files_are_refused_saying_so() {
    let refused = |b: &[u8]| parse(b).unwrap_err().to_string();
    let e = refused(b"<xfdf><fields><field name=\"a\"><value>x</field></fields></xfdf>");
    assert!(e.contains("isn't well-formed XML"), "{e}");
    let e = refused(b"<?xml version=\"1.0\"?><html><body/></html>");
    assert!(e.contains("isn't form data"), "{e}");
    let e = refused(b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF");
    assert!(e.contains("is a PDF document"), "{e}");
    let e = refused(b"name,value\nAda,1\n");
    assert!(e.contains("isn't a form data file"), "{e}");
    let e = refused(b"<xfdf>\xFF\xFE\xFD</xfdf>");
    assert!(e.contains("UTF-8"), "{e}");
}

#[test]
fn a_header_inside_a_file_doesnt_change_its_kind() {
    // Names and values near an XFDF file's start may hold `%FDF-` or `%PDF-`: a file that
    // begins as XML is XFDF whatever it holds (the `form_data` fuzz target's find).
    let xfdf = r#"<?xml version="1.0" encoding="UTF-8"?>
<xfdf xmlns="http://ns.adobe.com/xfdf/"><fields><field name="ad%FDF-"><field name="city"><value>Montréal</value></field></field>
<field name="version"><value>%PDF-1.7</value></field></fields></xfdf>"#;
    assert_eq!(DataFormat::of(xfdf.as_bytes()), Some(DataFormat::Xfdf));
    let (format, data) = parse(xfdf.as_bytes()).unwrap();
    assert_eq!(format, DataFormat::Xfdf);
    assert_eq!(
        values(&data),
        [
            ("ad%FDF-.city", &text("Montréal")),
            ("version", &text("%PDF-1.7")),
        ]
    );
    // As LimarePDF writes them, in both formats.
    let data = FormData {
        values: vec![
            ("ad%FDF-.city".into(), text("Montréal")),
            ("version".into(), text("%PDF-1.7")),
        ],
        ..Default::default()
    };
    for format in [DataFormat::Fdf, DataFormat::Xfdf] {
        let written = write_form_data(&data, format).unwrap();
        let (read_as, read) = parse(&written.bytes).unwrap();
        assert_eq!((read_as, &read.values), (format, &data.values));
    }
    // Of the two headers, the first: a PDF document holding `%FDF-` is a PDF document.
    let pdf = b"%PDF-1.7\n1 0 obj\n(%FDF-1.2)\nendobj\n%%EOF";
    assert_eq!(DataFormat::of(pdf), None);
    let e = parse(pdf).unwrap_err().to_string();
    assert!(e.contains("is a PDF document"), "{e}");
}

#[test]
fn xfdf_leaves_out_what_xml_cant_hold() {
    let data = FormData {
        values: vec![
            ("ok".into(), text("fine")),
            ("bell".into(), text("ring\u{7}")),
            ("odd\u{1}name.inner".into(), text("x")),
        ],
        ..Default::default()
    };
    let xfdf = write_form_data(&data, DataFormat::Xfdf).unwrap();
    let left: Vec<&str> = xfdf.left_out.iter().map(|l| l.0.as_str()).collect();
    assert_eq!(left, ["bell", "odd\u{1}name.inner"]);
    assert!(xfdf.left_out[0].1.contains("an FDF file can"));
    let (_, read) = parse(&xfdf.bytes).unwrap();
    assert_eq!(values(&read), [("ok", &text("fine"))]);
    // FDF holds them all.
    let fdf = write_form_data(&data, DataFormat::Fdf).unwrap();
    assert!(fdf.left_out.is_empty());
    assert_eq!(parse(&fdf.bytes).unwrap().1.values, data.values);
}

#[test]
fn a_name_of_many_parts_reads_back_whole() {
    let long = vec!["p"; 50].join(".");
    let data = FormData {
        values: vec![(long.clone(), text("x")), ("p".into(), text("top"))],
        ..Default::default()
    };
    for format in [DataFormat::Fdf, DataFormat::Xfdf] {
        let written = write_form_data(&data, format).unwrap();
        let (_, read) = parse(&written.bytes).unwrap();
        // Nested, "p" holds the long name's first part, so it comes first.
        assert_eq!(
            values(&read),
            [("p", &text("top")), (long.as_str(), &text("x"))]
        );
    }
}

#[test]
fn a_second_value_for_a_name_is_left_out_and_said() {
    let data = FormData {
        values: vec![("a".into(), text("first")), ("a".into(), text("second"))],
        ..Default::default()
    };
    let written = write_form_data(&data, DataFormat::Fdf).unwrap();
    assert_eq!(written.left_out.len(), 1);
    assert_eq!(
        values(&parse(&written.bytes).unwrap().1),
        [("a", &text("first"))]
    );
}

#[test]
fn formats_go_by_their_file_name_endings_and_what_files_hold() {
    assert_eq!(DataFormat::from_extension("FDF"), Some(DataFormat::Fdf));
    assert_eq!(DataFormat::from_extension("xfdf"), Some(DataFormat::Xfdf));
    assert_eq!(DataFormat::from_extension("xml"), None);
    assert_eq!(DataFormat::Xfdf.extension(), "xfdf");
    // Sheets (#428) go by their names alone: what they hold can't tell them from other text.
    assert_eq!(DataFormat::from_extension("CSV"), Some(DataFormat::Csv));
    assert_eq!(DataFormat::from_extension("txt"), Some(DataFormat::Text));
    assert_eq!(DataFormat::Text.extension(), "txt");
    assert!(DataFormat::Csv.is_sheet() && !DataFormat::Fdf.is_sheet());
    // By what they hold, as reading tells them apart.
    assert_eq!(DataFormat::of(b"\n%FDF-1.2\n"), Some(DataFormat::Fdf));
    let xml = b" \n<?xml version=\"1.0\"?><xfdf/>";
    assert_eq!(DataFormat::of(xml), Some(DataFormat::Xfdf));
    assert_eq!(
        DataFormat::of(b"\xEF\xBB\xBF<xfdf/>"),
        Some(DataFormat::Xfdf)
    );
    let mut utf16 = vec![0xFF, 0xFE];
    for u in " <xfdf/>".encode_utf16() {
        utf16.extend(u.to_le_bytes());
    }
    assert_eq!(DataFormat::of(&utf16), Some(DataFormat::Xfdf));
    // A byte order mark alone isn't XML: sheets begin with one (#428).
    let mut sheet16 = vec![0xFF, 0xFE];
    for u in "Name\tTown\r\n".encode_utf16() {
        sheet16.extend(u.to_le_bytes());
    }
    for other in [
        &b"%PDF-1.7\n"[..],
        b"{\"name\": \"Ada\"}",
        b"name,value\n",
        b"\xEF\xBB\xBFName,Town\r\n",
        &sheet16,
        b"",
    ] {
        assert_eq!(DataFormat::of(other), None, "{other:?}");
    }
}

// ---------------------------------------------------------------- a form's data

pub(crate) type Id = (u32, u16);

pub(crate) fn change(p: &mut Pdf, id: Id, f: impl FnOnce(&mut FieldProperties)) {
    let mut props = p.field_properties(id).unwrap();
    f(&mut props);
    p.set_field_properties(id, &props).unwrap();
}

pub(crate) fn add(p: &mut Pdf, kind: NewField, y: f32, name: &str) -> Id {
    let id = p
        .add_form_field(0, kind, [10.0, y, 150.0, y + 18.0], None)
        .unwrap();
    change(p, id, |f| f.name = name.into());
    id
}

pub(crate) fn options(o: &[(&str, &str)]) -> Vec<(String, String)> {
    o.iter()
        .map(|(e, t)| (e.to_string(), t.to_string()))
        .collect()
}

/// A blank form with a field of every kind, nested names, a character limit, a read-only field
/// holding a reference number, a password and a signature field. Sheets' tests use it too
/// (form_sheet.rs).
pub(crate) fn blank_form() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 400.0, 400.0).unwrap();
    add(&mut p, NewField::Text, 10.0, "applicant.name");
    add(&mut p, NewField::Text, 30.0, "applicant.address.city");
    let notes = add(&mut p, NewField::Text, 50.0, "notes");
    change(&mut p, notes, |f| {
        f.kind = KindProperties::Text {
            multiline: true,
            password: false,
            max_len: None,
            comb: false,
            spelling: true,
            scrolls: true,
            scripts: Default::default(),
        }
    });
    let code = add(&mut p, NewField::Text, 70.0, "code");
    change(&mut p, code, |f| {
        f.kind = KindProperties::Text {
            multiline: false,
            password: false,
            max_len: Some(5),
            comb: false,
            spelling: true,
            scrolls: true,
            scripts: Default::default(),
        }
    });
    let secret = add(&mut p, NewField::Text, 90.0, "secret");
    change(&mut p, secret, |f| {
        f.kind = KindProperties::Text {
            multiline: false,
            password: true,
            max_len: None,
            comb: false,
            spelling: true,
            scrolls: true,
            scripts: Default::default(),
        }
    });
    let reference = add(&mut p, NewField::Text, 110.0, "reference");
    p.set_field("reference", FieldValue::Text("R-1".into()))
        .unwrap();
    change(&mut p, reference, |f| f.read_only = true);
    let agree = add(&mut p, NewField::Checkbox, 130.0, "agree");
    change(&mut p, agree, |f| {
        if let KindProperties::Checkbox { mark, .. } = f.kind.clone() {
            f.kind = KindProperties::Checkbox {
                mark,
                export: "Agreed".into(),
            };
        }
    });
    let first = add(&mut p, NewField::Radio, 150.0, "size");
    for x in [40.0, 70.0] {
        p.add_form_field(
            0,
            NewField::Radio,
            [x, 170.0, x + 14.0, 184.0],
            Some("size"),
        )
        .unwrap();
    }
    assert_eq!(p.field_properties(first).unwrap().name, "size");
    let country = add(&mut p, NewField::Dropdown, 190.0, "country");
    change(&mut p, country, |f| {
        f.kind = KindProperties::Dropdown {
            options: options(&[("ca", "Canada"), ("us", "United States")]),
            editable: false,
            spelling: true,
        }
    });
    let toppings = add(&mut p, NewField::List, 210.0, "toppings");
    change(&mut p, toppings, |f| {
        f.kind = KindProperties::List {
            options: options(&[("a", "Anchovies"), ("b", "Basil"), ("c", "Cheese")]),
            multi: true,
        }
    });
    p.add_form_field(0, NewField::Signature, [200.0, 300.0, 380.0, 360.0], None)
        .unwrap();
    p
}

pub(crate) fn value(p: &Pdf, name: &str) -> FieldValue {
    p.form_field(name).unwrap().value
}

/// The blank form, filled in by hand. The Greek isn't in PDFDocEncoding, so the value is
/// kept as UTF-16; the bundled Liberation Sans draws it, so no installed font is needed.
pub(crate) fn filled_form() -> Pdf {
    let mut p = blank_form();
    let t = |s: &str| FieldValue::Text(s.into());
    let choice = |c: &[&str]| FieldValue::Choice(c.iter().map(|s| s.to_string()).collect());
    for (name, v) in [
        ("applicant.name", t("Ada Lovelace")),
        ("applicant.address.city", t("Montréal Αθήνα")),
        ("notes", t("one\rtwo")),
        ("code", t("V8W1A")),
        ("secret", t("hunter2")),
        ("agree", FieldValue::Check(true)),
        ("size", choice(&["Choice2"])),
        ("country", choice(&["us"])),
        ("toppings", choice(&["a", "c"])),
    ] {
        p.set_field(name, v).unwrap();
    }
    p
}

/// Every field's value but the password's, which the file never keeps.
pub(crate) fn kept_values(p: &Pdf) -> Vec<(String, FieldValue)> {
    (p.form_fields().into_iter())
        .filter(|f| f.name != "secret")
        .map(|f| (f.name, f.value))
        .collect()
}

#[test]
fn a_forms_values_go_out_and_come_back_in_both_formats() {
    let filled = filled_form();
    let data = filled.form_data(Some("applicant.pdf")).unwrap();
    let names: Vec<&str> = data.values.iter().map(|v| v.0.as_str()).collect();
    assert_eq!(
        names,
        [
            "applicant.name",
            "applicant.address.city",
            "notes",
            "code",
            "reference",
            "agree",
            "size",
            "country",
            "toppings"
        ],
        "no password, push button or signature"
    );
    let by = |n: &str| &data.values.iter().find(|v| v.0 == n).unwrap().1;
    // Buttons by their states' names, as other apps read them.
    assert_eq!(by("agree"), &DataValue::State("Agreed".into()));
    assert!(matches!(by("size"), DataValue::State(s) if s != "Off"));
    assert_eq!(by("country"), &text("us"));
    assert_eq!(
        by("toppings"),
        &DataValue::Choices(vec!["a".into(), "c".into()])
    );
    assert_eq!(data.file.as_deref(), Some("applicant.pdf"));
    for format in [DataFormat::Fdf, DataFormat::Xfdf] {
        let bytes = write_form_data(&data, format).unwrap().bytes;
        let (_, read) = parse(&bytes).unwrap();
        let mut p = blank_form();
        let report = p.import_form_data(&read, false).unwrap();
        assert!(report.is_complete(), "{format:?}: {:?}", report.problems());
        // All but the read-only field, which holds the value given already.
        assert_eq!((report.filled, report.kept), (8, 1), "{format:?}");
        let saved = Saved::of(&mut p);
        saved.assert_kept(&["Ada Lovelace", "V8W1A"]);
        let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
        assert_eq!(kept_values(&back), kept_values(&filled), "{format:?}");
    }
}

#[test]
fn importing_puts_back_empty_fields_too() {
    let data = blank_form().form_data(None).unwrap();
    let mut p = filled_form();
    let report = p.import_form_data(&data, false).unwrap();
    assert!(report.is_complete(), "{:?}", report.problems());
    assert_eq!(kept_values(&p), kept_values(&blank_form()));
    assert_eq!(value(&p, "agree"), FieldValue::Check(false));
    assert_eq!(value(&p, "size"), FieldValue::Choice(vec![]));

    // Fields the data doesn't name are left as they are.
    let mut p = filled_form();
    let one = FormData {
        values: vec![("notes".into(), text(""))],
        ..Default::default()
    };
    p.import_form_data(&one, false).unwrap();
    assert_eq!(value(&p, "notes"), FieldValue::Text(String::new()));
    assert_eq!(
        value(&p, "applicant.name"),
        FieldValue::Text("Ada Lovelace".into())
    );
}

fn state(p: &Pdf) -> (std::collections::BTreeMap<ObjectId, Object>, Dictionary) {
    (p.doc.objects.clone(), p.doc.trailer.clone())
}

#[test]
fn what_doesnt_fit_is_named_and_nothing_is_filled_unless_asked() {
    let data = FormData {
        values: vec![
            ("applicant.name".into(), text("Ada")),
            ("phone 2".into(), text("555-0100")),
            ("country".into(), text("Ontaria")),
            ("code".into(), text("too long")),
            ("reference".into(), text("R-2")),
            ("agree".into(), DataValue::State("Maybe".into())),
            ("Signature1".into(), text("signed")),
            ("toppings".into(), DataValue::Choices(vec!["b".into()])),
            ("applicant.name".into(), text("again")),
            (
                "notes".into(),
                DataValue::Choices(vec!["x".into(), "y".into()]),
            ),
        ],
        unreadable: vec![("applicant.address.city".into(), "its text is odd".into())],
        ..Default::default()
    };
    let mut p = blank_form();
    let before = state(&p);
    let e = p.import_form_data(&data, false).unwrap_err();
    let refused = e.downcast_ref::<FillRefused>().expect("FillRefused");
    let problems = refused.0.problems();
    assert_eq!(refused.0.not_found, ["phone 2"]);
    let not_filled: Vec<&str> = refused.0.not_filled.iter().map(|n| n.0.as_str()).collect();
    assert_eq!(
        not_filled,
        [
            "applicant.address.city",
            "country",
            "code",
            "reference",
            "agree",
            "Signature1",
            "applicant.name",
            "notes"
        ]
    );
    for said in [
        "\"phone 2\" isn't a field of this form",
        "couldn't be read: its text is odd",
        "\"Ontaria\" isn't one of the choices",
        "takes at most 5 characters",
        "\"reference\" is read-only",
        "\"Maybe\" isn't a value the checkbox \"agree\" takes: Agreed or Off",
        "signatures aren't taken from data files",
        "given more than once",
        "it takes one value, not a list",
    ] {
        assert!(
            problems.iter().any(|p| p.contains(said)),
            "{said}: {problems:#?}"
        );
    }
    assert!(
        e.to_string()
            .starts_with("nothing was filled in, as 9 values couldn't be"),
        "{e}"
    );
    assert!(before == state(&p), "nothing changed");

    let report = p.import_form_data(&data, true).unwrap();
    assert_eq!((report.filled, report.not_filled.len()), (2, 8));
    assert_eq!(value(&p, "applicant.name"), FieldValue::Text("Ada".into()));
    assert_eq!(value(&p, "toppings"), FieldValue::Choice(vec!["b".into()]));
    assert_eq!(value(&p, "reference"), FieldValue::Text("R-1".into()));
}

#[test]
fn nothing_but_values_comes_in_from_a_data_file() {
    let fdf = "<</FDF<</Fields[\
        <</T(applicant)/Kids[<</T(name)/V(Ada)/SetFf 1/AA<</K<</S/JavaScript/JS(app.alert\\(1\\))>>>>\
        /AP<</N 2 0 R>>>>]>>\
        <</T(agree)/V/Agreed/A<</S/URI/URI(https://example.com/)>>>>]\
        /JavaScript<</Doc[(Run)(app.alert\\(2\\))]>>\
        /Annots[<</Type/Annot/Subtype/Text/Page 0/Rect[0 0 10 10]/Contents(stray comment)>>]>>>>";
    let bytes = fdf_with_table(
        &[fdf, "<</Length 9>>stream\n0 0 1 rg\nendstream"],
        "<</Root 1 0 R>>",
    );
    let (_, data) = parse(&bytes).unwrap();
    assert!(!data.left_out.is_empty());
    let mut p = blank_form();
    let report = p.import_form_data(&data, false).unwrap();
    assert_eq!(report.filled, 2);
    let saved = Saved::of(&mut p);
    assert!(saved.actions().is_empty(), "{:?}", saved.actions());
    saved.assert_gone(&["app.alert", "example.com", "stray comment"]);
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    let name = back.form_field("applicant.name").unwrap();
    assert_eq!(name.value, FieldValue::Text("Ada".into()));
    assert!(!name.read_only, "its flags are the form's own");
    assert!(back.annotations().is_empty());
}

/// A radio group whose buttons' states are numbers, their export values in `/Opt`, as Acrobat
/// writes a group whose buttons share a value or have names beyond ASCII.
fn numbered_radio_group() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    let page = p.page_ids()[0];
    let look = |p: &mut Pdf| {
        let s = Stream::new(
            dictionary! { "BBox" => vec![0.into(), 0.into(), 14.into(), 14.into()] },
            vec![],
        );
        p.doc.add_object(s)
    };
    let group = p.doc.add_object(dictionary! {
        "FT" => "Btn", "Ff" => 1i64 << 15, "T" => Object::string_literal("size"),
        "Opt" => vec![Object::string_literal("Small"), Object::string_literal("Large")],
        "V" => "Off",
    });
    let mut kids = Vec::new();
    for (i, x) in [10, 40].into_iter().enumerate() {
        let (on, off) = (look(&mut p), look(&mut p));
        let mut states = Dictionary::new();
        states.set(i.to_string(), on);
        states.set("Off", off);
        let w = p.doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "Parent" => group, "P" => page,
            "Rect" => vec![x.into(), 10.into(), (x + 14).into(), 24.into()],
            "AP" => dictionary! { "N" => states }, "AS" => "Off", "F" => 4,
        });
        kids.push(Object::Reference(w));
    }
    p.doc
        .get_dictionary_mut(group)
        .unwrap()
        .set("Kids", kids.clone());
    p.doc.get_dictionary_mut(page).unwrap().set("Annots", kids);
    let form = dictionary! { "Fields" => vec![Object::Reference(group)] };
    p.doc.catalog_mut().unwrap().set("AcroForm", form);
    p
}

#[test]
fn radio_buttons_take_their_states_or_their_export_values() {
    let mut p = numbered_radio_group();
    let by_state = |s: &str| FormData {
        values: vec![("size".into(), DataValue::State(s.into()))],
        ..Default::default()
    };
    p.import_form_data(&by_state("1"), false).unwrap();
    assert_eq!(value(&p, "size"), FieldValue::Choice(vec!["Large".into()]));
    // Exported by the state's name, as Acrobat writes it.
    let data = p.form_data(None).unwrap();
    assert_eq!(
        data.values,
        [("size".to_string(), DataValue::State("1".into()))]
    );
    // An export value, as other apps may give it.
    let by_export = FormData {
        values: vec![("size".into(), text("Small"))],
        ..Default::default()
    };
    p.import_form_data(&by_export, false).unwrap();
    assert_eq!(value(&p, "size"), FieldValue::Choice(vec!["Small".into()]));
    p.import_form_data(&by_state("Off"), false).unwrap();
    assert_eq!(value(&p, "size"), FieldValue::Choice(vec![]));
    let e = p.import_form_data(&by_state("7"), false).unwrap_err();
    assert!(
        format!("{e:#}").contains("isn't one of the choices"),
        "{e:#}"
    );
}

#[test]
fn an_xfa_only_form_is_refused_and_a_hybrid_ones_xfa_goes() {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    let xdp = Object::string_literal("<xdp/>");
    let xfa = dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => xdp.clone() };
    p.doc.catalog_mut().unwrap().set("AcroForm", xfa);
    assert!(p.xfa_only());
    let e = p.form_data(None).unwrap_err().to_string();
    assert!(e.contains("XFA form"), "{e}");
    let e = p
        .import_form_data(&FormData::default(), false)
        .unwrap_err()
        .to_string();
    assert!(e.contains("XFA form"), "{e}");

    // A hybrid form whose XFA part LimarePDF can't read: it would hold the old values, so it
    // goes, as when filling.
    let mut p = blank_form();
    let form = p
        .doc
        .catalog()
        .unwrap()
        .get(b"AcroForm")
        .unwrap()
        .as_reference()
        .unwrap();
    p.doc.get_dictionary_mut(form).unwrap().set("XFA", xdp);
    let data = FormData {
        values: vec![("applicant.name".into(), text("Ada"))],
        ..Default::default()
    };
    p.import_form_data(&data, false).unwrap();
    assert!(!p.doc.get_dictionary(form).unwrap().has(b"XFA"));
}

#[test]
fn filling_several_fields_names_every_problem() {
    let mut p = blank_form();
    let values = [
        ("applicant.name".to_string(), FieldValue::Text("Ada".into())),
        ("nowhere".to_string(), FieldValue::Text("x".into())),
        ("code".to_string(), FieldValue::Text("123456".into())),
        ("reference".to_string(), FieldValue::Text("R-1".into())),
    ];
    let e = p.fill_fields(&values, false).unwrap_err();
    let refused = e.downcast_ref::<FillRefused>().unwrap();
    assert_eq!(refused.0.problems().len(), 2);
    assert_eq!(value(&p, "applicant.name"), FieldValue::Text(String::new()));
    let report = p.fill_fields(&values, true).unwrap();
    assert_eq!((report.filled, report.kept), (1, 1));
    assert_eq!(value(&p, "applicant.name"), FieldValue::Text("Ada".into()));
}

/// The fields an FDF file holds, as qpdf reads its objects: each full name and value, as qpdf's
/// JSON writes it.
fn qpdf_fdf_fields(fdf: &[u8]) -> Vec<(String, String)> {
    // qpdf reads PDF files only, with a page: the FDF file's object is read in a copy with a
    // PDF header and an update adding a page and a catalog that refers to it, unchanged.
    let mut copy = fdf.to_vec();
    copy[..5].copy_from_slice(b"%PDF-");
    let text = String::from_utf8_lossy(&copy);
    let prev: usize = (text.rsplit("startxref").next().unwrap())
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let doc = Document::load_mem(&copy).unwrap();
    let fdf_root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let n = doc.max_id + 1;
    let added = [
        format!("<</Type/Pages/Kids[{} 0 R]/Count 1>>", n + 1),
        format!("<</Type/Page/Parent {n} 0 R/MediaBox[0 0 10 10]>>"),
        format!("<</Type/Catalog/Pages {n} 0 R/FDFData {} 0 R>>", fdf_root.0),
    ];
    let mut at = Vec::new();
    for (i, o) in added.iter().enumerate() {
        at.push(copy.len());
        copy.extend(format!("{} 0 obj\n{o}\nendobj\n", n + i as u32).bytes());
    }
    let xref = copy.len();
    copy.extend(format!("xref\n{n} 3\n").bytes());
    for a in at {
        copy.extend(format!("{a:010} 00000 n \n").bytes());
    }
    let trailer = format!("<</Size {}/Root {} 0 R/Prev {prev}>>", n + 3, n + 2);
    copy.extend(format!("trailer\n{trailer}\nstartxref\n{xref}\n%%EOF\n").bytes());
    let out = tools::run("qpdf", &["--json=2", "--json-key=qpdf", "{}"], &copy);
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    let objects = &json["qpdf"][1];
    let root = objects[format!("obj:{} 0 R", fdf_root.0)].clone();
    let catalog = &root["value"];
    fn walk(f: &serde_json::Value, parent: Option<&str>, out: &mut Vec<(String, String)>) {
        let own = f["/T"].as_str().map(|t| tools::qpdf_text(&t.into()));
        let name = match (parent, own) {
            (Some(p), Some(o)) => format!("{p}.{o}"),
            (None, Some(o)) => o,
            (p, None) => p.unwrap_or_default().to_string(),
        };
        if !f["/V"].is_null() {
            let v = match &f["/V"] {
                serde_json::Value::Array(a) => (a.iter().map(tools::qpdf_text))
                    .collect::<Vec<_>>()
                    .join("|"),
                v => tools::qpdf_text(v),
            };
            out.push((name.clone(), v));
        }
        for k in f["/Kids"].as_array().into_iter().flatten() {
            walk(k, Some(&name), out);
        }
    }
    let mut out = Vec::new();
    for f in catalog["/FDF"]["/Fields"].as_array().unwrap() {
        walk(f, None, &mut out);
    }
    out
}

/// An FDF file written for a filled form is read by qpdf as written, and the form filled from
/// it is read by qpdf's form reader as filled by hand.
#[test]
#[ignore = "runs qpdf"]
fn cross_check_form_data_with_qpdf() {
    let filled = filled_form();
    let data = filled.form_data(Some("applicant.pdf")).unwrap();
    let fdf = write_form_data(&data, DataFormat::Fdf).unwrap().bytes;
    let mut got = qpdf_fdf_fields(&fdf);
    got.sort();
    let mut want: Vec<(String, String)> = (data.values.iter())
        .map(|(n, v)| {
            let v = match v {
                DataValue::Text(t) => t.clone(),
                DataValue::State(s) => format!("/{s}"),
                DataValue::Choices(c) => c.join("|"),
            };
            (n.clone(), v)
        })
        .collect();
    want.sort();
    assert_eq!(got, want);

    let mut p = blank_form();
    p.import_form_data(&parse(&fdf).unwrap().1, false).unwrap();
    let mut by_hand = filled_form();
    let imported = tools::qpdf_fields(&Saved::of(&mut p).bytes);
    let mut want = tools::qpdf_fields(&Saved::of(&mut by_hand).bytes);
    // The password isn't kept in either; it is typed, not imported.
    want.retain(|f| f.0 != "secret");
    let imported: Vec<_> = imported.into_iter().filter(|f| f.0 != "secret").collect();
    assert_eq!(imported, want);
}

/// Python's XML reader reads an XFDF file written for a filled form as LimarePDF wrote it:
/// each field's full name and values.
#[test]
#[ignore = "runs python3"]
fn cross_check_xfdf_with_python() {
    const READ: &str = r#"
import json, sys, xml.etree.ElementTree as ET
ns = "{http://ns.adobe.com/xfdf/}"
out = []
def walk(node, parent):
    for f in node.findall(ns + "field"):
        name = f.get("name") if parent is None else parent + "." + f.get("name")
        values = [v.text or "" for v in f.findall(ns + "value")]
        if values:
            out.append([name, values])
        walk(f, name)
walk(ET.parse(sys.argv[1]).getroot().find(ns + "fields"), None)
print(json.dumps(out))
"#;
    let data = filled_form().form_data(None).unwrap();
    let xfdf = write_form_data(&data, DataFormat::Xfdf).unwrap().bytes;
    let out = tools::run("python3", &["-I", "-c", READ, "{}"], &xfdf);
    let got: Vec<(String, Vec<String>)> = serde_json::from_str(&out).unwrap();
    let want: Vec<(String, Vec<String>)> = (data.values.iter())
        .map(|(n, v)| {
            let v = match v {
                DataValue::Text(t) | DataValue::State(t) => vec![t.clone()],
                DataValue::Choices(c) => c.clone(),
            };
            (n.clone(), v)
        })
        .collect();
    assert_eq!(got, want);
}

/// A form's own values are taken back by it even where a field wouldn't take its value
/// now: a text longer than the field allows (`/MaxLen 3` holding "abcdef", as another app
/// left it). Before, importing the data the form itself gave was refused for it, with
/// nothing written. It is left as it is and counted, the others (one with a tab among them)
/// are written, and another value that doesn't suit is still refused.
#[test]
fn a_form_takes_back_values_its_fields_would_not_take_now() {
    use crate::form_fill::{form, page, rect, text as string};
    let held = || {
        let mut p = page();
        let field = |name: &str, value: &str, y: f32| {
            dictionary! {
                "FT" => "Tx", "T" => string(name), "V" => string(value),
                "Rect" => rect(10.0, y, 150.0, 20.0),
            }
        };
        let mut short = field("short", "abcdef", 150.0);
        short.set("MaxLen", 3);
        form(
            &mut p,
            vec![
                short,
                field("tabbed", "a\tb", 100.0),
                field("plain", "x", 50.0),
            ],
        );
        p
    };
    let values =
        |p: &Pdf| -> Vec<FieldValue> { p.form_fields().into_iter().map(|f| f.value).collect() };
    let data = held().form_data(None).unwrap();
    for format in [DataFormat::Fdf, DataFormat::Xfdf] {
        let bytes = write_form_data(&data, format).unwrap().bytes;
        let (_, read) = parse(&bytes).unwrap();
        let mut p = held();
        let report = p.import_form_data(&read, false).unwrap();
        assert!(report.is_complete(), "{format:?}: {:?}", report.problems());
        assert_eq!(
            (report.filled, report.same, report.kept),
            (2, 1, 0),
            "{format:?}"
        );
        assert_eq!(values(&p), values(&held()), "{format:?}");
    }
    // Another value too long is refused as before, and nothing is written.
    let mut other = data.clone();
    other.values[0].1 = text("abcdefg");
    let mut p = held();
    let e = p.import_form_data(&other, false).unwrap_err();
    let refused = e.downcast_ref::<FillRefused>().expect("a refusal");
    assert_eq!(refused.0.not_filled.len(), 1, "{:?}", refused.0.not_filled);
    assert!(refused.0.not_filled[0].1.contains("at most 3 characters"));
    assert_eq!(values(&p), values(&held()));
}
