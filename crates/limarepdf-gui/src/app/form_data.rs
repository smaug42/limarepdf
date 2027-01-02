//! Form data (#233, #428): Import form data from a file chosen or dropped on the window,
//! filling the active tab's form in (from a sheet's row chosen when it holds several),
//! Export form data, and Gather form data's background job writing a sheet from many forms.

use super::{file_said, not_confirmed, plural, App, Dialog, Job, Loaded, Owner, NOT_CONFIRMED};
use crate::actions::{self, Act};
use crate::dialogs as dlg;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// A form data file (FDF, XFDF, #233) or a sheet (CSV, tab-delimited text, #428) by its name's
/// ending.
pub(super) fn is_form_data(p: &Path) -> bool {
    (p.extension().and_then(|e| e.to_str()))
        .and_then(limarepdf_core::DataFormat::from_extension)
        .is_some()
}

/// The titles of Import and Export form data's messages (#233).
const FORM_DATA_IN: &str = "Import form data";
const FORM_DATA_OUT: &str = "Export form data";

/// A form data format as a file chooser's filter names it.
fn data_filter(f: limarepdf_core::DataFormat) -> String {
    use limarepdf_core::DataFormat;
    match f {
        DataFormat::Fdf | DataFormat::Xfdf => format!("{} form data", f.name()),
        DataFormat::Csv => "CSV spreadsheet".into(),
        DataFormat::Text => "Tab-delimited text".into(),
    }
}

/// Title of Gather form data's background job and its messages (#428): its progress and
/// Cancel in the status bar ([`GatheringJob`]).
pub(super) const GATHER_JOB: &str = "Gather form data";

/// Gather form data's job under way (#428): how many of its files are read, and its Cancel.
/// It belongs to no tab: the sheet is written whatever is open.
pub(super) struct GatheringJob {
    pub(super) job: u64,
    files: usize,
    done: Arc<AtomicUsize>,
    pub(super) stop: Arc<AtomicBool>,
}

impl GatheringJob {
    /// What the status bar says of it.
    pub(super) fn said(&self) -> String {
        let files = plural(self.files, "1 file", "{n} files");
        let done = self.done.load(Ordering::Relaxed);
        format!("Gathering form data: {done} of {files}")
    }
}

/// Import form data's question about a sheet of several rows (#428), and the sheet.
pub(super) struct SheetRowAsk {
    pub(super) choice: dlg::SheetRow,
    pub(super) sheet: limarepdf_core::Sheet,
}

impl App {
    /// Choose a form data file and fill the active tab's form in from it (#233), starting at
    /// the file a button names, `named`, if it names one (#401).
    pub(super) fn choose_form_data(&mut self, ctx: &egui::Context, named: Option<&str>) {
        let t = &self.tabs[self.active];
        let mut d = Self::chooser_for(Some(t), self.settings.folder.as_deref()).add_filter(
            "Form data (FDF, XFDF, CSV, tab-delimited text)",
            &["fdf", "xfdf", "csv", "txt"],
        );
        // The file a button names (#401), by its name alone: the chooser starts there.
        let named = named.and_then(|n| Path::new(n.trim()).file_name()?.to_str());
        if let Some(name) = named.filter(|n| !n.is_empty()) {
            d = d.set_file_name(name);
        }
        if let Some(path) = Self::pick_file(d) {
            self.import_form_data(ctx, &path);
        }
    }

    /// Form data files dropped on the window fill the active tab's form in, as Import form
    /// data… does (#233): one file at a time, and said why not when the command can't run.
    pub(super) fn drop_form_data(&mut self, ctx: &egui::Context, files: &[PathBuf]) {
        let import = actions::get(Act::ImportFormData);
        let c = self.state(ctx);
        let [file] = files else {
            self.dialog = Dialog::Message(
                FORM_DATA_IN.into(),
                "Drop one form data file at a time: a form is filled in from one file.".into(),
            );
            return;
        };
        if !(import.enabled)(&c) {
            // A sheet goes by its name, which other text has too (#428).
            let sheet = (file.extension().and_then(|e| e.to_str()))
                .and_then(limarepdf_core::DataFormat::from_extension)
                .is_some_and(limarepdf_core::DataFormat::is_sheet);
            let what = match sheet {
                true => format!(
                    "If \u{201c}{}\u{201d} holds form data (a row of field names, then rows of \
                     values), it fills in a form.",
                    file_said(file)
                ),
                false => format!(
                    "\u{201c}{}\u{201d} holds form data, which fills in a form.",
                    file_said(file)
                ),
            };
            self.dialog = Dialog::Message(
                FORM_DATA_IN.into(),
                format!("{what} {}", actions::why_not(&c, import)),
            );
            return;
        }
        // What is being typed goes in first, as for any command that uses the document.
        if self.tabs[self.active].keep_typing(ctx) {
            self.import_form_data(ctx, file);
        }
    }

    /// Fill the active tab's form in from the form data file at `path` (#233): every value
    /// that fits, as one undo step. A message then names each value not filled in and why,
    /// and what the file held besides values. Nothing changes when no value fits. A sheet
    /// (#428) fills it in from its row of values; of several, the one chosen in a list first.
    pub(super) fn import_form_data(&mut self, ctx: &egui::Context, path: &Path) {
        use limarepdf_core::DataFile;
        use std::io::Read;
        let name = file_said(path);
        let mut bytes = Vec::new();
        let ext = path.extension().and_then(|e| e.to_str());
        let read = std::fs::File::open(path)
            .and_then(|f| {
                // One byte past the most read, so a larger file is refused as one.
                let most = limarepdf_core::MAX_DATA_BYTES as u64 + 1;
                f.take(most).read_to_end(&mut bytes)
            })
            .map_err(anyhow::Error::from)
            .and_then(|_| limarepdf_core::read_data_file(&bytes, ext));
        let sheet = match read {
            Ok(DataFile::Values(_, data)) => return self.fill_in_from(ctx, &name, None, &data),
            Ok(DataFile::Sheet(_, sheet)) => sheet,
            Err(e) => {
                self.dialog = Dialog::Message(
                    FORM_DATA_IN.into(),
                    format!(
                        "\u{201c}{name}\u{201d} couldn't be imported: {}\n\nNothing was changed.",
                        limarepdf_core::display_line(&format!("{e:#}"), 400)
                    ),
                );
                return;
            }
        };
        match sheet.rows.len() {
            0 => {
                self.dialog = Dialog::Message(
                    FORM_DATA_IN.into(),
                    format!(
                        "\u{201c}{name}\u{201d} holds no form values: a sheet's first row names \
                         the fields, and each row below it holds a form's values. Nothing was \
                         changed."
                    ),
                );
            }
            1 => {
                let data = self.tabs[self.active].pdf.sheet_row(&sheet, 0);
                self.fill_in_from(ctx, &name, None, &data);
            }
            n => {
                let labels = (0..n).map(|i| sheet.label(i)).collect();
                let choice = dlg::SheetRow::new(name, labels);
                let ask = SheetRowAsk { choice, sheet };
                self.dialog = Dialog::SheetRow(self.asked(), Box::new(ask));
            }
        }
    }

    /// Fill the active tab's form in from `data`, read from the file named `name` (its row
    /// `row` when a sheet's of several), as [`Self::import_form_data`] says.
    pub(super) fn fill_in_from(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        row: Option<usize>,
        data: &limarepdf_core::FormData,
    ) {
        // How the messages name it, in a sentence and starting one.
        let quoted = format!("\u{201c}{name}\u{201d}");
        let (from, from_start) = match row {
            None => (quoted.clone(), quoted),
            Some(r) => (
                format!("row {} of \u{201c}{name}\u{201d}", r + 1),
                format!("Row {} of \u{201c}{name}\u{201d}", r + 1),
            ),
        };
        let t = &mut self.tabs[self.active];
        t.ed.form.clear_focus();
        let mut done = None;
        let changed = t.edit_form(ctx, |p| {
            let report = p.import_form_data(data, true)?;
            let none = report.filled == 0;
            done = Some(report);
            // Nothing filled in is nothing changed: put back, with no undo step.
            if none {
                anyhow::bail!("nothing was filled in");
            }
            Ok(())
        });
        let failed = t.error.take();
        let report = match (changed, done) {
            (true, Some(r)) => r,
            (false, Some(r)) if r.filled == 0 => r,
            _ => {
                if let Some(e) = failed {
                    self.dialog = Dialog::Message(
                        FORM_DATA_IN.into(),
                        format!("{from_start} couldn't be imported: {e}\n\nNothing was changed."),
                    );
                }
                return;
            }
        };
        let problems = report.problems();
        let left_out = data.left_out.sentences();
        let filled = plural(report.filled, "1 field", "{n} fields");
        if problems.is_empty() && left_out.is_empty() && report.filled > 0 {
            t.notice = Some(format!("Filled in {filled} from {from}"));
            return;
        }
        let mut text = match report.filled {
            0 if problems.is_empty() && data.values.is_empty() => {
                format!("{from_start} holds no form values. Nothing was changed.")
            }
            0 if problems.is_empty() => {
                format!("The form already holds the values in {from}. Nothing was changed.")
            }
            0 => format!("Nothing was filled in from {from}."),
            _ => format!("Filled in {filled} from {from}."),
        };
        if !problems.is_empty() {
            const SHOWN: usize = 12;
            text += &plural(
                problems.len(),
                " 1 value wasn't filled in:",
                " {n} values weren't filled in:",
            );
            for p in problems.iter().take(SHOWN) {
                text += &format!("\n• {p}");
            }
            if problems.len() > SHOWN {
                text += &format!("\n• and {} more", problems.len() - SHOWN);
            }
        }
        for said in left_out {
            text += &format!("\n\n{said}");
        }
        if report.filled > 0 {
            text += "\n\nUndo takes the whole import back.";
        }
        self.dialog = Dialog::Message(FORM_DATA_IN.into(), text);
    }

    /// Save the active tab's form values as a form data file (#233): in the format last
    /// written, FDF the first time, unless the name chosen ends in another's extension: FDF,
    /// XFDF, or a sheet (CSV, tab-delimited text, #428).
    pub(super) fn export_form_data(&mut self) {
        use limarepdf_core::DataFormat;
        let t = &self.tabs[self.active];
        // Named by its file's name alone, as other apps look for it beside the data.
        let file = (t.path.as_ref())
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        let data = match t.pdf.form_data(file.as_deref()) {
            Ok(data) => data,
            Err(e) => {
                self.dialog = Dialog::Message(FORM_DATA_OUT.into(), format!("{e:#}"));
                return;
            }
        };
        let last = self.settings.form_data_format;
        let mut d = Self::chooser_for(Some(t), self.settings.folder.as_deref());
        // The last written first, then the rest.
        use DataFormat::{Csv, Fdf, Text, Xfdf};
        let all = [Fdf, Xfdf, Csv, Text];
        for f in std::iter::once(last).chain(all.into_iter().filter(|&f| f != last)) {
            d = d.add_filter(data_filter(f), &[f.extension()]);
        }
        let d = d.set_file_name(format!("{}.{}", t.stem("form"), last.extension()));
        let Some(chosen) = Self::save_as(d) else {
            return;
        };
        let path = match Self::with_extension(chosen, last.extension()) {
            Ok(path) => path,
            Err(why) => {
                self.dialog = Dialog::Message("Already there".into(), why);
                return;
            }
        };
        if let Some((title, why)) = self.conflict(&path, self.tabs[self.active].id, false) {
            self.dialog = Dialog::Message(title.into(), why);
            return;
        }
        let format = (path.extension().and_then(|e| e.to_str()))
            .and_then(DataFormat::from_extension)
            .unwrap_or(last);
        let written = limarepdf_core::write_form_data(&data, format).and_then(|w| {
            limarepdf_core::write_file(&path, &w.bytes)?;
            Ok(w)
        });
        let w = match written {
            Ok(w) => w,
            Err(e) if not_confirmed(&e) => {
                self.dialog = Dialog::Message("Saved, not confirmed".into(), NOT_CONFIRMED.into());
                return;
            }
            Err(e) => {
                self.dialog =
                    Dialog::Message("Export failed".into(), format!("{}: {e:#}", path.display()));
                return;
            }
        };
        self.settings.form_data_format = format;
        self.settings.save();
        let values = plural(
            data.values.len() - w.left_out.len(),
            "1 field value",
            "{n} field values",
        );
        self.status = format!("Exported {values} to {}", path.display());
        if !w.left_out.is_empty() {
            let mut text = format!(
                "Exported {values} to \u{201c}{}\u{201d}. {}",
                file_said(&path),
                plural(
                    w.left_out.len(),
                    "1 field was left out:",
                    "{n} fields were left out:"
                )
            );
            for (name, why) in &w.left_out {
                text += &format!(
                    "\n• \u{201c}{}\u{201d}: {why}",
                    limarepdf_core::display_line(name, 80)
                );
            }
            self.dialog = Dialog::Message(FORM_DATA_OUT.into(), text);
        }
    }

    /// Gather form data… (#428): the filled-in forms to gather chosen (PDFs, FDF and XFDF
    /// files), then whether into a new sheet or one to add to.
    pub(super) fn choose_forms_to_gather(&mut self) {
        let t = self.tabs.get(self.active);
        let d = Self::chooser_for(t, self.settings.folder.as_deref())
            .add_filter("Filled-in forms (PDF, FDF, XFDF)", &["pdf", "fdf", "xfdf"]);
        if let Some(files) = Self::pick_files(d).filter(|f| !f.is_empty()) {
            self.dialog = Dialog::GatherInto(files);
        }
    }

    /// A chooser of a sheet for `files`, starting in the first's folder.
    fn beside(files: &[PathBuf]) -> rfd::FileDialog {
        let folder = files.first().and_then(|f| Some(f.parent()?.to_path_buf()));
        Self::chooser_starting(Self::first_there(folder.as_slice()))
    }

    /// The new sheet to gather `files` into, chosen in the save chooser, then gathering
    /// started: CSV, unless the last form data exported was tab-delimited text.
    pub(super) fn gather_into_new(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        use limarepdf_core::DataFormat;
        let (first, other) = match self.settings.form_data_format {
            DataFormat::Text => (DataFormat::Text, DataFormat::Csv),
            _ => (DataFormat::Csv, DataFormat::Text),
        };
        let d = Self::beside(&files)
            .add_filter(data_filter(first), &[first.extension()])
            .add_filter(data_filter(other), &[other.extension()])
            .set_file_name(format!("form data.{}", first.extension()));
        let Some(chosen) = Self::save_as(d) else {
            return;
        };
        match Self::with_extension(chosen, first.extension()) {
            Ok(path) => self.start_gathering(ctx, files, path, true),
            Err(why) => self.dialog = Dialog::Message("Already there".into(), why),
        }
    }

    /// The sheet to add `files`' rows to, chosen, then gathering started.
    pub(super) fn gather_onto(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        let sheets = ["csv", "txt"];
        let d = Self::beside(&files).add_filter("Sheets (CSV, tab-delimited text)", &sheets);
        if let Some(path) = Self::pick_file(d) {
            self.start_gathering(ctx, files, path, false);
        }
    }

    /// Gathers `files`' values into the sheet at `sheet` (`new`: in place of any file there;
    /// else added to it) in the background, with or without a document open: how many files
    /// are read and Cancel in the status bar, a message when it ends. The sheet is claimed
    /// until then (S1-03), and written at the end alone, so cancelling writes nothing;
    /// quitting waits for it.
    fn start_gathering(
        &mut self,
        ctx: &egui::Context,
        files: Vec<PathBuf>,
        sheet: PathBuf,
        new: bool,
    ) {
        use limarepdf_core::Gathering;
        if let Some(why) = self.export_conflict(&sheet) {
            self.dialog = Dialog::Message(GATHER_JOB.into(), why);
            return;
        }
        self.jobs_made += 1;
        let job = self.jobs_made;
        self.destinations
            .claim(std::slice::from_ref(&sheet), Owner::Job { id: job });
        let done = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (told, asked) = (done.clone(), stop.clone());
        let (tx, repaint) = (self.tx.clone(), ctx.clone());
        #[cfg(test)]
        let gate = self.job_gate.take();
        let (count, path) = (files.len(), sheet.clone());
        let thread = std::thread::spawn(move || {
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            let stopped = || asked.load(Ordering::Relaxed);
            let result = crate::guard(|| {
                let mut g = match new {
                    true => Gathering::new(&path)?,
                    false => Gathering::onto(&path)?,
                };
                for f in &files {
                    if stopped() {
                        return Ok(None);
                    }
                    g.add_file(f, None);
                    told.fetch_add(1, Ordering::Relaxed);
                    repaint.request_repaint();
                }
                if stopped() {
                    return Ok(None);
                }
                g.write().map(Some)
            });
            let _ = tx.send(Loaded::Gathered {
                job,
                sheet: path,
                result,
            });
            repaint.request_repaint();
        });
        self.jobs.push(Job {
            id: job,
            title: GATHER_JOB,
            name: file_said(&sheet),
            writes: true,
            holds: None,
            stop_ok: false,
            thread: Some(thread),
        });
        self.gathering = Some(GatheringJob {
            job,
            files: count,
            done,
            stop,
        });
    }

    /// What Gather form data did, said (#428): the forms gathered and the files left out,
    /// with Show file for the sheet. Cancelled, the status bar says nothing was written.
    pub(super) fn gathered(
        &mut self,
        sheet: PathBuf,
        result: anyhow::Result<Option<limarepdf_core::Gathered>>,
    ) {
        use limarepdf_core::display_line;
        let name = file_said(&sheet);
        let done = match result {
            Ok(Some(done)) => done,
            Ok(None) => {
                self.status = format!(
                    "Gathering form data was cancelled: \u{201c}{name}\u{201d} wasn't written."
                );
                return;
            }
            Err(e) if not_confirmed(&e) => {
                self.show(Dialog::Message(
                    "Saved, not confirmed".into(),
                    NOT_CONFIRMED.into(),
                ));
                return;
            }
            Err(e) => {
                let why = display_line(&format!("{e:#}"), 400);
                self.show(Dialog::Message(
                    GATHER_JOB.into(),
                    format!("The forms weren't gathered: {why}\n\nNothing was written."),
                ));
                return;
            }
        };
        let mut text = match done.written {
            true => format!(
                "Gathered {} into \u{201c}{name}\u{201d}, which holds {}.",
                plural(done.added, "1 form", "{n} forms"),
                plural(done.rows, "1 row", "{n} rows")
            ),
            false => {
                format!("No form's values were gathered, so \u{201c}{name}\u{201d} wasn't written.")
            }
        };
        if !done.left_out.is_empty() {
            const SHOWN: usize = 12;
            let n = done.left_out.len();
            text += &plural(n, " 1 file was left out:", " {n} files were left out:");
            for (file, why) in done.left_out.iter().take(SHOWN) {
                let (file, why) = (display_line(file, 80), display_line(why, 200));
                text += &format!("\n• \u{201c}{file}\u{201d}: {why}");
            }
            if n > SHOWN {
                text += &format!("\n• and {} more", n - SHOWN);
            }
        }
        self.show(match done.written {
            true => Dialog::FileMessage {
                title: GATHER_JOB.into(),
                text,
                file: sheet,
            },
            false => Dialog::Message(GATHER_JOB.into(), text),
        });
    }
}
