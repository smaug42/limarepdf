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
