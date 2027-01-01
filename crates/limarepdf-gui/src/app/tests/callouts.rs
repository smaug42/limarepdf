//! Callouts (#243): the Callout tool, in Text box ▾ beside Text box, ☰ > Review and the
//! search, takes where its line points, then its box, a click or a drag, and typing starts at
//! once; Esc drops the point. A selected callout's box dragged moves alone, its point and
//! knee staying, its line's end following; its box's handles resize it alone; its line
//! dragged, or the arrow keys, move it whole; its point and knee have round handles. The
//! inspector, for it and for the tool, has its Arrowhead.

use super::align::drag_with;
use super::form_props::{click_in, usable};
use super::minimal::place;
use super::paragraphs::type_in;
use super::turning::{key, near, undo};
use super::*;
use limarepdf_core::{Annot, TextStyle};

/// Where a callout's line points, and its box (page points, y down).
const POINT: (f32, f32) = (100.0, 500.0);
const BOX: [f32; 4] = [200.0, 420.0, 360.0, 460.0];
/// Its knee, out from the box's left side, and its end there.
const KNEE: (f32, f32) = (176.0, 440.0);
const END: (f32, f32) = (200.0, 440.0);
const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// A tab of a blank Letter page, the arrow on and a callout from [`POINT`] to [`BOX`]
/// selected; its id.
fn callout_tab() -> (egui::Context, App, (u32, u16)) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let style = TextStyle::default();
    let id = pdf.add_callout(0, POINT, BOX, "Walrus", &style, true, "Tester");
    let id = id.unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    app.tabs[0].ed.selection = Selection::Annot { page: 0, id };
    settle(&mut app, &ctx);
    (ctx, app, id)
}

/// Comment `id` as it is listed now.
fn listed_now(app: &App, id: (u32, u16)) -> Annot {
    app.tabs[0].pdf.annotation(id).unwrap()
}

/// Callout `id`'s line now.
fn line(app: &App, id: (u32, u16)) -> Vec<(f32, f32)> {
    listed_now(app, id).callout.expect("not a callout").line
}

/// Whether points `a` are each within `tol` points of `b`'s, in order.
fn same_line(a: &[(f32, f32)], b: &[(f32, f32)], tol: f32) -> bool {
    let close = |(p, q): (&(f32, f32), &(f32, f32))| (p.0 - q.0).hypot(p.1 - q.1) <= tol;
    a.len() == b.len() && a.iter().zip(b).all(close)
}

/// The undo steps the tab has.
fn steps(app: &App) -> usize {
    app.tabs[0].history().1
}

/// The callout made from the arrow's tool-in-use, as listed: the last comment on page 1.
fn last_made(app: &App) -> Annot {
    let all = app.tabs[0].pdf.page_annotations(0).unwrap();
    all.into_iter().last().expect("nothing made")
}

/// The Callout tool takes a click where its line points, then a click for a box of the
/// usual size there, and typing starts at once; Esc keeps it, a callout with an arrowhead,
/// selected, one undo step, the read tool back. A box dragged instead sizes it; Esc before the
/// box drops the point, the tool kept.
#[test]
fn the_callout_tool_takes_its_point_then_its_box_then_typing() {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    settle(&mut app, &ctx);
    let before = steps(&app);
    app.act(&ctx, Act::Tool(Tool::Callout));
    click_page(&mut app, &ctx, POINT, false);
    assert!(app.tabs[0].ed.writing.is_none(), "typing before the box");
    click_page(&mut app, &ctx, (BOX[0], BOX[1]), false);
    assert!(app.tabs[0].ed.writing.is_some(), "no typing in the box");
    type_in(&mut app, &ctx, "Walrus");
    key(&mut app, &ctx, Key::Escape, NONE);
    let a = last_made(&app);
    assert_eq!(a.label(), "Callout");
    assert_eq!(a.contents, "Walrus");
    let c = a.callout.clone().expect("not a callout");
    assert!(c.arrow, "no arrowhead");
    // The usual box, 200 wide and 30 high for 12-point text, its top left where clicked.
    let usual = [BOX[0], BOX[1], BOX[0] + 200.0, BOX[1] + 30.0];
    assert!(near(a.frame, usual, 0.5), "{:?}", a.frame);
    let side = (BOX[0], BOX[1] + 15.0);
    let want = [POINT, (side.0 - 24.0, side.1), side];
    assert!(same_line(&c.line, &want, 0.5), "{:?}", c.line);
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(
        app.tabs[0].ed.selection.annot(),
        Some((0, a.id)),
        "not selected"
    );
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);

    // A box dragged.
    app.act(&ctx, Act::Tool(Tool::Callout));
    click_page(&mut app, &ctx, (100.0, 250.0), false);
    drag_with(&mut app, &ctx, (300.0, 200.0), (500.0, 260.0), NONE);
    type_in(&mut app, &ctx, "Seal");
    key(&mut app, &ctx, Key::Escape, NONE);
    let a = last_made(&app);
    assert_eq!(a.contents, "Seal");
    assert!(
        near(a.frame, [300.0, 200.0, 500.0, 260.0], 0.5),
        "{:?}",
        a.frame
    );
    assert!(same_line(&line(&app, a.id)[..1], &[(100.0, 250.0)], 0.5));

    // Esc drops the point: the next click is a point again, not the box.
    app.act(&ctx, Act::Tool(Tool::Callout));
    click_page(&mut app, &ctx, (100.0, 100.0), false);
    key(&mut app, &ctx, Key::Escape, NONE);
    assert_eq!(app.tabs[0].ed.tool, Tool::Callout, "the tool went");
    click_page(&mut app, &ctx, (300.0, 100.0), false);
    assert!(app.tabs[0].ed.writing.is_none(), "the point was kept");
    click_page(&mut app, &ctx, (400.0, 150.0), false);
    assert!(
        app.tabs[0].ed.writing.is_some(),
        "no box after the new point"
    );
}

/// A box dragged with the Callout tool before its point is down makes nothing, saying to
/// click the point first; the tool stays, and the next click is the point.
#[test]
fn a_callout_s_box_dragged_before_its_point_says_to_click_the_point() {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    settle(&mut app, &ctx);
    app.act(&ctx, Act::Tool(Tool::Callout));
    drag_with(&mut app, &ctx, (300.0, 200.0), (500.0, 260.0), NONE);
    settle(&mut app, &ctx);
    let said = app.toasts.last().map(|t| t.text.clone());
    let want = "Click where the callout's line points first, then drag its box.";
    assert_eq!(said.as_deref(), Some(want));
    assert!(app.tabs[0].pdf.page_annotations(0).unwrap().is_empty());
    assert!(app.tabs[0].ed.writing.is_none(), "typing without a point");
    assert_eq!(app.tabs[0].ed.tool, Tool::Callout, "the tool went");
    click_page(&mut app, &ctx, POINT, false);
    assert!(app.tabs[0].ed.writing.is_none(), "not the point");
    click_page(&mut app, &ctx, (BOX[0], BOX[1]), false);
    assert!(app.tabs[0].ed.writing.is_some(), "no box after the point");
}

/// A selected callout's box dragged moves alone, its point and knee staying, its line's end
/// following to the box's nearest side; one undo step, still selected.
#[test]
fn a_callout_s_box_dragged_moves_alone() {
    let (ctx, mut app, id) = callout_tab();
    let before = steps(&app);
    drag_with(&mut app, &ctx, (280.0, 440.0), (320.0, 500.0), NONE);
    let a = listed_now(&app, id);
    let moved = [240.0, 480.0, 400.0, 520.0];
    assert!(near(a.frame, moved, 0.5), "{:?}", a.frame);
    let now = line(&app, id);
    assert!(
        same_line(&now, &[POINT, KNEE, (240.0, 500.0)], 0.5),
        "{now:?}"
    );
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(
        app.tabs[0].ed.selection.annot(),
        Some((0, id)),
        "not selected"
    );
}

/// A callout's box's right handle dragged out widens the box alone, its line kept.
#[test]
fn a_callout_s_box_handles_resize_its_box_alone() {
    let (ctx, mut app, id) = callout_tab();
    drag_with(&mut app, &ctx, (360.0, 440.0), (420.0, 440.0), NONE);
    let a = listed_now(&app, id);
    assert!(
        near(a.frame, [200.0, 420.0, 420.0, 460.0], 0.5),
        "{:?}",
        a.frame
    );
    let now = line(&app, id);
    assert!(same_line(&now, &[POINT, KNEE, END], 0.5), "{now:?}");
}

/// A callout's line dragged moves it whole, its box with it; so do the arrow keys.
#[test]
fn a_callout_s_line_dragged_or_the_arrow_keys_move_it_whole() {
    let (ctx, mut app, id) = callout_tab();
    let on_line = ((POINT.0 + KNEE.0) / 2.0, (POINT.1 + KNEE.1) / 2.0);
    let by = |p: (f32, f32)| (p.0 + 30.0, p.1 - 20.0);
    drag_with(&mut app, &ctx, on_line, by(on_line), NONE);
    let a = listed_now(&app, id);
    assert!(
        near(a.frame, [230.0, 400.0, 390.0, 440.0], 0.5),
        "{:?}",
        a.frame
    );
    let now = line(&app, id);
    assert!(
        same_line(&now, &[by(POINT), by(KNEE), by(END)], 0.5),
        "{now:?}"
    );

    let was = line(&app, id);
    key(&mut app, &ctx, Key::ArrowRight, NONE);
    let now = line(&app, id);
    let dx = now[0].0 - was[0].0;
    assert!(dx > 0.5, "not moved: {dx}");
    let shifted: Vec<(f32, f32)> = was.iter().map(|p| (p.0 + dx, p.1)).collect();
    assert!(same_line(&now, &shifted, 0.05), "{now:?}");
}

/// A callout's point and knee have round handles: the point dragged moves alone, the box and
/// knee staying; the knee dragged moves alone, the end following it to the box's nearest
/// side. Each one undo step; Undo puts the point back.
#[test]
fn a_callout_s_point_and_knee_move_by_their_handles() {
    let (ctx, mut app, id) = callout_tab();
    let before = steps(&app);
    drag_with(&mut app, &ctx, POINT, (80.0, 560.0), NONE);
    let now = line(&app, id);
    assert!(same_line(&now, &[(80.0, 560.0), KNEE, END], 0.5), "{now:?}");
    assert!(near(listed_now(&app, id).frame, BOX, 0.5));
    assert_eq!(steps(&app), before + 1, "one undo step");

    drag_with(&mut app, &ctx, KNEE, (280.0, 400.0), NONE);
    let now = line(&app, id);
    let top = (280.0, 420.0);
    let want = [(80.0, 560.0), (280.0, 400.0), top];
    assert!(same_line(&now, &want, 0.5), "{now:?}");
    assert!(near(listed_now(&app, id).frame, BOX, 0.5));
    undo(&mut app, &ctx);
    undo(&mut app, &ctx);
    let now = line(&app, id);
    assert!(same_line(&now, &[POINT, KNEE, END], 0.5), "{now:?}");
}

/// The inspector has a selected callout's Arrowhead, a step to undo, and the Callout tool's,
/// which new callouts take; a text box has none.
#[test]
fn the_inspector_gives_a_callout_its_arrowhead() {
    let (ctx, mut app, id) = callout_tab();
    app.open_inspector();
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Arrowhead"), Some(true), "no Arrowhead");
    let before = steps(&app);
    click_in(&mut app, &ctx, "Arrowhead");
    let arrow = |app: &App| listed_now(app, id).callout.is_some_and(|c| c.arrow);
    assert!(!arrow(&app), "still an arrowhead");
    assert_eq!(steps(&app), before + 1, "one undo step");
    undo(&mut app, &ctx);
    assert!(arrow(&app), "no arrowhead back");

    app.act(&ctx, Act::Tool(Tool::Callout));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(
        usable(&tree, "Arrowhead"),
        Some(true),
        "the tool's Arrowhead"
    );
    click_in(&mut app, &ctx, "Arrowhead");
    assert!(!app.tabs[0].ed.callout_arrow);
    click_page(&mut app, &ctx, (100.0, 100.0), false);
    click_page(&mut app, &ctx, (300.0, 100.0), false);
    type_in(&mut app, &ctx, "Seal");
    key(&mut app, &ctx, Key::Escape, NONE);
    let made = last_made(&app);
    assert!(made.callout.is_some_and(|c| !c.arrow), "an arrowhead");

    app.act(&ctx, Act::Tool(Tool::TextBox));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(
        usable(&tree, "Arrowhead").is_none(),
        "a text box's Arrowhead"
    );
}

/// Review's Text box ▾ lists Add a text box, then Add a callout, which chooses the tool;
/// ☰ > Review has it after Add a text box; the search finds it.
#[test]
fn the_callout_tool_is_in_the_band_the_menu_and_the_search() {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.band = Band::Review;
    settle(&mut app, &ctx);
    click_named(&mut app, &ctx, "Text box options");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let callout = actions::get(Act::Tool(Tool::Callout)).label;
    let text_box = place(&tree, "Add a text box").expect("no Add a text box");
    let item = place(&tree, callout).unwrap_or_else(|| panic!("no {callout}"));
    assert!(
        text_box.top() < item.top(),
        "the callout before the text box"
    );
    window(&mut app, &ctx, 1400.0, click_at(item.center()));
    settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].ed.tool, Tool::Callout);

    let review = crate::menu::MENU.iter().find_map(|e| match e {
        crate::menu::Entry::Sub("Review", items) => Some(*items),
        _ => None,
    });
    let acts: Vec<Act> = (review.expect("no Review").iter())
        .filter_map(|e| match e {
            crate::menu::Entry::Cmd(a) => Some(*a),
            _ => None,
        })
        .collect();
    let at = |t| acts.iter().position(|&a| a == Act::Tool(t));
    let text_box = at(Tool::TextBox).expect("no text box in Review");
    assert_eq!(
        at(Tool::Callout),
        Some(text_box + 1),
        "not after Add a text box"
    );

    let first = actions::palette_matches("callout").first().map(|a| a.act);
    assert_eq!(first, Some(Act::Tool(Tool::Callout)));
}
