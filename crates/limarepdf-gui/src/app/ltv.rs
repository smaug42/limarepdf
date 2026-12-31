//! The app's side of adding long-term validation (#252): the command and Details' button
//! open the window (`crate::validation`) for the active tab's document as saved; Add gathers
//! what it needs from the tab, Save… asks where, and the result opens in place of the tab, as
//! a signed document does.

use super::{App, Dialog, Owner, WrittenFile, NOT_CONFIRMED};
use crate::actions::Act;
use crate::digital::capital;
use crate::menu;
use crate::validation::{Input, ValidationOut, ValidationWindow, Written};
use eframe::egui;
use limarepdf_core::TimestampServer;

const TITLE: &str = "Add long-term validation";

impl App {
    /// Opens the window for the active tab, naming the servers its trusted certificates name;
    /// refused, saying why, while the tab holds changes not saved: what is added goes after
    /// the file as saved. One window at a time.
    pub(super) fn open_validation_window(&mut self) {
        if self.validation_window.is_some() {
            return;
        }
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        let refused = if t.encryption.is_some() {
            Some(format!(
                "You set a password that applies when you save, but long-term validation is \
                 added to the file as it is, with the protection it already has. Save the \
                 document and reload it ({}) first.",
                menu::way(Act::Reload)
            ))
        } else if t.dirty {
            Some(
                "Long-term validation is added to the document as saved, after its \
                 signatures. Save your changes first, then add it."
                    .to_string(),
            )
        } else {
            None
        };
        if let Some(why) = refused {
            self.show(Dialog::Message(TITLE.into(), why));
            return;
        }
        let Some(c) = t.sig_report() else {
            return;
        };
        let servers = limarepdf_core::validation_servers(&c.report);
        // An address Settings says can't be used offers no timestamp.
        let server = TimestampServer::parse(&self.settings.timestamp_server).ok();
        let w = ValidationWindow::new(t.id, t.revision, t.title(), servers, server);
        self.validation_window = Some(w);
    }

    /// The window, while open; its save's file is free again once it isn't busy.
    pub(super) fn validation_windows(&mut self, ctx: &egui::Context) {
        if let Some(mut w) = self.validation_window.take() {
            let was_busy = w.busy();
            match w.ui(ctx) {
                ValidationOut::Open => self.validation_window = Some(w),
                ValidationOut::Cancel => {}
                ValidationOut::Go => {
                    self.start_validation(ctx, &mut w);
                    self.validation_window = Some(w);
                }
                ValidationOut::Save => {
                    if let Some((out, expect)) = self.destination(w.tab, "ltv", &mut w.error) {
                        let claim = [out.clone()];
                        w.save(ctx, out, expect);
                        if w.busy() {
                            self.destinations.claim(&claim, Owner::Validation);
                        }
                    }
                    self.validation_window = Some(w);
                }
                ValidationOut::Done(written) => {
                    let (tab, revision) = (w.tab, w.revision);
                    self.validated(ctx, *written, tab, revision);
                }
            }
            // Stopped without saving: quitting, waiting for it, stops there (PB-88).
            let open = self.validation_window.as_ref();
            if was_busy && open.is_some_and(|w| !w.busy()) {
                self.signing_stopped();
            }
        }
        if !self.validating() {
            self.destinations.release(Owner::Validation);
        }
    }

    /// Gathers what adding needs from the window's tab, and starts adding in memory in the
    /// background: its file as opened or last saved, the password it was read with, and the
    /// trust list.
    fn start_validation(&mut self, ctx: &egui::Context, w: &mut ValidationWindow) {
        let Some(t) = self.tabs.iter().find(|t| t.id == w.tab) else {
            w.error = Some("The document's tab was closed.".into());
            return;
        };
        if t.revision != w.revision || t.dirty {
            w.error = Some(
                "The document changed after this window opened. Save it, then add long-term \
                 validation again."
                    .into(),
            );
            return;
        }
        let Some(s) = &t.sigs else {
            w.error = Some("The document's signatures haven't been checked yet.".into());
            return;
        };
        let input = Input {
            base: s.bytes.clone(),
            password: s.password.clone(),
            trust: w.trust(),
        };
        w.start(ctx, input);
    }

    /// Long-term validation was added and written: the file opens in place of the tab, and
    /// a message says what was added and which signatures will check offline.
    fn validated(&mut self, ctx: &egui::Context, w: Written, tab: u64, revision: u64) {
        let mut text = format!("{}; saved to {}.", capital(&w.added), w.path.display());
        if !w.confirmed {
            text.push_str(&format!("\n\n{NOT_CONFIRMED}"));
        }
        text.push_str("\n\n");
        text.push_str(&w.lines.join("\n"));
        let file = WrittenFile {
            path: w.path,
            bytes: w.bytes,
            password: w.password,
            confirmed: w.confirmed,
        };
        match self.open_written(ctx, file, tab, revision) {
            Ok(true) => {}
            Ok(false) => text.push_str(
                "\n\nThe document changed while long-term validation was being added, so the \
                 new file opened in a new tab; the changes made meanwhile aren't in it.",
            ),
            Err(e) => text.push_str(&format!("\n\nLimarePDF can't open the new file: {e}")),
        }
        self.show(Dialog::Message("Long-term validation added".into(), text));
    }
}
