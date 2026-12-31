//! The app's side of crash recovery (`limarepdf-recovery-design.md`, stage R2): starting
//! this run's session, writing each tab's copy when it is due, withdrawing a tab's copies
//! before a redaction, a removal of hidden information or a password takes effect, the
//! restore window at start, the setting, and ending the session at a normal exit. The store
//! and its thread are `crate::recovery`.

use super::{App, Dialog, CANNOT_OPEN, CANNOT_OPEN_SEVERAL};
use crate::banners::{self, Kind as BannerKind};
use crate::dialogs::{self as dlg, Offer, RestoreOut};
use crate::recovery::schedule::{Next, INTERVAL};
use crate::recovery::{
    self, Clock, Crashed, DocInfo, Found, Fs, NotConfirmed, Outcome, Queue, RealFs, Store, TabId,
    Withdrawal,
};
use crate::tab::{Recovered, Tab};
use eframe::egui;
use limarepdf_core::{display_line, local_date, local_time, Pdf};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// A session found at start that ended without cleaning up, while its copies are offered
/// or restored. Its folder stays locked meanwhile.
pub(super) struct Source {
    crashed: Crashed,
    /// Copies restored into tabs not yet saved or closed; deleted when they are.
    restored: Vec<TabId>,
    /// Copies that turned out not to open, with why.
    broken: HashMap<TabId, String>,
}

#[derive(Default)]
pub(super) struct Rescue {
    /// The recovery thread; `None` when recovery is off for this run.
    queue: Option<Queue>,
    /// Sessions with copies offered or restored.
    found: Vec<Source>,
    /// The restore window is open.
    asking: bool,
    /// Files from the command line, opened once the restore window closes.
    startup: Option<(Vec<PathBuf>, Option<usize>)>,
    /// When files withdrawals left were last tried again.
    retried: Option<Instant>,
}

/// The notice when recovery can't start (section 6).
fn off_notice(why: &str) -> Dialog {
    Dialog::Message(
        "Recovery copies are off".into(),
        format!(
            "LimarePDF can't keep recovery copies in this session: {}. Everything else works \
             as usual, but if LimarePDF stops without closing normally, unsaved changes can't \
             be offered back. Save your work as you go.",
            display_line(why, 300)
        ),
    )
}

/// What a tab's copy says about its document.
fn doc_info(t: &Tab) -> DocInfo {
    DocInfo {
        title: t.name(),
        original: t
            .path
            .clone()
            .or_else(|| t.recovered.as_ref().and_then(|r| r.original.clone())),
        pages: t.page_count(),
        repaired: t.repaired,
        signed: t.signed,
        scrubbed: t.scrubbed,
    }
}

/// Files a withdrawal invalidated but couldn't delete: the tab's notice names them until
/// they are gone.
fn left(t: &mut Tab, files: Vec<PathBuf>) {
    for f in files {
        // A withdrawal tried again names the files it still couldn't delete.
        if !t.copy.leftovers.contains(&f) {
            t.copy.leftovers.push(f);
        }
    }
    if let Some(f) = t.copy.leftovers.first() {
        t.show_banner(banners::leftover_copy(f));
    }
}

/// The dialog when a command stops because an earlier copy could still be offered
/// (section 6); `done` is what didn't happen, as "applied the redactions". `ours` when the
/// copy is this session's, which turning recovery copies off also withdraws (a restored
/// tab's copy in a crashed session isn't).
fn stopped(n: NotConfirmed, done: &str, ours: bool) -> Dialog {
    let title = "Recovery copy not removed".to_string();
    let or_off = if ours {
        ", or turn off recovery copies (File > Settings… > Keep recovery copies of unsaved changes)"
    } else {
        ""
    };
    match n {
        NotConfirmed::Kept { file, why } => Dialog::FileMessage {
            title,
            text: format!(
                "LimarePDF couldn't remove an earlier recovery copy of this document ({}), so \
                 it hasn't {done}. Otherwise that copy, made before the change, could be offered \
                 after a crash.\n\nThe copy is at {}. Delete it{or_off}, then try again.",
                display_line(&why, 300),
                file.display()
            ),
            file,
        },
        NotConfirmed::SyncFailed { folder, why } => Dialog::FileMessage {
            title,
            text: format!(
                "LimarePDF removed the earlier recovery copies of this document, but the disk \
                 can't confirm the change ({}), so it hasn't {done}: after a power cut, a copy \
                 made before the change could come back and be offered after a crash.\n\nThe \
                 recovery folder is {}, and its disk is failing to confirm changes. Save the \
                 document to another drive, and check the disk.",
                display_line(&why, 300),
                folder.display()
            ),
            file: folder,
        },
    }
}

/// How the restore window shows a copy.
fn offer(d: &Found, broken: Option<&String>, keep_until: SystemTime) -> Offer {
    let keep = format!("Kept until {}.", local_date(keep_until));
    match (&d.state, broken) {
        (Ok(desc), None) => {
            let from = desc.info.original.as_ref().map_or("Untitled".into(), |p| {
                display_line(&p.to_string_lossy(), 200)
            });
            let pages = match desc.info.pages {
                1 => "1 page".to_string(),
                n => format!("{n} pages"),
            };
            Offer {
                title: Some(display_line(&desc.info.title, 120)),
                detail: format!(
                    "{from}\nCopy made {}, {pages}. {keep}",
                    local_time(desc.time)
                ),
            }
        }
        (Err(why), _) | (_, Some(why)) => Offer {
            title: None,
            detail: format!("It can't be restored: {why}. {keep}"),
        },
    }
}

impl App {
    /// At start: finds copies left by a LimarePDF that stopped without closing normally and
    /// offers them before opening `files` from the command line, and starts this run's
    /// session. Recovery that can't start is off for the run, with one notice.
    pub(super) fn start_recovery(
        &mut self,
        ctx: &egui::Context,
        files: Vec<PathBuf>,
        page: Option<usize>,
    ) {
        match recovery::recovery_root() {
            Some(root) => {
                self.start_recovery_in(ctx, Arc::new(RealFs), &root, recovery::system_clock())
            }
            None if self.settings.recovery => {
                self.dialog = off_notice("there is no folder for them (HOME isn't set)")
            }
            None => {}
        }
        if self.rescue.asking {
            self.rescue.startup = Some((files, page));
        } else {
            self.open_startup(ctx, files, page);
        }
    }

    pub(super) fn start_recovery_in(
        &mut self,
        ctx: &egui::Context,
        fs: Arc<dyn Fs>,
        root: &Path,
        clock: Clock,
    ) {
        self.rescue.found = recovery::find_crashed(&fs, root, clock())
            .into_iter()
            .map(|crashed| Source {
                crashed,
                restored: Vec::new(),
                broken: HashMap::new(),
            })
            .collect();
        self.rescue.asking = !self.rescue.found.is_empty();
        match Store::start(fs, root, clock) {
            Ok(store) => {
                if !self.settings.recovery {
                    store.turn_off();
                }
                let ctx = ctx.clone();
                let wake = Box::new(move || ctx.request_repaint());
                self.rescue.queue = Some(Queue::new(Arc::new(store), wake));
            }
            Err(e) if self.settings.recovery => self.dialog = off_notice(&e),
            Err(_) => {}
        }
    }

    /// Every frame: takes the recovery thread's reports and queues a copy of each tab whose
    /// copy is due (section 4).
    pub(super) fn recovery_tick(&mut self, ctx: &egui::Context) {
        self.recovery_tick_at(ctx, Instant::now());
    }

    fn recovery_tick_at(&mut self, ctx: &egui::Context, now: Instant) {
        let Some(q) = &self.rescue.queue else {
            return;
        };
        for r in q.reports() {
            let Some(t) = self.tabs.iter_mut().find(|t| t.id == r.tab.0) else {
                continue;
            };
            match r.outcome {
                Outcome::Written(revision) => {
                    t.copy.written(revision);
                    t.drop_banner(BannerKind::NoCopies);
                }
                Outcome::Refused => t.copy.not_written(),
                Outcome::Failed(why) => {
                    t.copy.not_written();
                    // Told once, not at every try.
                    if !t.copy.told {
                        t.copy.told = true;
                        t.show_banner(banners::no_copies(&why));
                    }
                }
                Outcome::Removed => t.copy.removed(),
                Outcome::RemoveFailed(why) => {
                    self.status = format!("Couldn't delete a recovery copy: {why}")
                }
            }
        }

        // Files withdrawals left: tried again each minute, and their notices taken down
        // once they are gone.
        let minute = self.rescue.retried.is_none_or(|r| now >= r + INTERVAL);
        if minute && self.tabs.iter().any(|t| !t.copy.leftovers.is_empty()) {
            for s in &mut self.rescue.found {
                s.crashed.retry_leftovers();
            }
            for t in &mut self.tabs {
                t.copy.leftovers.retain(|p| q.store().exists(p));
                if t.copy.leftovers.is_empty() {
                    t.drop_banner(BannerKind::LeftoverCopy);
                }
            }
            q.retry();
            self.rescue.retried = Some(now);
        }

        if !q.store().is_on() {
            return;
        }
        let mut wait: Option<Duration> = None;
        for t in &mut self.tabs {
            // A broken tab's state can't be trusted; its last copy stays.
            if t.broken.is_some() {
                continue;
            }
            t.copy.protected |= t.encryption.is_some() || t.pdf.encrypted();
            match t.copy.next(now, t.revision, t.dirty) {
                Next::Idle => {}
                Next::After(d) => wait = Some(wait.map_or(d, |w| w.min(d))),
                Next::Now => {
                    // No ticket: recovery is blocked for the tab until a withdrawal is
                    // confirmed, or for the session (section 6).
                    let Some(ticket) = q.store().ticket(TabId(t.id), t.revision) else {
                        t.copy.tried(now);
                        continue;
                    };
                    // Taken here, on the UI thread, so that no clone falls between a
                    // withdrawal and the change it is for (section 4). Pruned, so that
                    // nothing a redaction or a removal of hidden information took out is
                    // left in it.
                    match crate::guard(|| Ok(t.pdf.clone())) {
                        Ok(mut pdf) => {
                            q.write(ticket, doc_info(t), Box::new(move || pdf.pruned_snapshot()));
                            t.copy.queued(now);
                        }
                        Err(e) => {
                            t.copy.tried(now);
                            if !t.copy.told {
                                t.copy.told = true;
                                t.show_banner(banners::no_copies(&format!("{e:#}")));
                            }
                        }
                    }
                }
            }
        }
        if let Some(d) = wait {
            ctx.request_repaint_after(d);
        }
    }

    /// Withdraws tab `i`'s recovery copies before a redaction, a removal of hidden
    /// information (or a redo of either) or a password takes effect; `done` says what, for
    /// the message. `Err`
    /// is the dialog to show instead of running the command: an earlier copy could still
    /// be offered (section 6). A copy invalidated but left on disk gets the tab's notice,
    /// and the command goes ahead.
    pub(super) fn withdraw_copies(&mut self, i: usize, done: &str) -> Result<(), Dialog> {
        let Some(t) = self.tabs.get_mut(i) else {
            return Ok(());
        };
        // A restored tab's copy in the crashed session was made before the change too,
        // and is withdrawn whether or not this session keeps copies.
        if let Some(r) = &t.recovered {
            let src = self.rescue.found.iter_mut();
            if let Some(src) = src.into_iter().find(|s| s.crashed.dir == r.session) {
                match src.crashed.withdraw(r.tab) {
                    Withdrawal::Confirmed => {}
                    Withdrawal::Leftover(files) => left(t, files),
                    Withdrawal::NotConfirmed(n) => return Err(stopped(n, done, false)),
                }
            }
        }
        let Some(q) = &self.rescue.queue else {
            return Ok(());
        };
        t.copy.withdrawn();
        // A tab never written has nothing to withdraw; a protected one had its copies
        // withdrawn when it became protected.
        if !t.copy.asked || t.copy.protected {
            return Ok(());
        }
        match q.store().withdraw(TabId(t.id)) {
            Withdrawal::Confirmed => Ok(()),
            Withdrawal::Leftover(files) => {
                left(t, files);
                Ok(())
            }
            Withdrawal::NotConfirmed(n) => Err(stopped(n, done, true)),
        }
    }

    /// File > Settings… > Keep recovery copies of unsaved changes. Turning it off always takes effect
    /// for new copies; copies it can't withdraw are reported (section 6).
    pub(super) fn toggle_recovery(&mut self) {
        let on = !self.settings.recovery;
        self.settings.recovery = on;
        self.settings.save();
        let Some(q) = &self.rescue.queue else {
            return;
        };
        if on {
            q.store().turn_on();
            return;
        }
        let mut kept = Vec::new();
        for (tab, w) in q.store().turn_off() {
            let t = self.tabs.iter_mut().find(|t| t.id == tab.0);
            match (w, t) {
                (Withdrawal::Leftover(files), Some(t)) => left(t, files),
                (Withdrawal::NotConfirmed(NotConfirmed::Kept { file, .. }), _)
                | (Withdrawal::NotConfirmed(NotConfirmed::SyncFailed { folder: file, .. }), _) => {
                    kept.push(file)
                }
                _ => {}
            }
        }
        for t in &mut self.tabs {
            t.copy.withdrawn();
            t.copy.told = false;
            t.drop_banner(BannerKind::NoCopies);
        }
        kept.dedup();
        if let Some(first) = kept.first().cloned() {
            let list: Vec<String> = kept.iter().map(|p| p.display().to_string()).collect();
            self.dialog = Dialog::FileMessage {
                title: "Recovery copy not removed".into(),
                text: format!(
                    "Recovery copies are off, and no new ones will be made. But LimarePDF \
                     couldn't remove all the earlier ones, so they could still be offered after \
                     a crash:\n\n{}\n\nDelete them yourself, or LimarePDF tries again the next \
                     time it starts.",
                    list.join("\n")
                ),
                file: first,
            };
        }
    }

    /// Shows the file the active tab's leftover notice names.
    pub(super) fn show_leftover(&mut self) {
        let file = self
            .tabs
            .get(self.active)
            .and_then(|t| t.copy.leftovers.first().cloned());
        if let Some(f) = file {
            self.show_file(&f);
        }
    }

    /// Shows `path` in the system's file manager ([`crate::launch::show_in_folder`]).
    pub(super) fn show_file(&mut self, path: &Path) {
        if let Err(e) = crate::launch::show_in_folder(path) {
            self.status = format!("Couldn't show {}: {e}", path.display());
        }
    }

    /// After tab `i` was saved: its recovery copy goes, and a restored tab's copy in the
    /// crashed session too (section 7). A save not `confirmed` on disk keeps the tab's
    /// recovery copy, which still holds its edits if a power cut undoes the save; the file
    /// is the new one all the same, so the restored tab's copy goes (decision D7).
    pub(super) fn saved_copy(&mut self, i: usize, confirmed: bool) {
        let Some(t) = self.tabs.get_mut(i) else {
            return;
        };
        if let Some(q) = &self.rescue.queue {
            if t.copy.asked && confirmed {
                q.remove(TabId(t.id));
            }
        }
        t.copy.told = false;
        t.drop_banner(BannerKind::NoCopies);
        if let Some(r) = t.recovered.take() {
            t.drop_banner(BannerKind::Recovered);
            self.release(&r);
        }
    }

    /// After Undo or Redo in tab `i`: back to the document as saved or opened, its recovery
    /// copy goes, as after a save, since what it held was undone (#394).
    pub(super) fn back_as_saved(&mut self, i: usize) {
        if self.tabs.get(i).is_some_and(|t| !t.dirty) {
            self.saved_copy(i, true);
        }
    }

    /// After a tab was closed (or replaced by its signed version): the same.
    pub(super) fn closed_copy(&mut self, t: &Tab) {
        if let Some(q) = &self.rescue.queue {
            if t.copy.asked {
                q.remove(TabId(t.id));
            }
        }
        if let Some(r) = &t.recovered {
            self.release(r);
        }
    }

    /// Deletes the copy a restored tab came from, and lets its session go when nothing in
    /// it is restored or offered any more.
    fn release(&mut self, r: &Recovered) {
        let Some(s) = self
            .rescue
            .found
            .iter()
            .position(|s| s.crashed.dir == r.session)
        else {
            return;
        };
        let src = &mut self.rescue.found[s];
        src.restored.retain(|t| *t != r.tab);
        if let Some(i) = src.crashed.docs.iter().position(|d| d.tab == r.tab) {
            if let Err(e) = src.crashed.discard(i) {
                self.status = format!("Couldn't delete a recovery copy: {e}");
            }
        }
        if !self.rescue.asking && src.restored.is_empty() {
            self.rescue.found.remove(s);
        }
    }

    /// The restore window, while open (section 7).
    pub(super) fn restore_window(&mut self, ctx: &egui::Context) {
        if !self.rescue.asking {
            return;
        }
        let mut rows = Vec::new();
        let mut offers = Vec::new();
        for (s, src) in self.rescue.found.iter().enumerate() {
            for d in &src.crashed.docs {
                if !src.restored.contains(&d.tab) {
                    rows.push((s, d.tab));
                    offers.push(offer(d, src.broken.get(&d.tab), src.crashed.keep_until));
                }
            }
        }
        if offers.is_empty() {
            return self.close_restore(ctx);
        }
        let (show, i) = match dlg::restore(ctx, &offers) {
            RestoreOut::Open => return,
            RestoreOut::NotNow => return self.close_restore(ctx),
            RestoreOut::Restore(i) => return self.restore_copy(ctx, rows[i].0, rows[i].1),
            RestoreOut::ShowFile(i) => (true, i),
            RestoreOut::Discard(i) => (false, i),
        };
        let (s, tab) = rows[i];
        let crashed = &mut self.rescue.found[s].crashed;
        let Some(i) = crashed.docs.iter().position(|d| d.tab == tab) else {
            return;
        };
        if show {
            if let Some(f) = crashed.file(i) {
                self.show_file(&f);
            }
        } else if let Err(e) = crashed.discard(i) {
            self.status = format!("Couldn't delete a recovery copy: {e}");
        }
    }

    /// Opens copy `tab` of session `s` as a new, unsaved tab (section 7).
    fn restore_copy(&mut self, ctx: &egui::Context, s: usize, tab: TabId) {
        let src = &mut self.rescue.found[s];
        let Some(i) = src.crashed.docs.iter().position(|d| d.tab == tab) else {
            return;
        };
        let Ok(desc) = src.crashed.docs[i].state.clone() else {
            return;
        };
        let opened = src.crashed.read(i).and_then(|bytes| {
            crate::guard(|| Pdf::from_bytes(&bytes, None))
                .map_err(|e| format!("it doesn't open ({e:#})"))
        });
        let pdf = match opened {
            Ok(p) => p,
            Err(why) => {
                src.broken.insert(tab, why);
                return;
            }
        };
        let session = src.crashed.dir.clone();
        if !self.add_tab(ctx, pdf, None, None, true) {
            return;
        }
        self.rescue.found[s].restored.push(tab);
        let t = &mut self.tabs[self.active];
        let name = desc
            .info
            .original
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| desc.info.title.clone());
        let name = name.strip_suffix(" (recovered)").unwrap_or(&name);
        t.label = Some(format!("{} (recovered)", display_line(name, 120)));
        // Its copy is the one it was restored from, which stays until it is saved or
        // closed.
        t.copy.copied = Some(t.revision);
        let signed = t.pdf.signature_count() > 0;
        t.show_banner(banners::recovered(&local_time(desc.time), signed));
        t.recovered = Some(Recovered {
            session,
            tab,
            original: desc.info.original,
        });
    }

    /// The restore window closed: copies not restored stay for the next start, and the
    /// files from the command line open now.
    fn close_restore(&mut self, ctx: &egui::Context) {
        self.rescue.asking = false;
        self.rescue.found.retain(|s| !s.restored.is_empty());
        if let Some((files, page)) = self.rescue.startup.take() {
            self.open_startup(ctx, files, page);
        }
        self.open_incoming(ctx);
    }

    /// Opens the files the system asked to open (Finder on macOS, BUG-28) as the command
    /// line's are, waiting as they do while the restore window is open.
    pub(super) fn open_incoming(&mut self, ctx: &egui::Context) {
        if self.rescue.asking {
            return;
        }
        let (files, unread) = self.incoming.take();
        match unread {
            0 => {}
            1 => self.show(Dialog::Message(
                CANNOT_OPEN.into(),
                "A file sent to LimarePDF to open couldn't be found.".into(),
            )),
            n => self.show(Dialog::Message(
                CANNOT_OPEN_SEVERAL.into(),
                format!("{n} files sent to LimarePDF to open couldn't be found."),
            )),
        }
        if !files.is_empty() {
            self.open_startup(ctx, files, None);
        }
    }

    /// At a normal exit: this session's copies and folder go, and so do the copies restored
    /// tabs came from (quitting closes them). Copies only offered stay for the next start.
    pub(super) fn end_recovery(&mut self) {
        self.rescue.asking = false;
        let restored: Vec<Recovered> = self
            .tabs
            .iter()
            .filter_map(|t| t.recovered.clone())
            .collect();
        for r in &restored {
            self.release(r);
        }
        self.rescue.found.clear();
        if let Some(q) = self.rescue.queue.take() {
            if let Err(e) = q.finish().end() {
                eprintln!("limarepdf: {e}");
            }
        }
    }

    /// At an exit nobody was asked about with work unsaved (the system ending the app):
    /// the copies written so far stay for the next start to offer, as after a crash, and so
    /// do those restored tabs came from (#437). A copy being written is finished first.
    pub(super) fn leave_recovery(&mut self) {
        if let Some(q) = self.rescue.queue.take() {
            drop(q.finish());
        }
    }
}

/// The app's recovery tests (the design's section 9, stage R2), on the store's model disk.
#[cfg(test)]
mod tests;
