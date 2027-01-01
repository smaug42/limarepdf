//! Turn a comment (#247): a rectangle's or ellipse's turn handle above its own box turns it
//! about its middle, with Shift to a whole number of 15° steps; turned, its handles resize it
//! along its own sides and a drag moves it turned, and a click in the empty corners of the
//! box round it goes through. Rotate ▾'s quarter turns and Alt with the arrows' 15° turn it,
//! a step to undo each. A text box turns by quarter turns: its handle snaps to them, Rotate
//! ▾ turns it, and Alt with the arrows is greyed, saying why; typed in, it keeps its turn.
//! Comments aren't flipped.

use super::align::{click_item, drag_with, listed};
use super::clipboard_pictures::double_click_at;
use super::paragraphs::type_in;
use super::turning::{apart, key, near, round_from, run, undo};
use super::*;
use crate::editor::Turn;
use limarepdf_core::{frame, Annot, AnnotKind, Flip, Shape, ShapeLook, TextStyle};

/// The comment's box (page points, y down): 200 by 100 about (300, 350).
const OWN: [f32; 4] = [200.0, 300.0, 400.0, 400.0];
const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// A tab of a blank Letter page with the arrow on and, selected, the comment `make` puts on
/// it; its id.
pub(super) fn comment_tab(
    make: impl FnOnce(&mut Pdf) -> (u32, u16),
) -> (egui::Context, App, (u32, u16)) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let id = make(&mut pdf);
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    app.tabs[0].ed.selection = Selection::one_annot(0, id);
    settle(&mut app, &ctx);
    (ctx, app, id)
}

/// [`comment_tab`] with a red rectangle or ellipse in [`OWN`], turned `turn` degrees.
pub(super) fn shape_tab(shape: Shape, turn: f32) -> (egui::Context, App, (u32, u16)) {
    comment_tab(|pdf| {
        let red = Some([1.0, 0.0, 0.0]);
        let look = ShapeLook::default();
        let id = pdf.add_shape_annotation(0, shape, OWN, red, &look, "Tester");
        let id = id.unwrap();
        if turn != 0.0 {
            pdf.rotate_annotation(0, id, turn).unwrap();
        }
        id
    })
}

/// Comment `id` as it is listed now.
fn listed_now(app: &App, id: (u32, u16)) -> Annot {
    app.tabs[0].pdf.annotation(id).unwrap()
}

/// Where comment `id`'s turn handle is: 22 pixels above its own box's top middle, turned
/// with it.
pub(super) fn knob(app: &mut App, ctx: &egui::Context, id: (u32, u16)) -> (f32, f32) {
    let (_, k) = page_on_screen(app, ctx);
    let a = listed_now(app, id);
    let c = frame::middle(a.frame);
    frame::turned((c.0, a.frame[1] - 22.0 / k), c, a.turn)
}

/// The undo steps the tab has.
fn steps(app: &App) -> usize {
    app.tabs[0].history().1
}

/// A rectangle's turn handle above its box turns it about its middle, its size kept, still a
/// rectangle, one undo step, still selected; with Shift to a whole number of 15° steps, from
/// the turn it has too, so one turned 30° goes back upright, its box as it was.
#[test]
fn the_turn_handle_turns_a_rectangle_about_its_middle_shift_by_15() {
    let (ctx, mut app, id) = shape_tab(Shape::Rect, 0.0);
    let c = frame::middle(OWN);
    let before = steps(&app);
    let from = knob(&mut app, &ctx, id);
    drag_with(&mut app, &ctx, from, round_from(c, 80.0, 30.0), NONE);
    let a = listed_now(&app, id);
    assert_eq!(a.kind, AnnotKind::Square, "no longer a rectangle");
    assert!((a.turn - 30.0).abs() < 0.5, "{}", a.turn);
    assert!(near(a.frame, OWN, 0.5), "{:?}", a.frame);
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(
        app.tabs[0].ed.selection.annot(),
        Some((0, id)),
        "not selected"
    );
    undo(&mut app, &ctx);
    assert_eq!(listed_now(&app, id).turn, 0.0);

    let shift = egui::Modifiers::SHIFT;
    drag_with(&mut app, &ctx, from, round_from(c, 80.0, 37.0), shift);
    let a = listed_now(&app, id);
    assert!((a.turn - 30.0).abs() < 0.05, "{}", a.turn);
    assert!(near(a.frame, OWN, 0.05), "{:?}", a.frame);
    // From 30°, 26° back with Shift is upright again, not 4°.
    let from = knob(&mut app, &ctx, id);
    drag_with(&mut app, &ctx, from, round_from(c, 80.0, 4.0), shift);
    let a = listed_now(&app, id);
    assert_eq!(a.turn, 0.0);
    assert!(near(a.bbox, OWN, 0.05), "{:?}", a.bbox);
}

/// A turned rectangle's or ellipse's right handle dragged 50 points out along its own across
/// makes it 50 points wider, still 100 high, turned 30°, its left side where it was on the
/// page; one undo step.
#[test]
fn a_turned_shape_resizes_along_its_own_sides() {
    for shape in [Shape::Rect, Shape::Ellipse] {
        let (ctx, mut app, id) = shape_tab(shape, 30.0);
        let c = frame::middle(OWN);
        let (right, left) = (
            frame::turned((400.0, 350.0), c, 30.0),
            frame::turned((200.0, 350.0), c, 30.0),
        );
        let out = frame::turned((450.0, 350.0), c, 30.0);
        let before = steps(&app);
        drag_with(&mut app, &ctx, right, out, NONE);
        let a = listed_now(&app, id);
        assert!((a.turn - 30.0).abs() < 0.05, "{shape:?}: {}", a.turn);
        let (f, turn) = (a.frame, a.turn);
        let (w, h) = (f[2] - f[0], f[3] - f[1]);
        let sized = (w - 250.0).abs() < 0.5 && (h - 100.0).abs() < 0.5;
        assert!(sized, "{shape:?}: {f:?}");
        let now = frame::turned((f[0], (f[1] + f[3]) / 2.0), frame::middle(f), turn);
        assert!(apart(now, left) < 0.5, "{shape:?}: {now:?} {left:?}");
        assert_eq!(steps(&app), before + 1, "{shape:?}: one undo step");
    }
}

/// A turned rectangle dragged from inside moves turned, as far as the pointer; a click in the
/// box round it, outside it, selects nothing; one on it selects it.
#[test]
fn a_turned_rectangle_moves_turned_and_its_empty_corner_goes_through() {
    let (ctx, mut app, id) = shape_tab(Shape::Rect, 30.0);
    let c = frame::middle(OWN);
    drag_with(&mut app, &ctx, c, (c.0 + 50.0, c.1 + 20.0), NONE);
    let a = listed_now(&app, id);
    assert!((a.turn - 30.0).abs() < 0.05, "{}", a.turn);
    let want = [250.0, 320.0, 450.0, 420.0];
    assert!(near(a.frame, want, 0.05), "{:?}", a.frame);

    let corner = (a.bbox[0] + 6.0, a.bbox[1] + 6.0);
    assert!(!frame::contains(a.frame, a.turn, corner, 0.0));
    click_page(&mut app, &ctx, corner, false);
    assert_eq!(
        app.tabs[0].ed.selection.annot(),
        None,
        "selected from its corner"
    );
    click_page(&mut app, &ctx, frame::middle(a.frame), false);
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, id)));
}

/// Rotate clockwise 90° turns an ellipse a quarter about its middle, upright and tall, one
/// undo step, still selected; Alt with → turns it 15° clockwise and with ← 15° back, a step
/// each.
#[test]
fn rotate_and_alt_with_the_arrows_turn_an_ellipse() {
    let (ctx, mut app, id) = shape_tab(Shape::Ellipse, 0.0);
    let before = steps(&app);
    run(&mut app, &ctx, Act::Turn(Turn::Clockwise));
    let a = listed_now(&app, id);
    assert_eq!((a.kind, a.turn), (AnnotKind::Circle, 0.0));
    let tall = [250.0, 250.0, 350.0, 450.0];
    assert!(near(a.bbox, tall, 0.05), "{:?}", a.bbox);
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(
        app.tabs[0].ed.selection.annot(),
        Some((0, id)),
        "not selected"
    );

    let alt = egui::Modifiers::ALT;
    let turned = |app: &App, deg: f32| (listed_now(app, id).turn - deg).abs() < 0.05;
    key(&mut app, &ctx, Key::ArrowRight, alt);
    assert!(turned(&app, 15.0), "{}", listed_now(&app, id).turn);
    assert!(near(listed_now(&app, id).frame, tall, 0.05));
    key(&mut app, &ctx, Key::ArrowLeft, alt);
    key(&mut app, &ctx, Key::ArrowLeft, alt);
    assert!(turned(&app, 345.0), "{}", listed_now(&app, id).turn);
    assert_eq!(steps(&app), before + 4);
}

/// Edit > Arrange's Rotate ▾ has its quarter turns for a selected rectangle, and one turns
/// it; its flips are greyed, saying comments aren't flipped.
#[test]
fn rotate_in_the_band_turns_a_comment_its_flips_greyed() {
    let (ctx, mut app, id) = shape_tab(Shape::Rect, 0.0);
    click_named(&mut app, &ctx, "Rotate");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Rotate clockwise 90°", "Rotate counter-clockwise 90°"] {
        assert!(listed(&tree, name), "no {name}");
    }
    click_item(&mut app, &ctx, "Rotate clockwise 90°");
    let a = listed_now(&app, id);
    let tall = [250.0, 250.0, 350.0, 450.0];
    assert!(near(a.bbox, tall, 0.05), "{:?}", a.bbox);
    let c = app.state(&ctx);
    for how in [Flip::Horizontal, Flip::Vertical] {
        let flip = actions::get(Act::Flip(how));
        assert!(!(flip.enabled)(&c), "{how:?} offered");
        assert_eq!(actions::why_not(&c, flip), "Comments can't be flipped.");
    }
}

/// A text box turns by quarter turns: Rotate clockwise 90° turns it, one undo step; its turn
/// handle snaps to quarter turns, a third of one leaving it as it was; Alt with the arrows is
/// greyed, saying why, and its keys turn nothing.
#[test]
fn a_text_box_turns_by_quarter_turns() {
    let (ctx, mut app, id) = comment_tab(|pdf| {
        let style = TextStyle::default();
        let r = [200.0, 330.0, 400.0, 370.0];
        pdf.add_text_box(0, r, "Walrus", &style, "Tester").unwrap()
    });
    let before = steps(&app);
    run(&mut app, &ctx, Act::Turn(Turn::Clockwise));
    let a = listed_now(&app, id);
    assert!((a.turn - 90.0).abs() < 0.05, "{}", a.turn);
    let tall = [280.0, 250.0, 320.0, 450.0];
    assert!(near(a.bbox, tall, 0.05), "{:?}", a.bbox);
    assert_eq!(steps(&app), before + 1, "one undo step");

    let c = frame::middle(a.bbox);
    let from = knob(&mut app, &ctx, id);
    let r = apart(from, c);
    // Its handle points right, at 90°; dragged to 120°, it stays.
    drag_with(&mut app, &ctx, from, round_from(c, r, 120.0), NONE);
    assert!((listed_now(&app, id).turn - 90.0).abs() < 0.05);
    assert_eq!(steps(&app), before + 1, "a turn of nothing made a step");
    drag_with(&mut app, &ctx, from, round_from(c, r, 170.0), NONE);
    assert!((listed_now(&app, id).turn - 180.0).abs() < 0.05);
    assert_eq!(steps(&app), before + 2);

    let state = app.state(&ctx);
    for how in [Turn::StepClockwise, Turn::StepCounterClockwise] {
        let step = actions::get(Act::Turn(how));
        assert!(!(step.enabled)(&state), "{how:?} offered");
        let why = actions::why_not(&state, step);
        assert!(
            why.starts_with("A text box turns by quarter turns"),
            "{why}"
        );
    }
    let quarter = actions::get(Act::Turn(Turn::Clockwise));
    assert!((quarter.enabled)(&state));
    key(&mut app, &ctx, Key::ArrowRight, egui::Modifiers::ALT);
    assert!((listed_now(&app, id).turn - 180.0).abs() < 0.05);
    assert_eq!(steps(&app), before + 2, "Alt with → turned it");
}

/// A text box turned a quarter, double-clicked and typed in, keeps its turn and its box, the
/// typing one step to undo.
#[test]
fn a_turned_text_box_typed_in_keeps_its_turn() {
    let (ctx, mut app, id) = comment_tab(|pdf| {
        let r = [200.0, 330.0, 400.0, 370.0];
        let style = TextStyle::default();
        pdf.add_text_box(0, r, "Walrus", &style, "Tester").unwrap()
    });
    run(&mut app, &ctx, Act::Turn(Turn::Clockwise));
    let turned = listed_now(&app, id);
    let before = steps(&app);
    app.act(&ctx, Act::Tool(Tool::Read));
    double_click_at(&mut app, &ctx, frame::middle(turned.bbox));
    assert!(app.tabs[0].ed.writing.is_some(), "not open for typing");
    type_in(&mut app, &ctx, " and seal");
    key(&mut app, &ctx, Key::Escape, NONE);
    let a = listed_now(&app, id);
    assert!(a.contents.contains("seal"), "{:?}", a.contents);
    assert!((a.turn - 90.0).abs() < 0.05, "{}", a.turn);
    assert!(near(a.bbox, turned.bbox, 0.05), "{:?}", a.bbox);
    assert_eq!(steps(&app), before + 1, "one undo step");
}
