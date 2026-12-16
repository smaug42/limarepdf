//! Turning objects (#238): each object's own box (its size as if it weren't turned, about its
//! middle) and its turn on the displayed page, read from how it is drawn; a clip or a soft
//! mask holding only what is moved going with it.

use crate::common;

use common::compare::{differences, Image};
use common::saved::{tools, Saved};
use limarepdf_core::{frame, render, ObjectKind, PageObject, Pdf};
use lopdf::{dictionary, Dictionary, Stream};

/// A US Letter page drawing `content`, with Helvetica as `/F1`, a red picture as `/Im1`, a
/// form of a green 80 by 40 rectangle about its own origin, turned 30° on the displayed page,
/// as `/Fm1`, and the resources `more`.
fn page_with(content: &str, more: Dictionary) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let f1 = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let image = p.doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        },
        vec![255, 0, 0],
    ));
    let (cos, sin) = (30f32.to_radians().cos(), 30f32.to_radians().sin());
    let form = p.doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![(-40).into(), (-20).into(), 40.into(), 20.into()],
            "Matrix" => vec![cos.into(), (-sin).into(), sin.into(), cos.into(), 0.into(), 0.into()],
        },
        b"0 1 0 rg -40 -20 80 40 re f".to_vec(),
    ));
    let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = p.page_ids()[0];
    let mut res = dictionary! {
        "Font" => dictionary! { "F1" => f1 },
        "XObject" => dictionary! { "Im1" => image, "Fm1" => form },
    };
    res.extend(&more);
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set("Resources", res);
    p
}

fn page(content: &str) -> Pdf {
    page_with(content, Dictionary::new())
}

/// The `cm` operands that put a thing's own origin at `(x, y)` on the displayed page (y down)
/// of a US Letter page, turned `deg` degrees clockwise there, its own y up.
fn turned_cm((x, y): (f32, f32), deg: f32) -> String {
    let (sin, cos) = deg.to_radians().sin_cos();
    format!("{cos} {} {sin} {cos} {x} {}", -sin, 792.0 - y)
}

/// That two boxes are the same within `tol` points.
#[track_caller]
fn assert_near(a: [f32; 4], b: [f32; 4], tol: f32) {
    let near = a.iter().zip(&b).all(|(a, b)| (a - b).abs() <= tol);
    assert!(near, "{a:?} is not {b:?}");
}

/// Its turn, within a hundredth of a degree of `deg`.
fn turned(o: &PageObject, deg: f32) -> bool {
    let d = (o.turn - deg).rem_euclid(360.0);
    d.min(360.0 - d) < 0.01
}

/// The size of a box: its width and height.
fn size(b: [f32; 4]) -> (f32, f32) {
    (b[2] - b[0], b[3] - b[1])
}

/// The box `b` turned a quarter about its middle: its width and height swapped.
fn quartered(b: [f32; 4]) -> [f32; 4] {
    let ((cx, cy), (w, h)) = (frame::middle(b), size(b));
    [cx - h / 2.0, cy - w / 2.0, cx + h / 2.0, cy + w / 2.0]
}

/// A picture, a shape, a form and a line, each turned 30°, read turned so, each with its own
/// size about its own middle: the box round it is its own box turned.
#[test]
fn objects_turned_30_degrees_read_so_with_their_own_size() {
    let content = format!(
        "q {} cm 100 0 0 50 -50 -25 cm /Im1 Do Q\n\
         q {} cm 0 0 1 rg -40 -20 80 40 re f Q\n\
         q {} cm 2 w 0 0 1 RG -40 -20 80 40 re S Q\n\
         q 1 0 0 1 150 392 cm /Fm1 Do Q\n\
         q {} cm BT /F1 24 Tf -40 -8 Td (Turned) Tj ET Q\n\
         BT /F1 24 Tf 100 100 Td (Turned) Tj ET\n",
        turned_cm((150.0, 200.0), 30.0),
        turned_cm((400.0, 200.0), 30.0),
        turned_cm((400.0, 300.0), 30.0),
        turned_cm((300.0, 600.0), 30.0),
    );
    let objs = page(&content).page_objects(0).unwrap();
    let kinds: Vec<ObjectKind> = objs.iter().map(|o| o.kind).collect();
    use ObjectKind::*;
    assert_eq!(kinds, [Image, Path, Path, Form, Text, Text]);
    for (k, o) in objs[..5].iter().enumerate() {
        assert!(turned(o, 30.0), "{:?} turned {}", o.kind, o.turn);
        let (round, b) = (frame::bounds(o.frame, o.turn), o.bbox);
        // The stroke's corners reach past the upright box round its path's, by its half
        // width: its own box takes them in.
        if k == 2 {
            assert!(round[0] < b[0] && round[3] > b[3], "{round:?} {b:?}");
            continue;
        }
        assert_near(round, b, 0.05);
    }
    assert_near(objs[0].frame, [100.0, 175.0, 200.0, 225.0], 0.01);
    assert_near(objs[1].frame, [360.0, 180.0, 440.0, 220.0], 0.01);
    // A stroke reaches half its width past the path, on each side.
    assert_near(objs[2].frame, [359.0, 279.0, 441.0, 321.0], 0.01);
    assert_near(objs[3].frame, [110.0, 380.0, 190.0, 420.0], 0.01);
    // The line is as long and as tall as the same line upright.
    let (upright, line) = (&objs[5], &objs[4]);
    assert_eq!(upright.turn, 0.0);
    let ((w, h), (uw, uh)) = (size(line.frame), size(upright.frame));
    let alike = (w - uw).abs() < 0.01 && (h - uh).abs() < 0.01;
    assert!(alike, "{w}x{h}, {uw}x{uh}");
}

/// Objects upright on the page, as browsers write them too (the page turned over by a
/// transform), are not turned, and their own box is exactly their box.
#[test]
fn an_upright_objects_own_box_is_its_box() {
    let content = "q 1 0 0 -1 0 792 cm\n\
        q 50 50 100 100 re W n 0.8 0.2 0.2 rg 30 30 100 100 re f Q\n\
        q 3 w 0 0 1 RG 350 60 m 500 140 l S Q\n\
        q 1 0 0 -1 0 0 cm BT /F1 14 Tf 72 -200 Td (Upside down twice) Tj ET Q\n\
        Q\n\
        2 w 0.3 0.3 0.3 RG 450 300 m 550 380 l S\n\
        BT /F1 14 Tf 72 200 Td (A line) Tj 0 -30 Td (Second line) Tj ET\n\
        q 100 0 0 50 400 200 cm /Im1 Do Q\n\
        q 100 0 0 -50 400 400 cm /Im1 Do Q\n\
        q -100 0 0 50 300 500 cm /Im1 Do Q\n";
    let objs = page(content).page_objects(0).unwrap();
    assert_eq!(objs.len(), 9);
    for o in &objs {
        assert_eq!(o.turn, 0.0, "{:?} {:?}", o.kind, o.text);
        assert_eq!(o.frame, o.bbox, "{:?} {:?}", o.kind, o.text);
    }
}

/// A picture mirrored and turned 30° reads as turned 30°, not 210°: of the two ways it can
/// be read, the one nearer upright.
#[test]
fn a_mirrored_picture_reads_with_the_smaller_angle() {
    let content = format!(
        "q {} cm -100 0 0 50 50 -25 cm /Im1 Do Q\n\
         q {} cm 100 0 0 -50 -50 25 cm /Im1 Do Q\n",
        turned_cm((200.0, 200.0), 30.0),
        turned_cm((200.0, 500.0), -30.0),
    );
    let objs = page(&content).page_objects(0).unwrap();
    assert!(turned(&objs[0], 30.0), "{}", objs[0].turn);
    assert_near(objs[0].frame, [150.0, 175.0, 250.0, 225.0], 0.01);
    assert!(turned(&objs[1], 330.0), "{}", objs[1].turn);
    assert_near(objs[1].frame, [150.0, 475.0, 250.0, 525.0], 0.01);
}

/// On a page shown turned a quarter (`/Rotate 90`), a picture upright in the page's own space
/// shows turned 90°, and one drawn turned back a quarter shows upright: what counts is the
/// displayed page.
#[test]
fn on_a_page_shown_turned_a_picture_reads_as_it_shows() {
    let mut p = page(
        "q 100 0 0 50 100 100 cm /Im1 Do Q\n\
         q 0 100 -50 0 300 300 cm /Im1 Do Q\n",
    );
    let id = p.page_ids()[0];
    p.doc.get_dictionary_mut(id).unwrap().set("Rotate", 90);
    let objs = p.page_objects(0).unwrap();
    assert_eq!(objs[0].turn, 90.0);
    assert_eq!(size(objs[0].bbox), (50.0, 100.0));
    assert_eq!(objs[0].frame, quartered(objs[0].bbox));
    assert_eq!(objs[1].turn, 0.0);
    assert_eq!(objs[1].frame, objs[1].bbox);
    assert_eq!(size(objs[1].bbox), (100.0, 50.0));
}

/// A line reading down the page is turned a quarter: 90°, its own box along it.
#[test]
fn a_line_turned_a_quarter_reads_turned_90() {
    let objs = page("BT /F1 24 Tf 0 -1 1 0 300 600 Tm (Down) Tj ET\n")
        .page_objects(0)
        .unwrap();
    assert_eq!(objs[0].quarter_turns, Some(1));
    assert_eq!(objs[0].turn, 90.0);
    assert_eq!(objs[0].frame, quartered(objs[0].bbox));
    let (w, h) = size(objs[0].frame);
    assert!(w > h, "along the line: {w}x{h}");
}

/// The page as hayro draws it at 72 dpi.
fn drawn(p: &mut Pdf) -> Image {
    let hp = render::load(p.snapshot().unwrap(), None).unwrap();
    Image::from_bitmap(&render::Renderer::new(&hp).render(0, 1.0).unwrap())
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 255, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

/// The colour `img` shows at `(x, y)` (displayed-page points at 72 dpi).
fn at(img: &Image, (x, y): (f32, f32)) -> [u8; 3] {
    img.px(x as usize, y as usize)
}

/// Moved `(x, y)` points right and down.
fn by(x: f32, y: f32) -> [f32; 6] {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

/// The names of the operators of the page's content, in order.
fn operators(p: &Pdf) -> Vec<String> {
    let content = p.doc.get_page_content(p.page_ids()[0]);
    let ops = lopdf::content::Content::decode(&content).unwrap();
    ops.operations.into_iter().map(|o| o.operator).collect()
}

/// A picture clipped to its own box, as ImageMagick writes one (the acceptance set's
/// tutorial): its box `w` by `h` from `(x, y)` in the page's own space (y up).
fn clipped(x: f32, y: f32, w: f32, h: f32) -> String {
    format!("q {x} {y} {w} {h} re W* n q {w} 0 0 {h} {x} {y} cm /Im1 Do Q Q\n")
}

/// The picture of [`clipped`]`(100, 500, 100, 50)` on the displayed page.
const CLIPPED: [f32; 4] = [100.0, 242.0, 200.0, 292.0];

/// Points inside own box `frame` turned `turn`: a fifth of the way from each corner to its
/// middle.
fn inside_corners(frame: [f32; 4], turn: f32) -> Vec<(f32, f32)> {
    let m = frame::middle(frame);
    (frame::corners(frame, turn).into_iter())
        .map(|c| (c.0 + (m.0 - c.0) * 0.2, c.1 + (m.1 - c.1) * 0.2))
        .collect()
}

/// A picture its app clipped to its own box, moved, is drawn whole where it goes: the clip
/// goes with it, and nothing is left where it was. Saved and read again, it is there.
#[test]
fn a_picture_clipped_to_its_box_moves_whole() {
    let mut p = page(&clipped(100.0, 500.0, 100.0, 50.0));
    assert_eq!(p.page_objects(0).unwrap()[0].bbox, CLIPPED);
    p.transform_object(0, 0, by(50.0, 0.0)).unwrap();
    let img = drawn(&mut p);
    assert_eq!(at(&img, (240.0, 267.0)), RED, "past where its clip was");
    assert_eq!(at(&img, (160.0, 267.0)), RED);
    assert_eq!(at(&img, (120.0, 267.0)), WHITE, "where it was");
    let moved = [150.0, 242.0, 250.0, 292.0];
    assert_eq!(p.page_objects(0).unwrap()[0].bbox, moved);
    // The move written once, before the clip, inside the clip's own save.
    let names = "q q cm re W* n q cm Do Q Q Q";
    assert_eq!(operators(&p).join(" "), names);
    let saved = Saved::of(&mut p);
    let mut back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(back.page_objects(0).unwrap()[0].bbox, moved);
    assert_eq!(at(&drawn(&mut back), (240.0, 267.0)), RED);
}

/// Turned 30°, such a picture keeps its corners: its clip turns with it.
#[test]
fn a_picture_clipped_to_its_box_turned_keeps_its_corners() {
    let mut p = page(&clipped(100.0, 500.0, 100.0, 50.0));
    let o = p.page_objects(0).unwrap().remove(0);
    let m = frame::reframe(o.frame, 0.0, o.frame, 30.0);
    p.transform_object(0, 0, m).unwrap();
    let o = p.page_objects(0).unwrap().remove(0);
    assert!(turned(&o, 30.0), "{}", o.turn);
    assert_near(o.frame, CLIPPED, 0.01);
    let img = drawn(&mut p);
    for c in inside_corners(o.frame, o.turn) {
        assert_eq!(at(&img, c), RED, "{c:?}");
    }
}

/// A clip round other things too stays where it is when only one of them moves: what else
/// it clips is drawn as it was. Moved together, all by one move, they take it along; moved
/// apart, they leave it.
#[test]
fn a_clip_round_other_things_too_stays() {
    let content = "q 50 450 300 150 re W n q 100 0 0 50 100 500 cm /Im1 Do Q \
                   0 0 1 rg 250 500 50 50 re f Q\n";
    let mut p = page(content);
    p.transform_object(0, 0, by(0.0, 100.0)).unwrap();
    let img = drawn(&mut p);
    assert_eq!(at(&img, (150.0, 367.0)), WHITE, "outside the clip");
    assert_eq!(at(&img, (275.0, 267.0)), BLUE);
    let mut p = page(content);
    let down = by(0.0, 100.0);
    p.transform_objects(0, &[(0, down), (1, down)]).unwrap();
    let img = drawn(&mut p);
    assert_eq!(at(&img, (150.0, 367.0)), RED);
    assert_eq!(at(&img, (275.0, 367.0)), BLUE);
    let mut p = page(content);
    p.transform_objects(0, &[(0, down), (1, by(0.0, 120.0))])
        .unwrap();
    let img = drawn(&mut p);
    assert_eq!(at(&img, (150.0, 367.0)), WHITE);
    assert_eq!(at(&img, (275.0, 387.0)), WHITE);
}

/// A shape filled with a gradient inside a clip of its own goes with its clip and its
/// gradient: the gradient lies on the page, so it is set again moved.
#[test]
fn a_gradient_filled_shape_in_its_own_clip_takes_both_along() {
    let mut p = page("q 50 450 200 80 re W n /Pattern cs /Fade scn 50 450 200 80 re f Q\n");
    let n = |v: &[f32]| v.iter().map(|&x| x.into()).collect::<Vec<lopdf::Object>>();
    let fade = p.doc.add_object(dictionary! {
        "PatternType" => 2,
        "Shading" => dictionary! {
            "ShadingType" => 2, "ColorSpace" => "DeviceRGB",
            "Coords" => n(&[50.0, 0.0, 250.0, 0.0]),
            "Function" => dictionary! {
                "FunctionType" => 2, "Domain" => n(&[0.0, 1.0]),
                "C0" => n(&[1.0, 0.0, 0.0]), "C1" => n(&[0.0, 0.0, 1.0]), "N" => 1,
            },
            "Extend" => vec![false.into(), false.into()],
        },
    });
    let id = p.page_ids()[0];
    let res = p.doc.get_dictionary_mut(id).unwrap().get_mut(b"Resources");
    (res.unwrap().as_dict_mut().unwrap()).set("Pattern", dictionary! { "Fade" => fade });
    let was = drawn(&mut p);
    p.transform_object(0, 0, by(300.0, 0.0)).unwrap();
    let img = drawn(&mut p);
    for (x, to) in [(60.0, 360.0), (150.0, 450.0), (240.0, 540.0)] {
        let (a, b) = (at(&was, (x, 300.0)), at(&img, (to, 300.0)));
        let alike = (0..3).all(|k| a[k].abs_diff(b[k]) < 12);
        assert!(alike, "{x} and {to}: {a:?} {b:?}");
    }
    assert_eq!(at(&img, (150.0, 300.0)), WHITE);
}

/// A picture upright, 100 by 50, its middle at (150, 267) on the displayed page.
const UPRIGHT: &str = "q 100 0 0 50 100 500 cm /Im1 Do Q\n";

/// A picture 100 by 50 turned 30°, its middle at (300, 400) on the displayed page.
fn turned_picture() -> String {
    let at = turned_cm((300.0, 400.0), 30.0);
    format!("q {at} cm 100 0 0 50 -50 -25 cm /Im1 Do Q\n")
}

/// Turned to 30° and on to 120°, an object keeps its own box and its middle; a shape and a
/// line too, the line reading as it did.
#[test]
fn turning_an_object_keeps_its_own_box_and_its_middle() {
    let content = format!(
        "{UPRIGHT}0 0 1 rg 300 500 80 40 re f\n\
         BT /F1 24 Tf 100 300 Td (Turned) Tj ET\n"
    );
    let mut p = page(&content);
    let was = p.page_objects(0).unwrap();
    let frames: Vec<_> = (was.iter()).map(|o| (o.id, o.frame, 30.0)).collect();
    p.set_object_frames(0, &frames).unwrap();
    let objs = p.page_objects(0).unwrap();
    for (o, w) in objs.iter().zip(&was) {
        assert!(turned(o, 30.0), "{:?} {}", o.kind, o.turn);
        assert_near(o.frame, w.frame, 0.01);
    }
    assert_eq!(objs[2].text.as_deref(), Some("Turned"));
    let further = [(0, objs[0].frame, 120.0)];
    p.set_object_frames(0, &further).unwrap();
    let o = p.page_objects(0).unwrap().remove(0);
    assert!(turned(&o, 120.0), "{}", o.turn);
    assert_near(o.frame, was[0].frame, 0.01);
    // A quarter turn about its middle: its box is the upright one turned.
    p.set_object_frames(0, &[(0, o.frame, 90.0)]).unwrap();
    let o = p.page_objects(0).unwrap().remove(0);
    assert_eq!(o.turn, 90.0);
    assert_near(o.bbox, [125.0, 217.0, 175.0, 317.0], 0.01);
}

/// A turned picture made wider along its own sides is still a rectangle, turned as it was,
/// drawn into each of its corners. Made too small, it is refused, nothing changed.
#[test]
fn a_turned_object_resized_along_its_sides_stays_a_rectangle() {
    let mut p = page(&turned_picture());
    let wider = [220.0, 375.0, 380.0, 425.0];
    p.set_object_frames(0, &[(0, wider, 30.0)]).unwrap();
    let o = p.page_objects(0).unwrap().remove(0);
    assert!(turned(&o, 30.0), "{}", o.turn);
    assert_near(o.frame, wider, 0.01);
    assert_near(frame::bounds(o.frame, o.turn), o.bbox, 0.05);
    let img = drawn(&mut p);
    for c in inside_corners(o.frame, o.turn) {
        assert_eq!(at(&img, c), RED, "{c:?}");
    }
    let before = p.state_before();
    let thin = [299.8, 375.0, 300.1, 425.0];
    assert!(p.set_object_frames(0, &[(0, thin, 30.0)]).is_err());
    assert_eq!(p.state_since(&before), []);
}

/// The upright box round a turned object only moves it: moved, it is turned as it was; made
/// another size by it, it is refused, nothing changed. An upright one, and one turned a
/// quarter, resize by it as before.
#[test]
fn the_box_round_a_turned_object_only_moves_it() {
    let mut p = page(&format!("{}{UPRIGHT}", turned_picture()));
    let o = p.page_objects(0).unwrap().remove(0);
    let b = o.bbox;
    let right = [b[0] + 20.0, b[1], b[2] + 20.0, b[3]];
    p.set_object_boxes(0, &[(0, right)]).unwrap();
    let moved = p.page_objects(0).unwrap().remove(0);
    assert!(turned(&moved, 30.0), "{}", moved.turn);
    let f = o.frame;
    assert_near(moved.frame, [f[0] + 20.0, f[1], f[2] + 20.0, f[3]], 0.01);
    let before = p.state_before();
    let b = moved.bbox;
    let wider = [b[0], b[1], b[2] + 30.0, b[3]];
    assert!(p.set_object_boxes(0, &[(0, wider)]).is_err());
    assert_eq!(p.state_since(&before), []);
    let long = [100.0, 242.0, 300.0, 292.0];
    p.set_object_boxes(0, &[(1, long)]).unwrap();
    let o = p.page_objects(0).unwrap().remove(1);
    assert_eq!((o.bbox, o.turn), (long, 0.0));
    p.set_object_frames(0, &[(1, o.frame, 90.0)]).unwrap();
    let o = p.page_objects(0).unwrap().remove(1);
    let taller = [o.bbox[0], o.bbox[1] - 10.0, o.bbox[2], o.bbox[3] + 10.0];
    p.set_object_boxes(0, &[(1, taller)]).unwrap();
    let o = p.page_objects(0).unwrap().remove(1);
    assert_eq!(o.turn, 90.0);
    assert_near(o.bbox, taller, 0.01);
}

/// A soft mask that shows only the picture it is drawn over goes with it.
#[test]
fn a_soft_mask_goes_with_the_picture_it_masks() {
    let mut p = page("q /Masked gs q 100 0 0 50 100 500 cm /Im1 Do Q Q\n");
    let mask = p.doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Group" => dictionary! { "S" => "Transparency", "CS" => "DeviceGray" },
        },
        b"1 g 100 500 100 50 re f".to_vec(),
    ));
    let id = p.page_ids()[0];
    let res = p.doc.get_dictionary_mut(id).unwrap().get_mut(b"Resources");
    res.unwrap().as_dict_mut().unwrap().set(
        "ExtGState",
        dictionary! {
            "Masked" => dictionary! { "SMask" => dictionary! { "S" => "Luminosity", "G" => mask } },
        },
    );
    assert_eq!(at(&drawn(&mut p), (150.0, 267.0)), RED);
    p.transform_object(0, 0, by(50.0, 0.0)).unwrap();
    let img = drawn(&mut p);
    assert_eq!(at(&img, (225.0, 267.0)), RED, "past where its mask was");
    assert_eq!(at(&img, (120.0, 267.0)), WHITE);
}

/// A line and its underline in a clip round them both go with it.
#[test]
fn a_line_and_its_underline_take_their_clip_along() {
    let content = "q 50 600 300 100 re W n \
                   BT /F1 24 Tf 72 640 Td (Clipped) Tj ET 72 636 81.36 1.5 re f Q\n";
    let mut p = page(content);
    let objs = p.page_objects(0).unwrap();
    assert_eq!(objs.len(), 2);
    assert_eq!(objs[0].decorations.len(), 1, "read as its underline");
    assert_eq!(at(&drawn(&mut p), (100.0, 155.5)), BLACK);
    p.transform_object(0, 0, by(0.0, 100.0)).unwrap();
    let img = drawn(&mut p);
    assert_eq!(at(&img, (100.0, 255.5)), BLACK, "past the clip");
    assert_eq!(at(&img, (100.0, 155.5)), WHITE);
    let objs = p.page_objects(0).unwrap();
    assert_eq!(objs[0].text.as_deref(), Some("Clipped"));
    assert_eq!(objs[0].decorations.len(), 1);
}

/// A clip inside saves within saves goes with its picture, the state set after the picture
/// inside the clip's save kept there, and what is drawn after it as it was.
#[test]
fn a_clip_inside_nested_saves_goes_with_its_picture() {
    let content = "q q 100 500 100 50 re W n q 1 0 0 1 100 500 cm q 100 0 0 50 0 0 cm \
                   /Im1 Do Q Q 0 0 1 rg Q 0 1 0 rg 400 100 50 50 re f Q\n";
    let mut p = page(content);
    p.transform_object(0, 0, by(50.0, 0.0)).unwrap();
    let img = drawn(&mut p);
    assert_eq!(at(&img, (240.0, 267.0)), RED);
    assert_eq!(at(&img, (120.0, 267.0)), WHITE);
    assert_eq!(at(&img, (425.0, 667.0)), GREEN);
    let objs = p.page_objects(0).unwrap();
    assert_eq!(objs[1].fill, Some([0.0, 1.0, 0.0]));
}

/// Poppler draws turned objects as LimarePDF does: a picture turned 30°, one clipped to its
/// own box turned with its clip, and a turned one made wider along its sides, saved, show
/// the same in Poppler's drawing as in hayro's, each into its corners. Opt-in: needs
/// `pdftoppm`.
#[test]
#[ignore = "opt-in: needs poppler"]
fn cross_check_turned_objects_with_poppler() {
    let cut = clipped(100.0, 300.0, 100.0, 50.0);
    let mut p = page(&format!("{UPRIGHT}{cut}{}", turned_picture()));
    let objs = p.page_objects(0).unwrap();
    let mut frames: Vec<_> = (objs.iter()).map(|o| (o.id, o.frame, 30.0)).collect();
    frames[2].1 = [220.0, 375.0, 380.0, 425.0];
    p.set_object_frames(0, &frames).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let mut back = Pdf::from_bytes(&bytes, None).unwrap();
    let (ours, theirs) = (drawn(&mut back), tools::pdftoppm(&bytes));
    assert_eq!((ours.width, ours.height), (theirs.width, theirs.height));
    let mask = differences(&ours, &theirs, 8).0;
    let unlike = mask.iter().filter(|&&d| d).count();
    assert_eq!(unlike, 0, "pixels unlike");
    for o in back.page_objects(0).unwrap() {
        assert!(turned(&o, 30.0), "{}", o.turn);
        for c in inside_corners(o.frame, o.turn) {
            assert_eq!(at(&theirs, c), RED, "{c:?}");
        }
    }
}
