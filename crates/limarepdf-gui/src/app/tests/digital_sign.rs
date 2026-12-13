//! Signing with a digital ID from its window, as people do: the ID's password tried, and
//! the document signed, before the file to save it in is asked for (#451); an ID made or
//! made the default in the Digital IDs window opened from it chosen there (#452).

use super::*;
use egui::accesskit::{Role, TreeUpdate};

const PASSWORD: &str = "correct horse battery";

/// A one-page document with the signing window open for a new box on it, signing from a
/// store of its own in `ids` that holds one ID, "Jane Example"; nothing typed yet.
fn signing_window(ctx: &egui::Context, ids: &Path) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    pages_tab(&mut app, ctx, 1);
    let store = limarepdf_core::IdStore::new(ids.to_path_buf());
    let new = limarepdf_core::NewId {
        name: "Jane Example".into(),
        ..Default::default()
    };
    store.create(&new, PASSWORD).unwrap();
    let t = &app.tabs[0];
    let place = SignPlace::NewBox {
        page: 0,
        rect: [72.0, 72.0, 272.0, 132.0],
    };
    let mut w = SignWindow::new(t.id, t.revision, place, "a box".into(), false, false);
    w.test_store(store, "");
    app.sign_window = Some(w);
    app
}

/// The file the save chooser gives next, left there: `None` once it was asked for.
fn not_yet_asked() -> Option<PathBuf> {
    SAVE_AS.with(|s| {
        let p = s.take();
        s.set(p.clone());
        p
    })
}

/// Sign… clicked, and the window drawn until signing and saving have ended (two minutes
/// at most); the window as it then is.
fn sign_clicked(app: &mut App, ty: &Typist) -> egui::accesskit::TreeUpdate {
    let tree = ty.pause(app);
    ty.click(app, middle(&tree, "Sign…"));
    for _ in 0..12_000 {
        if !app.sign_window.as_ref().is_some_and(SignWindow::busy) {
            return ty.pause(app);
        }
        ty.frame(app, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("signing never ended");
}

/// The field labelled `label` says `error` under it, and has the keyboard.
fn said_at(tree: &egui::accesskit::TreeUpdate, label: &str, error: &str) {
    let (id, node) = (tree.nodes.iter())
        .find(|(_, n)| n.description() == Some(error))
        .unwrap_or_else(|| panic!("no field says {error:?}"));
    assert_eq!(node.label(), Some(label));
    assert_eq!(tree.focus, *id, "the keyboard is in {label}");
}

/// #451: Sign… tries the ID's password, and signs, before asking where to save. A wrong
/// password is said at the password with no save dialog, and nothing is written. The right
/// one, the dialog cancelled: nothing written, the window still open. Sign… again, nothing
/// typed again: the file is asked for once, and the signed document written there. Failed
/// first on the old code: the file was asked for before the password was tried.
#[test]
fn the_password_is_tried_before_the_file_is_asked_for() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    let dir = test_dir("digital-sign-password");
    let mut app = signing_window(&ctx, &dir.join("ids"));
    let out = dir.join("signed.pdf");

    SAVE_AS.with(|s| s.set(Some(out.clone())));
    ty.pause(&mut app);
    ty.text(&mut app, "not the password");
    let tree = sign_clicked(&mut app, &ty);
    let wrong = "The password is wrong, or the file is damaged.";
    said_at(&tree, "Password", wrong);
    assert_eq!(not_yet_asked(), Some(out.clone()), "the file was asked for");
    assert!(!out.exists());

    SAVE_AS.with(|s| s.set(None));
    ty.text(&mut app, PASSWORD);
    sign_clicked(&mut app, &ty);
    let w = app.sign_window.as_ref().expect("the window closed");
    assert_eq!(w.error, None);
    assert!(!out.exists(), "written though the dialog was cancelled");
    assert!(matches!(app.dialog, Dialog::None));

    SAVE_AS.with(|s| s.set(Some(out.clone())));
    sign_clicked(&mut app, &ty);
    assert_eq!(not_yet_asked(), None, "the file wasn't asked for");
    let error = app.sign_window.as_ref().map(|w| w.error.clone());
    assert!(app.sign_window.is_none(), "not signed: {error:?}");
    assert_eq!(message(&app).0, "Signed");
    let written = std::fs::read(&out).unwrap();
    let trust = limarepdf_core::TrustList::default();
    let rep = limarepdf_core::verify_signatures(&written, None, &trust).unwrap();
    assert_eq!(rep.signatures.len(), 1);
    assert_eq!(rep.signatures[0].status, limarepdf_core::SigStatus::Valid);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The ID the signing window has chosen, as its list shows it closed.
fn chosen(tree: &TreeUpdate) -> Option<String> {
    let combos = (tree.nodes.iter()).filter(|(_, n)| n.role() == Role::ComboBox);
    let mut shown = combos.filter_map(|(_, n)| n.value());
    let ours = shown.find(|v| v.starts_with("Test Signer"));
    ours.map(str::to_string)
}

/// #452: an ID made in the Digital IDs window opened from the signing window, with the name
/// of the one chosen there (as after a forgotten password), is chosen there, and signs with
/// its password; one made the default there is chosen likewise. Both lists tell the two
/// apart by when they became valid, and mark the default. Failed first on the old code: the
/// signing window kept the ID chosen before.
#[test]
fn an_id_made_from_the_signing_window_is_chosen_there() {
    const NEW: &str = "a new horse battery";
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    let dir = test_dir("digital-sign-made");
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    pages_tab(&mut app, &ctx, 1);
    // "Test Signer RSA-3072", valid from 2026-01-01.
    let store = limarepdf_core::IdStore::new(dir.join("ids"));
    let file = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../limarepdf-core/tests/data/signatures/ids/modern.p12"
    ))
    .unwrap();
    let old = store.import(&file, "mpe-test-password", None).unwrap().id;
    let t = &app.tabs[0];
    let place = SignPlace::NewBox {
        page: 0,
        rect: [72.0, 72.0, 272.0, 132.0],
    };
    let mut w = SignWindow::new(t.id, t.revision, place, "a box".into(), false, false);
    w.test_store(store.clone(), "");
    app.sign_window = Some(w);

    let mut ids = IdsWindow::test_store(store.clone());
    ids.test_create(&ctx, "Test Signer RSA-3072", NEW);
    app.ids_window = Some(ids);
    for _ in 0..12_000 {
        if !app.ids_window.as_ref().is_some_and(IdsWindow::busy) {
            break;
        }
        ty.frame(&mut app, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let made = store.list().ids.into_iter().find(|i| i.name != old.name);
    let from = made.expect("the ID made").cert.not_before.date_naive();
    let new = format!("Test Signer RSA-3072, valid from {from}");
    let old = "Test Signer RSA-3072, valid from 2026-01-01";
    let tree = ty.pause(&mut app);
    let default = |text: &str| format!("{text} (default)");
    let listed = |tree: &TreeUpdate, text: &str| node(tree, text).is_some();
    assert_eq!(chosen(&tree), Some(default(&new)), "the ID made");
    assert!(listed(&tree, &default(&new)), "{new} in Digital IDs");
    assert!(listed(&tree, old), "{old} in Digital IDs");

    // Each made the default in turn.
    for (pick, was) in [(old, new.as_str()), (&new, old)] {
        let at = middle(&ty.pause(&mut app), pick);
        ty.click(&mut app, at);
        let tree = ty.pause(&mut app);
        ty.click(&mut app, middle(&tree, "Make default"));
        let tree = ty.pause(&mut app);
        let made_default = Some(default(pick));
        assert_eq!(chosen(&tree), made_default, "{pick} made the default");
        assert!(listed(&tree, was), "{was} in Digital IDs");
    }

    // Signed with it, the Digital IDs window closed.
    let close = middle(&ty.pause(&mut app), "Close");
    ty.click(&mut app, close);
    assert!(app.ids_window.is_none(), "the Digital IDs window is open");
    let password = middle(&ty.pause(&mut app), "Password");
    ty.click(&mut app, password);
    ty.text(&mut app, NEW);
    let out = dir.join("signed.pdf");
    SAVE_AS.with(|s| s.set(Some(out.clone())));
    sign_clicked(&mut app, &ty);
    let error = app.sign_window.as_ref().map(|w| w.error.clone());
    assert!(app.sign_window.is_none(), "not signed: {error:?}");
    assert_eq!(message(&app).0, "Signed");
    assert!(out.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
