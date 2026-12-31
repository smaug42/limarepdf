//! #402: laying out a form's fields. Several fields selected, with Shift and a click or a
//! rectangle dragged round them with the arrow, moved, nudged and deleted together, each
//! an undo step; the last one clicked framed with handles; a locked field among them
//! keeping them all in place. Lined up, spaced out and given one size, by the menus. Cut,
//! copied and pasted, in the same document or another, and duplicated. Copied to other pages
//! as the same field or separate ones, as the window asks, and a copy made separate. What
//! several share changed in the inspector for all at once.

use super::align::drag_with;
use super::copy_objects::{screen_y, scroll_up};
use super::form_making::{near, right_click, run, steps, tap, text_field, widget};
use super::form_props::{choose, click_in, in_inspector, select, usable};
use super::form_settings::to_foot;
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

/// The band's Paste, the system answering with what LimarePDF gave its clipboard.
fn band_paste(app: &mut App, ctx: &egui::Context) {
    app.act(ctx, Act::Paste);
    assert!(app.paste_asked.is_some(), "the system wasn't asked");
    let paste = super::pasted_back(app);
    send(app, ctx, paste);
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
    band_paste(&mut app, &ctx);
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
    band_paste(&mut app, &ctx);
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
    band_paste(&mut app, &ctx);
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

/// A Cut refused keeps what was copied before: a field copied, then a locked one cut (by
/// the command itself, which the menus grey), the locked one stays, and the field copied
/// still pastes. Before, the refused Cut had let go of it.
#[test]
fn a_cut_refused_keeps_what_was_copied() {
    let ctx = new_ctx();
    let (mut app, [_, two, _]) = three_fields(&ctx);
    click_page(&mut app, &ctx, mid(A), false);
    super::copied_by(&mut app, &ctx, vec![egui::Event::Copy]);
    settle(&mut app, &ctx);
    let lock = |p: &mut limarepdf_core::Pdf| {
        let mut props = p.field_properties(two)?;
        props.locked = true;
        p.set_field_properties(two, &props)
    };
    assert!(app.tabs[0].edit(&ctx, lock));
    click_page(&mut app, &ctx, mid(B), false);
    assert_eq!(
        fields(&app),
        Some((0, vec![two])),
        "the locked field not selected"
    );
    run(&mut app, &ctx, Act::Cut);
    assert_eq!(all_names(&app).len(), 3, "the locked field cut");
    assert!(app.copied_fields.is_some(), "what was copied let go of");
    band_paste(&mut app, &ctx);
    assert_eq!(all_names(&app).len(), 4, "the field copied not pasted");
}

/// A field pasted out of sight, on a page that shows only in part, is brought into view,
/// as objects are.
#[test]
fn a_field_pasted_out_of_sight_is_scrolled_into_view() {
    let ctx = new_ctx();
    let (mut app, _) = three_fields(&ctx);
    click_page(&mut app, &ctx, mid(A), false);
    super::copied_by(&mut app, &ctx, vec![egui::Event::Copy]);
    // Zoomed in once copied: at twice the size Text1 is under the inspector.
    app.tabs[0].set_zoom(2.0);
    settle(&mut app, &ctx);
    app.tabs[0].go_to(1);
    let tree = settle(&mut app, &ctx);
    let top = screen_y(&tree, "Page 2", 0.0).expect("page 2 not shown");
    // Page 1's foot shown above page 2, Text1 far above it, still selected.
    scroll_up(&mut app, &ctx, "Page 2", 300.0);
    let tree = settle(&mut app, &ctx);
    let y = screen_y(&tree, "Page 1", A[1] + 10.0).expect("page 1 not shown");
    assert!(y < 0.0, "already in sight, at {y}");
    send(&mut app, &ctx, vec![egui::Event::Paste("Text1".into())]);
    let (_, b) = widget(&app, "Text4");
    assert!(near(b, shifted(A, 10.0, 10.0)), "Text4: {b:?}");
    let tree = settle(&mut app, &ctx);
    let y0 = screen_y(&tree, "Page 1", A[1] + 10.0).expect("page 1 not shown");
    let y1 = screen_y(&tree, "Page 1", A[3] + 10.0).unwrap();
    let shown = y0 >= top && y1 <= TEST_HEIGHT;
    assert!(
        shown,
        "out of sight at {y0}..{y1}, the pages shown from {top}"
    );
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
/// to select something on the page (fields or objects, #240), and Lock what it waits for.
/// Copying pages lets go of fields copied,
/// and copying fields of pages copied: the clipboard holds one thing.
#[test]
fn duplicate_is_in_the_menus_and_the_clipboard_holds_one_thing() {
    let ctx = new_ctx();
    let (mut app, [a, ..]) = three_fields(&ctx);
    let groups = actions::context_items(&Selection::one_field(0, a));
    let clip = [
        Act::Cut,
        Act::Copy,
        Act::Paste,
        Act::Duplicate,
        Act::CopyToPages,
    ];
    assert_eq!(groups.first().map(|g| &g[..]), Some(&clip[..]));
    let order = crate::menu::order();
    let at = |a| order.iter().position(|&x| x == a);
    assert_eq!(at(Act::Duplicate), at(Act::Paste).map(|p| p + 1));
    let found = actions::palette_matches("duplicate");
    assert_eq!(found.first().map(|a| a.act), Some(Act::Duplicate));

    let state = app.state(&ctx);
    let why = |act| actions::why_not(&state, actions::get(act));
    // Fields or objects (#240).
    assert_eq!(why(Act::Duplicate), "Select something on the page first.");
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

fn props_of(app: &App, id: (u32, u16)) -> limarepdf_core::FieldProperties {
    app.tabs[app.active].pdf.field_properties(id).unwrap()
}

/// Several fields selected, the inspector shows what they share, "Mixed" where they differ,
/// and changes it for them all at once, one undo step each (Q2 B): Read only, half ticked,
/// ticked for all; the font, mixed, chosen for the two text fields, the checkbox keeping
/// its own; the border, mixed, put on all, then off, and back with Undo. Locked ticked, all are
/// locked and the rest greyed, Locked still there to unlock them.
#[test]
fn several_fields_share_what_the_inspector_changes() {
    use limarepdf_core::{ButtonMark, FieldFont, NewField};
    let ctx = new_ctx();
    let (mut app, [a, b, _]) = three_fields(&ctx);
    let tick = [430.0, 260.0, 444.0, 274.0];
    let mut check = None;
    assert!(app.tabs[0].edit(&ctx, |p| {
        check = Some(p.add_form_field(0, NewField::Checkbox, tick, None)?);
        let mut props = p.field_properties(b)?;
        (props.look.font, props.read_only) = (FieldFont::Courier, true);
        p.set_field_properties(b, &props)
    }));
    let check = check.unwrap();
    let all = [a, b, check];
    let check_font = props_of(&app, check).look.font;
    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(B), true);
    click_page(&mut app, &ctx, mid(tick), true);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let s = app.tabs[0]
        .ed
        .shared_fields()
        .expect("nothing shared")
        .clone();
    assert_eq!((s.required, s.read_only), (Some(false), None));
    assert_eq!((s.font, s.mark), (None, Some(ButtonMark::Check)));
    for name in ["Required", "Read only", "Locked", "Font", "Mark", "Border"] {
        assert_eq!(usable(&tree, name), Some(true), "{name}");
    }

    let before = steps(&app);
    click_in(&mut app, &ctx, "Read only");
    assert_eq!(steps(&app), before + 1);
    assert!(all.iter().all(|&id| props_of(&app, id).read_only));
    choose(&mut app, &ctx, "Font", "Times");
    assert_eq!(steps(&app), before + 2);
    for id in [a, b] {
        assert_eq!(props_of(&app, id).look.font, FieldFont::Times);
    }
    assert_eq!(props_of(&app, check).look.font, check_font);
    // A new checkbox has a border, a text field none: mixed, a click gives all one.
    let border = |app: &App| all.map(|id| props_of(app, id).look.border_color.is_some());
    assert_eq!(border(&app), [false, false, true]);
    assert_eq!(app.tabs[0].ed.shared_fields().unwrap().border, None);
    click_in(&mut app, &ctx, "Border");
    assert_eq!(border(&app), [true; 3]);
    click_in(&mut app, &ctx, "Border");
    assert_eq!(border(&app), [false; 3]);
    run(&mut app, &ctx, Act::Undo);
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(border(&app), [false, false, true]);

    click_in(&mut app, &ctx, "Locked");
    assert!(all.iter().all(|&id| props_of(&app, id).locked));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Required"), Some(false));
    assert_eq!(usable(&tree, "Locked"), Some(true));
    click_in(&mut app, &ctx, "Locked");
    assert!(all.iter().all(|&id| !props_of(&app, id).locked));
}

/// Copy fields to other pages' window, open.
fn copying(app: &mut App) -> &mut dlg::CopyFields {
    match &mut app.dialog {
        Dialog::CopyFields(_, s) => s,
        _ => panic!("Copy fields to other pages isn't open"),
    }
}

/// Click the control called `label` in the open window, whatever it is, as a user does.
fn click_window(app: &mut App, ctx: &egui::Context, label: &str) {
    let size = egui::vec2(1000.0, 800.0);
    let frame = |app: &mut App, events| dialog_frame(app, ctx, size, 1.0, events);
    for _ in 0..3 {
        frame(app, vec![]);
    }
    let (r, _) = node(&frame(app, vec![]), label).unwrap_or_else(|| panic!("no {label}"));
    let p = r.center();
    frame(app, vec![egui::Event::PointerMoved(p)]);
    frame(app, vec![press(p, true)]);
    frame(app, vec![press(p, false)]);
}

/// [`three_fields`] in a document of three pages.
fn three_pages(ctx: &egui::Context) -> (App, [(u32, u16); 3]) {
    let (mut app, ids) = three_fields(ctx);
    let t = &mut app.tabs[app.active];
    assert!(t.edit(ctx, |p| p.insert_blank(2, 612.0, 792.0)));
    (app, ids)
}

/// The pages and boxes of the widgets of the field `name` in the tab in front.
fn copies_of(app: &App, name: &str) -> Vec<(usize, [f32; 4])> {
    let all = app.tabs[app.active].pdf.form_fields();
    let f = all
        .into_iter()
        .find(|f| f.name == name)
        .expect("no such field");
    f.widgets.iter().map(|w| (w.page, w.bbox)).collect()
}

fn pages_of(app: &App, name: &str) -> Vec<usize> {
    copies_of(app, name).into_iter().map(|(p, _)| p).collect()
}

/// Copy fields to other pages… asks which pages and how: all other pages and the same field
/// on each, at first. Copy puts each field selected on each other page where it is on its
/// own, one field with a widget on each, in one undo step. Selected, a copy shows in the
/// inspector where the field's copies are; Make this one separate makes it a field of its
/// own, in one step.
#[test]
fn copy_fields_to_other_pages_puts_the_same_field_on_each() {
    let ctx = new_ctx();
    let (mut app, [a, b, _]) = three_pages(&ctx);
    click_page(&mut app, &ctx, mid(A), false);
    click_page(&mut app, &ctx, mid(B), true);
    let before = steps(&app);
    run(&mut app, &ctx, Act::CopyToPages);
    let s = copying(&mut app);
    assert!(s.all && s.same && !s.signature);
    assert_eq!((s.page, s.ids.clone()), (0, vec![a, b]));
    assert_eq!(s.chosen(), Ok(vec![1, 2]));
    click(&mut app, &ctx, "Copy");
    assert!(matches!(app.dialog, Dialog::None), "still open");
    assert_eq!(steps(&app), before + 1);
    assert_eq!(app.tabs[0].pdf.form_fields().len(), 3);
    for (name, at) in [("Text1", A), ("Text2", B)] {
        let on = copies_of(&app, name);
        assert_eq!(pages_of(&app, name), [0, 1, 2], "{name}");
        assert!(on.iter().all(|w| near(w.1, at)), "{name}: {on:?}");
    }
    assert!(!app.settings.copy_fields_separate);

    let copy = app.tabs[0].pdf.form_fields()[0].widgets[1].id;
    select(&mut app, &ctx, 1, copy);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let says = |tree: &egui::accesskit::TreeUpdate, text: &str| {
        (tree.nodes.iter()).any(|(_, n)| n.value().is_some_and(|v| v == text))
    };
    assert!(says(&tree, "3, on pages 1, 2 and 3"), "no copies said");
    let one = "One field on each page: what is filled in one shows in all.";
    assert!(says(&tree, one), "not said they are one");
    let before = steps(&app);
    // Below a text field's format, calculation and check (#232's stage 3).
    to_foot(&mut app, &ctx);
    click_in(&mut app, &ctx, "Make this one separate");
    assert_eq!(steps(&app), before + 1);
    assert_eq!(pages_of(&app, "Text1"), [0, 2]);
    assert_eq!(pages_of(&app, "Text4"), [1]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(in_inspector(&tree, "Make this one separate").is_none());
    assert!(!says(&tree, one), "still said to be one");
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(pages_of(&app, "Text1"), [0, 1, 2]);
}

/// Separate fields chosen, the copies are fields of their own named on, and the choice is
/// the first one the next time. Pages typed that can't be used are said, the window staying
/// open: the fields' own page alone, a page that isn't there. With a signature field among
/// those selected, the same field can't be chosen, and why is said.
#[test]
fn copy_fields_to_other_pages_remembers_separate_and_says_why_not() {
    let ctx = new_ctx();
    let (mut app, _) = three_pages(&ctx);
    click_page(&mut app, &ctx, mid(A), false);
    run(&mut app, &ctx, Act::CopyToPages);
    let s = copying(&mut app);
    (s.all, s.pages) = (false, "1".into());
    click(&mut app, &ctx, "Copy");
    let own = "Choose pages other than page 1, where the fields are.";
    assert_eq!(copying(&mut app).error.as_deref(), Some(own));
    copying(&mut app).pages = "7".into();
    click(&mut app, &ctx, "Copy");
    assert!(copying(&mut app).error.is_some(), "page 7 taken");
    copying(&mut app).pages = "3".into();
    click_window(&mut app, &ctx, "Separate fields, each filled in on its own");
    assert!(!copying(&mut app).same);
    click(&mut app, &ctx, "Copy");
    assert!(matches!(app.dialog, Dialog::None), "still open");
    assert_eq!(pages_of(&app, "Text1"), [0]);
    assert_eq!(copies_of(&app, "Text4")[0].0, 2);
    assert!(app.settings.copy_fields_separate);
    click_page(&mut app, &ctx, mid(A), false);
    run(&mut app, &ctx, Act::CopyToPages);
    assert!(!copying(&mut app).same, "not remembered");
    click(&mut app, &ctx, "Cancel");

    // A signature field: separate only, saying why; the choice left as it was.
    app.settings.copy_fields_separate = false;
    let mut sig = None;
    assert!(app.tabs[0].edit(&ctx, |p| {
        let at = [430.0, 300.0, 574.0, 340.0];
        sig = Some(p.add_form_field(0, limarepdf_core::NewField::Signature, at, None)?);
        Ok(())
    }));
    select(&mut app, &ctx, 0, sig.unwrap());
    run(&mut app, &ctx, Act::CopyToPages);
    let s = copying(&mut app);
    assert!(s.signature && !s.same && !s.same_field());
    let tree = dialog_frame(&mut app, &ctx, egui::vec2(1000.0, 800.0), 1.0, vec![]);
    let same = (tree.nodes.iter()).find(|(_, n)| n.label() == Some("The same field on each page"));
    let greyed = same.expect("no same field").1.is_disabled();
    assert!(greyed, "the same field can be chosen");
    let why = limarepdf_core::SIGNATURE_COPIES;
    let said = (tree.nodes.iter()).any(|(_, n)| n.value() == Some(why));
    assert!(said, "why not unsaid");
    click(&mut app, &ctx, "Copy");
    assert_eq!(pages_of(&app, "Signature2"), [1]);
    assert_eq!(pages_of(&app, "Signature3"), [2]);
    assert!(!app.settings.copy_fields_separate, "the choice changed");
}

/// Copy fields to other pages is in the fields' right-click menu, ☰ > Forms and sign and the
/// search; it waits for form fields, then in a document of one page says so.
#[test]
fn copy_fields_to_other_pages_is_in_the_menus_and_waits_for_another_page() {
    let ctx = new_ctx();
    let (mut app, [a, ..]) = three_fields(&ctx);
    let groups = actions::context_items(&Selection::one_field(0, a));
    assert!(groups[0].contains(&Act::CopyToPages));
    let order = crate::menu::order();
    let at = |a| order.iter().position(|&x| x == a);
    assert_eq!(at(Act::FormFieldsView), at(Act::CopyToPages).map(|p| p + 1));
    let found = actions::palette_matches("copy fields");
    assert_eq!(found.first().map(|a| a.act), Some(Act::CopyToPages));

    let why = |app: &mut App| {
        let state = app.state(&ctx);
        actions::why_not(&state, actions::get(Act::CopyToPages))
    };
    assert_eq!(why(&mut app), "Select form fields first.");
    assert!(app.tabs[0].edit(&ctx, |p| p.delete_pages(&[1])));
    assert_eq!(why(&mut app), "This document has only one page.");
    click_page(&mut app, &ctx, mid(A), false);
    assert_eq!(why(&mut app), "This document has only one page.");
}
