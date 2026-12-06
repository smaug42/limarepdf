//! #353: the recognised words OCR was unsure of, shown in orange with a wavy line under
//! them, checked one after another (Check uncertain words: Enter takes each as it is then,
//! Esc stops), or accepted with a right-click; each an undo step. With app.rs's helpers.

use super::ocr_correct::{drawn, editing, flat, line, on_screen, opened, steps};
use super::spelling::{item, menu_items, right_click, shows};
use super::*;
use lopdf::{dictionary, Dictionary, Object, Stream};

/// Two 612 x 792 pages of recognised (invisible) Helvetica lines, 14 points, from x 72,
/// the words OCR was unsure of each in its tag, as it writes them. Page 1: "The qnick brown
/// f0x" on baseline 92, qnick and f0x marked; "It weighs l2 kilograms." on 122, l2 marked;
/// "on Friday." on 152, none. Page 2: "Seen on Mnnday." on 92, Mnnday. marked.
fn marked() -> Pdf {
    marked_written(false)
}

/// [`marked`], page 1's lines written in that order, or from the bottom up
/// (`bottom_first`).
fn marked_written(bottom_first: bool) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    p.insert_blank(1, 612.0, 792.0).unwrap();
    let font = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let tag = |s: &str| format!("/LimareUncertain BMC ({s}) Tj EMC");
    let mut first = [
        format!(
            "BT 3 Tr /F1 14 Tf 72 700 Td (The ) Tj {} (brown ) Tj {} ET\n",
            tag("qnick "),
            tag("f0x")
        ),
        format!(
            "BT 3 Tr /F1 14 Tf 72 670 Td (It weighs ) Tj {} (kilograms.) Tj ET\n",
            tag("l2 ")
        ),
        "BT 3 Tr /F1 14 Tf 72 640 Td (on Friday.) Tj ET\n".to_string(),
    ];
    if bottom_first {
        first.reverse();
    }
    let pages = [
        first.concat(),
        format!(
            "BT 3 Tr /F1 14 Tf 72 700 Td (Seen on ) Tj {} ET\n",
            tag("Mnnday.")
        ),
    ];
    for (i, content) in pages.iter().enumerate() {
        let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let page = p.page_ids()[i];
        let d = p.doc.get_dictionary_mut(page).unwrap();
        d.set("Contents", Object::Reference(s));
        d.set(
            "Resources",
            dictionary! { "Font" => dictionary! { "F1" => font } },
        );
    }
    p
}

/// The words marked in the line reading `text` on page `page` (0 the first).
fn marks(app: &App, page: usize, text: &str) -> Vec<(usize, usize)> {
    let objs = app.tabs[0].pdf.page_objects(page).unwrap();
    let o = objs.into_iter().find(|o| o.text.as_deref() == Some(text));
    o.unwrap_or_else(|| panic!("no line {text:?} on page {}", page + 1))
        .uncertain
}

/// Whether `c` is the orange uncertain words are shown in, in the paper's colours.
fn is_orange(c: egui::Color32) -> bool {
    c.r() > 150 && c.g() < 120 && c.b() < 60
}

/// The parts of the text drawn reading `text` that are orange, and how many orange wavy
/// lines are drawn under the line `o` on page 1 (the page's top left at `min`, `k` pixels a
/// point).
fn orange_in(
    shapes: &[egui::epaint::ClippedShape],
    text: &str,
    o: &limarepdf_core::PageObject,
    (min, k): (egui::Pos2, f32),
) -> (Vec<String>, usize) {
    let mut parts = Vec::new();
    let mut waves = 0;
    let near = on_screen(o, min, k).expand(6.0);
    for s in flat(shapes) {
        match s {
            egui::Shape::Text(t) if t.galley.text() == text => {
                let job = &t.galley.job;
                for sec in &job.sections {
                    if is_orange(sec.format.color) {
                        let (a, b) = (sec.byte_range.start.0, sec.byte_range.end.0);
                        parts.push(job.text[a..b].trim().to_string());
                    }
                }
            }
            egui::Shape::Path(p) if matches!(p.stroke.color, egui::epaint::ColorMode::Solid(c) if is_orange(c)) =>
            {
                let under = p.points.iter().all(|q| near.contains(*q));
                waves += usize::from(under && p.points.len() > 3);
            }
            _ => {}
        }
    }
    (parts, waves)
}

/// Shown, the words OCR was unsure of are drawn in orange in their lines, a wavy line under
/// each, the others in blue; unshown, nothing is drawn of them.
#[test]
fn uncertain_words_are_drawn_in_orange_with_a_wave_under_them() {
    let ctx = egui::Context::default();
    let mut app = opened(&ctx, marked(), false);
    let ty = Typist::new(&ctx);
    let first = "The qnick brown f0x";
    assert_eq!(marks(&app, 0, first), [(4, 9), (16, 19)]);
    let o = line(&app, first);
    let at = ty.page(&mut app);
    let shapes = drawn(&mut app, &ty);
    assert_eq!(
        orange_in(&shapes, first, &o, at),
        (Vec::new(), 0),
        "drawn unshown"
    );

    app.act(&ctx, Act::ToggleHidden);
    let at = ty.page(&mut app);
    let shapes = drawn(&mut app, &ty);
    let (parts, waves) = orange_in(&shapes, first, &o, at);
    assert_eq!(parts, ["qnick", "f0x"]);
    assert_eq!(waves, 2, "a wave under each");
    let friday = line(&app, "on Friday.");
    let (parts, waves) = orange_in(&shapes, "on Friday.", &friday, at);
    assert_eq!((parts.len(), waves), (0, 0), "a line with none");
}

/// Check uncertain words shows the recognised text and opens each marked word's line in
/// turn with the word selected, from the page in front on: typed over, Enter keeps the
/// correction and takes the word as checked, one undo step; Enter alone takes it as read,
/// its text as it was; the walk goes on to the next line and the next page. Esc stops, the
/// word keeping its mark. Again from that page, the last word checked, none are left.
#[test]
fn check_uncertain_words_goes_through_them_in_turn() {
    let ctx = egui::Context::default();
    let mut app = opened(&ctx, marked(), false);
    let ty = Typist::new(&ctx);
    let before = steps(&app);
    app.act(&ctx, Act::CheckUncertain);
    let tree = ty.pause(&mut app);
    assert!(app.tabs[0].ed.show_hidden, "recognised text not shown");
    assert_eq!(editing(&tree).as_deref(), Some("The qnick brown f0x"));

    ty.text(&mut app, "quick");
    ty.key(&mut app, Key::Enter, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert_eq!(marks(&app, 0, "The quick brown f0x"), [(16, 19)]);
    assert_eq!(steps(&app), before + 1, "not one step");
    // f0x next, in the same line: Enter alone takes it as read.
    assert_eq!(editing(&tree).as_deref(), Some("The quick brown f0x"));
    ty.key(&mut app, Key::Enter, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert!(marks(&app, 0, "The quick brown f0x").is_empty());
    assert_eq!(steps(&app), before + 2);
    // Then l2, on the next line.
    assert_eq!(editing(&tree).as_deref(), Some("It weighs l2 kilograms."));
    ty.text(&mut app, "12");
    ty.key(&mut app, Key::Enter, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert!(marks(&app, 0, "It weighs 12 kilograms.").is_empty());
    assert_eq!(steps(&app), before + 3);
    // Then Mnnday., on page 2; Esc stops, and it keeps its mark.
    assert_eq!(editing(&tree).as_deref(), Some("Seen on Mnnday."));
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert_eq!(editing(&tree), None, "still open");
    assert_eq!(marks(&app, 1, "Seen on Mnnday."), [(8, 15)]);
    assert_eq!(steps(&app), before + 3);

    // Undone, the word is as read and marked again; redone, checked.
    app.act(&ctx, Act::Undo);
    assert_eq!(marks(&app, 0, "It weighs l2 kilograms."), [(10, 12)]);
    app.act(&ctx, Act::Redo);
    assert!(marks(&app, 0, "It weighs 12 kilograms.").is_empty());
    assert_eq!(
        saved_pdf(&app.tabs[0]).uncertain_count(),
        1,
        "saved otherwise"
    );

    // Again, from page 2 in front: Mnnday., corrected; then none are left.
    app.act(&ctx, Act::CheckUncertain);
    let tree = ty.pause(&mut app);
    assert_eq!(editing(&tree).as_deref(), Some("Seen on Mnnday."));
    ty.text(&mut app, "Monday.");
    ty.key(&mut app, Key::Enter, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert_eq!(editing(&tree), None, "opened another");
    assert!(marks(&app, 1, "Seen on Monday.").is_empty());
    assert_eq!(
        toast(&app).as_deref(),
        Some("Every uncertain word is checked.")
    );
    app.toasts.clear();
    app.act(&ctx, Act::CheckUncertain);
    ty.pause(&mut app);
    assert_eq!(
        toast(&app).as_deref(),
        Some("No recognised word is marked uncertain.")
    );
    // The OCR form has none to count.
    app.act(&ctx, Act::Ocr);
    let tree = ty.pause(&mut app);
    let named = |n: &str| (tree.nodes.iter()).any(|(_, x)| x.label() == Some(n));
    assert!(!named("Check uncertain words"), "offered with none left");
}

/// Check uncertain words goes down the page as it reads, though its lines are written from
/// the bottom up (#389): the top line's words first, then the line under it.
#[test]
fn check_uncertain_words_goes_down_the_page_as_it_reads() {
    let ctx = egui::Context::default();
    let mut app = opened(&ctx, marked_written(true), false);
    let ty = Typist::new(&ctx);
    app.act(&ctx, Act::CheckUncertain);
    let tree = ty.pause(&mut app);
    assert_eq!(editing(&tree).as_deref(), Some("The qnick brown f0x"));
    ty.key(&mut app, Key::Enter, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert_eq!(editing(&tree).as_deref(), Some("The qnick brown f0x"));
    assert_eq!(marks(&app, 0, "The qnick brown f0x"), [(16, 19)]);
    ty.key(&mut app, Key::Enter, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert_eq!(editing(&tree).as_deref(), Some("It weighs l2 kilograms."));
}

/// A word corrected while it is checked and left with Esc loses its mark, the change kept;
/// the walk stops.
#[test]
fn a_word_corrected_and_left_with_esc_loses_its_mark() {
    let ctx = egui::Context::default();
    let mut app = opened(&ctx, marked(), false);
    let ty = Typist::new(&ctx);
    app.act(&ctx, Act::CheckUncertain);
    ty.pause(&mut app);
    ty.text(&mut app, "quick");
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert_eq!(editing(&tree), None, "went on");
    assert_eq!(marks(&app, 0, "The quick brown f0x"), [(16, 19)]);
}

/// A right-click on a word marked uncertain offers Accept word as read, first: its mark
/// goes, its text stays, one undo step, which Undo takes back. A word not marked has no
/// such item.
#[test]
fn a_right_click_accepts_an_uncertain_word() {
    let ctx = egui::Context::default();
    let mut app = opened(&ctx, marked(), true);
    let ty = Typist::new(&ctx);
    let (min, k) = ty.page(&mut app);
    let words = app.tabs[0].pdf.page_words(0).unwrap();
    let at = |text: &str| {
        let w = words.iter().find(|w| w.text == text).expect("the word");
        let b = w.bbox;
        min + egui::vec2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0) * k
    };
    let accept = "Accept word as read";
    let tree = right_click(&mut app, &ty, at("brown"));
    let items = menu_items(&tree);
    assert!(!items.is_empty(), "no menu");
    assert!(
        !items.iter().any(|(n, _)| n.trim_end() == accept),
        "{items:?}"
    );
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    ty.pause(&mut app);

    let before = steps(&app);
    let tree = right_click(&mut app, &ty, at("f0x"));
    // Each item's name is followed by its shortcut, none here.
    let items: Vec<_> = (menu_items(&tree).into_iter())
        .map(|(n, p)| (n.trim_end().to_string(), p))
        .collect();
    assert_eq!(
        items.first().map(|i| i.0.as_str()),
        Some(accept),
        "{items:?}"
    );
    let p = item(&items, accept);
    ty.frame(&mut app, vec![egui::Event::PointerMoved(p)]);
    ty.frame(&mut app, vec![press(p, true)]);
    ty.frame(&mut app, vec![press(p, false)]);
    ty.pause(&mut app);
    assert_eq!(marks(&app, 0, "The qnick brown f0x"), [(4, 9)]);
    assert_eq!(steps(&app), before + 1);
    app.act(&ctx, Act::Undo);
    assert_eq!(marks(&app, 0, "The qnick brown f0x"), [(4, 9), (16, 19)]);
}

/// The OCR form counts the words left to check, with a button that starts checking them
/// (with none left, neither shows: [`check_uncertain_words_goes_through_them_in_turn`]).
#[test]
fn the_ocr_form_counts_the_words_left_to_check() {
    let ctx = egui::Context::default();
    let mut app = opened(&ctx, marked(), false);
    let ty = Typist::new(&ctx);
    app.act(&ctx, Act::Ocr);
    let tree = ty.pause(&mut app);
    assert!(shows(&tree, "4 recognised words are marked uncertain."));
    let button = middle(&tree, "Check uncertain words");
    ty.frame(&mut app, vec![egui::Event::PointerMoved(button)]);
    ty.frame(&mut app, vec![press(button, true)]);
    ty.frame(&mut app, vec![press(button, false)]);
    let tree = ty.pause(&mut app);
    assert_eq!(editing(&tree).as_deref(), Some("The qnick brown f0x"));
}
