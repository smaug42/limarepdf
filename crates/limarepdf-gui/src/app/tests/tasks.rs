//! Tasks under way, run on their own thread (Recognise text, Detect fields, Remove blank
//! pages): what their result does to the view (#443), and what waits for them (#444), with
//! app.rs's helpers.

use super::ocr_area::test_ctx;
use super::*;

/// Every task ended, its result come in.
fn tasks_done(app: &mut App, ctx: &egui::Context) {
    wait_for(app, ctx, |a| a.jobs.is_empty());
}

/// #443: a task's result keeps the view where it is, its page followed where it went:
/// Remove blank pages, with the view low on the page after a blank one, leaves it low on
/// that page. Before, the view went to the top of the page then at its number.
#[test]
fn a_tasks_result_keeps_the_view_where_it_is() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["A walrus", "", "An otter", "A seal"]);
    app.tabs[0].set_zoom(2.0);
    app.tabs[0].go_to_at(2, 300.0);
    ty.pause(&mut app);
    let place = app.tabs[0].place();
    assert!(place.0 == 2 && place.1 > 100.0, "{place:?}");
    app.act(&ctx, Act::RemoveBlank);
    tasks_done(&mut app, &ctx);
    ty.pause(&mut app);
    assert_eq!(app.tabs[0].page_count(), 3, "the blank page stayed");
    let now = app.tabs[0].place();
    let near = now.0 == 1 && (now.1 - place.1).abs() < 1.0;
    assert!(near, "the view went from {place:?} to {now:?}");
}

/// The text boxes the window shows but the status bar's page box (#453), and whether each
/// can be typed in.
fn text_boxes(tree: &egui::accesskit::TreeUpdate) -> Vec<bool> {
    (tree.nodes.iter())
        .filter(|(_, n)| n.role() == egui::accesskit::Role::TextInput)
        .filter(|(_, n)| n.label() != Some("Page"))
        .map(|(_, n)| !n.is_disabled())
        .collect()
}

/// Whether the status bar's page box can be typed in.
fn page_box_free(tree: &egui::accesskit::TreeUpdate) -> bool {
    (tree.nodes.iter())
        .filter(|(_, n)| n.role() == egui::accesskit::Role::TextInput)
        .any(|(_, n)| n.label() == Some("Page") && !n.is_disabled())
}

/// The window says `text`.
fn says(tree: &egui::accesskit::TreeUpdate, text: &str) -> bool {
    (tree.nodes.iter()).any(|(_, n)| n.value().is_some_and(|v| v == text))
}

/// #444: a task changing a document holds that document alone. In its tab Rotate, Delete
/// pages, Insert blank page and Undo are greyed, saying why, and the inspector is, saying
/// so, though the page box (#453) isn't; in another tab Bold, Rotate and Undo work
/// meanwhile. Nothing having changed, the task's result is kept at its end. Before, those
/// commands could change the document held, throwing the result away, while Bold was greyed
/// in every tab.
#[test]
fn a_task_holds_its_own_document_alone() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["A walrus", "", "An otter"]);
    text_tab(&mut app, &ctx, &["A seal", "A puffin"]);
    // Something to undo in each.
    for i in [0, 1] {
        app.active = i;
        app.act(&ctx, Act::RotR);
    }
    app.active = 0;
    app.act(&ctx, Act::Props);
    let typed = text_boxes(&ty.pause(&mut app)).contains(&true);
    assert!(typed, "no properties to type in");
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    app.act(&ctx, Act::RemoveBlank);
    assert!(app.busy, "no task under way");
    let tree = ty.pause(&mut app);
    let waits = "Waits until the task under way finishes.";
    let c = app.state(&ctx);
    for a in [Act::RotR, Act::Delete, Act::Blank, Act::Undo] {
        let a = actions::get(a);
        assert!(!(a.enabled)(&c), "{:?} can change the document held", a.act);
        assert_eq!(actions::why_not(&c, a), waits, "{:?}", a.act);
    }
    let held = "Changes wait until the task under way finishes.";
    assert!(says(&tree, held), "the inspector doesn't say it waits");
    let boxes = text_boxes(&tree);
    assert!(!boxes.is_empty() && !boxes.contains(&true), "{boxes:?}");
    // Going to a page changes nothing.
    assert!(page_box_free(&tree), "the page box is greyed");
    // The other tab's, its words read as it is drawn.
    app.active = 1;
    ty.pause(&mut app);
    let words = app.tabs[1].pdf.page_words(0).unwrap();
    let at = |s: &str| words.iter().position(|w| w.text == s).expect(s);
    app.tabs[1].ed.selection = Selection::Words {
        anchor: (0, at("A")),
        end: (0, at("seal")),
    };
    let c = app.state(&ctx);
    for a in [Act::Bold, Act::RotR, Act::Undo] {
        let free = (actions::get(a).enabled)(&c);
        assert!(free, "{a:?} is greyed in another tab");
    }
    let revision = app.tabs[1].revision;
    app.tabs[1].ed.selection = Selection::None;
    app.act(&ctx, Act::RotR);
    assert_ne!(app.tabs[1].revision, revision, "not rotated");
    // Another task still waits for this one.
    let ocr = actions::get(Act::Ocr);
    assert_eq!(actions::why_not(&app.state(&ctx), ocr), waits);
    app.active = 0;
    go.send(()).unwrap();
    tasks_done(&mut app, &ctx);
    if let Dialog::Message(_, said) = &app.dialog {
        assert!(!said.contains("discarded"), "{said}");
    }
    assert_eq!(app.tabs[0].page_count(), 2, "the blank page stayed");
    app.dialog = Dialog::None;
    let tree = ty.pause(&mut app);
    assert!(!says(&tree, held), "the inspector still waits");
    let typed = text_boxes(&tree).contains(&true);
    assert!(typed, "the properties still wait");
}
