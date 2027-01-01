use super::*;
use limarepdf_core::Family;

/// #457: a picture's box, fitted inside the box dragged in any direction, from the
/// drag's start: as high as a wide box, as wide as a tall one.
#[test]
fn a_dragged_pictures_box_fits_inside_the_drag() {
    let at = |x, y| Pos2::new(x, y);
    let fits = [
        ((at(0.0, 0.0), at(300.0, 100.0)), at(200.0, 100.0)),
        ((at(300.0, 300.0), at(0.0, 200.0)), at(100.0, 200.0)),
        ((at(0.0, 0.0), at(100.0, 300.0)), at(100.0, 50.0)),
        ((at(50.0, 50.0), at(-50.0, 350.0)), at(-50.0, 100.0)),
    ];
    for ((a, b), want) in fits {
        let got = fit_aspect(a, b, 2.0);
        assert!((got - want).length() < 0.01, "{a:?} to {b:?}: {got:?}");
    }
}

/// BUG-38: egui's pickers show a PDF colour as the page does, and give back the
/// value they show.
#[test]
fn pickers_show_pdf_colours_as_the_page_does() {
    let colours = [
        [0.5, 0.5, 0.5],
        [0.2, 0.6, 0.9],
        [0.0; 3],
        [1.0; 3],
        [1.0, 0.0, 0.0],
    ];
    for c in colours {
        let [r, g, b] = to_linear(c);
        let shown = Color32::from(egui::Rgba::from_rgb(r, g, b));
        let page = rgb32(c);
        let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
        let same =
            near(shown.r(), page.r()) && near(shown.g(), page.g()) && near(shown.b(), page.b());
        assert!(same, "{c:?}: {shown:?}, {page:?}");
        assert!(same_color(from_linear(to_linear(c)), c), "{c:?}");
    }
}

/// BUG-38: a colour button opened and closed leaves its colour exactly as it was.
#[test]
fn a_colour_only_looked_at_stays_as_it_was() {
    let ctx = egui::Context::default();
    let was = [0.3, 0.6, 0.9];
    let mut c = was;
    // Draws the button with `events`; returns where it is.
    let frame = |events: Vec<egui::Event>, c: &mut [f32; 3]| {
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut at = Pos2::ZERO;
        let mut out = ctx.run_ui(raw, |ui| {
            at = color_button(ui, c, "Colour").rect.center();
        });
        // Nothing draws the frame.
        out.textures_delta.clear();
        at
    };
    let at = frame(vec![], &mut c);
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(vec![egui::Event::PointerMoved(at)], &mut c);
    frame(vec![press(true)], &mut c);
    frame(vec![press(false)], &mut c);
    for _ in 0..3 {
        frame(vec![], &mut c);
    }
    assert!(egui::Popup::is_any_open(&ctx), "the picker didn't open");
    assert_eq!(c, was);
}

/// A picture never cropped, at places that aren't round (any a click puts one at), dragged
/// by its body while it is cropped: its part is its whole, which can't move under itself,
/// so nothing changes, upright or turned. In f32 the part rebuilt about its middle can
/// stand a hair outside the whole, which crossed the drag's bounds (and `clamp` panicked
/// on them, the tab marked broken) or let it move a hair: an undo step for nothing.
#[test]
fn a_picture_never_cropped_dragged_by_its_body_stays() {
    let drags = [(0.0, 0.0), (5.0, -3.0), (-40.0, 40.0), (-400.0, 400.0)];
    for turn in [0.0, 30.0, 90.0] {
        for i in 0..200 {
            let (x, y) = (50.0 + i as f32 * 0.37, 300.0 + i as f32 * 0.13);
            let b = [x, y, x + 191.77, y + 100.29];
            for d in drags {
                let got = crop_dragged((b, b), turn, None, d);
                assert_eq!(got, (b, b), "{b:?} turned {turn} dragged {d:?}");
            }
        }
    }
}

/// A crop's handle pressed and let go where it was changes nothing, and a cropped
/// picture's body dragged still moves it under its crop.
#[test]
fn a_crop_dragged_nowhere_changes_nothing() {
    let (whole, part) = ([50.13, 300.0, 241.77, 400.0], [50.13, 300.0, 140.0, 400.0]);
    for h in [None, Some(0), Some(3), Some(5)] {
        let got = crop_dragged((whole, part), 30.0, h, (0.0, 0.0));
        assert_eq!(got, (whole, part), "{h:?}");
    }
    let (moved, kept) = crop_dragged((whole, part), 0.0, None, (-20.0, 0.0));
    assert!((moved[0] - 30.13).abs() < 1e-3 && (moved[2] - 221.77).abs() < 1e-3);
    let near = |a: &f32, b: &f32| (a - b).abs() < 1e-3;
    assert!(kept.iter().zip(&part).all(|(a, b)| near(a, b)), "{kept:?}");
}

/// ↓ or ↑ onto a line under a point long, near the page's edge, puts the caret on it: in
/// f32 its two limits half a point in can be an ulp the wrong way round, which `clamp`
/// panics on.
#[test]
fn the_caret_goes_onto_a_line_under_a_point_long() {
    let lines = [
        (0.021_777_77_f32, 0.925_414_f32),
        (-0.340_536_56, 0.605_577_8),
        (0.307_732_02, 0.825_204_13),
    ];
    for (b0, b1) in lines {
        for caret in [None, Some(-5.0), Some(0.5), Some(10.0)] {
            let t = caret_onto(caret, b0, b1);
            assert!((b0..=b1).contains(&t), "{caret:?} on {b0}..{b1}: {t}");
        }
    }
    assert_eq!(caret_onto(Some(3.0), 0.0, 10.0), 3.0);
    assert_eq!(caret_onto(Some(0.1), 0.0, 10.0), 0.5);
    assert_eq!(caret_onto(None, 2.0, 10.0), 2.0);
}

/// Queue the changes that keep what [`Editor::pending`] finds, as the tab does before a
/// command, and stop typing them.
fn keep_all(ed: &mut Editor) {
    for piece in Typed::ALL {
        if let Some(held) = ed.keep(piece) {
            ed.done(held);
        }
    }
}

/// BUG-41: new text, and a note or text box, whose change failed come back to go on
/// typing; ended again unchanged, they are left out, and changed, tried again. Put back
/// only while nothing changed the document since.
#[test]
fn typing_whose_change_failed_comes_back() {
    let look = page_text::Look {
        font: FontChoice::default(),
        size: 12.0,
        color: [0.0; 3],
        underline: false,
        strike: false,
    };
    for piece in [Typed::Text, Typed::Writing] {
        let mut ed = Editor::default();
        let typed = |ed: &mut Editor, text: &str| match piece {
            Typed::Text => {
                let a = ed.adding.get_or_insert_with(|| {
                    PageText::new(egui::Id::NULL, 0, (100.0, 100.0), look, TextAlign::Left)
                });
                a.text.sync(text, None);
            }
            _ => {
                let w = ed.writing.get_or_insert_with(|| {
                    Writing::new(0, true, [100.0, 100.0, 120.0, 120.0], 12.0)
                });
                w.text = text.into();
            }
        };
        let end = |ed: &mut Editor| match piece {
            Typed::Text => ed.finish_adding(),
            _ => ed.finish_writing(),
        };
        // Its change failed: back to go on with.
        typed(&mut ed, "Seal");
        end(&mut ed);
        assert_eq!(ed.actions.len(), 1, "{piece:?}");
        assert!(!ed.pending(), "{piece:?}: still open");
        ed.actions.clear();
        ed.settle_kept(&[(0, false)]);
        assert!(ed.pending() && !ed.left_out, "{piece:?}: not back");
        // Ended again as it is: left out, and said, not tried again.
        end(&mut ed);
        assert!(
            ed.actions.is_empty() && !ed.pending(),
            "{piece:?}: tried again"
        );
        assert!(std::mem::take(&mut ed.left_out), "{piece:?}: not said");
        // Changed after coming back: tried again.
        typed(&mut ed, "Seal");
        end(&mut ed);
        ed.actions.clear();
        ed.settle_kept(&[(0, false)]);
        typed(&mut ed, "Seals");
        end(&mut ed);
        assert_eq!(ed.actions.len(), 1, "{piece:?}: changed, not tried");
        assert!(!ed.left_out, "{piece:?}");
        // A change after it made meanwhile: its place may be another's, so it is left
        // out, not put back.
        ed.actions.clear();
        ed.settle_kept(&[(0, true)]);
        assert!(!ed.pending() && ed.left_out, "{piece:?}: put back");
        // Made: done with.
        ed.left_out = false;
        typed(&mut ed, "Walrus");
        end(&mut ed);
        ed.actions.clear();
        ed.settle_kept(&[]);
        assert!(!ed.pending() && !ed.left_out, "{piece:?}");
    }
}

/// PB-132: a paragraph whose change failed comes back as new text does (BUG-41): aligned
/// anew, it is tried again as aligned; ended again as it was, or aligned away and back,
/// it is left out.
#[test]
fn a_paragraph_whose_change_failed_is_tried_again_aligned_anew() {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let prose = "The harbour was quiet that morning, and the fishing boats sat low in the \
            water while gulls argued over the nets drying along the wall. Nobody on the quay \
            was in a hurry; the tide would turn when it turned.";
    // 12-point Helvetica lines about 330 points wide, 15 points apart.
    let mut lines: Vec<String> = Vec::new();
    for word in prose.split(' ') {
        match lines.last_mut() {
            Some(l) if limarepdf_core::text_width(&format!("{l} {word}"), 12.0) <= 330.0 => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    let font = FontChoice::default();
    for (i, l) in lines.iter().enumerate() {
        let at = (72.0, 100.0 + 15.0 * i as f32);
        pdf.add_text(0, at, l, font, 12.0, [0.0; 3]).unwrap();
    }
    use TextAlign::{Centre, Left};
    // What is done to it once it is back, and whether it is then tried again.
    let cases: [(&str, &[TextAlign], bool); 3] = [
        ("as it was", &[], false),
        ("centred", &[Centre], true),
        ("centred and back", &[Centre, Left], false),
    ];
    for (case, aligns, tried) in cases {
        let mut ed = Editor::default();
        ed.objects(&pdf, 0);
        assert!(ed.start_paragraph(&pdf, 0, 0, Pick::Chars(0, 0)), "{case}");
        let pe = ed.para.as_mut().unwrap();
        assert_eq!(pe.align, Left, "{case}");
        let typed = format!("{} Seals.", pe.text.text());
        pe.text.sync(&typed, None);
        // Its change failed: back to go on with.
        ed.end_paragraph(true);
        assert_eq!(ed.actions.len(), 1, "{case}");
        ed.actions.clear();
        ed.settle_kept(&[(0, false)]);
        assert!(ed.editing_paragraph() && !ed.left_out, "{case}: not back");
        for &a in aligns {
            ed.align_text(&pdf, a);
        }
        ed.end_paragraph(true);
        let again = match ed.actions.as_slice() {
            [] => None,
            [Action::EditParagraph(.., (_, align, _))] => Some(*align),
            a => panic!("{case}: {} changes", a.len()),
        };
        assert_eq!(again, tried.then_some(Centre), "{case}");
        assert_eq!(ed.left_out, !tried, "{case}");
    }
}

/// S1-30, PB-132's sibling: new text whose change failed and came back is tried again
/// once moved by its outline or aligned anew, added where it now is and as aligned;
/// aligned away and back, it is left out.
#[test]
fn new_text_whose_change_failed_is_tried_again_moved_or_aligned() {
    let look = page_text::Look {
        font: FontChoice::default(),
        size: 12.0,
        color: [0.0; 3],
        underline: false,
        strike: false,
    };
    let pdf = limarepdf_core::Pdf::new();
    use TextAlign::{Centre, Left};
    type Case<'a> = (&'a str, Option<(f32, f32)>, &'a [TextAlign]);
    type Added = Option<((f32, f32), TextAlign)>;
    // What is done to it once it is back, and where and how it is then added, if it is.
    let cases: [(Case, Added); 4] = [
        (("as it was", None, &[]), None),
        (
            ("moved", Some((150.0, 200.0)), &[]),
            Some(((150.0, 200.0), Left)),
        ),
        (("centred", None, &[Centre]), Some(((100.0, 100.0), Centre))),
        (("centred and back", None, &[Centre, Left]), None),
    ];
    for ((case, to, aligns), want) in cases {
        let mut ed = Editor::default();
        let mut a = PageText::new(egui::Id::NULL, 0, (100.0, 100.0), look, Left);
        a.text.sync("Seal", None);
        ed.adding = Some(a);
        // Its change failed: back to go on with.
        ed.finish_adding();
        assert_eq!(ed.actions.len(), 1, "{case}");
        ed.actions.clear();
        ed.settle_kept(&[(0, false)]);
        assert!(ed.pending() && !ed.left_out, "{case}: not back");
        if let (Some(to), Some(a)) = (to, ed.adding.as_mut()) {
            a.at = to;
        }
        for &al in aligns {
            ed.align_text(&pdf, al);
        }
        ed.finish_adding();
        let again = match ed.actions.as_slice() {
            [] => None,
            [Action::AddText(0, at, _, align)] => Some((*at, *align)),
            a => panic!("{case}: {} changes", a.len()),
        };
        assert_eq!(again, want, "{case}");
        assert_eq!(ed.left_out, want.is_none(), "{case}");
    }
}

/// S1-30, checked with PB-132: a new text box whose change failed and came back is
/// tried again once the Text box tool's style it is added with changes (aligned, or
/// sized); aligned away and back, it is left out.
#[test]
fn a_new_text_box_whose_change_failed_is_tried_again_restyled() {
    let pdf = limarepdf_core::Pdf::new();
    use TextAlign::{Centre, Left};
    // What is done to it once it is back, and whether it is then tried again.
    let cases: [(&str, &[TextAlign], Option<f32>, bool); 4] = [
        ("as it was", &[], None, false),
        ("centred", &[Centre], None, true),
        ("sized", &[], Some(20.0), true),
        ("centred and back", &[Centre, Left], None, false),
    ];
    for (case, aligns, size, tried) in cases {
        let mut ed = Editor::default();
        let mut w = Writing::new(0, false, [100.0, 100.0, 300.0, 140.0], 12.0);
        w.text = "Seal".into();
        ed.writing = Some(w);
        // Its change failed: back to go on with.
        ed.finish_writing();
        assert_eq!(ed.actions.len(), 1, "{case}");
        ed.actions.clear();
        ed.settle_kept(&[(0, false)]);
        assert!(ed.pending() && !ed.left_out, "{case}: not back");
        for &al in aligns {
            ed.align_text(&pdf, al);
        }
        if let Some(s) = size {
            ed.box_style.size = s;
        }
        ed.finish_writing();
        let again = match ed.actions.as_slice() {
            [] => false,
            [Action::AddTextBox(0, ..)] => true,
            a => panic!("{case}: {} changes", a.len()),
        };
        assert_eq!(again, tried, "{case}");
        assert_eq!(ed.left_out, !tried, "{case}");
    }
}

#[test]
fn comment_changes_and_replies_not_yet_kept_are_pending() {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let id = pdf
        .add_note(0, (100.0, 100.0), [1.0, 1.0, 0.0], "Old text", "Tester")
        .unwrap();
    let mut ed = Editor::default();
    let a = ed.annots(&pdf, 0)[0].clone();
    ed.selection = Selection::Annot { page: 0, id };
    // Selected and shown in the inspector, unchanged: nothing to keep, even with its
    // colour stored back a hair off by the colour button.
    ed.annot_insp = Some((id, AnnotEdit::of(&a)));
    assert!(!ed.pending());
    if let Some((_, e)) = ed.annot_insp.as_mut() {
        e.color = e.color.map(|c| c.map(|v| v - 1e-6));
    }
    assert!(!ed.pending());
    // A changed comment, and a reply typed.
    if let Some((_, e)) = ed.annot_insp.as_mut() {
        e.contents = "Walrus comment".into();
    }
    assert!(ed.pending());
    ed.annot_insp = Some((id, AnnotEdit::of(&a)));
    let draft = |text: &str| Draft {
        page: Some(0),
        text: text.into(),
    };
    ed.drafts.insert(id, draft("Walrus reply"));
    assert!(ed.pending());
    if let Some((_, e)) = ed.annot_insp.as_mut() {
        e.contents = "Walrus comment".into();
    }
    keep_all(&mut ed);
    assert!(matches!(
        ed.actions.as_slice(),
        [Action::SetAnnot(0, i, e), Action::Reply(0, j, r)]
            if *i == id && e.contents == "Walrus comment" && *j == id && r == "Walrus reply"
    ));
    assert!(ed.draft(id).is_none());
    // A draft is its comment's, selected or not; one whose comment is gone (Undo took
    // it away) can't be added, so isn't pending.
    ed.actions.clear();
    ed.drafts.insert(id, draft("Walrus reply"));
    ed.selection = Selection::None;
    assert!(ed.pending());
    ed.place_drafts(&[None]);
    assert!(!ed.pending());
    assert_eq!(ed.draft(id), Some("Walrus reply"), "the draft went");
}

fn word(x: f32, y: f32, line: usize) -> PageWord {
    PageWord {
        text: "w".into(),
        bbox: [x, y, x + 20.0, y + 10.0],
        line,
        object: None,
        chars: (0, 1),
    }
}

#[test]
fn lines_join_their_words() {
    let words = [
        word(0.0, 0.0, 0),
        word(30.0, 0.0, 0),
        word(0.0, 20.0, 1),
        word(30.0, 20.0, 1),
        word(60.0, 20.0, 1),
    ];
    // The gap between words (20..30) is inside the line's box.
    assert_eq!(
        Editor::line_boxes(&words),
        [[0.0, 0.0, 50.0, 10.0], [0.0, 20.0, 80.0, 30.0]]
    );
    assert_eq!(Editor::line_of(&words, 0), Some((0, 1)));
    assert_eq!(Editor::line_of(&words, 3), Some((2, 4)));
    assert_eq!(Editor::line_of(&words, 9), None);
    assert!(Editor::line_boxes(&[]).is_empty());
}

/// Lines of a paragraph are shaded meeting halfway across the space between them; a
/// gap between paragraphs, and lines side by side, are left as they are.
#[test]
fn shaded_lines_of_a_paragraph_meet() {
    let words = [
        word(0.0, 0.0, 0),
        word(0.0, 12.0, 1),
        word(0.0, 40.0, 2),
        word(100.0, 0.0, 3),
    ];
    assert_eq!(
        Editor::shaded(&words),
        [
            [0.0, 0.0, 20.0, 11.0],
            [0.0, 11.0, 20.0, 22.0],
            [0.0, 40.0, 20.0, 50.0],
            [100.0, 0.0, 120.0, 10.0],
        ]
    );
}

#[test]
fn sizes_show_exactly_and_typed_ones_stay_in_range() {
    assert_eq!(size_text(12.0), "12");
    assert_eq!(size_text(10.98), "10.98");
    assert_eq!(size_text(10.5), "10.5");
    // Not rounded, to a listed size or to two places.
    assert_eq!(size_text(11.333), "11.333");
    assert_eq!(size_text(10.126), "10.126");
    // Typed, as the size box reads it (`spin::Reading`).
    let number = |v: f64| size_text(v as f32);
    let reading = crate::spin::Reading {
        name: "Font size",
        suffix: " pt",
        range: (1.0, 400.0),
        whole: false,
        number: &number,
        unit: None,
    };
    let read = |text: &str| reading.take(text, Some(12.0)).0;
    assert_eq!(read(" 13.5 "), Some(13.5));
    assert_eq!(read("9pt"), Some(9.0));
    assert_eq!(read("9 pt"), Some(9.0));
    assert_eq!(read("9 PT"), Some(9.0));
    assert_eq!(read("10,5"), Some(10.5));
    assert_eq!(read("1000"), Some(400.0));
    assert_eq!(read("0"), Some(1.0));
    assert_eq!(read("big"), None);
    assert_eq!(read("NaN"), None);
}

/// Draws the size box for a frame with `events`, after putting the keyboard in it
/// (`Some(true)`) or taking it away (`Some(false)`). Returns whether a size was chosen.
fn size_frame(
    ctx: &egui::Context,
    size: &mut f32,
    focus: Option<bool>,
    events: Vec<egui::Event>,
) -> bool {
    size_run(ctx, size, focus, events).0
}

/// [`size_frame`], with what the frame gave screen readers.
fn size_run(
    ctx: &egui::Context,
    size: &mut f32,
    focus: Option<bool>,
    events: Vec<egui::Event>,
) -> (bool, Option<egui::accesskit::TreeUpdate>) {
    let id = egui::Id::unique("size test");
    let field = ctx.data(|d| d.get_temp::<egui::Id>(id));
    match (focus, field) {
        (Some(true), Some(f)) => ctx.memory_mut(|m| m.request_focus(f)),
        (Some(false), Some(f)) => ctx.memory_mut(|m| m.surrender_focus(f)),
        _ => {}
    }
    let mut chosen = false;
    let raw = egui::RawInput {
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        ui.push_id(id, |ui| {
            ui.data_mut(|d| d.insert_temp(id, ui.scope_id().with("size-box")));
            chosen = size_ui(ui, size, 1.0..=400.0);
        });
    });
    out.textures_delta.clear();
    (chosen, out.platform_output.accesskit_update)
}

/// #456: a size typed with a decimal comma is read as with a point, and text that
/// isn't a size, or a size out of range, is said in a note under the box, as the
/// number boxes say it.
#[test]
fn the_size_box_takes_a_decimal_comma_and_says_what_it_cant_use() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx.enable_accesskit();
    let mut size = 12.0_f32;
    let all = key(egui::Key::A, egui::Modifiers::COMMAND);
    let enter = key(egui::Key::Enter, egui::Modifiers::NONE);
    let type_in = |size: &mut f32, text: &str| {
        size_frame(&ctx, size, None, vec![]);
        size_frame(&ctx, size, Some(true), vec![]);
        let typed = vec![all.clone(), egui::Event::Text(text.into())];
        size_frame(&ctx, size, None, typed);
        size_frame(&ctx, size, None, vec![enter.clone()]);
        let (_, tree) = size_run(&ctx, size, None, vec![]);
        let tree = tree.expect("the widgets");
        let live = |n: &egui::accesskit::Node| n.live() == Some(egui::accesskit::Live::Polite);
        let note = tree.nodes.iter().find(|(_, n)| live(n));
        note.and_then(|(_, n)| n.value().map(str::to_string))
    };
    assert_eq!(type_in(&mut size, "10,5"), None);
    assert_eq!(size, 10.5);
    assert_eq!(type_in(&mut size, "9.5 pt"), None);
    assert_eq!(size, 9.5);
    let note = type_in(&mut size, "abc");
    assert_eq!(size, 9.5);
    assert_eq!(
        note.as_deref(),
        Some("Font size takes a number from 1 to 400 pt, so it stays at 9.5 pt.")
    );
    let note = type_in(&mut size, "1000");
    assert_eq!(size, 400.0);
    assert_eq!(
        note.as_deref(),
        Some("Font size can be 1 to 400 pt, so 400 pt was used.")
    );
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn the_size_box_changes_nothing_until_a_size_is_typed() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut size = 10.126_f32;
    let none = egui::Modifiers::NONE;
    let mut chosen = false;
    // Into the box and out again, twice, and Enter in it, without typing.
    for _ in 0..2 {
        chosen |= size_frame(&ctx, &mut size, None, vec![]);
        chosen |= size_frame(&ctx, &mut size, Some(true), vec![]);
        chosen |= size_frame(&ctx, &mut size, None, vec![]);
        chosen |= size_frame(&ctx, &mut size, Some(false), vec![]);
        chosen |= size_frame(&ctx, &mut size, None, vec![]);
    }
    chosen |= size_frame(&ctx, &mut size, Some(true), vec![]);
    chosen |= size_frame(&ctx, &mut size, None, vec![key(egui::Key::Enter, none)]);
    assert_eq!(size, 10.126);
    assert!(!chosen);
    // Text that isn't a size leaves it as it was.
    size_frame(&ctx, &mut size, Some(true), vec![]);
    size_frame(&ctx, &mut size, None, vec![egui::Event::Text("x".into())]);
    let c = size_frame(&ctx, &mut size, None, vec![key(egui::Key::Enter, none)]);
    assert_eq!(size, 10.126);
    assert!(!c);
    // A size typed is chosen once.
    size_frame(&ctx, &mut size, Some(true), vec![]);
    let all = key(egui::Key::A, egui::Modifiers::COMMAND);
    size_frame(
        &ctx,
        &mut size,
        None,
        vec![all, egui::Event::Text("11.5".into())],
    );
    let c = size_frame(&ctx, &mut size, None, vec![key(egui::Key::Enter, none)]);
    assert_eq!(size, 11.5);
    assert!(c);
    assert!(!size_frame(&ctx, &mut size, None, vec![]));
}

#[test]
fn an_unusual_size_is_kept_exactly() {
    let (_, mut ed) = page_with_objects();
    let o = &mut ed.objs.get_mut(&0).unwrap()[2];
    o.font_size = Some(10.126);
    o.spans[0].font_size = 10.126;
    ed.select_object(0, 2);
    ed.sync_insp();
    assert!(!ed.pending());
    // A change smaller than a hundredth is still a change.
    ed.insp.as_mut().unwrap().text.set_size((0, 22), 10.13);
    keep_all(&mut ed);
    assert!(matches!(
        ed.actions.as_slice(),
        [Action::EditText(0, 2, te, _, false)] if te.parts[0].size == 10.13
    ));
}

#[test]
fn a_double_click_picks_the_word_under_it() {
    let s = "Walrus ate the fish";
    assert_eq!(word_around(s, 0), (0, 6));
    assert_eq!(word_around(s, 3), (0, 6));
    assert_eq!(word_around(s, 8), (7, 10));
    // At the end, and past it.
    assert_eq!(word_around(s, 19), (15, 19));
    assert_eq!(word_around(s, 99), (15, 19));
    // Between two spaces: no word.
    assert_eq!(word_around("a  b", 2), (2, 2));
    assert_eq!(word_around("", 0), (0, 0));
    assert_eq!(word_spans(" Walrus  ate "), [(1, 7), (9, 12)]);
    assert!(word_spans("  ").is_empty());
    // Words by Unicode's rule (UAX #29), as Ctrl+arrows in the box go: punctuation is
    // apart from the word it follows, an apostrophe within one keeps it whole, and each
    // Chinese ideograph is a word.
    assert_eq!(word_around("Walrus, ate", 3), (0, 6));
    assert_eq!(word_around("Walrus, ate", 6), (0, 6));
    assert_eq!(word_around("Walrus, ate", 6 + 1), (6, 7));
    assert_eq!(word_around("can't swim", 2), (0, 5));
    assert_eq!(word_around("海象吃鱼", 1), (1, 2));
    assert_eq!(word_spans("Walrus, ate"), [(0, 6), (6, 7), (8, 11)]);
    assert_eq!(word_spans("海象 fish"), [(0, 1), (1, 2), (3, 7)]);
}

/// A page with a background over the whole page, a small rectangle and a line of text.
fn page_with_objects() -> (limarepdf_core::Pdf, Editor) {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let st = PathStyle {
        fill: Some([0.9, 0.9, 0.9]),
        stroke: None,
        line_width: 1.0,
    };
    pdf.add_shape(0, Shape::Rect, [0.0, 0.0, 612.0, 792.0], &st)
        .unwrap();
    pdf.add_shape(0, Shape::Rect, [100.0, 100.0, 200.0, 150.0], &st)
        .unwrap();
    let text = "Walrus like cold water";
    pdf.add_text(
        0,
        (100.0, 300.0),
        text,
        FontChoice::default(),
        12.0,
        [0.0; 3],
    )
    .unwrap();
    let mut ed = Editor::default();
    assert_eq!(ed.objects(&pdf, 0).len(), 3);
    (pdf, ed)
}

/// BUG-25: the spaces after a label's last word don't reach over the next label: a
/// click between them is on neither, and editing the first doesn't hide the second.
#[test]
fn spaces_after_a_line_are_not_part_of_it() {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    for (at, text) in [(100.0, "Anrede      "), (145.0, "Titel")] {
        let font = FontChoice::default();
        pdf.add_text(0, (at, 300.0), text, font, 12.0, [0.0; 3])
            .unwrap();
    }
    let mut ed = Editor::default();
    let objs = ed.objects(&pdf, 0).to_vec();
    let [label, next] = [0, 1].map(|i| objs[i].bbox);
    let y = (label[1] + label[3]) / 2.0;
    assert_eq!(ed.text_hit(0, Pos2::new(142.0, y), 0.5), None, "{label:?}");
    assert_eq!(ed.text_hit(0, Pos2::new(147.0, y), 0.5), Some(1));
    assert!(cover_box(&objs[0])[2] < next[0], "{label:?} hides {next:?}");
}

/// A picture drawn after a line of text hides it where it covers it: neither tool's
/// click finds the text there. Not where the text is drawn after it, nor for a picture
/// covering most of the page (a scan with its text under it).
#[test]
fn a_picture_in_front_of_text_is_what_is_clicked() {
    let png = limarepdf_core::render::encode(
        &limarepdf_core::render::Bitmap {
            width: 2,
            height: 2,
            rgba: [0, 128, 128, 255].repeat(4),
        },
        limarepdf_core::render::ImageFormat::Png,
        72.0,
    )
    .unwrap();
    let (mut pdf, ed) = page_with_objects();
    let text = ed.objs[&0][2].bbox;
    let y = (text[1] + text[3]) / 2.0;
    let (left, right) = (Pos2::new(text[0] + 2.0, y), Pos2::new(text[2] - 2.0, y));
    // Over the line's first half.
    let half = (text[0] + text[2]) / 2.0;
    pdf.add_image(0, [text[0] - 5.0, y - 30.0, half, y + 30.0], &png)
        .unwrap();
    let ed = drawn(&pdf);
    assert_eq!(ed.cover_over_text(0, left), Some(3));
    assert_eq!(ed.text_hit(0, left, 1.0), None);
    assert_eq!(ed.hit(0, left, 1.0), Some(3));
    assert_eq!(ed.read_hit(0, left, 1.0, 612.0 * 792.0), Some(3));
    // The half it doesn't cover.
    assert_eq!(ed.cover_over_text(0, right), None);
    assert_eq!(ed.text_hit(0, right, 1.0), Some(2));
    // Text drawn after the picture is in front of it.
    let font = FontChoice::default();
    (pdf.add_text(0, (100.0, 300.0), "Seals", font, 12.0, [0.0; 3])).unwrap();
    let ed = drawn(&pdf);
    assert_eq!(ed.cover_over_text(0, left), None);
    assert_eq!(ed.text_hit(0, left, 1.0), Some(4));
    // A picture over the whole page, after the text, doesn't hide it.
    let (mut pdf, _) = page_with_objects();
    pdf.add_image(0, [0.0, 0.0, 612.0, 792.0], &png).unwrap();
    let ed = drawn(&pdf);
    assert_eq!(ed.cover_over_text(0, right), None);
    assert_eq!(ed.text_hit(0, right, 1.0), Some(2));
}

/// The editor of page 0 of `pdf`, its objects read and its area known, as once drawn.
fn drawn(pdf: &limarepdf_core::Pdf) -> Editor {
    let mut ed = Editor::default();
    ed.objects(pdf, 0);
    ed.page_areas.insert(0, 612.0 * 792.0);
    ed
}

/// What a picture or a filled shape drawn after it covers is hidden there: the click
/// takes the smallest of what isn't, the cover itself or what is drawn after it. Put
/// in front again, it is what is clicked again (#237).
#[test]
fn what_is_drawn_over_an_object_hides_it_from_the_click() {
    let png = limarepdf_core::render::encode(
        &limarepdf_core::render::Bitmap {
            width: 2,
            height: 2,
            rgba: [0, 128, 128, 255].repeat(4),
        },
        limarepdf_core::render::ImageFormat::Png,
        72.0,
    )
    .unwrap();
    let area = 612.0 * 792.0;
    let (mut pdf, _) = page_with_objects();
    // A picture over the small rectangle, larger than it.
    let at = Pos2::new(150.0, 120.0);
    pdf.add_image(0, [90.0, 90.0, 210.0, 160.0], &png).unwrap();
    let ed = drawn(&pdf);
    assert_eq!(ed.hit(0, at, 1.0), Some(3));
    assert_eq!(ed.read_hit(0, at, 1.0, area), Some(3));
    // A smaller shape drawn after it is in front of it.
    let st = PathStyle {
        fill: Some([0.2, 0.2, 0.2]),
        stroke: None,
        line_width: 1.0,
    };
    (pdf.add_shape(0, Shape::Rect, [140.0, 110.0, 160.0, 130.0], &st)).unwrap();
    assert_eq!(drawn(&pdf).hit(0, at, 1.0), Some(4));
    // The rectangle put in front of them all: it hides them.
    let now = pdf.restack(0, &[1], limarepdf_core::Order::Front).unwrap();
    assert_eq!(now, Some(vec![4]));
    let ed = drawn(&pdf);
    assert_eq!(ed.hit(0, at, 1.0), Some(4));
    assert_eq!(ed.read_hit(0, at, 1.0, area), Some(4));
    // Where it isn't, the picture is clicked.
    assert_eq!(ed.hit(0, Pos2::new(95.0, 95.0), 1.0), Some(2));
}

/// Text under a filled shape drawn after it is hidden, as under a picture; not under an
/// outline, nor under a see-through fill, such as a highlight flattened into the page.
#[test]
fn only_what_hides_text_takes_its_click() {
    use lopdf::dictionary;
    let page = |over: &str| {
        let mut pdf = limarepdf_core::Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        let font = pdf.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        });
        let content = format!("BT /F1 12 Tf 72 700 Td (Walrus like cold water) Tj ET\n{over}");
        let s = (pdf.doc).add_object(lopdf::Stream::new(
            lopdf::Dictionary::new(),
            content.into_bytes(),
        ));
        let id = pdf.page_ids()[0];
        let d = pdf.doc.get_dictionary_mut(id).unwrap();
        d.set("Contents", s);
        d.set(
            "Resources",
            dictionary! {
                "Font" => dictionary! { "F1" => font },
                "ExtGState" => dictionary! {
                    "Highlight" => dictionary! { "ca" => 0.4, "BM" => "Multiply" },
                },
            },
        );
        drawn(&pdf)
    };
    let outline = page("0 0 1 RG 2 w 60 690 200 30 re S\n");
    let line = outline.objs[&0][0].bbox;
    let on = Pos2::new((line[0] + line[2]) / 2.0, (line[1] + line[3]) / 2.0);
    assert_eq!(outline.text_hit(0, on, 1.0), Some(0));
    let highlight = page("q /Highlight gs 1 1 0 rg 60 690 200 30 re f Q\n");
    assert!(highlight.objs[&0][1].see_through);
    assert_eq!(highlight.cover_over_text(0, on), None);
    assert_eq!(highlight.text_hit(0, on, 1.0), Some(0));
    assert_eq!(highlight.hit(0, on, 1.0), Some(0));
    let opaque = page("1 1 0 rg 60 690 200 30 re f\n");
    assert_eq!(opaque.cover_over_text(0, on), Some(1));
    assert_eq!(opaque.text_hit(0, on, 1.0), None);
    assert_eq!(opaque.hit(0, on, 1.0), Some(1));
}

#[test]
fn reading_selects_pictures_and_shapes_but_not_backgrounds_or_text() {
    let (pdf, mut ed) = page_with_objects();
    let area = 612.0 * 792.0;
    let text = ed.objs[&0][2].bbox;
    let in_text = Pos2::new((text[0] + text[2]) / 2.0, (text[1] + text[3]) / 2.0);
    // The small rectangle, over the background.
    assert_eq!(ed.read_hit(0, Pos2::new(150.0, 120.0), 1.0, area), Some(1));
    // Only the background is there: the arrow takes it, reading doesn't.
    assert_eq!(ed.read_hit(0, Pos2::new(500.0, 700.0), 1.0, area), None);
    assert_eq!(ed.hit(0, Pos2::new(500.0, 700.0), 1.0), Some(0));
    // Page text isn't selected by a click, but a double-click edits it.
    assert_eq!(ed.read_hit(0, in_text, 1.0, area), None);
    assert_eq!(ed.text_hit(0, in_text, 1.0), Some(2));
    // The word double-clicked is found by the page's words: "cold".
    let words = ed.words(&pdf, 0).to_vec();
    let cold = words.iter().find(|w| w.text == "cold").unwrap().bbox;
    let at = Pos2::new(cold[2] - 1.0, (cold[1] + cold[3]) / 2.0);
    assert_eq!(ed.word_pick(0, 2, at, &words), Pick::Chars(12, 16));
    // Without the words: around where the click falls on the line, placed where the
    // page draws its characters when the edit starts (BUG-45), a click between them.
    assert_eq!(ed.word_pick(0, 2, at, &[]), Pick::At(at, true));
    let line = &ed.objs[&0][2];
    assert_eq!(on_line(line, Pick::At(at, true)), Pick::Chars(12, 16));
    let (x, y) = line.baseline.unwrap();
    let between = Pos2::new(x + line.stops[14], y - 3.0);
    assert_eq!(on_line(line, Pick::At(between, false)), Pick::Chars(14, 14));
}

#[test]
fn reading_moves_all_but_page_text_unless_just_added() {
    let (_, mut ed) = page_with_objects();
    ed.select_object(0, 1);
    assert!(ed.object_moves());
    ed.select_object(0, 2);
    assert!(!ed.object_moves() && ed.has_object());
    ed.selection.set_loose(true);
    assert!(ed.object_moves());
    ed.selection.set_loose(false);
    ed.set_tool_keep_sel(Tool::Select);
    assert!(ed.object_moves());
}

/// The editor's inspector drawn once settled, as its widgets.
fn inspector_tree(ed: &mut Editor) -> egui::accesskit::TreeUpdate {
    drawn_tree(ed, |ed, ui| ed.inspector(ui))
}

/// The band's Font group for `ed`'s selection, drawn alone.
fn band_tree(ed: &mut Editor) -> egui::accesskit::TreeUpdate {
    drawn_tree(ed, |ed, ui| ed.font_band(ui, false))
}

/// What `draw` draws of `ed`, alone in a window, settled.
fn drawn_tree(
    ed: &mut Editor,
    draw: impl Fn(&mut Editor, &mut egui::Ui),
) -> egui::accesskit::TreeUpdate {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut tree = None;
    for _ in 0..3 {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| draw(ed, ui));
        });
        out.textures_delta.clear();
        tree = out.platform_output.accesskit_update;
    }
    tree.expect("the widgets")
}

/// ENH-06: several objects selected show, in the inspector, how many and what they are,
/// and the look of the lines of text and of the shapes among them, mixed or blank where
/// they differ; a change to the shapes there is one change for every shape, each keeping
/// what wasn't changed.
#[test]
fn several_objects_show_their_mixed_look() {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let style = |fill, stroke: Option<[f32; 3]>, line_width| PathStyle {
        fill: Some(fill),
        stroke,
        line_width,
    };
    let (red, blue) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let shapes = [
        (
            [100.0, 100.0, 200.0, 150.0],
            style(red, Some([0.0; 3]), 1.0),
        ),
        ([300.0, 100.0, 400.0, 150.0], style(blue, None, 1.0)),
        (
            [100.0, 200.0, 200.0, 250.0],
            style(blue, Some([0.0; 3]), 3.0),
        ),
    ];
    for (b, st) in shapes {
        pdf.add_shape(0, Shape::Rect, b, &st).unwrap();
    }
    let font = FontChoice::default();
    for (text, y, size) in [("Walrus", 300.0, 12.0), ("Seal", 350.0, 20.0)] {
        pdf.add_text(0, (100.0, y), text, font, size, [0.0; 3])
            .unwrap();
    }
    let mut ed = Editor::default();
    ed.set_tool(Tool::Select);
    ed.objects(&pdf, 0);
    ed.select_objects(0, 0..5);
    ed.sync_chosen(&pdf);
    assert_eq!(ed.heading(), "5 objects");
    let tree = inspector_tree(&mut ed);
    let named = |name: &str| {
        let found = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
        found.map(|(_, n)| n.clone())
    };
    let said = |text: &str| tree.nodes.iter().any(|(_, n)| n.value() == Some(text));
    assert!(said("2 lines of text, 3 shapes"));
    assert!(named("Fill colour (mixed)").is_some(), "red and blue");
    assert!(named("Outline colour").is_some(), "one outline colour");
    let outline = named("Outline").expect("the Outline box");
    assert_eq!(outline.toggled(), Some(egui::accesskit::Toggled::Mixed));
    let fill = named("Fill").expect("the Fill box");
    assert_eq!(fill.toggled(), Some(egui::accesskit::Toggled::True));
    let width = named("Outline width").expect("the width");
    assert_eq!(
        width.value().unwrap_or_default().trim(),
        "",
        "blank: 1 pt and 3 pt"
    );
    // Their text's size is mixed, and blank in Edit's Font group.
    assert!(said("Mixed"), "12 and 20");
    let band = band_tree(&mut ed);
    let size = (band.nodes.iter()).find(|(_, n)| n.label() == Some("Font size"));
    let size = size.and_then(|(_, n)| n.value()).expect("the lines' size");
    assert_eq!(size, "", "blank: 12 and 20");

    // Every shape's width at once: one change, each keeping its own fill.
    ed.group.as_mut().unwrap().set(|l| l.width = 2.0);
    assert!(ed.pending());
    keep_all(&mut ed);
    let [Action::PathStyle(0, styles)] = ed.actions.as_slice() else {
        panic!("{} changes", ed.actions.len());
    };
    let fills: Vec<_> = (styles.iter())
        .map(|(id, s)| (*id, s.fill, s.stroke.is_some(), s.line_width))
        .collect();
    let want = [
        (0, Some(red), true, 2.0),
        (1, Some(blue), false, 2.0),
        (2, Some(blue), true, 2.0),
    ];
    assert_eq!(fills, want);
    assert!(!ed.pending());
}

/// ENH-06: the text of several lines selected, copied, is in reading order (top to
/// bottom, left to right along a row), whatever order they were selected in; and the
/// invisible lines among several selected are counted as not restyled.
#[test]
fn several_lines_copy_in_reading_order_and_say_what_is_left() {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let font = FontChoice::default();
    for (text, at) in [
        ("right", (300.0, 100.0)),
        ("second", (100.0, 140.0)),
        ("left", (100.0, 101.0)),
    ] {
        pdf.add_text(0, at, text, font, 12.0, [0.0; 3]).unwrap();
    }
    let mut ed = Editor::default();
    ed.set_tool(Tool::Select);
    ed.objects(&pdf, 0);
    ed.select_objects(0, [1, 0, 2]);
    assert_eq!(ed.selected_line_text(), ["left", "right", "second"]);
    // Invisible text among them: not restyled, and said.
    ed.objs.get_mut(&0).unwrap()[1].hidden = true;
    ed.chosen = None;
    ed.sync_chosen(&pdf);
    assert_eq!(
        ed.switch_style(&egui::Context::default(), &pdf, Switch::Bold),
        None,
        "the visible lines can change"
    );
    let [Action::Restyle(changes, left)] = ed.actions.as_slice() else {
        panic!("{} changes", ed.actions.len());
    };
    assert_eq!(changes.len(), 1);
    let ids: Vec<usize> = changes[0].1.iter().map(|(id, ..)| *id).collect();
    assert_eq!(ids, [0, 2]);
    assert_eq!(
        left.said().as_deref(),
        Some("Not changed: 1 line of invisible recognised text")
    );
}

#[test]
fn inspector_changes_are_kept_on_clicking_away() {
    let (_, mut ed) = page_with_objects();
    ed.select_object(0, 2);
    ed.sync_insp();
    assert!(!ed.pending());
    // A colour stored back a hair off by the colour button isn't a change.
    ed.insp
        .as_mut()
        .unwrap()
        .text
        .set_color((0, 22), [1e-6, 0.0, 0.0]);
    assert!(!ed.pending());
    // Typed words: kept as one edit of the line when another object is selected.
    ed.selection = Selection::None;
    ed.sync_insp();
    ed.select_object(0, 2);
    ed.sync_insp();
    ed.insp.as_mut().unwrap().text.sync("Walruses", None);
    assert!(ed.pending());
    ed.select_object(0, 1);
    ed.sync_insp();
    assert!(matches!(
        ed.actions.as_slice(),
        [Action::EditText(0, 2, te, _, true)]
            if te.text == "Walruses" && te.parts[0].font == PartFont::Span(0)
    ));
    // A shape's new outline, kept when nothing is selected any more.
    ed.actions.clear();
    ed.insp.as_mut().unwrap().stroke_on = true;
    ed.selection = Selection::None;
    ed.sync_insp();
    assert!(matches!(
        ed.actions.as_slice(),
        [Action::PathStyle(0, styles)] if matches!(styles[..], [(1, st)] if st.stroke.is_some())
    ));
    assert!(ed.insp.is_none() && !ed.pending());
    // A size picked for the line: a change of size only.
    ed.actions.clear();
    ed.select_object(0, 2);
    ed.sync_insp();
    ed.insp.as_mut().unwrap().text.set_size((0, 22), 18.0);
    keep_all(&mut ed);
    assert!(matches!(
        ed.actions.as_slice(),
        [Action::EditText(0, 2, te, _, false)]
            if te.text == "Walrus like cold water"
                && te.parts.len() == 1
                && te.parts[0].size == 18.0
                && te.parts[0].color == [0.0; 3]
    ));
}

#[test]
fn escape_keeps_what_was_typed_on_the_page() {
    let (_, mut ed) = page_with_objects();
    ed.start_line_edit(0, 2, Pick::Chars(0, 6));
    assert!(ed.typing_on_page());
    ed.insp.as_mut().unwrap().text.sync("Seal", None);
    ed.escape();
    assert!(!ed.typing_on_page() && !ed.pending());
    assert!(matches!(
        ed.actions.as_slice(),
        [Action::EditText(0, 2, te, _, true)] if te.text == "Seal"
    ));
    // With the read tool, the line isn't left selected.
    assert_eq!(ed.sel(), None);
    // With the arrow it stays selected; Esc again clears it.
    ed.set_tool(Tool::Select);
    ed.start_line_edit(0, 2, Pick::Chars(0, 6));
    ed.escape();
    assert_eq!(ed.sel(), Some((0, 2)));
    ed.escape();
    assert_eq!(ed.sel(), None);
    // Nothing typed: Esc only closes the editor.
    ed.actions.clear();
    ed.start_line_edit(0, 2, Pick::Chars(0, 6));
    ed.escape();
    assert!(!ed.typing_on_page() && ed.actions.is_empty());
}

/// A line set in an installed family (by LimarePDF or another app) shows as that family,
/// once the installed fonts are read; a standard font stays one.
#[test]
fn a_line_in_an_installed_family_shows_as_that_family() {
    let serif = crate::font_list::test_family("Source Serif 4");
    limarepdf_core::typefaces();
    let f = font_of("QWERTY+SourceSerif4-Regular");
    assert_eq!((f.family, f.bold, f.italic), (serif, false, false));
    assert_eq!(font_of("Times-Bold"), FontChoice::from_name("Times-Bold"));
    assert_eq!(font_of("Arial,Bold"), FontChoice::from_name("Arial,Bold"));
}

/// The inspector names the words typed that go to another font, as typed, as the line's
/// font has no code for a character in them; or says that the font can't take new text
/// at all, and why on hover (batch 31, Q5).
#[test]
fn the_inspector_says_what_the_line_s_font_can_t_write() {
    use lopdf::{dictionary, Dictionary, Object, Stream};
    let (pdf, ed) = page_with_objects();
    let o = ed.objs[&0][2].clone();
    let fonts = pdf.line_fonts(0, 2).unwrap();
    let mut text = Styled::of(&o, FontChoice::from_name);
    assert_eq!(font_note(&o, &fonts, &text, (0, 0)), None);
    // Whole words, not their letters each once ("ö ß" read as a word spaced out).
    text.sync("Walrus like größe Maße", None);
    let (said, why) = font_note(&o, &fonts, &text, (0, 0)).unwrap();
    let want = "Not in this PDF's font: größe Maße. Those words use Helvetica.";
    assert_eq!(said, want);
    assert_eq!(why, "Helvetica");
    text.sync("Walrus größe like Maße", None);
    let (said, _) = font_note(&o, &fonts, &text, (0, 0)).unwrap();
    let want = "Not in this PDF's font: größe Maße. Those words use Helvetica.";
    assert_eq!(said, want);

    // A subset the PDF doesn't hold can't take any.
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let font = pdf.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "ABCDEF+Garamond-Italic",
        "Encoding" => "WinAnsiEncoding",
    });
    let content = b"BT /F1 20 Tf 72 700 Td (Walrus) Tj ET".to_vec();
    let s = pdf.doc.add_object(Stream::new(Dictionary::new(), content));
    let page = pdf.page_ids()[0];
    let d = pdf.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", Object::Reference(s));
    d.set(
        "Resources",
        dictionary! { "Font" => dictionary! { "F1" => font } },
    );
    let o = pdf.page_objects(0).unwrap().remove(0);
    let fonts = pdf.line_fonts(0, o.id).unwrap();
    let text = Styled::of(&o, FontChoice::from_name);
    let used = FontChoice::from_name("ABCDEF+Garamond-Italic").family_name();
    let (said, why) = font_note(&o, &fonts, &text, (0, 0)).unwrap();
    let want = format!("This PDF's font can't take new text. Edits use {used}.");
    assert_eq!(said, want);
    assert_eq!(why, "Garamond-Italic: Not embedded");
    // Typed letters it lacks say which first.
    let mut typed = text.clone();
    typed.sync("Walrus ö", None);
    let (said, _) = font_note(&o, &fonts, &typed, (0, 0)).unwrap();
    assert!(said.starts_with("Not in this PDF's font: ö."), "{said}");
}

/// A line's fonts are read with all the page's lines the first time one of them is
/// selected, and kept until the document changes: selecting another line of the page
/// doesn't read the page again (on a page with heavy content, or fonts of two-byte
/// codes, that took a tenth to a third of a second each time).
#[test]
fn a_page_s_line_fonts_are_read_once_until_the_document_changes() {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    for (y, text) in [(300.0, "Walrus like it cold"), (200.0, "Otters too")] {
        pdf.add_text(0, (100.0, y), text, FontChoice::default(), 12.0, [0.0; 3])
            .unwrap();
    }
    let mut ed = Editor::default();
    assert_eq!(ed.objects(&pdf, 0).len(), 2);
    let fonts_of = |ed: &mut Editor, pdf: &limarepdf_core::Pdf, id: usize| {
        ed.select_object(0, id);
        ed.sync_insp();
        ed.read_line_fonts(pdf, 0);
        ed.insp.as_ref().unwrap().fonts.clone().unwrap()
    };
    let takes = |f: &[LineFont]| f.len() == 1 && f[0].takes_new_text();
    let first = fonts_of(&mut ed, &pdf, 0);
    assert!(takes(&first), "{first:?}");
    // The page's fonts taken away behind the editor's back: the next line's fonts are
    // those read with the first, not read from the page again.
    let page = pdf.doc.get_dictionary_mut(pdf.page_ids()[0]).unwrap();
    page.remove(b"Resources");
    assert!(pdf.line_fonts(0, 1).unwrap()[0].refused() == Some(FontRefusal::Unreadable));
    let second = fonts_of(&mut ed, &pdf, 1);
    assert!(takes(&second), "{second:?}");
    // A change to the document forgets them.
    ed.invalidate();
    assert!(ed.line_fonts.is_empty());
}

/// The editor draws a line in the font core will write it in.
#[test]
fn a_line_is_edited_in_the_font_it_will_be_written_in() {
    let (pdf, mut ed) = page_with_objects();
    let o = ed.objs[&0][2].clone();
    // Shown as Arial Bold, in the line's own font (an unembedded one, whose plain ASCII
    // is written as it is).
    let mut kept = o.clone();
    kept.font_name = Some("Arial,Bold".into());
    kept.spans[0].font_name = "Arial,Bold".into();
    ed.objs.get_mut(&0).unwrap()[2] = kept.clone();
    ed.select_object(0, 2);
    ed.sync_insp();
    let fonts = pdf.line_fonts(0, 2).unwrap();
    ed.insp.as_mut().unwrap().fonts = Some(fonts.clone());
    let font = |ed: &Editor, o: &PageObject| {
        let insp = ed.insp.as_ref().unwrap();
        let fonts = insp.fonts.as_deref().unwrap_or(&[]);
        match drawn_pieces(o, fonts, &insp.text)[0].1 {
            Wanted::Kept(name, _) => format!("Kept({name:?})"),
            Wanted::Standard(f) => format!("Standard({f:?})"),
        }
    };
    // Its own font, when core can keep it: its own text, or plain ASCII.
    assert_eq!(font(&ed, &kept), "Kept(\"Arial,Bold\")");
    fn text(ed: &mut Editor) -> &mut Styled {
        &mut ed.insp.as_mut().unwrap().text
    }
    text(&mut ed).sync("Walrus 42", None);
    assert_eq!(font(&ed, &kept), "Kept(\"Arial,Bold\")");
    // A size or colour changed: still its own, as each part has its size and colour.
    text(&mut ed).set_size((0, 9), 20.0);
    assert_eq!(font(&ed, &kept), "Kept(\"Arial,Bold\")");
    // A word with a character the font can't take, a font that can't be kept, or
    // another font chosen: the standard font nearest it, or the one chosen.
    let arial_bold = format!("Standard({:?})", FontChoice::from_name("Arial,Bold"));
    text(&mut ed).sync("Café", None);
    assert_eq!(font(&ed, &kept), arial_bold);
    text(&mut ed).sync("Walrus", None);
    ed.insp.as_mut().unwrap().fonts = Some(Vec::new());
    assert_eq!(font(&ed, &kept), arial_bold);
    ed.insp.as_mut().unwrap().fonts = Some(fonts);
    text(&mut ed).italic((0, 6));
    text(&mut ed).set_family((0, 6), Family::Courier);
    let courier = FontChoice {
        family: Family::Courier,
        bold: true,
        italic: true,
    };
    assert_eq!(font(&ed, &kept), format!("Standard({courier:?})"));
    // Lines a quarter turn or two from upright are edited on their line too; tilted ones
    // in a plain box; recognised (invisible) ones on their line, over the print they
    // were read from. Nothing hides those last two.
    assert!(drawn_in_place(&o) && on_its_line(&o));
    let down = PageObject {
        upright: false,
        quarter_turns: Some(1),
        ..o.clone()
    };
    assert!(drawn_in_place(&down) && on_its_line(&down));
    let recognised = PageObject {
        hidden: true,
        ..o.clone()
    };
    assert!(on_its_line(&recognised));
    let tilted = PageObject {
        upright: false,
        quarter_turns: None,
        ..o.clone()
    };
    assert!(!on_its_line(&tilted));
    for plain in [tilted, recognised] {
        assert!(!drawn_in_place(&plain));
    }
    ed.start_line_edit(0, 2, Pick::Chars(0, 0));
    let (page, b) = ed.cover_wanted().expect("a box to hide");
    assert_eq!(page, 0);
    // The box with room for accents and descenders.
    let ob = o.bbox;
    assert!(
        b[0] < ob[0] && b[1] < ob[1] && b[2] > ob[2] && b[3] > ob[3],
        "{b:?}"
    );
    // A line reading down the page has its letters' tops to the right: the room for
    // accents is there, for descenders to the left, across the line's thickness.
    let line = &mut ed.objs.get_mut(&0).unwrap()[2];
    (line.upright, line.quarter_turns) = (false, Some(1));
    let (_, b) = ed.cover_wanted().expect("a box to hide");
    let t = ob[2] - ob[0];
    let pads = [ob[0] - b[0], ob[1] - b[1], b[2] - ob[2], b[3] - ob[3]];
    let want = [0.06, 0.05, 0.12, 0.05].map(|f| f * t);
    let near = pads.iter().zip(want).all(|(p, w)| (p - w).abs() < 0.01);
    assert!(near, "{pads:?}, not {want:?}");
    ed.objs.get_mut(&0).unwrap()[2].quarter_turns = None;
    assert_eq!(ed.cover_wanted(), None);
}

/// The text colour button reads as one, as in word processors: a letter A over a bar of
/// the text's colour, the colours side by side where the text mixes them, in both
/// themes (a black swatch alone was lost on the dark theme).
#[test]
fn the_text_colour_button_is_a_letter_over_its_colour() {
    let red = [1.0, 0.0, 0.0];
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        for colors in [vec![[0.0; 3]], vec![[0.0; 3], red]] {
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            ctx.set_theme(theme);
            let mut button = Rect::NOTHING;
            let mut panel = Color32::TRANSPARENT;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                panel = ui.visuals().panel_fill;
                button = ui.scope(|ui| text_color_button(ui, &colors)).response.rect;
            });
            out.textures_delta.clear();
            // How far apart two colours are in lightness, 0 to 1.
            let light = |c: Color32| (c.r() as f32 + c.g() as f32 + c.b() as f32) / 765.0;
            let stands_out = |c: Color32| (light(c) - light(panel)).abs() > 0.3;
            let inside = |r: Rect| button.expand(1.0).contains_rect(r);
            let letter = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "A" => Some(t),
                _ => None,
            });
            let letter = letter.unwrap_or_else(|| panic!("{theme:?}: no A"));
            assert!(inside(letter.visual_bounding_rect()), "{theme:?}");
            let ink = letter.fallback_color;
            assert!(stands_out(ink), "{theme:?}: the A {ink:?} on {panel:?}");
            // A bar of each colour under the A, side by side.
            let bars: Vec<Rect> = colors
                .iter()
                .map(|&c| {
                    let bar = out.shapes.iter().find_map(|s| match &s.shape {
                        egui::Shape::Rect(r) if r.fill == rgb32(c) && inside(r.rect) => {
                            Some(r.rect)
                        }
                        _ => None,
                    });
                    bar.unwrap_or_else(|| panic!("{theme:?}: no bar of {c:?}"))
                })
                .collect();
            for bar in &bars {
                assert!(
                    bar.height() <= 5.0,
                    "{theme:?}: a swatch, not a bar: {bar:?}"
                );
                assert!(bar.top() >= letter.visual_bounding_rect().center().y);
            }
            if let [a, b] = bars[..] {
                assert!(a.right() <= b.left() + 0.5, "not side by side: {a:?} {b:?}");
            }
            // Outlined, so a black bar shows on the dark theme.
            let all = bars.iter().fold(Rect::NOTHING, |u, b| u.union(*b));
            let outlined = out.shapes.iter().any(|s| match &s.shape {
                egui::Shape::Rect(r) => {
                    r.rect.expand(0.5).contains_rect(all)
                        && r.rect.height() < all.height() + 4.0
                        && r.stroke.width > 0.0
                        && stands_out(r.stroke.color)
                }
                _ => false,
            });
            assert!(outlined, "{theme:?}: the bar has no outline");
        }
    }
}

/// ENH-04: the font list names the PDF's fonts of the characters a style change would
/// change: those selected, or the one before a caret.
#[test]
fn the_font_list_names_the_pdf_fonts_of_the_selected_characters() {
    use limarepdf_core::TextSpan;
    let (_, ed) = page_with_objects();
    let mut o = ed.objs[&0][2].clone();
    let first = o.spans[0].clone();
    o.spans = vec![
        TextSpan {
            chars: (0, 7),
            font_name: "ABCDEF+C059-Roman".into(),
            ..first.clone()
        },
        TextSpan {
            chars: (7, 10),
            font_name: "Helvetica".into(),
            ..first.clone()
        },
        TextSpan {
            chars: (10, 15),
            font_name: "ABCDEF+C059-Roman".into(),
            ..first
        },
    ];
    let c059 = "ABCDEF+C059-Roman";
    let both = [c059, "Helvetica"];
    assert_eq!(pdf_fonts(&o, (0, 15)), both);
    assert_eq!(pdf_fonts(&o, (8, 2)), both, "selected backwards");
    assert_eq!(pdf_fonts(&o, (7, 10)), ["Helvetica"]);
    // At a caret, the character before it; at the start, the first.
    assert_eq!(pdf_fonts(&o, (7, 7)), [c059]);
    assert_eq!(pdf_fonts(&o, (8, 8)), ["Helvetica"]);
    assert_eq!(pdf_fonts(&o, (0, 0)), [c059]);
}

#[test]
fn a_press_in_a_margin_finds_the_nearest_word() {
    let words = [word(100.0, 100.0, 0), word(100.0, 200.0, 1)];
    // Left of the second line, and below everything.
    assert_eq!(
        Editor::nearest_word(&words, Pos2::new(10.0, 205.0)),
        Some(1)
    );
    assert_eq!(
        Editor::nearest_word(&words, Pos2::new(110.0, 900.0)),
        Some(1)
    );
    assert_eq!(Editor::nearest_word(&[], Pos2::ZERO), None);
}
