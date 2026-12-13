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
