//! Push buttons (#401): pressed with a click or the keyboard, each kind of action done as
//! the app does it, a reset or a show or hide one undo step, and what a press leaves undone
//! said.

use super::form_making::{run, steps};
use super::*;
use limarepdf_core::FieldValue;
use lopdf::{dictionary, Dictionary, Object};

const NONE: egui::Modifiers = egui::Modifiers::NONE;

fn test_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    ctx
}

/// A box `w` by `h` points with its top left at (`x`, `y`), y down on a US Letter page, as
/// a `/Rect`.
fn rect(x: f32, y: f32, w: f32, h: f32) -> Object {
    let top = 792.0 - y;
    vec![x.into(), (top - h).into(), (x + w).into(), top.into()].into()
}

/// The buttons of [`buttons_form`], left to right, with what each does (its `/A`).
fn buttons() -> Vec<(&'static str, Dictionary)> {
    let text = Object::string_literal;
    let script = dictionary! { "S" => "JavaScript", "JS" => text("app.alert('hi');") };
    let mail = dictionary! { "FS" => "URL", "F" => text("mailto:forms@example.org") };
    let hide = dictionary! { "S" => "Hide", "T" => text("Note") };
    let help = dictionary! { "S" => "URI", "URI" => text("https://example.org/help") };
    let load = dictionary! { "S" => "ImportData", "F" => text("answers.fdf") };
    let send = dictionary! { "S" => "SubmitForm", "F" => mail, "Flags" => 256 };
    let mixed = dictionary! { "S" => "ResetForm", "Next" => script };
    vec![
        ("Clear", dictionary! { "S" => "ResetForm" }),
        ("Hide note", hide),
        ("Print", dictionary! { "S" => "Named", "N" => "Print" }),
        ("Help", help),
        ("Next", dictionary! { "S" => "Named", "N" => "NextPage" }),
        ("Load", load),
        ("Send", send),
        ("Mixed", mixed),
    ]
}

/// A form of two US Letter pages: on the first, the text fields Name (by default "Ann") and
/// Note, then a row of [`buttons`].
fn buttons_form() -> Pdf {
    let mut p = Pdf::new();
    for i in 0..2 {
        p.insert_blank(i, 612.0, 792.0).unwrap();
    }
    let page = p.page_ids()[0];
    let text = Object::string_literal;
    let mut fields = vec![
        dictionary! { "FT" => "Tx", "T" => text("Name"), "DV" => text("Ann"), "V" => text("Ann"), "Rect" => rect(72.0, 40.0, 260.0, 22.0) },
        dictionary! { "FT" => "Tx", "T" => text("Note"), "Rect" => rect(72.0, 80.0, 260.0, 22.0) },
    ];
    for (i, (name, a)) in buttons().into_iter().enumerate() {
        fields.push(dictionary! {
            "FT" => "Btn", "Ff" => 1 << 16, "T" => text(name), "A" => a,
            "Rect" => rect(40.0 + 66.0 * i as f32, 140.0, 60.0, 22.0),
        });
    }
    let ids: Vec<Object> = (fields.into_iter())
        .map(|mut d| {
            d.set("Type", "Annot");
            d.set("Subtype", "Widget");
            d.set("F", 4);
            d.set("P", page);
            p.doc.add_object(d).into()
        })
        .collect();
    let on_page = p.doc.get_dictionary_mut(page).unwrap();
    on_page.set("Annots", ids.clone());
    let form = dictionary! { "Fields" => ids, "DA" => text("/Helv 0 Tf 0 g") };
    p.doc.catalog_mut().unwrap().set("AcroForm", form);
    p
}

/// An app with [`buttons_form`] open, settled.
fn opened_form(ctx: &egui::Context) -> App {
    super::ocr_correct::opened(ctx, buttons_form(), false)
}

fn text_of(app: &App, name: &str) -> String {
    match app.tabs[app.active].pdf.form_field(name).unwrap().value {
        FieldValue::Text(t) => t,
        v => panic!("{name}: {v:?}"),
    }
}

/// Whether field `name`'s widget is shown on screen.
fn shown(pdf: &Pdf, name: &str) -> bool {
    pdf.form_field(name).unwrap().widgets[0].on_screen()
}

/// A typed value is kept by the click on a reset button, and the reset is an undo step of
/// its own after it: Undo brings the typing back.
#[test]
fn a_reset_button_resets_the_form_as_one_undo_step() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = opened_form(&ctx);
    ty.click_field(&mut app, "Name", 0);
    ty.key(&mut app, Key::End, NONE);
    ty.text(&mut app, " Bob");
    let before = steps(&app);
    ty.click_field(&mut app, "Clear", 0);
    assert_eq!(text_of(&app, "Name"), "Ann");
    assert_eq!(steps(&app), before + 2, "the typing kept, then the reset");
    assert_eq!(toast(&app).as_deref(), Some("Reset the form"));
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(text_of(&app, "Name"), "Ann Bob");
}

/// A press changing the form keeps the view where it is, as filling a field in does, and so
/// do Reset form and importing form data: before, each took it back to the top of the page,
/// away from the button clicked.
#[test]
fn a_press_keeps_the_view_where_it_is() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = opened_form(&ctx);
    // Zoomed in, with the page's top out of view and the buttons in it.
    app.tabs[0].set_zoom(2.0);
    app.tabs[0].go_to_at(0, 100.0);
    ty.pause(&mut app);
    let before = app.tabs[0].place();
    assert_eq!(before.0, 0);
    assert!(before.1 > 40.0, "not scrolled: {before:?}");
    let kept = |app: &App, what: &str| {
        let now = app.tabs[0].place();
        let same = now.0 == before.0 && (now.1 - before.1).abs() < 1.0;
        assert!(same, "{what}: {before:?} then {now:?}");
    };
    ty.click_field(&mut app, "Clear", 0);
    assert_eq!(toast(&app).as_deref(), Some("Reset the form"));
    kept(&app, "a reset button");
    ty.click_field(&mut app, "Hide note", 0);
    assert!(!shown(&app.tabs[0].pdf, "Note"), "Note still shown");
    kept(&app, "a hide button");
    run(&mut app, &ctx, Act::ResetForm);
    ty.pause(&mut app);
    kept(&app, "Reset form");

    let dir = test_dir("button-view");
    let data = dir.join("answers.fdf");
    let fdf = "%FDF-1.2\n1 0 obj\n<< /FDF << /Fields [ << /T (Name) /V (Zed) >> ] >> >>\n\
               endobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
    std::fs::write(&data, fdf).unwrap();
    app.import_form_data(&ctx, &data);
    ty.pause(&mut app);
    assert_eq!(text_of(&app, "Name"), "Zed");
    kept(&app, "importing form data");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Tab goes on from the fields to the buttons that do something, where Clear field is greyed,
/// and Space presses the one with the keyboard: Hide note hides Note, saved so; Undo shows it
/// again.
#[test]
fn space_presses_a_button_reached_with_tab() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = opened_form(&ctx);
    ty.click_field(&mut app, "Note", 0);
    for _ in 0..2 {
        ty.key(&mut app, Key::Tab, NONE);
        ty.pause(&mut app);
    }
    let focused = app.tabs[0].ed.form.focused_field().map(|f| f.name.clone());
    assert_eq!(focused.as_deref(), Some("Hide note"));
    // A button holds no value: Clear field is greyed, saying so.
    let clear = actions::get(Act::ClearField);
    let state = app.state(&ctx);
    assert!(!(clear.enabled)(&state), "Clear field not greyed");
    let why = actions::why_not(&state, clear);
    assert_eq!(why, "A button holds no value to clear.");
    ty.key(&mut app, Key::Space, NONE);
    ty.pause(&mut app);
    assert!(!shown(&app.tabs[0].pdf, "Note"), "Note still shown");
    let saved = app.tabs[0].pdf.clone().snapshot().unwrap();
    let back = Pdf::from_bytes(&saved, None).unwrap();
    assert!(!shown(&back, "Note"), "Note saved shown");
    run(&mut app, &ctx, Act::Undo);
    assert!(shown(&app.tabs[0].pdf, "Note"), "Undo left Note hidden");
}

/// Print opens Print, as the menu does; a web address is asked about, as a link's is; a page
/// move goes to the page, asking nothing.
#[test]
fn print_web_and_page_buttons_do_as_the_app_does() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = opened_form(&ctx);
    ty.click_field(&mut app, "Print", 0);
    assert!(matches!(app.dialog, Dialog::Print(..)), "Print isn't open");
    app.dialog = Dialog::None;
    ty.click_field(&mut app, "Help", 0);
    assert!(
        matches!(&app.dialog, Dialog::OpenLink(u) if u == "https://example.org/help"),
        "the link isn't asked about"
    );
    app.dialog = Dialog::None;
    assert_eq!(app.tabs[0].current, 0);
    ty.click_field(&mut app, "Next", 0);
    ty.pause(&mut app);
    assert_eq!(app.tabs[0].current, 1);
    assert!(matches!(app.dialog, Dialog::None));
}

/// An import button asks first, naming its file, then fills the form in from the file
/// chosen, as Import form data… does.
#[test]
fn an_import_button_asks_then_imports_the_file_chosen() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = opened_form(&ctx);
    let dir = test_dir("button-import");
    let data = dir.join("answers.xfdf");
    let xfdf = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<xfdf xmlns=\"http://ns.adobe.com/xfdf/\"><fields>",
        "<field name=\"Name\"><value>Zed</value></field></fields></xfdf>"
    );
    std::fs::write(&data, xfdf).unwrap();
    ty.click_field(&mut app, "Load", 0);
    assert!(
        matches!(&app.dialog, Dialog::ButtonImport(_, f) if f == "answers.fdf"),
        "the import isn't asked about"
    );
    PICK_FILE.with(|f| f.set(Some(data)));
    click(&mut app, &ctx, "Choose file…");
    settle(&mut app, &ctx);
    assert_eq!(text_of(&app, "Name"), "Zed");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A send button explains: Copy address copies it; Save and email writes the email at once
/// for a document saved as it is, with its folder shown, and saves one with changes first.
#[test]
fn a_send_button_explains_and_saves_then_emails() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let dir = test_dir("button-send");
    let path = dir.join("order.pdf");
    std::fs::write(&path, buttons_form().to_bytes().unwrap()).unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    open_and_wait(&mut app, &ctx, &path, 1);
    settle(&mut app, &ctx);
    EMAILED.with(|e| e.borrow_mut().clear());

    ty.click_field(&mut app, "Send", 0);
    let explained = matches!(&app.dialog, Dialog::ButtonSend(..));
    assert!(explained, "nothing explained");
    click(&mut app, &ctx, "Copy address");
    let info = app.tabs[0].info.as_deref();
    assert_eq!(info, Some("Copied forms@example.org"));

    ty.click_field(&mut app, "Send", 0);
    click(&mut app, &ctx, "Save and email");
    let mail = "mailto:forms@example.org".to_string();
    assert_eq!(EMAILED.with(|e| e.take()), [(mail.clone(), path.clone())]);

    // Changed: saved first, then the email.
    ty.click_field(&mut app, "Name", 0);
    ty.key(&mut app, Key::End, NONE);
    ty.text(&mut app, " Lee");
    ty.click_field(&mut app, "Send", 0);
    click(&mut app, &ctx, "Save and email");
    wait_for(&mut app, &ctx, |a| a.saves.is_empty());
    assert_eq!(EMAILED.with(|e| e.take()), [(mail, path.clone())]);
    let saved = Pdf::open(&path, None).unwrap();
    let name = saved.form_field("Name").unwrap().value;
    assert_eq!(name, FieldValue::Text("Ann Lee".into()));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A button that resets and runs a script resets, and says it didn't run the script.
#[test]
fn a_press_says_what_it_left_undone() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = opened_form(&ctx);
    let note = FieldValue::Text("x".into());
    app.tabs[0].pdf.set_field("Note", note).unwrap();
    app.tabs[0].ed.form.invalidate();
    ty.click_field(&mut app, "Mixed", 0);
    assert_eq!(text_of(&app, "Note"), "");
    assert_eq!(
        toast(&app).as_deref(),
        Some("Reset the form. Not done: running a script")
    );
}
