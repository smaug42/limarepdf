use crate::about;
use crate::accent;
use crate::actions::{self, menu_item, tooltip, Act, Action, Ctx};
use crate::band::{self, Band};
use crate::banners::Kind as BannerKind;
use crate::dialogs::{self as dlg, Ask, Btn, Choice, Outcome, Shell};
use crate::digital::{self, IdsWindow, SignOut, SignWindow};
use crate::editor::{self, Action as EdAction, Parked, Prepared, ScanClick, Tool};
use crate::fields::{self, ButtonAsk};
use crate::icon;
use crate::incoming::Incoming;
use crate::inspector::{self, Apply, Section};
use crate::markup;
use crate::menu;
use crate::opened::{Opens, WARNING};
use crate::page_text;
use crate::panels::{self, Panel};
use crate::print_preview;
use crate::recent::Recent;
use crate::regions::{self, Region, Regions};
use crate::selection::{ObjKind, Selection};
use crate::settings::{Accent, Layout, Settings};
use crate::signatures::{self as sigs, Check, SigState, TrustAsk, TrustedOut, TrustedWindow};
use crate::styled::Switch;
use crate::tab::{Side, State, Tab};
use crate::theme;
use crate::timing;
use crate::validation::ValidationWindow;
use crate::worker::Colours;
use eframe::egui::{self, AtomExt as _, Key};
use limarepdf_core::disk::{self, OnDisk};
use limarepdf_core::render::{image_names, Bitmap, ImageFormat};
use limarepdf_core::{
    parse_page_range, part_file_name, print, short_list, signing_refused, EditableFonts,
    ImageImport, LanguageFiles, LinkTarget, Ocr, OcrLanguage, OcrResult, OnlineAnswers, OpenPanel,
    ParagraphFormat, Pdf, PictureFormat, Query, ScanResult, SplitBy, Tilt, TrustEntry, TrustList,
    TrustRole,
};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

mod destinations;
mod ltv;
mod recover;
mod save;

use destinations::{Destinations, Owner};
use save::{AfterSave, Write};

pub const IMAGE_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "tif", "tiff"];

fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// A form data file (FDF, XFDF, #233) or a sheet (CSV, tab-delimited text, #428) by its name's
/// ending.
fn is_form_data(p: &Path) -> bool {
    (p.extension().and_then(|e| e.to_str()))
        .and_then(limarepdf_core::DataFormat::from_extension)
        .is_some()
}

/// Where egui's memory keeps the folders a chooser for the document in front starts in, put
/// there each frame ([`App::start_folders`]) for [`chooser`].
const CHOOSER_START: &str = "chooser-start";

/// A file chooser for the files of the document in front, starting beside it, else in the
/// documents folder, as the app's own do ([`App::start_folder`], #464): for the choosers the
/// editor, the inspector and the signing window open, which have no [`App`] to ask.
pub(crate) fn chooser(ctx: &egui::Context) -> rfd::FileDialog {
    let start = egui::Id::unique(CHOOSER_START);
    let folders: Vec<PathBuf> = ctx.data(|d| d.get_temp(start)).unwrap_or_default();
    App::chooser_starting(App::first_there(&folders))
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

/// A file's name alone, as a message shows it.
fn file_said(p: &Path) -> String {
    let name = p.file_name().unwrap_or(p.as_os_str()).to_string_lossy();
    limarepdf_core::display_line(&name, 120)
}

/// Insert image files as pages at `at`, in the order given, naming the file that fails.
fn insert_images(
    p: &mut Pdf,
    mut at: usize,
    files: &[(PathBuf, Vec<u8>)],
) -> limarepdf_core::Result<()> {
    for (path, bytes) in files {
        at += p
            .insert_image_pages(at, std::slice::from_ref(bytes), &ImageImport::default())
            .map_err(|e| e.context(path.display().to_string()))?;
    }
    Ok(())
}

/// A tab to reload: its id, and its revision when asked, so a document changed meanwhile
/// isn't replaced.
type Reloading = Option<(u64, u64)>;

/// What a file's password is asked for.
enum Unlock {
    /// To open the file in a tab of its own, at this page if given, or (`Reloading`) to
    /// read it again into a tab.
    Tab(Option<usize>, Reloading),
    /// To add its pages to a tab's document, with the files after it (BUG-20).
    Append(Box<Appending>),
}

/// PDFs whose pages are being added to a tab's document, read in the background one after
/// another (BUG-20).
struct Appending {
    /// The tab they go to, and where in it.
    tab: u64,
    to: PagesGo,
    /// The files, in order.
    files: Vec<PathBuf>,
    /// The documents read so far, one per file in order; `None` for a file left out.
    read: Vec<Option<Pdf>>,
}

/// Where pages read from files go: after the last page (Append PDFs), or after a page,
/// by its object, or first (Insert PDF pages), wherever that page goes meanwhile.
#[derive(Clone, Copy, PartialEq, Debug)]
enum PagesGo {
    End,
    After(Option<(u32, u16)>),
}

/// The documents read to add to a form made for Adobe Reader alone (XFA), some with form
/// fields, waiting for the go-ahead to draw those fields onto their pages (BUG-19, #235):
/// other fields can't join such a form, so they couldn't be filled in, and answers with no
/// drawing of their own would show blank.
struct AppendForms {
    asked: Asked,
    to: PagesGo,
    /// The documents, in order.
    docs: Vec<Pdf>,
    /// The names of the files with form fields.
    names: Vec<String>,
    /// The pages come from a password-protected document (pages copied from one).
    protected: bool,
    /// Where the pages were cut from (PF-48), to take them out of once added.
    cut_from: Option<CutFrom>,
}

/// Pages cut in one tab and pasted in another (PF-48): taken out of their own tab once
/// added to the other, as text cut in one document and pasted in another moves.
struct CutFrom {
    tab: u64,
    /// The pages, by object, as they were cut.
    pages: Vec<(u32, u16)>,
    /// The tab's name, and its history ([`Tab::history`]) as they were copied out of it.
    name: String,
    history: (u64, usize, usize),
}

/// Pages copied to paste in any tab (PF-48): a document of them, as Extract makes, kept
/// while nothing else is copied or cut in LimarePDF.
struct CopiedPages {
    doc: Pdf,
    /// The name of the document they were copied from, for the questions about them.
    name: String,
    /// They come from a password-protected document.
    protected: bool,
}

/// Form fields (#402) or objects (#240) cut or copied to paste in any tab, kept while
/// nothing newer is copied or cut, in LimarePDF or another app.
struct Held<T> {
    what: Arc<T>,
    /// The tab they were cut or copied from.
    tab: u64,
    /// For each page pasted on, by tab and page, how many times 10 points right and down
    /// the next paste there goes: each paste goes on from the last. On the page they came
    /// from 1 at first after Copy, 0 after Cut; on another 0, where they were.
    steps: HashMap<(u64, usize), usize>,
    /// They come from a password-protected document.
    protected: bool,
}

/// What LimarePDF gave the system's clipboard with what it holds to paste (pages, form
/// fields or objects): a paste of something else is of what was copied since, in another
/// app or a box being typed in, which wins, as in a word processor (#240's Q3).
enum Gave {
    Text(String),
    Picture(Seen),
    /// A picture still being drawn ([`Loaded::PictureCopied`]), or that couldn't be: what
    /// is pasted meanwhile is LimarePDF's.
    Drawing,
}

/// A picture given the system's clipboard, as it is known again: its size and some of its
/// pixels, unpremultiplied.
struct Seen {
    size: [usize; 2],
    pixels: Vec<(usize, [u8; 4])>,
}

impl Seen {
    /// Pixels of a picture looked at: about 32 across and 32 down.
    const ACROSS: usize = 32;

    fn of(b: &limarepdf_core::render::Bitmap) -> Self {
        let (w, h) = (b.width, b.height);
        let pixels = Self::places(w, h)
            .filter_map(|i| Some((i, b.rgba.get(4 * i..4 * i + 4)?.try_into().ok()?)))
            .collect();
        Seen {
            size: [w, h],
            pixels,
        }
    }

    fn places(w: usize, h: usize) -> impl Iterator<Item = usize> {
        let (sx, sy) = ((w / Self::ACROSS).max(1), (h / Self::ACROSS).max(1));
        let row = move |y| (0..w).step_by(sx).map(move |x| y * w + x);
        (0..h).step_by(sy).flat_map(row)
    }

    /// Whether `image` is this picture back from the system's clipboard: as large, and its
    /// opaque pixels close to these, as a system may store a picture in another form (one
    /// without transparency, or in another colour space).
    fn is(&self, image: &egui::ColorImage) -> bool {
        if image.resolution() != self.size {
            return false;
        }
        let solid: Vec<_> = self.pixels.iter().filter(|(_, p)| p[3] == 255).collect();
        let close = (solid.iter())
            .filter(|(i, p)| {
                let q = image.pixels()[*i].to_srgba_unmultiplied();
                (0..3).all(|k| p[k].abs_diff(q[k]) <= 40)
            })
            .count();
        close * 10 >= solid.len() * 9
    }
}

/// Replace all's review (NEW-04b), with the copies of the document it offers: every match
/// replaced, and those that fit alone. Taken when it is answered.
struct ReplacingAll {
    asked: Asked,
    review: dlg::ReplaceReview,
    prepared: Option<Prepared>,
}

/// Why reading the files to append stopped at the next one.
enum AppendStop {
    /// It needs a password, or (the message) the one given was wrong.
    Password(Option<String>),
    /// It can't be read: why.
    Failed(String),
}

/// Whether opening a file failed for want of the right password: by the error's type,
/// not its words, which can be a file name with "password" in it (L-04).
fn needs_password(e: &anyhow::Error) -> bool {
    e.downcast_ref::<limarepdf_core::NeedsPassword>().is_some()
}

/// What opening or adding the file at `path` failed with, `e`, for a message: the file
/// named once, then why, in plain words when it isn't there, is a folder or can't be read;
/// else the error's own words, without the "reading PATH" core puts before a read's (#467).
fn unreadable(path: &Path, e: &anyhow::Error) -> String {
    use std::io::ErrorKind;
    let io = e.chain().find_map(|c| c.downcast_ref::<std::io::Error>());
    let why = match io.map(std::io::Error::kind) {
        _ if path.is_dir() => "it's a folder, not a file".to_string(),
        Some(ErrorKind::NotFound) => {
            "the file isn't there any more; it may have been moved, renamed or deleted".into()
        }
        Some(ErrorKind::PermissionDenied) => "LimarePDF isn't allowed to read it".into(),
        Some(_) => io.map(ToString::to_string).unwrap_or_default(),
        None => format!("{e:#}"),
    };
    let stop = match why.ends_with(['.', '!', '?']) {
        true => "",
        false => ".",
    };
    format!("{}: {why}{stop}", path.display())
}

/// What a password prompt says when asked again.
const INCORRECT_PASSWORD: &str = "Incorrect password.";

/// The title of the message about a file that can't be opened, and of several together.
const CANNOT_OPEN: &str = "Cannot open file";
/// The title of what is said when an attached file can't be opened (#245).
const ATTACHED_NOT_OPENED: &str = "Can't open the attached file";
const CANNOT_OPEN_SEVERAL: &str = "Cannot open files";

enum Loaded {
    Ok {
        path: PathBuf,
        pdf: Pdf,
        page: Option<usize>,
        /// For a file with signature fields: its bytes and password, to check them.
        signed: Option<(Arc<[u8]>, Option<String>)>,
        /// For a password-protected file, the password it was opened with: signing it, and
        /// saving it once signed, read the file with it (#251).
        password: Option<String>,
        /// The file as it was read.
        version: disk::Version,
        into: Reloading,
    },
    /// How the files of tabs compare with the versions they last read or saved, each
    /// tab's id with that version.
    Disk(Vec<(u64, disk::Version, OnDisk)>),
    /// The signature check of tab `tab` (its `generation`th) finished.
    Signatures {
        tab: u64,
        generation: u64,
        check: Check,
    },
    /// Asking the servers tab `tab`'s certificates name (Check online) finished: what they
    /// gave, or why nothing could be asked; with the trust list it was asked with, as it
    /// was after `changes` changes ([`App::trust_changes`]).
    Online {
        tab: u64,
        found: Result<OnlineAnswers, String>,
        list: TrustList,
        changes: u64,
    },
    NeedPassword {
        path: PathBuf,
        error: Option<String>,
        page: Option<usize>,
        into: Reloading,
    },
    /// The file at the path couldn't be opened: why.
    Err(PathBuf, String),
    /// Files to append were read: all of them, or as far as one that stopped the reading.
    Append(Box<Appending>, Option<AppendStop>),
    /// Search number `.0` for the printers found them: the printers, default first, or why
    /// they couldn't be listed; `.2` is false for those listed at once, a fuller list to come
    /// (ENH-47).
    Printers(u64, Result<Vec<print::Printer>, String>, bool),
    /// Search number `.0` for printer `.1`'s paper sizes finished: the sizes, or why they
    /// couldn't be found.
    Papers(u64, String, Result<print::PaperList, String>),
    /// Background job number `job`, on a copy of tab `tab` at `revision`, finished. On
    /// success: the changed document, whether anything changed, and a summary for the user.
    /// `name`: the document's, for the message when its tab was closed meanwhile (PB-87).
    Job {
        job: u64,
        tab: u64,
        revision: u64,
        title: &'static str,
        name: String,
        result: Result<(Pdf, bool, String), String>,
    },
    /// Replace all's preparation (job number `job`) on a copy of tab `tab` at `revision`
    /// finished: `query`'s matches replaced with `with` (NEW-04b).
    ReplaceAll {
        job: u64,
        tab: u64,
        name: String,
        revision: u64,
        query: String,
        with: String,
        result: Result<Box<Prepared>, String>,
    },
    /// A save's thread finished writing (ENH-35).
    Saved(Box<save::Saved>),
    /// Gather form data's job (number `job`) into `sheet` ended (#428): what it did, `None`
    /// when cancelled, or why it failed.
    Gathered {
        job: u64,
        sheet: PathBuf,
        result: anyhow::Result<Option<limarepdf_core::Gathered>>,
    },
    /// Copy number `.0` of objects (#240) finished drawing their picture for the system's
    /// clipboard (NEW-09's stage 3): its pixels, or why it couldn't be drawn.
    PictureCopied(u64, Result<Bitmap, String>),
}

/// Asks for `printer`'s paper sizes on a background thread, as [`App::find_printers`] looks
/// for the printers, returning the search's number (`searches` counted on). Its result, sent
/// on `tx`, fills in the Print dialog asking for it, open or waiting, and is kept for the
/// session. A free function, as the dialog asking is borrowed from the app.
fn ask_papers(
    searches: &mut u64,
    tx: &Sender<Loaded>,
    ctx: &egui::Context,
    printer: String,
) -> u64 {
    *searches += 1;
    let (search, tx, ctx) = (*searches, tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let found = crate::guard(|| print::papers(&printer)).map_err(|e| format!("{e:#}"));
        let _ = tx.send(Loaded::Papers(search, printer, found));
        ctx.request_repaint();
    });
    search
}

/// The paper sizes of the printer chosen in Print `s`, when they are wanted: those found
/// earlier in the session (`known`) at once, else asked for ([`ask_papers`]). The paper
/// last used with the printer (`kept`, by printer) is chosen.
fn want_papers(
    searches: &mut u64,
    tx: &Sender<Loaded>,
    ctx: &egui::Context,
    known: &std::collections::HashMap<String, print::PaperList>,
    kept: &std::collections::BTreeMap<String, String>,
    s: &mut dlg::Print,
) {
    let Some(printer) = s.papers_wanted() else {
        return;
    };
    match known.get(&printer) {
        Some(list) => {
            let last = kept.get(&printer).map(String::as_str);
            s.use_papers(printer, list.clone(), last);
        }
        None => {
            let search = ask_papers(searches, tx, ctx, printer.clone());
            s.papers = dlg::Papers::Asking(search, printer);
        }
    }
}

/// The languages OCR can read (#228): the model built in reads them, or their language
/// file is in the folder beside the settings. Checked as the app starts, when the Recognise
/// text tool opens and as a file is added or removed.
fn ocr_readable(settings: &Settings) -> Vec<OcrLanguage> {
    let files = settings.ocr_languages_folder().map(LanguageFiles::new);
    let added = |l| files.as_ref().is_some_and(|f| f.has(l));
    (OcrLanguage::ALL.into_iter())
        .filter(|&l| l.file().is_none() || added(l))
        .collect()
}

/// Makes the recogniser for `language`, with its file from `folder` when it is read with one
/// (#228); in the task, as loading a language file takes a moment.
fn ocr_maker(
    language: OcrLanguage,
    folder: Option<PathBuf>,
) -> impl FnOnce() -> limarepdf_core::Result<Ocr> + Send + 'static {
    move || match (language.file(), folder) {
        (Some(_), None) => Err(anyhow::anyhow!(
            "{} is read with a language file, and LimarePDF has no settings folder to keep it in",
            language.name()
        )),
        (_, folder) => Ocr::for_language(language, &LanguageFiles::new(folder.unwrap_or_default())),
    }
}

/// Summary of an OCR run for the user, and whether any page changed.
fn ocr_summary(report: &[(usize, OcrResult)]) -> (bool, String) {
    let (mut pages, mut words, mut unsure, mut any_tilted) = (0, 0, 0, false);
    let (mut skipped, mut lay) = (Vec::new(), Vec::new());
    for (p, r) in report {
        match r {
            OcrResult::Added {
                words: w,
                turned: t,
                tilted,
                uncertain,
                ..
            } => {
                pages += 1;
                words += w;
                unsure += uncertain;
                let was = match t {
                    0 => None,
                    180 => Some("upside down"),
                    _ => Some("on its side"),
                };
                let tilt = tilted.map(|a| format!("tilted {:.1}°", a.abs()));
                any_tilted |= tilt.is_some();
                let how = match (was, tilt) {
                    (Some(was), Some(tilt)) => format!("turned upright, as it was {was}; {tilt}"),
                    (Some(was), None) => format!("turned upright, as it was {was}"),
                    (None, Some(tilt)) => tilt,
                    (None, None) => continue,
                };
                lay.push(format!("Page {}: {how}.", p + 1));
            }
            // Removing's and converting's, not recognising's.
            OcrResult::Removed { .. } | OcrResult::Converted { .. } => {}
            OcrResult::Skipped(why) => skipped.push(format!("Page {}: {why}", p + 1)),
        }
    }
    let mut text = format!(
        "Text added to {}: {}.",
        plural(pages, "1 page", "{n} pages"),
        plural(words, "1 word", "{n} words")
    );
    match unsure {
        0 => {}
        1 => text.push_str(" 1 of them was read unsurely, and is marked for checking."),
        n => text.push_str(&format!(
            " {n} of them were read unsurely, and are marked for checking."
        )),
    }
    for s in lay.iter().take(12) {
        text.push('\n');
        text.push_str(s);
    }
    if lay.len() > 12 {
        text.push_str("\n…");
    }
    if any_tilted {
        text.push_str(&format!(
            "\n\nA tilted page stays tilted, and its text is written level, so a word found near \
             the side of the page is highlighted a little off it. To straighten the page, remove \
             its recognised text ({}), optimise it ({}), then recognise it again.",
            menu::way(Act::Ocr),
            menu::way(Act::Scans)
        ));
    }
    if pages > 0 {
        text.push_str(&format!(
            "\n\nThe text is invisible. To see it, search for a word, or turn on {}; misread \
             words can be corrected with the arrow tool.",
            menu::way(Act::ToggleHidden)
        ));
    }
    if unsure > 0 {
        text.push_str(&format!(
            " The words read unsurely show in orange, underlined: {} goes through them.",
            menu::way(Act::CheckUncertain)
        ));
    }
    push_skipped(&mut text, &skipped);
    (pages > 0, text)
}

/// Summary of reading one area (#226), a picture's when `picture`, for the user, and whether
/// it added text: a toast's when it did, else a message's saying why not.
fn area_summary(report: &[(usize, OcrResult)], picture: bool) -> (bool, String) {
    match report.first().map(|(_, r)| r) {
        Some(OcrResult::Added {
            words, uncertain, ..
        }) => {
            let s = if *words == 1 { "" } else { "s" };
            let area = if picture { "picture" } else { "area" };
            let mut text = format!("{words} word{s} recognised in the {area}, as invisible text");
            if *uncertain > 0 {
                text.push_str(&format!(", {uncertain} read unsurely"));
            }
            (true, text)
        }
        Some(OcrResult::Skipped(why)) => (false, format!("Nothing was added: {why}.")),
        _ => (false, "Nothing was added.".into()),
    }
}

/// Summary of removing recognised text for the user, and whether any page changed.
fn removal_summary(report: &[(usize, OcrResult)]) -> (bool, String) {
    let (mut pages, mut lines) = (0, 0);
    let mut skipped = Vec::new();
    for (p, r) in report {
        match r {
            OcrResult::Removed { lines: l } => {
                pages += 1;
                lines += l;
            }
            OcrResult::Added { .. } | OcrResult::Converted { .. } => {}
            OcrResult::Skipped(why) => skipped.push(format!("Page {}: {why}", p + 1)),
        }
    }
    let mut text = format!(
        "Recognised text removed from {}: {}.",
        plural(pages, "1 page", "{n} pages"),
        plural(lines, "1 line", "{n} lines")
    );
    push_skipped(&mut text, &skipped);
    (pages > 0, text)
}

/// Summary of making recognised text editable (#229) for the user: the lines written and
/// their fonts (#349), the pages straightened first or left tilted with why (#352), and each
/// line left recognised with why.
fn editable_summary(report: &[(usize, OcrResult)]) -> String {
    let (mut pages, mut lines, mut unchecked) = (0, 0, 0);
    let (mut left, mut skipped, mut fonts) = (Vec::new(), Vec::new(), Vec::new());
    let mut tilted = Vec::new();
    for (p, r) in report {
        match r {
            OcrResult::Converted {
                lines: l,
                fonts: f,
                left: kept,
                tilt,
                unchecked: u,
            } => {
                pages += usize::from(*l > 0);
                lines += l;
                unchecked += u;
                for f in f {
                    if !fonts.contains(&f.as_str()) {
                        fonts.push(f.as_str());
                    }
                }
                let tilt = tilt.as_ref().map(tilt_words);
                tilted.extend(tilt.map(|t| format!("Page {}: {t}.", p + 1)));
                let kept = kept
                    .iter()
                    .map(|(t, why)| format!("Page {}: “{t}”: {why}.", p + 1));
                left.extend(kept);
            }
            // Recognising's and removing's.
            OcrResult::Added { .. } | OcrResult::Removed { .. } => {}
            OcrResult::Skipped(why) => skipped.push(format!("Page {}: {why}", p + 1)),
        }
    }
    let mut text = format!(
        "Text made editable on {}: {}",
        plural(pages, "1 page", "{n} pages"),
        plural(lines, "1 line", "{n} lines")
    );
    if !fonts.is_empty() {
        text.push_str(&format!(", in {}", short_list(&fonts)));
    }
    text.push('.');
    if lines > 0 {
        text.push_str(&format!(
            "\n\nEach line is edited as any page's: double-click a word, or {} for its paragraph. \
             Look the pages over: {} takes them all back to the scan.",
            menu::way(Act::EditParagraph),
            menu::way(Act::Undo)
        ));
    }
    if unchecked > 0 {
        let (words, they, them) = match unchecked {
            1 => ("1 word".to_string(), "it is", "it"),
            n => (format!("{n} words"), "they are", "them"),
        };
        text.push_str(&format!(
            "\n\n{words} that recognising text was unsure of hadn't been checked: {they} \
             written as read, so read the text over, or undo and check {them} first ({}).",
            menu::way(Act::CheckUncertain)
        ));
    }
    if !tilted.is_empty() {
        text.push_str("\n\nTilted pages:");
        for s in tilted.iter().take(12) {
            text.push('\n');
            text.push_str(s);
        }
        if tilted.len() > 12 {
            text.push_str("\n…");
        }
    }
    if !left.is_empty() {
        text.push_str(&format!(
            "\n\n{} left recognised, invisible over the scan:",
            plural(left.len(), "1 line", "{n} lines")
        ));
        for s in left.iter().take(12) {
            text.push('\n');
            text.push_str(s);
        }
        if left.len() > 12 {
            text.push_str("\n…");
        }
    }
    push_skipped(&mut text, &skipped);
    text
}

/// Summary of making one scanned page's text editable as editing started on its print
/// (#347), for a toast: the lines written, and those left as scanned with why. `changed`: the
/// page was read first, so its text can be searched even when none of its lines is written.
fn page_editable_summary(report: &[(usize, OcrResult)], changed: bool) -> String {
    editable_said(report, changed, None)
}

/// Summary of making the text in one area editable (#369), a picture's when `picture`, for a
/// toast, as [`page_editable_summary`] says a page's.
fn area_editable_summary(report: &[(usize, OcrResult)], changed: bool, picture: bool) -> String {
    editable_said(report, changed, Some(picture))
}

/// [`page_editable_summary`], or with `picture` [`area_editable_summary`].
fn editable_said(report: &[(usize, OcrResult)], changed: bool, picture: Option<bool>) -> String {
    let Some((p, r)) = report.first() else {
        let whose = match picture {
            None => "The page's",
            Some(true) => "The picture's",
            Some(false) => "The area's",
        };
        return format!("{whose} text wasn't made editable");
    };
    let n = p + 1;
    // Whose text, where its lines are, and how lines not written are left: one, and more.
    let (scanned, kept) = (["as scanned"; 2], ["as it was", "as they were"]);
    let (whose, on, left_as) = match picture {
        None => (format!("Page {n}'s"), format!("on page {n}"), scanned),
        Some(true) => ("The picture's".into(), "in the picture".into(), kept),
        Some(false) => ("The area's".into(), "in the area".into(), kept),
    };
    let (lines, fonts, left, tilt, unchecked) = match r {
        OcrResult::Converted {
            lines,
            fonts,
            left,
            tilt,
            unchecked,
        } => (*lines, fonts, left, tilt.as_ref(), *unchecked),
        OcrResult::Skipped(why) => return format!("{whose} text wasn't made editable: {why}"),
        OcrResult::Added { .. } | OcrResult::Removed { .. } => {
            return format!("{whose} text wasn't made editable")
        }
    };
    let why = match left.first() {
        Some((_, why)) if left.iter().all(|l| &l.1 == why) => Some(why.as_str()),
        _ => None,
    };
    if lines == 0 {
        let mut text = format!("No line {on} could be made editable");
        match why {
            Some(why) => text.push_str(&format!(": {why}")),
            None if left.len() > 1 => text.push_str(", for several reasons"),
            None => {}
        }
        if changed {
            text.push_str("; its text was recognised, so it can be searched and copied");
        }
        if let Some(t) = tilt {
            text.push_str(&format!("; the page was {}", tilt_words(t)));
        }
        return text;
    }
    let s = if lines == 1 { "" } else { "s" };
    let mut text = format!("{whose} text made editable: {lines} line{s}");
    if !fonts.is_empty() {
        let fonts: Vec<&str> = fonts.iter().map(String::as_str).collect();
        text.push_str(&format!(" in {}", short_list(&fonts)));
    }
    let [one, more] = left_as;
    match (left.len(), why) {
        (0, _) => {}
        (1, Some(why)) => text.push_str(&format!("; one left {one} because {why}")),
        (k, Some(why)) => text.push_str(&format!("; {k} left {more}, each because {why}")),
        (k, None) => text.push_str(&format!("; {k} left {more}, for several reasons")),
    }
    if let Some(t) = tilt {
        text.push_str(&format!("; the page was {}", tilt_words(t)));
    }
    match unchecked {
        0 => {}
        1 => text.push_str("; one word was read unsurely: read it over"),
        k => text.push_str(&format!("; {k} words were read unsurely: read them over")),
    }
    text
}

/// How a page made editable was tilted (#352), as "straightened 2.5°" or "tilted 2.5°, not
/// straightened: why".
fn tilt_words(t: &Tilt) -> String {
    match t {
        Tilt::Straightened(a) => format!("straightened {:.1}°", a.abs()),
        Tilt::Left(a, why) => format!("tilted {:.1}°, not straightened: {why}", a.abs()),
    }
}

/// The text of pages `idx` made editable (#229) with the recogniser `ocr` makes, in `fonts`
/// (#349): whether the pages changed (one read first has, even when none of its lines is
/// written), and the report.
fn editable_pages(
    p: &mut Pdf,
    idx: &[usize],
    ocr: impl FnOnce() -> limarepdf_core::Result<Ocr>,
    fonts: EditableFonts,
) -> limarepdf_core::Result<(bool, Vec<(usize, OcrResult)>)> {
    let ocr = ocr()?;
    let drawn = |p: &Pdf| {
        let ids = p.page_ids();
        (idx.iter())
            .map(|&i| p.doc.get_page_content(ids[i]))
            .collect::<Vec<_>>()
    };
    let was = drawn(p);
    let report = p.ocr_to_text(idx, &ocr, fonts)?;
    Ok((drawn(p) != was, report))
}

/// The text in an area (page, 0-based; box in displayed-page points) made editable (#369)
/// with the recogniser `ocr` makes, in `fonts`, read first when it has no recognised text:
/// whether its page changed (one read first has, even when none of its lines is written), and
/// the report.
fn editable_area(
    p: &mut Pdf,
    (page, rect): (usize, [f32; 4]),
    ocr: impl FnOnce() -> limarepdf_core::Result<Ocr>,
    fonts: EditableFonts,
) -> limarepdf_core::Result<(bool, Vec<(usize, OcrResult)>)> {
    let ocr = ocr()?;
    let drawn = |p: &Pdf| (p.page_ids().get(page)).map(|&id| p.doc.get_page_content(id));
    let was = drawn(p);
    let report = p.ocr_areas_to_text(&[(page, rect)], &ocr, fonts)?;
    Ok((drawn(p) != was, report))
}

fn push_skipped(text: &mut String, skipped: &[String]) {
    if skipped.is_empty() {
        return;
    }
    text.push_str("\n\n");
    text.push_str(&plural(
        skipped.len(),
        "1 page left as it was:",
        "{n} pages left as they were:",
    ));
    for s in skipped.iter().take(12) {
        text.push('\n');
        text.push_str(s);
    }
    if skipped.len() > 12 {
        text.push_str("\n…");
    }
}

/// What to show for a clicked link to an address outside the document. Only web and
/// email addresses are offered for opening; anything else (a local file, a script) is
/// shown but not opened.
fn link_dialog(url: String) -> Dialog {
    let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    if matches!(scheme.as_deref(), Some("http" | "https" | "mailto")) {
        Dialog::OpenLink(url)
    } else {
        Dialog::Message(
            "Link not opened".into(),
            format!("This link goes to:\n\n{url}\n\nLimarePDF only opens web and email links."),
        )
    }
}

/// What a button that fills the form in from a form data file asks (#401): `named`, the
/// file it names, is never opened by itself.
fn button_import_text(named: &str) -> String {
    let named = match limarepdf_core::display_line(named, 80) {
        n if n.is_empty() => String::new(),
        n => format!(", \u{201c}{n}\u{201d}"),
    };
    format!(
        "This button fills in the form from a form data file{named}. LimarePDF doesn't open \
         files a document names by itself: choose the file to fill the form in from."
    )
}

/// A send button's email (#401): the email app opened with a message to `url` (`mailto:`),
/// and the folder of `file`, the form as saved, shown for attaching it.
fn email_with_folder(ctx: &egui::Context, url: &str, file: &Path) {
    #[cfg(test)]
    tests::EMAILED.with(|e| e.borrow_mut().push((url.to_string(), file.to_path_buf())));
    ctx.open_url(egui::OpenUrl::new_tab(url));
    // Nothing is said when it can't be shown: the button's question named the address to
    // attach it for.
    let _ = crate::launch::show_in_folder(file);
}

/// What Resize pages did to the `asked` pages (#248), and whether it changed any: those
/// resized to `paper` (its name, or its size), those already that size, and those whose
/// content passes the paper's edges.
fn resize_summary(done: &limarepdf_core::Resized, asked: usize, paper: &str) -> (bool, String) {
    let range = limarepdf_core::format_page_range;
    let mut text = match done.resized.len() {
        0 if asked == 1 => format!("The page is already {paper}: nothing changed."),
        0 => format!("The pages are already {paper}: nothing changed."),
        1 => format!("Resized 1 page to {paper}. Undo brings it back."),
        n => format!("Resized {n} pages to {paper}. Undo brings them back."),
    };
    let same = asked.saturating_sub(done.resized.len());
    if same > 0 && !done.resized.is_empty() {
        let were = plural(same, "1 page was", "{n} pages were");
        text.push_str(&format!(" {were} already {paper}."));
    }
    if !done.cut.is_empty() {
        let pages = plural(done.cut.len(), "page", "pages");
        text.push_str(&format!(
            " On {pages} {}, the content passes the paper's edges: that part doesn't show, \
             but stays in the file.",
            range(&done.cut)
        ));
    }
    (!done.resized.is_empty(), text)
}

/// What Trim white margins did (#248), and whether it changed any page: those cropped to
/// what is drawn on them, and those left as they were, blank or with something on them that
/// can't be drawn.
fn trim_summary(t: &limarepdf_core::Trimmed) -> (bool, String) {
    let mut text = match t.cropped.len() {
        0 => "No white margins to trim.".to_string(),
        1 => "Trimmed the white margins of 1 page. Undo brings it back.".to_string(),
        n => format!("Trimmed the white margins of {n} pages. Undo brings them back."),
    };
    let left = |pages: &[usize], one: &str, many: &str| match pages.len() {
        0 => String::new(),
        1 => format!(" Left page {} as it was: {one}.", pages[0] + 1),
        _ => format!(
            " Left pages {} as they were: {many}.",
            limarepdf_core::format_page_range(pages)
        ),
    };
    text.push_str(&left(&t.blank, "it is blank", "they are blank"));
    text.push_str(&left(
        &t.unsure,
        "something on it can't be drawn, so where it ends isn't known",
        "something on them can't be drawn, so where it ends isn't known",
    ));
    (!t.cropped.is_empty(), text)
}

/// Summary of a scan optimisation for the user, and whether any page changed.
fn scan_summary(report: &[(usize, ScanResult)]) -> (bool, String) {
    let (mut n, mut before, mut after) = (0, 0, 0);
    let (mut skipped, mut same, mut kept) = (Vec::new(), Vec::new(), Vec::new());
    for (p, r) in report {
        match r {
            ScanResult::Optimized {
                before: b,
                after: a,
                original_kept,
                ..
            } => {
                n += 1;
                before += b;
                after += a;
                if *original_kept {
                    kept.push((p + 1).to_string());
                }
            }
            ScanResult::SameImage(first) => {
                n += 1;
                same.push(format!(
                    "Page {}: the same picture as page {}, optimised with it.",
                    p + 1,
                    first + 1
                ));
            }
            ScanResult::Skipped(why) => skipped.push(format!("Page {}: {why}", p + 1)),
        }
    }
    let mb = |b: usize| b as f64 / 1e6;
    let mut text = format!(
        "{} optimised: images {:.1} MB -> {:.1} MB.",
        plural(n, "1 page", "{n} pages"),
        mb(before),
        mb(after)
    );
    for s in same.iter().take(12) {
        text.push('\n');
        text.push_str(s);
    }
    if same.len() > 12 {
        text.push_str("\n…");
    }
    match kept.len() {
        0 => {}
        1 => text.push_str(&format!(
            "\n\nPage {}'s original picture is also used elsewhere in the document (on a page \
             that wasn't selected, for example). It stays there, so the file holds both.",
            kept[0]
        )),
        _ => text.push_str(&format!(
            "\n\nThe original pictures of pages {} are also used elsewhere in the document \
             (on pages that weren't selected, for example). They stay there, so the file \
             holds both versions.",
            kept.join(", ")
        )),
    }
    push_skipped(&mut text, &skipped);
    (n > 0, text)
}

/// Page images to write, once the folder is chosen.
#[derive(Clone)]
struct ImageExport {
    pages: Vec<usize>,
    dpi: f32,
    format: ImageFormat,
    dir: PathBuf,
    stem: String,
}

/// The document in front split into files in `dir`, named from `stem`.
#[derive(Clone)]
struct SplitFiles {
    by: SplitBy,
    dir: PathBuf,
    stem: String,
}

/// Every picture of the document in front to save in `dir`, named from `stem` (NEW-09).
#[derive(Clone)]
struct PicturesTo {
    dir: PathBuf,
    stem: String,
}

/// Files about to be written, replacing files of the same names.
#[derive(Clone)]
enum Replacing {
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
struct Asked {
    tab: u64,
    /// Boxed, to keep [`Dialog`] small.
    state: Box<State>,
}

impl Asked {
    fn of(t: &Tab) -> Self {
        Self {
            tab: t.id,
            state: Box::new(t.state()),
        }
    }
}

/// Apply redactions or Remove hidden information answered (PB-163): run on the window's
/// thread once the status bar's busy sign for it is on screen ([`App::remove_now`]).
struct Removing {
    asked: Asked,
    /// The kinds of hidden information to remove; none for the redactions.
    hidden: Option<Vec<limarepdf_core::Hidden>>,
    /// The frame it was answered in; the next one shows the sign.
    frame: u64,
}

impl Removing {
    /// The busy sign's text, with the frame it was answered in.
    fn sign(&self) -> (u64, &'static str) {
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
enum Closing {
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
    fn saved(&self) -> Option<u64> {
        match self {
            Closing::Tab { tab, .. } => Some(*tab),
            Closing::Quit { saving, .. } => *saving,
        }
    }
}

/// The dialogs left: settings live in the inspector.
enum Dialog {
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
    fn asked_mut(&mut self) -> Option<&mut Asked> {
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
    fn saving(&self) -> bool {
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
    fn quitting(&self) -> bool {
        matches!(
            self,
            Dialog::ConfirmQuit | Dialog::ConfirmClose(_, true) | Dialog::ConfirmStopTasks(..)
        )
    }
}

/// Why a signed document with redactions applied or hidden information removed is saved
/// by writing the whole file.
const SCRUBBED: &str = "you applied redactions or removed hidden information, and the version \
                        that was signed would still hold everything removed";

/// Why a signed document that was repaired to open it is saved by writing the whole file.
const REPAIRED: &str = "the file is damaged, and LimarePDF repaired it to open it";

/// Why a signed document restored from a recovery copy is saved by writing the whole file.
const RECOVERED: &str = "this is a recovered copy, and LimarePDF doesn't have the file as it \
                         was signed";

/// What a save that replaced the file but couldn't confirm it on disk says (decision D7).
pub const NOT_CONFIRMED: &str = "The file was saved, but your system couldn't confirm it is \
                                 safely on disk. If the computer lost power just now, save it \
                                 again.";

/// Whether `e` is a save that replaced the file but couldn't confirm it on disk: the file
/// is the new one, never the old one kept.
pub fn not_confirmed(e: &anyhow::Error) -> bool {
    e.downcast_ref::<limarepdf_core::NotConfirmed>().is_some()
}

/// A write that replaced its file: done, or done but not confirmed on disk, with why the
/// system couldn't confirm it (decision D7). Any other failure is returned.
pub fn unconfirmed(r: anyhow::Result<()>) -> anyhow::Result<Option<String>> {
    match r {
        Ok(()) => Ok(None),
        Err(e) => match e.downcast_ref::<limarepdf_core::NotConfirmed>() {
            Some(n) => Ok(Some(n.why.clone())),
            None => Err(e),
        },
    }
}

/// `why` the system couldn't confirm a file written is safely on disk, said after "but".
pub fn unconfirmed_text(why: &str) -> String {
    format!("your system couldn't confirm it is safely on disk ({why})")
}

/// What a change to the trust list adds to its sentence when the list was written but not
/// confirmed on disk.
fn trust_unsure(why: Option<String>) -> String {
    why.map_or_else(String::new, |why| {
        format!(", but your system couldn't confirm the trust list is safely on disk ({why})")
    })
}

/// A file LimarePDF wrote from a tab, to open in its place ([`App::open_written`]).
struct WrittenFile {
    path: PathBuf,
    bytes: Arc<[u8]>,
    /// The password it opens with, for a password-protected one.
    password: Option<String>,
    /// Whether it was confirmed on disk (decision D7).
    confirmed: bool,
}

/// Why a document set to be saved with a password isn't signed: signing writes it with the
/// protection its file has, so the signed file wouldn't have the password set (#251).
fn protected_save_not_signed() -> String {
    format!(
        "You set a password that applies when you save, but signing writes the document with \
         the protection its file already has, if any, so the signed file wouldn't have that \
         password. To sign with it, save the document, reload it ({}) and sign it. To sign \
         without it, take the password off first ({}).",
        menu::way(Act::Reload),
        menu::way(Act::Security)
    )
}

/// Signing at `place` (`certify`: certifying), waiting for the permissions password of the
/// protected document, whose security settings don't allow it otherwise (#251).
struct PermissionsAsk {
    asked: Asked,
    form: dlg::PermissionsPassword,
    place: limarepdf_core::SignPlace,
    certify: bool,
}

/// A signed document with its edits added after what was signed, ready to write once the
/// user agrees that the signatures will report changes they don't allow.
struct SaveDisallowed {
    as_new: bool,
    /// The tab, as it was when the file was made from it.
    asked: Asked,
    bytes: Vec<u8>,
    disallowed: limarepdf_core::DisallowedChanges,
}

/// A print job waiting for the user to agree that these fields won't show on paper:
/// LimarePDF can't draw their values, and they have no drawing of their own.
struct PrintFields {
    asked: Asked,
    fields: Vec<String>,
    pages: Vec<usize>,
    opts: print::PrintOptions,
}

/// What selected text is printed or saved from, taken from the tab so a background job
/// can build the new document.
enum Excerpt {
    /// Pages cropped to these rectangles.
    Pages(Vec<(usize, [f32; 4])>),
    /// The words, on pages of this size.
    Text(String, (f32, f32)),
}
impl Excerpt {
    fn new(t: &Tab, layout: dlg::Layout) -> Self {
        let rects = t.ed.selected_rects();
        match layout {
            // The full page width, margins included; `excerpt` clips to the page.
            dlg::Layout::Original => Excerpt::Pages(
                rects
                    .into_iter()
                    .map(|(p, r)| (p, [0.0, r[1], f32::MAX, r[3]]))
                    .collect(),
            ),
            _ => {
                let page = rects.first().map_or(0, |r| r.0);
                let size = t.pdf.page_size(page).unwrap_or((612.0, 792.0));
                Excerpt::Text(t.ed.selected_text().unwrap_or_default(), size)
            }
        }
    }

    fn build(&self, p: &Pdf) -> limarepdf_core::Result<Pdf> {
        match self {
            Excerpt::Pages(rects) => p.excerpt(rects),
            Excerpt::Text(text, size) => Pdf::from_text(text, *size),
        }
    }
}

/// Title of the OCR background job, also used to recognise its result.
const OCR_JOB: &str = "Recognise text";
/// Title of Make text editable's job (#229): a scan's text is there after it too.
const OCR_TEXT_JOB: &str = "Make text editable";
/// Title of the job making a scanned page's text editable as editing starts on its print
/// (#347): said in a toast, the line clicked opened after it.
const OCR_EDIT_JOB: &str = "Make the page's text editable";
/// Title of an area's OCR job (#226), its own: the rest of a scan is still to recognise, so
/// the scan banner stays.
const OCR_AREA_JOB: &str = "Recognise text in an area";
/// Title of the job making an area's text editable, a picture's (#369): said in a toast, the
/// line clicked opened after it when editing started on the picture.
const OCR_AREA_EDIT_JOB: &str = "Make text editable in an area";
/// Title of Remove recognised text's job, which leaves scans without text again.
const OCR_REMOVE_JOB: &str = "Remove recognised text";
/// Title of the printing background job: quitting waits for it (PB-88).
const PRINT_JOB: &str = "Print";
/// Title of Reduce file size's background job (ENH-19).
const REDUCE_JOB: &str = "Reduce file size";
/// Title of Detect fields' background job (#234): the arrow and the Form fields view after
/// it, its progress and Cancel in the status bar ([`Detecting`]).
const DETECT_JOB: &str = "Detect fields";
/// Title of Resize pages' job (#248), said in a toast with Undo.
const RESIZE_JOB: &str = "Resize pages";
/// Title of Trim white margins' job (#248), said in a toast with Undo.
const TRIM_JOB: &str = "Trim white margins";

/// Detect fields' job under way (#234): how many of its pages are done, and its Cancel;
/// first, how many of the `scans` among them are recognised (`read`).
struct Detecting {
    job: u64,
    pages: usize,
    done: Arc<AtomicUsize>,
    scans: usize,
    read: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Detecting {
    /// What the status bar says of it.
    fn said(&self) -> String {
        let read = self.read.load(Ordering::Relaxed);
        match read < self.scans {
            true => format!("Recognising text: {read} of {}", pages_said(self.scans)),
            false => format!(
                "Detecting fields: {} of {}",
                self.done.load(Ordering::Relaxed),
                pages_said(self.pages)
            ),
        }
    }
}

/// Title of Gather form data's background job and its messages (#428): its progress and
/// Cancel in the status bar ([`GatheringJob`]).
const GATHER_JOB: &str = "Gather form data";

/// Gather form data's job under way (#428): how many of its files are read, and its Cancel.
/// It belongs to no tab: the sheet is written whatever is open.
struct GatheringJob {
    job: u64,
    files: usize,
    done: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl GatheringJob {
    /// What the status bar says of it.
    fn said(&self) -> String {
        let files = plural(self.files, "1 file", "{n} files");
        let done = self.done.load(Ordering::Relaxed);
        format!("Gathering form data: {done} of {files}")
    }
}

/// Import form data's question about a sheet of several rows (#428), and the sheet.
struct SheetRowAsk {
    choice: dlg::SheetRow,
    sheet: limarepdf_core::Sheet,
}

/// Title of the split background job and its messages.
const SPLIT_JOB: &str = "Split into files";

/// Title of Replace all's review and messages (NEW-04b).
const REPLACE_ALL: &str = "Replace all";

/// Said when something is pasted while a task changes the document.
const PASTE_WAITS: &str = "Paste waits until the task under way finishes";

/// Atop the inspector, greyed while a task changes the document (#444).
const HELD_WAITS: &str = "Changes wait until the task under way finishes.";

/// Ends what a job wrote, printed or failed with when its tab was closed meanwhile (PB-87).
fn closed_meanwhile(name: &str) -> String {
    format!("(This was for \"{name}\", which was closed while it ran.)")
}

/// A job's changed document, made for a tab closed meanwhile (PB-87).
fn discarded(name: &str) -> String {
    format!("\"{name}\" was closed while this ran, so its result was discarded.")
}

/// Width of the inspector panel, and of its rail when collapsed (build plan 2.2's
/// workspace: 205 points).
const INSPECTOR_WIDTH: f32 = 205.0;
const RAIL_WIDTH: f32 = 36.0;
/// Width of the side panel showing the pages, as the workspace has it.
const SIDE_WIDTH: f32 = 132.0;
/// Width of the side panel showing search results, bookmarks, comments or signatures.
const SIDE_TEXT_WIDTH: f32 = 220.0;
/// Below this window width the inspector collapses to its strip by itself.
const NARROW_WIDTH: f32 = 960.0;
/// Below this window width the side panel folds away by itself (View > Side panel brings
/// it back).
const SIDE_NARROW_WIDTH: f32 = 760.0;
/// Below this window height the commands are compact by themselves (Compact commands).
const SHORT_HEIGHT: f32 = 600.0;

/// Copy, Cut or Paste in the band, for the text being typed: asked of the system once the
/// typing has the keyboard back ([`App::clipboard`]).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Clip {
    Copy,
    Cut,
    Paste,
}

/// An accessible name for a control showing only an icon.
fn named(label: &str) -> egui::WidgetInfo {
    egui::WidgetInfo::labeled(egui::Role::Button, true, label)
}

/// How long the undo toast stays, in seconds.
const TOAST_SECONDS: f64 = 6.0;
/// How long a toast offering a next step stays, in seconds: time to read it and choose.
const TOAST_NEXT_SECONDS: f64 = 10.0;

/// How long Paste waits for the system's clipboard before saying nothing came, in seconds:
/// a picture takes several frames to come on X11 (#463's click-through), where one frame was
/// waited and the picture came after the word that nothing had.
const PASTE_WAIT: f64 = 1.0;
const NOTHING_TO_PASTE: &str = "There's nothing on the clipboard to paste here";
/// How long a toast waits while its tab is behind another, in seconds, and the least it
/// shows for when that tab comes back to the front within the wait.
const TOAST_AWAY: f64 = 30.0;
const TOAST_BACK: f64 = 3.0;

/// A brief notice at the bottom of the window about something that happened in one tab,
/// shown while that tab is in front. Undo takes back the change it tells of, and goes as
/// soon as that change isn't the last thing in the tab (BUG-02).
struct Toast {
    tab: u64,
    text: String,
    /// The tab's [`Tab::history`] just after the change, for a change Undo takes back.
    undo: Option<(u64, usize, usize)>,
    /// The area whose text was just recognised (page, box in displayed-page points, whether
    /// it is a picture's), which Make text editable makes editable next (#369).
    then: Option<(usize, [f32; 4], bool)>,
    /// The frame it was made in ([`egui::Context::cumulative_pass_nr`]) and how long it shows.
    made: (u64, f64),
    /// When it goes away (egui input time), while its tab is in front; `None` until the frame
    /// after the one it was made in, which starts its time (#393): a file chooser holds up the
    /// frame it closes in, whose time is from before it opened.
    until: Option<f64>,
    /// While its tab is behind another: since when, and the seconds it had left.
    away: Option<(f64, f64)>,
}

/// The command palette (Ctrl+Shift+P) while it is open.
#[derive(Default)]
struct Palette {
    query: String,
    /// Highlighted row among the matches.
    row: usize,
}

pub struct App {
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    dialog: Dialog,
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
    /// The side panel at the left: pages, search results, bookmarks, comments, signatures.
    side: Panel,
    status: String,
    last_title: String,
    quit_ok: bool,
    /// A background job (scan optimisation, OCR) is running.
    busy: bool,
    /// The languages OCR can read: see [`ocr_readable`].
    ocr_readable: Vec<OcrLanguage>,
    /// The click on a scan's print whose page's text is being made editable (#347), or on a
    /// picture's (#369): its line opens when the job is done.
    scan_click: Option<ScanClick>,
    /// The area whose text is being recognised (page, box in displayed-page points, whether
    /// it is a picture's): the toast saying it was offers to make it editable (#369).
    area_read: Option<(usize, [f32; 4], bool)>,
    palette: Option<Palette>,
    /// The inspector at the right (else collapsed to its strip).
    inspector: Panel,
    /// The collapsed inspector's contents are shown in a pop-out over the pages.
    popout: bool,
    /// The panels whose edge the user is moving: their width is kept once let go.
    resizing: Vec<&'static str>,
    /// The band's name chosen: its commands show under the names (ENH-38).
    band: Band,
    /// Copy, Cut or Paste clicked in the band for the text being typed (its box's id),
    /// waiting for that box to have the keyboard back.
    clip: Option<(Clip, egui::Id)>,
    /// Pages copied, to paste in any tab (PF-48). Pages cut wait in their tab
    /// ([`Tab::cut_pages`]); one or the other, never both.
    copied_pages: Option<CopiedPages>,
    /// Form fields cut or copied, to paste in any tab (#402); never with pages.
    copied_fields: Option<Held<limarepdf_core::CopiedFields>>,
    /// Objects cut or copied, to paste in any tab (#240); never with pages or fields.
    copied_objects: Option<Held<limarepdf_core::CopiedObjects>>,
    /// What the system's clipboard was given with the pages, fields or objects held.
    gave: Option<Gave>,
    /// Pictures of objects copied drawn on a thread for the system's clipboard (NEW-09's
    /// stage 3, #240), counted: what is copied or cut later replaces one still being drawn.
    picture_copies: u64,
    /// What is typed in the status bar's page box while it has the keyboard (#453), and
    /// that its text is to be selected when next drawn.
    page_box: Option<String>,
    page_box_select: bool,
    /// When Paste asked the system for its clipboard (egui input time), waiting for what it
    /// holds; nothing coming in [`PASTE_WAIT`] is said.
    paste_asked: Option<f64>,
    /// Redactions or hidden information to remove once the busy sign is shown.
    removing: Option<Removing>,
    /// The Undo and Redo buttons, as last drawn: a click on them leaves the keyboard in
    /// the text box that has it.
    undo_buttons: Vec<egui::Rect>,
    /// This frame's click is on Undo or Redo while a text box has the keyboard.
    undo_held: bool,
    /// Undo or Redo clicked while a text box had the keyboard, sent to it as its key on the
    /// next frame.
    undo_in_box: Option<Act>,
    /// This frame's Esc left a box of the band or the inspector, with typing open on the
    /// page: it goes back to the typing, which stays open.
    esc_to_typing: bool,
    /// The commands' state as this frame drew them, while the commands clicked in it run: a
    /// toggle goes by what it showed, as its click may have changed what it shows (a line
    /// being edited ends when Edit text is clicked).
    shown: Option<Ctx>,
    /// The text box the keyboard last left: its id, and its tab's id and revision then.
    left_box: Option<(egui::Id, u64, u64)>,
    /// The id of the tab that was in front last frame.
    front: Option<u64>,
    /// The width of the status bar's controls at its right, as last drawn.
    status_width: Option<f32>,
    /// The width of the controls at the commands' right (Print and the compact commands
    /// button; in Minimal, Find, Tools, the inspector, Print and More), as last drawn.
    commands_right: Option<f32>,
    /// The width of the interface's switch at the tab strip's right end, as last drawn.
    switch_width: Option<f32>,
    /// The width of Minimal's Tools button, as last drawn, for the row's More (ENH-45).
    tools_width: Option<f32>,
    /// The File menu's button, as last drawn; and whether Tools' All commands asked for its
    /// menu, opened in the next frame (ENH-45).
    file_button: Option<egui::Id>,
    open_file_menu: bool,
    /// Frames left in which the keyboard, if a switch of interface left it nowhere, goes
    /// back to the typing or to the switch (ENH-45).
    refocus: u8,
    /// The desktop's accent colour being read off the window's thread ([`App::read_accent`]).
    accent_read: Option<Receiver<Option<egui::Color32>>>,
    /// The window has been fitted to its monitor, at the first frame the monitor's size was known.
    fitted: bool,
    /// The window's regions, which F6 moves the keyboard between (ENH-10).
    regions: Regions,
    /// The control that had the keyboard last frame (see [`page_text::fresh_history`]).
    keyboard: Option<egui::Id>,
    /// At most one for each tab.
    toasts: Vec<Toast>,
    /// Recently opened files, kept between runs.
    recent: Recent,
    /// Settings kept between runs (the theme).
    settings: Settings,
    /// The Details window: the tab's id and the signature's place in its report.
    sig_details: Option<(u64, usize)>,
    /// Asking before trusting a certificate.
    trust_ask: Option<TrustAsk>,
    /// Counts the trust list's changes made here, so that what asking online found is
    /// judged with the list as it is when it comes back.
    trust_changes: u64,
    /// The Trusted certificates window, when open.
    trusted: Option<TrustedWindow>,
    /// The Digital IDs window, when open.
    ids_window: Option<IdsWindow>,
    /// The folder of digital IDs, where none of the app's writers writes (PB-170); `None`
    /// when there is no settings folder.
    id_folder: Option<PathBuf>,
    /// The signing window, when open.
    sign_window: Option<SignWindow>,
    /// The long-term validation window, when open (#252).
    validation_window: Option<ValidationWindow>,
    /// Crash recovery: this run's copies, and the copies an earlier run left.
    rescue: recover::Rescue,
    /// The files being read for tabs, so that opening one again while it is read doesn't
    /// give it a second tab.
    opening: Vec<PathBuf>,
    /// The user said to replace this version of the tab's file, which another app or tab
    /// changed (see [`Dialog::ConfirmStale`]).
    replace_ok: Option<(u64, disk::Version)>,
    /// The window had the keyboard last frame: getting it back, the tabs' files are
    /// checked for changes made meanwhile.
    focused: bool,
    /// The tab and selection last offered for the PRIMARY selection ([`App::offer_selection`]).
    offered: Option<(u64, Selection)>,
    /// The settings or recent files couldn't be saved, and that was said: once a session
    /// ([`App::say_unsaved`]).
    said_unsaved: bool,
    /// Dialogs waiting, in turn, for the one open to be answered (BUG-07).
    waiting: VecDeque<Dialog>,
    /// A file being read again with the password given for it: the dialogs waiting wait
    /// for the result, so that a wrong password is asked for again first.
    retrying: Option<PathBuf>,
    /// The number of the last search for printers started (see [`dlg::Search`]).
    searches: u64,
    /// The printers last found, with the number of the search that found them, and each
    /// printer's paper sizes, kept for the session: Print opens with them while it looks
    /// again (ENH-47).
    printers_known: Option<(u64, Vec<print::Printer>)>,
    papers_known: std::collections::HashMap<String, print::PaperList>,
    /// Closing a tab or quitting, once a document is saved (ENH-01).
    closing: Option<Closing>,
    /// Files the system asks to open, from Finder on macOS (BUG-28).
    incoming: Incoming,
    /// Saves being written on their threads (ENH-35), and the number of the last one.
    saves: Vec<save::Running>,
    saves_made: u64,
    /// What waits for a save to end.
    after_saves: Vec<AfterSave>,
    /// The files saves, jobs and signing are writing (S1-03).
    destinations: Destinations,
    /// The number of the last background job started, and those running (PB-88).
    jobs_made: u64,
    jobs: Vec<Job>,
    /// The command whose files are being read to add to a tab (Append PDFs, Insert PDF
    /// pages), while they are: the status bar shows it (#458).
    appending: Option<&'static str>,
    /// Detect fields' job, while it runs (#234).
    detecting: Option<Detecting>,
    /// Gather form data's job, while it runs (#428).
    gathering: Option<GatheringJob>,
    /// This run's folder for attached files opened outside LimarePDF (#245), removed at
    /// close.
    opened: crate::opened::Opened,
    /// Tests: the next save's thread waits for this before writing.
    #[cfg(test)]
    save_gate: Option<Receiver<()>>,
    /// Tests: the next background job's thread waits for this before its work.
    #[cfg(test)]
    job_gate: Option<Receiver<()>>,
}

/// A background job running on its thread: a [`Loaded::Job`] or Replace all's preparation.
struct Job {
    id: u64,
    title: &'static str,
    /// The document's name, for the question quitting asks while it runs.
    name: String,
    /// It writes files or prints: quitting waits for it to end. Any other job only changes
    /// the document, and quitting asks before stopping it.
    writes: bool,
    /// The tab whose document it changes: changes to that document wait for it, as one
    /// made meanwhile would throw its result away (#444).
    holds: Option<u64>,
    /// Quit now was chosen while it ran: quitting, asked for again, asks again.
    stop_ok: bool,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        settings: Settings,
        files: Vec<PathBuf>,
        page: Option<usize>,
    ) -> Self {
        theme::install(&cc.egui_ctx);
        cc.egui_ctx.set_theme(settings.theme);
        crate::font_list::warm(&cc.egui_ctx);
        let mut app = Self::with(settings, Recent::load());
        // The desktop's accent before the first frame, unless the desktop is slow to say:
        // then it comes in as soon as it is known.
        app.read_accent(&cc.egui_ctx);
        if let Some(rx) = &app.accent_read {
            if let Ok(accent) = rx.recv_timeout(std::time::Duration::from_millis(300)) {
                theme::set_accent(&cc.egui_ctx, accent);
                app.accent_read = None;
            }
        }
        app.incoming = Incoming::system().clone();
        app.incoming.wake(&cc.egui_ctx);
        // The app menu's Quit asks about unsaved work too, now that the menu exists (#437).
        #[cfg(target_os = "macos")]
        crate::macos::route_quit();
        app.start_recovery(&cc.egui_ctx, files, page);
        // Attached files opened by runs that stopped without closing (#245), on a thread of
        // its own: the temporary folder may be large.
        std::thread::spawn(|| crate::opened::clear_left(&std::env::temp_dir()));
        timing::mark("app made", String::new);
        app
    }

    /// Opens the files given on the command line: PDFs in tabs of their own, images as one
    /// new document.
    fn open_startup(&mut self, ctx: &egui::Context, files: Vec<PathBuf>, page: Option<usize>) {
        let (images, pdfs): (Vec<_>, Vec<_>) = files.into_iter().partition(|p| is_image(p));
        for f in pdfs {
            self.spawn_open(ctx, f, None, page);
        }
        if !images.is_empty() {
            self.new_from_images(ctx, &images);
        }
    }

    /// An app with no tabs.
    fn with(settings: Settings, recent: Recent) -> Self {
        let (tx, rx) = channel();
        let ocr_readable = ocr_readable(&settings);
        Self {
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            dialog: Dialog::None,
            tx,
            rx,
            side: Panel::new(settings.navigation_panel),
            status: String::new(),
            last_title: String::new(),
            quit_ok: false,
            busy: false,
            ocr_readable,
            scan_click: None,
            area_read: None,
            palette: None,
            inspector: Panel::new(settings.inspector_panel),
            popout: false,
            resizing: Vec::new(),
            band: Band::default(),
            clip: None,
            copied_pages: None,
            copied_fields: None,
            copied_objects: None,
            gave: None,
            picture_copies: 0,
            page_box: None,
            page_box_select: false,
            paste_asked: None,
            removing: None,
            undo_buttons: Vec::new(),
            undo_held: false,
            undo_in_box: None,
            esc_to_typing: false,
            shown: None,
            left_box: None,
            front: None,
            status_width: None,
            commands_right: None,
            switch_width: None,
            tools_width: None,
            file_button: None,
            open_file_menu: false,
            refocus: 0,
            accent_read: None,
            fitted: false,
            regions: Regions::default(),
            keyboard: None,
            toasts: Vec::new(),
            recent,
            settings,
            sig_details: None,
            trust_ask: None,
            trust_changes: 0,
            trusted: None,
            ids_window: None,
            id_folder: limarepdf_core::IdStore::default_dir(),
            sign_window: None,
            validation_window: None,
            rescue: recover::Rescue::default(),
            opening: Vec::new(),
            replace_ok: None,
            focused: true,
            offered: None,
            said_unsaved: false,
            waiting: VecDeque::new(),
            retrying: None,
            searches: 0,
            printers_known: None,
            papers_known: std::collections::HashMap::new(),
            closing: None,
            incoming: Incoming::default(),
            saves: Vec::new(),
            saves_made: 0,
            after_saves: Vec::new(),
            destinations: Destinations::default(),
            jobs_made: 0,
            jobs: Vec::new(),
            appending: None,
            detecting: None,
            gathering: None,
            opened: crate::opened::Opened::default(),
            #[cfg(test)]
            save_gate: None,
            #[cfg(test)]
            job_gate: None,
        }
    }

    /// Opens the PDF at `path` in a tab of its own. A file open already, by any path or
    /// link to it, or being opened, isn't opened again: its tab comes to the front, and its
    /// file is checked for changes made since it was read (BUG-06).
    fn spawn_open(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        password: Option<String>,
        page: Option<usize>,
    ) {
        if let Some(i) = self.tab_of(&path, None) {
            self.active = i;
            if let Some(p) = page {
                self.tabs[i].go_to(p.saturating_sub(1));
            }
            self.check_disk(ctx, Some(self.tabs[i].id));
            return;
        }
        if !self.reading(&path) {
            self.read_file(ctx, path, password, page, None);
        }
    }

    /// Shows `d` once the dialog open now, and those waiting before it, are answered: a
    /// result coming in the background never replaces a question (BUG-07). Files that
    /// can't be opened, waiting together, are told about in one message.
    fn show(&mut self, d: Dialog) {
        if let Dialog::Message(title, text) = &d {
            if title == CANNOT_OPEN {
                let same = self.waiting.iter_mut().find_map(|w| match w {
                    Dialog::Message(t, x) if t == CANNOT_OPEN || t == CANNOT_OPEN_SEVERAL => {
                        Some((t, x))
                    }
                    _ => None,
                });
                if let Some((t, x)) = same {
                    *t = CANNOT_OPEN_SEVERAL.into();
                    x.push_str("\n\n");
                    x.push_str(text);
                    return;
                }
            }
        }
        self.waiting.push_back(d);
        self.next_dialog();
    }

    /// Asks for a password, `again` (after a wrong one, or the file skipped before it)
    /// ahead of the dialogs waiting.
    fn ask_password(&mut self, d: Dialog, again: bool) {
        if again {
            self.waiting.push_front(d);
            self.next_dialog();
        } else {
            self.show(d);
        }
    }

    /// Opens the next dialog waiting, once none is open and no password given is being
    /// tried.
    fn next_dialog(&mut self) {
        if matches!(self.dialog, Dialog::None) && self.retrying.is_none() {
            if let Some(d) = self.waiting.pop_front() {
                self.dialog = d;
            }
        }
    }

    /// The file at `path` was read, or couldn't be: it isn't being opened any more.
    fn opened(&mut self, path: &Path) {
        if let Some(i) = self.opening.iter().position(|p| p == path) {
            self.opening.remove(i);
        }
        if self.retrying.as_deref() == Some(path) {
            self.retrying = None;
        }
    }

    /// Reads the PDF at `path` in the background, for a new tab or (`into`) to reload one.
    fn read_file(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        password: Option<String>,
        page: Option<usize>,
        into: Reloading,
    ) {
        self.opening.push(path.clone());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            timing::mark("open start", || path.display().to_string());
            type Read = (Pdf, Option<Arc<[u8]>>, disk::Version);
            let open = || -> limarepdf_core::Result<Read> {
                // The message names the file (`unreadable`).
                let (bytes, version) = disk::read(&path)?;
                let pdf = Pdf::from_bytes(&bytes, password.as_deref())?;
                // Signed files keep their bytes, to check and for View signed version.
                let signed = pdf.has_signature_fields().then(|| Arc::from(bytes));
                Ok((pdf, signed, version))
            };
            let read = crate::guard(open);
            timing::mark("open end", || {
                let how = if read.is_ok() { "read" } else { "failed" };
                format!("{} {how}", path.display())
            });
            let msg = match read {
                Ok((pdf, signed, version)) => Loaded::Ok {
                    path,
                    page,
                    signed: signed.map(|b| (b, password.clone())),
                    password: password.filter(|_| pdf.encrypted()),
                    pdf,
                    version,
                    into,
                },
                Err(e) => {
                    if needs_password(&e) {
                        Loaded::NeedPassword {
                            path,
                            error: password.map(|_| INCORRECT_PASSWORD.to_string()),
                            page,
                            into,
                        }
                    } else {
                        let text = unreadable(&path, &e);
                        Loaded::Err(path, text)
                    }
                }
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    /// Reads tab `i`'s file again into it, as it now is.
    fn reload(&mut self, ctx: &egui::Context, i: usize) {
        let Some(t) = self.tabs.get(i) else {
            return;
        };
        let (Some(path), into) = (t.path.clone(), Some((t.id, t.revision))) else {
            return;
        };
        if !self.reading(&path) {
            self.read_file(ctx, path, None, None, into);
        }
    }

    /// Checks in the background whether the files of the tabs (or of tab `only`) still hold
    /// what the tabs last read or saved; a tab whose file another app or tab changed shows
    /// a banner about it.
    fn check_disk(&self, ctx: &egui::Context, only: Option<u64>) {
        let files: Vec<_> = self
            .tabs
            .iter()
            .filter(|t| only.is_none_or(|id| id == t.id))
            .filter_map(|t| Some((t.id, t.path.clone()?, t.disk.clone()?)))
            .collect();
        if files.is_empty() {
            return;
        }
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let found = files
                .into_iter()
                .filter_map(|(id, path, known)| {
                    let now = disk::compare(&path, &known).ok()?;
                    Some((id, known, now))
                })
                .collect();
            let _ = tx.send(Loaded::Disk(found));
            ctx.request_repaint();
        });
    }

    fn add_tab(
        &mut self,
        ctx: &egui::Context,
        pdf: Pdf,
        path: Option<PathBuf>,
        page: Option<usize>,
        dirty: bool,
    ) -> bool {
        let colours = self.colours(ctx);
        let tab = crate::guard(|| {
            Tab::new(ctx, self.next_id, pdf, path, colours).map_err(anyhow::Error::msg)
        });
        match tab {
            Ok(mut t) => {
                self.next_id += 1;
                // A repaired file counts as changed until the repaired copy is saved.
                t.mark_saved(!(dirty || t.pdf.repaired()));
                t.ed.form.highlight = self.settings.fields_shown;
                t.use_labels = self.settings.page_labels;
                t.ed.keep.clone_from(&self.settings.keep_tools);
                // The document's own viewer preferences, else the app's defaults. A page
                // asked for on the command line wins over the document's opening page.
                let prefs = t.pdf.view_prefs();
                (t.layout, t.cover) = match prefs.layout {
                    Some(l) => Layout::from_open(l, self.settings.cover),
                    None => (self.settings.layout, self.settings.cover),
                };
                if let Some(panel) = prefs.panel {
                    t.side = match panel {
                        OpenPanel::Pages => Side::Pages,
                        OpenPanel::Bookmarks => Side::Bookmarks,
                    };
                    // As the file asks; not saved as the user's choice unless they then
                    // change a panel themselves.
                    self.side.set_open(true);
                }
                if let Some(p) = page.map(|p| p.saturating_sub(1)).or(prefs.page) {
                    t.go_to(p);
                }
                self.tabs.push(t);
                self.active = self.tabs.len() - 1;
                true
            }
            Err(e) => {
                self.show(Dialog::Message("Cannot open".into(), format!("{e:#}")));
                false
            }
        }
    }

    /// Checks the digital signatures of tab `i`, whose file is `bytes`, in the
    /// background; its banner says so meanwhile.
    fn check_signatures(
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
    fn check_online(&mut self, ctx: &egui::Context, i: usize) {
        let (list, _) = sigs::load_trust();
        self.ask_online(ctx, i, list);
    }

    /// [`check_online`](Self::check_online) with trust list `list`: once at a time for a
    /// tab, and only once its signatures are checked.
    fn ask_online(&mut self, ctx: &egui::Context, i: usize, list: TrustList) {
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
    fn online_found(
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
    fn signature_windows(&mut self, ctx: &egui::Context) {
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

    /// Says what of LimarePDF's own couldn't be saved: a signature saved for next time
    /// each time, anything else (settings, recent files) once a session.
    fn say_unsaved(&mut self) {
        if let Some(text) = self.settings.take_sign_unsaved() {
            self.show(Dialog::Message("Not saved for next time".into(), text));
        }
        let once = self.settings.take_unsaved();
        if let Some((title, text)) = once.or_else(|| self.recent.take_unsaved()) {
            if !std::mem::replace(&mut self.said_unsaved, true) {
                let text = format!("{text} This isn't said again until LimarePDF starts again.");
                self.show(Dialog::Message(title, text));
            }
        }
    }

    /// Opens the version of the active document that its signature `i` signed, in a new
    /// tab of its own.
    fn open_signed_version(&mut self, ctx: &egui::Context, i: usize) {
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
    fn sign_tool(&mut self, certify: bool) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.ed.set_tool(Tool::DigitalSign);
            t.ed.digital_certify = certify;
            self.open_inspector();
        }
    }

    /// The digital signature tool's place was chosen: opens the signing window for it.
    fn open_sign_window(&mut self) {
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
    fn sign_window_at(&mut self, place: limarepdf_core::SignPlace, certify: bool) {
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
    fn digital_windows(&mut self, ctx: &egui::Context) {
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
    fn signing_stopped(&mut self) {
        self.after_saves.retain(|a| *a != AfterSave::Quit);
        if matches!(self.closing, Some(Closing::Quit { .. })) {
            self.closing = None;
        }
    }

    /// Gathers what signing needs from the window's tab, and starts signing in memory in
    /// the background; where to save is asked once it is signed (#451).
    fn start_signing(&mut self, ctx: &egui::Context, w: &mut SignWindow) {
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
    fn destination(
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
    fn signed(&mut self, ctx: &egui::Context, s: digital::Signed, tab: u64, revision: u64) {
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
    fn open_written(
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

    fn poll_loads(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Loaded::Ok {
                    path,
                    pdf,
                    page,
                    signed,
                    password,
                    version,
                    into,
                } => {
                    self.opened(&path);
                    self.recent.add(&path);
                    // Reloading: the tab, as it was when asked, is still there, with nothing
                    // typed since on the pages or in the inspector (a title, a label), which
                    // the file would replace.
                    let reload = match into {
                        Some((id, revision)) => {
                            let i = self.tabs.iter().position(|t| t.id == id);
                            let ready = i.filter(|&i| {
                                let t = &self.tabs[i];
                                t.revision == revision && !t.ed.pending() && !t.typing_in_forms()
                            });
                            if ready.is_none() {
                                self.show(Dialog::Message(
                                    "Not reloaded".into(),
                                    "The document was changed, typed in or closed while its \
                                     file was read again, so it wasn't reloaded."
                                        .into(),
                                ));
                                continue;
                            }
                            ready
                        }
                        // A tab got the file meanwhile (its Save as, say): that one is shown.
                        None => match self.tab_of(&path, None) {
                            Some(i) => {
                                self.active = i;
                                continue;
                            }
                            None => None,
                        },
                    };
                    if self.add_tab(ctx, pdf, Some(path), page, false) {
                        self.tabs[self.active].disk = Some(version);
                        self.tabs[self.active].password = password;
                        if let Some(i) = reload {
                            // add_tab put it last: it takes the old tab's place there.
                            if let Some(new) = self.tabs.pop() {
                                let old = std::mem::replace(&mut self.tabs[i], new);
                                self.active = i;
                                if page.is_none() {
                                    self.tabs[i].go_to(old.current);
                                }
                                self.closed_copy(&old);
                            }
                        }
                        if let Some((bytes, password)) = signed {
                            self.check_signatures(ctx, self.active, bytes, password);
                        }
                    }
                }
                Loaded::Disk(found) => {
                    for (id, known, now) in found {
                        // Its own save is replacing the file.
                        if self.saving(id) {
                            continue;
                        }
                        let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) else {
                            continue;
                        };
                        // Saved or reloaded since the check started.
                        if t.disk.as_ref() != Some(&known) {
                            continue;
                        }
                        match now {
                            OnDisk::Same(v) => {
                                t.disk = Some(v);
                                t.changed_on_disk = None;
                                t.drop_banner(BannerKind::ChangedOnDisk);
                            }
                            OnDisk::Changed(v) => {
                                let seen = t.changed_on_disk.as_ref();
                                if !seen.is_some_and(|s| s.same_bytes(&v)) {
                                    t.show_banner(crate::banners::changed_on_disk());
                                    t.changed_on_disk = Some(v);
                                }
                            }
                            // Saving puts it back.
                            OnDisk::Gone => {}
                        }
                    }
                }
                Loaded::Signatures {
                    tab,
                    generation,
                    check,
                } => {
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
                        t.sig_checked(generation, check);
                    }
                }
                Loaded::Online {
                    tab,
                    found,
                    list,
                    changes,
                } => self.online_found(ctx, tab, found, list, changes),
                Loaded::NeedPassword {
                    path,
                    error,
                    page,
                    into,
                } => {
                    let again = self.retrying.as_ref() == Some(&path);
                    self.opened(&path);
                    let ask = dlg::Password {
                        path,
                        input: String::new(),
                        error,
                    };
                    self.ask_password(Dialog::Password(ask, Unlock::Tab(page, into)), again);
                }
                Loaded::Err(path, e) => {
                    self.opened(&path);
                    self.show(Dialog::Message(CANNOT_OPEN.into(), e));
                }
                Loaded::Printers(search, found, last) => {
                    timing::mark("printers found", || match &found {
                        Ok(list) => format!("{}{}", list.len(), if last { "" } else { " at once" }),
                        Err(_) => "failed".into(),
                    });
                    // Kept for the session, so Print opens with them next time (ENH-47); not
                    // an earlier search's, coming late.
                    if let Ok(list) = &found {
                        if self.printers_known.as_ref().is_none_or(|k| k.0 <= search) {
                            self.printers_known = Some((search, list.clone()));
                        }
                    }
                    let mut dialogs = std::iter::once(&mut self.dialog).chain(&mut self.waiting);
                    let looking = dialogs.find_map(|d| match d {
                        Dialog::Print(_, s)
                            if s.search == dlg::Search::Running(search)
                                || s.listing == Some(search) =>
                        {
                            Some(s)
                        }
                        _ => None,
                    });
                    if let Some(s) = looking {
                        s.found(found, self.settings.print_printer.as_deref());
                        s.listing = (!last).then_some(search);
                        // The chosen printer's paper sizes, asked for at once.
                        let (known, kept) = (&self.papers_known, &self.settings.print_papers);
                        want_papers(&mut self.searches, &self.tx, ctx, known, kept, s);
                    }
                }
                Loaded::Papers(search, printer, found) => {
                    timing::mark("paper sizes found", || match &found {
                        Ok(list) => list.papers.len().to_string(),
                        Err(_) => "failed".into(),
                    });
                    if let Ok(list) = &found {
                        self.papers_known.insert(printer.clone(), list.clone());
                    }
                    let mut dialogs = std::iter::once(&mut self.dialog).chain(&mut self.waiting);
                    let asking = dialogs.find_map(|d| match d {
                        Dialog::Print(_, s) if matches!(&s.papers, dlg::Papers::Asking(n, _) if *n == search) => {
                            Some(s)
                        }
                        _ => None,
                    });
                    if let Some(s) = asking {
                        let last = self.settings.print_papers.get(&printer);
                        s.papers_found(search, found, last.map(String::as_str));
                    }
                }
                Loaded::Append(a, stop) => {
                    self.busy = false;
                    self.appending = None;
                    let again = a.files.iter().any(|f| self.retrying.as_ref() == Some(f));
                    if again {
                        self.retrying = None;
                    }
                    match stop {
                        None => self.append_read(ctx, *a),
                        Some(AppendStop::Password(error)) => {
                            let ask = dlg::Password {
                                path: a.files[a.read.len()].clone(),
                                input: String::new(),
                                error,
                            };
                            self.ask_password(Dialog::Password(ask, Unlock::Append(a)), again);
                        }
                        Some(AppendStop::Failed(why)) => self.show(Dialog::Message(
                            match a.to {
                                PagesGo::End => "Append failed".into(),
                                PagesGo::After(_) => "Insert failed".into(),
                            },
                            format!("{why}\n\nNothing was added."),
                        )),
                    }
                }
                Loaded::Job {
                    job,
                    tab,
                    revision,
                    title,
                    name,
                    result,
                } => {
                    self.busy = false;
                    self.destinations.release(Owner::Job { id: job });
                    self.job_ended(job);
                    // Detect fields cancelled: said in the status bar, nothing changed.
                    let detecting = self.detecting.take_if(|d| d.job == job);
                    if (detecting.as_ref()).is_some_and(|d| d.stop.load(Ordering::Relaxed)) {
                        self.status = "Detecting fields was cancelled: nothing changed.".into();
                        continue;
                    }
                    // Scans recognised first, to name the fields found (#234).
                    let recognised = detecting.is_some_and(|d| d.scans > 0);
                    let click = (title == OCR_EDIT_JOB || title == OCR_AREA_EDIT_JOB)
                        .then(|| self.scan_click.take())
                        .flatten();
                    let read = (title == OCR_AREA_JOB)
                        .then(|| self.area_read.take())
                        .flatten();
                    // Its tab was closed meanwhile: what it wrote or printed, or what failed,
                    // is still said (PB-87).
                    let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) else {
                        let text = match result {
                            Ok((_, true, _)) => discarded(&name),
                            Ok((_, false, text)) | Err(text) => {
                                format!("{text}\n\n{}", closed_meanwhile(&name))
                            }
                        };
                        self.show(Dialog::Message(title.into(), text));
                        continue;
                    };
                    let (pdf, changed, text) = match result {
                        Ok(r) => r,
                        Err(e) => {
                            self.show(Dialog::Message(title.into(), e));
                            continue;
                        }
                    };
                    // Typing since the job started is a change too: it goes in, and the
                    // result, made without it, is discarded.
                    if changed && (!t.keep_page_typing(ctx) || t.revision != revision) {
                        self.show(Dialog::Message(
                            title.into(),
                            "The document changed while this was running, so the result \
                             was discarded. Run it again."
                                .into(),
                        ));
                        continue;
                    }
                    if changed {
                        t.edit_in_place(ctx, move |p| {
                            *p = pdf;
                            Ok(())
                        });
                        // Text recognised or taken away: the scan notice shows while pages
                        // without text are left (#347, #355). An area's leaves it, the rest of
                        // the scan to read, but for a page clicked.
                        let pages = [OCR_JOB, OCR_TEXT_JOB, OCR_EDIT_JOB, OCR_REMOVE_JOB];
                        if pages.contains(&title) || click.is_some() || recognised {
                            t.rescan(true);
                        }
                        // One page's (#347): the line clicked opens, if its text was made
                        // editable.
                        if let Some(c) = click {
                            t.ed.open_scan_line(c);
                        }
                    }
                    // An area's text, added in the tab in front, is said in a toast with Undo,
                    // as the tool stays for the next box, and Make text editable for it next
                    // (#369); so is a page's or an area's made editable, or why it wasn't.
                    let i = self.tabs.iter().position(|t| t.id == tab);
                    // Fields detected (#234): the arrow and the Form fields view, to check
                    // them.
                    if title == DETECT_JOB && changed && i == Some(self.active) {
                        self.tabs[self.active].ed.set_tool(Tool::Select);
                        self.show_view(Side::FormFields);
                    }
                    let edited = title == OCR_EDIT_JOB || title == OCR_AREA_EDIT_JOB;
                    // Pages resized or trimmed are seen at once, Undo beside what is said.
                    let paged = title == RESIZE_JOB || title == TRIM_JOB;
                    let toast = (changed && title == OCR_AREA_JOB) || edited || paged;
                    if toast && i == Some(self.active) {
                        let then = read.filter(|_| changed);
                        self.notify_then(ctx, self.active, text, changed, then);
                        continue;
                    }
                    self.show(Dialog::Message(title.into(), text));
                }
                Loaded::ReplaceAll {
                    job,
                    tab,
                    name,
                    revision,
                    query,
                    with,
                    result,
                } => {
                    self.busy = false;
                    self.job_ended(job);
                    let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) else {
                        let text = match result {
                            Ok(_) => discarded(&name),
                            Err(e) => format!("{e}\n\n{}", closed_meanwhile(&name)),
                        };
                        self.show(Dialog::Message(REPLACE_ALL.into(), text));
                        continue;
                    };
                    let prepared = match result {
                        Ok(p) => *p,
                        Err(e) => {
                            self.show(Dialog::Message(REPLACE_ALL.into(), e));
                            continue;
                        }
                    };
                    // Made without what was typed since, it is put aside, as a job's is.
                    if !t.keep_page_typing(ctx) || t.revision != revision {
                        self.show(Dialog::Message(
                            REPLACE_ALL.into(),
                            "The document changed while the replacements were being \
                             prepared, so nothing was replaced. Replace all again."
                                .into(),
                        ));
                        continue;
                    }
                    let review = t.replace_review(&prepared, &query, &with);
                    if prepared.all.replaced == 0 {
                        let said = review.said().join(" ");
                        self.show(Dialog::Message(REPLACE_ALL.into(), said));
                        continue;
                    }
                    let asked = Asked::of(t);
                    self.show(Dialog::ConfirmReplaceAll(Box::new(ReplacingAll {
                        asked,
                        review,
                        prepared: Some(prepared),
                    })));
                }
                Loaded::Saved(s) => self.saved(ctx, *s),
                Loaded::Gathered { job, sheet, result } => {
                    self.destinations.release(Owner::Job { id: job });
                    self.job_ended(job);
                    self.gathering.take_if(|g| g.job == job);
                    self.gathered(sheet, result);
                }
                // Unless something was copied or cut since.
                Loaded::PictureCopied(n, _) if n != self.picture_copies => {}
                Loaded::PictureCopied(_, Ok(b)) => {
                    let size = [b.width, b.height];
                    ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied(size, &b.rgba));
                    self.gave = Some(Gave::Picture(Seen::of(&b)));
                }
                // Pasted in LimarePDF all the same; other apps get nothing.
                Loaded::PictureCopied(_, Err(e)) => {
                    let said = "Other apps can't get a picture of what was copied";
                    self.status = format!("{said}: {e}.");
                }
            }
        }
        self.next_dialog();
    }

    /// A chooser of PDF documents for `tab` (see [`Self::chooser_for`]).
    fn pdf_dialog(tab: Option<&Tab>, folder: Option<&Path>) -> rfd::FileDialog {
        Self::chooser_for(tab, folder).add_filter("PDF documents", &["pdf"])
    }

    /// Ask for image files, starting where [`Self::chooser_for`] says. Returned sorted by
    /// path, since scans are usually numbered.
    fn pick_images(tab: Option<&Tab>, folder: Option<&Path>) -> Option<Vec<PathBuf>> {
        let d = Self::chooser_for(tab, folder);
        let mut files = Self::pick_files(d.add_filter("Images (PNG, JPEG, TIFF)", &IMAGE_EXTS))?;
        files.sort();
        Some(files)
    }

    /// Dictionary files to add: LibreOffice dictionary extensions, or Hunspell's `.dic` and
    /// `.aff` files. Never the system's chooser in tests ([`Self::pick_files`]).
    fn pick_dictionaries() -> Option<Vec<PathBuf>> {
        Self::pick_files(Self::chooser_starting(None).add_filter(
            "Spelling dictionaries (.oxt, .dic, .aff)",
            &["oxt", "dic", "aff"],
        ))
    }

    /// A language file for OCR to add. Never the system's chooser in tests.
    #[cfg(not(test))]
    fn pick_ocr_language() -> Option<PathBuf> {
        let d = Self::chooser_starting(None);
        Self::pick_file(d.add_filter("OCR language files (.onnx)", &["onnx"]))
    }

    #[cfg(test)]
    fn pick_ocr_language() -> Option<PathBuf> {
        None
    }

    /// Adds the language file `file` for OCR (#228), refused unless it is one published for
    /// a language, and reads that language from now on; says what was added, or why not.
    fn add_ocr_language(&mut self, ctx: &egui::Context, file: &Path) {
        let not_added = "Language file not added";
        let Some(folder) = self.settings.ocr_languages_folder() else {
            let text = "LimarePDF has no settings folder to keep language files in.".into();
            self.show(Dialog::Message(not_added.into(), text));
            return;
        };
        match LanguageFiles::new(folder).add(file) {
            Ok(l) => {
                self.settings.ocr_language = l;
                self.settings.save();
                self.ocr_readable = ocr_readable(&self.settings);
                let text = format!("Added the language file for {}", l.name());
                self.notify(ctx, self.active, text, false);
            }
            Err(e) => self.show(Dialog::Message(not_added.into(), format!("{e:#}"))),
        }
    }

    /// Removes the language file of the language OCR reads (#228).
    fn remove_ocr_language(&mut self, ctx: &egui::Context) {
        let l = self.settings.ocr_language;
        let Some(folder) = self.settings.ocr_languages_folder() else {
            return;
        };
        match LanguageFiles::new(folder).remove(l) {
            Ok(_) => {
                self.ocr_readable = ocr_readable(&self.settings);
                let text = format!("Removed the language file for {}", l.name());
                self.notify(ctx, self.active, text, false);
            }
            Err(e) => {
                let title = "Language file not removed".into();
                self.show(Dialog::Message(title, format!("{e:#}")));
            }
        }
    }

    /// What spelling follows this frame (the settings and the document in front), the words
    /// added to the dictionary saved, and what went wrong reading a dictionary said.
    fn spelling_frame(&mut self, ctx: &egui::Context) {
        let s = &self.settings;
        let config = crate::spell::Config {
            on: s.spelling,
            chosen: s.spelling_language.clone(),
            folder: s.dictionaries_folder(),
            document: self.tabs.get(self.active).and_then(|t| t.pdf.language()),
        };
        crate::spell::configure(ctx, config, || s.spelling_words());
        if let Some(words) = crate::spell::take_added(ctx) {
            self.settings.save_spelling_words(&words);
        }
        for text in crate::spell::take_failures(ctx) {
            self.show(Dialog::Message("Can't check spelling".into(), text));
        }
    }

    /// Adds the dictionaries in `files` to the dictionaries folder: each extension's, and
    /// each `.dic` with its `.aff` (picked with it, or beside it), all read within one
    /// [`DictionaryBudget`](limarepdf_core::spelling::DictionaryBudget). Says what was added,
    /// and what couldn't be and why.
    fn add_dictionaries(&mut self, ctx: &egui::Context, files: &[PathBuf]) {
        use limarepdf_core::spelling::{
            in_extension_within, read_extension, read_within, Dictionary, DictionaryBudget,
            Unpacked,
        };
        let Some(folder) = self.settings.dictionaries_folder() else {
            let text = "LimarePDF has no settings folder to keep dictionaries in.".to_string();
            self.show(Dialog::Message("Dictionary not added".into(), text));
            return;
        };
        let ext = |p: &PathBuf, e: &str| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
        let name = |p: &Path| {
            p.file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into())
        };
        let mut found: Vec<Unpacked> = Vec::new();
        let mut problems: Vec<String> = Vec::new();
        let mut budget = DictionaryBudget::default();
        for f in files.iter().filter(|f| ext(f, "oxt")) {
            match read_extension(f)
                .and_then(|data| in_extension_within(&data, &name(f), &mut budget))
            {
                Ok(list) => found.extend(list),
                Err(e) => problems.push(e.to_string()),
            }
        }
        for dic in files.iter().filter(|f| ext(f, "dic")) {
            let aff = (files.iter())
                .find(|a| ext(a, "aff") && a.file_stem() == dic.file_stem())
                .cloned()
                .unwrap_or_else(|| dic.with_extension("aff"));
            if !aff.is_file() {
                problems.push(format!(
                    "{} needs its .aff file beside it, of the same name",
                    name(dic)
                ));
                continue;
            }
            // Both or neither taken from the budget.
            let mut left = budget;
            let read =
                read_within(dic, &mut left).and_then(|d| Ok((read_within(&aff, &mut left)?, d)));
            match read {
                Ok((aff, dic_data)) => {
                    budget = left;
                    let stem = dic
                        .file_stem()
                        .map_or(String::new(), |s| s.to_string_lossy().into());
                    found.push(Unpacked {
                        stem,
                        aff,
                        dic: dic_data,
                    });
                }
                Err(e) => problems.push(e.to_string()),
            }
        }
        if found.is_empty() && problems.is_empty() {
            problems.push("No .dic file was chosen with its .aff file".into());
        }
        let mut added = Vec::new();
        for u in found {
            let file = format!("{}.dic", u.stem);
            if let Err(e) = Dictionary::from_bytes(&file, &u.aff, &u.dic) {
                problems.push(e.to_string());
                continue;
            }
            match crate::settings::write_dictionary(&folder, &u.stem, &u.aff, &u.dic) {
                Ok(unconfirmed) => {
                    if let Some(why) = unconfirmed {
                        problems.push(format!(
                            "{file} was added, but your system couldn't confirm it is safely \
                             on disk ({why})"
                        ));
                    }
                    added.push(u.stem);
                }
                Err(e) => problems.push(format!("{file} couldn't be saved ({e:#})")),
            }
        }
        crate::spell::list_again(ctx);
        let (langs, _) = crate::spell::languages(ctx);
        let names: Vec<String> = (added.iter())
            .map(|stem| {
                let key = format!("file:{stem}");
                langs
                    .iter()
                    .find(|l| l.key == key)
                    .map_or(stem.clone(), |l| l.name.clone())
            })
            .collect();
        if !names.is_empty() {
            self.status = format!(
                "Added {}. Choose it in Review > Spelling's menu.",
                limarepdf_core::quoted_list(&names)
            );
        }
        if !problems.is_empty() {
            let title = if names.is_empty() {
                "Dictionary not added"
            } else {
                "Some dictionaries not added"
            };
            let text = problems
                .iter()
                .map(|p| format!("{p}."))
                .collect::<Vec<_>>()
                .join("\n");
            self.show(Dialog::Message(title.into(), text));
        }
    }

    /// Read image files, reporting the first that cannot be read.
    fn read_images(&mut self, files: &[PathBuf]) -> Option<Vec<(PathBuf, Vec<u8>)>> {
        let mut out = Vec::new();
        for f in files {
            match std::fs::read(f) {
                Ok(b) => out.push((f.clone(), b)),
                Err(e) => {
                    self.show(Dialog::Message(
                        "Cannot read image".into(),
                        format!("{}: {e}", f.display()),
                    ));
                    return None;
                }
            }
        }
        Some(out)
    }

    /// Run `work` on a copy of the active document on a background thread, what is being
    /// typed on its pages kept first. The result is applied (undoably) when it arrives, if
    /// the document has not changed meanwhile. The files it `writes` are claimed until then
    /// (S1-03); if one is open in a tab or being written, nothing starts and a message says
    /// why.
    fn spawn_job(
        &mut self,
        ctx: &egui::Context,
        title: &'static str,
        writes: Vec<PathBuf>,
        work: impl FnOnce(&mut Pdf) -> limarepdf_core::Result<(bool, String)> + Send + 'static,
    ) {
        if !self.tabs[self.active].keep_page_typing(ctx) {
            return;
        }
        let tab = self.tabs[self.active].id;
        if let Some((why_title, why)) = self.conflicts(&writes, tab, false) {
            self.dialog = Dialog::Message(why_title.into(), why);
            return;
        }
        let t = &self.tabs[self.active];
        let (revision, mut pdf, name) = (t.revision, t.pdf.clone(), t.name());
        self.jobs_made += 1;
        let job = self.jobs_made;
        self.destinations.claim(&writes, Owner::Job { id: job });
        let writing = !writes.is_empty() || title == PRINT_JOB;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        #[cfg(test)]
        let gate = self.job_gate.take();
        let named = name.clone();
        let thread = std::thread::spawn(move || {
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            let result = crate::guard(|| work(&mut pdf))
                .map(|(changed, text)| (pdf, changed, text))
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Loaded::Job {
                job,
                tab,
                revision,
                title,
                name: named,
                result,
            });
            ctx.request_repaint();
        });
        self.jobs.push(Job {
            id: job,
            title,
            name,
            writes: writing,
            holds: (!writing).then_some(tab),
            stop_ok: false,
            thread: Some(thread),
        });
        self.busy = true;
        // The status bar shows it beside what is said meanwhile (#458); an older message
        // would read as said since.
        self.status.clear();
    }

    /// Whether OCR reads the language chosen, its file looked for again (a file may have
    /// been added with the command line since). Without its file, the Recognise text (OCR)
    /// section shows, which says how to add it, and false: every way to recognise or make
    /// text editable asks this first (#391).
    fn ocr_ready(&mut self) -> bool {
        self.ocr_readable = ocr_readable(&self.settings);
        let ready = self.ocr_readable.contains(&self.settings.ocr_language);
        if !ready {
            self.reveal(Section::Ocr);
        }
        ready
    }

    /// Recognise the text in an area of the active tab's page (displayed-page points), a box
    /// dragged with the area tool or a picture's (`picture`, #226), in the background. While
    /// a task runs the area isn't read, and a toast says to try again. Without the language's
    /// file the OCR section shows, which says how to add it.
    fn recognise_area(
        &mut self,
        ctx: &egui::Context,
        (page, rect, picture): (usize, [f32; 4], bool),
    ) {
        if self.busy {
            let area = if picture { "picture" } else { "area" };
            let text = format!(
                "The {area} wasn't read: wait for the task under way to finish, then try again"
            );
            self.notify(ctx, self.active, text, false);
            return;
        }
        if !self.ocr_ready() {
            return;
        }
        let s = &self.settings;
        let ocr = ocr_maker(s.ocr_language, s.ocr_languages_folder());
        self.spawn_job(ctx, OCR_AREA_JOB, Vec::new(), move |p| {
            Ok(area_summary(
                &p.ocr_areas(&[(page, rect)], &ocr()?)?,
                picture,
            ))
        });
        if self.busy {
            self.area_read = Some((page, rect, picture));
        }
    }

    /// Make the text in an area of the active tab's page editable (#369), a picture's when
    /// `picture`, in the background, read first when it has no recognised text; said in a
    /// toast, with Undo. `click`: editing started on the picture there, and its line opens when
    /// it is done. While a task runs nothing starts, and a toast says to try again. Without the
    /// language's file the OCR section shows, which says how to add it.
    fn make_area_editable(
        &mut self,
        ctx: &egui::Context,
        (page, rect): (usize, [f32; 4]),
        picture: bool,
        click: Option<ScanClick>,
    ) {
        if self.busy {
            let text = "The text wasn't made editable: wait for the task under way to finish, \
                        then try again"
                .into();
            self.notify(ctx, self.active, text, false);
            return;
        }
        if !self.ocr_ready() {
            return;
        }
        let s = &self.settings;
        let ocr = ocr_maker(s.ocr_language, s.ocr_languages_folder());
        let fonts = s.ocr_fonts;
        self.spawn_job(ctx, OCR_AREA_EDIT_JOB, Vec::new(), move |p| {
            let (changed, report) = editable_area(p, (page, rect), ocr, fonts)?;
            Ok((changed, area_editable_summary(&report, changed, picture)))
        });
        if self.busy {
            self.scan_click = click;
        }
    }

    /// Make the text of the active tab's pages `idx` editable (#229) in the background, said
    /// in a message when done.
    fn make_editable(&mut self, ctx: &egui::Context, idx: Vec<usize>) {
        let s = &self.settings;
        let ocr = ocr_maker(s.ocr_language, s.ocr_languages_folder());
        let fonts = s.ocr_fonts;
        self.spawn_job(ctx, OCR_TEXT_JOB, Vec::new(), move |p| {
            let (changed, report) = editable_pages(p, &idx, ocr, fonts)?;
            Ok((changed, editable_summary(&report)))
        });
    }

    /// Make the text of the page clicked editable, editing having started on its print
    /// (#347), in the background; the line clicked opens when it is done. While a task runs
    /// nothing starts, and a toast says to try again. Without the language's file the OCR
    /// section shows, which says how to add it.
    fn make_page_editable(&mut self, ctx: &egui::Context, c: ScanClick) {
        // On a picture: its text alone (#369).
        if let Some(b) = c.area {
            return self.make_area_editable(ctx, (c.page, b), true, Some(c));
        }
        if self.busy {
            let text = "The page's text wasn't made editable: wait for the task under way to \
                        finish, then try again"
                .into();
            self.notify(ctx, self.active, text, false);
            return;
        }
        if !self.ocr_ready() {
            return;
        }
        let s = &self.settings;
        let ocr = ocr_maker(s.ocr_language, s.ocr_languages_folder());
        let fonts = s.ocr_fonts;
        self.spawn_job(ctx, OCR_EDIT_JOB, Vec::new(), move |p| {
            let (changed, report) = editable_pages(p, &[c.page], ocr, fonts)?;
            Ok((changed, page_editable_summary(&report, changed)))
        });
        if self.busy {
            self.scan_click = Some(c);
        }
    }

    /// A task under way changes tab `id`'s document: changes to it wait (#444).
    fn held(&self, id: u64) -> bool {
        self.jobs.iter().any(|j| j.holds == Some(id))
    }

    /// Job `id` ended: its thread is joined (it has sent its result).
    fn job_ended(&mut self, id: u64) {
        if let Some(k) = self.jobs.iter().position(|j| j.id == id) {
            if let Some(thread) = self.jobs.remove(k).thread {
                let _ = thread.join();
            }
        }
    }

    /// At exit, the jobs still writing files or printing are finished first, as saves are
    /// (PB-88); those that only change the document are left, their result unused.
    fn finish_jobs(&mut self) {
        for j in self.jobs.iter_mut().filter(|j| j.writes) {
            if let Some(thread) = j.thread.take() {
                let _ = thread.join();
            }
            self.destinations.release(Owner::Job { id: j.id });
        }
    }

    /// Replace all (NEW-04b): every match of the active tab's search replaced on a copy of
    /// its document on a background thread, what is being typed on its pages kept first; the
    /// review follows when it is done ([`Loaded::ReplaceAll`]).
    fn replace_all(&mut self, ctx: &egui::Context) {
        if !self.tabs[self.active].keep_page_typing(ctx) {
            return;
        }
        let t = &self.tabs[self.active];
        let Some(work) = t.replace_all_job() else {
            return;
        };
        let (tab, revision, query) = (t.id, t.revision, t.query.trim().to_string());
        let name = t.name();
        self.jobs_made += 1;
        let job = self.jobs_made;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        #[cfg(test)]
        let gate = self.job_gate.take();
        let named = name.clone();
        let thread = std::thread::spawn(move || {
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            let result = crate::guard(|| Ok(Box::new(editor::replace_all(&work))))
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Loaded::ReplaceAll {
                job,
                tab,
                name: named,
                revision,
                query,
                with: work.with,
                result,
            });
            ctx.request_repaint();
        });
        self.jobs.push(Job {
            id: job,
            title: REPLACE_ALL,
            name,
            writes: false,
            holds: Some(tab),
            stop_ok: false,
            thread: Some(thread),
        });
        self.busy = true;
        // Shown as spawn_job's are (#458).
        self.status.clear();
    }

    /// Looks for the printers on a background thread, returning the search's number: those
    /// the printing service lists at once, then all of them ([`print::printers_in_steps`]).
    /// Each list fills in the Print dialog looking for it, open or waiting, or is dropped:
    /// one closed meanwhile isn't opened again (BUG-11). Either way it is kept for the
    /// session (ENH-47).
    fn find_printers(&mut self, ctx: &egui::Context) -> u64 {
        self.searches += 1;
        let (search, tx, ctx) = (self.searches, self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let send = |found: limarepdf_core::Result<Vec<print::Printer>>, last| {
                let found = found.map_err(|e| format!("{e:#}"));
                let _ = tx.send(Loaded::Printers(search, found, last));
                ctx.request_repaint();
            };
            let steps = crate::guard(|| {
                print::printers_in_steps(&send);
                Ok(())
            });
            // A panic part way is said as the last answer.
            if let Err(e) = steps {
                send(Err(e), true);
            }
        });
        search
    }

    /// Send `pages` (zero-based) of the active tab to the printer on a background thread.
    fn start_print(&mut self, ctx: &egui::Context, pages: Vec<usize>, opts: print::PrintOptions) {
        let printer = opts.printer.clone().unwrap_or_default();
        self.spawn_job(ctx, PRINT_JOB, Vec::new(), move |p| {
            let reply = p.print(&pages, &opts)?;
            let n = pages.len();
            let pages = plural(n, "1 page", "{n} pages");
            Ok((false, format!("Sent {pages} to {printer}.\n{reply}")))
        });
    }

    /// The files exporting pages as images writes.
    fn image_files(e: &ImageExport) -> Vec<PathBuf> {
        image_names(&e.pages, &e.stem, e.format)
            .iter()
            .map(|n| e.dir.join(n))
            .collect()
    }

    /// Write page images on a background thread; the document is not changed.
    fn start_export(&mut self, ctx: &egui::Context, e: ImageExport) {
        let files = Self::image_files(&e);
        self.spawn_job(ctx, "Export pages as images", files, move |p| {
            let mut missing = std::collections::BTreeSet::new();
            let written = p.export_images(&e.pages, e.dpi, e.format, &e.dir, &e.stem, &mut missing);
            // What the images lack, as the page's notices say it (PB-82).
            let n = limarepdf_core::render::notices(&missing);
            let lacking: String = [n.parts, n.fonts]
                .into_iter()
                .flatten()
                .map(|t| format!(" {t}"))
                .collect();
            match written {
                Ok(files) => {
                    let images = plural(files.len(), "1 image", "{n} images");
                    Ok((
                        false,
                        format!("Wrote {images} to {}.{lacking}", e.dir.display()),
                    ))
                }
                Err(err) if not_confirmed(&err) => Ok((
                    false,
                    format!(
                        "Wrote the images to {}, but your system couldn't confirm they are \
                         safely on disk. If the computer lost power just now, export them again.\
                         {lacking}",
                        e.dir.display()
                    ),
                )),
                Err(err) => Err(err),
            }
        });
    }

    /// Save the selected picture as a file, as Word's Save as Picture (NEW-09's stage 2):
    /// named in the save chooser, then written on a background thread, a JPEG upright on the
    /// page as it is and any other picture a PNG as it shows. The document isn't changed.
    fn save_image(&mut self, ctx: &egui::Context) {
        let t = &self.tabs[self.active];
        let Some((page, id)) = t.ed.sel() else {
            return;
        };
        let format = match t.pdf.picture_format(page, id) {
            Ok(f) => f,
            Err(e) => {
                self.dialog = Dialog::Message(
                    "Save image as".into(),
                    format!("This picture can't be saved: {e:#}."),
                );
                return;
            }
        };
        let ext = format.extension();
        let kinds: &[&str] = match format {
            PictureFormat::Jpeg => &["jpg", "jpeg"],
            PictureFormat::Png => &["png"],
        };
        let name = format!("{}-page-{}-image.{ext}", t.stem("document"), page + 1);
        let d = Self::chooser_for(Some(t), self.settings.folder.as_deref())
            .set_title("Save image as")
            .add_filter(format.name(), kinds)
            .set_file_name(name);
        let Some(chosen) = Self::save_as(d) else {
            return;
        };
        // The kind's own extension, added to a name without it, never over a file the
        // chooser didn't ask about (PB-205).
        let given = chosen
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase());
        let mut path = chosen.clone();
        if !given.is_some_and(|e| kinds.contains(&e.as_str())) {
            let mut named = path.into_os_string();
            named.push(format!(".{ext}"));
            path = named.into();
        }
        if let Some(why) = Self::added_name_taken(&chosen, &path) {
            self.dialog = Dialog::Message("Already there".into(), why);
            return;
        }
        self.spawn_job(ctx, "Save image as", vec![path.clone()], move |p| {
            let (_, bytes) = p.picture_file(page, id)?;
            match limarepdf_core::write_file(&path, &bytes) {
                Ok(()) => Ok((false, format!("Saved the picture as {}.", path.display()))),
                Err(err) if not_confirmed(&err) => Ok((
                    false,
                    format!(
                        "Saved the picture as {}, but your system couldn't confirm it is safely \
                         on disk. If the computer lost power just now, save it again.",
                        path.display()
                    ),
                )),
                Err(err) => Err(err),
            }
        });
    }

    /// Open the selected file attachment's file (#245, the plan's Q2): a PDF in a tab of its
    /// own; a program, a script or a file with no type never (the command is greyed, and a
    /// double-click says why), nor a file the document only names; any other file after the
    /// warning, asked every time ([`Self::open_outside`]).
    fn open_attached(&mut self, ctx: &egui::Context) {
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        let Some(a) = t.ed.selected_annot() else {
            return;
        };
        let Some(f) = a.file.as_ref() else {
            return;
        };
        if !f.embedded {
            self.notify(ctx, self.active, actions::NOT_HELD.into(), false);
            return;
        }
        let (id, name) = (a.id, f.name.clone());
        match crate::opened::opens(&name) {
            Opens::SaveOnly => self.notify(ctx, self.active, actions::OPENS_NOT.into(), false),
            Opens::Here => self.open_attached_pdf(ctx, id),
            Opens::Outside => {
                let asked = self.asked();
                self.show(Dialog::OpenAttached(asked, name, id));
            }
        }
    }

    /// Open file attachment `id`'s PDF in a tab of its own named as the file, with no file
    /// on disk (Save asks where), its signatures checked as a file's are.
    fn open_attached_pdf(&mut self, ctx: &egui::Context, id: (u32, u16)) {
        let read = self.tabs[self.active].pdf.attached_file(id);
        let opened = read.and_then(|(name, bytes)| {
            let bytes: Arc<[u8]> = Arc::from(bytes);
            let pdf = crate::guard(|| Pdf::from_bytes(&bytes, None))?;
            Ok((name, bytes, pdf))
        });
        match opened {
            Ok((name, bytes, pdf)) => {
                if self.add_tab(ctx, pdf, None, None, false) {
                    self.tabs[self.active].label = Some(name);
                    self.check_signatures(ctx, self.active, bytes, None);
                }
            }
            Err(e) => self.show(Dialog::Message(
                ATTACHED_NOT_OPENED.into(),
                format!("{e:#}. To open it another way, save it with Save file… first."),
            )),
        }
    }

    /// Write file attachment `id`'s file read-only into this run's own folder and open it
    /// with the app the system has for its type (#245): asked first ([`Dialog::OpenAttached`]).
    /// Never a PDF, which opens here, nor a file that is only saved.
    fn open_outside(&mut self, id: (u32, u16)) {
        let read = self.tabs[self.active].pdf.attached_file(id);
        let opened = (read.map_err(|e| format!("{e:#}."))).and_then(|(name, bytes)| {
            if crate::opened::opens(&name) != Opens::Outside {
                return Err(actions::OPENS_NOT.into());
            }
            let path = (self.opened.write(&name, &bytes))
                .map_err(|e| format!("LimarePDF can't put it in the temporary folder: {e}."))?;
            crate::launch::open_with_app(&path)
                .map_err(|e| format!("LimarePDF can't start an app for it: {e}."))
        });
        if let Err(why) = opened {
            self.show(Dialog::Message(ATTACHED_NOT_OPENED.into(), why));
        }
    }

    /// Save the selected file attachment's file where the user chooses (#245), named as it
    /// is attached, written in the background as Save image does. The document isn't
    /// changed.
    fn save_attached(&mut self, ctx: &egui::Context) {
        let t = &self.tabs[self.active];
        let Some(a) = t.ed.selected_annot() else {
            return;
        };
        let Some(f) = a.file.as_ref().filter(|f| f.embedded) else {
            return;
        };
        let id = a.id;
        let d = Self::chooser_for(Some(t), self.settings.folder.as_deref())
            .set_title("Save file")
            .set_file_name(&f.name);
        let Some(path) = Self::save_as(d) else {
            return;
        };
        self.spawn_job(ctx, "Save file", vec![path.clone()], move |p| {
            let (_, bytes) = p.attached_file(id)?;
            match limarepdf_core::write_file(&path, &bytes) {
                Ok(()) => Ok((false, format!("Saved the file as {}.", path.display()))),
                Err(err) if not_confirmed(&err) => Ok((
                    false,
                    format!(
                        "Saved the file as {}, but your system couldn't confirm it is safely on \
                         disk. If the computer lost power just now, save it again.",
                        path.display()
                    ),
                )),
                Err(err) => Err(err),
            }
        });
    }

    /// Save every picture of the document to a folder the user picks (NEW-09's stage 2),
    /// asking first when files there have the names they would get.
    fn save_all_images(&mut self, ctx: &egui::Context) {
        let t = &self.tabs[self.active];
        let stem = t.stem("document");
        let names = match t.pdf.picture_names(&stem) {
            Ok(names) => names,
            Err(e) => {
                self.dialog = Dialog::Message("Save all images".into(), format!("{e:#}"));
                return;
            }
        };
        if names.is_empty() {
            self.dialog = Dialog::Message(
                "Save all images".into(),
                "This document has no pictures to save.".into(),
            );
            return;
        }
        let d = Self::chooser_for(Some(t), self.settings.folder.as_deref());
        let asked = Asked::of(t);
        let Some(dir) = Self::pick_folder(d.set_title("Choose a folder for the pictures")) else {
            return;
        };
        let to = PicturesTo { dir, stem };
        let files: Vec<PathBuf> = names.iter().map(|n| to.dir.join(n)).collect();
        // Before asking to replace files, which can't be written anyway.
        if let Some((title, why)) = self.conflicts(&files, asked.tab, false) {
            self.dialog = Dialog::Message(title.into(), why);
            return;
        }
        match limarepdf_core::existing(&files).len() {
            0 => self.start_save_pictures(ctx, to),
            n => self.dialog = Dialog::ConfirmReplace(asked, Replacing::Pictures(to), n),
        }
    }

    /// Write every picture of the document to `to` on a background thread.
    fn start_save_pictures(&mut self, ctx: &egui::Context, to: PicturesTo) {
        // Found once already, before asking for the folder; were they refused now, the save
        // below is refused the same way.
        let names = self.tabs[self.active].pdf.picture_names(&to.stem);
        let files = names.iter().flatten().map(|n| to.dir.join(n)).collect();
        self.spawn_job(ctx, "Save all images", files, move |p| {
            match p.save_all_pictures(&to.dir, &to.stem) {
                Ok(done) => {
                    let n = done.written.len();
                    let mut said = format!(
                        "Saved {} to {}.",
                        plural(n, "1 picture", "{n} pictures"),
                        to.dir.display()
                    );
                    if let Some((name, why)) = done.failed.first() {
                        said += &format!(
                            "\n\n{} couldn't be saved; the first, {name}: {why}.",
                            plural(done.failed.len(), "1 picture", "{n} pictures"),
                        );
                    }
                    Ok((false, said))
                }
                Err(err) if not_confirmed(&err) => Ok((
                    false,
                    format!(
                        "Saved the pictures to {}, but your system couldn't confirm they are \
                         safely on disk. If the computer lost power just now, save them again.",
                        to.dir.display()
                    ),
                )),
                Err(err) => Err(err),
            }
        });
    }

    /// Write the text of every page to a file, pages separated by form feeds.
    fn export_text(&mut self) {
        let t = &self.tabs[self.active];
        let all: Vec<usize> = (0..t.page_count()).collect();
        let text = t.pdf.pages_text(&all);
        if text.trim_matches(|c: char| c.is_whitespace()).is_empty() {
            self.dialog = Dialog::Message(
                "Export text".into(),
                format!(
                    "This document has no text to export. Scanned pages need {} first.",
                    menu::way(Act::Ocr)
                ),
            );
            return;
        }
        let Some(chosen) = Self::save_as(
            Self::chooser_for(Some(t), self.settings.folder.as_deref())
                .add_filter("Text", &["txt"])
                .set_file_name(format!("{}.txt", t.stem("document"))),
        ) else {
            return;
        };
        let path = match Self::with_extension(chosen, "txt") {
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
        match limarepdf_core::write_file(&path, text.as_bytes()) {
            Ok(()) => self.status = format!("Wrote the text to {}", path.display()),
            Err(e) if not_confirmed(&e) => {
                self.dialog = Dialog::Message("Saved, not confirmed".into(), NOT_CONFIRMED.into())
            }
            Err(e) => {
                self.dialog =
                    Dialog::Message("Export failed".into(), format!("{}: {e:#}", path.display()))
            }
        }
    }

    /// More metadata's Save as template… and Apply template… (#255, Q2 A): the file chosen,
    /// then written or read; what came of it said in the dialog.
    fn metadata_template(
        &mut self,
        asked: &Asked,
        e: &mut crate::more_metadata::MetaEdit,
        want: crate::more_metadata::Want,
    ) {
        use crate::more_metadata::Want;
        let Some(t) = self.tabs.iter().find(|t| t.id == asked.tab) else {
            return;
        };
        let chooser = Self::chooser_for(Some(t), self.settings.folder.as_deref())
            .add_filter("XMP metadata", &["xmp"]);
        e.problem = None;
        e.said = None;
        match want {
            Want::SaveTemplate => {
                let template = t.pdf.template_of(&e.now);
                if template.is_empty() {
                    e.problem = Some(
                        "Nothing to save: the document has no author, subject, keywords, custom \
                         properties or other fields a template holds."
                            .into(),
                    );
                    return;
                }
                let d = chooser
                    .set_title("Save as template")
                    .set_file_name(format!("{}.xmp", t.stem("template")));
                let Some(chosen) = Self::save_as(d) else {
                    return;
                };
                let path = match Self::with_extension(chosen, "xmp") {
                    Ok(path) => path,
                    Err(why) => {
                        e.problem = Some(why);
                        return;
                    }
                };
                let shown = limarepdf_core::display_line(&path.display().to_string(), 200);
                e.said = Some(
                    match unconfirmed(limarepdf_core::write_file(&path, &template.to_xmp())) {
                        Ok(None) => format!("Saved the template as {shown}."),
                        Ok(Some(why)) => {
                            format!(
                                "Saved the template as {shown}, but {}.",
                                unconfirmed_text(&why)
                            )
                        }
                        Err(err) => {
                            e.problem = Some(format!("Can't save {shown}: {err:#}"));
                            return;
                        }
                    },
                );
            }
            Want::ApplyTemplate => {
                let Some(path) = Self::pick_file(chooser.set_title("Apply template")) else {
                    return;
                };
                let shown = limarepdf_core::display_line(&path.display().to_string(), 200);
                let most = limarepdf_core::metadata::MAX_XMP as u64;
                let read = std::fs::metadata(&path)
                    .and_then(|m| {
                        if m.len() > most {
                            Err(std::io::Error::other("it is too large to be a template"))
                        } else {
                            std::fs::read(&path)
                        }
                    })
                    .map_err(anyhow::Error::from)
                    .and_then(|bytes| limarepdf_core::metadata::Template::read(&bytes));
                match read {
                    Ok(template) => e.take_template(&template),
                    Err(err) => e.problem = Some(format!("Can't use {shown}: {err:#}")),
                }
            }
        }
    }

    /// A send button's Save (#401): the active tab saved as Save saves it; with `email` (a
    /// `mailto:` address), the email app opened once it is saved, its folder shown, or at once
    /// when it already is.
    fn save_to_send(&mut self, ctx: &egui::Context, email: Option<String>) {
        let t = &self.tabs[self.active];
        if let (Some(url), Some(path), false) = (&email, &t.path, t.unsaved()) {
            email_with_folder(ctx, url, &path.clone());
            return;
        }
        let since = self.saves_made;
        self.save(ctx, false);
        if let Some(url) = email {
            self.email_once_saved(since, url);
        }
    }

    /// Choose a form data file and fill the active tab's form in from it (#233), starting at
    /// the file a button names, `named`, if it names one (#401).
    fn choose_form_data(&mut self, ctx: &egui::Context, named: Option<&str>) {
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
    fn drop_form_data(&mut self, ctx: &egui::Context, files: &[PathBuf]) {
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
    fn import_form_data(&mut self, ctx: &egui::Context, path: &Path) {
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
    fn fill_in_from(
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
    fn export_form_data(&mut self) {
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
    fn choose_forms_to_gather(&mut self) {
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
    fn gather_into_new(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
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
    fn gather_onto(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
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
    fn gathered(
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

    /// Save the selected text as cropped pages, as plain text in a PDF, or as a text file.
    fn save_selection(&mut self, layout: dlg::Layout) {
        let t = &self.tabs[self.active];
        let Some(text) = t.ed.selected_text() else {
            return;
        };
        let (filter, ext) = match layout {
            dlg::Layout::TextFile => ("Text", "txt"),
            _ => ("PDF", "pdf"),
        };
        let Some(chosen) = Self::save_as(
            Self::chooser_for(Some(t), self.settings.folder.as_deref())
                .add_filter(filter, &[ext])
                .set_file_name(format!("{} (selection).{ext}", t.stem("document"))),
        ) else {
            return;
        };
        let path = match Self::with_extension(chosen, ext) {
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
        let t = &self.tabs[self.active];
        let result: limarepdf_core::Result<()> = match layout {
            dlg::Layout::TextFile => limarepdf_core::write_file(&path, text.as_bytes()),
            _ => crate::guard(|| {
                Excerpt::new(t, layout)
                    .build(&t.pdf)
                    .and_then(|mut d| d.save(&path))
            }),
        };
        match result {
            Ok(()) => self.status = format!("Saved the selected text to {}", path.display()),
            Err(e) if not_confirmed(&e) => {
                self.dialog = Dialog::Message("Saved, not confirmed".into(), NOT_CONFIRMED.into())
            }
            Err(e) => {
                self.dialog = Dialog::Message("Save failed".into(), format!("{e:#}"));
            }
        }
    }

    /// Opens an untitled document of one blank page, on the paper of the system's region,
    /// in front. Nothing is unsaved until it is changed, so an untouched one closes without
    /// asking, as Word's does (NEW-09).
    fn new_blank(&mut self, ctx: &egui::Context) {
        let (w, h) = limarepdf_core::print::new_document_size(paper_locale().as_deref());
        let mut pdf = Pdf::new();
        // When it was made, in its properties (#255).
        match pdf.insert_blank(0, w, h).and_then(|()| pdf.stamp_created()) {
            Ok(()) => {
                self.add_tab(ctx, pdf, None, None, false);
            }
            Err(e) => self.show(Dialog::Message(
                "Cannot make a new document".into(),
                format!("{e:#}"),
            )),
        }
    }

    fn new_from_images(&mut self, ctx: &egui::Context, files: &[PathBuf]) {
        let Some(data) = self.read_images(files) else {
            return;
        };
        let mut pdf = Pdf::new();
        // Guarded, as adding them to an open document is (`Tab::edit`): a damaged picture
        // could panic the decoders.
        let made = |pdf: &mut Pdf| insert_images(pdf, 0, &data).and_then(|()| pdf.stamp_created());
        match crate::guard(|| made(&mut pdf)) {
            Ok(()) => {
                self.add_tab(ctx, pdf, None, None, true);
            }
            Err(e) => self.show(Dialog::Message(
                "Cannot import images".into(),
                format!("{e:#}"),
            )),
        }
    }

    /// Saves, with what is being typed kept first, and Password security set up and not
    /// applied applied first (#440); if either can't be, nothing is saved. Saving over a
    /// file that was repaired to open it asks first, offering Save as instead: the original
    /// is only replaced when the user says so.
    fn save(&mut self, ctx: &egui::Context, as_new: bool) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            if !t.keep_typing(ctx) {
                return;
            }
            if t.security_unapplied() && !self.apply_security(ctx, self.active) {
                return;
            }
        }
        // Before the other questions, which are about what is saved: where it goes.
        if !as_new && self.asked_stale() {
            return;
        }
        let over_repaired = self
            .tabs
            .get(self.active)
            .filter(|t| t.repaired && t.path.is_some());
        match over_repaired {
            Some(t) if !as_new => self.dialog = Dialog::ConfirmSaveRepaired(Asked::of(t)),
            _ => self.save_unmarked(ctx, as_new),
        }
    }

    /// Saves, first asking when the document has redaction marks not yet applied; a
    /// signed document then goes through [`Self::save_signed`].
    fn save_unmarked(&mut self, ctx: &egui::Context, as_new: bool) {
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        let marks = t.pdf.redaction_mark_count();
        if marks > 0 {
            self.dialog = Dialog::ConfirmSaveMarks(Asked::of(t), as_new, marks);
        } else {
            self.save_signed(ctx, as_new);
        }
    }

    /// A signed document is saved by adding the edits after what was signed, so that its
    /// signatures stay valid; this asks first when they don't allow the edits. When the
    /// edits can't be added that way, it asks before writing the whole file, which breaks
    /// the signatures.
    fn save_signed(&mut self, ctx: &egui::Context, as_new: bool) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if !tab.signed {
            return self.save_now(ctx, as_new);
        }
        // Added after what was signed with the edits (#255).
        tab.stamp_saved();
        let appended = if tab.scrubbed {
            Err(SCRUBBED.to_string())
        } else if tab.recovered.is_some() {
            Err(RECOVERED.to_string())
        } else if tab.repaired {
            Err(REPAIRED.to_string())
        } else if let Some(s) = &tab.sigs {
            tab.pdf.set_encryption(tab.encryption.clone());
            // Added in the protection the file has, which it keeps (#251).
            let password = s.password.as_deref();
            crate::guard(|| limarepdf_core::append_edits(&s.bytes, &tab.pdf, password))
                .map_err(|e| format!("{e:#}"))
        } else {
            Err("LimarePDF doesn't have the file as it was signed".to_string())
        };
        match appended {
            Ok(a) => match a.disallowed {
                None => self.save_appended(ctx, as_new, a.bytes),
                Some(disallowed) => {
                    self.dialog = Dialog::ConfirmSaveDisallowed(Box::new(SaveDisallowed {
                        as_new,
                        asked: Asked::of(tab),
                        bytes: a.bytes,
                        disallowed,
                    }))
                }
            },
            Err(why) => self.dialog = Dialog::ConfirmSaveSigned(Asked::of(tab), as_new, why),
        }
    }

    /// Where to save the tab: its file, or one the user picks (for Save as, or a document
    /// with no file yet); `Err`, saying why, for a name picked that the added extension
    /// makes one already there ([`Self::with_extension`]).
    fn save_path(
        tab: &Tab,
        as_new: bool,
        folder: Option<&Path>,
    ) -> Option<Result<PathBuf, String>> {
        if !as_new {
            if let Some(p) = &tab.path {
                return Some(Ok(p.clone()));
            }
        }
        let mut d = Self::pdf_dialog(Some(tab), folder);
        if let Some(n) = tab.path.as_ref().and_then(|p| p.file_name()) {
            d = d.set_file_name(n.to_string_lossy());
        } else if let Some(l) = &tab.label {
            d = d.set_file_name(format!("{l}.pdf"));
        }
        Self::save_as(d).map(|p| Self::with_extension(p, "pdf"))
    }

    /// The folder a file chooser starts in, as word processors start Save As: beside the
    /// original of a recovered copy, else beside the document's own file, else in the
    /// documents folder set in Settings (`folder`, ENH-49), which is where Open starts
    /// (`tab` none); else the system chooser's own choice (`None`).
    fn start_folder(tab: Option<&Tab>, folder: Option<&Path>) -> Option<PathBuf> {
        Self::first_there(&Self::start_folders(tab, folder))
    }

    /// The folders [`Self::start_folder`] looks in, in turn, whether they are there or not.
    fn start_folders(tab: Option<&Tab>, folder: Option<&Path>) -> Vec<PathBuf> {
        let original = tab.and_then(|t| t.recovered.as_ref()?.original.as_deref());
        let own = tab.and_then(|t| t.path.as_deref());
        let beside = [original, own]
            .into_iter()
            .flatten()
            .filter_map(Path::parent);
        beside.chain(folder).map(Path::to_path_buf).collect()
    }

    /// The first of `folders` that is there: where a file chooser starts. Tests see each
    /// in [`tests::STARTED_IN`] (#464).
    fn first_there(folders: &[PathBuf]) -> Option<PathBuf> {
        let there = folders.iter().find(|d| d.is_dir()).cloned();
        #[cfg(test)]
        tests::STARTED_IN.with(|s| s.borrow_mut().push(there.clone()));
        there
    }

    /// A file chooser for `tab`'s files, starting where [`Self::start_folder`] says; with no
    /// tab, as Open, in the documents folder (#464).
    fn chooser_for(tab: Option<&Tab>, folder: Option<&Path>) -> rfd::FileDialog {
        Self::chooser_starting(Self::start_folder(tab, folder))
    }

    /// A file chooser starting in `start`, or where the system's chooser chooses: the only
    /// place one is made, so that each says where it starts (#464). Shown through
    /// [`Self::save_as`], [`Self::pick_file`], [`Self::pick_files`] or [`Self::pick_folder`].
    pub(crate) fn chooser_starting(start: Option<PathBuf>) -> rfd::FileDialog {
        let d = rfd::FileDialog::new();
        match start {
            Some(dir) => d.set_directory(dir),
            None => d,
        }
    }

    /// The file the user picks in the save chooser `d`, if any.
    #[cfg(not(test))]
    pub(crate) fn save_as(d: rfd::FileDialog) -> Option<PathBuf> {
        d.save_file()
    }

    /// Tests never open the chooser, which would show on the desktop: they get the file
    /// [`tests::SAVE_AS`] holds, or nothing, as when the chooser is cancelled.
    #[cfg(test)]
    pub(crate) fn save_as(_: rfd::FileDialog) -> Option<PathBuf> {
        tests::SAVE_AS.with(std::cell::Cell::take)
    }

    /// The file to write for `chosen`, picked in a save chooser: with `.{ext}` added to a
    /// name without an extension. `Err`, saying why, when that adds a name already there
    /// ([`Self::added_name_taken`]).
    pub(crate) fn with_extension(chosen: PathBuf, ext: &str) -> Result<PathBuf, String> {
        if chosen.extension().is_some() {
            return Ok(chosen);
        }
        let path = chosen.with_extension(ext);
        match Self::added_name_taken(&chosen, &path) {
            Some(why) => Err(why),
            None => Ok(path),
        }
    }

    /// Why nothing is written to `path`, the file `chosen` in a save chooser with an
    /// extension added after it: something is there, a link too, and the chooser asked
    /// about replacing `chosen` alone (PB-205). Choosing that name itself replaces it.
    pub(crate) fn added_name_taken(chosen: &Path, path: &Path) -> Option<String> {
        if chosen == path || std::fs::symlink_metadata(path).is_err() {
            return None;
        }
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        let ext = path.extension().unwrap_or_default().to_string_lossy();
        Some(format!(
            "\"{name}\" is already there, and the file chooser didn't ask about replacing it: \
             LimarePDF added \".{ext}\" to the name chosen. Choose \"{name}\" itself to replace \
             it, or choose another name. Nothing was saved."
        ))
    }

    /// The file the user picks to open in the chooser `d`, if any.
    #[cfg(not(test))]
    pub(crate) fn pick_file(d: rfd::FileDialog) -> Option<PathBuf> {
        d.pick_file()
    }

    /// Tests get the file [`tests::PICK_FILE`] holds, or nothing (see [`Self::save_as`]).
    #[cfg(test)]
    pub(crate) fn pick_file(_: rfd::FileDialog) -> Option<PathBuf> {
        tests::PICK_FILE.with(std::cell::Cell::take)
    }

    /// The files the user picks to open in the chooser `d`, if any.
    #[cfg(not(test))]
    fn pick_files(d: rfd::FileDialog) -> Option<Vec<PathBuf>> {
        d.pick_files()
    }

    /// Tests get the files [`tests::PICK_FILES`] holds, or nothing (see [`Self::save_as`]).
    #[cfg(test)]
    fn pick_files(_: rfd::FileDialog) -> Option<Vec<PathBuf>> {
        tests::PICK_FILES.with(std::cell::Cell::take)
    }

    /// Where to save the active tab (see [`Self::save_path`]), with the version of the file
    /// there the save may replace (see [`Self::stale`]); `None`, saying why, for a name
    /// whose added extension makes one already there (PB-205), a file open in another tab or
    /// being written (S1-03), or one another app or tab changed since this tab last read or
    /// saved it, until the user says to replace it (BUG-06).
    fn save_target(&mut self, as_new: bool) -> Option<(PathBuf, Option<disk::Version>)> {
        let t = self.tabs.get(self.active)?;
        let path = match Self::save_path(t, as_new, self.settings.folder.as_deref())? {
            Ok(path) => path,
            Err(why) => {
                self.dialog = Dialog::Message("Already there".into(), why);
                return None;
            }
        };
        if let Some((title, why)) = self.conflict(&path, t.id, true) {
            self.dialog = Dialog::Message(title.into(), why);
            return None;
        }
        match self.stale(self.active, &path) {
            Ok(expect) => Some((path, expect)),
            Err(now) => {
                self.dialog = self.stale_question(self.active, now);
                None
            }
        }
    }

    /// Whether tab `i` may replace the file at `path`. `Err`, with the file as it now is,
    /// when it is the tab's own file and another app or tab changed it since the tab last
    /// read or saved it, unless the user said to replace that version. Else `Ok`, with the
    /// version of its own file the tab may replace: as it read or saved it, or as the user
    /// said to replace it; `None` for another file, or one the tab doesn't know. The writing
    /// checks that version again just before the file is replaced (PB-99). A file found
    /// unchanged becomes the version known, read later: one whose time was too close to the
    /// reading to trust (PB-28) is then read once, not at every check.
    fn stale(&mut self, i: usize, path: &Path) -> Result<Option<disk::Version>, disk::Version> {
        let Some(t) = self.tabs.get_mut(i) else {
            return Ok(None);
        };
        let (Some(own), Some(known)) = (t.path.as_deref(), t.disk.as_ref()) else {
            return Ok(None);
        };
        if !disk::same_file(own, path) {
            return Ok(None);
        }
        let now = match disk::compare(path, known) {
            Ok(OnDisk::Changed(now)) => now,
            Ok(OnDisk::Same(now)) => {
                t.disk = Some(now.clone());
                return Ok(Some(now));
            }
            // Gone or unreadable, as nothing to ask about: a file put there meanwhile still
            // isn't replaced.
            _ => return Ok(Some(known.clone())),
        };
        let t = &self.tabs[i];
        let ok = self.replace_ok.as_ref();
        if ok.is_some_and(|(id, v)| *id == t.id && v.same_bytes(&now)) {
            Ok(Some(now))
        } else {
            Err(now)
        }
    }

    /// Asks before the active tab replaces its file when another app or tab changed it;
    /// true when it asked.
    fn asked_stale(&mut self) -> bool {
        let Some(path) = self.tabs.get(self.active).and_then(|t| t.path.clone()) else {
            return false;
        };
        match self.stale(self.active, &path) {
            Ok(_) => false,
            Err(now) => {
                self.dialog = self.stale_question(self.active, now);
                true
            }
        }
    }

    /// The question asked before tab `i` replaces its file, which another app or tab
    /// changed: now as `now`. The tab says it too.
    fn stale_question(&mut self, i: usize, now: disk::Version) -> Dialog {
        let t = &mut self.tabs[i];
        // With Reload, which the question has no room for.
        t.show_banner(crate::banners::changed_on_disk());
        t.changed_on_disk = Some(now.clone());
        Dialog::ConfirmStale(Asked::of(t), Box::new(now))
    }

    /// Writes a signed document whose edits were added after what was signed (`bytes`), on
    /// a thread ([`App::start_save`]). The signatures stay, and the saved file becomes what
    /// later saves add to.
    fn save_appended(&mut self, ctx: &egui::Context, as_new: bool, bytes: Vec<u8>) {
        let Some((path, expect)) = self.save_target(as_new) else {
            return;
        };
        // The saved file keeps the protection the signed one has, and its password (#251).
        let t = &self.tabs[self.active];
        let password = t.sigs.as_ref().and_then(|s| s.password.clone());
        self.start_save(ctx, path, expect, Write::Appended(bytes), Some(password));
    }

    /// Writes the whole document, on a thread ([`App::start_save`]).
    fn save_now(&mut self, ctx: &egui::Context, as_new: bool) {
        let Some((path, expect)) = self.save_target(as_new) else {
            return;
        };
        let tab = &mut self.tabs[self.active];
        tab.pdf.set_encryption(tab.encryption.clone());
        tab.stamp_saved();
        // The Signatures tab describes the file, so the saved one is checked (a saved
        // recovered copy's too, which was never checked).
        let password = tab.encryption.as_ref().map(|e| e.user_password.clone());
        let recheck =
            tab.sigs.is_some() || (tab.recovered.is_some() && tab.pdf.signature_count() > 0);
        let pdf = Box::new(tab.pdf.clone());
        let check = recheck.then_some(password);
        self.start_save(ctx, path, expect, Write::Whole(pdf), check);
    }

    /// Run a command (`name` is for messages) so that a panic in it can't close the app with
    /// every tab's unsaved work. Afterwards the app's state is made valid again, and the active
    /// tab is checked against how it was before: unchanged, the failure is only reported;
    /// changed, the tab can't be trusted and shows its error page (Save a copy, Close). Other
    /// tabs are never touched.
    fn run_command(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        f: impl FnOnce(&mut Self, &egui::Context),
    ) {
        let before = self.tabs.get(self.active).map(|t| (t.id, t.state()));
        let Err(e) = crate::guard(|| {
            f(self, ctx);
            Ok(())
        }) else {
            return;
        };
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        // A dialog the command opened may hold half-built data.
        self.dialog = Dialog::None;
        let tab = before.and_then(|(id, state)| {
            let t = self.tabs.iter_mut().find(|t| t.id == id)?;
            t.reset_interaction();
            Some((t.state() != state, t))
        });
        match tab {
            Some((true, t)) => {
                t.broken = Some(format!(
                    "{name} failed part way, so this tab may not show the document as it is \
                     now. {e}"
                ));
            }
            _ => {
                self.dialog = Dialog::Message(
                    format!("{name} failed"),
                    format!("{e} Nothing was changed."),
                );
            }
        }
    }

    fn act(&mut self, ctx: &egui::Context, a: Act) {
        // Undo or Redo clicked while a text box has the keyboard: its typing, not the
        // document, as with the keys.
        if matches!(a, Act::Undo | Act::Redo) && self.undo_held {
            self.undo_in_box = Some(a);
            ctx.request_repaint();
            return;
        }
        let has = !self.tabs.is_empty();
        // What is being typed goes into the document before a command uses it, or the
        // command doesn't run (BUG-01). A question the command asks is then about the
        // document with the typing in it (BUG-10). The styles (Bold, Italic, Underline,
        // Strikethrough) change the line being edited on the page instead, which stays open,
        // as Ctrl+B and Ctrl+I there do, and the alignments its paragraph, or new text or a
        // text box being typed; Cut cuts from the text being typed.
        let styles = matches!(
            a,
            Act::Bold | Act::Italic | Act::Underline | Act::Strikethrough | Act::AlignText(_)
        );
        let aligning =
            matches!(a, Act::AlignText(_)) && has && self.tabs[self.active].ed.aligns_typing();
        let in_line = (styles && has && self.tabs[self.active].ed.editing_line()) || aligning;
        let in_typing = a == Act::Cut && has && self.tabs[self.active].ed.typing_id().is_some();
        let on_typing = in_line || in_typing;
        if has && a.uses_document() && !on_typing {
            let t = &mut self.tabs[self.active];
            let kept = match a {
                Act::Undo | Act::Redo => t.keep_typing_but_drafts(ctx),
                _ => t.keep_typing(ctx),
            };
            if !kept {
                return;
            }
        }
        // The page view's commands go back to it first, at the page selected (NEW-14).
        if has && self.tabs[self.active].organising() && of_the_page(a) {
            let t = &mut self.tabs[self.active];
            let p = t.targets()[0];
            t.open_page(ctx, p);
        }
        match a {
            Act::Open => {
                let d = Self::pdf_dialog(None, self.settings.folder.as_deref());
                if let Some(files) = Self::pick_files(d) {
                    for f in files {
                        self.spawn_open(ctx, f, None, None);
                    }
                }
            }
            Act::OpenRecent(i) => {
                if let Some(path) = self.recent.existing().get(i).map(|p| (*p).clone()) {
                    self.spawn_open(ctx, path, None, None);
                }
            }
            Act::ClearRecent => self.recent.clear(),
            Act::NewBlank => self.new_blank(ctx),
            // A new document, as Open: in the documents folder.
            Act::NewFromImages => {
                if let Some(files) = Self::pick_images(None, self.settings.folder.as_deref()) {
                    self.new_from_images(ctx, &files);
                }
            }
            Act::Save | Act::SaveAs if has && self.saving(self.tabs[self.active].id) => {
                self.save_again(a == Act::SaveAs);
            }
            // Reading the file again, or replacing the tab with a signed one, waits for the
            // tab's save (its commands, and since #466 its notices' buttons, are off
            // meanwhile: this answers one asked for otherwise).
            Act::Reload
            | Act::SignDigital
            | Act::Certify
            | Act::DigitalPlaced
            | Act::AddValidation
                if has && self.saving(self.tabs[self.active].id) =>
            {
                self.show(Dialog::Message(
                    "Still saving".into(),
                    "This document is still being saved. Try again once it is saved.".into(),
                ));
            }
            Act::Save => self.save(ctx, false),
            Act::SaveAs => self.save(ctx, true),
            Act::Reload if has => {
                let t = &self.tabs[self.active];
                if t.unsaved() {
                    self.dialog = Dialog::ConfirmReload(Asked::of(t));
                } else {
                    self.reload(ctx, self.active);
                }
            }
            Act::ExportImages if has => self.reveal(Section::Export),
            Act::ExportText if has => self.export_text(),
            Act::SaveAllImages if has && !self.busy => self.save_all_images(ctx),
            Act::SaveImage if has && !self.busy => self.save_image(ctx),
            Act::Print | Act::PrintPreview | Act::PrintSelection if has && !self.busy => {
                // Open at once, with the printers looked for meanwhile (BUG-11), and the
                // preview drawn from a copy of what is printed.
                let search = self.find_printers(ctx);
                let t = &self.tabs[self.active];
                let selected = t.ed.selection.pages();
                let file = t.title();
                let selection = (a == Act::PrintSelection).then_some(dlg::Layout::Original);
                let source = match selection {
                    Some(_) => {
                        let original = Excerpt::new(t, dlg::Layout::Original);
                        let plain = Excerpt::new(t, dlg::Layout::Plain);
                        let pdf = t.pdf.clone();
                        print_preview::Source::Selection(Box::new(move |layout| match layout {
                            dlg::Layout::Original => original.build(&pdf),
                            _ => plain.build(&pdf),
                        }))
                    }
                    None => print_preview::Source::Pages(Box::new(t.pdf.clone())),
                };
                let scale = self.settings.print_scale;
                let percent = match scale {
                    print::Scale::Custom(p) => p,
                    _ => 100,
                };
                timing::mark("print dialog", String::new);
                let mut print = Box::new(dlg::Print {
                    page_count: t.page_count(),
                    all: selected.is_none(),
                    pages: selected.map(inspector::range_text).unwrap_or_default(),
                    selection,
                    orientation: self.settings.print_orientation,
                    scale,
                    percent,
                    per_sheet: self.settings.print_per_sheet,
                    booklet: self.settings.print_booklet,
                    binding: self.settings.print_binding,
                    preview: print_preview::Preview::spawn(ctx, source),
                    ..dlg::Print::looking(search, file)
                });
                // The printers and paper sizes found earlier in the session at once, while
                // the search runs again for any change (ENH-47).
                if let Some((_, known)) = &self.printers_known {
                    let last = self.settings.print_printer.as_deref();
                    print.found_earlier(known.clone(), last, search);
                    let (known, kept) = (&self.papers_known, &self.settings.print_papers);
                    want_papers(&mut self.searches, &self.tx, ctx, known, kept, &mut print);
                }
                self.dialog = Dialog::Print(self.asked(), print);
            }
            Act::SaveSelection if has => {
                self.dialog = Dialog::SaveSelection(self.asked(), dlg::Layout::Original);
            }
            Act::Link if has => self.tabs[self.active].link_command(),
            Act::EditLink if has => {
                let t = &mut self.tabs[self.active];
                if let Some((page, id)) = t.ed.selection.link() {
                    t.ask_edit_link(page, id);
                }
            }
            Act::OpenLink if has => {
                let t = &mut self.tabs[self.active];
                t.ed.follow = t.ed.selected_link().map(|l| l.target.clone());
            }
            Act::CopyLinkAddress if has => {
                let t = &self.tabs[self.active];
                if let Some(LinkTarget::Uri(u)) = t.ed.selected_link().map(|l| &l.target) {
                    ctx.copy_text(u.clone());
                }
            }
            Act::RemoveLink if has => {
                let t = &mut self.tabs[self.active];
                if let Some((page, id)) = t.ed.selection.link() {
                    t.remove_link(ctx, page, id);
                }
            }
            Act::Mark(m) if has => {
                let color = markup::color(m, &self.state(ctx));
                let author = self.settings.author();
                self.tabs[self.active].add_markup(ctx, m, color, &author);
            }
            Act::MarkColor { line, index } => {
                if line {
                    self.settings.line = index;
                } else {
                    self.settings.highlight = index;
                }
                self.settings.save();
            }
            Act::CommentName => {
                self.dialog = Dialog::CommentName(self.settings.author());
            }
            Act::RedactionCodes => {
                let edit = crate::redact_codes::CodesEdit::new(&self.settings.redact_codes);
                self.dialog = Dialog::RedactionCodes(Box::new(edit));
            }
            Act::MarkRedact if has => {
                let author = self.settings.author();
                self.tabs[self.active].mark_selection_for_redaction(ctx, &author);
            }
            Act::MarkResultsRedact if has => {
                let author = self.settings.author();
                self.tabs[self.active].mark_results_for_redaction(ctx, &author);
            }
            Act::ReduceSize if has && !self.busy && !self.tabs[self.active].signed => {
                let t = &self.tabs[self.active];
                let pages = t.ed.selection.pages();
                let selected: Vec<usize> = pages
                    .map(|p| p.iter().copied().collect())
                    .unwrap_or_default();
                let reduce = dlg::Reduce {
                    quality: self.settings.reduce_quality,
                    delete_cropped: true,
                    all: selected.is_empty(),
                    selected,
                    pages: t.page_count(),
                    estimate: crate::reduce_size::Estimate::spawn(ctx, t.pdf.clone()),
                };
                self.dialog = Dialog::ReduceSize(self.asked(), Box::new(reduce));
            }
            Act::RemoveHidden if has => match self.tabs[self.active].pdf.find_hidden() {
                Ok(found) => {
                    let kinds = limarepdf_core::Hidden::ALL
                        .into_iter()
                        .map(|h| (h, found.count(h), h.default_on()))
                        .collect();
                    self.dialog = Dialog::RemoveHidden(self.asked(), dlg::RemoveHidden { kinds });
                }
                Err(e) => {
                    self.dialog =
                        Dialog::Message("Remove hidden information".into(), format!("{e:#}"))
                }
            },
            Act::ApplyRedactions if has => {
                let n = self.tabs[self.active].pdf.redaction_mark_count();
                if n == 0 {
                    self.tabs[self.active].info = Some(
                        "There are no redaction marks: mark areas with Protect > Mark redaction, \
                         or mark selected text or search results"
                            .into(),
                    );
                } else {
                    self.dialog = Dialog::ConfirmApplyRedactions(self.asked(), n);
                }
            }
            Act::FinishSigning if has => {
                let n = self.tabs[self.active].pdf.sign_items();
                if n == 0 {
                    self.tabs[self.active].info = Some(
                        "There is nothing to finish: put down a signature, the date or a tick \
                         with Fill and sign first"
                            .into(),
                    );
                } else {
                    self.dialog = Dialog::ConfirmFinishSigning(self.asked(), n);
                }
            }
            Act::SignDigital | Act::Certify if has => {
                let certify = a == Act::Certify;
                let title = if certify {
                    "Certify"
                } else {
                    "Sign with digital ID"
                };
                let t = &mut self.tabs[self.active];
                if self.sign_window.is_some() {
                    // One signing at a time; the open window says where it is.
                } else if t.encryption.is_some() {
                    self.dialog = Dialog::Message(title.into(), protected_save_not_signed());
                } else if certify && t.pdf.signature_count() > 0 {
                    self.dialog = Dialog::Message(
                        title.into(),
                        "Only a document no one has signed yet can be certified. Use Sign \
                         with digital ID instead."
                            .into(),
                    );
                } else if let Some(why) = t.sig_report().and_then(|c| signing_refused(&c.report)) {
                    // Said before the signing window opens, not after the password and a
                    // file name (#429); while the check runs, signing still refuses it.
                    self.dialog = Dialog::Message(title.into(), digital::refused_sentence(&why));
                } else if t.recovered.is_some() && t.signed {
                    self.dialog = Dialog::ConfirmSignRecovered(Asked::of(t));
                } else {
                    self.sign_tool(certify);
                }
            }
            Act::DigitalPlaced if has => self.open_sign_window(),
            Act::AddValidation if has => self.open_validation_window(),
            Act::DigitalIds => {
                if self.ids_window.is_none() {
                    self.ids_window = Some(IdsWindow::new());
                }
            }
            Act::CloseTab if has => self.close_asking(self.active),
            Act::ToggleRecovery => self.toggle_recovery(),
            Act::ShowRecoveryFile => self.show_leftover(),
            Act::Quit => self.quit(ctx),
            Act::About => self.dialog = Dialog::About(about::Page::Main),
            Act::Settings => self.dialog = Dialog::Settings(Box::new(self.prefs(ctx))),
            Act::UserGuide => ctx.open_url(egui::OpenUrl::new_tab(about::GUIDE)),
            Act::ReportProblem => ctx.open_url(egui::OpenUrl::new_tab(about::ISSUES)),
            Act::Theme(p) => {
                ctx.set_theme(p);
                self.settings.theme = p;
                self.settings.save();
            }
            // Open tabs pick the change up at the start of the next frame.
            Act::PageColours(look) => {
                self.settings.page_look = look;
                self.settings.save();
            }
            Act::TogglePicturesToo => {
                self.settings.pictures_too = !self.settings.pictures_too;
                self.settings.save();
            }
            Act::ToggleSide => {
                self.side.toggle();
                self.keep_panels();
            }
            Act::ToggleInspector => {
                self.inspector.toggle();
                self.keep_panels();
            }
            Act::ToggleDock => {
                self.settings.controls_docked = !self.settings.controls_docked;
                self.settings.save();
            }
            Act::TogglePlanned => {
                self.settings.show_planned = !self.settings.show_planned;
                self.settings.save();
            }
            Act::ToggleCompact => {
                self.settings.compact_commands = !self.settings.compact_commands;
                self.settings.save();
            }
            // Presentation only (ENH-45): no tab, typing, view or history changes. A control
            // with the keyboard that the other interface hasn't drawn gives it up, and new
            // text gives it up to the switch's click; it then goes back to the typing, else
            // to the switch ([`App::hand_on_keyboard`]).
            Act::ToggleMinimal => {
                self.settings.minimal = !self.settings.minimal;
                self.settings.save();
                let typing =
                    (self.tabs.get(self.active)).is_some_and(|t| t.ed.typing_id().is_some());
                if typing || ctx.memory(|m| m.focused().is_some()) {
                    self.refocus = 3;
                }
            }
            Act::Accent(accent) => {
                self.settings.accent = accent;
                self.settings.save();
                self.read_accent(ctx);
            }
            Act::Palette => self.palette = Some(Palette::default()),
            Act::NextRegion => self.regions.step = 1,
            Act::PrevRegion => self.regions.step = -1,
            // The tab strip scrolls the new one into view.
            Act::NextDocument | Act::PrevDocument => {
                let n = self.tabs.len();
                if n > 1 {
                    let by = if a == Act::NextDocument { 1 } else { n - 1 };
                    self.active = (self.active + by) % n;
                }
            }
            Act::TrustedCertificates => self.trusted = Some(TrustedWindow::load()),
            // Of other files than any open (#428).
            Act::GatherFormData => self.choose_forms_to_gather(),
            // For every document, and remembered between runs: with no document too, as
            // in the Settings window (#466).
            Act::SpellAsYouType => {
                self.settings.spelling = !self.settings.spelling;
                self.settings.save();
            }
            Act::SpellingLanguage(i) => {
                let (langs, _) = crate::spell::languages(ctx);
                if let Some(l) = langs.get(i) {
                    self.settings.spelling_language = Some(l.key.clone());
                    self.settings.save();
                }
            }
            Act::AddDictionary => {
                if let Some(files) = Self::pick_dictionaries() {
                    self.add_dictionaries(ctx, &files);
                }
            }
            // Settings for every document, so they work with none open too.
            Act::ToggleSnap => {
                self.settings.snap = !self.settings.snap;
                self.settings.save();
            }
            Act::Units(u) => {
                self.settings.units = Some(u);
                self.settings.save();
                crate::units::set(ctx, u);
            }
            Act::ToggleRulers => {
                self.settings.rulers = !self.settings.rulers;
                self.settings.save();
            }
            Act::ToggleGrid => {
                self.settings.grid = !self.settings.grid;
                self.settings.save();
            }
            Act::ToggleSnapGrid => {
                self.settings.snap_grid = !self.settings.snap_grid;
                self.settings.save();
            }
            Act::ToggleGuides => {
                self.settings.guides = !self.settings.guides;
                self.settings.save();
            }
            _ if !has => {}
            Act::ClearPageGuides => self.tabs[self.active].clear_page_guides(ctx),
            Act::ClearGuides => self.tabs[self.active].clear_guides(ctx),
            Act::PageLabels => self.reveal_labels(),
            Act::PagesView => self.show_view(Side::Pages),
            Act::SearchView => self.show_view(Side::Search),
            Act::Bookmarks => self.show_view(Side::Bookmarks),
            Act::Comments => self.show_view(Side::Comments),
            Act::FormFieldsView => self.show_view(Side::FormFields),
            Act::Spelling => self.show_view(Side::Spelling),
            Act::PrevComment | Act::NextComment => {
                let t = &mut self.tabs[self.active];
                if let Some(said) = t.step_comment(a == Act::NextComment) {
                    t.info = Some(said.into());
                }
            }
            Act::Signatures => self.show_view(Side::Signatures),
            // The Signatures tab shows that the servers are being asked, then what they said.
            Act::CheckOnline => {
                self.show_view(Side::Signatures);
                self.check_online(ctx, self.active);
            }
            Act::SignatureDetails(i) => {
                self.sig_details = Some((self.tabs[self.active].id, i));
            }
            Act::SignedVersion(i) => self.open_signed_version(ctx, i),
            Act::ToggleHidden => {
                let ed = &mut self.tabs[self.active].ed;
                ed.show_hidden = !ed.show_hidden;
            }
            // For every document, and remembered between runs.
            Act::ToggleFields => {
                let s = &mut self.settings;
                s.fields_shown = !s.fields_shown;
                s.save();
                for t in &mut self.tabs {
                    t.ed.form.highlight = s.fields_shown;
                }
            }
            Act::TogglePageLabels => {
                let s = &mut self.settings;
                s.page_labels = !s.page_labels;
                s.save();
                for t in &mut self.tabs {
                    t.use_labels = s.page_labels;
                }
            }
            Act::NextField | Act::PrevField => {
                let t = &mut self.tabs[self.active];
                t.ed.form.step_from(&t.pdf, a == Act::NextField);
            }
            // The typing is kept first, as its own undo step, so Undo gives back what the
            // field showed; typing its checks refuse is cleared with it (#448).
            Act::ClearField => {
                let t = &mut self.tabs[self.active];
                if t.ed.form.refused() || t.keep_typing(ctx) {
                    if let Some(a) = t.ed.form.clear_value(&t.pdf) {
                        t.ed.actions.push(a);
                    }
                }
            }
            Act::ResetForm => {
                let t = &mut self.tabs[self.active];
                t.ed.form.clear_focus();
                if t.edit_form(ctx, |p| p.reset_form()) {
                    t.notice = Some("Reset the form".into());
                }
            }
            Act::ImportFormData if has => self.choose_form_data(ctx, None),
            Act::ExportFormData if has => self.export_form_data(),
            Act::FlattenForm => self.dialog = Dialog::ConfirmFlatten(self.asked()),
            Act::FlattenAnnots => {
                if self.tabs[self.active].pdf.annotations().is_empty() {
                    self.tabs[self.active].notice =
                        Some("There are no annotations to flatten".into());
                } else {
                    self.dialog = Dialog::ConfirmFlattenAnnots(self.asked());
                }
            }
            // A tool chosen again (its button clicked while pressed) gives way to the read
            // tool, what was typed kept, as Word's and Acrobat's tool buttons turn off.
            Act::Tool(tool) if tool != Tool::Read && self.tabs[self.active].ed.tool == tool => {
                self.tabs[self.active].ed.set_tool(Tool::Read)
            }
            Act::Tool(Tool::Image) => self.tabs[self.active].choose_image(ctx),
            Act::Tool(tool) => self.tabs[self.active].ed.set_tool(tool),
            Act::SelectAllText => {
                let t = &mut self.tabs[self.active];
                t.ed.select_all_words(&t.pdf, t.current);
            }
            Act::SelectAllObjects => {
                let t = &mut self.tabs[self.active];
                t.ed.select_all_objects(&t.pdf, t.current);
            }
            Act::Bold | Act::Italic | Act::Underline | Act::Strikethrough => {
                let s = match a {
                    Act::Bold => Switch::Bold,
                    Act::Italic => Switch::Italic,
                    Act::Underline => Switch::Underline,
                    _ => Switch::Strikethrough,
                };
                let t = &mut self.tabs[self.active];
                if let Some(said) = t.ed.switch_style(ctx, &t.pdf, s) {
                    t.info = Some(said);
                }
                t.apply_actions(ctx);
            }
            Act::AlignText(how) => {
                let t = &mut self.tabs[self.active];
                if let Some(said) = t.ed.align_text(&t.pdf, how) {
                    t.info = Some(said);
                }
                t.apply_actions(ctx);
            }
            // The paragraph being edited's indents and spacing (#241), its typing open.
            Act::Indent(_) | Act::HangingIndent(_) | Act::LineSpacing(_) => {
                let ed = &mut self.tabs[self.active].ed;
                let said = match a {
                    Act::Indent(more) => ed.step_indent(more),
                    Act::HangingIndent(more) => ed.step_hanging(more),
                    Act::LineSpacing(p) => (ed.para_format()).and_then(|f| {
                        let line = p.spacing();
                        ed.format_paragraph(ParagraphFormat { line, ..f })
                    }),
                    _ => None,
                };
                if let Some(said) = said {
                    self.tabs[self.active].info = Some(said);
                }
            }
            Act::ParagraphOptions => {
                self.open_inspector();
                self.tabs[self.active].ed.reveal_paragraph_format();
            }
            Act::DeleteObject => self.tabs[self.active].ed.delete_selected(),
            Act::DeleteSelection => {
                if self.tabs[self.active].ed.has_object() {
                    self.act(ctx, Act::DeleteObject);
                } else if self.tabs[self.active].ed.selection.pages().is_some() {
                    self.act(ctx, Act::Delete);
                } else if self.tabs[self.active].ed.selection.words().is_some() {
                    let t = &mut self.tabs[self.active];
                    if let Some(said) = t.ed.delete_words(&t.pdf) {
                        t.info = Some(said);
                    }
                    t.apply_actions(ctx);
                } else {
                    self.tabs[self.active].ed.delete_selected();
                }
            }
            // The selected file attachment's (#245).
            Act::OpenAttached => self.open_attached(ctx),
            Act::SaveAttached => self.save_attached(ctx),
            // The selected comment's (#244), or each of those selected (#246's Q4 B): ticked
            // unless all are, when the ticks come off.
            Act::SetStatus(state) => {
                let t = &mut self.tabs[self.active];
                if let Some((page, ids)) = t.ed.selection.annots() {
                    let ids = ids.to_vec();
                    t.ed.actions.push(EdAction::SetStatus(page, ids, state));
                }
            }
            Act::Tick => {
                let t = &mut self.tabs[self.active];
                let all = t.ed.selected_annots();
                let on = !all.iter().all(|a| a.is_ticked_by(&t.ed.author));
                if let Some((page, ids)) = t.ed.selection.annots() {
                    let ids = ids.to_vec();
                    t.ed.actions.push(EdAction::SetTicked(page, ids, on));
                }
            }
            Act::AddPoint => self.tabs[self.active].ed.add_point(),
            Act::DeletePoint => self.tabs[self.active].ed.delete_point(),
            Act::LockField | Act::UnlockField => {
                let t = &mut self.tabs[self.active];
                if let Some((p, ids)) = t.ed.selection.fields() {
                    let lock = a == Act::LockField;
                    let ids = ids.to_vec();
                    t.ed.actions.push(EdAction::LockFields(p, ids, lock));
                }
            }
            Act::UseFieldLook => {
                let t = &mut self.tabs[self.active];
                if let Some((kind, look)) = t.ed.field_look() {
                    self.settings.set_field_look(kind, look);
                    t.notice = Some(format!("New {} will look like this one", kinds_of(kind)));
                }
            }
            Act::Nudge(dx, dy) => {
                let shift = ctx.input(|i| i.modifiers.shift);
                let step = if shift { 10.0 } else { 1.0 };
                let (dx, dy) = (dx as f32 * step, dy as f32 * step);
                self.tabs[self.active].ed.nudge(dx, dy);
            }
            Act::Align(how) => {
                let t = &mut self.tabs[self.active];
                t.ed.align(how, &t.sizes);
            }
            Act::Distribute(axis) => self.tabs[self.active].ed.distribute(axis),
            Act::SameSize(how) => self.tabs[self.active].ed.same_size(how),
            Act::Order(order) => self.tabs[self.active].ed.order(order),
            Act::Turn(how) => self.tabs[self.active].ed.turn(how),
            Act::Flip(how) => self.tabs[self.active].ed.flip(how),
            // On, or off again, as Word's Crop (#239).
            Act::CropImage => self.tabs[self.active].ed.crop_image(),
            Act::Extend(toward) => {
                let t = &mut self.tabs[self.active];
                t.ed.extend_by(&t.pdf, toward);
                t.reveal = t.ed.words_end();
            }
            // Setting the crop on the pages: Esc closes the Crop section, showing the pages
            // as cropped again.
            Act::Escape if self.tabs[self.active].crop_view() => self.tabs[self.active].end_crop(),
            // Pages dragged stay, pages cut are no longer, then the insertion bar goes, then
            // in Organise the pages selected are let go (Tab::escape_pages).
            Act::Escape => {
                let t = &mut self.tabs[self.active];
                if !t.escape_pages() {
                    t.ed.escape();
                }
            }
            Act::NextPage | Act::PrevPage | Act::FirstPage | Act::LastPage => {
                let t = &mut self.tabs[self.active];
                let (layout, cover) = (t.layout, t.cover);
                let last = t.page_count().saturating_sub(1);
                let to = match a {
                    Act::NextPage => t.step_page(1, layout, cover),
                    Act::PrevPage => t.step_page(-1, layout, cover),
                    Act::FirstPage => 0,
                    _ => last,
                };
                t.go_to(to);
            }
            // The status bar's page box, its page selected to type over ([`page_box`]).
            Act::GoToPage => {
                ctx.memory_mut(|m| m.request_focus(egui::Id::unique(PAGE_BOX)));
                self.page_box_select = true;
            }
            // The active document changes, kept at the page it was on; the choice also
            // becomes the default for documents opened later without a preference.
            Act::Layout(l) => {
                // Shown as on, Facing pages turns off again, as View's button does.
                let now = self
                    .tabs
                    .get(self.active)
                    .map_or(self.settings.layout, |t| t.layout);
                let l = match (l, now) {
                    (Layout::Facing, Layout::Facing) => Layout::Continuous,
                    _ => l,
                };
                self.settings.layout = l;
                self.settings.save();
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.layout = l;
                    t.go_to(t.current);
                }
            }
            Act::ToggleCover => {
                let cover = match self.tabs.get(self.active) {
                    Some(t) => !t.cover,
                    None => !self.settings.cover,
                };
                self.settings.cover = cover;
                self.settings.save();
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.cover = cover;
                    t.go_to(t.current);
                }
            }
            Act::Undo => {
                self.tabs[self.active].undo(ctx);
                self.back_as_saved(self.active);
            }
            Act::Redo => self.redo(ctx),
            Act::Copy | Act::Cut | Act::Paste => {
                let clip = match a {
                    Act::Copy => Clip::Copy,
                    Act::Cut => Clip::Cut,
                    _ => Clip::Paste,
                };
                // The clipboard holds one thing, as a word processor's: what is copied or cut
                // now replaces the pages, fields or objects copied or cut before, once it is
                // (a Copy or Cut refused leaves them).
                let t = &mut self.tabs[self.active];
                match (t.ed.typing_id(), clip) {
                    // The typing takes the keyboard back, and then the system copies or cuts
                    // what is selected in it, or pastes at its caret.
                    (Some(id), _) => {
                        t.ed.refocus_typing();
                        if clip != Clip::Paste {
                            self.let_go();
                        }
                        self.clip = Some((clip, id));
                    }
                    (None, Clip::Paste) => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        match t.ed.selection {
                            // Over words selected while reading, what the system pastes is
                            // typed in their place, as Ctrl+V types it (`App::type_over`).
                            Selection::Words { .. } => {}
                            // Else what the system's clipboard holds is asked for first, as
                            // what was copied last wins: LimarePDF's pages, fields or objects
                            // if it is what they gave it, else what it holds; a picture goes
                            // on the page in view (`App::type_over`).
                            Selection::Pages(_)
                            | Selection::Objects { .. }
                            | Selection::Annots { .. }
                            | Selection::Link { .. }
                            | Selection::Fields { .. }
                            | Selection::None => self.paste_asked = Some(ctx.input(|i| i.time)),
                        }
                    }
                    (None, Clip::Copy) => self.copy_selected(ctx, false),
                    (None, Clip::Cut) => self.copy_selected(ctx, true),
                }
            }
            Act::Duplicate => self.duplicate(ctx),
            Act::CopyToPages => self.ask_copy_to_pages(),
            Act::DetectFields => self.ask_detect_fields(),
            Act::CopyObjectText => {
                let lines = self.tabs[self.active].ed.selected_line_text();
                if !lines.is_empty() {
                    self.status = match lines.len() {
                        1 => "Copied the line's text.".into(),
                        n => format!("Copied the text of {n} lines."),
                    };
                    ctx.copy_text(lines.join("\n"));
                }
            }
            // Words to find, typed in Search results' field.
            Act::Find => {
                self.show_view(Side::Search);
                let t = &mut self.tabs[self.active];
                t.focus_query = true;
                t.find_patterns = false;
                t.replace.shown = false;
            }
            // Search results finding text by its form, to mark it for redaction (#254).
            Act::MarkPatternsRedact if has => {
                self.show_view(Side::Search);
                let t = &mut self.tabs[self.active];
                t.find_patterns = true;
                t.replace.shown = false;
            }
            Act::AddPattern => {
                use crate::own_patterns::MAX_PATTERNS;
                self.dialog = match self.settings.patterns.len() < MAX_PATTERNS {
                    true => Dialog::AddPattern(Box::default()),
                    false => Dialog::Message(
                        "Add a pattern".into(),
                        format!(
                            "You have {MAX_PATTERNS} patterns of your own, the most there can be. \
                             Remove one from its menu in Search results first."
                        ),
                    ),
                };
            }
            // Search results with Replace's field: the keyboard in the search field, or with
            // something to search for already there, in Replace's. Words alone are replaced.
            Act::Replace if has => {
                self.show_view(Side::Search);
                let t = &mut self.tabs[self.active];
                t.replace.shown = true;
                t.find_patterns = false;
                match Query::new(&t.query).is_empty() {
                    true => t.focus_query = true,
                    false => t.replace.focus = true,
                }
            }
            Act::ReplaceMatch if has => self.tabs[self.active].replace_match(ctx),
            Act::ReplaceAll if has && !self.busy => self.replace_all(ctx),
            // F3 and Shift+F3: the next match or the one before, the keyboard left where it
            // is, Search results shown, where the search follows the document; with nothing
            // to search for, Find, as a browser's F3 opens its find bar.
            Act::FindNext | Act::FindPrevious if has => {
                if self.tabs[self.active].sought().is_empty() {
                    self.act(ctx, Act::Find);
                } else {
                    self.show_view(Side::Search);
                    let delta = if a == Act::FindNext { 1 } else { -1 };
                    self.tabs[self.active].find_step(delta);
                }
            }
            // Organise's cards have a zoom of their own (NEW-14).
            Act::ZoomIn | Act::ZoomOut | Act::Actual | Act::ZoomTo(_)
                if has && self.tabs[self.active].organising() =>
            {
                let z = self.settings.organise_zoom;
                let z = match a {
                    Act::ZoomIn => z * 1.2,
                    Act::ZoomOut => z / 1.2,
                    Act::ZoomTo(percent) => percent as f32 / 100.0,
                    _ => crate::settings::ORGANISE_ZOOM,
                };
                self.tabs[self.active].zoom_grid(z);
                self.keep_grid_zoom();
            }
            Act::ZoomIn => {
                let t = &mut self.tabs[self.active];
                t.set_zoom(t.zoom * 1.2);
            }
            Act::ZoomOut => {
                let t = &mut self.tabs[self.active];
                t.set_zoom(t.zoom / 1.2);
            }
            Act::ZoomTo(percent) => self.tabs[self.active].set_zoom(percent as f32 / 100.0),
            Act::Actual => self.tabs[self.active].set_zoom(1.0),
            // On: the zoom follows the view's width (see Tab::show_pages); off: it stays.
            Act::FitWidth => {
                let t = &mut self.tabs[self.active];
                t.fit = !t.fit;
            }
            Act::Organise if has => {
                let t = &mut self.tabs[self.active];
                let on = !t.organising();
                if t.set_organise(ctx, on) && on {
                    self.band = Band::Pages;
                }
            }
            Act::SelectAllPages if has => self.tabs[self.active].select_all_pages(),
            Act::RotL | Act::RotR => {
                let deg = if matches!(a, Act::RotR) { 90 } else { 270 };
                let t = &mut self.tabs[self.active];
                let idx = t.targets();
                t.arrange(ctx, &idx, |p| p.rotate_pages(&idx, deg));
            }
            Act::Delete => {
                let t = &mut self.tabs[self.active];
                let idx = t.targets();
                let before = t.revision;
                t.arrange(ctx, &[], |p| p.delete_pages(&idx));
                if t.revision != before {
                    let n = idx.len();
                    let what = if n == 1 {
                        format!("page {}", idx[0] + 1)
                    } else {
                        format!("{n} pages")
                    };
                    self.notify(ctx, self.active, format!("Deleted {what}"), true);
                }
            }
            Act::RemoveBlank => self.spawn_job(ctx, "Remove blank pages", Vec::new(), |p| {
                let gone = p.remove_blank_pages(limarepdf_core::BLANK_TOLERANCE)?;
                let text = match gone.len() {
                    0 => "No blank pages were found.".to_string(),
                    1 => format!(
                        "Removed 1 blank page: {}. Undo brings it back.",
                        limarepdf_core::format_page_range(&gone)
                    ),
                    n => format!(
                        "Removed {n} blank pages: {}. Undo brings them back.",
                        limarepdf_core::format_page_range(&gone)
                    ),
                };
                Ok((!gone.is_empty(), text))
            }),
            Act::Extract => {
                let t = &mut self.tabs[self.active];
                // Pages from a password-protected document get no recovery copies either.
                let protected = t.is_protected();
                match t.pdf.extract(&t.targets()) {
                    Ok(p) => {
                        if self.add_tab(ctx, p, None, None, true) {
                            self.tabs[self.active].copy.protected = protected;
                        }
                    }
                    Err(e) => t.error = Some(format!("{e:#}")),
                }
            }
            Act::Split => self.reveal(Section::Split),
            // At the page before's size, or the first page's at the start.
            Act::Blank => {
                let t = &self.tabs[self.active];
                let at = t.insert_at();
                let size = t.sizes.get(at.saturating_sub(1)).copied();
                self.insert_blank(ctx, at, size.unwrap_or((612.0, 792.0)));
            }
            Act::Merge | Act::InsertPdf => {
                let t = &self.tabs[self.active];
                let d = Self::pdf_dialog(Some(t), self.settings.folder.as_deref());
                match Self::pick_files(d) {
                    Some(files) if a == Act::Merge => self.merge_files(ctx, &files),
                    Some(files) => self.insert_files(ctx, &files),
                    None => {}
                }
            }
            Act::MovePages(to) => self.tabs[self.active].move_pages(ctx, to),
            Act::InsertImages => {
                let t = &self.tabs[self.active];
                let folder = self.settings.folder.as_deref();
                let Some(files) = Self::pick_images(Some(t), folder) else {
                    return;
                };
                let Some(data) = self.read_images(&files) else {
                    return;
                };
                let t = &mut self.tabs[self.active];
                // At the insertion bar, else after the selected pages or the current page.
                let (at, before) = (t.insert_at(), t.page_count());
                t.arrange(ctx, &[], |p| insert_images(p, at, &data));
                t.placed(at, t.page_count() - before);
            }
            Act::Scans => self.reveal(Section::Scans),
            Act::Ocr => {
                // A language file may have been added since, with the command line.
                self.ocr_readable = ocr_readable(&self.settings);
                self.reveal(Section::Ocr);
            }
            // The scan banner's, for every page; without the language's file, the OCR
            // section says how to add it.
            Act::OcrToText if has && !self.busy => {
                if self.ocr_ready() {
                    let all = (0..self.tabs[self.active].page_count()).collect();
                    self.make_editable(ctx, all);
                }
            }
            Act::HeaderFooter => self.reveal(Section::HeaderFooter),
            Act::Watermark => self.reveal(Section::Watermark),
            // Crop again while the crop is being set ends it, as in Word.
            Act::Crop if self.tabs[self.active].crop_view() => self.tabs[self.active].end_crop(),
            Act::Crop => self.reveal(Section::Crop),
            Act::Resize => self.reveal(Section::Resize),
            Act::Props => self.reveal(Section::Properties),
            Act::Security => self.reveal(Section::Security),
            // The selected line, on the page; with none, the text tool, to click a line. On
            // (the Text tool, or text being edited on the page), back to the read tool, what
            // was typed kept.
            Act::CheckUncertain => self.tabs[self.active].check_uncertain(),
            Act::AcceptUncertain => self.tabs[self.active].accept_uncertain(),
            Act::EditObjectText => {
                let c = self.shown.unwrap_or_else(|| self.state(ctx));
                let t = &mut self.tabs[self.active];
                if band::is_on(Act::EditObjectText, &c) {
                    t.ed.set_tool(Tool::Read);
                } else if t.ed.selection.words().is_some() && t.ed.edit_words(&t.pdf) {
                    self.open_inspector();
                } else if t.ed.one_line_selected() {
                    self.open_inspector();
                    let t = &mut self.tabs[self.active];
                    t.ed.edit_selected_text(&t.pdf);
                } else {
                    t.ed.edit_text();
                }
            }
            Act::MoveText => self.tabs[self.active].ed.move_text(),
            Act::EditParagraph => self.set_paragraphs(!self.settings.paragraphs),
            Act::JoinHyphen => self.tabs[self.active].ed.settle_hyphen(ctx, true, false),
            Act::KeepHyphen => self.tabs[self.active].ed.settle_hyphen(ctx, false, false),
            Act::SignWith(pick) => {
                let ed = &mut self.tabs[self.active].ed;
                ed.set_tool(Tool::Sign);
                ed.sign.pick = pick;
            }
            Act::CreateSign(role) => {
                let ed = &mut self.tabs[self.active].ed;
                ed.set_tool(Tool::Sign);
                let author = self.settings.author();
                ed.sign.start_create(role, &author, None);
            }
            Act::ReplaceImage => {
                let t = &mut self.tabs[self.active];
                let Some((page, id)) = t.ed.sel() else {
                    return;
                };
                if t.ed.selected_object().is_some_and(|o| o.inline) {
                    t.error = Some(
                        "This image is stored inside the page's content (an inline image): \
                         it can be moved, resized or deleted, but not replaced."
                            .into(),
                    );
                } else if let Some(bytes) = crate::editor::pick_image(ctx) {
                    t.ed.actions.push(EdAction::ReplaceImage(page, id, bytes));
                }
            }
            _ => {}
        }
    }

    /// Open the inspector's page labels for the selected pages, or the current page.
    fn reveal_labels(&mut self) {
        self.reveal(Section::Labels);
        let t = &mut self.tabs[self.active];
        if t.ed.selection.pages().is_none() {
            t.ed.selection = Selection::pages_from([t.current].into());
        }
    }

    /// Use the desktop's accent colour, read again now, if the user follows it; else
    /// LimarePDF's teal. Read on a thread where the desktop can be slow to say
    /// ([`accent::asks_slowly`]), the result taken in as the window is drawn.
    fn read_accent(&mut self, ctx: &egui::Context) {
        if self.settings.accent == Accent::LimarePdf {
            self.accent_read = None;
            theme::set_accent(ctx, None);
            return;
        }
        if !accent::asks_slowly() {
            theme::set_accent(ctx, accent::desktop());
            return;
        }
        if self.accent_read.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // Gone when the app has gone; nothing to tell then.
            let _ = tx.send(accent::desktop());
            ctx.request_repaint();
        });
        self.accent_read = Some(rx);
    }

    /// Copy, Cut or Paste clicked in the band for the text being typed: once that text has
    /// the keyboard back, the system copies or cuts what is selected in it, or pastes at its
    /// caret. Dropped if the typing ends first.
    fn clipboard(&mut self, ctx: &egui::Context) {
        let Some((clip, id)) = self.clip else {
            return;
        };
        let typing = self.tabs.get(self.active).and_then(|t| t.ed.typing_id());
        if typing != Some(id) {
            self.clip = None;
            return;
        }
        if ctx.memory(|m| m.has_focus(id)) && !ctx.input(|i| i.pointer.any_down()) {
            ctx.send_viewport_cmd(match clip {
                Clip::Copy => egui::ViewportCommand::RequestCopy,
                Clip::Cut => egui::ViewportCommand::RequestCut,
                Clip::Paste => egui::ViewportCommand::RequestPaste,
            });
            self.clip = None;
        }
    }

    /// Show one of the side panel's views, opening the panel.
    fn show_view(&mut self, side: Side) {
        self.side.set_open(true);
        self.keep_panels();
        self.tabs[self.active].side = side;
    }

    /// Organise's zoom, as the active tab has it now, kept for next time.
    fn keep_grid_zoom(&mut self) {
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        if t.grid_zoom != self.settings.organise_zoom {
            self.settings.organise_zoom = t.grid_zoom;
            self.settings.save();
        }
    }

    /// The units lengths are shown in: those chosen, else the region's (#242).
    pub(crate) fn units(&self) -> crate::units::Unit {
        self.settings.units.unwrap_or_else(region_units)
    }

    /// The grid as set, else the units' at first (#242).
    pub(crate) fn grid(&self) -> crate::rulers::Grid {
        let s = &self.settings;
        crate::rulers::Grid::of(self.units(), s.grid_spacing, s.grid_divisions)
    }

    /// What the Settings window shows: the settings as they are, the page layout the one new
    /// documents open in.
    fn prefs(&self, ctx: &egui::Context) -> dlg::Prefs {
        let s = &self.settings;
        let (languages, language) = language_names(ctx);
        dlg::Prefs {
            name: s.author(),
            folder: s.folder.clone(),
            recovery: s.recovery,
            theme: s.theme,
            accent: s.accent,
            page_look: s.page_look,
            pictures_too: s.pictures_too,
            minimal: s.minimal,
            compact: s.compact_commands,
            planned: s.show_planned,
            docked: s.controls_docked,
            // The default, not the tab in front's, which may be the document's own (#450).
            layout: s.layout,
            cover: s.cover,
            page_labels: s.page_labels,
            fields: s.fields_shown,
            paragraphs: s.paragraphs,
            snap: s.snap,
            units: self.units(),
            rulers: s.rulers,
            grid: s.grid,
            grid_lines: self.grid(),
            snap_grid: s.snap_grid,
            guides: s.guides,
            spelling: s.spelling,
            stamp_name_date: s.stamp_name_date,
            languages,
            language,
            timestamp_server: s.timestamp_server.clone(),
        }
    }

    /// Takes what differs in the Settings window's `p` from the settings as they are
    /// (`was`), as the menus' commands take it, open documents included; with no document
    /// open too. The name and the timestamp server are taken without spaces around them.
    fn apply_prefs(&mut self, ctx: &egui::Context, was: &dlg::Prefs, p: &dlg::Prefs) {
        let name = p.name.trim();
        let server = p.timestamp_server.trim();
        let same = dlg::Prefs {
            name: name.to_string(),
            timestamp_server: server.to_string(),
            ..p.clone()
        };
        if same == *was {
            return;
        }
        // Those that change more than the setting.
        if p.recovery != was.recovery {
            self.toggle_recovery();
        }
        if p.theme != was.theme {
            self.act(ctx, Act::Theme(p.theme));
        }
        if p.accent != was.accent {
            self.act(ctx, Act::Accent(p.accent));
        }
        if p.paragraphs != was.paragraphs {
            self.set_paragraphs(p.paragraphs);
        }
        if p.minimal != was.minimal {
            self.act(ctx, Act::ToggleMinimal);
        }
        if p.units != was.units {
            self.act(ctx, Act::Units(p.units));
        }
        // Changed here, the default and the document in front change, as View's commands
        // change them; otherwise both stay (#450).
        if (p.layout, p.cover) != (was.layout, was.cover) {
            (self.settings.layout, self.settings.cover) = (p.layout, p.cover);
            if let Some(t) = self.tabs.get_mut(self.active) {
                (t.layout, t.cover) = (p.layout, p.cover);
                t.go_to(t.current);
            }
        }
        if p.language != was.language {
            let (langs, _) = crate::spell::languages(ctx);
            if let Some(l) = langs.get(p.language) {
                self.settings.spelling_language = Some(l.key.clone());
            }
        }
        let s = &mut self.settings;
        if name != was.name {
            s.author = Some(name.to_string());
        }
        s.folder.clone_from(&p.folder);
        s.page_look = p.page_look;
        s.pictures_too = p.pictures_too;
        s.compact_commands = p.compact;
        s.show_planned = p.planned;
        s.controls_docked = p.docked;
        s.page_labels = p.page_labels;
        s.fields_shown = p.fields;
        s.snap = p.snap;
        s.rulers = p.rulers;
        s.grid = p.grid;
        s.snap_grid = p.snap_grid;
        s.guides = p.guides;
        // Set only when changed: the units' own until then.
        if p.grid_lines.spacing != was.grid_lines.spacing {
            s.grid_spacing = Some(p.grid_lines.spacing);
        }
        if p.grid_lines.divisions != was.grid_lines.divisions {
            s.grid_divisions = Some(p.grid_lines.divisions);
        }
        s.spelling = p.spelling;
        s.stamp_name_date = p.stamp_name_date;
        server.clone_into(&mut s.timestamp_server);
        for t in &mut self.tabs {
            t.use_labels = p.page_labels;
            t.ed.form.highlight = p.fields;
        }
        self.settings.save();
    }

    /// The folder the user picks in the chooser `d`, if any.
    #[cfg(not(test))]
    fn pick_folder(d: rfd::FileDialog) -> Option<PathBuf> {
        d.pick_folder()
    }

    /// Tests get the folder [`tests::FOLDER`] holds, or nothing (see [`Self::save_as`]).
    #[cfg(test)]
    fn pick_folder(_: rfd::FileDialog) -> Option<PathBuf> {
        tests::FOLDER.with(std::cell::Cell::take)
    }

    /// Paragraph editing on or off (Edit > Text flow's Paragraph, the inspector's Editing
    /// row, the menus and the command search; NEW-01), for every tab and remembered between
    /// runs; the text being edited in the tab in front follows ([`Editor::set_paragraph`]).
    fn set_paragraphs(&mut self, on: bool) {
        self.settings.paragraphs = on;
        self.settings.save();
        for t in &mut self.tabs {
            t.ed.paragraphs = on;
        }
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.ed.set_paragraph(&t.pdf, on);
        }
    }

    /// Open the inspector, as the user's choice.
    fn open_inspector(&mut self) {
        self.inspector.set_open(true);
        self.keep_panels();
    }

    /// Moves the keyboard for this frame's F6 or Shift+F6 (ENH-10), and notes the control
    /// that has it as the last used in its region. Typing open on the page waits there for
    /// the keyboard to come back, and a form field's text box, which keeps its value as it
    /// is left, is noted to go back to ([`Parked`]).
    fn move_region(&mut self, ctx: &egui::Context) {
        let focused = ctx.memory(|m| m.focused());
        self.regions.note(ctx, focused);
        let step = std::mem::take(&mut self.regions.step);
        if step == 0 {
            return;
        }
        // Nothing with the keyboard: the keys go to the page.
        let typing = self.tabs.get(self.active).and_then(|t| t.ed.typing_id());
        let from = match focused {
            Some(id) if Some(id) != typing => self.regions.of_control(ctx, id),
            _ => None,
        }
        .unwrap_or(Region::Page);
        let open = !self.tabs.is_empty();
        let Some((to, stop)) = self.regions.next(ctx, from, step, open) else {
            return;
        };
        if let Some(t) = self
            .tabs
            .get_mut(self.active)
            .filter(|_| from == Region::Page)
        {
            t.ed.parked = match (focused, t.ed.form.typing_in()) {
                (Some(id), _) if Some(id) == typing => {
                    // What is selected there, given back with the keyboard.
                    page_text::held(ctx, id);
                    Some(Parked::Typing(id))
                }
                (_, Some((name, widget))) => Some(Parked::Field(name, widget)),
                _ => None,
            };
        }
        self.regions.ring = false;
        match stop {
            Some(id) => ctx.memory_mut(|m| m.request_focus(id)),
            None if to == Region::Page => self.keys_to_page(ctx, focused),
            None => {}
        }
    }

    /// The keyboard back to the page (F6): to the typing or form field left there, or, with
    /// neither, to the page itself, which takes the keys with nothing focused (as after a
    /// click on it); the page being read is outlined to show it, unless a field's ring does.
    fn keys_to_page(&mut self, ctx: &egui::Context, focused: Option<egui::Id>) {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        match t.ed.parked.take() {
            Some(Parked::Typing(id)) => {
                page_text::give_back(ctx, id);
                // Its typing undone as before.
                page_text::hand_back(ctx, id);
            }
            Some(Parked::Field(name, widget)) => t.ed.form.focus_field(&name, widget),
            None => {
                if let Some(id) = focused {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
                self.regions.ring = !t.ed.form.ringed();
            }
        }
    }

    /// Remember the user's choice of open or closed panels, when it changed.
    fn keep_panels(&mut self) {
        let s = &mut self.settings;
        let now = (self.side.wanted(), self.inspector.wanted());
        if (s.navigation_panel, s.inspector_panel) != now {
            (s.navigation_panel, s.inspector_panel) = now;
            s.save();
        }
    }

    /// Remember the width of the panel `panel`, `width` points wide this frame, once the
    /// user has let go of its edge (`held`: being moved this frame; see
    /// [`panels::edge_held`]). A panel widened by what it holds keeps the width given.
    fn keep_width(&mut self, panel: &'static str, width: f32, held: bool) {
        let was = self.resizing.contains(&panel);
        if held && !was {
            self.resizing.push(panel);
        } else if !held && was {
            self.resizing.retain(|p| *p != panel);
            self.settings.keep_width(panel, width);
        }
    }

    /// Open section `s` of the inspector and scroll to it: a tool alone, as the task chosen
    /// (PF-40). The panel must show the page or document sections, so an object, comment or
    /// word selection is dropped and a tool that adds content gives way to the read tool;
    /// the document's properties also drop a page selection.
    fn reveal(&mut self, s: Section) {
        self.open_inspector();
        let t = &mut self.tabs[self.active];
        let ed = &mut t.ed;
        ed.selection.clear_object();
        ed.selection.clear_words();
        if ed.selection.annots().is_some() {
            ed.selection = Selection::None;
        }
        if ed.owns_panel() {
            ed.set_tool(Tool::Read);
        }
        if !s.is_task() {
            ed.selection = Selection::None;
        }
        t.forms.choose(s);
    }

    /// Offers the page text selected in the tab in front for X11 and Wayland's PRIMARY
    /// selection (pasted elsewhere with the middle button, as text selected in a text box
    /// is), once it settles: not while a button is held, and once for each new selection
    /// (ENH-34). Other platforms have no PRIMARY selection, and egui ignores it there.
    fn offer_selection(&mut self, ctx: &egui::Context) {
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        let same = |(id, s): &(u64, Selection)| *id == t.id && *s == t.ed.selection;
        if self.offered.as_ref().is_some_and(same) || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        if let Some(text) = t.ed.selected_text().filter(|s| !s.is_empty()) {
            ctx.send_cmd(egui::OutputCommand::TextSelectionSettled(text));
        }
        self.offered = Some((t.id, t.ed.selection.clone()));
    }

    /// The front tab's toast, bottom centre above the status bar, until it times out, is
    /// dismissed, or its Undo or Make text editable is pressed. The toasts of tabs behind wait,
    /// for a while.
    fn toast_ui(&mut self, ctx: &egui::Context) {
        let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
        let front = self.tabs.get(self.active).map(|t| t.id);
        let tabs = &self.tabs;
        self.toasts.retain_mut(|toast| {
            let Some(t) = tabs.iter().find(|t| t.id == toast.tab) else {
                return false;
            };
            // Something came after its change: another change, Undo, Redo, or typing.
            let later = |h| h != t.history() || t.ed.pending() || t.typing_in_forms();
            if toast.undo.is_some_and(later) {
                return false;
            }
            let (made, seconds) = toast.made;
            if toast.until.is_none() && pass > made {
                toast.until = Some(now + seconds);
            }
            let until = toast.until.unwrap_or(f64::INFINITY);
            match (Some(t.id) == front, toast.away) {
                (true, None) => now < until,
                (true, Some((since, left))) => {
                    toast.until = Some(now + left.max(TOAST_BACK));
                    toast.away = None;
                    now - since < TOAST_AWAY
                }
                (false, None) => {
                    toast.away = Some((now, toast.until.map_or(seconds, |u| u - now)));
                    now < until
                }
                (false, Some((since, _))) => now - since < TOAST_AWAY,
            }
        });
        let Some(toast) = self.toasts.iter().find(|t| Some(t.tab) == front) else {
            return;
        };
        match toast.until {
            Some(until) => {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
            }
            // The next frame starts its time.
            None => ctx.request_repaint(),
        }
        let (mut undo, mut close, mut edit) = (false, false, None);
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -40.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(&toast.text);
                            ui.add_space(8.0);
                            // The next step for the area just recognised (#369).
                            if let Some((page, rect, picture)) = toast.then {
                                let b = egui::Button::new("Make text editable");
                                let tip = "Write its recognised lines as text that can be \
                                           edited, in the font their print matches, and take \
                                           their print out of the picture";
                                if ui.add(b).on_hover_text(tip).clicked() {
                                    (edit, close) = (Some(((page, rect), picture)), true);
                                }
                            }
                            if toast.undo.is_some() {
                                let b = egui::Button::new(egui::RichText::new("Undo").strong());
                                let tip = tooltip(ctx, actions::get(Act::Undo));
                                if ui.add(b).on_hover_text(tip).clicked() {
                                    (undo, close) = (true, true);
                                }
                            }
                            let x = egui::Button::new(theme::icon(icon::X));
                            let x = ui.add(x.frame_when_inactive(false));
                            x.widget_info(|| named("Dismiss"));
                            if x.on_hover_text("Dismiss").clicked() {
                                close = true;
                            }
                        });
                    });
            });
        if close {
            self.toasts.retain(|t| Some(t.tab) != front);
        }
        // At once, while its change is still the last thing in the tab, as checked above.
        if undo {
            self.run_command(ctx, actions::name(Act::Undo), |app, ctx| {
                app.act(ctx, Act::Undo)
            });
        }
        if let Some((area, picture)) = edit {
            self.run_command(ctx, OCR_AREA_EDIT_JOB, |app, ctx| {
                app.make_area_editable(ctx, area, picture, None)
            });
        }
    }

    /// Show a toast about something that just happened in tab `i`, replacing the tab's
    /// earlier one; `undo` for a change Undo takes back.
    fn notify(&mut self, ctx: &egui::Context, i: usize, text: String, undo: bool) {
        self.notify_then(ctx, i, text, undo, None);
    }

    /// [`App::notify`], offering to make the text in `then` editable next (#369), the area
    /// whose text was just recognised.
    fn notify_then(
        &mut self,
        ctx: &egui::Context,
        i: usize,
        text: String,
        undo: bool,
        then: Option<(usize, [f32; 4], bool)>,
    ) {
        let t = &self.tabs[i];
        let seconds = then.map_or(TOAST_SECONDS, |_| TOAST_NEXT_SECONDS);
        let toast = Toast {
            tab: t.id,
            text,
            undo: undo.then(|| t.history()),
            then,
            made: (ctx.cumulative_pass_nr(), seconds),
            until: None,
            away: None,
        };
        self.toasts.retain(|x| x.tab != toast.tab);
        self.toasts.push(toast);
    }

    /// Insert a blank page of `size` points as page `at` (0-based) and show it.
    fn insert_blank(&mut self, ctx: &egui::Context, at: usize, size: (f32, f32)) {
        let t = &mut self.tabs[self.active];
        let before = t.page_count();
        t.arrange(ctx, &[], |p| p.insert_blank(at, size.0, size.1));
        t.placed(at, t.page_count() - before);
    }

    /// Applies the active tab's redactions, or removes its hidden information `hidden`, once
    /// the status bar has said so: the work runs on the window's thread, which draws nothing
    /// meanwhile, and the frame answering the question still shows it (PB-163).
    fn remove_soon(&mut self, ctx: &egui::Context, hidden: Option<Vec<limarepdf_core::Hidden>>) {
        self.removing = Some(Removing {
            asked: self.asked(),
            hidden,
            frame: ctx.cumulative_frame_nr(),
        });
        ctx.request_repaint();
    }

    /// Runs the removal answered two frames ago, its busy sign now on screen, on the tab
    /// still as it was; it waits while a question is open, as what it says would replace it.
    fn remove_now(&mut self, ctx: &egui::Context) {
        let now = ctx.cumulative_frame_nr();
        let free = matches!(self.dialog, Dialog::None);
        let Some(r) = self.removing.take_if(|r| free && r.frame + 1 < now) else {
            if self.removing.is_some() {
                ctx.request_repaint();
            }
            return;
        };
        timing::mark("removal start", String::new);
        if self.still(&r.asked) {
            match &r.hidden {
                Some(what) => self.remove_hidden(ctx, what),
                None => self.apply_redactions(ctx),
            }
        }
        timing::mark("removal end", String::new);
    }

    /// Removes everything under the active tab's redaction marks, once its recovery copies
    /// are withdrawn (recovery design, section 4).
    fn apply_redactions(&mut self, ctx: &egui::Context) {
        if let Err(stop) = self.withdraw_copies(self.active, "applied the redactions") {
            self.dialog = stop;
            return;
        }
        let t = &mut self.tabs[self.active];
        let mut report = None;
        let ok = t.edit_removing(ctx, |p| {
            report = Some(p.apply_redactions()?);
            Ok(())
        });
        if let Some(r) = report.filter(|_| ok) {
            self.dialog = Dialog::Message("Redactions applied".into(), report_text(&r));
        }
    }

    /// Redoes the active tab's last undone change. Redoing a redaction or a removal of
    /// hidden information removes the content again, so its recovery copies are withdrawn
    /// first, as before the command itself: a copy written after the undo holds the content.
    fn redo(&mut self, ctx: &egui::Context) {
        if self.tabs[self.active].redo_removes() {
            if let Err(stop) = self.withdraw_copies(self.active, "redone the change") {
                self.dialog = stop;
                return;
            }
        }
        self.tabs[self.active].redo(ctx);
        self.back_as_saved(self.active);
    }

    /// Adds the pages of `files` to the end of the active tab, reading them in the
    /// background; a file that needs a password asks for it (BUG-20).
    fn merge_files(&mut self, ctx: &egui::Context, files: &[PathBuf]) {
        let a = Appending {
            tab: self.tabs[self.active].id,
            to: PagesGo::End,
            files: files.to_vec(),
            read: Vec::new(),
        };
        self.read_appending(ctx, Box::new(a), None);
    }

    /// Inserts the pages of `files` in the active tab where pages go
    /// ([`Tab::insert_at`]), reading them in the background as [`App::merge_files`] does.
    fn insert_files(&mut self, ctx: &egui::Context, files: &[PathBuf]) {
        let t = &self.tabs[self.active];
        let at = t.insert_at();
        let a = Appending {
            tab: t.id,
            to: PagesGo::After(at.checked_sub(1).and_then(|p| t.page_id(p))),
            files: files.to_vec(),
            read: Vec::new(),
        };
        self.read_appending(ctx, Box::new(a), None);
    }

    /// Reads the files of `a` in the background from the first not yet read, that one with
    /// `password` if given, as far as one that needs a password or can't be read.
    fn read_appending(
        &mut self,
        ctx: &egui::Context,
        mut a: Box<Appending>,
        mut password: Option<String>,
    ) {
        let what = match a.to {
            PagesGo::End => "Append PDFs",
            PagesGo::After(_) => "Insert PDF pages",
        };
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut stop = None;
            while let Some(f) = a.files.get(a.read.len()).cloned() {
                let given = password.take();
                match crate::guard(|| Pdf::open(&f, given.as_deref())) {
                    Ok(d) => a.read.push(Some(d)),
                    Err(e) => {
                        stop = Some(if needs_password(&e) {
                            AppendStop::Password(given.map(|_| INCORRECT_PASSWORD.into()))
                        } else {
                            AppendStop::Failed(unreadable(&f, &e))
                        });
                        break;
                    }
                }
            }
            let _ = tx.send(Loaded::Append(a, stop));
            ctx.request_repaint();
        });
        self.busy = true;
        // Shown as spawn_job's are (#458).
        self.appending = Some(what);
        self.status.clear();
    }

    /// Adds the pages of the files read for `a` to its tab, where they go, in one step. Pages
    /// from a password-protected document make the tab protected: its recovery copies are
    /// withdrawn first, as for a password, and it gets no more. Their form fields join the
    /// document's (#235), and a message says what that changed. A form made for Adobe Reader
    /// alone (XFA) adds nothing, named. Into one, files with form fields are asked about
    /// first, their fields drawn onto their pages; with an answer LimarePDF can't draw,
    /// nothing is added.
    fn append_read(&mut self, ctx: &egui::Context, a: Appending) {
        let Some(i) = self.tabs.iter().position(|t| t.id == a.tab) else {
            self.show(Dialog::Message(
                "Pages not added".into(),
                "The document was closed while the files were read, so nothing was added.".into(),
            ));
            return;
        };
        let into_xfa = self.tabs[i].pdf.xfa_only();
        let (mut docs, mut names, mut asked_about) = (Vec::new(), Vec::new(), Vec::new());
        for (f, d) in a.files.iter().zip(a.read) {
            let Some(d) = d else { continue };
            let name = f.file_name().unwrap_or(f.as_os_str());
            let name = name.to_string_lossy().into_owned();
            if d.xfa_only() {
                self.show(xfa_pages(&name));
                return;
            }
            if into_xfa && !d.form_fields().is_empty() {
                if let Some(stop) = undrawable(&d, &name) {
                    self.show(stop);
                    return;
                }
                asked_about.push(name.clone());
            }
            names.push(name);
            docs.push(d);
        }
        if docs.is_empty() {
            return;
        }
        if !asked_about.is_empty() {
            let asked = Asked::of(&self.tabs[i]);
            self.show(Dialog::ConfirmAppendForms(Box::new(AppendForms {
                asked,
                to: a.to,
                docs,
                names: asked_about,
                protected: false,
                cut_from: None,
            })));
            return;
        }
        self.add_pages(ctx, i, docs, &names, a.to, false);
    }

    /// Adds the pages of `docs` (named `names`, for what is said) to tab `i`'s document
    /// where they go, in one step: after the page named, first, or at the end (also when that
    /// page has gone since). Pages of a password-protected document (or `protected`, from
    /// one) make the tab protected. Their form fields join the document's: a message says
    /// which were renamed, and which signatures were drawn onto their pages. Whether they
    /// were added.
    fn add_pages(
        &mut self,
        ctx: &egui::Context,
        i: usize,
        docs: Vec<Pdf>,
        names: &[String],
        to: PagesGo,
        protected: bool,
    ) -> bool {
        let protected = protected || docs.iter().any(Pdf::encrypted);
        if protected {
            let done = "added the pages of the password-protected document";
            if let Err(stop) = self.withdraw_copies(i, done) {
                self.show(stop);
                return false;
            }
        }
        let t = &mut self.tabs[i];
        let n = t.page_count();
        let at = match to {
            PagesGo::End => n,
            PagesGo::After(None) => 0,
            PagesGo::After(Some(id)) => t.page_of(id).map_or(n, |p| p + 1),
        };
        let mut joined = Vec::new();
        let added = t.arrange(ctx, &[], |p| {
            joined = p.insert_pages(at, docs)?;
            Ok(())
        });
        if added {
            t.copy.protected |= protected;
            if to != PagesGo::End {
                t.placed(at, t.page_count() - n);
            }
            if let Some(text) = joined_said(names, &joined) {
                self.show(Dialog::Message("Pages added".into(), text));
            }
        }
        added
    }

    /// Pages copied or cut, waiting to be pasted (PF-48).
    fn pages_to_paste(&self) -> bool {
        self.copied_pages.is_some() || self.tabs.iter().any(Tab::has_cut)
    }

    /// Whether what came from the system's clipboard, `image` or `text`, is what LimarePDF
    /// gave it with the pages, fields or objects it holds (#240's Q3); anything while their
    /// picture is still being drawn.
    fn gave_it(&self, image: Option<&egui::ColorImage>, text: Option<&str>) -> bool {
        match (&self.gave, image, text) {
            (Some(Gave::Drawing), _, _) => true,
            (Some(Gave::Text(gave)), None, Some(text)) => gave.trim_end() == text.trim_end(),
            (Some(Gave::Picture(seen)), Some(image), _) => seen.is(image),
            _ => false,
        }
    }

    /// Lets go of the pages, form fields or objects copied or cut: the clipboard holds one
    /// thing, so what is copied or cut next, in LimarePDF or another app, replaces them.
    /// Pages cut stay where they are, no longer cut.
    fn let_go(&mut self) {
        self.copied_pages = None;
        self.copied_fields = None;
        self.copied_objects = None;
        self.gave = None;
        // A picture of objects still being drawn doesn't reach the clipboard.
        self.picture_copies += 1;
        for t in &mut self.tabs {
            t.take_back_cut();
        }
    }

    /// Copy, or Cut (`cut`), with nothing being typed: what is selected in the tab in front,
    /// by its kind (#535: each kind is matched here, none left to a catch-all).
    fn copy_selected(&mut self, ctx: &egui::Context, cut: bool) {
        let t = &mut self.tabs[self.active];
        match t.ed.selection {
            // Form fields (#402) and objects (#240): copied or cut whole, and pasted on a page.
            Selection::Fields { .. } => self.copy_fields(ctx, cut),
            Selection::Objects { .. } => self.copy_objects(ctx, cut),
            // Pages are cut to paste elsewhere; the system's clipboard gets their names, so
            // that the paste keys work wherever the clipboard was empty.
            Selection::Pages(ref chosen) if cut => {
                let chosen: Vec<usize> = chosen.iter().copied().collect();
                let names = pages_named(t, &chosen);
                // Before they are cut: letting go takes back pages cut before.
                self.let_go();
                let t = &mut self.tabs[self.active];
                ctx.copy_text(names.clone());
                self.gave = Some(Gave::Text(names));
                let n = t.cut_selected_pages();
                self.status = format!(
                    "Cut {}: paste to put them where the insertion bar is, or after the pages \
                     selected, in this document or another.",
                    pages_said(n)
                );
            }
            Selection::Pages(_) => self.copy_pages(ctx),
            // The words as text; cut, they are then deleted as Delete deletes them.
            Selection::Words { .. } => {
                let Some(text) = t.ed.selected_text() else {
                    return;
                };
                self.let_go();
                ctx.copy_text(text);
                if !cut {
                    self.status = "Copied the selected text.".into();
                    return;
                }
                let t = &mut self.tabs[self.active];
                self.status = match t.ed.delete_words(&t.pdf) {
                    None => "Cut the selected text.".into(),
                    // None of it could be taken out: copied only.
                    Some(said) => {
                        t.info = Some(said);
                        "Copied the selected text.".into()
                    }
                };
                t.apply_actions(ctx);
            }
            // Copy and Cut are greyed for these: nothing is copied.
            Selection::Annots { .. } | Selection::Link { .. } | Selection::None => {}
        }
    }

    /// Copies the pages selected in the tab in front (PF-48): a document of them is kept to
    /// paste in any tab, and the system's clipboard gets their names, as Cut gives it. What
    /// is typed but not yet kept, such as a draft reply, is kept first, as Cut keeps it.
    fn copy_pages(&mut self, ctx: &egui::Context) {
        let t = &mut self.tabs[self.active];
        if !t.keep_typing(ctx) {
            return;
        }
        let chosen: Vec<usize> =
            (t.ed.selection.pages()).map_or(Vec::new(), |s| s.iter().copied().collect());
        let doc = match t.pdf.extract(&chosen) {
            Ok(doc) => doc,
            Err(e) => {
                t.error = Some(format!("{e:#}"));
                return;
            }
        };
        let names = pages_named(t, &chosen);
        let (name, protected) = (t.name(), t.is_protected());
        // Done: what was held before is let go of only now, kept if this failed.
        self.let_go();
        ctx.copy_text(names.clone());
        self.gave = Some(Gave::Text(names));
        self.copied_pages = Some(CopiedPages {
            doc,
            name,
            protected,
        });
        self.status = format!(
            "Copied {}: paste to put a copy where the insertion bar is, or after the pages \
             selected, in this document or another.",
            pages_said(chosen.len())
        );
    }

    /// Copies the form fields selected in the tab in front, or cuts them (one undo step;
    /// #402): what they are made of is kept to paste in any tab, and the system's clipboard
    /// gets their names, as it gets copied pages'. What is typed but not yet kept, such as a
    /// name in the inspector, is kept first.
    fn copy_fields(&mut self, ctx: &egui::Context, cut: bool) {
        let t = &mut self.tabs[self.active];
        if !t.keep_typing(ctx) {
            return;
        }
        let Some((page, ids)) = (t.ed.selection.fields()).map(|(p, ids)| (p, ids.to_vec())) else {
            return;
        };
        let fields = match t.pdf.copy_form_fields(&ids) {
            Ok(fields) => fields,
            Err(e) => {
                t.error = Some(format!("{e:#}"));
                return;
            }
        };
        let said = match ids.len() {
            1 => "the field".to_string(),
            n => format!("{n} fields"),
        };
        if cut {
            t.ed.delete_selected();
            t.apply_actions(ctx);
            // Not deleted: the reason is said, and nothing is cut.
            if t.ed.selection.fields().is_some() {
                return;
            }
            t.notice = Some(format!("Cut {said}"));
        }
        let (tab, protected) = (t.id, t.is_protected());
        // Done: what was held before is let go of only now, kept if this was refused.
        self.let_go();
        let names = fields.names().join("\n");
        ctx.copy_text(names.clone());
        self.gave = Some(Gave::Text(names));
        self.copied_fields = Some(Held {
            what: Arc::new(fields),
            tab,
            steps: HashMap::from([((tab, page), usize::from(!cut))]),
            protected,
        });
        let them = if ids.len() == 1 { "it" } else { "them" };
        let done = if cut { "Cut" } else { "Copied" };
        self.status = format!(
            "{done} {said}: paste to put {them} on the page in view, in this document or \
             another."
        );
    }

    /// Copies the objects selected in the tab in front, or cuts them (one undo step; #240):
    /// what they are drawn with is kept to paste in any tab. The system's clipboard gets the
    /// text of lines alone, else a picture of the objects as they show, drawn on a thread
    /// ([`Loaded::PictureCopied`]): of one picture, its own pixels. What is typed but not
    /// yet kept, such as a line being edited, is kept first.
    fn copy_objects(&mut self, ctx: &egui::Context, cut: bool) {
        let t = &mut self.tabs[self.active];
        if !t.keep_typing(ctx) {
            return;
        }
        let Some((page, held)) = (t.ed.selection.objects()).map(|(p, h)| (p, h.to_vec())) else {
            return;
        };
        let ids: Vec<usize> = held.iter().map(|h| h.id).collect();
        let copied = match t.pdf.copy_objects(page, &ids) {
            Ok(c) => Arc::new(c),
            Err(e) => {
                let (title, done) = match cut {
                    true => ("Cut", "cut"),
                    false => ("Copy", "copied"),
                };
                let text = format!("Nothing was {done}: {e:#}.");
                self.show(Dialog::Message(title.into(), text));
                return;
            }
        };
        let lines = (held.iter()).all(|h| matches!(h.kind, ObjKind::Text | ObjKind::HiddenText));
        let text = lines.then(|| t.ed.selected_line_text().join("\n"));
        let said = objects_said(&held);
        if cut {
            t.ed.delete_selected();
            t.apply_actions(ctx);
            // Not deleted: the reason is said, and nothing is cut.
            if t.ed.selection.objects().is_some() {
                return;
            }
            // Undo's toast says what was done: cut, not deleted.
            t.notice = Some(format!("Cut {said}"));
        }
        let (tab, protected) = (t.id, t.is_protected());
        // Done: what was held before is let go of only now, kept if this was refused.
        self.let_go();
        self.copied_objects = Some(Held {
            what: copied.clone(),
            tab,
            steps: HashMap::from([((tab, page), usize::from(!cut))]),
            protected,
        });
        let (them, its) = match ids.len() {
            1 => ("it", "its"),
            _ => ("them", "their"),
        };
        let other = match text {
            Some(text) => {
                ctx.copy_text(text.clone());
                self.gave = Some(Gave::Text(text));
                format!("{its} text")
            }
            None => {
                self.gave = Some(Gave::Drawing);
                let (n, tx, ctx) = (self.picture_copies, self.tx.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let drawn = crate::guard(|| copied.picture()).map_err(|e| format!("{e:#}"));
                    let _ = tx.send(Loaded::PictureCopied(n, drawn));
                    ctx.request_repaint();
                });
                format!("a picture of {them}")
            }
        };
        let done = if cut { "Cut" } else { "Copied" };
        self.status = format!(
            "{done} {said}: paste to put {them} on the page in view, in this document or \
             another; other apps get {other}."
        );
    }

    /// Pastes the form fields cut or copied (#402).
    fn paste_fields(&mut self, ctx: &egui::Context) {
        self.paste_on_page(
            ctx,
            |a| &mut a.copied_fields,
            "form fields",
            EdAction::PasteFields,
        );
    }

    /// Pastes the objects cut or copied (#240).
    fn paste_objects(&mut self, ctx: &egui::Context) {
        self.paste_on_page(
            ctx,
            |a| &mut a.copied_objects,
            "objects",
            EdAction::PasteObjects,
        );
    }

    /// Pastes the form fields or objects that `held` holds, `what` they are, in the tab in
    /// front, on the page of the fields or objects selected there while it shows, else the
    /// page in view, in one step, selected and brought into view: on another page first
    /// where they were, on the page they came from 10 points right and down after Copy, and
    /// each paste on a page 10 points on from the last there. Those of a password-protected
    /// document withdraw this one's recovery copies first, as its pages do. It waits for a
    /// task changing this document (#444).
    fn paste_on_page<T>(
        &mut self,
        ctx: &egui::Context,
        held: fn(&mut Self) -> &mut Option<Held<T>>,
        what: &str,
        paste: impl FnOnce(usize, Arc<T>, (f32, f32)) -> EdAction,
    ) {
        let i = self.active;
        let waits = self.held(self.tabs[i].id);
        let t = &mut self.tabs[i];
        if waits {
            t.info = Some(PASTE_WAITS.into());
            return;
        }
        if t.organising() {
            t.info = Some(format!("To paste {what}, go back to the page view first"));
            return;
        }
        let s = &t.ed.selection;
        let on = (s.fields().map(|(p, _)| p)).or(s.objects().map(|(p, _)| p));
        // Copied, they stay selected: scrolled out of sight, their page isn't the paste's.
        let page = on.filter(|&p| t.on_screen(p)).unwrap_or(t.current);
        let (tab, revision) = (t.id, t.revision);
        let Some(c) = held(self).as_ref() else {
            return;
        };
        let step = c.steps.get(&(tab, page)).copied().unwrap_or(0);
        let by = 10.0 * step as f32;
        let protected = c.protected && c.tab != tab;
        let copies = c.what.clone();
        if protected {
            let done = format!("added the {what} of the password-protected document");
            if let Err(stop) = self.withdraw_copies(i, &done) {
                self.show(stop);
                return;
            }
        }
        let t = &mut self.tabs[i];
        t.ed.actions.push(paste(page, copies, (by, by)));
        t.apply_actions(ctx);
        if t.revision != revision {
            t.copy.protected |= protected;
            if let Some(c) = held(self).as_mut() {
                c.steps.insert((tab, page), step + 1);
            }
        }
    }

    /// Copy fields to other pages… (#402): asks, for the form fields selected in the tab in
    /// front, which pages and how: all other pages at first, and the same field on each
    /// unless separate fields were chosen last; separate only with a signature field.
    fn ask_copy_to_pages(&mut self) {
        let t = &self.tabs[self.active];
        let Some((page, ids)) = (t.ed.selection.fields()).map(|(p, ids)| (p, ids.to_vec())) else {
            return;
        };
        let signature = ids.iter().any(|&id| {
            (t.pdf.field_properties(id))
                .is_ok_and(|p| matches!(p.kind, limarepdf_core::KindProperties::Signature { .. }))
        });
        let copy = dlg::CopyFields {
            page,
            ids,
            total: t.page_count(),
            all: true,
            pages: String::new(),
            same: !self.settings.copy_fields_separate && !signature,
            signature,
            error: None,
        };
        self.dialog = Dialog::CopyFields(self.asked(), Box::new(copy));
    }

    /// Detect fields… (#234): asks which pages, all of them at first.
    fn ask_detect_fields(&mut self) {
        let t = &self.tabs[self.active];
        let detect = dlg::DetectFields {
            page: t.current,
            total: t.page_count(),
            which: dlg::DetectOn::All,
            pages: String::new(),
            error: None,
        };
        self.dialog = Dialog::DetectFields(self.asked(), Box::new(detect));
    }

    /// Detects fields on `pages` of the tab in front in the background, how many pages are
    /// done and Cancel in the status bar: the fields found made in one step, or nothing when
    /// cancelled. Scans without text among them are recognised first, in Recognise text's
    /// language, for the labels: in the same step, said in the status bar as they are read.
    /// Without that language's file nothing starts, and the OCR section shows, which says how
    /// to add it.
    fn detect_fields(&mut self, ctx: &egui::Context, pages: Vec<usize>) {
        let t = &self.tabs[self.active];
        let scans = (t.pdf.pages_to_recognise(&pages)).unwrap_or_default();
        if !scans.is_empty() && !self.ocr_ready() {
            let language = self.settings.ocr_language.name();
            let text = format!(
                "Fields weren't detected: the scans' text is recognised first, to name the \
                 fields, and {language} is read with a language file that isn't added"
            );
            self.notify(ctx, self.active, text, false);
            return;
        }
        let s = &self.settings;
        let ocr = (!scans.is_empty()).then(|| ocr_maker(s.ocr_language, s.ocr_languages_folder()));
        let done = Arc::new(AtomicUsize::new(0));
        let read = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (told, asked, repaint) = (done.clone(), stop.clone(), ctx.clone());
        let reading = read.clone();
        let (count, scan_count) = (pages.len(), scans.len());
        let before = self.jobs_made;
        self.spawn_job(ctx, DETECT_JOB, Vec::new(), move |p| {
            let stopped = || asked.load(Ordering::Relaxed);
            let recognised = match ocr {
                Some(ocr) => {
                    let ocr = ocr()?;
                    let progress = |n: usize| {
                        reading.store(n, Ordering::Relaxed);
                        repaint.request_repaint();
                    };
                    match p.ocr_pages_stoppable(&scans, &ocr, &stopped, &progress)? {
                        Some(r) => r,
                        None => return Ok((false, String::new())),
                    }
                }
                None => Vec::new(),
            };
            let progress = |n: usize| {
                told.store(n, Ordering::Relaxed);
                repaint.request_repaint();
            };
            let found = match p.detect_form_fields(&pages, &stopped, &progress)? {
                Some(found) if !stopped() => found,
                _ => return Ok((false, String::new())),
            };
            if !found.found.is_empty() {
                p.add_found_fields(&found.found)?;
            }
            let added = |r: &(usize, OcrResult)| matches!(r.1, OcrResult::Added { .. });
            Ok((
                !found.found.is_empty() || recognised.iter().any(added),
                crate::form_detect::said(&found, count, &recognised),
            ))
        });
        if self.jobs_made != before {
            let job = self.jobs_made;
            self.detecting = Some(Detecting {
                job,
                pages: count,
                done,
                scans: scan_count,
                read,
                stop,
            });
        }
    }

    /// Duplicate (#402, #240): a copy of each form field or object selected in the tab in
    /// front 10 points right of and below it, in one step, the copies selected; what was
    /// copied before stays to paste. What is typed but not yet kept is kept first.
    fn duplicate(&mut self, ctx: &egui::Context) {
        let t = &mut self.tabs[self.active];
        if !t.keep_typing(ctx) {
            return;
        }
        let by = (10.0, 10.0);
        let paste = match t.ed.selection {
            Selection::Fields { page, ref ids } => {
                let fields = t.pdf.copy_form_fields(ids);
                fields.map(|f| EdAction::PasteFields(page, Arc::new(f), by))
            }
            Selection::Objects { page, ref held, .. } => {
                let ids: Vec<usize> = held.iter().map(|h| h.id).collect();
                let objects = t.pdf.copy_objects(page, &ids);
                objects.map(|o| EdAction::PasteObjects(page, Arc::new(o), by))
            }
            // Duplicate is greyed for these.
            Selection::Annots { .. }
            | Selection::Link { .. }
            | Selection::Pages(_)
            | Selection::Words { .. }
            | Selection::None => return,
        };
        match paste {
            Ok(paste) => {
                t.ed.actions.push(paste);
                t.apply_actions(ctx);
            }
            Err(e) => {
                let text = format!("Nothing was duplicated: {e:#}.");
                self.show(Dialog::Message("Duplicate".into(), text));
            }
        }
    }

    /// Pastes the pages cut or copied into the tab in front, where pages go there
    /// ([`Tab::insert_at`]), in one step, selected (PF-48): pages cut in it move; pages cut
    /// in another tab are added, then taken out of their own, as text cut in one document
    /// and pasted in another moves; pages copied are added, each time. Their form fields
    /// join the document's, as Append PDFs joins them (#235); into a form made for Adobe
    /// Reader alone (XFA) they are asked about first. Like the band's Paste, it waits for
    /// a task changing this document, or the one they were cut from (#444).
    fn paste_pages(&mut self, ctx: &egui::Context) {
        let i = self.active;
        let cut_held = (self.tabs.iter()).any(|t| t.has_cut() && self.held(t.id));
        let waits = cut_held || self.held(self.tabs[i].id);
        let t = &mut self.tabs[i];
        if waits {
            t.info = Some(PASTE_WAITS.into());
            return;
        }
        if t.has_cut() {
            if let Some(said) = t.paste_pages(ctx) {
                t.info = Some(said.into());
            }
            return;
        }
        let (doc, name, protected, cut_from) = match self.tabs.iter().position(|t| t.has_cut()) {
            Some(s) => {
                // What is typed in their tab, not yet kept, goes with them (PB-204): it is
                // kept first, as before any command that uses the document.
                let src = &mut self.tabs[s];
                if !src.keep_typing(ctx) {
                    let (name, why) = (src.name(), src.error.clone().unwrap_or_default());
                    self.tabs[i].error = Some(format!(
                        "Nothing was pasted: what is typed in “{name}” couldn't be kept: {why}"
                    ));
                    return;
                }
                let s = &self.tabs[s];
                let pages: Vec<usize> = s.cut_pages().into_iter().collect();
                let from = CutFrom {
                    tab: s.id,
                    pages: s.cut_ids().to_vec(),
                    name: s.name(),
                    history: s.history(),
                };
                match s.pdf.extract(&pages) {
                    Ok(doc) => (doc, s.name(), s.is_protected(), Some(from)),
                    Err(e) => {
                        self.tabs[i].error = Some(format!("{e:#}"));
                        return;
                    }
                }
            }
            None => match &self.copied_pages {
                Some(c) => (c.doc.clone(), c.name.clone(), c.protected, None),
                None => return,
            },
        };
        let t = &self.tabs[i];
        let at = t.insert_at();
        let to = PagesGo::After(at.checked_sub(1).and_then(|p| t.page_id(p)));
        if doc.xfa_only() {
            self.show(xfa_pages(&name));
            return;
        }
        if t.pdf.xfa_only() && !doc.form_fields().is_empty() {
            if let Some(stop) = undrawable(&doc, &name) {
                self.show(stop);
                return;
            }
            let asked = Asked::of(t);
            self.show(Dialog::ConfirmAppendForms(Box::new(AppendForms {
                asked,
                to,
                docs: vec![doc],
                names: vec![name],
                protected,
                cut_from,
            })));
            return;
        }
        if self.add_pages(ctx, i, vec![doc], &[name], to, protected) {
            self.take_out_cut(ctx, cut_from);
        }
    }

    /// Takes pages cut in one tab out of it once they are pasted in another (PF-48), in
    /// one step there. When they are all its pages it keeps them, as a document needs at
    /// least one: the paste was a copy, and the tab in front says so; and so when they
    /// can't be taken out, with why.
    fn take_out_cut(&mut self, ctx: &egui::Context, from: Option<CutFrom>) {
        let Some(from) = from else {
            return;
        };
        let Some(s) = self.tabs.iter().position(|t| t.id == from.tab) else {
            return;
        };
        let src = &mut self.tabs[s];
        if src.cut_ids() == from.pages {
            src.take_back_cut();
        }
        let pages: Vec<usize> = (from.pages.iter())
            .filter_map(|&id| src.page_of(id))
            .collect();
        let name = src.name();
        if pages.len() == src.page_count() {
            self.tabs[self.active].info = Some(format!(
                "Pasted a copy: “{name}” keeps its pages, as a document needs at least one"
            ));
            return;
        }
        if pages.is_empty() {
            return;
        }
        if src.arrange(ctx, &[], |p| p.delete_pages(&pages)) {
            self.status = format!("Moved {} from “{name}”.", pages_said(pages.len()));
        } else {
            // Said where the pages went, not in their tab, behind.
            let why = src.error.take().unwrap_or_default();
            self.tabs[self.active].info = Some(format!(
                "Pasted a copy: the pages couldn't be taken out of “{name}”: {why}"
            ));
        }
    }

    /// Whether the tab pages were cut from is still open and unchanged since they were
    /// copied out of it to paste ([`CutFrom`]), as [`App::still`] asks of the tab they go
    /// to. If not, nothing is pasted, and a message says why.
    fn cut_still(&mut self, from: Option<&CutFrom>) -> bool {
        let Some(from) = from else {
            return true;
        };
        let found = self.tabs.iter().find(|t| t.id == from.tab);
        if found.is_some_and(|t| t.history() == from.history) {
            return true;
        }
        let what = if found.is_some() {
            "changed"
        } else {
            "was closed or reloaded"
        };
        self.dialog = Dialog::Message(
            "Nothing was done".into(),
            format!(
                "“{}”, where the pages were cut, {what} while the question was open, so \
                 nothing was pasted. Cut them again if you still want to move them.",
                from.name
            ),
        );
        false
    }

    /// Removes the kinds of hidden information `what` from the active tab, once its
    /// recovery copies are withdrawn. A removal that would be refused (it couldn't remove
    /// all of a kind) is refused first, with nothing changed and the copies kept.
    fn remove_hidden(&mut self, ctx: &egui::Context, what: &[limarepdf_core::Hidden]) {
        if let Err(e) = self.tabs[self.active].pdf.check_remove_hidden(what) {
            self.dialog = Dialog::Message("Remove hidden information".into(), format!("{e:#}"));
            return;
        }
        if let Err(stop) = self.withdraw_copies(self.active, "removed the hidden information") {
            self.dialog = stop;
            return;
        }
        let t = &mut self.tabs[self.active];
        let mut report = None;
        let ok = t.edit_removing(ctx, |p| {
            report = Some(p.remove_hidden(what)?);
            Ok(())
        });
        if let Some(r) = report.filter(|_| ok) {
            let mut text = String::from("Removed:\n");
            for (h, n) in &r.removed {
                text.push_str(&format!("• {} ({n})\n", h.label()));
            }
            for note in r.notes() {
                text.push_str(&format!("\n{note}\n"));
            }
            text.push_str("\nSave the document to keep the changes; Undo brings it all back.");
            self.dialog = Dialog::Message("Hidden information removed".into(), text);
        }
    }

    /// Applies the Password security tab `i`'s inspector describes, one undo step: by its
    /// Apply, and by saving when it wasn't pressed (#440). No recovery copy made before may
    /// outlast the password (recovery design, section 4), and none is made after it: false,
    /// with nothing applied, when a copy can't be withdrawn, which a dialog says.
    fn apply_security(&mut self, ctx: &egui::Context, i: usize) -> bool {
        let encryption = self.tabs[i].forms.sec.encryption();
        if encryption.is_some() {
            if let Err(stop) = self.withdraw_copies(i, "added the password") {
                self.dialog = stop;
                return false;
            }
        }
        let t = &mut self.tabs[i];
        t.copy.protected |= encryption.is_some();
        t.banners.retain(|b| b.kind != BannerKind::Protected);
        t.set_encryption(encryption);
        self.notify(ctx, i, "Changed password security".into(), true);
        true
    }

    /// Carry out a button pressed in the inspector's page or document section.
    fn apply_panel(&mut self, ctx: &egui::Context, apply: Apply) {
        let active = self.active;
        let n = self.tabs[active].page_count();
        match apply {
            Apply::Act(a) => self.act(ctx, a),
            Apply::Blank(after) => {
                let size = self.tabs[active].forms.blank;
                self.insert_blank(ctx, after + 1, size);
            }
            Apply::Label(joins) => self.tabs[active].keep_label(ctx, joins),
            Apply::RemoveLabels => {
                self.tabs[active].edit_setting(ctx, None, |p| p.set_label_ranges(&[]));
            }
            Apply::Props => {
                // One that can't be kept says why under the custom properties.
                self.tabs[active].keep_props(ctx);
            }
            Apply::MoreMetadata => {
                let t = &mut self.tabs[active];
                // What is being typed in Properties first, so the dialog has it.
                if t.keep_forms(ctx) {
                    let edit = crate::more_metadata::MetaEdit::new(t.pdf.metadata());
                    self.dialog = Dialog::MoreMetadata(Asked::of(t), Box::new(edit));
                }
            }
            Apply::ViewPrefs(joins) => self.tabs[active].keep_view(ctx, joins),
            Apply::Security => {
                if self.apply_security(ctx, active) {
                    self.status = "Security settings apply when you save.".into();
                }
            }
            Apply::Crop(joins) => {
                let t = &mut self.tabs[active];
                let s = &t.forms.crop;
                match parse_page_range(&s.pages, n) {
                    Ok(idx) => {
                        let m = s.margins;
                        t.crop(ctx, &idx, m, joins);
                    }
                    Err(e) => t.error = Some(e.to_string()),
                }
            }
            Apply::TrimMargins => match parse_page_range(&self.tabs[active].forms.crop.pages, n) {
                Ok(idx) => self.spawn_job(ctx, TRIM_JOB, Vec::new(), move |p| {
                    Ok(trim_summary(&p.trim_white_margins(&idx)?))
                }),
                Err(e) => self.tabs[active].error = Some(e.to_string()),
            },
            Apply::Resize => {
                let f = &self.tabs[active].forms.resize;
                let r = f.resize();
                // Named as the inspector names a page's paper.
                let paper = inspector::paper(r.paper, crate::units::get(ctx));
                match parse_page_range(&f.pages, n) {
                    Ok(idx) => self.spawn_job(ctx, RESIZE_JOB, Vec::new(), move |p| {
                        let done = p.resize_pages(&idx, &r)?;
                        Ok(resize_summary(&done, idx.len(), &paper))
                    }),
                    Err(e) => self.tabs[active].error = Some(e.to_string()),
                }
            }
            Apply::Stamp { kind, update } => {
                self.tabs[active].stamp_from_form(ctx, kind, update);
            }
            Apply::Ocr => {
                let f = &self.tabs[active].forms;
                let again = f.ocr_again;
                let s = &self.settings;
                let ocr = ocr_maker(s.ocr_language, s.ocr_languages_folder());
                match parse_page_range(&f.ocr, n) {
                    Ok(idx) => self.spawn_job(ctx, OCR_JOB, Vec::new(), move |p| {
                        let ocr = ocr()?;
                        let done = match again {
                            true => p.ocr_pages_again(&idx, &ocr)?,
                            false => p.ocr_pages(&idx, &ocr)?,
                        };
                        Ok(ocr_summary(&done))
                    }),
                    Err(e) => self.tabs[active].error = Some(e.to_string()),
                }
            }
            Apply::OcrToText => match parse_page_range(&self.tabs[active].forms.ocr, n) {
                Ok(idx) => self.make_editable(ctx, idx),
                Err(e) => self.tabs[active].error = Some(e.to_string()),
            },
            Apply::RemoveOcr => match parse_page_range(&self.tabs[active].forms.ocr, n) {
                Ok(idx) => self.spawn_job(ctx, OCR_REMOVE_JOB, Vec::new(), move |p| {
                    Ok(removal_summary(&p.remove_recognised_text(&idx)?))
                }),
                Err(e) => self.tabs[active].error = Some(e.to_string()),
            },
            // For every document, and remembered between runs.
            Apply::OcrLanguage(l) => {
                self.settings.ocr_language = l;
                self.settings.save();
            }
            Apply::OcrFonts(fonts) => {
                self.settings.ocr_fonts = fonts;
                self.settings.save();
            }
            Apply::AddOcrLanguage => {
                if let Some(file) = Self::pick_ocr_language() {
                    self.add_ocr_language(ctx, &file);
                }
            }
            Apply::RemoveOcrLanguage => self.remove_ocr_language(ctx),
            Apply::Scans => {
                let f = &self.tabs[active].forms;
                let opts = f.scan;
                match parse_page_range(&f.scan_pages, n) {
                    Ok(idx) => {
                        self.spawn_job(ctx, "Optimise scanned pages", Vec::new(), move |p| {
                            Ok(scan_summary(&p.optimize_scans(&idx, &opts)?))
                        })
                    }
                    Err(e) => self.tabs[active].error = Some(e.to_string()),
                }
            }
            Apply::Export => {
                let t = &mut self.tabs[active];
                let s = &t.forms.export;
                let (format, dpi) = (s.format(), s.dpi);
                let pages = match parse_page_range(&s.pages, n) {
                    Ok(p) => p,
                    Err(e) => {
                        t.error = Some(e.to_string());
                        return;
                    }
                };
                let stem = t.stem("page");
                let d = Self::chooser_for(Some(&*t), self.settings.folder.as_deref());
                let Some(dir) = Self::pick_folder(d.set_title("Choose a folder for the images"))
                else {
                    return;
                };
                let e = ImageExport {
                    stem,
                    format,
                    dpi,
                    pages,
                    dir,
                };
                let files = Self::image_files(&e);
                // Before asking to replace files, which can't be written anyway.
                let tab = self.tabs[active].id;
                if let Some((title, why)) = self.conflicts(&files, tab, false) {
                    self.dialog = Dialog::Message(title.into(), why);
                    return;
                }
                match limarepdf_core::existing(&files).len() {
                    0 => self.start_export(ctx, e),
                    n => {
                        let asked = Asked::of(&self.tabs[active]);
                        self.dialog = Dialog::ConfirmReplace(asked, Replacing::Images(e), n);
                    }
                }
            }
            Apply::Split => {
                let f = &self.tabs[active].forms;
                let by = if f.split_at_marks {
                    SplitBy::Bookmarks(f.split_level.max(1))
                } else {
                    SplitBy::Every(f.split.max(1))
                };
                let t = &self.tabs[active];
                let d = Self::chooser_for(Some(t), self.settings.folder.as_deref());
                let Some(dir) = Self::pick_folder(d.set_title("Choose output folder")) else {
                    return;
                };
                let stem = self.tabs[active].stem("part");
                self.split_into(ctx, SplitFiles { by, dir, stem });
            }
        }
    }

    /// Split the document in front into files, asking first when any of them would replace
    /// a file, so that nothing is replaced unasked and nothing is written on Cancel. None
    /// may be a file open in a tab or being written (PB-86).
    fn split_into(&mut self, ctx: &egui::Context, s: SplitFiles) {
        let files = match self.split_names(&s) {
            Ok(files) => files,
            Err(e) => {
                self.dialog = Dialog::Message(SPLIT_JOB.into(), format!("{e:#}"));
                return;
            }
        };
        let t = &self.tabs[self.active];
        if let Some((title, why)) = self.conflicts(&files, t.id, false) {
            self.dialog = Dialog::Message(title.into(), why);
            return;
        }
        match limarepdf_core::existing(&files).len() {
            0 => self.start_split(ctx, s),
            n => self.dialog = Dialog::ConfirmReplace(Asked::of(t), Replacing::Split(s), n),
        }
    }

    /// The files splitting the document in front as `s` says writes.
    fn split_names(&self, s: &SplitFiles) -> limarepdf_core::Result<Vec<PathBuf>> {
        let name = |n, title: Option<&str>| s.dir.join(part_file_name(&s.stem, n, title));
        self.tabs[self.active].pdf.split_files(s.by, name)
    }

    /// Write the split's files on a background thread; the document is not changed.
    fn start_split(&mut self, ctx: &egui::Context, s: SplitFiles) {
        // Named as when asked; a failure here is the job's to say.
        let files = self.split_names(&s).unwrap_or_default();
        self.spawn_job(ctx, SPLIT_JOB, files, move |p| {
            let name = |n, title: Option<&str>| s.dir.join(part_file_name(&s.stem, n, title));
            match p.split(s.by, name) {
                Ok(n) => Ok((false, format!("Wrote {n} files to {}.", s.dir.display()))),
                Err(e) if not_confirmed(&e) => Ok((
                    false,
                    format!(
                        "Wrote the files to {}, but your system couldn't confirm they \
                         are safely on disk. If the computer lost power just now, \
                         split the document again.",
                        s.dir.display()
                    ),
                )),
                Err(e) => Err(e),
            }
        });
    }

    /// What a question about the tab in front is tied to.
    fn asked(&self) -> Asked {
        Asked::of(&self.tabs[self.active])
    }

    /// Whether the tab a question was asked about is still open and unchanged. If it is,
    /// it comes to the front for the answer to act on; if not, nothing is done, and a
    /// message says why.
    fn still(&mut self, a: &Asked) -> bool {
        let found = self.tabs.iter().position(|t| t.id == a.tab);
        if let Some(i) = found.filter(|&i| self.tabs[i].state() == *a.state) {
            self.active = i;
            return true;
        }
        let what = if found.is_some() {
            "changed"
        } else {
            "was closed"
        };
        self.dialog = Dialog::Message(
            "Nothing was done".into(),
            format!(
                "The document {what} while the question was open, so nothing was done. \
                 Choose the command again if you still want it."
            ),
        );
        false
    }

    /// Quit, asking first when there is unsaved work; saves being written, jobs writing
    /// files or printing, and signing end first, and jobs that only change a document are
    /// asked about (PB-88).
    fn quit(&mut self, ctx: &egui::Context) {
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
    fn quit_asking(&mut self, ctx: &egui::Context) {
        if let Some(q) = self.quit_question() {
            self.dialog = q;
        } else {
            self.quit_ok = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Whether quitting waits: for a save being written, a job writing files or printing,
    /// signing (PB-88), or long-term validation being added (#252).
    fn quit_waits(&self) -> bool {
        !self.saves.is_empty()
            || self.jobs.iter().any(|j| j.writes)
            || self.sign_window.as_ref().is_some_and(SignWindow::busy)
            || self.validating()
    }

    /// Long-term validation is being added or saved (#252).
    fn validating(&self) -> bool {
        (self.validation_window.as_ref()).is_some_and(ValidationWindow::busy)
    }

    /// Quitting asked for again: the jobs Quit now was chosen for are asked about again.
    fn ask_stopping_again(&mut self) {
        for j in &mut self.jobs {
            j.stop_ok = false;
        }
    }

    /// The question quitting asks while jobs that only change a document run (PB-88),
    /// about those not yet agreed to stop; `asked`: the unsaved documents were asked about
    /// already.
    fn stop_question(&self, asked: bool) -> Option<Dialog> {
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

    /// The status bar's sign of the tasks running in the background, shown with a spinner
    /// beside what else it says until they end (#458): a job by its title, Replace all's
    /// preparation, the files read for Append PDFs or Insert PDF pages. Detect fields says
    /// how far it has come instead, and quitting what it waits for.
    fn task_sign(&self) -> Option<String> {
        let jobs = self.jobs.iter().filter(|j| j.title != DETECT_JOB);
        let mut running: Vec<String> = (jobs.map(|j| j.title).chain(self.appending))
            .map(|title| match title {
                REPLACE_ALL => "Preparing the replacements…".into(),
                title => format!("{title}…"),
            })
            .collect();
        match running.len() {
            0 | 1 => running.pop(),
            n => Some(format!("{n} tasks running…")),
        }
    }

    /// The status bar's text while quitting waits for jobs or signing; a save being
    /// written says its own (PB-88).
    fn quit_sign(&self) -> Option<String> {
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
    fn close_asking(&mut self, i: usize) {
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
    fn quit_question(&self) -> Option<Dialog> {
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
    fn go_on_quitting(&mut self) -> VecDeque<u64> {
        self.waiting.retain(|d| !d.saving());
        match self.closing.take() {
            Some(Closing::Quit { rest, .. }) => rest,
            _ => VecDeque::new(),
        }
    }

    /// Goes on closing a tab or quitting once no question is open (see [`Closing`]): the
    /// saved tab closes, the next document is asked about, or the app quits. A document
    /// still unsaved stops it.
    fn close_step(&mut self, ctx: &egui::Context) {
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
    fn close_tab(&mut self, i: usize) {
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

    fn dialogs(&mut self, ctx: &egui::Context) {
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

    /// The colours pages are drawn in on screen now.
    fn colours(&self, ctx: &egui::Context) -> Colours {
        Colours {
            mode: self
                .settings
                .page_look
                .mode(ctx.theme() == egui::Theme::Dark),
            pictures_too: self.settings.pictures_too,
        }
    }

    /// The state the commands' conditions are checked against.
    /// After a switch of interface (ENH-45): the keyboard a control gave up, as the other
    /// interface doesn't draw it, goes back to the typing open on the page, else to the
    /// interface's switch `switch`. A control both draw keeps it.
    fn hand_on_keyboard(&mut self, ctx: &egui::Context, switch: Option<egui::Id>) {
        if self.refocus == 0 {
            return;
        }
        self.refocus -= 1;
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        self.refocus = 0;
        match self.tabs.get(self.active).and_then(|t| t.ed.typing_id()) {
            Some(id) => page_text::give_back(ctx, id),
            None => {
                if let Some(id) = switch {
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            }
        }
    }

    fn state(&self, ctx: &egui::Context) -> Ctx {
        let mut c = Ctx {
            docs: self.tabs.len(),
            busy: self.busy
                || self.sign_window.as_ref().is_some_and(SignWindow::busy)
                || self.validating(),
            gathering: self.gathering.is_some(),
            saving: self
                .tabs
                .get(self.active)
                .is_some_and(|t| self.saving(t.id)),
            side: self.side.shown(),
            inspector: self.inspector.shown(),
            docked: self.settings.controls_docked,
            theme: ctx.options(|o| o.theme_preference),
            page_look: self.settings.page_look,
            pictures_too: self.settings.pictures_too,
            recovery: self.settings.recovery,
            page_labels: self.settings.page_labels,
            planned: self.settings.show_planned,
            compact: self.settings.compact_commands,
            minimal: self.settings.minimal,
            snap: self.settings.snap,
            units: self.units(),
            rulers: self.settings.rulers,
            grid: self.settings.grid,
            snap_grid: self.settings.snap_grid,
            grid_lines: self.grid(),
            guides: self.settings.guides,
            spelling: self.settings.spelling,
            ocr_language: self.settings.ocr_language,
            ocr_ready: self.ocr_readable.contains(&self.settings.ocr_language),
            ocr_fonts: self.settings.ocr_fonts,
            accent: self.settings.accent,
            layout: self.settings.layout,
            cover: self.settings.cover,
            highlight: self.settings.highlight,
            line: self.settings.line,
            ..Default::default()
        };
        if let Some(t) = self.tabs.get(self.active) {
            t.fill_ctx(&mut c);
            c.held = self.held(t.id);
            // Pages cut in another tab, or copied, are pasted here too (PF-48).
            c.cut = self.pages_to_paste();
            // In a text box with the keyboard, Undo and Redo are its typing's, as the keys;
            // on a paragraph's frame's handle, the paragraph's; in Replace with just after a
            // replacement, the document's (#447).
            let focused = ctx.memory(|m| m.focused());
            let replaced = t.replaced_in_box(ctx);
            let in_box = (ctx.text_edit_focused() || t.ed.edge_held(ctx)) && !replaced;
            if let Some(id) = focused.filter(|_| in_box) {
                let history = t.ed.typing_history(id);
                if let Some((undo, redo)) = history.or_else(|| page_text::box_history(ctx, id)) {
                    c.can_undo = undo;
                    c.can_redo = redo;
                }
            }
            c.can_undo |= replaced && t.replacement_waits();
        }
        c
    }

    /// The command palette (Ctrl+Shift+P): type to filter the commands, Up and Down to move,
    /// Enter or a click to run, Esc or a click outside to close.
    fn palette_ui(&mut self, ctx: &egui::Context, c: &Ctx, acts: &mut Vec<Act>) {
        let Some(p) = self.palette.as_mut() else {
            return;
        };
        let items = actions::palette_matches(&p.query);
        let (up, down, enter) = ctx.input_mut(|i| {
            let none = egui::Modifiers::NONE;
            (
                i.consume_key(none, Key::ArrowUp),
                i.consume_key(none, Key::ArrowDown),
                i.consume_key(none, Key::Enter),
            )
        });
        let last = items.len().saturating_sub(1);
        if up {
            p.row = p.row.saturating_sub(1);
        }
        if down {
            p.row = (p.row + 1).min(last);
        }
        p.row = p.row.min(last);
        let mut run = None;
        // In the dialogs' look, as a launcher: no title or buttons (option A of the mockup).
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(16);
        let width = (ctx.content_rect().width() - 32.0).clamp(240.0, 480.0);
        let modal = egui::Modal::new(egui::Id::unique("palette"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width);
                theme::dialog_style(ui.style_mut());
                let field = theme::field(
                    egui::TextEdit::singleline(&mut p.query)
                        .hint_text("Type a command")
                        .desired_width(f32::INFINITY),
                )
                .margin(egui::Margin {
                    left: 36,
                    right: 12,
                    top: 0,
                    bottom: 0,
                });
                let r = ui.add(field);
                // The search icon, inside the field before the text.
                let at = r.rect.left_center() + egui::vec2(12.0, 0.0);
                let weak = ui.visuals().weak_text_color();
                let font = egui::FontId::new(16.0, theme::icons());
                let glass = icon::MAGNIFYING_GLASS;
                ui.painter()
                    .text(at, egui::Align2::LEFT_CENTER, glass, font, weak);
                dlg::set_name(&r, "Command");
                r.request_focus();
                if r.changed() {
                    p.row = 0;
                }
                ui.add_space(12.0);
                ui.add(egui::Separator::default().spacing(0.0));
                ui.add_space(8.0);
                let columns = palette_columns(ui, &items);
                let list = egui::ScrollArea::vertical().max_height(360.0);
                list.show(ui, |ui| {
                    if items.is_empty() {
                        ui.weak("No matching command.");
                    }
                    for (n, a) in items.iter().enumerate() {
                        let on = n == p.row;
                        let r = palette_row(ui, a, on, (a.enabled)(c), columns);
                        if on && (up || down) {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() {
                            run = Some(a.act);
                        }
                    }
                });
            });
        if enter {
            if let Some(a) = items.get(p.row).filter(|a| (a.enabled)(c)) {
                run = Some(a.act);
            }
        }
        if run.is_some() || modal.should_close() {
            self.palette = None;
        }
        acts.extend(run);
    }

    /// Keyboard shortcuts, from the registry. Ctrl/Cmd shortcuts work anywhere and are
    /// consumed. Plain keys (Delete, arrows, Esc, PageUp…), Ctrl+A and Ctrl+C act only
    /// when no text field has focus, so they never take over typing, and are not
    /// consumed, as before (Esc also closes menus). Nothing runs while the palette is
    /// open; it handles its own keys.
    fn shortcuts(&mut self, ctx: &egui::Context) {
        // Ctrl+U is Underline, as in word processors; in a box without text styles (a
        // comment's text, a form field, Search, a dialog's field) it does nothing, as in
        // their plain fields, rather than egui's own "delete to the start of the line"
        // (PB-77). The boxes with styles take it themselves (`page_text::take_typing`).
        let styles = (self.tabs.get(self.active)).is_some_and(|t| t.ed.styles_focused(ctx));
        if ctx.text_edit_focused() && !styles {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::U));
        }
        // A dialog handles its own keys.
        if self.palette.is_some() || dlg::any_open(ctx) {
            return;
        }
        // Esc closes the inspector's pop-out first, keeping what was changed in it, and
        // the keyboard goes back to the button that opened it.
        if self.popout && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.popout = false;
            if let Some(id) = ctx.data(|d| d.get_temp(egui::Id::unique(POPOUT_OPENER))) {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            return;
        }
        // Esc with a list, menu or colour picker open only closes it (a note being typed
        // stays open while its colour is picked); Esc leaving a box for typing on the page
        // only goes back to it.
        let picking = egui::Popup::is_any_open(ctx);
        let back = self.esc_to_typing;
        // Organise's grid and the thumbnails take their keys first (the arrows, Home and
        // End, Page Up and Down, Space and Enter); with them holding the keyboard, the
        // commands' plain keys (Delete, Esc, Alt+Shift and an arrow) work as with nothing.
        let lists = self
            .tabs
            .get(self.active)
            .is_some_and(|t| t.holds_keys(ctx));
        if !picking {
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.list_keys(ctx);
            }
        }
        let c = self.state(ctx);
        // Undo and Redo in a text box take back and redo the typing there, and nothing
        // else, even with nothing left to undo there (form fields, comments and the
        // inspector's boxes too); Undo takes back the whole edit once it is kept. A
        // paragraph's frame's handle with the keyboard is part of its typing, so they are
        // the paragraph's there too. With a button holding the keyboard, they are the
        // document's.
        let typing = ctx.egui_wants_keyboard_input() && !lists;
        let on_edge = (self.tabs.get(self.active)).is_some_and(|t| t.ed.edge_held(ctx));
        // But in Replace with just after a replacement, where they are the document's (#447).
        let replaced = (self.tabs.get(self.active)).is_some_and(|t| t.replaced_in_box(ctx));
        let in_text = (ctx.text_edit_focused() || on_edge) && !replaced;
        // Backspace with a polygon's corners being placed takes back the last (#243).
        let corners = (self.tabs.get(self.active)).is_some_and(|t| t.ed.placing_corners());
        let mut acts = Vec::new();
        // Plain keys a command took with Shift (Shift+Home extending the words selected):
        // with Shift, they aren't the command without it too (First page).
        let mut shifted = Vec::new();
        // A press that is a command's key with Shift (Ctrl+Shift+Z, Redo's) isn't the same
        // key's without Shift (Ctrl+Z, Undo's), even with that command greyed: egui takes a
        // key whatever extra Shift is held (#442).
        let with_shift: Vec<egui::KeyboardShortcut> = (actions::shortcuts().into_iter())
            .map(|(_, k)| k)
            .filter(|k| k.modifiers.shift)
            .collect();
        ctx.input_mut(|i| {
            for (a, k) in actions::shortcuts() {
                // Commands for what is selected on the page, which a text box with the
                // keyboard takes for its own text.
                let page_only = matches!(
                    a.act,
                    Act::Copy
                        | Act::Cut
                        | Act::SelectAllText
                        | Act::SelectAllObjects
                        | Act::Bold
                        | Act::Italic
                        | Act::Underline
                        | Act::Strikethrough
                );
                let global = (k.modifiers.command || k.modifiers.ctrl) && !page_only;
                let in_box = in_text && matches!(a.act, Act::Undo | Act::Redo);
                let closes = (picking || back) && a.act == Act::Escape;
                // F6 leaves a text box too (in a form, Tab stays among the fields), but
                // not an open list or menu, which Esc closes first; F3 goes to the next match
                // from one, as from Search results' fields.
                let region = matches!(a.act, Act::NextRegion | Act::PrevRegion);
                // Alt+Shift with the arrows moves pages: Alt with them turns objects (#238),
                // without Shift.
                let exact = region || matches!(a.act, Act::Turn(_));
                // F7 opens Spelling from text being typed too, as in Word.
                let find = matches!(a.act, Act::FindNext | Act::FindPrevious | Act::Spelling);
                let skip = if region || find {
                    picking
                } else {
                    typing && !global
                };
                let corner = corners && k.logical_key == Key::Backspace && !k.modifiers.any();
                // Ctrl+V arrives as a paste, which App::type_over takes.
                if skip || in_box || closes || corner || a.act == Act::Paste || !(a.enabled)(&c) {
                    continue;
                }
                let hit = if a.act == Act::Copy {
                    // Ctrl+C arrives as a Copy event, not as a key press; Ctrl+X as a Cut.
                    i.events.iter().any(|e| matches!(e, egui::Event::Copy))
                } else if a.act == Act::Cut {
                    i.events.iter().any(|e| matches!(e, egui::Event::Cut))
                } else if global {
                    let theirs = |m: &egui::Modifiers, key: &Key| {
                        !k.modifiers.shift
                            && m.shift
                            && (with_shift.iter())
                                .any(|s| s.logical_key == *key && m.matches_logically(s.modifiers))
                    };
                    let before = i.events.len();
                    i.events.retain(|e| {
                        !matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. }
                            if *key == k.logical_key && modifiers.matches_logically(k.modifiers)
                                && !theirs(modifiers, key))
                    });
                    i.events.len() < before
                } else {
                    // The key's own modifiers, not those held at the end of the frame: a
                    // quick Ctrl+A can arrive with Ctrl already let go. Shift tells F6's
                    // two directions apart; Alt with Shift moves pages, so Alt is never
                    // extra.
                    let shadowed = !k.modifiers.shift && shifted.contains(&k.logical_key);
                    i.events.iter().any(|e| {
                        matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. }
                            if *key == k.logical_key && modifiers.matches_logically(k.modifiers)
                                && modifiers.alt == k.modifiers.alt
                                && (!exact || modifiers.shift == k.modifiers.shift)
                                && !(shadowed && modifiers.shift))
                    })
                };
                if hit {
                    if k.modifiers.shift && !global {
                        shifted.push(k.logical_key);
                    }
                    acts.push(a.act);
                }
            }
        });
        for a in acts {
            self.run_command(ctx, actions::name(a), |app, ctx| app.act(ctx, a));
        }
    }

    /// Text typed or pasted with no text box having the keyboard goes over the words
    /// selected in the tab in front, as a word processor types over a selection, or into a
    /// line just opened on its page ([`crate::editor::Editor::type_over`]).
    ///
    /// A picture pasted from the system's clipboard with nothing being typed goes on the page
    /// in view ([`Tab::paste_picture`], NEW-09's stage 3).
    ///
    /// What the system pastes that LimarePDF gave it with the pages, form fields or objects
    /// it holds pastes those; anything else was copied since and wins, and they are let go
    /// of (#240's Q3).
    fn type_over(&mut self, ctx: &egui::Context) {
        if self.palette.is_some() || dlg::any_open(ctx) {
            return;
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::PasteImage(image) => Some(image.clone()),
                _ => None,
            })
        });
        // Paste asked the system for its clipboard and nothing came in the wait.
        let pasted = image.is_some()
            || ctx.input(|i| (i.events.iter()).any(|e| matches!(e, egui::Event::Paste(_))));
        let now = ctx.input(|i| i.time);
        let asked = (self.paste_asked).take_if(|&mut at| pasted || now - at >= PASTE_WAIT);
        if let Some(at) = self.paste_asked {
            let left = (PASTE_WAIT - (now - at)).max(0.0);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        // What comes later still is pasted all the same: the word that nothing came goes.
        let here = self.tabs.get(self.active).map(|t| t.id);
        if pasted {
            (self.toasts).retain(|x| !(Some(x.tab) == here && x.text == NOTHING_TO_PASTE));
        }
        let waits = (self.tabs.get(self.active)).is_some_and(|t| self.held(t.id));
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        if image.is_some() && t.ed.typing_id().is_some() {
            t.info = Some(
                "A picture can't go into text being typed: press Esc to finish typing, then \
                 paste"
                    .into(),
            );
            return;
        }
        if ctx.egui_wants_keyboard_input() && !t.holds_keys(ctx) {
            return;
        }
        // What was copied last wins (#240's Q3): something else than LimarePDF gave the
        // system's clipboard with the pages, fields or objects it holds was copied since, in
        // another app or in a box being typed in, and they are let go of.
        let text = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(text) => Some(text.clone()),
                _ => None,
            })
        });
        if pasted && !self.gave_it(image.as_deref(), text.as_deref()) {
            self.let_go();
        }
        let held = self.pages_to_paste();
        let fields_held = self.copied_fields.is_some();
        let objects_held = self.copied_objects.is_some();
        let t = &mut self.tabs[self.active];
        if let Some(image) = image {
            if objects_held {
                // Their picture: the objects themselves are pasted.
                self.paste_objects(ctx);
            } else if t.organising() {
                t.info = Some("To paste the picture, go back to the page view first".into());
            } else if waits {
                t.info = Some(PASTE_WAITS.into());
            } else if t.paste_picture(ctx, &image) {
                self.status = "Pasted the picture.".into();
            }
            return;
        }
        // An input method's too: with words selected it is on ([`Editor::type_over`]).
        let typed: Vec<egui::Event> = ctx.input(|i| {
            (i.events.iter())
                .filter(|e| {
                    matches!(
                        e,
                        egui::Event::Text(_)
                            | egui::Event::Paste(_)
                            | egui::Event::Ime(
                                egui::ImeEvent::Preedit { .. } | egui::ImeEvent::Commit(_)
                            )
                    )
                })
                .cloned()
                .collect()
        });
        let paste = typed.iter().any(|e| matches!(e, egui::Event::Paste(_)));
        // Pages cut or copied, in this tab or another, go where pages are selected, or in
        // Organise where the bar is; with nothing selected or typed, after the current page,
        // as the band's Paste puts them.
        let none = matches!(t.ed.selection, Selection::None) && t.ed.typing_id().is_none();
        let pages = t.organising() || t.ed.selection.pages().is_some() || none;
        // Form fields (#402) and objects (#240) cut or copied go on the page, unless words
        // take the paste.
        let on_page = t.ed.typing_id().is_none() && t.ed.selection.words().is_none();
        let goes = (pages && held) || ((fields_held || objects_held) && on_page);
        // Paste asked the system for its clipboard and nothing came in the wait: what
        // LimarePDF holds is pasted all the same.
        let nothing = asked.is_some() && !pasted;
        if nothing && !goes {
            t.info = Some(NOTHING_TO_PASTE.into());
        }
        if (paste || nothing) && goes {
            if objects_held {
                self.paste_objects(ctx);
            } else if fields_held {
                self.paste_fields(ctx);
            } else {
                self.paste_pages(ctx);
            }
        } else if !typed.is_empty() && t.ed.type_over(ctx, &t.pdf, typed) {
            ctx.request_repaint();
        } else if paste && t.organising() {
            t.info = Some(
                "To move or copy pages, cut or copy them, then paste them where they go".into(),
            );
        } else if paste && t.ed.typing_id().is_none() {
            // Nowhere to paste: where to click.
            t.info = Some(
                "To paste, click in text being typed, or choose Add text and click where the \
                 text goes"
                    .into(),
            );
        }
    }
}

/// Why the pages of `d` (from `name`) can't be added to a form made for Adobe Reader alone
/// (XFA), where their form fields are drawn onto them: an answer LimarePDF can't draw would
/// be lost, so nothing is added. Elsewhere the fields join the document's (#235).
fn undrawable(d: &Pdf, name: &str) -> Option<Dialog> {
    let lost = d.undrawable_fields();
    if lost.is_empty() {
        return None;
    }
    let (what, them) = match lost.len() {
        1 => ("the answer of the field", "it"),
        _ => ("the answers of these fields:", "them"),
    };
    Some(Dialog::Message(
        "Pages not added".into(),
        format!(
            "LimarePDF can't draw {what} {} in “{name}”, so adding its pages would lose \
             {them}. Nothing was added.",
            limarepdf_core::quoted_list(&lost)
        ),
    ))
}

/// Why the pages of `name`, a form made for Adobe Reader alone (XFA), aren't added: they
/// hold only a notice in place of the form (#235).
fn xfa_pages(name: &str) -> Dialog {
    Dialog::Message(
        "Pages not added".into(),
        format!(
            "“{name}” is a form made for Adobe Reader (an XFA form): its pages hold only a \
             notice, such as “Please wait...”, in place of the form, so nothing was added."
        ),
    )
}

/// What joining the form fields of the files `names` to a document's changed (#235), for
/// the message after adding their pages: the fields renamed, as the document had fields of
/// the same names, and the signed signatures drawn onto their pages. `None` when nothing.
fn joined_said(names: &[String], joined: &[limarepdf_core::FormJoined]) -> Option<String> {
    const SHOWN: usize = 12;
    let mut said = Vec::new();
    for (name, j) in names.iter().zip(joined) {
        if !j.renamed.is_empty() {
            let mut text = format!(
                "Form fields of “{name}” were renamed, as the document already has fields of \
                 the same names:"
            );
            for (old, new) in j.renamed.iter().take(SHOWN) {
                text += &format!("\n• “{old}” is now “{new}”");
            }
            if j.renamed.len() > SHOWN {
                text += &format!("\n• and {} more", j.renamed.len() - SHOWN);
            }
            said.push(text);
        }
        if !j.signatures_drawn.is_empty() {
            said.push(format!(
                "The signed signature fields of “{name}” ({}) were drawn onto its pages, as a \
                 signature covers only the file it was made in.",
                limarepdf_core::quoted_list(&j.signatures_drawn)
            ));
        }
    }
    (!said.is_empty()).then(|| said.join("\n\n") + "\n\nUndo takes the added pages back.")
}

/// What the system's clipboard gets for pages cut or copied: their names, so that the
/// paste keys work wherever the clipboard was empty.
fn pages_named(t: &Tab, pages: &[usize]) -> String {
    let names: Vec<String> = pages.iter().map(|&p| t.page_name(p)).collect();
    format!("Pages {} of {}", names.join(", "), t.name())
}

/// "1 page", "3 pages".
fn pages_said(n: usize) -> String {
    match n {
        1 => "1 page".into(),
        n => format!("{n} pages"),
    }
}

/// Objects `held`, said as they are: "the line", "3 pictures", "2 objects" of several kinds.
fn objects_said(held: &[crate::selection::Selected]) -> String {
    let text = |k: ObjKind| matches!(k, ObjKind::Text | ObjKind::HiddenText);
    let all = |f: &dyn Fn(ObjKind) -> bool| held.iter().all(|h| f(h.kind));
    let (one, many) = if all(&text) {
        ("line", "lines")
    } else if all(&|k| k == ObjKind::Image) {
        ("picture", "pictures")
    } else if all(&|k| k == ObjKind::Path) {
        ("shape", "shapes")
    } else {
        ("object", "objects")
    };
    match held.len() {
        1 => format!("the {one}"),
        n => format!("{n} {many}"),
    }
}

/// A thin upright line between groups of buttons in a row.
fn divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(11.0, 20.0), egui::Sense::hover());
    let stroke = egui::Stroke::new(1.0, theme::border(ui.visuals().dark_mode));
    ui.painter().vline(rect.center().x, rect.y_range(), stroke);
}

/// The most a document tab takes; a longer name is cut short with "…".
const TAB_MOST: f32 = 240.0;
/// The least a document tab shrinks to as more open, before the tabs scroll instead: room
/// for its icon, about ten characters of its name and its close button.
const TAB_LEAST: f32 = 160.0;
/// The least room a tab's name keeps beside the word "Unsaved", about ten characters; a tab
/// with less shows a dot for the word.
const NAME_LEAST: f32 = 70.0;
/// A document tab's height, and the room between two tabs.
const TAB_HEIGHT: f32 = 34.0;
const TAB_GAP: f32 = 6.0;
/// A document tab's margins at its left and right, the room between its parts, and its close
/// button's size.
const TAB_LEFT: f32 = 12.0;
const TAB_RIGHT: f32 = 6.0;
const TAB_SPACE: f32 = 8.0;
const TAB_CLOSE: f32 = 22.0;
/// The size of each of the arrows and the documents button at the tab strip's right.
const STRIP_BUTTON: f32 = 26.0;
/// An arrow held down steps the tabs again after this many seconds, then every
/// [`HOLD_EVERY`], as a scroll bar's arrows do.
const HOLD_FIRST: f64 = 0.4;
const HOLD_EVERY: f64 = 0.12;
/// The most a name takes in the menu of open documents.
const MENU_NAME_MOST: f32 = 360.0;

/// The parts every document tab has, laid out once a frame: its icon, the word "Unsaved" and
/// the dot standing for it on a tab too narrow for the word, and the names' font.
struct TabParts {
    icon: Arc<egui::Galley>,
    unsaved: Arc<egui::Galley>,
    dot: Arc<egui::Galley>,
    font: egui::FontId,
}

impl TabParts {
    fn new(ui: &egui::Ui) -> Self {
        let lay = |text: &str, font| {
            let p = ui.painter();
            p.layout_no_wrap(text.into(), font, egui::Color32::PLACEHOLDER)
        };
        Self {
            icon: lay(icon::FILE_TEXT, egui::FontId::new(16.0, theme::icons())),
            unsaved: lay("Unsaved", egui::FontId::proportional(11.0)),
            dot: lay(icon::CIRCLE, egui::FontId::new(8.0, theme::icons_fill())),
            font: egui::TextStyle::Button.resolve(ui.style()),
        }
    }

    /// What a tab takes besides its name and its unsaved mark.
    fn fixed(&self) -> f32 {
        TAB_LEFT + self.icon.size().x + TAB_SPACE + TAB_SPACE + TAB_CLOSE + TAB_RIGHT
    }

    /// The room the word "Unsaved" takes after a name, and the dot standing for it.
    fn word(&self) -> f32 {
        TAB_SPACE + self.unsaved.size().x
    }

    fn dot(&self) -> f32 {
        TAB_GAP + self.dot.size().x
    }

    /// The width of a tab showing all of `name`, up to [`TAB_MOST`].
    fn own_width(&self, ui: &egui::Ui, name: &str, dirty: bool) -> f32 {
        let mark = if dirty { self.word() } else { 0.0 };
        let name = text_width(ui, name, &self.font);
        (self.fixed() + name + mark).ceil().min(TAB_MOST)
    }
}

/// The width of `text` in `font`, on one line.
fn text_width(ui: &egui::Ui, text: &str, font: &egui::FontId) -> f32 {
    let p = ui.painter();
    let g = p.layout_no_wrap(text.into(), font.clone(), egui::Color32::PLACEHOLDER);
    g.size().x
}

/// `text` as it fits `room` points in `font`: as it is, or its start cut short with "…".
fn shortened(ui: &egui::Ui, text: &str, font: &egui::FontId, room: f32) -> String {
    if text_width(ui, text, font) <= room {
        return text.to_string();
    }
    let cut = |kept: usize| {
        let end = text.char_indices().nth(kept).map_or(text.len(), |(i, _)| i);
        format!("{}…", text[..end].trim_end())
    };
    // The most characters that fit with "…" after them.
    let (mut lo, mut hi) = (0, text.chars().count());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if text_width(ui, &cut(mid), font) <= room {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

/// The widths of tabs whose own widths are `own` in `room` points: their own while they all
/// fit; else the widest cut to an equal share of what the narrower leave, none below
/// [`TAB_LEAST`] (or its own width, when less), and then they don't all fit.
fn shared_widths(own: &[f32], room: f32) -> Vec<f32> {
    let gaps = TAB_GAP * own.len().saturating_sub(1) as f32;
    if own.iter().sum::<f32>() + gaps <= room {
        return own.to_vec();
    }
    let mut narrow_first = own.to_vec();
    narrow_first.sort_by(f32::total_cmp);
    let (mut left, mut share) = (room - gaps, 0.0);
    for (i, w) in narrow_first.iter().enumerate() {
        share = left / (narrow_first.len() - i) as f32;
        if *w > share {
            break;
        }
        left -= w;
    }
    let share = share.floor().max(TAB_LEAST);
    own.iter().map(|w| w.min(share)).collect()
}

/// A tab's name for screen readers: its document's, saying when it has unsaved changes.
fn tab_title(name: &str, dirty: bool) -> String {
    if dirty {
        format!("{name}, unsaved")
    } else {
        name.to_string()
    }
}

/// How far the document tabs are scrolled, with the tab in front, the number of tabs and the
/// room they were last drawn with: when any of those changes, the tab in front is scrolled
/// into view. `held` is the arrow held down (-1 left, 1 right) and when it steps next.
#[derive(Clone, Copy, Default)]
struct TabScroll {
    offset: f32,
    front: Option<u64>,
    count: usize,
    room: f32,
    held: Option<(i8, f64)>,
}

impl TabScroll {
    /// Whether the arrow `r` toward `dir` steps the tabs this frame, at `now`: once when it
    /// is pressed, clicked or chosen with the keyboard, then again and again while it is held
    /// down. Letting it go after holding it doesn't step again.
    fn steps(&mut self, ctx: &egui::Context, r: &egui::Response, dir: i8, now: f64) -> bool {
        let down = r.is_pointer_button_down_on();
        match self.held.filter(|&(d, _)| d == dir) {
            Some((_, next)) if down => {
                let step = now >= next;
                if step {
                    self.held = Some((dir, now + HOLD_EVERY));
                }
                let wait = self.held.map_or(0.0, |(_, next)| next - now);
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.0)));
                step
            }
            Some(_) => {
                self.held = None;
                false
            }
            None if down => {
                self.held = Some((dir, now + HOLD_FIRST));
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(HOLD_FIRST));
                true
            }
            None => r.clicked(),
        }
    }
}

/// What was done to a document tab this frame.
struct TabUse {
    /// The tab was clicked, to bring it to the front.
    pick: bool,
    close: bool,
    /// The tab or its close button has just been given the keyboard.
    focused: bool,
}

/// A document tab at `rect` in the tab strip `ui` (clipped to the part of the strip seen):
/// the file's icon and name, cut short with "…" when the tab is narrower than the name,
/// "Unsaved" while it has unsaved changes (a dot for the word when there is no room for it),
/// and a close button; the full name on hover. The tab shown is a card joined to the
/// commands below it. Its ids come from the tab's `id`, so the keyboard and a click stay on
/// it as tabs before it close.
fn tab_button(
    ui: &mut egui::Ui,
    parts: &TabParts,
    id: u64,
    (name, dirty): (&str, bool),
    rect: egui::Rect,
    on: bool,
) -> TabUse {
    let id = egui::Id::unique(("document tab", id));
    let mut ui = ui.new_child(egui::UiBuilder::new().scope_id(id).max_rect(rect));
    let dark = ui.visuals().dark_mode;
    // A tab, saying whether it is the one shown.
    let pick = ui.interact(rect, id.with("pick"), egui::Sense::click());
    let title = tab_title(name, dirty);
    pick.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, &title));
    ui.ctx()
        .accesskit_node_builder(pick.id, |n| n.set_selected(on));
    let top = egui::CornerRadius {
        nw: 7,
        ne: 7,
        sw: 0,
        se: 0,
    };
    let p = ui.painter();
    if on {
        let fill = theme::surface(dark);
        p.rect_filled(rect, top, fill);
        let edge = egui::Stroke::new(1.0, theme::border(dark));
        p.rect_stroke(rect, top, edge, egui::StrokeKind::Inside);
        // Open at the bottom, onto the commands.
        let across = rect.left() + 1.0..=rect.right() - 1.0;
        p.hline(across, rect.bottom() - 0.5, egui::Stroke::new(1.0, fill));
    }
    if pick.has_focus() {
        let ring = ui.visuals().selection.stroke;
        p.rect_stroke(rect.shrink(1.0), top, ring, egui::StrokeKind::Inside);
    }
    let mid = rect.center().y;
    let at = |x: f32, g: &egui::Galley| egui::pos2(x, mid - g.size().y / 2.0);
    let mut x = rect.left() + TAB_LEFT;
    let plain = ui.visuals().text_color();
    p.galley(at(x, &parts.icon), parts.icon.clone(), plain);
    x += parts.icon.size().x + TAB_SPACE;
    // The name, and "Unsaved" after it while there is room for the word beside about ten
    // characters of the name (or all of it), else a dot.
    let room = rect.width() - parts.fixed();
    let whole = text_width(&ui, name, &parts.font);
    let word = dirty && room - parts.word() >= whole.min(NAME_LEAST);
    let mark = match (dirty, word) {
        (false, _) => 0.0,
        (true, true) => parts.word(),
        (true, false) => parts.dot(),
    };
    let shown = shortened(&ui, name, &parts.font, room - mark);
    let ink = if on || pick.hovered() {
        ui.style().interact(&pick).text_color()
    } else {
        theme::muted(dark)
    };
    let g = p.layout_no_wrap(shown, parts.font.clone(), ink);
    p.galley(at(x, &g), g.clone(), ink);
    x += g.size().x;
    if dirty {
        let (gap, g) = match word {
            true => (TAB_SPACE, &parts.unsaved),
            false => (TAB_GAP, &parts.dot),
        };
        p.galley(at(x + gap, g), g.clone(), theme::muted(dark));
    }
    let centre = egui::pos2(rect.right() - TAB_RIGHT - TAB_CLOSE / 2.0, mid);
    // Narrow enough for the glyph to fit its place.
    ui.spacing_mut().button_padding.x = 4.0;
    let closer = egui::Button::new(theme::icon(icon::X).size(12.0))
        .frame_when_inactive(false)
        .min_size(egui::Vec2::splat(TAB_CLOSE));
    let closer = ui.put(
        egui::Rect::from_center_size(centre, egui::Vec2::splat(TAB_CLOSE)),
        closer,
    );
    closer.widget_info(|| named(&format!("Close {name}")));
    let focused = pick.gained_focus() || closer.gained_focus();
    let close = closer.on_hover_text("Close tab").clicked();
    let tip = if dirty {
        format!("{name}\nUnsaved changes")
    } else {
        name.to_string()
    };
    TabUse {
        pick: pick.on_hover_text(tip).clicked(),
        close,
        focused,
    }
}

/// The row of document tabs: each at its own width up to [`TAB_MOST`]; when they don't all
/// fit, sharing the room, down to [`TAB_LEAST`]; past that the row scrolls, by the wheel over
/// it (an upright wheel too, as in web browsers) or the arrows at its right, and a button
/// there lists every open document. The tab in front is scrolled into view when it, the
/// number of tabs or the room changes, and a tab given the keyboard is too. Every part is
/// placed by measure, so the row is as wide as the room and one tab high whatever the tabs.
/// Returns the tab chosen and the one whose close button was clicked.
fn tab_strip(ui: &mut egui::Ui, tabs: &[Tab], active: usize) -> (Option<usize>, Option<u64>) {
    let parts = TabParts::new(ui);
    let names: Vec<(String, bool)> = tabs.iter().map(|t| (t.name(), t.unsaved())).collect();
    let own: Vec<f32> = (names.iter())
        .map(|(name, dirty)| parts.own_width(ui, name, *dirty))
        .collect();
    let room = ui.available_width();
    let widths = shared_widths(&own, room);
    // Where each tab starts, from the first one's left.
    let mut starts = Vec::with_capacity(tabs.len());
    let mut end = 0.0f32;
    for w in &widths {
        starts.push(end);
        end += w + TAB_GAP;
    }
    let content = (end - TAB_GAP).max(0.0);
    let more = content > room + 0.5;
    let (row, _) = ui.allocate_exact_size(egui::vec2(room, TAB_HEIGHT), egui::Sense::hover());
    let ends = if more {
        TAB_GAP + 3.0 * STRIP_BUTTON
    } else {
        0.0
    };
    let right = (row.right() - ends).max(row.left());
    let view = egui::Rect::from_min_max(row.min, egui::pos2(right, row.bottom()));
    let most = (content - view.width()).max(0.0);
    // `offset` moved the least that shows tab `i` whole (its start, if it is wider than the
    // part seen).
    let into_view = |offset: f32, i: usize| {
        let shows_end = starts[i] + widths[i] - view.width();
        offset.max(shows_end).min(starts[i])
    };
    let key = ui.scope_id().with("document tabs");
    let mut s: TabScroll = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let front = tabs.get(active).map(|t| t.id);
    let changed = s.front != front || s.count != tabs.len() || (s.room - room).abs() > 0.5;
    if changed && active < tabs.len() {
        s.offset = into_view(s.offset, active);
    }
    if more && ui.rect_contains_pointer(row) {
        let wheel = ui.input(|i| i.smooth_scroll_delta);
        if wheel != egui::Vec2::ZERO {
            s.offset -= wheel.x + wheel.y;
            ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
        }
    }
    s.offset = s.offset.clamp(0.0, most);
    let drawn_at = s.offset;

    // Every tab, those out of view too, so a click egui follows on one isn't lost.
    let mut strip = ui.new_child(egui::UiBuilder::new().max_rect(view));
    strip.shrink_clip_rect(view);
    let (mut pick, mut close, mut shown) = (None, None, None);
    for (i, t) in tabs.iter().enumerate() {
        let min = egui::pos2(view.left() + starts[i] - s.offset, row.top());
        let rect = egui::Rect::from_min_size(min, egui::vec2(widths[i], TAB_HEIGHT));
        let (name, dirty) = &names[i];
        let on = i == active;
        let used = tab_button(&mut strip, &parts, t.id, (name, *dirty), rect, on);
        if on {
            shown = Some(rect);
        }
        if used.pick {
            pick = Some(i);
        }
        if used.close {
            close = Some(t.id);
        }
        if used.focused {
            s.offset = into_view(s.offset, i);
        }
    }

    // The arrows and the documents button, while the tabs don't all fit.
    if more {
        let dark = ui.visuals().dark_mode;
        let place = |k: f32| {
            let x = view.right() + TAB_GAP + (k + 0.5) * STRIP_BUTTON;
            let centre = egui::pos2(x, row.center().y);
            egui::Rect::from_center_size(centre, egui::Vec2::splat(STRIP_BUTTON))
        };
        let ends_id = key.with("ends");
        let mut ends = ui.new_child(egui::UiBuilder::new().scope_id(ends_id).max_rect(row));
        // Narrow enough for each glyph to fit its place.
        ends.spacing_mut().button_padding.x = 4.0;
        let mut arrow = |k: f32, glyph: &str, name: &str, enabled: bool| {
            let b = egui::Button::new(theme::icon(glyph).size(14.0))
                .frame_when_inactive(false)
                .min_size(egui::Vec2::splat(STRIP_BUTTON));
            let r = ends.put(place(k), |ui: &mut egui::Ui| ui.add_enabled(enabled, b));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
            r.on_hover_text(name)
        };
        let (can_left, can_right) = (s.offset > 0.5, s.offset < most - 0.5);
        let left = arrow(0.0, icon::CARET_LEFT, "Scroll tabs left", can_left);
        let right = arrow(1.0, icon::CARET_RIGHT, "Scroll tabs right", can_right);
        let now = ui.input(|i| i.time);
        let (to_left, to_right) = (
            s.steps(ui.ctx(), &left, -1, now),
            s.steps(ui.ctx(), &right, 1, now),
        );
        if to_left {
            // The last tab starting left of the part seen, to its left edge.
            let i = starts.iter().rposition(|&x| x < s.offset - 0.5);
            s.offset = i.map_or(0.0, |i| starts[i]);
        }
        if to_right {
            // The first tab ending right of it, to its right edge.
            let seen_to = s.offset + view.width() + 0.5;
            let i = (0..tabs.len()).find(|&i| starts[i] + widths[i] > seen_to);
            s.offset = i.map_or(most, |i| starts[i] + widths[i] - view.width());
        }
        // An arrow scrolled to its end is greyed and can't keep the keyboard (PB-49): it goes
        // to the other arrow.
        if to_right && s.offset >= most - 0.5 && right.has_focus() {
            left.request_focus();
        }
        if to_left && s.offset <= 0.5 && left.has_focus() {
            right.request_focus();
        }
        let list = egui::Button::new(theme::icon(icon::CARET_DOWN).size(14.0))
            .frame_when_inactive(false)
            .min_size(egui::Vec2::splat(STRIP_BUTTON));
        let all = "All open documents";
        // Every open document in tab order, the one in front chosen.
        let menu = |ui: &mut egui::Ui| {
            for (i, (name, dirty)) in names.iter().enumerate() {
                let mut text = egui::Atoms::new(shortened(ui, name, &parts.font, MENU_NAME_MOST));
                if *dirty {
                    let unsaved = egui::RichText::new("Unsaved").size(11.0);
                    text.push_right(unsaved.color(theme::muted(dark)));
                }
                let on = i == active;
                let r = ui.add(egui::RadioButton::new(on, text));
                let title = tab_title(name, *dirty);
                let role = egui::Role::RadioButton;
                r.widget_info(|| egui::WidgetInfo::selected(role, true, on, &title));
                if r.clicked() {
                    pick = Some(i);
                    ui.close();
                }
            }
        };
        ends.put(place(2.0), |ui: &mut egui::Ui| {
            let (r, _) = egui::containers::menu::MenuButton::from_button(list).ui(ui, menu);
            r.widget_info(|| named(all));
            r.on_hover_text(all)
        });
    }
    if s.offset != drawn_at {
        ui.ctx().request_repaint();
    }
    s.front = front;
    s.count = tabs.len();
    s.room = room;
    ui.data_mut(|d| d.insert_temp(key, s));

    // The line under the tabs, open under the one shown where it is seen, which joins the
    // commands below it.
    let y = row.bottom() - 0.5;
    let across = ui.clip_rect().x_range();
    let stroke = egui::Stroke::new(1.0, theme::border(ui.visuals().dark_mode));
    let p = ui.painter();
    let open = shown.map(|r| r.x_range().intersection(view.x_range()));
    match open.filter(|r| r.span() > 0.0) {
        Some(at) => {
            p.hline(across.min..=at.min, y, stroke);
            p.hline(at.max..=across.max, y, stroke);
        }
        None => {
            p.hline(across, y, stroke);
        }
    }
    (pick, close)
}

/// The inspector's heading: what it shows ("Selected text", "Document").
fn inspector_heading(title: &str) -> egui::RichText {
    egui::RichText::new(title)
        .size(15.0)
        .family(theme::medium())
}

/// The inspector's heading row, in the panel (`collapse`) or its pop-out: what it shows, then
/// the Keep tool active pin of a tool that puts things down, a button that closes the task
/// open (PF-40) and, in the panel, the one that collapses it, in reading order for Tab.
/// Closing from the keyboard leaves the keyboard in the inspector: on the collapse button,
/// or the strip's button that opens the pop-out. The pin's choice is app-wide: lent from
/// `s` and saved there when changed. Returns whether the collapse button was clicked.
fn inspector_head(ui: &mut egui::Ui, s: &mut Settings, t: &mut Tab, collapse: bool) -> bool {
    let title = inspector::title(t);
    let task = t.forms.task;
    let pin = t.ed.keeps_pin();
    let mut collapsed = false;
    // The buttons' width when last drawn, for `dialogs::reading_order`; with another number
    // of them, more than they will take, so that the panel is never widened by them showing
    // past their place, and keeps that width.
    let measured = ui.scope_id().with("inspector-head-buttons");
    let buttons = usize::from(pin) + usize::from(task.is_some()) + usize::from(collapse);
    let last = ui
        .data(|d| d.get_temp::<(usize, f32)>(measured))
        .filter(|(n, _)| *n == buttons)
        .map_or(buttons as f32 * 48.0, |(_, width)| width);
    // A tool's long name ("Headers, footers, Bates") goes on two lines, whole, as the
    // menu and the command search have it.
    egui::Sides::new().shrink_left().wrap().show(
        ui,
        |ui| ui.label(inspector_heading(&title)),
        |ui| {
            let width = dlg::reading_order(ui, Some(last), |ui| {
                let mut keys_back = false;
                if pin {
                    t.ed.keep.clone_from(&s.keep_tools);
                    t.ed.keep_button(ui);
                    if t.ed.keep != s.keep_tools {
                        s.keep_tools.clone_from(&t.ed.keep);
                        s.save();
                    }
                }
                if let Some(task) = task {
                    let name = format!("Close {}", task.title());
                    let b = egui::Button::new(theme::icon(icon::X)).frame_when_inactive(false);
                    let r = ui.add(b);
                    r.widget_info(|| named(&name));
                    if r.on_hover_text("Close").clicked() {
                        t.forms.task = None;
                        keys_back = !ui.input(|i| i.pointer.any_click());
                    }
                }
                if collapse {
                    let hide = egui::Button::new(theme::icon(icon::CARET_DOUBLE_RIGHT))
                        .frame_when_inactive(false);
                    // Ids of its own, the same with or without the close button before it,
                    // for the keyboard to go to as that goes.
                    let own = egui::UiBuilder::new().scope_id(egui::Id::unique(COLLAPSE));
                    let r = ui.scope_builder(own, |ui| ui.add(hide)).inner;
                    r.widget_info(|| named("Collapse the inspector"));
                    if keys_back {
                        r.request_focus();
                    }
                    collapsed = r.on_hover_text("Collapse the inspector").clicked();
                } else if keys_back {
                    let opener = egui::Id::unique(POPOUT_OPENER);
                    if let Some(id) = ui.data(|d| d.get_temp::<egui::Id>(opener)) {
                        ui.memory_mut(|m| m.request_focus(id));
                    }
                }
            });
            ui.data_mut(|d| d.insert_temp(measured, (buttons, width)));
        },
    );
    collapsed
}

/// The side panel's views, top to bottom on the strip at the window's left edge: each with
/// the command that shows it, for its icon, and its name. View's Side panel ▾ lists them
/// too (#461).
pub(crate) const SIDE_VIEWS: [(Side, Act, &str); 7] = [
    (Side::Pages, Act::PagesView, "Pages"),
    (Side::Search, Act::SearchView, "Search results"),
    (Side::Bookmarks, Act::Bookmarks, "Bookmarks"),
    (Side::Comments, Act::Comments, "Comments"),
    (Side::FormFields, Act::FormFieldsView, "Form fields"),
    (Side::Spelling, Act::Spelling, "Spelling"),
    (Side::Signatures, Act::Signatures, "Digital signatures"),
];

/// Commands that work on the page view: chosen while organising, they go back to it
/// (NEW-14). The Pages view is the thumbnails beside it.
fn of_the_page(a: Act) -> bool {
    matches!(
        a,
        Act::Tool(_)
            | Act::EditObjectText
            | Act::MoveText
            | Act::ReplaceImage
            | Act::CropImage
            | Act::SaveImage
            | Act::NextField
            | Act::PrevField
            | Act::ClearField
            | Act::SignWith(_)
            | Act::CreateSign(_)
            | Act::SignDigital
            | Act::Certify
            | Act::FitWidth
            | Act::Layout(_)
            | Act::ToggleCover
            | Act::PagesView
            | Act::Crop
            | Act::GoToPage
    )
}

/// The side panel showing view `side`: its id, so that each view keeps the width it is
/// given, and the width it starts at: the pages' as the workspace has it, the views of text
/// wider, so that their lines don't wrap a word or two at a time (ENH-38).
fn side_panel(side: Side) -> (&'static str, f32) {
    match side {
        Side::Pages => ("side", SIDE_WIDTH),
        Side::Search => ("side-search", SIDE_TEXT_WIDTH),
        Side::Bookmarks => ("side-bookmarks", SIDE_TEXT_WIDTH),
        Side::Comments => ("side-comments", SIDE_TEXT_WIDTH),
        Side::FormFields => ("side-form-fields", SIDE_TEXT_WIDTH),
        Side::Spelling => ("side-spelling", SIDE_TEXT_WIDTH),
        Side::Signatures => ("side-signatures", SIDE_TEXT_WIDTH),
    }
}

/// What new fields of `kind` are called, as Use this look for new fields says it.
fn kinds_of(kind: limarepdf_core::NewField) -> &'static str {
    use limarepdf_core::NewField as K;
    match kind {
        K::Text => "text fields",
        K::Checkbox => "checkboxes",
        K::Radio => "radio buttons",
        K::Dropdown => "drop-down lists",
        K::List => "list boxes",
        K::Button => "buttons",
        K::Signature => "signature fields",
    }
}

/// What the side panel calls its view `side`.
fn side_name(side: Side) -> &'static str {
    SIDE_VIEWS
        .iter()
        .find(|(s, ..)| *s == side)
        .map_or("", |(.., name)| name)
}

/// The id of the status bar's page box ([`page_box`]), which Go to page… gives the keyboard.
const PAGE_BOX: &str = "page-box";

/// How the page box's word that a page isn't there starts, which going to a page takes away.
const NO_PAGE: &str = "There's no page ";

/// The status bar's page (#453): "Page", a box holding the page being read as the app calls
/// it ([`Tab::page_name`]), then the count, with the page's label or number too where they
/// differ (both always show). The box looks as the text beside it until pointed at or given
/// the keyboard (a click, Tab or Go to page…), which selects its text to type over; Enter
/// goes to the page typed ([`Tab::page_named`]); a page that isn't there keeps the box, its
/// text selected again; Esc or leaving it puts it back. `typed` is what is typed while it
/// has the keyboard, `select` that its text is to be selected. What was asked: a page to go
/// to, or why there is none.
fn page_box(
    ui: &mut egui::Ui,
    t: &Tab,
    typed: &mut Option<String>,
    select: &mut bool,
) -> Option<Result<usize, String>> {
    let id = egui::Id::unique(PAGE_BOX);
    let dark = ui.visuals().dark_mode;
    let muted = theme::muted(dark);
    let small = |text: &str| egui::RichText::new(text).size(12.0).color(muted);
    let (n, label, count) = (t.current + 1, t.page_label(t.current), t.page_count());
    let shown = t.page_name(t.current);
    let focused = ui.memory(|m| m.has_focus(id));
    // Given the keyboard: its page to type over. Without it, what was typed goes (but for
    // a page that wasn't there, whose box takes the keyboard back now).
    if focused && typed.is_none() {
        *typed = Some(shown.clone());
        *select = true;
    } else if !focused && !*select {
        *typed = None;
    }
    let after = match (label == n.to_string(), t.use_labels) {
        (true, _) => format!("of {count}"),
        (false, true) => format!("({n} of {count})"),
        (false, false) => format!("of {count} ({label})"),
    };
    let mut asked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(small("Page"));
        let font = egui::FontId::proportional(12.0);
        let mut kept = shown.clone();
        let text = typed.as_mut().unwrap_or(&mut kept);
        let wide = |s: &str| {
            let laid = ui.painter().layout_no_wrap(s.into(), font.clone(), muted);
            laid.size().x
        };
        let width = wide(text).max(wide(&count.to_string())) + 4.0;
        // Selected before the box reads this frame's typing, which then types over it.
        if *select && focused {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(text.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
            *select = false;
        }
        let colour = if focused {
            ui.visuals().text_color()
        } else {
            muted
        };
        let edit = egui::TextEdit::singleline(text)
            .id(id)
            .font(font)
            .text_color(colour)
            .desired_width(width)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::symmetric(2, 0))
            // In the middle of the box, a control's height (the style's alignment puts it at
            // the top): level with the words beside it.
            .align(egui::Align2::CENTER_CENTER);
        let r = ui.add(edit);
        dlg::set_name(&r, "Page");
        // Its frame, while pointed at or typed in.
        if r.hovered() || r.has_focus() {
            let edge = match r.has_focus() {
                true => theme::accent(dark),
                false => theme::border(dark),
            };
            let stroke = egui::Stroke::new(1.0, edge);
            let p = ui.painter();
            p.rect_stroke(r.rect.expand(1.0), 3.0, stroke, egui::StrokeKind::Outside);
        }
        let r = r.on_hover_text(actions::tooltip(ui.ctx(), actions::get(Act::GoToPage)));
        if r.lost_focus() {
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            match typed.take() {
                Some(text) if enter => match t.page_named(&text) {
                    Some(p) => asked = Some(Ok(p)),
                    None => {
                        let (no, has) = (text.trim(), pages_said(count));
                        let said = format!("{NO_PAGE}{no}: this document has {has}.");
                        asked = Some(Err(said));
                        *typed = Some(text);
                        *select = true;
                        r.request_focus();
                    }
                },
                // Esc, Tab or a click away: as it was.
                _ => {}
            }
        }
        ui.label(small(&after));
    });
    asked
}

/// The zoom in the status bar, "96%": a menu of the zoom (Fit width ticked while it
/// follows the width) and the page layouts. It is as wide for any zoom, so the buttons
/// beside it stay where they are as the zoom changes.
fn zoom_menu(ui: &mut egui::Ui, zoom: f32, c: &Ctx, acts: &mut Vec<Act>) {
    let level = format!("{:.0}%", zoom * 100.0);
    let muted = theme::muted(ui.visuals().dark_mode);
    let font = egui::FontId::proportional(12.0);
    let widest = ui.painter().layout_no_wrap("1000%".into(), font, muted);
    let room = widest.size().x + 2.0 * ui.spacing().button_padding.x;
    let b = egui::Button::new(egui::RichText::new(&level).size(12.0).color(muted))
        .frame_when_inactive(false);
    // The menu at the box's right, the end of the bar.
    let size = egui::vec2(room, ui.spacing().interact_size.y);
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        egui::containers::menu::MenuButton::from_button(b)
            .ui(ui, |ui| {
                for act in [Act::ZoomIn, Act::ZoomOut, Act::Actual, Act::FitWidth] {
                    menu_item(ui, actions::get(act), c, acts);
                }
                ui.separator();
                for l in [Layout::Continuous, Layout::Facing, Layout::Single] {
                    menu_item(ui, actions::get(Act::Layout(l)), c, acts);
                }
                ui.separator();
                menu_item(ui, actions::get(Act::ToggleCover), c, acts);
            })
            .0
            .on_hover_text("Zoom and page layout")
            .widget_info(|| named(&format!("Zoom {level}")));
    });
}

/// Minimal's status bar beside the zoom (ENH-45): the page layout's menu and Fit width, the
/// commands the band's View has, as the reference keeps them at the bottom right.
fn view_choices(ui: &mut egui::Ui, c: &Ctx, acts: &mut Vec<Act>) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let size = egui::vec2(22.0, 20.0);
        let b = egui::Button::new(theme::icon(icon::COLUMNS).size(14.0))
            .frame_when_inactive(false)
            .min_size(size);
        egui::containers::menu::MenuButton::from_button(b)
            .ui(ui, |ui| {
                for l in [Layout::Continuous, Layout::Facing, Layout::Single] {
                    menu_item(ui, actions::get(Act::Layout(l)), c, acts);
                }
                ui.separator();
                menu_item(ui, actions::get(Act::ToggleCover), c, acts);
            })
            .0
            .on_hover_text("Page layout")
            .widget_info(|| named("Page layout"));
        let a = actions::get(Act::FitWidth);
        let (on, enabled) = (c.fit, (a.enabled)(c));
        let b = egui::Button::new(theme::icon(icon::ARROWS_HORIZONTAL).size(14.0))
            .selected(on)
            .frame_when_inactive(on)
            .min_size(size);
        let r = ui.add_enabled(enabled, b);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, a.label));
        let tip = tooltip(ui.ctx(), a);
        if r.on_hover_text(tip)
            .on_disabled_hover_ui(|ui| actions::greyed_tip(ui, a, c))
            .clicked()
        {
            acts.push(Act::FitWidth);
        }
    });
}

/// Minimal's Tools (ENH-45): labelled at every width, as the reference has it, opening
/// [`band::tools`] (`add`). Returns its button.
fn tools_button(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let glyph = theme::icon(icon::TOOLBOX).size(16.0);
    let caret = egui::Atom::from(theme::icon(icon::CARET_DOWN).size(10.0));
    let b = egui::Button::new((glyph, "Tools", caret))
        .frame_when_inactive(false)
        .min_size(egui::vec2(28.0, 28.0));
    // Open while a command's own menu in it is used; picking a command closes it.
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let (r, _) = egui::containers::menu::MenuButton::from_button(b)
        .config(config)
        .ui(ui, add);
    r.widget_info(|| named("Tools"));
    r.on_hover_text("Tools: the commands a task starts from, by kind")
}

/// Minimal's row's commands in reading order, for More's menu.
const ROW_ORDER: [Act; 8] = [
    Act::ToggleSide,
    Act::Open,
    Act::Save,
    Act::Undo,
    Act::Redo,
    Act::Find,
    Act::ToggleInspector,
    Act::Print,
];

/// The order Minimal's row's commands go under More as room runs out (ENH-45): first the
/// panels' buttons, which their strips at the window's edges also have, then Print and
/// Find, and the file's and history's last. The File menu and Tools always show.
const MORE_ORDER: [Act; 8] = [
    Act::ToggleSide,
    Act::ToggleInspector,
    Act::Print,
    Act::Find,
    Act::Redo,
    Act::Undo,
    Act::Save,
    Act::Open,
];

/// How many of [`MORE_ORDER`] go under More in a row `room` wide, Tools `tools` wide: none
/// while every command fits (always, at the window's least width today).
fn more_folded(room: f32, tools: f32) -> usize {
    // A button with the gap after it; the dividers either side of Undo and Redo.
    const BUTTON: f32 = 30.0;
    const DIVIDERS: f32 = 26.0;
    let need = |n: usize| {
        let history = MORE_ORDER[n..].contains(&Act::Undo) || MORE_ORDER[n..].contains(&Act::Redo);
        // The File menu, those shown and More.
        let buttons = 1 + (MORE_ORDER.len() - n) + usize::from(n > 0);
        let dividers = if history { DIVIDERS } else { 0.0 };
        buttons as f32 * BUTTON + tools + 2.0 + dividers + 8.0
    };
    (0..=MORE_ORDER.len())
        .find(|&n| need(n) <= room)
        .unwrap_or(MORE_ORDER.len())
}

/// Minimal's More (ENH-45): the row's commands without room (`folded`), in the row's order.
fn more_button(ui: &mut egui::Ui, folded: &[Act], c: &Ctx, acts: &mut Vec<Act>) {
    let b = egui::Button::new(theme::icon(icon::DOTS_THREE).size(16.0))
        .frame_when_inactive(false)
        .min_size(egui::vec2(28.0, 28.0));
    let (r, _) = egui::containers::menu::MenuButton::from_button(b).ui(ui, |ui| {
        for a in ROW_ORDER.into_iter().filter(|a| folded.contains(a)) {
            menu_item(ui, actions::get(a), c, acts);
        }
    });
    r.widget_info(|| named("More"));
    r.on_hover_text("More commands, without room in the row");
}

/// The window's width under which the status bar's zoom has no slider, only its buttons.
const SLIDER_ROOM: f32 = 900.0;

/// The interface's switch at the tab strip's right end (ENH-45): labelled with what it does,
/// as a button is (the user, 2026-11-03), the interface it goes to with arrows in or out,
/// and named so for screen readers; View's Minimal interface, ticked or not, says which is
/// in use. Its own id, so the keyboard stays on it through a switch.
fn interface_switch(ui: &mut egui::Ui, minimal: bool) -> egui::Response {
    let a = actions::get(Act::ToggleMinimal);
    let (glyph, text, name, what) = match minimal {
        true => (
            icon::ARROWS_OUT_SIMPLE,
            "Full",
            SWITCH_TO_FULL,
            "the band, with every command's button",
        ),
        false => (
            icon::ARROWS_IN_SIMPLE,
            "Minimal",
            SWITCH_TO_MINIMAL,
            "one quiet row of commands",
        ),
    };
    let tip = match actions::shown_key(ui.ctx(), a) {
        Some(k) => format!("{name} ({})\n{what}", actions::key_text(ui.ctx(), &k)),
        None => format!("{name}\n{what}"),
    };
    // As wide with either word, so the tabs beside it don't move with a switch.
    let wide = |t: egui::RichText| {
        let (mode, style) = (Some(egui::TextWrapMode::Extend), egui::TextStyle::Button);
        let g = egui::WidgetText::from(t).into_galley(ui, mode, f32::INFINITY, style);
        g.size().x
    };
    let words = wide("Minimal".into()).max(wide("Full".into()));
    let s = ui.spacing();
    let room = s.icon_spacing + 2.0 * s.button_padding.x;
    let width = wide(theme::icon(glyph).size(16.0)) + words + room;
    let b = egui::Button::new((theme::icon(glyph).size(16.0), text))
        .frame_when_inactive(false)
        .min_size(egui::vec2(width, 28.0));
    let scope = egui::UiBuilder::new().scope_id(egui::Id::unique("interface switch"));
    let r = ui.scope_builder(scope, |ui| ui.add(b)).inner;
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    r.on_hover_text(tip)
}

/// The interface's switch's names, by what it does.
const SWITCH_TO_MINIMAL: &str = "Switch to the Minimal interface";
const SWITCH_TO_FULL: &str = "Switch to the Full interface";

/// The status bar's view buttons, as a word processor's: the pages as they read, and
/// Organise's grid (NEW-14), the one showing marked.
fn view_buttons(ui: &mut egui::Ui, organise: bool, acts: &mut Vec<Act>) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let views = [
            (icon::FILE_TEXT, "Page view", !organise),
            (icon::SQUARES_FOUR, "Organise pages", organise),
        ];
        for (glyph, name, on) in views {
            let b = egui::Button::new(theme::icon(glyph).size(14.0))
                .selected(on)
                .frame_when_inactive(on)
                .min_size(egui::vec2(22.0, 20.0));
            let r = ui.add(b);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
            if r.on_hover_text(name).clicked() && !on {
                acts.push(Act::Organise);
            }
        }
    });
}

/// The status bar's zoom, as a word processor's: − and + beside a slider, then the zoom's
/// menu with its level. Organising, they size the grid's cards. The slider changes the
/// zoom only when moved: one beyond its ends (a key's 6400%) stays as it is.
fn zoom_bar(ui: &mut egui::Ui, zoom: f32, organise: bool, c: &Ctx, acts: &mut Vec<Act>) {
    use crate::settings::{ORGANISE_MAX, ORGANISE_MIN};
    let button = |ui: &mut egui::Ui, glyph: &str, name: &str| {
        let b = egui::Button::new(theme::icon(glyph).size(14.0))
            .frame_when_inactive(false)
            .min_size(egui::vec2(20.0, 20.0));
        let r = ui.add(b);
        r.widget_info(|| named(name));
        r.on_hover_text(name).clicked()
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if button(ui, icon::MINUS, "Zoom out") {
            acts.push(Act::ZoomOut);
        }
        if ui.ctx().content_rect().width() >= SLIDER_ROOM {
            let (lo, hi) = match organise {
                true => (ORGANISE_MIN, ORGANISE_MAX),
                false => (0.1, 10.0),
            };
            let mut percent = zoom * 100.0;
            ui.spacing_mut().slider_width = 96.0;
            let slider = egui::Slider::new(&mut percent, lo * 100.0..=hi * 100.0)
                .logarithmic(true)
                .show_value(false)
                .clamping(egui::SliderClamping::Never);
            let r = ui.add(slider);
            let level = f64::from(zoom * 100.0);
            r.widget_info(|| egui::WidgetInfo::slider(true, level, "Zoom"));
            if r.changed() {
                acts.push(Act::ZoomTo(percent.round().max(1.0) as u32));
            }
        }
        if button(ui, icon::PLUS, "Zoom in") {
            acts.push(Act::ZoomIn);
        }
    });
    let mut c = *c;
    c.fit &= !organise;
    zoom_menu(ui, zoom, &c, acts);
}

/// The button that takes docked selection buttons back to a bar by the selection.
fn float_button(ui: &mut egui::Ui, acts: &mut Vec<Act>) {
    let name = "Float controls near selection";
    if theme::icon_button(ui, icon::PICTURE_IN_PICTURE, name).clicked() {
        acts.push(Act::ToggleDock);
    }
}

/// Minimal's inspector's top while text is the target (ENH-45): Edit's Font group and the
/// four alignments ([`band::text_look`]), in the tab's own ids, as the inspector's body.
fn inspector_text_look(ui: &mut egui::Ui, t: &mut Tab, c: &Ctx, acts: &mut Vec<Act>) {
    let scope = t.ed.scope();
    ui.push_id((scope, "text-look"), |ui| {
        let mut font = |ui: &mut egui::Ui| t.guarded(|t| t.ed.font_band(ui, false));
        band::text_look(ui, c, &mut font, acts);
    });
    ui.separator();
}

/// What Minimal's inspector's Font and Paragraph groups have, which the docked buttons
/// beside them then leave out.
fn in_text_look(act: Act) -> bool {
    matches!(
        act,
        Act::Bold
            | Act::Italic
            | Act::Underline
            | Act::Strikethrough
            | Act::AlignText(_)
            | Act::Indent(_)
            | Act::LineSpacing(_)
            | Act::ParagraphOptions
    )
}

/// The collapsed inspector: a strip with a button to expand it at the top, the docked
/// selection buttons (`groups`, empty when floating or nothing is selected) with the
/// float button, and a button for the inspector's contents in a pop-out. Returns
/// whether expand, and the pop-out button, were clicked.
fn inspector_strip(
    ui: &mut egui::Ui,
    groups: &[Vec<&'static Action>],
    c: &Ctx,
    acts: &mut Vec<Act>,
) -> (bool, bool) {
    let mut clicked = (false, false);
    ui.vertical_centered(|ui| {
        ui.add_space(4.0);
        let expand = "Expand the inspector";
        clicked.0 = theme::icon_button(ui, icon::CARET_DOUBLE_LEFT, expand).clicked();
        ui.separator();
        if !groups.is_empty() {
            actions::context_buttons(ui, groups, c, acts);
            ui.separator();
            float_button(ui, acts);
            ui.separator();
        }
        let options = "Options for the selection or the document";
        let r = theme::icon_button(ui, icon::SLIDERS_HORIZONTAL, options);
        ui.data_mut(|d| d.insert_temp(egui::Id::unique(POPOUT_OPENER), r.id));
        clicked.1 = r.clicked();
    });
    clicked
}

/// The inspector's contents: the editor's section for a selected object or words or a
/// tool that adds content; otherwise the selected pages or the document. Returns a
/// panel command pressed.
fn inspector_body(
    s: &mut Settings,
    t: &mut Tab,
    ui: &mut egui::Ui,
    c: &Ctx,
) -> Option<inspector::Apply> {
    let mut apply = None;
    // Sections' contents a little in from their headers, as the workspace has them.
    ui.spacing_mut().indent = 10.0;
    theme::inspector_style(ui.style_mut());
    // A task changes the document: nothing here changes it meanwhile (#444).
    if c.held {
        inspector::note(ui, HELD_WAITS);
        ui.disable();
    }
    t.guarded(|t| {
        if !t.ed.owns_panel() {
            apply = inspector::show(ui, t, c);
            return;
        }
        // Stamp choices and the author's name are app-wide: lent to the tab's inspector
        // and saved when it changes them.
        let author = s.author();
        t.ed.author = author.clone();
        t.ed.stamp_name_date = s.stamp_name_date;
        t.ed.stamp_pictures = s.stamp_pictures.clone();
        t.ed.stamp_wordings = s.stamp_wordings.clone();
        t.ed.sign_kit = s.sign.clone();
        // Lent for the tools' placing; the pin in the heading changes it (`inspector_head`).
        t.ed.keep.clone_from(&s.keep_tools);
        // The selected comment's, comments' (#246) or form fields' page by its label, as the
        // Comments view names it.
        let sel = &t.ed.selection;
        let fields = sel.fields().map(|(p, _)| p);
        let page = sel.annots().map(|(p, _)| p).or(fields);
        t.ed.annot_page = page.map(|p| t.page_name(p));
        // For the selected link's page box.
        t.ed.page_count = t.page_count();
        t.ed.inspector(ui);
        if std::mem::take(&mut t.ed.apply_redactions) {
            t.requested.push(Act::ApplyRedactions);
        }
        if std::mem::take(&mut t.ed.finish_signing) {
            t.requested.push(Act::FinishSigning);
        }
        if t.ed.sign_kit != s.sign {
            let kept = t.ed.sign_kit.kept_since(&s.sign);
            s.sign = t.ed.sign_kit.clone();
            s.save_sign(kept);
        }
        // The look new redaction marks are given (#253), chosen here: an installed family
        // still to be found is dropped for the one chosen.
        if t.ed.redact_look != s.redact_look {
            s.redact_look = t.ed.redact_look.clone();
            s.redact_family = None;
            s.save();
        }
        if std::mem::take(&mut t.ed.edit_codes) {
            t.requested.push(Act::RedactionCodes);
        }
        if (
            t.ed.stamp_name_date,
            &t.ed.stamp_pictures,
            &t.ed.stamp_wordings,
            &t.ed.author,
        ) != (
            s.stamp_name_date,
            &s.stamp_pictures,
            &s.stamp_wordings,
            &author,
        ) {
            s.stamp_name_date = t.ed.stamp_name_date;
            s.stamp_pictures = t.ed.stamp_pictures.clone();
            s.stamp_wordings = t.ed.stamp_wordings.clone();
            if t.ed.author != author {
                s.author = Some(t.ed.author.clone());
            }
            s.save();
        }
    });
    apply
}

/// Where the inspector strip keeps the id of its button that opens the pop-out.
const POPOUT_OPENER: &str = "inspector-popout-opener";
/// The ids of the button that collapses the inspector.
const COLLAPSE: &str = "inspector-collapse";

/// The inspector's contents in a pop-out over the pages, left of its strip (`strip`),
/// for windows too narrow for the panel. Changes made in it stay when it closes. Returns
/// a panel command pressed, and whether it stays open: a click outside it (and outside
/// the strip, whose button opens and closes it) closes it, as Esc does (see
/// `App::shortcuts`).
fn inspector_popout(
    ctx: &egui::Context,
    strip: egui::Rect,
    s: &mut Settings,
    t: &mut Tab,
    c: &Ctx,
    acts: &mut Vec<Act>,
) -> (Option<inspector::Apply>, bool, egui::Rect) {
    let mut apply = None;
    let height = (strip.height() - 16.0).max(120.0);
    let area = egui::Area::new(egui::Id::unique("inspector-popout"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(strip.left() - 4.0, strip.top() + 4.0))
        .pivot(egui::Align2::RIGHT_TOP)
        .constrain(true)
        .show(ctx, |ui| {
            regions::name(ui, Region::Inspector);
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(INSPECTOR_WIDTH);
                inspector_head(ui, s, t, false);
                if c.minimal && t.ed.text_targeted() {
                    inspector_text_look(ui, t, c, acts);
                }
                ui.add_space(4.0);
                let scope = t.ed.scope();
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| {
                        apply = ui.push_id(scope, |ui| inspector_body(s, t, ui, c)).inner;
                    });
            });
        });
    let clicked_outside = ctx.input(|i| {
        let at = i.pointer.interact_pos();
        i.pointer.any_click()
            && at.is_some_and(|p| !area.response.rect.contains(p) && !strip.contains(p))
    });
    // A menu or colour picker opened from the pop-out is outside it, but part of it.
    let child_open = egui::Popup::is_any_open(ctx);
    (apply, !(clicked_outside && !child_open), area.response.rect)
}

/// The widths of the command search's category and shortcut columns: the widest of each
/// among `items`.
fn palette_columns(ui: &egui::Ui, items: &[&Action]) -> (f32, f32) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = |text: String| {
        let g = ui
            .painter()
            .layout_no_wrap(text, font.clone(), egui::Color32::PLACEHOLDER);
        g.size().x
    };
    let mut columns = (0.0_f32, 0.0_f32);
    for a in items {
        columns.0 = columns.0.max(width(menu::category(a.act).to_string()));
        if let Some(k) = actions::shown_key(ui.ctx(), a) {
            columns.1 = columns.1.max(width(actions::key_text(ui.ctx(), &k)));
        }
    }
    columns
}

/// A row of the command search: the command's icon and name, then its category and
/// shortcut in columns `columns` wide, aligned down the list.
fn palette_row(
    ui: &mut egui::Ui,
    a: &Action,
    on: bool,
    enabled: bool,
    columns: (f32, f32),
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let size = egui::vec2(ui.available_width(), theme::DIALOG_CONTROL);
    let (rect, r) = ui.allocate_exact_size(size, sense);
    let spoken = actions::spoken_title(a);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &spoken));
    dlg::set_name(&r, &spoken);
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let v = ui.visuals();
    let radius = f32::from(theme::RADIUS);
    if on {
        ui.painter().rect_filled(rect, radius, v.selection.bg_fill);
    } else if r.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, radius, v.widgets.hovered.weak_bg_fill);
    }
    let (mut text, mut weak) = (v.text_color(), v.weak_text_color());
    if on {
        text = v.selection.stroke.color;
    }
    if !enabled {
        text = weak;
        weak = weak.gamma_multiply(0.7);
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    let pad = 10.0;
    let gap = 24.0;
    let y = rect.center().y;
    let painter = ui.painter_at(rect);
    if !a.icon.is_empty() {
        let at = egui::pos2(rect.left() + pad, y);
        let icons = egui::FontId::new(16.0, theme::icons());
        painter.text(at, egui::Align2::LEFT_CENTER, a.icon, icons, text);
    }
    // The shortcut flush right, the category in its column before it.
    let key_left = rect.right() - pad - columns.1;
    if let Some(k) = actions::shown_key(ui.ctx(), a) {
        let at = egui::pos2(rect.right() - pad, y);
        let key = actions::key_text(ui.ctx(), &k);
        painter.text(at, egui::Align2::RIGHT_CENTER, key, font.clone(), weak);
    }
    let cat_left = key_left - if columns.1 > 0.0 { gap } else { 0.0 } - columns.0;
    let at = egui::pos2(cat_left, y);
    let category = menu::category(a.act);
    painter.text(at, egui::Align2::LEFT_CENTER, category, font.clone(), weak);
    // The name after its submenu's, in the weak colour, cut short with … if it would reach
    // the category.
    let left = rect.left() + pad + 26.0;
    let mut job = egui::text::LayoutJob::default();
    let part = |colour| egui::TextFormat::simple(font.clone(), colour);
    if let Some(sub) = menu::submenu(a.act) {
        job.append(&format!("{sub} › "), 0.0, part(weak));
    }
    job.append(a.label, 0.0, part(text));
    job.wrap = egui::text::TextWrapping::truncate_at_width((cat_left - gap - left).max(0.0));
    let galley = ui.painter().layout_job(job);
    let at = egui::pos2(left, y - galley.size().y / 2.0);
    painter.galley(at, galley, text);
    r
}

use menu::file_name;

/// The spelling languages' names, in the Language menu's order, and which is chosen.
fn language_names(ctx: &egui::Context) -> (Vec<String>, usize) {
    let (langs, i) = crate::spell::languages(ctx);
    (langs.into_iter().map(|l| l.name).collect(), i)
}

/// A tab whose document could not be shown: what happened, and ways out that don't
/// need the pages drawn.
fn broken_state(ui: &mut egui::Ui, why: &str, acts: &mut Vec<Act>) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() / 3.0);
        ui.heading("This document can't be shown");
        ui.add_space(8.0);
        ui.label(why);
        ui.weak("Your other tabs are not affected. Changes made here can still be saved.");
        ui.add_space(16.0);
        if ui.button("Save a copy…").clicked() {
            acts.push(Act::SaveAs);
        }
        if ui.button("Close this tab").clicked() {
            acts.push(Act::CloseTab);
        }
    });
}

/// The window with no document: a card to open a PDF or start from images. The card
/// is a drop target and is clickable as a whole; it lights up while files are dragged
/// over the window.
/// The locale whose region sets a new document's paper: on Linux and the BSDs the paper's
/// own setting, in POSIX's order (`LC_ALL`, `LC_PAPER`, `LANG`); elsewhere, and when none
/// is set, the system's language setting, which names the region on Windows and macOS.
/// The units of the system's region, for lengths until others are chosen (#242): on Linux
/// its measurement locale's. Asked once. Tests measure in points, as before, whatever the
/// computer's region.
#[cfg(not(test))]
fn region_units() -> crate::units::Unit {
    static UNITS: std::sync::OnceLock<crate::units::Unit> = std::sync::OnceLock::new();
    *UNITS.get_or_init(|| {
        #[cfg(all(unix, not(target_os = "macos")))]
        for name in ["LC_ALL", "LC_MEASUREMENT", "LANG"] {
            if let Some(v) = std::env::var(name).ok().filter(|v| !v.is_empty()) {
                return limarepdf_core::units_for(Some(&v));
            }
        }
        limarepdf_core::units_for(sys_locale::get_locale().as_deref())
    })
}

#[cfg(test)]
fn region_units() -> crate::units::Unit {
    crate::units::Unit::Pt
}

/// The paper of the system's region, Letter or A4, as a new document takes it (NEW-09): what
/// Resize pages offers first (#248).
pub(crate) fn local_paper() -> (f32, f32) {
    limarepdf_core::print::new_document_size(paper_locale().as_deref())
}

fn paper_locale() -> Option<String> {
    #[cfg(all(unix, not(target_os = "macos")))]
    for name in ["LC_ALL", "LC_PAPER", "LANG"] {
        if let Some(v) = std::env::var(name).ok().filter(|v| !v.is_empty()) {
            return Some(v);
        }
    }
    sys_locale::get_locale()
}

fn empty_state(ui: &mut egui::Ui, recent: &[&PathBuf], acts: &mut Vec<Act>) {
    let dragging = ui.input(|i| !i.raw.hovered_files.is_empty());
    let room = ui.max_rect();
    // Up to five recent files under the buttons, with a heading.
    let shown = recent.len().min(5);
    let extra = if shown > 0 {
        36.0 + 30.0 * shown as f32
    } else {
        0.0
    };
    let size = egui::vec2(440.0, 342.0 + extra).min(room.size() - egui::vec2(32.0, 32.0));
    let card = egui::Rect::from_center_size(room.center(), size.max(egui::vec2(1.0, 1.0)));
    let id = egui::Id::unique("empty-card");
    // A click anywhere on it opens a file; the keyboard has Open PDF… for that, so the
    // card is no stop for Tab or F6 of its own.
    let r = ui
        .interact(card, id, egui::Sense::CLICK)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let v = ui.visuals();
    let accent = theme::accent(v.dark_mode);
    // Lit while the pointer is anywhere on the card: the buttons inside take the hover
    // from the card, so `r.hovered()` would flicker as the pointer crosses them.
    let stroke = if dragging || ui.rect_contains_pointer(card) {
        egui::Stroke::new(2.0, accent)
    } else {
        egui::Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color)
    };
    let inside = egui::StrokeKind::Inside;
    ui.painter().rect(card, 12, v.panel_fill, stroke, inside);

    let layout = egui::Layout::top_down(egui::Align::Center);
    let inner = card.shrink(24.0);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(layout));
    ui.add_space(8.0);
    ui.label(theme::icon(icon::FILE_PDF).size(44.0).color(accent));
    ui.add_space(8.0);
    let heading = if dragging {
        "Drop to open"
    } else {
        "Open a PDF to get started"
    };
    ui.heading(heading);
    ui.add_space(16.0);
    let open = theme::primary_button("Open PDF…").min_size(egui::vec2(180.0, 32.0));
    if ui.add(open).clicked() {
        acts.push(Act::Open);
    }
    ui.add_space(4.0);
    // As Word's start screen offers Blank document.
    let blank = egui::Button::new("New blank document").min_size(egui::vec2(180.0, 28.0));
    if ui.add(blank).clicked() {
        acts.push(Act::NewBlank);
    }
    ui.add_space(4.0);
    let images = egui::Button::new("Make a PDF from images…").min_size(egui::vec2(180.0, 28.0));
    let images = ui
        .add(images)
        .on_hover_text("Turn photos or scanned pages into a new PDF");
    if images.clicked() {
        acts.push(Act::NewFromImages);
    }
    if shown > 0 {
        ui.add_space(16.0);
        ui.label(egui::RichText::new("Recent").family(theme::semibold()));
        ui.add_space(4.0);
        for (i, path) in recent.iter().take(shown).enumerate() {
            // The name, not the icon, is the part that shrinks: cut short with "…".
            // The growing space after it keeps the rows left-aligned.
            let label = file_name(path);
            let name = label.clone().atom_shrink(true);
            let glyph = theme::icon(icon::FILE_PDF).size(14.0);
            let row = egui::Button::new((glyph, name, egui::Atom::grow()))
                .truncate()
                .frame_when_inactive(false)
                .min_size(egui::vec2(ui.available_width(), 26.0));
            let tip = path.display().to_string();
            let r = ui.add(row);
            dlg::set_name(&r, &label);
            if r.on_hover_text(tip).clicked() {
                acts.push(Act::OpenRecent(i));
            }
        }
    }
    ui.add_space(16.0);
    ui.weak("or drop PDF and image files anywhere in this window");
    let keys = |a: Act| {
        let k = actions::get(a).keys[0];
        actions::key_text(ui.ctx(), &k)
    };
    ui.weak(format!(
        "{} to open  ·  {} for all commands",
        keys(Act::Open),
        keys(Act::Palette)
    ));
    ui.add_space(10.0);
    about::made_in_canada(&mut ui, "start-canada", true);
    if r.clicked() {
        acts.push(Act::Open);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // On Wayland, frames go to the screen without waiting for it, which may never take
        // them (BUG-42).
        crate::present::set(frame);
        // Tab with a form field's ring on is the form's, before any widget takes it (#401).
        if let Some(t) = self.tabs.get(self.active) {
            t.ed.form.hold_tab(&ctx);
        }
        self.poll_loads(&ctx);
        self.remove_now(&ctx);
        // Interface text the interface's own fonts can't draw (Chinese, Japanese, Korean,
        // emoji) in installed fonts, found on another thread at start (ENH-33).
        crate::typing_fonts::interface_fallback(&ctx);
        self.spelling_frame(&ctx);
        // Back from another app, which may have changed the files open here.
        let focused = ctx.input(|i| i.focused);
        if focused && !self.focused {
            self.check_disk(&ctx, None);
            // The desktop's accent may have changed meanwhile, too.
            self.read_accent(&ctx);
        }
        self.focused = focused;
        if let Some(Ok(accent)) = self.accent_read.as_ref().map(|rx| rx.try_recv()) {
            self.accent_read = None;
            if self.settings.accent == Accent::Desktop {
                theme::set_accent(&ctx, accent);
            }
        }
        self.recovery_tick(&ctx);
        // Page colours follow the setting and, when automatic, the app's theme.
        let colours = self.colours(&ctx);
        for t in &mut self.tabs {
            t.set_colours(colours);
        }
        // Words selected with the read tool, ready for the inspector to restyle; a comment
        // selected and gone let go (#465).
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.guarded(|t| t.ed.sync_chosen(&t.pdf));
            t.let_go_of_gone();
        }
        // Where the choosers the editor, inspector and signing window open start (#464).
        let folder = self.settings.folder.as_deref();
        let start = Self::start_folders(self.tabs.get(self.active), folder);
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(CHOOSER_START), start));

        // Files dropped onto the window.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        let (data, dropped): (Vec<_>, Vec<_>) = dropped.into_iter().partition(|p| is_form_data(p));
        let (mut images, pdfs): (Vec<_>, Vec<_>) = dropped.into_iter().partition(|p| is_image(p));
        for p in pdfs {
            self.spawn_open(&ctx, p, None, None);
        }
        if !images.is_empty() {
            images.sort();
            self.new_from_images(&ctx, &images);
        }
        if !data.is_empty() {
            self.drop_form_data(&ctx, &data);
        }
        self.open_incoming(&ctx);
        // The system asking to quit (on a Mac, the app menu's Quit, ⌘Q, the Dock's Quit):
        // as Quit, asking about unsaved work first (#437).
        if self.incoming.take_quit() {
            self.quit(&ctx);
        }

        // Guard against closing the window with unsaved work.
        let quit = ctx.input(|i| i.viewport().close_requested()) && !self.quit_ok;
        if quit {
            self.ask_stopping_again();
        }
        if quit && self.quit_waits() {
            // A save being written, a job writing files or printing, or signing ends first;
            // then quitting goes on as usual (PB-88).
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.wait_for_saves(AfterSave::Quit);
        } else if let Some(q) = quit
            .then(|| self.stop_question(false).or_else(|| self.quit_question()))
            .flatten()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // Asked first: a question open comes back after Cancel.
            let open = std::mem::replace(&mut self.dialog, q);
            if !matches!(open, Dialog::None) && !open.quitting() {
                self.waiting.push_front(open);
            }
        }

        // The window's size, saved when the app closes; not while minimized or full screen.
        let (size, maximized, hidden, monitor) = ctx.input(|i| {
            let v = i.viewport();
            let size = window_size(i);
            let hidden = v.minimized == Some(true) || v.fullscreen == Some(true);
            (size, v.maximized, hidden, v.monitor_size)
        });
        if !hidden {
            let maximized = maximized.unwrap_or(self.settings.window_maximized);
            self.settings.keep_window(Some([size.x, size.y]), maximized);
            // A size kept on a bigger monitor is fitted to this one, once it is known.
            if let (false, false, Some(monitor)) = (self.fitted, maximized, monitor) {
                self.fitted = true;
                let fit = size.min(monitor);
                if fit != size && fit.x > 0.0 && fit.y > 0.0 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(fit));
                }
            }
        }

        // Narrow windows fold the panels away for now; they come back with room, unless the
        // user closed them (see `Panel`).
        let width = ctx.content_rect().width();
        self.side.set_narrow(width < SIDE_NARROW_WIDTH);
        self.inspector.set_narrow(width < NARROW_WIDTH);

        // F6's regions are found again as the window is drawn. A click in the tab in front
        // ends what F6 left waiting on its page, as does the typing getting the keyboard
        // back or ending; the ring on the page goes once anything takes it.
        self.regions.begin();
        let pressed = ctx.input(|i| i.pointer.any_pressed());
        let focused = ctx.memory(|m| m.focused());
        if pressed || focused.is_some() {
            self.regions.ring = false;
        }
        // Typing open on the page of a tab sent behind waits there, as for F6, and has the
        // keyboard again once its tab is back in front, as a word processor's document does.
        let front = self.tabs.get(self.active).map(|t| t.id);
        let switched = front != self.front;
        let behind = self.front.filter(|_| switched);
        if let Some(t) = self.tabs.iter_mut().find(|t| Some(t.id) == behind) {
            if let Some(id) = t.ed.typing_id() {
                t.ed.parked = Some(Parked::Typing(id));
            }
        }
        self.front = front;
        for (i, t) in self.tabs.iter_mut().enumerate() {
            let back = matches!(t.ed.parked, Some(Parked::Typing(id))
                if focused == Some(id) || t.ed.typing_id() != Some(id));
            if back || (pressed && i == self.active) {
                t.ed.parked = None;
            }
        }
        let waiting = matches!(self.tabs.get(self.active), Some(t) if t.ed.parked.is_some());
        if switched && waiting {
            self.keys_to_page(&ctx, focused);
        }

        // Undo and Redo in the commands act on the typing in the text box with the keyboard,
        // as Ctrl+Z and Ctrl+Y do there: a click on them leaves the keyboard in it, and the
        // key goes to it on the next frame, before anything else sees that frame's input. A
        // paragraph's frame's handle with the keyboard is part of its typing.
        let on_edge = (self.tabs.get(self.active)).is_some_and(|t| t.ed.edge_held(&ctx));
        // In Replace with just after a replacement, they are the document's (#447).
        let replaced = (self.tabs.get(self.active)).is_some_and(|t| t.replaced_in_box(&ctx));
        let in_box = (ctx.text_edit_focused() || on_edge) && !replaced;
        self.undo_held = in_box
            && ctx.input(|i| {
                let at = i.pointer.press_origin().or(i.pointer.latest_pos());
                (i.pointer.any_pressed() || i.pointer.any_released())
                    && at.is_some_and(|p| self.undo_buttons.iter().any(|r| r.contains(p)))
            });
        let surrender = if self.undo_held {
            egui::SurrenderFocusOn::Never
        } else {
            egui::SurrenderFocusOn::Clicks
        };
        ctx.options_mut(|o| o.input_options.surrender_focus_on = surrender);
        if let Some(a) = self.undo_in_box.take().filter(|_| in_box) {
            let modifiers = match a {
                Act::Redo => egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                _ => egui::Modifiers::COMMAND,
            };
            ctx.input_mut(|i| {
                i.events.push(egui::Event::Key {
                    key: Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                });
            });
        }

        // Before anything sees this frame's keys: a text box that has just got the keyboard
        // starts with nothing to undo.
        let before = self.keyboard;
        // A box the keyboard comes back to, with nothing kept in the document since it left
        // (the tab's revision), keeps its typing's history (ENH-32). A new note or text box
        // has its page's box: one typed and let go never lends its history to the next.
        let doc = self.tabs.get(self.active).map(|t| (t.id, t.revision));
        let now = ctx.memory(|m| m.focused());
        if let (Some(id), Some((tab, revision))) = (before.filter(|_| now != before), doc) {
            self.left_box = Some((id, tab, revision));
        }
        let left = self.left_box;
        let new_box = |id| self.tabs.get(self.active).is_some_and(|t| t.ed.new_box(id));
        let kept = |id| doc.is_some_and(|(t, r)| left == Some((id, t, r))) && !new_box(id);
        self.keyboard = page_text::fresh_history(&ctx, before, kept);
        // Esc in a box of the band or the inspector (the font size, say), with typing open
        // on the page, drops what was typed in the box and goes back to the typing, as in a
        // word processor, rather than ending it.
        let typing = self.tabs.get(self.active).and_then(|t| t.ed.typing_id());
        let in_box = before
            .is_some_and(|id| Some(id) != typing && egui::TextEdit::load_state(&ctx, id).is_some());
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        self.esc_to_typing = esc && in_box && typing.is_some();
        if self.esc_to_typing {
            self.tabs[self.active].ed.refocus_typing();
        }
        self.shortcuts(&ctx);
        // Setting the crop: Enter ends it, unless the keyboard is on a control (a margin
        // being typed takes its Enter) or a question is open.
        let free = ctx.memory(|m| m.focused()).is_none() && matches!(self.dialog, Dialog::None);
        let enter = free && ctx.input(|i| i.key_pressed(Key::Enter));
        let t = self.tabs.get_mut(self.active);
        if let Some(t) = t.filter(|t| enter && t.crop_view()) {
            t.end_crop();
        } else if let Some(t) = self.tabs.get_mut(self.active).filter(|_| enter) {
            // So with a picture being cropped (#239).
            t.ed.end_picture_crop();
        }
        // Paragraph editing, snapping and the looks new form fields are given as the app has
        // them, in every tab (a tab opened since too); the fields numbered where the Form
        // fields view is shown.
        let side = self.side.shown();
        // The units every length box and the rulers show, and the grid snapped to (#242).
        crate::units::set(&ctx, self.units());
        // The look new redaction marks are given, and the code lists of your own (#253), lent
        // to every tab too: their marks are made outside the inspector as well. So are the
        // patterns of your own (#254), less one removed from Search results' menu.
        self.settings.find_redact_family();
        let removed: Vec<String> = (self.tabs.iter_mut())
            .filter_map(|t| t.remove_pattern.take())
            .collect();
        if !removed.is_empty() {
            let mine = &mut self.settings.patterns;
            mine.retain(|p| !removed.contains(&p.name));
            self.settings.save();
        }
        let s = &self.settings;
        let grid = (s.grid && s.snap_grid).then(|| self.grid());
        for t in &mut self.tabs {
            t.ed.paragraphs = self.settings.paragraphs;
            t.ed.snap = self.settings.snap;
            t.ed.grid = grid;
            t.ed.numbering = side && t.side == Side::FormFields;
            if t.ed.new_looks != self.settings.field_looks {
                t.ed.new_looks.clone_from(&self.settings.field_looks);
            }
            if t.ed.redact_look != self.settings.redact_look {
                t.ed.redact_look.clone_from(&self.settings.redact_look);
            }
            if t.ed.redact_codes != self.settings.redact_codes {
                t.ed.redact_codes.clone_from(&self.settings.redact_codes);
            }
            if t.own_patterns != self.settings.patterns {
                t.own_patterns.clone_from(&self.settings.patterns);
                // A pattern removed is no longer ticked; one of the same name added later
                // starts unticked.
                let names: Vec<&String> = t.own_patterns.iter().map(|p| &p.name).collect();
                t.own_ticked.retain(|n| names.contains(&n));
            }
        }
        self.type_over(&ctx);
        self.clipboard(&ctx);

        let mut acts: Vec<Act> = Vec::new();
        let has = !self.tabs.is_empty();
        let c = self.state(&ctx);
        // Recent files that still exist, for the menu and the start screen. Copied, so
        // the frame can change the app while showing them.
        let recent_files: Vec<PathBuf> = self.recent.existing().into_iter().cloned().collect();
        let recent: Vec<&PathBuf> = recent_files.iter().collect();

        // A document command's button in the commands' row: its icon and label, or its icon
        // alone, named; its label, shortcut and hint as the tooltip; pressed while a panel it
        // shows is (Minimal's). Returns where it is.
        let quick =
            |ui: &mut egui::Ui, act: Act, glyph: &str, label: Option<&str>, acts: &mut Vec<Act>| {
                let a = actions::get(act);
                let glyph = theme::icon(glyph).size(16.0);
                let on = a.checked.map(|f| f(&c));
                let b = match label {
                    Some(label) => egui::Button::new((glyph, label)),
                    None => egui::Button::new(glyph),
                }
                .frame_when_inactive(on == Some(true))
                .min_size(egui::vec2(28.0, 28.0));
                let b = match on {
                    Some(on) => b.selected(on),
                    None => b,
                };
                let enabled = (a.enabled)(&c);
                let r = ui.add_enabled(enabled, b);
                let name = a.label.trim_end_matches('…');
                r.widget_info(|| match on {
                    Some(on) => egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name),
                    None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, name),
                });
                let tip = tooltip(ui.ctx(), a);
                let at = r.rect;
                if r.on_hover_text(tip.as_str())
                    .on_disabled_hover_ui(|ui| actions::greyed_tip(ui, a, &c))
                    .clicked()
                {
                    acts.push(act);
                }
                at
            };
        // The saved signatures for Fill and sign's menu.
        let sign_menu = self
            .tabs
            .get_mut(self.active)
            .map(|t| t.ed.sign.menu(&ctx, &self.settings.sign));

        // The tab whose close button was clicked, closed at the end of the frame: the rest
        // of it is drawn for the tabs as they were (`has`, `c`).
        let mut close = None;
        // The interface's switch at the tab strip's right end (ENH-45; the user's place,
        // 2026-11-03, the nearest to the window's own buttons): the tabs share the rest. On
        // the start screen too, alone in the strip, so it never moves.
        let mut switch = None::<egui::Response>;
        let switch_room = self.switch_width.unwrap_or(100.0) + TAB_GAP;
        let tabs = egui::Panel::top("tabs")
            .frame(theme::tabs_frame(ui.style()))
            .show_separator_line(false)
            .show(ui, |ui| {
                regions::name(ui, Region::Tabs);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let room = (ui.available_width() - switch_room).max(0.0);
                    let size = egui::vec2(room, TAB_HEIGHT);
                    let strip = ui.allocate_ui(size, |ui| tab_strip(ui, &self.tabs, self.active));
                    let (pick, x) = strip.inner;
                    if let Some(i) = pick {
                        self.active = i;
                    }
                    close = x;
                    let end = egui::Layout::right_to_left(egui::Align::Center);
                    ui.with_layout(end, |ui| {
                        switch = Some(interface_switch(ui, c.minimal));
                    });
                });
            });
        self.regions.add(Region::Tabs, tabs.response.rect);
        let width = switch.as_ref().map(|r| r.rect.width());
        if width.is_some_and(|w| self.switch_width.is_none_or(|was| (was - w).abs() > 0.5)) {
            self.switch_width = width;
            ctx.request_discard("the interface's switch measured");
        }

        // The commands (ENH-38), below the tabs: one row of the document's own commands as
        // icons (the File menu with every command, Open, Save, Undo, Redo), the band's names,
        // and Print and the button for compact commands at the right (the user's layout,
        // 2026-10-27, for a shorter window top); under it the chosen band's groups, compact
        // when chosen or while the window is short. (The file's name is on its tab and in
        // the window's title.) The Minimal interface (ENH-45) has the one row alone: the
        // side panel beside the File menu, and Find, Tools and the inspector by Print,
        // in place of the band's names; no band. Without room for its commands, the least
        // needed go under More ([`MORE_ORDER`]); the File menu and Tools always show.
        let short = ctx.content_rect().height() < SHORT_HEIGHT;
        let compact = c.compact || short;
        let minimal = c.minimal;
        let room = ctx.content_rect().width();
        let label = |text: &'static str| (room >= 560.0).then_some(text);
        let active = self.active;
        let chosen = &mut self.band;
        let right_last = &mut self.commands_right;
        let undo_buttons = &mut self.undo_buttons;
        let tools_last = &mut self.tools_width;
        let file_button = &mut self.file_button;
        // Tools' All commands, picked last frame: the File menu opens where it always is.
        if std::mem::take(&mut self.open_file_menu) {
            if let Some(id) = *file_button {
                egui::Popup::open_id(&ctx, id.with("popup"));
            }
        }
        let mut all_commands = false;
        let mut tools_at = None::<egui::Rect>;
        let mut tab = self.tabs.get_mut(active);
        let commands = egui::Panel::top("commands")
            .frame(theme::commands_frame(ui.style()))
            .show(ui, |ui| {
                let name = match has && !minimal {
                    true => format!("{} commands", chosen.name()),
                    false => "Commands".into(),
                };
                regions::name_as(ui, egui::accesskit::Role::Toolbar, &name);
                let row = egui::Margin {
                    left: 10,
                    right: 10,
                    top: 4,
                    bottom: 0,
                };
                let mut toggled = false;
                egui::Frame::new().inner_margin(row).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let folded = match minimal {
                            true => more_folded(ui.available_width(), tools_last.unwrap_or(72.0)),
                            false => 0,
                        };
                        let more = &MORE_ORDER[..folded];
                        let shown = |a: Act| !more.contains(&a);
                        let file = egui::Button::new(theme::icon(icon::LIST).size(16.0))
                            .frame_when_inactive(false)
                            .min_size(egui::vec2(28.0, 28.0));
                        let r = egui::containers::menu::MenuButton::from_button(file)
                            .ui(ui, |ui| menu::show(ui, &c, &recent, &mut acts))
                            .0;
                        *file_button = Some(r.id);
                        r.on_hover_text("File: every command, by kind")
                            .widget_info(|| named("File"));
                        if minimal && shown(Act::ToggleSide) {
                            quick(ui, Act::ToggleSide, icon::SIDEBAR_SIMPLE, None, &mut acts);
                        }
                        for (act, glyph) in [
                            (Act::Open, icon::FOLDER_OPEN),
                            (Act::Save, icon::FLOPPY_DISK),
                        ] {
                            if shown(act) {
                                quick(ui, act, glyph, None, &mut acts);
                            }
                        }
                        let history = [
                            (Act::Undo, icon::ARROW_U_UP_LEFT),
                            (Act::Redo, icon::ARROW_U_UP_RIGHT),
                        ];
                        let undo_shown = history.iter().any(|&(a, _)| shown(a));
                        if undo_shown {
                            divider(ui);
                        }
                        *undo_buttons = (history.into_iter())
                            .filter(|&(a, _)| shown(a))
                            .map(|(a, glyph)| quick(ui, a, glyph, None, &mut acts))
                            .collect();
                        if undo_shown {
                            divider(ui);
                        }
                        // The names, leaving room for the controls at the right as they
                        // were last drawn; then those, in reading order.
                        let right = right_last.unwrap_or(110.0);
                        if has && !minimal {
                            let names = (ui.available_width() - right - 8.0).max(0.0);
                            ui.scope(|ui| {
                                ui.set_max_width(names);
                                band::names(ui, chosen);
                            });
                        }
                        let end = egui::Layout::right_to_left(egui::Align::Center);
                        ui.with_layout(end, |ui| {
                            let width = dlg::reading_order(ui, *right_last, |ui| {
                                if minimal && shown(Act::Find) {
                                    let find = label("Find");
                                    quick(ui, Act::Find, icon::MAGNIFYING_GLASS, find, &mut acts);
                                }
                                if minimal {
                                    let r = tools_button(ui, |ui| {
                                        let mut font = |_: &mut egui::Ui| {};
                                        let mut parts = band::Parts {
                                            c: &c,
                                            sign: sign_menu.as_ref(),
                                            font: &mut font,
                                            compact: false,
                                        };
                                        all_commands = band::tools(ui, &mut parts, &mut acts);
                                    });
                                    *tools_last = Some(r.rect.width());
                                    tools_at = Some(r.rect);
                                }
                                if minimal && shown(Act::ToggleInspector) {
                                    let glyph = icon::SLIDERS_HORIZONTAL;
                                    quick(ui, Act::ToggleInspector, glyph, None, &mut acts);
                                }
                                if shown(Act::Print) {
                                    let print = label("Print");
                                    quick(ui, Act::Print, icon::PRINTER, print, &mut acts);
                                }
                                if !more.is_empty() {
                                    more_button(ui, more, &c, &mut acts);
                                }
                                if has && !minimal {
                                    toggled = band::compact_toggle(ui, compact, short);
                                }
                            });
                            *right_last = Some(width);
                        });
                    });
                });
                if toggled {
                    acts.push(Act::ToggleCompact);
                }
                // A click on the interface's switch, in the tab strip, leaves the typing open,
                // as the band's Font group's do; so does one on Tools, whose Paragraph switches
                // the line being edited, as the band's does (its other commands end the typing
                // themselves, choosing a tool).
                let keep: Vec<egui::Rect> =
                    (switch.iter().map(|r| r.rect)).chain(tools_at).collect();
                let Some(t) = tab.as_deref_mut().filter(|_| !minimal) else {
                    return keep;
                };
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        let mut font = |ui: &mut egui::Ui| {
                            t.guarded(|t| t.ed.font_band(ui, compact));
                        };
                        let mut parts = band::Parts {
                            c: &c,
                            sign: sign_menu.as_ref(),
                            font: &mut font,
                            compact,
                        };
                        [band::show(ui, *chosen, &mut parts, &mut acts), keep].concat()
                    })
                    .inner
            });
        if let Some(t) = tab {
            t.ed.keep_typing = commands.inner;
        }
        self.regions.add(Region::Commands, commands.response.rect);
        if all_commands {
            self.open_file_menu = true;
            ctx.request_repaint();
        }
        if switch.as_ref().is_some_and(egui::Response::clicked) {
            acts.push(Act::ToggleMinimal);
        }
        self.hand_on_keyboard(&ctx, switch.map(|r| r.id));

        // The status bar: what is selected or the tool in use, and messages, at the left;
        // the page, Show planned features and the zoom at the right.
        let status = egui::Panel::bottom("status")
            .frame(theme::bar_frame(ui.style()))
            .show(ui, |ui| {
                regions::name(ui, Region::Status);
                let t = self.tabs.get(self.active);
                let busy = self.busy_sign();
                let removing = self.removing.as_ref().map(Removing::sign);
                let quitting = self.quit_sign();
                let tasks = self.task_sign();
                // Detect fields under way (#234), or Gather form data (#428): how far it has
                // come, and its Cancel.
                let detecting = (self.detecting.as_ref())
                    .map(|d| (d.said(), d.stop.clone(), "Cancel detecting fields"))
                    .or_else(|| {
                        let g = self.gathering.as_ref()?;
                        Some((g.said(), g.stop.clone(), "Cancel gathering form data"))
                    });
                let muted = theme::muted(ui.visuals().dark_mode);
                let small = |text: &str| egui::RichText::new(text).size(12.0).color(muted);
                let status = |ui: &mut egui::Ui| {
                    let mut said = Vec::new();
                    // A line or paragraph edited on the page: how much the typing can change.
                    if t.is_some_and(|t| t.ed.editing_paragraph()) {
                        said.push("Editing a paragraph".into());
                    } else if t.is_some_and(|t| t.ed.editing_line()) {
                        said.push("Editing one line".into());
                    } else if let Some(n) = t.and_then(Tab::cropping) {
                        // Setting the crop: what is cropped, and the way out.
                        let pages = if n == 1 { "page" } else { "pages" };
                        said.push(format!(
                            "Cropping {n} {pages}: click away or press Esc to finish"
                        ));
                    } else if t.is_some_and(|t| t.ed.picture_crop().is_some()) {
                        said.push("Cropping a picture: click away or press Esc to finish".into());
                    } else if let Some(t) = t.filter(|t| t.ed.owns_panel()) {
                        said.push(t.ed.heading());
                    }
                    if t.is_some_and(|t| t.encryption.is_some()) {
                        said.push("Will be encrypted on save".into());
                    }
                    // While quitting waits for a job, that is what it says, in place of the
                    // job's own "Split into files…".
                    if let Some(text) = &quitting {
                        ui.add(egui::Spinner::new().size(12.0));
                        said.push(text.clone());
                    } else if let Some((text, ..)) = &detecting {
                        ui.add(egui::Spinner::new().size(12.0));
                        said.push(text.clone());
                    } else {
                        // A task running, beside the messages said meanwhile, which never
                        // take its place (#458).
                        if let Some(text) = &tasks {
                            ui.add(egui::Spinner::new().size(12.0));
                            said.push(text.clone());
                        }
                        if !self.status.is_empty() {
                            said.push(self.status.clone());
                        }
                    }
                    // The busy sign while a save is written.
                    if let Some((n, text)) = &busy {
                        ui.add(egui::Spinner::new().size(12.0));
                        said.push(text.clone());
                        timing::once("save shown", || n.to_string());
                    }
                    // The busy sign while redactions or hidden information are removed.
                    if let Some((n, text)) = removing {
                        ui.add(egui::Spinner::new().size(12.0));
                        said.push(text.into());
                        timing::once("removal shown", || n.to_string());
                    }
                    ui.label(small(&said.join(" · ")));
                    if let Some((_, stop, name)) = &detecting {
                        let (on, name) = (!stop.load(Ordering::Relaxed), *name);
                        let r = ui.add_enabled(on, egui::Button::new(small("Cancel")).small());
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, name));
                        if r.clicked() {
                            stop.store(true, Ordering::Relaxed);
                        }
                    }
                };
                let last = &mut self.status_width;
                let grid_zoom = self.settings.organise_zoom;
                let show_planned = &mut self.settings.show_planned;
                let mut planned_changed = false;
                let (typed, select) = (&mut self.page_box, &mut self.page_box_select);
                let mut asked = None;
                let view = |ui: &mut egui::Ui| {
                    let Some(t) = t else { return };
                    *last = Some(dlg::reading_order(ui, *last, |ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        let count = t.page_count();
                        let chosen = t.ed.selection.pages().map_or(0, |s| s.len());
                        match (t.organising(), chosen) {
                            // Organise: the pages, and those selected.
                            (true, 0) if count == 1 => _ = ui.label(small("1 page")),
                            (true, 0) => _ = ui.label(small(&format!("{count} pages"))),
                            (true, m) => {
                                _ = ui.label(small(&format!("{m} of {count} pages selected")))
                            }
                            _ => asked = page_box(ui, t, typed, select),
                        }
                        // Minimal has no Planned controls to show (ENH-45); the setting stays
                        // under View.
                        if !c.minimal {
                            let text = small("Show planned features");
                            let r = ui.add(egui::Checkbox::new(show_planned, text));
                            planned_changed = r.changed();
                            r.on_hover_text(actions::get(Act::TogglePlanned).hint);
                        }
                        view_buttons(ui, t.organising(), &mut acts);
                        if c.minimal && !t.organising() {
                            view_choices(ui, &c, &mut acts);
                        }
                        let zoom = if t.organising() { grid_zoom } else { t.zoom };
                        zoom_bar(ui, zoom, t.organising(), &c, &mut acts);
                    }));
                };
                egui::Sides::new()
                    .shrink_left()
                    .truncate()
                    .show(ui, status, view);
                if planned_changed {
                    self.settings.save();
                }
                // A page typed in the page box (#453): gone to, its own word that a page
                // typed before wasn't there gone too (the click-through's find), or why not said.
                match asked {
                    Some(Ok(p)) => {
                        self.tabs[self.active].go_to(p);
                        if self.status.starts_with(NO_PAGE) {
                            self.status.clear();
                        }
                    }
                    Some(Err(said)) => self.status = said,
                    None => {}
                }
            });
        self.regions.add(Region::Status, status.response.rect);

        // The strip at the window's left edge: an icon for each of the side panel's views.
        // Clicking another view opens it; clicking the one open folds the panel away, and
        // again brings it back (the user chose the strip over tabs in the panel, 2026-10-27:
        // it stays when the panel is closed or folded away by a narrow window).
        if has {
            let t = &self.tabs[self.active];
            // While organising, the grid shows the pages: the Pages view folds away.
            let open = self.side.shown() && !(t.organising() && t.side == Side::Pages);
            let mut pick = None;
            let strip = egui::Panel::left("nav-rail")
                .resizable(false)
                .exact_size(RAIL_WIDTH)
                .show(ui, |ui| {
                    regions::name(ui, Region::Navigation);
                    ui.vertical_centered(|ui| {
                        ui.add_space(6.0);
                        for (side, act, name) in SIDE_VIEWS {
                            let on = open && t.side == side;
                            let glyph = theme::icon(actions::get(act).icon).size(18.0);
                            let b = egui::Button::new(glyph)
                                .selected(on)
                                .frame_when_inactive(on)
                                .min_size(egui::vec2(28.0, 28.0));
                            let r = ui.add(b);
                            r.widget_info(|| {
                                egui::WidgetInfo::selected(egui::Role::Button, true, on, name)
                            });
                            if r.on_hover_text(name).clicked() {
                                pick = Some(side);
                            }
                        }
                    });
                });
            self.regions.add(Region::Navigation, strip.response.rect);
            if let Some(side) = pick {
                if open && t.side == side {
                    self.side.set_open(false);
                    self.keep_panels();
                } else if side == Side::Pages {
                    acts.push(Act::PagesView);
                } else {
                    self.show_view(side);
                }
            }
        }

        // The side panel, beside the strip: pages first, folded away while organising.
        let t = self.tabs.get(self.active);
        let grid = t.is_some_and(|t| t.organising() && t.side == Side::Pages);
        if has && self.side.shown() && !grid {
            let active = self.active;
            let (panel, width) = side_panel(self.tabs[active].side);
            let given = self.settings.panel_widths.get(panel).copied();
            let width = given.unwrap_or(width);
            panels::edge_keys(ui, panel, true);
            let side = egui::Panel::left(panel)
                .resizable(true)
                .default_size(width)
                .min_size(panels::NARROWEST)
                .show(ui, |ui| {
                    let t = &mut self.tabs[active];
                    let heading = side_name(t.side);
                    regions::name_as(ui, egui::accesskit::Role::Navigation, heading);
                    // As wide as it was made, whatever the view holds: egui narrows a panel
                    // to its contents, such as one short line wrapped.
                    ui.set_min_width(ui.available_width());
                    ui.add_space(4.0);
                    let label = match t.side {
                        Side::Pages => format!("{heading} · {}", t.page_count()),
                        _ => heading.to_string(),
                    };
                    let muted = theme::muted(ui.visuals().dark_mode);
                    ui.label(egui::RichText::new(label).size(12.0).color(muted));
                    ui.add_space(4.0);
                    t.guarded(|t| match t.side {
                        Side::Pages => t.show_thumbs(ui, &c),
                        Side::Bookmarks => t.show_outline(ui),
                        Side::Comments => t.show_comments(ui),
                        Side::FormFields => t.show_form_fields(ui),
                        Side::Spelling => t.show_spelling(ui),
                        Side::Signatures => t.show_signatures(ui),
                        Side::Search => acts.extend(t.show_results(ui, &c)),
                    });
                });
            panels::edge_shown(ui, panel, "Side panel width");
            let held = panels::edge_held(ui, panel);
            self.keep_width(panel, side.response.rect.width(), held);
            self.regions.add(Region::Navigation, side.response.rect);
        }

        // The inspector: the editor's section for a selected object or words or a tool
        // that adds content; otherwise the selected pages or the document.
        // Docked, the selection's buttons head the panel, with one to float them again.
        // Collapsed, it is a strip at the right edge: a button that brings the panel back,
        // the docked buttons, and one for the panel's contents in a pop-out over the pages.
        let mut panel_apply = None;
        if has {
            // "Reply…" in the Comments view types in the inspector.
            if self.tabs[self.active].ed.reply_focus && !self.inspector.shown() {
                self.open_inspector();
                self.popout = false;
            }
            let t = &mut self.tabs[self.active];
            // A selection or tool the editor's section shows takes the panel from the task
            // open (PF-40), shown or not, as choosing them would.
            if t.ed.owns_panel() {
                t.forms.task = None;
            }
            // As the floating bar: words, comments or objects, not pages or nothing.
            let selected = matches!(
                t.ed.selection,
                Selection::Words { .. } | Selection::Annots { .. } | Selection::Objects { .. }
            );
            let groups = if self.settings.controls_docked && selected {
                actions::toolbar_items(&t.ed.selection, &c)
            } else {
                Vec::new()
            };
            // Minimal has no band: while text is the target, Edit's Font and Paragraph
            // groups head its inspector (ENH-45), and the docked buttons above the panel
            // leave out the styles and Centre they have. The strip keeps them all.
            let text_look = c.minimal && t.ed.text_targeted();
            let top: Vec<Vec<&Action>> = match text_look {
                true => (groups.iter())
                    .map(|g| g.iter().copied().filter(|a| !in_text_look(a.act)).collect())
                    .filter(|g: &Vec<&Action>| !g.is_empty())
                    .collect(),
                false => groups.clone(),
            };
            let mut open = self.inspector.shown();
            let (mut toggle, mut pop) = (false, false);
            let mut strip = None;
            let mut panel_acts = Vec::new();
            let s = &mut self.settings;
            let width = s.panel_widths.get("inspector").copied();
            let rail = egui::Panel::right("inspector-rail")
                .frame(theme::inspector_frame(ui.style(), true))
                .resizable(false)
                .exact_size(RAIL_WIDTH);
            let full = egui::Panel::right("inspector")
                .frame(theme::inspector_frame(ui.style(), false))
                .resizable(true)
                .default_size(width.unwrap_or(INSPECTOR_WIDTH))
                .min_size(panels::NARROWEST);
            panels::edge_keys(ui, "inspector", false);
            let shown = egui::Panel::show_switched(ui, &mut open, rail, full, |ui, expanded| {
                regions::name(ui, Region::Inspector);
                if !expanded {
                    (toggle, pop) = inspector_strip(ui, &groups, &c, &mut panel_acts);
                    strip = Some(ui.max_rect());
                    return;
                }
                // The heading stays put above the scrolling content, with the
                // button that hides the panel at its right.
                toggle = inspector_head(ui, s, t, true);
                if text_look {
                    inspector_text_look(ui, t, &c, &mut panel_acts);
                }
                if !groups.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        if !top.is_empty() {
                            actions::context_buttons(ui, &top, &c, &mut panel_acts);
                            ui.separator();
                        }
                        float_button(ui, &mut panel_acts);
                    });
                    ui.separator();
                }
                ui.add_space(4.0);
                // In the tab's own ids, so that no two documents share a box's state.
                let scope = t.ed.scope();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        panel_apply = ui.push_id(scope, |ui| inspector_body(s, t, ui, &c)).inner;
                    });
            });
            panels::edge_shown(ui, "inspector", "Inspector width");
            self.regions.add(Region::Inspector, shown.response.rect);
            let ed = &mut self.tabs[self.active].ed;
            ed.inspector_drawn(ui.ctx(), shown.response.rect);
            // The width given the panel, not its strip's (dragged closed, say).
            let held = panels::edge_held(ui, "inspector");
            match strip {
                None => self.keep_width("inspector", shown.response.rect.width(), held),
                Some(_) => self.resizing.retain(|p| *p != "inspector"),
            }
            if toggle {
                open = !open;
            }
            // Also catches the panel being dragged closed or open.
            if open != self.inspector.shown() {
                self.inspector.set_open(open);
                self.keep_panels();
            }
            if pop {
                self.popout = !self.popout;
            }
            if self.inspector.shown() {
                self.popout = false;
            }
            if let Some(strip) = strip.filter(|_| self.popout) {
                let t = &mut self.tabs[self.active];
                let s = &mut self.settings;
                let (apply, keep, at) = inspector_popout(&ctx, strip, s, t, &c, &mut acts);
                t.ed.inspector_drawn(&ctx, at);
                panel_apply = panel_apply.or(apply);
                self.popout = keep;
                self.regions.add_over(Region::Inspector, at);
            }
            acts.extend(panel_acts);
        }
        if let Some(apply) = panel_apply {
            let name = apply.name();
            self.run_command(&ctx, name, |app, ctx| app.apply_panel(ctx, apply));
        }

        let canvas = egui::Frame::central_panel(ui.style())
            .fill(theme::canvas(ui.visuals().dark_mode))
            .inner_margin(0);
        let author = self.settings.author();
        let (keep, fields) = (&self.settings.keep_tools, self.settings.fields_shown);
        let ring = self.regions.ring;
        let grid_zoom = self.settings.organise_zoom;
        let pages = egui::CentralPanel::default().frame(canvas).show(ui, |ui| {
            // Scroll bars clear of the inspector's edge, which takes a drag this far onto the
            // canvas (PB-33): flush with it, the pages' bar was over the edge and took it.
            let grab = ui.style().interaction.resize_grab_radius_side;
            ui.style_mut().spacing.scroll.bar_outer_margin = grab;
            if let Some(t) = self.tabs.get_mut(self.active) {
                regions::name(ui, Region::Page);
                // App-wide choices, lent to the tab.
                t.ed.author = author;
                t.ed.keep.clone_from(keep);
                t.ed.form.highlight = fields;
                t.page_ring = ring;
                t.grid_zoom = grid_zoom;
                t.guarded(|t| match t.organising() {
                    true => t.show_grid(ui, &c),
                    false => t.show_pages(ui, &c),
                });
                if let Some(why) = &t.broken {
                    broken_state(ui, why, &mut acts);
                }
            } else {
                regions::name_as(ui, egui::accesskit::Role::Main, "Start");
                empty_state(ui, &recent, &mut acts);
            }
        });
        self.regions.add(Region::Page, pages.response.rect);
        // Ctrl with the wheel over the grid changed its zoom.
        self.keep_grid_zoom();
        if let Some(at) = self.tabs.get(self.active).and_then(|t| t.banners_at) {
            self.regions.add(Region::Notices, at);
        }

        // The Create signature window, whether or not the inspector is showing; a
        // signature made is saved with the others.
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.ed.sign_kit.clone_from(&self.settings.sign);
            t.ed.sign_window(ui.ctx());
            if t.ed.sign_kit != self.settings.sign {
                let kept = t.ed.sign_kit.kept_since(&self.settings.sign);
                self.settings.sign = t.ed.sign_kit.clone();
                self.settings.save_sign(kept);
            }
        }
        self.say_unsaved();

        // Surface errors raised by tab operations.
        if let Some(t) = self.tabs.get_mut(self.active) {
            if let Some(e) = t.error.take() {
                self.dialog = Dialog::Message("Error".into(), e);
            }
            if let Some(url) = t.open_link.take() {
                self.dialog = link_dialog(url);
            }
            if let Some(ask) = t.ask_link.take() {
                self.dialog = Dialog::Link(Asked::of(t), Box::new(ask));
            }
            match t.ask_button.take() {
                Some(ButtonAsk::Import(file)) => {
                    self.dialog = Dialog::ButtonImport(Asked::of(t), file);
                }
                Some(ButtonAsk::Send(s)) => {
                    self.dialog = Dialog::ButtonSend(Asked::of(t), Box::new(s));
                }
                None => {}
            }
        }

        // The band's Font group's changes, kept once finished, whether or not the inspector
        // is shown.
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.guarded(|t| t.ed.settle_look(&ctx));
            // A form field given the keyboard: the words selected before are let go, so
            // the band and Ctrl+B act on the field's text alone.
            if t.ed.form.focused_field().is_some() {
                t.ed.selection.clear_words();
            }
        }

        // Commands chosen from right-click menus on pages and thumbnails, and undoable
        // changes the editor reports.
        let (mut notice, mut info, mut area, mut scan, mut edit) = (None, None, None, None, None);
        if let Some(t) = self.tabs.get_mut(self.active) {
            // The digital signature tool lists the empty signature fields, and opens the
            // signing window once its place is chosen.
            if t.ed.tool == Tool::DigitalSign {
                t.ed.digital_fields = t
                    .pdf
                    .empty_signature_fields()
                    .into_iter()
                    .filter_map(|f| {
                        let w = f.widgets.iter().find(|w| w.on_screen())?;
                        Some((f.name, w.page))
                    })
                    .collect();
                if t.ed.digital_place.is_some() {
                    t.requested.push(Act::DigitalPlaced);
                }
            }
            acts.append(&mut t.requested);
            (notice, info) = (t.notice.take(), t.info.take());
            area = t.read_area.take();
            scan = t.make_editable.take();
            edit = t.edit_area.take();
        }
        if let Some(text) = notice {
            self.notify(&ctx, self.active, text, true);
        }
        if let Some(text) = info {
            self.notify(&ctx, self.active, text, false);
        }
        self.toast_ui(&ctx);
        self.palette_ui(&ctx, &c, &mut acts);
        // The inspector's Editing switch, for every tab.
        let active = self.tabs.get_mut(self.active);
        if let Some(on) = active.and_then(|t| t.ed.switch.take()) {
            self.set_paragraphs(on);
        }
        self.shown = Some(c);
        for a in acts {
            self.run_command(&ctx, actions::name(a), |app, ctx| app.act(ctx, a));
        }
        if let Some(a) = area {
            self.run_command(&ctx, OCR_AREA_JOB, |app, ctx| app.recognise_area(ctx, a));
        }
        if let Some(c) = scan {
            self.run_command(&ctx, OCR_EDIT_JOB, |app, ctx| {
                app.make_page_editable(ctx, c)
            });
        }
        if let Some(a) = edit {
            self.run_command(&ctx, OCR_AREA_EDIT_JOB, |app, ctx| {
                app.make_area_editable(ctx, a, true, None)
            });
        }
        self.shown = None;
        // By its id, as a command above may have opened or closed tabs. The tab in front
        // stays there, unless it is the one closed.
        if let Some(i) = close.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            self.run_command(&ctx, actions::name(Act::CloseTab), |app, _| {
                app.close_asking(i)
            });
        }
        // The dialog drawn last takes input: messages and questions go last, as they can
        // come from the windows before them.
        self.restore_window(&ctx);
        self.signature_windows(&ctx);
        self.digital_windows(&ctx);
        self.validation_windows(&ctx);
        self.dialogs(&ctx);
        dlg::name_popups(&ctx);
        self.offer_selection(&ctx);
        // Last, once every region and control of the frame is drawn.
        self.move_region(&ctx);

        let title = match self.tabs.get(self.active) {
            Some(t) => format!("{} - LimarePDF", t.title()),
            None => "LimarePDF".into(),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        timing::mark("frame built", || {
            let (frame, pass) = (ctx.cumulative_frame_nr(), ctx.current_pass_index());
            format!("{frame} pass {pass}")
        });
        timing::flush();
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if timing::on() {
            for d in raw.events.iter().filter_map(timing::input) {
                timing::mark("input", || d);
            }
        }
    }

    /// A normal exit (not a crash, which never gets here): no recovery copies are left.
    fn on_exit(&mut self) {
        // Quitting waits for saves and for jobs writing files or printing, but the system
        // may end the app regardless (PB-88).
        self.finish_saves();
        self.finish_jobs();
        timing::mark("exit", String::new);
        timing::flush();
        // The copies go when quitting asked about unsaved work or there was none; an exit
        // nobody was asked about with work unsaved (the system ending the app) leaves them
        // for the next start, as a crash does (#437).
        if self.quit_ok || !self.tabs.iter().any(|t| t.unsaved()) {
            self.end_recovery();
        } else {
            self.leave_recovery();
        }
        // Attached files opened outside go; what an app still holds open, at a later start.
        self.opened.remove();
        // The window's size, for the next start. With the window gone, a failure can only
        // be said where the app was started from.
        self.settings.save();
        if let Some((_, text)) = self.settings.take_unsaved() {
            eprintln!("LimarePDF: {text}");
        }
    }
}

/// The window's inner size in points. Not from the viewport's `inner_rect`, which egui
/// leaves out when the window's position isn't known, as on Wayland.
fn window_size(i: &egui::InputState) -> egui::Vec2 {
    i.viewport_rect().size()
}

/// How a save went, for the timing log.
fn saved(written: &limarepdf_core::Result<()>) -> &'static str {
    match written {
        Ok(()) => "saved",
        Err(e) if not_confirmed(e) => "not confirmed",
        Err(_) => "failed",
    }
}

/// `one` when `n` is 1, else `many` with `{n}` replaced by the number.
pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        one.to_string()
    } else {
        many.replace("{n}", &n.to_string())
    }
}

/// The notice after Flatten annotations, naming the pages of any annotations LimarePDF
/// can't draw, which were left as they were rather than lost (H-06).
fn flattened_notice(done: &limarepdf_core::Flattened) -> String {
    let n = done.kept.len();
    if n == 0 {
        return "Flattened the annotations".into();
    }
    let mut pages: Vec<String> = done.kept.iter().map(|p| (p + 1).to_string()).collect();
    pages.dedup();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    let on = format!(
        "{} {}",
        if pages.len() == 1 { "page" } else { "pages" },
        limarepdf_core::short_list(&pages)
    );
    if done.drawn == 0 {
        format!(
            "LimarePDF can't draw {} on {on}, so {}. Nothing was flattened.",
            plural(n, "the annotation", "the {n} annotations"),
            plural(n, "it was left as it was", "they were left as they were")
        )
    } else {
        format!(
            "Flattened the annotations, except {n} that LimarePDF can't draw, on {on}. {}",
            plural(n, "It was left as it was.", "They were left as they were.")
        )
    }
}

/// What applying redactions removed, page by page, where the removed text still is, and the
/// pages still drawing an original picture redaction affected.
fn report_text(r: &limarepdf_core::RedactReport) -> String {
    let mut out = String::new();
    for p in &r.pages {
        let mut parts = Vec::new();
        for (n, what) in [
            (p.chars, "characters"),
            (p.images_cut, "pictures blacked out"),
            (p.images, "unreadable pictures removed whole"),
            (p.paths, "parts of drawings"),
            (p.clipped, "drawings cut around the area"),
            (p.annots, "comments, links or fields"),
        ] {
            if n > 0 {
                parts.push(format!("{n} {what}"));
            }
        }
        let what = if parts.is_empty() {
            "nothing was under the marks".to_string()
        } else {
            parts.join(", ")
        };
        out.push_str(&format!("Page {}: {what}\n", p.page + 1));
    }
    out.push_str("\nChecked: nothing readable is left under the marked areas.");
    if !r.elsewhere.is_empty() {
        out.push_str("\n\nThe removed text can still be found elsewhere:");
        for (t, places) in &r.elsewhere {
            out.push_str(&format!(
                "\n• \u{201c}{}\u{201d}: {}",
                limarepdf_core::display_line(t, 60),
                places.join(", ")
            ));
        }
    }
    for notice in r.picture_notices() {
        out.push_str(&format!("\n\n{notice}"));
    }
    out.push_str(&format!(
        "\n\nTo also remove metadata, attachments and other hidden information, choose \
         {}.\n\nSave the document to keep the changes; Undo brings everything back.",
        menu::way(Act::RemoveHidden).trim_end_matches('…')
    ));
    out
}

#[cfg(test)]
mod tests;
