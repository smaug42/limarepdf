//! #231's stage 3: a form field's properties in the inspector, each change one undo step, typing
//! kept on leaving or before a command, a locked field greyed but Locked; right-click Use this
//! look for new fields; the Form fields view (by page in tab order, a click selects, a drag
//! reorders, Order by rows or columns, the fields numbered while it is open); Tab while
//! filling in the form's order.

use super::align::{click_item, listed};
use super::*;
use limarepdf_core::{
    Align, BorderStyle, ButtonAction, ButtonMark, ButtonStep, CalcKind, CalcSetting, FieldFont,
    FieldLock, FieldProperties, FieldValue, Format, KindProperties, LockAction, NewField,
    NumberFormat, ResetFields, Setting, ShowHide, Shown, Validate,
};

pub(super) type Id = (u32, u16);

/// Run `act`, then let the window carry it out.
fn run(app: &mut App, ctx: &egui::Context, act: Act) {
    app.act(ctx, act);
    settle(app, ctx);
}

/// The undo steps of the tab in front.
fn steps(app: &App) -> usize {
    app.tabs[app.active].history().1
}

/// Make a field of `kind` on page `page` of the tab in front, through core: its top left
/// corner at `(x, y)`, of the tools' usual size for its kind.
pub(super) fn field(
    app: &mut App,
    ctx: &egui::Context,
    page: usize,
    kind: NewField,
    at: (f32, f32),
) -> Id {
    let (x, y) = at;
    let (w, h) = match kind {
        NewField::Checkbox | NewField::Radio => (14.0, 14.0),
        NewField::List => (144.0, 66.0),
        NewField::Signature => (180.0, 44.0),
        _ => (144.0, 22.0),
    };
    let rect = [x, y, x + w, y + h];
    let mut id = None;
    let t = &mut app.tabs[app.active];
    assert!(t.edit(ctx, |p| {
        id = Some(p.add_form_field(page, kind, rect, None)?);
        Ok(())
    }));
    id.unwrap()
}

pub(super) fn props(app: &App, id: Id) -> FieldProperties {
    app.tabs[app.active].pdf.field_properties(id).unwrap()
}

/// Select field `id` on `page` with the arrow: its properties in the inspector.
pub(super) fn select(app: &mut App, ctx: &egui::Context, page: usize, id: Id) {
    run(app, ctx, Act::Tool(Tool::Select));
    app.tabs[app.active].ed.selection = Selection::one_field(page, id);
    settle(app, ctx);
}

/// The control called `name` in the inspector (the band has a Font of its own, for text): its
/// middle, and whether it can be used.
pub(super) fn in_inspector(
    tree: &egui::accesskit::TreeUpdate,
    name: &str,
) -> Option<(egui::Pos2, bool)> {
    let n = (inspector_nodes(tree).into_iter()).find(|n| n.label() == Some(name))?;
    let b = n.bounds()?;
    let at = egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
    Some((at, !n.is_disabled()))
}

/// Whether the control called `name` in the inspector can be used; `None` when there is none.
pub(super) fn usable(tree: &egui::accesskit::TreeUpdate, name: &str) -> Option<bool> {
    in_inspector(tree, name).map(|(_, on)| on)
}

/// Click the control called `name` in the inspector, as a user does.
pub(super) fn click_in(app: &mut App, ctx: &egui::Context, name: &str) {
    let tree = settled_at(app, ctx, 1400.0);
    let (p, _) = in_inspector(&tree, name).unwrap_or_else(|| panic!("no {name}"));
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    window(app, ctx, 1400.0, vec![press(p, true)]);
    window(app, ctx, 1400.0, vec![press(p, false)]);
    settle(app, ctx);
}

/// Choose `item` in the inspector's list called `list`, as a user does.
pub(super) fn choose(app: &mut App, ctx: &egui::Context, list: &str, item: &str) {
    click_in(app, ctx, list);
    click_named(app, ctx, item);
    settle(app, ctx);
}

/// Where the panel edge called `name` is across the window, drawn again.
fn edge(app: &mut App, ctx: &egui::Context, name: &str) -> f32 {
    let tree = window(app, ctx, 1400.0, vec![]);
    let (at, _) = node(&tree, name).expect("the edge");
    at.center().x
}

/// The tab order of page `page` of the tab in front.
fn order(app: &App, page: usize) -> Vec<Id> {
    app.tabs[app.active].pdf.tab_order(page)
}

/// Each property changed in the inspector is kept once nothing is being changed: one undo
/// step each, read back from the field as set, Undo taking it back alone and Redo bringing
/// it again.
#[test]
fn each_property_set_in_the_inspector_is_one_undo_step() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let text = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    let check = field(&mut app, &ctx, 0, NewField::Checkbox, (100.0, 150.0));
    let radio = field(&mut app, &ctx, 0, NewField::Radio, (100.0, 200.0));
    let drop = field(&mut app, &ctx, 0, NewField::Dropdown, (100.0, 250.0));
    let list = field(&mut app, &ctx, 0, NewField::List, (100.0, 300.0));
    let pair = |v: &str, t: &str| (v.to_string(), t.to_string());
    let options = move || vec![pair("ca", "Canada"), pair("fr", "France")];
    type Change = Box<dyn Fn(&mut FieldProperties)>;
    let changes: Vec<(Id, &str, Change)> = vec![
        (text, "name", Box::new(|p| p.name = "Surname".into())),
        (
            text,
            "description",
            Box::new(|p| p.description = "Your family name".into()),
        ),
        (text, "required", Box::new(|p| p.required = true)),
        (text, "read only", Box::new(|p| p.read_only = true)),
        (text, "shown", Box::new(|p| p.shown = Shown::ScreenOnly)),
        (
            text,
            "default",
            Box::new(|p| p.default = FieldValue::Text("Smith".into())),
        ),
        (text, "font", Box::new(|p| p.look.font = FieldFont::Courier)),
        (text, "size", Box::new(|p| p.look.size = 14.0)),
        (
            text,
            "text colour",
            Box::new(|p| p.look.text_color = [0.0, 0.0, 1.0]),
        ),
        (
            text,
            "border",
            Box::new(|p| p.look.border_color = Some([1.0, 0.0, 0.0])),
        ),
        (
            text,
            "background",
            Box::new(|p| p.look.fill_color = Some([1.0, 1.0, 0.5])),
        ),
        (
            text,
            "border width",
            Box::new(|p| p.look.border_width = 2.0),
        ),
        (
            text,
            "border style",
            Box::new(|p| p.look.border_style = BorderStyle::Dashed),
        ),
        (text, "alignment", Box::new(|p| p.look.align = Align::Right)),
        (
            text,
            "character boxes",
            Box::new(|p| {
                p.kind = KindProperties::Text {
                    multiline: false,
                    password: false,
                    max_len: Some(5),
                    comb: true,
                    spelling: true,
                    scrolls: true,
                    scripts: Default::default(),
                }
            }),
        ),
        (
            text,
            "check spelling",
            Box::new(|p| {
                if let KindProperties::Text { spelling, .. } = &mut p.kind {
                    *spelling = false;
                }
            }),
        ),
        (
            text,
            "scroll long text",
            Box::new(|p| {
                if let KindProperties::Text { scrolls, .. } = &mut p.kind {
                    *scrolls = false;
                }
            }),
        ),
        (
            check,
            "mark",
            Box::new(|p| {
                if let KindProperties::Checkbox { mark, .. } = &mut p.kind {
                    *mark = ButtonMark::Cross;
                }
            }),
        ),
        (
            check,
            "value when ticked",
            Box::new(|p| {
                if let KindProperties::Checkbox { export, .. } = &mut p.kind {
                    *export = "Agreed".into();
                }
            }),
        ),
        (
            check,
            "ticked by default",
            Box::new(|p| p.default = FieldValue::Check(true)),
        ),
        (
            radio,
            "choice",
            Box::new(|p| {
                if let KindProperties::Radio { choice, .. } = &mut p.kind {
                    *choice = "Red".into();
                }
            }),
        ),
        (
            drop,
            "options",
            Box::new(move |p| {
                p.kind = KindProperties::Dropdown {
                    options: options(),
                    editable: true,
                    spelling: true,
                }
            }),
        ),
        (
            drop,
            "check spelling",
            Box::new(|p| {
                if let KindProperties::Dropdown { spelling, .. } = &mut p.kind {
                    *spelling = false;
                }
            }),
        ),
        (
            list,
            "options",
            Box::new(move |p| {
                p.kind = KindProperties::List {
                    options: options(),
                    multi: true,
                }
            }),
        ),
        (text, "locked", Box::new(|p| p.locked = true)),
    ];
    for (id, what, change) in changes {
        select(&mut app, &ctx, 0, id);
        let before = steps(&app);
        let mut want = props(&app, id);
        change(&mut want);
        let typed = app.tabs[0].ed.typed_field();
        change(typed.unwrap_or_else(|| panic!("{what}: not in the inspector")));
        settle(&mut app, &ctx);
        assert_eq!(props(&app, id), want, "{what}");
        assert_eq!(steps(&app), before + 1, "{what}: one undo step");
        run(&mut app, &ctx, Act::Undo);
        assert_ne!(props(&app, id), want, "{what}: not undone");
        run(&mut app, &ctx, Act::Redo);
        assert_eq!(props(&app, id), want, "{what}: not redone");
    }
}

/// The inspector keeps its width whatever kind of field is selected, with every row it can
/// have shown (a size, a border, a background, a character limit, options, a text field's
/// format, calculation and check): no row is wider than the panel, which would widen it and
/// move the page under the pointer. A long formula is on several lines, seen whole.
#[test]
fn the_inspector_keeps_its_width_for_each_kind_of_field() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let mut app = app_with(&ctx, 1);
    let start = edge(&mut app, &ctx, "Inspector width");
    // A field a calculation is worked out from, with a long name with no space to wrap at.
    let long = "ApplicantPostalCodeNewfoundlandAndLabradorSecondLine";
    let named = field(&mut app, &ctx, 0, NewField::Text, (300.0, 40.0));
    let mut p = props(&app, named);
    p.name = long.into();
    assert!(app.tabs[0].edit(&ctx, |pdf| pdf.set_field_properties(named, &p)));
    let kinds = [
        NewField::Text,
        NewField::Checkbox,
        NewField::Radio,
        NewField::Dropdown,
        NewField::List,
        NewField::Button,
        NewField::Signature,
        NewField::Text,
    ];
    for (k, kind) in kinds.into_iter().enumerate() {
        let y = 100.0 + 70.0 * k as f32;
        let id = field(&mut app, &ctx, 0, kind, (100.0, y));
        let mut p = props(&app, id);
        p.look.size = 12.0;
        p.look.border_color = Some([0.0; 3]);
        p.look.fill_color = Some([1.0; 3]);
        let formula = format!("({long} + 1234567.89) * 3 - {long} / 5");
        match &mut p.kind {
            // The last text field worked out by a formula naming that field twice.
            KindProperties::Text { scripts, .. } if k > 0 => {
                scripts.calculate = Setting::Standard(CalcSetting::Formula(formula));
            }
            // A format, a calculation and a check, each with its most rows: a currency
            // placed, the fields ticked, a range.
            KindProperties::Text {
                max_len, scripts, ..
            } => {
                *max_len = Some(10);
                scripts.format = Setting::Standard(Format::Number(NumberFormat {
                    decimals: 2,
                    sep: 4,
                    neg: 3,
                    currency: "CAD ".into(),
                    before: true,
                }));
                let of = CalcSetting::Of(CalcKind::Sum, vec![long.into()]);
                scripts.calculate = Setting::Standard(of);
                scripts.check = Setting::Standard(Validate::Range {
                    min: Some(-1234567.0),
                    max: Some(1234567.0),
                });
            }
            KindProperties::Dropdown { options, .. } | KindProperties::List { options, .. } => {
                *options = vec![
                    ("Newfoundland".into(), "Newfoundland and Labrador".into()),
                    ("Ontario".into(), "Ontario".into()),
                ];
            }
            // Each kind of action, with what it takes: fields ticked, a page, a long
            // address, a file.
            KindProperties::Button { label, actions, .. } => {
                *label = "Clear the whole form and start again".into();
                let long = "https://example.org/forms/newfoundland-and-labrador/help";
                let names = vec!["Text1".to_string(), "Dropdown1".to_string()];
                let hide = ShowHide {
                    hide: true,
                    fields: names.clone(),
                    annots: Vec::new(),
                };
                *actions = [
                    ButtonAction::Reset(ResetFields::AllBut(names)),
                    ButtonAction::ShowHide(hide),
                    ButtonAction::Page(0),
                    ButtonAction::Uri(long.into()),
                    ButtonAction::Print,
                    ButtonAction::Import("answers-from-last-year.xfdf".into()),
                ]
                .into_iter()
                .map(ButtonStep::new)
                .collect();
            }
            _ => {}
        }
        assert!(app.tabs[0].edit(&ctx, |pdf| pdf.set_field_properties(id, &p)));
        select(&mut app, &ctx, 0, id);
        for _ in 0..3 {
            let wider = start - edge(&mut app, &ctx, "Inspector width");
            assert!(wider.abs() < 1.0, "{kind:?}: widened by {wider}");
        }
        // The formula on several lines, seen whole.
        if kind == NewField::Text && k > 0 {
            let tree = settled_at(&mut app, &ctx, 1400.0);
            let (b, _) = node(&tree, "Formula").expect("the formula");
            assert!(b.height() > 40.0, "on one line: {b:?}");
        }
    }
}

/// Ticking Required, and choosing where the field is shown and its font in their lists:
/// each changes the field at once, one undo step each.
#[test]
fn ticks_and_lists_in_the_inspector_change_the_field_at_once() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let id = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    select(&mut app, &ctx, 0, id);
    let before = steps(&app);
    click_in(&mut app, &ctx, "Required");
    assert!(props(&app, id).required, "not required");
    assert_eq!(steps(&app), before + 1);
    choose(&mut app, &ctx, "Shown", "On screen only");
    assert_eq!(props(&app, id).shown, Shown::ScreenOnly);
    choose(&mut app, &ctx, "Font", "Courier");
    assert_eq!(props(&app, id).look.font, FieldFont::Courier);
    assert_eq!(steps(&app), before + 3);
}

/// Whether the inspector shows a line holding `text`.
fn inspector_says(tree: &egui::accesskit::TreeUpdate, text: &str) -> bool {
    inspector_nodes(tree).into_iter().any(|n| {
        let has = |s: Option<&str>| s.is_some_and(|s| s.contains(text));
        has(n.label()) || has(n.value())
    })
}

/// A signature field's When signed, lock (#429): chosen in its inspector, the fields ticked
/// (the field itself not among them), each change one undo step and undone as one; a line
/// when another signature field is locked with them, as it can't be signed after.
#[test]
fn what_signing_a_field_locks_is_chosen_in_its_inspector() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    let sig = field(&mut app, &ctx, 0, NewField::Signature, (100.0, 200.0));
    field(&mut app, &ctx, 0, NewField::Signature, (100.0, 300.0));
    select(&mut app, &ctx, 0, sig);
    let lock = |app: &App| match props(app, sig).kind {
        KindProperties::Signature { lock } => lock,
        k => panic!("{k:?}"),
    };
    let some = |action, fields: &[&str]| {
        Some(FieldLock {
            action,
            fields: fields.iter().map(|f| f.to_string()).collect(),
            permissions: None,
        })
    };
    let locked = "can't be signed after it";
    let menu = "When signed, lock";
    let both = ["Text1", "Signature2"];
    assert_eq!(lock(&app), None);
    // Under its name, its list takes the panel's width, as Shown's does: beside its name, it
    // was left too narrow to show its choice ("Nothing" cut to "…").
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let width = |name: &str| {
        use egui::accesskit::{Node, Role};
        let list = |n: &&Node| n.role() == Role::ComboBox && n.label() == Some(name);
        let n = inspector_nodes(&tree).into_iter().find(list);
        let b = n.and_then(|n| n.bounds());
        b.map_or(0.0, |b| b.x1 - b.x0)
    };
    let (ours, shown) = (width(menu), width("Shown"));
    let wide = shown > 100.0 && ours > shown - 1.0;
    assert!(wide, "{ours} beside Shown's {shown}");
    let before = steps(&app);

    choose(&mut app, &ctx, menu, "Only the fields ticked");
    assert_eq!(lock(&app), some(LockAction::Include, &[]));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(in_inspector(&tree, "Text1").is_some());
    let itself = in_inspector(&tree, "Signature1");
    assert!(itself.is_none(), "itself offered");
    assert!(!inspector_says(&tree, locked));
    click_in(&mut app, &ctx, "Text1");
    click_in(&mut app, &ctx, "Signature2");
    assert_eq!(lock(&app), some(LockAction::Include, &both));
    assert!(inspector_says(&settled_at(&mut app, &ctx, 1400.0), locked));
    assert_eq!(steps(&app), before + 3);

    choose(&mut app, &ctx, menu, "All but the fields ticked");
    assert_eq!(lock(&app), some(LockAction::Exclude, &both));
    assert!(!inspector_says(&settled_at(&mut app, &ctx, 1400.0), locked));
    choose(&mut app, &ctx, menu, "Every field");
    assert_eq!(lock(&app), some(LockAction::All, &[]));
    assert!(inspector_says(&settled_at(&mut app, &ctx, 1400.0), locked));
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(lock(&app), some(LockAction::Exclude, &both));
    choose(&mut app, &ctx, menu, "Nothing");
    assert_eq!(lock(&app), None);
    assert_eq!(steps(&app), before + 5);
}

/// Typed in the inspector, a description is kept on leaving its box (here by a click on the
/// page), and a name before a command; one undo step each, nothing kept while typing.
#[test]
fn typing_in_the_inspector_is_kept_on_leaving_or_before_a_command() {
    let (ctx, _) = paragraphs::new_app();
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    let id = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    select(&mut app, &ctx, 0, id);
    let tree = ty.pause(&mut app);
    ty.click(&mut app, middle(&tree, "Description"));
    ty.text(&mut app, "Your family name");
    assert_eq!(props(&app, id).description, "", "kept while typing");
    let before = steps(&app);
    let (min, k) = ty.page(&mut app);
    ty.click(&mut app, min + egui::vec2(400.0, 600.0) * k);
    assert_eq!(props(&app, id).description, "Your family name");
    assert_eq!(steps(&app), before + 1, "one undo step");

    select(&mut app, &ctx, 0, id);
    let tree = ty.pause(&mut app);
    ty.click(&mut app, middle(&tree, "Name"));
    ty.key(&mut app, Key::A, egui::Modifiers::COMMAND);
    ty.text(&mut app, "Surname");
    assert_eq!(props(&app, id).name, "Text1", "kept while typing");
    run(&mut app, &ctx, Act::RotR);
    assert_eq!(props(&app, id).name, "Surname", "not kept before Rotate");
}

/// A locked field's properties are greyed, but Locked, which unlocks it; a signed signature
/// field's are all greyed, why said.
#[test]
fn a_locked_field_is_greyed_but_locked_and_a_signed_one_all_greyed() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let id = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    select(&mut app, &ctx, 0, id);
    let tree = settle(&mut app, &ctx);
    let others = ["Name", "Description", "Required", "Read only"];
    let others = others.into_iter().chain(["Shown", "Font"]);
    for name in others.clone().chain(["Locked"]) {
        assert_eq!(usable(&tree, name), Some(true), "{name}");
    }
    run(&mut app, &ctx, Act::LockField);
    assert!(props(&app, id).locked);
    let tree = settle(&mut app, &ctx);
    for name in others {
        assert_eq!(usable(&tree, name), Some(false), "{name} not greyed");
    }
    assert_eq!(usable(&tree, "Locked"), Some(true), "Locked greyed");
    click_in(&mut app, &ctx, "Locked");
    assert!(!props(&app, id).locked, "still locked");

    let t = &mut app.tabs[0];
    let mut sig = None;
    assert!(t.edit(&ctx, |p| {
        let rect = [100.0, 300.0, 280.0, 344.0];
        let id = p.add_form_field(0, NewField::Signature, rect, None)?;
        let v = p.doc.add_object(lopdf::dictionary! { "Type" => "Sig" });
        p.doc.get_dictionary_mut(id)?.set("V", v);
        sig = Some(id);
        Ok(())
    }));
    select(&mut app, &ctx, 0, sig.unwrap());
    let tree = settle(&mut app, &ctx);
    for name in ["Name", "Required", "Locked", "Shown"] {
        assert_eq!(usable(&tree, name), Some(false), "{name} not greyed");
    }
    let said = (tree.nodes.iter())
        .any(|(_, n)| (n.label().or(n.value())).is_some_and(|l| l.contains("digital signature")));
    assert!(said, "why not said");
}

/// A drop-down list's options: Add option puts one at the end; up, down and Delete move and
/// remove one; each one undo step.
#[test]
fn options_are_added_moved_and_deleted() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let id = field(&mut app, &ctx, 0, NewField::Dropdown, (100.0, 100.0));
    select(&mut app, &ctx, 0, id);
    let options = |app: &App| match props(app, id).kind {
        KindProperties::Dropdown { options, .. } => options,
        k => panic!("{k:?}"),
    };
    let pair = |s: &str| (s.to_string(), s.to_string());
    let before = steps(&app);
    click_in(&mut app, &ctx, "Add option");
    click_in(&mut app, &ctx, "Add option");
    assert_eq!(options(&app), [pair("Option 1"), pair("Option 2")]);
    click_in(&mut app, &ctx, "Move option 2 up");
    assert_eq!(options(&app), [pair("Option 2"), pair("Option 1")]);
    click_in(&mut app, &ctx, "Delete option 1");
    assert_eq!(options(&app), [pair("Option 1")]);
    assert_eq!(steps(&app), before + 4);
}

/// A change core refuses (two options with one value) is said, and the inspector shows the
/// field as it is again.
#[test]
fn a_refused_change_is_said_and_the_field_read_again() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let id = field(&mut app, &ctx, 0, NewField::Dropdown, (100.0, 100.0));
    select(&mut app, &ctx, 0, id);
    let before = (props(&app, id), steps(&app));
    let typed = app.tabs[0].ed.typed_field().expect("the inspector");
    typed.kind = KindProperties::Dropdown {
        options: vec![("a".into(), "A".into()), ("a".into(), "B".into())],
        editable: false,
        spelling: true,
    };
    settle(&mut app, &ctx);
    assert_eq!((props(&app, id), steps(&app)), before, "changed");
    let Dialog::Message(title, said) = &app.dialog else {
        panic!("not said");
    };
    assert_eq!(title, "Error");
    assert!(said.contains("value of its own"), "{said}");
    app.dialog = Dialog::None;
    settle(&mut app, &ctx);
    let typed = app.tabs[0].ed.typed_field().expect("the inspector").clone();
    assert_eq!(typed, props(&app, id), "not read again");
}

/// Right-click a field, Use this look for new fields: its look is remembered for its kind,
/// and the next field of that kind made with its tool has it, still one undo step; another
/// kind keeps its own.
#[test]
fn use_this_look_for_new_fields_gives_it_to_the_next_of_its_kind() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let id = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    let t = &mut app.tabs[0];
    assert!(t.edit(&ctx, |p| {
        let mut f = p.field_properties(id)?;
        f.look.font = FieldFont::Courier;
        f.look.size = 14.0;
        f.look.border_color = Some([0.0, 0.0, 1.0]);
        f.look.fill_color = Some([1.0, 1.0, 0.5]);
        f.look.align = Align::Centre;
        p.set_field_properties(id, &f)
    }));
    let look = props(&app, id).look;
    run(&mut app, &ctx, Act::Tool(Tool::Select));
    let (min, k) = page_on_screen(&mut app, &ctx);
    let p = min + egui::vec2(172.0, 111.0) * k;
    let button = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    let events = vec![egui::Event::PointerMoved(p), button(true), button(false)];
    window(&mut app, &ctx, 1400.0, events);
    let tree = settle(&mut app, &ctx);
    assert!(listed(&tree, "Use this look for new fields"), "not offered");
    click_item(&mut app, &ctx, "Use this look for new fields");
    let kept = app.settings.field_look(NewField::Text).cloned();
    assert_eq!(kept.map(|l| l.look), Some(look.clone()), "not remembered");

    run(&mut app, &ctx, Act::Tool(Tool::Field(NewField::Text)));
    let before = steps(&app);
    click_page(&mut app, &ctx, (100.0, 300.0), false);
    let new = (app.tabs[0].ed.selection.field()).expect("the new field").1;
    assert_eq!(props(&app, new).look, look, "not given");
    assert_eq!(steps(&app), before + 1, "one undo step");
    run(&mut app, &ctx, Act::Tool(Tool::Field(NewField::Checkbox)));
    click_page(&mut app, &ctx, (100.0, 400.0), false);
    let other = (app.tabs[0].ed.selection.field()).expect("the checkbox").1;
    assert_eq!(props(&app, other).look.fill_color, None, "given it");
}

/// The Form fields view, after Comments on the strip and in Forms and sign: the fields by
/// page in tab order; a click selects one with the arrow and goes to its page.
#[test]
fn the_form_fields_view_lists_fields_by_page_in_tab_order() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    // The first made lower down: tab order isn't top to bottom.
    field(&mut app, &ctx, 0, NewField::Text, (100.0, 300.0));
    field(&mut app, &ctx, 0, NewField::Checkbox, (100.0, 100.0));
    let third = field(&mut app, &ctx, 1, NewField::Text, (100.0, 100.0));
    let long = field(&mut app, &ctx, 1, NewField::Text, (100.0, 200.0));
    let mut p = props(&app, long);
    p.name = "Family name as it is written in the passport".into();
    assert!(app.tabs[0].edit(&ctx, |pdf| pdf.set_field_properties(long, &p)));
    // As wide as the other side views, a long name cut short.
    run(&mut app, &ctx, Act::Comments);
    let comments = edge(&mut app, &ctx, "Side panel width");
    assert_eq!(crate::menu::category(Act::FormFieldsView), "Forms and sign");
    run(&mut app, &ctx, Act::FormFieldsView);
    assert_eq!(app.tabs[0].side, Side::FormFields);
    for _ in 0..3 {
        let wider = edge(&mut app, &ctx, "Side panel width") - comments;
        assert!(wider.abs() < 1.0, "widened by {wider}");
    }
    let tree = settle(&mut app, &ctx);
    let y = |name: &str| node(&tree, name).expect(name).0.min.y;
    assert!(y("Text1") < y("Checkbox1"), "not in tab order");
    assert!(y("Checkbox1") < y("Text2"), "not by page");
    click_named(&mut app, &ctx, "Text2");
    settle(&mut app, &ctx);
    assert_eq!(app.tabs[0].ed.selection.field(), Some((1, third)));
    assert_eq!(app.tabs[0].ed.tool, Tool::Select);
    assert_eq!(app.tabs[0].current, 1, "not its page");
}

/// The pages' view on screen, top to bottom: the span of their scroll bar, the tallest.
pub(super) fn view_span(tree: &egui::accesskit::TreeUpdate) -> (f32, f32) {
    let bars = (tree.nodes.iter()).filter(|(_, n)| n.role() == egui::accesskit::Role::ScrollBar);
    let spans = bars.filter_map(|(_, n)| n.bounds());
    let tallest = spans.max_by(|a, b| a.height().total_cmp(&b.height()));
    let b = tallest.expect("no scroll bar");
    (b.y0 as f32, b.y1 as f32)
}

/// Where box `b` (page points, y down) on page `page` of a Letter-wide document is on
/// screen, top to bottom.
pub(super) fn box_span(tree: &egui::accesskit::TreeUpdate, page: usize, b: [f32; 4]) -> (f32, f32) {
    let name = format!("Page {}", page + 1);
    let pages = (tree.nodes.iter()).filter(|(_, n)| n.label() == Some(name.as_str()));
    let widest = pages.filter_map(|(_, n)| n.bounds());
    let p = widest.max_by(|a, b| a.width().total_cmp(&b.width()));
    let p = p.expect("the page");
    let k = (p.width() / 612.0) as f32;
    (p.y0 as f32 + b[1] * k, p.y0 as f32 + b[3] * k)
}

/// Whether box `b` on page `page` is in the pages' view.
pub(super) fn in_view(tree: &egui::accesskit::TreeUpdate, page: usize, b: [f32; 4]) -> bool {
    let ((top, bottom), (y0, y1)) = (view_span(tree), box_span(tree, page, b));
    top <= y0 && y1 <= bottom
}

/// Field `name`'s box, in page points.
fn field_box(app: &App, name: &str) -> [f32; 4] {
    super::form_making::widget(app, name).1
}

/// #460: a click on a field in the Form fields view brings it into view only as far as it
/// must: one low on a page partly on screen comes up from the bottom (its page's top isn't
/// put at the view's top); one in view stays put; one on a page off screen comes in near
/// the top. Failed first on the old code: the field low on page 2 was below the view.
#[test]
fn a_field_clicked_in_the_view_is_brought_into_view() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    field(&mut app, &ctx, 1, NewField::Text, (100.0, 700.0));
    field(&mut app, &ctx, 1, NewField::Text, (100.0, 600.0));
    run(&mut app, &ctx, Act::FormFieldsView);
    // Page 1's foot at the bottom of the view, page 2's top under it.
    app.tabs[0].reveal = Some((0, [0.0, 760.0, 10.0, 792.0]));
    let tree = settle(&mut app, &ctx);
    let [high, low, mid] = ["Text1", "Text2", "Text3"].map(|n| field_box(&app, n));
    let (_, bottom) = view_span(&tree);
    assert!(box_span(&tree, 1, low).0 > bottom, "Text2 in view already");

    click_named(&mut app, &ctx, "Text2");
    let tree = settle(&mut app, &ctx);
    assert!(in_view(&tree, 1, low), "Text2 not in view");
    let under = bottom - box_span(&tree, 1, low).1;
    assert!((under - 40.0).abs() < 2.0, "scrolled too far: {under}");
    assert_eq!(app.tabs[0].current, 1, "not its page");

    let before = box_span(&tree, 1, mid);
    click_named(&mut app, &ctx, "Text3");
    let tree = settle(&mut app, &ctx);
    assert_eq!(box_span(&tree, 1, mid), before, "scrolled");

    click_named(&mut app, &ctx, "Text1");
    let tree = settle(&mut app, &ctx);
    assert!(in_view(&tree, 0, high), "Text1 not in view");
    assert_eq!(app.tabs[0].current, 0, "not its page");
}

/// A field dragged in the view to below another on its page comes after it in the tab
/// order, one undo step.
#[test]
fn a_field_dragged_in_the_view_moves_in_its_pages_tab_order() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let a = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    let b = field(&mut app, &ctx, 0, NewField::Text, (100.0, 150.0));
    let c = field(&mut app, &ctx, 0, NewField::Text, (100.0, 200.0));
    run(&mut app, &ctx, Act::FormFieldsView);
    let tree = settle(&mut app, &ctx);
    let from = middle(&tree, "Text1");
    let last = node(&tree, "Text3").expect("Text3").0;
    let to = egui::pos2(from.x, last.max.y - 2.0);
    let before = steps(&app);
    let moved = |p| vec![egui::Event::PointerMoved(p)];
    window(&mut app, &ctx, 1400.0, moved(from));
    window(&mut app, &ctx, 1400.0, vec![press(from, true)]);
    for i in 1..=4 {
        let p = from + (to - from) * (i as f32 / 4.0);
        window(&mut app, &ctx, 1400.0, moved(p));
    }
    window(&mut app, &ctx, 1400.0, vec![press(to, false)]);
    settle(&mut app, &ctx);
    assert_eq!(order(&app, 0), [b, c, a]);
    assert_eq!(steps(&app), before + 1, "one undo step");
    run(&mut app, &ctx, Act::Undo);
    assert_eq!(order(&app, 0), [a, b, c]);
}

/// Order by rows and Order by columns order every page's fields where they are, as one undo
/// step.
#[test]
fn order_by_rows_or_columns_orders_every_page_in_one_step() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let text = |app: &mut App, page, x, y| field(app, &ctx, page, NewField::Text, (x, y));
    let right = text(&mut app, 0, 300.0, 100.0);
    let left = text(&mut app, 0, 100.0, 100.0);
    let under = text(&mut app, 0, 100.0, 200.0);
    let top = text(&mut app, 1, 300.0, 100.0);
    let low = text(&mut app, 1, 100.0, 300.0);
    run(&mut app, &ctx, Act::FormFieldsView);
    let orders = |app: &App| (order(app, 0), order(app, 1));
    let before = steps(&app);
    click_named(&mut app, &ctx, "Order by rows");
    settle(&mut app, &ctx);
    assert_eq!(orders(&app), (vec![left, right, under], vec![top, low]));
    assert_eq!(steps(&app), before + 1, "one undo step");
    click_named(&mut app, &ctx, "Order by columns");
    settle(&mut app, &ctx);
    assert_eq!(orders(&app), (vec![left, under, right], vec![low, top]));
    assert_eq!(steps(&app), before + 2, "one undo step");
}

/// While the view is open every field is outlined, whatever the tool, and numbered in its
/// page's tab order; the read tool outlines none once it is closed.
#[test]
fn fields_are_numbered_while_the_view_is_open() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    let low = field(&mut app, &ctx, 0, NewField::Text, (100.0, 300.0));
    let high = field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    let next = field(&mut app, &ctx, 1, NewField::Text, (100.0, 100.0));
    settle(&mut app, &ctx);
    assert!(!app.tabs[0].ed.outlining());
    run(&mut app, &ctx, Act::FormFieldsView);
    let t = &mut app.tabs[0];
    assert!(t.ed.outlining(), "not outlined");
    let numbers = [low, high, next].map(|id| t.ed.form.number(&t.pdf, id));
    assert_eq!(numbers, [Some(1), Some(2), Some(1)]);
    run(&mut app, &ctx, Act::Comments);
    assert!(!app.tabs[0].ed.outlining(), "outlined with the view closed");
}

/// Tab while filling goes through a page's fields in the form's order: a field put down
/// after another higher up comes after it.
#[test]
fn tab_while_filling_follows_the_forms_order() {
    let (ctx, _) = paragraphs::new_app();
    let mut app = app_with(&ctx, 1);
    field(&mut app, &ctx, 0, NewField::Text, (100.0, 300.0));
    field(&mut app, &ctx, 0, NewField::Text, (100.0, 100.0));
    settle(&mut app, &ctx);
    let typing = |app: &App| app.tabs[0].ed.form.typing_in().map(|(n, _)| n);
    run(&mut app, &ctx, Act::NextField);
    assert_eq!(typing(&app).as_deref(), Some("Text1"));
    run(&mut app, &ctx, Act::NextField);
    assert_eq!(typing(&app).as_deref(), Some("Text2"));
}
