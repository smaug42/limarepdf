//! A page-content object model: text lines, images, form XObjects and vector paths,
//! recovered from the page's content stream so they can be selected and edited.

use crate::attached::ActualTexts;
use crate::budget::{self, TooComplex, Work};
use crate::colour::{Paint, Space};
use crate::decorate::{self, Decoration, InkAt, Painted, Seg};
use crate::fonts::{Family, FontChoice, FontCtx};
use crate::lift::{Chain, Drawn, Made, Place};
use crate::matrix::{self as mx, apply, mul, M};
use crate::{Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Object, ObjectId};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Text,
    Image,
    /// A form XObject (a reusable group of content). It can be moved, resized and deleted as a whole.
    Form,
    Path,
}

/// A selectable object on a page. Coordinates are in points on the *displayed* page:
/// origin at the top-left, y growing downwards, rotation and crop box already applied.
#[derive(Clone, Debug)]
pub struct PageObject {
    pub id: usize,
    pub kind: ObjectKind,
    /// The upright box round it.
    pub bbox: [f32; 4],
    /// Its own box: its size as if it weren't turned, about its middle, so that turned `turn`
    /// degrees about its middle it is where the object is ([`crate::frame`]). Along its own
    /// sides: a picture's and a form's, a path's as drawn in its own space, a line's along
    /// it. An upright object's is `bbox`.
    pub frame: [f32; 4],
    /// How far it is turned on the displayed page, in degrees clockwise, from 0 up to 360:
    /// the way its own across points (a picture's or a form's, a path's own space's, a
    /// line's). One drawn mirrored reads the way nearer upright ([`crate::frame`]).
    pub turn: f32,
    /// For a cropped picture (#239): the whole picture's own box, turned `turn` as `frame`
    /// is, where it is under its crop; `bbox` and `frame` are the part that shows. None for
    /// a picture shown whole and anything else (`crop.rs`).
    pub uncropped: Option<[f32; 4]>,
    pub text: Option<String>,
    pub font_name: Option<String>,
    pub font_size: Option<f32>,
    pub fill: Option<[f32; 3]>,
    pub stroke: Option<[f32; 3]>,
    pub line_width: Option<f32>,
    pub has_fill: bool,
    pub has_stroke: bool,
    /// True for inline images, which cannot be replaced (only moved, resized or deleted).
    pub inline: bool,
    /// What is drawn shows what is under it, so it doesn't hide it: drawn with an alpha
    /// below 1, a blend mode or a soft mask (a highlight flattened into the page, for one),
    /// or a picture with a mask of its own.
    pub see_through: bool,
    /// For text: the font is a simple one with a standard encoding, not a subset, so plain
    /// ASCII can be encoded for it anew ([`crate::fonts::FontCtx::reusable`]). Edits don't
    /// depend on it: each character keeps the line's own font where it has a verified code
    /// ([`PageObject::kept_pieces`]).
    pub font_reusable: bool,
    /// Invisible text (render mode 3 or 7), such as an OCR layer. It is not drawn, but it
    /// is searched and can be selected and copied in viewers.
    pub hidden: bool,
    /// For invisible text: the words LimarePDF's OCR was unsure of, marked for checking
    /// until they are corrected or accepted ([`Pdf::accept_uncertain`]): their characters in
    /// `text`, from and to, in order.
    pub uncertain: Vec<(usize, usize)>,
    /// For text: the left end of the line's baseline, where an edited line is written.
    pub baseline: Option<(f32, f32)>,
    /// For text: the way the line runs on the displayed page, as a unit vector.
    pub dir: Option<(f32, f32)>,
    /// For text: where each character starts along the line, in points from `baseline`
    /// towards `dir`, and where the last one ends: one more than the line's characters.
    pub stops: Vec<f32>,
    /// For text: the line runs left to right across the displayed page, letters upright,
    /// and is not in vertical writing.
    pub upright: bool,
    /// For text: how many quarter turns clockwise the line is from upright on the displayed
    /// page, when it runs straight across, down, back along or up it, letters the right way
    /// round, and is not in vertical writing: 0 for an upright line. None at another angle,
    /// mirrored or in vertical writing.
    pub quarter_turns: Option<u8>,
    /// For text: some of the line is in vertical writing (measured as if it ran across).
    pub vertical: bool,
    /// For text: the parts of the line in one style each, in order. `font_name`,
    /// `font_size`, `fill` and `font_reusable` are the first part's.
    pub spans: Vec<TextSpan>,
    /// For text: the underlines and strike-throughs drawn for it, by other apps or by
    /// LimarePDF, as NEW-07's rule reads them (`decorate.rs`). Moving or deleting the line
    /// takes them along.
    pub decorations: Vec<Decoration>,
    /// For a path: the text line (its id) it underlines or strikes through.
    pub decorates: Option<usize>,
}

/// A part of a line of text in one style: [`PageObject::spans`].
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    /// Its characters in the line's text, from and to.
    pub chars: (usize, usize),
    /// The PDF font's name.
    pub font_name: String,
    pub font_size: f32,
    pub fill: Option<[f32; 3]>,
    /// The font is a simple one with a standard encoding ([`PageObject::font_reusable`]).
    pub font_reusable: bool,
    /// How far the part is raised above the line's baseline, in points (lowered when
    /// below zero), as a superscript is.
    pub rise: f32,
}

impl TextSpan {
    /// Whether two parts of a line look the same: the same font (two subsets of one font
    /// are one), size, colour and rise. Parts can look the same and still be apart, in
    /// two font objects of one font, for one.
    pub fn looks_like(&self, other: &TextSpan) -> bool {
        self.same_font(other)
            && (self.font_size - other.font_size).abs() < 0.01 * self.font_size.max(0.01)
            && self.fill == other.fill
            && (self.rise - other.rise).abs() < 0.01
    }

    /// Whether two parts of a line are in the same font, two subsets of one font being one.
    pub fn same_font(&self, other: &TextSpan) -> bool {
        let untagged = |name: &str| match name.split_once('+') {
            Some((tag, rest)) if tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase()) => {
                rest.to_string()
            }
            _ => name.to_string(),
        };
        untagged(&self.font_name) == untagged(&other.font_name)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Show {
    Tj,
    TJ,
    Quote,
    DQuote { aw: f32, ac: f32 },
}

#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub op: usize,
    pub show: Show,
    /// Text matrix at the start of the show (after any line move of ' and ").
    pub tm: M,
    /// Character and word spacing in points, and horizontal scaling (1 is none), as the
    /// show was drawn with them.
    pub spacing: [f32; 3],
    /// The gap in points before the next show of the line, when it was read as a space.
    pub gap: f32,
    /// The text state the show was drawn in, as the content set it.
    pub state: TextState,
}

/// The text state a show is drawn in, as the content set it (in text space, not scaled by
/// the text matrix): what text written before the show puts back after it, inside its
/// text object (`para_write.rs`). The font and the colour are its part's ([`Span`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextState {
    /// The size `Tf` set.
    pub size: f32,
    pub tc: f32,
    pub tw: f32,
    /// Horizontal scaling, 1 being none.
    pub th: f32,
    pub tl: f32,
    pub rise: f32,
    /// The render mode.
    pub tr: i64,
    /// The text line matrix at the start of the show (after any line move of ' and ").
    pub tlm: M,
}

#[derive(Clone, Debug)]
pub(crate) struct TextData {
    pub runs: Vec<Run>,
    pub tm_end: M,
    pub tlm_end: M,
    pub text: String,
    pub base: String,
    pub size: f32,
    pub origin: (f32, f32),
    pub dir: (f32, f32),
    pub fill: Option<[f32; 3]>,
    pub reuse: bool,
    /// Every show of the line is invisible (see [`PageObject::hidden`]).
    pub hidden: bool,
    /// Some of the line is in vertical writing, which is measured as if it ran across.
    pub vertical: bool,
    /// Its first show's font turns its glyphs upside down in text space, so the line's up
    /// is text space's down ([`FontCtx::flipped`]).
    pub flipped: bool,
    /// Where each show's characters are, for locating matches within the line.
    pub pieces: Vec<Piece>,
    /// The parts of the line in one style each ([`PageObject::spans`]).
    pub spans: Vec<Span>,
    /// What reading takes in place of some of its letters, in order: their characters in
    /// `text`, from and to, and the text attached to them ([`ActualTexts`]). `text` is
    /// the letters as drawn, for editing.
    ///
    /// [`ActualTexts`]: crate::attached::ActualTexts
    pub alts: Vec<((usize, usize), String)>,
}

impl TextData {
    /// Whether the line is recognised text, as OCR adds it: every show is invisible in render
    /// mode 3. Invisible text in mode 7 clips what is drawn after it, so it is the page's own.
    pub fn recognised(&self) -> bool {
        self.runs.iter().all(|r| r.state.tr == 3)
    }
}

/// Shows `runs.0..runs.1` of a line, its characters `chars.0..chars.1`, in one font, size,
/// fill and rise.
#[derive(Clone, Debug)]
pub(crate) struct Span {
    pub chars: (usize, usize),
    pub runs: (usize, usize),
    /// The font's name in the page's resources.
    pub font: Vec<u8>,
    pub base: String,
    pub reuse: bool,
    pub size: f32,
    /// The font's em ([`FontCtx::em`]): `size` over it is the size in the font's own
    /// terms, what its shows are written with.
    pub em: f32,
    /// The colour it shows as, and what set it, to write it again in the same ink.
    pub fill: Option<[f32; 3]>,
    pub paint: Paint,
    pub rise: f32,
}

/// The characters `chars.0..chars.1` of a line's text, shown by one operator, and the
/// corners of their box in page user space: start-bottom, end-bottom, end-top, start-top.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub chars: (usize, usize),
    /// From where the show starts to where it leaves the pen.
    pub corners: [(f32, f32); 4],
    /// The box its letters reach as well: past the pen's end when the show takes back
    /// some of their width (`[(t) 278] TJ`), before its start when it takes back more.
    pub extent: [(f32, f32); 4],
    /// Where each character starts and ends along `extent`, as fractions of its length
    /// from the start. Empty when not known; the characters are then spread evenly.
    pub spans: Vec<(f32, f32)>,
}

#[derive(Clone, Debug)]
pub(crate) struct PathData {
    pub fill: bool,
    pub stroke: bool,
    pub evenodd: bool,
    pub closed: bool,
    pub fill_c: Option<[f32; 3]>,
    pub stroke_c: Option<[f32; 3]>,
    pub lw: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Obj {
    pub kind: ObjectKind,
    pub first: usize,
    pub last: usize,
    pub ctm: M,
    /// Bounding box in page user space.
    pub bbox: [f32; 4],
    /// Not for a text line: its own space, as the matrix to page user space, and the box it
    /// takes up there ([`PageObject::frame`]): a picture's unit square, a form's `/BBox` in
    /// its `/Matrix`, a path's points.
    pub own: Option<(M, [f32; 4])>,
    pub text: Option<TextData>,
    pub path: Option<PathData>,
    pub inline: bool,
    /// The state it is drawn in, to draw it again elsewhere (`lift.rs`). A text line's is
    /// the one its first show is drawn in.
    pub drawn: Drawn,
}

pub(crate) struct Parsed {
    pub ops: Vec<Operation>,
    pub objs: Vec<Obj>,
    /// Unbalanced `q` operators left open at the end of the stream.
    pub depth_left: usize,
    /// Raw inline images, referenced by placeholder operators in `ops`.
    pub inline: crate::inline::Inline,
    /// Text lines inside form XObjects the content draws, in page user space. They
    /// are read and searched like the others but are not page objects: editing works
    /// on the page's own operators.
    pub form_text: Vec<TextData>,
    /// The page's own lines' decorations, each with its line's index in `objs`
    /// ([`decorate::read`]); none for a form's content.
    pub decorations: Vec<(usize, Decoration)>,
    /// The forms the content draws whose text was read, in the order drawn.
    pub forms_read: Vec<FormRead>,
    /// Where something can be drawn in the content, in its order: before each operator
    /// outside text objects and paths, with the state there. Kept only when asked for
    /// ([`Pdf::parse_placed`]).
    pub places: Vec<Place>,
}

/// A form drawn by the content, read for its text.
pub(crate) struct FormRead {
    /// Its `Do`'s index in `ops`.
    pub op: usize,
    /// The transform its content was read with: its own `/Matrix` in the one it is drawn
    /// with.
    pub ctm: M,
    /// Its lines in `form_text`, those of forms inside it too.
    pub lines: Range<usize>,
}

impl Parsed {
    /// Whether the page content shows any text, visible or not, including inside forms.
    pub fn shows_text(&self) -> bool {
        !self.form_text.is_empty()
            || self
                .ops
                .iter()
                .any(|o| matches!(o.operator.as_str(), "Tj" | "TJ" | "'" | "\""))
    }

    /// Every text line: the page's own, then those inside forms.
    pub fn text_lines(&self) -> impl Iterator<Item = &TextData> {
        self.objs
            .iter()
            .filter_map(|o| o.text.as_ref())
            .chain(&self.form_text)
    }
}

/// What reading a page is called when its budget refuses it.
const WHAT: &str = "reading the page";

/// The steps reading one page may take ([`Work`]): an operator is a step, and so is each form
/// opened, with one more for each KiB of its content, and reading a colour space
/// ([`Space::named`]); setting a colour also takes one for each 1,024 values read and steps
/// run to show it ([`Space::cost`]). Every form is read again each time it is drawn, so the
/// steps count everything a page draws, however often. 2²³: 7.5 times the most a page of the
/// render corpus takes (1,124,715, `pdfbox/5134.pdf`), about 4 s of reading (architecture.md,
/// after `reach::STEPS`).
pub(crate) const STEPS: u64 = 1 << 23;

/// Whether reading a page was refused ([`TooComplex`]), rather than a form in it couldn't
/// be read: a refusal goes up to the page, a form that can't be read is passed over.
pub(crate) fn refused(e: &anyhow::Error) -> bool {
    e.downcast_ref::<TooComplex>().is_some()
}

#[derive(Clone)]
struct Gs {
    ctm: M,
    /// The fill and stroke colours as they show, their colour spaces, and what set the fill.
    fill: Option<[f32; 3]>,
    stroke: Option<[f32; 3]>,
    fill_space: Arc<Space>,
    stroke_space: Arc<Space>,
    paint: Paint,
    /// The operators that set the fill and the stroke colours (`decorate::InkAt`), for a
    /// band's ink, which is made from them only for a band read as a decoration.
    fill_at: InkAt,
    stroke_at: InkAt,
    lw: f32,
    /// A dash pattern is set.
    dashed: bool,
    /// The font's name among the content's resources; empty for a font no `Tf` of this
    /// content set (a graphics state dictionary's, or the font of what draws this form).
    font: Vec<u8>,
    /// The font's entry in the `/Font` resource or graphics state dictionary that set it.
    font_obj: Option<Object>,
    size: f32,
    tc: f32,
    tw: f32,
    th: f32,
    tl: f32,
    rise: f32,
    tr: i64,
    /// The operators in effect that made this state ([`Made`]), for drawing what is drawn
    /// in it again elsewhere.
    made: Chain<Made>,
    /// A clip made by text (`Tr` 4 to 7) is in effect.
    text_clip: bool,
    /// What a graphics state dictionary set that lets a fill or a picture show what is under
    /// it: an alpha below 1 (`ca`), a blend mode other than `Normal` (`BM`), a soft mask
    /// (`SMask`).
    alpha: f32,
    blended: bool,
    masked: bool,
}

impl Default for Gs {
    fn default() -> Self {
        Self {
            ctm: mx::ID,
            fill: Some([0.0; 3]),
            stroke: Some([0.0; 3]),
            fill_space: Arc::new(Space::Gray),
            stroke_space: Arc::new(Space::Gray),
            paint: Paint::default(),
            fill_at: InkAt::default(),
            stroke_at: InkAt::default(),
            lw: 1.0,
            dashed: false,
            font: Vec::new(),
            font_obj: None,
            size: 0.0,
            tc: 0.0,
            tw: 0.0,
            th: 1.0,
            tl: 0.0,
            rise: 0.0,
            tr: 0,
            made: Chain::default(),
            text_clip: false,
            alpha: 1.0,
            blended: false,
            masked: false,
        }
    }
}

impl Gs {
    /// What an object drawn now is drawn in, inside marked content `marks`.
    fn drawn(&self, marks: &Chain<usize>) -> Drawn {
        Drawn {
            made: self.made.clone(),
            marks: marks.clone(),
            text_clip: self.text_clip,
            see_through: self.alpha < 1.0 || self.blended || self.masked,
        }
    }

    /// Takes what graphics state dictionary `d` sets of what lets a fill show what is under
    /// it ([`Gs::alpha`]); what it doesn't set stays as it was.
    fn set_from(&mut self, doc: &lopdf::Document, d: &Dictionary) {
        let get = |k: &[u8]| (d.get(k).ok()).map(|o| doc.dereference(o).map_or(o, |(_, o)| o));
        if let Some(a) = get(b"ca").and_then(n) {
            self.alpha = a;
        }
        // A list of blend modes is drawn in the first the reader knows: every reader knows
        // the standard ones.
        if let Some(bm) = get(b"BM") {
            let mode = match bm {
                Object::Array(a) => a.first(),
                o => Some(o),
            };
            let mode = mode.and_then(|o| o.as_name().ok());
            self.blended = mode.is_some_and(|m| m != b"Normal" && m != b"Compatible");
        }
        if let Some(m) = get(b"SMask") {
            self.masked = !matches!(m, Object::Name(nm) if nm == b"None");
        }
        // A font and its size (`/Font [font size]`), as `Tf` sets them: text shown after it
        // is drawn in that font, which has no name among the resources.
        if let Some(Object::Array(a)) = get(b"Font") {
            if let (Some(font), Some(size)) = (a.first(), a.get(1).and_then(n)) {
                self.font = Vec::new();
                self.font_obj = Some(font.clone());
                self.size = size;
            }
        }
    }

    /// The state a page's content starts in, at the transform `ctm`.
    fn at(ctm: M) -> Self {
        Self {
            ctm,
            ..Self::default()
        }
    }

    /// The state a form drawn now starts in, at the transform `ctm`: the text state goes
    /// with it (ISO 32000-1, 8.10.1: a form is drawn in the graphics state in effect), so
    /// text it shows without a `Tf` of its own is in this font and size.
    fn in_form(&self, ctm: M) -> Self {
        Self {
            ctm,
            font: Vec::new(),
            font_obj: self.font_obj.clone(),
            size: self.size,
            tc: self.tc,
            tw: self.tw,
            th: self.th,
            tl: self.tl,
            rise: self.rise,
            tr: self.tr,
            ..Self::default()
        }
    }
}

/// Whether operator `op` sets a part of the state an object is drawn in (as [`Made`]): the
/// transform, the graphics state dictionary, colours, the lines' style and the text's, `TD`
/// for its leading and `"` for its spacing. Asked of every operator, so matched (each name
/// compared inline), not looked up in a list (a library call for each name: a tenth of a
/// page's reading on one of thousands of paths).
fn makes(op: &str) -> bool {
    matches!(
        op,
        "cm" | "gs"
            | "w"
            | "J"
            | "j"
            | "M"
            | "d"
            | "ri"
            | "i"
            | "g"
            | "rg"
            | "k"
            | "G"
            | "RG"
            | "K"
            | "cs"
            | "CS"
            | "sc"
            | "scn"
            | "SC"
            | "SCN"
            | "Tf"
            | "Tc"
            | "Tw"
            | "Tz"
            | "TL"
            | "Ts"
            | "Tr"
            | "TD"
            | "\""
    )
}

fn n(o: &Object) -> Option<f32> {
    match o {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r as f32),
        _ => None,
    }
}

/// Whether spacing number `x` of a `TJ`, after a character of its show, reads as a space
/// between words, in a font whose em is `em` thousandths of text space ([`Span::em`]): a
/// big negative kern is a visual gap. Justified lines squeeze these to under 0.2 em;
/// kerning between letters stays under about 0.14 em. A Type 3 font's em can be many
/// thousandths of text space (PB-64).
pub(crate) fn reads_as_space(x: f32, em: f32) -> bool {
    x < -150.0 * em
}

fn nums(op: &Operation) -> Vec<f32> {
    op.operands.iter().filter_map(n).collect()
}

fn color_from(v: &[f32]) -> Option<[f32; 3]> {
    match v.len() {
        1 => Some([v[0]; 3]),
        3 => Some([v[0], v[1], v[2]]),
        4 => {
            let k = 1.0 - v[3];
            Some([(1.0 - v[0]) * k, (1.0 - v[1]) * k, (1.0 - v[2]) * k])
        }
        _ => None,
    }
}

/// The device space `g`, `rg` or `k` (or `G`, `RG` or `K`) sets.
fn device_space(op: &str) -> Space {
    match op {
        "g" | "G" => Space::Gray,
        "rg" | "RG" => Space::Rgb,
        _ => Space::Cmyk,
    }
}

/// One show operation while a text object is being read.
struct RunInfo {
    run: Run,
    text: String,
    font: Vec<u8>,
    base: String,
    reuse: bool,
    size: f32,
    start: (f32, f32),
    end: (f32, f32),
    dir: (f32, f32),
    fill: Option<[f32; 3]>,
    paint: Paint,
    corners: [(f32, f32); 4],
    /// [`Piece::extent`], and its ends in text space along the run.
    extent: [(f32, f32); 4],
    reach: (f32, f32),
    /// Each character's start and end in text space along the run, from 0 to the
    /// advance.
    spans: Vec<(f32, f32)>,
    adv: f32,
    /// User space per unit of text space along the run.
    lin: f32,
    /// Distance in user space from `start` to the first character, along `dir`.
    lead: f32,
    ctm: M,
    visible: bool,
    vertical: bool,
    /// Its font turns its glyphs upside down in text space ([`FontCtx::flipped`]).
    flipped: bool,
    /// Its font's em ([`FontCtx::em`]).
    em: f32,
    tm_after: M,
    tlm_after: M,
    /// The state it is drawn in ([`Obj::drawn`]).
    drawn: Drawn,
}

impl Pdf {
    /// The page at `index` (0-based). It walks the page tree up to it: a loop over many pages
    /// takes [`Pdf::page_ids`] once instead (PB-165).
    pub(crate) fn page_id_at(&self, index: usize) -> Result<ObjectId> {
        crate::doc::pages(&self.doc)
            .nth(index)
            .ok_or_else(|| anyhow!("no page {}", index + 1))
    }

    /// Matrix from displayed-page coordinates (y down, points) to page user space, with the displayed size.
    pub(crate) fn vis_down(&self, page: ObjectId) -> (M, f32, f32) {
        let (v, vw, vh) = self.visual_matrix(page);
        (mul([1.0, 0.0, 0.0, -1.0, 0.0, vh], v), vw, vh)
    }

    pub(crate) fn parse_page(&self, page_index: usize) -> Result<Parsed> {
        self.parse_page_of(self.page_id_at(page_index)?)
    }

    /// [`Pdf::parse_page`] for the page with object `page`.
    pub(crate) fn parse_page_of(&self, page: ObjectId) -> Result<Parsed> {
        let data = self
            .doc
            .get_page_content_with_limit(page, crate::MAX_CONTENT)?;
        self.parse_as_page(page, &data)
    }

    /// Content `data` read as the page with object `page` would read it: with its
    /// resources as they are now. Within the budget of [`STEPS`]: an edit's content read
    /// back before it is written is refused as the page would be, so no edit makes a page
    /// that can't be read.
    pub(crate) fn parse_as_page(&self, page: ObjectId, data: &[u8]) -> Result<Parsed> {
        self.parse_page_content(page, data, false)
    }

    /// [`Pdf::parse_page_of`] with the places in its content where something can be drawn
    /// ([`Parsed::places`]).
    pub(crate) fn parse_placed(&self, page: ObjectId) -> Result<Parsed> {
        let data = self
            .doc
            .get_page_content_with_limit(page, crate::MAX_CONTENT)?;
        self.parse_page_content(page, &data, true)
    }

    fn parse_page_content(&self, page: ObjectId, data: &[u8], places: bool) -> Result<Parsed> {
        let res = self.inherited(page, b"Resources");
        let mut work = Work::new(WHAT, budget::limit(STEPS));
        let forms = &mut Vec::new();
        self.parse_content_with(data, res.as_ref(), Gs::at(mx::ID), &mut work, forms, places)
    }

    /// Parse a content stream drawn with `resources`, starting from the transform `ctm`,
    /// charging `work`. `forms` are the form XObjects it is inside of, outermost first (`None`
    /// for one held in place rather than by reference).
    pub(crate) fn parse_content(
        &self,
        data: &[u8],
        resources: Option<&Object>,
        ctm: M,
        work: &mut Work,
        forms: &mut Vec<Option<ObjectId>>,
    ) -> Result<Parsed> {
        self.parse_content_with(data, resources, Gs::at(ctm), work, forms, false)
    }

    /// [`Pdf::parse_content`], keeping the content's places ([`Parsed::places`]) when
    /// `places` is true.
    fn parse_content_with(
        &self,
        data: &[u8],
        resources: Option<&Object>,
        start: Gs,
        work: &mut Work,
        forms: &mut Vec<Option<ObjectId>>,
        places: bool,
    ) -> Result<Parsed> {
        let (data, inline) = crate::inline::extract(data)
            .map_err(|e| anyhow!("cannot parse the page content: {e}"))?;
        let ops = Content::decode(&data)
            .map_err(|e| anyhow!("cannot parse the page content: {e}"))?
            .operations;

        let res = self.resolved_dict(resources);
        let mut texts = ActualTexts::of(&self.doc, &ops, |n| {
            let named = (res.get(b"Properties").ok())
                .and_then(|o| self.doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_dict().ok());
            self.resolved_dict(named.and_then(|d| d.get(n).ok()))
        });
        let fonts = self.resolved_dict(res.get(b"Font").ok());
        let xobjs = self.resolved_dict(res.get(b"XObject").ok());
        let colour_spaces = self.resolved_dict(res.get(b"ColorSpace").ok());
        let ext_g_states = self.resolved_dict(res.get(b"ExtGState").ok());
        let mut space_cache: HashMap<Vec<u8>, Arc<Space>> = HashMap::new();
        let mut space_named = |o: Option<&Object>, work: &mut Work| {
            let Some(Object::Name(name)) = o else {
                return Ok(Arc::new(Space::Other));
            };
            if let Some(space) = space_cache.get(name) {
                return Ok(space.clone());
            }
            let space = Arc::new(Space::named(&self.doc, &colour_spaces, name, work)?);
            space_cache.insert(name.clone(), space.clone());
            Ok::<_, TooComplex>(space)
        };
        let mut font_cache: HashMap<Vec<u8>, Option<FontCtx>> = HashMap::new();
        let mut form_text: Vec<TextData> = Vec::new();
        let mut forms_read = Vec::new();

        let mut stack: Vec<Gs> = Vec::new();
        let mut gs = start;
        let (mut tm, mut tlm) = (mx::ID, mx::ID);
        let mut objs: Vec<Obj> = Vec::new();
        let mut block: Vec<RunInfo> = Vec::new();
        let mut depth = 0usize;
        // current path
        let mut path_first: Option<usize> = None;
        let mut path_pts: Vec<(f32, f32)> = Vec::new();
        let mut path_segs: Vec<Seg> = Vec::new();
        let mut painted: Vec<Painted> = Vec::new();
        let mut clip_pending = false;
        // The marked content open, and whether a text object is: what an object is drawn
        // in besides the graphics state ([`Drawn`]), and where something could be drawn.
        let mut marks: Chain<usize> = Chain::default();
        let (mut in_text, mut text_clips) = (false, false);
        let mut kept_places = Vec::new();

        for (i, op) in ops.iter().enumerate() {
            work.take(1)?;
            if places && !in_text && path_first.is_none() {
                kept_places.push(Place {
                    at: i,
                    drawn: gs.drawn(&marks),
                    depth: stack.len(),
                });
            }
            if makes(&op.operator) {
                let m = Made::op(&ops, i);
                gs.made.push(m, m.anchors());
            }
            let v = nums(op);
            match op.operator.as_str() {
                "BMC" | "BDC" => marks.push(i, true),
                "EMC" => marks.pop(),
                "q" => {
                    stack.push(gs.clone());
                    depth += 1;
                }
                "Q" => {
                    if let Some(g) = stack.pop() {
                        gs = g;
                    }
                    depth = depth.saturating_sub(1);
                }
                "cm" if v.len() == 6 => gs.ctm = mul([v[0], v[1], v[2], v[3], v[4], v[5]], gs.ctm),
                "w" if !v.is_empty() => gs.lw = v[0],
                "gs" => {
                    let named = (op.operands.first()).and_then(|o| o.as_name().ok());
                    let d = (named.and_then(|nm| ext_g_states.get(nm).ok()))
                        .and_then(|o| self.doc.dereference(o).ok())
                        .and_then(|(_, o)| o.as_dict().ok());
                    if let Some(d) = d {
                        gs.set_from(&self.doc, d);
                    }
                }
                "d" => {
                    gs.dashed = (op.operands.first())
                        .and_then(|o| o.as_array().ok())
                        .is_some_and(|a| !a.is_empty());
                }
                "g" | "rg" | "k" => {
                    gs.fill = color_from(&v);
                    gs.fill_space = Arc::new(device_space(&op.operator));
                    gs.paint = Paint::device(&op.operator, &op.operands);
                    gs.fill_at = InkAt::set_by(i);
                }
                "G" | "RG" | "K" => {
                    gs.stroke = color_from(&v);
                    gs.stroke_space = Arc::new(device_space(&op.operator));
                    gs.stroke_at = InkAt::set_by(i);
                }
                // A colour space's colour, as it shows (PB-65); a pattern's, or one that
                // can't be read, leaves the colour shown as it was. Each is charged what
                // showing it takes ([`Space::cost`]).
                "cs" => {
                    gs.fill_space = space_named(op.operands.first(), work)?;
                    work.take(gs.fill_space.cost())?;
                    gs.fill = gs.fill_space.rgb(&gs.fill_space.first()).or(gs.fill);
                    if let Some(name) = op.operands.first() {
                        gs.paint = Paint::space(name);
                        gs.fill_at = InkAt::space_of(i);
                    }
                }
                "CS" => {
                    gs.stroke_space = space_named(op.operands.first(), work)?;
                    work.take(gs.stroke_space.cost())?;
                    gs.stroke = gs.stroke_space.rgb(&gs.stroke_space.first()).or(gs.stroke);
                    if !op.operands.is_empty() {
                        gs.stroke_at = InkAt::space_of(i);
                    }
                }
                "sc" | "scn" => {
                    work.take(gs.fill_space.cost())?;
                    gs.fill = gs.fill_space.rgb(&v).or(gs.fill);
                    gs.paint = gs.paint.with(&op.operator, &op.operands);
                    gs.fill_at.set = Some(i);
                }
                "SC" | "SCN" => {
                    work.take(gs.stroke_space.cost())?;
                    gs.stroke = gs.stroke_space.rgb(&v).or(gs.stroke);
                    gs.stroke_at.set = Some(i);
                }
                "BT" => {
                    tm = mx::ID;
                    tlm = mx::ID;
                    block.clear();
                    (in_text, text_clips) = (true, false);
                }
                "Tf" => {
                    if let Some(Object::Name(nm)) = op.operands.first() {
                        gs.font = nm.clone();
                        gs.font_obj = fonts.get(nm).ok().cloned();
                    }
                    if let Some(s) = op.operands.get(1).and_then(n) {
                        gs.size = s;
                    }
                }
                "Tc" if !v.is_empty() => gs.tc = v[0],
                "Tw" if !v.is_empty() => gs.tw = v[0],
                "Tz" if !v.is_empty() => gs.th = v[0] / 100.0,
                "TL" if !v.is_empty() => gs.tl = v[0],
                "Ts" if !v.is_empty() => gs.rise = v[0],
                "Tr" if !v.is_empty() => gs.tr = v[0] as i64,
                "Td" | "TD" if v.len() >= 2 => {
                    if op.operator == "TD" {
                        gs.tl = -v[1];
                    }
                    tlm = mul(mx::translate(v[0], v[1]), tlm);
                    tm = tlm;
                }
                "Tm" if v.len() == 6 => {
                    tlm = [v[0], v[1], v[2], v[3], v[4], v[5]];
                    tm = tlm;
                }
                "T*" => {
                    tlm = mul(mx::translate(0.0, -gs.tl), tlm);
                    tm = tlm;
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    let (show, items): (Show, Vec<&Object>) = match op.operator.as_str() {
                        "Tj" => (Show::Tj, op.operands.iter().collect()),
                        "TJ" => (
                            Show::TJ,
                            op.operands
                                .first()
                                .and_then(|o| o.as_array().ok())
                                .map(|a| a.iter().collect())
                                .unwrap_or_default(),
                        ),
                        "'" => (Show::Quote, op.operands.iter().collect()),
                        _ => {
                            let aw = op.operands.first().and_then(n).unwrap_or(0.0);
                            let ac = op.operands.get(1).and_then(n).unwrap_or(0.0);
                            gs.tw = aw;
                            gs.tc = ac;
                            (
                                Show::DQuote { aw, ac },
                                op.operands.iter().skip(2).collect(),
                            )
                        }
                    };
                    if matches!(show, Show::Quote | Show::DQuote { .. }) {
                        tlm = mul(mx::translate(0.0, -gs.tl), tlm);
                        tm = tlm;
                    }
                    // Its letters clip what is drawn after the text object.
                    text_clips |= gs.tr >= 4;
                    let by_ref = (gs.font_obj.as_ref()).and_then(|o| o.as_reference().ok());
                    let name = gs.font.clone();
                    let fc = font_cache
                        .entry(crate::fonts::cache_key(&gs.font, gs.font_obj.as_ref()))
                        .or_insert_with(|| {
                            // A font kept by reference is read from the document, whatever set it; one
                            // written into the resources is found there by its name.
                            let d = match by_ref {
                                Some(id) => self.doc.get_object(id).ok()?,
                                None => fonts.get(&name).ok()?,
                            };
                            let (_, d) = self.doc.dereference(d).ok()?;
                            d.as_dict()
                                .ok()
                                .map(|d: &Dictionary| FontCtx::new(&self.doc, d))
                        })
                        .as_ref();
                    let start_tm = tm;
                    let tfs = gs.size;
                    let th = gs.th;
                    // A Type 3 font's own em and flip ([`FontCtx::em`], PB-56).
                    let em = fc.map_or(1.0, |f| f.em);
                    let flipped = fc.is_some_and(|f| f.flipped);
                    let mut adv = 0.0f32;
                    let mut text = String::new();
                    // The text is decoded one character code at a time, with each
                    // character's place along the run. A glyph that decodes to several
                    // characters (a ligature) shares its width among them.
                    let mut spans: Vec<(f32, f32)> = Vec::new();
                    for it in items {
                        match it {
                            Object::String(s, _) => match fc {
                                Some(f) => {
                                    for (code, space, raw) in f.codes(s) {
                                        let glyph = f.width(code, raw.len()) / 1000.0 * tfs * th;
                                        let decoded = f.decode_code(code, raw);
                                        let chars = decoded.chars().count();
                                        let part = glyph / chars.max(1) as f32;
                                        for j in 0..chars {
                                            let a = adv + part * j as f32;
                                            spans.push((a, a + part));
                                        }
                                        text.push_str(&decoded);
                                        adv +=
                                            glyph + (gs.tc + if space { gs.tw } else { 0.0 }) * th;
                                    }
                                }
                                None => {
                                    for &b in s.iter() {
                                        let glyph = 0.5 * tfs * th;
                                        spans.push((adv, adv + glyph));
                                        adv += glyph
                                            + (gs.tc + if b == 32 { gs.tw } else { 0.0 }) * th;
                                    }
                                    text.extend(s.iter().map(|&b| b as char));
                                }
                            },
                            o => {
                                if let Some(x) = n(o) {
                                    let from = adv;
                                    adv -= x / 1000.0 * tfs * th;
                                    if reads_as_space(x, em)
                                        && !text.ends_with(' ')
                                        && !text.is_empty()
                                    {
                                        text.push(' ');
                                        spans.push((from, adv));
                                    }
                                }
                            }
                        }
                    }
                    tm = mul(mx::translate(adv, 0.0), tm);
                    let trm = mul(mul(start_tm, gs.ctm), mx::ID);
                    let lin = (trm[0].hypot(trm[1])).max(1e-6);
                    let eff = tfs * lin * em;
                    let dir = (trm[0] / lin, trm[1] / lin);
                    let base_pt = apply(
                        mul(mx::translate(0.0, gs.rise), mul(start_tm, gs.ctm)),
                        0.0,
                        0.0,
                    );
                    let end_pt = apply(
                        mul(mx::translate(0.0, gs.rise), mul(start_tm, gs.ctm)),
                        adv,
                        0.0,
                    );
                    let m = mul(start_tm, gs.ctm);
                    let up = if flipped { -tfs * em } else { tfs * em };
                    let (d0, a0) = (-0.21 * up + gs.rise, 0.79 * up + gs.rise);
                    let corners = [
                        apply(m, 0.0, d0),
                        apply(m, adv, d0),
                        apply(m, adv, a0),
                        apply(m, 0.0, a0),
                    ];
                    let reach = (spans.iter())
                        .fold((adv.min(0.0), adv.max(0.0)), |(lo, hi), &(a, b)| {
                            (lo.min(a), hi.max(b))
                        });
                    let extent = [
                        apply(m, reach.0, d0),
                        apply(m, reach.1, d0),
                        apply(m, reach.1, a0),
                        apply(m, reach.0, a0),
                    ];
                    // A TJ can open with a gap before its first character.
                    let lead = spans.first().map_or(0.0, |&(a, _)| {
                        let (p, q) = (apply(m, 0.0, 0.0), apply(m, a, 0.0));
                        (q.0 - p.0) * dir.0 + (q.1 - p.1) * dir.1
                    });
                    let ri = RunInfo {
                        run: Run {
                            op: i,
                            show,
                            tm: start_tm,
                            spacing: [gs.tc * lin, gs.tw * lin, th],
                            gap: 0.0,
                            state: TextState {
                                size: gs.size,
                                tc: gs.tc,
                                tw: gs.tw,
                                th,
                                tl: gs.tl,
                                rise: gs.rise,
                                tr: gs.tr,
                                tlm,
                            },
                        },
                        text,
                        font: gs.font.clone(),
                        base: fc.map(|f| f.base.clone()).unwrap_or_default(),
                        // A font with no name here can't be named by a `Tf` written here.
                        reuse: fc.map(|f| f.reusable()).unwrap_or(false) && !gs.font.is_empty(),
                        size: eff,
                        start: base_pt,
                        end: end_pt,
                        dir,
                        fill: gs.fill,
                        paint: gs.paint.clone(),
                        corners,
                        extent,
                        reach,
                        spans,
                        adv,
                        lin,
                        lead,
                        ctm: gs.ctm,
                        visible: gs.tr != 3 && gs.tr != 7,
                        vertical: fc.is_some_and(|f| f.vertical),
                        flipped,
                        em,
                        tm_after: tm,
                        tlm_after: tlm,
                        drawn: gs.drawn(&marks),
                    };
                    block.push(ri);
                }
                "ET" => {
                    group_runs(std::mem::take(&mut block), &mut objs, &mut texts);
                    in_text = false;
                    gs.text_clip |= text_clips;
                }
                // ---- paths
                "m" | "l" if v.len() >= 2 => {
                    path_first.get_or_insert(i);
                    path_pts.push((v[0], v[1]));
                    path_segs.push(match op.operator.as_str() {
                        "m" => Seg::Move(v[0], v[1]),
                        _ => Seg::Line(v[0], v[1]),
                    });
                }
                "c" if v.len() == 6 => {
                    path_first.get_or_insert(i);
                    path_pts.extend([(v[0], v[1]), (v[2], v[3]), (v[4], v[5])]);
                    path_segs.push(Seg::Curve);
                }
                "v" | "y" if v.len() == 4 => {
                    path_first.get_or_insert(i);
                    path_pts.extend([(v[0], v[1]), (v[2], v[3])]);
                    path_segs.push(Seg::Curve);
                }
                "re" if v.len() == 4 => {
                    path_first.get_or_insert(i);
                    path_pts.extend([(v[0], v[1]), (v[0] + v[2], v[1] + v[3])]);
                    path_segs.push(Seg::Rect(v[0], v[1], v[2], v[3]));
                }
                "h" => {
                    path_first.get_or_insert(i);
                    path_segs.push(Seg::Close);
                }
                "W" | "W*" => clip_pending = true,
                "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n" => {
                    let paint = op.operator.as_str();
                    if let (Some(first), true) = (
                        path_first,
                        paint != "n" && !clip_pending && !path_pts.is_empty(),
                    ) {
                        let fill = matches!(paint, "f" | "F" | "f*" | "B" | "B*" | "b" | "b*");
                        let stroke = matches!(paint, "S" | "s" | "B" | "B*" | "b" | "b*");
                        let closed = matches!(paint, "s" | "b" | "b*");
                        let evenodd = matches!(paint, "f*" | "B*" | "b*");
                        let sw = if stroke {
                            gs.lw * gs.ctm[0].hypot(gs.ctm[1]) / 2.0
                        } else {
                            0.0
                        };
                        let own = mx::aabb(path_pts.iter().copied());
                        let mut bb = mx::transform_rect(gs.ctm, own);
                        bb = [bb[0] - sw, bb[1] - sw, bb[2] + sw, bb[3] + sw];
                        let _ = clip_pending;
                        // A band is kept apart, with its ink, for the page's decorations.
                        let band = match forms.len() {
                            0 => decorate::straight(
                                &path_segs, gs.ctm, fill, stroke, gs.lw, gs.dashed,
                            ),
                            _ => None,
                        };
                        if let Some(band) = band {
                            painted.push(Painted {
                                first,
                                band,
                                colour: if fill { gs.fill } else { gs.stroke },
                                ink: if fill { gs.fill_at } else { gs.stroke_at },
                            });
                        }
                        objs.push(Obj {
                            kind: ObjectKind::Path,
                            first,
                            last: i,
                            ctm: gs.ctm,
                            bbox: bb,
                            own: Some((gs.ctm, own)),
                            text: None,
                            path: Some(PathData {
                                fill,
                                stroke,
                                evenodd,
                                closed,
                                fill_c: gs.fill,
                                stroke_c: gs.stroke,
                                lw: gs.lw,
                            }),
                            inline: false,
                            drawn: gs.drawn(&marks),
                        });
                    }
                    // A clip applies from here on.
                    if let (Some(first), true) = (path_first, clip_pending) {
                        gs.made.push(Made::Clip(first, i), true);
                    }
                    path_first = None;
                    path_pts.clear();
                    path_segs.clear();
                    clip_pending = false;
                }
                "Do" => {
                    if let Some(Object::Name(nm)) = op.operands.first() {
                        let xo = xobjs
                            .get(nm)
                            .ok()
                            .and_then(|o| self.doc.dereference(o).ok())
                            .and_then(|(id, o)| Some((id, o.as_stream().ok()?)));
                        if let Some((id, s)) = xo {
                            let sub = s
                                .dict
                                .get(b"Subtype")
                                .ok()
                                .and_then(|o| o.as_name().ok())
                                .unwrap_or(b"");
                            let (kind, own) = match sub {
                                b"Image" => (ObjectKind::Image, (gs.ctm, [0.0, 0.0, 1.0, 1.0])),
                                b"Form" => {
                                    let bbox = s
                                        .dict
                                        .get(b"BBox")
                                        .ok()
                                        .and_then(|o| self.rect_of(o))
                                        .unwrap_or([0.0, 0.0, 1.0, 1.0]);
                                    let fm = s
                                        .dict
                                        .get(b"Matrix")
                                        .ok()
                                        .and_then(|o| self.matrix_of(o))
                                        .unwrap_or(mx::ID);
                                    // Its text, for reading and searching. A form without
                                    // resources of its own uses the page's. One that can't
                                    // be read is passed over, and so is one drawn again
                                    // inside itself (read once, on the way down); one too
                                    // much to read refuses the page. Deeper ones' text isn't
                                    // read.
                                    let again = id.is_some() && forms.contains(&id);
                                    if !again && forms.len() < crate::MAX_FORM_NESTING {
                                        work.take(1)?;
                                        let own = s.dict.get(b"Resources").ok();
                                        let c = s.get_plain_content_with_limit(crate::MAX_CONTENT);
                                        if let Ok(c) = c {
                                            work.take(c.len() as u64 / 1024)?;
                                            let ctm = mul(fm, gs.ctm);
                                            let r = own.or(resources);
                                            forms.push(id);
                                            let within = gs.in_form(ctm);
                                            let inner = self.parse_content_with(
                                                &c, r, within, work, forms, false,
                                            );
                                            forms.pop();
                                            match inner {
                                                Ok(p) => {
                                                    let start = form_text.len();
                                                    form_text.extend(
                                                        p.objs.into_iter().filter_map(|o| o.text),
                                                    );
                                                    form_text.extend(p.form_text);
                                                    forms_read.push(FormRead {
                                                        op: i,
                                                        ctm,
                                                        lines: start..form_text.len(),
                                                    });
                                                }
                                                Err(e) if refused(&e) => return Err(e),
                                                Err(_) => {}
                                            }
                                        }
                                    }
                                    (ObjectKind::Form, (mul(fm, gs.ctm), bbox))
                                }
                                _ => continue,
                            };
                            // A picture with a mask of its own (soft, by colour or a stencil)
                            // shows what is under it where the mask leaves it out.
                            let mut drawn = gs.drawn(&marks);
                            let has = |k: &[u8]| {
                                (s.dict.get(k)).is_ok_and(|o| !matches!(o, Object::Boolean(false)))
                            };
                            let own_mask = has(b"SMask") || has(b"Mask") || has(b"ImageMask");
                            drawn.see_through |= kind == ObjectKind::Image && own_mask;
                            objs.push(Obj {
                                kind,
                                first: i,
                                last: i,
                                ctm: gs.ctm,
                                bbox: mx::transform_rect(own.0, own.1),
                                own: Some(own),
                                text: None,
                                path: None,
                                inline: false,
                                drawn,
                            });
                        }
                    }
                }
                t if inline.raw(t).is_some() => objs.push(Obj {
                    kind: ObjectKind::Image,
                    first: i,
                    last: i,
                    ctm: gs.ctm,
                    bbox: mx::transform_rect(gs.ctm, [0.0, 0.0, 1.0, 1.0]),
                    own: Some((gs.ctm, [0.0, 0.0, 1.0, 1.0])),
                    text: None,
                    path: None,
                    inline: true,
                    drawn: gs.drawn(&marks),
                }),
                _ => {}
            }
        }
        objs.sort_by_key(|o| o.first);
        objs.retain(|o| o.bbox.iter().all(|x| x.is_finite()));
        let decorations = match forms.len() {
            0 => decorate::read(&objs, &painted, &ops, &form_text, work)?,
            _ => Vec::new(),
        };
        Ok(Parsed {
            ops,
            objs,
            depth_left: depth,
            inline,
            form_text,
            decorations,
            forms_read,
            places: kept_places,
        })
    }

    fn rect_of(&self, o: &Object) -> Option<[f32; 4]> {
        let (_, o) = self.doc.dereference(o).ok()?;
        let a = o.as_array().ok()?;
        if a.len() < 4 {
            return None;
        }
        let v: Vec<f32> = a
            .iter()
            .take(4)
            .map(|x| self.num(x))
            .collect::<Option<_>>()?;
        Some([
            v[0].min(v[2]),
            v[1].min(v[3]),
            v[0].max(v[2]),
            v[1].max(v[3]),
        ])
    }

    pub(crate) fn matrix_of(&self, o: &Object) -> Option<M> {
        let (_, o) = self.doc.dereference(o).ok()?;
        let a = o.as_array().ok()?;
        if a.len() < 6 {
            return None;
        }
        let v: Vec<f32> = a
            .iter()
            .take(6)
            .map(|x| self.num(x))
            .collect::<Option<_>>()?;
        Some([v[0], v[1], v[2], v[3], v[4], v[5]])
    }

    /// The selectable objects of a page (0-based index), in drawing order (last is on top).
    pub fn page_objects(&self, page_index: usize) -> Result<Vec<PageObject>> {
        let page = self.page_id_at(page_index)?;
        let parsed = self.parse_page(page_index)?;
        self.objects_of(page, &parsed)
    }

    /// [`Pdf::page_objects`] of page `page`, parsed as `parsed`.
    pub(crate) fn objects_of(&self, page: ObjectId, parsed: &Parsed) -> Result<Vec<PageObject>> {
        let (vd, _, _) = self.vis_down(page);
        let to_vis = mx::inv(vd).ok_or_else(|| anyhow!("degenerate page transform"))?;
        let mut decorations: HashMap<usize, Vec<Decoration>> = HashMap::new();
        let mut decorates: HashMap<usize, usize> = HashMap::new();
        let marks = crate::uncertain::stretches(&parsed.ops);
        for (line, d) in &parsed.decorations {
            decorates.extend(d.paths.iter().map(|&p| (p, *line)));
            decorations.entry(*line).or_default().push(d.clone());
        }
        let crops = crate::crop::crops(parsed);
        Ok(parsed
            .objs
            .iter()
            .enumerate()
            .map(|(id, o)| {
                let bbox = mx::transform_rect(to_vis, o.bbox);
                let (turn, frame) = own_frame(o, o.own, to_vis, bbox);
                // A cropped picture is the part that shows, the whole one beside it.
                let cut = crops[id].as_ref().filter(|c| c.cropped).zip(o.own);
                let (bbox, frame, uncropped) = match cut {
                    Some((c, (m, _))) => {
                        let shown = mx::transform_rect(to_vis, mx::transform_rect(m, c.part));
                        let (_, part) = own_frame(o, Some((m, c.part)), to_vis, shown);
                        (shown, part, Some(frame))
                    }
                    None => (bbox, frame, None),
                };
                let mut po = PageObject {
                    id,
                    kind: o.kind,
                    bbox,
                    frame,
                    turn,
                    uncropped,
                    text: None,
                    font_name: None,
                    font_size: None,
                    fill: None,
                    stroke: None,
                    line_width: None,
                    has_fill: false,
                    has_stroke: false,
                    inline: o.inline,
                    see_through: o.drawn.see_through,
                    font_reusable: false,
                    hidden: false,
                    uncertain: Vec::new(),
                    baseline: None,
                    dir: None,
                    stops: Vec::new(),
                    upright: false,
                    quarter_turns: None,
                    vertical: false,
                    spans: Vec::new(),
                    decorations: decorations.remove(&id).unwrap_or_default(),
                    decorates: decorates.get(&id).copied(),
                };
                if let Some(t) = &o.text {
                    po.hidden = t.hidden;
                    if t.hidden && !marks.is_empty() {
                        po.uncertain = crate::uncertain::marked(&marks, t);
                    }
                    po.text = Some(t.text.clone());
                    po.font_name = Some(t.base.clone());
                    po.font_size = Some(t.size);
                    po.fill = t.fill;
                    po.font_reusable = t.reuse;
                    po.baseline = Some(apply(to_vis, t.origin.0, t.origin.1));
                    po.vertical = t.vertical;
                    po.spans = t
                        .spans
                        .iter()
                        .map(|s| TextSpan {
                            chars: s.chars,
                            font_name: s.base.clone(),
                            font_size: s.size,
                            fill: s.fill,
                            font_reusable: s.reuse,
                            rise: s.rise,
                        })
                        .collect();
                    // The text's own across and up directions, on the displayed page (y down).
                    let m = mul(mul(t.runs[0].tm, o.ctm), to_vis);
                    let (across, up) = ((m[0], m[1]), (m[2], m[3]));
                    let up = if t.flipped { (-up.0, -up.1) } else { up };
                    let level = across.0 > 0.0 && across.1.abs() <= 1e-3 * across.0;
                    po.upright = level && up.1 < 0.0 && !t.vertical;
                    // Turned back a quarter at a time until it is upright, if it comes to be.
                    let back = |(x, y): (f32, f32), q: u8| (0..q).fold((x, y), |(x, y), _| (y, -x));
                    po.quarter_turns = (0..4u8).filter(|_| !t.vertical).find(|&q| {
                        let (a, u) = (back(across, q), back(up, q));
                        a.0 > 0.0 && a.1.abs() <= 1e-3 * a.0 && u.1 < 0.0
                    });
                    let len = across.0.hypot(across.1);
                    if let (Some(at), true) = (po.baseline, len > 1e-6) {
                        let dir = (across.0 / len, across.1 / len);
                        po.dir = Some(dir);
                        po.stops = caret_stops(&t.pieces, to_vis, at, dir);
                    }
                }
                if let Some(p) = &o.path {
                    po.fill = p.fill_c;
                    po.stroke = p.stroke_c;
                    po.has_fill = p.fill;
                    po.has_stroke = p.stroke;
                    po.line_width = Some(p.lw * o.ctm[0].hypot(o.ctm[1]));
                }
                po
            })
            .collect())
    }
}

impl Pdf {
    /// Boxes of the places on a page (0-based) where `query` occurs, as
    /// [`Pdf::find_text_matches`] finds them, all in one list.
    pub fn find_text_boxes(&self, page_index: usize, query: &str) -> Result<Vec<[f32; 4]>> {
        let matches = self.find_text_matches(page_index, query)?;
        Ok(matches.into_iter().flatten().collect())
    }

    /// Whether a page (0-based) shows any text, visible or not, including text inside
    /// form XObjects. False when the page cannot be read.
    pub fn page_has_text(&self, page_index: usize) -> bool {
        self.parse_page(page_index).is_ok_and(|p| p.shows_text())
    }

    /// Whether a page (0-based) shows a picture covering at least half of it, as a scan's
    /// page does. Pictures inside form XObjects aren't looked at. False when the page cannot
    /// be read.
    pub fn page_has_large_picture(&self, page_index: usize) -> bool {
        let Ok(page) = self.page_id_at(page_index) else {
            return false;
        };
        (self.parse_page_of(page)).is_ok_and(|p| self.large_picture(page, &p))
    }

    /// [`Pdf::page_has_large_picture`] of the page with object `page`, its content `parsed`.
    pub(crate) fn large_picture(&self, page: ObjectId, parsed: &Parsed) -> bool {
        let area = |b: [f32; 4]| (b[2] - b[0]).abs() * (b[3] - b[1]).abs();
        let half = 0.5 * area(self.page_box(page));
        (parsed.objs.iter()).any(|o| o.kind == ObjectKind::Image && area(o.bbox) >= half)
    }

    /// Whether a page (0-based) is a scan without text: it shows no text, visible or
    /// recognised, and a picture covering at least half of it ([`Pdf::page_has_large_picture`])
    /// whose data can be read (one that can't, text recognition couldn't read either). Until
    /// its text is recognised, search and redaction by text or pattern find nothing on it.
    /// False when the page cannot be read.
    pub fn page_is_scan_without_text(&self, page_index: usize) -> bool {
        let Ok(page) = self.page_id_at(page_index) else {
            return false;
        };
        (self.parse_page_of(page)).is_ok_and(|p| self.scan_without_text(page, &p))
    }

    /// The pages (0-based) that are scans without text ([`Pdf::page_is_scan_without_text`]),
    /// in order.
    pub fn scans_without_text(&self) -> Vec<usize> {
        (0..self.page_count())
            .filter(|&i| self.page_is_scan_without_text(i))
            .collect()
    }

    /// [`Pdf::page_is_scan_without_text`] of the page with object `page`, its content
    /// `parsed`.
    pub(crate) fn scan_without_text(&self, page: ObjectId, parsed: &Parsed) -> bool {
        !parsed.shows_text() && self.large_picture(page, parsed) && !self.unreadable_picture(page)
    }

    /// Whether a page's own resources hold a picture whose data is plainly unreadable
    /// (judged from the start of its data, not by decoding it). Pictures inside form
    /// XObjects aren't looked at.
    pub fn page_has_unreadable_picture(&self, page_index: usize) -> bool {
        (self.page_id_at(page_index)).is_ok_and(|page| self.unreadable_picture(page))
    }

    /// [`Pdf::page_has_unreadable_picture`] of the page with object `page`.
    fn unreadable_picture(&self, page: ObjectId) -> bool {
        let dict = |o: &Object| self.doc.dereference(o).ok()?.1.as_dict().ok().cloned();
        let Some(xobjects) = self
            .inherited(page, b"Resources")
            .and_then(|r| dict(&r))
            .and_then(|r| dict(r.get(b"XObject").ok()?))
        else {
            return false;
        };
        xobjects.iter().any(|(_, o)| {
            self.doc
                .dereference(o)
                .ok()
                .and_then(|(_, o)| o.as_stream().ok())
                .is_some_and(|s| {
                    s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image")
                        && !crate::imgs::image_data_readable(s)
                })
        })
    }

    /// The words of a page (0-based), visible and invisible (OCR), in reading order worked
    /// out from their positions (see [`crate::reading`]), not the order the page draws
    /// them in. `line` numbers the visual lines. Boxes are in displayed-page points (y
    /// down). Each says which text line of [`Pdf::page_objects`] it is in, and where.
    pub fn page_words(&self, page_index: usize) -> Result<Vec<PageWord>> {
        self.words_of(self.page_id_at(page_index)?)
    }

    /// [`Pdf::page_words`] of the page with object `page`.
    pub(crate) fn words_of(&self, page: ObjectId) -> Result<Vec<PageWord>> {
        self.words_in(page, &self.parse_page_of(page)?)
    }

    /// [`Pdf::words_of`], the page with object `page` parsed already as `parsed`.
    pub(crate) fn words_in(&self, page: ObjectId, parsed: &Parsed) -> Result<Vec<PageWord>> {
        let (vd, _, _) = self.vis_down(page);
        let to_vis = mx::inv(vd).ok_or_else(|| anyhow!("degenerate page transform"))?;
        let lines: Vec<&TextData> = parsed.text_lines().collect();
        // The page's own text lines come first, in object order; the lines inside forms
        // come after them and are no object of their own.
        let ids: Vec<usize> = (parsed.objs.iter().enumerate())
            .filter(|(_, o)| o.text.is_some())
            .map(|(id, _)| id)
            .collect();
        Ok(ordered_words(&lines, to_vis, Reading::Attached)
            .into_iter()
            .map(|(mut w, li, _)| {
                w.object = ids.get(li).copied();
                w
            })
            .collect())
    }

    /// What search reads of the page with object `page`, its letters with text attached read
    /// as `reading` says: its words in reading order, each with its text line and where each
    /// of its characters is there (see [`ordered_words`]), each text line's pieces and the
    /// letters it reads as attached text ([`TextData::alts`]: none read as drawn), the page
    /// object each of the page's own text lines is (as for [`Pdf::page_words`]), the matrix
    /// from page user space to displayed-page points, and whether the page is a scan without
    /// text ([`Pdf::page_is_scan_without_text`]).
    pub(crate) fn search_parts(&self, page: ObjectId, reading: Reading) -> Result<SearchParts> {
        let parsed = self.parse_page_of(page)?;
        let (vd, _, _) = self.vis_down(page);
        let to_vis = mx::inv(vd).ok_or_else(|| anyhow!("degenerate page transform"))?;
        let lines: Vec<&TextData> = parsed.text_lines().collect();
        let words = ordered_words(&lines, to_vis, reading);
        let ids = (parsed.objs.iter().enumerate())
            .filter(|(_, o)| o.text.is_some())
            .map(|(id, _)| id)
            .collect();
        let alts = (lines.iter())
            .map(|l| match reading {
                Reading::Attached => l.alts.iter().map(|(r, _)| *r).collect(),
                Reading::Drawn => Vec::new(),
            })
            .collect();
        Ok((
            words,
            lines.iter().map(|l| l.pieces.clone()).collect(),
            alts,
            ids,
            to_vis,
            self.scan_without_text(page, &parsed),
        ))
    }
}

/// See [`Pdf::search_parts`].
pub(crate) type SearchParts = (
    Vec<(PageWord, usize, Vec<usize>)>,
    Vec<Vec<Piece>>,
    Vec<Vec<(usize, usize)>>,
    Vec<usize>,
    M,
    bool,
);

/// How letters with text attached to read in their place ([`TextData::alts`]) are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reading {
    /// As that text, as other apps read them.
    Attached,
    /// As they are drawn: what they show, and where text drawn on another line reads.
    Drawn,
}

/// A part of a text line a word is made of: a character of its text, or letters read as
/// their attached text, by its index in [`TextData::alts`].
#[derive(Clone, Copy, Debug)]
enum Unit {
    Char(usize),
    Alt(usize),
}

/// The units of line `t`, of `n` characters, each with its characters, from and to, in
/// order: a unit a character, but for letters read as their attached text when `reading`
/// says so, which are one.
fn units(t: &TextData, n: usize, reading: Reading) -> Vec<(Unit, (usize, usize))> {
    let alts = match reading {
        Reading::Attached => &t.alts[..],
        Reading::Drawn => &[],
    };
    let mut out = Vec::with_capacity(n);
    let (mut i, mut j) = (0, 0);
    while i < n {
        // Each starts after the one before it ends; one that didn't would be passed over.
        while alts.get(j).is_some_and(|((a, _), _)| *a < i) {
            j += 1;
        }
        match alts.get(j) {
            Some(&((a, b), _)) if a == i => {
                out.push((Unit::Alt(j), (a, b)));
                (i, j) = (b, j + 1);
            }
            _ => {
                out.push((Unit::Char(i), (i, i + 1)));
                i += 1;
            }
        }
    }
    out
}

/// The words of a page's text lines in reading order (see [`Pdf::page_words`]), their
/// letters with text attached read as `reading` says, each with the index of the text line
/// it came from and where each of its characters is there: letters read as their attached
/// text, all of it at the first of them. A word whose letters read as nothing (their text
/// read on another line) is none.
///
/// Words are found as they show, left to right, then read in the order their row is read
/// in ([`crate::reading`]), and each word's units in it: text written right to left reads
/// from the right.
pub(crate) fn ordered_words(
    lines: &[&TextData],
    to_vis: M,
    reading: Reading,
) -> Vec<(PageWord, usize, Vec<usize>)> {
    use crate::bidi::{self, Class};
    // Lines that share a slope, as a tilted scan's recognised text does, are ordered as on
    // the page turned level: tilted, a line's box reaches into the next line's.
    let level = shared_slope(lines, to_vis).map(|a| {
        let (s, c) = a.sin_cos();
        mul(to_vis, [c, -s, s, c, 0.0, 0.0])
    });
    let texts: Vec<Vec<char>> = lines.iter().map(|t| t.text.chars().collect()).collect();
    // A unit of line `li`'s text added to `s`, and which way it is written.
    let push = |s: &mut String, li: usize, u: Unit| match u {
        Unit::Char(k) => s.push(texts[li][k]),
        Unit::Alt(j) => s.push_str(&lines[li].alts[j].1),
    };
    let class_of = |li: usize, u: Unit| match u {
        Unit::Char(k) => bidi::class(texts[li][k]),
        Unit::Alt(j) => bidi::word_class(&lines[li].alts[j].1),
    };
    // The words as they show, each with its units left to right.
    let mut shown = Vec::new();
    let mut boxes = Vec::new();
    let mut classes = Vec::new();
    for (li, t) in lines.iter().enumerate() {
        let chars = &texts[li];
        let units = units(t, chars.len(), reading);
        let blank = |&(u, _): &(Unit, _)| match u {
            Unit::Char(k) => chars[k].is_whitespace(),
            Unit::Alt(j) => {
                let s = &t.alts[j].1;
                !s.is_empty() && s.chars().all(char::is_whitespace)
            }
        };
        for word in units.split(blank).filter(|w| !w.is_empty()) {
            let (start, end) = (word[0].1 .0, word[word.len() - 1].1 .1);
            let mut text = String::new();
            for &(u, _) in word {
                push(&mut text, li, u);
            }
            let quads = span_quads(&t.pieces, start, end);
            if quads.is_empty() || text.is_empty() {
                continue;
            }
            classes.push(bidi::word_class(&text));
            let word_box = mx::transform_rect(to_vis, mx::aabb(quads.iter().flatten().copied()));
            boxes.push(match level {
                Some(m) => mx::aabb(quads.iter().flatten().map(|&(x, y)| apply(m, x, y))),
                None => word_box,
            });
            let w = PageWord {
                text,
                bbox: word_box,
                line: li,
                object: None,
                chars: (start, end),
            };
            let parts: Vec<Unit> = word.iter().map(|&(u, _)| u).collect();
            shown.push(Some((w, li, parts)));
        }
    }
    let order = crate::reading::reading_order(&boxes, &classes);
    let mut out = Vec::with_capacity(order.len());
    for row in order.chunk_by(|a, b| a.1 == b.1) {
        let rtl = bidi::mostly_right_to_left(row.iter().map(|&(i, _)| classes[i]));
        for &(i, r) in row {
            let Some((mut w, li, units)) = shown[i].take() else {
                continue;
            };
            let unit_classes: Vec<Class> = units.iter().map(|&u| class_of(li, u)).collect();
            let (mut text, mut places) = (String::new(), Vec::new());
            for k in bidi::reorder(&unit_classes, rtl) {
                let (n, at) = match units[k] {
                    Unit::Char(c) => (1, c),
                    Unit::Alt(j) => {
                        let ((a, _), s) = &lines[li].alts[j];
                        (s.chars().count(), *a)
                    }
                };
                push(&mut text, li, units[k]);
                places.extend(std::iter::repeat_n(at, n));
            }
            (w.text, w.line) = (text, r);
            out.push((w, li, places));
        }
    }
    out
}

/// How far from level, either way, a line may slope to count towards a page's
/// [`shared_slope`], in radians: 10°.
const NEARLY_ACROSS: f32 = 0.1745;
/// How far a page's [`shared_slope`] must be from level to count, in radians: 0.1°.
const SLOPED: f32 = 0.00175;

/// The slope of the lines that run nearly across the displayed page (radians, y down),
/// the median of theirs, when it is clearly not level.
fn shared_slope(lines: &[&TextData], to_vis: M) -> Option<f32> {
    let mut slopes: Vec<f32> = lines
        .iter()
        .map(|t| {
            let (x, y) = t.dir;
            (x * to_vis[1] + y * to_vis[3]).atan2(x * to_vis[0] + y * to_vis[2])
        })
        .filter(|a| a.abs() <= NEARLY_ACROSS)
        .collect();
    slopes.sort_by(f32::total_cmp);
    let a = *slopes.get(slopes.len() / 2)?;
    (a.abs() >= SLOPED).then_some(a)
}

/// A word on a page: its text, its box in displayed-page points (y down), and the index
/// of the visual line it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub struct PageWord {
    pub text: String,
    pub bbox: [f32; 4],
    pub line: usize,
    /// The page object (a text line, [`Pdf::page_objects`]) the word is in; `None` for
    /// text inside a form XObject, which is part of no text line of its own.
    pub object: Option<usize>,
    /// Its characters in that line's text, from and to.
    pub chars: (usize, usize),
}

/// Text of a run of words, as for copying: spaces within a line, a line break between
/// lines.
pub fn words_text(words: &[PageWord]) -> String {
    let mut out = String::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            let same_line = words[i - 1].line == w.line;
            out.push(if same_line { ' ' } else { '\n' });
        }
        out.push_str(&w.text);
    }
    out
}

/// User-space boxes covering characters `a..b` of a line, one per piece they touch.
/// Within a piece, characters are placed by their glyph widths, or spread evenly when
/// those are not known.
pub(crate) fn span_boxes(pieces: &[Piece], a: usize, b: usize) -> Vec<[f32; 4]> {
    span_quads(pieces, a, b).into_iter().map(mx::aabb).collect()
}

/// The quadrilaterals (user space) that [`span_boxes`] bound.
fn span_quads(pieces: &[Piece], a: usize, b: usize) -> Vec<[(f32, f32); 4]> {
    let lerp =
        |p: (f32, f32), q: (f32, f32), f: f32| (p.0 + (q.0 - p.0) * f, p.1 + (q.1 - p.1) * f);
    let mut out = Vec::new();
    for p in pieces {
        let (s, e) = p.chars;
        let (lo, hi) = (a.max(s), b.min(e));
        if lo >= hi {
            continue;
        }
        let (f0, f1) = if p.spans.len() == e - s {
            (p.spans[lo - s].0, p.spans[hi - 1 - s].1)
        } else {
            let n = (e - s) as f32;
            ((lo - s) as f32 / n, (hi - s) as f32 / n)
        };
        let c = p.extent;
        out.push([
            lerp(c[0], c[1], f0),
            lerp(c[0], c[1], f1),
            lerp(c[3], c[2], f1),
            lerp(c[3], c[2], f0),
        ]);
    }
    out
}

/// Where each character of a line's `pieces` starts along it and where the last one ends,
/// in displayed-page points from `origin` towards `dir` ([`PageObject::stops`]). Within a
/// piece, characters are placed as [`span_boxes`] places them.
fn caret_stops(pieces: &[Piece], to_vis: M, origin: (f32, f32), dir: (f32, f32)) -> Vec<f32> {
    // How far along the line the point `f` of the way from `a` to `b` (user space) is.
    let along = |(a, b): ((f32, f32), (f32, f32)), f: f32| {
        let (x, y) = apply(to_vis, a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
        (x - origin.0) * dir.0 + (y - origin.1) * dir.1
    };
    let mut stops = Vec::new();
    let mut end = None;
    for p in pieces {
        let n = p.chars.1 - p.chars.0;
        let ends = (p.extent[0], p.extent[1]);
        for j in 0..n {
            let (f0, f1) = if p.spans.len() == n {
                p.spans[j]
            } else {
                (j as f32 / n as f32, (j + 1) as f32 / n as f32)
            };
            stops.push(along(ends, f0));
            end = Some(along(ends, f1));
        }
    }
    stops.extend(end);
    stops
}

/// Object `o`'s turn and own box on the displayed page ([`PageObject::turn`],
/// [`PageObject::frame`]), `to_vis` taking user space there, `bbox` the box round it there;
/// not for a line, `own` the box it takes up in its own space ([`Obj::own`], or a cropped
/// picture's part that shows).
fn own_frame(o: &Obj, own: Option<(M, [f32; 4])>, to_vis: M, bbox: [f32; 4]) -> (f32, [f32; 4]) {
    let at = own;
    let own = match (&o.text, at) {
        (Some(t), _) => mul(t.runs[0].tm, o.ctm),
        (None, Some((m, _))) => m,
        (None, None) => return (0.0, bbox),
    };
    let m = mul(own, to_vis);
    let (across, up) = ((m[0], m[1]), (m[2], m[3]));
    let up = match &o.text {
        Some(t) if t.flipped => (-up.0, -up.1),
        _ => up,
    };
    let Some(turn) = crate::frame::turn_of(across, up) else {
        return (0.0, bbox);
    };
    if crate::frame::quarter(turn).is_some() {
        return (turn, crate::frame::own_box(bbox, turn, [], 0.0));
    }
    let shown = |(x, y): (f32, f32)| apply(to_vis, x, y);
    let points: Vec<(f32, f32)> = match (&o.text, at) {
        (Some(t), _) => (line_points(&t.pieces, &t.text).into_iter())
            .map(shown)
            .collect(),
        (None, Some((m, r))) => [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])]
            .map(|(x, y)| shown(apply(m, x, y)))
            .to_vec(),
        (None, None) => Vec::new(),
    };
    // A stroke reaches half its width past the path, as the box round it does.
    let reach = (o.path.as_ref())
        .filter(|p| p.stroke)
        .map_or(0.0, |p| p.lw * o.ctm[0].hypot(o.ctm[1]) / 2.0)
        * to_vis[0].hypot(to_vis[1]);
    (turn, crate::frame::own_box(bbox, turn, points, reach))
}

/// A line's box in user space: its pieces' boxes, less the pieces showing only whitespace
/// and the whitespace at the line's two ends, which draw nothing and would reach over
/// what is next to the line (a label's tab in a larger font over the next label). Shows
/// with no characters count where they are among the line's text. A piece's box is where
/// the pen goes, not where letters reach past it: a paragraph's frame is measured with it,
/// as the lines set in it are.
fn line_box(pieces: &[Piece], text: &str) -> [f32; 4] {
    mx::aabb(line_points(pieces, text))
}

/// The corners (user space) of what [`line_box`] bounds: its pieces' corners, and those of
/// the parts of the pieces at the line's two ends.
fn line_points(pieces: &[Piece], text: &str) -> Vec<(f32, f32)> {
    let chars: Vec<char> = text.chars().collect();
    let first = chars.iter().position(|c| !c.is_whitespace()).unwrap_or(0);
    let last = chars
        .iter()
        .rposition(|c| !c.is_whitespace())
        .map_or(chars.len(), |i| i + 1);
    let mut points = Vec::new();
    for p in pieces {
        let (s, e) = p.chars;
        if s == e {
            if s >= first && s <= last {
                points.extend(p.corners);
            }
        } else if chars[s..e].iter().all(|c| c.is_whitespace()) {
            continue;
        } else if s >= first && e <= last {
            points.extend(p.corners);
        } else {
            let part = span_quads(std::slice::from_ref(p), s.max(first), e.min(last));
            points.extend(part.into_iter().flatten());
        }
    }
    points
}

/// Turn the show operations of one BT..ET block into line objects, taking the text read in
/// place of their letters from `texts`.
fn group_runs(runs: Vec<RunInfo>, out: &mut Vec<Obj>, texts: &mut ActualTexts) {
    let mut cur: Vec<RunInfo> = Vec::new();
    let mut flush = |cur: &mut Vec<RunInfo>, out: &mut Vec<Obj>| {
        if cur.is_empty() {
            return;
        }
        let group = std::mem::take(cur);
        let text: String = group
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>()
            .join("");
        if text.trim().is_empty() {
            return;
        }
        let mut at = 0;
        let pieces: Vec<Piece> = group
            .iter()
            .map(|r| {
                let n = r.text.chars().count();
                at += n;
                let (lo, len) = (r.reach.0, r.reach.1 - r.reach.0);
                let spans = if r.spans.len() == n && len > 1e-6 {
                    r.spans
                        .iter()
                        .map(|&(a, b)| ((a - lo) / len, (b - lo) / len))
                        .collect()
                } else {
                    Vec::new()
                };
                Piece {
                    chars: (at - n, at),
                    corners: r.corners,
                    extent: r.extent,
                    spans,
                }
            })
            .collect();
        let first = &group[0];
        // The line's baseline is its largest text's (raised and lowered parts are smaller),
        // and each part's rise is how far above it the part starts; float noise isn't one.
        let main = group
            .iter()
            .fold(first, |m, r| if r.size > m.size * 1.01 { r } else { m });
        let up = (-first.dir.1, first.dir.0);
        let rise = |r: &RunInfo| {
            let h = (r.start.0 - main.start.0) * up.0 + (r.start.1 - main.start.1) * up.1;
            if h.abs() < 0.02 * main.size {
                0.0
            } else {
                h
            }
        };
        let lift = rise(first);
        let origin = (first.start.0 - lift * up.0, first.start.1 - lift * up.1);
        let spans = styled_spans(&group, &pieces, rise, main.size);
        let bb = line_box(&pieces, &text);
        let mut line = TextData {
            runs: group.iter().map(|r| r.run.clone()).collect(),
            tm_end: group.last().unwrap().tm_after,
            tlm_end: group.last().unwrap().tlm_after,
            text,
            base: spans[0].base.clone(),
            size: spans[0].size,
            origin,
            dir: first.dir,
            fill: spans[0].fill,
            reuse: spans[0].reuse,
            hidden: !group.iter().any(|r| r.visible),
            vertical: group.iter().any(|r| r.vertical),
            flipped: first.flipped,
            pieces,
            spans,
            alts: Vec::new(),
        };
        line.alts = texts.on(&line);
        out.push(Obj {
            kind: ObjectKind::Text,
            first: first.run.op,
            last: group.last().unwrap().run.op,
            ctm: first.ctm,
            bbox: bb,
            own: None,
            text: Some(line),
            path: None,
            inline: false,
            drawn: first.drawn.clone(),
        });
    };
    for r in runs {
        // Shows join into a line whatever their font, size and colour, when they are next
        // to each other on one baseline, measured against the larger text of the two.
        let join = match cur.last() {
            None => true,
            Some(p) => {
                let same = p.visible == r.visible && p.dir.0 * r.dir.0 + p.dir.1 * r.dir.1 > 0.9999;
                let (dx, dy) = (r.start.0 - p.end.0, r.start.1 - p.end.1);
                let along = dx * p.dir.0 + dy * p.dir.1 + r.lead;
                let perp = (-dx * p.dir.1 + dy * p.dir.0).abs();
                let size = p.size.max(r.size);
                same && perp < 0.3 * size && along > -0.3 * size && along < 0.7 * size
            }
        };
        if !join {
            flush(&mut cur, out);
        }
        if let Some(p) = cur.last_mut() {
            // From the end of the last piece to this piece's first character. A space
            // between words is measured against the smaller text of the two.
            let (dx, dy) = (r.start.0 - p.end.0, r.start.1 - p.end.1);
            let along = dx * p.dir.0 + dy * p.dir.1 + r.lead;
            let size = p.size.min(r.size);
            if along > 0.18 * size && !p.text.ends_with(' ') && !r.text.starts_with(' ') {
                p.text.push(' ');
                p.run.gap = along;
                // The space covers the gap, measured in the run's own units.
                if !p.spans.is_empty() {
                    p.spans.push((p.adv, p.adv + along / p.lin));
                }
            }
        }
        cur.push(r);
    }
    flush(&mut cur, out);
}

/// The parts of a line in one style each: shows next to each other in the same font,
/// size, fill and rise are one part. A show with no characters goes with the part
/// before it, or takes the style of the one after it at the start of the line.
fn styled_spans(
    group: &[RunInfo],
    pieces: &[Piece],
    rise: impl Fn(&RunInfo) -> f32,
    size: f32,
) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    for (k, (r, p)) in group.iter().zip(pieces).enumerate() {
        let lift = rise(r);
        let own = |runs_from: usize| Span {
            chars: p.chars,
            runs: (runs_from, k + 1),
            font: r.font.clone(),
            base: r.base.clone(),
            reuse: r.reuse,
            size: r.size,
            em: r.em,
            fill: r.fill,
            paint: r.paint.clone(),
            rise: lift,
        };
        let empty = p.chars.0 == p.chars.1;
        match spans.last_mut() {
            Some(s)
                if empty
                    || (s.font == r.font
                        && (s.size - r.size).abs() < 0.01 * s.size.max(0.01)
                        && s.fill == r.fill
                        && s.paint.same(&r.paint)
                        && (s.rise - lift).abs() < 0.02 * size) =>
            {
                s.chars.1 = p.chars.1;
                s.runs.1 = k + 1;
            }
            Some(s) if s.chars.0 == s.chars.1 => *s = own(s.runs.0),
            _ => spans.push(own(k)),
        }
    }
    spans
}

#[allow(dead_code)]
pub(crate) fn family_of(base: &str) -> FontChoice {
    let _ = Family::Helvetica;
    FontChoice::from_name(base)
}

#[allow(dead_code)]
fn _unused(_: &Dictionary) -> Result<()> {
    bail!("unused")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Stream};

    /// A page whose reading takes exactly `steps` steps: forms seven deep, each drawing the
    /// one below sixteen times, drawn from the page as often as fits, deepest first, and
    /// the steps left over made up with operators.
    fn page_taking(steps: u64) -> Pdf {
        let mut p = Pdf::new();
        p.insert_blank(0, 612.0, 792.0).unwrap();
        let form = |res: Dictionary, content: Vec<u8>| {
            let d = dictionary! { "Type" => "XObject", "Subtype" => "Form", "Resources" => res };
            Stream::new(d, content)
        };
        // Each form, and the steps drawing it takes: the Do, opening it (its content is
        // under a KiB), and its content.
        let leaf = p.doc.add_object(form(Dictionary::new(), b"n".to_vec()));
        let mut levels = vec![(leaf, 3)];
        for _ in 1..7 {
            let (below, cost) = levels[levels.len() - 1];
            let res = dictionary! { "XObject" => dictionary! { "D" => below } };
            let f = p.doc.add_object(form(res, b"/D Do ".repeat(16)));
            levels.push((f, 2 + 16 * cost));
        }
        let (mut xobjects, mut content, mut left) = (Dictionary::new(), String::new(), steps);
        for (k, &(f, cost)) in levels.iter().enumerate().rev() {
            xobjects.set(format!("L{k}"), f);
            content.push_str(&format!("/L{k} Do ").repeat((left / cost) as usize));
            left %= cost;
        }
        content.push_str(&"n ".repeat(left as usize));
        let content = Stream::new(Dictionary::new(), content.into_bytes());
        let content = p.doc.add_object(content);
        let page = p.page_ids()[0];
        let d = p.doc.get_dictionary_mut(page).unwrap();
        d.set("Contents", content);
        d.set("Resources", dictionary! { "XObject" => xobjects });
        p
    }

    /// A page is read within [`STEPS`], and refused one step past them. Both take about 5 s
    /// in a release build (its forms are lighter than most, 2026-11-05), minutes in a debug one, so
    /// it is opt-in: `cargo test --release -p limarepdf-core --lib -- --ignored
    /// read_within_its_steps`.
    #[test]
    #[ignore]
    fn a_page_is_read_within_its_steps_and_refused_past_them() {
        let p = page_taking(STEPS);
        let read = || p.parse_page(0).map(|_| ());
        let (read, taken) = crate::budget::budget_seam::with_limit(u64::MAX, read);
        read.unwrap();
        assert_eq!(taken, [STEPS]);
        let p = page_taking(STEPS + 1);
        let e = p.parse_page(0).map(|_| ()).unwrap_err();
        let too = e.downcast_ref::<TooComplex>().expect("too complex");
        assert_eq!((too.what, too.limit), (WHAT, STEPS));
    }
}
