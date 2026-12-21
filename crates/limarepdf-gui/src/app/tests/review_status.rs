//! #244: a comment's review status and ticks, as Acrobat's Set Status and check marks. The
//! inspector's Status menu and Tick box, with who set the status and when; each card's tick
//! box and status, the selected card's Set status, the cards' and the page's right-click
//! menus, the commands, and the Filter's Status section. Each change is one undo step, and a
//! tick is its maker's own: each person sees only theirs (the plan's Q1).

use super::form_props::{choose, click_in, in_inspector};
use super::review::{
    blank, calm, card, cards, click_card, click_on, comments_tab, listed, nearest, note, rect,
    right_click, select, steps, tap, test_ctx, tick, ticked, two_notes,
};
use super::*;
use egui::accesskit::{Role, Toggled, TreeUpdate};
use limarepdf_core::{Annot, ReviewState};

/// Sign comments `name`, as Your name for comments does: the setting, lent to the tabs.
fn name_me(app: &mut App, name: &str) {
    app.settings.author = Some(name.into());
    for t in &mut app.tabs {
        t.ed.author = name.into();
    }
}

/// Comment `id` of the tab in front, as the document has it now.
pub(super) fn annot(app: &App, id: (u32, u16)) -> Annot {
    app.tabs[app.active]
        .pdf
        .annotation(id)
        .expect("the comment")
}

/// Comment `id`'s statuses, newest first, each as its state and who set it.
fn statuses(app: &App, id: (u32, u16)) -> Vec<(ReviewState, String)> {
    (annot(app, id).status.into_iter())
        .map(|s| (s.state, s.by))
        .collect()
}

/// What the inspector's lines that start with `start` say, top to bottom (each label's, not
/// its text run's too).
fn inspector_lines(tree: &TreeUpdate, start: &str) -> Vec<String> {
    let mut lines: Vec<(f64, String)> = (inspector_nodes(tree).into_iter())
        .filter(|n| n.role() == Role::Label)
        .filter_map(|n| Some((n.bounds()?.y0, n.value()?.to_string())))
        .filter(|(_, v)| v.starts_with(start))
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines.into_iter().map(|(_, v)| v).collect()
}

/// Whether each tick box called Tick inside `area` is ticked, top to bottom.
fn ticks_in(tree: &TreeUpdate, area: egui::Rect) -> Vec<bool> {
    let mut boxes: Vec<(f32, bool)> = (tree.nodes.iter())
        .filter(|(_, n)| n.role() == Role::CheckBox && n.label() == Some("Tick"))
        .filter_map(|(_, n)| {
            let r = rect(n.bounds()?);
            let on = n.toggled() == Some(Toggled::True);
            area.contains(r.center()).then_some((r.top(), on))
        })
        .collect();
    boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
    boxes.into_iter().map(|(_, on)| on).collect()
}

/// Whether each card's tick box is ticked, top to bottom.
fn card_ticks(tree: &TreeUpdate) -> Vec<bool> {
    let cs = cards(tree);
    let each = |c: &super::review::Card| ticks_in(tree, c.rect);
    cs.iter().flat_map(each).collect()
}

/// Whether the inspector's Tick box is ticked; `None` when there is none.
fn inspector_tick(tree: &TreeUpdate) -> Option<bool> {
    (inspector_nodes(tree).into_iter())
        .find(|n| n.role() == Role::CheckBox && n.label() == Some("Tick"))
        .map(|n| n.toggled() == Some(Toggled::True))
}

/// The middle of comment `id` on page 1 of the tab in front, on screen.
pub(super) fn on_page(app: &mut App, ctx: &egui::Context, id: (u32, u16)) -> egui::Pos2 {
    let b = annot(app, id).bbox;
    let (min, k) = page_on_screen(app, ctx);
    min + egui::vec2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0) * k
}

/// A right-click at `p`, the window drawn 1400 points wide, then settled.
pub(super) fn right_click_at(app: &mut App, ctx: &egui::Context, p: egui::Pos2) -> TreeUpdate {
    let button = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Default::default(),
    };
    let right = vec![egui::Event::PointerMoved(p), button(true), button(false)];
    window(app, ctx, 1400.0, right);
    settle(app, ctx)
}

/// A click on the control called `name` nearest `p`, the window drawn 1400 points wide.
fn click_near(app: &mut App, ctx: &egui::Context, name: &str, p: egui::Pos2) -> TreeUpdate {
    let tree = settled_at(app, ctx, 1400.0);
    let at = nearest(&tree, name, p).unwrap_or_else(|| panic!("no {name}"));
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(at)]);
    window(app, ctx, 1400.0, vec![press(at, true)]);
    window(app, ctx, 1400.0, vec![press(at, false)]);
    settle(app, ctx)
}

/// The inspector's Status menu sets the selected comment's status, and its Tick box ticks
/// it, under the comment name, each one undo step; the status it has, chosen again, changes
/// nothing. Who set the status and when is said under the menu, the newest first. Undo takes
/// each back alone.
#[test]
fn the_inspector_sets_the_status_and_the_tick_each_as_one_step() {
    let ctx = test_ctx();
    let (mut app, one, _) = two_notes(&ctx);
    name_me(&mut app, "Bob");
    select(&mut app, &ctx, one);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(in_inspector(&tree, "Status").is_some(), "no Status menu");
    assert_eq!(inspector_tick(&tree), Some(false), "no Tick box, or ticked");
    assert!(inspector_lines(&tree, "Accepted").is_empty());
    let before = steps(&app);
    choose(&mut app, &ctx, "Status", "Accepted");
    assert_eq!(statuses(&app, one), [(ReviewState::Accepted, "Bob".into())]);
    assert_eq!(steps(&app), before + 1, "not one step");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let said = inspector_lines(&tree, "Accepted by Bob · ");
    assert_eq!(said.len(), 1, "who and when aren't said: {said:?}");
    click_in(&mut app, &ctx, "Tick");
    assert_eq!(annot(&app, one).ticked_by, ["Bob"]);
    assert_eq!(steps(&app), before + 2, "the tick isn't one step");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(inspector_tick(&tree), Some(true));
    // Another status: the newest first, the earlier one below it.
    choose(&mut app, &ctx, "Status", "Rejected");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let lines: Vec<String> = (inspector_lines(&tree, ""))
        .into_iter()
        .filter(|l| l.contains(" by Bob · "))
        .collect();
    let first = |l: &String| l.split(' ').next().unwrap_or_default().to_string();
    let order: Vec<String> = lines.iter().map(first).collect();
    assert_eq!(order, ["Rejected", "Accepted"], "{lines:?}");
    // Chosen again, it changes nothing.
    choose(&mut app, &ctx, "Status", "Rejected");
    assert_eq!(steps(&app), before + 3, "the same status made a step");
    // Undo, a step at a time.
    app.act(&ctx, Act::Undo);
    settle(&mut app, &ctx);
    assert_eq!(statuses(&app, one)[0].0, ReviewState::Accepted);
    app.act(&ctx, Act::Undo);
    settle(&mut app, &ctx);
    assert!(annot(&app, one).ticked_by.is_empty(), "the tick stayed");
    assert_eq!(statuses(&app, one).len(), 1);
    app.act(&ctx, Act::Undo);
    settle(&mut app, &ctx);
    assert!(statuses(&app, one).is_empty(), "the status stayed");
}

/// Q1: a tick is its maker's own. Ann's tick isn't Bob's: under Bob's comment name the card's
/// and the inspector's tick boxes show none, under Ann's they show hers.
#[test]
fn a_tick_is_its_makers_own() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = blank(1);
    let one = note(&mut pdf, 0, 100.0, "Walrus one", "Tester");
    pdf.set_ticked(one, true, "Ann").unwrap();
    let mut app = comments_tab(&ty, pdf);
    name_me(&mut app, "Bob");
    app.tabs[0].ed.selection = Selection::Annot { page: 0, id: one };
    let tree = calm(&mut app, &ty);
    assert_eq!(card_ticks(&tree), [false], "Bob sees Ann's tick");
    assert_eq!(inspector_tick(&tree), Some(false), "Bob sees Ann's tick");
    name_me(&mut app, "Ann");
    let tree = calm(&mut app, &ty);
    assert_eq!(card_ticks(&tree), [true], "Ann doesn't see her tick");
    assert_eq!(
        inspector_tick(&tree),
        Some(true),
        "Ann doesn't see her tick"
    );
}

/// Each card shows its comment's status and has its tick box, which ticks it at a click as
/// one undo step; the selected card has Set status beside Reply; a card's right-click menu
/// has Set status and Tick for its comment, selected or not.
#[test]
fn cards_show_the_status_and_set_it_and_the_tick() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = blank(1);
    let one = note(&mut pdf, 0, 100.0, "Walrus one", "Tester");
    let two = note(&mut pdf, 0, 300.0, "Walrus two", "Tester");
    pdf.set_status(one, ReviewState::Accepted, "Ann").unwrap();
    let mut app = comments_tab(&ty, pdf);
    name_me(&mut app, "Bob");
    let tree = calm(&mut app, &ty);
    let c = card(&tree, "Walrus one").expect("card one");
    assert!(c.name.contains(" · Accepted"), "{}", c.name);
    let c = card(&tree, "Walrus two").expect("card two");
    assert!(!c.name.contains("Accepted"), "{}", c.name);
    assert_eq!(card_ticks(&tree), [false, false], "a tick box each");
    // Card two's tick box.
    let before = steps(&app);
    let at = (tree.nodes.iter())
        .filter(|(_, n)| n.role() == Role::CheckBox && n.label() == Some("Tick"))
        .filter_map(|(_, n)| Some(rect(n.bounds()?).center()))
        .find(|p| c.rect.contains(*p))
        .expect("card two's tick box");
    let tree = tap(&mut app, &ty, at);
    assert_eq!(annot(&app, two).ticked_by, ["Bob"]);
    assert_eq!(steps(&app), before + 1, "not one step");
    assert_eq!(card_ticks(&tree), [false, true]);
    // Set status beside the selected card's Reply.
    click_card(&mut app, &ty, "Walrus two");
    let tree = click_on(&mut app, &ty, "Set status");
    let c = card(&tree, "Walrus two").expect("card two");
    let item = nearest(&tree, "Completed", c.rect.center()).expect("Completed");
    tap(&mut app, &ty, item);
    assert_eq!(
        statuses(&app, two),
        [(ReviewState::Completed, "Bob".into())]
    );
    assert_eq!(steps(&app), before + 2);
    // Card one's right-click menu, card two selected.
    let tree = calm(&mut app, &ty);
    let spot = card(&tree, "Walrus one").expect("card one").spot();
    let tree = right_click(&mut app, &ty, spot);
    let sub = nearest(&tree, "Set status", spot).expect("Set status in its menu");
    let tree = tap(&mut app, &ty, sub);
    let item = nearest(&tree, "Rejected", sub).expect("Rejected");
    tap(&mut app, &ty, item);
    assert_eq!(
        statuses(&app, one)[0],
        (ReviewState::Rejected, "Bob".into())
    );
    let tree = right_click(&mut app, &ty, spot);
    let item = nearest(&tree, "Tick", spot).expect("Tick in its menu");
    tap(&mut app, &ty, item);
    assert_eq!(annot(&app, one).ticked_by, ["Bob"]);
    assert_eq!(steps(&app), before + 4);
}

/// The Filter's Status section shows comments by their status (None for one never set or
/// taken off) and by whether they are ticked, by the comment name in use; Clear filters
/// shows them all again.
#[test]
fn the_filter_shows_comments_by_status_and_tick() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut pdf = blank(1);
    let one = note(&mut pdf, 0, 100.0, "Walrus one", "Tester");
    let two = note(&mut pdf, 0, 200.0, "Walrus two", "Tester");
    let three = note(&mut pdf, 0, 300.0, "Walrus three", "Tester");
    pdf.set_status(one, ReviewState::Accepted, "Ann").unwrap();
    pdf.set_status(three, ReviewState::Rejected, "Ann").unwrap();
    pdf.set_status(three, ReviewState::None, "Ann").unwrap();
    pdf.set_ticked(two, true, "Bob").unwrap();
    pdf.set_ticked(three, true, "Ann").unwrap();
    let mut app = comments_tab(&ty, pdf);
    name_me(&mut app, "Bob");
    let tree = super::review::open_filter(&mut app, &ty);
    let status = (tree.nodes.iter()).any(|(_, n)| n.value() == Some("Status"));
    assert!(status, "no Status heading");
    let names = [
        "None",
        "Accepted",
        "Cancelled",
        "Completed",
        "Rejected",
        "Ticked",
        "Not ticked",
    ];
    for name in names {
        assert_eq!(ticked(&tree, name, Role::CheckBox), Some(true), "{name}");
    }
    let tree = tick(&mut app, &ty, "Accepted", Role::CheckBox);
    assert_eq!(listed(&tree), ["Walrus two", "Walrus three"], "Accepted");
    let tree = tick(&mut app, &ty, "Not ticked", Role::CheckBox);
    assert_eq!(
        listed(&tree),
        ["Walrus two"],
        "Not ticked: only Bob's tick counts"
    );
    let tree = tick(&mut app, &ty, "Accepted", Role::CheckBox);
    assert_eq!(listed(&tree), ["Walrus two"], "Accepted again");
    let tree = tick(&mut app, &ty, "None", Role::CheckBox);
    assert!(listed(&tree).is_empty(), "None: {:?}", listed(&tree));
    let tree = tick(&mut app, &ty, "Clear filters", Role::Button);
    let all = ["Walrus one", "Walrus two", "Walrus three"];
    assert_eq!(listed(&tree), all, "Clear filters");
}

/// The page's right-click menu for a comment has Set status, its statuses with the one it
/// has chosen, and Tick; the commands do the same for the selected comment, and the command
/// search lists them.
#[test]
fn the_pages_menu_and_the_commands_set_the_status_and_the_tick() {
    let ctx = test_ctx();
    let (mut app, one, two) = two_notes(&ctx);
    name_me(&mut app, "Bob");
    // Another selected first: the inspector it opens takes room from the page.
    select(&mut app, &ctx, two);
    let p = on_page(&mut app, &ctx, one);
    let tree = right_click_at(&mut app, &ctx, p);
    assert_eq!(super::review::chosen(&app), Some(one), "not selected");
    let ticks = super::review::named(&tree, "Tick");
    assert_eq!(ticks, 2, "no Tick in its menu, beside the inspector's");
    let tree = click_near(&mut app, &ctx, "Set status", p);
    for s in ReviewState::ALL {
        let on = (tree.nodes.iter())
            .find(|(_, n)| n.label() == Some(s.name()) && n.role() == Role::RadioButton)
            .map(|(_, n)| n.toggled() == Some(Toggled::True));
        assert_eq!(on, Some(s == ReviewState::None), "{s:?}");
    }
    click_near(&mut app, &ctx, "Accepted", p);
    assert_eq!(statuses(&app, one), [(ReviewState::Accepted, "Bob".into())]);
    assert!(!egui::Popup::is_any_open(&ctx), "the menu stayed open");
    right_click_at(&mut app, &ctx, p);
    click_near(&mut app, &ctx, "Tick", p);
    assert!(!egui::Popup::is_any_open(&ctx), "the menu stayed open");
    assert_eq!(annot(&app, one).ticked_by, ["Bob"]);
    // The commands, as the command search runs them.
    app.act(&ctx, Act::SetStatus(ReviewState::Completed));
    settle(&mut app, &ctx);
    assert_eq!(statuses(&app, one)[0].0, ReviewState::Completed);
    app.act(&ctx, Act::Tick);
    settle(&mut app, &ctx);
    assert!(
        annot(&app, one).ticked_by.is_empty(),
        "Tick didn't take it off"
    );
    let found = actions::palette_matches("set status accepted");
    let first = found.first().map(|a| a.act);
    assert_eq!(first, Some(Act::SetStatus(ReviewState::Accepted)));
    assert_eq!(
        actions::spoken_title(actions::get(Act::SetStatus(ReviewState::Rejected))),
        "Set status: Rejected"
    );
}
