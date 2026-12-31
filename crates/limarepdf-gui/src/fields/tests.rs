use super::*;
use lopdf::{dictionary, Dictionary, Object, StringFormat};

fn text(s: &str) -> Object {
    Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
}

/// Two pages; each field is its own widget, on the page and at the height (from the
/// bottom) given.
fn form(fields: Vec<(usize, i64, Dictionary)>) -> Pdf {
    let mut p = Pdf::new();
    for i in 0..2 {
        p.insert_blank(i, 300.0, 300.0).unwrap();
    }
    let pages = p.page_ids();
    let mut top = Vec::new();
    let mut annots = vec![Vec::new(), Vec::new()];
    for (page, y, mut d) in fields {
        d.set("Type", "Annot");
        d.set("Subtype", "Widget");
        d.set(
            "Rect",
            vec![10.into(), y.into(), 100.into(), (y + 20).into()],
        );
        let id = p.doc.add_object(d);
        top.push(Object::from(id));
        annots[page].push(Object::from(id));
    }
    for (pg, a) in pages.iter().zip(annots) {
        p.doc.get_dictionary_mut(*pg).unwrap().set("Annots", a);
    }
    let f = p.doc.add_object(dictionary! { "Fields" => top });
    p.doc.catalog_mut().unwrap().set("AcroForm", f);
    p
}

fn loaded(p: &Pdf) -> FormUi {
    let mut ui = FormUi::default();
    ui.load(p);
    ui
}

fn focused_name(ui: &FormUi) -> Option<&str> {
    ui.focused_field().map(|f| f.name.as_str())
}

/// #232: a field's change draws again the pages of the fields the form works out, which
/// change with it; one LimarePDF works out from others can't be typed in, and one it can't
/// work out can, saying why.
#[test]
fn fields_worked_out_are_drawn_again_and_said() {
    let calc = |js: &str| {
        let js = dictionary! { "S" => "JavaScript", "JS" => text(js) };
        dictionary! { "C" => js }
    };
    let sum = "AFSimple_Calculate(\"SUM\", new Array(\"Line\"));";
    let unread = "event.value = util.printf(\"%d\", 1);";
    let tx = |name: &str| dictionary! { "FT" => "Tx", "T" => text(name) };
    let worked = |name: &str, js: &str| {
        let mut d = tx(name);
        d.set("AA", calc(js));
        d
    };
    let mut p = form(vec![
        (0, 200, tx("Line")),
        (1, 200, worked("Total", sum)),
        (1, 150, worked("Age", unread)),
    ]);
    let id = |p: &Pdf, name: &str| {
        let named = |d: &Dictionary| d.get(b"T").ok() == Some(&text(name));
        let found = (p.doc.objects.iter()).find(|(_, o)| o.as_dict().is_ok_and(named));
        Object::from(*found.unwrap().0)
    };
    let co = vec![id(&p, "Total"), id(&p, "Age")];
    let af = p.doc.catalog().unwrap().get(b"AcroForm").unwrap();
    let af = af.as_reference().unwrap();
    p.doc.get_dictionary_mut(af).unwrap().set("CO", co);
    let mut ui = loaded(&p);
    ui.focus_field("Line", 0);
    let Some(Action::SetField(pages, ..)) = ui.clear_value(&p) else {
        panic!("no change");
    };
    assert_eq!(pages, [0, 1]);
    let at = |name: &str| ui.fields().iter().position(|f| f.name == name).unwrap();
    let worked = Some("Worked out from other fields".to_string());
    assert_eq!(ui.why_not(at("Total"), 0), worked);
    assert_eq!(ui.why_not(at("Age"), 0), None);
    assert_eq!(ui.calculated("Total"), Some(None));
    assert_eq!(ui.calculated("Age"), Some(Some(&NotDone::Script)));
    assert_eq!(ui.calculated("Line"), None);
}

/// #230: each kind of field, as its flags make it, in the inspector's words.
#[test]
fn each_kind_of_field_is_named() {
    let field = |ft: &str, ff: i64| {
        let d = dictionary! { "FT" => ft, "T" => text(&format!("{ft}{ff}")), "Ff" => ff };
        (0, 10, d)
    };
    let mut comb = field("Tx", 1 << 24);
    comb.2.set("MaxLen", 6);
    let p = form(vec![
        field("Tx", 0),
        field("Tx", 1 << 12),
        field("Tx", 1 << 13),
        comb,
        field("Btn", 0),
        field("Btn", 1 << 15),
        field("Btn", 1 << 16),
        field("Ch", 1 << 17),
        field("Ch", (1 << 17) | (1 << 18)),
        field("Ch", 0),
        field("Ch", 1 << 21),
        field("Sig", 0),
    ]);
    let named: Vec<&str> = (p.form_fields().iter())
        .map(|f| kind_name(&f.kind))
        .collect();
    assert_eq!(
        named,
        [
            "Text field",
            "Text field, several lines",
            "Password field",
            "Text field, one character a box",
            "Checkbox",
            "Radio button",
            "Button",
            "Drop-down list",
            "Drop-down list you can type in",
            "List box",
            "List box, several choices",
            "Signature field",
        ]
    );
}

#[test]
fn tab_goes_through_fillable_fields_in_page_order() {
    let p = form(vec![
        (1, 200, dictionary! { "FT" => "Tx", "T" => text("p2") }),
        (0, 100, dictionary! { "FT" => "Tx", "T" => text("low") }),
        (0, 250, dictionary! { "FT" => "Tx", "T" => text("high") }),
        (
            0,
            200,
            dictionary! { "FT" => "Tx", "T" => text("locked"), "Ff" => 1 },
        ),
        (
            0,
            150,
            dictionary! { "FT" => "Btn", "Ff" => 1 << 16, "T" => text("go") },
        ),
    ]);
    let mut ui = loaded(&p);
    let mut seen = Vec::new();
    for _ in 0..4 {
        ui.step(true);
        seen.push(focused_name(&ui).unwrap().to_string());
    }
    // Page 1 in its order, then page 2, then round again; read-only fields and buttons
    // that do nothing are skipped.
    assert_eq!(seen, ["low", "high", "p2", "low"]);
    ui.step(false);
    assert_eq!(focused_name(&ui), Some("p2"));
    assert_eq!(ui.scroll_page(), Some(1));
}

/// #401: Tab, a click and Space reach a button that does something, and press it; one
/// that does nothing LimarePDF does is passed by, saying why: its script, that it does
/// nothing, or, in a form with an XFA part, that its XFA scripts would.
#[test]
fn buttons_that_do_something_are_reached_and_pressed() {
    let button = |name: &str, action: Option<Dictionary>| {
        let mut d = dictionary! { "FT" => "Btn", "Ff" => 1 << 16, "T" => text(name) };
        if let Some(a) = action {
            d.set("A", a);
        }
        d
    };
    let script = dictionary! { "S" => "JavaScript", "JS" => text("app.alert(1);") };
    let print = dictionary! { "S" => "Named", "N" => "Print" };
    let mut p = form(vec![
        (0, 250, tx("name", 0)),
        (0, 200, button("print", Some(print))),
        (0, 150, button("script", Some(script))),
        (0, 100, button("dead", None)),
    ]);
    let mut ui = loaded(&p);
    let mut seen = Vec::new();
    for _ in 0..3 {
        ui.step(true);
        seen.push(focused_name(&ui).unwrap().to_string());
    }
    assert_eq!(seen, ["name", "print", "name"]);
    assert_eq!(ui.why_not(1, 0), None);
    let script_why = "Runs a script, which LimarePDF doesn't do";
    assert_eq!(ui.why_not(2, 0).as_deref(), Some(script_why));
    let dead_why = "A button that does nothing";
    assert_eq!(ui.why_not(3, 0).as_deref(), Some(dead_why));

    // The button with the keyboard says what it does, and Space presses it.
    ui.step(true);
    assert_eq!(focused_name(&ui), Some("print"));
    let does = vec!["Prints the document".to_string()];
    assert_eq!(ui.focused_does(), Some(does));
    assert_eq!(ui.focused_why(), None);
    let print = ui.fields()[1].widgets[0].id;
    let ctx = egui::Context::default();
    let mut acts = Vec::new();
    let mut out = ctx.run_ui(
        egui::RawInput {
            events: vec![key(Key::Space)],
            ..Default::default()
        },
        |eui| ui.keys(eui.ctx(), &mut acts),
    );
    out.textures_delta.clear();
    assert!(matches!(acts.as_slice(), [Action::PressButton(id)] if *id == print));
    acts.clear();
    ui.activate(1, 0, &mut acts);
    assert!(matches!(acts.as_slice(), [Action::PressButton(id)] if *id == print));

    // A form with an XFA part: its buttons with no action of their own work through it.
    let catalog = p.doc.catalog().unwrap();
    let form_id = catalog.get(b"AcroForm").unwrap().as_reference().unwrap();
    let xfa = lopdf::Stream::new(dictionary! {}, b"<xdp/>".to_vec());
    let xfa = p.doc.add_object(xfa);
    p.doc.get_dictionary_mut(form_id).unwrap().set("XFA", xfa);
    let mut ui = loaded(&p);
    let xfa_why = "A button that works only through the form's XFA scripts, which only \
                       Adobe software runs";
    assert_eq!(ui.why_not(3, 0).as_deref(), Some(xfa_why));
    // #236: once a change has taken the XFA part away, its scripts are gone too.
    p.doc.get_dictionary_mut(form_id).unwrap().remove(b"XFA");
    ui.invalidate();
    ui.load(&p);
    let gone = "A button that worked only through the form's XFA scripts, which were \
                    removed with its XFA part";
    assert_eq!(ui.why_not(3, 0).as_deref(), Some(gone));
}

/// #231: Tab follows each page's tab order, as other readers do: the page's own list of
/// fields when it asks for no order, so a field put down after another higher up comes
/// after it; row by row, top to bottom, when it asks for rows (`/Tabs /R`).
#[test]
fn tab_follows_each_pages_tab_order() {
    let mut p = form(vec![
        (0, 100, tx("low", 0)),
        (0, 250, tx("high", 0)),
        (1, 100, tx("p2 low", 0)),
        (1, 250, tx("p2 high", 0)),
    ]);
    let second = p.page_ids()[1];
    p.doc.get_dictionary_mut(second).unwrap().set("Tabs", "R");
    let mut ui = loaded(&p);
    let mut seen = Vec::new();
    for _ in 0..5 {
        ui.step(true);
        seen.push(focused_name(&ui).unwrap().to_string());
    }
    assert_eq!(seen, ["low", "high", "p2 high", "p2 low", "low"]);
}

#[test]
fn clicks_tick_boxes_choose_radios_and_open_text_and_lists() {
    let on =
        |s: &str| dictionary! { "N" => dictionary! { s => Object::Null, "Off" => Object::Null } };
    let p = form(vec![
        (
            0,
            250,
            dictionary! { "FT" => "Btn", "T" => text("agree"), "AP" => on("Yes") },
        ),
        (
            0,
            200,
            dictionary! { "FT" => "Btn", "Ff" => 1 << 15, "T" => text("r"), "AP" => on("a") },
        ),
        (
            0,
            150,
            dictionary! { "FT" => "Tx", "T" => text("name"), "V" => text("Ann") },
        ),
        (
            0,
            100,
            dictionary! { "FT" => "Ch", "T" => text("pick"), "Opt" => vec![text("x")] },
        ),
    ]);
    let mut ui = loaded(&p);
    let mut acts = Vec::new();
    let at = |ui: &FormUi, name: &str| ui.fields().iter().position(|f| f.name == name).unwrap();

    ui.activate(at(&ui, "agree"), 0, &mut acts);
    ui.activate(at(&ui, "r"), 0, &mut acts);
    let got: Vec<(String, FieldValue)> = acts
        .drain(..)
        .map(|a| match a {
            Action::SetField(pages, name, v) => {
                assert_eq!(pages, [0]);
                (name, v)
            }
            _ => panic!("not a field change"),
        })
        .collect();
    assert_eq!(
        got,
        [
            ("agree".to_string(), FieldValue::Check(true)),
            ("r".to_string(), FieldValue::Choice(vec!["a".into()])),
        ]
    );

    // A text field opens its text box with the value; a list opens its options.
    ui.activate(at(&ui, "name"), 0, &mut acts);
    assert!(matches!(
        &ui.focus.as_ref().unwrap().edit,
        Edit::Text { text, .. } if text == "Ann"
    ));
    ui.activate(at(&ui, "pick"), 0, &mut acts);
    assert!(matches!(
        ui.focus.as_ref().unwrap().edit,
        Edit::Options { .. }
    ));
    assert!(acts.is_empty(), "nothing typed, nothing set");

    // Clearing gives the empty value of the field's kind.
    match ui.clear_value(&p) {
        Some(Action::SetField(_, name, v)) => {
            assert_eq!(name, "pick");
            assert_eq!(v, FieldValue::Choice(vec![]));
        }
        _ => panic!("no clear"),
    }
}

#[test]
fn typing_is_kept_when_another_field_is_clicked() {
    let p = form(vec![
        (0, 250, dictionary! { "FT" => "Tx", "T" => text("a") }),
        (0, 200, dictionary! { "FT" => "Tx", "T" => text("b") }),
    ]);
    let mut ui = loaded(&p);
    let mut acts = Vec::new();
    ui.activate(0, 0, &mut acts);
    if let Some(Focus {
        edit: Edit::Text { text, .. },
        ..
    }) = &mut ui.focus
    {
        text.push_str("typed");
    }
    ui.activate(1, 0, &mut acts);
    assert!(matches!(
        acts.as_slice(),
        [Action::SetField(_, name, FieldValue::Text(t))] if name == "a" && t == "typed"
    ));
    assert_eq!(focused_name(&ui), Some("b"));
}

#[test]
fn typing_counts_until_it_is_kept() {
    let p = form(vec![(
        0,
        250,
        dictionary! { "FT" => "Tx", "T" => text("a") },
    )]);
    let mut ui = loaded(&p);
    let mut acts = Vec::new();
    ui.activate(0, 0, &mut acts);
    // In the field, nothing typed yet.
    assert!(!ui.typing());
    if let Some(Focus {
        edit: Edit::Text { text, .. },
        ..
    }) = &mut ui.focus
    {
        text.push_str("typed");
    }
    assert!(ui.typing());
    ui.commit_typing(&mut acts);
    assert!(matches!(
        acts.as_slice(),
        [Action::SetField(_, name, FieldValue::Text(t))] if name == "a" && t == "typed"
    ));
    assert!(!ui.typing(), "still counted once kept");
}

/// Draw the open text box or list of field `fi`, over a field at a fixed place, with
/// `events`; returns the AccessKit tree.
fn shown(
    ui: &mut FormUi,
    ctx: &egui::Context,
    fi: usize,
    events: Vec<egui::Event>,
    acts: &mut Vec<Action>,
) -> egui::accesskit::TreeUpdate {
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        events,
        ..Default::default()
    };
    let rect = Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(90.0, 20.0));
    let mut out = ctx.run_ui(raw, |eui| {
        ui.text_box(eui, &Pdf::new(), fi, rect, 1.0, acts);
        ui.options(eui, fi, rect, acts);
    });
    out.textures_delta.clear();
    out.platform_output.accesskit_update.expect("the widgets")
}

fn key(key: Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn click(at: egui::Pos2) -> Vec<egui::Event> {
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    vec![egui::Event::PointerMoved(at), press(true), press(false)]
}

#[test]
fn esc_keeps_what_was_typed_in_a_text_field() {
    let p = form(vec![(
        0,
        250,
        dictionary! { "FT" => "Tx", "T" => text("a") },
    )]);
    let mut ui = loaded(&p);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut acts = Vec::new();
    ui.activate(0, 0, &mut acts);
    shown(&mut ui, &ctx, 0, vec![], &mut acts);
    let typed = vec![egui::Event::Text("Walrus".into())];
    shown(&mut ui, &ctx, 0, typed, &mut acts);
    assert!(ui.typing() && acts.is_empty());
    shown(&mut ui, &ctx, 0, vec![key(Key::Escape)], &mut acts);
    shown(&mut ui, &ctx, 0, vec![], &mut acts);
    assert!(matches!(
        acts.as_slice(),
        [Action::SetField(_, name, FieldValue::Text(t))] if name == "a" && t == "Walrus"
    ));
    assert!(!ui.typing());
}

/// What is typed in a drop-down list that takes typing counts as typing, as a text
/// field's does, and is kept when the list is left by Tab, Shift+Tab or a click outside
/// it, or kept before saving; Esc puts back the value the field had (#441).
#[test]
fn a_drop_downs_typing_is_kept_on_leaving_it_but_not_on_esc() {
    let opts = vec![text("Walrus"), text("Seal")];
    let p = form(vec![
        (
            0,
            250,
            dictionary! {
                "FT" => "Ch", "T" => text("pick"), "Ff" => (1 << 17) | (1 << 18),
                "Opt" => opts,
            },
        ),
        (0, 200, dictionary! { "FT" => "Tx", "T" => text("b") }),
    ]);
    let mut ui = loaded(&p);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let shift_tab = egui::Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    };
    let away = click(egui::pos2(600.0, 500.0));
    let cases = [
        ("Tab", vec![key(Key::Tab)]),
        ("Shift+Tab", vec![shift_tab]),
        ("a click outside", away),
        ("saving", vec![]),
        ("Esc", vec![key(Key::Escape)]),
    ];
    for (case, leave) in cases {
        let mut acts = Vec::new();
        ui.focus = None;
        ui.activate(0, 0, &mut acts);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        assert!(!ui.typing(), "{case}: typing before any");
        let typed = vec![egui::Event::Text("Otter".into())];
        shown(&mut ui, &ctx, 0, typed, &mut acts);
        assert!(ui.typing() && acts.is_empty(), "{case}: typing not counted");
        if case == "saving" {
            ui.commit_typing(&mut acts);
        } else {
            shown(&mut ui, &ctx, 0, leave, &mut acts);
            shown(&mut ui, &ctx, 0, vec![], &mut acts);
        }
        let kept = matches!(
            acts.as_slice(),
            [Action::SetField(_, name, FieldValue::Choice(c))]
                if name == "pick" && c == &["Otter"]
        );
        assert_eq!(kept, case != "Esc", "{case}");
        assert!(!ui.typing(), "{case}: still counted");
        if case.contains("Tab") {
            assert_eq!(focused_name(&ui), Some("b"), "{case}: not moved on");
        }
    }
}

/// A text field with Acrobat's standard script `js` as its trigger `trigger` (#232).
fn scripted(name: &str, trigger: &str, js: &str, value: &str) -> (usize, i64, Dictionary) {
    let action = dictionary! { "S" => "JavaScript", "JS" => text(js) };
    let d = dictionary! {
        "FT" => "Tx", "T" => text(name), "V" => text(value),
        "AA" => dictionary! { trigger => action },
    };
    (0, 250, d)
}

fn note(ui: &FormUi) -> Option<&str> {
    match &ui.focus.as_ref()?.edit {
        Edit::Text { note, .. } => note.as_deref(),
        _ => None,
    }
}

fn says(tree: &egui::accesskit::TreeUpdate, text: &str) -> bool {
    let has = |n: &egui::accesskit::Node| n.label() == Some(text) || n.value() == Some(text);
    tree.nodes.iter().any(|(_, n)| has(n))
}

/// #232: a number field takes digits, its decimal mark and a minus. A change it refuses
/// is taken back, a note under the field saying why until the next change.
#[test]
fn a_number_field_takes_back_what_isnt_part_of_a_number() {
    let js = "AFNumber_Keystroke(2, 0, 0, 0, \"\", true);";
    let p = form(vec![scripted("n", "K", js, "")]);
    let mut ui = loaded(&p);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut acts = Vec::new();
    let typed = |s: &str| vec![egui::Event::Text(s.into())];
    ui.activate(0, 0, &mut acts);
    shown(&mut ui, &ctx, 0, vec![], &mut acts);
    shown(&mut ui, &ctx, 0, typed("-12"), &mut acts);
    shown(&mut ui, &ctx, 0, typed("a"), &mut acts);
    let said = "This field takes a number, such as 1234.56.";
    assert_eq!((ui.typed_text(), note(&ui)), (Some("-12"), Some(said)));
    // (A new area is measured, unseen, in its first frame.)
    let tree = shown(&mut ui, &ctx, 0, vec![], &mut acts);
    assert!(says(&tree, said), "the note is shown");
    let tree = shown(&mut ui, &ctx, 0, typed(".5"), &mut acts);
    assert_eq!((ui.typed_text(), note(&ui)), (Some("-12.5"), None));
    assert!(!says(&tree, said));
    shown(&mut ui, &ctx, 0, vec![key(Key::Enter)], &mut acts);
    assert!(matches!(
        acts.as_slice(),
        [Action::SetField(_, name, FieldValue::Text(t))] if name == "n" && t == "-12.5"
    ));
}

/// #232: a field in capitals has what is typed in capitals.
#[test]
fn a_field_in_capitals_is_typed_in_capitals() {
    let js = "event.change = event.change.toUpperCase();";
    let p = form(vec![scripted("c", "K", js, "")]);
    let mut ui = loaded(&p);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut acts = Vec::new();
    ui.activate(0, 0, &mut acts);
    shown(&mut ui, &ctx, 0, vec![], &mut acts);
    let typed = |s: &str| vec![egui::Event::Text(s.into())];
    shown(&mut ui, &ctx, 0, typed("ab"), &mut acts);
    shown(&mut ui, &ctx, 0, typed("c"), &mut acts);
    assert_eq!(ui.typed_text(), Some("ABC"));
}

/// #232: a date its field can't read isn't kept. Leaving the field, by Enter, Tab or a
/// click on another, the note says why and the field keeps the keyboard; Esc puts back
/// what it held.
#[test]
fn a_value_the_checks_refuse_keeps_the_keyboard_until_esc() {
    let js = "AFDate_KeystrokeEx(\"yyyy/mm/dd\");";
    let mut fields = vec![scripted("d", "K", js, "")];
    fields.push((0, 200, dictionary! { "FT" => "Tx", "T" => text("b") }));
    let p = form(fields);
    let mut ui = loaded(&p);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut acts = Vec::new();
    ui.activate(0, 0, &mut acts);
    shown(&mut ui, &ctx, 0, vec![], &mut acts);
    // Anything is typed in a date field; it is checked as it is kept.
    let soon = vec![egui::Event::Text("soon".into())];
    shown(&mut ui, &ctx, 0, soon, &mut acts);
    assert_eq!((ui.typed_text(), note(&ui)), (Some("soon"), None));
    for leave in [key(Key::Enter), key(Key::Tab)] {
        shown(&mut ui, &ctx, 0, vec![leave], &mut acts);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        let tree = shown(&mut ui, &ctx, 0, vec![], &mut acts);
        assert_eq!(focused_name(&ui), Some("d"));
        assert!(acts.is_empty() && ui.refused());
        let said = note(&ui).expect("a note");
        assert!(
            said.starts_with("This field takes a date written as yyyy/mm/dd, such as ")
                && said.ends_with(". Esc puts back what it held."),
            "{said}"
        );
        assert!(says(&tree, said), "the note is shown");
        let keyboard = ctx.memory(|m| m.focused()).is_some();
        assert!(keyboard, "the box has the keyboard");
    }
    ui.activate(1, 0, &mut acts);
    assert_eq!(focused_name(&ui), Some("d"));
    assert!(acts.is_empty());
    let mut kept = Vec::new();
    assert_eq!(ui.commit_typing(&mut kept), None);
    assert!(kept.is_empty());

    shown(&mut ui, &ctx, 0, vec![key(Key::Escape)], &mut acts);
    assert!(ui.focus.is_none() && acts.is_empty());
    assert!(!ui.refused() && !ui.typing());
}

/// A multi-select list has no Done: each click applies, the list stays open, and a
/// click outside it, Esc or Enter closes it with the choices kept.
#[test]
fn a_multi_select_list_applies_as_clicked_and_closes_without_done() {
    let opts = vec![text("Walrus"), text("Seal"), text("Puffin")];
    let mut p = form(vec![(
        0,
        250,
        dictionary! { "FT" => "Ch", "T" => text("pick"), "Ff" => 1 << 21, "Opt" => opts },
    )]);
    let mut ui = loaded(&p);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut acts = Vec::new();
    let open = |ui: &mut FormUi| {
        ui.focus = None;
        ui.activate(0, 0, &mut Vec::new());
        assert!(matches!(
            ui.focus.as_ref().unwrap().edit,
            Edit::Options { .. }
        ));
    };
    let is_open = |ui: &FormUi| matches!(ui.focus.as_ref().unwrap().edit, Edit::Options { .. });
    let option = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let (_, n) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
            .unwrap_or_else(|| panic!("no {name}"));
        let b = n.bounds().expect("placed");
        egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0)
    };
    open(&mut ui);
    shown(&mut ui, &ctx, 0, vec![], &mut acts);
    let mut tree = shown(&mut ui, &ctx, 0, vec![], &mut acts);
    assert!(
        !tree.nodes.iter().any(|(_, n)| n.label() == Some("Done")),
        "the list still has Done"
    );
    // Each click applies at once, and the list stays open for the next.
    for (name, want) in [
        ("Walrus", vec!["Walrus"]),
        ("Puffin", vec!["Walrus", "Puffin"]),
    ] {
        let at = option(&tree, name);
        shown(&mut ui, &ctx, 0, click(at), &mut acts);
        let Some(Action::SetField(_, _, v)) = acts.pop() else {
            panic!("{name} not applied");
        };
        let want: Vec<String> = want.into_iter().map(String::from).collect();
        assert_eq!(v, FieldValue::Choice(want));
        assert!(is_open(&ui), "closed by choosing {name}");
        p.set_field("pick", v).unwrap();
        ui.invalidate();
        ui.load(&p);
        tree = shown(&mut ui, &ctx, 0, vec![], &mut acts);
    }
    // Enter, Esc and a click outside each close it, leaving the field's ring and the
    // choices as they are.
    let closers = [
        vec![key(Key::Enter)],
        vec![key(Key::Escape)],
        click(egui::pos2(600.0, 500.0)),
    ];
    for events in closers {
        open(&mut ui);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        shown(&mut ui, &ctx, 0, events, &mut acts);
        assert!(matches!(ui.focus.as_ref().unwrap().edit, Edit::Ring));
    }
    assert!(acts.is_empty(), "closing changed the choices");
    assert_eq!(
        ui.fields()[0].value,
        FieldValue::Choice(vec!["Walrus".into(), "Puffin".into()])
    );
}

#[test]
fn focus_survives_the_fields_being_read_again() {
    let p = form(vec![(
        0,
        250,
        dictionary! { "FT" => "Tx", "T" => text("a") },
    )]);
    let mut ui = loaded(&p);
    ui.step(true);
    ui.invalidate();
    ui.load(&p);
    assert_eq!(focused_name(&ui), Some("a"));
}

/// The field and widget with the keyboard.
fn focused_at(ui: &FormUi) -> Option<(&str, usize)> {
    ui.focus.as_ref().map(|f| (f.name.as_str(), f.widget))
}

/// Adds to page 1 of `p` the text field "pair": two widgets with the flags `flags`, the
/// first above the second.
fn add_pair(p: &mut Pdf, flags: [i64; 2]) {
    let parent = p.doc.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    for (f, y) in flags.into_iter().zip([150, 50]) {
        let rect = vec![10.into(), y.into(), 100.into(), (y + 20).into()];
        kids.push(Object::from(p.doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "Parent" => parent, "F" => f,
            "Rect" => rect,
        })));
    }
    let field = dictionary! { "FT" => "Tx", "T" => text("pair"), "Kids" => kids.clone() };
    p.doc.objects.insert(parent, Object::Dictionary(field));
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    let mut annots = d.get(b"Annots").unwrap().as_array().unwrap().clone();
    annots.extend(kids);
    d.set("Annots", annots);
    let form = p.doc.catalog().unwrap().get(b"AcroForm").unwrap();
    let form = form.as_reference().unwrap();
    let d = p.doc.get_dictionary_mut(form).unwrap();
    let mut top = d.get(b"Fields").unwrap().as_array().unwrap().clone();
    top.push(parent.into());
    d.set("Fields", top);
}

/// A text field named `name`, its widget's flags `flags`.
fn tx(name: &str, flags: i64) -> Dictionary {
    dictionary! { "FT" => "Tx", "T" => text(name), "F" => flags }
}

/// A-07: Tab passes by a field the document keeps off screen (NoView, printed or not),
/// as by a Hidden one, and goes to the widget of a field that is on screen.
#[test]
fn tab_passes_by_fields_kept_off_screen() {
    let mut p = form(vec![
        (0, 250, tx("top", 4)),
        (0, 200, tx("off", 32)),
        (0, 175, tx("printed", 36)),
        (0, 125, tx("hidden", 6)),
        (0, 100, dictionary! { "FT" => "Tx", "T" => text("low") }),
    ]);
    add_pair(&mut p, [32, 4]);
    let mut ui = loaded(&p);
    let mut seen = Vec::new();
    for _ in 0..4 {
        ui.step(true);
        let (name, widget) = focused_at(&ui).unwrap();
        seen.push(format!("{name} {widget}"));
    }
    assert_eq!(seen, ["top 0", "low 0", "pair 1", "top 0"]);
}

/// A-07: the keyboard isn't given back (F6 to the page) to a field kept off screen, nor
/// to the widget of a field that is; the same field's widget on screen takes it.
#[test]
fn the_keyboard_goes_back_only_to_a_widget_on_screen() {
    let mut p = form(vec![(0, 250, tx("off", 32))]);
    add_pair(&mut p, [32, 4]);
    let mut ui = loaded(&p);
    for (name, widget) in [("off", 0), ("pair", 0)] {
        ui.focus_field(name, widget);
        assert_eq!(focused_at(&ui), None, "{name} {widget}");
    }
    ui.focus_field("pair", 1);
    assert_eq!(focused_at(&ui), Some(("pair", 1)));
}

/// Draw page 1 of `p` at a pixel a point from the window's corner, with the tool filling
/// in fields and `events`: whether the pointer was over a field, and the rectangles
/// painted.
fn page_drawn(
    ui: &mut FormUi,
    ctx: &egui::Context,
    p: &Pdf,
    events: Vec<egui::Event>,
    acts: &mut Vec<Action>,
) -> (bool, Vec<Rect>) {
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        events,
        ..Default::default()
    };
    let r = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 300.0));
    let mut over = false;
    let mut out = ctx.run_ui(raw, |eui| {
        let resp = eui.allocate_rect(r, egui::Sense::click());
        over = ui.page_ui(eui, p, 0, r, 1.0, &resp, true, acts);
    });
    out.textures_delta.clear();
    let painted = (out.shapes.iter())
        .filter_map(|c| match &c.shape {
            egui::Shape::Rect(s) => Some(s.rect),
            _ => None,
        })
        .collect();
    (over, painted)
}

/// A-07: a field kept off screen isn't tinted, and a click on its place neither opens
/// it, rings it nor changes it; the field shown above it is tinted and opens.
#[test]
fn a_field_kept_off_screen_is_not_tinted_or_opened() {
    let states = dictionary! { "Yes" => Object::Null, "Off" => Object::Null };
    let tick = dictionary! {
        "FT" => "Btn", "T" => text("tick"), "F" => 36, "AP" => dictionary! { "N" => states },
    };
    let p = form(vec![
        (0, 250, tx("shown", 4)),
        (0, 150, tx("off", 32)),
        (0, 100, tick),
    ]);
    let mut ui = loaded(&p);
    ui.highlight = true;
    let ctx = egui::Context::default();
    let mut acts = Vec::new();
    let place = |ui: &FormUi, name: &str| {
        let f = ui.fields().iter().find(|f| f.name == name).unwrap();
        let b = f.widgets[0].bbox;
        Rect::from_min_max(egui::pos2(b[0], b[1]), egui::pos2(b[2], b[3]))
    };
    let shown = place(&ui, "shown");
    let (_, painted) = page_drawn(&mut ui, &ctx, &p, vec![], &mut acts);
    assert!(painted.contains(&shown), "the field shown isn't tinted");
    for name in ["off", "tick"] {
        let r = place(&ui, name);
        assert!(!painted.contains(&r), "{name} is tinted");
        let (over, painted) = page_drawn(&mut ui, &ctx, &p, click(r.center()), &mut acts);
        assert!(!over, "{name}: the pointer counts as over a field");
        assert!(!painted.contains(&r), "{name} is tinted or ringed");
        assert_eq!(focused_name(&ui), None, "{name} took the keyboard");
        assert!(acts.is_empty(), "{name} was changed");
    }
    page_drawn(&mut ui, &ctx, &p, click(shown.center()), &mut acts);
    assert_eq!(focused_name(&ui), Some("shown"));
}
