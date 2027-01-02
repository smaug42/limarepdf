use super::chrome::{SIDE_WIDTH, SWITCH_TO_MINIMAL, TOAST_SECONDS};
use super::ocr::editable_summary;
use super::*;
use crate::page_text;
use crate::signatures::SigState;
use limarepdf_core::{
    password_seam, Cipher, Encryption, FontChoice, Restrictions, SignPlace, TrustRole,
};

mod add_validation;
mod align;
mod attachments;
mod backdrop;
mod bookmarks;
mod callouts;
mod clipboard_pictures;
mod comment_clicks;
mod copy_objects;
mod destinations;
mod digital_sign;
mod document_metadata;
mod drawing_tools;
mod finding;
mod flipping;
mod form_buttons;
mod form_data;
mod form_detect;
mod form_filling;
mod form_layout;
mod form_lists;
mod form_making;
mod form_props;
mod form_settings;
mod forms;
mod hidden;
mod history;
mod hover_cursors;
mod input_methods;
mod links;
mod minimal;
mod minimal_tasks;
mod new_document;
mod ocr_area;
mod ocr_correct;
mod ocr_edit_scan;
mod ocr_editable;
mod ocr_languages;
mod ocr_picture;
mod ocr_uncertain;
mod order;
mod organise;
mod overflow;
mod paragraph_format;
mod paragraphs;
mod picture_crop;
mod polish;
mod polygons;
mod redact_marks;
mod redaction_looks;
mod reduce;
mod replace;
mod resize_pages;
mod review;
mod review_status;
mod rulers;
mod save_image;
mod security;
mod settings_window;
mod several_comments;
mod shortcuts;
mod sign;
mod sign_protected;
mod spelling;
mod tabs;
mod tasks;
mod text_align;
mod tools;
mod turned_comments;
mod turned_lines;
mod turning;
mod typing_box;
mod typing_menus;
mod underline;
mod writers;

/// The height of the window the tests draw: room for the commands above the pages.
const TEST_HEIGHT: f32 = 1000.0;

/// A window wide enough for Edit's band to show every group whole, its Paragraph among
/// them: from about 1620 points since Paragraph has the indents and Line spacing ▾
/// (#241). At the tests' usual 1400, Paragraph folds to one icon.
const WIDE: f32 = 1700.0;

thread_local! {
    /// The file the save chooser gives next, once (see [`App::save_as`]).
    pub(super) static SAVE_AS: std::cell::Cell<Option<PathBuf>> =
        const { std::cell::Cell::new(None) };
    /// The folder the folder chooser gives next, once (see [`App::pick_folder`]).
    pub(super) static FOLDER: std::cell::Cell<Option<PathBuf>> =
        const { std::cell::Cell::new(None) };
    /// The file the open chooser gives next, once (see [`App::pick_file`]).
    pub(super) static PICK_FILE: std::cell::Cell<Option<PathBuf>> =
        const { std::cell::Cell::new(None) };
    /// The files the open chooser gives next, once (see [`App::pick_files`]).
    pub(super) static PICK_FILES: std::cell::Cell<Option<Vec<PathBuf>>> =
        const { std::cell::Cell::new(None) };
    /// The folder each file chooser asked started in, `None` for the system chooser's
    /// own choice (see [`App::first_there`]).
    pub(super) static STARTED_IN: std::cell::RefCell<Vec<Option<PathBuf>>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The emails a send button's Save and email wrote, with the files whose folders
    /// were shown (see [`email_with_folder`]).
    pub(super) static EMAILED: std::cell::RefCell<Vec<(String, PathBuf)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[test]
fn window_size_is_known_without_its_position() {
    // On Wayland apps aren't told where their window is, so egui has no `inner_rect`.
    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 600.0),
        )),
        ..Default::default()
    };
    let mut size = egui::Vec2::ZERO;
    let mut out = ctx.run_ui(raw, |ui| size = ui.ctx().input(window_size));
    out.textures_delta.clear();
    assert_eq!(size, egui::vec2(900.0, 600.0));
}

/// An app with `n` tabs of one blank page, each with an unsaved change (a second page),
/// and the last one active. Nothing is read from or written to the user's settings.
fn app_with(ctx: &egui::Context, n: usize) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    for _ in 0..n {
        let mut pdf = Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        assert!(app.add_tab(ctx, pdf, None, None, false));
        let t = app.tabs.last_mut().unwrap();
        assert!(t.edit(ctx, |p| p.insert_blank(1, 612.0, 792.0)));
    }
    app.active = n - 1;
    app
}

/// Draw the whole window `width` points wide with `events`, and return its AccessKit tree.
fn window(
    app: &mut App,
    ctx: &egui::Context,
    width: f32,
    events: Vec<egui::Event>,
) -> egui::accesskit::TreeUpdate {
    (window_output(app, ctx, width, events).platform_output)
        .accesskit_update
        .expect("the window's widgets")
}

/// Draw the whole window `width` points wide with `events`, and return all it gave out: the
/// pointer's cursor among the rest.
fn window_output(
    app: &mut App,
    ctx: &egui::Context,
    width: f32,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, TEST_HEIGHT),
        )),
        events,
        ..Default::default()
    };
    let mut frame = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut frame));
    out.textures_delta.clear();
    out
}

/// The window drawn `width` points wide once settled.
fn settled_at(app: &mut App, ctx: &egui::Context, width: f32) -> egui::accesskit::TreeUpdate {
    for _ in 0..4 {
        window(app, ctx, width, vec![]);
    }
    window(app, ctx, width, vec![])
}

/// The names of the controls Tab can reach, drawn `width` points wide once settled.
fn focusable(app: &mut App, ctx: &egui::Context, width: f32) -> Vec<Option<String>> {
    let tree = settled_at(app, ctx, width);
    tree.nodes
        .iter()
        .filter(|(_, n)| n.supports_action(egui::accesskit::Action::Focus))
        .map(|(_, n)| n.label().map(str::to_string))
        .collect()
}

#[test]
fn every_control_has_a_name_at_every_width() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    for width in [1400.0, 1000.0, 760.0, 560.0, 400.0] {
        // The panels' resize handles too.
        let tree = settled_at(&mut app, &ctx, width);
        assert_eq!(dlg::unclear_names(&tree), [""; 0], "at {width}");
        let names = focusable(&mut app, &ctx, width);
        for name in ["File", "Open", "Save", "Print", "Edit", "View"] {
            assert!(names.contains(&Some(name.into())), "no {name} at {width}");
        }
    }
}

/// Adds to `bad` the controls in `tree` whose names don't say what they are, in
/// `what`'s state.
fn note_unclear(tree: &egui::accesskit::TreeUpdate, what: &str, bad: &mut Vec<String>) {
    bad.extend(
        dlg::unclear_names(tree)
            .into_iter()
            .map(|n| format!("{what}: {n}")),
    );
}

/// Adds to `bad` the controls whose names don't say what they are in `what`'s state,
/// wide and narrow.
fn clear_names(app: &mut App, ctx: &egui::Context, what: &str, bad: &mut Vec<String>) {
    for width in [1400.0, 560.0] {
        let tree = settled_at(app, ctx, width);
        note_unclear(&tree, &format!("{what} at {width}"), bad);
    }
}

/// Clicks the control named `name` in the whole window, 1400 points wide.
fn click_named(app: &mut App, ctx: &egui::Context, name: &str) {
    let tree = settled_at(app, ctx, 1400.0);
    let p = middle(&tree, name);
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    window(app, ctx, 1400.0, vec![press(p, true)]);
    window(app, ctx, 1400.0, vec![press(p, false)]);
}

/// G06: contextual controls are named too: each tool's inspector, text being added and
/// a line edited on the page, each kind of comment selected, each side view, Fill and
/// sign with saved signatures, the lists, menus and command search opened, and Print's
/// states (V01).
#[test]
fn controls_have_clear_names_in_every_state() {
    use crate::signing::{Entry, Saved};
    use limarepdf_core::{BookmarkPlace, Shape, ShapeLook, SignRole, SignStyle, TextStyle};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let mut comments = Vec::new();
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(
            0,
            (100.0, 200.0),
            "Walrus",
            FontChoice::default(),
            40.0,
            [0.0; 3],
        )?;
        let yellow = [1.0, 1.0, 0.0];
        comments.push(p.add_note(0, (300.0, 600.0), yellow, "Walrus", "Tester")?);
        let style = TextStyle::default();
        let rect = [300.0, 300.0, 500.0, 360.0];
        comments.push(p.add_text_box(0, rect, "Walrus", &style, "Tester")?);
        for (shape, rect) in [
            (Shape::Rect, [100.0, 400.0, 200.0, 500.0]),
            (Shape::Line, [100.0, 520.0, 200.0, 560.0]),
        ] {
            let look = ShapeLook::default();
            let red = Some([1.0, 0.0, 0.0]);
            comments.push(p.add_shape_annotation(0, shape, rect, red, &look, "Tester")?);
        }
        // A cloud and a polyline (#243).
        let cloud = ShapeLook {
            cloudy: true,
            ..ShapeLook::default()
        };
        let (red, corners) = (Some([1.0, 0.0, 0.0]), [(250.0, 400.0), (350.0, 420.0)]);
        let three = [&corners[..], &[(300.0, 480.0)]].concat();
        comments.push(p.add_polygon(0, &three, true, red, &cloud, "Tester")?);
        let open = ShapeLook::default();
        comments.push(p.add_polygon(0, &corners, false, red, &open, "Tester")?);
        // A file attachment (#245): its Icon, file, Open file and Save file….
        let (blue, at) = ([0.0, 0.35, 0.9], (450.0, 600.0));
        comments.push(p.add_attachment(0, at, blue, "a.txt", b"Walrus", "Tester")?);
        p.add_bookmark("Walrus", 0, BookmarkPlace::End).map(drop)
    }));
    app.tabs[0].query = "Walrus".into();
    app.tabs[0].run_search();
    searched(&mut app, &ctx);
    assert!(!app.tabs[0].hits.is_empty());
    let mut bad = Vec::new();
    clear_names(&mut app, &ctx, "Read", &mut bad);

    for tool in [
        Tool::Select,
        Tool::Text,
        Tool::Image,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Polygon,
        Tool::Cloud,
        Tool::Line,
        Tool::Polyline,
        Tool::Note,
        Tool::Attach,
        Tool::TextBox,
        Tool::Callout,
        Tool::Pen,
        Tool::Stamp,
        Tool::Redact,
        Tool::Sign,
        Tool::DigitalSign,
        Tool::OcrArea,
    ] {
        // Not through the command, which asks for a picture for Image.
        app.tabs[0].ed.set_tool(tool);
        clear_names(&mut app, &ctx, &format!("{tool:?}"), &mut bad);
    }

    // Text being added on the page, and a line of page text edited there; the page's
    // top in view (the search went to its match).
    app.act(&ctx, Act::FirstPage);
    app.act(&ctx, Act::Tool(Tool::Text));
    let (page, k) = page_on_screen(&mut app, &ctx);
    let p = page + egui::vec2(300.0, 100.0) * k;
    window(&mut app, &ctx, 1400.0, click_at(p));
    assert!(app.tabs[0].ed.adding.is_some());
    clear_names(&mut app, &ctx, "Adding text", &mut bad);
    app.act(&ctx, Act::Tool(Tool::Read));
    app.act(&ctx, Act::Tool(Tool::Text));
    let (page, k) = page_on_screen(&mut app, &ctx);
    let p = page + egui::vec2(160.0, 190.0) * k;
    window(&mut app, &ctx, 1400.0, click_at(p));
    assert!(app.tabs[0].ed.typing_on_page());
    clear_names(&mut app, &ctx, "Editing a line", &mut bad);
    app.act(&ctx, Act::Tool(Tool::Read));

    for (n, id) in comments.into_iter().enumerate() {
        app.tabs[0].ed.selection = Selection::one_annot(0, id);
        clear_names(&mut app, &ctx, &format!("Comment {n}"), &mut bad);
    }
    app.tabs[0].ed.selection = Selection::None;

    // Each section of the document's inspector opened, then with pages selected.
    for s in [
        Section::Properties,
        Section::Security,
        Section::Crop,
        Section::Resize,
        Section::HeaderFooter,
        Section::Watermark,
        Section::Ocr,
        Section::Scans,
        Section::Export,
        Section::Split,
    ] {
        app.reveal(s);
        clear_names(&mut app, &ctx, &format!("{s:?}"), &mut bad);
    }
    app.reveal_labels();
    clear_names(&mut app, &ctx, "Selected pages", &mut bad);
    app.tabs[0].ed.selection = Selection::None;

    app.side.set_open(true);
    for (side, what) in [
        (Side::Pages, "Pages"),
        (Side::Search, "Search results"),
        (Side::Bookmarks, "Bookmarks"),
        (Side::Comments, "Comments"),
        (Side::FormFields, "Form fields"),
    ] {
        app.tabs[0].side = side;
        clear_names(&mut app, &ctx, what, &mut bad);
    }

    // Fill and sign with saved signatures and initials, and its choices menu open.
    for role in [SignRole::Signature, SignRole::Initials] {
        let saved = Saved::Typed {
            text: "Sam Lee".into(),
            style: SignStyle::ALL[0],
        };
        let e = Entry { saved, keep: false };
        assert_eq!(app.settings.sign.add(role, e), None);
    }
    app.act(&ctx, Act::Tool(Tool::Sign));
    clear_names(&mut app, &ctx, "Fill and sign", &mut bad);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let initials = node(&tree, "Initials 1");
    assert!(initials.is_some(), "no saved initials shown");
    app.band = Band::Forms;
    click_named(&mut app, &ctx, "Fill and sign choices");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(egui::Popup::is_any_open(&ctx), "the menu isn't open");
    note_unclear(&tree, "Fill and sign choices", &mut bad);
    app.act(&ctx, Act::Tool(Tool::Read));
    app.band = Band::Edit;

    // The font and size lists, the menu and the command search, open.
    let esc = vec![key_with(Key::Escape, egui::Modifiers::NONE)];
    app.act(&ctx, Act::Tool(Tool::Text));
    for list in ["Font", "Font sizes"] {
        click_named(&mut app, &ctx, list);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        assert!(egui::Popup::is_any_open(&ctx), "{list} isn't open");
        note_unclear(&tree, &format!("{list} open"), &mut bad);
        window(&mut app, &ctx, 1400.0, esc.clone());
    }
    app.act(&ctx, Act::Tool(Tool::Read));
    click_named(&mut app, &ctx, "File");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(egui::Popup::is_any_open(&ctx), "the menu isn't open");
    note_unclear(&tree, "Menu open", &mut bad);
    window(&mut app, &ctx, 1400.0, esc.clone());

    // Print with all pages, with a page range it can't print, with its Print on list
    // open, for the selected text, and as a booklet.
    let printer = print::Printer {
        name: "limarepdf-test-no-such-printer".into(),
        default: true,
    };
    let print = || {
        let printers = vec![printer.clone()];
        Box::new(dlg::Print::with_papers(printers, "test.pdf".into()))
    };
    app.dialog = Dialog::Print(app.asked(), print());
    clear_names(&mut app, &ctx, "Print", &mut bad);
    let mut range = print();
    range.all = false;
    range.pages = "9".into();
    range.error = Some("There is no page 9.".into());
    app.dialog = Dialog::Print(app.asked(), range);
    clear_names(&mut app, &ctx, "Print a page range", &mut bad);
    click_named(&mut app, &ctx, "Print on");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(egui::Popup::is_any_open(&ctx), "Print on isn't open");
    note_unclear(&tree, "Print on open", &mut bad);
    window(&mut app, &ctx, 1400.0, esc);
    let mut selected = print();
    selected.selection = Some(dlg::Layout::Original);
    app.dialog = Dialog::Print(app.asked(), selected);
    clear_names(&mut app, &ctx, "Print selected text", &mut bad);
    let mut booklet = print();
    booklet.booklet = true;
    app.dialog = Dialog::Print(app.asked(), booklet);
    clear_names(&mut app, &ctx, "Print as a booklet", &mut bad);
    app.dialog = Dialog::None;

    app.act(&ctx, Act::Palette);
    clear_names(&mut app, &ctx, "Command search", &mut bad);
    assert_eq!(bad, [""; 0]);
}

/// Batch 7b: the command search in the dialogs' look, as a launcher (option A of the
/// mockup): 16 points around it, its field as tall as the dialogs' and holding the
/// keyboard, a rule, then rows as tall, lined up with the field; Enter runs the row
/// picked and Esc closes it, wide and narrow.
#[test]
fn command_search_has_the_dialog_look() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    for width in [1400.0, 400.0] {
        app.act(&ctx, Act::Palette);
        let tree = settled_at(&mut app, &ctx, width);
        let (field, focused) = node(&tree, "Command").expect("the field");
        assert!(focused, "{width}: the keyboard isn't in the field");
        assert!(field.height() >= theme::DIALOG_CONTROL - 0.5, "{width}");
        let id = egui::Id::unique("palette");
        let at = ctx.memory(|m| m.area_rect(id)).expect("the window");
        let inset = 16.0 + ctx.global_style().visuals.window_stroke.width;
        assert!((field.left() - at.left() - inset).abs() < 1.0, "{width}");
        assert!((field.top() - at.top() - inset).abs() < 1.0, "{width}");
        let (row, _) = node(&tree, "Open…").expect("a command's row");
        assert!(row.height() >= theme::DIALOG_CONTROL - 0.5, "{width}");
        assert!(row.top() >= field.bottom() + 12.0, "{width}: no rule");
        assert!((row.left() - field.left()).abs() < 1.0, "{width}");
        assert!(at.contains_rect(row), "{width}");
        let esc = key_with(Key::Escape, egui::Modifiers::NONE);
        window(&mut app, &ctx, width, vec![esc]);
        assert!(app.palette.is_none(), "{width}: Esc didn't close it");
    }
    app.act(&ctx, Act::Palette);
    settled_at(&mut app, &ctx, 1400.0);
    let typed = egui::Event::Text("About".into());
    window(&mut app, &ctx, 1400.0, vec![typed]);
    window(&mut app, &ctx, 1400.0, vec![]);
    let enter = key_with(Key::Enter, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![enter]);
    assert!(app.palette.is_none());
    let about = matches!(app.dialog, Dialog::About(_));
    assert!(about, "Enter didn't run About");
}

/// BUG-34 (audit A18): searching "dark" lists the theme's Dark and the page colours'
/// Dark under their submenus' names, for screen readers too, and Enter runs the first.
#[test]
fn command_search_names_each_command_with_its_submenu() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Palette);
    settled_at(&mut app, &ctx, 1400.0);
    let typed = egui::Event::Text("dark".into());
    window(&mut app, &ctx, 1400.0, vec![typed]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let theme = node(&tree, "Theme: Dark").expect("the theme's Dark").0;
    let page = node(&tree, "Page colours: Dark").expect("Dark pages").0;
    assert!(theme.top() < page.top());
    assert!(node(&tree, "Dark").is_none(), "a row named only Dark");
    let enter = key_with(Key::Enter, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![enter]);
    assert!(app.palette.is_none());
    assert_eq!(app.settings.theme, egui::ThemePreference::Dark);
    use crate::settings::PageLook;
    let dark_pages = PageLook::Fixed(limarepdf_core::page_colours::PageColours::Dark);
    assert_ne!(app.settings.page_look, dark_pages);
}

/// G06: Bold and Italic say whether they are on, and Tab goes through the new text's
/// look in the order shown.
#[test]
fn text_look_controls_say_their_state_in_reading_order() {
    use egui::accesskit::Toggled;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Tool(Tool::Text));
    let toggled = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
        n.and_then(|(_, n)| n.toggled())
    };
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Bold", "Italic", "Underline", "Strikethrough"] {
        assert_eq!(toggled(&tree, name), Some(Toggled::False), "{name}");
    }
    app.tabs[0].ed.tfont.bold = true;
    app.tabs[0].ed.tlines.strike = true;
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(toggled(&tree, "Bold"), Some(Toggled::True));
    assert_eq!(toggled(&tree, "Italic"), Some(Toggled::False));
    assert_eq!(toggled(&tree, "Underline"), Some(Toggled::False));
    assert_eq!(toggled(&tree, "Strikethrough"), Some(Toggled::True));
    let font = tree.nodes.iter().find(|(_, n)| n.label() == Some("Font"));
    let value = font.and_then(|(_, n)| n.value());
    assert_eq!(value, Some("Helvetica"));

    // As Edit's Font group lays them out: the font and size, then the styles.
    let reached = tab_walk(&mut app, &ctx, 1400.0, 80);
    let look = [
        "Font",
        "Font size",
        "Font sizes",
        "Bold",
        "Italic",
        "Underline",
        "Strikethrough",
        "Text colour",
    ];
    let at = reached.iter().position(|n| n == "Font").expect("no Font");
    assert_eq!(reached[at..at + look.len()], look);

    // The list, once open, is named after the control that opened it.
    click_named(&mut app, &ctx, "Font");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let menu = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == egui::accesskit::Role::Menu);
    assert_eq!(menu.and_then(|(_, n)| n.label()), Some("Font"));
}

/// G06: Fill and sign's saved signatures and marks say which one is picked.
#[test]
fn fill_and_sign_says_which_choice_is_picked() {
    use crate::signing::{Entry, Saved, SignPick};
    use egui::accesskit::Toggled;
    use limarepdf_core::{Mark, SignRole, SignStyle};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    for text in ["Sam Lee", "S. Lee"] {
        let saved = Saved::Typed {
            text: text.into(),
            style: SignStyle::ALL[0],
        };
        let e = Entry { saved, keep: false };
        assert_eq!(app.settings.sign.add(SignRole::Signature, e), None);
    }
    app.act(&ctx, Act::Tool(Tool::Sign));
    let toggled = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
        n.and_then(|(_, n)| n.toggled())
    };
    app.tabs[0].ed.sign.pick = SignPick::Saved(SignRole::Signature, 1);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(toggled(&tree, "Signature 1"), Some(Toggled::False));
    assert_eq!(toggled(&tree, "Signature 2"), Some(Toggled::True));
    assert_eq!(toggled(&tree, "Tick"), Some(Toggled::False));
    app.tabs[0].ed.sign.pick = SignPick::Mark(Mark::Tick);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(toggled(&tree, "Signature 2"), Some(Toggled::False));
    assert_eq!(toggled(&tree, "Tick"), Some(Toggled::True));
    assert_eq!(toggled(&tree, "Cross"), Some(Toggled::False));
}

#[test]
fn fill_and_sign_leaves_digital_signing_to_the_document_menu() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Tool(Tool::Sign));
    let names = focusable(&mut app, &ctx, 1400.0);
    assert!(names.contains(&Some("Finish signing…".into())));
    // (The strip's view of the document's signatures is no signing.)
    let digital = names
        .iter()
        .flatten()
        .find(|n| n.to_lowercase().contains("digital") && *n != "Digital signatures");
    assert_eq!(digital, None);
    // The view of the signatures is in a submenu of another name, not "Digital
    // signatures" twice.
    let view = ["Forms and sign", "Digital signature", "Digital signatures"];
    assert_eq!(menu::path(Act::Signatures).unwrap(), view);
    // Signing and certifying are still in Forms and sign > Digital signature.
    for act in [Act::SignDigital, Act::Certify] {
        let a = actions::get(act);
        let path = menu::path(act).unwrap();
        assert_eq!(path, ["Forms and sign", "Digital signature", a.label]);
        app.act(&ctx, act);
        assert_eq!(app.tabs[0].ed.tool, Tool::DigitalSign);
        assert_eq!(app.tabs[0].ed.digital_certify, act == Act::Certify);
        app.act(&ctx, Act::Tool(Tool::Read));
    }
}

#[test]
fn tab_goes_through_the_bars_in_reading_order() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    // Wide enough for Paragraph whole: folded, its name is a stop too.
    let mut reached = tab_walk(&mut app, &ctx, WIDE, 46);
    // Not the zoom level, which depends on the window.
    reached.retain(|name| !name.ends_with('%'));
    // Redo is disabled, as nothing was undone, and Paste, Copy and the Font group as
    // nothing is typed or selected; planned features are no Tab stops. The status
    // bar's page box (#453), view buttons and zoom (NEW-14) before the strip; the
    // thumbnails are one stop, their list. The interface's switch ends the tab strip
    // (ENH-45). The page is no stop (PB-32), as its keys don't work while it has the
    // keyboard: from the inspector's edge Tab goes round to the tab strip.
    let bars = [
        "Untitled, unsaved",
        "Close Untitled",
        SWITCH_TO_MINIMAL,
        "File",
        "Open",
        "Save",
        "Undo",
        "Edit",
        "Insert",
        "Review",
        "Pages",
        "Forms and sign",
        "Protect",
        "View",
        "Print",
        "Compact commands",
        "Paste",
        "Edit text",
        "Find",
        "Replace",
        "Select",
        "Edit as paragraph",
        "Align objects",
        "Page",
        "Show planned features",
        "Page view",
        "Organise pages",
        "Zoom out",
        "Zoom",
        "Zoom in",
        "Pages",
        "Search results",
        "Bookmarks",
        "Comments",
        "Form fields",
        "Spelling",
        "Digital signatures",
        "Page thumbnails",
        "Side panel width",
        "Collapse the inspector",
        "Properties",
        "Opening view",
        "Inspector width",
        "Untitled, unsaved",
    ];
    assert_eq!(reached[..bars.len()], bars);
}

/// The status bar's zoom stays where it is as it is used: its menu says the zoom alone,
/// in room for any zoom, so Zoom in and out don't move when the zoom stops following the
/// width (the user's find, batch 41) or gains a figure. Fit width is ticked in its menu.
#[test]
fn the_status_bar_zoom_stays_put_when_zooming() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    let tree = ty.pause(&mut app);
    assert!(app.tabs[0].fit, "not fitting the width at first");
    let said = |tree: &egui::accesskit::TreeUpdate| -> Vec<String> {
        (tree.nodes.iter())
            .filter_map(|(_, n)| n.label().map(str::to_string))
            .filter(|l| l.starts_with("Zoom ") && l.ends_with('%'))
            .collect()
    };
    let menu = said(&tree);
    assert!(menu.len() == 1 && !menu[0].contains("Fit"), "{menu:?}");
    let (zoom_in, _) = node(&tree, "Zoom in").expect("Zoom in");
    let p = zoom_in.center();
    // Zoomed in past 100%, then much further: the buttons stay.
    for clicks in [1, 4] {
        for _ in 0..clicks {
            ty.click(&mut app, p);
        }
        let tree = ty.pause(&mut app);
        let (now, _) = node(&tree, "Zoom in").expect("Zoom in");
        assert_eq!(now, zoom_in, "Zoom in moved, at {:?}", said(&tree));
    }
    assert!(!app.tabs[0].fit);
}

/// The name of the control with the keyboard in `tree`; `None` with nothing.
fn focused_name(ctx: &egui::Context, tree: &egui::accesskit::TreeUpdate) -> Option<String> {
    ctx.memory(|m| m.focused())?;
    let (_, n) = tree.nodes.iter().find(|(id, _)| *id == tree.focus)?;
    n.label().map(str::to_string)
}

/// Press F6 (Shift+F6 when `back`) in the window `width` points wide; the name of the
/// control that then has the keyboard, `None` with nothing.
fn f6_at(app: &mut App, ctx: &egui::Context, width: f32, back: bool) -> Option<String> {
    let shift = if back {
        egui::Modifiers::SHIFT
    } else {
        egui::Modifiers::NONE
    };
    window(app, ctx, width, vec![key_with(Key::F6, shift)]);
    let tree = window(app, ctx, width, vec![]);
    focused_name(ctx, &tree)
}

fn f6(app: &mut App, ctx: &egui::Context, back: bool) -> Option<String> {
    f6_at(app, ctx, 1400.0, back)
}

/// ENH-10: F6 goes round the window's regions in the order they are on screen, and
/// Shift+F6 back, each time to the control last used there, else the first; the page
/// takes the keys with nothing focused, outlined. With nothing focused, the keys are
/// the page's, so F6 goes on from there.
#[test]
fn f6_goes_round_the_regions_of_the_window() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    settled_at(&mut app, &ctx, 1400.0);
    // The status bar's first stop is its page box (#453).
    let round = [
        Some("Collapse the inspector"),
        Some("Page"),
        Some("Untitled, unsaved"),
        Some("File"),
        Some("Pages"),
        None,
        Some("Collapse the inspector"),
    ];
    for want in round {
        assert_eq!(f6(&mut app, &ctx, false).as_deref(), want);
    }
    assert!(
        !app.tabs[0].page_ring,
        "outlined with the keyboard elsewhere"
    );
    assert_eq!(f6(&mut app, &ctx, true), None);
    assert!(app.tabs[0].page_ring, "the page isn't outlined");
    // A click takes the outline away, as anything taking the keyboard does.
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let p = node(&tree, "Page 1").expect("the page").0.center();
    window(&mut app, &ctx, 1400.0, click_at(p));
    settled_at(&mut app, &ctx, 1400.0);
    assert!(!app.tabs[0].page_ring, "still outlined after a click");

    // Back the other way, to where the keyboard was last in each region.
    let side = Some("Pages");
    assert_eq!(f6(&mut app, &ctx, true).as_deref(), side);
    assert_eq!(f6(&mut app, &ctx, true).as_deref(), Some("File"));
    let tab = key_with(Key::Tab, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![tab]);
    let tree = window(&mut app, &ctx, 1400.0, vec![]);
    assert_eq!(focused_name(&ctx, &tree).as_deref(), Some("Open"));
    let doc = Some("Untitled, unsaved");
    assert_eq!(f6(&mut app, &ctx, true).as_deref(), doc);
    assert_eq!(f6(&mut app, &ctx, false).as_deref(), Some("Open"));

    // A notice is a region of its own, between the commands and navigation. (Its
    // button greyed as its command, #466: one an untitled document can use.)
    app.tabs[0].show_banner(crate::banners::recovered("10:00", false));
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(f6(&mut app, &ctx, false).as_deref(), Some("Save as…"));
    assert_eq!(f6(&mut app, &ctx, false).as_deref(), side);
}

/// ENH-10: in a narrow window the folded panels' strips are regions in their place;
/// with no document open, F6 goes between the tab strip (the interface's switch alone,
/// ENH-45), the top bar and the start screen.
#[test]
fn f6_goes_round_narrow_windows_and_the_start_screen() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    settled_at(&mut app, &ctx, 700.0);
    assert!(!app.side.shown() && !app.inspector.shown());
    // The side panel folded away, its strip stays, to bring it back.
    let round = [
        Some("Expand the inspector"),
        Some("Page"),
        Some("Untitled, unsaved"),
        Some("File"),
        Some("Pages"),
        None,
    ];
    for want in round {
        assert_eq!(f6_at(&mut app, &ctx, 700.0, false).as_deref(), want);
    }

    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    settled_at(&mut app, &ctx, 1400.0);
    let round = [SWITCH_TO_MINIMAL, "File", "Open PDF…", SWITCH_TO_MINIMAL];
    for want in round {
        assert_eq!(f6(&mut app, &ctx, false).as_deref(), Some(want));
    }
    assert_eq!(f6(&mut app, &ctx, true).as_deref(), Some("Open PDF…"));
}

/// ENH-10: F6 leaves typing open on the page (new text, a line being edited, a new
/// note or text box), and coming back gives it the keyboard again, to go on typing.
#[test]
fn f6_leaves_typing_open_on_the_page_and_comes_back_to_it() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let none = egui::Modifiers::NONE;
    let ty = Typist::new(&ctx);
    for case in ["new text", "line on the page", "new note", "new text box"] {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        let note = typing_doc(&mut app, &ctx);
        start_typing(&mut app, &ty, case, note);
        ty.text(&mut app, "Seal");
        let typing = app.tabs[0].ed.typing_id().expect("typing");
        assert_eq!(ctx.memory(|m| m.focused()), Some(typing), "{case}");
        let tree = ty.key(&mut app, Key::F6, none);
        ty.pause(&mut app);
        let away = focused_name(&ctx, &tree);
        // The inspector's first control: its heading's pin, with a tool that puts
        // things down (batch 42), else its collapse button.
        let first = match app.tabs[0].ed.keeps_pin() {
            true => "Keep tool active",
            false => "Collapse the inspector",
        };
        assert_eq!(away.as_deref(), Some(first), "{case}");
        assert_eq!(app.tabs[0].ed.typing_id(), Some(typing), "{case}: ended");
        let tree = ty.key(&mut app, Key::F6, egui::Modifiers::SHIFT);
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(typing),
            "{case}: not back"
        );
        assert!(!app.tabs[0].page_ring, "{case}: outlined while typing");
        assert_eq!(focused_text(&tree).as_deref(), Some("Seal"), "{case}");
        ty.text(&mut app, "s");
        let tree = ty.pause(&mut app);
        assert_eq!(focused_text(&tree).as_deref(), Some("Seals"), "{case}");
        ty.key(&mut app, Key::Escape, none);
        ty.pause(&mut app);
        let lines: Vec<String> = app.tabs[0]
            .pdf
            .page_objects(0)
            .unwrap()
            .into_iter()
            .filter_map(|o| o.text)
            .collect();
        let kept =
            lines.contains(&"Seals".to_string()) || comments(&app).contains(&"Seals".to_string());
        assert!(kept, "{case}: {lines:?} {:?}", comments(&app));
    }
}

/// BUG-41: typing whose change can't be made isn't lost. A line's typing ended (Esc, or
/// a click away) when its change fails comes back on the page to go on with, the reason
/// shown and the document as it was; ended again unchanged, it is left out, and that is
/// said.
#[test]
fn typing_whose_change_fails_comes_back_to_go_on_with() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let none = egui::Modifiers::NONE;
    let ty = Typist::new(&ctx);
    for end in ["Esc", "a click away"] {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        let note = typing_doc(&mut app, &ctx);
        let (min, k) = ty.page(&mut app);
        start_typing(&mut app, &ty, "line on the page", note);
        ty.text(&mut app, "Seal");
        let typing = app.tabs[0].ed.typing_id().expect("typing");
        // The line goes from the document behind the editor's back: its change fails.
        let t = &mut app.tabs[0];
        let objs = t.pdf.page_objects(0).unwrap();
        let line = objs.iter().position(|o| o.text.as_deref() == Some("Otter"));
        t.pdf.delete_objects(0, &[line.expect("the line")]).unwrap();
        let (state, lines) = (t.state(), line_texts(&t.pdf, 0));
        match end {
            "Esc" => drop(ty.key(&mut app, Key::Escape, none)),
            _ => ty.click(&mut app, min + egui::vec2(300.0, 600.0) * k),
        }
        ty.pause(&mut app);
        assert_eq!(message(&app).0, "Error", "{end}");
        // The message closed as it was opened: by Esc, or a click.
        let tree = ty.pause(&mut app);
        match end {
            "Esc" => drop(ty.key(&mut app, Key::Escape, none)),
            _ => ty.click(&mut app, middle(&tree, "OK")),
        }
        let tree = ty.pause(&mut app);
        assert!(
            matches!(app.dialog, Dialog::None),
            "{end}: the message stayed"
        );
        assert_eq!(
            app.tabs[0].ed.typing_id(),
            Some(typing),
            "{end}: typing lost"
        );
        assert_eq!(focused_text(&tree).as_deref(), Some("Seal"), "{end}");
        let t = &app.tabs[0];
        assert!(t.state() == state, "{end}: changed");
        assert_eq!(line_texts(&t.pdf, 0), lines, "{end}");
        // Ended again as it is: left out, and said.
        ty.key(&mut app, Key::Escape, none);
        ty.pause(&mut app);
        assert_eq!(app.tabs[0].ed.typing_id(), None, "{end}: still typing");
        let said = toast(&app).unwrap_or_default();
        assert!(said.contains("left out"), "{end}: {said:?}");
        let t = &app.tabs[0];
        assert!(t.state() == state, "{end}: changed after");
        assert_eq!(line_texts(&t.pdf, 0), lines, "{end}");
    }
}

/// ENH-39: typing open on the page (new text, a line being edited, a new note or text
/// box) waits while another tab is in front, and has the keyboard again when its tab
/// comes back, to go on typing, as a word processor's document does.
#[test]
fn typing_left_in_another_tab_has_the_keyboard_again_on_return() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let none = egui::Modifiers::NONE;
    let ty = Typist::new(&ctx);
    let to_tab = |app: &mut App, name: &str| {
        let tree = ty.pause(app);
        ty.click(app, middle(&tree, name));
    };
    for case in ["new text", "line on the page", "new note", "new text box"] {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        let note = typing_doc(&mut app, &ctx);
        pages_tab(&mut app, &ctx, 1);
        app.tabs[0].path = Some(PathBuf::from("/nonexistent/seal.pdf"));
        app.tabs[1].path = Some(PathBuf::from("/nonexistent/otter.pdf"));
        app.active = 0;
        start_typing(&mut app, &ty, case, note);
        ty.text(&mut app, "Seal");
        let typing = app.tabs[0].ed.typing_id().expect("typing");
        to_tab(&mut app, "otter.pdf");
        assert_eq!(app.active, 1, "{case}");
        to_tab(&mut app, "seal.pdf, unsaved");
        assert_eq!(app.active, 0, "{case}");
        assert_eq!(app.tabs[0].ed.typing_id(), Some(typing), "{case}: ended");
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(typing),
            "{case}: not back"
        );
        // Its typing's history came back with it (ENH-32).
        let tree = ty.key(&mut app, Key::Z, CTRL);
        let undone = focused_text(&tree);
        assert_ne!(undone.as_deref(), Some("Seal"), "{case}: no undo");
        let tree = ty.key(&mut app, Key::Y, CTRL);
        let redone = focused_text(&tree);
        assert_eq!(redone.as_deref(), Some("Seal"), "{case}: no redo");
        ty.text(&mut app, "s");
        let tree = ty.pause(&mut app);
        assert_eq!(focused_text(&tree).as_deref(), Some("Seals"), "{case}");
        ty.key(&mut app, Key::Escape, none);
        ty.pause(&mut app);
        let lines: Vec<String> = app.tabs[0]
            .pdf
            .page_objects(0)
            .unwrap()
            .into_iter()
            .filter_map(|o| o.text)
            .collect();
        let kept =
            lines.contains(&"Seals".to_string()) || comments(&app).contains(&"Seals".to_string());
        assert!(kept, "{case}: {lines:?} {:?}", comments(&app));
    }
}

/// ENH-10, ENH-38: the band's Font group, reached by F6 and Tab, changes the typing left
/// open on the page, as with the mouse: Bold for the words selected there.
#[test]
fn the_band_changes_typing_left_open_by_f6() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let none = egui::Modifiers::NONE;
    let ty = Typist::new(&ctx);
    for (case, word) in [("new text", "Seal"), ("line on the page", "Otter")] {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        let note = typing_doc(&mut app, &ctx);
        start_typing(&mut app, &ty, case, note);
        if case == "new text" {
            ty.text(&mut app, word);
            ty.key(&mut app, Key::A, egui::Modifiers::COMMAND);
        }
        // Round to the commands, then along them.
        let mut tree = ty.key(&mut app, Key::F6, none);
        for _ in 0..8 {
            if focused_name(&ctx, &tree).as_deref() == Some("File") {
                break;
            }
            tree = ty.key(&mut app, Key::F6, none);
        }
        for _ in 0..30 {
            if focused_name(&ctx, &tree).as_deref() == Some("Bold") {
                break;
            }
            tree = ty.key(&mut app, Key::Tab, none);
        }
        assert_eq!(focused_name(&ctx, &tree).as_deref(), Some("Bold"), "{case}");
        ty.key(&mut app, Key::Space, none);
        ty.pause(&mut app);
        assert!(app.tabs[0].ed.typing_id().is_some(), "{case}: ended");
        ty.key(&mut app, Key::Escape, none);
        ty.pause(&mut app);
        let fonts = line_fonts(&app.tabs[0].pdf, 0);
        let bold = fonts
            .iter()
            .flatten()
            .any(|(t, f)| t.trim() == word && f.ends_with("Bold"));
        assert!(bold, "{case}: {fonts:?}");
    }
}

/// ENH-10: in a form, Tab moves between the fields and F6 leaves them, keeping what was
/// typed; F6 back returns to the field left, to go on typing.
#[test]
fn f6_leaves_a_form_and_comes_back_to_the_field() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let none = egui::Modifiers::NONE;
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let pdf = form_doc(&[("name", 1), ("city", 1)]);
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let ty = Typist::new(&ctx);
    ty.click_field(&mut app, "name", 0);
    ty.text(&mut app, "Ada");
    ty.key(&mut app, Key::Tab, none);
    ty.text(&mut app, "Os");
    let tree = ty.key(&mut app, Key::F6, none);
    ty.pause(&mut app);
    let away = focused_name(&ctx, &tree);
    assert_eq!(away.as_deref(), Some("Collapse the inspector"));
    assert_eq!(saved_field(&app.tabs[0], "name"), "Ada");
    assert_eq!(saved_field(&app.tabs[0], "city"), "Os");
    let tree = ty.key(&mut app, Key::F6, egui::Modifiers::SHIFT);
    assert_eq!(focused_text(&tree).as_deref(), Some("Os"));
    ty.text(&mut app, "lo");
    ty.key(&mut app, Key::Tab, none);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "city"), "Oslo");
}

/// ENH-10: F6 does nothing while a dialog, the command search or a menu is open: they
/// keep the keyboard until closed.
#[test]
fn f6_waits_for_dialogs_and_menus() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let esc = key_with(Key::Escape, egui::Modifiers::NONE);
    app.act(&ctx, Act::Palette);
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(f6(&mut app, &ctx, false).as_deref(), Some("Command"));
    assert!(app.palette.is_some());
    window(&mut app, &ctx, 1400.0, vec![esc.clone()]);

    app.dialog = Dialog::Message("Walrus".into(), "The seal ate the fish.".into());
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let before = focused_name(&ctx, &tree);
    assert_eq!(f6(&mut app, &ctx, false), before);
    assert!(matches!(app.dialog, Dialog::Message(..)));
    app.dialog = Dialog::None;
    settled_at(&mut app, &ctx, 1400.0);

    click_named(&mut app, &ctx, "File");
    settled_at(&mut app, &ctx, 1400.0);
    assert!(egui::Popup::is_any_open(&ctx), "the menu didn't open");
    f6(&mut app, &ctx, false);
    assert!(egui::Popup::is_any_open(&ctx), "F6 closed the menu");
}

/// PB-159: two notices whose buttons differ in width, once settled, are drawn in one pass.
/// Each keeps its own buttons' width; sharing one, each found the other's, and every frame
/// was laid out twice.
#[test]
fn two_notices_settle() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.tabs[0].show_banner(crate::banners::changed_on_disk());
    app.tabs[0].show_banner(crate::banners::no_copies("the folder is full"));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let dismiss = (tree.nodes.iter())
        .filter(|(_, n)| n.label() == Some("Dismiss"))
        .count();
    assert_eq!(dismiss, 2, "both notices shown");
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, TEST_HEIGHT),
        )),
        ..Default::default()
    };
    let mut frame = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(&mut app, ui, &mut frame));
    // Glyphs this pass adds to the font atlas aren't uploaded anywhere: with debug
    // assertions, dropping them unapplied panics (it did under load).
    out.textures_delta.clear();
    let o = out.platform_output;
    let why = o.request_discard_reasons;
    assert!(why.is_empty(), "{} passes: {why:?}", o.num_completed_passes);
}

/// ENH-10: each region is named for screen readers, with its role, and the document's
/// tab says it is the one shown.
#[test]
fn regions_are_named_for_screen_readers() {
    use egui::accesskit::Role;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.tabs[0].show_banner(crate::banners::changed_on_disk());
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let has = |role: Role, label: &str| {
        tree.nodes
            .iter()
            .any(|(_, n)| n.role() == role && n.label() == Some(label))
    };
    for (role, label) in [
        (Role::TabList, "Tabs"),
        (Role::Toolbar, "Edit commands"),
        (Role::Region, "Notices"),
        (Role::Navigation, "Navigation"),
        (Role::Navigation, "Pages"),
        (Role::Main, "Document"),
        (Role::Complementary, "Inspector"),
        (Role::Status, "Status bar"),
    ] {
        assert!(has(role, label), "no {role:?} named {label}");
    }
    let (_, tab) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Untitled, unsaved"))
        .expect("the tab");
    assert_eq!((tab.role(), tab.is_selected()), (Role::Tab, Some(true)));
    // The inspector's pop-out over the pages, from its strip in a narrow window.
    app.popout = true;
    let tree = settled_at(&mut app, &ctx, 700.0);
    let inspectors = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Complementary && n.label() == Some("Inspector"))
        .count();
    assert_eq!(inspectors, 2, "the strip and the pop-out");
}

/// ENH-11: the edges of the side panel and the inspector, reached by Tab, move from
/// the keyboard: the arrow keys 10 points, 50 with Shift, Home to the narrowest and
/// End to half the window, never folding the panel away; the keyboard stays on them.
#[test]
fn panel_edges_move_from_the_keyboard() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    settled_at(&mut app, &ctx, 1400.0);
    let (none, shift) = (egui::Modifiers::NONE, egui::Modifiers::SHIFT);
    // Each panel's width from where its edge is: the side panel's after the strip, the
    // inspector's from the window's right.
    for (edge, wider, narrower, width) in [
        (
            "Side panel width",
            Key::ArrowRight,
            Key::ArrowLeft,
            (|x: f32| x - RAIL_WIDTH) as fn(f32) -> f32,
        ),
        ("Inspector width", Key::ArrowLeft, Key::ArrowRight, |x| {
            1400.0 - x
        }),
    ] {
        let mut tree = window(&mut app, &ctx, 1400.0, vec![]);
        for _ in 0..80 {
            if focused_name(&ctx, &tree).as_deref() == Some(edge) {
                break;
            }
            window(&mut app, &ctx, 1400.0, vec![key_with(Key::Tab, none)]);
            tree = window(&mut app, &ctx, 1400.0, vec![]);
        }
        assert_eq!(focused_name(&ctx, &tree).as_deref(), Some(edge), "Tab");
        let start = width(node(&tree, edge).expect("the edge").0.center().x);
        let mut press = |key: Key, modifiers: egui::Modifiers| {
            window(&mut app, &ctx, 1400.0, vec![key_with(key, modifiers)]);
            let tree = window(&mut app, &ctx, 1400.0, vec![]);
            let (at, focused) = node(&tree, edge).expect("the edge");
            assert!(focused, "{edge} {key:?}: the keyboard left it");
            width(at.center().x)
        };
        for (key, modifiers, want) in [
            (wider, none, start + 10.0),
            (wider, shift, start + 60.0),
            (narrower, none, start + 50.0),
        ] {
            let got = press(key, modifiers);
            let why = format!("{edge} {key:?}: {got}, not {want}");
            assert!((got - want).abs() < 0.5, "{why}");
        }
        // Half the window; the edge's place is a few points off its panel's border, at
        // most its grab width.
        let end = press(Key::End, none);
        assert!((end - 700.0).abs() <= 8.0, "{edge} End: {end}");
        // As narrow as the panel goes (the inspector no narrower than its contents),
        // and no further.
        let home = press(Key::Home, none);
        // (The inspector starts as narrow as the document's sections let it be.)
        let narrowest = home <= start && home >= panels::NARROWEST - 8.0;
        assert!(narrowest, "{edge} Home: {home}");
        let below = press(narrower, shift);
        assert_eq!(below, home, "{edge}: narrower than the narrowest");
    }
    let open = app.side.shown() && app.inspector.shown();
    assert!(open, "a panel folded away");
}

/// ENH-11: the outline that moves new text with the mouse is no stop for the keyboard;
/// as in word processors, Esc keeps the text, selected, and the arrow keys move it.
#[test]
fn new_text_moves_from_the_keyboard_once_kept() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let (min, k) = page_on_screen(&mut app, &ctx);
    app.act(&ctx, Act::Tool(Tool::Text));
    let at = min + egui::vec2(100.0, 200.0) * k;
    window(&mut app, &ctx, 1400.0, click_at(at));
    settled_at(&mut app, &ctx, 1400.0);
    let typed = egui::Event::Text("Seal".into());
    window(&mut app, &ctx, 1400.0, vec![typed]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let (_, grip) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Move the text"))
        .expect("the outline");
    let stop = grip.supports_action(egui::accesskit::Action::Focus);
    assert!(!stop, "the outline is a stop for Tab");
    let none = egui::Modifiers::NONE;
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Escape, none)]);
    settled_at(&mut app, &ctx, 1400.0);
    let before = boxes(&app, 0);
    assert!(held(&app).is_some(), "the new text isn't selected");
    let right = key_with(Key::ArrowRight, none);
    window(&mut app, &ctx, 1400.0, vec![right]);
    settled_at(&mut app, &ctx, 1400.0);
    let after = boxes(&app, 0);
    let (b, a) = (before.last().unwrap(), after.last().unwrap());
    assert!((a[0] - b[0] - 1.0).abs() < 0.01, "{b:?} to {a:?}");
}

/// Esc while new text is being moved by its outline cancels the move, as Esc cancels a
/// drag under way: the text goes back where it was, still being typed.
#[test]
fn esc_while_moving_new_text_puts_it_back() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let (min, k) = page_on_screen(&mut app, &ctx);
    app.act(&ctx, Act::Tool(Tool::Text));
    let at = min + egui::vec2(100.0, 200.0) * k;
    window(&mut app, &ctx, 1400.0, click_at(at));
    settled_at(&mut app, &ctx, 1400.0);
    let typed = egui::Event::Text("Seal".into());
    window(&mut app, &ctx, 1400.0, vec![typed]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let place = |app: &App| app.tabs[0].ed.adding.as_ref().map(|a| a.at);
    let start = place(&app).expect("the new text");
    // On the band around the outline, 3 to 6 points out from the text, at its left.
    let (text, _) = node(&tree, page_text::NAME).expect("the new text");
    let p = egui::pos2(text.min.x - 4.5, text.center().y);
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::PointerMoved(p), press(p, true)],
    );
    for i in 1..=4 {
        let to = p + egui::vec2(10.0, 8.0) * i as f32;
        window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(to)]);
    }
    assert_ne!(place(&app), Some(start), "not moved");
    let esc = key_with(Key::Escape, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![esc]);
    let to = p + egui::vec2(40.0, 32.0);
    window(&mut app, &ctx, 1400.0, vec![press(to, false)]);
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(place(&app), Some(start), "not put back, or not still typed");
}

/// ENH-12: Create signature and Create initials are in the command search; run from
/// there they open the Create window with Fill and sign on. Not among the top bar's
/// tools.
#[test]
fn create_signature_is_in_the_command_search() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let enter = key_with(Key::Enter, egui::Modifiers::NONE);
    for (query, role) in [
        ("create signature", limarepdf_core::SignRole::Signature),
        ("create initials", limarepdf_core::SignRole::Initials),
    ] {
        app.act(&ctx, Act::Palette);
        settled_at(&mut app, &ctx, 1400.0);
        let typed = egui::Event::Text(query.into());
        window(&mut app, &ctx, 1400.0, vec![typed]);
        settled_at(&mut app, &ctx, 1400.0);
        window(&mut app, &ctx, 1400.0, vec![enter.clone()]);
        settled_at(&mut app, &ctx, 1400.0);
        assert!(app.palette.is_none(), "{query}: not run");
        let ed = &mut app.tabs[0].ed;
        assert_eq!(ed.tool, Tool::Sign, "{query}");
        let open = ed.sign.create.take().map(|(c, _)| c.role);
        assert_eq!(open, Some(role), "{query}: no Create window");
    }
    // And in Forms and sign, Fill and sign's menu has them under Signature and Initials.
    app.act(&ctx, Act::Tool(Tool::Read));
    click_named(&mut app, &ctx, "Forms and sign");
    click_named(&mut app, &ctx, "Fill and sign choices");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "Signature").is_some(), "the menu didn't open");
    assert!(node(&tree, "Initials").is_some(), "no Initials");
}

/// ENH-38: each of the band's names, a tab that says it is the one shown, shows its
/// groups, with no names under them.
#[test]
fn the_band_shows_each_names_groups() {
    use egui::accesskit::Role;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    // One row under the tabs: the document's commands, the names, then Print and the
    // compact commands button at the right edge. Wide enough for every group whole.
    let tree = settled_at(&mut app, &ctx, WIDE);
    let at = |name: &str| node(&tree, name).expect(name).0;
    let (file, edit, print) = (at("File"), at("Edit"), at("Print"));
    let (caret, doc) = (at("Compact commands"), at("Untitled, unsaved"));
    for r in [edit, print, caret] {
        let level = (r.center().y - file.center().y).abs() < 4.0;
        assert!(level, "{r:?} beside {file:?}");
    }
    assert!(doc.bottom() <= file.top(), "the tabs aren't above");
    assert!(file.right() < edit.left() && edit.right() < print.left());
    assert!(print.right() <= caret.left() && caret.right() > WIDE - 50.0);
    let tab = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let (_, n) = (tree.nodes.iter())
            .find(|(_, n)| n.role() == Role::Tab && n.label() == Some(name))
            .expect("the band's name");
        n.clone()
    };
    for band in Band::ALL {
        // By its tab: the side panel is called Pages too.
        let tree = settled_at(&mut app, &ctx, WIDE);
        let b = tab(&tree, band.name()).bounds().expect("its place");
        let p = egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
        window(&mut app, &ctx, WIDE, click_at(p));
        assert_eq!(app.band, band);
        let tree = settled_at(&mut app, &ctx, WIDE);
        let shown = tab(&tree, band.name()).is_selected();
        assert_eq!(shown, Some(true), "{}", band.name());
        let label = format!("{} commands", band.name());
        let named = (tree.nodes.iter()).any(|(_, n)| n.label() == Some(label.as_str()));
        assert!(named, "{label}");
        // The names and one row of groups above the panels, as short as the Font
        // group's two rows allow.
        let (below, _) = node(&tree, "Collapse the inspector").expect("the inspector");
        let tall = below.top() - b.y0 as f32;
        assert!(tall < 125.0, "{label}: {tall}");
        for g in band.groups() {
            let first = g.first_name();
            assert!(node(&tree, &first).is_some(), "{}: no {first}", band.name());
        }
    }
}

/// Compact commands, from the button at the right of the band's names: the groups on one
/// row, their buttons icons named for screen readers and on hover; a short window makes
/// them compact by itself, its button greyed meanwhile.
#[test]
fn compact_commands_put_the_band_on_one_row() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    // From the band's names to the inspector below the commands.
    let depth = |tree: &egui::accesskit::TreeUpdate| {
        let top = node(tree, "Edit").expect("Edit").0.top();
        let (below, _) = node(tree, "Collapse the inspector").expect("the inspector");
        below.top() - top
    };
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let (full, find) = (depth(&tree), node(&tree, "Find").expect("Find").0);
    click_named(&mut app, &ctx, "Compact commands");
    assert!(app.settings.compact_commands);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let compact = depth(&tree);
    assert!(compact < full - 20.0, "{compact} beside {full}");
    let small = node(&tree, "Find").expect("Find named").0;
    let narrower = small.width() < find.width() - 20.0;
    assert!(narrower, "{small:?} beside {find:?}");
    click_named(&mut app, &ctx, "Compact commands");
    assert!(!app.settings.compact_commands);

    // A short window: compact, the button greyed.
    let short = |app: &mut App| {
        let raw = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 560.0),
            )),
            ..Default::default()
        };
        let mut f = eframe::Frame::_new_kittest();
        let mut tree = None;
        for _ in 0..5 {
            let mut out = ctx.run_ui(raw(), |ui| eframe::App::ui(app, ui, &mut f));
            out.textures_delta.clear();
            tree = out.platform_output.accesskit_update;
        }
        tree.expect("the window")
    };
    let tree = short(&mut app);
    assert!(depth(&tree) < full - 20.0, "full in a short window");
    let (_, button) = (tree.nodes.iter())
        .find(|(_, n)| n.label() == Some("Compact commands"))
        .expect("the button");
    assert!(button.is_disabled(), "the button isn't greyed");
    assert!(!app.settings.compact_commands, "the choice changed");
}

/// ENH-41: planned features show greyed in their groups, named as planned; a click on
/// one does nothing and they are no Tab stops. Show planned features hides them, kept
/// in the settings, and the built commands stay where they were.
#[test]
fn planned_features_show_greyed_and_do_nothing() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.band = Band::Review;
    // Wide enough that the Review group isn't folded (it needs about 1420 since #243).
    let tree = settled_at(&mut app, &ctx, 1500.0);
    let name = "Export comments — Planned";
    let (at, _) = node(&tree, name).expect("Export comments");
    let link = (tree.nodes.iter()).find(|(_, n)| n.label() == Some(name));
    assert!(link.is_some_and(|(_, n)| n.is_disabled()), "not greyed");
    let before = "Stamp";
    let (marks, _) = node(&tree, before).expect(before);
    let undo = app.tabs[0].can_undo();
    window(&mut app, &ctx, 1500.0, click_at(at.center()));
    settled_at(&mut app, &ctx, 1500.0);
    let t = &app.tabs[0];
    assert!(matches!(app.dialog, Dialog::None), "a dialog opened");
    assert!(!egui::Popup::is_any_open(&ctx), "a menu opened");
    let now = (t.ed.tool, t.can_undo(), t.side);
    assert_eq!(now, (Tool::Read, undo, Side::Pages));
    let stops = tab_walk(&mut app, &ctx, 1500.0, 40);
    assert!(!stops.iter().any(|n| n.ends_with("Planned")), "{stops:?}");
    let planned = |n: &Option<String>| n.as_deref().is_some_and(|n| n.ends_with("Planned"));

    click_named(&mut app, &ctx, "Show planned features");
    assert!(!app.settings.show_planned);
    for band in Band::ALL {
        app.band = band;
        let tree = settled_at(&mut app, &ctx, 1500.0);
        let shown = (tree.nodes.iter()).find(|(_, n)| planned(&n.label().map(str::to_string)));
        assert!(shown.is_none(), "{}: {shown:?}", band.name());
    }
    app.band = Band::Review;
    let tree = settled_at(&mut app, &ctx, 1500.0);
    // Those before the planned ones stay where they were.
    let now = node(&tree, before).map(|(r, _)| r);
    assert_eq!(now, Some(marks), "{before} moved");
    app.act(&ctx, Act::TogglePlanned);
    let tree = settled_at(&mut app, &ctx, 1500.0);
    assert!(node(&tree, name).is_some(), "not back");
}

/// ENH-38: Paste, Cut and Copy in the band act on the text being typed on the page,
/// which stays open and gets the keyboard back; then the system pastes at its caret, or
/// cuts or copies what is selected in it.
#[test]
fn paste_cut_and_copy_in_the_band_act_on_the_typing() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    // A frame of the window, and what it asked of the system.
    let asked = |app: &mut App, events: Vec<egui::Event>| {
        ty.time.set(ty.time.get() + 0.05);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, TEST_HEIGHT),
            )),
            time: Some(ty.time.get()),
            events,
            ..Default::default()
        };
        let mut f = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut f));
        out.textures_delta.clear();
        let root = out.viewport_output.remove(&egui::ViewportId::ROOT);
        root.map(|v| v.commands).unwrap_or_default()
    };
    for case in ["new text", "line on the page"] {
        for (button, want) in [
            ("Paste", egui::ViewportCommand::RequestPaste),
            ("Cut", egui::ViewportCommand::RequestCut),
            ("Copy", egui::ViewportCommand::RequestCopy),
        ] {
            let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
            let note = typing_doc(&mut app, &ctx);
            start_typing(&mut app, &ty, case, note);
            if case == "new text" {
                ty.text(&mut app, "Seal");
            }
            let typing = app.tabs[0].ed.typing_id().expect("typing");
            let tree = ty.pause(&mut app);
            let (at, _) = node(&tree, button).expect("the button");
            let p = at.center();
            let mut said = asked(&mut app, vec![egui::Event::PointerMoved(p), press(p, true)]);
            said.extend(asked(&mut app, vec![press(p, false)]));
            for _ in 0..20 {
                said.extend(asked(&mut app, vec![]));
            }
            let n = said.iter().filter(|c| **c == want).count();
            assert_eq!(n, 1, "{case}, {button}: {said:?}");
            assert_eq!(app.tabs[0].ed.typing_id(), Some(typing), "{case}: ended");
            let back = ctx.memory(|m| m.has_focus(typing));
            assert!(back, "{case}, {button}: the keyboard isn't back");
        }
    }
}

/// The strip at the left edge shows each of the side panel's views, saying which is
/// shown; the one shown again folds the panel away, and the strip stays to bring it
/// back.
#[test]
fn the_strip_shows_each_view_and_folds_the_panel() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    // Pressed, as screen readers say it.
    let selected = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let (_, n) = (tree.nodes.iter())
            .find(|(_, n)| n.label() == Some(name) && n.role() == egui::accesskit::Role::Button)
            .expect("the view's button");
        n.toggled() == Some(egui::accesskit::Toggled::True)
    };
    for (side, _, name) in SIDE_VIEWS.into_iter().skip(1) {
        click_named(&mut app, &ctx, name);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        assert!(app.side.shown() && app.tabs[0].side == side, "{name}");
        assert!(selected(&tree, name), "{name} doesn't say it's shown");
    }
    click_named(&mut app, &ctx, "Digital signatures");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(!app.side.shown(), "the panel stayed");
    assert!(!selected(&tree, "Digital signatures"));
    click_named(&mut app, &ctx, "Bookmarks");
    assert!(app.side.shown() && app.tabs[0].side == Side::Bookmarks);
}

/// ENH-38: Find opens Search results with the keyboard in its field; Edit text with no
/// line selected chooses the text tool; Facing pages again goes back to continuous.
#[test]
fn find_edit_text_and_facing_pages_from_the_band() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    click_named(&mut app, &ctx, "Find");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(app.tabs[0].side, Side::Search);
    assert_eq!(focused_name(&ctx, &tree).as_deref(), Some("Search for"));

    click_named(&mut app, &ctx, "Edit text");
    assert_eq!(app.tabs[0].ed.tool, Tool::Text);

    app.band = Band::View;
    click_named(&mut app, &ctx, "Facing pages");
    assert_eq!(app.tabs[0].layout, Layout::Facing);
    click_named(&mut app, &ctx, "Facing pages");
    assert_eq!(app.tabs[0].layout, Layout::Continuous);
}

/// ENH-38: groups without room fold from the right into a button with the group's
/// name, which opens them; groups of planned features alone are left out first; a group
/// of one command folds to that command's icon, and Edit's Paragraph, icons alone and
/// Line spacing ▾, to one icon, first (NEW-15, #241); Edit's Arrange, menus alone (Align
/// objects, Order and Rotate, #237 and #238), to its first one's icon. Text flow's
/// Paragraph is Edit as paragraph to screen readers, the group's name being Paragraph.
#[test]
fn groups_without_room_fold_into_their_names() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let tree = settled_at(&mut app, &ctx, WIDE);
    assert!(node(&tree, "Find").is_some());
    assert!(node(&tree, "Align objects").is_some());
    for name in ["Centre", "Increase indent", "Line spacing"] {
        assert!(node(&tree, name).is_some(), "no {name} at {WIDE}");
    }
    assert!(node(&tree, "Paragraph").is_none(), "folded at {WIDE}");
    let flow = node(&tree, "Edit as paragraph");
    assert!(flow.is_some(), "no Text flow at {WIDE}");
    // At 1400 Paragraph folds first, Arrange still whole.
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "Centre").is_none(), "Centre shown at 1400");
    assert!(node(&tree, "Paragraph").is_some(), "not folded at 1400");
    for name in ["Align objects", "Order", "Rotate"] {
        assert!(node(&tree, name).is_some(), "no {name} at 1400");
    }
    let tree = settled_at(&mut app, &ctx, 1000.0);
    assert!(node(&tree, "Find").is_some(), "Editing folded at 1000");
    let (at, _) = node(&tree, "Paragraph").expect("Paragraph open at 1000");
    assert!(at.width() < 60.0, "Paragraph folded to its name: {at:?}");
    assert!(node(&tree, "Centre").is_none(), "Centre shown at 1000");
    let (at, _) = node(&tree, "Arrange").expect("Arrange open at 1000");
    assert!(at.width() < 60.0, "Arrange folded to its name: {at:?}");
    assert!(node(&tree, "Align objects").is_none(), "Arrange whole");
    // Folded, Text flow's Paragraph, its one command, shows as its icon.
    let tree = settled_at(&mut app, &ctx, 900.0);
    assert!(node(&tree, "Editing").is_some(), "not folded at 900");
    assert!(node(&tree, "Text flow").is_none(), "Text flow at 900");
    let (at, _) = node(&tree, "Edit as paragraph").expect("no Text flow at 900");
    assert!(at.width() < 40.0, "not its icon: {at:?}");
    // Planned features alone go first: View's Optional assistance (Your AI) before the
    // groups of built commands. Review's Proofing went first while Spelling was planned,
    // and Forms and sign's Authoring while Create fields was (#231); built, they fold as
    // the others do. View has room for it at `WIDE` since its Rulers and grid (#242).
    app.band = Band::View;
    let ai = "Your AI — Planned";
    let tree = settled_at(&mut app, &ctx, WIDE);
    assert!(node(&tree, ai).is_some(), "no {ai} at {WIDE}");
    let tree = settled_at(&mut app, &ctx, 700.0);
    assert!(node(&tree, ai).is_none(), "shown at 700");
    assert!(node(&tree, "Fit width").is_some(), "folded at 700");
    app.band = Band::Review;
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "Spelling").is_some(), "no Spelling at 1400");
    app.band = Band::Edit;
    let tree = settled_at(&mut app, &ctx, 700.0);
    let (at, _) = node(&tree, "Editing").expect("Editing folded");
    assert!(node(&tree, "Find").is_none(), "Find shown");
    window(&mut app, &ctx, 700.0, click_at(at.center()));
    let tree = settled_at(&mut app, &ctx, 700.0);
    assert!(egui::Popup::is_any_open(&ctx), "Editing didn't open");
    assert!(node(&tree, "Find").is_some(), "no Find in it");
    // Its Select opens beside it, the group staying open, and runs its choice (egui
    // keeps one popup open: a menu of its own closed both, ENH-45's stage 3).
    let (select, _) = node(&tree, "Select").expect("Select in Editing");
    window(&mut app, &ctx, 700.0, click_at(select.center()));
    let tree = settled_at(&mut app, &ctx, 700.0);
    let choice = actions::get(Act::Tool(Tool::Select)).label;
    let (at, _) = node(&tree, choice).expect("Select's menu");
    window(&mut app, &ctx, 700.0, click_at(at.center()));
    settled_at(&mut app, &ctx, 700.0);
    assert_eq!(app.tabs[0].ed.tool, Tool::Select, "Select's choice");
}

/// #390: a folded group closes once a command in it is picked, so it doesn't stay over
/// the tool the command opens; an on/off setting picked in it leaves it open, to switch
/// others.
#[test]
fn a_folded_group_closes_after_a_command_not_a_setting() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let width = 600.0;
    let open = |app: &mut App, name: &str| {
        let tree = settled_at(app, &ctx, width);
        let (at, _) = node(&tree, name).unwrap_or_else(|| panic!("{name} not folded"));
        window(app, &ctx, width, click_at(at.center()));
        settled_at(app, &ctx, width)
    };
    app.band = Band::Pages;
    let tree = open(&mut app, "Scanned pages");
    assert!(egui::Popup::is_any_open(&ctx), "Scanned pages didn't open");
    let (at, _) = node(&tree, "Recognise text").expect("Recognise text in it");
    window(&mut app, &ctx, width, click_at(at.center()));
    let tree = settled_at(&mut app, &ctx, width);
    assert!(node(&tree, "Recognise").is_some(), "the tool not open");
    assert!(!egui::Popup::is_any_open(&ctx), "still open over the tool");
    assert!(
        node(&tree, "Optimise").is_none(),
        "still open over the tool"
    );

    app.band = Band::View;
    let tree = open(&mut app, "Appearance");
    let (at, _) = node(&tree, "Show").expect("Show in Appearance");
    window(&mut app, &ctx, width, click_at(at.center()));
    let tree = settled_at(&mut app, &ctx, width);
    let (at, _) = node(&tree, "Show recognised text").expect("Show's menu");
    window(&mut app, &ctx, width, click_at(at.center()));
    let tree = settled_at(&mut app, &ctx, width);
    assert!(app.tabs[0].ed.show_hidden, "not switched on");
    assert!(node(&tree, "Page colours").is_some(), "Appearance closed");
}

/// The screen bounds of the node named `name` in `tree`, and whether it has the keyboard.
/// The place of the control called `name`, and whether it has the keyboard. Of several,
/// the biggest: a page rather than its thumbnail, whatever their order in the tree.
fn node(tree: &egui::accesskit::TreeUpdate, name: &str) -> Option<(egui::Rect, bool)> {
    let (id, n) = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(name))
        .max_by(|(_, a), (_, b)| {
            let area =
                |n: &egui::accesskit::Node| n.bounds().map_or(0.0, |b| b.width() * b.height());
            area(a).total_cmp(&area(b))
        })?;
    let b = n.bounds()?;
    let r = egui::Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    );
    Some((r, tree.focus == *id))
}

#[test]
fn new_text_is_typed_on_the_page_and_added_in_one_step() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Tool(Tool::Text));
    app.tabs[0].ed.tsize = 14.0;
    let mut tree = window(&mut app, &ctx, 1400.0, vec![]);
    for _ in 0..4 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    // The page's place on screen, and a point on it in page points.
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    let at = |x: f32, y: f32| page.min + egui::vec2(x, y) * k;
    let click = |p: egui::Pos2| {
        let press = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        vec![egui::Event::PointerMoved(p), press(true), press(false)]
    };
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    window(&mut app, &ctx, 1400.0, click(at(100.0, 200.0)));
    for _ in 0..2 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    // The editor is on the page, named, with the keyboard, its first baseline on the
    // click: the text's top is Liberation Sans's ascent (0.905 em) above it.
    let (r, focused) = node(&tree, page_text::NAME).expect("the editor");
    assert!(focused, "the editor doesn't have the keyboard");
    let click_y = at(100.0, 200.0).y;
    assert!((r.min.x - at(100.0, 200.0).x).abs() < 1.5, "{r:?}");
    assert!(
        (r.min.y - (click_y - 0.905 * 14.0 * k)).abs() < 1.5,
        "{r:?}"
    );
    // Ctrl+B, then typing, Enter for a second line, and a character no font has: all in
    // bold. Nothing is in the document yet.
    let none = egui::Modifiers::NONE;
    let typed = vec![
        key(Key::B, egui::Modifiers::COMMAND),
        egui::Event::Text("Walrus".into()),
        key(Key::Enter, none),
        egui::Event::Text("Seal \u{2FFFE}".into()),
    ];
    window(&mut app, &ctx, 1400.0, typed);
    let t = &app.tabs[0];
    let adding = |app: &App| app.tabs[0].ed.adding.as_ref().map(|a| a.text.clone());
    let text = adding(&app).expect("the text being typed");
    assert_eq!(text.text(), "Walrus\nSeal ");
    assert!(text.styles().iter().all(|s| s.font.bold));
    assert!(t.unsaved() && t.ed.pending());
    let lines = |app: &App| -> Vec<(String, [f32; 4], Option<String>)> {
        let objs = app.tabs[0].pdf.page_objects(0).unwrap();
        objs.into_iter()
            .filter_map(|o| Some((o.text?, o.bbox, o.font_name)))
            .collect()
    };
    assert!(lines(&app).is_empty());
    tree = window(&mut app, &ctx, 1400.0, vec![]);
    let note = page_text::REFUSED;
    assert!(
        tree.nodes.iter().any(|(_, n)| n.value() == Some(note)),
        "no note about the refused character"
    );
    // Bold switched off in the inspector, with the caret after "Seal ", applies to what
    // is typed next there, and the text takes the keyboard back.
    let (b, _) = node(&tree, "Bold").expect("the inspector's Bold");
    window(&mut app, &ctx, 1400.0, click(b.center()));
    let text = adding(&app).expect("the text being typed");
    assert!(!text.shown((12, 12)).bold && text.shown((0, 12)).bold);
    for _ in 0..2 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    assert!(
        node(&tree, page_text::NAME).is_some_and(|(_, f)| f),
        "no keyboard back"
    );
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::Text("fish".into())],
    );
    let text = adding(&app).expect("the text being typed");
    let bold: String = text
        .styles()
        .iter()
        .map(|s| if s.font.bold { 'B' } else { '.' })
        .collect();
    assert_eq!(bold, "BBBBBBBBBBBB....");
    // Dragging the outline (just left of the text) moves the text being typed.
    let (r, _) = node(&tree, page_text::NAME).expect("the editor");
    let grip = egui::pos2(r.min.x - 4.5, r.center().y);
    let button = |pressed| egui::Event::PointerButton {
        pos: grip + egui::vec2(if pressed { 0.0 } else { 60.0 }, 0.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::PointerMoved(grip), button(true)],
    );
    for dx in [20.0, 40.0, 60.0] {
        let to = grip + egui::vec2(dx, 0.0);
        window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(to)]);
    }
    window(&mut app, &ctx, 1400.0, vec![button(false)]);
    let x = app.tabs[0].ed.adding.as_ref().map_or(0.0, |a| a.at.0);
    assert!((x - (100.0 + 60.0 / k)).abs() < 0.01, "moved to {x}");
    assert_eq!(app.tabs[0].ed.adding.as_ref().map(|a| a.at.1), Some(200.0));
    // A click elsewhere on the page adds both lines, as typed, the second 1.2 times the
    // size below and in two styles; the read tool comes back.
    window(&mut app, &ctx, 1400.0, click(at(300.0, 300.0)));
    for _ in 0..2 {
        window(&mut app, &ctx, 1400.0, vec![]);
    }
    let got = lines(&app);
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(
        (got[0].0.as_str(), got[1].0.as_str()),
        ("Walrus", "Seal fish")
    );
    for (_, b, font) in &got {
        assert!((b[0] - x).abs() < 1.0, "{b:?}");
        assert!(
            font.as_deref()
                .is_some_and(|f| f.contains("Helvetica-Bold")),
            "{font:?}"
        );
    }
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    let second = objs.iter().find(|o| o.text.as_deref() == Some("Seal fish"));
    let spans: Vec<(usize, usize, String)> = second
        .map(|o| o.spans.iter())
        .into_iter()
        .flatten()
        .map(|s| (s.chars.0, s.chars.1, s.font_name.clone()))
        .collect();
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert!(
        spans[1].0 == 5 && spans[1].2.ends_with("Helvetica"),
        "{spans:?}"
    );
    assert!(got[0].1[1] < 200.0 && got[0].1[3] > 200.0, "{:?}", got[0].1);
    assert!(((got[1].1[1] - got[0].1[1]) - 16.8).abs() < 0.5);
    let t = &app.tabs[0];
    assert!(t.ed.adding.is_none() && !t.ed.pending());
    assert_eq!(t.ed.tool, Tool::Read);
    // The next new text carries on in the style this one ended in.
    assert!(!t.ed.tfont.bold);
    // One step: Undo takes both lines back.
    app.act(&ctx, Act::Undo);
    assert!(lines(&app).is_empty());
}

/// The Unicode text design, section 7: an installed family is found by searching the
/// font list, Bold and Italic are off for faces it lacks, and text typed in it is
/// written in it, refusing what it lacks with a note naming it.
#[test]
fn installed_fonts_are_chosen_from_the_list_and_written_in() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let serif = crate::font_list::test_family("Source Serif 4");
    // The installed fonts read, as at start.
    limarepdf_core::typefaces();
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Tool(Tool::Text));
    click_named(&mut app, &ctx, "Font");
    settled_at(&mut app, &ctx, 1400.0);
    assert!(egui::Popup::is_any_open(&ctx), "the list isn't open");
    let enter = key_with(Key::Enter, egui::Modifiers::NONE);
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::Text("source serif".into())],
    );
    window(&mut app, &ctx, 1400.0, vec![enter]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(app.tabs[0].ed.tfont.family, serif);
    assert!(!egui::Popup::is_any_open(&ctx), "the list stays open");
    let font = tree.nodes.iter().find(|(_, n)| n.label() == Some("Font"));
    assert_eq!(font.and_then(|(_, n)| n.value()), Some("Source Serif 4"));
    // Source Serif 4 here is regular only.
    for name in ["Bold", "Italic"] {
        let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
        assert!(n.is_some_and(|(_, n)| n.is_disabled()), "{name} is on");
    }

    // Typed on the page: what it has is written in it, embedded.
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    let at = |x: f32, y: f32| page.min + egui::vec2(x, y) * k;
    let click = |p: egui::Pos2| {
        let press = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        vec![egui::Event::PointerMoved(p), press(true), press(false)]
    };
    window(&mut app, &ctx, 1400.0, click(at(100.0, 200.0)));
    settled_at(&mut app, &ctx, 1400.0);
    // A word with a letter it lacks (Ŧ) is typed too, and written whole in a font that
    // has it.
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::Text("Zażółć Ŧest".into())],
    );
    window(&mut app, &ctx, 1400.0, click(at(300.0, 300.0)));
    settled_at(&mut app, &ctx, 1400.0);
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    let typed = Some("Zażółć Ŧest");
    let line = objs.iter().find(|o| o.text.as_deref() == typed);
    let spans = &line.expect("the line").spans;
    let fonts: Vec<(&str, (usize, usize))> = (spans.iter())
        .map(|s| (s.font_name.as_str(), s.chars))
        .collect();
    assert_eq!(fonts.len(), 2, "{fonts:?}");
    assert!(fonts[0].0.ends_with("+SourceSerif4-Regular"), "{fonts:?}");
    assert!(!fonts[1].0.ends_with("+SourceSerif4-Regular") && fonts[1].1 == (7, 11));
}

#[test]
fn esc_keeps_new_text_and_empty_text_adds_nothing() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Tool(Tool::Text));
    let ed = &mut app.tabs[0].ed;
    // Nothing typed: Esc closes the editor, adding nothing; Esc again leaves the tool.
    let new = |ed: &crate::editor::Editor, at| {
        let look = ed.new_look();
        Some(page_text::PageText::new(ed.scope(), 0, at, look, ed.talign))
    };
    ed.adding = new(ed, (72.0, 72.0));
    ed.escape();
    assert!(ed.adding.is_none() && ed.actions.is_empty());
    assert_eq!(ed.tool, Tool::Text);
    // Spaces and blank lines are nothing too.
    ed.adding = new(ed, (72.0, 72.0));
    if let Some(a) = ed.adding.as_mut() {
        a.text.sync(" \n ", None);
    }
    assert!(!ed.pending());
    ed.escape();
    assert!(ed.actions.is_empty());
    // Typed text: Esc keeps it, in the look it was typed in.
    ed.tsize = 20.0;
    ed.tcolor = [1.0, 0.0, 0.0];
    ed.adding = new(ed, (72.0, 90.0));
    if let Some(a) = ed.adding.as_mut() {
        a.text.sync("Walrus", None);
    }
    ed.escape();
    assert!(matches!(
        ed.actions.as_slice(),
        [EdAction::AddText(0, (72.0, 90.0), t, _)] if t.text() == "Walrus"
    ));
    app.tabs[0].apply_actions(&ctx);
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    assert!(objs.iter().any(|o| o.text.as_deref() == Some("Walrus")
        && o.font_size == Some(20.0)
        && o.fill == Some([1.0, 0.0, 0.0])));
    // Choosing another tool while typing keeps the text, and that tool.
    let ed = &mut app.tabs[0].ed;
    ed.set_tool(Tool::Text);
    ed.adding = new(ed, (72.0, 400.0));
    if let Some(a) = ed.adding.as_mut() {
        a.text.sync("Seal", None);
    }
    ed.set_tool(Tool::Rect);
    app.tabs[0].apply_actions(&ctx);
    assert_eq!(app.tabs[0].ed.tool, Tool::Rect);
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    assert!(objs.iter().any(|o| o.text.as_deref() == Some("Seal")));
}

#[test]
fn a_click_on_page_text_with_the_text_tool_edits_its_line() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(
            0,
            (100.0, 200.0),
            "Walrus",
            FontChoice::default(),
            40.0,
            [0.0; 3],
        )
    }));
    app.act(&ctx, Act::Tool(Tool::Text));
    let mut tree = window(&mut app, &ctx, 1400.0, vec![]);
    for _ in 0..4 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    // In the middle of the word, a little above the baseline.
    let p = page.min + egui::vec2(100.0 + 3.0 * 40.0 * 0.5, 190.0) * k;
    let press = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::PointerMoved(p), press(true), press(false)],
    );
    let ed = &app.tabs[0].ed;
    assert!(ed.adding.is_none(), "new text started on page text");
    assert!(ed.typing_on_page(), "the line isn't being edited");
    // The band, the inspector and the status bar are about the line, not the next new
    // text the tool would add.
    for _ in 0..3 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    assert_eq!(app.tabs[0].ed.heading(), "Selected text");
    let size = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Font size"));
    assert_eq!(size.and_then(|(_, n)| n.value()), Some("40"));
    let says = inspector_says(&tree);
    assert!(says.iter().any(|s| s == "One line"), "{says:?}");
    assert!(!says.iter().any(|s| s == "Next new text"), "{says:?}");
}

/// With the inspector collapsed, a click where it was ends a line being edited, as any
/// click away does: only a click in the inspector shown leaves it open.
#[test]
fn a_click_where_the_inspector_was_ends_a_line_edit() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(
            0,
            (100.0, 200.0),
            "Walrus",
            FontChoice::default(),
            40.0,
            [0.0; 3],
        )
    }));
    // A double-click on it with the read tool.
    let ty = Typist::new(&ctx);
    let (min, k) = ty.page(&mut app);
    let p = min + egui::vec2(160.0, 190.0) * k;
    ty.frame(&mut app, vec![egui::Event::PointerMoved(p), press(p, true)]);
    ty.frame(&mut app, vec![press(p, false)]);
    ty.frame(&mut app, vec![press(p, true)]);
    ty.frame(&mut app, vec![press(p, false)]);
    let tree = ty.pause(&mut app);
    assert!(
        app.tabs[0].ed.typing_on_page(),
        "the line isn't being edited"
    );
    // Below the inspector's facts (its Editing switch's One line), clear of them.
    let (_, fact) = (tree.nodes.iter())
        .find(|(_, n)| n.label() == Some("One line"))
        .expect("the inspector's facts");
    let b = fact.bounds().expect("where they are");
    let was = egui::pos2(b.x0 as f32 + 4.0, b.y1 as f32 + 200.0);
    // The page made smaller, the click is off it, on the grey around it.
    app.act(&ctx, Act::ToggleInspector);
    for _ in 0..3 {
        app.act(&ctx, Act::ZoomOut);
    }
    let tree = ty.pause(&mut app);
    assert!(
        app.tabs[0].ed.typing_on_page(),
        "collapsing it ended the line"
    );
    let (page, _) = node(&tree, "Page 1").expect("the page");
    assert!(!page.contains(was), "on the page");
    ty.click(&mut app, was);
    ty.pause(&mut app);
    assert!(
        !app.tabs[0].ed.typing_on_page(),
        "the line is still being edited"
    );
}

/// A line of page text is edited where it is, drawn as it will be written, over the
/// line hidden in the colour around it; Esc keeps the change, one Undo takes it back.
#[test]
fn a_line_is_edited_in_place_and_esc_keeps_it() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    // White Courier on a blue bar: each letter is 0.6 em, 24 points at 40.
    let courier = FontChoice::from_name("Courier");
    assert!(app.tabs[0].edit(&ctx, |p| {
        let blue = limarepdf_core::PathStyle {
            fill: Some([0.0, 0.0, 1.0]),
            stroke: None,
            line_width: 1.0,
        };
        p.add_shape(
            0,
            limarepdf_core::Shape::Rect,
            [80.0, 150.0, 400.0, 230.0],
            &blue,
        )?;
        p.add_text(0, (100.0, 200.0), "Walrus", courier, 40.0, [1.0; 3])
    }));
    app.act(&ctx, Act::Tool(Tool::Text));
    let mut tree = window(&mut app, &ctx, 1400.0, vec![]);
    for _ in 0..4 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    let at = |x: f32, y: f32| page.min + egui::vec2(x, y) * k;
    let press = |p: egui::Pos2, pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    // A click just past the third letter puts the caret after it.
    let p = at(100.0 + 3.0 * 24.0 + 4.0, 190.0);
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![
            egui::Event::PointerMoved(p),
            press(p, true),
            press(p, false),
        ],
    );
    for _ in 0..2 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    let name = "Editing text: Walrus";
    let (r, focused) = node(&tree, name).expect("the line editor");
    assert!(focused, "the line editor doesn't have the keyboard");
    // On the line's baseline, from its left end.
    assert!((r.min.x - at(100.0, 200.0).x).abs() < 1.5, "{r:?}");
    assert!(
        r.min.y < at(100.0, 200.0).y && r.max.y > at(100.0, 200.0).y,
        "{r:?}"
    );
    let id = app.tabs[0].ed.scope().with(("line-edit", 0usize));
    let caret = egui::TextEdit::load_state(&ctx, id)
        .and_then(|s| s.cursor.char_range())
        .map(|c| c.primary.index.0);
    assert_eq!(caret, Some(3));
    // The line under the editor is hidden in the bar's blue.
    for _ in 0..500 {
        if app.tabs[0].ed.cover.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        window(&mut app, &ctx, 1400.0, vec![]);
    }
    let c = app.tabs[0]
        .ed
        .cover
        .expect("no colour to hide the line with");
    assert!(c.r() < 8 && c.g() < 8 && c.b() > 247, "{c:?}");
    // Typing, a character no font has, and Ctrl+B for the word at the caret, here the
    // whole line.
    let typed = vec![
        egui::Event::Text("X\u{2FFFE}".into()),
        key(Key::B, egui::Modifiers::COMMAND),
    ];
    window(&mut app, &ctx, 1400.0, typed);
    tree = window(&mut app, &ctx, 1400.0, vec![]);
    let value = |tree: &egui::accesskit::TreeUpdate| {
        let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
        n.and_then(|(_, n)| n.value().map(str::to_string))
    };
    assert_eq!(value(&tree).as_deref(), Some("WalXrus"));
    let note = page_text::REFUSED;
    assert!(
        tree.nodes.iter().any(|(_, n)| n.value() == Some(note)),
        "no note about the refused character"
    );
    let line = |app: &App| {
        let objs = app.tabs[0].pdf.page_objects(0).unwrap();
        objs.into_iter()
            .find_map(|o| Some((o.text?, o.font_name?, o.baseline?)))
    };
    assert_eq!(line(&app).map(|l| l.0).as_deref(), Some("Walrus"));
    // Esc keeps it, in Courier Bold now, on the same baseline.
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![key(Key::Escape, egui::Modifiers::NONE)],
    );
    for _ in 0..2 {
        window(&mut app, &ctx, 1400.0, vec![]);
    }
    let (text, font, (x, y)) = line(&app).expect("the line");
    assert_eq!((text.as_str(), font.as_str()), ("WalXrus", "Courier-Bold"));
    assert!(
        (x - 100.0).abs() < 0.01 && (y - 200.0).abs() < 0.01,
        "{x}, {y}"
    );
    let ed = &app.tabs[0].ed;
    assert!(!ed.typing_on_page() && !ed.pending());
    app.act(&ctx, Act::Undo);
    let (text, font, _) = line(&app).expect("the line");
    assert_eq!((text.as_str(), font.as_str()), ("Walrus", "Courier"));
}

/// The inspector's font list and Bold change a line being edited on the page, which
/// stays open and takes the keyboard back; the inspector's own text box doesn't
/// appear above the list (reported 2026-10-23). Both are kept with the typing.
#[test]
fn the_inspector_changes_a_line_being_edited_without_ending_it() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let courier = FontChoice::from_name("Courier");
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(0, (100.0, 200.0), "Walrus", courier, 40.0, [0.0; 3])
    }));
    // Frames a twentieth of a second apart, as double-clicks and lists need.
    let time = std::cell::Cell::new(10.0);
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        time.set(time.get() + 0.05);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, TEST_HEIGHT),
            )),
            time: Some(time.get()),
            events,
            ..Default::default()
        };
        let mut f = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut f));
        out.textures_delta.clear();
        out.platform_output.accesskit_update.expect("the window")
    };
    let mut tree = frame(&mut app, vec![]);
    for _ in 0..4 {
        tree = frame(&mut app, vec![]);
    }
    let name = "Editing text: Walrus";
    let editing = |tree: &egui::accesskit::TreeUpdate| node(tree, name).map(|(_, f)| f);
    let text_box = |tree: &egui::accesskit::TreeUpdate| {
        tree.nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Text") && n.value().is_some())
    };
    // A click as the system sends it: a move, a press and a release, a frame each. While
    // the line is edited, each frame keeps it open, without the inspector's text box.
    let tap = |app: &mut App, p: egui::Pos2, editing_line: bool| {
        for e in [
            egui::Event::PointerMoved(p),
            press(p, true),
            press(p, false),
        ] {
            let t = frame(app, vec![e]);
            if editing_line {
                assert!(editing(&t).is_some(), "the line stopped being edited");
                assert!(!text_box(&t), "the inspector's text box appeared");
            }
        }
    };
    // A double-click on the line with the read tool edits it; type over the word.
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    let p = page.min + egui::vec2(160.0, 190.0) * k;
    frame(&mut app, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..2 {
        frame(&mut app, vec![press(p, true)]);
        frame(&mut app, vec![press(p, false)]);
    }
    for _ in 0..3 {
        tree = frame(&mut app, vec![]);
    }
    assert_eq!(
        editing(&tree),
        Some(true),
        "the line editor doesn't have the keyboard"
    );
    frame(&mut app, vec![egui::Event::Text("Seal".into())]);
    tree = frame(&mut app, vec![]);
    // Bold, then Times from the font list.
    let (bold, _) = node(&tree, "Bold").expect("the inspector's Bold");
    tap(&mut app, bold.center(), true);
    for _ in 0..3 {
        tree = frame(&mut app, vec![]);
    }
    assert_eq!(editing(&tree), Some(true), "the keyboard didn't come back");
    let (font, _) = node(&tree, "Font").expect("the inspector's font list");
    tap(&mut app, font.center(), true);
    tree = frame(&mut app, vec![]);
    assert!(egui::Popup::is_any_open(&ctx), "the font list isn't open");
    assert!(editing(&tree).is_some() && !text_box(&tree));
    let (times, _) = node(&tree, "Times").expect("Times in the font list");
    tap(&mut app, times.center(), true);
    for _ in 0..3 {
        tree = frame(&mut app, vec![]);
        assert!(!text_box(&tree), "the inspector's text box appeared");
    }
    assert_eq!(editing(&tree), Some(true), "the keyboard didn't come back");
    // Typing goes on, in the style set at the caret; Esc keeps the text and the
    // styles together.
    frame(&mut app, vec![egui::Event::Text("s".into())]);
    let esc = egui::Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut app, vec![esc]);
    for _ in 0..2 {
        frame(&mut app, vec![]);
    }
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    let line = objs
        .into_iter()
        .find(|o| o.text.is_some())
        .expect("the line");
    assert_eq!(line.text.as_deref(), Some("Seals"));
    let parts: Vec<(usize, usize, &str)> = line
        .spans
        .iter()
        .map(|s| (s.chars.0, s.chars.1, s.font_name.as_str()))
        .collect();
    assert_eq!(parts, [(0, 4, "Courier"), (4, 5, "Times-Bold")]);
}

/// Ctrl+B on a word selected in the line editor makes that word bold, not the line; a
/// line in parts edited again keeps its parts as they were.
#[test]
fn a_word_selected_in_a_line_is_styled_alone() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let sans = FontChoice::default();
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(0, (100.0, 200.0), "Walrus ate fish", sans, 40.0, [0.0; 3])
    }));
    let time = std::cell::Cell::new(10.0);
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        time.set(time.get() + 0.05);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, TEST_HEIGHT),
            )),
            time: Some(time.get()),
            events,
            ..Default::default()
        };
        let mut f = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut f));
        out.textures_delta.clear();
        out.platform_output.accesskit_update.expect("the window")
    };
    let key = |key: Key, modifiers: egui::Modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let mut tree = frame(&mut app, vec![]);
    for _ in 0..4 {
        tree = frame(&mut app, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    // Double-click a word (page points) to edit its line with the word selected, wait
    // for the keyboard, then press `keys`, Esc, and read the line back.
    let edit_word = |app: &mut App, x: f32, events: Vec<egui::Event>| {
        for _ in 0..25 {
            frame(app, vec![]);
        }
        let p = page.min + egui::vec2(x, 190.0) * k;
        frame(app, vec![egui::Event::PointerMoved(p)]);
        for _ in 0..2 {
            frame(app, vec![press(p, true)]);
            frame(app, vec![press(p, false)]);
        }
        for _ in 0..3 {
            frame(app, vec![]);
        }
        for e in events {
            frame(app, vec![e]);
        }
        frame(app, vec![key(Key::Escape, egui::Modifiers::NONE)]);
        for _ in 0..2 {
            frame(app, vec![]);
        }
        let objs = app.tabs[0].pdf.page_objects(0).unwrap();
        let line = objs
            .into_iter()
            .find(|o| o.text.is_some())
            .expect("the line");
        let parts: Vec<(String, String)> = line
            .spans
            .iter()
            .map(|s| {
                let text: String = line
                    .text
                    .as_deref()
                    .unwrap_or("")
                    .chars()
                    .skip(s.chars.0)
                    .take(s.chars.1 - s.chars.0)
                    .collect();
                (text, s.font_name.clone())
            })
            .collect();
        parts
    };
    let owned = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    // "ate" is from about 236 to 291 points.
    let bold = key(Key::B, egui::Modifiers::COMMAND);
    let parts = edit_word(&mut app, 260.0, vec![bold]);
    assert_eq!(
        parts,
        owned(&[
            ("Walrus ", "Helvetica"),
            ("ate", "Helvetica-Bold"),
            (" fish", "Helvetica")
        ])
    );
    // "fish", from about 302 to 364, typed over: the bold word stays as it was.
    let typed = egui::Event::Text("seals".into());
    let parts = edit_word(&mut app, 330.0, vec![typed]);
    assert_eq!(
        parts,
        owned(&[
            ("Walrus ", "Helvetica"),
            ("ate", "Helvetica-Bold"),
            (" seals", "Helvetica")
        ])
    );
}

/// Draw the window 1400 by [`TEST_HEIGHT`] with `events`, at `time` moved on a twentieth
/// of a second (as double-clicks need), and return its AccessKit tree. Frames drawn
/// without a time (`click`'s) move egui's clock on by themselves, so `time` first catches
/// up with it: egui's pointer history panics on a time earlier than the last (PB-80).
fn timed_frame(
    app: &mut App,
    ctx: &egui::Context,
    time: &std::cell::Cell<f64>,
    events: Vec<egui::Event>,
) -> egui::accesskit::TreeUpdate {
    timed_frame_at(app, ctx, time, 1400.0, events)
}

/// [`timed_frame`], the window `width` points wide.
fn timed_frame_at(
    app: &mut App,
    ctx: &egui::Context,
    time: &std::cell::Cell<f64>,
    width: f32,
    events: Vec<egui::Event>,
) -> egui::accesskit::TreeUpdate {
    time.set(time.get().max(ctx.input(|i| i.time)) + 0.05);
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, TEST_HEIGHT),
        )),
        time: Some(time.get()),
        events,
        ..Default::default()
    };
    let mut f = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut f));
    out.textures_delta.clear();
    out.platform_output.accesskit_update.expect("the window")
}

/// A tab with "Walrus ate fish" at (100, 200) in parts: "ate" bold, 30 points and red,
/// the rest 40 points and black.
fn app_with_parts(ctx: &egui::Context) -> App {
    use limarepdf_core::{PartFont, TextPart};
    let mut app = app_with(ctx, 1);
    let sans = FontChoice::default();
    let bold = FontChoice { bold: true, ..sans };
    let part = |text: &str, font, size, color| TextPart {
        text: text.into(),
        font: PartFont::Choice(font),
        size,
        color,
        rise: 0.0,
        from: None,
        origins: Vec::new(),
    };
    let parts = [
        part("Walrus ", sans, 40.0, [0.0; 3]),
        part("ate", bold, 30.0, [1.0, 0.0, 0.0]),
        part(" fish", sans, 40.0, [0.0; 3]),
    ];
    assert!(app.tabs[0].edit(ctx, |p| p.add_text_parts(0, (100.0, 200.0), &parts)));
    app
}

/// Page 1's line: its text, and each part's characters, font and size.
fn parts_of_line(app: &App) -> (String, Vec<(usize, usize, String, f32)>) {
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    let line = objs
        .into_iter()
        .find(|o| o.text.is_some())
        .expect("the line");
    let spans = line
        .spans
        .iter()
        .map(|s| (s.chars.0, s.chars.1, s.font_name.clone(), s.font_size))
        .collect();
    (line.text.unwrap_or_default(), spans)
}

/// The line styles design, section 4: where the selection mixes fonts, sizes and
/// colours, the inspector shows those blank; Ctrl+Z and Ctrl+Y in the line take back and
/// redo style changes and typing, never the document; keeping the edit is one step.
#[test]
fn a_line_being_edited_shows_mixed_styles_blank_and_undoes_inside() {
    use egui::accesskit::{Toggled, TreeUpdate};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with_parts(&ctx);
    let time = std::cell::Cell::new(10.0);
    let frame = |app: &mut App, events| timed_frame(app, &ctx, &time, events);
    let key = |key: Key, modifiers: egui::Modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let value = |tree: &TreeUpdate, label: &str| -> String {
        let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(label));
        n.and_then(|(_, n)| n.value())
            .unwrap_or_default()
            .to_string()
    };
    let named =
        |tree: &TreeUpdate, label: &str| tree.nodes.iter().any(|(_, n)| n.label() == Some(label));
    // The inspector's Bold, the one with a state: the floating bar's is a command.
    let bold = |tree: &TreeUpdate| {
        let n = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Bold") && n.toggled().is_some());
        n.expect("the inspector's Bold").1.toggled() == Some(Toggled::True)
    };
    let mut tree = frame(&mut app, vec![]);
    for _ in 0..4 {
        tree = frame(&mut app, vec![]);
    }
    // A double-click on "Walrus" edits the line with the word selected: its values.
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let p = page.min + egui::vec2(150.0, 190.0) * (page.width() / 612.0);
    frame(&mut app, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..2 {
        frame(&mut app, vec![press(p, true)]);
        frame(&mut app, vec![press(p, false)]);
    }
    for _ in 0..3 {
        tree = frame(&mut app, vec![]);
    }
    let name = "Editing text: Walrus ate fish";
    assert_eq!(node(&tree, name).map(|(_, f)| f), Some(true));
    assert_eq!(value(&tree, "Font"), "Helvetica");
    assert_eq!(value(&tree, "Font size"), "40");
    assert!(named(&tree, "Text colour") && !bold(&tree));
    // All of it: what it mixes shows blank, and Bold off.
    let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
    frame(&mut app, vec![key(Key::A, ctrl)]);
    tree = frame(&mut app, vec![]);
    assert_eq!(value(&tree, "Font"), "");
    assert_eq!(value(&tree, "Font size"), "");
    assert!(named(&tree, "Text colour (mixed)") && !named(&tree, "Text colour"));
    assert!(!bold(&tree));
    // Ctrl+B makes it all bold; Ctrl+Z and Ctrl+Y take that back and forth.
    for (k, on) in [
        (Key::B, true),
        (Key::Z, false),
        (Key::Y, true),
        (Key::Z, false),
    ] {
        frame(&mut app, vec![key(k, ctrl)]);
        assert_eq!(bold(&frame(&mut app, vec![])), on, "after {k:?}");
    }
    // Typing at the end, then Ctrl+Z: the typing goes, and there is nothing more to
    // undo in the line; the document's Undo isn't reached. Ctrl+Shift+Z redoes it.
    let shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    let steps = [
        (
            vec![key(Key::End, none), egui::Event::Text(" too".into())],
            "fish too",
        ),
        (vec![key(Key::Z, ctrl)], "fish"),
        (vec![key(Key::Z, ctrl)], "fish"),
        (vec![key(Key::Z, shift)], "fish too"),
    ];
    for (events, end) in steps {
        frame(&mut app, events);
        let now = value(&frame(&mut app, vec![]), name);
        assert_eq!(now, format!("Walrus ate {end}"));
    }
    // Esc keeps it, its parts as they were; one Undo takes it all back.
    frame(&mut app, vec![key(Key::Escape, none)]);
    for _ in 0..2 {
        frame(&mut app, vec![]);
    }
    let (text, spans) = parts_of_line(&app);
    assert_eq!(text, "Walrus ate fish too");
    assert_eq!(spans.len(), 3, "{spans:?}");
    assert_eq!(spans[1], (7, 10, "Helvetica-Bold".into(), 30.0));
    app.act(&ctx, Act::Undo);
    assert_eq!(parts_of_line(&app).0, "Walrus ate fish");
}

/// With the arrow, Edit text and a double-click edit the selected line on the page, as
/// the read tool does: the inspector has no text box of its own. Ctrl+Z and Ctrl+Y
/// there take back and redo its typing, not the document; Esc keeps the line selected.
#[test]
fn edit_text_with_the_arrow_edits_the_line_on_the_page() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with_parts(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    let t = &mut app.tabs[0];
    let objs = t.ed.objects(&t.pdf, 0).to_vec();
    let line = objs
        .iter()
        .position(|o| o.text.is_some())
        .expect("the line");
    t.ed.select_object(0, line);
    app.act(&ctx, Act::EditObjectText);
    let time = std::cell::Cell::new(10.0);
    let frame = |app: &mut App, events| timed_frame(app, &ctx, &time, events);
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let name = "Editing text: Walrus ate fish";
    let typed = |tree: &egui::accesskit::TreeUpdate| {
        let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
        n.and_then(|(_, n)| n.value())
            .unwrap_or_default()
            .to_string()
    };
    let text_box = |tree: &egui::accesskit::TreeUpdate| {
        tree.nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Text") && n.value().is_some())
    };
    let mut tree = frame(&mut app, vec![]);
    for _ in 0..4 {
        tree = frame(&mut app, vec![]);
    }
    assert_eq!(
        node(&tree, name).map(|(_, f)| f),
        Some(true),
        "not on the page"
    );
    assert!(!text_box(&tree), "the inspector has a text box");
    let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
    let steps = [
        (
            vec![key(Key::End, none), egui::Event::Text(" too".into())],
            "fish too",
        ),
        (vec![key(Key::Z, ctrl)], "fish"),
        (vec![key(Key::Y, ctrl)], "fish too"),
        (vec![key(Key::Z, ctrl)], "fish"),
        (vec![key(Key::Z, ctrl | egui::Modifiers::SHIFT)], "fish too"),
    ];
    for (events, end) in steps {
        frame(&mut app, events);
        let tree = frame(&mut app, vec![]);
        assert_eq!(typed(&tree), format!("Walrus ate {end}"));
        // The line is still in the document, as it was.
        assert_eq!(parts_of_line(&app).0, "Walrus ate fish");
    }
    // Esc keeps it; with the arrow, the line stays selected.
    frame(&mut app, vec![key(Key::Escape, none)]);
    for _ in 0..3 {
        tree = frame(&mut app, vec![]);
    }
    assert!(node(&tree, name).is_none(), "still editing");
    assert_eq!(app.tabs[0].ed.sel(), Some((0, line)));
    assert_eq!(parts_of_line(&app).0, "Walrus ate fish too");
    // A double-click on it edits it on the page again.
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let p = page.min + egui::vec2(150.0, 190.0) * (page.width() / 612.0);
    frame(&mut app, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..2 {
        frame(&mut app, vec![press(p, true)]);
        frame(&mut app, vec![press(p, false)]);
    }
    for _ in 0..3 {
        tree = frame(&mut app, vec![]);
    }
    let name = "Editing text: Walrus ate fish too";
    assert_eq!(
        node(&tree, name).map(|(_, f)| f),
        Some(true),
        "not on the page"
    );
    assert!(!text_box(&tree), "the inspector has a text box");
}

/// With the read tool, finishing a line edited on the page (Esc, Tab, the keyboard going
/// elsewhere) leaves nothing selected: the inspector goes back to the document, as a word
/// processor leaves no selection behind.
#[test]
fn a_line_edited_with_the_read_tool_is_not_left_selected() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with_parts(&ctx);
    app.act(&ctx, Act::Tool(Tool::Read));
    let time = std::cell::Cell::new(10.0);
    let frame = |app: &mut App, events| timed_frame(app, &ctx, &time, events);
    let none = egui::Modifiers::NONE;
    let mut tree = frame(&mut app, vec![]);
    for _ in 0..4 {
        tree = frame(&mut app, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let p = page.min + egui::vec2(150.0, 190.0) * (page.width() / 612.0);
    let name = "Editing text: Walrus ate fish";
    for finish in [Key::Escape, Key::Tab] {
        frame(&mut app, vec![egui::Event::PointerMoved(p)]);
        for _ in 0..2 {
            frame(&mut app, vec![press(p, true)]);
            frame(&mut app, vec![press(p, false)]);
        }
        for _ in 0..3 {
            tree = frame(&mut app, vec![]);
        }
        assert_eq!(node(&tree, name).map(|(_, f)| f), Some(true), "not editing");
        frame(&mut app, vec![key_with(finish, none)]);
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        assert_eq!(app.tabs[0].ed.sel(), None, "{finish:?} left it selected");
        assert_eq!(inspector::title(&app.tabs[0]), "Document", "{finish:?}");
    }
}

/// A turned line is edited in a plain box, which styles a word on its own as the line
/// editor does.
#[test]
fn a_word_in_a_turned_line_is_styled_alone() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with_parts(&ctx);
    assert!(app.tabs[0].edit(&ctx, |p| p.rotate_pages(&[0], 90)));
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    assert!(objs.iter().any(|o| o.text.is_some() && !o.upright));
    let time = std::cell::Cell::new(10.0);
    let frame = |app: &mut App, events| timed_frame(app, &ctx, &time, events);
    let mut tree = frame(&mut app, vec![]);
    for _ in 0..4 {
        tree = frame(&mut app, vec![]);
    }
    // Turned a quarter, the page is 792 points wide.
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 792.0;
    let words = app.tabs[0].pdf.page_words(0).unwrap();
    let fish = words.iter().find(|w| w.text == "fish").expect("fish").bbox;
    let at = egui::vec2((fish[0] + fish[2]) / 2.0, (fish[1] + fish[3]) / 2.0);
    let p = page.min + at * k;
    frame(&mut app, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..2 {
        frame(&mut app, vec![press(p, true)]);
        frame(&mut app, vec![press(p, false)]);
    }
    for _ in 0..3 {
        tree = frame(&mut app, vec![]);
    }
    let name = "Editing text: Walrus ate fish";
    assert_eq!(node(&tree, name).map(|(_, f)| f), Some(true));
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    frame(&mut app, vec![key(Key::I, egui::Modifiers::COMMAND)]);
    frame(&mut app, vec![key(Key::Escape, egui::Modifiers::NONE)]);
    for _ in 0..2 {
        frame(&mut app, vec![]);
    }
    let (text, spans) = parts_of_line(&app);
    assert_eq!(text, "Walrus ate fish");
    let fonts: Vec<&str> = spans.iter().map(|s| s.2.as_str()).collect();
    assert_eq!(
        fonts,
        [
            "Helvetica",
            "Helvetica-Bold",
            "Helvetica",
            "Helvetica-Oblique"
        ]
    );
    assert_eq!((spans[3].0, spans[3].1), (11, 15));
}

/// BUG-26: in a line turned on the page, a click with the Text tool puts the caret where
/// it falls along the line, and a double-click selects the word clicked, the line's
/// second "fish" too, whichever way the page is turned.
#[test]
fn a_click_in_a_turned_line_puts_the_caret_where_it_falls() {
    use limarepdf_core::{PartFont, TextPart};
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    // Clicks `n` times with `tool` at `at` (the point of a word's box, in page points,
    // from its middle by `along` of its length along the line), types `typed` and keeps
    // it; the line's text then.
    let edited = |turn: i64, tool, word: usize, along: f32, n: usize, typed: &str| {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        theme::install(&ctx);
        let mut app = app_with(&ctx, 1);
        let part = TextPart {
            text: "fish and fish".into(),
            font: PartFont::Choice(FontChoice::default()),
            size: 30.0,
            color: [0.0; 3],
            rise: 0.0,
            from: None,
            origins: Vec::new(),
        };
        assert!(app.tabs[0].edit(&ctx, |p| p.add_text_parts(0, (230.0, 480.0), &[part])));
        assert!(app.tabs[0].edit(&ctx, |p| p.rotate_pages(&[0], turn)));
        app.act(&ctx, Act::Tool(tool));
        let time = std::cell::Cell::new(10.0);
        let frame = |app: &mut App, events| timed_frame(app, &ctx, &time, events);
        let mut tree = frame(&mut app, vec![]);
        for _ in 0..4 {
            tree = frame(&mut app, vec![]);
        }
        let (page, _) = node(&tree, "Page 1").expect("the page");
        let width = if turn % 180 == 0 { 612.0 } else { 792.0 };
        let k = page.width() / width;
        // The page turns clockwise, the line with it; its words in its own order.
        let dir = match turn {
            90 => egui::vec2(0.0, 1.0),
            180 => egui::vec2(-1.0, 0.0),
            _ => egui::vec2(0.0, -1.0),
        };
        let mid = |b: [f32; 4]| egui::pos2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let mut words = app.tabs[0].pdf.page_words(0).unwrap();
        words.sort_by(|v, w| {
            let along = |b| mid(b).to_vec2().dot(dir);
            along(v.bbox).total_cmp(&along(w.bbox))
        });
        assert_eq!(words.len(), 3, "{words:?}");
        let b = words[word].bbox;
        let length = (b[2] - b[0]) * dir.x.abs() + (b[3] - b[1]) * dir.y.abs();
        let at = mid(b) + dir * along * length;
        let p = page.min + at.to_vec2() * k;
        // In the window `timed_frame` draws.
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, TEST_HEIGHT));
        assert!(window.contains(p), "{p:?} is out of view at {turn}°");
        frame(&mut app, vec![egui::Event::PointerMoved(p)]);
        for _ in 0..n {
            frame(&mut app, vec![press(p, true)]);
            frame(&mut app, vec![press(p, false)]);
        }
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        frame(&mut app, vec![egui::Event::Text(typed.into())]);
        frame(&mut app, vec![key(Key::Escape)]);
        for _ in 0..2 {
            frame(&mut app, vec![]);
        }
        parts_of_line(&app).0
    };
    let turns = [90, 180, 270];
    let got: Vec<(i64, String, String)> = turns
        .iter()
        .map(|&turn| {
            // Just inside the end of "and": the caret after its "d".
            let caret = edited(turn, Tool::Text, 1, 0.4, 1, "X");
            (turn, caret, edited(turn, Tool::Read, 2, 0.0, 2, "cod"))
        })
        .collect();
    let want = turns.map(|t| (t, "fish andX fish".into(), "fish and cod".into()));
    assert_eq!(got, want);
}

/// A tab with "Walrus ate fish" at (100, 200) in 30-point Helvetica: "ate" in `other`,
/// the rest in `color`.
fn app_in_colours(ctx: &egui::Context, color: [f32; 3], other: [f32; 3]) -> App {
    use limarepdf_core::{PartFont, TextPart};
    let mut app = app_with(ctx, 1);
    let part = |text: &str, color| TextPart {
        text: text.into(),
        font: PartFont::Choice(FontChoice::default()),
        size: 30.0,
        color,
        rise: 0.0,
        from: None,
        origins: Vec::new(),
    };
    let parts = [
        part("Walrus ", color),
        part("ate", other),
        part(" fish", color),
    ];
    assert!(app.tabs[0].edit(ctx, |p| p.add_text_parts(0, (100.0, 200.0), &parts)));
    app
}

/// Page 1's line as it would be saved now: the colour of each run of its characters,
/// with where the run ends.
fn line_colours(app: &App) -> Vec<(usize, Option<[f32; 3]>)> {
    let pdf = saved_pdf(&app.tabs[0]);
    let objs = pdf.page_objects(0).unwrap();
    let line = objs.iter().find(|o| o.text.is_some()).expect("the line");
    let mut out: Vec<(usize, Option<[f32; 3]>)> = Vec::new();
    for s in &line.spans {
        match out.last_mut() {
            Some(last) if last.1 == s.fill => last.0 = s.chars.1,
            _ => out.push((s.chars.1, s.fill)),
        }
    }
    out
}

/// Clicks in the open text colour picker's colour area at `at`, from its bottom left
/// corner (0, 0: black) to its top right (1, 1: the hue at its full).
fn click_in_colour_area(
    app: &mut App,
    ctx: &egui::Context,
    frame: &mut dyn FnMut(&mut App, Vec<egui::Event>) -> egui::accesskit::TreeUpdate,
    at: egui::Vec2,
) {
    let tree = frame(app, vec![]);
    // Above the text's colours offered are egui's colour area, 275 points square, and
    // its hue slider.
    let label = tree
        .nodes
        .iter()
        .find(|(_, n)| n.value() == Some("In the text"))
        .and_then(|(_, n)| n.bounds())
        .expect("the picker");
    let s = ctx.global_style().spacing.clone();
    let bottom = label.y0 as f32 - 4.0 - s.item_spacing.y;
    let area_bottom = bottom - s.interact_size.y - s.item_spacing.y;
    let corner = egui::pos2(label.x0 as f32, area_bottom);
    let p = corner + egui::vec2(at.x, -at.y) * 275.0;
    frame(app, vec![egui::Event::PointerMoved(p)]);
    frame(app, vec![press(p, true)]);
    frame(app, vec![press(p, false)]);
}

/// A26: in mixed-colour text, a colour picked makes it all that colour, the one the
/// picker starts from (the first) too, in one Undo step; opening and closing the
/// picker changes nothing.
#[test]
fn a_colour_picked_makes_mixed_text_one_colour() {
    let (black, red) = ([0.0; 3], [1.0, 0.0, 0.0]);
    let (one, two) = ("Colour 1 of 2 in the text", "Colour 2 of 2 in the text");
    // At the colour area's foot, black to the eye; at its top right, red's hue at its
    // full: each the colour the picker starts from.
    let (foot, corner) = (egui::vec2(0.5, 0.001), egui::vec2(1.0, 1.0));
    for (first, other, at_first) in [(black, red, foot), (red, black, corner)] {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        theme::install(&ctx);
        let mut app = app_in_colours(&ctx, first, other);
        app.act(&ctx, Act::Tool(Tool::Select));
        // Undo leaves nothing selected.
        let select_line = |app: &mut App| {
            let t = &mut app.tabs[0];
            let objs = t.ed.objects(&t.pdf, 0).to_vec();
            let line = objs
                .iter()
                .position(|o| o.text.is_some())
                .expect("the line");
            t.ed.select_object(0, line);
            app.open_inspector();
        };
        select_line(&mut app);
        let mixed = vec![(7, Some(first)), (10, Some(other)), (15, Some(first))];
        assert_eq!(line_colours(&app), mixed);
        let mut frame = |app: &mut App, events| window(app, &ctx, 1400.0, events);

        // Opened and closed, by its button or Esc, the picker changes nothing, and adds
        // no Undo step; Esc closes only the picker.
        let esc = || vec![key_with(Key::Escape, egui::Modifiers::NONE)];
        for by_esc in [false, true] {
            click_named(&mut app, &ctx, "Text colour (mixed)");
            let tree = settle(&mut app, &ctx);
            assert!(node(&tree, two).is_some(), "no picker");
            if by_esc {
                frame(&mut app, esc());
            } else {
                click_named(&mut app, &ctx, "Text colour (mixed)");
            }
            let tree = settle(&mut app, &ctx);
            assert!(node(&tree, one).is_none(), "still open");
            assert!(node(&tree, "Text colour (mixed)").is_some(), "not selected");
            assert_eq!(line_colours(&app), mixed, "{first:?} first");
        }

        // The first colour picked in the colour area: all of it that colour.
        click_named(&mut app, &ctx, "Text colour (mixed)");
        settle(&mut app, &ctx);
        click_in_colour_area(&mut app, &ctx, &mut frame, at_first);
        click_named(&mut app, &ctx, "Text colour");
        settle(&mut app, &ctx);
        assert_eq!(line_colours(&app), [(15, Some(first))], "{first:?} first");
        // One Undo step, back and forth.
        app.act(&ctx, Act::Undo);
        assert_eq!(line_colours(&app), mixed, "{first:?} first");
        app.act(&ctx, Act::Redo);
        assert_eq!(line_colours(&app), [(15, Some(first))], "{first:?} first");
        app.act(&ctx, Act::Undo);

        // A colour the text has, picked from those offered: all of it that colour.
        for (offered, color) in [(one, first), (two, other)] {
            select_line(&mut app);
            click_named(&mut app, &ctx, "Text colour (mixed)");
            settle(&mut app, &ctx);
            click_named(&mut app, &ctx, offered);
            let tree = settle(&mut app, &ctx);
            assert!(node(&tree, one).is_none(), "still open");
            assert_eq!(line_colours(&app), [(15, Some(color))], "{color:?}");
            app.act(&ctx, Act::Undo);
            assert_eq!(line_colours(&app), mixed, "{color:?}");
        }
        // The adding of the line is the only step left.
        app.act(&ctx, Act::Undo);
        let objs = saved_pdf(&app.tabs[0]).page_objects(0).unwrap();
        assert!(objs.iter().all(|o| o.text.is_none()), "{first:?} first");
    }
}

/// Edits page 1's line on the page, "ate fish" selected (a double-click on "ate", then
/// Shift+End), with `frame`; returns the window's tree then.
fn edit_ate_fish(
    app: &mut App,
    frame: &mut dyn FnMut(&mut App, Vec<egui::Event>) -> egui::accesskit::TreeUpdate,
) -> egui::accesskit::TreeUpdate {
    let mut tree = frame(app, vec![]);
    for _ in 0..4 {
        tree = frame(app, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let words = app.tabs[0].pdf.page_words(0).unwrap();
    let ate = words.iter().find(|w| w.text == "ate").expect("ate").bbox;
    let at = egui::vec2((ate[0] + ate[2]) / 2.0, (ate[1] + ate[3]) / 2.0);
    let p = page.min + at * (page.width() / 612.0);
    frame(app, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..2 {
        frame(app, vec![press(p, true)]);
        frame(app, vec![press(p, false)]);
    }
    for _ in 0..3 {
        frame(app, vec![]);
    }
    frame(app, vec![key_with(Key::End, egui::Modifiers::SHIFT)]);
    for _ in 0..2 {
        tree = frame(app, vec![]);
    }
    let name = "Editing text: Walrus ate fish";
    assert_eq!(node(&tree, name).map(|(_, f)| f), Some(true));
    tree
}

/// Clicks the control named `name` in `tree` with `frame`, then lets two frames pass.
fn click_with(
    app: &mut App,
    frame: &mut dyn FnMut(&mut App, Vec<egui::Event>) -> egui::accesskit::TreeUpdate,
    tree: &egui::accesskit::TreeUpdate,
    name: &str,
) -> egui::accesskit::TreeUpdate {
    let p = middle(tree, name);
    frame(app, vec![egui::Event::PointerMoved(p)]);
    frame(app, vec![press(p, true)]);
    frame(app, vec![press(p, false)]);
    frame(app, vec![]);
    frame(app, vec![])
}

/// BUG-38: the colour picked is written as the picker shows it: half way up the colour
/// area, with no colour in it, is the grey the page shows as 0.5 (it was written 0.21,
/// which the page shows darker).
#[test]
fn a_colour_picked_is_written_as_the_picker_shows_it() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_in_colours(&ctx, [0.0; 3], [1.0, 0.0, 0.0]);
    app.act(&ctx, Act::Tool(Tool::Select));
    let t = &mut app.tabs[0];
    let objs = t.ed.objects(&t.pdf, 0).to_vec();
    let line = objs
        .iter()
        .position(|o| o.text.is_some())
        .expect("the line");
    t.ed.select_object(0, line);
    app.open_inspector();
    let mut frame = |app: &mut App, events| window(app, &ctx, 1400.0, events);
    click_named(&mut app, &ctx, "Text colour (mixed)");
    settle(&mut app, &ctx);
    click_in_colour_area(&mut app, &ctx, &mut frame, egui::vec2(0.0, 0.5));
    click_named(&mut app, &ctx, "Text colour");
    settle(&mut app, &ctx);
    let colours = line_colours(&app);
    let [(15, Some(grey))] = colours[..] else {
        panic!("not one colour: {colours:?}");
    };
    assert!(grey.iter().all(|v| (v - 0.5).abs() < 0.01), "{grey:?}");
}

/// ENH-07 (V03): a selected line's inspector is headed Selected text (batch 39: as the
/// workspace has it, and as selected words are) and puts its look first, the
/// font list across the panel, with no text box (the words are edited on the page, as in
/// a word processor); its position and size wait in a section
/// that starts closed, stays as it was left from one selection to the next, and still
/// moves the line.
#[test]
fn the_text_inspector_puts_typography_first() {
    use egui::accesskit::TreeUpdate;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_in_colours(&ctx, [0.0; 3], [0.0; 3]);
    let select_line = |app: &mut App| {
        app.act(&ctx, Act::Tool(Tool::Select));
        let t = &mut app.tabs[0];
        let objs = t.ed.objects(&t.pdf, 0).to_vec();
        let line = objs
            .iter()
            .position(|o| o.text.is_some())
            .expect("the line");
        t.ed.select_object(0, line);
        app.open_inspector();
        line
    };
    let line = select_line(&mut app);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(inspector::title(&app.tabs[0]), "Selected text");
    let shown =
        |tree: &TreeUpdate, text: &str| tree.nodes.iter().any(|(_, n)| n.value() == Some(text));
    assert!(!shown(&tree, "Edit"), "the heading is still Edit");
    let geometry = ["X", "Y", "Width", "Height"];
    for name in geometry {
        assert!(node(&tree, name).is_none(), "{name} is shown");
    }
    // No text box: the words are edited on the page, their look in Edit's Font group
    // above. The inspector says what the line is.
    let text_box = tree
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some("Text") && n.value().is_some());
    assert!(!text_box, "the inspector has a text box");
    let (section, _) = node(&tree, "Position and size").expect("the section");
    let (font, _) = node(&tree, "Font").expect("the font list");
    let above = font.bottom() < section.top();
    assert!(above, "{font:?} not above {section:?}");
    for fact in ["Editing", "Source font"] {
        assert!(shown(&tree, fact), "no {fact}");
    }
    // How it is edited: the switch, One line pressed.
    assert!(node(&tree, "One line").is_some() && node(&tree, "Paragraph").is_some());
    // Tab goes through the look in the band, then position and size, then Delete.
    let reached = tab_walk(&mut app, &ctx, 1400.0, 60);
    let look = [
        "Font",
        "Font size",
        "Font sizes",
        "Bold",
        "Italic",
        "Underline",
        "Strikethrough",
        "Text colour",
    ];
    let at = reached.iter().position(|n| n == "Font").expect("no Font");
    assert_eq!(reached[at..at + look.len()], look, "{reached:?}");
    let at = reached
        .iter()
        .position(|n| n == "Position and size")
        .expect("no Position and size");
    assert_eq!(reached[at + 1], "Delete", "{reached:?}");

    // Opened, it has the fields, and X moves the line.
    click_named(&mut app, &ctx, "Position and size");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in geometry {
        assert!(node(&tree, name).is_some(), "{name} isn't shown");
    }
    let set_x = |app: &mut App, value: &str| {
        click_named(app, &ctx, "X");
        let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
        window(app, &ctx, 1400.0, vec![key_with(Key::A, ctrl)]);
        window(app, &ctx, 1400.0, vec![egui::Event::Text(value.into())]);
        window(app, &ctx, 1400.0, vec![key_with(Key::Enter, none)]);
        settle(app, &ctx);
        let t = &mut app.tabs[0];
        t.ed.objects(&t.pdf, 0)[line].bbox[0]
    };
    let x = set_x(&mut app, "150");
    assert!((x - 150.0).abs() < 0.5, "the line is at {x}");
    // Long numbers fit: the panel doesn't grow, and each field is inside it.
    set_x(&mut app, "12345.678");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let (opened, _) = node(&tree, "Position and size").expect("the section");
    assert_eq!(
        opened.x_range(),
        section.x_range(),
        "the panel's width changed"
    );
    let edge = node(&tree, "Inspector width").expect("the panel's edge").0;
    for name in geometry {
        let (r, _) = node(&tree, name).expect("the field");
        let inside = r.left() >= edge.center().x && r.right() <= 1400.0;
        assert!(inside, "{name} at {r:?} outside the panel");
    }

    // Another tool and back: still open, as it was left.
    app.act(&ctx, Act::Tool(Tool::Rect));
    settle(&mut app, &ctx);
    assert_eq!(inspector::title(&app.tabs[0]), "New rectangle");
    select_line(&mut app);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "X").is_some(), "the section closed again");
}

/// ENH-07: the inspector's heading names what it shows, for each tool and kind of
/// object, never a bare Edit.
#[test]
fn the_inspector_is_headed_by_what_it_shows() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = app_in_colours(&ctx, [0.0; 3], [0.0; 3]);
    for (tool, heading) in [
        (Tool::Text, "New text"),
        (Tool::TextBox, "New text box"),
        (Tool::Callout, "New callout"),
        (Tool::Rect, "New rectangle"),
        (Tool::Ellipse, "New ellipse"),
        (Tool::Polygon, "New polygon"),
        (Tool::Cloud, "New cloud"),
        (Tool::Line, "New line"),
        (Tool::Polyline, "New polyline"),
        (Tool::Image, "Insert image"),
        (Tool::Pen, "Pen"),
        (Tool::Note, "New note"),
        (Tool::Redact, "Mark for redaction"),
        (Tool::OcrArea, "Recognise text in an area"),
    ] {
        // Set directly: the Image tool's command asks for a file.
        app.tabs[0].ed.set_tool(tool);
        assert_eq!(inspector::title(&app.tabs[0]), heading, "{tool:?}");
    }
    app.tabs[0].ed.set_tool(Tool::Select);
    assert_eq!(inspector::title(&app.tabs[0]), "Document");
    let t = &mut app.tabs[0];
    let objs = t.ed.objects(&t.pdf, 0).to_vec();
    let line = objs
        .iter()
        .position(|o| o.text.is_some())
        .expect("the line");
    t.ed.select_object(0, line);
    assert_eq!(inspector::title(&app.tabs[0]), "Selected text");
}

/// Everything in the inspector: the region called Inspector holding the most (the panel,
/// or the pop-out beside its strip).
fn inspector_nodes(tree: &egui::accesskit::TreeUpdate) -> Vec<&egui::accesskit::Node> {
    use egui::accesskit::{Node, NodeId, Role};
    use std::collections::HashMap;
    let nodes: HashMap<NodeId, &Node> = tree.nodes.iter().map(|(id, n)| (*id, n)).collect();
    let inside = |root: NodeId| {
        let (mut out, mut next) = (Vec::new(), vec![root]);
        while let Some(id) = next.pop() {
            if let Some(n) = nodes.get(&id) {
                out.push(*n);
                next.extend(n.children().iter().copied());
            }
        }
        out
    };
    tree.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Complementary && n.label() == Some("Inspector"))
        .map(|(id, _)| inside(*id))
        .max_by_key(Vec::len)
        .expect("the inspector")
}

/// What the inspector says: the names and texts of everything in it.
fn inspector_says(tree: &egui::accesskit::TreeUpdate) -> Vec<String> {
    (inspector_nodes(tree).into_iter())
        .flat_map(|n| [n.label(), n.value()])
        .flatten()
        .map(str::to_string)
        .collect()
}

/// Batch 39: the inspector keeps its width from frame to frame, with nothing selected, a
/// tool open (its heading row with two buttons) and pages selected: its heading row is
/// never wider than the panel it is measured in, which would widen it every frame. The
/// document's sections start it at the workspace's width.
#[test]
fn the_inspector_keeps_its_width() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let edge = |app: &mut App| {
        let tree = window(app, &ctx, 1400.0, vec![]);
        let (at, _) = node(&tree, "Inspector width").expect("the edge");
        at.center().x
    };
    let start = edge(&mut app);
    let width = 1400.0 - start;
    assert!((width - INSPECTOR_WIDTH).abs() <= 8.0, "{width} wide");
    let mut document = None;
    for (what, pages, act) in [
        ("nothing selected", false, None),
        ("pages selected", true, None),
        ("a tool open", false, Some(Act::Watermark)),
    ] {
        if pages {
            app.tabs[0].ed.selection = Selection::pages_from([0].into());
        }
        if let Some(act) = act {
            app.act(&ctx, act);
        }
        // Once its controls have widened it as far as they need.
        settled_at(&mut app, &ctx, 1400.0);
        let at = edge(&mut app);
        for _ in 0..8 {
            assert_eq!(edge(&mut app), at, "{what}: the inspector widened");
        }
        // Selected pages' long button names wrap rather than widen it, so the pages
        // beside it keep their zoom.
        let document = *document.get_or_insert(at);
        if pages {
            assert_eq!(at, document, "pages selected: wider than the document's");
        }
    }
}

/// #355: Ctrl and + zooms the pages in as Ctrl and = does (+ is a key of its own on many
/// keyboards, and the keypad's), and the interface keeps its size: egui's own zoom keys
/// scaled it, and nothing scaled it back.
#[test]
fn ctrl_plus_zooms_the_pages_not_the_interface() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.tabs[0].set_zoom(1.0);
    settled_at(&mut app, &ctx, 1400.0);
    let ctrl = egui::Modifiers::COMMAND;
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Plus, ctrl)]);
    settled_at(&mut app, &ctx, 1400.0);
    assert!(
        (app.tabs[0].zoom - 1.2).abs() < 1e-3,
        "{}",
        app.tabs[0].zoom
    );
    assert_eq!(ctx.zoom_factor(), 1.0);
    for key in [Key::Minus, Key::Equals, Key::Num0] {
        window(&mut app, &ctx, 1400.0, vec![key_with(key, ctrl)]);
        settled_at(&mut app, &ctx, 1400.0);
        assert_eq!(ctx.zoom_factor(), 1.0, "{key:?}");
    }
}

/// #355: zooming with the keys keeps the place at the top of the view where the mouse
/// wheel scrolled the pages to.
#[test]
fn zooming_keeps_the_place_the_wheel_scrolled_to() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let t = &mut app.tabs[0];
    for i in 2..8 {
        assert!(t.edit(&ctx, |p| p.insert_blank(i, 612.0, 792.0)));
    }
    app.tabs[0].set_zoom(0.5);
    settled_at(&mut app, &ctx, 1400.0);
    let over = egui::pos2(500.0, 400.0);
    let wheel = || egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -300.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    };
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::PointerMoved(over)],
    );
    // To the end of the document, where the place is further down than the pages
    // reached before they grew.
    for _ in 0..40 {
        window(&mut app, &ctx, 1400.0, vec![wheel()]);
    }
    for _ in 0..200 {
        window(&mut app, &ctx, 1400.0, vec![]);
    }
    let before = app.tabs[0].place();
    assert!(before.0 >= 2, "scrolled down: {before:?}");
    app.act(&ctx, Act::ZoomIn);
    settled_at(&mut app, &ctx, 1400.0);
    let after = app.tabs[0].place();
    assert_eq!(after.0, before.0, "{before:?} then {after:?}");
    assert!(
        (after.1 - before.1).abs() < 1.0,
        "{before:?} then {after:?}"
    );
}

/// #355: the same in Organise: zooming the cards keeps the first card at the top where
/// the wheel scrolled to in the top row, at the end of the document too, and zooming
/// again doesn't take the view back a row each time.
#[test]
fn zooming_the_cards_keeps_the_first_card_the_wheel_scrolled_to() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let t = &mut app.tabs[0];
    for i in 2..40 {
        assert!(t.edit(&ctx, |p| p.insert_blank(i, 612.0, 792.0)));
    }
    app.act(&ctx, Act::Organise);
    settled_at(&mut app, &ctx, 1400.0);
    assert!(app.tabs[0].organising());
    let over = egui::pos2(500.0, 400.0);
    let wheel = || egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -300.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    };
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::PointerMoved(over)],
    );
    for _ in 0..60 {
        window(&mut app, &ctx, 1400.0, vec![wheel()]);
    }
    for _ in 0..200 {
        window(&mut app, &ctx, 1400.0, vec![]);
    }
    let (before, _) = app.tabs[0].grid_first();
    assert!(before > 0, "scrolled down");
    app.act(&ctx, Act::ZoomIn);
    settled_at(&mut app, &ctx, 1400.0);
    let (first, cols) = app.tabs[0].grid_first();
    assert!(
        first <= before && before < first + cols,
        "{before}: {first}, {cols} a row"
    );
    // A little more, the same cards a row: the same row at the top.
    let z = app.settings.organise_zoom;
    app.tabs[0].zoom_grid(z * 1.01);
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(app.tabs[0].grid_first(), (first, cols));
}

/// #355: the OCR tool's Language list shows a long language name cut to the panel's
/// width, rather than widening the inspector (and shrinking the pages beside it), which
/// then stayed wide after a shorter name.
#[test]
fn a_long_ocr_language_name_doesnt_widen_the_inspector() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let edge = |app: &mut App| {
        let tree = window(app, &ctx, 1400.0, vec![]);
        let (at, _) = node(&tree, "Inspector width").expect("the edge");
        at.center().x
    };
    app.act(&ctx, Act::Ocr);
    settled_at(&mut app, &ctx, 1400.0);
    let at = edge(&mut app);
    for l in [OcrLanguage::Cyrillic, OcrLanguage::Greek] {
        app.settings.ocr_language = l;
        settled_at(&mut app, &ctx, 1400.0);
        assert_eq!(edge(&mut app), at, "{}: the inspector widened", l.name());
    }
}

/// PF-40 (batch 39): with nothing selected the inspector shows the document: a few facts
/// about it, and its properties and opening view folded; no longer every tool, nor the
/// commands the band and the File menu have.
#[test]
fn nothing_selected_shows_the_document_not_every_tool() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let says = inspector_says(&settled_at(&mut app, &ctx, 1400.0));
    assert_eq!(inspector::title(&app.tabs[0]), "Document");
    for fact in [
        "Pages",
        "2",
        "Paper",
        "Letter",
        "Security",
        "None",
        "Properties",
        "Opening view",
    ] {
        assert!(says.iter().any(|s| s == fact), "no {fact}: {says:?}");
    }
    for gone in [
        "Crop",
        "Watermark",
        "Headers, footers, Bates",
        "Recognise text (OCR)",
        "Optimise scanned pages",
        "Export pages as images",
        "Split into files",
        "Password security",
        "Export text…",
        "Print…",
        "Append PDFs…",
    ] {
        assert!(!says.iter().any(|s| s == gone), "{gone} is shown: {says:?}");
    }
}

/// Batch 39: the document's Security fact says what it is now and what saving does: a
/// protected file opened has its protection removed on saving (as its notice says) until
/// a password is set again.
#[test]
fn the_security_fact_says_what_saving_does() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let path = std::env::temp_dir().join(format!(
        "limarepdf-app-{}-security-fact.pdf",
        std::process::id()
    ));
    pages_file(&path, 612.0, 1, Some("walrus"));
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let pdf = Pdf::from_bytes(&bytes, Some("walrus")).unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let says = inspector_says(&settled_at(&mut app, &ctx, 1400.0));
    let removed = says.iter().any(|s| s == "Removed on save");
    assert!(removed, "{says:?}");
    app.tabs[0].set_encryption(Some(Encryption {
        user_password: "walrus".into(),
        owner_password: "walrus-owner".into(),
        cipher: Cipher::Aes128,
        restrictions: Restrictions::default(),
    }));
    let says = inspector_says(&settled_at(&mut app, &ctx, 1400.0));
    let open = says.iter().any(|s| s == "Open password");
    assert!(open, "{says:?}");
}

/// PB-105: a page too complex to read has nothing on it to select, so the notice shown
/// for a selected object never showed. The inspector says why for the page in view
/// with nothing selected, and for the page selected; not for another page, read.
#[test]
fn a_page_too_complex_to_read_says_why() {
    use limarepdf_core::budget_seam;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    let unavailable = |tree: &egui::accesskit::TreeUpdate| {
        let says = inspector_says(tree);
        (says.iter())
            .find(|s| s.starts_with("Editing is unavailable"))
            .cloned()
    };
    assert_eq!(unavailable(&settled_at(&mut app, &ctx, 1400.0)), None);
    // One step short of what reading page 1 takes.
    let read = || app.tabs[0].pdf.page_objects(0).map(drop);
    let (read, taken) = budget_seam::with_limit(u64::MAX, read);
    read.unwrap();
    let short = taken[0] - 1;
    app.tabs[0].ed.invalidate();
    let why = "Editing is unavailable on page 1: it is too complex to read";
    for (pages, said) in [(None, Some(why)), (Some(0), Some(why)), (Some(1), None)] {
        if let Some(p) = pages {
            app.tabs[0].ed.selection = Selection::pages_from([p].into());
        }
        let (tree, _) = budget_seam::with_limit(short, || settled_at(&mut app, &ctx, 1400.0));
        assert_eq!(unavailable(&tree).as_deref(), said, "pages {pages:?}");
    }
}

/// PF-40: each tool opens alone in the inspector from its command, headed by its name,
/// with a button that closes it, back to the document (or, for page labels, the page
/// they were opened for). Neither changes the document.
#[test]
fn each_tool_opens_alone_and_closes_back() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    settled_at(&mut app, &ctx, 1400.0);
    let revision = app.tabs[0].revision;
    for (act, name) in [
        (Act::Watermark, "Watermark"),
        (Act::HeaderFooter, "Headers, footers, Bates"),
        (Act::Crop, "Crop"),
        (Act::Resize, "Resize pages"),
        (Act::Ocr, "Recognise text (OCR)"),
        (Act::Scans, "Optimise scanned pages"),
        (Act::ExportImages, "Export pages as images"),
        (Act::Split, "Split into files"),
        (Act::Security, "Password security"),
        (Act::PageLabels, "Page labels"),
    ] {
        app.act(&ctx, act);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        assert_eq!(inspector::title(&app.tabs[0]), name);
        let says = inspector_says(&tree);
        let alone = !says
            .iter()
            .any(|s| s == "Opening view" || s == "Page properties");
        assert!(alone, "{name}: shown with the document or pages: {says:?}");
        let close = format!("Close {name}");
        click_named(&mut app, &ctx, &close);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        let back = match act {
            Act::PageLabels => "Selected page",
            _ => "Document",
        };
        assert_eq!(inspector::title(&app.tabs[0]), back, "{name}");
        let kept = node(&tree, &close).is_some();
        assert!(!kept, "{name} still has its close button");
        let changed = app.tabs[0].revision != revision;
        assert!(!changed, "{name} changed the document");
        app.tabs[0].ed.selection = Selection::None;
    }
}

/// PF-40: the document's properties, chosen with a tool open, take its place: the
/// document shows, its Properties open.
#[test]
fn properties_take_the_place_of_a_tool() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Watermark);
    settle(&mut app, &ctx);
    app.act(&ctx, Act::Props);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(inspector::title(&app.tabs[0]), "Document");
    assert!(node(&tree, "Title").is_some(), "Properties isn't open");
}

/// PF-40: a tool open follows the pages selected, its pages filled in from them, and gives
/// way to words selected; with those let go, the document shows, not the tool again.
#[test]
fn a_tool_follows_the_selected_pages_and_gives_way_to_words() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_in_colours(&ctx, [0.0; 3], [0.0; 3]);
    app.act(&ctx, Act::Watermark);
    settle(&mut app, &ctx);
    app.tabs[0].ed.selection = Selection::pages_from([1].into());
    settle(&mut app, &ctx);
    assert_eq!(inspector::title(&app.tabs[0]), "Watermark");
    assert_eq!(app.tabs[0].forms.wm.range, "2");
    app.tabs[0].ed.selection = Selection::Words {
        anchor: (0, 0),
        end: (0, 1),
    };
    settle(&mut app, &ctx);
    assert_eq!(inspector::title(&app.tabs[0]), "Selected text");
    app.tabs[0].ed.selection = Selection::None;
    settle(&mut app, &ctx);
    assert_eq!(inspector::title(&app.tabs[0]), "Document");
}

/// Batch 39: selected pages show what they are: their numbers, paper and orientation (as
/// shown, after rotation), "Mixed" where they differ; their buttons; and page properties
/// folded, holding Crop and Page labels.
#[test]
fn selected_pages_show_their_paper_and_orientation() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    pdf.insert_blank(1, 612.0, 792.0).unwrap();
    pdf.insert_blank(2, 595.0, 842.0).unwrap();
    pdf.rotate_pages(&[1], 90).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let (one, more) = ("Selected page", "Selected pages");
    for (pages, heading, facts) in [
        (vec![0], one, ["Page 1 of 3", "Letter", "Portrait"]),
        (vec![1], one, ["Page 2 of 3", "Letter", "Landscape"]),
        (vec![0, 1], more, ["Pages 1–2 of 3", "Letter", "Mixed"]),
        (vec![0, 2], more, ["Pages 1, 3 of 3", "Mixed", "Portrait"]),
    ] {
        app.tabs[0].ed.selection = Selection::pages_from(pages.iter().copied().collect());
        let tree = settled_at(&mut app, &ctx, 1400.0);
        assert_eq!(inspector::title(&app.tabs[0]), heading, "{pages:?}");
        let says = inspector_says(&tree);
        for fact in facts {
            let shown = says.iter().any(|s| s == fact);
            assert!(shown, "{pages:?}: no {fact}: {says:?}");
        }
    }
    let says = inspector_says(&settled_at(&mut app, &ctx, 1400.0));
    for shown in [
        "Paper",
        "Orientation",
        "Rotate clockwise",
        "Rotate counter-clockwise",
        "Delete pages",
        "Insert blank page",
        "Page properties",
    ] {
        assert!(says.iter().any(|s| s == shown), "no {shown}: {says:?}");
    }
    for folded in ["Crop", "Page labels", "Watermark"] {
        let shown = says.iter().any(|s| s == folded);
        assert!(!shown, "{folded} is shown: {says:?}");
    }
    click_named(&mut app, &ctx, "Page properties");
    let says = inspector_says(&settled_at(&mut app, &ctx, 1400.0));
    for inside in ["Crop", "Page labels"] {
        assert!(says.iter().any(|s| s == inside), "no {inside}: {says:?}");
    }
}

/// Batch 39 (the mockup): a selected line is headed Selected text, as selected words are.
/// Underline and Strikethrough are built (NEW-07, batch 46's 4b): the Font group has them
/// where the Planned Underline was, and the inspector's Future text tools, marked Planned,
/// are gone, with the planned features shown.
#[test]
fn selected_text_has_underline_and_strikethrough_not_planned_tools() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_in_colours(&ctx, [0.0; 3], [0.0; 3]);
    assert!(app.settings.show_planned);
    let gone = ["Future text tools — Planned", "Underline — Planned"];
    app.act(&ctx, Act::Tool(Tool::Select));
    let t = &mut app.tabs[0];
    let objs = t.ed.objects(&t.pdf, 0).to_vec();
    let line = objs
        .iter()
        .position(|o| o.text.is_some())
        .expect("the line");
    t.ed.select_object(0, line);
    app.open_inspector();
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(inspector::title(&app.tabs[0]), "Selected text");
    // Words selected with the read tool.
    app.act(&ctx, Act::Tool(Tool::Read));
    app.tabs[0].ed.selection = Selection::Words {
        anchor: (0, 0),
        end: (0, 1),
    };
    let words = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(inspector::title(&app.tabs[0]), "Selected text");
    for tree in [&tree, &words] {
        for name in gone {
            assert!(node(tree, name).is_none(), "{name} is shown");
        }
        for name in ["Underline", "Strikethrough"] {
            assert!(node(tree, name).is_some(), "no {name}");
        }
    }
}

/// PF-40: the inspector's pop-out, for a narrow window, shows a tool as the panel does,
/// with its button that closes it, back to the document.
#[test]
fn the_pop_out_shows_a_tool_with_its_close_button() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Watermark);
    // Folded to its strip, the tool in the pop-out.
    app.inspector.set_open(false);
    app.popout = true;
    let tree = settled_at(&mut app, &ctx, 900.0);
    assert!(!app.inspector.shown());
    let says = inspector_says(&tree);
    let headed = says.iter().any(|s| s == "Watermark");
    assert!(headed, "no heading: {says:?}");
    let p = middle(&tree, "Close Watermark");
    window(&mut app, &ctx, 900.0, vec![egui::Event::PointerMoved(p)]);
    window(&mut app, &ctx, 900.0, vec![press(p, true)]);
    window(&mut app, &ctx, 900.0, vec![press(p, false)]);
    let tree = settled_at(&mut app, &ctx, 900.0);
    assert!(app.popout, "the pop-out closed");
    assert_eq!(inspector::title(&app.tabs[0]), "Document");
    assert!(node(&tree, "Close Watermark").is_none());
}

/// PF-40: a tool's close button is reached from the keyboard, F6 to the inspector putting
/// it first, and Enter closes the tool, the keyboard staying in the inspector.
#[test]
fn a_tool_closes_from_the_keyboard() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Watermark);
    settled_at(&mut app, &ctx, 1400.0);
    let mut reached = Vec::new();
    for _ in 0..10 {
        let name = f6(&mut app, &ctx, false);
        reached.push(name.clone());
        if name.as_deref() == Some("Close Watermark") {
            break;
        }
    }
    let at = reached.last().cloned().flatten();
    assert_eq!(at.as_deref(), Some("Close Watermark"), "{reached:?}");
    let enter = key_with(Key::Enter, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![enter]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(inspector::title(&app.tabs[0]), "Document");
    let focused = focused_name(&ctx, &tree);
    assert_eq!(focused.as_deref(), Some("Collapse the inspector"));
}

/// ENH-38 (batch 39): each of the side panel's views keeps its own width: the pages as
/// narrow as the workspace has them, the views of text wider, and a view widened stays
/// so when another is shown and it comes back.
#[test]
fn each_side_view_keeps_its_own_width() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let edge = |app: &mut App| {
        let tree = settled_at(app, &ctx, 1400.0);
        let (at, _) = node(&tree, "Side panel width").expect("the edge");
        at.center()
    };
    let width = |at: egui::Pos2| at.x - RAIL_WIDTH;
    app.show_view(Side::Pages);
    let pages = width(edge(&mut app));
    assert!((pages - SIDE_WIDTH).abs() <= 8.0, "pages: {pages}");
    let texts = [
        Side::Search,
        Side::Bookmarks,
        Side::Comments,
        Side::Signatures,
    ];
    for side in texts {
        app.show_view(side);
        let w = width(edge(&mut app));
        assert!(w >= 200.0, "{side:?}: {w}");
    }
    // Comments widened by its edge: kept, and the pages' width not changed.
    app.show_view(Side::Comments);
    let from = edge(&mut app);
    let to = from + egui::vec2(60.0, 0.0);
    let over = egui::Event::PointerMoved(from);
    window(&mut app, &ctx, 1400.0, vec![over]);
    window(&mut app, &ctx, 1400.0, vec![press(from, true)]);
    for i in 1..=4 {
        let at = from + (to - from) * (i as f32 / 4.0);
        window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(at)]);
    }
    window(&mut app, &ctx, 1400.0, vec![press(to, false)]);
    let widened = width(edge(&mut app));
    let wanted = width(from) + 60.0;
    assert!((widened - wanted).abs() <= 2.0, "{widened}, not {wanted}");
    app.show_view(Side::Pages);
    let now = width(edge(&mut app));
    assert!((now - pages).abs() <= 0.5, "pages: {now}, not {pages}");
    app.show_view(Side::Comments);
    let back = width(edge(&mut app));
    let kept = (back - widened).abs() <= 0.5;
    assert!(kept, "comments: {back}, not {widened}");
}

/// ENH-08 (batch 39): the inspector and each side view start at the widths given them in
/// an earlier run; a panel widened by what it holds doesn't change that, and a width
/// given now by dragging an edge is remembered once it is let go.
#[test]
fn panel_widths_are_remembered_between_runs() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut settings = Settings::from_file(None);
    settings.panel_widths.insert("side-comments".into(), 260.0);
    let mut app = App::with(settings, Recent::from_file(None));
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let edge = |app: &mut App, name: &str| {
        let tree = settled_at(app, &ctx, 1400.0);
        let (at, _) = node(&tree, name).expect("the edge");
        at.center()
    };
    app.show_view(Side::Comments);
    let comments = edge(&mut app, "Side panel width").x - RAIL_WIDTH;
    assert!((comments - 260.0).abs() <= 8.0, "comments: {comments}");
    // Watermark's controls widen the inspector: not a width the user gave it.
    app.act(&ctx, Act::Watermark);
    let from = edge(&mut app, "Inspector width");
    assert!(1400.0 - from.x > INSPECTOR_WIDTH + 8.0, "not widened");
    assert_eq!(app.settings.panel_widths.get("inspector"), None);
    // Dragged 40 points wider, then let go.
    let to = from - egui::vec2(40.0, 0.0);
    let over = egui::Event::PointerMoved(from);
    window(&mut app, &ctx, 1400.0, vec![over]);
    window(&mut app, &ctx, 1400.0, vec![press(from, true)]);
    for i in 1..=4 {
        let at = from + (to - from) * (i as f32 / 4.0);
        window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(at)]);
    }
    let held = app.settings.panel_widths.get("inspector").copied();
    assert_eq!(held, None, "kept while the edge is held");
    window(&mut app, &ctx, 1400.0, vec![press(to, false)]);
    let given = 1400.0 - edge(&mut app, "Inspector width").x;
    let kept = app.settings.panel_widths.get("inspector").copied();
    let near = kept.is_some_and(|w| (w - given).abs() <= 8.0);
    assert!(near, "kept {kept:?} for {given}");
    // The next run starts there.
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut settings = Settings::from_file(None);
    settings.panel_widths = app.settings.panel_widths.clone();
    let mut next = App::with(settings, Recent::from_file(None));
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(next.add_tab(&ctx, pdf, None, None, false));
    let tree = settled_at(&mut next, &ctx, 1400.0);
    let (at, _) = node(&tree, "Inspector width").expect("the edge");
    let width = 1400.0 - at.center().x;
    assert!((width - given).abs() <= 1.0, "{width}, not {given}");
}

/// PB-33: the inspector's edge takes a drag from a press on its line, or 2 points onto
/// the pages, as from the panel's side: the pages' scroll bar is clear of it.
#[test]
fn the_inspector_edge_takes_a_drag_from_the_pages_side() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let edge = |app: &mut App| {
        let tree = settled_at(app, &ctx, 1400.0);
        let (at, _) = node(&tree, "Inspector width").expect("the edge");
        at.center()
    };
    for off in [3.0, 0.0, -2.0] {
        let at = edge(&mut app);
        let from = at + egui::vec2(off, 0.0);
        let to = from - egui::vec2(40.0, 0.0);
        window(
            &mut app,
            &ctx,
            1400.0,
            vec![egui::Event::PointerMoved(from)],
        );
        window(&mut app, &ctx, 1400.0, vec![press(from, true)]);
        for i in 1..=4 {
            let p = from + (to - from) * (i as f32 / 4.0);
            window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
        }
        window(&mut app, &ctx, 1400.0, vec![press(to, false)]);
        let now = edge(&mut app).x;
        assert!(
            (now - to.x).abs() <= 1.0,
            "{off} from {}: at {now}, not {}",
            at.x,
            to.x
        );
    }
}

/// A26: with characters selected in a line edited on the page, the first colour picked
/// makes those characters that colour and leaves the rest as it was.
#[test]
fn a_colour_picked_makes_mixed_selected_characters_one_colour() {
    let (black, red) = ([0.0; 3], [1.0, 0.0, 0.0]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_in_colours(&ctx, black, red);
    let time = std::cell::Cell::new(10.0);
    let mut frame = |app: &mut App, events| timed_frame(app, &ctx, &time, events);
    let none = egui::Modifiers::NONE;
    // "ate fish" selected: red, then black.
    let mut tree = edit_ate_fish(&mut app, &mut frame);
    let name = "Editing text: Walrus ate fish";
    // Red, the first, picked in the colour area.
    click_with(&mut app, &mut frame, &tree, "Text colour (mixed)");
    click_in_colour_area(&mut app, &ctx, &mut frame, egui::vec2(1.0, 1.0));
    // Esc closes the picker; the line takes the keyboard back, the same characters
    // selected, and they are red.
    frame(&mut app, vec![key_with(Key::Escape, none)]);
    for _ in 0..3 {
        tree = frame(&mut app, vec![]);
    }
    let open = node(&tree, "Colour 1 of 2 in the text").is_some();
    assert!(!open, "still open");
    assert_eq!(node(&tree, name).map(|(_, f)| f), Some(true));
    let one = node(&tree, "Text colour").is_some();
    assert!(one, "the selection isn't one colour");
    // Esc in the line keeps the edit.
    frame(&mut app, vec![key_with(Key::Escape, none)]);
    for _ in 0..3 {
        frame(&mut app, vec![]);
    }
    assert_eq!(line_colours(&app), [(7, Some(black)), (15, Some(red))]);
    app.act(&ctx, Act::Undo);
    let mixed = [(7, Some(black)), (10, Some(red)), (15, Some(black))];
    assert_eq!(line_colours(&app), mixed);
}

/// Esc in the band's size box, with a size typed there, drops what was typed and hands
/// the keyboard back to the line being edited, as Esc in a word processor's size box
/// goes back to the text: the line stays open, its sizes as they were.
#[test]
fn esc_in_the_size_box_goes_back_to_the_line() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_in_colours(&ctx, [0.0; 3], [1.0, 0.0, 0.0]);
    let time = std::cell::Cell::new(10.0);
    let mut frame = |app: &mut App, events| timed_frame(app, &ctx, &time, events);
    let tree = edit_ate_fish(&mut app, &mut frame);
    click_with(&mut app, &mut frame, &tree, "Font size");
    frame(&mut app, vec![key_with(Key::A, CTRL)]);
    frame(&mut app, vec![egui::Event::Text("60".into())]);
    frame(&mut app, vec![key_with(Key::Escape, egui::Modifiers::NONE)]);
    let mut tree = frame(&mut app, vec![]);
    for _ in 0..4 {
        tree = frame(&mut app, vec![]);
    }
    let name = "Editing text: Walrus ate fish";
    assert_eq!(
        node(&tree, name).map(|(_, f)| f),
        Some(true),
        "not back in the line"
    );
    // Kept as it is, the line has its sizes as before.
    app.tabs[0].keep_typing(&ctx);
    let (text, spans) = parts_of_line(&app);
    assert_eq!(text, "Walrus ate fish");
    assert!(spans.iter().all(|s| s.3 == 30.0), "{spans:?}");
}

/// The inspector's controls change what is selected in a line edited on the page,
/// although the line gives them the keyboard (egui then keeps only its caret): a size
/// from the list sizes the selected characters, and the line gets them back selected.
#[test]
fn a_size_picked_sizes_the_selected_characters_of_a_line() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_in_colours(&ctx, [0.0; 3], [1.0, 0.0, 0.0]);
    let time = std::cell::Cell::new(10.0);
    let mut frame = |app: &mut App, events| timed_frame(app, &ctx, &time, events);
    let tree = edit_ate_fish(&mut app, &mut frame);
    let tree = click_with(&mut app, &mut frame, &tree, "Font sizes");
    click_with(&mut app, &mut frame, &tree, "12 pt");
    let mut tree = frame(&mut app, vec![]);
    for _ in 0..3 {
        tree = frame(&mut app, vec![]);
    }
    let name = "Editing text: Walrus ate fish";
    assert_eq!(node(&tree, name).map(|(_, f)| f), Some(true));
    // Still selected: what is typed replaces it.
    frame(&mut app, vec![egui::Event::Text("eats".into())]);
    frame(&mut app, vec![key_with(Key::Escape, egui::Modifiers::NONE)]);
    for _ in 0..3 {
        frame(&mut app, vec![]);
    }
    let (text, spans) = parts_of_line(&app);
    assert_eq!(text, "Walrus eats");
    let sizes: Vec<_> = spans.iter().map(|s| (s.0, s.1, s.3)).collect();
    assert_eq!(sizes, [(0, 7, 30.0), (7, 11, 12.0)]);
}

/// As in a line edited on the page, a size picked for new text being typed sizes what
/// is selected in it, which stays selected.
#[test]
fn a_size_picked_sizes_the_selected_characters_of_new_text() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Tool(Tool::Text));
    let time = std::cell::Cell::new(10.0);
    let mut frame = |app: &mut App, events| timed_frame(app, &ctx, &time, events);
    let mut tree = frame(&mut app, vec![]);
    for _ in 0..4 {
        tree = frame(&mut app, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let p = page.min + egui::vec2(100.0, 200.0) * (page.width() / 612.0);
    frame(&mut app, vec![egui::Event::PointerMoved(p)]);
    frame(&mut app, vec![press(p, true)]);
    frame(&mut app, vec![press(p, false)]);
    for _ in 0..3 {
        frame(&mut app, vec![]);
    }
    frame(&mut app, vec![egui::Event::Text("Walrus".into())]);
    frame(&mut app, vec![key_with(Key::Home, egui::Modifiers::SHIFT)]);
    let tree = frame(&mut app, vec![]);
    let tree = click_with(&mut app, &mut frame, &tree, "Font sizes");
    click_with(&mut app, &mut frame, &tree, "12 pt");
    for _ in 0..4 {
        frame(&mut app, vec![]);
    }
    // Still selected: what is typed replaces it.
    frame(&mut app, vec![egui::Event::Text("Seal".into())]);
    frame(&mut app, vec![key_with(Key::Escape, egui::Modifiers::NONE)]);
    for _ in 0..3 {
        frame(&mut app, vec![]);
    }
    let (text, spans) = parts_of_line(&app);
    assert_eq!(text, "Seal");
    assert!(spans.iter().all(|s| s.3 == 12.0), "{spans:?}");
}

#[test]
fn a_double_click_with_the_read_tool_edits_its_line() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let times = FontChoice::from_name("Times-Roman");
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(
            0,
            (100.0, 200.0),
            "Walrus like cold water",
            times,
            20.0,
            [0.0; 3],
        )
    }));
    let mut tree = window(&mut app, &ctx, 1400.0, vec![]);
    for _ in 0..4 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    let words = app.tabs[0].pdf.page_words(0).unwrap();
    let cold = words.iter().find(|w| w.text == "cold").unwrap().bbox;
    let p = page.min + egui::vec2((cold[0] + cold[2]) / 2.0, 195.0) * k;
    let press = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let mut raw = |events, time| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, TEST_HEIGHT),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut frame = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(&mut app, ui, &mut frame));
        out.textures_delta.clear();
        out.platform_output.accesskit_update.expect("the window")
    };
    raw(vec![egui::Event::PointerMoved(p)], 10.0);
    raw(vec![press(true)], 10.02);
    raw(vec![press(false)], 10.08);
    raw(vec![press(true)], 10.16);
    raw(vec![press(false)], 10.22);
    let mut tree = raw(vec![], 10.3);
    for i in 0..3 {
        tree = raw(vec![], 10.4 + i as f64 * 0.1);
    }
    let name = "Editing text: Walrus like cold water";
    let (_, focused) = node(&tree, name).expect("the line editor");
    assert!(focused, "the line editor doesn't have the keyboard");
    // The word double-clicked is selected.
    let id = app.tabs[0].ed.scope().with(("line-edit", 0usize));
    let picked = egui::TextEdit::load_state(&ctx, id)
        .and_then(|s| s.cursor.char_range())
        .map(|c| c.as_sorted_char_range())
        .map(|r| (r.start.0, r.end.0));
    assert_eq!(picked, Some((12, 16)));
}

/// Move or resize text lets the line move with the read tool, which stays on: a click
/// away ends it, with no other tool left behind.
#[test]
fn move_or_resize_text_stays_in_the_read_tool() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let font = FontChoice::default();
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(0, (100.0, 200.0), "Walrus", font, 20.0, [0.0; 3])
    }));
    let mut tree = window(&mut app, &ctx, 1400.0, vec![]);
    for _ in 0..4 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    let at = |x: f32, y: f32| page.min + egui::vec2(x, y) * k;
    let mut time = 10.0;
    let mut frame = |app: &mut App, events| {
        time += 0.05;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, TEST_HEIGHT),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut f = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut f));
        out.textures_delta.clear();
    };
    let button = |p: egui::Pos2, pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    // Double-click the line, then Move or resize text.
    let p = at(130.0, 195.0);
    frame(&mut app, vec![egui::Event::PointerMoved(p)]);
    for pressed in [true, false, true, false] {
        frame(&mut app, vec![button(p, pressed)]);
    }
    frame(&mut app, vec![]);
    assert!(
        app.tabs[0].ed.typing_on_page(),
        "the line isn't being edited"
    );
    app.act(&ctx, Act::MoveText);
    frame(&mut app, vec![]);
    let ed = &app.tabs[0].ed;
    assert_eq!(ed.tool, Tool::Read);
    assert!(ed.object_moves() && !ed.typing_on_page());
    // Dragged 50 points right.
    frame(
        &mut app,
        vec![egui::Event::PointerMoved(p), button(p, true)],
    );
    for dx in [10.0, 30.0, 50.0] {
        let to = p + egui::vec2(dx * k, 0.0);
        frame(&mut app, vec![egui::Event::PointerMoved(to)]);
    }
    frame(&mut app, vec![button(p + egui::vec2(50.0 * k, 0.0), false)]);
    for _ in 0..2 {
        frame(&mut app, vec![]);
    }
    let x = app.tabs[0].pdf.page_objects(0).unwrap()[0].bbox[0];
    assert!((x - 150.0).abs() < 0.5, "moved to {x}");
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);
    // A click away: still the read tool, and the line no longer moves.
    for _ in 0..20 {
        frame(&mut app, vec![]);
    }
    let away = at(300.0, 300.0);
    frame(&mut app, vec![egui::Event::PointerMoved(away)]);
    frame(&mut app, vec![button(away, true)]);
    frame(&mut app, vec![button(away, false)]);
    frame(&mut app, vec![]);
    let ed = &mut app.tabs[0].ed;
    assert_eq!(ed.tool, Tool::Read);
    assert_eq!(ed.sel(), None);
    ed.select_object(0, 0);
    assert!(
        !ed.object_moves(),
        "page text still moves with the read tool"
    );
}

#[test]
fn a_drag_with_the_text_tool_selects_text() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let courier = FontChoice::from_name("Courier");
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(0, (100.0, 200.0), "Walrus seal", courier, 40.0, [0.0; 3])
    }));
    app.act(&ctx, Act::Tool(Tool::Text));
    let mut tree = window(&mut app, &ctx, 1400.0, vec![]);
    for _ in 0..4 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    let at = |x: f32| page.min + egui::vec2(x, 190.0) * k;
    let press = |p: egui::Pos2, pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let (from, to) = (at(102.0), at(100.0 + 10.0 * 24.0));
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::PointerMoved(from), press(from, true)],
    );
    for x in [150.0, 220.0, 100.0 + 10.0 * 24.0] {
        window(
            &mut app,
            &ctx,
            1400.0,
            vec![egui::Event::PointerMoved(at(x))],
        );
    }
    window(&mut app, &ctx, 1400.0, vec![press(to, false)]);
    let ed = &app.tabs[0].ed;
    assert!(ed.selection.words().is_some(), "{:?}", ed.selection);
    assert!(!ed.typing_on_page() && ed.adding.is_none());
    assert_eq!(ed.tool, Tool::Text);
}

/// A drag on page 1 from page point `from` to `to` in four steps, with Esc pressed
/// after the second when `esc`, then let go.
fn drag_on_page(app: &mut App, ctx: &egui::Context, from: (f32, f32), to: (f32, f32), esc: bool) {
    let (min, k) = page_on_screen(app, ctx);
    let at = |(x, y): (f32, f32)| min + egui::vec2(x, y) * k;
    let (a, b) = (at(from), at(to));
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(a)]);
    window(app, ctx, 1400.0, vec![press(a, true)]);
    for i in 1..=4 {
        let p = a + (b - a) * (i as f32 / 4.0);
        window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
        if esc && i == 2 {
            let key = key_with(Key::Escape, egui::Modifiers::NONE);
            window(app, ctx, 1400.0, vec![key]);
        }
    }
    window(app, ctx, 1400.0, vec![press(b, false)]);
    settle(app, ctx);
}

/// A move whose page goes out of view before the button is let go still ends when it is
/// (PB-14): nothing is left being dragged, and the line is where the move put it.
#[test]
fn a_drag_ends_when_let_go_with_its_page_out_of_view() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let courier = FontChoice::from_name("Courier");
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(0, (100.0, 200.0), "Walrus seal", courier, 40.0, [0.0; 3])?;
        p.insert_blank(2, 612.0, 792.0)
    }));
    let place = |app: &App| app.tabs[0].pdf.find_text_boxes(0, "Walrus").unwrap();
    let before = place(&app);
    app.act(&ctx, Act::Tool(Tool::Select));
    let (min, k) = page_on_screen(&mut app, &ctx);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    window(&mut app, &ctx, 1400.0, click_at(at(150.0, 190.0)));
    settle(&mut app, &ctx);
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::PointerMoved(at(150.0, 190.0))],
    );
    window(&mut app, &ctx, 1400.0, vec![press(at(150.0, 190.0), true)]);
    for y in [210.0, 230.0, 250.0] {
        window(
            &mut app,
            &ctx,
            1400.0,
            vec![egui::Event::PointerMoved(at(150.0, y))],
        );
    }
    assert!(app.tabs[0].ed.dragging());
    // Page 2 at the top of the view: page 1 is no longer drawn.
    app.tabs[0].go_to(2);
    let mut tree = window(&mut app, &ctx, 1400.0, vec![]);
    for _ in 0..3 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    // Its thumbnail in the side panel has the same name.
    let page_1 = node(&tree, "Page 1").filter(|(r, _)| r.width() > 500.0);
    assert!(page_1.is_none_or(|(r, _)| r.max.y < 0.0), "page 1 in view");
    window(&mut app, &ctx, 1400.0, vec![press(at(150.0, 250.0), false)]);
    settle(&mut app, &ctx);
    assert!(
        !app.tabs[0].ed.dragging(),
        "still dragging after the button was let go"
    );
    assert_ne!(place(&app), before, "the move was lost");
}

/// Esc during a move, a pen stroke or a word selection made by dragging cancels it,
/// whatever the pointer does after (PB-14): nothing moves or is drawn, and the tool
/// stays for another try.
#[test]
fn esc_cancels_a_drag_under_way() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let courier = FontChoice::from_name("Courier");
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.add_text(0, (100.0, 200.0), "Walrus seal", courier, 40.0, [0.0; 3])
    }));
    let place = |app: &App| app.tabs[0].pdf.find_text_boxes(0, "Walrus").unwrap();
    let before = place(&app);

    // A move with the arrow.
    app.act(&ctx, Act::Tool(Tool::Select));
    let (min, k) = page_on_screen(&mut app, &ctx);
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(min + egui::vec2(150.0, 190.0) * k),
    );
    settle(&mut app, &ctx);
    assert!(app.tabs[0].ed.sel().is_some(), "the line is selected");
    drag_on_page(&mut app, &ctx, (150.0, 190.0), (150.0, 400.0), true);
    assert_eq!(place(&app), before, "moved after Esc");
    assert!(!app.tabs[0].ed.dragging());

    // A pen stroke: nothing drawn; the pen stays, and a stroke after draws.
    app.act(&ctx, Act::Tool(Tool::Pen));
    drag_on_page(&mut app, &ctx, (100.0, 300.0), (300.0, 350.0), true);
    assert!(app.tabs[0].pdf.annotations().is_empty(), "drawn after Esc");
    assert_eq!(app.tabs[0].ed.tool, Tool::Pen);
    drag_on_page(&mut app, &ctx, (100.0, 300.0), (300.0, 350.0), false);
    assert_eq!(app.tabs[0].pdf.annotations().len(), 1);

    // Words selected by dragging with the read tool: none left selected.
    app.act(&ctx, Act::Tool(Tool::Read));
    drag_on_page(&mut app, &ctx, (102.0, 190.0), (340.0, 190.0), true);
    let ed = &app.tabs[0].ed;
    assert!(ed.selection.words().is_none(), "{:?}", ed.selection);
    assert!(!ed.dragging());
}

/// A window with one page, drawn until settled: the page's screen place for page
/// points, and its pixels per point.
fn page_on_screen(app: &mut App, ctx: &egui::Context) -> (egui::Pos2, f32) {
    let mut tree = window(app, ctx, 1400.0, vec![]);
    for _ in 0..4 {
        tree = window(app, ctx, 1400.0, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    (page.min, page.width() / 612.0)
}

/// [`window`] with `held` keys (Shift, say) down from this frame on, as egui reads them
/// from its own state rather than from each pointer event.
fn window_held(
    app: &mut App,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    held: egui::Modifiers,
) -> egui::accesskit::TreeUpdate {
    let mut all = vec![egui::Event::ModifiersChanged(held)];
    all.extend(events);
    window(app, ctx, 1400.0, all)
}

/// A tab whose first page has one object of each kind, in this order (page points, y
/// down), all in the test window: a red shape at 300,60 to 380,120; lines "Walrus one",
/// "Walrus two" and "Walrus three" on baselines 92, 122 and 152 from x 72; a picture at
/// 300,150 to 400,230; a group (a form XObject) at 300,250 to 350,300; and invisible
/// (OCR) text, "hidden words", on baseline 330. Its second page has a shape at 100,100
/// to 200,150.
fn objects_tab(ctx: &egui::Context) -> App {
    use lopdf::{dictionary, Object, Stream};
    let mut app = app_with(ctx, 1);
    let shapes = |p: &mut Pdf| {
        let page = p.page_ids()[0];
        let font = p.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        let image = dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        };
        let image = p.doc.add_object(Stream::new(image, vec![0, 128, 0]));
        let bbox: Vec<Object> = [0, 0, 50, 50].map(Object::from).to_vec();
        let form = dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => bbox };
        let form = p
            .doc
            .add_object(Stream::new(form, b"0 0 1 rg 0 0 50 50 re f".to_vec()));
        let content = "q 1 0 0 rg 300 672 80 60 re f Q\n\
                           BT /F1 18 Tf 72 700 Td (Walrus one) Tj ET\n\
                           BT /F1 18 Tf 72 670 Td (Walrus two) Tj ET\n\
                           BT /F1 18 Tf 72 640 Td (Walrus three) Tj ET\n\
                           q 100 0 0 80 300 562 cm /Im1 Do Q\n\
                           q 1 0 0 1 300 492 cm /Fm1 Do Q\n\
                           BT 3 Tr /F1 12 Tf 72 462 Td (hidden words) Tj ET\n";
        let s = p.doc.add_object(Stream::new(
            lopdf::Dictionary::new(),
            content.as_bytes().to_vec(),
        ));
        let res = dictionary! {
            "Font" => dictionary! { "F1" => font },
            "XObject" => dictionary! { "Im1" => image, "Fm1" => form },
        };
        let d = p.doc.get_dictionary_mut(page)?;
        d.set("Contents", Object::Reference(s));
        d.set("Resources", res);
        let st = limarepdf_core::PathStyle {
            fill: Some([0.0, 0.0, 1.0]),
            stroke: None,
            line_width: 1.0,
        };
        p.add_shape(
            1,
            limarepdf_core::Shape::Rect,
            [100.0, 100.0, 200.0, 150.0],
            &st,
        )
    };
    assert!(app.tabs[0].edit(ctx, shapes));
    let kinds: Vec<_> = (app.tabs[0].pdf.page_objects(0).unwrap().iter())
        .map(|o| (o.kind, o.hidden))
        .collect();
    use limarepdf_core::ObjectKind::*;
    let text = (Text, false);
    assert_eq!(
        kinds,
        [
            (Path, false),
            text,
            text,
            text,
            (Image, false),
            (Form, false),
            (Text, true)
        ]
    );
    app
}

/// The objects selected in the tab in front: page and indices, in the order selected.
fn held(app: &App) -> Option<(usize, Vec<usize>)> {
    app.tabs[app.active].ed.selection.object_ids()
}

/// Select objects `ids` of page 1 in the tab in front, once the window has read them.
fn select(app: &mut App, ctx: &egui::Context, ids: &[usize]) {
    settle(app, ctx);
    app.tabs[app.active]
        .ed
        .select_objects(0, ids.iter().copied());
    assert_eq!(held(app), Some((0, ids.to_vec())));
}

/// Where each object of page `page` is now.
fn boxes(app: &App, page: usize) -> Vec<[f32; 4]> {
    let objs = app.tabs[app.active].pdf.page_objects(page).unwrap();
    objs.iter().map(|o| o.bbox).collect()
}

/// Click at page point `at` (x, y) on the page in view, Shift held or not.
fn click_page(app: &mut App, ctx: &egui::Context, at: (f32, f32), shift: bool) {
    click_held(app, ctx, at, shift, 0);
}

/// [`click_page`], the button held a second without moving: longer than egui takes a
/// press for a click, so it is a drag that goes nowhere.
fn slow_click_page(app: &mut App, ctx: &egui::Context, at: (f32, f32), shift: bool) {
    click_held(app, ctx, at, shift, 60);
}

/// Click at page point `at`, the button held down for `frames` frames of 1/60 s.
fn click_held(app: &mut App, ctx: &egui::Context, at: (f32, f32), shift: bool, frames: usize) {
    let (min, k) = page_on_screen(app, ctx);
    let p = min + egui::vec2(at.0, at.1) * k;
    let m = match shift {
        true => egui::Modifiers::SHIFT,
        false => egui::Modifiers::NONE,
    };
    window_held(app, ctx, vec![egui::Event::PointerMoved(p)], m);
    window_held(app, ctx, vec![press(p, true)], m);
    for _ in 0..frames {
        window_held(app, ctx, vec![], m);
    }
    window_held(app, ctx, vec![press(p, false)], m);
    window_held(app, ctx, vec![], egui::Modifiers::NONE);
    settle(app, ctx);
}

/// Drag from page point `from` to `to` on the page in view, Shift held or not.
fn drag_page(app: &mut App, ctx: &egui::Context, from: (f32, f32), to: (f32, f32), shift: bool) {
    let m = match shift {
        true => egui::Modifiers::SHIFT,
        false => egui::Modifiers::NONE,
    };
    drag_page_held(app, ctx, from, to, m);
}

/// [`drag_page`] with the keys `m` held (Alt, say).
fn drag_page_held(
    app: &mut App,
    ctx: &egui::Context,
    from: (f32, f32),
    to: (f32, f32),
    m: egui::Modifiers,
) {
    let (min, k) = page_on_screen(app, ctx);
    let at = |(x, y): (f32, f32)| min + egui::vec2(x, y) * k;
    let (a, b) = (at(from), at(to));
    window_held(app, ctx, vec![egui::Event::PointerMoved(a)], m);
    window_held(app, ctx, vec![press(a, true)], m);
    for i in 1..=4 {
        let p = a + (b - a) * (i as f32 / 4.0);
        window_held(app, ctx, vec![egui::Event::PointerMoved(p)], m);
    }
    window_held(app, ctx, vec![press(b, false)], m);
    window_held(app, ctx, vec![], egui::Modifiers::NONE);
    settle(app, ctx);
}

/// ENH-06: Shift+click with the arrow adds an object to those selected, or takes it out;
/// a plain click selects one alone; Shift+click on nothing changes nothing; an object on
/// another page starts afresh there.
#[test]
fn shift_click_adds_and_takes_out_objects() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    click_page(&mut app, &ctx, (340.0, 90.0), false);
    assert_eq!(held(&app), Some((0, vec![0])), "the shape");
    click_page(&mut app, &ctx, (350.0, 190.0), true);
    click_page(&mut app, &ctx, (325.0, 275.0), true);
    assert_eq!(
        held(&app),
        Some((0, vec![0, 4, 5])),
        "shape, picture and group"
    );
    assert_eq!(app.tabs[0].ed.heading(), "3 objects");
    click_page(&mut app, &ctx, (350.0, 190.0), true);
    assert_eq!(held(&app), Some((0, vec![0, 5])), "the picture taken out");
    click_page(&mut app, &ctx, (500.0, 40.0), true);
    assert_eq!(held(&app), Some((0, vec![0, 5])), "Shift+click on nothing");
    click_page(&mut app, &ctx, (90.0, 117.0), false);
    assert_eq!(
        held(&app),
        Some((0, vec![2])),
        "a plain click: that line alone"
    );
    // Taking the last one out leaves nothing selected.
    click_page(&mut app, &ctx, (90.0, 117.0), true);
    assert_eq!(held(&app), None);
    // Another page's object: it alone, on its page.
    click_page(&mut app, &ctx, (340.0, 90.0), false);
    app.tabs[0].go_to(1);
    settle(&mut app, &ctx);
    app.tabs[0].ed.toggle_object(1, 0);
    assert_eq!(held(&app), Some((1, vec![0])));
}

/// ENH-06: a rectangle dragged with the arrow selects what is wholly inside it, not
/// what it only touches; with Shift it adds to what is selected; over nothing it clears
/// the selection; invisible text joins only while it is shown; Esc lets go of one being
/// drawn, changing nothing.
#[test]
fn a_rectangle_selects_what_is_wholly_inside_it() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    // Round the first two lines, and through the third (on baseline 152).
    drag_page(&mut app, &ctx, (60.0, 60.0), (250.0, 140.0), false);
    assert_eq!(held(&app), Some((0, vec![1, 2])));
    // With Shift, round the picture: added. Half over the group: not.
    drag_page(&mut app, &ctx, (290.0, 140.0), (410.0, 240.0), true);
    drag_page(&mut app, &ctx, (290.0, 240.0), (325.0, 310.0), true);
    assert_eq!(held(&app), Some((0, vec![1, 2, 4])));
    // Round the invisible text: nothing there to select, so nothing is.
    drag_page(&mut app, &ctx, (60.0, 310.0), (250.0, 345.0), false);
    assert_eq!(held(&app), None);
    app.tabs[0].ed.show_hidden = true;
    drag_page(&mut app, &ctx, (60.0, 310.0), (250.0, 345.0), false);
    assert_eq!(held(&app), Some((0, vec![6])), "shown, it is selected");
    app.tabs[0].ed.show_hidden = false;
    settle(&mut app, &ctx);
    assert_eq!(held(&app), None, "hidden again, it is let go");
    // Esc while drawing one: nothing selected, nothing being dragged.
    select(&mut app, &ctx, &[0]);
    drag_on_page(&mut app, &ctx, (60.0, 60.0), (250.0, 140.0), true);
    assert_eq!(held(&app), Some((0, vec![0])), "Esc changed the selection");
    assert!(!app.tabs[0].ed.dragging());
}

/// ENH-06: Ctrl+A with the arrow selects every object on the page, invisible text only
/// while it is shown; with the read tool it still selects the page's text.
#[test]
fn ctrl_a_with_the_arrow_selects_the_page_objects() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    settle(&mut app, &ctx);
    let ctrl_a = key_with(Key::A, egui::Modifiers::COMMAND);
    window(&mut app, &ctx, 1400.0, vec![ctrl_a.clone()]);
    assert_eq!(held(&app), Some((0, (0..6).collect())));
    app.tabs[0].ed.show_hidden = true;
    window(&mut app, &ctx, 1400.0, vec![ctrl_a.clone()]);
    assert_eq!(held(&app), Some((0, (0..7).collect())));
    app.act(&ctx, Act::Tool(Tool::Read));
    window(&mut app, &ctx, 1400.0, vec![ctrl_a]);
    assert!(app.tabs[0].ed.selection.words().is_some());
}

/// ENH-06: objects selected together move together, each by the same amount, whether
/// dragged by any one of them or nudged with the arrow keys, and one Undo puts them all
/// back; the others stay where they were.
#[test]
fn several_objects_move_together_with_one_undo() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    // Moved by just what is dragged: no snapping (NEW-08's, `tests/align.rs`).
    app.settings.snap = false;
    app.act(&ctx, Act::Tool(Tool::Select));
    select(&mut app, &ctx, &[0, 2, 4, 5]);
    let (before, steps) = (boxes(&app, 0), app.tabs[0].history().1);
    // Dragged by the picture.
    drag_page(&mut app, &ctx, (350.0, 190.0), (390.0, 220.0), false);
    let after = boxes(&app, 0);
    assert_eq!(app.tabs[0].history().1, steps + 1, "one undo step");
    for (i, (a, b)) in after.iter().zip(&before).enumerate() {
        let moved = [0, 2, 4, 5].contains(&i);
        let (dx, dy) = if moved { (40.0, 30.0) } else { (0.0, 0.0) };
        let d = [
            a[0] - b[0] - dx,
            a[1] - b[1] - dy,
            a[2] - b[2] - dx,
            a[3] - b[3] - dy,
        ];
        assert!(
            d.iter().all(|v| v.abs() < 0.6),
            "object {i}: {b:?} to {a:?}"
        );
    }
    assert_eq!(held(&app), Some((0, vec![0, 2, 4, 5])), "still selected");
    // Nudged: each a point to the right.
    let key = key_with(Key::ArrowRight, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![key]);
    settle(&mut app, &ctx);
    let nudged = boxes(&app, 0);
    for i in [0, 2, 4, 5] {
        assert!(
            (nudged[i][0] - after[i][0] - 1.0).abs() < 0.05,
            "object {i}"
        );
    }
    assert!((nudged[1][0] - after[1][0]).abs() < 0.05, "line one stayed");
    // Undo twice: all where they started.
    app.act(&ctx, Act::Undo);
    app.act(&ctx, Act::Undo);
    let back = boxes(&app, 0);
    for (a, b) in back.iter().zip(&before) {
        assert!(
            a.iter().zip(b).all(|(p, q)| (p - q).abs() < 0.05),
            "{b:?} to {a:?}"
        );
    }
}

/// ENH-06: the inspector's X and Y for several objects are those of the box round them
/// all, and move them together; there is no width or height for several.
#[test]
fn several_objects_move_by_their_position_in_the_inspector() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    app.open_inspector();
    select(&mut app, &ctx, &[1, 4]);
    let before = boxes(&app, 0);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(inspector::title(&app.tabs[0]), "2 objects");
    click_named(&mut app, &ctx, "Position");
    let tree_open = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "X").is_none() && node(&tree_open, "X").is_some());
    assert!(node(&tree_open, "Width").is_none(), "a width for several");
    click_named(&mut app, &ctx, "X");
    let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::A, ctrl)]);
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::Text("100".into())],
    );
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Enter, none)]);
    settle(&mut app, &ctx);
    // The box round them started at the line's left, 72: both 28 to the right.
    let after = boxes(&app, 0);
    for (i, (a, b)) in after.iter().zip(&before).enumerate() {
        let dx = if [1, 4].contains(&i) { 28.0 } else { 0.0 };
        assert!((a[0] - b[0] - dx).abs() < 0.6, "object {i}: {b:?} to {a:?}");
        assert!((a[1] - b[1]).abs() < 0.05, "object {i} moved up or down");
    }
}

/// ENH-06: Delete deletes every object selected, as one step a notice counts and Undo
/// takes back; the others stay.
#[test]
fn several_objects_delete_with_one_undo() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    let before = app.tabs[0].pdf.page_objects(0).unwrap();
    select(&mut app, &ctx, &[1, 3, 4]);
    let key = key_with(Key::Delete, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![key]);
    settle(&mut app, &ctx);
    let left: Vec<_> = (app.tabs[0].pdf.page_objects(0).unwrap().into_iter())
        .map(|o| o.text.unwrap_or_else(|| format!("{:?}", o.kind)))
        .collect();
    assert_eq!(left, ["Path", "Walrus two", "Form", "hidden words"]);
    assert_eq!(toast(&app).as_deref(), Some("Deleted 3 objects"));
    assert_eq!(held(&app), None);
    app.act(&ctx, Act::Undo);
    let back = app.tabs[0].pdf.page_objects(0).unwrap();
    let text = |v: &[limarepdf_core::PageObject]| -> Vec<_> {
        v.iter().map(|o| (o.kind, o.text.clone(), o.bbox)).collect()
    };
    assert_eq!(text(&back), text(&before));
}

/// ENH-06: Bold on several objects selected changes the lines of text among them (each
/// whole, as one undo step) and nothing else; rewritten, the lines go to the end of the
/// page's content, and the same objects stay selected, so Delete then takes those.
#[test]
fn a_change_that_reorders_the_page_keeps_the_same_objects() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    select(&mut app, &ctx, &[1, 3, 0]);
    let steps = app.tabs[0].history().1;
    app.act(&ctx, Act::Bold);
    settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].history().1, steps + 1, "one undo step");
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    let font = |t: &str| {
        let o = objs.iter().find(|o| o.text.as_deref() == Some(t)).unwrap();
        o.font_name.clone().unwrap_or_default()
    };
    assert!(
        font("Walrus one").contains("Bold"),
        "{}",
        font("Walrus one")
    );
    assert!(font("Walrus three").contains("Bold"));
    assert!(!font("Walrus two").contains("Bold"), "not selected");
    let (page, ids) = held(&app).expect("still selected");
    let now: Vec<_> = ids.iter().map(|&i| objs[i].text.clone()).collect();
    assert_eq!(page, 0);
    assert_eq!(
        now,
        [Some("Walrus one".into()), Some("Walrus three".into()), None]
    );
    assert_eq!(objs[ids[2]].kind, limarepdf_core::ObjectKind::Path);
    assert_ne!(ids, [1, 3, 0], "the lines were rewritten at the end");
    app.act(&ctx, Act::DeleteSelection);
    settle(&mut app, &ctx);
    let left: Vec<_> = (app.tabs[0].pdf.page_objects(0).unwrap().into_iter())
        .map(|o| o.text.unwrap_or_else(|| format!("{:?}", o.kind)))
        .collect();
    assert_eq!(left, ["Walrus two", "Image", "Form", "hidden words"]);
}

/// ENH-06: a change to several objects that one of them can't take changes none of
/// them, says so, and leaves them selected.
#[test]
fn a_change_to_several_refused_changes_nothing() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    select(&mut app, &ctx, &[0, 4]);
    let (before, revision) = (boxes(&app, 0), app.tabs[0].history());
    let tiny = [300.0, 150.0, 300.2, 150.2];
    let t = &mut app.tabs[0];
    t.ed.actions.push(EdAction::SetBox(
        0,
        vec![(0, [310.0, 60.0, 390.0, 120.0]), (4, tiny)],
    ));
    t.apply_actions(&ctx);
    assert_eq!(app.tabs[0].history(), revision, "changed");
    assert_eq!(boxes(&app, 0), before);
    let said = app.tabs[0].error.clone().unwrap_or_default();
    assert!(
        said.starts_with("One of the selected objects couldn't be moved, so none of them was"),
        "{said}"
    );
    assert_eq!(held(&app), Some((0, vec![0, 4])));
}

/// ENH-06: new text of several lines is selected as one when it is put down, and moves
/// together with the read tool.
#[test]
fn new_text_of_several_lines_is_selected_as_one() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Tool(Tool::Text));
    let ed = &mut app.tabs[0].ed;
    ed.tsize = 30.0;
    let look = ed.new_look();
    let mut a = page_text::PageText::new(ed.scope(), 0, (100.0, 200.0), look, ed.talign);
    a.text.sync("Walrus\nseal\nfish", None);
    ed.adding = Some(a);
    ed.escape();
    app.tabs[0].apply_actions(&ctx);
    settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);
    assert_eq!(held(&app), Some((0, vec![0, 1, 2])));
    let before = boxes(&app, 0);
    drag_page(&mut app, &ctx, (110.0, 190.0), (160.0, 240.0), false);
    let after = boxes(&app, 0);
    for (a, b) in after.iter().zip(&before) {
        assert!((a[0] - b[0] - 50.0).abs() < 0.6 && (a[1] - b[1] - 50.0).abs() < 0.6);
    }
}

/// ENH-06: a drag that starts on a background (an object covering most of the page)
/// that isn't selected draws a rectangle instead of moving it; a click still selects
/// it, and then it moves.
#[test]
fn a_background_not_selected_is_not_dragged_away() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let st = limarepdf_core::PathStyle {
        fill: Some([0.9, 0.9, 0.9]),
        stroke: None,
        line_width: 1.0,
    };
    let rect = |p: &mut Pdf, b| p.add_shape(0, limarepdf_core::Shape::Rect, b, &st);
    assert!(app.tabs[0].edit(&ctx, |p| {
        rect(p, [0.0, 0.0, 612.0, 792.0])?;
        rect(p, [100.0, 100.0, 150.0, 130.0])
    }));
    app.act(&ctx, Act::Tool(Tool::Select));
    let before = boxes(&app, 0);
    drag_page(&mut app, &ctx, (80.0, 80.0), (200.0, 200.0), false);
    assert_eq!(boxes(&app, 0), before, "the background moved");
    assert_eq!(
        held(&app),
        Some((0, vec![1])),
        "the shape inside was selected"
    );
    click_page(&mut app, &ctx, (400.0, 400.0), false);
    assert_eq!(
        held(&app),
        Some((0, vec![0])),
        "a click selects the background"
    );
    drag_page(&mut app, &ctx, (400.0, 400.0), (420.0, 400.0), false);
    assert!(
        (boxes(&app, 0)[0][0] - 20.0).abs() < 0.6,
        "selected, it moves"
    );
}

/// ENH-06: a right-click on one of the objects selected keeps them all, for the menu
/// for them; on another object it selects that one.
#[test]
fn a_right_click_on_one_of_several_keeps_them() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    select(&mut app, &ctx, &[0, 4]);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let right = |at: (f32, f32)| {
        let p = min + egui::vec2(at.0, at.1) * k;
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        vec![egui::Event::PointerMoved(p), button(true), button(false)]
    };
    window(&mut app, &ctx, 1400.0, right((350.0, 190.0)));
    settle(&mut app, &ctx);
    assert_eq!(held(&app), Some((0, vec![0, 4])));
    let esc = key_with(Key::Escape, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![esc]);
    settle(&mut app, &ctx);
    window(&mut app, &ctx, 1400.0, right((325.0, 275.0)));
    settle(&mut app, &ctx);
    assert_eq!(held(&app), Some((0, vec![5])));
}

/// ENH-06: the read tool, the one a document opens with, selects several pictures and
/// shapes as the arrow does: Shift+click adds one or takes it out, and Shift+click away
/// from them changes nothing. The ones selected move together and a right-click on one
/// keeps them. With words selected, Shift+click still extends the words.
#[test]
fn the_read_tool_selects_several_pictures_and_shapes() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    // Moved by just what is dragged: no snapping (NEW-08's, `tests/align.rs`).
    app.settings.snap = false;
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);
    click_page(&mut app, &ctx, (340.0, 90.0), false);
    assert_eq!(held(&app), Some((0, vec![0])), "the shape");
    click_page(&mut app, &ctx, (350.0, 190.0), true);
    assert_eq!(held(&app), Some((0, vec![0, 4])), "the picture added");
    assert_eq!(app.tabs[0].ed.heading(), "2 objects");
    click_page(&mut app, &ctx, (500.0, 40.0), true);
    assert_eq!(held(&app), Some((0, vec![0, 4])), "Shift+click on nothing");
    click_page(&mut app, &ctx, (100.0, 87.0), true);
    assert_eq!(held(&app), Some((0, vec![0, 4])), "Shift+click on text");
    // Dragged by the shape, both move.
    let before = boxes(&app, 0);
    drag_page(&mut app, &ctx, (340.0, 90.0), (360.0, 100.0), false);
    let after = boxes(&app, 0);
    for i in [0, 4] {
        let d = (after[i][0] - before[i][0], after[i][1] - before[i][1]);
        assert!(
            (d.0 - 20.0).abs() < 0.6 && (d.1 - 10.0).abs() < 0.6,
            "object {i} moved by {d:?}"
        );
    }
    assert_eq!(held(&app), Some((0, vec![0, 4])), "still selected");
    // A right-click on one of them keeps them, for the menu for them.
    let (min, k) = page_on_screen(&mut app, &ctx);
    let p = min + egui::vec2(370.0, 200.0) * k;
    let button = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    let right = vec![egui::Event::PointerMoved(p), button(true), button(false)];
    window(&mut app, &ctx, 1400.0, right);
    settle(&mut app, &ctx);
    assert_eq!(held(&app), Some((0, vec![0, 4])), "after a right-click");
    let esc = key_with(Key::Escape, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![esc]);
    settle(&mut app, &ctx);
    assert_eq!(held(&app), Some((0, vec![0, 4])), "after Esc");
    // Away from the right-click, which a click there would make a double-click.
    click_page(&mut app, &ctx, (400.0, 225.0), true);
    assert_eq!(held(&app), Some((0, vec![0])), "the picture taken out");
    // With words selected, Shift+click on a picture extends them, as before.
    drag_page(&mut app, &ctx, (75.0, 87.0), (120.0, 87.0), false);
    assert!(app.tabs[0].ed.selection.words().is_some(), "words selected");
    click_page(&mut app, &ctx, (340.0, 180.0), true);
    assert!(app.tabs[0].ed.selection.words().is_some(), "words extended");
    assert_eq!(held(&app), None);
}

/// ENH-06: a click held down longer than egui takes for a click is still one, with the
/// read tool and with the arrow: Shift adds the object under it or takes it out, and
/// without Shift it selects it alone, a background included, or clears the selection on
/// nothing.
#[test]
fn a_slow_click_is_still_a_click() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = objects_tab(&ctx);
    slow_click_page(&mut app, &ctx, (340.0, 90.0), false);
    assert_eq!(held(&app), Some((0, vec![0])), "read tool: the shape");
    slow_click_page(&mut app, &ctx, (350.0, 190.0), true);
    assert_eq!(
        held(&app),
        Some((0, vec![0, 4])),
        "read tool: the picture added"
    );
    slow_click_page(&mut app, &ctx, (350.0, 190.0), true);
    assert_eq!(
        held(&app),
        Some((0, vec![0])),
        "read tool: the picture taken out"
    );
    app.act(&ctx, Act::Tool(Tool::Select));
    click_page(&mut app, &ctx, (340.0, 90.0), false);
    slow_click_page(&mut app, &ctx, (350.0, 190.0), true);
    assert_eq!(held(&app), Some((0, vec![0, 4])), "the picture added");
    slow_click_page(&mut app, &ctx, (500.0, 40.0), true);
    assert_eq!(held(&app), Some((0, vec![0, 4])), "Shift on nothing");
    slow_click_page(&mut app, &ctx, (350.0, 190.0), true);
    assert_eq!(held(&app), Some((0, vec![0])), "the picture taken out");
    slow_click_page(&mut app, &ctx, (325.0, 275.0), false);
    assert_eq!(held(&app), Some((0, vec![5])), "the group alone");
    slow_click_page(&mut app, &ctx, (500.0, 40.0), false);
    assert_eq!(held(&app), None, "on nothing");
    // A background, covering the page, which a drag doesn't take.
    let st = limarepdf_core::PathStyle {
        fill: Some([0.9, 0.9, 0.9]),
        stroke: None,
        line_width: 1.0,
    };
    let page = [0.0, 0.0, 612.0, 792.0];
    let rect = |p: &mut Pdf| p.add_shape(0, limarepdf_core::Shape::Rect, page, &st);
    assert!(app.tabs[0].edit(&ctx, rect));
    settle(&mut app, &ctx);
    let n = boxes(&app, 0).len();
    slow_click_page(&mut app, &ctx, (500.0, 400.0), false);
    assert_eq!(held(&app), Some((0, vec![n - 1])), "the background");
}

fn press(p: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn click_at(p: egui::Pos2) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(p),
        press(p, true),
        press(p, false),
    ]
}

fn key_with(key: Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Tool `t` chosen as one would: its command, unless it is on already (chosen again, it
/// would turn off).
fn choose(app: &mut App, ctx: &egui::Context, t: Tool) {
    if app.tabs[app.active].ed.tool != t {
        app.act(ctx, Act::Tool(t));
    }
}

/// The comments of the document's annotations.
fn comments(app: &App) -> Vec<String> {
    let annots = app.tabs[0].pdf.annotations();
    annots.into_iter().map(|a| a.contents).collect()
}

/// A note being typed has no buttons: Esc, a click outside it and Ctrl+Enter each keep
/// what was typed, as one undo step; an empty one adds nothing; another tool stays.
#[test]
fn a_note_is_kept_by_esc_a_click_outside_or_ctrl_enter() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    let typing = |app: &App| {
        let id = app.tabs[0].ed.writing_id();
        id.is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
    };
    // Put a note down at (x, y) with the Note tool and type `text` into it.
    let note = |app: &mut App, x: f32, y: f32, text: &str| {
        choose(app, &ctx, Tool::Note);
        window(app, &ctx, 1400.0, click_at(at(x, y)));
        let tree = window(app, &ctx, 1400.0, vec![]);
        assert!(typing(app), "the note doesn't have the keyboard");
        for name in ["Done", "Cancel"] {
            assert!(node(&tree, name).is_none(), "the note has {name}");
        }
        window(app, &ctx, 1400.0, vec![egui::Event::Text(text.into())]);
        assert_eq!(
            app.tabs[0].ed.writing.as_ref().map(|w| w.text.as_str()),
            Some(text)
        );
    };
    let settle = |app: &mut App| {
        for _ in 0..2 {
            window(app, &ctx, 1400.0, vec![]);
        }
    };
    let none = egui::Modifiers::NONE;
    // Esc keeps it; the read tool comes back with it selected; one Undo removes it.
    note(&mut app, 100.0, 100.0, "Walrus");
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Escape, none)]);
    settle(&mut app);
    assert_eq!(comments(&app), ["Walrus"]);
    let ed = &app.tabs[0].ed;
    assert!(ed.writing.is_none() && !ed.pending());
    assert_eq!(ed.tool, Tool::Read);
    assert!(ed.selection.annot().is_some_and(|(page, _)| page == 0));
    app.act(&ctx, Act::Undo);
    assert!(comments(&app).is_empty());
    // A click on the page outside the note keeps it and puts down nothing else; the
    // read tool comes back. Empty, the same click adds nothing and starts no note.
    // Ctrl+Enter keeps the next.
    note(&mut app, 100.0, 100.0, "Seal");
    window(&mut app, &ctx, 1400.0, click_at(at(300.0, 400.0)));
    settle(&mut app);
    assert_eq!(comments(&app), ["Seal"]);
    assert!(app.tabs[0].ed.writing.is_none(), "the click started a note");
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);
    note(&mut app, 100.0, 100.0, "");
    window(&mut app, &ctx, 1400.0, click_at(at(300.0, 400.0)));
    settle(&mut app);
    assert_eq!(comments(&app), ["Seal"]);
    assert!(app.tabs[0].ed.writing.is_none(), "the click started a note");
    assert_eq!(app.tabs[0].ed.tool, Tool::Note);
    note(&mut app, 200.0, 200.0, "Puffin");
    let ctrl_enter = key_with(Key::Enter, egui::Modifiers::COMMAND);
    window(&mut app, &ctx, 1400.0, vec![ctrl_enter]);
    settle(&mut app);
    assert_eq!(comments(&app), ["Seal", "Puffin"]);
    // Ctrl+Z while typing undoes the typing, not the document (its second page stays).
    note(&mut app, 300.0, 300.0, "");
    let ctrl_z = key_with(Key::Z, egui::Modifiers::COMMAND);
    window(&mut app, &ctx, 1400.0, vec![ctrl_z]);
    assert_eq!(app.tabs[0].page_count(), 2);
    assert_eq!(comments(&app).len(), 2);
    // Empty: Esc adds nothing.
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Escape, none)]);
    settle(&mut app);
    assert_eq!(comments(&app).len(), 2);
    assert!(app.tabs[0].ed.writing.is_none());
    // Finished by choosing another tool: the note is kept and that tool stays.
    note(&mut app, 400.0, 400.0, "Krill");
    app.act(&ctx, Act::Tool(Tool::Rect));
    settle(&mut app);
    assert_eq!(comments(&app), ["Seal", "Puffin", "Krill"]);
    assert_eq!(app.tabs[0].ed.tool, Tool::Rect);
}

/// The colour picked in the inspector while a note is typed colours that note, which
/// stays open (clicks in the inspector and in the picker, even over the pages, are not
/// outside it) and gets the keyboard back. The Note tool has no pin.
#[test]
fn the_colour_picked_while_typing_a_note_colours_it() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    let draw = |app: &mut App, events| window(app, &ctx, 1400.0, events);
    let typing = |app: &App| {
        let id = app.tabs[0].ed.writing_id();
        id.is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
    };
    let picker = || egui::Popup::is_any_open(&ctx);
    let open = |app: &App| app.tabs[0].ed.writing.is_some();
    let settle = |app: &mut App| {
        for _ in 0..2 {
            draw(app, vec![]);
        }
    };
    let rect = |b: egui::accesskit::Rect| {
        let (x0, y0, x1, y1) = (b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32);
        egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
    };
    // The inspector's colour button (not the band's text colour, greyed).
    let well = |tree: &egui::accesskit::TreeUpdate| {
        let role = egui::accesskit::Role::ColorWell;
        let mine = |n: &egui::accesskit::Node| n.role() == role && !n.is_disabled();
        let (_, n) = tree.nodes.iter().find(|(_, n)| mine(n)).unwrap();
        rect(n.bounds().unwrap())
    };
    // The document keeps colours rounded.
    let same_color = |a: [f32; 3], b: [f32; 3]| a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.01);
    let pin = "Keep tool active";
    app.act(&ctx, Act::Tool(Tool::TextBox));
    let tree = draw(&mut app, vec![]);
    assert!(node(&tree, pin).is_some(), "no pin on the text box");
    app.act(&ctx, Act::Tool(Tool::Note));
    let tree = draw(&mut app, vec![]);
    assert!(node(&tree, pin).is_none(), "a pin on the Note tool");
    draw(&mut app, click_at(at(100.0, 100.0)));
    draw(&mut app, vec![]);
    draw(&mut app, vec![egui::Event::Text("Walrus".into())]);
    let tree = draw(&mut app, vec![]);
    let was = app.tabs[0].ed.note_color;
    // The colour button opens the picker; the note stays open.
    draw(&mut app, click_at(well(&tree).center()));
    let tree = draw(&mut app, vec![]);
    assert!(picker(), "no colour picker");
    assert!(open(&app), "the colour button closed the note");
    // A click in the picker's colour square, over the page view, changes the colour.
    let square = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == egui::accesskit::Role::Unknown && n.label().is_none())
        .filter_map(|(_, n)| n.bounds().map(rect))
        .find(|r| (r.width() - r.height()).abs() < 1.0 && r.width() > 100.0)
        .expect("the colour square");
    let page = egui::Rect::from_min_max(at(0.0, 0.0), at(612.0, 792.0));
    let p = square.left_top() + square.size() * 0.2;
    assert!(page.contains(p), "the square isn't over the page");
    draw(&mut app, click_at(p));
    draw(&mut app, vec![]);
    let picked = app.tabs[0].ed.note_color;
    assert!(!same_color(picked, was), "the colour didn't change");
    assert!(open(&app), "the picker closed the note");
    // Esc closes the picker only; the note gets the keyboard back for more typing.
    draw(&mut app, vec![key_with(Key::Escape, egui::Modifiers::NONE)]);
    settle(&mut app);
    assert!(!picker());
    assert!(open(&app), "Esc in the picker closed the note");
    assert!(typing(&app), "the note didn't get the keyboard back");
    draw(&mut app, vec![egui::Event::Text(" pod".into())]);
    // A click on the page that only closes the picker keeps the note open too.
    let tree = draw(&mut app, vec![]);
    draw(&mut app, click_at(well(&tree).center()));
    draw(&mut app, vec![]);
    assert!(picker(), "no colour picker");
    draw(&mut app, click_at(at(300.0, 400.0)));
    settle(&mut app);
    assert!(!picker());
    assert!(comments(&app).is_empty(), "the note was added");
    assert!(open(&app), "closing the picker closed the note");
    // The note is added in the colour picked.
    draw(&mut app, click_at(at(300.0, 400.0)));
    settle(&mut app);
    let annots = app.tabs[0].pdf.annotations();
    assert_eq!(comments(&app), ["Walrus pod"]);
    let color = annots[0].color.expect("the note's colour");
    assert!(same_color(color, picked), "{color:?} isn't {picked:?}");
    assert!(app.tabs[0].ed.writing.is_none(), "the click started a note");
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);
}

/// Esc keeps a text box being typed and an existing note's changed comment; a text box
/// finished by choosing another tool leaves that tool on.
#[test]
fn esc_keeps_a_text_box_and_a_changed_note() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    let none = egui::Modifiers::NONE;
    // Put a text box down at (x, y) (a click gives the default size) and type `text`
    // into it.
    let text_box = |app: &mut App, x: f32, y: f32, text: &str| {
        choose(app, &ctx, Tool::TextBox);
        window(app, &ctx, 1400.0, click_at(at(x, y)));
        window(app, &ctx, 1400.0, vec![]);
        let id = app.tabs[0].ed.writing_id().expect("the box");
        assert!(ctx.memory(|m| m.has_focus(id)), "the box has no keyboard");
        window(app, &ctx, 1400.0, vec![egui::Event::Text(text.into())]);
    };
    let settle = |app: &mut App| {
        for _ in 0..2 {
            window(app, &ctx, 1400.0, vec![]);
        }
    };
    text_box(&mut app, 100.0, 100.0, "Walrus");
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Escape, none)]);
    settle(&mut app);
    assert_eq!(comments(&app), ["Walrus"]);
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);
    // Empty: nothing.
    text_box(&mut app, 100.0, 300.0, "");
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Escape, none)]);
    settle(&mut app);
    assert_eq!(comments(&app), ["Walrus"]);
    // Another tool chosen: the box is kept and the tool stays.
    text_box(&mut app, 100.0, 200.0, "Seal");
    app.act(&ctx, Act::Tool(Tool::Rect));
    settle(&mut app);
    assert_eq!(comments(&app), ["Walrus", "Seal"]);
    assert_eq!(app.tabs[0].ed.tool, Tool::Rect);
    // An existing note opened for typing: Esc keeps the change, in one step.
    let mut app = typing_in_a_note(&ctx, "Walrus typed");
    app.tabs[0].ed.escape();
    app.tabs[0].apply_actions(&ctx);
    assert_eq!(comments(&app), ["Walrus typed"]);
    app.act(&ctx, Act::Undo);
    assert_eq!(comments(&app), ["Old text"]);
}

/// BUG-24: a text box is set in Helvetica, or its embedded face, so what neither has
/// isn't typed, with a note at the caret: on the page, in the inspector's Text box and
/// in Fill and sign's Text. It was saved as `?` before.
#[test]
fn text_boxes_refuse_at_the_caret_what_they_cant_write() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    let none = egui::Modifiers::NONE;
    let sequence = "LimarePDF can't add this emoji yet: flags, skin tones, keycaps and joined \
                        emoji aren't supported";
    let noted = |tree: &egui::accesskit::TreeUpdate, note: &str| {
        tree.nodes.iter().any(|(_, n)| n.value() == Some(note))
    };
    let typed = |app: &mut App, text: &str| {
        window(app, &ctx, 1400.0, vec![egui::Event::Text(text.into())]);
        window(app, &ctx, 1400.0, vec![])
    };
    // On the page.
    app.act(&ctx, Act::Tool(Tool::TextBox));
    window(&mut app, &ctx, 1400.0, click_at(at(100.0, 100.0)));
    window(&mut app, &ctx, 1400.0, vec![]);
    // A character no font has (a noncharacter).
    let tree = typed(&mut app, "Walrus\u{2FFFE}");
    assert!(noted(&tree, page_text::REFUSED), "no note at the caret");
    let tree = typed(&mut app, "👍🏽");
    assert!(noted(&tree, sequence), "no note for the sequence");
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Escape, none)]);
    for _ in 0..2 {
        window(&mut app, &ctx, 1400.0, vec![]);
    }
    assert_eq!(comments(&app), ["Walrus"]);

    // In the inspector, with the text box selected.
    app.act(&ctx, Act::Tool(Tool::Select));
    let t = &mut app.tabs[0];
    let id = t.pdf.annotations()[0].id;
    t.ed.annots(&t.pdf, 0);
    t.ed.selection = Selection::one_annot(0, id);
    click_named(&mut app, &ctx, "Text");
    let tree = typed(&mut app, "\u{2FFFE}");
    assert!(noted(&tree, page_text::REFUSED), "no note in the inspector");
    typed(&mut app, " ate fish");
    app.tabs[0].ed.keep(crate::editor::Typed::Comment);
    app.tabs[0].apply_actions(&ctx);
    assert_eq!(comments(&app), ["Walrus ate fish"]);

    // Fill and sign's text.
    app.act(&ctx, Act::Tool(Tool::Sign));
    click_named(&mut app, &ctx, "Text to place");
    let tree = typed(&mut app, "Seal\u{2FFFE}");
    assert!(noted(&tree, page_text::REFUSED), "no note in Fill and sign");
    assert_eq!(app.tabs[0].ed.sign.text, "Seal");
    // Alike when pasted with the middle button (X11 and Wayland's PRIMARY selection,
    // since egui 0.37), past the end of the text.
    let p = middle(&tree, "Text to place");
    let paste = egui::Event::MiddleClickPaste {
        pos: p,
        text: "\u{2FFFE} ate".into(),
    };
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::PointerMoved(p), paste],
    );
    window(&mut app, &ctx, 1400.0, vec![]);
    assert_eq!(app.tabs[0].ed.sign.text, "Seal ate");
}

/// Tab in the inspector's multi-line Text box moves on to the next control, as in every
/// other field, and keeps what was typed; it types no tab (PB-20).
#[test]
fn tab_leaves_the_inspector_s_text_box() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let none = egui::Modifiers::NONE;
    app.act(&ctx, Act::Tool(Tool::TextBox));
    window(
        &mut app,
        &ctx,
        1400.0,
        click_at(min + egui::vec2(100.0, 100.0) * k),
    );
    window(&mut app, &ctx, 1400.0, vec![]);
    window(
        &mut app,
        &ctx,
        1400.0,
        vec![egui::Event::Text("Walrus".into())],
    );
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Escape, none)]);
    settle(&mut app, &ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    let t = &mut app.tabs[0];
    let id = t.pdf.annotations()[0].id;
    t.ed.annots(&t.pdf, 0);
    t.ed.selection = Selection::one_annot(0, id);
    click_named(&mut app, &ctx, "Text");
    // A click moves egui's clock on: the typist's starts after it.
    let ty = Typist::new(&ctx);
    ty.frame(&mut app, vec![egui::Event::Text(" ate fish".into())]);
    ty.key(&mut app, Key::Tab, none);
    let tree = ty.pause(&mut app);
    assert_eq!(focused_text(&tree), None, "still typing in a box");
    assert_eq!(comments(&app), ["Walrus ate fish"]);
}

/// BUG-39: a text box another app wrote in Chinese can't be drawn again in Helvetica, so
/// a new colour or size is refused with the reason, and the document stays as it was.
#[test]
fn another_apps_text_box_refuses_a_new_look_with_the_reason() {
    use lopdf::{dictionary, Object, StringFormat};
    let ctx = egui::Context::default();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let page = pdf.page_ids()[0];
    // Hebrew: no font writes it yet (right to left).
    let utf16: Vec<u8> = [0xFE, 0xFF]
        .into_iter()
        .chain("שלום".encode_utf16().flat_map(u16::to_be_bytes))
        .collect();
    let rect: Vec<Object> = [100, 600, 300, 640].iter().map(|&v| v.into()).collect();
    let id = pdf.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "FreeText", "Rect" => rect, "P" => page,
        "Contents" => Object::String(utf16, StringFormat::Hexadecimal),
        "DA" => Object::string_literal("/Helv 12 Tf 0 g"),
    });
    pdf.doc
        .get_dictionary_mut(page)
        .unwrap()
        .set("Annots", vec![Object::from(id)]);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let a = app.tabs[0].pdf.annotations()[0].clone();
    let state = app.tabs[0].state();
    let why = "LimarePDF can't draw this text box again: it has \"שלום\", in a script \
                   LimarePDF can't write yet (right-to-left writing, and scripts whose letters \
                   join, aren't supported)";
    let red = crate::editor::AnnotEdit {
        color: Some([1.0, 0.0, 0.0]),
        opacity: a.opacity,
        contents: a.contents.clone(),
        text: a.text_style,
        shape: None,
        icon: None,
        arrow: None,
        redaction: None,
    };
    let b = a.bbox;
    let wider = [b[0], b[1], b[2] + 50.0, b[3]];
    use crate::editor::Action as Change;
    for act in [
        Change::SetAnnot(0, a.id, red),
        Change::MoveAnnot(0, a.id, wider),
    ] {
        app.tabs[0].ed.actions.push(act);
        app.tabs[0].apply_actions(&ctx);
        assert_eq!(app.tabs[0].error.take().as_deref(), Some(why));
        assert!(app.tabs[0].state() == state && !app.tabs[0].dirty);
    }
}

/// The systems whose way of writing keys the tooltips are checked in: Linux and
/// Windows write "Ctrl+B", macOS "⌘B" (the macOS builds failed when tests looked for
/// "Ctrl+" alone).
const KEY_STYLES: [egui::os::OperatingSystem; 2] = [
    egui::os::OperatingSystem::Nix,
    egui::os::OperatingSystem::Mac,
];

/// Ctrl+B or Ctrl+I that can't apply, the family having no such face, says so at the
/// caret instead of doing nothing; the greyed B and I say so on hover, after their names
/// and keys, as the system writes them.
#[test]
fn bold_a_family_lacks_says_so() {
    for os in KEY_STYLES {
        bold_a_family_lacks_says_so_on(os);
    }
}

fn bold_a_family_lacks_says_so_on(os: egui::os::OperatingSystem) {
    let ctx = egui::Context::default();
    ctx.set_os(os);
    ctx.enable_accesskit();
    theme::install(&ctx);
    let serif = crate::font_list::test_family("Source Serif 4");
    let mut app = app_with(&ctx, 1);
    let ty = Typist::new(&ctx);
    let (min, k) = ty.page(&mut app);
    app.act(&ctx, Act::Tool(Tool::Text));
    app.tabs[0].ed.tfont.family = serif;
    ty.click(&mut app, min + egui::vec2(100.0, 200.0) * k);
    ty.text(&mut app, "Walrus");
    let noted = |tree: &egui::accesskit::TreeUpdate, note: &str| {
        tree.nodes
            .iter()
            .any(|(_, n)| n.value().is_some_and(|v| v.contains(note)))
    };
    let tree = ty.key(&mut app, Key::B, CTRL);
    assert!(noted(&tree, "Source Serif 4 has no bold."), "Ctrl+B");
    let tree = ty.key(&mut app, Key::I, CTRL);
    assert!(noted(&tree, "Source Serif 4 has no italic."), "Ctrl+I");
    ty.pause(&mut app);
    for (act, name, face) in [
        (Act::Bold, "Bold", "bold"),
        (Act::Italic, "Italic", "italic"),
    ] {
        let tree = ty.pause(&mut app);
        let p = middle(&tree, name);
        ty.frame(&mut app, vec![egui::Event::PointerMoved(p)]);
        let tree = ty.pause(&mut app);
        let key = actions::key_text(&ctx, &actions::get(act).keys[0]);
        let why = format!("Not available now. Source Serif 4 has no {face}.");
        assert!(noted(&tree, &format!("{name} ({key})")), "{name}, {os:?}");
        assert!(noted(&tree, &why), "{name} on hover, {os:?}");
    }
    assert!(
        app.tabs[0].ed.adding.is_some(),
        "the hover ended the typing"
    );
}

/// The commands say what is in use: the Edit band's Select menu ticks the tool, and Edit
/// text is pressed while the Text tool chosen with it is on (not Insert > Text's alone,
/// the user's finding on NEW-15's stage 3). With a form field holding the keyboard the
/// inspector is headed "Form field", as it shows the field's rows (#230; PB-42 and D-14
/// kept "Document" over the document's), and the words selected before it are let go,
/// so the band and Ctrl+B act on one thing.
#[test]
fn the_commands_and_inspector_say_what_is_in_use() {
    use egui::accesskit::{Role, Toggled};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    typing_doc(&mut app, &ctx);
    let ty = Typist::new(&ctx);
    let toggled = |tree: &egui::accesskit::TreeUpdate, name: &str, role: Role| {
        let (_, n) = (tree.nodes.iter())
            .find(|(_, n)| n.label() == Some(name) && n.role() == role)
            .unwrap_or_else(|| panic!("{name}"));
        n.toggled() == Some(Toggled::True)
    };
    for tool in [Tool::Read, Tool::Select] {
        app.act(&ctx, Act::Tool(tool));
        let tree = ty.pause(&mut app);
        ty.click(&mut app, middle(&tree, "Select"));
        let tree = ty.pause(&mut app);
        let read = toggled(&tree, "Read and select text", Role::RadioButton);
        let select = toggled(&tree, "Select, move and resize objects", Role::RadioButton);
        assert_eq!((read, select), (tool == Tool::Read, tool == Tool::Select));
        ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    }
    app.act(&ctx, Act::Tool(Tool::Text));
    let tree = ty.pause(&mut app);
    let edit_text = toggled(&tree, "Edit text", Role::Button);
    assert!(!edit_text, "Edit text pressed for Insert > Text");
    app.act(&ctx, Act::EditObjectText);
    let tree = ty.pause(&mut app);
    let edit_text = toggled(&tree, "Edit text", Role::Button);
    assert!(edit_text, "Edit text isn't pressed");
    // Words selected, then a form field clicked.
    app.act(&ctx, Act::Tool(Tool::Read));
    app.tabs[0].ed.selection = Selection::word((0, 0));
    ty.pause(&mut app);
    ty.click_field(&mut app, "name", 0);
    assert!(
        app.tabs[0].ed.selection.words().is_none(),
        "the words are still selected"
    );
    assert!(
        app.tabs[0].ed.form.focused_field().is_some(),
        "no field has the keyboard"
    );
    assert_eq!(inspector::title(&app.tabs[0]), "Form field");
}

/// Ctrl+V with nothing being typed and no words to type over says where to click,
/// instead of doing nothing; the document is unchanged.
#[test]
fn paste_with_nowhere_to_paste_says_where_to_click() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    lines_tab(&mut app, &ctx, 400.0, &paragraph(72.0, 100.0, 3, 1, false));
    settled_at(&mut app, &ctx, 1400.0);
    let revision = app.tabs[0].revision;
    let paste = vec![egui::Event::Paste("seal".into())];
    window(&mut app, &ctx, 1400.0, paste);
    let said = toast(&app).expect("nothing said");
    assert!(said.contains("Add text"), "{said}");
    assert_eq!(app.tabs[0].revision, revision);
}

/// Greyed commands in the commands row and the band say why on hover, after their
/// names and keys, as the system writes them.
#[test]
fn greyed_buttons_say_why_on_hover() {
    for os in KEY_STYLES {
        greyed_buttons_say_why_on_hover_on(os);
    }
}

fn greyed_buttons_say_why_on_hover_on(os: egui::os::OperatingSystem) {
    let ctx = egui::Context::default();
    ctx.set_os(os);
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    lines_tab(&mut app, &ctx, 400.0, &paragraph(72.0, 100.0, 3, 1, false));
    let ty = Typist::new(&ctx);
    let says = |tree: &egui::accesskit::TreeUpdate, s: &str| {
        tree.nodes
            .iter()
            .any(|(_, n)| n.value().is_some_and(|v| v.contains(s)))
    };
    let greyed = [
        (Act::Undo, "Undo", "Nothing to undo."),
        (Act::Cut, "Cut", "Select some text first."),
    ];
    for (act, name, why) in greyed {
        let tree = ty.pause(&mut app);
        let (r, _) = node(&tree, name).expect(name);
        ty.frame(&mut app, vec![egui::Event::PointerMoved(r.center())]);
        let tree = ty.pause(&mut app);
        let key = actions::key_text(&ctx, &actions::get(act).keys[0]);
        let tip = format!("{name} ({key})");
        assert!(says(&tree, &tip), "{name}'s tooltip, {os:?}");
        assert!(says(&tree, why), "{name}: no reason, {os:?}");
    }
}

/// BUG-24: new text in an installed font with outline emoji takes single emoji; one the
/// font draws only in colour, and emoji sequences, aren't typed, each with its note.
#[test]
fn single_emoji_are_typed_in_an_installed_font_that_has_them() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let emoji = crate::font_list::test_family("Limare Emoji Test");
    let mut app = app_with(&ctx, 1);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    app.act(&ctx, Act::Tool(Tool::Text));
    app.tabs[0].ed.tfont.family = emoji;
    window(&mut app, &ctx, 1400.0, click_at(at(100.0, 200.0)));
    settled_at(&mut app, &ctx, 1400.0);
    let noted = |tree: &egui::accesskit::TreeUpdate, note: &str| {
        tree.nodes.iter().any(|(_, n)| n.value() == Some(note))
    };
    let typed = |app: &mut App, text: &str| {
        window(app, &ctx, 1400.0, vec![egui::Event::Text(text.into())]);
        window(app, &ctx, 1400.0, vec![])
    };
    typed(&mut app, "Walrus 😀");
    let tree = typed(&mut app, "👍🏽");
    let sequence = "LimarePDF can't add this emoji yet: flags, skin tones, keycaps and joined \
                        emoji aren't supported";
    assert!(noted(&tree, sequence), "no note for the sequence");
    window(&mut app, &ctx, 1400.0, click_at(at(300.0, 400.0)));
    settled_at(&mut app, &ctx, 1400.0);
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    let lines: Vec<String> = objs.into_iter().filter_map(|o| o.text).collect();
    assert_eq!(lines, ["Walrus 😀"]);
}

/// The names of the controls Tab reaches in turn, from the window's first one, `n`
/// presses.
fn tab_walk(app: &mut App, ctx: &egui::Context, width: f32, n: usize) -> Vec<String> {
    focusable(app, ctx, width);
    let tab = egui::Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let mut reached = Vec::new();
    for _ in 0..n {
        let tree = window(app, ctx, width, vec![tab.clone()]);
        let focus = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
        if let Some(name) = focus.and_then(|(_, n)| n.label()) {
            reached.push(name.to_string());
        }
    }
    reached
}

/// A dialog's fields are named, and Tab goes through them and then its buttons in the
/// order they are shown.
#[test]
fn tab_goes_through_dialogs_in_reading_order() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let footer = |action: &'static str| {
        let pair = [action, "Cancel"];
        if dlg::ACTION_FIRST {
            pair
        } else {
            [pair[1], pair[0]]
        }
    };
    let printer = print::Printer {
        name: "limarepdf-test-no-such-printer".into(),
        default: true,
    };
    let print = dlg::Print::with_papers(vec![printer], "test.pdf".into());
    app.dialog = Dialog::Print(app.asked(), Box::new(print));
    // Scale, Layout and Advanced are folded under their titles, which say what is chosen.
    let mut want = vec![
        "Printer",
        "All pages",
        "Page range",
        "Copies",
        "Print on",
        "Paper size",
        "Orientation",
        "Scale: Shrink oversized pages",
        "Layout: 1 page per sheet",
    ];
    if !cfg!(windows) {
        want.push("Advanced");
    }
    want.extend(footer("Print"));
    assert_eq!(tab_walk(&mut app, &ctx, 1200.0, want.len()), want);
    // With Page range chosen, its pages after it, from the start again.
    if let Dialog::Print(_, s) = &mut app.dialog {
        s.all = false;
    }
    if let Some(id) = ctx.memory(|m| m.focused()) {
        ctx.memory_mut(|m| m.surrender_focus(id));
    }
    want.insert(3, "Pages to print");
    assert_eq!(tab_walk(&mut app, &ctx, 1200.0, want.len()), want);
    // Each open: its controls after its title (Page order and Borders around pages greyed
    // with one page a sheet), Print as image but on Windows.
    if let Dialog::Print(_, s) = &mut app.dialog {
        s.folds = dlg::Folds {
            scale: true,
            layout: true,
            advanced: true,
        };
    }
    if let Some(id) = ctx.memory(|m| m.focused()) {
        ctx.memory_mut(|m| m.surrender_focus(id));
    }
    let at = want
        .iter()
        .position(|&n| n == "Layout: 1 page per sheet")
        .unwrap();
    want.insert(at, "Scale");
    want.splice(at + 2..at + 2, ["Print as a booklet", "Pages per sheet"]);
    if !cfg!(windows) {
        let at = want.iter().position(|&n| n == "Advanced").unwrap();
        want.insert(at + 1, "Print as image");
    }
    assert_eq!(tab_walk(&mut app, &ctx, 1200.0, want.len()), want);

    app.dialog = Dialog::None;
    app.act(&ctx, Act::CreateSign(limarepdf_core::SignRole::Signature));
    let mut want = vec![
        "Draw",
        "Type",
        "Image",
        "Drawing area: sign with the mouse or a pen",
        "Black ink",
        "Blue ink",
        "Save for next time",
    ];
    want.extend(footer("Use signature"));
    assert_eq!(tab_walk(&mut app, &ctx, 1200.0, want.len()), want);
}

/// Draws the dialog open in `app` on a screen `size` points big, at `scale` pixels per
/// point, with `events`; returns its widgets.
fn dialog_frame(
    app: &mut App,
    ctx: &egui::Context,
    size: egui::Vec2,
    scale: f32,
    events: Vec<egui::Event>,
) -> egui::accesskit::TreeUpdate {
    let mut raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    raw.viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .native_pixels_per_point = Some(scale);
    let mut out = ctx.run_ui(raw, |ui| app.dialogs(ui.ctx()));
    out.textures_delta.clear();
    out.platform_output
        .accesskit_update
        .expect("the dialog's widgets")
}

/// The version of a small file, for questions that show one.
fn some_version() -> disk::Version {
    let p = std::env::temp_dir().join(format!("limarepdf-app-{}-v", std::process::id()));
    std::fs::write(&p, "v").unwrap();
    let v = disk::version(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    v
}

/// The `i`th of the app's questions and messages, with long texts where they can come
/// from the document or the system: its title, the buttons it shows, and the dialog.
fn question(app: &App, long: &str, i: usize) -> Option<(String, Vec<&'static str>, Dialog)> {
    let two = |yes| vec![yes, "Cancel"];
    let printer = || print::Printer {
        name: format!("printer-{long}"),
        default: true,
    };
    let q = match i {
        0 => (
            "Couldn't save".into(),
            vec!["OK", "Copy"],
            Dialog::Message(
                "Couldn't save".into(),
                format!("The folder /home/sam/{long} can't be written to. {long}"),
            ),
        ),
        1 => (
            "Save changes?".into(),
            vec!["Save", "Discard", "Cancel"],
            Dialog::ConfirmClose(app.asked(), false),
        ),
        2 => (
            "Quit with unsaved changes?".into(),
            vec!["Review…", "Discard all", "Cancel"],
            Dialog::ConfirmQuit,
        ),
        3 => (
            "Replace files?".into(),
            two("Replace"),
            Dialog::ConfirmReplace(
                app.asked(),
                Replacing::Images(ImageExport {
                    pages: vec![0, 1],
                    dpi: 150.0,
                    format: ImageFormat::Png,
                    dir: PathBuf::from(format!("/home/sam/{long}")),
                    stem: long.into(),
                }),
                2,
            ),
        ),
        4 => (
            "Flatten form?".into(),
            two("Flatten form"),
            Dialog::ConfirmFlatten(app.asked()),
        ),
        5 => (
            "Flatten annotations?".into(),
            two("Flatten annotations"),
            Dialog::ConfirmFlattenAnnots(app.asked()),
        ),
        6 => (
            "Break the signatures?".into(),
            vec!["Details", "Save as…", "Save anyway", "Cancel"],
            Dialog::ConfirmSaveSigned(app.asked(), false, long.into()),
        ),
        7 => (
            "Replace the damaged original?".into(),
            vec!["Save as…", "Replace original", "Cancel"],
            Dialog::ConfirmSaveRepaired(app.asked()),
        ),
        8 => (
            "Save changes the signers didn't allow?".into(),
            vec!["Details", "Save as…", "Save anyway", "Cancel"],
            Dialog::ConfirmSaveDisallowed(Box::new(SaveDisallowed {
                as_new: false,
                asked: app.asked(),
                bytes: Vec::new(),
                disallowed: limarepdf_core::DisallowedChanges {
                    signers: vec![(format!("\"{long}\""), vec![long.into(); 3])],
                },
            })),
        ),
        9 => (
            "Apply 3 redactions?".into(),
            two("Apply redactions"),
            Dialog::ConfirmApplyRedactions(app.asked(), 3),
        ),
        10 => (
            "Finish signing?".into(),
            two("Finish signing"),
            Dialog::ConfirmFinishSigning(app.asked(), 2),
        ),
        11 => (
            "Remove hidden information".into(),
            two("Remove"),
            Dialog::RemoveHidden(
                app.asked(),
                dlg::RemoveHidden {
                    kinds: limarepdf_core::Hidden::ALL
                        .iter()
                        .map(|&h| (h, 2, true))
                        .collect(),
                },
            ),
        ),
        12 => (
            "Save without applying the redactions?".into(),
            two("Save with marks"),
            Dialog::ConfirmSaveMarks(app.asked(), false, 2),
        ),
        13 => (
            "Print".into(),
            two("Print"),
            Dialog::Print(
                app.asked(),
                Box::new(dlg::Print::with_papers(vec![printer()], "test.pdf".into())),
            ),
        ),
        14 => (
            "Print without these fields?".into(),
            two("Print anyway"),
            Dialog::ConfirmPrintFields(Box::new(PrintFields {
                asked: app.asked(),
                fields: (0..30).map(|i| format!("Field {i} {long}")).collect(),
                pages: vec![0],
                opts: print::PrintOptions {
                    printer: Some(printer().name),
                    copies: 1,
                    sides: print::Sides::One,
                    as_image: false,
                    title: "test".into(),
                    ..Default::default()
                },
            })),
        ),
        15 => (
            "Save selected text".into(),
            two("Save…"),
            Dialog::SaveSelection(app.asked(), dlg::Layout::Original),
        ),
        16 => (
            "Open link?".into(),
            two("Open link"),
            Dialog::OpenLink(format!("https://example.com/{long}")),
        ),
        17 => (
            "Your name for comments".into(),
            two("Save"),
            Dialog::CommentName(long.into()),
        ),
        18 => (
            "About LimarePDF".into(),
            vec!["Close"],
            Dialog::About(about::Page::Main),
        ),
        19 => (
            "Recovery copy left over".into(),
            vec!["OK", "Show file"],
            Dialog::FileMessage {
                title: "Recovery copy left over".into(),
                text: format!("A copy in /home/sam/{long} couldn't be removed. {long}"),
                file: PathBuf::from(format!("/home/sam/{long}")),
            },
        ),
        20 => (
            "Break the signatures?".into(),
            vec!["Details", "Sign anyway", "Cancel"],
            Dialog::ConfirmSignRecovered(app.asked()),
        ),
        21 => (
            "Password required".into(),
            two("Open"),
            Dialog::Password(
                dlg::Password {
                    path: PathBuf::from(format!("/home/sam/{long}.pdf")),
                    input: String::new(),
                    error: Some(format!("That isn't the password. {long}")),
                },
                Unlock::Tab(None, None),
            ),
        ),
        22 => (
            "Replace files?".into(),
            two("Replace"),
            Dialog::ConfirmReplace(
                app.asked(),
                Replacing::Split(SplitFiles {
                    by: SplitBy::Bookmarks(1),
                    dir: PathBuf::from(format!("/home/sam/{long}")),
                    stem: long.into(),
                }),
                12,
            ),
        ),
        23 => (
            "Replace the changed file?".into(),
            vec!["Save as…", "Replace", "Cancel"],
            Dialog::ConfirmStale(app.asked(), Box::new(some_version())),
        ),
        24 => (
            "Reload without your changes?".into(),
            two("Discard and reload"),
            Dialog::ConfirmReload(app.asked()),
        ),
        25 => (
            "Password required".into(),
            vec!["Add pages", "Skip this file", "Cancel"],
            Dialog::Password(
                dlg::Password {
                    path: PathBuf::from(format!("/home/sam/{long}.pdf")),
                    input: String::new(),
                    error: Some(format!("That isn't the password. {long}")),
                },
                Unlock::Append(Box::new(Appending {
                    tab: app.tabs[0].id,
                    to: PagesGo::End,
                    files: vec![PathBuf::from(format!("/home/sam/{long}.pdf"))],
                    read: Vec::new(),
                })),
            ),
        ),
        // Print looking for the printers (Print shown, not yet enabled), unable to list
        // them, and finding none (BUG-11).
        26 => (
            "Print".into(),
            vec!["Cancel"],
            Dialog::Print(
                app.asked(),
                Box::new(dlg::Print::looking(1, "test.pdf".into())),
            ),
        ),
        27 => {
            let mut print = dlg::Print::looking(1, "test.pdf".into());
            print.found(Err(format!("lpstat: {long}")), None);
            let print = Dialog::Print(app.asked(), Box::new(print));
            ("Print".into(), two("Try again"), print)
        }
        28 => (
            "Print".into(),
            two("Try again"),
            Dialog::Print(
                app.asked(),
                Box::new(dlg::Print::new(Vec::new(), "test.pdf".into())),
            ),
        ),
        // Quitting, about one document (ENH-01).
        29 => (
            "Save changes?".into(),
            vec!["Save", "Discard", "Cancel"],
            Dialog::ConfirmClose(app.asked(), true),
        ),
        // Appending files with form fields (BUG-19).
        30 => (
            "Add pages with form fields?".into(),
            two("Add pages"),
            Dialog::ConfirmAppendForms(Box::new(AppendForms {
                asked: app.asked(),
                to: PagesGo::End,
                docs: Vec::new(),
                names: vec![format!("{long}.pdf"), "form.pdf".into()],
                protected: false,
                cut_from: None,
            })),
        ),
        // Replace all's review (NEW-04b), its query and replacement the user's.
        31 => (
            "Replace all".into(),
            vec!["Replace all", "Replace where it fits", "Cancel"],
            Dialog::ConfirmReplaceAll(Box::new(ReplacingAll {
                asked: app.asked(),
                review: dlg::ReplaceReview {
                    query: long.into(),
                    with: format!("{long} {long}"),
                    replaced: 1000,
                    pages: 300,
                    over: 12,
                    over_pages: "pages 3, 7, 12, 40, 41, 42, 77, 100 and 4 more".into(),
                    other_font: 40,
                    left: vec![
                        (5, "are invisible recognised text"),
                        (2, "run across paragraphs"),
                    ],
                    fits: true,
                },
                prepared: None,
            })),
        ),
        // Insert link over words, and Edit link for another app's link (ENH-17).
        32 => (
            "Insert link".into(),
            two("Insert link"),
            Dialog::Link(
                app.asked(),
                Box::new(dlg::LinkAsk {
                    form: dlg::LinkForm {
                        web: format!("example.com/{long}"),
                        ..dlg::LinkForm::new(3, 0, true)
                    },
                    areas: vec![(0, vec![[72.0, 90.0, 300.0, 110.0]])],
                    editing: None,
                    was: None,
                }),
            ),
        ),
        33 => (
            "Edit link".into(),
            vec!["Save link", "Remove link", "Cancel"],
            Dialog::Link(
                app.asked(),
                Box::new(dlg::LinkAsk {
                    form: dlg::LinkForm {
                        to: dlg::LinkTo::Email,
                        email: format!("{long}@example.com"),
                        ..dlg::LinkForm::new(3, 0, false)
                    },
                    areas: Vec::new(),
                    editing: Some((0, limarepdf_core::LinkId::Object((1, 0)))),
                    was: Some(format!("Opens another file: {long}.pdf")),
                }),
            ),
        ),
        34 => (
            "Reduce file size".into(),
            two("Reduce"),
            Dialog::ReduceSize(
                app.asked(),
                Box::new(dlg::Reduce {
                    quality: limarepdf_core::PictureQuality::Web,
                    delete_cropped: true,
                    all: false,
                    selected: vec![0, 1],
                    pages: 3,
                    estimate: crate::reduce_size::Estimate::spawn(
                        &egui::Context::default(),
                        app.tabs[app.active].pdf.clone(),
                    ),
                }),
            ),
        ),
        35 => (
            "Settings".into(),
            vec!["Close"],
            Dialog::Settings(Box::new(dlg::Prefs {
                name: long.into(),
                folder: Some(PathBuf::from(format!("/home/sam/{long}"))),
                ..app.prefs(&egui::Context::default())
            })),
        ),
        36 => (
            "Permissions password required".into(),
            two("Continue"),
            Dialog::PermissionsPassword(Box::new(PermissionsAsk {
                asked: app.asked(),
                form: dlg::PermissionsPassword {
                    why: format!("The document's security settings don't allow {long}."),
                    input: String::new(),
                    error: Some(format!("That isn't its permissions password. {long}")),
                },
                place: SignPlace::NewBox {
                    page: 0,
                    rect: [72.0, 72.0, 272.0, 132.0],
                },
                certify: false,
            })),
        ),
        37 => (
            "Copy fields to other pages".into(),
            two("Copy"),
            Dialog::CopyFields(
                app.asked(),
                Box::new(dlg::CopyFields {
                    page: 0,
                    ids: vec![(1, 0)],
                    total: 3,
                    all: false,
                    pages: long.into(),
                    same: true,
                    signature: false,
                    error: Some(format!("There's no page {long}.")),
                }),
            ),
        ),
        38 => (
            "Detect fields".into(),
            two("Detect"),
            Dialog::DetectFields(
                app.asked(),
                Box::new(dlg::DetectFields {
                    page: 0,
                    total: 3,
                    which: dlg::DetectOn::All,
                    pages: long.into(),
                    error: Some(format!("There's no page {long}.")),
                }),
            ),
        ),
        39 => (
            "Open attached file?".into(),
            two("Open"),
            Dialog::OpenAttached(app.asked(), format!("{long}.exe"), (1, 0)),
        ),
        40 => (
            "Import form data".into(),
            two("Choose file…"),
            Dialog::ButtonImport(app.asked(), format!("{long}.fdf")),
        ),
        41 => (
            "Send the form yourself".into(),
            vec!["Save and email", "Copy address", "Cancel"],
            Dialog::ButtonSend(
                app.asked(),
                Box::new(limarepdf_core::Sending {
                    to: format!("mailto:{long}@example.com"),
                    what: limarepdf_core::Sent::Pdf,
                }),
            ),
        ),
        42 => (
            "Redaction codes".into(),
            two("Save"),
            Dialog::RedactionCodes(Box::new(crate::redact_codes::CodesEdit::new(&[
                crate::redact_codes::CodeList {
                    name: long[..crate::redact_codes::MAX_NAME].into(),
                    codes: vec![(long[..crate::redact_codes::MAX_CODE].into(), long.into())],
                },
            ]))),
        ),
        43 => {
            use limarepdf_core::metadata::{Field, Metadata, Value, DC};
            let mut m = Metadata::default();
            m.fields = vec![Field::new(DC, "source", Value::Text(long.into()))];
            let edit = crate::more_metadata::MetaEdit::new(m);
            let more = Dialog::MoreMetadata(app.asked(), Box::new(edit));
            ("More metadata".into(), two("OK"), more)
        }
        // As it opens: once something is typed, Esc keeps it open, so as not to lose it; Add
        // is greyed until a pattern is.
        44 => (
            "Add a pattern".into(),
            vec!["Cancel"],
            Dialog::AddPattern(Box::default()),
        ),
        45 => {
            let labels = (0..8).map(|i| format!("{long} {i}")).collect();
            let choice = dlg::SheetRow::new(format!("{long}.csv"), labels);
            let sheet = limarepdf_core::Sheet::new(limarepdf_core::DataFormat::Csv);
            let ask = SheetRowAsk { choice, sheet };
            let row = Dialog::SheetRow(app.asked(), Box::new(ask));
            ("Import form data".into(), two("Import"), row)
        }
        46 => (
            GATHER_JOB.into(),
            vec!["New sheet…", "Add to a sheet…", "Cancel"],
            Dialog::GatherInto(vec![PathBuf::from(format!("/home/sam/{long}.pdf")); 3]),
        ),
        47 => (
            "Quit now?".into(),
            two("Quit now"),
            Dialog::ConfirmStopTasks(format!("{long} is still running. {long}"), false),
        ),
        _ => return None,
    };
    Some(q)
}

/// G08: a menu open when a dialog opens by a shortcut (Page layout's, here) closes,
/// instead of showing over the dimmed window.
#[test]
fn a_menu_open_behind_closes_when_a_dialog_opens() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let tree = settled_at(&mut app, &ctx, 400.0);
    let (at, _) = node(&tree, "File").expect("the File button");
    let press = |pressed| egui::Event::PointerButton {
        pos: at.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    window(
        &mut app,
        &ctx,
        400.0,
        vec![egui::Event::PointerMoved(at.center()), press(true)],
    );
    window(&mut app, &ctx, 400.0, vec![press(false)]);
    settled_at(&mut app, &ctx, 400.0);
    assert!(egui::Popup::is_any_open(&ctx), "the menu didn't open");
    app.act(&ctx, Act::About);
    settled_at(&mut app, &ctx, 400.0);
    assert!(matches!(app.dialog, Dialog::About(_)));
    assert!(!egui::Popup::is_any_open(&ctx), "the menu stayed open");
}

/// ENH-34: text selected on the page is offered for X11 and Wayland's PRIMARY selection
/// (pasted elsewhere with the middle button) once it settles: not during the drag, and
/// once, not every frame after.
#[test]
fn selected_page_text_is_offered_for_middle_click_paste() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with_parts(&ctx);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let words = app.tabs[0].pdf.page_words(0).unwrap();
    let at = |w: &limarepdf_core::PageWord| {
        let b = w.bbox;
        let mid = egui::vec2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        page.min + mid * (page.width() / 612.0)
    };
    let (first, last) = (at(&words[0]), at(words.last().unwrap()));
    let offered = |app: &mut App, events: Vec<egui::Event>| -> Vec<String> {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, TEST_HEIGHT),
            )),
            events,
            ..Default::default()
        };
        let mut frame = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut frame));
        out.textures_delta.clear();
        let commands = out.platform_output.commands.into_iter();
        commands
            .filter_map(|c| match c {
                egui::OutputCommand::TextSelectionSettled(s) => Some(s),
                _ => None,
            })
            .collect()
    };
    let mut sent = offered(&mut app, vec![egui::Event::PointerMoved(first)]);
    sent.extend(offered(&mut app, vec![press(first, true)]));
    for step in 1..=4 {
        let p = first + (last - first) * step as f32 / 4.0;
        sent.extend(offered(&mut app, vec![egui::Event::PointerMoved(p)]));
    }
    assert!(
        app.tabs[0].ed.selection.words().is_some(),
        "nothing selected"
    );
    assert!(sent.is_empty(), "offered during the drag: {sent:?}");
    sent.extend(offered(&mut app, vec![press(last, false)]));
    for _ in 0..3 {
        sent.extend(offered(&mut app, vec![]));
    }
    let text = app.tabs[0].ed.selected_text().expect("the selected text");
    assert!(text.contains("Walrus") && text.contains("ate"), "{text:?}");
    assert_eq!(sent, [text]);
}

/// The down arrow goes through an open menu's items in order, past those that are off
/// (Show cover page alone, outside facing pages), and round to the first, staying in
/// the menu (egui 0.37 reworked arrow keys in menus). The keyboard moves a frame after
/// the key.
#[test]
fn the_down_arrow_goes_through_a_menu() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    click_named(&mut app, &ctx, "View");
    click_named(&mut app, &ctx, "Theme");
    settled_at(&mut app, &ctx, 1400.0);
    assert!(egui::Popup::is_any_open(&ctx), "the menu didn't open");
    let mut reached = Vec::new();
    for _ in 0..4 {
        let down = key_with(Key::ArrowDown, egui::Modifiers::NONE);
        window(&mut app, &ctx, 1400.0, vec![down]);
        let tree = window(&mut app, &ctx, 1400.0, vec![]);
        let focus = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
        reached.push(focus.and_then(|(_, n)| n.label()).unwrap_or("").to_string());
    }
    assert_eq!(reached, ["System", "Light", "Dark", "System"]);
    assert!(egui::Popup::is_any_open(&ctx), "the menu closed");
}

/// G08: every question and message the app asks, wide, narrow and short, at each scale,
/// with long names and texts: inside the screen with its title and buttons in view and
/// no text past its sides; every control clearly named; Enter as it opens answering
/// nothing (but in a dialog's only field); Tab reaching each button; and Esc closing it
/// without acting.
#[test]
fn every_question_fits_and_is_answered_from_the_keyboard() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let long = "a-name-far-too-long-to-fit-on-one-line-of-a-dialog-".repeat(4);
    app.tabs[0].path = Some(PathBuf::from(format!("/home/sam/{long}.pdf")));
    let state = app.tabs[0].state();
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let rect = |b: egui::accesskit::Rect| {
        egui::Rect::from_min_max(
            egui::pos2(b.x0 as f32, b.y0 as f32),
            egui::pos2(b.x1 as f32, b.y1 as f32),
        )
    };
    let sizes = [
        (1200.0, 800.0),
        (400.0, 800.0),
        (1200.0, 300.0),
        (400.0, 300.0),
    ];
    for i in 0.. {
        let Some((title, _, _)) = question(&app, &long, i) else {
            assert_eq!(i, 48, "a question was left out");
            break;
        };
        for (size, scale) in sizes
            .iter()
            .flat_map(|&s| [1.0, 1.5, 2.0].map(move |k| (egui::Vec2::from(s), k)))
        {
            let at = format!("{title} at {size:?}, scale {scale}");
            let (_, buttons, dialog) = question(&app, &long, i).unwrap();
            if let Some(id) = ctx.memory(|m| m.focused()) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
            // No dialog the frame before, as when one opens.
            dialog_frame(&mut app, &ctx, size, scale, vec![]);
            app.dialog = dialog;
            // Enter in their field answers them, as in Word's Insert Hyperlink.
            let one_field = matches!(
                app.dialog,
                Dialog::Password(..)
                    | Dialog::PermissionsPassword(_)
                    | Dialog::CommentName(_)
                    | Dialog::Link(..)
            );
            // The Enter that opens a dialog answers nothing; once it shows, Enter answers
            // a message or a question (#459, polish.rs's
            // `enter_answers_messages_and_questions`).
            let opening = (!one_field).then(|| key(Key::Enter));
            let mut tree = dialog_frame(&mut app, &ctx, size, scale, Vec::from_iter(opening));
            if !one_field {
                assert!(!matches!(app.dialog, Dialog::None), "{at}: Enter answered");
            }
            for _ in 0..4 {
                tree = dialog_frame(&mut app, &ctx, size, scale, vec![]);
            }
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size).expand(0.5);
            let window = ctx.memory(|m| m.top_modal_layer().and_then(|l| m.area_rect(l.id)));
            let window = window.unwrap_or_else(|| panic!("{at}: no window"));
            assert!(screen.contains_rect(window), "{at}: window {window:?}");
            let inside = window.expand(0.5);
            // Text shown as is: a one-line field scrolls what it holds within itself.
            for (_, n) in &tree.nodes {
                let (Some(text), Some(b)) = (n.value(), n.bounds()) else {
                    continue;
                };
                if n.role() != egui::accesskit::Role::Label {
                    continue;
                }
                let r = rect(b);
                let across = r.left() >= inside.left() && r.right() <= inside.right();
                assert!(across, "{at}: {text:?} at {r:?} past {window:?}");
            }
            let shown = |name: &str| {
                let n = tree
                    .nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(name) || n.value() == Some(name));
                n.and_then(|(_, n)| n.bounds()).map(rect)
            };
            let t = shown(&title).unwrap_or_else(|| panic!("{at}: no title"));
            assert!(inside.contains_rect(t), "{at}: title {t:?}");
            for b in &buttons {
                let r = shown(b).unwrap_or_else(|| panic!("{at}: no {b}"));
                assert!(inside.contains_rect(r), "{at}: {b} at {r:?}");
            }
            assert_eq!(dlg::unclear_names(&tree), [""; 0], "{at}");

            let mut reached = Vec::new();
            // Settings' twenty-odd choices, the timestamp server last (#249), come before
            // its Close.
            let presses = match app.dialog {
                Dialog::Settings(_) => 34,
                _ => buttons.len() + 12,
            };
            for _ in 0..presses {
                let tree = dialog_frame(&mut app, &ctx, size, scale, vec![key(Key::Tab)]);
                let focus = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
                reached.push(focus.and_then(|(_, n)| n.label()).map(str::to_string));
            }
            for b in &buttons {
                let b = Some(b.to_string());
                assert!(reached.contains(&b), "{at}: Tab missed {b:?}");
            }
            // Once on the controls, Tab stays on them, round and round (PB-15).
            let on = reached.iter().skip_while(|r| r.is_none());
            assert!(on.clone().all(Option::is_some), "{at}: {reached:?}");
            // Tab may have opened Details; Esc closes the dialog all the same.
            if let Some(id) = ctx.memory(|m| m.focused()) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
            dialog_frame(&mut app, &ctx, size, scale, vec![key(Key::Escape)]);
            assert!(
                matches!(app.dialog, Dialog::None),
                "{at}: Esc didn't close it"
            );
            assert_eq!(app.tabs.len(), 1, "{at}");
            assert!(
                app.tabs[0].state() == state && !app.quit_ok,
                "{at}: Esc acted"
            );
        }
    }
}

#[test]
fn esc_closes_the_inspector_pop_out_and_focuses_its_button() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    // Narrow enough to fold the inspector into its strip.
    focusable(&mut app, &ctx, 700.0);
    app.popout = true;
    focusable(&mut app, &ctx, 700.0);
    assert!(app.popout);
    let esc = egui::Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    window(&mut app, &ctx, 700.0, vec![esc]);
    assert!(!app.popout);
    let tree = window(&mut app, &ctx, 700.0, vec![]);
    let focus = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
    assert_eq!(
        focus.and_then(|(_, n)| n.label()),
        Some("Options for the selection or the document")
    );
}

/// Docked selection controls take the floating bar's place and stay docked whatever
/// the width, in the panel or, when it folds away, in its strip.
#[test]
fn docked_controls_stay_docked_through_resizing() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    with_notes(&mut app, &ctx);
    let id = app.tabs[0].pdf.annotations()[0].id;
    app.tabs[0].ed.selection = Selection::one_annot(0, id);
    let (dock, float) = (
        Some("Dock controls on the right".to_string()),
        Some("Float controls near selection".to_string()),
    );
    let names = focusable(&mut app, &ctx, 1400.0);
    assert!(names.contains(&dock) && !names.contains(&float));
    app.act(&ctx, Act::ToggleDock);
    for width in [1400.0, 700.0, 1400.0] {
        let names = focusable(&mut app, &ctx, width);
        assert!(
            names.contains(&float) && !names.contains(&dock),
            "at {width}"
        );
    }
    assert!(app.settings.controls_docked);
}

fn message(app: &App) -> (&str, &str) {
    match &app.dialog {
        Dialog::Message(title, text) => (title, text),
        _ => panic!("no message shown"),
    }
}

#[test]
fn a_command_failing_before_any_change_is_only_reported() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 2);
    app.tabs[1].ed.set_tool(Tool::Note);
    let before: Vec<_> = app.tabs.iter().map(Tab::state).collect();
    app.run_command(&ctx, "Rotate", |_, _| panic!("bad page tree"));
    assert!(app.tabs.iter().zip(&before).all(|(t, s)| t.state() == *s));
    assert!(app.tabs.iter().all(|t| t.broken.is_none() && t.dirty));
    assert!(app.tabs[1].ed.tool == Tool::Read);
    let (title, text) = message(&app);
    assert_eq!(title, "Rotate failed");
    assert!(text.contains("bad page tree") && text.ends_with("Nothing was changed."));
}

#[test]
fn a_command_failing_after_a_change_marks_only_its_tab_broken() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 2);
    let other = app.tabs[0].state();
    app.run_command(&ctx, "Crop", |app, ctx| {
        let t = &mut app.tabs[app.active];
        assert!(t.edit(ctx, |p| p.insert_blank(0, 100.0, 100.0)));
        app.dialog = Dialog::ConfirmFlattenAnnots(app.asked());
        panic!("half done");
    });
    let why = app.tabs[1].broken.as_deref().expect("tab marked broken");
    assert!(why.starts_with("Crop failed part way") && why.contains("half done"));
    // The half-built dialog is gone, and the error page says what happened instead.
    assert!(matches!(app.dialog, Dialog::None));
    assert!(app.tabs[0].broken.is_none() && app.tabs[0].state() == other);
    // Save a copy: the document as it is now can still be written and read back.
    let path = std::env::temp_dir().join(format!("limarepdf-app-{}-copy.pdf", std::process::id()));
    app.tabs[1].pdf.save(&path).unwrap();
    let back = Pdf::from_bytes(&std::fs::read(&path).unwrap(), None).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(back.page_count(), 3);
}

#[test]
fn a_command_failing_after_removing_a_tab_leaves_a_valid_app() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 3);
    let first = app.tabs[0].state();
    app.run_command(&ctx, "Close tab", |app, _| {
        app.tabs.remove(app.active);
        panic!("while closing");
    });
    assert_eq!((app.tabs.len(), app.active), (2, 1));
    assert!(app.tabs.iter().all(|t| t.broken.is_none() && t.dirty));
    assert!(app.tabs[0].state() == first);
    assert_eq!(message(&app).0, "Close tab failed");
    // The next command on the active tab works.
    app.run_command(&ctx, "Note", |app, ctx| app.act(ctx, Act::Tool(Tool::Note)));
    assert!(app.tabs[1].ed.tool == Tool::Note);
}

/// Draw the open dialog until its window has settled, then click its button labelled
/// `label`, as a user would.
fn click(app: &mut App, ctx: &egui::Context, label: &str) {
    ctx.enable_accesskit();
    // Dialogs use the app's fonts.
    theme::install(ctx);
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, TEST_HEIGHT),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| app.dialogs(ui.ctx()));
        out.textures_delta.clear();
        out
    };
    for _ in 0..3 {
        frame(app, vec![]);
    }
    let tree = frame(app, vec![])
        .platform_output
        .accesskit_update
        .expect("the dialog's widgets");
    let at = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == egui::accesskit::Role::Button && n.label() == Some(label))
        .and_then(|(_, n)| n.bounds())
        .unwrap_or_else(|| panic!("no {label} button"));
    let pos = egui::pos2(
        ((at.x0 + at.x1) / 2.0) as f32,
        ((at.y0 + at.y1) / 2.0) as f32,
    );
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(app, vec![egui::Event::PointerMoved(pos), press(true)]);
    frame(app, vec![press(false)]);
}

/// Put a comment on page 1 of every tab.
fn with_notes(app: &mut App, ctx: &egui::Context) {
    for t in &mut app.tabs {
        assert!(t.edit(ctx, |p| {
            p.add_note(0, (100.0, 100.0), [1.0, 1.0, 0.0], "Walrus", "Tester")
                .map(drop)
        }));
    }
}

#[test]
fn a_confirmation_never_acts_on_a_tab_opened_meanwhile() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    with_notes(&mut app, &ctx);
    app.act(&ctx, Act::FlattenAnnots);
    assert!(matches!(app.dialog, Dialog::ConfirmFlattenAnnots(..)));
    // A file finishes opening while the question is open, and its tab comes to the
    // front (as clicking another tab does).
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    pdf.add_note(0, (100.0, 100.0), [1.0, 1.0, 0.0], "Opened", "Tester")
        .unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    assert_eq!(app.active, 1);
    let opened = app.tabs[1].state();
    click(&mut app, &ctx, "Flatten annotations");
    assert!(app.tabs[1].state() == opened, "the new tab was flattened");
    assert_eq!(app.tabs[1].pdf.annotations().len(), 1);
    // The question's own document, unchanged, is flattened and comes to the front.
    assert_eq!(app.active, 0);
    assert!(app.tabs[0].pdf.annotations().is_empty());
}

#[test]
fn a_confirmation_for_a_closed_tab_does_nothing() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 2);
    with_notes(&mut app, &ctx);
    app.act(&ctx, Act::FlattenAnnots);
    let other = app.tabs[0].state();
    app.close_tab(1);
    click(&mut app, &ctx, "Flatten annotations");
    assert!(app.tabs[0].state() == other, "another tab was flattened");
    assert!(
        matches!(&app.dialog, Dialog::Message(_, text) if text.contains("was closed")),
        "no message saying why"
    );
}

#[test]
fn printing_asks_first_when_fields_would_print_empty() {
    use lopdf::{dictionary, Object, StringFormat};
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    // A printed text field filled in another app with text LimarePDF can't draw
    // (Hebrew, written right to left), and no drawing of its own.
    assert!(app.tabs[0].edit(&ctx, |p| {
        let mut v = vec![0xFE, 0xFF];
        v.extend("שלום".encode_utf16().flat_map(u16::to_be_bytes));
        let rect: Vec<Object> = [20, 20, 280, 50].map(Object::from).to_vec();
        let w = p.doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "F" => 4,
            "T" => Object::string_literal("Name"), "Rect" => rect,
            "V" => Object::String(v, StringFormat::Hexadecimal),
        });
        let page = p.page_ids()[0];
        p.doc
            .get_dictionary_mut(page)?
            .set("Annots", vec![w.into()]);
        p.doc
            .catalog_mut()?
            .set("AcroForm", dictionary! { "Fields" => vec![w.into()] });
        Ok(())
    }));
    let state = app.tabs[0].state();
    let printer = print::Printer {
        name: "limarepdf-test-no-such-printer".into(),
        default: true,
    };
    let print = dlg::Print::with_papers(vec![printer], "test.pdf".into());
    app.dialog = Dialog::Print(app.asked(), Box::new(print));

    click(&mut app, &ctx, "Print");
    // Nothing sent yet: the question names the field.
    assert!(!app.busy, "a print job started");
    match &app.dialog {
        Dialog::ConfirmPrintFields(q) => assert_eq!(q.fields, ["Name"]),
        _ => panic!("no question asked"),
    }
    click(&mut app, &ctx, "Cancel");
    assert!(matches!(app.dialog, Dialog::None));
    assert!(!app.busy, "a print job started");
    assert!(app.tabs[0].state() == state);
}

#[test]
fn a_confirmation_is_refused_when_its_document_changed() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    with_notes(&mut app, &ctx);
    app.act(&ctx, Act::FlattenAnnots);
    // An edit while the question is open (the dialog doesn't block the page, Undo or
    // the shortcuts).
    let t = &mut app.tabs[0];
    assert!(t.edit(&ctx, |p| p.insert_blank(0, 612.0, 792.0)));
    let state = t.state();
    click(&mut app, &ctx, "Flatten annotations");
    let t = &app.tabs[0];
    assert!(t.state() == state, "flattened after the document changed");
    assert_eq!(t.pdf.annotations().len(), 1);
    assert!(
        matches!(&app.dialog, Dialog::Message(_, text) if text.contains("changed while")),
        "no message saying why"
    );
}

/// Put a square on page `page` (zero-based) whose drawing has no box, so LimarePDF
/// can't place it on the page.
fn unboxed_square(p: &mut Pdf, page: usize) -> limarepdf_core::Result<()> {
    use lopdf::{dictionary, Object, Stream};
    let drawing = Stream::new(
        dictionary! { "Subtype" => "Form" },
        b"0 0 1 rg 0 0 5 5 re f".to_vec(),
    );
    let ap = p.doc.add_object(drawing);
    let rect: Vec<Object> = [20, 20, 120, 70].map(Object::from).to_vec();
    let a = p.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Square", "F" => 4, "Rect" => rect,
        "AP" => dictionary! { "N" => ap },
    });
    let id = p.page_ids()[page];
    let page = p.doc.get_dictionary_mut(id)?;
    let mut annots = match page.get(b"Annots") {
        Ok(a) => a.as_array()?.clone(),
        Err(_) => Vec::new(),
    };
    annots.push(a.into());
    page.set("Annots", annots);
    Ok(())
}

/// H-06: what Flatten annotations can't draw stays, and the notice says how many and
/// on which pages.
#[test]
fn flattening_says_which_annotations_it_left_as_they_were() {
    let cases: [(&[usize], bool, &str); 5] = [
        (&[], true, "Flattened the annotations"),
        (
            &[1],
            true,
            "Flattened the annotations, except 1 that LimarePDF can't draw, on page 2. It \
                 was left as it was.",
        ),
        (
            &[0, 1, 1],
            true,
            "Flattened the annotations, except 3 that LimarePDF can't draw, on pages 1 and \
                 2. They were left as they were.",
        ),
        (
            &[0],
            false,
            "LimarePDF can't draw the annotation on page 1, so it was left as it was. \
                 Nothing was flattened.",
        ),
        (
            &[1, 1],
            false,
            "LimarePDF can't draw the 2 annotations on page 2, so they were left as they \
                 were. Nothing was flattened.",
        ),
    ];
    for (squares, notes, said) in cases {
        let ctx = egui::Context::default();
        let mut app = app_with(&ctx, 1);
        assert!(app.tabs[0].edit(&ctx, |p| {
            squares.iter().try_for_each(|&i| unboxed_square(p, i))
        }));
        if notes {
            with_notes(&mut app, &ctx);
        }
        app.act(&ctx, Act::FlattenAnnots);
        click(&mut app, &ctx, "Flatten annotations");
        let t = &app.tabs[0];
        assert_eq!(t.notice.as_deref(), Some(said));
        assert_eq!(t.pdf.annotations().len(), squares.len(), "{said}");
    }
}

/// Esc answers a question as Cancel, and the app's shortcuts wait while it is open.
#[test]
fn esc_cancels_a_question_and_shortcuts_wait_for_it() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, TEST_HEIGHT),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            app.shortcuts(ui.ctx());
            app.dialogs(ui.ctx());
        });
        out.textures_delta.clear();
    };
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    app.act(&ctx, Act::CloseTab);
    assert!(matches!(app.dialog, Dialog::ConfirmClose(..)));
    for _ in 0..3 {
        frame(&mut app, vec![]);
    }
    frame(&mut app, vec![key(Key::P, CTRL_SHIFT)]);
    assert!(
        app.palette.is_none(),
        "Ctrl+Shift+P opened the palette behind the question"
    );
    frame(&mut app, vec![key(Key::Escape, egui::Modifiers::NONE)]);
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(app.tabs.len(), 1, "Esc closed the tab");
    for _ in 0..2 {
        frame(&mut app, vec![]);
    }
    frame(&mut app, vec![key(Key::P, CTRL_SHIFT)]);
    assert!(
        app.palette.is_some(),
        "shortcuts stayed off after the question"
    );
}

#[test]
fn discarding_changes_closes_the_tab_that_was_asked_about() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 3);
    let ids: Vec<u64> = app.tabs.iter().map(|t| t.id).collect();
    app.tabs[0].dirty = false;
    app.active = 1;
    app.act(&ctx, Act::CloseTab);
    assert!(matches!(app.dialog, Dialog::ConfirmClose(..)));
    // The first tab, with nothing unsaved, is closed while the question is open.
    app.close_tab(0);
    click(&mut app, &ctx, "Discard");
    let left: Vec<u64> = app.tabs.iter().map(|t| t.id).collect();
    assert_eq!(left, [ids[2]], "the wrong tab was closed");
}

/// One tab, saved, with a comment on page 1 open for typing and `typed` typed into it
/// but not yet kept.
fn typing_in_a_note(ctx: &egui::Context, typed: &str) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let id = pdf
        .add_note(0, (100.0, 100.0), [1.0, 1.0, 0.0], "Old text", "Tester")
        .unwrap();
    assert!(app.add_tab(ctx, pdf, None, None, false));
    let t = &mut app.tabs[0];
    t.ed.annots(&t.pdf, 0);
    t.ed.selection = Selection::one_annot(0, id);
    t.ed.write_selected();
    t.ed.writing.as_mut().expect("open for typing").text = typed.into();
    assert!(!t.dirty);
    app
}

#[test]
fn closing_while_typing_a_comment_asks_first() {
    let ctx = egui::Context::default();
    let mut app = typing_in_a_note(&ctx, "Walrus typed");
    app.act(&ctx, Act::CloseTab);
    assert_eq!(app.tabs.len(), 1, "closed, and the typed text lost");
    assert!(matches!(app.dialog, Dialog::ConfirmClose(..)));
    // Cancel: the typing stays open as it was, and the document unchanged.
    let state = app.tabs[0].state();
    app.dialog = Dialog::None;
    let t = &app.tabs[0];
    assert!(t.state() == state && !t.dirty);
    assert_eq!(
        t.ed.writing.as_ref().map(|w| w.text.as_str()),
        Some("Walrus typed")
    );
    app.act(&ctx, Act::Quit);
    assert!(!app.quit_ok, "quit, and the typed text lost");
    assert!(matches!(app.dialog, Dialog::ConfirmClose(_, true)));
    // Discard drops it.
    app.dialog = Dialog::None;
    app.act(&ctx, Act::CloseTab);
    click(&mut app, &ctx, "Discard");
    assert!(app.tabs.is_empty());
}

#[test]
fn a_comment_opened_but_not_changed_is_not_unsaved_work() {
    let ctx = egui::Context::default();
    let mut app = typing_in_a_note(&ctx, "Old text");
    app.act(&ctx, Act::CloseTab);
    assert!(app.tabs.is_empty(), "asked about nothing");
}

#[test]
fn saving_keeps_a_comment_being_typed() {
    let ctx = egui::Context::default();
    let mut app = typing_in_a_note(&ctx, "Walrus typed");
    let path = std::env::temp_dir().join(format!("limarepdf-app-{}-typed.pdf", std::process::id()));
    app.tabs[0].path = Some(path.clone());
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    let back = Pdf::from_bytes(&std::fs::read(&path).unwrap(), None).unwrap();
    let _ = std::fs::remove_file(&path);
    let texts: Vec<String> = back.annotations().into_iter().map(|a| a.contents).collect();
    assert_eq!(texts, ["Walrus typed"]);
    assert!(!app.tabs[0].dirty, "saved, yet marked unsaved");
}

/// The window drawn 1400 points wide with `events` (see [`window`]), and the text drawn
/// on the pages: the previews, in Liberation fonts.
fn drawn_texts(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<String> {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, TEST_HEIGHT),
        )),
        events,
        ..Default::default()
    };
    let mut frame = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut frame));
    out.textures_delta.clear();
    // Only text drawn on the pages, in the fonts of the text written there.
    fn walk(s: &egui::Shape, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => {
                let section = t.galley.job.sections.first();
                if let Some(egui::FontFamily::Name(n)) = section.map(|s| &s.format.font_id.family) {
                    if n.starts_with("Liberation") {
                        out.push(t.galley.text().to_string());
                    }
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut texts = Vec::new();
    for c in &out.shapes {
        walk(&c.shape, &mut texts);
    }
    texts
}

/// The middle of the control called `name`.
fn middle(tree: &egui::accesskit::TreeUpdate, name: &str) -> egui::Pos2 {
    node(tree, name)
        .unwrap_or_else(|| panic!("no {name}"))
        .0
        .center()
}

/// The window settled after a change: a few frames with no input.
fn settle(app: &mut App, ctx: &egui::Context) -> egui::accesskit::TreeUpdate {
    for _ in 0..3 {
        window(app, ctx, 1400.0, vec![]);
    }
    window(app, ctx, 1400.0, vec![])
}

/// The window drawn until Liberation Sans, which Helvetica is drawn in, is in, for a
/// minute at most: typing fonts are read on another thread, Inter standing in until
/// then, which on a busy computer is longer than settling takes (macOS CI after 3a).
fn liberation_in(app: &mut App, ctx: &egui::Context) {
    let want = egui::FontFamily::Name("Liberation Sans".into());
    let helvetica = crate::typing_fonts::Wanted::Standard(FontChoice::default());
    for _ in 0..6000 {
        if crate::typing_fonts::family(ctx, helvetica) == want {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        window(app, ctx, 1400.0, vec![]);
    }
}

/// Document properties apply as typed, with no Apply button: Enter or leaving a field
/// keeps it, one undo step each, and saving keeps what is still being typed.
#[test]
fn properties_are_kept_by_enter_or_leaving_a_field() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let info = limarepdf_core::Info {
        title: Some("Walrus".into()),
        ..Default::default()
    };
    assert!(app.tabs[0].edit(&ctx, |p| p.set_info(&info)));
    app.tabs[0].forms.reveal = Some(inspector::Section::Properties);
    let tree = settle(&mut app, &ctx);
    // Password security is folded, so any Apply would be the properties'.
    let buttons = |tree: &egui::accesskit::TreeUpdate| -> Vec<String> {
        tree.nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::accesskit::Role::Button)
            .filter_map(|(_, n)| n.label().map(str::to_string))
            .collect()
    };
    let shown = buttons(&tree);
    assert!(!shown.iter().any(|b| b == "Apply"), "{shown:?}");
    let field = |tree: &egui::accesskit::TreeUpdate, value: &str| {
        let (_, n) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::accesskit::Role::TextInput && n.value() == Some(value))
            .unwrap_or_else(|| panic!("no field holding {value:?}"));
        let b = n.bounds().unwrap();
        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    };
    let none = egui::Modifiers::NONE;
    let title = |app: &App| app.tabs[0].pdf.info().title;
    // Enter keeps it.
    window(&mut app, &ctx, 1400.0, click_at(field(&tree, "Walrus")));
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::End, none)]);
    let typed = vec![egui::Event::Text(" notes".into())];
    window(&mut app, &ctx, 1400.0, typed);
    assert_eq!(title(&app).as_deref(), Some("Walrus"), "kept before Enter");
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Enter, none)]);
    let tree = settle(&mut app, &ctx);
    assert_eq!(title(&app).as_deref(), Some("Walrus notes"));
    // Leaving the field keeps it: a click on the page.
    let at = field(&tree, "Walrus notes");
    window(&mut app, &ctx, 1400.0, click_at(at));
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::End, none)]);
    window(&mut app, &ctx, 1400.0, vec![egui::Event::Text("!".into())]);
    let tree = settle(&mut app, &ctx);
    window(&mut app, &ctx, 1400.0, click_at(middle(&tree, "Page 1")));
    settle(&mut app, &ctx);
    assert_eq!(title(&app).as_deref(), Some("Walrus notes!"));
    // Typing not yet kept is kept by saving.
    app.tabs[0].ed.selection = Selection::default();
    let tree = settle(&mut app, &ctx);
    let at = field(&tree, "Walrus notes!");
    window(&mut app, &ctx, 1400.0, click_at(at));
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::End, none)]);
    window(&mut app, &ctx, 1400.0, vec![egui::Event::Text("?".into())]);
    settle(&mut app, &ctx);
    assert!(app.tabs[0].typing_in_forms());
    let path = std::env::temp_dir().join(format!("limarepdf-app-{}-props.pdf", std::process::id()));
    app.tabs[0].path = Some(path.clone());
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    let back = Pdf::from_bytes(&std::fs::read(&path).unwrap(), None).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(back.info().title.as_deref(), Some("Walrus notes!?"));
    // One undo step each.
    let t = &mut app.tabs[0];
    for was in ["Walrus notes!", "Walrus notes", "Walrus"] {
        t.undo(&ctx);
        assert_eq!(t.pdf.info().title.as_deref(), Some(was));
    }
}

/// PB-07: in a signed document, text after an undo goes on growing the font this session
/// embedded; the undo's copy of the document doesn't make it look like a signed one.
#[test]
fn undo_in_a_signed_document_keeps_growing_the_sessions_font() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    let t = &mut app.tabs[0];
    // Fonts are grown only when they were made since opening once the document holds a
    // signature dictionary.
    use lopdf::dictionary;
    t.pdf.doc.add_object(dictionary! {
        "Type" => "Sig", "ByteRange" => vec![0.into(), 0.into(), 0.into(), 0.into()],
    });
    let style = limarepdf_core::TextStyle::default();
    let add = |t: &mut Tab, text: &'static str| {
        assert!(t.edit(&ctx, |p| {
            p.add_text_box(0, [20.0, 120.0, 280.0, 160.0], text, &style, "Sam")
                .map(|_| ())
        }));
    };
    add(t, "Съешь");
    add(t, "ещё");
    t.undo(&ctx);
    add(t, "этих");
    let type0 = |o: &lopdf::Object| {
        o.as_dict()
            .is_ok_and(|d| d.get(b"Subtype").and_then(|s| s.as_name()).ok() == Some(b"Type0"))
    };
    assert_eq!(t.pdf.doc.objects.values().filter(|o| type0(o)).count(), 1);
}

/// A watermark is shown on the pages while its section is open, and nothing is written
/// until Add to pages; then changes update it in place. Headers and footers likewise.
#[test]
fn stamps_are_shown_on_the_pages_until_added() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.tabs[0].forms.reveal = Some(inspector::Section::Watermark);
    let tree = settle(&mut app, &ctx);
    liberation_in(&mut app, &ctx);
    // On the page in view, written nowhere: drawn over it while a setting is being
    // changed, its text field having the keyboard (once settled, the page is drawn
    // with it instead, ENH-23).
    let field = app.tabs[0].ed.scope().with(("stamp-text", "Text"));
    ctx.memory_mut(|m| m.request_focus(field));
    window(&mut app, &ctx, 1400.0, vec![]);
    app.tabs[0].forms.wm.opacity = 0.3;
    let texts = drawn_texts(&mut app, &ctx, vec![]);
    assert_eq!(texts, ["DRAFT"]);
    let lines = |app: &App| -> Vec<String> {
        let objs = app.tabs[0].pdf.page_objects(0).unwrap();
        objs.into_iter().filter_map(|o| o.text).collect()
    };
    assert!(lines(&app).is_empty());
    // A character no font has isn't typed, and the note says so.
    ctx.memory_mut(|m| m.request_focus(field));
    window(&mut app, &ctx, 1400.0, vec![]);
    let none = egui::Event::Text("\u{2FFFE}".into());
    window(&mut app, &ctx, 1400.0, vec![none]);
    let typed = window(&mut app, &ctx, 1400.0, vec![]);
    assert!(
        typed
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some(page_text::REFUSED)),
        "no note about the refused character"
    );
    assert_eq!(app.tabs[0].forms.wm.text, "DRAFT");
    let add = middle(&tree, "Add to pages");
    window(&mut app, &ctx, 1400.0, click_at(add));
    let tree = settle(&mut app, &ctx);
    assert_eq!(lines(&app), ["DRAFT"]);
    assert!(node(&tree, "Add another").is_some());
    let texts = drawn_texts(&mut app, &ctx, vec![]);
    assert!(texts.is_empty(), "still previewed: {texts:?}");
    // A change updates it.
    app.tabs[0].forms.wm.text = "COPY".into();
    settle(&mut app, &ctx);
    assert_eq!(lines(&app), ["COPY"]);
    app.tabs[0].undo(&ctx);
    assert_eq!(lines(&app), ["DRAFT"]);
    // Headers and footers, with their tokens filled in for each page.
    app.tabs[0].forms.reveal = Some(inspector::Section::HeaderFooter);
    settle(&mut app, &ctx);
    let scope = app.tabs[0].ed.scope();
    let footer = scope.with(("stamp-text", "Footer, centre"));
    ctx.memory_mut(|m| m.request_focus(footer));
    window(&mut app, &ctx, 1400.0, vec![]);
    app.tabs[0].forms.hf.size = 11.0;
    assert_eq!(drawn_texts(&mut app, &ctx, vec![]), ["Page 1 of 2"]);
    assert_eq!(lines(&app), ["DRAFT"]);
}

/// While the Crop section is open the pages are drawn whole with the crop box on them;
/// dragging its top edge crops the pages, one undo step, and can pull it back out. Esc
/// closes the section, showing the pages cropped.
#[test]
fn the_crop_box_is_dragged_on_the_page() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.tabs[0].forms.reveal = Some(inspector::Section::Crop);
    let drag = |app: &mut App, from: egui::Pos2, to: egui::Pos2| {
        window(app, &ctx, 1400.0, vec![egui::Event::PointerMoved(from)]);
        window(app, &ctx, 1400.0, vec![press(from, true)]);
        for i in 1..=4 {
            let at = from + (to - from) * (i as f32 / 4.0);
            window(app, &ctx, 1400.0, vec![egui::Event::PointerMoved(at)]);
        }
        window(app, &ctx, 1400.0, vec![press(to, false)]);
    };
    // The page, inside the room around it to take its edges.
    fn page_in(tree: &egui::accesskit::TreeUpdate) -> egui::Rect {
        let (r, _) = node(tree, "Crop box on page 1").expect("the crop box");
        r.shrink(8.0)
    }
    let tree = settle(&mut app, &ctx);
    assert!(app.tabs[0].crop_view());
    let page = page_in(&tree);
    let k = page.width() / 612.0;
    let top = egui::pos2(page.center().x, page.min.y);
    drag(&mut app, top, top + egui::vec2(0.0, 72.0 * k));
    let margins = |app: &App, p| app.tabs[0].pdf.crop_margins(p).unwrap();
    assert_eq!(margins(&app, 0), [72.0, 0.0, 0.0, 0.0]);
    assert_eq!(margins(&app, 1), [72.0, 0.0, 0.0, 0.0]);
    assert_eq!(app.tabs[0].sizes[0], (612.0, 792.0), "not shown whole");
    // Esc: shown as cropped.
    let esc = key_with(Key::Escape, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![esc]);
    settle(&mut app, &ctx);
    assert!(!app.tabs[0].crop_view());
    assert_eq!(app.tabs[0].sizes[0], (612.0, 720.0));
    // Open again, and pulled back out past the page's top.
    app.tabs[0].forms.reveal = Some(inspector::Section::Crop);
    let page = page_in(&settle(&mut app, &ctx));
    let edge = egui::pos2(page.center().x, page.min.y + 72.0 * k);
    drag(&mut app, edge, egui::pos2(edge.x, page.min.y - 30.0));
    assert_eq!(margins(&app, 0), [0.0; 4]);
    app.tabs[0].undo(&ctx);
    assert_eq!(margins(&app, 1), [72.0, 0.0, 0.0, 0.0]);
    app.tabs[0].undo(&ctx);
    assert_eq!(margins(&app, 1), [0.0; 4]);
}

/// Cropping ends as Word's picture crop does (the user's find, batch 42): the band's
/// Crop shows pressed while the crop is set and a click on it again ends it, showing the
/// pages cropped; so do a click on a page away from the crop box's edges, a click on the
/// grey beside the pages, and Enter. Meanwhile the status bar says what is cropped and
/// how to end it.
#[test]
fn cropping_ends_as_a_word_processor_crop_does() {
    use egui::accesskit::{Role, Toggled};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.band = Band::Pages;
    // The band's Crop button (the inspector's heading says Crop too): where, and
    // whether pressed.
    let crop = |tree: &egui::accesskit::TreeUpdate| {
        let n = tree.nodes.iter().find(|(_, n)| {
            n.role() == Role::Button && n.label() == Some("Crop") && n.bounds().is_some()
        });
        let n = &n.expect("the band's Crop").1;
        let b = n.bounds().unwrap();
        let at = egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
        (at, n.toggled() == Some(Toggled::True))
    };
    let says = |tree: &egui::accesskit::TreeUpdate| {
        let mut values = tree.nodes.iter().filter_map(|(_, n)| n.value());
        values.any(|v| v.starts_with("Cropping 2 pages"))
    };
    let tree = settle(&mut app, &ctx);
    let (at, on) = crop(&tree);
    assert!(!on, "pressed before cropping");
    assert!(!says(&tree), "said before cropping");
    // The band's button: on, then off again.
    window(&mut app, &ctx, 1400.0, click_at(at));
    let tree = settle(&mut app, &ctx);
    assert!(app.tabs[0].crop_view(), "not cropping");
    assert!(crop(&tree).1, "not pressed while cropping");
    assert!(says(&tree), "the status bar");
    window(&mut app, &ctx, 1400.0, click_at(at));
    let tree = settle(&mut app, &ctx);
    assert!(!app.tabs[0].crop_view(), "Crop again didn't end it");
    assert!(!crop(&tree).1);
    // A click on the page, inside the crop box, away from its edges.
    let page = |app: &mut App| {
        app.act(&ctx, Act::Crop);
        let tree = settle(app, &ctx);
        assert!(app.tabs[0].crop_view());
        let (r, _) = node(&tree, "Crop box on page 1").expect("the crop box");
        r.shrink(8.0)
    };
    let r = page(&mut app);
    window(&mut app, &ctx, 1400.0, click_at(r.center()));
    settle(&mut app, &ctx);
    assert!(!app.tabs[0].crop_view(), "a click on the page");
    // A click on the grey beside the pages, zoomed out to leave room.
    for _ in 0..4 {
        app.act(&ctx, Act::ZoomOut);
    }
    let r = page(&mut app);
    let beside = egui::pos2(r.min.x - 40.0, r.center().y);
    window(&mut app, &ctx, 1400.0, click_at(beside));
    settle(&mut app, &ctx);
    assert!(!app.tabs[0].crop_view(), "a click beside the pages");
    // Enter.
    page(&mut app);
    let enter = key_with(Key::Enter, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![enter]);
    settle(&mut app, &ctx);
    assert!(!app.tabs[0].crop_view(), "Enter didn't end it");
    // A drag of the crop box's edge still crops, and leaves it open.
    let r = page(&mut app);
    let top = egui::pos2(r.center().x, r.min.y);
    window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(top)]);
    window(&mut app, &ctx, 1400.0, vec![press(top, true)]);
    for i in 1..=4 {
        let p = top + egui::vec2(0.0, 10.0 * i as f32);
        window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    }
    let end = top + egui::vec2(0.0, 40.0);
    window(&mut app, &ctx, 1400.0, vec![press(end, false)]);
    settle(&mut app, &ctx);
    assert!(app.tabs[0].crop_view(), "a drag ended it");
    let top = app.tabs[0].pdf.crop_margins(0).unwrap()[0];
    assert!(top > 0.0, "not cropped");
}

/// What the signing window hands over once a document was signed and written.
fn signed_copy() -> digital::Signed {
    let mut pdf = Pdf::from_text("Signed", (612.0, 792.0)).unwrap();
    digital::Signed {
        path: std::env::temp_dir().join("limarepdf-app-signed-copy.pdf"),
        bytes: pdf.to_bytes().unwrap(),
        field: "Signature1".into(),
        finished_items: 0,
        rewritten: false,
        signer: "Tester".into(),
        self_issued: false,
        certified: false,
        locked: false,
        confirmed: true,
        default_unsaved: None,
        password: None,
    }
}

/// A password set to apply when the document is saved (Protect > Password security…).
fn password() -> Option<Encryption> {
    Some(Encryption {
        user_password: "u".into(),
        owner_password: "o".into(),
        cipher: Cipher::Aes128,
        restrictions: Restrictions::default(),
    })
}

#[test]
fn signing_is_refused_while_a_password_waits_to_be_saved() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    app.tabs[0].set_encryption(password());
    app.act(&ctx, Act::SignDigital);
    let why = protected_save_not_signed();
    assert_eq!(message(&app), ("Sign with digital ID", why.as_str()));
    assert!(why.contains("(Protect > Password security…)"), "{why}");
    assert!(app.tabs[0].ed.tool != Tool::DigitalSign);
    // Set after the place was chosen: refused when Sign is pressed, before asking where
    // to save the signed file.
    app.dialog = Dialog::None;
    let t = &app.tabs[0];
    let place = SignPlace::NewBox {
        page: 0,
        rect: [72.0, 72.0, 272.0, 132.0],
    };
    let mut w = SignWindow::new(t.id, t.revision, place, "a box".into(), false, false);
    app.start_signing(&ctx, &mut w);
    assert_eq!(w.error, Some(why));
    assert!(!w.busy());
    assert!(app.tabs[0].encryption.is_some());
}

/// A document a signature locked (#429), once its signatures are checked, is refused
/// when Sign with digital ID is chosen, why said, not after the password and a file name
/// in the signing window.
#[test]
fn signing_a_locked_document_is_refused_before_its_window() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("locked-document");
    let store = limarepdf_core::IdStore::new(dir.join("ids"));
    let new = limarepdf_core::NewId {
        name: "Jane Example".into(),
        ..Default::default()
    };
    let password = password_seam::made_up();
    let id = store.create(&new, &password).unwrap().id;
    let unlocked = store.unlock(&id, &password).unwrap();
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let request = limarepdf_core::SignRequest {
        id: &unlocked,
        place: SignPlace::NewBox {
            page: 0,
            rect: [72.0, 72.0, 272.0, 132.0],
        },
        reason: None,
        location: None,
        certify: None,
        lock_document: true,
        art: None,
        accept_disallowed: false,
        password: None,
        timestamp: None,
    };
    let signed = limarepdf_core::sign_document(&doc.to_bytes().unwrap(), None, &request);
    let path = dir.join("locked.pdf");
    std::fs::write(&path, signed.unwrap().bytes).unwrap();
    open_and_wait(&mut app, &ctx, &path, 1);
    for _ in 0..500 {
        app.poll_loads(&ctx);
        if app.tabs[0].sig_report().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.tabs[0].sig_report().is_some(), "not checked");

    app.act(&ctx, Act::SignDigital);
    let (title, why) = message(&app);
    assert_eq!(title, "Sign with digital ID");
    let locked = "locked the document when signing, so it can't be signed again.";
    assert!(why.starts_with('"') && why.ends_with(locked), "{why}");
    assert!(app.tabs[0].ed.tool != Tool::DigitalSign);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// #252: Check online asks the servers the certificates name in the background, once at
/// a time, the Signatures tab shown; what they say is kept with the tab, its signatures
/// judged with it and the status bar saying what came of it, and carried to the next
/// check of its file. A trust change made meanwhile is judged with the list as it then
/// is. Core's stand-in authorities and server on 127.0.0.1 (`revocation_seam`); the root
/// is trusted in a list of the test's own, never written to the settings folder, whose
/// list (read by the command and by checks of the file) can't hold the stand-in root.
#[test]
fn checking_online_asks_in_the_background_and_keeps_what_is_found() {
    use crate::actions::SigCheck;
    use limarepdf_core::revocation_seam::{self as seam, from_now, Ca, Issue, Reply, Role};
    use limarepdf_core::RevocationStatus;
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("check-online");
    let server = seam::StandIn::start();
    let root = Ca::root("Stand-in Root");
    let inter = root.issue(&Issue {
        name: "Stand-in Intermediate".into(),
        role: Role::Authority,
        crl: Some(server.address("/root.crl")),
        ..Issue::default()
    });
    let leaf = inter.issue(&Issue {
        name: "Alice".into(),
        serial: 1001,
        ocsp: Some(server.address("/ocsp")),
        ..Issue::default()
    });
    let ocsp = seam::Ocsp {
        about: vec![(leaf.cert(), inter.cert(), seam::Says::Good)],
        produced: from_now(-1),
        this_update: from_now(-1),
        next_update: Some(from_now(7 * 24)),
        ..seam::Ocsp::default()
    };
    server.serve("/ocsp", Reply::Body(inter.ocsp(&ocsp)));
    let crl = seam::Crl {
        this_update: from_now(-24),
        next_update: Some(from_now(30 * 24)),
        ..seam::Crl::default()
    };
    server.serve("/root.crl", Reply::Body(root.crl(&crl)));
    let id = leaf.id(&[&inter]);
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let request = limarepdf_core::SignRequest {
        id: &id,
        place: SignPlace::NewBox {
            page: 0,
            rect: [72.0, 72.0, 272.0, 132.0],
        },
        reason: None,
        location: None,
        certify: None,
        lock_document: false,
        art: None,
        accept_disallowed: false,
        password: None,
        timestamp: None,
    };
    let signed = limarepdf_core::sign_document(&doc.to_bytes().unwrap(), None, &request);
    let path = dir.join("signed.pdf");
    std::fs::write(&path, signed.unwrap().bytes).unwrap();
    open_and_wait(&mut app, &ctx, &path, 1);
    let wait = |app: &mut App, done: fn(&App) -> bool| {
        for _ in 0..1000 {
            app.poll_loads(&ctx);
            if done(app) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("it didn't finish");
    };
    fn asking(app: &App) -> bool {
        app.tabs[0].sigs.as_ref().is_some_and(|s| s.asking)
    }
    fn answered(app: &App) -> bool {
        !asking(app)
    }
    wait(&mut app, |a| a.tabs[0].sig_report().is_some());
    let mut list = TrustList::default();
    list.add(&root.cert(), TrustRole::Authority, None).unwrap();
    // As the settings folder's list would judge it, were the root in it.
    let trust = |app: &mut App, list: &TrustList| {
        if let Some(SigState {
            check: Check::Done(c),
            ..
        }) = &mut app.tabs[0].sigs
        {
            c.report.apply_trust(list);
        }
    };
    trust(&mut app, &list);
    let alice = |app: &App| {
        let r = &app.tabs[0].sig_report().unwrap().report;
        let check = r.signatures[0].revocation.as_ref();
        check.map(|c| c.certs[0].status.clone())
    };
    assert!(matches!(alice(&app), Some(RevocationStatus::NotChecked(_))));
    assert_eq!(app.state(&ctx).sig_check, SigCheck::Ready);

    app.ask_online(&ctx, 0, list.clone());
    let c = app.state(&ctx);
    assert_eq!(c.sig_check, SigCheck::Asking);
    let check = actions::get(Act::CheckOnline);
    assert!(!(check.enabled)(&c), "asked twice at once");
    let waits = "Waits until the servers have answered.";
    assert_eq!(actions::why_not(&c, check), waits);
    app.ask_online(&ctx, 0, list.clone());
    wait(&mut app, answered);
    let said = "Checked signed.pdf online: the 2 certificates checked all have an answer.";
    assert_eq!(app.status, said);
    assert!(matches!(alice(&app), Some(RevocationStatus::Good(a)) if a.online));
    let heard = server.heard().into_iter().map(|h| (h.method, h.path));
    let heard: Vec<(String, String)> = heard.collect();
    let once = [("POST", "/ocsp"), ("GET", "/root.crl")];
    assert_eq!(heard, once.map(|(m, p)| (m.to_string(), p.to_string())));

    // The next check of its file starts with what was found.
    let s = app.tabs[0].sigs.as_ref().unwrap();
    let (bytes, password) = (s.bytes.clone(), s.password.clone());
    app.check_signatures(&ctx, 0, bytes, password);
    assert!(!app.tabs[0].sigs.as_ref().unwrap().online.is_empty());
    wait(&mut app, |a| a.tabs[0].sig_report().is_some());
    let r = &app.tabs[0].sig_report().unwrap().report;
    assert!(!r.online_answers().is_empty(), "not carried");
    trust(&mut app, &list);
    assert!(matches!(alice(&app), Some(RevocationStatus::Good(a)) if a.online));

    // The trust list changed while asking: judged with the settings folder's.
    app.ask_online(&ctx, 0, list.clone());
    app.trust_changes += 1;
    wait(&mut app, answered);
    assert_eq!(alice(&app), None, "judged with the list it was asked with");

    // The command shows the Signatures tab, the asking said there meanwhile.
    app.tabs[0].side = Side::Pages;
    app.act(&ctx, Act::CheckOnline);
    assert_eq!(app.tabs[0].side, Side::Signatures);
    assert!(asking(&app));
    wait(&mut app, answered);
    let nothing = "Nothing to ask online for signed.pdf: ";
    assert!(app.status.starts_with(nothing), "{}", app.status);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_signed_file_takes_the_place_of_an_unchanged_tab() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 2);
    let (id, revision) = (app.tabs[0].id, app.tabs[0].revision);
    app.signed(&ctx, signed_copy(), id, revision);
    assert_eq!(app.tabs.len(), 2);
    assert!(
        app.tabs.iter().all(|t| t.id != id),
        "the old tab is still open"
    );
    assert_eq!(app.active, 0);
    assert!(!message(&app).1.contains("changed while"));
    assert!(!app.tabs[0].dirty);
    assert!(!message(&app).1.contains(NOT_CONFIRMED));
}

/// A signed file written but not confirmed on disk (decision D7) still takes the tab's
/// place, as the new file; the message says so and the document stays marked unsaved.
#[test]
fn a_signed_file_not_confirmed_on_disk() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 2);
    let (id, revision) = (app.tabs[0].id, app.tabs[0].revision);
    let s = digital::Signed {
        confirmed: false,
        ..signed_copy()
    };
    let path = s.path.clone();
    app.signed(&ctx, s, id, revision);
    assert!(app.tabs.iter().all(|t| t.id != id));
    assert_eq!(app.tabs[0].path.as_ref(), Some(&path));
    assert!(app.tabs[0].dirty, "marked saved");
    assert!(message(&app).1.contains(NOT_CONFIRMED));
}

/// BUG-14: an ID used that couldn't be kept as the default is said with the signing,
/// which is done all the same.
#[test]
fn a_default_not_kept_is_said_with_the_signing() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    let (id, revision) = (app.tabs[0].id, app.tabs[0].revision);
    let s = digital::Signed {
        default_unsaved: Some("the ID couldn't be kept as the default (a test)".into()),
        ..signed_copy()
    };
    app.signed(&ctx, s, id, revision);
    let (title, text) = message(&app);
    assert_eq!(title, "Signed");
    let said = "The document is signed, but the ID couldn't be kept as the default (a test).";
    assert!(text.contains(said), "{text}");
    assert!(!app.tabs[0].dirty);
}

/// BUG-33: signed with a self-issued ID, the message says where to export its
/// certificate, as the menus have it.
#[test]
fn a_self_issued_signing_says_where_to_export_the_certificate() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    let (id, revision) = (app.tabs[0].id, app.tabs[0].revision);
    let s = digital::Signed {
        self_issued: true,
        ..signed_copy()
    };
    app.signed(&ctx, s, id, revision);
    let way = menu::way(Act::DigitalIds);
    let text = message(&app).1;
    assert!(text.contains(&way), "{text}");
}

/// BUG-14: with a settings folder that can't be written, what is changed works for the
/// session, and that it isn't kept is said once; a signature saved for next time that
/// can't be is said each time, and stays usable.
#[test]
fn settings_that_can_t_be_saved_are_said() {
    use crate::signing::{Entry, Saved};
    use limarepdf_core::{SignRole, SignStyle};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let dir = test_dir("unwritable-settings");
    // A file where the settings folder would be.
    std::fs::write(dir.join("blocker"), "a file, not a folder").unwrap();
    let folder = dir.join("blocker");
    let settings = Settings::from_file(Some(folder.join("settings.txt")));
    let mut app = App::with(settings, Recent::from_file(Some(folder.join("recent.txt"))));
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Theme(egui::ThemePreference::Dark));
    settle(&mut app, &ctx);
    let (title, text) = message(&app);
    assert_eq!(title, "Settings not saved");
    let start = "LimarePDF couldn't save its settings (making ";
    assert!(text.starts_with(start), "{text}");
    assert!(text.ends_with("This isn't said again until LimarePDF starts again."));
    assert_eq!(app.settings.theme, egui::ThemePreference::Dark);
    app.dialog = Dialog::None;
    // Once a session.
    app.act(&ctx, Act::Theme(egui::ThemePreference::Light));
    settle(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::None), "said again");
    // A signature saved for next time, as the Create window adds it: said each time,
    // and listed.
    for (i, text) in ["Sam Lee", "S. Lee"].into_iter().enumerate() {
        let saved = Saved::Typed {
            text: text.into(),
            style: SignStyle::ALL[0],
        };
        let e = Entry { saved, keep: true };
        let mut kit = app.settings.sign.clone();
        assert_eq!(kit.add(SignRole::Signature, e), None);
        let kept = kit.kept_since(&app.settings.sign);
        assert!(kept);
        app.settings.sign = kit;
        app.settings.save_sign(kept);
        settle(&mut app, &ctx);
        let (title, said) = message(&app);
        assert_eq!(title, "Not saved for next time", "{i}");
        let start = "What you saved for next time can be used until LimarePDF closes, but \
                         LimarePDF couldn't save it (making ";
        assert!(said.starts_with(start), "{said}");
        assert_eq!(app.settings.sign.signatures.len(), i + 1);
        app.dialog = Dialog::None;
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_password_set_while_signing_is_kept() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    let (id, revision) = (app.tabs[0].id, app.tabs[0].revision);
    // While signing runs, a password is set.
    app.tabs[0].set_encryption(password());
    app.signed(&ctx, signed_copy(), id, revision);
    let old = app.tabs.iter().find(|t| t.id == id);
    assert!(
        old.is_some_and(|t| t.encryption.is_some()),
        "the signed file replaced the tab, and the password was lost"
    );
    assert_eq!(app.tabs.len(), 2, "the signed file didn't open");
    assert!(message(&app)
        .1
        .contains("changed while it was being signed"));
}

#[test]
fn typing_while_signing_is_kept() {
    let ctx = egui::Context::default();
    let mut app = typing_in_a_note(&ctx, "Walrus typed");
    let (id, revision) = (app.tabs[0].id, app.tabs[0].revision);
    app.signed(&ctx, signed_copy(), id, revision);
    let old = app.tabs.iter().find(|t| t.id == id);
    assert_eq!(
        old.and_then(|t| t.ed.writing.as_ref())
            .map(|w| w.text.as_str()),
        Some("Walrus typed"),
        "the signed file replaced the tab, and the typed text was lost"
    );
    assert_eq!(app.tabs.len(), 2, "the signed file didn't open");
}

#[test]
fn scan_summary_counts_shared_pictures_and_says_when_originals_stay() {
    let done = |kept| ScanResult::Optimized {
        mode: limarepdf_core::ScanMode::Gray,
        before: 3_000_000,
        after: 1_000_000,
        deskewed: None,
        original_kept: kept,
    };
    let (changed, text) = scan_summary(&[(0, done(true)), (2, ScanResult::SameImage(0))]);
    assert!(changed);
    assert!(text.starts_with("2 pages optimised: images 3.0 MB -> 1.0 MB."));
    assert!(text.contains("Page 3: the same picture as page 1, optimised with it."));
    assert!(text.contains("Page 1's original picture is also used elsewhere"));
    let (_, text) = scan_summary(&[(0, done(false))]);
    assert!(!text.contains("elsewhere"), "{text}");
}

#[test]
fn ocr_summary_says_which_pages_were_turned_upright() {
    let added = |turned| OcrResult::Added {
        lines: 3,
        words: 10,
        uncertain: 0,
        turned,
        tilted: None,
    };
    let (changed, text) = ocr_summary(&[(0, added(0)), (1, added(90)), (3, added(180))]);
    assert!(changed);
    let lines = [
        "Text added to 3 pages: 30 words.",
        "Page 2: turned upright, as it was on its side.",
        "Page 4: turned upright, as it was upside down.",
    ];
    assert!(text.starts_with(&(lines.join("\n") + "\n\n")), "{text}");
    assert!(!text.contains("Page 1"), "{text}");
    assert!(!text.contains("tilted"), "{text}");
    let (_, text) = ocr_summary(&[(0, added(0))]);
    assert!(!text.contains("upright"), "{text}");
}

/// Pages tilted 2° or more are named, with how to straighten them (#320).
#[test]
fn ocr_summary_says_which_pages_are_tilted() {
    let added = |turned, tilted| OcrResult::Added {
        lines: 3,
        words: 10,
        uncertain: 0,
        turned,
        tilted,
    };
    let report = [
        (0, added(0, None)),
        (1, added(0, Some(-2.46))),
        (2, added(180, Some(3.0))),
    ];
    let (_, text) = ocr_summary(&report);
    let lines = [
        "Text added to 3 pages: 30 words.",
        "Page 2: tilted 2.5°.",
        "Page 3: turned upright, as it was upside down; tilted 3.0°.",
    ];
    assert!(text.starts_with(&(lines.join("\n") + "\n\n")), "{text}");
    assert!(text.contains("To straighten the page"), "{text}");
    assert!(text.contains(&menu::way(Act::Scans)), "{text}");
}

/// The words read unsurely are counted, with the way to check them (#353); none, nothing
/// is said of them.
#[test]
fn ocr_summary_counts_the_words_read_unsurely() {
    let added = |uncertain| OcrResult::Added {
        lines: 3,
        words: 10,
        uncertain,
        turned: 0,
        tilted: None,
    };
    let (_, text) = ocr_summary(&[(0, added(2)), (1, added(1))]);
    let first = "Text added to 2 pages: 20 words. 3 of them were read unsurely, and are \
                     marked for checking.";
    assert!(text.starts_with(first), "{text}");
    assert!(text.contains(&menu::way(Act::CheckUncertain)), "{text}");
    let (_, text) = ocr_summary(&[(0, added(1))]);
    assert!(text.contains(" 1 of them was read unsurely,"), "{text}");
    let (_, text) = ocr_summary(&[(0, added(0))]);
    assert!(!text.contains("unsure"), "{text}");
    assert!(!text.contains(&menu::way(Act::CheckUncertain)), "{text}");
}

/// #355: the reports count in words, "1 page" and "2 pages", not "page(s)".
#[test]
fn reports_say_one_and_many_in_words() {
    let added = |words| OcrResult::Added {
        lines: 1,
        words,
        uncertain: 0,
        turned: 0,
        tilted: None,
    };
    let skipped = || OcrResult::Skipped("not a scan".into());
    let (_, text) = ocr_summary(&[(0, added(1)), (1, skipped())]);
    assert!(text.starts_with("Text added to 1 page: 1 word."), "{text}");
    assert!(text.contains("\n\n1 page left as it was:\n"), "{text}");
    let (_, text) = ocr_summary(&[(0, added(2)), (1, added(3)), (2, skipped()), (3, skipped())]);
    assert!(
        text.starts_with("Text added to 2 pages: 5 words."),
        "{text}"
    );
    assert!(text.contains("\n\n2 pages left as they were:\n"), "{text}");

    let removed = |lines| OcrResult::Removed { lines };
    let (_, text) = removal_summary(&[(0, removed(1))]);
    assert_eq!(text, "Recognised text removed from 1 page: 1 line.");
    let (_, text) = removal_summary(&[(0, removed(2)), (1, removed(1))]);
    assert_eq!(text, "Recognised text removed from 2 pages: 3 lines.");

    let converted = |lines, left: usize, unchecked| OcrResult::Converted {
        lines,
        fonts: vec!["Times".into()],
        left: (0..left)
            .map(|_| ("x".into(), "too small".into()))
            .collect(),
        tilt: None,
        unchecked,
    };
    let text = editable_summary(&[(0, converted(1, 1, 1))]);
    assert!(
        text.starts_with("Text made editable on 1 page: 1 line, in Times."),
        "{text}"
    );
    let unchecked = "\n\n1 word that recognising text was unsure of hadn't been checked: it \
                         is written as read,";
    assert!(text.contains(unchecked), "{text}");
    assert!(
        text.contains("\n\n1 line left recognised, invisible over the scan:"),
        "{text}"
    );
    let text = editable_summary(&[(0, converted(2, 2, 2)), (1, converted(1, 0, 0))]);
    assert!(
        text.starts_with("Text made editable on 2 pages: 3 lines, in Times."),
        "{text}"
    );
    let unchecked = "\n\n2 words that recognising text was unsure of hadn't been checked: \
                         they are written as read,";
    assert!(text.contains(unchecked), "{text}");
    assert!(
        text.contains("\n\n2 lines left recognised, invisible over the scan:"),
        "{text}"
    );

    let optimised = || ScanResult::Optimized {
        mode: limarepdf_core::ScanMode::Gray,
        before: 3_000_000,
        after: 1_000_000,
        deskewed: None,
        original_kept: false,
    };
    let (_, text) = scan_summary(&[(0, optimised())]);
    assert!(
        text.starts_with("1 page optimised: images 3.0 MB -> 1.0 MB."),
        "{text}"
    );
    let (_, text) = scan_summary(&[(0, optimised()), (1, optimised())]);
    assert!(
        text.starts_with("2 pages optimised: images 6.0 MB -> 2.0 MB."),
        "{text}"
    );
}

#[test]
fn closing_the_last_tab_keeps_the_active_index_valid() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 2);
    app.close_tab(1);
    assert_eq!((app.tabs.len(), app.active), (1, 0));
    app.close_tab(0);
    assert_eq!((app.tabs.len(), app.active), (0, 0));
}

/// A one-page document with empty text fields: for each of `fields`, its name and how
/// many widgets show it, each widget a row of its own from the top of the page.
fn form_doc(fields: &[(&str, usize)]) -> Pdf {
    use lopdf::{dictionary, Object};
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let page = p.page_ids()[0];
    let (mut annots, mut tops) = (Vec::new(), Vec::new());
    let mut row = 0;
    for &(name, n) in fields {
        let parent = p.doc.new_object_id();
        let mut kids = Vec::new();
        for _ in 0..n {
            let top = 740 - 60 * row;
            row += 1;
            let rect: Vec<Object> = [72, top - 24, 400, top].map(Object::from).to_vec();
            kids.push(Object::Reference(p.doc.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "F" => 4, "Rect" => rect,
                "P" => page, "Parent" => parent,
            })));
        }
        annots.extend(kids.iter().cloned());
        let field = dictionary! {
            "FT" => "Tx", "T" => Object::string_literal(name), "Kids" => kids,
        };
        p.doc.objects.insert(parent, Object::Dictionary(field));
        tops.push(Object::Reference(parent));
    }
    p.doc
        .get_dictionary_mut(page)
        .unwrap()
        .set("Annots", annots);
    let form = dictionary! { "Fields" => tops };
    p.doc.catalog_mut().unwrap().set("AcroForm", form);
    p
}

/// The text of field `name` in the tab's document as it would be saved now, read back
/// from its bytes.
fn saved_field(t: &Tab, name: &str) -> String {
    let bytes = t.pdf.clone().snapshot().unwrap();
    let pdf = Pdf::from_bytes(&bytes, None).unwrap();
    let f = pdf.form_fields().into_iter().find(|f| f.name == name);
    match f.map(|f| f.value) {
        Some(limarepdf_core::FieldValue::Text(t)) => t,
        v => panic!("{name}: {v:?}"),
    }
}

/// The text in the control with the keyboard.
fn focused_text(tree: &egui::accesskit::TreeUpdate) -> Option<String> {
    let (_, n) = tree.nodes.iter().find(|(id, _)| *id == tree.focus)?;
    n.value().map(str::to_string)
}

/// Drives the window as someone typing: each frame moves the clock on, so typing
/// settles into a step of a text box's own undo after a pause, as it does for people.
struct Typist<'a> {
    ctx: &'a egui::Context,
    time: std::cell::Cell<f64>,
    /// How wide the window is drawn.
    width: f32,
}

impl<'a> Typist<'a> {
    fn new(ctx: &'a egui::Context) -> Self {
        Self::at(ctx, 1400.0)
    }

    /// A typist at a window `width` points wide.
    fn at(ctx: &'a egui::Context, width: f32) -> Self {
        Self {
            ctx,
            time: std::cell::Cell::new(10.0),
            width,
        }
    }

    fn frame(&self, app: &mut App, events: Vec<egui::Event>) -> egui::accesskit::TreeUpdate {
        timed_frame_at(app, self.ctx, &self.time, self.width, events)
    }

    /// A second and a half with no input.
    fn pause(&self, app: &mut App) -> egui::accesskit::TreeUpdate {
        for _ in 0..30 {
            self.frame(app, vec![]);
        }
        self.frame(app, vec![])
    }

    /// The window drawn as [`Typist::frame`] draws it, and the characters drawn in it that
    /// have no glyph in their font (egui draws a box for them), each with the text it is in.
    fn missing_glyphs(&self, app: &mut App) -> std::collections::BTreeSet<String> {
        self.time.set(self.time.get() + 0.05);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.width, TEST_HEIGHT),
            )),
            time: Some(self.time.get()),
            ..Default::default()
        };
        let (ctx, mut frame) = (self.ctx, eframe::Frame::_new_kittest());
        let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut frame));
        out.textures_delta.clear();
        // Each section of each text drawn: its font and its text.
        fn walk(s: &egui::Shape, out: &mut Vec<(egui::FontId, String)>) {
            match s {
                egui::Shape::Text(t) => {
                    let job = &t.galley.job;
                    for section in &job.sections {
                        let r = &section.byte_range;
                        let text = job.text[r.start.0..r.end.0].to_string();
                        out.push((section.format.font_id.clone(), text));
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for c in &out.shapes {
            walk(&c.shape, &mut texts);
        }
        let mut missing = std::collections::BTreeSet::new();
        for (font, text) in texts {
            for c in text.chars().filter(|c| !c.is_whitespace()) {
                if !ctx.fonts_mut(|f| f.has_glyph(&font, c)) {
                    missing.insert(format!("{c} (U+{:04X}) in {text:?}", c as u32));
                }
            }
        }
        missing
    }

    /// Press `key` with `modifiers`; the window as it then is.
    fn key(
        &self,
        app: &mut App,
        key: Key,
        modifiers: egui::Modifiers,
    ) -> egui::accesskit::TreeUpdate {
        self.frame(app, vec![key_with(key, modifiers)]);
        self.frame(app, vec![])
    }

    /// Type `text`, then pause.
    fn text(&self, app: &mut App, text: &str) {
        self.frame(app, vec![egui::Event::Text(text.into())]);
        self.pause(app);
    }

    fn click(&self, app: &mut App, p: egui::Pos2) {
        self.frame(app, click_at(p));
        self.pause(app);
    }

    /// Page `page`'s picture once the one at this zoom has come, frames drawn meanwhile:
    /// on a slow machine it can still be on its way, and come later as if drawn again
    /// (CI's finding on macOS).
    fn drawn(&self, app: &mut App, page: usize) -> (egui::TextureId, bool) {
        for _ in 0..400 {
            if !app.tabs[app.active].picture_coming(page) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.frame(app, vec![]);
        }
        let tab = &app.tabs[app.active];
        let n = page + 1;
        assert!(!tab.picture_coming(page), "page {n}'s picture still coming");
        tab.picture(page).expect("its picture")
    }

    /// Where the active tab's first page is on screen, and the size of its points.
    fn page(&self, app: &mut App) -> (egui::Pos2, f32) {
        let tree = self.pause(app);
        let (page, _) = node(&tree, "Page 1").expect("the page");
        (page.min, page.width() / 612.0)
    }

    /// Click the middle of widget `widget` of field `name` on the active tab's first
    /// page.
    fn click_field(&self, app: &mut App, name: &str, widget: usize) {
        let (min, k) = self.page(app);
        let t = &app.tabs[app.active];
        let f = t.pdf.form_fields().into_iter().find(|f| f.name == name);
        let b = f.expect("the field").widgets[widget].bbox;
        let at = egui::vec2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        self.click(app, min + at * k);
    }
}

/// PB-80: a typist's frame after frames drawn without a time (as `click` draws a dialog)
/// moves the clock on, never back, so egui's pointer history keeps its order.
#[test]
fn a_typists_frame_after_untimed_frames_moves_the_clock_on() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let ty = Typist::new(&ctx);
    ty.frame(&mut app, vec![]);
    // A third of a second on egui's own clock, more than a typist's step.
    for _ in 0..20 {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.dialogs(ui.ctx()));
        out.textures_delta.clear();
    }
    let before = ctx.input(|i| i.time);
    ty.frame(&mut app, vec![]);
    let after = ctx.input(|i| i.time);
    assert!(after > before, "the clock went from {before} to {after}");
}

/// A 40 x 20 JPEG, red on the left and blue on the right, whose EXIF orientation 6
/// says to show it turned a quarter clockwise: 20 wide and 40 high, red at the top.
fn turned_photo() -> Vec<u8> {
    use limarepdf_core::render::{encode, Bitmap, ImageFormat};
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let rgba = (0..40 * 20)
        .flat_map(|i| if i % 40 < 20 { red } else { blue })
        .collect();
    let bitmap = Bitmap {
        width: 40,
        height: 20,
        rgba,
    };
    let jpeg = encode(&bitmap, ImageFormat::Jpeg(95), 72.0).unwrap();
    // An APP1 segment right after the start, its Exif block holding only the orientation.
    let exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend((exif.len() as u16 + 2).to_be_bytes());
    out.extend(exif);
    out.extend(&jpeg[2..]);
    out
}

/// BUG-18: a turned photo placed with a click gets a box of its upright shape, and
/// shows upright in it.
#[test]
fn a_turned_photo_placed_by_a_click_is_upright_in_a_box_of_its_shape() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let ty = Typist::new(&ctx);
    // Not through the command, which asks for a file.
    app.tabs[0].arm_image(turned_photo());
    let (min, k) = ty.page(&mut app);
    ty.click(&mut app, min + egui::vec2(100.0, 100.0) * k);
    let t = &mut app.tabs[0];
    let objs = t.pdf.page_objects(0).unwrap();
    let image = limarepdf_core::ObjectKind::Image;
    let picture = objs.iter().find(|o| o.kind == image);
    let [x0, y0, x1, y1] = picture.expect("the picture placed").bbox;
    let (w, h) = (x1 - x0, y1 - y0);
    let shape = (w - 200.0).abs() < 0.5 && (h - 400.0).abs() < 0.5;
    assert!(shape, "{w} x {h}");
    let hp = limarepdf_core::render::load(t.pdf.render_snapshot().unwrap(), None).unwrap();
    let page = limarepdf_core::render::Renderer::new(&hp)
        .render(0, 1.0)
        .unwrap();
    let px = |x: f32, y: f32| {
        let i = (y as usize * page.width + x as usize) * 4;
        [page.rgba[i], page.rgba[i + 1], page.rgba[i + 2]]
    };
    let mid = x0 + w / 2.0;
    let (top, bottom) = (px(mid, y0 + h / 4.0), px(mid, y1 - h / 4.0));
    assert!(top[0] > 200 && top[2] < 60, "red at the top: {top:?}");
    let blue = bottom[2] > 200 && bottom[0] < 60;
    assert!(blue, "blue at the bottom: {bottom:?}");
}

const CTRL: egui::Modifiers = egui::Modifiers::COMMAND;
const CTRL_SHIFT: egui::Modifiers = egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT);

/// Two documents with a field of the same name keep their typing apart: Ctrl+Z in the
/// second one's field, with nothing typed there and no document history, leaves it as it
/// was, and each saved value is its own (BUG-03, audit A10).
#[test]
fn same_named_fields_in_two_documents_keep_their_typing_apart() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    for _ in 0..2 {
        assert!(app.add_tab(&ctx, form_doc(&[("name", 1)]), None, None, false));
    }
    let ty = Typist::new(&ctx);
    app.active = 0;
    ty.click_field(&mut app, "name", 0);
    ty.text(&mut app, "Alpha");
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "name"), "Alpha");
    // The other document, as a click on its tab brings it to the front.
    app.active = 1;
    ty.click_field(&mut app, "name", 0);
    for (key, modifiers) in [(Key::Z, CTRL), (Key::Z, CTRL_SHIFT), (Key::Y, CTRL)] {
        let tree = ty.key(&mut app, key, modifiers);
        let typed = focused_text(&tree);
        assert_eq!(typed.as_deref(), Some(""), "{key:?} {modifiers:?}");
    }
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert!(!app.tabs[1].dirty);
    assert_eq!(saved_field(&app.tabs[1], "name"), "");
    assert_eq!(saved_field(&app.tabs[0], "name"), "Alpha");
    // The first document closed and opened again as saved: nothing to undo in its field.
    let bytes = app.tabs[0].pdf.clone().snapshot().unwrap();
    app.close_tab(0);
    let pdf = Pdf::from_bytes(&bytes, None).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    ty.click_field(&mut app, "name", 0);
    let tree = ty.key(&mut app, Key::Z, CTRL);
    assert_eq!(focused_text(&tree).as_deref(), Some("Alpha"));
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[1], "name"), "Alpha");
}

/// A field shown twice keeps one value, and the box over its second widget starts with
/// nothing to undo: Ctrl+Z there doesn't take back what was typed in the first.
#[test]
fn a_field_shown_twice_starts_each_box_with_nothing_to_undo() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, form_doc(&[("name", 2)]), None, None, false));
    let ty = Typist::new(&ctx);
    ty.click_field(&mut app, "name", 0);
    ty.text(&mut app, "Alpha");
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "name"), "Alpha");
    ty.click_field(&mut app, "name", 1);
    let tree = ty.key(&mut app, Key::Z, CTRL);
    assert_eq!(focused_text(&tree).as_deref(), Some("Alpha"));
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "name"), "Alpha");
}

/// A second note on a page starts with nothing to undo: Ctrl+Z in it doesn't bring
/// back another note's text, whether it is new or an existing one opened for typing
/// (BUG-03, audit A10).
#[test]
fn a_second_note_on_a_page_does_not_undo_into_the_first() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let ty = Typist::new(&ctx);
    let (min, k) = ty.page(&mut app);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    let typed = |app: &App| app.tabs[0].ed.writing.as_ref().map(|w| w.text.clone());
    let esc = |app: &mut App| {
        ty.key(app, Key::Escape, egui::Modifiers::NONE);
        ty.pause(app);
    };
    for (x, text) in [(100.0, "Walrus"), (300.0, "")] {
        choose(&mut app, &ctx, Tool::Note);
        ty.click(&mut app, at(x, 100.0));
        ty.text(&mut app, text);
        ty.key(&mut app, Key::Z, CTRL);
        ty.key(&mut app, Key::Z, CTRL);
        assert_eq!(typed(&app).as_deref(), Some(""));
        ty.key(&mut app, Key::Y, CTRL);
        assert_eq!(typed(&app).as_deref(), Some(text));
        esc(&mut app);
    }
    assert_eq!(comments(&app), ["Walrus"]);
    // Existing notes opened for typing: one changed, then the other.
    choose(&mut app, &ctx, Tool::Note);
    ty.click(&mut app, at(300.0, 100.0));
    ty.text(&mut app, "Seal");
    esc(&mut app);
    assert_eq!(comments(&app), ["Walrus", "Seal"]);
    let open = |app: &mut App, text: &str| {
        let t = &mut app.tabs[0];
        let annots = t.pdf.annotations();
        let a = annots
            .iter()
            .find(|a| a.contents == text)
            .expect("the note");
        t.ed.annots(&t.pdf, 0);
        t.ed.selection = Selection::one_annot(0, a.id);
        t.ed.write_selected();
        ty.pause(app);
    };
    open(&mut app, "Walrus");
    ty.key(&mut app, Key::End, egui::Modifiers::NONE);
    ty.text(&mut app, " typed");
    esc(&mut app);
    assert_eq!(comments(&app), ["Walrus typed", "Seal"]);
    open(&mut app, "Seal");
    ty.key(&mut app, Key::Z, CTRL);
    assert_eq!(typed(&app).as_deref(), Some("Seal"));
    esc(&mut app);
    assert_eq!(comments(&app), ["Walrus typed", "Seal"]);
}

/// A note open on the page for typing stays open while its inspector changes it: the
/// opacity applies at once, the keyboard comes back to the note, and the inspector has
/// no comment box of its own for it meanwhile, so one comment has one editor (ENH-13;
/// the user, batch 40's Q1).
#[test]
fn an_open_note_stays_open_while_its_inspector_changes_it() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let note = typing_doc(&mut app, &ctx);
    let ty = Typist::new(&ctx);
    let t = &mut app.tabs[0];
    t.ed.annots(&t.pdf, 0);
    t.ed.selection = Selection::one_annot(0, note);
    t.ed.write_selected();
    ty.pause(&mut app);
    ty.key(&mut app, Key::End, egui::Modifiers::NONE);
    ty.text(&mut app, " ate fish");
    let typed = |app: &App| app.tabs[0].ed.writing.as_ref().map(|w| w.text.clone());
    let tree = ty.pause(&mut app);
    let says = inspector_says(&tree);
    assert!(says.iter().any(|s| s == "Opacity"), "{says:?}");
    assert!(
        !says.iter().any(|s| s == "Comment"),
        "a second editor: {says:?}"
    );
    // The slider's middle, pressed and let go as people do, a frame apart. (Its number
    // box has the same name.)
    let slider = (tree.nodes.iter())
        .find(|(_, n)| n.label() == Some("Opacity") && n.role() == egui::Role::Slider)
        .and_then(|(_, n)| n.bounds())
        .expect("the slider");
    let p = egui::pos2(
        ((slider.x0 + slider.x1) / 2.0) as f32,
        ((slider.y0 + slider.y1) / 2.0) as f32,
    );
    ty.frame(&mut app, vec![egui::Event::PointerMoved(p), press(p, true)]);
    ty.frame(&mut app, vec![press(p, false)]);
    ty.pause(&mut app);
    assert_eq!(
        typed(&app).as_deref(),
        Some("Walrus ate fish"),
        "the note closed"
    );
    let opacity = |app: &App| app.tabs[0].pdf.annotations()[0].opacity;
    assert!(opacity(&app) < 0.9, "the opacity wasn't applied");
    let focused = ctx.memory(|m| m.focused());
    assert_eq!(focused, app.tabs[0].ed.writing_id(), "the keyboard");
    ty.text(&mut app, "!");
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert_eq!(comments(&app), ["Walrus ate fish!"]);
    assert!(opacity(&app) < 0.9);
}

/// A new text box being typed, not on the page yet, stays open while the inspector
/// changes the Text box tool's look, as word processors keep a box open while its pane
/// is used: the keyboard comes back to it, the box shows the size chosen, and it is kept
/// with the look chosen (the user, with batch 40's stage 2 report).
#[test]
fn a_new_text_box_stays_open_while_the_inspector_changes_its_look() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let ty = Typist::new(&ctx);
    let (min, k) = ty.page(&mut app);
    app.act(&ctx, Act::Tool(Tool::TextBox));
    ty.click(&mut app, min + egui::vec2(100.0, 100.0) * k);
    ty.text(&mut app, "Walrus");
    let typed = |app: &App| app.tabs[0].ed.writing.as_ref().map(|w| w.text.clone());
    let height = |tree: &egui::accesskit::TreeUpdate| {
        let (_, n) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
        n.bounds().expect("the box's place").height()
    };
    let tree = ty.pause(&mut app);
    let before = height(&tree);
    ty.click(&mut app, middle(&tree, "Background"));
    assert_eq!(typed(&app).as_deref(), Some("Walrus"), "the box closed");
    let focused = ctx.memory(|m| m.focused());
    assert_eq!(focused, app.tabs[0].ed.writing_id(), "the keyboard");
    // A bigger size, as picked in the inspector, shows on the box being typed.
    app.tabs[0].ed.box_style.size = 48.0;
    let tree = ty.pause(&mut app);
    let after = height(&tree);
    assert!(after > before * 1.4, "{after} then {before}");
    ty.text(&mut app, " ate");
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert_eq!(comments(&app), ["Walrus ate"]);
    let style = app.tabs[0].pdf.annotations()[0]
        .text_style
        .expect("its look");
    assert!(style.fill.is_some(), "no background");
    assert_eq!(style.size, 48.0);
}

/// A box's typing history survives clicking away and back while nothing is kept in the
/// document meanwhile: typing undone in a field, clicked away from and back into, is
/// redone by Ctrl+Shift+Z. With a change to the document in between, the history is
/// gone, so nothing the document has since can be overwritten from it (ENH-32,
/// BUG-03/04's guard).
#[test]
fn a_box_keeps_its_typing_history_when_clicked_away_and_back() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    for changed in [false, true] {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        let pdf = form_doc(&[("Name", 1)]);
        assert!(app.add_tab(&ctx, pdf, None, None, false));
        let (min, k) = ty.page(&mut app);
        ty.click_field(&mut app, "Name", 0);
        ty.text(&mut app, "Ann");
        ty.pause(&mut app);
        let tree = ty.key(&mut app, Key::Z, CTRL);
        assert_eq!(focused_text(&tree).as_deref(), Some(""), "{changed}");
        // Away, on the page: nothing to keep.
        ty.click(&mut app, min + egui::vec2(300.0, 600.0) * k);
        assert_eq!(saved_field(&app.tabs[0], "Name"), "", "{changed}");
        if changed {
            let font = FontChoice::default();
            let add = |p: &mut Pdf| p.add_text(0, (100.0, 700.0), "Seal", font, 12.0, [0.0; 3]);
            assert!(app.tabs[0].edit(&ctx, add));
        }
        ty.click_field(&mut app, "Name", 0);
        let tree = ty.key(&mut app, Key::Z, CTRL_SHIFT);
        let want = if changed { "" } else { "Ann" };
        assert_eq!(
            focused_text(&tree).as_deref(),
            Some(want),
            "changed: {changed}"
        );
    }
}

/// A new note typed in, emptied and let go adds nothing; the next new note on the page,
/// with the same box, starts with nothing to undo: Ctrl+Z there never brings back what
/// was typed in the first (ENH-32's guard).
#[test]
fn a_new_note_never_takes_the_last_ones_typing_history() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let ty = Typist::new(&ctx);
    let (min, k) = ty.page(&mut app);
    app.act(&ctx, Act::Tool(Tool::Note));
    ty.click(&mut app, min + egui::vec2(100.0, 100.0) * k);
    ty.text(&mut app, "Walrus");
    ty.pause(&mut app);
    for _ in 0.."Walrus".len() {
        ty.key(&mut app, Key::Backspace, egui::Modifiers::NONE);
    }
    ty.pause(&mut app);
    // Away, on the page: nothing to keep. Then a new note elsewhere on it.
    ty.click(&mut app, min + egui::vec2(300.0, 300.0) * k);
    assert!(comments(&app).is_empty());
    ty.click(&mut app, min + egui::vec2(100.0, 400.0) * k);
    let tree = ty.key(&mut app, Key::Z, CTRL);
    assert_eq!(focused_text(&tree).as_deref(), Some(""));
}

/// Undo keys in a form field act on its typing only: with Name kept and Notes being
/// typed, they take back and redo Notes' typing, never Name, and with nothing left to
/// undo there they do nothing. Out of the fields, Undo and Redo are the document's
/// again (BUG-04, audit A03).
#[test]
fn undo_in_a_form_field_stays_in_the_field() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let pdf = form_doc(&[("Name", 1), ("Notes", 1)]);
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let ty = Typist::new(&ctx);
    ty.click_field(&mut app, "Name", 0);
    ty.text(&mut app, "Ann");
    // Tab keeps Name and moves on to Notes.
    ty.key(&mut app, Key::Tab, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert_eq!(saved_field(&app.tabs[0], "Name"), "Ann");
    ty.text(&mut app, "Hello");
    let steps = [
        (Key::Z, CTRL, ""),
        (Key::Z, CTRL, ""),
        (Key::Z, CTRL_SHIFT, "Hello"),
        (Key::Z, CTRL, ""),
        (Key::Y, CTRL, "Hello"),
    ];
    for (key, modifiers, want) in steps {
        let tree = ty.key(&mut app, key, modifiers);
        let typed = focused_text(&tree);
        assert_eq!(typed.as_deref(), Some(want), "{key:?} {modifiers:?}");
        assert_eq!(saved_field(&app.tabs[0], "Name"), "Ann");
    }
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    ty.pause(&mut app);
    let saved = |app: &App| {
        let t = &app.tabs[0];
        (saved_field(t, "Name"), saved_field(t, "Notes"))
    };
    assert_eq!(saved(&app), ("Ann".into(), "Hello".into()));
    let steps = [
        (Key::Z, CTRL, ("Ann", "")),
        (Key::Z, CTRL, ("", "")),
        (Key::Y, CTRL, ("Ann", "")),
        (Key::Z, CTRL_SHIFT, ("Ann", "Hello")),
    ];
    for (key, modifiers, (name, notes)) in steps {
        ty.key(&mut app, key, modifiers);
        let want = (name.to_string(), notes.to_string());
        assert_eq!(saved(&app), want, "{key:?} {modifiers:?}");
    }
}

/// A tab of a page with the empty field "name", the note "Walrus" at (100, 400), the
/// line "Otter" at (450, 300) and the title "Seal", set as an undoable change: a
/// document with history to undo and one of each kind of thing typed in. Returns the
/// note's id.
fn typing_doc(app: &mut App, ctx: &egui::Context) -> (u32, u16) {
    let mut pdf = form_doc(&[("name", 1)]);
    let note = pdf.add_note(0, (100.0, 400.0), [1.0, 1.0, 0.0], "Walrus", "Tester");
    let font = FontChoice::default();
    pdf.add_text(0, (450.0, 300.0), "Otter", font, 20.0, [0.0; 3])
        .unwrap();
    assert!(app.add_tab(ctx, pdf, None, None, false));
    let info = limarepdf_core::Info {
        title: Some("Seal".into()),
        ..Default::default()
    };
    assert!(app.tabs[0].edit(ctx, |p| p.set_info(&info)));
    note.unwrap()
}

/// Give the keyboard to the box `case` names in [`typing_doc`]'s tab, with the read
/// tool and nothing selected first.
fn start_typing(app: &mut App, ty: &Typist, case: &str, note: (u32, u16)) {
    let ctx = ty.ctx;
    app.act(ctx, Act::Tool(Tool::Read));
    app.tabs[0].ed.selection = Selection::None;
    let (min, k) = ty.page(app);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    match case {
        "form field" => ty.click_field(app, "name", 0),
        "new note" | "new text box" | "new text" => {
            // Within the window, clear of the field, the note and the line.
            let (tool, y) = match case {
                "new note" => (Tool::Note, 150.0),
                "new text box" => (Tool::TextBox, 220.0),
                _ => (Tool::Text, 330.0),
            };
            app.act(ctx, Act::Tool(tool));
            ty.click(app, at(300.0, y));
        }
        "line on the page" => {
            // A double-click on it with the read tool.
            let p = at(470.0, 295.0);
            ty.frame(app, vec![egui::Event::PointerMoved(p), press(p, true)]);
            ty.frame(app, vec![press(p, false)]);
            ty.frame(app, vec![press(p, true)]);
            ty.frame(app, vec![press(p, false)]);
            ty.pause(app);
        }
        "comment in the inspector" => {
            let t = &mut app.tabs[0];
            t.ed.annots(&t.pdf, 0);
            t.ed.selection = Selection::one_annot(0, note);
            let tree = ty.pause(app);
            ty.click(app, middle(&tree, "Comment"));
        }
        "document title" => {
            app.tabs[0].forms.reveal = Some(inspector::Section::Properties);
            let tree = ty.pause(app);
            let (_, n) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.value() == Some("Seal"))
                .expect("the title");
            let b = n.bounds().unwrap();
            let p = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            ty.click(app, p);
        }
        "watermark text" => {
            app.tabs[0].forms.reveal = Some(inspector::Section::Watermark);
            ty.pause(app);
            let id = app.tabs[0].ed.scope().with(("stamp-text", "Text"));
            ctx.memory_mut(|m| m.request_focus(id));
            ty.pause(app);
        }
        _ => panic!("no case {case}"),
    }
}

/// The undo keys in each kind of text box, in a document with history to undo: Ctrl+Z,
/// Ctrl+Shift+Z and Ctrl+Y take back and redo the box's own typing, Ctrl+Z with nothing
/// left there does nothing, and the document is never touched (BUG-04).
#[test]
fn undo_keys_in_every_text_box_act_on_its_typing_only() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let note = typing_doc(&mut app, &ctx);
    let ty = Typist::new(&ctx);
    let cases = [
        "form field",
        "new note",
        "new text box",
        "new text",
        "line on the page",
        "comment in the inspector",
        "document title",
        "watermark text",
    ];
    for case in cases {
        start_typing(&mut app, &ty, case, note);
        let tree = ty.key(&mut app, Key::End, egui::Modifiers::NONE);
        let start = focused_text(&tree).unwrap_or_else(|| panic!("{case}: no keyboard"));
        let state = app.tabs[0].state();
        ty.text(&mut app, "typed");
        let typed = format!("{start}typed");
        let steps = [
            (Key::Z, CTRL, &start),
            (Key::Z, CTRL_SHIFT, &typed),
            (Key::Z, CTRL, &start),
            (Key::Y, CTRL, &typed),
            (Key::Z, CTRL, &start),
            (Key::Z, CTRL, &start),
        ];
        for (key, modifiers, want) in steps {
            let tree = ty.key(&mut app, key, modifiers);
            let now = focused_text(&tree);
            assert_eq!(now.as_ref(), Some(want), "{case}: {key:?} {modifiers:?}");
            assert!(app.tabs[0].state() == state, "{case}: the document changed");
        }
        ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
        ty.pause(&mut app);
        assert!(app.tabs[0].state() == state, "{case}: something was kept");
    }
}

/// Undo and Redo in the commands, clicked in each kind of text box, do what Ctrl+Z and
/// Ctrl+Y do there: take back and redo the box's own typing, the keyboard staying in
/// it, greyed when there is nothing there to take back or redo though the document has
/// history, and the document never touched (ENH-39; the user, batch 40's Q4).
#[test]
fn the_undo_buttons_act_on_the_typing_in_every_text_box() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let note = typing_doc(&mut app, &ctx);
    assert!(app.tabs[0].can_undo(), "the document has nothing to undo");
    let ty = Typist::new(&ctx);
    let on = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let button = |n: &egui::accesskit::Node| {
            n.label() == Some(name) && n.role() == egui::accesskit::Role::Button
        };
        let (_, n) = tree.nodes.iter().find(|(_, n)| button(n)).expect(name);
        !n.is_disabled()
    };
    let cases = [
        "form field",
        "new note",
        "new text box",
        "new text",
        "line on the page",
        "comment in the inspector",
        "document title",
        "watermark text",
    ];
    for case in cases {
        start_typing(&mut app, &ty, case, note);
        let tree = ty.key(&mut app, Key::End, egui::Modifiers::NONE);
        let start = focused_text(&tree).unwrap_or_else(|| panic!("{case}: no keyboard"));
        let state = app.tabs[0].state();
        ty.text(&mut app, "typed");
        let typed = format!("{start}typed");
        let tree = ty.pause(&mut app);
        assert_eq!(
            (on(&tree, "Undo"), on(&tree, "Redo")),
            (true, false),
            "{case}"
        );
        let steps = [
            ("Undo", &start, (false, true)),
            ("Redo", &typed, (true, false)),
            ("Undo", &start, (false, true)),
        ];
        for (button, want, buttons) in steps {
            let tree = ty.pause(&mut app);
            ty.click(&mut app, middle(&tree, button));
            let tree = ty.pause(&mut app);
            assert_eq!(focused_text(&tree).as_ref(), Some(want), "{case}: {button}");
            let now = (on(&tree, "Undo"), on(&tree, "Redo"));
            assert_eq!(now, buttons, "{case}: after {button}");
            assert!(app.tabs[0].state() == state, "{case}: the document changed");
        }
        ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
        ty.pause(&mut app);
        assert!(app.tabs[0].state() == state, "{case}: something was kept");
    }
}

/// The tab's document as it would be saved now, read back from its bytes.
fn saved_pdf(t: &Tab) -> Pdf {
    Pdf::from_bytes(&t.pdf.clone().snapshot().unwrap(), None).unwrap()
}

/// The text of each page of the file at `path`, as Poppler's `pdftotext` reads it.
fn poppler_pages(path: &Path) -> Vec<String> {
    let out = limarepdf_core::child_seam::output(
        std::process::Command::new("pdftotext").args([path.as_os_str(), "-".as_ref()]),
    )
    .expect("pdftotext (Poppler) installed");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "pdftotext: {err}");
    // Each page ends with a form feed.
    let text = String::from_utf8_lossy(&out.stdout);
    let mut pages: Vec<String> = text.split('\u{c}').map(str::to_string).collect();
    pages.pop();
    pages
}

/// The first page's rotation in the tab's document as it would be saved now.
fn saved_rotation(t: &Tab) -> i64 {
    let pdf = saved_pdf(t);
    let page = pdf.doc.get_dictionary(pdf.page_ids()[0]).unwrap();
    page.get(b"Rotate").and_then(|o| o.as_i64()).unwrap_or(0)
}

/// Run the command `name` from the command palette, typed there.
fn from_palette(app: &mut App, ty: &Typist, name: &str) {
    ty.key(app, Key::P, CTRL_SHIFT);
    ty.text(app, name);
    ty.key(app, Key::Enter, egui::Modifiers::NONE);
    ty.pause(app);
}

/// Add text, type, Rotate clockwise from the palette: the text goes into the document
/// first, a step of its own, so the page turns with it on; Undo turns the page back
/// and keeps the text, and Undo again takes the text back (BUG-01, audit A20).
#[test]
fn new_text_is_kept_before_the_page_is_rotated() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let ty = Typist::new(&ctx);
    let (min, k) = ty.page(&mut app);
    app.act(&ctx, Act::Tool(Tool::Text));
    ty.click(&mut app, min + egui::vec2(100.0, 200.0) * k);
    ty.text(&mut app, "PendingAuditText");
    from_palette(&mut app, &ty, "Rotate clockwise");
    let typed = |app: &App| {
        saved_pdf(&app.tabs[0])
            .page_text(0)
            .contains("PendingAuditText")
    };
    let t = &app.tabs[0];
    assert_eq!(saved_rotation(t), 90);
    assert!(typed(&app), "the text was lost");
    assert!(t.ed.adding.is_none() && !t.ed.pending());
    app.act(&ctx, Act::Undo);
    assert_eq!(saved_rotation(&app.tabs[0]), 0);
    assert!(typed(&app), "Undo took the text back with the rotation");
    app.act(&ctx, Act::Undo);
    assert!(!typed(&app));
    // The change before the text is still there.
    assert_eq!(app.tabs[0].page_count(), 2);
    app.act(&ctx, Act::Redo);
    app.act(&ctx, Act::Redo);
    assert_eq!(saved_rotation(&app.tabs[0]), 90);
    assert!(typed(&app));
}

/// Each kind of typing goes into the document before a page command run from the
/// palette, and the command is a step of its own after it: Undo turns the page back and
/// keeps the typing (BUG-01).
#[test]
fn every_kind_of_typing_is_kept_before_a_page_command() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let note = typing_doc(&mut app, &ctx);
    let ty = Typist::new(&ctx);
    let cases = [
        "form field",
        "new note",
        "new text box",
        "new text",
        "line on the page",
        "comment in the inspector",
        "document title",
    ];
    for case in cases {
        start_typing(&mut app, &ty, case, note);
        ty.key(&mut app, Key::End, egui::Modifiers::NONE);
        ty.text(&mut app, "typed");
        from_palette(&mut app, &ty, "Rotate clockwise");
        let kept = |app: &App| {
            let pdf = saved_pdf(&app.tabs[0]);
            let comment = |text: &str| pdf.annotations().iter().any(|a| a.contents == text);
            let line = |text: &str| {
                let objs = pdf.page_objects(0).unwrap();
                objs.iter().any(|o| o.text.as_deref() == Some(text))
            };
            match case {
                "form field" => saved_field(&app.tabs[0], "name") == "typed",
                "new note" | "new text box" => comment("typed"),
                "new text" => line("typed"),
                "line on the page" => line("Ottertyped"),
                "comment in the inspector" => comment("Walrustyped"),
                _ => pdf.info().title.as_deref() == Some("Sealtyped"),
            }
        };
        let t = &app.tabs[0];
        assert_eq!(saved_rotation(t), 90, "{case}: not rotated");
        assert!(kept(&app), "{case}: the typing was lost");
        assert!(
            !t.ed.pending() && !t.typing_in_forms(),
            "{case}: still pending"
        );
        app.act(&ctx, Act::Undo);
        assert_eq!(saved_rotation(&app.tabs[0]), 0, "{case}: Undo");
        assert!(
            kept(&app),
            "{case}: Undo took the typing back with the rotation"
        );
    }
}

/// Text being added goes into the document before a change made on the tab itself
/// (pages reordered by dragging their thumbnails, a bookmark), and before the Crop
/// section shows the pages whole: each is drawn again without the text being typed.
#[test]
fn typing_is_kept_before_the_tab_changes_or_redraws_its_pages() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let ty = Typist::new(&ctx);
    let type_at = |app: &mut App, y: f32, text: &str| {
        let (min, k) = ty.page(app);
        app.act(&ctx, Act::Tool(Tool::Text));
        ty.click(app, min + egui::vec2(100.0, y) * k);
        ty.text(app, text);
    };
    let lines = |app: &App, page: usize| saved_pdf(&app.tabs[0]).page_text(page);
    type_at(&mut app, 200.0, "Walrus");
    assert!(app.tabs[0].edit(&ctx, |p| p.reorder(&[1, 0])));
    assert!(lines(&app, 1).contains("Walrus"), "the text was lost");
    // Steps of their own: Undo puts the pages back with the text on.
    app.act(&ctx, Act::Undo);
    assert!(lines(&app, 0).contains("Walrus"));
    type_at(&mut app, 300.0, "Seal");
    app.act(&ctx, Act::Crop);
    ty.pause(&mut app);
    assert!(app.tabs[0].crop_view());
    assert!(lines(&app, 0).contains("Seal"), "the text was lost");
}

/// Text typed on page 1, then a page command adding or removing other pages: page 1 is
/// drawn again with the text, not left showing how it looked before the typing until it
/// is scrolled away and back; a page left as it was keeps its picture (#438).
#[test]
fn the_page_typed_on_is_drawn_again_after_pages_are_added_or_removed() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    for case in ["Insert blank page", "Insert images", "Delete pages"] {
        let mut app = app_with(&ctx, 1);
        assert!(app.tabs[0].edit(&ctx, |p| p.insert_blank(2, 612.0, 792.0)));
        let ty = Typist::new(&ctx);
        let drawn = |app: &mut App, pages: &[usize]| {
            for _ in 0..1000 {
                if pages.iter().all(|&i| app.tabs[0].picture(i).is_some()) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                ty.frame(app, vec![]);
            }
            pages
                .iter()
                .map(|&i| app.tabs[0].picture(i))
                .collect::<Vec<_>>()
        };
        let (min, k) = ty.page(&mut app);
        app.act(&ctx, Act::Tool(Tool::Text));
        ty.click(&mut app, min + egui::vec2(100.0, 200.0) * k);
        ty.text(&mut app, "Narwhal");
        let before = drawn(&mut app, &[0, 1]);
        let (Some((typed_on, _)), Some((left, _))) = (before[0], before[1]) else {
            panic!("{case}: pages 1 and 2 weren't drawn");
        };
        // Page 2 is where it was, or after the page put in after page 1.
        let left_at = match case {
            "Insert blank page" => {
                from_palette(&mut app, &ty, "Insert blank page");
                2
            }
            "Insert images" => {
                // As the command does once the files are chosen and read.
                let t = &mut app.tabs[0];
                assert!(t.keep_typing(&ctx));
                let data = [(PathBuf::from("turned.jpg"), turned_photo())];
                assert!(t.arrange(&ctx, &[], |p| insert_images(p, 1, &data)));
                2
            }
            _ => {
                // As the command does with page 3 selected.
                let t = &mut app.tabs[0];
                assert!(t.keep_typing(&ctx));
                assert!(t.arrange(&ctx, &[], |p| p.delete_pages(&[2])));
                1
            }
        };
        let t = &app.tabs[0];
        assert!(saved_pdf(t).page_text(0).contains("Narwhal"), "{case}");
        assert!(
            t.picture(0)
                .is_none_or(|(id, again)| again || id != typed_on),
            "{case}: page 1 kept its picture from before the typing"
        );
        assert_eq!(
            t.picture(left_at).map(|(id, _)| id),
            Some(left),
            "{case}: page 2 drawn again"
        );
        let after = drawn(&mut app, &[0]);
        assert!(
            after[0].is_some_and(|(id, again)| id != typed_on && !again),
            "{case}: page 1 not drawn again"
        );
    }
}

/// Undo clicked in the commands while a new note is typed takes back its typing, as
/// Ctrl+Z does there, not the change before it (BUG-01, seen in batch 1); the note stays
/// open, and Redo brings the typing back. Once the note is kept, Undo takes it back
/// whole, and Redo brings it back (ENH-39; the user, batch 40's Q4).
#[test]
fn undo_on_the_toolbar_takes_back_a_note_being_typed() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let ty = Typist::new(&ctx);
    let (min, k) = ty.page(&mut app);
    app.act(&ctx, Act::Tool(Tool::Note));
    ty.click(&mut app, min + egui::vec2(100.0, 100.0) * k);
    ty.text(&mut app, "Walrus");
    let typed = |app: &App| app.tabs[0].ed.writing.as_ref().map(|w| w.text.clone());
    let tree = ty.pause(&mut app);
    ty.click(&mut app, middle(&tree, "Undo"));
    ty.pause(&mut app);
    let t = &app.tabs[0];
    assert_eq!(
        t.page_count(),
        2,
        "Undo took back the change before the note"
    );
    assert!(comments(&app).is_empty());
    assert_eq!(typed(&app).as_deref(), Some(""), "the note's typing");
    let tree = ty.pause(&mut app);
    ty.click(&mut app, middle(&tree, "Redo"));
    ty.pause(&mut app);
    assert_eq!(typed(&app).as_deref(), Some("Walrus"));
    // Kept, it is one change to take back.
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert_eq!(comments(&app), ["Walrus"]);
    ty.click(&mut app, middle(&tree, "Undo"));
    let tree = ty.pause(&mut app);
    assert!(comments(&app).is_empty() && app.tabs[0].ed.writing.is_none());
    assert_eq!(app.tabs[0].page_count(), 2);
    ty.click(&mut app, middle(&tree, "Redo"));
    ty.pause(&mut app);
    assert_eq!(comments(&app), ["Walrus"]);
}

/// Remove blank pages run while text is being added: the text goes into the document
/// before the job takes its copy, so the result has it. A result arriving while text is
/// typed is for a document that has changed since: the typing is kept and the result
/// is discarded, saying so (BUG-01).
#[test]
fn background_results_keep_what_is_being_typed() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let mut pdf = Pdf::new();
    for i in 0..3 {
        pdf.insert_blank(i, 612.0, 792.0).unwrap();
    }
    let font = FontChoice::default();
    pdf.add_text(0, (100.0, 100.0), "Walrus", font, 20.0, [0.0; 3])
        .unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let ty = Typist::new(&ctx);
    let type_at = |app: &mut App, y: f32, text: &str| {
        let (min, k) = ty.page(app);
        app.act(&ctx, Act::Tool(Tool::Text));
        ty.click(app, min + egui::vec2(100.0, y) * k);
        ty.text(app, text);
    };
    let page_text = |app: &App| saved_pdf(&app.tabs[0]).page_text(0);
    type_at(&mut app, 300.0, "Seal");
    from_palette(&mut app, &ty, "Remove blank pages");
    for _ in 0..500 {
        if !app.busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        ty.frame(&mut app, vec![]);
    }
    assert!(!app.busy, "the job didn't finish");
    assert_eq!(app.tabs[0].page_count(), 1);
    assert!(page_text(&app).contains("Seal"), "the text was lost");
    app.dialog = Dialog::None;
    // A result for the document as it is now, arriving while text is typed.
    let t = &app.tabs[0];
    let (tab, revision) = (t.id, t.revision);
    let mut other = saved_pdf(t);
    other.insert_blank(1, 612.0, 792.0).unwrap();
    type_at(&mut app, 400.0, "Otter");
    let result = Ok((other, true, "Done.".to_string()));
    let title = "Remove blank pages";
    let job = Loaded::Job {
        job: 0,
        tab,
        revision,
        title,
        name: app.tabs[0].name(),
        result,
    };
    app.tx.send(job).unwrap();
    ty.pause(&mut app);
    assert_eq!(app.tabs[0].page_count(), 1, "the result was applied");
    assert!(page_text(&app).contains("Otter"), "the text was lost");
    assert!(
        matches!(&app.dialog, Dialog::Message(_, m) if m.contains("changed while")),
        "nothing said"
    );
}

/// Names the folder of stand-ins for CUPS, for the tests run by [`rerun_with_cups`].
#[cfg(not(windows))]
const STAND_IN_CUPS: &str = "LIMAREPDF_TEST_STAND_IN_CUPS";

/// A new folder `name` holding the stand-in commands `scripts` (name, shell script).
#[cfg(not(windows))]
fn stand_in_cups(name: &str, scripts: &[(&str, &str)]) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("limarepdf-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, script) in scripts {
        let path = dir.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

/// The timing log (REL-07) by the whole route: a file opened and a key pressed with
/// `LIMAREPDF_TIMING` set are logged from the read to the first page drawn, and from the
/// key to the frame built after it. Run in a copy of the tests, as the log is the
/// process's.
#[test]
fn the_timing_log_follows_a_file_from_its_read_to_its_page_drawn() {
    let dir = test_dir("timing");
    let log = dir.join("timing.tsv");
    pages_file(&dir.join("doc.pdf"), 300.0, 2, None);
    let out = limarepdf_core::child_seam::output(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "app::tests::timed_with_the_log_on"])
            .args(["--ignored", "--test-threads=1", "--nocapture"])
            .env(timing::VAR, &log),
    )
    .unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
    let text = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
    let at = |event: &str, detail: &str| {
        let found = lines
            .iter()
            .position(|l| l[2] == event && l[3].starts_with(detail));
        found.unwrap_or_else(|| panic!("no {event} {detail} in\n{text}"))
    };
    assert_eq!(at("start", ""), 0);
    assert!(at("open start", "") < at("open end", ""));
    assert!(at("open end", "") < at("render start", "page 1"));
    assert!(at("render end", "page 1") < at("page drawn", "tab 1 page 1 at"));
    let key = at("input", "key Escape down");
    assert!(lines[key..].iter().any(|l| l[2] == "frame built"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The part of [`the_timing_log_follows_a_file_from_its_read_to_its_page_drawn`] run with
/// the log on; without it it does nothing.
#[test]
#[ignore = "run by the_timing_log_follows_a_file_from_its_read_to_its_page_drawn"]
fn timed_with_the_log_on() {
    let Some(log) = std::env::var_os(timing::VAR) else {
        return;
    };
    timing::start();
    assert!(timing::on());
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let doc = Path::new(&log).with_file_name("doc.pdf");
    open_and_wait(&mut app, &ctx, &doc, 1);
    // A frame as eframe runs it: the input through the hook, then the window.
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, TEST_HEIGHT),
            )),
            events,
            ..Default::default()
        };
        eframe::App::raw_input_hook(app, &ctx, &mut raw);
        let mut f = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut f));
        out.textures_delta.clear();
    };
    let drawn = || std::fs::read_to_string(&log).is_ok_and(|t| t.contains("\tpage drawn\t"));
    for _ in 0..500 {
        frame(&mut app, vec![]);
        if drawn() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(drawn(), "the first page was never drawn");
    frame(&mut app, vec![key_with(Key::Escape, Default::default())]);
}

/// Runs the ignored test `test` in a copy of the tests with the stand-ins in `dir` first
/// on its PATH, so no job reaches a real printer and the rest of the tests keep their
/// PATH. The printing service it would ask over IPP is a socket nothing listens on, so
/// the paper sizes come from the stand-in `lpoptions`.
#[cfg(not(windows))]
fn rerun_with_cups(dir: &Path, test: &str) {
    let path = std::env::var("PATH").unwrap_or_default();
    let out = limarepdf_core::child_seam::output(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test])
            .args(["--ignored", "--test-threads=1", "--nocapture"])
            .env("PATH", format!("{}:{path}", dir.display()))
            .env("CUPS_SERVER", dir.join("nothing.sock"))
            .env(STAND_IN_CUPS, dir),
    )
    .unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}

/// Print right after typing in a field prints what was typed, by the whole route: Ctrl+P
/// with the field still being typed in, the printers listed, Print pressed. A value the
/// field can't take stops Print first, with the typing kept. Run with stand-ins for
/// `lpstat` and `lp` (BUG-10, audit A08).
#[cfg(not(windows))]
#[test]
fn print_right_after_typing_prints_the_typed_value() {
    let lpstat = "#!/bin/sh\ncase \"$1\" in\n  -e) echo limarepdf-test ;;\n  \
                      -d) echo 'system default destination: limarepdf-test' ;;\nesac\n";
    let lp = "#!/bin/sh\ncat > \"$(dirname \"$0\")/job.pdf\"\n\
                  echo 'request id is limarepdf-test-1 (1 file(s))'\n";
    let lpoptions = "#!/bin/sh\necho 'PageSize/Media Size: *A4 Letter'\n";
    let dir = stand_in_cups(
        "print",
        &[("lpstat", lpstat), ("lp", lp), ("lpoptions", lpoptions)],
    );
    let job = dir.join("job.pdf");
    rerun_with_cups(&dir, "app::tests::print_with_stand_in_cups");
    let printed = Pdf::open(&job, None).expect("the job sent to lp");
    let text = printed.page_text(0);
    assert!(text.contains("Walrus"), "the job holds {text:?}");
    // On a sheet of the printer's default paper.
    let (w, h) = printed.page_size(0).unwrap();
    assert_eq!((w.round(), h.round()), (595.0, 842.0));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The part of [`print_right_after_typing_prints_the_typed_value`] run with the
/// stand-ins first on PATH; without them it does nothing.
#[cfg(not(windows))]
#[test]
#[ignore = "run by print_right_after_typing_prints_the_typed_value"]
fn print_with_stand_in_cups() {
    if std::env::var_os(STAND_IN_CUPS).is_none() {
        return;
    }
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, form_doc(&[("name", 1)]), None, None, false));
    let ty = Typist::new(&ctx);
    // Right-to-left text, which a field can't hold: Print stops, with the typing kept
    // in the field and the reason shown.
    ty.click_field(&mut app, "name", 0);
    ty.text(&mut app, "مرحبا");
    ty.key(&mut app, Key::P, CTRL);
    assert!(!matches!(app.dialog, Dialog::Print(..)), "Print opened");
    assert!(matches!(app.dialog, Dialog::Message(..)), "no reason given");
    let t = &app.tabs[0];
    assert!(t.ed.pending() && !t.dirty, "the typing wasn't kept");
    assert_eq!(saved_field(t, "name"), "");
    app.dialog = Dialog::None;
    let tree = ty.pause(&mut app);
    assert_eq!(focused_text(&tree).as_deref(), Some("مرحبا"));
    // Typed over, and Ctrl+P with the field still being typed in.
    ty.key(&mut app, Key::A, CTRL);
    ty.text(&mut app, "Walrus");
    ty.key(&mut app, Key::P, CTRL);
    assert!(matches!(app.dialog, Dialog::Print(..)), "Print didn't open");
    assert_eq!(saved_field(&app.tabs[0], "name"), "Walrus");
    wait_for(&mut app, &ctx, papers_found);
    click(&mut app, &ctx, "Print");
    // Its frames moved the clock on.
    ty.time.set(ty.time.get() + 10.0);
    for _ in 0..500 {
        if !app.busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        ty.frame(&mut app, vec![]);
    }
    let sent = "Sent 1 page to limarepdf-test.";
    assert!(
        matches!(&app.dialog, Dialog::Message(_, m) if m.starts_with(sent)),
        "{}",
        match &app.dialog {
            Dialog::Message(_, m) => m.as_str(),
            _ => "no message",
        }
    );
}

/// Whether Print is open with the printers found.
#[cfg(not(windows))]
fn print_ready(app: &App) -> bool {
    matches!(&app.dialog, Dialog::Print(_, s) if s.ready())
}

/// Whether Print is open with the chosen printer's paper sizes found, ready to print.
#[cfg(not(windows))]
fn papers_found(app: &App) -> bool {
    matches!(&app.dialog, Dialog::Print(_, s) if s.setup().is_some())
}

/// A stand-in `lpstat`. Listing the printers (`-e`), it waits the seconds in the file
/// `delay` beside it, if there is one, then fails if there is a file `fail`, or lists
/// the printers in `printers`. Naming the default (`-d`, asked last) it names the first,
/// and leaves a file `answered`.
#[cfg(not(windows))]
const SLOW_LPSTAT: &str = "#!/bin/sh\nd=$(dirname \"$0\")\ncase \"$1\" in\n  -e)\n    \
        [ -f \"$d/delay\" ] && sleep \"$(cat \"$d/delay\")\"\n    \
        [ -f \"$d/fail\" ] && { echo 'lpstat: scheduler is not running' >&2; exit 1; }\n    \
        cat \"$d/printers\" ;;\n  -d)\n    \
        echo \"system default destination: $(head -n 1 \"$d/printers\")\"\n    \
        touch \"$d/answered\" ;;\nesac\n";

/// Print opens at once while the printing service is slow to list the printers, and the
/// printers fill it in when found; a dialog closed meanwhile isn't opened again, and a
/// failure or no printers can be tried again (BUG-11, audit A04). Run with a stand-in
/// `lpstat`.
#[cfg(not(windows))]
#[test]
fn print_opens_while_printers_are_looked_for() {
    let dir = stand_in_cups("discovery", &[("lpstat", SLOW_LPSTAT)]);
    std::fs::write(dir.join("printers"), "limarepdf-test\n").unwrap();
    rerun_with_cups(&dir, "app::tests::print_discovery_with_stand_in_cups");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The part of [`print_opens_while_printers_are_looked_for`] run with the stand-in
/// first on PATH; without it it does nothing.
#[cfg(not(windows))]
#[test]
#[ignore = "run by print_opens_while_printers_are_looked_for"]
fn print_discovery_with_stand_in_cups() {
    use std::time::{Duration, Instant};
    let Some(dir) = std::env::var_os(STAND_IN_CUPS).map(PathBuf::from) else {
        return;
    };
    let set = |name: &str, text: Option<&str>| match text {
        Some(t) => std::fs::write(dir.join(name), t).unwrap(),
        None => {
            let _ = std::fs::remove_file(dir.join(name));
        }
    };
    // Waits for the search running to finish, and takes in its result.
    let answered = |app: &mut App, ctx: &egui::Context| {
        let marker = dir.join("answered");
        let start = Instant::now();
        while !marker.exists() {
            let late = start.elapsed() > Duration::from_secs(15);
            assert!(!late, "lpstat never answered");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::remove_file(&marker).unwrap();
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(10));
            app.poll_loads(ctx);
        }
    };
    let search = |app: &App| match &app.dialog {
        Dialog::Print(_, s) => s.search.clone(),
        _ => panic!("Print isn't open"),
    };
    // This dialog's search done: Print opens with the printers found earlier in the
    // session while it looks again (ENH-47).
    let done = |a: &App| match &a.dialog {
        Dialog::Print(_, s) => !matches!(s.search, dlg::Search::Running(_)) && s.listing.is_none(),
        _ => false,
    };
    let found = |app: &App| -> Vec<String> {
        match &app.dialog {
            Dialog::Print(_, s) => s.printers.iter().map(|p| p.name.clone()).collect(),
            _ => panic!("Print isn't open"),
        }
    };
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);

    // A service taking 4 s to list the printers: the dialog opens at once, looking.
    set("delay", Some("4"));
    let start = Instant::now();
    app.act(&ctx, Act::Print);
    let waited = start.elapsed();
    let quick = waited < Duration::from_secs(1);
    assert!(quick, "the window waited {waited:?} for printers");
    assert!(matches!(search(&app), dlg::Search::Running(_)));
    // Cancelled while looking: the printers found later open nothing.
    click(&mut app, &ctx, "Cancel");
    assert!(matches!(app.dialog, Dialog::None));
    answered(&mut app, &ctx);
    let reopened = !matches!(app.dialog, Dialog::None) || !app.waiting.is_empty();
    assert!(!reopened, "the printers found reopened Print");

    // Opened again: the printers fill the dialog in, the default chosen.
    set("delay", Some("1"));
    app.act(&ctx, Act::Print);
    wait_for(&mut app, &ctx, done);
    match &app.dialog {
        Dialog::Print(_, s) => {
            assert!(s.ready());
            let p = &s.printers[s.printer];
            assert!(p.name == "limarepdf-test" && p.default, "{p:?}");
        }
        _ => unreachable!(),
    }
    set("answered", None);
    click(&mut app, &ctx, "Cancel");

    // A search cancelled, and Print opened again: the first one's result, coming last,
    // leaves the new dialog as it is.
    set("delay", Some("3"));
    app.act(&ctx, Act::Print);
    click(&mut app, &ctx, "Cancel");
    // Started, the first search waits its 3 s.
    std::thread::sleep(Duration::from_millis(300));
    set("delay", None);
    app.act(&ctx, Act::Print);
    wait_for(&mut app, &ctx, done);
    assert_eq!(found(&app), ["limarepdf-test"]);
    set("answered", None);
    set("printers", Some("stale\n"));
    answered(&mut app, &ctx);
    let stale = found(&app) != ["limarepdf-test"];
    assert!(!stale, "an earlier search filled the dialog");
    set("printers", Some("limarepdf-test\n"));
    click(&mut app, &ctx, "Cancel");

    // A service that fails: why, and Try again lists the printers.
    set("fail", Some(""));
    app.act(&ctx, Act::Print);
    wait_for(&mut app, &ctx, done);
    match search(&app) {
        dlg::Search::Failed(why) => assert!(why.contains("scheduler is not running"), "{why}"),
        s => panic!("{s:?}"),
    }
    set("fail", None);
    click(&mut app, &ctx, "Try again");
    assert!(matches!(search(&app), dlg::Search::Running(_)));
    wait_for(&mut app, &ctx, done);
    assert_eq!(found(&app), ["limarepdf-test"]);
    set("answered", None);
    click(&mut app, &ctx, "Cancel");

    // No printers set up: said, and Try again finds one added meanwhile.
    set("printers", Some(""));
    app.act(&ctx, Act::Print);
    wait_for(&mut app, &ctx, done);
    assert!(found(&app).is_empty() && search(&app) == dlg::Search::Done);
    set("printers", Some("limarepdf-test\n"));
    click(&mut app, &ctx, "Try again");
    wait_for(&mut app, &ctx, done);
    assert_eq!(found(&app), ["limarepdf-test"]);
    set("answered", None);
    click(&mut app, &ctx, "Cancel");

    // The window closed while looking: Quit is asked first, the printers fill in the
    // dialog waiting, and it is back after Cancel.
    set("delay", Some("1"));
    app.act(&ctx, Act::Print);
    close_window(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::ConfirmClose(_, true)));
    let waits_ready = |a: &App| matches!(a.waiting.front(), Some(Dialog::Print(_, s)) if s.ready());
    wait_for(&mut app, &ctx, waits_ready);
    click(&mut app, &ctx, "Cancel");
    assert!(print_ready(&app), "Print isn't back");
}

/// ENH-14: Print preview opens Print, which asks for the chosen printer's paper sizes as
/// soon as the printers are found, and for another printer's when it is chosen; the
/// paper, orientation and scale chosen reach `lp` and the sheets sent, and are
/// remembered: the paper for each printer. Run with stand-ins for `lpstat`, `lpoptions`
/// and `lp`, which keeps its arguments.
#[cfg(not(windows))]
#[test]
fn print_sends_the_page_setup_chosen() {
    let lpstat = "#!/bin/sh\ncase \"$1\" in\n  -e) printf 'limarepdf-test\\nsecond\\n' ;;\n  \
                      -d) echo 'system default destination: limarepdf-test' ;;\nesac\n";
    let lpoptions = "#!/bin/sh\ncase \"$2\" in\n  \
                         second) echo 'PageSize/Media Size: Letter *Legal' ;;\n  \
                         *) echo 'PageSize/Media Size: *A4 Letter Legal' ;;\nesac\n";
    let lp = "#!/bin/sh\nd=$(dirname \"$0\")\nprintf '%s\\n' \"$@\" > \"$d/args\"\n\
                  cat > \"$d/job.pdf\"\necho 'request id is limarepdf-test-2 (1 file(s))'\n";
    let dir = stand_in_cups(
        "page-setup",
        &[("lpstat", lpstat), ("lpoptions", lpoptions), ("lp", lp)],
    );
    rerun_with_cups(&dir, "app::tests::page_setup_with_stand_in_cups");
    let args = std::fs::read_to_string(dir.join("args")).expect("lp's arguments");
    let args: Vec<&str> = args.lines().collect();
    let given = |o: &str| args.windows(2).any(|a| a == ["-o", o]);
    assert!(given("media=Letter"), "{args:?}");
    assert!(given("print-scaling=none"), "{args:?}");
    let printed = Pdf::open(dir.join("job.pdf"), None).expect("the job sent to lp");
    // A sheet of Letter, the page on it at half its size, turned a quarter turn.
    let (w, h) = printed.page_size(0).unwrap();
    assert_eq!((w.round(), h.round()), (612.0, 792.0));
    let page = printed.page_ids()[0];
    let content = printed.doc.get_page_content(page);
    let content = String::from_utf8_lossy(&content);
    let half_turned = content.contains("0.0000 0.5000 -0.5000 0.0000");
    assert!(half_turned, "{content}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The part of [`print_sends_the_page_setup_chosen`] run with the stand-ins first on
/// PATH; without them it does nothing.
#[cfg(not(windows))]
#[test]
#[ignore = "run by print_sends_the_page_setup_chosen"]
fn page_setup_with_stand_in_cups() {
    if std::env::var_os(STAND_IN_CUPS).is_none() {
        return;
    }
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let paper_id = |app: &App| match &app.dialog {
        Dialog::Print(_, s) => s.setup().map(|p| p.paper.id),
        _ => panic!("Print isn't open"),
    };
    app.act(&ctx, Act::PrintPreview);
    let opened = matches!(app.dialog, Dialog::Print(..));
    assert!(opened, "Print preview opened nothing");
    wait_for(&mut app, &ctx, papers_found);
    // The printer's default.
    assert_eq!(paper_id(&app).as_deref(), Some("A4"));
    // Another printer chosen: its paper sizes asked for, its default chosen.
    if let Dialog::Print(_, s) = &mut app.dialog {
        s.printer = 1;
    }
    let asked = |a: &App| matches!(&a.dialog, Dialog::Print(_, s) if s.papers_wanted().is_none());
    dialogs_until(&mut app, &ctx, asked);
    wait_for(&mut app, &ctx, papers_found);
    assert_eq!(paper_id(&app).as_deref(), Some("Legal"));
    // Back to the first, Letter, held sideways, at half size.
    if let Dialog::Print(_, s) = &mut app.dialog {
        s.printer = 0;
    }
    dialogs_until(&mut app, &ctx, asked);
    wait_for(&mut app, &ctx, papers_found);
    if let Dialog::Print(_, s) = &mut app.dialog {
        let dlg::Papers::Found(_, list) = &s.papers else {
            panic!("{:?}", s.papers);
        };
        s.paper = list.papers.iter().position(|p| p.id == "Letter").unwrap();
        s.orientation = print::Orientation::Landscape;
        s.percent = 50;
        s.scale = print::Scale::Custom(50);
    }
    click(&mut app, &ctx, "Print");
    for _ in 0..500 {
        if !app.busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.poll_loads(&ctx);
    }
    let said = match &app.dialog {
        Dialog::Message(_, m) => m.clone(),
        _ => "no message".into(),
    };
    let n = app.tabs[0].page_count();
    let sent = format!(
        "Sent {} to limarepdf-test.",
        plural(n, "1 page", "{n} pages")
    );
    assert!(said.starts_with(&sent), "{said}");
    // Remembered: the paper for the printer, the orientation and the scale.
    let s = &app.settings;
    assert_eq!(s.print_papers["limarepdf-test"], "Letter");
    // Not the printer only looked at.
    assert!(!s.print_papers.contains_key("second"));
    assert_eq!(s.print_orientation, print::Orientation::Landscape);
    assert_eq!(s.print_scale, print::Scale::Custom(50));
    app.dialog = Dialog::None;
    app.act(&ctx, Act::Print);
    wait_for(&mut app, &ctx, papers_found);
    assert_eq!(paper_id(&app).as_deref(), Some("Letter"));
    match &app.dialog {
        Dialog::Print(_, s) => {
            assert_eq!(s.orientation, print::Orientation::Landscape);
            assert_eq!((s.scale, s.percent), (print::Scale::Custom(50), 50));
        }
        _ => unreachable!(),
    }
}

/// NEW-05: pages per sheet as chosen in Print reach the sheets sent, and are
/// remembered: both pages on one sheet, each a drawing of its own. Run with stand-ins
/// for `lpstat`, `lpoptions` and `lp`, which keeps the job.
#[cfg(not(windows))]
#[test]
fn print_sends_several_pages_a_sheet() {
    let lpstat = "#!/bin/sh\ncase \"$1\" in\n  -e) echo limarepdf-test ;;\n  \
                      -d) echo 'system default destination: limarepdf-test' ;;\nesac\n";
    let lpoptions = "#!/bin/sh\necho 'PageSize/Media Size: *Letter A4'\n";
    let lp = "#!/bin/sh\ncat > \"$(dirname \"$0\")/job.pdf\"\n\
                  echo 'request id is limarepdf-test-4 (1 file(s))'\n";
    let dir = stand_in_cups(
        "several-a-sheet",
        &[("lpstat", lpstat), ("lpoptions", lpoptions), ("lp", lp)],
    );
    rerun_with_cups(&dir, "app::tests::several_a_sheet_with_stand_in_cups");
    let printed = Pdf::open(dir.join("job.pdf"), None).expect("the job sent to lp");
    assert_eq!(printed.page_count(), 1);
    let objects = printed.page_objects(0).unwrap();
    let form = limarepdf_core::ObjectKind::Form;
    assert_eq!(objects.iter().filter(|o| o.kind == form).count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// NEW-05: a booklet chosen in Print reaches the sheets sent, both sides flipped on the
/// short edge whatever Print on says; the booklet and its binding are remembered, the
/// sides to print not. Run with stand-ins for `lpstat`, `lpoptions` and `lp`, which
/// keeps the job and its arguments.
#[cfg(not(windows))]
#[test]
fn print_sends_a_booklet() {
    let lpstat = "#!/bin/sh\ncase \"$1\" in\n  -e) echo limarepdf-test ;;\n  \
                      -d) echo 'system default destination: limarepdf-test' ;;\nesac\n";
    let lpoptions = "#!/bin/sh\necho 'PageSize/Media Size: *Letter A4'\n";
    let lp = "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args.txt\"\n\
                  cat > \"$(dirname \"$0\")/job.pdf\"\n\
                  echo 'request id is limarepdf-test-5 (1 file(s))'\n";
    let dir = stand_in_cups(
        "booklet",
        &[("lpstat", lpstat), ("lpoptions", lpoptions), ("lp", lp)],
    );
    rerun_with_cups(&dir, "app::tests::booklet_with_stand_in_cups");
    let printed = Pdf::open(dir.join("job.pdf"), None).expect("the job sent to lp");
    // Two pages: the first on the front, the second on the back, the rest blank.
    assert_eq!(printed.page_count(), 2);
    let form = limarepdf_core::ObjectKind::Form;
    for i in 0..2 {
        let objects = printed.page_objects(i).unwrap();
        assert_eq!(objects.iter().filter(|o| o.kind == form).count(), 1, "{i}");
    }
    let args = std::fs::read_to_string(dir.join("args.txt")).unwrap();
    assert!(args.contains("sides=two-sided-short-edge\n"), "{args}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The part of [`print_sends_a_booklet`] run with the stand-ins first on PATH; without
/// them it does nothing.
#[cfg(not(windows))]
#[test]
#[ignore = "run by print_sends_a_booklet"]
fn booklet_with_stand_in_cups() {
    if std::env::var_os(STAND_IN_CUPS).is_none() {
        return;
    }
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Print);
    wait_for(&mut app, &ctx, papers_found);
    if let Dialog::Print(_, s) = &mut app.dialog {
        s.sides = print::Sides::LongEdge;
        s.booklet = true;
        s.binding = print::Binding::Right;
    }
    click(&mut app, &ctx, "Print");
    for _ in 0..500 {
        if !app.busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.poll_loads(&ctx);
    }
    assert!(app.settings.print_booklet);
    assert_eq!(app.settings.print_binding, print::Binding::Right);
    app.dialog = Dialog::None;
    app.act(&ctx, Act::Print);
    match &app.dialog {
        Dialog::Print(_, s) => {
            assert!(s.booklet && s.binding == print::Binding::Right);
            assert_eq!(s.booklet_sides, print::BookletSides::Both);
        }
        _ => panic!("Print isn't open"),
    }
}

/// The part of [`print_sends_several_pages_a_sheet`] run with the stand-ins first on
/// PATH; without them it does nothing.
#[cfg(not(windows))]
#[test]
#[ignore = "run by print_sends_several_pages_a_sheet"]
fn several_a_sheet_with_stand_in_cups() {
    if std::env::var_os(STAND_IN_CUPS).is_none() {
        return;
    }
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Print);
    wait_for(&mut app, &ctx, papers_found);
    let two = print::PerSheet {
        pages: 2,
        order: print::PageOrder::Down,
        borders: true,
    };
    if let Dialog::Print(_, s) = &mut app.dialog {
        s.per_sheet = two;
    }
    click(&mut app, &ctx, "Print");
    for _ in 0..500 {
        if !app.busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.poll_loads(&ctx);
    }
    assert_eq!(app.settings.print_per_sheet, two);
    app.dialog = Dialog::None;
    app.act(&ctx, Act::Print);
    match &app.dialog {
        Dialog::Print(_, s) => assert_eq!(s.per_sheet, two),
        _ => panic!("Print isn't open"),
    }
}

/// ENH-47: Print opens ready with the printers and paper sizes found earlier in the
/// session while it looks again: a printer added meanwhile joins the list, the printer
/// chosen kept. The printer last printed to is chosen in a new session. Run with stand-ins
/// for `lpstat` (slow), `lpoptions` and `lp`.
#[cfg(not(windows))]
#[test]
fn print_opens_ready_with_the_printers_found_before() {
    let lpoptions = "#!/bin/sh\necho 'PageSize/Media Size: *A4 Letter'\n";
    let lp = "#!/bin/sh\ncat > /dev/null\necho 'request id is limarepdf-test-3 (1 file(s))'\n";
    let scripts = [
        ("lpstat", SLOW_LPSTAT),
        ("lpoptions", lpoptions),
        ("lp", lp),
    ];
    let dir = stand_in_cups("session", &scripts);
    std::fs::write(dir.join("printers"), "limarepdf-test\n").unwrap();
    rerun_with_cups(&dir, "app::tests::printers_kept_with_stand_in_cups");
    let _ = std::fs::remove_dir_all(&dir);
}

/// ENH-47: printers listed at once fill Print in, ready, the fuller list after them
/// joining it with the choice kept; the session keeps the latest search's list, not an
/// earlier search's coming late.
#[test]
fn printers_listed_at_once_are_joined_by_the_rest() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    let p = |name: &str, default| print::Printer {
        name: name.into(),
        default,
    };
    // Their paper sizes known, so the system isn't asked.
    let letter = print::Paper {
        id: "na_letter_8.5x11in".into(),
        label: "Letter (8.5 × 11 in)".into(),
        size: (612.0, 792.0),
        margins: None,
    };
    for name in ["Office", "Hall"] {
        let list = print::PaperList {
            papers: vec![letter.clone()],
            default: Some(0),
        };
        app.papers_known.insert(name.into(), list);
    }
    let print = dlg::Print::looking(41, "test.pdf".into());
    app.dialog = Dialog::Print(app.asked(), Box::new(print));
    let send = |app: &mut App, search, list: Vec<print::Printer>, last| {
        let found = Loaded::Printers(search, Ok(list), last);
        app.tx.send(found).unwrap();
        app.poll_loads(&ctx);
    };
    fn print_of(app: &App) -> &dlg::Print {
        match &app.dialog {
            Dialog::Print(_, s) => s,
            _ => panic!("Print isn't open"),
        }
    }
    send(&mut app, 41, vec![p("Office", true)], false);
    let s = print_of(&app);
    assert!(s.ready() && s.listing == Some(41) && s.setup().is_some());
    let both = vec![p("Office", true), p("Hall", false)];
    send(&mut app, 41, both, true);
    let s = print_of(&app);
    assert_eq!((s.printers.len(), s.printer, s.listing), (2, 0, None));
    assert_eq!(app.printers_known.as_ref().map(|k| k.1.len()), Some(2));
    // An earlier search's list, coming late, leaves the dialog and the session's alone.
    send(&mut app, 40, vec![p("Stale", true)], true);
    assert_eq!(print_of(&app).printers.len(), 2);
    assert_eq!(app.printers_known.as_ref().map(|k| k.0), Some(41));
}

/// The part of [`print_opens_ready_with_the_printers_found_before`] run with the
/// stand-ins first on PATH; without them it does nothing.
#[cfg(not(windows))]
#[test]
#[ignore = "run by print_opens_ready_with_the_printers_found_before"]
fn printers_kept_with_stand_in_cups() {
    use std::time::{Duration, Instant};
    let Some(dir) = std::env::var_os(STAND_IN_CUPS).map(PathBuf::from) else {
        return;
    };
    fn print_of(app: &App) -> &dlg::Print {
        match &app.dialog {
            Dialog::Print(_, s) => s,
            _ => panic!("Print isn't open"),
        }
    }
    let names = |app: &App| -> Vec<String> {
        let printers = &print_of(app).printers;
        printers.iter().map(|p| p.name.clone()).collect()
    };
    let chosen = |app: &App| print_of(app).printers[print_of(app).printer].name.clone();
    let set = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let settings = dir.join("settings.txt");
    let new_app = || {
        let kept = Settings::from_file(Some(settings.clone()));
        let mut app = App::with(kept, Recent::from_file(None));
        let mut pdf = Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        assert!(app.add_tab(&ctx, pdf, None, None, false));
        app
    };

    // The first time, Print waits for the printers (a second here).
    let mut app = new_app();
    set("delay", "1");
    app.act(&ctx, Act::Print);
    assert!(!print_ready(&app), "printers before lpstat answered");
    wait_for(&mut app, &ctx, papers_found);
    click(&mut app, &ctx, "Cancel");

    // Opened again: ready at once with the printers and paper sizes found, while lpstat
    // is asked again; a printer added meanwhile joins the list, the choice kept.
    set("delay", "3");
    set("printers", "limarepdf-test\nsecond\n");
    let start = Instant::now();
    app.act(&ctx, Act::Print);
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(papers_found(&app), "Print isn't ready at once");
    assert_eq!(names(&app), ["limarepdf-test"]);
    let refreshed = |a: &App| matches!(&a.dialog, Dialog::Print(_, s) if s.listing.is_none());
    wait_for(&mut app, &ctx, refreshed);
    assert_eq!(names(&app), ["limarepdf-test", "second"]);
    assert_eq!(chosen(&app), "limarepdf-test");

    // The other printer chosen and printed to: remembered.
    set("delay", "0");
    if let Dialog::Print(_, s) = &mut app.dialog {
        s.printer = 1;
    }
    dialogs_until(&mut app, &ctx, papers_found);
    click(&mut app, &ctx, "Print");
    for _ in 0..500 {
        if !app.busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.poll_loads(&ctx);
    }
    let said = match &app.dialog {
        Dialog::Message(_, m) => m.clone(),
        _ => "no message".into(),
    };
    assert!(said.starts_with("Sent 1 page to second."), "{said}");
    assert_eq!(app.settings.print_printer.as_deref(), Some("second"));

    // A new session: the printer last printed to, not the default.
    let mut app = new_app();
    app.act(&ctx, Act::Print);
    wait_for(&mut app, &ctx, papers_found);
    assert_eq!(chosen(&app), "second");
}

/// Draws the dialogs, taking in background results, until `done`, for a few seconds at
/// most.
#[cfg(not(windows))]
fn dialogs_until(app: &mut App, ctx: &egui::Context, done: impl Fn(&App) -> bool) {
    for _ in 0..500 {
        app.poll_loads(ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.dialogs(ui.ctx()));
        out.textures_delta.clear();
        if done(app) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("never done");
}

/// Add a tab of `n` blank pages, with nothing unsaved, and bring it to the front.
fn pages_tab(app: &mut App, ctx: &egui::Context, n: usize) {
    let mut pdf = Pdf::new();
    for i in 0..n {
        pdf.insert_blank(i, 612.0, 792.0).unwrap();
    }
    assert!(app.add_tab(ctx, pdf, None, None, false));
}

/// Where the undo toast's Undo button is, when one is shown: the button called Undo in
/// the window's lower half (the toolbar's is at the top).
fn toast_undo(tree: &egui::accesskit::TreeUpdate) -> Option<egui::Pos2> {
    tree.nodes
        .iter()
        .filter(|(_, n)| n.role() == egui::accesskit::Role::Button && n.label() == Some("Undo"))
        .filter_map(|(_, n)| n.bounds())
        .find(|b| b.y0 > 400.0)
        .map(|b| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
}

/// Whether a label in the window starts with `text`.
fn shows(tree: &egui::accesskit::TreeUpdate, text: &str) -> bool {
    tree.nodes
        .iter()
        .any(|(_, n)| n.value().is_some_and(|v| v.starts_with(text)))
}

/// Whether the status bar says `text`, among what else it says.
fn status_says(tree: &egui::accesskit::TreeUpdate, text: &str) -> bool {
    tree.nodes
        .iter()
        .any(|(_, n)| n.value().is_some_and(|v| v.split(" · ").any(|s| s == text)))
}

/// A notice's Undo takes back its own change only: after a page is deleted in one
/// document, the other offers no Undo that would take back its own edit; back in the
/// first soon after, the notice and its Undo are there again. Both files saved and read
/// back hold what was done (BUG-02, audit A19).
#[test]
fn a_notice_undoes_its_own_change_in_its_own_tab() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    pages_tab(&mut app, &ctx, 12);
    pages_tab(&mut app, &ctx, 12);
    let ty = Typist::new(&ctx);
    // In the second document the first page turned; in the first, page 1 deleted.
    ty.frame(&mut app, vec![]);
    app.act(&ctx, Act::RotR);
    app.active = 0;
    app.act(&ctx, Act::Delete);
    let tree = ty.pause(&mut app);
    assert!(shows(&tree, "Deleted page 1"), "no notice");
    assert!(toast_undo(&tree).is_some(), "no Undo in the notice");
    assert!(node(&tree, "Dismiss").is_some(), "Dismiss has no name");
    // In the second document, no Undo there takes back its turn.
    app.active = 1;
    let tree = ty.pause(&mut app);
    if let Some(undo) = toast_undo(&tree) {
        ty.click(&mut app, undo);
    }
    assert_eq!(saved_rotation(&app.tabs[1]), 90, "the turn was undone");
    assert_eq!(app.tabs[0].page_count(), 11);
    // Back in the first: the notice's Undo brings the page back.
    app.active = 0;
    let tree = ty.pause(&mut app);
    assert!(shows(&tree, "Deleted page 1"), "the notice is gone");
    ty.click(&mut app, toast_undo(&tree).expect("no Undo in the notice"));
    assert_eq!(app.tabs[0].page_count(), 12);
    let dir = std::env::temp_dir();
    let paths = ["a", "b"].map(|n| {
        dir.join(format!(
            "limarepdf-app-{}-notice-{n}.pdf",
            std::process::id()
        ))
    });
    for (i, path) in paths.iter().enumerate() {
        app.active = i;
        app.tabs[i].path = Some(path.clone());
        app.act(&ctx, Act::Save);
    }
    saves_done(&mut app, &ctx);
    let back = paths.map(|p| {
        let pdf = Pdf::open(&p, None).unwrap();
        let _ = std::fs::remove_file(&p);
        pdf
    });
    assert_eq!(back[0].page_ids().len(), 12);
    assert_eq!(back[1].page_ids().len(), 12);
    let page = back[1].doc.get_dictionary(back[1].page_ids()[0]).unwrap();
    let turn = page.get(b"Rotate").and_then(|o| o.as_i64()).unwrap_or(0);
    assert_eq!(turn, 90, "the saved turn");
}

/// The notice and its Undo go once its change isn't the last thing in its tab: after
/// another edit, Undo, Undo and Redo, starting to type, or the tab closing; also after
/// too long in another tab (BUG-02, audit A19).
#[test]
fn a_notice_goes_once_its_change_is_not_the_last() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    type Then = fn(&mut App, &egui::Context, &Typist);
    let cases: [(&str, Then); 6] = [
        ("another edit", |app, ctx, _| app.act(ctx, Act::RotR)),
        ("Undo", |app, ctx, _| app.act(ctx, Act::Undo)),
        ("Undo and Redo", |app, ctx, _| {
            app.act(ctx, Act::Undo);
            app.act(ctx, Act::Redo);
        }),
        ("typing", |app, ctx, ty| {
            app.act(ctx, Act::Tool(Tool::Text));
            let tree = ty.frame(app, vec![]);
            let (page, _) = node(&tree, "Page 1").expect("the page");
            ty.click(app, page.center());
            ty.text(app, "Walrus");
            assert!(app.tabs[1].ed.pending(), "nothing typed");
        }),
        ("closing the tab", |app, _, _| app.close_tab(1)),
        ("a long wait in another tab", |app, _, ty| {
            app.active = 0;
            ty.frame(app, vec![]);
            ty.time.set(ty.time.get() + 40.0);
            ty.frame(app, vec![]);
            app.active = 1;
        }),
    ];
    let ty = Typist::new(&ctx);
    for (case, then) in cases {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        pages_tab(&mut app, &ctx, 3);
        pages_tab(&mut app, &ctx, 3);
        ty.frame(&mut app, vec![]);
        app.act(&ctx, Act::Delete);
        let tree = ty.frame(&mut app, vec![]);
        assert!(toast_undo(&tree).is_some(), "{case}: no notice");
        then(&mut app, &ctx, &ty);
        let tree = ty.frame(&mut app, vec![]);
        let tree = match toast_undo(&tree) {
            Some(_) => tree,
            None => ty.frame(&mut app, vec![]),
        };
        assert!(!shows(&tree, "Deleted page"), "{case}: the notice stayed");
        assert!(toast_undo(&tree).is_none(), "{case}: Undo still offered");
    }
}

/// A notice waits while its tab is behind another: back within the wait, it shows for
/// what it had left, at least a few seconds, then goes (BUG-02).
#[test]
fn a_notice_waits_while_its_tab_is_behind() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    pages_tab(&mut app, &ctx, 3);
    pages_tab(&mut app, &ctx, 3);
    let ty = Typist::new(&ctx);
    let shown = |app: &mut App| toast_undo(&ty.frame(app, vec![])).is_some();
    ty.frame(&mut app, vec![]);
    app.act(&ctx, Act::Delete);
    ty.frame(&mut app, vec![]);
    app.active = 0;
    ty.frame(&mut app, vec![]);
    ty.time.set(ty.time.get() + 20.0);
    assert!(!shown(&mut app), "shown in the other tab");
    app.active = 1;
    assert!(shown(&mut app), "gone after 20 seconds");
    ty.time.set(ty.time.get() + 2.0);
    assert!(shown(&mut app), "gone at once");
    ty.time.set(ty.time.get() + 5.0);
    assert!(!shown(&mut app), "never goes");
}

/// A notice about nothing done offers no Undo, which would take back the change before
/// it (audit A19).
#[test]
fn a_notice_about_nothing_done_offers_no_undo() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    for act in [Act::ApplyRedactions, Act::FinishSigning] {
        // A tab with a change to undo.
        let mut app = app_with(&ctx, 1);
        app.act(&ctx, act);
        let tree = ty.frame(&mut app, vec![]);
        assert!(shows(&tree, "There "), "{act:?}: no notice");
        assert!(toast_undo(&tree).is_none(), "{act:?}: Undo offered");
    }
}

/// Three tabs of one page, a.pdf, b.pdf and c.pdf, with nothing unsaved; their ids.
fn named_tabs(app: &mut App, ctx: &egui::Context) -> Vec<u64> {
    for n in ["a", "b", "c"] {
        pages_tab(app, ctx, 1);
        let path = PathBuf::from(format!("/nonexistent/{n}.pdf"));
        app.tabs.last_mut().unwrap().path = Some(path);
    }
    app.tabs.iter().map(|t| t.id).collect()
}

/// Click the close button on the tab called `title` ("a.pdf *" when it has unsaved
/// changes, as [`Tab::title`] says), as a user would.
fn close_by_button(app: &mut App, ctx: &egui::Context, title: &str) {
    let tree = settle(app, ctx);
    let name = title.trim_end_matches(" *");
    let (r, _) = node(&tree, &format!("Close {name}")).expect("the close button");
    window(app, ctx, 1400.0, click_at(r.center()));
    settle(app, ctx);
}

/// Closing a tab behind the one in front leaves that one in front; closing the one in
/// front brings the next, or the one before when it was the last (BUG-09, audit A02).
#[test]
fn closing_a_tab_keeps_the_one_in_front() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let names = ["a.pdf", "b.pdf", "c.pdf"];
    // The tab in front, the one closed, and the one in front then.
    let cases = [
        (0, 2, 0),
        (2, 0, 2),
        (1, 2, 1),
        (1, 0, 1),
        (1, 1, 2),
        (2, 2, 1),
    ];
    for (front, closed, then) in cases {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        let ids = named_tabs(&mut app, &ctx);
        app.active = front;
        close_by_button(&mut app, &ctx, names[closed]);
        let case = format!("{} in front, {} closed", names[front], names[closed]);
        let gone = app.tabs.iter().all(|t| t.id != ids[closed]);
        assert!(gone, "{case}: not closed");
        assert_eq!(app.tabs.len(), 2, "{case}");
        assert_eq!(app.tabs[app.active].id, ids[then], "{case}");
    }
}

/// Closing the only tab by its close button leaves the start screen, without the rest
/// of the frame reaching for the tab just closed; and three tabs closed by their buttons
/// one after another, in every order, leave none (the delta audit's DA01).
#[test]
fn closing_every_tab_by_its_button_leaves_the_start_screen() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    pages_tab(&mut app, &ctx, 1);
    app.tabs[0].path = Some(PathBuf::from("/nonexistent/a.pdf"));
    close_by_button(&mut app, &ctx, "a.pdf");
    assert!(app.tabs.is_empty());
    let tree = settle(&mut app, &ctx);
    assert!(node(&tree, "Open PDF…").is_some(), "no start screen");
    let names = ["a.pdf", "b.pdf", "c.pdf"];
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for (front, order) in (0..3).flat_map(|f| orders.iter().map(move |o| (f, o))) {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        named_tabs(&mut app, &ctx);
        app.active = front;
        for (closed, &i) in order.iter().enumerate() {
            close_by_button(&mut app, &ctx, names[i]);
            assert_eq!(app.tabs.len(), 2 - closed, "{front} in front, {order:?}");
            assert!(app.active < app.tabs.len().max(1));
        }
    }
}

/// The only tab, unsaved, closed by its button: Cancel keeps it, Discard closes it,
/// and Save saves it and then closes it, leaving the start screen (DA01). The save is
/// written on its thread (ENH-35), here held as a slow disk would: the tab stays until
/// it is written, however long that takes (macOS and Windows CI were slower than the
/// test's frames, after 0.10.0).
#[test]
fn closing_the_only_unsaved_tab_by_its_button() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let dir = test_dir("close-only");
    let file = dir.join("a.pdf");
    for answer in ["Cancel", "Discard", "Save"] {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        unsaved_tab(&mut app, &ctx, Some(file.clone()));
        close_by_button(&mut app, &ctx, "a.pdf *");
        let asked = matches!(app.dialog, Dialog::ConfirmClose(..));
        assert!(asked, "{answer}: didn't ask");
        let (go, gate) = channel();
        app.save_gate = Some(gate);
        click(&mut app, &ctx, answer);
        settle(&mut app, &ctx);
        if answer == "Save" {
            assert_eq!(app.tabs.len(), 1, "closed before it was saved");
            go.send(()).unwrap();
            saves_done(&mut app, &ctx);
            settle(&mut app, &ctx);
        }
        assert_eq!(app.tabs.is_empty(), answer != "Cancel", "{answer}");
        assert_eq!(file.exists(), answer == "Save", "{answer}");
        if answer == "Cancel" {
            assert!(app.tabs[0].dirty, "Cancel lost the changes");
        }
    }
    assert_eq!(pages_in(&file), 2, "not saved");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Closing an unsaved tab behind the one in front asks about it from there, and the
/// one in front stays: Cancel changes nothing, Discard closes it, also when another
/// file finished opening meanwhile (BUG-09, audit A02).
#[test]
fn closing_an_unsaved_tab_behind_asks_and_keeps_the_one_in_front() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let ids = named_tabs(&mut app, &ctx);
    app.tabs[2].dirty = true;
    app.active = 0;
    close_by_button(&mut app, &ctx, "c.pdf *");
    assert!(matches!(app.dialog, Dialog::ConfirmClose(..)), "didn't ask");
    assert_eq!(app.active, 0, "the tab asked about came to the front");
    click(&mut app, &ctx, "Cancel");
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(app.tabs.len(), 3, "Cancel closed a tab");
    assert_eq!(app.active, 0, "Cancel changed the tab in front");
    close_by_button(&mut app, &ctx, "c.pdf *");
    click(&mut app, &ctx, "Discard");
    let left: Vec<u64> = app.tabs.iter().map(|t| t.id).collect();
    assert_eq!(left, ids[..2]);
    assert_eq!(app.active, 0, "Discard changed the tab in front");
    // A file finishes opening while the question is open: it comes to the front, and
    // stays there.
    app.tabs[1].dirty = true;
    close_by_button(&mut app, &ctx, "b.pdf *");
    assert!(matches!(app.dialog, Dialog::ConfirmClose(..)), "didn't ask");
    pages_tab(&mut app, &ctx, 1);
    let opened = app.tabs[2].id;
    click(&mut app, &ctx, "Discard");
    let left: Vec<u64> = app.tabs.iter().map(|t| t.id).collect();
    assert_eq!(left, [ids[0], opened]);
    assert_eq!(app.active, 1, "the opened tab left the front");
}

/// A value a field can't take, typed and then left by a click elsewhere, Tab, Enter or
/// Esc, stays in the field with the keyboard once the reason is read, and nothing is
/// kept; Tab doesn't move on. A value it can take is kept as before (BUG-37).
#[test]
fn a_refused_field_value_stays_in_the_field_when_left() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    type Leave = fn(&Typist, &mut App);
    let cases: [(&str, Leave); 4] = [
        ("a click away", |ty, app| {
            let (min, k) = ty.page(app);
            ty.click(app, min + egui::vec2(500.0, 300.0) * k);
        }),
        ("Tab", |ty, app| {
            ty.key(app, Key::Tab, egui::Modifiers::NONE);
            ty.pause(app);
        }),
        ("Enter", |ty, app| {
            ty.key(app, Key::Enter, egui::Modifiers::NONE);
            ty.pause(app);
        }),
        ("Esc", |ty, app| {
            ty.key(app, Key::Escape, egui::Modifiers::NONE);
            ty.pause(app);
        }),
    ];
    let ty = Typist::new(&ctx);
    for (case, leave) in cases {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        let pdf = form_doc(&[("a", 1), ("b", 1)]);
        assert!(app.add_tab(&ctx, pdf, None, None, false));
        ty.click_field(&mut app, "a", 0);
        ty.text(&mut app, "مرحبا");
        leave(&ty, &mut app);
        let why = matches!(app.dialog, Dialog::Message(..));
        assert!(why, "{case}: no reason given");
        let t = &app.tabs[0];
        assert!(!t.dirty && saved_field(t, "a").is_empty(), "{case}: kept");
        app.dialog = Dialog::None;
        let tree = ty.pause(&mut app);
        assert_eq!(
            focused_text(&tree).as_deref(),
            Some("مرحبا"),
            "{case}: the typing was lost"
        );
        assert!(app.tabs[0].ed.pending(), "{case}: not still being typed");
        // Typed over, and left the same way: kept.
        ty.key(&mut app, Key::A, CTRL);
        ty.text(&mut app, "Walrus");
        leave(&ty, &mut app);
        assert!(matches!(app.dialog, Dialog::None), "{case}: refused");
        assert_eq!(saved_field(&app.tabs[0], "a"), "Walrus", "{case}");
        assert!(!app.tabs[0].ed.pending(), "{case}: still being typed");
    }
}

/// A new note or text box with nothing typed in it closes at toolbar Undo and at a page
/// command, as the page under it may move or go (BUG-37).
#[test]
fn an_empty_new_box_closes_at_undo_and_page_commands() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    for tool in [Tool::Note, Tool::Text] {
        for act in [Act::Undo, Act::RotR, Act::Delete] {
            let mut app = app_with(&ctx, 1);
            app.act(&ctx, Act::Tool(tool));
            let (min, k) = ty.page(&mut app);
            ty.click(&mut app, min + egui::vec2(300.0, 300.0) * k);
            let ed = &app.tabs[0].ed;
            assert!(ed.typing_on_page(), "{tool:?}: no box opened");
            assert!(!ed.pending(), "{tool:?}: something typed");
            app.act(&ctx, act);
            ty.pause(&mut app);
            let open = app.tabs[0].ed.typing_on_page();
            assert!(!open, "{tool:?}, {act:?}: the box stayed open");
        }
    }
}

/// Split asks once before replacing files: Cancel writes nothing and leaves the file
/// there as it was, Replace writes every part, and with nothing in the way it splits
/// without asking. A folder that can't be written to is reported (BUG-05, audit A07).
#[test]
fn split_asks_before_replacing_files() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    pages_tab(&mut app, &ctx, 3);
    let dir = std::env::temp_dir().join(format!("limarepdf-app-{}-split", std::process::id()));
    let fresh = || {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
    };
    let split = |app: &mut App| {
        app.dialog = Dialog::None;
        let s = SplitFiles {
            by: SplitBy::Every(1),
            dir: dir.clone(),
            stem: "doc".into(),
        };
        app.split_into(&ctx, s);
    };
    let finish = |app: &mut App| {
        for _ in 0..500 {
            app.poll_loads(&ctx);
            if !app.busy {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!app.busy, "the split didn't finish");
        match &app.dialog {
            Dialog::Message(_, m) => m.clone(),
            _ => panic!("no message"),
        }
    };
    let files = |dir: &Path| {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    };
    let parts = ["doc-001.pdf", "doc-002.pdf", "doc-003.pdf"];
    fresh();
    split(&mut app);
    assert!(app.busy, "it asked with nothing in the way");
    assert!(finish(&mut app).starts_with("Wrote 3 files"));
    assert_eq!(files(&dir), parts);

    fresh();
    std::fs::write(dir.join("doc-002.pdf"), "keep").unwrap();
    split(&mut app);
    assert!(!app.busy, "it started before asking");
    assert!(matches!(
        app.dialog,
        Dialog::ConfirmReplace(_, Replacing::Split(_), 1)
    ));
    click(&mut app, &ctx, "Cancel");
    assert!(matches!(app.dialog, Dialog::None));
    assert!(!app.busy, "it split on Cancel");
    assert_eq!(files(&dir), ["doc-002.pdf"]);
    assert_eq!(std::fs::read(dir.join("doc-002.pdf")).unwrap(), b"keep");

    split(&mut app);
    click(&mut app, &ctx, "Replace");
    assert!(finish(&mut app).starts_with("Wrote 3 files"));
    assert_eq!(files(&dir), parts);
    for p in parts {
        assert_eq!(Pdf::open(dir.join(p), None).unwrap().page_count(), 1, "{p}");
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fresh();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        // Root can write anywhere; there's nothing to check then.
        if std::fs::write(dir.join("probe"), "").is_err() {
            split(&mut app);
            let message = finish(&mut app);
            assert!(!message.starts_with("Wrote"), "{message}");
            assert!(matches!(&app.dialog, Dialog::Message(t, _) if t == SPLIT_JOB));
        }
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// While a task runs, the inspector's tasks wait for it, Split's too: one started
/// alongside it, ending first, would say nothing was running any more (WP-06).
#[test]
fn the_inspectors_tasks_wait_for_the_one_running() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    pages_tab(&mut app, &ctx, 3);
    let tasks = [
        (Section::Ocr, "Recognise"),
        (Section::Scans, "Optimise"),
        (Section::Export, "Choose folder…"),
        (Section::Split, "Choose folder…"),
    ];
    // Whether each control called `name` is greyed: the band's Optimise is the
    // inspector's too.
    let greyed = |tree: &egui::accesskit::TreeUpdate, name: &str| -> Vec<bool> {
        (tree.nodes.iter())
            .filter(|(_, n)| n.label() == Some(name))
            .map(|(_, n)| n.is_disabled())
            .collect()
    };
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    app.act(&ctx, Act::RemoveBlank);
    assert!(app.busy, "no task running");
    for (s, name) in tasks {
        app.reveal(s);
        let all = greyed(&settle(&mut app, &ctx), name);
        let waits = !all.is_empty() && !all.contains(&false);
        assert!(waits, "{s:?}: {name} {all:?}");
    }
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| !a.busy);
    app.dialog = Dialog::None;
    for (s, name) in tasks {
        app.reveal(s);
        let all = greyed(&settle(&mut app, &ctx), name);
        assert!(all.contains(&false), "{s:?}: {name} still greyed");
    }
}

/// A fresh folder of its own for test `name`.
fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("limarepdf-app-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A form with the fields Name and Notes, saved at `path`.
fn form_file(path: &Path, name: &str) {
    let mut pdf = form_doc(&[("Name", 1), ("Notes", 1)]);
    pdf.set_field("Name", limarepdf_core::FieldValue::Text(name.into()))
        .unwrap();
    pdf.save(path).unwrap();
}

/// The text of field `name` in the file at `path`.
fn field_in(path: &Path, name: &str) -> String {
    let pdf = Pdf::open(path, None).unwrap();
    let f = pdf.form_fields().into_iter().find(|f| f.name == name);
    match f.map(|f| f.value) {
        Some(limarepdf_core::FieldValue::Text(t)) => t,
        v => panic!("{name}: {v:?}"),
    }
}

/// Opens `path` as Open does, and takes in the results until there are `tabs` tabs, or
/// for a few tenths of a second when that many are open already.
fn open_and_wait(app: &mut App, ctx: &egui::Context, path: &Path, tabs: usize) {
    app.spawn_open(ctx, path.to_path_buf(), None, None);
    let mut quiet = 0;
    for _ in 0..500 {
        app.poll_loads(ctx);
        if app.tabs.len() >= tabs {
            quiet += 1;
            if quiet > 30 {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.tabs.len() >= tabs, "the file didn't open");
}

/// Sets field `name` of the active tab's document to `value`, as a change.
fn fill(app: &mut App, ctx: &egui::Context, name: &str, value: &str) {
    let t = &mut app.tabs[app.active];
    let v = limarepdf_core::FieldValue::Text(value.into());
    assert!(t.edit(ctx, |p| p.set_field(name, v)));
}

/// The audit's A13 (BUG-06): the same file opened twice, its Name changed and saved in
/// the first tab, then its Notes in the second. The saved file keeps both changes,
/// where the second save used to put the old Name back without a word.
#[test]
fn opening_a_file_twice_never_loses_a_saved_change() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("twice");
    let path = dir.join("form.pdf");
    form_file(&path, "AlphaUnique");
    open_and_wait(&mut app, &ctx, &path, 1);
    let first = app.tabs[app.active].id;
    // A second tab came here before.
    open_and_wait(&mut app, &ctx, &path, 1);
    app.active = 0;
    fill(&mut app, &ctx, "Name", "First tab saved");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert_eq!(field_in(&path, "Name"), "First tab saved");
    app.active = app.tabs.len() - 1;
    fill(&mut app, &ctx, "Notes", "Second tab saved");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert_eq!(field_in(&path, "Name"), "First tab saved");
    assert_eq!(app.tabs.len(), 1, "a second tab of the file");
    assert_eq!(app.tabs[app.active].id, first);
    assert_eq!(field_in(&path, "Notes"), "Second tab saved");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A file another app changed after it was opened isn't replaced by Save without
/// asking first (BUG-06).
#[test]
fn saving_never_silently_replaces_a_file_changed_since_it_was_read() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("changed");
    let path = dir.join("form.pdf");
    form_file(&path, "AlphaUnique");
    open_and_wait(&mut app, &ctx, &path, 1);
    // Another app saves its own change.
    form_file(&path, "Other app");
    fill(&mut app, &ctx, "Notes", "Ours");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert_eq!(field_in(&path, "Name"), "Other app", "replaced");
    assert!(app.tabs[0].dirty, "the change counts as saved");
    assert_eq!(saved_field(&app.tabs[0], "Notes"), "Ours", "lost");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Takes in background results until `done`, for half a minute at most: a busy test
/// machine can be slow (a save on CI's Windows took over the 5 s this was, after #405),
/// and a result that comes sooner ends the wait sooner.
fn wait_for(app: &mut App, ctx: &egui::Context, done: impl Fn(&App) -> bool) {
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(30) {
        app.poll_loads(ctx);
        if done(app) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("nothing came in {:.1} s", start.elapsed().as_secs_f32());
}

/// Takes in the results of the saves being written (ENH-35), once they are all written,
/// and runs the dialogs once: what waited for them (closing, quitting) goes on there.
pub(super) fn saves_done(app: &mut App, ctx: &egui::Context) {
    wait_for(app, ctx, |a| a.saves.is_empty());
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.dialogs(ui.ctx()));
    out.textures_delta.clear();
}

// ------------------------------------------------ batch 22: search as you type

/// A tab whose pages hold `lines`, one line of text a page (none for "").
fn text_tab(app: &mut App, ctx: &egui::Context, lines: &[&str]) {
    let mut pdf = Pdf::new();
    for (i, line) in lines.iter().enumerate() {
        pdf.insert_blank(i, 612.0, 792.0).unwrap();
        if !line.is_empty() {
            let font = FontChoice::default();
            pdf.add_text(i, (72.0, 100.0), line, font, 20.0, [0.0; 3])
                .unwrap();
        }
    }
    assert!(app.add_tab(ctx, pdf, None, None, false));
}

/// Draw frames with `frame` until the active tab's search has all its matches.
fn searched_with(app: &mut App, mut frame: impl FnMut(&mut App)) {
    for _ in 0..500 {
        frame(app);
        let t = &app.tabs[app.active];
        if t.search.complete(&t.sought()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the search didn't finish");
}

fn searched(app: &mut App, ctx: &egui::Context) {
    searched_with(app, |a| {
        window(a, ctx, 1400.0, vec![]);
    });
}

/// The window's search results: each page heading's and each row's name, in order.
fn result_rows(tree: &egui::accesskit::TreeUpdate) -> Vec<String> {
    use egui::accesskit::Role;
    let mut rows: Vec<(f64, String)> = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| {
            // A label's text is its value.
            let name = match n.role() {
                // Not the status bar's "Page 1 of 3".
                Role::Label => n
                    .value()
                    .filter(|v| v.starts_with("Page ") && !v.contains(" of "))?,
                Role::Button => n
                    .label()
                    .filter(|l| l.starts_with("Page ") && l.contains(": "))?,
                _ => return None,
            };
            Some((n.bounds().map_or(0.0, |b| b.y0), name.to_string()))
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|r| r.1).collect()
}

/// ENH-02: typing in the search field shows Search results at once, but searches only
/// once the typing pauses; then the matches come, read by page (ENH-03).
#[test]
fn search_waits_for_a_pause_in_the_typing() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["Walrus here", "", "the walrus again"]);
    let ty = Typist::new(&ctx);
    ty.pause(&mut app);
    app.act(&ctx, Act::Find);
    ty.frame(&mut app, vec![]);
    ty.frame(&mut app, vec![egui::Event::Text("walrus".into())]);
    let t = &app.tabs[0];
    assert_eq!(t.query, "walrus");
    assert!(app.side.shown() && t.side == Side::Search);
    assert!(t.search.asked.is_none() && t.hits.is_empty());
    // A tenth of a second later, still nothing.
    ty.frame(&mut app, vec![]);
    ty.frame(&mut app, vec![]);
    assert!(app.tabs[0].search.asked.is_none());
    searched_with(&mut app, |a| {
        ty.frame(a, vec![]);
    });
    let pages: Vec<usize> = app.tabs[0].hits.iter().map(|h| h.page).collect();
    assert_eq!(pages, [0, 2]);
    let tree = ty.pause(&mut app);
    assert!(shows(&tree, "2 matches"));
    assert_eq!(
        result_rows(&tree),
        [
            "Page 1",
            "Page 1: Walrus here",
            "Page 3",
            "Page 3: the walrus again"
        ]
    );
}

/// ENH-02 (the user's choice): typing goes to the first match at or after the page being
/// read, not to the document's first.
#[test]
fn typing_goes_to_the_first_match_from_the_page_being_read() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["walrus", "", "", "walrus", ""]);
    let ty = Typist::new(&ctx);
    ty.pause(&mut app);
    app.tabs[0].go_to(2);
    ty.pause(&mut app);
    assert_eq!(app.tabs[0].current, 2);
    app.act(&ctx, Act::Find);
    ty.frame(&mut app, vec![]);
    ty.frame(&mut app, vec![egui::Event::Text("walrus".into())]);
    searched_with(&mut app, |a| {
        ty.frame(a, vec![]);
    });
    ty.pause(&mut app);
    let t = &app.tabs[0];
    assert_eq!((t.hit_idx, t.hits[t.hit_idx].page), (1, 3));
    assert_eq!(t.current, 3);
}

/// ENH-02: Enter searches at once when the typing hasn't been searched yet, then goes to
/// the next match, Shift+Enter to the one before, round the ends; the field keeps the
/// keyboard. ◀ and ▶ step too.
#[test]
fn enter_and_the_arrows_step_through_the_matches() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["walrus", "walrus", "walrus"]);
    let ty = Typist::new(&ctx);
    ty.pause(&mut app);
    app.act(&ctx, Act::Find);
    ty.frame(&mut app, vec![]);
    ty.frame(&mut app, vec![egui::Event::Text("walrus".into())]);
    let none = egui::Modifiers::NONE;
    ty.frame(&mut app, vec![key_with(Key::Enter, none)]);
    assert!(
        app.tabs[0].search.asked.is_some(),
        "Enter didn't search at once"
    );
    searched_with(&mut app, |a| {
        ty.frame(a, vec![]);
    });
    assert_eq!(app.tabs[0].hit_idx, 0);
    let mut steps = Vec::new();
    for shift in [false, false, false, true] {
        let m = if shift { egui::Modifiers::SHIFT } else { none };
        ty.key(&mut app, Key::Enter, m);
        steps.push(app.tabs[0].hit_idx);
    }
    assert_eq!(steps, [1, 2, 0, 2]);
    let tree = ty.pause(&mut app);
    ty.click(&mut app, middle(&tree, "Previous match"));
    assert_eq!(app.tabs[0].hit_idx, 1);
    let tree = ty.pause(&mut app);
    ty.click(&mut app, middle(&tree, "Next match"));
    assert_eq!(app.tabs[0].hit_idx, 2);
    // A row clicked is the current match.
    let tree = ty.pause(&mut app);
    ty.click(&mut app, middle(&tree, "Page 1: walrus"));
    assert_eq!(app.tabs[0].hit_idx, 0);
}

/// ENH-02: the matches shown are always the query's: changing the query takes the old
/// ones away at once, and emptying the field leaves none, with no search.
#[test]
fn matches_of_an_older_query_are_never_shown() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["walrus", "walrus"]);
    let ty = Typist::new(&ctx);
    ty.pause(&mut app);
    app.act(&ctx, Act::Find);
    ty.frame(&mut app, vec![]);
    ty.frame(&mut app, vec![egui::Event::Text("walrus".into())]);
    searched_with(&mut app, |a| {
        ty.frame(a, vec![]);
    });
    assert_eq!(app.tabs[0].hits.len(), 2);
    let tree = ty.frame(&mut app, vec![egui::Event::Text("x".into())]);
    assert!(app.tabs[0].hits.is_empty());
    assert!(result_rows(&tree).is_empty());
    searched_with(&mut app, |a| {
        ty.frame(a, vec![]);
    });
    let tree = ty.pause(&mut app);
    assert!(app.tabs[0].hits.is_empty() && shows(&tree, "No matches"));
    app.tabs[0].query.clear();
    ty.frame(&mut app, vec![]);
    let t = &app.tabs[0];
    assert!(t.hits.is_empty() && t.search.asked.is_none() && t.search.typed.is_none());
}

/// ENH-02: an edit searches again at once, the old matches gone meanwhile, and the
/// current match stays the one it was.
#[test]
fn an_edit_searches_again_and_keeps_the_current_match() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["walrus", "", "walrus"]);
    let t = &mut app.tabs[0];
    t.query = "walrus".into();
    t.run_search();
    searched(&mut app, &ctx);
    app.tabs[0].choose_hit(1);
    let t = &mut app.tabs[0];
    let font = FontChoice::default();
    let add = |p: &mut Pdf| p.add_text(1, (72.0, 100.0), "walrus", font, 20.0, [0.0; 3]);
    assert!(t.edit(&ctx, add));
    assert!(t.hits.is_empty());
    searched(&mut app, &ctx);
    let t = &app.tabs[0];
    let pages: Vec<usize> = t.hits.iter().map(|h| h.page).collect();
    assert_eq!(pages, [0, 1, 2]);
    assert_eq!(t.hits[t.hit_idx].page, 2);
}

/// S1-06: a page search can't read (here, its content can't be read) is named under the
/// matches, with why; a new search that reads every page names none.
#[test]
fn search_results_name_a_page_that_can_t_be_read() {
    use lopdf::{dictionary, Stream};
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["walrus", "walrus", "walrus"]);
    let t = &mut app.tabs[0];
    let unreadable = |p: &mut Pdf| {
        let page = p.page_ids()[1];
        let content = Stream::new(dictionary! {}, b"BI /W 1 ID xyz".to_vec());
        let content = p.doc.add_object(content);
        p.doc.get_dictionary_mut(page)?.set("Contents", content);
        Ok(())
    };
    assert!(t.edit(&ctx, unreadable));
    let ty = Typist::new(&ctx);
    ty.pause(&mut app);
    app.act(&ctx, Act::Find);
    ty.frame(&mut app, vec![]);
    ty.frame(&mut app, vec![egui::Event::Text("walrus".into())]);
    searched_with(&mut app, |a| {
        ty.frame(a, vec![]);
    });
    let pages: Vec<usize> = app.tabs[0].hits.iter().map(|h| h.page).collect();
    assert_eq!(pages, [0, 2]);
    let tree = ty.pause(&mut app);
    let said = "Page 2 isn't searched: cannot parse the page content";
    assert!(shows(&tree, said));
    // The page fixed, a new search reads it and names nothing.
    let t = &mut app.tabs[0];
    let font = FontChoice::default();
    let fix = |p: &mut Pdf| {
        let page = p.page_ids()[1];
        let content = p.doc.add_object(Stream::new(dictionary! {}, Vec::new()));
        p.doc.get_dictionary_mut(page)?.set("Contents", content);
        p.add_text(1, (72.0, 100.0), "walrus", font, 20.0, [0.0; 3])
    };
    assert!(t.edit(&ctx, fix));
    searched_with(&mut app, |a| {
        ty.frame(a, vec![]);
    });
    assert_eq!(app.tabs[0].hits.len(), 3);
    let tree = ty.pause(&mut app);
    assert!(!shows(&tree, "Page 2 isn't searched"));
}

/// Mark … for redaction marks every match, all ticked, also while the search is still
/// running.
#[test]
fn mark_all_for_redaction_marks_every_match_even_before_the_search_ends() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["walrus", "", "walrus", "walrus"]);
    let t = &mut app.tabs[0];
    t.query = "walrus".into();
    t.run_search();
    t.mark_results_for_redaction(&ctx, "Tester");
    let pages: Vec<usize> = t
        .pdf
        .redaction_marks()
        .unwrap()
        .iter()
        .map(|m| m.0)
        .collect();
    assert_eq!(pages, [0, 2, 3]);
}

/// ENH-36: View > Use the document's page labels chooses what pages are called in search
/// results, the thumbnails, a new bookmark and the status bar's page box (#453); the
/// status bar shows both either way.
#[test]
fn pages_are_called_by_their_labels_or_their_numbers() {
    use limarepdf_core::{LabelRange, LabelStyle};
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["walrus", "", "walrus"]);
    let roman = LabelRange {
        page: 0,
        style: Some(LabelStyle::LowerRoman),
        prefix: String::new(),
        first: 1,
    };
    assert!(app.tabs[0].edit(&ctx, |p| p.set_label_ranges(&[roman])));
    app.tabs[0].go_to(2);
    settle(&mut app, &ctx);
    let t = &mut app.tabs[0];
    t.query = "walrus".into();
    t.run_search();
    searched(&mut app, &ctx);
    let mut seen = Vec::new();
    for labels in [true, false, true] {
        if app.settings.page_labels != labels {
            app.act(&ctx, Act::TogglePageLabels);
        }
        assert_eq!(app.tabs[0].use_labels, labels);
        app.act(&ctx, Act::SearchView);
        let tree = settle(&mut app, &ctx);
        let rows = result_rows(&tree);
        // The page box (#453) and what follows it.
        let typed = (tree.nodes.iter())
            .find(|(_, n)| n.label() == Some("Page") && n.value().is_some())
            .and_then(|(_, n)| n.value().map(str::to_string));
        let after = (shows(&tree, "(3 of 3)"), shows(&tree, "of 3 (iii)"));
        let status = (typed.unwrap_or_default(), after);
        app.act(&ctx, Act::PagesView);
        let tree = settle(&mut app, &ctx);
        // The page shown is "Page 3" either way; its thumbnail is called as chosen.
        let named = |name: &str| {
            tree.nodes
                .iter()
                .filter(|(_, n)| n.label() == Some(name))
                .count()
        };
        seen.push((rows, status, [named("Page iii"), named("Page 3")]));
    }
    let rows = |third: &str| {
        vec![
            format!("Page {}", if third == "iii" { "i" } else { "1" }),
            format!("Page {}: walrus", if third == "iii" { "i" } else { "1" }),
            format!("Page {third}"),
            format!("Page {third}: walrus"),
        ]
    };
    // The page box says what to type to go there, the rest the other name.
    let status = |typed: &str, labels: bool| (typed.to_string(), (labels, !labels));
    assert_eq!(seen[0], (rows("iii"), status("iii", true), [1, 1]));
    assert_eq!(seen[1], (rows("3"), status("3", false), [0, 2]));
    assert_eq!(seen[2], seen[0]);
    // A new bookmark is called the same way.
    app.act(&ctx, Act::TogglePageLabels);
    app.act(&ctx, Act::Bookmarks);
    click_named(&mut app, &ctx, "Add bookmark");
    let titles: Vec<String> = app.tabs[0]
        .pdf
        .outline()
        .into_iter()
        .map(|i| i.title)
        .collect();
    assert_eq!(titles, ["Page 3"]);
}

/// One file opened by several paths at once, while the first is still being read, and
/// again once open: one tab, which comes to the front (BUG-06).
#[test]
fn a_file_is_opened_once_by_any_path_to_it() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("aliases");
    let path = dir.join("form.pdf");
    form_file(&path, "AlphaUnique");
    let other = dir.join("other.pdf");
    form_file(&other, "Other");
    std::fs::create_dir(dir.join("sub")).unwrap();
    // A symbolic link on Unix only (Windows needs a privilege for one); a hard link on
    // Windows too (D-02).
    #[cfg_attr(not(any(unix, windows)), allow(unused_mut))]
    let mut paths = vec![path.clone(), dir.join("sub/../form.pdf")];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&path, dir.join("link.pdf")).unwrap();
        paths.push(dir.join("link.pdf"));
    }
    #[cfg(any(unix, windows))]
    {
        std::fs::hard_link(&path, dir.join("hard.pdf")).unwrap();
        paths.push(dir.join("hard.pdf"));
    }
    for p in &paths {
        app.spawn_open(&ctx, p.clone(), None, None);
    }
    app.spawn_open(&ctx, other.clone(), None, None);
    wait_for(&mut app, &ctx, |a| a.opening.is_empty());
    assert_eq!(app.tabs.len(), 2);
    // The two came in either order.
    let at = |app: &App, p: &PathBuf| app.tabs.iter().position(|t| t.path.as_ref() == Some(p));
    let (i, j) = (at(&app, &path).unwrap(), at(&app, &other).unwrap());
    for p in &paths {
        app.active = j;
        app.spawn_open(&ctx, p.clone(), None, None);
        assert!(app.opening.is_empty(), "{p:?} read again");
        assert_eq!(app.active, i, "{p:?}");
    }
    app.spawn_open(&ctx, other.clone(), None, None);
    assert_eq!((app.tabs.len(), app.active), (2, j));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Saving over a file another app changed asks: Cancel keeps both the file and the
/// unsaved changes, and shows the notice with Reload; Replace saves; after that, Save
/// doesn't ask again. A file only touched isn't a change (BUG-06).
#[test]
fn save_asks_before_replacing_a_changed_file() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("replace");
    let path = dir.join("form.pdf");
    form_file(&path, "AlphaUnique");
    open_and_wait(&mut app, &ctx, &path, 1);
    // The same bytes written again, as a sync tool might.
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(dir.join("copy"), &bytes).unwrap();
    std::fs::rename(dir.join("copy"), &path).unwrap();
    fill(&mut app, &ctx, "Notes", "Ours");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::None), "the same bytes");
    assert_eq!(field_in(&path, "Notes"), "Ours");

    form_file(&path, "Other app");
    let theirs = std::fs::read(&path).unwrap();
    fill(&mut app, &ctx, "Notes", "Ours again");
    app.act(&ctx, Act::Save);
    assert!(app.saves.is_empty(), "it saved without asking");
    assert!(matches!(app.dialog, Dialog::ConfirmStale(..)));
    let banner = |app: &App| {
        let b = app.tabs[0].banners.iter();
        b.filter(|b| b.kind == BannerKind::ChangedOnDisk).count()
    };
    assert_eq!(banner(&app), 1, "no Reload offered");
    click(&mut app, &ctx, "Cancel");
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert!(app.tabs[0].dirty);
    assert_eq!(saved_field(&app.tabs[0], "Notes"), "Ours again");

    app.act(&ctx, Act::Save);
    click(&mut app, &ctx, "Replace");
    saves_done(&mut app, &ctx);
    assert_eq!(field_in(&path, "Name"), "AlphaUnique");
    assert_eq!(field_in(&path, "Notes"), "Ours again");
    assert!(!app.tabs[0].dirty);
    assert_eq!(banner(&app), 0);
    fill(&mut app, &ctx, "Notes", "Third");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::None), "its own save");
    assert_eq!(field_in(&path, "Notes"), "Third");

    // A file deleted meanwhile is saved again without asking.
    std::fs::remove_file(&path).unwrap();
    fill(&mut app, &ctx, "Notes", "Fourth");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(field_in(&path, "Notes"), "Fourth");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Back in the window after another app changed a file open here, its tab says so,
/// once; Reload asks first when there are unsaved changes, then shows the file as it
/// now is, in the same place among the tabs (BUG-06).
#[test]
fn a_file_changed_elsewhere_is_noticed_and_reloaded() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("reload");
    let path = dir.join("form.pdf");
    form_file(&path, "AlphaUnique");
    let other = dir.join("other.pdf");
    form_file(&other, "Other");
    open_and_wait(&mut app, &ctx, &path, 1);
    open_and_wait(&mut app, &ctx, &other, 2);
    app.active = 0;
    let changed = |app: &App| {
        let mut b = app.tabs[0].banners.iter();
        b.any(|b| b.kind == BannerKind::ChangedOnDisk)
    };
    // Back from another app with nothing changed.
    app.focused = false;
    window(&mut app, &ctx, 1000.0, vec![]);
    assert!(app.focused);
    std::thread::sleep(std::time::Duration::from_millis(200));
    app.poll_loads(&ctx);
    assert!(!changed(&app));

    form_file(&path, "Other app");
    app.focused = false;
    window(&mut app, &ctx, 1000.0, vec![]);
    wait_for(&mut app, &ctx, changed);
    let mut others = app.tabs[1].banners.iter();
    assert!(!others.any(|b| b.kind == BannerKind::ChangedOnDisk));
    // Dismissed, it doesn't come back for the same change.
    app.tabs[0].drop_banner(BannerKind::ChangedOnDisk);
    app.check_disk(&ctx, None);
    std::thread::sleep(std::time::Duration::from_millis(200));
    app.poll_loads(&ctx);
    assert!(!changed(&app));

    fill(&mut app, &ctx, "Notes", "Ours");
    app.act(&ctx, Act::Reload);
    assert!(matches!(app.dialog, Dialog::ConfirmReload(_)));
    click(&mut app, &ctx, "Cancel");
    assert_eq!(saved_field(&app.tabs[0], "Notes"), "Ours");
    app.act(&ctx, Act::Reload);
    let old = app.tabs[0].id;
    click(&mut app, &ctx, "Discard and reload");
    wait_for(&mut app, &ctx, |a| a.tabs[0].id != old);
    assert_eq!((app.tabs.len(), app.active), (2, 0));
    let t = &app.tabs[0];
    assert_eq!(saved_field(t, "Name"), "Other app");
    assert_eq!(saved_field(t, "Notes"), "");
    assert!(!t.dirty && !changed(&app));
    // Its Save replaces the file without asking: it is what was read.
    fill(&mut app, &ctx, "Notes", "After reload");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(field_in(&path, "Notes"), "After reload");

    // Unchanged, it reloads without asking; changed while being read, it doesn't.
    let old = app.tabs[0].id;
    app.act(&ctx, Act::Reload);
    assert!(matches!(app.dialog, Dialog::None));
    wait_for(&mut app, &ctx, |a| a.tabs[0].id != old);
    app.act(&ctx, Act::Reload);
    fill(&mut app, &ctx, "Notes", "Typed meanwhile");
    wait_for(&mut app, &ctx, |a| a.opening.is_empty());
    assert!(matches!(&app.dialog, Dialog::Message(t, _) if t == "Not reloaded"));
    assert_eq!(saved_field(&app.tabs[0], "Notes"), "Typed meanwhile");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Nothing is saved over the file of another tab, by any path to it; a tab's own file
/// by another path to it is still checked for changes made elsewhere (BUG-06).
#[test]
fn nothing_is_saved_over_another_tabs_file() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("other-tab");
    let (a, b) = (dir.join("a.pdf"), dir.join("b.pdf"));
    form_file(&a, "A");
    form_file(&b, "B");
    open_and_wait(&mut app, &ctx, &a, 1);
    open_and_wait(&mut app, &ctx, &b, 2);
    let (ta, tb) = (app.tabs[0].id, app.tabs[1].id);
    let alias = dir.join("sub/../a.pdf");
    std::fs::create_dir(dir.join("sub")).unwrap();
    let why = app.in_other_tab(&alias, Some(tb)).expect("refused");
    assert!(why.contains("\"a.pdf\" is open in another tab"), "{why}");
    assert!(app.in_other_tab(&alias, Some(ta)).is_none(), "its own file");
    assert!(app.in_other_tab(&dir.join("c.pdf"), Some(tb)).is_none());
    assert!(app.in_other_tab(&b, None).is_some());
    assert!(app.stale(0, &alias).is_ok());
    form_file(&a, "Changed");
    assert!(app.stale(0, &alias).is_err(), "by another path");
    assert_eq!(app.stale(1, &alias), Ok(None), "not tab b's file");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Reload reads the file again in the background. Typing begun while it reads (the
/// document title, a page label's prefix, new text on the page) or a change made
/// meanwhile keeps the tab as it is, saying so, and the typing goes in as before. With
/// nothing done meanwhile the file replaces the tab, also after the user agreed to
/// lose the changes made before asking (the delta audit's DA02). The read's result is
/// delivered by the test, after the typing, as Reload asked for it.
#[test]
fn reload_keeps_what_is_typed_while_the_file_is_read() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let dir = test_dir("reload-typing");
    let file = dir.join("a.pdf");
    pages_file(&file, 100.0, 3, None);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let note = typing_doc(&mut app, &ctx);
    app.tabs[0].path = Some(file.clone());
    let ty = Typist::new(&ctx);
    // What Reload records when it starts (`App::reload`).
    let asked = |app: &App| (app.tabs[0].id, app.tabs[0].revision);
    let deliver = |app: &mut App, into| {
        let pdf = Pdf::from_bytes(&std::fs::read(&file).unwrap(), None).unwrap();
        let (path, version) = (file.clone(), disk::version(&file).unwrap());
        let (page, signed, into) = (None, None, Some(into));
        app.tx
            .send(Loaded::Ok {
                path,
                pdf,
                page,
                signed,
                password: None,
                version,
                into,
            })
            .unwrap();
        app.poll_loads(&ctx);
    };
    for case in ["document title", "label prefix", "new text", "a change"] {
        let before = asked(&app);
        let tab = app.tabs[0].id;
        match case {
            "label prefix" => {
                app.reveal_labels();
                let tree = ty.pause(&mut app);
                ty.click(&mut app, middle(&tree, "Prefix"));
                ty.text(&mut app, "A-");
            }
            "a change" => {
                assert!(app.tabs[0].edit(&ctx, |p| p.insert_blank(1, 300.0, 500.0)));
            }
            _ => {
                start_typing(&mut app, &ty, case, note);
                ty.key(&mut app, Key::End, egui::Modifiers::NONE);
                ty.text(&mut app, " Walrus");
            }
        }
        let waiting = case == "a change" || app.tabs[0].revision == before.1;
        assert!(waiting, "{case}: kept already");
        deliver(&mut app, before);
        assert_eq!(app.tabs[0].id, tab, "{case}: reloaded over it");
        assert_eq!(message(&app).0, "Not reloaded", "{case}");
        app.dialog = Dialog::None;
        let kept = app.tabs[0].keep_typing(&ctx);
        assert!(kept, "{case}: the typing wasn't kept");
        let pdf = &app.tabs[0].pdf;
        match case {
            "document title" => assert_eq!(pdf.info().title.as_deref(), Some("Seal Walrus")),
            "label prefix" => assert_eq!(pdf.label_ranges()[0].prefix, "A-"),
            "new text" => assert!(saved_pdf(&app.tabs[0]).page_text(0).contains("Walrus")),
            _ => assert_eq!(pdf.page_count(), 2),
        }
    }
    // Nothing done while it reads: the file replaces the tab and its changes.
    assert!(app.tabs[0].unsaved());
    let before = asked(&app);
    deliver(&mut app, before);
    assert_ne!(app.tabs[0].id, before.0, "not reloaded");
    assert_eq!(app.tabs[0].page_count(), 3);
    assert!(!app.tabs[0].unsaved());
    // Through the question, reading the file for real: Discard and reload.
    assert!(app.tabs[0].edit(&ctx, |p| p.insert_blank(1, 300.0, 500.0)));
    app.act(&ctx, Act::Reload);
    assert!(matches!(app.dialog, Dialog::ConfirmReload(_)));
    click(&mut app, &ctx, "Discard and reload");
    wait_for(&mut app, &ctx, |a| !a.tabs[0].unsaved());
    assert_eq!(app.tabs[0].page_count(), 3);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A document of `pages` blank pages `width` points wide, saved at `path`, locked with
/// `password` when given.
fn pages_file(path: &Path, width: f32, pages: usize, password: Option<&str>) {
    let mut pdf = Pdf::new();
    for i in 0..pages {
        pdf.insert_blank(i, width, 500.0).unwrap();
    }
    pdf.set_encryption(password.map(|p| Encryption {
        user_password: p.into(),
        owner_password: format!("{p}-owner"),
        cipher: Cipher::Aes128,
        restrictions: Restrictions::default(),
    }));
    pdf.save(path).unwrap();
}

/// The file whose password is asked for, if one is.
fn asked_password(app: &App) -> Option<PathBuf> {
    match &app.dialog {
        Dialog::Password(s, ..) => Some(s.path.clone()),
        _ => None,
    }
}

/// Puts `password` in the password asked for, and clicks `button`.
fn answer(app: &mut App, ctx: &egui::Context, password: &str, button: &str) {
    match &mut app.dialog {
        Dialog::Password(s, ..) => s.input = password.into(),
        _ => panic!("no password asked for"),
    }
    click(app, ctx, button);
}

/// The widths of the pages of tab `i`.
fn widths(app: &App, i: usize) -> Vec<f32> {
    let p = &app.tabs[i].pdf;
    (0..p.page_count())
        .map(|n| p.page_size(n).unwrap().0)
        .collect()
}

/// The audit's A01 (BUG-07): two protected files opened together each ask for their
/// password in turn, a wrong password asks again before anything else, and both open.
#[test]
fn every_protected_file_opened_together_asks_for_its_password() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("two-locked");
    let (a, b) = (dir.join("a.pdf"), dir.join("b.pdf"));
    pages_file(&a, 100.0, 1, Some("walrus-a"));
    pages_file(&b, 200.0, 1, Some("walrus-b"));
    let pass = |p: &Path| if p == a { "walrus-a" } else { "walrus-b" };
    app.spawn_open(&ctx, a.clone(), None, None);
    app.spawn_open(&ctx, b.clone(), None, None);
    wait_for(&mut app, &ctx, |a| a.opening.is_empty());
    let first = asked_password(&app).expect("no password asked for");
    answer(&mut app, &ctx, "wrong", "Open");
    wait_for(&mut app, &ctx, |a| a.opening.is_empty());
    assert_eq!(
        asked_password(&app).as_ref(),
        Some(&first),
        "not asked again"
    );
    assert!(matches!(&app.dialog, Dialog::Password(s, ..) if s.error.is_some()));
    answer(&mut app, &ctx, pass(&first), "Open");
    wait_for(&mut app, &ctx, |a| a.tabs.len() == 1);
    let second = asked_password(&app).expect("the second file's request was lost");
    assert_ne!(second, first);
    answer(&mut app, &ctx, pass(&second), "Open");
    wait_for(&mut app, &ctx, |a| a.tabs.len() == 2);
    let mut opened = [widths(&app, 0)[0], widths(&app, 1)[0]];
    opened.sort_by(f32::total_cmp);
    assert_eq!(opened, [100.0, 200.0]);
    assert!(matches!(app.dialog, Dialog::None));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A protected file whose password is asked for, or waits to be, isn't read again when
/// opened by another path or link to it: each password is asked for once, and each file
/// opens in one tab (BUG-06, BUG-07).
#[test]
fn a_file_asking_for_its_password_is_opened_once_by_any_path_to_it() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("aliases-locked");
    let (a, b) = (dir.join("a.pdf"), dir.join("b.pdf"));
    let (pa, pb) = (password_seam::made_up(), password_seam::made_up());
    pages_file(&a, 100.0, 1, Some(&pa));
    pages_file(&b, 200.0, 1, Some(&pb));
    let pass = |p: &Path| if p == a { &pa } else { &pb };
    std::fs::create_dir(dir.join("sub")).unwrap();
    // Links are added on Unix only.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut aliases = vec![dir.join("sub/../a.pdf"), dir.join("sub/../b.pdf")];
    #[cfg(unix)]
    for f in ["a", "b"] {
        let file = dir.join(format!("{f}.pdf"));
        let (link, hard) = (
            dir.join(format!("{f}-link.pdf")),
            dir.join(format!("{f}-hard.pdf")),
        );
        std::os::unix::fs::symlink(&file, &link).unwrap();
        std::fs::hard_link(&file, &hard).unwrap();
        aliases.extend([link, hard]);
    }
    app.spawn_open(&ctx, a.clone(), None, None);
    app.spawn_open(&ctx, b.clone(), None, None);
    // One password asked for, the other waiting.
    wait_for(&mut app, &ctx, |a| {
        a.opening.is_empty() && a.waiting.len() == 1
    });
    assert!(asked_password(&app).is_some());
    for p in &aliases {
        app.spawn_open(&ctx, p.clone(), None, None);
        assert!(app.opening.is_empty(), "{p:?} read again");
    }
    assert_eq!(app.waiting.len(), 1, "a password asked for twice");
    let first = asked_password(&app).unwrap();
    answer(&mut app, &ctx, pass(&first), "Open");
    wait_for(&mut app, &ctx, |a| a.tabs.len() == 1);
    let second = asked_password(&app).expect("the second file's request was lost");
    assert_ne!(second, first);
    answer(&mut app, &ctx, pass(&second), "Open");
    wait_for(&mut app, &ctx, |a| a.tabs.len() == 2);
    assert!(matches!(app.dialog, Dialog::None));
    assert!(app.waiting.is_empty(), "a password asked for twice");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// BUG-28: files sent to open (Finder's Open With and double-click on macOS) open as the
/// command line's do, sent before the window exists or while it runs: several at once,
/// names with spaces and accents, one open already (its tab comes to the front), and a
/// protected one, whose password is asked for after the message about one not found.
#[test]
fn files_sent_to_open_open_as_the_command_lines_do() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("sent");
    let (a, b) = (dir.join("a letter.pdf"), dir.join("Ünïcødé €.pdf"));
    let locked = dir.join("locked one.pdf");
    pages_file(&a, 100.0, 1, None);
    pages_file(&b, 200.0, 1, None);
    pages_file(&locked, 300.0, 1, Some("walrus"));
    // Sent before the window exists: they wait for its first frame.
    app.incoming.hand_in(vec![a.clone(), b.clone()], 0);
    app.incoming.wake(&ctx);
    app.open_incoming(&ctx);
    wait_for(&mut app, &ctx, |a| a.tabs.len() == 2);
    let mut opened = [widths(&app, 0)[0], widths(&app, 1)[0]];
    opened.sort_by(f32::total_cmp);
    assert_eq!(opened, [100.0, 200.0]);

    // Sent while it runs.
    let first = (0..2).find(|&i| widths(&app, i)[0] == 100.0).unwrap();
    app.active = 1 - first;
    app.incoming.hand_in(vec![a.clone(), locked.clone()], 1);
    app.open_incoming(&ctx);
    assert_eq!(
        app.active, first,
        "the open file's tab didn't come to the front"
    );
    assert_eq!(
        message(&app),
        (
            CANNOT_OPEN,
            "A file sent to LimarePDF to open couldn't be found."
        )
    );
    app.dialog = Dialog::None;
    app.next_dialog();
    wait_for(&mut app, &ctx, |a| asked_password(a).is_some());
    assert_eq!(asked_password(&app), Some(locked.clone()));
    answer(&mut app, &ctx, "walrus", "Open");
    wait_for(&mut app, &ctx, |a| a.tabs.len() == 3);
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(app.incoming.take(), (Vec::new(), 0));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// BUG-07: what comes in while a password is being typed waits for it, the typing kept;
/// Cancel leaves only its own file unopened; files that can't be opened are told about
/// in one message.
#[test]
fn results_wait_for_the_password_being_typed() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("mixed");
    let (locked, plain) = (dir.join("locked.pdf"), dir.join("plain.pdf"));
    let (bad1, bad2) = (dir.join("bad1.pdf"), dir.join("bad2.pdf"));
    pages_file(&locked, 100.0, 1, Some("walrus"));
    pages_file(&plain, 200.0, 1, None);
    std::fs::write(&bad1, "not a PDF").unwrap();
    std::fs::write(&bad2, "not a PDF either").unwrap();
    app.spawn_open(&ctx, locked.clone(), None, None);
    wait_for(&mut app, &ctx, |a| asked_password(a).is_some());
    match &mut app.dialog {
        Dialog::Password(s, ..) => s.input = "wal".into(),
        _ => unreachable!(),
    }
    for p in [&bad1, &plain, &bad2] {
        app.spawn_open(&ctx, p.clone(), None, None);
    }
    wait_for(&mut app, &ctx, |a| {
        a.opening.is_empty() && a.tabs.len() == 1
    });
    match &app.dialog {
        Dialog::Password(s, ..) => assert_eq!((&s.path, s.input.as_str()), (&locked, "wal")),
        _ => panic!("the password being typed was replaced"),
    }
    click(&mut app, &ctx, "Cancel");
    let (title, text) = message(&app);
    assert_eq!(title, "Cannot open files");
    assert!(
        text.contains("bad1.pdf") && text.contains("bad2.pdf"),
        "{text}"
    );
    click(&mut app, &ctx, "OK");
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[0].path.as_ref(), Some(&plain));
    // Cancelled, it asks again when opened again.
    app.spawn_open(&ctx, locked.clone(), None, None);
    wait_for(&mut app, &ctx, |a| asked_password(a).is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// BUG-07: a password asked for to reload a tab and one to open a file each wait their
/// turn and go where they were asked for, the page asked for kept.
#[test]
fn reload_and_open_passwords_each_go_to_their_own_place() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("reload-locked");
    let (a, b) = (dir.join("a.pdf"), dir.join("b.pdf"));
    pages_file(&a, 100.0, 1, None);
    pages_file(&b, 200.0, 3, Some("walrus-b"));
    let pass = |p: &Path| if p == a { "walrus-a" } else { "walrus-b" };
    open_and_wait(&mut app, &ctx, &a, 1);
    let old = app.tabs[0].id;
    // Another app puts a password on it.
    pages_file(&a, 150.0, 1, Some("walrus-a"));
    app.act(&ctx, Act::Reload);
    app.spawn_open(&ctx, b.clone(), None, Some(3));
    wait_for(&mut app, &ctx, |a| a.opening.is_empty());
    for _ in 0..2 {
        let p = asked_password(&app).expect("a request was lost");
        answer(&mut app, &ctx, pass(&p), "Open");
        wait_for(&mut app, &ctx, |a| a.opening.is_empty());
    }
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(app.tabs.len(), 2);
    assert_ne!(app.tabs[0].id, old, "not reloaded");
    assert_eq!(widths(&app, 0), [150.0]);
    assert_eq!(widths(&app, 1), [200.0; 3]);
    assert_eq!(app.tabs[1].current, 2, "the page asked for");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The audit's A09 (BUG-08): Enter, pressed and released as a keyboard does, answers the
/// password field (a wrong password asks again) and the name field; Esc cancels; Tab
/// goes from the field to the buttons.
#[test]
fn enter_in_the_password_and_name_fields_answers_them() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("enter");
    let (locked, other) = (dir.join("locked.pdf"), dir.join("other.pdf"));
    pages_file(&locked, 100.0, 1, Some("walrus"));
    pages_file(&other, 200.0, 1, Some("walrus"));
    let ty = Typist::new(&ctx);
    let release = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let press = |app: &mut App, key| {
        ty.frame(app, vec![key_with(key, egui::Modifiers::NONE)]);
        ty.frame(app, vec![release(key)])
    };
    let until = |app: &mut App, done: &dyn Fn(&App) -> bool| {
        for _ in 0..300 {
            if done(app) {
                ty.pause(app);
                return;
            }
            ty.frame(app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("nothing came");
    };
    app.spawn_open(&ctx, locked.clone(), None, None);
    until(&mut app, &|a| asked_password(a).is_some());
    ty.text(&mut app, "wrong");
    press(&mut app, Key::Enter);
    until(
        &mut app,
        &|a| matches!(&a.dialog, Dialog::Password(s, ..) if s.error.is_some()),
    );
    ty.text(&mut app, "walrus");
    press(&mut app, Key::Enter);
    until(&mut app, &|a| a.tabs.len() == 1);
    assert!(matches!(app.dialog, Dialog::None));

    app.spawn_open(&ctx, other.clone(), None, None);
    until(&mut app, &|a| asked_password(a).is_some());
    let mut reached = Vec::new();
    for _ in 0..2 {
        let tree = press(&mut app, Key::Tab);
        let focus = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
        reached.extend(focus.and_then(|(_, n)| n.label()).map(str::to_string));
    }
    let mut want = ["Open", "Cancel"];
    if !dlg::ACTION_FIRST {
        want.reverse();
    }
    assert_eq!(reached, want);
    ty.text(&mut app, "walrus");
    press(&mut app, Key::Escape);
    ty.pause(&mut app);
    assert!(matches!(app.dialog, Dialog::None), "Esc");
    assert!(
        app.opening.is_empty() && app.tabs.len() == 1,
        "Esc opened it"
    );

    app.act(&ctx, Act::CommentName);
    ty.pause(&mut app);
    ty.key(&mut app, Key::A, egui::Modifiers::COMMAND);
    ty.text(&mut app, "Pat Example");
    press(&mut app, Key::Enter);
    ty.pause(&mut app);
    assert!(
        matches!(app.dialog, Dialog::None),
        "Enter left the name open"
    );
    assert_eq!(app.settings.author.as_deref(), Some("Pat Example"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Tab goes round a dialog's controls, from the last straight back to the first, and
/// Shift+Tab the other way (PB-15): egui alone stops once on the window after the last
/// control and then skips the first.
#[test]
fn tab_goes_round_a_dialog_s_controls() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let ty = Typist::new(&ctx);
    app.act(&ctx, Act::CommentName);
    ty.pause(&mut app);
    let mut walk = |modifiers| {
        let mut reached = Vec::new();
        for _ in 0..4 {
            let tree = ty.key(&mut app, Key::Tab, modifiers);
            let focus = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
            let name = focus.and_then(|(_, n)| n.label()).unwrap_or("(none)");
            reached.push(name.to_string());
        }
        reached
    };
    let (mut ok, mut cancel) = ("Save", "Cancel");
    if !dlg::ACTION_FIRST {
        (ok, cancel) = (cancel, ok);
    }
    // From the name, which has the keyboard when the dialog opens.
    assert_eq!(walk(egui::Modifiers::NONE), [ok, cancel, "Name", ok]);
    assert_eq!(walk(egui::Modifiers::SHIFT), ["Name", cancel, ok, "Name"]);
}

/// The window, drawn once as the system asks it to close.
fn close_window(app: &mut App, ctx: &egui::Context) {
    let mut raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, TEST_HEIGHT),
        )),
        ..Default::default()
    };
    let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
    viewport.events.push(egui::ViewportEvent::Close);
    let mut frame = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut frame));
    out.textures_delta.clear();
}

/// BUG-07: closing the window with unsaved changes asks first, and a password being
/// typed comes back, typing kept, after Cancel.
#[test]
fn closing_the_window_keeps_the_question_it_interrupts() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let dir = test_dir("close-asking");
    let locked = dir.join("locked.pdf");
    pages_file(&locked, 100.0, 1, Some("walrus"));
    app.spawn_open(&ctx, locked.clone(), None, None);
    wait_for(&mut app, &ctx, |a| asked_password(a).is_some());
    match &mut app.dialog {
        Dialog::Password(s, ..) => s.input = "wal".into(),
        _ => unreachable!(),
    }
    close_window(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::ConfirmClose(_, true)));
    click(&mut app, &ctx, "Cancel");
    assert!(!app.quit_ok);
    match &app.dialog {
        Dialog::Password(s, ..) => assert_eq!(s.input, "wal"),
        _ => panic!("the password being typed was lost"),
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Add a tab of one blank page, its file at `path` (not written yet), with a page
/// added and not saved, and bring it to the front.
fn unsaved_tab(app: &mut App, ctx: &egui::Context, path: Option<PathBuf>) -> u64 {
    pages_tab(app, ctx, 1);
    let t = app.tabs.last_mut().unwrap();
    t.path = path;
    assert!(t.edit(ctx, |p| p.insert_blank(1, 300.0, 500.0)));
    t.id
}

/// The number of pages in the PDF at `path`.
fn pages_in(path: &Path) -> usize {
    Pdf::from_bytes(&std::fs::read(path).unwrap(), None)
        .unwrap()
        .page_count()
}

fn ids(app: &App) -> Vec<u64> {
    app.tabs.iter().map(|t| t.id).collect()
}

/// ENH-01: Save when closing a tab saves it, then closes it, and the tab in front
/// stays; a document with no file yet is saved as one, and cancelling the chooser
/// keeps it open with its changes.
#[test]
fn closing_with_save_saves_the_document_then_closes_it() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("close-save");
    let (a, c) = (dir.join("a.pdf"), dir.join("c.pdf"));
    let front = unsaved_tab(&mut app, &ctx, Some(a.clone()));
    let new = unsaved_tab(&mut app, &ctx, None);
    let behind = unsaved_tab(&mut app, &ctx, Some(c.clone()));
    app.active = 0;
    // Cancel changes nothing.
    app.close_asking(2);
    click(&mut app, &ctx, "Cancel");
    assert_eq!(ids(&app), [front, new, behind]);
    assert!(!c.exists() && app.closing.is_none());
    // Save, about a tab behind the one in front.
    app.close_asking(2);
    click(&mut app, &ctx, "Save");
    saves_done(&mut app, &ctx);
    assert_eq!(pages_in(&c), 2, "not saved");
    assert_eq!(ids(&app), [front, new], "the saved tab wasn't closed");
    assert_eq!(app.tabs[app.active].id, front, "the tab in front changed");
    // A new document: Save as…, with the chooser cancelled, then a file chosen.
    app.close_asking(1);
    click(&mut app, &ctx, "Save as…");
    assert_eq!(ids(&app), [front, new], "closed without saving");
    assert!(app.tabs[1].dirty && app.closing.is_none());
    SAVE_AS.with(|s| s.set(Some(dir.join("new"))));
    app.close_asking(1);
    click(&mut app, &ctx, "Save as…");
    saves_done(&mut app, &ctx);
    assert_eq!(pages_in(&dir.join("new.pdf")), 2, "not saved as a file");
    assert_eq!(ids(&app), [front]);
    assert!(app.tabs[0].dirty && !a.exists(), "the tab left changed");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// ENH-01: a save that fails, or is cancelled at one of its questions, keeps the
/// document open with its changes, and nothing closes later on its own.
#[test]
fn closing_keeps_a_document_whose_save_fails_or_is_cancelled() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("close-kept");
    let kept = |app: &App, id| app.tabs.iter().any(|t| t.id == id && t.dirty);
    // Written into a folder that isn't there: Save failed.
    let failing = unsaved_tab(&mut app, &ctx, Some(dir.join("gone").join("a.pdf")));
    app.close_asking(0);
    click(&mut app, &ctx, "Save");
    saves_done(&mut app, &ctx);
    assert!(matches!(&app.dialog, Dialog::Message(t, _) if t == "Save failed"));
    click(&mut app, &ctx, "OK");
    assert!(
        kept(&app, failing),
        "a document that failed to save was closed"
    );
    assert!(app.closing.is_none());
    // Repaired: Cancel at Replace the damaged original?
    let repaired = unsaved_tab(&mut app, &ctx, Some(dir.join("repaired.pdf")));
    app.tabs[1].repaired = true;
    app.close_asking(1);
    click(&mut app, &ctx, "Save");
    assert!(matches!(app.dialog, Dialog::ConfirmSaveRepaired(_)));
    click(&mut app, &ctx, "Cancel");
    assert!(kept(&app, repaired) && app.closing.is_none());
    // Changed by another app: Cancel at Replace the changed file?, and Save as… there
    // with the chooser cancelled.
    let changed = dir.join("changed.pdf");
    pages_file(&changed, 100.0, 1, None);
    open_and_wait(&mut app, &ctx, &changed, 3);
    let stale = app.tabs[2].id;
    assert!(app.tabs[2].edit(&ctx, |p| p.insert_blank(1, 300.0, 500.0)));
    pages_file(&changed, 200.0, 3, None);
    for answer in ["Cancel", "Save as…"] {
        app.close_asking(2);
        click(&mut app, &ctx, "Save");
        assert!(matches!(app.dialog, Dialog::ConfirmStale(..)));
        click(&mut app, &ctx, answer);
        assert!(kept(&app, stale), "closed after {answer}");
        assert!(app.closing.is_none() && pages_in(&changed) == 3);
    }
    // Nothing closes later either.
    for _ in 0..3 {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.dialogs(ui.ctx()));
        out.textures_delta.clear();
    }
    assert_eq!(ids(&app), [failing, repaired, stale]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// REL-10, decision D7: Save where the system can't confirm the file is on disk (the
/// folder sync failing, through core's test seam) writes the new file all the same, says
/// "Saved, not confirmed" and leaves the document marked unsaved, so saving again is one
/// click; closing with Save keeps the document open. Once the disk confirms, Save marks
/// it saved.
#[test]
fn a_save_not_confirmed_on_disk_stays_unsaved() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("not-confirmed");
    let path = dir.join("a.pdf");
    let id = unsaved_tab(&mut app, &ctx, Some(path.clone()));
    limarepdf_core::sync_seam::fail_in(&dir);
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert_eq!(message(&app), ("Saved, not confirmed", NOT_CONFIRMED));
    assert_eq!(pages_in(&path), 2, "the new file isn't in place");
    assert!(app.tabs[0].dirty, "marked saved");
    click(&mut app, &ctx, "OK");
    // Closing with Save: the document stays open, with its changes.
    app.close_asking(0);
    click(&mut app, &ctx, "Save");
    saves_done(&mut app, &ctx);
    assert_eq!(message(&app).0, "Saved, not confirmed");
    click(&mut app, &ctx, "OK");
    assert_eq!(ids(&app), [id], "closed though not confirmed");
    assert!(app.tabs[0].dirty && app.closing.is_none());
    limarepdf_core::sync_seam::stop_failing_in(&dir);
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert!(!app.tabs[0].dirty, "confirmed, still marked unsaved");
    assert!(!matches!(app.dialog, Dialog::Message(..)));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// #437: Ctrl+Q (⌘Q on a Mac) is Quit, and a quit the system asks for (on a Mac, the app
/// menu's Quit, ⌘Q there and the Dock's Quit) goes the same way: with a document unsaved
/// it asks, and Cancel keeps the app open; with nothing unsaved it quits.
#[test]
fn ctrl_q_and_the_systems_quit_ask_about_unsaved_work() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let quit_by = |app: &mut App, how: &str| {
        match how {
            "Ctrl+Q" => window(app, &ctx, 1400.0, vec![key_with(Key::Q, CTRL)]),
            _ => {
                app.incoming.ask_quit();
                window(app, &ctx, 1400.0, vec![])
            }
        };
        settle(app, &ctx);
    };
    for how in ["Ctrl+Q", "the system"] {
        let mut app = app_with(&ctx, 1);
        quit_by(&mut app, how);
        assert!(
            matches!(app.dialog, Dialog::ConfirmClose(_, true)),
            "{how}: didn't ask"
        );
        click(&mut app, &ctx, "Cancel");
        settle(&mut app, &ctx);
        assert!(!app.quit_ok && matches!(app.dialog, Dialog::None), "{how}");
        assert_eq!(app.tabs.len(), 1, "{how}: closed");

        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        pages_tab(&mut app, &ctx, 1);
        quit_by(&mut app, how);
        assert!(app.quit_ok, "{how}: didn't quit with nothing unsaved");
    }
}

/// ENH-01: quitting with several documents unsaved asks about each in turn; Cancel part
/// way quits nothing and closes nothing, the documents saved stay saved and the rest
/// keep their changes; once every one is saved or discarded, the app quits. Discard all
/// quits at once.
#[test]
fn quitting_asks_about_each_unsaved_document_in_turn() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("quit-each");
    let files: Vec<PathBuf> = ["a", "b", "c"]
        .iter()
        .map(|n| dir.join(format!("{n}.pdf")))
        .collect();
    pages_tab(&mut app, &ctx, 1);
    for f in &files {
        unsaved_tab(&mut app, &ctx, Some(f.clone()));
    }
    let all = ids(&app);
    let asked = |app: &App| match &app.dialog {
        Dialog::ConfirmClose(a, true) => app.tabs.iter().position(|t| t.id == a.tab),
        _ => None,
    };
    app.act(&ctx, Act::Quit);
    assert!(matches!(app.dialog, Dialog::ConfirmQuit));
    click(&mut app, &ctx, "Review…");
    assert_eq!(asked(&app), Some(1));
    click(&mut app, &ctx, "Save");
    saves_done(&mut app, &ctx);
    assert_eq!(pages_in(&files[0]), 2, "not saved");
    assert_eq!(asked(&app), Some(2), "didn't go on to the next");
    click(&mut app, &ctx, "Cancel");
    assert!(!app.quit_ok && app.closing.is_none());
    assert_eq!(ids(&app), all, "a document was closed");
    let dirty: Vec<bool> = app.tabs.iter().map(|t| t.dirty).collect();
    assert_eq!(dirty, [false, false, true, true]);
    assert!(!files[1].exists() && !files[2].exists());
    // Again: the first is saved now; Discard the second, Save the third, and quit.
    app.act(&ctx, Act::Quit);
    click(&mut app, &ctx, "Review…");
    assert_eq!(asked(&app), Some(2));
    click(&mut app, &ctx, "Discard");
    assert_eq!(asked(&app), Some(3));
    assert!(!app.quit_ok, "quit with a document not yet asked about");
    click(&mut app, &ctx, "Save");
    saves_done(&mut app, &ctx);
    assert_eq!(pages_in(&files[2]), 2);
    assert!(app.quit_ok, "didn't quit");
    assert!(!files[1].exists(), "the discarded document was saved");
    // Discard all.
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    unsaved_tab(&mut app, &ctx, None);
    unsaved_tab(&mut app, &ctx, None);
    app.act(&ctx, Act::Quit);
    click(&mut app, &ctx, "Discard all");
    assert!(app.quit_ok);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// ENH-01: a save failing while quitting stops quitting, with every document open.
#[test]
fn quitting_stops_when_a_save_fails() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("quit-fails");
    let (a, gone) = (dir.join("a.pdf"), dir.join("gone").join("b.pdf"));
    unsaved_tab(&mut app, &ctx, Some(a.clone()));
    unsaved_tab(&mut app, &ctx, Some(gone));
    let all = ids(&app);
    close_window(&mut app, &ctx);
    click(&mut app, &ctx, "Review…");
    click(&mut app, &ctx, "Save");
    saves_done(&mut app, &ctx);
    click(&mut app, &ctx, "Save");
    saves_done(&mut app, &ctx);
    assert!(matches!(&app.dialog, Dialog::Message(t, _) if t == "Save failed"));
    click(&mut app, &ctx, "OK");
    assert!(!app.quit_ok, "quit with a document that failed to save");
    assert!(app.closing.is_none() && matches!(app.dialog, Dialog::None));
    assert_eq!(ids(&app), all);
    assert!(!app.tabs[0].dirty && app.tabs[1].dirty);
    assert_eq!(pages_in(&a), 2);
    // With one document unsaved, quitting asks about it alone, and Discard quits.
    close_window(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::ConfirmClose(_, true)));
    click(&mut app, &ctx, "Discard");
    assert!(app.quit_ok);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Shapes with outlines thinner than the inspector's smallest width (0.25 pt), selected
/// with the arrow and not touched, are no change: closing doesn't ask, the document stays
/// as it was, and quitting with other changes quits on Discard, with no "The document
/// changed" (the user's find, 2026-10-28: the width field raised them to 0.25 pt).
#[test]
fn thin_shapes_selected_are_no_change() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = thin_tab(&ctx);
    let looks = |app: &App| -> Vec<_> {
        let objs = app.tabs[0].pdf.page_objects(0).unwrap();
        objs.iter().map(|o| (o.bbox, o.line_width)).collect()
    };
    let (was, before) = (looks(&app), app.tabs[0].history());
    app.act(&ctx, Act::Tool(Tool::Select));
    for ids in [&[0][..], &[1], &[0, 1]] {
        select(&mut app, &ctx, ids);
        settled_at(&mut app, &ctx, 1400.0);
        let t = &app.tabs[0];
        assert!(!t.unsaved(), "{ids:?}: selecting them is a change");
        assert_eq!(t.history(), before, "{ids:?}: the document changed");
        assert_eq!(looks(&app), was, "{ids:?}");
    }
    // Quitting with another change unsaved: Discard quits.
    app.tabs[0].dirty = true;
    close_window(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::ConfirmClose(_, true)));
    click_named(&mut app, &ctx, "Discard");
    if let Dialog::Message(_, text) = &app.dialog {
        panic!("Discard said: {text}");
    }
    assert!(app.quit_ok);
}

/// A tab, as if just opened, whose first page has a hairline (0 pt) outlined shape at
/// 300,60 to 380,120 (page points, y down), a red one filled with a 0.1 pt line width
/// set at 300,160 to 380,220, and a 0.5 pt rule along y 292 from x 72 to 272.
fn thin_tab(ctx: &egui::Context) -> App {
    let mut app = app_with(ctx, 1);
    let thin = |p: &mut Pdf| {
        let page = p.page_ids()[0];
        let content = "q 0 w 0 0 1 RG 300 672 80 60 re S Q\n\
                           q 0.1 w 1 0 0 rg 300 572 80 60 re f Q\n\
                           q 0.5 w 0 0 0 RG 72 500 m 272 500 l S Q\n";
        let content = lopdf::Stream::new(lopdf::Dictionary::new(), content.into());
        let s = p.doc.add_object(content);
        let d = p.doc.get_dictionary_mut(page)?;
        d.set("Contents", lopdf::Object::Reference(s));
        Ok(())
    };
    assert!(app.tabs[0].edit(ctx, thin));
    app.tabs[0].dirty = false;
    app
}

/// A rule thinner than the inspector's smallest height (1 pt), moved by its X in the
/// inspector, moves across only: its height isn't made 1 pt.
#[test]
fn a_thin_rule_moved_in_the_inspector_moves_across_only() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = thin_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Select));
    app.open_inspector();
    select(&mut app, &ctx, &[2]);
    let was = boxes(&app, 0)[2];
    assert!(was[3] - was[1] < 1.0, "{was:?}");
    click_named(&mut app, &ctx, "Position and size");
    click_named(&mut app, &ctx, "X");
    let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::A, ctrl)]);
    let typed = vec![egui::Event::Text("100".into())];
    window(&mut app, &ctx, 1400.0, typed);
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Enter, none)]);
    settle(&mut app, &ctx);
    let now = boxes(&app, 0)[2];
    assert!((now[0] - 100.0).abs() < 0.6, "not moved: {now:?}");
    // Made 1 pt tall, a rule moves down by half the difference.
    let (top, bottom) = ((now[1] - was[1]).abs(), (now[3] - was[3]).abs());
    assert!(top < 0.05 && bottom < 0.05, "{was:?} to {now:?}");
}

/// ENH-01: closing the window while a tab's save asks a question asks Quit first;
/// after Cancel the save's question is back, and once answered the tab is saved and
/// closed. Going on to quit instead asks about that document again, once.
#[test]
fn closing_the_window_during_a_save_keeps_the_save() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("close-during-save");
    let path = dir.join("repaired.pdf");
    let front = unsaved_tab(&mut app, &ctx, None);
    unsaved_tab(&mut app, &ctx, Some(path.clone()));
    app.tabs[1].repaired = true;
    app.active = 0;
    app.close_asking(1);
    click(&mut app, &ctx, "Save");
    assert!(matches!(app.dialog, Dialog::ConfirmSaveRepaired(_)));
    close_window(&mut app, &ctx);
    assert!(matches!(app.dialog, Dialog::ConfirmQuit));
    click(&mut app, &ctx, "Cancel");
    assert!(
        matches!(app.dialog, Dialog::ConfirmSaveRepaired(_)),
        "the save's question is gone"
    );
    click(&mut app, &ctx, "Replace original");
    saves_done(&mut app, &ctx);
    assert_eq!(pages_in(&path), 2);
    assert_eq!(ids(&app), [front], "the saved tab wasn't closed");
    // Quitting from the middle of a save: Review asks about each document once.
    let other = unsaved_tab(&mut app, &ctx, Some(path.clone()));
    app.tabs[1].repaired = true;
    app.close_asking(1);
    click(&mut app, &ctx, "Save");
    close_window(&mut app, &ctx);
    click(&mut app, &ctx, "Review…");
    assert!(app.waiting.is_empty(), "the save's question still waits");
    let mut asked = Vec::new();
    while let Dialog::ConfirmClose(a, true) = &app.dialog {
        asked.push(a.tab);
        click(&mut app, &ctx, "Discard");
    }
    assert_eq!(asked, [front, other]);
    assert!(app.quit_ok);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// ENH-35: the file is written on a thread of its own, the next save's held back by
/// the test until it says go. The window meanwhile keeps drawing frames, with the busy
/// sign, and the tab is unsaved until the write is done; then it says Saved, as before.
#[test]
fn saving_writes_on_its_own_thread_while_the_window_keeps_drawing() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("save-thread");
    let path = dir.join("a.pdf");
    unsaved_tab(&mut app, &ctx, Some(path.clone()));
    let (go, gate) = channel();
    app.save_gate = Some(gate);
    app.act(&ctx, Act::Save);
    let tree = settle(&mut app, &ctx);
    assert!(shows(&tree, "Saving a.pdf…"), "no busy sign");
    assert!(!path.exists(), "written before the window drew");
    assert!(app.tabs[0].dirty, "saved before it was written");
    go.send(()).unwrap();
    saves_done(&mut app, &ctx);
    let tree = settle(&mut app, &ctx);
    assert!(!shows(&tree, "Saving a.pdf…"), "the busy sign stayed");
    assert_eq!(app.status, format!("Saved {}", path.display()));
    assert_eq!(pages_in(&path), 2);
    assert!(!app.tabs[0].dirty);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// ENH-35: the document can be changed while it is written. The file gets it as it was
/// when saved, and the tab, changed since, stays unsaved. A question asked about the
/// tab meanwhile still acts on it once the save is done.
#[test]
fn a_document_changed_while_it_is_saved_stays_unsaved() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("save-changed");
    let path = dir.join("form.pdf");
    form_file(&path, "AlphaUnique");
    open_and_wait(&mut app, &ctx, &path, 1);
    fill(&mut app, &ctx, "Notes", "Saved");
    let (go, gate) = channel();
    app.save_gate = Some(gate);
    app.act(&ctx, Act::Save);
    fill(&mut app, &ctx, "Notes", "After");
    app.act(&ctx, Act::FlattenForm);
    assert!(matches!(app.dialog, Dialog::ConfirmFlatten(_)));
    go.send(()).unwrap();
    saves_done(&mut app, &ctx);
    assert_eq!(field_in(&path, "Notes"), "Saved");
    assert!(
        app.tabs[0].dirty,
        "a change made during the save counts as saved"
    );
    assert_eq!(saved_field(&app.tabs[0], "Notes"), "After");
    click(&mut app, &ctx, "Flatten form");
    assert!(
        matches!(app.dialog, Dialog::None),
        "the question no longer applied"
    );
    assert!(app.tabs[0].pdf.form_fields().is_empty(), "not flattened");
    // Saved again, with nothing changed during the save, it is saved.
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert!(!app.tabs[0].dirty);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// ENH-35: Save chosen again while the tab's save is written saves again once it ends,
/// with what changed meanwhile; Reload and signing wait, saying so.
#[test]
fn saving_again_reloading_and_signing_wait_for_the_save() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("save-again");
    let path = dir.join("a.pdf");
    unsaved_tab(&mut app, &ctx, Some(path.clone()));
    let (go, gate) = channel();
    app.save_gate = Some(gate);
    app.act(&ctx, Act::Save);
    let c = app.state(&ctx);
    for a in [Act::Reload, Act::SignDigital, Act::Certify] {
        assert!(!(actions::get(a).enabled)(&c), "{a:?} on while saving");
    }
    app.act(&ctx, Act::Reload);
    assert_eq!(message(&app).0, "Still saving");
    app.dialog = Dialog::None;
    assert!(app.tabs[0].edit(&ctx, |p| p.insert_blank(2, 300.0, 500.0)));
    app.act(&ctx, Act::Save);
    assert_eq!(app.saves.len(), 1, "two saves of a tab at once");
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| a.saves.is_empty());
    assert_eq!(pages_in(&path), 2);
    assert!(app.tabs[0].dirty);
    // The second save starts once the first has ended.
    saves_done(&mut app, &ctx);
    assert!(app.after_saves.is_empty());
    saves_done(&mut app, &ctx);
    assert_eq!(pages_in(&path), 3);
    assert!(!app.tabs[0].dirty);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// ENH-35: closing the tab, quitting and closing the window wait for a save being
/// written, then go on as usual (here with nothing left unsaved, without asking). At
/// exit, a save still being written is finished first.
#[test]
fn closing_and_quitting_wait_for_a_save() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let dir = test_dir("save-close");
    let path = dir.join("a.pdf");
    let start = |path: &Path| {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        unsaved_tab(&mut app, &ctx, Some(path.to_path_buf()));
        let (go, gate) = channel();
        app.save_gate = Some(gate);
        app.act(&ctx, Act::Save);
        (app, go)
    };
    let (mut app, go) = start(&path);
    app.close_asking(0);
    assert_eq!(app.tabs.len(), 1, "closed before it was saved");
    assert!(
        matches!(app.dialog, Dialog::None),
        "asked about a tab being saved"
    );
    go.send(()).unwrap();
    saves_done(&mut app, &ctx);
    assert!(app.tabs.is_empty(), "not closed once saved");
    assert_eq!(pages_in(&path), 2);

    for close in [false, true] {
        let (mut app, go) = start(&path);
        if close {
            close_window(&mut app, &ctx);
        } else {
            app.act(&ctx, Act::Quit);
        }
        assert!(
            !app.quit_ok && matches!(app.dialog, Dialog::None),
            "{close}"
        );
        go.send(()).unwrap();
        saves_done(&mut app, &ctx);
        assert!(app.quit_ok, "didn't quit once saved ({close})");
    }

    std::fs::remove_file(&path).unwrap();
    let (mut app, go) = start(&path);
    let later = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        go.send(()).unwrap();
    });
    eframe::App::on_exit(&mut app);
    assert_eq!(pages_in(&path), 2, "the exit didn't wait for the save");
    later.join().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// ENH-35: a check of the files, done when the window comes back to the front, that
/// ends while a tab's own save replaces its file doesn't say another app changed it.
#[test]
fn a_file_check_during_its_save_is_left_out() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("save-check");
    let path = dir.join("form.pdf");
    form_file(&path, "AlphaUnique");
    open_and_wait(&mut app, &ctx, &path, 1);
    fill(&mut app, &ctx, "Notes", "Ours");
    let (go, gate) = channel();
    app.save_gate = Some(gate);
    app.act(&ctx, Act::Save);
    let known = app.tabs[0].disk.clone().unwrap();
    form_file(&dir.join("other.pdf"), "Other");
    let other = disk::version(&dir.join("other.pdf")).unwrap();
    let found = vec![(app.tabs[0].id, known, OnDisk::Changed(other))];
    app.tx.send(Loaded::Disk(found)).unwrap();
    app.poll_loads(&ctx);
    let mut b = app.tabs[0].banners.iter();
    assert!(
        !b.any(|b| b.kind == BannerKind::ChangedOnDisk),
        "said changed"
    );
    go.send(()).unwrap();
    saves_done(&mut app, &ctx);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A file whose time changed, or is too close to its reading to trust (PB-28), is read
/// in full at each check; found unchanged, it becomes the version known, so that Save
/// doesn't read the whole file again at every check before writing (ENH-35's
/// measurement).
#[test]
fn a_file_found_unchanged_becomes_the_version_known() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("save-known");
    let path = dir.join("form.pdf");
    form_file(&path, "AlphaUnique");
    open_and_wait(&mut app, &ctx, &path, 1);
    let before = app.tabs[0].disk.clone();
    // Touched, as a sync tool might: the same bytes with a new time.
    let f = std::fs::File::options().write(true).open(&path).unwrap();
    f.set_modified(std::time::SystemTime::now()).unwrap();
    drop(f);
    let known = app.stale(0, &path).expect("unchanged");
    assert_ne!(app.tabs[0].disk, before, "the file read again isn't known");
    assert_eq!(known, app.tabs[0].disk, "and it may be replaced");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// L-04: a file that can't be read is said to be so, opened or appended, not taken for
/// a protected one because "password" is in its name.
#[test]
fn a_missing_file_named_for_a_password_is_said_not_asked_for() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    let missing = test_dir("password-named").join("password-guide.pdf");
    app.spawn_open(&ctx, missing.clone(), None, None);
    wait_for(&mut app, &ctx, |a| a.opening.is_empty());
    assert_eq!(asked_password(&app), None, "a password asked for, opening");
    let (title, text) = message(&app);
    assert_eq!(title, CANNOT_OPEN);
    assert!(text.contains("password-guide.pdf"), "{text}");
    app.dialog = Dialog::None;
    app.merge_files(&ctx, std::slice::from_ref(&missing));
    wait_for(&mut app, &ctx, |a| !a.busy);
    assert_eq!(
        asked_password(&app),
        None,
        "a password asked for, appending"
    );
    let (title, text) = message(&app);
    assert_eq!(title, "Append failed");
    assert!(text.contains("password-guide.pdf"), "{text}");
}

/// The audit's A17 (BUG-20): Append PDFs asks for a protected file's password (again
/// when wrong) and adds every file's pages in order in one step; Skip this file leaves
/// that one out; Cancel, or a file that can't be read, adds nothing.
#[test]
fn append_asks_for_a_protected_files_password() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    let dir = test_dir("append");
    let (one, locked) = (dir.join("one.pdf"), dir.join("locked.pdf"));
    let (three, broken) = (dir.join("three.pdf"), dir.join("broken.pdf"));
    pages_file(&one, 100.0, 1, None);
    pages_file(&locked, 200.0, 2, Some("walrus"));
    pages_file(&three, 300.0, 1, None);
    std::fs::write(&broken, "not a PDF").unwrap();
    let files = [one.clone(), locked.clone(), three.clone()];
    let before = widths(&app, 0);
    assert_eq!(before, [612.0, 612.0]);

    app.merge_files(&ctx, &files);
    wait_for(&mut app, &ctx, |a| !a.busy);
    assert_eq!(asked_password(&app).as_ref(), Some(&locked), "not asked");
    answer(&mut app, &ctx, "wrong", "Add pages");
    wait_for(&mut app, &ctx, |a| !a.busy);
    assert!(matches!(&app.dialog, Dialog::Password(s, ..) if s.error.is_some()));
    assert_eq!(widths(&app, 0), before);
    answer(&mut app, &ctx, "walrus", "Add pages");
    wait_for(&mut app, &ctx, |a| !a.busy);
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(widths(&app, 0), [612.0, 612.0, 100.0, 200.0, 200.0, 300.0]);
    assert!(app.tabs[0].copy.protected, "pages of a protected file");
    app.act(&ctx, Act::Undo);
    assert_eq!(widths(&app, 0), before, "not one step");

    app.merge_files(&ctx, &files);
    wait_for(&mut app, &ctx, |a| !a.busy);
    click(&mut app, &ctx, "Skip this file");
    wait_for(&mut app, &ctx, |a| !a.busy);
    assert_eq!(widths(&app, 0), [612.0, 612.0, 100.0, 300.0]);
    app.act(&ctx, Act::Undo);

    let state = app.tabs[0].state();
    app.merge_files(&ctx, &files);
    wait_for(&mut app, &ctx, |a| !a.busy);
    click(&mut app, &ctx, "Cancel");
    assert!(matches!(app.dialog, Dialog::None));
    assert!(app.tabs[0].state() == state, "Cancel changed it");

    app.merge_files(&ctx, &[one.clone(), broken.clone()]);
    wait_for(&mut app, &ctx, |a| !a.busy);
    let (title, text) = message(&app);
    assert_eq!(title, "Append failed");
    assert!(
        text.contains("broken.pdf") && text.ends_with("Nothing was added."),
        "{text}"
    );
    assert!(app.tabs[0].state() == state);
    click(&mut app, &ctx, "OK");

    // Its tab closed while the files are read.
    app.merge_files(&ctx, std::slice::from_ref(&one));
    app.close_tab(0);
    wait_for(&mut app, &ctx, |a| !a.busy);
    assert_eq!(message(&app).0, "Pages not added");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A one-page form whose field Name holds `answer` with no drawing of its own, as apps
/// that leave the drawing to the reader save it, at `path`.
fn undrawn_form_file(path: &Path, answer: lopdf::Object) {
    let mut pdf = form_doc(&[("Name", 1)]);
    let catalog = pdf.doc.catalog().unwrap();
    let form = catalog.get(b"AcroForm").unwrap().as_dict().unwrap();
    let field = form.get(b"Fields").unwrap().as_array().unwrap()[0].clone();
    let field = field.as_reference().unwrap();
    pdf.doc.get_dictionary_mut(field).unwrap().set("V", answer);
    pdf.save(path).unwrap();
}

/// A one-page form made for Adobe Reader alone (XFA), its pages holding only a notice,
/// at `path`.
fn xfa_file(path: &Path) {
    use lopdf::{dictionary, Object};
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let only = dictionary! {
        "Fields" => Vec::<Object>::new(),
        "XFA" => Object::string_literal("<xdp/>"),
    };
    pdf.doc.catalog_mut().unwrap().set("AcroForm", only);
    pdf.save(path).unwrap();
}

/// The names and values of `pdf`'s form fields.
fn field_values(pdf: &Pdf) -> Vec<(String, limarepdf_core::FieldValue)> {
    let fields = pdf.form_fields().into_iter();
    fields.map(|f| (f.name, f.value)).collect()
}

/// #235: Append PDFs adds a file with form fields without asking, its fields fillable
/// beside the document's, one named as the document's renamed, which a message says;
/// Undo removes the pages and their fields in one step. An answer LimarePDF can't draw
/// is left for other readers to draw. A form made for Adobe Reader alone (XFA) adds
/// nothing, named; into one, the fields are drawn onto their pages once asked (the
/// audit's A16, BUG-19), and Cancel, or an answer LimarePDF can't draw, adds nothing.
#[test]
fn append_keeps_the_form_fields_of_added_pages_fillable() {
    use limarepdf_core::FieldValue::Text;
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("append-forms");
    let (own, filled) = (dir.join("own.pdf"), dir.join("filled.pdf"));
    let (plain, foreign) = (dir.join("plain.pdf"), dir.join("foreign.pdf"));
    let xfa = dir.join("xfa.pdf");
    form_file(&own, "Grace");
    undrawn_form_file(&filled, lopdf::Object::string_literal("Ada Lovelace"));
    pages_file(&plain, 100.0, 1, None);
    // Text in characters LimarePDF can't write in a field yet (Hebrew, right to left).
    let mut utf16 = vec![0xFE, 0xFF];
    utf16.extend("שלום".encode_utf16().flat_map(u16::to_be_bytes));
    undrawn_form_file(
        &foreign,
        lopdf::Object::String(utf16, lopdf::StringFormat::Hexadecimal),
    );
    xfa_file(&xfa);
    open_and_wait(&mut app, &ctx, &own, 1);

    app.merge_files(&ctx, &[plain.clone(), filled.clone()]);
    wait_for(&mut app, &ctx, |a| !a.busy);
    let (title, text) = message(&app);
    assert_eq!(title, "Pages added");
    assert_eq!(
        text,
        "Form fields of “filled.pdf” were renamed, as the document already has fields \
             of the same names:\n• “Name” is now “Name-2”\n\nUndo takes the added pages back."
    );
    click(&mut app, &ctx, "OK");
    let mut pdf = app.tabs[0].pdf.clone();
    assert_eq!(pdf.page_count(), 3);
    let own_fields = [
        ("Name".to_string(), Text("Grace".into())),
        ("Notes".to_string(), Text(String::new())),
    ];
    let mut want = own_fields.to_vec();
    want.push(("Name-2".to_string(), Text("Ada Lovelace".into())));
    assert_eq!(field_values(&pdf), want);
    pdf.set_field("Name-2", Text("Hopper".into())).unwrap();
    assert_eq!(field_values(&pdf)[0], own_fields[0], "filled together");
    app.act(&ctx, Act::Undo);
    assert_eq!(app.tabs[0].pdf.page_count(), 1, "not one step");
    assert_eq!(field_values(&app.tabs[0].pdf), own_fields);

    app.merge_files(&ctx, std::slice::from_ref(&foreign));
    wait_for(&mut app, &ctx, |a| !a.busy);
    click(&mut app, &ctx, "OK");
    let pdf = &app.tabs[0].pdf;
    assert_eq!(field_values(pdf)[2], ("Name-2".into(), Text("שלום".into())));
    app.act(&ctx, Act::Undo);

    let state = app.tabs[0].state();
    app.merge_files(&ctx, &[plain.clone(), xfa.clone()]);
    wait_for(&mut app, &ctx, |a| !a.busy);
    let (title, text) = message(&app);
    assert_eq!(title, "Pages not added");
    let named = text.starts_with("“xfa.pdf” is a form made for Adobe Reader");
    assert!(named, "{text}");
    assert!(app.tabs[0].state() == state);
    click(&mut app, &ctx, "OK");

    // Into a form made for Adobe Reader alone, the fields are drawn once asked.
    open_and_wait(&mut app, &ctx, &xfa, 2);
    let state = app.tabs[1].state();
    app.merge_files(&ctx, &[plain.clone(), filled.clone()]);
    wait_for(&mut app, &ctx, |a| !a.busy);
    let Dialog::ConfirmAppendForms(q) = &app.dialog else {
        panic!("not asked");
    };
    assert_eq!(q.names, ["filled.pdf"]);
    click(&mut app, &ctx, "Cancel");
    assert!(matches!(app.dialog, Dialog::None));
    assert!(app.tabs[1].state() == state, "Cancel changed it");

    app.merge_files(&ctx, &[plain.clone(), filled.clone()]);
    wait_for(&mut app, &ctx, |a| !a.busy);
    click(&mut app, &ctx, "Add pages");
    assert!(matches!(app.dialog, Dialog::None));
    let pdf = &app.tabs[1].pdf;
    assert_eq!(pdf.page_count(), 3);
    let drawn = pdf.page_text(2).contains("Ada Lovelace");
    assert!(drawn, "answer not drawn");
    assert!(pdf.form_fields().is_empty() && pdf.xfa_only());
    app.act(&ctx, Act::Undo);
    assert_eq!(app.tabs[1].pdf.page_count(), 1, "not one step");

    let state = app.tabs[1].state();
    app.merge_files(&ctx, &[filled.clone(), foreign.clone()]);
    wait_for(&mut app, &ctx, |a| !a.busy);
    let (title, text) = message(&app);
    assert_eq!(title, "Pages not added");
    assert!(
        text.contains("\"Name\" in “foreign.pdf”") && text.ends_with("Nothing was added."),
        "{text}"
    );
    assert!(app.tabs[1].state() == state);
    std::fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------- batch 24: formatting selected words

/// The font of the lines here: a subset of Helvetica Oblique, which new text can't be
/// written in, so text written again comes out in another font.
const SUBSET: &str = "ABCDEF+Helvetica-Oblique";

/// A tab whose lines, all 20 points in [`SUBSET`], are on page 1 "one two three" and
/// "four five six" ("five" red), and on page 2 "seven eight nine" and the invisible
/// (recognised) "hidden words".
fn subset_tab(app: &mut App, ctx: &egui::Context) {
    use lopdf::{dictionary, Dictionary, Object, Stream};
    let mut pdf = Pdf::new();
    let contents = [
        "BT /F3 20 Tf 72 700 Td (one two three) Tj ET\n\
             BT /F3 20 Tf 72 650 Td (four ) Tj 1 0 0 rg (five) Tj 0 0 0 rg ( six) Tj ET",
        "BT /F3 20 Tf 72 700 Td (seven eight nine) Tj ET\n\
             BT 3 Tr /F3 20 Tf 72 600 Td (hidden words) Tj ET",
    ];
    for (i, c) in contents.iter().enumerate() {
        pdf.insert_blank(i, 612.0, 792.0).unwrap();
        let font = pdf.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => SUBSET,
            "Encoding" => "WinAnsiEncoding",
        });
        let s = (pdf.doc).add_object(Stream::new(Dictionary::new(), c.as_bytes().to_vec()));
        let page = pdf.page_ids()[i];
        let d = pdf.doc.get_dictionary_mut(page).unwrap();
        d.set("Contents", Object::Reference(s));
        let fonts = dictionary! { "F3" => font };
        d.set("Resources", dictionary! { "Font" => fonts });
    }
    assert!(app.add_tab(ctx, pdf, None, None, false));
}

/// Page `page`'s lines in `pdf`, by their text: each part's text and font, parts next
/// to each other in one font (in two font objects, or two colours) together.
fn line_fonts(pdf: &Pdf, page: usize) -> Vec<Vec<(String, String)>> {
    let mut lines: Vec<Vec<(String, String)>> = (pdf.page_objects(page).unwrap())
        .into_iter()
        .filter_map(|o| {
            let text: Vec<char> = o.text?.chars().collect();
            let mut parts: Vec<(String, String)> = Vec::new();
            for s in &o.spans {
                let words: String = text[s.chars.0..s.chars.1].iter().collect();
                match parts.last_mut() {
                    Some((t, f)) if *f == s.font_name => t.push_str(&words),
                    _ => parts.push((words, s.font_name.clone())),
                }
            }
            Some(parts)
        })
        .collect();
    lines.sort();
    lines
}

/// The text of the toast for the tab in front, if one shows.
fn toast(app: &App) -> Option<String> {
    let front = app.tabs.get(app.active).map(|t| t.id);
    let t = app.toasts.iter().find(|t| Some(t.tab) == front)?;
    Some(t.text.clone())
}

/// #393: a toast made in a frame a file chooser held up, as Add language file…'s is,
/// shows for its whole time from the frame after: that frame's time is from before the
/// chooser opened, so counted from it, the toast was gone before it was seen.
#[test]
fn a_toast_after_a_file_chooser_shows_for_its_whole_time() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    let at = |app: &mut App, time: f64| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, TEST_HEIGHT),
            )),
            time: Some(time),
            ..Default::default()
        };
        let mut frame = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut frame));
        out.textures_delta.clear();
    };
    at(&mut app, 10.0);
    // Made with the frame's time, 10 s, the chooser closing 20 s later.
    let text = "Added the language file for Korean".to_string();
    app.notify(&ctx, 0, text.clone(), false);
    at(&mut app, 30.0);
    assert_eq!(
        toast(&app).as_ref(),
        Some(&text),
        "gone as the chooser closed"
    );
    at(&mut app, 30.1);
    at(&mut app, 30.1 + TOAST_SECONDS - 0.5);
    assert_eq!(toast(&app).as_ref(), Some(&text), "gone early");
    at(&mut app, 30.1 + TOAST_SECONDS + 0.5);
    assert_eq!(toast(&app), None, "stayed");
}

/// Lines of parts, each part's text and font, as [`line_fonts`] gives them.
fn fonts_are(lines: &[&[(&str, &str)]]) -> Vec<Vec<(String, String)>> {
    let line = |parts: &&[(&str, &str)]| {
        (parts.iter())
            .map(|(t, f)| (t.to_string(), f.to_string()))
            .collect()
    };
    lines.iter().map(line).collect()
}

/// A window with the subset tab and the words from `anchor` to `end` selected with the
/// read tool.
fn words_selected(
    ctx: &egui::Context,
    anchor: crate::selection::WordAt,
    end: crate::selection::WordAt,
) -> App {
    ctx.enable_accesskit();
    theme::install(ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    subset_tab(&mut app, ctx);
    settle(&mut app, ctx);
    app.tabs[0].ed.selection = Selection::Words { anchor, end };
    settle(&mut app, ctx);
    app
}

/// D1's 1.0 baseline (ENH-05): words selected with the read tool across lines and pages,
/// then Ctrl+B. Those words are bold and still selected; the words around them keep
/// their own font, the subset, as do the other lines; the same after saving and
/// reopening; one Undo takes it all back.
#[test]
fn ctrl_b_makes_words_selected_across_lines_and_pages_bold() {
    let ctx = egui::Context::default();
    let mut app = words_selected(&ctx, (0, 2), (1, 1));
    let (undo, before) = (app.tabs[0].history().1, line_fonts(&app.tabs[0].pdf, 0));
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::B, CTRL)]);
    settle(&mut app, &ctx);
    let bold = "Helvetica-BoldOblique";
    let page_1 = fonts_are(&[
        &[("four five six", bold)],
        &[("one two ", SUBSET), ("three", bold)],
    ]);
    let page_2 = fonts_are(&[
        &[("hidden words", SUBSET)],
        &[("seven eight", bold), (" nine", SUBSET)],
    ]);
    let t = &app.tabs[0];
    assert_eq!(line_fonts(&t.pdf, 0), page_1);
    assert_eq!(line_fonts(&t.pdf, 1), page_2);
    let selected = Selection::Words {
        anchor: (0, 2),
        end: (1, 1),
    };
    assert_eq!(t.ed.selection, selected, "not kept");
    assert_eq!(toast(&app), None);
    let t = &app.tabs[0];
    let saved = saved_pdf(t);
    assert_eq!(line_fonts(&saved, 0), page_1);
    assert_eq!(line_fonts(&saved, 1), page_2);
    assert_eq!(t.history().1, undo + 1, "not one step");
    // Undo and Redo leave the same words selected, as a word processor does.
    app.act(&ctx, Act::Undo);
    assert_eq!(line_fonts(&app.tabs[0].pdf, 0), before);
    assert_eq!(app.tabs[0].history().1, undo);
    settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].ed.selection, selected, "not kept by Undo");
    app.act(&ctx, Act::Redo);
    assert_eq!(line_fonts(&app.tabs[0].pdf, 0), page_1);
    settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].ed.selection, selected, "not kept by Redo");
}

/// Bold and Italic follow Word's rule across the whole selection: some of it bold
/// makes all of it bold; all of it bold takes the bold off. Italic over words all in
/// an oblique font takes the slant off.
#[test]
fn bold_and_italic_follow_words_rule_across_lines() {
    let ctx = egui::Context::default();
    let mut app = words_selected(&ctx, (0, 2), (0, 2));
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::B, CTRL)]);
    settle(&mut app, &ctx);
    // "two three four": "three" bold already, so all of it bold.
    app.tabs[0].ed.selection = Selection::Words {
        anchor: (0, 1),
        end: (0, 3),
    };
    settle(&mut app, &ctx);
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::B, CTRL)]);
    settle(&mut app, &ctx);
    let bold = "Helvetica-BoldOblique";
    let lines = line_fonts(&app.tabs[0].pdf, 0);
    let want = fonts_are(&[
        &[("four", bold), (" five six", SUBSET)],
        &[("one ", SUBSET), ("two three", bold)],
    ]);
    assert_eq!(lines, want);
    // All of it bold: the bold comes off.
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::B, CTRL)]);
    settle(&mut app, &ctx);
    let lines = line_fonts(&app.tabs[0].pdf, 0);
    let fonts: Vec<&str> = (lines.iter().flatten())
        .filter(|(t, _)| ["two three", "four"].contains(&t.as_str()))
        .map(|(_, f)| f.as_str())
        .collect();
    let oblique = "Helvetica-Oblique";
    assert_eq!(fonts, [oblique, oblique], "{lines:?}");
    // Italic over oblique words: upright.
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::I, CTRL)]);
    settle(&mut app, &ctx);
    let lines = line_fonts(&app.tabs[0].pdf, 0);
    assert!(
        (lines.iter().flatten()).any(|(t, f)| t == "two three" && f == "Helvetica"),
        "{lines:?}"
    );
}

/// The inspector shows the selected words' look, headed "Selected text", blank where
/// they mix it; a colour picked makes them all that colour, keeping their font, as one
/// undo step, and they stay selected.
#[test]
fn the_inspector_restyles_selected_words_and_a_pick_unifies_their_colour() {
    let ctx = egui::Context::default();
    let mut app = words_selected(&ctx, (0, 3), (0, 5));
    app.open_inspector();
    settle(&mut app, &ctx);
    assert_eq!(inspector::title(&app.tabs[0]), "Selected text");
    let undo = app.tabs[0].history().1;
    let mut frame = |app: &mut App, events| window(app, &ctx, 1400.0, events);
    click_named(&mut app, &ctx, "Text colour (mixed)");
    settle(&mut app, &ctx);
    click_in_colour_area(&mut app, &ctx, &mut frame, egui::vec2(0.0, 0.0));
    click_named(&mut app, &ctx, "Text colour");
    settle(&mut app, &ctx);
    let t = &app.tabs[0];
    let line = (t.pdf.page_objects(0).unwrap().into_iter())
        .find(|o| o.text.as_deref() == Some("four five six"))
        .expect("the line");
    let looks: Vec<(&str, Option<[f32; 3]>)> = (line.spans.iter())
        .map(|s| (s.font_name.as_str(), s.fill))
        .collect();
    let black = |&(f, c): &(&str, Option<[f32; 3]>)| f == SUBSET && c == Some([0.0; 3]);
    assert!(looks.iter().all(black), "{looks:?}");
    assert_eq!(t.history().1, undo + 1, "not one step");
    assert!(t.ed.selection.words().is_some(), "not kept");
    assert_eq!(inspector::title(t), "Selected text");
}

/// Words that can't be restyled are left as they were and said: invisible recognised
/// text beside visible words, and a selection of only invisible text, which changes
/// nothing.
#[test]
fn invisible_words_in_the_selection_are_left_as_they_were_and_said() {
    let ctx = egui::Context::default();
    let mut app = words_selected(&ctx, (1, 2), (1, 4));
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::B, CTRL)]);
    settle(&mut app, &ctx);
    let page_2 = fonts_are(&[
        &[("hidden words", SUBSET)],
        &[("seven eight ", SUBSET), ("nine", "Helvetica-BoldOblique")],
    ]);
    assert_eq!(line_fonts(&app.tabs[0].pdf, 1), page_2);
    let said = "Not changed: 1 line of invisible recognised text";
    assert_eq!(toast(&app).as_deref(), Some(said));
    // Only invisible words: nothing changes, and that is said.
    app.toasts.clear();
    app.tabs[0].ed.selection = Selection::Words {
        anchor: (1, 3),
        end: (1, 4),
    };
    settle(&mut app, &ctx);
    let history = app.tabs[0].history();
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::B, CTRL)]);
    settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].history(), history);
    assert_eq!(toast(&app).as_deref(), Some(said));
    assert_ne!(inspector::title(&app.tabs[0]), "Selected text");
}

/// Ctrl+B and Ctrl+I also change a line selected whole with the arrow, as its
/// inspector's buttons do.
#[test]
fn ctrl_b_makes_a_line_selected_with_the_arrow_bold() {
    let ctx = egui::Context::default();
    let mut app = words_selected(&ctx, (0, 0), (0, 0));
    let t = &mut app.tabs[0];
    t.ed.set_tool(Tool::Select);
    let id = (t.pdf.page_objects(0).unwrap().into_iter())
        .find(|o| o.text.as_deref() == Some("one two three"))
        .expect("the line")
        .id;
    t.ed.select_object(0, id);
    settle(&mut app, &ctx);
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::B, CTRL)]);
    settle(&mut app, &ctx);
    let lines = line_fonts(&app.tabs[0].pdf, 0);
    let bold = "Helvetica-BoldOblique";
    assert_eq!(lines[1], fonts_are(&[&[("one two three", bold)]])[0]);
}

/// Selected words are shaded one band a line, the spaces between them too, as word
/// processors shade a selection, not a box a word.
#[test]
fn selected_words_are_shaded_one_band_a_line() {
    let ctx = egui::Context::default();
    let mut app = words_selected(&ctx, (0, 0), (0, 4));
    let tree = settle(&mut app, &ctx);
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, TEST_HEIGHT),
        )),
        ..Default::default()
    };
    let mut f = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(&mut app, ui, &mut f));
    out.textures_delta.clear();
    let fill = theme::text_shading(ctx.global_style().visuals.dark_mode);
    fn walk(s: &egui::Shape, fill: egui::Color32, out: &mut Vec<egui::Rect>) {
        match s {
            egui::Shape::Rect(r) if r.fill == fill => out.push(r.rect),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, fill, out)),
            _ => {}
        }
    }
    let mut bands = Vec::new();
    for c in &out.shapes {
        walk(&c.shape, fill, &mut bands);
    }
    bands.retain(|r| page.contains_rect(*r));
    // "one two three" and "four five": each band from its first word to its last.
    let words = app.tabs[0].pdf.page_words(0).unwrap();
    let k = page.width() / 612.0;
    let x = |v: f32| page.min.x + v * k;
    assert_eq!(bands.len(), 2, "{bands:?}");
    for (band, (first, last)) in bands.iter().zip([(0, 2), (3, 4)]) {
        let (left, right) = (x(words[first].bbox[0]), x(words[last].bbox[2]));
        assert!((band.left() - left).abs() < 1.0, "{band:?} from {left}");
        assert!((band.right() - right).abs() < 1.0, "{band:?} to {right}");
    }
}

/// The floating toolbar over selected words has Bold and Italic.
#[test]
fn the_floating_toolbar_has_bold_and_italic_for_selected_words() {
    let ctx = egui::Context::default();
    let mut app = words_selected(&ctx, (0, 0), (0, 1));
    let tree = settle(&mut app, &ctx);
    assert!(node(&tree, "Italic").is_some());
    click_named(&mut app, &ctx, "Bold");
    settle(&mut app, &ctx);
    let lines = line_fonts(&app.tabs[0].pdf, 0);
    let bold = "Helvetica-BoldOblique";
    let want = fonts_are(&[&[("one two", bold), (" three", SUBSET)]]);
    assert_eq!(lines[1], want[0]);
}

/// The line editor keeps the words left as they were in their own font too: Ctrl+B on a
/// word double-clicked makes that word bold, the rest of the line staying in the subset.
#[test]
fn the_line_editor_keeps_untouched_words_in_their_own_font() {
    let ctx = egui::Context::default();
    let mut app = words_selected(&ctx, (0, 0), (0, 0));
    app.tabs[0].ed.selection = Selection::None;
    let time = std::cell::Cell::new(10.0);
    let mut tree = timed_frame(&mut app, &ctx, &time, vec![]);
    for _ in 0..25 {
        tree = timed_frame(&mut app, &ctx, &time, vec![]);
    }
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    // "two", from about 111 to 142 points across, its baseline 92 down.
    let p = page.min + egui::vec2(125.0, 86.0) * k;
    timed_frame(&mut app, &ctx, &time, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..2 {
        timed_frame(&mut app, &ctx, &time, vec![press(p, true)]);
        timed_frame(&mut app, &ctx, &time, vec![press(p, false)]);
    }
    for _ in 0..3 {
        timed_frame(&mut app, &ctx, &time, vec![]);
    }
    timed_frame(&mut app, &ctx, &time, vec![key_with(Key::B, CTRL)]);
    let esc = key_with(Key::Escape, egui::Modifiers::NONE);
    timed_frame(&mut app, &ctx, &time, vec![esc]);
    for _ in 0..2 {
        timed_frame(&mut app, &ctx, &time, vec![]);
    }
    let lines = line_fonts(&app.tabs[0].pdf, 0);
    let bold = "Helvetica-BoldOblique";
    let want = fonts_are(&[&[("one ", SUBSET), ("two", bold), (" three", SUBSET)]]);
    assert_eq!(lines[1], want[0]);
    assert_eq!(toast(&app), None);
}

/// `n` lines of 12-point text 15 points apart from `top` down, starting `x` points across
/// and `wide` (about 450 points long) or short (about 70); line `odd` says "otter" where
/// the others say "walrus", or, short, "seal", so that no other line is longer.
fn paragraph(x: f32, top: f32, n: usize, odd: usize, wide: bool) -> Vec<(String, egui::Pos2)> {
    (0..n)
        .map(|i| {
            let who = match (i == odd, wide) {
                (true, _) => "otter",
                (false, true) => "walrus",
                (false, false) => "seal",
            };
            let text = if wide {
                format!("The {who} ate fish by the sea and the seal ate fish by the shore {i}")
            } else {
                format!("The {who} ate")
            };
            (text, egui::pos2(x, top + 15.0 * i as f32))
        })
        .collect()
}

/// A tab of one page 612 points wide and `h` high, with `lines` on it (Helvetica, 12
/// points, each from its place), and the read tool.
fn lines_tab(app: &mut App, ctx: &egui::Context, h: f32, lines: &[(String, egui::Pos2)]) {
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, h).unwrap();
    for (text, at) in lines {
        let font = FontChoice::default();
        pdf.add_text(0, (at.x, at.y), text, font, 12.0, [0.0; 3])
            .unwrap();
    }
    assert!(app.add_tab(ctx, pdf, None, None, false));
    app.act(ctx, Act::Tool(Tool::Read));
}

/// The floating bar's buttons, by name and place: those in the row of its Dock button,
/// which only the bar has, up to it, as far as its widest (a line being edited's, about
/// 410 points with its frame since NEW-15's Centre) reaches.
fn bar_buttons(tree: &egui::accesskit::TreeUpdate) -> Vec<(String, egui::Rect)> {
    let Some((dock, _)) = node(tree, "Dock controls on the right") else {
        return Vec::new();
    };
    let button = |(_, n): &&(egui::accesskit::NodeId, egui::accesskit::Node)| {
        n.role() == egui::accesskit::Role::Button
    };
    (tree.nodes.iter().filter(button))
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            let r = egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            );
            let row = (r.center().y - dock.center().y).abs() < 2.0
                && r.max.x <= dock.max.x
                && dock.min.x - r.min.x < 440.0;
            row.then(|| (n.label().unwrap_or_default().to_string(), r))
        })
        .collect()
}

/// Opens the line saying "otter" in the active tab for editing on the page, a
/// double-click on that word with the read tool, in windows `width` wide; returns the
/// window's tree then and the size of a point on screen. `case` names the test's case.
fn edit_otter(
    app: &mut App,
    ctx: &egui::Context,
    width: f32,
    case: &str,
) -> (egui::accesskit::TreeUpdate, f32) {
    let tree = settled_at(app, ctx, width);
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    let words = app.tabs[app.active].pdf.page_words(0).unwrap();
    let otter = words.iter().find(|w| w.text == "otter");
    let otter = otter.expect("otter").bbox;
    let at = egui::vec2((otter[0] + otter[2]) / 2.0, (otter[1] + otter[3]) / 2.0);
    let p = page.min + at * k;
    window(app, ctx, width, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..2 {
        window(app, ctx, width, vec![press(p, true)]);
        window(app, ctx, width, vec![press(p, false)]);
    }
    let tree = settled_at(app, ctx, width);
    let mut labels = tree.nodes.iter().filter_map(|(_, n)| n.label());
    let editing = labels.any(|l| l.starts_with("Editing text: The otter"));
    assert!(editing, "{case}: the line isn't being edited");
    (tree, k)
}

/// The tab and the window's title say unsaved as soon as a line being edited is typed
/// in, as word processors mark a document changed at the first key, not only once the
/// line is kept; a line opened and left as it was is no change.
#[test]
fn typing_in_a_line_marks_the_tab_unsaved_at_once() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    lines_tab(&mut app, &ctx, 400.0, &paragraph(72.0, 100.0, 3, 1, false));
    let unsaved = |tree: &egui::accesskit::TreeUpdate| {
        let tab = |n: &egui::accesskit::Node| n.role() == egui::accesskit::Role::Tab;
        let mut tabs = tree.nodes.iter().filter(|(_, n)| tab(n));
        tabs.any(|(_, n)| n.label().is_some_and(|l| l.ends_with(", unsaved")))
    };
    let (tree, _) = edit_otter(&mut app, &ctx, 1400.0, "opened");
    assert!(!unsaved(&tree), "opened, not typed in");
    assert!(!app.last_title.contains('*'), "{}", app.last_title);
    window(&mut app, &ctx, 1400.0, vec![egui::Event::Text("s".into())]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(unsaved(&tree), "the tab");
    assert_eq!(app.last_title, "Untitled * - LimarePDF");
    assert!(!app.tabs[0].dirty, "kept already");
}

/// While a line is edited the status bar says so, and the inspector names the PDF's
/// font and says, as the line is typed, whether it keeps that font: kept for plain
/// ASCII in a font that can take it; where a character can't be, the words typed are
/// in the nearest standard font and the rest keep theirs (ENH-39's scope and font).
#[test]
fn a_line_edit_says_its_scope_and_whether_its_font_is_kept() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    lines_tab(&mut app, &ctx, 400.0, &paragraph(72.0, 100.0, 3, 1, false));
    let status = |tree: &egui::accesskit::TreeUpdate| {
        let mut values = tree.nodes.iter().filter_map(|(_, n)| n.value());
        values.any(|v| v.starts_with("Editing one line"))
    };
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(!status(&tree), "said before a line was edited");
    let (tree, _) = edit_otter(&mut app, &ctx, 1400.0, "opened");
    assert!(status(&tree), "the status bar");
    let says = inspector_says(&tree);
    let has = |says: &[String], s: &str| says.iter().any(|x| x == s);
    assert!(
        has(&says, "PDF font") && has(&says, "Helvetica"),
        "{says:?}"
    );
    assert!(has(&says, "Preserved"), "{says:?}");
    window(&mut app, &ctx, 1400.0, vec![egui::Event::Text("s".into())]);
    let says = inspector_says(&settled_at(&mut app, &ctx, 1400.0));
    assert!(has(&says, "Preserved"), "plain ASCII: {says:?}");
    window(&mut app, &ctx, 1400.0, vec![egui::Event::Text("é".into())]);
    let says = inspector_says(&settled_at(&mut app, &ctx, 1400.0));
    assert!(has(&says, "Partly preserved"), "{says:?}");
    // All of it typed over.
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::A, CTRL)]);
    window(&mut app, &ctx, 1400.0, vec![egui::Event::Text("é".into())]);
    let says = inspector_says(&settled_at(&mut app, &ctx, 1400.0));
    assert!(has(&says, "Nearest standard"), "{says:?}");
    assert!(!has(&says, "Partly preserved"), "{says:?}");
}

/// Text typed on past the end of its line into the line beside it, or past the page's
/// edge, says so on a tag by its outline, in the caution colour; nothing is shrunk or
/// moved. New text past the edge says so too.
#[test]
fn typing_on_past_a_line_says_what_it_runs_over() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let lines = [
        ("The otter ate", (72.0, 100.0)),
        ("Seal", (200.0, 100.0)),
        ("The walrus ate", (515.0, 160.0)),
    ];
    let lines = lines.map(|(s, (x, y))| (s.to_string(), egui::pos2(x, y)));
    lines_tab(&mut app, &ctx, 400.0, &lines);
    let says = |tree: &egui::accesskit::TreeUpdate, s: &str| {
        tree.nodes.iter().any(|(_, n)| n.value() == Some(s))
    };
    let (over, past) = ("Over other text", "Past the page edge");
    let page = |app: &mut App| {
        let tree = settled_at(app, &ctx, 1400.0);
        let (page, _) = node(&tree, "Page 1").expect("the page");
        (page.min, page.width() / 612.0)
    };
    // Double-click `word` to edit its line.
    let open = |app: &mut App, word: &str| {
        let (min, k) = page(app);
        let words = app.tabs[0].pdf.page_words(0).unwrap();
        let b = words.iter().find(|w| w.text == word).expect(word).bbox;
        let p = min + egui::vec2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0) * k;
        window(app, &ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
        for _ in 0..2 {
            window(app, &ctx, 1400.0, vec![press(p, true)]);
            window(app, &ctx, 1400.0, vec![press(p, false)]);
        }
        settled_at(app, &ctx, 1400.0)
    };
    let typed = |app: &mut App, text: &str| {
        window(app, &ctx, 1400.0, vec![egui::Event::Text(text.into())]);
        settled_at(app, &ctx, 1400.0)
    };
    let tree = open(&mut app, "otter");
    assert!(app.tabs[0].ed.editing_line());
    assert!(!says(&tree, over) && !says(&tree, past), "as it was");
    let esc = |app: &mut App| {
        let esc = key_with(Key::Escape, egui::Modifiers::NONE);
        window(app, &ctx, 1400.0, vec![esc]);
    };
    let tree = typed(&mut app, "otter and the seal ate fish by the sea");
    assert!(says(&tree, over) && !says(&tree, past), "into Seal");
    esc(&mut app);
    let tree = open(&mut app, "walrus");
    assert!(!says(&tree, over) && !says(&tree, past), "as it was");
    let tree = typed(&mut app, "walrus and the seal");
    assert!(says(&tree, past) && !says(&tree, over), "past the edge");
    esc(&mut app);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(!says(&tree, past), "the tag stayed");
    // New text, put down near the edge.
    app.act(&ctx, Act::Tool(Tool::Text));
    let (min, k) = page(&mut app);
    let edge = min + egui::vec2(560.0, 300.0) * k;
    window(&mut app, &ctx, 1400.0, click_at(edge));
    settled_at(&mut app, &ctx, 1400.0);
    let tree = typed(&mut app, "Walrus and seal");
    assert!(says(&tree, past), "new text past the edge");
}

/// Inside a line being edited, Ctrl+X, Ctrl+V, Ctrl+A and Shift+click act on its text,
/// as in a word processor, never on the page's: Cut takes the selected word out and
/// copies it, Paste puts text at the caret, Shift+click selects from the caret to the
/// click, Ctrl+A selects the line's text alone; kept, only that line has changed.
#[test]
fn keys_and_shift_click_inside_a_line_act_on_its_text() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    lines_tab(&mut app, &ctx, 400.0, &paragraph(72.0, 100.0, 3, 1, false));
    let before = line_texts(&app.tabs[0].pdf, 0);
    edit_otter(&mut app, &ctx, 1400.0, "cut");
    let typed = |app: &mut App| focused_text(&settled_at(app, &ctx, 1400.0));
    let type_in = |app: &mut App, event: egui::Event| window(app, &ctx, 1400.0, vec![event]);
    assert_eq!(copied_by(&mut app, &ctx, vec![egui::Event::Cut]), ["otter"]);
    assert_eq!(typed(&mut app).as_deref(), Some("The  ate"));
    type_in(&mut app, egui::Event::Paste("walrus".into()));
    assert_eq!(typed(&mut app).as_deref(), Some("The walrus ate"));
    // From the line's start to a click by its end, Shift held.
    let none = egui::Modifiers::NONE;
    type_in(&mut app, key_with(Key::Home, none));
    let area = app.tabs[0].ed.line_area(0).expect("the line's place");
    let end = area.right_center() - egui::vec2(8.0, 0.0);
    let mut click = vec![egui::Event::PointerMoved(end)];
    click.extend([press(end, true), press(end, false)]);
    window_held(&mut app, &ctx, click, egui::Modifiers::SHIFT);
    window_held(&mut app, &ctx, vec![], none);
    type_in(&mut app, egui::Event::Text("Seal".into()));
    assert_eq!(typed(&mut app).as_deref(), Some("Seal"));
    // Ctrl+A: all of the line, not the page's text.
    type_in(&mut app, key_with(Key::A, CTRL));
    type_in(&mut app, egui::Event::Text("Walrus".into()));
    assert_eq!(typed(&mut app).as_deref(), Some("Walrus"));
    let words = app.tabs[0].ed.selection.words();
    assert!(words.is_none(), "the page's words selected");
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Escape, none)]);
    settled_at(&mut app, &ctx, 1400.0);
    let mut want = before.clone();
    want[1] = "Walrus".into();
    assert_eq!(line_texts(&app.tabs[0].pdf, 0), want);
}

/// What is typed in a line is never lost clicking away and back: a click on the page
/// away from it, or on a page in the side panel, keeps it, and a double-click edits it
/// again (another tab and back: `typing_left_in_another_tab_has_the_keyboard_again_on_return`).
#[test]
fn a_line_typed_in_is_kept_clicking_away_and_back() {
    use egui::accesskit::Role;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    lines_tab(&mut app, &ctx, 400.0, &paragraph(72.0, 100.0, 3, 1, false));
    app.show_view(Side::Pages);
    let ty = Typist::new(&ctx);
    let second = |app: &App| line_texts(&app.tabs[0].pdf, 0)[1].clone();
    // Double-click `word` to edit its line, as a person does.
    let edit = |app: &mut App, word: &str| {
        let (min, k) = ty.page(app);
        let words = app.tabs[0].pdf.page_words(0).unwrap();
        let b = words.iter().find(|w| w.text == word).expect(word).bbox;
        let p = min + egui::vec2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0) * k;
        ty.frame(app, click_at(p));
        ty.frame(app, click_at(p));
        ty.pause(app);
        assert!(app.tabs[0].ed.editing_line(), "{word} isn't edited");
    };
    edit(&mut app, "otter");
    ty.text(&mut app, "walrus");
    // Away on the page, below the text.
    let (min, k) = ty.page(&mut app);
    ty.click(&mut app, min + egui::vec2(300.0, 300.0) * k);
    assert!(!app.tabs[0].ed.editing_line(), "still edited");
    assert_eq!(second(&app), "The walrus ate");
    // Back, by a double-click on the word typed.
    edit(&mut app, "walrus");
    ty.text(&mut app, "seal");
    let tree = ty.pause(&mut app);
    assert_eq!(focused_text(&tree).as_deref(), Some("The seal ate"));
    // Away to the page in the side panel: kept, as a click on the page keeps it.
    let thumb = (tree.nodes.iter())
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Page 1"))
        .and_then(|(_, n)| n.bounds())
        .expect("the thumbnail");
    let (x, y) = ((thumb.x0 + thumb.x1) / 2.0, (thumb.y0 + thumb.y1) / 2.0);
    ty.click(&mut app, egui::pos2(x as f32, y as f32));
    assert!(!app.tabs[0].ed.editing_line(), "still edited");
    assert_eq!(second(&app), "The seal ate");
    edit(&mut app, "seal");
}

/// A line being edited is kept by Save, and the file read back has the words typed in
/// that line and everything else on the page as it was: the other lines' words, fonts
/// and places.
#[test]
fn a_line_edit_saved_and_reopened_changes_only_that_line() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let dir = test_dir("line-saved");
    let path = dir.join("lines.pdf");
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 400.0).unwrap();
    for (text, at) in paragraph(72.0, 100.0, 3, 1, false) {
        let font = FontChoice::default();
        pdf.add_text(0, (at.x, at.y), &text, font, 12.0, [0.0; 3])
            .unwrap();
    }
    pdf.save(&path).unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    open_and_wait(&mut app, &ctx, &path, 1);
    app.act(&ctx, Act::Tool(Tool::Read));
    // Each line but the edited one: its words, font and place.
    let others = |pdf: &Pdf| {
        let objs = pdf.page_objects(0).unwrap().into_iter();
        let lines = objs.filter(|o| o.text.as_deref().is_some_and(|t| !t.contains("otter")));
        let lines = lines.filter(|o| o.text.as_deref().is_some_and(|t| !t.contains("walrus")));
        let line = |o: limarepdf_core::PageObject| {
            let at = o.bbox.map(|v| (v * 100.0).round() as i64);
            (o.text, o.font_name, at)
        };
        lines.map(line).collect::<Vec<_>>()
    };
    let before = others(&app.tabs[0].pdf);
    assert_eq!(before.len(), 2);
    edit_otter(&mut app, &ctx, 1400.0, "saved");
    let walrus = vec![egui::Event::Text("walrus".into())];
    window(&mut app, &ctx, 1400.0, walrus);
    settled_at(&mut app, &ctx, 1400.0);
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    let back = Pdf::from_bytes(&std::fs::read(&path).unwrap(), None).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let want = ["The seal ate", "The walrus ate", "The seal ate"];
    assert_eq!(line_texts(&back, 0), want);
    assert_eq!(others(&back), before);
    assert!(!app.tabs[0].unsaved(), "unsaved after saving");
}

/// A triple-click on a line, as in a word processor, takes the whole line, by the tool
/// in use: the read tool selects its words, the arrow the line, and the Text tool opens
/// it with all of it selected, so typing replaces it.
#[test]
fn a_triple_click_takes_the_line_with_each_tool() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    for tool in [Tool::Read, Tool::Select, Tool::Text] {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        lines_tab(&mut app, &ctx, 400.0, &paragraph(72.0, 100.0, 3, 1, false));
        app.act(&ctx, Act::Tool(tool));
        let words = app.tabs[0].pdf.page_words(0).unwrap();
        let otter = words.iter().position(|w| w.text == "otter").expect("otter");
        // The words of otter's line.
        let line: Vec<usize> = (words.iter().enumerate())
            .filter(|(_, w)| (w.bbox[1] - words[otter].bbox[1]).abs() < 1.0)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(line.len(), 3);
        let b = words[line[1]].bbox;
        let at = egui::vec2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        clicks_on_page(&mut app, &ctx, at, 3);
        let ed = &app.tabs[0].ed;
        match tool {
            Tool::Read => {
                let all = ((0, line[0]), (0, line[2]));
                assert_eq!(ed.selection.words(), Some(all), "{tool:?}");
            }
            Tool::Select => {
                assert_eq!(ed.selected_line_text(), ["The otter ate"], "{tool:?}");
                assert!(!ed.editing_line(), "{tool:?}");
            }
            _ => {
                assert!(ed.editing_line(), "{tool:?}");
                let seal = vec![egui::Event::Text("Seal".into())];
                window(&mut app, &ctx, 1400.0, seal);
                let tree = settled_at(&mut app, &ctx, 1400.0);
                assert_eq!(focused_text(&tree).as_deref(), Some("Seal"), "{tool:?}");
            }
        }
    }
}

/// ENH-20: the floating bar of a line being edited keeps clear of it, next to it: above,
/// below or beside it where that covers no other text, else just above or below it,
/// over as little text as can be (the user's finding: by a heading with text all round
/// it, it went to the top of the view); never over the line (and its caret); at the
/// page's top, bottom and edges, at three zooms and in a narrow window.
#[test]
fn the_floating_bar_keeps_clear_of_the_line_being_edited() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let cases = [
        "paragraph",
        "paragraph at half size",
        "paragraph at twice the size",
        "narrow window",
        "heading among columns",
        "top of the page",
        "bottom of the page",
        "left edge",
        "right edge",
    ];
    // A heading in the middle of three columns, a line across the page just above it
    // and two lines of its column below it.
    let mut columns = vec![(
        "For questions about the walrus and the seal see the shore".to_string(),
        egui::pos2(72.0, 285.0),
    )];
    for (x, y, who) in [(72.0, 300.0, "walrus"), (250.0, 300.0, "otter")] {
        columns.push((format!("The {who} ate"), egui::pos2(x, y)));
    }
    for (x, y) in [(330.0, 300.0), (250.0, 315.0), (250.0, 330.0)] {
        columns.push(("The walrus ate".to_string(), egui::pos2(x, y)));
    }
    for case in cases {
        // The page's height and lines: a paragraph across it, short lines at an edge, or
        // the columns.
        let (h, lines) = match case {
            "heading among columns" => (792.0, columns.clone()),
            "top of the page" => (792.0, paragraph(72.0, 14.0, 3, 0, true)),
            "bottom of the page" => (120.0, paragraph(72.0, 75.0, 3, 2, true)),
            "left edge" => (792.0, paragraph(3.0, 300.0, 3, 1, false)),
            "right edge" => (792.0, paragraph(538.0, 300.0, 3, 1, false)),
            _ => (792.0, paragraph(72.0, 300.0, 9, 4, true)),
        };
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        lines_tab(&mut app, &ctx, h, &lines);
        match case {
            "paragraph at half size" => app.tabs[0].set_zoom(0.5),
            "paragraph at twice the size" => app.tabs[0].set_zoom(2.0),
            _ => {}
        }
        let narrow = case == "narrow window";
        let width = if narrow { 700.0 } else { 1400.0 };
        // The paragraph's middle in view, or the page from its top.
        let top = match case {
            "paragraph" | "paragraph at twice the size" => 250.0,
            "left edge" | "right edge" | "heading among columns" => 250.0,
            _ => 0.0,
        };
        // Narrow, the panels fold away over some frames.
        for _ in 0..40 {
            window(&mut app, &ctx, width, vec![]);
        }
        app.tabs[0].go_to_at(0, top);
        let (tree, k) = edit_otter(&mut app, &ctx, width, case);
        let buttons = bar_buttons(&tree);
        let bar = (buttons.iter().map(|(_, r)| *r))
            .reduce(|a, b| a.union(b))
            .unwrap_or_else(|| panic!("{case}: no bar"));
        let (page, _) = node(&tree, "Page 1").expect("the page");
        let mut objs = app.tabs[0].pdf.page_objects(0).unwrap();
        objs.retain(|o| o.text.is_some());
        objs.sort_by(|a, b| a.bbox[1].total_cmp(&b.bbox[1]));
        let screen = |b: [f32; 4]| {
            egui::Rect::from_min_max(
                page.min + egui::vec2(b[0], b[1]) * k,
                page.min + egui::vec2(b[2], b[3]) * k,
            )
        };
        let i = (objs.iter())
            .position(|o| o.text.as_deref().is_some_and(|t| t.contains("otter")))
            .expect("the otter line");
        let name = format!("Editing text: {}", objs[i].text.as_deref().unwrap_or(""));
        let (editor, _) = node(&tree, &name).expect("the line editor");
        let line = screen(objs[i].bbox).union(editor);
        assert!(!bar.intersects(line), "{case}: over the line, {bar:?}");
        // Next to it: the bar's frame round its buttons and the line's outline add some
        // points to the gap.
        let apart = (bar.min.y - line.max.y)
            .max(line.min.y - bar.max.y)
            .max(bar.min.x - line.max.x)
            .max(line.min.x - bar.max.x);
        assert!(apart < 24.0, "{case}: {apart} from the line, {bar:?}");
        // With room by the line, over no other line.
        let room = ["bottom of the page", "left edge", "right edge"];
        if room.contains(&case) {
            for (j, o) in objs.iter().enumerate().filter(|(j, _)| *j != i) {
                let r = screen(o.bbox);
                assert!(!bar.intersects(r), "{case}: over line {j}, {bar:?}");
            }
        }
        let shown = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 1000.0));
        assert!(shown.contains_rect(bar), "{case}: out of view, {bar:?}");
    }
}

/// ENH-20: while a line is edited on the page, its floating bar has Bold and Italic for
/// what is selected in it, as Ctrl+B and Ctrl+I there, and a click on them leaves the
/// line open with the keyboard back in it.
#[test]
fn the_floating_bar_styles_the_line_being_edited_and_keeps_it_open() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    lines_tab(&mut app, &ctx, 792.0, &paragraph(72.0, 300.0, 3, 1, true));
    let (tree, _) = edit_otter(&mut app, &ctx, 1400.0, "otter");
    let typing = app.tabs[0].ed.typing_id().expect("typing");
    let mut tree = tree;
    for name in ["Bold", "Italic"] {
        // Where the bar is now: the line, bolder, may move it.
        let buttons = bar_buttons(&tree);
        let names: Vec<&str> = buttons.iter().map(|(n, _)| n.as_str()).collect();
        let r = (buttons.iter())
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("no {name} in the bar: {names:?}"))
            .1;
        window(&mut app, &ctx, 1400.0, click_at(r.center()));
        tree = settled_at(&mut app, &ctx, 1400.0);
        assert_eq!(app.tabs[0].ed.typing_id(), Some(typing), "{name}: ended");
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(typing),
            "{name}: the keyboard isn't back"
        );
    }
    let esc = key_with(Key::Escape, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![esc]);
    settled_at(&mut app, &ctx, 1400.0);
    let lines = line_fonts(&app.tabs[0].pdf, 0);
    let otter = (lines.iter().flatten())
        .find(|(t, _)| t.contains("otter"))
        .expect("the otter line");
    assert_eq!(otter.0.trim(), "otter", "{lines:?}");
    assert_eq!(otter.1, "Helvetica-BoldOblique", "{lines:?}");
}

/// A click on the inspector's heading, or on its Collapse button, leaves a line being
/// edited on the page open with the keyboard back in it, as a panel closing in a word
/// processor leaves the typing open: the heading is part of the inspector's place. So
/// are the collapsed inspector's strip and its pop-out, heading and all.
#[test]
fn the_inspectors_heading_leaves_a_line_edit_open() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    lines_tab(&mut app, &ctx, 792.0, &paragraph(72.0, 300.0, 3, 1, true));
    let (tree, _) = edit_otter(&mut app, &ctx, 1400.0, "otter");
    let typing = app.tabs[0].ed.typing_id().expect("typing");
    let (collapse, _) = node(&tree, "Collapse the inspector").expect("the collapse button");
    // The heading's title, left of the button on its row.
    let title = egui::pos2(collapse.min.x - 80.0, collapse.center().y);
    let heading = inspector::title(&app.tabs[0]);
    let options = "Options for the selection or the document";
    let mut tree = tree;
    // The heading, its button, the strip's Options (the pop-out) and its heading.
    for what in ["heading", "Collapse", "Options", "pop-out"] {
        let at = match what {
            "heading" => title,
            "Collapse" => collapse.center(),
            "Options" => node(&tree, options).expect("Options").0.center(),
            _ => {
                // A label's text is its node's value; the status bar's may say it too,
                // at the window's left.
                let b = (tree.nodes.iter())
                    .filter(|(_, n)| n.value() == Some(heading.as_str()))
                    .filter_map(|(_, n)| n.bounds())
                    .max_by(|a, b| a.x0.total_cmp(&b.x0))
                    .expect("the pop-out's heading");
                egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0)
            }
        };
        window(&mut app, &ctx, 1400.0, click_at(at));
        // The inspector folds away over more frames than one settling.
        settled_at(&mut app, &ctx, 1400.0);
        tree = settled_at(&mut app, &ctx, 1400.0);
        assert_eq!(app.tabs[0].ed.typing_id(), Some(typing), "{what}: ended");
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(typing),
            "{what}: the keyboard isn't back"
        );
    }
    assert!(!app.inspector.shown(), "not collapsed");
    assert!(app.popout, "the pop-out closed");
    // A click on the page beside the pop-out, at its height, is a click away: it ends
    // the line edit, keeping what was typed.
    let (strip, _) = node(&tree, options).unwrap();
    let away = egui::pos2(300.0, strip.center().y + 60.0);
    window(&mut app, &ctx, 1400.0, click_at(away));
    settled_at(&mut app, &ctx, 1400.0);
    let typing = app.tabs[0].ed.typing_id();
    assert_eq!(typing, None, "a click away kept it open");
}

/// `n` clicks in a row at `at` (page points) on page 1 of the active tab, in a window
/// 1400 points wide: two are a double-click, three a triple-click.
fn clicks_on_page(app: &mut App, ctx: &egui::Context, at: egui::Vec2, n: usize) {
    let tree = settled_at(app, ctx, 1400.0);
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let p = page.min + at * (page.width() / 612.0);
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..n {
        window(app, ctx, 1400.0, vec![press(p, true)]);
        window(app, ctx, 1400.0, vec![press(p, false)]);
    }
    settled_at(app, ctx, 1400.0);
}

/// A double-click or triple-click with the read tool off the text, below it or in the
/// margin beside it, selects nothing, as in a word processor: not the nearest word or
/// line, however far away.
#[test]
fn clicks_off_the_text_select_no_far_word_or_line() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    for (case, at, n) in [
        ("double-click below", egui::vec2(300.0, 300.0), 2),
        ("triple-click below", egui::vec2(300.0, 300.0), 3),
        ("double-click in the margin", egui::vec2(20.0, 115.0), 2),
        ("triple-click in the margin", egui::vec2(20.0, 115.0), 3),
    ] {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        lines_tab(&mut app, &ctx, 792.0, &paragraph(72.0, 100.0, 3, 1, true));
        clicks_on_page(&mut app, &ctx, at, n);
        let ed = &app.tabs[0].ed;
        assert_eq!(ed.selection, Selection::None, "{case}");
        assert_eq!(ed.typing_id(), None, "{case}");
    }
}

/// Ctrl+A with the Text tool, nothing being typed, selects the page's text as with the
/// read tool (the Text tool selects words with a drag too); Ctrl+C copies it.
#[test]
fn ctrl_a_with_the_text_tool_selects_the_pages_text() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    lines_tab(&mut app, &ctx, 792.0, &paragraph(72.0, 100.0, 3, 1, true));
    app.act(&ctx, Act::Tool(Tool::Text));
    settled_at(&mut app, &ctx, 1400.0);
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::A, CTRL)]);
    settled_at(&mut app, &ctx, 1400.0);
    let n = app.tabs[0].pdf.page_words(0).unwrap().len();
    let all = Selection::Words {
        anchor: (0, 0),
        end: (0, n - 1),
    };
    assert_eq!(app.tabs[0].ed.selection, all);
    assert_eq!(app.tabs[0].ed.tool, Tool::Text);
    let text = app.tabs[0].ed.selected_text().expect("the text");
    let all = text.starts_with("The walrus ate") && text.contains("otter");
    assert!(all, "{text}");
}

/// An app with a tab of two pages, each with the three lines of `paragraph(72.0, 100.0,
/// 3, 1, true)`, 16 words a line (words 16 to 31 of each page are its line saying
/// "otter"), and the read tool, drawn and settled.
fn two_pages_tab(ctx: &egui::Context) -> App {
    ctx.enable_accesskit();
    theme::install(ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let mut pdf = Pdf::new();
    for page in 0..2 {
        pdf.insert_blank(page, 612.0, 792.0).unwrap();
        for (text, at) in paragraph(72.0, 100.0, 3, 1, true) {
            let font = FontChoice::default();
            pdf.add_text(page, (at.x, at.y), &text, font, 12.0, [0.0; 3])
                .unwrap();
        }
    }
    assert!(app.add_tab(ctx, pdf, None, None, false));
    app.act(ctx, Act::Tool(Tool::Read));
    settled_at(&mut app, ctx, 1400.0);
    app
}

/// Each line of page text on `page` of `pdf`, top to bottom, as it reads.
fn line_texts(pdf: &Pdf, page: usize) -> Vec<String> {
    let mut objs = pdf.page_objects(page).unwrap();
    objs.retain(|o| o.text.is_some());
    objs.sort_by(|a, b| a.bbox[1].total_cmp(&b.bbox[1]));
    objs.into_iter().filter_map(|o| o.text).collect()
}

/// The lines of [`two_pages_tab`]'s pages as they read with the words `cut` (the first
/// and last, by line and word on its page: page 1's lines 0 to 2, page 2's 3 to 5)
/// deleted as a word processor deletes a selection, one space beside them going too.
fn two_pages_without(cut: ((usize, usize), (usize, usize))) -> [Vec<String>; 2] {
    let ((l0, w0), (l1, w1)) = cut;
    let mut lines: Vec<Vec<String>> = (0..6)
        .map(|i| {
            let text = &paragraph(72.0, 100.0, 3, 1, true)[i % 3].0;
            text.split(' ').map(String::from).collect()
        })
        .collect();
    for (l, words) in lines.iter_mut().enumerate() {
        let from = if l == l0 { w0 } else { 0 };
        let to = if l == l1 { w1 + 1 } else { words.len() };
        if l >= l0 && l <= l1 {
            words.drain(from..to);
        }
    }
    let text = |l: &[Vec<String>]| -> Vec<String> {
        (l.iter().filter(|w| !w.is_empty()))
            .map(|w| w.join(" "))
            .collect()
    };
    [text(&lines[..3]), text(&lines[3..])]
}

/// Delete or Backspace with words selected with the read tool takes them out of their
/// lines, as a word processor deletes a selection: across lines and pages in one undo
/// step, with one space beside them where two would be left together or one at a line's
/// start or end (as Word's smart cut has it); a line emptied goes. Nothing is selected
/// after; the same once saved; one Undo puts it all back.
#[test]
fn delete_takes_words_selected_with_the_read_tool_out() {
    let ctx = egui::Context::default();
    let (del, back) = (Key::Delete, Key::Backspace);
    // The words: their first and last by page and index, and by line and index there.
    // Across lines of a paragraph LimarePDF is sure of, they are taken out in it, which
    // rewraps (`tests/paragraphs.rs`); across pages, from each line, which stay apart.
    for (case, key, anchor, end, cut) in [
        ("a word", del, (0, 1), (0, 1), ((0, 1), (0, 1))),
        ("a whole line", back, (0, 16), (0, 31), ((1, 0), (1, 15))),
        ("across pages", del, (0, 46), (1, 1), ((2, 14), (3, 1))),
    ] {
        let mut app = two_pages_tab(&ctx);
        let before = [0, 1].map(|p| line_texts(&app.tabs[0].pdf, p));
        app.tabs[0].ed.selection = Selection::Words { anchor, end };
        settled_at(&mut app, &ctx, 1400.0);
        let undo = app.tabs[0].history().1;
        let key = key_with(key, egui::Modifiers::NONE);
        window(&mut app, &ctx, 1400.0, vec![key]);
        settled_at(&mut app, &ctx, 1400.0);
        let want = two_pages_without(cut);
        let t = &app.tabs[0];
        let now = [0, 1].map(|p| line_texts(&t.pdf, p));
        assert_eq!(now, want, "{case}");
        assert_eq!(t.ed.selection, Selection::None, "{case}");
        assert_eq!(t.history().1, undo + 1, "{case}: not one step");
        let saved = saved_pdf(t);
        assert_eq!([0, 1].map(|p| line_texts(&saved, p)), want, "{case}: saved");
        window(&mut app, &ctx, 1400.0, vec![key_with(Key::Z, CTRL)]);
        settled_at(&mut app, &ctx, 1400.0);
        let back = [0, 1].map(|p| line_texts(&app.tabs[0].pdf, p));
        assert_eq!(back, before, "{case}: Undo");
    }
}

/// A frame of the window 1400 points wide with `events`, and the text it copied.
fn copied_by(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<String> {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, TEST_HEIGHT),
        )),
        events,
        ..Default::default()
    };
    let mut f = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut f));
    out.textures_delta.clear();
    (out.platform_output.commands.into_iter())
        .filter_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text),
            _ => None,
        })
        .collect()
}

/// Ctrl+V as the system sends it while its clipboard holds the text LimarePDF gave it
/// with the pages, fields or lines it holds (#240's Q3); with none given, a word.
fn pasted_back(app: &App) -> Vec<egui::Event> {
    match &app.gave {
        Some(Gave::Text(text)) => vec![egui::Event::Paste(text.clone())],
        _ => vec![egui::Event::Paste("x".into())],
    }
}

/// Ctrl+X (the system's Cut) with words selected with the read tool copies them and
/// takes them out, as Delete does; with lines of page text selected with the arrow, it
/// copies their text and deletes them. One undo step each.
#[test]
fn cut_copies_and_takes_out_words_or_lines() {
    let ctx = egui::Context::default();
    for case in ["words", "lines"] {
        let mut app = two_pages_tab(&ctx);
        let (want, copied) = match case {
            "words" => {
                app.tabs[0].ed.selection = Selection::Words {
                    anchor: (0, 1),
                    end: (0, 2),
                };
                (two_pages_without(((0, 1), (0, 2))), "walrus ate")
            }
            _ => {
                app.act(&ctx, Act::Tool(Tool::Select));
                let objs = app.tabs[0].pdf.page_objects(0).unwrap();
                let otter = |o: &limarepdf_core::PageObject| {
                    o.text.as_deref().is_some_and(|t| t.contains("otter"))
                };
                let id = objs.iter().position(otter).expect("the otter line");
                select(&mut app, &ctx, &[id]);
                let line = "The otter ate fish by the sea and the seal ate fish by the shore 1";
                (two_pages_without(((1, 0), (1, 15))), line)
            }
        };
        settled_at(&mut app, &ctx, 1400.0);
        let undo = app.tabs[0].history().1;
        let said = copied_by(&mut app, &ctx, vec![egui::Event::Cut]);
        settled_at(&mut app, &ctx, 1400.0);
        assert_eq!(said, [copied], "{case}");
        let t = &app.tabs[0];
        assert_eq!([0, 1].map(|p| line_texts(&t.pdf, p)), want, "{case}");
        assert_eq!(t.history().1, undo + 1, "{case}: not one step");
    }
}

/// Typing with words selected with the read tool in one line types over them, as in a
/// word processor: their line opens for editing on the page, what is typed in their
/// place, the keys after it going on in the line; Ctrl+V pastes over them the same way.
/// Esc keeps it, one Undo takes it back. Across paragraphs (here pages) nothing is
/// typed; a note at the selection's end says why. (Across lines of one paragraph it is
/// typed there: `tests/paragraphs.rs`.)
#[test]
fn typing_over_words_selected_with_the_read_tool_replaces_them() {
    let ctx = egui::Context::default();
    let otter = "The otter ate fish by the sea and the seal ate fish by the shore 1";
    let seal = "The seal fish by the sea and the seal ate fish by the shore 1";
    for case in ["typed", "pasted", "across paragraphs"] {
        let mut app = two_pages_tab(&ctx);
        let (anchor, end) = match case {
            "across paragraphs" => ((0, 46), (1, 1)),
            // "otter ate".
            _ => ((0, 17), (0, 18)),
        };
        app.tabs[0].ed.selection = Selection::Words { anchor, end };
        settled_at(&mut app, &ctx, 1400.0);
        let undo = app.tabs[0].history().1;
        match case {
            "pasted" => {
                let paste = egui::Event::Paste("seal".into());
                window(&mut app, &ctx, 1400.0, vec![paste]);
            }
            _ => {
                for c in ["s", "e", "a", "l"] {
                    window(&mut app, &ctx, 1400.0, vec![egui::Event::Text(c.into())]);
                }
            }
        }
        let tree = settled_at(&mut app, &ctx, 1400.0);
        // The note at the selection's end is on the second page, out of view here
        // (`tests/paragraphs.rs` reads it on one page).
        if case == "across paragraphs" {
            let t = &app.tabs[0];
            assert_eq!(t.ed.typing_id(), None, "{case}: typing");
            assert_eq!(t.ed.selection, Selection::Words { anchor, end }, "{case}");
            assert_eq!(line_texts(&t.pdf, 0)[1], otter, "{case}");
            continue;
        }
        // Named by the line as it is in the document.
        let name = format!("Editing text: {otter}");
        let (_, focused) = node(&tree, &name).unwrap_or_else(|| panic!("{case}: not open"));
        assert!(focused, "{case}: the line hasn't the keyboard");
        // The caret after what was typed.
        let id = app.tabs[0].ed.typing_id().expect("typing");
        assert_eq!(page_text::selection(&ctx, id), Some((8, 8)), "{case}");
        let esc = key_with(Key::Escape, egui::Modifiers::NONE);
        window(&mut app, &ctx, 1400.0, vec![esc]);
        settled_at(&mut app, &ctx, 1400.0);
        let t = &app.tabs[0];
        assert_eq!(t.ed.typing_id(), None, "{case}: still typing");
        assert_eq!(line_texts(&t.pdf, 0)[1], seal, "{case}");
        assert_eq!(t.history().1, undo + 1, "{case}: not one step");
        window(&mut app, &ctx, 1400.0, vec![key_with(Key::Z, CTRL)]);
        settled_at(&mut app, &ctx, 1400.0);
        assert_eq!(line_texts(&app.tabs[0].pdf, 0)[1], otter, "{case}: Undo");
    }
}

/// Edit text with words selected with the read tool edits their line on the page with
/// them selected there; across lines of a paragraph LimarePDF is sure of, the
/// paragraph, with them all selected in it, whichever way they were selected.
#[test]
fn edit_text_edits_the_line_of_the_words_selected() {
    let ctx = egui::Context::default();
    let para = "Editing a paragraph: The walrus ate fish by the sea and";
    for (case, anchor, end, name, chars) in [
        // "otter ate".
        ("one line", (0, 17), (0, 18), None, (4, 13)),
        // "shore 0 The otter", in the paragraph's text.
        ("across lines", (0, 14), (0, 17), Some(para), (60, 77)),
        // From "otter" back to "shore".
        ("backwards", (0, 17), (0, 14), Some(para), (60, 77)),
    ] {
        let mut app = two_pages_tab(&ctx);
        app.tabs[0].ed.selection = Selection::Words { anchor, end };
        settled_at(&mut app, &ctx, 1400.0);
        app.act(&ctx, Act::EditObjectText);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        let text = &paragraph(72.0, 100.0, 3, 1, true)[1].0;
        let name = name.map_or(format!("Editing text: {text}"), str::to_string);
        let (_, focused) = node(&tree, &name).unwrap_or_else(|| panic!("{case}: not editing"));
        assert!(focused, "{case}: the line hasn't the keyboard");
        let id = app.tabs[0].ed.typing_id().expect("typing");
        let held = page_text::selection(&ctx, id).map(|(a, b)| (a.min(b), a.max(b)));
        assert_eq!(held, Some(chars), "{case}");
    }
}

/// Shift with an arrow, Home or End moves the moving end of words selected with the read
/// tool, as a word processor extends a selection: a word left or right in reading
/// order, across pages; to the word nearest across on the line below or above; to its
/// line's start or end. Shift+Home and Shift+End no longer go to the first or last page.
#[test]
fn shift_keys_extend_words_selected_with_the_read_tool() {
    let ctx = egui::Context::default();
    let mut app = two_pages_tab(&ctx);
    // "otter".
    app.tabs[0].ed.selection = Selection::word((0, 17));
    settled_at(&mut app, &ctx, 1400.0);
    let shift = egui::Modifiers::SHIFT;
    for (key, end) in [
        (Key::ArrowRight, (0, 18)),
        (Key::ArrowLeft, (0, 17)),
        (Key::ArrowLeft, (0, 16)),
        (Key::ArrowDown, (0, 32)),
        (Key::ArrowUp, (0, 16)),
        (Key::ArrowUp, (0, 0)),
        (Key::End, (0, 15)),
        (Key::Home, (0, 0)),
        (Key::End, (0, 15)),
        (Key::ArrowDown, (0, 31)),
        (Key::ArrowDown, (0, 47)),
        (Key::ArrowRight, (1, 0)),
        (Key::ArrowLeft, (0, 47)),
        (Key::ArrowDown, (1, 15)),
        (Key::ArrowUp, (0, 47)),
    ] {
        let page = app.tabs[0].current;
        window(&mut app, &ctx, 1400.0, vec![key_with(key, shift)]);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        let want = Selection::Words {
            anchor: (0, 17),
            end,
        };
        assert_eq!(app.tabs[0].ed.selection, want, "Shift+{key:?}");
        if matches!(key, Key::Home | Key::End) {
            let now = app.tabs[0].current;
            assert_eq!(now, page, "Shift+{key:?} went to another page");
        }
        // The view follows the end, as a word processor's follows its caret: the page is
        // shown, not only its thumbnail.
        let name = format!("Page {}", end.0 + 1);
        let shown = node(&tree, &name).filter(|(r, _)| r.width() > 400.0);
        let (shown, _) = shown.unwrap_or_else(|| panic!("Shift+{key:?}: {name} not shown"));
        let k = shown.width() / 612.0;
        let b = app.tabs[0].pdf.page_words(end.0).unwrap()[end.1].bbox;
        let (top, bottom) = (shown.min.y + b[1] * k, shown.min.y + b[3] * k);
        let view = 150.0..TEST_HEIGHT - 40.0;
        let seen = view.contains(&top) && view.contains(&bottom);
        assert!(seen, "Shift+{key:?}: the end is out of view at {top}");
    }
}
