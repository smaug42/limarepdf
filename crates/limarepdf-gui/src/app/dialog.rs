//! The app's dialogs: the questions and messages it shows one at a time ([`Dialog`]), the
//! tab each is about as it was when asked ([`Asked`]), what closing or quitting does once a
//! save is done ([`Closing`]), and drawing the dialog open and acting on its answer. Their
//! shared look is `crate::dialogs`.

use super::{
    button_import_text, flattened_notice, language_names, plural, want_papers, App, AppendForms,
    Excerpt, ImageExport, PermissionsAsk, PicturesTo, PrintFields, ReplacingAll, SaveDisallowed,
    SheetRowAsk, SplitFiles, Unlock, GATHER_JOB, PRINT_JOB, RECOVERED, REDUCE_JOB,
};
use crate::about;
use crate::actions::Act;
use crate::banners::Kind as BannerKind;
use crate::dialogs::{self as dlg, Ask, Btn, Choice, Outcome, Shell};
use crate::digital;
use crate::editor::Action as EdAction;
use crate::fields;
use crate::menu;
use crate::opened::WARNING;
use crate::tab::{State, Tab};
use eframe::egui;
use limarepdf_core::{disk, parse_page_range, print};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Files about to be written, replacing files of the same names.
#[derive(Clone)]
pub(super) enum Replacing {
    Images(ImageExport),
    Split(SplitFiles),
    Pictures(PicturesTo),
}

impl Replacing {
    fn dir(&self) -> &Path {
        match self {
            Replacing::Images(e) => &e.dir,
            Replacing::Split(s) => &s.dir,
            Replacing::Pictures(p) => &p.dir,
        }
    }
}

/// The tab a question is about, as it was when asked. The answer acts on that tab only
/// while it is open and unchanged ([`App::still`]): work in the background, such as a file
/// finishing opening, goes on while a question is open.
pub(super) struct Asked {
    pub(super) tab: u64,
    /// Boxed, to keep [`Dialog`] small.
    pub(super) state: Box<State>,
}

impl Asked {
    pub(super) fn of(t: &Tab) -> Self {
        Self {
            tab: t.id,
            state: Box::new(t.state()),
        }
    }
}

/// Apply redactions or Remove hidden information answered (PB-163): run on the window's
/// thread once the status bar's busy sign for it is on screen ([`App::remove_now`]).
pub(super) struct Removing {
    pub(super) asked: Asked,
    /// The kinds of hidden information to remove; none for the redactions.
    pub(super) hidden: Option<Vec<limarepdf_core::Hidden>>,
    /// The frame it was answered in; the next one shows the sign.
    pub(super) frame: u64,
}

impl Removing {
    /// The busy sign's text, with the frame it was answered in.
    pub(super) fn sign(&self) -> (u64, &'static str) {
        let text = match self.hidden {
            Some(_) => "Removing hidden information…",
            None => "Applying redactions…",
        };
        (self.frame, text)
    }
}

/// Closing a tab, or quitting, with Save chosen for a document (ENH-01): what happens once
/// its save is done ([`App::close_step`]). A save cancelled, refused or failed, or not
/// confirmed on disk, leaves the document open with its changes, and closing or quitting
/// stops.
pub(super) enum Closing {
    /// Tab `tab` closes once saved, and the tab `front` was in front comes back.
    Tab { tab: u64, front: Option<u64> },
    /// Quitting: once `saving` is saved, each of `rest` still unsaved is asked about in
    /// turn, and then the app quits. Nothing closes before that, so stopping keeps every
    /// document open.
    Quit {
        saving: Option<u64>,
        rest: VecDeque<u64>,
    },
}

impl Closing {
    /// The tab whose save it waits for.
    pub(super) fn saved(&self) -> Option<u64> {
        match self {
            Closing::Tab { tab, .. } => Some(*tab),
            Closing::Quit { saving, .. } => *saving,
        }
    }
}

/// The dialogs left: settings live in the inspector.
pub(super) enum Dialog {
    None,
    /// The password for a file being opened, reloaded into a tab, or appended to one.
    Password(dlg::Password, Unlock),
    /// Signing waits for a protected document's permissions password (#251).
    PermissionsPassword(Box<PermissionsAsk>),
    Message(String, String),
    /// Save, or discard, a document's changes before closing it (`true`: before quitting)?
    ConfirmClose(Asked, bool),
    /// Quit with several documents unsaved: go through them, or discard them all?
    ConfirmQuit,
    /// Export or split would replace this many files.
    ConfirmReplace(Asked, Replacing, usize),
    ConfirmFlatten(Asked),
    ConfirmFlattenAnnots(Asked),
    /// Save (`true`: as a new file) by writing the whole file, which breaks the
    /// document's signatures? With why the edits can't be added after what was signed.
    ConfirmSaveSigned(Asked, bool, String),
    /// Save over a file that was repaired to open it: replace it, or save as a new file.
    ConfirmSaveRepaired(Asked),
    /// Save edits the document's signatures don't allow?
    ConfirmSaveDisallowed(Box<SaveDisallowed>),
    /// Remove everything under this many redaction marks?
    ConfirmApplyRedactions(Asked, usize),
    /// Draw this many fill-and-sign items into the pages?
    ConfirmFinishSigning(Asked, usize),
    RemoveHidden(Asked, dlg::RemoveHidden),
    /// Reduce file size, with its preview (ENH-19).
    ReduceSize(Asked, Box<dlg::Reduce>),
    /// Copy fields to other pages: which pages, and how (#402).
    CopyFields(Asked, Box<dlg::CopyFields>),
    /// Detect fields: on which pages (#234).
    DetectFields(Asked, Box<dlg::DetectFields>),
    /// Save (`true`: as a new file) with this many redaction marks not yet applied?
    ConfirmSaveMarks(Asked, bool, usize),
    Print(Asked, Box<dlg::Print>),
    /// Print with fields whose values won't show on paper?
    ConfirmPrintFields(Box<PrintFields>),
    /// Add pages with their form fields drawn onto them?
    ConfirmAppendForms(Box<AppendForms>),
    SaveSelection(Asked, dlg::Layout),
    /// Open this web or email address from a link?
    OpenLink(String),
    /// Open the file a file attachment holds, named so, with the system's app for it (#245)?
    /// Asked every time (the plan's Q2).
    OpenAttached(Asked, String, (u32, u16)),
    /// A button fills the form in from a form data file it names (#401): choose the file?
    ButtonImport(Asked, String),
    /// A button would send the form (#401): save it to send it yourself, or copy the address?
    ButtonSend(Asked, Box<limarepdf_core::Sending>),
    /// Insert link, or Edit link (ENH-17): where the link goes and how it looks.
    Link(Asked, Box<dlg::LinkAsk>),
    /// The name for comments, being edited.
    CommentName(String),
    /// The lists of redaction codes of your own, being edited (#253).
    RedactionCodes(Box<crate::redact_codes::CodesEdit>),
    /// More metadata (#255): the document's XMP fields, being edited.
    MoreMetadata(Asked, Box<crate::more_metadata::MetaEdit>),
    /// A pattern of your own for Search to find, being made (#254).
    AddPattern(Box<crate::own_patterns::PatternAsk>),
    /// Settings (ENH-49), as chosen so far.
    Settings(Box<dlg::Prefs>),
    About(about::Page),
    /// A message about a file, with Show file for it (or its folder): a recovery copy, or a
    /// sheet form data was gathered into (#428).
    FileMessage {
        title: String,
        text: String,
        file: PathBuf,
    },
    /// Import form data from a sheet of several rows (#428): which row?
    SheetRow(Asked, Box<SheetRowAsk>),
    /// Gather these forms' values (#428): into a new sheet, or one to add to?
    GatherInto(Vec<PathBuf>),
    /// Sign a recovered copy of a signed document, which writes the whole file?
    ConfirmSignRecovered(Asked),
    /// Saving would replace a file another app or tab changed since the tab read or saved
    /// it, now as this version: Save as, reload, or replace it (BUG-06)?
    ConfirmStale(Asked, Box<disk::Version>),
    /// Reload the file, losing the unsaved changes?
    ConfirmReload(Asked),
    /// Replace every match as reviewed, or those that fit (NEW-04b)?
    ConfirmReplaceAll(Box<ReplacingAll>),
    /// Quit, stopping the jobs that only change a document (PB-88)? The question, and
    /// whether the unsaved documents were already asked about (then Quit now quits).
    ConfirmStopTasks(String, bool),
}

impl Dialog {
    /// The tab the dialog is about, if it is about one: what names its file under the title
    /// and what a save finishing carries over. Every dialog is named, so a new one has to
    /// say (More metadata was left out of the lists this replaced, and lost its edits).
    pub(super) fn asked_mut(&mut self) -> Option<&mut Asked> {
        match self {
            Dialog::ConfirmClose(a, _)
            | Dialog::ConfirmReplace(a, ..)
            | Dialog::ConfirmFlatten(a)
            | Dialog::ConfirmFlattenAnnots(a)
            | Dialog::ConfirmSaveSigned(a, ..)
            | Dialog::ConfirmSaveRepaired(a)
            | Dialog::ConfirmApplyRedactions(a, _)
            | Dialog::ConfirmFinishSigning(a, _)
            | Dialog::RemoveHidden(a, _)
            | Dialog::ReduceSize(a, _)
            | Dialog::CopyFields(a, _)
            | Dialog::DetectFields(a, _)
            | Dialog::ConfirmSaveMarks(a, ..)
            | Dialog::Print(a, _)
            | Dialog::SaveSelection(a, _)
            | Dialog::Link(a, _)
            | Dialog::ConfirmSignRecovered(a)
            | Dialog::ConfirmStale(a, _)
            | Dialog::ButtonImport(a, _)
            | Dialog::ButtonSend(a, _)
            | Dialog::SheetRow(a, _)
            | Dialog::OpenAttached(a, ..)
            | Dialog::MoreMetadata(a, _)
            | Dialog::ConfirmReload(a) => Some(a),
            Dialog::ConfirmSaveDisallowed(s) => Some(&mut s.asked),
            Dialog::PermissionsPassword(q) => Some(&mut q.asked),
            Dialog::ConfirmPrintFields(q) => Some(&mut q.asked),
            Dialog::ConfirmAppendForms(q) => Some(&mut q.asked),
            Dialog::ConfirmReplaceAll(q) => Some(&mut q.asked),
            Dialog::None
            | Dialog::Password(..)
            | Dialog::Message(..)
            | Dialog::ConfirmQuit
            | Dialog::OpenLink(_)
            | Dialog::CommentName(_)
            | Dialog::RedactionCodes(_)
            | Dialog::AddPattern(_)
            | Dialog::Settings(_)
            | Dialog::About(_)
            | Dialog::FileMessage { .. }
            | Dialog::GatherInto(_)
            | Dialog::ConfirmStopTasks(..) => None,
        }
    }

    /// Whether it is a question about saving a document, so one waiting while the window's
    /// close request is asked about: closing goes on only once it is answered.
    pub(super) fn saving(&self) -> bool {
        matches!(
            self,
            Dialog::ConfirmClose(..)
                | Dialog::ConfirmStale(..)
                | Dialog::ConfirmSaveRepaired(_)
                | Dialog::ConfirmSaveMarks(..)
                | Dialog::ConfirmSaveSigned(..)
                | Dialog::ConfirmSaveDisallowed(_)
        )
    }

    /// Whether it is a question quitting asks.
    pub(super) fn quitting(&self) -> bool {
        matches!(
            self,
            Dialog::ConfirmQuit | Dialog::ConfirmClose(_, true) | Dialog::ConfirmStopTasks(..)
        )
    }
}

impl App {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        self.next_dialog();
        let mut dialog = std::mem::replace(&mut self.dialog, Dialog::None);
        let mut done = false;
        // The document a question is about, named under its title.
        let file = dialog
            .asked_mut()
            .and_then(|a| self.tabs.iter().find(|t| t.id == a.tab))
            .map(Tab::title);
        let file = file.as_deref();
        // The paper sizes of the printer chosen in Print, once it is known: those found
        // earlier in the session, else asked for.
        if let Dialog::Print(_, s) = &mut dialog {
            let (known, kept) = (&self.papers_known, &self.settings.print_papers);
            want_papers(&mut self.searches, &self.tx, ctx, known, kept, s);
        }
        match &mut dialog {
            Dialog::None => done = true,
            Dialog::About(page) => done = about::show(ctx, page),
            Dialog::Message(title, text) => done = dlg::message(ctx, title, text) != Outcome::Open,
            Dialog::CommentName(name) => match dlg::comment_name(ctx, name) {
                Outcome::Apply => {
                    self.settings.author = Some(name.trim().to_string());
                    self.settings.save();
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::AddPattern(ask) => {
                let taken: Vec<String> = (self.settings.patterns.iter())
                    .map(|p| p.name.clone())
                    .collect();
                match crate::own_patterns::ask(ctx, ask, &taken) {
                    Outcome::Apply => {
                        // Ticked, in the tab it was added in, to be looked for at once.
                        if let Some(p) = ask.made() {
                            if let Some(t) = self.tabs.get_mut(self.active) {
                                t.own_ticked.insert(p.name.clone());
                                t.find_patterns = true;
                            }
                            self.settings.patterns.push(p);
                        }
                        self.settings.save();
                        done = true;
                    }
                    Outcome::Cancel => done = true,
                    Outcome::Open => {}
                }
            }
            Dialog::MoreMetadata(asked, edit) => match crate::more_metadata::window(ctx, edit) {
                Outcome::Apply if !edit.changed() => done = true,
                Outcome::Apply => {
                    if self.still(asked) {
                        let m = edit.now.clone();
                        let t = &mut self.tabs[self.active];
                        // One undo step; refused, the dialog stays, saying why.
                        if !t.edit_setting(ctx, None, |p| p.set_metadata(&m)) {
                            edit.problem = t.error.take();
                            *asked = Asked::of(t);
                        } else {
                            done = true;
                        }
                    } else {
                        done = true;
                    }
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {
                    if let Some(want) = edit.want.take() {
                        self.metadata_template(asked, edit, want);
                    }
                }
            },
            Dialog::RedactionCodes(edit) => match crate::redact_codes::window(ctx, edit) {
                Outcome::Apply => {
                    self.settings.redact_codes = (**edit).clone().finished();
                    self.settings.save();
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::Settings(p) => {
                let out = dlg::settings(ctx, p);
                match out {
                    dlg::SettingsOut::ChooseFolder => {
                        let start = p.folder.clone().or_else(|| self.settings.folder.clone());
                        let d = Self::chooser_starting(Self::first_there(start.as_slice()));
                        if let Some(dir) = Self::pick_folder(d.set_title("Documents folder")) {
                            p.folder = Some(dir);
                        }
                    }
                    dlg::SettingsOut::AddDictionary => {
                        if let Some(files) = Self::pick_dictionaries() {
                            self.add_dictionaries(ctx, &files);
                        }
                        (p.languages, p.language) = language_names(ctx);
                    }
                    dlg::SettingsOut::Close => done = true,
                    dlg::SettingsOut::Open => {}
                }
                let was = self.prefs(ctx);
                self.apply_prefs(ctx, &was, p);
                // A message the change gave (recovery copies left behind) shows first; the
                // window comes back after it.
                if !done && !matches!(self.dialog, Dialog::None) {
                    self.waiting.push_front(Dialog::Settings(p.clone()));
                    done = true;
                }
            }
            Dialog::OpenLink(url) => match dlg::confirm(
                ctx,
                Ask::new(
                    "Open link?",
                    &format!(
                        "This link goes to:\n\n{}\n\nOpen it in your browser or email program?",
                        limarepdf_core::display_line(url, 300)
                    ),
                    Btn::primary("Open link"),
                ),
            ) {
                Outcome::Apply => {
                    ctx.open_url(egui::OpenUrl::new_tab(url.as_str()));
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            // The plan's Q2: asked every time, nothing remembered.
            Dialog::OpenAttached(asked, name, id) => {
                let shown = limarepdf_core::display_line(name, 120);
                let text =
                    format!("{WARNING}\n\n\"{shown}\" opens with the app your system has for it.");
                let ask = Ask::new("Open attached file?", &text, Btn::primary("Open"));
                match dlg::confirm(ctx, ask.file(file)) {
                    Outcome::Apply => {
                        if self.still(asked) {
                            self.open_outside(*id);
                        }
                        done = true;
                    }
                    Outcome::Cancel => done = true,
                    Outcome::Open => {}
                }
            }
            Dialog::ButtonImport(asked, named) => {
                let text = button_import_text(named);
                let yes = Btn::primary("Choose file…");
                match dlg::confirm(ctx, Ask::new("Import form data", &text, yes).file(file)) {
                    Outcome::Apply => {
                        if self.still(asked) {
                            self.choose_form_data(ctx, Some(named.as_str()));
                        }
                        done = true;
                    }
                    Outcome::Cancel => done = true,
                    Outcome::Open => {}
                }
            }
            Dialog::ButtonSend(asked, sending) => {
                let email = limarepdf_core::email_link(&sending.to).ok();
                let web = limarepdf_core::web_link(&sending.to)
                    .ok()
                    .filter(|_| email.is_none());
                let to = fields::sent_to(sending);
                let what = fields::sent_said(sending.what);
                let text = match (&email, &web) {
                    (Some(_), _) => format!(
                        "This button sends {what} to {to} by email, which LimarePDF doesn't do. \
                         Save and email saves the form, then opens your email app with a message \
                         to {to}, and the folder the form is saved in, for you to attach it."
                    ),
                    (None, Some(_)) => format!(
                        "This button sends {what} to {to}, which LimarePDF doesn't do. Save the \
                         form, then send it as the people who made it ask: by email, on their \
                         website or by mail."
                    ),
                    (None, None) => format!(
                        "This button sends {what} to {to}, which LimarePDF doesn't do. Save the \
                         form, then send it as the people who made it ask."
                    ),
                };
                let save = if email.is_some() {
                    "Save and email"
                } else {
                    "Save"
                };
                let copy = Btn::plain("Copy address").enabled(!sending.to.trim().is_empty());
                let shell = Shell::new("Send the form yourself").file(file);
                match dlg::choose(ctx, shell, &text, Btn::primary(save), copy, true) {
                    Choice::First => {
                        if self.still(asked) {
                            self.save_to_send(ctx, email);
                        }
                        done = true;
                    }
                    Choice::Second => {
                        let address = sending.email().unwrap_or(sending.to.trim());
                        ctx.copy_text(address.to_string());
                        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == asked.tab) {
                            t.info = Some(format!("Copied {}", fields::sent_to(sending)));
                        }
                        done = true;
                    }
                    Choice::Cancel => done = true,
                    Choice::Open => {}
                }
            }
            Dialog::ConfirmClose(asked, quitting) => {
                let quitting = *quitting;
                // A document with no file yet (new, or recovered) is saved as one.
                let tab = self.tabs.iter().find(|t| t.id == asked.tab);
                let save = if tab.is_some_and(|t| t.path.is_none()) {
                    "Save as…"
                } else {
                    "Save"
                };
                let text = if quitting {
                    "This document has changes that aren't saved. Save them before quitting, \
                     or discard them."
                } else {
                    "This document has changes that aren't saved. Save them before closing \
                     it, or discard them."
                };
                match dlg::choose(
                    ctx,
                    Shell::new("Save changes?").file(file),
                    text,
                    Btn::primary(save),
                    Btn::danger("Discard"),
                    true,
                ) {
                    Choice::First => {
                        let front = self.tabs.get(self.active).map(|t| t.id);
                        let rest = quitting.then(|| self.go_on_quitting());
                        // The tab saved comes to the front for its save's questions.
                        if self.still(asked) {
                            self.closing = Some(match rest {
                                Some(rest) => Closing::Quit {
                                    saving: Some(asked.tab),
                                    rest,
                                },
                                None => Closing::Tab {
                                    tab: asked.tab,
                                    front,
                                },
                            });
                            self.save(ctx, false);
                        }
                        done = true;
                    }
                    Choice::Second if quitting => {
                        let rest = self.go_on_quitting();
                        if self.still(asked) {
                            self.closing = Some(Closing::Quit { saving: None, rest });
                        }
                        done = true;
                    }
                    Choice::Second => {
                        // A tab asked about from behind another closes there.
                        let front = self.tabs.get(self.active).map(|t| t.id);
                        if self.still(asked) {
                            self.close_tab(self.active);
                            if let Some(i) = self.tabs.iter().position(|t| Some(t.id) == front) {
                                self.active = i;
                            }
                        }
                        done = true;
                    }
                    Choice::Cancel => {
                        if quitting {
                            self.closing = None;
                        }
                        done = true;
                    }
                    Choice::Open => {}
                }
            }
            Dialog::ConfirmQuit => {
                let n = self.tabs.iter().filter(|t| t.unsaved()).count();
                match dlg::choose(
                    ctx,
                    Shell::new("Quit with unsaved changes?"),
                    &format!(
                        "{} changes that aren't saved. Review them to save or discard each \
                         one's changes, or discard all the changes and quit.",
                        plural(n, "A document has", "{n} documents have")
                    ),
                    Btn::primary("Review…"),
                    Btn::danger("Discard all"),
                    true,
                ) {
                    Choice::First => {
                        self.go_on_quitting();
                        let rest = self.tabs.iter().filter(|t| t.unsaved()).map(|t| t.id);
                        self.closing = Some(Closing::Quit {
                            saving: None,
                            rest: rest.collect(),
                        });
                        done = true;
                    }
                    Choice::Second => {
                        self.quit_ok = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        done = true;
                    }
                    Choice::Cancel => {
                        if matches!(self.closing, Some(Closing::Quit { .. })) {
                            self.closing = None;
                        }
                        done = true;
                    }
                    Choice::Open => {}
                }
            }
            Dialog::ConfirmStopTasks(text, asked) => {
                match dlg::confirm(ctx, Ask::new("Quit now?", text, Btn::danger("Quit now"))) {
                    Outcome::Apply if *asked => {
                        self.quit_ok = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        done = true;
                    }
                    Outcome::Apply => {
                        // Not asked about again as quitting goes on.
                        for j in self.jobs.iter_mut().filter(|j| !j.writes) {
                            j.stop_ok = true;
                        }
                        self.quit_asking(ctx);
                        done = true;
                    }
                    Outcome::Cancel => done = true,
                    Outcome::Open => {}
                }
            }
            Dialog::Password(s, unlock) => {
                let appending = matches!(unlock, Unlock::Append(_));
                let answer = dlg::password(ctx, s, appending);
                if matches!(answer, Choice::First | Choice::Second) {
                    let path = s.path.clone();
                    let password = (answer == Choice::First).then(|| s.input.clone());
                    match std::mem::replace(unlock, Unlock::Tab(None, None)) {
                        Unlock::Tab(page, None) => {
                            self.spawn_open(ctx, path.clone(), password, page)
                        }
                        Unlock::Tab(page, into) => {
                            self.read_file(ctx, path.clone(), password, page, into)
                        }
                        Unlock::Append(mut a) => {
                            // Skip this file: on to the next.
                            if password.is_none() {
                                a.read.push(None);
                            }
                            self.read_appending(ctx, a, password);
                        }
                    }
                    // Until it is read, the dialogs waiting wait: a wrong password is
                    // asked for again first.
                    if appending || self.opening.contains(&path) {
                        self.retrying = Some(path);
                    }
                }
                done = answer != Choice::Open;
            }
            Dialog::PermissionsPassword(q) => {
                match dlg::permissions_password(ctx, &mut q.form, file) {
                    Outcome::Apply => {
                        if !self.still(&q.asked) {
                            done = true;
                        } else if !self.tabs[self.active]
                            .pdf
                            .is_permissions_password(&q.form.input)
                        {
                            // Typed again from nothing, as the open password is.
                            q.form.input.clear();
                            q.form.error = Some("That isn't its permissions password.".into());
                        } else {
                            let typed = std::mem::take(&mut q.form.input);
                            self.tabs[self.active].password = Some(typed);
                            self.sign_window_at(q.place.clone(), q.certify);
                            done = true;
                        }
                    }
                    Outcome::Cancel => done = true,
                    Outcome::Open => {}
                }
            }
            Dialog::FileMessage { title, text, file } => {
                let (ok, show) = (Btn::primary("OK"), Btn::plain("Show file"));
                match dlg::choose(ctx, Shell::new(title), text, ok, show, false) {
                    Choice::Second => {
                        let file = file.clone();
                        self.show_file(&file);
                    }
                    Choice::Open => {}
                    Choice::First | Choice::Cancel => done = true,
                }
            }
            Dialog::GatherInto(files) => {
                let text = format!(
                    "The values of the {} go into a sheet (CSV or tab-delimited text), a row \
                     for each, the file's name first. Make a new sheet, or add the rows to one \
                     you have?",
                    plural(files.len(), "file chosen", "{n} files chosen")
                );
                let new = Btn::primary("New sheet…");
                let onto = Btn::plain("Add to a sheet…");
                let shell = Shell::new(GATHER_JOB);
                match dlg::choose(ctx, shell, &text, new, onto, true) {
                    Choice::First => {
                        let files = std::mem::take(files);
                        self.gather_into_new(ctx, files);
                        done = true;
                    }
                    Choice::Second => {
                        let files = std::mem::take(files);
                        self.gather_onto(ctx, files);
                        done = true;
                    }
                    Choice::Cancel => done = true,
                    Choice::Open => {}
                }
            }
            _ if self.tabs.is_empty() => done = true,
            Dialog::SheetRow(asked, s) => match dlg::sheet_row(ctx, file, &mut s.choice) {
                Outcome::Apply => {
                    if self.still(asked) {
                        let row = s.choice.chosen;
                        let data = self.tabs[self.active].pdf.sheet_row(&s.sheet, row);
                        let name = std::mem::take(&mut s.choice.name);
                        self.fill_in_from(ctx, &name, Some(row), &data);
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ConfirmReplace(asked, r, n) => match dlg::confirm(
                ctx,
                Ask::new(
                    "Replace files?",
                    &format!(
                        "{} in {} already {} the names {} would get. Replacing {} can't be \
                         undone.",
                        plural(*n, "A file", "{n} files"),
                        r.dir().display(),
                        if *n == 1 { "has" } else { "have" },
                        match r {
                            Replacing::Images(_) => "these images",
                            Replacing::Split(_) => "the split's files",
                            Replacing::Pictures(_) => "these pictures",
                        },
                        if *n == 1 { "it" } else { "them" },
                    ),
                    Btn::danger("Replace"),
                )
                .file(file),
            ) {
                Outcome::Apply => {
                    if self.still(asked) {
                        match r.clone() {
                            Replacing::Images(e) => self.start_export(ctx, e),
                            Replacing::Split(s) => self.start_split(ctx, s),
                            Replacing::Pictures(p) => self.start_save_pictures(ctx, p),
                        }
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ConfirmFlatten(asked) => match dlg::confirm(
                ctx,
                Ask::new(
                    "Flatten form?",
                    "The fields become part of the pages, as they look now, and can no longer \
                     be filled in, here or in other readers. Undo brings them back until you \
                     close the document.",
                    Btn::primary("Flatten form"),
                )
                .file(file),
            ) {
                Outcome::Apply => {
                    if self.still(asked) {
                        let t = &mut self.tabs[self.active];
                        t.ed.form.clear_focus();
                        if t.edit(ctx, |p| p.flatten_form(None).map(|_| ())) {
                            t.banners.retain(|b| b.kind != BannerKind::Forms);
                            t.notice = Some("Flattened the form".into());
                        }
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ConfirmFlattenAnnots(asked) => match dlg::confirm(
                ctx,
                Ask::new(
                    "Flatten annotations?",
                    "Comments, notes, highlights and drawings become part of the pages, as \
                     they look now, and stop being comments, here and in other readers. Their \
                     comment text is dropped. Links and form fields stay. Undo \
                     brings them back until you close the document.",
                    Btn::primary("Flatten annotations"),
                )
                .file(file),
            ) {
                Outcome::Apply => {
                    if self.still(asked) {
                        let t = &mut self.tabs[self.active];
                        let mut done = Default::default();
                        if t.edit(ctx, |p| {
                            done = p.flatten_annotations(None)?;
                            Ok(())
                        }) {
                            t.notice = Some(flattened_notice(&done));
                        }
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ConfirmApplyRedactions(asked, n) => match dlg::confirm(
                ctx,
                Ask::new(
                    &plural(*n, "Apply 1 redaction?", "Apply {n} redactions?"),
                    &format!(
                        "Everything under {} is removed from the document: text (hidden text \
                         too), the covered parts of pictures, drawings, and comments, links \
                         and form fields. The areas are filled and written over as each mark's \
                         look says, and the marks go. LimarePDF checks that nothing readable \
                         is left under them before it writes any text over them. Undo \
                         brings it all back until you close the document; once saved, it is \
                         gone from the file.",
                        plural(*n, "the mark", "the {n} marks")
                    ),
                    Btn::danger("Apply redactions"),
                )
                .file(file),
            ) {
                Outcome::Apply => {
                    if self.still(asked) {
                        self.remove_soon(ctx, None);
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ConfirmFinishSigning(asked, n) => match dlg::confirm(
                ctx,
                Ask::new(
                    "Finish signing?",
                    &format!(
                        "{} drawn into the pages, as {} now. After that {} can't be moved or \
                         removed like a comment. Undo brings {} back until you close the \
                         document.",
                        plural(
                            *n,
                            "The item you put down with Fill and sign is",
                            "The {n} items you put down with Fill and sign are"
                        ),
                        if *n == 1 { "it looks" } else { "they look" },
                        if *n == 1 { "it" } else { "they" },
                        if *n == 1 { "it" } else { "them" },
                    ),
                    Btn::primary("Finish signing"),
                )
                .file(file),
            ) {
                Outcome::Apply => {
                    if self.still(asked) {
                        let t = &mut self.tabs[self.active];
                        t.edit(ctx, |p| p.finish_signing().map(drop));
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::CopyFields(asked, s) => match dlg::copy_fields(ctx, file, s) {
                // Pages that can't be used say why, the window open.
                Outcome::Apply => match s.chosen() {
                    Err(why) => s.error = Some(why),
                    Ok(pages) => {
                        // Remembered when it could be chosen: not for a signature field.
                        if !s.signature {
                            self.settings.copy_fields_separate = !s.same;
                            self.settings.save();
                        }
                        if self.still(asked) {
                            let (page, ids, same) =
                                (s.page, std::mem::take(&mut s.ids), s.same_field());
                            let copy = EdAction::CopyFieldsToPages(page, ids, pages, same);
                            let t = &mut self.tabs[self.active];
                            t.ed.actions.push(copy);
                            t.apply_actions(ctx);
                        }
                        done = true;
                    }
                },
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::DetectFields(asked, s) => match dlg::detect_fields(ctx, file, s) {
                // Pages that can't be used say why, the window open.
                Outcome::Apply => match s.chosen() {
                    Err(why) => s.error = Some(why),
                    Ok(pages) => {
                        if self.still(asked) {
                            self.detect_fields(ctx, pages);
                        }
                        done = true;
                    }
                },
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ReduceSize(asked, s) => match dlg::reduce_size(ctx, file, s) {
                Outcome::Apply => {
                    self.settings.reduce_quality = s.quality;
                    self.settings.save();
                    if self.still(asked) {
                        let pages = s.chosen();
                        let opts = limarepdf_core::ReduceOptions {
                            quality: s.quality,
                            jpeg_quality: None,
                            delete_cropped: s.delete_cropped,
                        };
                        self.spawn_job(ctx, REDUCE_JOB, Vec::new(), move |p| {
                            let r = p.reduce_pictures(&pages, &opts)?;
                            let size = p.saved_size()?;
                            let text = crate::reduce_size::reduced_text(&r, size);
                            Ok((r.pictures > 0, text))
                        });
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::RemoveHidden(asked, s) => match dlg::remove_hidden(ctx, file, s) {
                Outcome::Apply => {
                    let what: Vec<limarepdf_core::Hidden> = s
                        .kinds
                        .iter()
                        .filter(|(_, n, on)| *on && *n > 0)
                        .map(|(h, _, _)| *h)
                        .collect();
                    if self.still(asked) {
                        self.remove_soon(ctx, Some(what));
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ConfirmSaveMarks(asked, as_new, n) => {
                let as_new = *as_new;
                match dlg::confirm(
                    ctx,
                    Ask::new(
                        "Save without applying the redactions?",
                        &format!(
                            "This document has {} not yet applied: nothing under the marks \
                             has been removed, and anyone can still read it. Apply them first \
                             with {}, or save the marks to finish or review later.",
                            plural(*n, "a redaction mark", "{n} redaction marks"),
                            menu::way(Act::ApplyRedactions)
                        ),
                        Btn::danger("Save with marks"),
                    )
                    .file(file),
                ) {
                    Outcome::Apply => {
                        if self.still(asked) {
                            self.save_signed(ctx, as_new);
                        }
                        done = true;
                    }
                    Outcome::Cancel => done = true,
                    Outcome::Open => {}
                }
            }
            // Three answers and Cancel don't fit a narrow window: Reload is the banner's.
            Dialog::ConfirmStale(asked, now) => match dlg::choose(
                ctx,
                Shell::new("Replace the changed file?").file(file),
                "Another app or tab changed this file after LimarePDF opened or last saved it. \
                 Replace puts this document in its place, and those changes are lost. Save as \
                 a new file to keep both, or cancel and choose Reload above the pages to see \
                 the file as it now is.",
                Btn::primary("Save as…"),
                Btn::danger("Replace"),
                true,
            ) {
                Choice::First => {
                    if self.still(asked) {
                        self.save(ctx, true);
                    }
                    done = true;
                }
                Choice::Second => {
                    if self.still(asked) {
                        self.replace_ok = Some((asked.tab, (**now).clone()));
                        self.save(ctx, false);
                    }
                    done = true;
                }
                Choice::Cancel => done = true,
                Choice::Open => {}
            },
            Dialog::ConfirmReload(asked) => match dlg::confirm(
                ctx,
                Ask::new(
                    "Reload without your changes?",
                    "This document has changes that aren't saved. Reloading shows the file as \
                     it now is, and loses them.",
                    Btn::danger("Discard and reload"),
                )
                .file(file),
            ) {
                Outcome::Apply => {
                    if self.still(asked) {
                        self.reload(ctx, self.active);
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ConfirmReplaceAll(q) => {
                let choice = dlg::replace_all(ctx, file, &q.review);
                let fits = choice == Choice::Second;
                if matches!(choice, Choice::First | Choice::Second) && self.still(&q.asked) {
                    if let Some(p) = q.prepared.take() {
                        let pass = match p.fits {
                            Some(f) if fits => f,
                            _ => p.all,
                        };
                        self.tabs[self.active].take_replaced(ctx, pass);
                    }
                }
                done = choice != Choice::Open;
            }
            Dialog::ConfirmSaveRepaired(asked) => match dlg::choose(
                ctx,
                Shell::new("Replace the damaged original?").file(file),
                "LimarePDF repaired this file to open it, and some of its content may be missing \
                 from the repair. Saving over it replaces the original for good. Save as a new \
                 file to keep the original as it is.",
                Btn::primary("Save as…"),
                Btn::danger("Replace original"),
                true,
            ) {
                Choice::First => {
                    if self.still(asked) {
                        self.save_unmarked(ctx, true);
                    }
                    done = true;
                }
                Choice::Second => {
                    if self.still(asked) {
                        self.save_unmarked(ctx, false);
                    }
                    done = true;
                }
                Choice::Cancel => done = true,
                Choice::Open => {}
            },
            Dialog::ConfirmSaveSigned(asked, as_new, why) => {
                let as_new = *as_new;
                // A protected document's whole file is written without its protection.
                let tab = self.tabs.iter().find(|t| t.id == asked.tab);
                let protected =
                    tab.is_some_and(|t| t.pdf.doc.was_encrypted() && t.encryption.is_none());
                let mut text = String::from(
                    "This document is digitally signed, and saving your changes writes the \
                     whole file again, so the saved copy's signatures will show as invalid in \
                     every reader.",
                );
                if protected {
                    text.push_str(
                        " The saved copy won't be password-protected either, unless you set a \
                         password again.",
                    );
                }
                // Saving as a new file keeps the signed original already.
                if !as_new {
                    text.push_str(" Save as a new file to keep the signed original.");
                }
                match dlg::confirm_or(
                    ctx,
                    Ask::new("Break the signatures?", &text, Btn::danger("Save anyway"))
                        .file(file)
                        .details(&format!(
                            "LimarePDF can't add your changes after what was signed: {}.",
                            limarepdf_core::display_line(why, 300)
                        )),
                    (!as_new).then(|| Btn::primary("Save as…")),
                ) {
                    Choice::First => {
                        if self.still(asked) {
                            self.save_now(ctx, true);
                        }
                        done = true;
                    }
                    Choice::Second => {
                        if self.still(asked) {
                            self.save_now(ctx, as_new);
                        }
                        done = true;
                    }
                    Choice::Cancel => done = true,
                    Choice::Open => {}
                }
            }
            Dialog::ConfirmSaveDisallowed(s) => {
                let mut text = String::from(
                    "Your changes are ones this document's signatures don't allow. The \
                     signatures stay valid for what was signed, but anyone who checks them \
                     will be told about these changes.",
                );
                // Saving as a new file keeps the signed original already.
                if !s.as_new {
                    text.push_str(" Save as a new file to keep the signed original as it is.");
                }
                let answer = dlg::confirm_or(
                    ctx,
                    Ask::new(
                        "Save changes the signers didn't allow?",
                        &text,
                        Btn::danger("Save anyway"),
                    )
                    .file(file)
                    .details(&format!(
                        "What checking the signatures will report:\n{}",
                        digital::disallowed_list(&s.disallowed)
                    )),
                    (!s.as_new).then(|| Btn::primary("Save as…")),
                );
                match answer {
                    Choice::First | Choice::Second => {
                        let as_new = s.as_new || answer == Choice::First;
                        match self.tabs.iter().position(|t| t.id == s.asked.tab) {
                            // Closed meanwhile: says so.
                            None => {
                                self.still(&s.asked);
                            }
                            Some(i) => {
                                self.active = i;
                                if self.tabs[i].state() == *s.asked.state {
                                    let bytes = std::mem::take(&mut s.bytes);
                                    self.save_appended(ctx, as_new, bytes);
                                } else {
                                    // The document changed meanwhile: work it out again.
                                    self.save_signed(ctx, as_new);
                                }
                            }
                        }
                        done = true;
                    }
                    Choice::Cancel => done = true,
                    Choice::Open => {}
                }
            }
            Dialog::Print(asked, s) => match dlg::print(ctx, s) {
                // Try again.
                Outcome::Apply if !s.ready() => {
                    s.search = dlg::Search::Running(self.find_printers(ctx));
                }
                Outcome::Apply if s.papers_failed().is_some() => s.papers = dlg::Papers::Unasked,
                Outcome::Apply if !self.still(asked) => done = true,
                Outcome::Apply => 'print: {
                    // Print is greyed until the paper is known.
                    let Some(setup) = s.setup() else {
                        break 'print;
                    };
                    let printer = s.printers[s.printer].name.clone();
                    // Remembered for next time, as Acrobat keeps the last scaling: the
                    // printer, and the paper for each printer.
                    let paper = setup.paper.id.clone();
                    self.settings.print_printer = Some(printer.clone());
                    self.settings.print_papers.insert(printer.clone(), paper);
                    self.settings.print_orientation = s.orientation;
                    self.settings.print_scale = s.scale;
                    self.settings.print_per_sheet = s.per_sheet;
                    self.settings.print_booklet = s.booklet;
                    self.settings.print_binding = s.binding;
                    self.settings.save();
                    let t = &mut self.tabs[self.active];
                    let opts = print::PrintOptions {
                        printer: Some(printer.clone()),
                        copies: s.copies,
                        sides: s.sides,
                        as_image: s.as_image,
                        title: t.stem("Untitled"),
                        paper: Some(setup.paper),
                        orientation: setup.orientation,
                        scale: setup.scale,
                        per_sheet: setup.per_sheet,
                        booklet: setup.booklet,
                    };
                    if let Some(layout) = s.selection {
                        let ex = Excerpt::new(t, layout);
                        self.spawn_job(ctx, PRINT_JOB, Vec::new(), move |p| {
                            let mut out = ex.build(p)?;
                            let pages: Vec<usize> = (0..out.page_count()).collect();
                            let reply = out.print(&pages, &opts)?;
                            let msg = format!("Sent the selected text to {printer}.\n{reply}");
                            Ok((false, msg))
                        });
                        done = true;
                    } else {
                        match parse_page_range(s.range(), t.page_count()) {
                            Ok(pages) => {
                                let fields = t.pdf.unprintable_fields(&pages);
                                if fields.is_empty() {
                                    self.start_print(ctx, pages, opts);
                                } else {
                                    self.dialog =
                                        Dialog::ConfirmPrintFields(Box::new(PrintFields {
                                            asked: Asked::of(t),
                                            fields,
                                            pages,
                                            opts,
                                        }));
                                }
                                done = true;
                            }
                            Err(e) => s.error = Some(e.to_string()),
                        }
                    }
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ConfirmPrintFields(q) => {
                let (these, values) = match q.fields.len() {
                    1 => ("This field", "its value"),
                    _ => ("These fields", "their values"),
                };
                match dlg::confirm(
                    ctx,
                    Ask::new(
                        "Print without these fields?",
                        &format!(
                            "{these} won't show on paper, because LimarePDF can't draw \
                             {values}: {}.",
                            limarepdf_core::quoted_list(&q.fields)
                        ),
                        Btn::primary("Print anyway"),
                    )
                    .file(file),
                ) {
                    Outcome::Apply => {
                        if self.still(&q.asked) {
                            let pages = std::mem::take(&mut q.pages);
                            self.start_print(ctx, pages, q.opts.clone());
                        }
                        done = true;
                    }
                    Outcome::Cancel => done = true,
                    Outcome::Open => {}
                }
            }
            Dialog::ConfirmAppendForms(q) => {
                let (has, their) = match q.names.as_slice() {
                    [one] => (format!("“{one}” has form fields."), "its"),
                    _ => (
                        format!(
                            "These files have form fields: {}.",
                            limarepdf_core::quoted_list(&q.names)
                        ),
                        "their",
                    ),
                };
                match dlg::confirm(
                    ctx,
                    Ask::new(
                        "Add pages with form fields?",
                        &format!(
                            "{has} This document is a form made for Adobe Reader (an XFA \
                             form), which other form fields can't join, so they are drawn \
                             onto {their} pages with their answers, as they look now, and can \
                             no longer be filled in. This document's own form stays as it is. \
                             Undo removes the added pages."
                        ),
                        Btn::primary("Add pages"),
                    )
                    .file(file),
                ) {
                    Outcome::Apply => {
                        if self.still(&q.asked) && self.cut_still(q.cut_from.as_ref()) {
                            let mut docs = std::mem::take(&mut q.docs);
                            let drawn = docs
                                .iter_mut()
                                .filter(|d| !d.form_fields().is_empty())
                                .try_for_each(|d| d.flatten_form(None).map(|_| ()));
                            match drawn {
                                Ok(()) => {
                                    let (i, to) = (self.active, q.to);
                                    if self.add_pages(ctx, i, docs, &[], to, q.protected) {
                                        self.take_out_cut(ctx, q.cut_from.take());
                                    }
                                }
                                Err(e) => self.show(Dialog::Message(
                                    "Pages not added".into(),
                                    format!("{e:#}\n\nNothing was added."),
                                )),
                            }
                        }
                        done = true;
                    }
                    Outcome::Cancel => done = true,
                    Outcome::Open => {}
                }
            }
            Dialog::Link(asked, ask) => match dlg::link(ctx, file, ask) {
                dlg::LinkOut::Done(to, underline) => {
                    done = true;
                    if self.still(asked) {
                        self.tabs[self.active].write_link(ctx, ask, &to, underline);
                    }
                }
                dlg::LinkOut::Remove => {
                    done = true;
                    if let Some((page, id)) = ask.editing.filter(|_| self.still(asked)) {
                        self.tabs[self.active].remove_link(ctx, page, id);
                    }
                }
                dlg::LinkOut::Cancel => done = true,
                dlg::LinkOut::Open => {}
            },
            Dialog::SaveSelection(asked, layout) => match dlg::save_selection(ctx, file, layout) {
                Outcome::Apply => {
                    let layout = *layout;
                    done = true;
                    if self.still(asked) {
                        self.save_selection(layout);
                    }
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
            Dialog::ConfirmSignRecovered(asked) => match dlg::confirm(
                ctx,
                Ask::new(
                    "Break the signatures?",
                    "This document is digitally signed, and signing this copy writes the whole \
                     file again, so the earlier signatures will show as invalid in every \
                     reader. Open the original to sign it with its signatures kept.",
                    Btn::danger("Sign anyway"),
                )
                .file(file)
                .details(&format!(
                    "LimarePDF can't add your signature after what was signed: {RECOVERED}."
                )),
            ) {
                Outcome::Apply => {
                    if self.still(asked) {
                        self.sign_tool(false);
                    }
                    done = true;
                }
                Outcome::Cancel => done = true,
                Outcome::Open => {}
            },
        }
        if !done {
            self.dialog = dialog;
        }
        // Not while a question about a save waits behind the quit question, which was
        // cancelled: that save goes on first.
        if matches!(self.dialog, Dialog::None) && !self.waiting.front().is_some_and(Dialog::saving)
        {
            self.close_step(ctx);
        }
        // What waited for a save goes on, one at a time, as each may ask something.
        if matches!(self.dialog, Dialog::None) && self.waiting.is_empty() {
            self.after_save(ctx);
        }
        self.next_dialog();
    }
}
