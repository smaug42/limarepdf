//! Digital signatures and the trust list: checking a tab's signatures in the background and
//! asking their servers online, the trust list changed and every document judged again, the
//! Details, Trusted certificates and trust question windows, the signed version opened, the
//! signing and Digital IDs windows, signing and saving the signed document, and a file
//! written from a tab (signed, or with long-term validation added) opened in its place.

use super::{
    plural, unconfirmed, AfterSave, App, Asked, Closing, Dialog, Loaded, Owner, PermissionsAsk,
    NOT_CONFIRMED,
};
use crate::actions::Act;
use crate::banners::Kind as BannerKind;
use crate::dialogs::{self as dlg, Outcome};
use crate::digital::{self, IdsWindow, SignOut, SignWindow};
use crate::editor::Tool;
use crate::menu;
use crate::signatures::{self as sigs, Check, SigState, TrustAsk, TrustedOut, TrustedWindow};
use eframe::egui;
use limarepdf_core::disk;
use limarepdf_core::{OnlineAnswers, Pdf, TrustEntry, TrustList, TrustRole};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a change to the trust list adds to its sentence when the list was written but not
/// confirmed on disk.
fn trust_unsure(why: Option<String>) -> String {
    why.map_or_else(String::new, |why| {
        format!(", but your system couldn't confirm the trust list is safely on disk ({why})")
    })
}

/// A file LimarePDF wrote from a tab, to open in its place ([`App::open_written`]).
pub(super) struct WrittenFile {
    pub(super) path: PathBuf,
    pub(super) bytes: Arc<[u8]>,
    /// The password it opens with, for a password-protected one.
    pub(super) password: Option<String>,
    /// Whether it was confirmed on disk (decision D7).
    pub(super) confirmed: bool,
}

/// Why a document set to be saved with a password isn't signed: signing writes it with the
/// protection its file has, so the signed file wouldn't have the password set (#251).
pub(super) fn protected_save_not_signed() -> String {
    format!(
        "You set a password that applies when you save, but signing writes the document with \
         the protection its file already has, if any, so the signed file wouldn't have that \
         password. To sign with it, save the document, reload it ({}) and sign it. To sign \
         without it, take the password off first ({}).",
        menu::way(Act::Reload),
        menu::way(Act::Security)
    )
}

impl App {
    /// Checks the digital signatures of tab `i`, whose file is `bytes`, in the
    /// background; its banner says so meanwhile.
    pub(super) fn check_signatures(
        &mut self,
        ctx: &egui::Context,
        i: usize,
        bytes: Arc<[u8]>,
        password: Option<String>,
    ) {
        let Some(t) = self.tabs.get_mut(i) else {
            return;
        };
        let generation = t.sigs.as_ref().map_or(0, |s| s.generation + 1);
        // What asking online found, and a question still out, stay with the tab.
        let (online, asking) =
            (t.sigs.as_ref()).map_or_else(Default::default, |s| (s.online.clone(), s.asking));
        t.sigs = Some(SigState {
            bytes: bytes.clone(),
            password: password.clone(),
            check: Check::Pending,
            generation,
            online: online.clone(),
            asking,
        });
        // "Checking…" only when there is something to check, not for empty fields alone.
        if t.pdf.signature_count() > 0 {
            t.sig_banner();
        } else {
            t.banners.retain(|b| b.kind != BannerKind::Signatures);
        }
        let (tx, ctx, tab) = (self.tx.clone(), ctx.clone(), t.id);
        std::thread::spawn(move || {
            let check = sigs::run(&bytes, password.as_deref(), &online);
            let _ = tx.send(Loaded::Signatures {
                tab,
                generation,
                check,
            });
            ctx.request_repaint();
        });
    }

    /// Check online for tab `i` (Details' button, or the command for the active tab): asks
    /// the servers its signatures' certificates name whether any was withdrawn, in the
    /// background, with the trust list as it is now. Its Signatures tab and Details say so
    /// meanwhile; the status bar says what came of it.
    pub(super) fn check_online(&mut self, ctx: &egui::Context, i: usize) {
        let (list, _) = sigs::load_trust();
        self.ask_online(ctx, i, list);
    }

    /// [`check_online`](Self::check_online) with trust list `list`: once at a time for a
    /// tab, and only once its signatures are checked.
    pub(super) fn ask_online(&mut self, ctx: &egui::Context, i: usize, list: TrustList) {
        let Some(t) = self.tabs.get_mut(i) else {
            return;
        };
        let tab = t.id;
        let Some(SigState {
            check: Check::Done(c),
            asking: asking @ false,
            ..
        }) = &mut t.sigs
        else {
            return;
        };
        *asking = true;
        let report = c.report.clone();
        let (tx, ctx, changes) = (self.tx.clone(), ctx.clone(), self.trust_changes);
        std::thread::spawn(move || {
            let found = sigs::ask_online(&report, &list);
            let _ = tx.send(Loaded::Online {
                tab,
                found,
                list,
                changes,
            });
            ctx.request_repaint();
        });
    }

    /// What asking online for tab `tab` found ([`Loaded::Online`]): kept with the tab, and
    /// its signatures judged again with it, with the trust list as it is now if it changed
    /// meanwhile.
    pub(super) fn online_found(
        &mut self,
        ctx: &egui::Context,
        tab: u64,
        found: Result<OnlineAnswers, String>,
        list: TrustList,
        changes: u64,
    ) {
        let Some(i) = self.tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        let list = if changes == self.trust_changes {
            list
        } else {
            sigs::load_trust().0
        };
        let t = &mut self.tabs[i];
        let name = t.name();
        let Some(s) = &mut t.sigs else {
            return;
        };
        s.asking = false;
        let found = match found {
            Ok(found) => found,
            Err(e) => {
                let why = limarepdf_core::display_line(&e, 300);
                self.status = format!("Couldn't check {name} online: {why}");
                return;
            }
        };
        s.online.merge(found.clone());
        match &mut s.check {
            Check::Done(c) => {
                c.report.add_online(found.clone(), &list);
                self.status = sigs::online_status(&name, &c.report, &found);
                t.sig_banner();
            }
            // A check of its file started meanwhile, without what was found: again, with it.
            Check::Pending => {
                let (bytes, password) = (s.bytes.clone(), s.password.clone());
                self.status = format!("Checked {name} online: its signatures are checked again.");
                self.check_signatures(ctx, i, bytes, password);
            }
            Check::Failed(_) => {}
        }
    }

    /// After the trust list changed: judges every open document's signatures again and
    /// refreshes their banners.
    fn retrust(&mut self) {
        self.trust_changes += 1;
        let (list, status) = sigs::load_trust();
        for t in &mut self.tabs {
            if let Some(SigState {
                check: Check::Done(c),
                ..
            }) = &mut t.sigs
            {
                c.report.apply_trust(&list);
                c.trust = status.clone();
                t.sig_banner();
            }
        }
        if let Some(w) = &mut self.trusted {
            *w = TrustedWindow::load();
        }
    }

    /// Adds the certificate `ask` settled on to the trust list file. On failure the
    /// reason is kept in `ask` for its window.
    fn trust_now(&mut self, ask: &mut TrustAsk) -> bool {
        let Some(cert) = ask.cert().cloned() else {
            return false;
        };
        let result = (|| -> limarepdf_core::Result<(limarepdf_core::Added, Option<String>)> {
            let path = limarepdf_core::TrustList::default_path().ok_or_else(|| {
                anyhow::anyhow!(
                    "LimarePDF can't find its settings folder (HOME or APPDATA isn't set)"
                )
            })?;
            let mut list = limarepdf_core::TrustList::load(&path)?;
            let label = ask.label.trim();
            let added = list.add(&cert.der, ask.role, (!label.is_empty()).then_some(label))?;
            Ok((added, unconfirmed(list.save(&path))?))
        })();
        match result {
            Ok((added, unsure)) => {
                let was = match added {
                    limarepdf_core::Added::RoleChanged(old) => format!(" (instead of as {old})"),
                    limarepdf_core::Added::New => String::new(),
                };
                let name = limarepdf_core::display_line(ask.label.trim(), 80);
                self.status = format!(
                    "Now trusting \"{name}\" as {}{was}{}. {}",
                    ask.role,
                    trust_unsure(unsure),
                    sigs::TRUST_NOTE
                );
                self.retrust();
                true
            }
            Err(e) => {
                ask.error = Some(format!("{e:#}"));
                false
            }
        }
    }

    /// The Details, Trusted certificates and trust question windows, when open; the
    /// question last, so it is drawn over the others.
    pub(super) fn signature_windows(&mut self, ctx: &egui::Context) {
        if let Some((id, i)) = self.sig_details {
            let found = self.tabs.iter().position(|t| t.id == id);
            let shown = found.and_then(|ti| {
                let t = &self.tabs[ti];
                let c = t.sig_report()?;
                let asking = t.sigs.as_ref().is_some_and(|s| s.asking);
                let out = sigs::details(ctx, &t.title(), c, i, asking);
                let ask = c
                    .report
                    .signatures
                    .get(i)
                    .and_then(|s| sigs::trust_question(s, &out));
                Some((ti, out, ask))
            });
            match shown {
                None => self.sig_details = None,
                Some((ti, out, ask)) => {
                    if out.close {
                        self.sig_details = None;
                    }
                    if ask.is_some() {
                        self.trust_ask = ask;
                    }
                    if let Some((p, y)) = out.go_to {
                        self.active = ti;
                        self.tabs[ti].go_to_at(p, y);
                    }
                    if out.check_online {
                        self.check_online(ctx, ti);
                    }
                    if out.add_validation {
                        self.active = ti;
                        self.sig_details = None;
                        self.open_validation_window();
                    }
                    if out.signed_version {
                        self.active = ti;
                        self.sig_details = None;
                        self.open_signed_version(ctx, i);
                    }
                }
            }
        }
        if let Some(mut w) = self.trusted.take() {
            match w.ui(ctx) {
                TrustedOut::Open => self.trusted = Some(w),
                TrustedOut::Close => {}
                TrustedOut::Add => {
                    self.trusted = Some(w);
                    self.add_certificate_file();
                }
                TrustedOut::Remove(i) => {
                    let sha = w.list.entries.get(i).map(|e| e.cert.sha256.clone());
                    self.trusted = Some(w);
                    if let Some(sha) = sha {
                        self.untrust(&sha);
                    }
                }
            }
        }
        if let Some(mut ask) = self.trust_ask.take() {
            match ask.ui(ctx) {
                Outcome::Apply if self.trust_now(&mut ask) => {}
                Outcome::Cancel => {}
                _ => self.trust_ask = Some(ask),
            }
        }
    }

    /// Asks for a certificate file and what to trust it as.
    fn add_certificate_file(&mut self) {
        let Some(file) = Self::pick_file(
            Self::chooser_starting(None)
                .add_filter("Certificates", &["cer", "crt", "pem", "der", "p7c", "p7b"]),
        ) else {
            return;
        };
        let read = std::fs::read(&file)
            .map_err(anyhow::Error::from)
            .and_then(|b| crate::guard(|| limarepdf_core::read_certificates(&b)));
        match read {
            Ok(certs) if certs.is_empty() => {
                self.dialog = Dialog::Message(
                    "No certificate".into(),
                    format!("{} holds no certificates.", file.display()),
                )
            }
            // As a signer unless chosen otherwise: the narrower trust.
            Ok(certs) => self.trust_ask = Some(TrustAsk::new(TrustRole::Signer, certs, true)),
            Err(e) => {
                self.dialog = Dialog::Message(
                    "Can't read the certificate".into(),
                    format!("{}: {e:#}", file.display()),
                )
            }
        }
    }

    /// Takes the certificate with this SHA-256 fingerprint out of the trust list file.
    fn untrust(&mut self, sha256: &str) {
        let result = (|| -> limarepdf_core::Result<(TrustEntry, Option<String>)> {
            let path = limarepdf_core::TrustList::default_path().ok_or_else(|| {
                anyhow::anyhow!(
                    "LimarePDF can't find its settings folder (HOME or APPDATA isn't set)"
                )
            })?;
            let mut list = limarepdf_core::TrustList::load(&path)?;
            let i = list
                .find(sha256)
                .ok_or_else(|| anyhow::anyhow!("it is no longer in the trust list"))?;
            let e = list
                .remove(i)
                .ok_or_else(|| anyhow::anyhow!("it is no longer in the trust list"))?;
            Ok((e, unconfirmed(list.save(&path))?))
        })();
        match result {
            Ok((e, unsure)) => {
                self.status = format!(
                    "No longer trusting \"{}\"{}. {}",
                    limarepdf_core::display_line(&e.label, 80),
                    trust_unsure(unsure),
                    sigs::TRUST_NOTE
                );
            }
            Err(e) => {
                self.dialog =
                    Dialog::Message("Can't change the trust list".into(), format!("{e:#}"))
            }
        }
        self.retrust();
    }

    /// Opens the version of the active document that its signature `i` signed, in a new
    /// tab of its own.
    pub(super) fn open_signed_version(&mut self, ctx: &egui::Context, i: usize) {
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        let (Some(state), Some(c)) = (t.sigs.as_ref(), t.sig_report()) else {
            return;
        };
        let Some(len) = c.report.signatures.get(i).and_then(|s| s.signed_len) else {
            return;
        };
        let Some(part) = state.bytes.get(..len) else {
            return;
        };
        let bytes: Arc<[u8]> = Arc::from(part);
        let password = state.password.clone();
        let label = format!("{} (signed version {})", t.stem("Untitled"), i + 1);
        match crate::guard(|| Pdf::from_bytes(&bytes, password.as_deref())) {
            Ok(pdf) => {
                let protected = pdf.encrypted();
                if self.add_tab(ctx, pdf, None, None, false) {
                    let t = &mut self.tabs[self.active];
                    t.label = Some(label);
                    t.password = password.clone().filter(|_| protected);
                    self.check_signatures(ctx, self.active, bytes, password);
                }
            }
            Err(e) => {
                self.dialog =
                    Dialog::Message("Can't open the signed version".into(), format!("{e:#}"))
            }
        }
    }

    /// Chooses the digital signature tool for the active tab; the place comes next.
    pub(super) fn sign_tool(&mut self, certify: bool) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.ed.set_tool(Tool::DigitalSign);
            t.ed.digital_certify = certify;
            self.open_inspector();
        }
    }

    /// The digital signature tool's place was chosen: opens the signing window for it.
    pub(super) fn open_sign_window(&mut self) {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        let Some(place) = t.ed.digital_place.take() else {
            return;
        };
        let certify = t.ed.digital_certify;
        t.ed.set_tool(Tool::Read);
        if self.sign_window.is_some() {
            return;
        }
        // A protected document's security settings are asked about before the window, not
        // after the ID's password; signing refuses what they don't allow all the same.
        let password = t.password.as_deref();
        if let Some(why) = limarepdf_core::signing_not_allowed(&t.pdf, password, &place, certify) {
            let form = dlg::PermissionsPassword {
                why: digital::refused_sentence(&why),
                input: String::new(),
                error: None,
            };
            let asked = Asked::of(t);
            self.show(Dialog::PermissionsPassword(Box::new(PermissionsAsk {
                asked,
                form,
                place,
                certify,
            })));
            return;
        }
        self.sign_window_at(place, certify);
    }

    /// Opens the signing window for the active tab, to sign at `place` (`certify`: to
    /// certify the document).
    pub(super) fn sign_window_at(&mut self, place: limarepdf_core::SignPlace, certify: bool) {
        if self.sign_window.is_some() {
            return;
        }
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        let where_text = digital::where_text(&t.pdf, &place);
        let has_saved = !self
            .settings
            .sign
            .list(limarepdf_core::SignRole::Signature)
            .is_empty();
        // As signing reads them, from the document as edited (#429). A form too complex to
        // read fully says so when signed.
        let locks = limarepdf_core::sign_locks(&t.pdf, &place).unwrap_or_default();
        // An address Settings says can't be used offers no timestamp (#249).
        let server = limarepdf_core::TimestampServer::parse(&self.settings.timestamp_server).ok();
        let w = SignWindow::new(t.id, t.revision, place, where_text, certify, has_saved)
            .with_locks(locks)
            .with_timestamp(server, self.settings.timestamp_signatures);
        self.sign_window = Some(w);
    }

    /// The signing window and the Digital IDs window, while open. The IDs window, opened from
    /// the signing window, is drawn after it, so it is the one that takes input.
    pub(super) fn digital_windows(&mut self, ctx: &egui::Context) {
        self.digital_sign_window(ctx);
        // However signing ended (signed, failed or cancelled), its file is free again.
        if !self.sign_window.as_ref().is_some_and(SignWindow::busy) {
            self.destinations.release(Owner::Signing);
        }
        if let Some(mut w) = self.ids_window.take() {
            // Never over a tab's file or one being written (PB-167).
            let taken = |p: &Path| self.export_conflict(p);
            let out = w.ui(ctx, &self.settings.author(), &taken);
            // Released once the window is no longer busy, below.
            if let Some(path) = out.exporting {
                self.destinations.claim(&[path], Owner::IdExport);
            }
            if out.changed {
                if let Some(s) = self.sign_window.as_mut() {
                    s.reload(out.chosen.as_deref());
                }
            }
            if !out.close {
                self.ids_window = Some(w);
            }
        }
        // However the export ended, its file is free again; the window isn't closed while
        // it runs.
        if !self.ids_window.as_ref().is_some_and(IdsWindow::busy) {
            self.destinations.release(Owner::IdExport);
        }
    }

    fn digital_sign_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.sign_window.take() else {
            return;
        };
        let signing = w.busy();
        let out = w.ui(ctx);
        // The timestamp tick box stays as it was left (#249).
        if let Some(ticked) = w.timestamp_ticked() {
            if ticked != self.settings.timestamp_signatures {
                self.settings.timestamp_signatures = ticked;
                self.settings.save();
            }
        }
        match out {
            SignOut::Open => {
                if signing && !w.busy() {
                    self.signing_stopped();
                }
                self.sign_window = Some(w);
            }
            SignOut::Save(u) => {
                self.save_signature(ctx, &mut w, *u);
                if !w.busy() {
                    self.signing_stopped();
                }
                self.sign_window = Some(w);
            }
            SignOut::Cancel => {}
            SignOut::ManageIds => {
                if self.ids_window.is_none() {
                    self.ids_window = Some(IdsWindow::new());
                }
                self.sign_window = Some(w);
            }
            SignOut::Go => {
                self.start_signing(ctx, &mut w);
                self.sign_window = Some(w);
            }
            SignOut::Done(s) => self.signed(ctx, *s, w.tab, w.revision),
        }
    }

    /// Signing failed, or its save was cancelled, and the window says why: quitting, waiting
    /// for it, stops there, as after a failed save (PB-88).
    pub(super) fn signing_stopped(&mut self) {
        self.after_saves.retain(|a| *a != AfterSave::Quit);
        if matches!(self.closing, Some(Closing::Quit { .. })) {
            self.closing = None;
        }
    }

    /// Gathers what signing needs from the window's tab, and starts signing in memory in
    /// the background; where to save is asked once it is signed (#451).
    pub(super) fn start_signing(&mut self, ctx: &egui::Context, w: &mut SignWindow) {
        let Some(t) = self.tabs.iter().find(|t| t.id == w.tab) else {
            w.error = Some("The document's tab was closed.".into());
            return;
        };
        if t.revision != w.revision {
            w.error = Some(
                "The document changed after you chose where to sign. Cancel, and choose the \
                 place again."
                    .into(),
            );
            return;
        }
        let gathered = crate::guard(|| {
            if t.encryption.is_some() {
                anyhow::bail!(protected_save_not_signed());
            }
            // A document opened with signature fields kept its bytes: the signature is
            // added after them, with the edits made since. Any other document has no
            // signatures to keep, so it is written out as it is now, with its file's
            // protection, and signed (#251). So is one that had something removed for good,
            // which its opened bytes still hold.
            if t.scrubbed && t.signed {
                anyhow::bail!(
                    "You applied redactions or removed hidden information, and the version \
                     already signed still holds everything removed. Save the document first \
                     (which writes the whole file again and breaks the earlier signatures), \
                     then sign it."
                );
            }
            let (base, edited): (Arc<[u8]>, _) = match &t.sigs {
                Some(s) if !t.scrubbed => (s.bytes.clone(), t.dirty.then(|| t.pdf.clone())),
                _ => (
                    Arc::from(t.pdf.clone().to_bytes_keeping_protection()?),
                    None,
                ),
            };
            let art = match self
                .settings
                .sign
                .list(limarepdf_core::SignRole::Signature)
                .first()
            {
                Some(e) if w.use_saved => {
                    let bytes = e.saved.bytes().map_err(|e| {
                        anyhow::anyhow!("LimarePDF can't read your saved signature's picture: {e}")
                    })?;
                    Some((e.saved.clone(), bytes))
                }
                _ => None,
            };
            Ok((base, edited, art))
        });
        match gathered {
            Ok((base, edited, art)) => {
                let password = t.password.clone();
                let input = digital::Input {
                    base,
                    edited,
                    art,
                    password,
                };
                w.start(ctx, input)
            }
            Err(e) => w.error = Some(format!("{e:#}")),
        }
    }

    /// Saves the document `u` signed in memory: asks where, only now, so a wrong password
    /// or another refusal never costs a trip through the dialog (#451), then writes it in
    /// the background. Cancelled or refused, nothing is written, and the window stays open.
    fn save_signature(&mut self, ctx: &egui::Context, w: &mut SignWindow, u: digital::Unsaved) {
        let Some((out, expect)) = self.destination(w.tab, "signed", &mut w.error) else {
            return;
        };
        let claim = [out.clone()];
        w.save(ctx, u, out, expect);
        // Released once the window is no longer signing ([`Self::digital_windows`]).
        if w.busy() {
            self.destinations.claim(&claim, Owner::Signing);
        }
    }

    /// Where a document written from tab `tab` goes (signed, or with long-term validation
    /// added: "name-`suffix`.pdf" offered), asked in the save dialog, with the version of the
    /// tab's own file there that it may replace; `None` when cancelled, or refused with
    /// `error` saying why, for the window to show.
    pub(super) fn destination(
        &mut self,
        tab: u64,
        suffix: &str,
        error: &mut Option<String>,
    ) -> Option<(PathBuf, Option<limarepdf_core::disk::Version>)> {
        let Some(t) = self.tabs.iter().find(|t| t.id == tab) else {
            *error = Some("The document's tab was closed.".into());
            return None;
        };
        let d = Self::pdf_dialog(Some(t), self.settings.folder.as_deref());
        let name = format!("{}-{suffix}.pdf", t.stem("document"));
        let chosen = Self::save_as(d.set_file_name(name))?;
        // Never over a file the chooser didn't ask about (PB-205), another tab's file or one
        // being written (S1-03), nor over this tab's own when something else changed it
        // since (BUG-06).
        let out = match Self::with_extension(chosen, "pdf") {
            Ok(out) => out,
            Err(why) => {
                *error = Some(why);
                return None;
            }
        };
        if let Some((_, why)) = self.conflict(&out, tab, true) {
            *error = Some(why);
            return None;
        }
        let i = self.tabs.iter().position(|t| t.id == tab);
        match i.map(|i| self.stale(i, &out)) {
            Some(Err(_)) => {
                *error = Some(
                    "Another app or tab changed this file since LimarePDF opened or saved it. \
                     Reload it first, or choose another name."
                        .into(),
                );
                None
            }
            // Checked again as the new file replaces it (PB-99).
            Some(Ok(expect)) => Some((out, expect)),
            None => Some((out, None)),
        }
    }

    /// A document was signed and written: it opens in place of the tab it was signed
    /// from, unless that tab changed or closed meanwhile ([`Self::open_written`]).
    pub(super) fn signed(
        &mut self,
        ctx: &egui::Context,
        s: digital::Signed,
        tab: u64,
        revision: u64,
    ) {
        let what = if s.certified { "Certified" } else { "Signed" };
        let locked = if s.locked {
            ", locking the document,"
        } else {
            ""
        };
        let mut text = format!(
            "{what} as \"{}\" in the field \"{}\"{locked} and saved to {}.",
            s.signer,
            limarepdf_core::display_line(&s.field, 60),
            s.path.display()
        );
        if s.rewritten {
            text.push_str(
                "\n\nThe file's structure was damaged, or other PDF apps may show it \
                 differently, so LimarePDF wrote it out in full, as shown here, before signing.",
            );
        }
        if s.finished_items > 0 {
            text.push_str(&format!(
                "\n\n{} were drawn into the pages first.",
                plural(
                    s.finished_items,
                    "1 fill-and-sign item",
                    "{n} fill-and-sign items"
                )
            ));
        }
        if !s.confirmed {
            text.push_str(&format!("\n\n{NOT_CONFIRMED}"));
        }
        if let Some(why) = &s.default_unsaved {
            text.push_str(&format!("\n\nThe document is signed, but {why}."));
        }
        if s.self_issued {
            text.push_str(&format!(
                "\n\nOthers see you as an unknown signer until they trust your certificate: \
                 send it to them from {} (Export…, Certificate only). LimarePDF shows the same \
                 until you trust it.",
                menu::way(Act::DigitalIds)
            ));
        }
        let written = WrittenFile {
            path: s.path,
            bytes: Arc::from(s.bytes),
            password: s.password,
            confirmed: s.confirmed,
        };
        match self.open_written(ctx, written, tab, revision) {
            Ok(true) => {}
            Ok(false) => text.push_str(
                "\n\nThe document changed while it was being signed, so the signed file opened \
                 in a new tab; the changes made meanwhile aren't in it.",
            ),
            Err(e) => text.push_str(&format!("\n\nLimarePDF can't open the signed file: {e}")),
        }
        self.show(Dialog::Message(what.into(), text));
    }

    /// A document written from tab `tab` (signed, or with long-term validation added) opens
    /// in that tab's place, unless the tab changed from `revision` or closed meanwhile:
    /// replacing it would lose a change to the document, a password set (neither starts with
    /// one set, so any is new), or text being typed. Then it opens in a new tab. Gives
    /// whether it took the tab's place, or why it can't be opened.
    pub(super) fn open_written(
        &mut self,
        ctx: &egui::Context,
        f: WrittenFile,
        tab: u64,
        revision: u64,
    ) -> Result<bool, String> {
        self.recent.add(&f.path);
        let replace = self.tabs.iter().position(|t| {
            t.id == tab && t.revision == revision && t.encryption.is_none() && !t.ed.pending()
        });
        let page = replace.map(|i| self.tabs[i].current);
        let WrittenFile {
            path,
            bytes,
            password,
            confirmed,
        } = f;
        // A protected document's file keeps its protection (#251).
        let opened = crate::guard(|| Pdf::from_bytes(&bytes, password.as_deref()));
        let pdf = opened.map_err(|e| format!("{e:#}"))?;
        let protected = pdf.encrypted();
        if self.add_tab(ctx, pdf, Some(path), None, false) {
            if let Some(i) = replace {
                // add_tab put it last: it takes the old tab's place.
                if let Some(new) = self.tabs.pop() {
                    let old = std::mem::replace(&mut self.tabs[i], new);
                    self.active = i;
                    self.closed_copy(&old);
                }
            }
            if let Some(p) = page {
                self.tabs[self.active].go_to(p);
            }
            let t = &mut self.tabs[self.active];
            // Saving again is one click (decision D7).
            t.mark_saved(confirmed);
            t.disk = t.path.as_deref().and_then(|p| disk::version(p).ok());
            let password = password.filter(|_| protected);
            t.password = password.clone();
            self.check_signatures(ctx, self.active, bytes, password);
        }
        Ok(replace.is_some())
    }
}
