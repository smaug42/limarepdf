//! Adding long-term validation from its window, as people do (#252): Add…, then which
//! signatures will check offline, then Save…, the result opening in place of the tab; when no
//! timestamp can be had the window offers to add without one; the command is refused while
//! the tab holds changes not saved. The authorities and servers are core's stand-ins on
//! 127.0.0.1 (`revocation_seam`, `timestamp_seam`), the stand-in root trusted in a list of
//! the test's own, never written to the settings folder.

use super::*;
use egui::accesskit::TreeUpdate;
use limarepdf_core::revocation_seam::{self as seam, from_now, Ca, Issue, Reply, Role};
use limarepdf_core::timestamp_seam::{Answer, StandIn as TsaStandIn};
use limarepdf_core::{TrustList, TrustRole};

struct Signed {
    dir: PathBuf,
    /// Kept serving until the test ends.
    _server: seam::StandIn,
    list: TrustList,
}

/// `signed.pdf` in a folder of the test's own: Alice's signature under a stand-in root and
/// intermediate, whose servers say she is good; the root trusted in `list`.
fn signed(name: &str) -> Signed {
    let dir = test_dir(name);
    let server = seam::StandIn::start();
    let root = Ca::root("Stand-in Root");
    let inter = root.issue(&Issue {
        name: "Stand-in Intermediate".into(),
        role: Role::Authority,
        crl: Some(server.address("/root.crl")),
        ..Issue::default()
    });
    let leaf = inter.issue(&Issue {
        name: "Alice".into(),
        serial: 1001,
        ocsp: Some(server.address("/ocsp")),
        ..Issue::default()
    });
    let ocsp = seam::Ocsp {
        about: vec![(leaf.cert(), inter.cert(), seam::Says::Good)],
        produced: from_now(-1),
        this_update: from_now(-1),
        next_update: Some(from_now(7 * 24)),
        ..seam::Ocsp::default()
    };
    server.serve("/ocsp", Reply::Body(inter.ocsp(&ocsp)));
    let crl = seam::Crl {
        this_update: from_now(-24),
        next_update: Some(from_now(30 * 24)),
        ..seam::Crl::default()
    };
    server.serve("/root.crl", Reply::Body(root.crl(&crl)));
    let id = leaf.id(&[&inter]);
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let request = limarepdf_core::SignRequest {
        id: &id,
        place: SignPlace::NewBox {
            page: 0,
            rect: [72.0, 72.0, 272.0, 132.0],
        },
        reason: None,
        location: None,
        certify: None,
        lock_document: false,
        art: None,
        accept_disallowed: false,
        password: None,
        timestamp: None,
    };
    let signed = limarepdf_core::sign_document(&doc.to_bytes().unwrap(), None, &request);
    std::fs::write(dir.join("signed.pdf"), signed.unwrap().bytes).unwrap();
    let mut list = TrustList::default();
    list.add(&root.cert(), TrustRole::Authority, None).unwrap();
    Signed {
        dir,
        _server: server,
        list,
    }
}

/// The app with `s`'s `signed.pdf` open and its signatures checked, the timestamp server
/// `timestamp` set (none: "").
fn opened(ctx: &egui::Context, s: &Signed, timestamp: &str) -> App {
    let mut settings = Settings::from_file(None);
    settings.timestamp_server = timestamp.into();
    let mut app = App::with(settings, Recent::from_file(None));
    open_and_wait(&mut app, ctx, &s.dir.join("signed.pdf"), 1);
    for _ in 0..1000 {
        app.poll_loads(ctx);
        if app.tabs[0].sig_report().is_some() {
            return app;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the signatures were never checked");
}

/// The command for the active tab: its window, adding with `s`'s list trusted.
fn window_open(app: &mut App, ctx: &egui::Context, s: &Signed) {
    app.act(ctx, Act::AddValidation);
    let w = app.validation_window.as_mut().expect("the window opened");
    w.test_trust(s.list.clone());
}

/// `button` clicked, and the window drawn until its work has ended (two minutes at most);
/// the window as it then is.
fn clicked(app: &mut App, ty: &Typist, button: &str) -> TreeUpdate {
    let tree = ty.pause(app);
    ty.click(app, middle(&tree, button));
    for _ in 0..12_000 {
        if !app.validating() {
            return ty.pause(app);
        }
        ty.frame(app, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("adding never ended");
}

/// What Alice's chain gets: her certificate's, the intermediate's and the root's, her OCSP
/// answer and the root's list.
const ADDED: &str = "Added 3 certificates, 1 OCSP answer and 1 revocation list.";

/// Some text shown holds `part`: a label's text (its value) or a control's name.
#[track_caller]
fn shows(tree: &TreeUpdate, part: &str) {
    let holds = |s: Option<&str>| s.is_some_and(|s| s.contains(part));
    let found = (tree.nodes.iter()).any(|(_, n)| holds(n.value()) || holds(n.label()));
    assert!(found, "nothing shows {part:?}");
}

/// Add… adds in memory and says which signatures will check offline; Save… asks where,
/// writes it, and it opens in place of the tab, the message saying what was added.
#[test]
fn validation_is_added_then_saved_and_opened() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    let s = signed("add-validation-saved");
    let mut app = opened(&ctx, &s, "");
    let old = app.tabs[0].id;
    window_open(&mut app, &ctx, &s);
    let tree = ty.pause(&mut app);
    shows(&tree, "No timestamp server is set in Settings");

    let tree = clicked(&mut app, &ty, "Add…");
    let w = app.validation_window.as_ref().expect("the window closed");
    assert_eq!(w.error, None);
    shows(&tree, ADDED);
    let alice = "The signature by \"Alice\" in \"Signature1\" will check offline.";
    shows(&tree, alice);

    let out = s.dir.join("signed-ltv.pdf");
    SAVE_AS.with(|c| c.set(Some(out.clone())));
    clicked(&mut app, &ty, "Save…");
    assert!(app.validation_window.is_none(), "not saved");
    let (title, text) = message(&app);
    assert_eq!(title, "Long-term validation added");
    let said = format!(
        "Added 3 certificates, 1 OCSP answer and 1 revocation list; saved to {}.",
        out.display()
    );
    assert!(text.starts_with(&said), "{text}");
    assert_eq!(app.tabs.len(), 1);
    assert_ne!(app.tabs[0].id, old, "the old tab is still open");
    assert_eq!(app.tabs[0].path.as_deref(), Some(out.as_path()));

    let written = std::fs::read(&out).unwrap();
    let rep = limarepdf_core::verify_signatures(&written, None, &s.list).unwrap();
    let check = rep.signatures[0].revocation.as_ref().unwrap();
    for c in &check.certs {
        let good = matches!(&c.status, limarepdf_core::RevocationStatus::Good(a) if !a.online);
        assert!(good, "{:?}", c.status);
    }
    std::fs::remove_dir_all(&s.dir).unwrap();
}

/// A timestamp server that refuses: nothing is added, and the window offers to add without a
/// timestamp, which adds the validation information alone.
#[test]
fn without_a_timestamp_it_offers_to_add_without_one() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    let s = signed("add-validation-refused");
    let refusing = TsaStandIn::start(vec![Answer::Refuse]);
    let mut app = opened(&ctx, &s, &refusing.address());
    window_open(&mut app, &ctx, &s);
    let tree = ty.pause(&mut app);
    shows(&tree, "Add a document timestamp from 127.0.0.1");

    let tree = clicked(&mut app, &ty, "Add…");
    let refused = "No timestamp could be had, so no long-term validation was added";
    shows(&tree, refused);
    let tree = clicked(&mut app, &ty, "Add without timestamp");
    shows(&tree, ADDED);
    assert_eq!(refusing.requests().len(), 1, "asked again");
    std::fs::remove_dir_all(&s.dir).unwrap();
}

/// Changes not saved: the command says to save first, and no window opens.
#[test]
fn changes_not_saved_are_saved_first() {
    let ctx = egui::Context::default();
    let s = signed("add-validation-unsaved");
    let mut app = opened(&ctx, &s, "");
    app.tabs[0].dirty = true;
    app.act(&ctx, Act::AddValidation);
    assert!(app.validation_window.is_none());
    let (title, text) = message(&app);
    assert_eq!(title, "Add long-term validation");
    assert!(text.contains("Save your changes first"), "{text}");
    std::fs::remove_dir_all(&s.dir).unwrap();
}
