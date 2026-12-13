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
