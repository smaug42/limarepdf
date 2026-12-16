//! Flip objects (#239): Rotate ▾'s Flip horizontally and Flip vertically (Google Slides'
//! names; in the band, ☰ > Edit, the right-click menu and the search, not on the floating bar,
//! no keys) mirror each object selected across the line through its own middle, one undo
//! step, the selection kept; a turned picture's turn is mirrored too. A line of text isn't
//! flipped: with one selected, Flip is greyed and says why.

use super::align::{click_item, listed};
use super::*;
use limarepdf_core::render::{self, Bitmap, ImageFormat};
use limarepdf_core::{Flip, ObjectKind, PathStyle, Shape};

/// The picture's own box (page points, y down): 200 by 100 about (300, 350).
const OWN: [f32; 4] = [200.0, 300.0, 400.0, 400.0];
/// The grey box beside it.
const BESIDE: [f32; 4] = [450.0, 300.0, 550.0, 400.0];

const RED: [u8; 3] = [220, 0, 0];
const BLUE: [u8; 3] = [0, 0, 220];
const GREEN: [u8; 3] = [0, 160, 0];
const YELLOW: [u8; 3] = [230, 210, 0];

/// The middles of the picture's quarters: top left, top right, bottom left, bottom right.
const QUARTERS: [(f32, f32); 4] = [
    (250.0, 325.0),
    (350.0, 325.0),
    (250.0, 375.0),
    (350.0, 375.0),
];

/// A tab of a Letter page with a picture in [`OWN`] turned `turn` degrees, its quarters red
/// and blue over green and yellow, and the grey box [`BESIDE`], with `text` written below
/// them when given, with the arrow; the picture's and the box's places among the page's
/// objects.
fn picture_tab(turn: f32, text: Option<&str>) -> (egui::Context, App, usize, usize) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let grey = PathStyle {
        fill: Some([0.6; 3]),
        stroke: None,
        line_width: 1.0,
    };
    pdf.add_shape(0, Shape::Rect, BESIDE, &grey).unwrap();
    let rgba = [RED, BLUE, GREEN, YELLOW]
        .iter()
        .flat_map(|c| [c[0], c[1], c[2], 255])
        .collect();
    let quarters = Bitmap {
        width: 2,
        height: 2,
        rgba,
    };
    let png = render::encode(&quarters, ImageFormat::Png, 72.0).unwrap();
    pdf.add_image(0, OWN, &png).unwrap();
    if let Some(text) = text {
        let (font, black) = (FontChoice::default(), [0.0; 3]);
        pdf.add_text(0, (200.0, 500.0), text, font, 24.0, black)
            .unwrap();
    }
    let find = |pdf: &Pdf, k| {
        let objs = pdf.page_objects(0).unwrap();
        objs.iter().position(|o| o.kind == k).unwrap()
    };
    if turn != 0.0 {
        let picture = find(&pdf, ObjectKind::Image);
        pdf.set_object_frames(0, &[(picture, OWN, turn)]).unwrap();
    }
    let (picture, shape) = (find(&pdf, ObjectKind::Image), find(&pdf, ObjectKind::Path));
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    settle(&mut app, &ctx);
    (ctx, app, picture, shape)
}

/// The picture's own box and turn now.
fn own(app: &App, picture: usize) -> ([f32; 4], f32) {
    let o = &app.tabs[0].pdf.page_objects(0).unwrap()[picture];
    (o.frame, o.turn)
}

fn near(a: [f32; 4], b: [f32; 4], tol: f32) -> bool {
    a.iter().zip(&b).all(|(p, q)| (p - q).abs() < tol)
}

/// The colours at the middles of the picture's quarters, [`QUARTERS`], as the page shows
/// them, each the nearest of the four.
fn quarters(app: &App) -> [[u8; 3]; 4] {
    let mut pdf = app.tabs[0].pdf.clone();
    let doc = render::load(pdf.to_bytes().unwrap(), None).unwrap();
    let b = render::Renderer::new(&doc).render(0, 1.0).unwrap();
    QUARTERS.map(|(x, y)| {
        let i = (y as usize * b.width + x as usize) * 4;
        let px = [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2]];
        let far = |c: &[u8; 3]| -> u32 { (0..3).map(|k| u32::from(px[k].abs_diff(c[k]))).sum() };
        let colours = [RED, BLUE, GREEN, YELLOW];
        *colours.iter().min_by_key(|c| far(c)).unwrap()
    })
}

/// Run command `act`, then let the window carry it out.
fn run(app: &mut App, ctx: &egui::Context, act: Act) {
    app.act(ctx, act);
    settle(app, ctx);
}

const ACROSS: Act = Act::Flip(Flip::Horizontal);
const DOWN: Act = Act::Flip(Flip::Vertical);

/// Flip horizontally mirrors the picture left to right about its own middle and the grey box
/// beside it about its own, in one undo step, both still selected; Flip vertically, top to
/// bottom; flipped again, each is as it was.
#[test]
fn flip_mirrors_each_object_about_its_own_middle_in_one_step() {
    let (ctx, mut app, picture, shape) = picture_tab(0.0, None);
    assert_eq!(quarters(&app), [RED, BLUE, GREEN, YELLOW]);
    select(&mut app, &ctx, &[picture, shape]);
    let steps = app.tabs[0].history().1;
    run(&mut app, &ctx, ACROSS);
    assert_eq!(quarters(&app), [BLUE, RED, YELLOW, GREEN]);
    let now = boxes(&app, 0);
    assert!(near(now[picture], OWN, 0.05), "{:?}", now[picture]);
    assert!(near(now[shape], BESIDE, 0.05), "{:?}", now[shape]);
    assert_eq!(app.tabs[0].history().1, steps + 1, "one undo step");
    let both = Some((0, vec![picture, shape]));
    assert_eq!(held(&app), both, "still selected");
    run(&mut app, &ctx, DOWN);
    assert_eq!(quarters(&app), [YELLOW, GREEN, BLUE, RED]);
    run(&mut app, &ctx, ACROSS);
    run(&mut app, &ctx, DOWN);
    assert_eq!(quarters(&app), [RED, BLUE, GREEN, YELLOW]);
    assert!(near(own(&app, picture).0, OWN, 0.05));
    assert_eq!(app.tabs[0].history().1, steps + 4);
}

/// A picture turned 30° flipped horizontally is turned 330°, in its own box as before, as
/// PowerPoint and Google Slides flip.
#[test]
fn a_turned_picture_flipped_has_its_turn_mirrored() {
    let (ctx, mut app, picture, _) = picture_tab(30.0, None);
    select(&mut app, &ctx, &[picture]);
    run(&mut app, &ctx, ACROSS);
    let (f, turn) = own(&app, picture);
    assert!((turn - 330.0).abs() < 0.05, "{turn}");
    assert!(near(f, OWN, 0.05), "{f:?}");
}

/// Edit > Arrange's Rotate ▾ lists the flips after the quarter turns, and one clicked flips
/// the picture; ☰ > Edit > Rotate has them; the right-click menu's Rotate too, the floating
/// bar not; the command search finds them; they have no keys (PowerPoint's).
#[test]
fn flip_is_in_rotate_in_the_band_the_menu_the_right_click_menu_and_the_search() {
    let (ctx, mut app, picture, _) = picture_tab(0.0, None);
    select(&mut app, &ctx, &[picture]);
    click_named(&mut app, &ctx, "Rotate");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in ["Flip horizontally", "Flip vertically"] {
        assert!(listed(&tree, name), "no {name}");
    }
    click_item(&mut app, &ctx, "Flip vertically");
    assert!(!egui::Popup::is_any_open(&ctx), "the menu stayed open");
    assert_eq!(quarters(&app), [GREEN, YELLOW, RED, BLUE]);

    for (act, name) in [(ACROSS, "Flip horizontally"), (DOWN, "Flip vertically")] {
        assert_eq!(menu::path(act).unwrap(), ["Edit", "Rotate", name]);
        let a = actions::get(act);
        assert_eq!(a.label, name);
        let listed = a.palette && !a.icon.is_empty();
        assert!(a.keys.is_empty() && listed, "{name}");
        let found = actions::palette_matches(&name.to_lowercase());
        assert_eq!(found.first().map(|a| a.act), Some(act), "{name}");
    }
    let flips = &actions::ROTATE[2..];
    assert_eq!(flips, &[ACROSS, DOWN], "not after the turns");
    let groups = actions::context_items(&app.tabs[0].ed.selection);
    let rotate = &actions::ROTATE[..];
    assert!(groups.contains(&rotate), "not in the right-click menu");
    let bar = actions::toolbar_items(&app.tabs[0].ed.selection, &app.state(&ctx));
    let flips = (bar.iter().flatten()).any(|a| matches!(a.act, Act::Flip(_)));
    assert!(!flips, "Flip is on the floating bar");
}

/// With a line of text among the objects selected, Flip is greyed and says why, and run all
/// the same, it flips nothing; with the picture alone, it can be used.
#[test]
fn flip_is_greyed_with_a_line_of_text_selected() {
    let (ctx, mut app, picture, _) = picture_tab(0.0, Some("Not mirrored"));
    let objs = app.tabs[0].pdf.page_objects(0).unwrap();
    let line = objs.iter().position(|o| o.kind == ObjectKind::Text);
    select(&mut app, &ctx, &[picture, line.unwrap()]);
    let state = app.state(&ctx);
    let why = "Lines of text can't be flipped.";
    for act in [ACROSS, DOWN] {
        let a = actions::get(act);
        assert!(!(a.enabled)(&state), "{}", a.label);
        assert_eq!(actions::why_not(&state, a), why);
    }
    let steps = app.tabs[0].history().1;
    run(&mut app, &ctx, ACROSS);
    assert_eq!(app.tabs[0].history().1, steps, "flipped");
    assert_eq!(quarters(&app), [RED, BLUE, GREEN, YELLOW]);
    select(&mut app, &ctx, &[picture]);
    let state = app.state(&ctx);
    assert!((actions::get(ACROSS).enabled)(&state));
}
