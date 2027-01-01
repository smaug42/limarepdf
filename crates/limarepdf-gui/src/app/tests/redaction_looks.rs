//! Milestone 4's PR 12 in the app (#253, #254): the look new redaction marks are given, a
//! mark's look changed from the inspector and shown while the pointer is over the mark;
//! patterns found in Search results, each match ticked, the ticked ones marked; and each
//! tab's results keeping their own place (#436); with app.rs's helpers.

use super::*;
use egui::accesskit::{Role, TreeUpdate};
use limarepdf_core::{Annot, AnnotKind, Family, FontChoice, PatternKind, RedactLook};
use std::collections::BTreeSet;

fn test_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    ctx
}

/// Over "Walrus one" in [`objects_tab`] (18 points high, its baseline at 92, from x 72).
const ONE: [f32; 4] = [70.0, 76.0, 166.0, 96.0];

/// Blue, with "(b)(6)" in Courier at 9 points on the right.
fn code_look() -> RedactLook {
    RedactLook {
        fill: Some([0.0, 0.0, 1.0]),
        text: "(b)(6)".into(),
        font: FontChoice {
            family: Family::Courier,
            bold: false,
            italic: false,
        },
        size: 9.0,
        fit: false,
        align: limarepdf_core::Align::Right,
        ..RedactLook::default()
    }
}

/// The active tab's redaction marks, as read from the document now.
fn marks(app: &App) -> Vec<Annot> {
    let annots = app.tabs[app.active].pdf.annotations();
    (annots.into_iter())
        .filter(|a| a.kind == AnnotKind::Redact)
        .collect()
}

/// A mark over [`ONE`] made with the Redact tool's action, the window settled first so that
/// the look chosen is lent to the tab.
fn mark_one(app: &mut App, ctx: &egui::Context) -> (u32, u16) {
    settle(app, ctx);
    let t = &mut app.tabs[app.active];
    t.ed.actions.push(EdAction::AddRedactMark(0, ONE));
    t.apply_actions(ctx);
    let m = marks(app);
    assert_eq!(m.len(), 1);
    m[0].id
}

/// The texts a frame with `events` draws, each where it starts.
fn drawn_texts(
    app: &mut App,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
) -> Vec<(egui::Pos2, String)> {
    fn texts(s: &egui::Shape, out: &mut Vec<(egui::Pos2, String)>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            egui::Shape::Text(t) => out.push((t.pos, t.galley.text().to_string())),
            _ => {}
        }
    }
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
    let mut found = Vec::new();
    for c in &out.shapes {
        texts(&c.shape, &mut found);
    }
    found
}

#[test]
fn new_marks_are_given_the_look_chosen() {
    let ctx = test_ctx();
    let mut app = objects_tab(&ctx);
    app.settings.redact_look = code_look();
    mark_one(&mut app, &ctx);
    assert_eq!(marks(&app)[0].redaction, Some(code_look()));
    // Applied, the area is filled and written as the look says.
    let t = &mut app.tabs[0];
    assert!(t.edit(&ctx, |p| p.apply_redactions().map(drop)));
    let text = app.tabs[0].pdf.page_text(0);
    let written = text.contains("(b)(6)") && !text.contains("Walrus one");
    assert!(written, "{text}");
}

#[test]
fn a_marks_look_changes_in_one_step_and_one_look_is_given_to_several() {
    let ctx = test_ctx();
    let mut app = objects_tab(&ctx);
    let id = mark_one(&mut app, &ctx);
    let a = marks(&app).remove(0);
    assert_eq!(a.redaction, Some(RedactLook::default()));
    let edit = crate::editor::AnnotEdit {
        color: a.color,
        opacity: a.opacity,
        contents: a.contents.clone(),
        text: a.text_style,
        shape: None,
        icon: None,
        arrow: None,
        redaction: Some(code_look()),
    };
    let t = &mut app.tabs[0];
    let before = t.history().1;
    t.ed.actions.push(EdAction::SetAnnot(0, id, edit));
    t.apply_actions(&ctx);
    assert_eq!(marks(&app)[0].redaction, Some(code_look()));
    assert_eq!(app.tabs[0].history().1, before + 1);
    app.tabs[0].undo(&ctx);
    assert_eq!(marks(&app)[0].redaction, Some(RedactLook::default()));
    // Two marks, one look.
    let t = &mut app.tabs[0];
    let other = [70.0, 106.0, 166.0, 126.0];
    assert!(t.edit(&ctx, |p| p.add_redaction_mark(0, &[other], "").map(drop)));
    let ids: Vec<(u32, u16)> = marks(&app).iter().map(|m| m.id).collect();
    let t = &mut app.tabs[0];
    let one_look = EdAction::SetRedactLooks(0, ids, code_look());
    t.ed.actions.push(one_look);
    t.apply_actions(&ctx);
    assert!(marks(&app).iter().all(|m| m.redaction == Some(code_look())));
}

/// Two marks selected, their look once applied changed in the inspector (Fill unticked),
/// then Undo with the inspector still showing them: the look stays as it was, Redo there to
/// do it again; the inspector, holding the new look, gave it back at once. And overlay text
/// still being typed for them is pending, kept before a save, as one mark's is.
#[test]
fn several_marks_look_undone_stays_undone_and_saving_keeps_their_text() {
    let ctx = test_ctx();
    let mut app = objects_tab(&ctx);
    mark_one(&mut app, &ctx);
    let other = [70.0, 106.0, 166.0, 126.0];
    assert!(app.tabs[0].edit(&ctx, |p| p.add_redaction_mark(0, &[other], "").map(drop)));
    let ids: Vec<(u32, u16)> = marks(&app).iter().map(|m| m.id).collect();
    app.tabs[0].ed.selection = crate::selection::Selection::annots_from(0, ids);
    let looks = |app: &App| -> Vec<RedactLook> {
        (marks(app).into_iter())
            .map(|m| m.redaction.unwrap_or_default())
            .collect()
    };
    let filled = |app: &App| -> Vec<bool> { looks(app).iter().map(|l| l.fill.is_some()).collect() };
    assert_eq!(filled(&app), [true, true]);
    let steps = app.tabs[0].history().1;
    click_named(&mut app, &ctx, "Fill");
    settle(&mut app, &ctx);
    assert_eq!(filled(&app), [false, false], "not unfilled");
    assert_eq!(app.tabs[0].history().1, steps + 1, "not one undo step");

    app.act(&ctx, Act::Undo);
    for _ in 0..3 {
        settle(&mut app, &ctx);
    }
    assert_eq!(filled(&app), [true, true], "put straight back");
    assert_eq!(app.tabs[0].history().2, 1, "nothing to redo");
    app.act(&ctx, Act::Redo);
    settle(&mut app, &ctx);
    assert_eq!(filled(&app), [false, false], "not done again");

    let ty = Typist::new(&ctx);
    let field = middle(&ty.pause(&mut app), "Overlay text");
    ty.click(&mut app, field);
    ty.text(&mut app, "(b)(6)");
    assert!(app.tabs[0].ed.pending(), "the text typed isn't pending");
    // What Save does first, before it asks about the marks (whose window would take the
    // keyboard, and the typing settle by itself).
    assert!(app.tabs[0].keep_typing(&ctx), "not kept");
    let texts: Vec<String> = (marks(&app).into_iter())
        .filter_map(|a| a.redaction.map(|l| l.text))
        .collect();
    assert_eq!(texts, ["(b)(6)", "(b)(6)"]);
    assert!(!app.tabs[0].ed.pending(), "still pending once kept");
}

#[test]
fn pointing_at_a_mark_shows_its_look_once_applied() {
    let ctx = test_ctx();
    let mut app = objects_tab(&ctx);
    app.settings.redact_look = code_look();
    mark_one(&mut app, &ctx);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let area = egui::Rect::from_min_max(
        min + egui::vec2(ONE[0], ONE[1]) * k,
        min + egui::vec2(ONE[2], ONE[3]) * k,
    );
    // The look's own text field shows it too: only what is drawn in the area counts.
    let on_mark = |drawn: &[(egui::Pos2, String)]| {
        (drawn.iter()).any(|(at, t)| t == "(b)(6)" && area.expand(1.0).contains(*at))
    };
    let away = drawn_texts(&mut app, &ctx, vec![]);
    assert!(!on_mark(&away), "shown without the pointer");
    let over = egui::Event::PointerMoved(area.center());
    drawn_texts(&mut app, &ctx, vec![over]);
    let shown = drawn_texts(&mut app, &ctx, vec![]);
    assert!(on_mark(&shown), "{shown:?}");
}

/// The tick boxes of Search results' matches, top first.
fn ticks(tree: &TreeUpdate) -> Vec<egui::Pos2> {
    let mut all: Vec<egui::Rect> = (tree.nodes.iter())
        .filter(|(_, n)| n.role() == Role::CheckBox && n.label() == Some("Mark for redaction"))
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            let (min, max) = ((b.x0 as f32, b.y0 as f32), (b.x1 as f32, b.y1 as f32));
            Some(egui::Rect::from_min_max(min.into(), max.into()))
        })
        .collect();
    all.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    all.iter().map(|r| r.center()).collect()
}

#[test]
fn patterns_are_found_and_the_ticked_matches_marked() {
    let ctx = test_ctx();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let first = "Call 613-555-0123 today";
    text_tab(&mut app, &ctx, &[first, "or 613-555-0199, sam@example.com"]);
    app.act(&ctx, Act::MarkPatternsRedact);
    let t = &mut app.tabs[0];
    assert!(t.find_patterns);
    t.kinds_ticked = vec![PatternKind::Phone];
    t.run_search();
    searched(&mut app, &ctx);
    let found: Vec<String> = (app.tabs[0].hits.iter())
        .map(|h| h.snippet.found.clone())
        .collect();
    assert_eq!(found, ["613-555-0123", "613-555-0199"]);
    let tree = settle(&mut app, &ctx);
    assert!(shows(&tree, "Mark 2 for redaction") || has_name(&tree, "Mark 2 for redaction"));
    // The first unticked: only the second is marked.
    let at = ticks(&tree);
    assert_eq!(at.len(), 2);
    window(&mut app, &ctx, 1400.0, click_at(at[0]));
    let tree = settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].unticked, BTreeSet::from([0]));
    assert!(has_name(&tree, "Mark 1 for redaction"));
    app.act(&ctx, Act::MarkResultsRedact);
    let m = marks(&app);
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].page, 1);
    // Email addresses too, once ticked: a new search, every match ticked again.
    app.tabs[0].kinds_ticked.push(PatternKind::Email);
    app.tabs[0].run_search();
    searched(&mut app, &ctx);
    assert_eq!(app.tabs[0].hits.len(), 3);
    assert!(app.tabs[0].unticked.is_empty());
}

/// Patterns find nothing on a scan until its text is recognised: Search results says how
/// many pages are scans without text, or which one, beside Recognise text…, which opens
/// Recognise text.
#[test]
fn scans_without_text_are_named_beside_recognise_text() {
    let ctx = test_ctx();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let png = super::ocr_area::lines_png();
    let opts = limarepdf_core::ImageImport {
        dpi: Some(300.0),
        ..Default::default()
    };
    let mut pdf = Pdf::from_images(&[png.clone(), png], &opts).unwrap();
    let font = FontChoice::default();
    pdf.insert_blank(0, 288.0, 144.0).unwrap();
    pdf.add_text(0, (16.0, 40.0), "Call 613-555-0123", font, 14.0, [0.0; 3])
        .unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::MarkPatternsRedact);
    let t = &mut app.tabs[0];
    t.kinds_ticked = vec![PatternKind::Phone];
    t.run_search();
    searched(&mut app, &ctx);
    assert_eq!(app.tabs[0].hits.len(), 1);
    let tree = settle(&mut app, &ctx);
    let said = "2 pages are scans without text, so nothing on them is found.";
    assert!(shows(&tree, said));
    // Text on the last, only the one is named.
    let words = |p: &mut Pdf| p.add_text(2, (16.0, 100.0), "Filed", font, 14.0, [0.0; 3]);
    assert!(app.tabs[0].edit(&ctx, words));
    searched(&mut app, &ctx);
    let tree = settle(&mut app, &ctx);
    let said = "Page 2 is a scan without text, so nothing on it is found.";
    assert!(shows(&tree, said));
    assert!(!shows(&tree, "2 pages are scans"));
    let recognise = click_at(middle(&tree, "Recognise text…"));
    window(&mut app, &ctx, 1400.0, recognise);
    settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].forms.task, Some(Section::Ocr));
}

/// Whether a control named `name` is in the window.
fn has_name(tree: &TreeUpdate, name: &str) -> bool {
    tree.nodes.iter().any(|(_, n)| n.label() == Some(name))
}

#[test]
fn a_pattern_of_your_own_is_added_ticked_and_found() {
    let ctx = test_ctx();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    text_tab(&mut app, &ctx, &["Plates AB-1234 and CD-5678"]);
    app.act(&ctx, Act::AddPattern);
    let Dialog::AddPattern(ask) = &mut app.dialog else {
        panic!("Add a pattern isn't open");
    };
    (ask.name, ask.source) = ("Plate".into(), "@@-####".into());
    settle(&mut app, &ctx);
    let tree = settle(&mut app, &ctx);
    window(&mut app, &ctx, 1400.0, click_at(middle(&tree, "Add")));
    settle(&mut app, &ctx);
    assert_eq!(app.settings.patterns.len(), 1);
    let t = &mut app.tabs[0];
    assert!(t.find_patterns && t.own_ticked.contains("Plate"));
    t.kinds_ticked.clear();
    t.run_search();
    searched(&mut app, &ctx);
    let found: Vec<String> = (app.tabs[0].hits.iter())
        .map(|h| h.snippet.found.clone())
        .collect();
    assert_eq!(found, ["AB-1234", "CD-5678"]);
    // Removed from its menu, it goes from the settings and from what is sought.
    app.tabs[0].remove_pattern = Some("Plate".into());
    settle(&mut app, &ctx);
    assert!(app.settings.patterns.is_empty() && app.tabs[0].own_ticked.is_empty());
}

#[test]
fn each_tabs_search_results_keep_their_own_place() {
    let ctx = test_ctx();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let pages = vec!["walrus"; 60];
    text_tab(&mut app, &ctx, &pages);
    text_tab(&mut app, &ctx, &pages);
    for tab in [0, 1] {
        app.active = tab;
        app.act(&ctx, Act::SearchView);
        let t = &mut app.tabs[tab];
        t.query = "walrus".into();
        t.run_search();
        searched(&mut app, &ctx);
    }
    // The first tab's list scrolled to its last match.
    app.active = 0;
    app.tabs[0].choose_hit(59);
    app.tabs[0].search.reveal = true;
    let tree = settle(&mut app, &ctx);
    let rows = result_rows(&tree);
    assert!(!rows.iter().any(|r| r == "Page 1"), "{rows:?}");
    // The second's is where it was, at the top.
    app.active = 1;
    let tree = settle(&mut app, &ctx);
    let rows = result_rows(&tree);
    assert_eq!(rows.first().map(String::as_str), Some("Page 1"), "{rows:?}");
}

/// Every character drawn with the redaction tool's look in the inspector, and with its Codes
/// menu open, has a glyph in its font: the ▾ after "Codes" was a missing-glyph box (the
/// interface fonts have none).
#[test]
fn no_character_in_the_redaction_look_lacks_a_glyph() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::Tool(Tool::Redact));
    let tree = ty.pause(&mut app);
    let look = ty.missing_glyphs(&mut app);
    assert!(look.is_empty(), "no glyph for, with the look: {look:?}");
    let (codes, _) = node(&tree, "Codes").expect("the Codes button");
    ty.click(&mut app, codes.center());
    assert!(egui::Popup::is_any_open(&ctx), "the Codes menu isn't open");
    let menu = ty.missing_glyphs(&mut app);
    assert!(
        menu.is_empty(),
        "no glyph for, with the menu open: {menu:?}"
    );
}

/// The same in Redaction codes, with its built-in lists open: the ▾ after "Copy a built-in
/// list" was a box too.
#[test]
fn no_character_in_redaction_codes_lacks_a_glyph() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = objects_tab(&ctx);
    app.act(&ctx, Act::RedactionCodes);
    let tree = ty.pause(&mut app);
    let window = ty.missing_glyphs(&mut app);
    assert!(window.is_empty(), "no glyph for, in the window: {window:?}");
    let (copy, _) = node(&tree, "Copy a built-in list").expect("the built-in lists");
    ty.click(&mut app, copy.center());
    assert!(egui::Popup::is_any_open(&ctx), "the lists aren't open");
    let menu = ty.missing_glyphs(&mut app);
    assert!(
        menu.is_empty(),
        "no glyph for, with the lists open: {menu:?}"
    );
}
