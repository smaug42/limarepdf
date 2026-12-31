//! Settings kept between runs, in LimarePDF's settings folder:
//!
//! - Linux and other Unix: `$XDG_CONFIG_HOME/limarepdf/`, else `~/.config/limarepdf/`
//! - macOS: `~/Library/Application Support/limarepdf/`
//! - Windows: `%APPDATA%\limarepdf\`
//!
//! `settings.txt` holds `key = value` lines; unknown keys and bad values are ignored. The
//! files stay on this computer. Failing to read them is not an error; failing to write them
//! is said ([`Unsaved`]), and what was changed works until the app closes.

use crate::editor::{NewLook, Tool};
use crate::own_patterns::{OwnPattern, MAX_PATTERNS};
use crate::redact_codes::{CodeList, MAX_CODES, MAX_LISTS};
use crate::signing::SignKit;
use anyhow::Context as _;
use eframe::egui::ThemePreference;
use limarepdf_core::page_colours::PageColours;
use limarepdf_core::print::{
    Binding, Orientation, PageOrder, PerSheet, Scale, MAX_PERCENT, PAGES_PER_SHEET,
};
pub use limarepdf_core::settings_dir;
use limarepdf_core::{
    Align, BorderStyle, ButtonMark, Family, FieldFont, FieldLook, NewField, OpenLayout, RedactLook,
    StampColor, MAX_OVERLAY, OVERLAY_SIZES,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Writes one of LimarePDF's own files (settings, saved signatures, recent files), making
/// its folder first. Returns why it couldn't be written, or, written, why the system
/// couldn't confirm it is safely on disk.
pub fn write_own(file: &Path, text: &[u8]) -> anyhow::Result<Option<String>> {
    #[cfg(test)]
    if write_seam::fails() {
        anyhow::bail!("a test made this write fail");
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    }
    crate::app::unconfirmed(limarepdf_core::write_file(file, text))
}

/// A test seam (A-11): chosen writes through [`write_own`] on the test's thread fail.
#[cfg(test)]
pub mod write_seam {
    use std::cell::RefCell;

    thread_local! {
        /// The writes counted since [`fail_writes`], and which of them fail.
        static FAILS: RefCell<(usize, Vec<usize>)> = const { RefCell::new((0, Vec::new())) };
    }

    /// From now on, this thread's writes numbered in `at` (from 1) fail.
    pub fn fail_writes(at: &[usize]) {
        FAILS.with_borrow_mut(|f| *f = (0, at.to_vec()));
    }

    pub(super) fn fails() -> bool {
        FAILS.with_borrow_mut(|(n, at)| {
            *n += 1;
            at.contains(n)
        })
    }
}

/// Writes dictionary `stem` into `folder` as its `.aff` and `.dic`, in place of any there,
/// never leaving the two mixed (A-11): a dictionary is listed by its `.dic`, so the old one
/// goes first, and when either new file can't be written, the pair there before is put back
/// (the new `.aff` removed, when there was none). Returns what [`write_own`] does.
pub fn write_dictionary(
    folder: &Path,
    stem: &str,
    aff: &[u8],
    dic: &[u8],
) -> anyhow::Result<Option<String>> {
    let aff_file = folder.join(format!("{stem}.aff"));
    let dic_file = folder.join(format!("{stem}.dic"));
    let before = |file: &Path| match std::fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", file.display())),
    };
    let (old_aff, old_dic) = (before(&aff_file)?, before(&dic_file)?);
    if old_dic.is_some() {
        std::fs::remove_file(&dic_file)
            .with_context(|| format!("removing {}", dic_file.display()))?;
    }
    let written = write_own(&aff_file, aff).and_then(|a| Ok(write_own(&dic_file, dic)?.or(a)));
    let Err(e) = written else {
        return written;
    };
    // The `.aff` first: once the `.dic` is back, the pair is listed again.
    let back = match &old_aff {
        Some(bytes) => write_own(&aff_file, bytes).map(drop),
        None => match std::fs::remove_file(&aff_file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("removing {}", aff_file.display()))
            }
            _ => Ok(()),
        },
    };
    let back = back.and_then(|()| match &old_dic {
        Some(bytes) => write_own(&dic_file, bytes).map(drop),
        None => Ok(()),
    });
    match back {
        Err(b) if old_dic.is_some() => Err(anyhow::anyhow!(
            "{e:#}; the {stem} dictionary there before couldn't be put back either ({b:#}), so \
             it is no longer listed: add it again"
        )),
        _ => Err(e),
    }
}

/// Something of LimarePDF's own that couldn't be saved, for the app to say: a title and a
/// message.
pub type Unsaved = (String, String);

/// What [`write_own`] writing `what` ("its settings") left to say, if anything.
pub fn unsaved(what: &str, written: anyhow::Result<Option<String>>) -> Option<Unsaved> {
    match written {
        Ok(None) => None,
        Ok(Some(why)) => Some((
            "Settings not confirmed".into(),
            format!(
                "LimarePDF saved {what}, but your system couldn't confirm the file is safely on \
                 disk ({why}). If the computer loses power, the latest changes may be lost."
            ),
        )),
        Err(e) => Some((
            "Settings not saved".into(),
            format!(
                "LimarePDF couldn't save {what} ({e:#}). What you change works until LimarePDF \
                 closes, but won't be kept for next time."
            ),
        )),
    }
}

/// How pages are laid out in the view.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Layout {
    /// One column, scrolling through the document.
    #[default]
    Continuous,
    /// Two pages side by side, scrolling through the document.
    Facing,
    /// One page at a time.
    Single,
}

impl Layout {
    fn name(self) -> &'static str {
        match self {
            Layout::Continuous => "continuous",
            Layout::Facing => "facing",
            Layout::Single => "single",
        }
    }

    /// The layout and cover page choice a document's preference asks for; `cover` is kept
    /// when the preference doesn't say.
    pub fn from_open(l: OpenLayout, cover: bool) -> (Self, bool) {
        match l {
            OpenLayout::Continuous => (Layout::Continuous, cover),
            OpenLayout::Single => (Layout::Single, cover),
            OpenLayout::Facing => (Layout::Facing, false),
            OpenLayout::FacingCover => (Layout::Facing, true),
        }
    }

    /// This layout as a document's preference.
    pub fn to_open(self, cover: bool) -> OpenLayout {
        match self {
            Layout::Continuous => OpenLayout::Continuous,
            Layout::Single => OpenLayout::Single,
            Layout::Facing if cover => OpenLayout::FacingCover,
            Layout::Facing => OpenLayout::Facing,
        }
    }
}

/// The accent colour: the desktop's where it says one, else LimarePDF's teal; or always
/// LimarePDF's.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Accent {
    #[default]
    Desktop,
    LimarePdf,
}

/// How pages are coloured on screen: a fixed mode, or Dark while the app's theme is dark.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PageLook {
    Automatic,
    Fixed(PageColours),
}

impl Default for PageLook {
    fn default() -> Self {
        PageLook::Fixed(PageColours::Normal)
    }
}

impl PageLook {
    fn name(self) -> &'static str {
        match self {
            PageLook::Automatic => "automatic",
            PageLook::Fixed(PageColours::Normal) => "normal",
            PageLook::Fixed(PageColours::Dark) => "dark",
            PageLook::Fixed(PageColours::HighContrast) => "high_contrast",
            PageLook::Fixed(PageColours::Sepia) => "sepia",
        }
    }

    fn from_name(s: &str) -> Self {
        match s {
            "automatic" => PageLook::Automatic,
            "dark" => PageLook::Fixed(PageColours::Dark),
            "high_contrast" => PageLook::Fixed(PageColours::HighContrast),
            "sepia" => PageLook::Fixed(PageColours::Sepia),
            _ => PageLook::default(),
        }
    }

    /// The mode in force while the app's theme is dark or light.
    pub fn mode(self, dark_theme: bool) -> PageColours {
        match self {
            PageLook::Automatic if dark_theme => PageColours::Dark,
            PageLook::Automatic => PageColours::Normal,
            PageLook::Fixed(m) => m,
        }
    }
}

/// How many stamp pictures, and how many stamp wordings of your own, are remembered.
pub const STAMP_PICTURES: usize = 5;
pub const STAMP_WORDINGS: usize = 5;

/// The window's size in points when none is remembered, the smallest it can be, and the
/// largest a remembered size opens at (so a size kept on a big monitor stays usable on a
/// smaller one).
pub const WINDOW_DEFAULT: [f32; 2] = [1200.0, 850.0];
pub const WINDOW_MIN: [f32; 2] = [640.0, 420.0];
pub const WINDOW_MAX: [f32; 2] = [3840.0, 2160.0];
/// The zoom Organise's cards start at, and the smallest and largest (NEW-14).
pub const ORGANISE_ZOOM: f32 = 0.2;
pub const ORGANISE_MIN: f32 = 0.08;
pub const ORGANISE_MAX: f32 = 0.6;
/// The panel widths kept, in points: from the narrowest a panel goes
/// ([`crate::panels::NARROWEST`]) to half the widest window.
const PANEL_WIDTHS: std::ops::RangeInclusive<f32> = crate::panels::NARROWEST..=WINDOW_MAX[0] / 2.0;
/// The grid's spacings, in points, from a millimetre to ten inches, and its divisions (#242).
pub const GRID_SPACINGS: std::ops::RangeInclusive<f32> = 2.8..=720.0;
pub const GRID_DIVISIONS: std::ops::RangeInclusive<u32> = 1..=20;

/// The number in a setting's `text`; `None` when it isn't a finite one (L-03), as "NaN",
/// "inf" and a number too big to hold (which reads as infinity) aren't sizes.
fn finite(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

/// A window size within [`WINDOW_MIN`] and [`WINDOW_MAX`], in whole points; `None` when it
/// isn't a real size (not a number, or under 100 points either way, as when minimized).
fn window_size([w, h]: [f32; 2]) -> Option<[f32; 2]> {
    let ok = |v: f32| v.is_finite() && v >= 100.0;
    (ok(w) && ok(h)).then(|| {
        [
            w.round().clamp(WINDOW_MIN[0], WINDOW_MAX[0]),
            h.round().clamp(WINDOW_MIN[1], WINDOW_MAX[1]),
        ]
    })
}

pub struct Settings {
    pub theme: ThemePreference,
    /// Page colours on screen, and whether pictures are recoloured too.
    pub page_look: PageLook,
    pub pictures_too: bool,
    pub layout: Layout,
    /// In the facing layout, the first page is shown alone on the right, as in a book.
    pub cover: bool,
    /// The colours text markup was last made in: indices into
    /// [`crate::markup::HIGHLIGHTS`] and [`crate::markup::LINES`].
    pub highlight: usize,
    pub line: usize,
    /// The name written into comments and markup; `None` until it is set, meaning the
    /// system user name. Empty writes no name.
    pub author: Option<String>,
    /// Text stamps get a line with the author's name and the date.
    pub stamp_name_date: bool,
    /// Pictures used as stamps, the latest first, at most [`STAMP_PICTURES`].
    pub stamp_pictures: Vec<PathBuf>,
    /// Stamp wordings of your own and their colours, the latest first, at most
    /// [`STAMP_WORDINGS`].
    pub stamp_wordings: Vec<(String, StampColor)>,
    /// Saved signatures and initials, kept in their own file beside this one.
    pub sign: SignKit,
    /// The look each kind of new form field is given, chosen with Use this look for new
    /// fields (#231): one a kind at most.
    pub field_looks: Vec<(NewField, NewLook)>,
    /// The look new redaction marks are given once applied (#253), as the redaction tool's
    /// panel or Use this look for new marks left it. An installed family is named in
    /// `redact_family` until the installed fonts have been read, Helvetica meanwhile
    /// ([`Settings::find_redact_family`]).
    pub redact_look: RedactLook,
    pub redact_family: Option<String>,
    /// Lists of redaction codes of your own, at most [`MAX_LISTS`] of [`MAX_CODES`] codes.
    pub redact_codes: Vec<CodeList>,
    /// Patterns of your own for Search to find (#254), at most [`MAX_PATTERNS`].
    pub patterns: Vec<OwnPattern>,
    /// Keep recovery copies of documents with unsaved changes (on unless turned off).
    pub recovery: bool,
    /// Whether the user wants the side panel and the inspector open (both on
    /// unless closed). A narrow window may fold them away for now without changing this.
    pub navigation_panel: bool,
    pub inspector_panel: bool,
    /// The widths the user gave the inspector and the side panel's views by moving their
    /// edges, in points, by the app's id for the panel ("inspector", "side-comments"); the
    /// others start at the workspace's widths (ENH-08).
    pub panel_widths: BTreeMap<String, f32>,
    /// The selection's controls are in the inspector instead of a bar floating by the
    /// selection.
    pub controls_docked: bool,
    /// The placing tools pinned to stay active after putting something down.
    pub keep_tools: Vec<Tool>,
    /// Form fields are tinted, and required ones outlined (on unless turned off).
    pub fields_shown: bool,
    /// Pages are called by the document's page labels, where it has them, rather than by
    /// their numbers (on unless turned off).
    pub page_labels: bool,
    /// Features planned but not built show, greyed, where they will be (ENH-41; on unless
    /// turned off).
    pub show_planned: bool,
    /// The band's commands on one row, as icons (their names on hover); off unless chosen.
    pub compact_commands: bool,
    /// The Minimal interface: one quiet row of commands in place of the commands row and
    /// the band (ENH-45); off, the Full interface, unless chosen.
    pub minimal: bool,
    /// Page text is edited a paragraph at a time where it can be (Edit > Text flow's
    /// Paragraph, NEW-01); off, a line at a time, unless chosen.
    pub paragraphs: bool,
    /// Objects moved or resized snap to the page's and other objects' edges and middles
    /// (Edit > Arrange's Snap to objects, NEW-08; on unless turned off).
    pub snap: bool,
    /// The units lengths are shown in (#242): the rulers, and the boxes for places, sizes
    /// and margins; `None` until chosen, the region's then (`App::units`).
    pub units: Option<crate::units::Unit>,
    /// Rulers along the top and left of the pages (View's Rulers, #242; off unless shown).
    pub rulers: bool,
    /// The grid drawn over the pages (View's Grid, #242; off unless shown).
    pub grid: bool,
    /// How far apart the grid's main lines are, in points, and how many parts the fainter
    /// lines divide each space into; `None` until set, the units' at first then
    /// ([`crate::rulers::Grid::first`]).
    pub grid_spacing: Option<f32>,
    pub grid_divisions: Option<u32>,
    /// What is moved or resized snaps to the grid's lines while it shows (Snap to grid; off
    /// unless turned on).
    pub snap_grid: bool,
    /// The guides dragged onto the pages from the rulers show, and what is moved or resized
    /// snaps to them (View's Guides, #242; shown unless hidden).
    pub guides: bool,
    /// The zoom Organise shows the pages at, as cards (NEW-14).
    pub organise_zoom: f32,
    /// Spelling is checked as one types (Review > Proofing > Language's Check spelling as
    /// you type, NEW-06; on unless turned off).
    pub spelling: bool,
    /// The language chosen in Review > Proofing > Language, by its key (`spell::Language`);
    /// `None` until one is chosen.
    pub spelling_language: Option<String>,
    /// The printer last printed to, chosen in Print when it is listed (ENH-47).
    pub print_printer: Option<String>,
    /// The paper last printed on with each printer, by the printer's name: the paper's id
    /// (ENH-14).
    pub print_papers: BTreeMap<String, String>,
    /// The orientation and scale last printed with.
    pub print_orientation: Orientation,
    pub print_scale: Scale,
    /// The pages a sheet last printed with, their order and borders (NEW-05).
    pub print_per_sheet: PerSheet,
    /// Whether the last printout was a booklet, and the binding last chosen; which sides it
    /// printed isn't kept, so that a later printout never prints the backs alone unasked.
    pub print_booklet: bool,
    pub print_binding: Binding,
    /// The picture quality Reduce file size last used (ENH-19), as Word remembers it.
    pub reduce_quality: limarepdf_core::PictureQuality,
    /// Copy fields to other pages last made separate fields, not the same field (#402).
    pub copy_fields_separate: bool,
    /// The format Export form data last wrote (#233, #428): FDF until another is chosen.
    pub form_data_format: limarepdf_core::DataFormat,
    /// The language chosen in the Recognise text tool, which the area tool reads too (#228).
    pub ocr_language: limarepdf_core::OcrLanguage,
    /// The fonts Make text editable writes in, chosen in the Recognise text tool (#349).
    pub ocr_fonts: limarepdf_core::EditableFonts,
    pub accent: Accent,
    /// The folder Open and Save As start in, set in Settings (ENH-49), as Word's default
    /// file location; `None` for the one the system's chooser last used.
    pub folder: Option<PathBuf>,
    /// The timestamp server set in Settings (#249), as typed; empty for none.
    pub timestamp_server: String,
    /// The signing window's tick box asking it for a timestamp, as it was last left: on
    /// until it is unticked.
    pub timestamp_signatures: bool,
    /// The window's size in points when it isn't maximized, and whether it was maximized,
    /// when the app last closed.
    pub window: [f32; 2],
    pub window_maximized: bool,
    /// Where they are saved; `None` when there is no settings folder.
    file: Option<PathBuf>,
    /// What couldn't be saved last, until the app says it ([`Settings::take_unsaved`]).
    unsaved: Option<Unsaved>,
    /// A signature or initials saved for next time that couldn't be, until the app says
    /// it ([`Settings::take_sign_unsaved`]).
    sign_unsaved: Option<String>,
}

/// Each kind of new form field, as its remembered look's line names it.
const FIELD_KINDS: [(NewField, &str); 7] = [
    (NewField::Text, "text"),
    (NewField::Checkbox, "checkbox"),
    (NewField::Radio, "radio"),
    (NewField::Dropdown, "dropdown"),
    (NewField::List, "list"),
    (NewField::Button, "button"),
    (NewField::Signature, "signature"),
];
const BORDER_STYLES: [(BorderStyle, &str); 5] = [
    (BorderStyle::Solid, "solid"),
    (BorderStyle::Dashed, "dashed"),
    (BorderStyle::Beveled, "bevelled"),
    (BorderStyle::Inset, "inset"),
    (BorderStyle::Underline, "underline"),
];
const ALIGNS: [(Align, &str); 3] = [
    (Align::Left, "left"),
    (Align::Centre, "centre"),
    (Align::Right, "right"),
];
const MARKS: [(ButtonMark, &str); 6] = [
    (ButtonMark::Check, "check"),
    (ButtonMark::Circle, "circle"),
    (ButtonMark::Cross, "cross"),
    (ButtonMark::Diamond, "diamond"),
    (ButtonMark::Square, "square"),
    (ButtonMark::Star, "star"),
];

/// The name `names` gives `v`, or the value it names.
fn named<T: PartialEq + Copy>(names: &[(T, &'static str)], v: T) -> &'static str {
    names.iter().find(|(x, _)| *x == v).map_or("", |(_, n)| n)
}
fn by_name<T: Copy>(names: &[(T, &str)], n: &str) -> Option<T> {
    names.iter().find(|(_, x)| *x == n).map(|(v, _)| *v)
}

/// A field look's line: its kind, then each part, the font last, as its name may hold spaces.
fn field_look_line(kind: NewField, l: &NewLook) -> String {
    let colour = |c: Option<[f32; 3]>| c.map_or("none".into(), |[r, g, b]| format!("{r},{g},{b}"));
    let f = &l.look;
    let font: String = match &f.font {
        FieldFont::Helvetica => "Helvetica".into(),
        FieldFont::Times => "Times".into(),
        FieldFont::Courier => "Courier".into(),
        FieldFont::Other(name) => name.chars().filter(|c| !c.is_control()).collect(),
    };
    format!(
        "{} size={} text={} border={} fill={} width={} style={} align={} mark={} font={font}",
        named(&FIELD_KINDS, kind),
        f.size,
        colour(Some(f.text_color)),
        colour(f.border_color),
        colour(f.fill_color),
        f.border_width,
        named(&BORDER_STYLES, f.border_style),
        named(&ALIGNS, f.align),
        l.mark.map_or("none", |m| named(&MARKS, m)),
    )
}

/// The field look a line holds ([`field_look_line`]), if each part is one core takes: a
/// size of 1 to 1000 points or 0 (Auto), a border up to 12 points wide, colours' parts from
/// 0 to 1. `None` otherwise, as a look that can't be given would stop new fields being made.
fn read_field_look(value: &str) -> Option<(NewField, NewLook)> {
    let (kind, rest) = value.split_once(' ')?;
    let kind = by_name(&FIELD_KINDS, kind)?;
    let (parts, font) = rest.split_once(" font=")?;
    let unit = |v: &str| v.parse::<f32>().ok().filter(|x| (0.0..=1.0).contains(x));
    let colour = |v: &str| -> Option<Option<[f32; 3]>> {
        if v == "none" {
            return Some(None);
        }
        let mut it = v.split(',');
        let c = [unit(it.next()?)?, unit(it.next()?)?, unit(it.next()?)?];
        it.next().is_none().then_some(Some(c))
    };
    let (mut size, mut text, mut border, mut fill) = (None, None, None, None);
    let (mut width, mut style, mut align, mut mark) = (None, None, None, None);
    for part in parts.split(' ') {
        let (k, v) = part.split_once('=')?;
        match k {
            "size" => size = v.parse::<f32>().ok(),
            "text" => text = colour(v)?,
            "border" => border = colour(v),
            "fill" => fill = colour(v),
            "width" => width = v.parse::<f32>().ok(),
            "style" => style = by_name(&BORDER_STYLES, v),
            "align" => align = by_name(&ALIGNS, v),
            "mark" if v == "none" => mark = Some(None),
            "mark" => mark = Some(Some(by_name(&MARKS, v)?)),
            _ => return None,
        }
    }
    let size = size.filter(|&s| s == 0.0 || (1.0..=1000.0).contains(&s))?;
    let font = match font {
        "Helvetica" => FieldFont::Helvetica,
        "Times" => FieldFont::Times,
        "Courier" => FieldFont::Courier,
        "" => return None,
        other => FieldFont::Other(other.to_string()),
    };
    let look = FieldLook {
        font,
        size,
        text_color: text?,
        border_color: border?,
        fill_color: fill?,
        border_width: width.filter(|w| (0.0..=12.0).contains(w))?,
        border_style: style?,
        align: align?,
    };
    Some((kind, NewLook { look, mark: mark? }))
}

/// The redaction look's line (#253): each part, the font `family` last, as its name may
/// hold spaces. The overlay text is a line of its own.
fn redact_look_line(l: &RedactLook, family: &str) -> String {
    let colour = |[r, g, b]: [f32; 3]| format!("{r},{g},{b}");
    format!(
        "fill={} text={} size={} fit={} align={} repeat={} bold={} italic={} font={family}",
        l.fill.map_or("none".into(), colour),
        colour(l.color),
        l.size,
        l.fit,
        named(&ALIGNS, l.align),
        l.repeat,
        l.font.bold,
        l.font.italic,
    )
}

/// The redaction look a line holds ([`redact_look_line`]), its overlay text empty, and the
/// installed family it names, if it names one, which is found once the installed fonts are
/// read ([`Settings::find_redact_family`]). `None` unless each part is one core takes.
fn read_redact_look(value: &str) -> Option<(RedactLook, Option<String>)> {
    let (parts, font) = value.split_once(" font=")?;
    let unit = |v: &str| v.parse::<f32>().ok().filter(|x| (0.0..=1.0).contains(x));
    let colour = |v: &str| -> Option<[f32; 3]> {
        let mut it = v.split(',');
        let c = [unit(it.next()?)?, unit(it.next()?)?, unit(it.next()?)?];
        it.next().is_none().then_some(c)
    };
    let flag = |v: &str| match v {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };
    let mut l = RedactLook::default();
    for part in parts.split(' ') {
        let (k, v) = part.split_once('=')?;
        match k {
            "fill" if v == "none" => l.fill = None,
            "fill" => l.fill = Some(colour(v)?),
            "text" => l.color = colour(v)?,
            "size" => l.size = finite(v).filter(|s| OVERLAY_SIZES.contains(s))?,
            "fit" => l.fit = flag(v)?,
            "align" => l.align = by_name(&ALIGNS, v)?,
            "repeat" => l.repeat = flag(v)?,
            "bold" => l.font.bold = flag(v)?,
            "italic" => l.font.italic = flag(v)?,
            _ => return None,
        }
    }
    let mut installed = None;
    l.font.family = match font {
        "Helvetica" => Family::Helvetica,
        "Times" => Family::Times,
        "Courier" => Family::Courier,
        "" => return None,
        other => {
            installed = Some(other.to_string());
            Family::Helvetica
        }
    };
    Some((l, installed))
}

/// Text kept on a settings line: its first line, without control characters.
fn one_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or("");
    line.chars().filter(|c| !c.is_control()).collect()
}

/// The name of the user logged in, or empty.
fn system_user() -> String {
    ["USER", "USERNAME", "LOGNAME"]
        .iter()
        .find_map(|k| {
            let v = std::env::var(k).ok()?;
            let v = v.trim();
            (!v.is_empty()).then(|| v.to_string())
        })
        .unwrap_or_default()
}

fn theme_name(t: ThemePreference) -> &'static str {
    match t {
        ThemePreference::System => "system",
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
    }
}

impl Settings {
    /// The settings saved by earlier runs.
    pub fn load() -> Self {
        Self::from_file(settings_dir().map(|d| d.join("settings.txt")))
    }

    /// The settings kept in `file` (read now, written by [`Settings::save`]).
    pub fn from_file(file: Option<PathBuf>) -> Self {
        let mut s = Self {
            theme: ThemePreference::System,
            page_look: PageLook::default(),
            pictures_too: false,
            layout: Layout::Continuous,
            cover: true,
            highlight: 0,
            line: 0,
            author: None,
            stamp_name_date: true,
            stamp_pictures: Vec::new(),
            stamp_wordings: Vec::new(),
            sign: SignKit::from_file(
                file.as_ref()
                    .and_then(|f| f.parent())
                    .map(|d| d.join("signatures.txt")),
            ),
            field_looks: Vec::new(),
            redact_look: RedactLook::default(),
            redact_family: None,
            redact_codes: Vec::new(),
            patterns: Vec::new(),
            recovery: true,
            navigation_panel: true,
            inspector_panel: true,
            panel_widths: BTreeMap::new(),
            controls_docked: false,
            keep_tools: Vec::new(),
            fields_shown: true,
            page_labels: true,
            show_planned: true,
            compact_commands: false,
            minimal: false,
            paragraphs: false,
            snap: true,
            units: None,
            rulers: false,
            grid: false,
            grid_spacing: None,
            grid_divisions: None,
            snap_grid: false,
            guides: true,
            organise_zoom: ORGANISE_ZOOM,
            spelling: true,
            spelling_language: None,
            print_printer: None,
            print_papers: BTreeMap::new(),
            print_orientation: Orientation::Automatic,
            print_scale: Scale::ShrinkOversized,
            print_per_sheet: PerSheet::default(),
            print_booklet: false,
            print_binding: Binding::Left,
            reduce_quality: limarepdf_core::PictureQuality::Print,
            copy_fields_separate: false,
            form_data_format: limarepdf_core::DataFormat::Fdf,
            ocr_language: limarepdf_core::OcrLanguage::Latin,
            ocr_fonts: limarepdf_core::EditableFonts::Any,
            accent: Accent::Desktop,
            folder: None,
            timestamp_server: String::new(),
            timestamp_signatures: true,
            window: WINDOW_DEFAULT,
            window_maximized: false,
            file,
            unsaved: None,
            sign_unsaved: None,
        };
        let text = s
            .file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .unwrap_or_default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "theme" => {
                    s.theme = match value {
                        "light" => ThemePreference::Light,
                        "dark" => ThemePreference::Dark,
                        _ => ThemePreference::System,
                    };
                }
                "page_colours" => s.page_look = PageLook::from_name(value),
                "recolour_pictures" => s.pictures_too = value == "true",
                "page_layout" => {
                    s.layout = match value {
                        "facing" => Layout::Facing,
                        "single" => Layout::Single,
                        _ => Layout::Continuous,
                    };
                }
                "cover_page_alone" => s.cover = value != "false",
                "highlight_colour" => {
                    s.highlight = value
                        .parse()
                        .ok()
                        .filter(|&i| i < crate::markup::HIGHLIGHTS.len())
                        .unwrap_or(0);
                }
                "line_colour" => {
                    s.line = value
                        .parse()
                        .ok()
                        .filter(|&i| i < crate::markup::LINES.len())
                        .unwrap_or(0);
                }
                "comment_name" => s.author = Some(value.to_string()),
                "stamp_name_and_date" => s.stamp_name_date = value != "false",
                "recovery_copies" => s.recovery = value != "false",
                "navigation_panel" => s.navigation_panel = value != "closed",
                "inspector_panel" => s.inspector_panel = value != "closed",
                "panel_width" => {
                    let width = value.split_once(' ').and_then(|(panel, w)| {
                        let w = finite(w)?;
                        (PANEL_WIDTHS.contains(&w)).then(|| (panel.to_string(), w.round()))
                    });
                    s.panel_widths.extend(width);
                }
                "selection_controls" => s.controls_docked = value == "docked",
                "keep_tool_active" => {
                    s.keep_tools.clear();
                    for t in value.split(',').filter_map(|t| Tool::from_key(t.trim())) {
                        if !s.keep_tools.contains(&t) {
                            s.keep_tools.push(t);
                        }
                    }
                }
                "form_fields" => s.fields_shown = value != "plain",
                "page_names" => s.page_labels = value != "numbers",
                "planned_features" => s.show_planned = value != "hidden",
                "commands" => s.compact_commands = value == "compact",
                "interface" => s.minimal = value == "minimal",
                "text_editing" => s.paragraphs = value == "paragraphs",
                "snap_to_objects" => s.snap = value != "false",
                "units" => s.units = crate::units::from_key(value),
                "rulers" => s.rulers = value == "shown",
                "grid" => s.grid = value == "shown",
                "grid_spacing" => {
                    s.grid_spacing = finite(value).filter(|v| GRID_SPACINGS.contains(v));
                }
                "grid_divisions" => {
                    let n = value.parse().ok();
                    s.grid_divisions = n.filter(|n| GRID_DIVISIONS.contains(n));
                }
                "snap_to_grid" => s.snap_grid = value == "true",
                "guides" => s.guides = value != "hidden",
                "spelling_as_you_type" => s.spelling = value != "false",
                "spelling_language" if !value.is_empty() => {
                    s.spelling_language = Some(value.into());
                }
                "organise_size" => {
                    if let Some(percent) = finite(value) {
                        let zoom = percent / 100.0;
                        s.organise_zoom = zoom.clamp(ORGANISE_MIN, ORGANISE_MAX);
                    }
                }
                "print_printer" if !value.is_empty() => s.print_printer = Some(value.into()),
                "documents_folder" if !value.is_empty() => s.folder = Some(value.into()),
                "print_paper" => {
                    if let Some((paper, printer)) = value.split_once(' ') {
                        let printer = printer.trim();
                        if !paper.is_empty() && !printer.is_empty() {
                            s.print_papers.insert(printer.into(), paper.into());
                        }
                    }
                }
                "print_orientation" => {
                    s.print_orientation = match value {
                        "portrait" => Orientation::Portrait,
                        "landscape" => Orientation::Landscape,
                        _ => Orientation::Automatic,
                    };
                }
                "print_scale" => {
                    s.print_scale = match value {
                        "fit" => Scale::Fit,
                        "actual" => Scale::ActualSize,
                        v => match v.parse::<u16>() {
                            Ok(p) => Scale::Custom(p.clamp(1, MAX_PERCENT)),
                            Err(_) => Scale::ShrinkOversized,
                        },
                    };
                }
                "print_pages_per_sheet" => {
                    s.print_per_sheet.pages = match value.parse::<u8>() {
                        Ok(n) if PAGES_PER_SHEET.contains(&n) => n,
                        _ => 1,
                    };
                }
                "print_page_order" => {
                    s.print_per_sheet.order = match value {
                        "across-from-right" => PageOrder::AcrossFromRight,
                        "down" => PageOrder::Down,
                        "down-from-right" => PageOrder::DownFromRight,
                        _ => PageOrder::Across,
                    };
                }
                "print_borders" => s.print_per_sheet.borders = value == "true",
                "print_booklet" => s.print_booklet = value == "true",
                "copy_fields_separate" => s.copy_fields_separate = value == "true",
                "timestamp_server" => s.timestamp_server = value.to_string(),
                "timestamp_signatures" => s.timestamp_signatures = value != "false",
                "form_data_format" => {
                    use limarepdf_core::DataFormat;
                    s.form_data_format =
                        DataFormat::from_extension(value).unwrap_or(DataFormat::Fdf);
                }
                "reduce_quality" => {
                    use limarepdf_core::PictureQuality as Q;
                    s.reduce_quality = match value {
                        "high-fidelity" => Q::HighFidelity,
                        "hd" => Q::Hd,
                        "web" => Q::Web,
                        "email" => Q::Email,
                        _ => Q::Print,
                    }
                }
                "ocr_language" => {
                    use limarepdf_core::OcrLanguage;
                    s.ocr_language = OcrLanguage::from_key(value).unwrap_or_default();
                }
                "ocr_fonts" => {
                    use limarepdf_core::EditableFonts;
                    s.ocr_fonts = match value {
                        "standard" => EditableFonts::Standard,
                        _ => EditableFonts::Any,
                    };
                }
                "print_binding" => {
                    s.print_binding = match value {
                        "right" => Binding::Right,
                        _ => Binding::Left,
                    };
                }
                "accent_colour" => {
                    s.accent = match value {
                        "limarepdf" => Accent::LimarePdf,
                        _ => Accent::Desktop,
                    }
                }
                "window" => {
                    let size = value
                        .split_once('x')
                        .and_then(|(w, h)| window_size([finite(w)?, finite(h)?]));
                    if let Some(size) = size {
                        s.window = size;
                    }
                }
                "window_maximized" => s.window_maximized = value == "true",
                "stamp_picture" if !value.is_empty() && s.stamp_pictures.len() < STAMP_PICTURES => {
                    s.stamp_pictures.push(PathBuf::from(value));
                }
                "field_look" => {
                    if let Some((kind, look)) = read_field_look(value) {
                        s.field_looks.retain(|(k, _)| *k != kind);
                        s.field_looks.push((kind, look));
                    }
                }
                "redaction_look" => {
                    if let Some((look, family)) = read_redact_look(value) {
                        // The overlay text, on its own line, may come first.
                        let text = std::mem::take(&mut s.redact_look.text);
                        s.redact_look = RedactLook { text, ..look };
                        s.redact_family = family;
                    }
                }
                "redaction_overlay" => {
                    s.redact_look.text = one_line(value).chars().take(MAX_OVERLAY).collect();
                }
                "redaction_code_list" if s.redact_codes.len() < MAX_LISTS => {
                    let name = one_line(value);
                    if !name.is_empty() {
                        s.redact_codes.push(CodeList {
                            name,
                            codes: Vec::new(),
                        });
                    }
                }
                "search_pattern" if s.patterns.len() < MAX_PATTERNS => {
                    let p = OwnPattern::read(value);
                    if let Some(p) = p.filter(|p| s.patterns.iter().all(|o| o.name != p.name)) {
                        s.patterns.push(p);
                    }
                }
                // A code, then what it covers after a tab, if anything.
                "redaction_code" => {
                    let (code, about) = value.split_once('\t').unwrap_or((value, ""));
                    let (code, about) = (one_line(code.trim()), one_line(about.trim()));
                    let room = |l: &&mut CodeList| l.codes.len() < MAX_CODES && !code.is_empty();
                    if let Some(l) = s.redact_codes.last_mut().filter(room) {
                        l.codes.push((code, about));
                    }
                }
                "stamp_wording" if s.stamp_wordings.len() < STAMP_WORDINGS => {
                    let (color, text) = value.split_once(' ').unwrap_or((value, ""));
                    if let (Some(color), Ok(text)) = (
                        StampColor::from_name(color),
                        limarepdf_core::stamp_wording(text),
                    ) {
                        s.stamp_wordings.push((text, color));
                    }
                }
                _ => {}
            }
        }
        s
    }

    /// The look new form fields of `kind` are given, if one was chosen (#231). The app reads
    /// them all, lent to each tab's editor (`Editor::new_looks`).
    #[cfg(test)]
    pub fn field_look(&self, kind: NewField) -> Option<&NewLook> {
        (self.field_looks.iter()).find_map(|(k, l)| (*k == kind).then_some(l))
    }

    /// Give new form fields of `kind` the look `look` from now on, and save it.
    pub fn set_field_look(&mut self, kind: NewField, look: NewLook) {
        self.field_looks.retain(|(k, _)| *k != kind);
        self.field_looks.push((kind, look));
        self.save();
    }

    /// Gives the look new redaction marks are given the installed family its line named,
    /// once the installed fonts have been read (at start, on another thread); if that
    /// family is gone, it stays in Helvetica.
    pub fn find_redact_family(&mut self) {
        if !limarepdf_core::typefaces_ready() {
            return;
        }
        let Some(name) = self.redact_family.take() else {
            return;
        };
        let list = limarepdf_core::typefaces();
        if let Some((n, _)) = list.iter().find(|(_, t)| t.name == name) {
            self.redact_look.font.family = Family::Installed(*n);
        }
    }

    /// The name to write into new comments and markup; may be empty.
    pub fn author(&self) -> String {
        self.author.clone().unwrap_or_else(system_user)
    }

    /// Keeps the window's current size (in points, if known) and whether it is maximized,
    /// for [`Settings::save`]. While maximized, the size it had before is kept.
    pub fn keep_window(&mut self, size: Option<[f32; 2]>, maximized: bool) {
        self.window_maximized = maximized;
        if let Some(size) = size.filter(|_| !maximized).and_then(window_size) {
            self.window = size;
        }
    }

    /// Keeps the width the user gave panel `panel` (in points, whole), and saves it when
    /// it changed.
    pub fn keep_width(&mut self, panel: &str, width: f32) {
        let width = width.round();
        if !PANEL_WIDTHS.contains(&width) || self.panel_widths.get(panel) == Some(&width) {
            return;
        }
        self.panel_widths.insert(panel.to_string(), width);
        self.save();
    }

    /// What couldn't be saved last, said once taken.
    pub fn take_unsaved(&mut self) -> Option<Unsaved> {
        self.unsaved.take()
    }

    /// The folder of spelling dictionaries added to LimarePDF, beside the settings; `None`
    /// without a settings folder.
    pub fn dictionaries_folder(&self) -> Option<PathBuf> {
        Some(self.file.as_ref()?.parent()?.join("dictionaries"))
    }

    /// The folder of OCR's language files added (#228), beside the settings; `None` without a
    /// settings folder.
    pub fn ocr_languages_folder(&self) -> Option<PathBuf> {
        Some(self.file.as_ref()?.parent()?.join("ocr-languages"))
    }

    /// The words added to the dictionary in earlier runs (`words.txt` beside the settings, a
    /// word a line); none without a settings folder.
    pub fn spelling_words(&self) -> std::collections::HashSet<String> {
        let file = self.file.as_ref().map(|f| f.with_file_name("words.txt"));
        let text = file.and_then(|f| std::fs::read_to_string(f).ok());
        limarepdf_core::spelling::read_word_list(&text.unwrap_or_default())
    }

    /// Saves the words added to the dictionary, for next time.
    pub fn save_spelling_words(&mut self, words: &std::collections::HashSet<String>) {
        let Some(file) = self.file.as_ref().map(|f| f.with_file_name("words.txt")) else {
            return;
        };
        let text = limarepdf_core::spelling::word_list(words);
        let written = write_own(&file, text.as_bytes());
        if let Some(u) = unsaved("the words you added to the dictionary", written) {
            self.unsaved = Some(u);
        }
    }

    /// A signature or initials saved for next time that couldn't be, said once taken.
    pub fn take_sign_unsaved(&mut self) -> Option<String> {
        self.sign_unsaved.take()
    }

    /// Saves the signatures and initials ([`SignKit::save`]). `kept`: one was just saved
    /// for next time, so its failing is said each time it happens.
    pub fn save_sign(&mut self, kept: bool) {
        match self.sign.save() {
            Err(e) if kept => {
                self.sign_unsaved = Some(format!(
                    "What you saved for next time can be used until LimarePDF closes, but \
                     LimarePDF couldn't save it ({e:#})."
                ));
            }
            written => {
                if let Some(u) = unsaved("your saved signatures", written) {
                    self.unsaved = Some(u);
                }
            }
        }
    }

    pub fn save(&mut self) {
        let Some(file) = &self.file else { return };
        let mut text = format!(
            "theme = {}\npage_colours = {}\nrecolour_pictures = {}\npage_layout = {}\n\
             cover_page_alone = {}\nhighlight_colour = {}\nline_colour = {}\n",
            theme_name(self.theme),
            self.page_look.name(),
            self.pictures_too,
            self.layout.name(),
            self.cover,
            self.highlight,
            self.line
        );
        if let Some(name) = &self.author {
            // One line: a name pasted with line breaks keeps its first line.
            let name = name.lines().next().unwrap_or("").trim();
            text += &format!("comment_name = {name}\n");
        }
        text += &format!("stamp_name_and_date = {}\n", self.stamp_name_date);
        text += &format!("recovery_copies = {}\n", self.recovery);
        let open = |o: bool| if o { "open" } else { "closed" };
        text += &format!(
            "navigation_panel = {}\ninspector_panel = {}\nselection_controls = {}\n",
            open(self.navigation_panel),
            open(self.inspector_panel),
            if self.controls_docked {
                "docked"
            } else {
                "floating"
            }
        );
        let keep: Vec<&str> = self.keep_tools.iter().map(|t| t.key()).collect();
        text += &format!(
            "keep_tool_active = {}\nform_fields = {}\npage_names = {}\n",
            keep.join(", "),
            if self.fields_shown {
                "highlighted"
            } else {
                "plain"
            },
            if self.page_labels {
                "labels"
            } else {
                "numbers"
            }
        );
        let planned = if self.show_planned { "shown" } else { "hidden" };
        text += &format!("planned_features = {planned}\n");
        let commands = if self.compact_commands {
            "compact"
        } else {
            "full"
        };
        let accent = match self.accent {
            Accent::Desktop => "desktop",
            Accent::LimarePdf => "limarepdf",
        };
        let interface = if self.minimal { "minimal" } else { "full" };
        text +=
            &format!("commands = {commands}\ninterface = {interface}\naccent_colour = {accent}\n");
        let editing = if self.paragraphs {
            "paragraphs"
        } else {
            "lines"
        };
        text += &format!("text_editing = {editing}\n");
        text += &format!("snap_to_objects = {}\n", self.snap);
        if let Some(u) = self.units {
            text += &format!("units = {}\n", crate::units::key(u));
        }
        let shown = |on: bool| if on { "shown" } else { "hidden" };
        text += &format!("rulers = {}\n", shown(self.rulers));
        text += &format!("grid = {}\n", shown(self.grid));
        if let Some(v) = self.grid_spacing {
            text += &format!("grid_spacing = {v}\n");
        }
        if let Some(n) = self.grid_divisions {
            text += &format!("grid_divisions = {n}\n");
        }
        text += &format!("snap_to_grid = {}\n", self.snap_grid);
        text += &format!("guides = {}\n", shown(self.guides));
        text += &format!("spelling_as_you_type = {}\n", self.spelling);
        if let Some(lang) = &self.spelling_language {
            let lang = lang.lines().next().unwrap_or("").trim();
            if !lang.is_empty() {
                text += &format!("spelling_language = {lang}\n");
            }
        }
        text += &format!("organise_size = {:.0}\n", self.organise_zoom * 100.0);
        let orientation = match self.print_orientation {
            Orientation::Automatic => "automatic",
            Orientation::Portrait => "portrait",
            Orientation::Landscape => "landscape",
        };
        let scale = match self.print_scale {
            Scale::ShrinkOversized => "shrink".to_string(),
            Scale::Fit => "fit".to_string(),
            Scale::ActualSize => "actual".to_string(),
            Scale::Custom(p) => p.to_string(),
        };
        text += &format!("print_orientation = {orientation}\nprint_scale = {scale}\n");
        let per = self.print_per_sheet;
        let order = match per.order {
            PageOrder::Across => "across",
            PageOrder::AcrossFromRight => "across-from-right",
            PageOrder::Down => "down",
            PageOrder::DownFromRight => "down-from-right",
        };
        text += &format!(
            "print_pages_per_sheet = {}\nprint_page_order = {order}\nprint_borders = {}\n",
            per.pages, per.borders
        );
        let binding = match self.print_binding {
            Binding::Left => "left",
            Binding::Right => "right",
        };
        text += &format!(
            "print_booklet = {}\nprint_binding = {binding}\n",
            self.print_booklet
        );
        let quality = {
            use limarepdf_core::PictureQuality as Q;
            match self.reduce_quality {
                Q::HighFidelity => "high-fidelity",
                Q::Hd => "hd",
                Q::Print => "print",
                Q::Web => "web",
                Q::Email => "email",
            }
        };
        text += &format!("reduce_quality = {quality}\n");
        text += &format!("copy_fields_separate = {}\n", self.copy_fields_separate);
        text += &format!("form_data_format = {}\n", self.form_data_format.extension());
        text += &format!("ocr_language = {}\n", self.ocr_language.key());
        let fonts = match self.ocr_fonts {
            limarepdf_core::EditableFonts::Any => "any",
            limarepdf_core::EditableFonts::Standard => "standard",
        };
        text += &format!("ocr_fonts = {fonts}\n");
        if let Some(folder) = &self.folder {
            text += &format!("documents_folder = {}\n", folder.display());
        }
        let server = one_line(&self.timestamp_server);
        if !server.is_empty() {
            text += &format!("timestamp_server = {server}\n");
        }
        text += &format!("timestamp_signatures = {}\n", self.timestamp_signatures);
        if let Some(printer) = &self.print_printer {
            let printer = printer.lines().next().unwrap_or("").trim();
            if !printer.is_empty() {
                text += &format!("print_printer = {printer}\n");
            }
        }
        for (printer, paper) in &self.print_papers {
            // One line: the paper's id has no spaces, the printer's name may.
            let printer = printer.lines().next().unwrap_or("").trim();
            if !paper.contains(char::is_whitespace) && !printer.is_empty() {
                text += &format!("print_paper = {paper} {printer}\n");
            }
        }
        text += &format!(
            "window = {} x {}\nwindow_maximized = {}\n",
            self.window[0], self.window[1], self.window_maximized
        );
        for (panel, width) in &self.panel_widths {
            text += &format!("panel_width = {panel} {width}\n");
        }
        for p in &self.stamp_pictures {
            text += &format!("stamp_picture = {}\n", p.display());
        }
        for (wording, color) in &self.stamp_wordings {
            text += &format!("stamp_wording = {} {wording}\n", color.name());
        }
        for (kind, look) in &self.field_looks {
            text += &format!("field_look = {}\n", field_look_line(*kind, look));
        }
        if self.redact_look != RedactLook::default() || self.redact_family.is_some() {
            let l = &self.redact_look;
            let family = match (&self.redact_family, l.font.typeface()) {
                (Some(name), _) => one_line(name),
                (None, Some(t)) => one_line(&t.name),
                (None, None) => l.font.family_name(),
            };
            text += &format!("redaction_look = {}\n", redact_look_line(l, &family));
            if !l.text.is_empty() {
                text += &format!("redaction_overlay = {}\n", one_line(&l.text));
            }
        }
        for p in &self.patterns {
            text += &format!("search_pattern = {}\n", p.line());
        }
        for l in &self.redact_codes {
            text += &format!("redaction_code_list = {}\n", one_line(&l.name));
            for (code, about) in &l.codes {
                let about = match about.is_empty() {
                    true => String::new(),
                    false => format!("\t{}", one_line(about)),
                };
                text += &format!("redaction_code = {}{about}\n", one_line(code));
            }
        }
        if let Some(u) = unsaved("its settings", write_own(file, text.as_bytes())) {
            self.unsaved = Some(u);
        }
    }
}

#[cfg(test)]
mod tests;
