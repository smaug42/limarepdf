//! #243: the Polygon, Cloud and Polyline tools, a click for each corner, and polygons and
//! polylines edited by their points, with app.rs's helpers.

use super::form_props::{click_in, usable};
use super::minimal::place;
use super::ocr_correct::double_click;
use super::review::{blank, calm, right_click, test_ctx};
use super::*;
use egui::accesskit::TreeUpdate;
use limarepdf_core::{Annot, AnnotKind, ShapeLook};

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

/// Too few corners make nothing, saying so: two for a polygon or a cloud, one for a
/// polyline; the tool stays on.
#[test]
fn too_few_corners_make_nothing() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = with_tool(&ty, Tool::Polygon);
    let said = |app: &mut App| {
        let said = app.toasts.last().map(|t| t.text.clone());
        app.toasts.clear();
        said.unwrap_or_default()
    };
    corners(&mut app, &ty, &[(100.0, 100.0), (200.0, 100.0)]);
    tap_key(&mut app, &ty, Key::Enter);
    let polygon = "A polygon needs three corners or more, so nothing was made.";
    assert_eq!(said(&mut app), polygon);
    app.act(&ctx, Act::Tool(Tool::Polyline));
    corner(&mut app, &ty, (100.0, 300.0), false);
    tap_key(&mut app, &ty, Key::Enter);
    let polyline = "A polyline needs two points or more, so nothing was made.";
    assert_eq!(said(&mut app), polyline);
    double_click(&mut app, &ty, (100.0, 400.0));
    assert_eq!(said(&mut app), polyline);
    app.act(&ctx, Act::Tool(Tool::Cloud));
    corners(&mut app, &ty, &[(300.0, 100.0), (400.0, 100.0)]);
    tap_key(&mut app, &ty, Key::Enter);
    let cloud = "A cloud needs three corners or more, so nothing was made.";
    assert_eq!(said(&mut app), cloud);
    // Backspace taking back the only corner says nothing.
    corner(&mut app, &ty, (300.0, 300.0), false);
    tap_key(&mut app, &ty, Key::Backspace);
    assert_eq!(said(&mut app), "");
    assert!(comments(&app).is_empty(), "{:?}", comments(&app));
    assert_eq!(app.tabs[0].ed.tool, Tool::Cloud);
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
    click_in(&mut app, &ctx, "Arrowhead");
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

// ------------------------------------------------ editing by points (Q2)

/// A square's corners, 100 points a side from (100, 100).
const SQUARE: [(f32, f32); 4] = square(100.0, 200.0);

/// The corners of the square from (`a`, `a`) to (`b`, `b`), clockwise as shown.
const fn square(a: f32, b: f32) -> [(f32, f32); 4] {
    [(a, a), (b, a), (b, b), (a, b)]
}

/// A polygon (closed) or polyline of points `pts` on page 1 of `pdf`, red, a line 1 point
/// wide, a cloud when `cloudy`; its id.
fn shape(pdf: &mut Pdf, pts: &[(f32, f32)], closed: bool, cloudy: bool) -> (u32, u16) {
    let look = ShapeLook {
        width: 1.0,
        cloudy,
        ..ShapeLook::default()
    };
    let red = Some([1.0, 0.0, 0.0]);
    (pdf.add_polygon(0, pts, closed, red, &look, "Tester")).unwrap()
}

/// An app showing `pdf`, the arrow on and comment `id` selected, the window settled.
fn selecting(ty: &Typist, pdf: Pdf, id: (u32, u16)) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(ty.ctx, pdf, None, None, false));
    app.act(ty.ctx, Act::Tool(Tool::Select));
    app.tabs[0].ed.selection = Selection::Annot { page: 0, id };
    ty.pause(&mut app);
    app
}

/// The points of comment `id` on page 1.
fn points(app: &App, id: (u32, u16)) -> Vec<(f32, f32)> {
    let a = app.tabs[0].pdf.annotation(id).unwrap();
    a.paths.first().cloned().unwrap_or_default()
}

/// The undo steps the tab in front has.
fn steps(app: &App) -> usize {
    app.tabs[app.active].history().1
}

/// Undo, and let the window carry it out.
fn undo(app: &mut App, ty: &Typist) {
    app.act(ty.ctx, Act::Undo);
    calm(app, ty);
}

/// Right-click at page point `at` and choose `item` in the menu; whether it was there.
fn from_menu(app: &mut App, ty: &Typist, at: (f32, f32), item: &str) -> bool {
    let p = on_page(app, ty, at);
    let tree = right_click(app, ty, p);
    let Some(r) = place(&tree, item) else {
        tap_key(app, ty, Key::Escape);
        return false;
    };
    ty.click(app, r.center());
    calm(app, ty);
    true
}

/// A selected polygon's corner, dragged by its round handle, moves alone, though a handle
/// of its box sits there too (Q2), in one undo step; Undo puts it back.
#[test]
fn a_point_dragged_moves_alone_in_one_undo_step() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = blank(1);
    let id = shape(&mut pdf, &SQUARE, true, false);
    let mut app = selecting(&ty, pdf, id);
    let before = steps(&app);
    drag(&mut app, &ty, SQUARE[2], (250.0, 260.0));
    let moved = [SQUARE[0], SQUARE[1], (250.0, 260.0), SQUARE[3]];
    let now = points(&app, id);
    assert!(near(&now, &moved), "{now:?}");
    assert_eq!(steps(&app), before + 1, "not one undo step");
    undo(&mut app, &ty);
    let now = points(&app, id);
    assert!(near(&now, &SQUARE), "{now:?}");
}

/// The box's eight handles still stretch the whole: its right side's handle dragged 100
/// points right carries the points along, as the box grows.
#[test]
fn the_box_handles_still_stretch_the_whole() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = blank(1);
    let id = shape(&mut pdf, &SQUARE, true, false);
    let mut app = selecting(&ty, pdf, id);
    let b = app.tabs[0].pdf.annotation(id).unwrap().bbox;
    let mid = (b[1] + b[3]) / 2.0;
    drag(&mut app, &ty, (b[2], mid), (b[2] + 100.0, mid));
    let grown = (b[2] + 100.0 - b[0]) / (b[2] - b[0]);
    let want: Vec<(f32, f32)> = (SQUARE.iter())
        .map(|&(x, y)| (b[0] + (x - b[0]) * grown, y))
        .collect();
    let now = points(&app, id);
    assert!(near(&now, &want), "{now:?} not {want:?}");
}

/// Right-click a side > Add point puts one there; right-click a point > Delete point takes
/// it out, each one undo step; a polygon keeps three points, so a triangle's menu has no
/// Delete point; a point on its closing side goes last.
#[test]
fn points_are_added_and_deleted_from_the_menu() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = blank(1);
    let id = shape(&mut pdf, &SQUARE, true, false);
    let mut app = selecting(&ty, pdf, id);
    let before = steps(&app);
    assert!(!from_menu(&mut app, &ty, (150.0, 100.0), "Delete point"));
    assert!(from_menu(&mut app, &ty, (150.0, 100.0), "Add point"));
    let added = [SQUARE[0], (150.0, 100.0), SQUARE[1], SQUARE[2], SQUARE[3]];
    let now = points(&app, id);
    assert!(near(&now, &added), "{now:?}");
    assert_eq!(steps(&app), before + 1);
    assert!(!from_menu(&mut app, &ty, (150.0, 100.0), "Add point"));
    assert!(from_menu(&mut app, &ty, (150.0, 100.0), "Delete point"));
    let now = points(&app, id);
    assert!(near(&now, &SQUARE), "{now:?}");
    assert_eq!(steps(&app), before + 2);

    assert!(from_menu(&mut app, &ty, SQUARE[3], "Delete point"));
    let three = &SQUARE[..3];
    let now = points(&app, id);
    assert!(near(&now, three), "{now:?}");
    let below = from_menu(&mut app, &ty, SQUARE[0], "Delete point");
    assert!(!below, "below three");
    assert!(from_menu(&mut app, &ty, (150.0, 150.0), "Add point"));
    let now = points(&app, id);
    assert!(near(&now, &[three, &[(150.0, 150.0)]].concat()), "{now:?}");
}

/// A polyline turns by the handle above its box, about the middle of its points: a level
/// one turned a quarter stands upright.
#[test]
fn a_polyline_turns_by_its_handle() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = blank(1);
    let level = [(100.0, 200.0), (300.0, 200.0)];
    let id = shape(&mut pdf, &level, false, false);
    let mut app = selecting(&ty, pdf, id);
    let b = app.tabs[0].pdf.annotation(id).unwrap().bbox;
    let (_, k) = ty.page(&mut app);
    let knob = (200.0, b[1] - 22.0 / k);
    let r = 200.0 - knob.1;
    drag(&mut app, &ty, knob, (200.0 + r, 200.0));
    let now = points(&app, id);
    let upright = [(200.0, 100.0), (200.0, 300.0)];
    assert!(near(&now, &upright), "{now:?}");
}

/// A click inside a polygon selects it, and one near a cloud's side, among its bumps; a
/// polyline only near its line, not in the space its sides enclose.
#[test]
fn a_polygon_is_picked_inside_and_a_polyline_near_its_line() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = blank(1);
    let three = [(100.0, 100.0), (300.0, 100.0), (200.0, 300.0)];
    let triangle = shape(&mut pdf, &three, true, false);
    let open = [(350.0, 100.0), (550.0, 100.0), (450.0, 300.0)];
    let polyline = shape(&mut pdf, &open, false, false);
    let box_ = SQUARE.map(|(x, y)| (x, y + 350.0));
    let cloud = shape(&mut pdf, &box_, true, true);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    let picked = |app: &App| app.tabs[0].ed.selection.annot().map(|(_, id)| id);
    corner(&mut app, &ty, (200.0, 150.0), false);
    assert_eq!(picked(&app), Some(triangle), "inside the triangle");
    corner(&mut app, &ty, (450.0, 150.0), false);
    assert_eq!(picked(&app), None, "inside the polyline");
    corner(&mut app, &ty, (400.0, 101.0), false);
    assert_eq!(picked(&app), Some(polyline), "on the polyline");
    corner(&mut app, &ty, (95.0, 500.0), false);
    assert_eq!(picked(&app), Some(cloud), "among the cloud's bumps");
}

/// The inspector: a polygon's Outline, Fill and Cloudy border; a polyline's Line colour and
/// Arrowhead, with no Fill or Cloudy border. Each change is one undo step.
#[test]
fn the_inspector_gives_a_polygon_a_cloud_and_a_polyline_an_arrowhead() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = blank(1);
    let polygon = shape(&mut pdf, &SQUARE, true, false);
    let open = [(300.0, 300.0), (400.0, 350.0)];
    let polyline = shape(&mut pdf, &open, false, false);
    let mut app = selecting(&ty, pdf, polygon);
    app.open_inspector();
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Outline", "Fill", "Cloudy border"] {
        assert!(usable(&tree, name).is_some(), "the polygon's {name}");
    }
    let arrow = usable(&tree, "Arrowhead");
    assert!(arrow.is_none(), "a polygon's Arrowhead");
    let before = steps(&app);
    let cloudy = |app: &App| app.tabs[0].pdf.annotation(polygon).unwrap().cloud();
    click_in(&mut app, &ctx, "Cloudy border");
    assert!(cloudy(&app), "not cloudy");
    assert_eq!(steps(&app), before + 1);
    undo(&mut app, &ty);
    assert!(!cloudy(&app), "still cloudy");

    app.tabs[0].ed.selection = Selection::Annot {
        page: 0,
        id: polyline,
    };
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Line colour"), Some(true));
    for name in ["Outline", "Fill", "Cloudy border"] {
        assert!(usable(&tree, name).is_none(), "a polyline's {name}");
    }
    click_in(&mut app, &ctx, "Arrowhead");
    let a = app.tabs[0].pdf.annotation(polyline).unwrap();
    assert!(a.shape.is_some_and(|s| s.arrow), "no arrowhead");
}
