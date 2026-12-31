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

/// While adding waits on a server, Cancel (and Esc) stops it and goes back to the first
/// page, saying nothing was added, the tick box as it was; the server's late answer (here,
/// its going away) changes nothing.
#[test]
fn cancel_stops_adding_and_goes_back() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let ty = Typist::new(&ctx);
    let s = signed("add-validation-cancel");
    let cancelled = "Adding long-term validation was cancelled: nothing was added.";
    let mut app = opened(&ctx, &s, "");
    for esc in [false, true] {
        // Each stand-in goes silent once, then answers no one.
        let silent = TsaStandIn::start(vec![Answer::Silent]);
        app.settings.timestamp_server = silent.address();
        app.validation_window = None;
        window_open(&mut app, &ctx, &s);
        let tree = ty.pause(&mut app);
        ty.click(&mut app, middle(&tree, "Add…"));
        for _ in 0..1000 {
            if !silent.requests().is_empty() {
                break;
            }
            ty.frame(&mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let asked = silent.requests().len();
        assert_eq!(asked, 1, "the timestamp server wasn't asked");
        assert!(app.validating());
        let tree = ty.pause(&mut app);
        if esc {
            let escape = key_with(egui::Key::Escape, egui::Modifiers::NONE);
            ty.frame(&mut app, vec![escape]);
        } else {
            ty.click(&mut app, middle(&tree, "Cancel"));
        }
        let tree = ty.pause(&mut app);
        assert!(!app.validating(), "still adding");
        assert!(app.validation_window.is_some(), "the window closed");
        shows(&tree, cancelled);
        shows(&tree, "Add a document timestamp from 127.0.0.1");
        drop(silent);
        for _ in 0..50 {
            ty.frame(&mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let tree = ty.pause(&mut app);
        shows(&tree, cancelled);
        assert!(!app.validating());
    }
    std::fs::remove_dir_all(&s.dir).unwrap();
}

/// The window, as `every_question_fits_and_is_answered_from_the_keyboard` takes the
/// dialogs (it isn't one): wide, narrow and short, at each scale, with a long name, long
/// servers and a long timestamp server, inside the screen with its title and buttons in
/// view and no text past its sides; every control clearly named; the Enter that opens it
/// adding nothing; Tab reaching its buttons; and Esc closing it.
#[test]
fn the_window_fits_and_is_answered_from_the_keyboard() {
    use crate::validation::{ValidationOut, ValidationWindow};
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let long = "a-name-far-too-long-to-fit-on-one-line-of-a-dialog-".repeat(4);
    // As long as host names go: 63 letters to a label.
    let label = &long[..63];
    let servers: Vec<String> = (0..6).map(|i| format!("ocsp{i}.{label}.example")).collect();
    let stamp = format!("http://timestamp.{label}.example/{long}");
    let key = |key| key_with(key, egui::Modifiers::NONE);
    let rect = |b: egui::accesskit::Rect| {
        egui::Rect::from_min_max(
            egui::pos2(b.x0 as f32, b.y0 as f32),
            egui::pos2(b.x1 as f32, b.y1 as f32),
        )
    };
    let sizes = [
        (1200.0, 800.0),
        (400.0, 800.0),
        (1200.0, 300.0),
        (400.0, 300.0),
    ];
    for (size, scale) in sizes
        .iter()
        .flat_map(|&s| [1.0, 1.5, 2.0].map(move |k| (egui::Vec2::from(s), k)))
    {
        let at = format!("at {size:?}, scale {scale}");
        // As the tab names it (`Tab::name`).
        let name = limarepdf_core::display_line(&format!("{long}.pdf"), 120);
        let stamp = limarepdf_core::TimestampServer::parse(&stamp).ok();
        assert!(stamp.is_some(), "the timestamp server's address");
        let mut w = ValidationWindow::new(1, 0, name, servers.clone(), stamp);
        let mut frame = |events: Vec<egui::Event>| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
            viewport.native_pixels_per_point = Some(scale);
            let mut said = ValidationOut::Open;
            let mut out = ctx.run_ui(raw, |ui| said = w.ui(ui.ctx()));
            out.textures_delta.clear();
            let tree = out.platform_output.accesskit_update.expect("its widgets");
            (said, tree)
        };
        if let Some(id) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        let (said, _) = frame(vec![key(Key::Enter)]);
        assert!(matches!(said, ValidationOut::Open), "{at}: Enter answered");
        let mut tree = frame(vec![]).1;
        for _ in 0..4 {
            tree = frame(vec![]).1;
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size).expand(0.5);
        let window = ctx.memory(|m| m.top_modal_layer().and_then(|l| m.area_rect(l.id)));
        let window = window.unwrap_or_else(|| panic!("{at}: no window"));
        assert!(screen.contains_rect(window), "{at}: window {window:?}");
        let inside = window.expand(0.5);
        for (_, n) in &tree.nodes {
            let (Some(text), Some(b)) = (n.value(), n.bounds()) else {
                continue;
            };
            if n.role() != egui::accesskit::Role::Label {
                continue;
            }
            let r = rect(b);
            let across = r.left() >= inside.left() && r.right() <= inside.right();
            assert!(across, "{at}: {text:?} at {r:?} past {window:?}");
        }
        let shown = |name: &str| {
            let n = (tree.nodes.iter())
                .find(|(_, n)| n.label() == Some(name) || n.value() == Some(name));
            n.and_then(|(_, n)| n.bounds()).map(rect)
        };
        for name in ["Add long-term validation", "Add…", "Cancel"] {
            let r = shown(name).unwrap_or_else(|| panic!("{at}: no {name}"));
            assert!(inside.contains_rect(r), "{at}: {name} at {r:?}");
        }
        assert_eq!(dlg::unclear_names(&tree), [""; 0], "{at}");
        let mut reached = Vec::new();
        for _ in 0..12 {
            let tree = frame(vec![key(Key::Tab)]).1;
            let focus = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
            reached.push(focus.and_then(|(_, n)| n.label()).map(str::to_string));
        }
        for b in ["Add…", "Cancel"] {
            assert!(reached.contains(&Some(b.into())), "{at}: Tab missed {b}");
        }
        if let Some(id) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        let (said, _) = frame(vec![key(Key::Escape)]);
        assert!(
            matches!(said, ValidationOut::Cancel),
            "{at}: Esc didn't close it"
        );
    }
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
