//! #255: Properties shows when the document was made and last changed, and its custom
//! properties, added, changed and removed one undo step each; More metadata changes the
//! XMP's other fields as one undo step, and saves and applies templates; saving a change
//! sets when the document was changed, and a new document says when it was made.

use super::*;
use limarepdf_core::metadata::{self as md, Field, Metadata, Template, Value};

/// A date long before any test runs.
const OLD: &str = "D:20000101000000Z";

/// Whether `date` is [`OLD`], however it is written (read from the XMP, `+00'00'`).
fn is_old(date: Option<&str>) -> bool {
    date.and_then(md::shown_date) == md::shown_date(OLD)
}

/// The app with a one-page document holding `m` in a tab of its own, its Properties open.
fn app_with_metadata(ctx: &egui::Context, m: &Metadata) -> App {
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    pdf.set_metadata(m).unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(ctx, pdf, None, None, false));
    app.tabs[0].forms.reveal = Some(inspector::Section::Properties);
    app
}

fn test_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    ctx
}

/// Where the text field holding `value` is.
fn field(tree: &egui::accesskit::TreeUpdate, value: &str) -> egui::Pos2 {
    let (_, n) = (tree.nodes.iter())
        .find(|(_, n)| n.role() == egui::accesskit::Role::TextInput && n.value() == Some(value))
        .unwrap_or_else(|| panic!("no field holding {value:?}"));
    let b = n.bounds().unwrap();
    egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
}

/// Whether the window shows `text`: a control's name, or a label's text.
fn shows(tree: &egui::accesskit::TreeUpdate, text: &str) -> bool {
    (tree.nodes.iter()).any(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
}

fn type_text(app: &mut App, ctx: &egui::Context, text: &str) {
    window(app, ctx, 1400.0, vec![egui::Event::Text(text.into())]);
}

fn press(app: &mut App, ctx: &egui::Context, key: Key) {
    window(app, ctx, 1400.0, vec![key_with(key, egui::Modifiers::NONE)]);
}

/// Clicks what is named `name` once the window settled, and settles it again.
fn click_named(app: &mut App, ctx: &egui::Context, name: &str) -> egui::accesskit::TreeUpdate {
    let tree = settle(app, ctx);
    window(app, ctx, 1400.0, click_at(middle(&tree, name)));
    settle(app, ctx)
}

fn custom(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    (pairs.iter())
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect()
}

/// Metadata of these custom properties and fields.
fn meta(custom: Vec<(String, String)>, fields: Vec<Field>) -> Metadata {
    let mut m = Metadata::default();
    m.custom = custom;
    m.fields = fields;
    m
}

fn the_custom(app: &App) -> Vec<(String, String)> {
    app.tabs[0].pdf.metadata().custom
}

#[test]
fn custom_properties_are_added_changed_and_removed_one_undo_step_each() {
    let ctx = test_ctx();
    let m = meta(custom(&[("Project", "Alpha")]), Vec::new());
    let mut app = app_with_metadata(&ctx, &m);
    let tree = settle(&mut app, &ctx);
    // Changed: Enter keeps it.
    window(&mut app, &ctx, 1400.0, click_at(field(&tree, "Alpha")));
    press(&mut app, &ctx, Key::End);
    type_text(&mut app, &ctx, "-2");
    assert_eq!(
        the_custom(&app),
        custom(&[("Project", "Alpha")]),
        "kept before Enter"
    );
    press(&mut app, &ctx, Key::Enter);
    settle(&mut app, &ctx);
    assert_eq!(the_custom(&app), custom(&[("Project", "Alpha-2")]));

    // Added: its name takes the keyboard; nothing is kept until it has a value too.
    click_named(&mut app, &ctx, "Add property");
    type_text(&mut app, &ctx, "Client");
    let tree = settle(&mut app, &ctx);
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(middle(&tree, "Value of Client")),
    );
    settle(&mut app, &ctx);
    assert_eq!(
        the_custom(&app),
        custom(&[("Project", "Alpha-2")]),
        "a name alone"
    );
    type_text(&mut app, &ctx, "Acme");
    press(&mut app, &ctx, Key::Enter);
    settle(&mut app, &ctx);
    let both = custom(&[("Project", "Alpha-2"), ("Client", "Acme")]);
    assert_eq!(the_custom(&app), both);

    // Removed at once.
    click_named(&mut app, &ctx, "Remove Project");
    assert_eq!(the_custom(&app), custom(&[("Client", "Acme")]));

    // A name the document's own properties have is refused, saying why under them, and
    // stays to be changed.
    click_named(&mut app, &ctx, "Add property");
    type_text(&mut app, &ctx, "Title");
    let tree = settle(&mut app, &ctx);
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(middle(&tree, "Value of Title")),
    );
    type_text(&mut app, &ctx, "Other");
    press(&mut app, &ctx, Key::Enter);
    let tree = settle(&mut app, &ctx);
    let why = "\"Title\" is one of the document's own properties, so it can't be a custom one.";
    assert_eq!(app.tabs[0].forms.custom_problem.as_deref(), Some(why));
    assert!(shows(&tree, why), "not shown");
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(the_custom(&app), custom(&[("Client", "Acme")]));
    let rows = custom(&[("Client", "Acme"), ("Title", "Other")]);
    assert_eq!(app.tabs[0].forms.custom, rows);
    // Saving while typing in it says why it can't, and saves nothing.
    window(&mut app, &ctx, 1400.0, click_at(field(&tree, "Other")));
    settle(&mut app, &ctx);
    app.tabs[0].path = Some(std::env::temp_dir().join("limarepdf-never-written.pdf"));
    app.act(&ctx, Act::Save);
    window(&mut app, &ctx, 1400.0, vec![]);
    assert_eq!(message(&app).1, why);
    assert!(app.saves.is_empty());
    app.dialog = Dialog::None;

    let t = &mut app.tabs[0];
    for was in [
        both,
        custom(&[("Project", "Alpha-2")]),
        custom(&[("Project", "Alpha")]),
    ] {
        t.undo(&ctx);
        assert_eq!(t.pdf.metadata().custom, was);
    }
}

/// The window as wide as the guide's pictures (the inspector at its narrowest), after a
/// few frames.
fn narrow(app: &mut App, ctx: &egui::Context) -> egui::accesskit::TreeUpdate {
    for _ in 0..3 {
        window(app, ctx, 1000.0, vec![]);
    }
    window(app, ctx, 1000.0, vec![])
}

/// Where the inspector's edge is.
fn inspector_edge(tree: &egui::accesskit::TreeUpdate) -> f32 {
    let (at, _) = node(tree, "Inspector width").expect("the edge");
    at.center().x
}

/// How tall the label showing `text` is.
fn height_of(tree: &egui::accesskit::TreeUpdate, text: &str) -> f32 {
    let (_, n) = (tree.nodes.iter())
        .find(|(_, n)| n.value() == Some(text))
        .unwrap_or_else(|| panic!("nothing shows {text:?}"));
    let b = n.bounds().unwrap();
    (b.y1 - b.y0) as f32
}

/// The inspector keeps its width as Properties opens, with the dates, custom properties,
/// one of them long, and the buttons: a row wider than the panel would widen it, a custom
/// property's a little each frame until the page had no room left. A date fits on one line.
#[test]
fn properties_keep_the_inspectors_width() {
    let ctx = test_ctx();
    let long = "a long value, with words to wrap at ".repeat(6);
    let mut m = meta(
        custom(&[("Project", "Weir survey"), ("Reviewed by", &long)]),
        Vec::new(),
    );
    // Wide figures, and no zone, so they are shown as written wherever the test runs.
    m.created = Some("D:20261020090000".into());
    m.modified = Some("D:20080808080800".into());
    let mut app = app_with_metadata(&ctx, &m);
    app.tabs[0].forms.reveal = None;
    let start = inspector_edge(&narrow(&mut app, &ctx));
    app.tabs[0].forms.reveal = Some(inspector::Section::Properties);
    for _ in 0..3 {
        let tree = narrow(&mut app, &ctx);
        assert!(shows(&tree, "Modified"), "Properties isn't open");
        let wider = start - inspector_edge(&tree);
        assert!(wider.abs() < 1.0, "widened by {wider}");
        for date in ["2026-10-20 09:00", "2008-08-08 08:08"] {
            let tall = height_of(&tree, date);
            assert!(tall < 24.0, "{date} is on two lines, {tall} tall");
        }
    }
}

#[test]
fn saving_a_change_says_when_and_a_new_document_when_it_was_made() {
    let ctx = test_ctx();
    let mut m = Metadata::default();
    m.created = Some(OLD.into());
    m.modified = Some(OLD.into());
    let mut app = app_with_metadata(&ctx, &m);
    let tree = settle(&mut app, &ctx);
    for date in ["Created", "Modified"] {
        assert!(shows(&tree, date), "no {date}");
    }
    // Saved unchanged: as it was.
    let dir = std::env::temp_dir().join(format!("limarepdf-app-{}-dates", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("dated.pdf");
    app.tabs[0].path = Some(path.clone());
    app.tabs[0].dirty = false;
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    if path.exists() {
        let back = Pdf::open(&path, None).unwrap();
        assert!(is_old(back.metadata().modified.as_deref()));
    }
    // Saved changed: now, in the file and in Properties, with no undo step of its own.
    assert!(app.tabs[0].edit(&ctx, |p| p.insert_blank(1, 612.0, 792.0)));
    let steps = app.tabs[0].history().1;
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    let back = Pdf::open(&path, None).unwrap().metadata();
    let modified = back.modified.clone().unwrap();
    assert!(!is_old(Some(&modified)), "{modified}");
    assert!(is_old(back.created.as_deref()), "{back:?}");
    settle(&mut app, &ctx);
    assert_eq!(
        app.tabs[0].forms.doc.modified.as_deref(),
        Some(modified.as_str())
    );
    assert_eq!(app.tabs[0].history().1, steps);
    let _ = std::fs::remove_dir_all(&dir);

    // A new blank document says when it was made.
    app.act(&ctx, Act::NewBlank);
    let m = app.tabs[app.active].pdf.metadata();
    assert!(
        m.created.is_some() && !is_old(m.created.as_deref()),
        "{m:?}"
    );
    assert_eq!(m.created, m.modified);
    assert!(!app.tabs[app.active].unsaved());
}

/// The document's fields for More metadata: one with a web address, one the dialog keeps
/// as written (a structure), one to remove.
fn fields() -> Vec<Field> {
    vec![
        Field::new(
            md::RIGHTS,
            "WebStatement",
            Value::Text("https://example.com/old".into()),
        ),
        Field::new(md::MM, "DocumentID", Value::Text("uuid:walrus-7".into())),
        Field::new(md::DC, "source", Value::Text("Scan 3".into())),
    ]
}

/// The More metadata dialog open, as its state.
fn dialog(app: &mut App) -> &mut crate::more_metadata::MetaEdit {
    match &mut app.dialog {
        Dialog::MoreMetadata(_, e) => e,
        _ => panic!("More metadata isn't open"),
    }
}

#[test]
fn more_metadata_changes_the_other_fields_as_one_undo_step() {
    let ctx = test_ctx();
    let m = meta(Vec::new(), fields());
    let mut app = app_with_metadata(&ctx, &m);
    let tree = click_named(&mut app, &ctx, "More metadata…");
    // The other fields' values as wide as the dialog leaves them, not as narrow as their
    // column was on the first frame.
    let (_, n) = (tree.nodes.iter())
        .find(|(_, n)| n.role() == egui::accesskit::Role::TextInput && n.value() == Some("Scan 3"))
        .expect("dc:source's field");
    let b = n.bounds().unwrap();
    assert!(b.x1 - b.x0 > 200.0, "dc:source's field is narrow: {b:?}");
    // Its name level with it.
    let mid_y = |b: egui::accesskit::Rect| (b.y0 + b.y1) / 2.0;
    let (_, name) = (tree.nodes.iter())
        .find(|(_, n)| n.role() == egui::accesskit::Role::Label && n.value() == Some("dc:source"))
        .expect("dc:source's name");
    let off = mid_y(name.bounds().unwrap()) - mid_y(b);
    assert!(
        off.abs() < 1.0,
        "dc:source's name is {off} points off its field's middle"
    );
    // Changed as typed: the copyright's web page, shown first.
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(field(&tree, "https://example.com/old")),
    );
    press(&mut app, &ctx, Key::End);
    type_text(&mut app, &ctx, "/new");
    // Added.
    let tree = settle(&mut app, &ctx);
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(middle(&tree, "New field's name")),
    );
    type_text(&mut app, &ctx, "photoshop:CaptionWriter");
    let tree = settle(&mut app, &ctx);
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(middle(&tree, "New field's value")),
    );
    type_text(&mut app, &ctx, "Ann");
    click_named(&mut app, &ctx, "Add");
    // One the document's Properties show is refused, saying so.
    let tree = settle(&mut app, &ctx);
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(middle(&tree, "New field's name")),
    );
    type_text(&mut app, &ctx, "dc:title");
    let tree = settle(&mut app, &ctx);
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(middle(&tree, "New field's value")),
    );
    type_text(&mut app, &ctx, "Other");
    click_named(&mut app, &ctx, "Add");
    let why = dialog(&mut app).problem.clone().unwrap_or_default();
    assert!(why.contains("is in Properties"), "{why:?}");
    // Removed.
    click_named(&mut app, &ctx, "Remove dc:source");
    assert_eq!(
        app.tabs[0].pdf.metadata().fields,
        fields(),
        "kept before OK"
    );
    // OK adds what Add a field holds; refused, it stays, saying why.
    click_named(&mut app, &ctx, "OK");
    let why = dialog(&mut app).problem.clone().unwrap_or_default();
    assert!(why.contains("is in Properties"), "{why:?}");
    let tree = settle(&mut app, &ctx);
    window(&mut app, &ctx, 1400.0, click_at(field(&tree, "dc:title")));
    let all = key_with(Key::A, egui::Modifiers::COMMAND);
    window(&mut app, &ctx, 1400.0, vec![all]);
    type_text(&mut app, &ctx, "dc:coverage");
    click_named(&mut app, &ctx, "OK");
    assert!(matches!(app.dialog, Dialog::None));
    let value = |app: &App, label: &str| {
        let m = app.tabs[0].pdf.metadata();
        m.fields
            .iter()
            .find(|f| f.label() == label)
            .map(|f| f.value.shown())
    };
    assert_eq!(
        value(&app, "xmpRights:WebStatement").as_deref(),
        Some("https://example.com/old/new")
    );
    assert_eq!(
        value(&app, "photoshop:CaptionWriter").as_deref(),
        Some("Ann")
    );
    assert_eq!(value(&app, "dc:source"), None);
    assert_eq!(value(&app, "dc:coverage").as_deref(), Some("Other"));
    assert_eq!(
        value(&app, "xmpMM:DocumentID").as_deref(),
        Some("uuid:walrus-7")
    );
    app.tabs[0].undo(&ctx);
    assert_eq!(app.tabs[0].pdf.metadata().fields, fields(), "one undo step");
}

/// Esc doesn't close More metadata while Add a field holds what was typed in it, as it
/// doesn't once a field is changed; emptied again, it closes.
#[test]
fn more_metadata_keeps_a_field_being_added_on_esc() {
    let ctx = test_ctx();
    let mut app = app_with_metadata(&ctx, &meta(Vec::new(), fields()));
    let tree = click_named(&mut app, &ctx, "More metadata…");
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(middle(&tree, "New field's name")),
    );
    type_text(&mut app, &ctx, "dc:coverage");
    press(&mut app, &ctx, Key::Escape);
    let tree = settle(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::MoreMetadata(..)), "closed");
    let typed = field(&tree, "dc:coverage");
    window(&mut app, &ctx, 1400.0, click_at(typed));
    press(&mut app, &ctx, Key::End);
    for _ in 0.."dc:coverage".len() {
        press(&mut app, &ctx, Key::Backspace);
    }
    press(&mut app, &ctx, Key::Escape);
    settle(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::None), "kept open");
}

/// A save finishing while More metadata is open leaves it asking about the document as
/// saved: OK makes the change typed, not "Nothing was done" (it wasn't among the questions
/// carried over a save).
#[test]
fn more_metadata_keeps_its_changes_over_a_save() {
    let ctx = test_ctx();
    let mut app = app_with_metadata(&ctx, &meta(Vec::new(), fields()));
    let path = std::env::temp_dir().join(format!(
        "limarepdf-app-{}-more-metadata.pdf",
        std::process::id()
    ));
    app.tabs[0].path = Some(path.clone());
    assert!(app.tabs[0].edit(&ctx, |p| p.insert_blank(1, 612.0, 792.0)));
    let tree = click_named(&mut app, &ctx, "More metadata…");
    window(&mut app, &ctx, 1400.0, click_at(field(&tree, "Scan 3")));
    press(&mut app, &ctx, Key::End);
    type_text(&mut app, &ctx, " again");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    let _ = std::fs::remove_file(&path);
    assert!(!app.tabs[0].dirty, "not saved");
    click_named(&mut app, &ctx, "OK");
    assert!(matches!(app.dialog, Dialog::None), "not done");
    let m = app.tabs[0].pdf.metadata();
    let source = m.fields.iter().find(|f| f.label() == "dc:source");
    let source = source.map(|f| f.value.shown());
    assert_eq!(source.as_deref(), Some("Scan 3 again"));
}

#[test]
fn templates_are_saved_and_applied_in_more_metadata() {
    let ctx = test_ctx();
    let dir = std::env::temp_dir().join(format!("limarepdf-app-{}-template", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut m = meta(custom(&[("Client", "Acme")]), fields());
    m.info.title = Some("Firm report".into());
    m.info.author = Some("Walrus Ltd".into());
    let mut app = app_with_metadata(&ctx, &m);
    click_named(&mut app, &ctx, "More metadata…");
    // Saved: what documents share, not the title nor the document's own IDs.
    SAVE_AS.with(|s| s.set(Some(dir.join("firm"))));
    click_named(&mut app, &ctx, "Save as template…");
    let said = dialog(&mut app).said.clone().unwrap_or_default();
    assert!(said.starts_with("Saved the template as "), "{said:?}");
    let xmp = std::fs::read(dir.join("firm.xmp")).unwrap();
    let t = Template::read(&xmp).unwrap();
    assert_eq!(t.author.as_deref(), Some("Walrus Ltd"));
    assert_eq!(t.custom, custom(&[("Client", "Acme")]));
    let labels: Vec<String> = t.fields.iter().map(Field::label).collect();
    assert_eq!(labels, ["xmpRights:WebStatement", "dc:source"]);
    assert!(!String::from_utf8_lossy(&xmp).contains("Firm report"));
    click_named(&mut app, &ctx, "Cancel");

    // Applied to another document: the fields of the same names replaced, the rest kept.
    let other = meta(
        custom(&[("Client", "Old"), ("Kept", "Yes")]),
        vec![Field::new(md::DC, "source", Value::Text("Fax".into()))],
    );
    let mut app = app_with_metadata(&ctx, &other);
    click_named(&mut app, &ctx, "More metadata…");
    PICK_FILE.with(|s| s.set(Some(dir.join("firm.xmp"))));
    click_named(&mut app, &ctx, "Apply template…");
    let said = dialog(&mut app).said.clone().unwrap_or_default();
    assert!(said.contains("the author, 1 custom property"), "{said:?}");
    assert_eq!(
        app.tabs[0].pdf.metadata().custom,
        other.custom,
        "kept before OK"
    );
    click_named(&mut app, &ctx, "OK");
    let m = app.tabs[0].pdf.metadata();
    assert_eq!(m.info.author.as_deref(), Some("Walrus Ltd"));
    assert_eq!(m.custom, custom(&[("Client", "Acme"), ("Kept", "Yes")]));
    let source = m.fields.iter().find(|f| f.label() == "dc:source").unwrap();
    assert_eq!(source.value.shown(), "Scan 3");
    assert!(!m.fields.iter().any(|f| f.label() == "xmpMM:DocumentID"));

    // A file that isn't one says so, and changes nothing.
    std::fs::write(dir.join("not.xmp"), "not XML").unwrap();
    click_named(&mut app, &ctx, "More metadata…");
    PICK_FILE.with(|s| s.set(Some(dir.join("not.xmp"))));
    click_named(&mut app, &ctx, "Apply template…");
    let why = dialog(&mut app).problem.clone().unwrap_or_default();
    assert!(why.contains("can't read this template"), "{why:?}");
    assert!(!dialog(&mut app).changed());
    let _ = std::fs::remove_dir_all(&dir);
}
