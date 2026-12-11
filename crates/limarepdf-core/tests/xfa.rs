//! A hybrid form's XFA part (#236): kept when the form's values change, each changed value
//! written into its data as Adobe Reader binds it, every other byte as it was; taken away, as
//! before, when a value can't be written there or the fields themselves change. Its buttons
//! whose click script is one call LimarePDF knows do what the call does.

use crate::form_fill::{acro_form, form, page, rect, text, value};
use limarepdf_core::{
    ButtonAction, Calculated, FieldScripts, FieldValue, Format, Keystroke, KindProperties, NotDone,
    Pdf, ResetFields, Unfollowed,
};
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream};

const TEMPLATE: &str = r#"<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
<subform name="form1" layout="tb">
<pageSet><pageArea name="Page1"><field name="Footer"><ui><textEdit/></ui></field></pageArea></pageSet>
<subform name="Page1">
<field name="Name"><ui><textEdit/></ui></field>
<field name="Name"><ui><textEdit multiLine="1"/></ui></field>
<field name="Age"><ui><numericEdit/></ui></field>
<field name="Born"><ui><dateTimeEdit/></ui><format><picture>date{YYYY-MM-DD}</picture></format></field>
<field name="Agree"><ui><checkButton/></ui><items><integer>1</integer><integer>0</integer></items></field>
<field name="Disagree"><ui><checkButton/></ui><items><integer>2</integer><integer>0</integer></items><bind match="dataRef" ref="$.Agree"/></field>
<exclGroup name="Size">
<field name="S"><ui><checkButton shape="round"/></ui><items><text>small</text></items></field>
<field name="L"><ui><checkButton shape="round"/></ui><items><text>large</text></items></field>
</exclGroup>
<field name="Prov"><ui><choiceList/></ui><items><text>Alberta</text><text>British Columbia</text></items><items save="1"><text>AB</text><text>BC</text></items></field>
<field name="Note"><ui><textEdit/></ui><bind match="none"/></field>
<field name="Phone"><ui><textEdit/></ui></field>
<subform><field name="City"><ui><textEdit/></ui></field></subform>
<field name="Sin"><ui><textEdit/></ui><bind match="global"/></field>
<field name="Total"><ui><numericEdit/></ui><bind match="dataRef" ref="$.Sums.Total"/></field>
<field name="Month"><ui><dateTimeEdit/></ui><format><picture>date{YYYY-MM}</picture></format></field>
<field name="Moved"><ui><picture>date{YYYY/MM/DD}|date{YYYY/M/D}</picture><dateTimeEdit/></ui><format><picture>date{YYYY/MM/DD}</picture></format></field>
<field name="Paid"><ui><numericEdit/></ui><format><picture>num{$z,zzz,zz9.99}</picture></format></field>
<field name="Ended"><ui><dateTimeEdit/></ui><format><picture>date{YYYY-MM-DD}</picture></format><bind match="once"><picture>date{DD/MM/YYYY}</picture></bind></field>
<field name="Code" access="readOnly"><ui><textEdit/></ui><calculate><script contentType="application/x-javascript">this.rawValue = Name.rawValue;</script></calculate></field>
<field name="PageNo" access="readOnly"><ui><numericEdit/></ui><calculate><script>this.rawValue = xfa.layout.page(this);</script></calculate></field>
<subform><field name="Sin"><ui><textEdit/></ui><bind match="global"/></field></subform>
</subform>
</subform>
</template>"#;

/// The data, as Adobe writes it: a closing `>` on the next line, empty values closed at once.
const DATA: &str = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"\n\
><xfa:data\n><form1\n><Page1\n><Name\n>old</Name\n><Name\n/><Age\n/><Born\n/><Agree\n>0</Agree\n\
><Size\n/><Prov\n/><City\n/><Sums\n><Total\n/></Sums\n><Month\n/><Moved\n/><Paid\n/><Ended\n/>\
<Code\n>old code</Code\n><PageNo\n>1</PageNo\n></Page1\n\
><Sin\n/></form1\n></xfa:data\n\
><!-- kept --></xfa:datasets\n>";

const PREAMBLE: &str = "<xdp:xdp xmlns:xdp=\"http://ns.adobe.com/xdp/\">";
const POSTAMBLE: &str = "</xdp:xdp>";

const NAME: &str = "form1[0].Page1[0].Name[0]";
const NAME2: &str = "form1[0].Page1[0].Name[1]";
const AGE: &str = "form1[0].Page1[0].Age[0]";
const BORN: &str = "form1[0].Page1[0].Born[0]";
const AGREE: &str = "form1[0].Page1[0].Agree[0]";
/// A box bound to [`AGREE`]'s value: one of the two is ticked.
const DISAGREE: &str = "form1[0].Page1[0].Disagree[0]";
const SIZE: &str = "form1[0].Page1[0].Size[0]";
const PROV: &str = "form1[0].Page1[0].Prov[0]";
const NOTE: &str = "form1[0].Page1[0].Note[0]";
const PHONE: &str = "form1[0].Page1[0].Phone[0]";
const CITY: &str = "form1[0].Page1[0].#subform[0].City[0]";
const SIN: &str = "form1[0].Page1[0].Sin[0]";
/// The same number, its data shared with [`SIN`]'s; numbered with it, through the subform of
/// no name.
const SIN2: &str = "form1[0].Page1[0].#subform[1].Sin[1]";
const TOTAL: &str = "form1[0].Page1[0].Total[0]";
const MONTH: &str = "form1[0].Page1[0].Month[0]";
const MOVED: &str = "form1[0].Page1[0].Moved[0]";
const PAID: &str = "form1[0].Page1[0].Paid[0]";
/// A date its data holds in a picture of its own.
const ENDED: &str = "form1[0].Page1[0].Ended[0]";
/// Read-only, worked out by an XFA script.
const CODE: &str = "form1[0].Page1[0].Code[0]";
/// Read-only, its page number from the layout.
const PAGENO: &str = "form1[0].Page1[0].PageNo[0]";

fn stream(p: &mut Pdf, s: &str) -> ObjectId {
    p.doc
        .add_object(Stream::new(dictionary! {}, s.as_bytes().to_vec()))
}

/// A widget's on and off drawings, `on` its on state's name.
fn states(p: &mut Pdf, on: &str) -> Dictionary {
    let a = stream(p, "");
    let b = stream(p, "");
    let mut n = Dictionary::new();
    n.set(on, a);
    n.set("Off", b);
    dictionary! { "N" => n }
}

/// A made-up hybrid form: the fields Adobe's form designer gives a form whose XFA part is
/// `template` and `data`, in packets as Acrobat writes them. Returns the data's stream.
fn hybrid(template: &str, data: &str) -> (Pdf, ObjectId) {
    let mut p = page();
    let tx = |name: &str, y: f32| {
        dictionary! { "FT" => "Tx", "T" => text(name), "Rect" => rect(10.0, y, 100.0, 12.0) }
    };
    let agree = states(&mut p, "1");
    let disagree = states(&mut p, "2");
    let mut fields = vec![
        dictionary! {
            "FT" => "Btn", "T" => text(DISAGREE), "Rect" => rect(140.0, 180.0, 10.0, 10.0),
            "AP" => disagree, "AS" => "Off",
        },
        tx(NAME, 180.0),
        merge(tx(NAME2, 165.0), dictionary! { "Ff" => 4096 }),
        tx(AGE, 150.0),
        tx(BORN, 135.0),
        dictionary! {
            "FT" => "Btn", "T" => text(AGREE), "Rect" => rect(120.0, 180.0, 10.0, 10.0),
            "AP" => agree, "AS" => "Off",
        },
        dictionary! {
            "FT" => "Ch", "T" => text(PROV), "Ff" => 131072, "Rect" => rect(10.0, 120.0, 100.0, 12.0),
            "Opt" => vec![
                Object::Array(vec![text("AB"), text("Alberta")]),
                Object::Array(vec![text("BC"), text("British Columbia")]),
            ],
        },
        tx(NOTE, 105.0),
        tx(PHONE, 90.0),
        tx(CITY, 75.0),
        tx(SIN, 60.0),
        tx(TOTAL, 45.0),
        tx(SIN2, 15.0),
        tx(MONTH, 200.0),
        tx(MOVED, 215.0),
        tx(PAID, 230.0),
        tx(ENDED, 245.0),
        merge(
            tx(CODE, 260.0),
            dictionary! { "Ff" => 1, "V" => text("old code") },
        ),
        merge(
            tx(PAGENO, 275.0),
            dictionary! { "Ff" => 1, "V" => text("1") },
        ),
    ];
    for f in &mut fields {
        f.set("F", 4);
    }
    form(&mut p, fields);
    // The radio group, its buttons' states numbered, their values in /Opt, as Adobe's are.
    let (s, l) = (states(&mut p, "0"), states(&mut p, "1"));
    let group = p.doc.add_object(dictionary! {
        "FT" => "Btn", "T" => text(SIZE), "Ff" => 49152,
        "Opt" => vec![text("small"), text("large")],
    });
    let kid = |p: &mut Pdf, ap: Dictionary, x: f32| {
        p.doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "Parent" => group, "F" => 4,
            "Rect" => rect(x, 30.0, 10.0, 10.0), "AP" => ap, "AS" => "Off",
        })
    };
    let kids = [kid(&mut p, s, 10.0), kid(&mut p, l, 30.0)];
    let refs: Vec<Object> = kids.iter().map(|&k| k.into()).collect();
    (p.doc.get_dictionary_mut(group).unwrap()).set("Kids", refs.clone());
    let pg = p.page_ids()[0];
    let annots = p.doc.get_dictionary_mut(pg).unwrap().get_mut(b"Annots");
    annots.unwrap().as_array_mut().unwrap().extend(refs);
    let f = acro_form(&p);
    let all = p.doc.get_dictionary_mut(f).unwrap().get_mut(b"Fields");
    all.unwrap().as_array_mut().unwrap().push(group.into());

    let packets = [
        ("preamble", PREAMBLE),
        ("template", template),
        ("datasets", data),
        ("postamble", POSTAMBLE),
    ];
    let mut xfa = Vec::new();
    let mut at = None;
    for (name, body) in packets {
        let id = stream(&mut p, body);
        if name == "datasets" {
            at = Some(id);
        }
        xfa.push(text(name));
        xfa.push(id.into());
    }
    (p.doc.get_dictionary_mut(f).unwrap()).set("XFA", xfa);
    (p, at.unwrap())
}

fn merge(mut d: Dictionary, extra: Dictionary) -> Dictionary {
    for (k, v) in extra {
        d.set(k, v);
    }
    d
}

/// A stream's text, decoded.
fn content(p: &Pdf, id: ObjectId) -> String {
    let s = p.doc.get_object(id).unwrap().as_stream().unwrap();
    let bytes = s
        .decompressed_content()
        .unwrap_or_else(|_| s.content.clone());
    String::from_utf8(bytes).unwrap()
}

/// The XFA packets' streams, by name, as the form lists them now.
fn packets(p: &Pdf) -> Vec<(String, ObjectId)> {
    let f = p.doc.get_dictionary(acro_form(p)).unwrap();
    let a = f.get(b"XFA").unwrap().as_array().unwrap();
    a.chunks(2)
        .map(|c| {
            let name = String::from_utf8_lossy(c[0].as_str().unwrap()).into_owned();
            (name, c[1].as_reference().unwrap())
        })
        .collect()
}

fn data(p: &Pdf) -> String {
    let (_, id) = packets(p)
        .into_iter()
        .find(|(n, _)| n == "datasets")
        .unwrap();
    content(p, id)
}

fn texts(values: &[(&str, &str)]) -> Vec<(String, FieldValue)> {
    (values.iter())
        .map(|(n, v)| (n.to_string(), FieldValue::Text(v.to_string())))
        .collect()
}

#[test]
fn filling_writes_each_value_into_the_xfa_data() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    // The form, and its packets with values of each kind its fields take, as the xfa
    // target reads them (fuzz/README.md).
    crate::common::seeds::pdf(&p);
    let values = "Victoria|123|12.5|1||2026-12-11|2026-12|2026/12/11|11/12/2026|1234.5|BC|large|\
                  Ann & <Bob>|two\rlines|x";
    let seed = format!("{TEMPLATE}\0{DATA}\0{}", values.replace('|', "\0"));
    crate::common::seeds::seed("xfa", seed.as_bytes());
    let before: Vec<(String, String)> = (packets(&p).into_iter())
        .map(|(n, id)| (n, content(&p, id)))
        .collect();
    let mut values = texts(&[
        (NAME, "Ann & <Bob>"),
        (NAME2, "two\rlines"),
        (AGE, "12.5"),
        (BORN, "2026-12-11"),
        (CITY, "Victoria"),
        (SIN, "123"),
        (TOTAL, "5"),
    ]);
    values.push((AGREE.into(), FieldValue::Check(true)));
    values.push((SIZE.into(), FieldValue::Choice(vec!["large".into()])));
    values.push((PROV.into(), FieldValue::Choice(vec!["BC".into()])));
    let report = p.fill_fields(&values, false).unwrap();
    assert!(report.is_complete(), "{report:?}");

    assert!(p.has_xfa(), "the XFA part is kept");
    // Each value in its own place, the same names in order; the global field's at the top
    // of the record, where its data is; everything else byte for byte.
    let want = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"\n\
        ><xfa:data\n><form1\n><Page1\n><Name\n>Ann &amp; &lt;Bob&gt;</Name\n><Name\n>two\nlines</Name>\
        <Age\n>12.5</Age><Born\n>2026-12-11</Born><Agree\n>1</Agree\n\
        ><Size\n>large</Size><Prov\n>BC</Prov><City\n>Victoria</City><Sums\n><Total\n>5</Total>\
        </Sums\n><Month\n/><Moved\n/><Paid\n/><Ended\n/><Code\n>old code</Code\n><PageNo\n>1</PageNo\n>\
        </Page1\n><Sin\n>123</Sin></form1\n></xfa:data\n\
        ><!-- kept --></xfa:datasets\n>";
    assert_eq!(data(&p), want);
    for (name, was) in before.iter().filter(|(n, _)| n != "datasets") {
        let id = packets(&p).into_iter().find(|(n, _)| n == name).unwrap().1;
        assert_eq!(&content(&p, id), was, "{name} kept as it was");
    }

    // Saved and read again: the same data, the same values.
    let mut again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert!(again.has_xfa());
    assert_eq!(data(&again), want);
    assert_eq!(value(&again, NAME), FieldValue::Text("Ann & <Bob>".into()));
    // And a change after that is written into it too.
    again
        .set_field(CITY, FieldValue::Text("Nanaimo".into()))
        .unwrap();
    assert!(data(&again).contains("<City\n>Nanaimo</City>"));
}

#[test]
fn a_box_left_empty_and_a_ticked_box_cleared_are_written() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    p.set_field(AGREE, FieldValue::Check(true)).unwrap();
    p.set_field(NAME, FieldValue::Text(String::new())).unwrap();
    p.set_field(AGREE, FieldValue::Check(false)).unwrap();
    let d = data(&p);
    assert!(d.contains("<Name\n></Name\n>"), "{d}");
    assert!(
        d.contains("<Agree\n>0</Agree\n>"),
        "the box's off value: {d}"
    );
    assert!(p.has_xfa());
}

#[test]
fn boxes_bound_to_one_value_are_ticked_one_at_a_time() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    let agree = |p: &Pdf| {
        data(p)
            .split("<Agree\n>")
            .nth(1)
            .unwrap()
            .split('<')
            .next()
            .unwrap()
            .to_string()
    };
    p.set_field(AGREE, FieldValue::Check(true)).unwrap();
    assert_eq!(agree(&p), "1");
    // Another ticked: its value, as Adobe Reader unticks the first.
    p.set_field(DISAGREE, FieldValue::Check(true)).unwrap();
    assert_eq!(agree(&p), "2");
    // The first unticked: the other's tick stays.
    p.set_field(AGREE, FieldValue::Check(false)).unwrap();
    assert_eq!(agree(&p), "2");
    // One ticked as the other is unticked: the tick.
    let both = |a: bool, d: bool| {
        vec![
            (AGREE.to_string(), FieldValue::Check(a)),
            (DISAGREE.to_string(), FieldValue::Check(d)),
        ]
    };
    p.fill_fields(&both(true, false), false).unwrap();
    assert_eq!(agree(&p), "1");
    p.fill_fields(&both(false, true), false).unwrap();
    assert_eq!(agree(&p), "2");
    // The one ticked unticked: nothing is.
    p.set_field(DISAGREE, FieldValue::Check(false)).unwrap();
    assert_eq!(agree(&p), "0");
    assert!(p.has_xfa());
    // Both ticked at once: the data can't hold both.
    p.fill_fields(&both(true, true), false).unwrap();
    assert!(!p.has_xfa());
}

fn scripts(p: &Pdf, name: &str) -> FieldScripts {
    let all = p.form_fields();
    all.into_iter().find(|f| f.name == name).unwrap().scripts
}

#[test]
fn a_date_or_number_field_takes_what_its_xfa_picture_takes() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    let date = |f: &str| Some(Format::Date(f.into()));
    assert_eq!(scripts(&p, BORN).format, date("yyyy-mm-dd"));
    assert_eq!(scripts(&p, MONTH).format, date("yyyy-mm"));
    assert_eq!(scripts(&p, MOVED).format, date("yyyy/mm/dd"));
    // Typed as the picture for typing says, the first of its choices.
    let typed = |f: &str| Some(Keystroke::Date(f.into()));
    assert_eq!(scripts(&p, BORN).keystroke, typed("yyyy-mm-dd"));
    assert_eq!(scripts(&p, MOVED).keystroke, typed("yyyy/mm/dd"));
    let number = Some(Keystroke::Number { comma: false });
    assert_eq!(scripts(&p, AGE).keystroke, number);
    assert_eq!(scripts(&p, AGE).format, None);
    assert_eq!(scripts(&p, PAID).keystroke, number);
    assert_eq!(scripts(&p, PAID).shown("1234.5").text, "$1,234.50");
    assert_eq!(scripts(&p, NAME), FieldScripts::default());

    // What Adobe Reader refuses is refused, nothing changing.
    let before = data(&p);
    let text = |t: &str| FieldValue::Text(t.into());
    assert!(p.set_field(BORN, text("someday")).is_err());
    assert!(p.set_field(AGE, text("twelve")).is_err());
    assert!(p.has_xfa());
    assert_eq!(data(&p), before);

    // A date written another way: the data holds it as XFA writes dates, to the day the
    // picture shows.
    p.set_field(BORN, text("Dec 11, 2026")).unwrap();
    p.set_field(MOVED, text("2026/12/1")).unwrap();
    p.set_field(MONTH, text("December 2026")).unwrap();
    p.set_field(PAID, text("1234.5")).unwrap();
    assert!(p.has_xfa(), "{:?}", p.xfa_removed());
    let d = data(&p);
    for kept in [
        "<Born\n>2026-12-11</Born>",
        "<Moved\n>2026-12-01</Moved>",
        "<Month\n>2026-12</Month>",
        "<Paid\n>1234.5</Paid>",
    ] {
        assert!(d.contains(kept), "{kept}: {d}");
    }
    // The field keeps what was typed, shown as the picture shows it.
    assert_eq!(value(&p, BORN), text("Dec 11, 2026"));
    assert_eq!(scripts(&p, BORN).shown("Dec 11, 2026").text, "2026-12-11");
}

#[test]
fn a_date_its_data_holds_its_own_way_takes_it_away() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    p.set_field(ENDED, FieldValue::Text("2026-12-11".into()))
        .unwrap();
    assert!(!p.has_xfa());
    assert!(p.xfa_removed().unwrap().contains(ENDED));
}

#[test]
fn a_field_s_own_format_comes_first() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    let f = p
        .form_fields()
        .into_iter()
        .find(|f| f.name == BORN)
        .unwrap();
    let js = |s: &str| dictionary! { "S" => "JavaScript", "JS" => Object::string_literal(s) };
    let aa = dictionary! {
        "F" => js("AFDate_FormatEx(\"mm/dd/yyyy\");"),
        "K" => js("AFDate_KeystrokeEx(\"mm/dd/yyyy\");"),
    };
    (p.doc.get_dictionary_mut(f.widgets[0].id).unwrap()).set("AA", aa);
    assert_eq!(
        scripts(&p, BORN).format,
        Some(Format::Date("mm/dd/yyyy".into()))
    );
}

#[test]
fn a_field_xfa_works_out_is_emptied_for_adobe_reader_to_work_out_again() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    let xfa = Calculated {
        name: CODE.into(),
        not_done: Some(NotDone::Xfa),
    };
    // A page number stays right: the layout gives it.
    assert_eq!(p.calculations(), vec![xfa]);
    assert!(NotDone::Xfa.said().contains("Adobe Reader"));

    let report = p.fill_fields(&texts(&[(NAME, "Ann")]), false).unwrap();
    assert_eq!(report.not_worked_out, vec![(CODE.into(), NotDone::Xfa)]);
    // A stale value is worse than none.
    assert_eq!(value(&p, CODE), FieldValue::Text(String::new()));
    assert_eq!(value(&p, PAGENO), FieldValue::Text("1".into()));
    // Its data as it was: Adobe Reader works it out again.
    assert!(p.has_xfa(), "{:?}", p.xfa_removed());
    let d = data(&p);
    assert!(d.contains("<Code\n>old code</Code\n>"), "{d}");
    assert!(d.contains("<Name\n>Ann</Name\n>"), "{d}");
}

#[test]
fn undo_puts_the_data_back() {
    let (mut p, id) = hybrid(TEMPLATE, DATA);
    let was = content(&p, id);
    let before = p.before();
    p.set_field(CITY, FieldValue::Text("Victoria".into()))
        .unwrap();
    let undo = before.undo(&p);
    let redo = p.restore(undo);
    assert_eq!(data(&p), was);
    assert_eq!(value(&p, CITY), FieldValue::Text(String::new()));
    p.restore(redo);
    assert!(data(&p).contains("<City\n>Victoria</City>"));
}

#[test]
fn resetting_writes_the_values_reset() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    p.fill_fields(&texts(&[(CITY, "Victoria"), (AGE, "3")]), false)
        .unwrap();
    p.reset_form().unwrap();
    let d = data(&p);
    assert!(
        p.has_xfa(),
        "the field bound to nothing held nothing, and holds nothing"
    );
    assert!(
        d.contains("<City\n></City>") && d.contains("<Age\n></Age>"),
        "{d}"
    );
}

#[test]
fn a_value_the_data_cant_hold_takes_the_xfa_part_away() {
    let cases = [
        (NOTE, "the field is bound to no data"),
        (PHONE, "its data isn't in the file"),
    ];
    for (name, case) in cases {
        let (mut p, _) = hybrid(TEMPLATE, DATA);
        p.set_field(name, FieldValue::Text("x".into())).unwrap();
        assert!(!p.has_xfa(), "{case}");
        let why = p.xfa_removed().expect("why it went");
        assert!(why.contains(name), "{case}: {why}");
        assert_eq!(
            value(&p, name),
            FieldValue::Text("x".into()),
            "{case}: filled"
        );
    }
    // A field the template doesn't have.
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    let f = acro_form(&p);
    let other = p.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => text("Other"),
        "Rect" => rect(150.0, 10.0, 50.0, 12.0), "F" => 4,
    });
    let fields = p.doc.get_dictionary_mut(f).unwrap().get_mut(b"Fields");
    fields.unwrap().as_array_mut().unwrap().push(other.into());
    let pg = p.page_ids()[0];
    let annots = p.doc.get_dictionary_mut(pg).unwrap().get_mut(b"Annots");
    annots.unwrap().as_array_mut().unwrap().push(other.into());
    p.set_field("Other", FieldValue::Text("x".into())).unwrap();
    assert!(!p.has_xfa(), "a field the template lacks");
    assert!(p.xfa_removed().unwrap().contains("Other"));
}

#[test]
fn a_value_only_adobe_reader_s_state_keeps_takes_it_away_once_the_data_changes() {
    // Filled in Adobe Reader before: values the data doesn't hold, which Reader may lose
    // when it works the form out again from changed data.
    for held in [NOTE, PHONE] {
        let (mut p, _) = hybrid(TEMPLATE, DATA);
        let f = p
            .form_fields()
            .into_iter()
            .find(|f| f.name == held)
            .unwrap();
        (p.doc.get_dictionary_mut(f.widgets[0].id).unwrap()).set("V", text("kept"));
        // The data as it was: nothing lost.
        p.set_field(AGE, FieldValue::Text(String::new())).unwrap();
        assert!(p.has_xfa(), "{held}");
        p.set_field(NAME, FieldValue::Text("Ann".into())).unwrap();
        assert!(!p.has_xfa(), "{held}");
        assert!(p.xfa_removed().unwrap().contains(held));
    }
}

#[test]
fn data_holding_more_than_a_value_takes_it_away() {
    let (mut p, _) = hybrid(
        TEMPLATE,
        &DATA.replace("<City\n/>", "<City\n><Street/></City>"),
    );
    p.set_field(CITY, FieldValue::Text("Victoria".into()))
        .unwrap();
    assert!(!p.has_xfa());
}

#[test]
fn rich_text_in_the_data_is_written_as_plain() {
    let rich = "<City xfa:contentType=\"text/html\"\n><body xmlns=\"http://www.w3.org/1999/xhtml\"\
        ><p style=\"x\"><span>Vic</span>toria</p></body></City>";
    let (mut p, _) = hybrid(TEMPLATE, &DATA.replace("<City\n/>", rich));
    // The same words: the rich text stays.
    p.set_field(CITY, FieldValue::Text("Victoria".into()))
        .unwrap();
    assert!(data(&p).contains(rich));
    // Others: plain text, no longer said to be rich.
    p.set_field(CITY, FieldValue::Text("Nanaimo".into()))
        .unwrap();
    assert!(p.has_xfa());
    assert!(data(&p).contains("<form1\n><Page1\n><Name\n>old</Name\n>"));
    assert!(data(&p).contains("<City\n>Nanaimo</City>"), "{}", data(&p));
}

#[test]
fn fields_sharing_their_data_write_it_once() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    p.fill_fields(&texts(&[(SIN, "123"), (SIN2, "123")]), false)
        .unwrap();
    assert!(data(&p).contains("<Sin\n>123</Sin>"));
    // One changed: its value is the data's, as Adobe Reader shows it in both.
    p.set_field(SIN2, FieldValue::Text("456".into())).unwrap();
    assert!(data(&p).contains("<Sin\n>456</Sin>"));
    // Two given different values: the data can't hold both.
    p.fill_fields(&texts(&[(SIN, "1"), (SIN2, "2")]), false)
        .unwrap();
    assert!(!p.has_xfa());
    let why = p.xfa_removed().unwrap();
    assert!(why.contains(SIN) && why.contains(SIN2), "{why}");
}

/// A drawing called as a field is counted in the field's name, as Adobe's form designer
/// counts it: each value goes into its own field's data, not its neighbour's.
#[test]
fn a_drawing_of_a_field_s_name_is_counted_in_its_name() {
    let field = "<field name=\"Name\"><ui><textEdit/></ui></field>";
    let template = TEMPLATE.replacen(field, &format!("<draw name=\"Name\"/>{field}"), 1);
    let (mut p, _) = hybrid(&template, DATA);
    // After the drawing, the designer's Name[1] is the first field, its data the first Name.
    p.set_field(NAME2, FieldValue::Text("first".into()))
        .unwrap();
    assert!(p.has_xfa(), "{:?}", p.xfa_removed());
    let d = data(&p);
    assert!(d.contains("<Name\n>first</Name\n><Name\n/>"), "{d}");
}

#[test]
fn changing_the_fields_themselves_takes_it_away() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    let id = p
        .form_fields()
        .into_iter()
        .find(|f| f.name == CITY)
        .unwrap()
        .widgets[0]
        .id;
    p.delete_form_field(id).unwrap();
    assert!(!p.has_xfa());
    assert!(p.xfa_removed().is_some());
}

#[test]
fn an_xfa_part_in_one_stream_is_written_too() {
    let (mut p, _) = hybrid(TEMPLATE, DATA);
    let whole = format!("{PREAMBLE}{TEMPLATE}{DATA}{POSTAMBLE}");
    let one = stream(&mut p, &whole);
    let f = acro_form(&p);
    (p.doc.get_dictionary_mut(f).unwrap()).set("XFA", one);
    p.set_field(CITY, FieldValue::Text("Victoria".into()))
        .unwrap();
    assert!(p.has_xfa());
    let now = content(&p, one);
    assert_eq!(now, whole.replace("<City\n/>", "<City\n>Victoria</City>"));
}

#[test]
fn an_xfa_part_it_cant_read_still_goes() {
    for broken in [
        "<template",
        "<template xmlns=\"x\"><subform name=\"form1\">",
    ] {
        let (mut p, _) = hybrid(broken, DATA);
        p.set_field(CITY, FieldValue::Text("Victoria".into()))
            .unwrap();
        assert!(!p.has_xfa(), "{broken}");
    }
}

/// A hybrid form's buttons, as Adobe's form designer writes them: Adobe Reader runs each one's
/// XFA click script. Those of one call LimarePDF knows first, as the survey's forms write them
/// (a comment before one, a `&` in an address, one after a drawing of its name), then those it
/// doesn't; last, a master page's, on every page.
const BUTTONS: &str = concat!(
    r#"<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
<subform name="form1"><subform name="Page1">
<field name="Name"><ui><textEdit/></ui></field>
<draw name="Help"><value><text>Help</text></value></draw>
<field name="Help"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">app.launchURL("https://www.canada.ca/en/help.html", true);</script></event></field>
<field name="Web"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">// links become active when forms are Reader Extended
app.launchURL("https://www.canada.ca/en/services.html?a=1&amp;b=2", true);</script></event></field>
<field name="Save"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">app.execMenuItem("SaveAs");</script></event></field>
<field name="Print"><ui><button highlight="inverted"/></ui><event activity="click"><script contentType="application/x-javascript">xfa.host.print(1, "0", (xfa.host.numPages -1).toString(), 0, 0, 0, 0, 0);</script></event></field>
<field name="Clear"><ui><button/></ui><bind match="none"/><event activity="click"><script contentType="application/x-javascript">/* Clear the form. */
xfa.host.resetData();</script></event></field>
<field name="Third"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">xfa.host.currentPage = 2;</script></event></field>
<field name="First"><ui><button/></ui><event activity="mouseEnter"><script contentType="application/x-javascript">this.border.fill.color.value = "0,0,0";</script></event><event activity="click"><script contentType="application/x-javascript">xfa.host.currentPage = "0";</script></event></field>
<field name="Own"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">app.launchURL("https://www.canada.ca/", true);</script></event></field>
<field name="Script"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">app.launchURL("javascript:app.alert(1)");</script></event></field>
<field name="Ask"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">if (xfa.host.messageBox("Clear the form?", "Clear", 2, 2) == 4) { xfa.host.resetData(); }</script></event></field>
<field name="Two"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">xfa.host.resetData(); utils.resetBarcode();</script></event></field>
<field name="Built"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">app.launchURL("https://www.canada.ca/" + lang, true);</script></event></field>
<field name="Some"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">xfa.host.resetData("$form.form1.Page1.Name");</script></event></field>
<field name="Part"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">xfa.host.print(1, "0", "0", 0, 0, 0, 0, 0);</script></event></field>
<field name="Note"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">xfa.host.messageBox("Keep your receipts.", "Note 3", 3);</script></event></field>
<field name="Far"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">xfa.host.currentPage = 9;</script></event></field>
<field name="Calc"><ui><button/></ui><event activity="click"><script>xfa.host.resetData()</script></event></field>
<field name="Server"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript" runAt="server">xfa.host.resetData();</script></event></field>
<field name="Down"><ui><button/></ui><event activity="mouseDown"><script contentType="application/x-javascript">xfa.host.resetData();</script></event><event activity="click"><script contentType="application/x-javascript">xfa.host.resetData();</script></event></field>
<field name="Locked" access="readOnly"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">xfa.host.resetData();</script></event></field>
<field name="Open"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">/* xfa.host.resetData();</script></event></field>
<field name="Odd"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">app.launchURL("https:\x2f\x2fexample.org");</script></event></field>
"#,
    "<field name=\"Escaped\"><ui><button/></ui><event activity=\"click\"><script contentType=\"application/x-javascript\">app.launchURL('https:\\/\\/example.org\\u002Fa');</script></event></field>",
    r#"
<field name="Sent"><ui><button/></ui><event activity="click"><submit target="mailto:forms@example.org"/></event></field>
</subform>
<pageSet><pageArea name="Page"><subform name="Footer"><field name="Print"><ui><button/></ui><event activity="click"><script contentType="application/x-javascript">xfa.host.print(1, "0", (xfa.host.numPages -1).toString(), 0, 0, 0, 0, 0);</script></event></field></subform></pageArea></pageSet>
</subform>
</template>"#
);

/// The footer's print button of [`BUTTONS`]'s master page, on page `page` (counted from 0).
fn footer(page: usize) -> String {
    format!("form1[0].#pageSet[0].Page[{page}].Footer[0].Print[0]")
}

const BUTTON_DATA: &str = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\">\
<xfa:data><form1><Page1><Name>old</Name></Page1></form1></xfa:data></xfa:datasets>";

/// The buttons of [`BUTTONS`] whose script LimarePDF doesn't do: each says it works through
/// the form's scripts.
const UNKNOWN: [&str; 14] = [
    "Ask", "Two", "Built", "Some", "Part", "Note", "Far", "Calc", "Server", "Down", "Locked",
    "Open", "Odd", "Sent",
];

/// A field of [`BUTTONS`]'s first page by its name in the form: Help is the second of its name,
/// after the drawing.
fn named(field: &str) -> String {
    let n = usize::from(field == "Help");
    format!("form1[0].Page1[0].{field}[{n}]")
}

/// [`BUTTONS`] as a hybrid form of three pages: a text field and the buttons, as Adobe's form
/// designer makes them, with no action of their own but `Own`, which prints; the footer's
/// button once for each page.
fn buttons() -> Pdf {
    let mut p = page();
    let mut fields = vec![dictionary! {
        "FT" => "Tx", "T" => text(&named("Name")), "V" => text("old"),
        "Rect" => rect(10.0, 180.0, 100.0, 12.0), "F" => 4,
    }];
    let page1 = BUTTONS.split("</subform>").next().unwrap();
    let names = page1
        .split("<field name=\"")
        .skip(2)
        .map(|s| s[..s.find('"').unwrap()].to_string());
    for (i, name) in names.chain((0..3).map(footer)).enumerate() {
        let full = match name.contains('[') {
            true => name.clone(),
            false => named(&name),
        };
        let mut d = dictionary! {
            "FT" => "Btn", "Ff" => 1 << 16, "T" => text(&full), "F" => 4,
            "Rect" => rect(10.0, 170.0 - 5.0 * i as f32, 40.0, 4.0),
        };
        if name == "Own" {
            d.set("A", dictionary! { "S" => "Named", "N" => "Print" });
        }
        fields.push(d);
    }
    form(&mut p, fields);
    for i in 1..3 {
        p.insert_blank(i, 300.0, 200.0).unwrap();
    }
    let mut xfa = Vec::new();
    for (name, body) in [
        ("preamble", PREAMBLE),
        ("template", BUTTONS),
        ("datasets", BUTTON_DATA),
        ("postamble", POSTAMBLE),
    ] {
        xfa.push(text(name));
        xfa.push(stream(&mut p, body).into());
    }
    let f = acro_form(&p);
    (p.doc.get_dictionary_mut(f).unwrap()).set("XFA", xfa);
    p
}

/// What a click on the button `field` of [`BUTTONS`]'s first page, or of the full name
/// `field`, does.
fn clicked(p: &Pdf, field: &str) -> Vec<ButtonAction> {
    let name = match field.contains('[') {
        true => field.to_string(),
        false => named(field),
    };
    let f = p.form_fields().into_iter().find(|f| f.name == name);
    p.button_actions(&f.unwrap_or_else(|| panic!("no {name}")).widgets[0])
}

#[test]
fn a_button_of_one_call_it_knows_does_what_the_call_does() {
    let p = buttons();
    crate::common::seeds::pdf(&p);
    crate::common::seeds::seed("xfa", format!("{BUTTONS}\0{BUTTON_DATA}\0new").as_bytes());
    let web = "https://www.canada.ca/en/services.html?a=1&b=2";
    let known = [
        ("Web", ButtonAction::Uri(web.into())),
        ("Save", ButtonAction::SaveAs),
        ("Print", ButtonAction::Print),
        ("Clear", ButtonAction::Reset(ResetFields::All)),
        ("Third", ButtonAction::Page(2)),
        ("First", ButtonAction::Page(0)),
        ("Escaped", ButtonAction::Uri("https://example.org/a".into())),
        // An address it doesn't open, as a link's.
        (
            "Script",
            ButtonAction::Unfollowed(Unfollowed::Address("javascript:app.alert(1)".into())),
        ),
        // A button's own action is what it does: Adobe's form designer gives it none.
        ("Own", ButtonAction::Print),
        (
            "Help",
            ButtonAction::Uri("https://www.canada.ca/en/help.html".into()),
        ),
    ];
    for (field, does) in known {
        assert_eq!(clicked(&p, field), [does], "{field}");
    }
    for page in 0..3 {
        let print = [ButtonAction::Print];
        assert_eq!(clicked(&p, &footer(page)), print, "page {page}");
    }
    for field in UNKNOWN {
        assert_eq!(clicked(&p, field), [], "{field}");
    }
}

#[test]
fn its_buttons_do_nothing_once_the_xfa_part_is_gone() {
    let mut p = buttons();
    let id = p.form_field(&named("Name")).unwrap().widgets[0].id;
    p.delete_form_field(id).unwrap();
    assert!(!p.has_xfa());
    assert_eq!(clicked(&p, "Web"), []);
    assert_eq!(clicked(&p, "Own"), [ButtonAction::Print]);
}

#[test]
fn a_reset_button_resets_the_form_and_its_xfa_data() {
    let mut p = buttons();
    let reset = clicked(&p, "Clear");
    assert!(p.button_changes(&reset).unwrap());
    assert_eq!(value(&p, &named("Name")), FieldValue::Text(String::new()));
    assert!(p.has_xfa(), "{:?}", p.xfa_removed());
    assert!(data(&p).contains("<Name></Name>"), "{}", data(&p));
}

/// The button's properties say what a click does; when they change, the XFA part goes, and
/// the button keeps what it did as an ordinary action, which every PDF reader follows.
#[test]
fn a_button_s_xfa_click_becomes_its_own_action_when_its_properties_change() {
    let mut p = buttons();
    let id = p.form_field(&named("Web")).unwrap().widgets[0].id;
    let web = ButtonAction::Uri("https://www.canada.ca/en/services.html?a=1&b=2".into());
    let mut props = p.field_properties(id).unwrap();
    let KindProperties::Button { label, actions, .. } = &mut props.kind else {
        panic!("not a button: {:?}", props.kind);
    };
    let does: Vec<&ButtonAction> = actions.iter().map(|s| s.does()).collect();
    assert_eq!(does, [&web]);
    *label = "Services".into();
    p.set_field_properties(id, &props).unwrap();
    assert!(!p.has_xfa());
    let a = p.doc.get_dictionary(id).unwrap().get(b"A").unwrap();
    let a = p.doc.dereference(a).unwrap().1.as_dict().unwrap();
    assert_eq!(a.get(b"S").unwrap().as_name().unwrap(), b"URI");
    assert_eq!(clicked(&p, "Web"), [web]);
    // Saved and opened again, as another reader would.
    let again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert_eq!(clicked(&again, "Web").len(), 1);
}
