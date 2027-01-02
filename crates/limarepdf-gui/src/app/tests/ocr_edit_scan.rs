//! #347: a scan's text made editable as editing starts on its print, a double-click or Edit
//! text's click: asked the first time in a document, then done at once, the line clicked
//! opened. With app.rs's helpers.

use super::super::ocr::page_editable_summary;
use super::ocr_area::{task_done, test_ctx};
use super::ocr_editable::{prose_page, scanned};
use super::paragraphs::{content, key, status_says, type_in};
use super::*;
use limarepdf_core::Tilt;

/// An app with `pdf` open, the window settled.
fn scan_tab(ctx: &egui::Context, pdf: Pdf) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(ctx, pdf, None, None, false));
    settle(&mut app, ctx);
    app
}

/// The box of `word` on `page` (its text before it was scanned), in page points.
fn word_box(page: &Pdf, word: &str) -> [f32; 4] {
    let words = page.page_words(0).unwrap();
    words.iter().find(|w| w.text == word).expect(word).bbox
}

fn middle_of(page: &Pdf, word: &str) -> (f32, f32) {
    let b = word_box(page, word);
    ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)
}

/// `clicks` clicks (two: a double-click) at point `at` of page `n` (1-based, 612 points
/// wide) with the tool in use, then half a second of frames, so that the next click isn't
/// taken with these.
fn click_page(app: &mut App, ctx: &egui::Context, n: usize, at: (f32, f32), clicks: usize) {
    let tree = settled_at(app, ctx, 1400.0);
    let (page, _) = node(&tree, &format!("Page {n}")).expect("the page");
    let p = page.min + egui::vec2(at.0, at.1) * (page.width() / 612.0);
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..clicks {
        window(app, ctx, 1400.0, vec![press(p, true)]);
        window(app, ctx, 1400.0, vec![press(p, false)]);
    }
    for _ in 0..30 {
        window(app, ctx, 1400.0, vec![]);
    }
}

/// Whether the question by the click is showing.
fn asked(app: &mut App, ctx: &egui::Context) -> bool {
    let tree = settled_at(app, ctx, 1400.0);
    node(&tree, "Make editable").is_some() && node(&tree, "Not now").is_some()
}

fn steps(app: &App) -> usize {
    app.tabs[0].history().1
}

/// The toast of the tab in front, if one shows.
fn toast(app: &App) -> &str {
    let tab = app.tabs[app.active].id;
    let t = app.toasts.iter().find(|t| t.tab == tab);
    t.map_or("", |t| t.text.as_str())
}

/// A double-click on a word of a scan without text asks first, nothing changed meanwhile.
/// Make editable makes the page's text editable in the background, as one step, said in a
/// toast, and opens the line clicked, its word selected: typed over. On the next page the
/// double-click asks nothing. Undo takes both pages back to their scans, byte for byte.
#[test]
fn a_double_click_on_a_scan_asks_then_edits_its_line_and_isnt_asked_again() {
    let ctx = test_ctx();
    let page = prose_page();
    let mut app = scan_tab(&ctx, scanned(&page, 2));
    let was = contents(&app.tabs[0].pdf);
    let before = steps(&app);

    click_page(&mut app, &ctx, 1, middle_of(&page, "fishing"), 2);
    assert!(asked(&mut app, &ctx), "not asked");
    assert!(
        !app.busy && steps(&app) == before,
        "started before the answer"
    );
    click_named(&mut app, &ctx, "Make editable");
    assert!(app.busy, "nothing started");
    task_done(&mut app, &ctx);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(steps(&app), before + 1, "one step");
    assert!(
        toast(&app).starts_with("Page 1's text made editable"),
        "{:?}",
        toast(&app)
    );
    assert!(
        status_says(&tree, "Editing one line"),
        "the line not opened"
    );
    assert!(!asked(&mut app, &ctx), "still asking");
    type_in(&mut app, &ctx, "rowing");
    window(&mut app, &ctx, 1400.0, vec![key(Key::Escape)]);
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(steps(&app), before + 2, "the line a step");
    let text = app.tabs[0].pdf.page_text(0);
    assert!(text.contains("and the rowing"), "{text:?}");

    click_page(&mut app, &ctx, 2, middle_of(&page, "gulls"), 2);
    assert!(!asked(&mut app, &ctx), "asked again");
    task_done(&mut app, &ctx);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(steps(&app), before + 3, "page 2 a step");
    assert!(
        toast(&app).starts_with("Page 2's text made editable"),
        "{:?}",
        toast(&app)
    );
    assert!(
        status_says(&tree, "Editing one line"),
        "page 2's line not opened"
    );
    window(&mut app, &ctx, 1400.0, vec![key(Key::Escape)]);
    settled_at(&mut app, &ctx, 1400.0);

    for _ in 0..3 {
        app.act(&ctx, Act::Undo);
    }
    settled_at(&mut app, &ctx, 1400.0);
    assert!(
        contents(&app.tabs[0].pdf) == was,
        "three Undos, byte for byte"
    );
    assert_eq!(
        app.tabs[0].pdf.page_text(0),
        "",
        "page 1's recognised text stayed"
    );
}

/// The toast says the lines made editable on the page, and those left as scanned with why:
/// one reason said once, several not listed. With none made editable it says why, and that
/// the page can be searched when it was read first; a page left as it was says why too.
#[test]
fn the_toast_says_what_was_made_editable_and_why_lines_were_left() {
    let left = |whys: &[&str]| {
        let left = whys.iter().map(|w| ("words".to_string(), w.to_string()));
        left.collect::<Vec<_>>()
    };
    let says = |lines, whys: &[&str], changed| {
        let r = OcrResult::Converted {
            lines,
            fonts: Vec::new(),
            left: left(whys),
            tilt: None,
            unchecked: 0,
        };
        page_editable_summary(&[(1, r)], changed)
    };
    let plain = "its print isn't on plain paper";
    let font = "its print doesn't match a font closely enough";
    assert_eq!(says(1, &[], true), "Page 2's text made editable: 1 line");
    assert_eq!(
        says(5, &[plain], true),
        format!("Page 2's text made editable: 5 lines; one left as scanned because {plain}")
    );
    assert_eq!(
        says(5, &[plain, plain], true),
        format!("Page 2's text made editable: 5 lines; 2 left as scanned, each because {plain}")
    );
    assert_eq!(
        says(5, &[plain, font], true),
        "Page 2's text made editable: 5 lines; 2 left as scanned, for several reasons"
    );
    // The fonts written in, by most lines first (#349).
    let r = OcrResult::Converted {
        lines: 5,
        fonts: vec!["Crimson Pro".into(), "Times".into()],
        left: left(&[plain]),
        tilt: None,
        unchecked: 0,
    };
    assert_eq!(
        page_editable_summary(&[(1, r)], true),
        format!(
            "Page 2's text made editable: 5 lines in Crimson Pro and Times; one left as \
             scanned because {plain}"
        )
    );
    // A tilted page straightened first, or left tilted with why (#352).
    let tilted = |lines, tilt| OcrResult::Converted {
        lines,
        fonts: Vec::new(),
        left: Vec::new(),
        tilt: Some(tilt),
        unchecked: 0,
    };
    let r = tilted(5, Tilt::Straightened(-2.46));
    assert_eq!(
        page_editable_summary(&[(1, r)], true),
        "Page 2's text made editable: 5 lines; the page was straightened 2.5°"
    );
    let own = "the page has text of its own";
    let r = tilted(5, Tilt::Left(1.04, own.into()));
    assert_eq!(
        page_editable_summary(&[(1, r)], true),
        format!("Page 2's text made editable: 5 lines; the page was tilted 1.0°, not straightened: {own}")
    );
    assert_eq!(
        says(0, &[font], false),
        format!("No line on page 2 could be made editable: {font}")
    );
    assert_eq!(
        says(0, &[plain, font], true),
        "No line on page 2 could be made editable, for several reasons; its text was \
         recognised, so it can be searched and copied"
    );
    let skipped = OcrResult::Skipped("the page has no recognised text".into());
    assert_eq!(
        page_editable_summary(&[(1, skipped)], false),
        "Page 2's text wasn't made editable: the page has no recognised text"
    );
}

/// What every page draws.
fn contents(pdf: &Pdf) -> Vec<Vec<u8>> {
    let ids = pdf.page_ids();
    ids.iter().map(|&id| pdf.doc.get_page_content(id)).collect()
}

/// Edit text and a click on a scan's print ask the same; once its text is editable, the line
/// clicked opens with the caret where clicked: at the end of its last word.
#[test]
fn edit_text_and_a_click_on_a_scan_make_its_text_editable_with_the_caret_there() {
    let ctx = test_ctx();
    let page = prose_page();
    let mut app = scan_tab(&ctx, scanned(&page, 1));
    app.act(&ctx, Act::EditObjectText);
    let w = word_box(&page, "fishing");
    click_page(&mut app, &ctx, 1, (w[2] - 1.0, (w[1] + w[3]) / 2.0), 1);
    assert!(asked(&mut app, &ctx), "not asked");
    click_named(&mut app, &ctx, "Make editable");
    assert!(app.busy, "nothing started");
    task_done(&mut app, &ctx);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(
        status_says(&tree, "Editing one line"),
        "the line not opened"
    );
    type_in(&mut app, &ctx, " boats");
    window(&mut app, &ctx, 1400.0, vec![key(Key::Escape)]);
    settled_at(&mut app, &ctx, 1400.0);
    let text = app.tabs[0].pdf.page_text(0);
    assert!(text.contains("the fishing boats"), "{text:?}");
}

/// Insert > Text still puts new text on a scan, asking nothing.
#[test]
fn insert_text_still_adds_text_on_a_scan() {
    let ctx = test_ctx();
    let mut app = scan_tab(&ctx, scanned(&prose_page(), 1));
    app.act(&ctx, Act::Tool(Tool::Text));
    click_page(&mut app, &ctx, 1, (300.0, 180.0), 1);
    assert!(!asked(&mut app, &ctx), "asked");
    let ed = &app.tabs[0].ed;
    assert!(ed.typing_on_page() && !ed.editing_line(), "no new text");
}

/// On a recognised scan: with its recognised text shown, a double-click corrects it, asking
/// nothing. Unshown, only a double-click on its words asks. Esc closes the question, which
/// is asked again; Not now changes nothing, and isn't asked again in the document: the
/// double-click selects the word, as before.
#[test]
fn not_now_leaves_a_recognised_scan_as_it_is_and_isnt_asked_again() {
    let ctx = test_ctx();
    let page = prose_page();
    let mut scan = scanned(&page, 1);
    let settings = Settings::from_file(None);
    let ocr = ocr_maker(settings.ocr_language, None)().unwrap();
    scan.ocr_pages(&[0], &ocr).unwrap();
    let mut app = scan_tab(&ctx, scan);
    let gulls = middle_of(&page, "gulls");

    app.act(&ctx, Act::ToggleHidden);
    click_page(&mut app, &ctx, 1, gulls, 2);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(status_says(&tree, "Editing one line"), "not corrected");
    assert!(!asked(&mut app, &ctx), "asked while shown");
    window(&mut app, &ctx, 1400.0, vec![key(Key::Escape)]);
    app.act(&ctx, Act::ToggleHidden);
    settled_at(&mut app, &ctx, 1400.0);
    let (was, before) = (content(&app.tabs[0].pdf), steps(&app));

    click_page(&mut app, &ctx, 1, (560.0, 200.0), 2);
    assert!(!asked(&mut app, &ctx), "asked off the words");
    click_page(&mut app, &ctx, 1, gulls, 2);
    assert!(asked(&mut app, &ctx), "not asked");
    window(&mut app, &ctx, 1400.0, vec![key(Key::Escape)]);
    assert!(!asked(&mut app, &ctx), "Esc");
    click_page(&mut app, &ctx, 1, gulls, 2);
    assert!(asked(&mut app, &ctx), "not asked after Esc");
    click_named(&mut app, &ctx, "Not now");
    assert!(!asked(&mut app, &ctx), "Not now");
    click_page(&mut app, &ctx, 1, gulls, 2);
    assert!(!asked(&mut app, &ctx), "asked after Not now");
    assert!(
        app.tabs[0].ed.selection.words().is_some(),
        "no word selected"
    );
    assert!(!app.busy, "started");
    assert_eq!((content(&app.tabs[0].pdf), steps(&app)), (was, before));
}

/// The scan banner's Make text editable makes the document's text editable, as the OCR
/// section's does: in the background, as one step, its report said. The banner goes.
#[test]
fn the_scan_banners_make_text_editable_makes_the_documents_text_editable() {
    let ctx = test_ctx();
    let mut app = scan_tab(&ctx, scanned(&prose_page(), 1));
    let scanned = |app: &App| (app.tabs[0].banners.iter()).any(|b| b.kind == BannerKind::Scanned);
    assert!(scanned(&app), "no banner");
    let before = steps(&app);
    click_named(&mut app, &ctx, "Make text editable");
    assert!(app.busy, "nothing started");
    task_done(&mut app, &ctx);
    assert_eq!(steps(&app), before + 1, "one step");
    let (_, said) = message(&app);
    assert!(said.contains("made editable"), "{said}");
    assert!(!scanned(&app), "the banner stays");
}
