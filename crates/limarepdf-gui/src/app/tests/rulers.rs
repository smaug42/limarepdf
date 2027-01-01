//! Rulers, grid and guides (#242): lengths shown in the units chosen (at first the
//! region's), the inspector's places and sizes too, any unit typed taken.

use super::*;
use crate::units::Unit;
use limarepdf_core::render::{self, Bitmap, ImageFormat};
use limarepdf_core::{Guide, ObjectKind, ShapeLook};

/// The picture's box (page points, y down).
const PHOTO: [f32; 4] = [100.0, 100.0, 300.0, 250.0];

/// A tab of a Letter page with a green picture at [`PHOTO`], with the arrow, and the
/// picture's place among the page's objects.
fn picture_tab() -> (egui::Context, App, usize) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let green = Bitmap {
        width: 2,
        height: 2,
        rgba: [0, 160, 0, 255].repeat(4),
    };
    let png = render::encode(&green, ImageFormat::Png, 72.0).unwrap();
    pdf.add_image(0, PHOTO, &png).unwrap();
    let objs = pdf.page_objects(0).unwrap();
    let picture = objs
        .iter()
        .position(|o| o.kind == ObjectKind::Image)
        .unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    settle(&mut app, &ctx);
    (ctx, app, picture)
}

/// The box of object `id` on the first page, as shown.
fn box_of(app: &App, id: usize) -> [f32; 4] {
    app.tabs[0].pdf.page_objects(0).unwrap()[id].bbox
}

/// What the box called `name` shows.
fn shown_in(app: &mut App, ctx: &egui::Context, name: &str) -> String {
    let tree = settled_at(app, ctx, 1400.0);
    let (_, n) = (tree.nodes.iter())
        .find(|(_, n)| n.label() == Some(name) && n.value().is_some())
        .unwrap_or_else(|| panic!("no {name}"));
    n.value().unwrap_or_default().to_string()
}

/// `text` typed over what the box called `name` shows, and Enter.
fn type_into(app: &mut App, ctx: &egui::Context, name: &str, text: &str) {
    click_named(app, ctx, name);
    let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
    window(app, ctx, 1400.0, vec![key_with(Key::A, ctrl)]);
    window(app, ctx, 1400.0, vec![egui::Event::Text(text.into())]);
    window(app, ctx, 1400.0, vec![key_with(Key::Enter, none)]);
    settle(app, ctx);
}

/// #242: the inspector's X, Y, Width and Height show the picture's place and size in the
/// units chosen; a number typed is in them, one with another unit's name in that. Chosen
/// in the Settings window or a menu, the units are kept.
#[test]
fn places_and_sizes_are_shown_and_typed_in_the_units_chosen() {
    let (ctx, mut app, picture) = picture_tab();
    select(&mut app, &ctx, &[picture]);
    app.open_inspector();
    settle(&mut app, &ctx);
    // Tests measure in points unless units are chosen.
    assert_eq!(app.units(), Unit::Pt);
    if node(&settled_at(&mut app, &ctx, 1400.0), "X").is_none() {
        click_named(&mut app, &ctx, "Position and size");
    }
    assert_eq!(shown_in(&mut app, &ctx, "X"), "100 pt");
    app.act(&ctx, Act::Units(Unit::Mm));
    assert_eq!(app.settings.units, Some(Unit::Mm));
    assert_eq!(shown_in(&mut app, &ctx, "X"), "35.28 mm");
    assert_eq!(shown_in(&mut app, &ctx, "Width"), "70.56 mm");
    type_into(&mut app, &ctx, "X", "1 in");
    let b = box_of(&app, picture);
    assert!((b[0] - 72.0).abs() < 0.05, "{b:?}");
    type_into(&mut app, &ctx, "Width", "50");
    let b = box_of(&app, picture);
    assert!((b[2] - b[0] - 141.73).abs() < 0.05, "{b:?}");
    app.act(&ctx, Act::Units(Unit::In));
    assert_eq!(shown_in(&mut app, &ctx, "X"), "1 in");
}

/// X, Y, Width and Height clicked into one after the other and the last left with Enter,
/// nothing typed, change nothing: in inches they show 1.39 in for 100 points, and taking
/// that back moved the picture, an undo step and unsaved changes for a click.
#[test]
fn boxes_clicked_into_and_left_change_nothing() {
    let (ctx, mut app, picture) = picture_tab();
    select(&mut app, &ctx, &[picture]);
    app.open_inspector();
    settle(&mut app, &ctx);
    if node(&settled_at(&mut app, &ctx, 1400.0), "X").is_none() {
        click_named(&mut app, &ctx, "Position and size");
    }
    app.act(&ctx, Act::Units(Unit::In));
    assert_eq!(shown_in(&mut app, &ctx, "X"), "1.39 in");
    let (was, steps) = (box_of(&app, picture), app.tabs[0].history().1);
    for name in ["X", "Y", "Width", "Height"] {
        click_named(&mut app, &ctx, name);
        settle(&mut app, &ctx);
    }
    let enter = key_with(Key::Enter, egui::Modifiers::NONE);
    window(&mut app, &ctx, 1400.0, vec![enter]);
    settle(&mut app, &ctx);
    assert_eq!(box_of(&app, picture), was, "moved");
    assert_eq!(app.tabs[0].history().1, steps, "an undo step");
    assert!(!app.tabs[0].dirty, "unsaved changes");
}

fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(&b).all(|(p, q)| (p - q).abs() < 0.3)
}

/// #242, Q2 A: View's Grid shows graph paper over the pages, never in the document. With
/// Snap to grid (its menu's, and Align objects'), a picture moved lines up with the
/// nearest of the lines that show, every 18 points at first in points; not with Alt, nor
/// while the grid is hidden. Snap to objects is off here, so only the grid snaps.
#[test]
fn a_picture_moved_snaps_to_the_grid_while_it_shows() {
    let (ctx, mut app, picture) = picture_tab();
    app.settings.snap = false;
    let bytes = app.tabs[0].pdf.clone().to_bytes().unwrap();
    click_named(&mut app, &ctx, "View");
    super::paragraphs::click_band_at(&mut app, &ctx, "Grid", 1400.0);
    assert!(app.settings.grid && !app.settings.snap_grid);
    // Shown, the grid is nothing in the document and no change to undo.
    assert_eq!(app.tabs[0].pdf.clone().to_bytes().unwrap(), bytes);
    assert!(!app.tabs[0].dirty);
    // Snap to grid on: moved 5 across and 3 down, the right edge meets 306 and the bottom 252.
    app.act(&ctx, Act::ToggleSnapGrid);
    assert!(app.settings.snap_grid);
    let none = egui::Modifiers::NONE;
    super::align::drag_with(&mut app, &ctx, (200.0, 175.0), (205.0, 178.0), none);
    let b = box_of(&app, picture);
    assert!(near(b, [106.0, 102.0, 306.0, 252.0]), "{b:?}");
    app.act(&ctx, Act::Undo);
    settle(&mut app, &ctx);
    // With Alt, where it is dragged.
    let alt = egui::Modifiers::ALT;
    super::align::drag_with(&mut app, &ctx, (200.0, 175.0), (205.0, 178.0), alt);
    assert!(near(box_of(&app, picture), [105.0, 103.0, 305.0, 253.0]));
    app.act(&ctx, Act::Undo);
    // The grid hidden: no snapping, though Snap to grid is on.
    app.act(&ctx, Act::ToggleGrid);
    settle(&mut app, &ctx);
    super::align::drag_with(&mut app, &ctx, (200.0, 175.0), (205.0, 178.0), none);
    assert!(near(box_of(&app, picture), [105.0, 103.0, 305.0, 253.0]));
}

/// A right-click at `p` on the screen.
fn right_click(app: &mut App, ctx: &egui::Context, p: egui::Pos2) {
    let button = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    let right = vec![egui::Event::PointerMoved(p), button(true), button(false)];
    window(app, ctx, 1400.0, right);
    settle(app, ctx);
}

/// #242: View's Rulers (in its Rulers and grid group, also in ☰ > View > Rulers and grid
/// and the command search) shows rulers along the top and left of the pages, which move
/// over for them; the setting is kept. A right-click on a ruler offers the units and Hide
/// rulers.
#[test]
fn rulers_are_shown_from_view_and_offer_the_units() {
    let (ctx, mut app, _) = picture_tab();
    click_named(&mut app, &ctx, "View");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "Top ruler").is_none(), "shown at first");
    let (page, _) = node(&tree, "Page 1").expect("the page");
    super::paragraphs::click_band_at(&mut app, &ctx, "Rulers", 1400.0);
    assert!(app.settings.rulers, "not shown");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let (top, _) = node(&tree, "Top ruler").expect("the top ruler");
    let (left, _) = node(&tree, "Left ruler").expect("the left ruler");
    let (moved, _) = node(&tree, "Page 1").expect("the page");
    assert!(top.bottom() <= moved.top() && left.right() <= moved.left());
    let down = moved.top() - page.top();
    assert!(
        (down - crate::rulers::THICK).abs() < 1.0,
        "{page:?} to {moved:?}"
    );
    let title = actions::spoken_title(actions::get(Act::ToggleRulers));
    assert_eq!(title, "Rulers and grid: Rulers");

    // A right-click on the top ruler: the units, then Hide rulers.
    right_click(&mut app, &ctx, top.center());
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for item in ["Inches", "Millimetres", "Points"] {
        assert!(node(&tree, item).is_some(), "no {item}");
    }
    click_named(&mut app, &ctx, "Millimetres");
    settle(&mut app, &ctx);
    assert_eq!(app.settings.units, Some(Unit::Mm));
    // So on the left one; Rulers there hides them.
    right_click(&mut app, &ctx, left.center());
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let menu_rulers = (tree.nodes.iter())
        .filter(|(_, n)| n.label() == Some("Rulers"))
        .filter_map(|(_, n)| n.bounds())
        .max_by(|a, b| a.y0.total_cmp(&b.y0))
        .expect("Rulers in the menu");
    let at = egui::pos2(
        (menu_rulers.x0 + menu_rulers.x1) as f32 / 2.0,
        (menu_rulers.y0 + menu_rulers.y1) as f32 / 2.0,
    );
    window(&mut app, &ctx, 1400.0, vec![egui::Event::PointerMoved(at)]);
    window(&mut app, &ctx, 1400.0, vec![super::press(at, true)]);
    window(&mut app, &ctx, 1400.0, vec![super::press(at, false)]);
    settle(&mut app, &ctx);
    assert!(!app.settings.rulers, "still shown");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "Top ruler").is_none());
}

fn up(at: f32) -> Guide {
    Guide { upright: true, at }
}

fn level(at: f32) -> Guide {
    Guide { upright: false, at }
}

/// The first page's guides, each to a tenth of a point.
fn guides_of(app: &App) -> Vec<Guide> {
    let tenth = |g: Guide| Guide {
        at: (g.at * 10.0).round() / 10.0,
        ..g
    };
    app.tabs[0].guides(0).into_iter().map(tenth).collect()
}

/// A drag on the screen from `a` to `b` with `keys` held, let go there.
fn drag_screen(
    app: &mut App,
    ctx: &egui::Context,
    (a, b): (egui::Pos2, egui::Pos2),
    keys: egui::Modifiers,
) {
    window_held(app, ctx, vec![egui::Event::PointerMoved(a)], keys);
    window_held(app, ctx, vec![press(a, true)], keys);
    for i in 1..=4 {
        let p = a + (b - a) * (i as f32 / 4.0);
        window_held(app, ctx, vec![egui::Event::PointerMoved(p)], keys);
    }
    window_held(app, ctx, vec![press(b, false)], keys);
    window_held(app, ctx, vec![], egui::Modifiers::NONE);
    settle(app, ctx);
}

/// [`picture_tab`] with the rulers shown: where page points are on the screen.
fn with_rulers() -> (egui::Context, App, usize, impl Fn(f32, f32) -> egui::Pos2) {
    let (ctx, mut app, picture) = picture_tab();
    app.act(&ctx, Act::ToggleRulers);
    settle(&mut app, &ctx);
    let (min, k) = page_on_screen(&mut app, &ctx);
    (ctx, app, picture, move |x, y| min + egui::vec2(x, y) * k)
}

/// A ruler of the window's, by name.
fn ruler(app: &mut App, ctx: &egui::Context, name: &str) -> egui::Rect {
    let tree = settled_at(app, ctx, 1400.0);
    node(&tree, name).unwrap_or_else(|| panic!("no {name}")).0
}

/// #242, Q1 A: a guide dragged from the top ruler is level, from the left one upright, put
/// on the page under the pointer where it is let go; each one undo step, the document
/// changed, and saved with it. Let go off the pages, nothing is added.
#[test]
fn a_guide_dragged_from_a_ruler_goes_on_the_page_under_the_pointer() {
    let (ctx, mut app, _, at) = with_rulers();
    let none = egui::Modifiers::NONE;
    let top = ruler(&mut app, &ctx, "Top ruler");
    let from = egui::pos2(at(450.0, 0.0).x, top.center().y);
    drag_screen(&mut app, &ctx, (from, at(450.0, 300.0)), none);
    assert_eq!(guides_of(&app), [level(300.0)]);
    assert!(app.tabs[0].dirty);
    let left = ruler(&mut app, &ctx, "Left ruler");
    let from = egui::pos2(left.center().x, at(0.0, 320.0).y);
    drag_screen(&mut app, &ctx, (from, at(500.0, 320.0)), none);
    assert_eq!(guides_of(&app), [up(500.0), level(300.0)]);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "Upright guide").is_some() && node(&tree, "Level guide").is_some());
    // One undo step each.
    app.act(&ctx, Act::Undo);
    settle(&mut app, &ctx);
    assert_eq!(guides_of(&app), [level(300.0)]);
    app.act(&ctx, Act::Redo);
    settle(&mut app, &ctx);
    // Saved, and there when opened again.
    let bytes = app.tabs[0].pdf.clone().to_bytes().unwrap();
    let again = Pdf::from_bytes(&bytes, None).unwrap();
    assert_eq!(again.guides(0).unwrap().len(), 2);
    // Let go on the ruler again, or past the page, nothing.
    drag_screen(&mut app, &ctx, (from, left.center()), none);
    let past = egui::pos2(at(700.0, 0.0).x, at(0.0, 320.0).y);
    drag_screen(&mut app, &ctx, (from, past), none);
    assert_eq!(guides_of(&app).len(), 2);
}

/// #242: a guide is moved by dragging it, one undo step, and removed by letting it go off
/// its page or on a ruler, or by its right-click menu's Remove guide, which also has Clear
/// guides on this page and Clear all guides; the commands too.
#[test]
fn a_guide_is_moved_and_removed() {
    let (ctx, mut app, _, at) = with_rulers();
    let none = egui::Modifiers::NONE;
    let t = &mut app.tabs[0];
    t.set_guides(&ctx, 0, vec![up(400.0), level(340.0)]);
    settle(&mut app, &ctx);
    drag_screen(&mut app, &ctx, (at(400.0, 300.0), at(450.0, 300.0)), none);
    assert_eq!(guides_of(&app), [up(450.0), level(340.0)]);
    app.act(&ctx, Act::Undo);
    settle(&mut app, &ctx);
    assert_eq!(guides_of(&app), [up(400.0), level(340.0)]);
    // Onto the left ruler: removed.
    let left = ruler(&mut app, &ctx, "Left ruler");
    let onto = egui::pos2(left.center().x, at(0.0, 300.0).y);
    drag_screen(&mut app, &ctx, (at(400.0, 300.0), onto), none);
    assert_eq!(guides_of(&app), [level(340.0)]);
    // The level one by its menu.
    right_click(&mut app, &ctx, at(450.0, 340.0));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for item in ["Clear guides on this page", "Clear all guides"] {
        let named = |(_, n): &(_, egui::accesskit::Node)| n.label().map(str::trim) == Some(item);
        assert!(tree.nodes.iter().any(named), "no {item}");
    }
    click_named(&mut app, &ctx, "Remove guide");
    settle(&mut app, &ctx);
    assert!(guides_of(&app).is_empty());
    // The commands.
    let on = |app: &App, a: Act| (actions::get(a).enabled)(&app.state(&ctx));
    assert!(!on(&app, Act::ClearGuides) && !on(&app, Act::ClearPageGuides));
    let t = &mut app.tabs[0];
    t.set_guides(&ctx, 0, vec![up(100.0)]);
    assert!(on(&app, Act::ClearGuides) && on(&app, Act::ClearPageGuides));
    app.act(&ctx, Act::ClearPageGuides);
    assert!(guides_of(&app).is_empty());
    app.tabs[0].set_guides(&ctx, 0, vec![up(100.0)]);
    app.act(&ctx, Act::ClearGuides);
    assert!(guides_of(&app).is_empty());
    app.act(&ctx, Act::Undo);
    assert_eq!(guides_of(&app), [up(100.0)]);
}

/// #242: a picture moved snaps to a guide while guides show, the nearest line winning; not
/// with Alt, nor while they are hidden, when they aren't drawn either. Snap to objects is
/// off here, so only the guide snaps.
#[test]
fn a_picture_moved_snaps_to_a_guide_while_guides_show() {
    let (ctx, mut app, picture) = picture_tab();
    app.settings.snap = false;
    app.tabs[0].set_guides(&ctx, 0, vec![up(306.0)]);
    settle(&mut app, &ctx);
    let none = egui::Modifiers::NONE;
    super::align::drag_with(&mut app, &ctx, (200.0, 175.0), (205.0, 178.0), none);
    let b = box_of(&app, picture);
    assert!(near(b, [106.0, 103.0, 306.0, 253.0]), "{b:?}");
    app.act(&ctx, Act::Undo);
    let alt = egui::Modifiers::ALT;
    super::align::drag_with(&mut app, &ctx, (200.0, 175.0), (205.0, 178.0), alt);
    assert!(near(box_of(&app, picture), [105.0, 103.0, 305.0, 253.0]));
    app.act(&ctx, Act::Undo);
    app.act(&ctx, Act::ToggleGuides);
    assert!(!app.settings.guides);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "Upright guide").is_none());
    super::align::drag_with(&mut app, &ctx, (200.0, 175.0), (205.0, 178.0), none);
    assert!(near(box_of(&app, picture), [105.0, 103.0, 305.0, 253.0]));
}

/// #242: a press on a guide moves it, not the picture under it; on the selected picture's
/// handle, which lies on a guide, the handle comes first. A guide dragged from a ruler while
/// guides are hidden shows them.
#[test]
fn handles_come_before_guides_and_guides_before_objects() {
    let (ctx, mut app, picture, at) = with_rulers();
    app.settings.snap = false;
    let none = egui::Modifiers::NONE;
    app.tabs[0].set_guides(&ctx, 0, vec![up(200.0), up(300.0)]);
    settle(&mut app, &ctx);
    // Across the picture: the guide moves, the picture stays.
    drag_screen(&mut app, &ctx, (at(200.0, 175.0), at(220.0, 175.0)), none);
    assert_eq!(guides_of(&app), [up(220.0), up(300.0)]);
    assert_eq!(box_of(&app, picture), PHOTO);
    // Selected, its right handle on the guide at 300 resizes it.
    select(&mut app, &ctx, &[picture]);
    drag_screen(&mut app, &ctx, (at(300.0, 175.0), at(320.0, 175.0)), none);
    let b = box_of(&app, picture);
    assert!((b[2] - 320.0).abs() < 0.5, "{b:?}");
    assert_eq!(guides_of(&app), [up(220.0), up(300.0)]);
    // Hidden, a guide dragged from the top ruler shows them.
    app.act(&ctx, Act::ToggleGuides);
    settle(&mut app, &ctx);
    let top = ruler(&mut app, &ctx, "Top ruler");
    let from = egui::pos2(at(450.0, 0.0).x, top.center().y);
    drag_screen(&mut app, &ctx, (from, at(450.0, 300.0)), none);
    assert!(app.settings.guides);
    assert_eq!(guides_of(&app).len(), 3);
}

/// #242, #535: a guide through the selected picture's turn handle leaves a press there to
/// the handle, which turns the picture; one through a selected triangle's corner, its box's
/// corner too, to the corner's handle, which moves the corner alone.
#[test]
fn turn_handles_and_points_come_before_guides() {
    let (ctx, mut app, picture, at) = with_rulers();
    app.settings.snap = false;
    let none = egui::Modifiers::NONE;
    app.tabs[0].set_guides(&ctx, 0, vec![up(200.0), up(450.0)]);
    select(&mut app, &ctx, &[picture]);
    // The turn handle, 22 pixels above the picture's top middle, dragged round to its right.
    let (_, k) = page_on_screen(&mut app, &ctx);
    let knob = at(200.0, PHOTO[1] - 22.0 / k);
    drag_screen(&mut app, &ctx, (knob, at(300.0, 175.0)), none);
    let turn = app.tabs[0].pdf.page_objects(0).unwrap()[picture].turn;
    assert!(turn.abs() > 45.0, "{turn}");
    assert_eq!(guides_of(&app), [up(200.0), up(450.0)]);
    // The triangle, selected, its top right corner on the guide at 450.
    let tri = [(350.0, 400.0), (450.0, 400.0), (400.0, 500.0)];
    let (ctx, mut app, id) = super::turned_comments::comment_tab(|pdf| {
        let (red, look) = (Some([1.0, 0.0, 0.0]), ShapeLook::default());
        (pdf.add_polygon(0, &tri, true, red, &look, "Tester")).unwrap()
    });
    app.settings.snap = false;
    app.tabs[0].set_guides(&ctx, 0, vec![up(450.0)]);
    settle(&mut app, &ctx);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    drag_screen(&mut app, &ctx, (at(450.0, 400.0), at(500.0, 370.0)), none);
    let annots = app.tabs[0].pdf.page_annotations(0).unwrap();
    let pts = annots.iter().find(|a| a.id == id).unwrap().paths[0].clone();
    let moved = [tri[0], (500.0, 370.0), tri[2]];
    let near = |(a, b): (&(f32, f32), &(f32, f32))| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 0.5;
    let (guides, alone) = (guides_of(&app), pts.iter().zip(&moved).all(near));
    assert!(pts.len() == 3 && alone, "{pts:?} {guides:?}");
    assert_eq!(guides, [up(450.0)]);
}

/// #242: a signed document keeps its guides only while it is open, its pages left as they
/// were signed.
#[test]
fn a_signed_documents_guides_are_kept_only_while_it_is_open() {
    let (ctx, mut app, _, at) = with_rulers();
    app.tabs[0].signed = true;
    let bytes = app.tabs[0].pdf.clone().to_bytes().unwrap();
    let top = ruler(&mut app, &ctx, "Top ruler");
    let from = egui::pos2(at(450.0, 0.0).x, top.center().y);
    let none = egui::Modifiers::NONE;
    drag_screen(&mut app, &ctx, (from, at(450.0, 300.0)), none);
    assert_eq!(guides_of(&app), [level(300.0)]);
    assert_eq!(app.tabs[0].pdf.clone().to_bytes().unwrap(), bytes);
    assert!(app.tabs[0].pdf.guides(0).unwrap().is_empty());
    app.act(&ctx, Act::ClearGuides);
    assert!(guides_of(&app).is_empty());
}
