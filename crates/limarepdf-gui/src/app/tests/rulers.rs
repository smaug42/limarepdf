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
