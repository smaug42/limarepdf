//! The UI round's PR 5, polish (#450, #456, #457, #458, #459, #464, #465, #466, #467): what
//! messages say, the font size box, a picture placed by a drag, a task's sign in the status
//! bar, Enter in messages and questions, where file choosers start, a comment let go once
//! gone, commands greyed as they work, and Settings' page layout; with app.rs's helpers.

use super::*;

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
