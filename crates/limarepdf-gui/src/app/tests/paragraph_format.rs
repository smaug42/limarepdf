//! A paragraph's indents and spacing (#241), as Word's Paragraph group and settings set
//! them: Increase and Decrease indent (Ctrl+M, Ctrl+Shift+M) and a hanging indent's keys
//! (Ctrl+T, Ctrl+Shift+T) move the paragraph being edited's indents half an inch at a time;
//! Line spacing ▾ spaces it by name, its Line spacing options… opening the inspector's
//! Indents and spacing, which sets them all; the top ruler's markers drag them. The paragraph
//! rewraps in its frame at once, its typing open; its own Undo takes each change back, and
//! it goes into the document with the typing as one step, read again with its indents and
//! spacing. With no paragraph being edited the commands are greyed, saying why.

use super::paragraphs::{
    click_band, click_band_at, content, double_click_word, new_app, open_prose_paragraph,
    paragraph_lines, paragraph_now, prose_tab, status_says,
};
use super::*;
use crate::actions::{self, LinePreset};
use crate::units::Unit;
use limarepdf_core::{LineSpacing, ParagraphFormat};

/// The indents and spacing of the paragraph being edited.
fn format(app: &App) -> ParagraphFormat {
    app.tabs[0].ed.para_format().expect("editing a paragraph")
}

/// Whether a paragraph is being edited.
fn open(app: &App) -> bool {
    app.tabs[0].ed.editing_paragraph()
}

/// `key` with `held` (Ctrl, or Ctrl and Shift), then the window settled.
fn keys(app: &mut App, ctx: &egui::Context, key: Key, held: egui::Modifiers) {
    window(app, ctx, 1400.0, vec![key_with(key, held)]);
    settled_at(app, ctx, 1400.0);
}

/// Esc, then the window settled: the paragraph kept.
fn esc(app: &mut App, ctx: &egui::Context) {
    keys(app, ctx, Key::Escape, egui::Modifiers::NONE);
}

/// The page's paragraph below its heading as the document reads it: its indents and
/// spacing, and its frame's edges.
fn read_back(pdf: &Pdf) -> (ParagraphFormat, (f32, f32)) {
    let blocks = pdf.page_blocks(0).unwrap();
    let block = (blocks.iter())
        .find(|b| b.lines.len() > 1)
        .expect("the paragraph");
    let para = pdf.paragraph(0, block, &pdf.document_words()).unwrap();
    let setting = pdf.paragraph_setting(&para).unwrap();
    (setting.format(), setting.edges())
}

/// The paragraph's lines' starts across the page and baselines, as written.
fn starts(pdf: &Pdf) -> Vec<(f32, f32)> {
    (paragraph_lines(pdf).iter())
        .map(|o| o.baseline.unwrap())
        .collect()
}

/// Ctrl+M moves the paragraph being edited's left indent in half an inch, again to an inch,
/// Ctrl+Shift+M back, as Word's keys do; the band's Increase and Decrease indent too, the
/// editing open and the keyboard in the text, the frame's edges where they were. Kept with
/// Esc: one step, every word as it was, each line starting at the indent inside the frame;
/// the document reads the indent again. One Undo puts the page back byte for byte.
#[test]
fn increase_and_decrease_indent_move_the_left_indent_half_an_inch_kept_as_one_step() {
    let (ctx, mut app) = new_app();
    prose_tab(&mut app, &ctx);
    let was = content(&app.tabs[0].pdf);
    let text = paragraph_now(&app.tabs[0].pdf);
    open_prose_paragraph(&mut app, &ctx);
    let typing = app.tabs[0].ed.typing_id().expect("typing");
    let frame = app.tabs[0].ed.para_edges().expect("editing a paragraph");
    let shift = egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT);
    let steps = [
        (Key::M, CTRL, 36.0),
        (Key::M, CTRL, 72.0),
        (Key::M, shift, 36.0),
    ];
    for (key, held, left) in steps {
        keys(&mut app, &ctx, key, held);
        assert!(open(&app), "{key:?} ended the editing");
        assert_eq!(format(&app).left, left, "{held:?}");
    }
    for (name, left) in [("Increase indent", 72.0), ("Decrease indent", 36.0)] {
        click_band_at(&mut app, &ctx, name, WIDE);
        assert!(open(&app), "{name} ended the editing");
        assert_eq!(format(&app).left, left, "{name}");
    }
    let focused = ctx.memory(|m| m.focused());
    assert_eq!(focused, Some(typing), "the keyboard left the text");
    assert_eq!(app.tabs[0].ed.para_edges(), Some(frame), "the frame moved");
    let steps = app.tabs[0].history().1;
    esc(&mut app, &ctx);
    assert!(!open(&app), "Esc keeps it");
    assert_eq!(app.tabs[0].history().1, steps + 1, "one step");
    assert_eq!(paragraph_now(&app.tabs[0].pdf), text, "the words changed");
    let starts = starts(&app.tabs[0].pdf);
    assert!(starts.len() > 3, "{starts:?}");
    for (x, _) in &starts {
        assert!((x - frame.0 - 36.0).abs() < 0.05, "{starts:?}");
    }
    for o in paragraph_lines(&app.tabs[0].pdf) {
        assert!(o.bbox[2] <= frame.1 + 0.6, "{o:?} past {frame:?}");
    }
    let (read, edges) = read_back(&app.tabs[0].pdf);
    assert!((read.left - 36.0).abs() < 0.01, "{read:?}");
    assert!((edges.0 - frame.0).abs() < 0.05 && (edges.1 - frame.1).abs() < 0.05);
    app.act(&ctx, Act::Undo);
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(content(&app.tabs[0].pdf), was, "one Undo, byte for byte");
}

/// Ctrl+T hangs the lines after the first half an inch in, the first staying at the frame's
/// edge, again an inch; Ctrl+Shift+T takes it back half an inch; Ctrl+Z in the paragraph
/// takes each back in turn. Kept, the first line starts at the edge and the others at the
/// hanging indent, which the document reads again.
#[test]
fn ctrl_t_hangs_the_lines_after_the_first_and_its_own_undo_takes_each_back() {
    let (ctx, mut app) = new_app();
    prose_tab(&mut app, &ctx);
    open_prose_paragraph(&mut app, &ctx);
    let frame = app.tabs[0].ed.para_edges().expect("editing a paragraph");
    let shift = egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT);
    let steps = [
        (Key::T, CTRL, -36.0),
        (Key::T, CTRL, -72.0),
        (Key::T, shift, -36.0),
    ];
    for (key, held, first) in steps {
        keys(&mut app, &ctx, key, held);
        assert!(open(&app), "{key:?} ended the editing");
        let f = format(&app);
        assert_eq!((f.left, f.first), (0.0, first), "{held:?}");
    }
    for first in [-72.0, -36.0] {
        keys(&mut app, &ctx, Key::Z, CTRL);
        assert_eq!(format(&app).first, first, "Ctrl+Z");
    }
    keys(&mut app, &ctx, Key::Y, CTRL);
    assert_eq!(format(&app).first, -72.0, "Ctrl+Y");
    keys(&mut app, &ctx, Key::Z, CTRL);
    esc(&mut app, &ctx);
    let starts = starts(&app.tabs[0].pdf);
    for (k, (x, _)) in starts.iter().enumerate() {
        let want = frame.0 + if k == 0 { 0.0 } else { 36.0 };
        assert!((x - want).abs() < 0.05, "line {k}: {starts:?}");
    }
    let (read, _) = read_back(&app.tabs[0].pdf);
    assert!((read.first + 36.0).abs() < 0.01, "{read:?}");
}

/// The band's Line spacing ▾ spaces the paragraph being edited by name, Double checked in it
/// then, the editing open; kept, its lines are twice its font's own line height apart
/// (Liberation Sans', Helvetica's look-alike, 2355/2048 of its size), and the document
/// reads Double again.
#[test]
fn line_spacing_spaces_the_paragraph_by_name() {
    let (ctx, mut app) = new_app();
    prose_tab(&mut app, &ctx);
    let text = paragraph_now(&app.tabs[0].pdf);
    open_prose_paragraph(&mut app, &ctx);
    click_band_at(&mut app, &ctx, "Line spacing", WIDE);
    click_band_at(&mut app, &ctx, "Double spacing", WIDE);
    assert!(open(&app), "the menu ended the editing");
    assert_eq!(format(&app).line, LinePreset::Double.spacing());
    let c = app.state(&ctx);
    let double = actions::get(Act::LineSpacing(LinePreset::Double));
    assert!(double.checked.is_some_and(|on| on(&c)), "not checked");
    let single = actions::get(Act::LineSpacing(LinePreset::Single));
    assert!(single.checked.is_some_and(|on| !on(&c)), "Single checked");
    esc(&mut app, &ctx);
    assert_eq!(paragraph_now(&app.tabs[0].pdf), text, "the words changed");
    let pitch = 2.0 * 12.0 * 2355.0 / 2048.0;
    for (k, (_, y)) in starts(&app.tabs[0].pdf).iter().enumerate() {
        let want = 100.0 + pitch * k as f32;
        assert!((y - want).abs() < 0.05, "line {k} at {y}, not {want}");
    }
    let (read, _) = read_back(&app.tabs[0].pdf);
    assert_eq!(read.line, LineSpacing::Multiple(2.0));
}

/// Line spacing options… opens the inspector's Indents and spacing with its line spacing
/// holding the keyboard, the paragraph waiting open; the space after typed there is taken,
/// the editing still open, and kept with the paragraph.
#[test]
fn line_spacing_options_open_the_inspectors_paragraph_section() {
    let (ctx, mut app) = new_app();
    prose_tab(&mut app, &ctx);
    open_prose_paragraph(&mut app, &ctx);
    app.act(&ctx, Act::ParagraphOptions);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(open(&app), "Line spacing options… ended the editing");
    assert_eq!(focused_name(&ctx, &tree).as_deref(), Some("Line spacing"));
    click_named(&mut app, &ctx, "Space after");
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::A, CTRL)]);
    window(&mut app, &ctx, 1400.0, vec![egui::Event::Text("12".into())]);
    let none = egui::Modifiers::NONE;
    window(&mut app, &ctx, 1400.0, vec![key_with(Key::Enter, none)]);
    settled_at(&mut app, &ctx, 1400.0);
    assert!(open(&app), "the inspector ended the editing");
    assert_eq!(format(&app).after, 12.0);
    esc(&mut app, &ctx);
    let (read, _) = read_back(&app.tabs[0].pdf);
    assert!((read.after - 12.0).abs() < 0.01, "{read:?}");
}

/// With no paragraph being edited, nothing selected or a line edited alone (paragraph
/// editing off), the indents and line spacing are greyed, saying what they wait for; with
/// one being edited, they aren't.
#[test]
fn indents_and_spacing_are_greyed_without_a_paragraph_saying_why() {
    let (ctx, mut app) = new_app();
    prose_tab(&mut app, &ctx);
    let acts = [
        Act::Indent(true),
        Act::Indent(false),
        Act::HangingIndent(true),
        Act::HangingIndent(false),
        Act::LineSpacing(LinePreset::OneHalf),
        Act::ParagraphOptions,
    ];
    let why = "Click in a paragraph's text, with Paragraph on, first.";
    let check = |app: &App, on: bool, case: &str| {
        let c = app.state(&ctx);
        for act in acts {
            let a = actions::get(act);
            assert_eq!((a.enabled)(&c), on, "{case}: {act:?}");
            if !on {
                assert_eq!(actions::why_not(&c, a), why, "{case}: {act:?}");
            }
        }
    };
    settled_at(&mut app, &ctx, 1400.0);
    check(&app, false, "nothing");
    double_click_word(&mut app, &ctx, "fishing");
    assert!(app.tabs[0].ed.editing_line(), "no line edited");
    check(&app, false, "a line");
    app.act(&ctx, Act::EditParagraph);
    settled_at(&mut app, &ctx, 1400.0);
    check(&app, true, "a paragraph");
}

/// Indents the paragraph's widest word can't fit between aren't taken: Increase indent
/// stops at the last that leaves it room, the status bar saying why.
#[test]
fn an_indent_that_leaves_the_widest_word_no_room_is_not_taken() {
    let (ctx, mut app) = new_app();
    prose_tab(&mut app, &ctx);
    open_prose_paragraph(&mut app, &ctx);
    let (left, right) = app.tabs[0].ed.para_edges().expect("editing a paragraph");
    for _ in 0..12 {
        keys(&mut app, &ctx, Key::M, CTRL);
    }
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(open(&app));
    let indent = format(&app).left;
    assert!(indent > 0.0 && indent < right - left, "{indent}");
    assert!(status_says(&tree, "No room for that indent"), "not said");
}

/// The top ruler's markers, as Word's: the first line's dragged moves its start alone, the
/// hanging one's the lines after it, live, to the units' steps; each drag one step of the
/// paragraph's own Undo, the editing open throughout. The ruler's own drag (a guide) doesn't
/// start from them.
#[test]
fn the_rulers_indent_markers_drag_the_indents() {
    let (ctx, mut app) = new_app();
    prose_tab(&mut app, &ctx);
    app.act(&ctx, Act::ToggleRulers);
    app.act(&ctx, Act::Units(Unit::Pt));
    let tree = open_prose_paragraph(&mut app, &ctx);
    let (page, _) = node(&tree, "Page 1").expect("the page");
    let k = page.width() / 612.0;
    let drag = |app: &mut App, name: &str, by: f32| {
        let tree = settled_at(app, &ctx, 1400.0);
        let (at, _) = node(&tree, name).unwrap_or_else(|| panic!("no {name}"));
        let from = at.center();
        let to = from + egui::vec2(by * k, 0.0);
        window(app, &ctx, 1400.0, vec![egui::Event::PointerMoved(from)]);
        window(app, &ctx, 1400.0, vec![press(from, true)]);
        for i in 1..=5 {
            let p = from.lerp(to, i as f32 / 5.0);
            window(app, &ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
        }
        window(app, &ctx, 1400.0, vec![press(to, false)]);
        settled_at(app, &ctx, 1400.0);
        assert!(open(app), "dragging {name} ended the editing");
    };
    drag(&mut app, "First line indent", 18.0);
    let f = format(&app);
    assert_eq!((f.left, f.first), (0.0, 18.0), "{f:?}");
    drag(&mut app, "Hanging indent", 36.0);
    let f = format(&app);
    assert_eq!((f.left, f.first), (18.0, -18.0), "{f:?}");
    assert!(app.tabs[0].guides(0).is_empty(), "a guide was dragged");
    keys(&mut app, &ctx, Key::Z, CTRL);
    assert_eq!(format(&app).first, 18.0, "one Ctrl+Z, the whole drag");
    keys(&mut app, &ctx, Key::Z, CTRL);
    assert_eq!(format(&app).first, 0.0, "the first drag");
}

/// An alignment or indent by its keys leaves the keyboard in the paragraph, so nothing is
/// left waiting to take it back: Search results' field clicked then has it, the paragraph
/// kept as a click anywhere else keeps it, and a search typed there and run leaves the
/// keyboard in the field; as with no keys pressed.
#[test]
fn the_search_box_takes_the_keyboard_after_a_paragraphs_keys() {
    for key in [None, Some(Key::L), Some(Key::M)] {
        let (ctx, mut app) = new_app();
        prose_tab(&mut app, &ctx);
        // Half a second after, so that the double-click isn't taken with it as a triple.
        click_band(&mut app, &ctx, "Find");
        open_prose_paragraph(&mut app, &ctx);
        let typing = app.tabs[0].ed.typing_id().expect("typing");
        if let Some(key) = key {
            keys(&mut app, &ctx, key, CTRL);
        }
        assert_eq!(ctx.memory(|m| m.focused()), Some(typing), "{key:?}");
        click_named(&mut app, &ctx, "Search for");
        let tree = settled_at(&mut app, &ctx, 1400.0);
        let focused = focused_name(&ctx, &tree);
        assert_eq!(focused.as_deref(), Some("Search for"), "{key:?}");
        assert!(!open(&app), "{key:?}: the paragraph still open");
        let gulls = egui::Event::Text("gulls".into());
        window(&mut app, &ctx, 1400.0, vec![gulls]);
        let none = egui::Modifiers::NONE;
        window(&mut app, &ctx, 1400.0, vec![key_with(Key::Enter, none)]);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        let focused = focused_name(&ctx, &tree);
        assert_eq!(focused.as_deref(), Some("Search for"), "{key:?}: searched");
        assert!(!open(&app), "{key:?}: the paragraph opened again");
    }
}

/// Opening a paragraph keeps the inspector's width, with every row its Indents and spacing
/// can show (By for a hanging indent, At for a multiple or a spacing in points): no row is
/// wider than the panel, which would widen it and zoom the page under the pointer, the page
/// drawn without the paragraph's old lines then drawn again at the new scale (the
/// `backdrop` test caught it on Windows ARM, where that drawing came in time).
#[test]
fn opening_a_paragraph_keeps_the_inspectors_width() {
    let (ctx, mut app) = new_app();
    prose_tab(&mut app, &ctx);
    let edge = |app: &mut App| {
        let tree = window(app, &ctx, 1400.0, vec![]);
        let (at, _) = node(&tree, "Inspector width").expect("the inspector's edge");
        at.center().x
    };
    let start = edge(&mut app);
    open_prose_paragraph(&mut app, &ctx);
    let hanging = ParagraphFormat {
        left: 0.0,
        first: -36.0,
        line: LineSpacing::Multiple(1.15),
        before: 12.0,
        after: 12.0,
        ..format(&app)
    };
    let exactly = ParagraphFormat {
        line: LineSpacing::Exactly(20.0),
        ..hanging
    };
    for f in [None, Some(hanging), Some(exactly)] {
        if let Some(f) = f {
            assert_eq!(app.tabs[0].ed.format_paragraph(f), None, "{f:?} refused");
        }
        for _ in 0..3 {
            let wider = start - edge(&mut app);
            assert!(wider.abs() < 1.0, "{f:?}: widened by {wider}");
        }
    }
    assert!(open(&app), "the paragraph's editing ended");
    // At that width the Editing row's Paragraph, pressed, is clear of the row's name: its
    // fill had hidden the name's last letter.
    let tree = window(&mut app, &ctx, 1400.0, vec![]);
    let bounds = |said: &str| {
        let nodes = tree.nodes.iter().map(|(_, n)| n);
        let nodes = nodes.filter(|n| n.label() == Some(said) || n.value() == Some(said));
        nodes.filter_map(|n| n.bounds()).collect::<Vec<_>>()
    };
    let name = *bounds("Editing").first().expect("the Editing row");
    let on_row = |b: &&egui::accesskit::Rect| b.y0 < name.y1 && b.y1 > name.y0;
    let buttons = bounds("Paragraph");
    let pressed = *buttons.iter().find(on_row).expect("the row's Paragraph");
    assert!(pressed.x0 >= name.x1, "{pressed:?} over {name:?}");
}
