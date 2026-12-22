//! Callouts (#243): text boxes with a line to what they point at, as Acrobat's Callout tool
//! makes them (`/IT /FreeTextCallout`, the line in `/CL`, its arrowhead in `/LE`, the box's
//! place in `/Rect` in `/RD`). Made, saved and read back, drawn where their points put them;
//! the box moved alone, the line's end following it; the point and the knee moved; the
//! arrowhead switched off and on; another app's two-point line; moved whole and stretched;
//! turned by quarter turns; grown to fit; on a turned page; flattened, redacted, and drawn by
//! Poppler as LimarePDF draws them.

use crate::common::saved::Saved;
use crate::common::{seeds, tool};
use limarepdf_core::frame;
use limarepdf_core::render::{self, Renderer};
use limarepdf_core::{AnnotKind, Pdf, TextStyle};
use lopdf::{dictionary, Dictionary, Object, ObjectId, StringFormat};

const RED: [f32; 3] = [0.9, 0.0, 0.0];
/// What the callout points at, and its box (shown, y down).
const POINT: (f32, f32) = (40.0, 150.0);
const BOX: [f32; 4] = [140.0, 40.0, 280.0, 100.0];
/// The knee: out from the middle of the box's left side, the side nearest the point, by the
/// most it goes out; and that middle, where the line ends.
const KNEE: (f32, f32) = (116.0, 70.0);
const END: (f32, f32) = (140.0, 70.0);
/// The end of one of the arrowhead's sides at `POINT`, 6 points back along the line from
/// the knee and 3 to its side; the other's.
const WINGS: [(f32, f32); 2] = [(46.3, 147.7), (41.96, 143.58)];

/// One 300 × 200 page.
fn page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    p
}

/// Red 12-point text.
fn style() -> TextStyle {
    TextStyle {
        color: RED,
        ..TextStyle::default()
    }
}

/// A callout from `POINT` to `BOX` saying `words`, with its arrowhead, by Sam.
fn callout(p: &mut Pdf, words: &str) -> (u32, u16) {
    (p.add_callout(0, POINT, BOX, words, &style(), true, "Sam")).unwrap()
}

fn shot(p: &mut Pdf) -> render::Bitmap {
    let hp = render::load(p.render_snapshot().unwrap(), None).unwrap();
    Renderer::new(&hp).render(0, 1.0).unwrap()
}

fn px(b: &render::Bitmap, (x, y): (f32, f32)) -> [u8; 3] {
    let i = (y as usize * b.width + x as usize) * 4;
    [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2]]
}

/// Whether there is red ink within a pixel of `at`.
fn red_near(b: &render::Bitmap, at: (f32, f32)) -> bool {
    (-1..=1).any(|dy| {
        (-1..=1).any(|dx| {
            let c = px(b, (at.0 + dx as f32, at.1 + dy as f32));
            c[0] > 150 && c[1] < 150 && c[2] < 150
        })
    })
}

/// Red pixels inside `r` (shown).
fn red_in(b: &render::Bitmap, r: [usize; 4]) -> usize {
    (r[1]..r[3])
        .flat_map(|y| (r[0]..r[2]).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let c = px(b, (x as f32, y as f32));
            c[0] > 150 && c[1] < 150 && c[2] < 150
        })
        .count()
}

fn dict(p: &Pdf, id: (u32, u16)) -> &Dictionary {
    p.doc.get_dictionary(id).unwrap()
}

fn numbers(d: &Dictionary, key: &[u8]) -> Vec<f32> {
    let v = d.get(key).unwrap().as_array().unwrap();
    v.iter().map(|o| o.as_float().unwrap()).collect()
}

fn near(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
}

fn same_line(got: &[(f32, f32)], want: &[(f32, f32)]) -> bool {
    got.len() == want.len() && got.iter().zip(want).all(|(&a, &b)| near(a, b))
}

fn same_box(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(&x, y)| (x - y).abs() < 0.01)
}

/// The box its `/Rect` less its `/RD` leaves, shown on a 200-point-high unturned page.
fn inner_box(d: &Dictionary) -> [f32; 4] {
    let r = numbers(d, b"Rect");
    let rd = numbers(d, b"RD");
    let b = [r[0] + rd[0], r[1] + rd[1], r[2] - rd[2], r[3] - rd[3]];
    [b[0], 200.0 - b[3], b[2], 200.0 - b[1]]
}

/// The line `/CL` holds, shown on a 200-point-high unturned page.
fn shown_line(d: &Dictionary) -> Vec<(f32, f32)> {
    let v = numbers(d, b"CL");
    v.chunks(2).map(|c| (c[0], 200.0 - c[1])).collect()
}

/// Another app's callout, as `annots.rs`'s: its box the right part of the rectangle's bottom
/// (`/RD`), a line of two points from (40, 150) to the box's left side, an open arrow.
fn theirs(p: &mut Pdf) -> ObjectId {
    let nums = |v: &[f32]| Object::Array(v.iter().map(|&x| x.into()).collect());
    let text = |s: &str| Object::String(s.as_bytes().to_vec(), StringFormat::Literal);
    let d = dictionary! {
        "Type" => "Annot", "Subtype" => "FreeText",
        "Rect" => nums(&[20.0, 40.0, 280.0, 160.0]),
        "Contents" => text("MMMM"),
        "DA" => text("/Helv 12 Tf 1 0 0 rg"),
        "IT" => "FreeTextCallout",
        "RD" => nums(&[120.0, 0.0, 0.0, 60.0]),
        "CL" => nums(&[40.0, 150.0, 140.0, 70.0]),
        "LE" => "OpenArrow",
    };
    let id = p.doc.add_object(d);
    let page = p.page_ids()[0];
    let pd = p.doc.get_dictionary_mut(page).unwrap();
    pd.set("Annots", vec![Object::from(id)]);
    id
}

/// A callout is written as Acrobat writes one: a text box (`/FreeText`) of intent
/// `/FreeTextCallout`, its line in `/CL` from the point through a knee out from the middle of
/// the box's side nearest the point to that middle, an open arrow (`/LE`), the box inside
/// `/Rect` by `/RD`. Saved and read back, it is listed as a callout with its line and box, and
/// drawn: its text in the box, its line through the knee, the arrowhead at the point.
#[test]
fn a_callout_is_made_saved_and_read_back() {
    let mut p = page();
    let id = callout(&mut p, "WALRUS-CALLOUT");
    seeds::pdf(&p);
    let saved = Saved::of(&mut p);
    saved.assert_kept(&["WALRUS-CALLOUT"]);
    let mut back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    let d = dict(&back, id);
    let name = |k: &[u8]| d.get(k).unwrap().as_name().unwrap().to_vec();
    assert_eq!(name(b"Subtype"), b"FreeText");
    assert_eq!(name(b"IT"), b"FreeTextCallout");
    assert_eq!(name(b"LE"), b"OpenArrow");
    let line = shown_line(d);
    assert!(same_line(&line, &[POINT, KNEE, END]), "{line:?}");
    assert!(same_box(inner_box(d), BOX), "{:?}", inner_box(d));
    let a = back.annotation(id).unwrap();
    assert_eq!(a.kind, AnnotKind::TextBox);
    assert_eq!(a.label(), "Callout");
    let c = a.callout.clone().expect("listed as a callout");
    assert!(same_line(&c.line, &[POINT, KNEE, END]) && c.arrow, "{c:?}");
    assert!(same_box(a.frame, BOX) && a.turn == 0.0, "{:?}", a.frame);
    let room = a.bbox[0] < POINT.0 - 3.0 && a.bbox[3] > POINT.1 + 3.0;
    assert!(room, "its box leaves out the point: {:?}", a.bbox);
    let bmp = shot(&mut back);
    assert!(red_in(&bmp, [142, 42, 278, 60]) > 40, "no text in the box");
    let mid = ((POINT.0 + KNEE.0) / 2.0, (POINT.1 + KNEE.1) / 2.0);
    for at in [mid, KNEE, (128.0, 70.0)] {
        assert!(red_near(&bmp, at), "no line at {at:?}");
    }
    assert!(WINGS.iter().all(|&w| red_near(&bmp, w)), "no arrowhead");
}

/// Dragging the box moves it alone: the point and the knee stay where they were, and the
/// line's end goes to the middle of the new box's side nearest the knee.
#[test]
fn a_callout_s_box_moves_alone() {
    let mut p = page();
    let id = callout(&mut p, "W");
    let to = [160.0, 120.0, 280.0, 180.0];
    p.set_callout_box(0, id, to).unwrap();
    let a = p.annotation(id).unwrap();
    let line = a.callout.unwrap().line;
    assert!(same_line(&line, &[POINT, KNEE, (160.0, 150.0)]), "{line:?}");
    assert!(same_box(a.frame, to), "{:?}", a.frame);
    assert!(same_box(inner_box(dict(&p, id)), to));
    let bmp = shot(&mut p);
    assert!(red_in(&bmp, [162, 122, 278, 140]) > 10, "no text there");
    assert_eq!(red_in(&bmp, [150, 42, 278, 98]), 0, "text left behind");
}

/// The point and the knee move by their handles; the end follows the knee to the box's
/// nearest side.
#[test]
fn a_callout_s_point_and_knee_move() {
    let mut p = page();
    let id = callout(&mut p, "W");
    p.set_callout_points(0, id, (20.0, 20.0), Some((100.0, 40.0)))
        .unwrap();
    let line = p.annotation(id).unwrap().callout.unwrap().line;
    let want = [(20.0, 20.0), (100.0, 40.0), END];
    assert!(same_line(&line, &want), "{line:?}");
    let a = p.annotation(id).unwrap();
    assert!(a.bbox[0] < 17.0 && a.bbox[1] < 17.0, "{:?}", a.bbox);
    assert!(same_box(a.frame, BOX));
}

/// The arrowhead switched off is no longer drawn, and comes back switched on.
#[test]
fn a_callout_s_arrowhead_switches_off_and_on() {
    let mut p = page();
    let id = callout(&mut p, "W");
    p.set_callout_arrow(id, false).unwrap();
    assert!(!p.annotation(id).unwrap().callout.unwrap().arrow);
    let le = dict(&p, id).get(b"LE").ok().and_then(|o| o.as_name().ok());
    assert!(le.is_none_or(|n| n == b"None"), "{le:?}");
    let bmp = shot(&mut p);
    assert!(!WINGS.iter().any(|&w| red_near(&bmp, w)), "an arrowhead");
    p.set_callout_arrow(id, true).unwrap();
    let bmp = shot(&mut p);
    assert!(WINGS.iter().all(|&w| red_near(&bmp, w)), "no arrowhead");
    let page_text = p.add_text_box(0, [10.0, 10.0, 60.0, 30.0], "W", &style(), "");
    assert!(p.set_callout_arrow(page_text.unwrap(), true).is_err());
}

/// Another app's callout whose line has two points, no knee, is listed with them; its box
/// moved alone keeps two points, the end following the point to the box's nearest side.
#[test]
fn another_app_s_two_point_callout_is_kept_so() {
    let mut p = page();
    let id = theirs(&mut p);
    seeds::pdf(&p);
    let a = p.annotation(id).unwrap();
    let c = a.callout.clone().unwrap();
    let want = [(40.0, 50.0), (140.0, 130.0)];
    assert!(same_line(&c.line, &want) && c.arrow, "{c:?}");
    let inner = [140.0, 100.0, 280.0, 160.0];
    assert!(same_box(a.frame, inner), "{:?}", a.frame);
    assert_eq!(a.label(), "Callout");
    let to = [150.0, 110.0, 290.0, 170.0];
    p.set_callout_box(0, id, to).unwrap();
    let line = p.annotation(id).unwrap().callout.unwrap().line;
    let want = [(40.0, 50.0), (150.0, 140.0)];
    assert!(same_line(&line, &want), "{line:?}");
    p.set_callout_points(0, id, (30.0, 60.0), None).unwrap();
    let line = p.annotation(id).unwrap().callout.unwrap().line;
    let want = [(30.0, 60.0), (150.0, 140.0)];
    assert!(same_line(&line, &want), "{line:?}");
}

/// A callout moved and stretched whole by its box takes its line and its box with it: the box
/// is where the stretch puts it, inside the new `/Rect` by the stretched `/RD`.
#[test]
fn a_callout_stretched_whole_keeps_its_box_in_place() {
    let mut p = page();
    let id = theirs(&mut p);
    let to = [10.0, 20.0, 290.0, 180.0];
    p.move_annotation(0, id, to).unwrap();
    // Its rectangle, shown [20, 40, 280, 160], to [10, 20, 290, 180]: the box with it.
    let (sx, sy) = (280.0 / 260.0, 160.0 / 120.0);
    let want = [
        10.0 + 120.0 * sx,
        20.0 + 60.0 * sy,
        10.0 + 260.0 * sx,
        20.0 + 120.0 * sy,
    ];
    let got = inner_box(dict(&p, id));
    assert!(same_box(got, want), "{got:?} {want:?}");
    let line = shown_line(dict(&p, id));
    let end = (10.0 + 120.0 * sx, 20.0 + 90.0 * sy);
    assert!(near(line[1], end), "{line:?} {end:?}");
}

/// A callout turns by quarter turns about its box's middle, its box's sides swapped, its
/// point and knee turned with it, the end on the box's side nearest the knee, its text read
/// along its turn.
#[test]
fn a_callout_turns_by_quarter_turns() {
    let mut p = page();
    let (point, r) = ((100.0, 160.0), [120.0, 60.0, 200.0, 100.0]);
    let id = (p.add_callout(0, point, r, "W", &style(), true, "")).unwrap();
    let line = p.annotation(id).unwrap().callout.unwrap().line;
    let want = [point, (110.0, 80.0), (120.0, 80.0)];
    assert!(same_line(&line, &want), "{line:?}");
    p.rotate_annotation(0, id, 90.0).unwrap();
    seeds::pdf(&p);
    let a = p.annotation(id).unwrap();
    let turned = [140.0, 40.0, 180.0, 120.0];
    assert!((a.turn - 90.0).abs() < 0.01, "{}", a.turn);
    let bounds = frame::bounds(a.frame, a.turn);
    assert!(same_box(bounds, turned), "{:?}", a.frame);
    let line = a.callout.unwrap().line;
    let want = [(80.0, 20.0), (160.0, 30.0), (160.0, 40.0)];
    assert!(same_line(&line, &want), "{line:?}");
    assert_eq!(dict(&p, id).get(b"Rotate").unwrap().as_i64().unwrap(), 270);
    let was = p.state_before();
    assert!(p.rotate_annotation(0, id, 30.0).is_err());
    assert_eq!(p.state_since(&was), []);
}

/// A callout whose text needs more room grows its box down, the line's end moving to the
/// middle of its side again.
#[test]
fn a_callout_grows_to_fit_its_text() {
    let mut p = page();
    let r = [140.0, 40.0, 280.0, 70.0];
    let long = "WALRUS ".repeat(12);
    let id = (p.add_callout(0, POINT, r, &long, &style(), true, "")).unwrap();
    let a = p.annotation(id).unwrap();
    let grown = a.frame[3] > 90.0 && (a.frame[1] - 40.0).abs() < 0.01;
    assert!(grown, "{:?}", a.frame);
    let end = *a.callout.unwrap().line.last().unwrap();
    assert!(near(end, (140.0, (40.0 + a.frame[3]) / 2.0)), "{end:?}");
}

/// On a page turned a quarter, a callout reads upright as shown and points where it was
/// placed.
#[test]
fn a_callout_on_a_turned_page_reads_upright() {
    let mut p = page();
    p.rotate_pages(&[0], 90).unwrap();
    let point = (30.0, 250.0);
    let r = [80.0, 40.0, 180.0, 100.0];
    let id = (p.add_callout(0, point, r, "W", &style(), true, "")).unwrap();
    let a = p.annotation(id).unwrap();
    assert_eq!(a.turn, 0.0);
    assert!(same_box(a.frame, r), "{:?}", a.frame);
    let line = a.callout.unwrap().line;
    assert!(near(line[0], point), "{line:?}");
    assert!(a.bbox[3] > 252.0 && a.bbox[0] < 28.0, "{:?}", a.bbox);
}

/// Flattened, a callout is drawn into the page as it looked; redacted over its box, it goes
/// from the saved file with its text.
#[test]
fn flattening_and_redacting_callouts() {
    let mut p = page();
    callout(&mut p, "WALRUS-FLAT");
    let before = shot(&mut p);
    p.flatten_annotations(None).unwrap();
    assert!(p.annotations().is_empty());
    let after = shot(&mut p);
    for at in [KNEE, (128.0, 70.0), WINGS[0], (150.0, 50.0)] {
        assert_eq!(px(&after, at), px(&before, at), "at {at:?}");
    }
    let mut p = page();
    callout(&mut p, "WALRUS-GONE");
    p.redact(&[(0, [200.0, 60.0, 220.0, 80.0])]).unwrap();
    assert!(p.annotations().is_empty());
    Saved::of(&mut p).assert_gone(&["WALRUS-GONE"]);
}

/// Poppler draws LimarePDF's callout where LimarePDF does: its line through the knee, its
/// arrowhead at the point, its text in the box. Opt-in: needs `pdftoppm`.
#[test]
#[ignore]
fn cross_check_callouts_with_poppler() {
    let mut p = page();
    callout(&mut p, "WALRUS");
    let dir = tool::Scratch::new("callouts");
    let path = dir.join("callout.pdf");
    std::fs::write(&path, p.to_bytes().unwrap()).unwrap();
    let stem = dir.join("callout");
    let mut run = std::process::Command::new("pdftoppm");
    run.args(["-r", "72", "-singlefile", "-png"]);
    run.arg(&path).arg(&stem);
    let ok = tool::output(&mut run).expect("pdftoppm").status.success();
    assert!(ok);
    let img = image::open(stem.with_extension("png")).unwrap().to_rgb8();
    let red = |(x, y): (f32, f32)| {
        (-1..=1).any(|dy: i32| {
            (-1..=1).any(|dx: i32| {
                let (x, y) = ((x as i32 + dx) as u32, (y as i32 + dy) as u32);
                let c = img.get_pixel(x, y).0;
                c[0] > 150 && c[1] < 150 && c[2] < 150
            })
        })
    };
    for at in [KNEE, (128.0, 70.0), WINGS[0], WINGS[1]] {
        assert!(red(at), "nothing at {at:?}");
    }
    let text = (142..278).flat_map(|x| (42..60).map(move |y| (x as f32, y as f32)));
    assert!(text.filter(|&q| red(q)).count() > 40, "no text in the box");
}
