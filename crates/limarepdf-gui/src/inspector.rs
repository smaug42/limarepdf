//! The inspector's page and document sections, the tools that used to be dialogs, and the
//! inspector's look (build plan 2.2's workspace: facts in muted 12-point labels, folded
//! sections under thin lines).
//!
//! With pages selected it shows what they are, their buttons, and their properties
//! folded (crop and page labels). With nothing selected it shows the document: a few facts,
//! its properties and opening view folded. A tool (Watermark, Crop, Split…) opens alone
//! from its command, as the task chosen (PF-40), until its close button: on the selected
//! pages, with their range filled in, or all. (A selected object, comment or words, or a
//! tool that adds content, show the editor's own section instead, which closes a task; see
//! `Editor::owns_panel`.) The panel reports which button was pressed, or which setting
//! changed, as an [`Apply`]; the app carries it out.
//!
//! Settings apply as they are changed, as in a word processor, one undo step each: text
//! when Enter is pressed or the field is left, choices at once, numbers once let go (a
//! number nudged again soon joins the same step). Watermarks and headers and footers are
//! shown on the pages until Add to pages, then each change updates the one added.

use crate::actions::{self, Act, Ctx};
use crate::app::IMAGE_EXTS;
use crate::dialogs::{set_name, slider};
use crate::editor::Tool;
use crate::fields::{self, FormUi};
use crate::page_text;
use crate::selection::Selection;
use crate::signatures::Check;
use crate::spin::Spin;
use crate::tab::{Side, Stamp, StampForm, Tab};
use crate::theme;
use crate::units::Unit;
use eframe::egui::{self, Ui};
use limarepdf_core::metadata::{self as md, Metadata};
use limarepdf_core::render::{ImageFormat, MAX_DPI, MIN_DPI};
use limarepdf_core::{
    display_line, parse_page_range, quoted_list, Bates, CalcKind, Calculation, Cipher, ContentFit,
    EditableFonts, Encryption, FieldKind, HeaderFooter, Info, LabelRange, LabelStyle, NotDone,
    OcrLanguage, OpenLayout, OpenPanel, PaperWay, Resize, Restrictions, ScanMode, ScanOptions,
    Trigger, ViewPrefs, Watermark, NAMED_PAPERS,
};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// A section of the panel, for opening it from its command: a tool alone, or the document's
/// properties.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Section {
    Properties,
    Security,
    Crop,
    /// Resize pages to a paper size (#248).
    Resize,
    HeaderFooter,
    Watermark,
    Ocr,
    Scans,
    Export,
    Split,
    /// Page labels, from the first selected page on.
    Labels,
}

impl Section {
    /// Opened alone from its command, as the inspector's task (PF-40): all but the
    /// document's properties, which are a section of the document's inspector.
    pub fn is_task(self) -> bool {
        self != Section::Properties
    }

    /// Its name, heading the inspector while it is open.
    pub fn title(self) -> &'static str {
        match self {
            Section::Properties => "Properties",
            Section::Security => "Password security",
            Section::Crop => "Crop",
            Section::Resize => "Resize pages",
            Section::HeaderFooter => "Headers, footers, Bates",
            Section::Watermark => "Watermark",
            Section::Ocr => "Recognise text (OCR)",
            Section::Scans => "Optimise scanned pages",
            Section::Export => "Export pages as images",
            Section::Split => "Split into files",
            Section::Labels => "Page labels",
        }
    }
}

/// A button pressed in the panel, or a setting changed. `Option<&'static str>`: the
/// setting's name when changing it again soon joins the same undo step (see
/// [`Tab::edit_setting`]).
pub enum Apply {
    Act(Act),
    Props,
    /// Open More metadata, the XMP's other fields (#255).
    MoreMetadata,
    Security,
    Crop(Option<&'static str>),
    /// Crop the Crop form's pages to what is drawn on them (#248).
    TrimMargins,
    /// Resize the Resize pages form's pages as it says (#248).
    Resize,
    /// `update`: put the form's settings in place of the stamp just added (see
    /// [`Tab::linked`]) instead of adding one.
    Stamp {
        kind: Stamp,
        update: bool,
    },
    Ocr,
    /// Remove the recognised text from the OCR form's pages.
    RemoveOcr,
    /// Make the recognised text of the OCR form's pages ordinary text, reading them first
    /// where it isn't there (#229).
    OcrToText,
    /// OCR reads this language from now on, in every document (#228).
    OcrLanguage(OcrLanguage),
    /// Make text editable writes in these fonts from now on, in every document (#349).
    OcrFonts(EditableFonts),
    /// Add a language file for OCR, chosen in the system's chooser.
    AddOcrLanguage,
    /// Remove the language file of the language OCR reads.
    RemoveOcrLanguage,
    Scans,
    Export,
    Split,
    /// Insert a blank page after this page (0-based), at the form's size.
    Blank(usize),
    /// Number the pages from the form's page on, as it says.
    Label(Option<&'static str>),
    RemoveLabels,
    ViewPrefs(Option<&'static str>),
}

impl Apply {
    /// The button's name for messages, as its section is titled.
    pub fn name(&self) -> &'static str {
        match self {
            Apply::Act(a) => crate::actions::name(*a),
            Apply::Props | Apply::MoreMetadata => "Properties",
            Apply::Security => "Password security",
            Apply::Crop(_) | Apply::TrimMargins => "Crop",
            Apply::Resize => "Resize pages",
            Apply::Stamp {
                kind: Stamp::HeaderFooter,
                ..
            } => "Headers, footers, Bates",
            Apply::Stamp {
                kind: Stamp::Watermark,
                ..
            } => "Watermark",
            Apply::Ocr
            | Apply::RemoveOcr
            | Apply::OcrToText
            | Apply::OcrLanguage(_)
            | Apply::OcrFonts(_)
            | Apply::AddOcrLanguage
            | Apply::RemoveOcrLanguage => "Recognise text (OCR)",
            Apply::Scans => "Optimise scanned pages",
            Apply::Export => "Export pages as images",
            Apply::Split => "Split into files",
            Apply::Blank(_) => "Insert blank page",
            Apply::Label(..) | Apply::RemoveLabels => "Page labels",
            Apply::ViewPrefs(_) => "Opening view",
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Wm {
    /// A picture instead of text.
    pub picture: bool,
    pub text: String,
    pub size: f32,
    pub image: Option<PathBuf>,
    /// Picture size, percent of the page.
    pub scale: f32,
    pub opacity: f32,
    pub rotation: f32,
    pub color: [f32; 3],
    pub foreground: bool,
    pub range: String,
}
impl Default for Wm {
    fn default() -> Self {
        Self {
            picture: false,
            text: "DRAFT".into(),
            size: 96.0,
            image: None,
            scale: 50.0,
            opacity: 0.25,
            rotation: 45.0,
            color: [0.6, 0.0, 0.0],
            foreground: true,
            range: "all".into(),
        }
    }
}
impl Wm {
    /// The text watermark the form describes.
    pub fn watermark(&self) -> Watermark {
        Watermark {
            text: self.text.clone(),
            font_size: self.size,
            opacity: self.opacity,
            rotation: self.rotation,
            color: (self.color[0], self.color[1], self.color[2]),
            foreground: self.foreground,
        }
    }

    /// Whether there is something to add: some text, or a picture chosen.
    pub fn ready(&self) -> bool {
        if self.picture {
            self.image.is_some()
        } else {
            !self.text.trim().is_empty()
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Hf {
    pub header: [String; 3],
    pub footer: [String; 3],
    pub size: f32,
    pub margin: f32,
    pub bates: bool,
    pub prefix: String,
    pub suffix: String,
    pub digits: u32,
    pub start: u64,
    pub range: String,
}
impl Default for Hf {
    fn default() -> Self {
        Self {
            header: Default::default(),
            footer: ["".into(), "Page {page} of {pages}".into(), "".into()],
            size: 10.0,
            margin: 36.0,
            bates: false,
            prefix: String::new(),
            suffix: String::new(),
            digits: 6,
            start: 1,
            range: "all".into(),
        }
    }
}
impl Hf {
    /// The headers and footers the form describes.
    pub fn header_footer(&self) -> HeaderFooter {
        HeaderFooter {
            header: self.header.clone(),
            footer: self.footer.clone(),
            font_size: self.size,
            margin: self.margin,
            color: (0.0, 0.0, 0.0),
            bates: self.bates.then(|| Bates {
                prefix: self.prefix.clone(),
                suffix: self.suffix.clone(),
                digits: self.digits as usize,
                start: self.start,
            }),
        }
    }
}

pub struct Sec {
    pub enabled: bool,
    pub user: String,
    pub owner: String,
    pub cipher: Cipher,
    pub r: Restrictions,
}
impl Default for Sec {
    fn default() -> Self {
        Self {
            enabled: false,
            user: String::new(),
            owner: String::new(),
            cipher: Cipher::Aes256,
            r: Restrictions::default(),
        }
    }
}
impl Sec {
    /// The form filled in from the document's password settings.
    pub fn of(e: Option<&Encryption>) -> Self {
        match e {
            Some(e) => Sec {
                enabled: true,
                user: e.user_password.clone(),
                owner: e.owner_password.clone(),
                cipher: e.cipher,
                r: e.restrictions,
            },
            None => Sec::default(),
        }
    }

    /// The password settings the form describes. An empty permissions password stays empty:
    /// core writes a random one in its place when the document is saved, so that the open
    /// password isn't the owner's too.
    pub fn encryption(&self) -> Option<Encryption> {
        self.enabled.then(|| Encryption {
            user_password: self.user.clone(),
            owner_password: self.owner.clone(),
            cipher: self.cipher,
            restrictions: self.r,
        })
    }
}

#[derive(Default)]
pub struct Crop {
    pub pages: String,
    /// Points trimmed from the full page: top, right, bottom, left as displayed.
    pub margins: [f32; 4],
}

/// The Resize pages form (#248).
#[derive(Default)]
pub struct ResizeForm {
    pub pages: String,
    /// The paper's width and height in points, upright: the local paper (Letter or A4)
    /// until another is chosen.
    pub paper: Option<(f32, f32)>,
    pub way: PaperWay,
    pub fit: ContentFit,
    /// How far the content keeps from the paper's edges, in points: top, right, bottom,
    /// left. Scaled to fit only.
    pub margins: [f32; 4],
}

impl ResizeForm {
    /// The resize the form describes: no margins with the content kept at its size, as
    /// they are greyed then.
    pub fn resize(&self) -> Resize {
        Resize {
            paper: self.paper.unwrap_or_else(crate::app::local_paper),
            way: self.way,
            fit: self.fit,
            margins: match self.fit {
                ContentFit::ScaleToFit => self.margins,
                ContentFit::KeepSize => [0.0; 4],
            },
        }
    }
}

pub struct Export {
    pub pages: String,
    pub jpeg: bool,
    pub dpi: f32,
    pub quality: u8,
}
impl Default for Export {
    fn default() -> Self {
        Self {
            pages: "all".into(),
            jpeg: false,
            dpi: 150.0,
            quality: 90,
        }
    }
}
impl Export {
    pub fn format(&self) -> ImageFormat {
        if self.jpeg {
            ImageFormat::Jpeg(self.quality)
        } else {
            ImageFormat::Png
        }
    }
}

/// Page numbering from the first selected page on: as the document has it, until changed.
#[derive(Clone, PartialEq, Debug)]
pub struct Label {
    /// `None`: the prefix alone.
    pub style: Option<LabelStyle>,
    pub prefix: String,
    pub start: u32,
}
impl Default for Label {
    fn default() -> Self {
        Self {
            style: Some(LabelStyle::Decimal),
            prefix: String::new(),
            start: 1,
        }
    }
}
impl Label {
    /// The numbering in effect at `page` (0-based): that of the range it is in, carried on
    /// to it. Pages before the first range, or in a document without labels, are numbered
    /// plainly from 1.
    pub fn at(ranges: &[LabelRange], page: usize) -> Label {
        match ranges.iter().rev().find(|r| r.page <= page) {
            Some(r) => Label {
                style: r.style,
                prefix: r.prefix.clone(),
                start: r
                    .first
                    .saturating_add(u32::try_from(page - r.page).unwrap_or(u32::MAX)),
            },
            None => Label {
                start: u32::try_from(page + 1).unwrap_or(u32::MAX),
                ..Label::default()
            },
        }
    }
}

/// The document properties form's fields, by name.
fn meta_fields(i: &mut Info) -> [(&'static str, &mut Option<String>); 6] {
    [
        ("Title", &mut i.title),
        ("Author", &mut i.author),
        ("Subject", &mut i.subject),
        ("Keywords", &mut i.keywords),
        ("Creator", &mut i.creator),
        ("Producer", &mut i.producer),
    ]
}

/// Whether the properties form says something the document doesn't. Fields left alone are
/// `None`, and an empty field is the same as one the document doesn't have; so is a custom
/// property without a name or a value (one being added).
pub fn props_changed(form: &Info, custom: &[(String, String)], doc: &Metadata) -> bool {
    let (mut form, mut info) = (form.clone(), doc.info.clone());
    let changed = meta_fields(&mut form)
        .into_iter()
        .zip(meta_fields(&mut info))
        .any(|((_, f), (_, d))| {
            f.as_ref()
                .is_some_and(|f| f != d.as_deref().unwrap_or_default())
        });
    changed || filled(custom) != doc.custom
}

/// The custom properties the form holds that have a name and a value.
fn filled(custom: &[(String, String)]) -> Vec<(String, String)> {
    let full = custom
        .iter()
        .filter(|(n, v)| !n.is_empty() && !v.is_empty());
    full.cloned().collect()
}

/// The page label prefix's name as the field being typed in (see `Forms::typing`).
const LABEL_PREFIX: &str = "label-prefix";
/// A custom property's name or value as the field being typed in.
const CUSTOM: &str = "custom-property";

/// The panel's form state, kept per tab.
#[derive(Default)]
pub struct Forms {
    pub meta: Info,
    /// The custom properties, each a name and a value, as the form shows them (#255).
    pub custom: Vec<(String, String)>,
    /// The document's metadata as read at `meta_rev`: what the form shows of it besides,
    /// the dates.
    pub doc: Metadata,
    /// A custom property was just added: its name field takes the keyboard.
    focus_new: bool,
    /// Why the custom properties typed can't be kept, shown under them until they can.
    pub custom_problem: Option<String>,
    pub sec: Sec,
    pub crop: Crop,
    pub resize: ResizeForm,
    pub wm: Wm,
    pub hf: Hf,
    pub ocr: String,
    /// Read pages with recognised text again, replacing it.
    pub ocr_again: bool,
    pub scan_pages: String,
    pub scan: ScanOptions,
    pub export: Export,
    /// Pages per file when splitting.
    pub split: usize,
    /// Split at bookmarks instead, down to this level (1 = top level only).
    pub split_at_marks: bool,
    pub split_level: usize,
    /// Size of a new blank page, in points.
    pub blank: (f32, f32),
    pub label: Label,
    /// The page (0-based) `label` is for: the first selected page.
    pub label_page: usize,
    /// The viewer preferences being edited, and the page shown in the page box (0-based)
    /// while no opening page is set.
    pub view: ViewPrefs,
    pub view_page: usize,
    /// Section to open and scroll to on the next frame; a task opens alone (see `task`).
    pub reveal: Option<Section>,
    /// Section to close on the next frame, the task too.
    pub close: Option<Section>,
    /// The tool open alone in the inspector, chosen by its command, until its close button
    /// or a selection the editor's section shows (PF-40).
    pub task: Option<Section>,
    /// The sections open, and the frame (`egui`'s pass number) the panel was last drawn in:
    /// the pages show the crop box and stamp previews while their section is open.
    shown: Vec<Section>,
    shown_in: u64,
    /// The text field that had the keyboard when the panel was last drawn (see
    /// [`meta_fields`] and [`LABEL_PREFIX`]).
    typing: Option<&'static str>,
    /// The watermark and the headers and footers aren't previewed on the pages: one was
    /// just added, and the form hasn't changed since (so a stamp the form is no longer
    /// linked to isn't shown twice).
    pub wm_added: bool,
    pub hf_added: bool,
    /// Settings a stamp couldn't be updated to, so they aren't tried again every frame.
    pub refused: Option<StampForm>,
    /// Document revision the properties were read at.
    meta_rev: Option<u64>,
    /// Selection the page ranges were filled in for.
    filled_for: Option<Selection>,
}

impl Forms {
    /// Whether section `s` was open when the panel was last drawn, in pass `pass` or the one
    /// before (the panel is drawn before the pages, so normally in this one).
    pub fn open(&self, s: Section, pass: u64) -> bool {
        self.drawn(pass) && self.shown.contains(&s)
    }

    /// Whether the panel was drawn in pass `pass` or the one before.
    pub fn drawn(&self, pass: u64) -> bool {
        pass.saturating_sub(self.shown_in) <= 1
    }

    /// Whether a text field had the keyboard when the panel was last drawn.
    pub fn typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Open section `s` and scroll to it: a task alone, in place of another; the document's
    /// properties in place of a task.
    pub fn choose(&mut self, s: Section) {
        self.task = s.is_task().then_some(s);
        self.reveal = Some(s);
    }
}

/// Page numbers as a range, consecutive runs collapsed: "1-3,7".
pub fn range_text(pages: &BTreeSet<usize>) -> String {
    let v: Vec<usize> = pages.iter().copied().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j + 1 < v.len() && v[j + 1] == v[j] + 1 {
            j += 1;
        }
        out.push(if i == j {
            format!("{}", v[i] + 1)
        } else {
            format!("{}-{}", v[i] + 1, v[j] + 1)
        });
        i = j + 1;
    }
    out.join(",")
}

impl Tab {
    /// Bring the forms up to date: properties after the document changed, page ranges
    /// and blank-page size after the selection changed, and the crop margins and page
    /// labels after either. A text field being typed in keeps what was typed.
    fn sync_forms(&mut self, ctx: &egui::Context) {
        let changed = self.forms.meta_rev != Some(self.revision);
        let typing = self.forms.typing;
        if changed {
            if self.forms.meta_rev.is_none() {
                self.forms.sec = Sec::of(self.encryption.as_ref());
                self.forms.split = 1;
                self.forms.split_level = 1;
            }
            let doc = self.pdf.metadata();
            let mut typed = std::mem::replace(&mut self.forms.meta, doc.info.clone());
            for ((name, now), (_, was)) in meta_fields(&mut self.forms.meta)
                .into_iter()
                .zip(meta_fields(&mut typed))
            {
                if typing == Some(name) {
                    *now = was.take();
                }
            }
            let typed = std::mem::replace(&mut self.forms.custom, doc.custom.clone());
            match typing == Some(CUSTOM) {
                true => self.forms.custom = typed,
                false => self.forms.custom_problem = None,
            }
            self.forms.doc = doc;
            self.forms.view = self.pdf.view_prefs();
            self.forms.view_page = self.forms.view.page.unwrap_or(0);
            self.forms.meta_rev = Some(self.revision);
        }
        let sel = self.ed.selection.clone();
        let first = sel.pages().and_then(|s| s.first().copied());
        let moved = self.forms.filled_for.as_ref() != Some(&sel);
        if moved && typing == Some(LABEL_PREFIX) {
            // Typing for other pages, left by choosing these: kept for those pages.
            self.keep_label(ctx, None);
        }
        if changed || moved {
            let margins = self.pdf.crop_margins(first.unwrap_or(0));
            self.forms.crop.margins = margins.unwrap_or_default();
            let page = first.unwrap_or(0);
            let label = Label::at(&self.pdf.label_ranges(), page);
            let typed = std::mem::replace(&mut self.forms.label, label);
            if typing == Some(LABEL_PREFIX) && !moved {
                self.forms.label.prefix = typed.prefix;
            }
            self.forms.label_page = page;
        }
        if self.forms.filled_for.as_ref() == Some(&sel) {
            return;
        }
        let range = sel.pages().map_or("all".into(), range_text);
        let f = &mut self.forms;
        for r in [
            &mut f.crop.pages,
            &mut f.resize.pages,
            &mut f.wm.range,
            &mut f.hf.range,
            &mut f.ocr,
            &mut f.scan_pages,
            &mut f.export.pages,
        ] {
            *r = range.clone();
        }
        let page = first.unwrap_or(self.current);
        f.blank = self.sizes.get(page).copied().unwrap_or((612.0, 792.0));
        f.filled_for = Some(sel);
    }

    /// Keep the properties form's changes, one undo step: the six fields and the custom
    /// properties (#255). Custom properties that can't be kept stay in the form, the reason
    /// shown under them ([`Forms::custom_problem`]), and returned.
    pub fn keep_props(&mut self, ctx: &egui::Context) -> Option<String> {
        let mut m = self.pdf.metadata();
        let f = &self.forms;
        let rows = filled(&f.custom);
        let problem = rows.iter().enumerate().find_map(|(i, (name, _))| {
            let shown = display_line(name, 80);
            if rows[..i].iter().any(|(n, _)| n == name) {
                return Some(format!(
                    "There are two custom properties named \"{shown}\"."
                ));
            }
            // A name the document has stays whatever it is.
            if m.custom.iter().any(|(n, _)| n == name) {
                return None;
            }
            md::custom_name_problem(name).map(|why| {
                let mut c = why.chars();
                let first = c.next().map(|c| c.to_uppercase().collect::<String>());
                format!("{}{}.", first.unwrap_or_default(), c.as_str())
            })
        });
        let (mut form, mut info) = (f.meta.clone(), m.info.clone());
        for ((_, typed), (_, to)) in meta_fields(&mut form)
            .into_iter()
            .zip(meta_fields(&mut info))
        {
            if let Some(v) = typed.take() {
                *to = (!v.is_empty()).then_some(v);
            }
        }
        let changed = info != m.info || (problem.is_none() && rows != m.custom);
        m.info = info;
        if problem.is_none() {
            m.custom = rows;
        }
        self.forms.custom_problem = problem.clone();
        if changed {
            self.edit_setting(ctx, None, |p| p.set_metadata(&m));
        }
        problem
    }

    /// The document's metadata as the form last read it, or as it is when the form hasn't
    /// read it since it changed.
    fn doc_metadata(&self) -> std::borrow::Cow<'_, Metadata> {
        match self.forms.meta_rev == Some(self.revision) {
            true => std::borrow::Cow::Borrowed(&self.forms.doc),
            false => std::borrow::Cow::Owned(self.pdf.metadata()),
        }
    }

    /// Sets when the document was last changed to now, as each save of a change does
    /// (#255, Q3 A), in the document as it is, with no undo step of its own. A date it
    /// can't write doesn't stop the save.
    pub fn stamp_saved(&mut self) {
        let stamped = self.dirty && self.pdf.stamp_modified().is_ok();
        if stamped && self.forms.meta_rev == Some(self.revision) {
            self.forms.doc = self.pdf.metadata();
        }
    }

    /// Keep the opening view form's changes, one undo step; `joins` as for
    /// [`Tab::edit_setting`].
    pub fn keep_view(&mut self, ctx: &egui::Context, joins: Option<&'static str>) {
        let prefs = self.forms.view;
        if prefs != self.pdf.view_prefs() {
            self.edit_setting(ctx, joins, |p| p.set_view_prefs(&prefs));
        }
    }

    /// Number the pages from the label form's page on as it says, unless that is the
    /// numbering they have; `joins` as for [`Tab::edit_setting`].
    pub fn keep_label(&mut self, ctx: &egui::Context, joins: Option<&'static str>) {
        let page = self.forms.label_page;
        let l = &self.forms.label;
        if page >= self.pdf.page_count() || Label::at(&self.pdf.label_ranges(), page) == *l {
            return;
        }
        let range = LabelRange {
            page,
            style: l.style,
            prefix: l.prefix.clone(),
            first: l.start.max(1),
        };
        self.edit_setting(ctx, joins, |p| p.set_label_range(range));
    }

    /// Add the stamp the form for `kind` describes to its pages, or, with `update`, put it
    /// in place of the one the form is linked to.
    pub fn stamp_from_form(&mut self, ctx: &egui::Context, kind: Stamp, update: bool) {
        let (form, range) = match kind {
            Stamp::Watermark => (StampForm::Wm(self.forms.wm.clone()), &self.forms.wm.range),
            Stamp::HeaderFooter => (StampForm::Hf(self.forms.hf.clone()), &self.forms.hf.range),
        };
        let pages = match parse_page_range(range, self.page_count()) {
            Ok(p) => p,
            Err(e) => {
                self.error = Some(e.to_string());
                self.forms.refused = Some(form);
                return;
            }
        };
        if !self.put_stamp(ctx, form.clone(), &pages, update) {
            self.forms.refused = Some(form);
            return;
        }
        match kind {
            Stamp::Watermark => self.forms.wm_added = true,
            Stamp::HeaderFooter => self.forms.hf_added = true,
        }
    }

    /// Whether a text field of the forms holds typing the document doesn't have yet.
    pub fn typing_in_forms(&self) -> bool {
        match self.forms.typing {
            None => false,
            Some(LABEL_PREFIX) => {
                Label::at(&self.pdf.label_ranges(), self.forms.label_page) != self.forms.label
            }
            Some(_) => props_changed(&self.forms.meta, &self.forms.custom, &self.doc_metadata()),
        }
    }

    /// Whether Password security set up in the inspector isn't what is applied: saving
    /// applies it first, as the section says it applies when you save (#440).
    pub fn security_unapplied(&self) -> bool {
        self.forms.sec.encryption() != self.encryption
    }

    /// Keep what is being typed in the forms, as leaving the field would (before saving or
    /// closing), and a linked stamp's changes not yet in it. Returns false when something
    /// couldn't be kept, with the reason shown; a field typed in is still being typed in.
    pub fn keep_forms(&mut self, ctx: &egui::Context) -> bool {
        let earlier = self.error.take();
        let typing = self.forms.typing.take();
        match typing {
            Some(LABEL_PREFIX) => self.keep_label(ctx, None),
            Some(_) => {
                if let Some(why) = self.keep_props(ctx) {
                    self.error = Some(why);
                }
            }
            None => {}
        }
        if self.error.is_some() {
            self.forms.typing = typing;
            return false;
        }
        for kind in [Stamp::Watermark, Stamp::HeaderFooter] {
            if self.stamp_behind(kind) {
                self.stamp_from_form(ctx, kind, true);
                if self.error.is_some() {
                    return false;
                }
            }
        }
        self.error = earlier;
        true
    }

    /// Whether the form for `kind` is linked to a stamp and says something else, that it
    /// can be updated to.
    fn stamp_behind(&self, kind: Stamp) -> bool {
        let form = match kind {
            Stamp::Watermark if self.forms.wm.ready() => StampForm::Wm(self.forms.wm.clone()),
            Stamp::HeaderFooter => StampForm::Hf(self.forms.hf.clone()),
            Stamp::Watermark => return false,
        };
        self.linked(kind).is_some_and(|s| s.form != form)
            && self.forms.refused.as_ref() != Some(&form)
    }
}

/// The panel's heading, drawn by the app beside the button that hides the panel: what the
/// editor's section shows ("Selected text", "New rectangle"), else the task open, the form
/// field with the keyboard ("Form field"), the selected pages or "Document".
pub fn title(t: &Tab) -> String {
    if t.ed.owns_panel() {
        return t.ed.heading();
    }
    if let Some(task) = t.forms.task {
        return task.title().into();
    }
    if t.ed.form.focused_field().is_some() {
        return "Form field".into();
    }
    match t.ed.selection.pages() {
        Some(p) if p.len() == 1 => "Selected page".into(),
        Some(_) => "Selected pages".into(),
        None => "Document".into(),
    }
}

/// What the tools' controls need besides the forms: of the tab and the app.
struct Parts {
    /// The tab's ids.
    scope: egui::Id,
    /// The watermark's and the headers and footers' forms are linked to one added, and say
    /// something else it can be updated to (see [`Tab::stamp_behind`]).
    wm_link: bool,
    hf_link: bool,
    wm_behind: bool,
    hf_behind: bool,
    /// The document has page labels.
    labelled: bool,
    here: Here,
    busy: bool,
    /// See [`Ctx::ocr_language`].
    ocr_language: OcrLanguage,
    ocr_ready: bool,
    /// See [`Ctx::ocr_fonts`].
    ocr_fonts: EditableFonts,
    /// The recognised words marked uncertain, left to check (#353): counted only while the
    /// OCR form is open.
    uncertain: usize,
}

/// Draw the task open for `t`, else its selected pages or the document. Returns the button
/// pressed, if any.
pub fn show(ui: &mut Ui, t: &mut Tab, c: &Ctx) -> Option<Apply> {
    t.sync_forms(ui.ctx());
    let mut apply = None;
    let reveal = t.forms.reveal.take();
    let close = t.forms.close.take();
    if let Some(s) = reveal {
        t.forms.task = s.is_task().then_some(s);
    }
    if close.is_some() && close == t.forms.task {
        t.forms.task = None;
    }
    let pages = t.ed.selection.pages().cloned();
    let parts = Parts {
        scope: t.ed.scope(),
        wm_link: t.linked(Stamp::Watermark).is_some(),
        hf_link: t.linked(Stamp::HeaderFooter).is_some(),
        wm_behind: t.stamp_behind(Stamp::Watermark),
        hf_behind: t.stamp_behind(Stamp::HeaderFooter),
        labelled: t.labels.is_some(),
        here: Here {
            layout: t.layout.to_open(t.cover),
            panel: match (c.side, t.side) {
                (true, Side::Pages) => Some(OpenPanel::Pages),
                (true, Side::Bookmarks) => Some(OpenPanel::Bookmarks),
                _ => None,
            },
            page: t.current,
            pages: t.page_count(),
        },
        busy: c.busy,
        ocr_language: c.ocr_language,
        ocr_ready: c.ocr_ready,
        ocr_fonts: c.ocr_fonts,
        uncertain: match t.forms.task {
            Some(Section::Ocr) => t.uncertain_left(),
            _ => 0,
        },
    };
    // The field with the keyboard has the panel, but for a task open (#230).
    let field = field_facts(t).filter(|_| t.forms.task.is_none());
    let said = match (&t.forms.task, &pages) {
        (Some(_), _) => Vec::new(),
        _ if field.is_some() => field.clone().unwrap_or_default(),
        (None, Some(pages)) => page_facts(t, pages, c.units),
        (None, None) => document_facts(t, c.units),
    };
    let count = t.page_count();
    // A page whose objects can't be read has nothing on it to select, so the editor's
    // notice for a selected object never shows: said here for the pages selected, or the
    // page in view (PB-105).
    let unread = (pages.as_ref())
        .map_or(vec![t.current], |p| p.iter().copied().collect())
        .into_iter()
        .find_map(|p| Some((p, t.ed.unavailable_on(p)?)))
        .map(|(p, why)| format!("Editing is unavailable on page {}: {why}", t.page_name(p)));
    let unread = |ui: &mut Ui| {
        if let Some(s) = &unread {
            ui.colored_label(ui.visuals().error_fg_color, s);
            ui.add_space(6.0);
        }
    };
    let f = &mut t.forms;
    let was_typing = f.typing.take();
    f.shown.clear();
    f.shown_in = ui.ctx().cumulative_pass_nr();
    let mut sections = Sections {
        reveal,
        close,
        open: Vec::new(),
    };
    match (f.task, &pages) {
        // Alone and open: its controls, with no section to fold.
        (Some(task), _) => {
            apply = tool_ui(ui, task, f, &parts);
            sections.open.push(task);
        }
        _ if field.is_some() => {
            facts(ui, "field-facts", &said);
            ui.add_space(8.0);
            if let Some(a) = field_ui(ui, &t.ed.form, c) {
                apply = Some(Apply::Act(a));
            }
            sections.show(ui, None, "Form", |ui| {
                if let Some(a) = form_ui(ui, c) {
                    apply = Some(Apply::Act(a));
                }
            });
        }
        (None, Some(pages)) => {
            note(ui, pages_of(pages, count));
            ui.add_space(6.0);
            unread(ui);
            facts(ui, "page-facts", &said);
            ui.add_space(8.0);
            for a in [
                Act::RotR,
                Act::RotL,
                Act::Delete,
                Act::Extract,
                Act::InsertImages,
            ] {
                if act_button(ui, a, c) {
                    apply = Some(Apply::Act(a));
                }
            }
            let last = pages.last().copied().unwrap_or(0);
            sections.show(ui, None, "Insert blank page", |ui| {
                if blank_ui(ui, &mut f.blank, last) {
                    apply = Some(Apply::Blank(last));
                }
            });
            // Crop, Resize pages and page labels, each a section of its own: the pages are
            // shown whole with the crop box on them only while Crop is open.
            let mut inner = Sections {
                reveal: None,
                close,
                open: Vec::new(),
            };
            sections.show(ui, None, "Page properties", |ui| {
                for s in [Section::Crop, Section::Resize, Section::Labels] {
                    inner.show(ui, Some(s), s.title(), |ui| {
                        if let Some(a) = tool_ui(ui, s, f, &parts) {
                            apply = Some(a);
                        }
                    });
                }
            });
            sections.open.append(&mut inner.open);
        }
        (None, None) => {
            unread(ui);
            facts(ui, "document-facts", &said);
            ui.add_space(8.0);
            let props = Section::Properties;
            sections.show(ui, Some(props), props.title(), |ui| {
                apply = tool_ui(ui, props, f, &parts);
            });
            sections.show(ui, None, "Opening view", |ui| {
                if let Some(joins) = view_ui(ui, &mut f.view, &mut f.view_page, &parts.here) {
                    apply = Some(Apply::ViewPrefs(joins));
                }
            });
            if c.form {
                sections.show(ui, None, "Form", |ui| {
                    if let Some(a) = form_ui(ui, c) {
                        apply = Some(Apply::Act(a));
                    }
                });
            }
        }
    }
    f.shown = sections.open;
    // A field typed in that no longer has the keyboard is kept, as leaving it does, also
    // when it is no longer drawn (the panel showing selected pages instead).
    if apply.is_none() && f.typing.is_none() {
        apply = match was_typing {
            Some(LABEL_PREFIX) => Some(Apply::Label(None)),
            Some(_) => Some(Apply::Props),
            None => None,
        };
    }
    apply
}

/// The controls of section `s`: a tool, open alone or in the pages' properties, or the
/// document's properties. Returns the button pressed, or the setting changed.
fn tool_ui(ui: &mut Ui, s: Section, f: &mut Forms, p: &Parts) -> Option<Apply> {
    match s {
        Section::Properties => meta_ui(ui, f),
        Section::Security => security_ui(ui, &mut f.sec).then_some(Apply::Security),
        Section::Crop => crop_ui(ui, &mut f.crop, p.busy),
        Section::Resize => {
            resize_ui(ui, &mut f.resize, p.here.pages, p.busy).then_some(Apply::Resize)
        }
        Section::Watermark => {
            let before = f.wm.clone();
            let press = watermark_ui(ui, p.scope, &mut f.wm, p.wm_link);
            // Changed since one was added: shown on the pages again until added.
            f.wm_added &= p.wm_link || f.wm == before;
            stamp_change(ui, Stamp::Watermark, press, p.wm_behind)
        }
        Section::HeaderFooter => {
            let before = f.hf.clone();
            let press = header_footer_ui(ui, p.scope, &mut f.hf, p.hf_link);
            f.hf_added &= p.hf_link || f.hf == before;
            stamp_change(ui, Stamp::HeaderFooter, press, p.hf_behind)
        }
        Section::Ocr => {
            note(ui, "Scans and pages without text.");
            let mut apply = ocr_language_ui(ui, p);
            range_row(ui, &mut f.ocr);
            ui.checkbox(&mut f.ocr_again, "Read recognised pages again");
            // For every document, as the language is (#349).
            let mut other = p.ocr_fonts == EditableFonts::Any;
            let fonts = ui.checkbox(&mut other, "Use fonts besides the standard ones");
            let hint = "Make text editable writes a line in the font its print matches: one \
                        installed, or one LimarePDF has, embedded in the file. Off: Times, \
                        Helvetica and Courier only, embedding none; print in another typeface \
                        is written in the nearest, or left recognised";
            if fonts.on_hover_text(hint).changed() {
                apply = Some(Apply::OcrFonts(match other {
                    true => EditableFonts::Any,
                    false => EditableFonts::Standard,
                }));
            }
            ui.horizontal(|ui| {
                let run = egui::Button::new("Recognise");
                if ui.add_enabled(!p.busy && p.ocr_ready, run).clicked() {
                    apply = Some(Apply::Ocr);
                }
                let editable = egui::Button::new("Make text editable");
                let hint = "Write recognised lines as text that is seen and can be edited, \
                            in the font their print matches, and take the print out of the scan";
                let editable = ui.add_enabled(!p.busy && p.ocr_ready, editable);
                if editable.on_hover_text(hint).clicked() {
                    apply = Some(Apply::OcrToText);
                }
            });
            let remove = egui::Button::new("Remove recognised text");
            if ui.add_enabled(!p.busy, remove).clicked() {
                apply = Some(Apply::RemoveOcr);
            }
            // The words read unsurely, left to check (#353).
            if p.uncertain > 0 {
                ui.add_space(4.0);
                note(
                    ui,
                    &match p.uncertain {
                        1 => "1 recognised word is marked uncertain.".to_string(),
                        n => format!("{n} recognised words are marked uncertain."),
                    },
                );
                let check = egui::Button::new("Check uncertain words");
                if ui.add_enabled(!p.busy, check).clicked() {
                    apply = Some(Apply::Act(Act::CheckUncertain));
                }
            }
            // Text in a picture or a scan on any page, even one with text of its own (#226).
            ui.add_space(4.0);
            note(
                ui,
                "Or drag boxes over text on any page, even one with text.",
            );
            let area = egui::Button::new("Recognise an area");
            if ui.add_enabled(p.ocr_ready, area).clicked() {
                apply = Some(Apply::Act(Act::Tool(Tool::OcrArea)));
            }
            apply
        }
        Section::Scans => {
            scan_ui(ui, &mut f.scan_pages, &mut f.scan, p.busy).then_some(Apply::Scans)
        }
        Section::Export => export_ui(ui, &mut f.export, p.busy).then_some(Apply::Export),
        Section::Split => split_ui(ui, f, p.busy).then_some(Apply::Split),
        Section::Labels => {
            let page = f.label_page;
            label_ui(ui, &mut f.label, page, p.labelled, &mut f.typing)
        }
    }
}

/// Splitting into files: so many pages to a file, or at the bookmarks down to a level.
/// Returns true when Choose folder… is pressed; while a task runs, it waits for it.
fn split_ui(ui: &mut Ui, f: &mut Forms, busy: bool) -> bool {
    ui.horizontal(|ui| {
        ui.radio_value(&mut f.split_at_marks, false, "Pages per file");
        let pages = Spin::new(&mut f.split, 1..=100_000).name("Pages per file");
        ui.add_enabled(!f.split_at_marks, pages);
    });
    ui.horizontal(|ui| {
        ui.radio_value(&mut f.split_at_marks, true, "At bookmarks, levels");
        let levels = Spin::new(&mut f.split_level, 1..=9).name("Bookmark levels");
        ui.add_enabled(f.split_at_marks, levels);
    });
    ui.add_enabled(!busy, egui::Button::new("Choose folder…"))
        .clicked()
}

/// Whether saving tab `t` adds the edits after what was signed, rather than writing the whole
/// file: a signed document's file, not repaired or a recovered copy, with nothing removed
/// for good since it was opened or saved.
fn appends(t: &Tab) -> bool {
    t.signed && !t.repaired && t.recovered.is_none() && !t.scrubbed
}

/// What the document is: its pages and their paper, how it is protected (as it will be
/// saved), and its form fields and digital signatures when it has them; a hybrid form's
/// XFA part, kept for Adobe Reader or removed and why; a form made for Adobe Reader alone,
/// its answers (#236). A paper without a name is given in `unit`.
pub fn document_facts(t: &Tab, unit: Unit) -> Vec<(&'static str, String)> {
    let security = match &t.encryption {
        Some(e) if !e.user_password.is_empty() => "Open password",
        Some(_) => "Permissions password",
        // Opened protected: saving removes it unless it is set again, as its notice says;
        // a signed document's saves add to its file, keeping it, unless they must write
        // the whole file (#251).
        None if t.pdf.doc.was_encrypted() && appends(t) => "Kept on save",
        None if t.pdf.doc.was_encrypted() => "Removed on save",
        None => "None",
    };
    let mut rows = vec![
        ("Pages", t.page_count().to_string()),
        ("Paper", paper_of(t.sizes.iter().copied(), unit)),
        ("Security", security.into()),
    ];
    let fields = t.ed.form.fields().len();
    if fields > 0 {
        rows.push(("Form fields", fields.to_string()));
        // Undo puts a part removed back, so whether it is there comes first.
        if t.pdf.has_xfa() {
            rows.push(("XFA part", "Kept, for Adobe Reader".into()));
        } else if let Some(why) = t.pdf.xfa_removed() {
            rows.push(("XFA part", format!("Removed, as {why}")));
        }
    }
    if t.ed.form.xfa_only() {
        rows.push(("Form", "For Adobe Reader alone (XFA)".into()));
        let answers = match t.ed.form.xfa_answers(&t.pdf) {
            Ok(a) if a.cut => format!("More than {}, read only", a.answers.len()),
            Ok(a) => format!("{}, read only", a.answers.len()),
            Err(_) => "Can't be read".into(),
        };
        rows.push(("Answers", answers));
    }
    if let Some(s) = &t.sigs {
        let said = match &s.check {
            Check::Pending => "Checking…".into(),
            Check::Failed(_) => "Couldn't be checked".into(),
            Check::Done(c) => match c.report.signatures.len() {
                0 => "None".into(),
                n => n.to_string(),
            },
        };
        rows.push(("Signatures", said));
    }
    rows
}

/// The selected pages' paper and orientation, as they are shown (after rotation); a size
/// without a name in `unit`.
fn page_facts(t: &Tab, pages: &BTreeSet<usize>, unit: Unit) -> Vec<(&'static str, String)> {
    let sizes = || pages.iter().filter_map(|&p| t.sizes.get(p).copied());
    let mut ways = sizes().map(orientation);
    let first = ways.next().unwrap_or_default();
    let way = if ways.all(|w| w == first) {
        first
    } else {
        "Mixed"
    };
    let paper = paper_of(sizes(), unit);
    vec![("Paper", paper), ("Orientation", way.into())]
}

/// Pages `pages` of `count`, as people write them: "Page 2 of 3", "Pages 1–2, 5 of 9".
fn pages_of(pages: &BTreeSet<usize>, count: usize) -> String {
    let range = range_text(pages).replace('-', "–").replace(',', ", ");
    match pages.len() {
        1 => format!("Page {range} of {count}"),
        _ => format!("Pages {range} of {count}"),
    }
}

/// The paper of pages `sizes` points (as shown), "Mixed" when they differ; a size without
/// a name in `unit`.
fn paper_of(mut sizes: impl Iterator<Item = (f32, f32)>, unit: Unit) -> String {
    let Some(first) = sizes.next() else {
        return String::new();
    };
    let name = paper(first, unit);
    if sizes.all(|s| s == first || paper(s, unit) == name) {
        name
    } else {
        "Mixed".into()
    }
}

/// The paper a page `size` points (as shown) is, either way round, by the name word
/// processors give it, to within two points; else its size in `unit` (#242).
pub(crate) fn paper(size: (f32, f32), unit: Unit) -> String {
    match paper_name(size) {
        Some(name) => name.into(),
        None => crate::rulers::size(unit, size),
    }
}

/// The name of the paper `size` points is, either way round, to within two points.
fn paper_name(size: (f32, f32)) -> Option<&'static str> {
    let (short, long) = (size.0.min(size.1), size.0.max(size.1));
    let near = |a: f32, b: f32| (a - b).abs() <= 2.0;
    let named = NAMED_PAPERS
        .iter()
        .find(|(_, (w, h))| near(short, *w) && near(long, *h));
    named.map(|(name, _)| *name)
}

/// Which way round a page `size` points (as shown) is.
fn orientation(size: (f32, f32)) -> &'static str {
    match size.0 - size.1 {
        d if d > 0.5 => "Landscape",
        d if d < -0.5 => "Portrait",
        _ => "Square",
    }
}

/// The inspector's facts about something: a label at the left, muted, its value at the
/// right, a row each, in 12 points, as close together as the workspace has them. A value
/// too long for its row (a form field's name or kind, say) goes on to the lines below.
pub fn facts(ui: &mut Ui, id: &str, rows: &[(&str, String)]) {
    let muted = theme::muted(ui.visuals().dark_mode);
    egui::Grid::new(id)
        .num_columns(2)
        .min_row_height(17.0)
        // A gap small enough for a date and its time to fit beside its label at the
        // inspector's narrowest; the values are at the right, so it is seldom seen.
        .spacing(egui::vec2(8.0, 8.0))
        .show(ui, |ui| {
            for (label, value) in rows {
                ui.label(egui::RichText::new(*label).size(12.0).color(muted));
                fact_value(ui, value);
                ui.end_row();
            }
        });
}

/// A fact's value at the right of its cell, wrapped to the cell's width. It is laid out
/// before its cell is taken, so the cell is as tall as the value: a layout filling the
/// row's height (from the frame before) would keep a row that was tall once, as on the
/// grid's first frame, when its column is still narrow, tall for good.
fn fact_value(ui: &mut Ui, value: &str) {
    let width = ui.available_width();
    let text = egui::WidgetText::from(egui::RichText::new(value).size(12.0));
    let (font, valign) = (egui::FontSelection::Default, egui::Align::Center);
    let job = text.into_layout_job(ui.style(), font, valign);
    let mut job = std::sync::Arc::unwrap_or_clone(job);
    job.wrap = egui::text::TextWrapping::wrap_at_width(width);
    job.halign = egui::Align::RIGHT;
    let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
    let size = egui::vec2(width, galley.size().y);
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| ui.add(egui::Label::new(galley)));
}

/// A short line in the inspector: 12 points, muted.
pub fn note(ui: &mut Ui, text: impl Into<String>) -> egui::Response {
    let muted = theme::muted(ui.visuals().dark_mode);
    ui.label(egui::RichText::new(text).size(12.0).color(muted))
}

/// A folded section of the inspector, as the workspace has them: a thin line above, then
/// its header, `name` (see [`section_name`]).
pub fn section(ui: &mut Ui, name: impl Into<egui::WidgetText>) -> egui::CollapsingHeader<'static> {
    ui.add(egui::Separator::default().spacing(10.0));
    egui::CollapsingHeader::new(name)
}

/// A section's name as its header shows it: 12 points.
pub fn section_name(title: &str) -> egui::RichText {
    egui::RichText::new(title).size(12.0)
}

/// The facts of the form field with the keyboard, as the inspector shows them (#230): its
/// name, kind, page and whether it is required, its length when it sets one, and how its
/// format shows a value and what its checks take, when they are Acrobat's standard ones
/// (#232). `None` when no field has the keyboard.
pub fn field_facts(t: &Tab) -> Option<Vec<(&'static str, String)>> {
    let form = &t.ed.form;
    let f = form.focused_field()?;
    let required = if f.required { "Yes" } else { "No" };
    let mut rows = vec![
        ("Name", f.name.clone()),
        ("Kind", fields::kind_name(&f.kind).into()),
        ("Page", t.page_name(form.focused_page()?)),
        ("Required", required.into()),
    ];
    if let FieldKind::Text {
        max_len: Some(n), ..
    } = f.kind
    {
        let s = if n == 1 { "" } else { "s" };
        rows.push(("Length", format!("Up to {n} character{s}")));
    }
    if let Some(shows) = f.scripts.shows() {
        rows.push(("Shown as", shows));
    }
    if let Some(takes) = f.scripts.takes() {
        rows.push(("Takes", takes));
    }
    if let Some(not_done) = form.calculated(&f.name) {
        let how = (f.scripts.calculate.as_ref())
            .map_or_else(|| "By a script of its own".to_string(), worked_out);
        let how = match not_done {
            Some(NotDone::Xfa) => "By Adobe Reader, with the form's XFA scripts".to_string(),
            Some(_) => format!("{how}, not by LimarePDF"),
            None => how,
        };
        rows.push(("Worked out", how));
    }
    Some(rows)
}

/// How a field is worked out from others (#232), for the inspector: the sum (and so on) of
/// the fields named, the formula in Acrobat's notation, or the fields its script reads.
pub fn worked_out(c: &Calculation) -> String {
    let of = quoted_list(c.reads());
    match (c.kind(), c.notation()) {
        (CalcKind::Sum, _) => format!("Sum of {of}"),
        (CalcKind::Product, _) => format!("Product of {of}"),
        (CalcKind::Average, _) => format!("Average of {of}"),
        (CalcKind::Smallest, _) => format!("Smallest of {of}"),
        (CalcKind::Largest, _) => format!("Largest of {of}"),
        (CalcKind::Formula, Some(n)) => display_line(n, 120),
        (CalcKind::Formula, None) if c.reads().is_empty() => "By a script of its own".into(),
        (CalcKind::Formula, None) => format!("By a script, from {of}"),
    }
}

/// What the field's own scripts would do, which don't run in LimarePDF (#232), for the
/// inspector: `None` when it has none. A calculation is said in the field's facts.
pub fn scripts_not_run(unread: &[Trigger]) -> Option<String> {
    let does: Vec<&str> = (unread.iter())
        .filter_map(|t| match t {
            Trigger::Format => Some("show its value"),
            Trigger::Keystroke => Some("check what is typed"),
            Trigger::Validate => Some("check the value kept"),
            Trigger::Calculate => None,
        })
        .collect();
    let list = match does.as_slice() {
        [] => return None,
        [one] => one.to_string(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    };
    let (s, run) = match does.len() {
        1 => ("", "doesn't"),
        _ => ("s", "don't"),
    };
    Some(format!("Its own script{s} to {list} {run} run here."))
}

/// The form field with the keyboard, under its facts: its description, why it can't be
/// filled in if it can't (a button: what it does), its scripts that don't run, the words its
/// font lacks, and Clear field.
fn field_ui(ui: &mut Ui, form: &FormUi, c: &Ctx) -> Option<Act> {
    let f = form.focused_field()?;
    if let Some(tip) = &f.tooltip {
        ui.label(tip);
    }
    if let Some(why) = form.focused_why() {
        note(ui, &why);
    }
    if let Some(Some(not_done)) = form.calculated(&f.name) {
        note(ui, fields::not_worked_out(not_done));
    }
    if let Some(said) = scripts_not_run(&f.scripts.unread) {
        note(ui, &said);
    }
    for line in form.focused_does().unwrap_or_default() {
        ui.label(line);
    }
    // Words of the value the field's font lacks, which go to an installed font (the text
    // design's question 4: allowed, and said).
    if let Some((said, why)) = form
        .typed_text()
        .and_then(|t| crate::page_text::fallback_note(&[(f.font, t)]))
    {
        note(ui, &said).on_hover_text(why);
    }
    act_button(ui, Act::ClearField, c).then_some(Act::ClearField)
}

/// Commands for the whole form, in the document's view and the field's (the document's
/// facts say how many fields it has).
fn form_ui(ui: &mut Ui, c: &Ctx) -> Option<Act> {
    let mut act = None;
    let mut shown = c.fields_shown;
    if ui.checkbox(&mut shown, "Highlight fields").changed() {
        act = Some(Act::ToggleFields);
    }
    for a in [
        Act::ResetForm,
        Act::ImportFormData,
        Act::ExportFormData,
        Act::FlattenForm,
    ] {
        if act_button(ui, a, c) {
            act = Some(a);
        }
    }
    act
}

/// The panel's collapsible sections: the one to open and scroll into view (`reveal`), the
/// one to close, and those found open.
struct Sections {
    reveal: Option<Section>,
    close: Option<Section>,
    open: Vec<Section>,
}

impl Sections {
    fn show(
        &mut self,
        ui: &mut Ui,
        this: Option<Section>,
        title: &str,
        body: impl FnOnce(&mut Ui),
    ) {
        let reveal = this.is_some() && self.reveal == this;
        let close = this.is_some() && self.close == this;
        let set = if close {
            Some(false)
        } else {
            reveal.then_some(true)
        };
        let r = section(ui, section_name(title))
            .id_salt(("inspector", title))
            .open(set)
            .show(ui, body);
        if reveal {
            r.header_response.scroll_to_me(Some(egui::Align::TOP));
        }
        // Open as the user left it, not while it folds away.
        let id = r.header_response.id;
        let state = egui::collapsing_header::CollapsingState::load(ui.ctx(), id);
        if state.is_some_and(|s| s.is_open()) {
            self.open.extend(this);
        }
    }
}

/// A full-width button for a registry command: icon and label, disabled when the
/// command is not available. Screen readers say the label alone. A long label wraps
/// rather than widening the panel (and the pages beside it with it).
fn act_button(ui: &mut Ui, act: Act, c: &Ctx) -> bool {
    let a = actions::get(act);
    let glyph = theme::icon(if a.icon.is_empty() { " " } else { a.icon }).size(16.0);
    // The label wraps, not the icon, which egui would take as the text to wrap.
    let label = egui::AtomExt::atom_shrink(a.label, true);
    let b = egui::Button::new((glyph, label))
        .wrap()
        .min_size(egui::vec2(ui.available_width(), 26.0))
        .frame_when_inactive(false);
    let r = ui.add_enabled((a.enabled)(c), b);
    set_name(&r, a.label);
    r.clicked()
}

fn range_row(ui: &mut Ui, text: &mut String) -> egui::Response {
    ui.horizontal(|ui| {
        ui.label("Pages");
        let r = crate::dialogs::pages_box(ui, text, Some(f32::INFINITY));
        set_name(&r, "Pages");
        r
    })
    .inner
}

/// A two-column grid of labels and controls, sized for the panel.
fn grid(ui: &mut Ui, id: &str, body: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, body);
}

/// A row of a grid: `label`, then a slider with its number, named by the label.
fn slider_row<N: egui::emath::Numeric>(
    ui: &mut Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    suffix: &str,
) -> egui::Response {
    row(ui, label, |ui| {
        ui.horizontal(|ui| slider(ui, value, range, suffix, label))
            .inner
    })
}

/// A row of a grid: `label`, then the control `add` makes, named by the label for screen
/// readers.
fn row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> egui::Response) -> egui::Response {
    ui.label(label);
    let r = add(ui);
    set_name(&r, label);
    ui.end_row();
    r
}

/// A page dimension in points, called `name`, shown in the units set (#242).
fn points<'a>(v: &'a mut f32, name: &'a str) -> Spin<'a, f32> {
    Spin::new(v, 36.0..=14400.0).length().name(name)
}

/// The Insert blank page section: a page of `size` (Letter, A4 or Legal at a click, the
/// sizes Resize pages gives them, or any width and height), inserted after page `after`
/// when its button is clicked.
fn blank_ui(ui: &mut Ui, size: &mut (f32, f32), after: usize) -> bool {
    ui.horizontal(|ui| {
        for name in ["Letter", "A4", "Legal"] {
            if ui.small_button(name).clicked() {
                let paper = NAMED_PAPERS.iter().find(|(n, _)| *n == name);
                *size = paper.map_or(*size, |(_, s)| *s);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.add(points(&mut size.0, "Width"));
        ui.label("×");
        ui.add(points(&mut size.1, "Height"));
    });
    ui.button(format!("Insert after page {}", after + 1))
        .clicked()
}

/// The numbering from page `first` on, until the next numbering the document has after it,
/// as it is; a change applies at once. `typing`: set when the prefix has the keyboard.
fn label_ui(
    ui: &mut Ui,
    s: &mut Label,
    first: usize,
    labelled: bool,
    typing: &mut Option<&'static str>,
) -> Option<Apply> {
    let name = |st: Option<LabelStyle>| st.map_or("Prefix only", LabelStyle::name);
    let mut apply = None;
    ui.horizontal(|ui| {
        ui.label("Style");
        let style = s.style;
        let r = egui::ComboBox::from_id_salt("label-style")
            .selected_text(name(s.style))
            .show_ui(ui, |ui| {
                for st in LabelStyle::ALL.map(Some).into_iter().chain([None]) {
                    ui.selectable_value(&mut s.style, st, name(st));
                }
            });
        set_name(&r.response, "Style");
        if s.style != style {
            apply = Some(Apply::Label(None));
        }
    });
    ui.horizontal(|ui| {
        ui.label("Prefix");
        let r = ui.add(egui::TextEdit::singleline(&mut s.prefix).desired_width(80.0));
        set_name(&r, "Prefix");
        if r.has_focus() {
            *typing = Some(LABEL_PREFIX);
        }
        if r.lost_focus() {
            apply = Some(Apply::Label(None));
        }
        ui.label("Start at");
        // A number box's change comes typed (Enter, or leaving it) or stepped.
        let start = Spin::new(&mut s.start, 1..=999_999_999).name("Start at");
        if ui.add_enabled(s.style.is_some(), start).changed() {
            apply = Some(Apply::Label(Some("label-start")));
        }
    });
    let shown = match s.style {
        Some(st) => format!("{}{}", s.prefix, st.format(s.start)),
        None => s.prefix.clone(),
    };
    note(ui, format!("Page {} is labelled “{shown}”.", first + 1));
    if labelled && ui.button("Remove all page labels").clicked() {
        return Some(Apply::RemoveLabels);
    }
    apply
}

/// The margins trimmed from the pages, as they are; a change crops at once (see
/// [`Tab::crop`]), Remove crop sets them to zero, and Trim white margins crops each page to
/// what is drawn on it (#248), a task: while another runs, it waits. While the section is
/// open the pages are shown whole with the crop box on them.
fn crop_ui(ui: &mut Ui, s: &mut Crop, busy: bool) -> Option<Apply> {
    range_row(ui, &mut s.pages);
    let mut apply = None;
    grid(ui, "crop", |ui| {
        for (name, i, key) in [
            ("Top", 0, "crop-top"),
            ("Bottom", 2, "crop-bottom"),
            ("Left", 3, "crop-left"),
            ("Right", 1, "crop-right"),
        ] {
            let v = &mut s.margins[i];
            let field = Spin::new(v, 0.0..=14400.0).length().name(name);
            if row(ui, name, |ui| ui.add(field)).changed() {
                apply = Some(Apply::Crop(Some(key)));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button("Remove crop").clicked() {
            s.margins = [0.0; 4];
            apply = Some(Apply::Crop(None));
        }
        let trim = ui.add_enabled(!busy, egui::Button::new("Trim white margins"));
        let hint = "Crop each page to what is drawn on it, with a little room round it";
        if trim.on_hover_text(hint).clicked() {
            apply = Some(Apply::TrimMargins);
        }
    });
    apply
}

/// Resizing pages to a paper size (#248): the paper by its name or its size, which way
/// round it goes, and the content scaled to fit inside the margins, keeping its proportions,
/// or kept at its size, centred. Returns true when Resize is pressed, which names how many
/// of the document's `count` pages it resizes; while a task runs, it waits.
fn resize_ui(ui: &mut Ui, s: &mut ResizeForm, count: usize, busy: bool) -> bool {
    range_row(ui, &mut s.pages);
    let paper = s.paper.get_or_insert_with(crate::app::local_paper);
    let ways = [
        PaperWay::AsEachPage,
        PaperWay::Portrait,
        PaperWay::Landscape,
    ];
    let way_name = |w: PaperWay| match w {
        PaperWay::AsEachPage => "As each page",
        PaperWay::Portrait => "Portrait",
        PaperWay::Landscape => "Landscape",
    };
    grid(ui, "resize", |ui| {
        let named = paper_name(*paper);
        // A size typed that has no name is shown as Custom; every paper listed at once.
        row(ui, "Paper", |ui| {
            egui::ComboBox::from_id_salt("resize-paper")
                .height(400.0)
                .selected_text(named.unwrap_or("Custom"))
                .show_ui(ui, |ui| {
                    for (name, size) in NAMED_PAPERS {
                        if ui.selectable_label(named == Some(name), name).clicked() {
                            *paper = size;
                        }
                    }
                })
                .response
        });
        ui.label("Size");
        ui.horizontal(|ui| {
            ui.add(points(&mut paper.0, "Width"));
            ui.label("×");
            ui.add(points(&mut paper.1, "Height"));
        });
        ui.end_row();
        row(ui, "Orientation", |ui| {
            egui::ComboBox::from_id_salt("resize-way")
                .selected_text(way_name(s.way))
                .show_ui(ui, |ui| {
                    for w in ways {
                        ui.selectable_value(&mut s.way, w, way_name(w));
                    }
                })
                .response
        });
    });
    ui.radio_value(&mut s.fit, ContentFit::ScaleToFit, "Scale to fit");
    ui.radio_value(&mut s.fit, ContentFit::KeepSize, "Keep its size");
    // The room the content keeps from the paper's edges, when it is fitted inside it.
    ui.add_enabled_ui(s.fit == ContentFit::ScaleToFit, |ui| {
        ui.label("Margins");
        grid(ui, "resize-margins", |ui| {
            for (name, said, i) in [
                ("Top", "Top margin", 0),
                ("Bottom", "Bottom margin", 2),
                ("Left", "Left margin", 3),
                ("Right", "Right margin", 1),
            ] {
                ui.label(name);
                let field = Spin::new(&mut s.margins[i], 0.0..=7200.0).length();
                ui.add(field.name(said));
                ui.end_row();
            }
        });
    });
    if s.fit == ContentFit::KeepSize {
        note(
            ui,
            "What passes the paper's edges doesn't show, but stays in the file.",
        );
    }
    let n = parse_page_range(&s.pages, count).map_or(0, |p| p.len());
    let label = match n {
        0 => "Resize pages".to_string(),
        1 => "Resize 1 page".to_string(),
        n => format!("Resize {n} pages"),
    };
    ui.add_enabled(!busy && n > 0, egui::Button::new(label))
        .clicked()
}

/// The document's properties (#255): the six fields, the dates, the custom properties, and
/// More metadata for the rest. A field is kept when Enter is pressed or it is left, and a
/// custom property removed at once: `Apply::Props` then. `f.typing`: set to the field that
/// has the keyboard.
fn meta_ui(ui: &mut Ui, f: &mut Forms) -> Option<Apply> {
    let mut kept = false;
    let typing = &mut f.typing;
    grid(ui, "meta", |ui| {
        for (label, field) in meta_fields(&mut f.meta) {
            let mut v = field.clone().unwrap_or_default();
            let edit = egui::TextEdit::singleline(&mut v).desired_width(f32::INFINITY);
            let r = row(ui, label, |ui| ui.add(edit));
            if r.changed() {
                *field = Some(v);
            }
            if r.has_focus() {
                *typing = Some(label);
            }
            kept |= r.lost_focus();
        }
    });
    // Facts, as the document's pages and paper are, wrapped so they never widen the panel.
    let dates: Vec<(&str, String)> = [("Created", &f.doc.created), ("Modified", &f.doc.modified)]
        .into_iter()
        .filter_map(|(label, date)| Some((label, md::shown_date(date.as_deref()?)?)))
        .collect();
    if !dates.is_empty() {
        ui.add_space(4.0);
        facts(ui, "document-dates", &dates);
    }
    if let Some(why) = &f.doc.unreadable {
        let why = display_line(why, 200);
        note(
            ui,
            format!(
                "LimarePDF can't read this document's XMP metadata ({why}): changes go to its \
                 document information alone."
            ),
        );
    }
    ui.add_space(6.0);
    note(ui, "Custom properties");
    let mut remove = None;
    let count = f.custom.len();
    let mut focus = std::mem::take(&mut f.focus_new);
    // Each property's name across the panel, its value and × under it: side by side, the
    // two are too narrow to read.
    for (i, (name, value)) in f.custom.iter_mut().enumerate() {
        if i > 0 {
            ui.add_space(4.0);
        }
        let edit = egui::TextEdit::singleline(name)
            .id_salt(("custom-name", i))
            .hint_text("Name")
            .desired_width(f32::INFINITY);
        let r = ui.add(edit);
        set_name(&r, "Custom property name");
        if focus && i + 1 == count {
            r.request_focus();
            focus = false;
        }
        ui.horizontal(|ui| {
            // What the × leaves, a point short so rounding never widens the panel.
            let gap = ui.spacing().item_spacing.x;
            let x_room = theme::icon_button_width(ui, crate::icon::X);
            let room = (ui.available_width() - x_room - gap - 1.0).max(0.0);
            let edit = egui::TextEdit::singleline(value)
                .id_salt(("custom-value", i))
                .hint_text("Value")
                .desired_width(room);
            let v = ui.add(edit);
            set_name(&v, &format!("Value of {}", display_line(name, 80)));
            for r in [&r, &v] {
                if r.has_focus() {
                    *typing = Some(CUSTOM);
                }
                kept |= r.lost_focus();
            }
            let what = format!("Remove {}", display_line(name, 80));
            if theme::icon_button(ui, crate::icon::X, &what).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(why) = &f.custom_problem {
        ui.add(
            egui::Label::new(egui::RichText::new(why).color(ui.visuals().error_fg_color)).wrap(),
        );
    }
    let mut apply = None;
    if let Some(i) = remove {
        f.custom.remove(i);
        apply = Some(Apply::Props);
    }
    // On two lines when they don't fit beside each other, so the panel keeps its width.
    ui.horizontal_wrapped(|ui| {
        if ui.button("Add property").clicked() {
            f.custom.push((String::new(), String::new()));
            f.focus_new = true;
        }
        let more = ui.button("More metadata…");
        let hint = "The copyright, the description's writer and every other field of the \
                    document's XMP metadata; templates of them";
        if more.on_hover_text(hint).clicked() {
            apply = Some(Apply::MoreMetadata);
        }
    });
    match kept {
        true => Some(Apply::Props),
        false => apply,
    }
}

/// How the document is being viewed now, for "Use current view".
struct Here {
    layout: OpenLayout,
    /// The side tab shown, when the side panel is open and on a tab a document can ask for.
    panel: Option<OpenPanel>,
    page: usize,
    pages: usize,
}

/// The document's opening view, as it is; a choice applies as it is made, so returns
/// `Some` then (with the name to join undo steps by, for the page number).
fn view_ui(
    ui: &mut Ui,
    v: &mut ViewPrefs,
    page: &mut usize,
    here: &Here,
) -> Option<Option<&'static str>> {
    let before = *v;
    let mut number = None;
    let layout_name = |l: Option<OpenLayout>| match l {
        None => "Not set",
        Some(OpenLayout::Continuous) => "Continuous pages",
        Some(OpenLayout::Facing) => "Facing pages",
        Some(OpenLayout::FacingCover) => "Facing, cover alone",
        Some(OpenLayout::Single) => "Single page",
    };
    let panel_name = |p: Option<OpenPanel>| match p {
        None => "Not set",
        Some(OpenPanel::Pages) => "Pages",
        Some(OpenPanel::Bookmarks) => "Bookmarks",
    };
    grid(ui, "view", |ui| {
        row(ui, "Layout", |ui| {
            egui::ComboBox::from_id_salt("view-layout")
                .selected_text(layout_name(v.layout))
                .show_ui(ui, |ui| {
                    for l in [None].into_iter().chain(OpenLayout::ALL.map(Some)) {
                        ui.selectable_value(&mut v.layout, l, layout_name(l));
                    }
                })
                .response
        });
        row(ui, "Side panel", |ui| {
            egui::ComboBox::from_id_salt("view-panel")
                .selected_text(panel_name(v.panel))
                .show_ui(ui, |ui| {
                    for p in [None].into_iter().chain(OpenPanel::ALL.map(Some)) {
                        ui.selectable_value(&mut v.panel, p, panel_name(p));
                    }
                })
                .response
        });
        ui.label("Page");
        ui.horizontal(|ui| {
            let mut set = v.page.is_some();
            ui.checkbox(&mut set, "Open at");
            let mut n = *page + 1;
            let field = Spin::new(&mut n, 1..=here.pages.max(1)).name("Page to open at");
            let r = ui.add_enabled(set, field);
            *page = n - 1;
            v.page = set.then_some(*page);
            number = Some(r);
        });
        ui.end_row();
    });
    if ui
        .button("Use current view")
        .on_hover_text("Set this document's layout, side panel and page as you see them now.")
        .clicked()
    {
        *page = here.page;
        *v = ViewPrefs {
            layout: Some(here.layout),
            panel: here.panel,
            page: Some(here.page),
        };
        return Some(None);
    }
    match number {
        Some(r) if r.changed() => Some(Some("view-page")),
        _ => (*v != before).then_some(None),
    }
}

fn security_ui(ui: &mut Ui, s: &mut Sec) -> bool {
    ui.checkbox(&mut s.enabled, "Protect with passwords when saving");
    ui.add_enabled_ui(s.enabled, |ui| {
        grid(ui, "sec", |ui| {
            ui.label("Open");
            let r = ui
                .add(egui::TextEdit::singleline(&mut s.user).password(true))
                .on_hover_text("Needed to open the document");
            set_name(&r, "Open password");
            ui.end_row();
            ui.label("Permissions");
            let r = ui
                .add(egui::TextEdit::singleline(&mut s.owner).password(true))
                .on_hover_text(
                    "Needed to change the permissions. Left empty, a random one nobody knows \
                     is used",
                );
            set_name(&r, "Permissions password");
            ui.end_row();
            let name = |c: Cipher| match c {
                Cipher::Rc4_40 => "40-bit RC4 (weak)",
                Cipher::Rc4_128 => "128-bit RC4 (weak)",
                Cipher::Aes128 => "128-bit AES",
                Cipher::Aes256 => "256-bit AES",
            };
            row(ui, "Encryption", |ui| {
                egui::ComboBox::from_id_salt("cipher")
                    .selected_text(name(s.cipher))
                    .show_ui(ui, |ui| {
                        for c in [
                            Cipher::Aes256,
                            Cipher::Aes128,
                            Cipher::Rc4_128,
                            Cipher::Rc4_40,
                        ] {
                            ui.selectable_value(&mut s.cipher, c, name(c));
                        }
                    })
                    .response
            });
        });
        ui.label("Allow:");
        ui.checkbox(&mut s.r.print, "Printing");
        ui.checkbox(&mut s.r.print_high_quality, "High-resolution printing");
        ui.checkbox(&mut s.r.modify, "Modifying");
        ui.checkbox(&mut s.r.copy, "Copying content");
        ui.checkbox(&mut s.r.annotate, "Commenting");
        ui.checkbox(&mut s.r.fill_forms, "Filling form fields");
        ui.checkbox(&mut s.r.assemble, "Page assembly");
        note(ui, "Other apps may ignore these.");
    });
    note(ui, "Applies when you save.");
    ui.button("Apply").clicked()
}

/// What happened in a stamp section: its button was pressed (Add to pages, or Add
/// another), or a text field was left.
#[derive(Default)]
struct Press {
    add: bool,
    left: bool,
}

/// A text field of a stamp section, which notes in `p` when it is left; a grid row named
/// `label`, its id made from the tab's `scope`. What Helvetica (or its embedded face) can't
/// write isn't typed, as on the page; the note doesn't point to installed fonts, as a stamp
/// can't be set in one.
fn stamp_text(ui: &mut Ui, scope: egui::Id, label: &str, text: &mut String, p: &mut Press) {
    let id = scope.with(("stamp-text", label));
    let note = id.with("refused");
    let ctx = ui.ctx().clone();
    let mut refused: page_text::Refused = ctx.data(|d| d.get_temp(note)).unwrap_or_default();
    let helvetica = limarepdf_core::FontChoice::default();
    let focused = ctx.memory(|m| m.has_focus(id));
    if let Some(c) = focused
        .then(|| page_text::leave_out_untypable(ui, true, helvetica))
        .flatten()
    {
        refused.mark(&ctx, page_text::note(&c).to_string());
    }
    let field = egui::TextEdit::singleline(text)
        .id(id)
        .desired_width(f32::INFINITY);
    let mut out = None;
    let r = row(ui, label, |ui| {
        let o = field.show(ui);
        let r = o.response.response.clone();
        out = Some(o);
        r
    });
    p.left |= r.lost_focus();
    if let Some(out) = &out {
        refused.show(&ctx, out, id);
    }
    ctx.data_mut(|d| d.insert_temp(note, refused));
}

/// The button of a stamp section. Before one is added, it is shown on the pages and Add
/// to pages adds it (`ready`: there is something to add); once added (`linked`), changes
/// update it and Add another adds one more.
fn stamp_button(ui: &mut Ui, linked: bool, ready: bool, what: &str, p: &mut Press) {
    if linked {
        note(ui, format!("Changes update the {what} just added."));
        p.add |= ui.button("Add another").clicked();
    } else {
        let add = egui::Button::new("Add to pages");
        p.add |= ui.add_enabled(ready, add).clicked();
    }
}

/// The change a stamp section asks for: adding one when its button was pressed; else, when
/// the form is linked to a stamp and says something else (`behind`), updating it once
/// nothing is being dragged, typed or picked (a colour applies when its picker closes).
fn stamp_change(ui: &Ui, kind: Stamp, p: Press, behind: bool) -> Option<Apply> {
    if p.add {
        return Some(Apply::Stamp {
            kind,
            update: false,
        });
    }
    let settled = p.left || !changing(ui.ctx());
    (behind && settled).then_some(Apply::Stamp { kind, update: true })
}

/// Whether a setting may still be changing: something is dragged (the pointer is held),
/// typed (a text field has the keyboard) or picked (a picker is open). A stamp's settings
/// settle once nothing is.
pub fn changing(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.pointer.any_down())
        || ctx.egui_wants_keyboard_input()
        || egui::Popup::is_any_open(ctx)
}

fn watermark_ui(ui: &mut Ui, scope: egui::Id, s: &mut Wm, linked: bool) -> Press {
    let mut p = Press::default();
    ui.horizontal(|ui| {
        ui.radio_value(&mut s.picture, false, "Text");
        ui.radio_value(&mut s.picture, true, "Picture");
    });
    grid(ui, "wm", |ui| {
        if s.picture {
            ui.label("Picture");
            ui.horizontal(|ui| {
                if ui.button("Choose…").clicked() {
                    let d = crate::app::chooser(ui.ctx());
                    let d = d.add_filter("Images (PNG, JPEG, TIFF)", &IMAGE_EXTS);
                    if let Some(p) = crate::app::App::pick_file(d) {
                        s.image = Some(p);
                    }
                }
                match s.image.as_ref().and_then(|p| p.file_name()) {
                    Some(n) => ui.label(n.to_string_lossy()),
                    None => ui.weak("none chosen"),
                };
            });
            ui.end_row();
            slider_row(ui, "Size", &mut s.scale, 5.0..=100.0, "% of page");
        } else {
            stamp_text(ui, scope, "Text", &mut s.text, &mut p);
            slider_row(ui, "Size", &mut s.size, 12.0..=300.0, "");
        }
        slider_row(ui, "Opacity", &mut s.opacity, 0.02..=1.0, "");
        slider_row(ui, "Rotation", &mut s.rotation, -90.0..=90.0, "°");
        if !s.picture {
            row(ui, "Colour", |ui| {
                crate::editor::color_button(ui, &mut s.color, "Colour")
            });
        }
    });
    ui.radio_value(&mut s.foreground, true, "Above the content");
    ui.radio_value(&mut s.foreground, false, "Behind the content");
    p.left |= range_row(ui, &mut s.range).lost_focus();
    stamp_button(ui, linked, s.ready(), "watermark", &mut p);
    p
}

fn header_footer_ui(ui: &mut Ui, scope: egui::Id, s: &mut Hf, linked: bool) -> Press {
    let mut p = Press::default();
    note(ui, "Tokens: {page}  {pages}  {date}  {bates}");
    grid(ui, "hf", |ui| {
        let sides = ["left", "centre", "right"];
        for (name, line) in [("Header", &mut s.header), ("Footer", &mut s.footer)] {
            for (side, text) in sides.iter().zip(line.iter_mut()) {
                stamp_text(ui, scope, &format!("{name}, {side}"), text, &mut p);
            }
        }
        row(ui, "Font size", |ui| {
            ui.add(Spin::new(&mut s.size, 5.0..=48.0).name("Font size"))
        });
        row(ui, "Margin", |ui| {
            let margin = Spin::new(&mut s.margin, 10.0..=144.0).length();
            ui.add(margin.name("Margin"))
        });
    });
    ui.checkbox(&mut s.bates, "Bates numbering")
        .on_hover_text("Without a {bates} token the number goes at the bottom right.");
    ui.add_enabled_ui(s.bates, |ui| {
        grid(ui, "bates", |ui| {
            stamp_text(ui, scope, "Prefix", &mut s.prefix, &mut p);
            stamp_text(ui, scope, "Suffix", &mut s.suffix, &mut p);
            row(ui, "Digits", |ui| {
                ui.add(Spin::new(&mut s.digits, 1..=12).name("Digits"))
            });
            row(ui, "Start", |ui| {
                ui.add(Spin::new(&mut s.start, 0..=999_999_999).name("Start"))
            });
        });
    });
    p.left |= range_row(ui, &mut s.range).lost_focus();
    stamp_button(ui, linked, true, "headers and footers", &mut p);
    p
}

/// The language OCR reads, in every document and with the area tool too (#228). One read
/// with a language file says where to download it and adds it, until it is added; then
/// it can be removed.
fn ocr_language_ui(ui: &mut Ui, p: &Parts) -> Option<Apply> {
    let mut chosen = p.ocr_language;
    grid(ui, "ocr", |ui| {
        row(ui, "Language", |ui| {
            // A long name is cut short to the panel's width rather than widening it, and
            // shown whole on hover.
            egui::ComboBox::from_id_salt("ocr-language")
                .width(ui.available_width())
                .truncate()
                .selected_text(chosen.name())
                .show_ui(ui, |ui| {
                    for l in OcrLanguage::ALL {
                        ui.selectable_value(&mut chosen, l, l.name());
                    }
                })
                .response
                .on_hover_text(chosen.name())
        });
    });
    if chosen != p.ocr_language {
        return Some(Apply::OcrLanguage(chosen));
    }
    let file = chosen.file()?;
    if p.ocr_ready {
        let remove = egui::Button::new("Remove language file");
        return (ui.add_enabled(!p.busy, remove).clicked()).then_some(Apply::RemoveOcrLanguage);
    }
    let mb = (file.size as f64 / 1e6).round();
    let text = format!(
        "{} is read with a language file ({mb} MB): download it, then add it. LimarePDF \
         checks it is the file published.",
        chosen.name()
    );
    note(ui, text);
    let mut apply = None;
    ui.horizontal(|ui| {
        if ui.link("Download").on_hover_text(file.url).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(file.url));
        }
        let add = egui::Button::new("Add language file…");
        if ui.add_enabled(!p.busy, add).clicked() {
            apply = Some(Apply::AddOcrLanguage);
        }
    });
    apply
}

fn scan_ui(ui: &mut Ui, pages: &mut String, o: &mut ScanOptions, busy: bool) -> bool {
    note(ui, "Only pages that are one full-page image.");
    range_row(ui, pages);
    grid(ui, "scan", |ui| {
        let label = |m: ScanMode| match m {
            ScanMode::Auto => "Automatic",
            ScanMode::BlackWhite => "Black and white",
            ScanMode::Gray => "Greyscale",
            ScanMode::Color => "Colour",
        };
        row(ui, "Store as", |ui| {
            egui::ComboBox::from_id_salt("scan-mode")
                .selected_text(label(o.mode))
                .show_ui(ui, |ui| {
                    for m in [
                        ScanMode::Auto,
                        ScanMode::BlackWhite,
                        ScanMode::Gray,
                        ScanMode::Color,
                    ] {
                        ui.selectable_value(&mut o.mode, m, label(m));
                    }
                })
                .response
        });
        ui.label("Image resolution").on_hover_text(
            "Greyscale and colour images above this are downsampled, \
             but not small print that Automatic keeps greyscale",
        );
        let dpi = Spin::new(&mut o.max_dpi, 72.0..=600.0).suffix(" dpi");
        ui.add(dpi.name("Image resolution"));
        ui.end_row();
        slider_row(ui, "JPEG quality", &mut o.jpeg_quality, 10..=100, "");
    });
    ui.checkbox(&mut o.deskew, "Straighten tilted pages");
    ui.checkbox(&mut o.despeckle, "Remove specks (black and white)");
    ui.add_enabled(!busy, egui::Button::new("Optimise"))
        .clicked()
}

fn export_ui(ui: &mut Ui, s: &mut Export, busy: bool) -> bool {
    note(
        ui,
        "One file per page, named after the document and the page number.",
    );
    range_row(ui, &mut s.pages);
    grid(ui, "export", |ui| {
        ui.label("Format");
        ui.horizontal(|ui| {
            ui.radio_value(&mut s.jpeg, false, "PNG");
            ui.radio_value(&mut s.jpeg, true, "JPEG");
        });
        ui.end_row();
        row(ui, "Resolution", |ui| {
            let dpi = Spin::new(&mut s.dpi, MIN_DPI..=MAX_DPI).suffix(" dpi");
            ui.add(dpi.name("Resolution"))
        });
        ui.label("JPEG quality");
        ui.add_enabled_ui(s.jpeg, |ui| {
            ui.horizontal(|ui| slider(ui, &mut s.quality, 10..=100, "", "JPEG quality"));
        });
        ui.end_row();
    });
    ui.add_enabled(!busy, egui::Button::new("Choose folder…"))
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_collapse_runs() {
        let set: BTreeSet<usize> = [0, 1, 2, 4, 6, 7].into();
        assert_eq!(range_text(&set), "1-3,5,7-8");
        assert_eq!(range_text(&[3].into()), "4");
    }

    /// A paper with a name is called by it in any units, either way round; one without is
    /// given in the units chosen (#242).
    #[test]
    fn a_paper_without_a_name_is_given_in_the_units() {
        assert_eq!(paper((842.0, 595.0), Unit::Mm), "A4");
        assert_eq!(paper((612.0, 936.0), Unit::In), "8.5 × 13 in");
        assert_eq!(paper((612.0, 936.0), Unit::Mm), "215.9 × 330.2 mm");
        assert_eq!(paper((612.0, 936.0), Unit::Pt), "612 × 936 pt");
        let sizes = [(612.0, 792.0), (612.0, 936.0)];
        assert_eq!(paper_of(sizes.into_iter(), Unit::In), "Mixed");
        assert_eq!(paper_of(std::iter::once(sizes[1]), Unit::In), "8.5 × 13 in");
    }

    #[test]
    fn security_form_round_trips() {
        assert!(Sec::default().encryption().is_none());
        let form = Sec {
            enabled: true,
            user: "open".into(),
            owner: String::new(),
            cipher: Cipher::Aes128,
            r: Restrictions::default(),
        };
        let e = form.encryption().unwrap();
        // An empty permissions password stays empty, for core to write a random one: it
        // isn't the open password.
        assert_eq!(e.owner_password, "");
        let back = Sec::of(Some(&e));
        assert!(back.enabled);
        assert_eq!((back.user.as_str(), back.cipher), ("open", Cipher::Aes128));
        assert!(!Sec::of(None).enabled);
    }
}
