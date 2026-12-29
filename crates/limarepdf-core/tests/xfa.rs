//! A hybrid form's XFA part (#236): kept when the form's values change, each changed value
//! written into its data as Adobe Reader binds it, every other byte as it was; taken away, as
//! before, when a value can't be written there or the fields themselves change. Its buttons
//! whose click script is one call LimarePDF knows do what the call does. A form made for Adobe
//! Reader alone (XFA-only) has its answers read from its data, read only.

use crate::form_fill::{acro_form, form, page, rect, text, value};
use limarepdf_core::{
    ButtonAction, Calculated, FieldScripts, FieldValue, Format, Keystroke, KindProperties, NotDone,
    Pdf, ResetFields, Unfollowed, XfaAnswer, XfaKind,
};
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream};
use std::time::{Duration, Instant};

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

/// A form made for Adobe Reader alone, as Adobe's form designer writes one: fields of every
/// kind, each asking its question its own way (a caption, a tooltip, spoken text, rich text,
/// nothing), bound by name, globally, by a reference and to nothing; tables of rows.
const ONLY_TEMPLATE: &str = r#"<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
<subform name="form1" layout="tb">
<pageSet><pageArea name="Page1"><field name="PageNo"><ui><numericEdit/></ui><bind match="none"/></field></pageArea></pageSet>
<subform name="Applicant" layout="tb">
<field name="Family"><ui><textEdit/></ui><caption><value><text>Family name</text></value></caption></field>
<field name="Given"><ui><textEdit/></ui><caption><value><text>Given</text></value></caption><assist><speak>Applicant's  given
 names</speak><toolTip>Given names</toolTip></assist></field>
<field name="Nick"><ui><textEdit/></ui><caption><value><text>Nickname</text></value></caption><assist><speak priority="caption">Never read</speak><toolTip>Nor this</toolTip></assist></field>
<field name="Born"><ui><dateTimeEdit/></ui><format><picture>date{D MMMM YYYY}</picture></format><assist><toolTip>Date of birth</toolTip></assist></field>
<field name="Income"><ui><numericEdit/></ui><format><picture>num{$z,zzz,zz9.99}</picture></format><caption><value><exData contentType="text/html"><body xmlns="http://www.w3.org/1999/xhtml"><p>Yearly</p><p><span>in</span>come</p></body></exData></value></caption></field>
<field name="Count"><ui><numericEdit/></ui></field>
<draw name="Agree"><value><text>Read this first.</text></value></draw>
<field name="Agree"><ui><checkButton/></ui><items><integer>1</integer><integer>0</integer></items><caption><value><text>I agree</text></value></caption></field>
<exclGroup name="Size"><assist><toolTip>Size</toolTip></assist>
<field name="S"><ui><checkButton shape="round"/></ui><items><text>small</text></items><caption><value><text>Small</text></value></caption></field>
<field name="L"><ui><checkButton shape="round"/></ui><items><text>large</text></items><caption><value><text>Large</text></value></caption></field>
</exclGroup>
<field name="Prov"><ui><choiceList/></ui><caption><value><text>Province</text></value></caption><items><text>Alberta</text><text>British Columbia</text></items><items save="1"><text>AB</text><text>BC</text></items></field>
<field name="Note"><ui><textEdit multiLine="1"/></ui></field>
<field name="Pin"><ui><passwordEdit/></ui></field>
<field name="Sin"><ui><textEdit/></ui><bind match="global"/></field>
<field name="Total" access="readOnly"><ui><numericEdit/></ui><bind match="dataRef" ref="$record.Sums.Total"/><calculate><script contentType="application/x-javascript">this.rawValue = Count.rawValue * 2;</script></calculate></field>
<field name="Lang"><ui><textEdit/></ui><value><text>English</text></value></field>
<field name="Secret" presence="hidden"><ui><textEdit/></ui></field>
<field name="Parent"><ui><textEdit/></ui><bind match="none"/><caption><value><text>Parent's name</text></value></caption></field>
<field name="Spouse"><ui><textEdit/></ui><bind match="none"/></field>
<field name="Office" access="readOnly"><ui><textEdit/></ui><bind match="none"/></field>
<field name="Shown" presence="hidden"><ui><textEdit/></ui><bind match="none"/></field>
<field name="Go"><ui><button/></ui></field>
<field name="Sign"><ui><signature/></ui></field>
<subform><field name="City"><ui><textEdit/></ui></field></subform>
</subform>
<subform name="Children" layout="tb">
<subform name="Child" layout="row"><occur min="2" max="-1"/><field name="Name"><ui><textEdit/></ui><caption><value><text>Child's name</text></value></caption></field></subform>
</subform>
<subform name="Jobs" layout="tb">
<subform name="Job" layout="row"><occur min="3" max="-1"/><field name="Title"><ui><textEdit/></ui></field></subform>
</subform>
<subform name="Pets" layout="tb">
<subform name="Pet" layout="row"><occur max="3"/><field name="Kind"><ui><textEdit/></ui></field></subform>
</subform>
<subform name="Spare" layout="tb">
<subform layout="row"><occur min="0" max="-1" initial="2"/><field name="Item"><ui><textEdit/></ui></field></subform>
</subform>
</subform>
</template>"#;

/// [`ONLY_TEMPLATE`]'s data, as Adobe writes it: rich text in one value, more pets than the table
/// takes, one job of the three rows the table always has, no spare rows.
const ONLY_DATA: &str = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"\
><xfa:data><form1><Applicant><Family>Tremblay</Family><Given>Marie Anne</Given><Nick/>\
<Born>1990-04-01</Born><Income>52000.5</Income><Count>3.00000000</Count><Agree>1</Agree>\
<Size>large</Size><Prov>BC</Prov><Note xfa:contentType=\"text/html\"><body \
xmlns=\"http://www.w3.org/1999/xhtml\"><p>Two</p><p>lines<br/>and a <b>half</b></p></body></Note>\
<Pin>1234</Pin><Secret>hidden answer</Secret><City>Nanaimo</City></Applicant>\
<Sin>123 456 789</Sin><Sums><Total>6</Total></Sums>\
<Children><Child><Name>L\u{e9}a</Name></Child><Child><Name>No\u{e9}</Name></Child>\
<Child><Name>Zo\u{e9}</Name></Child></Children><Jobs><Job><Title>Baker</Title></Job></Jobs>\
<Pets><Pet><Kind>cat</Kind></Pet><Pet><Kind>dog</Kind></Pet><Pet><Kind>fish</Kind></Pet>\
<Pet><Kind>bird</Kind></Pet></Pets></form1></xfa:data></xfa:datasets>";

/// What Adobe Reader saved of [`ONLY_TEMPLATE`]'s state (its `form` packet): the values of the
/// fields bound to no data, among the others' places.
const ONLY_STATE: &str = "<form checksum=\"x\" xmlns=\"http://www.xfa.org/schema/xfa-form/2.8/\">\
<subform name=\"form1\"><instanceManager name=\"_Applicant\"/><subform name=\"Applicant\">\
<field name=\"Family\"/><draw name=\"Agree\"/><field name=\"Agree\"/>\
<field name=\"Parent\"><value><text>Pat Tremblay</text></value></field><field name=\"Spouse\"/>\
<field name=\"Office\"><value><text>Received</text></value></field>\
<field name=\"Shown\"><value><text>helper</text></value></field></subform></subform></form>";

/// A made-up form made for Adobe Reader alone, as Adobe's form designer writes one: a page and
/// no ordinary fields, the XFA part `packets` (each a name and a body; one named `xdp`, the
/// whole part in one stream), and `NeedsRendering`.
fn xfa_only(packets: &[(&str, &str)]) -> Pdf {
    let mut p = page();
    form(&mut p, Vec::new());
    let xfa: Object = match packets {
        [("xdp", whole)] => stream(&mut p, whole).into(),
        _ => {
            let mut xfa = Vec::new();
            for (name, body) in packets {
                xfa.push(text(name));
                xfa.push(stream(&mut p, body).into());
            }
            xfa.into()
        }
    };
    let f = acro_form(&p);
    (p.doc.get_dictionary_mut(f).unwrap()).set("XFA", xfa);
    p.doc.catalog_mut().unwrap().set("NeedsRendering", true);
    assert!(p.xfa_only());
    p
}

/// An answer, put in a line to compare: its name, its section, its question, its kind, its
/// value, how it is shown.
type Row = (String, String, String, XfaKind, FieldValue, String);

fn row(a: &XfaAnswer) -> Row {
    (
        a.name.clone(),
        a.section.join(" > "),
        a.question.clone(),
        a.kind,
        a.value.clone(),
        a.shown.clone(),
    )
}

fn want(name: &str, section: &str, question: &str, kind: XfaKind, value: FieldValue) -> Row {
    let shown = match &value {
        FieldValue::Text(t) => t.clone(),
        _ => String::new(),
    };
    (
        format!("form1[0].{name}"),
        section.into(),
        question.into(),
        kind,
        value,
        shown,
    )
}

fn t(s: &str) -> FieldValue {
    FieldValue::Text(s.into())
}

fn chose(s: &[&str]) -> FieldValue {
    FieldValue::Choice(s.iter().map(|s| s.to_string()).collect())
}

#[test]
fn an_xfa_only_form_s_answers_are_read_from_its_data() {
    let mut p = xfa_only(&[
        ("preamble", PREAMBLE),
        ("template", ONLY_TEMPLATE),
        ("datasets", ONLY_DATA),
        ("form", ONLY_STATE),
        ("postamble", POSTAMBLE),
    ]);
    crate::common::seeds::pdf(&p);
    // Its packets as the xfa target reads them, the saved state first of the values.
    let seed = format!("{ONLY_TEMPLATE}\0{ONLY_DATA}\0{ONLY_STATE}");
    crate::common::seeds::seed("xfa", seed.as_bytes());
    let got = p.xfa_answers().unwrap();
    assert!(!got.cut);
    let rows: Vec<Row> = got.answers.iter().map(row).collect();
    use XfaKind::*;
    let a = "Applicant";
    let mut expected = vec![
        want(
            "Applicant[0].Family[0]",
            a,
            "Family name",
            Text,
            t("Tremblay"),
        ),
        // Spoken text first, its spaces run together; then a tooltip, then a caption, unless
        // the spoken text says which comes first.
        want(
            "Applicant[0].Given[0]",
            a,
            "Applicant's given names",
            Text,
            t("Marie Anne"),
        ),
        want("Applicant[0].Nick[0]", a, "Nickname", Text, t("")),
        want(
            "Applicant[0].Born[0]",
            a,
            "Date of birth",
            Date,
            t("1990-04-01"),
        ),
        want(
            "Applicant[0].Income[0]",
            a,
            "Yearly income",
            Number,
            t("52000.5"),
        ),
        // Nothing to ask: its name.
        want("Applicant[0].Count[0]", a, "Count", Number, t("3.00000000")),
        // After a drawing of its name, as the designer counts them.
        want(
            "Applicant[0].Agree[1]",
            a,
            "I agree",
            Check,
            FieldValue::Check(true),
        ),
        want("Applicant[0].Size[0]", a, "Size", Radio, chose(&["large"])),
        want("Applicant[0].Prov[0]", a, "Province", List, chose(&["BC"])),
        want(
            "Applicant[0].Note[0]",
            a,
            "Note",
            Text,
            t("Two\nlines\nand a half"),
        ),
        want("Applicant[0].Pin[0]", a, "Pin", Password, t("1234")),
        // Its data at the top of the record, where it is found.
        want("Applicant[0].Sin[0]", a, "Sin", Text, t("123 456 789")),
        want("Applicant[0].Total[0]", a, "Total", Number, t("6")),
        // No data for it: its default.
        want("Applicant[0].Lang[0]", a, "Lang", Text, t("English")),
        // Hidden, but holding an answer: which parts show is up to the form's scripts.
        want(
            "Applicant[0].Secret[0]",
            a,
            "Secret",
            Text,
            t("hidden answer"),
        ),
        // Bound to no data: what Adobe Reader saved, when people fill it in.
        want(
            "Applicant[0].Parent[0]",
            a,
            "Parent's name",
            Text,
            t("Pat Tremblay"),
        ),
        want("Applicant[0].Spouse[0]", a, "Spouse", Text, t("")),
        // Through a subform of no name.
        want(
            "Applicant[0].#subform[0].City[0]",
            a,
            "City",
            Text,
            t("Nanaimo"),
        ),
    ];
    // A row for each of the table's in the data, at least its minimum, at most its maximum;
    // with no data, as many as it starts with.
    for (i, name) in ["L\u{e9}a", "No\u{e9}", "Zo\u{e9}"].iter().enumerate() {
        expected.push(want(
            &format!("Children[0].Child[{i}].Name[0]"),
            &format!("Children > Child, row {}", i + 1),
            "Child's name",
            Text,
            t(name),
        ));
    }
    for (i, title) in ["Baker", "", ""].iter().enumerate() {
        expected.push(want(
            &format!("Jobs[0].Job[{i}].Title[0]"),
            &format!("Jobs > Job, row {}", i + 1),
            "Title",
            Text,
            t(title),
        ));
    }
    for (i, kind) in ["cat", "dog", "fish"].iter().enumerate() {
        expected.push(want(
            &format!("Pets[0].Pet[{i}].Kind[0]"),
            &format!("Pets > Pet, row {}", i + 1),
            "Kind",
            Text,
            t(kind),
        ));
    }
    // Rows of no name: their fields numbered through them, as the designer numbers them.
    for i in 0..2 {
        expected.push(want(
            &format!("Spare[0].#subform[{i}].Item[{i}]"),
            &format!("Spare > Row {}", i + 1),
            "Item",
            Text,
            t(""),
        ));
    }
    // As the form shows them: a date and a number in their patterns, a number of none as a
    // number is written, a box ticked, a choice's words.
    for (name, shown) in [
        ("Born", "1 April 1990"),
        ("Income", "$52,000.50"),
        ("Count", "3"),
        ("Agree", "Ticked"),
        ("Size", "Large"),
        ("Prov", "British Columbia"),
    ] {
        let at = (expected.iter())
            .position(|r| r.0.contains(&format!(".{name}[")))
            .unwrap();
        expected[at].5 = shown.into();
    }
    assert_eq!(rows.len(), expected.len(), "{rows:#?}");
    for (got, want) in rows.iter().zip(&expected) {
        assert_eq!(got, want);
    }
    let flagged = |f: fn(&XfaAnswer) -> bool| -> Vec<&str> {
        (got.answers.iter().filter(|a| f(a)))
            .map(|a| a.name.as_str())
            .collect()
    };
    assert_eq!(
        flagged(|a| a.calculated),
        ["form1[0].Applicant[0].Total[0]"]
    );
    assert_eq!(
        flagged(|a| a.unbound),
        [
            "form1[0].Applicant[0].Parent[0]",
            "form1[0].Applicant[0].Spouse[0]"
        ]
    );

    // Read only: nothing fills it in, and it has no other fields.
    assert!(p.form_fields().is_empty());
    let fill = p.fill_fields(&texts(&[("form1[0].Applicant[0].Family[0]", "x")]), false);
    assert!(fill.is_err());
    assert_eq!(p.xfa_answers().unwrap(), got);
}

#[test]
fn a_box_not_ticked_and_nothing_chosen() {
    let data = ONLY_DATA
        .replace("<Agree>1</Agree>", "<Agree>0</Agree>")
        .replace("<Size>large</Size>", "<Size/>")
        .replace("<Prov>BC</Prov>", "<Prov>ON</Prov>");
    let p = xfa_only(&[("template", ONLY_TEMPLATE), ("datasets", &data)]);
    let got = p.xfa_answers().unwrap();
    let find = |n: &str| {
        let a = (got.answers.iter()).find(|a| a.name.contains(&format!(".{n}[")));
        (a.unwrap().value.clone(), a.unwrap().shown.clone())
    };
    assert_eq!(
        find("Agree"),
        (FieldValue::Check(false), "Not ticked".into())
    );
    assert_eq!(find("Size"), (chose(&[]), String::new()));
    // A choice the list doesn't hold: as the data holds it.
    assert_eq!(find("Prov"), (chose(&["ON"]), "ON".into()));
    // No saved state: the fields bound to no data have no answer.
    assert_eq!(find("Parent"), (t(""), String::new()));
}

#[test]
fn a_form_with_no_data_shows_what_it_starts_with() {
    let whole = format!("{PREAMBLE}{ONLY_TEMPLATE}{POSTAMBLE}");
    for p in [
        xfa_only(&[("template", ONLY_TEMPLATE)]),
        xfa_only(&[("xdp", &whole)]),
    ] {
        let got = p.xfa_answers().unwrap();
        let answered: Vec<(&str, &FieldValue)> = (got.answers.iter())
            .filter(|a| !matches!(&a.value, FieldValue::Text(s) if s.is_empty()))
            .filter(|a| !matches!(&a.value, FieldValue::Choice(c) if c.is_empty()))
            .filter(|a| a.value != FieldValue::Check(false))
            .map(|a| (a.name.as_str(), &a.value))
            .collect();
        assert_eq!(answered, [("form1[0].Applicant[0].Lang[0]", &t("English"))]);
        // Each table's rows as it starts: its minimum, or as many as it says.
        let rows = |table: &str| {
            (got.answers.iter())
                .filter(|a| a.name.starts_with(&format!("form1[0].{table}[0].")))
                .count()
        };
        assert_eq!(
            [rows("Children"), rows("Jobs"), rows("Pets"), rows("Spare")],
            [2, 3, 1, 2]
        );
    }
}

/// A table's `<occur>` read as Adobe reads it: a maximum not given is the minimum, so
/// `min="3"` alone is a table of three, the data's rows past them left out, and `min="0"`
/// alone a table of none; a minimum below nothing is one.
#[test]
fn a_table_with_no_maximum_has_as_many_rows_as_its_minimum() {
    let template = "<template><subform name=\"form1\">\
        <subform name=\"T\"><occur min=\"3\"/><field name=\"A\"><ui><textEdit/></ui></field>\
        </subform><subform name=\"N\"><occur min=\"0\"/><field name=\"B\"><ui><textEdit/></ui>\
        </field></subform><subform name=\"M\"><occur min=\"-2\" max=\"5\"/><field name=\"C\">\
        <ui><textEdit/></ui></field></subform></subform></template>";
    let data = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"><xfa:data>\
        <form1><T><A>1</A></T><T><A>2</A></T><T><A>3</A></T><T><A>4</A></T><T><A>5</A></T>\
        <N><B>x</B></N></form1></xfa:data></xfa:datasets>";
    let got = xfa_only(&[("template", template), ("datasets", data)])
        .xfa_answers()
        .unwrap();
    let got: Vec<(&str, &FieldValue)> = (got.answers.iter())
        .map(|a| (a.name.as_str(), &a.value))
        .collect();
    assert_eq!(
        got,
        [
            ("form1[0].T[0].A[0]", &t("1")),
            ("form1[0].T[1].A[0]", &t("2")),
            ("form1[0].T[2].A[0]", &t("3")),
            ("form1[0].M[0].C[0]", &t("")),
        ]
    );
}

/// A subform with no data of its name, `Born` here, as Adobe merges one: a new data group
/// with nothing in it is made for it, so its fields take nothing by name, but a reference
/// from the record or the data, or a global name, finds the data around it.
const NO_GROUP_TEMPLATE: &str = "<template><subform name=\"form1\"><subform name=\"Applicant\">\
    <subform name=\"Born\">\
    <field name=\"Age\"><ui><textEdit/></ui><bind match=\"dataRef\" ref=\"$record.Applicant.Age\"/>\
    </field><field name=\"Home\"><ui><textEdit/></ui><bind match=\"global\"/></field>\
    <field name=\"Note\"><ui><textEdit/></ui></field>\
    <field name=\"Here\"><ui><textEdit/></ui><bind match=\"dataRef\" ref=\"$.Here\"/></field>\
    <subform name=\"Kid\"><occur min=\"2\" max=\"-1\"/><field name=\"Family\"><ui><textEdit/></ui>\
    <bind match=\"dataRef\" ref=\"$data.form1.Family\"/></field></subform>\
    </subform></subform></subform></template>";
const NO_GROUP_DATA: &str = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\">\
    <xfa:data><form1><Applicant><Age>41</Age><Note>not hers</Note><Here>not hers</Here>\
    </Applicant><Home>Lima</Home><Family>Doe</Family></form1></xfa:data></xfa:datasets>";

#[test]
fn a_subform_with_no_data_of_its_own_still_finds_the_data_around_it() {
    let got = xfa_only(&[("template", NO_GROUP_TEMPLATE), ("datasets", NO_GROUP_DATA)])
        .xfa_answers()
        .unwrap();
    let got: Vec<(&str, &FieldValue)> = (got.answers.iter())
        .map(|a| (a.name.as_str(), &a.value))
        .collect();
    let at = |n: &str| format!("form1[0].Applicant[0].Born[0].{n}");
    let want = [
        (at("Age[0]"), t("41")),
        (at("Home[0]"), t("Lima")),
        (at("Note[0]"), t("")),
        (at("Here[0]"), t("")),
        // A table with no data of its own has its minimum rows, as the merge has data.
        (at("Kid[0].Family[0]"), t("Doe")),
        (at("Kid[1].Family[0]"), t("Doe")),
    ];
    let want: Vec<(&str, &FieldValue)> = want.iter().map(|(n, v)| (n.as_str(), v)).collect();
    assert_eq!(got, want);
}

/// Filling a hybrid's field bound so writes its value where its reference points.
#[test]
fn a_field_with_no_data_group_of_its_own_is_written_where_its_reference_points() {
    let age = "form1[0].Applicant[0].Born[0].Age[0]";
    let mut p = page();
    let field =
        dictionary! { "FT" => "Tx", "T" => text(age), "Rect" => rect(10.0, 10.0, 90.0, 12.0) };
    form(&mut p, vec![field]);
    let f = acro_form(&p);
    let mut xfa = Vec::new();
    for (name, body) in [("template", NO_GROUP_TEMPLATE), ("datasets", NO_GROUP_DATA)] {
        xfa.push(text(name));
        xfa.push(stream(&mut p, body).into());
    }
    (p.doc.get_dictionary_mut(f).unwrap()).set("XFA", xfa);
    p.set_field(age, t("42")).unwrap();
    assert!(p.has_xfa(), "{:?}", p.xfa_removed());
    assert!(data(&p).contains("<Applicant><Age>42</Age><Note>not hers</Note>"));
}

/// A field drawn as a prototype is (Designer's style sheets): its own `<bind>` says how it
/// binds, else its prototype's, found in the template; one in another file isn't followed.
#[test]
fn a_field_with_a_prototype_binds_as_its_own_bind_or_its_prototype_says() {
    let sheet = "usehref=\".#som($template.#subform.designer__stylesheet.Checkbox)\"";
    let template = format!(
        "<template><subform name=\"form1\"><proto><subform name=\"designer__stylesheet\">\
         <field name=\"Checkbox\"><ui><checkButton/></ui></field></subform>\
         <field id=\"P1\"><bind match=\"global\"/></field></proto><subform name=\"Pay\">\
         <field name=\"Cheque\" {sheet}><ui><checkButton/></ui><items><text>1</text>\
         <text>0</text></items><bind match=\"dataRef\" ref=\"$.Option\"/></field>\
         <field name=\"Card\" {sheet}><ui><checkButton/></ui><items><text>2</text>\
         <text>0</text></items><bind match=\"dataRef\" ref=\"$.Option\"/></field>\
         <field name=\"Agree\" {sheet}><ui><checkButton/></ui></field>\
         <field name=\"Home\" use=\"#P1\"><ui><textEdit/></ui></field>\
         <field name=\"Far\" usehref=\"other.xdp#som($template.#subform.designer__stylesheet.\
         Checkbox)\"><ui><textEdit/></ui></field></subform></subform></template>"
    );
    let data = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"><xfa:data>\
        <form1><Pay><Agree>1</Agree><Far>far</Far><Option>1</Option></Pay><Home>Lima</Home>\
        </form1></xfa:data></xfa:datasets>";
    let got = xfa_only(&[("template", &template), ("datasets", data)])
        .xfa_answers()
        .unwrap();
    let got: Vec<(&str, &FieldValue)> = (got.answers.iter())
        .map(|a| (a.name.as_str(), &a.value))
        .collect();
    assert_eq!(
        got,
        [
            ("form1[0].Pay[0].Cheque[0]", &FieldValue::Check(true)),
            ("form1[0].Pay[0].Card[0]", &FieldValue::Check(false)),
            ("form1[0].Pay[0].Agree[0]", &FieldValue::Check(true)),
            ("form1[0].Pay[0].Home[0]", &t("Lima")),
            ("form1[0].Pay[0].Far[0]", &t("")),
        ]
    );
}

/// Radio buttons with no caption that all ask one question (a form converted to XFA) ask
/// the group's: their choices are their values. Buttons asking each their own name a choice.
#[test]
fn radio_buttons_asking_one_question_ask_the_group_s() {
    let button = |tip: &str, on: &str| {
        format!(
            "<field><ui><checkButton shape=\"round\"/></ui><items><text>{on}</text></items>\
             <assist><toolTip>{tip}</toolTip></assist></field>"
        )
    };
    let template = format!(
        "<template><subform name=\"form1\"><exclGroup name=\"Phone\">{}{}</exclGroup>\
         <exclGroup name=\"Size\">{}{}</exclGroup></subform></template>",
        button("Phone type", "Home"),
        button("Phone type", "Cell"),
        button("A small one", "S"),
        button("A large one", "L"),
    );
    let data = "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"><xfa:data>\
        <form1><Phone>Cell</Phone><Size>L</Size></form1></xfa:data></xfa:datasets>";
    let got = xfa_only(&[("template", &template), ("datasets", data)])
        .xfa_answers()
        .unwrap();
    let got: Vec<(&str, &str)> = (got.answers.iter())
        .map(|a| (a.question.as_str(), a.shown.as_str()))
        .collect();
    assert_eq!(got, [("Phone type", "Cell"), ("Size", "A large one")]);
}

/// Each answer's name is its own, as `form list --json` lists them by it: a dot in a field's
/// name is escaped, as Adobe's full names escape one, so it names no other.
#[test]
fn no_two_answers_have_one_name() {
    let template = "<template><subform name=\"form1\">\
        <field name=\"A[0].B\"><ui><textEdit/></ui></field>\
        <subform name=\"A\"><field name=\"B\"><ui><textEdit/></ui></field></subform>\
        </subform></template>";
    let got = xfa_only(&[("template", template)]).xfa_answers().unwrap();
    let names: Vec<&str> = got.answers.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["form1[0].A[0]\\.B[0]", "form1[0].A[0].B[0]"]);
}

#[test]
fn an_xfa_part_it_cant_read_has_no_answers() {
    for broken in [
        "<template",
        "<template><subform name=\"form1\"><bogus/>",
        "<nothing/>",
    ] {
        let p = xfa_only(&[("template", broken), ("datasets", ONLY_DATA)]);
        assert!(p.xfa_answers().is_err(), "{broken}");
    }
}

/// `n` fields of one name in a subform, the data's values for them, and the name of the last.
fn many(n: usize) -> (String, String, String) {
    let template = format!(
        "<template><subform name=\"form1\"><subform name=\"S\">{}</subform></subform></template>",
        "<field name=\"A\"><ui><textEdit/></ui></field>".repeat(n)
    );
    let data = format!(
        "<xfa:datasets xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\"><xfa:data>\
         <form1><S>{}</S></form1></xfa:data></xfa:datasets>",
        "<A/>".repeat(n)
    );
    (template, data, format!("form1[0].S[0].A[{}]", n - 1))
}

/// How long the huge forms below may take. The old code was still filling one after five
/// minutes; CI's Intel Mac once took 14.5 seconds for what took under 10 on the run before.
const AT_ONCE: Duration = Duration::from_secs(60);

/// Each field of a name takes the next value of its name in the data: found at once, not by
/// looking through those taken before it, which took hours for a form of 200,000.
#[test]
fn fields_of_one_name_by_the_hundred_thousand_are_bound_at_once() {
    let (template, values, last) = many(200_000);
    let mut p = page();
    let field =
        dictionary! { "FT" => "Tx", "T" => text(&last), "Rect" => rect(10.0, 10.0, 90.0, 12.0) };
    form(&mut p, vec![field]);
    let f = acro_form(&p);
    let mut xfa = Vec::new();
    for (name, body) in [("template", &template), ("datasets", &values)] {
        xfa.push(text(name));
        xfa.push(stream(&mut p, body).into());
    }
    (p.doc.get_dictionary_mut(f).unwrap()).set("XFA", xfa);
    let start = Instant::now();
    p.set_field(&last, t("last")).unwrap();
    assert!(start.elapsed() < AT_ONCE, "{:?}", start.elapsed());
    assert!(p.has_xfa(), "{:?}", p.xfa_removed());
    assert!(data(&p).ends_with("<A/><A>last</A></S></form1></xfa:data></xfa:datasets>"));
}

/// A form listing more answers than LimarePDF lists, or a table of more rows than it makes,
/// gives the first 10,000, saying some were left out, at once.
#[test]
fn answers_past_those_listed_are_left_out() {
    let (template, data, _) = many(200_000);
    let rows = "<template><subform name=\"form1\"><subform name=\"R\"><occur min=\"2000000000\" \
                max=\"-1\"/><field name=\"A\"><ui><textEdit/></ui></field></subform></subform>\
                </template>";
    for packets in [
        vec![("template", template.as_str()), ("datasets", data.as_str())],
        vec![("template", rows)],
    ] {
        let p = xfa_only(&packets);
        let start = Instant::now();
        let got = p.xfa_answers().unwrap();
        assert!(start.elapsed() < AT_ONCE, "{:?}", start.elapsed());
        assert!(got.cut);
        assert_eq!(got.answers.len(), 10_000);
    }
}
