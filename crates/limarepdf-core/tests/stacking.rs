//! The stacking order (#237): Bring to front, Bring forward, Send backward and Send to back,
//! each object looking as it did, its tag and its underline going with it; refused, nothing
//! changed, where that can't be kept.

use crate::common;

use common::compare::Image;
use common::saved::{tools, Saved};
use limarepdf_core::{render, ObjectKind, Order, Pdf};
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Dictionary, Stream};

/// A US Letter page drawing `content`, with Helvetica as `/F1` and the resources `more`.
fn page_with(content: &str, more: Dictionary) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    let f1 = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let page = p.page_ids()[0];
    let mut res = dictionary! { "Font" => dictionary! { "F1" => f1 } };
    res.extend(&more);
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set("Resources", res);
    p
}

fn page(content: &str) -> Pdf {
    page_with(content, Dictionary::new())
}

/// Three squares overlapping, drawn red, green, then blue, each down and right of the last.
const THREE: &str = "1 0 0 rg 100 400 200 200 re f\n\
                     0 1 0 rg 150 350 200 200 re f\n\
                     0 0 1 rg 200 300 200 200 re f\n";

/// [`THREE`] as browsers write a page: turned y-down by a transform, each square in a
/// `q … Q` of its own.
const BROWSER: &str = "q 1 0 0 -1 0 792 cm\n\
                       q 1 0 0 rg 100 192 200 200 re f Q\n\
                       q 0 1 0 rg 150 242 200 200 re f Q\n\
                       q 0 0 1 rg 200 292 200 200 re f Q\n\
                       Q\n";

/// Where the three squares overlap, on the displayed page (y down).
const MIDDLE: (f32, f32) = (250.0, 342.0);
/// Where the red and green squares overlap and the blue doesn't.
const RED_GREEN: (f32, f32) = (175.0, 300.0);

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];

/// The page's objects in the order they are drawn, a letter each: a shape by its fill (R,
/// G, B, Y, W for white, `-` for none), T for text, I for a picture.
fn order(p: &Pdf) -> String {
    let objs = p.page_objects(0).unwrap();
    (objs.iter())
        .map(|o| match o.kind {
            ObjectKind::Text => 'T',
            ObjectKind::Image => 'I',
            _ if !o.has_fill => '-',
            _ => match o.fill.map(|c| c.map(|v| (v * 10.0).round() as u8)) {
                Some([10, 0, 0]) => 'R',
                Some([0, 10, 0]) => 'G',
                Some([0, 0, 10]) => 'B',
                Some([10, 10, 0]) => 'Y',
                Some([10, 10, 10]) => 'W',
                _ => '?',
            },
        })
        .collect()
}

/// The colour the page shows at `(x, y)` on the displayed page, as hayro draws it.
fn shown(p: &mut Pdf, (x, y): (f32, f32)) -> [u8; 3] {
    let hp = render::load(p.snapshot().unwrap(), None).unwrap();
    let b = render::Renderer::new(&hp).render(0, 1.0).unwrap();
    Image::from_bitmap(&b).px(x as usize, y as usize)
}

/// The page's content's operators.
fn content_ops(p: &Pdf) -> Vec<Operation> {
    let page = p.page_ids()[0];
    Content::decode(&p.doc.get_page_content(page))
        .unwrap()
        .operations
}

/// The most `q`s open at once in the page's content.
fn deepest(p: &Pdf) -> usize {
    let (mut depth, mut most) = (0usize, 0);
    for o in content_ops(p) {
        match o.operator.as_str() {
            "q" => depth += 1,
            "Q" => depth = depth.saturating_sub(1),
            _ => {}
        }
        most = most.max(depth);
    }
    most
}

fn count(p: &Pdf, operator: &str) -> usize {
    (content_ops(p).iter())
        .filter(|o| o.operator == operator)
        .count()
}

#[test]
fn front_and_back_put_a_shape_over_and_under_the_others() {
    let mut p = page(THREE);
    assert_eq!(shown(&mut p, MIDDLE), BLUE);
    // Asked first, nothing changes.
    let before = p.state_before();
    assert_eq!(p.restacked(0, &[0], Order::Front).unwrap(), Some(vec![2]));
    assert_eq!(p.state_since(&before), []);
    assert_eq!(p.restack(0, &[0], Order::Front).unwrap(), Some(vec![2]));
    assert_eq!(order(&p), "GBR");
    assert_eq!(shown(&mut p, MIDDLE), RED);
    assert_eq!(p.restack(0, &[2], Order::Back).unwrap(), Some(vec![0]));
    assert_eq!(order(&p), "RGB");
    assert_eq!(shown(&mut p, MIDDLE), BLUE);
    assert_eq!(shown(&mut p, RED_GREEN), GREEN);
}

#[test]
fn one_step_goes_past_the_next_shape_it_overlaps() {
    let mut p = page(THREE);
    assert_eq!(shown(&mut p, RED_GREEN), GREEN);
    assert_eq!(p.restack(0, &[0], Order::Forward).unwrap(), Some(vec![1]));
    assert_eq!(order(&p), "GRB");
    assert_eq!(shown(&mut p, RED_GREEN), RED);
    assert_eq!(shown(&mut p, MIDDLE), BLUE);
    assert_eq!(p.restack(0, &[2], Order::Backward).unwrap(), Some(vec![1]));
    assert_eq!(order(&p), "GBR");
    assert_eq!(shown(&mut p, MIDDLE), RED);
}

/// On a page turned over as browsers write it, a step lands inside the page's transform,
/// between the squares' own `q … Q`s, not inside one of them: no transform written again,
/// nothing nested deeper.
#[test]
fn one_step_on_a_browsers_page_is_drawn_inside_its_transform() {
    let mut p = page(BROWSER);
    assert_eq!(p.restack(0, &[0], Order::Forward).unwrap(), Some(vec![1]));
    assert_eq!(order(&p), "GRB");
    assert_eq!(shown(&mut p, RED_GREEN), RED);
    assert_eq!(p.restack(0, &[2], Order::Backward).unwrap(), Some(vec![1]));
    assert_eq!(order(&p), "GBR");
    assert_eq!(shown(&mut p, MIDDLE), RED);
    assert_eq!(count(&p, "cm"), 1);
    assert_eq!(deepest(&p), 2);
}

/// Red, a green square apart from it, then blue over red.
const APART: &str = "1 0 0 rg 100 400 200 200 re f\n\
                     0 1 0 rg 450 50 100 100 re f\n\
                     0 0 1 rg 200 300 200 200 re f\n";

#[test]
fn one_step_passes_what_it_does_not_overlap() {
    let mut p = page(APART);
    assert_eq!(p.restack(0, &[0], Order::Forward).unwrap(), Some(vec![2]));
    assert_eq!(order(&p), "GBR");
    // Nothing over it now; behind blue, it needn't go behind green too.
    assert_eq!(p.restacked(0, &[2], Order::Forward).unwrap(), None);
    assert_eq!(p.restacked(0, &[2], Order::Front).unwrap(), None);
    assert_eq!(p.restack(0, &[2], Order::Backward).unwrap(), Some(vec![1]));
    assert_eq!(order(&p), "GRB");
    assert_eq!(p.restacked(0, &[1], Order::Backward).unwrap(), None);
    assert_eq!(p.restacked(0, &[1], Order::Back).unwrap(), None);
}

#[test]
fn what_is_already_there_changes_nothing() {
    let mut p = page(APART);
    let before = p.state_before();
    let asked = [
        (2, Order::Front),
        (2, Order::Forward),
        (0, Order::Back),
        (0, Order::Backward),
        (1, Order::Front),
        (1, Order::Forward),
        (1, Order::Backward),
        (1, Order::Back),
    ];
    for (id, how) in asked {
        assert_eq!(p.restacked(0, &[id], how).unwrap(), None, "{id} {how:?}");
        assert_eq!(p.restack(0, &[id], how).unwrap(), None, "{id} {how:?}");
    }
    assert_eq!(p.state_since(&before), []);
}

#[test]
fn several_shapes_keep_their_order() {
    let four = format!("{THREE}1 1 0 rg 250 250 200 200 re f\n");
    let mut p = page(&four);
    // The ids afterwards, in the order given.
    let now = |p: &mut Pdf, ids: &[usize], how| p.restack(0, ids, how).unwrap().unwrap();
    assert_eq!(now(&mut p, &[1, 0], Order::Front), [3, 2]);
    assert_eq!(order(&p), "BYRG");
    assert_eq!(now(&mut p, &[2, 3], Order::Back), [0, 1]);
    assert_eq!(order(&p), "RGBY");
    assert_eq!(now(&mut p, &[0, 1], Order::Forward), [1, 2]);
    assert_eq!(order(&p), "BRGY");
}

/// What a structure element marks (an `MCID`) goes with it: the tag stays one, round it.
#[test]
fn a_tagged_figure_takes_its_tag_with_it() {
    let mut p = page(
        "/Figure <</MCID 0>> BDC 1 0 0 rg 100 400 200 200 re f EMC\n\
         /P <</MCID 1>> BDC 0 0 1 rg 200 300 200 200 re f EMC\n",
    );
    let mcid = |o: &Operation| {
        let d = o.operands.get(1)?.as_dict().ok()?;
        d.get(b"MCID").ok()?.as_i64().ok()
    };
    let tagged = |p: &Pdf, n: i64| {
        let ops = content_ops(p);
        let at: Vec<usize> = (ops.iter().enumerate())
            .filter(|(_, o)| o.operator == "BDC" && mcid(o) == Some(n))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(at.len(), 1, "MCID {n}: {at:?}");
        // Its square painted inside it.
        let first = |name: &str| (ops[at[0]..].iter().position(|o| o.operator == name)).unwrap();
        assert!(first("f") < first("EMC"), "MCID {n}");
        at[0]
    };
    assert_eq!(p.restack(0, &[0], Order::Front).unwrap(), Some(vec![1]));
    assert_eq!(order(&p), "BR");
    assert!(tagged(&p, 1) < tagged(&p, 0));
    assert_eq!(p.restack(0, &[1], Order::Back).unwrap(), Some(vec![0]));
    assert_eq!(order(&p), "RB");
    assert!(tagged(&p, 0) < tagged(&p, 1));
}

/// A line whose tag for screen readers holds other text too can't go on its own (#237's
/// Q1): the tag would mark two places. The lines it holds go together.
#[test]
fn a_line_sharing_its_tag_with_other_text_is_refused() {
    let mut p = page(
        "/P <</MCID 0>> BDC BT /F1 14 Tf 100 500 Td (First line) Tj 0 -20 Td (Second line) Tj \
         ET EMC\n0 0 1 rg 90 470 200 50 re f\n",
    );
    assert_eq!(order(&p), "TTB");
    let before = p.state_before();
    for how in [Order::Front, Order::Forward] {
        let e = p.restack(0, &[0], how).unwrap_err();
        assert!(e.to_string().contains("screen readers"), "{how:?}: {e:#}");
    }
    assert_eq!(p.state_since(&before), []);
    let both = p.restack(0, &[0, 1], Order::Front).unwrap();
    assert_eq!(both, Some(vec![1, 2]));
    assert_eq!(order(&p), "BTT");
    let objs = p.page_objects(0).unwrap();
    assert_eq!(objs[1].text.as_deref(), Some("First line"));
    assert_eq!(objs[2].text.as_deref(), Some("Second line"));
}

/// The tag of a link inside a line goes with the line, and is still one.
#[test]
fn a_tag_inside_a_line_goes_with_it() {
    let mut p = page(
        "BT /F1 14 Tf 100 500 Td (See ) Tj /Link <</MCID 0>> BDC (this) Tj EMC ( page) Tj ET\n\
         0 0 1 rg 90 490 200 30 re f\n",
    );
    assert_eq!(order(&p), "TB");
    assert_eq!(p.restack(0, &[0], Order::Front).unwrap(), Some(vec![1]));
    assert_eq!(order(&p), "BT");
    let line = p.page_objects(0).unwrap().remove(1);
    assert_eq!(line.text.as_deref(), Some("See this page"));
    let ops = content_ops(&p);
    let tags: Vec<usize> = (ops.iter().enumerate())
        .filter(|(_, o)| o.operator == "BDC")
        .map(|(i, _)| i)
        .collect();
    let square = ops.iter().position(|o| o.operator == "f").unwrap();
    assert_eq!(tags.len(), 1, "{ops:?}");
    assert!(tags[0] > square);
    assert_eq!(count(&p, "BDC"), count(&p, "EMC"));
}

/// A tag starting inside a line and going on to the next would be split: refused, for
/// either line.
#[test]
fn a_line_tagged_in_part_with_the_next_is_refused() {
    let mut p = page(
        "BT /F1 14 Tf 100 500 Td (First ) Tj /P <</MCID 0>> BDC (line) Tj 0 -20 Td (Second) Tj \
         EMC ET\n0 0 1 rg 90 470 200 50 re f\n",
    );
    assert_eq!(order(&p), "TTB");
    let before = p.state_before();
    let e = p.restack(0, &[0], Order::Front).unwrap_err().to_string();
    assert!(e.contains("part of this line"), "{e}");
    let e = p.restack(0, &[1], Order::Front).unwrap_err().to_string();
    assert!(e.contains("screen readers"), "{e}");
    assert_eq!(p.state_since(&before), []);
}

/// A square on a layer that is off, moved over a red one, is still hidden: its layer is
/// opened again round it.
#[test]
fn hidden_optional_content_stays_hidden() {
    let mut p = page(
        "/OC /L BDC 0 1 0 rg 150 350 200 200 re f 0 0 1 rg 450 50 50 50 re f EMC\n\
         1 0 0 rg 100 400 200 200 re f\n",
    );
    let ocg = (p.doc).add_object(dictionary! { "Type" => "OCG", "Name" => "Off" });
    let root = p.doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    (p.doc.get_dictionary_mut(root).unwrap()).set(
        "OCProperties",
        dictionary! { "OCGs" => vec![ocg.into()], "D" => dictionary! { "OFF" => vec![ocg.into()] } },
    );
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    let mut res = d.get(b"Resources").unwrap().as_dict().unwrap().clone();
    res.set("Properties", dictionary! { "L" => ocg });
    d.set("Resources", res);
    assert_eq!(order(&p), "GBR");
    assert_eq!(shown(&mut p, RED_GREEN), RED);
    assert_eq!(p.restack(0, &[0], Order::Front).unwrap(), Some(vec![2]));
    assert_eq!(order(&p), "BRG");
    assert_eq!(shown(&mut p, RED_GREEN), RED);
    assert_eq!(shown(&mut p, (325.0, 417.0)), WHITE);
    assert_eq!(count(&p, "BDC"), 2);
}

#[test]
fn what_text_clips_is_refused() {
    let mut p = page("BT 4 Tr /F1 48 Tf 100 500 Td (CLIP) Tj ET\n1 0 0 rg 100 480 200 80 re f\n");
    assert_eq!(order(&p), "TR");
    let before = p.state_before();
    let e = p.restack(0, &[1], Order::Back).unwrap_err().to_string();
    assert!(e.contains("clip made by text"), "{e}");
    let e = p.restack(0, &[0], Order::Front).unwrap_err().to_string();
    assert!(e.contains("clips what is drawn after it"), "{e}");
    assert_eq!(p.state_since(&before), []);
}

/// Sent to the back, a shape stays in front of what covers the page behind everything, a
/// filled background or a scan, so it isn't lost behind it.
#[test]
fn back_stays_in_front_of_the_page_background() {
    let white = format!("1 1 1 rg 0 0 612 792 re f\n{THREE}");
    let scan = format!("q 612 0 0 792 0 0 cm /Im1 Do Q\n{THREE}");
    let image = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        vec![255],
    );
    for (content, back) in [(white, 'W'), (scan, 'I')] {
        let mut p = page(&content);
        if back == 'I' {
            let im = p.doc.add_object(image.clone());
            let page = p.page_ids()[0];
            let d = p.doc.get_dictionary_mut(page).unwrap();
            let mut res = d.get(b"Resources").unwrap().as_dict().unwrap().clone();
            res.set("XObject", dictionary! { "Im1" => im });
            d.set("Resources", res);
        }
        assert_eq!(order(&p), format!("{back}RGB"));
        let now = p.restack(0, &[3], Order::Back).unwrap();
        assert_eq!(now, Some(vec![1]), "{back}");
        assert_eq!(order(&p), format!("{back}BRG"));
        // Blue shows where nothing else is, green over it in the middle.
        assert_eq!(shown(&mut p, (375.0, 467.0)), BLUE, "{back}");
        assert_eq!(shown(&mut p, MIDDLE), GREEN, "{back}");
        // Only the background behind it: no further.
        for how in [Order::Back, Order::Backward] {
            assert_eq!(p.restacked(0, &[1], how).unwrap(), None, "{back} {how:?}");
        }
    }
}

/// A line's underline goes with it.
#[test]
fn a_line_takes_its_underline() {
    // Its words "underlined phrase", as LibreOffice draws an underline; then a square over
    // the words (one over the underline too would make it a drawing of its own).
    let line = "BT /F1 12 Tf 72 700 Td (This has an underlined phrase in it.) Tj ET\n";
    let stops = page(line).page_objects(0).unwrap().remove(0).stops;
    let (x0, x1) = (72.0 + stops[12], 72.0 + stops[29]);
    let mut p = page(&format!(
        "{line}q 1 0 0 1 {x0} 700 cm 0.7 w 0 0 0 RG 0 -1.4 m {} -1.4 l S Q\n\
         0 0 1 rg 60 703 120 30 re f\n",
        x1 - x0
    ));
    assert_eq!(order(&p), "T-B");
    assert_eq!(p.page_objects(0).unwrap()[1].decorates, Some(0));
    assert_eq!(p.restack(0, &[0], Order::Front).unwrap(), Some(vec![1]));
    assert_eq!(order(&p), "BT-");
    let objs = p.page_objects(0).unwrap();
    assert_eq!(objs[2].decorates, Some(1));
    assert_eq!(objs[1].decorations.len(), 1);
}

#[test]
fn the_new_order_is_saved() {
    let mut p = page(BROWSER);
    p.restack(0, &[0], Order::Front).unwrap();
    let saved = Saved::of(&mut p);
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    assert_eq!(order(&back), "GBR");
}

/// What shows what is under it is read so, for the click to pass through it: a fill drawn
/// with an alpha, a blend mode or a soft mask a graphics state dictionary sets, and a picture
/// with a mask of its own. What a `Q`, or another dictionary, sets back isn't.
#[test]
fn what_shows_what_is_under_it_is_read_so() {
    let mut p = page(
        "q /Half gs 1 0 0 rg 100 400 200 200 re f Q\n\
         0 1 0 rg 150 350 200 200 re f\n\
         q /Multiply gs 0 0 1 rg 200 300 200 200 re f\n\
         /Plain gs 10 10 20 20 re f Q\n\
         q /Masked gs 0 0 10 10 re f\n\
         /Unmasked gs 0 0 10 10 re f Q\n\
         q 100 0 0 100 300 300 cm /Soft Do /Keyed Do /Stencil Do /Opaque Do Q\n",
    );
    let grey = |more: Dictionary| {
        let mut d = dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        };
        d.extend(&more);
        Stream::new(d, vec![128])
    };
    let doc = &mut p.doc;
    let soft = doc.add_object(grey(Dictionary::new()));
    let stencil = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
        "ImageMask" => true, "BitsPerComponent" => 1,
    };
    let luminosity = Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 612.into(), 792.into()] },
        b"0.5 g 0 0 612 792 re f".to_vec(),
    );
    let half = doc.add_object(dictionary! { "ca" => 0.5 });
    let xobjects = dictionary! {
        "Soft" => doc.add_object(grey(dictionary! { "SMask" => soft })),
        "Keyed" => doc.add_object(grey(dictionary! { "Mask" => vec![0.into(), 10.into()] })),
        "Stencil" => doc.add_object(Stream::new(stencil, vec![0])),
        "Opaque" => doc.add_object(grey(dictionary! { "ImageMask" => false })),
    };
    let states = dictionary! {
        "Half" => half,
        "Multiply" => dictionary! { "BM" => "Multiply" },
        // The older way, a list of modes: its first.
        "Plain" => dictionary! { "BM" => vec!["Normal".into(), "Multiply".into()] },
        "Masked" => dictionary! {
            "SMask" => dictionary! { "S" => "Luminosity", "G" => doc.add_object(luminosity) },
        },
        // The stroke's alpha leaves a fill as it is.
        "Unmasked" => dictionary! { "SMask" => "None", "CA" => 0.5 },
    };
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    let mut res = d.get(b"Resources").unwrap().as_dict().unwrap().clone();
    res.set("XObject", xobjects);
    res.set("ExtGState", states);
    d.set("Resources", res);
    let through: Vec<bool> = (p.page_objects(0).unwrap().iter())
        .map(|o| o.see_through)
        .collect();
    let want = [
        true, false, true, false, true, false, true, true, true, false,
    ];
    assert_eq!(through, want);
}

/// Poppler draws the new order too. Opt-in: needs `pdftoppm`.
#[test]
#[ignore = "opt-in: needs poppler"]
fn cross_check_the_new_order_with_poppler() {
    for content in [THREE, BROWSER] {
        let mut p = page(content);
        p.restack(0, &[0], Order::Forward).unwrap();
        p.restack(0, &[0], Order::Front).unwrap();
        assert_eq!(order(&p), "RBG");
        let img = tools::pdftoppm(&Saved::of(&mut p).bytes);
        let px = |(x, y): (f32, f32)| img.px(x as usize, y as usize);
        assert_eq!(px(MIDDLE), GREEN);
        assert_eq!(px(RED_GREEN), GREEN);
        assert_eq!(px((375.0, 467.0)), BLUE);
        assert_eq!(px((120.0, 300.0)), RED);
    }
}
