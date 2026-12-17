//! Batch 42's stage 3, journey A: finishing a form. Typing kept by Save and Save as, and a
//! form of every kind of field filled, saved and opened again, with app.rs's helpers.

use super::*;
use limarepdf_core::{FieldKind, FieldValue};
use lopdf::{dictionary, Dictionary, Object, ObjectId};

const NONE: egui::Modifiers = egui::Modifiers::NONE;

fn test_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    ctx
}

/// Takes in the results of the saves being written, then lets the window run on: the
/// whole window, so a field with the keyboard is drawn in every frame (`saves_done` draws
/// the dialogs alone, and egui lets go of a focused widget missing from a frame).
fn saved(app: &mut App, ty: &Typist) {
    wait_for(app, ty.ctx, |a| a.saves.is_empty());
    ty.pause(app);
}

/// Field `name` of the tab in front still has its text box open, holding `text`, with the
/// keyboard in it.
fn still_typing(app: &mut App, ty: &Typist, name: &str, text: &str) {
    let tree = ty.pause(app);
    let open = app.tabs[app.active].ed.form.typing_in();
    assert_eq!(open, Some((name.to_string(), 0)), "the field was closed");
    assert_eq!(
        focused_text(&tree).as_deref(),
        Some(text),
        "the keyboard isn't in the field"
    );
}

/// Typing in a form field is saved by Save (Ctrl+S) and by Save as (Ctrl+Shift+S) without
/// leaving the field first: each file has the value as typed, the tab counts as saved, the
/// file saved before keeps its own value, and the field stays open with the keyboard after
/// each, so the typing goes on there and is kept when the field is left.
#[test]
fn save_keeps_a_field_still_being_typed_in() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("save-typing");
    let (path, copy) = (dir.join("form.pdf"), dir.join("copy.pdf"));
    form_file(&path, "");
    open_and_wait(&mut app, &ctx, &path, 1);
    ty.click_field(&mut app, "Name", 0);
    ty.key(&mut app, Key::End, NONE);
    ty.text(&mut app, "Ann typed");
    ty.key(&mut app, Key::S, CTRL);
    saved(&mut app, &ty);
    assert_eq!(field_in(&path, "Name"), "Ann typed", "Save");
    assert!(!app.tabs[0].unsaved(), "saved, yet unsaved");
    still_typing(&mut app, &ty, "Name", "Ann typed");

    ty.text(&mut app, " more");
    SAVE_AS.with(|s| s.set(Some(copy.clone())));
    ty.key(&mut app, Key::S, CTRL_SHIFT);
    saved(&mut app, &ty);
    assert_eq!(field_in(&copy, "Name"), "Ann typed more", "Save as");
    assert_eq!(field_in(&path, "Name"), "Ann typed", "the first changed");
    let t = &app.tabs[0];
    assert_eq!(t.path.as_deref(), Some(copy.as_path()));
    assert!(!t.unsaved(), "saved as, yet unsaved");
    still_typing(&mut app, &ty, "Name", "Ann typed more");

    ty.text(&mut app, "!");
    ty.key(&mut app, Key::Escape, NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "Name"), "Ann typed more!");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What is typed in a drop-down list that takes typing counts as unsaved, so closing asks,
/// and Save (Ctrl+S) with the list still open saves it, as it saves a text field being
/// typed in (#441).
#[test]
fn save_keeps_what_is_typed_in_a_drop_down() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("save-drop-down");
    let path = dir.join("form.pdf");
    let mut p = mixed_form();
    let colour = (p.doc.objects.values_mut())
        .filter_map(|o| o.as_dict_mut().ok())
        .find(|d| d.get(b"T").ok() == Some(&Object::string_literal("Colour")))
        .expect("Colour");
    colour.set("Ff", (1 << 17) | (1 << 18));
    p.save(&path).unwrap();
    open_and_wait(&mut app, &ctx, &path, 1);
    ty.click_field(&mut app, "Colour", 0);
    ty.text(&mut app, "Puffin pink");
    assert!(app.tabs[0].unsaved(), "the typing doesn't count");
    ty.key(&mut app, Key::S, CTRL);
    saved(&mut app, &ty);
    let pdf = Pdf::open(&path, None).unwrap();
    let f = pdf.form_fields().into_iter().find(|f| f.name == "Colour");
    let want = FieldValue::Choice(vec!["Puffin pink".into()]);
    assert_eq!(f.map(|f| f.value), Some(want), "not saved");
    assert!(!app.tabs[0].unsaved(), "saved, yet unsaved");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// [`mixed_form`]'s text fields, top to bottom, with what is typed in each.
const TYPED: [(&str, &str); 6] = [
    ("First name", "Ann"),
    ("Last name", "Lee"),
    ("Street", "1 Shore Road"),
    ("Town", "Tofino"),
    ("Email", "ann@example.org"),
    ("Phone", "250 555 0100"),
];

/// [`mixed_form`]'s checkboxes, left to right.
const CHECKS: [&str; 3] = ["Newsletter", "Terms", "Member"];

/// Adds a widget for page `page` from `d` (its field's entries, or its parent's), shown and
/// printed.
fn widget(p: &mut Pdf, page: ObjectId, mut d: Dictionary) -> ObjectId {
    d.set("Type", "Annot");
    d.set("Subtype", "Widget");
    d.set("F", 4);
    d.set("P", page);
    p.doc.add_object(d)
}

/// A box `w` by `h` points with its top left at (`x`, `y`), y down on a US Letter page, as
/// a `/Rect`.
fn rect(x: f32, y: f32, w: f32, h: f32) -> Object {
    let top = 792.0 - y;
    vec![x.into(), (top - h).into(), (x + w).into(), top.into()].into()
}

/// A one-page form of 12 fields, all empty and within the test window's view of the page:
/// the text fields of [`TYPED`], one under another from the top; the drop-down "Colour"
/// (Walrus grey, Otter brown, Seal blue) beside the list box "Pets" (Newt, Toad, Frog);
/// the checkboxes of [`CHECKS`] in a row; and the radio group "Size" (S, M and L) in a
/// row under them.
pub(super) fn mixed_form() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let page = p.page_ids()[0];
    let text = |s: &str| Object::string_literal(s);
    let states = |on: &str| {
        let n = dictionary! { on => Object::Null, "Off" => Object::Null };
        dictionary! { "N" => n }
    };
    let mut ids = Vec::new();
    for (i, (name, _)) in TYPED.iter().enumerate() {
        let r = rect(72.0, 40.0 + 30.0 * i as f32, 260.0, 22.0);
        let d = dictionary! { "FT" => "Tx", "T" => text(name), "Rect" => r };
        ids.push(widget(&mut p, page, d));
    }
    let opts = |o: [&str; 3]| -> Vec<Object> { o.into_iter().map(text).collect() };
    let colour = dictionary! {
        "FT" => "Ch", "Ff" => 1 << 17, "T" => text("Colour"),
        "Opt" => opts(["Walrus grey", "Otter brown", "Seal blue"]),
        "Rect" => rect(72.0, 230.0, 200.0, 22.0),
    };
    ids.push(widget(&mut p, page, colour));
    let pets = dictionary! {
        "FT" => "Ch", "T" => text("Pets"), "Opt" => opts(["Newt", "Toad", "Frog"]),
        "Rect" => rect(320.0, 230.0, 200.0, 60.0),
    };
    ids.push(widget(&mut p, page, pets));
    for (i, name) in CHECKS.iter().enumerate() {
        let d = dictionary! {
            "FT" => "Btn", "T" => text(name), "AP" => states("Yes"), "AS" => "Off",
            "Rect" => rect(72.0 + 80.0 * i as f32, 310.0, 14.0, 14.0),
        };
        ids.push(widget(&mut p, page, d));
    }
    let size = p.doc.new_object_id();
    let mut fields: Vec<Object> = ids.iter().map(|&id| id.into()).collect();
    fields.push(size.into());
    let mut kids: Vec<Object> = Vec::new();
    for (i, s) in ["S", "M", "L"].into_iter().enumerate() {
        let d = dictionary! {
            "Parent" => size, "AP" => states(s), "AS" => "Off",
            "Rect" => rect(72.0 + 80.0 * i as f32, 340.0, 14.0, 14.0),
        };
        kids.push(widget(&mut p, page, d).into());
    }
    let group = dictionary! {
        "FT" => "Btn", "Ff" => 1 << 15, "T" => text("Size"), "Kids" => kids.clone(),
    };
    p.doc.objects.insert(size, Object::Dictionary(group));
    let annots: Vec<Object> = ids.iter().map(|&id| id.into()).chain(kids).collect();
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Annots", annots);
    let helv = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let form = dictionary! {
        "Fields" => fields,
        "DA" => text("/Helv 0 Tf 0 g"),
        "DR" => dictionary! { "Font" => dictionary! { "Helv" => helv } },
    };
    p.doc.catalog_mut().unwrap().set("AcroForm", form);
    p
}

/// Every field of `pdf`: its name, kind and value, in the form's order.
fn fields_of(pdf: &Pdf) -> Vec<(String, FieldKind, FieldValue)> {
    (pdf.form_fields().into_iter())
        .map(|f| (f.name, f.kind, f.value))
        .collect()
}

/// [`mixed_form`]'s fields as [`a_mixed_form_is_filled_saved_and_stays_fillable`] fills
/// them, by name: [`TYPED`], Newsletter and Member ticked (Terms not), Size M, Colour
/// Otter brown and Pets Toad.
fn filled() -> Vec<(String, FieldValue)> {
    let pick = |s: &str| FieldValue::Choice(vec![s.to_string()]);
    let mut v: Vec<(String, FieldValue)> = (TYPED.iter())
        .map(|(n, t)| (n.to_string(), FieldValue::Text(t.to_string())))
        .collect();
    v.push(("Colour".into(), pick("Otter brown")));
    v.push(("Pets".into(), pick("Toad")));
    for (n, on) in CHECKS.iter().zip([true, false, true]) {
        v.push((n.to_string(), FieldValue::Check(on)));
    }
    v.push(("Size".into(), pick("M")));
    v
}

/// Click the radio button of group `name` whose choice is `export`.
fn click_radio(app: &mut App, ty: &Typist, name: &str, export: &str) {
    let fields = app.tabs[app.active].pdf.form_fields();
    let f = fields.iter().find(|f| f.name == name).expect(name);
    let w = (f.widgets.iter()).position(|w| w.export.as_deref() == Some(export));
    let w = w.unwrap_or_else(|| panic!("no {export} in {name}"));
    ty.click_field(app, name, w);
}

/// Open the list of choice field `name` with a click, and click its option `option`.
fn choose(app: &mut App, ty: &Typist, name: &str, option: &str) {
    ty.click_field(app, name, 0);
    let tree = ty.pause(app);
    ty.click(app, middle(&tree, option));
}

/// Journey A: a form of 12 fields of every kind filled in through the window, as a person
/// fills one (clicks on the fields, typing, Tab from one text field to the next, the
/// options of a drop-down and a list box clicked), saved as a new file, the tab closed and
/// the file opened again. Every value is as it was filled in, none blank or lost; the form
/// and its fields are still there, of the same kinds and on the page (not flattened); and
/// the reopened tab takes typing and clicks again.
#[test]
fn a_mixed_form_is_filled_saved_and_stays_fillable() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("mixed-form");
    let (path, out) = (dir.join("form.pdf"), dir.join("filled.pdf"));
    mixed_form().save(&path).unwrap();
    open_and_wait(&mut app, &ctx, &path, 1);
    let made = fields_of(&app.tabs[0].pdf);
    assert_eq!(made.len(), 12, "{made:?}");

    // The text fields, with Tab from one to the next; Esc keeps the last.
    ty.click_field(&mut app, TYPED[0].0, 0);
    for (i, (name, value)) in TYPED.iter().enumerate() {
        if i > 0 {
            ty.key(&mut app, Key::Tab, NONE);
            ty.pause(&mut app);
        }
        let open = app.tabs[0].ed.form.typing_in();
        assert_eq!(open, Some((name.to_string(), 0)), "Tab to {name}");
        ty.text(&mut app, value);
    }
    ty.key(&mut app, Key::Escape, NONE);
    ty.pause(&mut app);
    choose(&mut app, &ty, "Colour", "Otter brown");
    choose(&mut app, &ty, "Pets", "Toad");
    for name in ["Newsletter", "Member"] {
        ty.click_field(&mut app, name, 0);
    }
    click_radio(&mut app, &ty, "Size", "M");
    let values = |pdf: &Pdf| -> Vec<(String, FieldValue)> {
        (fields_of(pdf).into_iter())
            .map(|(n, _, v)| (n, v))
            .collect()
    };
    let mut want = filled();
    want.sort_by(|a, b| a.0.cmp(&b.0));
    let sorted = |mut v: Vec<(String, FieldValue)>| {
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    assert_eq!(sorted(values(&saved_pdf(&app.tabs[0]))), want, "as filled");

    SAVE_AS.with(|s| s.set(Some(out.clone())));
    ty.key(&mut app, Key::S, CTRL_SHIFT);
    saved(&mut app, &ty);
    let back = Pdf::open(&out, None).expect("the saved file");
    assert_eq!(sorted(values(&back)), want, "saved");
    let kinds = |f: &[(String, FieldKind, FieldValue)]| -> Vec<(String, FieldKind)> {
        f.iter().map(|(n, k, _)| (n.clone(), k.clone())).collect()
    };
    assert_eq!(kinds(&fields_of(&back)), kinds(&made), "the fields changed");
    assert!(
        back.doc.catalog().unwrap().get(b"AcroForm").is_ok(),
        "no form"
    );
    let widgets: usize = (back.form_fields().iter()).map(|f| f.widgets.len()).sum();
    assert_eq!(widgets, 14, "widgets lost");

    // Closed and opened again: as saved, and fillable.
    close_by_button(&mut app, &ctx, "filled.pdf");
    assert!(app.tabs.is_empty(), "not closed");
    open_and_wait(&mut app, &ctx, &out, 1);
    // `close_by_button` ran egui's clock past the typist's.
    ty.time.set(ty.time.get() + 10.0);
    assert_eq!(sorted(values(&app.tabs[0].pdf)), want, "reopened");
    ty.click_field(&mut app, "Last name", 0);
    ty.key(&mut app, Key::End, NONE);
    ty.text(&mut app, "-Smith");
    ty.key(&mut app, Key::Escape, NONE);
    ty.pause(&mut app);
    ty.click_field(&mut app, "Terms", 0);
    let again = saved_pdf(&app.tabs[0]);
    let value = |name: &str| {
        let f = fields_of(&again).into_iter().find(|f| f.0 == name);
        f.map(|f| f.2).unwrap_or_else(|| panic!("no {name}"))
    };
    assert_eq!(value("Last name"), FieldValue::Text("Lee-Smith".into()));
    assert_eq!(value("Terms"), FieldValue::Check(true));
    assert_eq!(value("Town"), FieldValue::Text("Tofino".into()));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A window signing with a digital ID a Letter page of three empty signature fields, each
/// 200 by 40 points at x 72: "Shown" at y 100 (down from the top), on screen; "Off" at 200
/// and "Printed" at 300, kept off screen (NoView), the second printed.
fn signing_fields_kept_off_screen() -> (egui::Context, App) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let page = p.page_ids()[0];
    let mut ids = Vec::new();
    let fields = [("Shown", 4), ("Off", 32), ("Printed", 36)];
    for (y, (name, flags)) in [100.0, 200.0, 300.0].into_iter().zip(fields) {
        let d = dictionary! {
            "FT" => "Sig", "T" => Object::string_literal(name), "Rect" => rect(72.0, y, 200.0, 40.0),
        };
        let id = widget(&mut p, page, d);
        p.doc.get_dictionary_mut(id).unwrap().set("F", flags);
        ids.push(id);
    }
    let refs: Vec<Object> = ids.iter().map(|&id| id.into()).collect();
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Annots", refs.clone());
    p.doc
        .catalog_mut()
        .unwrap()
        .set("AcroForm", dictionary! { "Fields" => refs });
    assert!(app.add_tab(&ctx, p, None, None, false));
    settle(&mut app, &ctx);
    app.act(&ctx, Act::SignDigital);
    settle(&mut app, &ctx);
    (ctx, app)
}

/// A-07: signing with a digital ID lists only the empty signature fields on screen, not
/// those the document keeps off screen (NoView, printed or not).
#[test]
fn digital_signing_lists_only_signature_fields_on_screen() {
    let (_ctx, app) = signing_fields_kept_off_screen();
    let listed: Vec<&str> = (app.tabs[0].ed.digital_fields.iter())
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(listed, ["Shown"]);
}

/// A-07: with a digital ID, a click on the place of a signature field kept off screen
/// asks for a field or a box, as a click anywhere else on the page does; a click on the
/// field shown opens the signing window for it.
#[test]
fn digital_signing_takes_a_click_only_on_a_field_on_screen() {
    let (ctx, mut app) = signing_fields_kept_off_screen();
    let ask = "Click inside an empty signature field, or drag a box where the signature goes.";
    for (name, y) in [("Off", 220.0), ("Printed", 320.0)] {
        click_page(&mut app, &ctx, (172.0, y), false);
        assert!(app.sign_window.is_none(), "{name} was taken for signing");
        let tree = settle(&mut app, &ctx);
        let said = (tree.nodes.iter()).any(|(_, n)| n.value() == Some(ask));
        assert!(said, "{name}: nothing said");
    }
    click_page(&mut app, &ctx, (172.0, 120.0), false);
    let w = app.sign_window.as_ref().expect("no signing window");
    assert_eq!(w.place, SignPlace::Field("Shown".into()));
    // The fields kept off screen are empty still, so signing can't lock the document
    // (#429), as the window knows from the document.
    assert!(!w.offers_document_lock());
}

/// PB-39: a drop-down reached with Tab, from the text field before it, opens its list
/// with Space, and with Enter, as a click opens it. Shift+Tab from the first field goes
/// round to the last, the radio button L, and Space chooses it.
#[test]
fn a_field_reached_with_tab_from_a_text_box_takes_its_keys() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("drop-down-keys");
    let path = dir.join("form.pdf");
    mixed_form().save(&path).unwrap();
    open_and_wait(&mut app, &ctx, &path, 1);
    for key in [Key::Space, Key::Enter] {
        ty.click_field(&mut app, "Phone", 0);
        ty.key(&mut app, Key::Tab, NONE);
        let tree = ty.pause(&mut app);
        let form = &app.tabs[0].ed.form;
        let at = form.focused_field().map(|f| f.name.as_str());
        assert_eq!(at, Some("Colour"), "Tab, for {key:?}");
        assert!(form.ringed(), "no ring, for {key:?}");
        assert!(node(&tree, "Otter brown").is_none(), "open before {key:?}");
        ty.key(&mut app, key, NONE);
        let tree = ty.pause(&mut app);
        assert!(!app.tabs[0].ed.form.ringed(), "still a ring after {key:?}");
        assert!(
            node(&tree, "Otter brown").is_some(),
            "{key:?} didn't open the list"
        );
        ty.key(&mut app, Key::Escape, NONE);
        ty.pause(&mut app);
    }

    ty.click_field(&mut app, "First name", 0);
    ty.key(&mut app, Key::Tab, egui::Modifiers::SHIFT);
    ty.pause(&mut app);
    let form = &app.tabs[0].ed.form;
    let at = form.focused_field().map(|f| f.name.as_str());
    assert_eq!(at, Some("Size"), "Shift+Tab");
    assert!(form.ringed(), "no ring after Shift+Tab");
    ty.key(&mut app, Key::Space, NONE);
    ty.pause(&mut app);
    let size = fields_of(&app.tabs[0].pdf)
        .into_iter()
        .find(|f| f.0 == "Size");
    assert_eq!(
        size.map(|f| f.2),
        Some(FieldValue::Choice(vec!["L".into()]))
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// #401: Tab and Shift+Tab go on from a field with a ring (a checkbox ticked), as from a text
/// field: egui, with none of its own widgets focused, took the key for its first or last one
/// first, and the ring stayed put.
#[test]
fn tab_goes_on_from_a_field_with_a_ring() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = super::ocr_correct::opened(&ctx, mixed_form(), false);
    let at = |app: &App| {
        let f = app.tabs[0].ed.form.focused_field();
        f.map(|f| f.name.clone())
    };
    ty.click_field(&mut app, "Terms", 0);
    assert_eq!(at(&app).as_deref(), Some("Terms"));
    assert!(app.tabs[0].ed.form.ringed(), "no ring on Terms");
    ty.key(&mut app, Key::Tab, NONE);
    ty.pause(&mut app);
    assert_eq!(at(&app).as_deref(), Some("Member"), "Tab");
    ty.key(&mut app, Key::Tab, egui::Modifiers::SHIFT);
    ty.pause(&mut app);
    assert_eq!(at(&app).as_deref(), Some("Terms"), "Shift+Tab");
    let focused = ctx.memory(|m| m.focused());
    assert_eq!(focused, None, "a widget took the keyboard");
}

/// Sets `entries` on the field called `name` in `p`.
pub(super) fn set_on(p: &mut Pdf, name: &str, entries: Dictionary) {
    let id = (p.doc.objects.iter())
        .find(|(_, o)| {
            let t = o.as_dict().ok().and_then(|d| d.get(b"T").ok());
            t.and_then(|t| t.as_str().ok()) == Some(name.as_bytes())
        })
        .map(|(&id, _)| id)
        .unwrap_or_else(|| panic!("no {name}"));
    let d = p.doc.get_dictionary_mut(id).unwrap();
    for (k, v) in entries {
        d.set(k, v);
    }
}

/// #232: a field's standard checks are done as it is typed in, in the window. A letter typed
/// in a number field is taken back, a note under the field saying why; a number is kept, as
/// typed. A date its field can't read isn't kept, by leaving the field or by Save, which
/// doesn't go ahead: the field keeps the keyboard and the note says why, and Esc puts back
/// what the field held.
#[test]
fn typing_its_checks_refuse_is_said_under_the_field_and_not_saved() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("refused-typing");
    let path = dir.join("form.pdf");
    let js = |s: &str| dictionary! { "S" => "JavaScript", "JS" => Object::string_literal(s) };
    let mut pdf = mixed_form();
    let number = dictionary! {
        "F" => js("AFNumber_Format(2, 0, 0, 0, \"\", true);"),
        "K" => js("AFNumber_Keystroke(2, 0, 0, 0, \"\", true);"),
    };
    set_on(&mut pdf, "Phone", dictionary! { "AA" => number });
    let date = dictionary! { "K" => js("AFDate_KeystrokeEx(\"yyyy/mm/dd\");") };
    set_on(&mut pdf, "Town", dictionary! { "AA" => date });
    let own = dictionary! { "K" => js("app.beep(0);"), "C" => js("event.value = 2;") };
    set_on(&mut pdf, "Email", dictionary! { "AA" => own });
    pdf.save(&path).unwrap();
    open_and_wait(&mut app, &ctx, &path, 1);

    // The inspector says how the field shows its value and what it takes, and which of its
    // scripts don't run.
    ty.click_field(&mut app, "Email", 0);
    let tree = ty.pause(&mut app);
    let own = "Its own script to check what is typed doesn't run here.";
    assert!(shown(&tree, own).is_some(), "no note of its scripts");
    ty.key(&mut app, Key::Escape, NONE);
    ty.pause(&mut app);
    ty.click_field(&mut app, "Phone", 0);
    ty.pause(&mut app);
    let facts = inspector::field_facts(&app.tabs[0]).unwrap();
    let rows = [
        ("Shown as", "1,234.50".to_string()),
        ("Takes", "A number, such as 1234.56".to_string()),
    ];
    assert_eq!(facts[4..], rows);
    ty.text(&mut app, "12");
    ty.text(&mut app, "a");
    let tree = ty.pause(&mut app);
    let number = "This field takes a number, such as 1234.56.";
    assert!(shown(&tree, number).is_some(), "no note");
    ty.text(&mut app, "34.5");
    let tree = ty.pause(&mut app);
    assert!(shown(&tree, number).is_none(), "the note stayed");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "Phone"), "1234.5");

    let before = std::fs::read(&path).unwrap();
    ty.click_field(&mut app, "Town", 0);
    ty.text(&mut app, "soon");
    ty.key(&mut app, Key::S, CTRL);
    saved(&mut app, &ty);
    assert!(std::fs::read(&path).unwrap() == before, "saved");
    still_typing(&mut app, &ty, "Town", "soon");
    let tree = ty.pause(&mut app);
    let date = "This field takes a date written as yyyy/mm/dd, such as ";
    assert!(shown(&tree, date).is_some(), "no note");
    ty.key(&mut app, Key::Tab, NONE);
    still_typing(&mut app, &ty, "Town", "soon");

    ty.key(&mut app, Key::Escape, NONE);
    ty.pause(&mut app);
    assert_eq!(app.tabs[0].ed.form.typing_in(), None);
    assert_eq!(saved_field(&app.tabs[0], "Town"), "");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// #427: a field its form says doesn't scroll (Acrobat's Scroll long text unticked) takes no
/// more than it shows, as in Acrobat: typing stops once the text fills it, a note under it
/// saying so (Q1 A); a paste takes what fits; Backspace still deletes. One of several lines
/// takes as many lines as its height holds. A field that scrolls takes it all. Failed first
/// on the old code, which took everything.
#[test]
fn a_field_that_doesnt_scroll_takes_only_what_fits() {
    const DO_NOT_SCROLL: i64 = 1 << 23;
    const MULTILINE: i64 = 1 << 12;
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = mixed_form();
    let size = || Object::string_literal("/Helv 12 Tf 0 g");
    // Town a field of 16 points whose widget is written at 12, as BC's FIN 401 has its
    // fields: shown while typed as written, not in the field's size.
    let text = |s: &str| Object::string_literal(s);
    let named = |d: &Dictionary| d.get(b"T").and_then(Object::as_str).ok() == Some(b"Town");
    let town = (pdf.doc.objects.iter())
        .find(|(_, o)| o.as_dict().is_ok_and(named))
        .map(|(&id, _)| id)
        .unwrap();
    let parent = pdf.doc.add_object(dictionary! {
        "T" => text("Town"), "FT" => "Tx", "Ff" => DO_NOT_SCROLL,
        "DA" => text("/Helv 16 Tf 0 g"), "Kids" => vec![town.into()],
    });
    let w = pdf.doc.get_dictionary_mut(town).unwrap();
    w.remove(b"T");
    w.remove(b"FT");
    w.set("DA", size());
    w.set("Parent", parent);
    let form = pdf.doc.catalog_mut().unwrap().get_mut(b"AcroForm").unwrap();
    let fields = form.as_dict_mut().unwrap().get_mut(b"Fields").unwrap();
    for f in fields.as_array_mut().unwrap() {
        if f.as_reference().ok() == Some(town) {
            *f = parent.into();
        }
    }
    let street = dictionary! { "Ff" => DO_NOT_SCROLL | MULTILINE, "DA" => size() };
    set_on(&mut pdf, "Street", street);
    set_on(&mut pdf, "Email", dictionary! { "DA" => size() });
    let mut app = super::ocr_correct::opened(&ctx, pdf, false);
    let fits = |app: &App, name: &str, text: &str| {
        let pdf = &app.tabs[0].pdf;
        let w = pdf.form_field(name).unwrap().widgets[0].id;
        let s = pdf.field_setting(name, w).unwrap();
        s.fits(text, pdf.language().as_deref())
    };
    let full = "This field is full.";

    // Typed a letter at a time: stops when full, and says so.
    ty.click_field(&mut app, "Town", 0);
    for _ in 0..40 {
        ty.text(&mut app, "W");
    }
    let tree = ty.pause(&mut app);
    assert!(shown(&tree, full).is_some(), "no note");
    // All of it in view, from the box's left: not scrolled.
    let run = egui::accesskit::Role::TextRun;
    let typed = |role: bool| {
        let n = (tree.nodes.iter()).find(|(_, n)| {
            (n.role() == run) == role && n.value().is_some_and(|v| v.starts_with("WWW"))
        });
        n.and_then(|(_, n)| n.bounds()).expect("the typing").x0
    };
    let (at, left) = (typed(true), typed(false));
    assert!(at >= left, "scrolled: {at} in a box at {left}");
    ty.key(&mut app, Key::Backspace, NONE);
    let tree = ty.pause(&mut app);
    assert!(shown(&tree, full).is_none(), "the note stayed");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    let town = saved_field(&app.tabs[0], "Town");
    let n = town.chars().count();
    assert!(n > 10 && n < 39, "{n} kept");
    let one_more = fits(&app, "Town", &format!("{town}W"));
    assert!(one_more, "Backspace took nothing");
    assert!(!fits(&app, "Town", &format!("{town}WW")), "it wasn't full");

    // A paste: what fits, on as many lines as the field holds (one, at 12 points in 22).
    ty.click_field(&mut app, "Street", 0);
    let long = "W".repeat(40);
    ty.frame(&mut app, vec![egui::Event::Paste(long.clone())]);
    ty.key(&mut app, Key::Tab, NONE);
    ty.pause(&mut app);
    let street = saved_field(&app.tabs[0], "Street");
    assert!(street.len() < 40 && long.starts_with(&street), "{street:?}");
    assert!(fits(&app, "Street", &street));
    assert!(!fits(&app, "Street", &format!("{street}W")));

    // A field that scrolls takes it all.
    ty.click_field(&mut app, "Email", 0);
    ty.frame(&mut app, vec![egui::Event::Paste(long.clone())]);
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "Email"), long);
}

/// The screen bounds of the text starting with `text` that `tree` shows, if it does: the
/// whole text's, not one of its lines' (a text run, as egui gives each line of a label).
pub(super) fn shown(tree: &egui::accesskit::TreeUpdate, text: &str) -> Option<egui::Rect> {
    let run = egui::accesskit::Role::TextRun;
    let (_, n) = (tree.nodes.iter())
        .find(|(_, n)| n.role() != run && n.value().is_some_and(|v| v.starts_with(text)))?;
    let b = n.bounds()?;
    Some(egui::Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    ))
}

/// #230: while a field has the keyboard the inspector is headed Form field and shows that
/// field: its name, kind, page and whether it is required, its length when it sets one,
/// its description, and Clear field, with the form's commands folded under Form; of each
/// kind [`mixed_form`] has. Back to the document's view once the field is left. Failed
/// first on the old code, headed Document (D-14 kept that heading over the document's
/// rows, the field's own to come).
#[test]
fn the_inspector_shows_the_field_typed_in() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let mut pdf = mixed_form();
    let about = "Your given name, as on your passport";
    let first = dictionary! {
        "TU" => Object::string_literal(about), "Ff" => 1 << 1, "MaxLen" => 20,
    };
    set_on(&mut pdf, "First name", first);
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let row = |k: &'static str, v: &str| (k, v.to_string());
    let rows = |name: &str, kind: &str, required: &str| {
        vec![
            row("Name", name),
            row("Kind", kind),
            row("Page", "1"),
            row("Required", required),
        ]
    };
    let mut first = rows("First name", "Text field", "Yes");
    first.push(row("Length", "Up to 20 characters"));
    let cases = [
        ("First name", 0, first),
        ("Last name", 0, rows("Last name", "Text field", "No")),
        ("Newsletter", 0, rows("Newsletter", "Checkbox", "No")),
        ("Size", 1, rows("Size", "Radio button", "No")),
        ("Colour", 0, rows("Colour", "Drop-down list", "No")),
        ("Pets", 0, rows("Pets", "List box", "No")),
    ];
    for (name, widget, rows) in cases {
        ty.click_field(&mut app, name, widget);
        let tree = ty.pause(&mut app);
        assert_eq!(inspector::title(&app.tabs[0]), "Form field", "{name}");
        assert_eq!(inspector::field_facts(&app.tabs[0]), Some(rows), "{name}");
        let clear = node(&tree, "Clear field").is_some();
        assert!(clear, "{name}: no Clear field");
        assert!(node(&tree, "Form").is_some(), "{name}: no Form section");
        let described = shown(&tree, about).is_some();
        assert_eq!(described, name == "First name", "{name}: the description");
        ty.key(&mut app, Key::Escape, NONE);
        ty.pause(&mut app);
    }
    // Esc leaves a text field: the document's view again, without the field's.
    ty.click_field(&mut app, "Last name", 0);
    ty.key(&mut app, Key::Escape, NONE);
    let tree = ty.pause(&mut app);
    assert!(app.tabs[0].ed.form.focused_field().is_none(), "still in it");
    assert_eq!(inspector::title(&app.tabs[0]), "Document");
    assert_eq!(inspector::field_facts(&app.tabs[0]), None);
    let clear = node(&tree, "Clear field").is_some();
    assert!(!clear, "Clear field, no field");
}

/// #230: a value too long for its row in the inspector, a long field name (forms made with
/// Adobe's tools have them) or a kind's words in the panel's first width, goes on to the
/// lines below, whole, between its label and the panel's edge, the labels where a short
/// value's are; rows of one line stay evenly spaced, as they open and after a wrapped one.
/// Cut short, a kind read "Text field, several ..." (#230's picture); not wrapped at all, a
/// long name pushed the labels about 500 points left, out of the panel; wrapped in a
/// layout that filled the row's height, a row tall once (on the grid's first frame, its
/// column narrow) stayed tall, seen in the retaken Fill and sign and Editable text pictures.
#[test]
fn a_long_value_wraps_in_its_row() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let long = "ApplicantFamilyNameAsShownOnThePassportOrOtherTravelDocument";
    let mut pdf = mixed_form();
    let named = dictionary! { "T" => Object::string_literal(long) };
    set_on(&mut pdf, "Town", named);
    set_on(&mut pdf, "Street", dictionary! { "Ff" => 1 << 12 });
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    // From the Name label to Kind's, and from Kind's to Required's (two rows) halved.
    let pitch = |tree: &egui::accesskit::TreeUpdate| {
        let y = |t: &str| shown(tree, t).expect(t).center().y;
        (y("Kind") - y("Name"), (y("Required") - y("Kind")) / 2.0)
    };
    ty.click_field(&mut app, "Last name", 0);
    let tree = ty.pause(&mut app);
    let (first, rest) = pitch(&tree);
    assert!((first - rest).abs() < 0.5, "rows {first} and {rest} apart");
    let labels = shown(&tree, "Name").expect("the Name row").min.x;
    let edge = shown(&tree, "Last name").expect("the name").max.x;
    let cases = [
        (long, "Name", "ApplicantFamily"),
        ("Street", "Kind", "Text field, several lines"),
    ];
    for (field, row, value) in cases {
        ty.click_field(&mut app, field, 0);
        let tree = ty.pause(&mut app);
        assert_eq!(inspector::title(&app.tabs[0]), "Form field");
        let label = shown(&tree, row).expect("the row");
        let v = shown(&tree, value).expect("the value");
        assert_eq!(label.min.x, labels, "{field}: the labels moved");
        assert!(v.min.x >= label.max.x, "{field}: {v:?} runs over {label:?}");
        let inside = v.max.x <= edge + 0.5;
        assert!(inside, "{field}: {v:?} past the panel's edge {edge}");
        let lines = v.height() > 1.5 * label.height();
        assert!(lines, "{field}: {v:?} on one line, cut short");
    }
    ty.key(&mut app, Key::Escape, NONE);
    ty.pause(&mut app);
    ty.click_field(&mut app, "Last name", 0);
    let tree = ty.pause(&mut app);
    let again = pitch(&tree);
    assert_eq!(again, (first, rest), "the rows moved after a wrapped value");
}

/// #232: a total on the second page follows what is typed on the first, as one undo step,
/// which one undo takes back whole; a field that rounds what is typed in it rounds it, and
/// the inspector says it is worked out.
#[test]
fn a_total_follows_typing_and_one_undo_takes_both_back() {
    use super::form_making::{run, steps};
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let mut pdf = mixed_form();
    pdf.insert_blank(1, 612.0, 792.0).unwrap();
    let second = pdf.page_ids()[1];
    let js = |s: &str| dictionary! { "S" => "JavaScript", "JS" => Object::string_literal(s) };
    let sum = "AFSimple_Calculate(\"SUM\", new Array(\"First name\", \"Last name\"));";
    let total = dictionary! {
        "FT" => "Tx", "T" => Object::string_literal("Total"), "Ff" => 1,
        "Rect" => rect(72.0, 40.0, 200.0, 22.0), "AA" => dictionary! { "C" => js(sum) },
    };
    let total = widget(&mut pdf, second, total);
    let page = pdf.doc.get_dictionary_mut(second).unwrap();
    page.set("Annots", vec![total.into()]);
    let round = dictionary! { "C" => js("event.value = Math.round(event.value * 100) / 100;") };
    set_on(&mut pdf, "Street", dictionary! { "AA" => round });
    let street = (pdf.form_fields().into_iter())
        .find(|f| f.name == "Street")
        .map(|f| f.widgets[0].id)
        .unwrap();
    let af = pdf.doc.catalog().unwrap().get(b"AcroForm").unwrap().clone();
    let af = pdf.doc.dereference(&af).unwrap().0;
    let co: Vec<Object> = vec![total.into(), ObjectId::from(street).into()];
    let form = match af {
        Some(id) => pdf.doc.get_dictionary_mut(id).unwrap(),
        None => {
            let entry = pdf.doc.catalog_mut().unwrap().get_mut(b"AcroForm").unwrap();
            entry.as_dict_mut().unwrap()
        }
    };
    let fields = form.get_mut(b"Fields").unwrap().as_array_mut().unwrap();
    fields.push(total.into());
    form.set("CO", co);
    assert!(app.add_tab(&ctx, pdf, None, None, false));

    ty.click_field(&mut app, "First name", 0);
    ty.text(&mut app, "12.5");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "Total"), "12.5");
    let before = steps(&app);
    ty.click_field(&mut app, "Last name", 0);
    ty.text(&mut app, "1,5");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(saved_field(&app.tabs[0], "Total"), "14");
    run(&mut app, &ctx, Act::Undo);
    let t = &app.tabs[0];
    let both = (saved_field(t, "Last name"), saved_field(t, "Total"));
    assert_eq!(both, (String::new(), "12.5".into()));

    ty.click_field(&mut app, "Street", 0);
    ty.pause(&mut app);
    let facts = inspector::field_facts(&app.tabs[0]).unwrap();
    let own = ("Worked out", "By a script of its own".to_string());
    assert_eq!(facts.last(), Some(&own));
    ty.text(&mut app, "2.345");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "Street"), "2.35");
}

/// The fields of [`hybrid_form`], by their names in the form.
const NAME: &str = "form1[0].Page1[0].Name[0]";
const NOTE: &str = "form1[0].Page1[0].Note[0]";
const COUNT: &str = "form1[0].Page1[0].Count[0]";
const CLEAR: &str = "form1[0].Page1[0].Clear[0]";

/// A one-page hybrid form (#236), as Adobe's form designer makes them: the text fields
/// [`NAME`], which its XFA part's data keeps, [`NOTE`], which it keeps no value for, and
/// [`COUNT`], which an XFA script works out, one under another; then [`CLEAR`], a button of
/// no action of its own, which resets the form through its XFA click script.
fn hybrid_form() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let page = p.page_ids()[0];
    let mut ids: Vec<Object> = Vec::new();
    for (i, name) in [NAME, NOTE, COUNT, CLEAR].into_iter().enumerate() {
        let r = rect(72.0, 40.0 + 30.0 * i as f32, 260.0, 22.0);
        let mut d = dictionary! { "FT" => "Tx", "T" => Object::string_literal(name), "Rect" => r };
        if name == CLEAR {
            d.set("FT", "Btn");
            d.set("Ff", 1 << 16);
        }
        ids.push(widget(&mut p, page, d).into());
    }
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Annots", ids.clone());
    let template = r#"<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
<subform name="form1"><subform name="Page1">
<field name="Name"><ui><textEdit/></ui></field>
<field name="Note"><ui><textEdit/></ui><bind match="none"/></field>
<field name="Count"><ui><numericEdit/></ui><calculate><script>Name.rawValue.length</script></calculate></field>
<field name="Clear"><ui><button/></ui><bind match="none"/><event activity="click"><script contentType="application/x-javascript">xfa.host.resetData();</script></event></field>
</subform></subform></template>"#;
    let data = r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/">
<xfa:data><form1><Page1><Name/><Count/></Page1></form1></xfa:data></xfa:datasets>"#;
    let preamble = r#"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">"#;
    let mut xfa = Vec::new();
    for (name, body) in [
        ("preamble", preamble),
        ("template", template),
        ("datasets", data),
        ("postamble", "</xdp:xdp>"),
    ] {
        let s = lopdf::Stream::new(dictionary! {}, body.as_bytes().to_vec());
        xfa.push(Object::string_literal(name));
        xfa.push(p.doc.add_object(s).into());
    }
    let helv = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let form = dictionary! {
        "Fields" => ids,
        "DA" => Object::string_literal("/Helv 0 Tf 0 g"),
        "DR" => dictionary! { "Font" => dictionary! { "Helv" => helv } },
        "XFA" => xfa,
    };
    p.doc.catalog_mut().unwrap().set("AcroForm", form);
    p
}

/// #236: the inspector says a hybrid form's XFA part is kept for Adobe Reader, as it is
/// once a value its data keeps is typed; that a value it can't keep took it away, and why;
/// that Undo put it back; and that Adobe Reader works out a field its XFA scripts do.
#[test]
fn the_inspector_says_what_became_of_a_hybrid_form_s_xfa_part() {
    use super::form_making::run;
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, hybrid_form(), None, None, false));
    ty.pause(&mut app);
    let xfa = |app: &App| {
        let facts = inspector::document_facts(&app.tabs[0], crate::units::Unit::Pt);
        (facts.iter().find(|r| r.0 == "XFA part")).map(|r| r.1.clone())
    };
    let kept = Some("Kept, for Adobe Reader".to_string());
    assert_eq!(xfa(&app), kept);

    ty.click_field(&mut app, COUNT, 0);
    ty.pause(&mut app);
    let facts = inspector::field_facts(&app.tabs[0]).unwrap();
    let by = "By Adobe Reader, with the form's XFA scripts".to_string();
    assert_eq!(facts.last(), Some(&("Worked out", by)));
    ty.key(&mut app, Key::Escape, NONE);
    ty.pause(&mut app);

    ty.click_field(&mut app, NAME, 0);
    ty.text(&mut app, "Ada");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], NAME), "Ada");
    assert_eq!(xfa(&app), kept);

    ty.click_field(&mut app, NOTE, 0);
    ty.text(&mut app, "x");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], NOTE), "x");
    let removed = format!("Removed, as it keeps no value for the field \"{NOTE}\"");
    assert_eq!(xfa(&app), Some(removed));
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(saved_field(&app.tabs[0], NOTE), "");
    assert_eq!(xfa(&app), kept);
}

/// A one-page form made for Adobe Reader alone (#236), as Adobe's form designer and Reader
/// write them: no fields of its own, its XFA part's template, data and saved state (the
/// `form` packet). An applicant's name, PIN (a password), agreement, size and a note kept
/// outside the data; a table of two children.
fn xfa_only_form() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let template = r#"<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
<subform name="form1"><subform name="Applicant">
<field name="Name"><ui><textEdit/></ui><caption><value><text>Your name</text></value></caption></field>
<field name="Pin"><ui><passwordEdit/></ui></field>
<field name="Agree"><ui><checkButton/></ui><items><text>1</text><text>0</text></items><assist><toolTip>I agree</toolTip></assist></field>
<exclGroup name="Size"><field><ui><checkButton shape="round"/></ui><items><text>S</text></items><caption><value><text>Small</text></value></caption></field><field><ui><checkButton shape="round"/></ui><items><text>L</text></items><caption><value><text>Large</text></value></caption></field></exclGroup>
<field name="Note"><ui><textEdit/></ui><bind match="none"/></field>
</subform><subform name="Kids"><subform name="Kid"><occur min="1" max="-1"/><field name="First"><ui><textEdit/></ui></field></subform></subform>
</subform></template>"#;
    let data = r#"<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data>
<form1><Applicant><Name>Ada</Name><Pin>1234</Pin><Agree>1</Agree><Size>L</Size></Applicant>
<Kids><Kid><First>Bo</First></Kid><Kid><First>Cy</First></Kid></Kids></form1></xfa:data></xfa:datasets>"#;
    let state = r#"<form xmlns="http://www.xfa.org/schema/xfa-form/2.8/"><subform name="form1">
<subform name="Applicant"><field name="Note"><value><text>kept aside</text></value></field></subform></subform></form>"#;
    let mut xfa = Vec::new();
    for (name, body) in [("template", template), ("datasets", data), ("form", state)] {
        let s = lopdf::Stream::new(dictionary! {}, body.as_bytes().to_vec());
        xfa.push(Object::string_literal(name));
        xfa.push(p.doc.add_object(s).into());
    }
    let form = dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => xfa };
    p.doc.catalog_mut().unwrap().set("AcroForm", form);
    p
}

/// #236: a form made for Adobe Reader alone has its answers listed, read only, in the Form
/// fields view its notice's Show answers opens: under their sections, a table's rows numbered
/// from 1, each its question and answer, a password hidden; right-click Copy answer copies
/// one. The inspector counts them; Import and Export form data stay greyed, pointing at the
/// view, which has no order buttons.
#[test]
fn an_xfa_only_form_s_answers_are_shown_read_only() {
    let ctx = test_ctx();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, xfa_only_form(), None, None, false));
    settle(&mut app, &ctx);
    click_named(&mut app, &ctx, "Show answers");
    let tree = settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].side, Side::FormFields);
    let rows = [
        "Applicant",
        "Your name: Ada",
        "Pin: ••••",
        "I agree: Ticked",
        "Size: Large",
        "Note: kept aside",
        "Kids › Kid, row 1",
        "First: Bo",
        "Kids › Kid, row 2",
        "First: Cy",
    ];
    // A heading is a label, its words its value; an answer is named.
    let y = |name: &str| {
        use egui::accesskit::{Node, Role};
        let is =
            |n: &Node| n.role() != Role::TextRun && [n.label(), n.value()].contains(&Some(name));
        let found = tree.nodes.iter().find(|(_, n)| is(n));
        let bounds = found.and_then(|(_, n)| n.bounds());
        bounds.unwrap_or_else(|| panic!("no {name}")).y0
    };
    for pair in rows.windows(2) {
        assert!(y(pair[0]) < y(pair[1]), "{pair:?}");
    }
    assert!(node(&tree, "Order by rows").is_none());

    // Right-click an answer: Copy answer copies it; the password's can't be.
    let menu = |app: &mut App, name: &str| {
        let p = middle(&settle(app, &ctx), name);
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        let events = vec![egui::Event::PointerMoved(p), button(true), button(false)];
        window(app, &ctx, 1400.0, events);
        settle(app, &ctx)
    };
    let tree = menu(&mut app, "Your name: Ada");
    let p = middle(&tree, "Copy answer");
    window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    let copied = copied_by(&mut app, &ctx, vec![press(p, true), press(p, false)]);
    assert_eq!(copied, ["Ada"]);
    settle(&mut app, &ctx);
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Escape, NONE)]);
    let tree = menu(&mut app, "Pin: ••••");
    let p = middle(&tree, "Copy answer");
    window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    let copied = copied_by(&mut app, &ctx, vec![press(p, true), press(p, false)]);
    assert!(copied.is_empty(), "{copied:?}");

    let facts = inspector::document_facts(&app.tabs[0], crate::units::Unit::Pt);
    let fact = |k: &str| (facts.iter().find(|r| r.0 == k)).map(|r| r.1.as_str());
    assert_eq!(fact("Answers"), Some("7, read only"));
    assert_eq!(fact("Form"), Some("For Adobe Reader alone (XFA)"));
    let state = app.state(&ctx);
    for act in [Act::ImportFormData, Act::ExportFormData] {
        assert!(!(actions::get(act).enabled)(&state), "{act:?}");
        let why = actions::why_not(&state, actions::get(act));
        let pointed = why.contains("The Form fields view shows its answers");
        assert!(pointed, "{why}");
    }
}

/// #236: a hybrid form's button that resets the form through its XFA click script resets it
/// when pressed, as Adobe Reader does, and the XFA part is kept, its data emptied with it.
#[test]
fn a_hybrid_form_s_xfa_reset_button_resets_it() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, hybrid_form(), None, None, false));
    ty.pause(&mut app);
    ty.click_field(&mut app, NAME, 0);
    ty.text(&mut app, "Ada");
    ty.click_field(&mut app, CLEAR, 0);
    ty.pause(&mut app);
    assert_eq!(toast(&app).as_deref(), Some("Reset the form"));
    assert_eq!(saved_field(&app.tabs[0], NAME), "");
    let pdf = &app.tabs[0].pdf;
    assert!(pdf.has_xfa(), "{:?}", pdf.xfa_removed());
}
