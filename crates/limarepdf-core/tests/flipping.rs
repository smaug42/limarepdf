//! Flipping objects (#239): each mirrored across the line through its own middle, upright
//! across the page for a horizontal flip, level for a vertical one, as PowerPoint and Google
//! Slides flip; a turned one's turn mirrored with it, a cropped picture's crop going along.
//! Mirrored text couldn't be read or edited, so a line of text isn't flipped.

use crate::common;

use common::compare::{differences, Image};
use common::saved::{tools, Saved};
use limarepdf_core::{frame, render, Flip, ObjectKind, PageObject, Pdf};
use lopdf::{dictionary, Dictionary, Stream};

/// A US Letter page drawing `content`, with Helvetica as `/F1`, as `/Im1` a picture 4 by 2
/// pixels whose four quarters are red, blue (along the top), green and yellow (along the
/// bottom), and as `/Fm1` a form of a red rectangle beside a blue one.
fn page(content: &str) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let f1 = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let top = [RED, RED, BLUE, BLUE].concat();
    let bottom = [GREEN, GREEN, YELLOW, YELLOW].concat();
    let image = p.doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 4, "Height" => 2,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        },
        [top, bottom].concat(),
    ));
    let form = p.doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 80.into(), 40.into()],
        },
        b"1 0 0 rg 0 0 40 40 re f 0 0 1 rg 40 0 40 40 re f".to_vec(),
    ));
    let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set(
        "Resources",
        dictionary! {
            "Font" => dictionary! { "F1" => f1 },
            "XObject" => dictionary! { "Im1" => image, "Fm1" => form },
        },
    );
    p
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 255, 0];
const YELLOW: [u8; 3] = [255, 255, 0];
const WHITE: [u8; 3] = [255, 255, 255];

/// The picture 100 by 50, upright, at [`WHOLE`] on the displayed page.
const PICTURE: &str = "q 100 0 0 50 100 500 cm /Im1 Do Q\n";

/// Where [`PICTURE`] is on the displayed page.
const WHOLE: [f32; 4] = [100.0, 242.0, 200.0, 292.0];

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

/// The page as hayro draws it at 72 dpi.
fn drawn(p: &mut Pdf) -> Image {
    let hp = render::load(p.snapshot().unwrap(), None).unwrap();
    Image::from_bitmap(&render::Renderer::new(&hp).render(0, 1.0).unwrap())
}

/// The colour `img` shows at `(x, y)` (displayed-page points at 72 dpi).
fn at(img: &Image, (x, y): (f32, f32)) -> [u8; 3] {
    img.px(x as usize, y as usize)
}

/// The colours of [`WHOLE`]'s four quarters: top left, top right, bottom left, bottom
/// right.
fn quarters(img: &Image) -> [[u8; 3]; 4] {
    let (left, right, top, bottom) = (125.0, 175.0, 255.0, 280.0);
    [(left, top), (right, top), (left, bottom), (right, bottom)].map(|p| at(img, p))
}

/// The colours `img` shows at `a` and `b`.
fn two(img: &Image, a: (f32, f32), b: (f32, f32)) -> ([u8; 3], [u8; 3]) {
    (at(img, a), at(img, b))
}

/// How many pixels `a` and `b` show unlike, by more than `tol` a channel.
fn unlike(a: &Image, b: &Image, tol: u8) -> usize {
    let mask = differences(a, b, tol).0;
    mask.iter().filter(|&&d| d).count()
}

/// Flipped horizontally, a picture is mirrored left to right where it was; vertically, top
/// to bottom. Its box stays, and it isn't turned.
#[test]
fn a_picture_flips_where_it_is() {
    let mut p = page(PICTURE);
    assert_eq!(quarters(&drawn(&mut p)), [RED, BLUE, GREEN, YELLOW]);
    p.flip_objects(0, &[0], Flip::Horizontal).unwrap();
    assert_eq!(quarters(&drawn(&mut p)), [BLUE, RED, YELLOW, GREEN]);
    let o = p.page_objects(0).unwrap().remove(0);
    assert_near(o.bbox, WHOLE, 0.01);
    assert_near(o.frame, WHOLE, 0.01);
    assert_eq!(o.turn, 0.0);
    p.flip_objects(0, &[0], Flip::Vertical).unwrap();
    assert_eq!(quarters(&drawn(&mut p)), [YELLOW, GREEN, BLUE, RED]);
    assert_near(p.page_objects(0).unwrap()[0].bbox, WHOLE, 0.01);
}

/// Flipped twice the same way, an object is back as it was, drawn the same.
#[test]
fn flipped_twice_an_object_is_as_it_was() {
    let mut p = page(PICTURE);
    let (was, img) = (p.page_objects(0).unwrap().remove(0), drawn(&mut p));
    for flip in [Flip::Horizontal, Flip::Vertical] {
        p.flip_objects(0, &[0], flip).unwrap();
        p.flip_objects(0, &[0], flip).unwrap();
        let o = p.page_objects(0).unwrap().remove(0);
        assert_near(o.bbox, was.bbox, 0.01);
        assert_eq!(o.turn, 0.0);
        assert_eq!(unlike(&img, &drawn(&mut p), 0), 0, "{flip:?}");
    }
}

/// A picture turned 30° and flipped either way is turned 330°, its own box where it was.
#[test]
fn a_turned_picture_flipped_has_its_turn_mirrored() {
    let (sin, cos) = 30f32.to_radians().sin_cos();
    let content = format!(
        "q {cos} {} {sin} {cos} 300 392 cm 100 0 0 50 -50 -25 cm /Im1 Do Q\n",
        -sin
    );
    for flip in [Flip::Horizontal, Flip::Vertical] {
        let mut p = page(&content);
        let was = p.page_objects(0).unwrap().remove(0);
        assert!(turned(&was, 30.0), "{}", was.turn);
        p.flip_objects(0, &[0], flip).unwrap();
        let o = p.page_objects(0).unwrap().remove(0);
        assert!(turned(&o, 330.0), "{flip:?}: {}", o.turn);
        assert_near(o.frame, was.frame, 0.01);
        assert_near(o.bbox, was.bbox, 0.05);
        // Read at its new turn, its corners show the picture mirrored along its own sides:
        // its top left, top right, bottom left and bottom right.
        let img = drawn(&mut p);
        let (m, c) = (frame::middle(o.frame), frame::corners(o.frame, o.turn));
        let inside = |k: usize| (c[k].0 + (m.0 - c[k].0) * 0.2, c[k].1 + (m.1 - c[k].1) * 0.2);
        let want = match flip {
            Flip::Horizontal => [BLUE, RED, YELLOW, GREEN],
            Flip::Vertical => [GREEN, YELLOW, RED, BLUE],
        };
        let shows = [0, 1, 2, 3].map(|k| at(&img, inside(k)));
        assert_eq!(shows, [want[0], want[1], want[3], want[2]], "{flip:?}");
    }
}

/// A cropped picture flips with its crop: the part that shows stays where it is, mirrored,
/// and the whole picture is mirrored about the part's middle.
#[test]
fn a_cropped_picture_flips_with_its_crop() {
    let mut p = page(PICTURE);
    let part = [100.0, 242.0, 175.0, 292.0];
    p.crop_picture(0, 0, WHOLE, part).unwrap();
    let (left, right) = ((110.0, 255.0), (165.0, 255.0));
    assert_eq!(two(&drawn(&mut p), left, right), (RED, BLUE));
    p.flip_objects(0, &[0], Flip::Horizontal).unwrap();
    let o = p.page_objects(0).unwrap().remove(0);
    assert_near(o.frame, part, 0.01);
    assert_near(o.uncropped.unwrap(), [75.0, 242.0, 175.0, 292.0], 0.01);
    let img = drawn(&mut p);
    assert_eq!(two(&img, left, right), (BLUE, RED));
    assert_eq!(at(&img, (185.0, 255.0)), WHITE);
}

/// A shape and a form flip too, and several selected each flip about their own middle.
#[test]
fn several_objects_each_flip_in_place() {
    let content = format!(
        "{PICTURE}q 1 0 0 1 300 500 cm /Fm1 Do Q\n\
         1 0 0 rg 100 300 m 200 300 l 100 350 l f\n"
    );
    let mut p = page(&content);
    let was = p.page_objects(0).unwrap();
    assert_eq!(was[1].kind, ObjectKind::Form);
    p.flip_objects(0, &[0, 1, 2], Flip::Horizontal).unwrap();
    let objs = p.page_objects(0).unwrap();
    for (o, w) in objs.iter().zip(&was) {
        assert_near(o.bbox, w.bbox, 0.01);
    }
    let img = drawn(&mut p);
    assert_eq!(quarters(&img), [BLUE, RED, YELLOW, GREEN]);
    // The form's blue half now on its left, its red on its right.
    assert_eq!(two(&img, (320.0, 272.0), (360.0, 272.0)), (BLUE, RED));
    // The triangle's square corner, at its bottom left, now at its bottom right.
    assert_eq!(two(&img, (105.0, 475.0), (195.0, 475.0)), (WHITE, RED));
}

/// A line of text isn't flipped, alone or with others: refused, nothing changed.
#[test]
fn a_line_of_text_is_not_flipped() {
    let mut p = page(&format!("{PICTURE}BT /F1 24 Tf 100 300 Td (Flip) Tj ET\n"));
    let before = p.state_before();
    let err = p.flip_objects(0, &[0, 1], Flip::Horizontal).unwrap_err();
    assert_eq!(err.to_string(), "Lines of text can't be flipped.");
    assert!(p.flip_objects(0, &[1], Flip::Vertical).is_err());
    assert_eq!(p.state_since(&before), []);
}

/// Saved and read again, a flipped picture is still flipped.
#[test]
fn a_flipped_picture_is_saved_flipped() {
    let mut p = page(PICTURE);
    p.flip_objects(0, &[0], Flip::Horizontal).unwrap();
    let saved = Saved::of(&mut p);
    let mut back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(quarters(&drawn(&mut back)), [BLUE, RED, YELLOW, GREEN]);
    assert_near(back.page_objects(0).unwrap()[0].bbox, WHOLE, 0.01);
}

/// Poppler draws flipped objects as LimarePDF does: a picture flipped each way, one turned
/// and flipped, one cropped and flipped, and a form flipped, saved, show the same in
/// Poppler's drawing as in hayro's. Opt-in: needs `pdftoppm`.
#[test]
#[ignore = "opt-in: needs poppler"]
fn cross_check_flipped_objects_with_poppler() {
    let (sin, cos) = 30f32.to_radians().sin_cos();
    let content = format!(
        "{PICTURE}q 100 0 0 50 300 500 cm /Im1 Do Q\n\
         q {cos} {} {sin} {cos} 300 392 cm 100 0 0 50 -50 -25 cm /Im1 Do Q\n\
         q 100 0 0 50 100 200 cm /Im1 Do Q\nq 1 0 0 1 300 150 cm /Fm1 Do Q\n",
        -sin
    );
    let mut p = page(&content);
    let f = p.page_objects(0).unwrap().remove(3).frame;
    let part = [f[0] + 10.0, f[1] + 5.0, f[2] - 30.0, f[3]];
    p.crop_picture(0, 3, f, part).unwrap();
    p.flip_objects(0, &[0, 2, 3, 4], Flip::Horizontal).unwrap();
    p.flip_objects(0, &[1, 2], Flip::Vertical).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let mut back = Pdf::from_bytes(&bytes, None).unwrap();
    let (ours, theirs) = (drawn(&mut back), tools::pdftoppm(&bytes));
    assert_eq!((ours.width, ours.height), (theirs.width, theirs.height));
    assert_eq!(unlike(&ours, &theirs, 8), 0, "pixels unlike");
}
