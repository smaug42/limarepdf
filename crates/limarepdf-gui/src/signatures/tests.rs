use super::*;
use limarepdf_core::{Change, ChangeKind, Pdf, Refusal, SigWarning};

/// A committed sample signed file (pyHanko and node-signpdf, MIT).
fn sample(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../limarepdf-core/tests/data/signatures/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn report(name: &str, trust: &TrustList) -> SignatureReport {
    limarepdf_core::verify_signatures(&sample(name), None, trust).unwrap()
}

/// The text of the banner for a report.
fn banner_of(r: SignatureReport) -> Banner {
    banner(&checked(r)).expect("a banner")
}

const SELF_MADE: &str = "node-signpdf/signed.pdf";
/// Alice's signature, with an embedded timestamp from an authority under "Root CA", then
/// a document timestamp.
const LTA: &str = "pyhanko/pades-lta-dss-indirect-arrs-test.pdf";

#[test]
fn unknown_signer_is_caution() {
    let r = report(SELF_MADE, &TrustList::default());
    let s = &r.signatures[0];
    assert_eq!(level(s), Level::Caution);
    assert_eq!(
        summary(s),
        "Not changed since signpdf signed it. LimarePDF can't confirm who signpdf is."
    );
    let b = banner_of(r);
    assert_eq!(b.tone, Tone::Caution);
    assert!(
        b.text.starts_with("Not changed since signpdf"),
        "{}",
        b.text
    );
    assert_eq!(
        b.actions(),
        [("Signatures", crate::actions::Act::Signatures)]
    );
}

#[test]
fn trusted_signer_is_good_until_warned() {
    let mut r = report(SELF_MADE, &TrustList::default());
    let mut list = TrustList::default();
    let der = r.signatures[0].signer.as_ref().unwrap().der.clone();
    list.add(&der, TrustRole::Signer, Some("Sig")).unwrap();
    r.apply_trust(&list);
    let s = &r.signatures[0];
    assert_eq!(level(s), Level::Good);
    assert_eq!(summary(s), "Signed by signpdf. No changes since.");
    let b = banner_of(r.clone());
    assert_eq!((b.tone, b.icon()), (Tone::Good, icon::SEAL_CHECK));
    // A warning keeps it from green, even when trusted.
    r.signatures[0]
        .warnings
        .push(SigWarning::WeakDigest("SHA-1"));
    assert_eq!(level(&r.signatures[0]), Level::Caution);
    assert!(summary(&r.signatures[0]).ends_with("There is a warning."));
}

#[test]
fn an_unconfirmed_timestamp_keeps_trusted_signers_from_green() {
    // Two signatures by one signer, each with a timestamp from an authority not trusted.
    let mut r = report(
        "pyhanko/minimal-two-fields-signed-twice.pdf",
        &TrustList::default(),
    );
    let mut list = TrustList::default();
    let der = r.signatures[0].signer.as_ref().unwrap().der.clone();
    list.add(&der, TrustRole::Signer, Some("Sig")).unwrap();
    r.apply_trust(&list);
    for s in &r.signatures {
        assert!(s.trust.as_ref().is_some_and(Trust::is_trusted));
        let ts = s.timestamp.as_ref().expect("an embedded timestamp");
        assert!(matches!(ts.trust, Some(Trust::Unknown(_))));
        assert_eq!(level(s), Level::Caution);
    }
    let last = &r.signatures[1];
    assert_eq!(
        summary(last),
        "Signed by Lord Testerino. No changes since. LimarePDF can't confirm the timestamp \
             authority, so the signing time is the signer's own."
    );
    let lines = time_lines(last);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0].0, "Signed at");
    assert!(
        lines[0].1.ends_with(" (from the signer's computer)"),
        "{lines:?}"
    );
    assert_eq!(lines[1].0, "Timestamp");
    assert!(
        lines[1].1.contains(", claimed by ")
            && lines[1]
                .1
                .ends_with(" (LimarePDF can't confirm this authority, so this time isn't used)"),
        "{lines:?}"
    );
    assert_eq!(lines[2], ("Timestamp digest", "SHA-256".to_string()));
    let b = banner_of(r.clone());
    assert_eq!(b.tone, Tone::Caution);
    assert_eq!(
        b.text,
        "Signed, and all signatures are valid, but LimarePDF can't confirm every timestamp \
             authority."
    );

    // A failed authority says why its time isn't used.
    let mut failed = last.clone();
    failed.timestamp.as_mut().unwrap().trust = Some(Trust::Failed("it expired".into()));
    assert!(
        time_lines(&failed)[1]
            .1
            .ends_with(" (NOT TRUSTED: it expired; this time isn't used)"),
        "{:?}",
        time_lines(&failed)
    );

    // With the authorities trusted too, it's green and the time is theirs.
    for s in &r.signatures {
        let der = &s.timestamp.as_ref().unwrap().authority.der;
        if !list.entries.iter().any(|e| e.cert.der == *der) {
            list.add(der, TrustRole::Signer, None).unwrap();
        }
    }
    r.apply_trust(&list);
    for s in &r.signatures {
        assert_eq!(level(s), Level::Good, "{:?}", s.timestamp);
    }
    let lines = time_lines(&r.signatures[1]);
    assert!(
        lines[0].1.ends_with(" (from a timestamp authority)"),
        "{lines:?}"
    );
    assert!(lines[1].1.ends_with(" (trusted)"), "{lines:?}");
    let b = banner_of(r);
    assert_eq!(
        (b.tone, b.text.as_str()),
        (Tone::Good, "Signed, and all signatures are valid.")
    );
}

/// The digests a signature and its embedded timestamp rely on: one name where the two
/// agree, else what each one digests.
#[test]
fn digests_are_named_with_what_they_digest() {
    let r = report(
        "pyhanko/minimal-two-fields-signed-twice.pdf",
        &TrustList::default(),
    );
    let mut s = r.signatures[1].clone();
    assert_eq!(
        algorithm_text(&s).as_deref(),
        Some("RSA 4096-bit, RSA PKCS#1 v1.5, SHA-256, adbe.pkcs7.detached")
    );
    // As an `adbe.pkcs7.sha1` signature by a SHA-256 signer is reported.
    s.sub_filter = "adbe.pkcs7.sha1".into();
    (s.digest, s.signature_digest) = (Some("SHA-1"), Some("SHA-256"));
    assert_eq!(
        algorithm_text(&s).as_deref(),
        Some(
            "RSA 4096-bit, RSA PKCS#1 v1.5, SHA-1 for the document, SHA-256 for the \
                 signature, adbe.pkcs7.sha1"
        )
    );
    let ts = s.timestamp.as_mut().unwrap();
    (ts.digest, ts.signature_digest) = ("SHA-256", "SHA-1");
    assert_eq!(
        time_lines(&s).get(2),
        Some(&(
            "Timestamp digest",
            "SHA-256 for the signature it stamps, SHA-1 for its own signature".to_string()
        ))
    );
}

/// Draws the details of signature `i` of `c`, clicks the button named `name`, and gives
/// what the window asked for. The screen is tall enough for the whole window: what is
/// scrolled out of view can't be clicked.
fn clicked_in_details(c: &Checked, i: usize, name: &str) -> DetailsOut {
    let ctx = Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let frame = |events| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 2400.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = DetailsOut::default();
        let mut o = ctx.run_ui(raw, |ui| out = details(ui.ctx(), "walrus.pdf", c, i, false));
        o.textures_delta.clear();
        (out, o.platform_output.accesskit_update)
    };
    let mut tree = None;
    for _ in 0..5 {
        tree = frame(vec![]).1;
    }
    let tree = tree.expect("the widgets");
    let (_, n) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(name))
        .unwrap_or_else(|| panic!("no {name}"));
    let b = n.bounds().expect("placed");
    let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(vec![egui::Event::PointerMoved(at), press(true)]);
    frame(vec![press(false)]).0
}

/// PB-116: an embedded timestamp's authority is trusted from the signature's Details;
/// with the signer trusted too, the signature is green, with the timestamp's time.
#[test]
fn a_timestamp_authority_is_trusted_from_details() {
    use crate::dialogs::drawn;
    const STAMP: &str = "Trust the timestamp authority…";
    let size = egui::vec2(1200.0, 900.0);
    let shown = |c: &Checked, i: usize, name: &str| {
        let tree = drawn(size, |ctx| {
            details(ctx, "walrus.pdf", c, i, false);
        });
        tree.nodes.iter().any(|(_, n)| n.label() == Some(name))
    };
    let plain = Checked {
        report: report(SELF_MADE, &TrustList::default()),
        trust: TrustStatus::default(),
    };
    assert!(!shown(&plain, 0, STAMP), "a signature with no timestamp");

    let mut r = report(
        "pyhanko/minimal-two-fields-signed-twice.pdf",
        &TrustList::default(),
    );
    let mut list = TrustList::default();
    let der = r.signatures[0].signer.as_ref().unwrap().der.clone();
    list.add(&der, TrustRole::Signer, Some("Sig")).unwrap();
    r.apply_trust(&list);
    let mut c = Checked {
        report: r,
        trust: TrustStatus::default(),
    };
    let out = clicked_in_details(&c, 1, STAMP);
    assert!(out.trust_timestamp && !out.trust_signer && !out.trust_authority);
    let s = &c.report.signatures[1];
    let ask = trust_question(s, &out).expect("a question");
    assert_eq!(
        (ask.title(), ask.role),
        ("Trust a timestamp authority", TrustRole::Signer)
    );
    let tsa = &s.timestamp.as_ref().unwrap().authority;
    assert_eq!(ask.choices, std::slice::from_ref(tsa));
    assert_eq!(ask.label, "Globalsign TSA for AATL on DSS - SHA384 - G5");
    let cert = ask.cert().unwrap();
    list.add(&cert.der, ask.role, Some(&ask.label)).unwrap();
    c.report.apply_trust(&list);
    // Both signatures' timestamps are from that authority.
    for s in &c.report.signatures {
        assert_eq!(level(s), Level::Good, "{:?}", s.timestamp);
        assert_eq!(s.time.unwrap().source, TimeSource::Timestamp);
    }
    assert!(!shown(&c, 1, STAMP), "trusted already");
    assert!(shown(&c, 1, "View signed version"));
}

/// PB-116: the certificate authorities a signature's timestamp carries can be trusted
/// from Details too, and trusting the one above the timestamp authority trusts it. The
/// signature's own certificates are left out, so only its timestamp offers authorities.
#[test]
fn authorities_from_a_timestamp_can_be_trusted() {
    let mut r = report(LTA, &TrustList::default());
    r.signatures[0].certificates.clear();
    assert!(r.signatures[0].timestamp.is_some());
    let c = Checked {
        report: r.clone(),
        trust: TrustStatus::default(),
    };
    let out = clicked_in_details(&c, 0, "Trust an authority…");
    assert!(out.trust_authority && !out.trust_signer && !out.trust_timestamp);
    let ask = trust_question(&r.signatures[0], &out).expect("a question");
    assert_eq!(
        (ask.title(), ask.role),
        ("Trust a certificate authority", TrustRole::Authority)
    );
    let names: Vec<_> = ask.choices.iter().map(CertInfo::display_name).collect();
    assert_eq!(names, ["Root CA", "Intermediate CA"]);
    let mut list = TrustList::default();
    list.add(&ask.cert().unwrap().der, ask.role, None).unwrap();
    r.apply_trust(&list);
    let ts = r.signatures[0].timestamp.as_ref().unwrap();
    assert!(
        ts.trust.as_ref().is_some_and(Trust::is_trusted),
        "{:?}",
        ts.trust
    );
}

#[test]
fn broken_is_bad() {
    let r = report("pyhanko/one-byterange.pdf", &TrustList::default());
    let s = &r.signatures[0];
    assert_eq!(level(s), Level::Bad);
    assert_eq!(
        summary(s),
        "This signature is broken: the byte range must be exactly four whole numbers."
    );
    assert_eq!(banner_of(r).tone, Tone::Bad);
}

#[test]
fn a_changed_byte_breaks_it() {
    let mut bytes = sample(SELF_MADE);
    // A space in the signed part becomes a tab: the file still reads the same.
    let range = bytes.windows(10).position(|w| w == b"/ByteRange").unwrap();
    let at = range + bytes[range..].iter().position(|&b| b == b']').unwrap() + 1;
    assert_eq!(bytes[at], b' ');
    bytes[at] = b'\t';
    let r = limarepdf_core::verify_signatures(&bytes, None, &TrustList::default()).unwrap();
    assert_eq!(level(&r.signatures[0]), Level::Bad);
    assert!(summary(&r.signatures[0]).starts_with("This signature is broken"));
}

#[test]
fn disallowed_changes_and_failed_trust_are_bad() {
    let mut r = report(SELF_MADE, &TrustList::default());
    r.signatures[0].changes.push(Change {
        kind: ChangeKind::PageContent,
        page: Some(0),
        refused: Some(Refusal::Never),
    });
    let s = &r.signatures[0];
    assert_eq!(level(s), Level::Bad);
    assert_eq!(
        summary(s),
        "Changed after signing in ways the signer didn't allow: page content changed on \
             page 1."
    );
    let mut r = report(SELF_MADE, &TrustList::default());
    r.signatures[0].trust = Some(Trust::Failed("its certificate had expired".into()));
    assert_eq!(level(&r.signatures[0]), Level::Bad);
    assert!(summary(&r.signatures[0]).contains("LimarePDF doesn't trust the certificate"));
}

#[test]
fn allowed_changes_are_said() {
    let r = report(
        "pyhanko/minimal-two-fields-signed-twice.pdf",
        &TrustList::default(),
    );
    assert_eq!(r.signatures.len(), 2);
    assert!(summary(&r.signatures[0]).starts_with("Only allowed changes since"));
    let b = banner_of(r);
    assert_eq!(b.tone, Tone::Caution);
    assert!(
        b.text.starts_with("None of the 2 signatures is broken"),
        "{}",
        b.text
    );
}

#[test]
fn certification_heads_the_banner() {
    let r = report(
        "pyhanko/certified-with-indirect-refs-in-dir.pdf",
        &TrustList::default(),
    );
    assert!(r.certification().is_some());
    let b = banner_of(r);
    assert!(
        b.text.starts_with("Certified by Lord Testerino ("),
        "{}",
        b.text
    );
}

#[test]
fn document_timestamps_are_worded_as_such() {
    let r = report(
        "pyhanko/pades-lta-dss-indirect-arrs-test.pdf",
        &TrustList::default(),
    );
    let ts = r
        .signatures
        .iter()
        .find(|s| s.kind == SigKind::DocumentTimestamp)
        .expect("a document timestamp");
    assert!(
        summary(ts).starts_with("Document timestamp by "),
        "{}",
        summary(ts)
    );
    assert!(title(1, ts).starts_with("2. Timestamp by "));
    // Its "Trust this authority…" asks about a timestamp authority.
    let out = DetailsOut {
        trust_signer: true,
        ..DetailsOut::default()
    };
    let ask = trust_question(ts, &out).expect("a question");
    assert_eq!(
        (ask.title(), ask.role),
        ("Trust a timestamp authority", TrustRole::Signer)
    );
    assert_eq!(ask.cert(), ts.signer.as_ref());
}

#[test]
fn signed_version_only_for_genuine_signatures() {
    let ok = report(SELF_MADE, &TrustList::default());
    assert!(signed_version_blocked(&ok.signatures[0]).is_none());
    let broken = report("pyhanko/one-byterange.pdf", &TrustList::default());
    assert!(signed_version_blocked(&broken.signatures[0]).is_some());
}

#[test]
fn names_from_the_file_are_cleaned() {
    let mut r = report(SELF_MADE, &TrustList::default());
    let c = r.signatures[0].signer.as_mut().unwrap();
    c.common_name = Some("Mallory\u{202e}gpj.exe\nSecond line".into());
    let s = summary(&r.signatures[0]);
    assert!(!s.contains('\u{202e}') && !s.contains('\n'), "{s}");
}

/// A report for a document with no signatures.
fn empty_report() -> SignatureReport {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 300.0).unwrap();
    let bytes = p.to_bytes().unwrap();
    limarepdf_core::verify_signatures(&bytes, None, &TrustList::default()).unwrap()
}

fn checked(report: SignatureReport) -> Check {
    Check::Done(Box::new(Checked {
        report,
        trust: TrustStatus::default(),
    }))
}

#[test]
fn no_signatures_no_banner() {
    assert!(banner(&checked(empty_report())).is_none());
}

#[test]
fn pending_and_failed_banners_are_neutral() {
    let b = banner(&Check::Pending).unwrap();
    assert_eq!(b.tone, Tone::Neutral);
    assert_eq!(b.kind, crate::banners::Kind::Signatures);
    let b = banner(&Check::Failed("cannot open PDF\u{202e}x".into())).unwrap();
    assert_eq!(b.tone, Tone::Neutral);
    // Text from outside is cleaned: no bidirectional controls.
    assert!(!b.text.contains('\u{202e}'), "{}", b.text);
}

/// Batch 7b: the Trust question in headed groups with "Name in your list" above its
/// field, and Signature details' facts in headed groups, each name beside its value,
/// with what can be done after them.
#[test]
fn trust_and_details_follow_the_dialog_look() {
    use crate::dialogs::{drawn, label_above};
    use egui::accesskit::{Node, TreeUpdate};
    let at = |tree: &TreeUpdate, f: &dyn Fn(&Node) -> bool| {
        let (_, n) = tree.nodes.iter().find(|(_, n)| f(n))?;
        let b = n.bounds()?;
        Some(egui::Rect::from_min_max(
            egui::pos2(b.x0 as f32, b.y0 as f32),
            egui::pos2(b.x1 as f32, b.y1 as f32),
        ))
    };
    let size = egui::vec2(1200.0, 900.0);
    let r = report(SELF_MADE, &TrustList::default());
    let cert = r.signatures[0].signer.clone().expect("a signer");
    let mut ask = TrustAsk::new(TrustRole::Signer, vec![cert], true);
    let tree = drawn(size, |ctx| {
        ask.ui(ctx);
    });
    label_above(&tree, "Name in your list").unwrap();
    let heading = at(&tree, &|n| n.value() == Some("Trust it as")).expect("a heading");
    let signer = "A signer: signatures made with this certificate";
    let choice = at(&tree, &|n| n.label() == Some(signer)).expect("the choice");
    assert!(heading.bottom() <= choice.top());

    let c = Checked {
        report: r,
        trust: TrustStatus::default(),
    };
    let tree = drawn(size, |ctx| {
        details(ctx, "walrus.pdf", &c, 0, false);
    });
    let heading = at(&tree, &|n| n.value() == Some("Signer")).expect("Signer");
    let name = at(&tree, &|n| n.value() == Some("Issued by")).expect("Issued by");
    let value = "itself (a self-made digital ID)";
    let value = at(&tree, &|n| n.value() == Some(value)).expect("its value");
    assert!(heading.bottom() <= name.top());
    assert!((name.top() - value.top()).abs() < 1.0 && value.left() > name.right());
    let note = |n: &Node| n.value() == Some(ONLINE_NOTE);
    let note = at(&tree, &note).expect("the note on checking online");
    let button = at(&tree, &|n| n.label() == Some("View signed version")).unwrap();
    assert!(button.top() > note.bottom());
}

/// G08: Trusted certificates, one entry waiting for its second click: each row's
/// buttons say which certificate they act on, every control is clearly named, and Esc
/// closes the window (rows of different widths once had it laid out twice each frame,
/// losing the key).
#[test]
fn each_trusted_certificate_s_buttons_say_which_it_is() {
    use crate::dialogs::{drawn, unclear_names};
    let r = report(SELF_MADE, &TrustList::default());
    let cert = r.signatures[0].signer.clone().expect("a signer");
    let mut list = TrustList::default();
    for (label, role) in [
        ("Sam Walrus", TrustRole::Signer),
        ("Walrus Authority", TrustRole::Authority),
    ] {
        list.entries.push(limarepdf_core::TrustEntry {
            role,
            label: label.into(),
            added: None,
            cert: cert.clone(),
        });
    }
    let mut w = TrustedWindow {
        list,
        status: TrustStatus::default(),
        path: None,
        removing: Some(0),
    };
    for size in [egui::vec2(1200.0, 800.0), egui::vec2(400.0, 300.0)] {
        let tree = drawn(size, |ctx| {
            w.ui(ctx);
        });
        assert_eq!(unclear_names(&tree), [""; 0], "{size:?}");
        for name in [
            "Stop trusting Sam Walrus",
            "Keep trusting Sam Walrus",
            "Remove Walrus Authority…",
        ] {
            let found = tree.nodes.iter().any(|(_, n)| n.label() == Some(name));
            assert!(found, "{size:?}: no {name}");
        }

        let ctx = Context::default();
        theme::install(&ctx);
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
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            ctx.run_ui(raw, |_| closed = matches!(w.ui(&ctx), TrustedOut::Close))
                .textures_delta
                .clear();
        }
        assert!(closed, "{size:?}: Esc didn't close it");
    }
}

/// G08: Signature details and the Trust question on short and narrow screens: the
/// window inside the screen with its buttons in view and every control clearly named;
/// Esc closes details, and the question until its name is changed. PB-116: also with
/// every trust button, the timestamp's among them, and asking about a timestamp
/// authority.
#[test]
fn signature_windows_fit_short_screens() {
    use crate::dialogs::{drawn_window, fits, unclear_names};
    let r = report(SELF_MADE, &TrustList::default());
    let cert = r.signatures[0].signer.clone().expect("a signer");
    let c = Checked {
        report: r,
        trust: TrustStatus::default(),
    };
    let stamped = Checked {
        report: report(LTA, &TrustList::default()),
        trust: TrustStatus::default(),
    };
    let s = &stamped.report.signatures[0];
    let tsa = s.timestamp.as_ref().expect("a timestamp").authority.clone();
    // #252: with a line for each certificate, its root trusted.
    let root = (stamped.report.validation_certs.iter())
        .find(|c| c.display_name() == "Root CA")
        .expect("the root");
    let mut list = TrustList::default();
    list.add(&root.der, TrustRole::Authority, None).unwrap();
    let answered = Checked {
        report: report(LTA, &list),
        trust: TrustStatus::default(),
    };
    let mut ask = TrustAsk::new(TrustRole::Signer, vec![cert], true);
    let mut stamp_ask = TrustAsk::new(TrustRole::Signer, vec![tsa], false).for_timestamps();
    for size in [
        egui::vec2(1200.0, 300.0),
        egui::vec2(400.0, 300.0),
        egui::vec2(400.0, 800.0),
    ] {
        let shown = [
            (&c, false),
            (&stamped, false),
            (&answered, false),
            (&c, true),
        ];
        for (c, asking) in shown {
            let (tree, window) = drawn_window(size, |ctx| {
                details(ctx, "walrus.pdf", c, 0, asking);
            });
            fits(&tree, window, size, &["Close"]).unwrap();
            assert_eq!(unclear_names(&tree), [""; 0], "{size:?}");
        }
        for ask in [&mut ask, &mut stamp_ask] {
            let (tree, window) = drawn_window(size, |ctx| {
                ask.ui(ctx);
            });
            fits(&tree, window, size, &["Trust", "Cancel"]).unwrap();
            assert_eq!(unclear_names(&tree), [""; 0], "{size:?}");
        }
    }
    let esc_closes = |show: &mut dyn FnMut(&Context) -> bool| {
        let ctx = Context::default();
        theme::install(&ctx);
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
    };
    let closed = |ctx: &Context| details(ctx, "walrus.pdf", &c, 0, false).close;
    assert!(esc_closes(&mut |ctx| closed(ctx)));
    assert!(esc_closes(&mut |ctx| ask.ui(ctx) == Outcome::Cancel));
    ask.label_edited = true;
    assert!(!esc_closes(&mut |ctx| ask.ui(ctx) == Outcome::Cancel));
}

/// The value of the fact named `name` in `tree`: the label beside it, on its line (a
/// label saying the same as a value elsewhere has none).
fn fact_value(tree: &egui::accesskit::TreeUpdate, name: &str) -> Option<String> {
    // A label's own node, not its lines' (a wrapped label has one for each).
    let place = |n: &egui::accesskit::Node| {
        let line = n.role() == egui::accesskit::Role::TextRun;
        let b = n.bounds().filter(|_| !line)?;
        Some((b.x0, b.y0, n.value()?.to_string()))
    };
    let nodes: Vec<(f64, f64, String)> = tree.nodes.iter().filter_map(|(_, n)| place(n)).collect();
    (nodes.iter().filter(|(_, _, v)| v == name)).find_map(|(x, y, _)| {
        let beside = (nodes.iter()).filter(|(nx, ny, _)| (ny - y).abs() < 1.0 && nx > x);
        let first = beside.min_by(|a, b| a.0.total_cmp(&b.0));
        first.map(|(_, _, v)| v.clone())
    })
}

/// #252: Details says, for each certificate of a trusted signer's chain and its
/// timestamp's authority's, what the answers the document holds show, and when for; a
/// document timestamp whose answers ran out is said not to be checked, and an untrusted
/// signer's certificates not to be checked at all.
#[test]
fn details_say_what_the_answers_show() {
    use crate::dialogs::drawn;
    let first = report(LTA, &TrustList::default());
    let root = (first.validation_certs.iter())
        .find(|c| c.display_name() == "Root CA")
        .expect("the root is in the validation data");
    let mut list = TrustList::default();
    list.add(&root.der, TrustRole::Authority, None).unwrap();
    let c = Checked {
        report: report(LTA, &list),
        trust: TrustStatus::default(),
    };
    let size = egui::vec2(1200.0, 1600.0);
    let tree = drawn(size, |ctx| {
        details(ctx, "walrus.pdf", &c, 0, false);
    });
    let value = |name: &str| fact_value(&tree, name).unwrap_or_else(|| panic!("{name}"));
    assert_eq!(
        value("Time checked"),
        "2020-11-01 00:00:00 +00:00, the time a trusted timestamp gives"
    );
    let alice = value("Alice");
    let good = "not withdrawn when signed: OCSP answer from OCSP responder, ";
    assert!(alice.starts_with(good), "{alice}");
    assert!(alice.ends_with(" UTC"), "{alice}");
    let inter = value("Intermediate CA");
    let good = "not withdrawn when signed: certificate revocation list from Root CA, ";
    assert!(inter.starts_with(good), "{inter}");
    let stamp = value("Time Stamping Authority");
    assert!(stamp.starts_with(good), "{stamp}");
    let under = Some("The timestamp's authority");
    assert!(tree.nodes.iter().any(|(_, n)| n.value() == under));

    let tree = drawn(size, |ctx| {
        details(ctx, "walrus.pdf", &c, 1, false);
    });
    assert_eq!(
        fact_value(&tree, "Time Stamping Authority").as_deref(),
        Some(
            "not checked: its answers have run out, and no trusted timestamp shows it was \
                 signed while they were current"
        )
    );

    let untrusted = Checked {
        report: report(SELF_MADE, &TrustList::default()),
        trust: TrustStatus::default(),
    };
    let tree = drawn(size, |ctx| {
        details(ctx, "walrus.pdf", &untrusted, 0, false);
    });
    let not = "Not checked: LimarePDF checks whether certificates were withdrawn only for \
                   signers it trusts.";
    assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some(not)));
}

/// Alice's signature under a stand-in root and intermediate (core's `revocation_seam`),
/// checked with the root trusted: her certificate names the stand-in server's OCSP
/// address, which says `says`, and the intermediate its revocation list, which holds
/// nothing withdrawn. Signed now, without a timestamp.
fn stand_in(says: Option<limarepdf_core::revocation_seam::Says>) -> Online {
    use limarepdf_core::revocation_seam::{self as seam, from_now, Ca, Issue, Reply, Role};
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
    if let Some(says) = says {
        let o = seam::Ocsp {
            about: vec![(leaf.cert(), inter.cert(), says)],
            produced: from_now(-1),
            this_update: from_now(-1),
            next_update: Some(from_now(7 * 24)),
            ..seam::Ocsp::default()
        };
        server.serve("/ocsp", Reply::Body(inter.ocsp(&o)));
        let crl = seam::Crl {
            this_update: from_now(-24),
            next_update: Some(from_now(30 * 24)),
            ..seam::Crl::default()
        };
        server.serve("/root.crl", Reply::Body(root.crl(&crl)));
    }
    let bytes = signed_now(&leaf.id(&[&inter]));
    let mut list = TrustList::default();
    list.add(&root.cert(), TrustRole::Authority, None).unwrap();
    let report = limarepdf_core::verify_signatures(&bytes, None, &list).unwrap();
    Online {
        server,
        list,
        report,
        bytes,
    }
}

/// A blank page signed now with `id`, without a timestamp.
fn signed_now(id: &limarepdf_core::UnlockedId) -> Vec<u8> {
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 300.0, 200.0).unwrap();
    let req = limarepdf_core::SignRequest {
        id,
        place: limarepdf_core::SignPlace::NewBox {
            page: 0,
            rect: [20.0, 20.0, 200.0, 60.0],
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
    let signed = limarepdf_core::sign_document(&pdf.to_bytes().unwrap(), None, &req);
    signed.unwrap().bytes
}

struct Online {
    server: limarepdf_core::revocation_seam::StandIn,
    list: TrustList,
    report: SignatureReport,
    bytes: Vec<u8>,
}

impl Online {
    /// Asks online, as Check online does, and takes in what was found.
    fn ask(&mut self) -> OnlineAnswers {
        let found = ask_online(&self.report, &self.list).unwrap();
        self.report.add_online(found.clone(), &self.list);
        found
    }
}

/// #252: what asking online found shows in Details, each answer said to be fetched
/// online, and the status bar says what came of it, counting the certificates checked:
/// every one answered, one withdrawn (its signer then not trusted), or servers that gave
/// nothing; and nothing to ask for a signer not trusted, or once everything is answered.
#[test]
fn asking_online_is_said_in_details_and_the_status_bar() {
    use crate::dialogs::drawn;
    use limarepdf_core::revocation_seam::{from_now, Says};
    let size = egui::vec2(1200.0, 1600.0);
    let lines = |r: &SignatureReport| {
        let c = Checked {
            report: r.clone(),
            trust: TrustStatus::default(),
        };
        let tree = drawn(size, |ctx| {
            details(ctx, "walrus.pdf", &c, 0, false);
        });
        ["Alice", "Stand-in Intermediate"].map(|n| fact_value(&tree, n).unwrap_or_default())
    };

    let mut s = stand_in(Some(Says::Good));
    let before = lines(&s.report);
    assert_eq!(before[0], "not checked: no answer for it was found");
    let found = s.ask();
    let [alice, inter] = lines(&s.report);
    assert!(
        alice.starts_with("not withdrawn: OCSP answer from Stand-in Intermediate, ")
            && alice.ends_with(", fetched online"),
        "{alice}"
    );
    let listed = "not withdrawn: certificate revocation list from ";
    assert!(inter.starts_with(listed), "{inter}");
    assert_eq!(
        online_status("walrus.pdf", &s.report, &found),
        "Checked walrus.pdf online: the 2 certificates checked all have an answer."
    );
    assert_eq!(level(&s.report.signatures[0]), Level::Good);
    // Asked again, nothing is left to ask.
    let again = ask_online(&s.report, &s.list).unwrap();
    assert!(again.is_empty());
    assert_eq!(
        online_status("walrus.pdf", &s.report, &again),
        "Nothing to ask online for walrus.pdf: the answers it holds cover the 2 \
             certificates checked."
    );

    let mut s = stand_in(Some(Says::Revoked(from_now(-2), Some(1))));
    let found = s.ask();
    let [alice, _] = lines(&s.report);
    assert!(alice.starts_with("withdrawn on "), "{alice}");
    assert!(alice.contains(" (its key was compromised): "), "{alice}");
    assert_eq!(level(&s.report.signatures[0]), Level::Bad);
    assert_eq!(
        online_status("walrus.pdf", &s.report, &found),
        "Checked walrus.pdf online: a certificate was withdrawn, so its signer isn't \
             trusted. The signature's details say which."
    );

    let mut s = stand_in(None);
    let found = s.ask();
    let [alice, _] = lines(&s.report);
    let refused = "not checked: the OCSP server 127.0.0.1 answered ";
    assert!(alice.starts_with(refused), "{alice}");
    assert_eq!(
        online_status("walrus.pdf", &s.report, &found),
        "Checked walrus.pdf online: the 2 certificates checked still have no answer. The \
             signatures' details say why."
    );
    assert_eq!(s.server.heard().len(), 2, "each server once");

    let untrusted = limarepdf_core::verify_signatures(&s.bytes, None, &TrustList::default());
    let untrusted = untrusted.unwrap();
    let found = ask_online(&untrusted, &TrustList::default()).unwrap();
    assert!(found.is_empty());
    assert_eq!(
        online_status("walrus.pdf", &untrusted, &found),
        "Nothing to ask online for walrus.pdf: LimarePDF checks whether certificates were \
             withdrawn only for the signers and timestamp authorities it trusts."
    );
}

/// When no certificate was checked, the status bar says why rather than that each one has
/// an answer: nothing trusted even with the certificates fetched (the usual case at home,
/// with no authority added to the trust list), and a certificate that couldn't be fetched;
/// or signers trusted by their own certificates, which need no answer.
#[test]
fn the_status_bar_says_why_no_certificate_was_checked() {
    use limarepdf_core::revocation_seam::{self as seam, Ca, Issue, Reply, Role};
    let server = seam::StandIn::start();
    let root = Ca::root("Stand-in Root");
    let inter = root.issue(&Issue {
        name: "Stand-in Intermediate".into(),
        role: Role::Authority,
        ..Issue::default()
    });
    let leaf = inter.issue(&Issue {
        name: "Alice".into(),
        serial: 1001,
        issuers: Some(server.address("/inter.cer")),
        ..Issue::default()
    });
    // Only Alice's certificate in it: her issuer's is fetched from where hers says.
    let bytes = signed_now(&leaf.id(&[]));
    let status = |list: &TrustList| {
        let mut r = limarepdf_core::verify_signatures(&bytes, None, list).unwrap();
        let found = ask_online(&r, list).unwrap();
        r.add_online(found.clone(), list);
        online_status("walrus.pdf", &r, &found)
    };
    let none = "Checked walrus.pdf online: LimarePDF still trusts none of its signers or \
                timestamp authorities, so no certificate was checked for withdrawal.";
    let unfetched = status(&TrustList::default());
    let failed = " A certificate it needed couldn't be fetched: the certificate server 127.0.0.1 ";
    let said = unfetched.strip_prefix(none).unwrap_or_default();
    let why = said.starts_with(failed) && said.contains("404");
    assert!(why, "{unfetched}");
    server.serve("/inter.cer", Reply::Body(inter.cert()));
    assert_eq!(status(&TrustList::default()), none);
    let mut direct = TrustList::default();
    direct.add(&leaf.cert(), TrustRole::Signer, None).unwrap();
    assert_eq!(
        status(&direct),
        "Nothing to ask online for walrus.pdf: the signers it trusts are trusted by their own \
         certificates, which need no answer."
    );
}

/// #252: while the servers are asked, the Signatures tab and Details say so, as signing
/// does, and Check online waits; a later check of the file takes in what was found.
#[test]
fn asking_is_shown_while_it_lasts() {
    use crate::dialogs::drawn;
    let mut s = stand_in(Some(limarepdf_core::revocation_seam::Says::Good));
    let c = Checked {
        report: s.report.clone(),
        trust: TrustStatus::default(),
    };
    let size = egui::vec2(1200.0, 1600.0);
    let tree = drawn(size, |ctx| {
        details(ctx, "walrus.pdf", &c, 0, true);
    });
    let button = |tree: &egui::accesskit::TreeUpdate| {
        let found = (tree.nodes.iter()).find(|(_, n)| n.label() == Some("Check online"));
        found.map(|(_, n)| n.is_disabled())
    };
    assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some(ASKING)));
    assert_eq!(button(&tree), Some(true), "not greyed");
    let tree = drawn(size, |ctx| {
        details(ctx, "walrus.pdf", &c, 0, false);
    });
    assert!(!tree.nodes.iter().any(|(_, n)| n.value() == Some(ASKING)));
    assert_eq!(button(&tree), Some(false), "greyed");

    let found = s.ask();
    let state = SigState {
        bytes: s.bytes.clone().into(),
        password: None,
        check: checked(s.report.clone()),
        generation: 0,
        online: found.clone(),
        asking: true,
    };
    let tree = drawn(size, |ctx| {
        egui::Area::new(egui::Id::unique("signatures tab")).show(ctx, |ui| {
            panel(ui, Some(&state), false);
        });
    });
    assert!(tree.nodes.iter().any(|(_, n)| n.value() == Some(ASKING)));

    // A later check of the file, with what was found, needs nothing more: run() reads
    // the settings folder's trust list, so it is judged here with the test's own.
    let mut later = limarepdf_core::verify_signatures(&s.bytes, None, &s.list).unwrap();
    later.add_online(found, &s.list);
    let alice = &later.signatures[0].revocation.as_ref().unwrap().certs[0];
    assert!(matches!(&alice.status, RevocationStatus::Good(a) if a.online));
    assert!(matches!(run(&s.bytes, None, &state.online), Check::Done(c)
        if !c.report.online_answers().is_empty()));
}

#[test]
fn levels_order_worst_last() {
    assert!(Level::Good < Level::Caution);
    assert!(Level::Caution < Level::CantCheck);
    assert!(Level::CantCheck < Level::Bad);
}
