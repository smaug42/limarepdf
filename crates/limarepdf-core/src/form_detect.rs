//! Finding a flat form's blanks (#234): the lines to write on, the boxes and table cells, the
//! shaded areas, the tick boxes and the rows of character boxes a page draws, each with the
//! label beside it, so fields can be made there for the user to check.
//!
//! Detecting only reads. The page is drawn without its annotations, form fields among them
//! ([`Pdf::bare_snapshot`]), and its blanks are found in that picture, as the page is shown:
//! lines as long thin runs of ink (a dotted or dashed line's gaps bridged), boxes as the closed
//! spaces lines and changes of shade leave (a table's open ends closed), tick boxes as small
//! ones standing alone, square or round, or typed. The page's words, recognised text among
//! them, are kept out of the lines (light words on a dark band kept in it) and give the
//! labels: inside a box at its top left (headings far apart each heading a field), else
//! beside a blank on its line, else above or below it (captions far apart each captioning a
//! part); lines one under another with nothing else on their rows become one field of
//! several lines. A scan's picture is its page, so the same reading serves it. How well this
//! does on real forms is measured by `tests/form_detect.rs`'s ignored measure (testing.md).
//! Making the fields is [`Pdf::add_found_fields`]:
//! one step, through `form_make`'s owner of new fields, named as Duplicate names copies
//! (`form_copy`'s `Taken`), in rows as the tab order's rule has them (`form_make::in_order`).

use crate::form_copy::Taken;
use crate::form_make::{in_order, KindProperties, NewField, TabOrder, XFA_ONLY};
use crate::matrix::{self as mx, M};
use crate::objects::{PageObject, PageWord};
use crate::ocr::SHOWN_TILT;
use crate::ocr_editable::{line_moves, recognised_places};
use crate::render::Renderer;
use crate::scan::{estimate_skew, Img};
use crate::{Field, Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::{Object, ObjectId};
use std::collections::{HashMap, HashSet};

/// Pixels to a point the page is drawn at to find its blanks: 144 dpi.
const SCALE: f32 = 2.0;
/// The most pixels a page is drawn in: a larger page is drawn smaller.
#[cfg(not(fuzzing))]
const MOST_PIXELS: f32 = 8.0e6;
/// Fuzzing (fuzz/README.md) draws every page smaller, as a page 40 times the size is drawn:
/// libFuzzer follows each comparison the pixels go through, so a page drawn as usual takes
/// seconds.
#[cfg(fuzzing)]
const MOST_PIXELS: f32 = 0.2e6;
/// How much darker than the paper a pixel is, of 255, to be drawn on.
const INK: u8 = 28;
/// A line's shortest piece, in points: shorter than a tick box's side.
const RUN: f32 = 4.0;
/// A line's thickest, in points; anything thicker both ways is a shaded area.
const THICK: f32 = 3.0;
/// The most two touching pixels of one shaded area (or of the paper) differ by, of 255.
const SHADE_STEP: u8 = 8;
/// How much darker than the paper, of 255, a box's shade is at most to be written in: a
/// darker one is a heading's band, or crossed out.
const DARKEST_SHADE: f32 = 45.0;
/// The widest gap a dotted or dashed line has, in points.
const GAP: f32 = 2.2;
/// A run of ink this long, in points, is a line even where a word's box is: a box's border or
/// an underline passing a label.
const LONG: f32 = 12.0;
/// The shortest line to write on, in points.
const SHORTEST_LINE: f32 = 18.0;
/// The tallest a field on a line is made, in points.
const LINE_HEIGHT: f32 = 16.0;
/// A field this tall or taller, in points, takes several lines.
const SEVERAL_LINES: f32 = 30.0;
/// A tick box's smallest and largest side, in points.
const TICK: (f32, f32) = (4.0, 20.0);
/// The farthest a label is from what it labels, in points: beside a box (or a row of
/// character boxes), beside a line, and beside a tick box.
const LABEL_GAP: f32 = 48.0;
const LINE_LABEL_GAP: f32 = 30.0;
const TICK_LABEL_GAP: f32 = 12.0;
/// The farthest a label is left of its line or box, in points, with nothing drawn between
/// them: a column of labels set apart from their blanks.
const FAR_LABEL_GAP: f32 = 216.0;
/// The thickest line written on, in points, a pixel taken off for its edges drawn grey: a
/// heavier rule decorates the page.
const WRITING_LINE: f32 = 2.0;
/// The most a line written on rises along its length, a pixel left out: a scan's line left a
/// little sloped (a fax's warped 0.4°), not a chart's.
const SLOPE: f32 = 0.02;
/// The widest gap between a label's words, in points.
const WORD_GAP: f32 = 8.0;
/// How far round a scan's word its print may reach past the box recognising it found, in
/// points: the bottoms of its letters, left behind, read as a leader.
const SCAN_MARGIN: f32 = 1.0;
/// How far a scan's ink reaches past its print each way, in points: the blur and grain
/// darker than the paper by [`INK`]. A box found on a scan is that much larger each way, as
/// the same form printed by a computer has it.
const SCAN_BLUR: f32 = 0.5;
/// The widest gap in a scan's line, in points, where a hairline scanned in black and white a
/// little tilted breaks as it steps from one row of dots to the next (about 3 points at 0.6°
/// and 300 dpi, wider the less it is tilted): bridged where nothing is written in it and the
/// pieces either side are [`BROKEN_PIECE`] times as long or longer, none of their pieces
/// drawn without a gap longer than [`BROKEN_STEPS`] times the length between two steps (two
/// lines side by side are each longer). A dashed line's gaps are shorter.
const BROKEN_GAP: f32 = 8.0;
const BROKEN_PIECE: usize = 3;
const BROKEN_STEPS: f32 = 1.25;
/// A gap this wide, in points, between the captions under a line or the headings along a
/// box's top parts them: each has a field of its own.
const SPLIT_GAP: f32 = 20.0;
/// The longest name made from a label, in characters; the label in full is its description,
/// up to [`LABEL_CHARS`].
const NAME_CHARS: usize = 40;
const LABEL_CHARS: usize = 200;
/// Characters typed as tick boxes.
const BOXES: [char; 13] = [
    '☐', '☑', '☒', '□', '▢', '◻', '⬜', '❏', '❐', '❑', '❒', '○', '◯',
];

/// A blank found on a page, where a field can be made ([`Pdf::detect_form_fields`]).
#[derive(Clone, Debug, PartialEq)]
pub struct FoundField {
    /// Its page (zero-based).
    pub page: usize,
    /// A text field, a checkbox or a signature field.
    pub kind: NewField,
    /// Where the field goes, in displayed-page points (y down).
    pub rect: [f32; 4],
    /// The label read beside it, as the page has it: its description. Empty when it has
    /// none.
    pub label: String,
    /// The name made from its label; empty for its kind's own ("Text1").
    pub name: String,
    /// A text field of several lines.
    pub multiline: bool,
    /// A text field over a row of character boxes: how many.
    pub comb: Option<usize>,
}

/// What [`Pdf::detect_form_fields`] found, page by page, in rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundFields {
    pub found: Vec<FoundField>,
    /// Pages that couldn't be looked at (zero-based), and why.
    pub skipped: Vec<(usize, String)>,
    /// Scanned pages (zero-based) tilted 2° or more, and by how much, in degrees: positive,
    /// tilted clockwise (lines run down to the right). Their fields are level, each on its
    /// blank's middle, so a long one is off its blank towards its ends.
    pub tilted: Vec<(usize, f32)>,
}

impl Pdf {
    /// Find the blanks on `pages` (zero-based) where fields can be made: lines to write on
    /// (drawn, or runs of underscores or dots), empty boxes and table cells and the room
    /// below or beside a label in a box, light shaded areas, rows of character boxes (or of
    /// ticks along a line), and tick boxes, drawn or typed. Each is named from its label;
    /// places a field covers, and blanks holding text, are left out. Only reads the
    /// document. `stop` is asked before each page: `None` once it says so. `done` is told how
    /// many pages are done after each. Refused for a page that isn't there and in an
    /// XFA-only form.
    ///
    /// A scan's labels are its recognised text: recognise the pages
    /// [`Pdf::pages_to_recognise`] names first ([`Pdf::ocr_pages_stoppable`]). A tilted scan
    /// is looked at straightened, its words turned with it, and each field put level on its
    /// blank's middle; one tilted 2° or more is in [`FoundFields::tilted`].
    pub fn detect_form_fields(
        &mut self,
        pages: &[usize],
        stop: &dyn Fn() -> bool,
        done: &dyn Fn(usize),
    ) -> Result<Option<FoundFields>> {
        if self.xfa_only() {
            bail!(XFA_ONLY);
        }
        let ids = self.page_ids();
        if let Some(&bad) = pages.iter().find(|&&p| p >= ids.len()) {
            bail!("there is no page {}", bad + 1);
        }
        if stop() {
            return Ok(None);
        }
        let drawn = crate::render::load(self.bare_snapshot()?, None)?;
        let r = Renderer::new(&drawn);
        let fields = self.form_fields();
        let mut out = FoundFields::default();
        let mut seen = HashSet::new();
        for (n, &i) in pages.iter().enumerate() {
            if stop() {
                return Ok(None);
            }
            if seen.insert(i) {
                match self.blanks_on(&r, ids[i], i, &fields) {
                    Ok((found, slope)) => {
                        out.found.extend(found);
                        if slope.abs() >= SHOWN_TILT {
                            out.tilted.push((i, slope.to_degrees()));
                        }
                    }
                    Err(e) => out.skipped.push((i, format!("{e:#}"))),
                }
            }
            done(n + 1);
        }
        Ok(Some(out))
    }

    /// Make fields where `found` says, in its order, in one step: each named from its label
    /// as Duplicate names copies (a name taken gets the next number: Date, Date2), or as
    /// its kind's new fields are when it has none; described by its label; a checkbox
    /// without a border of its own, the page drawing its box. Returns the new widgets.
    /// Refused, with nothing changed, when any can't be made, and in an XFA-only form.
    pub fn add_found_fields(&mut self, found: &[FoundField]) -> Result<Vec<(u32, u16)>> {
        if self.xfa_only() {
            bail!(XFA_ONLY);
        }
        self.atomically(|p| {
            let mut taken = Taken::of(p)?;
            let mut made = Vec::with_capacity(found.len());
            for f in found {
                if !matches!(
                    f.kind,
                    NewField::Text | NewField::Checkbox | NewField::Signature
                ) {
                    bail!("only text fields, checkboxes and signature fields are found");
                }
                let w = p.add_form_field(f.page, f.kind, f.rect, None)?;
                let mut props = p.field_properties(w)?;
                if let Some(name) = (!f.name.is_empty()).then(|| taken.next_free(&f.name)) {
                    props.name = name.unwrap_or(props.name);
                }
                taken.take(&props.name);
                props.description = f.label.clone();
                if let KindProperties::Text {
                    multiline,
                    max_len,
                    comb,
                    ..
                } = &mut props.kind
                {
                    *multiline = f.multiline;
                    if let Some(n) = f.comb {
                        (*max_len, *comb) = (Some(n), true);
                    }
                }
                if matches!(props.kind, KindProperties::Checkbox { .. }) {
                    props.look.border_color = None;
                }
                p.set_field_properties(w, &props)?;
                made.push(w);
            }
            Ok(made)
        })
    }

    /// The blanks on page `index` (zero-based), object `page`, drawn by `r`, those `fields`
    /// cover left out; and, for a scan, how much it is tilted (radians, y down: clockwise
    /// positive), else 0. A tilted scan's blanks are found in its picture straightened, the
    /// words its labels are read from and the fields on it moved with their print, and each
    /// put back level on its middle.
    fn blanks_on(
        &self,
        r: &Renderer,
        page: ObjectId,
        index: usize,
        fields: &[Field],
    ) -> Result<(Vec<FoundField>, f32)> {
        let (w, h) = r.page_size(index)?;
        let scale = SCALE.min((MOST_PIXELS / (w * h).max(1.0)).sqrt());
        let picture = crate::ocr::luma(r.render(index, scale)?)?;
        let parsed = self.parse_page_of(page)?;
        let mut words = self.words_in(page, &parsed)?;
        let objects = self.objects_of(page, &parsed)?;
        let mut covered: Vec<[f32; 4]> = (fields.iter().flat_map(|f| &f.widgets))
            .filter(|w| w.page == index)
            .map(|w| w.bbox)
            .collect();
        let s = picture.width() as f32 / w.max(1.0);
        // A scan: a picture covering half the page or more, its text recognised. Its tilt is
        // measured as Optimise measures one, its rules and print together.
        let scan = self.large_picture(page, &parsed);
        let slope = match scan {
            true => estimate_skew(&Img::Gray(picture.clone())).unwrap_or(0.0),
            false => 0.0,
        };
        let (picture, back) = if slope == 0.0 {
            (picture, None)
        } else {
            let (level, to_tilted) = crate::ocr::straightened(picture, slope);
            let tilted_px =
                mx::inv(to_tilted).ok_or_else(|| anyhow!("the page can't be turned"))?;
            let turn = mx::mul(
                mx::mul([s, 0.0, 0.0, s, 0.0, 0.0], tilted_px),
                [1.0 / s, 0.0, 0.0, 1.0 / s, 0.0, 0.0],
            );
            let back = mx::inv(turn).ok_or_else(|| anyhow!("the page can't be turned"))?;
            let to_shown = self.to_shown(page).map_err(|why| anyhow!(why))?;
            let (lines, placed): (Vec<usize>, Vec<_>) =
                recognised_places(&parsed, to_shown).into_iter().unzip();
            let moves: HashMap<usize, M> =
                lines.into_iter().zip(line_moves(turn, &placed)).collect();
            for w in &mut words {
                let m = (w.object.and_then(|o| moves.get(&o))).copied();
                w.bbox = moved(m.unwrap_or(turn), w.bbox);
            }
            for c in &mut covered {
                *c = moved(turn, *c);
            }
            (level, Some(back))
        };
        // In black and white, a tilted scan's hairlines break where they step from one row of
        // dots to the next: this far apart.
        let steps = match slope != 0.0 {
            true => (self.black_and_white_dot(page)).map(|d| d / slope.abs().tan()),
            false => None,
        };
        let pieces = pieces_of(&words, &objects);
        let (pw, ph) = (picture.width() as usize, picture.height() as usize);
        let blanks = find(picture.as_raw(), pw, ph, s, &pieces, &covered, scan, steps);
        let found = (blanks.into_iter())
            .map(|b| {
                let mut f = b.at(index);
                if let Some(back) = back {
                    f.rect = moved(back, f.rect);
                }
                f
            })
            .collect();
        Ok((found, slope))
    }

    /// The size of a dot of the scan the page with object `page` is, in points, when its
    /// picture is black and white (a bit a dot).
    fn black_and_white_dot(&self, page: ObjectId) -> Option<f32> {
        let t = self.scan_target(page).ok()?;
        let d = &(self.doc.get_object(t.id).ok()?.as_stream().ok()?).dict;
        let one_bit = d.get(b"BitsPerComponent").and_then(Object::as_i64).ok() == Some(1)
            || d.get(b"ImageMask").and_then(Object::as_bool).ok() == Some(true);
        (one_bit && t.dpi > 0.0).then_some(72.0 / t.dpi)
    }
}

/// The box `b` (points) moved by `m`: by a move along the page's sides as it moves it; by a
/// turn, its middle where the turn takes it and its size kept, so a level box stays level.
fn moved(m: M, b: [f32; 4]) -> [f32; 4] {
    if m[1].abs() < 1e-6 && m[2].abs() < 1e-6 {
        return mx::transform_rect(m, b);
    }
    let (x, y) = mx::apply(m, (b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let (hw, hh) = ((b[2] - b[0]) / 2.0, (b[3] - b[1]) / 2.0);
    [x - hw, y - hh, x + hw, y + hh]
}

/// What a piece of a page's text is: words; a leader, a run of underscores, dots or dashes
/// that is a line to write on or leads to one; or a mark, a box typed in a symbol font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bit {
    Words,
    Leader,
    Mark,
}

/// A piece of a page's text: a word, or part of one (a label typed against its underscores).
#[derive(Clone, Debug)]
struct Piece {
    text: String,
    /// Displayed-page points, y down.
    bbox: [f32; 4],
    bit: Bit,
}

/// The pieces of a page's words, each word's font found in `objects`.
fn pieces_of(words: &[PageWord], objects: &[PageObject]) -> Vec<Piece> {
    let mut out = Vec::new();
    for w in words {
        let symbol = (w.object.and_then(|i| objects.get(i))).is_some_and(|o| {
            let span = (o.spans.iter()).find(|s| s.chars.0 <= w.chars.0 && w.chars.0 < s.chars.1);
            let font = (span.map(|s| s.font_name.as_str()))
                .or(o.font_name.as_deref())
                .unwrap_or("")
                .to_ascii_lowercase();
            ["dingbat", "wingding", "webding"]
                .iter()
                .any(|f| font.contains(f))
        });
        split(&w.text, w.bbox, symbol, &mut out);
    }
    out
}

/// About how wide `c` is, in ems: Helvetica's widths, near enough to tell where a word's
/// underscores start.
fn width(c: char) -> f32 {
    match c {
        'i' | 'j' | 'l' | 'I' | 't' | 'f' | 'r' | '.' | ',' | ':' | ';' | '\'' | '!' | '|'
        | ' ' | '(' | ')' | '[' | ']' | '/' | '-' => 0.3,
        'm' | 'w' | 'M' | 'W' => 0.85,
        c if c.is_uppercase() => 0.68,
        _ => 0.556,
    }
}

/// A leader's characters.
fn leads(c: char) -> bool {
    matches!(c, '_' | '.' | '…' | '-' | '·')
}

/// The pieces of the word `text` in `bbox`: a mark when it is typed in a symbol font or is a
/// box character; else its runs of leader characters long enough to be one (two underscores,
/// or three of the others) and the text between, each given its share of the box.
fn split(text: &str, bbox: [f32; 4], symbol: bool, out: &mut Vec<Piece>) {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return;
    }
    if symbol || (chars.len() == 1 && BOXES.contains(&chars[0])) {
        out.push(Piece {
            text: text.to_string(),
            bbox,
            bit: Bit::Mark,
        });
        return;
    }
    // (from, to, a leader)
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let l = leads(chars[i]);
        let mut j = i + 1;
        while j < chars.len() && leads(chars[j]) == l {
            j += 1;
        }
        let run = &chars[i..j];
        let long = l
            && (run.iter().filter(|&&c| c == '_').count() >= 2
                || run
                    .iter()
                    .map(|&c| if c == '…' { 3 } else { 1 })
                    .sum::<usize>()
                    >= 3);
        match runs.last_mut() {
            Some(last) if !last.2 && !long => last.1 = j,
            _ => runs.push((i, j, long)),
        }
        i = j;
    }
    let bit = |long: bool| if long { Bit::Leader } else { Bit::Words };
    // A word running down the page isn't split.
    let upright = bbox[2] - bbox[0] >= bbox[3] - bbox[1];
    if runs.len() == 1 || !upright {
        out.push(Piece {
            text: text.to_string(),
            bbox,
            bit: bit(runs.len() == 1 && runs[0].2),
        });
        return;
    }
    let total: f32 = chars.iter().map(|&c| width(c)).sum();
    let per = (bbox[2] - bbox[0]) / total.max(f32::EPSILON);
    let mut x = bbox[0];
    for (a, b, long) in runs {
        let w = chars[a..b].iter().map(|&c| width(c)).sum::<f32>() * per;
        out.push(Piece {
            text: chars[a..b].iter().collect(),
            bbox: [x, bbox[1], x + w, bbox[3]],
            bit: bit(long),
        });
        x += w;
    }
}

/// Whether a line to write on joins others under it into one field of several lines: not
/// (captioned, character boxes, or other words on its row), as the first (labelled beside
/// it), or as any (alone on its row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Join {
    Not,
    Lead,
    Any,
}

/// A blank found, before it is given its page.
#[derive(Clone, Debug)]
struct Blank {
    rect: [f32; 4],
    tick: bool,
    label: String,
    multiline: bool,
    comb: Option<usize>,
    /// Which wins where two overlap: the higher.
    rank: u8,
}

impl Blank {
    fn at(self, page: usize) -> FoundField {
        let kind = match (self.tick, signs(&self.label)) {
            (true, _) => NewField::Checkbox,
            (false, true) => NewField::Signature,
            (false, false) => NewField::Text,
        };
        FoundField {
            page,
            kind,
            rect: self.rect,
            name: name_from(&self.label),
            label: self.label,
            multiline: self.multiline && kind == NewField::Text,
            comb: self.comb.filter(|_| kind == NewField::Text),
        }
    }
}

/// Whether a label asks for a signature.
fn signs(label: &str) -> bool {
    let l = label.to_lowercase();
    l.contains("signature")
        || l.contains("sign here")
        || l.split(|c: char| !c.is_alphanumeric())
            .any(|w| w == "signed")
}

/// Whether `w`, a label's first word (periods taken out), numbers its item: "12", "(b)",
/// "b)", "A1".
fn numbers(w: &str) -> bool {
    let core = w.trim_start_matches('(').trim_end_matches(')');
    let paren = core.len() != w.len();
    let digits = |s: &str| !s.is_empty() && s.len() <= 3 && s.chars().all(|c| c.is_ascii_digit());
    let mut chars = core.chars();
    match (chars.next(), chars.as_str()) {
        (Some(c), rest) if c.is_ascii_alphabetic() => (paren && rest.is_empty()) || digits(rest),
        _ => digits(core),
    }
}

/// Whether a label keeps its blank for the office that takes the form.
fn official(label: &str) -> bool {
    let l = label.to_lowercase();
    [
        "office use",
        "official use",
        "for office",
        "administrative use",
    ]
    .iter()
    .any(|o| l.contains(o))
}

/// The name a field labelled `label` is given: its words, periods taken out (a period would
/// put it below another field), up to [`NAME_CHARS`] characters cut at a word, without the
/// colon or other signs at its ends.
fn name_from(label: &str) -> String {
    let plain: String = label.chars().filter(|&c| c != '.').collect();
    let mut out = String::new();
    let mut words: Vec<&str> = plain.split_whitespace().collect();
    if words.len() > 1 && numbers(words[0]) {
        words.remove(0);
    }
    for w in words {
        let more = out.chars().count() + usize::from(!out.is_empty()) + w.chars().count();
        if more > NAME_CHARS && !out.is_empty() {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    let out: String = out.chars().take(NAME_CHARS).collect();
    let sign = |c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ':' | ',' | ';' | '-' | '–' | '—' | '/' | '*' | '•' | '(' | '_' | '#' | '?' | '$'
            )
    };
    out.trim_matches(sign).to_string()
}

/// A line's bits in [`Sheet::line`]: a horizontal line, a vertical one, a shaded area's edge.
const H: u8 = 1;
const V: u8 = 2;
const EDGE: u8 = 4;

/// A run of a line along a row or column of pixels: its row (column), where it starts and
/// ends along it, how many of its pixels are drawn (the rest bridge a dotted line's gaps),
/// and its longest piece drawn without a gap.
#[derive(Clone, Copy, Debug)]
struct Stretch {
    line: usize,
    from: usize,
    to: usize,
    drawn: usize,
    solid: usize,
}

/// For each pixel drawn on, how long the run of drawn pixels it is in is across and down.
fn extents(mark: &[bool], w: usize, h: usize) -> (Vec<u16>, Vec<u16>) {
    let mut across = vec![0u16; w * h];
    let mut down = vec![0u16; w * h];
    let cap = |n: usize| n.min(u16::MAX as usize) as u16;
    for y in 0..h {
        let row = y * w;
        let mut x = 0;
        while x < w {
            if !mark[row + x] {
                x += 1;
                continue;
            }
            let s = x;
            while x < w && mark[row + x] {
                x += 1;
            }
            across[row + s..row + x].fill(cap(x - s));
        }
    }
    for x in 0..w {
        let mut y = 0;
        while y < h {
            if !mark[y * w + x] {
                y += 1;
                continue;
            }
            let s = y;
            while y < h && mark[y * w + x] {
                y += 1;
            }
            for j in s..y {
                down[j * w + x] = cap(y - s);
            }
        }
    }
    (across, down)
}

/// The runs of thin ink along `lines` rows (columns) of `along` pixels, at least `run` long,
/// gaps of up to `gap` pixels not thin (not drawn, or drawn by a line across) bridged.
fn stretches(
    lines: usize,
    along: usize,
    at: impl Fn(usize, usize) -> usize,
    thin: impl Fn(usize) -> bool,
    gap: usize,
    run: usize,
) -> Vec<Stretch> {
    let mut out = Vec::new();
    for l in 0..lines {
        let mut a = 0;
        while a < along {
            if !thin(at(l, a)) {
                a += 1;
                continue;
            }
            let (from, mut to, mut drawn) = (a, a, 1);
            // The longest piece without a gap, and the one ending at `to`.
            let (mut solid, mut piece) = (1, 1);
            let mut k = a + 1;
            while k < along {
                if thin(at(l, k)) {
                    piece = if k == to + 1 { piece + 1 } else { 1 };
                    solid = solid.max(piece);
                    (to, drawn) = (k, drawn + 1);
                } else if k - to > gap {
                    break;
                }
                k += 1;
            }
            if to + 1 - from >= run {
                out.push(Stretch {
                    line: l,
                    from,
                    to,
                    drawn,
                    solid,
                });
            }
            a = to + 1;
        }
    }
    out
}

/// `runs`, in order as [`stretches`] gives them, each joined to the next along its row
/// (column) across a gap of up to `wide` pixels that is `clear` (row or column, the gap's
/// first pixel and the one after its last) when both are [`BROKEN_PIECE`] times the gap long
/// or longer, with no piece drawn without a gap longer than `longest` pixels: a scan's line
/// broken ([`BROKEN_GAP`]).
fn bridged(
    runs: Vec<Stretch>,
    wide: usize,
    longest: usize,
    clear: impl Fn(usize, usize, usize) -> bool,
) -> Vec<Stretch> {
    let mut out: Vec<Stretch> = Vec::with_capacity(runs.len());
    // The last run joined to the last of `out`.
    let mut piece: Option<Stretch> = None;
    for r in runs {
        if let (Some(last), Some(p)) = (out.last_mut(), piece) {
            let gap = r.from.saturating_sub(last.to + 1);
            let fits = |s: Stretch| s.to + 1 - s.from >= BROKEN_PIECE * gap && s.solid <= longest;
            if last.line == r.line
                && gap <= wide
                && fits(p)
                && fits(r)
                && clear(r.line, last.to + 1, r.from)
            {
                (last.to, last.drawn) = (r.to, last.drawn + r.drawn);
                last.solid = last.solid.max(r.solid);
                piece = Some(r);
                continue;
            }
        }
        out.push(r);
        piece = Some(r);
    }
    out
}

/// The paper's shade: the commonest of the page's pixels.
fn paper_of(lum: &[u8]) -> u8 {
    let mut count = [0usize; 256];
    for &v in lum {
        count[v as usize] += 1;
    }
    (0..256).max_by_key(|&i| (count[i], i)).unwrap_or(255) as u8
}

/// `b` (points) in pixels at `s` to a point, within `w` by `h`.
fn px(b: [f32; 4], s: f32, w: usize, h: usize) -> [usize; 4] {
    let c = |v: f32, n: usize| ((v * s).round().max(0.0) as usize).min(n);
    [c(b[0], w), c(b[1], h), c(b[2], w), c(b[3], h)]
}

fn area(a: [f32; 4]) -> f32 {
    (a[2] - a[0]).max(0.0) * (a[3] - a[1]).max(0.0)
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    area([
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ])
}

fn middle(b: [f32; 4]) -> (f32, f32) {
    ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)
}

fn holds(r: [f32; 4], (x, y): (f32, f32)) -> bool {
    x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3]
}

/// How far `a` and `b` overlap across.
fn across(a: [f32; 4], b: [f32; 4]) -> f32 {
    a[2].min(b[2]) - a[0].max(b[0])
}

/// A closed space the page's lines and shaded areas leave: its inside, in points, and
/// whether it is shaded.
#[derive(Clone, Copy, Debug)]
struct Cell {
    r: [f32; 4],
    tint: bool,
}

/// A horizontal line, in points: its ends, its top and bottom, how much of it is drawn, and
/// how thick it is: its rows' runs over its length, as a line a little sloped steps down rows
/// thin all along (on a scan tilted too little to straighten, or warped as a fax feed warps).
#[derive(Clone, Copy, Debug)]
struct Seg {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    drawn: f32,
    thick: f32,
}

impl Seg {
    fn len(&self) -> f32 {
        self.x1 - self.x0
    }

    fn dotted(&self) -> bool {
        self.drawn < 0.7
    }
}

/// A page's picture as the blanks are found in it.
struct Sheet<'a> {
    w: usize,
    h: usize,
    /// Pixels to a point.
    s: f32,
    lum: &'a [u8],
    paper: u8,
    /// Drawn on, the page's words left out.
    mark: Vec<bool>,
    /// Each pixel's line bits ([`H`], [`V`], [`EDGE`]).
    line: Vec<u8>,
    /// The horizontal lines' runs, row by row.
    rows: Vec<Stretch>,
}

impl<'a> Sheet<'a> {
    /// The picture `lum`, `w` by `h`, `s` pixels to a point, the page's text `pieces` left out
    /// of its ink; on a `scan`, each word's box and [`SCAN_MARGIN`] round it, as recognising
    /// text finds a word's box only about its print. On a scan in black and white tilted, its
    /// lines step from one row of dots to the next every `steps` points, and break there.
    fn new(
        lum: &'a [u8],
        w: usize,
        h: usize,
        s: f32,
        pieces: &[Piece],
        scan: bool,
        steps: Option<f32>,
    ) -> Self {
        let paper = paper_of(lum);
        let cut = paper.saturating_sub(INK);
        let raw: Vec<bool> = lum.iter().map(|&v| v < cut).collect();
        let (across0, down0) = extents(&raw, w, h);
        let long = (LONG * s) as u16;
        let mut mark = raw;
        let m = if scan { SCAN_MARGIN } else { 0.0 };
        for p in pieces.iter().filter(|p| p.bit == Bit::Words) {
            let b = p.bbox;
            let [x0, y0, x1, y1] = px([b[0] - m, b[1] - m, b[2] + m, b[3] + m], s, w, h);
            let inked: Vec<usize> = (y0..y1)
                .map(|y| mark[y * w + x0..y * w + x1].iter().filter(|&&m| m).count())
                .collect();
            // Mostly ink: light words on a dark band, which stays whole (the rows the band
            // fills, where the box reaches past it).
            let band = 10 * inked.iter().sum::<usize>() >= 6 * (x1 - x0) * (y1 - y0);
            for y in y0..y1 {
                let dark = band && 2 * inked[y - y0] > x1 - x0;
                let row = y * w;
                // On a scan, a long run along the row is the word's own unless it goes on past
                // its box, as a border or a rule passing it does: scanned print's letters run
                // together, and their tops and feet read as lines to write on.
                let on = |x: usize| mark[row + x];
                let passing_to = match x0 > 0 && on(x0 - 1) {
                    true => (x0..x1).find(|&x| !on(x)).unwrap_or(x1),
                    false => x0,
                };
                let passing_from = match x1 < w && on(x1) {
                    true => (x0..x1).rev().find(|&x| !on(x)).map_or(x0, |x| x + 1),
                    false => x1,
                };
                for x in x0..x1 {
                    let i = row + x;
                    let passing = !scan || x < passing_to || x >= passing_from;
                    if dark {
                        mark[i] = true;
                    } else if (across0[i] < long || !passing) && down0[i] < long {
                        mark[i] = false;
                    }
                }
            }
        }
        let (across, down) = extents(&mark, w, h);
        let thick = (THICK * s).ceil() as u16;
        let run = ((RUN * s).round() as usize).max(2);
        let gap = ((GAP * s).round() as usize).max(1);
        // A scan's lines broken where they step, joined where none of its text is in the gap.
        let written: Vec<[usize; 4]> = (pieces.iter())
            .map(|p| p.bbox)
            .map(|b| px([b[0] - m, b[1] - m, b[2] + m, b[3] + m], s, w, h))
            .collect();
        let broken = (BROKEN_GAP * s).round() as usize;
        let joined = |runs: Vec<Stretch>, down: bool| match steps {
            Some(p) if p.is_finite() && p > 0.0 => {
                let longest = (BROKEN_STEPS * p * s).min(w.max(h) as f32) as usize;
                bridged(runs, broken, longest, |l, from, to| {
                    !written.iter().any(|b| match down {
                        false => (b[1]..b[3]).contains(&l) && from < b[2] && to > b[0],
                        true => (b[0]..b[2]).contains(&l) && from < b[3] && to > b[1],
                    })
                })
            }
            _ => runs,
        };
        let mut line = vec![0u8; w * h];
        let rows = joined(
            stretches(
                h,
                w,
                |l, a| l * w + a,
                |i| mark[i] && down[i] <= thick,
                gap,
                run,
            ),
            false,
        );
        for st in &rows {
            for i in st.line * w + st.from..=st.line * w + st.to {
                if !mark[i] || down[i] <= thick {
                    line[i] |= H;
                }
            }
        }
        let cols = joined(
            stretches(
                w,
                h,
                |l, a| a * w + l,
                |i| mark[i] && across[i] <= thick,
                gap,
                run,
            ),
            true,
        );
        for st in &cols {
            for a in st.from..=st.to {
                let i = a * w + st.line;
                if !mark[i] || across[i] <= thick {
                    line[i] |= V;
                }
            }
        }
        let shaded = |i: usize| mark[i] && down[i] > thick && across[i] > thick;
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if shaded(i)
                    && (x == 0
                        || y == 0
                        || x + 1 == w
                        || y + 1 == h
                        || !shaded(i - 1)
                        || !shaded(i + 1)
                        || !shaded(i - w)
                        || !shaded(i + w))
                {
                    line[i] |= EDGE;
                }
            }
        }
        Sheet {
            w,
            h,
            s,
            lum,
            paper,
            mark,
            line,
            rows,
        }
    }

    /// The closed spaces, nearly rectangular, not touching the picture's edge nor taking
    /// most of the page, nor shaded darker than [`DARKEST_SHADE`].
    fn cells(&self) -> Vec<Cell> {
        let (w, h) = (self.w, self.h);
        let mut id = vec![false; w * h];
        let mut stack = Vec::new();
        let mut out = Vec::new();
        for start in 0..w * h {
            if self.line[start] != 0 || id[start] {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
            let (mut count, mut edge, mut all) = (0usize, false, 0u64);
            // Its paper (not ink): how much, and its shades summed.
            let (mut clear, mut sum) = (0usize, 0u64);
            id[start] = true;
            stack.push(start);
            // Into ink and out of it (words), else only where the shade stays: a light shaded
            // area ends where the paper starts, line or no line.
            let joins = |i: usize, j: usize| {
                self.mark[i] || self.mark[j] || self.lum[i].abs_diff(self.lum[j]) <= SHADE_STEP
            };
            while let Some(i) = stack.pop() {
                let (x, y) = (i % w, i / w);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                count += 1;
                all += self.lum[i] as u64;
                if !self.mark[i] {
                    clear += 1;
                    sum += self.lum[i] as u64;
                }
                edge |= x == 0 || y == 0 || x + 1 == w || y + 1 == h;
                let next = [
                    (x > 0).then(|| i - 1),
                    (x + 1 < w).then(|| i + 1),
                    (y > 0).then(|| i - w),
                    (y + 1 < h).then(|| i + w),
                ];
                for j in next.into_iter().flatten() {
                    if self.line[j] == 0 && !id[j] && joins(i, j) {
                        id[j] = true;
                        stack.push(j);
                    }
                }
            }
            let full = (x1 + 1 - x0) * (y1 + 1 - y0);
            // Its paper's shade, words left out; all of it when it is mostly ink (a shading
            // darker than ink's threshold, or a band).
            let shade = match 2 * clear >= count {
                true => sum as f32 / clear.max(1) as f32,
                false => all as f32 / count as f32,
            };
            if edge
                || 100 * count < 85 * full
                || full as f32 > 0.4 * (w * h) as f32
                || shade < self.paper as f32 - DARKEST_SHADE
            {
                continue;
            }
            let s = self.s;
            let r = [
                x0 as f32 / s,
                y0 as f32 / s,
                (x1 + 1) as f32 / s,
                (y1 + 1) as f32 / s,
            ];
            if r[2] - r[0] >= 3.5 && r[3] - r[1] >= 3.5 {
                out.push(Cell {
                    r,
                    tint: shade < self.paper as f32 - 12.0,
                });
            }
        }
        out
    }

    /// The small closed spaces any ink leaves, a tick box's size and about as wide as tall,
    /// round or square, filling most of their box: tick boxes drawn as circles, or as squares
    /// too small or too faint for lines. Their insides, in points.
    fn holes(&self) -> Vec<[f32; 4]> {
        let (w, h, s) = (self.w, self.h, self.s);
        let most = (TICK.1 * s).ceil() as usize;
        let mut seen = vec![false; w * h];
        let mut stack = Vec::new();
        let mut out = Vec::new();
        for start in 0..w * h {
            if self.mark[start] || seen[start] {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
            let (mut count, mut sum, mut edge) = (0usize, 0u64, false);
            seen[start] = true;
            stack.push(start);
            while let Some(i) = stack.pop() {
                let (x, y) = (i % w, i / w);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                count += 1;
                sum += self.lum[i] as u64;
                edge |= x == 0 || y == 0 || x + 1 == w || y + 1 == h;
                let next = [
                    (x > 0).then(|| i - 1),
                    (x + 1 < w).then(|| i + 1),
                    (y > 0).then(|| i - w),
                    (y + 1 < h).then(|| i + w),
                ];
                for j in next.into_iter().flatten() {
                    if !self.mark[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            let (bw, bh) = (x1 + 1 - x0, y1 + 1 - y0);
            if edge || bw > most || bh > most {
                continue;
            }
            let r = [
                x0 as f32 / s,
                y0 as f32 / s,
                (x1 + 1) as f32 / s,
                (y1 + 1) as f32 / s,
            ];
            let (cw, ch) = (r[2] - r[0], r[3] - r[1]);
            let mean = sum as f32 / count as f32;
            if (TICK.0..=TICK.1).contains(&cw)
                && (TICK.0..=TICK.1).contains(&ch)
                && (0.75..=1.33).contains(&(cw / ch))
                && 10 * count >= 7 * bw * bh
                && mean >= self.paper as f32 - 20.0
            {
                out.push(r);
            }
        }
        out
    }

    /// Closes the open ends of a table's rows: where two lines `segs`, one above the other,
    /// end at the same place and a line down joins them further in, a line down at the end
    /// too, so the end cells are closed spaces.
    fn close_ends(&mut self, segs: &[Seg]) {
        let (w, h, s) = (self.w, self.h, self.s);
        let px_of = |v: f32, n: usize| ((v * s).max(0.0) as usize).min(n.saturating_sub(1));
        for a in segs
            .iter()
            .filter(|g| !g.dotted() && g.len() >= SHORTEST_LINE)
        {
            let shared = |b: &Seg| across([a.x0, 0.0, a.x1, 0.0], [b.x0, 0.0, b.x1, 0.0]);
            let below = (segs.iter())
                .filter(|b| !b.dotted() && b.y0 > a.y1 + 3.0 && b.y0 - a.y1 <= 80.0)
                .filter(|b| shared(b) >= 0.8 * a.len().max(b.len()))
                .min_by(|p, q| p.y0.total_cmp(&q.y0));
            let Some(b) = below else {
                continue;
            };
            let (top, bottom) = (px_of(a.y1, h), px_of(b.y0, h));
            let (lo, hi) = (
                px_of(a.x0.max(b.x0) + 2.0, w),
                px_of(a.x1.min(b.x1) - 2.0, w),
            );
            if bottom <= top + 1 || hi <= lo {
                continue;
            }
            let joined = (lo..hi).any(|x| {
                let down = (top..bottom)
                    .filter(|&y| self.line[y * w + x] & V != 0)
                    .count();
                10 * down >= 9 * (bottom - top)
            });
            if !joined {
                continue;
            }
            let (from, to) = (px_of(a.y0, h), px_of(b.y1, h));
            for (ea, eb, right) in [(a.x0, b.x0, false), (a.x1, b.x1, true)] {
                if (ea - eb).abs() > 2.0 {
                    continue;
                }
                let x = match right {
                    true => px_of(ea.max(eb), w + 1).saturating_sub(1),
                    false => px_of(ea.min(eb), w),
                };
                for y in from..=to {
                    self.line[y * w + x] |= V;
                }
            }
        }
    }

    /// Whether the space `r` (points) stands alone, as a tick box does: past a thin border,
    /// mostly paper round it, not the gaps of a picture or of a logo's shapes.
    fn alone(&self, r: [f32; 4]) -> bool {
        let (near, far) = (1.8, 3.3);
        let outer = px(
            [r[0] - far, r[1] - far, r[2] + far, r[3] + far],
            self.s,
            self.w,
            self.h,
        );
        let inner = px(
            [r[0] - near, r[1] - near, r[2] + near, r[3] + near],
            self.s,
            self.w,
            self.h,
        );
        let (mut ring, mut inked) = (0usize, 0usize);
        for y in outer[1]..outer[3] {
            for x in outer[0]..outer[2] {
                if (inner[0]..inner[2]).contains(&x) && (inner[1]..inner[3]).contains(&y) {
                    continue;
                }
                ring += 1;
                inked += usize::from(self.mark[y * self.w + x]);
            }
        }
        ring > 0 && 10 * inked <= 4 * ring
    }

    /// Whether a line runs down from near (`x`, `y`) (points): a box's side starting at a
    /// corner there, rounded or not.
    fn stem(&self, x: f32, y: f32) -> bool {
        let s = self.s;
        let [a, top, b, bottom] = px([x - 5.0, y + 4.0, x + 5.0, y + 12.0], s, self.w, self.h);
        bottom > top
            && (a..b).any(|c| {
                let down = (top..bottom)
                    .filter(|&r| self.line[r * self.w + c] & V != 0)
                    .count();
                10 * down >= 9 * (bottom - top)
            })
    }

    /// Whether nothing is drawn across `r`, in points (a box's side, a line, a tick box or
    /// shading): a label left of it and a blank right of it go together.
    fn clear(&self, r: [f32; 4]) -> bool {
        let [a, top, b, bottom] = px(r, self.s, self.w, self.h);
        (top..bottom).all(|y| {
            self.line[y * self.w + a..y * self.w + b.max(a)]
                .iter()
                .all(|&l| l == 0)
        })
    }

    /// The horizontal lines: the rows' runs joined where they lie on each other. A run lying on
    /// several joins them all: a line drawn over rows of pixels, its edge broken in the row
    /// above where it is drawn grey (as a scan straightened draws it), is one line.
    fn segments(&self) -> Vec<Seg> {
        // x0, x1, y0, y1, drawn, length summed
        let mut segs: Vec<[usize; 6]> = Vec::new();
        // Joined into another.
        let mut gone: Vec<bool> = Vec::new();
        let (mut active, mut next): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
        let mut row = usize::MAX;
        for st in &self.rows {
            if st.line != row {
                active = match row != usize::MAX && st.line == row + 1 {
                    true => std::mem::take(&mut next),
                    false => Vec::new(),
                };
                next.clear();
                row = st.line;
            }
            let len = st.to + 1 - st.from;
            let on: Vec<usize> = (active.iter().copied())
                .filter(|&k| !gone[k])
                .filter(|&k| {
                    let g = &segs[k];
                    let ov = g[1].min(st.to) as isize - g[0].max(st.from) as isize + 1;
                    // Lying on it; or going on from its end a row lower or higher, as a thin
                    // line a little sloped steps (a scan straightened all but a fraction of a
                    // degree).
                    let steps = (0..=2).contains(&ov) && (st.to > g[1] || st.from < g[0]);
                    (ov > 0 && 2 * ov as usize >= len.min(g[1] + 1 - g[0])) || steps
                })
                .collect();
            let k = match on.split_first() {
                Some((&k, rest)) => {
                    for &j in rest {
                        let o = segs[j];
                        let g = &mut segs[k];
                        (g[0], g[1]) = (g[0].min(o[0]), g[1].max(o[1]));
                        (g[2], g[3]) = (g[2].min(o[2]), g[3].max(o[3]));
                        (g[4], g[5]) = (g[4] + o[4], g[5] + o[5]);
                        gone[j] = true;
                    }
                    let g = &mut segs[k];
                    (g[0], g[1], g[3]) = (g[0].min(st.from), g[1].max(st.to), st.line);
                    (g[4], g[5]) = (g[4] + st.drawn, g[5] + len);
                    k
                }
                None => {
                    segs.push([st.from, st.to, st.line, st.line, st.drawn, len]);
                    gone.push(false);
                    segs.len() - 1
                }
            };
            next.retain(|&j| !gone[j]);
            if !next.contains(&k) {
                next.push(k);
            }
        }
        let s = self.s;
        (segs.into_iter().zip(gone))
            .filter(|(_, gone)| !gone)
            .map(|(g, _)| Seg {
                x0: g[0] as f32 / s,
                x1: (g[1] + 1) as f32 / s,
                y0: g[2] as f32 / s,
                y1: (g[3] + 1) as f32 / s,
                drawn: g[4] as f32 / g[5].max(1) as f32,
                thick: g[5] as f32 / (g[1] + 1 - g[0]) as f32 / s,
            })
            .collect()
    }

    /// Where a line `seg` has evenly spaced ticks standing on it, as character boxes are
    /// sometimes marked: the span they mark out, and how many boxes.
    fn ticks(&self, seg: &Seg) -> Option<(f32, f32, usize)> {
        let s = self.s;
        let top = (seg.y0 * s).round() as usize;
        if top < 2 {
            return None;
        }
        let (lo, hi) = ((1.5 * s) as usize, (9.0 * s) as usize);
        let x0 = ((seg.x0 * s) as usize).min(self.w);
        let x1 = ((seg.x1 * s) as usize).min(self.w);
        let mut at: Vec<(usize, usize)> = Vec::new();
        for x in x0..x1 {
            let mut k = 0;
            while k < top && self.mark[(top - 1 - k) * self.w + x] {
                k += 1;
            }
            if (lo..=hi).contains(&k) {
                match at.last_mut() {
                    Some(t) if t.1 + 1 == x => t.1 = x,
                    _ => at.push((x, x)),
                }
            }
        }
        let wide = (2.5 * s) as usize;
        let xs: Vec<f32> = (at.into_iter())
            .filter(|t| t.1 - t.0 < wide)
            .map(|t| (t.0 + t.1) as f32 / 2.0 / s)
            .collect();
        // The longest run of evenly spaced ticks.
        let mut best: Option<(usize, usize, f32)> = None;
        let mut i = 0;
        while i + 1 < xs.len() {
            let d = xs[i + 1] - xs[i];
            let mut j = i + 1;
            while j + 1 < xs.len() && ((xs[j + 1] - xs[j]) - d).abs() <= 0.25 * d {
                j += 1;
            }
            if (4.0..=30.0).contains(&d) && best.is_none_or(|b| j - i > b.1 - b.0) {
                best = Some((i, j, d));
            }
            i = j;
        }
        let (i, j, d) = best?;
        let (a, b) = ((xs[i] - d).max(seg.x0), (xs[j] + d).min(seg.x1));
        let n = ((b - a) / d).round() as usize;
        (n >= 3).then_some((a, b, n))
    }

    /// How far up from `y` (points) the room over `x0..x1` is clear of lines, at most `most`
    /// points.
    fn clear_above(&self, x0: f32, x1: f32, y: f32, most: f32) -> f32 {
        let s = self.s;
        let (a, b) = (
            ((x0 * s) as usize).min(self.w),
            ((x1 * s) as usize).min(self.w),
        );
        if b <= a {
            return 0.0;
        }
        let bottom = (y * s) as usize;
        let reach = (most * s) as usize;
        for k in 1..=reach.min(bottom) {
            let row = (bottom - k) * self.w;
            let ruled = (a..b)
                .filter(|&x| self.line[row + x] & (H | EDGE) != 0)
                .count();
            if 10 * ruled >= 3 * (b - a) {
                return (k - 1) as f32 / s;
            }
        }
        most.min(bottom as f32 / s)
    }

    /// The box round the ink drawn within `b` (points), if any.
    fn ink(&self, b: [f32; 4]) -> Option<[f32; 4]> {
        let [x0, y0, x1, y1] = px(b, self.s, self.w, self.h);
        let mut out: Option<[usize; 4]> = None;
        for y in y0..y1 {
            for x in x0..x1 {
                if self.mark[y * self.w + x] {
                    let o = out.get_or_insert([x, y, x, y]);
                    *o = [o[0].min(x), o[1].min(y), o[2].max(x), o[3].max(y)];
                }
            }
        }
        let s = self.s;
        out.map(|o| {
            [
                o[0] as f32 / s,
                o[1] as f32 / s,
                (o[2] + 1) as f32 / s,
                (o[3] + 1) as f32 / s,
            ]
        })
    }
}

/// The text of `pieces`, in order, as a label: one space between, at most [`LABEL_CHARS`].
fn label_of(pieces: &[&Piece]) -> String {
    let joined: Vec<&str> = pieces.iter().map(|p| p.text.as_str()).collect();
    let all = joined.join(" ");
    let all = all.split_whitespace().collect::<Vec<_>>().join(" ");
    all.chars().take(LABEL_CHARS).collect()
}

/// The words of one line `row`, left to right, as phrases: a gap wider than [`SPLIT_GAP`]
/// starts the next.
fn phrases<'p>(row: &[&'p Piece]) -> Vec<Vec<&'p Piece>> {
    let mut out: Vec<Vec<&Piece>> = Vec::new();
    for &p in row {
        match out.last_mut() {
            Some(g) if p.bbox[0] - end_of(g) <= SPLIT_GAP => g.push(p),
            _ => out.push(vec![p]),
        }
    }
    out
}

/// Where the words `g` end, rightmost.
fn end_of(g: &[&Piece]) -> f32 {
    g.iter().map(|p| p.bbox[2]).fold(f32::MIN, f32::max)
}

/// Whether `label`, far from its blank, reads as a label: a letter in it, the first past an
/// item's number not lower case. A paragraph's last words ("and enter the") and a number
/// alone don't.
fn starts_a_label(label: &[&Piece]) -> bool {
    let name = name_from(&label_of(label));
    (name.chars().find(|c| c.is_alphabetic())).is_some_and(|c| !c.is_lowercase())
}

/// A currency sign or other mark between a label and its blank, passed over.
fn by_the_way(p: &Piece) -> bool {
    p.text.chars().all(|c| !c.is_alphanumeric())
}

/// The words of the phrase ending with `last`, leftwards on its line: each next one at most
/// [`WORD_GAP`] before the one after it. In reading order.
fn phrase_left<'p>(last: &'p Piece, words: &[&'p Piece]) -> Vec<&'p Piece> {
    let mut out = vec![last];
    let mut at = last;
    loop {
        let row = |p: &Piece| {
            let (ov, h) = (
                p.bbox[3].min(at.bbox[3]) - p.bbox[1].max(at.bbox[1]),
                (at.bbox[3] - at.bbox[1]).min(p.bbox[3] - p.bbox[1]),
            );
            ov >= 0.5 * h
        };
        let prev = (words.iter().copied())
            .filter(|p| row(p) && p.bbox[2] <= at.bbox[0] + 1.0)
            .filter(|p| at.bbox[0] - p.bbox[2] <= WORD_GAP)
            .filter(|p| !out.iter().any(|o| std::ptr::eq(*o, *p)))
            .max_by(|a, b| a.bbox[2].total_cmp(&b.bbox[2]));
        match prev {
            Some(p) => {
                out.push(p);
                at = p;
            }
            None => break,
        }
    }
    out.reverse();
    out
}

/// The words of the phrase starting with `first`, rightwards on its line, stopping before
/// `stops` (other tick boxes).
fn phrase_right<'p>(first: &'p Piece, words: &[&'p Piece], stops: &[[f32; 4]]) -> Vec<&'p Piece> {
    let mut out = vec![first];
    let mut at = first;
    loop {
        let row = |p: &Piece| {
            let (ov, h) = (
                p.bbox[3].min(at.bbox[3]) - p.bbox[1].max(at.bbox[1]),
                (at.bbox[3] - at.bbox[1]).min(p.bbox[3] - p.bbox[1]),
            );
            ov >= 0.5 * h
        };
        let next = (words.iter().copied())
            .filter(|p| row(p) && p.bbox[0] >= at.bbox[2] - 1.0)
            .filter(|p| p.bbox[0] - at.bbox[2] <= WORD_GAP)
            .filter(|p| !out.iter().any(|o| std::ptr::eq(*o, *p)))
            .min_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
        match next {
            Some(p)
                if !stops
                    .iter()
                    .any(|s| s[0] >= at.bbox[2] - 0.5 && s[2] <= p.bbox[0] + 0.5) =>
            {
                out.push(p);
                at = p;
            }
            _ => break,
        }
    }
    out
}

/// The label just left of `x`, its middle between `top` and `bottom`: the nearest word ending
/// at most `gap` before `x`, and the words of its phrase before it.
fn left_of<'p>(x: f32, top: f32, bottom: f32, gap: f32, words: &[&'p Piece]) -> Vec<&'p Piece> {
    let near = (words.iter().copied())
        .filter(|p| (top..=bottom).contains(&middle(p.bbox).1))
        .filter(|p| p.bbox[2] <= x + 1.0 && x - p.bbox[2] <= gap)
        .max_by(|a, b| a.bbox[2].total_cmp(&b.bbox[2]));
    near.map(|n| phrase_left(n, words)).unwrap_or_default()
}

/// The line of words just above `r`, over it.
fn above<'p>(r: [f32; 4], words: &[&'p Piece]) -> Vec<&'p Piece> {
    let over = |p: &&Piece| across(p.bbox, r) >= 0.5 * (p.bbox[2] - p.bbox[0]);
    let near = (words.iter().copied())
        .filter(|p| p.bbox[3] >= r[1] - 14.0 && p.bbox[3] <= r[1] + 1.0)
        .filter(over)
        .max_by(|a, b| a.bbox[3].total_cmp(&b.bbox[3]));
    let Some(n) = near else {
        return Vec::new();
    };
    let mut row: Vec<&Piece> = (words.iter().copied())
        .filter(|p| {
            let (_, y) = middle(p.bbox);
            y >= n.bbox[1] && y <= n.bbox[3] && p.bbox[0] >= r[0] - 5.0 && p.bbox[2] <= r[2] + 5.0
        })
        .collect();
    row.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
    row
}

/// The blanks of a page's picture `lum` (`w` by `h`, `s` pixels to a point), its text
/// `pieces`; places `covered` (fields there already) left out; whether it is a `scan`, and,
/// for one in black and white tilted, how far its lines go between the steps they break at
/// (points). In rows.
#[allow(clippy::too_many_arguments)]
fn find(
    lum: &[u8],
    w: usize,
    h: usize,
    s: f32,
    pieces: &[Piece],
    covered: &[[f32; 4]],
    scan: bool,
    steps: Option<f32>,
) -> Vec<Blank> {
    if w < 2 || h < 2 || lum.len() != w * h || s.is_nan() || s <= 0.0 {
        return Vec::new();
    }
    let mut sheet = Sheet::new(lum, w, h, s, pieces, scan, steps);
    let segs = sheet.segments();
    sheet.close_ends(&segs);
    let cells = sheet.cells();
    let words: Vec<&Piece> = pieces.iter().filter(|p| p.bit == Bit::Words).collect();
    let empty = |r: [f32; 4]| !words.iter().any(|p| holds(r, middle(p.bbox)));
    // Within a word: a letter's hole.
    let in_word = |r: [f32; 4]| words.iter().any(|p| overlap(p.bbox, r) >= 0.5 * area(r));
    // Nothing drawn between the word `p` and `x`, where a blank starts (its border's width
    // left out).
    let clear_to =
        |p: &Piece, x: f32| sheet.clear([p.bbox[2] + 1.0, p.bbox[1], x - 3.0, p.bbox[3]]);
    // The label left of a blank starting at `x`: near it, else farther off with nothing between.
    let label_left = |x: f32, top: f32, bottom: f32| {
        let near = left_of(x, top, bottom, LABEL_GAP, &words);
        if !near.is_empty() {
            return near;
        }
        let far = left_of(x, top, bottom, FAR_LABEL_GAP, &words);
        match far.last() {
            Some(p) if clear_to(p, x) && starts_a_label(&far) => far,
            _ => Vec::new(),
        }
    };
    let mut blanks: Vec<Blank> = Vec::new();

    // Rows of character boxes: three or more small empty boxes side by side, alike, not in a
    // grid of them.
    let small: Vec<usize> = (0..cells.len())
        .filter(|&i| {
            let r = cells[i].r;
            let (cw, ch) = (r[2] - r[0], r[3] - r[1]);
            (TICK.0..=30.0).contains(&cw)
                && (5.0..=30.0).contains(&ch)
                && cw <= 1.6 * ch
                && empty(r)
        })
        .collect();
    let right_of = |i: usize| {
        let a = cells[i].r;
        (small.iter().copied())
            .filter(|&j| {
                let b = cells[j].r;
                (b[1] - a[1]).abs() <= 1.5
                    && (b[3] - a[3]).abs() <= 1.5
                    && b[0] >= a[2] - 0.5
                    && b[0] - a[2] <= 3.5
            })
            .min_by(|&j, &k| cells[j].r[0].total_cmp(&cells[k].r[0]))
    };
    let mut in_rows: HashSet<usize> = HashSet::new();
    let starts: Vec<usize> = (small.iter().copied())
        .filter(|&i| !small.iter().any(|&j| right_of(j) == Some(i)))
        .collect();
    for start in starts {
        let mut row = vec![start];
        while let Some(n) = right_of(*row.last().unwrap()) {
            if row.contains(&n) || row.len() > 200 {
                break;
            }
            row.push(n);
        }
        if row.len() < 3 {
            continue;
        }
        let mut widths: Vec<f32> = row.iter().map(|&i| cells[i].r[2] - cells[i].r[0]).collect();
        widths.sort_by(f32::total_cmp);
        let mid = widths[widths.len() / 2];
        if widths.iter().any(|&x| (x - mid).abs() > 0.35 * mid) {
            continue;
        }
        let (first, last) = (cells[row[0]].r, cells[*row.last().unwrap()].r);
        // A grid: small boxes just above or below with the same edges.
        let grid = (small.iter().copied())
            .filter(|j| !row.contains(j))
            .filter(|&j| {
                let o = cells[j].r;
                ((o[3] - first[1]).abs() <= 3.5 || (o[1] - first[3]).abs() <= 3.5)
                    && row.iter().any(|&i| (cells[i].r[0] - o[0]).abs() <= 1.5)
            })
            .count()
            >= 2;
        if grid {
            continue;
        }
        let r = [
            first[0] - 0.5,
            first[1] - 0.5,
            last[2] + 0.5,
            first[3] + 0.5,
        ];
        let mut label = label_left(r[0], r[1] - 2.0, r[1] + 16.0);
        if label.is_empty() {
            label = above(r, &words);
        }
        blanks.push(Blank {
            rect: r,
            tick: false,
            label: label_of(&label),
            multiline: false,
            comb: Some(row.len()),
            rank: 4,
        });
        in_rows.extend(row);
    }

    // Tick boxes. Typed ones (a box in a symbol font), as the ink they draw, a shadow and all.
    let mut ticks: Vec<[f32; 4]> = Vec::new();
    for p in pieces.iter().filter(|p| p.bit == Bit::Mark) {
        if let Some(b) = sheet.ink(p.bbox) {
            let (bw, bh) = (b[2] - b[0], b[3] - b[1]);
            if (TICK.0..=TICK.1).contains(&bw)
                && (TICK.0..=TICK.1).contains(&bh)
                && (0.6..=1.6).contains(&(bw / bh))
                && !ticks.iter().any(|t| overlap(*t, b) > 0.0)
            {
                ticks.push(b);
            }
        }
    }
    let typed = ticks.len();
    // A box's inside grown to the middle of its border, and on a scan by the blur too.
    let blur = if scan { SCAN_BLUR } else { 0.0 };
    let grown = |r: [f32; 4]| {
        let e = 0.75 + blur;
        [r[0] - e, r[1] - e, r[2] + e, r[3] + e]
    };
    // Drawn ones: small, square and empty spaces the lines leave.
    for (i, c) in cells.iter().enumerate() {
        let r = c.r;
        let (cw, ch) = (r[2] - r[0], r[3] - r[1]);
        let t = grown(r);
        if in_rows.contains(&i)
            || !(TICK.0..=TICK.1).contains(&cw)
            || !(TICK.0..=TICK.1).contains(&ch)
            || !(0.6..=1.6).contains(&(cw / ch))
            || !empty(r)
            || in_word(r)
            || ticks[..typed].iter().any(|&o| overlap(o, t) > 0.0)
            || !sheet.alone(r)
        {
            continue;
        }
        ticks.push(t);
    }
    // Round ones, and squares the lines missed.
    for r in sheet.holes() {
        let t = grown(r);
        if empty(r) && !in_word(r) && !ticks.iter().any(|&o| overlap(o, t) > 0.0) && sheet.alone(r)
        {
            ticks.push(t);
        }
    }
    for &t in &ticks {
        let band = (t[1] - 3.0, t[3] + 3.0);
        let first = (words.iter().copied())
            .filter(|p| (band.0..=band.1).contains(&middle(p.bbox).1))
            .filter(|p| p.bbox[0] >= t[2] - 1.0 && p.bbox[0] - t[2] <= TICK_LABEL_GAP)
            .min_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
        let label = match first {
            Some(f) => phrase_right(f, &words, &ticks),
            None => left_of(t[0], band.0, band.1, TICK_LABEL_GAP, &words),
        };
        blanks.push(Blank {
            rect: t,
            tick: true,
            label: label_of(&label),
            multiline: false,
            comb: None,
            rank: 4,
        });
    }

    // Boxes with room to write: empty, or below or beside a label at their top left.
    let combs: Vec<(Seg, (f32, f32, usize))> = (segs.iter())
        .filter(|g| !g.dotted() && g.len() >= SHORTEST_LINE)
        .filter_map(|g| sheet.ticks(g).map(|t| (*g, t)))
        .collect();
    for (i, c) in cells.iter().enumerate() {
        let r = c.r;
        let (cw, ch) = (r[2] - r[0], r[3] - r[1]);
        if in_rows.contains(&i) || cw < 12.0 || ch < 7.0 {
            continue;
        }
        let inside = |b: [f32; 4]| overlap(b, r) >= 0.8 * area(b);
        if ticks.iter().any(|&t| inside(t)) {
            continue;
        }
        // A line partway across it: the line is the blank, not the box.
        let ruled = segs.iter().any(|g| {
            g.y0 > r[1] + 2.0
                && g.y1 < r[3] - 2.0
                && g.x0 >= r[0] - 1.0
                && g.x1 <= r[2] + 1.0
                && g.len() >= 0.4 * cw
        });
        if ruled {
            continue;
        }
        let pad = if c.tint { -0.5 } else { 1.0 - blur };
        let room = [r[0] + pad, r[1] + pad, r[2] - pad, r[3] - pad];
        let held: Vec<&Piece> = (words.iter().copied())
            .filter(|p| holds(r, middle(p.bbox)))
            .collect();
        // The row goes on into a box right of it: it heads the row, its blank is there.
        let heads_row = cells.iter().any(|o| {
            (o.r[1] - r[1]).abs() <= 3.0
                && (o.r[3] - r[3]).abs() <= 3.0
                && o.r[0] >= r[2] - 1.0
                && o.r[0] - r[2] <= 6.0
        });
        let (field, label, below) = if held.is_empty() {
            let mut label = label_left(r[0], r[1] - 2.0, r[3].min(r[1] + 16.0));
            if label.is_empty() {
                label = above(r, &words);
            }
            if label.is_empty() {
                label = headers(&cells, i, &words);
            }
            (room, label, false)
        } else {
            let signs_only = held.iter().all(|p| by_the_way(p));
            match labelled(r, room, &held, !heads_row || signs_only) {
                Some((f, below)) => (f, held.clone(), below),
                None => continue,
            }
        };
        if field[2] - field[0] < 15.0 || field[3] - field[1] < 7.0 {
            continue;
        }
        // Headings far apart along its top, the first at its left: a field under each.
        if below {
            let first_line = held.iter().map(|p| p.bbox[3]).fold(f32::MAX, f32::min);
            let mut top: Vec<&Piece> = (held.iter().copied())
                .filter(|p| middle(p.bbox).1 <= first_line)
                .collect();
            top.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
            let heads = phrases(&top);
            if heads.len() >= 2 && heads[0][0].bbox[0] <= r[0] + 8.0 {
                let mut a = field[0];
                let mut parts = Vec::new();
                for (k, head) in heads.iter().enumerate() {
                    let b = heads.get(k + 1).map_or(field[2], |n| n[0].bbox[0] - 3.0);
                    parts.push(Blank {
                        rect: [a, field[1], b, field[3]],
                        tick: false,
                        label: label_of(head),
                        multiline: field[3] - field[1] >= SEVERAL_LINES,
                        comb: None,
                        rank: 3,
                    });
                    a = b + 2.0;
                }
                if parts.iter().all(|p| p.rect[2] - p.rect[0] >= 15.0) {
                    blanks.extend(parts);
                    continue;
                }
            }
        }
        // Ticks on its bottom edge mark out character boxes.
        let comb = (combs.iter())
            .filter(|(g, _)| (g.y0 - r[3]).abs() <= 2.5)
            .find(|(_, t)| t.0 >= r[0] - 1.0 && t.1 <= r[2] + 1.0 && t.1 - t.0 >= 0.5 * cw)
            .map(|(_, t)| *t);
        let (field, comb) = match comb {
            Some((a, b, n)) => ([a, field[1], b, field[3]], Some(n)),
            None => (field, None),
        };
        blanks.push(Blank {
            rect: field,
            tick: false,
            label: label_of(&label),
            multiline: comb.is_none() && field[3] - field[1] >= SEVERAL_LINES,
            comb,
            rank: 3,
        });
    }

    // Lines to write on, and whether each may join the one above it (see below).
    let mut lines: Vec<(Blank, Join)> = Vec::new();
    for g in &segs {
        let rise = g.y1 - g.y0 - g.thick - 1.0 / s;
        if g.len() < SHORTEST_LINE || g.thick - 1.0 / s > WRITING_LINE || rise > SLOPE * g.len() {
            continue;
        }
        let next_to = |c: &Cell| {
            if (c.r[3] - g.y0).abs() <= 2.5 || (c.r[1] - g.y1).abs() <= 2.5 {
                across(c.r, [g.x0, 0.0, g.x1, 0.0]).max(0.0)
            } else {
                0.0
            }
        };
        if cells.iter().map(next_to).sum::<f32>() >= 0.6 * g.len() {
            continue;
        }
        // A box's top, its sides going down from both ends.
        if sheet.stem(g.x0, g.y1) && sheet.stem(g.x1, g.y1) {
            continue;
        }
        let row_band = (g.y0 - 12.0, g.y1 + 4.0);
        let on_row = |p: &Piece| (row_band.0..=row_band.1).contains(&p.bbox[3]);
        if g.dotted() {
            // A leader: something follows it on its line.
            let followed = words
                .iter()
                .any(|p| on_row(p) && p.bbox[0] >= g.x1 - 1.0 && p.bbox[0] - g.x1 <= 25.0)
                || segs.iter().any(|o| {
                    (o.y0 - g.y0).abs() <= 4.0 && o.x0 >= g.x1 - 1.0 && o.x0 - g.x1 <= 25.0
                });
            if followed {
                continue;
            }
        }
        // Words standing on it: a label on its left end, else it underlines text.
        let standing: Vec<&Piece> = (words.iter().copied())
            .filter(|p| across(p.bbox, [g.x0, 0.0, g.x1, 0.0]) > 2.0)
            .filter(|p| p.bbox[3] >= g.y0 - 5.0 && p.bbox[3] <= g.y1 + 3.0)
            .collect();
        let mut x0 = g.x0;
        let mut label: Vec<&Piece> = Vec::new();
        if !standing.is_empty() {
            let right = standing.iter().map(|p| p.bbox[2]).fold(f32::MIN, f32::max);
            let left = standing.iter().map(|p| p.bbox[0]).fold(f32::MAX, f32::min);
            if right > g.x0 + 0.6 * g.len() || left > g.x0 + 15.0 {
                continue;
            }
            // A paragraph's last line, ending on a rule: the line before it runs on over the
            // rest of the rule.
            let (top, tall) = (
                standing.iter().map(|p| p.bbox[1]).fold(f32::MAX, f32::min),
                standing
                    .iter()
                    .map(|p| p.bbox[3] - p.bbox[1])
                    .fold(0.0, f32::max),
            );
            let before = (words.iter())
                .filter(|p| p.bbox[3] <= top + 1.0 && p.bbox[3] >= top - 1.8 * tall)
                .map(|p| across(p.bbox, [right, 0.0, g.x1, 0.0]).max(0.0))
                .sum::<f32>();
            if before >= 0.5 * (g.x1 - right) {
                continue;
            }
            x0 = right + 3.0;
            let mut s = standing.clone();
            s.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
            label = s;
        }
        let x1 = g.x1;
        if x1 - x0 < 15.0 {
            continue;
        }
        let words_over = (words.iter())
            .filter(|p| across(p.bbox, [x0, 0.0, x1, 0.0]) > 1.0 && p.bbox[3] <= g.y0 + 1.0)
            .map(|p| p.bbox[3])
            .fold(f32::MIN, f32::max);
        let free = sheet.clear_above(x0, x1, g.y0, 20.0).min(g.y0 - words_over);
        let tall = (free - 1.0).min(LINE_HEIGHT);
        if tall < 8.0 {
            continue;
        }
        let rect = [x0, g.y0 - tall, x1, g.y0 - 0.3];
        if label.is_empty() {
            // Beside it, past a currency sign and dots leading to it.
            let mut reach = x0;
            let mut found = Vec::new();
            for _ in 0..8 {
                if let Some(d) = segs.iter().find(|o| {
                    o.dotted()
                        && (o.y0 - g.y0).abs() <= 4.0
                        && o.x1 <= reach + 1.0
                        && reach - o.x1 <= 20.0
                }) {
                    reach = d.x0;
                    continue;
                }
                let near = (words.iter().copied())
                    .filter(|p| (g.y0 - 12.0..=g.y0 + 2.0).contains(&middle(p.bbox).1))
                    .filter(|p| p.bbox[2] <= reach + 1.0 && reach - p.bbox[2] <= FAR_LABEL_GAP)
                    .max_by(|a, b| a.bbox[2].total_cmp(&b.bbox[2]))
                    .filter(|p| reach - p.bbox[2] <= LINE_LABEL_GAP || clear_to(p, reach));
                match near {
                    Some(n) if by_the_way(n) => reach = n.bbox[0],
                    Some(n) => {
                        found = phrase_left(n, &words);
                        if reach - n.bbox[2] > LINE_LABEL_GAP && !starts_a_label(&found) {
                            found.clear();
                        }
                        break;
                    }
                    None => break,
                }
            }
            label = found;
        }
        let rank = if g.dotted() { 1 } else { 2 };
        let blank = |rect, label: &[&Piece], comb| Blank {
            rect,
            tick: false,
            label: label_of(label),
            multiline: false,
            comb,
            rank,
        };
        let alone_on_row = !words.iter().any(|p| {
            let y = middle(p.bbox).1;
            y > g.y0 - 12.0 && y < g.y0 + 2.0 && (p.bbox[2] <= x0 + 1.0 || p.bbox[0] >= x1 - 1.0)
        });
        let mut join = match (label.is_empty(), alone_on_row) {
            (false, _) => Join::Lead,
            (true, true) => Join::Any,
            (true, false) => Join::Not,
        };
        if label.is_empty() {
            // Its caption under it; captions far apart each caption a part of it.
            let mut under: Vec<&Piece> = (words.iter().copied())
                .filter(|p| p.bbox[1] >= g.y1 - 1.0 && p.bbox[1] <= g.y1 + 9.0)
                .filter(|p| (g.x0..=g.x1).contains(&middle(p.bbox).0))
                .filter(|p| p.bbox[3] - p.bbox[1] <= 12.0)
                .collect();
            if let Some(top) = under.iter().map(|p| p.bbox[1]).reduce(f32::min) {
                under.retain(|p| p.bbox[1] <= top + 3.0);
            }
            under.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
            if !under.is_empty() {
                join = Join::Not;
            }
            let captions = phrases(&under);
            if captions.len() >= 2 {
                let mut parts = Vec::new();
                let mut a = rect[0];
                for (k, c) in captions.iter().enumerate() {
                    let b = match captions.get(k + 1) {
                        Some(next) => (end_of(c) + next[0].bbox[0]) / 2.0,
                        None => rect[2] + 1.5,
                    };
                    parts.push(blank([a, rect[1], b - 1.5, rect[3]], c, None));
                    a = b + 1.5;
                }
                if parts.iter().all(|p| p.rect[2] - p.rect[0] >= 15.0) {
                    blanks.extend(parts);
                    continue;
                }
            }
            label = under;
        }
        let comb = (combs.iter())
            .find(|(o, _)| (o.y0 - g.y0).abs() < 0.5 && (o.x0 - g.x0).abs() < 0.5)
            .map(|(_, t)| t);
        let (rect, comb, join) = match comb {
            Some(&(a, b, n)) if a >= x0 - 1.0 => ([a, rect[1], b, rect[3]], Some(n), Join::Not),
            _ => (rect, None, join),
        };
        lines.push((blank(rect, &label, comb), join));
    }

    // Lines one under another, alike, nothing between them, nothing else on their rows but
    // the first's label: one field of several lines, the first's label, else the words above.
    lines.sort_by(|a, b| a.0.rect[1].total_cmp(&b.0.rect[1]));
    let mut used = vec![false; lines.len()];
    for i in 0..lines.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut chain = vec![i];
        // Each next line below the last of the chain, until there is none.
        let next = |chain: &[usize], used: &[bool]| {
            let last = &lines[*chain.last()?].0;
            (0..lines.len()).find(|&j| {
                let (b, join) = &lines[j];
                let between = |p: &&Piece| {
                    let y = middle(p.bbox).1;
                    across(p.bbox, b.rect) > 1.0 && y > last.rect[3] && y < b.rect[1]
                };
                !used[j]
                    && *join == Join::Any
                    && b.rank == last.rank
                    && (b.rect[0] - last.rect[0]).abs() <= 3.0
                    && (b.rect[2] - last.rect[2]).abs() <= 3.0
                    && (10.0..=36.0).contains(&(b.rect[3] - last.rect[3]))
                    && !words.iter().any(between)
            })
        };
        if lines[i].1 != Join::Not {
            while let Some(j) = next(&chain, &used) {
                used[j] = true;
                chain.push(j);
            }
        }
        let mut first = lines[i].0.clone();
        if let [_, .., end] = chain[..] {
            let last = &lines[end].0;
            let x0 = chain
                .iter()
                .map(|&k| lines[k].0.rect[0])
                .fold(f32::MAX, f32::min);
            let x1 = chain
                .iter()
                .map(|&k| lines[k].0.rect[2])
                .fold(f32::MIN, f32::max);
            first.rect = [x0, first.rect[1], x1, last.rect[3]];
            first.multiline = true;
            if first.label.is_empty() {
                first.label = label_of(&above(first.rect, &words));
            }
        }
        blanks.push(first);
    }

    // Where two overlap, the higher ranked, then the larger; none over a field there already
    // or holding words.
    blanks.sort_by(|a, b| (b.rank.cmp(&a.rank)).then(area(b.rect).total_cmp(&area(a.rect))));
    let mut kept: Vec<Blank> = Vec::new();
    for b in blanks {
        let clash = |o: [f32; 4]| {
            let ov = overlap(b.rect, o);
            ov > 0.0 && ov >= 0.3 * area(b.rect).min(area(o))
        };
        let over_field = covered.iter().any(|&c| {
            let ov = overlap(b.rect, c);
            ov > 0.0 && ov >= 0.25 * area(b.rect).min(area(c))
        });
        if over_field || kept.iter().any(|k| clash(k.rect)) || !empty(b.rect) || official(&b.label)
        {
            continue;
        }
        kept.push(b);
    }
    let placed = kept.into_iter().map(|b| {
        let r = b.rect;
        (b, r)
    });
    in_order(placed.collect(), TabOrder::Rows)
}

/// Where in box `r` (its room to write `room`) holding the words `held` a field goes: below
/// them when they are a label along its top, else beside them when they are one at its left
/// (and `beside` allows it); and whether it is below them.
fn labelled(
    r: [f32; 4],
    room: [f32; 4],
    held: &[&Piece],
    beside: bool,
) -> Option<([f32; 4], bool)> {
    let left = held.iter().map(|p| p.bbox[0]).fold(f32::MAX, f32::min);
    let right = held.iter().map(|p| p.bbox[2]).fold(f32::MIN, f32::max);
    let top = held.iter().map(|p| p.bbox[1]).fold(f32::MAX, f32::min);
    let bottom = held.iter().map(|p| p.bbox[3]).fold(f32::MIN, f32::max);
    if left > r[0] + 8.0 {
        return None;
    }
    // Along its top: the words in a block from its top, at most two lines.
    let line = held
        .iter()
        .map(|p| p.bbox[3] - p.bbox[1])
        .fold(0.0f32, f32::max);
    if top <= r[1] + 6.0 && bottom - top <= 2.6 * line {
        let below = [room[0], bottom + 1.0, room[2], room[3]];
        if below[3] - below[1] >= 8.0 {
            return Some((below, true));
        }
    }
    // At its left, on one line, the rest of the box free.
    if beside && bottom - top <= 1.4 * line && right <= r[0] + 0.65 * (r[2] - r[0]) {
        // On the label's line, in a box taller than two.
        let (y0, y1) = match room[3] - room[1] > 2.2 * line {
            true => ((top - 3.0).max(room[1]), (bottom + 3.0).min(room[3])),
            false => (room[1], room[3]),
        };
        let field = [right + 3.0, y0, room[2], y1];
        if field[2] - field[0] >= 24.0 {
            return Some((field, false));
        }
    }
    None
}

/// The headings of the empty table cell `cells[i]`: the words of the nearest cell above it in
/// its column holding any, and of the nearest left of it in its row.
fn headers<'p>(cells: &[Cell], i: usize, words: &[&'p Piece]) -> Vec<&'p Piece> {
    let held = |r: [f32; 4]| -> Vec<&'p Piece> {
        let mut h: Vec<&Piece> = (words.iter().copied())
            .filter(|p| holds(r, middle(p.bbox)))
            .collect();
        h.sort_by(|a, b| (a.bbox[1].total_cmp(&b.bbox[1])).then(a.bbox[0].total_cmp(&b.bbox[0])));
        h
    };
    let walk = |next: &dyn Fn([f32; 4]) -> Option<usize>| {
        let mut at = cells[i].r;
        for _ in 0..30 {
            let Some(n) = next(at) else {
                break;
            };
            let h = held(cells[n].r);
            if !h.is_empty() {
                return h;
            }
            at = cells[n].r;
        }
        Vec::new()
    };
    let up = |r: [f32; 4]| {
        (0..cells.len()).find(|&j| {
            let o = cells[j].r;
            (o[0] - r[0]).abs() <= 2.0
                && (o[2] - r[2]).abs() <= 2.0
                && r[1] - o[3] >= -0.5
                && r[1] - o[3] <= 4.0
        })
    };
    let back = |r: [f32; 4]| {
        (0..cells.len()).find(|&j| {
            let o = cells[j].r;
            (o[1] - r[1]).abs() <= 2.0
                && (o[3] - r[3]).abs() <= 2.0
                && r[0] - o[2] >= -0.5
                && r[0] - o[2] <= 4.0
        })
    };
    let mut out = walk(&back);
    out.extend(walk(&up));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_labels() {
        assert_eq!(name_from("Name:"), "Name");
        assert_eq!(name_from("  Prov./Terr./State "), "Prov/Terr/State");
        assert_eq!(name_from("*Apt. No.:"), "Apt No");
        assert_eq!(
            name_from("Registered retirement savings plan (RRSP) contributions"),
            "Registered retirement savings plan"
        );
        assert_eq!(name_from("Date (YYYY-MM-DD)"), "Date (YYYY-MM-DD)");
        assert_eq!(name_from(":"), "");
        assert_eq!(
            name_from("2 Social Insurance Number"),
            "Social Insurance Number"
        );
        assert_eq!(name_from("12. Total income"), "Total income");
        assert_eq!(name_from("(b) Other"), "Other");
        assert_eq!(name_from("A1 Name"), "Name");
        assert_eq!(name_from("4154"), "4154");
        assert_eq!(name_from("A Name"), "A Name");
        let long = "x".repeat(60);
        assert_eq!(name_from(&long).chars().count(), NAME_CHARS);
    }

    #[test]
    fn signature_labels() {
        assert!(signs("Signature of applicant"));
        assert!(signs("Applicant's signature"));
        assert!(signs("Signed at"));
        assert!(signs("Sign here"));
        assert!(!signs("Sign within border"));
        assert!(!signs("Assigned to"));
    }

    fn texts(p: &[Piece]) -> Vec<(&str, Bit)> {
        p.iter().map(|p| (p.text.as_str(), p.bit)).collect()
    }

    #[test]
    fn words_are_split_from_their_underscores() {
        let mut out = Vec::new();
        split(
            "Date:_______________",
            [320.0, 0.0, 438.0, 12.0],
            false,
            &mut out,
        );
        assert_eq!(
            texts(&out),
            [("Date:", Bit::Words), ("_______________", Bit::Leader)]
        );
        // Where the underscores start, by Helvetica's widths: 346.3 points.
        assert!((out[1].bbox[0] - 346.3).abs() < 1.5, "{:?}", out[1].bbox);
        out.clear();
        split("No.", [0.0, 0.0, 20.0, 10.0], false, &mut out);
        split("etc...", [0.0, 0.0, 30.0, 10.0], false, &mut out);
        split("____", [0.0, 0.0, 30.0, 10.0], false, &mut out);
        split("2024-01-01", [0.0, 0.0, 50.0, 10.0], false, &mut out);
        split("q", [0.0, 0.0, 10.0, 10.0], true, &mut out);
        split("☐", [0.0, 0.0, 10.0, 10.0], false, &mut out);
        assert_eq!(
            texts(&out),
            [
                ("No.", Bit::Words),
                ("etc", Bit::Words),
                ("...", Bit::Leader),
                ("____", Bit::Leader),
                ("2024-01-01", Bit::Words),
                ("q", Bit::Mark),
                ("☐", Bit::Mark),
            ]
        );
    }

    /// A white picture `w` by `h` at 1 pixel a point with black boxes `ink` drawn on it.
    fn picture(w: usize, h: usize, ink: &[[usize; 4]]) -> Vec<u8> {
        let mut lum = vec![255u8; w * h];
        for b in ink {
            for y in b[1]..b[3] {
                for x in b[0]..b[2] {
                    lum[y * w + x] = 0;
                }
            }
        }
        lum
    }

    #[test]
    fn nothing_on_a_blank_picture_or_a_bad_one() {
        assert!(find(&picture(50, 50, &[]), 50, 50, 1.0, &[], &[], false, None).is_empty());
        assert!(find(&[0; 10], 50, 50, 1.0, &[], &[], false, None).is_empty());
        assert!(find(&[], 0, 0, 1.0, &[], &[], true, None).is_empty());
        assert!(find(&picture(5, 5, &[]), 5, 5, f32::NAN, &[], &[], false, None).is_empty());
        // Black all over: no paper, nothing drawn on it.
        assert!(find(&[0; 2500], 50, 50, 1.0, &[], &[], true, None).is_empty());
    }

    #[test]
    fn a_line_on_its_own_is_a_blank() {
        let lum = picture(200, 100, &[[20, 60, 120, 61]]);
        let found = find(&lum, 200, 100, 1.0, &[], &[], false, None);
        assert_eq!(found.len(), 1, "{found:?}");
        let r = found[0].rect;
        assert!(
            (r[0] - 20.0).abs() < 0.5 && (r[2] - 120.0).abs() < 0.5,
            "{r:?}"
        );
        assert!((r[3] - 60.0).abs() < 0.5 && r[3] - r[1] >= 15.0, "{r:?}");
    }

    #[test]
    fn a_field_there_already_is_left_alone() {
        let lum = picture(200, 100, &[[20, 60, 120, 61]]);
        let covered = [[20.0, 50.0, 120.0, 60.0]];
        let found = find(&lum, 200, 100, 1.0, &[], &covered, false, None);
        assert!(found.is_empty(), "{found:?}");
    }

    /// On a scan, a bold heading's letters running together leave a long thin run of ink along
    /// their tops in its box: the word's, not a line to write on above it (failed: fields above
    /// a heading's words); a rule passing through the box still is one. Printed by a computer,
    /// the letters stand apart, and a long run in a word's box is a line passing it.
    #[test]
    fn a_scanned_words_letters_run_together_are_not_a_line() {
        let word = Piece {
            text: "Ministry".into(),
            bbox: [40.0, 58.0, 80.0, 70.0],
            bit: Bit::Words,
        };
        let words = [word];
        let tops = picture(200, 100, &[[44, 59, 76, 60]]);
        let found = find(&tops, 200, 100, 1.0, &words, &[], true, None);
        assert!(found.is_empty(), "{found:?}");
        let found = find(&tops, 200, 100, 1.0, &words, &[], false, None);
        assert_eq!(found.len(), 1, "{found:?}");
        let rule = picture(200, 100, &[[20, 60, 120, 61]]);
        let found = find(&rule, 200, 100, 1.0, &words, &[], true, None);
        assert_eq!(found.len(), 1, "{found:?}");
        let r = found[0].rect;
        assert!(
            (r[0] - 20.0).abs() < 0.5 && (r[2] - 120.0).abs() < 0.5,
            "{r:?}"
        );
    }

    /// A tick box scanned, its border thickened by the blur either side, gets the checkbox the
    /// same box printed by a computer gets (failed: half a point smaller each way).
    #[test]
    fn a_scanned_tick_box_is_as_large_as_printed() {
        // 2 pixels a point: a 10-point box, its border half a point; scanned, a point.
        let clean = [
            [40, 40, 60, 41],
            [40, 59, 60, 60],
            [40, 40, 41, 60],
            [59, 40, 60, 60],
        ];
        let blurred = [
            [39, 39, 61, 42],
            [39, 58, 61, 61],
            [39, 39, 42, 61],
            [58, 39, 61, 61],
        ];
        let (clean, blurred) = (picture(200, 100, &clean), picture(200, 100, &blurred));
        let printed = find(&clean, 200, 100, 2.0, &[], &[], false, None);
        let scanned = find(&blurred, 200, 100, 2.0, &[], &[], true, None);
        assert!(printed.len() == 1 && printed[0].tick, "{printed:?}");
        assert!(scanned.len() == 1 && scanned[0].tick, "{scanned:?}");
        let (a, b) = (printed[0].rect, scanned[0].rect);
        let alike = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.1);
        assert!(alike, "{a:?} {b:?}");
    }

    /// A rule a scan left a hair off level, a row lower halfway along, is one line: in pieces,
    /// a box's side split in two and an upright line was put where they parted (#234).
    #[test]
    fn a_line_stepping_a_row_is_one_blank() {
        let lum = picture(200, 100, &[[20, 60, 70, 61], [70, 61, 120, 62]]);
        let found = find(&lum, 200, 100, 1.0, &[], &[], true, None);
        assert_eq!(found.len(), 1, "{found:?}");
        let r = found[0].rect;
        assert!(
            (r[0] - 20.0).abs() < 0.5 && (r[2] - 120.0).abs() < 0.5,
            "{r:?}"
        );
    }

    /// A thin line a little sloped, stepping down a row every 40 points, as a scan tilted too
    /// little to straighten or warped by a fax's feed has it: a line to write on, thin all
    /// along though its ends are 4 points apart in height (failed: none, as a rule too thick,
    /// on a fax with 30 such lines). A chart's line, rising a row every 4 points, is not one
    /// (failed so: fields along a graph).
    #[test]
    fn a_long_line_a_little_sloped_is_thin() {
        let step = |k: usize| [20 + 40 * k, 60 + k, 60 + 40 * k, 61 + k];
        let lum = picture(200, 100, &(0..4).map(step).collect::<Vec<_>>());
        let found = find(&lum, 200, 100, 1.0, &[], &[], true, None);
        assert_eq!(found.len(), 1, "{found:?}");
        let r = found[0].rect;
        assert!(
            (r[0] - 20.0).abs() < 0.5 && (r[2] - 180.0).abs() < 0.5,
            "{r:?}"
        );
        let rise = |k: usize| [20 + 4 * k, 30 + k, 24 + 4 * k, 31 + k];
        let chart = picture(200, 100, &(0..25).map(rise).collect::<Vec<_>>());
        let found = find(&chart, 200, 100, 1.0, &[], &[], false, None);
        assert!(found.is_empty(), "{found:?}");
    }

    /// A box drawn in hairlines, scanned in black and white a little tilted: its rules break
    /// where they step from one row of dots to the next, every 20 points. It is still one box,
    /// a field to fill in (failed: no field, and tick boxes found in the pieces about it)
    /// (#234). Level, or in grey, a scan's rules don't break: gaps there are drawn.
    #[test]
    fn a_box_scanned_with_its_rules_broken_is_one_field() {
        // Pieces 16 points long, 4 apart, along the top and the foot; the sides whole.
        let broken = |y: usize| (0..5).map(move |k| [20 + 20 * k, y, 36 + 20 * k, y + 1]);
        let mut ink: Vec<[usize; 4]> = broken(40).chain(broken(60)).collect();
        ink.extend([[20, 40, 21, 61], [115, 40, 116, 61]]);
        let lum = picture(200, 100, &ink);
        let found = find(&lum, 200, 100, 1.0, &[], &[], true, Some(20.0));
        assert_eq!(found.len(), 1, "{found:?}");
        let r = found[0].rect;
        assert!(!found[0].tick, "{found:?}");
        assert!(
            (r[0] - 21.0).abs() < 1.5 && (r[2] - 115.0).abs() < 1.5,
            "{r:?}"
        );
        let (top, foot) = (r[1] - 41.0, r[3] - 60.0);
        assert!(top.abs() < 1.5 && foot.abs() < 1.5, "{r:?}");
        let level = find(&lum, 200, 100, 1.0, &[], &[], true, None);
        let narrow = level.iter().all(|f| f.rect[2] - f.rect[0] < 90.0);
        assert!(narrow, "{level:?}");
    }

    /// Two lines to write on in a row with a slash between, as a date's are, stay two on a
    /// scan: a line's pieces are joined only across a gap with nothing written in it.
    #[test]
    fn lines_a_word_parts_stay_apart_on_a_scan() {
        let lum = picture(200, 100, &[[20, 60, 60, 61], [66, 60, 106, 61]]);
        let slash = Piece {
            text: "/".into(),
            bbox: [62.0, 50.0, 64.0, 62.0],
            bit: Bit::Words,
        };
        let found = find(&lum, 200, 100, 1.0, &[slash], &[], true, Some(40.0));
        assert_eq!(found.len(), 2, "{found:?}");
        let found = find(&lum, 200, 100, 1.0, &[], &[], true, Some(40.0));
        assert_eq!(found.len(), 1, "{found:?}");
    }

    /// A signature's line and a date's side by side, 7 points apart, stay two on a scan in
    /// black and white: a line broken by a tilt breaks every so far, and they are longer
    /// (failed: one field over both, on the measure's forms).
    #[test]
    fn lines_longer_than_a_tilts_steps_stay_apart() {
        let lum = picture(300, 100, &[[20, 60, 120, 61], [127, 60, 187, 61]]);
        let found = find(&lum, 300, 100, 1.0, &[], &[], true, Some(23.0));
        assert_eq!(found.len(), 2, "{found:?}");
    }
}
