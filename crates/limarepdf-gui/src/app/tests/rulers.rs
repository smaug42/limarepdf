//! Rulers, grid and guides (#242): lengths shown in the units chosen (at first the
//! region's), the inspector's places and sizes too, any unit typed taken.

use super::*;
use crate::units::Unit;
use limarepdf_core::render::{self, Bitmap, ImageFormat};
use limarepdf_core::ObjectKind;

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
