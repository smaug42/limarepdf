//! A form's lists used from the keyboard once open, as in a browser or Acrobat (#449): a
//! drop-down, a list box, a list of several choices and a drop-down that takes typing.

use super::form_filling::at;
use super::forms::mixed_form;
use super::*;
use limarepdf_core::FieldValue;
use lopdf::{dictionary, Object};

const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// What choice field `name` of the tab in front holds, sorted.
fn chosen(app: &App, name: &str) -> Vec<String> {
    let fields = app.tabs[app.active].pdf.form_fields();
    match fields.into_iter().find(|f| f.name == name).map(|f| f.value) {
        Some(FieldValue::Choice(mut c)) => {
            c.sort();
            c
        }
        v => panic!("{name}: {v:?}"),
    }
}

/// Whether a list's options are open: `option` is shown.
fn open(app: &mut App, ty: &Typist, option: &str) -> bool {
    let tree = ty.pause(app);
    node(&tree, option).is_some()
}

/// Those of the open list's `options` drawn lit, a fill behind them, in the frame drawn now.
fn lit(app: &mut App, ty: &Typist, options: &[&str]) -> Vec<String> {
    let tree = ty.pause(app);
    let shapes = super::ocr_correct::drawn(app, ty);
    let fills: Vec<egui::Rect> = (super::ocr_correct::flat(&shapes).into_iter())
        .filter_map(|s| match s {
            egui::Shape::Rect(r) if r.fill.a() > 0 => Some(r.rect),
            _ => None,
        })
        .collect();
    let behind = |o: &str| {
        let (at, _) = node(&tree, o).unwrap_or_else(|| panic!("{o} isn't shown"));
        let near = |a: egui::Pos2, b: egui::Pos2| (a - b).length() < 3.0;
        let on = |f: &&egui::Rect| near(f.min, at.min) && near(f.max, at.max);
        fills.iter().any(|f| on(&f))
    };
    let lit = options.iter().filter(|o| behind(o));
    lit.map(|o| o.to_string()).collect()
}

/// The top and bottom on screen of field `name` (its first widget) on page 1.
fn field_span(app: &mut App, ty: &Typist, name: &str) -> (f32, f32) {
    let (min, k) = ty.page(app);
    let fields = app.tabs[app.active].pdf.form_fields();
    let f = fields.into_iter().find(|f| f.name == name).expect(name);
    let b = f.widgets[0].bbox;
    (min.y + b[1] * k, min.y + b[3] * k)
}

/// The name of the control with the keyboard.
fn focused_name(tree: &egui::accesskit::TreeUpdate) -> Option<String> {
    let (_, n) = tree.nodes.iter().find(|(id, _)| *id == tree.focus)?;
    n.label().map(str::to_string)
}

/// #449: a drop-down and a list box opened from the keyboard are used from it. With nothing
/// chosen yet, Down goes to the first option, then on: Down twice and Enter choose the
/// second; with an option chosen the keys start from it, so Up and Tab choose the one before
/// and go on to the next field; Esc closes leaving the value; Tab with no option reached by
/// the keys chooses nothing; End, Home and a letter go to the last, the first and the one
/// starting with it; Shift+Tab chooses and goes back. Tab never leaves the form for the
/// window's own controls. Failed first on the old code: the keys did nothing.
#[test]
fn an_open_list_is_used_from_the_keyboard() {
    let ctx = egui::Context::default();
    let ty = Typist::new(&ctx);
    let mut app = super::ocr_correct::opened(&ctx, mixed_form(), false);
    ty.click_field(&mut app, "Phone", 0);
    ty.key(&mut app, Key::Tab, NONE);
    assert_eq!(at(&app).as_deref(), Some("Colour"));
    ty.key(&mut app, Key::Space, NONE);
    assert!(open(&mut app, &ty, "Otter brown"), "Space didn't open it");
    for key in [Key::ArrowDown, Key::ArrowDown, Key::Enter] {
        ty.key(&mut app, key, NONE);
    }
    assert_eq!(chosen(&app, "Colour"), ["Otter brown"], "Down, Down, Enter");
    assert!(!open(&mut app, &ty, "Otter brown"), "still open");
    assert_eq!(at(&app).as_deref(), Some("Colour"), "the field let go");

    ty.key(&mut app, Key::Space, NONE);
    ty.key(&mut app, Key::ArrowUp, NONE);
    ty.key(&mut app, Key::Tab, NONE);
    assert_eq!(chosen(&app, "Colour"), ["Walrus grey"], "Up, Tab");
    assert_eq!(at(&app).as_deref(), Some("Pets"), "Tab went elsewhere");
    let focused = ctx.memory(|m| m.focused());
    assert_eq!(focused, None, "a control took the keyboard");

    ty.key(&mut app, Key::Enter, NONE);
    assert!(open(&mut app, &ty, "Toad"), "Enter didn't open it");
    ty.key(&mut app, Key::ArrowDown, NONE);
    ty.key(&mut app, Key::Escape, NONE);
    assert!(chosen(&app, "Pets").is_empty(), "Esc chose");
    assert!(!open(&mut app, &ty, "Toad"), "Esc left it open");
    assert_eq!(at(&app).as_deref(), Some("Pets"), "Esc let go of the field");
    ty.key(&mut app, Key::Space, NONE);
    ty.key(&mut app, Key::Tab, NONE);
    assert!(chosen(&app, "Pets").is_empty(), "Tab alone chose");
    assert_eq!(at(&app).as_deref(), Some("Newsletter"), "Tab alone");
    ty.key(&mut app, Key::Tab, egui::Modifiers::SHIFT);
    assert_eq!(at(&app).as_deref(), Some("Pets"), "Shift+Tab back");

    ty.key(&mut app, Key::Space, NONE);
    ty.key(&mut app, Key::End, NONE);
    ty.key(&mut app, Key::Home, NONE);
    ty.text(&mut app, "t");
    ty.key(&mut app, Key::Enter, NONE);
    assert_eq!(chosen(&app, "Pets"), ["Toad"], "End, Home, t");

    ty.key(&mut app, Key::Space, NONE);
    ty.key(&mut app, Key::End, NONE);
    ty.key(&mut app, Key::Tab, egui::Modifiers::SHIFT);
    assert_eq!(chosen(&app, "Pets"), ["Frog"], "End, Shift+Tab");
    assert_eq!(at(&app).as_deref(), Some("Colour"), "Shift+Tab");
}

/// #449: a list of several choices takes Space to tick or untick the option with the
/// keyboard and Enter to close; letters typed together find the option starting with them.
/// A drop-down that takes typing goes from its box down into the options and back up, and
/// Enter chooses the option with the keyboard.
#[test]
fn several_choices_and_a_typed_drop_down_take_their_keys() {
    let ctx = egui::Context::default();
    let ty = Typist::new(&ctx);
    let mut pdf = mixed_form();
    let opts: Vec<Object> = ["Newt", "Toad", "Tortoise", "Frog"]
        .into_iter()
        .map(Object::string_literal)
        .collect();
    let several = dictionary! { "Ff" => 1 << 21, "Opt" => opts };
    super::forms::set_on(&mut pdf, "Pets", several);
    let typed = dictionary! { "Ff" => (1 << 17) | (1 << 18) };
    super::forms::set_on(&mut pdf, "Colour", typed);
    let mut app = super::ocr_correct::opened(&ctx, pdf, false);

    ty.click_field(&mut app, "Phone", 0);
    ty.key(&mut app, Key::Tab, NONE);
    ty.key(&mut app, Key::Space, NONE);
    ty.key(&mut app, Key::ArrowDown, NONE);
    ty.key(&mut app, Key::ArrowUp, NONE);
    let tree = ty.pause(&mut app);
    let typing = focused_text(&tree);
    assert_eq!(typing.as_deref(), Some(""), "Up didn't go back to the box");
    ty.key(&mut app, Key::ArrowDown, NONE);
    ty.key(&mut app, Key::ArrowDown, NONE);
    ty.key(&mut app, Key::Enter, NONE);
    assert_eq!(chosen(&app, "Colour"), ["Otter brown"], "Down, Down, Enter");

    ty.key(&mut app, Key::Tab, NONE);
    assert_eq!(at(&app).as_deref(), Some("Pets"));
    ty.key(&mut app, Key::Space, NONE);
    let (space, down) = (Key::Space, Key::ArrowDown);
    for key in [down, space, down, down, space, Key::Enter] {
        ty.key(&mut app, key, NONE);
    }
    let ticked = chosen(&app, "Pets");
    assert_eq!(ticked, ["Newt", "Tortoise"], "ticked with Space");
    assert!(!open(&mut app, &ty, "Toad"), "Enter left it open");

    ty.key(&mut app, Key::Space, NONE);
    ty.key(&mut app, Key::Home, NONE);
    for letter in ["t", "o", "r"] {
        ty.frame(&mut app, vec![egui::Event::Text(letter.into())]);
    }
    ty.key(&mut app, Key::Space, NONE);
    ty.key(&mut app, Key::Escape, NONE);
    assert_eq!(chosen(&app, "Pets"), ["Newt"], "\"tor\" and Space");
}

/// #449: one option of an open list is lit, the one with the keyboard. The pointer moved
/// onto an option gives it the keyboard, so Down goes on from it and Enter takes the one
/// lit; the pointer resting there once the keys moved on doesn't light it too. The list
/// opens under its field, with room there. Failed first on the old code: the pointer didn't
/// move the keyboard, and the option under it was lit beside the keys' one.
#[test]
fn one_option_of_an_open_list_is_lit() {
    let ctx = egui::Context::default();
    let ty = Typist::new(&ctx);
    let mut app = super::ocr_correct::opened(&ctx, mixed_form(), false);
    ty.click_field(&mut app, "Colour", 0);
    let tree = ty.pause(&mut app);
    let (otter, _) = node(&tree, "Otter brown").expect("the click didn't open it");
    let (_, bottom) = field_span(&mut app, &ty, "Colour");
    assert!(otter.min.y > bottom, "not under the field");
    ty.frame(&mut app, vec![egui::Event::PointerMoved(otter.center())]);
    let tree = ty.pause(&mut app);
    let keys = focused_name(&tree);
    assert_eq!(keys.as_deref(), Some("Otter brown"), "the pointer");
    let colours = ["Walrus grey", "Otter brown", "Seal blue"];
    assert_eq!(lit(&mut app, &ty, &colours), ["Otter brown"]);
    ty.key(&mut app, Key::ArrowDown, NONE);
    let keys = focused_name(&ty.pause(&mut app));
    assert_eq!(keys.as_deref(), Some("Seal blue"), "Down from there");
    let lit = lit(&mut app, &ty, &colours);
    assert_eq!(lit, ["Seal blue"], "the pointer's lit too");
    ty.key(&mut app, Key::Enter, NONE);
    assert_eq!(chosen(&app, "Colour"), ["Seal blue"], "Enter");
}

/// #449: a drop-down with no room under it in the window opens over the field, not onto
/// it, so the field stays in sight. Failed first on the old code: the list was pushed up
/// onto the field.
#[test]
fn a_list_with_no_room_under_its_field_opens_over_it() {
    let ctx = egui::Context::default();
    let ty = Typist::new(&ctx);
    let mut pdf = mixed_form();
    let opts: Vec<Object> = (1..=12)
        .map(|i| Object::string_literal(format!("Station {i}")))
        .collect();
    let foot: Vec<Object> = vec![72.into(), 12.into(), 272.into(), 34.into()];
    let low = dictionary! { "Rect" => foot, "Opt" => opts };
    super::forms::set_on(&mut pdf, "Colour", low);
    let mut app = super::ocr_correct::opened(&ctx, pdf, false);
    ty.click_field(&mut app, "Phone", 0);
    while at(&app).as_deref() != Some("Colour") {
        ty.key(&mut app, Key::Tab, NONE);
    }
    ty.key(&mut app, Key::Space, NONE);
    let tree = ty.pause(&mut app);
    let (first, _) = node(&tree, "Station 1").expect("Space didn't open it");
    let layer = ctx.layer_id_at(first.center()).expect("the list's layer");
    let list = ctx.memory(|m| m.area_rect(layer.id)).expect("the list");
    let (top, bottom) = field_span(&mut app, &ty, "Colour");
    let room = TEST_HEIGHT - bottom;
    assert!(room < list.height(), "{room} under the field, for {list:?}");
    let over = list.max.y <= top + 1.0;
    assert!(over, "{list:?} on the field at {top}..{bottom}");
}
