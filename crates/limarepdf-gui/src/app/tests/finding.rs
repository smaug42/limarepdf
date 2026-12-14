//! The UI round's PR 4, finding things (#453, #454, #455, #461, #462): going to a page, the
//! thumbnails following it, the menus' marks and keys, one name for each panel, and the
//! Insert band's pages; with app.rs's helpers.

use super::*;
use egui::accesskit::{Node, Role, Toggled, TreeUpdate};

fn test_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    ctx
}

/// The control named `name` with role `role`.
fn item<'t>(tree: &'t TreeUpdate, name: &str, role: Role) -> Option<&'t Node> {
    let mut all = tree.nodes.iter();
    let (_, n) = all.find(|(_, n)| n.label() == Some(name) && n.role() == role)?;
    Some(n)
}

/// Clicks the control named `name` with role `role` in the window as `tree` has it, 1400
/// points wide, and lets the window settle.
fn click_item(app: &mut App, ctx: &egui::Context, tree: &TreeUpdate, name: &str, role: Role) {
    let n = item(tree, name, role).unwrap_or_else(|| panic!("no {name} ({role:?})"));
    let b = n.bounds().expect("drawn");
    let p = egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    window(app, ctx, 1400.0, click_at(p));
    settled_at(app, ctx, 1400.0);
}

/// Presses Esc, closing a menu.
fn escape(app: &mut App, ctx: &egui::Context) {
    let esc = key_with(Key::Escape, egui::Modifiers::NONE);
    window(app, ctx, 1400.0, vec![esc]);
}

/// What a menu item of command `act` is called: its label, then its key's text, as egui
/// names a button with a shortcut.
fn named_with_key(ctx: &egui::Context, act: Act) -> String {
    let a = actions::get(act);
    match actions::shown_key(ctx, a) {
        Some(k) => format!("{} {}", a.label, actions::key_text(ctx, &k)),
        None => a.label.to_string(),
    }
}

/// The screen rectangle of an accesskit node's bounds.
fn bounds(n: &Node) -> Option<egui::Rect> {
    let b = n.bounds()?;
    let (min, max) = ((b.x0 as f32, b.y0 as f32), (b.x1 as f32, b.y1 as f32));
    Some(egui::Rect::from_min_max(min.into(), max.into()))
}

/// Whether page `page`'s thumbnail (1-based) is wholly in view in the thumbnail list.
fn in_list(tree: &TreeUpdate, page: usize) -> bool {
    let list = item(tree, "Page thumbnails", Role::ListBox).and_then(bounds);
    let list = list.expect("no Page thumbnails").expand(1.0);
    let name = format!("Page {page}");
    (tree.nodes.iter())
        .filter(|(_, n)| n.label() == Some(name.as_str()) && n.role() == Role::Button)
        .filter_map(|(_, n)| bounds(n))
        .any(|r| list.contains_rect(r))
}

/// The status bar's page box, where it is, and what it holds.
fn page_box(tree: &TreeUpdate) -> Option<(egui::Rect, String)> {
    let n = item(tree, "Page", Role::TextInput)?;
    Some((bounds(n)?, n.value().unwrap_or_default().to_string()))
}

/// Whether the page box has the keyboard.
fn in_page_box(tree: &TreeUpdate) -> bool {
    let n = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
    n.is_some_and(|(_, n)| n.label() == Some("Page") && n.role() == Role::TextInput)
}

/// #453, the click-through's find: the page box's text is level with "Page" and "of 2"
/// beside it, in the middle of its box. Before, it was at the box's top, 4.5 points above
/// them.
#[test]
fn the_page_box_is_level_with_the_words_beside_it() {
    let ctx = test_ctx();
    let mut app = app_with(&ctx, 1);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let (bar, _) = page_box(&tree).expect("no page box");
    let says = |text: &str| {
        let mut runs = (tree.nodes.iter()).filter(|(_, n)| n.role() == Role::TextRun);
        let run = runs.find(|(_, n)| n.value() == Some(text));
        let run = run.and_then(|(_, n)| bounds(n));
        run.unwrap_or_else(|| panic!("no {text}"))
    };
    let (page, typed, of) = (says("Page"), says("1"), says("of 2"));
    let inside = bar.contains_rect(typed);
    assert!(inside, "{typed:?} out of the box, {bar:?}");
    // To a pixel (scale 1 here), as the text is put on whole pixels. Across, egui 0.38 says
    // where centred text is half its width to the left of where it paints it, so the middle
    // is seen in the click-through, not here.
    for words in [page, of] {
        let off = typed.center().y - words.center().y;
        let level = off.abs() <= 0.5;
        assert!(level, "the box's text {off} points below {words:?}");
    }
}

/// #453: the status bar's page is a box to type a page in. Clicked, its text is selected:
/// 27 and Enter go to the top of page 27, the keyboard back on the page. Go to page…
/// (Ctrl+Shift+N) gives it the keyboard, its text selected: a page that doesn't exist says
/// so and stays, selected to type again, and the word goes once a page is gone to (the
/// click-through's find); Esc puts it back and goes nowhere. From Organise, it goes back to
/// the page view first. Before, the page was a label.
#[test]
fn the_page_box_goes_to_the_page_typed() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    let more = |p: &mut Pdf| (2..40).try_for_each(|i| p.insert_blank(i, 612.0, 792.0));
    assert!(app.tabs[0].edit(&ctx, more));
    let tree = ty.pause(&mut app);
    let (at, says) = page_box(&tree).expect("no page box");
    assert_eq!(says, "1");
    ty.click(&mut app, at.center());
    ty.frame(&mut app, vec![egui::Event::Text("27".into())]);
    ty.key(&mut app, Key::Enter, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    // Page 27's top: its own, or the foot of the page before, as rounding has it.
    let place = app.tabs[0].place();
    let top = (place.0 == 26 && place.1 < 1.0) || (place.0 == 25 && place.1 > 791.0);
    assert!(top && app.tabs[0].current == 26, "{place:?}");
    assert_eq!(page_box(&tree).map(|b| b.1).as_deref(), Some("27"));
    assert!(!in_page_box(&tree), "the box kept the keyboard");

    // Go to page…, a page past the end, then one that is there.
    let go = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    ty.key(&mut app, Key::N, go);
    let tree = ty.pause(&mut app);
    assert!(in_page_box(&tree), "Go to page… didn't go to the box");
    ty.frame(&mut app, vec![egui::Event::Text("41".into())]);
    ty.key(&mut app, Key::Enter, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert_eq!(app.tabs[0].current, 26, "moved for page 41");
    let said = &app.status;
    assert!(said.starts_with("There's no page 41"), "{said}");
    assert!(in_page_box(&tree), "the box let go");
    assert_eq!(page_box(&tree).map(|b| b.1).as_deref(), Some("41"));
    ty.frame(&mut app, vec![egui::Event::Text("3".into())]);
    ty.key(&mut app, Key::Enter, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert_eq!(app.tabs[0].current, 2, "page 3");
    let said = &app.status;
    assert!(!said.starts_with("There's no page"), "still said: {said}");

    // Esc: nothing moves, and the box says the page again.
    ty.key(&mut app, Key::N, go);
    ty.pause(&mut app);
    ty.frame(&mut app, vec![egui::Event::Text("12".into())]);
    ty.key(&mut app, Key::Escape, egui::Modifiers::NONE);
    let tree = ty.pause(&mut app);
    assert_eq!(app.tabs[0].current, 2, "Esc went");
    assert_eq!(page_box(&tree).map(|b| b.1).as_deref(), Some("3"));
    assert!(!in_page_box(&tree), "Esc left the keyboard in the box");

    // From Organise.
    app.act(&ctx, Act::Organise);
    ty.pause(&mut app);
    ty.key(&mut app, Key::N, go);
    let tree = ty.pause(&mut app);
    assert!(!app.tabs[0].organising(), "still organising");
    assert!(in_page_box(&tree), "not in the box from Organise");
}

/// #453: the page box takes what the app calls pages first: with the document's labels used,
/// a label (exactly, then ignoring case), else the page with that number; with them off, a
/// number first, then a label. Go to page… is under View > Go to page and in the command
/// search.
#[test]
fn a_page_is_found_by_its_label_or_its_number() {
    let ctx = test_ctx();
    let mut app = app_with(&ctx, 1);
    let t = &mut app.tabs[0];
    let blank = |p: &mut limarepdf_core::Pdf, i| p.insert_blank(i, 612.0, 792.0);
    assert!(t.edit(&ctx, |p| (2..8).try_for_each(|i| blank(p, i))));
    // A book's: i to iv, then 1 to 4.
    let labels = ["i", "ii", "iii", "iv", "1", "2", "3", "4"];
    t.labels = Some(labels.map(String::from).to_vec());
    t.use_labels = true;
    assert_eq!(t.page_named("iv"), Some(3));
    assert_eq!(t.page_named(" IV "), Some(3));
    assert_eq!(t.page_named("4"), Some(7), "the page labelled 4");
    assert_eq!(t.page_named("8"), Some(7), "no page is labelled 8: the 8th");
    for none in ["9", "0", "", "v"] {
        assert_eq!(t.page_named(none), None, "{none:?}");
    }
    t.use_labels = false;
    assert_eq!(t.page_named("4"), Some(3), "the 4th, labels off");
    assert_eq!(t.page_named("iv"), Some(3));
    let path = menu::path(Act::GoToPage).unwrap();
    assert_eq!(path, ["View", "Go to page", "Go to page…"]);
    let found = actions::palette_matches("go to page");
    assert_eq!(found.first().map(|a| a.act), Some(Act::GoToPage));
}

/// #454: the thumbnails follow the page being read, scrolling only as far as needed: gone to
/// page 2, nothing moves; gone to page 15, as a bookmark or a search result goes, its
/// thumbnail comes into view, and Down in the list goes on to page 16. Before, the list
/// stayed where it was, and Down went on from the thumbnail last clicked.
#[test]
fn the_thumbnails_follow_the_page_being_read() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    let more = |p: &mut Pdf| (2..20).try_for_each(|i| p.insert_blank(i, 612.0, 792.0));
    assert!(app.tabs[0].edit(&ctx, more));
    app.show_view(Side::Pages);
    let tree = ty.pause(&mut app);
    assert!(in_list(&tree, 1) && !in_list(&tree, 15), "the list's start");
    app.tabs[0].go_to(1);
    let tree = ty.pause(&mut app);
    assert!(in_list(&tree, 1) && in_list(&tree, 2), "moved for page 2");
    app.tabs[0].go_to(14);
    let tree = ty.pause(&mut app);
    assert_eq!(app.tabs[0].current, 14);
    assert!(in_list(&tree, 15), "page 15's thumbnail is out of view");
    let list = app.tabs[0].list_id();
    ctx.memory_mut(|m| m.request_focus(list));
    ty.pause(&mut app);
    ty.key(&mut app, Key::ArrowDown, egui::Modifiers::NONE);
    ty.pause(&mut app);
    assert_eq!(app.tabs[0].current, 15, "Down didn't go on to page 16");
}

/// #462: Insert > Blank page adds a blank page after the page being read, in this document;
/// no tab opens. Before, Insert's Blank document opened a new document.
#[test]
fn insert_blank_page_adds_a_page_after_the_current_one() {
    let ctx = test_ctx();
    let mut app = app_with(&ctx, 1);
    assert!(app.tabs[0].edit(&ctx, |p| {
        for (page, word) in [(0, "Walrus"), (1, "Puffin")] {
            let style = (FontChoice::default(), 40.0, [0.0; 3]);
            p.add_text(page, (100.0, 200.0), word, style.0, style.1, style.2)?;
        }
        Ok(())
    }));
    app.tabs[0].go_to(0);
    click_named(&mut app, &ctx, "Insert");
    click_named(&mut app, &ctx, "Blank page");
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(app.tabs.len(), 1, "a tab opened");
    let t = &app.tabs[0];
    let texts: Vec<String> = (0..t.page_count()).map(|p| t.pdf.page_text(p)).collect();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert!(texts[0].contains("Walrus"), "{texts:?}");
    assert!(texts[1].trim().is_empty(), "{texts:?}");
    assert!(texts[2].contains("Puffin"), "{texts:?}");
}

/// #455: one of several choices (Theme, Accent colour, Page colours, Page layout) is a
/// radio item in the menus, the one in use marked; clicking it changes nothing, where
/// Facing pages, ticked, went back to Continuous. A tick-box item shows its key, as a plain
/// item does.
#[test]
fn one_of_several_is_a_radio_item_and_tick_boxes_show_their_keys() {
    let ctx = test_ctx();
    let mut app = app_with(&ctx, 1);
    app.act(&ctx, Act::Theme(egui::ThemePreference::Dark));
    click_named(&mut app, &ctx, "View");
    click_named(&mut app, &ctx, "Theme");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let marked = |tree: &TreeUpdate, name: &str| {
        let n = item(tree, name, Role::RadioButton).unwrap_or_else(|| panic!("{name}"));
        n.toggled() == Some(Toggled::True)
    };
    let themes = ["System", "Light", "Dark"].map(|t| marked(&tree, t));
    assert_eq!(themes, [false, false, true]);
    click_item(&mut app, &ctx, &tree, "Dark", Role::RadioButton);
    assert_eq!(app.settings.theme, egui::ThemePreference::Dark);
    escape(&mut app, &ctx);

    for (menu, names) in [
        ("Accent colour", &["Desktop", "LimarePDF"][..]),
        (
            "Page colours",
            &["Normal", "Automatic", "Dark", "High contrast", "Sepia"],
        ),
    ] {
        click_named(&mut app, &ctx, menu);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        let marks = names.iter().filter(|n| marked(&tree, n)).count();
        assert_eq!(marks, 1, "{menu}");
        escape(&mut app, &ctx);
    }

    // Facing pages chosen, and chosen again from its menu: still facing pages.
    app.act(&ctx, Act::Layout(Layout::Facing));
    click_named(&mut app, &ctx, "Facing pages options");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(marked(&tree, "Facing pages") && !marked(&tree, "Single page"));
    click_item(&mut app, &ctx, &tree, "Facing pages", Role::RadioButton);
    assert_eq!(app.tabs[0].layout, Layout::Facing, "Facing pages went off");
    escape(&mut app, &ctx);
    // The band's button still turns it on and off.
    click_named(&mut app, &ctx, "Facing pages");
    assert_eq!(app.tabs[0].layout, Layout::Continuous, "the band's button");

    // Fit width and the Minimal interface show their keys.
    for (menu, act) in [("Zoom", Act::FitWidth), ("Show", Act::ToggleMinimal)] {
        click_named(&mut app, &ctx, menu);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        let name = named_with_key(&ctx, act);
        assert_ne!(name, actions::get(act).label, "{act:?} has no key");
        assert!(item(&tree, &name, Role::CheckBox).is_some(), "no {name}");
        escape(&mut app, &ctx);
    }
}
