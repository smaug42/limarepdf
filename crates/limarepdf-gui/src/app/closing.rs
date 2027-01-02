//! Closing a tab and quitting: the questions asked first about unsaved work and about jobs
//! still running, waiting for saves, jobs writing files or printing, signing and long-term
//! validation to end (PB-88), the status bar's text meanwhile, and closing the tab itself.

use super::{AfterSave, App, Asked, Closing, Dialog};
use crate::digital::SignWindow;
use crate::validation::ValidationWindow;
use eframe::egui;
use std::collections::VecDeque;

impl App {
    /// Quit, asking first when there is unsaved work; saves being written, jobs writing
    /// files or printing, and signing end first, and jobs that only change a document are
    /// asked about (PB-88).
    pub(super) fn quit(&mut self, ctx: &egui::Context) {
        self.ask_stopping_again();
        if self.quit_waits() {
            self.wait_for_saves(AfterSave::Quit);
        } else if let Some(q) = self.stop_question(false) {
            self.dialog = q;
        } else {
            self.quit_asking(ctx);
        }
    }

    /// Quitting, with nothing left to wait for or stop: asks about unsaved work, or quits.
    pub(super) fn quit_asking(&mut self, ctx: &egui::Context) {
        if let Some(q) = self.quit_question() {
            self.dialog = q;
        } else {
            self.quit_ok = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Whether quitting waits: for a save being written, a job writing files or printing,
    /// signing (PB-88), or long-term validation being added (#252).
    pub(super) fn quit_waits(&self) -> bool {
        !self.saves.is_empty()
            || self.jobs.iter().any(|j| j.writes)
            || self.sign_window.as_ref().is_some_and(SignWindow::busy)
            || self.validating()
    }

    /// Long-term validation is being added or saved (#252).
    pub(super) fn validating(&self) -> bool {
        (self.validation_window.as_ref()).is_some_and(ValidationWindow::busy)
    }

    /// Quitting asked for again: the jobs Quit now was chosen for are asked about again.
    pub(super) fn ask_stopping_again(&mut self) {
        for j in &mut self.jobs {
            j.stop_ok = false;
        }
    }

    /// The question quitting asks while jobs that only change a document run (PB-88),
    /// about those not yet agreed to stop; `asked`: the unsaved documents were asked about
    /// already.
    pub(super) fn stop_question(&self, asked: bool) -> Option<Dialog> {
        let mut running = self.jobs.iter().filter(|j| !j.writes && !j.stop_ok);
        let first = running.next()?;
        let text = match running.count() {
            0 => format!(
                "{} is still running for \"{}\". Quit now and stop it?",
                first.title, first.name
            ),
            more => format!(
                "{} tasks are still running. Quit now and stop them?",
                more + 1
            ),
        };
        Some(Dialog::ConfirmStopTasks(text, asked))
    }

    /// The status bar's text while quitting waits for jobs or signing; a save being
    /// written says its own (PB-88).
    pub(super) fn quit_sign(&self) -> Option<String> {
        let quitting = self.after_saves.contains(&AfterSave::Quit)
            || matches!(self.closing, Some(Closing::Quit { .. }));
        if !quitting || !self.saves.is_empty() {
            return None;
        }
        let mut waits: Vec<&str> = self
            .jobs
            .iter()
            .filter(|j| j.writes)
            .map(|j| j.title)
            .collect();
        if self.sign_window.as_ref().is_some_and(SignWindow::busy) {
            waits.push("signing");
        }
        if self.validating() {
            waits.push("adding long-term validation");
        }
        match waits[..] {
            [] => None,
            [one] => Some(format!("Quitting when {one} finishes…")),
            _ => Some(format!("Quitting when {} tasks finish…", waits.len())),
        }
    }

    /// Close tab `i`, asking first when it has unsaved work; once its save ends, when one
    /// is being written.
    pub(super) fn close_asking(&mut self, i: usize) {
        if self.saving(self.tabs[i].id) {
            self.wait_for_saves(AfterSave::Close(self.tabs[i].id));
        } else if self.tabs[i].unsaved() {
            self.dialog = Dialog::ConfirmClose(Asked::of(&self.tabs[i]), false);
        } else {
            self.close_tab(i);
        }
    }

    /// The question quitting asks when there is unsaved work: about the one document, or,
    /// with several, whether to go through them.
    pub(super) fn quit_question(&self) -> Option<Dialog> {
        let mut unsaved = self.tabs.iter().filter(|t| t.unsaved());
        let first = unsaved.next()?;
        Some(match unsaved.next() {
            None => Dialog::ConfirmClose(Asked::of(first), true),
            Some(_) => Dialog::ConfirmQuit,
        })
    }

    /// Quitting goes on from an answer to its question: the documents still to ask about.
    /// A question waiting about a save is dropped, since quitting asks about each unsaved
    /// document anyway, and so is a tab's closing it was for.
    pub(super) fn go_on_quitting(&mut self) -> VecDeque<u64> {
        self.waiting.retain(|d| !d.saving());
        match self.closing.take() {
            Some(Closing::Quit { rest, .. }) => rest,
            _ => VecDeque::new(),
        }
    }

    /// Goes on closing a tab or quitting once no question is open (see [`Closing`]): the
    /// saved tab closes, the next document is asked about, or the app quits. A document
    /// still unsaved stops it.
    pub(super) fn close_step(&mut self, ctx: &egui::Context) {
        let unsaved = |app: &Self, id| app.tabs.iter().any(|t| t.id == id && t.unsaved());
        match self.closing.take() {
            None => {}
            // Its save is being written: wait for it.
            Some(c) if c.saved().is_some_and(|tab| self.saving(tab)) => self.closing = Some(c),
            Some(Closing::Tab { tab, front }) => {
                if unsaved(self, tab) {
                    return;
                }
                if let Some(i) = self.tabs.iter().position(|t| t.id == tab) {
                    self.close_tab(i);
                }
                if let Some(i) = self.tabs.iter().position(|t| Some(t.id) == front) {
                    self.active = i;
                }
            }
            Some(Closing::Quit { saving, mut rest }) => {
                if saving.is_some_and(|id| unsaved(self, id)) {
                    return;
                }
                while let Some(id) = rest.pop_front() {
                    if let Some(t) = self.tabs.iter().find(|t| t.id == id && t.unsaved()) {
                        self.dialog = Dialog::ConfirmClose(Asked::of(t), true);
                        self.closing = Some(Closing::Quit { saving: None, rest });
                        return;
                    }
                }
                // Another tab's save is still being written, or a job writing files or
                // printing, or signing, started meanwhile (PB-88).
                if self.quit_waits() {
                    self.closing = Some(Closing::Quit { saving: None, rest });
                    return;
                }
                // A job that only changes a document, started meanwhile, is asked about.
                if let Some(q) = self.stop_question(true) {
                    self.dialog = q;
                    return;
                }
                self.quit_ok = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Close tab `i`. The tab in front stays there; closing it brings the next one, or the
    /// one before when it was the last (BUG-09).
    pub(super) fn close_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            let tab = self.tabs.remove(i);
            if i < self.active {
                self.active -= 1;
            }
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            self.closed_copy(&tab);
            // Dropped last (stopping its render worker), with the app's state already valid.
            drop(tab);
        }
    }
}
