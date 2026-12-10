//! Working out a form's calculated fields (#232): totals and formulas after every change, in
//! the order what they read settles them, fields in a loop, scripts LimarePDF doesn't read,
//! values given to calculated fields, data imported, resets, and signatures' locks.

use crate::common;
use crate::form_fill::{acro_form, appearance, form, page, rect, scripted, text, value};
use common::saved::{tools, Saved};
use limarepdf_core::{
    ButtonAction, Calculated, DataValue, FieldValue, FormData, NotDone, Pdf, ResetFields,
};
use lopdf::{dictionary, Dictionary, Object, ObjectId};

/// A text field to type in, at height `y`, holding `v`.
fn input(name: &str, y: f32, v: &str) -> Dictionary {
    scripted(name, y, &[], dictionary! { "V" => text(v) })
}

/// A read-only text field that `js` works out, holding `v`.
fn worked(name: &str, y: f32, js: &str, v: &str) -> Dictionary {
    let read_only = dictionary! { "V" => text(v), "Ff" => 1 };
    scripted(name, y, &[("C", js)], read_only)
}

/// A text field to type in that `js` works out, holding `v`.
fn typed_worked(name: &str, y: f32, js: &str, v: &str) -> Dictionary {
    scripted(name, y, &[("C", js)], dictionary! { "V" => text(v) })
}

/// Lists the fields `ids` holds at `order`'s places as the form's calculation order (`/CO`).
fn calculation_order(p: &mut Pdf, ids: &[ObjectId], order: &[usize]) {
    let co: Vec<Object> = order.iter().map(|&i| ids[i].into()).collect();
    let form = acro_form(p);
    p.doc.get_dictionary_mut(form).unwrap().set("CO", co);
}

fn t(s: &str) -> FieldValue {
    FieldValue::Text(s.into())
}

fn calculated(name: &str, not_done: Option<NotDone>) -> Calculated {
    Calculated {
        name: name.into(),
        not_done,
    }
}

/// `x + y`, of fields `x` and `y`, as Acrobat's simplified field notation writes it.
fn plus(x: &str, y: &str) -> String {
    format!(
        "/** BVCALC {x}+{y} EVCALC **/event.value=AFMakeNumber(getField(\"{x}\").value)+\
         AFMakeNumber(getField(\"{y}\").value)"
    )
}

const SUM: &str = "AFSimple_Calculate(\"SUM\", new Array(\"Line1\", \"Line2\"));";

/// Two lines and their total, read-only, holding `total`.
fn total_form(p: &mut Pdf, total: &str) -> Vec<ObjectId> {
    let ids = form(
        p,
        vec![
            input("Line1", 10.0, ""),
            input("Line2", 40.0, ""),
            worked("Total", 70.0, SUM, total),
        ],
    );
    calculation_order(p, &ids, &[2]);
    ids
}

#[test]
fn a_total_follows_the_values_it_adds_up() {
    let mut p = page();
    let ids = total_form(&mut p, "");
    p.set_field("Line1", t("12.50")).unwrap();
    assert_eq!(value(&p, "Total"), t("12.5"));
    p.set_field("Line2", t("1,5")).unwrap();
    assert_eq!(value(&p, "Total"), t("14"));
    assert!(appearance(&p, ids[2]).contains("(14) Tj"));
    assert_eq!(p.calculations(), [calculated("Total", None)]);
    let back = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert_eq!(value(&back, "Total"), t("14"));
}

#[test]
fn a_chain_is_worked_out_in_the_order_its_fields_read_each_other() {
    let mut p = page();
    let subtotal = "AFSimple_Calculate(\"SUM\", new Array(\"Line1\"));";
    let tax = "event.value = Math.round(this.getField(\"Subtotal\").value * 8) / 100;";
    let ids = form(
        &mut p,
        vec![
            input("Line1", 10.0, ""),
            worked("Subtotal", 40.0, subtotal, ""),
            worked("Tax", 70.0, tax, ""),
            worked("Grand", 100.0, &plus("Subtotal", "Tax"), ""),
        ],
    );
    // Listed last first: each is still worked out after what it reads.
    calculation_order(&mut p, &ids, &[3, 2, 1]);
    p.set_field("Line1", t("100")).unwrap();
    assert_eq!(
        [value(&p, "Subtotal"), value(&p, "Tax"), value(&p, "Grand")],
        [t("100"), t("8"), t("108")]
    );
    let order = ["Subtotal", "Tax", "Grand"].map(|n| calculated(n, None));
    assert_eq!(p.calculations(), order);
    common::seeds::pdf(&p);
}

#[test]
fn fields_in_a_loop_arent_worked_out() {
    // A and B work each other out; C is worked out from A.
    let a = plus("B", "X");
    let b = "event.value = AFMakeNumber(getField(\"A\").value) + 1;";
    let mut p = page();
    let ids = form(
        &mut p,
        vec![
            input("X", 10.0, ""),
            worked("A", 40.0, &a, "5"),
            worked("B", 70.0, b, "6"),
            worked("C", 100.0, b, "6"),
        ],
    );
    calculation_order(&mut p, &ids, &[1, 2, 3]);
    let report = p.fill_fields(&[("X".into(), t("1"))], false).unwrap();
    // Read-only, they're emptied, and so is C, rather than show results that are out of date.
    let abc = |p: &Pdf| ["A", "B", "C"].map(|n| value(p, n));
    assert_eq!(abc(&p), [t(""), t(""), t("")]);
    let not_done = [
        ("A".to_string(), NotDone::Loop),
        ("B".into(), NotDone::Loop),
        ("C".into(), NotDone::Reads("A".into())),
    ];
    assert_eq!(report.not_worked_out, not_done);
    common::seeds::pdf(&p);

    // Fields typed in keep what was typed, and C is worked out from A's.
    let mut p = page();
    let ids = form(
        &mut p,
        vec![
            input("X", 10.0, ""),
            typed_worked("A", 40.0, &a, "2"),
            typed_worked("B", 70.0, b, "3"),
            worked("C", 100.0, b, ""),
        ],
    );
    calculation_order(&mut p, &ids, &[1, 2, 3]);
    p.set_field("X", t("1")).unwrap();
    assert_eq!(abc(&p), [t("2"), t("3"), t("3")]);
    let loops = [
        calculated("A", Some(NotDone::Loop)),
        calculated("B", Some(NotDone::Loop)),
        calculated("C", None),
    ];
    assert_eq!(p.calculations(), loops);
}

#[test]
fn a_script_not_read_empties_its_read_only_field_and_those_worked_out_from_it() {
    let unread = "event.value = util.printf(\"%d\", 42);";
    let next = "event.value = AFMakeNumber(getField(\"Age\").value) + 1;";
    let mut p = page();
    let ids = form(
        &mut p,
        vec![
            input("Name", 10.0, ""),
            worked("Age", 40.0, unread, "42"),
            worked("Next", 70.0, next, "43"),
            typed_worked("Note", 100.0, unread, "mine"),
        ],
    );
    calculation_order(&mut p, &ids, &[1, 2, 3]);
    // Before any change, the values are as the file holds them.
    assert_eq!(value(&p, "Age"), t("42"));
    let report = p.fill_fields(&[("Name".into(), t("Ada"))], false).unwrap();
    let values = ["Age", "Next", "Note"].map(|n| value(&p, n));
    assert_eq!(values, [t(""), t(""), t("mine")]);
    let not_done = [
        ("Age".to_string(), NotDone::Script),
        ("Next".into(), NotDone::Reads("Age".into())),
        ("Note".into(), NotDone::Script),
    ];
    assert_eq!(report.not_worked_out, not_done);
    assert!(appearance(&p, ids[1]).contains("/Tx BMC"));
    assert!(!appearance(&p, ids[1]).contains("(42)"));
    common::seeds::pdf(&p);
}

#[test]
fn a_field_with_a_calculation_the_form_doesnt_list_isnt_worked_out() {
    let mut p = page();
    let ids = total_form(&mut p, "7");
    calculation_order(&mut p, &ids, &[]);
    p.set_field("Line1", t("1")).unwrap();
    assert_eq!(value(&p, "Total"), t("7"));
    assert_eq!(p.calculations(), []);
}

#[test]
fn a_value_given_to_a_read_only_result_is_worked_out_instead() {
    let mut p = page();
    total_form(&mut p, "");
    let given = [("Line1".to_string(), t("2")), ("Total".into(), t("999"))];
    let report = p.fill_fields(&given, false).unwrap();
    assert_eq!(value(&p, "Total"), t("2"));
    assert_eq!(report.replaced, [("Total".to_string(), "2".to_string())]);
    assert_eq!((report.filled, report.kept), (1, 0));
    // Given what it works out to, written as the field's text or not, it is kept.
    let given = [("Line1".to_string(), t("3")), ("Total".into(), t("3.0"))];
    let report = p.fill_fields(&given, false).unwrap();
    assert_eq!((report.filled, report.kept), (1, 1));
    assert!(report.replaced.is_empty());
    // On its own, as typing it, a read-only field is still refused.
    let typed = p.set_field("Total", t("5")).unwrap_err();
    assert!(format!("{typed:#}").contains("read-only"), "{typed:#}");
}

#[test]
fn what_is_typed_in_a_field_that_rounds_it_is_rounded() {
    let round = "var v = event.value;\nevent.value = Math.round(v * 100) / 100;";
    let mut p = page();
    let ids = form(&mut p, vec![typed_worked("Rate", 10.0, round, "")]);
    calculation_order(&mut p, &ids, &[0]);
    p.set_field("Rate", t("12.345")).unwrap();
    assert_eq!(value(&p, "Rate"), t("12.35"));
    assert!(appearance(&p, ids[0]).contains("(12.35) Tj"));
    let rate = [("Rate".to_string(), t("0.125"))];
    let report = p.fill_fields(&rate, false).unwrap();
    assert_eq!(report.replaced, [("Rate".to_string(), "0.13".to_string())]);
}

#[test]
fn data_imported_is_worked_out() {
    let mut p = page();
    total_form(&mut p, "");
    let text = |s: &str| DataValue::Text(s.into());
    let data = FormData {
        values: vec![
            ("Line1".into(), text("4")),
            ("Line2".into(), text("0.5")),
            ("Total".into(), text("4.5")),
        ],
        ..FormData::default()
    };
    let report = p.import_form_data(&data, false).unwrap();
    assert_eq!(value(&p, "Total"), t("4.5"));
    assert_eq!((report.filled, report.kept), (2, 1));
}

#[test]
fn resets_work_the_totals_out_again() {
    let mut p = page();
    let defaults_to_1 = dictionary! { "V" => text("5"), "DV" => text("1") };
    let ids = form(
        &mut p,
        vec![
            scripted("Line1", 10.0, &[], defaults_to_1),
            input("Line2", 40.0, ""),
            worked("Total", 70.0, SUM, "5"),
        ],
    );
    calculation_order(&mut p, &ids, &[2]);
    p.reset_form().unwrap();
    assert_eq!([value(&p, "Line1"), value(&p, "Total")], [t("1"), t("1")]);
    p.set_field("Line2", t("3")).unwrap();
    assert_eq!(value(&p, "Total"), t("4"));
    // A button's reset of one field.
    let reset = ButtonAction::Reset(ResetFields::Only(vec!["Line2".into()]));
    assert!(p.button_changes(&[reset]).unwrap());
    assert_eq!([value(&p, "Line2"), value(&p, "Total")], [t(""), t("1")]);
}

/// A signed signature field whose signature locks the fields `locked` names.
fn signed(p: &mut Pdf, locked: &str) -> Dictionary {
    let params = dictionary! {
        "Type" => "TransformParams", "Action" => "Include", "Fields" => vec![text(locked)],
        "V" => "1.2",
    };
    let reference = dictionary! {
        "Type" => "SigRef", "TransformMethod" => "FieldMDP", "TransformParams" => params,
    };
    let v = dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite", "Reference" => vec![reference.into()],
    };
    let v = p.doc.add_object(v);
    dictionary! { "FT" => "Sig", "T" => text("Approval"), "Rect" => rect(10.0, 130.0, 180.0, 20.0), "V" => v }
}

#[test]
fn a_change_to_a_field_a_signature_locks_is_refused() {
    let mut p = page();
    let sig = signed(&mut p, "Total");
    let ids = form(
        &mut p,
        vec![
            input("Line1", 10.0, ""),
            input("Line2", 40.0, ""),
            worked("Total", 70.0, SUM, "0.00"),
            input("Other", 100.0, ""),
            sig,
        ],
    );
    calculation_order(&mut p, &ids, &[2]);
    common::seeds::pdf(&p);
    let e = p.set_field("Line1", t("1")).unwrap_err();
    let said = format!("{e:#}");
    let named = said.contains("\"Total\"") && said.contains("\"Approval\"");
    assert!(named, "{said}");
    assert_eq!([value(&p, "Line1"), value(&p, "Total")], [t(""), t("0.00")]);
    // A change that leaves it the same number, written as the signer saw it, is made.
    p.set_field("Other", t("x")).unwrap();
    let both = [value(&p, "Other"), value(&p, "Total")];
    assert_eq!(both, [t("x"), t("0.00")]);
}

#[test]
#[ignore = "needs Poppler and qpdf"]
fn cross_check_worked_out_values_with_poppler_and_qpdf() {
    let mut p = page();
    total_form(&mut p, "");
    p.set_field("Line1", t("12.50")).unwrap();
    p.set_field("Line2", t("1,5")).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let shown = tools::pdftotext(&bytes);
    assert!(shown.contains("14"), "{shown}");
    let fields = tools::qpdf_fields(&bytes);
    let value = |name: &str| fields.iter().find(|f| f.0 == name).unwrap().2.clone();
    assert_eq!(value("Total"), "14");
}
