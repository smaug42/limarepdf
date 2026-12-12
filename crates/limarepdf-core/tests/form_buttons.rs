//! What push buttons do (#401): their actions read in the order a click runs them, and the
//! changes to the form some of them make (resets, showing and hiding fields), saved.

use crate::common;

use common::saved::Saved;
use limarepdf_core::{
    ButtonAction, FieldValue, Pdf, ResetFields, Sending, Sent, ShowHide, Unfollowed, Widget,
    MAX_BUTTON_ACTIONS,
};
use lopdf::{dictionary, Dictionary, Object, ObjectId, StringFormat};

fn text(s: &str) -> Object {
    Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
}

fn rect(y: f32) -> Object {
    vec![10.into(), y.into(), 110.into(), (y + 20.0).into()].into()
}

/// A field that is its own widget on page `page`, shown and printed, from `d`.
fn widget(p: &mut Pdf, page: usize, y: f32, mut d: Dictionary) -> ObjectId {
    d.set("Type", "Annot");
    d.set("Subtype", "Widget");
    d.set("F", 4);
    d.set("Rect", rect(y));
    let id = p.doc.add_object(d);
    let pg = p.page_ids()[page];
    let page = p.doc.get_dictionary_mut(pg).unwrap();
    match page.get_mut(b"Annots") {
        Ok(Object::Array(a)) => a.push(id.into()),
        _ => page.set("Annots", vec![Object::from(id)]),
    }
    id
}

/// A three-page document whose form lists `fields`.
fn form(fields: &[ObjectId]) -> Pdf {
    let mut p = Pdf::new();
    for i in 0..3 {
        p.insert_blank(i, 300.0, 300.0).unwrap();
    }
    set_fields(&mut p, fields);
    p
}

fn set_fields(p: &mut Pdf, fields: &[ObjectId]) {
    let refs: Vec<Object> = fields.iter().map(|&id| id.into()).collect();
    let helv = dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    };
    let helv = p.doc.add_object(helv);
    let form = dictionary! {
        "Fields" => refs,
        "DA" => text("/Helv 0 Tf 0 g"),
        "DR" => dictionary! { "Font" => dictionary! { "Helv" => helv } },
    };
    let form = p.doc.add_object(form);
    p.doc.catalog_mut().unwrap().set("AcroForm", form);
}

fn button(name: &str) -> Dictionary {
    dictionary! { "FT" => "Btn", "Ff" => 1 << 16, "T" => text(name) }
}

fn tx(name: &str) -> Dictionary {
    dictionary! { "FT" => "Tx", "T" => text(name) }
}

/// The widget of the field `name`, as the form reads it.
fn widget_of(p: &Pdf, name: &str) -> Widget {
    let f = p.form_fields().into_iter().find(|f| f.name == name);
    f.unwrap_or_else(|| panic!("no field {name}")).widgets[0].clone()
}

fn actions(p: &Pdf, name: &str) -> Vec<ButtonAction> {
    p.button_actions(&widget_of(p, name))
}

/// A document of 3 pages with one button on its second page doing `action` (its `/A`).
fn one(action: Dictionary) -> Vec<ButtonAction> {
    let mut p = form(&[]);
    let mut d = button("b");
    d.set("A", action);
    let b = widget(&mut p, 1, 10.0, d);
    set_fields(&mut p, &[b]);
    common::seeds::pdf(&p);
    actions(&p, "b")
}

fn named(n: &str) -> Dictionary {
    dictionary! { "S" => "Named", "N" => n }
}

fn reset(fields: Option<Vec<Object>>, flags: i64) -> Dictionary {
    let mut d = dictionary! { "S" => "ResetForm", "Flags" => flags };
    if let Some(f) = fields {
        d.set("Fields", f);
    }
    d
}

fn sends(to: Object, flags: i64) -> Vec<ButtonAction> {
    one(dictionary! { "S" => "SubmitForm", "F" => to, "Flags" => flags })
}

#[test]
fn each_kind_of_action_is_read_as_what_it_does() {
    let all = || vec![ButtonAction::Reset(ResetFields::All)];
    // Resetting with no list resets everything, whatever the flags say; so does a list of
    // none to leave out (Flags 1), as BC's and Manitoba's Clear Form buttons have it.
    assert_eq!(one(reset(None, 0)), all());
    assert_eq!(one(reset(None, 1)), all());
    assert_eq!(one(reset(Some(vec![]), 1)), all());
    let only = ResetFields::Only(vec!["a".into(), "b.c".into()]);
    let list = || Some(vec![text("a"), text("b.c")]);
    assert_eq!(one(reset(list(), 0)), [ButtonAction::Reset(only)]);
    let but = ResetFields::AllBut(vec!["a".into(), "b.c".into()]);
    assert_eq!(one(reset(list(), 1)), [ButtonAction::Reset(but)]);

    // Pages: a destination, and Acrobat's page moves from the button's page (the second).
    let mut p = form(&[]);
    let third = p.page_ids()[2];
    let go = dictionary! { "S" => "GoTo", "D" => vec![third.into(), "Fit".into()] };
    let mut d = button("b");
    d.set("A", go);
    let b = widget(&mut p, 1, 10.0, d);
    set_fields(&mut p, &[b]);
    assert_eq!(actions(&p, "b"), [ButtonAction::Page(2)]);
    for (n, page) in [
        ("NextPage", 2),
        ("PrevPage", 0),
        ("FirstPage", 0),
        ("LastPage", 2),
    ] {
        assert_eq!(one(named(n)), [ButtonAction::Page(page)], "{n}");
    }
    assert_eq!(one(named("Print")), [ButtonAction::Print]);
    assert_eq!(one(named("SaveAs")), [ButtonAction::SaveAs]);
    let other = Unfollowed::Action("FullScreen".into());
    assert_eq!(one(named("FullScreen")), [ButtonAction::Unfollowed(other)]);

    let web = dictionary! { "S" => "URI", "URI" => text("https://example.org/help") };
    let help = "https://example.org/help".to_string();
    assert_eq!(one(web), [ButtonAction::Uri(help)]);
    let file = dictionary! { "S" => "URI", "URI" => text("file:///etc/passwd") };
    let address = Unfollowed::Address("file:///etc/passwd".into());
    assert_eq!(one(file), [ButtonAction::Unfollowed(address)]);

    let import = dictionary! { "S" => "ImportData", "F" => text("answers.fdf") };
    assert_eq!(one(import), [ButtonAction::Import("answers.fdf".into())]);

    // Sending: where to, and what: the whole PDF, its values as FDF (no flag), XFDF or an
    // HTML form's.
    let url = dictionary! { "FS" => "URL", "F" => text("mailto:forms@example.org") };
    let send = |to: &str, what| {
        let s = Sending {
            to: to.into(),
            what,
        };
        vec![ButtonAction::Send(s)]
    };
    let mail = "mailto:forms@example.org";
    assert_eq!(sends(url.into(), 256), send(mail, Sent::Pdf));
    let web = "https://example.org/in";
    assert_eq!(sends(text(web), 0), send(web, Sent::Fdf));
    assert_eq!(sends(text(web), 32), send(web, Sent::Xfdf));
    assert_eq!(sends(text(web), 4), send(web, Sent::Html));
    assert_eq!(sends(text(web), 256 | 32 | 4), send(web, Sent::Pdf));

    // Scripts are named, but not one that does nothing (Ontario's chained empty one).
    let js = |s: &str| one(dictionary! { "S" => "JavaScript", "JS" => text(s) });
    let script = ButtonAction::Unfollowed(Unfollowed::Script);
    assert_eq!(js("print();"), [script]);
    assert_eq!(js(" \r\n "), []);
    let launch = dictionary! { "S" => "Launch", "F" => text("setup.exe") };
    let program = Unfollowed::Program("setup.exe".into());
    assert_eq!(one(launch), [ButtonAction::Unfollowed(program)]);
    // An action of no kind does nothing.
    assert_eq!(one(dictionary! { "N" => "Print" }), []);
}

/// Showing and hiding: fields by name or by their own object, and annotations by theirs; what
/// a field's own object names is its full name, a widget's or another annotation's its object.
#[test]
fn show_and_hide_name_fields_and_annotations() {
    let mut p = form(&[]);
    let a = widget(&mut p, 0, 10.0, tx("a"));
    // b holds c, whose two widgets are on the first page.
    let b = dictionary! { "T" => text("b"), "FT" => "Tx" };
    let b = p.doc.add_object(b);
    let c = dictionary! { "T" => text("c"), "Parent" => b };
    let c = p.doc.add_object(c);
    let cw: Vec<ObjectId> = [40.0, 70.0]
        .map(|y| widget(&mut p, 0, y, dictionary! { "Parent" => c }))
        .into();
    let kids: Vec<Object> = cw.iter().map(|&w| w.into()).collect();
    p.doc.get_dictionary_mut(c).unwrap().set("Kids", kids);
    let b_dict = p.doc.get_dictionary_mut(b).unwrap();
    b_dict.set("Kids", vec![c.into()]);
    let hide = dictionary! { "S" => "Hide", "T" => vec![text("a"), b.into(), cw[1].into()] };
    let show = dictionary! { "S" => "Hide", "T" => a, "H" => false };
    let next: Vec<Object> = vec![hide.into(), show.into()];
    let mut d = button("go");
    let hide = dictionary! { "S" => "Hide", "T" => text("a"), "Next" => next };
    d.set("A", hide);
    let go = widget(&mut p, 0, 100.0, d);
    set_fields(&mut p, &[a, b, go]);
    common::seeds::pdf(&p);
    let hiding = |hide, fields: &[&str], annots: &[ObjectId]| {
        ButtonAction::ShowHide(ShowHide {
            hide,
            fields: fields.iter().map(|s| s.to_string()).collect(),
            annots: annots.to_vec(),
        })
    };
    assert_eq!(
        actions(&p, "go"),
        [
            hiding(true, &["a"], &[]),
            hiding(true, &["a", "b"], &[cw[1]]),
            hiding(false, &[], &[a]),
        ]
    );
}

/// A click runs the mouse-down actions, then the button's own action, or the mouse-up ones
/// when it has none; Ontario's print button has only the first.
#[test]
fn a_click_runs_mouse_down_then_its_action_or_else_mouse_up() {
    let mut p = form(&[]);
    let mut ids = Vec::new();
    let down_up = || dictionary! { "D" => named("Print"), "U" => named("SaveAs") };
    for (i, (aa, a)) in [
        (Some(dictionary! { "D" => named("Print") }), None),
        (Some(down_up()), Some(reset(None, 0))),
        (Some(down_up()), None),
        (Some(dictionary! {}), Some(named("SaveAs"))),
    ]
    .into_iter()
    .enumerate()
    {
        let mut d = button(&format!("b{i}"));
        if let Some(aa) = aa {
            d.set("AA", aa);
        }
        if let Some(a) = a {
            d.set("A", a);
        }
        ids.push(widget(&mut p, 0, 10.0 + 30.0 * i as f32, d));
    }
    set_fields(&mut p, &ids);
    use ButtonAction::{Print, SaveAs};
    let reset = ButtonAction::Reset(ResetFields::All);
    assert_eq!(actions(&p, "b0"), [Print]);
    assert_eq!(actions(&p, "b1"), [Print, reset]);
    assert_eq!(actions(&p, "b2"), [Print, SaveAs]);
    assert_eq!(actions(&p, "b3"), [SaveAs]);
}

/// A click gives the button the keyboard first, so it runs what getting the keyboard runs
/// (`/AA /Fo`) before the rest, as Acrobat does (#426): Nova Scotia's Forms FD 3 and FD 6
/// put their Print and Save As buttons' actions there alone. Entering the button
/// (`/AA /E`) and leaving it (`/AA /Bl`, `/AA /X`) aren't the click's.
#[test]
fn a_click_runs_what_getting_the_keyboard_runs_first() {
    let mut p = form(&[]);
    let mut ids = Vec::new();
    for (i, aa) in [
        dictionary! { "Fo" => named("Print") },
        dictionary! { "Fo" => named("SaveAs"), "D" => named("Print") },
        dictionary! { "Fo" => named("Print"), "U" => named("SaveAs") },
        dictionary! { "E" => named("Print"), "X" => named("SaveAs"), "Bl" => named("Print") },
    ]
    .into_iter()
    .enumerate()
    {
        let mut d = button(&format!("b{i}"));
        d.set("AA", aa);
        ids.push(widget(&mut p, 0, 10.0 + 30.0 * i as f32, d));
    }
    let mut d = button("b4");
    d.set("AA", dictionary! { "Fo" => named("SaveAs") });
    d.set("A", reset(None, 0));
    ids.push(widget(&mut p, 0, 130.0, d));
    set_fields(&mut p, &ids);
    use ButtonAction::{Print, SaveAs};
    let reset = ButtonAction::Reset(ResetFields::All);
    assert_eq!(actions(&p, "b0"), [Print]);
    assert_eq!(actions(&p, "b1"), [SaveAs, Print]);
    assert_eq!(actions(&p, "b2"), [Print, SaveAs]);
    assert_eq!(actions(&p, "b3"), []);
    assert_eq!(actions(&p, "b4"), [SaveAs, reset]);
}

/// The actions an action chains (`/Next`, one or a list) follow it, each before the next in
/// the list; one reached again isn't run again, and a click runs at most
/// [`MAX_BUTTON_ACTIONS`].
#[test]
fn chained_actions_run_in_order_each_once_and_at_most_32() {
    let mut p = form(&[]);
    // print, then [save as (then the first page), the last page].
    let save = dictionary! { "S" => "Named", "N" => "SaveAs", "Next" => named("FirstPage") };
    let first = dictionary! { "S" => "Named", "N" => "Print", "Next" => vec![save.into(), named("LastPage").into()] };
    let mut d = button("list");
    d.set("A", first);
    let list = widget(&mut p, 0, 10.0, d);

    // Two actions each chaining the other.
    let (x, y) = (p.doc.new_object_id(), p.doc.new_object_id());
    let print = dictionary! { "S" => "Named", "N" => "Print", "Next" => y };
    let save = dictionary! { "S" => "Named", "N" => "SaveAs", "Next" => x };
    p.doc.objects.insert(x, print.into());
    p.doc.objects.insert(y, save.into());
    let mut d = button("loop");
    d.set("A", x);
    let looping = widget(&mut p, 0, 40.0, d);

    // 40 page moves, each chaining the next.
    let mut next: Option<Dictionary> = None;
    for _ in 0..40 {
        let mut a = named("NextPage");
        if let Some(n) = next.take() {
            a.set("Next", n);
        }
        next = Some(a);
    }
    let mut d = button("long");
    d.set("A", next.unwrap());
    let long = widget(&mut p, 0, 70.0, d);
    set_fields(&mut p, &[list, looping, long]);
    common::seeds::pdf(&p);

    use ButtonAction::{Page, Print, SaveAs};
    assert_eq!(actions(&p, "list"), [Print, SaveAs, Page(0), Page(2)]);
    assert_eq!(actions(&p, "loop"), [Print, SaveAs]);
    assert_eq!(actions(&p, "long"), vec![Page(1); MAX_BUTTON_ACTIONS]);
}

/// A field named in a reset, by its name or its own object, is put back with the fields
/// below it; one left out, or not named, keeps its value.
#[test]
fn a_reset_puts_back_only_the_fields_it_names() {
    let mut p = form(&[]);
    let mut a = tx("a");
    a.set("DV", text("start"));
    let a = widget(&mut p, 0, 10.0, a);
    let b = p.doc.add_object(dictionary! { "T" => text("b") });
    let c = widget(&mut p, 0, 40.0, tx("c"));
    p.doc.get_dictionary_mut(c).unwrap().set("Parent", b);
    let kids: Vec<Object> = vec![c.into()];
    p.doc.get_dictionary_mut(b).unwrap().set("Kids", kids);
    let d = widget(&mut p, 0, 70.0, tx("d"));
    let mut reset_b = button("reset b");
    reset_b.set("A", reset(Some(vec![b.into()]), 0));
    let rb = widget(&mut p, 0, 100.0, reset_b);
    let mut all_but = button("all but d");
    all_but.set("A", reset(Some(vec![text("d")]), 1));
    let ab = widget(&mut p, 0, 130.0, all_but);
    set_fields(&mut p, &[a, b, d, rb, ab]);
    let fill = |p: &mut Pdf| {
        for name in ["a", "b.c", "d"] {
            p.set_field(name, FieldValue::Text("typed".into())).unwrap();
        }
    };
    let values = |p: &Pdf| -> Vec<String> {
        ["a", "b.c", "d"]
            .map(|n| match p.form_field(n).unwrap().value {
                FieldValue::Text(t) => t,
                v => panic!("{v:?}"),
            })
            .into()
    };
    let typed = || "typed".to_string();

    fill(&mut p);
    let changes = actions(&p, "reset b");
    let only_b = ResetFields::Only(vec!["b".into()]);
    assert_eq!(changes, [ButtonAction::Reset(only_b)]);
    assert!(p.button_changes(&changes).unwrap());
    assert_eq!(values(&p), [typed(), String::new(), typed()]);

    fill(&mut p);
    let changes = actions(&p, "all but d");
    assert!(p.button_changes(&changes).unwrap());
    assert_eq!(values(&p), ["start".into(), String::new(), typed()]);
    // Saved and read again, as the file has them.
    let back = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
    assert_eq!(values(&back), ["start".into(), String::new(), typed()]);
}

/// Hiding sets each widget's Hidden flag and showing clears it, the other flags kept; a
/// field's every widget, or an annotation alone. Saved, the file has the flags.
#[test]
fn showing_and_hiding_set_the_hidden_flag_and_are_saved() {
    let mut p = form(&[]);
    let a = widget(&mut p, 0, 10.0, tx("a"));
    let b = dictionary! { "FT" => "Tx", "T" => text("b") };
    let b = p.doc.add_object(b);
    let bw: Vec<ObjectId> = [40.0, 70.0]
        .map(|y| widget(&mut p, 1, y, dictionary! { "Parent" => b }))
        .into();
    let kids: Vec<Object> = bw.iter().map(|&w| w.into()).collect();
    p.doc.get_dictionary_mut(b).unwrap().set("Kids", kids);
    let note = dictionary! {
        "Type" => "Annot", "Subtype" => "Text", "Rect" => rect(200.0), "F" => 4 | 16,
    };
    let note = p.doc.add_object(note);
    let pg = p.page_ids()[0];
    let page = p.doc.get_dictionary_mut(pg).unwrap();
    let annots = page.get_mut(b"Annots").unwrap();
    annots.as_array_mut().unwrap().push(note.into());
    set_fields(&mut p, &[a, b]);
    let flags = |doc: &lopdf::Document, id: ObjectId| {
        let f = doc.get_dictionary(id).unwrap().get(b"F").unwrap();
        f.as_i64().unwrap()
    };

    let hide = ShowHide {
        hide: true,
        fields: vec!["b".into()],
        annots: vec![a, note],
    };
    let hiding = [ButtonAction::ShowHide(hide)];
    assert!(p.button_changes(&hiding).unwrap());
    let saved = Saved::of(&mut p);
    assert_eq!(flags(&saved.doc, a), 4 | 2);
    assert_eq!(flags(&saved.doc, bw[0]), 4 | 2);
    assert_eq!(flags(&saved.doc, bw[1]), 4 | 2);
    assert_eq!(flags(&saved.doc, note), 4 | 16 | 2);
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    for name in ["a", "b"] {
        let f = back.form_field(name).unwrap();
        assert!(f.widgets.iter().all(|w| !w.on_screen()), "{name} shown");
    }

    let show = ShowHide {
        hide: false,
        annots: vec![bw[1]],
        fields: vec![],
    };
    assert!(p.button_changes(&[ButtonAction::ShowHide(show)]).unwrap());
    let saved = Saved::of(&mut p);
    assert_eq!(flags(&saved.doc, bw[0]), 4 | 2);
    assert_eq!(flags(&saved.doc, bw[1]), 4);
}

/// Only resets and showing or hiding change the form; anything else is the app's to do, and
/// leaves the document as it was.
#[test]
fn other_actions_change_nothing() {
    let mut p = form(&[]);
    let a = widget(&mut p, 0, 10.0, tx("a"));
    set_fields(&mut p, &[a]);
    let before = format!("{:?}", p.doc.objects);
    let others = [
        ButtonAction::Print,
        ButtonAction::SaveAs,
        ButtonAction::Page(1),
        ButtonAction::Uri("https://example.org".into()),
        ButtonAction::Import("x.fdf".into()),
        ButtonAction::Unfollowed(Unfollowed::Script),
    ];
    assert!(!p.button_changes(&others).unwrap());
    assert_eq!(format!("{:?}", p.doc.objects), before);
}
