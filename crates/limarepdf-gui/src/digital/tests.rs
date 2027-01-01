use super::*;
use limarepdf_core::password_seam;
use std::path::Path;

const PASSWORD: &str = "correct horse battery";

/// A signing window on a store of its own, holding one new ID.
fn window(name: &str) -> (SignWindow, PathBuf) {
    let dir = std::env::temp_dir().join(format!("limarepdf-digital-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = IdStore::new(dir.join("ids"));
    let new = NewId {
        name: "Jane Example".into(),
        ..NewId::default()
    };
    store.create(&new, PASSWORD).unwrap();
    let place = SignPlace::NewBox {
        page: 0,
        rect: [72.0, 72.0, 272.0, 132.0],
    };
    let mut w = SignWindow::new(0, 0, place, "a box".into(), false, false);
    w.store = Ok(store);
    w.reload(None);
    (w, dir)
}

#[test]
fn a_new_id_s_problem_is_shown_beside_its_field() {
    let form = |name: &str, organisation: &str, email: &str, again: &str| CreateForm {
        name: name.into(),
        organisation: organisation.into(),
        email: email.into(),
        password: Secret(PASSWORD.into()),
        again: Secret(again.into()),
        error: None,
        focus: None,
    };
    let field = |f: CreateForm| f.problem().map(|(field, _)| field);
    assert_eq!(field(form("Jane", "", "", PASSWORD)), None);
    assert_eq!(field(form(" ", "", "", PASSWORD)), Some(Field::Name));
    assert_eq!(
        field(form("Jane", "A\nB", "", PASSWORD)),
        Some(Field::Organisation)
    );
    assert_eq!(
        field(form("Jane", "", "jane", PASSWORD)),
        Some(Field::Email)
    );
    assert_eq!(field(form("Jane", "", "", "other")), Some(Field::Again));
    let mut too_short = password_seam::made_up();
    too_short.truncate(limarepdf_core::MIN_PASSWORD - 1);
    let mut short = form("Jane", "", "", &too_short);
    short.password = Secret(too_short);
    let (field, text) = short.problem().unwrap();
    assert_eq!(field, Field::Password);
    assert!(text.starts_with(char::is_uppercase), "{text}");
}

/// What signing `base`, and `edited` with it, needs.
fn input(base: &[u8], edited: Option<Pdf>) -> Input {
    Input {
        base: Arc::from(base),
        edited,
        art: None,
        password: None,
    }
}

/// Signs as the app does, with the password typed, waiting for the background work.
fn sign(w: &mut SignWindow, base: &[u8], edited: Option<Pdf>, out: &Path) -> SignOut {
    w.password = Secret(PASSWORD.into());
    signed_to(w, input(base, edited), out, None)
}

/// Signs with what the window holds as the app does: in memory, then, once signed,
/// saved to `out` over the tab's own file there only at `expect`. What the window did
/// last.
fn signed_to(
    w: &mut SignWindow,
    input: Input,
    out: &Path,
    expect: Option<limarepdf_core::disk::Version>,
) -> SignOut {
    let ctx = Context::default();
    w.start(&ctx, input);
    assert!(w.busy());
    match drawn(w).0 {
        SignOut::Save(u) => {
            w.save(&ctx, *u, out.to_path_buf(), expect);
            assert!(w.busy());
            drawn(w).0
        }
        other => other,
    }
}

/// Waits for the window's background work, if any, to end, leaving its result there.
fn ended(w: &mut SignWindow) {
    fn wait<T>(rx: Receiver<limarepdf_core::Result<T>>) -> Receiver<limarepdf_core::Result<T>> {
        let r = rx
            .recv_timeout(std::time::Duration::from_secs(120))
            .unwrap();
        let (tx, again) = channel();
        tx.send(r).unwrap();
        again
    }
    w.task = match w.task.take() {
        Some(SignTask::Signing(rx, stop)) => Some(SignTask::Signing(wait(rx), stop)),
        Some(SignTask::Saving(rx)) => Some(SignTask::Saving(wait(rx))),
        None => None,
    };
}

/// Draws the signing window as the app does, once its work (if any) is done; returns
/// what it did and its widgets.
fn drawn(w: &mut SignWindow) -> (SignOut, egui::accesskit::TreeUpdate) {
    ended(w);
    let ctx = Context::default();
    ctx.enable_accesskit();
    crate::theme::install(&ctx);
    let mut out = SignOut::Open;
    // A frame drawn again (a window shown first is sized in a pass of its own) keeps
    // what the first pass did, as the app acts on it there.
    let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
        let did = w.ui(ui.ctx());
        if matches!(out, SignOut::Open) {
            out = did;
        }
    });
    // Nothing draws the frame: its font atlas upload is dropped on purpose.
    frame.textures_delta.clear();
    assert!(!w.busy());
    (out, frame.platform_output.accesskit_update.unwrap())
}

/// The signing window drawn on `ctx` as the app draws it, `events` given in the last of a few
/// frames, its work left running: whether it closed, and its widgets then.
fn drawn_busy(
    w: &mut SignWindow,
    ctx: &Context,
    events: Vec<egui::Event>,
) -> (bool, egui::accesskit::TreeUpdate) {
    let (mut closed, mut tree) = (false, None);
    for events in [vec![], vec![], events] {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 800.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            closed |= matches!(w.ui(ui.ctx()), SignOut::Cancel);
        });
        out.textures_delta.clear();
        tree = out.platform_output.accesskit_update;
    }
    (closed, tree.unwrap())
}

/// While signing waits for the timestamp server, Cancel (and Esc) stops it and goes back to
/// the form, saying nothing was signed, what was typed kept; the server's late answer (here,
/// its going away) changes nothing.
#[test]
fn cancel_while_waiting_for_a_timestamp_goes_back_to_the_form() {
    use egui::accesskit::Role;
    use limarepdf_core::timestamp_seam::{Answer, StandIn};
    let (mut w, dir) = window("cancel");
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let base = doc.to_bytes().unwrap();
    let ctx = Context::default();
    ctx.enable_accesskit();
    crate::theme::install(&ctx);
    let cancelled = "Signing was cancelled: the document wasn't signed.";
    for esc in [false, true] {
        // Each stand-in goes silent once, then answers no one.
        let silent = StandIn::start(vec![Answer::Silent]);
        let server = TimestampServer::parse(&silent.address()).unwrap();
        w = w.with_timestamp(Some(server), true);
        w.password = Secret(PASSWORD.into());
        w.reason = "Approved".into();
        w.start(&ctx, input(&base, None));
        for _ in 0..3000 {
            if !silent.requests().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let asked = silent.requests().len();
        assert_eq!(asked, 1, "the timestamp server wasn't asked");
        assert!(w.busy());
        let (_, tree) = drawn_busy(&mut w, &ctx, vec![]);
        let events = if esc {
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }]
        } else {
            let b = (tree.nodes.iter())
                .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Cancel"))
                .and_then(|(_, n)| n.bounds())
                .expect("a Cancel button while signing");
            let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            vec![egui::Event::PointerMoved(at), press(true), press(false)]
        };
        let (closed, _) = drawn_busy(&mut w, &ctx, events);
        assert!(!closed, "the window closed");
        assert!(!w.busy(), "still signing");
        assert_eq!(w.error.as_deref(), Some(cancelled));
        assert_eq!(w.password.0, PASSWORD);
        assert_eq!(w.reason, "Approved");
        drop(silent);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let (_, tree) = drawn_busy(&mut w, &ctx, vec![]);
        assert!(!w.busy());
        assert_eq!(w.error.as_deref(), Some(cancelled));
        let says = |n: &egui::accesskit::Node| [n.label(), n.value()].contains(&Some(cancelled));
        assert!(tree.nodes.iter().any(|(_, n)| says(n)), "not said");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn password_problems_are_said_at_the_password() {
    let (mut w, dir) = window("password");
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let base = doc.to_bytes().unwrap();
    let ctx = Context::default();
    let out = dir.join("signed.pdf");
    w.reason = "Approved".into();
    for certify in [false, true] {
        w.certify = certify;
        // None typed: tried with none, then asked for beside it, with the keyboard
        // there, before the file is asked for (#451).
        assert!(w.ready());
        w.start(&ctx, input(&base, None));
        let (asked, tree) = drawn(&mut w);
        assert!(matches!(asked, SignOut::Open), "the file was asked for");
        said_at(&tree, "Password", "Type the ID's password.");
        assert!(w.error.is_none() && !out.exists());

        // A wrong one: said there too; it is typed again.
        w.password = Secret("not the password".into());
        assert!(w.ready());
        w.start(&ctx, input(&base, None));
        let (asked, tree) = drawn(&mut w);
        assert!(matches!(asked, SignOut::Open), "the file was asked for");
        let wrong = "The password is wrong, or the file is damaged.";
        said_at(&tree, "Password", wrong);
        assert!(w.password.0.is_empty() && w.error.is_none() && !out.exists());
        assert_eq!(w.reason, "Approved");
    }

    // A failure that isn't the password's: at the form's end, the password still
    // typed (#451), and the keyboard in Password, where Enter signs again.
    std::fs::write(dir.join("blocker"), "a file, not a folder").unwrap();
    w.password = Secret(PASSWORD.into());
    w.start(&ctx, input(&base, None));
    let SignOut::Save(u) = drawn(&mut w).0 else {
        panic!("not signed: {:?} {:?}", w.error, w.field_error);
    };
    w.save(&ctx, *u, dir.join("blocker").join("signed.pdf"), None);
    let (_, tree) = drawn(&mut w);
    let e = w.error.clone().unwrap();
    assert!(!e.contains("Type the ID's password"), "{e}");
    assert_eq!(w.password.0, PASSWORD);
    assert!(w.field_error.is_none());
    let field = |name: &str| {
        tree.nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name) && n.role() != egui::accesskit::Role::Label)
            .map(|(id, n)| (*id, n.description().is_none()))
    };
    assert_eq!(field("Password"), Some((tree.focus, true)));
    for name in ["Digital ID", "Reason", "Location"] {
        assert!(field(name).is_some(), "{name} isn't named");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A23: an imported ID with no password signs and certifies with none typed; a
/// password typed for it is wrong.
#[test]
fn an_imported_id_without_a_password_signs_with_none() {
    let dir = std::env::temp_dir().join(format!(
        "limarepdf-digital-{}-no-password",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let store = IdStore::new(dir.join("ids"));
    let file = std::fs::read(format!(
        "{}/../limarepdf-core/tests/data/signatures/ids/empty-password.p12",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    store.import(&file, "", None).unwrap();
    let place = SignPlace::NewBox {
        page: 0,
        rect: [72.0, 72.0, 272.0, 132.0],
    };
    let mut w = SignWindow::new(0, 0, place, "a box".into(), false, false);
    w.store = Ok(store);
    w.reload(None);
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let base = doc.to_bytes().unwrap();
    let ctx = Context::default();
    let out = dir.join("signed.pdf");
    for certify in [false, true] {
        w.certify = certify;
        // A password typed: wrong for this ID, said beside it; nothing written.
        w.password = Secret(PASSWORD.into());
        assert!(w.ready());
        w.start(&ctx, input(&base, None));
        let (_, tree) = drawn(&mut w);
        let wrong = "The password is wrong, or the file is damaged.";
        said_at(&tree, "Password", wrong);
        assert!(!out.exists());

        // None typed: signed, or certified, and valid.
        assert!(w.password.0.is_empty());
        assert!(w.ready());
        let SignOut::Done(s) = signed_to(&mut w, input(&base, None), &out, None) else {
            panic!("not signed: {:?} {:?}", w.error, w.field_error);
        };
        assert_eq!(s.certified, certify);
        let written = std::fs::read(&out).unwrap();
        let rep = limarepdf_core::verify_signatures(
            &written,
            None,
            &limarepdf_core::TrustList::default(),
        )
        .unwrap();
        assert_eq!(rep.signatures.len(), 1);
        assert_eq!(rep.signatures[0].status, limarepdf_core::SigStatus::Valid);
        std::fs::remove_file(&out).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn signing_writes_a_valid_signed_copy() {
    let (mut w, dir) = window("sign");
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let base = doc.to_bytes().unwrap();
    let out = dir.join("signed.pdf");
    let SignOut::Done(s) = sign(&mut w, &base, None, &out) else {
        panic!("not signed: {:?}", w.error);
    };
    assert_eq!(s.signer, "Jane Example");
    assert!(s.self_issued && !s.certified);
    let written = std::fs::read(&out).unwrap();
    assert_eq!(written, s.bytes);
    let rep =
        limarepdf_core::verify_signatures(&written, None, &limarepdf_core::TrustList::default())
            .unwrap();
    assert_eq!(rep.signatures.len(), 1);
    assert_eq!(rep.signatures[0].status, limarepdf_core::SigStatus::Valid);
    assert!(rep.signatures[0].covers_whole_file);
    let _ = std::fs::remove_dir_all(&dir);
}

/// #429: Lock the document after signing, off when the window opens, is offered only
/// where signing allows it: not when certifying, nor while another signature field is
/// empty, nor when the field's own lock locks the document already, as a line says.
/// Ticked, the signature locks the document, and the result says so.
#[test]
fn the_document_lock_is_offered_where_signing_allows_it() {
    let (mut w, dir) = window("lock");
    let offered = |w: &mut SignWindow| {
        let (_, tree) = drawn(w);
        tree.nodes.iter().any(|(_, n)| {
            n.role() == egui::accesskit::Role::CheckBox
                && n.label() == Some("Lock the document after signing")
        })
    };
    let says = |w: &mut SignWindow, text: &str| {
        let (_, tree) = drawn(w);
        let has = |n: &egui::accesskit::Node| n.value().is_some_and(|v| v == text);
        tree.nodes.iter().any(|(_, n)| has(n))
    };
    assert!(offered(&mut w));
    assert!(!w.lock_document);
    w.certify = true;
    assert!(!offered(&mut w), "certifying");
    w.certify = false;
    w.locks.empty_field = Some("Other".into());
    assert!(!offered(&mut w), "another field empty");
    w.locks.empty_field = None;
    w.locks.field = Some(FieldLock::document());
    assert!(!offered(&mut w), "locked by the field");
    let document = "Signing this field locks the whole document: nothing may change after \
                        your signature.";
    assert!(says(&mut w, document));
    w.locks.field = Some(FieldLock {
        action: LockAction::Include,
        fields: vec!["Name".into()],
        permissions: None,
    });
    assert!(offered(&mut w));
    let name = "Signing this field locks the fields \"Name\".";
    assert!(says(&mut w, name));

    // Ticked: signed, locking the document.
    w.locks = SignLocks::default();
    w.lock_document = true;
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let base = doc.to_bytes().unwrap();
    let out = dir.join("signed.pdf");
    let SignOut::Done(s) = sign(&mut w, &base, None, &out) else {
        panic!("not signed: {:?}", w.error);
    };
    assert!(s.locked);
    let trust = limarepdf_core::TrustList::default();
    let rep = limarepdf_core::verify_signatures(&s.bytes, None, &trust).unwrap();
    assert_eq!(rep.signatures[0].locks, Some(FieldLock::document()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// REL-10, decision D7: a signed file the system can't confirm on disk (the folder sync
/// failing, through core's test seam) is signed and written all the same, and comes back
/// not confirmed, which the app says (`a_signed_file_not_confirmed_on_disk`). The ID's
/// folder failing too: the ID made the default is said not confirmed as well.
#[test]
fn a_signed_file_not_confirmed_is_written() {
    let (mut w, dir) = window("not-confirmed");
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let base = doc.to_bytes().unwrap();
    let folder = dir.join("out");
    std::fs::create_dir_all(&folder).unwrap();
    let out = folder.join("signed.pdf");
    limarepdf_core::sync_seam::fail_in(&folder);
    let SignOut::Done(s) = sign(&mut w, &base, None, &out) else {
        panic!("not signed: {:?}", w.error);
    };
    assert!(!s.confirmed);
    assert_eq!(s.default_unsaved, None);
    assert_eq!(std::fs::read(&out).unwrap(), s.bytes);
    limarepdf_core::sync_seam::fail_in(&dir);
    let SignOut::Done(s) = sign(&mut w, &base, None, &out) else {
        panic!("not signed: {:?}", w.error);
    };
    limarepdf_core::sync_seam::stop_failing_in(&dir);
    limarepdf_core::sync_seam::stop_failing_in(&folder);
    assert!(!s.confirmed);
    let why = s.default_unsaved.expect("the default not confirmed");
    assert!(why.contains("couldn't confirm"), "{why}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// PB-99: the tab's own file, changed by another app while it was being signed, isn't
/// replaced; the window says so, as it does when the change is found before signing.
#[test]
fn a_file_changed_while_it_was_signed_is_not_replaced() {
    let (mut w, dir) = window("changed");
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let base = doc.to_bytes().unwrap();
    let folder = dir.join("out");
    std::fs::create_dir_all(&folder).unwrap();
    let out = folder.join("signed.pdf");
    std::fs::write(&out, &base).unwrap();
    let (_, known) = limarepdf_core::disk::read(&out).unwrap();
    let ctx = Context::default();
    let hold = limarepdf_core::commit_seam::hold(&folder);
    w.password = Secret(PASSWORD.into());
    w.start(&ctx, input(&base, None));
    let SignOut::Save(u) = drawn(&mut w).0 else {
        panic!("not signed: {:?} {:?}", w.error, w.field_error);
    };
    w.save(&ctx, *u, out.clone(), Some(known));
    hold.arrived();
    let theirs = b"%PDF-1.7\n% another app's version, longer than before\n".to_vec();
    std::fs::write(&out, &theirs).unwrap();
    hold.release();
    let (out_now, _) = drawn(&mut w);
    assert!(matches!(out_now, SignOut::Open), "signed over their file");
    let error = w.error.clone().expect("no error said");
    assert!(
        error.starts_with("Another app or tab changed this file while"),
        "{error}"
    );
    assert_eq!(std::fs::read(&out).unwrap(), theirs);
    drop(hold);

    // Unchanged since, it is replaced: signed again with the password still typed.
    let (_, now) = limarepdf_core::disk::read(&out).unwrap();
    let SignOut::Done(s) = signed_to(&mut w, input(&base, None), &out, Some(now)) else {
        panic!("not signed: {:?}", w.error);
    };
    assert_eq!(std::fs::read(&out).unwrap(), s.bytes);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wrong_passwords_and_disallowed_changes_are_said() {
    let (mut w, dir) = window("refused");
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let base = doc.to_bytes().unwrap();
    let first = dir.join("first.pdf");
    let SignOut::Done(s) = sign(&mut w, &base, None, &first) else {
        panic!("not signed: {:?}", w.error);
    };

    // A wrong password: said before the file is asked for, nothing written.
    let ctx = Context::default();
    w.password = Secret("not the password".into());
    let out = dir.join("second.pdf");
    w.start(&ctx, input(&s.bytes, None));
    let (asked, _) = drawn(&mut w);
    assert!(matches!(asked, SignOut::Open), "the file was asked for");
    assert!(w.field_error.is_some());
    assert!(!out.exists());

    // A turned page breaks the first signature's rules: asked before the file is, then
    // signed on consent at once, the password still typed (#451).
    let mut turned = Pdf::from_bytes(&s.bytes, None).unwrap();
    turned.rotate_pages(&[0], 90).unwrap();
    w.place = SignPlace::NewBox {
        page: 0,
        rect: [72.0, 300.0, 272.0, 360.0],
    };
    let asked = sign(&mut w, &s.bytes, Some(turned.clone()), &out);
    assert!(matches!(asked, SignOut::Open), "the file was asked for");
    let q = w.disallowed.clone().expect("the question");
    assert!(q.contains("\"Jane Example\""), "{q}");
    assert!(!q.contains("password"), "{q}");
    assert!(!out.exists());
    assert!(matches!(w.sign_anyway(), SignOut::Go));
    assert_eq!(w.password.0, PASSWORD);
    let signed = signed_to(&mut w, input(&s.bytes, Some(turned)), &out, None);
    let SignOut::Done(s2) = signed else {
        panic!("not signed: {:?} {:?}", w.error, w.field_error);
    };
    assert!(w.password.0.is_empty(), "the password kept once saved");
    let rep =
        limarepdf_core::verify_signatures(&s2.bytes, None, &limarepdf_core::TrustList::default())
            .unwrap();
    assert_eq!(rep.signatures.len(), 2);
    assert!(!rep.signatures[0].changes_allowed());
    let _ = std::fs::remove_dir_all(&dir);
}

/// #249: with a timestamp server set, the tick box names it and the signed copy carries
/// its timestamp, the busy text saying it is asked. When none can be had the window
/// says why and offers to sign without one, which signs at once with none, the tick box
/// left ticked; each fits. With no server set there is no tick box.
#[test]
fn a_timestamp_is_asked_for_and_signing_without_one_offered_when_none_comes() {
    use crate::dialogs::{drawn_window, fits, unclear_names};
    use limarepdf_core::timestamp_seam::{Answer, StandIn};
    let tick_box = |tree: &egui::accesskit::TreeUpdate, label: &str| {
        tree.nodes.iter().find_map(|(_, n)| {
            (n.role() == egui::accesskit::Role::CheckBox && n.label() == Some(label))
                .then(|| n.is_disabled())
        })
    };
    let (mut w, dir) = window("timestamp");
    let (_, tree) = drawn(&mut w);
    let offers = |tree: &egui::accesskit::TreeUpdate| {
        (tree.nodes.iter()).any(|(_, n)| n.label().is_some_and(|l| l.contains("timestamp")))
    };
    assert!(!offers(&tree), "no server set");
    assert_eq!(w.timestamp_ticked(), None);

    let authority = StandIn::start(vec![Answer::Grant, Answer::Refuse, Answer::Grant]);
    let server = TimestampServer::parse(&authority.address()).unwrap();
    w = w.with_timestamp(Some(server), true);
    let (_, tree) = drawn(&mut w);
    let named = "Add a timestamp from 127.0.0.1";
    assert_eq!(tick_box(&tree, named), Some(false), "offered");
    let mut doc = Pdf::from_text("Hello", (612.0, 792.0)).unwrap();
    let base = doc.to_bytes().unwrap();
    let stamped = |bytes: &[u8]| {
        let rep =
            limarepdf_core::verify_signatures(bytes, None, &limarepdf_core::TrustList::default())
                .unwrap();
        assert_eq!(rep.signatures[0].status, limarepdf_core::SigStatus::Valid);
        rep.signatures[0].timestamp.is_some()
    };
    let first = dir.join("first.pdf");
    let SignOut::Done(s) = sign(&mut w, &base, None, &first) else {
        panic!("not signed: {:?}", w.error);
    };
    assert!(stamped(&s.bytes));

    // Refused: asked before the file is, then signed at once without one.
    let second = dir.join("second.pdf");
    let asked = sign(&mut w, &base, None, &second);
    assert!(matches!(asked, SignOut::Open), "the file was asked for");
    let why = w.no_timestamp.clone().expect("the question");
    assert!(
        why.starts_with(
            "No timestamp could be had, so nothing was signed: the timestamp server \
                 127.0.0.1 refused to give a timestamp"
        ),
        "{why}"
    );
    assert!(!second.exists());
    let size = egui::vec2(400.0, 300.0);
    let (tree, window) = drawn_window(size, |ctx| {
        w.ui(ctx);
    });
    fits(&tree, window, size, &["Sign without timestamp", "Cancel"]).unwrap();
    assert_eq!(unclear_names(&tree), [""; 0]);
    assert!(matches!(w.sign_without_timestamp(), SignOut::Go));
    let signed = signed_to(&mut w, input(&base, None), &second, None);
    let SignOut::Done(s2) = signed else {
        panic!("not signed: {:?} {:?}", w.error, w.field_error);
    };
    assert!(!stamped(&s2.bytes));
    assert_eq!(w.timestamp_ticked(), Some(true), "left ticked");
    assert_eq!(authority.requests().len(), 2, "asked once each time");

    // While it is asked, the busy text says so.
    let (_tx, rx) = channel();
    w.task = Some(SignTask::Signing(rx, Arc::default()));
    w.asking = Some("127.0.0.1".into());
    let (tree, _) = drawn_window(size, |ctx| {
        w.ui(ctx);
    });
    let busy = "Signing and asking 127.0.0.1 for a timestamp…";
    assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some(busy)));
    w.task = None;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn passwords_are_overwritten() {
    let mut s = String::from("correct horse");
    wipe(&mut s);
    assert_eq!(s.len(), 13);
    assert!(s.bytes().all(|b| b == 0));
}

#[test]
fn the_question_names_each_earlier_signer() {
    let d = DisallowedChanges {
        signers: vec![
            ("\"Jane Doe\"".into(), vec!["page 1 turned".into()]),
            ("an earlier signer".into(), vec!["a page added".into()]),
        ],
    };
    let q = disallowed_text(&d);
    assert!(q.contains("\"Jane Doe\": page 1 turned"));
    assert!(q.contains("An earlier signer: a page added"));
    // Signed at once with the password still typed (#451).
    assert!(q.ends_with("Sign anyway?"), "{q}");
}

// ------------------------------------------------------------------ Digital IDs window

/// A folder of its own for a test, with `blocker`, a file no folder can be made in.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("limarepdf-ids-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("blocker"), "a file, not a folder").unwrap();
    dir
}

/// A store in `dir` holding Jane Example's new ID.
fn store_with_id(dir: &Path) -> (IdStore, DigitalId) {
    let store = IdStore::new(dir.join("ids"));
    let new = NewId {
        name: "Jane Example".into(),
        ..NewId::default()
    };
    let id = store.create(&new, PASSWORD).unwrap().id;
    (store, id)
}

fn ids_window(store: IdStore) -> IdsWindow {
    IdsWindow::with_store(Ok(store))
}

/// The app's check when no file is open in a tab or being written.
fn free(_: &Path) -> Option<String> {
    None
}

/// The running task's form, which must hold no passwords.
fn running(w: &IdsWindow) -> &Page {
    &w.task.as_ref().expect("work started").form
}

/// Waits for the window's work, then draws it as the app does; returns its widgets.
fn finish(w: &mut IdsWindow) -> egui::accesskit::TreeUpdate {
    finish_with(w).1
}

/// [`finish`], with what the window did as it ended: what the first pass of the frame
/// did, which the app acts on.
fn finish_with(w: &mut IdsWindow) -> (IdsOut, egui::accesskit::TreeUpdate) {
    let task = w.task.as_mut().expect("work started");
    let r = task
        .rx
        .recv_timeout(std::time::Duration::from_secs(120))
        .unwrap();
    let (tx, again) = channel();
    tx.send(r).unwrap();
    task.rx = again;
    let ctx = Context::default();
    ctx.enable_accesskit();
    crate::theme::install(&ctx);
    let mut out = None;
    let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
        let did = w.ui(ui.ctx(), "", &free);
        out.get_or_insert(did);
    });
    frame.textures_delta.clear();
    assert!(w.task.is_none());
    let tree = frame.platform_output.accesskit_update.unwrap();
    (out.expect("the window drawn"), tree)
}

/// #452: an ID imported in the Digital IDs window is named for the signing window, which
/// chooses it, though it couldn't be made the default; IDs of one name are told apart in
/// the lists by when they became valid, to the second when that was the same day, by
/// their fingerprint when even that is the same, and the default and an ID that can't
/// sign are marked.
#[test]
fn an_id_imported_is_chosen_and_ids_of_one_name_told_apart() {
    let dir = scratch("import-chosen");
    let (store, jane) = store_with_id(&dir);
    let place = SignPlace::NewBox {
        page: 0,
        rect: [72.0, 72.0, 272.0, 132.0],
    };
    let mut s = SignWindow::new(0, 0, place, "a box".into(), false, false);
    s.store = Ok(store.clone());
    s.reload(None);
    // Pat's ID, from a file of its own.
    let other = IdStore::new(dir.join("other"));
    let password = password_seam::made_up();
    let new = NewId {
        name: "Pat Example".into(),
        ..NewId::default()
    };
    let pat = other.create(&new, &password).unwrap().id;
    let unlocked = other.unlock(&pat, &password).unwrap();
    let file = dir.join("pat.p12");
    std::fs::write(&file, unlocked.to_p12(&password).unwrap()).unwrap();
    // A folder has the name of the file that notes the default.
    std::fs::remove_file(dir.join("ids").join("default.txt")).unwrap();
    std::fs::create_dir_all(dir.join("ids").join("default.txt")).unwrap();
    let mut w = ids_window(store.clone());
    w.import(&Context::default(), import_form(&file, &password));
    let (out, _) = finish_with(&mut w);
    let imported = out.chosen.expect("the ID imported isn't named");
    assert!(out.changed);
    assert_eq!(w.list.ids[w.pick].name, imported, "the Digital IDs window");
    s.reload(Some(&imported));
    let id = &s.list.ids[s.pick];
    assert_eq!(id.name, imported, "the signing window");
    assert!(!id.default);
    assert_eq!(listed(&s.list.ids, id), "Pat Example");

    // Another of Jane's, the default, made the day before, earlier the same day, the
    // same second.
    let mut jane = jane;
    jane.default = false;
    let mut twin = jane.clone();
    twin.name = "jane-example-2".into();
    twin.default = true;
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    let shown = |twin: &DigitalId| {
        let ids = [jane.clone(), twin.clone()];
        (listed(&ids, &ids[0]), listed(&ids, &ids[1]))
    };
    twin.cert.not_before = jane.cert.not_before - day;
    let at = |id: &DigitalId, f: &str| id.cert.not_before.format(f).to_string();
    let jane_day = format!("Jane Example, valid from {}", at(&jane, "%Y-%m-%d"));
    let twin_day = format!(
        "Jane Example, valid from {} (default)",
        at(&twin, "%Y-%m-%d")
    );
    assert_eq!(shown(&twin), (jane_day, twin_day));
    twin.cert.not_before = jane.cert.not_before - std::time::Duration::from_secs(1);
    if at(&twin, "%Y-%m-%d") == at(&jane, "%Y-%m-%d") {
        let f = "%Y-%m-%d %H:%M:%S";
        let (a, b) = shown(&twin);
        assert_eq!(a, format!("Jane Example, valid from {} UTC", at(&jane, f)));
        assert_eq!(
            b,
            format!("Jane Example, valid from {} UTC (default)", at(&twin, f))
        );
    }
    twin.cert.not_before = jane.cert.not_before;
    twin.cert.sha256 = "AB:CD:EF:01:23".into();
    twin.cert.not_after = jane.cert.not_before;
    let printed = "Jane Example, fingerprint AB:CD:EF (default) (can't sign)";
    assert_eq!(shown(&twin).1, printed);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The form's error is shown with `label`'s field, which has the keyboard and says the
/// error to a screen reader.
fn said_at(tree: &egui::accesskit::TreeUpdate, label: &str, error: &str) {
    let (id, node) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.description() == Some(error))
        .unwrap_or_else(|| panic!("no field says {error:?}"));
    assert_eq!(node.label(), Some(label));
    assert_eq!(tree.focus, *id, "the keyboard is in {label}");
}

/// Draws the window as the app does; returns its widgets.
fn shown(w: &mut IdsWindow) -> egui::accesskit::TreeUpdate {
    let ctx = Context::default();
    ctx.enable_accesskit();
    crate::theme::install(&ctx);
    let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
        w.ui(ui.ctx(), "", &free);
    });
    frame.textures_delta.clear();
    frame.platform_output.accesskit_update.unwrap()
}

/// G06: every control of the signing window, signing or certifying, and of the Digital
/// IDs window's list and forms says what it is.
#[test]
fn digital_id_controls_are_named() {
    let (mut w, dir) = window("names");
    for certify in [false, true] {
        w.certify = certify;
        let (_, tree) = drawn(&mut w);
        let unclear = crate::dialogs::unclear_names(&tree);
        assert_eq!(unclear, [""; 0], "certifying: {certify}");
    }
    let _ = std::fs::remove_dir_all(&dir);

    let dir = scratch("names");
    let (store, id) = store_with_id(&dir);
    let mut w = ids_window(store);
    let create = CreateForm {
        name: "Jane Example".into(),
        organisation: String::new(),
        email: String::new(),
        password: Secret::default(),
        again: Secret::default(),
        error: None,
        focus: None,
    };
    let export = ExportForm {
        id,
        kind: ExportKind::Key,
        password: Secret::default(),
        fresh: true,
        new_password: Secret::default(),
        again: Secret::default(),
        error: None,
        focus: None,
    };
    let import = blank_import_form(&dir.join("jane.p12"));
    for (what, page) in [
        ("the list", Page::List),
        ("a new ID", Page::Create(create)),
        ("importing", Page::Import(import)),
        ("exporting", Page::Export(Box::new(export))),
    ] {
        w.page = page;
        let unclear = crate::dialogs::unclear_names(&shown(&mut w));
        assert_eq!(unclear, [""; 0], "{what}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// G08: the Digital IDs window's list and forms, and Sign and Certify, on short and
/// narrow screens: the window inside the screen with its buttons in view, and every
/// control clearly named. While work runs, the window says what it is doing, offers no
/// buttons (the work can't be stopped) and stays open on Esc; Esc closes the list and
/// an empty signing window, never a form with something typed in.
#[test]
fn digital_windows_fit_short_screens_and_say_when_busy() {
    use crate::dialogs::{drawn_window, fits, unclear_names};
    let dir = scratch("short");
    let (store, id) = store_with_id(&dir);
    let mut w = ids_window(store);
    let sizes = [
        egui::vec2(1200.0, 300.0),
        egui::vec2(400.0, 300.0),
        egui::vec2(400.0, 800.0),
    ];
    let create = || CreateForm {
        name: "Jane Example".into(),
        organisation: "Example Ltd".into(),
        email: String::new(),
        password: Secret::default(),
        again: Secret::default(),
        error: Some((Field::Form, "Making the folder failed.".into())),
        focus: None,
    };
    for size in sizes {
        let export = ExportForm {
            id: id.clone(),
            kind: ExportKind::Key,
            password: Secret::default(),
            fresh: true,
            new_password: Secret::default(),
            again: Secret::default(),
            error: None,
            focus: None,
        };
        let import = blank_import_form(&dir.join("jane.p12"));
        for (page, buttons) in [
            (Page::List, &["Create…", "Import…", "Close"][..]),
            (Page::Create(create()), &["Create", "Back"]),
            (Page::Import(import), &["Import", "Back"]),
            (Page::Export(Box::new(export)), &["Export…", "Back"]),
        ] {
            w.page = page;
            let (tree, window) = drawn_window(size, |ctx| {
                w.ui(ctx, "", &free);
            });
            fits(&tree, window, size, buttons).unwrap();
            assert_eq!(unclear_names(&tree), [""; 0], "{size:?}");
        }

        // Work running: what it is, no buttons, Esc ignored.
        let (_tx, rx) = channel();
        w.page = Page::List;
        w.task = Some(Task {
            what: "Making the digital ID…",
            form: Page::Create(create()),
            rx,
        });
        let (tree, window) = drawn_window(size, |ctx| {
            w.ui(ctx, "", &free);
        });
        fits(&tree, window, size, &[]).unwrap();
        let busy = tree
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some("Making the digital ID…"));
        assert!(busy, "{size:?}: doesn't say what it is doing");
        let buttons = tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::accesskit::Role::Button)
            .count();
        assert_eq!(buttons, 0, "{size:?}: buttons while busy");
        assert!(
            !esc_closes(|ctx| w.ui(ctx, "", &free).close),
            "{size:?}: Esc while busy"
        );
        w.task = None;
    }
    // Esc: the list closes; a form doesn't.
    w.page = Page::List;
    assert!(esc_closes(|ctx| w.ui(ctx, "", &free).close));
    w.page = Page::Create(create());
    assert!(!esc_closes(|ctx| w.ui(ctx, "", &free).close));
    let _ = std::fs::remove_dir_all(&dir);

    let (mut w, dir) = window("short");
    for size in sizes {
        for certify in [false, true] {
            w.certify = certify;
            let go = if certify { "Certify…" } else { "Sign…" };
            let (tree, window) = drawn_window(size, |ctx| {
                w.ui(ctx);
            });
            fits(&tree, window, size, &[go, "Digital IDs…", "Cancel"])
                .unwrap_or_else(|e| panic!("certify {certify}: {e}"));
            assert_eq!(unclear_names(&tree), [""; 0], "{size:?}");
        }
    }
    let cancelled = |w: &mut SignWindow| esc_closes(|ctx| matches!(w.ui(ctx), SignOut::Cancel));
    assert!(cancelled(&mut w), "Esc kept the empty window");
    w.reason = "Approved".into();
    assert!(
        !cancelled(&mut w),
        "Esc closed a window with a reason typed"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// PB-10: Sign and Certify fit a 1200 × 800 window without scrolling, with a
/// self-issued ID's note, and Sign with a field's lock said and Lock the document
/// after signing (#429), each with and without a timestamp offered (#249): the last line
/// is as far above the buttons in each, as when it fits (squeezed into a scrolling area,
/// it comes closer).
#[test]
fn sign_and_certify_fit_800_points_high() {
    use crate::dialogs::drawn_window;
    let (mut w, dir) = window("fit-800");
    let mut gaps = Vec::new();
    let name = |i| format!("Long field name number {i}");
    let names: Vec<String> = (1..=8).map(name).collect();
    let lock = FieldLock {
        action: LockAction::Exclude,
        fields: names,
        permissions: Some(Permissions::FormFilling),
    };
    let server = TimestampServer::parse("http://timestamp.digicert.com").ok();
    let cases = [(false, None), (false, Some(lock)), (true, None)];
    for ((certify, lock), timestamp) in cases.iter().flat_map(|c| [(c, None), (c, server.clone())])
    {
        w.certify = *certify;
        w.locks.field = lock.clone();
        w.timestamp = timestamp;
        let (tree, _) = drawn_window(egui::vec2(1200.0, 800.0), |ctx| {
            w.ui(ctx);
        });
        let rect = |found: &dyn Fn(&egui::accesskit::Node) -> bool| {
            let (_, n) = tree.nodes.iter().find(|(_, n)| found(n)).unwrap();
            let b = n.bounds().unwrap();
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            )
        };
        let last = rect(&|n| {
            n.role() == egui::accesskit::Role::Label
                && n.value()
                    .is_some_and(|v| v.contains("The signature covers this document"))
        });
        let cancel = rect(&|n| n.label() == Some("Cancel"));
        gaps.push(cancel.top() - last.bottom());
    }
    let most = gaps.iter().copied().fold(f32::MIN, f32::max);
    let fit = gaps.iter().all(|&g| g >= most - 0.5);
    assert!(fit, "one scrolls: {gaps:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whether the window `show` draws (returning whether it closes) closes on Esc.
fn esc_closes(mut show: impl FnMut(&Context) -> bool) -> bool {
    let ctx = Context::default();
    crate::theme::install(&ctx);
    let esc = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    let mut closed = false;
    for events in [vec![], vec![], vec![], vec![], vec![esc]] {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 800.0),
            )),
            events,
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| closed = show(ui.ctx()))
            .textures_delta
            .clear();
    }
    closed
}

/// Batch 7b: the digital ID forms and the signing window label their fields above
/// them, as Print does (the user, 2026-10-22: "above for consistency"), wide and
/// narrow; a signature's Reason and Location side by side when there is room, and
/// the window titled with the task.
#[test]
fn digital_id_forms_have_labels_above_their_fields() {
    use crate::dialogs::{drawn as settled, label_above};
    let dir = scratch("labels");
    let (store, id) = store_with_id(&dir);
    let mut w = ids_window(store);
    for size in [egui::vec2(1200.0, 900.0), egui::vec2(400.0, 900.0)] {
        let create = CreateForm {
            name: "Jane Example".into(),
            organisation: String::new(),
            email: String::new(),
            password: Secret::default(),
            again: Secret::default(),
            error: None,
            focus: None,
        };
        let export = ExportForm {
            id: id.clone(),
            kind: ExportKind::Key,
            password: Secret::default(),
            fresh: true,
            new_password: Secret::default(),
            again: Secret::default(),
            error: None,
            focus: None,
        };
        let import = blank_import_form(&dir.join("jane.p12"));
        for (title, page, labels) in [
            (
                "Create a digital ID",
                Page::Create(create),
                &[
                    "Name",
                    "Organisation",
                    "Email",
                    "Password",
                    "Confirm password",
                ][..],
            ),
            ("Import a digital ID", Page::Import(import), &["Password"]),
            (
                "Export \"Jane Example\"",
                Page::Export(Box::new(export)),
                &["ID's password", "New password", "Confirm password"],
            ),
        ] {
            w.page = page;
            let tree = settled(size, |ctx| {
                w.ui(ctx, "", &free);
            });
            let shown = tree.nodes.iter().any(|(_, n)| n.value() == Some(title));
            assert!(shown, "{size:?}: no title {title:?}");
            for l in labels {
                label_above(&tree, l).unwrap_or_else(|e| panic!("{size:?}: {e}"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);

    let (mut w, dir) = window("labels");
    for (size, beside) in [
        (egui::vec2(1200.0, 900.0), true),
        (egui::vec2(400.0, 900.0), false),
    ] {
        for certify in [false, true] {
            w.certify = certify;
            let tree = settled(size, |ctx| {
                w.ui(ctx);
            });
            for l in ["Digital ID", "Password", "Reason", "Location"] {
                label_above(&tree, l).unwrap_or_else(|e| panic!("{size:?}: {e}"));
            }
            let at = |name: &str| {
                let (_, n) = tree
                    .nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(name))
                    .unwrap_or_else(|| panic!("no {name}"));
                let b = n.bounds().unwrap();
                egui::Rect::from_min_max(
                    egui::pos2(b.x0 as f32, b.y0 as f32),
                    egui::pos2(b.x1 as f32, b.y1 as f32),
                )
            };
            let (reason, location) = (at("Reason"), at("Location"));
            if beside {
                assert!((reason.top() - location.top()).abs() < 1.0, "{size:?}");
                assert!(location.left() > reason.right(), "{size:?}");
            } else {
                assert!(location.top() > reason.bottom(), "{size:?}");
            }
            let heading = |n: &egui::accesskit::Node| n.value() == Some("Others may");
            let shown = tree.nodes.iter().any(|(_, n)| heading(n));
            assert_eq!(shown, certify, "{size:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// An import form for `file`, its password not typed yet.
fn blank_import_form(file: &Path) -> ImportForm {
    ImportForm {
        file: file.to_path_buf(),
        password: Secret::default(),
        error: None,
        focus: None,
    }
}

fn import_form(file: &Path, password: &str) -> ImportForm {
    ImportForm {
        password: Secret(password.into()),
        ..blank_import_form(file)
    }
}

#[test]
fn a_failed_import_comes_back_to_its_form() {
    let dir = scratch("import");
    let (store, id) = store_with_id(&dir.join("other"));
    let file = dir.join("jane.p12");
    let p12 = store
        .unlock(&id, PASSWORD)
        .unwrap()
        .to_p12(PASSWORD)
        .unwrap();
    std::fs::write(&file, &p12).unwrap();
    let mut w = ids_window(IdStore::new(dir.join("ids")));
    let ctx = Context::default();

    // A wrong password: said beside the password, which is to be typed again.
    w.import(&ctx, import_form(&file, &password_seam::made_up()));
    let Page::Import(f) = running(&w) else {
        panic!("not importing")
    };
    assert!(
        f.password.0.is_empty(),
        "the password is handed over, not kept"
    );
    let tree = finish(&mut w);
    let Page::Import(f) = &w.page else {
        panic!("not back at the form")
    };
    assert_eq!(f.file, file);
    assert!(f.password.0.is_empty());
    let (field, text) = f.error.clone().unwrap();
    assert_eq!(field, Field::Password);
    assert!(text.starts_with("The password is wrong"), "{text}");
    said_at(&tree, "Password", &text);
    assert!(w.note.is_none() && w.list.ids.is_empty());

    // The file gone: said at the form's end, with what to do.
    std::fs::remove_file(&file).unwrap();
    w.page = Page::List;
    w.import(&ctx, import_form(&file, PASSWORD));
    finish(&mut w);
    let Page::Import(f) = &w.page else {
        panic!("not back at the form")
    };
    let (field, text) = f.error.clone().unwrap();
    assert_eq!(field, Field::Form);
    assert!(text.starts_with("Reading "), "{text}");
    assert!(
        text.ends_with("Type the password again to try again."),
        "{text}"
    );

    // Tried again: imported, and the list says so.
    std::fs::write(&file, &p12).unwrap();
    w.page = Page::List;
    w.import(&ctx, import_form(&file, PASSWORD));
    finish(&mut w);
    assert!(matches!(w.page, Page::List));
    let (said, text) = w.note.clone().unwrap();
    assert!(
        said == Said::Done && text.starts_with("Imported \"Jane Example\""),
        "{text}"
    );
    assert_eq!(w.list.ids.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// BUG-14: an ID imported whose default can't be noted is imported, and the window
/// says so with a warning, never as a failure that a second try would repeat.
#[test]
fn an_import_whose_default_can_t_be_kept_is_said_as_done() {
    let dir = scratch("import-no-default");
    let file = std::path::PathBuf::from(format!(
        "{}/../limarepdf-core/tests/data/signatures/ids/p256.p12",
        env!("CARGO_MANIFEST_DIR")
    ));
    // A folder has the name of the file that notes the default.
    std::fs::create_dir_all(dir.join("ids").join("default.txt")).unwrap();
    let mut w = ids_window(IdStore::new(dir.join("ids")));
    let ctx = Context::default();
    w.import(&ctx, import_form(&file, "mpe-test-password"));
    let tree = finish(&mut w);
    assert!(matches!(w.page, Page::List));
    let (said, text) = w.note.clone().unwrap();
    assert_eq!(said, Said::Warning, "{text}");
    let head = "Imported \"Test Signer P-256\". But it couldn't be made the default for \
                    signing (";
    assert!(text.starts_with(head), "{text}");
    assert!(text.contains("still holds the ID"), "{text}");
    let shown = tree
        .nodes
        .iter()
        .any(|(_, n)| n.value() == Some(text.as_str()));
    assert!(shown, "the note isn't shown");
    assert_eq!(w.list.ids.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_export_comes_back_to_its_form() {
    let dir = scratch("export");
    let (store, id) = store_with_id(&dir);
    let mut w = ids_window(store);
    let ctx = Context::default();
    let new = password_seam::made_up();
    let form = |kind, password: &str| {
        Box::new(ExportForm {
            id: id.clone(),
            kind,
            password: Secret(password.into()),
            fresh: true,
            new_password: Secret(new.clone()),
            again: Secret(new.clone()),
            error: None,
            focus: None,
        })
    };
    let out = dir.join("jane.p12");

    // A wrong password for the ID: said beside it; every password is to be typed again.
    w.export_key(
        &ctx,
        form(ExportKind::Key, "not the password"),
        out.clone(),
        &free,
    );
    let Page::Export(f) = running(&w) else {
        panic!("not exporting")
    };
    assert!(f.password.0.is_empty() && f.new_password.0.is_empty() && f.again.0.is_empty());
    let tree = finish(&mut w);
    let Page::Export(f) = &w.page else {
        panic!("not back at the form")
    };
    assert!(f.kind == ExportKind::Key && f.fresh && f.id.name == id.name);
    assert!(f.password.0.is_empty() && f.new_password.0.is_empty() && f.again.0.is_empty());
    let (field, text) = f.error.clone().unwrap();
    assert_eq!(field, Field::Password);
    said_at(&tree, "ID's password", &text);
    assert!(!out.exists() && w.note.is_none());

    // Nowhere to write it: said at the form's end.
    let nowhere = dir.join("blocker").join("jane.p12");
    w.page = Page::List;
    w.export_key(
        &ctx,
        form(ExportKind::Key, PASSWORD),
        nowhere.clone(),
        &free,
    );
    finish(&mut w);
    let Page::Export(f) = &w.page else {
        panic!("not back at the form")
    };
    let (field, text) = f.error.clone().unwrap();
    assert_eq!(field, Field::Form);
    assert!(
        text.ends_with("Type the passwords again to try again."),
        "{text}"
    );

    // The certificate alone, nowhere to write it: the form stays too.
    w.page = Page::List;
    w.export_certificate(form(ExportKind::Certificate, ""), &nowhere, &free);
    let Page::Export(f) = &w.page else {
        panic!("not back at the form")
    };
    assert_eq!(f.error.as_ref().map(|e| e.0), Some(Field::Form));
    assert!(w.note.is_none());

    // Tried again: saved under the new password.
    w.page = Page::List;
    w.export_key(&ctx, form(ExportKind::Key, PASSWORD), out.clone(), &free);
    finish(&mut w);
    assert!(matches!(w.page, Page::List));
    let (said, text) = w.note.clone().unwrap();
    assert!(
        said == Said::Done && text.contains("the new password"),
        "{text}"
    );
    let back = IdStore::new(dir.join("back"));
    back.import(&std::fs::read(&out).unwrap(), &new, None)
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_saved_certificate_says_where_recipients_trust_it() {
    let dir = scratch("export-cert");
    let (store, id) = store_with_id(&dir);
    let mut w = ids_window(store);
    let form = Box::new(ExportForm {
        id,
        kind: ExportKind::Certificate,
        password: Secret(String::new()),
        fresh: true,
        new_password: Secret(String::new()),
        again: Secret(String::new()),
        error: None,
        focus: None,
    });
    let out = dir.join("jane.cer");
    w.export_certificate(form, &out, &free);
    assert!(out.exists());
    let (said, text) = w.note.clone().unwrap();
    assert_eq!(said, Said::Done, "{text}");
    // The way there, as the menus have it.
    let way = "Forms and sign > Digital signature > Trusted certificates… > Add certificate \
                   file…";
    assert!(text.contains(way), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// PB-167: nothing is exported into the ID store's folder, where a certificate would
/// take the place of an ID's file and its key: refused by the app's check
/// ([`in_id_folder`], PB-170), the form stays and says why, and the ID still opens.
#[test]
fn an_export_never_goes_in_the_id_stores_folder() {
    let dir = scratch("export-store");
    let (store, id) = store_with_id(&dir);
    let kept = std::fs::read(&id.path).unwrap();
    let mut w = ids_window(store.clone());
    let taken = |p: &Path| in_id_folder(p, store.dir());
    let ctx = Context::default();
    let form = |kind| {
        Box::new(ExportForm {
            id: id.clone(),
            kind,
            password: Secret(PASSWORD.into()),
            fresh: false,
            new_password: Secret::default(),
            again: Secret::default(),
            error: None,
            focus: None,
        })
    };
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut places = vec![
        id.path.clone(),
        store.dir().join("default.txt"),
        store.dir().join("jane.cer"),
    ];
    // By a link to the folder: a certificate is written where a link leads.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(store.dir(), dir.join("link")).unwrap();
        places.push(dir.join("link").join(id.path.file_name().unwrap()));
    }
    for path in places {
        for (what, kind) in [
            ("certificate", ExportKind::Certificate),
            ("ID", ExportKind::Key),
        ] {
            w.page = Page::List;
            match kind {
                ExportKind::Certificate => w.export_certificate(form(kind), &path, &taken),
                ExportKind::Key => w.export_key(&ctx, form(kind), path.clone(), &taken),
            }
            if w.task.is_some() {
                finish(&mut w);
            }
            let Page::Export(f) = &w.page else {
                panic!("{what} written to {}: {:?}", path.display(), w.note)
            };
            let (field, text) = f.error.clone().unwrap();
            assert_eq!(field, Field::Form);
            let why = "LimarePDF keeps its digital IDs in that folder";
            let to = path.display();
            assert!(text.starts_with(why), "{what} to {to}: {text}");
        }
    }
    assert!(w.note.is_none());
    assert_eq!(std::fs::read(&id.path).unwrap(), kept);
    assert!(!store.dir().join("jane.cer").exists());
    store.unlock(&id, PASSWORD).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// PB-167: an export is refused a file the app holds (open in a tab, or being written),
/// asked by the name chosen: the form stays with the app's reason and its passwords,
/// and the file is left as it was.
#[test]
fn an_export_is_refused_a_file_the_app_holds() {
    let dir = scratch("export-taken");
    let (store, id) = store_with_id(&dir);
    let mut w = ids_window(store);
    let ctx = Context::default();
    let held = dir.join("doc.pdf");
    std::fs::write(&held, "a document open in a tab").unwrap();
    let why = "\"doc.pdf\" is open in a tab. Close that tab first, or choose another name. \
                   Nothing was saved.";
    let asked = std::cell::RefCell::new(Vec::new());
    let taken = |p: &Path| {
        asked.borrow_mut().push(p.to_path_buf());
        Some(why.to_string())
    };
    for kind in [ExportKind::Certificate, ExportKind::Key] {
        let form = Box::new(ExportForm {
            id: id.clone(),
            kind,
            password: Secret(PASSWORD.into()),
            fresh: false,
            new_password: Secret::default(),
            again: Secret::default(),
            error: None,
            focus: None,
        });
        w.page = Page::List;
        match kind {
            ExportKind::Certificate => w.export_certificate(form, &held, &taken),
            ExportKind::Key => w.export_key(&ctx, form, held.clone(), &taken),
        }
        assert!(!w.busy(), "the export started");
        let Page::Export(f) = &w.page else {
            panic!("not back at the form: {:?}", w.note)
        };
        assert_eq!(f.error, Some((Field::Form, why.to_string())));
        assert_eq!(f.password.0, PASSWORD);
    }
    assert_eq!(*asked.borrow(), [held.clone(), held.clone()]);
    let left = std::fs::read_to_string(&held).unwrap();
    assert_eq!(left, "a document open in a tab");
    assert!(w.note.is_none() && w.exporting.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// PB-167: an ID's export hands its file to the app once, the first time the window is
/// drawn after it starts, for the app to claim until the window is no longer busy. A
/// certificate, written at once, and an export refused hand nothing.
#[test]
fn an_id_exports_file_is_handed_to_the_app() {
    let dir = scratch("export-claim");
    let (store, id) = store_with_id(&dir);
    let mut w = ids_window(store);
    let ctx = Context::default();
    let form = |kind| {
        Box::new(ExportForm {
            id: id.clone(),
            kind,
            password: Secret(PASSWORD.into()),
            fresh: false,
            new_password: Secret::default(),
            again: Secret::default(),
            error: None,
            focus: None,
        })
    };
    // The files handed over a frame, however many times egui draws it.
    let handed = |w: &mut IdsWindow| {
        let ctx = Context::default();
        let mut files = Vec::new();
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            files.extend(w.ui(ui.ctx(), "", &free).exporting);
        });
        frame.textures_delta.clear();
        files
    };
    let out = dir.join("jane.p12");
    w.export_key(&ctx, form(ExportKind::Key), out.clone(), &free);
    assert!(w.busy());
    assert_eq!(handed(&mut w), std::slice::from_ref(&out));
    if w.busy() {
        finish(&mut w);
    }
    assert!(handed(&mut w).is_empty() && !w.busy());
    assert!(out.exists());

    w.export_certificate(form(ExportKind::Certificate), &dir.join("jane.cer"), &free);
    assert!(dir.join("jane.cer").exists());
    // Refused by the app, as an export into the folder of digital IDs is.
    let ids = |p: &Path| in_id_folder(p, id.path.parent().unwrap());
    w.export_key(&ctx, form(ExportKind::Key), id.path.clone(), &ids);
    assert!(handed(&mut w).is_empty() && !w.busy());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_new_id_comes_back_to_its_form() {
    let dir = scratch("create");
    // The store's folder can't be made: the ID is made, then can't be kept.
    let mut w = ids_window(IdStore::new(dir.join("blocker").join("ids")));
    let ctx = Context::default();
    let form = || CreateForm {
        name: "Jane Example".into(),
        organisation: "Example Ltd".into(),
        email: "jane@example.com".into(),
        password: Secret(PASSWORD.into()),
        again: Secret(PASSWORD.into()),
        error: None,
        focus: None,
    };
    w.create(&ctx, form());
    let Page::Create(f) = running(&w) else {
        panic!("not making an ID")
    };
    assert!(f.password.0.is_empty() && f.again.0.is_empty());
    let tree = finish(&mut w);
    let Page::Create(f) = &w.page else {
        panic!("not back at the form")
    };
    assert_eq!(
        (f.name.as_str(), f.organisation.as_str(), f.email.as_str()),
        ("Jane Example", "Example Ltd", "jane@example.com")
    );
    assert!(f.password.0.is_empty() && f.again.0.is_empty());
    let (field, text) = f.error.clone().unwrap();
    assert_eq!(field, Field::Form);
    assert!(text.starts_with("Making the folder "), "{text}");
    assert!(
        text.ends_with("Type the passwords again to try again."),
        "{text}"
    );
    // Shown at the form's end; the keyboard is in Password, to type it again.
    let password = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Password") && n.description().is_none())
        .map(|(id, _)| *id);
    assert_eq!(Some(tree.focus), password);
    assert!(w.note.is_none());

    // Tried again with somewhere to keep it: made.
    w.store = Ok(IdStore::new(dir.join("ids")));
    w.page = Page::List;
    w.create(&ctx, form());
    finish(&mut w);
    assert!(matches!(w.page, Page::List));
    let (said, text) = w.note.clone().unwrap();
    assert!(
        said == Said::Done && text.starts_with("Made the digital ID"),
        "{text}"
    );
    assert_eq!(w.list.ids.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
