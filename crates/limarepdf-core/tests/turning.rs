//! Turning objects (#238): each object's own box (its size as if it weren't turned, about its
//! middle) and its turn on the displayed page, read from how it is drawn.

use limarepdf_core::{frame, ObjectKind, PageObject, Pdf};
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
