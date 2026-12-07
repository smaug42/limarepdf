//! #402: laying out a form's fields. Several fields selected, with Shift and a click or a
//! rectangle dragged round them with the arrow, moved, nudged and deleted together, each
//! an undo step; the last one clicked framed with handles; a locked field among them
//! keeping them all in place. Lined up, spaced out and given one size, by the menus. Cut,
//! copied and pasted, in the same document or another, and duplicated.

use super::align::drag_with;
use super::form_making::{near, right_click, run, steps, tap, text_field, widget};
use super::*;
use crate::editor::{Align, Axis, Extent};

/// Three text fields down the right of [`objects_tab`]'s first page, clear of its objects:
/// Text1, Text2 and Text3.
const A: [f32; 4] = [430.0, 100.0, 574.0, 122.0];
const B: [f32; 4] = [430.0, 150.0, 574.0, 172.0];
const C: [f32; 4] = [430.0, 200.0, 574.0, 222.0];

/// The middle of box `b`, to click.
fn mid(b: [f32; 4]) -> (f32, f32) {
    ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)
}

fn shifted(b: [f32; 4], dx: f32, dy: f32) -> [f32; 4] {
    [b[0] + dx, b[1] + dy, b[2] + dx, b[3] + dy]
}

/// [`objects_tab`] with the three fields, and the arrow on.
fn three_fields(ctx: &egui::Context) -> (App, [(u32, u16); 3]) {
    let mut app = objects_tab(ctx);
    let ids = [A, B, C].map(|r| text_field(&mut app, ctx, r));
    run(&mut app, ctx, Act::Tool(Tool::Select));
    (app, ids)
}

fn new_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    ctx
}

/// The fields selected in the tab in front, in the order selected, the last framed with
/// handles; `None` when no field is.
fn fields(app: &App) -> Option<(usize, Vec<(u32, u16)>)> {
    let sel = &app.tabs[app.active].ed.selection;
    sel.fields().map(|(p, ids)| (p, ids.to_vec()))
}

/// The field framed with handles.
fn lead(app: &App) -> Option<(u32, u16)> {
    app.tabs[app.active].ed.selection.lead_field().map(|f| f.1)
}

fn boxes(app: &App) -> [[f32; 4]; 3] {
    ["Text1", "Text2", "Text3"].map(|n| widget(app, n).1)
}

/// Shift+click adds a field to those selected, or takes it out, with the arrow and with a
/// field tool (which then puts nothing down); a plain click selects one alone; Shift+click
/// on nothing changes nothing. Fields and objects are never selected together. The
/// inspector says how many there are.
#[test]
fn shift_click_adds_and_takes_out_fields() {
    let ctx = new_ctx();
    let (mut app, [a, b, c]) = three_fields(&ctx);
    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(B), true);
    click_page(&mut app, &ctx, mid(C), true);
    assert_eq!(fields(&app), Some((0, vec![a, b, c])));
    assert_eq!(lead(&app), Some(c), "the last clicked");
    assert_eq!(app.tabs[0].ed.heading(), "3 form fields");
    click_page(&mut app, &ctx, mid(B), true);
    assert_eq!(fields(&app), Some((0, vec![a, c])), "taken out");
    click_page(&mut app, &ctx, (520.0, 300.0), true);
    assert_eq!(fields(&app), Some((0, vec![a, c])), "on nothing");
    click_page(&mut app, &ctx, mid(B), false);
    assert_eq!(fields(&app), Some((0, vec![b])), "a plain click");

    // An object Shift+clicked replaces the fields, and a field the objects.
    click_page(&mut app, &ctx, (340.0, 90.0), true);
    assert_eq!(fields(&app), None);
    assert_eq!(held(&app), Some((0, vec![0])));
    click_page(&mut app, &ctx, mid(A), true);
    assert_eq!(fields(&app), Some((0, vec![a])));
    assert_eq!(held(&app), None);

    // With a field tool on, Shift+click selects too, and nothing is made.
    let checkbox = Tool::Field(limarepdf_core::NewField::Checkbox);
    run(&mut app, &ctx, Act::Tool(checkbox));
    let count = |app: &App| app.tabs[0].pdf.form_fields().len();
    let made = count(&app);
    click_page(&mut app, &ctx, mid(C), true);
    assert_eq!(fields(&app), Some((0, vec![a, c])));
    assert_eq!(count(&app), made, "a field put down");
}

/// With the arrow, a rectangle dragged from an empty place selects the fields wholly inside
/// it, the one nearest the top left framed with handles; with Shift it adds them. Holding
/// fields and objects, it selects the fields; holding only objects, the objects as before.
#[test]
fn a_rectangle_selects_the_fields_inside_it() {
    let ctx = new_ctx();
    let (mut app, [a, b, c]) = three_fields(&ctx);
    drag_page(&mut app, &ctx, (420.0, 90.0), (590.0, 180.0), false);
    let (page, ids) = fields(&app).expect("no fields selected");
    assert_eq!(page, 0);
    let two = |ids: &[_], x, y| ids.len() == 2 && ids.contains(&x) && ids.contains(&y);
    assert!(two(&ids, a, b), "{ids:?}");
    assert_eq!(lead(&app), Some(a), "the top left one");

    drag_page(&mut app, &ctx, (420.0, 190.0), (590.0, 230.0), true);
    let ids = fields(&app).expect("no fields").1;
    assert!(ids.len() == 3 && ids.contains(&c), "not added: {ids:?}");

    // The picture and two fields: the fields.
    drag_page(&mut app, &ctx, (290.0, 140.0), (590.0, 240.0), false);
    let ids = fields(&app).expect("no fields").1;
    assert!(two(&ids, b, c), "{ids:?}");
    assert_eq!(held(&app), None);

    // The red shape alone.
    drag_page(&mut app, &ctx, (290.0, 50.0), (395.0, 130.0), false);
    assert_eq!(held(&app), Some((0, vec![0])));
    assert_eq!(fields(&app), None);
}

/// Fields selected move together, dragged by any of them, nudged with the arrow keys and
/// deleted with Delete, each one undo step, staying selected.
#[test]
fn several_fields_move_and_go_together_with_one_undo() {
    let ctx = new_ctx();
    let (mut app, [a, b, _]) = three_fields(&ctx);
    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(B), true);

    let before = steps(&app);
    let alt = egui::Modifiers::ALT;
    let to = (mid(B).0 - 40.0, mid(B).1 + 5.0);
    drag_with(&mut app, &ctx, mid(B), to, alt);
    let [na, nb, nc] = boxes(&app);
    assert!(near(na, shifted(A, -40.0, 5.0)), "Text1: {na:?}");
    assert!(near(nb, shifted(B, -40.0, 5.0)), "Text2: {nb:?}");
    assert!(near(nc, C), "Text3 moved: {nc:?}");
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(fields(&app), Some((0, vec![a, b])), "let go");
    run(&mut app, &ctx, Act::Undo);
    let [na, nb, _] = boxes(&app);
    assert!(near(na, A) && near(nb, B), "not undone");

    let before = steps(&app);
    tap(&mut app, &ctx, Key::ArrowDown);
    let [na, nb, _] = boxes(&app);
    assert!(near(na, shifted(A, 0.0, 1.0)) && near(nb, shifted(B, 0.0, 1.0)));
    assert_eq!(steps(&app), before + 1, "one undo step");

    let before = steps(&app);
    tap(&mut app, &ctx, Key::Delete);
    let names = super::form_making::names(&app);
    assert_eq!(names, ["Text3"]);
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(fields(&app), None);
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(super::form_making::names(&app).len(), 3);
}

/// The field framed with handles resizes alone by them; a right-click on another of those
/// selected frames that one instead, keeping them all selected.
#[test]
fn the_field_with_handles_resizes_alone() {
    let ctx = new_ctx();
    let (mut app, [a, b, _]) = three_fields(&ctx);
    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(B), true);
    assert_eq!(lead(&app), Some(b));
    let alt = egui::Modifiers::ALT;
    drag_with(&mut app, &ctx, (574.0, 161.0), (594.0, 161.0), alt);
    let [na, nb, _] = boxes(&app);
    let wider = [430.0, 150.0, 594.0, 172.0];
    assert!(near(nb, wider), "not resized: {nb:?}");
    assert!(near(na, A), "Text1 changed: {na:?}");

    right_click(&mut app, &ctx, mid(A));
    assert_eq!(lead(&app), Some(a), "not framed");
    let ids = fields(&app).expect("let go").1;
    assert!(ids.len() == 2 && ids.contains(&b), "{ids:?}");
}

/// The Form fields view marks every field selected.
#[test]
fn the_form_fields_view_marks_each_field_selected() {
    let ctx = new_ctx();
    let (mut app, _) = three_fields(&ctx);
    run(&mut app, &ctx, Act::FormFieldsView);
    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(C), true);
    let tree = settle(&mut app, &ctx);
    let on = |name: &str| {
        let button = |n: &egui::accesskit::Node| n.role() == egui::accesskit::Role::Button;
        (tree.nodes.iter())
            .find(|(_, n)| button(n) && n.label() == Some(name))
            .and_then(|(_, n)| n.toggled())
    };
    let marked = ["Text1", "Text2", "Text3"].map(on);
    use egui::accesskit::Toggled::{False, True};
    assert_eq!(marked, [Some(True), Some(False), Some(True)]);
}

/// A locked field among those selected keeps them all in place: dragged, nudged or
/// deleted, nothing moves or goes.
#[test]
fn a_locked_field_among_them_keeps_them_all_in_place() {
    let ctx = new_ctx();
    let (mut app, [_, b, _]) = three_fields(&ctx);
    let lock = |p: &mut limarepdf_core::Pdf| {
        let mut props = p.field_properties(b)?;
        props.locked = true;
        p.set_field_properties(b, &props)
    };
    assert!(app.tabs[0].edit(&ctx, lock));
    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(B), true);
    assert_eq!(fields(&app).map(|f| f.1.len()), Some(2));
    let before = steps(&app);
    drag_page(&mut app, &ctx, mid(A), (mid(A).0 - 40.0, mid(A).1), false);
    tap(&mut app, &ctx, Key::ArrowLeft);
    tap(&mut app, &ctx, Key::Delete);
    let [na, nb, _] = boxes(&app);
    assert!(near(na, A) && near(nb, B), "moved: {na:?} {nb:?}");
    assert_eq!(steps(&app), before, "changed");
}

/// Text2 narrower and further right, taller, and Text3 further down and right: boxes that
/// line up and size differently.
const B2: [f32; 4] = [460.0, 150.0, 560.0, 180.0];
const C2: [f32; 4] = [440.0, 260.0, 584.0, 282.0];

/// [`three_fields`] with Text2 at [`B2`] and Text3 at [`C2`], the fields in `order` (of
/// 0, 1, 2) selected, the last framed with handles.
fn placed_fields(ctx: &egui::Context, order: &[usize]) -> (App, [(u32, u16); 3]) {
    let (mut app, ids) = three_fields(ctx);
    let [_, b, c] = ids;
    let place = |p: &mut limarepdf_core::Pdf| {
        p.move_form_field(0, b, B2)?;
        p.move_form_field(0, c, C2)
    };
    assert!(app.tabs[0].edit(ctx, place));
    for (i, &f) in order.iter().enumerate() {
        click_page(&mut app, ctx, mid([A, B2, C2][f]), i > 0);
    }
    assert_eq!(fields(&app).map(|f| f.1.len()), Some(order.len()));
    (app, ids)
}

/// Fields line up and space out as objects do, each an undo step, staying selected: Align
/// left puts them at the leftmost's edge; Distribute down evens their gaps, the top and
/// bottom ones staying; one alone lines up by the page.
#[test]
fn fields_line_up_and_space_out_with_one_undo_each() {
    let ctx = new_ctx();
    let (mut app, _) = placed_fields(&ctx, &[0, 1, 2]);
    let before = steps(&app);
    run(&mut app, &ctx, Act::Align(Align::Left));
    let [na, nb, nc] = boxes(&app);
    assert!(near(na, A), "Text1 moved: {na:?}");
    assert!(near(nb, [430.0, 150.0, 530.0, 180.0]), "Text2: {nb:?}");
    assert!(near(nc, [430.0, 260.0, 574.0, 282.0]), "Text3: {nc:?}");
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(fields(&app).map(|f| f.1.len()), Some(3), "let go");

    // From 100 down to 282, 74 of it the fields: two gaps of 54.
    run(&mut app, &ctx, Act::Distribute(Axis::Down));
    let [na, nb, nc] = boxes(&app);
    assert!(near(nb, [430.0, 176.0, 530.0, 206.0]), "Text2: {nb:?}");
    let outer = near(na, A) && near(nc, [430.0, 260.0, 574.0, 282.0]);
    assert!(outer, "the outer two moved: {na:?} {nc:?}");
    assert_eq!(steps(&app), before + 2, "one undo step");
    run(&mut app, &ctx, Act::Undo);
    let nb = boxes(&app)[1];
    assert!(near(nb, [430.0, 150.0, 530.0, 180.0]), "not undone: {nb:?}");

    // One alone, by the page.
    click_page(&mut app, &ctx, mid(A), false);
    run(&mut app, &ctx, Act::Align(Align::Top));
    let na = boxes(&app)[0];
    assert!(near(na, [430.0, 0.0, 574.0, 22.0]), "Text1: {na:?}");
}

/// Same width, Same height and Same size give the fields selected the size of the one
/// framed with handles, each keeping its top left corner, one undo step each; a right-click
/// on another of them makes that one the model.
#[test]
fn same_size_matches_the_field_with_handles() {
    let ctx = new_ctx();
    // Text2, 100 by 30, framed.
    let (mut app, [a, _, _]) = placed_fields(&ctx, &[0, 2, 1]);
    let before = steps(&app);
    run(&mut app, &ctx, Act::SameSize(Extent::Width));
    let [na, nb, nc] = boxes(&app);
    assert!(near(na, [430.0, 100.0, 530.0, 122.0]), "Text1: {na:?}");
    assert!(near(nc, [440.0, 260.0, 540.0, 282.0]), "Text3: {nc:?}");
    assert!(near(nb, B2), "the model changed: {nb:?}");
    assert_eq!(steps(&app), before + 1, "one undo step");
    run(&mut app, &ctx, Act::Undo);

    run(&mut app, &ctx, Act::SameSize(Extent::Height));
    let [na, _, nc] = boxes(&app);
    assert!(near(na, [430.0, 100.0, 574.0, 130.0]), "Text1: {na:?}");
    assert!(near(nc, [440.0, 260.0, 584.0, 290.0]), "Text3: {nc:?}");
    run(&mut app, &ctx, Act::Undo);

    run(&mut app, &ctx, Act::SameSize(Extent::Both));
    let [na, _, nc] = boxes(&app);
    assert!(near(na, [430.0, 100.0, 530.0, 130.0]), "Text1: {na:?}");
    assert!(near(nc, [440.0, 260.0, 540.0, 290.0]), "Text3: {nc:?}");
    assert_eq!(steps(&app), before + 1, "one undo step");
    run(&mut app, &ctx, Act::Undo);

    // Text1 right-clicked: the model, 144 wide.
    right_click(&mut app, &ctx, mid(A));
    assert_eq!(lead(&app), Some(a));
    run(&mut app, &ctx, Act::SameSize(Extent::Width));
    let nb = boxes(&app)[1];
    assert!(near(nb, [460.0, 150.0, 604.0, 180.0]), "Text2: {nb:?}");
}

/// Same width, height and size are for two or more form fields, and say so greyed: for
/// objects, for one field, and for nothing selected. A locked field among two greys every
/// arranging command, saying why; Distribute wants three fields.
#[test]
fn same_size_waits_for_two_fields_that_can_change() {
    let ctx = new_ctx();
    let (mut app, [_, b, _]) = three_fields(&ctx);
    let why = |app: &mut App, act| {
        let state = app.state(&ctx);
        let a = actions::get(act);
        ((a.enabled)(&state), actions::why_not(&state, a))
    };
    let width = Act::SameSize(Extent::Width);
    let left = Act::Align(Align::Left);
    let two = (false, "Select two or more form fields first.");
    assert_eq!(why(&mut app, width), two, "nothing selected");
    click_page(&mut app, &ctx, (340.0, 90.0), false);
    click_page(&mut app, &ctx, (350.0, 200.0), true);
    assert_eq!(held(&app).map(|h| h.1.len()), Some(2));
    assert_eq!(why(&mut app, width), two, "objects");
    assert!(why(&mut app, left).0, "objects don't align");
    click_page(&mut app, &ctx, mid(A), false);
    assert_eq!(why(&mut app, width), two, "one field");
    assert!(why(&mut app, left).0, "one field doesn't align");

    click_page(&mut app, &ctx, mid(B), true);
    for act in [width, Act::SameSize(Extent::Both), Act::Align(Align::Top)] {
        assert!(why(&mut app, act).0, "{act:?} greyed");
    }
    let three = (false, "Select three or more form fields first.");
    assert_eq!(why(&mut app, Act::Distribute(Axis::Down)), three);
    click_page(&mut app, &ctx, mid(C), true);
    assert!(why(&mut app, Act::Distribute(Axis::Down)).0, "three fields");

    let lock = |p: &mut limarepdf_core::Pdf| {
        let mut props = p.field_properties(b)?;
        props.locked = true;
        p.set_field_properties(b, &props)
    };
    assert!(app.tabs[0].edit(&ctx, lock));
    settle(&mut app, &ctx);
    assert_eq!(fields(&app).map(|f| f.1.len()), Some(3), "let go");
    let fixed = "Select form fields that aren't locked or signed first.";
    for act in [width, left, Act::Distribute(Axis::Across)] {
        assert_eq!(why(&mut app, act), (false, fixed), "{act:?}");
    }
    let before = boxes(&app);
    run(&mut app, &ctx, width);
    run(&mut app, &ctx, Act::Align(Align::Right));
    assert_eq!(boxes(&app), before, "changed");
}

/// The fields' right-click menu has Align objects, with the three sizes; so do the band's
/// Align objects menu and ☰ > Edit's, after a line, and the command search; the floating
/// bar keeps to its own few buttons.
#[test]
fn same_size_is_in_the_menus_and_the_search() {
    let ctx = new_ctx();
    let (mut app, [a, _, _]) = three_fields(&ctx);
    let groups = actions::context_items(&Selection::one_field(0, a));
    let sizes = [Extent::Width, Extent::Height, Extent::Both].map(Act::SameSize);
    let submenu = groups.iter().find(|g| g.contains(&Act::Align(Align::Left)));
    let submenu = submenu.expect("no Align objects in the fields' menu");
    assert!(sizes.iter().all(|s| submenu.contains(s)), "{submenu:?}");
    let order = crate::menu::order();
    assert!(sizes.iter().all(|s| order.contains(s)), "not in ☰ > Edit");
    let line = crate::menu::line_before(sizes[0]);
    assert!(line, "no line before Same width");

    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(B), true);
    click_named(&mut app, &ctx, "Align objects");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Same width", "Same height", "Same size", "Align left"] {
        assert!(super::align::listed(&tree, name), "no {name}");
    }
    super::align::click_item(&mut app, &ctx, "Same height");
    assert!(!egui::Popup::is_any_open(&ctx), "the menu stayed open");

    let sel = app.tabs[0].ed.selection.clone();
    let bar = actions::toolbar_items(&sel, &app.state(&ctx));
    let arranged = |a: &&&actions::Action| {
        matches!(a.act, Act::Align(_) | Act::Distribute(_) | Act::SameSize(_))
    };
    let on_bar = (bar.iter().flatten()).filter(arranged).count();
    assert_eq!(on_bar, 0, "on the bar");

    let found = |q| actions::palette_matches(q).first().map(|a| a.act);
    assert_eq!(found("same width"), Some(sizes[0]));
    assert_eq!(found("same height"), Some(sizes[1]));
    assert_eq!(found("same size"), Some(sizes[2]));
}

/// The window drawn with `events`, then settled.
fn send(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
    window(app, ctx, 1400.0, events);
    settle(app, ctx);
}

fn all_names(app: &App) -> Vec<String> {
    super::form_making::names(app)
}

/// A field copied with Ctrl+C puts its name on the system's clipboard; Ctrl+V pastes a
/// field of its own 10 points right of and below it, the next paste 10 more, each selected
/// and one undo step; in another document it goes where the field was.
#[test]
fn copied_fields_paste_ten_points_on_each_time() {
    let ctx = new_ctx();
    let (mut app, _) = three_fields(&ctx);
    click_page(&mut app, &ctx, mid(A), false);
    let said = super::copied_by(&mut app, &ctx, vec![egui::Event::Copy]);
    settle(&mut app, &ctx);
    assert_eq!(said, ["Text1"]);
    let before = steps(&app);
    send(&mut app, &ctx, vec![egui::Event::Paste("Text1".into())]);
    let (four, b) = widget(&app, "Text4");
    assert!(near(b, shifted(A, 10.0, 10.0)), "Text4: {b:?}");
    assert_eq!(fields(&app), Some((0, vec![four])), "not selected");
    assert_eq!(steps(&app), before + 1, "one undo step");
    run(&mut app, &ctx, Act::Paste);
    let (five, b) = widget(&app, "Text5");
    assert!(near(b, shifted(A, 20.0, 20.0)), "Text5: {b:?}");
    assert_eq!(fields(&app), Some((0, vec![five])));
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(all_names(&app).len(), 4, "not undone");

    // Another document: where it was, under its own name, free there.
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.active = 1;
    settle(&mut app, &ctx);
    run(&mut app, &ctx, Act::Paste);
    assert_eq!(all_names(&app), ["Text1"]);
    assert!(near(widget(&app, "Text1").1, A));
}

/// Fields cut with Ctrl+X go, in one undo step, their names on the clipboard; pasted, they
/// come back where they were, selected; a field locked among them can't be cut.
#[test]
fn cut_fields_paste_back_where_they_were() {
    let ctx = new_ctx();
    let (mut app, _) = three_fields(&ctx);
    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(B), true);
    let before = steps(&app);
    let said = super::copied_by(&mut app, &ctx, vec![egui::Event::Cut]);
    settle(&mut app, &ctx);
    assert_eq!(said, ["Text1\nText2"]);
    assert_eq!(all_names(&app), ["Text3"]);
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert_eq!(fields(&app), None);
    run(&mut app, &ctx, Act::Paste);
    let ((one, a), (two, b)) = (widget(&app, "Text1"), widget(&app, "Text2"));
    assert!(near(a, A) && near(b, B), "{a:?} {b:?}");
    assert_eq!(fields(&app), Some((0, vec![one, two])));

    let lock = |p: &mut limarepdf_core::Pdf| {
        let mut props = p.field_properties(two)?;
        props.locked = true;
        p.set_field_properties(two, &props)
    };
    assert!(app.tabs[0].edit(&ctx, lock));
    settle(&mut app, &ctx);
    let state = app.state(&ctx);
    let cut = actions::get(Act::Cut);
    assert!(!(cut.enabled)(&state), "a locked field cut");
    let fixed = "Select form fields that aren't locked or signed first.";
    assert_eq!(actions::why_not(&state, cut), fixed);
    assert!((actions::get(Act::Copy).enabled)(&state), "Copy greyed");
}

/// Ctrl+D puts a copy of each field selected 10 points right of and below it, in one undo
/// step, the copies selected, the clipboard left as it was; a locked field's copy isn't.
#[test]
fn duplicate_puts_a_copy_beside_each_field_selected() {
    let ctx = new_ctx();
    let (mut app, [a, ..]) = three_fields(&ctx);
    let lock = |p: &mut limarepdf_core::Pdf| {
        let mut props = p.field_properties(a)?;
        props.locked = true;
        p.set_field_properties(a, &props)
    };
    assert!(app.tabs[0].edit(&ctx, lock));
    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(B), true);
    let before = steps(&app);
    send(
        &mut app,
        &ctx,
        vec![key_with(Key::D, egui::Modifiers::COMMAND)],
    );
    let ((four, a4), (five, b5)) = (widget(&app, "Text4"), widget(&app, "Text5"));
    assert!(near(a4, shifted(A, 10.0, 10.0)), "Text4: {a4:?}");
    assert!(near(b5, shifted(B, 10.0, 10.0)), "Text5: {b5:?}");
    assert_eq!(fields(&app), Some((0, vec![four, five])), "not selected");
    assert_eq!(steps(&app), before + 1, "one undo step");
    assert!(app.copied_fields.is_none(), "put on the clipboard");
    assert!(app.tabs[0].pdf.field_changeable(four).is_ok(), "locked");
}

/// The fields' right-click menu starts with Cut, Copy, Paste and Duplicate, ☰ > Edit has
/// Duplicate after Paste, and the command search finds it; with nothing selected it says
/// to select fields, and Lock what it waits for. Copying pages lets go of fields copied,
/// and copying fields of pages copied: the clipboard holds one thing.
#[test]
fn duplicate_is_in_the_menus_and_the_clipboard_holds_one_thing() {
    let ctx = new_ctx();
    let (mut app, [a, ..]) = three_fields(&ctx);
    let groups = actions::context_items(&Selection::one_field(0, a));
    let clip = [Act::Cut, Act::Copy, Act::Paste, Act::Duplicate];
    assert_eq!(groups.first().map(|g| &g[..]), Some(&clip[..]));
    let order = crate::menu::order();
    let at = |a| order.iter().position(|&x| x == a);
    assert_eq!(at(Act::Duplicate), at(Act::Paste).map(|p| p + 1));
    let found = actions::palette_matches("duplicate");
    assert_eq!(found.first().map(|a| a.act), Some(Act::Duplicate));

    let state = app.state(&ctx);
    let why = |act| actions::why_not(&state, actions::get(act));
    assert_eq!(why(Act::Duplicate), "Select form fields first.");
    let fixed = "Select form fields that aren't locked or signed first.";
    assert_eq!(why(Act::LockField), fixed);

    click_page(&mut app, &ctx, mid(A), false);
    run(&mut app, &ctx, Act::Copy);
    assert!(app.copied_fields.is_some(), "not copied");
    app.tabs[0].ed.selection = Selection::Pages([1].into());
    run(&mut app, &ctx, Act::Copy);
    assert!(app.copied_pages.is_some() && app.copied_fields.is_none());
    click_page(&mut app, &ctx, mid(A), false);
    run(&mut app, &ctx, Act::Copy);
    assert!(app.copied_pages.is_none() && app.copied_fields.is_some());
}
