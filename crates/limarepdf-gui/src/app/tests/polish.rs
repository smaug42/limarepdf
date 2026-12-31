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
/// runs, the scan notice's Make text editable and Recognise text wait, and so does the
/// changed-on-disk notice's Reload. Before, Make text editable could be clicked then, and
/// did nothing, and Reload read the file again under the task, whose result then said the
/// document "was closed" (#436).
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
    let dir = test_dir("notice-buttons");
    let file = dir.join("scan.pdf");
    app.tabs[0].pdf.save(&file).unwrap();
    app.tabs[0].path = Some(file);
    app.tabs[0].show_banner(crate::banners::changed_on_disk());
    let notice = |app: &App| (app.tabs[0].banners.iter()).any(|b| b.kind == BannerKind::Scanned);
    assert!(notice(&app), "no scan notice");
    let greyed = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let mut buttons = (tree.nodes.iter())
            .filter(|(_, n)| n.label() == Some(name) && n.role() == egui::accesskit::Role::Button);
        let (_, b) = buttons.next().unwrap_or_else(|| panic!("no {name}"));
        b.is_disabled()
    };
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Make text editable", "Reload"] {
        assert!(!greyed(&tree, name), "{name} greyed with nothing under way");
    }
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    app.act(&ctx, Act::RemoveBlank);
    assert!(app.busy, "nothing started");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Make text editable", "Recognise text", "Reload"] {
        assert!(
            greyed(&tree, name),
            "{name} can be clicked while a task runs"
        );
    }
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    app.dialog = Dialog::None;
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Make text editable", "Reload"] {
        assert!(!greyed(&tree, name), "{name} greyed once the task ended");
    }
    std::fs::remove_dir_all(&dir).unwrap();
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

/// #464: every chooser for a document's files starts beside its file, as Save As does:
/// its text, a selection, page images and split files written, PDFs and pictures added to
/// it, its signed copy and a watermark's picture. Open and Make a PDF from images start in
/// the documents folder. Before, Export as text, Save selection, Export pages as images,
/// Split, Append PDFs, Insert PDF pages, Insert images and Make a PDF from images started
/// where the system's chooser chose.
#[test]
fn choosers_for_a_documents_files_start_beside_it() {
    let ctx = test_ctx();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("choosers-beside");
    let docs = test_dir("choosers-documents");
    app.settings.folder = Some(docs.clone());
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let font = FontChoice::default();
    (pdf.add_text(0, (72.0, 700.0), "A walrus", font, 20.0, [0.0; 3])).unwrap();
    let file = dir.join("walrus.pdf");
    pdf.save(&file).unwrap();
    open_and_wait(&mut app, &ctx, &file, 1);
    settle(&mut app, &ctx);
    STARTED_IN.with(|s| s.take());
    let asked = |what: &str, folder: &Path| {
        let started = STARTED_IN.with(|s| s.take());
        assert_eq!(started, vec![Some(folder.to_path_buf())], "{what}");
    };
    app.export_text();
    asked("Export as text", &dir);
    let t = &mut app.tabs[0];
    t.ed.select_all_words(&t.pdf, 0);
    app.save_selection(dlg::Layout::TextFile);
    asked("Save selection", &dir);
    app.apply_panel(&ctx, Apply::Export);
    asked("Export pages as images", &dir);
    app.apply_panel(&ctx, Apply::Split);
    asked("Split into files", &dir);
    let added = [
        (Act::Merge, "Append PDFs"),
        (Act::InsertPdf, "Insert PDF pages"),
        (Act::InsertImages, "Insert images"),
        (Act::Tool(Tool::Image), "the picture tool"),
        (Act::SaveAs, "Save as"),
    ];
    for (a, what) in added {
        app.act(&ctx, a);
        asked(what, &dir);
    }
    let t = &app.tabs[0];
    let place = SignPlace::NewBox {
        page: 0,
        rect: [72.0, 72.0, 272.0, 132.0],
    };
    let mut w = SignWindow::new(t.id, t.revision, place, "a box".into(), false, false);
    let to = app.destination(w.tab, "signed", &mut w.error);
    assert!(to.is_none(), "signed");
    asked("the signed copy", &dir);
    // Chosen in the inspector, which has no App to ask.
    app.act(&ctx, Act::Watermark);
    app.tabs[0].forms.wm.picture = true;
    click_named(&mut app, &ctx, "Choose…");
    asked("a watermark's picture", &dir);
    let new = [
        (Act::Open, "Open"),
        (Act::NewFromImages, "Make a PDF from images"),
    ];
    for (a, what) in new {
        app.act(&ctx, a);
        asked(what, &docs);
    }
    for d in [dir, docs] {
        std::fs::remove_dir_all(d).unwrap();
    }
}

/// #464: every file chooser is made in one place, [`App::chooser_starting`], which says
/// where it starts, and shown through the stand-ins tests answer ([`App::save_as`],
/// [`App::pick_file`], [`App::pick_files`], [`App::pick_folder`]). One made anywhere else
/// would start where the system's chooser chose, and open on the desktop in a test.
#[test]
fn every_file_chooser_is_made_in_one_place() {
    let calls = [
        concat!("FileDialog", "::new()"),
        concat!(".save_", "file()"),
        concat!(".pick_", "file()"),
        concat!(".pick_", "files()"),
        concat!(".pick_", "folder()"),
    ];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    let mut dirs = vec![src.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let name = path.strip_prefix(&src).unwrap().display().to_string();
                for call in calls {
                    let n = text.matches(call).count();
                    if n > 0 {
                        found.push((name.clone(), call, n));
                    }
                }
            }
        }
    }
    found.sort();
    let mut once: Vec<_> = calls.map(|c| ("app.rs".to_string(), c, 1)).into();
    once.sort();
    assert_eq!(found, once);
}

/// #458: a task running shows a spinner and its name in the status bar until it ends,
/// beside what else is said there: a Save and a Copy meanwhile say theirs, and the task's
/// sign stays. Before, the task's "Remove blank pages…" was the status bar's message, and
/// the Save's replaced it.
#[test]
fn a_running_tasks_sign_stays_beside_other_messages() {
    let ctx = test_ctx();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("task-sign");
    text_tab(&mut app, &ctx, &["A walrus"]);
    let spinners = |tree: &egui::accesskit::TreeUpdate| {
        let (spinner, nodes) = (egui::accesskit::Role::ProgressIndicator, tree.nodes.iter());
        nodes.filter(|(_, n)| n.role() == spinner).count()
    };
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    app.act(&ctx, Act::RemoveBlank);
    assert!(app.busy, "nothing started");
    let sign = "Remove blank pages…";
    let tree = settle(&mut app, &ctx);
    assert!(status_says(&tree, sign), "the task isn't shown");
    let file = dir.join("walrus.pdf");
    SAVE_AS.with(|s| s.set(Some(file.clone())));
    app.act(&ctx, Act::Save);
    wait_for(&mut app, &ctx, |a| a.saves.is_empty());
    let tree = settle(&mut app, &ctx);
    let saved = format!("Saved {}", file.display());
    assert!(status_says(&tree, &saved), "the save's message");
    assert!(status_says(&tree, sign), "the save took the task's place");
    assert_eq!(spinners(&tree), 1, "the task's spinner after the save");
    let t = &mut app.tabs[0];
    t.ed.select_all_words(&t.pdf, 0);
    app.act(&ctx, Act::Copy);
    let tree = settle(&mut app, &ctx);
    let copied = "Copied the selected text.";
    assert!(status_says(&tree, copied), "the copy's message");
    assert!(status_says(&tree, sign), "the copy took the task's place");
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    app.dialog = Dialog::None;
    let tree = settle(&mut app, &ctx);
    assert!(!status_says(&tree, sign), "still shown once it ended");
    assert_eq!(spinners(&tree), 0, "a spinner once it ended");
    let left = status_says(&tree, copied);
    assert!(left, "the task's end took the copy's message");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// #457: a picture placed by dragging a box keeps its proportions, as large as fits in the
/// box, from the corner the drag started at, and Alt stretches it to fill the box; a
/// shape's Shift is no picture's. Before, it was stretched to the box: a 4:3 picture
/// dragged 300 by 100 points was placed 300 by 100.
#[test]
fn a_picture_placed_by_a_drag_keeps_its_proportions() {
    use limarepdf_core::render::{encode, Bitmap, ImageFormat};
    let ctx = test_ctx();
    let bitmap = Bitmap {
        width: 40,
        height: 30,
        rgba: [0, 120, 200, 255].repeat(40 * 30),
    };
    let png = encode(&bitmap, ImageFormat::Png, 72.0).unwrap();
    let kept = [100.0, 100.0, 100.0 + 100.0 * 4.0 / 3.0, 200.0];
    let held = [
        (egui::Modifiers::NONE, kept),
        (egui::Modifiers::SHIFT, kept),
        (egui::Modifiers::ALT, [100.0, 100.0, 400.0, 200.0]),
    ];
    for (keys, want) in held {
        let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
        pages_tab(&mut app, &ctx, 1);
        app.tabs[0].arm_image(png.clone());
        drag_page_held(&mut app, &ctx, (100.0, 100.0), (400.0, 200.0), keys);
        let objs = app.tabs[0].pdf.page_objects(0).unwrap();
        let image = limarepdf_core::ObjectKind::Image;
        let placed = (objs.iter().find(|o| o.kind == image)).expect("nothing placed");
        let near = (placed.bbox.iter().zip(want)).all(|(got, w)| (got - w).abs() < 0.5);
        assert!(near, "{keys:?}: {:?}, not {want:?}", placed.bbox);
    }
}

/// #459: Enter answers a message, and a question whose main button is safe, once it shows:
/// it closes an error message and saves in "Save changes?". In a question whose main
/// button loses work, "Quit now?", it cancels. The Enter that opened one answers nothing,
/// and a button Tab reached takes Enter itself. Before, Enter did nothing in any of them.
#[test]
fn enter_answers_messages_and_questions() {
    let ctx = test_ctx();
    let key = |k| vec![key_with(k, egui::Modifiers::NONE)];
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let full = || Dialog::Message("Export failed".into(), "The disk is full.".into());
    app.dialog = full();
    window(&mut app, &ctx, 1400.0, key(Key::Enter));
    let open = matches!(app.dialog, Dialog::Message(..));
    assert!(open, "the Enter that opened the message closed it");
    settle(&mut app, &ctx);
    window(&mut app, &ctx, 1400.0, key(Key::Enter));
    let closed = matches!(app.dialog, Dialog::None);
    assert!(closed, "Enter left the message open");
    // Copy, reached by Tab, is what Enter presses then.
    app.dialog = full();
    settle(&mut app, &ctx);
    for _ in 0..4 {
        let tree = window(&mut app, &ctx, 1400.0, key(Key::Tab));
        if focused_name(&ctx, &tree).as_deref() == Some("Copy") {
            break;
        }
    }
    window(&mut app, &ctx, 1400.0, key(Key::Enter));
    let open = matches!(app.dialog, Dialog::Message(..));
    assert!(open, "Enter on Copy pressed OK");
    window(&mut app, &ctx, 1400.0, key(Key::Escape));

    let dir = test_dir("enter-answers");
    app.act(&ctx, Act::NewBlank);
    assert!(app.tabs[0].edit(&ctx, |p| p.insert_blank(1, 612.0, 792.0)));
    app.close_asking(0);
    let asked = matches!(app.dialog, Dialog::ConfirmClose(..));
    assert!(asked, "it didn't ask about saving");
    settle(&mut app, &ctx);
    SAVE_AS.with(|s| s.set(Some(dir.join("new"))));
    window(&mut app, &ctx, 1400.0, key(Key::Enter));
    saves_done(&mut app, &ctx);
    assert!(dir.join("new.pdf").exists(), "Enter didn't save");
    assert!(app.tabs.is_empty(), "not closed");

    pages_tab(&mut app, &ctx, 2);
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    app.act(&ctx, Act::RemoveBlank);
    app.act(&ctx, Act::Quit);
    let asked = matches!(app.dialog, Dialog::ConfirmStopTasks(..));
    assert!(asked, "it didn't ask about the task");
    settle(&mut app, &ctx);
    window(&mut app, &ctx, 1400.0, key(Key::Enter));
    assert!(matches!(app.dialog, Dialog::None), "Enter didn't cancel");
    assert!(!app.quit_ok && !app.jobs.is_empty(), "Enter quit");
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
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
