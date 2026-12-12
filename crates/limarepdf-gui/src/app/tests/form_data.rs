//! Form data (#233): Import form data… and Export form data… through the window, in both
//! formats, the values that don't fit named, and form data files dropped on the window.

use super::form_making::{run, steps};
use super::forms::mixed_form;
use super::*;
use limarepdf_core::{DataFormat, FieldValue};
use lopdf::{dictionary, Object};

fn new_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    ctx
}

/// [`mixed_form`] filled in: Ann Lee's name, Colour Otter brown, Terms ticked and Size M.
fn filled_form() -> Pdf {
    let mut p = mixed_form();
    let pick = |s: &str| FieldValue::Choice(vec![s.into()]);
    for (name, v) in [
        ("First name", FieldValue::Text("Ann".into())),
        ("Last name", FieldValue::Text("Lee".into())),
        ("Colour", pick("Otter brown")),
        ("Terms", FieldValue::Check(true)),
        ("Size", pick("M")),
    ] {
        p.set_field(name, v).unwrap();
    }
    p
}

/// Every field's value, by name, in the form's order.
fn values(pdf: &Pdf) -> Vec<(String, FieldValue)> {
    (pdf.form_fields().into_iter())
        .map(|f| (f.name, f.value))
        .collect()
}

/// Field `name`'s value in the tab in front.
fn value(app: &App, name: &str) -> FieldValue {
    app.tabs[app.active].pdf.form_field(name).unwrap().value
}

/// The message shown, as its title and text.
fn message(app: &App) -> Option<(&str, &str)> {
    match &app.dialog {
        Dialog::Message(title, text) => Some((title.as_str(), text.as_str())),
        _ => None,
    }
}

/// The tab of the file at `path` brought to the front, its page drawn (which reads its form).
fn to_front(app: &mut App, ctx: &egui::Context, path: &Path) {
    let tab = app
        .tabs
        .iter()
        .position(|t| t.path.as_deref() == Some(path));
    app.active = tab.expect("the file's tab");
    settle(app, ctx);
}

/// A file dropped on the window, as the windowing system gives it.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// `files` dropped on the window, then the window settled.
fn drop_files(app: &mut App, ctx: &egui::Context, files: &[PathBuf]) {
    let dropped = (files.iter())
        .map(|p| Arc::new(Dropped(p.clone())) as Arc<dyn egui::DroppedFile + Send + Sync>)
        .collect();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, TEST_HEIGHT),
        )),
        dropped_files: dropped,
        ..Default::default()
    };
    let mut frame = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut frame));
    out.textures_delta.clear();
    settle(app, ctx);
}

/// A form's values exported, FDF the first time, then in the format the name chosen ends
/// in, remembered for the next time, name the PDF by its file's name; each file fills a blank
/// copy of the form in again through Import form data…, every value as filled in, as one
/// undo step, which Undo takes back whole.
#[test]
fn values_go_out_and_come_back_in_both_formats() {
    let ctx = new_ctx();
    let dir = test_dir("form-data");
    let (blank, filled) = (dir.join("blank.pdf"), dir.join("filled.pdf"));
    mixed_form().save(&blank).unwrap();
    filled_form().save(&filled).unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    open_and_wait(&mut app, &ctx, &filled, 1);
    assert_eq!(app.settings.form_data_format, DataFormat::Fdf);

    // A name without an ending is given FDF's, the first time.
    SAVE_AS.with(|s| s.set(Some(dir.join("values"))));
    run(&mut app, &ctx, Act::ExportFormData);
    assert_eq!(message(&app), None);
    let fdf = dir.join("values.fdf");
    let bytes = std::fs::read(&fdf).unwrap();
    assert!(bytes.starts_with(b"%FDF-1.2"));
    assert!(String::from_utf8_lossy(&bytes).contains("(filled.pdf)"));
    assert!(
        app.status.starts_with("Exported 12 field values to "),
        "{}",
        app.status
    );
    // A name ending in the other's extension is written in it, and that is remembered.
    SAVE_AS.with(|s| s.set(Some(dir.join("values.xfdf"))));
    run(&mut app, &ctx, Act::ExportFormData);
    let xfdf = dir.join("values.xfdf");
    let text = std::fs::read_to_string(&xfdf).unwrap();
    assert!(text.contains("<f href=\"filled.pdf\"/>"), "{text}");
    assert_eq!(app.settings.form_data_format, DataFormat::Xfdf);
    SAVE_AS.with(|s| s.set(Some(dir.join("again"))));
    run(&mut app, &ctx, Act::ExportFormData);
    assert!(std::fs::read(dir.join("again.xfdf"))
        .unwrap()
        .starts_with(b"<?xml"));

    open_and_wait(&mut app, &ctx, &blank, 2);
    to_front(&mut app, &ctx, &blank);
    let empty = values(&app.tabs[app.active].pdf);
    let want = values(&filled_form());
    assert_ne!(empty, want);
    for data in [&fdf, &xfdf] {
        let before = steps(&app);
        PICK_FILE.with(|s| s.set(Some(data.clone())));
        run(&mut app, &ctx, Act::ImportFormData);
        assert_eq!(message(&app), None, "{data:?}");
        assert_eq!(steps(&app), before + 1, "{data:?}: one undo step");
        assert_eq!(values(&app.tabs[app.active].pdf), want, "{data:?}");
        assert_eq!(value(&app, "Size"), FieldValue::Choice(vec!["M".into()]));
        run(&mut app, &ctx, Act::Undo);
        assert_eq!(values(&app.tabs[app.active].pdf), empty, "{data:?}: undone");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A data file's values that don't fit are each named, those that do filled in as one undo
/// step, and what the file holds besides values said, not taken. A file of which nothing fits
/// changes nothing and leaves no undo step; a file that isn't form data is refused, saying so.
#[test]
fn what_doesnt_fit_is_named_and_nothing_filled_is_no_change() {
    let ctx = new_ctx();
    let dir = test_dir("form-data-problems");
    let blank = dir.join("blank.pdf");
    mixed_form().save(&blank).unwrap();
    let fdf = |name: &str, body: &str| -> PathBuf {
        let path = dir.join(name);
        let file = format!(
            "%FDF-1.2\n1 0 obj\n<</FDF<<{body}>>>>\nendobj\ntrailer\n<</Root 1 0 R>>\n%%EOF\n"
        );
        std::fs::write(&path, file).unwrap();
        path
    };
    let some = fdf(
        "some.fdf",
        "/Fields[<</T(First name)/V(Ann)>><</T(Colour)/V(Purple)>><</T(Nowhere)/V(x)>>]\
         /JavaScript<</Doc[(a)(app.alert\\(1\\))]>>",
    );
    let none = fdf("none.fdf", "/Fields[<</T(Colour)/V(Purple)>>]");
    let notes = dir.join("notes.xfdf");
    std::fs::write(&notes, "Ann, Lee").unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    open_and_wait(&mut app, &ctx, &blank, 1);
    let before = steps(&app);

    PICK_FILE.with(|s| s.set(Some(some)));
    run(&mut app, &ctx, Act::ImportFormData);
    let (title, text) = message(&app).expect("a message");
    assert_eq!(title, "Import form data");
    for said in [
        "Filled in 1 field from \u{201c}some.fdf\u{201d}. 2 values weren't filled in:",
        "\n• \"Nowhere\" isn't a field of this form",
        "\n• \"Purple\" isn't one of the choices",
        "\n\nIt holds scripts or actions: none was run",
        "\n\nUndo takes the whole import back.",
    ] {
        assert!(text.contains(said), "{said}: {text}");
    }
    assert_eq!(steps(&app), before + 1);
    assert_eq!(value(&app, "First name"), FieldValue::Text("Ann".into()));
    let saved = saved_pdf(&app.tabs[0]);
    assert!(
        saved.doc.catalog().unwrap().get(b"Names").is_err(),
        "no script added"
    );
    app.dialog = Dialog::None;

    let state = app.tabs[0].state();
    PICK_FILE.with(|s| s.set(Some(none)));
    run(&mut app, &ctx, Act::ImportFormData);
    let (_, text) = message(&app).expect("a message");
    assert!(
        text.starts_with(
            "Nothing was filled in from \u{201c}none.fdf\u{201d}. 1 value wasn't filled in:"
        ),
        "{text}"
    );
    assert!(!text.contains("Undo"), "{text}");
    assert_eq!(steps(&app), before + 1, "no undo step");
    assert!(app.tabs[0].state() == state, "nothing changed");
    app.dialog = Dialog::None;

    PICK_FILE.with(|s| s.set(Some(notes)));
    run(&mut app, &ctx, Act::ImportFormData);
    let (_, text) = message(&app).expect("a message");
    assert!(
        text.starts_with(
            "\u{201c}notes.xfdf\u{201d} couldn't be imported: this isn't a form data file"
        ),
        "{text}"
    );
    assert!(text.ends_with("Nothing was changed."), "{text}");
    assert!(app.tabs[0].state() == state, "nothing changed");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Form data files dropped on the window fill the form in front in, as Import form data…
/// does. Dropped with no document open, on a document without a form or on an XFA-only form,
/// or two at once, a message says why not and nothing changes; the commands are greyed
/// saying the same.
#[test]
fn dropped_form_data_fills_the_form_in_or_says_why_not() {
    let ctx = new_ctx();
    let dir = test_dir("form-data-drop");
    let (form, plain, xfa) = (
        dir.join("form.pdf"),
        dir.join("plain.pdf"),
        dir.join("xfa.pdf"),
    );
    mixed_form().save(&form).unwrap();
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    p.save(&plain).unwrap();
    let only = dictionary! {
        "Fields" => Vec::<Object>::new(),
        "XFA" => Object::string_literal("<xdp/>"),
    };
    p.doc.catalog_mut().unwrap().set("AcroForm", only);
    p.save(&xfa).unwrap();
    let data = dir.join("data.xfdf");
    std::fs::write(
        &data,
        "<?xml version=\"1.0\"?><xfdf xmlns=\"http://ns.adobe.com/xfdf/\"><fields>\
         <field name=\"First name\"><value>Dropped</value></field></fields></xfdf>",
    )
    .unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let said = |app: &App| message(app).map(|(_, text)| text.to_string());

    drop_files(&mut app, &ctx, std::slice::from_ref(&data));
    let intro = "\u{201c}data.xfdf\u{201d} holds form data, which fills in a form.";
    assert_eq!(said(&app), Some(format!("{intro} Open a document first.")));
    app.dialog = Dialog::None;

    let import = actions::get(Act::ImportFormData);
    let export = actions::get(Act::ExportFormData);
    for (path, why) in [
        (&plain, "This document has no form fields."),
        (
            &xfa,
            "This form was made for Adobe Reader (an XFA form): only Adobe software can fill \
             it in or export its values. The Form fields view shows its answers, read only.",
        ),
    ] {
        let tabs = app.tabs.len() + 1;
        open_and_wait(&mut app, &ctx, path, tabs);
        to_front(&mut app, &ctx, path);
        let state = app.tabs[app.active].state();
        drop_files(&mut app, &ctx, std::slice::from_ref(&data));
        assert_eq!(said(&app), Some(format!("{intro} {why}")), "{path:?}");
        assert!(app.tabs[app.active].state() == state, "{path:?}");
        app.dialog = Dialog::None;
        let c = app.state(&ctx);
        for a in [import, export] {
            assert!(!(a.enabled)(&c), "{path:?}");
            assert_eq!(actions::why_not(&c, a), why, "{path:?}");
        }
    }

    open_and_wait(&mut app, &ctx, &form, 3);
    to_front(&mut app, &ctx, &form);
    let c = app.state(&ctx);
    assert!((import.enabled)(&c) && (export.enabled)(&c));
    let state = app.tabs[app.active].state();
    drop_files(&mut app, &ctx, &[data.clone(), data.clone()]);
    let (_, text) = message(&app).expect("a message");
    assert!(
        text.starts_with("Drop one form data file at a time"),
        "{text}"
    );
    assert!(app.tabs[app.active].state() == state);
    app.dialog = Dialog::None;

    let before = steps(&app);
    drop_files(&mut app, &ctx, std::slice::from_ref(&data));
    assert_eq!(message(&app), None);
    assert_eq!(
        value(&app, "First name"),
        FieldValue::Text("Dropped".into())
    );
    assert_eq!(steps(&app), before + 1);
    std::fs::remove_dir_all(&dir).unwrap();
}
