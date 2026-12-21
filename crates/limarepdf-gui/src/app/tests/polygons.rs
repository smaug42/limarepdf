//! #243: the Polygon, Cloud and Polyline tools, a click for each corner, with app.rs's
//! helpers.

use super::form_props::usable;
use super::minimal::place;
use super::ocr_correct::double_click;
use super::review::{blank, calm, test_ctx};
use super::*;
use egui::accesskit::TreeUpdate;
use limarepdf_core::{Annot, AnnotKind};

/// The comments on page 1 of the tab in front.
fn comments(app: &App) -> Vec<Annot> {
    app.tabs[app.active].pdf.page_annotations(0).unwrap()
}

/// An app with a tab of one blank page, the Review band showing and tool `tool` on, the
/// window settled.
fn with_tool(ty: &Typist, tool: Tool) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(ty.ctx, blank(1), None, None, false));
    app.band = Band::Review;
    choose(&mut app, ty.ctx, tool);
    ty.pause(&mut app);
    app
}

/// Draw's menu in the band, opened; the window then.
fn draw_menu(app: &mut App, ty: &Typist) -> TreeUpdate {
    let tree = ty.pause(app);
    ty.click(app, middle(&tree, "Draw options"));
    calm(app, ty)
}

/// Where page point `at` of page 1 is on screen.
fn on_page(app: &mut App, ty: &Typist, at: (f32, f32)) -> egui::Pos2 {
    let (min, k) = ty.page(app);
    min + egui::vec2(at.0, at.1) * k
}

/// A click at page point `at`, Shift held or not, then calm: the next click isn't a
/// double-click with it.
fn corner(app: &mut App, ty: &Typist, at: (f32, f32), shift: bool) {
    let p = on_page(app, ty, at);
    let held = match shift {
        true => egui::Modifiers::SHIFT,
        false => egui::Modifiers::NONE,
    };
    let with = |e| vec![egui::Event::ModifiersChanged(held), e];
    ty.frame(app, with(egui::Event::PointerMoved(p)));
    ty.frame(app, with(press(p, true)));
    ty.frame(app, with(press(p, false)));
    calm(app, ty);
}

/// A click at each of page points `at`, as [`corner`] clicks.
fn corners(app: &mut App, ty: &Typist, at: &[(f32, f32)]) {
    for &p in at {
        corner(app, ty, p, false);
    }
}

/// A press at page point `at` held still a second, let go, then calm.
fn held_press(app: &mut App, ty: &Typist, at: (f32, f32)) {
    let p = on_page(app, ty, at);
    ty.frame(app, vec![egui::Event::PointerMoved(p)]);
    ty.frame(app, vec![press(p, true)]);
    for _ in 0..20 {
        ty.frame(app, vec![]);
    }
    ty.frame(app, vec![press(p, false)]);
    calm(app, ty);
}

/// A drag from page point `from` to `to`, in steps, then calm.
fn drag(app: &mut App, ty: &Typist, from: (f32, f32), to: (f32, f32)) {
    let (a, b) = (on_page(app, ty, from), on_page(app, ty, to));
    ty.frame(app, vec![egui::Event::PointerMoved(a)]);
    ty.frame(app, vec![press(a, true)]);
    for i in 1..=6 {
        let p = a + (b - a) * (i as f32 / 6.0);
        ty.frame(app, vec![egui::Event::PointerMoved(p)]);
    }
    ty.frame(app, vec![press(b, false)]);
    calm(app, ty);
}

/// Press `key` alone, then calm.
fn tap_key(app: &mut App, ty: &Typist, key: Key) {
    ty.key(app, key, egui::Modifiers::NONE);
    calm(app, ty);
}

/// Whether points `a` are each within 2 points of `b`'s, in order.
fn near(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    let close = |(p, q): (&(f32, f32), &(f32, f32))| (p.0 - q.0).hypot(p.1 - q.1) <= 2.0;
    a.len() == b.len() && a.iter().zip(b).all(close)
}

/// The corners of the last comment on page 1, of kind `kind`.
fn last_points(app: &App, kind: AnnotKind) -> Vec<(f32, f32)> {
    let made = comments(app);
    let last = made.last().expect("nothing made");
    assert_eq!(last.kind, kind);
    last.paths[0].clone()
}

/// The Polygon tool, chosen from Draw's menu in the band, takes a click for each corner and
/// finishes three ways: a double-click (its last corner where it is), Enter, or a click on
/// the first corner (no corner added there). The new polygon is selected and the read tool
/// is back, as after a rectangle.
#[test]
fn a_polygon_takes_a_click_for_each_corner() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = with_tool(&ty, Tool::Read);
    let tree = draw_menu(&mut app, &ty);
    let polygon = actions::get(Act::Tool(Tool::Polygon)).label;
    let item = place(&tree, polygon).expect("Add a polygon in Draw's menu");
    ty.click(&mut app, item.center());
    assert_eq!(app.tabs[0].ed.tool, Tool::Polygon);

    let first = [(100.0, 100.0), (300.0, 100.0), (300.0, 300.0)];
    corners(&mut app, &ty, &first);
    assert!(comments(&app).is_empty(), "made before it was finished");
    assert!(app.tabs[0].ed.placing_corners());
    double_click(&mut app, &ty, (100.0, 300.0));
    let square = [first[0], first[1], first[2], (100.0, 300.0)];
    let made = last_points(&app, AnnotKind::Polygon);
    assert!(near(&made, &square), "{made:?}");
    assert!(!comments(&app)[0].cloud());
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);
    let new = comments(&app)[0].id;
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, new)));

    // Enter.
    app.act(&ctx, Act::Tool(Tool::Polygon));
    let three = [(100.0, 400.0), (300.0, 400.0), (200.0, 500.0)];
    corners(&mut app, &ty, &three);
    tap_key(&mut app, &ty, Key::Enter);
    let made = last_points(&app, AnnotKind::Polygon);
    assert!(near(&made, &three), "{made:?}");

    // A click on the first corner.
    app.act(&ctx, Act::Tool(Tool::Polygon));
    let three = [(400.0, 400.0), (500.0, 400.0), (450.0, 500.0)];
    corners(&mut app, &ty, &three);
    corner(&mut app, &ty, (401.0, 401.0), false);
    let made = last_points(&app, AnnotKind::Polygon);
    assert!(near(&made, &three), "{made:?}");
    assert_eq!(comments(&app).len(), 3);
    assert!(!app.tabs[0].ed.placing_corners());
}

/// Backspace takes back the last corner, even with a comment selected, which it leaves
/// alone; Esc drops the corners placed, the tool kept, and nothing is made.
#[test]
fn backspace_takes_back_a_corner_and_esc_drops_them() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = with_tool(&ty, Tool::Polyline);
    let (yellow, at) = ([1.0, 1.0, 0.0], (500.0, 700.0));
    let add = |pdf: &mut Pdf| pdf.add_note(0, at, yellow, "Walrus", "Tester").map(drop);
    assert!(app.tabs[0].edit(&ctx, add));
    let note = comments(&app)[0].id;
    let three = [(100.0, 100.0), (200.0, 150.0), (300.0, 100.0)];
    corners(&mut app, &ty, &three);
    app.tabs[0].ed.selection = Selection::Annot { page: 0, id: note };
    tap_key(&mut app, &ty, Key::Backspace);
    assert_eq!(comments(&app).len(), 1, "the note was deleted");
    tap_key(&mut app, &ty, Key::Enter);
    let made = last_points(&app, AnnotKind::PolyLine);
    assert!(near(&made, &three[..2]), "{made:?}");

    app.act(&ctx, Act::Tool(Tool::Polygon));
    corners(&mut app, &ty, &[(100.0, 300.0), (200.0, 300.0)]);
    tap_key(&mut app, &ty, Key::Escape);
    assert!(!app.tabs[0].ed.placing_corners(), "the corners kept");
    assert_eq!(app.tabs[0].ed.tool, Tool::Polygon);
    tap_key(&mut app, &ty, Key::Enter);
    assert_eq!(comments(&app).len(), 2, "made after Esc");
}

/// Shift keeps a side at steps of 45°, its length kept, as with the Line tool.
#[test]
fn shift_keeps_a_side_at_45_degrees() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = with_tool(&ty, Tool::Polyline);
    corner(&mut app, &ty, (100.0, 100.0), false);
    corner(&mut app, &ty, (300.0, 120.0), true);
    corner(&mut app, &ty, (400.0, 210.0), true);
    tap_key(&mut app, &ty, Key::Enter);
    let made = last_points(&app, AnnotKind::PolyLine);
    let level = 200.0_f32.hypot(20.0);
    let (x, y) = (100.0 + level, 100.0);
    let step = (400.0 - x).hypot(110.0) / 2.0_f32.sqrt();
    let want = [(100.0, 100.0), (x, y), (x + step, y + step)];
    assert!(near(&made, &want), "{made:?} not {want:?}");
}

/// Too few corners make nothing: two for a polygon, one for a polyline; the tool stays on.
#[test]
fn too_few_corners_make_nothing() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = with_tool(&ty, Tool::Polygon);
    corners(&mut app, &ty, &[(100.0, 100.0), (200.0, 100.0)]);
    tap_key(&mut app, &ty, Key::Enter);
    app.act(&ctx, Act::Tool(Tool::Polyline));
    corner(&mut app, &ty, (100.0, 300.0), false);
    tap_key(&mut app, &ty, Key::Enter);
    double_click(&mut app, &ty, (100.0, 400.0));
    assert!(comments(&app).is_empty(), "{:?}", comments(&app));
    assert_eq!(app.tabs[0].ed.tool, Tool::Polyline);
    assert!(!app.tabs[0].ed.placing_corners());
}

/// A press held still and let go places a corner, however long it was held (#436); once
/// corners are being placed, a drag places one where it is let go.
#[test]
fn a_held_press_or_a_drag_places_a_corner() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = with_tool(&ty, Tool::Polygon);
    held_press(&mut app, &ty, (100.0, 100.0));
    held_press(&mut app, &ty, (300.0, 100.0));
    drag(&mut app, &ty, (250.0, 150.0), (200.0, 300.0));
    tap_key(&mut app, &ty, Key::Enter);
    let made = last_points(&app, AnnotKind::Polygon);
    let want = [(100.0, 100.0), (300.0, 100.0), (200.0, 300.0)];
    assert!(near(&made, &want), "{made:?}");
}

/// The Cloud tool: a drag before any corner makes a rectangular cloud of the box; corners
/// clicked make one of their shape, a drag among them placing a corner, not a box.
#[test]
fn the_cloud_tool_drags_a_box_or_takes_corners() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = with_tool(&ty, Tool::Cloud);
    let (a, b) = ((100.0, 100.0), (300.0, 200.0));
    drag(&mut app, &ty, a, b);
    let made = last_points(&app, AnnotKind::Polygon);
    let box_ = [a, (b.0, a.1), b, (a.0, b.1)];
    assert!(near(&made, &box_), "{made:?}");
    assert!(comments(&app)[0].cloud(), "not cloudy");

    app.act(&ctx, Act::Tool(Tool::Cloud));
    corners(&mut app, &ty, &[(100.0, 300.0), (300.0, 300.0)]);
    drag(&mut app, &ty, (300.0, 350.0), (200.0, 450.0));
    tap_key(&mut app, &ty, Key::Enter);
    let made = last_points(&app, AnnotKind::Polygon);
    let want = [(100.0, 300.0), (300.0, 300.0), (200.0, 450.0)];
    assert!(near(&made, &want), "{made:?}");
    assert!(comments(&app)[1].cloud(), "not cloudy");
}

/// Draw's menu lists the shapes in order: Pen, Rectangle, Ellipse, Polygon, Cloud, Line,
/// Polyline. A polygon and a cloud take a rectangle's options, a polyline a line's, none of
/// them drawn into the page; a polyline drawn with Arrowhead on has one.
#[test]
fn the_draw_menu_and_the_options_of_the_new_tools() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = with_tool(&ty, Tool::Read);
    let tree = draw_menu(&mut app, &ty);
    let order = [
        Tool::Pen,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Polygon,
        Tool::Cloud,
        Tool::Line,
        Tool::Polyline,
    ];
    let tops: Vec<f32> = (order.iter())
        .map(|&t| {
            let label = actions::get(Act::Tool(t)).label;
            let at = place(&tree, label);
            at.unwrap_or_else(|| panic!("no {label}")).top()
        })
        .collect();
    assert!(tops.windows(2).all(|w| w[0] < w[1]), "{tops:?}");
    tap_key(&mut app, &ty, Key::Escape);

    app.open_inspector();
    let permanent = "Draw on page (permanent)";
    for tool in [Tool::Polygon, Tool::Cloud] {
        app.act(&ctx, Act::Tool(tool));
        let tree = settled_at(&mut app, &ctx, 1400.0);
        assert!(usable(&tree, "Fill").is_some(), "{tool:?}'s Fill");
        assert!(usable(&tree, "Outline").is_some(), "{tool:?}'s Outline");
        assert!(usable(&tree, "Arrowhead").is_none(), "{tool:?}'s Arrowhead");
        let drawn = usable(&tree, permanent);
        assert!(drawn.is_none(), "{tool:?} drawn on the page");
    }
    app.act(&ctx, Act::Tool(Tool::Polyline));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(usable(&tree, "Fill").is_none(), "a polyline's Fill");
    assert!(usable(&tree, "Outline").is_none(), "a polyline's Outline");
    assert_eq!(usable(&tree, "Line colour"), Some(true));
    let drawn = usable(&tree, permanent);
    assert!(drawn.is_none(), "a polyline drawn on the page");
    super::form_props::click_in(&mut app, &ctx, "Arrowhead");
    assert!(app.tabs[0].ed.arrow);
    ty.pause(&mut app);
    corners(&mut app, &ty, &[(100.0, 100.0), (200.0, 150.0)]);
    tap_key(&mut app, &ty, Key::Enter);
    let made = comments(&app);
    let line = made.last().expect("no polyline");
    assert_eq!(line.kind, AnnotKind::PolyLine);
    assert!(line.shape.is_some_and(|s| s.arrow), "no arrowhead");
    assert!(line.color.is_some(), "no colour");
}
