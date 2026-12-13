//! Filling in a form from the commands, as people do it: the band's, the menus' and the
//! inspector's field commands clicked after typing in a text field (#448).

use super::forms::mixed_form;
use super::*;
use limarepdf_core::FieldValue;
use lopdf::{dictionary, Object};

const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// The field with the keyboard in the tab in front.
pub(super) fn at(app: &App) -> Option<String> {
    let f = app.tabs[app.active].ed.form.focused_field();
    f.map(|f| f.name.clone())
}

/// The window's control called `name` clicked, as the pointer clicks it.
fn click_named(app: &mut App, ty: &Typist, name: &str) {
    let tree = ty.pause(app);
    ty.click(app, middle(&tree, name));
}

/// Fill fields ▾'s item `item` clicked: the menu opened with a click on its arrow, then
/// the item (whose name ends with its shortcut's place).
fn from_fill_fields(app: &mut App, ty: &Typist, item: &str) {
    click_named(app, ty, "Fill fields options");
    let tree = ty.pause(app);
    let named = |n: &egui::accesskit::Node| n.label().is_some_and(|l| l.trim() == item);
    let (_, n) = (tree.nodes.iter()).find(|(_, n)| named(n)).expect(item);
    assert!(!n.is_disabled(), "{item} is greyed");
    let b = n.bounds().expect(item);
    let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    ty.click(app, at);
}

/// #448: after typing in a text field, Forms and sign > Fill fields (its main part runs Next
/// field) goes on to the field after it, and Fill fields ▾ > Previous field back to it,
/// though the click took the keyboard from the field's box; Fill fields ▾ > Clear field is
/// there to use, and empties the field, the typing kept first, so Undo gives back what the
/// field showed; the inspector's Clear field the same. Failed first on the old code: no field
/// had the keyboard after Fill fields.
#[test]
fn the_field_commands_go_on_from_the_field_typed_in() {
    let ctx = egui::Context::default();
    let ty = Typist::new(&ctx);
    let mut app = super::ocr_correct::opened(&ctx, mixed_form(), false);
    app.band = Band::Forms;
    ty.click_field(&mut app, "Town", 0);
    ty.text(&mut app, "Tofino");
    click_named(&mut app, &ty, "Fill fields");
    let town = |app: &App| saved_field(&app.tabs[0], "Town");
    assert_eq!(town(&app), "Tofino", "the typing lost");
    assert_eq!(at(&app).as_deref(), Some("Email"), "Fill fields");
    ty.text(&mut app, "ann@example.org");
    from_fill_fields(&mut app, &ty, "Previous field");
    assert_eq!(at(&app).as_deref(), Some("Town"), "Previous field");
    assert_eq!(saved_field(&app.tabs[0], "Email"), "ann@example.org");

    ty.key(&mut app, Key::End, NONE);
    ty.text(&mut app, " BC");
    from_fill_fields(&mut app, &ty, "Clear field");
    assert_eq!(town(&app), "", "Clear field from the menu");
    assert_eq!(at(&app).as_deref(), Some("Town"), "the field let go");
    ty.key(&mut app, Key::Z, CTRL);
    ty.pause(&mut app);
    assert_eq!(town(&app), "Tofino BC", "Undo");

    ty.click_field(&mut app, "Town", 0);
    ty.key(&mut app, Key::End, NONE);
    ty.text(&mut app, ", Canada");
    click_named(&mut app, &ty, "Clear field");
    ty.pause(&mut app);
    assert_eq!(town(&app), "", "the inspector's Clear field");
    let tree = ty.pause(&mut app);
    assert_ne!(
        focused_text(&tree).as_deref(),
        Some("Tofino BC, Canada"),
        "the box still shows the typing"
    );
    ty.key(&mut app, Key::Escape, NONE);
    ty.key(&mut app, Key::Z, CTRL);
    ty.pause(&mut app);
    let back = town(&app);
    assert_eq!(back, "Tofino BC, Canada", "Undo after the inspector's");
}

/// #448: Clear field with typing the field's checks refuse (a date it can't read) still in
/// its box clears the field, and the typing and the note with it: the typing it removes
/// doesn't stop it.
#[test]
fn clear_field_clears_typing_its_checks_refuse() {
    let ctx = egui::Context::default();
    let ty = Typist::new(&ctx);
    let mut pdf = mixed_form();
    let js = |s: &str| dictionary! { "S" => "JavaScript", "JS" => Object::string_literal(s) };
    let date = dictionary! { "K" => js("AFDate_KeystrokeEx(\"yyyy/mm/dd\");") };
    super::forms::set_on(&mut pdf, "Town", dictionary! { "AA" => date });
    pdf.set_field("Town", FieldValue::Text("2026/12/13".into()))
        .unwrap();
    let mut app = super::ocr_correct::opened(&ctx, pdf, false);
    ty.click_field(&mut app, "Town", 0);
    ty.key(&mut app, Key::A, CTRL);
    ty.text(&mut app, "soon");
    ty.key(&mut app, Key::Tab, NONE);
    let tree = ty.pause(&mut app);
    let note = "This field takes a date written as yyyy/mm/dd, such as ";
    assert!(super::forms::shown(&tree, note).is_some(), "no note");
    assert_eq!(at(&app).as_deref(), Some("Town"), "the field was left");
    click_named(&mut app, &ty, "Clear field");
    let tree = ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "Town"), "", "not cleared");
    let shown = super::forms::shown(&tree, note);
    assert!(shown.is_none(), "the note stayed");
    let typed = app.tabs[0].ed.form.typed_text().unwrap_or_default();
    assert_eq!(typed, "", "the typing stayed");
}
