//! Several comments selected at once (#246). Shift+click adds a comment to those selected on
//! its page or takes it out, with the arrow and with the read tool; the arrow's rectangle
//! takes the comments wholly inside it, before page objects (Q2 A). They move together, by a
//! drag or the arrow keys, and delete together, one undo step each; highlights and other
//! marks on text stay on it. A locked comment is left out, the app saying so, and is still
//! selected alone (Q1 A). Comments and page objects are never selected together. The
//! inspector says how many are selected and changes their shared opacity and colour, and Set
//! status and the tick work on them all (Q4 B); the Comments view shows each one's card
//! selected (Q3 A).

use super::review::cards;
use super::turning::{key, run, undo};
use super::*;
use crate::editor::Turn;
use limarepdf_core::{AnnotKind, PathStyle, ReviewState, Shape, ShapeLook, TextStyle};

/// Where the comments are (page points, y down): a note's middle, a rectangle, a text box, a
/// highlight, a callout's box and point, and a locked rectangle.
const NOTE: (f32, f32) = (100.0, 100.0);
const RECT: [f32; 4] = [200.0, 80.0, 300.0, 140.0];
const TEXT: [f32; 4] = [100.0, 200.0, 260.0, 240.0];
const MARK: [f32; 4] = [100.0, 300.0, 250.0, 312.0];
const CALLOUT: [f32; 4] = [400.0, 180.0, 540.0, 220.0];
const POINT: (f32, f32) = (380.0, 280.0);
const LOCKED: [f32; 4] = [400.0, 80.0, 500.0, 140.0];
/// A grey shape of the page with a note over it, and one with none (the page's objects 0
/// and 1), above where the app's notices show at the window's foot.
const UNDER: [f32; 4] = [100.0, 360.0, 300.0, 440.0];
const OVER: (f32, f32) = (200.0, 400.0);
const ALONE: [f32; 4] = [350.0, 360.0, 550.0, 440.0];

const LEFT_OUT: &str = "1 locked comment left out: it can't be moved or deleted";

/// The comments [`comments_tab`] made.
struct Made {
    note: (u32, u16),
    rect: (u32, u16),
    text: (u32, u16),
    mark: (u32, u16),
    callout: (u32, u16),
    locked: (u32, u16),
    over: (u32, u16),
}

/// A tab of a Letter page with the comments above, each saying something, over and beside
/// the page's two grey shapes, with the arrow on and nothing selected.
fn comments_tab() -> (egui::Context, App, Made) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let grey = PathStyle {
        fill: Some([0.6; 3]),
        stroke: None,
        line_width: 1.0,
    };
    pdf.add_shape(0, Shape::Rect, UNDER, &grey).unwrap();
    pdf.add_shape(0, Shape::Rect, ALONE, &grey).unwrap();
    let (yellow, red) = ([1.0, 0.85, 0.2], Some([1.0, 0.0, 0.0]));
    let (look, style) = (ShapeLook::default(), TextStyle::default());
    let shape = |pdf: &mut Pdf, b: [f32; 4], says: &str| {
        let id = pdf.add_shape_annotation(0, Shape::Rect, b, red, &look, "Tester");
        let id = id.unwrap();
        pdf.set_annotation(id, red, 1.0, says).unwrap();
        id
    };
    let note = pdf.add_note(0, NOTE, yellow, "Walrus note", "Tester");
    let note = note.unwrap();
    let rect = shape(&mut pdf, RECT, "Seal box");
    let text = pdf.add_text_box(0, TEXT, "Otter text", &style, "Tester");
    let text = text.unwrap();
    let mark = pdf.add_markup(0, &AnnotKind::Highlight, &[MARK], [1.0, 1.0, 0.0], "Tester");
    let mark = mark.unwrap();
    pdf.set_annotation(mark, Some([1.0, 1.0, 0.0]), 1.0, "Puffin mark")
        .unwrap();
    let callout = pdf.add_callout(0, POINT, CALLOUT, "Gull callout", &style, true, "Tester");
    let callout = callout.unwrap();
    let locked = shape(&mut pdf, LOCKED, "Locked box");
    // Printed and locked, as another app locks one.
    let d = pdf.doc.get_dictionary_mut(locked).unwrap();
    d.set("F", 132_i64);
    let over = pdf.add_note(0, OVER, yellow, "Tern note", "Tester");
    let over = over.unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    settle(&mut app, &ctx);
    let made = Made {
        note,
        rect,
        text,
        mark,
        callout,
        locked,
        over,
    };
    (ctx, app, made)
}

fn mid(b: [f32; 4]) -> (f32, f32) {
    ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)
}

fn heading(app: &App) -> String {
    app.tabs[0].ed.heading()
}

/// Comment `id`'s box now, or `None` once it is gone.
fn box_of(app: &App, id: (u32, u16)) -> Option<[f32; 4]> {
    app.tabs[0].pdf.annotation(id).ok().map(|a| a.bbox)
}

/// Whether box `b` is box `a` moved `d` points right and down.
fn moved_by(a: [f32; 4], b: [f32; 4], d: (f32, f32)) -> bool {
    let to = [a[0] + d.0, a[1] + d.1, a[2] + d.0, a[3] + d.1];
    to.iter().zip(b).all(|(p, q)| (p - q).abs() < 0.6)
}

/// The callout's line, from its point.
fn line_of(app: &App, id: (u32, u16)) -> Vec<(f32, f32)> {
    let a = app.tabs[0].pdf.annotation(id).unwrap();
    a.callout.expect("a callout").line
}

fn steps(app: &App) -> usize {
    app.tabs[0].history().1
}

/// What the app last said, in its toast.
fn said(app: &App) -> Option<String> {
    app.toasts.last().map(|t| t.text.clone())
}

/// Click at page point `at` with keys `m` held, Ctrl and Shift say.
fn click_with(app: &mut App, ctx: &egui::Context, at: (f32, f32), m: egui::Modifiers) {
    let (min, k) = page_on_screen(app, ctx);
    let p = min + egui::vec2(at.0, at.1) * k;
    window_held(app, ctx, vec![egui::Event::PointerMoved(p)], m);
    window_held(app, ctx, vec![press(p, true)], m);
    window_held(app, ctx, vec![press(p, false)], m);
    window_held(app, ctx, vec![], egui::Modifiers::NONE);
    settle(app, ctx);
}

/// Click the note, then Shift+click each of `more` (page points).
fn note_and(app: &mut App, ctx: &egui::Context, more: &[(f32, f32)]) {
    click_page(app, ctx, NOTE, false);
    for &at in more {
        click_page(app, ctx, at, true);
    }
}

/// Shift+click adds a comment to those selected on the page, or takes it out, with the arrow
/// and the read tool, Ctrl+Shift+click with a tool that adds comments; the inspector says
/// how many. Rotate waits for one alone. Shift+click on nothing changes nothing, a plain
/// click selects one alone and Esc lets them go.
#[test]
fn shift_click_adds_comments_and_takes_one_out() {
    let (ctx, mut app, c) = comments_tab();
    click_page(&mut app, &ctx, NOTE, false);
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, c.note)));
    click_page(&mut app, &ctx, mid(RECT), true);
    click_page(&mut app, &ctx, mid(TEXT), true);
    assert_eq!(heading(&app), "3 comments");
    assert_eq!(app.tabs[0].ed.selection.annot(), None, "one comment");
    let turn = actions::get(Act::Turn(Turn::Clockwise));
    let state = app.state(&ctx);
    assert!(!(turn.enabled)(&state), "Rotate with three");
    let why = actions::why_not(&state, turn);
    assert_eq!(why, "Comments turn one at a time: select one to turn it.");
    click_page(&mut app, &ctx, mid(RECT), true);
    assert_eq!(heading(&app), "2 comments", "taken out");
    click_page(&mut app, &ctx, (580.0, 760.0), true);
    assert_eq!(heading(&app), "2 comments", "on nothing");
    click_page(&mut app, &ctx, mid(RECT), false);
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, c.rect)));
    // The read tool's Shift+click adds one too, with no words selected.
    run(&mut app, &ctx, Act::Tool(Tool::Read));
    click_page(&mut app, &ctx, mid(TEXT), true);
    assert_eq!(heading(&app), "2 comments", "with the read tool");
    key(&mut app, &ctx, Key::Escape, egui::Modifiers::NONE);
    assert_eq!(app.tabs[0].ed.selection, Selection::None, "Esc");
    // With the Note tool, Ctrl+click selects one and Ctrl+Shift+click adds another.
    run(&mut app, &ctx, Act::Tool(Tool::Note));
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    click_with(&mut app, &ctx, NOTE, ctrl);
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, c.note)));
    let mut both = ctrl;
    both.shift = true;
    click_with(&mut app, &ctx, mid(RECT), both);
    assert_eq!(heading(&app), "2 comments", "with the Note tool");
}

/// The arrow's rectangle selects the comments wholly inside it, with Shift as well as those
/// selected; round a page shape and a note over it, the note alone (Q2 A); round a page shape
/// alone, the shape, as before.
#[test]
fn a_rectangle_selects_the_comments_wholly_inside_it_before_objects() {
    let (ctx, mut app, c) = comments_tab();
    drag_page(&mut app, &ctx, (60.0, 60.0), (320.0, 260.0), false);
    assert_eq!(heading(&app), "3 comments", "note, rectangle, text");
    drag_page(&mut app, &ctx, (60.0, 280.0), (330.0, 330.0), true);
    assert_eq!(heading(&app), "4 comments", "and the highlight");
    drag_page(&mut app, &ctx, (80.0, 340.0), (320.0, 460.0), false);
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, c.over)));
    assert_eq!(held(&app), None, "the shape under the note");
    drag_page(&mut app, &ctx, (330.0, 340.0), (570.0, 460.0), false);
    assert_eq!(held(&app), Some((0, vec![1])), "the shape alone");
}

/// A locked comment isn't added by Shift+click nor taken by a rectangle, the app saying why;
/// clicked alone, it is selected, to answer it or set its status.
#[test]
fn a_locked_comment_is_left_out_saying_so() {
    let (ctx, mut app, c) = comments_tab();
    click_page(&mut app, &ctx, mid(RECT), false);
    click_page(&mut app, &ctx, mid(LOCKED), true);
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, c.rect)));
    assert_eq!(said(&app).as_deref(), Some(LEFT_OUT));
    click_page(&mut app, &ctx, (580.0, 760.0), false);
    app.toasts.clear();
    drag_page(&mut app, &ctx, (190.0, 70.0), (510.0, 150.0), false);
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, c.rect)));
    assert_eq!(said(&app).as_deref(), Some(LEFT_OUT), "by the rectangle");
    click_page(&mut app, &ctx, mid(LOCKED), false);
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, c.locked)));
}

/// A drag on one of the comments selected moves them all as far, a callout whole, in one undo
/// step that Undo and Redo take back and do again; the highlight stays on its text, the app
/// saying so. The arrow keys move them all a point.
#[test]
fn comments_selected_move_together_in_one_undo_step() {
    let (ctx, mut app, c) = comments_tab();
    let more = [mid(RECT), mid(TEXT), mid(CALLOUT), mid(MARK)];
    note_and(&mut app, &ctx, &more);
    assert_eq!(heading(&app), "5 comments");
    let moving = [c.note, c.rect, c.text, c.callout];
    let was: Vec<[f32; 4]> = moving.iter().map(|&id| box_of(&app, id).unwrap()).collect();
    let (line, mark) = (line_of(&app, c.callout), box_of(&app, c.mark));
    let before = steps(&app);
    let to = (mid(RECT).0 + 30.0, mid(RECT).1 + 40.0);
    drag_page(&mut app, &ctx, mid(RECT), to, false);
    for (&id, &b) in moving.iter().zip(&was) {
        let now = box_of(&app, id).unwrap();
        assert!(moved_by(b, now, (30.0, 40.0)), "{id:?}: {b:?} to {now:?}");
    }
    let shifted: Vec<(f32, f32)> = line.iter().map(|&(x, y)| (x + 30.0, y + 40.0)).collect();
    let now = line_of(&app, c.callout);
    let near = |a: &[(f32, f32)], b: &[(f32, f32)]| {
        let close =
            |p: &(f32, f32), q: &(f32, f32)| (p.0 - q.0).abs() < 0.6 && (p.1 - q.1).abs() < 0.6;
        a.len() == b.len() && (a.iter().zip(b)).all(|(p, q)| close(p, q))
    };
    assert!(near(&now, &shifted), "the callout's line: {now:?}");
    assert_eq!(box_of(&app, c.mark), mark, "the highlight moved");
    let stays = said(&app).is_some_and(|s| s.contains("on their text"));
    assert!(stays, "{:?}", said(&app));
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(heading(&app), "5 comments", "still selected");
    undo(&mut app, &ctx);
    for (&id, &b) in moving.iter().zip(&was) {
        assert_eq!(box_of(&app, id), Some(b), "Undo left {id:?}");
    }
    run(&mut app, &ctx, Act::Redo);
    let now = box_of(&app, c.note).unwrap();
    assert!(moved_by(was[0], now, (30.0, 40.0)), "Redo: {now:?}");
    // The arrow keys, a point at a time, one step each.
    let before = steps(&app);
    key(&mut app, &ctx, Key::ArrowRight, egui::Modifiers::NONE);
    for (&id, &b) in moving.iter().zip(&was) {
        let now = box_of(&app, id).unwrap();
        assert!(moved_by(b, now, (31.0, 40.0)), "{id:?} by the key: {now:?}");
    }
    assert_eq!(steps(&app), before + 1, "one undo step for the key");
}

/// Delete deletes the comments selected, in one undo step, saying how many; the others stay,
/// and the file saved and read again has none of them. Undo brings them back. A right-click
/// on one of those selected keeps them all, for the menu's commands.
#[test]
fn comments_selected_delete_together_in_one_undo_step() {
    let (ctx, mut app, c) = comments_tab();
    note_and(&mut app, &ctx, &[mid(RECT), mid(MARK)]);
    let before = steps(&app);
    key(&mut app, &ctx, Key::Delete, egui::Modifiers::NONE);
    for id in [c.note, c.rect, c.mark] {
        assert_eq!(box_of(&app, id), None, "{id:?} is still there");
    }
    for id in [c.text, c.callout, c.locked, c.over] {
        assert!(box_of(&app, id).is_some(), "{id:?} went too");
    }
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(said(&app).as_deref(), Some("Deleted 3 comments"));
    assert_eq!(app.tabs[0].ed.selection, Selection::None);
    let bytes = app.tabs[0].pdf.clone().to_bytes().unwrap();
    let again = Pdf::from_bytes(&bytes, None).unwrap();
    let says: Vec<String> = (again.annotations().into_iter())
        .map(|a| a.contents)
        .collect();
    for gone in ["Walrus note", "Seal box", "Puffin mark"] {
        assert!(!says.iter().any(|s| s == gone), "{gone:?} saved: {says:?}");
    }
    assert_eq!(says.len(), 4, "{says:?}");
    undo(&mut app, &ctx);
    for id in [c.note, c.rect, c.mark] {
        assert!(box_of(&app, id).is_some(), "Undo didn't bring {id:?} back");
    }
    // Right-clicked, the two selected stay so, and the menu's Delete takes both.
    click_page(&mut app, &ctx, mid(TEXT), false);
    click_page(&mut app, &ctx, mid(CALLOUT), true);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let p = min + egui::vec2(mid(TEXT).0, mid(TEXT).1) * k;
    super::review_status::right_click_at(&mut app, &ctx, p);
    assert_eq!(heading(&app), "2 comments", "the right-click let one go");
    key(&mut app, &ctx, Key::Escape, egui::Modifiers::NONE);
    run(&mut app, &ctx, Act::DeleteSelection);
    let gone = (box_of(&app, c.text), box_of(&app, c.callout));
    assert_eq!(gone, (None, None));
}

/// A comment Shift+clicked with page objects selected takes their place, and an object
/// Shift+clicked with comments selected theirs: never both.
#[test]
fn comments_and_objects_are_never_selected_together() {
    let (ctx, mut app, c) = comments_tab();
    click_page(&mut app, &ctx, mid(ALONE), false);
    assert_eq!(held(&app), Some((0, vec![1])));
    click_page(&mut app, &ctx, NOTE, true);
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, c.note)));
    assert_eq!(held(&app), None);
    click_page(&mut app, &ctx, mid(RECT), true);
    click_page(&mut app, &ctx, mid(ALONE), true);
    assert_eq!(held(&app), Some((0, vec![1])));
    assert_eq!(app.tabs[0].ed.selection.annot(), None);
    assert_ne!(heading(&app), "2 comments");
}

/// Zoomed out, a note's icon is bigger than its box: the floating toolbar goes by the icon,
/// so it doesn't cover the icon's foot, with one note selected or two.
#[test]
fn the_toolbar_keeps_off_a_note_s_icon_when_zoomed_out() {
    let (ctx, mut app, _) = comments_tab();
    app.tabs[0].set_zoom(0.5);
    let (_, k) = page_on_screen(&mut app, &ctx);
    let icon = crate::editor::NOTE_PX / k;
    assert!(icon > 20.0, "the icon is bigger than the note's 20 points");
    let foot = |at: (f32, f32)| at.1 - 10.0 + icon;
    let toolbar = |app: &App| app.tabs[0].ed.selection_box().map(|(_, b)| b[3]);
    let foot = foot(OVER);
    click_page(&mut app, &ctx, OVER, false);
    let bottom = toolbar(&app).expect("one note");
    assert!(bottom >= foot - 0.01, "one: {bottom} above {foot}");
    click_page(&mut app, &ctx, NOTE, true);
    assert_eq!(heading(&app), "2 comments");
    let bottom = toolbar(&app).expect("two notes");
    assert!(bottom >= foot - 0.01, "two: {bottom} above {foot}");
}

/// The inspector's Opacity slider pressed in its middle and let go, as people do; the
/// window settled after.
fn opacity_halfway(app: &mut App, ctx: &egui::Context) {
    let tree = settled_at(app, ctx, 1400.0);
    let slider = (tree.nodes.iter())
        .find(|(_, n)| n.label() == Some("Opacity") && n.role() == egui::Role::Slider)
        .and_then(|(_, n)| n.bounds())
        .expect("the slider");
    let p = egui::pos2(
        ((slider.x0 + slider.x1) / 2.0) as f32,
        ((slider.y0 + slider.y1) / 2.0) as f32,
    );
    let down = vec![egui::Event::PointerMoved(p), press(p, true)];
    window(app, ctx, 1400.0, down);
    window(app, ctx, 1400.0, vec![press(p, false)]);
    settle(app, ctx);
    settled_at(app, ctx, 1400.0);
}

/// Several comments' opacity changed, then Undo with the inspector still showing them: it
/// stays undone, with Redo there to do it again; the inspector, holding the new opacity,
/// gave it back at once. Selected again later, they stay as they are.
#[test]
fn undo_of_several_comments_look_stays_undone() {
    let (ctx, mut app, c) = comments_tab();
    note_and(&mut app, &ctx, &[mid(RECT)]);
    let opacity =
        |app: &App| [c.note, c.rect].map(|id| app.tabs[0].pdf.annotation(id).unwrap().opacity);
    let was = opacity(&app);
    opacity_halfway(&mut app, &ctx);
    let half = opacity(&app);
    assert!(half.iter().all(|o| (o - 0.5).abs() < 0.05), "{half:?}");
    let before = steps(&app);
    undo(&mut app, &ctx);
    for _ in 0..3 {
        settled_at(&mut app, &ctx, 1400.0);
    }
    assert_eq!(opacity(&app), was, "put straight back");
    assert_eq!(steps(&app), before - 1, "an undo step added");
    assert_eq!(app.tabs[0].history().2, 1, "nothing to redo");
    key(&mut app, &ctx, egui::Key::Escape, egui::Modifiers::NONE);
    note_and(&mut app, &ctx, &[mid(RECT)]);
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(opacity(&app), was, "given again when selected again");
}

/// Several comments selected: Set status and the tick set them on each, one undo step each;
/// the inspector's Opacity changes each one's, one step; its Colour shows while each has a
/// colour of its own, not with a text box among them.
#[test]
fn several_comments_share_status_tick_opacity_and_colour() {
    let (ctx, mut app, c) = comments_tab();
    note_and(&mut app, &ctx, &[mid(RECT)]);
    let both = [c.note, c.rect];
    let a = |app: &App, id| app.tabs[0].pdf.annotation(id).unwrap();
    let before = steps(&app);
    run(&mut app, &ctx, Act::SetStatus(ReviewState::Accepted));
    for id in both {
        assert_eq!(a(&app, id).review_state(), ReviewState::Accepted, "{id:?}");
    }
    assert_eq!(steps(&app), before + 1, "one undo step for the status");
    let me = app.tabs[0].ed.author.clone();
    run(&mut app, &ctx, Act::Tick);
    for id in both {
        assert!(a(&app, id).is_ticked_by(&me), "{id:?} not ticked");
    }
    assert_eq!(steps(&app), before + 2, "one undo step for the tick");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let says = inspector_says(&tree);
    assert!(says.iter().any(|s| s == "Colour"), "{says:?}");
    opacity_halfway(&mut app, &ctx);
    for id in both {
        let o = a(&app, id).opacity;
        assert!((o - 0.5).abs() < 0.05, "{id:?}'s opacity: {o}");
    }
    assert_eq!(steps(&app), before + 3, "one undo step for the opacity");
    click_page(&mut app, &ctx, mid(TEXT), true);
    let says = inspector_says(&settled_at(&mut app, &ctx, 1400.0));
    assert!(says.iter().any(|s| s == "Opacity"), "{says:?}");
    let colour = says.iter().any(|s| s == "Colour");
    assert!(!colour, "with a text box: {says:?}");
}

/// The inspector's Opacity box (not its slider, which has its name too) in `tree`: what it
/// shows, and its middle.
fn opacity_box(tree: &egui::accesskit::TreeUpdate) -> (String, egui::Pos2) {
    let (_, n) = (tree.nodes.iter())
        .find(|(_, n)| {
            let boxed = n.role() != egui::Role::Slider && n.value().is_some();
            n.label() == Some("Opacity") && boxed
        })
        .expect("no Opacity box");
    let b = n.bounds().expect("not placed");
    let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    (n.value().unwrap_or_default().to_string(), at)
}

/// Several comments whose colours or opacities differ (the stage 4 audit's A2.16): Colour
/// shows them side by side, saying it is mixed, and Opacity shows no number; the first
/// one's opacity typed, or its colour picked, gives it to them all, one undo step each. A
/// shape with only a fill takes the colour as its fill, with no outline added (Q2 B).
#[test]
fn mixed_looks_are_shown_so_and_the_first_one_s_is_given_to_all() {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let (yellow, red, blue) = ([1.0, 0.85, 0.2], [1.0, 0.0, 0.0], [0.2, 0.4, 0.9]);
    let note = pdf.add_note(0, NOTE, yellow, "Walrus note", "Tester");
    let note = note.unwrap();
    let look = ShapeLook::default();
    let rect = pdf.add_shape_annotation(0, Shape::Rect, RECT, Some(red), &look, "Tester");
    let rect = rect.unwrap();
    let half = pdf.set_annotation(rect, Some(red), 0.5, "Seal box");
    half.unwrap();
    // A rectangle with a fill and no outline, where the other tests' locked one is.
    let filled = ShapeLook {
        fill: Some(blue),
        ..look
    };
    let fill = pdf.add_shape_annotation(0, Shape::Rect, LOCKED, None, &filled, "Tester");
    let fill = fill.unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    settle(&mut app, &ctx);
    let a = |app: &App, id| app.tabs[0].pdf.annotation(id).unwrap();
    let first = a(&app, note).color;

    // The note and the rectangle: opaque and half, yellow and red.
    note_and(&mut app, &ctx, &[mid(RECT)]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let (shown, at) = opacity_box(&tree);
    assert_eq!(shown, "", "an opacity for both");
    let mixed = node(&tree, "Colour (mixed)");
    assert!(mixed.is_some(), "the colour not mixed");
    let before = steps(&app);
    let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
    let typed = egui::Event::Text("100".into());
    for e in [
        egui::Event::PointerMoved(at),
        press(at, true),
        press(at, false),
        key_with(Key::A, ctrl),
        typed,
        key_with(Key::Enter, none),
    ] {
        window(&mut app, &ctx, 1400.0, vec![e]);
    }
    settle(&mut app, &ctx);
    settled_at(&mut app, &ctx, 1400.0);
    for id in [note, rect] {
        let o = a(&app, id).opacity;
        assert!((o - 1.0).abs() < 1e-3, "{id:?}'s opacity: {o}");
    }
    assert_eq!(steps(&app), before + 1, "one undo step for the opacity");
    click_named(&mut app, &ctx, "Colour (mixed)");
    settle(&mut app, &ctx);
    click_named(&mut app, &ctx, "Colour 1 of 2 in the comments");
    settle(&mut app, &ctx);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(a(&app, rect).color, first, "not the note's colour");
    assert_eq!(steps(&app), before + 2, "one undo step for the colour");
    assert!(node(&tree, "Colour").is_some(), "still mixed");

    // The note and the rectangle with only a fill: its fill takes the colour.
    key(&mut app, &ctx, Key::Escape, none);
    note_and(&mut app, &ctx, &[mid(LOCKED)]);
    assert_eq!(heading(&app), "2 comments");
    click_named(&mut app, &ctx, "Colour (mixed)");
    settle(&mut app, &ctx);
    click_named(&mut app, &ctx, "Colour 1 of 2 in the comments");
    settle(&mut app, &ctx);
    settled_at(&mut app, &ctx, 1400.0);
    let f = a(&app, fill);
    assert_eq!(f.color, None, "an outline added");
    assert_eq!(f.shape.and_then(|s| s.fill), first, "not filled with it");
    assert_eq!(steps(&app), before + 3, "one undo step for the fill");
}

/// The Comments view shows the card of each comment selected on the page as selected.
#[test]
fn the_comments_view_shows_each_selected_card() {
    let (ctx, mut app, _) = comments_tab();
    app.show_view(Side::Comments);
    settle(&mut app, &ctx);
    note_and(&mut app, &ctx, &[mid(MARK)]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let selected: Vec<String> = (cards(&tree).iter())
        .filter(|c| c.selected)
        .map(|c| c.says().to_string())
        .collect();
    assert_eq!(selected, ["Walrus note", "Puffin mark"]);
}
