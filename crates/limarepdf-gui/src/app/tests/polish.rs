//! The UI round's PR 5, polish (#450, #456, #457, #458, #459, #464, #465, #466, #467): what
//! messages say, the font size box, a picture placed by a drag, a task's sign in the status
//! bar, Enter in messages and questions, where file choosers start, a comment let go once
//! gone, commands greyed as they work, and Settings' page layout; with app.rs's helpers.

use super::ocr_area::test_ctx;
use super::*;
use crate::banners::Kind as BannerKind;

/// #466: Check spelling as you type, the spelling language and Add a dictionary… are the
/// app's own settings, used with no document open, as the Settings window offers them.
/// Before, the first and last were greyed, "Open a document first.", and none did anything.
#[test]
fn the_spelling_settings_work_with_no_document() {
    let ctx = egui::Context::default();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let none = Ctx::default();
    for a in [Act::SpellAsYouType, Act::AddDictionary] {
        assert!((actions::get(a).enabled)(&none), "{a:?} greyed");
    }
    let on = app.settings.spelling;
    app.act(&ctx, Act::SpellAsYouType);
    assert_eq!(app.settings.spelling, !on, "it didn't switch");
    PICK_FILES.with(|f| f.set(Some(Vec::new())));
    app.act(&ctx, Act::AddDictionary);
    let asked = PICK_FILES.with(std::cell::Cell::take).is_none();
    assert!(asked, "Add a dictionary… didn't ask for its files");
    let (langs, _) = crate::spell::languages(&ctx);
    let us = (langs.iter().position(|l| l.tag == "en-US")).expect("no US English");
    app.act(&ctx, Act::SpellingLanguage(us));
    assert_eq!(app.settings.spelling_language.as_deref(), Some("en-US"));
}

/// #466: a notice's buttons are greyed as their commands are, saying why: while a task
/// runs, the scan notice's Make text editable and Recognise text wait. Before, Make text
/// editable could be clicked then, and did nothing.
#[test]
fn a_notices_buttons_are_greyed_as_their_commands() {
    let ctx = test_ctx();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let mut page = Pdf::new();
    page.insert_blank(0, 612.0, 792.0).unwrap();
    let font = FontChoice::default();
    (page.add_text(0, (72.0, 700.0), "A walrus", font, 20.0, [0.0; 3])).unwrap();
    let scan = super::ocr_editable::scanned(&page, 2);
    assert!(app.add_tab(&ctx, scan, None, None, false));
    let notice = |app: &App| (app.tabs[0].banners.iter()).any(|b| b.kind == BannerKind::Scanned);
    assert!(notice(&app), "no scan notice");
    let greyed = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let mut buttons = (tree.nodes.iter())
            .filter(|(_, n)| n.label() == Some(name) && n.role() == egui::accesskit::Role::Button);
        let (_, b) = buttons.next().unwrap_or_else(|| panic!("no {name}"));
        b.is_disabled()
    };
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(
        !greyed(&tree, "Make text editable"),
        "greyed with nothing under way"
    );
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    app.act(&ctx, Act::RemoveBlank);
    assert!(app.busy, "nothing started");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Make text editable", "Recognise text"] {
        assert!(
            greyed(&tree, name),
            "{name} can be clicked while a task runs"
        );
    }
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(
        !greyed(&tree, "Make text editable"),
        "greyed once the task ended"
    );
}

/// #465: Undo after adding a comment lets it go: the inspector shows the document again,
/// with the Comments view open or not. Before, with the view closed, it stayed headed
/// "Comment", saying "Nothing selected.", until something else was clicked.
#[test]
fn undoing_a_new_comment_lets_it_go() {
    for listed in [false, true] {
        let ctx = test_ctx();
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        text_tab(&mut app, &ctx, &["A walrus"]);
        if listed {
            app.act(&ctx, Act::Comments);
        }
        settle(&mut app, &ctx);
        app.act(&ctx, Act::Tool(Tool::Rect));
        click_page(&mut app, &ctx, (200.0, 300.0), false);
        let t = &app.tabs[0];
        assert!(
            t.ed.selection.annot().is_some(),
            "the new one isn't selected"
        );
        assert_ne!(inspector::title(t), "Document");
        app.act(&ctx, Act::Undo);
        settle(&mut app, &ctx);
        let t = &app.tabs[0];
        assert!(t.pdf.annotations().is_empty(), "Undo left the comment");
        let view = if listed { "open" } else { "closed" };
        assert_eq!(t.ed.selection.annot(), None, "the Comments view {view}");
        assert_eq!(inspector::title(t), "Document", "the Comments view {view}");
    }
}

/// #467: Mark all for redaction counts one area and one page as one, not "1 areas on 1
/// pages".
#[test]
fn marking_for_redaction_says_one_area_and_one_page() {
    let ctx = egui::Context::default();
    let said = |lines: &[&str]| {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        text_tab(&mut app, &ctx, lines);
        let t = &mut app.tabs[0];
        t.query = "walrus".into();
        t.run_search();
        t.mark_results_for_redaction(&ctx, "Tester");
        t.notice.clone().expect("nothing said")
    };
    let end = "for redaction; apply the marks to remove them";
    assert_eq!(said(&["walrus"]), format!("Marked 1 area on 1 page {end}"));
    assert_eq!(
        said(&["walrus walrus"]),
        format!("Marked 2 areas on 1 page {end}")
    );
    assert_eq!(
        said(&["walrus", "", "walrus"]),
        format!("Marked 2 areas on 2 pages {end}")
    );
}

/// #467: a file that can't be read is named once, saying why in plain words, opened or
/// appended; not "PATH: reading PATH: No such file or directory (os error 2)".
#[test]
fn a_file_that_cant_be_read_is_named_once_in_plain_words() {
    let ctx = egui::Context::default();
    let mut app = app_with(&ctx, 1);
    let dir = test_dir("named-once");
    let missing = dir.join("gone.pdf");
    let gone = format!(
        "{}: the file isn't there any more; it may have been moved, renamed or deleted.",
        missing.display()
    );
    app.spawn_open(&ctx, missing.clone(), None, None);
    wait_for(&mut app, &ctx, |a| a.opening.is_empty());
    assert_eq!(message(&app), (CANNOT_OPEN, gone.as_str()));
    app.dialog = Dialog::None;
    app.merge_files(&ctx, std::slice::from_ref(&missing));
    wait_for(&mut app, &ctx, |a| !a.busy);
    let appended = format!("{gone}\n\nNothing was added.");
    assert_eq!(message(&app), ("Append failed", appended.as_str()));
    app.dialog = Dialog::None;
    // A folder in place of a file.
    app.spawn_open(&ctx, dir.clone(), None, None);
    wait_for(&mut app, &ctx, |a| a.opening.is_empty());
    let folder = format!("{}: it's a folder, not a file.", dir.display());
    assert_eq!(message(&app), (CANNOT_OPEN, folder.as_str()));
    std::fs::remove_dir_all(&dir).unwrap();
}
