//! #232's stage 3: a text field's format, calculation and check set in the inspector. Each is
//! kept once it can be, one undo step; a calculation is worked out at once; a formula
//! LimarePDF can't read, or one naming a field the form doesn't have, waits with a note
//! saying why, as does a range with no end; a field's own script is kept as it is.

use super::form_making::{run, steps};
use super::form_props::{choose, click_in, field, props, select, usable, Id};
use super::forms::shown;
use super::*;
use limarepdf_core::{
    CalcKind, CalcSetting, FieldValue, Format, KindProperties, NewField, NumberFormat, Setting,
    TextScripts, Validate,
};
use lopdf::{dictionary, Object};

const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// The format, calculation and check of the text field `id` in the tab in front.
fn scripts(app: &App, id: Id) -> TextScripts {
    match props(app, id).kind {
        KindProperties::Text { scripts, .. } => scripts,
        k => panic!("not a text field: {k:?}"),
    }
}

/// The value of the field called `name` in the tab in front.
fn value(app: &App, name: &str) -> String {
    match app.tabs[app.active].pdf.form_field(name).unwrap().value {
        FieldValue::Text(t) => t,
        v => panic!("{name}: {v:?}"),
    }
}

/// Scroll the inspector to its foot, the pointer in it, so the format, calculation and check
/// are in view, and a text field's last rows.
pub(super) fn to_foot(app: &mut App, ctx: &egui::Context) {
    let tree = settled_at(app, ctx, 1400.0);
    let on_screen = inspector_nodes(&tree).into_iter().find_map(|n| {
        let b = n.bounds()?;
        let at = egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
        (at.y > 0.0 && at.y < TEST_HEIGHT).then_some(at)
    });
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -4000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: NONE,
    };
    let at = egui::Event::PointerMoved(on_screen.expect("the inspector"));
    window(app, ctx, 1400.0, vec![at, wheel]);
    settled_at(app, ctx, 1400.0);
}

/// Click the box called `name`, type `text` over what it holds, and leave it with Enter: the
/// window as it then is.
fn type_in(ty: &Typist, app: &mut App, name: &str, text: &str) -> egui::accesskit::TreeUpdate {
    let tree = ty.pause(app);
    ty.click(app, middle(&tree, name));
    ty.key(app, Key::A, egui::Modifiers::COMMAND);
    match text {
        "" => _ = ty.key(app, Key::Backspace, NONE),
        _ => ty.text(app, text),
    }
    ty.key(app, Key::Enter, NONE);
    ty.pause(app)
}

/// Format > Number is kept at once, one undo step, with an example of how the field shows a
/// value; its separators chosen, and a currency typed then placed after the number, an undo
/// step each, the example following; Undo takes the last back alone. A date's format chosen
/// or typed is kept; emptied, it waits with a note.
#[test]
fn a_format_chosen_in_the_inspector_is_kept_with_an_example() {
    let (ctx, _) = paragraphs::new_app();
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    let id = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    select(&mut app, &ctx, 0, id);
    let before = steps(&app);
    let number = |sep, currency: &str, before| {
        Setting::Standard(Format::Number(NumberFormat {
            decimals: 2,
            sep,
            neg: 0,
            currency: currency.into(),
            before,
        }))
    };
    to_foot(&mut app, &ctx);
    choose(&mut app, &ctx, "Format", "Number");
    assert_eq!(scripts(&app, id).format, number(0, "", true));
    assert_eq!(steps(&app), before + 1, "one undo step");
    let tree = settle(&mut app, &ctx);
    assert!(shown(&tree, "Shown as 1,234.50").is_some(), "no example");

    to_foot(&mut app, &ctx);
    choose(&mut app, &ctx, "Separators", "1.234,56");
    assert_eq!(scripts(&app, id).format, number(2, "", true));
    let tree = ty.pause(&mut app);
    ty.click(&mut app, middle(&tree, "Currency"));
    ty.text(&mut app, "€");
    assert_eq!(
        scripts(&app, id).format,
        number(2, "", true),
        "kept while typing"
    );
    ty.key(&mut app, Key::Enter, NONE);
    ty.pause(&mut app);
    assert_eq!(scripts(&app, id).format, number(2, "€", true));
    to_foot(&mut app, &ctx);
    choose(&mut app, &ctx, "Currency placed", "After, with a space");
    assert_eq!(scripts(&app, id).format, number(2, " €", false));
    assert_eq!(steps(&app), before + 4, "one undo step each");
    let tree = settle(&mut app, &ctx);
    assert!(shown(&tree, "Shown as 1.234,50 €").is_some(), "no example");
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(scripts(&app, id).format, number(2, "€", true), "not undone");

    to_foot(&mut app, &ctx);
    choose(&mut app, &ctx, "Format", "Date");
    let date = |d: &str| Setting::Standard(Format::Date(d.into()));
    assert_eq!(scripts(&app, id).format, date("yyyy-mm-dd"));
    to_foot(&mut app, &ctx);
    type_in(&ty, &mut app, "Date format of its own", "dd/mm/yyyy");
    assert_eq!(scripts(&app, id).format, date("dd/mm/yyyy"));
    let tree = type_in(&ty, &mut app, "Date format of its own", "");
    assert!(
        shown(&tree, "A format can't be empty.").is_some(),
        "not said"
    );
    assert_eq!(scripts(&app, id).format, date("dd/mm/yyyy"), "kept empty");
    assert!(matches!(app.dialog, Dialog::None), "refused by core");
}

/// Calculate > Sum of fields waits for the fields to be ticked, the field itself not offered;
/// then it is kept and worked out at once, each field ticked one undo step; Undo takes the
/// last back with its value. Formula starts with the fields ticked added up; a formula typed
/// is kept on leaving its box when LimarePDF reads it and it names the form's fields but the
/// field itself, and worked out; otherwise a note says why, and the field keeps what it had.
#[test]
fn a_calculation_waits_for_its_fields_and_is_worked_out_at_once() {
    let (ctx, _) = paragraphs::new_app();
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    for y in [100.0, 150.0] {
        field(&mut app, &ctx, 0, NewField::Text, (100.0, y));
    }
    let total = field(&mut app, &ctx, 0, NewField::Text, (100.0, 200.0));
    let text = |s: &str| FieldValue::Text(s.into());
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.set_field("Text1", text("3"))?;
        p.set_field("Text2", text("4"))
    }));
    select(&mut app, &ctx, 0, total);
    let before = steps(&app);
    let calculated = |app: &App| scripts(app, total).calculate;
    let sum = |names: &[&str]| {
        let names = names.iter().map(|n| n.to_string()).collect();
        Setting::Standard(CalcSetting::Of(CalcKind::Sum, names))
    };
    to_foot(&mut app, &ctx);
    choose(&mut app, &ctx, "Calculate", "Sum of fields");
    assert_eq!(calculated(&app), Setting::None, "kept without fields");
    assert_eq!(steps(&app), before);
    let tree = settle(&mut app, &ctx);
    assert!(shown(&tree, "Tick the fields to work it out from.").is_some());
    assert_eq!(usable(&tree, "Text3"), None, "the field itself offered");
    click_in(&mut app, &ctx, "Text1");
    assert_eq!(calculated(&app), sum(&["Text1"]));
    assert_eq!(value(&app, "Text3"), "3");
    click_in(&mut app, &ctx, "Text2");
    assert_eq!(calculated(&app), sum(&["Text1", "Text2"]));
    assert_eq!(value(&app, "Text3"), "7");
    assert_eq!(steps(&app), before + 2, "one undo step each");
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(calculated(&app), sum(&["Text1"]), "not undone");
    assert_eq!(value(&app, "Text3"), "3", "its value not undone");
    run(&mut app, &ctx, Act::Redo);

    let formula = |f: &str| Setting::Standard(CalcSetting::Formula(f.into()));
    to_foot(&mut app, &ctx);
    choose(&mut app, &ctx, "Calculate", "Formula");
    assert_eq!(calculated(&app), formula("Text1 + Text2"));
    assert_eq!(steps(&app), before + 3);
    let refused = [
        (
            "Text1 * Text2 -",
            "LimarePDF can't read this formula: it ends where a field or a number should come.",
        ),
        ("Text1 * Total", "There is no field named \"Total\"."),
        ("Text3 + 1", "A field can't be worked out from itself."),
    ];
    for (typed, said) in refused {
        to_foot(&mut app, &ctx);
        let tree = type_in(&ty, &mut app, "Formula", typed);
        assert!(shown(&tree, said).is_some(), "{typed}: not said");
        assert_eq!(calculated(&app), formula("Text1 + Text2"), "{typed}: kept");
        assert!(
            matches!(app.dialog, Dialog::None),
            "{typed}: refused by core"
        );
    }
    to_foot(&mut app, &ctx);
    type_in(&ty, &mut app, "Formula", "(Text1 + 2) * Text2");
    assert_eq!(calculated(&app), formula("(Text1 + 2) * Text2"));
    assert_eq!(value(&app, "Text3"), "20");
    assert_eq!(steps(&app), before + 4);
    to_foot(&mut app, &ctx);
    choose(&mut app, &ctx, "Calculate", "None");
    assert_eq!(calculated(&app), Setting::None);
    assert_eq!(value(&app, "Text3"), "20", "its value taken away");
}

/// Check > A number in a range is kept at once, from 0, and ticking At most gives it an end
/// of 100; a range with no end, or its ends the wrong way round, waits with a note saying
/// why. Typed in with the Read tool, a number outside the range kept is refused.
#[test]
fn a_range_is_kept_when_it_can_be_and_checks_what_is_typed() {
    let (ctx, _) = paragraphs::new_app();
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    let id = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    select(&mut app, &ctx, 0, id);
    let before = steps(&app);
    let range = |min, max| Setting::Standard(Validate::Range { min, max });
    to_foot(&mut app, &ctx);
    choose(&mut app, &ctx, "Check", "A number in a range");
    assert_eq!(scripts(&app, id).check, range(Some(0.0), None));
    to_foot(&mut app, &ctx);
    click_in(&mut app, &ctx, "At most");
    assert_eq!(scripts(&app, id).check, range(Some(0.0), Some(100.0)));
    assert_eq!(steps(&app), before + 2, "one undo step each");

    // Its ends as a spin box sets them.
    let set = |app: &mut App, min, max| {
        let typed = app.tabs[0].ed.typed_field().expect("the inspector");
        let KindProperties::Text { scripts, .. } = &mut typed.kind else {
            panic!("not a text field");
        };
        scripts.check = range(min, max);
        settle(app, &ctx)
    };
    let waits = [
        (None, None, "Tick at least one end of the range."),
        (
            Some(60.0),
            Some(50.0),
            "The smallest number is more than the largest.",
        ),
    ];
    for (min, max, said) in waits {
        let tree = set(&mut app, min, max);
        assert!(shown(&tree, said).is_some(), "{min:?} to {max:?}: not said");
        let kept = range(Some(0.0), Some(100.0));
        assert_eq!(scripts(&app, id).check, kept, "{min:?} to {max:?}: kept");
    }
    set(&mut app, None, Some(50.0));
    assert_eq!(scripts(&app, id).check, range(None, Some(50.0)));
    assert_eq!(steps(&app), before + 3);

    run(&mut app, &ctx, Act::Tool(Tool::Read));
    ty.click_field(&mut app, "Text1", 0);
    ty.text(&mut app, "75");
    ty.key(&mut app, Key::Enter, NONE);
    let tree = ty.pause(&mut app);
    let said = "This field takes a number of at most 50.";
    assert!(shown(&tree, said).is_some(), "not refused");
    assert_eq!(value(&app, "Text1"), "");
}

/// A field's own format script is offered as Its own script, said to be kept, and kept as it
/// is when another of its properties changes.
#[test]
fn a_fields_own_script_is_kept_as_it_is() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let id = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    let js = Object::string_literal("event.value = event.value + '!';");
    let own: Object = dictionary! { "F" => dictionary! { "S" => "JavaScript", "JS" => js } }.into();
    assert!(app.tabs[0].edit(&ctx, |p| {
        p.doc.get_dictionary_mut(id)?.set("AA", own.clone());
        Ok(())
    }));
    select(&mut app, &ctx, 0, id);
    to_foot(&mut app, &ctx);
    let tree = settle(&mut app, &ctx);
    let said = "Set by a script of its own, kept as it is.";
    assert!(shown(&tree, said).is_some(), "not said");
    assert_eq!(scripts(&app, id).format, Setting::Own);

    let typed = app.tabs[0].ed.typed_field().expect("the inspector");
    typed.description = "Shown with a !".into();
    settle(&mut app, &ctx);
    assert_eq!(props(&app, id).description, "Shown with a !");
    let pdf = &app.tabs[0].pdf;
    let aa = pdf.doc.get_dictionary(id).unwrap().get(b"AA").unwrap();
    assert_eq!(*aa, own, "its script changed");
}
