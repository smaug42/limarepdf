//! #436's two drawing-tool lines: a press held still with a placing tool, let go, is a click,
//! however long it was held; and a line, a drawing or a shape can't be left with nothing to
//! draw, in the inspector as in the tools' options. Also a line's end dragged by its handle.

use super::form_props::{click_in, usable};
use super::review::{blank, select, test_ctx};
use super::*;
use egui::accesskit::{Role, TreeUpdate};
use limarepdf_core::{Annot, AnnotKind, Shape, ShapeLook};

/// The comments on page 1 of the tab in front.
fn comments(app: &App) -> Vec<Annot> {
    app.tabs[app.active].pdf.page_annotations(0).unwrap()
}

/// Whether the inspector has a tick box called `name`.
fn tick_box(tree: &TreeUpdate, name: &str) -> bool {
    let tick = |n: &&egui::accesskit::Node| n.role() == Role::CheckBox;
    (inspector_nodes(tree).into_iter().filter(tick)).any(|n| n.label() == Some(name))
}

/// An app with one tab of `pdf`, the window settled.
fn tab_of(ctx: &egui::Context, pdf: Pdf) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(ctx, pdf, None, None, false));
    settle(&mut app, ctx);
    app
}

/// Whether `a` is within 2 points of `b`.
fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 2.0
}

/// #436: a press held still with a placing tool and let go is a click there, however long it
/// was held, as the arrow and the read tool take it (`a_slow_click_is_still_a_click`): the
/// Rectangle tool puts down its rectangle of the usual size, and the Line tool its 120-point
/// line, with no message that the line is too short.
#[test]
fn a_press_held_still_with_a_placing_tool_is_a_click() {
    let ctx = test_ctx();
    let mut app = tab_of(&ctx, blank(1));
    app.act(&ctx, Act::Tool(Tool::Rect));
    slow_click_page(&mut app, &ctx, (100.0, 200.0), false);
    let made = comments(&app);
    assert_eq!(made.len(), 1, "no rectangle");
    assert_eq!(made[0].kind, AnnotKind::Square);
    let b = made[0].bbox;
    let sides = [(b[0], 100.0), (b[1], 200.0), (b[2], 220.0), (b[3], 280.0)];
    assert!(sides.iter().all(|&(a, b)| near(a, b)), "{b:?}");
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);

    app.act(&ctx, Act::Tool(Tool::Line));
    slow_click_page(&mut app, &ctx, (100.0, 400.0), false);
    assert!(matches!(app.dialog, Dialog::None), "a message");
    let made = comments(&app);
    assert_eq!(made.len(), 2, "no line");
    assert_eq!(made[1].kind, AnnotKind::Line);
    let ends = made[1].paths[0].clone();
    assert_eq!(ends.len(), 2);
    let (p, q) = (ends[0], ends[1]);
    assert!(near(p.0, 100.0) && near(p.1, 400.0), "{ends:?}");
    assert!(near(q.0, 220.0) && near(q.1, 400.0), "{ends:?}");
}

/// #436: a line's colour has no tick in the inspector, as in the Line tool's options, so a
/// line can't be left with nothing to draw; nor can a drawing. A rectangle's Outline and Fill
/// can't both be off: with no fill its Outline tick is greyed; given a fill, Outline can be
/// taken off, and then Fill is greyed. The Rectangle tool's options alike, and a line drawn
/// after Outline was taken off a rectangle's still has its colour.
#[test]
fn a_line_keeps_its_colour_and_a_shape_an_outline_or_a_fill() {
    let ctx = test_ctx();
    let mut pdf = blank(1);
    let black = Some([0.0; 3]);
    let look = |width| ShapeLook {
        width,
        ..ShapeLook::default()
    };
    let mut shape =
        |s, b, w| (pdf.add_shape_annotation(0, s, b, black, &look(w), "Tester")).unwrap();
    let line = shape(Shape::Line, [100.0, 100.0, 300.0, 100.0], 2.0);
    let square = shape(Shape::Rect, [100.0, 200.0, 250.0, 300.0], 1.0);
    let stroke = vec![(100.0, 400.0), (150.0, 450.0), (200.0, 400.0)];
    let blue = [0.0, 0.0, 1.0];
    let ink = (pdf.add_ink(0, &[stroke], blue, 2.0, "Tester")).unwrap();
    let mut app = tab_of(&ctx, pdf);
    app.open_inspector();

    for (id, what) in [(line, "line"), (ink, "drawing")] {
        select(&mut app, &ctx, id);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        let colour = usable(&tree, "Line colour");
        assert_eq!(colour, Some(true), "the {what}'s colour");
        assert!(!tick_box(&tree, "Line"), "a tick for the {what}'s colour");
    }

    select(&mut app, &ctx, square);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let outline = usable(&tree, "Outline");
    assert_eq!(outline, Some(false), "Outline with no fill");
    assert_eq!(usable(&tree, "Fill"), Some(true));
    click_in(&mut app, &ctx, "Fill");
    let a = app.tabs[0].pdf.annotation(square).unwrap();
    assert!(a.shape.is_some_and(|s| s.fill.is_some()), "not filled");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Outline"), Some(true), "Outline with a fill");
    click_in(&mut app, &ctx, "Outline");
    let a = app.tabs[0].pdf.annotation(square).unwrap();
    assert!(a.color.is_none(), "the outline is still there");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Fill"), Some(false), "Fill with no outline");

    // The Rectangle tool's options: an outline and no fill at first.
    app.act(&ctx, Act::Tool(Tool::Rect));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Outline"), Some(false), "the tool's Outline");
    click_in(&mut app, &ctx, "Fill");
    assert!(app.tabs[0].ed.fill_on);
    click_in(&mut app, &ctx, "Outline");
    assert!(!app.tabs[0].ed.stroke_on);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Fill"), Some(false), "the tool's Fill");
    // A line drawn now still has its colour.
    app.act(&ctx, Act::Tool(Tool::Line));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(!tick_box(&tree, "Outline"), "an Outline tick for a line");
    drag_page(&mut app, &ctx, (300.0, 500.0), (450.0, 500.0), false);
    let made = comments(&app);
    let other = |a: &&Annot| a.kind == AnnotKind::Line && a.id != line;
    let new = made.iter().find(other);
    assert!(new.is_some_and(|a| a.color.is_some()), "no colour");
}

/// A selected line's end dragged by its handle moves alone, the other end staying, in one
/// undo step; with Shift the line keeps to a multiple of 45° from its other end, its length
/// the pointer's; Undo puts the ends back.
#[test]
fn a_lines_end_dragged_moves_alone_and_shift_keeps_it_at_45_degrees() {
    let ctx = test_ctx();
    let mut pdf = blank(1);
    let look = ShapeLook {
        width: 2.0,
        ..ShapeLook::default()
    };
    let black = Some([0.0; 3]);
    let from = [100.0, 300.0, 300.0, 300.0];
    let line = (pdf.add_shape_annotation(0, Shape::Line, from, black, &look, "Tester")).unwrap();
    let mut app = tab_of(&ctx, pdf);
    app.act(&ctx, Act::Tool(Tool::Select));
    select(&mut app, &ctx, line);
    let ends = |app: &App| app.tabs[0].pdf.annotation(line).unwrap().paths[0].clone();
    let at = |e: (f32, f32), x: f32, y: f32| near(e.0, x) && near(e.1, y);
    let steps = |app: &App| app.tabs[0].history().1;
    let before = steps(&app);

    drag_page(&mut app, &ctx, (300.0, 300.0), (350.0, 400.0), false);
    let e = ends(&app);
    assert!(at(e[0], 100.0, 300.0) && at(e[1], 350.0, 400.0), "{e:?}");
    assert_eq!(steps(&app), before + 1, "not one undo step");

    app.act(&ctx, Act::Undo);
    settle(&mut app, &ctx);
    let e = ends(&app);
    assert!(at(e[0], 100.0, 300.0) && at(e[1], 300.0, 300.0), "{e:?}");

    // 250 points right and 30 down from the other end is nearest level: 251.8 points long.
    select(&mut app, &ctx, line);
    drag_page(&mut app, &ctx, (300.0, 300.0), (350.0, 330.0), true);
    let e = ends(&app);
    assert!(at(e[0], 100.0, 300.0) && at(e[1], 351.8, 300.0), "{e:?}");
}
