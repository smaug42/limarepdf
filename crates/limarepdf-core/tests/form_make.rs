//! Making and changing form fields (#231): each kind made, moved, resized and deleted, its
//! properties set and read back, its tab order read and set, and what is refused; each saved
//! and read again, filled in after reopening, and through flattening, redaction, removing
//! hidden information and removing pages.

use crate::common;

use common::saved::{tools, Saved};
use limarepdf_core::{
    verify_signatures, Align, BorderStyle, ButtonMark, Field, FieldFont, FieldKind, FieldLock,
    FieldLook, FieldProperties, FieldValue, Hidden, KindProperties, LockAction, NewField, Pdf,
    Permissions, Shown, TabOrder, TrustList,
};
use lopdf::content::Content;
use lopdf::{dictionary, Dictionary, Object, ObjectId};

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

/// The first widget of the field `name`.
fn widget_of(p: &Pdf, name: &str) -> Id {
    field(p, name).widgets[0].id
}

fn dict(p: &Pdf, id: Id) -> &Dictionary {
    p.doc.get_dictionary(id).unwrap()
}

/// Changes the properties of the field widget `id` shows, as `f` changes them.
fn change(p: &mut Pdf, id: Id, f: impl FnOnce(&mut FieldProperties)) -> limarepdf_core::Result<()> {
    let mut props = p.field_properties(id).unwrap();
    f(&mut props);
    p.set_field_properties(id, &props)
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

/// The normal appearance of widget `id` (the state `state`'s for a button), its box and its
/// content's operators.
fn drawing(p: &Pdf, id: Id, state: Option<&str>) -> ([f32; 4], Vec<String>, String) {
    let ap = dict(p, id).get(b"AP").unwrap();
    let ap = p.doc.dereference(ap).unwrap().1.as_dict().unwrap();
    let n = ap.get(b"N").unwrap();
    let n = match state {
        Some(s) => {
            let states = p.doc.dereference(n).unwrap().1.as_dict().unwrap();
            states.get(s.as_bytes()).unwrap()
        }
        None => n,
    };
    let s = p.doc.dereference(n).unwrap().1.as_stream().unwrap();
    let bbox: Vec<f32> = (s.dict.get(b"BBox").unwrap().as_array().unwrap().iter())
        .map(|o| o.as_float().unwrap())
        .collect();
    let content = s
        .decompressed_content()
        .unwrap_or_else(|_| s.content.clone());
    let ops = Content::decode(&content).unwrap().operations;
    let ops = ops.into_iter().map(|o| o.operator).collect();
    let text = String::from_utf8_lossy(&content).into_owned();
    ([bbox[0], bbox[1], bbox[2], bbox[3]], ops, text)
}

/// The page's `/Annots`, as ids.
fn annots(p: &Pdf, page: usize) -> Vec<Id> {
    let pg = p.page_ids()[page];
    let a = dict(p, pg).get(b"Annots");
    let Ok(a) = a else {
        return Vec::new();
    };
    let a = p.doc.dereference(a).unwrap().1.as_array().unwrap();
    a.iter().map(|o| o.as_reference().unwrap()).collect()
}

/// The document's objects and trailer, to check that nothing changed.
fn state(p: &Pdf) -> (std::collections::BTreeMap<ObjectId, Object>, Dictionary) {
    (p.doc.objects.clone(), p.doc.trailer.clone())
}

#[test]
fn makes_each_kind_of_field_with_its_usual_name_and_look() {
    let mut p = page();
    assert!(p.doc.catalog().unwrap().get(b"AcroForm").is_err());
    let made = [
        (NewField::Text, [10.0, 10.0, 110.0, 30.0]),
        (NewField::Checkbox, [10.0, 40.0, 24.0, 54.0]),
        (NewField::Radio, [30.0, 40.0, 44.0, 54.0]),
        (NewField::Dropdown, [10.0, 60.0, 110.0, 80.0]),
        (NewField::List, [10.0, 90.0, 110.0, 140.0]),
        (NewField::Signature, [150.0, 10.0, 290.0, 60.0]),
    ];
    let ids: Vec<Id> = made.iter().map(|&(k, r)| add(&mut p, k, r)).collect();
    let fields = p.form_fields();
    let want = [
        "Text1",
        "Checkbox1",
        "Group1",
        "Dropdown1",
        "List1",
        "Signature1",
    ];
    assert_eq!(names(&p), want);
    let text = FieldKind::Text {
        multiline: false,
        password: false,
        comb: false,
        max_len: None,
        spelling: true,
        scrolls: true,
    };
    let choice = |combo| FieldKind::Choice {
        combo,
        editable: false,
        multi: false,
        spelling: true,
    };
    let kinds = [
        text,
        FieldKind::Check,
        FieldKind::Radio,
        choice(true),
        choice(false),
        FieldKind::Signature,
    ];
    for ((f, kind), (id, (_, rect))) in fields.iter().zip(kinds).zip(ids.iter().zip(made)) {
        assert_eq!(f.kind, kind, "{}", f.name);
        assert_eq!(f.widgets.len(), 1, "{}", f.name);
        let w = &f.widgets[0];
        assert_eq!((w.id, w.page), (*id, 0), "{}", f.name);
        assert!(close(w.bbox, rect), "{}: {:?}", f.name, w.bbox);
        assert!(w.on_screen() && w.prints(), "{}", f.name);
        assert!(dict(&p, *id).has(b"AP"), "{} isn't drawn", f.name);
        assert!(!f.read_only && !f.required, "{}", f.name);
    }
    let values: Vec<FieldValue> = fields.iter().map(|f| f.value.clone()).collect();
    let none = FieldValue::Choice(Vec::new());
    let empty = FieldValue::Text(String::new());
    let want_values = [
        empty,
        FieldValue::Check(false),
        none.clone(),
        none.clone(),
        none,
    ];
    assert_eq!(values[..5], want_values);
    assert_eq!(values[5], FieldValue::None);
    assert_eq!(fields[1].widgets[0].on_state.as_deref(), Some("Yes"));
    let choice1 = ("Choice1".to_string(), "Choice1".to_string());
    assert_eq!(fields[2].options, [choice1]);

    // No border or fill on text, lists and signatures; a thin black square on a checkbox and
    // a thin black circle on a radio button (#231's Q2); text in Helvetica, its size fitting
    // the field.
    let looks: Vec<FieldLook> = (ids.iter())
        .map(|&id| p.field_properties(id).unwrap().look)
        .collect();
    for i in [0, 3, 4, 5] {
        assert_eq!((looks[i].border_color, looks[i].fill_color), (None, None));
    }
    for i in [1, 2] {
        assert_eq!(looks[i].border_color, Some([0.0; 3]));
        assert_eq!((looks[i].fill_color, looks[i].border_width), (None, 1.0));
        assert_eq!(looks[i].border_style, BorderStyle::Solid);
    }
    assert_eq!(
        (looks[0].font.clone(), looks[0].size),
        (FieldFont::Helvetica, 0.0)
    );
    assert_eq!(looks[0].text_color, [0.0; 3]);
    let marks = [1, 2].map(|i| match p.field_properties(ids[i]).unwrap().kind {
        KindProperties::Checkbox { mark, .. } | KindProperties::Radio { mark, .. } => mark,
        k => panic!("{k:?}"),
    });
    assert_eq!(marks, [ButtonMark::Check, ButtonMark::Circle]);

    // Saved and read again: the same fields, as other readers find them.
    let saved = Saved::of(&mut p);
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(back.form_fields(), fields);
    let in_file: Vec<String> = saved.fields().into_iter().map(|f| f.name).collect();
    assert_eq!(in_file, want);
}

#[test]
fn new_names_count_up_past_those_taken() {
    let mut p = page();
    let a = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    change(&mut p, a, |f| f.name = "Text3".into()).unwrap();
    add(&mut p, NewField::Text, [10.0, 70.0, 110.0, 90.0]);
    add(&mut p, NewField::Text, [10.0, 100.0, 110.0, 120.0]);
    assert_eq!(names(&p), ["Text3", "Text2", "Text1", "Text4"]);
    // A name a field nested below another starts with is taken too.
    let b = add(&mut p, NewField::Checkbox, [150.0, 10.0, 164.0, 24.0]);
    change(&mut p, b, |f| f.name = "Checkbox1.Inner".into()).unwrap();
    add(&mut p, NewField::Checkbox, [150.0, 40.0, 164.0, 54.0]);
    assert_eq!(names(&p)[4..], ["Checkbox1.Inner", "Checkbox2"]);
}

#[test]
fn a_radio_button_joins_the_group_it_is_given() {
    let mut p = page();
    let r1 = add(&mut p, NewField::Radio, [10.0, 10.0, 24.0, 24.0]);
    let r2 = p
        .add_form_field(0, NewField::Radio, [30.0, 10.0, 44.0, 24.0], Some("Group1"))
        .unwrap();
    let r3 = add(&mut p, NewField::Radio, [50.0, 10.0, 64.0, 24.0]);
    assert_eq!(names(&p), ["Group1", "Group2"]);
    let g1 = field(&p, "Group1");
    let ws: Vec<Id> = g1.widgets.iter().map(|w| w.id).collect();
    assert_eq!(ws, [r1, r2]);
    let exports: Vec<&str> = g1.options.iter().map(|o| o.0.as_str()).collect();
    assert_eq!(exports, ["Choice1", "Choice2"]);
    assert_eq!(field(&p, "Group2").widgets[0].id, r3);

    p.set_field("Group1", FieldValue::Choice(vec!["Choice2".into()]))
        .unwrap();
    let on = |p: &Pdf, id| dict(p, id).get(b"AS").unwrap().as_name().unwrap().to_vec();
    assert_eq!(
        (on(&p, r1), on(&p, r2)),
        (b"Off".to_vec(), b"Choice2".to_vec())
    );

    // Only a radio group takes a radio button.
    add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    let before = state(&p);
    for group in ["Text1", "Group9", ""] {
        let r = p.add_form_field(0, NewField::Radio, [70.0, 10.0, 84.0, 24.0], Some(group));
        assert!(r.is_err(), "{group}");
    }
    assert!(before == state(&p));
}

#[test]
fn fields_made_are_filled_in_after_reopening() {
    let mut p = page();
    add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    add(&mut p, NewField::Checkbox, [10.0, 40.0, 24.0, 54.0]);
    add(&mut p, NewField::Radio, [30.0, 40.0, 44.0, 54.0]);
    (p.add_form_field(0, NewField::Radio, [50.0, 40.0, 64.0, 54.0], Some("Group1"))).unwrap();
    let d = add(&mut p, NewField::Dropdown, [10.0, 60.0, 110.0, 80.0]);
    let l = add(&mut p, NewField::List, [10.0, 90.0, 110.0, 140.0]);
    let pairs = |o: &[(&str, &str)]| -> Vec<(String, String)> {
        o.iter().map(|&(e, t)| (e.into(), t.into())).collect()
    };
    let countries = pairs(&[("ca", "Canada"), ("us", "United States")]);
    let fruit = pairs(&[("a", "Apple"), ("b", "Banana"), ("c", "Cherry")]);
    change(&mut p, d, |f| {
        f.kind = KindProperties::Dropdown {
            options: countries.clone(),
            editable: false,
            spelling: true,
        }
    })
    .unwrap();
    change(&mut p, l, |f| {
        f.kind = KindProperties::List {
            options: fruit.clone(),
            multi: true,
        }
    })
    .unwrap();

    let mut back = reopened(&mut p);
    let values = [
        ("Text1", FieldValue::Text("Hello".into())),
        ("Checkbox1", FieldValue::Check(true)),
        ("Group1", FieldValue::Choice(vec!["Choice2".into()])),
        ("Dropdown1", FieldValue::Choice(vec!["Canada".into()])),
        ("List1", FieldValue::Choice(vec!["a".into(), "c".into()])),
    ];
    for (name, v) in &values {
        back.set_field(name, v.clone()).unwrap();
    }
    let again = Pdf::from_bytes(&Saved::of(&mut back).bytes, None).unwrap();
    let mut want: Vec<(&str, FieldValue)> = values.to_vec();
    // A choice given by its text is kept by its export value.
    want[3].1 = FieldValue::Choice(vec!["ca".into()]);
    for (name, v) in want {
        assert_eq!(field(&again, name).value, v, "{name}");
    }
    assert_eq!(field(&again, "Dropdown1").options, countries);
    assert_eq!(field(&again, "List1").options, fruit);
    let (_, _, text) = drawing(&again, widget_of(&again, "Text1"), None);
    assert!(text.contains("(Hello) Tj"), "{text}");
    let (_, _, text) = drawing(&again, widget_of(&again, "Dropdown1"), None);
    assert!(text.contains("(Canada) Tj"), "{text}");
}

#[test]
fn moves_and_resizes_a_field_drawing_it_again_at_its_new_size() {
    let mut p = page();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    p.set_field("Text1", FieldValue::Text("Hi".into())).unwrap();
    p.move_form_field(0, t, [50.0, 50.0, 150.0, 70.0]).unwrap();
    let bbox = |p: &Pdf| field(p, "Text1").widgets[0].bbox;
    assert!(close(bbox(&p), [50.0, 50.0, 150.0, 70.0]));
    assert!(close(drawing(&p, t, None).0, [0.0, 0.0, 100.0, 20.0]));
    p.move_form_field(0, t, [50.0, 50.0, 250.0, 90.0]).unwrap();
    assert!(close(bbox(&p), [50.0, 50.0, 250.0, 90.0]));
    let (drawn, _, text) = drawing(&p, t, None);
    assert!(close(drawn, [0.0, 0.0, 200.0, 40.0]), "{drawn:?}");
    assert!(text.contains("(Hi) Tj"), "{text}");

    // A checkbox resized is drawn again ticked, as it was.
    let c = add(&mut p, NewField::Checkbox, [10.0, 100.0, 24.0, 114.0]);
    p.set_field("Checkbox1", FieldValue::Check(true)).unwrap();
    p.move_form_field(0, c, [10.0, 100.0, 40.0, 130.0]).unwrap();
    assert!(close(drawing(&p, c, Some("Yes")).0, [0.0, 0.0, 30.0, 30.0]));
    assert!(close(drawing(&p, c, Some("Off")).0, [0.0, 0.0, 30.0, 30.0]));
    assert_eq!(field(&p, "Checkbox1").value, FieldValue::Check(true));

    // On a turned page a field is made upright, where it was put.
    let mut q = page();
    q.rotate_pages(&[0], 90).unwrap();
    let id = add(&mut q, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    assert!(close(bbox(&q), [10.0, 10.0, 110.0, 30.0]));
    let mk = dict(&q, id).get(b"MK").unwrap().as_dict().unwrap();
    assert_eq!(mk.get(b"R").unwrap().as_i64().unwrap(), 90);
}

#[test]
fn deletes_a_widget_and_a_field_with_its_last_one() {
    let mut p = page();
    let r1 = add(&mut p, NewField::Radio, [10.0, 10.0, 24.0, 24.0]);
    let r2 = p
        .add_form_field(0, NewField::Radio, [30.0, 10.0, 44.0, 24.0], Some("Group1"))
        .unwrap();
    let t = add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    p.set_field("Group1", FieldValue::Choice(vec!["Choice2".into()]))
        .unwrap();
    p.delete_form_field(r2).unwrap();
    let g = field(&p, "Group1");
    assert_eq!(g.widgets.iter().map(|w| w.id).collect::<Vec<_>>(), [r1]);
    assert_eq!(g.value, FieldValue::Choice(Vec::new()));
    assert_eq!(annots(&p, 0), [r1, t]);
    p.delete_form_field(r1).unwrap();
    assert_eq!(names(&p), ["Text1"]);
    p.delete_form_field(t).unwrap();
    assert!(names(&p).is_empty());
    assert!(annots(&p, 0).is_empty());
    let saved = Saved::of(&mut p);
    assert!(saved.fields().is_empty());
    // A field can be made again where the form went.
    add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    assert_eq!(names(&reopened(&mut p)), ["Text1"]);
}

#[test]
fn each_kinds_properties_are_set_and_read_back() {
    let mut p = page();
    let ids = [
        add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]),
        add(&mut p, NewField::Checkbox, [10.0, 40.0, 24.0, 54.0]),
        add(&mut p, NewField::Radio, [30.0, 40.0, 44.0, 54.0]),
        add(&mut p, NewField::Dropdown, [10.0, 60.0, 110.0, 80.0]),
        add(&mut p, NewField::List, [10.0, 90.0, 110.0, 140.0]),
        add(&mut p, NewField::Signature, [150.0, 10.0, 290.0, 60.0]),
    ];
    let pairs = |o: &[(&str, &str)]| -> Vec<(String, String)> {
        o.iter().map(|&(e, t)| (e.into(), t.into())).collect()
    };
    // A checkbox's and a radio button's marks are in ZapfDingbats.
    let zapf = || FieldFont::Other("ZapfDingbats".into());
    let look = |font: FieldFont, align: Align, style: BorderStyle| FieldLook {
        font,
        size: 11.0,
        text_color: [0.0, 0.0, 1.0],
        border_color: Some([1.0, 0.0, 0.0]),
        fill_color: Some([0.9, 0.9, 0.9]),
        border_width: 2.0,
        border_style: style,
        align,
    };
    let set: [FieldProperties; 6] = [
        FieldProperties {
            name: "Surname".into(),
            description: "Your family name".into(),
            required: true,
            read_only: false,
            locked: false,
            shown: Shown::ScreenOnly,
            default: FieldValue::Text("DOE".into()),
            look: look(FieldFont::Times, Align::Centre, BorderStyle::Dashed),
            kind: KindProperties::Text {
                multiline: false,
                password: false,
                max_len: Some(8),
                comb: true,
                spelling: false,
                scrolls: true,
                scripts: Default::default(),
            },
        },
        FieldProperties {
            name: "Agree".into(),
            description: "I agree".into(),
            required: false,
            read_only: true,
            locked: false,
            shown: Shown::Everywhere,
            default: FieldValue::Check(true),
            look: look(zapf(), Align::Left, BorderStyle::Beveled),
            kind: KindProperties::Checkbox {
                mark: ButtonMark::Cross,
                export: "Agreed".into(),
            },
        },
        FieldProperties {
            name: "Size".into(),
            description: String::new(),
            required: true,
            read_only: false,
            locked: false,
            shown: Shown::PaperOnly,
            default: FieldValue::Choice(vec!["Large".into()]),
            look: look(zapf(), Align::Left, BorderStyle::Inset),
            kind: KindProperties::Radio {
                mark: ButtonMark::Star,
                choice: "Large".into(),
            },
        },
        FieldProperties {
            name: "Country".into(),
            description: "Where you live".into(),
            required: false,
            read_only: false,
            locked: false,
            shown: Shown::Everywhere,
            default: FieldValue::Choice(vec!["us".into()]),
            look: look(FieldFont::Courier, Align::Right, BorderStyle::Underline),
            kind: KindProperties::Dropdown {
                options: pairs(&[("ca", "Canada"), ("us", "United States")]),
                editable: true,
                spelling: false,
            },
        },
        FieldProperties {
            name: "Fruit".into(),
            description: String::new(),
            required: false,
            read_only: false,
            locked: true,
            shown: Shown::Hidden,
            default: FieldValue::Choice(vec!["a".into(), "c".into()]),
            look: look(FieldFont::Helvetica, Align::Left, BorderStyle::Solid),
            kind: KindProperties::List {
                options: pairs(&[("a", "Apple"), ("b", "Banana"), ("c", "Cherry")]),
                multi: true,
            },
        },
        FieldProperties {
            name: "Approved by".into(),
            description: "Sign here".into(),
            required: false,
            read_only: false,
            locked: false,
            shown: Shown::Everywhere,
            default: FieldValue::None,
            look: look(FieldFont::Helvetica, Align::Left, BorderStyle::Solid),
            kind: KindProperties::Signature { lock: None },
        },
    ];
    for (id, props) in ids.iter().zip(&set) {
        p.set_field_properties(*id, props)
            .unwrap_or_else(|e| panic!("{}: {e:#}", props.name));
        assert_eq!(&p.field_properties(*id).unwrap(), props);
    }
    let back = reopened(&mut p);
    for props in &set {
        let id = widget_of(&back, &props.name);
        assert_eq!(&back.field_properties(id).unwrap(), props);
    }

    // As the fields read them.
    let s = field(&back, "Surname");
    assert_eq!(s.tooltip.as_deref(), Some("Your family name"));
    assert!(s.required && !s.read_only);
    let comb = FieldKind::Text {
        multiline: false,
        password: false,
        comb: true,
        max_len: Some(8),
        spelling: false,
        scrolls: true,
    };
    assert_eq!(s.kind, comb);
    assert!(s.widgets[0].on_screen() && !s.widgets[0].prints());
    assert_eq!(s.widgets[0].align, Align::Centre);
    let (_, ops, text) = drawing(&back, s.widgets[0].id, None);
    let dashed = ops.contains(&"d".to_string());
    assert!(text.contains("/TiRo") && dashed, "{text}");
    let agree = field(&back, "Agree");
    assert!(agree.read_only);
    assert_eq!(agree.widgets[0].on_state.as_deref(), Some("Agreed"));
    let size = field(&back, "Size");
    assert!(!size.widgets[0].on_screen() && size.widgets[0].prints());
    assert_eq!(size.options[0].0, "Large");
    let fruit = field(&back, "Fruit");
    assert!(!fruit.widgets[0].on_screen() && !fruit.widgets[0].prints());
    let multi = FieldKind::Choice {
        combo: false,
        editable: false,
        multi: true,
        spelling: true,
    };
    assert_eq!(fruit.kind, multi);
}

/// The lock dictionary of the field `name` in the saved file, as lopdf reads it from there.
fn saved_lock(saved: &Saved, name: &str) -> Option<Dictionary> {
    let d = &saved.doc;
    let mut dicts = d.objects.values().filter_map(|o| o.as_dict().ok());
    fn named(f: &Dictionary) -> Option<&[u8]> {
        f.get(b"T").ok()?.as_str().ok()
    }
    let field = dicts.find(|f| named(f) == Some(name.as_bytes()))?;
    let l = field.get(b"Lock").ok()?;
    let id = l.as_reference().expect("a lock is an object of its own");
    Some(d.get_dictionary(id).unwrap().clone())
}

/// A signature field's lock (#429), what signing it locks: read from its `/Lock`, and
/// written as Acrobat writes it (an object of its own, `/Type /SigFieldLock`, `/Action`, the
/// fields' names as text strings); another app's `/P` kept as the fields change; Nothing
/// takes it away. Each saved and read again, by lopdf and as signing reads the empty field.
#[test]
fn a_signature_fields_lock_is_read_and_written_as_acrobat_writes_it() {
    let mut p = page();
    add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    let sig = add(&mut p, NewField::Signature, [150.0, 10.0, 290.0, 60.0]);
    let lock_of = |p: &Pdf| match p.field_properties(sig).unwrap().kind {
        KindProperties::Signature { lock } => lock,
        k => panic!("{k:?}"),
    };
    assert_eq!(lock_of(&p), None);
    let lock = |action, fields: &[&str]| FieldLock {
        action,
        fields: fields.iter().map(|f| f.to_string()).collect(),
        permissions: None,
    };
    let names = |d: &Dictionary| -> Option<Vec<String>> {
        let a = d.get(b"Fields").ok()?.as_array().unwrap();
        let name = |n: &Object| String::from_utf8_lossy(n.as_str().unwrap()).into();
        Some(a.iter().map(name).collect())
    };
    for (want, action) in [
        (lock(LockAction::All, &[]), "All"),
        (lock(LockAction::Include, &["Text1"]), "Include"),
        (lock(LockAction::Exclude, &["Text1", "Text2"]), "Exclude"),
    ] {
        let set = KindProperties::Signature {
            lock: Some(want.clone()),
        };
        change(&mut p, sig, |f| f.kind = set).unwrap();
        assert_eq!(lock_of(&p), Some(want.clone()));
        let saved = Saved::of(&mut p);
        let d = saved_lock(&saved, "Signature1").expect("written");
        assert_eq!(d.get(b"Type").unwrap().as_name().unwrap(), b"SigFieldLock");
        let written = d.get(b"Action").unwrap().as_name().unwrap();
        assert_eq!(written, action.as_bytes());
        let listed = (want.action != LockAction::All).then(|| want.fields.clone());
        assert_eq!(names(&d), listed, "{action}");
        assert!(!d.has(b"P"));
        let report = verify_signatures(&saved.bytes, None, &TrustList::default()).unwrap();
        assert_eq!(report.empty_fields[0].lock, Some(want.clone()));
        assert_eq!(lock_of(&reopened(&mut p)), Some(want));
    }

    // Another app's lock of the document after signing stays as the fields change.
    let mut d = p.doc.get_dictionary(sig).unwrap().clone();
    let mut l = dictionary! { "Type" => "SigFieldLock", "Action" => "All", "P" => 1 };
    d.set("Lock", p.doc.add_object(std::mem::take(&mut l)));
    p.doc.objects.insert(sig, Object::Dictionary(d));
    let mut kept = lock(LockAction::All, &[]);
    kept.permissions = Some(Permissions::NoChanges);
    assert_eq!(lock_of(&p), Some(kept.clone()));
    kept.action = LockAction::Include;
    kept.fields = vec!["Text2".into()];
    let set = KindProperties::Signature {
        lock: Some(kept.clone()),
    };
    change(&mut p, sig, |f| f.kind = set).unwrap();
    let saved = Saved::of(&mut p);
    let written = saved_lock(&saved, "Signature1").unwrap();
    assert_eq!(written.get(b"P").unwrap().as_i64().unwrap(), 1);
    assert_eq!(lock_of(&p), Some(kept));

    // Nothing.
    let set = KindProperties::Signature { lock: None };
    change(&mut p, sig, |f| f.kind = set).unwrap();
    assert_eq!(lock_of(&p), None);
    assert_eq!(saved_lock(&Saved::of(&mut p), "Signature1"), None);
}

/// Acrobat's Check spelling and Scroll long text (#427): read from the field's flags
/// (`/Ff` bits 23 and 24, set to turn them off), on in a new field as in Acrobat's, and
/// written as Acrobat writes them, the field's other flags kept.
#[test]
fn check_spelling_and_scroll_long_text_are_read_and_written_as_acrobat_writes_them() {
    const NO_SPELLING: i64 = 1 << 22;
    const NO_SCROLLING: i64 = 1 << 23;
    const MULTILINE: i64 = 1 << 12;
    let ff = |p: &Pdf, id: Id| dict(p, id).get(b"Ff").ok().and_then(|o| o.as_i64().ok());
    let text_options = |p: &Pdf, id: Id| match p.field_properties(id).unwrap().kind {
        KindProperties::Text {
            spelling, scrolls, ..
        } => (spelling, scrolls),
        k => panic!("not a text field: {k:?}"),
    };
    let mut p = page();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let d = add(&mut p, NewField::Dropdown, [10.0, 60.0, 110.0, 80.0]);
    assert_eq!(text_options(&p, t), (true, true));
    assert_eq!(ff(&p, t).unwrap_or(0) & (NO_SPELLING | NO_SCROLLING), 0);

    // Turned off: their bits set, the others kept.
    change(&mut p, t, |f| {
        let KindProperties::Text {
            multiline,
            spelling,
            scrolls,
            ..
        } = &mut f.kind
        else {
            unreachable!()
        };
        *multiline = true;
        *spelling = false;
        *scrolls = false;
    })
    .unwrap();
    assert_eq!(ff(&p, t), Some(MULTILINE | NO_SPELLING | NO_SCROLLING));
    change(&mut p, d, |f| {
        let KindProperties::Dropdown {
            editable, spelling, ..
        } = &mut f.kind
        else {
            unreachable!()
        };
        *editable = true;
        *spelling = false;
    })
    .unwrap();
    assert_eq!(ff(&p, d).unwrap() & NO_SPELLING, NO_SPELLING);

    let back = reopened(&mut p);
    let text = FieldKind::Text {
        multiline: true,
        password: false,
        comb: false,
        max_len: None,
        spelling: false,
        scrolls: false,
    };
    assert_eq!(field(&back, "Text1").kind, text);
    let dropdown = FieldKind::Choice {
        combo: true,
        editable: true,
        multi: false,
        spelling: false,
    };
    assert_eq!(field(&back, "Dropdown1").kind, dropdown);
    let t = widget_of(&back, "Text1");
    assert_eq!(text_options(&back, t), (false, false));

    // Turned on again: their bits cleared.
    let mut back = back;
    change(&mut back, t, |f| {
        let KindProperties::Text {
            spelling, scrolls, ..
        } = &mut f.kind
        else {
            unreachable!()
        };
        *spelling = true;
        *scrolls = true;
    })
    .unwrap();
    assert_eq!(ff(&back, t), Some(MULTILINE));
    assert_eq!(text_options(&back, t), (true, true));
}

#[test]
fn a_name_taken_or_empty_is_refused_and_periods_nest_fields() {
    let mut p = page();
    let t1 = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let t2 = add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    let t3 = add(&mut p, NewField::Text, [10.0, 70.0, 110.0, 90.0]);
    let kept = FieldValue::Text("kept".into());
    p.set_field("Text1", kept.clone()).unwrap();
    let before = state(&p);
    let rename = |p: &mut Pdf, id, to: &str| change(p, id, |f| f.name = to.into());
    for taken in ["Text2", "", ".Text1", "Text1.", "a..b"] {
        assert!(rename(&mut p, t1, taken).is_err(), "{taken}");
    }
    assert!(before == state(&p));

    // A period puts a field below another, made for it, as other editors read the name.
    rename(&mut p, t1, "Personal.Name").unwrap();
    rename(&mut p, t2, "Personal.Phone").unwrap();
    assert_eq!(names(&p), ["Text3", "Personal.Name", "Personal.Phone"]);
    assert_eq!(field(&p, "Personal.Name").value, kept);
    let saved = Saved::of(&mut p);
    let in_file: Vec<String> = saved.fields().into_iter().map(|f| f.name).collect();
    let nested = ["Text3", "Personal", "Personal.Name", "Personal.Phone"];
    assert_eq!(in_file, nested);
    // Not a name holding fields, nor one below a field.
    for taken in ["Personal", "Personal.Name.First"] {
        assert!(rename(&mut p, t3, taken).is_err(), "{taken}");
    }
    // Out again; the field made to hold them goes with the last.
    rename(&mut p, t1, "Name").unwrap();
    rename(&mut p, t2, "Phone").unwrap();
    assert_eq!(names(&p), ["Text3", "Name", "Phone"]);
    assert_eq!(field(&p, "Name").value, kept);
    let in_file: Vec<String> = (Saved::of(&mut p).fields().into_iter())
        .map(|f| f.name)
        .collect();
    assert_eq!(in_file, ["Text3", "Name", "Phone"]);
}

/// A text string's text, of `o` or the object it refers to.
fn text_of(p: &Pdf, o: &Object) -> String {
    let o = p.doc.dereference(o).unwrap().1;
    String::from_utf8_lossy(o.as_str().unwrap()).into_owned()
}

/// The names in `o`, a list of text strings.
fn names_in(p: &Pdf, o: &Object) -> Vec<String> {
    let a = p.doc.dereference(o).unwrap().1.as_array().unwrap();
    a.iter().map(|n| text_of(p, n)).collect()
}

/// The dictionary `o` is or refers to.
fn dict_in<'a>(p: &'a Pdf, o: &'a Object) -> &'a Dictionary {
    p.doc.dereference(o).unwrap().1.as_dict().unwrap()
}

/// A field renamed is named by its new name where the form names it: a calculation (quoted,
/// and in its simplified field notation), reset and hide actions, an empty signature field's
/// lock, and below it a field named under it; a name only beginning alike is left, and so is
/// what a signature covers (a signed field's lock, its signature's). They kept the old name,
/// so they named no field.
#[test]
fn a_renamed_field_is_named_by_its_new_name_where_the_form_names_it() {
    let mut p = page();
    let price = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let total = add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    let empty = add(&mut p, NewField::Signature, [10.0, 70.0, 110.0, 90.0]);
    let signed = add(&mut p, NewField::Signature, [150.0, 70.0, 250.0, 90.0]);
    change(&mut p, price, |f| f.name = "price".into()).unwrap();
    let price_named = || vec![Object::string_literal("price")];
    let lock = || {
        dictionary! { "Type" => "SigFieldLock", "Action" => "Include", "Fields" => price_named() }
    };
    let js = "/** BVCALC price * 2 EVCALC **/ event.value = getField(\"price\").value * 2; \
              var b = this.getField('price.part'); app.alert(\"priceless\");";
    let aa = dictionary! {
        "C" => dictionary! { "S" => "JavaScript", "JS" => Object::string_literal(js) },
        "U" => dictionary! { "S" => "ResetForm", "Fields" => price_named() },
        "D" => dictionary! { "S" => "Hide", "T" => Object::string_literal("price") },
    };
    p.doc.get_dictionary_mut(total).unwrap().set("AA", aa);
    let lock_id = p.doc.add_object(lock());
    let e = p.doc.get_dictionary_mut(empty).unwrap();
    e.set("Lock", lock_id);
    // Signed: its lock and its signature's FieldMDP name the field.
    let params = dictionary! {
        "Type" => "TransformParams", "Action" => "Include", "Fields" => price_named(),
        "V" => "1.2",
    };
    let fieldmdp = dictionary! {
        "Type" => "SigRef", "TransformMethod" => "FieldMDP", "TransformParams" => params,
    };
    let sig = p.doc.add_object(dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite", "Reference" => vec![Object::from(fieldmdp)],
    });
    let d = p.doc.get_dictionary_mut(signed).unwrap();
    d.set("V", sig);
    d.set("Lock", lock());

    change(&mut p, price, |f| f.name = "cost".into()).unwrap();
    let want = "/** BVCALC cost * 2 EVCALC **/ event.value = getField(\"cost\").value * 2; \
                var b = this.getField('cost.part'); app.alert(\"priceless\");";
    let mut p = reopened(&mut p);
    let aa = dict(&p, widget_of(&p, "Text2")).get(b"AA").unwrap().clone();
    let aa = aa.as_dict().unwrap();
    let action = |k: &[u8]| dict_in(&p, aa.get(k).unwrap());
    assert_eq!(text_of(&p, action(b"C").get(b"JS").unwrap()), want);
    assert_eq!(names_in(&p, action(b"U").get(b"Fields").unwrap()), ["cost"]);
    assert_eq!(text_of(&p, action(b"D").get(b"T").unwrap()), "cost");
    let lock_of = |p: &Pdf, name: &str| {
        let l = dict(p, widget_of(p, name)).get(b"Lock").unwrap();
        names_in(p, dict_in(p, l).get(b"Fields").unwrap())
    };
    assert_eq!(lock_of(&p, "Signature1"), ["cost"]);
    assert_eq!(lock_of(&p, "Signature2"), ["price"]);
    let sig = dict(&p, widget_of(&p, "Signature2")).get(b"V").unwrap();
    let reference = dict_in(&p, sig).get(b"Reference");
    let params = reference.unwrap().as_array().unwrap()[0].as_dict().unwrap();
    let params = params.get(b"TransformParams").unwrap().as_dict().unwrap();
    assert_eq!(names_in(&p, params.get(b"Fields").unwrap()), ["price"]);

    // A field below the one renamed: its name in a lock follows too.
    let empty = widget_of(&p, "Signature1");
    let below = vec![Object::string_literal("cost.part")];
    let l = dict(&p, empty).get(b"Lock").unwrap();
    let l = l.as_reference().unwrap();
    p.doc.get_dictionary_mut(l).unwrap().set("Fields", below);
    let cost = widget_of(&p, "cost");
    change(&mut p, cost, |f| f.name = "amount".into()).unwrap();
    assert_eq!(lock_of(&p, "Signature1"), ["amount.part"]);
}

#[test]
fn a_radio_buttons_choice_and_group_are_changed() {
    let mut p = page();
    let r1 = add(&mut p, NewField::Radio, [10.0, 10.0, 24.0, 24.0]);
    let r2 = p
        .add_form_field(0, NewField::Radio, [30.0, 10.0, 44.0, 24.0], Some("Group1"))
        .unwrap();
    p.set_field("Group1", FieldValue::Choice(vec!["Choice2".into()]))
        .unwrap();
    let choice = |f: &mut FieldProperties, c: &str| match &mut f.kind {
        KindProperties::Radio { choice, .. } => *choice = c.into(),
        k => panic!("{k:?}"),
    };
    change(&mut p, r2, |f| choice(f, "Yes")).unwrap();
    let g = field(&p, "Group1");
    let exports: Vec<&str> = g.options.iter().map(|o| o.0.as_str()).collect();
    assert_eq!(exports, ["Choice1", "Yes"]);
    assert_eq!(g.value, FieldValue::Choice(vec!["Yes".into()]));
    // A choice two buttons of a group would share is refused.
    assert!(change(&mut p, r2, |f| choice(f, "Choice1")).is_err());

    // Its name moves the button to that group, made for it when there is none.
    change(&mut p, r2, |f| f.name = "Group2".into()).unwrap();
    assert_eq!(names(&p), ["Group1", "Group2"]);
    assert_eq!(field(&p, "Group1").value, FieldValue::Choice(Vec::new()));
    assert_eq!(field(&p, "Group2").widgets[0].id, r2);
    let r3 = p
        .add_form_field(0, NewField::Radio, [50.0, 10.0, 64.0, 24.0], Some("Group2"))
        .unwrap();
    change(&mut p, r1, |f| f.name = "Group2".into()).unwrap();
    assert_eq!(names(&p), ["Group2"]);
    let g = field(&p, "Group2");
    let ids: Vec<Id> = g.widgets.iter().map(|w| w.id).collect();
    assert_eq!(ids, [r2, r3, r1]);
    let exports: Vec<&str> = g.options.iter().map(|o| o.0.as_str()).collect();
    assert_eq!(exports, ["Yes", "Choice1", "Choice2"]);
    // Not to a field of another kind.
    add(&mut p, NewField::Text, [10.0, 40.0, 110.0, 60.0]);
    assert!(change(&mut p, r1, |f| f.name = "Text1".into()).is_err());
    p.set_field("Group2", FieldValue::Choice(vec!["Choice2".into()]))
        .unwrap();
    let back = reopened(&mut p);
    assert_eq!(
        field(&back, "Group2").value,
        FieldValue::Choice(vec!["Choice2".into()])
    );
}

#[test]
fn what_cant_be_changed_is_refused_with_nothing_changed() {
    // An XFA-only form: its fields are in the XFA, which only Adobe's apps lay out.
    let mut p = page();
    let xdp = Object::string_literal("<xdp/>");
    let xfa = dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => xdp };
    p.doc.catalog_mut().unwrap().set("AcroForm", xfa);
    assert!(p.xfa_only());
    let before = state(&p);
    assert!(p
        .add_form_field(0, NewField::Text, [10.0, 10.0, 110.0, 30.0], None)
        .is_err());
    assert!(before == state(&p));

    // A signed signature field.
    let mut p = page();
    let s = add(&mut p, NewField::Signature, [10.0, 10.0, 110.0, 60.0]);
    let sig = p.doc.add_object(dictionary! { "Type" => "Sig" });
    p.doc.get_dictionary_mut(s).unwrap().set("V", sig);
    let before = state(&p);
    assert!(p.move_form_field(0, s, [20.0, 20.0, 120.0, 70.0]).is_err());
    assert!(p.delete_form_field(s).is_err());
    assert!(change(&mut p, s, |f| f.description = "x".into()).is_err());
    assert!(before == state(&p));

    // A locked field: only unlocking it.
    let mut p = page();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    change(&mut p, t, |f| f.locked = true).unwrap();
    let before = state(&p);
    assert!(change(&mut p, t, |f| f.description = "x".into()).is_err());
    assert!(change(&mut p, t, |f| f.look.size = 9.0).is_err());
    assert!(p.move_form_field(0, t, [20.0, 20.0, 120.0, 40.0]).is_err());
    assert!(p.delete_form_field(t).is_err());
    assert!(before == state(&p));
    change(&mut p, t, |f| f.locked = false).unwrap();
    change(&mut p, t, |f| f.description = "x".into()).unwrap();
    p.delete_form_field(t).unwrap();

    // Settings no field can have.
    let mut p = page();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let c = add(&mut p, NewField::Checkbox, [10.0, 40.0, 24.0, 54.0]);
    let d = add(&mut p, NewField::Dropdown, [10.0, 60.0, 110.0, 80.0]);
    let text = |f: &mut FieldProperties, limit: Option<usize>, comb: bool| {
        f.kind = KindProperties::Text {
            multiline: false,
            password: false,
            max_len: limit,
            comb,
            spelling: true,
            scrolls: true,
            scripts: Default::default(),
        }
    };
    let export = |f: &mut FieldProperties, e: &str| {
        f.kind = KindProperties::Checkbox {
            mark: ButtonMark::Check,
            export: e.into(),
        }
    };
    let options = |f: &mut FieldProperties, o: &[&str]| {
        f.kind = KindProperties::Dropdown {
            options: o.iter().map(|&e| (e.into(), e.into())).collect(),
            editable: false,
            spelling: true,
        }
    };
    let before = state(&p);
    let signature = KindProperties::Signature { lock: None };
    assert!(change(&mut p, t, |f| f.kind = signature).is_err());
    assert!(change(&mut p, t, |f| text(f, None, true)).is_err());
    assert!(change(&mut p, t, |f| text(f, Some(0), false)).is_err());
    assert!(change(&mut p, t, |f| f.look.align = Align::Justified).is_err());
    assert!(change(&mut p, t, |f| f.look.size = 1001.0).is_err());
    assert!(change(&mut p, t, |f| f.look.size = -1.0).is_err());
    assert!(change(&mut p, t, |f| f.look.border_width = 13.0).is_err());
    assert!(change(&mut p, t, |f| f.look.text_color = [1.5, 0.0, 0.0]).is_err());
    let arial = FieldFont::Other("Arial".into());
    assert!(change(&mut p, t, |f| f.look.font = arial).is_err());
    assert!(change(&mut p, c, |f| f.look.font = FieldFont::Helvetica).is_err());
    assert!(change(&mut p, c, |f| export(f, "Off")).is_err());
    assert!(change(&mut p, c, |f| export(f, "")).is_err());
    assert!(change(&mut p, d, |f| options(f, &["a", "a"])).is_err());
    assert!(change(&mut p, d, |f| options(f, &["a", ""])).is_err());
    assert!(before == state(&p));

    // Only what changes is checked: a field another app wrote so keeps what it has.
    let wide = dictionary! { "W" => 20, "S" => "S" };
    p.doc.get_dictionary_mut(t).unwrap().set("BS", wide);
    let twice = vec![Object::string_literal("a"), Object::string_literal("a")];
    p.doc.get_dictionary_mut(d).unwrap().set("Opt", twice);
    change(&mut p, t, |f| f.description = "Wide".into()).unwrap();
    change(&mut p, d, |f| f.description = "Twice".into()).unwrap();
    assert_eq!(p.field_properties(t).unwrap().look.border_width, 20.0);
    assert_eq!(field(&p, "Dropdown1").options.len(), 2);
}

/// What the app asks before it offers to move, resize or delete a field: the same
/// refusals, said without trying.
#[test]
fn whether_a_field_can_change_is_said_before_trying() {
    let mut p = page();
    let t = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    assert!(p.field_changeable(t).is_ok());
    change(&mut p, t, |f| f.locked = true).unwrap();
    let why = p.field_changeable(t).unwrap_err().to_string();
    assert!(why.contains("locked"), "{why}");
    change(&mut p, t, |f| f.locked = false).unwrap();
    assert!(p.field_changeable(t).is_ok());

    let s = add(&mut p, NewField::Signature, [10.0, 40.0, 110.0, 90.0]);
    assert!(p.field_changeable(s).is_ok());
    let sig = p.doc.add_object(dictionary! { "Type" => "Sig" });
    p.doc.get_dictionary_mut(s).unwrap().set("V", sig);
    let why = p.field_changeable(s).unwrap_err().to_string();
    assert!(why.contains("digital signature"), "{why}");
    // Not a field's widget.
    assert!(p.field_changeable((9999, 0)).is_err());
}

#[test]
fn tab_order_is_read_from_the_page_and_set_in_its_list() {
    let mut p = page();
    // Made bottom right, top left, bottom left, top right.
    let br = add(&mut p, NewField::Text, [160.0, 120.0, 260.0, 140.0]);
    let tl = add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    let bl = add(&mut p, NewField::Text, [10.0, 120.0, 110.0, 140.0]);
    let tr = add(&mut p, NewField::Text, [160.0, 12.0, 260.0, 32.0]);
    assert_eq!(p.tab_order(0), [br, tl, bl, tr]);
    assert_eq!(p.tab_order_by(0, TabOrder::Rows), [tl, tr, bl, br]);
    assert_eq!(p.tab_order_by(0, TabOrder::Columns), [tl, bl, tr, br]);
    let pg = p.page_ids()[0];
    let tabs = |p: &mut Pdf, t: &str| p.doc.get_dictionary_mut(pg).unwrap().set("Tabs", t);
    tabs(&mut p, "R");
    assert_eq!(p.tab_order(0), [tl, tr, bl, br]);
    tabs(&mut p, "C");
    assert_eq!(p.tab_order(0), [tl, bl, tr, br]);
    // In the document's structure, then the widgets it leaves out in the page's order.
    let objr = |id: Id| dictionary! { "Type" => "OBJR", "Obj" => id };
    let e1 = dictionary! { "Type" => "StructElem", "S" => "Form", "K" => objr(tr) };
    let e2 = dictionary! { "Type" => "StructElem", "S" => "Form", "K" => vec![objr(bl).into()] };
    let kids: Vec<Object> = [e1, e2].map(|e| p.doc.add_object(e).into()).into();
    let root = dictionary! { "Type" => "StructTreeRoot", "K" => kids };
    let root = p.doc.add_object(root);
    p.doc.catalog_mut().unwrap().set("StructTreeRoot", root);
    tabs(&mut p, "S");
    assert_eq!(p.tab_order(0), [tr, bl, br, tl]);

    // Set: the widgets' places in the page's list, other annotations staying in theirs, and
    // `/Tabs` taken out.
    let note = dictionary! {
        "Type" => "Annot", "Subtype" => "Text",
        "Rect" => vec![200.into(), 150.into(), 220.into(), 170.into()],
    };
    let note = p.doc.add_object(note);
    let pd = p.doc.get_dictionary_mut(pg).unwrap();
    let list = pd.get_mut(b"Annots").unwrap().as_array_mut().unwrap();
    list.insert(1, note.into());
    p.set_tab_order(0, &[tl, tr, bl, br]).unwrap();
    assert_eq!(annots(&p, 0), [tl, note, tr, bl, br]);
    assert!(!dict(&p, pg).has(b"Tabs"));
    let back = reopened(&mut p);
    assert_eq!(back.tab_order(0), [tl, tr, bl, br]);
    // Every widget of the page, each once.
    let before = state(&p);
    assert!(p.set_tab_order(0, &[tl, tr, bl]).is_err());
    assert!(p.set_tab_order(0, &[tl, tl, bl, br]).is_err());
    assert!(p.set_tab_order(0, &[tl, tr, bl, note]).is_err());
    assert!(before == state(&p));
}

#[test]
fn rows_take_fields_beside_a_taller_one() {
    let mut p = page();
    let tall = add(&mut p, NewField::List, [10.0, 10.0, 110.0, 140.0]);
    let low = add(&mut p, NewField::Text, [160.0, 60.0, 260.0, 80.0]);
    let high = add(&mut p, NewField::Text, [160.0, 10.0, 260.0, 30.0]);
    let under = add(&mut p, NewField::Text, [10.0, 160.0, 110.0, 180.0]);
    assert_eq!(p.tab_order_by(0, TabOrder::Rows), [tall, high, low, under]);
}

#[test]
fn radio_buttons_are_drawn_round_and_checkboxes_square() {
    let mut p = page();
    let r = add(&mut p, NewField::Radio, [10.0, 10.0, 24.0, 24.0]);
    let c = add(&mut p, NewField::Checkbox, [30.0, 10.0, 44.0, 24.0]);
    for state in ["Choice1", "Off"] {
        let (_, ops, _) = drawing(&p, r, Some(state));
        assert!(ops.iter().any(|o| o == "c"), "{state}: {ops:?}");
        assert!(!ops.iter().any(|o| o == "re"), "{state}: {ops:?}");
    }
    for state in ["Yes", "Off"] {
        let (_, ops, _) = drawing(&p, c, Some(state));
        assert!(ops.iter().any(|o| o == "re"), "{state}: {ops:?}");
    }
    // The chosen button's dot, round too, drawn in its text colour.
    let (_, on, _) = drawing(&p, r, Some("Choice1"));
    let (_, off, _) = drawing(&p, r, Some("Off"));
    let fills = |ops: &[String]| ops.iter().filter(|o| *o == "f").count();
    assert_eq!(fills(&on), fills(&off) + 1);
}

/// Two pages: on the first, Text1 holding "Hello" and Checkbox1 ticked; on the second,
/// Text2 holding "Second".
fn filled() -> Pdf {
    let mut p = page();
    p.insert_blank(1, 300.0, 200.0).unwrap();
    add(&mut p, NewField::Text, [10.0, 10.0, 110.0, 30.0]);
    add(&mut p, NewField::Checkbox, [10.0, 40.0, 24.0, 54.0]);
    (p.add_form_field(1, NewField::Text, [10.0, 10.0, 110.0, 30.0], None)).unwrap();
    let text = |s: &str| FieldValue::Text(s.into());
    p.set_field("Text1", text("Hello")).unwrap();
    p.set_field("Checkbox1", FieldValue::Check(true)).unwrap();
    p.set_field("Text2", text("Second")).unwrap();
    p
}

#[test]
fn fields_made_are_flattened_redacted_cleared_and_removed_with_their_pages() {
    let mut p = filled();
    p.flatten_form(None).unwrap();
    let saved = Saved::of(&mut p);
    assert!(saved.fields().is_empty());
    saved.assert_kept(&["Hello", "Second"]);
    assert!(names(&Pdf::from_bytes(&saved.bytes, None).unwrap()).is_empty());

    let mut p = filled();
    p.redact(&[(0, [5.0, 5.0, 115.0, 35.0])]).unwrap();
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Hello"]);
    saved.assert_kept(&["Second"]);
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(names(&back), ["Checkbox1", "Text2"]);

    let mut p = filled();
    p.remove_hidden(&[Hidden::FormValues]).unwrap();
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Hello", "Second"]);
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(names(&back), ["Text1", "Checkbox1", "Text2"]);
    assert_eq!(field(&back, "Checkbox1").value, FieldValue::Check(false));

    let mut p = filled();
    p.delete_pages(&[1]).unwrap();
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["Second"]);
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(names(&back), ["Text1", "Checkbox1"]);
}

/// Fields made in LimarePDF are read by qpdf as LimarePDF reads them, filled in and after a
/// field was renamed into another, moved, a radio button joined another group and a widget
/// was deleted.
#[test]
#[ignore = "runs qpdf"]
fn cross_check_made_fields_with_qpdf() {
    let mut p = filled();
    let r1 = add(&mut p, NewField::Radio, [150.0, 10.0, 164.0, 24.0]);
    let second = [170.0, 10.0, 184.0, 24.0];
    (p.add_form_field(0, NewField::Radio, second, Some("Group1"))).unwrap();
    let r3 = add(&mut p, NewField::Radio, [190.0, 10.0, 204.0, 24.0]);
    let d = add(&mut p, NewField::Dropdown, [150.0, 40.0, 250.0, 60.0]);
    let options = [("ca", "Canada"), ("us", "United States")];
    change(&mut p, d, |f| {
        f.kind = KindProperties::Dropdown {
            options: options.map(|(e, t)| (e.into(), t.into())).to_vec(),
            editable: false,
            spelling: true,
        }
    })
    .unwrap();
    let t1 = widget_of(&p, "Text1");
    change(&mut p, t1, |f| f.name = "Personal.Name".into()).unwrap();
    let to = [10.0, 100.0, 150.0, 130.0];
    p.move_form_field(0, t1, to).unwrap();
    // Its Choice1 is taken there, so it comes as Choice3.
    change(&mut p, r3, |f| f.name = "Group1".into()).unwrap();
    p.delete_form_field(r1).unwrap();
    p.set_field("Group1", FieldValue::Choice(vec!["Choice3".into()]))
        .unwrap();
    p.set_field("Dropdown1", FieldValue::Choice(vec!["us".into()]))
        .unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let mut got = tools::qpdf_fields(&bytes);
    got.sort();
    let want = [
        ("Checkbox1", "/Btn", "/Yes", 1),
        ("Dropdown1", "/Ch", "us", 1),
        ("Group1", "/Btn", "/Choice3", 1),
        ("Group1", "/Btn", "/Choice3", 1),
        ("Personal.Name", "/Tx", "Hello", 1),
        ("Text2", "/Tx", "Second", 2),
    ];
    let want: Vec<(String, String, String, i64)> = (want.iter())
        .map(|&(n, t, v, pg)| (n.into(), t.into(), v.into(), pg))
        .collect();
    assert_eq!(got, want);
}

/// Poppler draws fields made in LimarePDF where they are, filled in: a text field's value,
/// a ticked checkbox's mark and a chosen radio button's dot.
#[test]
#[ignore = "runs pdftoppm"]
fn cross_check_made_fields_with_poppler() {
    let mut p = filled();
    add(&mut p, NewField::Radio, [150.0, 10.0, 170.0, 30.0]);
    p.set_field("Group1", FieldValue::Choice(vec!["Choice1".into()]))
        .unwrap();
    let blank = {
        let mut q = page();
        tools::pdftoppm(&q.to_bytes().unwrap())
    };
    let img = tools::pdftoppm(&Saved::of(&mut p).bytes);
    let dark_in = |b: [usize; 4]| {
        let mut n = 0;
        for y in b[1]..b[3] {
            for x in b[0]..b[2] {
                let i = 3 * (y * img.width + x);
                n += usize::from(img.rgb[i..i + 3].iter().all(|&c| c < 128));
            }
        }
        n
    };
    assert_eq!((img.width, img.height), (blank.width, blank.height));
    for (what, b) in [
        ("the text", [10, 10, 110, 30]),
        ("the check mark", [12, 42, 22, 52]),
        ("the dot", [154, 14, 166, 26]),
    ] {
        assert!(dark_in(b) > 5, "{what} isn't drawn");
    }
    // Nothing outside the fields.
    assert_eq!(dark_in([0, 60, 300, 200]), 0);
}

/// Opt-in, a count for #231's stage 3: in the fetched samples' forms, the pages of two fields
/// or more whose tab order isn't row by row, top to bottom (Tab went that way before it
/// followed each page's order), and the pages that ask for an order (`/Tabs`). Not pass or
/// fail, but every page's order is read whole. `TAB_ORDERS_ONLY=name` for some.
#[test]
#[ignore = "needs the fetched samples: sh tools/fetch-render-samples.sh"]
fn tab_orders_on_the_corpus() {
    use std::collections::{BTreeMap, HashSet};
    let only = std::env::var("TAB_ORDERS_ONLY").unwrap_or_default();
    let samples: Vec<_> = (common::corpus::samples(&only).into_iter())
        .filter(|s| s.path().exists())
        .collect();
    assert!(
        !samples.is_empty(),
        "no samples: run sh tools/fetch-render-samples.sh"
    );
    let (mut forms, mut pages, mut differ, mut differ_forms) = (0, 0, 0, 0);
    let mut asked: BTreeMap<String, usize> = BTreeMap::new();
    for s in &samples {
        // Named first, so a file that ends the process is known.
        eprintln!("{}", s.name);
        let bytes = std::fs::read(s.path()).unwrap();
        let Ok(p) = Pdf::from_bytes(&bytes, s.password.as_deref()) else {
            continue;
        };
        let fields = p.form_fields();
        let with: HashSet<usize> = (fields.iter())
            .flat_map(|f| f.widgets.iter().map(|w| w.page))
            .collect();
        if with.is_empty() {
            continue;
        }
        forms += 1;
        let mut this_differs = false;
        for &page in &with {
            let order = p.tab_order(page);
            if order.len() < 2 {
                continue;
            }
            pages += 1;
            let tabs = (p.doc.get_dictionary(p.page_ids()[page]).ok())
                .and_then(|d| d.get(b"Tabs").ok())
                .and_then(|o| o.as_name().ok())
                .map(|n| String::from_utf8_lossy(n).into_owned());
            if let Some(t) = tabs {
                *asked.entry(t).or_default() += 1;
            }
            if order != p.tab_order_by(page, TabOrder::Rows) {
                differ += 1;
                this_differs = true;
                eprintln!("  page {}: not row by row", page + 1);
            }
        }
        differ_forms += usize::from(this_differs);
    }
    eprintln!(
        "{} samples, {forms} with fields; {pages} pages of two fields or more, {differ} of them \
         (in {differ_forms} forms) not row by row; pages asking for an order: {asked:?}",
        samples.len()
    );
}

#[test]
fn a_document_holds_no_new_field_without_a_page() {
    let mut p = page();
    let before = state(&p);
    assert!(p
        .add_form_field(3, NewField::Text, [10.0, 10.0, 110.0, 30.0], None)
        .is_err());
    // A box with no room.
    assert!(p
        .add_form_field(0, NewField::Text, [10.0, 10.0, 10.0, 30.0], None)
        .is_err());
    assert!(before == state(&p));
}
