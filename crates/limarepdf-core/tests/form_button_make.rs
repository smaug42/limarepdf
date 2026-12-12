//! Making push buttons (#401's stage 2): a button made with its label, look and pressed look;
//! its label and look changed and drawn again; its actions written as standard actions and
//! read back as a click runs them, those read from the file kept as they were until changed;
//! what a button can't have refused with nothing changed; a button showing a picture keeping
//! its look. Saved and read again, and as qpdf and Poppler read it.

use crate::common;

use common::saved::{tools, Saved};
use limarepdf_core::{
    BorderStyle, ButtonAction, ButtonStep, FieldFont, FieldKind, FieldProperties, KindProperties,
    NewField, Pdf, ResetFields, Sending, Sent, ShowHide, Unfollowed,
};
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream, StringFormat};
use std::collections::BTreeMap;

type Id = (u32, u16);

/// A document of `n` pages, 300 by 200 points.
fn pages(n: usize) -> Pdf {
    let mut p = Pdf::new();
    for i in 0..n {
        p.insert_blank(i, 300.0, 200.0).unwrap();
    }
    p
}

fn text(s: &str) -> Object {
    Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
}

fn button(p: &mut Pdf, rect: [f32; 4]) -> Id {
    p.add_form_field(0, NewField::Button, rect, None).unwrap()
}

fn dict(p: &Pdf, id: Id) -> &Dictionary {
    p.doc.get_dictionary(id).unwrap()
}

fn props(p: &Pdf, id: Id) -> FieldProperties {
    p.field_properties(id).unwrap()
}

/// The first widget of the field `name`.
fn widget_of(p: &Pdf, name: &str) -> Id {
    let f = p.form_fields().into_iter().find(|f| f.name == name);
    f.unwrap_or_else(|| panic!("no {name}")).widgets[0].id
}

/// The button's label, its actions and whether it shows a picture, as its properties hold
/// them.
fn own(p: &Pdf, id: Id) -> (String, Vec<ButtonStep>, bool) {
    match props(p, id).kind {
        KindProperties::Button {
            label,
            actions,
            picture,
        } => (label, actions, picture),
        k => panic!("not a button: {k:?}"),
    }
}

/// What the button's properties say its actions do.
fn does(p: &Pdf, id: Id) -> Vec<ButtonAction> {
    own(p, id).1.iter().map(|s| s.does().clone()).collect()
}

/// What a click on the button does, as the app reads it.
fn clicked(p: &Pdf, id: Id) -> Vec<ButtonAction> {
    let fields = p.form_fields();
    let w = fields.iter().flat_map(|f| &f.widgets).find(|w| w.id == id);
    p.button_actions(w.unwrap())
}

fn change(p: &mut Pdf, id: Id, f: impl FnOnce(&mut FieldProperties)) -> limarepdf_core::Result<()> {
    let mut props = p.field_properties(id).unwrap();
    f(&mut props);
    p.set_field_properties(id, &props)
}

fn set_label(p: &mut Pdf, id: Id, to: &str) -> limarepdf_core::Result<()> {
    change(p, id, |f| match &mut f.kind {
        KindProperties::Button { label, .. } => *label = to.into(),
        k => panic!("{k:?}"),
    })
}

/// Gives the button the actions `steps`.
fn set_actions(p: &mut Pdf, id: Id, steps: Vec<ButtonStep>) -> limarepdf_core::Result<()> {
    change(p, id, |f| match &mut f.kind {
        KindProperties::Button { actions, .. } => *actions = steps,
        k => panic!("{k:?}"),
    })
}

fn new(a: ButtonAction) -> ButtonStep {
    ButtonStep::new(a)
}

fn names(n: &[&str]) -> Vec<String> {
    n.iter().map(|s| s.to_string()).collect()
}

/// The widget's appearance `which` (`N` as it is, `D` pressed): its box, and its content's
/// operations.
fn drawing(p: &Pdf, id: Id, which: &[u8]) -> ([f32; 4], Vec<Operation>) {
    let ap = dict(p, id).get(b"AP").unwrap();
    let ap = p.doc.dereference(ap).unwrap().1.as_dict().unwrap();
    let s = ap.get(which).unwrap();
    let s = p.doc.dereference(s).unwrap().1.as_stream().unwrap();
    let bbox = s.dict.get(b"BBox").unwrap().as_array().unwrap();
    let bbox: Vec<f32> = bbox.iter().map(|o| o.as_float().unwrap()).collect();
    let content = s
        .decompressed_content()
        .unwrap_or_else(|_| s.content.clone());
    let ops = Content::decode(&content).unwrap().operations;
    (bbox.try_into().unwrap(), ops)
}

/// The strings an appearance shows.
fn shown(ops: &[Operation]) -> Vec<Vec<u8>> {
    (ops.iter().filter(|o| o.operator == "Tj"))
        .map(|o| o.operands[0].as_str().unwrap().to_vec())
        .collect()
}

/// The first fill colour an appearance sets: its background's.
fn fill(ops: &[Operation]) -> Vec<f32> {
    let o = ops
        .iter()
        .find(|o| ["g", "rg", "k"].contains(&o.operator.as_str()));
    let o = o.expect("no fill colour");
    o.operands.iter().map(|x| x.as_float().unwrap()).collect()
}

/// An appearance's text size and where its first line starts.
fn set_at(ops: &[Operation]) -> (f32, f32) {
    let size = ops.iter().find(|o| o.operator == "Tf").unwrap().operands[1].as_float();
    let x = ops.iter().find(|o| o.operator == "Tm").unwrap().operands[4].as_float();
    (size.unwrap(), x.unwrap())
}

/// The button's own action and those it chains, in order, each without its `/Next`.
fn chain(p: &Pdf, id: Id) -> Vec<Dictionary> {
    let mut out = Vec::new();
    let mut at = dict(p, id).get(b"A").ok().cloned();
    while let Some(o) = at {
        let mut d = p.doc.dereference(&o).unwrap().1.as_dict().unwrap().clone();
        at = d.remove(b"Next");
        out.push(d);
    }
    out
}

fn named(n: &str) -> Dictionary {
    dictionary! { "S" => "Named", "N" => n }
}

fn reopened(p: &mut Pdf) -> Pdf {
    Pdf::from_bytes(&Saved::of(p).bytes, None).unwrap()
}

fn state(p: &Pdf) -> (BTreeMap<ObjectId, Object>, Dictionary) {
    (p.doc.objects.clone(), p.doc.trailer.clone())
}

#[test]
fn a_button_is_made_with_its_label_and_a_pressed_look() {
    let mut p = pages(1);
    let b = button(&mut p, [10.0, 10.0, 82.0, 34.0]);
    let fields = p.form_fields();
    assert_eq!(fields.len(), 1);
    assert_eq!(
        (fields[0].name.as_str(), &fields[0].kind),
        ("Button1", &FieldKind::Button)
    );
    let w = &fields[0].widgets[0];
    assert!(w.on_screen() && w.prints());
    // A push button (`/Ff` bit 17), shown pressed while it is (`/H /P`).
    assert_eq!(dict(&p, b).get(b"Ff").unwrap().as_i64().unwrap(), 1 << 16);
    assert_eq!(dict(&p, b).get(b"H").unwrap().as_name().unwrap(), b"P");
    assert_eq!(own(&p, b), ("Button".into(), Vec::new(), false));
    let look = props(&p, b).look;
    assert_eq!(
        (look.border_color, look.fill_color),
        (Some([0.0; 3]), Some([0.85; 3]))
    );
    assert_eq!(
        (look.border_width, look.border_style),
        (1.0, BorderStyle::Solid)
    );
    assert_eq!(
        (look.font, look.size, look.text_color),
        (FieldFont::Helvetica, 0.0, [0.0; 3])
    );

    // Its label in the middle of its box, on its background; pressed, the same on a darker
    // one.
    let (bbox, normal) = drawing(&p, b, b"N");
    assert_eq!(bbox, [0.0, 0.0, 72.0, 24.0]);
    assert_eq!(shown(&normal), [b"Button".to_vec()]);
    let (size, x) = set_at(&normal);
    // "Button" is 2.891 em wide in Helvetica.
    assert!(
        (x + 2.891 * size / 2.0 - 36.0).abs() < 0.05,
        "{x} at {size}"
    );
    let (_, down) = drawing(&p, b, b"D");
    assert_eq!(shown(&down), [b"Button".to_vec()]);
    assert_eq!(fill(&normal), [0.85]);
    let pressed = fill(&down);
    assert!(pressed.iter().all(|&c| c < 0.8), "{pressed:?}");

    // The next is Button2; saved and read again, both are as they were.
    button(&mut p, [100.0, 10.0, 172.0, 34.0]);
    let all: Vec<String> = p.form_fields().into_iter().map(|f| f.name).collect();
    assert_eq!(all, ["Button1", "Button2"]);
    let back = reopened(&mut p);
    assert_eq!(back.form_fields(), p.form_fields());
    let b1 = widget_of(&back, "Button1");
    assert_eq!(own(&back, b1), own(&p, b));
}

#[test]
fn a_buttons_label_and_look_are_changed_and_it_is_drawn_again() {
    let mut p = pages(1);
    let b = button(&mut p, [10.0, 10.0, 82.0, 34.0]);
    set_label(&mut p, b, "Réinitialiser").unwrap();
    change(&mut p, b, |f| {
        f.look.fill_color = Some([0.0, 0.4, 0.8]);
        f.look.text_color = [1.0; 3];
        f.look.font = FieldFont::Times;
        f.look.size = 9.0;
    })
    .unwrap();
    assert_eq!(own(&p, b).0, "Réinitialiser");
    let look = props(&p, b).look;
    assert_eq!(
        (look.font, look.size, look.text_color, look.fill_color),
        (FieldFont::Times, 9.0, [1.0; 3], Some([0.0, 0.4, 0.8]))
    );
    let (_, normal) = drawing(&p, b, b"N");
    assert_eq!(shown(&normal), [b"R\xe9initialiser".to_vec()]);
    assert_eq!(set_at(&normal).0, 9.0);
    assert_eq!(fill(&normal), [0.0, 0.4, 0.8]);
    let (_, down) = drawing(&p, b, b"D");
    let pressed = fill(&down);
    assert_eq!(pressed.len(), 3);
    assert!(pressed[1] < 0.4 && pressed[2] < 0.8, "{pressed:?}");

    // Resized, it is drawn again at its new size.
    p.move_form_field(0, b, [10.0, 10.0, 130.0, 50.0]).unwrap();
    assert_eq!(drawing(&p, b, b"N").0, [0.0, 0.0, 120.0, 40.0]);
    assert_eq!(drawing(&p, b, b"D").0, [0.0, 0.0, 120.0, 40.0]);

    // Without a label: only its background and border.
    set_label(&mut p, b, "").unwrap();
    assert_eq!(own(&p, b).0, "");
    assert!(shown(&drawing(&p, b, b"N").1).iter().all(Vec::is_empty));

    let back = reopened(&mut p);
    assert_eq!(props(&back, widget_of(&back, "Button1")), props(&p, b));
}

#[test]
fn a_buttons_actions_are_written_as_standard_actions_and_read_back() {
    let mut p = pages(3);
    let t = (p.add_form_field(0, NewField::Text, [10.0, 50.0, 110.0, 70.0], None)).unwrap();
    let b = button(&mut p, [10.0, 10.0, 82.0, 34.0]);
    let all = vec![
        ButtonAction::Reset(ResetFields::Only(names(&["Text1"]))),
        ButtonAction::ShowHide(ShowHide {
            hide: true,
            fields: names(&["Text1"]),
            annots: Vec::new(),
        }),
        ButtonAction::Page(2),
        ButtonAction::Uri("example.com/a b".into()),
        ButtonAction::Print,
        ButtonAction::SaveAs,
        ButtonAction::Import("data.fdf".into()),
        ButtonAction::Reset(ResetFields::AllBut(names(&["Text1"]))),
        ButtonAction::ShowHide(ShowHide {
            hide: false,
            fields: names(&["Text1"]),
            annots: vec![t],
        }),
        ButtonAction::Reset(ResetFields::All),
    ];
    set_actions(&mut p, b, all.iter().cloned().map(new).collect()).unwrap();
    // A web address as a link is written: in full.
    let mut want = all.clone();
    want[3] = ButtonAction::Uri("https://example.com/a%20b".into());
    assert_eq!(clicked(&p, b), want);
    assert_eq!(does(&p, b), want);
    // As standard actions: the button's own, each chaining the next.
    let kinds: Vec<Vec<u8>> = (chain(&p, b).iter())
        .map(|d| d.get(b"S").unwrap().as_name().unwrap().to_vec())
        .collect();
    let kinds: Vec<&[u8]> = kinds.iter().map(Vec::as_slice).collect();
    let want_kinds: [&[u8]; 10] = [
        b"ResetForm",
        b"Hide",
        b"GoTo",
        b"URI",
        b"Named",
        b"Named",
        b"ImportData",
        b"ResetForm",
        b"Hide",
        b"ResetForm",
    ];
    assert_eq!(kinds, want_kinds);
    assert!(!dict(&p, b).has(b"AA"));

    // Saved and read again.
    let back = reopened(&mut p);
    assert_eq!(clicked(&back, widget_of(&back, "Button1")), want);

    // Moved about, and one taken away.
    let mut steps = own(&p, b).1;
    steps.swap(0, 2);
    steps.remove(1);
    set_actions(&mut p, b, steps).unwrap();
    let mut moved = want.clone();
    moved.swap(0, 2);
    moved.remove(1);
    assert_eq!(clicked(&p, b), moved);

    // None: the button does nothing.
    set_actions(&mut p, b, Vec::new()).unwrap();
    assert!(clicked(&p, b).is_empty());
    assert!(!dict(&p, b).has(b"A"));
}

#[test]
fn actions_from_the_file_are_kept_as_they_were_until_changed() {
    let mut p = pages(3);
    let page2 = p.page_ids()[1];
    let script = dictionary! { "S" => "JavaScript", "JS" => text("app.alert('hi');") };
    let send = dictionary! {
        "S" => "SubmitForm", "F" => text("mailto:forms@example.com"), "Flags" => 256,
    };
    let place = vec![page2.into(), "XYZ".into(), 0.into(), 100.into(), 2.into()];
    let go = dictionary! { "S" => "GoTo", "D" => place };
    let enter = dictionary! { "S" => "JavaScript", "JS" => text("entered();") };
    let b = button(&mut p, [10.0, 10.0, 82.0, 34.0]);
    let mut with_next = go.clone();
    with_next.set("Next", send.clone());
    let w = p.doc.get_dictionary_mut(b).unwrap();
    w.set("A", with_next);
    w.set(
        "AA",
        dictionary! { "D" => script.clone(), "E" => enter.clone() },
    );
    let sending = Sending {
        to: "mailto:forms@example.com".into(),
        what: Sent::Pdf,
    };
    let want = vec![
        ButtonAction::Unfollowed(Unfollowed::Script),
        ButtonAction::Page(1),
        ButtonAction::Send(sending),
    ];
    assert_eq!(does(&p, b), want);
    // Only what LimarePDF makes can be changed.
    let mut steps = own(&p, b).1;
    assert!(steps[0].does_mut().is_none() && steps[2].does_mut().is_none());
    assert!(steps[1].does_mut().is_some());

    // The label changed: the actions stay as they were.
    let actions = |p: &Pdf| {
        let d = dict(p, b);
        (d.get(b"A").ok().cloned(), d.get(b"AA").ok().cloned())
    };
    let was = actions(&p);
    set_label(&mut p, b, "Send").unwrap();
    assert_eq!(actions(&p), was);

    // Moved: each written as it was, the mouse-down script now among the button's own;
    // what entering the button runs stays.
    steps.swap(0, 1);
    set_actions(&mut p, b, steps.clone()).unwrap();
    assert_eq!(chain(&p, b), [go.clone(), script.clone(), send.clone()]);
    assert_eq!(
        does(&p, b),
        [&want[1], &want[0], &want[2]].map(Clone::clone)
    );
    let aa = dict(&p, b).get(b"AA").unwrap();
    let aa = p.doc.dereference(aa).unwrap().1.as_dict().unwrap();
    assert_eq!(aa.len(), 1);
    assert_eq!(aa.get(b"E").unwrap().as_dict().unwrap(), &enter);

    // The page changed: it goes to that page's top; the others stay as they were.
    let mut steps = own(&p, b).1;
    *steps[0].does_mut().unwrap() = ButtonAction::Page(2);
    set_actions(&mut p, b, steps).unwrap();
    let written = chain(&p, b);
    assert_eq!(written[0].get(b"S").unwrap().as_name().unwrap(), b"GoTo");
    let d = written[0].get(b"D").unwrap().as_array().unwrap();
    assert_eq!(d[0], p.page_ids()[2].into());
    assert_eq!(written[1..], [script, send]);
    assert_eq!(clicked(&p, b)[0], ButtonAction::Page(2));
}

/// A click runs `/AA /U` only when the button has no `/A`: written again, those actions
/// become the button's own; otherwise `/AA /U` never ran, and stays as it was.
#[test]
fn mouse_up_actions_go_only_when_a_click_ran_them() {
    let mut p = pages(1);
    let b = button(&mut p, [10.0, 10.0, 82.0, 34.0]);
    let up = dictionary! { "U" => named("Print") };
    p.doc.get_dictionary_mut(b).unwrap().set("AA", up);
    assert_eq!(clicked(&p, b), [ButtonAction::Print]);
    let mut steps = own(&p, b).1;
    steps.push(new(ButtonAction::SaveAs));
    set_actions(&mut p, b, steps).unwrap();
    assert_eq!(clicked(&p, b), [ButtonAction::Print, ButtonAction::SaveAs]);
    assert!(!dict(&p, b).has(b"AA"));

    let c = button(&mut p, [100.0, 10.0, 172.0, 34.0]);
    let w = p.doc.get_dictionary_mut(c).unwrap();
    w.set("A", named("Print"));
    w.set("AA", dictionary! { "U" => named("SaveAs") });
    assert_eq!(clicked(&p, c), [ButtonAction::Print]);
    let reset = ButtonAction::Reset(ResetFields::All);
    set_actions(&mut p, c, vec![new(reset.clone())]).unwrap();
    assert_eq!(clicked(&p, c), [reset]);
    let aa = dict(&p, c).get(b"AA").unwrap().as_dict().unwrap();
    assert_eq!(aa.get(b"U").unwrap().as_dict().unwrap(), &named("SaveAs"));
}

/// What getting the keyboard runs is the click's first (#426): written again, it becomes
/// the button's own, so Tab reaching the button no longer runs it; what entering the button
/// runs stays.
#[test]
fn actions_on_getting_the_keyboard_become_the_clicks_own() {
    let mut p = pages(1);
    let b = button(&mut p, [10.0, 10.0, 82.0, 34.0]);
    let aa = dictionary! { "Fo" => named("Print"), "E" => named("SaveAs") };
    p.doc.get_dictionary_mut(b).unwrap().set("AA", aa);
    assert_eq!(clicked(&p, b), [ButtonAction::Print]);
    let mut steps = own(&p, b).1;
    steps.push(new(ButtonAction::SaveAs));
    set_actions(&mut p, b, steps).unwrap();
    assert_eq!(clicked(&p, b), [ButtonAction::Print, ButtonAction::SaveAs]);
    assert_eq!(chain(&p, b), [named("Print"), named("SaveAs")]);
    let aa = dict(&p, b).get(b"AA").unwrap();
    let aa = p.doc.dereference(aa).unwrap().1.as_dict().unwrap();
    assert_eq!(aa.len(), 1);
    assert_eq!(aa.get(b"E").unwrap().as_dict().unwrap(), &named("SaveAs"));
}

#[test]
fn what_a_button_cant_have_is_refused_with_nothing_changed() {
    let mut p = pages(2);
    let b = button(&mut p, [10.0, 10.0, 82.0, 34.0]);
    let before = state(&p);
    let sending = Sending {
        to: "mailto:forms@example.com".into(),
        what: Sent::Pdf,
    };
    for bad in [
        ButtonAction::Uri("ftp://example.com".into()),
        ButtonAction::Uri(" ".into()),
        ButtonAction::Page(2),
        // Made only by the file: LimarePDF keeps these, never makes them.
        ButtonAction::Send(sending),
        ButtonAction::Unfollowed(Unfollowed::Script),
    ] {
        let steps = vec![new(ButtonAction::Print), new(bad.clone())];
        assert!(set_actions(&mut p, b, steps).is_err(), "{bad:?}");
    }
    let picture = |f: &mut FieldProperties| {
        if let KindProperties::Button { picture, .. } = &mut f.kind {
            *picture = true;
        }
    };
    assert!(change(&mut p, b, picture).is_err());
    let arial = FieldFont::Other("Arial".into());
    assert!(change(&mut p, b, |f| f.look.font = arial).is_err());
    assert!(before == state(&p));
}

#[test]
fn a_button_showing_a_picture_keeps_its_look() {
    let mut p = pages(1);
    let b = button(&mut p, [10.0, 10.0, 82.0, 34.0]);
    // An icon, as Acrobat gives a button a picture.
    let form = dictionary! {
        "Type" => "XObject", "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), 10.into(), 10.into()],
    };
    let icon = p
        .doc
        .add_object(Stream::new(form, b"0 0 10 10 re f".to_vec()));
    let mut mk = dict(&p, b).get(b"MK").unwrap().as_dict().unwrap().clone();
    mk.set("I", icon);
    p.doc.get_dictionary_mut(b).unwrap().set("MK", mk);
    assert!(own(&p, b).2);
    let ap = dict(&p, b).get(b"AP").unwrap().clone();
    let before = state(&p);
    assert!(change(&mut p, b, |f| f.look.fill_color = None).is_err());
    assert!(set_label(&mut p, b, "Other").is_err());
    assert!(before == state(&p));
    // Moved and resized, its drawing is kept: readers fit it to its new box.
    p.move_form_field(0, b, [10.0, 10.0, 130.0, 50.0]).unwrap();
    assert_eq!(dict(&p, b).get(b"AP").unwrap(), &ap);
    // Its actions still change.
    set_actions(&mut p, b, vec![new(ButtonAction::Print)]).unwrap();
    assert_eq!(clicked(&p, b), [ButtonAction::Print]);

    // A picture in its drawing counts as one too.
    let c = button(&mut p, [100.0, 10.0, 172.0, 34.0]);
    assert!(!own(&p, c).2);
    let n = (dict(&p, c).get(b"AP").unwrap().as_dict().unwrap().get(b"N"))
        .unwrap()
        .as_reference()
        .unwrap();
    let s = p.doc.get_object_mut(n).unwrap().as_stream_mut().unwrap();
    let pictures = dictionary! { "Im0" => icon };
    s.dict
        .set("Resources", dictionary! { "XObject" => pictures });
    assert!(own(&p, c).2);
}

/// qpdf reads a button made in LimarePDF as a push button, its actions as written; Poppler
/// draws its label on its background.
#[test]
#[ignore = "runs qpdf and pdftoppm"]
fn cross_check_made_buttons_with_qpdf_and_poppler() {
    let mut p = pages(2);
    let b = button(&mut p, [10.0, 10.0, 110.0, 40.0]);
    let steps = vec![
        new(ButtonAction::Reset(ResetFields::All)),
        new(ButtonAction::Page(1)),
        new(ButtonAction::Uri("https://example.com/".into())),
    ];
    set_actions(&mut p, b, steps).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let fields = tools::qpdf_fields(&bytes);
    let got: Vec<(&str, &str, i64)> = (fields.iter())
        .map(|(n, k, _, page)| (n.as_str(), k.as_str(), *page))
        .collect();
    assert_eq!(got, [("Button1", "/Btn", 1)]);
    let checked = tools::run("qpdf", &["--check", "{}"], &bytes);
    assert!(
        checked.contains("No syntax or stream encoding errors"),
        "{checked}"
    );
    // qpdf's own reading of the widget: its first action and the two it chains.
    let json = tools::run("qpdf", &["--json=2", "--json-key=qpdf", "{}"], &bytes);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    let objects = &json["qpdf"][1];
    let object = |r: &serde_json::Value| -> serde_json::Value {
        let r = r.as_str().unwrap().replace(" R", "");
        objects[format!("obj:{r} R")]["value"].clone()
    };
    let w = object(&serde_json::Value::String(format!("{} {} R", b.0, b.1)));
    let mut kinds = Vec::new();
    let mut at = Some(w["/A"].clone());
    while let Some(r) = at.filter(|r| !r.is_null()) {
        let a = object(&r);
        kinds.push(a["/S"].as_str().unwrap().to_string());
        at = Some(a["/Next"].clone());
    }
    assert_eq!(kinds, ["/ResetForm", "/GoTo", "/URI"]);

    let img = tools::pdftoppm(&bytes);
    let count = |b: [usize; 4], f: &dyn Fn(&[u8]) -> bool| {
        let mut n = 0;
        for y in b[1]..b[3] {
            for x in b[0]..b[2] {
                let i = 3 * (y * img.width + x);
                n += usize::from(f(&img.rgb[i..i + 3]));
            }
        }
        n
    };
    let dark = |c: &[u8]| c.iter().all(|&c| c < 100);
    let grey = |c: &[u8]| c.iter().all(|&c| (200..235).contains(&c));
    // The label, inside the border; the background round it.
    assert!(count([14, 14, 106, 36], &dark) > 20, "no label");
    assert!(count([12, 12, 108, 38], &grey) > 1000, "no background");
    // Nothing outside the button.
    assert_eq!(count([0, 60, 300, 200], &dark), 0);
}

/// A button's properties are read and written back on a copy for the readers fuzz target:
/// the label and actions of a button another app made, changed.
#[test]
fn a_buttons_properties_from_another_app_are_written_back() {
    let mut p = pages(1);
    let b = button(&mut p, [10.0, 10.0, 82.0, 34.0]);
    let script = dictionary! { "S" => "JavaScript", "JS" => text("go();") };
    p.doc.get_dictionary_mut(b).unwrap().set("A", script);
    common::seeds::pdf(&p);
    let mut props = props(&p, b);
    if let KindProperties::Button { label, actions, .. } = &mut props.kind {
        label.push('!');
        actions.push(new(ButtonAction::Print));
    }
    p.set_field_properties(b, &props).unwrap();
    assert_eq!(own(&p, b).0, "Button!");
    let want = [
        ButtonAction::Unfollowed(Unfollowed::Script),
        ButtonAction::Print,
    ];
    assert_eq!(clicked(&p, b), want);
}
