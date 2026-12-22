//! Polygons, clouds and polylines (#243 in part), as Acrobat's Polygon, Cloud and Polyline
//! tools make them: made through their points, saved and read back, drawn where their
//! points put them (a cloud's bumps outside its corners, a polyline's arrowhead at its last
//! point), their points moved, added and taken away, turned, restyled, stretched, flattened
//! and redacted.

use crate::common::saved::Saved;
use crate::common::{seeds, tool};
use limarepdf_core::render::{self, Renderer};
use limarepdf_core::{AnnotKind, Pdf, Shape, ShapeLook};
use lopdf::{Dictionary, Object};

const BLACK: [f32; 3] = [0.0; 3];
const RED: [f32; 3] = [0.9, 0.0, 0.0];
const BLUE: [f32; 3] = [0.0, 0.0, 0.9];
const YELLOW: [f32; 3] = [1.0, 1.0, 0.0];
const TRIANGLE: [(f32, f32); 3] = [(50.0, 150.0), (100.0, 50.0), (150.0, 150.0)];
const BOX: [(f32, f32); 4] = [(180.0, 40.0), (280.0, 40.0), (280.0, 120.0), (180.0, 120.0)];
const ZIGZAG: [(f32, f32); 3] = [(20.0, 180.0), (120.0, 170.0), (220.0, 190.0)];
/// Above the polyline near its end, where its arrowhead's upper side is.
const WING: [usize; 4] = [206, 178, 214, 185];

/// One 300 × 200 page.
fn page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    p
}

/// A look `width` points wide, filled with `fill`, with an arrowhead or a cloudy border.
fn look(width: f32, fill: Option<[f32; 3]>, arrow: bool, cloudy: bool) -> ShapeLook {
    ShapeLook {
        fill,
        width,
        arrow,
        cloudy,
    }
}

/// A polygon (`closed`) or polyline through `points` on page 1, in `color`, by Sam.
fn draw(p: &mut Pdf, points: &[(f32, f32)], closed: bool, c: [f32; 3], l: ShapeLook) -> (u32, u16) {
    (p.add_polygon(0, points, closed, Some(c), &l, "Sam")).unwrap()
}

/// The page with a yellow triangle outlined in black, a red cloud round `BOX` and a blue
/// polyline with an arrowhead, by Sam; their ids.
fn three() -> (Pdf, [(u32, u16); 3]) {
    let mut p = page();
    let filled = look(2.0, Some(YELLOW), false, false);
    let triangle = draw(&mut p, &TRIANGLE, true, BLACK, filled);
    let cloud = draw(&mut p, &BOX, true, RED, look(1.0, None, false, true));
    let line = draw(&mut p, &ZIGZAG, false, BLUE, look(2.0, None, true, false));
    (p, [triangle, cloud, line])
}

/// The first page as printed and exported, 1 px per point.
fn shot(p: &mut Pdf) -> render::Bitmap {
    let hp = render::load(p.render_snapshot().unwrap(), None).unwrap();
    Renderer::new(&hp).render(0, 1.0).unwrap()
}

/// The pixel at (`x`, `y`), in displayed points.
fn px(b: &render::Bitmap, x: usize, y: usize) -> [u8; 3] {
    let i = (y * b.width + x) * 4;
    [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2]]
}

/// Whether `c` is the triangle's yellow.
fn yellow(c: [u8; 3]) -> bool {
    c[0] > 200 && c[1] > 200 && c[2] < 80
}

/// Pixels that aren't white inside `r` (left, top, right, bottom in displayed points).
fn inked(b: &render::Bitmap, r: [usize; 4]) -> usize {
    (r[1]..r[3])
        .flat_map(|y| (r[0]..r[2]).map(move |x| (x, y)))
        .filter(|&(x, y)| px(b, x, y).iter().any(|&c| c < 240))
        .count()
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
}

fn same_points(got: &[(f32, f32)], want: &[(f32, f32)]) -> bool {
    got.len() == want.len() && got.iter().zip(want).all(|(&a, &b)| near(a, b))
}

/// The annotation's dictionary.
fn dict(p: &Pdf, id: (u32, u16)) -> &Dictionary {
    p.doc.get_dictionary(id).unwrap()
}

fn name<'a>(d: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    d.get(key).and_then(Object::as_name).ok()
}

/// Whether the saved file still has an annotation of subtype `sub`.
fn has_subtype(saved: &Saved, sub: &[u8]) -> bool {
    (saved.doc.objects.values())
        .filter_map(|o| o.as_dict().ok())
        .any(|d| name(d, b"Subtype") == Some(sub))
}

/// A triangle, a cloud and a polyline are written as Acrobat writes them: `/Polygon` with
/// `/Vertices` and its fill in `/IC`; a cloud a polygon with a cloudy border (`/BE` style C,
/// intensity 1) and `/IT /PolygonCloud`; `/PolyLine` with an open arrow at its end. Saved and
/// read back, they are listed with their points, looks and names, and drawn where their
/// points put them: the triangle filled inside and nothing outside, the cloud's bumps outside
/// its corners and room for them in its box, the arrowhead at the polyline's last point.
#[test]
fn polygons_clouds_and_polylines_are_made_saved_and_read_back() {
    let (mut p, [triangle, cloud, line]) = three();
    seeds::pdf(&p);
    let saved = Saved::of(&mut p);
    let mut back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    let d = dict(&back, triangle);
    assert_eq!(name(d, b"Subtype"), Some(&b"Polygon"[..]));
    assert!(d.has(b"IC") && !d.has(b"BE") && !d.has(b"IT"));
    let d = dict(&back, cloud);
    assert_eq!(name(d, b"Subtype"), Some(&b"Polygon"[..]));
    assert_eq!(name(d, b"IT"), Some(&b"PolygonCloud"[..]));
    let be = d.get(b"BE").unwrap().as_dict().unwrap();
    assert_eq!(name(be, b"S"), Some(&b"C"[..]));
    assert_eq!(be.get(b"I").unwrap().as_i64().unwrap(), 1);
    let d = dict(&back, line);
    assert_eq!(name(d, b"Subtype"), Some(&b"PolyLine"[..]));
    let le = d.get(b"LE").unwrap().as_array().unwrap();
    let le: Vec<&[u8]> = le.iter().map(|o| o.as_name().unwrap()).collect();
    assert_eq!(le, [&b"None"[..], b"OpenArrow"]);
    for id in [triangle, cloud, line] {
        let ap = dict(&back, id).get(b"AP").unwrap().as_dict().unwrap();
        assert!(ap.has(b"N"), "{id:?} has no drawing");
    }

    let list = back.annotations();
    let get = |id| list.iter().find(|a| a.id == id).unwrap();
    let (t, c, l) = (get(triangle), get(cloud), get(line));
    let kinds = [&t.kind, &c.kind, &l.kind];
    let (polygon, polyline) = (&AnnotKind::Polygon, &AnnotKind::PolyLine);
    assert_eq!(kinds, [polygon, polygon, polyline]);
    let labels = [t.label(), c.label(), l.label()];
    assert_eq!(labels, ["Polygon", "Cloud", "Polyline"]);
    assert!(!t.cloud() && c.cloud() && !l.cloud());
    let filled = look(2.0, Some(YELLOW), false, false);
    assert_eq!(t.shape, Some(filled));
    assert_eq!(c.shape, Some(look(1.0, None, false, true)));
    assert_eq!(l.shape, Some(look(2.0, None, true, false)));
    assert!(same_points(&t.paths[0], &TRIANGLE), "{:?}", t.paths);
    assert!(same_points(&c.paths[0], &BOX), "{:?}", c.paths);
    assert!(same_points(&l.paths[0], &ZIGZAG), "{:?}", l.paths);
    assert_eq!((t.author.as_str(), t.color), ("Sam", Some(BLACK)));
    // The cloud's box has room for its bumps outside its corners.
    let b = c.bbox;
    let room = b[0] <= 175.25 && b[1] <= 35.25 && b[2] >= 284.75 && b[3] >= 124.75;
    assert!(room, "{b:?}");

    let bmp = shot(&mut back);
    let inside = px(&bmp, 100, 120);
    assert!(yellow(inside), "{inside:?}");
    assert_eq!(inked(&bmp, [55, 55, 70, 70]), 0, "outside the triangle");
    let above = inked(&bmp, [190, 34, 270, 39]);
    assert!(above > 20, "bumps above the cloud: {above}");
    let right = inked(&bmp, [281, 50, 286, 110]);
    assert!(right > 20, "bumps right of the cloud: {right}");
    assert_eq!(inked(&bmp, [200, 60, 260, 100]), 0, "the cloud is filled");
    assert!(inked(&bmp, WING) > 3, "no arrowhead");
    // No arrowhead, and none drawn.
    let plain = look(2.0, None, false, false);
    back.set_shape_look(line, &plain).unwrap();
    assert!(!dict(&back, line).has(b"LE"));
    assert_eq!(inked(&shot(&mut back), WING), 0, "an arrowhead");
}

/// A polygon or a polyline with too few points, or points all in one place, isn't made: a
/// polygon needs three corners and a polyline two. A point where the one before it is
/// counts once (a double-click's second press), and a polygon's last where its first is.
#[test]
fn too_few_points_make_nothing_and_repeats_count_once() {
    let mut p = page();
    let l = ShapeLook::default();
    let mut add = |pts: &[(f32, f32)], closed| p.add_polygon(0, pts, closed, None, &l, "");
    let two = [(10.0, 10.0), (50.0, 50.0)];
    assert!(add(&two, true).is_err(), "a polygon of two corners");
    assert!(add(&two[..1], false).is_err(), "a polyline of one point");
    let twice = [(10.0, 10.0), (10.0, 10.0), (50.0, 50.0)];
    assert!(add(&twice, true).is_err(), "a point counted twice");
    let tiny = [(10.0, 10.0), (10.2, 10.0), (10.0, 10.3)];
    assert!(add(&tiny, true).is_err(), "all in one place");
    assert!(add(&two, false).is_ok(), "a polyline of two points");
    let (a, b, c) = ((10.0, 10.0), (60.0, 10.0), (60.0, 60.0));
    let id = add(&[a, b, b, c, a], true).unwrap();
    let made = p.annotation(id).unwrap();
    assert!(same_points(&made.paths[0], &[a, b, c]), "{:?}", made.paths);
}

/// A polygon's corners are moved, added and taken away (as its handles and its Add point and
/// Delete point do), each drawn again where it now is; never below three corners, nor a
/// polyline below two points. A rectangle has no points to set.
#[test]
fn a_polygon_s_points_are_moved_added_and_taken_away() {
    let (mut p, [triangle, _, line]) = three();
    // The top corner pulled up and right, and a fourth corner added.
    let four = [(50.0, 150.0), (110.0, 20.0), (150.0, 150.0), (100.0, 190.0)];
    p.set_vertices(0, triangle, &four).unwrap();
    let a = p.annotation(triangle).unwrap();
    assert!(same_points(&a.paths[0], &four), "{:?}", a.paths);
    assert!(a.bbox[1] < 20.0 && a.bbox[3] > 190.0, "{:?}", a.bbox);
    let bmp = shot(&mut p);
    assert!(yellow(px(&bmp, 100, 175)), "the new corner's part");
    assert!(yellow(px(&bmp, 108, 40)), "the moved corner's part");
    // Back to a triangle; then refused below three.
    p.set_vertices(0, triangle, &four[..3]).unwrap();
    assert_eq!(p.annotation(triangle).unwrap().paths[0].len(), 3);
    let before = p.state_before();
    assert!(p.set_vertices(0, triangle, &four[..2]).is_err());
    assert!(p.set_vertices(0, line, &four[..1]).is_err());
    assert_eq!(p.state_since(&before), []);
    p.set_vertices(0, line, &four[..2]).unwrap();
    assert_eq!(p.annotation(line).unwrap().paths[0].len(), 2);
    let (r, plain) = ([10.0, 10.0, 40.0, 40.0], ShapeLook::default());
    let rect = p.add_shape_annotation(0, Shape::Rect, r, None, &plain, "");
    assert!(p.set_vertices(0, rect.unwrap(), &four).is_err());
}

/// A cloud and a polyline turn about the middle of their points, clockwise as the page is
/// shown, on a turned page too, keeping their looks; their boxes follow.
#[test]
fn polygons_and_polylines_turn_about_their_middle() {
    let mut p = page();
    p.rotate_pages(&[0], 90).unwrap();
    // Shown 200 wide and 300 high.
    let across = [(40.0, 100.0), (160.0, 100.0), (160.0, 120.0)];
    let id = draw(&mut p, &across, true, RED, look(1.0, None, false, true));
    p.rotate_annotation(0, id, 90.0).unwrap();
    let a = p.annotation(id).unwrap();
    // About (100, 110): each point a quarter turn clockwise.
    let turned = [(110.0, 50.0), (110.0, 170.0), (90.0, 170.0)];
    assert!(same_points(&a.paths[0], &turned), "{:?}", a.paths);
    assert!(a.cloud(), "no longer a cloud");
    assert!(a.bbox[0] <= 85.25 && a.bbox[2] >= 114.75, "{:?}", a.bbox);
    let line = draw(&mut p, &across, false, BLUE, look(2.0, None, true, false));
    p.rotate_annotation(0, line, -90.0).unwrap();
    let a = p.annotation(line).unwrap();
    let back = [(90.0, 170.0), (90.0, 50.0), (110.0, 50.0)];
    assert!(same_points(&a.paths[0], &back), "{:?}", a.paths);
    assert!(a.shape.is_some_and(|s| s.arrow));
}

/// A polygon gets a fill and loses it; a cloudy border is put on a polygon (a cloud then,
/// with room in its box for the bumps) and on a rectangle and an ellipse, and taken off
/// again, its `/IT` with it. Another app's cloud keeps its own intensity when only its width
/// changes.
#[test]
fn polygons_are_restyled_and_borders_made_cloudy() {
    let (mut p, [triangle, cloud, _]) = three();
    let was = p.annotation(triangle).unwrap().bbox;
    let cloudy = look(2.0, None, false, true);
    p.set_shape_look(triangle, &cloudy).unwrap();
    let a = p.annotation(triangle).unwrap();
    let s = a.shape.unwrap();
    assert!(a.cloud() && s.fill.is_none(), "{s:?}");
    let it = name(dict(&p, triangle), b"IT");
    assert_eq!(it, Some(&b"PolygonCloud"[..]));
    let b = a.bbox;
    assert!(b[0] < was[0] - 4.0, "no room for the bumps: {b:?}");
    let red = look(2.0, Some(RED), false, false);
    p.set_shape_look(triangle, &red).unwrap();
    let a = p.annotation(triangle).unwrap();
    assert!(!a.cloud() && a.shape.unwrap().fill == Some(RED));
    let d = dict(&p, triangle);
    assert!(!d.has(b"BE") && !d.has(b"IT"));
    assert!((a.bbox[0] - was[0]).abs() < 0.01, "{:?} {was:?}", a.bbox);
    let (r, plain) = ([20.0, 20.0, 120.0, 80.0], ShapeLook::default());
    for shape in [Shape::Rect, Shape::Ellipse] {
        let id = p.add_shape_annotation(0, shape, r, Some(BLACK), &plain, "");
        let id = id.unwrap();
        p.set_shape_look(id, &look(1.0, None, false, true)).unwrap();
        let a = p.annotation(id).unwrap();
        let s = a.shape.unwrap();
        assert!(s.cloudy && !a.cloud(), "{shape:?}: {s:?}");
        assert_eq!(a.bbox, r, "{shape:?}");
        assert!(dict(&p, id).has(b"BE") && !dict(&p, id).has(b"IT"));
        p.set_shape_look(id, &plain).unwrap();
        assert!(!dict(&p, id).has(b"BE"), "{shape:?}");
    }
    // Another app's intensity 2.
    let be = lopdf::dictionary! { "S" => "C", "I" => 2 };
    p.doc.get_dictionary_mut(cloud).unwrap().set("BE", be);
    seeds::pdf(&p);
    let wider = look(3.0, None, false, true);
    p.set_shape_look(cloud, &wider).unwrap();
    let be = dict(&p, cloud).get(b"BE").unwrap().as_dict().unwrap();
    assert_eq!(be.get(b"I").unwrap().as_i64().unwrap(), 2);
}

/// A cloud stretched takes its points along, and its box keeps room for its bumps however
/// small it is made; moved without a change of size, its box is where it was moved.
#[test]
fn a_cloud_stretched_keeps_room_for_its_bumps() {
    let (mut p, [_, cloud, _]) = three();
    let b = p.annotation(cloud).unwrap().bbox;
    let half = [b[0], b[1], (b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
    p.move_annotation(0, cloud, half).unwrap();
    let a = p.annotation(cloud).unwrap();
    let pts = &a.paths[0];
    let x0 = pts.iter().map(|q| q.0).fold(f32::MAX, f32::min);
    let y0 = pts.iter().map(|q| q.1).fold(f32::MAX, f32::min);
    let room = a.bbox[0] <= x0 - 4.75 && a.bbox[1] <= y0 - 4.75;
    assert!(room, "{:?} {pts:?}", a.bbox);
    assert!(pts[1].0 - pts[0].0 < 60.0, "not stretched: {pts:?}");
    let b = a.bbox;
    let moved = [b[0] + 10.0, b[1] + 5.0, b[2] + 10.0, b[3] + 5.0];
    p.move_annotation(0, cloud, moved).unwrap();
    let b = p.annotation(cloud).unwrap().bbox;
    let there = b.iter().zip(moved).all(|(x, y)| (x - y).abs() < 0.01);
    assert!(there, "{b:?}");
}

/// Flattened, they are drawn into the page as they looked, and the saved file, read again,
/// has none left as annotations.
#[test]
fn flattening_draws_them_into_the_page() {
    let (mut p, _) = three();
    let before = shot(&mut p);
    p.flatten_annotations(None).unwrap();
    assert!(p.annotations().is_empty());
    let after = shot(&mut p);
    for (x, y) in [(100, 120), (230, 35), (210, 182), (100, 51)] {
        assert_eq!(px(&after, x, y), px(&before, x, y), "at {x}, {y}");
    }
    let saved = Saved::of(&mut p);
    assert!(!has_subtype(&saved, b"Polygon"));
    assert!(!has_subtype(&saved, b"PolyLine"));
}

/// A redaction mark over part of a polygon's drawing removes it, and over a polyline's
/// line removes that; neither is left in the saved file, nor its comment.
#[test]
fn redacting_over_a_polygon_removes_it() {
    let (mut p, [triangle, cloud, line]) = three();
    let marked = [(triangle, "WALRUS-TRIANGLE"), (line, "WALRUS-ZIGZAG")];
    for (id, words) in marked {
        p.set_annotation(id, Some(BLACK), 1.0, words).unwrap();
    }
    // In displayed points (y down): over the triangle's middle and the polyline's first leg.
    let middle = [90.0, 110.0, 110.0, 130.0];
    let leg = [60.0, 170.0, 80.0, 180.0];
    p.redact(&[(0, middle), (0, leg)]).unwrap();
    let left: Vec<_> = p.annotations().into_iter().map(|a| a.id).collect();
    assert_eq!(left, [cloud]);
    let saved = Saved::of(&mut p);
    saved.assert_gone(&["WALRUS-TRIANGLE", "WALRUS-ZIGZAG"]);
    assert!(!has_subtype(&saved, b"PolyLine"));
}

/// Poppler draws LimarePDF's polygons, clouds and polylines where LimarePDF does: the fill
/// inside the triangle, the cloud's bumps outside its corners, the polyline's arrowhead.
/// Opt-in: needs `pdftoppm`.
#[test]
#[ignore]
fn cross_check_polygons_with_poppler() {
    let (mut p, _) = three();
    let dir = tool::Scratch::new("polygons");
    let path = dir.join("polygons.pdf");
    std::fs::write(&path, p.to_bytes().unwrap()).unwrap();
    let stem = dir.join("polygons");
    let mut run = std::process::Command::new("pdftoppm");
    run.args(["-r", "72", "-singlefile", "-png"]);
    run.arg(&path).arg(&stem);
    let ok = tool::output(&mut run).expect("pdftoppm").status.success();
    assert!(ok);
    let img = image::open(stem.with_extension("png")).unwrap().to_rgb8();
    let inked = |r: [u32; 4]| {
        (r[1]..r[3])
            .flat_map(|y| (r[0]..r[2]).map(move |x| (x, y)))
            .filter(|&(x, y)| img.get_pixel(x, y).0.iter().any(|&c| c < 240))
            .count()
    };
    let inside = img.get_pixel(100, 120).0;
    assert!(yellow(inside), "{inside:?}");
    assert_eq!(inked([55, 55, 70, 70]), 0, "outside the triangle");
    assert!(inked([190, 34, 270, 39]) > 20, "no bumps above the cloud");
    assert_eq!(inked([200, 60, 260, 100]), 0, "the cloud is filled");
    assert!(inked([206, 178, 214, 185]) > 3, "no arrowhead");
}
