//! Copying page objects and pasting them (#240): on another page, on their own and in
//! another document, each looking as it did, with what it uses; untagged, its layers on or
//! off as they were; refused, nothing changed, where that can't be kept.

use crate::common;

use common::compare::{differences, Image};
use common::saved::{tools, Saved};
use limarepdf_core::{render, ObjectKind, PageObject, Pdf};
use lopdf::content::Content;
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream};

/// Page `index` of `p` drawing `content`, with Helvetica as `/F1` and the resources `more`.
fn set_page(p: &mut Pdf, index: usize, content: &str, more: Dictionary) {
    let f1 = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = p.page_ids()[index];
    let mut res = dictionary! { "Font" => dictionary! { "F1" => f1 } };
    res.extend(&more);
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set("Resources", res);
}

/// Two US Letter pages: the first drawing `content` with the resources `more` (and `/F1`),
/// the second blank.
fn two_pages(content: &str, more: Dictionary) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    p.insert_blank(1, 612.0, 792.0).unwrap();
    set_page(&mut p, 0, content, more);
    p
}

/// A document of one blank US Letter page.
fn blank() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    p
}

/// Page `index` as hayro draws it at 72 dpi.
fn drawn(p: &mut Pdf, index: usize) -> Image {
    let hp = render::load(p.snapshot().unwrap(), None).unwrap();
    Image::from_bitmap(&render::Renderer::new(&hp).render(index, 1.0).unwrap())
}

/// The part `b` (displayed-page points) of `img`.
fn part(img: &Image, b: [f32; 4]) -> Image {
    let x0 = (b[0].floor().max(0.0) as usize).min(img.width);
    let y0 = (b[1].floor().max(0.0) as usize).min(img.height);
    let x1 = (b[2].ceil().max(0.0) as usize).clamp(x0, img.width);
    let y1 = (b[3].ceil().max(0.0) as usize).clamp(y0, img.height);
    let mut rgb = Vec::new();
    for y in y0..y1 {
        rgb.extend_from_slice(&img.rgb[(y * img.width + x0) * 3..(y * img.width + x1) * 3]);
    }
    Image {
        width: x1 - x0,
        height: y1 - y0,
        rgb,
    }
}

/// How many pixels of two images of one size differ beyond anti-aliasing.
fn unlike(a: &Image, b: &Image) -> usize {
    assert_eq!((a.width, a.height), (b.width, b.height));
    differences(a, b, 8).0.iter().filter(|&&d| d).count()
}

/// [`unlike`] for the part `at` (displayed-page points) of the first pages of `a` and `b`.
fn unlike_in(a: &mut Pdf, b: &mut Pdf, at: [f32; 4]) -> usize {
    unlike(&part(&drawn(a, 0), at), &part(&drawn(b, 0), at))
}

/// The kinds and text of page `index`'s objects, in order.
fn objects(p: &Pdf, index: usize) -> Vec<(ObjectKind, Option<String>)> {
    (p.page_objects(index).unwrap().into_iter())
        .map(|o| (o.kind, o.text))
        .collect()
}

/// Every id from 0 to the number of page `index`'s objects.
fn all(p: &Pdf, index: usize) -> Vec<usize> {
    (0..p.page_objects(index).unwrap().len()).collect()
}

/// Page `index`'s resources in category `cat`.
fn resources(p: &Pdf, index: usize, cat: &[u8]) -> Dictionary {
    let page = p.doc.get_dictionary(p.page_ids()[index]).unwrap();
    let (_, res) = p.doc.dereference(page.get(b"Resources").unwrap()).unwrap();
    let d = res.as_dict().unwrap().get(cat).unwrap();
    p.doc.dereference(d).unwrap().1.as_dict().unwrap().clone()
}

/// The operators of page `index`'s content.
fn operators(p: &Pdf, index: usize) -> Vec<lopdf::content::Operation> {
    let page = p.page_ids()[index];
    Content::decode(&p.doc.get_page_content(page))
        .unwrap()
        .operations
}

const RED: [u8; 3] = [255, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];

/// Three squares overlapping, drawn red, green, then blue, each down and right of the last.
const THREE: &str = "1 0 0 rg 100 400 200 200 re f\n\
                     0 1 0 rg 150 350 200 200 re f\n\
                     0 0 1 rg 200 300 200 200 re f\n";

/// A gradient across 50 to 250 points from the page's left, red to blue, nothing beyond.
fn fade(p: &mut Pdf) -> ObjectId {
    let n = |v: &[f32]| v.iter().map(|&x| x.into()).collect::<Vec<Object>>();
    p.doc.add_object(dictionary! {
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
    })
}

/// A page of one of each kind of object, none overlapping another, each drawn in a state of
/// its own: a clip, transparency, a soft mask, a line's style, hidden optional content, text
/// in a style set before its line, a picture, a form and a gradient, some inside a page
/// turned over by a transform as browsers write them; a blank page after it.
fn varied() -> Pdf {
    let mut p = two_pages("", Dictionary::new());
    let mask = p.doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Group" => dictionary! { "S" => "Transparency", "CS" => "DeviceGray" },
        },
        b"1 g 50 300 60 120 re f".to_vec(),
    ));
    let ocg = (p.doc).add_object(dictionary! { "Type" => "OCG", "Name" => "Hidden" });
    let image = p.doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 2, "Height" => 2,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        },
        vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0],
    ));
    let form = p.doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 50.into(), 50.into()],
        },
        b"0.2 0.6 0.6 rg 0 0 50 25 re f".to_vec(),
    ));
    let fade = fade(&mut p);
    let root = p.doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    (p.doc.get_dictionary_mut(root).unwrap()).set(
        "OCProperties",
        dictionary! { "OCGs" => vec![ocg.into()], "D" => dictionary! { "OFF" => vec![ocg.into()] } },
    );
    let more = dictionary! {
        "ExtGState" => dictionary! {
            "Half" => dictionary! { "ca" => 0.5 },
            "Masked" => dictionary! { "SMask" => dictionary! { "S" => "Luminosity", "G" => mask } },
            "Wide" => dictionary! { "LW" => 6 },
        },
        "Properties" => dictionary! { "Off" => ocg },
        "XObject" => dictionary! { "Im1" => image, "Fm1" => form },
        "Pattern" => dictionary! { "Fade" => fade },
    };
    let content = "q 1 0 0 -1 0 792 cm\n\
        q 50 50 100 100 re W n 0.8 0.2 0.2 rg 30 30 100 100 re f Q\n\
        q /Half gs 0 0.5 0 rg 200 50 100 100 re f Q\n\
        q 3 w 1 J 1 j [6 3] 0 d 0 0 1 RG 350 60 m 500 140 l S Q\n\
        Q\n\
        q /Masked gs 1 0 1 rg 50 300 120 120 re f Q\n\
        /OC /Off BDC 0 0 0 rg 300 300 80 80 re f EMC\n\
        /Wide gs 0.3 0.3 0.3 RG 450 300 m 550 380 l S\n\
        BT /F1 14 Tf 0.5 0 0.5 rg 2 Tc 72 200 Td (Spaced purple) Tj 0 -30 Td 0 0 0 rg (Second line) Tj ET\n\
        q 100 0 0 50 400 200 cm /Im1 Do Q\n\
        q 1 0 0 1 300 150 cm /Fm1 Do Q\n\
        /Pattern cs /Fade scn 50 450 200 80 re f\n";
    set_page(&mut p, 0, content, more);
    p
}

/// Every kind of object, copied to another page of its document, draws there as it did on
/// its own, using the document's pictures, fonts and drawings as they are.
#[test]
fn a_copy_on_another_page_draws_as_it_did() {
    let mut p = varied();
    let ids = all(&p, 0);
    assert_eq!(ids.len(), 11, "{:?}", objects(&p, 0));
    let copy = p.copy_objects(0, &ids).unwrap();
    assert_eq!(copy.len(), 11);
    let before = p.doc.objects.len();
    assert_eq!(p.paste_objects(1, &copy, (0.0, 0.0)).unwrap(), ids);
    assert_eq!(objects(&p, 1), objects(&p, 0));
    assert_eq!(unlike(&drawn(&mut p, 1), &drawn(&mut p, 0)), 0);
    // Only the page's new content was added.
    assert_eq!(p.doc.objects.len(), before + 1);
    for cat in [&b"XObject"[..], b"Font", b"Properties", b"Pattern"] {
        assert_eq!(resources(&p, 1, cat), resources(&p, 0, cat), "{cat:?}");
    }
}

/// On their own page, they go where they are asked to, in front of everything.
#[test]
fn pasted_on_its_own_page_it_goes_where_asked_in_front() {
    let mut p = two_pages(THREE, Dictionary::new());
    let copy = p.copy_objects(0, &[0]).unwrap();
    assert_eq!(p.paste_objects(0, &copy, (10.0, 10.0)).unwrap(), vec![3]);
    let objs = p.page_objects(0).unwrap();
    let (was, now) = (objs[0].bbox, objs[3].bbox);
    for k in 0..4 {
        assert!((now[k] - was[k] - 10.0).abs() < 0.01, "{was:?} {now:?}");
    }
    // Over the blue square, where the copy is.
    assert_eq!(drawn(&mut p, 0).px(280, 360), RED);
}

/// A copy pastes after what it was copied from is gone.
#[test]
fn a_copy_pastes_after_its_objects_are_deleted() {
    let mut p = two_pages(THREE, Dictionary::new());
    let copy = p.copy_objects(0, &[0]).unwrap();
    p.delete_objects(0, &[0, 1, 2]).unwrap();
    assert_eq!(drawn(&mut p, 0).px(120, 300), WHITE);
    p.paste_objects(0, &copy, (0.0, 0.0)).unwrap();
    assert_eq!(drawn(&mut p, 0).px(120, 300), RED);
}

/// In another document, a copy brings its fonts and pictures, under names of their own
/// where the page's names mean something else, and draws as it did.
#[test]
fn another_document_gets_what_it_needs_under_names_of_its_own() {
    let mut from = varied();
    let ids = all(&from, 0);
    let copy = from.copy_objects(0, &ids).unwrap();
    let mut to = blank();
    let times = to.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Times-Roman",
        "Encoding" => "WinAnsiEncoding",
    });
    let s = to.doc.add_object(Stream::new(
        Dictionary::new(),
        b"BT /F1 12 Tf 72 40 Td (Already here) Tj ET".to_vec(),
    ));
    let page = to.page_ids()[0];
    let d = to.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set(
        "Resources",
        dictionary! { "Font" => dictionary! { "F1" => times } },
    );
    let copied = (1..=ids.len()).collect::<Vec<_>>();
    assert_eq!(to.paste_objects(0, &copy, (0.0, 0.0)).unwrap(), copied);
    let objs = to.page_objects(0).unwrap();
    assert_eq!(objs[0].font_name.as_deref(), Some("Times-Roman"));
    let purple = |o: &&PageObject| o.text.as_deref() == Some("Spaced purple");
    let line = objs.iter().find(purple).unwrap();
    assert_eq!(line.font_name.as_deref(), Some("Helvetica"));
    assert_eq!(resources(&to, 0, b"Font").len(), 2);
    assert_eq!(unlike_in(&mut to, &mut from, copy.bbox()), 0);
}

/// Copied from a page turned a quarter and cropped to one upright, the objects show the
/// same way up, where they showed.
#[test]
fn a_copy_from_a_turned_and_cropped_page_shows_the_same_way_up() {
    let mut from = Pdf::new();
    from.insert_blank(0, 792.0, 612.0).unwrap();
    set_page(
        &mut from,
        0,
        "1 0 0 rg 100 100 200 50 re f\n\
         BT /F1 18 Tf 0 0 1 rg 100 200 Td (Turned) Tj ET\n",
        Dictionary::new(),
    );
    let page = from.page_ids()[0];
    let d = from.doc.get_dictionary_mut(page).unwrap();
    d.set("Rotate", 90);
    d.set(
        "CropBox",
        vec![30.into(), 40.into(), 760.into(), 600.into()],
    );
    let copy = from.copy_objects(0, &[0, 1]).unwrap();
    let mut to = blank();
    to.paste_objects(0, &copy, (0.0, 0.0)).unwrap();
    let b = copy.bbox();
    // Upright on its page, the shape is tall.
    assert!(b[3] - b[1] > b[2] - b[0], "{b:?}");
    let objs = to.page_objects(0).unwrap();
    assert!(objs.iter().all(|o| o.quarter_turns.is_none_or(|t| t == 1)));
    assert_eq!(unlike_in(&mut to, &mut from, b), 0);
}

/// Pasted again and again in one document, a copy adds nothing but the page's content.
#[test]
fn pasting_again_in_one_document_copies_nothing_again() {
    let mut p = varied();
    let copy = p.copy_objects(0, &[7, 8]).unwrap();
    let before = p.doc.objects.len();
    p.paste_objects(1, &copy, (0.0, 0.0)).unwrap();
    p.paste_objects(1, &copy, (0.0, 100.0)).unwrap();
    assert_eq!(p.doc.objects.len(), before + 2);
}

/// A line's underline goes with it, and the line alone is what the paste gives back.
#[test]
fn a_line_takes_its_underline_along() {
    let line = "BT /F1 12 Tf 72 700 Td (This has an underlined phrase in it.) Tj ET\n";
    let stops = two_pages(line, Dictionary::new()).page_objects(0).unwrap()[0]
        .stops
        .clone();
    let (x0, x1) = (72.0 + stops[12], 72.0 + stops[29]);
    let mut p = two_pages(
        &format!(
            "{line}q 1 0 0 1 {x0} 700 cm 0.7 w 0 0 0 RG 0 -1.4 m {} -1.4 l S Q\n",
            x1 - x0
        ),
        Dictionary::new(),
    );
    assert_eq!(p.page_objects(0).unwrap()[1].decorates, Some(0));
    let copy = p.copy_objects(0, &[0]).unwrap();
    assert_eq!(copy.len(), 1);
    assert_eq!(p.paste_objects(1, &copy, (0.0, 0.0)).unwrap(), vec![0]);
    let objs = p.page_objects(1).unwrap();
    assert_eq!(objs.len(), 2);
    assert_eq!(objs[1].decorates, Some(0));
}

/// A tag for screen readers stays behind, the page's structure as it was; what else marks
/// the text (the letters it stands for) comes along.
#[test]
fn a_tagged_line_is_pasted_untagged() {
    let mut p = two_pages(
        "/P <</MCID 0>> BDC BT /F1 14 Tf 72 700 Td (Tagged ) Tj \
         /Span <</MCID 1 /ActualText (fine)>> BDC (fi) Tj EMC ET EMC\n",
        Dictionary::new(),
    );
    let tree = p.doc.add_object(dictionary! { "Type" => "StructTreeRoot" });
    let root = p.doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    (p.doc.get_dictionary_mut(root).unwrap()).set("StructTreeRoot", tree);
    let was = p.doc.get_object(tree).unwrap().clone();
    let copy = p.copy_objects(0, &[0]).unwrap();
    p.paste_objects(1, &copy, (0.0, 0.0)).unwrap();
    assert_eq!(objects(&p, 1), objects(&p, 0));
    let ops = operators(&p, 1);
    let marks: Vec<&Dictionary> = (ops.iter())
        .filter(|o| o.operator == "BDC")
        .filter_map(|o| o.operands.get(1)?.as_dict().ok())
        .collect();
    assert_eq!(marks.len(), 1, "{ops:?}");
    assert!(!marks[0].has(b"MCID") && marks[0].has(b"ActualText"));
    assert_eq!(p.doc.get_object(tree).unwrap(), &was);
}

/// A shape in a layer comes along in it, on or off as it was: in its own document the same
/// layer, in another a layer of the same name listed there.
#[test]
fn layers_come_along_on_or_off() {
    let mut p = two_pages(
        "/OC /Off BDC 0 0 0 rg 300 300 80 80 re f EMC\n\
         /OC /On BDC 0 0 1 rg 100 300 80 80 re f EMC\n",
        Dictionary::new(),
    );
    let off = (p.doc).add_object(dictionary! { "Type" => "OCG", "Name" => "Hidden" });
    let on = (p.doc).add_object(dictionary! { "Type" => "OCG", "Name" => "Shown" });
    let root = p.doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    (p.doc.get_dictionary_mut(root).unwrap()).set(
        "OCProperties",
        dictionary! {
            "OCGs" => vec![off.into(), on.into()],
            "D" => dictionary! { "OFF" => vec![off.into()] },
        },
    );
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    let mut res = d.get(b"Resources").unwrap().as_dict().unwrap().clone();
    res.set("Properties", dictionary! { "Off" => off, "On" => on });
    d.set("Resources", res);
    let copy = p.copy_objects(0, &[0, 1]).unwrap();
    p.paste_objects(1, &copy, (0.0, 0.0)).unwrap();
    assert_eq!(unlike(&drawn(&mut p, 1), &drawn(&mut p, 0)), 0);
    let layers = |p: &Pdf| {
        let c = p.doc.catalog().unwrap();
        let props = c.get(b"OCProperties").unwrap().as_dict().unwrap().clone();
        let ocgs = props.get(b"OCGs").unwrap().as_array().unwrap().len();
        let d = props.get(b"D").unwrap().as_dict().unwrap();
        let off = d.get(b"OFF").map_or(0, |a| a.as_array().unwrap().len());
        (ocgs, off)
    };
    assert_eq!(layers(&p), (2, 1));
    let mut to = blank();
    to.paste_objects(0, &copy, (0.0, 0.0)).unwrap();
    assert_eq!(layers(&to), (2, 1));
    let img = drawn(&mut to, 0);
    assert_eq!(img.px(140, 452), [0, 0, 255]);
    assert_eq!(img.px(340, 452), WHITE);
}

/// What can't be drawn again elsewhere looking as it did isn't copied: text that clips
/// what follows it, what it clips, an inline image. A page with an inline image takes a
/// paste, the image kept as it was.
#[test]
fn what_cant_be_drawn_again_isnt_copied() {
    let p = two_pages(
        "BT /F1 14 Tf 7 Tr 72 700 Td (Clipping) Tj ET 0 0 1 rg 72 690 100 30 re f\n",
        Dictionary::new(),
    );
    let refused = |id: usize| p.copy_objects(0, &[id]).err().unwrap().to_string();
    let e = refused(0);
    assert!(e.ends_with("drawn after it, so it can't be copied"), "{e}");
    let e = refused(1);
    assert!(e.ends_with("by text, so it can't be copied"), "{e}");
    let mut p = two_pages(
        "1 0 0 rg 100 400 200 200 re f\n\
         q 10 0 0 10 100 100 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \x7f EI Q\n",
        Dictionary::new(),
    );
    let e = p.copy_objects(0, &[1]).err().unwrap().to_string();
    assert!(e.contains("inline image can't be copied"), "{e}");
    let copy = p.copy_objects(0, &[0]).unwrap();
    let was = drawn(&mut p, 0);
    assert_eq!(p.paste_objects(0, &copy, (300.0, 0.0)).unwrap(), vec![2]);
    let objs = p.page_objects(0).unwrap();
    assert!(objs[1].inline && objs[1].kind == ObjectKind::Image);
    let b = objs[1].bbox;
    assert_eq!(unlike(&part(&drawn(&mut p, 0), b), &part(&was, b)), 0);
}

/// A gradient lies on the page, not on what it fills: moved with its copy, it fills it as
/// it did.
#[test]
fn a_gradient_goes_with_its_copy() {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let fade = fade(&mut p);
    let more = dictionary! { "Pattern" => dictionary! { "Fade" => fade } };
    let filled = "/Pattern cs /Fade scn 50 600 200 100 re f\n";
    set_page(&mut p, 0, filled, more);
    let copy = p.copy_objects(0, &[0]).unwrap();
    p.paste_objects(0, &copy, (300.0, 0.0)).unwrap();
    let img = drawn(&mut p, 0);
    for (x, at) in [(60, 360), (150, 450), (240, 540)] {
        assert_eq!(img.px(at, 140), img.px(x, 140), "{x} and {at}");
    }
    assert!(img.px(360, 140)[0] > 200 && img.px(540, 140)[2] > 200);
}

/// A move 300 points to the right.
const RIGHT: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 300.0, 0.0];

/// Moved, a shape or a line filled with a gradient takes it along, as a copy does; made
/// wider, the shape's gradient stretches across it.
#[test]
fn a_moved_or_resized_object_takes_its_gradient_along() {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let fade = fade(&mut p);
    let more = dictionary! { "Pattern" => dictionary! { "Fade" => fade } };
    let filled = "/Pattern cs /Fade scn 50 600 200 100 re f\n\
                  BT /F1 60 Tf 60 400 Td (Fade) Tj ET\n\
                  0 g BT /F1 60 Tf /Pattern cs /Fade scn 60 200 Td (Fade) Tj ET\n";
    set_page(&mut p, 0, filled, more);
    let was = drawn(&mut p, 0);
    let boxes: Vec<[f32; 4]> = (p.page_objects(0).unwrap().iter())
        .map(|o| o.bbox)
        .collect();
    for id in 0..3 {
        p.transform_object(0, id, RIGHT).unwrap();
    }
    let now = drawn(&mut p, 0);
    for (id, b) in boxes.iter().enumerate() {
        let after = [b[0] + 300.0, b[1], b[2] + 300.0, b[3]];
        let (now, was) = (part(&now, after), part(&was, *b));
        assert_eq!(unlike(&now, &was), 0, "object {id}");
    }
    // The shape, twice as wide from 50 points in: red at its left, blue at its right.
    p.set_object_bbox(0, 0, [50.0, 92.0, 450.0, 192.0]).unwrap();
    let img = drawn(&mut p, 0);
    for (x, at) in [(60, 70), (150, 250), (240, 430)] {
        let (a, b) = (was.px(x, 140), img.px(at, 140));
        let alike = (0..3).all(|k| a[k].abs_diff(b[k]) < 8);
        assert!(alike, "{x} and {at}: {a:?} {b:?}");
    }
}

/// Copies stay on a smaller page, moved in as little as keeps them on it.
#[test]
fn copies_stay_on_a_smaller_page() {
    let p = two_pages("1 0 0 rg 500 92 100 100 re f\n", Dictionary::new());
    let copy = p.copy_objects(0, &[0]).unwrap();
    let mut to = Pdf::new();
    to.insert_blank(0, 400.0, 400.0).unwrap();
    to.paste_objects(0, &copy, (0.0, 0.0)).unwrap();
    let b = to.page_objects(0).unwrap()[0].bbox;
    let want = [300.0, 300.0, 400.0, 400.0];
    let near = b.iter().zip(want).all(|(x, y)| (x - y).abs() < 0.01);
    assert!(near, "{b:?}");
}

/// The copies are saved, and read back so.
#[test]
fn the_copies_are_saved() {
    let mut p = varied();
    let copy = p.copy_objects(0, &all(&p, 0)).unwrap();
    p.paste_objects(1, &copy, (0.0, 0.0)).unwrap();
    let saved = Saved::of(&mut p);
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(objects(&back, 1), objects(&p, 0));
}

/// Other apps get a picture of what was copied as it shows, two pixels a point; a picture
/// alone at its own size.
#[test]
fn other_apps_get_a_picture_of_what_was_copied() {
    let p = two_pages(THREE, Dictionary::new());
    let b = p.copy_objects(0, &[0, 1]).unwrap().picture().unwrap();
    assert_eq!((b.width, b.height), (500, 500));
    let px = |x: usize, y: usize| b.rgba[(y * b.width + x) * 4..][..4].to_vec();
    assert_eq!(px(50, 50), [255, 0, 0, 255]);
    assert_eq!(px(250, 250), [0, 255, 0, 255]);
    assert_eq!(px(450, 50)[3], 0, "nothing there: clear");
    let p = varied();
    let b = p.copy_objects(0, &[8]).unwrap().picture().unwrap();
    assert_eq!((b.width, b.height), (2, 2));
}

/// Poppler draws the copies as they were too. Opt-in: needs `pdftoppm`.
#[test]
#[ignore = "opt-in: needs poppler"]
fn cross_check_copies_with_poppler() {
    let mut p = varied();
    let copy = p.copy_objects(0, &all(&p, 0)).unwrap();
    p.paste_objects(1, &copy, (0.0, 0.0)).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let page = |n: usize| tools::pdftoppm_page(&bytes, n);
    assert_eq!(unlike(&page(1), &page(2)), 0);
    // The gradient copied further along fills its copy as it filled itself.
    let mut p = varied();
    let copy = p.copy_objects(0, &[10]).unwrap();
    p.paste_objects(0, &copy, (300.0, 0.0)).unwrap();
    let img = tools::pdftoppm(&Saved::of(&mut p).bytes);
    for (x, at) in [(60, 360), (150, 450), (240, 540)] {
        let (a, b) = (img.px(x, 300), img.px(at, 300));
        let alike = (0..3).all(|k| a[k].abs_diff(b[k]) < 12);
        assert!(alike, "{x} and {at}: {a:?} {b:?}");
    }
    // Moved, it takes its gradient along.
    let mut p = varied();
    let was = tools::pdftoppm(&Saved::of(&mut p).bytes);
    p.transform_object(0, 10, RIGHT).unwrap();
    let img = tools::pdftoppm(&Saved::of(&mut p).bytes);
    for (x, at) in [(60, 360), (150, 450), (240, 540)] {
        let (a, b) = (was.px(x, 300), img.px(at, 300));
        let alike = (0..3).all(|k| a[k].abs_diff(b[k]) < 12);
        assert!(alike, "moved, {x} and {at}: {a:?} {b:?}");
    }
}
