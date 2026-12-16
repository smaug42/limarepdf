//! Cropping pictures (#239): the part of a picture that shows is what is selected, moved and
//! resized, the whole picture known beside it. LimarePDF crops with one rectangle in the
//! picture's own space, replacing an earlier crop of that kind, another app's too; a clip
//! round the picture alone is its crop, one round other things too isn't, and one exactly
//! round its own box crops nothing.

use crate::common;

use common::compare::{differences, Image};
use common::saved::{tools, Saved};
use image::codecs::jpeg::JpegEncoder;
use limarepdf_core::render::Bitmap;
use limarepdf_core::{frame, png_file, render, ObjectKind, PageObject, Pdf, PictureFormat};
use lopdf::{dictionary, Dictionary, Stream};

/// A US Letter page drawing `content`, with Helvetica as `/F1` and as `/Im1` a picture 4 by 2
/// pixels, red on its left half and blue on its right.
fn page(content: &str) -> Pdf {
    let picture = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 4, "Height" => 2,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        },
        [RED, RED, BLUE, BLUE].concat().repeat(2),
    );
    page_with(content, picture)
}

/// [`page`] with `picture` as `/Im1`.
fn page_with(content: &str, picture: Stream) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let f1 = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let image = p.doc.add_object(picture);
    let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set(
        "Resources",
        dictionary! {
            "Font" => dictionary! { "F1" => f1 },
            "XObject" => dictionary! { "Im1" => image },
        },
    );
    p
}

/// The picture 100 by 50, upright, at [`WHOLE`] on the displayed page.
const PICTURE: &str = "q 100 0 0 50 100 500 cm /Im1 Do Q\n";

/// Where [`PICTURE`] is on the displayed page.
const WHOLE: [f32; 4] = [100.0, 242.0, 200.0, 292.0];

/// A part in the middle of [`WHOLE`], a fifth of its width in from each side, its height
/// less ten points at the top and the bottom.
const PART: [f32; 4] = [120.0, 252.0, 180.0, 282.0];

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 255, 0];
const WHITE: [u8; 3] = [255, 255, 255];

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

/// The page's first object, a picture.
fn picture(p: &Pdf) -> PageObject {
    let o = p.page_objects(0).unwrap().remove(0);
    assert_eq!(o.kind, ObjectKind::Image);
    o
}

/// The page as hayro draws it at 72 dpi.
fn drawn(p: &mut Pdf) -> Image {
    drawing(p.snapshot().unwrap())
}

/// A document's first page as hayro draws it at 72 dpi.
fn drawing(bytes: Vec<u8>) -> Image {
    let hp = render::load(bytes, None).unwrap();
    Image::from_bitmap(&render::Renderer::new(&hp).render(0, 1.0).unwrap())
}

/// The colour `img` shows at `(x, y)` (displayed-page points at 72 dpi).
fn at(img: &Image, (x, y): (f32, f32)) -> [u8; 3] {
    img.px(x as usize, y as usize)
}

/// The names of the operators of the page's content, in order, joined by spaces.
fn operators(p: &Pdf) -> String {
    let content = p.doc.get_page_content(p.page_ids()[0]);
    let ops = lopdf::content::Content::decode(&content).unwrap();
    let names: Vec<String> = ops.operations.into_iter().map(|o| o.operator).collect();
    names.join(" ")
}

/// Every pixel of `b`, as RGB.
fn pixels(b: &Bitmap) -> Vec<[u8; 3]> {
    let (px, _) = b.rgba.as_chunks::<4>();
    px.iter().map(|p| [p[0], p[1], p[2]]).collect()
}

/// Cropped, a picture shows only the part left, and reads as it: that part is its box and its
/// own box, the whole picture known beside it. It is cropped with one rectangle in its own
/// space: cropped again, that rectangle is replaced; shown whole, it is gone.
#[test]
fn a_cropped_picture_shows_and_reads_as_the_part_left() {
    let mut p = page(PICTURE);
    assert_eq!(picture(&p).uncropped, None);
    p.crop_picture(0, 0, WHOLE, PART).unwrap();
    let o = picture(&p);
    assert_near(o.bbox, PART, 0.01);
    assert_near(o.frame, PART, 0.01);
    assert_near(o.uncropped.unwrap(), WHOLE, 0.01);
    let img = drawn(&mut p);
    assert_eq!(at(&img, (130.0, 267.0)), RED);
    assert_eq!(at(&img, (170.0, 267.0)), BLUE);
    assert_eq!(at(&img, (110.0, 267.0)), WHITE, "cut away on the left");
    assert_eq!(at(&img, (150.0, 246.0)), WHITE, "cut away at the top");
    assert_eq!(operators(&p), "q cm q re W n Do Q Q");
    let again = [110.0, 247.0, 150.0, 287.0];
    p.crop_picture(0, 0, WHOLE, again).unwrap();
    let o = picture(&p);
    assert_near(o.bbox, again, 0.01);
    assert_near(o.uncropped.unwrap(), WHOLE, 0.01);
    assert_eq!(operators(&p), "q cm q re W n Do Q Q", "the crop replaced");
    p.crop_picture(0, 0, WHOLE, WHOLE).unwrap();
    let o = picture(&p);
    assert_eq!(o.uncropped, None);
    assert_near(o.bbox, WHOLE, 0.01);
    assert_eq!(operators(&p), "q cm Do Q");
    assert_eq!(at(&drawn(&mut p), (105.0, 245.0)), RED);
}

/// A picture its app clipped exactly to its own box, as ImageMagick writes one, isn't
/// cropped: its box is the picture's, to the point. Cropped, that clip is replaced.
#[test]
fn a_picture_clipped_to_its_own_box_is_not_cropped() {
    let mut p = page("q 100 500 100 50 re W* n q 100 0 0 50 100 500 cm /Im1 Do Q Q\n");
    let o = picture(&p);
    assert_eq!((o.bbox, o.frame, o.uncropped), (WHOLE, WHOLE, None));
    p.crop_picture(0, 0, WHOLE, PART).unwrap();
    assert_near(picture(&p).bbox, PART, 0.01);
    assert_eq!(operators(&p), "q q cm q re W n Do Q Q Q");
}

/// A picture another app cropped with a clip in the page's space, as LibreOffice writes one
/// (its content in tenths of a point), reads cropped to it; shown whole, all of it shows.
#[test]
fn a_picture_cropped_by_another_app_reads_so_and_can_be_shown_whole() {
    let content = "q 0.1 0 0 0.1 0 0 cm q 1200 5100 600 300 re W* n \
                   q 1000 0 0 500 1000 5000 cm /Im1 Do Q Q Q\n";
    let mut p = page(content);
    let o = picture(&p);
    assert_near(o.bbox, PART, 0.01);
    assert_near(o.frame, PART, 0.01);
    assert_near(o.uncropped.unwrap(), WHOLE, 0.01);
    assert_eq!(at(&drawn(&mut p), (110.0, 267.0)), WHITE);
    p.crop_picture(0, 0, WHOLE, WHOLE).unwrap();
    let o = picture(&p);
    assert_eq!(o.uncropped, None);
    assert_near(o.bbox, WHOLE, 0.01);
    assert!(!operators(&p).contains("re"), "{}", operators(&p));
    let img = drawn(&mut p);
    assert_eq!(at(&img, (105.0, 267.0)), RED);
    assert_eq!(at(&img, (195.0, 267.0)), BLUE);
}

/// A clip round other things too isn't the picture's crop: it stays where it is when the
/// picture moves, so the picture is read whole.
#[test]
fn a_clip_shared_with_text_is_no_crop() {
    let content = "q 120 510 60 30 re W n BT /F1 12 Tf 125 520 Td (Hi) Tj ET \
                   q 100 0 0 50 100 500 cm /Im1 Do Q Q\n";
    let o = page(content).page_objects(0).unwrap().remove(1);
    assert_eq!(o.kind, ObjectKind::Image);
    assert_eq!((o.bbox, o.uncropped), (WHOLE, None));
}

/// The picture moves under its crop: the part that shows stays where it is, and shows
/// another part of the picture.
#[test]
fn a_picture_moves_under_its_crop() {
    let mut p = page(PICTURE);
    let part = [130.0, 242.0, 170.0, 292.0];
    p.crop_picture(0, 0, WHOLE, part).unwrap();
    assert_eq!(at(&drawn(&mut p), (160.0, 267.0)), BLUE);
    let right = [120.0, 242.0, 220.0, 292.0];
    p.crop_picture(0, 0, right, part).unwrap();
    let o = picture(&p);
    assert_near(o.frame, part, 0.01);
    assert_near(o.uncropped.unwrap(), right, 0.01);
    let img = drawn(&mut p);
    let moved = "its middle moved right, under the crop";
    assert_eq!(at(&img, (160.0, 267.0)), RED, "{moved}");
    assert_eq!(at(&img, (125.0, 267.0)), WHITE);
    assert_eq!(at(&img, (175.0, 267.0)), WHITE);
}

/// Moved, resized and turned, a cropped picture keeps its crop: the part that shows is what
/// moves, and the whole picture goes with it.
#[test]
fn moving_resizing_and_turning_keep_the_crop() {
    let mut p = page(PICTURE);
    p.crop_picture(0, 0, WHOLE, PART).unwrap();
    p.set_object_frames(0, &[(0, [220.0, 252.0, 280.0, 282.0], 0.0)])
        .unwrap();
    let o = picture(&p);
    assert_near(o.bbox, [220.0, 252.0, 280.0, 282.0], 0.01);
    assert_near(o.uncropped.unwrap(), [200.0, 242.0, 300.0, 292.0], 0.01);
    // Twice as wide, its left edge where it was.
    let wide = [220.0, 252.0, 340.0, 282.0];
    p.set_object_frames(0, &[(0, wide, 0.0)]).unwrap();
    let o = picture(&p);
    assert_near(o.frame, wide, 0.01);
    let whole = [180.0, 242.0, 380.0, 292.0];
    assert_near(o.uncropped.unwrap(), whole, 0.01);
    p.set_object_frames(0, &[(0, wide, 30.0)]).unwrap();
    let o = picture(&p);
    assert!(turned(&o, 30.0), "{}", o.turn);
    assert_near(o.frame, wide, 0.01);
    assert_near(o.uncropped.unwrap(), whole, 0.01);
    assert_near(frame::bounds(o.frame, o.turn), o.bbox, 0.05);
    let img = drawn(&mut p);
    let middle = frame::middle(wide);
    for c in frame::corners(wide, 30.0) {
        // A fifth of the way in from each corner of the part: the picture shows.
        let inside = (c.0 + (middle.0 - c.0) * 0.2, c.1 + (middle.1 - c.1) * 0.2);
        assert_ne!(at(&img, inside), WHITE, "{inside:?}");
    }
    // Past the part's right side, along the picture, inside the whole picture: cut away.
    let past = frame::turned((350.0, middle.1), middle, 30.0);
    assert_eq!(at(&img, past), WHITE, "{past:?}");
}

/// A picture turned 30° is cropped along its own sides, and stays turned.
#[test]
fn a_turned_picture_is_cropped_along_its_sides() {
    let (sin, cos) = 30f32.to_radians().sin_cos();
    let content = format!(
        "q {cos} {} {sin} {cos} 300 392 cm 100 0 0 50 -50 -25 cm /Im1 Do Q\n",
        -sin
    );
    let mut p = page(&content);
    let o = picture(&p);
    assert!(turned(&o, 30.0), "{}", o.turn);
    let (whole, part) = (o.frame, [270.0, 390.0, 330.0, 410.0]);
    p.crop_picture(0, 0, whole, part).unwrap();
    let o = picture(&p);
    assert!(turned(&o, 30.0), "{}", o.turn);
    assert_near(o.frame, part, 0.01);
    assert_near(o.uncropped.unwrap(), whole, 0.01);
    let img = drawn(&mut p);
    assert_ne!(at(&img, (300.0, 400.0)), WHITE);
    let past = frame::turned((340.0, 400.0), (300.0, 400.0), 30.0);
    assert_eq!(at(&img, past), WHITE, "{past:?}");
}

/// An inline picture is cropped too.
#[test]
fn an_inline_picture_is_cropped() {
    let mut p = page("q 100 0 0 50 100 500 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \x7f EI Q\n");
    let o = picture(&p);
    assert!(o.inline);
    p.crop_picture(0, 0, WHOLE, PART).unwrap();
    let o = picture(&p);
    assert_near(o.bbox, PART, 0.01);
    let img = drawn(&mut p);
    assert_ne!(at(&img, (150.0, 267.0)), WHITE);
    assert_eq!(at(&img, (110.0, 267.0)), WHITE);
}

/// Saved and read again, a cropped picture is still cropped, the saved file sound.
#[test]
fn a_cropped_picture_is_saved_cropped() {
    let mut p = page(PICTURE);
    p.crop_picture(0, 0, WHOLE, PART).unwrap();
    let saved = Saved::of(&mut p);
    assert!(saved.unreachable().is_empty());
    let mut back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    let o = picture(&back);
    assert_near(o.bbox, PART, 0.01);
    assert_near(o.uncropped.unwrap(), WHOLE, 0.01);
    assert_eq!(at(&drawn(&mut back), (110.0, 267.0)), WHITE);
}

/// What crop mode draws: the page with the picture whole, its crop left out; the document
/// itself is still cropped.
#[test]
fn the_picture_can_be_drawn_whole_while_it_is_cropped() {
    let mut p = page(PICTURE);
    p.crop_picture(0, 0, WHOLE, PART).unwrap();
    let before = p.state_before();
    let whole = drawing(p.whole_picture_snapshot(0, 0).unwrap());
    assert_eq!(at(&whole, (110.0, 267.0)), RED);
    assert_eq!(at(&whole, (195.0, 245.0)), BLUE);
    assert_eq!(p.state_since(&before), []);
    assert_eq!(at(&drawn(&mut p), (110.0, 267.0)), WHITE);
}

/// A new picture in place of a cropped one fits the part that showed, and the crop is gone:
/// all of the new one shows.
#[test]
fn a_cropped_picture_replaced_fits_the_part_that_showed() {
    let mut p = page(PICTURE);
    p.crop_picture(0, 0, WHOLE, PART).unwrap();
    let green = Bitmap {
        width: 2,
        height: 1,
        rgba: [0, 255, 0, 255].repeat(2),
    };
    p.replace_image(0, 0, &png_file(&green).unwrap()).unwrap();
    let o = picture(&p);
    assert_eq!(o.uncropped, None);
    assert_near(o.bbox, PART, 0.01);
    assert!(!operators(&p).contains("re"), "{}", operators(&p));
    let img = drawn(&mut p);
    assert_eq!(at(&img, (125.0, 255.0)), GREEN);
    assert_eq!(at(&img, (110.0, 267.0)), WHITE);
}

/// Saved as a file, copied for other apps, a cropped picture is the part that shows (as Word
/// gives it); a cropped JPEG can't be its own data, so it is a PNG. Saving every picture
/// saves each whole, as the file holds it.
#[test]
fn saved_and_copied_a_cropped_picture_is_the_part_that_shows() {
    let mut p = page(PICTURE);
    p.crop_picture(0, 0, WHOLE, [100.0, 242.0, 150.0, 292.0])
        .unwrap();
    assert_eq!(p.picture_format(0, 0).unwrap(), PictureFormat::Png);
    let b = p.picture_pixels(0, 0).unwrap();
    assert_eq!((b.width, b.height), (2, 2));
    assert_eq!(pixels(&b), [RED; 4]);
    let (_, png) = p.picture_file(0, 0).unwrap();
    let file = image::load_from_memory(&png).unwrap().to_rgb8();
    assert_eq!(file.dimensions(), (2, 2));
    assert!(file.pixels().all(|px| px.0 == RED));
    let copied = p.copy_objects(0, &[0]).unwrap();
    let b = copied.picture().unwrap();
    assert_eq!((b.width, b.height), (2, 2));
    assert_eq!(pixels(&b), [RED; 4]);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("cropping-all");
    let _ = std::fs::remove_dir_all(&dir);
    let saved = p.save_all_pictures(&dir, "doc").unwrap();
    assert_eq!(saved.written.len(), 1);
    let all = image::open(&saved.written[0]).unwrap().to_rgb8();
    assert_eq!(all.dimensions(), (4, 2), "whole");
    let _ = std::fs::remove_dir_all(&dir);
    // A JPEG upright and whole is its own data; cropped, a PNG.
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90)
        .encode(&RED.repeat(64), 8, 8, image::ExtendedColorType::Rgb8)
        .unwrap();
    let s = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 8, "Height" => 8,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "DCTDecode",
        },
        jpeg,
    )
    .with_compression(false);
    let mut p = page_with(PICTURE, s);
    assert_eq!(p.picture_format(0, 0).unwrap(), PictureFormat::Jpeg);
    p.crop_picture(0, 0, WHOLE, PART).unwrap();
    assert_eq!(p.picture_format(0, 0).unwrap(), PictureFormat::Png);
}

/// Only a picture is cropped, and not to nothing: refused, nothing changed.
#[test]
fn cropping_refuses_what_isnt_a_picture_and_nothing() {
    let mut p = page(&format!("{PICTURE}0 0 1 rg 300 300 50 50 re f\n"));
    let before = p.state_before();
    let shape = p.page_objects(0).unwrap()[1].bbox;
    assert!(p.crop_picture(0, 1, shape, shape).is_err());
    let none = [150.0, 260.0, 150.2, 270.0];
    assert!(p.crop_picture(0, 0, WHOLE, none).is_err());
    let outside = [300.0, 300.0, 350.0, 350.0];
    assert!(p.crop_picture(0, 0, WHOLE, outside).is_err());
    assert_eq!(p.state_since(&before), []);
}

/// Poppler draws cropped pictures as LimarePDF does: one cropped, one cropped and turned,
/// one moved under its crop, saved, show the same in Poppler's drawing as in hayro's.
/// Opt-in: needs `pdftoppm`.
#[test]
#[ignore = "opt-in: needs poppler"]
fn cross_check_cropped_pictures_with_poppler() {
    let mut p = page(&format!(
        "{PICTURE}q 100 0 0 50 300 500 cm /Im1 Do Q\nq 100 0 0 50 100 200 cm /Im1 Do Q\n"
    ));
    p.crop_picture(0, 0, WHOLE, PART).unwrap();
    let o = p.page_objects(0).unwrap().remove(1);
    let part = [o.frame[0] + 20.0, o.frame[1], o.frame[2] - 20.0, o.frame[3]];
    p.crop_picture(0, 1, o.frame, part).unwrap();
    p.set_object_frames(0, &[(1, part, 30.0)]).unwrap();
    let o = p.page_objects(0).unwrap().remove(2);
    let part = [o.frame[0] + 30.0, o.frame[1], o.frame[2] - 30.0, o.frame[3]];
    p.crop_picture(0, 2, o.frame, part).unwrap();
    let moved = [o.frame[0] + 15.0, o.frame[1], o.frame[2] + 15.0, o.frame[3]];
    p.crop_picture(0, 2, moved, part).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let (ours, theirs) = (drawing(bytes.clone()), tools::pdftoppm(&bytes));
    assert_eq!((ours.width, ours.height), (theirs.width, theirs.height));
    let mask = differences(&ours, &theirs, 8).0;
    assert_eq!(mask.iter().filter(|&&d| d).count(), 0, "pixels unlike");
}
