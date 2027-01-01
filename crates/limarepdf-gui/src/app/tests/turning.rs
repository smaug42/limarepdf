//! Turn an object (#238): a picture's turn handle above its own box turns it about its
//! middle, with Shift to a whole number of 15° steps from the turn it has; a turned
//! picture's handles resize it along its own sides, the opposite side staying where it is,
//! and a drag moves it turned, snapping by the box round it; a click in the empty corners of
//! that box goes through to what is behind; a drawing still turns by its own handle.
//! Rotate ▾'s quarter turns (in the band, the right-click menu and the search) and Alt with
//! the arrows' 15° turn each object selected about its own middle, one undo step each; the
//! inspector's Rotation turns one, its X, Y, Width and Height as if it weren't turned. A
//! line of text turned is still edited with a double-click.

use super::align::{click_item, drag_with, listed};
use super::*;
use crate::editor::Turn;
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
pub(super) fn picture_tab(turn: f32) -> (egui::Context, App, usize, usize) {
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
pub(super) fn near(a: [f32; 4], b: [f32; 4], tol: f32) -> bool {
    a.iter().zip(&b).all(|(p, q)| (p - q).abs() < tol)
}

/// How far apart two points are.
pub(super) fn apart(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The point `r` points from `c`, `deg` degrees clockwise from straight up.
pub(super) fn round_from(c: (f32, f32), r: f32, deg: f32) -> (f32, f32) {
    frame::turned((c.0, c.1 - r), c, deg)
}

/// Where the picture's turn handle is: 22 pixels above its own box's top middle, turned
/// with it.
pub(super) fn knob(app: &mut App, ctx: &egui::Context, picture: usize) -> (f32, f32) {
    let (_, k) = page_on_screen(app, ctx);
    let (f, turn) = own(app, picture);
    let c = frame::middle(f);
    frame::turned((c.0, f[1] - 22.0 / k), c, turn)
}

/// Undo, then let the window carry it out.
pub(super) fn undo(app: &mut App, ctx: &egui::Context) {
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
    app.tabs[0].ed.selection = Selection::one_annot(0, id);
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

/// Run command `act`, then let the window carry it out.
pub(super) fn run(app: &mut App, ctx: &egui::Context, act: Act) {
    app.act(ctx, act);
    settle(app, ctx);
}

/// Press `key` with `modifiers` in the window, then let it carry the command out.
pub(super) fn key(app: &mut App, ctx: &egui::Context, key: Key, modifiers: egui::Modifiers) {
    window(app, ctx, 1400.0, vec![key_with(key, modifiers)]);
    settle(app, ctx);
}

/// Rotate clockwise 90° turns each object selected a quarter about its own middle, the
/// picture and the grey box behind it alike, in one undo step, both still selected; Rotate
/// counter-clockwise 90° turns them back (#238's Q2).
#[test]
fn rotate_turns_each_object_about_its_own_middle_in_one_step() {
    let (ctx, mut app, picture, shape) = picture_tab(0.0);
    select(&mut app, &ctx, &[picture, shape]);
    let steps = app.tabs[0].history().1;
    run(&mut app, &ctx, Act::Turn(Turn::Clockwise));
    let now = boxes(&app, 0);
    let (tall, turned_box) = ([250.0, 250.0, 350.0, 450.0], [150.0, 150.0, 450.0, 550.0]);
    assert!(near(now[picture], tall, 0.05), "{:?}", now[picture]);
    assert!(near(now[shape], turned_box, 0.05), "{:?}", now[shape]);
    assert_eq!(own(&app, picture).1, 90.0);
    assert_eq!(app.tabs[0].history().1, steps + 1, "one undo step");
    let both = Some((0, vec![picture, shape]));
    assert_eq!(held(&app), both, "still selected");
    run(&mut app, &ctx, Act::Turn(Turn::CounterClockwise));
    let now = boxes(&app, 0);
    assert!(near(now[picture], OWN, 0.05), "{now:?}");
    assert!(near(now[shape], BEHIND, 0.05), "{now:?}");
}

/// Edit > Arrange's Rotate ▾ lists the two quarter turns, and one clicked turns the picture;
/// the selected objects' right-click menu has them as Rotate, after Order, the floating bar
/// not; the command search finds them.
#[test]
fn rotate_is_in_the_band_the_right_click_menu_and_the_search() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    select(&mut app, &ctx, &[picture]);
    click_named(&mut app, &ctx, "Rotate");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Rotate clockwise 90°", "Rotate counter-clockwise 90°"] {
        assert!(listed(&tree, name), "no {name}");
    }
    click_item(&mut app, &ctx, "Rotate clockwise 90°");
    assert!(!egui::Popup::is_any_open(&ctx), "the menu stayed open");
    assert_eq!(own(&app, picture).1, 90.0);

    let groups = actions::context_items(&app.tabs[0].ed.selection);
    let at = |g: &[Act]| groups.iter().position(|h| *h == g);
    let order = at(&actions::ORDER).expect("no Order");
    assert_eq!(at(&actions::ROTATE), Some(order + 1), "not after Order");
    // The floating bar keeps to Order's two, as PowerPoint's and Google Slides' bars do.
    let bar = actions::toolbar_items(&app.tabs[0].ed.selection, &app.state(&ctx));
    let turns = (bar.iter().flatten()).any(|a| matches!(a.act, Act::Turn(_)));
    assert!(!turns, "Rotate is on the floating bar");

    let first = |q| actions::palette_matches(q).first().map(|a| a.act);
    let right = Act::Turn(Turn::Clockwise);
    assert_eq!(first("rotate clockwise 90"), Some(right));
    let left = Act::Turn(Turn::CounterClockwise);
    assert_eq!(first("rotate counter-clockwise 90"), Some(left));
}

/// Alt with → turns the picture 15° clockwise and with ← 15° back, PowerPoint's keys, a
/// step to undo each; with Shift as well, the pages' move, it doesn't turn.
#[test]
fn alt_and_the_arrows_turn_by_15() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    select(&mut app, &ctx, &[picture]);
    let (alt, steps) = (egui::Modifiers::ALT, app.tabs[0].history().1);
    let turned = |app: &App, deg: f32| (own(app, picture).1 - deg).abs() < 0.05;
    key(&mut app, &ctx, Key::ArrowRight, alt);
    assert!(turned(&app, 15.0), "{}", own(&app, picture).1);
    key(&mut app, &ctx, Key::ArrowLeft, alt);
    key(&mut app, &ctx, Key::ArrowLeft, alt);
    assert!(turned(&app, 345.0), "{}", own(&app, picture).1);
    assert_eq!(app.tabs[0].history().1, steps + 3);
    let alt_shift = alt | egui::Modifiers::SHIFT;
    key(&mut app, &ctx, Key::ArrowRight, alt_shift);
    assert!(turned(&app, 345.0), "{}", own(&app, picture).1);
    assert_eq!(app.tabs[0].history().1, steps + 3);
}

/// The number box called `name` in `tree`, as a number: its text up to its unit.
fn shown(tree: &egui::accesskit::TreeUpdate, name: &str) -> f32 {
    let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
    let text = n.and_then(|(_, n)| n.value()).unwrap_or_default();
    let number: String = (text.chars())
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))
        .collect();
    let n = number.parse();
    n.unwrap_or_else(|_| panic!("{name} shows {text:?}"))
}

/// Type `value` into the number box called `name`, then let the window carry it out.
fn set(app: &mut App, ctx: &egui::Context, name: &str, value: &str) {
    click_named(app, ctx, name);
    let all = key_with(Key::A, egui::Modifiers::COMMAND);
    window(app, ctx, 1400.0, vec![all]);
    window(app, ctx, 1400.0, vec![egui::Event::Text(value.into())]);
    window(app, ctx, 1400.0, vec![key_with(Key::Enter, NONE)]);
    settle(app, ctx);
}

/// The inspector's Position and size shows a turned picture's X, Y, Width and Height as if
/// it weren't turned, as Word and PowerPoint do, and its Rotation. A Rotation typed turns it
/// about its middle, leaving those; a Width typed makes it wider along its own sides, still
/// turned.
#[test]
fn the_inspector_has_rotation_and_the_size_as_if_not_turned() {
    let (ctx, mut app, picture, _) = picture_tab(30.0);
    select(&mut app, &ctx, &[picture]);
    app.open_inspector();
    settle(&mut app, &ctx);
    click_named(&mut app, &ctx, "Position and size");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let at = [
        ("X", 200.0),
        ("Y", 300.0),
        ("Width", 200.0),
        ("Height", 100.0),
    ];
    for (name, v) in at.into_iter().chain([("Rotation", 30.0)]) {
        assert!((shown(&tree, name) - v).abs() < 0.05, "{name}");
    }
    set(&mut app, &ctx, "Rotation", "45");
    let (f, turn) = own(&app, picture);
    assert!((turn - 45.0).abs() < 0.05, "{turn}");
    assert!(near(f, OWN, 0.05), "{f:?}");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for (name, v) in at {
        let now = shown(&tree, name);
        assert!((now - v).abs() < 0.05, "{name} is {now} after the turn");
    }
    set(&mut app, &ctx, "Width", "250");
    let (f, turn) = own(&app, picture);
    assert!((turn - 45.0).abs() < 0.05, "{turn}");
    assert!(near(f, [200.0, 300.0, 450.0, 400.0], 0.05), "{f:?}");
}

/// A line of text turned 30° is still page text: a double-click on a word edits it (in a
/// plain box, as #227 edits a tilted line), and typed over and kept with Enter, it reads the
/// new words, still turned 30° from where its line started, in one undo step.
#[test]
fn a_turned_line_is_still_edited_with_a_double_click() {
    use super::ocr_correct::{double_click, editing, line, opened, steps};
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let (font, black) = (FontChoice::default(), [0.0; 3]);
    let (text, at) = ("Turned walrus", (100.0, 300.0));
    pdf.add_text(0, at, text, font, 24.0, black).unwrap();
    let o = pdf.page_objects(0).unwrap().remove(0);
    pdf.set_object_frames(0, &[(o.id, o.frame, 30.0)]).unwrap();
    let ctx = egui::Context::default();
    let mut app = opened(&ctx, pdf, false);
    let ty = Typist::new(&ctx);
    let o = line(&app, "Turned walrus");
    assert!((o.turn - 30.0).abs() < 0.05, "{}", o.turn);
    let before = steps(&app);
    double_click(&mut app, &ty, super::turned_lines::on_word(&o, 1));
    let tree = ty.pause(&mut app);
    assert_eq!(editing(&tree).as_deref(), Some("Turned walrus"));
    ty.text(&mut app, "seal");
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(app.tabs[0].ed.typing_id(), None, "still open");
    let now = line(&app, "Turned seal");
    assert!((now.turn - 30.0).abs() < 0.05, "{}", now.turn);
    let (a, b) = (now.baseline.unwrap(), o.baseline.unwrap());
    assert!(apart(a, b) < 0.5, "{a:?}, not {b:?}");
    assert_eq!(steps(&app), before + 1, "not one step");
}
