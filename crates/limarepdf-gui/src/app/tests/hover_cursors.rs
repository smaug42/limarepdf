//! What the pointer shows over a selection (#535's PR 2), as it says what a press there does:
//! the turn cursor over a turn handle (a picture's, a rectangle comment's, a drawing's), a
//! crosshair over a shape's point, a line's end and a callout's point, which come before the
//! box's handles where one sits on another; over a box's handles the resize arrows the way
//! the handle pulls, turned with the box; a hand over what a drag would move, selected or
//! not; with the read tool the same over the selected picture, and the text cursor over
//! text.

use super::turned_comments::comment_tab;
use super::turning::picture_tab;
use super::*;
use egui::CursorIcon;
use limarepdf_core::{frame, Shape, ShapeLook, TextStyle};

/// The cursor with the pointer over page point `at` of the first page, once the window has
/// drawn a frame with it there, is `cursor`.
#[track_caller]
fn cursor_is(app: &mut App, ctx: &egui::Context, at: (f32, f32), cursor: CursorIcon) {
    assert_eq!(cursor_at(app, ctx, at), cursor, "at {at:?}");
}

/// The cursor with the pointer over page point `at` of the first page, once the window has
/// drawn a frame with it there.
pub(super) fn cursor_at(app: &mut App, ctx: &egui::Context, at: (f32, f32)) -> CursorIcon {
    let (min, k) = page_on_screen(app, ctx);
    let p = min + egui::vec2(at.0, at.1) * k;
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    (window_output(app, ctx, 1400.0, vec![]).platform_output).cursor_icon
}

/// The picture's own box and how far it is turned.
fn own(app: &App, picture: usize) -> ([f32; 4], f32) {
    let o = &app.tabs[0].pdf.page_objects(0).unwrap()[picture];
    (o.frame, o.turn)
}

/// Where the picture's own box's point `(x, y)` (0 left or top, 1 right or bottom, 0.5 the
/// middle) is, turned with it.
fn on_picture(app: &App, picture: usize, (x, y): (f32, f32)) -> (f32, f32) {
    let (f, turn) = own(app, picture);
    let at = (f[0] + (f[2] - f[0]) * x, f[1] + (f[3] - f[1]) * y);
    frame::turned(at, frame::middle(f), turn)
}

/// The turn cursor: the system's cursor hidden, a circular arrow drawn in its place.
pub(super) const TURN: CursorIcon = CursorIcon::None;

/// With the arrow and a picture selected, over the grey box behind it: the turn cursor over
/// its turn handle; the resize arrows over its handles the way each pulls (both ways
/// diagonally at the corners); a hand over the picture, and over the grey box, which a
/// drag would select and move; nothing off them.
#[test]
fn the_arrow_s_cursor_over_a_picture_says_what_a_press_there_does() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    select(&mut app, &ctx, &[picture]);
    let knob = super::turning::knob(&mut app, &ctx, picture);
    cursor_is(&mut app, &ctx, knob, TURN);
    let handles = [
        ((0.0, 0.0), CursorIcon::ResizeNwSe),
        ((0.5, 0.0), CursorIcon::ResizeVertical),
        ((1.0, 0.0), CursorIcon::ResizeNeSw),
        ((1.0, 0.5), CursorIcon::ResizeHorizontal),
        ((1.0, 1.0), CursorIcon::ResizeNwSe),
        ((0.0, 1.0), CursorIcon::ResizeNeSw),
    ];
    for (at, cursor) in handles {
        let p = on_picture(&app, picture, at);
        cursor_is(&mut app, &ctx, p, cursor);
    }
    let middle = on_picture(&app, picture, (0.5, 0.5));
    cursor_is(&mut app, &ctx, middle, CursorIcon::Grab);
    // The grey box, in BEHIND, outside the picture.
    cursor_is(&mut app, &ctx, (150.0, 250.0), CursorIcon::Grab);
    cursor_is(&mut app, &ctx, (50.0, 50.0), CursorIcon::Default);
}

/// A picture turned 30°: its handles' arrows turn with it, the top left corner's pulling
/// nearly straight up, the top middle's up and to the right, and its turn handle above its
/// own box's top, turned, still has the turn cursor.
#[test]
fn the_arrow_s_resize_arrows_turn_with_a_turned_picture() {
    let (ctx, mut app, picture, _) = picture_tab(30.0);
    select(&mut app, &ctx, &[picture]);
    let knob = super::turning::knob(&mut app, &ctx, picture);
    cursor_is(&mut app, &ctx, knob, TURN);
    let top_left = on_picture(&app, picture, (0.0, 0.0));
    cursor_is(&mut app, &ctx, top_left, CursorIcon::ResizeVertical);
    let top = on_picture(&app, picture, (0.5, 0.0));
    cursor_is(&mut app, &ctx, top, CursorIcon::ResizeNeSw);
}

/// The triangle's corners, its box's too at the top: [200, 100, 400, 250].
const TRIANGLE: [(f32, f32); 3] = [(200.0, 100.0), (400.0, 100.0), (300.0, 250.0)];
/// The line's ends.
const LINE: [f32; 4] = [100.0, 320.0, 300.0, 320.0];
/// Where the callout points, and its box.
const POINT: (f32, f32) = (100.0, 500.0);
const BOX: [f32; 4] = [200.0, 420.0, 360.0, 460.0];

/// With the arrow: a crosshair over a selected polygon's points, a line's ends and a
/// callout's point, each of which moves alone; over a polygon's corner where its box's
/// handle is too, the point's, which a press there takes; the box's other handles the resize
/// arrows, as a callout's box's.
#[test]
fn the_arrow_s_cursor_over_points_and_ends_is_a_crosshair_before_a_box_handle() {
    let (mut polygon, mut line) = ((0, 0), (0, 0));
    // The callout selected.
    let (ctx, mut app, _) = comment_tab(|pdf| {
        let (red, look) = (Some([1.0, 0.0, 0.0]), ShapeLook::default());
        polygon = (pdf.add_polygon(0, &TRIANGLE, true, red, &look, "Tester")).unwrap();
        line = (pdf.add_shape_annotation(0, Shape::Line, LINE, red, &look, "Tester")).unwrap();
        let style = TextStyle::default();
        (pdf.add_callout(0, POINT, BOX, "Walrus", &style, true, "Tester")).unwrap()
    });
    cursor_is(&mut app, &ctx, POINT, CursorIcon::Crosshair);
    let corner = (BOX[2], BOX[3]);
    cursor_is(&mut app, &ctx, corner, CursorIcon::ResizeNwSe);

    app.tabs[0].ed.selection = Selection::one_annot(0, polygon);
    settle(&mut app, &ctx);
    for p in TRIANGLE {
        cursor_is(&mut app, &ctx, p, CursorIcon::Crosshair);
    }
    let (bottom_left, bottom_right) = ((200.0, 250.0), (400.0, 250.0));
    cursor_is(&mut app, &ctx, bottom_left, CursorIcon::ResizeNeSw);
    cursor_is(&mut app, &ctx, bottom_right, CursorIcon::ResizeNwSe);

    app.tabs[0].ed.selection = Selection::one_annot(0, line);
    settle(&mut app, &ctx);
    for p in [(LINE[0], LINE[1]), (LINE[2], LINE[3])] {
        cursor_is(&mut app, &ctx, p, CursorIcon::Crosshair);
    }
}

/// With the arrow: the turn cursor over a selected rectangle comment's turn handle, above
/// its box, and over a drawing's, above the box round its strokes.
#[test]
fn the_arrow_s_cursor_over_a_comment_s_or_a_drawing_s_turn_handle_is_the_turn_cursor() {
    let (ctx, mut app, rect) = super::turned_comments::shape_tab(Shape::Rect, 0.0);
    let knob = super::turned_comments::knob(&mut app, &ctx, rect);
    cursor_is(&mut app, &ctx, knob, TURN);

    let stroke = vec![(100.0, 300.0), (200.0, 350.0), (300.0, 300.0)];
    let (ctx, mut app, ink) =
        comment_tab(|pdf| pdf.add_ink(0, &[stroke], [0.0; 3], 2.0, "Tester").unwrap());
    let (_, k) = page_on_screen(&mut app, &ctx);
    let b = app.tabs[0].pdf.annotation(ink).unwrap().bbox;
    let knob = ((b[0] + b[2]) / 2.0, b[1] - 22.0 / k);
    cursor_is(&mut app, &ctx, knob, TURN);
}

/// With the arrow and nothing selected, a hand over a comment a drag would move.
#[test]
fn the_arrow_s_cursor_over_a_comment_not_selected_is_a_hand() {
    let (ctx, mut app, _) = super::turned_comments::shape_tab(Shape::Rect, 0.0);
    app.tabs[0].ed.selection = Selection::None;
    settle(&mut app, &ctx);
    // Inside the rectangle comment's box, [200, 300, 400, 400].
    cursor_is(&mut app, &ctx, (300.0, 350.0), CursorIcon::Grab);
    cursor_is(&mut app, &ctx, (50.0, 50.0), CursorIcon::Default);
}

/// With the read tool and a picture selected: the resize arrows over its handles, the turn
/// cursor over its turn handle, a hand over it (a drag there moves it) and the text cursor
/// over a line of text, where a drag selects words.
#[test]
fn the_read_tool_s_cursor_over_the_selected_picture_and_over_text() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    let text = |p: &mut Pdf| {
        let font = FontChoice::default();
        p.add_text(0, (100.0, 120.0), "Walrus ate fish", font, 24.0, [0.0; 3])
    };
    assert!(app.tabs[0].edit(&ctx, text));
    app.act(&ctx, Act::Tool(Tool::Read));
    select(&mut app, &ctx, &[picture]);
    let corner = on_picture(&app, picture, (0.0, 0.0));
    cursor_is(&mut app, &ctx, corner, CursorIcon::ResizeNwSe);
    let knob = super::turning::knob(&mut app, &ctx, picture);
    cursor_is(&mut app, &ctx, knob, TURN);
    let middle = on_picture(&app, picture, (0.5, 0.5));
    cursor_is(&mut app, &ctx, middle, CursorIcon::Grab);
    // On "Walrus", above its baseline.
    cursor_is(&mut app, &ctx, (130.0, 112.0), CursorIcon::Text);
}
