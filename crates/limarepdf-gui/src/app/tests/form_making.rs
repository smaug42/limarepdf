//! #231's stage 2: making form fields in the app. Forms and sign > Create fields ▾ and its
//! seven tools (a push button's since #401's stage 2), each new field selected with its name
//! ready to type over; with the arrow a field is selected, moved and resized (snapping to
//! objects and fields), nudged, deleted, locked and unlocked; each change one undo step;
//! filling as before.

use super::align::{click_item, drag_with, listed};
use super::*;
use limarepdf_core::{FieldKind, FieldValue, NewField};

const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// Each kind of field, its name in the menus, and the size (points) a click puts down.
const KINDS: [(NewField, &str, (f32, f32)); 7] = [
    (NewField::Text, "Text field", (144.0, 22.0)),
    (NewField::Checkbox, "Checkbox", (14.0, 14.0)),
    (NewField::Radio, "Radio button", (14.0, 14.0)),
    (NewField::Dropdown, "Drop-down list", (144.0, 22.0)),
    (NewField::List, "List box", (144.0, 66.0)),
    (NewField::Button, "Button", (72.0, 24.0)),
    (NewField::Signature, "Signature field", (180.0, 44.0)),
];

fn tool(kind: NewField) -> Act {
    Act::Tool(Tool::Field(kind))
}

/// Whether field kind `k` is what a field of `n` is made as.
fn is_kind(k: &FieldKind, n: NewField) -> bool {
    match n {
        NewField::Text => matches!(k, FieldKind::Text { .. }),
        NewField::Checkbox => *k == FieldKind::Check,
        NewField::Radio => *k == FieldKind::Radio,
        NewField::Dropdown => matches!(k, FieldKind::Choice { combo: true, .. }),
        NewField::List => matches!(k, FieldKind::Choice { combo: false, .. }),
        NewField::Button => *k == FieldKind::Button,
        NewField::Signature => *k == FieldKind::Signature,
    }
}

/// The fields of the tab in front, in the form's order.
pub(super) fn made(app: &App) -> Vec<limarepdf_core::Field> {
    app.tabs[app.active].pdf.form_fields()
}

pub(super) fn names(app: &App) -> Vec<String> {
    made(app).into_iter().map(|f| f.name).collect()
}

/// The field called `name`'s first widget: its id and box.
pub(super) fn widget(app: &App, name: &str) -> ((u32, u16), [f32; 4]) {
    let f = made(app).into_iter().find(|f| f.name == name);
    let w = &f.unwrap_or_else(|| panic!("no {name}")).widgets[0];
    (w.id, w.bbox)
}

pub(super) fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.6)
}

/// The undo steps of the tab in front.
pub(super) fn steps(app: &App) -> usize {
    app.tabs[app.active].history().1
}

fn selected_field(app: &App) -> Option<(usize, (u32, u16))> {
    app.tabs[app.active].ed.selection.field()
}

/// Run `act`, then let the window carry it out.
pub(super) fn run(app: &mut App, ctx: &egui::Context, act: Act) {
    app.act(ctx, act);
    settle(app, ctx);
}

/// A key alone, then the window settled.
pub(super) fn tap(app: &mut App, ctx: &egui::Context, key: Key) {
    window(app, ctx, 1400.0, vec![key_with(key, NONE)]);
    settle(app, ctx);
}

/// Right-click at page point `at`: the window with its menu open.
pub(super) fn right_click(
    app: &mut App,
    ctx: &egui::Context,
    at: (f32, f32),
) -> egui::accesskit::TreeUpdate {
    let (min, k) = page_on_screen(app, ctx);
    let p = min + egui::vec2(at.0, at.1) * k;
    let button = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    let events = vec![egui::Event::PointerMoved(p), button(true), button(false)];
    window(app, ctx, 1400.0, events);
    settle(app, ctx)
}

/// Make a text field on the first page of the tab in front at `rect`, through core.
pub(super) fn text_field(app: &mut App, ctx: &egui::Context, rect: [f32; 4]) -> (u32, u16) {
    let mut id = None;
    let t = &mut app.tabs[app.active];
    assert!(t.edit(ctx, |p| {
        id = Some(p.add_form_field(0, NewField::Text, rect, None)?);
        Ok(())
    }));
    id.unwrap()
}

/// Forms and sign > Authoring has Create fields ▾ in place of the Planned button: its menu
/// the seven kinds, each a tool, also in ☰ > Forms and sign > Create fields and the command
/// search.
#[test]
fn create_fields_is_in_forms_and_sign_the_menu_and_the_search() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    app.band = Band::Forms;
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(
        node(&tree, "Create fields — Planned").is_none(),
        "still Planned"
    );
    let button = (tree.nodes.iter()).find(|(_, n)| n.label() == Some("Create fields"));
    let usable = button.is_some_and(|(_, n)| !n.is_disabled());
    assert!(usable, "no Create fields button");
    click_named(&mut app, &ctx, "Create fields");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for (kind, name, _) in KINDS {
        assert!(tool_item(&tree, name).is_some(), "no {name} in the menu");
        let act = tool(kind);
        assert_eq!(crate::menu::category(act), "Forms and sign", "{name}");
        assert_eq!(crate::menu::submenu(act), Some("Create fields"), "{name}");
        let found = actions::palette_matches(name).iter().any(|a| a.act == act);
        assert!(found, "{name} not in the command search");
    }
    let at = tool_item(&tree, "Checkbox").expect("no Checkbox");
    window(&mut app, &ctx, 1400.0, click_at(at));
    settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].ed.tool, Tool::Field(NewField::Checkbox));
}

/// Where the item of tool `name` is in an open menu: a radio item, on while its tool is.
fn tool_item(tree: &egui::accesskit::TreeUpdate, name: &str) -> Option<egui::Pos2> {
    let radio = |n: &egui::accesskit::Node| n.role() == egui::accesskit::Role::RadioButton;
    let (_, n) = (tree.nodes.iter()).find(|(_, n)| radio(n) && n.label() == Some(name))?;
    let b = n.bounds()?;
    Some(egui::pos2(
        ((b.x0 + b.x1) / 2.0) as f32,
        ((b.y0 + b.y1) / 2.0) as f32,
    ))
}

/// Each field tool makes its kind of field by a drag, at the box dragged, and by a click,
/// of the usual size with its top left corner at the click; named as Acrobat names them,
/// selected and shown in the inspector under Form field, the tool staying on. A radio
/// button put down while another is selected joins its group.
#[test]
fn each_field_tool_makes_its_kind_by_a_drag_or_a_click() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let first = [
        "Text1",
        "Checkbox1",
        "Group1",
        "Dropdown1",
        "List1",
        "Button1",
        "Signature1",
    ];
    let second = [
        "Text2",
        "Checkbox2",
        "Group1",
        "Dropdown2",
        "List2",
        "Button2",
        "Signature2",
    ];
    for (i, (kind, what, (w, h))) in KINDS.into_iter().enumerate() {
        let (x, y) = (60.0 + 280.0 * (i % 2) as f32, 40.0 + 130.0 * (i / 2) as f32);
        run(&mut app, &ctx, tool(kind));
        drag_page(&mut app, &ctx, (x, y), (x + 120.0, y + 30.0), false);
        let (id, b) = widget(&app, first[i]);
        assert!(near(b, [x, y, x + 120.0, y + 30.0]), "{what}: {b:?}");
        let f = made(&app).into_iter().find(|f| f.name == first[i]).unwrap();
        assert!(is_kind(&f.kind, kind), "{what}: {:?}", f.kind);
        assert_eq!(selected_field(&app), Some((0, id)), "{what}: not selected");
        assert_eq!(
            app.tabs[0].ed.tool,
            Tool::Field(kind),
            "{what}: the tool went"
        );
        assert_eq!(inspector::title(&app.tabs[0]), "Form field", "{what}");

        click_page(&mut app, &ctx, (x, y + 50.0), false);
        let f = made(&app).into_iter().find(|f| f.name == second[i]);
        let f = f.unwrap_or_else(|| panic!("{what}: no {}", second[i]));
        let b = f.widgets.last().unwrap().bbox;
        assert!(near(b, [x, y + 50.0, x + w, y + 50.0 + h]), "{what}: {b:?}");
        let id = f.widgets.last().unwrap().id;
        assert_eq!(selected_field(&app), Some((0, id)), "{what}: not selected");
    }
    let group = made(&app).into_iter().find(|f| f.name == "Group1").unwrap();
    assert_eq!(group.widgets.len(), 2, "the second button didn't join");
}

/// A new field's name is ready to type over: typed and Enter, it is the field's name, one
/// undo step; the click that puts the next field down keeps the typing too. A name another
/// field has is refused, said, and the field keeps its own.
#[test]
fn a_new_fields_name_is_typed_over_and_kept() {
    let (ctx, _) = paragraphs::new_app();
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, tool(NewField::Text));
    let (min, k) = ty.page(&mut app);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    ty.click(&mut app, at(100.0, 100.0));
    assert_eq!(names(&app), ["Text1"]);
    let before = steps(&app);
    ty.text(&mut app, "Surname");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(names(&app), ["Surname"]);
    assert_eq!(steps(&app), before + 1, "one undo step");
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(names(&app), ["Text1"]);
    run(&mut app, &ctx, Act::Redo);
    assert_eq!(names(&app), ["Surname"]);

    ty.click(&mut app, at(100.0, 150.0));
    ty.text(&mut app, "Given name");
    ty.click(&mut app, at(100.0, 200.0));
    assert_eq!(names(&app), ["Surname", "Given name", "Text1"]);
    ty.text(&mut app, "Surname");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(names(&app), ["Surname", "Given name", "Text1"]);
    let Dialog::Message(title, said) = &app.dialog else {
        panic!("the taken name not said");
    };
    assert_eq!(title, "Error");
    assert!(said.contains("Surname"), "not said: {said:?}");
    // Its box shows the field's name again.
    let tree = ty.pause(&mut app);
    let name = (tree.nodes.iter()).find(|(_, n)| n.label() == Some("Name"));
    assert_eq!(name.and_then(|(_, n)| n.value()), Some("Text1"));
}

/// A name typed for a new field is kept when another field is clicked next, which selects
/// that one before the box can see the keyboard go.
#[test]
fn a_name_typed_is_kept_when_another_field_is_clicked() {
    let (ctx, _) = paragraphs::new_app();
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, tool(NewField::Text));
    let (min, k) = ty.page(&mut app);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    ty.click(&mut app, at(100.0, 100.0));
    ty.click(&mut app, at(100.0, 150.0));
    ty.text(&mut app, "Phone");
    ty.click(&mut app, at(110.0, 110.0));
    assert_eq!(names(&app), ["Text1", "Phone"]);
    assert_eq!(selected_field(&app), Some((0, widget(&app, "Text1").0)));
}

/// Radio buttons put down one after another make one group; Esc lets the selected one go,
/// so the next starts a group of its own, the tool staying on until a second Esc.
#[test]
fn radio_buttons_join_the_selected_ones_group_until_esc() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    run(&mut app, &ctx, tool(NewField::Radio));
    click_page(&mut app, &ctx, (100.0, 100.0), false);
    click_page(&mut app, &ctx, (100.0, 130.0), false);
    let groups: Vec<(String, usize)> = (made(&app).into_iter())
        .map(|f| (f.name, f.widgets.len()))
        .collect();
    assert_eq!(groups, [("Group1".to_string(), 2)]);
    tap(&mut app, &ctx, Key::Escape);
    assert_eq!(selected_field(&app), None, "Esc kept it");
    assert_eq!(app.tabs[0].ed.tool, Tool::Field(NewField::Radio));
    click_page(&mut app, &ctx, (100.0, 160.0), false);
    assert_eq!(names(&app), ["Group1", "Group2"]);
    tap(&mut app, &ctx, Key::Escape);
    tap(&mut app, &ctx, Key::Escape);
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);
}

/// With the arrow, a click on a field selects it, not the page beneath; a drag moves it,
/// snapping its edge to another field's (with Alt, as dragged); a handle resizes it; the
/// arrow keys nudge it; Delete removes it. Each is one undo step. A click on a shape still
/// selects the shape.
#[test]
fn with_the_arrow_a_field_is_selected_moved_resized_nudged_and_deleted() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    let a = text_field(&mut app, &ctx, [100.0, 250.0, 244.0, 272.0]);
    text_field(&mut app, &ctx, [180.0, 330.0, 280.0, 352.0]);
    run(&mut app, &ctx, Act::Tool(Tool::Select));
    click_page(&mut app, &ctx, (172.0, 261.0), false);
    assert_eq!(selected_field(&app), Some((0, a)));
    assert!(app.tabs[0].ed.selection.objects().is_none());

    // Its left edge dragged to 282 snaps onto the other field's right one, at 280 (nothing
    // else on the page is as near).
    let before = steps(&app);
    drag_with(&mut app, &ctx, (172.0, 261.0), (354.0, 261.0), NONE);
    let b = widget(&app, "Text1").1;
    assert!(near(b, [280.0, 250.0, 424.0, 272.0]), "not snapped: {b:?}");
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(selected_field(&app), Some((0, a)), "let go");
    run(&mut app, &ctx, Act::Undo);
    let alt = egui::Modifiers::ALT;
    drag_with(&mut app, &ctx, (172.0, 261.0), (354.0, 261.0), alt);
    let b = widget(&app, "Text1").1;
    assert!(
        near(b, [282.0, 250.0, 426.0, 272.0]),
        "snapped with Alt: {b:?}"
    );
    run(&mut app, &ctx, Act::Undo);

    // Its right handle.
    drag_with(&mut app, &ctx, (244.0, 261.0), (262.0, 261.0), alt);
    let b = widget(&app, "Text1").1;
    assert!(near(b, [100.0, 250.0, 262.0, 272.0]), "not resized: {b:?}");

    let before = steps(&app);
    tap(&mut app, &ctx, Key::ArrowRight);
    let b = widget(&app, "Text1").1;
    assert!(near(b, [101.0, 250.0, 263.0, 272.0]), "not nudged: {b:?}");
    assert_eq!(steps(&app), before + 1);

    tap(&mut app, &ctx, Key::Delete);
    assert_eq!(names(&app), ["Text2"]);
    assert_eq!(selected_field(&app), None);
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(names(&app), ["Text1", "Text2"]);

    // The red shape, under the arrow as before.
    click_page(&mut app, &ctx, (340.0, 90.0), false);
    assert_eq!(held(&app), Some((0, vec![0])));
    assert_eq!(selected_field(&app), None);
}

/// With a field tool on, a field dragged snaps to the page's objects, as with the arrow: its
/// right edge dragged to 298 onto the red shape's left one, at 300.
#[test]
fn a_field_dragged_with_a_field_tool_snaps_to_objects() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    text_field(&mut app, &ctx, [100.0, 250.0, 244.0, 272.0]);
    run(&mut app, &ctx, tool(NewField::Checkbox));
    drag_with(&mut app, &ctx, (172.0, 261.0), (226.0, 261.0), NONE);
    let b = widget(&app, "Text1").1;
    assert!(
        near(b, [156.0, 250.0, 300.0, 272.0]),
        "not snapped to the shape: {b:?}"
    );
}

/// A field's right-click menu has Lock field and Delete: locked, it stays put however it
/// is dragged, nudged or deleted, and its menu offers Unlock field instead, which frees it.
#[test]
fn a_locked_field_stays_put_until_unlocked() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let a = text_field(&mut app, &ctx, [100.0, 100.0, 244.0, 122.0]);
    run(&mut app, &ctx, Act::Tool(Tool::Select));
    let tree = right_click(&mut app, &ctx, (172.0, 111.0));
    assert_eq!(selected_field(&app), Some((0, a)));
    assert!(listed(&tree, "Lock field"), "no Lock field");
    // Its label ends with its shortcut.
    let delete = |n: &egui::accesskit::Node| {
        n.label()
            .is_some_and(|l| l.starts_with("Delete the selection "))
    };
    assert!(tree.nodes.iter().any(|(_, n)| delete(n)), "no Delete");
    assert!(!listed(&tree, "Unlock field"));
    click_item(&mut app, &ctx, "Lock field");
    settle(&mut app, &ctx);
    let locked = |app: &App| app.tabs[0].pdf.field_properties(a).unwrap().locked;
    assert!(locked(&app), "not locked");

    drag_page(&mut app, &ctx, (172.0, 111.0), (222.0, 161.0), false);
    tap(&mut app, &ctx, Key::ArrowRight);
    tap(&mut app, &ctx, Key::Delete);
    let b = widget(&app, "Text1").1;
    assert!(near(b, [100.0, 100.0, 244.0, 122.0]), "moved: {b:?}");

    let tree = right_click(&mut app, &ctx, (172.0, 111.0));
    assert!(listed(&tree, "Unlock field"), "no Unlock field");
    assert!(!listed(&tree, "Lock field"));
    click_item(&mut app, &ctx, "Unlock field");
    settle(&mut app, &ctx);
    assert!(!locked(&app), "still locked");
    drag_page(&mut app, &ctx, (172.0, 111.0), (222.0, 161.0), true);
    let b = widget(&app, "Text1").1;
    assert!(near(b, [150.0, 150.0, 294.0, 172.0]), "didn't move: {b:?}");
}

/// A signature field holding a signature is selected with the arrow but never moved or
/// deleted.
#[test]
fn a_signed_signature_field_stays_put() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let t = &mut app.tabs[0];
    let mut s = None;
    assert!(t.edit(&ctx, |p| {
        let id = p.add_form_field(0, NewField::Signature, [100.0, 100.0, 280.0, 144.0], None)?;
        let sig = p.doc.add_object(lopdf::dictionary! { "Type" => "Sig" });
        p.doc.get_dictionary_mut(id)?.set("V", sig);
        s = Some((0, id));
        Ok(())
    }));
    run(&mut app, &ctx, Act::Tool(Tool::Select));
    click_page(&mut app, &ctx, (190.0, 122.0), false);
    assert_eq!(selected_field(&app), s);
    drag_page(&mut app, &ctx, (190.0, 122.0), (240.0, 172.0), false);
    tap(&mut app, &ctx, Key::Delete);
    let b = widget(&app, "Signature1").1;
    assert!(near(b, [100.0, 100.0, 280.0, 144.0]), "moved: {b:?}");
}

/// Filling is as it was: a click with the read tool types in a field, a click with the
/// arrow selects it, and Ctrl+click with the arrow types in it.
#[test]
fn fields_are_still_filled_with_the_read_tool_and_ctrl_click() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let a = text_field(&mut app, &ctx, [100.0, 100.0, 244.0, 122.0]);
    click_page(&mut app, &ctx, (172.0, 111.0), false);
    let typing = |app: &App| app.tabs[0].ed.form.typing_in();
    assert_eq!(typing(&app), Some(("Text1".to_string(), 0)), "read tool");
    tap(&mut app, &ctx, Key::Escape);
    run(&mut app, &ctx, Act::Tool(Tool::Select));
    click_page(&mut app, &ctx, (172.0, 111.0), false);
    assert_eq!((typing(&app), selected_field(&app)), (None, Some((0, a))));
    let (min, k) = page_on_screen(&mut app, &ctx);
    let p = min + egui::vec2(172.0, 111.0) * k;
    let ctrl = egui::Modifiers::COMMAND;
    window_held(&mut app, &ctx, vec![egui::Event::PointerMoved(p)], ctrl);
    window_held(&mut app, &ctx, vec![press(p, true)], ctrl);
    window_held(&mut app, &ctx, vec![press(p, false)], ctrl);
    window_held(&mut app, &ctx, vec![], NONE);
    settle(&mut app, &ctx);
    assert_eq!(typing(&app), Some(("Text1".to_string(), 0)), "Ctrl+click");
}

/// Every field is outlined while a form is made, with a field tool or the arrow, and not
/// while reading or typing.
#[test]
fn fields_are_outlined_while_a_form_is_made() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    for (act, on) in [
        (Act::Tool(Tool::Read), false),
        (Act::Tool(Tool::Text), false),
        (tool(NewField::List), true),
        (Act::Tool(Tool::Select), true),
    ] {
        run(&mut app, &ctx, act);
        assert_eq!(app.tabs[0].ed.outlining(), on, "{act:?}");
    }
}

/// An XFA-only form's fields can't be made: the six tools are greyed.
#[test]
fn fields_cant_be_made_in_an_xfa_only_form() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let usable = |app: &App| (actions::get(tool(NewField::Text)).enabled)(&app.state(&ctx));
    assert!(usable(&app));
    let t = &mut app.tabs[0];
    assert!(t.edit(&ctx, |p| {
        let xfa = lopdf::dictionary! {
            "Fields" => Vec::<lopdf::Object>::new(),
            "XFA" => lopdf::Object::string_literal("<xdp/>")
        };
        p.doc.catalog_mut()?.set("AcroForm", xfa);
        Ok(())
    }));
    settle(&mut app, &ctx);
    assert!(!usable(&app), "usable in an XFA-only form");
    let why = actions::why_not(&app.state(&ctx), actions::get(tool(NewField::Text)));
    assert!(why.contains("XFA"), "{why}");
}

/// Fields made with the tools are saved, read again and filled.
#[test]
fn fields_made_with_the_tools_are_saved_and_filled() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    run(&mut app, &ctx, tool(NewField::Text));
    click_page(&mut app, &ctx, (100.0, 100.0), false);
    run(&mut app, &ctx, tool(NewField::Checkbox));
    click_page(&mut app, &ctx, (100.0, 150.0), false);
    let bytes = app.tabs[0].pdf.to_bytes().unwrap();
    let mut back = Pdf::from_bytes(&bytes, None).unwrap();
    back.set_field("Text1", FieldValue::Text("Walrus".into()))
        .unwrap();
    back.set_field("Checkbox1", FieldValue::Check(true))
        .unwrap();
    let again = Pdf::from_bytes(&back.to_bytes().unwrap(), None).unwrap();
    let values: Vec<(String, FieldValue)> = (again.form_fields().into_iter())
        .map(|f| (f.name, f.value))
        .collect();
    let want = [
        ("Text1".to_string(), FieldValue::Text("Walrus".into())),
        ("Checkbox1".to_string(), FieldValue::Check(true)),
    ];
    assert_eq!(values, want);
}
