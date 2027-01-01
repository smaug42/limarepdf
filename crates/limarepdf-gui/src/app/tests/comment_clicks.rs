//! What a click on a comment takes, and what the pointer offers over one selected (#535's
//! PR 3). A click with the arrow selects the topmost comment shown under it, by what is
//! drawn: over one of a highlight's lines, near a drawing's or line's strokes, inside a
//! polygon or near its sides (a cloud's bumps as large as the file draws them), in a
//! callout's box or near its line, inside a tilted rectangle's own box, in a note's icon as
//! it is shown at the zoom, else in its box; a hidden one takes none. Over each kind
//! selected, the pointer says whether a drag moves it, whether its box's handles resize it
//! and whether it has a turn handle; a double-click types in a note or text box, but not in
//! a locked one.

use super::clipboard_pictures::double_click_at;
use super::hover_cursors::{cursor_at, TURN};
use super::turned_comments::comment_tab;
use super::*;
use crate::editor::NOTE_PX;
use egui::CursorIcon;
use limarepdf_core::{
    AnnotKind, Shape, ShapeLook, Stamp, StampKind, StampPlace, TextStyle, CLOUD_RADIUS,
};

/// The comment a click at page point `at` selects, nothing being selected before it.
fn clicked(app: &mut App, ctx: &egui::Context, at: (f32, f32)) -> Option<(u32, u16)> {
    app.tabs[0].ed.selection = Selection::None;
    settle(app, ctx);
    click_page(app, ctx, at, false);
    app.tabs[0].ed.selection.annot().map(|(_, id)| id)
}

/// Comment `id`'s flags set to `flags` (Print and Hidden, 6, or Print and Locked, 132).
fn flag(pdf: &mut Pdf, id: (u32, u16), flags: i64) {
    pdf.doc.get_dictionary_mut(id).unwrap().set("F", flags);
}

/// The comments of [`a_click_takes_the_comment_drawn_under_it`].
#[derive(Default)]
struct Drawn {
    highlight: (u32, u16),
    ink: (u32, u16),
    line: (u32, u16),
    triangle: (u32, u16),
    cloud: (u32, u16),
    callout: (u32, u16),
    tilted: (u32, u16),
    rect: (u32, u16),
    hidden: (u32, u16),
    back: (u32, u16),
    front: (u32, u16),
}

/// Each comment is clicked by what is drawn of it, not by the box round it: between a
/// highlight's lines, in a drawing's or line's box away from its strokes, in a triangle's box
/// outside its corners, in a callout's box round its line and in the corners of a tilted
/// rectangle's box, a click takes nothing. Just outside a triangle's side, a click takes it,
/// as one on a cloud's bumps does; a hidden comment takes no click, and where two overlap the
/// one in front takes it.
#[test]
fn a_click_takes_the_comment_drawn_under_it() {
    let mut c = Drawn::default();
    let (ctx, mut app, _) = comment_tab(|pdf| {
        let (red, look, author) = (Some([1.0, 0.0, 0.0]), ShapeLook::default(), "Tester");
        let lines = [[60.0, 60.0, 260.0, 80.0], [60.0, 100.0, 260.0, 120.0]];
        let yellow = [1.0, 1.0, 0.0];
        c.highlight = (pdf.add_markup(0, &AnnotKind::Highlight, &lines, yellow, author)).unwrap();
        let v = vec![(320.0, 60.0), (400.0, 120.0), (480.0, 60.0)];
        c.ink = pdf.add_ink(0, &[v], [0.0; 3], 2.0, author).unwrap();
        let ends = [60.0, 160.0, 260.0, 260.0];
        c.line = (pdf.add_shape_annotation(0, Shape::Line, ends, red, &look, author)).unwrap();
        let triangle = [(320.0, 160.0), (480.0, 160.0), (400.0, 280.0)];
        c.triangle = (pdf.add_polygon(0, &triangle, true, red, &look, author)).unwrap();
        let cloudy = ShapeLook {
            cloudy: true,
            ..ShapeLook::default()
        };
        let square = [(60.0, 320.0), (250.0, 320.0), (250.0, 440.0), (60.0, 440.0)];
        c.cloud = (pdf.add_polygon(0, &square, true, red, &cloudy, author)).unwrap();
        let (point, b) = ((60.0, 520.0), [200.0, 480.0, 360.0, 540.0]);
        let style = TextStyle::default();
        c.callout = (pdf.add_callout(0, point, b, "Walrus", &style, true, author)).unwrap();
        let own = [400.0, 460.0, 560.0, 560.0];
        c.tilted = (pdf.add_shape_annotation(0, Shape::Rect, own, red, &look, author)).unwrap();
        pdf.rotate_annotation(0, c.tilted, 30.0).unwrap();
        // Down the right, in the part of the page the test window shows.
        let rect =
            |pdf: &mut Pdf, b| pdf.add_shape_annotation(0, Shape::Rect, b, red, &look, author);
        c.rect = rect(pdf, [500.0, 60.0, 600.0, 120.0]).unwrap();
        c.hidden = rect(pdf, [500.0, 160.0, 600.0, 220.0]).unwrap();
        flag(pdf, c.hidden, 6);
        c.back = rect(pdf, [490.0, 260.0, 570.0, 340.0]).unwrap();
        c.front = rect(pdf, [520.0, 300.0, 600.0, 380.0]).unwrap();
        c.rect
    });
    let (_, k) = page_on_screen(&mut app, &ctx);
    let tilted = app.tabs[0].pdf.annotation(c.tilted).unwrap().bbox;
    let (above, bump) = (160.0 - 1.0 / k, 320.0 - (CLOUD_RADIUS - 0.5));
    let corner = (tilted[0] + 2.0, tilted[1] + 2.0);
    let cases = [
        ("on a highlight's line", (160.0, 70.0), Some(c.highlight)),
        ("between its lines", (160.0, 90.0), None),
        ("on a drawing's stroke", (360.0, 90.0), Some(c.ink)),
        ("in its box off its strokes", (400.0, 70.0), None),
        ("on a line", (160.0, 210.0), Some(c.line)),
        ("in its box off it", (240.0, 170.0), None),
        ("inside a triangle", (400.0, 200.0), Some(c.triangle)),
        ("just outside its top", (400.0, above), Some(c.triangle)),
        ("in its box outside it", (330.0, 270.0), None),
        ("on a cloud's bumps", (155.0, bump), Some(c.cloud)),
        ("in a callout's box", (280.0, 510.0), Some(c.callout)),
        ("on its line at its point", (60.0, 520.0), Some(c.callout)),
        ("in its box off both", (120.0, 490.0), None),
        ("in a tilted rectangle", (480.0, 510.0), Some(c.tilted)),
        ("in its box's corner", corner, None),
        ("in a rectangle", (550.0, 90.0), Some(c.rect)),
        ("below it", (550.0, 130.0), None),
        ("in a hidden rectangle", (550.0, 190.0), None),
        ("where two overlap", (545.0, 320.0), Some(c.front)),
        ("in the one behind alone", (500.0, 270.0), Some(c.back)),
    ];
    for (what, at, took) in cases {
        assert_eq!(clicked(&mut app, &ctx, at), took, "{what}, at {at:?}");
    }
}

/// A note is clicked on its icon as it is shown: at a small zoom the icon is larger on the
/// page than the note's box, growing from its top left corner, and a click there takes it;
/// one past the icon doesn't.
#[test]
fn a_click_on_a_note_s_icon_as_shown_takes_it() {
    let mut note = (0, 0);
    let (ctx, mut app, _) = comment_tab(|pdf| {
        note = (pdf.add_note(0, (100.0, 100.0), [1.0, 0.8, 0.0], "Walrus", "Tester")).unwrap();
        note
    });
    app.tabs[0].set_zoom(0.5);
    let (_, k) = page_on_screen(&mut app, &ctx);
    let side = NOTE_PX / k;
    let b = app.tabs[0].pdf.annotation(note).unwrap().bbox;
    let larger = b[0] + side > b[2] + 10.0;
    assert!(larger, "the icon isn't larger than its box at {k}");
    let inside = (b[0] + side - 2.0, b[1] + side - 2.0);
    assert_eq!(clicked(&mut app, &ctx, inside), Some(note), "in its icon");
    let past = (b[0] + side + 3.0, b[1] + 2.0);
    assert_eq!(clicked(&mut app, &ctx, past), None, "past its icon");
}

/// A cloud another app drew with larger bumps (intensity 2, as Acrobat's Cloudy 2 draws them)
/// is clicked on its bumps as they are drawn, out to twice LimarePDF's own; not past them.
/// Before, a click on their outer part went through.
#[test]
fn a_click_on_a_larger_cloud_s_bumps_takes_it() {
    let mut cloud = (0, 0);
    let (ctx, mut app, _) = comment_tab(|pdf| {
        let look = ShapeLook {
            cloudy: true,
            ..ShapeLook::default()
        };
        // A top side of 190 points: ten bumps of 19, the sixth's middle at x 164.5.
        let square = [(60.0, 320.0), (250.0, 320.0), (250.0, 440.0), (60.0, 440.0)];
        let blue = Some([0.0, 0.0, 1.0]);
        cloud = (pdf.add_polygon(0, &square, true, blue, &look, "Tester")).unwrap();
        let be = lopdf::dictionary! { "S" => "C", "I" => 2 };
        pdf.doc.get_dictionary_mut(cloud).unwrap().set("BE", be);
        // Drawn again, as the file has it.
        pdf.set_shape_look(cloud, &look).unwrap();
        cloud
    });
    app.tabs[0].set_zoom(2.0);
    let (_, k) = page_on_screen(&mut app, &ctx);
    let a = app.tabs[0].pdf.annotation(cloud).unwrap();
    let half = a.shape.map_or(0.0, |s| s.width / 2.0);
    let own = 4.0 / k + half + CLOUD_RADIUS;
    let out = 2.0 * CLOUD_RADIUS - 1.0;
    let reach = 4.0 / k + half + 2.0 * CLOUD_RADIUS;
    assert!(own < out, "LimarePDF's own bumps reach {out} at {k}");
    let b = a.bbox;
    assert!(b[1] <= 320.0 - 2.0 * CLOUD_RADIUS, "its box {b:?}");
    let on = clicked(&mut app, &ctx, (164.5, 320.0 - out));
    assert_eq!(on, Some(cloud), "on a bump's outer part");
    let past = (164.5, 320.0 - reach - 1.0);
    assert_eq!(clicked(&mut app, &ctx, past), None, "past its bumps");
}

/// A comment made for [`the_arrow_offers_what_each_kind_of_comment_can_do`].
type Make = fn(&mut Pdf) -> (u32, u16);

/// A kind of comment, how it is made, a point over it, and the cursors over it, just inside
/// its box's corner and above it.
type Case = (&'static str, Make, (f32, f32), [CursorIcon; 3]);

/// A red rectangle [200, 300, 400, 400].
fn rectangle(pdf: &mut Pdf) -> (u32, u16) {
    let (red, look) = (Some([1.0, 0.0, 0.0]), ShapeLook::default());
    let own = [200.0, 300.0, 400.0, 400.0];
    (pdf.add_shape_annotation(0, Shape::Rect, own, red, &look, "Tester")).unwrap()
}

/// What the arrow offers over each kind of comment selected: a hand over it when a drag moves
/// it, the resize arrows just inside its box's bottom right corner when its handles resize
/// it, and the turn cursor above it when it has a turn handle. Text markup stays on its
/// text; a note keeps its size and a line has its ends instead of a box's handles; a
/// redaction mark over several lines follows them; a stamp and a mark aren't turned; a
/// locked comment offers nothing.
#[test]
fn the_arrow_offers_what_each_kind_of_comment_can_do() {
    use CursorIcon::{Default as No, Grab, ResizeNwSe as Resize};
    let cases: [Case; 14] = [
        (
            "highlight",
            |pdf| {
                let lines = [[200.0, 300.0, 400.0, 320.0]];
                let kind = AnnotKind::Highlight;
                (pdf.add_markup(0, &kind, &lines, [1.0, 1.0, 0.0], "Tester")).unwrap()
            },
            (300.0, 310.0),
            [No, No, No],
        ),
        (
            "note",
            |pdf| (pdf.add_note(0, (300.0, 350.0), [1.0, 0.8, 0.0], "Walrus", "Tester")).unwrap(),
            (300.0, 350.0),
            [Grab, Grab, No],
        ),
        (
            "text box",
            |pdf| {
                let (b, style) = ([200.0, 300.0, 400.0, 360.0], TextStyle::default());
                (pdf.add_text_box(0, b, "Walrus", &style, "Tester")).unwrap()
            },
            (300.0, 330.0),
            [Grab, Resize, TURN],
        ),
        (
            "callout",
            |pdf| {
                let (b, style) = ([200.0, 300.0, 400.0, 360.0], TextStyle::default());
                (pdf.add_callout(0, (100.0, 450.0), b, "Walrus", &style, true, "Tester")).unwrap()
            },
            (300.0, 330.0),
            [Grab, Resize, TURN],
        ),
        ("rectangle", rectangle, (300.0, 350.0), [Grab, Resize, TURN]),
        (
            "ellipse",
            |pdf| {
                let (red, look) = (Some([1.0, 0.0, 0.0]), ShapeLook::default());
                let own = [200.0, 300.0, 400.0, 400.0];
                (pdf.add_shape_annotation(0, Shape::Ellipse, own, red, &look, "Tester")).unwrap()
            },
            (300.0, 350.0),
            [Grab, Resize, TURN],
        ),
        (
            "line",
            |pdf| {
                let (red, look) = (Some([1.0, 0.0, 0.0]), ShapeLook::default());
                let ends = [100.0, 400.0, 300.0, 300.0];
                (pdf.add_shape_annotation(0, Shape::Line, ends, red, &look, "Tester")).unwrap()
            },
            (200.0, 350.0),
            [Grab, No, No],
        ),
        (
            "polygon",
            |pdf| {
                let (red, look) = (Some([1.0, 0.0, 0.0]), ShapeLook::default());
                let corners = [(200.0, 300.0), (400.0, 300.0), (300.0, 450.0)];
                (pdf.add_polygon(0, &corners, true, red, &look, "Tester")).unwrap()
            },
            (300.0, 350.0),
            [Grab, Resize, TURN],
        ),
        (
            "polyline",
            |pdf| {
                let (red, look) = (Some([1.0, 0.0, 0.0]), ShapeLook::default());
                let points = [(100.0, 300.0), (200.0, 350.0), (300.0, 300.0)];
                (pdf.add_polygon(0, &points, false, red, &look, "Tester")).unwrap()
            },
            (150.0, 325.0),
            [Grab, Resize, TURN],
        ),
        (
            "drawing",
            |pdf| {
                let stroke = vec![(100.0, 300.0), (200.0, 350.0), (300.0, 300.0)];
                (pdf.add_ink(0, &[stroke], [0.0; 3], 2.0, "Tester")).unwrap()
            },
            (150.0, 325.0),
            [Grab, Resize, TURN],
        ),
        (
            "stamp",
            |pdf| {
                let stamp = Stamp::Text {
                    kind: StampKind::Approved,
                    name_and_date: false,
                };
                let place = StampPlace::Fill([200.0, 300.0, 400.0, 400.0]);
                (pdf.add_stamp(0, &stamp, place, "Tester")).unwrap()
            },
            (300.0, 350.0),
            [Grab, Resize, No],
        ),
        (
            "redaction mark",
            |pdf| (pdf.add_redaction_mark(0, &[[200.0, 300.0, 400.0, 320.0]], "Tester")).unwrap(),
            (300.0, 310.0),
            [Grab, Resize, No],
        ),
        (
            "redaction mark over two lines",
            |pdf| {
                let areas = [[200.0, 300.0, 400.0, 320.0], [200.0, 340.0, 400.0, 360.0]];
                (pdf.add_redaction_mark(0, &areas, "Tester")).unwrap()
            },
            // No handle at its box's corner, which is off its areas.
            (300.0, 310.0),
            [Grab, No, No],
        ),
        (
            "locked rectangle",
            |pdf| {
                let id = rectangle(pdf);
                flag(pdf, id, 132);
                id
            },
            (300.0, 350.0),
            [No, No, No],
        ),
    ];
    for (kind, make, body, [over, corner, above]) in cases {
        let (ctx, mut app, id) = comment_tab(make);
        let (_, k) = page_on_screen(&mut app, &ctx);
        let b = app.tabs[0].pdf.annotation(id).unwrap().frame;
        let knob = ((b[0] + b[2]) / 2.0, b[1] - 22.0 / k);
        for (what, at, cursor) in [
            ("over it", body, over),
            ("at its box's corner", (b[2] - 1.0, b[3] - 1.0), corner),
            ("above it", knob, above),
        ] {
            let shown = cursor_at(&mut app, &ctx, at);
            assert_eq!(shown, cursor, "{kind}, {what}, at {at:?}");
        }
    }
}

/// A double-click types in a note or a text box, but not in a locked text box, which stays
/// selected.
#[test]
fn a_double_click_types_in_a_text_box_unless_it_is_locked() {
    let b = [200.0, 300.0, 400.0, 360.0];
    for (what, locked, note) in [
        ("a text box", false, false),
        ("a locked text box", true, false),
        ("a note", false, true),
    ] {
        let (ctx, mut app, id) = comment_tab(|pdf| {
            let id = match note {
                true => pdf.add_note(0, (300.0, 330.0), [1.0, 0.8, 0.0], "Walrus", "Tester"),
                false => pdf.add_text_box(0, b, "Walrus", &TextStyle::default(), "Tester"),
            };
            let id = id.unwrap();
            if locked {
                flag(pdf, id, 132);
            }
            id
        });
        app.tabs[0].ed.selection = Selection::None;
        double_click_at(&mut app, &ctx, (300.0, 330.0));
        let typing = app.tabs[0].ed.writing.as_ref().and_then(|w| w.id);
        assert_eq!(typing, (!locked).then_some(id), "{what}");
        let selected = app.tabs[0].ed.selection.annot().map(|(_, id)| id);
        let either = selected.or(typing);
        assert_eq!(either, Some(id), "{what}: neither typed in nor selected");
    }
}
