//! Adding long-term validation to a signed document in the app (#252): the window names the
//! servers that will be asked, adds the validation information in the background (with a
//! document timestamp from the timestamp server set in Settings), says which signatures will
//! then check offline, and saves the result where the user chooses, as the signing window
//! does (`digital.rs`). The work is limarepdf-core's (`add_validation`); see
//! docs/signatures-in-depth.md.

use crate::app::plural;
use crate::dialogs::{self, Btn};
use crate::digital::{busy_ui, capital, clean, error, poll, sentence, spawn, window};
use eframe::egui::{self, Context, RichText, Ui};
use limarepdf_core::{
    display_line, NothingToAdd, OfflineCheck, SigKind, TimestampFailed, TimestampServer, TrustList,
    ValidationAdded, ValidationRequest,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

/// What the window says once adding is cancelled.
const CANCELLED: &str = "Adding long-term validation was cancelled: nothing was added.";

/// What adding needs from the tab, gathered by the app once Add is clicked.
pub struct Input {
    /// The file as opened or last saved: what is added goes after it.
    pub base: Arc<[u8]>,
    /// The password it was read with, for a password-protected file: the result keeps the
    /// protection.
    pub password: Option<String>,
    /// Whom the user trusts: answers are added for the chains it vouches for.
    pub trust: TrustList,
}

/// Long-term validation added in memory, not yet saved.
struct Unsaved {
    bytes: Arc<[u8]>,
    signatures: Vec<OfflineCheck>,
    added: ValidationAdded,
    /// The timestamp server's host, when a document timestamp was added.
    stamped_by: Option<String>,
    password: Option<String>,
}

/// Long-term validation added and written.
pub struct Written {
    pub path: PathBuf,
    pub bytes: Arc<[u8]>,
    /// The password the result opens with, for a password-protected one.
    pub password: Option<String>,
    /// Whether the file was confirmed on disk (decision D7).
    pub confirmed: bool,
    /// What was added, as [`added_text`] says it.
    pub added: String,
    /// Whether each signature checks offline, a sentence each ([`check_line`]).
    pub lines: Vec<String>,
}

/// The window's work in the background.
enum Task {
    /// Adding, and what tells it to stop (Cancel).
    Adding(Receiver<limarepdf_core::Result<Unsaved>>, Arc<AtomicBool>),
    Saving(Receiver<limarepdf_core::Result<Written>>),
}

enum Ended {
    Added(Unsaved),
    Written(Written),
}

/// What the window did this frame.
pub enum ValidationOut {
    Open,
    Cancel,
    /// Adding was asked for: the app gathers the [`Input`] and calls
    /// [`ValidationWindow::start`].
    Go,
    /// Save… was clicked: the app asks where, and calls [`ValidationWindow::save`].
    Save,
    Done(Box<Written>),
}

/// The window adding long-term validation to a tab's document.
pub struct ValidationWindow {
    /// The tab, and its revision when the window opened.
    pub tab: u64,
    pub revision: u64,
    /// The document's name, under the title.
    name: String,
    /// The servers its trusted certificates name, by host ([`limarepdf_core::validation_servers`]).
    servers: Vec<String>,
    /// The timestamp server set in Settings, when its address can be used.
    timestamp: Option<TimestampServer>,
    /// Ask it for a document timestamp: the tick box, ticked when the window opens.
    use_timestamp: bool,
    /// No timestamp could be had, so nothing was added: the question offering to add the
    /// validation information without one.
    no_timestamp: Option<String>,
    /// The adding about to start goes without a timestamp, as just chosen.
    skip_timestamp: bool,
    /// The timestamp server the adding under way asks, for the busy text.
    asking: Option<String>,
    /// Added in memory: shown until saved or cancelled.
    added: Option<Unsaved>,
    /// Nothing could be added: each signature, with whether it checks offline.
    nothing: Option<Vec<OfflineCheck>>,
    pub error: Option<String>,
    task: Option<Task>,
    /// The trust list used instead of the settings folder's: the app's tests'.
    trust_instead: Option<TrustList>,
}

impl ValidationWindow {
    pub fn new(
        tab: u64,
        revision: u64,
        name: String,
        servers: Vec<String>,
        timestamp: Option<TimestampServer>,
    ) -> Self {
        Self {
            tab,
            revision,
            name,
            servers,
            timestamp,
            use_timestamp: true,
            no_timestamp: None,
            skip_timestamp: false,
            asking: None,
            added: None,
            nothing: None,
            error: None,
            task: None,
            trust_instead: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    /// For the app's tests: adds with `list` trusted, never the settings folder's.
    #[cfg(test)]
    pub(crate) fn test_trust(&mut self, list: TrustList) {
        self.trust_instead = Some(list);
    }

    /// The trust list to add with: the settings folder's, as checking the tab's signatures
    /// reads it.
    pub fn trust(&self) -> TrustList {
        (self.trust_instead.clone()).unwrap_or_else(|| crate::signatures::load_trust().0)
    }

    /// Adds long-term validation in memory in the background; once added, the window shows
    /// what was added and whether each signature checks offline, with Save….
    pub fn start(&mut self, ctx: &Context, input: Input) {
        let ask = self.use_timestamp && !std::mem::take(&mut self.skip_timestamp);
        let timestamp = self.timestamp.clone().filter(|_| ask);
        self.asking = timestamp.as_ref().map(|t| display_line(t.host(), 60));
        let host = self.asking.clone();
        self.no_timestamp = None;
        self.nothing = None;
        self.added = None;
        self.error = None;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let adding = spawn(ctx, move || {
            let req = ValidationRequest {
                password: input.password.as_deref(),
                trust: &input.trust,
                timestamp: timestamp.as_ref(),
            };
            let stop = || stopped.load(Ordering::Relaxed);
            let v = limarepdf_core::add_validation_unless(&input.base, &req, &stop)?;
            Ok(Unsaved {
                bytes: Arc::from(v.bytes),
                signatures: v.signatures,
                added: v.added,
                stamped_by: v.timestamp.and(host),
                password: input.password,
            })
        });
        self.task = Some(Task::Adding(adding, stop));
    }

    /// Cancel while adding: the work is told to stop (it asks no server more) and left to
    /// end on its own, unread; the window goes back to its first page, saying nothing was
    /// added.
    fn cancel(&mut self) {
        if let Some(Task::Adding(_, stop)) = &self.task {
            stop.store(true, Ordering::Relaxed);
            self.task = None;
            self.error = Some(CANCELLED.into());
        }
    }

    /// Writes what was added to `out` in the background, not over the tab's own file there
    /// unless it is still at `expect` (see `App::stale`); once written, [`Self::ui`] gives
    /// [`ValidationOut::Done`]. Refused, what was added stays, to save elsewhere.
    pub fn save(
        &mut self,
        ctx: &Context,
        out: PathBuf,
        expect: Option<limarepdf_core::disk::Version>,
    ) {
        let Some(u) = &self.added else {
            return;
        };
        let (bytes, password) = (u.bytes.clone(), u.password.clone());
        let added = added_text(&u.added, u.stamped_by.as_deref());
        let lines = u.signatures.iter().map(check_line).collect();
        self.error = None;
        self.task = Some(Task::Saving(spawn(ctx, move || {
            let written = limarepdf_core::write_file_expecting(&out, &bytes, expect.as_ref());
            let confirmed = match written {
                Ok(()) => true,
                // The file is in place all the same (decision D7).
                Err(e) if crate::app::not_confirmed(&e) => false,
                Err(e) => return Err(e),
            };
            Ok(Written {
                path: out,
                bytes,
                password,
                confirmed,
                added,
                lines,
            })
        })));
    }

    /// What the background work ended with, if it has: added, then written, or refused,
    /// the window saying why.
    fn finished(&mut self) -> Option<ValidationOut> {
        let ended = match self.task.as_ref()? {
            Task::Adding(rx, _) => poll(rx)?.map(Ended::Added),
            Task::Saving(rx) => poll(rx)?.map(Ended::Written),
        };
        self.task = None;
        let e = match ended {
            Ok(Ended::Added(u)) => {
                self.added = Some(u);
                return None;
            }
            Ok(Ended::Written(w)) => return Some(ValidationOut::Done(Box::new(w))),
            Err(e) => e,
        };
        if let Some(n) = e.downcast_ref::<NothingToAdd>() {
            self.nothing = Some(n.signatures.clone());
        } else if e.downcast_ref::<TimestampFailed>().is_some() {
            // Offered to add without one.
            self.no_timestamp = Some(sentence(&e));
        } else if e.downcast_ref::<limarepdf_core::ChangedOnDisk>().is_some() {
            self.error = Some(
                "Another app or tab changed this file while it was being saved, so it wasn't \
                 replaced. Reload it first, or choose another name."
                    .into(),
            );
        } else {
            self.error = Some(sentence(&e));
        }
        None
    }

    pub fn ui(&mut self, ctx: &Context) -> ValidationOut {
        if let Some(done) = self.finished() {
            return done;
        }
        let mut out = ValidationOut::Open;
        let busy = match (&self.task, &self.asking) {
            (Some(Task::Adding(..)), Some(server)) => Some(format!(
                "Asking the certificates' servers, then {server} for a document timestamp…"
            )),
            (Some(Task::Adding(..)), None) => Some("Asking the certificates' servers…".into()),
            (Some(Task::Saving(_)), _) => Some("Saving…".to_string()),
            (None, _) => None,
        };
        let adding = matches!(self.task, Some(Task::Adding(..)));
        let name = self.name.clone();
        // Esc closes it until something was added; while adding, it is Cancel.
        let esc_closes = busy.is_none() && self.added.is_none();
        let (_, esc) = window("Add long-term validation", "add validation")
            .file(Some(&name))
            .esc(esc_closes || adding)
            .show(ctx, |ui| {
                if let Some(what) = &busy {
                    busy_ui(ui, what);
                    // Saving can't be stopped: what is half written would be worse.
                    if adding && dialogs::footer(ui, None, &[Btn::cancel()]).is_some() {
                        self.cancel();
                    }
                    return;
                }
                if let Some(why) = self.no_timestamp.clone() {
                    dialogs::content(ui, |ui| {
                        ui.add(egui::Label::new(why).wrap());
                        ui.add_space(dialogs::FIELD_GAP);
                        ui.add(
                            egui::Label::new(
                                "You can add the validation information without a document \
                                 timestamp: it then lasts while the certificates are valid.",
                            )
                            .wrap(),
                        );
                    });
                    let buttons = [Btn::primary("Add without timestamp"), Btn::cancel()];
                    match dialogs::footer(ui, None, &buttons) {
                        Some(0) => {
                            self.no_timestamp = None;
                            self.skip_timestamp = true;
                            out = ValidationOut::Go;
                        }
                        // Back to the first page, the problem said at its end.
                        Some(_) => self.error = self.no_timestamp.take(),
                        None => {}
                    }
                    return;
                }
                if let Some(u) = &self.added {
                    dialogs::content(ui, |ui| {
                        let added = added_text(&u.added, u.stamped_by.as_deref());
                        let head = format!("{}. Save the document to keep it.", capital(&added));
                        ui.add(egui::Label::new(head).wrap());
                        lines_ui(ui, &u.signatures);
                        error(ui, &self.error);
                    });
                    let save = Btn::primary("Save…")
                        .tip("Choose where to save the document with long-term validation added");
                    match dialogs::footer(ui, None, &[save, Btn::cancel()]) {
                        Some(0) => out = ValidationOut::Save,
                        Some(_) => out = ValidationOut::Cancel,
                        None => {}
                    }
                    return;
                }
                dialogs::content(ui, |ui| self.first_page(ui));
                let add = Btn::primary("Add…").tip(
                    "Add the validation information, and see which signatures will check \
                     offline before saving",
                );
                match dialogs::footer(ui, None, &[add, Btn::cancel()]) {
                    Some(0) => out = ValidationOut::Go,
                    Some(_) => out = ValidationOut::Cancel,
                    None => {}
                }
            });
        if esc && adding {
            self.cancel();
        } else if esc {
            out = ValidationOut::Cancel;
        }
        out
    }

    /// What adding does, the servers it asks, and the document timestamp.
    fn first_page(&mut self, ui: &mut Ui) {
        ui.add(
            egui::Label::new(
                "LimarePDF asks the servers the signers' certificates name whether any was \
                 withdrawn, and adds their answers to the document with the certificates, so \
                 that its signatures can be checked offline, and, with a document timestamp, \
                 after their certificates expire.",
            )
            .wrap(),
        );
        ui.add_space(dialogs::FIELD_GAP);
        let servers = if self.servers.is_empty() {
            "The trusted certificates name no servers to ask: what the document holds goes in."
                .to_string()
        } else {
            let hosts: Vec<String> = self.servers.iter().map(|s| clean(s)).collect();
            format!(
                "Servers asked: {}. They are sent only which certificates are asked about, \
                 nothing of the document; certificates they give may name more.",
                hosts.join(", ")
            )
        };
        ui.add(egui::Label::new(servers).wrap());
        ui.add_space(dialogs::FIELD_GAP);
        match &self.timestamp {
            Some(t) => {
                let text = format!(
                    "Add a document timestamp from {}",
                    display_line(t.host(), 40)
                );
                ui.checkbox(&mut self.use_timestamp, text).on_hover_text(
                    "The timestamp keeps the validation information checkable after the \
                     certificates expire. The server is sent the document's digest, nothing \
                     of the document.",
                );
            }
            None => {
                let none = "No timestamp server is set in Settings, so no document timestamp \
                            is added: the validation information lasts while the certificates \
                            are valid.";
                ui.add(egui::Label::new(RichText::new(none).small().weak()).wrap());
            }
        }
        if let Some(signatures) = &self.nothing {
            ui.add_space(dialogs::FIELD_GAP);
            let all = signatures.iter().all(|s| s.not_offline.is_none());
            let head = if all {
                "Every signature checks offline already from what the document holds: there's \
                 nothing to add."
            } else {
                "There's nothing to add:"
            };
            ui.add(egui::Label::new(head).wrap());
            lines_ui(ui, signatures);
        }
        let foot = "What is added goes after the signatures, so they stay valid. It is saved as \
                    a new file, which then opens in place of this one.";
        ui.add(egui::Label::new(RichText::new(foot).small().weak()).wrap());
        error(ui, &self.error);
    }
}

/// Whether each signature checks offline, a line each.
fn lines_ui(ui: &mut Ui, signatures: &[OfflineCheck]) {
    for s in signatures {
        ui.add(egui::Label::new(check_line(s)).wrap());
    }
}

/// What was added: "4 certificates, 1 OCSP answer and 1 revocation list", with "a document
/// timestamp from `stamped_by`" when one was.
pub(crate) fn added_text(a: &ValidationAdded, stamped_by: Option<&str>) -> String {
    let counts = [
        (a.certs, "1 certificate", "{n} certificates"),
        (a.ocsps, "1 OCSP answer", "{n} OCSP answers"),
        (a.crls, "1 revocation list", "{n} revocation lists"),
    ];
    let mut parts: Vec<String> = (counts.into_iter())
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, one, many)| plural(n, one, many))
        .collect();
    if let Some(host) = stamped_by {
        parts.push(format!("a document timestamp from {host}"));
    }
    let list = match &parts[..] {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    format!("added {list}")
}

/// Whether signature `c` checks offline, as a sentence.
pub(crate) fn check_line(c: &OfflineCheck) -> String {
    let what = match c.kind {
        SigKind::Approval => "The signature",
        SigKind::Certification(_) => "The certification",
        SigKind::DocumentTimestamp => "The document timestamp",
    };
    let by = format!(
        "{what} by \"{}\" in \"{}\"",
        clean(&c.signer),
        clean(&c.field)
    );
    match &c.not_offline {
        None => format!("{by} will check offline."),
        Some(why) => format!("{by} won't check offline: {}.", why.trim_end_matches('.')),
    }
}
