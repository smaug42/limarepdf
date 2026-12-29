//! Signing a password-protected document (#251): the signed file keeps the protection and
//! its tab the password, saves add the edits in that protection, and a save that writes
//! the whole file, which removes it, leaves the tab unprotected. Security settings that
//! don't allow signing ask for the permissions password before the signing window opens.

use super::*;
use crate::banners::Kind as BannerKind;
use limarepdf_core::{SigStatus, TrustList};

const OPEN: &str = "walrus";
const OWNER: &str = "walrus-owner";
const ID_PASSWORD: &str = "correct horse battery";

/// A one-page document protected with the open password [`OPEN`] and the permissions
/// password [`OWNER`], its security settings `restrictions`, written at `path`.
fn protected_file(path: &Path, restrictions: Restrictions) {
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    pdf.set_encryption(Some(Encryption {
        user_password: OPEN.into(),
        owner_password: OWNER.into(),
        cipher: Cipher::Aes256,
        restrictions,
    }));
    pdf.save(path).unwrap();
}

/// Opens `path` as Open does, its open password typed when asked for.
fn open_protected(app: &mut App, ctx: &egui::Context, path: &Path) {
    app.spawn_open(ctx, path.to_path_buf(), None, None);
    wait_for(app, ctx, |a| a.opening.is_empty());
    assert_eq!(asked_password(app), Some(path.to_path_buf()));
    answer(app, ctx, OPEN, "Open");
    wait_for(app, ctx, |a| a.tabs.len() == 1);
}

/// A sticky note saying `text` on the active tab's first page, as a change.
fn note(app: &mut App, ctx: &egui::Context, y: f32, text: &str) {
    let t = &mut app.tabs[app.active];
    let added = t.edit(ctx, |pdf| {
        pdf.add_note(0, (60.0, y), [1.0, 1.0, 0.0], text, "Pat Example")
            .map(drop)
    });
    assert!(added, "the note wasn't added");
}

/// The notes in `bytes`, opened with `password`.
fn notes(bytes: &[u8], password: &str) -> Vec<String> {
    let pdf = Pdf::from_bytes(bytes, Some(password)).unwrap();
    (pdf.annotations().into_iter())
        .map(|a| a.contents)
        .filter(|c| !c.is_empty())
        .collect()
}

/// A new signature box on the first page.
fn new_box() -> SignPlace {
    SignPlace::NewBox {
        page: 0,
        rect: [72.0, 72.0, 272.0, 132.0],
    }
}

/// Signs from an ID of its own kept in `ids`, its password typed, with the signing window
/// `w`, as Sign… does: into `out`, and until the signed file is open in a tab.
fn sign_into(app: &mut App, ctx: &egui::Context, mut w: SignWindow, ids: &Path, out: &Path) {
    let store = limarepdf_core::IdStore::new(ids.to_path_buf());
    let new = limarepdf_core::NewId {
        name: "Jane Example".into(),
        ..Default::default()
    };
    store.create(&new, ID_PASSWORD).unwrap();
    w.test_store(store, ID_PASSWORD);
    ctx.enable_accesskit();
    theme::install(ctx);
    SAVE_AS.with(|s| s.set(Some(out.to_path_buf())));
    app.start_signing(ctx, &mut w);
    assert!(w.busy(), "not signing: {:?}", w.error);
    app.sign_window = Some(w);
    for _ in 0..12_000 {
        window(app, ctx, 1400.0, vec![]);
        match &app.sign_window {
            None => return,
            Some(w) if !w.busy() => panic!("signing stopped: {:?}", w.error),
            Some(_) => {}
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("never signed");
}

/// The signing window for the active tab at `place`, as choosing the place opens it.
fn window_at(app: &mut App, ctx: &egui::Context, place: SignPlace) -> SignWindow {
    let t = &mut app.tabs[app.active];
    t.ed.digital_place = Some(place);
    t.ed.digital_certify = false;
    app.act(ctx, Act::DigitalPlaced);
    app.sign_window
        .take()
        .expect("the signing window didn't open")
}

/// Takes in background results until the active tab's signatures are checked: how many
/// there are. Panics with why when they can't be.
fn checked(app: &mut App, ctx: &egui::Context) -> usize {
    wait_for(app, ctx, |a| {
        let s = a.tabs[a.active].sigs.as_ref();
        !s.is_some_and(|s| matches!(s.check, Check::Pending))
    });
    let t = &app.tabs[app.active];
    match t.sigs.as_ref().map(|s| &s.check) {
        Some(Check::Done(c)) => c.report.signatures.len(),
        Some(Check::Failed(why)) => panic!("not checked: {why}"),
        _ => panic!("not checked"),
    }
}

/// The active tab's Security line in the inspector.
fn security(app: &App) -> String {
    let facts = inspector::document_facts(&app.tabs[app.active], crate::units::Unit::Pt);
    let line = facts.into_iter().find(|(name, _)| *name == "Security");
    line.expect("no Security line").1
}

/// The active tab's banner about its protection, if it has one.
fn protected_banner(app: &App) -> Option<String> {
    let t = &app.tabs[app.active];
    let b = t.banners.iter().find(|b| b.kind == BannerKind::Protected);
    b.map(|b| b.text.clone())
}

/// The texts and button names the open dialog shows, settled.
fn dialog_texts(app: &mut App, ctx: &egui::Context) -> Vec<String> {
    ctx.enable_accesskit();
    let mut tree = None;
    for _ in 0..4 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, TEST_HEIGHT),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| app.dialogs(ui.ctx()));
        out.textures_delta.clear();
        tree = out.platform_output.accesskit_update;
    }
    let tree = tree.expect("the dialog's widgets");
    (tree.nodes.iter())
        .filter_map(|(_, n)| n.value().or(n.label()))
        .map(str::to_string)
        .collect()
}

/// #251: a protected document, edited, is signed: the signed file keeps its password, with
/// the edit in it, and opens in the tab with the password kept, its banner and Security
/// line saying saves keep it. An edit saved then is added after what was signed, still
/// protected, the signature valid and checked again with the password. Break the
/// signatures? offers Save as… (#436) and says the protection goes too; the whole file
/// written so has no password, and the tab is no longer protected.
#[test]
fn a_protected_document_is_signed_and_saved_keeping_its_password() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("sign-protected");
    let path = dir.join("locked.pdf");
    protected_file(&path, Restrictions::default());
    open_protected(&mut app, &ctx, &path);
    assert_eq!(app.tabs[0].password.as_deref(), Some(OPEN));
    note(&mut app, &ctx, 400.0, "Before signing");

    let out = dir.join("locked-signed.pdf");
    let w = window_at(&mut app, &ctx, new_box());
    sign_into(&mut app, &ctx, w, &dir.join("ids"), &out);
    assert_eq!(message(&app).0, "Signed");
    app.dialog = Dialog::None;
    let written = std::fs::read(&out).unwrap();
    assert!(
        Pdf::from_bytes(&written, None).is_err(),
        "signed without the password"
    );
    let trust = TrustList::default();
    let rep = limarepdf_core::verify_signatures(&written, Some(OPEN), &trust).unwrap();
    assert_eq!(rep.signatures.len(), 1);
    assert_eq!(rep.signatures[0].status, SigStatus::Valid);
    assert!(rep.signatures[0].covers_whole_file);
    assert_eq!(notes(&written, OPEN), ["Before signing"]);

    assert_eq!(app.tabs.len(), 1, "the signed file opened in a new tab");
    let t = &app.tabs[0];
    assert_eq!(t.path.as_deref(), Some(out.as_path()));
    assert!(t.pdf.encrypted() && t.signed);
    assert_eq!(t.password.as_deref(), Some(OPEN));
    let banner = protected_banner(&app).expect("no banner about the protection");
    assert!(banner.contains("Saving keeps the protection"), "{banner}");
    assert_eq!(security(&app), "Kept on save");
    assert_eq!(checked(&mut app, &ctx), 1);

    note(&mut app, &ctx, 300.0, "After signing");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    assert!(app.status.contains("the signatures stay"), "{}", app.status);
    let saved = std::fs::read(&out).unwrap();
    assert!(
        saved.starts_with(&written),
        "not added after what was signed"
    );
    assert!(
        Pdf::from_bytes(&saved, None).is_err(),
        "saved without the password"
    );
    let rep = limarepdf_core::verify_signatures(&saved, Some(OPEN), &trust).unwrap();
    assert_eq!(rep.signatures[0].status, SigStatus::Valid);
    assert!(!rep.signatures[0].covers_whole_file);
    let mut both = notes(&saved, OPEN);
    both.sort();
    assert_eq!(both, ["After signing", "Before signing"]);
    assert_eq!(checked(&mut app, &ctx), 1, "not checked again");
    assert!(app.tabs[0].pdf.encrypted());

    // Writing the whole file, which breaks the signatures, removes the protection too.
    note(&mut app, &ctx, 200.0, "Written whole");
    let why = || "it was damaged".to_string();
    app.dialog = Dialog::ConfirmSaveSigned(app.asked(), false, why());
    let said = dialog_texts(&mut app, &ctx);
    let has = |s: &str| said.iter().any(|t| t.contains(s));
    assert!(has("won't be password-protected either"), "{said:?}");
    assert!(
        has("Save as a new file to keep the signed original"),
        "{said:?}"
    );
    assert!(has("Save as…"), "{said:?}");
    // Asked during Save As: no Save as…, nor the sentence about it.
    app.dialog = Dialog::ConfirmSaveSigned(app.asked(), true, why());
    let said = dialog_texts(&mut app, &ctx);
    let has = |s: &str| said.iter().any(|t| t.contains(s));
    assert!(!has("Save as a new file") && !has("Save as…"), "{said:?}");
    let whole = dir.join("whole.pdf");
    app.dialog = Dialog::ConfirmSaveSigned(app.asked(), false, why());
    SAVE_AS.with(|s| s.set(Some(whole.clone())));
    click(&mut app, &ctx, "Save as…");
    saves_done(&mut app, &ctx);
    let bytes = std::fs::read(&whole).unwrap();
    let mut all = notes(&bytes, "");
    all.sort();
    assert_eq!(all, ["After signing", "Before signing", "Written whole"]);
    let t = &app.tabs[0];
    assert_eq!(t.path.as_deref(), Some(whole.as_path()));
    assert!(!t.pdf.encrypted() && !t.signed && t.password.is_none());
    assert_eq!(protected_banner(&app), None);
    assert_eq!(security(&app), "None");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// #251: a protected document saved writes the whole file without its protection, as
/// docs/security.md says; the tab then holds no protection either, so signing it, or
/// writing it out to sign, adds none back, and its banner and Security line go. Failed
/// first: the tab kept the protection the saved file no longer had.
#[test]
fn a_saved_protected_document_is_no_longer_protected() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("save-protected");
    let path = dir.join("locked.pdf");
    protected_file(&path, Restrictions::default());
    open_protected(&mut app, &ctx, &path);
    assert!(protected_banner(&app).is_some());
    assert_eq!(security(&app), "Removed on save");
    note(&mut app, &ctx, 400.0, "Saved");
    app.act(&ctx, Act::Save);
    saves_done(&mut app, &ctx);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(notes(&bytes, ""), ["Saved"], "saved with the protection");
    let t = &app.tabs[0];
    assert!(
        !t.pdf.encrypted(),
        "the tab kept the protection the file lost"
    );
    assert_eq!(t.password, None);
    let mut copy = t.pdf.clone();
    let to_sign = copy.to_bytes_keeping_protection().unwrap();
    assert!(
        Pdf::from_bytes(&to_sign, None).is_ok(),
        "signing would protect it again"
    );
    assert_eq!(protected_banner(&app), None);
    assert_eq!(security(&app), "None");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// #251: a protected document whose security settings don't allow changes asks for its
/// permissions password when a new signature box is chosen, before the signing window: its
/// open password isn't taken, and Cancel signs nothing. The permissions password opens the
/// window and signs; the signed file keeps the settings, which bind those who open it with
/// the open password.
#[test]
fn a_protected_documents_settings_ask_for_its_permissions_password() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    let dir = test_dir("sign-permissions");
    let path = dir.join("locked.pdf");
    let restrictions = Restrictions {
        modify: false,
        ..Restrictions::default()
    };
    protected_file(&path, restrictions);
    open_protected(&mut app, &ctx, &path);
    let place = |app: &mut App| {
        let t = &mut app.tabs[0];
        t.ed.digital_place = Some(new_box());
        t.ed.digital_certify = false;
        app.act(&ctx, Act::DigitalPlaced);
        assert!(app.sign_window.is_none(), "the signing window opened");
    };
    let typed = |app: &mut App, password: &str| match &mut app.dialog {
        Dialog::PermissionsPassword(q) => q.form.input = password.into(),
        _ => panic!("no permissions password asked for"),
    };
    place(&mut app);
    match &app.dialog {
        Dialog::PermissionsPassword(q) => {
            let why = &q.form.why;
            assert!(why.contains("don't allow adding a signature box"), "{why}");
        }
        _ => panic!("no permissions password asked for"),
    }
    typed(&mut app, OPEN);
    click(&mut app, &ctx, "Continue");
    match &app.dialog {
        Dialog::PermissionsPassword(q) => {
            let error = q.form.error.as_deref();
            assert_eq!(error, Some("That isn't its permissions password."));
            assert!(q.form.input.is_empty());
        }
        _ => panic!("the open password was taken"),
    }
    assert!(app.sign_window.is_none());
    click(&mut app, &ctx, "Cancel");
    assert!(matches!(app.dialog, Dialog::None));
    assert!(app.sign_window.is_none());
    assert_eq!(app.tabs[0].password.as_deref(), Some(OPEN));

    place(&mut app);
    typed(&mut app, OWNER);
    click(&mut app, &ctx, "Continue");
    assert!(matches!(app.dialog, Dialog::None));
    assert_eq!(app.tabs[0].password.as_deref(), Some(OWNER));
    let w = app
        .sign_window
        .take()
        .expect("the signing window didn't open");
    let out = dir.join("signed.pdf");
    sign_into(&mut app, &ctx, w, &dir.join("ids"), &out);
    let written = std::fs::read(&out).unwrap();
    let trust = TrustList::default();
    for password in [OPEN, OWNER] {
        let rep = limarepdf_core::verify_signatures(&written, Some(password), &trust).unwrap();
        assert_eq!(rep.signatures[0].status, SigStatus::Valid, "{password}");
    }
    let signed = Pdf::from_bytes(&written, Some(OPEN)).unwrap();
    let bound = limarepdf_core::signing_not_allowed(&signed, Some(OPEN), &new_box(), false);
    assert!(bound.is_some(), "the settings weren't kept");
    assert_eq!(app.tabs[0].password.as_deref(), Some(OWNER));
    std::fs::remove_dir_all(&dir).unwrap();
}
