//! Form data (#233): Import form data… and Export form data… through the window, in both
//! formats, the values that don't fit named, and form data files dropped on the window. Sheets
//! (#428): CSV and tab-delimited text out and in, a row chosen of several, and Gather form
//! data… putting many filled-in forms into one sheet in the background.

use super::form_making::{run, steps, tap};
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

/// The row being asked for, as the list shows it.
fn rows_asked(app: &App) -> (&[String], usize) {
    match &app.dialog {
        Dialog::SheetRow(_, ask) => (&ask.choice.labels, ask.choice.chosen),
        _ => panic!("no row is asked for: {:?}", message(app)),
    }
}

/// A form's values exported as a sheet, CSV or tab-delimited text by the name chosen and
/// remembered, fill a blank copy of the form in again as one undo step. A sheet of several
/// rows, imported or dropped, asks which, each row shown by its values: chosen by a click or
/// the keys, it fills the form in; cancelled, nothing changes. A sheet of field names alone
/// says so, and dropped with no document open a sheet says what it would do.
#[test]
fn sheets_go_out_and_come_back_a_row_chosen_of_several() {
    let ctx = new_ctx();
    let dir = test_dir("form-sheets");
    let (blank, filled) = (dir.join("blank.pdf"), dir.join("filled.pdf"));
    mixed_form().save(&blank).unwrap();
    filled_form().save(&filled).unwrap();
    let people = dir.join("people.csv");
    std::fs::write(
        &people,
        "First name,Last name,Size\r\nBo,Ng,S\r\n,,\r\nCy,Oh,L\r\n",
    )
    .unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    drop_files(&mut app, &ctx, std::slice::from_ref(&people));
    let (_, text) = message(&app).expect("a message");
    assert_eq!(
        text,
        "If \u{201c}people.csv\u{201d} holds form data (a row of field names, then rows of \
         values), it fills in a form. Open a document first."
    );
    app.dialog = Dialog::None;
    open_and_wait(&mut app, &ctx, &filled, 1);

    let (csv, txt) = (dir.join("values.csv"), dir.join("tabs.txt"));
    SAVE_AS.with(|s| s.set(Some(csv.clone())));
    run(&mut app, &ctx, Act::ExportFormData);
    assert_eq!(message(&app), None);
    let text = std::fs::read_to_string(&csv).unwrap();
    assert!(
        text.starts_with("\u{FEFF}First name,Last name,Street,Town,"),
        "{text}"
    );
    assert!(text.contains("\r\nAnn,Lee,"), "{text}");
    assert_eq!(app.settings.form_data_format, DataFormat::Csv);
    SAVE_AS.with(|s| s.set(Some(txt.clone())));
    run(&mut app, &ctx, Act::ExportFormData);
    let text = std::fs::read_to_string(&txt).unwrap();
    assert!(
        text.starts_with("\u{FEFF}First name\tLast name\t"),
        "{text}"
    );
    assert_eq!(app.settings.form_data_format, DataFormat::Text);
    // A name without an ending is given the last format's.
    SAVE_AS.with(|s| s.set(Some(dir.join("again"))));
    run(&mut app, &ctx, Act::ExportFormData);
    let again = std::fs::read(dir.join("again.txt")).unwrap();
    assert!(again.starts_with(b"\xEF\xBB\xBFFirst"));

    open_and_wait(&mut app, &ctx, &blank, 2);
    to_front(&mut app, &ctx, &blank);
    let empty = values(&app.tabs[app.active].pdf);
    let want = values(&filled_form());
    for data in [&csv, &txt] {
        let before = steps(&app);
        PICK_FILE.with(|s| s.set(Some(data.clone())));
        run(&mut app, &ctx, Act::ImportFormData);
        assert_eq!(message(&app), None, "{data:?}");
        assert_eq!(steps(&app), before + 1, "{data:?}: one undo step");
        assert_eq!(values(&app.tabs[app.active].pdf), want, "{data:?}");
        run(&mut app, &ctx, Act::Undo);
        assert_eq!(values(&app.tabs[app.active].pdf), empty, "{data:?}: undone");
    }

    // Of several rows, the one clicked.
    let before = steps(&app);
    PICK_FILE.with(|s| s.set(Some(people.clone())));
    run(&mut app, &ctx, Act::ImportFormData);
    let (labels, chosen) = rows_asked(&app);
    assert_eq!(labels, ["Bo, Ng, S", "", "Cy, Oh, L"]);
    assert_eq!(chosen, 0);
    assert_eq!(steps(&app), before, "nothing changed yet");
    let mut bad = Vec::new();
    clear_names(&mut app, &ctx, "the row to import", &mut bad);
    assert!(bad.is_empty(), "{bad:#?}");
    click(&mut app, &ctx, "Row 2 (empty)");
    assert_eq!(rows_asked(&app).1, 1);
    click(&mut app, &ctx, "Row 3: Cy, Oh, L");
    assert_eq!(rows_asked(&app).1, 2);
    click(&mut app, &ctx, "Import");
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(value(&app, "First name"), FieldValue::Text("Cy".into()));
    assert_eq!(value(&app, "Size"), FieldValue::Choice(vec!["L".into()]));
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(
        app.tabs[app.active].notice.as_deref(),
        Some("Filled in 3 fields from row 3 of \u{201c}people.csv\u{201d}")
    );
    // The page drawn, which reads the form changed.
    settle(&mut app, &ctx);

    // Cancelled, nothing changes.
    drop_files(&mut app, &ctx, std::slice::from_ref(&people));
    rows_asked(&app);
    click(&mut app, &ctx, "Cancel");
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(steps(&app), before + 1);

    // Chosen with the keys, and Enter.
    drop_files(&mut app, &ctx, std::slice::from_ref(&people));
    tap(&mut app, &ctx, Key::End);
    assert_eq!(rows_asked(&app).1, 2);
    tap(&mut app, &ctx, Key::Home);
    assert_eq!(rows_asked(&app).1, 0);
    tap(&mut app, &ctx, Key::ArrowDown);
    tap(&mut app, &ctx, Key::ArrowUp);
    assert_eq!(rows_asked(&app).1, 0);
    tap(&mut app, &ctx, Key::Enter);
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(value(&app, "First name"), FieldValue::Text("Bo".into()));
    assert_eq!(value(&app, "Size"), FieldValue::Choice(vec!["S".into()]));
    assert_eq!(steps(&app), before + 2);

    // A row of field names alone.
    let names = dir.join("names.txt");
    std::fs::write(&names, "First name\tLast name\r\n").unwrap();
    PICK_FILE.with(|s| s.set(Some(names)));
    run(&mut app, &ctx, Act::ImportFormData);
    let (_, text) = message(&app).expect("a message");
    assert_eq!(
        text,
        "\u{201c}names.txt\u{201d} holds no form values: a sheet's first row names the fields, \
         and each row below it holds a form's values. Nothing was changed."
    );
    assert_eq!(steps(&app), before + 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What Gather form data… says when it ends, as its message's title, text and file.
fn gathered(app: &App) -> (&str, &str, Option<&Path>) {
    match &app.dialog {
        Dialog::FileMessage { title, text, file } => (title, text, Some(file)),
        Dialog::Message(title, text) => (title, text, None),
        _ => panic!("no message"),
    }
}

/// The status bar's line about gathering under way, if it shows one.
fn gathering_said(app: &mut App, ctx: &egui::Context) -> Option<String> {
    let tree = settled_at(app, ctx, 1400.0);
    (tree.nodes.iter()).find_map(|(_, n)| {
        let text = n.label().or(n.value());
        text.filter(|l| l.starts_with("Gathering form data:"))
            .map(str::to_string)
    })
}

/// Gather form data…, with no document open: the filled-in forms chosen (PDFs, FDF and XFDF
/// files) are read in the background into a new sheet, a row for each, a file that can't be
/// read named and left out, then Show file; more are added to that sheet, their new fields
/// after its columns. While it runs the status bar says how far it has come and has Cancel,
/// and the command waits; cancelled, nothing is written. No sheet is written when no form's
/// values were gathered, and a file that isn't a sheet isn't added to.
#[test]
fn filled_forms_are_gathered_into_a_new_sheet_or_one_there() {
    let ctx = new_ctx();
    let dir = test_dir("form-gather");
    let (ann, bo, broken) = (
        dir.join("ann.pdf"),
        dir.join("bo.xfdf"),
        dir.join("broken.pdf"),
    );
    filled_form().save(&ann).unwrap();
    std::fs::write(
        &bo,
        "<?xml version=\"1.0\"?><xfdf xmlns=\"http://ns.adobe.com/xfdf/\"><fields>\
         <field name=\"First name\"><value>Bo</value></field>\
         <field name=\"Pet\"><value>Newt</value></field></fields></xfdf>",
    )
    .unwrap();
    std::fs::write(&broken, "not a PDF").unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let gather = actions::get(Act::GatherFormData);
    let c = app.state(&ctx);
    assert!((gather.enabled)(&c), "{}", actions::why_not(&c, gather));

    // Into a new sheet: CSV, the name given its ending.
    PICK_FILES.with(|s| s.set(Some(vec![ann.clone(), broken.clone()])));
    run(&mut app, &ctx, Act::GatherFormData);
    assert!(matches!(app.dialog, Dialog::GatherInto(_)));
    let mut bad = Vec::new();
    clear_names(&mut app, &ctx, "where to gather", &mut bad);
    assert!(bad.is_empty(), "{bad:#?}");
    SAVE_AS.with(|s| s.set(Some(dir.join("answers"))));
    click(&mut app, &ctx, "New sheet\u{2026}");
    wait_for(&mut app, &ctx, |a| a.gathering.is_none());
    let sheet = dir.join("answers.csv");
    let (title, text, file) = gathered(&app);
    assert_eq!(title, "Gather form data");
    assert_eq!(file, Some(sheet.as_path()));
    let said = "Gathered 1 form into \u{201c}answers.csv\u{201d}, which holds 1 row. 1 file was \
                left out:\n• \u{201c}broken.pdf\u{201d}: it isn't a PDF document";
    assert!(text.starts_with(said), "{text}");
    let written = std::fs::read_to_string(&sheet).unwrap();
    assert!(
        written.starts_with("\u{FEFF}File,First name,Last name,Street,"),
        "{written}"
    );
    assert!(written.contains("\r\nann.pdf,Ann,Lee,"), "{written}");
    app.dialog = Dialog::None;

    // Added to that sheet.
    PICK_FILES.with(|s| s.set(Some(vec![bo.clone()])));
    run(&mut app, &ctx, Act::GatherFormData);
    PICK_FILE.with(|s| s.set(Some(sheet.clone())));
    click(&mut app, &ctx, "Add to a sheet\u{2026}");
    wait_for(&mut app, &ctx, |a| a.gathering.is_none());
    let (_, text, _) = gathered(&app);
    assert_eq!(
        text,
        "Gathered 1 form into \u{201c}answers.csv\u{201d}, which holds 2 rows."
    );
    let written = std::fs::read_to_string(&sheet).unwrap();
    let lines: Vec<_> = written.lines().collect();
    assert_eq!(lines.len(), 3, "{written}");
    assert!(lines[0].ends_with(",Size,Pet"), "{written}");
    assert!(lines[1].starts_with("ann.pdf,Ann,Lee,"), "{written}");
    assert!(lines[2].starts_with("bo.xfdf,Bo,,"), "{written}");
    assert!(lines[2].ends_with(",Newt"), "{written}");
    app.dialog = Dialog::None;

    // Cancelled while it runs.
    let (go, gate) = std::sync::mpsc::channel();
    app.job_gate = Some(gate);
    PICK_FILES.with(|s| s.set(Some(vec![ann.clone(), bo.clone()])));
    run(&mut app, &ctx, Act::GatherFormData);
    let cancelled = dir.join("cancelled.txt");
    SAVE_AS.with(|s| s.set(Some(cancelled.clone())));
    click(&mut app, &ctx, "New sheet\u{2026}");
    assert!(app.gathering.is_some(), "nothing started");
    let c = app.state(&ctx);
    assert!(!(gather.enabled)(&c));
    assert_eq!(
        actions::why_not(&c, gather),
        "Form data is being gathered: wait for it to finish, or cancel it in the status bar."
    );
    assert_eq!(
        gathering_said(&mut app, &ctx).as_deref(),
        Some("Gathering form data: 0 of 2 files")
    );
    click_named(&mut app, &ctx, "Cancel gathering form data");
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| a.gathering.is_none());
    assert!(matches!(app.dialog, Dialog::None), "a message to close");
    assert_eq!(
        app.status,
        "Gathering form data was cancelled: \u{201c}cancelled.txt\u{201d} wasn't written."
    );
    assert!(!cancelled.exists());
    assert_eq!(gathering_said(&mut app, &ctx), None);

    // No form's values: no sheet.
    PICK_FILES.with(|s| s.set(Some(vec![broken.clone()])));
    run(&mut app, &ctx, Act::GatherFormData);
    let none = dir.join("none.csv");
    SAVE_AS.with(|s| s.set(Some(none.clone())));
    click(&mut app, &ctx, "New sheet\u{2026}");
    wait_for(&mut app, &ctx, |a| a.gathering.is_none());
    let (title, text, file) = gathered(&app);
    assert_eq!((title, file), ("Gather form data", None));
    let said = "No form's values were gathered, so \u{201c}none.csv\u{201d} wasn't written. 1 \
                file was left out:\n• \u{201c}broken.pdf\u{201d}: ";
    assert!(text.starts_with(said), "{text}");
    assert!(!none.exists());
    app.dialog = Dialog::None;

    // A file that isn't a sheet isn't added to.
    let before = std::fs::read(&ann).unwrap();
    PICK_FILES.with(|s| s.set(Some(vec![ann.clone()])));
    run(&mut app, &ctx, Act::GatherFormData);
    PICK_FILE.with(|s| s.set(Some(ann.clone())));
    click(&mut app, &ctx, "Add to a sheet\u{2026}");
    wait_for(&mut app, &ctx, |a| a.gathering.is_none());
    let (_, text, file) = gathered(&app);
    assert_eq!(file, None);
    assert!(
        text.starts_with("The forms weren't gathered: a sheet is written as CSV"),
        "{text}"
    );
    assert!(text.ends_with("\n\nNothing was written."), "{text}");
    assert_eq!(std::fs::read(&ann).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}
