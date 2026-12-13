//! The commands' keys as pressed (#442, #446), with app.rs's helpers.

use super::ocr_area::test_ctx;
use super::*;

/// The modifiers a press of Ctrl (Cmd on a Mac) arrives with, and with Shift too.
pub(super) fn command(shift: bool) -> egui::Modifiers {
    egui::Modifiers {
        alt: false,
        ctrl: !cfg!(target_os = "macos"),
        shift,
        mac_cmd: cfg!(target_os = "macos"),
        command: true,
    }
}

/// #442: a key with Shift that is a greyed command's runs nothing else, as the same key
/// without Shift: Ctrl+Shift+Z with nothing left to redo undid the last change, Ctrl+Shift+H
/// with no words selected opened Replace, and on Linux Ctrl+Shift+O with no document opened
/// Open. Ctrl+Z, Ctrl+H and Ctrl+O still do.
#[test]
fn a_greyed_commands_key_with_shift_runs_nothing_else() {
    let ctx = test_ctx();
    let ty = Typist::new(&ctx);
    let mut app = app_with(&ctx, 1);
    assert!(app.tabs[0].edit(&ctx, |p| p.insert_blank(2, 612.0, 792.0)));
    ty.pause(&mut app);
    let pages = |app: &App| app.tabs[0].page_count();
    assert_eq!(pages(&app), 3);
    for _ in 0..2 {
        ty.key(&mut app, Key::Z, command(false));
    }
    assert_eq!(pages(&app), 1, "Ctrl+Z undoes");
    for _ in 0..2 {
        ty.key(&mut app, Key::Z, command(true));
    }
    assert_eq!(pages(&app), 3, "Ctrl+Shift+Z redoes");
    ty.key(&mut app, Key::Z, command(true));
    assert_eq!(pages(&app), 3, "nothing to redo, and Ctrl+Shift+Z undid");
    // Highlight is greyed with no words selected; Replace's key is Ctrl itself, which on a
    // Mac isn't Highlight's Cmd.
    if !cfg!(target_os = "macos") {
        ty.key(&mut app, Key::H, command(true));
        assert!(!app.tabs[0].replace.shown, "Ctrl+Shift+H opened Replace");
        ty.key(&mut app, Key::H, command(false));
        assert!(app.tabs[0].replace.shown, "Ctrl+H opens Replace");
    }
    // Print preview's Ctrl+Shift+O is greyed with no document open.
    if cfg!(target_os = "linux") {
        let mut empty = App::with(Settings::from_file(None), Recent::from_file(None));
        let asked = || PICK_FILES.with(|c| c.replace(None)).is_none();
        PICK_FILES.with(|c| c.set(Some(Vec::new())));
        ty.key(&mut empty, Key::O, command(true));
        assert!(!asked(), "Ctrl+Shift+O opened Open");
        PICK_FILES.with(|c| c.set(Some(Vec::new())));
        ty.key(&mut empty, Key::O, command(false));
        assert!(asked(), "Ctrl+O opens Open");
    }
}
