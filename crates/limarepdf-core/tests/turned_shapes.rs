//! Turning comments (#247): text boxes by quarter turns, through their `/Rotate`; rectangles
//! and ellipses by any angle, written off a quarter turn as polygons (a rectangle's corners,
//! an ellipse's outline within a quarter point) that every reader draws turned, with
//! LimarePDF's own record keeping them rectangles and ellipses here, and back to `/Square` and
//! `/Circle` at a quarter turn. Saved and read back, drawn where they are turned, resized along
//! their own sides, on turned pages, flattened, redacted, and drawn by Poppler as LimarePDF
//! draws them.

use crate::common::saved::Saved;
use crate::common::{seeds, tool};
use limarepdf_core::frame;
use limarepdf_core::render::{self, Renderer};
use limarepdf_core::{AnnotKind, Pdf, Shape, ShapeLook, TextStyle};
use lopdf::{Dictionary, Object};

const RED: [f32; 3] = [0.9, 0.0, 0.0];
const YELLOW: [f32; 3] = [1.0, 1.0, 0.0];
/// A rectangle's box, shown, and its middle.
const BOX: [f32; 4] = [100.0, 60.0, 200.0, 140.0];
const MIDDLE: (f32, f32) = (150.0, 100.0);
/// An ellipse's box, shown, about the same middle.
const OVAL: [f32; 4] = [60.0, 70.0, 240.0, 130.0];

/// One 300 × 200 page.
fn page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    p
}

/// A rectangle or ellipse in `rect`, outlined red 2 points wide and filled yellow, by Sam,
/// with the comment `words`.
fn shape(p: &mut Pdf, s: Shape, rect: [f32; 4], words: &str) -> (u32, u16) {
    let look = ShapeLook {
        fill: Some(YELLOW),
        width: 2.0,
        ..ShapeLook::default()
    };
    let id = (p.add_shape_annotation(0, s, rect, Some(RED), &look, "Sam")).unwrap();
    p.set_annotation(id, Some(RED), 1.0, words).unwrap();
    id
}

/// The first page as printed and exported, 1 px per point.
fn shot(p: &mut Pdf) -> render::Bitmap {
    let hp = render::load(p.render_snapshot().unwrap(), None).unwrap();
    Renderer::new(&hp).render(0, 1.0).unwrap()
}

/// The pixel at (`x`, `y`), in displayed points.
fn px(b: &render::Bitmap, (x, y): (f32, f32)) -> [u8; 3] {
    let i = (y as usize * b.width + x as usize) * 4;
    [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2]]
}

fn yellow(c: [u8; 3]) -> bool {
    c[0] > 200 && c[1] > 200 && c[2] < 80
}

fn white(c: [u8; 3]) -> bool {
    c.iter().all(|&v| v > 240)
}

/// Whether there is red ink within a pixel or so of `at`.
fn red_near(b: &render::Bitmap, at: (f32, f32)) -> bool {
    (-1..=1).any(|dy| {
        (-1..=1).any(|dx| {
            let c = px(b, (at.0 + dx as f32, at.1 + dy as f32));
            c[0] > 150 && c[1] < 120 && c[2] < 120
        })
    })
}

fn dict(p: &Pdf, id: (u32, u16)) -> &Dictionary {
    p.doc.get_dictionary(id).unwrap()
}

fn subtype(p: &Pdf, id: (u32, u16)) -> Vec<u8> {
    let s = dict(p, id).get(b"Subtype").unwrap();
    s.as_name().unwrap().to_vec()
}

/// The numbers of an array entry.
fn numbers(d: &Dictionary, key: &[u8]) -> Vec<f32> {
    let v = d.get(key).unwrap().as_array().unwrap();
    v.iter().map(|o| o.as_float().unwrap()).collect()
}

/// A polygon's points as shown on a 200-point-high unturned page.
fn shown_vertices(p: &Pdf, id: (u32, u16)) -> Vec<(f32, f32)> {
    let v = numbers(dict(p, id), b"Vertices");
    v.chunks(2).map(|c| (c[0], 200.0 - c[1])).collect()
}

fn near(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

fn same_box(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(&x, y)| near(x, y, 0.01))
}

/// The drawing LimarePDF gave the annotation, decoded.
fn drawing(p: &Pdf, id: (u32, u16)) -> String {
    let ap = dict(p, id).get(b"AP").unwrap().as_dict().unwrap();
    let n = ap.get(b"N").unwrap().as_reference().unwrap();
    let s = p.doc.get_object(n).unwrap().as_stream().unwrap();
    String::from_utf8_lossy(&s.get_plain_content().unwrap()).into_owned()
}

/// How many times the drawing uses operator `op` (as the last word of a line).
fn ops(drawing: &str, op: &str) -> usize {
    (drawing.lines())
        .filter(|l| l.split_whitespace().last() == Some(op))
        .count()
}

/// A rectangle turned 30° clockwise is a polygon of its four corners turned about its middle,
/// with its look, comment, name and reply; LimarePDF lists it as the rectangle it is, its own
/// box and turn, and draws it there, filled, its old corners bare. Saved and read back it is
/// still so; turned back it is `/Square` again, where it was, without its points or record.
#[test]
fn a_rectangle_turned_is_a_polygon_kept_a_rectangle_here() {
    let mut p = page();
    let id = shape(&mut p, Shape::Rect, BOX, "WALRUS-BOX");
    let name = dict(&p, id).get(b"NM").unwrap().clone();
    p.add_reply(id, "WALRUS-REPLY", "Jo").unwrap();
    p.rotate_annotation(0, id, 30.0).unwrap();
    seeds::pdf(&p);
    let saved = Saved::of(&mut p);
    saved.assert_kept(&["WALRUS-BOX", "WALRUS-REPLY"]);
    let mut back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    for q in [&mut p, &mut back] {
        assert_eq!(subtype(q, id), b"Polygon");
        let d = dict(q, id);
        assert_eq!(d.get(b"NM").unwrap(), &name);
        assert!(d.has(b"IC") && !d.has(b"RD"));
        // The corners of the box the line runs along, 1 point inside it, turned.
        let outline = [101.0, 61.0, 199.0, 139.0];
        let want = frame::corners(outline, 30.0);
        let got = shown_vertices(q, id);
        assert_eq!(got.len(), 4, "{got:?}");
        for w in want {
            let at = |g: &&(f32, f32)| near(g.0, w.0, 0.01) && near(g.1, w.1, 0.01);
            let found = got.iter().any(|g| at(&g));
            assert!(found, "{w:?} not among {got:?}");
        }
        let list = q.annotations();
        let a = list.iter().find(|a| a.id == id).unwrap();
        assert_eq!(a.kind, AnnotKind::Square);
        assert_eq!(a.label(), "Rectangle");
        assert!(near(a.turn, 30.0, 0.01), "{}", a.turn);
        assert!(same_box(a.frame, BOX), "{:?}", a.frame);
        assert!(a.paths.is_empty(), "{:?}", a.paths);
        let s = a.shape.unwrap();
        assert_eq!((s.fill, s.width, s.cloudy), (Some(YELLOW), 2.0, false));
        assert_eq!(a.contents, "WALRUS-BOX");
        let reply = list.iter().find(|r| r.contents == "WALRUS-REPLY").unwrap();
        assert_eq!(reply.reply_to, Some(id));
        // Its box holds the turned corners and their line.
        let b = frame::bounds(BOX, 30.0);
        let held = a.bbox[0] <= b[0] && a.bbox[1] <= b[1] && a.bbox[2] >= b[2] && a.bbox[3] >= b[3];
        assert!(held, "{:?} {b:?}", a.bbox);
    }
    let bmp = shot(&mut back);
    assert!(yellow(px(&bmp, MIDDLE)), "not filled");
    let corner = frame::turned((101.0, 61.0), MIDDLE, 30.0);
    assert!(red_near(&bmp, corner), "no corner at {corner:?}");
    let old = (102.0, 62.0);
    assert!(!frame::contains(BOX, 30.0, old, 1.0));
    assert!(white(px(&bmp, old)), "drawn upright");
    // Turned back, a rectangle where it was.
    back.rotate_annotation(0, id, -30.0).unwrap();
    assert_eq!(subtype(&back, id), b"Square");
    let d = dict(&back, id);
    assert!(!d.has(b"Vertices") && !d.has(b"PieceInfo") && !d.has(b"IT"));
    let r = numbers(d, b"Rect");
    let shown = [r[0], 200.0 - r[3], r[2], 200.0 - r[1]];
    assert!(same_box(shown, BOX), "{r:?}");
    let a = back.annotation(id).unwrap();
    assert_eq!((a.turn, a.frame), (0.0, a.bbox));
    assert!(same_box(a.bbox, BOX), "{:?}", a.bbox);
}

/// A quarter turn leaves a rectangle a `/Square`, its sides swapped about its middle; turned
/// on to 30° and on by 60° more it is a `/Square` again.
#[test]
fn a_quarter_turn_keeps_a_rectangle_a_square() {
    let mut p = page();
    let id = shape(&mut p, Shape::Rect, BOX, "");
    p.rotate_annotation(0, id, 90.0).unwrap();
    assert_eq!(subtype(&p, id), b"Square");
    let swapped = [110.0, 50.0, 190.0, 150.0];
    let a = p.annotation(id).unwrap();
    assert!(same_box(a.bbox, swapped), "{:?}", a.bbox);
    assert_eq!(a.turn, 0.0);
    p.rotate_annotation(0, id, 30.0).unwrap();
    assert_eq!(subtype(&p, id), b"Polygon");
    p.rotate_annotation(0, id, 60.0).unwrap();
    assert_eq!(subtype(&p, id), b"Square");
    let a = p.annotation(id).unwrap();
    assert!(same_box(a.bbox, BOX), "{:?}", a.bbox);
}

/// An ellipse turned 20° is written as its outline in points, every side within a quarter
/// point of the ellipse its line runs along, which LimarePDF draws as a true ellipse (curves,
/// not the sides) where it is turned; it is listed as the ellipse it is.
#[test]
fn an_ellipse_turned_is_written_within_a_quarter_point_and_drawn_true() {
    let mut p = page();
    let id = shape(&mut p, Shape::Ellipse, OVAL, "");
    p.rotate_annotation(0, id, 20.0).unwrap();
    seeds::pdf(&p);
    assert_eq!(subtype(&p, id), b"Polygon");
    let (a, b) = (89.0, 29.0);
    // Each point as the ellipse has it unturned: where it is along it, and how far from it.
    let out = |q: (f32, f32)| {
        let (x, y) = frame::turned(q, MIDDLE, -20.0);
        let (x, y) = (f64::from(x - MIDDLE.0), f64::from(y - MIDDLE.1));
        let rho = ((x / a).powi(2) + (y / b).powi(2)).sqrt();
        (x.hypot(y), rho)
    };
    let v = shown_vertices(&p, id);
    assert!(v.len() >= 16, "{} points", v.len());
    for (i, &q) in v.iter().enumerate() {
        let (_, rho) = out(q);
        assert!((rho - 1.0).abs() < 1e-3, "point {i} {q:?} off it: {rho}");
        let n = v[(i + 1) % v.len()];
        let mid = ((q.0 + n.0) / 2.0, (q.1 + n.1) / 2.0);
        let (len, rho) = out(mid);
        let off = len * (1.0 / rho - 1.0);
        assert!(off <= 0.25, "side {i} is {off} inside the ellipse");
    }
    let a = p.annotation(id).unwrap();
    assert_eq!(a.kind, AnnotKind::Circle);
    // Named as the tools name it, not by its PDF type.
    assert_eq!(a.label(), "Ellipse");
    assert!(near(a.turn, 20.0, 0.01) && same_box(a.frame, OVAL), "{a:?}");
    let drawn = drawing(&p, id);
    assert!(ops(&drawn, "c") >= 4 && ops(&drawn, "l") == 0, "{drawn}");
    let bmp = shot(&mut p);
    assert!(yellow(px(&bmp, MIDDLE)));
    let end = frame::turned((236.0, 100.0), MIDDLE, 20.0);
    assert!(yellow(px(&bmp, end)), "its far end not turned to {end:?}");
    assert!(white(px(&bmp, (236.0, 100.0))), "drawn upright");
}

/// A rectangle turned on a turned page turns as the page is shown; the page turned again, it
/// turns with the page, still a rectangle, as its record is kept in the page's own space.
#[test]
fn turned_shapes_stay_rectangles_when_their_page_turns() {
    let mut p = page();
    p.rotate_pages(&[0], 90).unwrap();
    // Shown 200 wide and 300 high.
    let r = [50.0, 100.0, 150.0, 160.0];
    let id = shape(&mut p, Shape::Rect, r, "");
    let a = p.annotation(id).unwrap();
    assert_eq!((a.turn, a.frame), (0.0, a.bbox));
    p.rotate_annotation(0, id, 30.0).unwrap();
    let a = p.annotation(id).unwrap();
    assert_eq!(a.kind, AnnotKind::Square);
    assert!(near(a.turn, 30.0, 0.01) && same_box(a.frame, r), "{a:?}");
    p.rotate_pages(&[0], 90).unwrap();
    let a = p.annotation(id).unwrap();
    assert_eq!(a.kind, AnnotKind::Square, "no longer a rectangle");
    assert!(near(a.turn, 120.0, 0.01), "{}", a.turn);
    let (w, h) = (a.frame[2] - a.frame[0], a.frame[3] - a.frame[1]);
    assert!(near(w, 100.0, 0.01) && near(h, 60.0, 0.01), "{:?}", a.frame);
}

/// A turned rectangle and ellipse are resized along their own sides: their own box becomes
/// the one given, at the turn given.
#[test]
fn turned_shapes_are_resized_along_their_own_sides() {
    let mut p = page();
    for s in [Shape::Rect, Shape::Ellipse] {
        let id = shape(&mut p, s, BOX, "");
        p.rotate_annotation(0, id, 30.0).unwrap();
        let wider = [90.0, 70.0, 210.0, 130.0];
        p.set_shape_frame(0, id, wider, 30.0).unwrap();
        let a = p.annotation(id).unwrap();
        let resized = near(a.turn, 30.0, 0.01) && same_box(a.frame, wider);
        assert!(resized, "{s:?}: {a:?}");
        // At a quarter turn, upright again.
        p.set_shape_frame(0, id, wider, 90.0).unwrap();
        let a = p.annotation(id).unwrap();
        let upright = [120.0, 40.0, 180.0, 160.0];
        assert!(a.turn == 0.0 && same_box(a.bbox, upright), "{s:?}: {a:?}");
    }
    let line = p.add_shape_annotation(0, Shape::Line, BOX, Some(RED), &ShapeLook::default(), "");
    assert!(p.set_shape_frame(0, line.unwrap(), BOX, 30.0).is_err());
}

/// Another app moving one corner of a turned rectangle makes it a plain polygon, its points
/// listed; moving it all keeps it a rectangle. LimarePDF moving one of its points does the same,
/// its record gone with it.
#[test]
fn a_turned_rectangle_with_a_corner_moved_is_a_plain_polygon() {
    let mut p = page();
    let id = shape(&mut p, Shape::Rect, BOX, "");
    p.rotate_annotation(0, id, 30.0).unwrap();
    let set = |p: &mut Pdf, by: &dyn Fn(usize, f32) -> f32| {
        let v = numbers(dict(p, id), b"Vertices");
        let v = v.iter().enumerate().map(|(i, &x)| by(i, x).into());
        let v: Vec<Object> = v.collect();
        p.doc.get_dictionary_mut(id).unwrap().set("Vertices", v);
    };
    // All of it moved 10 points right.
    set(&mut p, &|i, x| if i % 2 == 0 { x + 10.0 } else { x });
    let a = p.annotation(id).unwrap();
    assert_eq!(a.kind, AnnotKind::Square);
    assert!(near(a.frame[0], 110.0, 0.01), "{:?}", a.frame);
    // One corner moved.
    set(&mut p, &|i, x| if i == 0 { x + 5.0 } else { x });
    seeds::pdf(&p);
    let a = p.annotation(id).unwrap();
    assert_eq!(a.kind, AnnotKind::Polygon);
    assert_eq!(a.label(), "Polygon");
    assert_eq!((a.paths.len(), a.paths[0].len(), a.turn), (1, 4, 0.0));
    // LimarePDF's own polygon editing.
    let id = shape(&mut p, Shape::Rect, BOX, "");
    p.rotate_annotation(0, id, 30.0).unwrap();
    let mut pts = shown_vertices(&p, id);
    pts[0].0 += 5.0;
    p.set_vertices(0, id, &pts).unwrap();
    assert!(!dict(&p, id).has(b"PieceInfo"));
    assert_eq!(p.annotation(id).unwrap().kind, AnnotKind::Polygon);
}

/// A cloudy rectangle turned is a cloud of its corners (`/IT /PolygonCloud`), its bumps
/// kept, still a rectangle with a cloudy border here; back upright, a `/Square` with a cloudy
/// border and no cloud's intent.
#[test]
fn a_turned_cloudy_rectangle_keeps_its_bumps() {
    let mut p = page();
    let look = ShapeLook {
        cloudy: true,
        ..ShapeLook::default()
    };
    let id = (p.add_shape_annotation(0, Shape::Rect, BOX, Some(RED), &look, "")).unwrap();
    p.rotate_annotation(0, id, 30.0).unwrap();
    seeds::pdf(&p);
    let d = dict(&p, id);
    assert_eq!(subtype(&p, id), b"Polygon");
    assert_eq!(d.get(b"IT").unwrap().as_name().unwrap(), b"PolygonCloud");
    assert!(d.has(b"BE"));
    let a = p.annotation(id).unwrap();
    assert!(a.shape.unwrap().cloudy && !a.cloud(), "{a:?}");
    assert_eq!(a.label(), "Rectangle");
    assert!(same_box(a.frame, BOX), "{:?}", a.frame);
    // Bumps reach the box's turned top side, not past it.
    let bmp = shot(&mut p);
    let along = |y: f32| {
        (110..190)
            .filter(|&x| red_near(&bmp, frame::turned((x as f32, y), MIDDLE, 30.0)))
            .count()
    };
    assert!(along(61.5) > 10, "no bumps along the side: {}", along(61.5));
    assert_eq!(along(57.0), 0, "bumps past the side");
    p.rotate_annotation(0, id, -30.0).unwrap();
    let d = dict(&p, id);
    assert_eq!(subtype(&p, id), b"Square");
    assert!(d.has(b"BE") && !d.has(b"IT"));
}

/// A text box turns by quarter turns, about the middle of its box, its `/Rotate` taken round
/// with it, its text read along its turn; listed with its turn and own box. Another angle is
/// refused, with nothing changed. On a turned page, it starts upright as shown.
#[test]
fn a_text_box_turns_by_quarter_turns() {
    let mut p = page();
    let style = TextStyle {
        size: 20.0,
        color: RED,
        ..TextStyle::default()
    };
    let r = [60.0, 80.0, 220.0, 120.0];
    let id = p.add_text_box(0, r, "WALRUS", &style, "Sam").unwrap();
    let inked = |bmp: &render::Bitmap, x0: usize, y0: usize, x1: usize, y1: usize| {
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| red_near(bmp, (x as f32, y as f32)))
            .count()
    };
    let before = shot(&mut p);
    assert!(inked(&before, 60, 80, 220, 120) > 30, "no text in the box");
    p.rotate_annotation(0, id, 90.0).unwrap();
    assert_eq!(dict(&p, id).get(b"Rotate").unwrap().as_i64().unwrap(), 270);
    let a = p.annotation(id).unwrap();
    let turned = [120.0, 20.0, 160.0, 180.0];
    assert!(same_box(a.bbox, turned), "{:?}", a.bbox);
    assert!(near(a.turn, 90.0, 0.01) && same_box(frame::bounds(a.frame, a.turn), turned));
    // Its text runs down the turned box, from its top.
    let bmp = shot(&mut p);
    assert!(inked(&bmp, 122, 22, 158, 90) > 30, "no text down the box");
    assert_eq!(inked(&bmp, 60, 82, 118, 118), 0, "text left where it was");
    let back = Saved::of(&mut p);
    let back = Pdf::from_bytes(&back.bytes, None).unwrap();
    assert!(near(back.annotation(id).unwrap().turn, 90.0, 0.01));
    let was = p.state_before();
    assert!(p.rotate_annotation(0, id, 45.0).is_err());
    assert_eq!(p.state_since(&was), []);
    p.rotate_annotation(0, id, -90.0).unwrap();
    let a = p.annotation(id).unwrap();
    assert!(a.turn == 0.0 && same_box(a.bbox, r), "{a:?}");
    // On a page turned a quarter, a new one reads upright as shown.
    let mut p = page();
    p.rotate_pages(&[0], 90).unwrap();
    let r = [20.0, 40.0, 180.0, 80.0];
    let id = p.add_text_box(0, r, "W", &style, "").unwrap();
    assert_eq!(p.annotation(id).unwrap().turn, 0.0);
    p.rotate_annotation(0, id, 180.0).unwrap();
    assert_eq!(dict(&p, id).get(b"Rotate").unwrap().as_i64().unwrap(), 270);
    assert!(near(p.annotation(id).unwrap().turn, 180.0, 0.01));
}

/// Typing in a turned text box keeps its turn, and it grows along its own lines' way.
#[test]
fn a_turned_text_box_keeps_its_turn_when_its_text_changes() {
    let mut p = page();
    let r = [60.0, 80.0, 220.0, 120.0];
    let style = TextStyle::default();
    let id = p.add_text_box(0, r, "W", &style, "").unwrap();
    p.rotate_annotation(0, id, 90.0).unwrap();
    let long = "WALRUS ".repeat(20);
    p.set_annotation(id, None, 1.0, &long).unwrap();
    let a = p.annotation(id).unwrap();
    assert!(near(a.turn, 90.0, 0.01), "{}", a.turn);
    // Grown leftward as shown: down its turned lines.
    let grown = a.bbox[0] < 119.0 && near(a.bbox[2], 160.0, 0.01);
    assert!(grown, "{:?}", a.bbox);
}

/// Drawings, polygons and polylines turn about their middle as they did, and other kinds
/// aren't turned.
#[test]
fn drawings_polygons_and_polylines_turn_as_they_did() {
    let mut p = page();
    let id = p
        .add_ink(0, &[vec![(50.0, 100.0), (150.0, 100.0)]], [0.0; 3], 2.0, "")
        .unwrap();
    p.rotate_annotation(0, id, 90.0).unwrap();
    let s = &p.annotation(id).unwrap().paths[0];
    let at = |q: (f32, f32), x, y| near(q.0, x, 0.01) && near(q.1, y, 0.01);
    assert!(at(s[0], 100.0, 50.0) && at(s[1], 100.0, 150.0), "{s:?}");
    let tri = [(50.0, 150.0), (100.0, 50.0), (150.0, 150.0)];
    let id = (p.add_polygon(0, &tri, true, None, &ShapeLook::default(), "")).unwrap();
    p.rotate_annotation(0, id, 180.0).unwrap();
    let s = &p.annotation(id).unwrap().paths[0];
    assert!(at(s[1], 100.0, 150.0), "{s:?}");
    let note = p.add_note(0, (20.0, 20.0), RED, "", "").unwrap();
    assert!(p.rotate_annotation(0, note, 90.0).is_err());
    assert!(p.rotate_annotation(0, (999, 0), 90.0).is_err());
}

/// Flattened, turned shapes and a turned text box are drawn into the page as they looked.
#[test]
fn flattening_draws_turned_shapes_into_the_page() {
    let mut p = page();
    let rect = shape(&mut p, Shape::Rect, BOX, "");
    p.rotate_annotation(0, rect, 30.0).unwrap();
    let oval = shape(&mut p, Shape::Ellipse, [20.0, 150.0, 120.0, 190.0], "");
    p.rotate_annotation(0, oval, -15.0).unwrap();
    let before = shot(&mut p);
    p.flatten_annotations(None).unwrap();
    assert!(p.annotations().is_empty());
    let after = shot(&mut p);
    let corner = frame::turned((101.0, 61.0), MIDDLE, 30.0);
    for at in [MIDDLE, corner, (70.0, 170.0), (102.0, 62.0)] {
        assert_eq!(px(&after, at), px(&before, at), "at {at:?}");
    }
}

/// A redaction mark over part of a turned rectangle removes it and its comment from the
/// saved file.
#[test]
fn redacting_over_a_turned_rectangle_removes_it() {
    let mut p = page();
    let id = shape(&mut p, Shape::Rect, BOX, "WALRUS-TURNED");
    p.rotate_annotation(0, id, 30.0).unwrap();
    p.redact(&[(0, [140.0, 90.0, 160.0, 110.0])]).unwrap();
    assert!(p.annotations().is_empty());
    Saved::of(&mut p).assert_gone(&["WALRUS-TURNED"]);
}

/// Poppler draws LimarePDF's turned rectangle and ellipse where LimarePDF does: filled at
/// their middles, the rectangle's corner turned, the ellipse's far end turned, neither left
/// upright. Opt-in: needs `pdftoppm`.
#[test]
#[ignore]
fn cross_check_turned_shapes_with_poppler() {
    let mut p = page();
    let rect = shape(&mut p, Shape::Rect, BOX, "");
    p.rotate_annotation(0, rect, 30.0).unwrap();
    let oval = shape(&mut p, Shape::Ellipse, [20.0, 150.0, 120.0, 190.0], "");
    p.rotate_annotation(0, oval, -15.0).unwrap();
    let dir = tool::Scratch::new("turned-shapes");
    let path = dir.join("turned.pdf");
    std::fs::write(&path, p.to_bytes().unwrap()).unwrap();
    let stem = dir.join("turned");
    let mut run = std::process::Command::new("pdftoppm");
    run.args(["-r", "72", "-singlefile", "-png"]);
    run.arg(&path).arg(&stem);
    let ok = tool::output(&mut run).expect("pdftoppm").status.success();
    assert!(ok);
    let img = image::open(stem.with_extension("png")).unwrap().to_rgb8();
    let at = |q: (f32, f32)| img.get_pixel(q.0 as u32, q.1 as u32).0;
    assert!(yellow(at(MIDDLE)) && yellow(at((70.0, 170.0))));
    assert!(white(at((102.0, 62.0))), "the rectangle drawn upright");
    let end = frame::turned((116.0, 170.0), (70.0, 170.0), -15.0);
    assert!(yellow(at(end)), "the ellipse's end not at {end:?}");
    assert!(white(at((117.0, 170.0))), "the ellipse drawn upright");
}
