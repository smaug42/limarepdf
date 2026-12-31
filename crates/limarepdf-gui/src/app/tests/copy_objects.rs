//! Objects copied and pasted (#240): Cut, Copy and Paste for shapes, pictures and lines of
//! page text, on any page of any document, where they were, and 10 points on from them on
//! their own page; Duplicate beside them; and what was copied last, in LimarePDF or another
//! app, is what Paste pastes (Q3).

use super::clipboard_pictures::{images_copied, paste, teal, wait_for_copy};
use super::*;
use limarepdf_core::{ObjectKind, PathStyle, Shape};

/// The red box on page 1 (page points, y down).
const BOX: [f32; 4] = [100.0, 100.0, 200.0, 160.0];
/// The line under it.
const LINE: &str = "A red box";

/// A tab of two Letter pages, the first with a red box at [`BOX`] and [`LINE`] under it,
/// with the arrow; the box's and the line's places among the page's objects.
fn box_tab() -> (egui::Context, App, usize, usize) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    pdf.insert_blank(1, 612.0, 792.0).unwrap();
    let red = PathStyle {
        fill: Some([0.9, 0.1, 0.1]),
        stroke: None,
        line_width: 1.0,
    };
    pdf.add_shape(0, Shape::Rect, BOX, &red).unwrap();
    let font = FontChoice::default();
    pdf.add_text(0, (100.0, 200.0), LINE, font, 12.0, [0.0; 3])
        .unwrap();
    let objs = pdf.page_objects(0).unwrap();
    let find = |k| objs.iter().position(|o| o.kind == k).unwrap();
    let (shape, line) = (find(ObjectKind::Path), find(ObjectKind::Text));
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    settle(&mut app, &ctx);
    (ctx, app, shape, line)
}

/// Where each shape on `page` of the tab in front is.
fn shapes(app: &App, page: usize) -> Vec<[f32; 4]> {
    let objs = app.tabs[app.active].pdf.page_objects(page).unwrap();
    (objs.iter())
        .filter(|o| o.kind == ObjectKind::Path)
        .map(|o| o.bbox)
        .collect()
}

/// The lines of page text on `page` of the tab in front.
fn lines(app: &App, page: usize) -> Vec<String> {
    line_texts(&app.tabs[app.active].pdf, page)
}

fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.5)
}

fn shifted(b: [f32; 4], by: f32) -> [f32; 4] {
    [b[0] + by, b[1] + by, b[2] + by, b[3] + by]
}

/// `event` (the system's Copy or Cut) with objects selected, and the picture of them other
/// apps get, once it is drawn.
fn copy(app: &mut App, ctx: &egui::Context, event: egui::Event) -> egui::ColorImage {
    let mut copied = images_copied(app, ctx, vec![event]);
    if copied.is_empty() {
        copied = wait_for_copy(app, ctx);
    }
    assert_eq!(copied.len(), 1, "not one picture");
    copied.remove(0)
}

/// Ctrl+V with `picture` on the system's clipboard.
fn paste_picture(app: &mut App, ctx: &egui::Context, picture: &egui::ColorImage) {
    images_copied(app, ctx, paste(picture.clone()));
    settle(app, ctx);
}

/// Ctrl+V with `text` on the system's clipboard.
fn paste_text(app: &mut App, ctx: &egui::Context, text: &str) {
    window(app, ctx, 1400.0, vec![egui::Event::Paste(text.into())]);
    settle(app, ctx);
}

/// The page in view of the tab in front made `page`, nothing selected.
fn go_to(app: &mut App, ctx: &egui::Context, page: usize) {
    let t = &mut app.tabs[app.active];
    t.ed.selection = Selection::None;
    t.go_to(page);
    settle(app, ctx);
    assert_eq!(app.tabs[app.active].current, page, "not on the page");
}

/// The note shown last, as a toast.
fn note(app: &App) -> String {
    app.toasts.last().map_or(String::new(), |t| t.text.clone())
}

/// A shape copied with Ctrl+C gives other apps a picture of it as it shows, the document
/// as it was; Ctrl+V with that picture back on the system's clipboard pastes the shape
/// itself where it was, on another page and in another document, selected, in one undo
/// step. Before, Copy was greyed for a shape.
#[test]
fn a_shape_copied_pastes_on_another_page_and_document_where_it_was() {
    let (ctx, mut app, shape, _) = box_tab();
    select(&mut app, &ctx, &[shape]);
    let state = app.state(&ctx);
    assert!((actions::get(Act::Copy).enabled)(&state), "Copy greyed");
    let picture = copy(&mut app, &ctx, egui::Event::Copy);
    // 100 by 60 points, drawn twice as large.
    assert_eq!(picture.resolution(), [200, 120]);
    let middle = picture.pixels()[60 * 200 + 100].to_srgba_unmultiplied();
    assert!(middle[0] > 200 && middle[1] < 60, "{middle:?}");
    assert!(!app.tabs[0].can_undo(), "Copy changed the document");
    assert!(app.status.starts_with("Copied the shape"), "{}", app.status);

    go_to(&mut app, &ctx, 1);
    paste_picture(&mut app, &ctx, &picture);
    let on = shapes(&app, 1);
    assert!(on.len() == 1 && near(on[0], BOX), "{on:?}");
    assert_eq!(held(&app), Some((1, vec![0])), "not selected");
    assert_eq!(app.tabs[0].history().1, 1, "not one step");
    assert_eq!(note(&app), "Added a copy of the object");
    app.act(&ctx, Act::Undo);
    assert!(shapes(&app, 1).is_empty(), "Undo left it");

    // Another document, of a smaller page: where it was all the same.
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 300.0, 300.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    settle(&mut app, &ctx);
    paste_picture(&mut app, &ctx, &picture);
    let on = shapes(&app, 0);
    assert!(on.len() == 1 && near(on[0], BOX), "{on:?}");
}

/// On its own page a copy goes 10 points right and down each time. Cut takes the shape out
/// at once, in one undo step its toast calls a cut; the first paste after it puts the
/// shape back where it was.
#[test]
fn on_its_own_page_copies_go_on_and_a_cut_comes_back() {
    let (ctx, mut app, shape, _) = box_tab();
    select(&mut app, &ctx, &[shape]);
    let picture = copy(&mut app, &ctx, egui::Event::Copy);
    paste_picture(&mut app, &ctx, &picture);
    paste_picture(&mut app, &ctx, &picture);
    let on = shapes(&app, 0);
    let want = [BOX, shifted(BOX, 10.0), shifted(BOX, 20.0)];
    assert!(on.iter().zip(&want).all(|(&a, &b)| near(a, b)), "{on:?}");

    select(&mut app, &ctx, &[shape]);
    let before = app.tabs[0].history().1;
    let picture = copy(&mut app, &ctx, egui::Event::Cut);
    settle(&mut app, &ctx);
    let on = shapes(&app, 0);
    assert!(!on.iter().any(|&b| near(b, BOX)), "stayed: {on:?}");
    assert_eq!(app.tabs[0].history().1, before + 1, "not one step");
    assert_eq!(note(&app), "Cut the shape");
    assert!(app.status.starts_with("Cut the shape"), "{}", app.status);
    paste_picture(&mut app, &ctx, &picture);
    let on = shapes(&app, 0);
    assert!(on.iter().any(|&b| near(b, BOX)), "not back: {on:?}");
}

/// Lines alone give other apps their text; that text pasted back, they are lines of page
/// text again, where they were. Cut takes them out, their text on the clipboard.
#[test]
fn lines_give_their_text_and_paste_back_as_lines() {
    let (ctx, mut app, _, line) = box_tab();
    select(&mut app, &ctx, &[line]);
    let said = copied_by(&mut app, &ctx, vec![egui::Event::Copy]);
    assert_eq!(said, [LINE]);
    go_to(&mut app, &ctx, 1);
    paste_text(&mut app, &ctx, LINE);
    assert_eq!(lines(&app, 1), [LINE]);
    let was = app.tabs[0].pdf.page_objects(0).unwrap()[line].bbox;
    let now = app.tabs[0].pdf.page_objects(1).unwrap()[0].bbox;
    assert!(near(now, was), "{now:?} {was:?}");

    // Cut, from page 1.
    app.tabs[0].go_to(0);
    select(&mut app, &ctx, &[line]);
    let said = copied_by(&mut app, &ctx, vec![egui::Event::Cut]);
    settle(&mut app, &ctx);
    assert_eq!(said, [LINE]);
    assert!(lines(&app, 0).is_empty(), "the line stayed");
    assert_eq!(note(&app), "Cut the line");
}

/// What was copied last wins (Q3), as in a word processor: a picture copied in another app
/// since is pasted as a picture, and LimarePDF lets go of the objects; other text is
/// pasted as text is (here nowhere: where to click is said), and the lines are let go of;
/// so too pages copied.
#[test]
fn what_was_copied_last_elsewhere_wins() {
    let (ctx, mut app, shape, line) = box_tab();
    select(&mut app, &ctx, &[shape]);
    copy(&mut app, &ctx, egui::Event::Copy);
    go_to(&mut app, &ctx, 1);
    paste_picture(&mut app, &ctx, &teal(40, 20));
    assert!(app.copied_objects.is_none(), "still held");
    assert!(shapes(&app, 1).is_empty(), "the shape was pasted");
    let objs = app.tabs[0].pdf.page_objects(1).unwrap();
    let picture = objs.len() == 1 && objs[0].kind == ObjectKind::Image;
    assert!(picture, "no picture");

    app.tabs[0].go_to(0);
    select(&mut app, &ctx, &[line]);
    copied_by(&mut app, &ctx, vec![egui::Event::Copy]);
    go_to(&mut app, &ctx, 1);
    paste_text(&mut app, &ctx, "other");
    assert!(app.copied_objects.is_none(), "still held");
    assert!(lines(&app, 1).is_empty(), "the line was pasted");
    let said = note(&app);
    assert!(said.starts_with("To paste, click"), "{said}");

    app.tabs[0].ed.selection = Selection::pages_from([0].into());
    copied_by(&mut app, &ctx, vec![egui::Event::Copy]);
    assert!(app.copied_pages.is_some(), "not copied");
    app.tabs[0].ed.selection = Selection::None;
    paste_text(&mut app, &ctx, "other");
    assert!(app.copied_pages.is_none(), "still held");
    assert_eq!(app.tabs[0].page_count(), 2, "the pages were pasted");
}

/// The band's Paste asks the system's clipboard first: its picture of the objects pastes
/// them, and nothing coming in the wait pastes them all the same.
#[test]
fn the_bands_paste_asks_the_system_first() {
    let (ctx, mut app, shape, _) = box_tab();
    select(&mut app, &ctx, &[shape]);
    let picture = copy(&mut app, &ctx, egui::Event::Copy);
    go_to(&mut app, &ctx, 1);
    app.act(&ctx, Act::Paste);
    assert!(app.paste_asked.is_some(), "the system wasn't asked");
    assert!(shapes(&app, 1).is_empty(), "pasted before the answer");
    paste_picture(&mut app, &ctx, &picture);
    assert_eq!(shapes(&app, 1).len(), 1, "not pasted");
    app.act(&ctx, Act::Paste);
    for _ in 0..70 {
        images_copied(&mut app, &ctx, vec![]);
    }
    assert!(app.paste_asked.is_none(), "still waiting");
    assert_eq!(shapes(&app, 1).len(), 2, "nothing came: not pasted");
}

/// Ctrl+D puts a copy of the objects selected 10 points right of and below them, in one
/// undo step, selected; what was copied before stays to paste.
#[test]
fn duplicate_puts_a_copy_beside_the_objects() {
    let (ctx, mut app, shape, line) = box_tab();
    select(&mut app, &ctx, &[shape, line]);
    let duplicate = vec![key_with(Key::D, egui::Modifiers::COMMAND)];
    window(&mut app, &ctx, 1400.0, duplicate);
    settle(&mut app, &ctx);
    let on = shapes(&app, 0);
    assert!(on.len() == 2 && near(on[1], shifted(BOX, 10.0)), "{on:?}");
    assert_eq!(lines(&app, 0), [LINE, LINE]);
    assert_eq!(held(&app), Some((0, vec![2, 3])), "not selected");
    assert_eq!(app.tabs[0].history().1, 1, "not one step");
    assert!(app.copied_objects.is_none(), "put on the clipboard");
}

/// A shape's and a line's right-click menus start with Cut and Copy, as a picture's do
/// (#463); in Organise, Ctrl+V with objects held says to go back to the page view.
#[test]
fn menus_have_cut_and_copy_and_organise_says_where_to_paste() {
    let (ctx, mut app, shape, line) = box_tab();
    for id in [shape, line] {
        select(&mut app, &ctx, &[id]);
        let menu = actions::context_items(&app.tabs[0].ed.selection);
        assert_eq!(menu[0], [Act::Cut, Act::Copy], "object {id}");
    }
    select(&mut app, &ctx, &[shape]);
    let picture = copy(&mut app, &ctx, egui::Event::Copy);
    app.act(&ctx, Act::Organise);
    settle(&mut app, &ctx);
    paste_picture(&mut app, &ctx, &picture);
    let said = note(&app);
    assert!(said.contains("go back to the page view"), "{said}");
    assert_eq!(shapes(&app, 0).len(), 1, "pasted in Organise");
}

/// The pages of the tab in front scrolled up `by` points with the wheel, the pointer over
/// the page named `over`, the scroll let run its course.
pub(super) fn scroll_up(app: &mut App, ctx: &egui::Context, over: &str, by: f32) {
    let tree = settle(app, ctx);
    let (page, _) = node(&tree, over).expect("the page to scroll over");
    let p = egui::pos2(page.min.x.max(0.0) + 100.0, page.min.y.max(0.0) + 100.0);
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, by),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    };
    window(app, ctx, 1400.0, vec![wheel]);
    for _ in 0..30 {
        window(app, ctx, 1400.0, vec![]);
    }
}

/// Where height `y` (points from the top) of the Letter page named `name` is on screen.
pub(super) fn screen_y(tree: &egui::accesskit::TreeUpdate, name: &str, y: f32) -> Option<f32> {
    let (page, _) = node(tree, name)?;
    Some(page.min.y + y * page.width() / 612.0)
}

/// Paste puts the copy on the page in view once the objects' own page is scrolled out of
/// sight, though they are still selected: copied on page 1, pasted with page 2 in view, it
/// goes on page 2 where it was, and pasted again there 10 points on from that copy, as on
/// their own page. Before, it went on page 1, out of sight, and the next on the first.
#[test]
fn a_paste_goes_on_the_page_in_view_and_on_from_the_copy_there() {
    let (ctx, mut app, shape, _) = box_tab();
    app.tabs[0].set_zoom(2.0);
    select(&mut app, &ctx, &[shape]);
    let picture = copy(&mut app, &ctx, egui::Event::Copy);
    app.tabs[0].go_to(1);
    settle(&mut app, &ctx);
    assert_eq!(held(&app), Some((0, vec![shape])), "the box let go of");
    paste_picture(&mut app, &ctx, &picture);
    assert_eq!(shapes(&app, 0).len(), 1, "pasted on page 1, out of sight");
    let on = shapes(&app, 1);
    assert!(on.len() == 1 && near(on[0], BOX), "{on:?}");
    paste_picture(&mut app, &ctx, &picture);
    let on = shapes(&app, 1);
    assert!(on.len() == 2 && near(on[1], shifted(BOX, 10.0)), "{on:?}");
}

/// Pasted on a page that shows only in part, out of sight there, the copy is brought into
/// view, the pages scrolled only as far as they must be.
#[test]
fn a_copy_pasted_out_of_sight_is_scrolled_into_view() {
    let (ctx, mut app, shape, _) = box_tab();
    app.tabs[0].set_zoom(2.0);
    select(&mut app, &ctx, &[shape]);
    let picture = copy(&mut app, &ctx, egui::Event::Copy);
    app.tabs[0].go_to(1);
    let tree = settle(&mut app, &ctx);
    let top = screen_y(&tree, "Page 2", 0.0).expect("page 2 not shown");
    // Page 1's foot shown above page 2, the box far above it, still selected.
    scroll_up(&mut app, &ctx, "Page 2", 300.0);
    let tree = settle(&mut app, &ctx);
    let y = screen_y(&tree, "Page 1", BOX[1] + 10.0).expect("page 1 not shown");
    assert!(y < 0.0, "already in sight, at {y}");
    paste_picture(&mut app, &ctx, &picture);
    let on = shapes(&app, 0);
    assert!(on.len() == 2 && near(on[1], shifted(BOX, 10.0)), "{on:?}");
    let tree = settle(&mut app, &ctx);
    let y0 = screen_y(&tree, "Page 1", BOX[1] + 10.0).expect("page 1 not shown");
    let y1 = screen_y(&tree, "Page 1", BOX[3] + 10.0).unwrap();
    let shown = y0 >= top && y1 <= TEST_HEIGHT;
    assert!(
        shown,
        "out of sight at {y0}..{y1}, the pages shown from {top}"
    );
}
