//! #369: a picture of text on a page with text of its own leads to its text, recognised and
//! made editable: a selected picture's Make text editable, the toast after recognising a
//! picture or an area, editing started on the picture (Edit text and a click, or a
//! double-click), asked first as on a scan (#347), and a drag over it that selects none of
//! its text. With app.rs's helpers.

use super::super::ocr::area_editable_summary;
use super::ocr_area::{lines_png, scan, task_done, test_ctx};
use super::paragraphs::{key, status_says, type_in};
use super::*;
use limarepdf_core::PageObject;

/// Where [`picture_page`] shows its picture of text, in page points: [`lines_png`], 4 x 2
/// inches, its lines' baselines 40 and 70 points below its top, from 16 points in.
const PICTURE: [f32; 4] = [72.0, 96.0, 360.0, 240.0];
/// [`picture_page`]'s own line of text, above the picture.
const OWN: &str = "Harbour board minutes";
/// A point on "Ottawa", in the picture's first line, and on "kilograms", in its second.
const OTTAWA: (f32, f32) = (205.0, 131.0);
const KILOGRAMS: (f32, f32) = (220.0, 161.0);

/// A 6 x 4 inch page of its own line of text, [`OWN`], and under it a picture of two lines of
/// text at [`PICTURE`]: a picture of text in an ordinary page.
fn picture_page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 432.0, 288.0).unwrap();
    p.add_text(0, (36.0, 40.0), OWN, FontChoice::default(), 14.0, [0.0; 3])
        .unwrap();
    p.add_image(0, PICTURE, &lines_png()).unwrap();
    p
}

/// An app with `pdf` open, the window settled.
fn tab_with(ctx: &egui::Context, pdf: Pdf) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    assert!(app.add_tab(ctx, pdf, None, None, false));
    settle(&mut app, ctx);
    app
}

/// Page 1's picture, by its place among the page's objects.
fn picture(app: &App) -> usize {
    (app.tabs[0].pdf.page_objects(0).unwrap().iter())
        .position(|o| o.kind == limarepdf_core::ObjectKind::Image)
        .expect("the picture")
}

/// Where page point `at` of page 1, `width` points wide, is on the screen.
fn on_screen(app: &mut App, ctx: &egui::Context, at: (f32, f32), width: f32) -> egui::Pos2 {
    let tree = settled_at(app, ctx, 1400.0);
    let (page, _) = node(&tree, "Page 1").expect("the page");
    page.min + egui::vec2(at.0, at.1) * (page.width() / width)
}

/// `clicks` clicks (two: a double-click) at point `at` of page 1, `width` points wide, with
/// the tool in use, then half a second of frames, so that the next click isn't taken with
/// these.
fn click_at(app: &mut App, ctx: &egui::Context, at: (f32, f32), width: f32, clicks: usize) {
    let p = on_screen(app, ctx, at, width);
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    for _ in 0..clicks {
        window(app, ctx, 1400.0, vec![press(p, true)]);
        window(app, ctx, 1400.0, vec![press(p, false)]);
    }
    for _ in 0..30 {
        window(app, ctx, 1400.0, vec![]);
    }
}

/// A drag from page point `from` to `to` on [`picture_page`] with the tool in use.
fn drag_on(app: &mut App, ctx: &egui::Context, from: (f32, f32), to: (f32, f32)) {
    let (a, b) = (
        on_screen(app, ctx, from, 432.0),
        on_screen(app, ctx, to, 432.0),
    );
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(a)]);
    window(app, ctx, 1400.0, vec![press(a, true)]);
    for i in 1..=4 {
        let p = a + (b - a) * (i as f32 / 4.0);
        window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    }
    window(app, ctx, 1400.0, vec![press(b, false)]);
    settle(app, ctx);
}

fn steps(app: &App) -> usize {
    app.tabs[0].history().1
}

/// Whether `word` is on page 1 in a line that is seen, and in none recognised.
fn seen(app: &App, word: &str) -> bool {
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    let has = |o: &&PageObject| o.text.as_deref().unwrap_or("").contains(word);
    objs.iter().any(|o| has(&o) && !o.hidden) && !objs.iter().any(|o| has(&o) && o.hidden)
}

/// Whether page 1 has recognised text.
fn recognised(app: &App) -> bool {
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    objs.iter()
        .any(|o| o.kind == limarepdf_core::ObjectKind::Text && o.hidden)
}

/// Whether the question by the click is showing.
fn asked(app: &mut App, ctx: &egui::Context) -> bool {
    let tree = settled_at(app, ctx, 1400.0);
    node(&tree, "Make editable").is_some() && node(&tree, "Not now").is_some()
}

/// Click the control called `name` in the note by the pointer that starts `note`: of the
/// controls so called, the first under it.
fn click_in_note(app: &mut App, ctx: &egui::Context, note: &str, name: &str) {
    let tree = settled_at(app, ctx, 1400.0);
    let said = (tree.nodes.iter())
        .find(|(_, n)| n.value().is_some_and(|v| v.starts_with(note)))
        .and_then(|(_, n)| n.bounds())
        .expect("no note");
    let b = (tree.nodes.iter())
        .filter(|(_, n)| n.label() == Some(name))
        .filter_map(|(_, n)| n.bounds())
        .filter(|b| b.y0 >= said.y1 - 1.0 && b.x0 < said.x1 && b.x1 > said.x0)
        .min_by(|a, b| a.y0.total_cmp(&b.y0))
        .unwrap_or_else(|| panic!("no {name} in the note"));
    let p = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    window(app, ctx, 1400.0, vec![press(p, true)]);
    window(app, ctx, 1400.0, vec![press(p, false)]);
}

/// The toast's next step: the area it offers to make editable.
fn offered(app: &App) -> Option<(usize, [f32; 4])> {
    let front = app.tabs[app.active].id;
    let (page, area, _) = app.toasts.iter().find(|t| t.tab == front)?.then?;
    Some((page, area))
}

/// A selected picture's Make text editable reads it first, as it has no recognised text, and
/// writes its lines as text that is seen, their print taken out: one step, said in a toast.
/// The page's own line is kept; Undo takes it all back.
#[test]
fn a_selected_pictures_make_text_editable_writes_its_lines() {
    let ctx = test_ctx();
    let mut app = tab_with(&ctx, picture_page());
    app.act(&ctx, Act::Tool(Tool::Select));
    let picture = picture(&app);
    select(&mut app, &ctx, &[picture]);
    let before = steps(&app);
    click_named(&mut app, &ctx, "Make text editable");
    assert!(app.busy, "nothing started");
    task_done(&mut app, &ctx);
    assert_eq!(steps(&app), before + 1, "one step");
    assert!(
        seen(&app, "Ottawa") && seen(&app, "kilograms"),
        "not made editable"
    );
    assert!(seen(&app, OWN) && !recognised(&app), "the page's own line");
    let said = toast(&app).expect("no toast");
    assert!(
        said.starts_with("The picture's text made editable: 2 lines"),
        "{said}"
    );
    app.act(&ctx, Act::Undo);
    assert_eq!(app.tabs[0].pdf.page_text(0).trim(), OWN);
}

/// Recognising an area with the area tool says so in a toast with Make text editable, which
/// makes that area's text editable, and only that: the line below it isn't read. Recognising a
/// selected picture offers its box. Another change takes the offer away with the toast.
#[test]
fn recognising_a_picture_or_an_area_offers_to_make_it_editable() {
    let ctx = test_ctx();
    let mut app = tab_with(&ctx, picture_page());
    app.act(&ctx, Act::Tool(Tool::OcrArea));
    let before = steps(&app);
    drag_on(&mut app, &ctx, (74.0, 112.0), (358.0, 142.0));
    task_done(&mut app, &ctx);
    let said = toast(&app).expect("no toast");
    assert!(said.contains("words recognised in the area"), "{said}");
    assert!(offered(&app).is_some(), "no Make text editable");
    click_named(&mut app, &ctx, "Make text editable");
    assert!(app.busy, "nothing started");
    task_done(&mut app, &ctx);
    assert_eq!(steps(&app), before + 2, "a step each");
    assert!(seen(&app, "Ottawa"), "not made editable");
    assert!(
        !app.tabs[0].pdf.page_text(0).contains("kilograms"),
        "the line below read"
    );
    let said = toast(&app).expect("no toast");
    assert!(
        said.starts_with("The area's text made editable: 1 line"),
        "{said}"
    );
    assert!(offered(&app).is_none(), "offered again");

    let mut app = tab_with(&ctx, picture_page());
    app.act(&ctx, Act::Tool(Tool::Select));
    let picture = picture(&app);
    select(&mut app, &ctx, &[picture]);
    click_named(&mut app, &ctx, "Recognise text");
    task_done(&mut app, &ctx);
    assert!(recognised(&app), "not recognised");
    let (page, area) = offered(&app).expect("no Make text editable");
    let b = app.tabs[0].pdf.page_objects(0).unwrap()[picture].bbox;
    assert_eq!((page, area), (0, b));
    app.act(&ctx, Act::Undo);
    settle(&mut app, &ctx);
    assert!(
        toast(&app).is_none() && offered(&app).is_none(),
        "the offer stayed"
    );
}

/// A picture's text recognised, by its panel or by the drag's note, is said to be the
/// picture's, in the toast and in the one after its Make text editable (#355).
#[test]
fn a_pictures_toasts_speak_of_the_picture() {
    let ctx = test_ctx();
    let mut app = tab_with(&ctx, picture_page());
    app.act(&ctx, Act::Tool(Tool::Select));
    let picture = picture(&app);
    select(&mut app, &ctx, &[picture]);
    click_named(&mut app, &ctx, "Recognise text");
    task_done(&mut app, &ctx);
    let said = toast(&app).expect("no toast");
    assert!(said.contains("words recognised in the picture"), "{said}");
    click_named(&mut app, &ctx, "Make text editable");
    task_done(&mut app, &ctx);
    let said = toast(&app).expect("no toast");
    assert!(
        said.starts_with("The picture's text made editable: 2 lines"),
        "{said}"
    );

    let note = "Its text can't be selected until it is recognised.";
    let mut app = tab_with(&ctx, picture_page());
    drag_on(&mut app, &ctx, (100.0, 131.0), (300.0, 131.0));
    click_in_note(&mut app, &ctx, note, "Recognise text");
    task_done(&mut app, &ctx);
    let said = toast(&app).expect("no toast");
    assert!(said.contains("words recognised in the picture"), "{said}");
}

/// Edit text and a click on a picture whose text isn't recognised ask first, as on a scan;
/// Make editable makes the picture's text editable and opens the line clicked, the caret
/// there.
#[test]
fn edit_text_and_a_click_on_a_picture_ask_then_open_its_line() {
    let ctx = test_ctx();
    let mut app = tab_with(&ctx, picture_page());
    app.act(&ctx, Act::EditObjectText);
    click_at(&mut app, &ctx, KILOGRAMS, 432.0, 1);
    assert!(asked(&mut app, &ctx), "not asked");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let question = "Make this picture's text editable?";
    assert!(status_says(&tree, question), "not asked of the picture");
    let before = steps(&app);
    click_named(&mut app, &ctx, "Make editable");
    assert!(app.busy, "nothing started");
    task_done(&mut app, &ctx);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(steps(&app), before + 1, "one step");
    assert!(
        status_says(&tree, "Editing one line"),
        "the line not opened"
    );
    window(&mut app, &ctx, 1400.0, vec![key(Key::End)]);
    type_in(&mut app, &ctx, " net");
    window(&mut app, &ctx, 1400.0, vec![key(Key::Escape)]);
    settled_at(&mut app, &ctx, 1400.0);
    let text = app.tabs[0].pdf.page_text(0);
    assert!(text.contains("kilograms. net"), "{text:?}");
    assert!(seen(&app, OWN), "the page's own line");
}

/// A double-click on a picture whose text isn't recognised asks first; Not now changes
/// nothing, and isn't asked again in the document, by either way in: a double-click does what
/// it did before, and Edit text's click puts new text there.
#[test]
fn not_now_on_a_picture_isnt_asked_again() {
    let ctx = test_ctx();
    let mut app = tab_with(&ctx, picture_page());
    let (was, before) = (app.tabs[0].pdf.to_bytes().unwrap(), steps(&app));
    click_at(&mut app, &ctx, OTTAWA, 432.0, 2);
    assert!(asked(&mut app, &ctx), "not asked");
    assert!(!app.busy, "started before the answer");
    click_named(&mut app, &ctx, "Not now");
    assert!(!asked(&mut app, &ctx), "Not now");
    click_at(&mut app, &ctx, OTTAWA, 432.0, 2);
    assert!(!asked(&mut app, &ctx), "asked after Not now");
    app.act(&ctx, Act::EditObjectText);
    click_at(&mut app, &ctx, OTTAWA, 432.0, 1);
    assert!(!asked(&mut app, &ctx), "Edit text asked after Not now");
    let ed = &app.tabs[0].ed;
    assert!(ed.typing_on_page() && !ed.editing_line(), "no new text");
    assert!(!app.busy, "started");
    assert_eq!(steps(&app), before);
    assert!(app.tabs[0].pdf.to_bytes().unwrap() == was, "changed");
}

/// A drag within a picture whose text isn't recognised selects none of its text, and a note
/// by the pointer offers Recognise text, which reads the picture; its toast offers Make text
/// editable. Recognised, a drag there selects its words, and no note shows. On a scan, where
/// a drag selects the words nearest it, the page's own here, the same.
#[test]
fn a_drag_over_a_picture_without_text_offers_to_recognise_it() {
    let ctx = test_ctx();
    let note = "Its text can't be selected until it is recognised.";
    let mut app = tab_with(&ctx, scan(true));
    let (a, b) = (
        on_screen(&mut app, &ctx, (30.0, 35.0), 288.0),
        on_screen(&mut app, &ctx, (180.0, 35.0), 288.0),
    );
    window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(a)]);
    window(&mut app, &ctx, 1400.0, vec![press(a, true)]);
    for i in 1..=4 {
        let p = a + (b - a) * (i as f32 / 4.0);
        window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    }
    window(&mut app, &ctx, 1400.0, vec![press(b, false)]);
    let tree = settle(&mut app, &ctx);
    assert!(
        app.tabs[0].ed.selection.words().is_none(),
        "the stamp selected"
    );
    assert!(status_says(&tree, note), "no note on the scan");

    let mut app = tab_with(&ctx, picture_page());
    drag_on(&mut app, &ctx, (100.0, 131.0), (300.0, 131.0));
    assert!(app.tabs[0].ed.selection.words().is_none(), "words selected");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(status_says(&tree, note), "no note");
    click_in_note(&mut app, &ctx, note, "Recognise text");
    assert!(app.busy, "nothing started");
    task_done(&mut app, &ctx);
    assert!(recognised(&app), "not recognised");
    assert!(app.tabs[0].pdf.page_text(0).contains("Ottawa"));
    assert!(offered(&app).is_some(), "no Make text editable");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(!status_says(&tree, note), "the note stayed");

    // The picture the first drag selected let go, so that a drag on it doesn't move it.
    click_at(&mut app, &ctx, (400.0, 270.0), 432.0, 1);
    drag_on(&mut app, &ctx, (100.0, 131.0), (300.0, 131.0));
    assert!(
        app.tabs[0].ed.selection.words().is_some(),
        "no words selected"
    );
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(!status_says(&tree, note), "a note over recognised text");
}

/// The drag's note doesn't cover the floating bar of the picture the drag's press selected
/// (#355): with a caption right above the picture, the bar goes under it, where the note of a
/// drag ending low in the picture went too. A drag higher up keeps the note by the pointer.
#[test]
fn the_drag_note_leaves_the_pictures_bar_clear() {
    let ctx = test_ctx();
    let note = "Its text can't be selected until it is recognised.";
    let mut pdf = picture_page();
    let caption = "Figure 2. The gauge log, as kept at the weir";
    pdf.add_text(
        0,
        (72.0, 90.0),
        caption,
        FontChoice::default(),
        11.0,
        [0.0; 3],
    )
    .unwrap();
    for (from, to) in [
        ((340.0, 226.0), (150.0, 226.0)),
        ((340.0, 131.0), (150.0, 131.0)),
    ] {
        let mut app = tab_with(&ctx, pdf.clone());
        drag_on(&mut app, &ctx, from, to);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        let bar = app.tabs[0].ed.bar_rect.0;
        assert!(bar.is_positive(), "no floating bar");
        let rect = |b: egui::accesskit::Rect| {
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            )
        };
        let said = (tree.nodes.iter())
            .find(|(_, n)| n.value() == Some(note))
            .and_then(|(_, n)| n.bounds())
            .map(rect)
            .expect("no note");
        let button = (tree.nodes.iter())
            .filter(|(_, n)| n.label() == Some("Recognise text"))
            .filter_map(|(_, n)| n.bounds().map(rect))
            .find(|b| b.min.y >= said.max.y - 1.0)
            .expect("no Recognise text in the note");
        let margin = ctx.global_style().spacing.menu_margin.left as f32;
        let shown = said.union(button).expand(margin);
        assert!(!shown.intersects(bar), "{shown:?} over the bar at {bar:?}");
        assert!(status_says(&tree, note), "no note");
    }
}

/// A scan with a line of the page's own text, a stamped number, which #347's way in leaves
/// alone: a double-click on its print asks, and Make editable makes its picture's text
/// editable, the stamp kept.
#[test]
fn a_stamped_scans_print_is_made_editable_where_clicked() {
    let ctx = test_ctx();
    let mut app = tab_with(&ctx, scan(true));
    click_at(&mut app, &ctx, (140.0, 35.0), 288.0, 2);
    assert!(asked(&mut app, &ctx), "not asked");
    click_named(&mut app, &ctx, "Make editable");
    task_done(&mut app, &ctx);
    assert!(
        seen(&app, "Ottawa") && seen(&app, "kilograms"),
        "not made editable"
    );
    assert!(seen(&app, "LIM-000123"), "the stamp");
    let said = toast(&app).expect("no toast");
    assert!(
        said.starts_with("The picture's text made editable: 2 lines"),
        "{said}"
    );
}

/// A picture's Make text editable while a task changes its document waits: greyed in the
/// inspector, which says so (#444), it starts nothing; the task under way goes on.
#[test]
fn make_text_editable_waits_while_a_task_runs() {
    let ctx = test_ctx();
    let mut app = tab_with(&ctx, picture_page());
    app.act(&ctx, Act::Tool(Tool::Select));
    let picture = picture(&app);
    select(&mut app, &ctx, &[picture]);
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    click_named(&mut app, &ctx, "Recognise text");
    assert!(app.busy, "nothing started");
    let jobs = app.jobs.len();
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let make = "Make text editable";
    let greyed = (tree.nodes.iter()).any(|(_, n)| n.label() == Some(make) && n.is_disabled());
    assert!(greyed, "{make} can be used");
    let waits = "Changes wait until the task under way finishes.";
    let said = (tree.nodes.iter()).any(|(_, n)| n.value() == Some(waits));
    assert!(said, "the inspector doesn't say it waits");
    click_named(&mut app, &ctx, make);
    assert_eq!(app.jobs.len(), jobs, "a second task started");
    go.send(()).unwrap();
    task_done(&mut app, &ctx);
    assert!(recognised(&app), "the task under way stopped");
}

/// The toast says what was made editable in a picture or an area, as a page's: the lines
/// written and those left as they were, with why, or why none was.
#[test]
fn the_toast_says_what_was_made_editable_in_an_area() {
    let left = |whys: &[&str]| {
        let left = whys.iter().map(|w| ("words".to_string(), w.to_string()));
        left.collect::<Vec<_>>()
    };
    let says = |lines, whys: &[&str], picture| {
        let r = OcrResult::Converted {
            lines,
            fonts: Vec::new(),
            left: left(whys),
            tilt: None,
            unchecked: 0,
        };
        area_editable_summary(&[(1, r)], true, picture)
    };
    let plain = "its print isn't on plain paper";
    let font = "its print doesn't match a font closely enough";
    assert_eq!(
        says(1, &[], true),
        "The picture's text made editable: 1 line"
    );
    assert_eq!(
        says(5, &[plain], true),
        format!("The picture's text made editable: 5 lines; one left as it was because {plain}")
    );
    assert_eq!(
        says(5, &[plain, plain], false),
        format!(
            "The area's text made editable: 5 lines; 2 left as they were, each because {plain}"
        )
    );
    assert_eq!(
        says(0, &[plain, font], false),
        "No line in the area could be made editable, for several reasons; its text was \
         recognised, so it can be searched and copied"
    );
    let none = OcrResult::Skipped("no text found besides the page's own".into());
    assert_eq!(
        area_editable_summary(&[(0, none)], false, true),
        "The picture's text wasn't made editable: no text found besides the page's own"
    );
}
