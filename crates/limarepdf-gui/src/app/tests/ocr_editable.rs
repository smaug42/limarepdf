//! #229: a scan's text made editable, Make text editable in the OCR section: read first, as
//! a background task, one step to undo, a tilted scan straightened first (#352); its lines
//! edited after as any page's, a line and its paragraph. With app.rs's helpers.

use super::ocr_area::{task_done, test_ctx};
use super::paragraphs::{content, double_click_word, key, status_says, type_in};
use super::*;
use limarepdf_core::render::{self, encode, ImageFormat, Renderer};
use limarepdf_core::{ImageImport, ObjectKind};

/// The paragraph of [`prose_scan`], its lines 15 points apart.
const PROSE: [&str; 4] = [
    "The harbour was quiet that morning, and the fishing",
    "boats sat low in the water while gulls argued over",
    "the nets drying along the wall. Nobody on the quay",
    "was in a hurry that day.",
];

/// [`prose_page`] scanned at 300 dpi.
fn prose_scan() -> Pdf {
    scanned(&prose_page(), 1)
}

/// A 612 x 216 point page: "Harbour notes" in 14-point bold Helvetica on baseline 40, then
/// PROSE in 12-point Helvetica on 70 to 115, all from x 72.
pub(super) fn prose_page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 216.0).unwrap();
    let bold = FontChoice {
        bold: true,
        ..Default::default()
    };
    p.add_text(0, (72.0, 40.0), "Harbour notes", bold, 14.0, [0.0; 3])
        .unwrap();
    for (i, l) in PROSE.iter().enumerate() {
        let y = 70.0 + 15.0 * i as f32;
        p.add_text(0, (72.0, y), l, FontChoice::default(), 12.0, [0.0; 3])
            .unwrap();
    }
    p
}

/// `p`'s first page scanned at 300 dpi, `pages` times over: a picture a page, no text.
pub(super) fn scanned(p: &Pdf, pages: usize) -> Pdf {
    let hp = render::load(p.clone().snapshot().unwrap(), None).unwrap();
    let b = Renderer::new(&hp).render(0, 300.0 / 72.0).unwrap();
    let png = encode(&b, ImageFormat::Png, 300.0).unwrap();
    let opts = ImageImport {
        dpi: Some(300.0),
        ..Default::default()
    };
    Pdf::from_images(&vec![png; pages], &opts).unwrap()
}

fn steps(app: &App) -> usize {
    app.tabs[0].history().1
}

/// Make text editable reads the scan and writes its lines as text that is seen, as one step
/// to undo, a message saying so. A line is then edited, and its paragraph as one, each a step
/// of its own; three Undos take the page back to the scan, byte for byte.
#[test]
fn a_scans_text_made_editable_is_edited_as_a_line_and_a_paragraph() {
    let ctx = test_ctx();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, prose_scan(), None, None, false));
    settle(&mut app, &ctx);
    let was = content(&app.tabs[0].pdf);
    let before = steps(&app);
    app.reveal(Section::Ocr);
    click_named(&mut app, &ctx, "Make text editable");
    assert!(app.busy, "nothing started");
    task_done(&mut app, &ctx);
    assert_eq!(steps(&app), before + 1, "one step");
    let (_, said) = message(&app);
    assert!(said.contains("made editable"), "{said}");
    app.dialog = Dialog::None;
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    let lines: Vec<_> = objs.iter().filter(|o| o.text.is_some()).collect();
    assert!(
        lines.len() >= 5 && lines.iter().all(|o| !o.hidden),
        "{lines:?}"
    );
    // Half a second of frames, so that the page's clicks aren't counted with the button's:
    // waiting for the task draws none.
    for _ in 0..30 {
        window(&mut app, &ctx, 1400.0, vec![]);
    }

    double_click_word(&mut app, &ctx, "fishing");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(status_says(&tree, "Editing one line"), "a double-click");
    // The double-click selects the word: typed at the line's end instead.
    window(&mut app, &ctx, 1400.0, vec![key(Key::End)]);
    type_in(&mut app, &ctx, " old");
    window(&mut app, &ctx, 1400.0, vec![key(Key::Escape)]);
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(steps(&app), before + 2, "the line a step");
    let text = app.tabs[0].pdf.page_text(0);
    assert!(text.contains("fishing old"), "{text:?}");

    double_click_word(&mut app, &ctx, "gulls");
    app.act(&ctx, Act::EditParagraph);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(status_says(&tree, "Editing a paragraph"), "switched");
    // The end of the row double-clicked, the paragraph's next row run on after it.
    window(&mut app, &ctx, 1400.0, vec![key(Key::End)]);
    type_in(&mut app, &ctx, " grey");
    window(&mut app, &ctx, 1400.0, vec![key(Key::Escape)]);
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(steps(&app), before + 3, "the paragraph a step");
    let text = app.tabs[0].pdf.page_text(0).replace('\n', " ");
    assert!(text.contains("argued over grey the nets"), "{text:?}");

    for _ in 0..3 {
        app.act(&ctx, Act::Undo);
    }
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(content(&app.tabs[0].pdf), was, "three Undos, byte for byte");
    assert_eq!(app.tabs[0].pdf.page_text(0), "", "text left");
}

/// The pixels of page 1's picture.
fn picture(pdf: &Pdf) -> Vec<u8> {
    let objs = pdf.page_objects(0).unwrap();
    let pic = objs.iter().find(|o| o.kind == ObjectKind::Image);
    let drawn = pdf.picture_pixels(0, pic.expect("the scan").id).unwrap();
    drawn.rgba
}

/// A scan tilted 2.5° is straightened as its text is made editable (#352), and the message
/// says by how much; one Undo takes the page back to the tilted scan, byte for byte, its
/// picture too.
#[test]
fn a_tilted_scan_is_straightened_and_one_undo_takes_it_back() {
    let ctx = test_ctx();
    let mut page = prose_page();
    // About the page's middle, in displayed-page space (y down).
    let (s, c) = 2.5f32.to_radians().sin_cos();
    let (cx, cy) = (306.0, 108.0);
    let m = [c, s, -s, c, cx - c * cx + s * cy, cy - s * cx - c * cy];
    let all: Vec<_> = (0..page.page_objects(0).unwrap().len())
        .map(|i| (i, m))
        .collect();
    page.transform_objects(0, &all).unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(&ctx, scanned(&page, 1), None, None, false));
    settle(&mut app, &ctx);
    let (was, pic) = (content(&app.tabs[0].pdf), picture(&app.tabs[0].pdf));
    let before = steps(&app);
    app.reveal(Section::Ocr);
    click_named(&mut app, &ctx, "Make text editable");
    assert!(app.busy, "nothing started");
    task_done(&mut app, &ctx);
    assert_eq!(steps(&app), before + 1, "one step");
    let (_, said) = message(&app);
    let by = said.split_once("Page 1: straightened ");
    let by: f32 = (by.and_then(|(_, a)| a.split_once('°')))
        .and_then(|(a, _)| a.parse().ok())
        .expect(said);
    assert!((by - 2.5).abs() <= 0.15, "{said}");
    assert_ne!(picture(&app.tabs[0].pdf), pic, "not straightened");
    app.dialog = Dialog::None;

    app.act(&ctx, Act::Undo);
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(content(&app.tabs[0].pdf), was, "one Undo, byte for byte");
    assert!(picture(&app.tabs[0].pdf) == pic, "its picture");
    assert_eq!(app.tabs[0].pdf.page_text(0), "", "text left");
}
