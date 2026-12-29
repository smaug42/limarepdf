//! Password security (Protect > Password security) through the window: what is set up in the
//! inspector and not applied counts as unsaved, and saving applies it, as the section says it
//! applies when you save (#440).

use super::*;
use crate::inspector::Sec;

const PASSWORD: &str = "open sesame";

/// A one-page file opened from `dir`, Password security set up in the inspector with an open
/// password and Apply not pressed, then saved with Ctrl+S; the file's path. Before the save
/// the tab counts as unsaved, so closing asks; after it, the password is applied and the tab
/// is saved.
fn saved_without_apply(ctx: &egui::Context, dir: &Path) -> PathBuf {
    let ty = Typist::new(ctx);
    let path = dir.join("plain.pdf");
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).unwrap();
    p.save(&path).unwrap();
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    open_and_wait(&mut app, ctx, &path, 1);
    // The section's form is filled from the document once shown; then it is filled in.
    ty.pause(&mut app);
    assert!(!app.tabs[0].unsaved());
    app.tabs[0].forms.sec = Sec {
        enabled: true,
        user: PASSWORD.into(),
        ..Sec::default()
    };
    ty.pause(&mut app);
    let t = &app.tabs[0];
    assert!(t.encryption.is_none(), "applied without Apply or a save");
    assert!(t.unsaved(), "closing wouldn't ask about it");
    ty.key(&mut app, Key::S, CTRL);
    wait_for(&mut app, ctx, |a| a.saves.is_empty());
    ty.pause(&mut app);
    let t = &app.tabs[0];
    assert!(t.encryption.is_some(), "the save didn't apply it");
    assert!(!t.unsaved(), "saved, yet unsaved");
    path
}

/// Saving applies Password security set up and not applied: the file needs the password.
#[test]
fn saving_applies_password_security_not_applied() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let dir = test_dir("security-unapplied");
    let path = saved_without_apply(&ctx, &dir);
    assert!(
        Pdf::open(&path, None).is_err(),
        "saved without the password"
    );
    assert!(Pdf::open(&path, Some(PASSWORD)).is_ok());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An open password alone isn't the permissions password too: a random one is written, so
/// whoever opens the file with the open password isn't its owner, and what is unticked under
/// Allow holds for them. The open password was written as both.
#[test]
fn an_open_password_alone_is_not_the_permissions_password() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let dir = test_dir("security-open-alone");
    let path = saved_without_apply(&ctx, &dir);
    // lopdf leaves a file it can't open without a password as written.
    let d = lopdf::Document::load(&path).unwrap();
    assert!(d.is_encrypted());
    assert!(d.authenticate_user_password(PASSWORD).is_ok());
    assert!(
        d.authenticate_owner_password(PASSWORD).is_err(),
        "the open password is the permissions password"
    );
    assert!(d.authenticate_owner_password("").is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The same file read by Poppler's `pdfinfo`: refused without the password, encrypted with
/// it. Opt-in: `cargo test -p limarepdf-gui --bin limarepdf -- --ignored cross_check`.
#[test]
#[ignore]
fn cross_check_password_security_applied_by_saving_with_poppler() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let dir = test_dir("security-unapplied-poppler");
    let path = saved_without_apply(&ctx, &dir);
    let info = |password: Option<&str>| {
        let mut c = std::process::Command::new("pdfinfo");
        if let Some(p) = password {
            c.args(["-upw", p]);
        }
        limarepdf_core::child_seam::output(c.arg(&path)).expect("pdfinfo (Poppler) installed")
    };
    let refused = info(None);
    assert!(
        !refused.status.success(),
        "Poppler read it without the password"
    );
    let read = info(Some(PASSWORD));
    let text = String::from_utf8_lossy(&read.stdout);
    assert!(
        read.status.success(),
        "{}",
        String::from_utf8_lossy(&read.stderr)
    );
    let encrypted = text.lines().find(|l| l.starts_with("Encrypted:"));
    assert!(
        encrypted.is_some_and(|l| l.contains("yes")),
        "pdfinfo: {encrypted:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
