//! Digital signatures in the app: checking a signed document in the background when it
//! opens (and again after it is saved), asking the certificates' servers whether any was
//! withdrawn when the user asks (Check online, #252), the banner, the Signatures side tab,
//! the Details window, and trusting signers and certificate authorities. The checking itself
//! is limarepdf-core's [`limarepdf_core::verify_signatures`]; see
//! docs/signatures-in-depth.md.
//!
//! Everything shown here that comes from the file (names, reasons, field names) is
//! cleaned for display first.

use crate::banners::{self, Banner};
use crate::dialogs::{self, fact, Btn, Outcome, Shell};
use crate::icon;
use crate::theme::{self, Tone};
use eframe::egui::{self, Context, RichText, Ui};
use limarepdf_core::{
    display_line, CertInfo, DigitalSignature, FieldLock, LockAction, OnlineAnswers,
    RevocationCheck, RevocationStatus, SigKind, SigStatus, SignatureReport, TimeSource, Trust,
    TrustList, TrustRole,
};
use std::path::PathBuf;
use std::sync::Arc;

/// How times are shown: 2026-10-16 14:23:05 -04:00, with the offset the time was given in.
const TIME: &str = "%Y-%m-%d %H:%M:%S %:z";
pub const TRUST_NOTE: &str = "Trust settings affect LimarePDF only.";
/// Changes listed under a signature in the side tab; Details lists them all.
const PANEL_CHANGES: usize = 5;

fn clean(s: &str) -> String {
    display_line(s, 80)
}

fn clean_long(s: &str) -> String {
    display_line(s, 300)
}

// ------------------------------------------------------------------ checking

/// A signed document's signature check, kept with the tab.
pub struct SigState {
    /// The file as opened or last saved: what was checked, and where View signed version
    /// takes its bytes from.
    pub bytes: Arc<[u8]>,
    /// The password the file was opened with, for an encrypted file.
    pub password: Option<String>,
    pub check: Check,
    /// Counts the checks started for the tab, so a late result for an older file is
    /// dropped.
    pub generation: u64,
    /// What asking the certificates' servers found (Check online): kept while the tab is
    /// open and taken into its later checks, never written into the document.
    pub online: OnlineAnswers,
    /// The servers are being asked.
    pub asking: bool,
}

pub enum Check {
    Pending,
    Done(Box<Checked>),
    /// The file couldn't be checked at all, with why.
    Failed(String),
}

pub struct Checked {
    pub report: SignatureReport,
    pub trust: TrustStatus,
}

/// Whether LimarePDF's trust list could be used, and entries in it that couldn't.
#[derive(Clone, Default)]
pub struct TrustStatus {
    /// The list couldn't be read (or other users could change it), so nobody is trusted.
    pub error: Option<String>,
    /// Entries left out, with why.
    pub problems: Vec<String>,
}

/// LimarePDF's trust list from its settings folder, read now so changes made with `limarepdf-cli trust`
/// count; an empty list when it can't be used, with why.
pub fn load_trust() -> (TrustList, TrustStatus) {
    let Some(path) = TrustList::default_path() else {
        let error = "LimarePDF can't find its settings folder, so it has no trust list".to_string();
        return (
            TrustList::default(),
            TrustStatus {
                error: Some(error),
                problems: Vec::new(),
            },
        );
    };
    match TrustList::load(&path) {
        Ok(list) => {
            let problems = list.problems.clone();
            (
                list,
                TrustStatus {
                    error: None,
                    problems,
                },
            )
        }
        Err(e) => (
            TrustList::default(),
            TrustStatus {
                error: Some(format!("{e:#}")),
                problems: Vec::new(),
            },
        ),
    }
}

/// Checks the signatures in `bytes` (a whole file), with what asking online found for it
/// before; run off the UI thread.
pub fn run(bytes: &[u8], password: Option<&str>, online: &OnlineAnswers) -> Check {
    let (list, trust) = load_trust();
    let check = || {
        let mut report = limarepdf_core::verify_signatures(bytes, password, &list)?;
        if !online.is_empty() {
            report.add_online(online.clone(), &list);
        }
        Ok(report)
    };
    match crate::guard(check) {
        Ok(report) => Check::Done(Box::new(Checked { report, trust })),
        Err(e) => Check::Failed(format!("{e:#}")),
    }
}

/// What the Signatures tab and Details say while the servers are asked.
pub const ASKING: &str = "Asking the certificates' servers…";

/// Asks the servers `report`'s certificates name whether any was withdrawn (Check online),
/// judging trust with `list`; run off the UI thread.
pub fn ask_online(report: &SignatureReport, list: &TrustList) -> Result<OnlineAnswers, String> {
    crate::guard(|| Ok(report.ask_online(list))).map_err(|e| format!("{e:#}"))
}

/// Every withdrawal check in `r`: each trusted signature's and its timestamp's.
fn revocation_checks(r: &SignatureReport) -> impl Iterator<Item = &RevocationCheck> {
    (r.signatures.iter()).flat_map(|s| {
        let stamp = s.timestamp.iter().flat_map(|t| t.revocation.iter());
        s.revocation.iter().chain(stamp)
    })
}

/// What the status bar says once asking online for document `doc` is done: `found` is what
/// the servers gave (nothing when there was nothing to ask), `r` the report judged with it.
pub fn online_status(doc: &str, r: &SignatureReport, found: &OnlineAnswers) -> String {
    let doc = clean(doc);
    if found.is_empty() {
        return if revocation_checks(r).next().is_none() {
            format!(
                "Nothing to ask online for {doc}: LimarePDF checks whether certificates were \
                 withdrawn only for the signers and timestamp authorities it trusts."
            )
        } else {
            format!(
                "Nothing to ask online for {doc}: the answers it holds cover every certificate \
                 checked."
            )
        };
    }
    let status = |f: fn(&RevocationStatus) -> bool| {
        revocation_checks(r).any(|c| c.certs.iter().any(|c| f(&c.status)))
    };
    if status(|s| matches!(s, RevocationStatus::Revoked(_))) {
        format!(
            "Checked {doc} online: a certificate was withdrawn, so its signer isn't trusted. The \
             signature's details say which."
        )
    } else if status(|s| matches!(s, RevocationStatus::NotChecked(_))) {
        format!(
            "Checked {doc} online: some certificates still have no answer. The signatures' \
             details say why."
        )
    } else {
        format!("Checked {doc} online: every certificate checked has an answer.")
    }
}

// ------------------------------------------------------------------ verdicts

/// How a signature checked, from best to worst.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    /// Valid, only allowed changes since, a trusted signer and no warnings.
    Good,
    /// Valid with only allowed changes, but the signer isn't confirmed or there are
    /// warnings.
    Caution,
    /// LimarePDF can't check it.
    CantCheck,
    /// Broken, changed in ways the signer didn't allow, or a trusted certificate that
    /// fails a check.
    Bad,
}

impl Level {
    pub fn tone(self) -> Tone {
        match self {
            Level::Good => Tone::Good,
            Level::Caution => Tone::Caution,
            Level::CantCheck => Tone::Neutral,
            Level::Bad => Tone::Bad,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Level::Good => icon::SEAL_CHECK,
            Level::Caution => icon::SEAL_QUESTION,
            Level::CantCheck => icon::SEAL,
            Level::Bad => icon::SEAL_WARNING,
        }
    }
}

pub fn level(s: &DigitalSignature) -> Level {
    match &s.status {
        SigStatus::Broken(_) => Level::Bad,
        SigStatus::CantCheck(_) => Level::CantCheck,
        SigStatus::Valid if !s.changes_allowed() => Level::Bad,
        SigStatus::Valid => match &s.trust {
            Some(Trust::Failed(_)) => Level::Bad,
            // A timestamp whose authority isn't trusted keeps a trusted signer from green.
            _ if s.fully_trusted() && s.warnings.is_empty() => Level::Good,
            _ => Level::Caution,
        },
    }
}

/// The signer's (or timestamp authority's) name, cleaned for display.
fn who(s: &DigitalSignature) -> String {
    s.signer
        .as_ref()
        .map_or_else(|| "the signer".into(), |c| clean(c.display_name()))
}

/// One or two sentences on how a signature checked, as the design's status table words
/// them.
pub fn summary(s: &DigitalSignature) -> String {
    let who = who(s);
    let stamp = s.kind == SigKind::DocumentTimestamp;
    let mut text = match &s.status {
        SigStatus::Broken(why) => format!("This signature is broken: {}.", clean_long(why)),
        SigStatus::CantCheck(why) => {
            format!("LimarePDF can't check this signature: {}.", clean_long(why))
        }
        SigStatus::Valid => {
            if let Some(c) = s.changes.iter().find(|c| !c.allowed()) {
                let what = clean_long(&c.to_string());
                return if stamp {
                    format!("Changed after the timestamp in ways that aren't allowed: {what}.")
                } else {
                    format!("Changed after signing in ways the signer didn't allow: {what}.")
                };
            }
            let since = if s.changes.is_empty() {
                "Not changed"
            } else {
                "Only allowed changes"
            };
            if stamp {
                let when = s
                    .time
                    .map(|t| format!(" at {}", t.time.format(TIME)))
                    .unwrap_or_default();
                match &s.trust {
                    Some(t) if t.is_trusted() => format!(
                        "Document timestamp by {who}: the document existed like this{when}. \
                         {since} since."
                    ),
                    Some(Trust::Failed(why)) => format!(
                        "Document timestamp by {who}, but LimarePDF doesn't trust the authority's \
                         certificate: {}.",
                        clean_long(why)
                    ),
                    _ => format!(
                        "Document timestamp by {who}{when}. {since} since. LimarePDF can't confirm \
                         this timestamp authority."
                    ),
                }
            } else {
                match &s.trust {
                    Some(t) if t.is_trusted() => {
                        let since = if s.changes.is_empty() {
                            "No changes"
                        } else {
                            "Only allowed changes"
                        };
                        if s.fully_trusted() {
                            format!("Signed by {who}. {since} since.")
                        } else {
                            format!(
                                "Signed by {who}. {since} since. LimarePDF can't confirm the \
                                 timestamp authority, so the signing time is the signer's own."
                            )
                        }
                    }
                    Some(Trust::Failed(why)) => format!(
                        "{since} since {who} signed it, but LimarePDF doesn't trust the certificate: {}.",
                        clean_long(why)
                    ),
                    _ => format!("{since} since {who} signed it. LimarePDF can't confirm who {who} is."),
                }
            }
        }
    };
    if s.status == SigStatus::Valid && !s.warnings.is_empty() {
        text.push_str(if s.warnings.len() == 1 {
            " There is a warning."
        } else {
            " There are warnings."
        });
    }
    text
}

/// What the signature is, with its number and who made it, for headings.
fn title(i: usize, s: &DigitalSignature) -> String {
    let who = who(s);
    match s.kind {
        SigKind::Approval => format!("{}. {who}", i + 1),
        SigKind::Certification(_) => format!("{}. Certified by {who}", i + 1),
        SigKind::DocumentTimestamp => format!("{}. Timestamp by {who}", i + 1),
    }
}

/// The banner for a check: `None` when the document has no signatures (empty signature
/// fields alone get none).
pub fn banner(check: &Check) -> Option<Banner> {
    let (tone, text) = match check {
        Check::Pending => (
            Tone::Neutral,
            "Checking the digital signatures…".to_string(),
        ),
        Check::Failed(e) => (
            Tone::Neutral,
            format!(
                "LimarePDF can't check the digital signatures: {}.",
                clean_long(e)
            ),
        ),
        Check::Done(c) => {
            let sigs = &c.report.signatures;
            let worst = sigs.iter().map(level).max()?;
            let n = sigs.len();
            let count = |l: Level| sigs.iter().filter(|s| level(s) == l).count();
            let body = if n == 1 {
                summary(&sigs[0])
            } else {
                match worst {
                    Level::Good => "Signed, and all signatures are valid.".to_string(),
                    Level::Caution
                        if sigs
                            .iter()
                            .any(|s| !s.trust.as_ref().is_some_and(Trust::is_trusted)) =>
                    {
                        format!(
                            "None of the {n} signatures is broken and nothing changed that the \
                             signers didn't allow, but LimarePDF can't confirm who all the signers are."
                        )
                    }
                    Level::Caution if !sigs.iter().all(DigitalSignature::fully_trusted) => {
                        "Signed, and all signatures are valid, but LimarePDF can't confirm every \
                         timestamp authority."
                            .to_string()
                    }
                    Level::Caution => {
                        "Signed, and all signatures are valid, with warnings.".to_string()
                    }
                    Level::CantCheck => format!(
                        "LimarePDF can't check {} of the {n} signatures.",
                        count(Level::CantCheck)
                    ),
                    Level::Bad => {
                        let broken = sigs
                            .iter()
                            .filter(|s| matches!(s.status, SigStatus::Broken(_)))
                            .count();
                        if broken > 0 {
                            format!("{broken} of the {n} signatures are broken.")
                        } else if sigs.iter().any(|s| !s.changes_allowed()) {
                            "Changed after signing in ways a signer didn't allow.".to_string()
                        } else {
                            "A signer's certificate fails LimarePDF's checks, so it isn't trusted."
                                .to_string()
                        }
                    }
                }
            };
            let text = match c.report.certification() {
                Some((s, p)) => format!("Certified by {} ({p}). {body}", who(s)),
                None => body,
            };
            (worst.tone(), text)
        }
    };
    Some(banners::signatures(tone, text))
}

/// Whether a signer is trusted, and why, in one line (as `limarepdf-cli verify` puts it).
fn trust_text(t: &Trust) -> String {
    match t {
        Trust::Signer { label } => format!("Trusted: you trust \"{}\" in LimarePDF.", clean(label)),
        Trust::Authority { label, chain } => {
            let path: Vec<String> = chain.iter().map(|c| clean(c.display_name())).collect();
            format!(
                "Trusted: issued under \"{}\", a certificate authority you trust in LimarePDF ({}).",
                clean(label),
                path.join(" < ")
            )
        }
        Trust::Unknown(why) => format!("Not confirmed: {}.", clean_long(why)),
        Trust::Failed(why) => format!("NOT TRUSTED: {}.", clean_long(why)),
    }
}

fn lock_text(l: &FieldLock) -> String {
    let names = || {
        l.fields
            .iter()
            .map(|f| format!("\"{}\"", clean(f)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let fields = match l.action {
        LockAction::All => "every form field".into(),
        LockAction::Include => format!("the fields {}", names()),
        LockAction::Exclude => format!("every form field except {}", names()),
    };
    match l.permissions {
        Some(p) => format!("{fields}; afterwards {p}"),
        None => fields,
    }
}

fn change_line(c: &limarepdf_core::Change) -> String {
    let what = clean_long(&c.to_string());
    match &c.refused {
        None => format!("Allowed: {what}"),
        Some(r) => format!("Not allowed: {what} ({r})"),
    }
}

/// A coloured icon for a tone.
fn tone_icon(ui: &Ui, glyph: &str, tone: Tone) -> RichText {
    let t = theme::icon(glyph).size(16.0);
    match theme::tone(ui.visuals().dark_mode, tone) {
        Some(c) => t.color(c),
        None => t,
    }
}

// ------------------------------------------------------------------ side tab

/// What a click in the Signatures tab asks for.
pub enum PanelAct {
    Details(usize),
    SignedVersion(usize),
    /// Show this page, this far down (points).
    GoTo(usize, f32),
    Trusted,
}

/// A spinner and what is being done, as signing shows them.
fn busy_line(ui: &mut Ui, what: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(what);
    });
}

/// The Signatures side tab. `dirty`: the document has unsaved changes, which the check
/// (of the file) doesn't include.
pub fn panel(ui: &mut Ui, state: Option<&SigState>, dirty: bool) -> Option<PanelAct> {
    let mut out = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if state.is_some_and(|s| s.asking) {
                busy_line(ui, ASKING);
                ui.add_space(4.0);
            }
            match state.map(|s| &s.check) {
                None => {
                    ui.weak("This document has no digital signatures.");
                }
                Some(Check::Pending) => busy_line(ui, "Checking the digital signatures…"),
                Some(Check::Failed(e)) => {
                    ui.add(
                        egui::Label::new(format!(
                            "LimarePDF can't check the digital signatures: {}.",
                            clean_long(e)
                        ))
                        .wrap(),
                    );
                }
                Some(Check::Done(c)) => out = report_ui(ui, c, dirty),
            }
            ui.add_space(8.0);
            if ui
                .button("Trusted certificates…")
                .on_hover_text("The signers and certificate authorities you trust in LimarePDF.")
                .clicked()
            {
                out = Some(PanelAct::Trusted);
            }
        });
    out
}

/// What the Signatures tab lists for a document restored from a recovery copy: each signed
/// field, never a verdict, since the signatures cover the original file, not the copy.
pub fn recovered_rows(pdf: &limarepdf_core::Pdf) -> Vec<String> {
    let empty: Vec<String> = pdf
        .empty_signature_fields()
        .into_iter()
        .map(|f| f.name)
        .collect();
    pdf.form_fields()
        .into_iter()
        .filter(|f| f.kind == limarepdf_core::FieldKind::Signature && !empty.contains(&f.name))
        .map(|f| format!("{}: Not checked: recovered copy", clean(&f.name)))
        .collect()
}

/// The Signatures tab of a restored copy, listing `rows` ([`recovered_rows`]).
pub fn recovered_panel(ui: &mut Ui, rows: &[String]) -> Option<PanelAct> {
    let mut out = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if rows.is_empty() {
                ui.weak("This document has no digital signatures.");
            } else {
                ui.add(
                    egui::Label::new(
                        "This is a recovered copy. Its digital signatures cover the original \
                         file, not this copy, so they aren't checked here. Open the original to \
                         check them.",
                    )
                    .wrap(),
                );
                ui.add_space(6.0);
                for r in rows {
                    ui.horizontal(|ui| {
                        ui.label(theme::icon(icon::SEAL_QUESTION));
                        ui.add(egui::Label::new(r).wrap());
                    });
                }
            }
            ui.add_space(8.0);
            if ui.button("Trusted certificates…").clicked() {
                out = Some(PanelAct::Trusted);
            }
        });
    out
}

fn report_ui(ui: &mut Ui, c: &Checked, dirty: bool) -> Option<PanelAct> {
    let mut out = None;
    let r = &c.report;
    if r.signatures.is_empty() && r.empty_fields.is_empty() {
        ui.weak("This document has no digital signatures.");
        return None;
    }
    if dirty {
        ui.add(
            egui::Label::new(
                RichText::new(
                    "This shows the file as last saved: your unsaved changes aren't checked.",
                )
                .weak(),
            )
            .wrap(),
        );
        ui.add_space(4.0);
    }
    trust_status_ui(ui, &c.trust);
    if let Some((s, p)) = r.certification() {
        ui.horizontal_top(|ui| {
            ui.label(tone_icon(ui, icon::CERTIFICATE, level(s).tone()));
            ui.add(egui::Label::new(format!("Certified by {}: {p}.", who(s))).wrap());
        });
        ui.add_space(4.0);
    }
    for (i, s) in r.signatures.iter().enumerate() {
        ui.add_space(4.0);
        let lv = level(s);
        ui.horizontal_top(|ui| {
            ui.label(tone_icon(ui, lv.icon(), lv.tone()));
            ui.vertical(|ui| {
                let head =
                    egui::Button::selectable(false, RichText::new(title(i, s)).strong()).wrap();
                let tip = match s.page {
                    Some(p) => format!("Go to the signature on page {}", p + 1),
                    None => "Show the details".to_string(),
                };
                if ui.add(head).on_hover_text(tip).clicked() {
                    out = Some(match (s.page, s.bbox) {
                        (Some(p), Some(b)) => PanelAct::GoTo(p, b[1]),
                        _ => PanelAct::Details(i),
                    });
                }
                ui.add(egui::Label::new(summary(s)).wrap());
                if !s.changes.is_empty() {
                    ui.add_space(2.0);
                    ui.label(RichText::new("Changes after signing:").small().strong());
                    for ch in s.changes.iter().take(PANEL_CHANGES) {
                        let mut t = RichText::new(change_line(ch)).small();
                        if !ch.allowed() {
                            if let Some(col) = theme::tone(ui.visuals().dark_mode, Tone::Bad) {
                                t = t.color(col);
                            }
                        }
                        ui.add(egui::Label::new(t).wrap());
                    }
                    if s.changes.len() > PANEL_CHANGES {
                        ui.label(
                            RichText::new(format!(
                                "and {} more (see Details)",
                                s.changes.len() - PANEL_CHANGES
                            ))
                            .small()
                            .weak(),
                        );
                    }
                }
                for w in &s.warnings {
                    let w = clean_long(&w.to_string());
                    ui.add(
                        egui::Label::new(RichText::new(format!("Warning: {w}.")).small()).wrap(),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Details…").clicked() {
                        out = Some(PanelAct::Details(i));
                    }
                    if let Some(why) = signed_version_blocked(s) {
                        ui.add_enabled(false, egui::Button::new("Signed version").small())
                            .on_disabled_hover_text(why);
                    } else if ui
                        .small_button("Signed version")
                        .on_hover_text("Open the document as it was when this was signed.")
                        .clicked()
                    {
                        out = Some(PanelAct::SignedVersion(i));
                    }
                });
            });
        });
    }
    if !r.empty_fields.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new("Empty signature fields").small().strong());
        for f in &r.empty_fields {
            let page = f
                .page
                .map(|p| format!(" on page {}", p + 1))
                .unwrap_or_default();
            let row =
                egui::Button::selectable(false, format!("\"{}\"{page}", clean(&f.name))).wrap();
            let mut resp = ui.add(row);
            if let Some(l) = &f.lock {
                resp = resp.on_hover_text(format!("Signing it locks {}.", lock_text(l)));
            }
            if resp.clicked() {
                if let (Some(p), Some(b)) = (f.page, f.bbox) {
                    out = Some(PanelAct::GoTo(p, b[1]));
                }
            }
        }
    }
    out
}

/// Why View signed version isn't offered for `s`, if it isn't.
fn signed_version_blocked(s: &DigitalSignature) -> Option<&'static str> {
    match (&s.status, s.signed_len) {
        (SigStatus::Broken(_), _) => {
            Some("The signature is broken, so it has no genuine signed version.")
        }
        (_, None) => Some("LimarePDF can't tell which version this signed."),
        _ => None,
    }
}

/// The trust list's problems, when there are any.
fn trust_status_ui(ui: &mut Ui, t: &TrustStatus) {
    let caution = theme::tone(ui.visuals().dark_mode, Tone::Caution);
    let say = |ui: &mut Ui, text: String| {
        let mut t = RichText::new(text);
        if let Some(c) = caution {
            t = t.color(c);
        }
        ui.add(egui::Label::new(t).wrap());
    };
    if let Some(e) = &t.error {
        say(
            ui,
            format!(
                "LimarePDF isn't using its trust list, so no signer is trusted: {}.",
                clean_long(e)
            ),
        );
        ui.add_space(4.0);
    }
    for p in &t.problems {
        say(ui, format!("Trust list entry left out: {}.", clean_long(p)));
    }
}

// ------------------------------------------------------------------ details

/// What the Details window asks for.
#[derive(Default)]
pub struct DetailsOut {
    pub close: bool,
    pub trust_signer: bool,
    pub trust_authority: bool,
    /// Trust the authority of the signature's embedded timestamp.
    pub trust_timestamp: bool,
    pub signed_version: bool,
    pub go_to: Option<(usize, f32)>,
    /// Ask the certificates' servers whether any was withdrawn.
    pub check_online: bool,
    /// Add long-term validation to the document (#252).
    pub add_validation: bool,
}

/// The trust question for what the Details window of `s` asked for, if it asked to trust
/// someone.
pub fn trust_question(s: &DigitalSignature, out: &DetailsOut) -> Option<TrustAsk> {
    if out.trust_authority {
        let cas = s.authorities();
        return (!cas.is_empty()).then(|| TrustAsk::new(TrustRole::Authority, cas, false));
    }
    if out.trust_timestamp {
        let tsa = s.timestamp.as_ref()?.authority.clone();
        return Some(TrustAsk::new(TrustRole::Signer, vec![tsa], false).for_timestamps());
    }
    let cert = s.signer.clone().filter(|_| out.trust_signer)?;
    let ask = TrustAsk::new(TrustRole::Signer, vec![cert], false);
    Some(if s.kind == SigKind::DocumentTimestamp {
        ask.for_timestamps()
    } else {
        ask
    })
}

/// The details of signature `i` of `c`'s report, as a window; `asking`: the certificates'
/// servers are being asked.
pub fn details(ctx: &Context, doc: &str, c: &Checked, i: usize, asking: bool) -> DetailsOut {
    let mut out = DetailsOut::default();
    let Some(s) = c.report.signatures.get(i) else {
        out.close = true;
        return out;
    };
    let n = c.report.signatures.len();
    let which = format!("{doc}: signature {} of {n}", i + 1);
    let shell = Shell::new("Signature details")
        .id("signature details")
        .file(Some(&which))
        .width(540.0);
    let (_, esc) = shell.show(ctx, |ui| {
        dialogs::content(ui, |ui| {
            let lv = level(s);
            ui.horizontal_top(|ui| {
                ui.label(tone_icon(ui, lv.icon(), lv.tone()));
                ui.add(egui::Label::new(RichText::new(summary(s)).strong()).wrap());
            });
            details_body(ui, c, s, asking);
            // What can be done with it, after a rule, as Advanced is in Print.
            ui.add_space(20.0);
            ui.add(egui::Separator::default().spacing(0.0));
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                let valid = s.status == SigStatus::Valid;
                let trusted_alone = matches!(s.trust, Some(Trust::Signer { .. }));
                let who = if s.kind == SigKind::DocumentTimestamp {
                    "Trust this authority…"
                } else {
                    "Trust this signer…"
                };
                if s.signer.is_some() && !trusted_alone {
                    let b = ui
                        .add_enabled(valid, egui::Button::new(who))
                        .on_hover_text("Trust the certificate this was signed with, in LimarePDF.")
                        .on_disabled_hover_text(
                            "LimarePDF only trusts the signer of a valid signature.",
                        );
                    if b.clicked() {
                        out.trust_signer = true;
                    }
                }
                if !s.authorities().is_empty() {
                    let from = if s.timestamp.is_some() {
                        "the certificates this signature and its timestamp carry"
                    } else {
                        "this signature's certificates"
                    };
                    let b = ui
                        .add_enabled(valid, egui::Button::new("Trust an authority…"))
                        .on_hover_text(format!(
                            "Trust a certificate authority from {from}, so everyone it issued \
                             certificates to is trusted in LimarePDF."
                        ))
                        .on_disabled_hover_text(
                            "LimarePDF only trusts authorities from a valid signature.",
                        );
                    if b.clicked() {
                        out.trust_authority = true;
                    }
                }
                let stamp_trusted = s
                    .timestamp
                    .as_ref()
                    .is_some_and(|t| matches!(t.trust, Some(Trust::Signer { .. })));
                if s.timestamp.is_some() && !stamp_trusted {
                    let b = ui
                        .add_enabled(valid, egui::Button::new("Trust the timestamp authority…"))
                        .on_hover_text(
                            "Trust the authority that timestamped this signature, so its time \
                             is used in LimarePDF.",
                        )
                        .on_disabled_hover_text(
                            "LimarePDF only trusts authorities from a valid signature.",
                        );
                    if b.clicked() {
                        out.trust_timestamp = true;
                    }
                }
                let b = ui
                    .add_enabled(!asking, egui::Button::new("Check online"))
                    .on_hover_text(CHECK_ONLINE)
                    .on_disabled_hover_text("Waits until the servers have answered.");
                if b.clicked() {
                    out.check_online = true;
                }
                let b = ui
                    .add_enabled(!asking, egui::Button::new("Add long-term validation…"))
                    .on_hover_text(ADD_VALIDATION)
                    .on_disabled_hover_text("Waits until the servers have answered.");
                if b.clicked() {
                    out.add_validation = true;
                }
                match signed_version_blocked(s) {
                    Some(why) => {
                        ui.add_enabled(false, egui::Button::new("View signed version"))
                            .on_disabled_hover_text(why);
                    }
                    None => {
                        if ui
                            .button("View signed version")
                            .on_hover_text("Open the document as it was when this was signed.")
                            .clicked()
                        {
                            out.signed_version = true;
                        }
                    }
                }
                if let (Some(p), Some(b)) = (s.page, s.bbox) {
                    // Closes the window, which would hide the field.
                    if ui.button("Go to field").clicked() {
                        out.go_to = Some((p, b[1]));
                        out.close = true;
                    }
                }
            });
        });
        if dialogs::footer(ui, None, &[Btn::plain("Close")]).is_some() {
            out.close = true;
        }
    });
    if esc {
        out.close = true;
    }
    out
}

fn details_body(ui: &mut Ui, c: &Checked, s: &DigitalSignature, asking: bool) {
    trust_status_ui(ui, &c.trust);
    let kind = match s.kind {
        SigKind::Approval => "Signature".to_string(),
        SigKind::Certification(p) => format!("Certification: {p}"),
        SigKind::DocumentTimestamp => {
            "Document timestamp (a timestamp authority's proof that the document existed then)"
                .to_string()
        }
    };
    dialogs::group(ui, "Signature", |ui| signature_facts(ui, c, s, kind));
    signer_facts(ui, s);
    time_facts(ui, s);
    revocation_facts(ui, s, asking);
    let claims: Vec<(&str, String)> = [
        ("Name", &s.name),
        ("Reason", &s.reason),
        ("Location", &s.location),
        ("Contact", &s.contact),
    ]
    .into_iter()
    .filter_map(|(l, v)| {
        v.as_deref()
            .filter(|v| !v.trim().is_empty())
            .map(|v| (l, clean_long(v)))
    })
    .collect();
    if !claims.is_empty() {
        dialogs::group(ui, "In the signer's own words", |ui| {
            ui.label(RichText::new("Nobody checks these.").small().weak());
            for (l, v) in claims {
                fact(ui, l, v);
            }
        });
    }
    if !s.changes.is_empty() {
        dialogs::group(ui, "Changes after signing", |ui| {
            let bad = theme::tone(ui.visuals().dark_mode, Tone::Bad);
            for ch in &s.changes {
                let mut t = RichText::new(change_line(ch));
                if let (false, Some(col)) = (ch.allowed(), bad) {
                    t = t.color(col);
                }
                ui.add(egui::Label::new(t).wrap());
            }
        });
    }
    if !s.warnings.is_empty() {
        dialogs::group(ui, "Warnings", |ui| {
            for w in &s.warnings {
                let w = clean_long(&w.to_string());
                ui.add(egui::Label::new(format!("The signature {w}.")).wrap());
            }
        });
    }
    if !s.certificates.is_empty() {
        ui.add_space(dialogs::FIELD_GAP);
        egui::CollapsingHeader::new(format!(
            "Certificates in the signature ({})",
            s.certificates.len()
        ))
        .id_salt("sig certs")
        .show(ui, |ui| {
            for cert in &s.certificates {
                cert_ui(ui, cert);
                ui.add_space(8.0);
            }
        });
    }
    ui.add_space(dialogs::FIELD_GAP);
    ui.add(egui::Label::new(RichText::new(ONLINE_NOTE).small().weak()).wrap());
}

/// Check online's hover text, in Details and as the command's.
pub const CHECK_ONLINE: &str = "Ask the servers the signatures' certificates name whether any \
                                was withdrawn by its issuer.";

/// Add long-term validation's hover text, in Details and as the command's (#252).
pub const ADD_VALIDATION: &str = "Add the certificates and the servers' answers about them to \
                                  the document, so its signatures can be checked offline, and \
                                  with a timestamp after their certificates expire. Saved as a \
                                  new file.";

/// Under Details' facts: what Check online sends, and where what it finds is kept.
const ONLINE_NOTE: &str = "Check online sends the servers only which certificates it asks \
                           about, nothing of the document. What they answer is kept while the \
                           document is open, never written into it.";

/// Whether the certificates of the signer's chain, and of its timestamp's authority, were
/// withdrawn by their issuers: one line for each, said as the answers have it.
fn revocation_facts(ui: &mut Ui, s: &DigitalSignature, asking: bool) {
    let stamp = s.timestamp.as_ref().and_then(|t| t.revocation.as_ref());
    // A broken signature isn't judged at all.
    if !asking && s.status != SigStatus::Valid {
        return;
    }
    dialogs::group(ui, "Revocation", |ui| {
        if asking {
            busy_line(ui, ASKING);
            ui.add_space(4.0);
        }
        match &s.revocation {
            Some(check) => revocation_lines(ui, check, s.signer.as_ref()),
            None if s.status == SigStatus::Valid => {
                let whom = if s.kind == SigKind::DocumentTimestamp {
                    "timestamp authorities"
                } else {
                    "signers"
                };
                ui.add(
                    egui::Label::new(format!(
                        "Not checked: LimarePDF checks whether certificates were withdrawn only \
                         for {whom} it trusts."
                    ))
                    .wrap(),
                );
            }
            None => {}
        }
        if let Some(check) = stamp {
            ui.add_space(4.0);
            ui.label(RichText::new("The timestamp's authority").small().weak());
            let authority = s.timestamp.as_ref().map(|t| &t.authority);
            revocation_lines(ui, check, authority);
        }
    });
}

/// The time `check` was made for, then a line for each certificate it covers; `own`: the
/// certificate signed with, named when it is trusted itself and needs no answer.
fn revocation_lines(ui: &mut Ui, check: &RevocationCheck, own: Option<&CertInfo>) {
    if check.certs.is_empty() {
        let name = own.map_or_else(|| "Certificate".into(), |c| clean(c.display_name()));
        fact(ui, &name, "not needed: you trust this certificate itself");
        return;
    }
    let at = check.at.format(TIME);
    let when = if check.proven {
        format!("{at}, the time a trusted timestamp gives")
    } else {
        format!("{at}, when checked: no trusted timestamp shows when it was signed")
    };
    fact(ui, "Time checked", when);
    let bad = theme::tone(ui.visuals().dark_mode, Tone::Bad);
    for c in &check.certs {
        let mut text = RichText::new(clean_long(&c.text(check.proven)));
        if let (RevocationStatus::Revoked(_), Some(col)) = (&c.status, bad) {
            text = text.color(col);
        }
        fact(ui, &clean(c.cert.display_name()), text);
    }
}

/// What the signature is, where, whether its signer is trusted, and what it covers.
fn signature_facts(ui: &mut Ui, c: &Checked, s: &DigitalSignature, kind: String) {
    let stamp = s.kind == SigKind::DocumentTimestamp;
    fact(ui, "Kind", kind);
    let fields: Vec<String> = s
        .fields
        .iter()
        .map(|f| format!("\"{}\"", clean(f)))
        .collect();
    let page = s
        .page
        .map(|p| format!(" on page {}", p + 1))
        .unwrap_or_default();
    fact(ui, "Field", format!("{}{page}", fields.join(", ")));
    if let Some(t) = &s.trust {
        let mut line = trust_text(t);
        if matches!(t, Trust::Unknown(_)) {
            let self_made = s.signer.as_ref().is_some_and(|c| c.self_issued);
            line.push_str(if stamp {
                " Trust the authority to confirm its timestamps."
            } else if self_made {
                " To trust this signer, compare the SHA-256 fingerprint below with them in a \
                 way you trust (in person, by phone), then choose Trust this signer."
            } else {
                " To trust the authority that issued the certificate, choose Trust an \
                 authority; or trust this signer alone."
            });
        }
        fact(ui, "Trust", line);
    }
    if let Some(len) = s.signed_len {
        let what = if s.covers_whole_file {
            "the whole file".to_string()
        } else {
            format!(
                "{len} of {} bytes; the rest was added later",
                c.report.file_len
            )
        };
        fact(ui, "Signed part", what);
    }
    if let Some(l) = &s.locks {
        fact(ui, "Locked", lock_text(l));
    }
}

/// Who signed, or which authority stamped: their certificate and how it signed.
fn signer_facts(ui: &mut Ui, s: &DigitalSignature) {
    let stamp = s.kind == SigKind::DocumentTimestamp;
    let alg = algorithm_text(s);
    if s.signer.is_none() && alg.is_none() {
        return;
    }
    dialogs::group(ui, if stamp { "Authority" } else { "Signer" }, |ui| {
        if let Some(cert) = &s.signer {
            signer_cert_facts(ui, cert, stamp);
        }
        if let Some(alg) = alg {
            fact(ui, "Algorithm", alg);
        }
    });
}

/// The Algorithm line: the key, the signature algorithm, the digests and the kind.
fn algorithm_text(s: &DigitalSignature) -> Option<String> {
    let mut alg: Vec<String> = Vec::new();
    if let Some(c) = &s.signer {
        alg.push(c.key.clone());
    }
    alg.extend(s.algorithm.map(String::from));
    alg.extend(s.digest_text());
    if !s.sub_filter.is_empty() {
        alg.push(clean(&s.sub_filter));
    }
    (!alg.is_empty()).then(|| alg.join(", "))
}

/// The signer's certificate: who it names, who issued it, and which it is.
fn signer_cert_facts(ui: &mut Ui, cert: &CertInfo, stamp: bool) {
    let mut name = clean(cert.display_name());
    if let Some(e) = cert
        .email
        .as_deref()
        .filter(|e| Some(*e) != cert.common_name.as_deref())
    {
        name.push_str(&format!(" <{}>", clean(e)));
    }
    if let Some(o) = cert
        .organisation
        .as_deref()
        .filter(|o| Some(*o) != cert.common_name.as_deref())
    {
        name.push_str(&format!(", {}", clean(o)));
    }
    fact(ui, if stamp { "Authority" } else { "Signed by" }, name);
    let issuer = if cert.self_issued {
        "itself (a self-made digital ID)".into()
    } else {
        clean(cert.issuer_common_name.as_deref().unwrap_or(&cert.issuer))
    };
    fact(ui, "Issued by", issuer);
    fact(
        ui,
        "Certificate",
        format!(
            "serial {}, valid {} to {}",
            cert.serial,
            cert.not_before.format("%Y-%m-%d"),
            cert.not_after.format("%Y-%m-%d")
        ),
    );
    fact(ui, "SHA-256", cert.sha256.clone());
}

/// When it was signed, and the timestamp that says so.
fn time_facts(ui: &mut Ui, s: &DigitalSignature) {
    let lines = time_lines(s);
    if lines.is_empty() {
        return;
    }
    dialogs::group(ui, "Time", |ui| {
        for (label, text) in lines {
            fact(ui, label, text);
        }
    });
}

/// The Time group's lines: when it was signed, and the timestamp that says so.
fn time_lines(s: &DigitalSignature) -> Vec<(&'static str, String)> {
    let stamp = s.kind == SigKind::DocumentTimestamp;
    let mut lines = Vec::new();
    if let Some(t) = &s.time {
        let from = match t.source {
            TimeSource::Timestamp => "from a timestamp authority",
            TimeSource::SignerClock | TimeSource::Dictionary => "from the signer's computer",
            TimeSource::UnconfirmedTimestamp => {
                "claimed by a timestamp authority that isn't trusted"
            }
        };
        lines.push((
            if stamp { "Time" } else { "Signed at" },
            format!("{} ({from})", t.time.format(TIME)),
        ));
    }
    if let Some(ts) = s.timestamp.as_ref().filter(|_| !stamp) {
        let (when, by) = (ts.time.format(TIME), clean(ts.authority.display_name()));
        lines.push((
            "Timestamp",
            match &ts.trust {
                Some(t) if t.is_trusted() => format!("{when} by {by} (trusted)"),
                Some(Trust::Failed(why)) => format!(
                    "{when}, claimed by {by} (NOT TRUSTED: {}; this time isn't used)",
                    clean_long(why)
                ),
                _ => format!(
                    "{when}, claimed by {by} (LimarePDF can't confirm this authority, so this \
                     time isn't used)"
                ),
            },
        ));
        lines.push(("Timestamp digest", ts.digest_text()));
    }
    lines
}

/// A certificate's subject, issuer, validity and fingerprint.
fn cert_ui(ui: &mut Ui, c: &CertInfo) {
    let mut name = clean(&c.subject);
    if limarepdf_core::is_authority(c) {
        name.push_str(" (certificate authority)");
    }
    ui.add(egui::Label::new(RichText::new(name).strong()).wrap());
    let issuer = if c.self_issued {
        "itself".to_string()
    } else {
        clean(&c.issuer)
    };
    fact(ui, "Issued by", issuer);
    fact(
        ui,
        "Valid",
        format!(
            "{} to {}{}",
            c.not_before.format("%Y-%m-%d"),
            c.not_after.format("%Y-%m-%d"),
            if c.valid_now() {
                ""
            } else {
                " (not valid today)"
            }
        ),
    );
    fact(ui, "Key", c.key.clone());
    fact(ui, "SHA-256", c.sha256.clone());
}

// ------------------------------------------------------------------ trusting

/// Asking before trusting a certificate.
pub struct TrustAsk {
    pub role: TrustRole,
    /// The certificates to choose from: one, unless an authority is picked from a
    /// signature's certificates or a file holds several.
    pub choices: Vec<CertInfo>,
    pub pick: usize,
    /// The name to keep it under; follows the pick until edited.
    pub label: String,
    label_edited: bool,
    /// The role can be chosen (a certificate file, rather than a signature).
    pub choose_role: bool,
    /// The certificate is a timestamp authority's ([`TrustAsk::for_timestamps`]).
    stamp: bool,
    pub error: Option<String>,
}

impl TrustAsk {
    pub fn new(role: TrustRole, choices: Vec<CertInfo>, choose_role: bool) -> Self {
        let label = choices
            .first()
            .map(|c| clean(c.display_name()))
            .unwrap_or_default();
        Self {
            role,
            choices,
            pick: 0,
            label,
            label_edited: false,
            choose_role,
            stamp: false,
            error: None,
        }
    }

    /// Asks about a timestamp authority (trusted as a signer): trusting it trusts its
    /// timestamps.
    pub fn for_timestamps(self) -> Self {
        Self {
            stamp: true,
            ..self
        }
    }

    pub fn cert(&self) -> Option<&CertInfo> {
        self.choices.get(self.pick)
    }

    pub fn title(&self) -> &'static str {
        match self.role {
            TrustRole::Signer if self.stamp => "Trust a timestamp authority",
            TrustRole::Signer => "Trust a signer",
            TrustRole::Authority => "Trust a certificate authority",
        }
    }

    /// The window; `Apply` means trust [`TrustAsk::cert`] as [`TrustAsk::role`].
    pub fn ui(&mut self, ctx: &Context) -> Outcome {
        let shell = Shell::new(self.title())
            .id("trust ask")
            .width(480.0)
            .esc(!self.label_edited);
        let (out, esc) = shell.show(ctx, |ui| {
            dialogs::content(ui, |ui| self.body(ui));
            match dialogs::footer(ui, None, &[Btn::primary("Trust"), Btn::cancel()]) {
                Some(0) => Outcome::Apply,
                Some(_) => Outcome::Cancel,
                None => Outcome::Open,
            }
        });
        if esc {
            return Outcome::Cancel;
        }
        out
    }

    /// What is trusted and how, the certificate, and the name it gets in the list.
    fn body(&mut self, ui: &mut Ui) {
        if self.choose_role {
            let ca = self.cert().is_some_and(limarepdf_core::is_authority);
            dialogs::group(ui, "Trust it as", |ui| {
                ui.radio_value(
                    &mut self.role,
                    TrustRole::Signer,
                    "A signer: signatures made with this certificate",
                );
                ui.add_enabled_ui(ca, |ui| {
                    ui.radio_value(
                        &mut self.role,
                        TrustRole::Authority,
                        "A certificate authority: also everyone it issued certificates to",
                    )
                    .on_disabled_hover_text("This certificate isn't a certificate authority.");
                });
            });
            if !ca {
                self.role = TrustRole::Signer;
            }
        }
        dialogs::group(ui, "Certificate", |ui| {
            if self.choices.len() > 1 {
                let before = self.pick;
                for (k, c) in self.choices.iter().enumerate() {
                    ui.radio_value(&mut self.pick, k, clean(&c.subject));
                }
                if self.pick != before && !self.label_edited {
                    self.label = self
                        .cert()
                        .map(|c| clean(c.display_name()))
                        .unwrap_or_default();
                }
                ui.add_space(dialogs::FIELD_GAP);
            }
            if let Some(c) = self.cert() {
                cert_ui(ui, c);
            }
        });
        ui.add_space(dialogs::FIELD_GAP);
        ui.add(
            egui::Label::new(
                "Anyone can make a certificate with any name. Before trusting it, check this \
                 SHA-256 fingerprint with its owner in a way you trust, such as in person or by \
                 phone.",
            )
            .wrap(),
        );
        if self.role == TrustRole::Authority {
            ui.add(
                egui::Label::new(
                    "Everyone this authority issued a certificate to, directly or through \
                     authorities it allowed to, will show as trusted.",
                )
                .wrap(),
            );
        } else if self.stamp {
            ui.add(
                egui::Label::new(
                    "Timestamps this authority made will show as trusted, and LimarePDF will \
                     use their times as signing times.",
                )
                .wrap(),
            );
        }
        if self.cert().is_some_and(|c| !c.valid_now()) {
            ui.add(
                egui::Label::new(
                    "The certificate isn't valid today: only signatures made while it was valid \
                     will be trusted.",
                )
                .wrap(),
            );
        }
        ui.add_space(20.0);
        let r = dialogs::field(ui, "Name in your list", |ui| {
            let edit = egui::TextEdit::singleline(&mut self.label).desired_width(f32::INFINITY);
            ui.add(theme::field(edit))
        });
        if r.changed() {
            self.label_edited = true;
        }
        if let Some(e) = &self.error {
            ui.add(egui::Label::new(RichText::new(e).color(ui.visuals().error_fg_color)).wrap());
        }
        ui.add_space(dialogs::FIELD_GAP);
        ui.label(RichText::new(TRUST_NOTE).small().weak());
    }
}

/// The Trusted certificates window: LimarePDF's trust list, to look at and change.
pub struct TrustedWindow {
    pub list: TrustList,
    pub status: TrustStatus,
    pub path: Option<PathBuf>,
    /// The entry whose Remove was clicked, waiting for a second click.
    removing: Option<usize>,
}

pub enum TrustedOut {
    Open,
    Close,
    /// Add a certificate from a file.
    Add,
    Remove(usize),
}

impl TrustedWindow {
    pub fn load() -> Self {
        let (list, status) = load_trust();
        Self {
            list,
            status,
            path: TrustList::default_path(),
            removing: None,
        }
    }

    pub fn ui(&mut self, ctx: &Context) -> TrustedOut {
        let mut out = TrustedOut::Open;
        let shell = Shell::new("Trusted certificates")
            .id("trusted certificates")
            .width(520.0);
        let (_, esc) = shell.show(ctx, |ui| {
            dialogs::content(ui, |ui| self.body(ui, &mut out));
            let usable = self.status.error.is_none();
            let add = Btn::plain("Add certificate file…").enabled(usable).tip(
                "Trust a certificate from a file (.cer, .crt, .pem, .der, .p7c, .p7b), such as \
                 one a signer or an authority sent you.",
            );
            match dialogs::footer(ui, None, &[add, Btn::plain("Close")]) {
                Some(0) => out = TrustedOut::Add,
                Some(_) => out = TrustedOut::Close,
                None => {}
            }
        });
        if esc {
            out = TrustedOut::Close;
        }
        out
    }

    /// The list, each entry with Remove (Stop trusting once clicked), and where it is kept.
    fn body(&mut self, ui: &mut Ui, out: &mut TrustedOut) {
        ui.add(
            egui::Label::new(
                "LimarePDF shows a signature as trusted when its signer is in this list, or when \
                 an authority in this list issued the signer's certificate.",
            )
            .wrap(),
        );
        trust_status_ui(ui, &self.status);
        let usable = self.status.error.is_none();
        ui.add_space(20.0);
        if self.list.entries.is_empty() {
            ui.weak("You don't trust any certificates in LimarePDF yet.");
        }
        let entries = &self.list.entries;
        let removing = &mut self.removing;
        dialogs::list_rows(ui, entries.len(), |ui, i| {
            let e = &entries[i];
            let text = |ui: &mut Ui| {
                let role = match e.role {
                    TrustRole::Signer => "Signer",
                    TrustRole::Authority => "Certificate authority",
                };
                ui.add(egui::Label::new(RichText::new(clean(&e.label)).strong()).wrap());
                let added = e
                    .added
                    .map(|d| format!(", trusted {d}"))
                    .unwrap_or_default();
                ui.label(RichText::new(format!("{role}{added}")).small());
                ui.add(
                    egui::Label::new(RichText::new(clean(&e.cert.subject)).small().weak()).wrap(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("SHA-256 {}", e.cert.sha256))
                            .small()
                            .weak(),
                    )
                    .wrap(),
                );
            };
            // Named for screen readers with the certificate each acts on.
            let who = clean(&e.label);
            dialogs::list_row(ui, text, |ui| {
                if *removing == Some(i) {
                    let r = ui.button("Stop trusting");
                    dialogs::set_name(&r, &format!("Stop trusting {who}"));
                    if r.clicked() {
                        *out = TrustedOut::Remove(i);
                    }
                    let r = ui.button("Keep");
                    dialogs::set_name(&r, &format!("Keep trusting {who}"));
                    if r.clicked() {
                        *removing = None;
                    }
                } else {
                    let r = ui.add_enabled(usable, egui::Button::new("Remove…"));
                    dialogs::set_name(&r, &format!("Remove {who}…"));
                    if r.clicked() {
                        *removing = Some(i);
                    }
                }
            });
        });
        ui.add_space(dialogs::FIELD_GAP);
        if let Some(p) = &self.path {
            ui.label(
                RichText::new(format!("{TRUST_NOTE} Kept in {}.", p.display()))
                    .small()
                    .weak(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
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
                && lines[1].1.ends_with(
                    " (LimarePDF can't confirm this authority, so this time isn't used)"
                ),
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
        let nodes: Vec<(f64, f64, String)> =
            tree.nodes.iter().filter_map(|(_, n)| place(n)).collect();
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
        let mut pdf = Pdf::new();
        pdf.insert_blank(0, 300.0, 200.0).unwrap();
        let id = leaf.id(&[&inter]);
        let req = limarepdf_core::SignRequest {
            id: &id,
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
        let bytes = signed.unwrap().bytes;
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
    /// online, and the status bar says what came of it: every certificate answered, one
    /// withdrawn (its signer then not trusted), or servers that gave nothing; and nothing to
    /// ask for a signer not trusted, or once everything is answered.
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
            "Checked walrus.pdf online: every certificate checked has an answer."
        );
        assert_eq!(level(&s.report.signatures[0]), Level::Good);
        // Asked again, nothing is left to ask.
        let again = ask_online(&s.report, &s.list).unwrap();
        assert!(again.is_empty());
        assert_eq!(
            online_status("walrus.pdf", &s.report, &again),
            "Nothing to ask online for walrus.pdf: the answers it holds cover every \
             certificate checked."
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
            "Checked walrus.pdf online: some certificates still have no answer. The \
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
}
