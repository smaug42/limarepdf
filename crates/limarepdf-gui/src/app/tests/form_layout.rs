//! #402: laying out a form's fields. Several fields selected, with Shift and a click or a
//! rectangle dragged round them with the arrow, moved, nudged and deleted together, each
//! an undo step; the last one clicked framed with handles; a locked field among them
//! keeping them all in place.

use super::align::drag_with;
use super::form_making::{near, right_click, run, steps, tap, text_field, widget};
use super::*;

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
