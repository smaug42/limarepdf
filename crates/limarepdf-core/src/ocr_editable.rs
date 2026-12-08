//! Recognised text made editable (#229): each recognised line whose print matches a font
//! closely is written as ordinary text in that font, at its size and in its colour, where it
//! is printed, and its print is taken out of the scan under it. The rest stays recognised,
//! its print kept.
//!
//! The page is drawn as recognition draws it. A line's print is found under its words: the
//! pieces of ink, black after [`binarise`], whose middles are in a word's box, its letters,
//! with the marks near them, as an i's dot or a stop; a stray mark or speck is left. It is
//! matched against Liberation's twelve faces, as the standard fonts, and the families
//! LimarePDF can write nearest the page's print in proportion (`ocr_fonts.rs`, #349), each
//! word's glyphs set at the size its print is wide and filled into pixels ([`fill`]) over it;
//! the face sharing the most ink wins, a standard font where it matches about as well. Its
//! print is then filled with the paper round it, in the picture's own samples.

use crate::embed::{box_refusal, named, unwritten_script, Face};
use crate::fonts::winansi_byte;
use crate::glyph_ink::{fill, Edges};
use crate::installed_fonts::Language;
use crate::layout::{cjk, cjk_language, Pen, SetIn, Setter};
use crate::matrix::{self as mx, M};
use crate::objects::{ordered_words, Obj, ObjectKind, Parsed, Reading, TextData};
use crate::ocr::{
    layer_writes, light_on_dark, line_box, luma, ordered_areas, slope, within, MAX_SIDE, OCR_DPI,
};
use crate::ocr_fonts::{cjk_candidates, cjk_fonts, profiles, shortlist, CjkFonts, Profiles};
use crate::overlay::FONT_PREFIX;
use crate::pictures::drawn_alone;
use crate::redact_img::{decode_scan, encode_scan, Samples};
use crate::scan::{binarise, estimate_skew, tilt, warp, worth_turning, Img, Resample};
use crate::{render, Family, FontChoice, Ocr, OcrResult, Pdf, Result, Tilt};
use anyhow::bail;
use hayro::hayro_syntax::Pdf as HPdf;
use image::{GrayImage, Luma};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use rayon::prelude::*;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

/// How closely a line's print must match the face it is written in: the share of ink the two
/// have in common (the Dice coefficient), over its words, weighted by their ink.
const CLOSE: f32 = 0.6;
/// How many times more ink a face may draw than a line's print, or less, and be its face. Over
/// print in another font a bolder face, filling out its strokes, can match it best, drawing
/// half as much ink again.
const INK: f32 = 1.25;
/// How much better another face may match a line than the face most of the page's lines are
/// written in, the line written in that one all the same: one face for a page's text, where
/// its print allows. And than a standard font, the line written in that: nothing embedded.
const COMMON: f32 = 0.03;
/// How closely a word's print must match another face of its line's family for the word to be
/// written in that one ([`Page::word_faces`]): a bold label's print matches the bold face over
/// 0.9, a word in the line's own weight the other faces mostly under 0.8.
const WORD: f32 = 0.8;
/// What a change of face costs within a line ([`faces_along`]), in how closely its words'
/// print matches their faces: a word or run of words at either end of a line is written in
/// another face where its print matches that one by this much better in all, one in the middle
/// by twice as much. Print in one face, a word here and there matches another better. Every
/// word matching another face closely and better in all, the line is written in that one: its
/// face as a whole matched less well than word by word, as print in a font not on the computer.
const CHANGE: f32 = 0.1;
/// The fewest characters a run of words written in another face than their line's may have
/// ([`faces_along`]): fewer, a figure or a short word, are too little print to tell faces
/// apart, and alone in another face they would look picked out.
const FEWEST: usize = 3;
/// How far apart lines in one face may be in size, as a share, and be written at one size: a
/// paragraph's lines.
const SAME_SIZE: f32 = 0.04;
/// How far a size may be from a half point, as a share, and be written at it.
const HALF_POINT: f32 = 0.03;
/// Most the greys of the paper round a word may spread, from its lightest tenth to its darkest
/// tenth, for its print to be filled with them.
const PLAIN: u8 = 40;
/// The lightest grey of a tint whose edge the page's black and white ([`binarise`]) takes for
/// ink within its window: from about 155 a window half on paper and half on it makes it
/// black, 10 points into a band of 50% grey (128) on a page at 300 dpi (#351). A line on so
/// dark a tint has its ink found against its own background ([`Sheet::own_ink`]).
const DARK_TINT: u8 = 175;
/// Least a line's print must be darker than its background, in greys out of 255, to be found
/// against it ([`Sheet::own_ink`]).
const CONTRAST: u8 = 48;
/// Narrowest a word is written, in percent of its width (`Tz`), to end before the next one.
const NARROWEST: f32 = 85.0;
/// Most pixels of a line's print sampled to tell whether it is in the picture under it.
const SAMPLED: usize = 2000;
/// Most places of the paper round a line kept to find its colour in the picture.
const PAPER_PLACES: usize = 4096;
/// Furthest apart, in ems, the pieces of a row may be and be joined into one line.
const JOIN_GAP: f32 = 2.0;
/// Widest a gap between a row's pieces may be, in spaces of its face (and a fifth of an em for
/// its letters' sides), to be one words leave: a space, and a full stop or comma recognition
/// left out in it.
const WORDS_GAP: f32 = 2.0;
/// Furthest apart the colours of a row's pieces may be, in each component out of 255, and be
/// joined into one line.
const SAME_COLOUR: f32 = 40.0;
/// How closely a line of Chinese, Japanese or Korean print must match the face it is written
/// in ([`CLOSE`]): a face of its own design, Ming or gothic, matches clean print from about
/// this, and one of another, a bold Ming face gothic print say, up to a little more.
const CJK_CLOSE: f32 = 0.7;
/// Most families of Chinese, Japanese and Korean faces a page's print of them is matched
/// against: those nearest its longest lines' ([`LONGEST`]).
const CJK_SHORTLIST: usize = 3;
/// How many of a page's longest lines of Chinese, Japanese or Korean choose the families its
/// other lines are matched against ([`CJK_SHORTLIST`]).
const LONGEST: usize = 3;

const NOT_FOUND: &str = "its print wasn't found under its recognised text";
const UNMATCHED: &str = "its print doesn't match a font closely enough";
const OUTSIDE: &str = "its print isn't in a picture LimarePDF can change";
const NOT_PLAIN: &str = "its print isn't on plain paper";
const NOT_IN_PICTURE: &str = "its print isn't in the picture under it";

const fn face(family: Family, bold: bool, italic: bool) -> FontChoice {
    FontChoice {
        family,
        bold,
        italic,
    }
}

/// The faces a line's print is matched against first: Liberation's, as the standard fonts they
/// stand for, each family's regular face first.
const FACES: [FontChoice; 12] = [
    face(Family::Helvetica, false, false),
    face(Family::Helvetica, true, false),
    face(Family::Helvetica, false, true),
    face(Family::Helvetica, true, true),
    face(Family::Times, false, false),
    face(Family::Times, true, false),
    face(Family::Times, false, true),
    face(Family::Times, true, true),
    face(Family::Courier, false, false),
    face(Family::Courier, true, false),
    face(Family::Courier, false, true),
    face(Family::Courier, true, true),
];

/// The fonts recognised text made editable may be written in ([`Pdf::ocr_to_text`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditableFonts {
    /// The standard fonts, and the families LimarePDF can write, installed or its own, whose
    /// print a line's is: embedded, as fonts the standard ones aren't are.
    #[default]
    Any,
    /// The standard fonts only, nothing embedded: print in another typeface is written in the
    /// nearest, or left recognised.
    Standard,
}

/// A recognised line, found again by its text and where it starts.
type Key = (String, (u32, u32));

fn key(t: &TextData) -> Key {
    let (x, y) = t.origin;
    (t.text.trim().to_string(), (x.to_bits(), y.to_bits()))
}

/// What a page's recognised text is, before its print is looked at.
struct Plan {
    p: usize,
    id: ObjectId,
    to_shown: M,
    lines: Vec<Line>,
    /// The pictures the page draws, in the order drawn.
    drawn: Vec<Drawn>,
    /// The page's colour spaces, which its pictures name.
    spaces: Dictionary,
    /// The text of the lines that may be written, for setting it: of those in Chinese,
    /// Japanese or Korean ([`Line::cjk`]), and of the others.
    cjk: String,
    text: String,
    tilting: Tilting,
}

/// How a page stood to be straightened before its text is made editable.
enum Tilting {
    /// It is level.
    Level,
    /// It was straightened.
    Turned(Turn),
    /// It isn't a scan LimarePDF can straighten, for the reason given: a tilt is told with it.
    Cannot(String),
}

/// A tilted scan straightened ([`measured`]): by how much ([`Tilt`]'s degrees), its picture,
/// and the turn, in the picture's pixels (`pixels`: from a point of the picture straightened to
/// the one of it as it was that it is worked out from) and in displayed-page points (`shown`:
/// from where a point was to where it is), y down.
struct Turn {
    degrees: f32,
    pic: ObjectId,
    pixels: M,
    shown: M,
}

/// A scan to straighten, before it is measured ([`Pdf::straightenable`]): its picture, the
/// page's colour spaces, which it may name, from its pixels to displayed-page points (y down),
/// its size in pixels, and the share of them it is measured at.
struct Scan {
    pic: ObjectId,
    spaces: Dictionary,
    to_shown: M,
    size: (u32, u32),
    scale: f32,
}

/// A recognised line: its text, its words with their boxes in displayed-page points, left to
/// right, whether it has Chinese, Japanese or Korean characters, why it can't be written,
/// when it can't, how many of its words are marked uncertain ([`crate::uncertain`]), and
/// whether it is asked to be written: one outside the box asked isn't ([`Pdf::ocr_areas_to_text`]).
struct Line {
    text: String,
    key: Key,
    words: Vec<(String, [f32; 4])>,
    cjk: bool,
    why: Option<String>,
    uncertain: usize,
    asked: bool,
}

/// A picture the page draws: its box in displayed-page points, and the picture, or why its
/// print can't be taken out.
struct Drawn {
    bbox: [f32; 4],
    pic: std::result::Result<Pic, String>,
}

/// A picture: its name in the page's resources, its object and how it is drawn.
struct Pic {
    name: Vec<u8>,
    id: ObjectId,
    ctm: M,
}

/// A page made editable, not yet put: the lines written, those left with why (by their place
/// in [`Plan::lines`]), each picture written again (its name, its object and the new one), and
/// how it was tilted.
struct Done {
    written: Vec<Written>,
    left: Vec<(usize, String)>,
    pictures: Vec<(Vec<u8>, ObjectId, Stream)>,
    tilt: Option<Tilt>,
}

/// A line written: which recognised lines it is (one, or a row's pieces, left to right), its
/// face, size and colour (an operator), its baseline from the page's top, in points, and its
/// words (or characters, [`WordInk`]).
struct Written {
    lines: Vec<usize>,
    face: FontChoice,
    size: f32,
    colour: String,
    baseline: f32,
    words: Vec<Word>,
}

/// A word of a line written ([`Written::words`]), with the space after it when it has one: its
/// face, the line's or another of its family's ([`Page::word_faces`]), where it starts, in
/// points, how wide it is written, in percent, and the move after it to where the next starts,
/// in thousandths of an em.
struct Word {
    text: String,
    face: FontChoice,
    x: f32,
    tz: f32,
    then: f32,
}

impl Pdf {
    /// The recognised text of pages (0-based) made ordinary text that can be edited, as one
    /// step to undo: a page without recognised text is read first ([`Pdf::ocr_pages`]). A
    /// line whose print matches one of `fonts`' faces closely is written in it, at the print's
    /// size and in its colour, where it was printed, and its print is taken out of the picture
    /// under it, filled with the paper round it; a picture another page draws too is kept for
    /// that page. A line left recognised is given with why: its print isn't on plain paper,
    /// say, or matches no face. One result a page, in the order asked.
    pub fn ocr_to_text(
        &mut self,
        pages: &[usize],
        ocr: &Ocr,
        fonts: EditableFonts,
    ) -> Result<Vec<(usize, OcrResult)>> {
        let count = self.page_ids().len();
        if let Some(&bad) = pages.iter().find(|&&p| p >= count) {
            bail!("no page {}", bad + 1);
        }
        let mut once = HashSet::new();
        let asked: Vec<(usize, Option<[f32; 4]>)> = (pages.iter().copied())
            .filter(|&p| once.insert(p))
            .map(|p| (p, None))
            .collect();
        self.atomically(|pdf| pdf.make_editable(&asked, ocr, fonts))
    }

    /// The recognised lines inside boxes drawn on pages made ordinary text that can be edited,
    /// as [`Pdf::ocr_to_text`] makes a page's, as one step to undo: each (page, 0-based; box,
    /// in displayed-page points: left, top, right, bottom, y down), the box as
    /// [`Pdf::ocr_areas`] reads it (#369). A box with no recognised line inside it, as near its
    /// edge as a quarter of the line's height, is read first ([`Pdf::ocr_areas`]). Only the
    /// lines inside it are written, and their print taken out of the picture under them; the
    /// page's own text, its lines outside the box and the pictures under none of those are
    /// left. A box isn't straightened, as it isn't read turned. Boxes on one page are made
    /// editable in turn, a line two share by the first. One result a box, in the order asked.
    pub fn ocr_areas_to_text(
        &mut self,
        areas: &[(usize, [f32; 4])],
        ocr: &Ocr,
        fonts: EditableFonts,
    ) -> Result<Vec<(usize, OcrResult)>> {
        let count = self.page_ids().len();
        if let Some(&(bad, _)) = areas.iter().find(|(p, _)| *p >= count) {
            bail!("no page {}", bad + 1);
        }
        let areas = ordered_areas(areas)?;
        // Each round takes each page's next box, by its place in `areas`.
        let mut rounds: Vec<Vec<usize>> = Vec::new();
        let mut taken: HashMap<usize, usize> = HashMap::new();
        for (i, &(p, _)) in areas.iter().enumerate() {
            let k = taken.entry(p).or_default();
            if *k == rounds.len() {
                rounds.push(Vec::new());
            }
            rounds[*k].push(i);
            *k += 1;
        }
        self.atomically(|pdf| {
            let mut out: Vec<Option<OcrResult>> = vec![None; areas.len()];
            for round in rounds {
                let asked: Vec<_> = (round.iter())
                    .map(|&i| (areas[i].0, Some(areas[i].1)))
                    .collect();
                let mut done: HashMap<usize, OcrResult> =
                    pdf.make_editable(&asked, ocr, fonts)?.into_iter().collect();
                for i in round {
                    out[i] = done.remove(&areas[i].0);
                }
            }
            let gone = || OcrResult::Skipped("its text wasn't made editable".into());
            Ok((areas.iter().zip(out))
                .map(|(&(p, _), r)| (p, r.unwrap_or_else(gone)))
                .collect())
        })
    }

    /// What is `asked` made editable: (page, 0-based, each once; a box on it, or the whole
    /// page), as [`Pdf::ocr_to_text`] or [`Pdf::ocr_areas_to_text`].
    fn make_editable(
        &mut self,
        asked: &[(usize, Option<[f32; 4]>)],
        ocr: &Ocr,
        fonts: EditableFonts,
    ) -> Result<Vec<(usize, OcrResult)>> {
        let ids = self.page_ids();
        let mut out: HashMap<usize, OcrResult> = HashMap::new();
        // A page with no recognised text, or a box with no recognised line inside it, is read
        // first.
        let read = |pdf: &Pdf, (p, area): (usize, Option<[f32; 4]>)| {
            let Ok(parsed) = pdf.parse_page_of(ids[p]) else {
                return false;
            };
            let to_vis = pdf.to_shown(ids[p]).ok();
            let inside = |t: &TextData| match area {
                None => true,
                Some(a) => (to_vis.and_then(|m| line_box(t, m))).is_some_and(|b| within(b, a)),
            };
            let any = parsed.text_lines().any(|t| t.recognised() && inside(t));
            any
        };
        let unread: Vec<_> = (asked.iter().copied())
            .filter(|&a| !read(self, a))
            .collect();
        let pages: Vec<usize> = (unread.iter())
            .filter(|a| a.1.is_none())
            .map(|a| a.0)
            .collect();
        let areas: Vec<(usize, [f32; 4])> = (unread.iter())
            .filter_map(|&(p, a)| Some((p, a?)))
            .collect();
        let mut first = Vec::new();
        if !pages.is_empty() {
            first.extend(self.ocr_pages(&pages, ocr)?);
        }
        if !areas.is_empty() {
            first.extend(self.ocr_areas(&areas, ocr)?);
        }
        for (p, r) in first {
            if !matches!(r, OcrResult::Added { .. }) {
                out.insert(p, r);
            }
        }
        let mut plans = Vec::new();
        let left: Vec<(usize, Option<[f32; 4]>)> = (asked.iter().copied())
            .filter(|(p, _)| !out.contains_key(p))
            .collect();

        // Each tilted scan straightened first, as Optimise straightens one, its recognised text
        // moved with its print: its lines are then found and written level. Measured on the
        // pictures alone, at once; the pictures are turned as their pages are made editable. A
        // box isn't straightened, as it isn't read turned.
        let scans: Vec<_> = (left.iter())
            .map(|&(p, area)| match area {
                Some(_) => (p, Ok(None)),
                None => (p, self.straightenable(ids[p])),
            })
            .collect();
        let doc = &self.doc;
        let measure = |scan: Option<Scan>| scan.map_or(Ok(None), |s| measured(doc, &s));
        let measures: Vec<_> = (scans.into_par_iter())
            .map(|(p, scan)| (p, scan.and_then(measure)))
            .collect();
        // Each page straightened as it was before, to put back when it is left after all.
        let mut was: HashMap<usize, Dictionary> = HashMap::new();
        let mut tilting: HashMap<usize, Tilting> = HashMap::new();
        for (p, measure) in measures {
            let t = match measure {
                Ok(None) => Tilting::Level,
                Err(why) => Tilting::Cannot(why),
                Ok(Some(turn)) => {
                    let before = self.doc.get_dictionary(ids[p])?.clone();
                    match self.move_recognised(p, ids[p], &turn) {
                        Ok(()) => {
                            was.insert(p, before);
                            Tilting::Turned(turn)
                        }
                        Err(why) => Tilting::Cannot(why),
                    }
                }
            };
            tilting.insert(p, t);
        }

        let lang = self.language();
        for (p, area) in left {
            match self.editable_plan(p, ids[p], area, fonts, lang.as_deref()) {
                Ok(mut plan) => {
                    plan.tilting = tilting.remove(&p).unwrap_or(Tilting::Level);
                    plans.push(plan);
                }
                Err(why) => {
                    self.put_back(ids[p], was.remove(&p))?;
                    out.insert(p, OcrResult::Skipped(why));
                }
            }
        }
        let hp = render::load(self.drawing_snapshot()?, None)?;
        let doc = &self.doc;
        // Profiled here, not on the pages' threads: the first time takes every core.
        let others = (fonts == EditableFonts::Any && !plans.is_empty()).then(|| profiles(&FACES));
        let cjk = (plans.iter().any(|p| !p.cjk.is_empty())).then(cjk_fonts);
        let done: Vec<std::result::Result<Done, String>> = (plans.par_iter())
            .map(|plan| {
                let fonts = (others.as_deref(), cjk.as_deref());
                convert_page(doc, &hp, plan, lang.as_deref(), fonts)
            })
            .collect();

        // The recognised lines written taken off and the pictures pointed at, page by page.
        let mut kept: Vec<(&Plan, Done)> = Vec::new();
        let mut old = Vec::new();
        for (plan, done) in plans.iter().zip(done) {
            let mut done = match done {
                Ok(d) => d,
                Err(why) => {
                    self.put_back(plan.id, was.remove(&plan.p))?;
                    out.insert(plan.p, OcrResult::Skipped(why));
                    continue;
                }
            };
            if !done.written.is_empty() {
                let keys: HashSet<&Key> = (done.written.iter())
                    .flat_map(|w| w.lines.iter().map(|&l| &plan.lines[l].key))
                    .collect();
                let why = match self.stripped(plan.id, &|t: &TextData| keys.contains(&key(t))) {
                    Ok(Some(s)) => {
                        self.put_stripped(plan.id, s)?;
                        None
                    }
                    Ok(None) => Some("its recognised text wasn't found again".to_string()),
                    Err(why) => Some(why),
                };
                if let Some(why) = why {
                    self.put_back(plan.id, was.remove(&plan.p))?;
                    out.insert(plan.p, OcrResult::Skipped(why));
                    continue;
                }
            }
            // A picture straightened is written again whether or not any line is.
            for (name, was, s) in std::mem::take(&mut done.pictures) {
                let to = self.doc.add_object(Object::Stream(s));
                self.point_image(plan.p, plan.id, &name, to)?;
                old.push(was);
            }
            if done.written.is_empty() {
                out.insert(plan.p, outcome(plan, &[], done.left, done.tilt));
                continue;
            }
            kept.push((plan, done));
        }

        // One pen a face for every page's words: each word, with the space after it but the
        // line's last, written where its print starts, in its own face.
        let mut faces: Vec<FontChoice> = Vec::new();
        let mut words: Vec<Vec<String>> = Vec::new();
        for (_, done) in &kept {
            for word in done.written.iter().flat_map(|w| &w.words) {
                let f = match faces.iter().position(|&f| f == word.face) {
                    Some(f) => f,
                    None => {
                        faces.push(word.face);
                        words.push(Vec::new());
                        faces.len() - 1
                    }
                };
                words[f].push(word.text.clone());
            }
        }
        let mut pens: Vec<Pen> = Vec::with_capacity(faces.len());
        for (f, words) in faces.iter().zip(&words) {
            let setter = self.setter(*f, &words.concat());
            let lines: Vec<&str> = words.iter().map(String::as_str).collect();
            pens.push(self.pen_with(&setter, &lines)?);
        }
        let pen_of = |f: FontChoice| (faces.iter().position(|&g| g == f)).unwrap_or_default();
        let mut next = vec![0; faces.len()];
        for (plan, done) in &kept {
            let (m, _, vh) = self.visual_matrix(plan.id);
            let mut names: HashMap<usize, Vec<String>> = HashMap::new();
            for word in done.written.iter().flat_map(|w| &w.words) {
                let f = pen_of(word.face);
                if let Entry::Vacant(e) = names.entry(f) {
                    e.insert(self.font_names(plan.id, FONT_PREFIX, pens[f].fonts())?);
                }
            }
            let mut s = format!(
                "q\n{:.5} {:.5} {:.5} {:.5} {:.3} {:.3} cm\n",
                m[0], m[1], m[2], m[3], m[4], m[5]
            );
            for w in &done.written {
                // The font set for the word before, the first word's set with the colour.
                let mut set = None;
                for word in &w.words {
                    let f = pen_of(word.face);
                    let (pen, Some(names)) = (&pens[f], names.get(&f)) else {
                        continue;
                    };
                    match set {
                        None => {
                            let (colour, name) = (&w.colour, &names[0]);
                            let _ = writeln!(s, "BT 0 Tr {colour} /{name} {:.2} Tf", w.size);
                        }
                        Some(was) if was != f => {
                            let _ = writeln!(s, "/{} {:.2} Tf", names[0], w.size);
                        }
                        Some(_) => {}
                    }
                    set = Some(f);
                    let shows = pen.content_then(next[f], w.size, names, word.then);
                    next[f] += 1;
                    let y = vh - w.baseline;
                    let _ = writeln!(
                        s,
                        "{:.1} Tz 1 0 0 1 {:.2} {y:.2} Tm {}",
                        word.tz,
                        word.x,
                        shows.trim_end()
                    );
                }
                if set.is_some() {
                    s.push_str("ET\n");
                }
            }
            s.push_str("Q\n");
            self.wrap_contents(plan.id, None, Some(s.into_bytes()))?;
            let (left, tilt) = (done.left.clone(), done.tilt.clone());
            out.insert(plan.p, outcome(plan, &done.written, left, tilt));
        }

        // A picture nothing draws now goes; one another page draws stays there.
        let live: HashSet<ObjectId> = self.doc.traverse_objects(|_| {}).into_iter().collect();
        for was in old {
            if !live.contains(&was) {
                self.doc.objects.remove(&was);
            }
        }
        Ok((asked.iter())
            .filter_map(|&(p, _)| Some((p, out.remove(&p)?)))
            .collect())
    }

    /// What page `p`, the object `id`, has to make editable in `fonts`: its recognised lines,
    /// each with why it can't be written when it can't, those inside `area` (displayed-page
    /// points) asked, or all of them, and the pictures it draws. Why not, when it has no
    /// recognised text, or none in `area`. `lang` is the document's language.
    fn editable_plan(
        &self,
        p: usize,
        id: ObjectId,
        area: Option<[f32; 4]>,
        fonts: EditableFonts,
        lang: Option<&str>,
    ) -> std::result::Result<Plan, String> {
        let parsed = (self.parse_page_of(id)).map_err(|e| format!("cannot read the page: {e}"))?;
        let to_shown = self.to_shown(id)?;
        let recognised: Vec<&TextData> = (parsed.text_lines())
            .filter(|t| t.recognised() && !t.text.trim().is_empty())
            .collect();
        if recognised.is_empty() {
            return Err("the page has no recognised text".into());
        }
        // The page's other lines stay in the plan: a gutter between a row's pieces is told by
        // them ([`Page::joined`]).
        let asked: Vec<bool> = (recognised.iter())
            .map(|t| area.is_none_or(|a| line_box(t, to_shown).is_some_and(|b| within(b, a))))
            .collect();
        if !asked.contains(&true) {
            return Err("the area has no recognised text".into());
        }
        let marks = crate::uncertain::stretches(&parsed.ops);
        let mut words: Vec<Vec<(String, [f32; 4])>> = vec![Vec::new(); recognised.len()];
        for (w, li, _) in ordered_words(&recognised, to_shown, Reading::Drawn) {
            if !w.text.trim().is_empty() {
                words[li].push((w.text, w.bbox));
            }
        }
        let mut lines = Vec::with_capacity(recognised.len());
        let (mut cjk_text, mut text) = (String::new(), String::new());
        for ((t, mut words), asked) in recognised.iter().zip(words).zip(asked) {
            words.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
            let why = refusal(t, &words, to_shown, fonts, lang, &layer_writes);
            let is_cjk = t.text.chars().any(cjk);
            if why.is_none() && asked {
                let to = if is_cjk { &mut cjk_text } else { &mut text };
                to.push_str(t.text.trim());
                to.push(' ');
            }
            lines.push(Line {
                text: t.text.trim().to_string(),
                key: key(t),
                words,
                cjk: is_cjk,
                why,
                uncertain: crate::uncertain::marked(&marks, t).len(),
                asked,
            });
        }
        let res = self.resolved_dict(self.inherited(id, b"Resources").as_ref());
        let xobjects = self.resolved_dict(res.get(b"XObject").ok());
        let mut drawn: Vec<Drawn> = (parsed.objs.iter())
            .filter(|o| o.kind == ObjectKind::Image)
            .map(|o| Drawn {
                bbox: mx::transform_rect(to_shown, o.bbox),
                pic: self.picture(&parsed, o, &xobjects),
            })
            .collect();
        let mut times: HashMap<ObjectId, usize> = HashMap::new();
        for d in &drawn {
            if let Ok(pic) = &d.pic {
                *times.entry(pic.id).or_default() += 1;
            }
        }
        for d in &mut drawn {
            if d.pic.as_ref().is_ok_and(|pic| times[&pic.id] > 1) {
                d.pic = Err("the page draws it more than once".into());
            }
        }
        Ok(Plan {
            p,
            id,
            to_shown,
            lines,
            drawn,
            spaces: self.resolved_dict(res.get(b"ColorSpace").ok()),
            cjk: cjk_text,
            text,
            tilting: Tilting::Level,
        })
    }

    /// The scan of the page with object `id` to straighten before its text is made editable,
    /// one Optimise would straighten ([`Pdf::scan_target`]) and LimarePDF can write again; not
    /// yet measured. `None` when the page has no recognised text; why not when it can't be
    /// straightened: its recognised text is in a group, the page has text of its own, or it
    /// isn't one such picture covering the page.
    fn straightenable(&self, id: ObjectId) -> std::result::Result<Option<Scan>, String> {
        let parsed = (self.parse_page_of(id)).map_err(|e| format!("cannot read the page: {e}"))?;
        if !parsed.text_lines().any(|t| t.recognised()) {
            return Ok(None);
        }
        if parsed.form_text.iter().any(|t| t.recognised()) {
            return Err("its recognised text is in a group".into());
        }
        if parsed.text_lines().any(|t| !t.recognised()) {
            return Err("the page has text of its own".into());
        }
        let target = self.scan_target(id)?;
        let img = (parsed.objs.iter())
            .find(|o| o.kind == ObjectKind::Image)
            .ok_or("cannot find the image")?;
        let res = self.resolved_dict(self.inherited(id, b"Resources").as_ref());
        let xobjects = self.resolved_dict(res.get(b"XObject").ok());
        (self.picture(&parsed, img, &xobjects))
            .map_err(|why| format!("its picture can't be changed: {why}"))?;
        let s = (self.doc.get_object(target.id))
            .and_then(Object::as_stream)
            .map_err(|_| "its picture can't be read")?;
        let side = |k: &[u8]| s.dict.get(k).ok()?.as_i64().ok().filter(|&v| v > 0);
        let (Some(w), Some(h)) = (side(b"Width"), side(b"Height")) else {
            return Err("its picture has no size".into());
        };
        let unit = [1.0 / w as f32, 0.0, 0.0, -1.0 / h as f32, 0.0, 1.0];
        Ok(Some(Scan {
            pic: target.id,
            spaces: target.spaces,
            to_shown: mx::mul(mx::mul(unit, img.ctm), self.to_shown(id)?),
            size: (w as u32, h as u32),
            scale: (OCR_DPI / target.dpi).min(1.0),
        }))
    }

    /// The recognised lines of page `p`, the object `id`, moved with their print as `turn`
    /// straightens it ([`line_moves`]).
    fn move_recognised(
        &mut self,
        p: usize,
        id: ObjectId,
        turn: &Turn,
    ) -> std::result::Result<(), String> {
        let parsed = (self.parse_page_of(id)).map_err(|e| format!("cannot read the page: {e}"))?;
        let to_shown = self.to_shown(id)?;
        let lines: Vec<(usize, &TextData, [f32; 4])> = (parsed.objs.iter().enumerate())
            .filter_map(|(i, o)| {
                let t = o.text.as_ref().filter(|t| t.recognised())?;
                Some((i, t, mx::transform_rect(to_shown, o.bbox)))
            })
            .collect();
        let placed: Vec<LinePlace> = (lines.iter())
            .map(|&(_, t, b)| {
                let o = mx::apply(to_shown, t.origin.0, t.origin.1);
                let d = t.dir;
                let d = (
                    to_shown[0] * d.0 + to_shown[2] * d.1,
                    to_shown[1] * d.0 + to_shown[3] * d.1,
                );
                (o, d, b)
            })
            .collect();
        let moves: Vec<(usize, M)> = (lines.iter().map(|l| l.0))
            .zip(line_moves(turn, &placed))
            .collect();
        (self.transform_objects(p, &moves)).map_err(|e| format!("{e:#}"))
    }

    /// The page with object `id` put back as it was, `was` its dictionary then, when it was
    /// straightened.
    fn put_back(&mut self, id: ObjectId, was: Option<Dictionary>) -> Result<()> {
        if let Some(was) = was {
            *self.doc.get_dictionary_mut(id)? = was;
        }
        Ok(())
    }

    /// The picture the image `o` of `parsed` draws, through the page's `xobjects`, or why its
    /// print can't be taken out of it.
    fn picture(
        &self,
        parsed: &Parsed,
        o: &Obj,
        xobjects: &Dictionary,
    ) -> std::result::Result<Pic, String> {
        if o.inline {
            return Err("it is written into the page's content".into());
        }
        let unread = "it can't be read";
        let name = (parsed.ops[o.first..=o.last].iter())
            .find(|op| op.operator == "Do")
            .and_then(|op| op.operands.first())
            .and_then(|n| n.as_name().ok())
            .ok_or(unread)?;
        let id = (xobjects.get(name).ok())
            .and_then(|r| r.as_reference().ok())
            .ok_or(unread)?;
        let s = (self.doc.get_object(id))
            .and_then(Object::as_stream)
            .map_err(|_| unread)?;
        if s.dict
            .get(b"ImageMask")
            .and_then(Object::as_bool)
            .is_ok_and(|m| m)
        {
            return Err("it is a stencil mask".into());
        }
        let mask = s.dict.get(b"Mask").ok();
        if s.dict.has(b"SMask") || mask.is_some_and(|m| m.as_reference().is_ok()) {
            return Err("it has a mask".into());
        }
        Ok(Pic {
            name: name.to_vec(),
            id,
            ctm: o.ctm,
        })
    }
}

/// Why the recognised line `t`, its `words` found on the page, can't be written in `fonts`,
/// when it can't: before its print is looked at. `lang` is the document's language, and
/// `writable` tells whether a font on this computer has a character.
fn refusal(
    t: &TextData,
    words: &[(String, [f32; 4])],
    to_shown: M,
    fonts: EditableFonts,
    lang: Option<&str>,
    writable: &dyn Fn(char) -> bool,
) -> Option<String> {
    if t.vertical {
        return Some("it runs down the page".into());
    }
    let (x, y) = t.dir;
    let across = to_shown[0] * x + to_shown[2] * y;
    let down = to_shown[1] * x + to_shown[3] * y;
    if t.flipped || across <= 0.0 || down.abs() > 0.05 * across {
        return Some("it doesn't run across the page".into());
    }
    (unwritable(&t.text, fonts, lang, writable))
        .or_else(|| words.is_empty().then(|| NOT_FOUND.into()))
}

/// Why `text` can't be written in `fonts`, when it can't: Liberation's faces don't have its
/// characters, or, of Chinese, Japanese and Korean ones, written in the fonts installed, no
/// font on this computer has them, as `writable` tells. `lang` is the document's language.
fn unwritable(
    text: &str,
    fonts: EditableFonts,
    lang: Option<&str>,
    writable: &dyn Fn(char) -> bool,
) -> Option<String> {
    let unique = |keep: &dyn Fn(char) -> bool| {
        let mut s = String::new();
        for c in text.chars().filter(|&c| keep(c)) {
            if !s.contains(c) {
                s.push(c);
            }
        }
        s
    };
    let unwritten = unique(&unwritten_script);
    if !unwritten.is_empty() {
        return Some(box_refusal(&unwritten));
    }
    let any = fonts == EditableFonts::Any;
    let sans = Face::liberation(FontChoice::default());
    let missing = unique(&|c: char| !c.is_whitespace() && !sans.covers(c) && !(any && cjk(c)));
    if !missing.is_empty() {
        return Some(format!(
            "it has {}, which Liberation's fonts don't have",
            named(&missing)
        ));
    }
    let none = unique(&|c: char| any && cjk(c) && !sans.covers(c) && !writable(c));
    if !none.is_empty() {
        let language = cjk_language(text, lang).unwrap_or(Language::SimplifiedChinese);
        return Some(format!(
            "no font on this computer has {}, such as {}",
            named(&none),
            language.suggestion()
        ));
    }
    None
}

/// The turn that straightens `scan` as Optimise straightens a scan (`scan.rs`): its lines'
/// slope measured on its picture as it shows ([`tilt`]), at most at the resolution a page is
/// read at ([`OCR_DPI`]), and the picture turned about its middle, if the lines move 3 of its
/// pixels or more along them ([`worth_turning`]). `None` when it is level or tilted too little.
fn measured(doc: &Document, scan: &Scan) -> std::result::Result<Option<Turn>, String> {
    let s = (doc.get_object(scan.pic))
        .and_then(Object::as_stream)
        .map_err(|_| "its picture can't be read")?;
    let mut alone = s.clone();
    if let Ok(cs) = s.dict.get(b"ColorSpace") {
        if let Some(cs) = crate::imgs::followed(doc, cs, &scan.spaces) {
            alone.dict.set("ColorSpace", cs.clone());
        }
    }
    let (w, h) = scan.size;
    let at = |v: u32| ((v as f32 * scan.scale).round() as u32).max(1);
    let (pw, ph) = (at(w), at(h));
    let place = [pw as f32, 0.0, 0.0, ph as f32, 0.0, 0.0];
    let drawn = drawn_alone(doc, &alone, place, pw, ph)
        .and_then(luma)
        .map_err(|e| format!("its picture can't be drawn: {e:#}"))?;
    let Some((a, len)) = tilt(&Img::Gray(drawn)) else {
        return Ok(None);
    };
    let len = match len == pw {
        true => len as f32 * w as f32 / pw as f32,
        false => len as f32 * h as f32 / ph as f32,
    };
    if !worth_turning(a, len) {
        return Ok(None);
    }
    let (sn, cs) = a.sin_cos();
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let turned = mx::mul(mx::translate(-cx, -cy), [cs, sn, -sn, cs, 0.0, 0.0]);
    let pixels = mx::mul(turned, mx::translate(cx, cy));
    let unturn = || "its picture can't be straightened".to_string();
    let from_shown = mx::inv(scan.to_shown).ok_or_else(unturn)?;
    let shown = mx::mul(
        mx::mul(from_shown, mx::inv(pixels).ok_or_else(unturn)?),
        scan.to_shown,
    );
    // How its lines slope on the page as it shows: along what the turn makes level.
    let (ux, uy) = along(shown).ok_or_else(unturn)?;
    Ok(Some(Turn {
        degrees: uy.atan2(ux).to_degrees(),
        pic: scan.pic,
        pixels,
        shown,
    }))
}

/// The way along which lines run that the turn `m` makes level, from left to right: so that
/// `m` takes it to one point to the right, no further.
fn along(m: M) -> Option<(f32, f32)> {
    let back = mx::inv([m[0], m[1], m[2], m[3], 0.0, 0.0])?;
    let (x, y) = mx::apply(back, 1.0, 0.0);
    (x > 0.0).then_some((x, y))
}

/// A recognised line, as [`line_moves`] takes it: where its baseline starts, its direction and
/// its box, in displayed-page points (y down).
type LinePlace = ((f32, f32), (f32, f32), [f32; 4]);

/// Where `turn` takes each of a page's recognised lines ([`LinePlace`]) as it straightens the
/// page: a turn in displayed-page points a line ([`Pdf::transform_objects`]). A line written
/// level, as LimarePDF writes a tilted page's lines (`ocr.rs`'s `text_layer`), is on its print
/// where the print crosses the middle of the page's text, across it, and from there along it:
/// it goes level to where the print goes, from that point, as long as its print is then. Any
/// other line turns with the page.
fn line_moves(turn: &Turn, lines: &[LinePlace]) -> Vec<M> {
    let r = turn.shown;
    let Some((ux, uy)) = along(r) else {
        return vec![r; lines.len()];
    };
    let (t, k) = (uy / ux, 1.0 / ux);
    let level = |d: (f32, f32)| d.0 > 0.0 && d.1.abs() <= 1e-3 * d.0;
    // The middle of the page's text, along its print.
    let (lo, hi) = (lines.iter())
        .filter(|l| level(l.1))
        .flat_map(|&((_, y), _, b)| [b[0] + t * y, b[2] + t * y])
        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let middle = (lo + hi) / 2.0;
    (lines.iter())
        .map(|&((_, y), d, _)| {
            if !level(d) {
                return r;
            }
            let (x, y) = (middle - t * y, y);
            let to = mx::apply(r, x, y);
            let stretched = [k, 0.0, 0.0, 1.0, 0.0, 0.0];
            mx::mul(
                mx::mul(mx::translate(-x, -y), stretched),
                mx::translate(to.0, to.1),
            )
        })
        .collect()
}

/// A glyph a line's print is matched with: its face's, or the one LimarePDF draws a
/// character written in a standard font with ([`Edges::standard`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Glyph {
    Face(u16),
    Standard(char),
}

/// The outlines of glyphs, by face (in [`Page::faces`]) and glyph, as they are needed.
#[derive(Default)]
struct Outlines(HashMap<(usize, Glyph), Edges>);

impl Outlines {
    fn get(&mut self, faces: &[FontChoice], face: usize, g: Glyph) -> &Edges {
        (self.0.entry((face, g))).or_insert_with(|| {
            let Ok(of) = Face::of(faces[face]) else {
                return Edges::default();
            };
            match g {
                Glyph::Face(g) => Edges::of(of, g),
                Glyph::Standard(c) => {
                    let width = of.advance(of.glyph_of(c).unwrap_or(0));
                    let code = winansi_byte(c).unwrap_or(0);
                    Edges::standard(faces[face], code, width)
                }
            }
        })
    }
}

/// A page as recognition draws it ([`Sheet`]), with the faces its print is matched against,
/// Liberation's ([`FACES`]) first, those for Chinese, Japanese and Korean from `cjk_from`,
/// those `off` set aside, and a setter each for its text.
struct Page {
    sheet: Sheet,
    faces: Vec<FontChoice>,
    cjk_from: usize,
    off: Vec<bool>,
    setters: Vec<Setter>,
    outlines: Outlines,
}

/// A page as recognition draws it, in pixels: grey, black and white ([`binarise`]: 0 black)
/// and in colour, at `scale` pixels a point. How much its lines slope (the tangent:
/// [`slope`]), measured before its lines are looked for when one is in Chinese, Japanese or
/// Korean, else 0, and the middle of its recognised words, across, where recognition wrote them
/// as printed. Its lines' print is found in it a line a thread ([`Sheet::find_lines`]).
struct Sheet {
    grey: GrayImage,
    ink: GrayImage,
    rgba: Vec<u8>,
    scale: f32,
    slope: f32,
    middle: f32,
}

/// A piece of ink: its pixels, its box (x0, y0, x1, y1, the ends past it) and whether it
/// reaches the edge of where it was looked for, so may go on past it.
struct Piece {
    pixels: Vec<(usize, usize)>,
    bbox: [usize; 4],
    edge: bool,
}

impl Piece {
    fn middle(&self) -> (f32, f32) {
        let b = self.bbox;
        ((b[0] + b[2]) as f32 / 2.0, (b[1] + b[3]) as f32 / 2.0)
    }
}

/// A word's print, or a character's in a word of Chinese, Japanese or Korean ([`characters`]):
/// its text, whether a space follows it, its pixels darker than halfway from the paper to the
/// ink, as a mask over their box (x0, y0, x1, y1), and how many.
#[derive(Clone)]
struct WordInk {
    text: String,
    space: bool,
    bbox: [usize; 4],
    mask: Vec<bool>,
    n: usize,
}

impl WordInk {
    /// The print `px` of `text`.
    fn of(text: String, space: bool, px: &[(usize, usize)]) -> WordInk {
        let b = (px.iter()).fold([usize::MAX, usize::MAX, 0, 0], |b, &(x, y)| {
            [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)]
        });
        let w = b[2] - b[0];
        let mut mask = vec![false; w * (b[3] - b[1])];
        for &(x, y) in px {
            mask[(y - b[1]) * w + x - b[0]] = true;
        }
        WordInk {
            text,
            space,
            bbox: b,
            mask,
            n: px.len(),
        }
    }
}

/// Whether `ink`, a line's print, is of Chinese, Japanese or Korean: any of its text is.
fn in_cjk(ink: &[WordInk]) -> bool {
    ink.iter().any(|i| i.text.chars().any(cjk))
}

/// The print `px` of `text`, a word of Chinese, Japanese or Korean, cut into its characters'
/// ([`cuts`]), a full-width one an em wide, the others half ([`cjk`]), at the pitch they fit
/// best: the word's width over its characters', or more, as far as an em and a half wider,
/// where its first and last characters' ink is narrower than their ems, as punctuation's is.
/// A character no ink falls to is joined to the one before it, the first to the next.
fn characters(text: &str, px: &[(usize, usize)]) -> Vec<(String, Vec<(usize, usize)>)> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let (Some(x0), Some(x1)) = (
        px.iter().map(|p| p.0).min(),
        px.iter().map(|p| p.0 + 1).max(),
    ) else {
        return Vec::new();
    };
    let (y0, y1) = (px.iter()).fold((usize::MAX, 0), |(a, b), p| (a.min(p.1), b.max(p.1 + 1)));
    let w = x1 - x0;
    if n < 2 || w < n {
        return vec![(text.to_string(), px.to_vec())];
    }
    let mut column = vec![0usize; w];
    for &(x, _) in px {
        column[x - x0] += 1;
    }
    let widths: Vec<f32> = (chars.iter())
        .map(|&c| if cjk(c) { 1.0 } else { 0.5 })
        .collect();
    let narrow: Vec<bool> = chars.iter().map(|c| !c.is_alphanumeric()).collect();
    let ems: f32 = widths.iter().sum();
    let least = w as f32 / ems;
    let most = w as f32 / (ems - 1.5).max(ems / 2.0);
    let mut best: Option<(f32, Vec<usize>)> = None;
    let mut pitch = least;
    while pitch <= most {
        let found = cuts(&column, &widths, &narrow, (y1 - y0) as f32, pitch);
        if let Some(found) = found.filter(|f| best.as_ref().is_none_or(|b| f.0 < b.0)) {
            best = Some(found);
        }
        pitch *= 1.02;
    }
    let cuts = match best {
        Some((_, cuts)) => cuts,
        None => (widths.iter())
            .scan(0.0, |at, wi| {
                *at += wi * least;
                Some(at.round() as usize)
            })
            .take(n - 1)
            .collect(),
    };
    let mut units: Vec<(String, Vec<(usize, usize)>)> =
        chars.iter().map(|c| (c.to_string(), Vec::new())).collect();
    for &(x, y) in px {
        units[cuts.partition_point(|&c| c <= x - x0)].1.push((x, y));
    }
    let mut out: Vec<(String, Vec<(usize, usize)>)> = Vec::with_capacity(n);
    let mut pending = String::new();
    for (text, px) in units {
        match (px.is_empty(), out.last_mut()) {
            (true, Some(last)) => last.0.push_str(&text),
            (true, None) => pending.push_str(&text),
            (false, _) => out.push((std::mem::take(&mut pending) + &text, px)),
        }
    }
    out
}

/// Where to cut a word's print, its ink's `column`s, `tall` pixels high, into characters
/// `widths` ems wide at `pitch` pixels an em, and how badly the cuts fit: a cut where a
/// column is empty, else through the least ink, about where the characters would end, as
/// close to their widths as it can, those `narrow`, punctuation, as narrow as they are. `None`
/// when no cuts leave each character its least width.
fn cuts(
    column: &[usize],
    widths: &[f32],
    narrow: &[bool],
    tall: f32,
    pitch: f32,
) -> Option<(f32, Vec<usize>)> {
    let (n, w) = (widths.len(), column.len());
    // Where each cut is expected, between characters k - 1 and k, and where it may be.
    let expected: Vec<f32> = (widths.iter())
        .scan(0.0, |at, wi| {
            *at += wi * pitch;
            Some(*at)
        })
        .take(n - 1)
        .collect();
    let span = |k: usize| {
        let e = expected[k];
        let lo = (e - 1.5 * pitch).floor().max(1.0) as usize;
        let hi = ((e + 1.5 * pitch).ceil() as usize).min(w - 1);
        lo..=hi
    };
    let cut = |b: usize| match column[b - 1].min(column[b]) {
        0 => 0.0,
        ink => 1.0 + ink as f32 / tall,
    };
    let part = |a: usize, b: usize, i: usize| {
        let off = (b - a) as f32 / pitch - widths[i];
        let off = if narrow[i] { off.max(0.0) } else { off };
        4.0 * off * off
    };
    let wide_enough = |a: usize, b: usize, i: usize| {
        let least = match narrow[i] {
            true => 1.0,
            false => (0.2 * pitch * widths[i]).max(1.0),
        };
        b > a && (b - a) as f32 >= least
    };
    // The cheapest place of cut k - 1 for cut k at `b`, the first of those that tie, `before`
    // the costs up to its places, `first` the least of them up to each place and `last` from
    // each on: looked for out from where character k is as wide as it is, each way while a
    // place there could still cost less, as the character's cost only grows that way.
    let follow = |k: usize, b: usize, before: &[(f32, usize)], first: &[f32], last: &[f32]| {
        let (start, end) = (*span(k - 1).start(), *span(k - 1).end());
        let mut best: Option<(f32, usize)> = None;
        // Whether a place further on could still cost less, `low` the least cost of those.
        let mut at = |a: usize, low: f32| {
            let p = part(a, b, k);
            if low == f32::INFINITY || low + p > best.map_or(f32::INFINITY, |(v, _)| v) {
                return false;
            }
            let c = before[a - start].0;
            if c.is_finite() {
                let v = c + p;
                if best.is_none_or(|(bv, ba)| v < bv || (v == bv && a < ba)) {
                    best = Some((v, a));
                }
            }
            true
        };
        let from = (b as f32 - widths[k] * pitch).ceil();
        let from = from.clamp(start as f32, end as f32 + 1.0) as usize;
        for a in from..=end {
            if !wide_enough(a, b, k) || !at(a, last[a - start]) {
                break;
            }
        }
        for a in (start..from).rev() {
            if wide_enough(a, b, k) && !at(a, first[a - start]) {
                break;
            }
        }
        best
    };
    // The least cost of cuts up to each place of cut k, and the place of cut k - 1 it follows.
    let mut least: Vec<Vec<(f32, usize)>> = Vec::with_capacity(n - 1);
    for k in 0..n - 1 {
        let mut first: Vec<f32> = match k {
            0 => Vec::new(),
            _ => least[k - 1].iter().map(|c| c.0).collect(),
        };
        let mut last = first.clone();
        for i in 1..first.len() {
            first[i] = first[i].min(first[i - 1]);
        }
        for i in (1..last.len()).rev() {
            last[i - 1] = last[i - 1].min(last[i]);
        }
        let row: Vec<(f32, usize)> = (span(k))
            .map(|b| {
                let before = match k {
                    0 => wide_enough(0, b, 0).then(|| (part(0, b, 0), 0)),
                    _ => follow(k, b, &least[k - 1], &first, &last),
                };
                before.map_or((f32::INFINITY, 0), |(c, a)| (c + cut(b), a))
            })
            .collect();
        least.push(row);
    }
    let (cost, mut b) = (span(n - 2).zip(&least[n - 2]))
        .filter(|&(b, &(c, _))| c.is_finite() && wide_enough(b, w, n - 1))
        .map(|(b, &(c, _))| (c + part(b, w, n - 1), b))
        .min_by(|p, q| p.0.total_cmp(&q.0))?;
    let mut cuts = vec![0; n - 1];
    for k in (0..n - 1).rev() {
        cuts[k] = b;
        b = least[k][b - *span(k).start()].1;
    }
    Some((cost, cuts))
}

/// How a line's print matches a face: the score ([`CLOSE`]), its size in pixels an em, its
/// words' boxes in thousandths of an em (x0, y0, x1, y1, y up from the baseline), and how much
/// ink it draws for the print's ([`INK`]).
struct Fit {
    score: f32,
    size: f32,
    boxes: Vec<[f32; 4]>,
    heavy: f32,
}

/// A line's print found: which recognised lines it is ([`Written::lines`]), in which picture
/// ([`Plan::drawn`]), its colour (red, green and blue out of 255), each word's pixels to take
/// out and the paper round it, its words' print, and how it matches each face, the best of
/// them `best`.
struct Found {
    lines: Vec<usize>,
    pic: usize,
    rgb: [f32; 3],
    parts: Vec<Part>,
    ink: Vec<WordInk>,
    fits: Vec<Option<Fit>>,
    best: usize,
}

/// Print to take out of its picture, its pixels, and the paper round it to fill them with, its
/// grey and its places: a line's, its paper judged whole, or a word's, judged word by word, as
/// where a highlight is behind some of a line's words.
struct Part {
    removal: Vec<(usize, usize)>,
    paper: u8,
    paper_at: Vec<(usize, usize)>,
}

impl Found {
    /// How many pixels of print it takes out.
    fn removed(&self) -> usize {
        self.parts.iter().map(|p| p.removal.len()).sum()
    }
}

/// A line's print found ([`Sheet::find_at`]), its words' print not yet in it: each word's
/// pixels darker than halfway from the paper to the ink, for [`word_ink`].
type Located = (Found, Vec<Vec<(usize, usize)>>);

/// The print of `line`'s words, their pixels `px` on a line sloping by `t` (as
/// [`Sheet::slope`]). A word of Chinese, Japanese or Korean is matched a character at a time,
/// its print cut into theirs ([`characters`]), each made level where the line slopes.
fn word_ink(line: &Line, px: Vec<Vec<(usize, usize)>>, t: f32) -> Vec<WordInk> {
    let n = px.len();
    let mut out = Vec::with_capacity(n);
    for (j, px) in px.into_iter().enumerate() {
        let (text, space) = (&line.words[j].0, j + 1 < n);
        if !text.chars().any(cjk) {
            out.push(WordInk::of(text.clone(), space, &px));
            continue;
        }
        let units = characters(text, &px);
        let last = units.len() - 1;
        for (k, (text, mut px)) in units.into_iter().enumerate() {
            if t != 0.0 {
                let x = (px.iter()).fold((usize::MAX, 0), |(a, b), p| (a.min(p.0), b.max(p.0)));
                let centre = (x.0 + x.1) as f32 / 2.0;
                for p in &mut px {
                    let by = ((p.0 as f32 - centre) * t).round() as isize;
                    p.1 = p.1.saturating_add_signed(-by);
                }
            }
            out.push(WordInk::of(text, space && k == last, &px));
        }
    }
    out
}

impl Found {
    fn fit(&self) -> &Fit {
        self.fits[self.best].as_ref().expect("the best face fits")
    }

    /// How much ink its words' print is.
    fn weight(&self) -> f32 {
        self.ink.iter().map(|i| i.n as f32).sum()
    }
}

/// The face (in [`Page::faces`]) of `fits` that matches best, the first of equals, when it
/// matches as closely as `close` ([`CLOSE`], [`CJK_CLOSE`]); a standard font's ([`FACES`],
/// first) where it matches about as well ([`COMMON`]).
fn closest(fits: &[Option<Fit>], close: f32) -> Option<usize> {
    let best_of = |r: std::ops::Range<usize>| {
        r.filter_map(|f| Some((f, fits[f].as_ref()?.score)))
            .reduce(|a, b| if b.1 > a.1 { b } else { a })
    };
    let best = best_of(0..fits.len()).filter(|b| b.1 >= close)?;
    match best_of(0..FACES.len().min(fits.len())) {
        Some(s) if s.1 >= close && s.1 >= best.1 - COMMON => Some(s.0),
        _ => Some(best.0),
    }
}

/// How closely the print `ink` must match its face: [`CJK_CLOSE`] for Chinese, Japanese or
/// Korean, else [`CLOSE`].
fn close(ink: &[WordInk]) -> f32 {
    match in_cjk(ink) {
        true => CJK_CLOSE,
        false => CLOSE,
    }
}

/// The baseline of print `ink`, its words' glyphs' boxes `boxes` in thousandths of an em, at
/// `k` pixels a thousandth: the middle of the words' own, in pixels down.
fn baseline(ink: &[WordInk], boxes: &[[f32; 4]], k: f32) -> f32 {
    median(
        (ink.iter().zip(boxes))
            .map(|(i, b)| i.bbox[3] as f32 + b[1] * k)
            .collect(),
    )
}

/// For each word of a line, the other face it is written in, by its place in `others`, or None
/// for its line's: the faces that match the line's print best in all, each change of face
/// within the line costing [`CHANGE`], then runs in another face of fewer than [`FEWEST`]
/// characters put back in the line's. `own` is how each word's print matches the line's face,
/// `others[j][k]` how word j's matches other face k where it may be written in that one, and
/// `chars` how many characters each word has.
fn faces_along(own: &[f32], others: &[Vec<Option<f32>>], chars: &[usize]) -> Vec<Option<usize>> {
    let n = own.len();
    let Some(k) = others.first().map(Vec::len) else {
        return Vec::new();
    };
    // The best faces for the words up to each, ending in each face, 0 the line's and k + 1
    // other face k: their total score, and the face before each word's.
    let at = |j: usize, s: usize| match s {
        0 => Some(own[j]),
        s => others[j][s - 1],
    };
    let mut total: Vec<Option<f32>> = (0..=k).map(|s| at(0, s)).collect();
    let mut from = vec![vec![0; k + 1]; n];
    for (j, came) in from.iter_mut().enumerate().skip(1) {
        let mut next = vec![None; k + 1];
        for s in 0..=k {
            let Some(here) = at(j, s) else { continue };
            for (p, t) in total.iter().enumerate() {
                let Some(t) = t else { continue };
                let v = t + here - if p == s { 0.0 } else { CHANGE };
                if next[s].is_none_or(|b| v > b) {
                    next[s] = Some(v);
                    came[s] = p;
                }
            }
        }
        total = next;
    }
    let mut s = (0..=k).fold(0, |b, s| match (total[s], total[b]) {
        (Some(v), Some(w)) if v > w => s,
        _ => b,
    });
    let mut out = vec![None; n];
    for j in (0..n).rev() {
        out[j] = s.checked_sub(1);
        s = from[j][s];
    }
    // Runs too short to tell faces apart put back in the line's.
    let mut j = 0;
    while j < n {
        let Some(g) = out[j] else {
            j += 1;
            continue;
        };
        let end = (j..n).find(|&e| out[e] != Some(g)).unwrap_or(n);
        if chars[j..end].iter().sum::<usize>() < FEWEST {
            out[j..end].fill(None);
        }
        j = end;
    }
    out
}

/// The colour `rgb` (out of 255) as an operator: black where it is dark grey.
fn colour(rgb: [f32; 3]) -> String {
    let [r, g, b] = rgb;
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    match 0.299 * r + 0.587 * g + 0.114 * b < 100.0 && chroma < 25.0 {
        true => "0 g".to_string(),
        false => format!("{:.3} {:.3} {:.3} rg", r / 255.0, g / 255.0, b / 255.0),
    }
}

/// Page `plan` made editable, as far as it can be, nothing put yet: each line's print found
/// and matched, against Liberation's faces and those of `others` it is nearest, and a line of
/// Chinese, Japanese or Korean against the faces for them of `cjk` nearest it, taken out of
/// its picture, and the lines written at one size a paragraph.
fn convert_page(
    doc: &Document,
    hp: &HPdf,
    plan: &Plan,
    lang: Option<&str>,
    (others, cjk): (Option<&Profiles>, Option<&CjkFonts>),
) -> std::result::Result<Done, String> {
    let r = render::Renderer::new(hp);
    let unread = |e: anyhow::Error| format!("cannot draw the page: {e}");
    let (w, h) = r.page_size(plan.p).map_err(unread)?;
    let scale = (OCR_DPI / 72.0).min(MAX_SIDE / w.max(h).max(1.0));
    let bitmap = r.render(plan.p, scale).map_err(unread)?;
    let mut rgba = bitmap.rgba.clone();
    let mut grey = luma(bitmap).map_err(unread)?;
    let mut tilt = None;
    let mut turned = None;
    if let Tilting::Turned(turn) = &plan.tilting {
        // The page as it shows straightened, its picture turned as it will be.
        let size = grey.dimensions();
        let to_px = [scale, 0.0, 0.0, scale, 0.0, 0.0];
        let from_px = mx::inv(to_px).ok_or("the page is drawn with no size")?;
        let m = mx::inv(mx::mul(mx::mul(from_px, turn.shown), to_px))
            .ok_or("its picture can't be straightened")?;
        let level = warp(grey.as_raw(), size, 1, m, Resample::Cubic, size, &[255]);
        grey = GrayImage::from_raw(size.0, size.1, level).ok_or("the page can't be drawn")?;
        rgba = warp(&rgba, size, 4, m, Resample::Cubic, size, &[255; 4]);
        tilt = Some(Tilt::Straightened(turn.degrees));
        let is_turned = |d: &Drawn| d.pic.as_ref().is_ok_and(|pic| pic.id == turn.pic);
        turned = plan.drawn.iter().position(is_turned);
    }
    // Light letters on a dark band are found as dark ones on a tint, as recognition reads them:
    // their colour and the band's are the page's own (`rgba`) and its picture's.
    light_on_dark(&mut grey);
    let ink = binarise(&grey);
    if let Tilting::Cannot(why) = &plan.tilting {
        // Measured on the page as it is drawn, as Optimise measures a scan.
        if let Some(a) = estimate_skew(&Img::Bits(ink.clone())) {
            tilt = Some(Tilt::Left(a.to_degrees(), why.clone()));
        }
    }
    let (x0, x1) = (plan.lines.iter().flat_map(|l| &l.words))
        .fold((f32::MAX, f32::MIN), |(l, r), w| {
            (l.min(w.1[0]), r.max(w.1[2]))
        });
    let mut page = Page {
        sheet: Sheet {
            ink,
            grey,
            rgba,
            scale,
            slope: 0.0,
            middle: (x0 + x1) / 2.0 * scale,
        },
        faces: FACES.to_vec(),
        cjk_from: FACES.len(),
        off: Vec::new(),
        setters: FACES.map(|f| Setter::new(f, &plan.text, lang)).into(),
        outlines: Outlines::default(),
    };
    let mut left = Vec::new();
    let mut prints = Vec::new();
    for (li, find) in page.sheet.find_lines(plan) {
        match find {
            Ok(f) => prints.push(f),
            Err(why) => left.push((li, why)),
        }
    }
    // The faces nearest the page's print matched too, and those for Chinese, Japanese and
    // Korean nearest its print of them.
    if let Some(others) = others {
        let lines: Vec<Vec<(&str, [usize; 4])>> = (prints.iter())
            .filter(|f| !in_cjk(&f.ink))
            .map(|f| f.ink.iter().map(|i| (i.text.as_str(), i.bbox)).collect())
            .collect();
        for f in shortlist(others, &lines) {
            page.faces.push(f);
            page.setters.push(Setter::new(f, &plan.text, lang));
        }
    }
    page.cjk_from = page.faces.len();
    if let Some(cjk) = cjk.filter(|_| !plan.cjk.is_empty()) {
        let language = cjk_language(&plan.cjk, lang).unwrap_or(Language::SimplifiedChinese);
        for f in cjk_candidates(cjk, language) {
            page.faces.push(f);
            page.setters.push(Setter::new(f, &plan.cjk, lang));
        }
    }
    page.off = vec![false; page.faces.len()];
    page.cjk_shortlist(&mut prints);
    let mut found = Vec::new();
    for mut f in prints {
        if f.fits.is_empty() {
            f.fits = page.fits(&f.ink);
        }
        match closest(&f.fits, close(&f.ink)) {
            Some(best) => {
                f.best = best;
                found.push(f);
            }
            None => left.push((f.lines[0], UNMATCHED.into())),
        }
    }
    let found = page.joined(plan, found);

    // Each picture's lines' print taken out, and a picture straightened written again with or
    // without any.
    let mut by_picture: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    if let Some(d) = turned {
        by_picture.insert(d, Vec::new());
    }
    for (k, f) in found.iter().enumerate() {
        by_picture.entry(f.pic).or_default().push(k);
    }
    let mut out = vec![true; found.len()];
    let mut pictures = Vec::new();
    let mut refuse = |k: usize, why: &str, left: &mut Vec<(usize, String)>| {
        out[k] = false;
        left.extend(found[k].lines.iter().map(|&l| (l, why.to_string())));
    };
    for (d, ks) in by_picture {
        let Ok(pic) = &plan.drawn[d].pic else {
            continue;
        };
        let lines: Vec<(usize, &Found)> = ks.iter().map(|&k| (k, &found[k])).collect();
        let turn = match &plan.tilting {
            Tilting::Turned(turn) if turned == Some(d) => Some(turn),
            _ => None,
        };
        match take_out(doc, plan, pic, &page, &lines, turn) {
            Ok((s, refused)) => {
                for (k, why) in refused {
                    refuse(k, &why, &mut left);
                }
                if let Some(s) = s {
                    pictures.push((pic.name.clone(), pic.id, s));
                }
            }
            // The page isn't left half straightened.
            Err(why) if turn.is_some() => {
                return Err(format!("its picture can't be straightened: {why}"));
            }
            Err(why) => {
                for k in ks {
                    refuse(k, &format!("{OUTSIDE}: {why}"), &mut left);
                }
            }
        }
    }
    let found: Vec<Found> = (found.into_iter().zip(out))
        .filter_map(|(f, out)| out.then_some(f))
        .collect();
    Ok(Done {
        written: page.written(&found),
        left,
        pictures,
        tilt,
    })
}

/// A picture written again, when it was, and the lines whose print isn't in it, with why; or
/// why the picture can't be changed.
type TakenOut = std::result::Result<(Option<Stream>, Vec<(usize, String)>), String>;

/// Each of `lines`' print (with its place among the page's lines found) taken out of the
/// picture `pic` and filled with the paper round it, in the picture's own samples: the
/// picture written again, when any was, and the lines whose print isn't in it, with why. Why
/// not, when the picture can't be read or written again. A picture `turn` straightens is
/// turned first, as the page was drawn to find its lines' print, the corners it uncovers
/// given its paper's colour, and written again with or without any line's print, once.
fn take_out(
    doc: &Document,
    plan: &Plan,
    pic: &Pic,
    page: &Page,
    lines: &[(usize, &Found)],
    turn: Option<&Turn>,
) -> TakenOut {
    let s = (doc.get_object(pic.id))
        .and_then(Object::as_stream)
        .map_err(|_| "it can't be read")?;
    let mut px = decode_scan(doc, s, &plan.spaces)?;
    // Samples that are codes, not amounts: an indexed picture's, or a few bits'.
    let codes = px.bpc < 8 || indexed(doc, s, &plan.spaces);
    if let Some(turn) = turn {
        let step = (px.w * px.h / PAPER_PLACES).isqrt().max(1);
        let at: Vec<(usize, usize)> = (step / 2..px.h)
            .step_by(step)
            .flat_map(|y| (step / 2..px.w).step_by(step).map(move |x| (x, y)))
            .collect();
        let paper = px.paper(&at, codes);
        px = px.turned(turn.pixels, codes, &paper);
    }
    let (w, h, n) = (px.w, px.h, px.n);
    let unit = [1.0 / w as f32, 0.0, 0.0, -1.0 / h as f32, 0.0, 1.0];
    let to_px = mx::mul(
        mx::mul(mx::mul(unit, pic.ctm), plan.to_shown),
        [page.sheet.scale, 0.0, 0.0, page.sheet.scale, 0.0, 0.0],
    );
    let from_px = mx::inv(to_px).ok_or("the picture is drawn with no size")?;
    let top = ((1u32 << px.bpc) - 1) as f32;
    let sample_at = |x: usize, y: usize| {
        let (sx, sy) = mx::apply(from_px, x as f32 + 0.5, y as f32 + 0.5);
        let inside = sx >= 0.0 && sy >= 0.0 && (sx as usize) < w && (sy as usize) < h;
        inside.then_some((sx as usize, sy as usize))
    };
    let (pw, ph) = (
        page.sheet.grey.width() as usize,
        page.sheet.grey.height() as usize,
    );
    let mut refused = Vec::new();
    let mut changed = turn.is_some();
    for &(k, f) in lines {
        let tuple = |px: &Samples, (sx, sy): (usize, usize)| -> Vec<u16> {
            (0..n).map(|c| px.sample(sx, sy, c)).collect()
        };
        // The paper's colour in the picture round each word.
        let papers: Option<Vec<Vec<u16>>> = (f.parts.iter())
            .map(|part| {
                let at: Vec<(usize, usize)> = (part.paper_at.iter())
                    .filter_map(|&(x, y)| sample_at(x, y))
                    .collect();
                (!at.is_empty()).then(|| px.paper(&at, codes))
            })
            .collect();
        let Some(papers) = papers else {
            refused.push((k, NOT_IN_PICTURE.to_string()));
            continue;
        };
        // Its print is in the picture when most of it differs there from its paper.
        let step = f.removed().div_ceil(SAMPLED).max(1);
        let (mut all, mut differ) = (0, 0);
        let printed = (f.parts.iter().zip(&papers))
            .flat_map(|(part, paper)| part.removal.iter().map(move |&at| (at, paper)));
        for ((x, y), paper) in printed.step_by(step) {
            let Some(p) = sample_at(x, y) else {
                continue;
            };
            all += 1;
            let t = tuple(&px, p);
            let off = match codes {
                true => t != *paper,
                false => {
                    (t.iter().zip(paper)).any(|(&v, &p)| (v as f32 - p as f32).abs() > 0.25 * top)
                }
            };
            differ += off as usize;
        }
        if all == 0 || 2 * differ < all {
            refused.push((k, NOT_IN_PICTURE.to_string()));
            continue;
        }
        // Every sample over a word's print, or partly over it, given its paper's colour; not
        // paper lighter than its own, past the edge of a highlight it is on.
        let g = 2 + (to_px[0].hypot(to_px[1]).max(to_px[2].hypot(to_px[3])) / 2.0).ceil() as usize;
        let lighter = |x: usize, y: usize, part: &Part| {
            page.sheet.grey_at(x, y) as u16 > part.paper as u16 + PLAIN as u16
        };
        for (part, paper) in f.parts.iter().zip(&papers) {
            if part.removal.is_empty() {
                continue;
            }
            let b = (part.removal.iter()).fold([usize::MAX, usize::MAX, 0, 0], |b, &(x, y)| {
                [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)]
            });
            let b = [
                b[0].saturating_sub(g),
                b[1].saturating_sub(g),
                (b[2] + g).min(pw),
                (b[3] + g).min(ph),
            ];
            let bw = b[2] - b[0];
            let mut mask = vec![false; bw * (b[3] - b[1])];
            for &(x, y) in &part.removal {
                mask[(y - b[1]) * bw + x - b[0]] = true;
            }
            let mask = grown(&mask, bw, g);
            let corners = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])];
            let r = mx::aabb(corners.map(|(x, y)| mx::apply(from_px, x as f32, y as f32)));
            let (sx0, sy0) = (
                r[0].floor().max(0.0) as usize,
                r[1].floor().max(0.0) as usize,
            );
            let (sx1, sy1) = (
                (r[2].ceil().max(0.0) as usize).min(w),
                (r[3].ceil().max(0.0) as usize).min(h),
            );
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let (x, y) = mx::apply(to_px, sx as f32 + 0.5, sy as f32 + 0.5);
                    if x < b[0] as f32 || y < b[1] as f32 || x >= b[2] as f32 || y >= b[3] as f32 {
                        continue;
                    }
                    let (x, y) = (x as usize, y as usize);
                    if mask[(y - b[1]) * bw + x - b[0]] && !lighter(x, y, part) {
                        for (c, &v) in paper.iter().enumerate() {
                            px.set_sample(sx, sy, c, v);
                        }
                        changed = true;
                    }
                }
            }
        }
    }
    if !changed {
        return Ok((None, refused));
    }
    let mut out = encode_scan(s, px)?;
    out.dict.remove(b"Metadata");
    out.dict.remove(b"Alternates");
    Ok((Some(out), refused))
}

/// Whether the picture `s` is in an indexed colour space, named in the page's `spaces` or not.
fn indexed(doc: &Document, s: &Stream, spaces: &Dictionary) -> bool {
    let resolve = |o: &Object| doc.dereference(o).map(|(_, o)| o.clone()).ok();
    let Some(mut cs) = s.dict.get(b"ColorSpace").ok().and_then(resolve) else {
        return false;
    };
    if let Ok(name) = cs.as_name() {
        match spaces.get(name).ok().and_then(resolve) {
            Some(named) => cs = named,
            None => return false,
        }
    }
    let first = cs
        .as_array()
        .ok()
        .and_then(|a| a.first())
        .and_then(|o| o.as_name().ok());
    matches!(first, Some(b"Indexed" | b"I"))
}

/// What became of page `plan`: `lines` of its lines asked written, the rest left, with why, in
/// the order they are on it, and how it was tilted.
fn outcome(
    plan: &Plan,
    written: &[Written],
    mut left: Vec<(usize, String)>,
    tilt: Option<Tilt>,
) -> OcrResult {
    let refused = plan.lines.iter().enumerate().filter(|(_, l)| l.asked);
    left.extend(refused.filter_map(|(li, l)| Some((li, l.why.clone()?))));
    left.sort_by_key(|l| l.0);
    let left = (left.into_iter())
        .map(|(li, why)| (plan.lines[li].text.clone(), why))
        .collect();
    let mut fonts: Vec<(String, usize)> = Vec::new();
    for w in written {
        let name = w.face.family_name();
        match fonts.iter_mut().find(|f| f.0 == name) {
            Some(f) => f.1 += 1,
            None => fonts.push((name, 1)),
        }
    }
    fonts.sort_by_key(|f| std::cmp::Reverse(f.1));
    let unchecked = (written.iter().flat_map(|w| &w.lines))
        .map(|&li| plan.lines[li].uncertain)
        .sum();
    OcrResult::Converted {
        lines: written.len(),
        fonts: fonts.into_iter().map(|f| f.0).collect(),
        left,
        tilt,
        unchecked,
    }
}

/// Black and white to find a line's print in: the page's ([`binarise`]: 0 black) and, over
/// `own`'s area from its top left, the line's own against its background ([`Sheet::own_ink`]).
struct InkMap<'a> {
    page: &'a GrayImage,
    own: Option<(GrayImage, [usize; 2])>,
}

impl InkMap<'_> {
    fn black(&self, x: usize, y: usize) -> bool {
        if let Some((own, [ox, oy])) = &self.own {
            let (w, h) = (own.width() as usize, own.height() as usize);
            if x >= *ox && y >= *oy && x - ox < w && y - oy < h {
                return own.get_pixel((x - ox) as u32, (y - oy) as u32)[0] == 0;
            }
        }
        self.page.get_pixel(x as u32, y as u32)[0] == 0
    }
}

/// The 8-connected pieces of black in `ink` inside `r` (x0, y0, x1, y1).
fn pieces(ink: &InkMap, r: [usize; 4]) -> Vec<Piece> {
    let (w, h) = (r[2].saturating_sub(r[0]), r[3].saturating_sub(r[1]));
    let black = |x: usize, y: usize| ink.black(r[0] + x, r[1] + y);
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    for start in 0..w * h {
        if seen[start] || !black(start % w, start / w) {
            continue;
        }
        seen[start] = true;
        let mut todo = vec![start];
        let mut piece = Piece {
            pixels: Vec::new(),
            bbox: [usize::MAX, usize::MAX, 0, 0],
            edge: false,
        };
        while let Some(i) = todo.pop() {
            let (x, y) = (i % w, i / w);
            piece.pixels.push((r[0] + x, r[1] + y));
            let b = &mut piece.bbox;
            *b = [
                b[0].min(r[0] + x),
                b[1].min(r[1] + y),
                b[2].max(r[0] + x + 1),
                b[3].max(r[1] + y + 1),
            ];
            piece.edge |= x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            for (dx, dy) in [
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if !seen[j] && black(nx as usize, ny as usize) {
                    seen[j] = true;
                    todo.push(j);
                }
            }
        }
        out.push(piece);
    }
    out
}

/// The greys `v`, `w` wide, each the lightest (`light`) or the darkest within `by` pixels of it
/// every way, a square, by rows and then by columns; each in a time of its own whatever `by`,
/// by van Herk and Gil-Werman's running blocks.
fn extreme(v: &[u8], w: usize, by: usize, light: bool) -> Vec<u8> {
    let h = v.len() / w;
    let pick = |a: u8, b: u8| if light { a.max(b) } else { a.min(b) };
    let none = if light { u8::MIN } else { u8::MAX };
    let k = 2 * by + 1;
    // Along one line of `n`: running from each block's start and from its end, `by` of `none`
    // before it and after.
    let along = |line: &[u8], out: &mut [u8]| {
        let n = line.len();
        let m = (n + 2 * by).div_ceil(k) * k;
        let at = |i: usize| match i >= by && i < by + n {
            true => line[i - by],
            false => none,
        };
        let mut from_start = vec![none; m];
        let mut from_end = vec![none; m];
        for i in 0..m {
            from_start[i] = match i % k {
                0 => at(i),
                _ => pick(from_start[i - 1], at(i)),
            };
        }
        for i in (0..m).rev() {
            from_end[i] = match i % k == k - 1 {
                true => at(i),
                false => pick(from_end[i + 1], at(i)),
            };
        }
        for (i, o) in out.iter_mut().enumerate() {
            *o = pick(from_end[i], from_start[i + k - 1]);
        }
    };
    let mut rows = vec![0u8; v.len()];
    for (line, out) in v.chunks(w).zip(rows.chunks_mut(w)) {
        along(line, out);
    }
    let mut out = vec![0u8; v.len()];
    let (mut line, mut done) = (vec![0u8; h], vec![0u8; h]);
    for x in 0..w {
        for y in 0..h {
            line[y] = rows[y * w + x];
        }
        along(&line, &mut done);
        for y in 0..h {
            out[y * w + x] = done[y];
        }
    }
    out
}

/// `mask`, `w` wide, grown by `by` pixels along its rows, by running counts.
fn widened(mask: &[bool], w: usize, by: usize) -> Vec<bool> {
    let mut out = Vec::with_capacity(mask.len());
    for row in mask.chunks(w.max(1)) {
        let mut before = vec![0usize; row.len() + 1];
        for (i, &m) in row.iter().enumerate() {
            before[i + 1] = before[i] + m as usize;
        }
        let n = row.len();
        out.extend((0..n).map(|i| before[(i + by + 1).min(n)] > before[i.saturating_sub(by)]));
    }
    out
}

/// `mask`, `w` wide, grown by `by` pixels every way, as a square.
fn grown(mask: &[bool], w: usize, by: usize) -> Vec<bool> {
    if w == 0 {
        return Vec::new();
    }
    let h = mask.len() / w;
    // Along each row, then down each column: whether any is set within `by`, by running
    // counts.
    let along = |n: usize, get: &dyn Fn(usize) -> bool| -> Vec<bool> {
        let mut before = vec![0usize; n + 1];
        for i in 0..n {
            before[i + 1] = before[i] + get(i) as usize;
        }
        (0..n)
            .map(|i| before[(i + by + 1).min(n)] > before[i.saturating_sub(by)])
            .collect()
    };
    let mut rows = vec![false; mask.len()];
    for y in 0..h {
        let row = along(w, &|x| mask[y * w + x]);
        rows[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    let mut out = vec![false; mask.len()];
    for x in 0..w {
        for (y, v) in along(h, &|y| rows[y * w + x]).into_iter().enumerate() {
            out[y * w + x] = v;
        }
    }
    out
}

/// The middle of `v`, the upper of two; 0 when it is empty.
pub(crate) fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

impl Sheet {
    /// The print of each line of `plan` asked and not refused found ([`Sheet::find`]), or why it
    /// can't be written, by its place in [`Plan::lines`]: a line a thread. The page's slope is
    /// measured first when one of them is in Chinese, Japanese or Korean: measured as the first
    /// needed it, on rayon's threads, which the measure runs on too, a thread waiting in it could
    /// take up the look for another such line, which waited for the measure that thread was
    /// making, and every thread stopped (#410).
    fn find_lines(&mut self, plan: &Plan) -> Vec<(usize, std::result::Result<Found, String>)> {
        let todo: Vec<usize> = (0..plan.lines.len())
            .filter(|&li| plan.lines[li].asked && plan.lines[li].why.is_none())
            .collect();
        if todo.iter().any(|&li| plan.lines[li].cjk) {
            self.slope = slope(&self.grey).tan();
        }
        let sheet = &*self;
        (todo.par_iter())
            .map(|&li| (li, sheet.find(plan, li)))
            .collect()
    }

    /// The print of line `li` found ([`Sheet::find_at`]), or why it can't be written. A line of
    /// Chinese, Japanese or Korean on a page whose lines slope is looked for sloping too, and
    /// found where more of its print is: recognition writes a line level where its middle
    /// across is ([`Sheet::middle`]), and a word of it, a whole line where no spaces part it,
    /// is off its print at its ends. Only the print kept is cut into characters ([`word_ink`]).
    fn find(&self, plan: &Plan, li: usize) -> std::result::Result<Found, String> {
        let line = &plan.lines[li];
        let cut = |(mut f, px): Located, t: f32| {
            f.ink = word_ink(line, px, t);
            f
        };
        let level = self.find_at(plan, li, 0.0);
        if !line.cjk {
            return level.map(|f| cut(f, 0.0));
        }
        let t = self.slope;
        if (t * self.grey.width() as f32).abs() < 1.0 {
            return level.map(|f| cut(f, 0.0));
        }
        let tilted = self.find_at(plan, li, t);
        let ink =
            |f: &std::result::Result<Located, String>| f.as_ref().map_or(0, |f| f.0.removed());
        match ink(&tilted) > ink(&level) {
            true => tilted.map(|f| cut(f, t)),
            false => level.map(|f| cut(f, 0.0)),
        }
    }

    /// The print of line `li` found, sloping by `t` (y down, as [`Sheet::slope`]) from its
    /// recognised words, or why it can't be written: not yet matched ([`Located`]).
    fn find_at(&self, plan: &Plan, li: usize, t: f32) -> std::result::Result<Located, String> {
        let line = &plan.lines[li];
        let s = self.scale;
        // How far below its words' boxes print at `x` is.
        let middle = self.middle;
        let lift = |x: f32| (x - middle) * t;
        let union = |boxes: &mut dyn Iterator<Item = [f32; 4]>| {
            (boxes.reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            }))
            .unwrap_or_default()
        };
        let u = union(&mut line.words.iter().map(|w| w.1));
        // The picture it is printed in: the last drawn that it is in.
        let d = (plan.drawn.iter())
            .rposition(|d| {
                let b = d.bbox;
                b[0] - 1.0 <= u[0] && b[1] - 1.0 <= u[1] && b[2] + 1.0 >= u[2] && b[3] + 1.0 >= u[3]
            })
            .ok_or(OUTSIDE)?;
        if let Err(why) = &plan.drawn[d].pic {
            return Err(format!("{OUTSIDE}: {why}"));
        }
        let boxes: Vec<[f32; 4]> = line.words.iter().map(|w| w.1.map(|v| v * s)).collect();
        let u = union(&mut boxes.iter().map(|b| {
            let (a, c) = (lift(b[0]), lift(b[2]));
            [b[0], b[1] + a.min(c), b[2], b[3] + a.max(c)]
        }));
        let h = median(boxes.iter().map(|b| b[3] - b[1]).collect());
        if h < 4.0 {
            return Err("its print is too small to match".into());
        }
        let reach = (0.3 * h).round() as i32;
        let pad = (0.25 * h).max(4.0);
        let r = reach as f32;
        // Where its print is looked for, and its black and white there: the page's, or on a dark
        // tint its own.
        let crop = self.clamp([
            u[0] - 0.3 * h,
            u[1] - 0.8 * h,
            u[2] + 0.3 * h,
            u[3] + 0.8 * h,
        ]);
        let edge = 2.0 + pad.max(0.3 * h);
        let around = self.clamp([
            u[0] - edge,
            u[1] - edge - r.max(0.5 * h),
            u[2] + edge,
            u[3] + edge + r.max(0.5 * h),
        ]);
        let map = InkMap {
            page: &self.ink,
            own: self.own_ink(around, h),
        };
        // The paper round it: the line's, judged whole, where that is plain; else each word's,
        // as where a highlight is behind some of them or a band is drawn close round it, when
        // the line's own rows hold nothing else (a pattern's strokes between its words leave
        // it).
        let region = self.clamp([u[0] - pad, u[1] - pad - r, u[2] + pad, u[3] + pad + r]);
        let papers = match self.line_paper(&map, region) {
            Ok(paper) => vec![paper],
            Err(_) => {
                let side = (0.1 * h).max(2.0);
                let by = (0.2 * h).round().max(3.0) as usize;
                let papers = (boxes.iter())
                    .map(|b| {
                        let (a, c) = (lift(b[0]), lift(b[2]));
                        let at = [
                            b[0] - side,
                            b[1] + a.min(c) - pad - r,
                            b[2] + side,
                            b[3] + a.max(c) + pad + r,
                        ];
                        let own = self.clamp([b[0], b[1] + a.min(c), b[2], b[3] + a.max(c)]);
                        self.word_paper(&map, self.clamp(at), (by, own[1]..own[3]))
                    })
                    .collect::<std::result::Result<Vec<_>, String>>()?;
                let greys: Vec<u8> = papers.iter().map(|p| p.0).collect();
                self.only_papers(&map, self.clamp(u), &greys)?;
                papers
            }
        };

        // Each word's print: its letters, the pieces of ink whose middles are in its box, moved
        // up or down as far as a third of its height to where most of their ink is, the least
        // when that ties. A word without letters, as a dash, is found by its marks.
        let pieces = pieces(&map, crop);
        let usable: Vec<bool> = (pieces.iter())
            .map(|c| !c.edge && (c.bbox[3] - c.bbox[1]) as f32 <= 1.6 * h)
            .collect();
        // A piece no wider or taller than 0.4 of the height is a mark, as an i's dot, a stop or
        // toner, the rest letters. A speck, fewer pixels than a square a twentieth of the height
        // across, a quarter of a stop, is part of a word only within its print: in its box, the
        // box of a line written taller than its print, it would move the print matched.
        let small =
            |c: &Piece| (c.bbox[2] - c.bbox[0]).max(c.bbox[3] - c.bbox[1]) as f32 <= 0.4 * h;
        let speck: Vec<bool> = (pieces.iter())
            .map(|c| (c.pixels.len() as f32) < (h / 20.0).powi(2))
            .collect();
        let found: Vec<bool> = (0..pieces.len()).map(|k| usable[k] && !speck[k]).collect();
        let letter: Vec<bool> = (0..pieces.len())
            .map(|k| found[k] && !small(&pieces[k]))
            .collect();
        let inside = |c: &Piece, b: [f32; 4], dy: i32| {
            let (x, y) = c.middle();
            let y = y - dy as f32 - lift(x);
            x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3]
        };
        let mut taken = vec![false; pieces.len()];
        let mut words: Vec<Vec<usize>> = Vec::with_capacity(boxes.len());
        for &b in &boxes {
            let ink_at = |of: &[bool], dy: i32| -> usize {
                (pieces.iter().zip(of))
                    .filter(|(c, &o)| o && inside(c, b, dy))
                    .map(|(c, _)| c.pixels.len())
                    .sum()
            };
            let at = |of: &[bool]| -> Vec<(i32, usize)> {
                (-reach..=reach).map(|dy| (dy, ink_at(of, dy))).collect()
            };
            // A mark a little under a word, a stray one or the dot of an i below, would draw
            // its box down to it.
            let (mut of, mut at_dy) = (&letter, at(&letter));
            if at_dy.iter().all(|a| a.1 == 0) {
                (of, at_dy) = (&found, at(&found));
            }
            let most = at_dy.iter().map(|a| a.1).max().unwrap_or(0);
            let Some(&(dy, _)) = (at_dy.iter())
                .filter(|a| most > 0 && a.1 as f32 >= 0.98 * most as f32)
                .min_by_key(|a| a.0.abs())
            else {
                return Err(NOT_FOUND.into());
            };
            let mine: Vec<usize> = (0..pieces.len())
                .filter(|&k| !taken[k] && of[k] && inside(&pieces[k], b, dy))
                .collect();
            if mine.is_empty() {
                return Err(NOT_FOUND.into());
            }
            for &k in &mine {
                taken[k] = true;
            }
            words.push(mine);
        }
        let ink_box = |mine: &[usize]| {
            mine.iter().fold([usize::MAX, usize::MAX, 0, 0], |b, &k| {
                let c = pieces[k].bbox;
                [
                    b[0].min(c[0]),
                    b[1].min(c[1]),
                    b[2].max(c[2]),
                    b[3].max(c[3]),
                ]
            })
        };
        // A mark of a word's, as an i's dot, an accent or a stop: across its print or in its
        // box, near its letters up and down. Ink between words, which recognition left out,
        // is kept.
        let near: Vec<[f32; 4]> = (words.iter().zip(&boxes))
            .map(|(mine, w)| {
                let b = ink_box(mine).map(|v| v as f32);
                [
                    b[0].min(w[0]),
                    b[1] - 0.4 * h,
                    b[2].max(w[2]),
                    b[3] + 0.25 * h,
                ]
            })
            .collect();
        for (k, c) in pieces.iter().enumerate() {
            if taken[k] || !found[k] || letter[k] {
                continue;
            }
            let (x, [y0, y1]) = (c.middle().0, [c.bbox[1] as f32, c.bbox[3] as f32]);
            if let Some(j) = near
                .iter()
                .position(|b| x >= b[0] && x <= b[2] && y0 >= b[1] && y1 <= b[3])
            {
                words[j].push(k);
                taken[k] = true;
            }
        }
        // A speck within a word's print, as a piece of a broken stroke.
        let within: Vec<[usize; 4]> = words.iter().map(|mine| ink_box(mine)).collect();
        for (k, c) in pieces.iter().enumerate() {
            if taken[k] || !usable[k] || !speck[k] {
                continue;
            }
            let b = c.bbox;
            if let Some(j) = (within.iter())
                .position(|w| b[0] >= w[0] && b[1] >= w[1] && b[2] <= w[2] && b[3] <= w[3])
            {
                words[j].push(k);
            }
        }
        // Ink that goes on past where it was looked for, or is too tall to be a letter, in a
        // word's print: a line through it, a picture under it.
        for mine in &words {
            let b = ink_box(mine);
            let own: usize = mine.iter().map(|&k| pieces[k].pixels.len()).sum();
            let other = (pieces.iter().zip(&usable))
                .filter(|(_, &u)| !u)
                .flat_map(|(c, _)| &c.pixels)
                .filter(|&&(x, y)| x >= b[0] && x < b[2] && y >= b[1] && y < b[3])
                .count();
            if other as f32 > 0.25 * own as f32 {
                return Err("its print runs into other marks on the page".into());
            }
        }

        // Its ink: the darker half of its pixels, in grey and in colour.
        let removals: Vec<Vec<(usize, usize)>> = (words.iter())
            .map(|mine| {
                (mine.iter())
                    .flat_map(|&k| pieces[k].pixels.iter().copied())
                    .collect()
            })
            .collect();
        let mut dark: Vec<(u8, usize, usize)> = (removals.iter().flatten())
            .map(|&(x, y)| (self.grey_at(x, y), x, y))
            .collect();
        dark.sort_unstable_by_key(|d| d.0);
        dark.truncate(dark.len().div_ceil(2));
        let n = dark.len() as f32;
        let ink = dark.iter().map(|d| d.0 as f32).sum::<f32>() / n;
        let mut rgb = [0.0f32; 3];
        for &(_, x, y) in &dark {
            let at = (y * self.grey.width() as usize + x) * 4;
            for (c, v) in rgb.iter_mut().enumerate() {
                *v += self.rgba[at + c] as f32 / n;
            }
        }
        // Each word's print: its pixels darker than halfway from the paper round it to the ink.
        let mut px = Vec::with_capacity(words.len());
        for (j, mine) in words.iter().enumerate() {
            let paper = papers[j.min(papers.len() - 1)].0;
            let mid = (paper as f32 + ink) / 2.0;
            let dark: Vec<(usize, usize)> = (mine.iter())
                .flat_map(|&k| pieces[k].pixels.iter().copied())
                .filter(|&(x, y)| (self.grey_at(x, y) as f32) < mid)
                .collect();
            if dark.is_empty() {
                return Err(NOT_FOUND.into());
            }
            px.push(dark);
        }
        // A part for each paper: the line's print, or each word's.
        let removals = match papers.len() == removals.len() {
            true => removals,
            false => vec![removals.concat()],
        };
        let parts = (removals.into_iter().zip(papers))
            .map(|(removal, (paper, paper_at))| Part {
                removal,
                paper,
                paper_at,
            })
            .collect();

        // Matched once the page's faces are chosen (`convert_page`).
        let found = Found {
            lines: vec![li],
            pic: d,
            rgb,
            parts,
            ink: Vec::new(),
            fits: Vec::new(),
            best: 0,
        };
        Ok((found, px))
    }

    /// The black and white of `r` (x0, y0, x1, y1) against its own background, for print `h`
    /// pixels tall, when that background is a tint over a fiftieth of it or more: darker than
    /// [`DARK_TINT`], lighter than the print's darkest by twice [`CONTRAST`], as a solid mark
    /// wider than a stroke isn't, and flat. The background is the grey with its print closed over
    /// (the lightest within a sixth of `h` every way, then the darkest), which follows a band's
    /// or a highlight's edges; print on a tint is what is darker than halfway from it to the
    /// print's darkest, and [`CONTRAST`] darker at least, and elsewhere what the page's is.
    /// `None` on paper lighter than that, where the page's own black and white ([`binarise`])
    /// finds print as well.
    fn own_ink(&self, r: [usize; 4], h: f32) -> Option<(GrayImage, [usize; 2])> {
        let (w, rows) = (r[2].saturating_sub(r[0]), r[3].saturating_sub(r[1]));
        if w == 0 || rows == 0 {
            return None;
        }
        let grey: Vec<u8> = (r[1]..r[3])
            .flat_map(|y| (r[0]..r[2]).map(move |x| (x, y)))
            .map(|(x, y)| self.grey_at(x, y))
            .collect();
        // The print's darkest: the grey a twentieth of the pixels are darker than.
        let mut greys = [0usize; 256];
        for &g in &grey {
            greys[g as usize] += 1;
        }
        let mut seen = 0;
        let darkest = (0..=u8::MAX)
            .find(|&g| {
                seen += greys[g as usize];
                seen > grey.len() / 20
            })
            .unwrap_or(0);
        let by = ((h / 6.0).round() as usize).max(1);
        let background = extreme(&extreme(&grey, w, by, true), w, by, false);
        let lightest_ink = darkest.saturating_add(2 * CONTRAST);
        // A tint is flat: nothing within a sixth of `h` of it much darker, as the dark middle
        // of a stroke is beside its edges, where a smeared stroke wider than the closing
        // leaves its background dark (a fax's bold print).
        let darker = extreme(&grey, w, by, false);
        let tint =
            |b: u8, d: u8| b < DARK_TINT && b >= lightest_ink && d.saturating_add(CONTRAST) >= b;
        let tinted = (background.iter().zip(&darker))
            .filter(|&(&b, &d)| tint(b, d))
            .count();
        if tinted * 50 < background.len() {
            return None;
        }
        let own = GrayImage::from_fn(w as u32, rows as u32, |x, y| {
            let i = y as usize * w + x as usize;
            let (g, b) = (grey[i] as u16, background[i] as u16);
            let black = match b >= lightest_ink as u16 {
                true => 2 * g < b + darkest as u16 && g + CONTRAST as u16 <= b,
                false => self.ink.get_pixel(r[0] as u32 + x, r[1] as u32 + y)[0] == 0,
            };
            Luma([if black { 0 } else { 255 }])
        });
        Some((own, [r[0], r[1]]))
    }

    /// The paper round a word in `r` (x0, y0, x1, y1): its grey and where it is, the pixels
    /// with no ink in `ink` within 2 and some within `by` along their row, between its print's
    /// ends in its own `rows`, as a highlight is only as tall and as long as its words, a
    /// descender may reach past it, and the line above may be on another; with too little of
    /// that, as where its letters are close together, all with no ink within 2 between those
    /// ends; and with too little of that, all with no ink within 2. Why not when there is too
    /// little of it or it isn't plain.
    fn word_paper(
        &self,
        ink: &InkMap,
        r: [usize; 4],
        (by, rows): (usize, std::ops::Range<usize>),
    ) -> std::result::Result<(u8, Vec<(usize, usize)>), String> {
        let (e, black) = self.black_round(ink, r, by);
        let ew = e[2] - e[0];
        let (near, round) = (grown(&black, ew, 2), widened(&black, ew, by));
        // Where its print is in its own rows, its first and last column and row: past them the
        // paper may be another's, as just past a highlight's last word, or under a highlight
        // drawn tighter than its recognised box.
        let (mut first, mut last, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);
        for y in rows.start.max(r[1])..rows.end.min(r[3]) {
            for x in r[0]..r[2] {
                if black[(y - e[1]) * ew + x - e[0]] {
                    (first, last) = (first.min(x), last.max(x));
                    (top, bottom) = (top.min(y), bottom.max(y));
                }
            }
        }
        let (mut all, mut own, mut touched) = (Vec::new(), Vec::new(), Vec::new());
        for y in r[1]..r[3] {
            for x in r[0]..r[2] {
                let i = (y - e[1]) * ew + x - e[0];
                if !near[i] {
                    all.push((x, y));
                    if (top..=bottom).contains(&y) && (first..=last).contains(&x) {
                        own.push((x, y));
                        if round[i] {
                            touched.push((x, y));
                        }
                    }
                }
            }
        }
        // Enough to judge: of what its print touches a fortieth of `r`, else of what is between
        // its ends a twentieth of that, as bold letters leave little, else of all a tenth.
        let area = (r[2] - r[0]) * (r[3] - r[1]);
        let spans = (bottom + 1).saturating_sub(top) * (last + 1).saturating_sub(first);
        if touched.len() >= 20.max(area / 40) {
            self.plain(touched)
        } else if own.len() >= 20.max(spans / 20) {
            self.plain(own)
        } else if all.len() >= 20.max(area / 10) {
            self.plain(all)
        } else {
            Err(NOT_PLAIN.into())
        }
    }

    /// The paper round a line in `r` (x0, y0, x1, y1), judged whole: its grey and where it
    /// is, the pixels with no ink in `ink` within 2; why not when there is too little of it or
    /// it isn't plain.
    fn line_paper(
        &self,
        ink: &InkMap,
        r: [usize; 4],
    ) -> std::result::Result<(u8, Vec<(usize, usize)>), String> {
        let (e, black) = self.black_round(ink, r, 2);
        let ew = e[2] - e[0];
        let near = grown(&black, ew, 2);
        let at: Vec<(usize, usize)> = (r[1]..r[3])
            .flat_map(|y| (r[0]..r[2]).map(move |x| (x, y)))
            .filter(|&(x, y)| !near[(y - e[1]) * ew + x - e[0]])
            .collect();
        if at.len() < 20.max((r[2] - r[0]) * (r[3] - r[1]) / 10) {
            return Err(NOT_PLAIN.into());
        }
        self.plain(at)
    }

    /// Whether a line's own rows in `u` (x0, y0, x1, y1), from its print's first column to its
    /// last, hold nothing but its words' `papers` but for a tenth, as where a highlight is
    /// behind some of them; a pattern's strokes between them don't.
    fn only_papers(
        &self,
        ink: &InkMap,
        u: [usize; 4],
        papers: &[u8],
    ) -> std::result::Result<(), String> {
        let (e, black) = self.black_round(ink, u, 2);
        let ew = e[2] - e[0];
        let near = grown(&black, ew, 2);
        let (mut first, mut last, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);
        for y in u[1]..u[3] {
            for x in u[0]..u[2] {
                if black[(y - e[1]) * ew + x - e[0]] {
                    (first, last) = (first.min(x), last.max(x));
                    (top, bottom) = (top.min(y), bottom.max(y));
                }
            }
        }
        let (mut n, mut other) = (0, 0);
        for y in top..=bottom {
            for x in first..=last {
                if !near[(y - e[1]) * ew + x - e[0]] {
                    let g = self.grey_at(x, y);
                    n += 1;
                    other += papers.iter().all(|&p| g.abs_diff(p) > PLAIN / 2) as usize;
                }
            }
        }
        match n > 0 && other * 10 <= n {
            true => Ok(()),
            false => Err(NOT_PLAIN.into()),
        }
    }

    /// `r` (x0, y0, x1, y1) grown by `by` across and 2 up and down, inside the page, and which
    /// of its pixels are black in `ink`, row by row.
    fn black_round(&self, ink: &InkMap, r: [usize; 4], by: usize) -> ([usize; 4], Vec<bool>) {
        let (w, h) = (self.grey.width() as usize, self.grey.height() as usize);
        let e = [
            r[0].saturating_sub(by),
            r[1].saturating_sub(2),
            (r[2] + by).min(w),
            (r[3] + 2).min(h),
        ];
        let ew = e[2] - e[0];
        let black = (0..ew * (e[3] - e[1]))
            .map(|i| ink.black(e[0] + i % ew, e[1] + i / ew))
            .collect();
        (e, black)
    }

    /// The grey of the paper at `at` and a sample of its places, its median; why not when it
    /// isn't plain, a tenth of it on either side more than [`PLAIN`] apart.
    fn plain(
        &self,
        at: Vec<(usize, usize)>,
    ) -> std::result::Result<(u8, Vec<(usize, usize)>), String> {
        let n = at.len();
        // How many of the paper's pixels are of each grey.
        let mut greys = [0usize; 256];
        for &(x, y) in &at {
            greys[self.grey_at(x, y) as usize] += 1;
        }
        // The `i`th grey of the paper's, from the darkest.
        let nth = |i: usize| {
            let mut seen = 0;
            (0..=u8::MAX)
                .find(|&g| {
                    seen += greys[g as usize];
                    seen > i
                })
                .unwrap_or(u8::MAX)
        };
        if nth(n * 9 / 10) - nth(n / 10) > PLAIN {
            return Err(NOT_PLAIN.into());
        }
        let step = n.div_ceil(PAPER_PLACES);
        Ok((nth(n / 2), at.into_iter().step_by(step).collect()))
    }

    fn grey_at(&self, x: usize, y: usize) -> u8 {
        self.grey.get_pixel(x as u32, y as u32)[0]
    }

    /// `r` in pixels, rounded out, inside the page.
    fn clamp(&self, r: [f32; 4]) -> [usize; 4] {
        let (w, h) = (self.grey.width() as f32, self.grey.height() as f32);
        let r = [
            r[0].floor().clamp(0.0, w),
            r[1].floor().clamp(0.0, h),
            r[2].ceil().clamp(0.0, w),
            r[3].ceil().clamp(0.0, h),
        ];
        r.map(|v| v as usize)
    }
}

impl Page {
    /// `found` with the pieces of each row joined into one line, left to right, where they
    /// print one: recognition splits a row of wide gaps, as a monospace one's, into several.
    /// In the page's order.
    fn joined(&mut self, plan: &Plan, mut found: Vec<Found>) -> Vec<Found> {
        found.sort_by_key(|f| f.ink[0].bbox[0]);
        let mut rows: Vec<Found> = Vec::new();
        for f in found {
            let end = |r: &Found| r.ink[r.ink.len() - 1].bbox[2];
            let nearest = (0..rows.len())
                .filter(|&r| self.goes_on(plan, &rows[r], &f))
                .min_by_key(|&r| end(&rows[r]).abs_diff(f.ink[0].bbox[0]));
            match nearest.and_then(|r| Some((r, self.join(&rows[r], &f)?))) {
                Some((r, row)) => rows[r] = row,
                None => rows.push(f),
            }
        }
        rows.sort_by_key(|f| f.lines[0]);
        rows
    }

    /// Whether `f`'s print goes on from `row`'s, to its right, in one line: in one picture,
    /// colour ([`SAME_COLOUR`]), face ([`COMMON`]) and size (a fifth apart at most), on one
    /// baseline where they meet (a fifth of an em apart), at most [`JOIN_GAP`] ems after it, and
    /// with no column starting between them: no other recognised line within four ems above or
    /// below starts after `row`, and within half an em past where `f` does, unless the gap is
    /// one words leave ([`WORDS_GAP`]).
    fn goes_on(&self, plan: &Plan, row: &Found, f: &Found) -> bool {
        let (a, b) = (row.fit(), f.fit());
        let em = a.size.max(b.size);
        let close_in = |x: &Found, face: usize| {
            (x.fits[face].as_ref()).is_some_and(|c| c.score >= x.fit().score - COMMON)
        };
        let one_face = [row.best, f.best]
            .into_iter()
            .any(|c| close_in(row, c) && close_in(f, c));
        let below = |x: &Found, fit: &Fit| baseline(&x.ink, &fit.boxes, fit.size / 1000.0);
        let (from, to) = (
            row.ink[row.ink.len() - 1].bbox[2] as f32,
            f.ink[0].bbox[0] as f32,
        );
        // Word `w`'s baseline, to compare the pieces where they meet: a tilted page's row climbs
        // or drops along them.
        let at = |x: &Found, fit: &Fit, w: usize| {
            baseline(&x.ink[w..=w], &fit.boxes[w..=w], fit.size / 1000.0)
        };
        let same_colour = (row.rgb.iter().zip(&f.rgb)).all(|(p, q)| (p - q).abs() <= SAME_COLOUR);
        if !(row.pic == f.pic
            && one_face
            && same_colour
            && a.size.min(b.size) >= 0.8 * em
            && (at(row, a, row.ink.len() - 1) - at(f, b, 0)).abs() <= 0.2 * em
            && (-0.2 * em..=JOIN_GAP * em).contains(&(to - from)))
        {
            return false;
        }
        // A gap words leave is no gutter, though another row's piece starts across it: a
        // fixed-width face's letters line up down the page.
        if to - from <= (WORDS_GAP * self.setters[row.best].width(" ", 1.0) + 0.2) * em {
            return true;
        }
        let middle = (below(row, a) + below(f, b)) / 2.0 - 0.35 * em;
        let column = (plan.lines.iter().enumerate())
            .filter(|(l, _)| !row.lines.contains(l) && !f.lines.contains(l))
            .filter_map(|(_, line)| {
                let words = line.words.iter().map(|w| w.1.map(|v| v * self.sheet.scale));
                let b = words.reduce(|a, b| {
                    [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ]
                })?;
                Some(b)
            })
            .any(|b| {
                ((b[1] + b[3]) / 2.0 - middle).abs() <= 4.0 * em
                    && b[0] > from
                    && b[0] <= to + 0.5 * em
            });
        !column
    }

    /// `row` and `f`, to its right, as one line, matched again: `None` when it matches no face
    /// closely enough.
    fn join(&mut self, row: &Found, f: &Found) -> Option<Found> {
        let lines: Vec<usize> = row.lines.iter().chain(&f.lines).copied().collect();
        let mut ink: Vec<WordInk> = row.ink.iter().chain(&f.ink).cloned().collect();
        ink[row.ink.len() - 1].space = true;
        let fits = self.fits(&ink);
        let best = closest(&fits, close(&ink))?;
        let (m, n) = (row.weight(), f.weight());
        let rgb = [0, 1, 2].map(|c| (row.rgb[c] * m + f.rgb[c] * n) / (m + n));
        let part = |p: &Part| Part {
            removal: p.removal.clone(),
            paper: p.paper,
            paper_at: p.paper_at.clone(),
        };
        Some(Found {
            lines,
            pic: row.pic,
            rgb,
            parts: row.parts.iter().chain(&f.parts).map(part).collect(),
            ink,
            fits,
            best,
        })
    }

    /// The families of faces for Chinese, Japanese and Korean (from [`Page::cjk_from`]) the
    /// page's print isn't matched against set aside ([`Page::off`]): all but the
    /// [`CJK_SHORTLIST`] its [`LONGEST`] lines of them match best, the family each of those
    /// matches best, then by its best face's score summed over them. Those lines' fits are kept
    /// in `prints`.
    fn cjk_shortlist(&mut self, prints: &mut [Found]) {
        let mut families: Vec<(Family, f32)> = Vec::new();
        for f in &self.faces[self.cjk_from..] {
            if !families.iter().any(|g| g.0 == f.family) {
                families.push((f.family, 0.0));
            }
        }
        if families.len() <= CJK_SHORTLIST {
            return;
        }
        let mut longest: Vec<usize> = (0..prints.len())
            .filter(|&k| in_cjk(&prints[k].ink))
            .collect();
        longest.sort_by_key(|&k| std::cmp::Reverse(prints[k].ink.len()));
        longest.truncate(LONGEST);
        let mut kept: Vec<Family> = Vec::with_capacity(CJK_SHORTLIST);
        for &k in &longest {
            let fits = self.fits(&prints[k].ink);
            let mut best: Option<(Family, f32)> = None;
            for (family, score) in &mut families {
                let s = (self.cjk_from..fits.len())
                    .filter(|&g| self.faces[g].family == *family)
                    .filter_map(|g| Some(fits[g].as_ref()?.score))
                    .reduce(f32::max);
                if let Some(s) = s {
                    *score += s;
                    if best.is_none_or(|b| s > b.1) {
                        best = Some((*family, s));
                    }
                }
            }
            if let Some((family, _)) = best.filter(|b| !kept.contains(&b.0)) {
                kept.push(family);
            }
            prints[k].fits = fits;
        }
        families.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (family, _) in families {
            if kept.len() < CJK_SHORTLIST && !kept.contains(&family) {
                kept.push(family);
            }
        }
        for g in self.cjk_from..self.faces.len() {
            self.off[g] = !kept.contains(&self.faces[g].family);
        }
        for &k in &longest {
            for (g, fit) in prints[k].fits.iter_mut().enumerate() {
                if self.off[g] {
                    *fit = None;
                }
            }
        }
    }

    /// How the print `ink` matches each face ([`Page::fit`]): print of Chinese, Japanese or
    /// Korean the faces for them not set aside ([`Page::off`]), other print the others.
    fn fits(&mut self, ink: &[WordInk]) -> Vec<Option<Fit>> {
        let cjk = in_cjk(ink);
        (0..self.faces.len())
            .map(|g| match (g >= self.cjk_from) == cjk && !self.off[g] {
                true => self.fit(g, ink),
                false => None,
            })
            .collect()
    }

    /// How a line's print, its words' `ink`, matches face `f` (in [`Page::faces`]), the better
    /// of its own glyphs and those LimarePDF draws it with, of those that draw about as much
    /// ink as the print ([`INK`]): `None` when the face can't write it or neither does.
    fn fit(&mut self, f: usize, ink: &[WordInk]) -> Option<Fit> {
        let as_much = |x: &Fit| (1.0 / INK..=INK).contains(&x.heavy);
        let liberation = self.fit_with(f, ink, false).filter(as_much);
        let drawn = self.fit_with(f, ink, true).filter(as_much);
        match (liberation, drawn) {
            (Some(liberation), Some(drawn)) if drawn.score > liberation.score => Some(drawn),
            (Some(liberation), _) => Some(liberation),
            (None, drawn) => drawn,
        }
    }

    /// How a line's print, `ink`, matches face `f` in its own glyphs (Liberation's for a
    /// standard font), or, `drawn`, in those LimarePDF draws: a standard font's own where it
    /// is written in one. `None` when the face can't write it, and `drawn` when it isn't
    /// written in a standard font. Print of Chinese, Japanese or Korean is sized by how tall
    /// it is.
    fn fit_with(&mut self, f: usize, ink: &[WordInk], drawn: bool) -> Option<Fit> {
        let choice = self.faces[f];
        if drawn && !choice.is_standard() {
            return None;
        }
        let face = Face::of(choice).ok()?;
        if !(ink.iter().flat_map(|i| i.text.chars())).all(|c| c.is_whitespace() || face.covers(c)) {
            return None;
        }
        let cjk = in_cjk(ink);
        // Each word's glyphs, where they are set from its start, in thousandths of an em.
        let mut glyphs: Vec<Vec<(Glyph, f32, f32)>> = Vec::with_capacity(ink.len());
        let mut boxes = Vec::with_capacity(ink.len());
        let mut standard = false;
        for word in ink.iter().map(|i| &i.text) {
            let laid = self.setters[f].lay(word);
            let (mut gs, mut pen) = (Vec::new(), 0.0);
            for run in &laid.runs {
                if run.font.choice() != choice {
                    return None;
                }
                for g in &run.glyphs {
                    let c = run.text.get(g.chars.0).copied();
                    let glyph = match run.font {
                        SetIn::Standard(_) if drawn => Glyph::Standard(c.unwrap_or(' ')),
                        SetIn::Standard(_) => {
                            Glyph::Face(c.and_then(|c| face.glyph_of(c)).unwrap_or(0))
                        }
                        SetIn::Face(_) => Glyph::Face(g.glyph),
                    };
                    standard |= matches!(run.font, SetIn::Standard(_));
                    gs.push((glyph, pen + g.x, g.y));
                    pen += g.advance;
                }
            }
            let b = (gs.iter())
                .filter_map(|&(g, x, y)| {
                    let b = self.outlines.get(&self.faces, f, g).bounds()?;
                    Some([b[0] + x, b[1] + y, b[2] + x, b[3] + y])
                })
                .reduce(|a, b| {
                    [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ]
                })?;
            glyphs.push(gs);
            boxes.push(b);
        }
        if drawn && !standard {
            return None;
        }
        // Its size: how wide its words' print is for how wide their glyphs are, those of
        // three letters or more, when it has them; of Chinese, Japanese or Korean, how tall its
        // characters are for how tall their glyphs are, those half an em tall or more.
        let (a, b) = if cjk { (1, 3) } else { (0, 2) };
        let long: Vec<usize> = (0..ink.len())
            .filter(|&j| match cjk {
                true => boxes[j][3] - boxes[j][1] >= 500.0,
                false => ink[j].text.chars().count() >= 3,
            })
            .collect();
        let sized = match long.is_empty() {
            true => (0..ink.len()).collect(),
            false => long,
        };
        let size = median(
            (sized.iter())
                .map(|&j| {
                    (ink[j].bbox[b] - ink[j].bbox[a]) as f32 * 1000.0 / (boxes[j][b] - boxes[j][a])
                })
                .collect(),
        );
        if !(size.is_finite() && size > 0.0) {
            return None;
        }
        let (mut sum, mut weight, mut set) = (0.0, 0.0, 0.0);
        for (j, ink) in ink.iter().enumerate() {
            let (d, n) = self.dice(f, &glyphs[j], boxes[j], ink, size);
            sum += d * ink.n as f32;
            weight += ink.n as f32;
            set += n as f32;
        }
        Some(Fit {
            score: sum / weight,
            size,
            boxes,
            heavy: set / weight,
        })
    }

    /// How closely a word's print, `ink`, matches its `glyphs` in face `f`, set at `size`
    /// pixels an em with their box `em` on its print's left and bottom: the Dice coefficient
    /// of the two, the print moved a pixel either way where that matches better, and how many
    /// pixels the glyphs fill.
    fn dice(
        &mut self,
        f: usize,
        glyphs: &[(Glyph, f32, f32)],
        em: [f32; 4],
        ink: &WordInk,
        size: f32,
    ) -> (f32, usize) {
        let k = size / 1000.0;
        let [ix0, iy0, ix1, iy1] = ink.bbox.map(|v| v as f32);
        let (pen, base) = (ix0 - em[0] * k, iy1 + em[1] * k);
        let set = [
            pen + em[0] * k,
            base - em[3] * k,
            pen + em[2] * k,
            base - em[1] * k,
        ];
        let (fx, fy) = (
            (ix0.min(set[0]) - 2.0).floor(),
            (iy0.min(set[1]) - 2.0).floor(),
        );
        let fw = ((ix1.max(set[2]) + 2.0).ceil() - fx) as usize;
        let fh = ((iy1.max(set[3]) + 2.0).ceil() - fy) as usize;
        if (fw * fh) as f32 > 16.0 * (ix1 - ix0) * (iy1 - iy0) + 10000.0 {
            return (0.0, 0);
        }
        let mut edges = Vec::new();
        for &(g, gx, gy) in glyphs {
            for e in &self.outlines.get(&self.faces, f, g).0 {
                let at = |x: f32, y: f32| (pen + (gx + x) * k - fx, base - (gy + y) * k - fy);
                let ((x0, y0), (x1, y1)) = (at(e[0], e[1]), at(e[2], e[3]));
                edges.push([x0, y0, x1, y1]);
            }
        }
        let set = fill(fw, fh, &edges);
        let n = set.iter().filter(|&&v| v).count();
        let (ox, oy) = ((ix0 - fx) as i64, (iy0 - fy) as i64);
        let w = ink.bbox[2] - ink.bbox[0];
        let mut most = 0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let mut both = 0;
                for (i, _) in ink.mask.iter().enumerate().filter(|(_, &on)| on) {
                    let x = ox + (i % w) as i64 + dx;
                    let y = oy + (i / w) as i64 + dy;
                    let x_in = x >= 0 && (x as usize) < fw;
                    if x_in && y >= 0 && (y as usize) < fh && set[y as usize * fw + x as usize] {
                        both += 1;
                    }
                }
                most = most.max(both);
            }
        }
        (2.0 * most as f32 / (n + ink.n).max(1) as f32, n)
    }

    /// For each word of the line `f`, written in face `face` (in [`Page::faces`]), another face
    /// of its family, bolder, lighter or slanted otherwise, and the box of the word's glyphs in
    /// it, where its print matches that one better ([`faces_along`]): a line mixing weights or
    /// slants, as a bold label before its value (#370). A word may be in another face only where
    /// its print matches that one closely ([`WORD`]), with about as much ink ([`INK`]); in its
    /// line's, its print matches it as it may. Each face matched at the size the word's own
    /// print gives it. None for the rest, and for Chinese, Japanese and Korean.
    fn word_faces(&mut self, f: &Found, face: usize) -> Vec<Option<(usize, [f32; 4])>> {
        let n = f.ink.len();
        let family = self.faces[face].family;
        let others: Vec<usize> = (0..self.cjk_from)
            .filter(|&g| g != face && !self.off[g] && self.faces[g].family == family)
            .collect();
        if others.is_empty() || in_cjk(&f.ink) {
            return vec![None; n];
        }
        // Each word's score in its line's face, the better of its glyphs whatever their ink,
        // and how it fits each other face its print matches closely.
        let mut own = Vec::with_capacity(n);
        let mut fits: Vec<Vec<Option<Fit>>> = Vec::with_capacity(n);
        for ink in &f.ink {
            let word = std::slice::from_ref(ink);
            let score = |x: Option<Fit>| x.map_or(0.0, |x| x.score);
            let mine =
                score(self.fit_with(face, word, false)).max(score(self.fit_with(face, word, true)));
            own.push(mine);
            fits.push(
                (others.iter())
                    .map(|&g| self.fit(g, word).filter(|x| x.score >= WORD))
                    .collect(),
            );
        }
        let scores: Vec<Vec<Option<f32>>> = (fits.iter())
            .map(|w| w.iter().map(|x| x.as_ref().map(|x| x.score)).collect())
            .collect();
        let chars: Vec<usize> = f.ink.iter().map(|i| i.text.chars().count()).collect();
        (faces_along(&own, &scores, &chars).into_iter().enumerate())
            .map(|(j, k)| k.and_then(|k| Some((others[k], fits[j][k].as_ref()?.boxes[0]))))
            .collect()
    }

    /// The lines `found` written: in the face most of them are, where another doesn't match
    /// clearly better ([`COMMON`]), at one size for lines of one face whose sizes are close
    /// ([`SAME_SIZE`]), each word (or character, [`WordInk`]) from where its print starts,
    /// narrowed to end before the next ([`NARROWEST`]), on the line's baseline.
    fn written(&mut self, found: &[Found]) -> Vec<Written> {
        let mut count = vec![0; self.faces.len()];
        for f in found {
            count[f.best] += 1;
        }
        let common = (0..count.len()).fold(0, |c, f| if count[f] > count[c] { f } else { c });
        // Each line, its face and how its print fits it.
        let chosen: Vec<(&Found, usize, &Fit)> = (found.iter())
            .map(|f| {
                let best = f.fit();
                match &f.fits[common] {
                    Some(c) if c.score >= best.score - COMMON => (f, common, c),
                    _ => (f, f.best, best),
                }
            })
            .collect();
        let mut sizes = vec![0.0; chosen.len()];
        for f in 0..self.faces.len() {
            let mut mine: Vec<(f32, usize)> = (0..chosen.len())
                .filter(|&k| chosen[k].1 == f)
                .map(|k| (chosen[k].2.size / self.sheet.scale, k))
                .collect();
            mine.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut start = 0;
            while start < mine.len() {
                let end = (start..mine.len())
                    .find(|&e| mine[e].0 > mine[start].0 * (1.0 + SAME_SIZE))
                    .unwrap_or(mine.len());
                let group = &mine[start..end];
                let m = group[group.len() / 2].0;
                let half = (m * 2.0).round() / 2.0;
                let size = match (half - m).abs() <= HALF_POINT * m {
                    true => half,
                    false => m,
                };
                for &(_, k) in group {
                    sizes[k] = size;
                }
                start = end;
            }
        }
        let mut out = Vec::with_capacity(chosen.len());
        for (&(f, face, fit), &size) in chosen.iter().zip(&sizes) {
            let scale = self.sheet.scale;
            let em = size * scale / 1000.0;
            // Each word's face and its glyphs' box in it: the line's, or another of its family's
            // its print matches clearly better.
            let own = (fit.boxes.iter()).map(|&b| (face, b));
            let faces: Vec<(usize, [f32; 4])> = (own.zip(self.word_faces(f, face)))
                .map(|(own, other)| other.unwrap_or(own))
                .collect();
            let starts: Vec<f32> = (f.ink.iter().zip(&faces))
                .map(|(ink, (_, b))| (ink.bbox[0] as f32 - b[0] * em) / scale)
                .collect();
            let baseline = baseline(&f.ink, &fit.boxes, em) / scale;
            let words = (f.ink.iter().enumerate())
                .map(|(j, ink)| {
                    let (word, x, g) = (&ink.text, starts[j], faces[j].0);
                    let face = self.faces[g];
                    let Some(&next) = starts.get(j + 1) else {
                        let text = word.clone();
                        return Word {
                            text,
                            face,
                            x,
                            tz: 100.0,
                            then: 0.0,
                        };
                    };
                    let natural = self.setters[g].width(word, size);
                    let room = next - x - if ink.space { 0.1 * size } else { 0.0 };
                    let tz = match natural > room {
                        true => (100.0 * room / natural).max(NARROWEST),
                        false => 100.0,
                    };
                    // From the end of its space, when it has one, to where the next word starts.
                    let wide = tz / 100.0;
                    let text = match ink.space {
                        true => format!("{word} "),
                        false => word.clone(),
                    };
                    let end = x + self.setters[g].width(&text, size) * wide;
                    let then = (next - end) * 1000.0 / (size * wide);
                    Word {
                        text,
                        face,
                        x,
                        tz,
                        then,
                    }
                })
                .collect();
            out.push(Written {
                lines: f.lines.clone(),
                face: self.faces[face],
                size,
                colour: colour(f.rgb),
                baseline,
                words,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`extreme`] and [`widened`] give what looking at each pixel's neighbours does, on
    /// greys picked at random, sizes not a multiple of the window, and windows wider than them.
    #[test]
    fn running_extremes_are_each_pixels_neighbours() {
        let (w, h) = (37, 23);
        let v: Vec<u8> = (0..w * h)
            .map(|i| ((i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as u8)
            .collect();
        for by in [1, 2, 5, 30] {
            for light in [true, false] {
                let got = extreme(&v, w, by, light);
                let v = &v;
                for y in 0..h {
                    for x in 0..w {
                        let near = (y.saturating_sub(by)..(y + by + 1).min(h)).flat_map(|yy| {
                            (x.saturating_sub(by)..(x + by + 1).min(w))
                                .map(move |xx| v[yy * w + xx])
                        });
                        let want = match light {
                            true => near.max(),
                            false => near.min(),
                        };
                        assert_eq!(Some(got[y * w + x]), want, "{x}, {y} within {by}, {light}");
                    }
                }
            }
            let mask: Vec<bool> = v.iter().map(|&g| g < 20).collect();
            let got = widened(&mask, w, by);
            for y in 0..h {
                for x in 0..w {
                    let want =
                        (x.saturating_sub(by)..(x + by + 1).min(w)).any(|xx| mask[y * w + xx]);
                    assert_eq!(got[y * w + x], want, "{x}, {y} widened by {by}");
                }
            }
        }
    }

    /// [`Sheet::only_papers`]: a line of two words, black bars 3 pixels wide every 10, takes a
    /// highlight behind its second word, its words' papers 255 and 193, and a faint screen of
    /// grey 240 every fourth column, but not a screen of 225, the papers judged white round
    /// each word (#351: the run's patterned forms, a security pattern's waves, wrote three
    /// lines over it without this, the pattern filled white round them).
    #[test]
    fn a_line_holds_only_its_words_papers() {
        let (w, h) = (200u32, 40u32);
        let sheet = |grey: &dyn Fn(u32, u32) -> u8| {
            let bar = |x: u32, y: u32| {
                let word = (20..63).contains(&x) || (110..153).contains(&x);
                word && (x - 20) % 10 < 3 && (10..30).contains(&y)
            };
            Sheet {
                grey: GrayImage::from_fn(w, h, |x, y| match bar(x, y) {
                    true => Luma([0]),
                    false => Luma([grey(x, y)]),
                }),
                ink: GrayImage::from_fn(w, h, |x, y| Luma([if bar(x, y) { 0 } else { 255 }])),
                rgba: vec![0; (w * h * 4) as usize],
                scale: 1.0,
                slope: 0.0,
                middle: 0.0,
            }
        };
        let holds = |s: &Sheet, papers: &[u8]| {
            let ink = InkMap {
                page: &s.ink,
                own: None,
            };
            s.only_papers(&ink, [15, 8, 158, 32], papers).is_ok()
        };
        let on = |x: u32, y: u32| (100..160).contains(&x) && (5..35).contains(&y);
        let highlight = sheet(&|x, y| if on(x, y) { 193 } else { 255 });
        assert!(holds(&highlight, &[255, 193]), "a highlight");
        assert!(!holds(&highlight, &[255, 255]), "not a word's paper");
        let screen = |g: u8| sheet(&move |x, _| if x % 4 == 0 { g } else { 255 });
        assert!(holds(&screen(240), &[255, 255]), "a faint screen");
        assert!(!holds(&screen(225), &[255, 255]), "a screen");
    }

    /// [`Sheet::own_ink`] is for print on a tint: thin strokes on a flat 50% band have it,
    /// smeared strokes on white wider than its closing don't, their edges' background mid-grey
    /// beside their dark middles (#351: a fax's bold print, 82562350 of FUNSD, matched
    /// otherwise, "CONFIDENTIALITY NOTE" written slanted).
    #[test]
    fn own_ink_is_for_a_tint_not_smeared_strokes() {
        let (w, h) = (200u32, 60u32);
        let sheet = |grey: &dyn Fn(u32, u32) -> u8| Sheet {
            grey: GrayImage::from_fn(w, h, |x, y| Luma([grey(x, y)])),
            ink: GrayImage::new(w, h),
            rgba: vec![0; (w * h * 4) as usize],
            scale: 1.0,
            slope: 0.0,
            middle: 0.0,
        };
        let rows = |y: u32| (15..45).contains(&y);
        // A stroke 8 wide, its edges fading to white over 6, every 40.
        let smeared = sheet(&|x, y| {
            let off = (x % 40).abs_diff(20);
            match (rows(y), off) {
                (true, 0..=4) => 20,
                (true, 5..=10) => (20 + (off - 4) * 235 / 6) as u8,
                _ => 255,
            }
        });
        assert!(smeared.own_ink([0, 0, 200, 60], 30.0).is_none(), "smeared");
        let band = sheet(&|x, y| if rows(y) && x % 12 < 3 { 20 } else { 128 });
        assert!(band.own_ink([0, 0, 200, 60], 30.0).is_some(), "a band");
    }

    /// [`faces_along`]: a word or run changes face where its print matches the other better
    /// by more than a change costs, twice that in the middle of a line, and it has three
    /// characters or more (#370). The scores are as bold labels' and figures' were on the
    /// weights page and on #349's sheets of other typefaces.
    #[test]
    fn a_line_changes_face_where_its_print_says_so() {
        let along = |own: &[f32], other: &[Option<f32>], chars: &[usize]| {
            let others: Vec<Vec<Option<f32>>> = other.iter().map(|&x| vec![x]).collect();
            faces_along(own, &others, chars)
        };
        // A bold label before its value, and bold words at the end.
        let got = along(&[0.78, 0.92, 0.89], &[Some(0.96), None, None], &[5, 8, 8]);
        assert_eq!(got, [Some(0), None, None], "a label");
        let got = along(
            &[0.90, 0.74, 0.78],
            &[None, Some(0.96), Some(0.94)],
            &[4, 4, 5],
        );
        assert_eq!(got, [None, Some(0), Some(0)], "bold at the end");
        // A word at the end only a little better, alone and in a run.
        let got = along(&[0.90, 0.84], &[None, Some(0.90)], &[4, 4]);
        assert_eq!(got, [None, None], "a little better");
        let got = along(
            &[0.90, 0.84, 0.84],
            &[None, Some(0.90), Some(0.90)],
            &[4, 4, 4],
        );
        assert_eq!(got, [None, Some(0), Some(0)], "a run a little better");
        // In the middle, a word must be better by twice as much.
        let got = along(&[0.9, 0.75, 0.9], &[None, Some(0.9), None], &[5, 5, 5]);
        assert_eq!(got, [None; 3], "in the middle");
        let got = along(&[0.9, 0.65, 0.9], &[None, Some(0.9), None], &[5, 5, 5]);
        assert_eq!(got, [None, Some(0), None], "in the middle, much better");
        // A figure is too little print.
        let got = along(&[0.9, 0.59, 0.9], &[None, Some(0.9), None], &[5, 2, 5]);
        assert_eq!(got, [None; 3], "a figure");
        // A whole line matching another face better word by word, as print in a font not on
        // the computer; and of two other faces, the better.
        let got = along(&[0.78, 0.74], &[Some(0.89), Some(0.88)], &[3, 4]);
        assert_eq!(got, [Some(0), Some(0)], "the whole line");
        let others = [vec![Some(0.85), Some(0.95)], vec![None, None]];
        assert_eq!(
            faces_along(&[0.7, 0.9], &others, &[6, 5]),
            [Some(1), None],
            "two others"
        );
        assert!(faces_along(&[], &[], &[]).is_empty(), "no words");
    }

    /// Chinese, Japanese and Korean are written in the fonts installed: refused where none
    /// has them, naming a font for the text's language, and in the standard fonts only.
    #[test]
    fn cjk_refused_where_no_font_has_it() {
        let none = |_: char| false;
        let all = |_: char| true;
        let korean = Language::Korean.suggestion();
        let why = format!("no font on this computer has \"한국어\", such as {korean}");
        assert_eq!(
            unwritable("한국어", EditableFonts::Any, None, &none).as_deref(),
            Some(&*why)
        );
        assert_eq!(unwritable("한국어", EditableFonts::Any, None, &all), None);
        assert_eq!(
            unwritable("한국어", EditableFonts::Standard, None, &all).as_deref(),
            Some("it has \"한국어\", which Liberation's fonts don't have")
        );
        // Only what no font has, the language from the document's.
        let chinese = Language::SimplifiedChinese.suggestion();
        let why = format!("no font on this computer has \"东\", such as {chinese}");
        let not_east = |c: char| c != '东';
        assert_eq!(
            unwritable("东京 Ω", EditableFonts::Any, Some("zh-CN"), &not_east).as_deref(),
            Some(&*why)
        );
        assert_eq!(unwritable("Ω and é", EditableFonts::Any, None, &none), None);
    }

    /// Pixels filling columns `x0..x1` of rows 0 to 20, but those `thin`, which only row 10
    /// fills.
    fn block(x0: usize, x1: usize, thin: &[usize]) -> Vec<(usize, usize)> {
        (x0..x1)
            .flat_map(|x| match thin.contains(&x) {
                true => vec![(x, 10)],
                false => (0..20).map(|y| (x, y)).collect(),
            })
            .collect()
    }

    /// A word of Chinese, Japanese or Korean is cut at the gaps between its characters, else
    /// through the least ink near where they end; a half-width character takes half an em.
    #[test]
    fn cjk_words_are_cut_into_characters() {
        let cuts = |text: &str, px: &[(usize, usize)]| -> Vec<(String, usize, usize)> {
            (characters(text, px).into_iter())
                .map(|(t, px)| {
                    let x0 = px.iter().map(|p| p.0).min().unwrap();
                    let x1 = px.iter().map(|p| p.0 + 1).max().unwrap();
                    (t, x0, x1)
                })
                .collect()
        };
        let units = |u: &[(&str, usize, usize)]| -> Vec<(String, usize, usize)> {
            u.iter().map(|&(t, a, b)| (t.to_string(), a, b)).collect()
        };
        // Apart, the first narrower than an em, so the even cut would be inside it.
        let px = [block(0, 16, &[]), block(18, 40, &[])].concat();
        assert_eq!(cuts("东京", &px), units(&[("东", 0, 16), ("京", 18, 40)]));
        // Touching, joined by a thin stroke a little off the middle.
        let px = block(0, 40, &[17]);
        assert_eq!(cuts("中国", &px), units(&[("中", 0, 18), ("国", 18, 40)]));
        // A character of two parts apart, before a full stop whose ink is a fifth of its em.
        let px = [
            block(0, 18, &[]),
            block(20, 27, &[]),
            block(30, 38, &[]),
            block(40, 44, &[]),
        ]
        .concat();
        assert_eq!(
            cuts("港時。", &px),
            units(&[("港", 0, 18), ("時", 20, 38), ("。", 40, 44)])
        );
        // Digits half an em.
        let px = [block(0, 9, &[]), block(10, 19, &[]), block(20, 40, &[])].concat();
        assert_eq!(
            cuts("12年", &px),
            units(&[("1", 0, 9), ("2", 10, 19), ("年", 20, 40)])
        );
        // One character, or too narrow to cut: as it is.
        assert_eq!(cuts("年", &px), units(&[("年", 0, 40)]));
        assert_eq!(cuts("东京", &block(0, 1, &[])), units(&[("东京", 0, 1)]));
    }

    /// [`Sheet::find_lines`] ends: four pages of lettered rows, a line in Chinese, Japanese or
    /// Korean every four, each looked at 25 times over at once on eight threads of their own
    /// (#410: a page's slope was measured on rayon's threads as the first such line needed it,
    /// and one of them, waiting in the measure, took up the look for another such line, which
    /// waited for the measure that thread was making: every thread stopped, as the tests' runs
    /// on Windows did now and then. This test stopped so in each of ten runs, within 30 of its
    /// 100 looks).
    #[test]
    fn lines_are_found_while_the_slope_is_measured() {
        let (w, h) = (850, 700);
        // Letters 22 by 30 pixels every 40 across, in rows every 60 down; a line a row, of five
        // words of three letters.
        let letters = |x: u32, y: u32| Luma([if x % 40 < 22 && y % 60 < 30 { 0 } else { 255 }]);
        let line = |i: usize| {
            let y = 60.0 * i as f32;
            let words = (0..5).map(|k| {
                let x = 160.0 * k as f32;
                ("东京".to_string(), [x, y, x + 102.0, y + 30.0])
            });
            Line {
                text: "东京".into(),
                key: (i.to_string(), (0, 0)),
                words: words.collect(),
                cjk: i.is_multiple_of(4),
                why: None,
                uncertain: 0,
                asked: true,
            }
        };
        let pic = Pic {
            name: b"Im0".to_vec(),
            id: (2, 0),
            ctm: [w as f32, 0.0, 0.0, h as f32, 0.0, 0.0],
        };
        let plan = std::sync::Arc::new(Plan {
            p: 0,
            id: (1, 0),
            to_shown: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            lines: (0..11).map(line).collect(),
            drawn: vec![Drawn {
                bbox: [0.0, 0.0, w as f32, h as f32],
                pic: Ok(pic),
            }],
            spaces: Dictionary::new(),
            cjk: String::new(),
            text: String::new(),
            tilting: Tilting::Level,
        });
        let pool = rayon::ThreadPoolBuilder::new().num_threads(8).build();
        let pool = std::sync::Arc::new(pool.expect("eight threads"));
        let (done, ended) = std::sync::mpsc::channel();
        for _ in 0..4 {
            let (pool, plan, done) = (pool.clone(), plan.clone(), done.clone());
            std::thread::spawn(move || {
                for _ in 0..25 {
                    let mut sheet = Sheet {
                        grey: GrayImage::from_fn(w, h, letters),
                        ink: GrayImage::from_fn(w, h, letters),
                        rgba: vec![255; (w * h * 4) as usize],
                        scale: 1.0,
                        slope: 0.0,
                        middle: w as f32 / 2.0,
                    };
                    let found = pool.install(|| sheet.find_lines(&plan));
                    done.send(found.len()).expect("the test waits");
                }
            });
        }
        drop(done);
        for _ in 0..4 * 25 {
            let found = ended.recv_timeout(std::time::Duration::from_secs(60));
            assert_eq!(found, Ok(11), "every thread stopped");
        }
    }
}
