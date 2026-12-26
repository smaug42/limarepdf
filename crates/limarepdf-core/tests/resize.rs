//! Resizing pages to a paper size (#248): the page made the paper's size, its content scaled
//! to fit inside the margins or kept at its size, centred, as printing places a page; its
//! comments, links, fields, destinations, guides and LimarePDF's records moving with the
//! content; and Trim white margins, which crops a page to what is drawn on it.

use crate::common;

use common::saved::{tools, Saved};
use limarepdf_core::{
    render, AnnotKind, ContentFit, FieldValue, Guide, LinkTarget, NewField, PaperWay, Pdf, Resize,
    Resized, Shape, ShapeLook, TextStyle,
};
use lopdf::content::Content;
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream};

const LETTER: (f32, f32) = (612.0, 792.0);
const A4: (f32, f32) = (595.0, 842.0);
const A5: (f32, f32) = (420.0, 595.0);

/// A blue rectangle 100 by 50 points, its bottom-left corner at (100, 500) in the page's own
/// space: [`BLUE_BOX`] on a Letter page as shown.
const BLUE: &str = "0 0 1 rg 100 500 100 50 re f\n";

/// Where [`BLUE`] is on an upright Letter page as shown (y down).
const BLUE_BOX: [f32; 4] = [100.0, 242.0, 200.0, 292.0];

/// `n` Letter pages, the first drawing `content`, kept as a seed for the `content` fuzz
/// target, which resizes its page too.
fn pages(n: usize, content: &str) -> Pdf {
    common::seeds::seed("content", content.as_bytes());
    let mut p = Pdf::new();
    for i in 0..n {
        p.insert_blank(i, LETTER.0, LETTER.1).unwrap();
    }
    let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = p.page_ids()[0];
    p.doc.get_dictionary_mut(page).unwrap().set("Contents", s);
    p
}

/// A resize to `paper`, the paper as each page is, the content as `fit` says, no margins.
fn to(paper: (f32, f32), fit: ContentFit) -> Resize {
    Resize {
        paper,
        way: PaperWay::AsEachPage,
        fit,
        margins: [0.0; 4],
    }
}

/// Box `b` on a page as shown, `s` times as large and then moved by `(dx, dy)`.
fn moved(b: [f32; 4], s: f32, (dx, dy): (f32, f32)) -> [f32; 4] {
    [b[0] * s + dx, b[1] * s + dy, b[2] * s + dx, b[3] * s + dy]
}

/// `a` and `b` within `tol` of each other, number by number.
#[track_caller]
fn near(a: [f32; 4], b: [f32; 4], tol: f32) {
    let off = (a.iter().zip(b)).any(|(x, y)| (x - y).abs() > tol);
    assert!(!off, "{a:?} is not {b:?}");
}

/// The first page's objects' boxes as shown.
fn boxes(p: &Pdf) -> Vec<[f32; 4]> {
    p.page_objects(0).unwrap().iter().map(|o| o.bbox).collect()
}

/// The names of the first page's operators, in order.
fn operators(p: &Pdf) -> Vec<String> {
    let content = p.doc.get_page_content(p.page_ids()[0]);
    let ops = Content::decode(&content).unwrap().operations;
    ops.into_iter().map(|o| o.operator).collect()
}

/// `p` saved, checked and read again.
fn again(p: &mut Pdf) -> Pdf {
    Pdf::from_bytes(&Saved::of(p).bytes, None).unwrap()
}

/// The first page drawn at 72 dpi, 1 pixel a point.
fn shot(p: &mut Pdf) -> render::Bitmap {
    let hp = render::load(p.render_snapshot().unwrap(), None).unwrap();
    render::Renderer::new(&hp).render(0, 1.0).unwrap()
}

/// The colour of the pixel at (`x`, `y`), in points on the page as shown.
fn px(b: &render::Bitmap, (x, y): (f32, f32)) -> [u8; 3] {
    let i = (y as usize * b.width + x as usize) * 4;
    [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2]]
}

/// A Letter page scaled to fit A4 keeps its proportions: as wide as the paper (the narrower
/// way), and centred down it, the room above and below even. The page is the paper's size,
/// its content where it was relative to the rest, after saving too.
#[test]
fn a_letter_page_scaled_onto_a4_fits_it_keeping_its_proportions() {
    let mut p = pages(1, BLUE);
    let done = p
        .resize_pages(&[0], &to(A4, ContentFit::ScaleToFit))
        .unwrap();
    assert_eq!(done.resized, [0]);
    assert!(
        done.cut.is_empty(),
        "nothing passes the edges when scaled to fit"
    );
    let s = A4.0 / LETTER.0;
    let room = (A4.1 - LETTER.1 * s) / 2.0;
    let read = again(&mut p);
    for p in [&p, &read] {
        assert_eq!(p.page_size(0).unwrap(), A4);
        near(boxes(p)[0], moved(BLUE_BOX, s, (0.0, room)), 0.01);
    }
}

/// Kept at its size, the content is centred on the paper, and what passes its edges (a
/// Letter page is wider than A4) is said.
#[test]
fn kept_at_its_size_the_content_is_centred_and_what_passes_the_edges_is_said() {
    let mut p = pages(1, BLUE);
    let done = p.resize_pages(&[0], &to(A4, ContentFit::KeepSize)).unwrap();
    assert_eq!(done.cut, [0]);
    let shift = ((A4.0 - LETTER.0) / 2.0, (A4.1 - LETTER.1) / 2.0);
    let p = again(&mut p);
    assert_eq!(p.page_size(0).unwrap(), A4);
    near(boxes(&p)[0], moved(BLUE_BOX, 1.0, shift), 0.01);
}

/// Margins keep the content clear of the paper's edges: scaled to fit inside them, centred
/// on the paper as far as they allow.
#[test]
fn margins_keep_the_content_clear_of_the_edges() {
    let mut p = pages(1, BLUE);
    let r = Resize {
        margins: [72.0; 4],
        ..to(A4, ContentFit::ScaleToFit)
    };
    p.resize_pages(&[0], &r).unwrap();
    let (aw, ah) = (A4.0 - 144.0, A4.1 - 144.0);
    let s = (aw / LETTER.0).min(ah / LETTER.1);
    let shift = ((A4.0 - LETTER.0 * s) / 2.0, (A4.1 - LETTER.1 * s) / 2.0);
    assert!(shift.0 >= 72.0 - 0.01 && shift.1 >= 72.0 - 0.01);
    near(boxes(&again(&mut p))[0], moved(BLUE_BOX, s, shift), 0.01);
    let none_left = Resize {
        margins: [500.0, 0.0, 500.0, 0.0],
        ..r
    };
    assert!(
        p.resize_pages(&[0], &none_left).is_err(),
        "no room on the paper"
    );
}

/// The paper turns with each page as it is shown, or upright or sideways for all; a turned
/// page keeps its turn, and its content goes where the paper puts it as shown.
#[test]
fn the_paper_turns_as_each_page_is_shown_and_a_turned_page_keeps_its_turn() {
    let mut p = pages(3, BLUE);
    let ids = p.page_ids();
    p.doc.get_dictionary_mut(ids[0]).unwrap().set("Rotate", 90);
    let before = boxes(&p)[0];
    assert_eq!(p.page_size(0).unwrap(), (LETTER.1, LETTER.0));
    p.resize_pages(&[0, 1], &to(A4, ContentFit::ScaleToFit))
        .unwrap();
    let portrait = Resize {
        way: PaperWay::Portrait,
        ..to(A4, ContentFit::ScaleToFit)
    };
    let landscape = Resize {
        way: PaperWay::Landscape,
        ..portrait
    };
    p.resize_pages(&[2], &landscape).unwrap();
    let p = again(&mut p);
    assert_eq!(p.page_sizes(), [(A4.1, A4.0), A4, (A4.1, A4.0)]);
    let rotate = p
        .doc
        .get_dictionary(p.page_ids()[0])
        .unwrap()
        .get(b"Rotate")
        .unwrap();
    assert_eq!(rotate.as_i64().unwrap(), 90);
    // Shown sideways, 792 by 612, onto A4 sideways: as tall as the paper, centred across.
    let s = A4.0 / LETTER.0;
    let across = (A4.1 - LETTER.1 * s) / 2.0;
    near(boxes(&p)[0], moved(before, s, (across, 0.0)), 0.01);
}

/// A cropped page is resized from what showed: its crop goes, and what the crop hid stays
/// hidden in the room round the content, while a page drawing nothing past its edges gets no
/// clip, so that the room stays free to draw in.
#[test]
fn a_cropped_page_keeps_hidden_what_its_crop_hid() {
    let hidden = "1 0 0 rg 20 20 40 40 re f\n";
    let mut p = pages(2, &format!("{BLUE}{hidden}"));
    p.set_crop_margins(0, [100.0; 4]).unwrap();
    assert_eq!(p.page_size(0).unwrap(), (412.0, 592.0));
    p.resize_pages(&[0], &to(LETTER, ContentFit::KeepSize))
        .unwrap();
    let mut p = again(&mut p);
    assert_eq!(p.page_size(0).unwrap(), LETTER);
    let d = p.doc.get_dictionary(p.page_ids()[0]).unwrap();
    assert!(d.get(b"CropBox").is_err(), "the crop is gone");
    let b = shot(&mut p);
    assert_eq!(px(&b, (40.0, 752.0)), [255, 255, 255], "what the crop hid");
    assert_eq!(px(&b, (150.0, 267.0)), [0, 0, 255], "what showed");
    assert!(operators(&p).contains(&"W".to_string()), "clipped");
    // Nothing reaches past an upright page drawing the blue box alone: no clip.
    let mut p = pages(1, BLUE);
    p.resize_pages(&[0], &to(A4, ContentFit::ScaleToFit))
        .unwrap();
    assert!(
        !operators(&again(&mut p)).contains(&"W".to_string()),
        "no clip"
    );
}

/// Comments, links and form fields move with the content, their sizes with it: a text box's
/// text size scaled, a link still going to its page, a field keeping its value and still
/// filled in. The other page stays as it was.
#[test]
fn comments_links_and_fields_move_with_the_content() {
    let mut p = pages(2, BLUE);
    let style = TextStyle {
        size: 12.0,
        ..Default::default()
    };
    let text = [100.0, 100.0, 300.0, 150.0];
    p.add_text_box(0, text, "Hello", &style, "Sam").unwrap();
    let area = [100.0, 320.0, 200.0, 340.0];
    p.add_link(0, &[area], &LinkTarget::Page(1), true).unwrap();
    let field = [100.0, 400.0, 300.0, 430.0];
    p.add_form_field(0, NewField::Text, field, None).unwrap();
    let hello = FieldValue::Text("hello".into());
    p.fill_fields(&[("Text1".into(), hello.clone())], false)
        .unwrap();
    let before: Vec<[f32; 4]> = p.annotations().iter().map(|a| a.bbox).collect();
    p.resize_pages(&[0], &to(A5, ContentFit::ScaleToFit))
        .unwrap();
    let s = A5.0 / LETTER.0;
    let shift = (0.0, (A5.1 - LETTER.1 * s) / 2.0);
    let mut p = again(&mut p);
    assert_eq!(p.page_sizes(), [A5, LETTER]);
    let box_ = (p.annotations().into_iter())
        .find(|a| a.kind == AnnotKind::TextBox)
        .unwrap();
    near(box_.bbox, moved(before[0], s, shift), 0.01);
    let size = box_.text_style.unwrap().size;
    assert!((size - 12.0 * s).abs() < 0.01, "text size {size}");
    let link = p.page_links(0).unwrap().remove(0);
    near(link.bbox, moved(area, s, shift), 0.01);
    assert_eq!(link.target, LinkTarget::Page(1));
    let f = p.form_fields().remove(0);
    assert_eq!(f.value, hello);
    near(f.widgets[0].bbox, moved(field, s, shift), 0.01);
    let again_filled = FieldValue::Text("again".into());
    p.fill_fields(&[("Text1".into(), again_filled.clone())], false)
        .unwrap();
    assert_eq!(again(&mut p).form_fields()[0].value, again_filled);
}

/// Destinations to a resized page go where its content went, wherever they are (named ones,
/// the opening view, a link's action); one to another page stays as it was, and a place left
/// out stays left out.
#[test]
fn destinations_go_where_their_content_went() {
    let mut p = pages(2, BLUE);
    let ids = p.page_ids();
    let dest = |page: ObjectId, rest: Vec<Object>| {
        let mut a = vec![Object::Reference(page)];
        a.extend(rest);
        Object::Array(a)
    };
    let (p0, p1) = (ids[0], ids[1]);
    let dests = p.doc.add_object(dictionary! {
        "a" => dest(p0, vec!["XYZ".into(), 100.into(), 700.into(), Object::Null]),
        "b" => dest(p0, vec!["FitR".into(), 100.into(), 100.into(), 200.into(), 200.into()]),
        "c" => dest(p1, vec!["XYZ".into(), 50.into(), 50.into(), 0.into()]),
    });
    let link = p.doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link",
        "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
        "A" => dictionary! { "S" => "GoTo", "D" => dest(p0, vec!["FitV".into(), 300.into()]) },
    });
    p.doc
        .get_dictionary_mut(p1)
        .unwrap()
        .set("Annots", vec![link.into()]);
    let open = dest(p0, vec!["FitH".into(), 700.into()]);
    let catalog = p.doc.catalog_mut().unwrap();
    catalog.set("Dests", dests);
    catalog.set("OpenAction", open);
    p.resize_pages(&[0], &to(A4, ContentFit::ScaleToFit))
        .unwrap();
    let p = again(&mut p);
    let s = A4.0 / LETTER.0;
    let room = (A4.1 - LETTER.1 * s) / 2.0;
    let (x, y) = (|v: f32| v * s, |v: f32| v * s + room);
    let nums = |o: &Object| -> Vec<Option<f32>> {
        let a = p.doc.dereference(o).unwrap().1.as_array().unwrap().clone();
        (a.iter().skip(2)).map(|v| v.as_float().ok()).collect()
    };
    let catalog = p.doc.catalog().unwrap();
    let dests = p.doc.dereference(catalog.get(b"Dests").unwrap()).unwrap().1;
    let dests = dests.as_dict().unwrap();
    let close = |got: Vec<Option<f32>>, want: Vec<Option<f32>>| {
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(&want) {
            match (g, w) {
                (Some(g), Some(w)) => assert!((g - w).abs() < 0.01, "{got:?} is not {want:?}"),
                _ => assert_eq!(g, w, "{got:?} is not {want:?}"),
            }
        }
    };
    close(
        nums(dests.get(b"a").unwrap()),
        vec![Some(x(100.0)), Some(y(700.0)), None],
    );
    let fit_r = vec![
        Some(x(100.0)),
        Some(y(100.0)),
        Some(x(200.0)),
        Some(y(200.0)),
    ];
    close(nums(dests.get(b"b").unwrap()), fit_r);
    close(
        nums(dests.get(b"c").unwrap()),
        vec![Some(50.0), Some(50.0), Some(0.0)],
    );
    close(
        nums(catalog.get(b"OpenAction").unwrap()),
        vec![Some(y(700.0))],
    );
    let annots = p
        .doc
        .get_dictionary(p.page_ids()[1])
        .unwrap()
        .get(b"Annots")
        .unwrap();
    let link = annots.as_array().unwrap()[0].as_reference().unwrap();
    let action = p.doc.get_dictionary(link).unwrap().get(b"A").unwrap();
    close(
        nums(action.as_dict().unwrap().get(b"D").unwrap()),
        vec![Some(x(300.0))],
    );
}

/// Guides and a turned rectangle stay with the content: the guides scaled and moved with it,
/// the rectangle still the turned rectangle LimarePDF records, not a plain polygon.
#[test]
fn guides_and_a_turned_rectangle_stay_with_the_content() {
    let mut p = pages(1, BLUE);
    let (up, level) = (
        Guide {
            upright: true,
            at: 100.0,
        },
        Guide {
            upright: false,
            at: 200.0,
        },
    );
    p.set_guides(0, &[up, level]).unwrap();
    // With its guides kept as private data.
    common::seeds::content(&p);
    let look = ShapeLook {
        width: 2.0,
        ..ShapeLook::default()
    };
    let rect = [300.0, 300.0, 400.0, 350.0];
    let id = p.add_shape_annotation(0, Shape::Rect, rect, Some([1.0, 0.0, 0.0]), &look, "");
    let id = id.unwrap();
    p.set_shape_frame(0, id, rect, 30.0).unwrap();
    let before = p.annotations().remove(0);
    p.resize_pages(&[0], &to(A4, ContentFit::ScaleToFit))
        .unwrap();
    let p = again(&mut p);
    let s = A4.0 / LETTER.0;
    let room = (A4.1 - LETTER.1 * s) / 2.0;
    let guides = p.guides(0).unwrap();
    assert_eq!(guides.len(), 2);
    assert!((guides[0].at - 100.0 * s).abs() < 0.01 && guides[0].upright);
    assert!((guides[1].at - (200.0 * s + room)).abs() < 0.01 && !guides[1].upright);
    let a = p.annotations().remove(0);
    assert_eq!(a.kind, AnnotKind::Square, "still a rectangle");
    assert!((a.turn - before.turn).abs() < 0.01, "turned {}", a.turn);
    near(a.frame, moved(before.frame, s, (0.0, room)), 0.02);
}

/// Content closing more than it opens, or leaving some open, is still placed whole: none of
/// its `Q`s closes the resize's own, which would leave what follows where it was.
#[test]
fn content_that_closes_more_than_it_opens_is_placed_whole() {
    let mut p = pages(1, &format!("Q Q {BLUE}Q q 0 1 0 rg 300 500 100 50 re f"));
    p.resize_pages(&[0], &to(A5, ContentFit::ScaleToFit))
        .unwrap();
    let s = A5.0 / LETTER.0;
    let shift = (0.0, (A5.1 - LETTER.1 * s) / 2.0);
    let mut p = again(&mut p);
    let green = [300.0, 242.0, 400.0, 292.0];
    let b = boxes(&p);
    near(b[0], moved(BLUE_BOX, s, shift), 0.01);
    near(b[1], moved(green, s, shift), 0.01);
    let shown = shot(&mut p);
    let (cx, cy) = (350.0 * s + shift.0, 267.0 * s + shift.1);
    assert_eq!(
        px(&shown, (cx, cy)),
        [0, 255, 0],
        "the green box where it went"
    );
}

/// A page already the paper's size, scaled to fit with no margins, is left as it is; a
/// refused resize (a paper too small) changes nothing.
#[test]
fn a_page_already_that_size_is_left_and_a_refused_resize_changes_nothing() {
    let mut p = pages(1, BLUE);
    let was = p.doc.get_dictionary(p.page_ids()[0]).unwrap().clone();
    let done = p
        .resize_pages(&[0], &to(LETTER, ContentFit::ScaleToFit))
        .unwrap();
    assert_eq!(done, Resized::default(), "none changed");
    assert_eq!(p.doc.get_dictionary(p.page_ids()[0]).unwrap(), &was);
    assert!(p
        .resize_pages(&[0], &to((2.0, 842.0), ContentFit::ScaleToFit))
        .is_err());
    assert!(p
        .resize_pages(&[3], &to(A4, ContentFit::ScaleToFit))
        .is_err());
    assert_eq!(p.doc.get_dictionary(p.page_ids()[0]).unwrap(), &was);
}

/// Trim white margins crops a page to what is drawn on it with a little room round it; a
/// lone speck doesn't keep a margin, and a blank page is left as it is. Resized after, the
/// content fills the paper.
#[test]
fn trim_white_margins_crops_to_what_is_drawn() {
    let speck = "0 g 5 5 1 1 re f\n";
    let mut p = pages(2, &format!("0 g 100 500 200 100 re f\n{speck}"));
    let t = p.trim_white_margins(&[0, 1]).unwrap();
    assert_eq!((t.cropped, t.blank, t.unsure), (vec![0], vec![1], vec![]));
    let room = limarepdf_core::TRIM_ROOM;
    let want = [
        192.0 - room,
        612.0 - 300.0 - room,
        792.0 - 292.0 - room,
        100.0 - room,
    ];
    let got = p.crop_margins(0).unwrap();
    let off = (got.iter().zip(want)).any(|(g, w)| (g - w).abs() > 1.0);
    assert!(!off, "{got:?} is not {want:?}");
    assert_eq!(p.crop_margins(1).unwrap(), [0.0; 4]);
    p.resize_pages(&[0], &to(LETTER, ContentFit::ScaleToFit))
        .unwrap();
    let b = boxes(&again(&mut p));
    let wide = b[0][2] - b[0][0];
    assert!(
        wide > 590.0,
        "the black box nearly as wide as the paper: {wide}"
    );
}

/// Poppler reads resized pages as LimarePDF does: their sizes, and their drawing, a page
/// scaled, one kept at its size and one turned. Opt-in: needs `pdfinfo` and `pdftoppm`.
#[test]
#[ignore = "opt-in: needs poppler"]
fn cross_check_resized_pages_with_poppler() {
    let mut p = pages(3, &format!("{BLUE}1 0 0 rg 20 20 40 40 re f\n"));
    let ids = p.page_ids();
    p.doc.get_dictionary_mut(ids[2]).unwrap().set("Rotate", 90);
    p.set_crop_margins(0, [0.0, 0.0, 0.0, 50.0]).unwrap();
    p.resize_pages(&[0, 2], &to(A4, ContentFit::ScaleToFit))
        .unwrap();
    p.resize_pages(&[1], &to(A5, ContentFit::KeepSize)).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let info = tools::run("pdfinfo", &["-f", "1", "-l", "3", "{}"], &bytes);
    let info = info.split_whitespace().collect::<Vec<_>>().join(" ");
    // The paper in the page's own space: the turned page's upright.
    for (i, size) in [(1, "595 x 842"), (2, "420 x 595"), (3, "595 x 842")] {
        let line = format!("Page {i} size: {size} pts");
        assert!(info.contains(&line), "{line} in {info}");
    }
    assert!(info.contains("Page 3 rot: 90"), "the turn kept: {info}");
    for page in 1..=3 {
        let theirs = tools::pdftoppm_page(&bytes, page);
        let hp = render::load(bytes.clone(), None).unwrap();
        let ours = render::Renderer::new(&hp).render(page - 1, 1.0).unwrap();
        let ours = common::compare::Image::from_bitmap(&ours);
        assert_eq!((ours.width, ours.height), (theirs.width, theirs.height));
        let mask = common::compare::differences(&ours, &theirs, 8).0;
        assert_eq!(
            mask.iter().filter(|&&d| d).count(),
            0,
            "page {page}: pixels unlike"
        );
    }
}
