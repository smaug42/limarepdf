//! Copying and pasting form fields (#402): each copy a field of its own, named with the next
//! free number, at the place asked, starting at its default value, unlocked and unsigned,
//! keeping its scripts and other apps' drawings; a whole radio group copied as a new group,
//! one button joining its own; pasted after a cut and a save, into another document, onto a
//! turned page; the form's fonts reused where they are the same; refused in an XFA-only form.

use crate::common;

use common::saved::{tools, Saved};
use limarepdf_core::{Field, FieldKind, FieldProperties, FieldValue, NewField, Pdf};
use lopdf::{dictionary, Dictionary, Object, Stream};

type Id = (u32, u16);

fn page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    p
}

fn reopened(p: &mut Pdf) -> Pdf {
    Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap()
}

fn add(p: &mut Pdf, kind: NewField, rect: [f32; 4]) -> Id {
    p.add_form_field(0, kind, rect, None).unwrap()
}

fn field(p: &Pdf, name: &str) -> Field {
    let all = p.form_fields();
    let names: Vec<String> = all.iter().map(|f| f.name.clone()).collect();
    (all.into_iter().find(|f| f.name == name)).unwrap_or_else(|| panic!("no {name} in {names:?}"))
}

fn names(p: &Pdf) -> Vec<String> {
    p.form_fields().into_iter().map(|f| f.name).collect()
}

fn dict(p: &Pdf, id: Id) -> &Dictionary {
    p.doc.get_dictionary(id).unwrap()
}

fn rename(p: &mut Pdf, id: Id, name: &str) {
    let mut props = p.field_properties(id).unwrap();
    props.name = name.into();
    p.set_field_properties(id, &props).unwrap();
}

fn change(p: &mut Pdf, id: Id, f: impl FnOnce(&mut FieldProperties)) {
    let mut props = p.field_properties(id).unwrap();
    f(&mut props);
    p.set_field_properties(id, &props).unwrap();
}

/// Copies the fields of `ids` and pastes them on page `page`, moved by `by`.
fn copy_paste(p: &mut Pdf, ids: &[Id], page: usize, by: (f32, f32)) -> Vec<Id> {
    let copied = p.copy_form_fields(ids).unwrap();
    p.paste_form_fields(page, &copied, by).unwrap()
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

/// The content of widget `id`'s normal appearance (the state `state`'s for a button).
fn drawn(p: &Pdf, id: Id, state: Option<&str>) -> Vec<u8> {
    let ap = dict(p, id).get(b"AP").unwrap();
    let ap = p.doc.dereference(ap).unwrap().1.as_dict().unwrap();
    let mut n = ap.get(b"N").unwrap();
    if let Some(s) = state {
        let states = p.doc.dereference(n).unwrap().1.as_dict().unwrap();
        n = states.get(s.as_bytes()).unwrap();
    }
    let s = p.doc.dereference(n).unwrap().1.as_stream().unwrap();
    s.decompressed_content()
        .unwrap_or_else(|_| s.content.clone())
}

fn contains(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// The fonts the document holds.
fn fonts(p: &Pdf) -> usize {
    let font = |o: &Object| {
        o.as_dict()
            .is_ok_and(|d| d.get(b"Type").and_then(Object::as_name).ok() == Some(b"Font"))
    };
    p.doc.objects.values().filter(|o| font(o)).count()
}

/// A copy takes the number after its name's own, the first no field has: Text1's is Text3
/// with Text2 taken, then Text4; "Phone 1"'s "Phone 2"; "address.city"'s "address.city2",
/// below "address"; a name ending in no number has 2 put after it. The copies go where
/// asked, the boxes moved by the offset, each a field of its own, filled in apart.
#[test]
fn a_copy_is_named_with_the_next_free_number() {
    let mut p = page();
    let t1 = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let t2 = add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    let copied = p.copy_form_fields(&[t1]).unwrap();
    assert_eq!(copied.names(), ["Text1"]);
    let new = p.paste_form_fields(0, &copied, (10.0, 10.0)).unwrap();
    assert_eq!(names(&p), ["Text1", "Text2", "Text3"]);
    let t3 = field(&p, "Text3");
    assert_eq!(t3.widgets[0].id, new[0]);
    assert!(close(t3.widgets[0].bbox, [20.0, 20.0, 120.0, 40.0]));
    // Pasted again, from the same copy: the next.
    p.paste_form_fields(0, &copied, (20.0, 20.0)).unwrap();
    assert_eq!(names(&p).last().unwrap(), "Text4");
    // Two at once: each its own.
    let both = copy_paste(&mut p, &[t1, t2], 0, (0.0, 100.0));
    assert_eq!(both.len(), 2);
    assert_eq!(names(&p)[4..], ["Text5", "Text6"]);

    // Filled in apart.
    let text = |s: &str| FieldValue::Text(s.into());
    p.set_field("Text3", text("Three")).unwrap();
    assert_eq!(field(&p, "Text1").value, text(""));
    assert_eq!(field(&p, "Text3").value, text("Three"));

    let mut p = page();
    let a = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let b = add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    let c = add(&mut p, NewField::Text, [10.0, 70.0, 110.0, 90.0]);
    rename(&mut p, a, "Phone 1");
    rename(&mut p, b, "address.city");
    rename(&mut p, c, "Email");
    copy_paste(&mut p, &[a, b, c], 0, (120.0, 0.0));
    let got = names(&p);
    for name in ["Phone 2", "address.city2", "Email2"] {
        assert!(got.iter().any(|n| n == name), "no {name} in {got:?}");
    }
    let below = |p: &Pdf, n: &str| {
        let w = field(p, n).widgets[0].id;
        let d = dict(p, w);
        let parent = d.get(b"Parent").and_then(Object::as_reference).ok();
        let parent = parent.map(|id| dict(p, id).get(b"T").unwrap().clone());
        (parent, d.get(b"T").unwrap().clone())
    };
    let (parent, own) = below(&p, "address.city2");
    assert_eq!(parent, Some(Object::string_literal("address")));
    assert_eq!(own, Object::string_literal("city2"));
}

/// A radio group copied whole is a new group with its buttons' choices, none on; one button
/// copied joins its own group with the first free choice, the group's value kept.
#[test]
fn a_whole_radio_group_makes_a_new_group_and_one_button_joins_its_own() {
    let mut p = page();
    let r1 = add(&mut p, NewField::Radio, [10.0, 10.0, 24.0, 24.0]);
    let at = [30.0, 10.0, 44.0, 24.0];
    let r2 = (p.add_form_field(0, NewField::Radio, at, Some("Group1"))).unwrap();
    let chosen = |s: &str| FieldValue::Choice(vec![s.into()]);
    p.set_field("Group1", chosen("Choice2")).unwrap();

    let new = copy_paste(&mut p, &[r1, r2], 0, (0.0, 30.0));
    assert_eq!(names(&p), ["Group1", "Group2"]);
    let g2 = field(&p, "Group2");
    assert_eq!(g2.kind, FieldKind::Radio);
    let ids: Vec<Id> = g2.widgets.iter().map(|w| w.id).collect();
    assert_eq!(ids, new);
    let exports: Vec<_> = g2.widgets.iter().map(|w| w.export.clone()).collect();
    assert_eq!(exports, [Some("Choice1".into()), Some("Choice2".into())]);
    assert_eq!(g2.value, FieldValue::Choice(Vec::new()));
    assert_eq!(field(&p, "Group1").value, chosen("Choice2"));
    // Chosen apart.
    p.set_field("Group2", chosen("Choice1")).unwrap();
    assert_eq!(field(&p, "Group1").value, chosen("Choice2"));

    let new = copy_paste(&mut p, &[r1], 0, (0.0, 60.0));
    let g1 = field(&p, "Group1");
    assert_eq!(names(&p), ["Group1", "Group2"]);
    let w = g1
        .widgets
        .iter()
        .find(|w| w.id == new[0])
        .expect("not in Group1");
    assert_eq!(w.export.as_deref(), Some("Choice3"));
    assert_eq!(g1.value, chosen("Choice2"), "the group's value changed");
    assert_eq!(dict(&p, new[0]).get(b"AS").unwrap(), &Object::from("Off"));
    p.set_field("Group1", chosen("Choice3")).unwrap();
    assert_eq!(field(&p, "Group1").value, chosen("Choice3"));
}

/// A copy keeps its scripts and its look, an empty value's drawing as another app made it,
/// and starts at its default, drawn with it; it isn't locked, and a signature field's copy
/// isn't signed. The fields copied stay as they were.
#[test]
fn a_copy_keeps_its_scripts_and_look_and_starts_at_its_default() {
    let mut p = page();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    change(&mut p, t, |f| {
        f.default = FieldValue::Text("Default".into());
        f.look.size = 14.0;
    });
    p.set_field("Text1", FieldValue::Text("Typed".into()))
        .unwrap();
    change(&mut p, t, |f| f.locked = true);
    let script = dictionary! {
        "K" => dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("AFNumber_Keystroke(2)") },
    };
    p.doc
        .get_dictionary_mut(t)
        .unwrap()
        .set("AA", script.clone());
    let was = p.field_properties(t).unwrap();

    let new = copy_paste(&mut p, &[t], 0, (0.0, 40.0));
    let copy = field(&p, "Text2");
    assert_eq!(copy.value, FieldValue::Text("Default".into()));
    assert!(contains(&drawn(&p, new[0], None), "(Default)"), "not drawn");
    let aa = dict(&p, new[0]).get(b"AA").unwrap();
    let aa = p.doc.dereference(aa).unwrap().1.as_dict().unwrap();
    assert_eq!(aa, &script);
    let props = p.field_properties(new[0]).unwrap();
    assert!(!props.locked, "still locked");
    assert_eq!(props.look, was.look);
    assert_eq!(props.default, was.default);
    assert_eq!(p.field_properties(t).unwrap(), was, "the original changed");
    assert_eq!(field(&p, "Text1").value, FieldValue::Text("Typed".into()));

    // A checkbox drawn by another app, ticked: the copy is off, its drawings kept.
    let c = add(&mut p, NewField::Checkbox, [150.0, 10.0, 164.0, 24.0]);
    let mine = b"0 0 1 rg 0 0 14 14 re f".to_vec();
    let on = p.doc.add_object(Stream::new(
        dictionary! { "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 14.into(), 14.into()] },
        mine.clone(),
    ));
    let ap = dict(&p, c).get(b"AP").unwrap().clone();
    let ap = p.doc.dereference(&ap).unwrap().1.as_dict().unwrap().clone();
    let mut normal = (p.doc.dereference(ap.get(b"N").unwrap()).unwrap().1)
        .as_dict()
        .unwrap()
        .clone();
    normal.set("Yes", on);
    let mut ap = ap;
    ap.set("N", normal);
    p.doc.get_dictionary_mut(c).unwrap().set("AP", ap);
    p.set_field("Checkbox1", FieldValue::Check(true)).unwrap();
    assert_eq!(drawn(&p, c, Some("Yes")), mine, "the stand-in isn't drawn");
    let new = copy_paste(&mut p, &[c], 0, (0.0, 40.0));
    assert_eq!(field(&p, "Checkbox2").value, FieldValue::Check(false));
    assert_eq!(dict(&p, new[0]).get(b"AS").unwrap(), &Object::from("Off"));
    assert_eq!(drawn(&p, new[0], Some("Yes")), mine, "redrawn");
    assert_eq!(field(&p, "Checkbox1").value, FieldValue::Check(true));

    // A signed signature field: the copy has no signature.
    let s = add(&mut p, NewField::Signature, [10.0, 100.0, 110.0, 150.0]);
    let sig = p
        .doc
        .add_object(dictionary! { "Type" => "Sig", "Contents" => Object::string_literal("x") });
    p.doc.get_dictionary_mut(s).unwrap().set("V", sig);
    let new = copy_paste(&mut p, &[s], 0, (150.0, 0.0));
    assert!(!dict(&p, new[0]).has(b"V"), "signed");
    assert_eq!(field(&p, "Signature2").kind, FieldKind::Signature);
    assert!(p.field_changeable(new[0]).is_ok());
    assert!(dict(&p, s).has(b"V"), "the original lost its signature");
    let sigs = (p.doc.objects.values())
        .filter(|o| {
            o.as_dict()
                .is_ok_and(|d| d.get(b"Type").and_then(Object::as_name).ok() == Some(b"Sig"))
        })
        .count();
    assert_eq!(sigs, 1, "the signature was copied");
}

/// A field copied, cut and the document saved and opened again is pasted with its own name
/// back and everything it had; a field pasted into another document brings what it is made
/// of, its font under another name where the other's form names another font so; pasted in
/// the same document, the form's fonts serve the copies too.
#[test]
fn a_copy_is_pasted_after_a_cut_and_a_save_and_into_another_document() {
    let mut p = page();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    change(&mut p, t, |f| {
        f.description = "Your name".into();
        f.look.size = 12.0;
        f.required = true;
    });
    let was = p.field_properties(t).unwrap();
    let copied = p.copy_form_fields(&[t]).unwrap();
    p.delete_form_field(t).unwrap();
    assert!(names(&p).is_empty());
    let mut back = reopened(&mut p);
    let new = back.paste_form_fields(0, &copied, (0.0, 0.0)).unwrap();
    assert_eq!(names(&back), ["Text1"]);
    assert_eq!(back.field_properties(new[0]).unwrap(), was);
    assert!(close(
        field(&back, "Text1").widgets[0].bbox,
        [10.0, 10.0, 110.0, 30.0]
    ));
    back.set_field("Text1", FieldValue::Text("Ada".into()))
        .unwrap();
    let saved = Saved::of(&mut back);
    saved.assert_kept(&["Ada"]);

    // Into another document, whose form holds Courier under Helvetica's usual name.
    let mut other = page();
    let mine = add(&mut other, NewField::Text, [10.0, 100.0, 110.0, 120.0]);
    let courier = other.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier",
    });
    let form = other
        .doc
        .catalog()
        .unwrap()
        .get(b"AcroForm")
        .unwrap()
        .clone();
    let form = other.doc.dereference(&form).unwrap().0.unwrap();
    let dr = dictionary! { "Font" => dictionary! { "Helv" => courier } };
    other.doc.get_dictionary_mut(form).unwrap().set("DR", dr);
    let new = other.paste_form_fields(0, &copied, (0.0, 0.0)).unwrap();
    assert_eq!(names(&other), ["Text1", "Text2"]);
    let props = other.field_properties(new[0]).unwrap();
    assert_eq!(props.look, was.look, "not in Helvetica");
    assert_eq!(props.description, "Your name");
    let theirs = other.field_properties(mine).unwrap();
    assert_eq!(theirs.look.font, limarepdf_core::FieldFont::Courier);
    other
        .set_field("Text2", FieldValue::Text("Grace".into()))
        .unwrap();
    Saved::of(&mut other).assert_kept(&["Grace"]);

    // In the same document: no font added.
    let mut p = page();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let before = fonts(&p);
    copy_paste(&mut p, &[t], 0, (0.0, 40.0));
    assert_eq!(fonts(&p), before);
}

/// Pasted on a turned page, a copy stays upright where it shows, at the same place; in an
/// XFA-only form nothing is pasted, and nothing changes.
#[test]
fn a_copy_stays_upright_on_a_turned_page_and_an_xfa_form_is_refused() {
    let mut p = page();
    p.insert_blank(1, 300.0, 200.0).unwrap();
    p.rotate_pages(&[1], 90).unwrap();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let new = copy_paste(&mut p, &[t], 1, (0.0, 0.0));
    let w = &field(&p, "Text2").widgets[0];
    assert_eq!((w.id, w.page), (new[0], 1));
    assert!(close(w.bbox, [10.0, 10.0, 110.0, 30.0]), "{:?}", w.bbox);
    let mk = dict(&p, new[0]).get(b"MK").unwrap();
    let mk = p.doc.dereference(mk).unwrap().1.as_dict().unwrap();
    assert_eq!(mk.get(b"R").unwrap().as_i64().unwrap(), 90);

    let copied = p.copy_form_fields(&[t]).unwrap();
    let mut x = page();
    let xdp = Object::string_literal("<xdp/>");
    let xfa = dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => xdp };
    x.doc.catalog_mut().unwrap().set("AcroForm", xfa);
    assert!(x.xfa_only());
    let before = x.doc.objects.clone();
    assert!(x.paste_form_fields(0, &copied, (0.0, 0.0)).is_err());
    assert!(before == x.doc.objects, "changed");
}

/// Fields pasted are read by qpdf as LimarePDF reads them: a text field, a checkbox and a
/// radio group copied, filled in.
#[test]
#[ignore = "runs qpdf"]
fn cross_check_pasted_fields_with_qpdf() {
    let mut p = page();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let c = add(&mut p, NewField::Checkbox, [10.0, 40.0, 24.0, 54.0]);
    let r = add(&mut p, NewField::Radio, [150.0, 10.0, 164.0, 24.0]);
    copy_paste(&mut p, &[t, c, r], 0, (0.0, 100.0));
    p.set_field("Text1", FieldValue::Text("One".into()))
        .unwrap();
    p.set_field("Text2", FieldValue::Text("Copy".into()))
        .unwrap();
    p.set_field("Checkbox2", FieldValue::Check(true)).unwrap();
    let choice = FieldValue::Choice(vec!["Choice1".into()]);
    p.set_field("Group2", choice).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let out = tools::run("qpdf", &["--json=2", "--json-key=acroform", "{}"], &bytes);
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    let fields = json["acroform"]["fields"].as_array().unwrap();
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.strip_prefix("u:").unwrap_or(s).to_string(),
        v => v.to_string(),
    };
    let mut got: Vec<(String, String)> = (fields.iter())
        .map(|f| (text(&f["fullname"]), text(&f["value"])))
        .collect();
    got.sort();
    let want = [
        ("Checkbox1", "/Off"),
        ("Checkbox2", "/Yes"),
        ("Group1", "/Off"),
        ("Group2", "/Choice1"),
        ("Text1", "One"),
        ("Text2", "Copy"),
    ];
    let want: Vec<(String, String)> = want.iter().map(|&(n, v)| (n.into(), v.into())).collect();
    assert_eq!(got, want);
}
