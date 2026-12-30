//! Settings (ENH-49): ☰ > Settings… (Ctrl+,) gathers what is set for every document in one
//! window; each change takes effect at once and is kept, with no document open too.

use super::*;
use crate::settings::PageLook;

/// An app with no document, its settings kept in a file of its own.
fn settings_app(name: &str) -> (App, PathBuf) {
    let dir = test_dir(name);
    let file = dir.join("settings.txt");
    let app = App::with(
        Settings::from_file(Some(file.clone())),
        Recent::from_file(None),
    );
    (app, file)
}

/// The window's choices.
fn prefs(app: &mut App) -> &mut dlg::Prefs {
    match &mut app.dialog {
        Dialog::Settings(p) => p,
        _ => panic!("Settings isn't open"),
    }
}

fn frame(app: &mut App, ctx: &egui::Context) -> egui::accesskit::TreeUpdate {
    dialog_frame(app, ctx, egui::vec2(1000.0, 800.0), 1.0, vec![])
}

#[test]
fn settings_is_in_the_file_menu_the_command_search_and_ctrl_comma() {
    let a = actions::get(Act::Settings);
    assert_eq!(menu::path(Act::Settings).unwrap(), ["Settings…"]);
    assert!(a.palette);
    let comma = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Comma);
    assert_eq!(a.keys, [comma]);
    assert!((a.enabled)(&Ctx::default()), "greyed with no document");
    let ctx = egui::Context::default();
    let (mut app, _) = settings_app("settings-open");
    app.act(&ctx, Act::Settings);
    assert!(matches!(app.dialog, Dialog::Settings(_)));
}

/// The snapping, rulers, grid and units commands are settings for every document: with
/// none open (☰ and the command search offer them) they change too.
#[test]
fn view_settings_change_with_no_document_open() {
    use crate::units::Unit;
    let ctx = egui::Context::default();
    let (mut app, _) = settings_app("settings-no-document");
    let of = |s: &Settings| [s.snap, s.rulers, s.grid, s.snap_grid, s.guides];
    let was = of(&app.settings);
    for a in [
        Act::ToggleSnap,
        Act::ToggleRulers,
        Act::ToggleGrid,
        Act::ToggleSnapGrid,
        Act::ToggleGuides,
    ] {
        app.act(&ctx, a);
    }
    assert_eq!(of(&app.settings), was.map(|on| !on));
    app.act(&ctx, Act::Units(Unit::In));
    assert_eq!(app.settings.units, Some(Unit::In));
    assert_eq!(crate::units::get(&ctx), Unit::In);
}

#[test]
fn each_change_takes_effect_at_once_and_is_kept() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let (mut app, file) = settings_app("settings-change");
    app.act(&ctx, Act::Settings);
    let tree = frame(&mut app, &ctx);
    for name in [
        "Your name for comments",
        "Choose the documents folder",
        "Keep recovery copies of unsaved changes",
        "Theme",
        "Accent colour",
        "Page colours",
        "Compact commands",
        "Page layout",
        "Snap to objects",
        "Rulers",
        "Units",
        "Grid",
        "Grid spacing",
        "Divisions",
        "Snap to grid",
        "Guides",
        "Check spelling as you type",
        "Spelling language",
        "Add a dictionary…",
        "Close",
    ] {
        assert!(node(&tree, name).is_some(), "{name}");
    }
    let p = prefs(&mut app);
    assert!(!p.compact && p.planned && p.snap && p.spelling && p.recovery);
    p.name = "Jane Doe".into();
    p.compact = true;
    p.planned = false;
    p.snap = false;
    p.spelling = false;
    p.fields = false;
    p.page_labels = false;
    p.stamp_name_date = false;
    p.layout = Layout::Facing;
    p.page_look = PageLook::Fixed(limarepdf_core::page_colours::PageColours::Sepia);
    p.theme = egui::ThemePreference::Dark;
    // Rulers and grid (#242): the grid's spacing is set in points, shown in the units.
    p.rulers = true;
    p.units = crate::units::Unit::Mm;
    p.grid = true;
    p.grid_lines = crate::rulers::Grid {
        spacing: 36.0,
        divisions: 3,
    };
    p.snap_grid = true;
    assert!(p.guides);
    p.guides = false;
    frame(&mut app, &ctx);
    // At once, with the window still open.
    assert!(matches!(app.dialog, Dialog::Settings(_)));
    let s = &app.settings;
    assert!(s.rulers && s.grid && s.snap_grid && !s.guides);
    assert_eq!(s.units, Some(crate::units::Unit::Mm));
    assert_eq!((s.grid_spacing, s.grid_divisions), (Some(36.0), Some(3)));
    assert_eq!(crate::units::get(&ctx), crate::units::Unit::Mm);
    assert_eq!(s.author(), "Jane Doe");
    assert!(s.compact_commands && !s.show_planned && !s.snap && !s.spelling);
    assert!(!s.fields_shown && !s.page_labels && !s.stamp_name_date);
    assert_eq!(s.layout, Layout::Facing);
    assert_eq!(
        ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Dark
    );
    // And kept.
    let kept = Settings::from_file(Some(file));
    assert_eq!(kept.author(), "Jane Doe");
    assert!(kept.compact_commands && !kept.show_planned && !kept.snap && !kept.spelling);
    assert_eq!(kept.layout, Layout::Facing);
    assert_eq!(kept.theme, egui::ThemePreference::Dark);
    let sepia = PageLook::Fixed(limarepdf_core::page_colours::PageColours::Sepia);
    assert_eq!(kept.page_look, sepia);
    assert!(kept.rulers && kept.grid && kept.snap_grid && !kept.guides);
    assert_eq!(kept.units, Some(crate::units::Unit::Mm));
    let lines = (kept.grid_spacing, kept.grid_divisions);
    assert_eq!(lines, (Some(36.0), Some(3)));
    // The spacing's box shows 36 points in millimetres.
    let tree = frame(&mut app, &ctx);
    let spacing = (tree.nodes.iter())
        .find(|(_, n)| n.label() == Some("Grid spacing") && n.value().is_some())
        .and_then(|(_, n)| n.value());
    assert_eq!(spacing, Some("12.7 mm"));
    click(&mut app, &ctx, "Close");
    assert!(matches!(app.dialog, Dialog::None));
    // Opened again, it shows them.
    app.act(&ctx, Act::Settings);
    let p = prefs(&mut app);
    assert_eq!(p.name, "Jane Doe");
    assert!(p.compact && !p.planned);
}

/// #249: Signing's Timestamp server is kept without spaces around it, an address that can't
/// be used is said under it, and the signing window offers a timestamp from a server that
/// can, its tick box kept as it is left.
#[test]
fn the_timestamp_server_is_kept_and_offered_when_signing() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let (mut app, file) = settings_app("settings-timestamp");
    app.act(&ctx, Act::Settings);
    let tree = frame(&mut app, &ctx);
    assert!(node(&tree, "Timestamp server").is_some());
    let says = |tree: &egui::accesskit::TreeUpdate, part: &str| {
        (tree.nodes.iter()).any(|(_, n)| n.value().is_some_and(|v| v.contains(part)))
    };
    assert!(says(&tree, "http://timestamp.digicert.com"), "the note");
    prefs(&mut app).timestamp_server = " https://tsa.example/tsr ".into();
    frame(&mut app, &ctx);
    let tree = frame(&mut app, &ctx);
    assert!(says(&tree, "plain HTTP only"), "the problem said");
    assert_eq!(app.settings.timestamp_server, "https://tsa.example/tsr");

    // One that can't be used offers no timestamp; one that can does, ticked.
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let place = || SignPlace::NewBox {
        page: 0,
        rect: [72.0, 72.0, 272.0, 132.0],
    };
    app.sign_window_at(place(), false);
    assert_eq!(app.sign_window.take().unwrap().timestamp_ticked(), None);
    prefs(&mut app).timestamp_server = "http://127.0.0.1:9/tsr".into();
    frame(&mut app, &ctx);
    click(&mut app, &ctx, "Close");
    assert_eq!(
        Settings::from_file(Some(file.clone())).timestamp_server,
        "http://127.0.0.1:9/tsr"
    );
    app.sign_window_at(place(), false);
    let w = app.sign_window.as_mut().unwrap();
    assert_eq!(w.timestamp_ticked(), Some(true));
    w.use_timestamp = false;
    let mut drawn = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.digital_windows(ui.ctx())
    });
    // Nothing draws the frame: its font atlas upload is dropped on purpose.
    drawn.textures_delta.clear();
    assert!(app.sign_window.is_some());
    assert!(!app.settings.timestamp_signatures);
    assert!(!Settings::from_file(Some(file)).timestamp_signatures);
}

/// #450: Settings' Page layout is the one new documents open in. A document in front with
/// its own opening view (Single page), or one set to another in View, doesn't make it so
/// when something else changes in the window; changing it there changes the default and
/// the document in front, as View's command does.
#[test]
fn the_default_layout_changes_only_when_changed_in_settings() {
    use limarepdf_core::{OpenLayout, ViewPrefs};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let (mut app, file) = settings_app("settings-layout");
    assert_eq!(app.settings.layout, Layout::Continuous);
    // A document whose opening view asks for Single page.
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let single = ViewPrefs {
        layout: Some(OpenLayout::Single),
        ..Default::default()
    };
    pdf.set_view_prefs(&single).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    assert_eq!(app.tabs[0].layout, Layout::Single);
    app.act(&ctx, Act::Settings);
    prefs(&mut app).theme = egui::ThemePreference::Dark;
    frame(&mut app, &ctx);
    assert_eq!(
        app.settings.layout,
        Layout::Continuous,
        "the document's own layout became the default"
    );
    assert_eq!(
        Settings::from_file(Some(file.clone())).layout,
        Layout::Continuous
    );
    assert_eq!(app.tabs[0].layout, Layout::Single);
    assert_eq!(
        prefs(&mut app).layout,
        Layout::Continuous,
        "not the default shown"
    );
    // Changed there: the default and the document in front, kept.
    prefs(&mut app).layout = Layout::Facing;
    frame(&mut app, &ctx);
    assert_eq!(app.settings.layout, Layout::Facing);
    assert_eq!(app.tabs[0].layout, Layout::Facing);
    assert_eq!(
        Settings::from_file(Some(file.clone())).layout,
        Layout::Facing
    );
    click(&mut app, &ctx, "Close");

    // Tab A set to Facing in View (the default too), tab B in Continuous in front.
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.active = 1;
    app.tabs[1].layout = Layout::Continuous;
    app.act(&ctx, Act::Settings);
    assert_eq!(prefs(&mut app).layout, Layout::Facing);
    prefs(&mut app).name = "Jane Doe".into();
    frame(&mut app, &ctx);
    assert_eq!(
        app.settings.layout,
        Layout::Facing,
        "the front tab's became the default"
    );
    assert_eq!(app.tabs[1].layout, Layout::Continuous);
    assert_eq!(app.tabs[0].layout, Layout::Facing);
}

/// Open and Save As start in the documents folder set in Settings, as Word's default file
/// location; Save As starts beside the document's own file when it has one.
#[test]
fn open_and_save_as_start_in_the_documents_folder() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let (mut app, _) = settings_app("settings-folder");
    let docs = test_dir("settings-folder-docs");
    assert_eq!(App::start_folder(None, None), None);
    app.act(&ctx, Act::Settings);
    tests::FOLDER.with(|f| f.set(Some(docs.clone())));
    click(&mut app, &ctx, "Choose the documents folder");
    frame(&mut app, &ctx);
    assert_eq!(app.settings.folder.as_ref(), Some(&docs));
    let folder = app.settings.folder.as_deref();
    assert_eq!(App::start_folder(None, folder), Some(docs.clone()));
    // A new document's Save As starts there; one with a file, beside it.
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    let folder = app.settings.folder.as_deref();
    assert_eq!(
        App::start_folder(Some(&app.tabs[0]), folder),
        Some(docs.clone())
    );
    let elsewhere = test_dir("settings-folder-elsewhere");
    app.tabs[0].path = Some(elsewhere.join("a.pdf"));
    let folder = app.settings.folder.as_deref();
    assert_eq!(
        App::start_folder(Some(&app.tabs[0]), folder),
        Some(elsewhere)
    );
    // A folder that has gone isn't offered.
    let gone = docs.join("gone");
    assert_eq!(App::start_folder(None, Some(&gone)), None);
    // Clear goes back to the folder last used.
    app.dialog = Dialog::None;
    app.act(&ctx, Act::Settings);
    click(&mut app, &ctx, "Clear the documents folder");
    frame(&mut app, &ctx);
    assert_eq!(app.settings.folder, None);
}

#[test]
fn help_opens_the_guide_and_the_issues_page() {
    for (act, label) in [
        (Act::UserGuide, "User guide"),
        (Act::ReportProblem, "Report a problem"),
    ] {
        assert_eq!(menu::path(act).unwrap(), ["Help", label]);
        assert!((actions::get(act).enabled)(&Ctx::default()));
    }
    let ctx = egui::Context::default();
    let (mut app, _) = settings_app("settings-help");
    let opened = |app: &mut App, act| {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.act(ui.ctx(), act));
        out.textures_delta.clear();
        let url = out.platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        });
        url.expect("nothing opened")
    };
    assert!(opened(&mut app, Act::UserGuide).ends_with("/docs/README.md"));
    assert!(opened(&mut app, Act::ReportProblem).ends_with("/issues"));
}
