//! The stacking order (#237): Edit > Arrange's Order puts the selected objects in front of
//! the others or behind them, all the way or one step, each one Undo with the objects still
//! selected; from the band, ☰ > Edit, the right-click menu, the floating bar (front and
//! back), the command search and PowerPoint's keys.

use super::*;
use limarepdf_core::{Order, PathStyle, Shape};

/// Three squares overlapping (page points, y down), drawn red, green, then blue.
const SQUARES: [[f32; 4]; 3] = [
    [100.0, 100.0, 300.0, 300.0],
    [150.0, 150.0, 350.0, 350.0],
    [200.0, 200.0, 400.0, 400.0],
];
const FILLS: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 0.6, 0.0], [0.0, 0.0, 1.0]];

/// A tab of a Letter page with the [`SQUARES`] and a caption under them ("Three squares",
/// 12-point Helvetica from 100 on baseline 450), with the arrow.
fn squares_tab() -> (egui::Context, App) {
    let (ctx, mut app) = super::paragraphs::new_app();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    for (b, fill) in SQUARES.iter().zip(FILLS) {
        let st = PathStyle {
            fill: Some(fill),
            stroke: None,
            line_width: 1.0,
        };
        pdf.add_shape(0, Shape::Rect, *b, &st).unwrap();
    }
    let font = FontChoice::default();
    pdf.add_text(0, (100.0, 450.0), "Three squares", font, 12.0, [0.0; 3])
        .unwrap();
    assert!(app.add_tab(&ctx, pdf, None, None, false));
    app.act(&ctx, Act::Tool(Tool::Select));
    settle(&mut app, &ctx);
    (ctx, app)
}

/// The page's squares in the order they are drawn, a letter each; T for the caption.
fn order(app: &App) -> String {
    let objs = app.tabs[app.active].pdf.page_objects(0).unwrap();
    (objs.iter())
        .map(|o| {
            let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 0.01);
            let near = |c| o.fill.is_some_and(|f| close(f, c));
            match FILLS.iter().position(|&c| o.has_fill && near(c)) {
                Some(k) => ['R', 'G', 'B'][k],
                None => 'T',
            }
        })
        .collect()
}

/// Run command `act`, then let the window carry it out.
fn run(app: &mut App, ctx: &egui::Context, act: Act) {
    app.act(ctx, act);
    settle(app, ctx);
}

/// Press `key` with `modifiers` in the window, then let it carry the command out.
fn key(app: &mut App, ctx: &egui::Context, key: Key, modifiers: egui::Modifiers) {
    let press = egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    window(app, ctx, 1400.0, vec![press]);
    settle(app, ctx);
}

/// Bring to front and Send to back, each one undo step, the square staying selected where
/// it went; Undo puts it back.
#[test]
fn front_and_back_take_one_undo_each_and_keep_the_selection() {
    let (ctx, mut app) = squares_tab();
    assert_eq!(order(&app), "RGBT");
    select(&mut app, &ctx, &[0]);
    let steps = app.tabs[0].history().1;
    run(&mut app, &ctx, Act::Order(Order::Front));
    assert_eq!(order(&app), "GBTR", "in front of all, the caption too");
    assert_eq!(app.tabs[0].history().1, steps + 1, "one undo step");
    assert_eq!(held(&app), Some((0, vec![3])), "the red square selected");
    run(&mut app, &ctx, Act::Order(Order::Back));
    assert_eq!(order(&app), "RGBT");
    assert_eq!(held(&app), Some((0, vec![0])));
    assert_eq!(app.tabs[0].history().1, steps + 2);
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(order(&app), "GBTR");
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(order(&app), "RGBT");
}

/// One step forward goes past the next square over it, one step back past the next under
/// it; where it is already, nothing changes and the status bar says so.
#[test]
fn one_step_goes_past_the_next_and_already_there_says_so() {
    let (ctx, mut app) = squares_tab();
    select(&mut app, &ctx, &[0]);
    run(&mut app, &ctx, Act::Order(Order::Forward));
    assert_eq!(order(&app), "GRBT");
    assert_eq!(held(&app), Some((0, vec![1])));
    run(&mut app, &ctx, Act::Order(Order::Backward));
    assert_eq!(order(&app), "RGBT");
    assert_eq!(held(&app), Some((0, vec![0])));
    let steps = app.tabs[0].history().1;
    run(&mut app, &ctx, Act::Order(Order::Back));
    assert_eq!(app.tabs[0].history().1, steps, "a step for nothing");
    assert_eq!(app.tabs[0].error, None);
    // Said in a toast without Undo: there is nothing to undo.
    let said = |app: &App| {
        let t = app.toasts.last()?;
        Some((t.text.clone(), t.undo.is_some()))
    };
    let behind = "Already behind what it overlaps".to_string();
    assert_eq!(said(&app), Some((behind, false)));
    select(&mut app, &ctx, &[1, 2]);
    run(&mut app, &ctx, Act::Order(Order::Front));
    let in_front = "Already in front of what they overlap".to_string();
    assert_eq!(said(&app), Some((in_front, false)));
    assert_eq!(app.tabs[0].history().1, steps);
    assert_eq!(order(&app), "RGBT");
}

/// PowerPoint's keys: Ctrl+Shift+] (as `}`, or as `]` where Shift leaves it so) to the
/// front, Ctrl+] forward, Ctrl+[ backward and Ctrl+Shift+[ to the back.
#[test]
fn the_keys_are_powerpoints() {
    let (ctx, mut app) = squares_tab();
    let ctrl = egui::Modifiers::COMMAND;
    let shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    select(&mut app, &ctx, &[0]);
    // From the back, one step forward would be GRB; from the front, one step back GRB too
    // (past the caption, which it doesn't overlap).
    key(&mut app, &ctx, Key::CloseBracket, shift);
    assert_eq!(order(&app), "GBTR", "Ctrl+Shift+] as ]");
    key(&mut app, &ctx, Key::OpenBracket, shift);
    assert_eq!(order(&app), "RGBT", "Ctrl+Shift+[ as [");
    key(&mut app, &ctx, Key::CloseCurlyBracket, shift);
    assert_eq!(order(&app), "GBTR", "Ctrl+Shift+] as }}");
    key(&mut app, &ctx, Key::OpenBracket, ctrl);
    assert_eq!(order(&app), "GRBT", "Ctrl+[");
    key(&mut app, &ctx, Key::OpenCurlyBracket, shift);
    assert_eq!(order(&app), "RGBT", "Ctrl+Shift+[ as {{");
    key(&mut app, &ctx, Key::CloseBracket, ctrl);
    assert_eq!(order(&app), "GRBT", "Ctrl+]");
    assert_eq!(held(&app), Some((0, vec![1])));
}

/// Edit > Arrange's Order ▾ lists the four, beside Align objects; the selected objects'
/// right-click menu has them as Order, the floating bar Bring to front and Send to back
/// only, and the command search finds them. With the read tool, page text selected doesn't
/// move, so they are greyed and say why.
#[test]
fn order_is_in_the_band_the_menus_the_bar_and_the_search() {
    let (ctx, mut app) = squares_tab();
    select(&mut app, &ctx, &[0]);
    click_named(&mut app, &ctx, "Order");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let four = [
        "Bring to front",
        "Bring forward",
        "Send backward",
        "Send to back",
    ];
    for name in four {
        assert!(super::align::listed(&tree, name), "no {name}");
    }
    super::align::click_item(&mut app, &ctx, "Bring to front");
    assert!(!egui::Popup::is_any_open(&ctx), "the menu stayed open");
    assert_eq!(order(&app), "GBTR");

    let sel = &app.tabs[0].ed.selection;
    assert!(actions::context_items(sel).contains(&&actions::ORDER[..]));
    let bar = actions::toolbar_items(sel, &app.state(&ctx));
    let ordered: Vec<Act> = (bar.iter().flatten())
        .map(|a| a.act)
        .filter(|a| matches!(a, Act::Order(_)))
        .collect();
    assert_eq!(ordered, [Act::Order(Order::Front), Act::Order(Order::Back)]);

    let first = |q| actions::palette_matches(q).first().map(|a| a.act);
    assert_eq!(first("bring to front"), Some(Act::Order(Order::Front)));
    assert_eq!(first("send backward"), Some(Act::Order(Order::Backward)));

    app.act(&ctx, Act::Tool(Tool::Read));
    let caption = order(&app).find('T').unwrap();
    select(&mut app, &ctx, &[caption]);
    let state = app.state(&ctx);
    let front = actions::get(Act::Order(Order::Front));
    assert!(!(front.enabled)(&state));
    assert_eq!(
        actions::why_not(&state, front),
        "Select something the tool in use can move first."
    );
}
