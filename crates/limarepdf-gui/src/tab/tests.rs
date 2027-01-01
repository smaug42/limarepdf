use super::*;
use crate::page_text;

#[test]
fn a_pasted_picture_is_centred_at_its_own_size_or_shrunk_to_fit() {
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.01);
    // 400 × 200 pixels at 96 an inch: 300 × 150 points, in the middle of a Letter page.
    let r = pasted_rect((612.0, 792.0), (400, 200));
    assert!(near(r, [156.0, 321.0, 456.0, 471.0]), "{r:?}");
    // A full-screen screenshot, 1920 × 1080: shrunk to the room inside half-inch margins,
    // 540 points wide, its shape kept.
    let r = pasted_rect((612.0, 792.0), (1920, 1080));
    assert!(near(r, [36.0, 244.125, 576.0, 547.875]), "{r:?}");
    // Tall: fitted to the height.
    let r = pasted_rect((612.0, 792.0), (500, 4000));
    assert!(
        (r[3] - r[1] - 720.0).abs() < 0.01 && (r[1] - 36.0).abs() < 0.01,
        "{r:?}"
    );
    // A small page keeps a tenth of each side as its margin.
    let r = pasted_rect((100.0, 100.0), (1000, 1000));
    assert!(near(r, [10.0, 10.0, 90.0, 90.0]), "{r:?}");
}

#[test]
fn replies_follow_what_they_answer() {
    let a = |id: u32, page: usize, reply_to: Option<u32>| Annot {
        id: (id, 0),
        page,
        kind: limarepdf_core::AnnotKind::Note,
        bbox: [0.0; 4],
        frame: [0.0; 4],
        turn: 0.0,
        quads: Vec::new(),
        color: None,
        opacity: 1.0,
        contents: String::new(),
        author: String::new(),
        subject: String::new(),
        name: String::new(),
        modified: String::new(),
        flags: 0,
        layer_off: false,
        reply_to: reply_to.map(|r| (r, 0)),
        status: Vec::new(),
        ticked_by: Vec::new(),
        file: None,
        has_appearance: true,
        text_style: None,
        shape: None,
        paths: Vec::new(),
        reach: 0.0,
        callout: None,
        unread: false,
        redaction: None,
    };
    // 3 answers 1, 4 answers 3, 5 answers a comment on another page, 6 and 7 answer
    // each other.
    let list = [
        a(1, 0, None),
        a(2, 0, None),
        a(3, 0, Some(1)),
        a(4, 0, Some(3)),
        a(5, 1, Some(2)),
        a(6, 1, Some(7)),
        a(7, 1, Some(6)),
    ];
    assert_eq!(
        thread_order(&list),
        [(0, 0), (2, 1), (3, 2), (1, 0), (4, 0), (5, 0), (6, 0)]
    );
}

/// A step whose [`Restore`] holds a stream of `n` bytes: a removed object to put back;
/// with 0, a change of the password settings alone.
fn step(n: usize, removal: bool) -> Step {
    let doc = (n > 0).then(|| {
        let mut p = Pdf::new();
        let bytes = lopdf::Stream::new(lopdf::Dictionary::new(), vec![n as u8; n]);
        let id = p.doc.add_object(bytes);
        let before = p.before();
        p.doc.objects.remove(&id);
        Arc::new(before.undo(&p))
    });
    Step {
        doc,
        encryption: None,
        scrubbed: false,
        removal,
        stamp: None,
        arranged: None,
        drawn: Drawn::All,
        at: 0,
    }
}

fn sizes(s: &[Step]) -> Vec<usize> {
    s.iter()
        .map(|s| s.doc.as_ref().map_or(0, |r| r.size()))
        .collect()
}

const K: usize = 10_000;

#[test]
fn undo_steps_are_kept_within_the_budget() {
    let none = &mut None;
    // The oldest go first; password-only steps take nothing.
    let mut s = vec![
        step(4 * K, true),
        step(3 * K, false),
        step(0, false),
        step(2 * K, false),
    ];
    let z = sizes(&s);
    assert!(z[0] > 4 * K && z[2] == 0);
    trim(&mut s, none, z[0] + z[1] + z[3] - 1);
    assert_eq!(sizes(&s), [z[1], 0, z[3]]);
    trim(&mut s, none, z[1] + z[3]);
    assert_eq!(sizes(&s), [z[1], 0, z[3]]);
    trim(&mut s, none, z[1] + z[3] - 1);
    assert_eq!(sizes(&s), [0, z[3]]);
    // The latest stays even when it alone is over the budget, and keeps its flag.
    let mut s = vec![step(K, false), step(10 * K, true)];
    let latest = sizes(&s)[1];
    assert_eq!(trim(&mut s, none, latest / 2), None);
    assert_eq!(sizes(&s), [latest]);
    assert!(s[0].removal);
    // Within the budget, the count limit still applies.
    let mut s: Vec<_> = (1..=MAX_UNDO + 3).map(|n| step(n, false)).collect();
    let fourth = sizes(&s)[3];
    trim(&mut s, none, usize::MAX);
    assert_eq!(s.len(), MAX_UNDO);
    assert_eq!(sizes(&s)[0], fourth);
}

/// BUG-36: a stamp's link counts in the undo budget, what it holds once however many
/// hold it; when the latest step and the link alone are over, the link ends, unless it
/// is that step's own.
#[test]
fn a_stamp_link_counts_in_the_undo_budget() {
    let link = |s: &Step| Stamped {
        base: s.doc.clone().unwrap(),
        form: StampForm::Wm(Wm::default()),
    };
    // Added: the link shares the step's, so it costs nothing.
    let mut s = vec![step(3 * K, false), step(4 * K, false)];
    let z = sizes(&s);
    let mut l = Some(link(&s[1]));
    assert_eq!(trim(&mut s, &mut l, z[0] + z[1]), None);
    assert_eq!(sizes(&s), z);
    assert!(l.is_some());
    // Changed in place: what the link holds is held by the step before the change too,
    // and still counts once; with no room, the oldest step goes first.
    let mut changed = step(4 * K, false);
    changed.stamp = l.clone();
    s.push(changed);
    let z = sizes(&s);
    assert_eq!(held(&s, l.as_ref()), z[0] + z[1] + z[2]);
    assert_eq!(trim(&mut s, &mut l, z[1] + z[2]), None);
    assert_eq!(sizes(&s), [z[1], z[2]]);
    // The step it was added with goes too: the link now counts on its own, and with no
    // room for it the link ends, the step's and the form's.
    assert_eq!(
        trim(&mut s, &mut l, z[1] + z[2] - 1),
        Some(Stamp::Watermark)
    );
    assert_eq!(sizes(&s), [z[2]]);
    assert!(l.is_none() && s[0].stamp.is_none());
    assert_eq!(held(&s, None), z[2]);
    // A link sharing the latest step's stays, even over the budget.
    let mut s = vec![step(10 * K, false)];
    let mut l = Some(link(&s[0]));
    assert_eq!(trim(&mut s, &mut l, K), None);
    assert!(l.is_some());
}

/// BUG-36: a watermark's link to the document it was added to is the undo step's, not a
/// second copy; changed in place until the budget can't hold the link beside the latest
/// step, the link then ends with a message, the watermark staying as last changed.
#[test]
fn a_stamp_link_shares_the_undo_copy_and_ends_when_it_would_pass_the_budget() {
    let ctx = egui::Context::default();
    let mut t = blank_tab(&ctx, 2);
    t.forms.wm.text = "DRAFT".into();
    t.stamp_from_form(&ctx, Stamp::Watermark, false);
    let base = &t.linked(Stamp::Watermark).unwrap().base;
    assert!(Arc::ptr_eq(
        base,
        t.undo.last().unwrap().doc.as_ref().unwrap()
    ));
    t.forms.wm.text = "COPY".into();
    t.stamp_from_form(&ctx, Stamp::Watermark, true);
    assert!(t.linked(Stamp::Watermark).is_some());
    assert_eq!(t.undo.len(), 2);
    assert!(t.info.is_none());
    // What the next change and the link beside it hold, found by making it once.
    t.forms.wm.text = "FINAL".into();
    t.stamp_from_form(&ctx, Stamp::Watermark, true);
    let latest = t.undo.last().unwrap().doc.as_ref().unwrap().size();
    let link = t.linked(Stamp::Watermark).unwrap().base.size();
    t.undo(&ctx);
    assert_eq!(page_lines(&t, 0), ["COPY"]);
    assert!(t.linked(Stamp::Watermark).is_some());
    // Room for the step the change makes, but not for the link beside it.
    t.undo_budget = latest + link - 1;
    t.forms.wm.text = "FINAL".into();
    t.stamp_from_form(&ctx, Stamp::Watermark, true);
    assert_eq!(page_lines(&t, 0), ["FINAL"]);
    assert!(t.linked(Stamp::Watermark).is_none());
    assert_eq!(t.undo.len(), 1);
    assert!(held(&t.undo, None) <= t.undo_budget);
    let said = t.info.take().unwrap();
    let start = "The watermark just added can't be changed";
    assert!(said.starts_with(start), "{said}");
    // Undo keeps what changes changed, not copies of the document (batch 43).
    assert!(!said.contains("copy"), "{said}");
    // The form adds nothing now until asked, and Undo still takes back the last change.
    t.forms.wm.text = "LATER".into();
    let depth = t.undo.len();
    t.keep_forms(&ctx);
    assert_eq!(t.undo.len(), depth);
    t.undo(&ctx);
    assert_eq!(page_lines(&t, 0), ["COPY"]);
    assert!(t.linked(Stamp::Watermark).is_none());
}

/// A watermark updated for fewer pages draws the pages it leaves again, as well as those
/// it is on: they no longer show it.
#[test]
fn pages_a_stamp_leaves_are_drawn_again() {
    let ctx = egui::Context::default();
    let mut t = blank_tab(&ctx, 3);
    t.forms.wm.text = "DRAFT".into();
    t.forms.wm.range = "1-3".into();
    t.stamp_from_form(&ctx, Stamp::Watermark, false);
    t.stale.clear();
    t.forms.wm.range = "1".into();
    t.stamp_from_form(&ctx, Stamp::Watermark, true);
    assert!(page_lines(&t, 1).is_empty());
    let mut stale: Vec<usize> = t.stale.iter().copied().collect();
    stale.sort();
    assert_eq!(stale, [0, 1, 2]);
}

#[test]
fn removing_content_marks_the_tab_in_the_same_step() {
    let ctx = egui::Context::default();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let mut t = Tab::new(&ctx, 1, pdf, None, Colours::default()).unwrap();
    // A removal that fails leaves both as they were.
    assert!(!t.edit_removing(&ctx, |_| anyhow::bail!("refused")));
    assert!(!t.scrubbed && t.revision == 0 && !t.dirty);
    assert!(t.edit_removing(&ctx, |p| p.insert_blank(1, 612.0, 792.0)));
    assert!(t.scrubbed && t.page_count() == 2);
    assert!(!t.redo_removes());
    t.undo(&ctx);
    assert!(!t.scrubbed && t.page_count() == 1);
    assert!(t.redo_removes());
    t.redo(&ctx);
    assert!(t.scrubbed && t.page_count() == 2);
    // An ordinary edit afterwards keeps the flag, and redoing it removes nothing.
    assert!(t.edit(&ctx, |p| p.insert_blank(2, 612.0, 792.0)));
    assert!(t.scrubbed);
    t.undo(&ctx);
    assert!(t.scrubbed && !t.redo_removes());
    // A second removal, with the flag already set: redoing it is a removal too, as
    // often as it is undone and redone.
    assert!(t.edit_removing(&ctx, |p| p.insert_blank(2, 612.0, 792.0)));
    for _ in 0..2 {
        t.undo(&ctx);
        assert!(t.scrubbed && t.redo_removes());
        t.redo(&ctx);
        assert!(t.scrubbed && !t.redo_removes() && t.page_count() == 3);
    }
    // Undoing both: the second redo is the first removal again.
    t.undo(&ctx);
    t.undo(&ctx);
    assert!(!t.scrubbed && t.redo_removes());
    t.redo(&ctx);
    assert!(t.scrubbed && t.redo_removes());
}

#[test]
fn typing_into_a_line_again_soon_is_one_undo_step() {
    use limarepdf_core::{FontChoice, TextEdit};
    let ctx = egui::Context::default();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    for (y, text) in [(100.0, "Walrus"), (200.0, "Seal")] {
        pdf.add_text(0, (100.0, y), text, FontChoice::default(), 12.0, [0.0; 3])
            .unwrap();
    }
    let mut t = Tab::new(&ctx, 1, pdf, None, Colours::default()).unwrap();
    let line = |t: &mut Tab, i: usize| {
        let objs = t.ed.objects(&t.pdf, 0);
        objs.iter()
            .filter(|o| o.text.is_some())
            .nth(i)
            .map(|o| (o.id, o.text.clone().unwrap()))
            .unwrap()
    };
    let edit = |t: &mut Tab, i: usize, text: &str, size: Option<f32>| {
        let (id, _) = line(t, i);
        t.ed.select_object(0, id);
        let te = TextEdit {
            text: text.into(),
            font: None,
            size,
            color: None,
            parts: Vec::new(),
        };
        t.ed.actions
            .push(Action::EditText(0, id, te, Vec::new(), size.is_none()));
        t.apply_actions(&ctx);
    };
    // Three edits of the first line's words: one step.
    edit(&mut t, 0, "Walruses", None);
    edit(&mut t, 0, "Walruses swim", None);
    edit(&mut t, 0, "Walruses swim far", None);
    assert_eq!(t.undo.len(), 1);
    assert_eq!(line(&mut t, 0).1, "Walruses swim far");
    // Another line, then the first again: a step each.
    edit(&mut t, 1, "Seals", None);
    edit(&mut t, 0, "Walruses swim", None);
    assert_eq!(t.undo.len(), 3);
    // A new size is a step of its own, and the words after it another.
    edit(&mut t, 0, "Walruses swim", Some(18.0));
    edit(&mut t, 0, "Walruses dive", None);
    assert_eq!(t.undo.len(), 5);
    // After a pause: a new step.
    if let Some(l) = t.last_line.as_mut() {
        l.3 -= MERGE_PAUSE + 1.0;
    }
    edit(&mut t, 0, "Walruses rest", None);
    assert_eq!(t.undo.len(), 6);
    // After an undo: a new step, not one joined to the step undone.
    t.undo(&ctx);
    edit(&mut t, 0, "Walruses nap", None);
    assert_eq!(t.undo.len(), 6);
    t.undo(&ctx);
    assert_eq!(line(&mut t, 0).1, "Walruses dive");
    // Undoing back to the merged edits; the last undo takes all three back together.
    for _ in 0..4 {
        t.undo(&ctx);
    }
    assert_eq!(line(&mut t, 0).1, "Walruses swim far");
    t.undo(&ctx);
    assert_eq!(line(&mut t, 0).1, "Walrus");
    assert_eq!(line(&mut t, 1).1, "Seal");
    assert!(t.undo.is_empty());
}

#[test]
fn placing_goes_back_to_reading_unless_the_tool_is_kept() {
    let ctx = egui::Context::default();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let mut t = Tab::new(&ctx, 1, pdf, None, Colours::default()).unwrap();
    let rect = [100.0, 100.0, 200.0, 150.0];
    // Once: the read tool comes back, with the new rectangle selected.
    t.ed.set_tool(Tool::Rect);
    t.ed.actions
        .push(Action::AddShapeAnnot(0, Shape::Rect, rect));
    t.apply_actions(&ctx);
    assert_eq!(t.ed.tool, Tool::Read);
    assert!(t.ed.selection.annot().is_some_and(|(page, _)| page == 0));
    // Kept active: the tool stays, nothing selected, ready for the next one.
    t.ed.keep = vec![Tool::Rect];
    t.ed.set_tool(Tool::Rect);
    t.ed.actions
        .push(Action::AddShapeAnnot(0, Shape::Rect, rect));
    t.apply_actions(&ctx);
    assert_eq!(t.ed.tool, Tool::Rect);
    assert_eq!(t.ed.selection, Selection::None);
    // Pinning one tool doesn't pin another.
    t.ed.set_tool(Tool::Redact);
    t.ed.actions.push(Action::AddRedactMark(0, rect));
    t.apply_actions(&ctx);
    assert_eq!(t.ed.tool, Tool::Read);
    // Esc leaves a kept tool for the read tool, and it stays kept.
    t.ed.set_tool(Tool::Rect);
    t.ed.escape();
    assert_eq!(t.ed.tool, Tool::Read);
    assert_eq!(t.ed.keep, [Tool::Rect]);
    // New page text: selected, and movable with the read tool until something else is.
    t.ed.set_tool(Tool::Text);
    let look = t.ed.new_look();
    t.ed.adding = Some(page_text::PageText::new(
        t.ed.scope(),
        0,
        (72.0, 72.0),
        look,
        crate::editor::TextAlign::Left,
    ));
    if let Some(a) = t.ed.adding.as_mut() {
        a.text.sync("Walrus", None);
    }
    t.ed.escape();
    t.apply_actions(&ctx);
    assert_eq!(t.ed.tool, Tool::Read);
    assert!(t.ed.object_moves());
}

#[test]
fn moving_pages_keeps_their_order() {
    let set = |v: &[usize]| v.iter().copied().collect::<BTreeSet<usize>>();
    // Pages 2 and 4 (0-based 1, 3) to the start.
    assert_eq!(moved_order(5, &set(&[1, 3]), 0), [1, 3, 0, 2, 4]);
    // Page 1 to the end.
    assert_eq!(moved_order(3, &set(&[0]), 3), [1, 2, 0]);
    // Page 3 before page 2: a swap.
    assert_eq!(moved_order(3, &set(&[2]), 1), [0, 2, 1]);
    // Dropped onto itself: no change.
    assert_eq!(moved_order(3, &set(&[1]), 1), [0, 1, 2]);
    assert_eq!(moved_order(3, &set(&[1]), 2), [0, 1, 2]);
}

#[test]
fn fitting_uses_the_widest_page_and_whole_percent() {
    let pages = [(612.0, 792.0), (792.0, 612.0), (300.0, 300.0)];
    let room = 900.0;
    let z = fit_zoom(&pages, room, 1);
    // The landscape page decides, and it fits beside the gaps and margin.
    let (width, space) = (792.0 * BASE * z, room - 2.0 * GAP - FIT_MARGIN);
    assert!(width <= space, "{z}");
    // Within one percent step of filling it.
    assert!(width > space - 792.0 * BASE * 0.01, "{z}");
    assert_eq!((z * 100.0).round() / 100.0, z);
    // Facing: two of the widest page and the gap between them fit.
    let z = fit_zoom(&pages, room, 2);
    let (width, space) = (2.0 * 792.0 * BASE * z, room - 3.0 * GAP - FIT_MARGIN);
    assert!(
        width <= space && width > space - 2.0 * 792.0 * BASE * 0.01,
        "{z}"
    );
}

#[test]
fn facing_rows_pair_pages_after_the_cover() {
    use Place::{Left, Middle, Right};
    assert_eq!(
        rows_of(4, Layout::Facing, true),
        [
            vec![(0, Right)],
            vec![(1, Left), (2, Right)],
            vec![(3, Left)]
        ]
    );
    assert_eq!(
        rows_of(3, Layout::Facing, false),
        [vec![(0, Left), (1, Right)], vec![(2, Left)]]
    );
    assert_eq!(
        rows_of(2, Layout::Single, true),
        [[(0, Middle)], [(1, Middle)]]
    );
    assert!(rows_of(0, Layout::Facing, true).is_empty());
}

#[test]
fn drops_before_the_thumbnail_under_the_upper_half() {
    let r = |y: f32| Rect::from_min_size(Pos2::new(0.0, y), Vec2::new(10.0, 100.0));
    let rects = [r(0.0), r(100.0), r(200.0)];
    assert_eq!(drop_index(&rects, 10.0), 0);
    assert_eq!(drop_index(&rects, 60.0), 1);
    assert_eq!(drop_index(&rects, 290.0), 3);
}

#[test]
fn edge_scrolling_grows_past_the_edge() {
    assert_eq!(edge_speed(-5.0), 0.0);
    assert_eq!(edge_speed(0.0), 0.0);
    assert!(edge_speed(10.0) > 0.0);
    assert!(edge_speed(100.0) > edge_speed(10.0));
    assert_eq!(edge_speed(1e6), 3000.0);
}

fn blank_tab(ctx: &egui::Context, pages: usize) -> Tab {
    let mut pdf = Pdf::new();
    for i in 0..pages {
        pdf.insert_blank(i, 612.0, 792.0).unwrap();
    }
    Tab::new(ctx, 1, pdf, None, Colours::default()).unwrap()
}

/// Typing in a comment changes it reading no other (WP-04 5a.3d): while a note on page 1
/// is changed, no budget takes a tenth of what reading the 100 long notes on page 2
/// takes. Before, the note was found by listing every annotation, twice.
#[test]
fn typing_in_a_comment_reads_no_other() {
    use limarepdf_core::budget_seam;
    let ctx = egui::Context::default();
    let mut pdf = Pdf::new();
    for i in 0..2 {
        pdf.insert_blank(i, 612.0, 792.0).unwrap();
    }
    let yellow = [1.0, 1.0, 0.0];
    let one = pdf.add_note(0, (100.0, 100.0), yellow, "Walrus one", "Tester");
    let one = one.unwrap();
    let long = "walrus ".repeat(1_000);
    for i in 0..100 {
        let (x, y) = ((i % 10) as f32 * 40.0, (i / 10) as f32 * 60.0);
        let at = (100.0 + x, 100.0 + y);
        pdf.add_note(1, at, yellow, &long, "Tester").unwrap();
    }
    let (_, all) = budget_seam::with_limit(u64::MAX, || pdf.annotations());
    let all = all.into_iter().max().unwrap();
    let mut t = Tab::new(&ctx, 1, pdf, None, Colours::default()).unwrap();
    t.ed.actions
        .push(Action::AnnotText(0, one, "Walrus uno".into()));
    let ((), taken) = budget_seam::with_limit(u64::MAX, || t.apply_actions(&ctx));
    assert_eq!(t.error, None);
    assert_eq!(t.pdf.page_annotations(0).unwrap()[0].contents, "Walrus uno");
    assert!(taken.iter().all(|&s| s < all / 10), "{taken:?} of {all}");
}

/// Properties, the opening view and page labels apply as they are set: one undo step
/// per change, nothing redrawn and the view left where it is, nothing written for a
/// setting left as it was, and a number nudged again soon joining one step.
#[test]
fn document_settings_apply_as_set_without_redrawing() {
    use crate::inspector::Label;
    use limarepdf_core::{Info, LabelStyle, OpenLayout};
    let ctx = egui::Context::default();
    let mut t = blank_tab(&ctx, 3);
    // Properties: only what differs is written, and an empty field is one not there.
    t.forms.meta = t.pdf.info();
    t.forms.meta.author = Some(String::new());
    t.keep_props(&ctx);
    assert!(t.undo.is_empty());
    t.forms.meta.title = Some("Walrus".into());
    t.keep_props(&ctx);
    assert_eq!(t.pdf.info().title.as_deref(), Some("Walrus"));
    assert_eq!(t.undo.len(), 1);
    // Not redrawn: a full redraw goes back to the top of the current page.
    assert!(t.goto.is_none());
    // Opening view: a choice, then the page nudged up and up, one step; after a pause, a
    // step of its own.
    t.forms.view.layout = Some(OpenLayout::Facing);
    t.keep_view(&ctx, None);
    for p in [1, 2] {
        t.forms.view.page = Some(p);
        t.keep_view(&ctx, Some("view-page"));
    }
    assert_eq!(t.undo.len(), 3);
    assert_eq!(t.pdf.view_prefs().page, Some(2));
    t.last_setting.as_mut().unwrap().3 -= MERGE_PAUSE + 1.0;
    t.forms.view.page = Some(0);
    t.keep_view(&ctx, Some("view-page"));
    assert_eq!(t.undo.len(), 4);
    // Page labels: the form shows the numbering the page has, so it changes nothing
    // as it is; a change numbers from that page on.
    assert_eq!(
        Label::at(&[], 2),
        Label {
            style: Some(LabelStyle::Decimal),
            prefix: String::new(),
            start: 3
        }
    );
    t.forms.label_page = 1;
    t.forms.label = Label::at(&t.pdf.label_ranges(), 1);
    t.keep_label(&ctx, None);
    assert_eq!(t.undo.len(), 4);
    t.forms.label.style = Some(LabelStyle::LowerRoman);
    t.forms.label.start = 1;
    t.keep_label(&ctx, None);
    assert_eq!(t.labels, Some(vec!["1".into(), "i".into(), "ii".into()]));
    let at_last = Label::at(&t.pdf.label_ranges(), 2);
    assert_eq!(at_last.style, Some(LabelStyle::LowerRoman));
    assert_eq!(at_last.start, 2);
    assert!(t.goto.is_none());
    // Undo takes back one change at a time.
    t.undo(&ctx);
    assert_eq!(t.labels, None);
    t.undo(&ctx);
    assert_eq!(t.pdf.view_prefs().page, Some(2));
    t.undo(&ctx);
    assert_eq!(t.pdf.view_prefs().page, None);
    assert_eq!(t.pdf.view_prefs().layout, Some(OpenLayout::Facing));
    t.undo(&ctx);
    t.undo(&ctx);
    assert_eq!(t.pdf.info(), Info::default());
}

/// The text of page `p`'s lines, in order.
fn page_lines(t: &Tab, p: usize) -> Vec<String> {
    let objs = t.pdf.page_objects(p).unwrap();
    objs.into_iter().filter_map(|o| o.text).collect()
}

/// Once a watermark is added, changes update it in place, each an undo step; undo and
/// redo step through its settings with the form following, and the form stays linked
/// to it until anything else changes.
#[test]
fn a_stamp_is_updated_in_place_and_undo_steps_through_its_settings() {
    let ctx = egui::Context::default();
    let mut t = blank_tab(&ctx, 2);
    t.forms.wm.text = "DRAFT".into();
    t.stamp_from_form(&ctx, Stamp::Watermark, false);
    assert_eq!(page_lines(&t, 1), ["DRAFT"]);
    assert!(t.linked(Stamp::Watermark).is_some() && t.forms.wm_added);
    t.forms.wm.text = "COPY".into();
    t.stamp_from_form(&ctx, Stamp::Watermark, true);
    t.forms.wm.opacity = 0.5;
    t.stamp_from_form(&ctx, Stamp::Watermark, true);
    // One watermark, not three.
    assert_eq!(page_lines(&t, 0), ["COPY"]);
    assert_eq!(t.undo.len(), 3);
    t.undo(&ctx);
    assert_eq!(page_lines(&t, 0), ["COPY"]);
    assert_eq!(t.forms.wm.opacity, 0.25);
    t.undo(&ctx);
    assert_eq!(page_lines(&t, 0), ["DRAFT"]);
    assert_eq!(t.forms.wm.text, "DRAFT");
    assert!(t.linked(Stamp::Watermark).is_some());
    t.undo(&ctx);
    assert!(page_lines(&t, 0).is_empty());
    assert!(t.linked(Stamp::Watermark).is_none());
    t.redo(&ctx);
    t.redo(&ctx);
    assert_eq!(page_lines(&t, 0), ["COPY"]);
    assert_eq!(t.forms.wm.text, "COPY");
    assert!(t.linked(Stamp::Watermark).is_some());
    // Headers and footers alongside: the watermark's link ends, theirs begins.
    t.stamp_from_form(&ctx, Stamp::HeaderFooter, false);
    assert_eq!(page_lines(&t, 1), ["COPY", "Page 2 of 2"]);
    assert!(t.linked(Stamp::Watermark).is_none());
    assert!(t.linked(Stamp::HeaderFooter).is_some());
    // Anything else ends the link; the stamp stays, and changing the form now adds
    // nothing until asked.
    assert!(t.edit(&ctx, |p| p.insert_blank(2, 612.0, 792.0)));
    assert!(t.linked(Stamp::HeaderFooter).is_none());
    t.forms.hf.size = 12.0;
    let depth = t.undo.len();
    t.keep_forms(&ctx);
    assert_eq!(t.undo.len(), depth);
    // Add another adds a second.
    t.stamp_from_form(&ctx, Stamp::Watermark, false);
    assert_eq!(page_lines(&t, 0), ["COPY", "Page 1 of 2", "COPY"]);
}

/// ENH-24's first test (S2-04): cropping page 2 ends a watermark's link, whether the
/// watermark is on page 2 too (both change its dictionary) or not (nothing in common),
/// so it can't be updated in place after. Undoing the crop brings the link back. Keeping
/// it across other changes waits for after the freeze (D-18).
#[test]
fn a_crop_ends_a_stamps_link_on_its_pages_or_others() {
    let ctx = egui::Context::default();
    for range in ["1-2", "1"] {
        let mut t = blank_tab(&ctx, 2);
        t.forms.wm.text = "DRAFT".into();
        t.forms.wm.range = range.into();
        t.stamp_from_form(&ctx, Stamp::Watermark, false);
        assert!(t.linked(Stamp::Watermark).is_some(), "{range}");
        assert!(t.crop(&ctx, &[1], [72.0, 0.0, 0.0, 0.0], None));
        // The crop changed page 2's dictionary alone.
        let crop = t.undo.last().unwrap().doc.as_ref().unwrap();
        assert_eq!(crop.objects(), 1, "{range}");
        assert!(t.linked(Stamp::Watermark).is_none(), "{range}");
        // Updating in place is refused, nothing changed.
        let depth = t.undo.len();
        t.forms.wm.text = "COPY".into();
        t.stamp_from_form(&ctx, Stamp::Watermark, true);
        assert_eq!(t.undo.len(), depth, "{range}");
        assert_eq!(page_lines(&t, 0), ["DRAFT"], "{range}");
        // Undoing the crop brings the link back, the form its settings.
        t.undo(&ctx);
        assert!(t.linked(Stamp::Watermark).is_some(), "{range}");
        assert_eq!(t.forms.wm.text, "DRAFT", "{range}");
        t.forms.wm.text = "COPY".into();
        t.stamp_from_form(&ctx, Stamp::Watermark, true);
        assert_eq!(page_lines(&t, 0), ["COPY"], "{range}");
    }
}

/// While the crop is set on the pages, they are shown whole: cropping them changes the
/// document but not the layout, nothing is redrawn, and nudges join one step.
#[test]
fn cropping_while_the_pages_are_shown_whole() {
    let ctx = egui::Context::default();
    let mut t = blank_tab(&ctx, 2);
    assert!(t.edit(&ctx, |p| p.set_crop_margins(1, [0.0, 0.0, 90.0, 0.0])));
    t.set_crop_view(&ctx, true);
    assert_eq!(t.sizes, [(612.0, 792.0); 2]);
    let own = [[0.0; 4], [0.0, 0.0, 90.0, 0.0]];
    assert_eq!(t.crop_view.as_deref(), Some(&own[..]));
    t.goto = None;
    let depth = t.undo.len();
    for top in [72.0, 80.0] {
        assert!(t.crop(&ctx, &[0, 1], [top, 0.0, 0.0, 0.0], Some("crop-top")));
    }
    assert_eq!(t.undo.len(), depth + 1);
    assert_eq!(t.pdf.crop_margins(1).unwrap(), [80.0, 0.0, 0.0, 0.0]);
    assert_eq!(t.crop_view.as_ref().unwrap()[0], [80.0, 0.0, 0.0, 0.0]);
    assert_eq!(t.sizes, [(612.0, 792.0); 2]);
    assert!(t.goto.is_none());
    // Crops already as asked: nothing written.
    assert!(t.crop(&ctx, &[0, 1], [80.0, 0.0, 0.0, 0.0], None));
    assert_eq!(t.undo.len(), depth + 1);
    // Shown as cropped again.
    t.set_crop_view(&ctx, false);
    assert_eq!(t.sizes, [(612.0, 712.0); 2]);
    t.undo(&ctx);
    assert_eq!(t.sizes, [(612.0, 792.0), (612.0, 702.0)]);
}

/// ENH-20: the floating bar goes above the selection, below it, then beside it, where
/// that covers no text and is in view; else just above or below it, whichever covers
/// less text (the user's finding: it went to the view's top edge by a heading with
/// text all round it); at the view's edge only when neither is in view; never over the
/// selection while there is room.
#[test]
fn the_floating_bar_is_placed_clear_of_the_text() {
    let view = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
    let size = Vec2::new(160.0, 36.0);
    // A line `x0` to `x1` across, 14 high from `y` down.
    let line =
        |x0: f32, x1: f32, y: f32| Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x1, y + 14.0));
    // A paragraph's lines, 20 apart.
    let para = |x0: f32, x1: f32, from: f32| -> Vec<Rect> {
        let at = |i: usize| from + 20.0 * i as f32;
        (0..9).map(|i| line(x0, x1, at(i))).collect()
    };
    let place = |sel: Rect, text: &[Rect], view: Rect| {
        let bar = Rect::from_min_size(bar_place(sel, size, view, text), size);
        assert!(!bar.intersects(sel), "over the selection: {bar:?}");
        bar
    };
    let clear = |bar: Rect, text: &[Rect]| text.iter().all(|t| !t.intersects(bar));

    // Alone: above it, centred.
    let sel = line(300.0, 500.0, 300.0);
    let bar = place(sel, &[sel], view);
    assert_eq!(bar.max.y, sel.min.y - BAR_GAP);
    assert_eq!(bar.center().x, sel.center().x);

    // A line above: below.
    let text = [line(300.0, 500.0, 270.0), sel];
    let bar = place(sel, &text, view);
    assert_eq!(bar.min.y, sel.max.y + BAR_GAP);
    assert!(clear(bar, &text));

    // At the top of the view with a line below: beside it, to the right.
    let sel = line(100.0, 200.0, 4.0);
    let text = [sel, line(100.0, 200.0, 24.0)];
    let bar = place(sel, &text, view);
    assert_eq!(bar.min.x, sel.max.x + BAR_GAP);
    assert!(clear(bar, &text));

    // Short lines at the right edge, one each side: beside it, to the left.
    let text = para(700.0, 790.0, 260.0);
    let sel = text[4];
    let bar = place(sel, &text, view);
    assert_eq!(bar.max.x, sel.min.x - BAR_GAP);
    assert!(clear(bar, &text));

    // A heading with a line above it, lines below it and columns either side: just
    // above it, over the one line there rather than the lines below.
    let sel = line(300.0, 500.0, 300.0);
    let below = [322.0, 340.0, 358.0].map(|y| line(300.0, 480.0, y));
    let sides = [line(100.0, 290.0, 300.0), sel, line(510.0, 700.0, 300.0)];
    let text = [&[line(100.0, 700.0, 270.0)][..], &below, &sides].concat();
    let bar = place(sel, &text, view);
    assert_eq!(bar.max.y, sel.min.y - BAR_GAP);

    // Two lines above it and one below: just below it.
    let above = [line(100.0, 700.0, 270.0), line(100.0, 700.0, 285.0)];
    let text = [&above[..], &[line(300.0, 480.0, 330.0)], &sides].concat();
    let bar = place(sel, &text, view);
    assert_eq!(bar.min.y, sel.max.y + BAR_GAP);

    // In a paragraph across the view: just above it.
    let text = para(20.0, 780.0, 260.0);
    let sel = text[4];
    let bar = place(sel, &text, view);
    assert_eq!(bar.max.y, sel.min.y - BAR_GAP);

    // Its first line at the view's top: just below it.
    let text = para(20.0, 780.0, 10.0);
    let sel = text[0];
    let bar = place(sel, &text, view);
    assert_eq!(bar.min.y, sel.max.y + BAR_GAP);

    // Neither above, below nor beside it in view: at the view's top edge.
    let sel = Rect::from_min_max(Pos2::new(20.0, 30.0), Pos2::new(780.0, 570.0));
    let bar = Rect::from_min_size(bar_place(sel, size, view, &[sel]), size);
    assert_eq!(bar.min.y, view.min.y + BAR_GAP);

    // The bar inside a view narrower than the page.
    let narrow = Rect::from_min_size(Pos2::new(100.0, 0.0), Vec2::new(300.0, 600.0));
    let sel = line(0.0, 800.0, 300.0);
    let bar = place(sel, &[sel], narrow);
    assert!(narrow.contains_rect(bar), "{bar:?}");
}
