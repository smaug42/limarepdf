//! #234: Forms and sign > Create fields ▾ > Detect fields… finds a flat form's blanks and
//! makes fields there, in the background with its progress and a Cancel in the status bar,
//! in one undo step; the arrow and the Form fields view after, to check them. A scan's text
//! is recognised first, in the same step (stage 2).

use super::ocr_area::test_ctx;
use super::ocr_editable::scanned;
use super::*;
use limarepdf_core::{FieldKind, OcrLanguage};
use std::sync::mpsc::channel;

/// A document of `pages` Letter pages, each a flat form: "Name" beside a line to write on,
/// "Date" beside an empty box, and a tick box labelled "Yes".
fn flat_form(pages: usize) -> Pdf {
    use lopdf::{dictionary, Stream};
    let mut pdf = Pdf::new();
    for i in 0..pages {
        pdf.insert_blank(i, 612.0, 792.0).unwrap();
    }
    let font = pdf.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let content = "BT /F1 10 Tf 72 700 Td (Name) Tj ET 0.8 w 110 698 m 300 698 l S \
                   BT /F1 10 Tf 72 650 Td (Date) Tj ET 110 640 190 24 re S \
                   72 600 10 10 re S BT /F1 10 Tf 88 601 Td (Yes) Tj ET";
    for id in pdf.page_ids() {
        let stream = pdf
            .doc
            .add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
        let page = pdf.doc.get_dictionary_mut(id).unwrap();
        page.set("Contents", stream);
        let fonts = dictionary! { "F1" => font };
        page.set("Resources", dictionary! { "Font" => fonts });
    }
    let mut out = Pdf::from_bytes(&pdf.to_bytes().unwrap(), None).unwrap();
    assert!(out.form_fields().is_empty());
    out.doc.trailer.remove(b"Info");
    out
}

/// An app with the flat form of `pages` pages open.
fn form_app(ctx: &egui::Context, pages: usize) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(ctx, flat_form(pages), None, None, false));
    app
}

/// An app with the flat form scanned at 300 dpi open, `pages` times over: a picture a page,
/// no text.
fn scan_app(ctx: &egui::Context, pages: usize) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(ctx, scanned(&flat_form(1), pages), None, None, false));
    app
}

/// The text of the active document's first page, recognised or its own.
fn text(app: &App) -> String {
    app.tabs[app.active].pdf.page_text(0).trim().to_string()
}

/// What the status bar says of Detect fields under way, as it shows.
fn status_bar(app: &mut App, ctx: &egui::Context) -> Option<String> {
    let tree = settled_at(app, ctx, 1400.0);
    (tree.nodes.iter()).find_map(|(_, n)| {
        let text = n.label().or(n.value());
        text.filter(|l| l.starts_with("Detecting fields") || l.starts_with("Recognising text"))
            .map(str::to_string)
    })
}

/// The dialog's state.
fn detecting(app: &mut App) -> &mut dlg::DetectFields {
    match &mut app.dialog {
        Dialog::DetectFields(_, s) => s,
        _ => panic!("Detect fields isn't open"),
    }
}

/// The names and kinds of the active document's fields, in its order.
fn fields(app: &App) -> Vec<(String, FieldKind)> {
    let fields = app.tabs[app.active].pdf.form_fields();
    fields.into_iter().map(|f| (f.name, f.kind)).collect()
}

/// Forms and sign > Create fields ▾ ends with Detect fields…, also in ☰ > Forms and sign >
/// Create fields and the command search; greyed, with why, in an XFA-only form.
#[test]
fn detect_fields_is_in_create_fields_the_menu_and_the_search() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = form_app(&ctx, 1);
    app.band = Band::Forms;
    click_named(&mut app, &ctx, "Create fields");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    // An item's name ends with its shortcut's place.
    let item = |n: &egui::accesskit::Node| n.label().is_some_and(|l| l.trim() == "Detect fields…");
    let listed = (tree.nodes.iter()).find(|(_, n)| item(n));
    assert!(
        listed.is_some_and(|(_, n)| !n.is_disabled()),
        "not in the menu"
    );
    let act = Act::DetectFields;
    assert_eq!(crate::menu::category(act), "Forms and sign");
    assert_eq!(crate::menu::submenu(act), Some("Create fields"));
    let found = actions::palette_matches("detect fields")
        .iter()
        .any(|a| a.act == act);
    assert!(found, "not in the command search");
    let usable = |app: &App| (actions::get(act).enabled)(&app.state(&ctx));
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
    let why = actions::why_not(&app.state(&ctx), actions::get(act));
    assert!(why.contains("XFA"), "{why}");
}

/// Detect fields… asks which pages, all at first; Detect finds the blanks in the background
/// and makes their fields, named from their labels, in one undo step; then the arrow is on,
/// the Form fields view shows them, and a message counts them and asks to check them.
#[test]
fn detecting_makes_the_fields_found_in_one_step() {
    let ctx = test_ctx();
    let mut app = form_app(&ctx, 2);
    app.act(&ctx, Act::DetectFields);
    let s = detecting(&mut app);
    assert_eq!(s.which, dlg::DetectOn::All);
    assert_eq!(s.chosen(), Ok(vec![0, 1]));
    s.which = dlg::DetectOn::Page;
    assert_eq!(s.chosen(), Ok(vec![0]));
    click(&mut app, &ctx, "Detect");
    assert!(app.busy, "nothing started");
    wait_for(&mut app, &ctx, |a| !a.busy);
    let (title, text) = message(&app);
    assert_eq!(title, "Detect fields");
    assert!(
        text.starts_with("Made 3 fields: 2 text fields and 1 checkbox."),
        "{text}"
    );
    assert!(text.contains("Check each one"), "{text}");
    let made = fields(&app);
    let names: Vec<&str> = made.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["Name", "Date", "Yes"]);
    assert_eq!(made[2].1, FieldKind::Check);
    let pages: Vec<usize> = (app.tabs[0].pdf.form_fields().iter())
        .flat_map(|f| f.widgets.iter().map(|w| w.page))
        .collect();
    assert_eq!(pages, [0, 0, 0], "only the page chosen");
    let t = &app.tabs[0];
    assert_eq!(t.ed.tool, Tool::Select);
    assert_eq!(t.side, Side::FormFields);
    assert!(app.side.wanted());
    assert_eq!(t.history().1, 1, "one undo step");
    app.act(&ctx, Act::Undo);
    assert!(fields(&app).is_empty());
}

/// While it runs, the status bar says how many pages are done and has Cancel; cancelled, it
/// changes nothing and says so there, with no message to close.
#[test]
fn cancelling_detection_changes_nothing() {
    let ctx = test_ctx();
    let mut app = form_app(&ctx, 3);
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    app.act(&ctx, Act::DetectFields);
    click(&mut app, &ctx, "Detect");
    assert!(app.busy, "nothing started");
    let said = status_bar(&mut app, &ctx);
    assert_eq!(said.as_deref(), Some("Detecting fields: 0 of 3 pages"));
    click_named(&mut app, &ctx, "Cancel detecting fields");
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| !a.busy);
    assert!(matches!(app.dialog, Dialog::None), "a message to close");
    assert_eq!(
        app.status,
        "Detecting fields was cancelled: nothing changed."
    );
    assert!(fields(&app).is_empty());
    assert_eq!(app.tabs[0].history().1, 0);
}

/// Pages with no blanks: said, nothing changed.
#[test]
fn no_blanks_found_is_said() {
    let ctx = test_ctx();
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::DetectFields);
    click(&mut app, &ctx, "Detect");
    wait_for(&mut app, &ctx, |a| !a.busy);
    let (title, text) = message(&app);
    assert_eq!(title, "Detect fields");
    assert_eq!(text, "No places to fill in were found on the 2 pages.");
    assert_eq!(app.tabs[0].history().1, 1, "only the page added");
    assert_eq!(app.tabs[0].ed.tool, Tool::Read, "the tool changed");
}

/// A page range that can't be used says why, the window open; one that can is detected.
#[test]
fn a_page_range_is_checked_then_used() {
    let ctx = test_ctx();
    let mut app = form_app(&ctx, 3);
    app.act(&ctx, Act::DetectFields);
    let s = detecting(&mut app);
    s.which = dlg::DetectOn::Range;
    s.pages = "7".into();
    click(&mut app, &ctx, "Detect");
    let s = detecting(&mut app);
    assert!(s.error.is_some(), "no reason given");
    s.pages = "2-3".into();
    click(&mut app, &ctx, "Detect");
    wait_for(&mut app, &ctx, |a| !a.busy);
    let pages: Vec<usize> = (app.tabs[0].pdf.form_fields().iter())
        .flat_map(|f| f.widgets.iter().map(|w| w.page))
        .collect();
    assert_eq!(pages, [1, 1, 1, 2, 2, 2]);
    let names: Vec<String> = fields(&app).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["Name", "Date", "Yes", "Name2", "Date2", "Yes2"]);
}

/// A scan without text has its text recognised first, to name the fields: the text and the
/// fields one undo step, the message saying what was read and what was made. The scan notice
/// goes with the text read, and comes back with Undo (failed: it stayed, saying the pages
/// were scans without text).
#[test]
fn a_scan_is_recognised_then_detected_in_one_step() {
    let ctx = test_ctx();
    let mut app = scan_app(&ctx, 1);
    let scanned = |app: &App| (app.tabs[0].banners.iter()).any(|b| b.kind == BannerKind::Scanned);
    assert!(scanned(&app), "no scan notice");
    app.act(&ctx, Act::DetectFields);
    click(&mut app, &ctx, "Detect");
    assert!(app.busy, "nothing started");
    wait_for(&mut app, &ctx, |a| !a.busy);
    let (title, said) = message(&app);
    assert_eq!(title, "Detect fields");
    assert!(
        said.starts_with("The text of 1 scanned page was recognised first, to name the fields:"),
        "{said}"
    );
    assert!(
        said.contains("Made 3 fields: 2 text fields and 1 checkbox."),
        "{said}"
    );
    assert!(
        said.ends_with("Undo takes them all away, and the text recognised."),
        "{said}"
    );
    let names: Vec<String> = fields(&app).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["Name", "Date", "Yes"]);
    assert!(text(&app).contains("Name"), "{}", text(&app));
    assert!(!scanned(&app), "the scan notice stayed");
    assert_eq!(app.tabs[0].history().1, 1, "one undo step");
    app.act(&ctx, Act::Undo);
    assert!(fields(&app).is_empty());
    assert_eq!(text(&app), "", "the text recognised kept");
    assert!(scanned(&app), "the scan notice not back");
}

/// While the scans are recognised the status bar says how many are read, and Cancel there
/// changes nothing: no text, no fields.
#[test]
fn cancelling_while_scans_are_recognised_changes_nothing() {
    let ctx = test_ctx();
    let mut app = scan_app(&ctx, 2);
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    app.act(&ctx, Act::DetectFields);
    click(&mut app, &ctx, "Detect");
    assert!(app.busy, "nothing started");
    let said = status_bar(&mut app, &ctx);
    assert_eq!(said.as_deref(), Some("Recognising text: 0 of 2 pages"));
    click_named(&mut app, &ctx, "Cancel detecting fields");
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| !a.busy);
    assert!(matches!(app.dialog, Dialog::None), "a message to close");
    assert_eq!(
        app.status,
        "Detecting fields was cancelled: nothing changed."
    );
    assert!(fields(&app).is_empty());
    assert_eq!(text(&app), "");
    assert_eq!(app.tabs[0].history().1, 0);
}

/// Recognise text's language read with a file not added: a scan isn't read or detected, a
/// toast says why, and the OCR section shows, which says how to add it. A page with text of
/// its own is detected as before, that file not asked for.
#[test]
fn a_scan_waits_for_its_language_file() {
    let ctx = test_ctx();
    let mut app = scan_app(&ctx, 1);
    app.settings.ocr_language = OcrLanguage::Korean;
    app.act(&ctx, Act::DetectFields);
    click(&mut app, &ctx, "Detect");
    assert!(!app.busy, "started without its file");
    let shown = app.tabs[0].forms.task;
    assert_eq!(shown, Some(Section::Ocr), "the tool not shown");
    let tab = app.tabs[0].id;
    let toast = app.toasts.iter().find(|t| t.tab == tab);
    let toast = toast.map_or("", |t| t.text.as_str());
    assert_eq!(
        toast,
        "Fields weren't detected: the scans' text is recognised first, to name the fields, \
         and Korean is read with a language file that isn't added"
    );
    assert!(fields(&app).is_empty());

    let mut app = form_app(&ctx, 1);
    app.settings.ocr_language = OcrLanguage::Korean;
    app.act(&ctx, Act::DetectFields);
    click(&mut app, &ctx, "Detect");
    assert!(app.busy, "nothing started");
    wait_for(&mut app, &ctx, |a| !a.busy);
    let (_, said) = message(&app);
    assert!(said.starts_with("Made 3 fields"), "{said}");
}
