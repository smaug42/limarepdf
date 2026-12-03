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
use crate::layout::{Pen, SetIn, Setter};
use crate::matrix::{self as mx, M};
use crate::objects::{ordered_words, Obj, ObjectKind, Parsed, Reading, TextData};
use crate::ocr::{luma, MAX_SIDE, OCR_DPI};
use crate::ocr_fonts::{profiles, shortlist, Profiles};
use crate::overlay::FONT_PREFIX;
use crate::redact_img::{decode_scan, encode_scan, Samples};
use crate::scan::binarise;
use crate::{render, Family, FontChoice, Ocr, OcrResult, Pdf, Result};
use anyhow::bail;
use hayro::hayro_syntax::Pdf as HPdf;
use image::GrayImage;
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
/// How far apart lines in one face may be in size, as a share, and be written at one size: a
/// paragraph's lines.
const SAME_SIZE: f32 = 0.04;
/// How far a size may be from a half point, as a share, and be written at it.
const HALF_POINT: f32 = 0.03;
/// Most the greys of the paper round a line may spread, from its lightest tenth to its darkest
/// tenth, for its print to be filled with them.
const PLAIN: u8 = 40;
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
    /// The text of the lines that may be written, for setting it.
    text: String,
}

/// A recognised line: its text, its words with their boxes in displayed-page points, left to
/// right, and why it can't be written, when it can't.
struct Line {
    text: String,
    key: Key,
    words: Vec<(String, [f32; 4])>,
    why: Option<String>,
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
/// in [`Plan::lines`]), and each picture written again: its name, its object and the new one.
struct Done {
    written: Vec<Written>,
    left: Vec<(usize, String)>,
    pictures: Vec<(Vec<u8>, ObjectId, Stream)>,
}

/// A line written: which recognised lines it is (one, or a row's pieces, left to right), its
/// face, size and colour (an operator), its baseline from the page's top, in points, and its
/// words, each with where it starts, in points, how wide it is written, in percent, and the
/// move after its space to where the next starts, in thousandths of an em.
struct Written {
    lines: Vec<usize>,
    face: FontChoice,
    size: f32,
    colour: String,
    baseline: f32,
    words: Vec<(String, f32, f32, f32)>,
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
        let asked: Vec<usize> = pages.iter().copied().filter(|&p| once.insert(p)).collect();
        self.atomically(|pdf| pdf.make_editable(&asked, ocr, fonts))
    }

    fn make_editable(
        &mut self,
        asked: &[usize],
        ocr: &Ocr,
        fonts: EditableFonts,
    ) -> Result<Vec<(usize, OcrResult)>> {
        let ids = self.page_ids();
        let mut out: HashMap<usize, OcrResult> = HashMap::new();
        let read = |pdf: &Pdf, id| {
            (pdf.parse_page_of(id)).is_ok_and(|p| p.text_lines().any(|t| t.recognised()))
        };
        let unread: Vec<usize> = (asked.iter().copied())
            .filter(|&p| !read(self, ids[p]))
            .collect();
        if !unread.is_empty() {
            for (p, r) in self.ocr_pages(&unread, ocr)? {
                if !matches!(r, OcrResult::Added { .. }) {
                    out.insert(p, r);
                }
            }
        }
        let mut plans = Vec::new();
        let left: Vec<usize> = asked
            .iter()
            .copied()
            .filter(|p| !out.contains_key(p))
            .collect();
        for p in left {
            match self.editable_plan(p, ids[p]) {
                Ok(plan) => plans.push(plan),
                Err(why) => {
                    out.insert(p, OcrResult::Skipped(why));
                }
            }
        }
        let lang = self.language();
        let hp = render::load(self.drawing_snapshot()?, None)?;
        let doc = &self.doc;
        // Profiled here, not on the pages' threads: the first time takes every core.
        let others = (fonts == EditableFonts::Any && !plans.is_empty()).then(|| profiles(&FACES));
        let done: Vec<std::result::Result<Done, String>> = (plans.par_iter())
            .map(|plan| convert_page(doc, &hp, plan, lang.as_deref(), others.as_deref()))
            .collect();

        // The recognised lines written taken off and the pictures pointed at, page by page.
        let mut kept: Vec<(&Plan, Done)> = Vec::new();
        let mut old = Vec::new();
        for (plan, done) in plans.iter().zip(done) {
            let mut done = match done {
                Ok(d) => d,
                Err(why) => {
                    out.insert(plan.p, OcrResult::Skipped(why));
                    continue;
                }
            };
            if done.written.is_empty() {
                out.insert(plan.p, outcome(plan, &[], done.left));
                continue;
            }
            let keys: HashSet<&Key> = (done.written.iter())
                .flat_map(|w| w.lines.iter().map(|&l| &plan.lines[l].key))
                .collect();
            match self.stripped(plan.id, &|t: &TextData| keys.contains(&key(t))) {
                Ok(Some(s)) => self.put_stripped(plan.id, s)?,
                Ok(None) => {
                    let why = "its recognised text wasn't found again".to_string();
                    out.insert(plan.p, OcrResult::Skipped(why));
                    continue;
                }
                Err(why) => {
                    out.insert(plan.p, OcrResult::Skipped(why));
                    continue;
                }
            }
            for (name, was, s) in std::mem::take(&mut done.pictures) {
                let to = self.doc.add_object(Object::Stream(s));
                self.point_image(plan.p, plan.id, &name, to)?;
                old.push(was);
            }
            kept.push((plan, done));
        }

        // One pen a face for every page's words: each word, with the space after it but the
        // line's last, written where its print starts.
        let mut faces: Vec<FontChoice> = Vec::new();
        let mut words: Vec<Vec<String>> = Vec::new();
        for (_, done) in &kept {
            for w in &done.written {
                let f = match faces.iter().position(|&f| f == w.face) {
                    Some(f) => f,
                    None => {
                        faces.push(w.face);
                        words.push(Vec::new());
                        faces.len() - 1
                    }
                };
                let last = w.words.len() - 1;
                for (j, (text, ..)) in w.words.iter().enumerate() {
                    words[f].push(match j == last {
                        true => text.clone(),
                        false => format!("{text} "),
                    });
                }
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
            for w in &done.written {
                let f = pen_of(w.face);
                if let Entry::Vacant(e) = names.entry(f) {
                    e.insert(self.font_names(plan.id, FONT_PREFIX, pens[f].fonts())?);
                }
            }
            let mut s = format!(
                "q\n{:.5} {:.5} {:.5} {:.5} {:.3} {:.3} cm\n",
                m[0], m[1], m[2], m[3], m[4], m[5]
            );
            for w in &done.written {
                let f = pen_of(w.face);
                let (pen, Some(names)) = (&pens[f], names.get(&f)) else {
                    continue;
                };
                let _ = writeln!(s, "BT 0 Tr {} /{} {:.2} Tf", w.colour, names[0], w.size);
                for (_, x, tz, then) in &w.words {
                    let shows = pen.content_then(next[f], w.size, names, *then);
                    next[f] += 1;
                    let y = vh - w.baseline;
                    let _ = writeln!(
                        s,
                        "{tz:.1} Tz 1 0 0 1 {x:.2} {y:.2} Tm {}",
                        shows.trim_end()
                    );
                }
                s.push_str("ET\n");
            }
            s.push_str("Q\n");
            self.wrap_contents(plan.id, None, Some(s.into_bytes()))?;
            out.insert(plan.p, outcome(plan, &done.written, done.left.clone()));
        }

        // A picture nothing draws now goes; one another page draws stays there.
        let live: HashSet<ObjectId> = self.doc.traverse_objects(|_| {}).into_iter().collect();
        for was in old {
            if !live.contains(&was) {
                self.doc.objects.remove(&was);
            }
        }
        Ok((asked.iter())
            .filter_map(|&p| Some((p, out.remove(&p)?)))
            .collect())
    }

    /// What page `p`, the object `id`, has to make editable: its recognised lines, each with
    /// why it can't be written when it can't, and the pictures it draws. Why not, when it has
    /// no recognised text.
    fn editable_plan(&self, p: usize, id: ObjectId) -> std::result::Result<Plan, String> {
        let parsed = (self.parse_page_of(id)).map_err(|e| format!("cannot read the page: {e}"))?;
        let to_shown = self.to_shown(id)?;
        let recognised: Vec<&TextData> = (parsed.text_lines())
            .filter(|t| t.recognised() && !t.text.trim().is_empty())
            .collect();
        if recognised.is_empty() {
            return Err("the page has no recognised text".into());
        }
        let mut words: Vec<Vec<(String, [f32; 4])>> = vec![Vec::new(); recognised.len()];
        for (w, li, _) in ordered_words(&recognised, to_shown, Reading::Drawn) {
            if !w.text.trim().is_empty() {
                words[li].push((w.text, w.bbox));
            }
        }
        let mut lines = Vec::with_capacity(recognised.len());
        let mut text = String::new();
        for (t, mut words) in recognised.iter().zip(words) {
            words.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
            let why = refusal(t, &words, to_shown);
            if why.is_none() {
                text.push_str(t.text.trim());
                text.push(' ');
            }
            lines.push(Line {
                text: t.text.trim().to_string(),
                key: key(t),
                words,
                why,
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
            text,
        })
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

/// Why the recognised line `t`, its `words` found on the page, can't be written, when it
/// can't: before its print is looked at.
fn refusal(t: &TextData, words: &[(String, [f32; 4])], to_shown: M) -> Option<String> {
    if t.vertical {
        return Some("it runs down the page".into());
    }
    let (x, y) = t.dir;
    let across = to_shown[0] * x + to_shown[2] * y;
    let down = to_shown[1] * x + to_shown[3] * y;
    if t.flipped || across <= 0.0 || down.abs() > 0.05 * across {
        return Some("it doesn't run across the page".into());
    }
    let unique = |keep: &dyn Fn(char) -> bool| {
        let mut s = String::new();
        for c in t.text.chars().filter(|&c| keep(c)) {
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
    let sans = Face::liberation(FontChoice::default());
    let missing = unique(&|c: char| !c.is_whitespace() && !sans.covers(c));
    if !missing.is_empty() {
        return Some(format!(
            "it has {}, which Liberation's fonts don't have",
            named(&missing)
        ));
    }
    words.is_empty().then(|| NOT_FOUND.into())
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

/// A page as recognition draws it, in pixels: grey, black and white ([`binarise`]: 0 black)
/// and in colour, at `scale` pixels a point, with the faces its print is matched against,
/// Liberation's ([`FACES`]) first, and a setter each for its text.
struct Page {
    grey: GrayImage,
    ink: GrayImage,
    rgba: Vec<u8>,
    scale: f32,
    faces: Vec<FontChoice>,
    setters: Vec<Setter>,
    outlines: Outlines,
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

/// A word's print: its pixels darker than halfway from the paper to the ink, as a mask over
/// their box (x0, y0, x1, y1), and how many.
#[derive(Clone)]
struct WordInk {
    bbox: [usize; 4],
    mask: Vec<bool>,
    n: usize,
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
/// ([`Plan::drawn`]), the places of the paper round it, its colour (red, green and blue out of
/// 255), its pixels to take out, its words' print, and how it matches each face, the best of
/// them `best`.
struct Found {
    lines: Vec<usize>,
    pic: usize,
    paper_at: Vec<(usize, usize)>,
    rgb: [f32; 3],
    removal: Vec<(usize, usize)>,
    ink: Vec<WordInk>,
    fits: Vec<Option<Fit>>,
    best: usize,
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
/// matches closely enough ([`CLOSE`]); a standard font's ([`FACES`], first) where it matches
/// about as well ([`COMMON`]).
fn closest(fits: &[Option<Fit>]) -> Option<usize> {
    let best_of = |r: std::ops::Range<usize>| {
        r.filter_map(|f| Some((f, fits[f].as_ref()?.score)))
            .reduce(|a, b| if b.1 > a.1 { b } else { a })
    };
    let best = best_of(0..fits.len()).filter(|b| b.1 >= CLOSE)?;
    match best_of(0..FACES.len().min(fits.len())) {
        Some(s) if s.1 >= CLOSE && s.1 >= best.1 - COMMON => Some(s.0),
        _ => Some(best.0),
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
/// and matched, against Liberation's faces and those of `others` it is nearest, taken out of
/// its picture, and the lines written at one size a paragraph.
fn convert_page(
    doc: &Document,
    hp: &HPdf,
    plan: &Plan,
    lang: Option<&str>,
    others: Option<&Profiles>,
) -> std::result::Result<Done, String> {
    let r = render::Renderer::new(hp);
    let unread = |e: anyhow::Error| format!("cannot draw the page: {e}");
    let (w, h) = r.page_size(plan.p).map_err(unread)?;
    let scale = (OCR_DPI / 72.0).min(MAX_SIDE / w.max(h).max(1.0));
    let bitmap = r.render(plan.p, scale).map_err(unread)?;
    let rgba = bitmap.rgba.clone();
    let grey = luma(bitmap).map_err(unread)?;
    let mut page = Page {
        ink: binarise(&grey),
        grey,
        rgba,
        scale,
        faces: FACES.to_vec(),
        setters: FACES.map(|f| Setter::new(f, &plan.text, lang)).into(),
        outlines: Outlines::default(),
    };
    let mut left = Vec::new();
    let mut prints = Vec::new();
    for (li, line) in plan.lines.iter().enumerate() {
        if line.why.is_some() {
            continue;
        }
        match page.find(plan, li) {
            Ok(f) => prints.push(f),
            Err(why) => left.push((li, why)),
        }
    }
    // The faces nearest the page's print matched too.
    if let Some(others) = others {
        let lines: Vec<Vec<(&str, [usize; 4])>> = (prints.iter())
            .map(|f| {
                let words = f.lines.iter().flat_map(|&l| &plan.lines[l].words);
                let boxes = f.ink.iter().map(|i| i.bbox);
                words.map(|w| w.0.as_str()).zip(boxes).collect()
            })
            .collect();
        for f in shortlist(others, &lines) {
            page.faces.push(f);
            page.setters.push(Setter::new(f, &plan.text, lang));
        }
    }
    let mut found = Vec::new();
    for mut f in prints {
        let line = &plan.lines[f.lines[0]];
        f.fits = (0..page.faces.len())
            .map(|k| page.fit(k, line, &f.ink))
            .collect();
        match closest(&f.fits) {
            Some(best) => {
                f.best = best;
                found.push(f);
            }
            None => left.push((f.lines[0], UNMATCHED.into())),
        }
    }
    let found = page.joined(plan, found);

    // Each picture's lines' print taken out.
    let mut by_picture: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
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
        match take_out(doc, plan, pic, &page, &lines) {
            Ok((s, refused)) => {
                for (k, why) in refused {
                    refuse(k, &why, &mut left);
                }
                if let Some(s) = s {
                    pictures.push((pic.name.clone(), pic.id, s));
                }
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
        written: page.written(plan, &found),
        left,
        pictures,
    })
}

/// A picture written again, when it was, and the lines whose print isn't in it, with why; or
/// why the picture can't be changed.
type TakenOut = std::result::Result<(Option<Stream>, Vec<(usize, String)>), String>;

/// Each of `lines`' print (with its place among the page's lines found) taken out of the
/// picture `pic` and filled with the paper round it, in the picture's own samples: the
/// picture written again, when any was, and the lines whose print isn't in it, with why. Why
/// not, when the picture can't be read or written again.
fn take_out(
    doc: &Document,
    plan: &Plan,
    pic: &Pic,
    page: &Page,
    lines: &[(usize, &Found)],
) -> TakenOut {
    let s = (doc.get_object(pic.id))
        .and_then(Object::as_stream)
        .map_err(|_| "it can't be read")?;
    let mut px = decode_scan(doc, s, &plan.spaces)?;
    let (w, h, n) = (px.w, px.h, px.n);
    let unit = [1.0 / w as f32, 0.0, 0.0, -1.0 / h as f32, 0.0, 1.0];
    let to_px = mx::mul(
        mx::mul(mx::mul(unit, pic.ctm), plan.to_shown),
        [page.scale, 0.0, 0.0, page.scale, 0.0, 0.0],
    );
    let from_px = mx::inv(to_px).ok_or("the picture is drawn with no size")?;
    // Samples that are codes, not amounts: an indexed picture's, or a few bits'.
    let codes = px.bpc < 8 || indexed(doc, s, &plan.spaces);
    let top = ((1u32 << px.bpc) - 1) as f32;
    let sample_at = |x: usize, y: usize| {
        let (sx, sy) = mx::apply(from_px, x as f32 + 0.5, y as f32 + 0.5);
        let inside = sx >= 0.0 && sy >= 0.0 && (sx as usize) < w && (sy as usize) < h;
        inside.then_some((sx as usize, sy as usize))
    };
    let (pw, ph) = (page.grey.width() as usize, page.grey.height() as usize);
    let mut refused = Vec::new();
    let mut changed = false;
    for &(k, f) in lines {
        let tuple = |px: &Samples, (sx, sy): (usize, usize)| -> Vec<u16> {
            (0..n).map(|c| px.sample(sx, sy, c)).collect()
        };
        // The paper's colour in the picture: each component's middle, or the commonest
        // tuple of codes.
        let at: Vec<(usize, usize)> = (f.paper_at.iter())
            .filter_map(|&(x, y)| sample_at(x, y))
            .collect();
        if at.is_empty() {
            refused.push((k, NOT_IN_PICTURE.to_string()));
            continue;
        }
        let paper: Vec<u16> = match codes {
            true => {
                let mut seen: HashMap<Vec<u16>, usize> = HashMap::new();
                for &p in &at {
                    *seen.entry(tuple(&px, p)).or_default() += 1;
                }
                let most = seen
                    .into_iter()
                    .max_by_key(|(t, c)| (*c, std::cmp::Reverse(t.clone())));
                most.map(|(t, _)| t).unwrap_or_default()
            }
            false => (0..n)
                .map(|c| {
                    let mut v: Vec<u16> = at.iter().map(|&(sx, sy)| px.sample(sx, sy, c)).collect();
                    v.sort_unstable();
                    v[v.len() / 2]
                })
                .collect(),
        };
        // Its print is in the picture when most of it differs there from the paper.
        let step = f.removal.len().div_ceil(SAMPLED).max(1);
        let (mut all, mut differ) = (0, 0);
        for &(x, y) in f.removal.iter().step_by(step) {
            let Some(p) = sample_at(x, y) else {
                continue;
            };
            all += 1;
            let t = tuple(&px, p);
            let off = match codes {
                true => t != paper,
                false => {
                    (t.iter().zip(&paper)).any(|(&v, &p)| (v as f32 - p as f32).abs() > 0.25 * top)
                }
            };
            differ += off as usize;
        }
        if all == 0 || 2 * differ < all {
            refused.push((k, NOT_IN_PICTURE.to_string()));
            continue;
        }
        // Every sample over its print, or partly over it, given the paper's colour.
        let g = 2 + (to_px[0].hypot(to_px[1]).max(to_px[2].hypot(to_px[3])) / 2.0).ceil() as usize;
        let b = f
            .removal
            .iter()
            .fold([usize::MAX, usize::MAX, 0, 0], |b, &(x, y)| {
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
        for &(x, y) in &f.removal {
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
                if mask[(y as usize - b[1]) * bw + x as usize - b[0]] {
                    for (c, &v) in paper.iter().enumerate() {
                        px.set_sample(sx, sy, c, v);
                    }
                    changed = true;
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

/// What became of page `plan`: `lines` of its lines written, the rest left, with why, in the
/// order they are on it.
fn outcome(plan: &Plan, written: &[Written], mut left: Vec<(usize, String)>) -> OcrResult {
    let refused = plan.lines.iter().enumerate();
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
    OcrResult::Converted {
        lines: written.len(),
        fonts: fonts.into_iter().map(|f| f.0).collect(),
        left,
    }
}

/// The 8-connected pieces of black in `ink` (0 black) inside `r` (x0, y0, x1, y1).
fn pieces(ink: &GrayImage, r: [usize; 4]) -> Vec<Piece> {
    let (w, h) = (r[2].saturating_sub(r[0]), r[3].saturating_sub(r[1]));
    let black = |x: usize, y: usize| ink.get_pixel((r[0] + x) as u32, (r[1] + y) as u32)[0] == 0;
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

impl Page {
    /// The print of line `li` found and matched, or why it can't be written.
    fn find(&mut self, plan: &Plan, li: usize) -> std::result::Result<Found, String> {
        let line = &plan.lines[li];
        let s = self.scale;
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
        let u = union(&mut boxes.iter().copied());
        let h = median(boxes.iter().map(|b| b[3] - b[1]).collect());
        if h < 4.0 {
            return Err("its print is too small to match".into());
        }
        let reach = (0.3 * h).round() as i32;
        let t = (0.25 * h).max(4.0);
        let r = reach as f32;
        let region = self.clamp([u[0] - t, u[1] - t - r, u[2] + t, u[3] + t + r]);
        let (paper, paper_at) = self.paper(region)?;

        // Each word's print: its letters, the pieces of ink whose middles are in its box, moved
        // up or down as far as a third of its height to where most of their ink is, the least
        // when that ties. A word without letters, as a dash, is found by its marks.
        let crop = self.clamp([
            u[0] - 0.3 * h,
            u[1] - 0.8 * h,
            u[2] + 0.3 * h,
            u[3] + 0.8 * h,
        ]);
        let pieces = pieces(&self.ink, crop);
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
            let y = y - dy as f32;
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
        let removal: Vec<(usize, usize)> = (words.iter().flatten())
            .flat_map(|&k| pieces[k].pixels.iter().copied())
            .collect();
        let mut dark: Vec<(u8, usize, usize)> = removal
            .iter()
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
        let mid = (paper as f32 + ink) / 2.0;
        let mut word_ink = Vec::with_capacity(words.len());
        for mine in &words {
            let px: Vec<(usize, usize)> = (mine.iter())
                .flat_map(|&k| pieces[k].pixels.iter().copied())
                .filter(|&(x, y)| (self.grey_at(x, y) as f32) < mid)
                .collect();
            if px.is_empty() {
                return Err(NOT_FOUND.into());
            }
            let b = px
                .iter()
                .fold([usize::MAX, usize::MAX, 0, 0], |b, &(x, y)| {
                    [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)]
                });
            let w = b[2] - b[0];
            let mut mask = vec![false; w * (b[3] - b[1])];
            for &(x, y) in &px {
                mask[(y - b[1]) * w + x - b[0]] = true;
            }
            word_ink.push(WordInk {
                bbox: b,
                mask,
                n: px.len(),
            });
        }

        // Matched once the page's faces are chosen (`convert_page`).
        Ok(Found {
            lines: vec![li],
            pic: d,
            paper_at,
            rgb,
            removal,
            ink: word_ink,
            fits: Vec::new(),
            best: 0,
        })
    }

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
            match nearest.and_then(|r| Some((r, self.join(plan, &rows[r], &f)?))) {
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
                let words = line.words.iter().map(|w| w.1.map(|v| v * self.scale));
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
    fn join(&mut self, plan: &Plan, row: &Found, f: &Found) -> Option<Found> {
        let lines: Vec<usize> = row.lines.iter().chain(&f.lines).copied().collect();
        let words: Vec<(String, [f32; 4])> = (lines.iter())
            .flat_map(|&l| plan.lines[l].words.iter().cloned())
            .collect();
        let line = Line {
            text: words
                .iter()
                .map(|w| w.0.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            key: plan.lines[lines[0]].key.clone(),
            words,
            why: None,
        };
        let ink: Vec<WordInk> = row.ink.iter().chain(&f.ink).cloned().collect();
        let fits: Vec<Option<Fit>> = (0..self.faces.len())
            .map(|k| self.fit(k, &line, &ink))
            .collect();
        let best = closest(&fits)?;
        let (m, n) = (row.weight(), f.weight());
        let rgb = [0, 1, 2].map(|c| (row.rgb[c] * m + f.rgb[c] * n) / (m + n));
        Some(Found {
            lines,
            pic: row.pic,
            paper_at: row.paper_at.iter().chain(&f.paper_at).copied().collect(),
            rgb,
            removal: row.removal.iter().chain(&f.removal).copied().collect(),
            ink,
            fits,
            best,
        })
    }

    /// How `line`'s print, its words' `ink`, matches face `f` (in [`Page::faces`]), the better
    /// of its own glyphs and those LimarePDF draws it with, of those that draw about as much
    /// ink as the print ([`INK`]): `None` when the face can't write it or neither does.
    fn fit(&mut self, f: usize, line: &Line, ink: &[WordInk]) -> Option<Fit> {
        let as_much = |x: &Fit| (1.0 / INK..=INK).contains(&x.heavy);
        let liberation = self.fit_with(f, line, ink, false).filter(as_much);
        let drawn = self.fit_with(f, line, ink, true).filter(as_much);
        match (liberation, drawn) {
            (Some(liberation), Some(drawn)) if drawn.score > liberation.score => Some(drawn),
            (Some(liberation), _) => Some(liberation),
            (None, drawn) => drawn,
        }
    }

    /// How `line`'s print matches face `f` in its own glyphs (Liberation's for a standard
    /// font), or, `drawn`, in those LimarePDF draws: a standard font's own where it is written
    /// in one. `None` when the face can't write it, and `drawn` when it isn't written in a
    /// standard font.
    fn fit_with(&mut self, f: usize, line: &Line, ink: &[WordInk], drawn: bool) -> Option<Fit> {
        let choice = self.faces[f];
        if drawn && !choice.is_standard() {
            return None;
        }
        let face = Face::of(choice).ok()?;
        if !line
            .text
            .chars()
            .all(|c| c.is_whitespace() || face.covers(c))
        {
            return None;
        }
        // Each word's glyphs, where they are set from its start, in thousandths of an em.
        let mut glyphs: Vec<Vec<(Glyph, f32, f32)>> = Vec::with_capacity(line.words.len());
        let mut boxes = Vec::with_capacity(line.words.len());
        let mut standard = false;
        for (word, _) in &line.words {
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
        // three letters or more, when it has them.
        let long: Vec<usize> = (0..ink.len())
            .filter(|&j| line.words[j].0.chars().count() >= 3)
            .collect();
        let sized = match long.is_empty() {
            true => (0..ink.len()).collect(),
            false => long,
        };
        let size = median(
            (sized.iter())
                .map(|&j| {
                    (ink[j].bbox[2] - ink[j].bbox[0]) as f32 * 1000.0 / (boxes[j][2] - boxes[j][0])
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

    /// The paper round a line in `r` (x0, y0, x1, y1): its grey and where it is, the pixels
    /// with no ink within 2; why not when there is too little of it or it isn't plain.
    fn paper(&self, r: [usize; 4]) -> std::result::Result<(u8, Vec<(usize, usize)>), String> {
        let (w, h) = (self.grey.width() as usize, self.grey.height() as usize);
        let e = [
            r[0].saturating_sub(2),
            r[1].saturating_sub(2),
            (r[2] + 2).min(w),
            (r[3] + 2).min(h),
        ];
        let ew = e[2] - e[0];
        let black: Vec<bool> = (0..ew * (e[3] - e[1]))
            .map(|i| {
                self.ink
                    .get_pixel((e[0] + i % ew) as u32, (e[1] + i / ew) as u32)[0]
                    == 0
            })
            .collect();
        let near = grown(&black, ew, 2);
        let (mut greys, mut at) = (Vec::new(), Vec::new());
        for y in r[1]..r[3] {
            for x in r[0]..r[2] {
                if !near[(y - e[1]) * ew + x - e[0]] {
                    greys.push(self.grey_at(x, y));
                    at.push((x, y));
                }
            }
        }
        let n = greys.len();
        if n < 20.max((r[2] - r[0]) * (r[3] - r[1]) / 10) {
            return Err(NOT_PLAIN.into());
        }
        greys.sort_unstable();
        if greys[n * 9 / 10] - greys[n / 10] > PLAIN {
            return Err(NOT_PLAIN.into());
        }
        let step = n.div_ceil(PAPER_PLACES);
        Ok((greys[n / 2], at.into_iter().step_by(step).collect()))
    }

    /// The lines `found` written: in the face most of them are, where another doesn't match
    /// clearly better ([`COMMON`]), at one size for lines of one face whose sizes are close
    /// ([`SAME_SIZE`]), each word from where its print starts, narrowed to end before the
    /// next ([`NARROWEST`]), on the line's baseline.
    fn written(&self, plan: &Plan, found: &[Found]) -> Vec<Written> {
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
                .map(|k| (chosen[k].2.size / self.scale, k))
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
            let em = size * self.scale / 1000.0;
            let starts: Vec<f32> = (f.ink.iter().zip(&fit.boxes))
                .map(|(ink, b)| (ink.bbox[0] as f32 - b[0] * em) / self.scale)
                .collect();
            let baseline = baseline(&f.ink, &fit.boxes, em) / self.scale;
            let all = f.lines.iter().flat_map(|&l| &plan.lines[l].words);
            let words = (all.enumerate())
                .map(|(j, (word, _))| {
                    let x = starts[j];
                    let Some(&next) = starts.get(j + 1) else {
                        return (word.clone(), x, 100.0, 0.0);
                    };
                    let natural = self.setters[face].width(word, size);
                    let room = next - x - 0.1 * size;
                    let tz = match natural > room {
                        true => (100.0 * room / natural).max(NARROWEST),
                        false => 100.0,
                    };
                    // From the end of its space to where the next word starts.
                    let wide = tz / 100.0;
                    let end = x + self.setters[face].width(&format!("{word} "), size) * wide;
                    (word.clone(), x, tz, (next - end) * 1000.0 / (size * wide))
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
