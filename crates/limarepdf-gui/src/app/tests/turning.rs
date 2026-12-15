//! Turn an object (#238): a picture's turn handle above its own box turns it about its
//! middle, with Shift to a whole number of 15° steps from the turn it has; a turned
//! picture's handles resize it along its own sides, the opposite side staying where it is,
//! and a drag moves it turned, snapping by the box round it; a click in the empty corners of
//! that box goes through to what is behind; a drawing still turns by its own handle.

use super::align::drag_with;
use super::*;
use limarepdf_core::render::{self, Bitmap, ImageFormat};
use limarepdf_core::{frame, ObjectKind, PathStyle, Shape};

/// The picture's own box (page points, y down): 200 by 100 about (300, 350).
const OWN: [f32; 4] = [200.0, 300.0, 400.0, 400.0];
/// The grey box behind it, larger than the box round the picture however it turns.
const BEHIND: [f32; 4] = [100.0, 200.0, 500.0, 500.0];
const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// A tab of a Letter page with the grey box [`BEHIND`] and over it a green picture in
/// [`OWN`] turned `turn` degrees, with the arrow; the picture's and the box's places among
/// the page's objects.
fn picture_tab(turn: f32) -> (egui::Context, App, usize, usize) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let grey = PathStyle {
        fill: Some([0.6; 3]),
        stroke: None,
        line_width: 1.0,
    };
    pdf.add_shape(0, Shape::Rect, BEHIND, &grey).unwrap();
    let green = Bitmap {
        width: 2,
        height: 2,
        rgba: [0, 160, 0, 255].repeat(4),
    };
    let png = render::encode(&green, ImageFormat::Png, 72.0).unwrap();
    pdf.add_image(0, OWN, &png).unwrap();
    let find = |pdf: &Pdf, k| {
        let objs = pdf.page_objects(0).unwrap();
        objs.iter().position(|o| o.kind == k).unwrap()
    };
    if turn != 0.0 {
        let picture = find(&pdf, ObjectKind::Image);
        pdf.set_object_frames(0, &[(picture, OWN, turn)]).unwrap();
    }
    let (picture, shape) = (find(&pdf, ObjectKind::Image), find(&pdf, ObjectKind::Path));
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    settle(&mut app, &ctx);
    (ctx, app, picture, shape)
}

/// The picture's own box and turn now.
fn own(app: &App, picture: usize) -> ([f32; 4], f32) {
    let o = &app.tabs[0].pdf.page_objects(0).unwrap()[picture];
    (o.frame, o.turn)
}

/// Whether two boxes are the same, within `tol` points.
fn near(a: [f32; 4], b: [f32; 4], tol: f32) -> bool {
    a.iter().zip(&b).all(|(p, q)| (p - q).abs() < tol)
}

/// How far apart two points are.
fn apart(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The point `r` points from `c`, `deg` degrees clockwise from straight up.
fn round_from(c: (f32, f32), r: f32, deg: f32) -> (f32, f32) {
    frame::turned((c.0, c.1 - r), c, deg)
}

/// Where the picture's turn handle is: 22 pixels above its own box's top middle, turned
/// with it.
fn knob(app: &mut App, ctx: &egui::Context, picture: usize) -> (f32, f32) {
    let (_, k) = page_on_screen(app, ctx);
    let (f, turn) = own(app, picture);
    let c = frame::middle(f);
    frame::turned((c.0, f[1] - 22.0 / k), c, turn)
}

/// Undo, then let the window carry it out.
fn undo(app: &mut App, ctx: &egui::Context) {
    app.act(ctx, Act::Undo);
    settle(app, ctx);
}

/// The turn handle above the picture turns it about its middle, its size kept, one undo
/// step, still selected; with Shift it turns to a whole number of 15° steps, from the turn it
/// has too, so a picture turned 30° goes back upright.
#[test]
fn the_turn_handle_turns_a_picture_about_its_middle_shift_by_15() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    select(&mut app, &ctx, &[picture]);
    let c = frame::middle(OWN);
    let steps = app.tabs[0].history().1;
    let from = knob(&mut app, &ctx, picture);
    drag_with(&mut app, &ctx, from, round_from(c, 80.0, 30.0), NONE);
    let (f, turn) = own(&app, picture);
    assert!((turn - 30.0).abs() < 0.5, "{turn}");
    assert!(near(f, OWN, 0.5), "{f:?}");
    assert_eq!(app.tabs[0].history().1, steps + 1, "one undo step");
    assert_eq!(held(&app), Some((0, vec![picture])), "still selected");
    undo(&mut app, &ctx);
    assert_eq!(own(&app, picture).1, 0.0);

    select(&mut app, &ctx, &[picture]);
    let shift = egui::Modifiers::SHIFT;
    drag_with(&mut app, &ctx, from, round_from(c, 80.0, 37.0), shift);
    let (f, turn) = own(&app, picture);
    assert!((turn - 30.0).abs() < 0.05, "{turn}");
    assert!(near(f, OWN, 0.05), "{f:?}");
    // From 30°, 26° back with Shift is upright again, not 4°.
    let from = knob(&mut app, &ctx, picture);
    drag_with(&mut app, &ctx, from, round_from(c, 80.0, 4.0), shift);
    let o = &app.tabs[0].pdf.page_objects(0).unwrap()[picture];
    assert_eq!(o.turn, 0.0);
    assert!(near(o.bbox, OWN, 0.05), "{:?}", o.bbox);
}

/// A turned picture's right handle dragged 50 points out along its own across makes it 50
/// points wider, still a 100-point-high rectangle turned 30°, its left side where it was on
/// the page; one undo step.
#[test]
fn a_turned_picture_resizes_along_its_own_sides() {
    let (ctx, mut app, picture, _) = picture_tab(30.0);
    select(&mut app, &ctx, &[picture]);
    let c = frame::middle(OWN);
    let (right, left) = (
        frame::turned((400.0, 350.0), c, 30.0),
        frame::turned((200.0, 350.0), c, 30.0),
    );
    let out = frame::turned((450.0, 350.0), c, 30.0);
    let steps = app.tabs[0].history().1;
    drag_with(&mut app, &ctx, right, out, NONE);
    let (f, turn) = own(&app, picture);
    assert!((turn - 30.0).abs() < 0.05, "{turn}");
    let (w, h) = (f[2] - f[0], f[3] - f[1]);
    assert!((w - 250.0).abs() < 0.5 && (h - 100.0).abs() < 0.5, "{f:?}");
    let now = frame::turned((f[0], (f[1] + f[3]) / 2.0), frame::middle(f), turn);
    assert!(apart(now, left) < 0.5, "{now:?} {left:?}");
    assert_eq!(app.tabs[0].history().1, steps + 1, "one undo step");
}

/// A turned picture dragged moves turned, snapping by the box round it: let go with that
/// box's left edge two points from the grey box's, it snaps onto it.
#[test]
fn a_turned_picture_moves_turned_snapping_by_the_box_round_it() {
    let (ctx, mut app, picture, _) = picture_tab(30.0);
    select(&mut app, &ctx, &[picture]);
    let round = boxes(&app, 0)[picture];
    let dx = BEHIND[0] + 2.0 - round[0];
    drag_with(&mut app, &ctx, (300.0, 350.0), (300.0 + dx, 350.0), NONE);
    let (f, turn) = own(&app, picture);
    assert!((turn - 30.0).abs() < 0.05, "{turn}");
    let moved = BEHIND[0] - round[0];
    let want = [OWN[0] + moved, OWN[1], OWN[2] + moved, OWN[3]];
    assert!(near(f, want, 0.05), "{f:?} {want:?}");
    assert!((boxes(&app, 0)[picture][0] - BEHIND[0]).abs() < 0.05);
}

/// A click in the box round a turned picture, outside the picture, selects the grey box
/// behind it; a click on the picture selects it.
#[test]
fn a_click_in_a_turned_pictures_empty_corner_goes_through() {
    let (ctx, mut app, picture, shape) = picture_tab(30.0);
    let round = boxes(&app, 0)[picture];
    let corner = (round[0] + 6.0, round[1] + 6.0);
    assert!(!frame::contains(OWN, 30.0, corner, 0.0));
    click_page(&mut app, &ctx, corner, false);
    assert_eq!(held(&app), Some((0, vec![shape])));
    click_page(&mut app, &ctx, frame::middle(OWN), false);
    assert_eq!(held(&app), Some((0, vec![picture])));
}

/// A drawing turns by its own handle above its box as it did: a level stroke turned a
/// quarter stands upright about its middle.
#[test]
fn a_drawing_still_turns_by_its_handle() {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let stroke = vec![(100.0, 200.0), (300.0, 200.0)];
    let id = pdf.add_ink(0, &[stroke], [0.0, 0.0, 1.0], 2.0, "").unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    settle(&mut app, &ctx);
    app.tabs[0].ed.selection = Selection::Annot { page: 0, id };
    let bbox = |app: &App| {
        let annots = app.tabs[0].pdf.page_annotations(0).unwrap();
        annots.into_iter().find(|a| a.id == id).unwrap().bbox
    };
    let b = bbox(&app);
    let (_, k) = page_on_screen(&mut app, &ctx);
    let c = frame::middle(b);
    let handle = (c.0, b[1] - 22.0 / k);
    drag_with(&mut app, &ctx, handle, round_from(c, 80.0, 90.0), NONE);
    let b = bbox(&app);
    assert!(b[3] - b[1] > 190.0 && b[2] - b[0] < 20.0, "{b:?}");
    assert!(apart(frame::middle(b), c) < 1.0, "{b:?}");
}
