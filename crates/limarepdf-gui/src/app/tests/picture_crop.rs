//! Crop a picture (#239), as Word crops one: Crop image (on the picture's floating bar and
//! right-click menu, in ☰ > Edit and the command search) shows the picture whole with what
//! its crop leaves out dimmed, the button pressed and the status bar saying how to finish.
//! The crop's handles crop it, along its own sides when it is turned; a drag on it moves it
//! under its crop; each drag is one undo step. Esc, Enter, a click away, a click beside the
//! pages, Crop image again, another tool or another selection end it. A cropped picture
//! replaced gives the new one the part that showed.

use super::align::drag_with;
use super::*;
use egui::accesskit::{Role, Toggled};
use limarepdf_core::render::{self, Bitmap, ImageFormat};
use limarepdf_core::{frame, ObjectKind, PathStyle, Shape};

/// The picture's own box (page points, y down): 200 by 100 about (300, 350).
const OWN: [f32; 4] = [200.0, 300.0, 400.0, 400.0];
/// The grey box beside it.
const BESIDE: [f32; 4] = [450.0, 300.0, 550.0, 400.0];

const RED: [u8; 3] = [220, 0, 0];
const BLUE: [u8; 3] = [0, 0, 220];
const GREEN: [u8; 3] = [0, 160, 0];
const YELLOW: [u8; 3] = [230, 210, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// A 2 by 2 picture of `colours`: the top row's left and right, then the bottom row's.
fn png(colours: [[u8; 3]; 4]) -> Vec<u8> {
    let rgba = (colours.iter())
        .flat_map(|c| [c[0], c[1], c[2], 255])
        .collect();
    let b = Bitmap {
        width: 2,
        height: 2,
        rgba,
    };
    render::encode(&b, ImageFormat::Png, 72.0).unwrap()
}

/// A tab of a Letter page with a picture in [`OWN`] turned `turn` degrees, its quarters red
/// and blue over green and yellow, and the grey box [`BESIDE`], with the arrow, the picture
/// selected; the picture's and the box's places among the page's objects.
fn picture_tab(turn: f32) -> (egui::Context, App, usize, usize) {
    picture_tab_at(OWN, turn)
}

/// [`picture_tab`]'s tab with the picture in `own`, left of [`BESIDE`].
fn picture_tab_at(own: [f32; 4], turn: f32) -> (egui::Context, App, usize, usize) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let grey = PathStyle {
        fill: Some([0.6; 3]),
        stroke: None,
        line_width: 1.0,
    };
    pdf.add_shape(0, Shape::Rect, BESIDE, &grey).unwrap();
    let quarters = png([RED, BLUE, GREEN, YELLOW]);
    pdf.add_image(0, own, &quarters).unwrap();
    let find = |pdf: &Pdf, k| {
        let objs = pdf.page_objects(0).unwrap();
        objs.iter().position(|o| o.kind == k).unwrap()
    };
    if turn != 0.0 {
        let picture = find(&pdf, ObjectKind::Image);
        pdf.set_object_frames(0, &[(picture, own, turn)]).unwrap();
    }
    let (picture, shape) = (find(&pdf, ObjectKind::Image), find(&pdf, ObjectKind::Path));
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    select(&mut app, &ctx, &[picture]);
    settle(&mut app, &ctx);
    (ctx, app, picture, shape)
}

/// Run command `act`, then let the window carry it out.
fn run(app: &mut App, ctx: &egui::Context, act: Act) {
    app.act(ctx, act);
    settle(app, ctx);
}

/// The picture being cropped, if one is.
fn cropping(app: &App) -> Option<(usize, usize)> {
    app.tabs[0].ed.picture_crop()
}

/// Crop image, which starts cropping the picture: it is drawn whole.
fn crop(app: &mut App, ctx: &egui::Context, picture: usize) {
    run(app, ctx, Act::CropImage);
    let it = Some((0, picture));
    assert_eq!(cropping(app), it, "not cropping");
    assert_eq!(app.tabs[0].whole_picture, it, "not drawn whole");
}

/// The part of the picture that shows and the whole picture's own box (the part, when it
/// isn't cropped), and its turn.
fn crop_of(app: &App, picture: usize) -> ([f32; 4], [f32; 4], f32) {
    let o = &app.tabs[0].pdf.page_objects(0).unwrap()[picture];
    (o.frame, o.uncropped.unwrap_or(o.frame), o.turn)
}

fn near(a: [f32; 4], b: [f32; 4], tol: f32) -> bool {
    a.iter().zip(&b).all(|(p, q)| (p - q).abs() < tol)
}

/// The colours the document shows at page points `at`, each the nearest of the quarters'
/// and white.
fn colours_at<const N: usize>(app: &App, at: [(f32, f32); N]) -> [[u8; 3]; N] {
    let mut pdf = app.tabs[0].pdf.clone();
    let doc = render::load(pdf.to_bytes().unwrap(), None).unwrap();
    let b = render::Renderer::new(&doc).render(0, 1.0).unwrap();
    at.map(|(x, y)| {
        let i = (y as usize * b.width + x as usize) * 4;
        let px = [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2]];
        let far = |c: &[u8; 3]| -> u32 { (0..3).map(|k| u32::from(px[k].abs_diff(c[k]))).sum() };
        let colours = [RED, BLUE, GREEN, YELLOW, WHITE];
        *colours.iter().min_by_key(|c| far(c)).unwrap()
    })
}

/// Whether a button called Crop image shows, and whether one shows pressed.
fn crop_button(tree: &egui::accesskit::TreeUpdate) -> (bool, bool) {
    let named = |n: &&egui::accesskit::Node| {
        n.role() == Role::Button && n.label() == Some("Crop image") && n.bounds().is_some()
    };
    let buttons: Vec<_> = tree.nodes.iter().map(|(_, n)| n).filter(named).collect();
    let pressed = (buttons.iter()).any(|n| n.toggled() == Some(Toggled::True));
    (!buttons.is_empty(), pressed)
}

/// Whether the status bar says a picture is being cropped, and how to finish.
fn says_cropping(tree: &egui::accesskit::TreeUpdate) -> bool {
    let said = "Cropping a picture: click away or press Esc to finish";
    tree.nodes.iter().any(|(_, n)| n.value() == Some(said))
}

/// Crop image is on the picture's floating bar and right-click menu, in ☰ > Edit and the
/// command search, with no keys; pressed while the picture is cropped, the status bar saying
/// how to finish; greyed with nothing selected, as Replace image is.
#[test]
fn crop_image_is_on_the_bar_the_menus_and_the_search_and_shows_pressed() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    let tree = settle(&mut app, &ctx);
    assert_eq!(crop_button(&tree), (true, false), "the bar's button");
    assert!(!says_cropping(&tree));
    let a = actions::get(Act::CropImage);
    assert_eq!(a.label, "Crop image");
    assert!(a.keys.is_empty() && a.palette && !a.icon.is_empty());
    assert_eq!(menu::path(Act::CropImage).unwrap(), ["Edit", "Crop image"]);
    let found = actions::palette_matches("crop image");
    assert_eq!(found.first().map(|a| a.act), Some(Act::CropImage));
    let groups = actions::context_items(&app.tabs[0].ed.selection);
    let in_menu = groups.iter().any(|g| g.contains(&Act::CropImage));
    assert!(in_menu, "not in the right-click menu");

    // The inspector's, beside Replace image…, starts and ends it too.
    let in_inspector = |tree: &egui::accesskit::TreeUpdate| {
        let (replace, _) = node(tree, "Replace image…").expect("Replace image…");
        let middle = |b: egui::accesskit::Rect| {
            egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0)
        };
        let crops = (tree.nodes.iter())
            .filter(|(_, n)| n.role() == Role::Button && n.label() == Some("Crop image"))
            .filter_map(|(_, n)| n.bounds().map(middle));
        let near = |p: &egui::Pos2| p.distance(replace.center());
        let at = crops.min_by(|a, b| near(a).total_cmp(&near(b)));
        let at = at.expect("no Crop image");
        let apart = near(&at);
        assert!(apart < 160.0, "not beside Replace image…: {apart}");
        at
    };
    let at = in_inspector(&tree);
    window(&mut app, &ctx, 1400.0, click_at(at));
    settle(&mut app, &ctx);
    let started = cropping(&app);
    assert_eq!(started, Some((0, picture)), "the inspector's");
    window(&mut app, &ctx, 1400.0, click_at(at));
    settle(&mut app, &ctx);
    assert_eq!(cropping(&app), None, "the inspector's didn't end it");

    crop(&mut app, &ctx, picture);
    let tree = settle(&mut app, &ctx);
    assert_eq!(crop_button(&tree), (true, true), "not pressed");
    assert!(says_cropping(&tree), "the status bar");

    app.tabs[0].ed.selection = crate::selection::Selection::None;
    settle(&mut app, &ctx);
    let state = app.state(&ctx);
    assert!(!(a.enabled)(&state));
    assert_eq!(actions::why_not(&state, a), "Select a picture first.");
}

/// Cropping ends as Word's does: Crop image again, Esc, Enter, a click on the page away
/// from the picture, a click beside the pages, another tool and another selection each end
/// it, the picture drawn as it is again; a click on the picture leaves it cropping.
#[test]
fn cropping_ends_as_a_word_processor_crop_does() {
    let (ctx, mut app, picture, shape) = picture_tab(0.0);
    let ended = |app: &App, how: &str| {
        assert_eq!(cropping(app), None, "{how} didn't end it");
        assert_eq!(app.tabs[0].whole_picture, None, "{how}: still drawn whole");
    };
    crop(&mut app, &ctx, picture);
    run(&mut app, &ctx, Act::CropImage);
    ended(&app, "Crop image again");

    let key = |app: &mut App, k: Key| {
        window(app, &ctx, 1400.0, vec![key_with(k, NONE)]);
        settle(app, &ctx);
    };
    crop(&mut app, &ctx, picture);
    key(&mut app, Key::Escape);
    ended(&app, "Esc");
    assert_eq!(held(&app), Some((0, vec![picture])), "Esc let go of it");
    crop(&mut app, &ctx, picture);
    key(&mut app, Key::Enter);
    ended(&app, "Enter");

    crop(&mut app, &ctx, picture);
    click_page(&mut app, &ctx, frame::middle(OWN), false);
    assert_eq!(cropping(&app), Some((0, picture)), "a click on the picture");
    click_page(&mut app, &ctx, (100.0, 350.0), false);
    ended(&app, "a click away");

    for _ in 0..4 {
        app.act(&ctx, Act::ZoomOut);
    }
    select(&mut app, &ctx, &[picture]);
    crop(&mut app, &ctx, picture);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let beside = min + egui::vec2(-40.0, 300.0 * k);
    window(&mut app, &ctx, 1400.0, click_at(beside));
    settle(&mut app, &ctx);
    ended(&app, "a click beside the pages");

    select(&mut app, &ctx, &[picture]);
    crop(&mut app, &ctx, picture);
    run(&mut app, &ctx, Act::Tool(Tool::Read));
    ended(&app, "another tool");

    run(&mut app, &ctx, Act::Tool(Tool::Select));
    select(&mut app, &ctx, &[picture]);
    crop(&mut app, &ctx, picture);
    select(&mut app, &ctx, &[shape]);
    settle(&mut app, &ctx);
    ended(&app, "another selection");
    // Selected again, it isn't cropping.
    select(&mut app, &ctx, &[picture]);
    assert_eq!(cropping(&app), None);
}

/// The right handle dragged halfway in crops the picture to its left half: the part that
/// shows is 100 points wide, the whole picture where it was under it; the page shows red
/// and green there and nothing beside them. It goes on cropping. Each drag is one undo
/// step: another, of the top handle, then Undo twice, shows it whole again.
#[test]
fn a_handle_crops_the_picture_each_drag_one_undo_step() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    crop(&mut app, &ctx, picture);
    let steps = app.tabs[0].history().1;
    drag_with(&mut app, &ctx, (400.0, 350.0), (300.0, 350.0), NONE);
    let (part, whole, _) = crop_of(&app, picture);
    assert!(near(part, [200.0, 300.0, 300.0, 400.0], 0.05), "{part:?}");
    assert!(near(whole, OWN, 0.05), "{whole:?}");
    assert_eq!(app.tabs[0].history().1, steps + 1, "one undo step");
    assert_eq!(cropping(&app), Some((0, picture)), "the drag ended it");
    assert_eq!(app.tabs[0].whole_picture, Some((0, picture)));
    let at = [
        (250.0, 325.0),
        (250.0, 375.0),
        (350.0, 325.0),
        (350.0, 375.0),
    ];
    assert_eq!(colours_at(&app, at), [RED, GREEN, WHITE, WHITE]);

    drag_with(&mut app, &ctx, (250.0, 300.0), (250.0, 350.0), NONE);
    let (part, ..) = crop_of(&app, picture);
    assert!(near(part, [200.0, 350.0, 300.0, 400.0], 0.05), "{part:?}");
    assert_eq!(app.tabs[0].history().1, steps + 2, "one undo step");
    run(&mut app, &ctx, Act::Undo);
    let (part, ..) = crop_of(&app, picture);
    assert!(near(part, [200.0, 300.0, 300.0, 400.0], 0.05), "{part:?}");
    run(&mut app, &ctx, Act::Undo);
    let (part, whole, _) = crop_of(&app, picture);
    assert!(near(part, OWN, 0.05) && part == whole, "{part:?} {whole:?}");
}

/// A crop's handle dragged while its page goes out of view crops the picture when the button
/// is let go, as a moved object does (#436's link drag, PB-14): nothing is left being
/// dragged, and the picture is still being cropped.
#[test]
fn a_crop_dragged_ends_when_let_go_with_its_page_out_of_view() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.insert_blank(1, 612.0, 792.0)?;
        p.insert_blank(2, 612.0, 792.0)
    }));
    select(&mut app, &ctx, &[picture]);
    settle(&mut app, &ctx);
    crop(&mut app, &ctx, picture);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let at = |x: f32, y: f32| min + egui::vec2(x, y) * k;
    let moved_to = |app: &mut App, p: egui::Pos2| {
        window(app, &ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    };
    moved_to(&mut app, at(400.0, 350.0));
    window(&mut app, &ctx, 1400.0, vec![press(at(400.0, 350.0), true)]);
    for x in [380.0, 340.0, 300.0] {
        moved_to(&mut app, at(x, 350.0));
    }
    assert!(app.tabs[0].ed.dragging());
    // Page 3 at the top of the view: page 1 is no longer drawn.
    app.tabs[0].go_to(2);
    let mut tree = window(&mut app, &ctx, 1400.0, vec![]);
    for _ in 0..3 {
        tree = window(&mut app, &ctx, 1400.0, vec![]);
    }
    // Its thumbnail in the side panel has the same name.
    let page_1 = node(&tree, "Page 1").filter(|(r, _)| r.width() > 500.0);
    assert!(page_1.is_none_or(|(r, _)| r.max.y < 0.0), "page 1 in view");
    window(&mut app, &ctx, 1400.0, vec![press(at(300.0, 350.0), false)]);
    settle(&mut app, &ctx);
    assert!(
        !app.tabs[0].ed.dragging(),
        "still dragging after the button was let go"
    );
    let (part, whole, _) = crop_of(&app, picture);
    let left = [200.0, 300.0, 300.0, 400.0];
    assert!(near(part, left, 0.05), "the crop was lost: {part:?}");
    assert!(near(whole, OWN, 0.05), "{whole:?}");
    let still = cropping(&app) == Some((0, picture));
    assert!(still, "the drag ended cropping");
}

/// Cropped to its left half, the picture dragged 50 points left moves under its crop: the
/// part that shows stays, now the middle of the picture, red and blue at its top; dragged
/// further, it stops with its right edge at the crop's.
#[test]
fn a_drag_on_the_picture_moves_it_under_its_crop() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    crop(&mut app, &ctx, picture);
    drag_with(&mut app, &ctx, (400.0, 350.0), (300.0, 350.0), NONE);
    let at = [(225.0, 325.0), (285.0, 325.0)];
    assert_eq!(colours_at(&app, at), [RED, RED]);
    let steps = app.tabs[0].history().1;
    drag_with(&mut app, &ctx, (250.0, 350.0), (200.0, 350.0), NONE);
    let (part, whole, _) = crop_of(&app, picture);
    assert!(near(part, [200.0, 300.0, 300.0, 400.0], 0.05), "{part:?}");
    assert!(near(whole, [150.0, 300.0, 350.0, 400.0], 0.05), "{whole:?}");
    assert_eq!(app.tabs[0].history().1, steps + 1, "one undo step");
    assert_eq!(colours_at(&app, at), [RED, BLUE]);
    drag_with(&mut app, &ctx, (250.0, 350.0), (100.0, 350.0), NONE);
    let (part, whole, _) = crop_of(&app, picture);
    assert!(near(part, [200.0, 300.0, 300.0, 400.0], 0.05), "{part:?}");
    assert!(near(whole, [100.0, 300.0, 300.0, 400.0], 0.05), "{whole:?}");
}

/// A picture never cropped, placed where a click puts one (not at round points), dragged by
/// its body while it is cropped stays where it is, still cropping, with no undo step:
/// before, `clamp` panicked on the drag's bounds, an ulp the wrong way round, and the tab
/// was marked broken, drawing nothing more. Several places, as that depends on the
/// numbers' last bits.
#[test]
fn a_picture_at_odd_places_dragged_while_cropped_stays() {
    for x in [50.0, 50.37, 51.11, 52.96, 57.03, 61.47] {
        let own = [x, 300.13, 241.77, 400.29];
        let (ctx, mut app, picture, _) = picture_tab_at(own, 0.0);
        crop(&mut app, &ctx, picture);
        let (steps, before) = (app.tabs[0].history().1, crop_of(&app, picture));
        drag_with(&mut app, &ctx, (150.0, 350.0), (120.0, 330.0), NONE);
        assert_eq!(app.tabs[0].broken, None, "at {x}: the tab broke");
        assert_eq!(crop_of(&app, picture), before, "at {x}: moved");
        assert_eq!(app.tabs[0].history().1, steps, "at {x}: an undo step");
        let it = Some((0, picture));
        assert_eq!(cropping(&app), it, "at {x}: the drag ended it");
    }
}

/// A picture turned 30° is cropped along its own sides: its right handle dragged 100 points
/// in along its own across leaves a part 100 points square, turned 30°, its left side where
/// it was on the page, the whole picture as it was.
#[test]
fn a_turned_picture_is_cropped_along_its_own_sides() {
    let (ctx, mut app, picture, _) = picture_tab(30.0);
    crop(&mut app, &ctx, picture);
    let c = frame::middle(OWN);
    let right = frame::turned((400.0, 350.0), c, 30.0);
    let to = frame::turned((300.0, 350.0), c, 30.0);
    drag_with(&mut app, &ctx, right, to, NONE);
    let (part, whole, turn) = crop_of(&app, picture);
    assert!((turn - 30.0).abs() < 0.05, "{turn}");
    let (w, h) = (part[2] - part[0], part[3] - part[1]);
    let square = (w - 100.0).abs() < 0.5 && (h - 100.0).abs() < 0.5;
    assert!(square, "{part:?}");
    assert!(near(whole, OWN, 0.5), "{whole:?}");
    let side = (part[0], (part[1] + part[3]) / 2.0);
    let left = frame::turned(side, frame::middle(part), turn);
    let was = frame::turned((200.0, 350.0), c, 30.0);
    let apart = (left.0 - was.0).hypot(left.1 - was.1);
    assert!(apart < 0.5, "{left:?} {was:?}");
}

/// A cropped picture replaced: the new picture fills the part that showed, not cropped.
#[test]
fn a_cropped_picture_replaced_fills_the_part_that_showed() {
    let (ctx, mut app, picture, _) = picture_tab(0.0);
    crop(&mut app, &ctx, picture);
    drag_with(&mut app, &ctx, (400.0, 350.0), (300.0, 350.0), NONE);
    run(&mut app, &ctx, Act::CropImage);
    let yellow = png([YELLOW; 4]);
    let replace = crate::editor::Action::ReplaceImage(0, picture, yellow);
    app.tabs[0].ed.actions.push(replace);
    settle(&mut app, &ctx);
    let (part, whole, _) = crop_of(&app, picture);
    assert!(near(part, [200.0, 300.0, 300.0, 400.0], 0.05), "{part:?}");
    assert_eq!(part, whole, "still cropped");
    let at = [(250.0, 325.0), (250.0, 375.0), (350.0, 350.0)];
    assert_eq!(colours_at(&app, at), [YELLOW, YELLOW, WHITE]);
}
