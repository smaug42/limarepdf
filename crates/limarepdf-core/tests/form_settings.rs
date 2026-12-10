//! Making a text field's format, calculation and check (#232's stage 3): Acrobat's standard
//! settings read from a field's scripts, written as Acrobat writes them and read back, a
//! calculation worked out as it is set and the form's calculation order (`/CO`) kept in the
//! order its fields read each other, formulas in Acrobat's simplified field notation, what is
//! refused, and the field's own scripts kept as they are.

use crate::common;
use crate::form_fill::{acro_form, appearance, form, page, scripted, text, value};
use common::saved::{tools, Saved};
use limarepdf_core::{
    CalcKind, CalcSetting, Calculated, FieldValue, Format, KindProperties, NumberFormat, Pdf,
    Setting, Special, TextScripts, Validate,
};
use lopdf::{dictionary, Dictionary, Object, ObjectId};

fn t(s: &str) -> FieldValue {
    FieldValue::Text(s.into())
}

/// A text field to type in, at height `y`, holding `v`.
fn input(name: &str, y: f32, v: &str) -> Dictionary {
    scripted(name, y, &[], dictionary! { "V" => text(v) })
}

/// The format, calculation and check of the text field widget `id` shows.
fn scripts(p: &Pdf, id: ObjectId) -> TextScripts {
    match p.field_properties(id).unwrap().kind {
        KindProperties::Text { scripts, .. } => scripts,
        k => panic!("not a text field: {k:?}"),
    }
}

/// Changes the format, calculation and check of the text field widget `id` shows, as `f`
/// changes them.
fn set(p: &mut Pdf, id: ObjectId, f: impl FnOnce(&mut TextScripts)) -> limarepdf_core::Result<()> {
    let mut props = p.field_properties(id).unwrap();
    let KindProperties::Text { scripts, .. } = &mut props.kind else {
        panic!("not a text field");
    };
    f(scripts);
    p.set_field_properties(id, &props)
}

/// The script the field `id` runs on `trigger` (`F`, `K`, `V` or `C`), if it has one.
fn js(p: &Pdf, id: ObjectId, trigger: &str) -> Option<String> {
    let d = p.doc.get_dictionary(id).unwrap();
    let aa = p
        .doc
        .dereference(d.get(b"AA").ok()?)
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    let action = p
        .doc
        .dereference(aa.get(trigger.as_bytes()).ok()?)
        .unwrap()
        .1;
    let action = action.as_dict().unwrap();
    assert_eq!(action.get(b"S").unwrap().as_name().unwrap(), b"JavaScript");
    let s = p.doc.dereference(action.get(b"JS").unwrap()).unwrap().1;
    let bytes = s.as_str().unwrap();
    Some(match bytes.strip_prefix(&[0xFE, 0xFF]) {
        Some(utf16) => {
            let units: Vec<u16> = (utf16.chunks(2))
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        }
        None => String::from_utf8(bytes.to_vec()).unwrap(),
    })
}

/// The form's calculation order (`/CO`), as the objects it lists.
fn co(p: &Pdf) -> Vec<ObjectId> {
    let form = p.doc.get_dictionary(acro_form(p)).unwrap();
    let Ok(co) = form.get(b"CO") else {
        return Vec::new();
    };
    let co = p.doc.dereference(co).unwrap().1.as_array().unwrap();
    co.iter().map(|o| o.as_reference().unwrap()).collect()
}

fn reopened(p: &mut Pdf) -> Pdf {
    Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap()
}

/// Every object of the document, and its trailer: to see that nothing changed.
fn state(p: &Pdf) -> (std::collections::BTreeMap<ObjectId, Object>, Dictionary) {
    (p.doc.objects.clone(), p.doc.trailer.clone())
}

fn calculated(name: &str) -> Calculated {
    Calculated {
        name: name.into(),
        not_done: None,
    }
}

fn dollars(neg: u8) -> Format {
    Format::Number(NumberFormat {
        decimals: 2,
        sep: 0,
        neg,
        currency: "$ ".into(),
        before: true,
    })
}

/// `Amount-Day` in Acrobat's simplified field notation, as Acrobat writes it.
const NET: &str = "/** BVCALC Amount-Day EVCALC **/event.value=AFMakeNumber(getField(\"Amount\")\
                   .value)-AFMakeNumber(getField(\"Day\").value)";

#[test]
fn standard_settings_are_read_from_the_fields_scripts() {
    let mut p = page();
    let dollars_f = "AFNumber_Format(2, 0, 1, 0, \"\\u0024 \", true);";
    let dollars_k = "AFNumber_Keystroke(2, 0, 1, 0, \"\\u0024 \", true);";
    let sum = "AFSimple_Calculate(\"SUM\", new Array (\"Amount\", \"Day\"));";
    let none = Dictionary::new;
    let ids = form(
        &mut p,
        vec![
            scripted("Amount", 5.0, &[("F", dollars_f), ("K", dollars_k)], none()),
            scripted(
                "Rate",
                20.0,
                &[
                    ("F", "AFPercent_Format(1, 0);"),
                    ("K", "AFPercent_Keystroke(1, 0);"),
                ],
                none(),
            ),
            scripted(
                "When",
                35.0,
                &[
                    ("F", "AFDate_FormatEx(\"yyyy/mm/dd\");"),
                    ("K", "AFDate_KeystrokeEx(\"yyyy/mm/dd\");"),
                ],
                none(),
            ),
            scripted(
                "At",
                50.0,
                &[("F", "AFTime_Format(1);"), ("K", "AFTime_Keystroke(1);")],
                none(),
            ),
            scripted(
                "Phone",
                65.0,
                &[
                    ("F", "AFSpecial_Format(2);"),
                    ("K", "AFSpecial_Keystroke(2);"),
                ],
                none(),
            ),
            scripted(
                "Day",
                80.0,
                &[("V", "AFRange_Validate(true, 1, true, 31);")],
                none(),
            ),
            scripted("Total", 95.0, &[("C", sum)], none()),
            scripted("Net", 110.0, &[("C", NET)], none()),
            scripted(
                "Own",
                125.0,
                &[
                    ("F", "event.value = 'x';"),
                    ("V", "app.alert(1);"),
                    ("C", "event.value = 1 + 2;"),
                ],
                none(),
            ),
            scripted(
                "Caps",
                140.0,
                &[("K", "event.change = event.change.toUpperCase();")],
                none(),
            ),
            scripted("Plain", 155.0, &[], none()),
        ],
    );
    let format = |f| TextScripts {
        format: Setting::Standard(f),
        ..TextScripts::default()
    };
    let expected = [
        format(dollars(1)),
        format(Format::Percent {
            decimals: 1,
            sep: 0,
            before: false,
        }),
        format(Format::Date("yyyy/mm/dd".into())),
        format(Format::Date("h:MM tt".into())),
        format(Format::Special(Special::Phone)),
        TextScripts {
            check: Setting::Standard(Validate::Range {
                min: Some(1.0),
                max: Some(31.0),
            }),
            ..TextScripts::default()
        },
        TextScripts {
            calculate: Setting::Standard(CalcSetting::Of(
                CalcKind::Sum,
                vec!["Amount".into(), "Day".into()],
            )),
            ..TextScripts::default()
        },
        TextScripts {
            calculate: Setting::Standard(CalcSetting::Formula("Amount-Day".into())),
            ..TextScripts::default()
        },
        TextScripts {
            format: Setting::Own,
            calculate: Setting::Own,
            check: Setting::Own,
        },
        TextScripts {
            format: Setting::Own,
            ..TextScripts::default()
        },
        TextScripts::default(),
    ];
    for (id, expected) in ids.iter().zip(expected) {
        assert_eq!(scripts(&p, *id), expected, "{id:?}");
    }
}

#[test]
fn each_format_is_written_as_acrobat_writes_it_and_read_back() {
    let mut p = page();
    let id = form(&mut p, vec![input("Amount", 10.0, "1234.5")])[0];
    let euros = Format::Number(NumberFormat {
        decimals: 0,
        sep: 2,
        neg: 0,
        currency: " \u{20AC}".into(),
        before: false,
    });
    // Each format, what it writes for its format and keystroke, and a value as it shows it.
    let cases = [
        (
            dollars(2),
            "AFNumber_Format(2, 0, 2, 0, \"\\u0024 \", true);",
            "AFNumber_Keystroke(2, 0, 2, 0, \"\\u0024 \", true);",
            ("1234.5", "$ 1,234.50"),
        ),
        (
            euros,
            "AFNumber_Format(0, 2, 0, 0, \" \\u20AC\", false);",
            "AFNumber_Keystroke(0, 2, 0, 0, \" \\u20AC\", false);",
            ("1234.5", "1.235 \u{20AC}"),
        ),
        (
            Format::Percent {
                decimals: 1,
                sep: 0,
                before: false,
            },
            "AFPercent_Format(1, 0);",
            "AFPercent_Keystroke(1, 0);",
            ("1234.5", "123,450.0%"),
        ),
        (
            Format::Percent {
                decimals: 0,
                sep: 1,
                before: true,
            },
            "AFPercent_Format(0, 1, true);",
            "AFPercent_Keystroke(0, 1);",
            ("0.5", "%50"),
        ),
        (
            Format::Date("yyyy/mm/dd".into()),
            "AFDate_FormatEx(\"yyyy/mm/dd\");",
            "AFDate_KeystrokeEx(\"yyyy/mm/dd\");",
            ("2026/12/09", "2026/12/09"),
        ),
        (
            Format::Date("h:MM tt".into()),
            "AFTime_FormatEx(\"h:MM tt\");",
            "AFTime_KeystrokeEx(\"h:MM tt\");",
            ("13:05", "1:05 pm"),
        ),
        (
            Format::Special(Special::Zip),
            "AFSpecial_Format(0);",
            "AFSpecial_Keystroke(0);",
            ("12345", "12345"),
        ),
    ];
    for (f, format_js, keystroke_js, (plain, shown)) in cases {
        set(&mut p, id, |s| s.format = Setting::Standard(f.clone())).unwrap();
        assert_eq!(js(&p, id, "F").as_deref(), Some(format_js));
        assert_eq!(js(&p, id, "K").as_deref(), Some(keystroke_js));
        assert_eq!(scripts(&p, id).format, Setting::Standard(f.clone()));
        let field = p
            .form_fields()
            .into_iter()
            .find(|f| f.name == "Amount")
            .unwrap();
        assert_eq!(field.scripts.shown(plain).text, shown, "{f:?}");
        assert_eq!(value(&p, "Amount"), t("1234.5"), "the value stays plain");
        let back = reopened(&mut p);
        assert_eq!(scripts(&back, id).format, Setting::Standard(f));
    }
    // Drawn as it is shown.
    set(&mut p, id, |s| s.format = Setting::Standard(dollars(0))).unwrap();
    assert!(
        appearance(&p, id).contains("($ 1,234.50) Tj"),
        "{}",
        appearance(&p, id)
    );
    common::seeds::pdf(&p);
    set(&mut p, id, |s| s.format = Setting::None).unwrap();
    assert_eq!((js(&p, id, "F"), js(&p, id, "K")), (None, None));
    assert!(
        !p.doc.get_dictionary(id).unwrap().has(b"AA"),
        "nothing left in /AA"
    );
    assert!(appearance(&p, id).contains("(1234.5) Tj"));
    assert_eq!(scripts(&p, id), TextScripts::default());
}

#[test]
fn a_check_is_written_as_acrobat_writes_it_and_read_back() {
    let mut p = page();
    let id = form(&mut p, vec![input("Day", 10.0, "")])[0];
    let cases = [
        (
            (Some(1.0), Some(31.0)),
            "AFRange_Validate(true, 1, true, 31);",
        ),
        ((Some(0.5), None), "AFRange_Validate(true, 0.5, false, 0);"),
        ((None, Some(-2.0)), "AFRange_Validate(false, 0, true, -2);"),
    ];
    for ((min, max), expected) in cases {
        let range = Validate::Range { min, max };
        set(&mut p, id, |s| s.check = Setting::Standard(range.clone())).unwrap();
        assert_eq!(js(&p, id, "V").as_deref(), Some(expected));
        assert_eq!(
            scripts(&reopened(&mut p), id).check,
            Setting::Standard(range)
        );
    }
    // Checked as it is filled in.
    let refused = p.set_field("Day", t("-1")).unwrap_err().to_string();
    assert!(refused.contains("-2"), "{refused}");
    set(&mut p, id, |s| s.check = Setting::None).unwrap();
    assert_eq!(js(&p, id, "V"), None);
    p.set_field("Day", t("-1")).unwrap();
}

#[test]
fn a_calculation_set_is_worked_out_at_once_and_listed_after_what_it_reads() {
    let mut p = page();
    let ids = form(
        &mut p,
        vec![
            input("Line1", 10.0, "12.50"),
            input("Line2", 40.0, "1,5"),
            input("Subtotal", 70.0, ""),
            input("Grand", 100.0, ""),
        ],
    );
    let of = |kind, names: &[&str]| {
        let names = names.iter().map(|n| n.to_string()).collect();
        Setting::Standard(CalcSetting::Of(kind, names))
    };
    // The grand total first: it reads the subtotal, which isn't worked out yet.
    set(&mut p, ids[3], |s| {
        s.calculate = of(CalcKind::Sum, &["Subtotal"])
    })
    .unwrap();
    assert_eq!(co(&p), [ids[3]]);
    assert_eq!(value(&p, "Grand"), t("0"));
    set(&mut p, ids[2], |s| {
        s.calculate = of(CalcKind::Sum, &["Line1", "Line2"]);
    })
    .unwrap();
    let sum = "AFSimple_Calculate(\"SUM\", new Array (\"Line1\", \"Line2\"));";
    assert_eq!(js(&p, ids[2], "C").as_deref(), Some(sum));
    assert_eq!(co(&p), [ids[2], ids[3]], "listed after what it reads");
    assert_eq!(
        [value(&p, "Subtotal"), value(&p, "Grand")],
        [t("14"), t("14")]
    );
    assert_eq!(
        p.calculations(),
        [calculated("Subtotal"), calculated("Grand")]
    );
    // Each of Acrobat's other functions.
    for (kind, function, worked) in [
        (CalcKind::Product, "PRD", "18.75"),
        (CalcKind::Average, "AVG", "7"),
        (CalcKind::Smallest, "MIN", "1.5"),
        (CalcKind::Largest, "MAX", "12.5"),
    ] {
        set(&mut p, ids[2], |s| {
            s.calculate = of(kind, &["Line1", "Line2"])
        })
        .unwrap();
        let expected =
            format!("AFSimple_Calculate(\"{function}\", new Array (\"Line1\", \"Line2\"));");
        assert_eq!(js(&p, ids[2], "C"), Some(expected));
        assert_eq!(
            [value(&p, "Subtotal"), value(&p, "Grand")],
            [t(worked), t(worked)]
        );
        assert_eq!(scripts(&p, ids[2]).calculate, of(kind, &["Line1", "Line2"]));
    }
    // Filled in afterwards, it is worked out again; and so after reopening.
    p.set_field("Line1", t("3")).unwrap();
    assert_eq!(value(&p, "Grand"), t("3"));
    let mut back = reopened(&mut p);
    back.set_field("Line2", t("4")).unwrap();
    assert_eq!(value(&back, "Grand"), t("4"));
    common::seeds::pdf(&p);
}

#[test]
fn a_formula_is_written_in_acrobats_simplified_field_notation() {
    let mut p = page();
    let ids = form(
        &mut p,
        vec![
            input("A", 10.0, "10"),
            input("B", 30.0, "2"),
            input("C", 50.0, "3"),
            input("Line 1", 70.0, "4"),
            input("Kid", 90.0, "5"),
            input("R", 110.0, ""),
        ],
    );
    let mut props = p.field_properties(ids[4]).unwrap();
    props.name = "Text1.0".into();
    p.set_field_properties(ids[4], &props).unwrap();
    let r = ids[5];
    let formula = |f: &str| Setting::Standard(CalcSetting::Formula(f.into()));
    let cases = [
        (
            "A-B-C",
            "/** BVCALC A-B-C EVCALC **/event.value=AFMakeNumber(getField(\"A\").value)-\
             AFMakeNumber(getField(\"B\").value)-AFMakeNumber(getField(\"C\").value)",
            "5",
        ),
        (
            "(A + Line\\ 1) * -B / 2",
            "/** BVCALC (A + Line\\ 1) * -B / 2 EVCALC **/event.value=(AFMakeNumber(getField(\
             \"A\").value)+AFMakeNumber(getField(\"Line 1\").value))*-AFMakeNumber(getField(\
             \"B\").value)/2",
            "-14",
        ),
        (
            "Text1\\.0 - -B + 0.5",
            "/** BVCALC Text1\\.0 - -B + 0.5 EVCALC **/event.value=AFMakeNumber(getField(\
             \"Text1.0\").value)- -AFMakeNumber(getField(\"B\").value)+0.5",
            "7.5",
        ),
    ];
    for (notation, expected, worked) in cases {
        set(&mut p, r, |s| s.calculate = formula(notation)).unwrap();
        assert_eq!(js(&p, r, "C").as_deref(), Some(expected));
        assert_eq!(value(&p, "R"), t(worked), "{notation}");
        assert_eq!(scripts(&p, r).calculate, formula(notation));
        assert_eq!(scripts(&reopened(&mut p), r).calculate, formula(notation));
    }
    // Spaces around it aren't kept.
    set(&mut p, r, |s| s.calculate = formula("  A * 2 ")).unwrap();
    assert_eq!(scripts(&p, r).calculate, formula("A * 2"));
    assert_eq!(value(&p, "R"), t("20"));
    common::seeds::pdf(&p);
}

#[test]
fn what_cant_be_made_is_refused_with_nothing_changed() {
    let mut p = page();
    let ids = form(
        &mut p,
        vec![
            input("A", 10.0, "1"),
            input("X", 30.0, ""),
            input("Y", 50.0, ""),
            input("R", 70.0, ""),
        ],
    );
    let (x, y, r) = (ids[1], ids[2], ids[3]);
    let of = |kind, names: &[&str]| {
        let names = names.iter().map(|n| n.to_string()).collect();
        Setting::Standard(CalcSetting::Of(kind, names))
    };
    set(&mut p, x, |s| s.calculate = of(CalcKind::Sum, &["Y"])).unwrap();
    let formula = |f: &str| Setting::Standard(CalcSetting::Formula(f.into()));
    let range = |min, max| Setting::Standard(Validate::Range { min, max });
    let number = |decimals| {
        Setting::Standard(Format::Number(NumberFormat {
            decimals,
            sep: 0,
            neg: 0,
            currency: String::new(),
            before: true,
        }))
    };
    let cases: Vec<(ObjectId, TextScripts, &str)> = vec![
        (r, calc(formula("A + Nope")), "Nope"),
        (r, calc(formula("R + A")), "itself"),
        (r, calc(of(CalcKind::Sum, &["A", "R"])), "itself"),
        (y, calc(of(CalcKind::Sum, &["X"])), "loop"),
        (r, calc(formula("A +")), "formula"),
        (r, calc(formula("A A")), "formula"),
        (r, calc(formula("(A")), "formula"),
        (r, calc(formula("A)")), "formula"),
        (r, calc(formula("A.B")), "\\."),
        (r, calc(formula("")), "formula"),
        (r, calc(formula("2A")), "formula"),
        (r, calc(of(CalcKind::Sum, &[])), "field"),
        (r, calc(of(CalcKind::Formula, &["A"])), "sum"),
        (r, check(range(None, None)), "range"),
        (r, check(range(Some(5.0), Some(1.0))), "range"),
        (r, format(Setting::Standard(Format::Upper)), "capitals"),
        (r, format(Setting::Own), "own"),
        (r, calc(Setting::Own), "own"),
        (r, check(Setting::Own), "own"),
        (
            r,
            format(Setting::Standard(Format::Date(" ".into()))),
            "date",
        ),
        (r, format(number(101)), "decimals"),
    ];
    for (id, scripts, said) in cases {
        let before = state(&p);
        let e = set(&mut p, id, |s| *s = scripts.clone()).unwrap_err();
        let e = e.to_string();
        assert!(e.contains(said), "{scripts:?}: {e}");
        assert!(state(&p) == before, "{scripts:?} changed the document");
    }
}

fn calc(c: Setting<CalcSetting>) -> TextScripts {
    TextScripts {
        calculate: c,
        ..TextScripts::default()
    }
}

fn check(v: Setting<Validate>) -> TextScripts {
    TextScripts {
        check: v,
        ..TextScripts::default()
    }
}

fn format(f: Setting<Format>) -> TextScripts {
    TextScripts {
        format: f,
        ..TextScripts::default()
    }
}

#[test]
fn a_calculation_taken_away_leaves_the_calculation_order() {
    let mut p = page();
    let ids = form(
        &mut p,
        vec![
            input("Line1", 10.0, "12.50"),
            input("Line2", 40.0, "1,5"),
            input("Total", 70.0, ""),
        ],
    );
    let names = vec!["Line1".into(), "Line2".into()];
    let sum = Setting::Standard(CalcSetting::Of(CalcKind::Sum, names));
    set(&mut p, ids[2], |s| s.calculate = sum).unwrap();
    assert_eq!(value(&p, "Total"), t("14"));
    set(&mut p, ids[2], |s| s.calculate = Setting::None).unwrap();
    assert_eq!(js(&p, ids[2], "C"), None);
    assert_eq!(co(&p), []);
    assert_eq!(p.calculations(), []);
    // What it held stays, and is no longer worked out.
    assert_eq!(value(&p, "Total"), t("14"));
    p.set_field("Line1", t("1")).unwrap();
    assert_eq!(value(&p, "Total"), t("14"));
}

#[test]
fn the_fields_own_scripts_are_kept_as_they_are() {
    let mut p = page();
    let own = [
        ("F", "event.value = 'x';"),
        ("K", "if (event.willCommit) app.alert(1);"),
        ("V", "app.alert(2);"),
        ("C", "event.value = 1 + 2;"),
    ];
    let ids = form(
        &mut p,
        vec![
            input("A", 10.0, "1"),
            scripted("Own", 40.0, &own, Dictionary::new()),
        ],
    );
    let id = ids[1];
    let form_dict = acro_form(&p);
    p.doc
        .get_dictionary_mut(form_dict)
        .unwrap()
        .set("CO", vec![Object::Reference(id)]);
    let aa = |p: &Pdf| {
        p.doc
            .get_dictionary(id)
            .unwrap()
            .get(b"AA")
            .unwrap()
            .clone()
    };
    let was = aa(&p);
    let mut props = p.field_properties(id).unwrap();
    props.description = "Kept".into();
    p.set_field_properties(id, &props).unwrap();
    assert_eq!(aa(&p), was, "another property changed: the scripts stay");
    // A format of Acrobat's in place of its own: the format and keystroke scripts go, the
    // others stay.
    set(&mut p, id, |s| s.format = Setting::Standard(dollars(0))).unwrap();
    assert_eq!(js(&p, id, "V").as_deref(), Some(own[2].1));
    assert_eq!(js(&p, id, "C").as_deref(), Some(own[3].1));
    let f = js(&p, id, "F").unwrap();
    assert!(f.starts_with("AFNumber_Format("), "{f}");
    assert_eq!(co(&p), [id], "its calculation still listed");
    // Its own calculation taken away.
    set(&mut p, id, |s| s.calculate = Setting::None).unwrap();
    assert_eq!((js(&p, id, "C"), co(&p)), (None, vec![]));
}

#[test]
#[ignore = "needs Poppler and qpdf"]
fn cross_check_made_settings_with_poppler_and_qpdf() {
    let mut p = page();
    let ids = form(
        &mut p,
        vec![
            input("Line1", 10.0, "1200"),
            input("Line2", 40.0, "34.5"),
            input("Total", 70.0, ""),
        ],
    );
    let names = vec!["Line1".into(), "Line2".into()];
    set(&mut p, ids[2], |s| {
        s.format = Setting::Standard(dollars(0));
        s.calculate = Setting::Standard(CalcSetting::Of(CalcKind::Sum, names));
    })
    .unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let js = tools::pdfinfo_js(&bytes);
    for script in [
        "AFNumber_Format(2, 0, 0, 0, \"\\u0024 \", true);",
        "AFNumber_Keystroke(2, 0, 0, 0, \"\\u0024 \", true);",
        "AFSimple_Calculate(\"SUM\", new Array (\"Line1\", \"Line2\"));",
    ] {
        assert!(js.contains(script), "Poppler doesn't find {script}: {js}");
    }
    let shown = tools::pdftotext(&bytes);
    assert!(shown.contains("$ 1,234.50"), "{shown}");
    let fields = tools::qpdf_fields(&bytes);
    let value = |name: &str| fields.iter().find(|f| f.0 == name).unwrap().2.clone();
    assert_eq!(value("Total"), "1234.5");
}
