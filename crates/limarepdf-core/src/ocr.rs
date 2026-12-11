//! Text recognition for scanned pages.
//!
//! Words are found with classical image processing (threshold, text lifted off a patterned
//! background by its darker grey, closing of small gaps along rows, connected components)
//! and grouped into lines by ocrs' layout analysis.
//! Each line is read by a PaddleOCR text recognition model (Apache-2.0; see
//! `models/README.md`), run by rten: given the line's picture, the model gives for each
//! step of it (8 pixels across) how likely each character is there, read out as CTC
//! output is (repeats joined, blanks dropped). The model built in reads the languages
//! written in Latin letters, Chinese and Japanese; Korean, Cyrillic, Greek and Arabic are read
//! with their own, a language file the user adds (`ocr_languages.rs`). Arabic is read right to
//! left (`Found::lines`).

use crate::bidi::{self, Class};
use crate::embed::Face;
use crate::fonts::winansi_byte;
use crate::installed_fonts::Language;
use crate::layout::Setter;
use crate::matrix as mx;
use crate::objects::{ordered_words, Reading, TextData};
use crate::overlay::FONT_PREFIX;
use crate::scan::{best_angle, binarise, rotate_onto};
use crate::{render, FontChoice, LanguageFiles, OcrLanguage, Pdf, Result};
use anyhow::{anyhow, bail};
use image::imageops::{self, FilterType};
use image::{GrayImage, Luma};
use lopdf::ObjectId;
use ocrs::{ImageSource, OcrEngine, OcrEngineParams};
use rayon::prelude::*;
use rten::Model;
use rten_imageproc::{BoundingRect, RectF, RotatedRect};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, NdTensorView};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

/// Resolution pages are rendered at for recognition.
pub(crate) const OCR_DPI: f32 = 300.0;
/// Longest side of a rendered page, in pixels, for very large pages.
pub(crate) const MAX_SIDE: f32 = 7000.0;
/// Height of the line pictures the recognition model reads, in pixels.
const LINE_HEIGHT: u32 = 48;
/// Pixels across a line picture per step of the model's output.
const STEP: u32 = 8;
/// Widest line picture read: 120 times its height, longer than any line of a page.
const MAX_WIDTH: u32 = 120 * LINE_HEIGHT;
/// Lines read at once.
const BATCH: usize = 8;

/// How wide a line picture `w` pixels across is read, padded: the first of 320 pixels, then
/// a tenth wider each time, that it fits, in whole steps. The model reads a line a little
/// differently with more padding after it, so a line read beside a much longer one, padded to
/// that one's width, came out differently from the same line read alone (#362). Some padding
/// helps: read with none, Arabic lost letters. Padded a fifth, a short line lost its spaces.
fn padded(w: u32) -> u32 {
    let steps = |wide: f32| (wide.ceil() as u32).div_ceil(STEP) * STEP;
    let mut wide = 320.0;
    while steps(wide) < w {
        wide *= 1.1;
    }
    steps(wide)
}

/// Least height of a line picture, in letter heights: about a line from the top of its
/// capitals to the bottom of its descenders, so a line without them isn't read too large.
const LINE_MIN: f32 = 2.2;

/// Recognised lines of a page and the scale it was rendered at, or why it failed.
type PageRead = std::result::Result<(Upright, f32), String>;

/// What happened to one page.
#[derive(Clone, Debug, PartialEq)]
pub enum OcrResult {
    /// A text layer was added. A page lying on its side or upside down was turned upright
    /// first: `turned` is how far its turn on screen (`/Rotate`) went round, clockwise, in
    /// degrees (0, 90, 180 or 270).
    Added {
        lines: usize,
        words: usize,
        /// How many of its words, or for Chinese and Japanese runs of characters, the model
        /// was unsure of: each marked for checking ([`crate::PageObject::uncertain`]).
        uncertain: usize,
        turned: u16,
        /// How far the page is tilted, in degrees, when that shows: from 2°. Positive means
        /// tilted clockwise (lines run down to the right). Its text is written level, so a
        /// word found near the side of the page is highlighted off its print; straightening
        /// the page mends that: remove its recognised text, optimise it, recognise it again.
        tilted: Option<f32>,
    },
    /// Recognised text was removed: this many lines ([`Pdf::remove_recognised_text`]).
    Removed { lines: usize },
    /// Recognised lines were made ordinary text ([`Pdf::ocr_to_text`]): `lines` of them,
    /// written in the font, size and colour of their print, where it was, and the print
    /// taken out of the scan under them. `fonts`: the families they are written in, as font
    /// lists name them, those of the most lines first. `left`: each line left recognised, its
    /// print kept, as its text and why. `tilt`: how a tilted page was, straightened first or
    /// not; `None` for a level page.
    Converted {
        lines: usize,
        fonts: Vec<String>,
        left: Vec<(String, String)>,
        tilt: Option<Tilt>,
        /// How many words the lines written had marked uncertain, not yet checked
        /// ([`crate::PageObject::uncertain`]): their marks are gone with the recognised text.
        unchecked: usize,
    },
    /// The page was left as it was, for the reason given.
    Skipped(String),
}

/// A tilted page whose text was made editable ([`OcrResult::Converted`]), by how much, in
/// degrees: positive, it is tilted clockwise (its lines run down to the right).
#[derive(Clone, Debug, PartialEq)]
pub enum Tilt {
    /// It was straightened first, as Optimise straightens a scan, its recognised text moved
    /// with its print.
    Straightened(f32),
    /// It was left tilted, for the reason given (the page has text of its own, say): its lines
    /// are written level, and found less often towards its sides.
    Left(f32, String),
}

/// A text recogniser. Loading the model takes a moment, so keep one and reuse it.
pub struct Ocr {
    /// Groups words into lines; it has no models.
    layout: OcrEngine,
    model: Model,
    /// The model's classes that are read, each with the character it writes: none for the
    /// blank, class 0. Classes of characters LimarePDF doesn't read are left out.
    classes: Vec<(usize, Option<char>)>,
    language: OcrLanguage,
}

/// A recognised word and its box in image pixels: left, top, right, bottom.
#[derive(Clone, Debug)]
pub struct OcrWord {
    pub text: String,
    pub bbox: [f32; 4],
    /// How sure the model is of each of its characters, 0 to 1: as of its least sure
    /// character, the same for each, a character as sure as the likeliest step it was read
    /// at; Chinese and Japanese characters, which words run many of together, each as of
    /// itself. Empty when not known: sure.
    pub sure: Vec<f32>,
}

/// How sure the model must be of a recognised character for it not to be pointed out for
/// checking ([`OcrWord::sure`]). Chosen on the whole OCR measure (#353; docs/testing.md):
/// it points out over half the words read wrong (55%) and few of those read right (2.7%),
/// about one in two of the words it points out being wrong.
pub const UNSURE: f32 = 0.7;

impl OcrWord {
    /// The word's text in pieces, each with whether the model is unsure of it: one, or
    /// for Chinese and Japanese characters, runs of those it is sure of and those it isn't.
    pub fn pieces(&self) -> Vec<(String, bool)> {
        let mut pieces: Vec<(String, bool)> = Vec::new();
        for (i, c) in self.text.chars().enumerate() {
            let unsure = self.sure.get(i).is_some_and(|&s| s < UNSURE);
            match pieces.last_mut() {
                Some((p, u)) if *u == unsure => p.push(c),
                _ => pieces.push((c.to_string(), unsure)),
            }
        }
        pieces
    }

    /// The word's [`pieces`](Self::pieces) as recognising text writes them: the space after
    /// it, when `spaced`, on its last piece when the model is sure of that, else a piece of
    /// its own, so a tag holds its word alone and goes with it ([`crate::uncertain`]).
    pub(crate) fn written(&self, spaced: bool) -> Vec<(String, bool)> {
        let mut pieces = self.pieces();
        match pieces.last_mut() {
            Some((p, false)) if spaced => p.push(' '),
            Some((_, true)) if spaced => pieces.push((" ".into(), false)),
            _ => {}
        }
        pieces
    }
}

/// A recognised line of text, words in reading order.
#[derive(Clone, Debug)]
pub struct OcrLine {
    pub words: Vec<OcrWord>,
}

impl OcrLine {
    pub fn text(&self) -> String {
        let words: Vec<&str> = self.words.iter().map(|w| w.text.as_str()).collect();
        words.join(" ")
    }
}

/// The bundled recognition model and its characters, one a line in the order of its
/// classes (Apache-2.0; see `models/README.md`).
static MODEL: &[u8] = include_bytes!("../models/text-recognition.onnx");
static CHARACTERS: &str = include_str!("../models/text-recognition-chars.txt");

/// Whether `c` is read in `language`: a letter, digit or sign of the languages written in
/// Latin letters that the text layer can write, or one of `language`'s own script. Other
/// scripts are left out, so a Latin letter isn't read as the Greek or Cyrillic one that
/// looks the same. So are the rarest Chinese characters (from U+20000) and old Korean
/// letters, which few fonts have: one misread would leave a page's text unwritten.
fn readable(c: char, language: OcrLanguage) -> bool {
    let liberation =
        || winansi_byte(c).is_some() || Face::liberation(FontChoice::default()).covers(c);
    let n = c as u32;
    let latin = matches!(n,
        0x20..=0x7E // ASCII
        | 0xA0..=0x24F // Latin-1, Latin Extended-A and -B
        | 0x1E00..=0x1EFF // Latin Extended Additional
        | 0x2000..=0x206F // General Punctuation
        | 0x20A0..=0x20CF // Currency Symbols
        | 0x2100..=0x214F // Letterlike Symbols
    );
    let han = matches!(n,
        0x3000..=0x303F // CJK Symbols and Punctuation
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF // Han
        | 0xFF00..=0xFF60 | 0xFFE0..=0xFFEF // Full-width forms
    );
    // ① to ⑳, which fonts of Chinese, Japanese and Korean have.
    let circled = matches!(n, 0x2460..=0x2473);
    let own = match language {
        OcrLanguage::Latin => false,
        OcrLanguage::Chinese => han || circled,
        // Hiragana, Katakana, half-width Katakana.
        OcrLanguage::Japanese => han || circled || matches!(n, 0x3040..=0x30FF | 0xFF61..=0xFF9F),
        // Hangul syllables and letters.
        OcrLanguage::Korean => circled || matches!(n, 0xAC00..=0xD7A3 | 0x3131..=0x318E),
        // Cyrillic and Cyrillic Supplement.
        OcrLanguage::Cyrillic => matches!(n, 0x400..=0x52F) && liberation(),
        // Greek, without the Coptic letters in its block.
        OcrLanguage::Greek => matches!(n, 0x370..=0x3E1 | 0x3F0..=0x3FF) && liberation(),
        // Arabic and Arabic Supplement, where a font installed has them: not the forms letters
        // take joined (presentation forms), which would copy as themselves.
        OcrLanguage::Arabic => matches!(n, 0x600..=0x6FF | 0x750..=0x77F) && layer_writes(c),
    };
    own || latin && liberation()
}

/// Whether `language` is written in square characters (Han, kana, Hangul), each about a
/// line high, rather than in letters most of which are an x-height high.
fn square(language: OcrLanguage) -> bool {
    match language {
        OcrLanguage::Chinese | OcrLanguage::Japanese | OcrLanguage::Korean => true,
        OcrLanguage::Latin | OcrLanguage::Cyrillic | OcrLanguage::Greek | OcrLanguage::Arabic => {
            false
        }
    }
}

/// How much wider than its height makes it a line of `language` is read. The model reads
/// about a character a step: Arabic's letters, joined, are narrow, and at their own width it
/// left letters out of a long line, most of them at the 48 pixels a line of 12 pt is read at.
fn widened(language: OcrLanguage) -> f32 {
    match language {
        OcrLanguage::Arabic => 1.5,
        OcrLanguage::Latin
        | OcrLanguage::Cyrillic
        | OcrLanguage::Greek
        | OcrLanguage::Chinese
        | OcrLanguage::Japanese
        | OcrLanguage::Korean => 1.0,
    }
}

/// Whether the words found in a line of `language` that no letter was read in are read again
/// alone ([`Ocr::reread`]): read as part of an Arabic line, the model leaves out numbers in
/// Western digits, or some of their digits, which it reads in a picture of their own.
fn rereads(language: OcrLanguage) -> bool {
    match language {
        OcrLanguage::Arabic => true,
        OcrLanguage::Latin
        | OcrLanguage::Cyrillic
        | OcrLanguage::Greek
        | OcrLanguage::Chinese
        | OcrLanguage::Japanese
        | OcrLanguage::Korean => false,
    }
}

/// Whether the lines found in `language` that overlap are made one ([`joined`]): Arabic's
/// words are found in pieces that overlap, and line grouping, which takes a word into a line
/// only if it starts after the last, passed over some, to make lines of their own along the
/// one printed: read again, and its text twice or three times.
fn joins_lines(language: OcrLanguage) -> bool {
    match language {
        OcrLanguage::Arabic => true,
        OcrLanguage::Latin
        | OcrLanguage::Cyrillic
        | OcrLanguage::Greek
        | OcrLanguage::Chinese
        | OcrLanguage::Japanese
        | OcrLanguage::Korean => false,
    }
}

/// Whether small print among text of `language` is found at its own size ([`small_print`]):
/// most letters are an x-height high, and a word's lower quarter of letters is that height.
/// Arabic's words without a tall letter are half the height of those with one, and square
/// characters are each a line high, in pieces of any height.
fn sizes_print(language: OcrLanguage) -> bool {
    match language {
        OcrLanguage::Latin | OcrLanguage::Cyrillic | OcrLanguage::Greek => true,
        OcrLanguage::Arabic
        | OcrLanguage::Chinese
        | OcrLanguage::Japanese
        | OcrLanguage::Korean => false,
    }
}

/// Whether the text layer can write `c`: a font has it, as text no one sees is written
/// ([`crate::layout::Setter::invisible`]).
pub(crate) fn layer_writes(c: char) -> bool {
    let text = c.to_string();
    let setter = Setter::new(FontChoice::default(), &text, None).invisible();
    !c.is_control() && setter.missing(&text).is_empty()
}

/// Refuses `language` when no font has its letters, as `writable` tells of a character.
/// Chinese, Japanese, Korean and Arabic are written in the fonts installed, so that is known
/// before any page is read rather than as each page's text isn't written; the fonts built in
/// write the others. Japanese is kana and kanji: a font of kana alone, Symbola say, writes
/// little of it.
fn check_fonts(language: OcrLanguage, writable: impl Fn(char) -> bool) -> Result<()> {
    let cjk = |l: Language| (l.sample(), l.suggestion());
    let (sample, suggestion) = match language {
        OcrLanguage::Chinese => cjk(Language::SimplifiedChinese),
        OcrLanguage::Japanese => cjk(Language::Japanese),
        OcrLanguage::Korean => cjk(Language::Korean),
        OcrLanguage::Arabic => ('ب', "Noto Sans Arabic"),
        OcrLanguage::Latin | OcrLanguage::Cyrillic | OcrLanguage::Greek => return Ok(()),
    };
    let kanji = (language == OcrLanguage::Japanese).then_some('日');
    if let Some(sample) = std::iter::once(sample).chain(kanji).find(|&c| !writable(c)) {
        bail!(
            "No font on this computer has \"{sample}\": recognising {} needs a font for it, \
             such as {suggestion}",
            language.name(),
        );
    }
    Ok(())
}

impl Ocr {
    /// The recogniser with the model built into LimarePDF, reading the languages written in
    /// Latin letters.
    pub fn bundled() -> Result<Self> {
        Self::built_in(OcrLanguage::Latin)
    }

    /// The recogniser for `language`: the model built in, or the language's file added to
    /// `files`, checked again as it is loaded.
    pub fn for_language(language: OcrLanguage, files: &LanguageFiles) -> Result<Self> {
        let Some(file) = files.file(language) else {
            return Self::built_in(language);
        };
        let model = files.model(language, file)?;
        let model = Model::load(model)
            .map_err(|e| anyhow!("cannot load the OCR model for {}: {e}", language.name()))?;
        Self::with(model, file.characters, language)
    }

    fn built_in(language: OcrLanguage) -> Result<Self> {
        let model = Model::load_static_slice(MODEL)
            .map_err(|e| anyhow!("cannot load the OCR model: {e}"))?;
        Self::with(model, CHARACTERS, language)
    }

    /// Load another PaddleOCR text recognition model (ONNX, reading lines 48 pixels high),
    /// with its characters in the order of its classes, one a line (its `character_dict`),
    /// reading `language`'s.
    pub fn new(model: Vec<u8>, characters: &str, language: OcrLanguage) -> Result<Self> {
        let model = Model::load(model).map_err(|e| anyhow!("cannot load the OCR model: {e}"))?;
        Self::with(model, characters, language)
    }

    /// The language it reads.
    pub fn language(&self) -> OcrLanguage {
        self.language
    }

    fn with(model: Model, characters: &str, language: OcrLanguage) -> Result<Self> {
        let list = characters.strip_suffix('\n').unwrap_or(characters);
        let mut classes = vec![(0, None)];
        let mut n = 0;
        for line in list.split('\n') {
            n += 1;
            // A list checked out on Windows may end its lines with CR LF.
            let line = line.strip_suffix('\r').unwrap_or(line);
            let mut chars = line.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                bail!("line {n} of the OCR model's characters isn't one character");
            };
            if readable(c, language) {
                classes.push((n, Some(if c.is_whitespace() { ' ' } else { c })));
            }
        }
        // The class after the characters is the space between words.
        classes.push((n + 1, Some(' ')));
        let ocr = Self {
            layout: OcrEngine::new(OcrEngineParams::default())?,
            model,
            classes,
            language,
        };
        let probe = NdTensor::full([1, 3, LINE_HEIGHT as usize, STEP as usize], 1.0);
        let found = ocr.run(probe)?.size(2);
        if found != n + 2 {
            bail!("the OCR model has {found} classes, not {n} characters, a blank and a space");
        }
        Ok(ocr)
    }

    /// The model's output for a batch of line pictures, `[lines, 3, 48, width]`: for each
    /// line, each step's likelihood of each class.
    fn run(&self, pictures: NdTensor<f32, 4>) -> Result<NdTensor<f32, 3>> {
        let out = (self.model.run_one(pictures.into(), None))
            .map_err(|e| anyhow!("the OCR model failed: {e}"))?;
        out.try_into()
            .map_err(|e| anyhow!("the OCR model's output isn't lines of steps of classes: {e}"))
    }

    /// The characters of a line in the first `steps` of its output, each with its first
    /// and last step, how sure the model is of them: the mean likelihood of each step's
    /// character, 0 when there are none, and each step's likelihood of what was read there,
    /// a character or nothing.
    fn decode(&self, out: NdTensorView<f32, 2>, steps: usize) -> Read {
        let mut read: Vec<(char, usize, usize)> = Vec::new();
        let mut likely = Vec::new();
        let mut last = 0;
        let (mut sure, mut n) = (0.0, 0);
        for t in 0..steps.min(out.size(0)) {
            let row = out.slice(t);
            let best = self
                .classes
                .iter()
                .max_by(|a, b| row[a.0].total_cmp(&row[b.0]));
            let &(class, c) = best.expect("the blank is always read");
            likely.push(row[class]);
            if c.is_some() {
                sure += row[class];
                n += 1;
            }
            match c {
                Some(_) if class == last => read.last_mut().expect("read just before").2 = t,
                Some(c) => read.push((c, t, t)),
                None => {}
            }
            last = class;
        }
        (read, if n > 0 { sure / n as f32 } else { 0.0 }, likely)
    }

    /// What the model reads in each line picture: [`Ocr::decode`].
    fn read_pictures(&self, pictures: &[&GrayImage]) -> Result<Vec<Read>> {
        // Pictures padded alike read together.
        let wide = |i: usize| padded(pictures[i].width());
        let mut order: Vec<usize> = (0..pictures.len()).collect();
        order.sort_by_key(|&i| wide(i));
        let mut read = vec![(Vec::new(), 0.0, Vec::new()); pictures.len()];
        for alike in order.chunk_by(|&a, &b| wide(a) == wide(b)) {
            for batch in alike.chunks(BATCH) {
                // Grey, 0, beyond each line's end, as the models were taught with: padded
                // white, a line much shorter than the batch's widest was read as other letters.
                let width = wide(batch[0]) as usize;
                let mut t = NdTensor::full([batch.len(), 3, LINE_HEIGHT as usize, width], 0.0);
                for (k, &i) in batch.iter().enumerate() {
                    for (x, y, px) in pictures[i].enumerate_pixels() {
                        let v = px.0[0] as f32 / 127.5 - 1.0;
                        for c in 0..3 {
                            t[[k, c, y as usize, x as usize]] = v;
                        }
                    }
                }
                let out = self.run(t)?;
                for (k, &i) in batch.iter().enumerate() {
                    let steps = pictures[i].width().div_ceil(STEP) as usize;
                    read[i] = self.decode(out.slice(k), steps);
                }
            }
        }
        Ok(read)
    }

    /// Read the text in a greyscale image (`luma`: `width` x `height`, row by row), its lines
    /// running across it. Lines are returned in reading order. [`Pdf::ocr_pages`] turns a
    /// page upright and straightens it first.
    pub fn read(&self, luma: &[u8], width: u32, height: u32) -> Result<Vec<OcrLine>> {
        let mut img = GrayImage::from_raw(width, height, luma.to_vec())
            .ok_or_else(|| anyhow!("image data does not match its size"))?;
        light_on_dark(&mut img);
        ink_groups(&mut img);
        let found = self.find_lines(&img, 0.0)?;
        let read = self.read_pictures(&found.pictures())?;
        self.lines(&img, &found, read)
    }

    /// The lines of `img` read upright: turned a quarter if they run down it, straightened,
    /// and turned round if they are upside down. A page with too little to tell how it lies
    /// is read as it is. Not to `turn`, lines running down it or upside down aren't read:
    /// none are given, and `turns` says how far they are from upright.
    pub(crate) fn read_upright(&self, mut img: GrayImage, turn: bool) -> Result<Upright> {
        let (w, h) = img.dimensions();
        let comps = ink_groups(&mut img);
        let lies = lie(&img, &comps);
        let (down, slope) = lies.unwrap_or((false, 0.0));
        let unread = |turns| Upright {
            lines: Vec::new(),
            turns,
            slope,
            to_page: mx::ID,
            from_shown: mx::ID,
        };
        if down && !turn {
            return Ok(unread(1));
        }
        let img = if down { imageops::rotate90(&img) } else { img };
        // A page tilted a little is read as it is, each line straightened in its picture.
        let each = if slope.abs() < LITTLE_TILT {
            slope.tan()
        } else {
            0.0
        };
        let (mut img, to_page) = match each == 0.0 {
            true => straightened(img, slope),
            false => (img, [1.0, each, 0.0, 1.0, 0.0, 0.0]),
        };
        // Tilted more than a little, rules round print may not have shown as rules: level, they do.
        if slope.abs() >= LITTLE_TILT {
            rules_painted_out(&mut img);
        }
        // Light letters on dark bands are turned dark on the page upright, as it is read; the
        // page as it was is kept to turn them on again should it be upside down.
        let mut turned = img.clone();
        let plain = match light_on_dark(&mut turned) {
            true => Some(std::mem::replace(&mut img, turned)),
            false => None,
        };
        let mut turns = down as u8;
        let mut found = self.find_lines(&img, each)?;
        let mut read = vec![None; found.pictures.len()];
        // Too few letters to show the lines run across: lines running down can read better
        // turned round than as they are.
        let judged = match lies {
            Some(_) => self.upside_down(&found)?,
            None => Ok(Vec::new()),
        };
        match judged {
            Ok(sampled) => (sampled.into_iter()).for_each(|(i, r)| read[i] = Some(r)),
            Err(()) if !turn => return Ok(unread(2)),
            Err(()) => {
                // Turned round, the lines slope as they did.
                img = imageops::rotate180(plain.as_ref().unwrap_or(&img));
                if plain.is_some() {
                    light_on_dark(&mut img);
                }
                found = self.find_lines(&img, each)?;
                read = vec![None; found.pictures.len()];
                turns += 2;
            }
        }
        let left: Vec<usize> = (0..read.len()).filter(|&i| read[i].is_none()).collect();
        let pictures = found.pictures();
        let more = self.read_pictures(&left.iter().map(|&i| pictures[i]).collect::<Vec<_>>())?;
        for (i, r) in left.into_iter().zip(more) {
            read[i] = Some(r);
        }
        let read = read.into_iter().map(|r| r.expect("each line read"));
        let from_page = mx::inv(to_page).expect("a rotation or a shear");
        Ok(Upright {
            lines: self.lines(&img, &found, read.collect())?,
            turns,
            slope,
            to_page,
            from_shown: mx::mul(quarter_turns(turns, w, h), from_page),
        })
    }

    /// Whether the lines `found` are upside down, `Err` if they are: the model is surer of
    /// the widest of them turned round than as they are ([`turned_round`]). Otherwise what it
    /// read in those, by index.
    fn upside_down(&self, found: &Found) -> Result<std::result::Result<Vec<(usize, Read)>, ()>> {
        let mut widest: Vec<usize> = (0..found.pictures.len()).collect();
        widest.sort_by_key(|&i| std::cmp::Reverse(found.pictures[i].image.width()));
        widest.truncate(6);
        let round: Vec<GrayImage> = (widest.iter())
            .map(|&i| imageops::rotate180(&found.pictures[i].image))
            .collect();
        let pictures: Vec<&GrayImage> = (widest.iter())
            .map(|&i| &found.pictures[i].image)
            .chain(&round)
            .collect();
        let mut read = self.read_pictures(&pictures)?;
        let round = read.split_off(widest.len());
        match turned_round(&read, &round) {
            true => Ok(Err(())),
            false => Ok(Ok(widest.into_iter().zip(read).collect())),
        }
    }

    /// The lines in `img`, in reading order, and their pictures for the model, each line
    /// sloping by `slope` straightened in its picture.
    fn find_lines(&self, img: &GrayImage, slope: f32) -> Result<Found> {
        let square = square(self.language);
        let WordBoxes {
            boxes: words,
            sizes,
            ends,
            dashes,
            th,
        } = find_words(img, self.language);
        if words.is_empty() {
            return Ok(Found::default());
        }
        // Line grouping looks only at the word boxes, not at the image it is given.
        let none = ImageSource::from_bytes(&[255], (1, 1))
            .map_err(|e| anyhow!("cannot prepare the image: {e}"))?;
        let input = self.layout.prepare_input(none)?;
        let mut rects: Vec<RotatedRect> = (words.iter())
            .map(|b| RotatedRect::from_rect(RectF::from_tlbr(b[1], b[0], b[3], b[2])))
            .collect();
        // ocrs joins columns' lines across a narrow gutter (#339): its lines are split there,
        // and the rows the gutter runs down read a column at a time. ocrs returns the boxes it
        // is given, so a word's side is found by its box, and so is its letter height.
        let key =
            |r: &RotatedRect| [r.center().x, r.center().y, r.width(), r.height()].map(f32::to_bits);
        let corners = |r: &RotatedRect| {
            let r = r.bounding_rect();
            [r.left(), r.top(), r.right(), r.bottom()]
        };
        let size_of: HashMap<[u32; 4], f32> = (rects.iter().zip(sizes))
            .map(|(r, t)| (corners(r).map(f32::to_bits), t))
            .collect();
        let end_of: HashMap<[u32; 4], f32> = (rects.iter().zip(ends))
            .map(|(r, end)| (corners(r).map(f32::to_bits), end))
            .collect();
        let sides = column_sides(&words, th, slope);
        let sides: HashMap<[u32; 4], (usize, Vec<u8>)> = (rects.iter().zip(sides))
            .filter_map(|(r, s)| Some((key(r), s?)))
            .collect();
        median_in_middle(&mut rects);
        let mut pieces: Vec<(Vec<[f32; 4]>, Side)> = Vec::new();
        let mut split = HashSet::new();
        for line in self.layout.find_text_lines(&input, &rects) {
            let first = pieces.len();
            for r in line {
                let side = sides.get(&key(&r)).cloned();
                let b = corners(&r);
                match pieces[first..].last_mut() {
                    Some((_, Some(at)))
                        if (side.as_ref())
                            .is_some_and(|s| s.0 == at.0 && either_side(&s.1, &at.1)) =>
                    {
                        split.insert(at.0);
                        pieces.push((vec![b], side));
                    }
                    Some((piece, at)) => {
                        piece.push(b);
                        if at.is_none() {
                            *at = side;
                        }
                    }
                    None => pieces.push((vec![b], side)),
                }
            }
        }
        // A block of rows with a line split takes the places its lines had, in the order its
        // gutters read it.
        for block in split {
            let at: Vec<usize> = (0..pieces.len())
                .filter(|&i| pieces[i].1.as_ref().is_some_and(|s| s.0 == block))
                .collect();
            let mut read: Vec<_> = at.iter().map(|&i| std::mem::take(&mut pieces[i])).collect();
            read.sort_by(|a, b| a.1.cmp(&b.1));
            for (i, p) in at.into_iter().zip(read) {
                pieces[i] = p;
            }
        }
        let mut lines: Vec<Vec<[f32; 4]>> = pieces.into_iter().map(|p| p.0).collect();
        // ocrs chains words whose boxes overlap down into one line, and those of lines set so
        // tight that their letters touch do (#340); it can find a piece of a line again as a
        // line of its own (#360). Not square characters, whose full stops sit low, a row of
        // their own.
        if !square {
            lines = rows_of(lines, slope);
        }
        if joins_lines(self.language) {
            lines = joined(lines, slope, f32::min);
        }
        // Square characters are a line high themselves. Other lines are as tall as most of
        // their words' letters need: small print's less than the page's (#345), even with a
        // word in capitals or figures in it, found at the page's (#348).
        let size = |b: &[f32; 4]| size_of.get(&b.map(f32::to_bits)).copied().unwrap_or(th);
        let least: Vec<f32> = (lines.iter())
            .map(|l| {
                if square {
                    th
                } else {
                    let mut sizes: Vec<f32> = l.iter().map(size).collect();
                    sizes.sort_by(f32::total_cmp);
                    LINE_MIN * sizes[sizes.len() / 2]
                }
            })
            .collect();
        // Words reach as far as the dots after them ([`Words::ends`]), and so do their lines'
        // pictures (#348): only now, as sizes are looked up by the boxes found. The gap after
        // a word, which can part words where it is, is then after its dots: in the middle of
        // them, an ellipsis was read answered. ..not.
        for b in lines.iter_mut().flatten() {
            b[2] = end_of.get(&b.map(f32::to_bits)).copied().unwrap_or(b[2]);
        }
        let boxes: Vec<[f32; 4]> = (lines.iter())
            .map(|l| {
                l.iter()
                    .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, r| {
                        [
                            b[0].min(r[0]),
                            b[1].min(r[1]),
                            b[2].max(r[2]),
                            b[3].max(r[3]),
                        ]
                    })
            })
            .collect();
        let wide = widened(self.language);
        let pictures: Vec<LinePicture> = (boxes.iter().zip(&least))
            .map(|(&b, &least)| LinePicture::new(img, b, slope, least, wide))
            .collect();
        // A line's dashes are in its words' boxes, as each joined the word after it.
        let inside = |d: &[f32; 4], b: &[f32; 4]| {
            b[0] <= d[0] && d[2] <= b[2] && b[1] <= d[1] && d[3] <= b[3]
        };
        let dashes = (lines.iter())
            .map(|l| {
                (dashes.iter())
                    .filter(|d| l.iter().any(|b| inside(d, b)))
                    .copied()
                    .collect()
            })
            .collect();
        Ok(Found {
            lines,
            pictures,
            slope,
            least,
            dashes,
        })
    }

    /// The lines `found` in `img`, with what was `read` in each picture, their words' boxes
    /// level along them: in pixels of `img` sheared so its lines run level, y less the slope
    /// times x. Their words are in the order they are read ([`in_reading_order`]). In a
    /// language that [`rereads`], the words found that no letter was read in are read again.
    fn lines(&self, img: &GrayImage, found: &Found, mut read: Vec<Read>) -> Result<Vec<OcrLine>> {
        if rereads(self.language) {
            self.reread(img, found, &mut read)?;
        }
        // A dash opening a line, joined to the word after it, that nothing was read in and no
        // dash beside is put in where it is: the model read nothing in a heavy one, set a
        // space before the word, and it was dropped (#348).
        let dashlike = |c: char| matches!(c, '-' | '‒' | '–' | '—' | '―' | '−' | '_' | '~');
        for ((pic, (chars, ..)), dashes) in
            (found.pictures.iter().zip(&mut read)).zip(&found.dashes)
        {
            for d in dashes {
                let w = d[2] - d[0];
                let on = |c: &(char, usize, usize)| (d[0]..=d[2]).contains(&pic.middle(c));
                let near = |c: &(char, usize, usize)| {
                    (d[0] - w..=d[2] + w).contains(&pic.middle(c)) && dashlike(c.0)
                };
                if !chars.iter().any(|c| (c.0 != ' ' && on(c)) || near(c)) {
                    let (t0, t1) = (pic.step(d[0]), pic.step(d[2]));
                    chars.insert(chars.partition_point(|c| c.1 < t0), ('—', t0, t1));
                }
            }
        }
        Ok((found.pictures.iter().zip(&read).zip(&found.lines))
            .map(|((pic, (chars, _, likely)), words)| {
                let b = level_box(words, found.slope);
                let read = (chars.as_slice(), likely.as_slice());
                OcrLine {
                    words: in_reading_order(line_words(img, b, pic, read, &gaps(words))),
                }
            })
            .filter(|l| text(l.words.iter().flat_map(|w| w.text.chars())))
            .collect())
    }

    /// Reads alone, each at its line's height, the words found in the lines `found` that no
    /// letter was `read` in ([`without_letters`]), and puts what it reads in each in place of
    /// what was read there, if a letter or digit, with how likely each of its steps was.
    fn reread(&self, img: &GrayImage, found: &Found, read: &mut [Read]) -> Result<()> {
        let wide = widened(self.language);
        let lines = (found.lines.iter().zip(&found.pictures).zip(read)).zip(&found.least);
        for (((words, pic), (chars, _, likely)), &least) in lines {
            let b = level_box(words, found.slope);
            let least = least.max(b[3] - b[1]);
            for w in without_letters(words, found.slope, pic, chars) {
                let alone = LinePicture::new(img, w, found.slope, least, wide);
                let (more, _, more_likely) = self.read_pictures(&[&alone.image])?.remove(0);
                // Not what it reads beside the word, in its margin.
                let inside = |c: &&(char, usize, usize)| (w[0]..w[2]).contains(&alone.middle(c));
                let more: Vec<_> = more.iter().filter(inside).collect();
                if !more.iter().any(|c| c.0.is_alphanumeric()) {
                    continue;
                }
                // At the steps of the line's picture where they are on the page.
                chars.retain(|c| !(w[0]..w[2]).contains(&pic.middle(c)));
                let step = |t| pic.step(alone.at(t));
                chars.extend(more.iter().map(|&&(c, t0, t1)| (c, step(t0), step(t1))));
                chars.sort_by_key(|c| c.1);
                // Each of the line's steps the word's are at: the likeliest of those.
                let mut put: Vec<(usize, f32)> = Vec::new();
                for (t, &p) in more_likely.iter().enumerate() {
                    if !(w[0]..w[2]).contains(&alone.at(t)) {
                        continue;
                    }
                    match put.iter_mut().find(|s| s.0 == step(t)) {
                        Some(s) => s.1 = s.1.max(p),
                        None => put.push((step(t), p)),
                    }
                }
                for (s, p) in put {
                    if let Some(l) = likely.get_mut(s) {
                        *l = p;
                    }
                }
            }
        }
        Ok(())
    }
}

/// What the model reads in a line's picture: [`Ocr::decode`].
type Read = (Vec<(char, usize, usize)>, f32, Vec<f32>);

/// Where a word lies among the gutters between columns: [`column_sides`].
type Side = Option<(usize, Vec<u8>)>;
/// A gutter between columns: its first and last rows, and its band's left and right edges.
type Gutter = (usize, usize, f32, f32);

/// The lines found in a picture, not yet read: [`Ocr::find_lines`].
#[derive(Default)]
struct Found {
    /// Each line's words' boxes.
    lines: Vec<Vec<[f32; 4]>>,
    pictures: Vec<LinePicture>,
    /// How much the lines slope in the picture, down per across.
    slope: f32,
    /// How tall each line's picture is at least, without its margin.
    least: Vec<f32>,
    /// The boxes of the dashes opening each line ([`Words::dashes`]).
    dashes: Vec<Vec<[f32; 4]>>,
}

impl Found {
    fn pictures(&self) -> Vec<&GrayImage> {
        self.pictures.iter().map(|p| &p.image).collect()
    }
}

/// Whether `chars` read in a line are text: lines with fewer than two letters or digits are
/// almost always marks that are not (logos, texture, stray specks).
fn text(chars: impl Iterator<Item = char>) -> bool {
    chars.filter(|c| c.is_alphanumeric()).count() >= 2
}

/// The least part of its line's height a word found that no letter was read in is read
/// alone at ([`without_letters`]): less tall, it is a dot or a speck.
const REREAD_LEAST: f32 = 0.4;

/// The words found in a line of text, `found`, sloping by `slope`, that no letter read in
/// its picture `pic`, `chars`, is in: nothing, or digits and signs. Read as part of an Arabic
/// line, the model leaves out numbers in Western digits, or some of their digits. Only those
/// at least [`REREAD_LEAST`] of the line's height.
fn without_letters(
    found: &[[f32; 4]],
    slope: f32,
    pic: &LinePicture,
    chars: &[(char, usize, usize)],
) -> Vec<[f32; 4]> {
    if !text(chars.iter().map(|c| c.0)) {
        return Vec::new();
    }
    let b = level_box(found, slope);
    let letters: Vec<f32> = (chars.iter())
        .filter(|c| c.0.is_alphabetic())
        .map(|c| pic.middle(c))
        .collect();
    let tall = |w: &[f32; 4]| w[3] - w[1] - slope.abs() * (w[2] - w[0]);
    (found.iter())
        .filter(|w| tall(w) >= REREAD_LEAST * (b[3] - b[1]))
        .filter(|w| !letters.iter().any(|x| (w[0]..w[2]).contains(x)))
        .copied()
        .collect()
}

/// A line's `words`, read left to right as they show, in the order they are read: a line
/// with text written right to left takes its stretches of it, and in a line read right to
/// left the whole line, the other way round, but for numbers and Latin words in them
/// ([`crate::bidi`]); a bracket drawn right to left is read as the one it shows turned
/// round. The line reads right to left when more of its words do, as the page's rows do
/// ([`crate::reading`]), so it reads back from the page as it was read here.
fn in_reading_order(words: Vec<OcrWord>) -> Vec<OcrWord> {
    if !any_right_to_left(&words) {
        return words;
    }
    let classes: Vec<Class> = words.iter().map(|w| bidi::word_class(&w.text)).collect();
    let rtl = bidi::mostly_right_to_left(classes.iter().copied());
    let mut words: Vec<Option<OcrWord>> = words.into_iter().map(Some).collect();
    (bidi::reorder_words(&classes, rtl).into_iter())
        .filter_map(|i| words[i].take())
        .map(|w| {
            let text = bidi::reorder_shapes(&w.text, rtl);
            OcrWord {
                sure: reordered_sure(&w, &text),
                text,
                bbox: w.bbox,
            }
        })
        .collect()
}

/// How sure the model is of the characters of `w` written as `text`, in another order: as
/// of `w`'s least sure, the same for each. Words written right to left aren't Chinese or
/// Japanese, so are the same for each already.
fn reordered_sure(w: &OcrWord, text: &str) -> Vec<f32> {
    match w.sure.iter().copied().reduce(f32::min) {
        Some(least) => vec![least; text.chars().count()],
        None => Vec::new(),
    }
}

/// `line` as it shows, for writing, when it has text written right to left: its words left
/// to right, each word's characters as they show ([`in_reading_order`] undone), as
/// LibreOffice writes such text and reading takes it back. A bracket stays the character
/// read, not the shape drawn: PDF text holds the characters.
fn as_shown(line: &OcrLine) -> Option<OcrLine> {
    if !any_right_to_left(&line.words) {
        return None;
    }
    let classes = line.words.iter().map(|w| bidi::word_class(&w.text));
    let rtl = bidi::mostly_right_to_left(classes);
    let mut words: Vec<OcrWord> = (line.words.iter())
        .map(|w| {
            let text = bidi::reorder_chars(&w.text, rtl);
            OcrWord {
                sure: reordered_sure(w, &text),
                text,
                bbox: w.bbox,
            }
        })
        .collect();
    words.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
    Some(OcrLine { words })
}

/// Whether any of `words` has text written right to left.
fn any_right_to_left(words: &[OcrWord]) -> bool {
    (words.iter()).any(|w| w.text.chars().any(bidi::right_to_left))
}

/// The box of a line sloping by `slope` whose words' boxes are `words`, in pixels sheared so
/// it runs level (y less `slope` times x). A word's box is taller than the word by how far
/// it drops across it.
fn level_box(words: &[[f32; 4]], slope: f32) -> [f32; 4] {
    (words.iter()).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |l, w| {
        let half = ((w[3] - w[1] - slope.abs() * (w[2] - w[0])) / 2.0).max(0.5);
        let y = (w[1] + w[3]) / 2.0 - slope * (w[0] + w[2]) / 2.0;
        [
            l[0].min(w[0]),
            l[1].min(y - half),
            l[2].max(w[2]),
            l[3].max(y + half),
        ]
    })
}

/// The lines `found`, their words' boxes, with those that overlap made one: across, and down
/// by at least half of `by` their heights, the less tall one's ([`f32::min`]) or the taller
/// one's ([`f32::max`]), level along them, sloping by `slope`. Each takes the place of the
/// first of them, its words those of all. Made one, lines can overlap one passed over before,
/// so they are joined again until none do.
fn joined(
    mut found: Vec<Vec<[f32; 4]>>,
    slope: f32,
    by: fn(f32, f32) -> f32,
) -> Vec<Vec<[f32; 4]>> {
    loop {
        let n = found.len();
        let mut lines: Vec<(Vec<[f32; 4]>, [f32; 4])> = Vec::new();
        for words in found {
            let b = level_box(&words, slope);
            let over = |a: &[f32; 4]| {
                let down = a[3].min(b[3]) - a[1].max(b[1]);
                a[2].min(b[2]) > a[0].max(b[0]) && down >= 0.5 * by(a[3] - a[1], b[3] - b[1])
            };
            match lines.iter_mut().find(|(_, a)| over(a)) {
                Some((line, a)) => {
                    line.extend(words);
                    *a = level_box(line, slope);
                }
                None => lines.push((words, b)),
            }
        }
        found = lines.into_iter().map(|(words, _)| words).collect();
        if found.len() == n {
            return found;
        }
    }
}

/// The lines `found`, their words' boxes, each split into the rows its words lie in, sloping
/// by `slope` ([`in_rows`]), and those that overlap by half the taller one's height made one:
/// a row can lie along a line ocrs made of the rest of its words, and ocrs can find a piece of
/// a line again as a line of its own, in its row (#360). Not by half the less tall one's,
/// which chained the lines beside a letterhead's tall heading into one.
fn rows_of(found: Vec<Vec<[f32; 4]>>, slope: f32) -> Vec<Vec<[f32; 4]>> {
    let rows = found.into_iter().flat_map(|l| in_rows(l, slope)).collect();
    joined(rows, slope, f32::max)
}

/// The rows the words of `line`, their boxes, lie in, sloping by `slope`, top to bottom and
/// each in order across: a word is in the row of the one above it when its middle is half
/// the line's middle word height below that one's or less. A line in one row is as it was.
fn in_rows(line: Vec<[f32; 4]>, slope: f32) -> Vec<Vec<[f32; 4]>> {
    let level = |b: &[f32; 4]| (b[1] + b[3]) / 2.0 - slope * (b[0] + b[2]) / 2.0;
    let mut heights: Vec<f32> = line.iter().map(|b| b[3] - b[1]).collect();
    heights.sort_by(f32::total_cmp);
    let Some(&middle) = heights.get(heights.len() / 2) else {
        return vec![line];
    };
    let mut down = line.clone();
    down.sort_by(|a, b| level(a).total_cmp(&level(b)));
    let mut rows: Vec<Vec<[f32; 4]>> = Vec::new();
    let mut above = f32::NEG_INFINITY;
    for b in down {
        let at = level(&b);
        match rows.last_mut() {
            Some(row) if at - above <= 0.5 * middle => row.push(b),
            _ => rows.push(vec![b]),
        }
        above = at;
    }
    if rows.len() == 1 {
        return vec![line];
    }
    for row in &mut rows {
        row.sort_by(|a, b| a[0].total_cmp(&b[0]));
    }
    rows
}

/// Puts the one of `rects` of median height in the middle place, swapping it with the one
/// there. ocrs takes the height of the word in the middle of the list it is given for the
/// words' median height, and finds a gutter between blocks only three times that tall or
/// more: the gutters it found moved with the order the words were found in.
fn median_in_middle(rects: &mut [RotatedRect]) {
    let mut by: Vec<usize> = (0..rects.len()).collect();
    by.sort_by(|&a, &b| rects[a].height().total_cmp(&rects[b].height()));
    let mid = rects.len() / 2;
    if let Some(&median) = by.get(mid) {
        rects.swap(mid, median);
    }
}

/// Where each of `words` lies among the gutters found between columns: none outside the rows a
/// gutter runs down, else the block of those rows and the word's way through its gutters
/// ([`read_path`]). The boxes are padded as [`find_words`] pads them, around letters `th` high,
/// in lines sloping by `slope`. ocrs keeps columns apart only at gutters three word spaces wide
/// or more, and joins their lines across narrower ones (#339). A gutter here is an empty band
/// down four rows or more, clearly wider than their spaces, the next column's rows starting at
/// its right edge, with a column of text on each side: three words or more and a dozen letter
/// heights across before the next gap as wide. A river down a column, and the spaces of
/// typewritten rows that line up, are no wider than a space; a table's cells and a form's
/// labels have fewer words, each cell to itself. Gutters whose rows overlap share a block. In a
/// block, gutters whose bands overlap down rows that meet are one, its band moving with a
/// column's edge.
fn column_sides(words: &[[f32; 4]], th: f32, slope: f32) -> Vec<Side> {
    let mut sides = vec![None; words.len()];
    // Across the ink, along rows sloping by `slope`, and down the middle, along columns.
    let pad = 0.15 * th;
    let middle = |i: usize| {
        (
            (words[i][0] + words[i][2]) / 2.0,
            (words[i][1] + words[i][3]) / 2.0,
        )
    };
    let across = |i: usize| {
        let y = middle(i).1;
        (words[i][0] + pad + slope * y, words[i][2] - pad + slope * y)
    };
    let down = |i: usize| middle(i).1 - slope * middle(i).0;
    // Rows by their words' middles, as the reader groups them, each left to right.
    let mut order: Vec<usize> = (0..words.len()).collect();
    order.sort_by(|&a, &b| down(a).total_cmp(&down(b)));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut bottom = f32::MIN;
    for i in order {
        let b = words[i];
        let half = ((b[3] - b[1] - slope.abs() * (b[2] - b[0])) / 2.0).max(0.5);
        match rows.last_mut() {
            Some(row) if down(i) <= bottom => {
                row.push(i);
                bottom = bottom.max(down(i) + half);
            }
            _ => {
                rows.push(vec![i]);
                bottom = down(i) + half;
            }
        }
    }
    for row in &mut rows {
        row.sort_by(|&a, &b| across(a).0.total_cmp(&across(b).0));
    }
    let gaps: Vec<Vec<f32>> = (rows.iter())
        .map(|row| {
            row.windows(2)
                .map(|p| across(p[1]).0 - across(p[0]).1)
                .collect()
        })
        .collect();
    let median = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied()
    };
    let Some(space) = median(gaps.concat()) else {
        return sides;
    };
    // Gaps clearly wider than the spaces of their row, or of the page in a row of few, as
    // (row, word before).
    let mut wide: Vec<(usize, usize)> = Vec::new();
    for (r, g) in gaps.iter().enumerate() {
        let own = (g.len() >= 4).then(|| median(g.clone())).flatten();
        let least = 1.5 * own.unwrap_or(space).max(space);
        wide.extend((0..g.len()).filter(|&k| g[k] >= least).map(|k| (r, k)));
    }
    let mut breaks: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
    for &(r, k) in &wide {
        breaks[r].push(k);
    }
    // Those whose next words start at one edge, by row.
    let edge = |&(r, k): &(usize, usize)| across(rows[r][k + 1]).0;
    wide.sort_by(|a, b| edge(a).total_cmp(&edge(b)));
    let mut gutters: Vec<Gutter> = Vec::new();
    for group in wide.chunk_by(|a, b| edge(b) - edge(a) <= 0.3 * th) {
        let mut at: Vec<(usize, usize)> = group.to_vec();
        at.sort();
        at.dedup_by_key(|a| a.0);
        // Runs of them with no word between across the band they leave, as
        // (rows they're in, band).
        type Run = (Vec<(usize, usize)>, (f32, f32));
        let mut runs: Vec<Run> = Vec::new();
        let mut next = at.iter().peekable();
        let mut run: Option<Run> = None;
        let (first, last) = (at[0].0, at[at.len() - 1].0);
        for (r, row) in rows.iter().enumerate().take(last + 1).skip(first) {
            if let Some(&(_, k)) = next.next_if(|a| a.0 == r) {
                let gap = (across(row[k]).1, across(row[k + 1]).0);
                if let Some((found, (lo, hi))) = &mut run {
                    let band = (lo.max(gap.0), hi.min(gap.1));
                    if band.1 - band.0 >= 1.2 * space {
                        found.push((r, k));
                        (*lo, *hi) = band;
                        continue;
                    }
                }
                runs.extend(run.replace((vec![(r, k)], gap)));
            } else if let Some(&(_, (lo, hi))) = run.as_ref() {
                let crosses = |&i: &usize| across(i).0 < hi && across(i).1 > lo;
                if row.iter().any(crosses) {
                    runs.extend(run.take());
                }
            }
        }
        runs.extend(run);
        for (found, (lo, hi)) in runs {
            // The words on a side of the band in each of its rows, as far as the row's next
            // wide gap: a column's run on to the next gutter or the row's end, a table's
            // stop at the next cell.
            let count = |left: bool| {
                (found.iter())
                    .map(|&(r, k)| {
                        let b = &breaks[r];
                        let at = b.partition_point(|&c| c < k);
                        let (start, end) = match left {
                            true => (at.checked_sub(1).map_or(0, |a| b[a] + 1), k + 1),
                            false => (k + 1, b.get(at + 1).map_or(rows[r].len(), |&c| c + 1)),
                        };
                        let on = &rows[r][start..end];
                        let span = across(on[on.len() - 1]).1 - across(on[0]).0;
                        (on.len() as f32, span)
                    })
                    .unzip::<f32, f32, Vec<f32>, Vec<f32>>()
            };
            let (left, right) = (count(true), count(false));
            let column = |(n, span): (Vec<f32>, Vec<f32>)| {
                median(n).unwrap_or(0.0) >= 3.0 && median(span).unwrap_or(0.0) >= 12.0 * th
            };
            if found.len() < 4 || !column(left) || !column(right) {
                continue;
            }
            // Rows above and below with words on one side only are those of a column too.
            let one_sided = |r: &usize| {
                rows[*r].iter().all(|&i| across(i).1 <= lo)
                    || rows[*r].iter().all(|&i| across(i).0 >= hi)
            };
            let (first, last) = (found[0].0, found[found.len() - 1].0);
            let above = (0..first)
                .rev()
                .take_while(&one_sided)
                .last()
                .unwrap_or(first);
            let below = (last + 1..rows.len())
                .take_while(&one_sided)
                .last()
                .unwrap_or(last);
            gutters.push((above, below, lo, hi));
        }
    }
    gutters.sort_by_key(|g| g.0);
    let mut blocks: Vec<Vec<Gutter>> = Vec::new();
    for g in gutters {
        match blocks.last_mut() {
            Some(block) if block.iter().any(|c| g.0 <= c.1) => block.push(g),
            _ => blocks.push(vec![g]),
        }
    }
    let meet = |a: &Gutter, b: &Gutter| a.0 <= b.1 + 1 && b.0 <= a.1 + 1 && a.2 < b.3 && b.2 < a.3;
    for (block, mut cuts) in blocks.into_iter().enumerate() {
        while let Some((i, j)) = (0..cuts.len())
            .flat_map(|i| (i + 1..cuts.len()).map(move |j| (i, j)))
            .find(|&(i, j)| meet(&cuts[i], &cuts[j]))
        {
            let b = cuts.swap_remove(j);
            let a = &mut cuts[i];
            *a = (a.0.min(b.0), a.1.max(b.1), a.2.max(b.2), a.3.min(b.3));
        }
        let (first, last) =
            (cuts.iter()).fold((usize::MAX, 0), |(f, l), c| (f.min(c.0), l.max(c.1)));
        for (r, row) in rows.iter().enumerate().take(last + 1).skip(first) {
            for &i in row {
                sides[i] = Some((block, read_path(&cuts, r, across(i).0)));
            }
        }
    }
    sides
}

/// The way a block's `cuts` read the word starting `x` across in row `r`, a column at a time:
/// at each, the gutter down the most rows of the part of the block the word is in, its rows
/// cut to that part, and whether the word lies above it (0), left of it (1), right (2) or below
/// (3). A column split in two for some of its rows is read down to them, then each of the two,
/// then on below them.
fn read_path(cuts: &[Gutter], r: usize, x: f32) -> Vec<u8> {
    let mut path = Vec::new();
    let (mut top, mut bottom, mut left, mut right) = (0, usize::MAX, f32::MIN, f32::MAX);
    loop {
        let cut = (cuts.iter())
            .filter(|c| left < c.3 && c.3 < right)
            .map(|c| (c.0.max(top), c.1.min(bottom), c.3))
            .filter(|c| c.0 <= c.1)
            .max_by(|a, b| (a.1 - a.0).cmp(&(b.1 - b.0)).then(b.2.total_cmp(&a.2)));
        let Some((first, last, edge)) = cut else {
            return path;
        };
        path.push(if r < first {
            bottom = first - 1;
            0
        } else if r > last {
            top = last + 1;
            3
        } else if x < edge {
            (top, bottom, right) = (first, last, edge);
            1
        } else {
            (top, bottom, left) = (first, last, edge);
            2
        });
    }
}

/// Whether two words with these ways through their block's gutters ([`read_path`]) lie on
/// either side of one, not one above or below it.
fn either_side(a: &[u8], b: &[u8]) -> bool {
    let parting = a.iter().zip(b).find(|(a, b)| a != b);
    matches!(parting, Some((&1, &2) | (&2, &1)))
}

/// A page's lines read upright ([`Ocr::read_upright`]), their word boxes in pixels of the
/// picture they were read in: the page turned and straightened, or, tilted a little,
/// sheared so its lines run level.
pub(crate) struct Upright {
    pub lines: Vec<OcrLine>,
    /// Quarter turns clockwise that made the page upright, 0 to 3.
    pub turns: u8,
    /// How much its lines slope, upright, in radians (y down): 0 when too little to matter.
    pub slope: f32,
    /// From the pixels of the boxes to those of the page turned upright by `turns`.
    pub to_page: mx::M,
    /// From the pixels of the page as it was given to those of the boxes.
    pub from_shown: mx::M,
}

/// The most a page is tilted, in radians, to be read as it is, each line straightened in its
/// picture: 1°. Tilted more, lines found on it run into each other, so the page is
/// straightened first; less, straightening it changes which lines are found on a coarse
/// scan, and loses some.
const LITTLE_TILT: f32 = 0.01745;
/// The least tilt a page is reported tilted by ([`OcrResult::Added`]), in radians: 2°. Its
/// text is written level, at the height each line crosses the middle of the page's text, and
/// from there a highlight at the side of a page sits most of a line off the print. Detect
/// fields says a page so tilted too (#234).
pub(crate) const SHOWN_TILT: f32 = 0.0349;
/// How much surer of the longest lines turned round than as they are the model must be for
/// a page to be read upside down.
const UPSIDE_DOWN: f32 = 0.1;
/// How sure of what it reads in a line the model must be, one way round or the other, for the
/// line to count towards whether its page is upside down, when it is so sure of any. Print,
/// even a fax's, it reads surer of one way; borders, patterns and print too poor to tell it
/// reads at 0.3 to 0.6 either way, and those outweighed the lines it was sure of.
const SURE_OF_A_LINE: f32 = 0.6;
/// Whether the pictures `read` as they are are upside down, `round` what was read in them
/// turned round: the model is surer of them that way. Pictures it reads next to nothing in,
/// either way, such as rules, don't count, nor, when it is sure of some, those it is unsure
/// of either way ([`SURE_OF_A_LINE`]).
fn turned_round(read: &[Read], round: &[Read]) -> bool {
    let text = |r: &Read| r.0.iter().filter(|c| c.0.is_alphanumeric()).count() >= 2;
    let counted: Vec<(f32, f32)> = (read.iter().zip(round))
        .filter(|(a, b)| text(a) || text(b))
        .map(|(a, b)| (a.1, b.1))
        .collect();
    let sure: Vec<(f32, f32)> = (counted.iter().copied())
        .filter(|c| c.0.max(c.1) >= SURE_OF_A_LINE)
        .collect();
    let counted = if sure.is_empty() { counted } else { sure };
    let n = counted.len().max(1) as f32;
    let as_read = counted.iter().map(|c| c.0).sum::<f32>() / n;
    let turned = counted.iter().map(|c| c.1).sum::<f32>() / n;
    turned > as_read + UPSIDE_DOWN
}

/// Darker than this, half the grey range, a group of pixels may be a band printed under light
/// letters ([`light_on_dark`]).
const DARK_GROUND: u8 = 128;
/// The grey a band of light letters is turned to ([`light_on_dark`]): a tint, so that the white
/// paper past its edges is lighter than it, as past a highlight's, and isn't taken for it.
const TURNED_GROUND: u8 = 200;
/// Fewest letters a band holds to be turned ([`light_on_dark`]).
const BAND_LETTERS: usize = 3;
/// Least height of a band's letter in pixels: fewer, a light speck, as a fax's dark areas hold.
const BAND_LETTER_PX: usize = 6;
/// How much of its box a band's middle letter fills at most: a letter's strokes fill about half
/// of it, where the light cells a square character's strokes close round, as 田's or 曲's, are
/// solid, nearly all of theirs.
const BAND_LETTER_FILL: f32 = 0.8;
/// How much of a band is dark between its edges at least: its letters' strokes take a third at
/// most (the run's pages' bands, 0.77 to 0.96), where a square character whose strokes close
/// round cells, as 四's made black and white at 150 dpi, is about half (0.52 to 0.56).
const BAND_DARK: f32 = 2.0 / 3.0;
/// How much lighter a band's letters are than it, at least: three eighths of the grey range.
const BAND_CONTRAST: u8 = 96;
/// How flat a band is: the greys of nearly all its pixels (from a tenth to nine tenths) within
/// this, as a photo's dark areas aren't.
const BAND_FLAT: u8 = 40;
/// How many pixels round a band's edge are its soft edge, not turned where lighter than halfway
/// to its letters.
const BAND_EDGE: u32 = 2;

/// Light letters on the dark bands of the page `g` turned dark on light, as headings, table
/// headers and notices are printed reversed (#365): each band mapped from its grey to
/// [`TURNED_GROUND`] and from its letters' to black, in proportion between, so that the page is
/// read and its print found as on a tint; but for its soft edge ([`BAND_EDGE`]) and the paper
/// past its edges. Whether any was. A band ([`band`]) is found as a group of pixels darker than
/// [`DARK_GROUND`] filling half its box or more, by its top and bottom edges: `g` is upright,
/// as [`Ocr::read_upright`] turns a page before this.
pub(crate) fn light_on_dark(g: &mut GrayImage) -> bool {
    let (w, h) = g.dimensions();
    let dark: Vec<u8> = (g.as_raw().iter())
        .map(|&v| if v < DARK_GROUND { 0 } else { 255 })
        .collect();
    let dark = GrayImage::from_raw(w, h, dark).expect("the page's size");
    let least = 2 * BAND_LETTER_PX as u32;
    let bands: Vec<Band> = (components(&dark, g).into_iter())
        .filter(|c| c.w() >= least && c.h() >= least)
        .filter(|c| 2 * c.pixels >= (c.w() * c.h()) as usize)
        .filter_map(|c| band(g, c))
        .collect();
    for b in &bands {
        let c = b.c;
        let half = (b.ground as u16 + b.letters as u16) / 2;
        let span = (b.letters - b.ground) as f32;
        for x in c.x0..c.x1 {
            let at = (x - c.x0) as f32;
            let (top, bottom) = (b.top.0 + b.top.1 * at, b.bottom.0 + b.bottom.1 * at);
            let side = (x - c.x0).min(c.x1 - 1 - x) as f32;
            let rows = (top.floor().max(c.y0 as f32) as u32)..(bottom.ceil() as u32 + 1).min(c.y1);
            for y in rows {
                let v = g.get_pixel(x, y)[0];
                let edge = (y as f32 - top).min(bottom - y as f32).min(side);
                if edge < BAND_EDGE as f32 && v as u16 >= half {
                    continue;
                }
                let t = ((b.letters as f32 - v as f32) / span).clamp(0.0, 1.0);
                g.put_pixel(x, y, Luma([(TURNED_GROUND as f32 * t).round() as u8]));
            }
        }
    }
    !bands.is_empty()
}

/// A band of light letters ([`band`]): its group of dark pixels, its grey and its letters', and
/// its top and bottom edges, each a line: its row at the group's box's left and how far it
/// drops a column.
struct Band {
    c: Comp,
    ground: u8,
    letters: u8,
    top: (f32, f32),
    bottom: (f32, f32),
}

/// The group `c` of `g`'s pixels darker than [`DARK_GROUND`] as a band of light letters, if it
/// is one ([`light_on_dark`]): a block between its edges, each a line through the middle rows
/// its top and bottom reach in either half of its columns, as a band's, level or tilted, are;
/// little of it past them or open between them (a heavy word, its letters touching, isn't), and
/// mostly dark between them ([`BAND_DARK`]); flat ([`BAND_FLAT`]); holding [`BAND_LETTERS`]
/// light groups or more, closed round, as tall as letters ([`BAND_LETTER_PX`]) and from half to
/// twice the middle one's height, shaped as letters, not as solid cells ([`BAND_LETTER_FILL`]);
/// and those [`BAND_CONTRAST`] lighter than it or more (the grey a tenth of their pixels are
/// lighter than).
fn band(g: &GrayImage, c: Comp) -> Option<Band> {
    let (bw, bh) = (c.w() as usize, c.h() as usize);
    let grey = |i: usize| g.get_pixel(c.x0 + (i % bw) as u32, c.y0 + (i / bw) as u32)[0];
    // 0 dark; light: 1 not reached yet, 2 reached from the box's edge, 3 closed round.
    let mut state: Vec<u8> = (0..bw * bh)
        .map(|i| (grey(i) >= DARK_GROUND) as u8)
        .collect();
    let mut stack = Vec::new();
    // Open: the paper round the band, its soft edge, and its letters that touch its edge.
    let rows = (0..bw).flat_map(|x| [x, (bh - 1) * bw + x]);
    let sides = (0..bh).flat_map(|y| [y * bw, y * bw + bw - 1]);
    for i in rows.chain(sides) {
        if state[i] == 1 {
            flood(&mut state, bw, i, 2, &mut stack);
        }
    }
    // Each column's first and last rows not open, and the band's edges through the middle of
    // those of either half.
    let ends: Vec<Option<(u32, u32)>> = (0..bw)
        .map(|x| {
            let mut shut = (0..bh).filter(|&y| state[y * bw + x] != 2);
            let first = shut.next()?;
            Some((first as u32, shut.next_back().unwrap_or(first) as u32))
        })
        .collect();
    let edge = |half: &[Option<(u32, u32)>], bottom: bool| {
        let rows = (half.iter().flatten()).map(|e| if bottom { e.1 } else { e.0 });
        median(rows.collect())
    };
    let (left, right) = ends.split_at(bw / 2);
    let (xl, xr) = (bw as f32 / 4.0, 3.0 * bw as f32 / 4.0);
    let line = |bottom: bool| -> Option<(f32, f32)> {
        let (yl, yr) = (edge(left, bottom)?, edge(right, bottom)?);
        let drop = (yr - yl) / (xr - xl);
        Some((yl - drop * xl, drop))
    };
    let (top, bottom) = (line(false)?, line(true)?);
    // Between its edges, a pixel's leeway, all but a tenth shut and mostly dark; past them, a
    // tenth of what is.
    let (mut between, mut open, mut dark, mut shut, mut past) = (0, 0, 0, 0, 0);
    for (i, &s) in state.iter().enumerate() {
        let (x, y) = ((i % bw) as f32, (i / bw) as f32);
        let inside = (top.0 + top.1 * x - 1.0..=bottom.0 + bottom.1 * x + 1.0).contains(&y);
        between += inside as usize;
        open += (inside && s == 2) as usize;
        dark += (inside && s == 0) as usize;
        shut += (s != 2) as usize;
        past += (!inside && s != 2) as usize;
    }
    if 10 * open > between || 10 * past > shut || (dark as f32) < BAND_DARK * between as f32 {
        return None;
    }
    // The light groups it closes round, each's height and how much of its box it fills.
    let mut holes = Vec::new();
    for i in 0..bw * bh {
        if state[i] == 1 {
            let (n, w, h) = flood(&mut state, bw, i, 3, &mut stack);
            if h >= BAND_LETTER_PX {
                holes.push((h, n as f32 / (w * h) as f32));
            }
        }
    }
    let mut heights: Vec<usize> = holes.iter().map(|l| l.0).collect();
    heights.sort_unstable();
    let middle = *heights.get(heights.len() / 2)?;
    let mut fills: Vec<f32> = (holes.iter())
        .filter(|l| 2 * l.0 >= middle && l.0 <= 2 * middle)
        .map(|l| l.1)
        .collect();
    fills.sort_by(f32::total_cmp);
    if fills.len() < BAND_LETTERS || fills[fills.len() / 2] > BAND_LETTER_FILL {
        return None;
    }
    let (mut ground, mut light) = ([0usize; 256], [0usize; 256]);
    for (i, &s) in state.iter().enumerate() {
        match s {
            0 => ground[grey(i) as usize] += 1,
            3 => light[grey(i) as usize] += 1,
            _ => {}
        }
    }
    let at = |hist: &[usize; 256], share: f32| {
        let n = (share * hist.iter().sum::<usize>() as f32) as usize;
        let mut seen = 0;
        (0..=u8::MAX)
            .find(|&v| {
                seen += hist[v as usize];
                seen > n
            })
            .unwrap_or(u8::MAX)
    };
    if at(&ground, 0.9) - at(&ground, 0.1) > BAND_FLAT {
        return None;
    }
    let (ground, letters) = (at(&ground, 0.5), at(&light, 0.9));
    let on_page = |(y, drop): (f32, f32)| (c.y0 as f32 + y, drop);
    (letters >= ground.saturating_add(BAND_CONTRAST)).then_some(Band {
        c,
        ground,
        letters,
        top: on_page(top),
        bottom: on_page(bottom),
    })
}

/// Mark the light pixels (1) of `state`, `w` wide, 4-connected to pixel `start` with `mark`:
/// how many there are, and how many columns and rows they span.
fn flood(
    state: &mut [u8],
    w: usize,
    start: usize,
    mark: u8,
    stack: &mut Vec<usize>,
) -> (usize, usize, usize) {
    let (mut n, mut b) = (0, [usize::MAX, usize::MAX, 0, 0]);
    state[start] = mark;
    stack.push(start);
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        n += 1;
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        let next = [
            (x > 0).then(|| i - 1),
            (x + 1 < w).then(|| i + 1),
            (y > 0).then(|| i - w),
            (i + w < state.len()).then(|| i + w),
        ];
        for j in next.into_iter().flatten() {
            if state[j] == 1 {
                state[j] = mark;
                stack.push(j);
            }
        }
    }
    (n, b[2] + 1 - b[0], b[3] + 1 - b[1])
}

/// The groups of ink of the page `g`, with any fine print and rules round print painted out of
/// it first ([`without_fine_print`], [`without_rules`]).
fn ink_groups(g: &mut GrayImage) -> Vec<Comp> {
    let mut stack = Vec::new();
    let mut bits = binarise(g);
    let mut comps = components(&bits, g);
    if without_fine_print(g, &mut bits, &comps, &mut stack) {
        bits = binarise(g);
        comps = components(&bits, g);
    }
    match without_rules(g, &mut bits, &comps, &mut stack) {
        true => components(&binarise(g), g),
        false => comps,
    }
}

/// [`without_rules`] on the page `g`, its groups found afresh.
fn rules_painted_out(g: &mut GrayImage) -> bool {
    let mut bits = binarise(g);
    let comps = components(&bits, g);
    without_rules(g, &mut bits, &comps, &mut Vec::new())
}

/// How much the lines of the page `g` slope, in radians (y down: y grows with x by its
/// tangent), as recognition finds it ([`lie`]); 0 for a page turned a quarter, or with few
/// letters.
pub(crate) fn slope(g: &GrayImage) -> f32 {
    let mut g = g.clone();
    let comps = ink_groups(&mut g);
    match lie(&g, &comps) {
        Some((false, slope)) => slope,
        _ => 0.0,
    }
}

/// Fewest letters a page is turned or straightened by: fewer don't show how it lies.
const LIE_LETTERS: usize = 20;

/// How the page `g` lies: whether its lines run down it rather than across, so it is upright
/// turned a quarter clockwise, and then how much they slope, in radians (y down), or 0 when
/// that is too little to matter. Measured on the middles of its letters: those of a line are
/// in a row, close across it and spread along it. None for a page with few letters: they
/// don't show how it lies. `comps` are its groups of ink ([`ink_groups`]).
fn lie(g: &GrayImage, comps: &[Comp]) -> Option<(bool, f32)> {
    let (w, h) = g.dimensions();
    let big = |c: &Comp| c.w().max(c.h());
    let most = 0.1 * w.min(h) as f32;
    // As letter_height, not the plain median: specks and pieces of characters can outnumber
    // the letters, and their rows show no slope (#348).
    let size = letter_size(comps, big, |c| (big(c) as f32) < most)?;
    // From the middle of the page, so that it is measured the same turned any way round: a fax
    // optimised was straightened 0.2° more the right way up than upside down (#321).
    let letters: Vec<(f32, f32)> = (comps.iter())
        .filter(|c| (0.5 * size..=2.0 * size).contains(&(big(c) as f32)))
        .filter(|c| c.pixels as f32 >= 0.06 * (c.w() * c.h()) as f32)
        .map(|c| ((c.x0 + c.x1) as f32, (c.y0 + c.y1) as f32))
        .map(|(x, y)| ((x - w as f32) / 2.0, (y - h as f32) / 2.0))
        .collect();
    if letters.len() < LIE_LETTERS {
        return None;
    }
    // The letters of the page turned a quarter clockwise.
    let down: Vec<(f32, f32)> = letters.iter().map(|&(x, y)| (-y, x)).collect();
    let bin = 0.25 * size;
    let across = |a| rows(&letters, w as f32, h as f32, bin, a);
    let down = |a| rows(&down, h as f32, w as f32, bin, a);
    let (a0, a1) = (best_angle(across), best_angle(down));
    let (s0, s1) = (across(a0.to_radians()), down(a1.to_radians()));
    let turned = s1 > 1.5 * s0;
    let (a, score) = match turned {
        true => (a1, s1 / down(0.0)),
        false => (a0, s0 / across(0.0)),
    };
    // A clear gain over leaving the page level, as Optimise requires.
    let clear = a.abs() >= 0.1 && score > 1.02;
    let slope = if clear { a.to_radians() } else { 0.0 };
    Some((turned, slope))
}

/// How closely `points`, from the middle of a picture `w` x `h`, gather in rows sloping by `a`
/// (radians): the sum of the squares of how many are in each band of rows `bin` high. The
/// bands are laid out five ways, from half a band up to half a band down, alike either side
/// of the middle, and the best is taken: a row of letters split between two bands counts half
/// as much, and lines 12 bands apart, split alike, were measured 2.5° for 2.9°.
fn rows(points: &[(f32, f32)], w: f32, h: f32, bin: f32, a: f32) -> f64 {
    let half = ((h + w * 5f32.to_radians().tan()) / 2.0 / bin).ceil() as i64 + 2;
    let t = a.tan();
    let laid = |shift: f32| {
        let mut count = vec![0u32; 2 * half as usize + 1];
        for &(x, y) in points {
            let i = ((y - x * t) / bin + shift).round() as i64 + half;
            if let Some(c) = count.get_mut(i as usize) {
                *c += 1;
            }
        }
        count.iter().map(|&c| (c as f64).powi(2)).sum::<f64>()
    };
    let shifts = [-0.5, -0.25, 0.0, 0.25, 0.5];
    shifts.map(laid).into_iter().fold(0.0, f64::max)
}

/// `img` turned so lines sloping by `slope` run level, onto a picture large enough for all
/// of it, white around it, and the matrix from its pixels to those of `img`.
pub(crate) fn straightened(img: GrayImage, slope: f32) -> (GrayImage, mx::M) {
    if slope == 0.0 {
        return (img, mx::ID);
    }
    let (s, c) = slope.sin_cos();
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (ow, oh) = (w * c + h * s.abs(), w * s.abs() + h * c);
    let (ow, oh) = (ow.ceil() as u32, oh.ceil() as u32);
    let level = rotate_onto(&img, slope, ow, oh);
    let middle = mx::translate(-(ow as f32) / 2.0, -(oh as f32) / 2.0);
    let (turn, back) = ([c, s, -s, c, 0.0, 0.0], mx::translate(w / 2.0, h / 2.0));
    (level, mx::mul(mx::mul(middle, turn), back))
}

/// From the pixels of a picture `w` x `h` to those of it turned `turns` quarters clockwise.
fn quarter_turns(turns: u8, w: u32, h: u32) -> mx::M {
    let (w, h) = (w as f32, h as f32);
    match turns % 4 {
        1 => [0.0, 1.0, -1.0, 0.0, h, 0.0],
        2 => [-1.0, 0.0, 0.0, -1.0, w, h],
        3 => [0.0, -1.0, 1.0, 0.0, 0.0, w],
        _ => mx::ID,
    }
}

/// A line's picture for the recognition model, and where it is on the page.
struct LinePicture {
    image: GrayImage,
    /// The line straightened, before scaling: its column x is the page's column `x0 + x`,
    /// and its letters are in its rows `rows`.
    crop: GrayImage,
    rows: std::ops::Range<u32>,
    /// The page's x at the picture's left edge, and page pixels per picture pixel.
    x0: f32,
    scale: f32,
}

impl LinePicture {
    /// The line in box `b` of `page` (left, top, right, bottom), sloping by `slope`,
    /// straightened, at least `least` pixels tall and with a margin, white beyond the page:
    /// the model reads a line best with a little space around it. Read `wide` times as wide
    /// as its height makes it ([`widened`]).
    fn new(page: &GrayImage, b: [f32; 4], slope: f32, least: f32, wide: f32) -> Self {
        // The box is taller than the line by how far the line drops across it.
        let line = (b[3] - b[1] - slope.abs() * (b[2] - b[0])).max(1.0);
        let h = line.max(least);
        let m = 0.1 * h;
        let x0 = (b[0] - m).floor();
        let middle = (b[0] + b[2]) / 2.0;
        let y0 = ((b[1] + b[3] - h) / 2.0 - m).floor();
        let w = ((b[2] + m - x0).ceil() as u32).max(1);
        let rows = ((m + (h - line) / 2.0).round() as u32)..((m + (h + line) / 2.0).round() as u32);
        let h = ((h + 2.0 * m).ceil() as u32).max(1);
        let (pw, ph) = page.dimensions();
        let at =
            |px: i64, py: i64| match (0..pw as i64).contains(&px) && (0..ph as i64).contains(&py) {
                true => page.get_pixel(px as u32, py as u32).0[0] as f32,
                false => 255.0,
            };
        let crop = GrayImage::from_fn(w, h, |x, y| {
            let px = x0 as i64 + x as i64;
            let py = y0 + y as f32 + slope * (px as f32 - middle);
            let (row, f) = (py.floor(), py - py.floor());
            let v = at(px, row as i64) * (1.0 - f) + at(px, row as i64 + 1) * f;
            Luma([v.round() as u8])
        });
        let across = (wide * w as f32 * LINE_HEIGHT as f32 / h as f32).round() as u32;
        let across = across.clamp(STEP, MAX_WIDTH);
        LinePicture {
            image: imageops::resize(&crop, across, LINE_HEIGHT, FilterType::Triangle),
            crop,
            rows,
            x0,
            scale: w as f32 / across as f32,
        }
    }

    /// The page's x at the middle of step `t` of the model's output.
    fn at(&self, t: usize) -> f32 {
        self.x0 + (t as f32 + 0.5) * STEP as f32 * self.scale
    }

    /// The step of the model's output whose middle is nearest the page's `x`.
    fn step(&self, x: f32) -> usize {
        let t = (x - self.x0) / (STEP as f32 * self.scale) - 0.5;
        t.round().max(0.0) as usize
    }

    /// The page's x at the middle of the steps a character read, `c`, is in.
    fn middle(&self, c: &(char, usize, usize)) -> f32 {
        (self.at(c.1) + self.at(c.2)) / 2.0
    }
}

/// Where the words found in a line (their boxes, with their margins) are apart: the
/// middle and width of each gap. Words closer than about a third of a letter's height
/// make one box.
fn gaps(found: &[[f32; 4]]) -> Vec<(f32, f32)> {
    let mut lefts: Vec<[f32; 4]> = found.to_vec();
    lefts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut reach = f32::MIN;
    let mut gaps = Vec::new();
    for w in lefts {
        if reach > f32::MIN && w[0] > reach {
            gaps.push(((reach + w[0]) / 2.0, w[0] - reach));
        }
        reach = reach.max(w[2]);
    }
    gaps
}

/// Whether `c` is Chinese or Japanese, which are written without spaces between words: a
/// Han character, kana, or their punctuation and full-width forms.
fn close_set(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x30FF // CJK punctuation, Hiragana, Katakana
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF // Han
        | 0xFF00..=0xFFEF // Full-width and half-width forms
    )
}

/// The words letter-spaced in a line `tall` high, as old books set emphasis and running
/// heads, read as `chars` from its picture `pic`: which of its `gaps` are inside them, and
/// which of the spaces read (#348). Their letters are each a piece of the line between
/// gaps, and the model reads spaces among them. Four or more pieces of one letter, the gaps
/// between them under 0.3 of the line's height and their middle one under 0.2, closer than
/// word spaces, are one word. A piece inside may hold two letters, as the AP of S H AP I R O,
/// the first may have marks before it, the last marks after, as „ and “ of a quote. Arabic
/// letters that don't join the next and Hangul syllables stand apart in any word.
fn letter_spaced(
    pic: &LinePicture,
    chars: &[(char, usize, usize)],
    gaps: &[(f32, f32)],
    tall: f32,
) -> (Vec<bool>, Vec<bool>) {
    let letter = |c: char| {
        c.is_alphabetic()
            && !close_set(c)
            && !matches!(c as u32,
                0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF // Arabic
                | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF // Arabic presentation forms
                | 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7A3 // Hangul
            )
    };
    // The characters read, but spaces, between each two gaps.
    let mut pieces = vec![Vec::new(); gaps.len() + 1];
    for (i, c) in chars.iter().enumerate().filter(|(_, c)| c.0 != ' ') {
        pieces[gaps.partition_point(|g| g.0 < pic.middle(c))].push(i);
    }
    // A piece's letters, one or two together, and whether marks come before and after them;
    // none if it holds anything else.
    let shape = |p: usize| {
        let piece: &Vec<usize> = &pieces[p];
        let at: Vec<usize> = (0..piece.len())
            .filter(|&k| letter(chars[piece[k]].0))
            .collect();
        let (&first, &last) = (at.first()?, at.last()?);
        let marks = piece
            .iter()
            .all(|&i| letter(chars[i].0) || !chars[i].0.is_alphanumeric());
        let together = at.len() <= 2 && last - first + 1 == at.len();
        (marks && together).then_some((at.len(), first > 0, last + 1 < piece.len()))
    };
    let letters = |p: usize| shape(p).map_or(0, |s| s.0);
    let mut inside = vec![false; gaps.len()];
    let mut dropped = vec![false; chars.len()];
    let mut p = 0;
    while p < pieces.len() {
        let Some((_, _, after)) = shape(p) else {
            p += 1;
            continue;
        };
        // On while the next piece is close and of letters without marks before them, to one
        // with marks after.
        let (mut end, mut open) = (p, !after);
        while open && end + 1 < pieces.len() && gaps[end].1 <= 0.3 * tall {
            match shape(end + 1) {
                Some((_, false, after)) => (end, open) = (end + 1, !after),
                _ => break,
            }
        }
        let next = end + 1;
        // Two letters together don't start or end one.
        let mut start = p;
        while start < end && letters(start) == 2 {
            start += 1;
        }
        while end > start && letters(end) == 2 {
            end -= 1;
        }
        let ones = (start..=end).filter(|&q| letters(q) == 1).count();
        let mut wide: Vec<f32> = gaps[start..end].iter().map(|g| g.1).collect();
        wide.sort_by(f32::total_cmp);
        if ones >= 4 && wide[wide.len() / 2] <= 0.2 * tall {
            inside[start..end].fill(true);
            let (from, to) = (pieces[start][0], pieces[end][pieces[end].len() - 1]);
            (from..to)
                .filter(|&i| chars[i].0 == ' ')
                .for_each(|i| dropped[i] = true);
        }
        p = next;
    }
    (inside, dropped)
}

/// The words of the line in box `b` of `page`, read as `chars` from its picture `pic`
/// (each character with its first and last step) and how `likely` each step's reading was,
/// with their boxes: down, the line's; across, the ink between the cuts either side, or
/// where the model read the word if there is none, and how sure the model is of them
/// ([`OcrWord::sure`]). Two letters with one of the line's `gaps` between them are of two
/// words; a Chinese or Japanese character and its neighbour only if the gap is wide.
fn line_words(
    page: &GrayImage,
    b: [f32; 4],
    pic: &LinePicture,
    (chars, likely): (&[(char, usize, usize)], &[f32]),
    gaps: &[(f32, f32)],
) -> Vec<OcrWord> {
    // How sure the model is of a character read at steps `t0` to `t1`: the likeliest of
    // them. The steps at its edges are shared with the nothing read either side, and as
    // likely one as the other. Sure where nothing was read, as of a dash put in.
    let sure_of = |t0: usize, t1: usize| {
        let most = (t0..=t1)
            .filter_map(|t| likely.get(t).copied())
            .reduce(f32::max);
        most.unwrap_or(1.0)
    };
    // Each word with its first and last step and how sure the model is of each of its
    // characters alone, and the first and last step of the space after each but the last.
    let mut words: Vec<(String, usize, usize, Vec<f32>)> = Vec::new();
    let mut spaces: Vec<(usize, usize)> = Vec::new();
    let mut space: Option<(usize, usize)> = None;
    // The model leaves out some spaces that show on the page, more on small print. A gap
    // with a space read beside it is that space, placed only roughly. One without parts
    // words only if about as wide as those: letters set wide apart, for emphasis or in
    // loose old print, have narrower gaps between them. Those of letter-spaced words, and
    // spaces read in them, part nothing.
    let tall = b[3] - b[1];
    let (inside, dropped) = letter_spaced(pic, chars, gaps, tall);
    let mut beside = Vec::new();
    for (&(g, wide), _) in gaps.iter().zip(&inside).filter(|(_, &v)| !v) {
        let between = |p: &[(char, usize, usize)]| pic.at(p[0].2) < g && g < pic.at(p[1].1);
        let Some(k) = chars.windows(2).position(between) else {
            continue;
        };
        let near = &chars[k.saturating_sub(1)..(k + 3).min(chars.len())];
        beside.push((k + 1, wide, near.iter().any(|c| c.0 == ' ')));
    }
    let mut spaced: Vec<f32> = beside.iter().filter(|g| g.2).map(|g| g.1).collect();
    spaced.sort_by(f32::total_cmp);
    let least = spaced.get(spaced.len() / 2).map_or(0.0, |m| 0.6 * m);
    // Korean sets its middle dots without spaces, as in 3·1 or 정치·경제, but about a space
    // from the words either side: a gap beside one parts no words. Greek's ano teleia, the
    // same character, takes a space after it.
    let hangul = chars.iter().any(|c| matches!(c.0 as u32, 0xAC00..=0xD7A3));
    // Nor does one beside a hyphen read between letters or digits: monospaced print sets it
    // nearly a space from a narrow one beside it, as 1, and a date's 2026-02-11 was read
    // 2026-02 -11.
    let hyphen = |k: usize| {
        let letter = |k: usize| chars.get(k).is_some_and(|c| c.0.is_alphanumeric());
        chars[k].0 == '-' && k > 0 && letter(k - 1) && letter(k + 1)
    };
    let mut apart = vec![false; chars.len()];
    for (i, wide, space) in beside {
        let dot = hangul && (chars[i - 1].0 == '·' || chars[i].0 == '·');
        apart[i] = !space && wide >= least && !dot && !hyphen(i - 1) && !hyphen(i);
    }
    for (i, &(c, t0, t1)) in chars.iter().enumerate() {
        if dropped[i] {
            continue;
        }
        if c == ' ' {
            space = Some((space.map_or(t0, |s| s.0), t1));
            continue;
        }
        let gap = match words.last() {
            // Chinese and Japanese are written without spaces: beside one of their characters
            // only a space read or a gap about as wide as the line is tall parts words, and
            // between two of them only the gap.
            Some(w) if close_set(c) || w.0.ends_with(close_set) => {
                let both = close_set(c) && w.0.ends_with(close_set);
                let (from, to) = (pic.at(w.2), pic.at(t0));
                let wide = gaps.iter().any(|&(g, x)| x >= tall && from < g && g < to);
                match (space.take(), both) {
                    (Some(s), false) => Some(s),
                    (Some(s), true) => wide.then_some(s),
                    (None, _) => wide.then_some((w.2, t0)),
                }
            }
            last => {
                let parted = last.filter(|_| apart[i]).map(|w| (w.2, t0));
                space.take().or(parted)
            }
        };
        match (words.last_mut(), gap) {
            (Some(w), None) => {
                w.0.push(c);
                w.2 = t1;
                w.3.push(sure_of(t0, t1));
            }
            (last, gap) => {
                if let (Some(_), Some(s)) = (last, gap) {
                    spaces.push(s);
                }
                words.push((c.to_string(), t0, t1, vec![sure_of(t0, t1)]));
            }
        }
    }
    // The line's ink, straightened: the columns with a pixel darker than halfway between
    // its lightest and darkest.
    let (x0, x1) = (b[0].max(0.0) as u32, (b[2].ceil() as u32).min(page.width()));
    let crop = |x: u32| (x as i64 - pic.x0 as i64) as u32;
    let (mut lo, mut hi) = (255, 0);
    for y in pic.rows.clone() {
        for x in x0..x1 {
            let v = pic.crop.get_pixel(crop(x), y).0[0];
            (lo, hi) = (lo.min(v), hi.max(v));
        }
    }
    let mid = ((lo as u32 + hi as u32) / 2) as u8;
    let darkest: Vec<u8> = (x0..x1)
        .map(|x| {
            let rows = pic.rows.clone();
            let column = rows.map(|y| pic.crop.get_pixel(crop(x), y).0[0]);
            column.min().unwrap_or(255)
        })
        .collect();
    let ink: Vec<bool> = darkest.iter().map(|&v| hi > lo && v < mid).collect();
    // Ink too faint for that: a quarter of the way from the lightest to the darkest. A scan
    // draws a letter's thin strokes grey, lighter than halfway: 는's across, between its
    // uprights.
    let faint = (hi as u32 - (hi as u32).saturating_sub(lo as u32) / 4) as u8;
    let marked: Vec<bool> = darkest.iter().map(|&v| hi > lo && v < faint).collect();
    let half = 0.5 * STEP as f32 * pic.scale;
    // Where each word ends and the next begins: the middle of the widest gap in the ink
    // from the one's last character to the other's first, or of the space if there is no
    // gap. The model places a space only roughly, at times in the next word's first letter,
    // and words whose boxes touch are read back as one.
    let cuts: Vec<f32> = (words.windows(2).zip(&spaces))
        .map(|(pair, &(s0, s1))| {
            let from = ((pic.at(pair[0].2) - half).max(x0 as f32) as u32).min(x1);
            let to = ((pic.at(pair[1].1) + half).ceil() as u32).clamp(from, x1);
            let (mut widest, mut run) = (None::<(u32, u32)>, None);
            for x in from..=to {
                match (x < to && !ink[(x - x0) as usize], run) {
                    (true, None) => run = Some(x),
                    (false, Some(r)) => {
                        if widest.is_none_or(|(a, z)| x - r > z - a) {
                            widest = Some((r, x));
                        }
                        run = None;
                    }
                    _ => {}
                }
            }
            match widest {
                Some((a, z)) => (a + z) as f32 / 2.0,
                None => (pic.at(s0) + pic.at(s1)) / 2.0,
            }
        })
        .collect();
    // Where ink beside a word that the model read nothing in is parted from it: the middle of
    // the first gap about a space wide, from `at` in the word towards `end`, past `edge`, with
    // ink past it before `end`. A tick box beside a label (#234) isn't the label's. The edge
    // is half a step past the word's first or last step: the model reads a letter a little
    // after its ink, and the gap in 12 between Helvetica's 1 and 2, before the step the 1 was
    // read at, parted the 1 from its word. The gap is paper, no ink in it however faint: a
    // Korean scan's 는, read at its first upright, its strokes across grey, lost the rest.
    let parted = |at: f32, edge: f32, end: f32| -> Option<f32> {
        let wide = 0.2 * tall;
        let inked = |x: i64| x >= x0 as i64 && x < x1 as i64 && marked[(x - x0 as i64) as usize];
        let step = if end < at { -1 } else { 1 };
        let beyond = |c: f32| (c - edge) * step as f32 > 0.0;
        let (mut x, stop) = (at.round() as i64, end.round() as i64);
        let mut run: Option<i64> = None;
        while x != stop {
            match (inked(x), run) {
                (false, None) => run = Some(x),
                (true, Some(r)) => {
                    let middle = (x + r) as f32 / 2.0;
                    if (x - r).abs() as f32 >= wide && beyond(middle) {
                        return Some(middle);
                    }
                    run = None;
                }
                _ => {}
            }
            x += step;
        }
        None
    };
    (words.into_iter().enumerate())
        .map(|(i, (text, t0, t1, own))| {
            let from = if i == 0 { b[0] } else { cuts[i - 1] };
            let to = cuts.get(i).copied().unwrap_or(b[2]);
            let (read0, read1) = (pic.at(t0), pic.at(t1));
            let from = parted(read0 + half, read0 - half, from).map_or(from, |c| c.max(from));
            let to = parted(read1 - half, read1 + half, to).map_or(to, |c| c.min(to));
            let cols = |x: &u32| (from..to).contains(&(*x as f32)) && ink[(x - x0) as usize];
            let first = (x0..x1).find(cols);
            let last = (x0..x1).rev().find(cols);
            let (left, right) = match (first, last) {
                (Some(f), Some(l)) => (f as f32, l as f32 + 1.0),
                _ => (pic.at(t0) - half, pic.at(t1) + half),
            };
            let whole = own.iter().copied().fold(1.0f32, f32::min);
            let sure = (text.chars().zip(own))
                .map(|(c, own)| if close_set(c) { own } else { whole })
                .collect();
            OcrWord {
                text,
                bbox: [left, b[1], right, b[3]],
                sure,
            }
        })
        .collect()
}

/// `lines` without the words that land on the page's own words, `own`: words the page has
/// as text already, their boxes in the same pixels as the words'. A line left without words
/// goes.
fn without_own(lines: Vec<OcrLine>, own: &[[f32; 4]]) -> Vec<OcrLine> {
    let area = |b: [f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    // Half the smaller box covered by the other.
    let on_own = |w: &OcrWord| {
        let b = w.bbox;
        own.iter().any(|o| {
            let (x0, y0) = (b[0].max(o[0]), b[1].max(o[1]));
            let both = area([x0, y0, b[2].min(o[2]), b[3].min(o[3])]);
            both > 0.0 && both >= 0.5 * area(b).min(area(*o))
        })
    };
    (lines.into_iter())
        .map(|mut l| {
            l.words.retain(|w| !on_own(w));
            l
        })
        .filter(|l| !l.words.is_empty())
        .collect()
}

/// What a page, or a box on it, is read against: the boxes of the words the page has as
/// text already, in displayed-page points (y down), and the recognised text that what is
/// read replaces.
struct Target {
    own: Vec<[f32; 4]>,
    replaces: Replaces,
}

/// The recognised text on a page that what is read on it replaces.
#[derive(Clone, Copy)]
enum Replaces {
    Nothing,
    /// All of it.
    Page,
    /// The lines inside a box, in displayed-page points (y down), as [`within`] tells.
    Area([f32; 4]),
}

/// The box of line `t`'s words in displayed-page points (y down), `to_vis` taking its
/// page's space there: `None` when it has no words.
pub(crate) fn line_box(t: &TextData, to_vis: mx::M) -> Option<[f32; 4]> {
    (ordered_words(&[t], to_vis, Reading::Drawn).into_iter())
        .map(|(w, _, _)| w.bbox)
        .reduce(|b, w| {
            [
                b[0].min(w[0]),
                b[1].min(w[1]),
                b[2].max(w[2]),
                b[3].max(w[3]),
            ]
        })
}

/// Boxes drawn on pages, (page, box in displayed-page points), each box's corners put in order:
/// left, top, right, bottom. A box with a side that isn't a number is refused.
pub(crate) fn ordered_areas(areas: &[(usize, [f32; 4])]) -> Result<Vec<(usize, [f32; 4])>> {
    (areas.iter())
        .map(|&(p, a)| {
            if !a.iter().all(|v| v.is_finite()) {
                bail!("the area {a:?} on page {} isn't a box", p + 1);
            }
            let a = [
                a[0].min(a[2]),
                a[1].min(a[3]),
                a[0].max(a[2]),
                a[1].max(a[3]),
            ];
            Ok((p, a))
        })
        .collect()
}

/// Whether a line's box `b` is inside box `area`, as near its edge as a quarter of the
/// line's height.
pub(crate) fn within(b: [f32; 4], area: [f32; 4]) -> bool {
    let near = 0.25 * (b[3] - b[1]);
    b[0] >= area[0] - near
        && b[1] >= area[1] - near
        && b[2] <= area[2] + near
        && b[3] <= area[3] + near
}

/// Why a box isn't read when its text isn't upright, `turns` quarter turns clockwise from it.
fn turned_area(turns: u8) -> String {
    let lies = match turns {
        2 => "is upside down",
        _ => "lies on its side",
    };
    format!(
        "the text in the area {lies}: turn the page so it reads upright, recognise the area, \
         and turn the page back if wanted"
    )
}

/// The picture `b` in grey.
pub(crate) fn luma(b: render::Bitmap) -> Result<GrayImage> {
    let luma: Vec<u8> = (b.rgba.as_chunks::<4>().0.iter())
        .map(|px| ((px[0] as u32 * 299 + px[1] as u32 * 587 + px[2] as u32 * 114) / 1000) as u8)
        .collect();
    GrayImage::from_raw(b.width as u32, b.height as u32, luma)
        .ok_or_else(|| anyhow!("the page's picture does not match its size"))
}

impl Pdf {
    /// Recognise the text on `pages` (0-based) and add it as an invisible, searchable,
    /// selectable text layer. Pages with recognised text ([`TextData::recognised`]) are
    /// skipped, so running this twice adds nothing; [`Pdf::ocr_pages_again`] reads them
    /// again. Pages with text of their own are skipped too, unless a picture covers half the
    /// page or more, as on a scan with a page number or a stamp: those are read, and words
    /// that land on the page's own text are left out. Run [`Pdf::optimize_scans`] first if
    /// wanted: it does not straighten pages that have text.
    pub fn ocr_pages(&mut self, pages: &[usize], ocr: &Ocr) -> Result<Vec<(usize, OcrResult)>> {
        let asked: Vec<_> = pages.iter().map(|&p| (p, None)).collect();
        self.ocr_with(&asked, ocr, false)
    }

    /// The scans among `pages` (0-based) that [`Pdf::ocr_pages`] would read, as Detect fields
    /// recognises them first (#234): a picture covering half the page or more, no recognised
    /// text, and no text of its own but what a page number or a stamp adds. Each once, in the
    /// order given. Refused for a page that isn't there.
    pub fn pages_to_recognise(&self, pages: &[usize]) -> Result<Vec<usize>> {
        let ids = self.page_ids();
        if let Some(&bad) = pages.iter().find(|&&p| p >= ids.len()) {
            bail!("no page {}", bad + 1);
        }
        let mut seen = HashSet::new();
        let scan = |id| {
            (self.parse_page_of(id)).is_ok_and(|parsed| self.large_picture(id, &parsed))
                && self.ocr_target(id, false).is_ok()
        };
        Ok((pages.iter().copied())
            .filter(|&p| seen.insert(p) && scan(ids[p]))
            .collect())
    }

    /// [`Pdf::ocr_pages`], a few pages at a time, so Detect fields can stop while it
    /// recognises scans first (#234): `stop` is asked before each few and once all are read,
    /// and `done` told how many pages are read after each few. All or nothing: `None`, with
    /// nothing changed, once `stop` says so.
    pub fn ocr_pages_stoppable(
        &mut self,
        pages: &[usize],
        ocr: &Ocr,
        stop: &dyn Fn() -> bool,
        done: &dyn Fn(usize),
    ) -> Result<Option<Vec<(usize, OcrResult)>>> {
        // As many as are read at once.
        let few = rayon::current_num_threads().max(1);
        let stopped = std::cell::Cell::new(false);
        let halt = || {
            stopped.set(stop());
            stopped.get()
        };
        let read = self.atomically(|p| {
            let (mut out, mut n) = (Vec::new(), 0);
            for some in pages.chunks(few) {
                if halt() {
                    bail!("stopped");
                }
                out.extend(p.ocr_pages(some, ocr)?);
                n += some.len();
                done(n);
            }
            if halt() {
                bail!("stopped");
            }
            Ok(out)
        });
        match read {
            Err(_) if stopped.get() => Ok(None),
            read => read.map(Some),
        }
    }

    /// [`Pdf::ocr_pages`], with pages that have recognised text read again: their recognised
    /// text is replaced with what is read, or kept when nothing is, in forms the page draws
    /// too, as [`Pdf::remove_recognised_text`] takes it off.
    pub fn ocr_pages_again(
        &mut self,
        pages: &[usize],
        ocr: &Ocr,
    ) -> Result<Vec<(usize, OcrResult)>> {
        let asked: Vec<_> = pages.iter().map(|&p| (p, None)).collect();
        self.ocr_with(&asked, ocr, true)
    }

    /// Recognise the text in boxes drawn on pages, each (page, 0-based; box, in
    /// displayed-page points: left, top, right, bottom, y down), and add it as
    /// [`Pdf::ocr_pages`] does, whatever text the pages have: a picture of text in an
    /// ordinary page. Words that land on the page's own text are left out. The page's
    /// recognised lines inside a box, as near its edge as a quarter of their height, are
    /// replaced with what is read there, or kept when nothing is, in forms the page draws too,
    /// as [`Pdf::remove_recognised_text`] takes them off; a line crossing its edge is kept,
    /// and what is read on it left out. Boxes on one page read the lines they share
    /// once. A box isn't turned or straightened with its page: text lying on its side or
    /// upside down in it is left, with the reason. One result a box, in the order asked.
    pub fn ocr_areas(
        &mut self,
        areas: &[(usize, [f32; 4])],
        ocr: &Ocr,
    ) -> Result<Vec<(usize, OcrResult)>> {
        let asked: Vec<_> = (ordered_areas(areas)?.into_iter())
            .map(|(p, a)| (p, Some(a)))
            .collect();
        self.ocr_with(&asked, ocr, false)
    }

    /// Read what is `asked`, (page, 0-based; a box on it, or the whole page), as
    /// [`Pdf::ocr_pages`] or [`Pdf::ocr_areas`], `again` as [`Pdf::ocr_pages_again`].
    fn ocr_with(
        &mut self,
        asked: &[(usize, Option<[f32; 4]>)],
        ocr: &Ocr,
        again: bool,
    ) -> Result<Vec<(usize, OcrResult)>> {
        let ids = self.page_ids();
        if let Some(&(bad, _)) = asked.iter().find(|(p, _)| *p >= ids.len()) {
            bail!("no page {}", bad + 1);
        }
        check_fonts(ocr.language, layer_writes)?;
        // Each by its place in `asked`. A page asked twice is read once.
        let mut todo: Vec<(usize, Target)> = Vec::new();
        let mut out: Vec<(usize, OcrResult)> = Vec::new();
        let mut whole = HashSet::new();
        for (i, &(p, area)) in asked.iter().enumerate() {
            let target = match area {
                None if !whole.insert(p) => continue,
                None => self.ocr_target(ids[p], again),
                Some(a) => self.area_target(ids[p], a),
            };
            match target {
                Ok(t) => todo.push((i, t)),
                Err(why) => out.push((i, OcrResult::Skipped(why))),
            }
        }
        let hp = render::load(self.drawing_snapshot()?, None)?;
        let found: Vec<PageRead> = todo
            .par_iter()
            .map(|&(i, _)| {
                let (p, area) = asked[i];
                let read = || -> Result<(Upright, f32)> {
                    let r = render::Renderer::new(&hp);
                    let (w, h) = r.page_size(p)?;
                    let scale = (OCR_DPI / 72.0).min(MAX_SIDE / w.max(h).max(1.0));
                    let Some(a) = area else {
                        return Ok((ocr.read_upright(luma(r.render(p, scale)?)?, true)?, scale));
                    };
                    let a = [a[0].max(0.0), a[1].max(0.0), a[2].min(w), a[3].min(h)];
                    if a[2] <= a[0] || a[3] <= a[1] {
                        bail!("the area is outside the page");
                    }
                    let (x, y) = ((a[0] * scale).floor(), (a[1] * scale).floor());
                    let region = render::Region {
                        x: x as u32,
                        y: y as u32,
                        width: ((a[2] * scale).ceil() - x) as u32,
                        height: ((a[3] * scale).ceil() - y) as u32,
                    };
                    // The box is read in the page's picture, white around it: what is too
                    // large to be text, or at the scanner's edge, is so for the page.
                    let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);
                    let mut img = GrayImage::from_pixel(pw, ph, Luma([255]));
                    let part = luma(r.render_region(p, scale, region)?)?;
                    imageops::replace(&mut img, &part, x as i64, y as i64);
                    Ok((ocr.read_upright(img, false)?, scale))
                };
                read().map_err(|e| format!("{e:#}"))
            })
            .collect();
        // The words read in each page's boxes so far, in displayed-page points (y down): a
        // later box over them leaves them out.
        let mut boxed: HashMap<usize, Vec<[f32; 4]>> = HashMap::new();
        let mut read = Vec::new();
        for ((i, target), r) in todo.iter().zip(found) {
            let (p, area) = asked[*i];
            let earlier = boxed.get(&p).map(Vec::as_slice).unwrap_or_default();
            let own: Vec<[f32; 4]> = target.own.iter().chain(earlier).copied().collect();
            let r = r.map(|(mut up, scale)| {
                let to_boxes = mx::mul([scale, 0.0, 0.0, scale, 0.0, 0.0], up.from_shown);
                let own: Vec<[f32; 4]> = (own.iter())
                    .map(|&b| mx::transform_rect(to_boxes, b))
                    .collect();
                up.lines = without_own(std::mem::take(&mut up.lines), &own);
                (up, scale)
            });
            match r {
                Err(why) => out.push((*i, OcrResult::Skipped(why))),
                Ok((up, _)) if up.turns != 0 && area.is_some() => {
                    out.push((*i, OcrResult::Skipped(turned_area(up.turns))))
                }
                Ok((up, _)) if up.lines.is_empty() => {
                    let why = match own.is_empty() {
                        true => "no text found",
                        false => "no text found besides the page's own",
                    };
                    out.push((*i, OcrResult::Skipped(why.into())))
                }
                Ok((up, scale)) => {
                    if area.is_some() {
                        let down = 1.0 / scale;
                        let to_points = mx::mul(up.to_page, [down, 0.0, 0.0, down, 0.0, 0.0]);
                        let words = up.lines.iter().flat_map(|l| &l.words);
                        (boxed.entry(p).or_default())
                            .extend(words.map(|w| mx::transform_rect(to_points, w.bbox)));
                    }
                    read.push((*i, up, scale));
                }
            }
        }
        // The recognised text replaced, by page: what the reads that found text replace.
        let mut replaced: BTreeMap<usize, Vec<Replaces>> = BTreeMap::new();
        for (i, target) in todo.iter().filter(|(i, _)| read.iter().any(|r| r.0 == *i)) {
            (replaced.entry(asked[*i].0).or_default()).push(target.replaces);
        }
        replaced.retain(|_, r| r.iter().any(|r| !matches!(r, Replaces::Nothing)));
        let layers: Vec<_> = (read.iter())
            .map(|(i, up, scale)| (ids[asked[*i].0], &up.lines[..], *scale, up.to_page))
            .collect();
        self.atomically(|pdf| {
            // The text read replaces the recognised text it was read over.
            for (&p, replaces) in &replaced {
                let to_vis = pdf.to_shown(ids[p]).map_err(|why| anyhow!(why))?;
                let choose = |t: &TextData| {
                    replaces.iter().any(|r| match r {
                        Replaces::Nothing => false,
                        Replaces::Page => true,
                        Replaces::Area(a) => line_box(t, to_vis).is_some_and(|b| within(b, *a)),
                    })
                };
                match pdf.stripped(ids[p], &choose) {
                    Ok(Some(s)) => pdf.put_stripped(ids[p], s)?,
                    Ok(None) => {}
                    Err(why) => bail!(why),
                }
            }
            // A page read turned is shown so, before its text is written as it reads.
            for (i, up, _) in read.iter().filter(|(_, up, _)| up.turns != 0) {
                pdf.rotate_pages(&[asked[*i].0], 90 * up.turns as i64)?;
            }
            pdf.add_text_layers(&layers)
        })?;
        for (i, up, _) in read {
            let words = up.lines.iter().map(|l| l.words.len()).sum();
            let uncertain = (up.lines.iter().flat_map(|l| &l.words))
                .flat_map(|w| w.pieces())
                .filter(|p| p.1)
                .count();
            // A box's text can't be straightened on its own, so its tilt isn't told.
            let tilted = up.slope.abs() >= SHOWN_TILT && asked[i].1.is_none();
            let added = OcrResult::Added {
                lines: up.lines.len(),
                words,
                uncertain,
                turned: 90 * up.turns as u16,
                tilted: tilted.then(|| up.slope.to_degrees()),
            };
            out.push((i, added));
        }
        out.sort_by_key(|(i, _)| *i);
        Ok(out.into_iter().map(|(i, r)| (asked[i].0, r)).collect())
    }

    /// What the page with object `page` is read against, if it is to be read
    /// ([`Pdf::ocr_pages`]): the page's own text, and, `again`, its recognised text, which
    /// is read again; or why it isn't read.
    fn ocr_target(&self, page: ObjectId, again: bool) -> std::result::Result<Target, String> {
        let parsed =
            (self.parse_page_of(page)).map_err(|e| format!("cannot read the page: {e}"))?;
        let lines: Vec<&TextData> = parsed.text_lines().collect();
        let recognised = lines.iter().any(|t| t.recognised());
        if recognised && !again {
            return Err("the page already has recognised text".into());
        }
        // Planned now, so a page whose recognised text can't be taken off isn't read.
        let replaces = match recognised {
            true => self.stripped(page, &|_| true).map(|_| Replaces::Page)?,
            false => Replaces::Nothing,
        };
        let own: Vec<&TextData> = lines.into_iter().filter(|t| !t.recognised()).collect();
        // Text shown that isn't read as lines is the page's own, and where it is isn't known.
        let unread = own.is_empty() && !recognised && parsed.shows_text();
        if unread || !(own.is_empty() || recognised || self.large_picture(page, &parsed)) {
            return Err("the page already has text".into());
        }
        let words = ordered_words(&own, self.to_shown(page)?, Reading::Drawn);
        Ok(Target {
            own: words.into_iter().map(|(w, _, _)| w.bbox).collect(),
            replaces,
        })
    }

    /// The transform from the space of the page with object `page` to displayed-page points
    /// (y down).
    pub(crate) fn to_shown(&self, page: ObjectId) -> std::result::Result<mx::M, String> {
        let (vd, _, _) = self.vis_down(page);
        mx::inv(vd).ok_or_else(|| "cannot read the page: degenerate page transform".into())
    }

    /// What a box on the page with object `page` is read against ([`Pdf::ocr_areas`]),
    /// `area` in displayed-page points (y down): the page's recognised lines inside it, in its
    /// content and in the forms it draws, are replaced, and the rest of the page's text is its
    /// own. Or why it isn't read.
    fn area_target(&self, page: ObjectId, area: [f32; 4]) -> std::result::Result<Target, String> {
        let parsed =
            (self.parse_page_of(page)).map_err(|e| format!("cannot read the page: {e}"))?;
        // The page's text lines, those of its content, then those in forms.
        let lines: Vec<&TextData> = parsed.text_lines().collect();
        if lines.is_empty() && parsed.shows_text() {
            return Err("the page has text whose place isn't known, which could be doubled".into());
        }
        let to_vis = self.to_shown(page)?;
        let inside = |t: &TextData| line_box(t, to_vis).is_some_and(|b| within(b, area));
        let replaced: Vec<bool> = lines.iter().map(|t| t.recognised() && inside(t)).collect();
        let replaces = match replaced.contains(&true) {
            // Planned now, so an area whose recognised text can't be taken off isn't read.
            true => self.stripped(page, &inside).map(|_| Replaces::Area(area))?,
            false => Replaces::Nothing,
        };
        let own = (ordered_words(&lines, to_vis, Reading::Drawn).into_iter())
            .filter(|(_, li, _)| !replaced[*li])
            .map(|(w, _, _)| w.bbox)
            .collect();
        Ok(Target { own, replaces })
    }

    /// Take the recognised text off `pages` (0-based): invisible text as OCR adds it
    /// ([`TextData::recognised`]), in a page's content or in the forms it draws, as ocrmypdf
    /// adds it or an app arranging pages puts a whole page in one. The pages look as they
    /// did, and keep their own text, invisible text that clips too. A form drawing more is
    /// drawn as a copy without its recognised text, and the fonts and forms only the
    /// recognised text used leave the resources that held them.
    pub fn remove_recognised_text(&mut self, pages: &[usize]) -> Result<Vec<(usize, OcrResult)>> {
        let ids = self.page_ids();
        if let Some(&bad) = pages.iter().find(|&&p| p >= ids.len()) {
            bail!("no page {}", bad + 1);
        }
        let mut asked = HashSet::new();
        self.atomically(|pdf| {
            let mut out = Vec::new();
            for &p in pages.iter().filter(|&&p| asked.insert(p)) {
                let r = match pdf.stripped(ids[p], &|_| true) {
                    Ok(None) => OcrResult::Skipped("the page has no recognised text".into()),
                    Ok(Some(s)) => {
                        let lines = s.lines;
                        pdf.put_stripped(ids[p], s)?;
                        OcrResult::Removed { lines }
                    }
                    Err(why) => OcrResult::Skipped(why),
                };
                out.push((p, r));
            }
            Ok(out)
        })
    }

    /// Each page's recognised lines added on top of it as invisible text: (page, its
    /// lines, the scale their word boxes are in, the matrix from their pixels to those of the
    /// displayed page at that scale). A page given more than once, for boxes read on it, has
    /// them in one layer. One pen writes them all, so its fonts hold what every page needs:
    /// Helvetica itself when the text is all Western European, Liberation Sans embedded when
    /// not, and installed fonts for Chinese, Japanese and Korean, and for Arabic, unshaped
    /// as no one sees it ([`crate::layout::Setter::invisible`]).
    pub(crate) fn add_text_layers(
        &mut self,
        layers: &[(ObjectId, &[OcrLine], f32, mx::M)],
    ) -> Result<()> {
        if layers.is_empty() {
            return Ok(());
        }
        // Lines with text written right to left are written as they show.
        let as_they_show: Vec<Vec<OcrLine>> = (layers.iter())
            .map(|(_, lines, ..)| {
                (lines.iter())
                    .map(|l| as_shown(l).unwrap_or_else(|| l.clone()))
                    .collect()
            })
            .collect();
        // Each piece of a word a line of the pen's, as it is written ([`OcrWord::written`]):
        // with the space after the word but the last of a line's.
        let words: Vec<String> = (as_they_show.iter().flatten())
            .flat_map(|line| {
                let last = line.words.len().saturating_sub(1);
                (line.words.iter().enumerate())
                    .flat_map(move |(i, w)| w.written(i < last).into_iter().map(|p| p.0))
            })
            .collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let setter = (self.setter(FontChoice::default(), &words.concat())).invisible();
        let pen = self.pen_with(&setter, &words)?;
        let mut shown = 0;
        let mut pages: Vec<(ObjectId, Vec<String>, Vec<u8>)> = Vec::new();
        for (&(page, _, scale, to_page), lines) in layers.iter().zip(&as_they_show) {
            let at = match pages.iter().position(|(p, ..)| *p == page) {
                Some(at) => at,
                None => {
                    let names = self.font_names(page, FONT_PREFIX, pen.fonts())?;
                    pages.push((page, names, Vec::new()));
                    pages.len() - 1
                }
            };
            let names = &pages[at].1;
            let layer = self.text_layer(page, (lines, scale, to_page), &names[0], |text, size| {
                let shows = pen.content(shown, size, names);
                shown += 1;
                (setter.width(text, size), shows)
            });
            pages[at].2.extend(layer);
        }
        for (page, _, layer) in pages {
            self.wrap_contents(page, None, Some(layer))?;
        }
        Ok(())
    }

    /// Content stream drawing `lines` as invisible text. Word boxes are in pixels that
    /// `to_page` takes to those of the displayed page rendered at `scale`: the lines run
    /// across them, and along the matrix on the page. Each line is written level, at the
    /// height it crosses the middle of the page's text, each word over where it shows across
    /// it: Poppler (Evince, Okular, `pdftotext`) reads text written sloping in pieces, and
    /// each line across its own middle, a short line after a long one among the long one's
    /// words and a table's rows a word to a line. Lines of one size of print are written at
    /// one size ([`shared_sizes`]), as Poppler reads lines of sizes apart out of order, and a
    /// table's cells each at its own. `font` is the page's name for the pen's first font, and
    /// `word(text, size)` is how wide a piece of a word ([`OcrWord::written`]) is at `size`
    /// and what shows it (the pen's next line). A piece the model is unsure of is written in
    /// a tag of its own ([`crate::uncertain`]).
    fn text_layer(
        &self,
        page: ObjectId,
        (lines, scale, to_page): (&[OcrLine], f32, mx::M),
        font: &str,
        mut word: impl FnMut(&str, f32) -> (f32, String),
    ) -> Vec<u8> {
        let (m, _, vh) = self.visual_matrix(page);
        let mut s = format!(
            "q {} {} {} {} {} {} cm\n",
            m[0], m[1], m[2], m[3], m[4], m[5]
        );
        let (left, right) = (lines.iter().flat_map(|l| &l.words))
            .fold((f32::MAX, f32::MIN), |(l, r), w| {
                (l.min(w.bbox[0]), r.max(w.bbox[2]))
            });
        let middle = (left + right) / 2.0;
        // Each line's box, (left, top, right, bottom).
        let boxes: Vec<[f32; 4]> = (lines.iter())
            .map(|l| {
                let edge = |i: usize| l.words.iter().map(move |w| w.bbox[i]);
                [
                    edge(0).fold(f32::MAX, f32::min),
                    edge(1).fold(f32::MAX, f32::min),
                    edge(2).fold(f32::MIN, f32::max),
                    edge(3).fold(f32::MIN, f32::max),
                ]
            })
            .collect();
        // Each line's size from its box, which runs from ascender to descender: about
        // 1.15 em in Helvetica. Each is weighted by how long the line is.
        let own: Vec<(f32, f32)> = (boxes.iter())
            .map(|b| {
                let (height, width) = (b[3] - b[1], b[2] - b[0]);
                ((height / scale / 1.15).max(1.0), width.max(1.0))
            })
            .collect();
        // A table's cells, lines much shorter than the text's with one such beside them, share
        // sizes among themselves, apart from the text's: written at the text's, cells in print
        // a little smaller stood taller than it, and rows close together read as one block,
        // cut a column at a time. The text's width is the middle of the lines', each counted
        // by its width. A row read as one line is its cells an em and a half or more apart,
        // each short: written at the text's size, Poppler read a receipt's rows apart, and
        // each at its own, a form's rows out of order. A table has two rows or more: the next
        // line above or below a cell, across from it, is a cell too. A row of the text cut by
        // a wide gap, as a redaction leaves, is two short lines side by side, but between the
        // text's: taken for a table's, Poppler read it out of its paragraph.
        let widths: Vec<(f32, f32)> = own.iter().map(|&(_, w)| (w, w)).collect();
        let text_width = middle_size(&widths, &(0..own.len()).collect::<Vec<_>>());
        let cells: Vec<(f32, usize)> = (lines.iter().zip(&own))
            .map(|(l, &(size, _))| {
                let gap = 1.5 * size * scale;
                let runs = l.words.chunk_by(|a, b| b.bbox[0] - a.bbox[2] < gap);
                runs.fold((0.0f32, 0), |(widest, n), r| {
                    (widest.max(r[r.len() - 1].bbox[2] - r[0].bbox[0]), n + 1)
                })
            })
            .collect();
        let short = |i: usize| cells[i].0 < 0.5 * text_width;
        let beside = |i: usize, j: usize| {
            let (a, b) = (boxes[i], boxes[j]);
            let level = a[3].min(b[3]) - a[1].max(b[1]) > 0.5 * (a[3] - a[1]).min(b[3] - b[1]);
            level && (a[2] < b[0] || b[2] < a[0])
        };
        let table = |i: usize| cells[i].1 > 1 || (0..lines.len()).any(|j| short(j) && beside(i, j));
        let cell: Vec<bool> = (0..lines.len()).map(|i| short(i) && table(i)).collect();
        // Whether the next line above or below line `i`, across from it, is a cell.
        let cell_next = |i: usize, below: bool| {
            let y = |k: usize| boxes[k][1] + boxes[k][3];
            let across = |j: usize| boxes[i][0] < boxes[j][2] && boxes[j][0] < boxes[i][2];
            (0..lines.len())
                .filter(|&j| across(j) && y(j) != y(i) && (y(j) > y(i)) == below)
                .min_by(|&a, &b| (y(a) - y(i)).abs().total_cmp(&(y(b) - y(i)).abs()))
                .is_some_and(|j| cell[j])
        };
        let (in_tables, text): (Vec<usize>, Vec<usize>) =
            (0..lines.len()).partition(|&i| cell[i] && (cell_next(i, false) || cell_next(i, true)));
        let mut sizes = vec![0.0; lines.len()];
        for group in [text, in_tables] {
            let shared = shared_sizes(&group.iter().map(|&i| own[i]).collect::<Vec<_>>());
            for (&i, size) in group.iter().zip(shared) {
                sizes[i] = size;
            }
        }
        for (((line, &(own, _)), &size), b) in lines.iter().zip(&own).zip(&sizes).zip(&boxes) {
            if line.words.is_empty() {
                continue;
            }
            let (top, bottom) = (b[1], b[3]);
            // A line clearly shorter than its size, with tall letters and none below the line,
            // sits where its size puts it from its top: from its bottom, it sat as high as a
            // descender is long, and a table's rows close together read as one block.
            let baseline = match own < 0.9 * size && tall_and_level(&line.text()) {
                true => top + (1.15 - 0.21) * size * scale,
                false => bottom - 0.21 * own * scale,
            };
            let (_, y) = mx::apply(to_page, middle, baseline);
            let y = vh - y / scale;
            let _ = writeln!(s, "BT 3 Tr /{font} {size:.2} Tf");
            // Poppler takes a line of one-letter words for letter-spaced text, and runs them
            // together where they are under 0.4 em apart: a table's "4 x 6 m" read "4x6 m".
            let apart = match line.words.iter().all(|w| w.text.chars().count() == 1) {
                true => (0.25 * own).max(0.45 * size),
                false => 0.25 * own,
            };
            for (i, w) in line.words.iter().enumerate() {
                let x = mx::apply(to_page, w.bbox[0], baseline).0;
                // A word ends about a space before the next, or `apart`: a box can reach the
                // next where no gap shows in the ink (a rule under a form's line), and words
                // without a gap between them read back as one. Boxes overlapping further are
                // of lines grouped wrongly, which giving up most of a word doesn't mend.
                let before = (line.words.get(i + 1)).map(|n| n.bbox[0] - apart * scale);
                let end = match before {
                    Some(e) if e >= (w.bbox[0] + w.bbox[2]) / 2.0 => w.bbox[2].min(e),
                    _ => w.bbox[2],
                };
                let width = (mx::apply(to_page, end, baseline).0 - x) / scale;
                let (mut natural, mut shows) = (0.0, String::new());
                // As wide as its letters: the space after it is left past its box.
                for (text, unsure) in w.written(i + 1 < line.words.len()) {
                    let (wide, show) = word(text.trim_end(), size);
                    natural += wide;
                    match unsure {
                        true => {
                            let tag = crate::uncertain::TAG;
                            let _ = write!(shows, "/{tag} BMC {} EMC ", show.trim_end());
                        }
                        false => {
                            let _ = write!(shows, "{} ", show.trim_end());
                        }
                    }
                }
                let tz = (100.0 * width / natural.max(0.1)).clamp(10.0, 1000.0);
                let shows = shows.trim_end();
                let x = x / scale;
                let _ = writeln!(s, "{tz:.1} Tz 1 0 0 1 {x:.2} {y:.2} Tm {shows}");
            }
            s.push_str("ET\n");
        }
        s.push_str("Q\n");
        s.into_bytes()
    }
}

/// The size each line is written at, from its own size and weight, (size, weight): lines
/// within a quarter or so of the middle size of those left, each counted by its weight, are
/// taken for one size of print and written at the middle of theirs, and so on until none are
/// left. A line's own size is about a fifth smaller without letters below the line, and
/// varies a tenth or so with the scan. Headings and fine print are further apart and keep
/// sizes of their own, but those closer join the text's (#338).
fn shared_sizes(own: &[(f32, f32)]) -> Vec<f32> {
    let mut sizes = vec![0.0; own.len()];
    let mut left: Vec<usize> = (0..own.len()).collect();
    while !left.is_empty() {
        let seed = middle_size(own, &left);
        // The seed is one of the lines', so each turn takes at least that line.
        let (near, far): (Vec<usize>, Vec<usize>) =
            (left.iter()).partition(|&&i| (0.75 * seed..=1.33 * seed).contains(&own[i].0));
        let size = middle_size(own, &near);
        for i in near {
            sizes[i] = size;
        }
        left = far;
    }
    sizes
}

/// Whether `text` has tall letters, capitals, digits or Latin ones with ascenders, and no
/// Latin letters reaching below the line: other scripts' small letters aren't told apart.
fn tall_and_level(text: &str) -> bool {
    let tall = |c: char| c.is_uppercase() || c.is_ascii_digit() || "bdfhklt".contains(c);
    text.chars().any(tall) && !text.chars().any(|c| "gjpqy()[]{}|".contains(c))
}

/// The middle size of lines `of` those of `own` (size, weight), each counted by its weight.
fn middle_size(own: &[(f32, f32)], of: &[usize]) -> f32 {
    let mut lines: Vec<(f32, f32)> = of.iter().map(|&i| own[i]).collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = lines.iter().map(|l| l.1).sum::<f32>() / 2.0;
    let mut sum = 0.0;
    for &(size, weight) in &lines {
        sum += weight;
        if sum >= half {
            return size;
        }
    }
    lines.last().map_or(1.0, |l| l.0)
}

/// Bounding box of a group of black pixels, right and bottom exclusive.
#[derive(Clone, Copy, Debug)]
struct Comp {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    pixels: usize,
    /// How dark its pixels are in all: the sum of how far each is from white.
    dark: u64,
    /// Index of one of its pixels.
    seed: usize,
}

impl Comp {
    fn w(&self) -> u32 {
        self.x1 - self.x0
    }
    fn h(&self) -> u32 {
        self.y1 - self.y0
    }
}

/// Groups of touching black (0) pixels, 8-connected, with their darkness in the grey page
/// `g` they were found on.
fn components(b: &GrayImage, g: &GrayImage) -> Vec<Comp> {
    let (w, h) = (b.width() as usize, b.height() as usize);
    let (raw, grey) = (b.as_raw(), g.as_raw());
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let mut out = Vec::new();
    for start in 0..w * h {
        if seen[start] || raw[start] != 0 {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (sx, sy) = ((start % w) as u32, (start / w) as u32);
        let mut c = Comp {
            x0: sx,
            y0: sy,
            x1: sx + 1,
            y1: sy + 1,
            pixels: 0,
            dark: 0,
            seed: start,
        };
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            c.pixels += 1;
            c.dark += 255 - grey[i] as u64;
            c.x0 = c.x0.min(x as u32);
            c.y0 = c.y0.min(y as u32);
            c.x1 = c.x1.max(x as u32 + 1);
            c.y1 = c.y1.max(y as u32 + 1);
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = ny * w + nx;
                    if !seen[j] && raw[j] == 0 {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        out.push(c);
    }
    out
}

/// Paint the group of touching black (0) pixels that contains pixel `seed` with `value`:
/// 255 erases it.
fn paint(b: &mut GrayImage, seed: usize, value: u8, stack: &mut Vec<usize>) {
    let (w, h) = (b.width() as usize, b.height() as usize);
    let raw: &mut [u8] = b;
    if raw[seed] != 0 || value == 0 {
        return;
    }
    raw[seed] = value;
    stack.push(seed);
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let j = ny * w + nx;
                if raw[j] == 0 {
                    raw[j] = value;
                    stack.push(j);
                }
            }
        }
    }
}

/// The grey that best parts the pixels counted in `hist` into a darker group (up to and
/// including it) and a lighter one, by Otsu's method, and the two groups' mean greys.
fn two_greys(hist: &[u64; 256]) -> (u8, f32, f32) {
    let total: u64 = hist.iter().sum();
    let sum: f64 = (hist.iter().enumerate())
        .map(|(v, &n)| v as f64 * n as f64)
        .sum();
    let (mut n0, mut s0) = (0u64, 0f64);
    let mut best = (0u8, 0f32, 0f32, 0f64);
    for (v, &n) in hist.iter().enumerate().take(255) {
        n0 += n;
        s0 += v as f64 * n as f64;
        let n1 = total - n0;
        if n0 == 0 || n1 == 0 {
            continue;
        }
        let (m0, m1) = (s0 / n0 as f64, (sum - s0) / n1 as f64);
        let between = n0 as f64 * n1 as f64 * (m1 - m0) * (m1 - m0);
        if between > best.3 {
            best = (v as u8, m0 as f32, m1 as f32, between);
        }
    }
    (best.0, best.1, best.2)
}

/// How far apart two greys are to be of two kinds of print: a quarter of the grey range.
/// Blurred letters joined by their grey edges part too, which only helps.
const APART: f32 = 64.0;

/// Text printed over a pattern, as security printing lays it on cheques and certificates,
/// joins up with the pattern into groups: these of `groups`, in `b`. Where a group's greys
/// in `g` fall into two clearly different groups, the text is the darker: whiten the
/// lighter pixels, and in the group's box any others as pale as the pattern, pieces of it
/// left alone or touching a letter. The groups lifted.
fn lift_patterns<'a>(
    g: &GrayImage,
    b: &mut GrayImage,
    groups: impl Iterator<Item = &'a Comp>,
    stack: &mut Vec<usize>,
) -> Vec<Comp> {
    let w = b.width() as usize;
    let in_box = move |c: &Comp| {
        let (x0, x1) = (c.x0 as usize, c.x1 as usize);
        (c.y0 as usize..c.y1 as usize).flat_map(move |y| (y * w + x0)..(y * w + x1))
    };
    let grey: &[u8] = g;
    let mut lifted = Vec::new();
    let mut boxes = Vec::new();
    for c in groups {
        // Marked 1 to tell the group's pixels from other groups' in its box.
        paint(b, c.seed, 1, stack);
        let raw: &mut [u8] = b;
        let mut hist = [0u64; 256];
        for i in in_box(c) {
            if raw[i] == 1 {
                hist[grey[i] as usize] += 1;
            }
        }
        let (t, dark, light) = two_greys(&hist);
        let apart = light - dark >= APART;
        // Half-way from the split to the pattern's mean: only the pattern is this pale.
        let pale = (t as f32 + light) / 2.0;
        let (mut others, mut pale_others) = (0usize, 0usize);
        for i in in_box(c) {
            match raw[i] {
                1 => raw[i] = if apart && grey[i] > t { 255 } else { 0 },
                0 => {
                    others += 1;
                    pale_others += usize::from(grey[i] as f32 >= pale);
                }
                _ => {}
            }
        }
        if apart {
            lifted.push(*c);
        }
        // The others in the box as pale as the pattern go too, unless they're over three
        // quarters of them: then the page's own print is that pale, as engraved certificates'
        // is, and the group's darker pixels something else, such as a scan's black edge.
        if apart && 4 * pale_others <= 3 * others {
            boxes.push((c, pale));
        }
    }
    // Only now: whitened sooner, a later group's first pixel would no longer start it.
    let raw: &mut [u8] = b;
    for &(c, pale) in &boxes {
        for i in in_box(c) {
            if grey[i] as f32 >= pale {
                raw[i] = 255;
            }
        }
    }
    lifted
}

/// Fine print: grey text far smaller than the page's own, printed in rows under all of it,
/// as some security forms repeat a line of tiny text across the page. Sharp, it comes out
/// black with the letters, and its rows are read as lines cutting through the page's (#335).
/// Where the page's groups `comps`, found in `bits` from `g`, show it round the letters and in
/// the gaps between them, it is painted out of `g` with the paper's grey: every pixel as pale
/// as it, but those of paler groups taller than it. Whether there was fine print.
fn without_fine_print(
    g: &mut GrayImage,
    bits: &mut GrayImage,
    comps: &[Comp],
    stack: &mut Vec<usize>,
) -> bool {
    let (w, h) = g.dimensions();
    let mean = |c: &Comp| 255.0 - c.dark as f32 / c.pixels as f32;
    let sized: Vec<&Comp> = (comps.iter())
        .filter(|c| c.h() >= 3 && (c.h() as f32) < 0.15 * h as f32)
        .filter(|c| (c.w() as f32) < 0.6 * w as f32)
        .collect();
    // The groups' greys, each counted for its pixels, part into the letters' and a paler one.
    let mut hist = [0u64; 256];
    for c in &sized {
        hist[mean(c) as usize] += c.pixels as u64;
    }
    let (t, dark, light) = two_greys(&hist);
    if light - dark < APART {
        return false;
    }
    let (pale, letters): (Vec<&Comp>, Vec<&Comp>) = sized.iter().partition(|c| mean(c) > t as f32);
    let Some(small) = median(pale.iter().map(|c| c.h()).collect()) else {
        return false;
    };
    let letters: Vec<Comp> = letters.into_iter().copied().collect();
    let Some(th) = letter_height(&letters, |_| true) else {
        return false;
    };
    // At most two thirds of the letters' height.
    if 3.0 * small > 2.0 * th {
        return false;
    }
    // Where the paler print is, in cells half its height.
    let s = ((small / 2.0).round() as u32).max(1);
    let (gw, gh) = (w.div_ceil(s) as usize, h.div_ceil(s) as usize);
    let mut cells = vec![false; gw * gh];
    for c in &pale {
        for y in c.y0 / s..=(c.y1 - 1) / s {
            let row = y as usize * gw;
            cells[row + (c.x0 / s) as usize..=row + ((c.x1 - 1) / s) as usize].fill(true);
        }
    }
    // Whether any is in the box from `x0`, `y0` to before `x1`, `y1`, in pixels.
    let any = |x0: i64, y0: i64, x1: i64, y1: i64| {
        let (x0, y0) = (x0.max(0), y0.max(0));
        let (x1, y1) = (x1.min(w as i64), y1.min(h as i64));
        if x0 >= x1 || y0 >= y1 {
            return false;
        }
        let s = s as i64;
        (y0 / s..=(y1 - 1) / s).any(|y| {
            let row = y as usize * gw;
            cells[row + (x0 / s) as usize..=row + ((x1 - 1) / s) as usize].contains(&true)
        })
    };
    // Under the text, it is both above and below most of its letters, or both left and
    // right of them on a page lying on its side, within a letter's height.
    let reach = th as i64;
    let (mut seen, mut under) = (0usize, 0usize);
    let mut text = (w, h, 0, 0);
    for c in (letters.iter()).filter(|c| (0.5 * th..=2.0 * th).contains(&(c.h() as f32))) {
        let (x0, y0, x1, y1) = (c.x0 as i64, c.y0 as i64, c.x1 as i64, c.y1 as i64);
        let across = any(x0, y0 - reach, x1, y0) && any(x0, y1, x1, y1 + reach);
        let down = any(x0 - reach, y0, x0, y1) && any(x1, y0, x1 + reach, y1);
        seen += 1;
        under += usize::from(across || down);
        text = (
            text.0.min(c.x0),
            text.1.min(c.y0),
            text.2.max(c.x1),
            text.3.max(c.y1),
        );
    }
    // Fewer letters don't show it, as they don't show how a page lies.
    if seen < LIE_LETTERS || 2 * under <= seen {
        return false;
    }
    // And it fills the gaps in the text: most squares a letter high, where the letters are,
    // that no letter is in hold some. Small print between lines of larger, as on a fax read
    // at low resolution, leaves the space round paragraphs and fields blank.
    let n = (th as u32).max(1);
    let nw = w.div_ceil(n) as usize;
    let mut lettered = vec![false; nw * h.div_ceil(n) as usize];
    for c in &letters {
        for y in c.y0 / n..=(c.y1 - 1) / n {
            let row = y as usize * nw;
            lettered[row + (c.x0 / n) as usize..=row + ((c.x1 - 1) / n) as usize].fill(true);
        }
    }
    let (mut gaps, mut filled) = (0usize, 0usize);
    for y in text.1 / n..text.3.div_ceil(n) {
        for x in text.0 / n..text.2.div_ceil(n) {
            if !lettered[y as usize * nw + x as usize] {
                let (x, y, n) = (x as i64, y as i64, n as i64);
                gaps += 1;
                filled += usize::from(any(x * n, y * n, (x + 1) * n, (y + 1) * n));
            }
        }
    }
    if 2 * filled <= gaps {
        return false;
    }
    // Paler groups taller than the fine print, as headings or rules in its grey, stay: marked
    // 2. Not those as dark as the letters in places: letters it joined, marked 3.
    let w = w as usize;
    for c in pale.iter().filter(|c| c.h() as f32 > 1.5 * small) {
        paint(bits, c.seed, 1, stack);
        let (grey, marks): (&[u8], &mut [u8]) = (g, bits);
        let (x0, x1) = (c.x0 as usize, c.x1 as usize);
        let in_box = (c.y0 as usize..c.y1 as usize).flat_map(|y| (y * w + x0)..(y * w + x1));
        let letter = (in_box.clone()).any(|i| marks[i] == 1 && grey[i] as f32 <= dark);
        for i in in_box {
            if marks[i] == 1 {
                marks[i] = if letter { 3 } else { 2 };
            }
        }
    }
    // Paint with the paper's grey every other pixel at least half-way from the split to the
    // fine print's mean, as #322 lifts patterns: most of the fine print's pixels are too pale
    // to come out black, but the model reads the page's grey. Where it touches a letter, the
    // letter's pale edge goes too.
    let paler = ((t as f32 + light) / 2.0).ceil() as u8;
    let n = (4.0 * th).round() as usize;
    let paper = paper_greys(g, n);
    let cols = w.div_ceil(n);
    let rows = g.chunks_exact_mut(w).zip(bits.chunks_exact(w));
    for (y, (row, marks)) in rows.enumerate() {
        let paper = &paper[y / n * cols..][..cols];
        for (x, (v, &mark)) in row.iter_mut().zip(marks).enumerate() {
            if mark != 2 && *v >= paler {
                *v = paper[x / n];
            }
        }
    }
    true
}

/// Rules round print, as a box's border close round a line or a table's grid, among the page's
/// groups `comps`, found in `bits` from `g`: a group three letter heights wide or more, closed
/// by long runs (in its top half across nine tenths of it, and in its lower half; down half
/// its left half and half its right, as a page tilted a little leaves a wide box's sides
/// short of its corners), three quarters of the pixels on them on thin ones: letters touching
/// a border are no part of its runs. A run is long from two letter heights, and thin up to
/// half a letter height across: a letter's strokes are shorter, a heading's wide letters
/// aren't closed, and a filled box or a heavy border isn't thin. Not nearly empty and smaller
/// than the page, such a group was taken for a letter: a border close round a line made one
/// word with the line's words and was read with them, and a taller one or a table's grid was
/// read as a line of its own (#371). Others are left: finding words erases a nearly empty group
/// and drops one the page's size ([`words_at`]), and painted out, a fax's box left the groups
/// its small print is measured on a little different, enough for its notice to be read worse.
/// Their thin runs, where they cross and what of them is two pixels from those are painted out
/// of `g` with the paper's grey, and a pixel round them of no other ink: whatever else of them
/// stays, as a letter touching a rule, but for its two pixels nearest the rule. Whether there
/// were any.
fn without_rules(
    g: &mut GrayImage,
    bits: &mut GrayImage,
    comps: &[Comp],
    stack: &mut Vec<usize>,
) -> bool {
    let (w, h) = g.dimensions();
    let Some(th) = letter_height(comps, |c| !page_sized(c, w, h)) else {
        return false;
    };
    let (long, thin) = (2.0 * th, 0.5 * th);
    let width = w as usize;
    let mut found = Vec::new();
    let taken = |c: &&Comp| {
        let big = c.w() as f32 >= 3.0 * th && c.h() as f32 >= long;
        big && !nearly_empty(c) && !page_sized(c, w, h)
    };
    for c in comps.iter().filter(taken) {
        paint(bits, c.seed, 1, stack);
        let (x0, y0, cw, ch) = (c.x0 as usize, c.y0 as usize, c.w() as usize, c.h() as usize);
        let raw: &mut [u8] = bits;
        let at = |x: usize, y: usize| (y0 + y) * width + x0 + x;
        // How long a run each of its pixels is on, along its row and down its column.
        let (mut along, mut down) = (vec![0u16; cw * ch], vec![0u16; cw * ch]);
        let run = |n: usize| n.min(u16::MAX as usize) as u16;
        for y in 0..ch {
            let mut x = 0;
            while x < cw {
                let s = x;
                while x < cw && raw[at(x, y)] == 1 {
                    x += 1;
                }
                along[y * cw + s..y * cw + x].fill(run(x - s));
                x += 1;
            }
        }
        for x in 0..cw {
            let mut y = 0;
            while y < ch {
                let s = y;
                while y < ch && raw[at(x, y)] == 1 {
                    y += 1;
                }
                (s..y).for_each(|r| down[r * cw + x] = run(y - s));
                y += 1;
            }
        }
        // Whether a pixel is on a long run across and on one down, and on a rule: on a long
        // thin run, or where two cross.
        let long_at = |k: usize| (along[k] as f32 >= long, down[k] as f32 >= long);
        let rule_at = |k: usize| {
            let ((across, upright), (a, d)) = (long_at(k), (along[k] as f32, down[k] as f32));
            let on_thin = (across && d <= thin) || (upright && a <= thin);
            (on_thin, on_thin || (across && upright))
        };
        let (mut on_runs, mut on_thin) = (0usize, 0usize);
        let (mut top, mut foot) = (vec![false; cw], vec![false; cw]);
        let (mut left, mut right) = (vec![false; ch], vec![false; ch]);
        for (y, x) in (0..ch).flat_map(|y| (0..cw).map(move |x| (y, x))) {
            if raw[at(x, y)] != 1 {
                continue;
            }
            let k = y * cw + x;
            let (across, upright) = long_at(k);
            on_runs += usize::from(across || upright);
            on_thin += usize::from(rule_at(k).0);
            if across {
                match 2 * y < ch {
                    true => top[x] = true,
                    false => foot[x] = true,
                }
            }
            if upright {
                match 2 * x < cw {
                    true => left[y] = true,
                    false => right[y] = true,
                }
            }
        }
        let share =
            |side: &[bool]| side.iter().filter(|&&on| on).count() as f32 / side.len() as f32;
        let closed = share(&top).min(share(&foot)) >= 0.9 && share(&left).min(share(&right)) >= 0.5;
        let rules = closed && 4 * on_thin >= 3 * on_runs;
        // Marked 3 to be painted out, or 2: either way no longer the group being looked at.
        let cells = || (0..ch).flat_map(|y| (0..cw).map(move |x| (y, x)));
        for (y, x) in cells() {
            let i = at(x, y);
            if raw[i] == 1 {
                raw[i] = if rules && rule_at(y * cw + x).1 { 3 } else { 2 };
            }
        }
        if !rules {
            continue;
        }
        // A tilted rule's rows and columns step: their ends at its corners, and pieces of its
        // sides, are too short for long runs, but a pixel or two from them. Only its own
        // pixels touch it.
        for _ in 0..2 {
            let near = |x: usize, y: usize| {
                let (xs, ys) = (
                    x.saturating_sub(1)..(x + 2).min(cw),
                    y.saturating_sub(1)..(y + 2).min(ch),
                );
                ys.flat_map(|v| xs.clone().map(move |u| (u, v)))
                    .any(|(u, v)| raw[at(u, v)] == 3)
            };
            let grown: Vec<usize> = (cells())
                .filter(|&(y, x)| raw[at(x, y)] == 2 && near(x, y))
                .map(|(y, x)| at(x, y))
                .collect();
            grown.into_iter().for_each(|i| raw[i] = 3);
        }
        found.push(*c);
    }
    if found.is_empty() {
        return false;
    }
    let n = (4.0 * th).round().max(1.0) as usize;
    let paper = paper_greys(g, n);
    let cols = width.div_ceil(n);
    let (marks, grey): (&[u8], &mut [u8]) = (bits, g);
    let ruled = |x: usize, y: usize| marks[y * width + x] == 3;
    for c in &found {
        let (x0, y0) = (
            c.x0.saturating_sub(1) as usize,
            c.y0.saturating_sub(1) as usize,
        );
        let (x1, y1) = ((c.x1 + 1).min(w) as usize, (c.y1 + 1).min(h) as usize);
        for (y, x) in (y0..y1).flat_map(|y| (x0..x1).map(move |x| (y, x))) {
            let i = y * width + x;
            let beside = || {
                let (ys, xs) = (
                    y.saturating_sub(1)..(y + 2).min(h as usize),
                    x.saturating_sub(1),
                );
                ys.flat_map(|v| (xs..(x + 2).min(width)).map(move |u| (u, v)))
                    .any(|(u, v)| ruled(u, v))
            };
            if marks[i] == 3 || (marks[i] == 255 && beside()) {
                grey[i] = grey[i].max(paper[y / n * cols + x / n]);
            }
        }
    }
    true
}

/// The paper's grey in `g`, in cells `n` pixels square, row by row: in each, the grey a tenth
/// of its pixels are at least as light as. Print covers less of a few letters' square.
fn paper_greys(g: &GrayImage, n: usize) -> Vec<u8> {
    let w = g.width() as usize;
    let cols = w.div_ceil(n);
    let mut counts = vec![[0u32; 256]; cols * (g.height() as usize).div_ceil(n)];
    for (y, row) in g.chunks_exact(w).enumerate() {
        let counts = &mut counts[y / n * cols..][..cols];
        for (cell, run) in counts.iter_mut().zip(row.chunks(n)) {
            for &v in run {
                cell[v as usize] += 1;
            }
        }
    }
    (counts.iter())
        .map(|c| {
            let tenth = c.iter().sum::<u32>().div_ceil(10);
            let mut lighter = 0;
            (0..=255u8)
                .rev()
                .find(|&v| {
                    lighter += c[v as usize];
                    lighter >= tenth
                })
                .unwrap_or(255)
        })
        .collect()
}

/// Median of `heights`.
fn median(mut heights: Vec<u32>) -> Option<f32> {
    heights.sort_unstable();
    heights.get(heights.len() / 2).map(|&h| h as f32)
}

/// Typical letter height of `comps`, of those that `fits`, in two steps. First the median
/// height weighted by ink, each pixel by how dark it is, which many specks (dust,
/// photocopy texture) cannot drag down, nor a pale pattern tying lines together; then the
/// plain median of the groups at least a quarter of that, so that large bold headings,
/// which hold much of the ink, do not make body text look like specks. Solid groups, a
/// chart's bars or filled boxes, are left out while there are letters: they can hold most
/// of the ink, and their height says nothing of the letters'.
fn letter_height(comps: &[Comp], fits: impl Fn(&Comp) -> bool) -> Option<f32> {
    letter_size(comps, Comp::h, fits)
}

/// [`letter_height`], each group's size measured by `size`.
fn letter_size(
    comps: &[Comp],
    size: impl Fn(&Comp) -> u32,
    fits: impl Fn(&Comp) -> bool,
) -> Option<f32> {
    let mut sized: Vec<&Comp> = comps.iter().filter(|c| size(c) >= 4 && fits(c)).collect();
    let solid = |c: &&Comp| c.pixels as f32 >= 0.9 * (c.w() * c.h()) as f32;
    if sized.iter().any(|c| !solid(c)) {
        sized.retain(|c| !solid(c));
    }
    sized.sort_unstable_by_key(|c| size(c));
    let ink: u64 = sized.iter().map(|c| c.dark).sum();
    let mut acc = 0;
    let heavy = sized.iter().find(|c| {
        acc += c.dark;
        acc * 2 >= ink
    })?;
    let floor = 0.25 * size(heavy) as f32;
    median(
        sized
            .iter()
            .map(|c| size(c))
            .filter(|&s| s as f32 >= floor)
            .collect(),
    )
}

/// Whether `c` is too big to be a letter of a page `w` × `h`: a frame, a picture, or
/// lines of letters tied together.
fn page_sized(c: &Comp, w: u32, h: u32) -> bool {
    c.h() as f32 >= 0.15 * h as f32 || c.w() as f32 >= 0.6 * w as f32
}

/// Whether `c` is nearly empty, under 6% of its box inked: a frame or an outline, which finding
/// words erases ([`words_at`]); blurred letters touching across lines make big groups too, but
/// fuller ones.
fn nearly_empty(c: &Comp) -> bool {
    c.pixels as f32 / (c.w() as f32 * c.h() as f32) < 0.06
}

/// Typical height in pixels of the letters of the grey page `g`, across its lines when they
/// run down it. None without letters.
pub(crate) fn letter_px(g: &GrayImage) -> Option<f32> {
    let (mut w, mut h) = g.dimensions();
    let mut comps = components(&binarise(g), g);
    if lie(g, &comps).is_some_and(|(down, _)| down) {
        (w, h) = (h, w);
        for c in &mut comps {
            *c = Comp {
                x0: c.y0,
                y0: c.x0,
                x1: c.y1,
                y1: c.x1,
                ..*c
            };
        }
    }
    letter_height(&comps, |c| !page_sized(c, w, h))
}

/// The row to cut `c`, a group of black pixels in `bits`, at: a waist between two bands of
/// ink, as where two lines' letters touch (#340). Only a group over two letter heights `th`
/// tall and two or more wide has one: a letter alone is no two lines. Its rows 0.6 `th` from
/// its top and bottom or more are tried, those with the least ink first: the first with a
/// band of ink above it and below is the waist, a band being 0.4 `th` of rows or more with
/// half the most ink on that side, the most four times the row's or more and half the group's
/// width or more. A row of words, its letters joined, fills most of its width along it; the
/// accents over a word and the tops of its tall letters, as polytonic Greek's, fill little of
/// it. A letter of large print or a picture narrows less, or along fewer rows.
fn waist(bits: &GrayImage, c: &Comp, th: f32) -> Option<u32> {
    if c.h() as f32 <= 2.0 * th || (c.w() as f32) < 2.0 * th {
        return None;
    }
    let w = bits.width() as usize;
    let raw = bits.as_raw();
    let ink: Vec<u32> = (c.y0..c.y1)
        .map(|y| {
            let row = &raw[y as usize * w..][c.x0 as usize..c.x1 as usize];
            row.iter().filter(|&&p| p == 0).count() as u32
        })
        .collect();
    let band = |rows: &[u32], low: u32| {
        let most = rows.iter().copied().max().unwrap_or(0);
        low * 4 <= most
            && 2 * most >= c.w()
            && rows.iter().filter(|&&p| 2 * p >= most).count() as f32 >= 0.4 * th
    };
    let edge = (0.6 * th) as usize;
    let mut rows: Vec<usize> = (edge..ink.len() - edge).collect();
    rows.sort_by_key(|&r| ink[r]);
    let r = (rows.into_iter()).find(|&r| band(&ink[..r], ink[r]) && band(&ink[r + 1..], ink[r]))?;
    Some(c.y0 + r as u32)
}

/// The parts of `c`, a group of black pixels in `bits` on the grey page `g`, above row `r`
/// and below it, the row itself in neither.
fn split_rows(bits: &GrayImage, g: &GrayImage, c: &Comp, r: u32) -> Vec<Comp> {
    let part = |y0: u32, y1: u32| {
        let mut part: Option<Comp> = None;
        for y in y0..y1 {
            for x in (c.x0..c.x1).filter(|&x| bits.get_pixel(x, y).0[0] == 0) {
                let p = part.get_or_insert(Comp {
                    x0: x,
                    y0: y,
                    x1: x + 1,
                    y1: y + 1,
                    pixels: 0,
                    dark: 0,
                    seed: (y * bits.width() + x) as usize,
                });
                p.x0 = p.x0.min(x);
                p.x1 = p.x1.max(x + 1);
                p.y1 = y + 1;
                p.pixels += 1;
                p.dark += 255 - g.get_pixel(x, y).0[0] as u64;
            }
        }
        part
    };
    let parts = [part(c.y0, r), part(r + 1, c.y1)];
    parts.into_iter().flatten().collect()
}

/// The words on a page of text in `language` ([`WordBoxes`]). Small print's words have their
/// own letter height ([`small_print`]).
fn find_words(g: &GrayImage, language: OcrLanguage) -> WordBoxes {
    let Some(page) = words_at(g, language, None) else {
        return WordBoxes::default();
    };
    let th = page.th;
    let (stay, small, ts) = small_print(g, language, &page)
        .unwrap_or_else(|| (vec![true; page.words.len()], Vec::new(), th));
    // A little margin: line spacing can be tight, and a box that reaches into the next
    // line confuses both line grouping and recognition.
    let (w, h) = g.dimensions();
    let pad = |c: &Comp, th: f32| {
        let (pad_x, pad_y) = (0.15 * th, 0.1 * th);
        [
            (c.x0 as f32 - pad_x).max(0.0),
            (c.y0 as f32 - pad_y).max(0.0),
            (c.x1 as f32 + pad_x).min(w as f32),
            (c.y1 as f32 + pad_y).min(h as f32),
        ]
    };
    let words = (page.words.iter().zip(&page.ends).zip(stay)).filter(|(_, s)| *s);
    let ((boxes, ends), sizes) = (words.map(|((c, &end), _)| (c, end, th)))
        .chain(small.iter().map(|(c, end)| (c, *end, ts)))
        .map(|(c, end, t)| ((pad(c, t), pad(&Comp { x1: end, ..*c }, t)[2]), t))
        .unzip();
    let dashes = (page.dashes.iter())
        .map(|c| [c.x0, c.y0, c.x1, c.y1].map(|v| v as f32))
        .collect();
    WordBoxes {
        boxes,
        sizes,
        ends,
        dashes,
        th,
    }
}

/// Words found on a page, padded for recognition: [`find_words`].
#[derive(Default)]
struct WordBoxes {
    /// Their boxes (left, top, right, bottom, in pixels).
    boxes: Vec<[f32; 4]>,
    /// The letter height each was found with.
    sizes: Vec<f32>,
    /// The right edge each reaches with the dots after it, padded alike ([`Words::ends`]).
    ends: Vec<f32>,
    /// The boxes of the dashes opening a line in them, not padded ([`Words::dashes`]).
    dashes: Vec<[f32; 4]>,
    /// The page's letter height: the typical one (about the x-height).
    th: f32,
}

/// Words found on a page ([`words_at`]), not yet padded.
struct Words {
    /// Their boxes.
    words: Vec<Comp>,
    /// The right edge each reaches with the dots after it ([`words_at`]).
    ends: Vec<u32>,
    /// The dashes opening a line that joined the word after them ([`words_at`]).
    dashes: Vec<Comp>,
    /// The typical letter height (about the x-height) they were found with.
    th: f32,
    /// The groups of black pixels they were joined from.
    groups: Vec<Comp>,
    /// The page in black and white, patterns printed under the letters lifted out.
    lifted: GrayImage,
}

/// A word's box and the right edge it reaches with the dots after it ([`Words::ends`]).
type Ended = (Comp, u32);

/// Small print among the words found on a `page` of `language` ([`sizes_print`]), as a
/// printer's line under a letter or the terms under a form (#345): which of the page's words
/// stay, small print's words found again at its own letter height with their ends
/// ([`Words::ends`]), and that height. None where there is no print of its own size. Found at
/// the page's letter height, small print's spaces were filled as letter gaps and its letters
/// lost as specks, and its lines were read at the page's height: little of it was read.
fn small_print(
    g: &GrayImage,
    language: OcrLanguage,
    page: &Words,
) -> Option<(Vec<bool>, Vec<Ended>, f32)> {
    if !sizes_print(language) {
        return None;
    }
    let (words, th) = (&page.words, page.th);
    // A word's letters are the groups in its box less specks, and less marks under half the
    // tallest one's height, as stops, colons and the dots of i and j, which would make a
    // short word long, and small. A word of three letters or more is small if a quarter of
    // them are 0.75 `th` high or less: those are its x-height, past capitals, ascenders and
    // descenders.
    let own: Vec<Option<bool>> = (words.iter())
        .map(|c| {
            let mut letters: Vec<u32> = (page.groups.iter())
                .filter(|l| l.x0 >= c.x0 && l.x1 <= c.x1 && l.y0 >= c.y0 && l.y1 <= c.y1)
                .map(Comp::h)
                .filter(|&h| h as f32 >= 0.25 * th)
                .collect();
            let top = letters.iter().copied().max().unwrap_or(0);
            letters.retain(|&h| 2 * h >= top);
            letters.sort_unstable();
            (letters.len() >= 3).then(|| letters[letters.len() / 4] as f32 <= 0.75 * th)
        })
        .collect();
    // Level: overlapping down by over half the less tall one's height.
    let level = |a: &Comp, b: &Comp| {
        let over = a.y1.min(b.y1) as f32 - a.y0.max(b.y0) as f32;
        over > 0.5 * a.h().min(b.h()) as f32
    };
    let gap = |a: &Comp, b: &Comp| (a.x0.max(b.x0) as f32 - a.x1.min(b.x1) as f32).max(0.0);
    // A word of fewer letters takes the size of the nearest word of three or more level with
    // it, 2 `th` away or less. Small print is a line of its own: a word with one of three
    // letters or more of the page's size as near is in that line, whatever its letters
    // measure.
    let small: Vec<bool> = (0..words.len())
        .map(|i| {
            let near = (0..words.len())
                .filter(|&j| level(&words[i], &words[j]))
                .filter_map(|j| Some((gap(&words[i], &words[j]), own[j]?)))
                .filter(|&(d, _)| d < 2.0 * th);
            let mut near: Vec<(f32, bool)> = near.collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            let small = own[i].unwrap_or_else(|| near.first().is_some_and(|n| n.1));
            small && near.iter().all(|n| n.1)
        })
        .collect();
    // Found again in the page's picture without the words of its size: a word of small print
    // is two letter heights wide or more, and with another level beside it, 3 letter heights
    // away or less. Alone, it is a scrap the page's words left, a dot or a stroke.
    let mut rest = page.lifted.clone();
    let width = rest.width() as usize;
    let full = (words.iter().zip(&small)).filter(|(_, s)| !**s);
    for (c, _) in full {
        let rows = rest.chunks_mut(width).take(c.y1 as usize);
        for row in rows.skip(c.y0 as usize) {
            row[c.x0 as usize..c.x1 as usize].fill(255);
        }
    }
    let again = words_at(g, language, Some(rest))?;
    let ts = again.th;
    let wide: Vec<Ended> = (again.words.into_iter().zip(again.ends))
        .filter(|(c, _)| c.w() as f32 >= 2.0 * ts)
        .collect();
    let more: Vec<Ended> = (wide.iter())
        .filter(|(a, _)| {
            (wide.iter()).any(|(b, _)| !std::ptr::eq(a, b) && level(a, b) && gap(a, b) < 3.0 * ts)
        })
        .copied()
        .collect();
    // Print of its own size: two words or more, letters 7 pixels high or more and 0.7 `th` or
    // less. Most words reach above or below their letters, so the middle one is 1.1 to 2.2
    // letter heights tall, where scraps of a pattern, all of a height, measure about one. Not
    // the shortest quarter: a quarter of words or more can have no letter taller than an x
    // (are, season), and a fax's notice was lost on that (#348).
    let mut tall: Vec<f32> = more.iter().map(|(c, _)| c.h() as f32 / ts).collect();
    tall.sort_by(f32::total_cmp);
    let like_print = more.len() >= 2 && (1.1..=2.2).contains(&tall[tall.len() / 2]);
    if !like_print || ts < 7.0 || ts > 0.7 * th {
        return None;
    }
    // Small words found again in pieces give way to those.
    let meets = |a: &Comp, b: &Comp| a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
    let stay = (words.iter().zip(small))
        .map(|(c, s)| !s || !more.iter().any(|(m, _)| meets(m, c)))
        .collect();
    Some((stay, more, ts))
}

/// The words found in the grey page `g` of text in `language`, in `bits` if given, a black
/// and white picture of it, else in `g` made black and white. None without letters.
fn words_at(g: &GrayImage, language: OcrLanguage, bits: Option<GrayImage>) -> Option<Words> {
    // Square characters (Han, kana, Hangul) are each a line high, and often in pieces. Most
    // Hangul syllables are in pieces one over the other, so its letter height is about half
    // a syllable's.
    let square = square(language);
    let halves = language == OcrLanguage::Korean;
    let (w, h) = g.dimensions();
    let mut bits = bits.unwrap_or_else(|| binarise(g));
    let mut comps: Vec<Comp> = components(&bits, g);
    let not_page_sized = |c: &Comp| !page_sized(c, w, h);
    // Groups the size of the page are dropped below with every letter in them: take any
    // pattern printed under the letters out of them first (#322).
    let mut stack = Vec::new();
    let page_sized = comps.iter().filter(|c| !not_page_sized(c));
    let mut patterns = lift_patterns(g, &mut bits, page_sized, &mut stack);
    if !patterns.is_empty() {
        comps = components(&bits, g);
    }
    let mut th = letter_height(&comps, not_page_sized)?;
    // A pattern can tie lines of letters together in smaller groups too, taller than any
    // letter of a line.
    let lines_tall = comps
        .iter()
        .filter(|c| not_page_sized(c) && c.h() as f32 > 3.0 * th);
    let tall = lift_patterns(g, &mut bits, lines_tall, &mut stack);
    if !tall.is_empty() {
        comps = components(&bits, g);
        th = letter_height(&comps, not_page_sized)?;
        patterns.extend(tall);
    }
    let lifted = bits.clone();
    // Erase frames and outlines: groups whose box is nearly empty. Size alone is not a
    // reason, since blurred letters on neighbouring lines can touch and form big groups.
    // Small marks stay: they are punctuation, dots, accents and pieces of broken letters.
    let mut letters = 0;
    let speck = |c: &Comp| (c.h() as f32) < 0.4 * th && (c.w() as f32) < 0.6 * th;
    // A scanned table's rules are dark with grey edges, and lifted as a pattern: where a
    // tilted rule fades between rows of pixels, its dark middle is left in pieces, and one
    // joined up was read as a line over its row's words (#360). In a lifted group's box,
    // erase pieces longer than any dash with as little ink for their length as a rule's,
    // flat ones too.
    let in_pattern = |c: &Comp| {
        (patterns.iter()).any(|p| p.x0 <= c.x0 && p.y0 <= c.y0 && c.x1 <= p.x1 && c.y1 <= p.y1)
    };
    let rule = |c: &Comp| {
        let (cw, ch) = (c.w() as f32, c.h() as f32);
        cw.max(ch) > 3.0 * th && c.pixels as f32 <= 0.15 * th * (cw + ch) && in_pattern(c)
    };
    for c in &comps {
        if rule(c) {
            paint(&mut bits, c.seed, 255, &mut stack);
            continue;
        }
        if (c.h() as f32) < 0.4 * th {
            continue;
        }
        if nearly_empty(c) {
            paint(&mut bits, c.seed, 255, &mut stack);
        } else {
            letters += 1;
        }
    }
    if letters < 3 {
        return None;
    }
    // Join the letters of a word: fill gaps along each row up to this width. Letter gaps
    // are around a fifth of the median letter height, word spaces about half of it. Not
    // between two specks, marked 1 meanwhile: a dot screen printed under the text would
    // join into rules that tie its letters together (#322). Nor from a speck reached from
    // another, in a row of them, on to a letter: the last dot of an ellipsis set close
    // joined the word after it, read after a space (#348).
    for c in comps.iter().filter(|c| speck(c)) {
        paint(&mut bits, c.seed, 1, &mut stack);
    }
    let gap = (0.4 * th).round().max(1.0) as usize;
    for row in bits.chunks_mut(w as usize) {
        let mut last_black: Option<(usize, bool, bool)> = None;
        for x in 0..row.len() {
            if row[x] <= 1 {
                let on_speck = row[x] == 1;
                let mut in_row = false;
                if let Some((l, after_speck, after_row)) = last_black {
                    let near = x - l > 1 && x - l <= gap + 1;
                    if near && !(on_speck && after_speck) && !(after_row && !on_speck) {
                        row[l + 1..x].fill(0);
                    }
                    in_row = on_speck && ((x - l == 1 && after_row) || (near && after_speck));
                }
                last_black = Some((x, on_speck, in_row));
            }
        }
    }
    bits.iter_mut().filter(|p| **p == 1).for_each(|p| *p = 0);
    // Words, without page-sized things. `th` is effectively the x-height (most letters are
    // lower case), so any word is at least about that tall; flatter groups are dotted rules
    // and specks.
    let joined_up = components(&bits, g);
    // Small marks left after joining: dots and accents to join to the word below. Among
    // square characters, also flat ones, as ー or 一.
    let flat = |c: &Comp| (c.h() as f32) < 0.4 * th && (c.w() as f32) < 1.5 * th;
    let small: Vec<Comp> = (joined_up.iter())
        .filter(|c| if square { flat(c) } else { speck(c) })
        .copied()
        .collect();
    // Dashes and hyphens set apart by spaces, as those of dialogue (— Где?): too flat for
    // words, and most too wide for specks. They are solid, as pieces of a wave pattern
    // mostly aren't.
    let dash = |c: &Comp| {
        let (cw, ch) = (c.w() as f32, c.h() as f32);
        let solid = c.pixels as f32 >= 0.6 * cw * ch;
        !square && solid && ch < 0.4 * th && cw >= 3.0 * ch && (0.3 * th..=3.0 * th).contains(&cw)
    };
    let dashes: Vec<Comp> = joined_up.iter().filter(|c| dash(c)).copied().collect();
    // Flat pieces of Hangul can be too wide for flat marks, as the ㅡ of 그.
    let bar =
        |c: &Comp| halves && (c.h() as f32) < 0.4 * th && (th..3.0 * th).contains(&(c.w() as f32));
    let bars: Vec<Comp> = joined_up.iter().filter(|c| bar(c)).copied().collect();
    // Square characters come in pieces less tall, joined below. Arabic's letter height is
    // that of its words with a tall letter, as alef or lam: words without, as حسب or بعد,
    // are about half as tall, and were lost, the gap left splitting their line. A line of
    // square characters without spaces joins up into one group, which can be most of the
    // page wide: a line high, it is no texture.
    let flat_words = language == OcrLanguage::Arabic;
    let least = if square || flat_words { 0.4 } else { 0.7 };
    let line_high =
        |c: &Comp| square && (c.h() as f32) < 0.15 * h as f32 && c.h() as f32 <= 2.0 * th;
    let mut words: Vec<Comp> = joined_up
        .into_iter()
        .filter(|c| (not_page_sized(c) || line_high(c)) && c.h() as f32 >= least * th)
        .collect();
    // Pieces of a square character one over the other: mostly within each other's width, and
    // a fifth of a letter height apart or less, a quarter for Hangul's, the height of
    // pieces.
    let apart = if halves { 0.3 } else { 0.2 } * th;
    let stacked = |a: &Comp, b: &Comp| {
        let overlap_x = a.x1.min(b.x1).saturating_sub(a.x0.max(b.x0)) as f32;
        let gap_y = a.y0.max(b.y0).saturating_sub(a.y1.min(b.y1)) as f32;
        overlap_x >= 0.5 * a.w().min(b.w()) as f32 && gap_y <= apart
    };
    // A flat piece joins the pieces just over and under it, as the ㅡ of 는 its two ㄴs, which
    // can then join up below: they are too far apart to by themselves.
    for s in &bars {
        for wd in words.iter_mut().filter(|wd| stacked(s, wd)) {
            wd.x0 = wd.x0.min(s.x0);
            wd.y0 = wd.y0.min(s.y0);
            wd.x1 = wd.x1.max(s.x1);
            wd.y1 = wd.y1.max(s.y1);
        }
    }
    // The full stops and commas of square characters sit low beside the character before,
    // too far from it to join up and beyond the margin of a line's picture, and flat
    // characters can be as far from either neighbour, the gap left reading as a space. Each
    // joins the word nearest beside it, which the joining of pieces then joins to its other
    // neighbour if they come near enough. So does a dash, a space or so away: dropped, it
    // was missing from the start of a line, and the gap it left in one split the line in two.
    // A dash is at the middle of the word's height, where a piece of an underline or of a
    // form's rule, at its foot, isn't, or near the top of an opening ¿'s hook, a word of its
    // own until its dot joins it (#348). A dash opening a line, as dialogue's, with no word
    // before it on its row within 3 `th`, reaches half again as far: a justified line can
    // set the space after it wider. Those that join the word after them are kept
    // ([`Words::dashes`]).
    let before = |s: &Comp, wd: &Comp| {
        s.y1 > wd.y0 && s.y0 < wd.y1 && wd.x1 <= s.x0 && (s.x0 - wd.x1) as f32 <= 3.0 * th
    };
    let opens = |s: &Comp| !words.iter().any(|wd| before(s, wd));
    let dash_marks: Vec<(&Comp, f32, bool, bool)> = (dashes.iter())
        .map(|s| (s, if opens(s) { 1.5 } else { 1.0 }, true, opens(s)))
        .collect();
    let stops = small.iter().filter(|_| square);
    let marks = stops.map(|s| (s, 0.6, false, false)).chain(dash_marks);
    let mut opened = Vec::new();
    for (s, reach, dash, opening) in marks {
        let gap = |wd: &Comp| (s.x0.saturating_sub(wd.x1)).max(wd.x0.saturating_sub(s.x1));
        let middle = |wd: &Comp| {
            let mid = (s.y0 + s.y1) as f32 / 2.0 - wd.y0 as f32;
            !dash || (0.1..=0.75).contains(&(mid / wd.h() as f32))
        };
        let beside = (words.iter_mut())
            .filter(|wd| s.y1 > wd.y0 && s.y0 < wd.y1 && gap(wd) as f32 <= reach * th && middle(wd))
            .min_by_key(|wd| (gap(wd), wd.x0 > s.x0));
        if let Some(wd) = beside {
            if opening && s.x1 <= wd.x0 {
                opened.push(*s);
            }
            wd.x0 = wd.x0.min(s.x0);
            wd.x1 = wd.x1.max(s.x1);
        }
    }
    // Where two lines' letters touch, they are one group two lines tall, which the joining
    // below gathered both lines' words into, and line grouping chained the lines into one
    // (#340): each group is cut at its waist, and each part at its own, until none has one.
    // Not square characters, a line high in pieces stacked.
    if !square {
        let mut cut = Vec::with_capacity(words.len());
        for wd in words {
            let mut todo = vec![wd];
            while let Some(c) = todo.pop() {
                match waist(&bits, &c, th) {
                    Some(r) => todo.extend(split_rows(&bits, g, &c, r)),
                    None => cut.push(c),
                }
            }
        }
        words = cut;
    }
    // Join boxes of about the same height that touch or overlap on the same row (widely
    // spaced letters, as in logos). Measuring the overlap against the taller box keeps a
    // group spanning several lines (blurred letters that touch) from swallowing words.
    // Pieces of one word are joined too: a broken letter, the loose loop of a g, or
    // letters whose facing sides share no row, so their gap was not filled. Their boxes
    // overlap, or would with the margin added below, and line grouping cannot chain
    // overlapping boxes: it reads one of them as a line of its own. Joined, they must
    // still fit in one line. Square characters also come in pieces stacked, as the ㄹ under
    // the 여 of 열: those share no row at all. A group can grow to meet a piece looked at
    // before, as the ㅆ of 있고 grows by the ㄱ beside to meet the ㅇ over it: join again
    // until nothing more joins.
    let mut joined = words;
    loop {
        let before = joined.len();
        joined.sort_unstable_by_key(|c| c.x0);
        let mut again: Vec<Comp> = Vec::with_capacity(before);
        for c in joined {
            let near = again.iter_mut().rev().find(|j| {
                let overlap_y = j.y1.min(c.y1).saturating_sub(j.y0.max(c.y0)) as f32;
                let tall = (j.y1.max(c.y1) - j.y0.min(c.y0)) as f32;
                let spaced = c.x0 as f32 <= j.x1 as f32 + 0.1 * th
                    && overlap_y >= 0.6 * c.h().max(j.h()) as f32;
                let pieces = (c.x0 as f32) < j.x1 as f32 + 0.3 * th
                    && overlap_y >= 0.5 * c.h().min(j.h()) as f32
                    && tall <= 3.0 * th;
                spaced || pieces || (square && stacked(j, &c) && tall <= 2.2 * th)
            });
            match near {
                Some(j) => {
                    j.x0 = j.x0.min(c.x0);
                    j.y0 = j.y0.min(c.y0);
                    j.x1 = j.x1.max(c.x1);
                    j.y1 = j.y1.max(c.y1);
                    j.pixels += c.pixels;
                }
                None => again.push(c),
            }
        }
        joined = again;
        if joined.len() == before {
            break;
        }
    }
    // Scanner edges: nothing touching the outermost 1% of the image is read.
    let (mx, my) = (w / 100, h / 100);
    joined.retain(|c| c.x0 > mx && c.y0 > my && c.x1 < w - mx && c.y1 < h - my);
    // Thin upright slivers with nothing beside them are pieces of borders and rules.
    let sliver = |c: &Comp| (c.w() as f32) < 0.35 * th && (c.h() as f32) > 1.3 * th;
    let alone: Vec<bool> = joined
        .iter()
        .map(|c| {
            sliver(c)
                && !joined.iter().any(|o| {
                    !std::ptr::eq(o, c)
                        && o.y1.min(c.y1) > o.y0.max(c.y0)
                        && (o.x0 as f32 - c.x1 as f32).max(c.x0 as f32 - o.x1 as f32) < 1.5 * th
                })
        })
        .collect();
    let mut keep = alone.iter().map(|a| !a);
    joined.retain(|_| keep.next().unwrap());
    let mut words = joined;
    // Dots and accents: join them to the word just below. Square characters have none. Other
    // small marks are specks, and so is grain, a pixel or two big: dots and accents fill over
    // a fortieth of a square a letter high, and grain under a hundredth.
    let dot = |s: &&Comp| s.pixels as f32 >= 0.01 * th * th;
    for s in small.iter().filter(|_| !square).filter(dot) {
        let below = words.iter_mut().find(|wd| {
            s.x1 > wd.x0
                && s.x0 < wd.x1
                && s.y1 <= wd.y0 + 1
                && (wd.y0 - s.y1.min(wd.y0)) as f32 <= 0.6 * th
        });
        if let Some(wd) = below {
            wd.y0 = wd.y0.min(s.y0);
        }
    }
    // Dots after a word, as an ellipsis's or a full stop set wide in old print, are read with
    // it: left specks, they were outside its line's picture at the end of a line, and read
    // as nothing. Up to three, each about as wide as tall, on the word's lower half and no
    // further below it than a comma reaches, 0.6 `th` or less after the word or the dot
    // before. Its box stays as it is: ocrs finds columns by the spaces between boxes, and a
    // page of old print with dots joined to its words had its lines cut in pieces.
    let stop = |s: &&Comp| s.w() <= 2 * s.h() && s.h() <= 2 * s.w() && s.h() as f32 >= 0.1 * th;
    let mut stops: Vec<&Comp> = small.iter().filter(|_| !square).filter(stop).collect();
    stops.sort_unstable_by_key(|s| s.x0);
    let ends = (words.iter())
        .map(|wd| {
            let mut end = wd.x1;
            for _ in 0..3 {
                let after = stops.partition_point(|s| s.x0 < end);
                let next = (stops[after..].iter())
                    .take_while(|s| (s.x0 - end) as f32 <= 0.6 * th)
                    .find(|s| {
                        s.y0 + s.y1 >= wd.y0 + wd.y1 && s.y1 as f32 <= wd.y1 as f32 + 0.2 * th
                    });
                match next {
                    Some(s) => end = s.x1,
                    None => break,
                }
            }
            end
        })
        .collect();
    Some(Words {
        words,
        ends,
        dashes: opened,
        th,
        groups: comps,
        lifted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pieces of one word make one box, and its neighbours keep theirs: line grouping
    /// reads one of two overlapping boxes as a line of its own, which split lines of old
    /// print and of large scans.
    #[test]
    fn pieces_of_a_word_make_one_box() {
        let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
        let mut ink = |x0: u32, y0: u32, x1: u32, y1: u32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    img.put_pixel(x, y, image::Luma([0]));
                }
            }
        };
        // Three lines of four-letter words; letters 12 by 20 pixels, 4 apart.
        for top in [40, 90, 140] {
            for start in [20, 100, 200, 280] {
                for x in (start..start + 64).step_by(16) {
                    // These two are drawn below.
                    if (top, x) != (90, 100) && (top, x) != (140, 148) {
                        ink(x, top, x + 12, top + 20);
                    }
                }
            }
        }
        // A letter whose lower part broke off and sits low, starting left of the word.
        ink(100, 90, 112, 99);
        ink(97, 101, 107, 115);
        // Facing sides that share no row: the gap between them is not filled.
        ink(148, 140, 160, 150);
        ink(163, 151, 175, 166);
        let boxes = find_words(&img, OcrLanguage::Latin).boxes;
        assert_eq!(boxes.len(), 12, "{boxes:?}");
        for (i, a) in boxes.iter().enumerate() {
            for b in &boxes[i + 1..] {
                let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
    }

    /// Arabic words of flat letters alone, as حسب or بعد, are found: the letter height is that
    /// of words with a tall letter, as alef or lam, and they are about half as tall. In Latin
    /// text, where it is the x-height, a group as flat is no word.
    #[test]
    fn arabic_words_of_flat_letters_are_found() {
        let mut img = GrayImage::from_pixel(600, 300, image::Luma([255]));
        // Words 40 pixels wide, 20 apart: a flat body 18 high, five with a tall letter 34
        // high at their end, the fourth without, a dot under it.
        for (i, x) in (40..400).step_by(60).enumerate() {
            ink(&mut img, x, 66, x + 40, 84);
            if i != 3 {
                ink(&mut img, x + 34, 50, x + 40, 66);
            }
        }
        ink(&mut img, 237, 88, 243, 94);
        let WordBoxes {
            boxes: arabic, th, ..
        } = find_words(&img, OcrLanguage::Arabic);
        assert_eq!(th, 34.0);
        assert_eq!(arabic.len(), 6, "{arabic:?}");
        let flat = arabic.iter().find(|b| b[0] < 220.0 && b[2] > 260.0);
        assert!(flat.is_some_and(|b| b[3] - b[1] < 34.0), "{arabic:?}");
        let latin = find_words(&img, OcrLanguage::Latin).boxes;
        assert_eq!(latin.len(), 5, "{latin:?}");
    }

    /// Two lines whose letters touch are cut apart, each word to a box of its own line: as
    /// one group two lines tall, they made one box, and line grouping chained the lines into
    /// one (#340).
    #[test]
    fn lines_whose_letters_touch_are_cut_apart() {
        let mut img = GrayImage::from_pixel(400, 400, image::Luma([255]));
        // Two lines of four-letter words, letters 12 by 20 pixels, 4 apart; a stroke down
        // from a letter of the first meets one of the second.
        for top in [100, 124] {
            for start in [20, 100, 200, 280] {
                for x in (start..start + 64).step_by(16) {
                    ink(&mut img, x, top, x + 12, top + 20);
                }
            }
        }
        ink(&mut img, 104, 120, 107, 124);
        let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
        assert_eq!(th, 20.0);
        assert_eq!(boxes.len(), 8, "{boxes:?}");
        assert!(boxes.iter().all(|b| b[3] - b[1] < 1.5 * th), "{boxes:?}");
    }

    /// A word of large print, its letters over two letter heights tall, and a picture keep
    /// their boxes whole: neither has a waist between two bands of ink.
    #[test]
    fn a_tall_word_or_a_picture_is_not_cut() {
        let mut img = GrayImage::from_pixel(500, 700, image::Luma([255]));
        // Three lines of four-letter words, letters like n, 12 by 20: solid ones would be
        // left out of the letter height while there are others.
        for top in [300, 340, 380] {
            for start in [20, 100, 200, 280] {
                for x in (start..start + 64).step_by(16) {
                    ink(&mut img, x, top, x + 12, top + 3);
                    ink(&mut img, x, top, x + 3, top + 20);
                    ink(&mut img, x + 9, top, x + 12, top + 20);
                }
            }
        }
        // HHHH, 50 high, its stems narrow beside its bars.
        for x in (20..164).step_by(36) {
            ink(&mut img, x, 100, x + 5, 150);
            ink(&mut img, x + 25, 100, x + 30, 150);
            ink(&mut img, x, 122, x + 30, 127);
        }
        // A disc 80 across, narrowing to its top and bottom.
        for y in 85..165 {
            for x in 360..440 {
                if (x as f32 - 399.5).hypot(y as f32 - 124.5) < 40.0 {
                    img.put_pixel(x, y, image::Luma([0]));
                }
            }
        }
        let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
        assert_eq!(th, 20.0);
        assert_eq!(boxes.len(), 14, "{boxes:?}");
        let tall = boxes.iter().filter(|b| b[3] - b[1] > 2.0 * th);
        assert_eq!(tall.count(), 2, "{boxes:?}");
    }

    /// A word with accents over it and a letter rising and falling through them, as polytonic
    /// Greek's, and a letter alone two letter heights tall keep their boxes whole: what is
    /// over the waist is no row of words. The accents cut off were a line of their own, and
    /// the word's print, under them in the word's line, was read in both.
    #[test]
    fn marks_over_a_word_or_a_letter_alone_are_not_cut_off() {
        let mut img = GrayImage::from_pixel(400, 600, image::Luma([255]));
        let n = |img: &mut GrayImage, x: u32, top: u32| {
            ink(img, x, top, x + 12, top + 3);
            ink(img, x, top, x + 3, top + 20);
            ink(img, x + 9, top, x + 12, top + 20);
        };
        // Letters like n, 12 by 20: a six-letter word, and a line of four-letter words.
        for x in (20..116).step_by(16) {
            n(&mut img, x, 100);
        }
        for start in [20, 100, 200, 280] {
            for x in (start..start + 64).step_by(16) {
                n(&mut img, x, 200);
            }
        }
        // The word's third letter rises and falls through its line, an accent on each side.
        ink(&mut img, 56, 78, 59, 134);
        ink(&mut img, 44, 83, 50, 91);
        ink(&mut img, 66, 83, 72, 91);
        // A letter alone like an f, a hook and a bar wide on its stem.
        ink(&mut img, 300, 78, 312, 86);
        ink(&mut img, 303, 78, 306, 134);
        ink(&mut img, 299, 100, 313, 108);
        let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
        assert_eq!(th, 20.0);
        assert_eq!(boxes.len(), 6, "{boxes:?}");
        let tall = boxes.iter().filter(|b| b[3] - b[1] > 2.0 * th);
        assert_eq!(tall.count(), 2, "{boxes:?}");
    }

    /// Inks four lines of four-letter words, 40 apart from `top`, letters 12 by 20 pixels and
    /// 4 apart: a page whose letter height is 20.
    fn body(img: &mut GrayImage, top: u32) {
        for top in (top..top + 160).step_by(40) {
            for start in [20, 100, 200, 280] {
                for x in (start..start + 64).step_by(16) {
                    ink(img, x, top, x + 12, top + 20);
                }
            }
        }
    }

    /// Inks a line of small print at `top`: ten words of five letters 6 by 10 pixels, 2 apart
    /// and 8 between words, the first of each reaching 5 higher.
    fn small_line(img: &mut GrayImage, top: u32) {
        for start in (20..480).step_by(46) {
            ink(img, start, top - 5, start + 6, top + 10);
            for x in (start + 8..start + 38).step_by(8) {
                ink(img, x, top, x + 6, top + 10);
            }
        }
    }

    /// Short words with marks among their letters, as 9:00 or a.m., keep the page's size on a
    /// page with small print: measured by their marks, they were taken for small print and
    /// found again at its size (#345).
    #[test]
    fn words_with_marks_are_not_taken_for_small_print() {
        let mut img = GrayImage::from_pixel(800, 400, image::Luma([255]));
        body(&mut img, 40);
        // 9:00 a.m. on a line of its own: digits 28 high, the colon's dots 5 across, the
        // stops 4.
        for x in [20, 45, 61] {
            ink(&mut img, x, 192, x + 12, 220);
        }
        ink(&mut img, 36, 205, 41, 210);
        ink(&mut img, 36, 215, 41, 220);
        for x in [100, 124] {
            ink(&mut img, x, 200, x + 12, 220);
            ink(&mut img, x + 16, 216, x + 20, 220);
        }
        let mut page = find_words(&img, OcrLanguage::Latin).boxes;
        assert_eq!(page.len(), 18, "{page:?}");
        small_line(&mut img, 260);
        let WordBoxes {
            boxes, sizes, th, ..
        } = find_words(&img, OcrLanguage::Latin);
        assert!(sizes.iter().any(|&t| t < th), "{sizes:?}");
        let mut found: Vec<[f32; 4]> = boxes.into_iter().filter(|b| b[3] < 240.0).collect();
        let by_place =
            |a: &[f32; 4], b: &[f32; 4]| (a[1], a[0]).partial_cmp(&(b[1], b[0])).unwrap();
        page.sort_by(by_place);
        found.sort_by(by_place);
        assert_eq!(found, page);
    }

    /// Scraps the page's words left, with no word level beside them, are no words of small
    /// print found on the page (#345).
    #[test]
    fn scraps_are_not_taken_for_small_print() {
        let mut img = GrayImage::from_pixel(800, 400, image::Luma([255]));
        body(&mut img, 40);
        small_line(&mut img, 260);
        // Strokes 24 by 12, flatter than the page's words, beyond the ends of two lines.
        let scraps = [[600.0, 44.0, 624.0, 56.0], [700.0, 124.0, 724.0, 136.0]];
        for s in scraps {
            ink(&mut img, s[0] as u32, s[1] as u32, s[2] as u32, s[3] as u32);
        }
        let WordBoxes {
            boxes, sizes, th, ..
        } = find_words(&img, OcrLanguage::Latin);
        assert!(sizes.iter().any(|&t| t < th), "{sizes:?}");
        let meets = |b: &[f32; 4]| {
            (scraps.iter()).any(|s| b[0] < s[2] && s[0] < b[2] && b[1] < s[3] && s[1] < b[3])
        };
        assert!(!boxes.iter().any(meets), "{boxes:?}");
    }

    /// Ink `img` from `x0`, `y0` to before `x1`, `y1`.
    fn ink(img: &mut GrayImage, x0: u32, y0: u32, x1: u32, y1: u32) {
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, image::Luma([0]));
            }
        }
    }

    /// A square character like 口, 34 pixels wide and 40 high, from `x`, `y`.
    fn square_box(img: &mut GrayImage, x: u32, y: u32) {
        ink(img, x, y, x + 34, y + 4);
        ink(img, x, y + 36, x + 34, y + 40);
        ink(img, x, y, x + 4, y + 40);
        ink(img, x + 30, y, x + 34, y + 40);
    }

    /// A line of square characters 40 pixels high, from x 30 to 532 of a page 600 wide,
    /// without spaces: ten like 口 and one like L, which join up, then one in two halves that
    /// don't, and a full stop low beside it, as far from it as a Chinese one.
    fn square_line() -> GrayImage {
        let mut img = GrayImage::from_pixel(600, 300, image::Luma([255]));
        for x in (30..430).step_by(40) {
            square_box(&mut img, x, 50);
        }
        ink(&mut img, 430, 50, 434, 90);
        ink(&mut img, 430, 86, 464, 90);
        ink(&mut img, 470, 50, 504, 68);
        ink(&mut img, 470, 69, 504, 86);
        ink(&mut img, 524, 80, 532, 88);
        img
    }

    /// Square characters make the boxes of their lines, from the first to the full stop: a
    /// line of them without spaces joined up into a group too wide for a word, and a
    /// character in pieces less tall than letters, were dropped, and a full stop left out.
    /// So were flat ones, as ー or 一, too far from their neighbours to join up: the gap
    /// they left read as a space.
    #[test]
    fn square_characters_make_line_boxes() {
        let mut img = square_line();
        // 口ー口, and 一口 starting a line.
        square_box(&mut img, 30, 150);
        ink(&mut img, 84, 168, 114, 172);
        square_box(&mut img, 134, 150);
        ink(&mut img, 30, 238, 60, 242);
        square_box(&mut img, 80, 220);
        let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Chinese);
        assert_eq!(th, 40.0);
        boxes.sort_by(|a, b| (a[1], a[0]).partial_cmp(&(b[1], b[0])).unwrap());
        let want = [
            [24.0, 46.0, 538.0, 94.0],
            [24.0, 146.0, 120.0, 194.0],
            [128.0, 146.0, 174.0, 194.0],
            [24.0, 216.0, 120.0, 264.0],
        ];
        assert_eq!(boxes, want);
    }

    /// A square character in pieces one above the other, as 열 or 二, makes one box: sharing
    /// no row, they made two, and line grouping read the lower one as a line of its own,
    /// so Korean lines were read twice.
    #[test]
    fn square_characters_in_stacked_pieces_make_one_box() {
        let mut img = GrayImage::from_pixel(600, 300, image::Luma([255]));
        // 口口 二 口口, the 二 in halves a pixel apart.
        for x in [30, 70, 210, 250] {
            square_box(&mut img, x, 50);
        }
        ink(&mut img, 130, 50, 164, 68);
        ink(&mut img, 130, 69, 164, 90);
        let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Chinese);
        assert_eq!(th, 40.0);
        boxes.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
        let want = [
            [24.0, 46.0, 110.0, 94.0],
            [124.0, 46.0, 170.0, 94.0],
            [204.0, 46.0, 290.0, 94.0],
        ];
        assert_eq!(boxes, want);
    }

    /// Hangul syllables in pieces make one box each, the letter height being a piece's, half a
    /// syllable: 는, a ㄴ over a ㅡ over a ㄴ, the ㅡ too wide for a flat mark, and 부, a ㅂ
    /// over a ㅜ that the syllable beside joins first. Their pieces were a quarter of a letter
    /// height apart, too far to join: the ㅡ was dropped and the ㅂ left a box of its own,
    /// and line grouping read the pieces as lines of their own.
    #[test]
    fn hangul_syllables_in_pieces_make_one_box() {
        let mut img = GrayImage::from_pixel(400, 300, image::Luma([255]));
        // A word of three syllables, each a box over a box, as 모: the letter height is theirs.
        for x in [30, 70, 110] {
            for y in [50, 73] {
                ink(&mut img, x, y, x + 34, y + 3);
                ink(&mut img, x, y + 17, x + 34, y + 20);
                ink(&mut img, x, y, x + 3, y + 20);
                ink(&mut img, x + 31, y, x + 34, y + 20);
            }
        }
        // 는.
        for (top, bottom) in [(50, 66), (79, 93)] {
            ink(&mut img, 173, top, 176, bottom);
            ink(&mut img, 173, bottom - 3, 203, bottom);
        }
        ink(&mut img, 170, 71, 209, 75);
        // 부, then a syllable whose side facing the ㅜ is open by its bar, so their gap is not
        // filled.
        ink(&mut img, 245, 50, 248, 70);
        ink(&mut img, 268, 50, 271, 70);
        ink(&mut img, 248, 58, 268, 61);
        ink(&mut img, 248, 67, 268, 70);
        ink(&mut img, 240, 75, 282, 79);
        ink(&mut img, 259, 79, 263, 93);
        ink(&mut img, 286, 50, 320, 53);
        ink(&mut img, 317, 50, 320, 93);
        ink(&mut img, 286, 90, 320, 93);
        let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Korean);
        assert_eq!(th, 20.0);
        boxes.sort_by(|a, b| (a[0], a[1]).partial_cmp(&(b[0], b[1])).unwrap());
        let want = [
            [27.0, 48.0, 147.0, 95.0],
            [167.0, 48.0, 212.0, 95.0],
            [237.0, 48.0, 323.0, 95.0],
        ];
        assert_eq!(boxes, want);
    }

    /// Pieces join a group that grew after they were looked at: the ㅇ and ㅣ of 있 overlap
    /// the ㅆ under them, joined with the ㅗ of 고 beside, too little to join, until the ㄱ of 고
    /// joins those. They were two boxes, and the comma after them was read twice.
    #[test]
    fn pieces_join_a_group_grown_later() {
        let mut img = GrayImage::from_pixel(400, 300, image::Luma([255]));
        // A word of three syllables, each a box over a box: the letter height is theirs.
        for x in [150, 190, 230] {
            for y in [50, 73] {
                ink(&mut img, x, y, x + 34, y + 3);
                ink(&mut img, x, y + 17, x + 34, y + 20);
                ink(&mut img, x, y, x + 3, y + 20);
                ink(&mut img, x + 31, y, x + 34, y + 20);
            }
        }
        // 있: ㅇ and ㅣ, which join up, and ㅆ under them.
        ink(&mut img, 30, 50, 54, 53);
        ink(&mut img, 30, 69, 54, 72);
        ink(&mut img, 30, 50, 33, 72);
        ink(&mut img, 51, 50, 54, 72);
        ink(&mut img, 60, 47, 64, 74);
        ink(&mut img, 32, 77, 66, 80);
        ink(&mut img, 32, 92, 66, 95);
        ink(&mut img, 32, 77, 35, 95);
        ink(&mut img, 63, 77, 66, 95);
        // 고: ㅗ, joined up with the ㅆ, and ㄱ over it.
        ink(&mut img, 88, 67, 92, 92);
        ink(&mut img, 70, 92, 110, 96);
        ink(&mut img, 74, 52, 106, 55);
        ink(&mut img, 103, 52, 106, 78);
        let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Korean);
        assert_eq!(th, 20.0);
        boxes.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
        assert_eq!(
            boxes,
            [[27.0, 45.0, 113.0, 98.0], [147.0, 48.0, 267.0, 95.0]]
        );
    }

    /// A dash set apart by spaces joins the word beside it, starting a line or within one:
    /// too flat for a word, it was dropped. A rule as flat with no word near stays out.
    #[test]
    fn spaced_dashes_join_the_word_beside_them() {
        let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
        // — word — word, letters 12 by 20 pixels, 4 apart, and the spaces 10 wide.
        ink(&mut img, 20, 49, 56, 52);
        ink(&mut img, 136, 49, 172, 52);
        for x in [66, 82, 98, 114, 182, 198, 214, 230] {
            ink(&mut img, x, 40, x + 12, 60);
        }
        // A word, and a rule far from it.
        for x in [20, 36, 52, 68] {
            ink(&mut img, x, 100, x + 12, 120);
        }
        ink(&mut img, 200, 109, 240, 112);
        let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Cyrillic);
        assert_eq!(th, 20.0);
        assert_eq!(boxes.len(), 3, "{boxes:?}");
        let holds = |x0: f32, x1: f32, y: f32| {
            (boxes.iter()).any(|b| b[0] <= x0 && x1 <= b[2] && b[1] <= y && y <= b[3])
        };
        assert!(holds(20.0, 56.0, 50.0), "{boxes:?}");
        assert!(holds(136.0, 172.0, 50.0), "{boxes:?}");
        let rule = |b: &[f32; 4]| b[1] > 90.0 && b[2] > 200.0;
        assert!(!boxes.iter().any(rule), "{boxes:?}");
    }

    /// A dash opening a line, as dialogue's in Ukrainian, joins the word after it when a
    /// justified line sets the space between them wider than a letter height: it was dropped.
    #[test]
    fn a_dash_opening_a_line_joins_the_word_a_wide_space_after() {
        let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
        // — word, letters 12 by 20 pixels, 4 apart, and the space 26 wide.
        ink(&mut img, 20, 49, 56, 52);
        for x in [82, 98, 114, 130] {
            ink(&mut img, x, 40, x + 12, 60);
        }
        let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Cyrillic);
        assert_eq!(th, 20.0);
        assert_eq!(boxes.len(), 1, "{boxes:?}");
        assert!(boxes[0][0] <= 20.0 && boxes[0][2] >= 142.0, "{boxes:?}");
    }

    /// A flat piece a space from a word is no dash when it sits at the word's foot, as a piece
    /// of an underline or a form's rule, or when it isn't solid, as a piece of a wave pattern:
    /// joined, they were read as junk, and on patterned pages tied words to their neighbours.
    #[test]
    fn rules_and_pieces_of_patterns_are_no_dashes() {
        let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
        // Two words of o's 12 by 20 pixels, 4 apart: the wave isn't solid, so solid letters
        // wouldn't count for the letter height.
        for top in [40, 100] {
            for x in [20, 36, 52, 68] {
                ink(&mut img, x, top, x + 12, top + 3);
                ink(&mut img, x, top + 17, x + 12, top + 20);
                ink(&mut img, x, top, x + 3, top + 20);
                ink(&mut img, x + 9, top, x + 12, top + 20);
            }
        }
        // At the first one's foot, a rule; beside the second, at its middle, a wave sloping
        // down a pixel every eight.
        ink(&mut img, 90, 57, 130, 60);
        for i in 0..40 {
            ink(&mut img, 90 + i, 104 + i / 8, 91 + i, 106 + i / 8);
        }
        let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Cyrillic);
        assert_eq!(th, 20.0);
        assert_eq!(boxes.len(), 2, "{boxes:?}");
        assert!(boxes.iter().all(|b| b[2] < 90.0), "{boxes:?}");
    }

    /// A scanned table's rules are dark with grey edges: lifted as a pattern, they leave their
    /// dark middles, in pieces where a tilted rule fades between rows of pixels. Joined up, a
    /// piece was read as a line of its own over its row's words (#360).
    #[test]
    fn pieces_of_a_lifted_tables_rules_are_no_words() {
        let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
        let shade = |img: &mut GrayImage, x0: u32, y0: u32, x1: u32, y1: u32, v: u8| {
            for y in y0..y1 {
                for x in x0..x1 {
                    img.put_pixel(x, y, image::Luma([v]));
                }
            }
        };
        // Rules 4 pixels wide, grey at the edges and dark in the middle two: across at 30, 80
        // and 140, and down at 10, 200 and 390.
        let across = [30, 80, 140].map(|y| [10, y, 394, y + 4]);
        let down = [10, 200, 390].map(|x| [x, 30, x + 4, 144]);
        for (grey, edge) in [(140, 0), (60, 1)] {
            for [x0, y0, x1, y1] in across.into_iter().chain(down) {
                shade(&mut img, x0 + edge, y0 + edge, x1 - edge, y1 - edge, grey);
            }
        }
        // The middles fade to grey twice along the bottom rule, each time wider than a gap
        // between letters, and once down the middle one: a piece of each is left between,
        // joined where they cross.
        shade(&mut img, 144, 141, 156, 143, 140);
        shade(&mut img, 250, 141, 262, 143, 140);
        shade(&mut img, 201, 115, 203, 121, 140);
        // A word of four o's 12 by 20 pixels, 4 apart, in each cell: solid letters wouldn't
        // count for the letter height beside the piece.
        for top in [40, 100] {
            for start in [30, 220] {
                for x in (start..start + 64).step_by(16) {
                    ink(&mut img, x, top, x + 12, top + 3);
                    ink(&mut img, x, top + 17, x + 12, top + 20);
                    ink(&mut img, x, top, x + 3, top + 20);
                    ink(&mut img, x + 9, top, x + 12, top + 20);
                }
            }
        }
        let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
        assert_eq!(th, 20.0);
        assert_eq!(boxes.len(), 4, "{boxes:?}");
        assert!(boxes.iter().all(|b| b[3] < 130.0), "{boxes:?}");
    }

    /// Grain a pixel big between lines, as a photocopy's, is no dot: joined to the word below,
    /// it stretched the word's box up towards the line above, and the lines were read as
    /// one. A dot as big as an i's still joins.
    #[test]
    fn grain_above_a_word_is_no_dot() {
        let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
        // Two lines of four-letter words, letters 12 by 20 pixels, 4 apart.
        for top in [40, 80] {
            for start in [20, 100, 180] {
                for x in (start..start + 64).step_by(16) {
                    ink(&mut img, x, top, x + 12, top + 20);
                }
            }
        }
        // Over the first word of the second line, grain; over the second, a dot.
        for x in [26, 50, 70] {
            ink(&mut img, x, 70, x + 1, 71);
        }
        ink(&mut img, 120, 70, 124, 74);
        let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
        assert_eq!(th, 20.0);
        boxes.sort_by(|a, b| (a[1], a[0]).partial_cmp(&(b[1], b[0])).unwrap());
        let tops: Vec<f32> = boxes.iter().map(|b| b[1]).collect();
        assert_eq!(tops, [38.0, 38.0, 38.0, 68.0, 78.0, 78.0], "{boxes:?}");
        assert_eq!(boxes[3][0], 97.0, "{boxes:?}");
    }

    /// Square characters fill the picture of their line as a line of letters does: it was
    /// made as tall as letters with capitals and descenders, leaving them small.
    #[test]
    fn square_characters_fill_their_line_picture() {
        let ocr = Ocr::built_in(OcrLanguage::Chinese).unwrap();
        let found = ocr.find_lines(&square_line(), 0.0).unwrap();
        assert_eq!(found.pictures.len(), 1);
        let pic = &found.pictures[0];
        let filled = 40.0 / pic.crop.height() as f32;
        assert!(filled > 0.65, "{} of {}", 40, pic.crop.height());
    }

    /// A line is read the same whatever lines it is read with: each batch was padded to its
    /// widest picture and the model reads the padding too, so a line read beside a much
    /// longer one came out differently from the same line read alone (#362).
    #[test]
    fn a_line_is_read_the_same_whatever_it_is_read_with() {
        let mut p = Pdf::new();
        p.insert_blank(0, 600.0, 100.0).unwrap();
        let lines = [
            "via the U. S. Postal Service.",
            "The quick brown fox jumps over the lazy dog, then over the fence and far away.",
        ];
        for (i, l) in lines.iter().enumerate() {
            let y = 30.0 + 40.0 * i as f32;
            p.add_text(0, (16.0, y), l, FontChoice::default(), 10.0, [0.0; 3])
                .unwrap();
        }
        let hp = render::load(p.drawing_snapshot().unwrap(), None).unwrap();
        let page = render::Renderer::new(&hp)
            .render(0, OCR_DPI / 72.0)
            .unwrap();
        let ocr = Ocr::bundled().unwrap();
        let found = ocr.find_lines(&luma(page).unwrap(), 0.0).unwrap();
        let mut pictures = found.pictures();
        pictures.sort_by_key(|p| p.width());
        let [short, long] = pictures[..] else {
            panic!("{} lines found", pictures.len());
        };
        assert!(long.width() > 2 * short.width());
        let alone = ocr.read_pictures(&[short]).unwrap().remove(0);
        for with in [[short, long], [short, short]] {
            let (chars, sure, _) = ocr.read_pictures(&with).unwrap().remove(0);
            assert_eq!(chars, alone.0);
            assert!((sure - alone.1).abs() < 1e-5, "{sure} for {}", alone.1);
        }
    }

    /// Arabic is read half as wide again as its height makes it, and its steps still land
    /// where they are on the page: at its own width, the model left letters out of a long
    /// line.
    #[test]
    fn arabic_lines_are_read_wider() {
        let mut img = GrayImage::from_pixel(600, 200, image::Luma([255]));
        for x in (30..530).step_by(50) {
            ink(&mut img, x, 80, x + 36, 100);
        }
        let picture = |l| {
            let mut found = Ocr::built_in(l).unwrap().find_lines(&img, 0.0).unwrap();
            assert_eq!(found.pictures.len(), 1);
            found.pictures.remove(0)
        };
        let (latin, arabic) = (picture(OcrLanguage::Latin), picture(OcrLanguage::Arabic));
        assert_eq!(arabic.crop, latin.crop);
        let wider = arabic.image.width() as f32 / latin.image.width() as f32;
        assert!((wider - 1.5).abs() < 0.01, "{wider}");
        let end = |p: &LinePicture| p.at(p.image.width() as usize / STEP as usize);
        let (a, l) = (end(&arabic), end(&latin));
        assert!((a - l).abs() < STEP as f32, "{a} for {l}");
    }

    /// ocrs is given the words with one of their median height in the middle place, where it
    /// takes the median from, and the others as they were.
    #[test]
    fn ocrs_is_given_the_median_height_in_the_middle() {
        let rect = |h: f32| RotatedRect::from_rect(RectF::from_tlbr(0.0, 0.0, h, 10.0));
        let heights = |rects: &[RotatedRect]| rects.iter().map(|r| r.height()).collect::<Vec<_>>();
        let mut rects: Vec<RotatedRect> = [30.0, 50.0, 40.0, 10.0, 20.0].map(rect).into();
        median_in_middle(&mut rects);
        assert_eq!(heights(&rects), [40.0, 50.0, 30.0, 10.0, 20.0]);
        // Already there, it stays.
        let mut rects: Vec<RotatedRect> = [50.0, 10.0, 40.0, 30.0].map(rect).into();
        median_in_middle(&mut rects);
        assert_eq!(heights(&rects), [50.0, 10.0, 40.0, 30.0]);
    }

    /// Lines found along one printed line are made one, not those above or below it, nor
    /// beside it: Arabic words found in pieces made lines of their own along the one printed,
    /// read two or three times.
    #[test]
    fn lines_found_over_one_another_are_made_one() {
        let printed = vec![[10.0, 100.0, 60.0, 150.0], [70.0, 100.0, 140.0, 150.0]];
        let over = vec![[55.0, 112.0, 80.0, 140.0]];
        let below = vec![[10.0, 160.0, 140.0, 210.0]];
        let a_little = vec![[30.0, 196.0, 60.0, 226.0]];
        let beside = vec![[200.0, 100.0, 260.0, 150.0]];
        let found = vec![
            printed.clone(),
            below.clone(),
            over.clone(),
            a_little.clone(),
            beside.clone(),
        ];
        let lines = joined(found, 0.0, f32::min);
        assert_eq!(lines, [[printed, over].concat(), below, a_little, beside]);
        // Made one, two lines can overlap a third passed over before, beside the first: it
        // is joined to them too.
        let (first, third) = (
            vec![[10.0, 100.0, 60.0, 150.0]],
            vec![[50.0, 100.0, 150.0, 150.0]],
        );
        let low = vec![[100.0, 130.0, 140.0, 160.0]];
        let found = vec![first.clone(), low.clone(), third.clone()];
        let lines = joined(found, 0.0, f32::min);
        assert_eq!(lines, [[first, third, low].concat()]);
        // Two long lines sloping, one below the other: their boxes overlap by most of their
        // height, but level along their slope they don't, and they are kept apart.
        let sloping = |y0: f32| -> Vec<[f32; 4]> {
            (0..10)
                .map(|i| (i * 100) as f32)
                .map(|x| [x, y0 + 0.1 * x, x + 90.0, y0 + 50.0 + 0.1 * (x + 90.0)])
                .collect()
        };
        let sloping = vec![sloping(100.0), sloping(160.0)];
        assert_eq!(joined(sloping, 0.1, f32::min).len(), 2);
        // A short line beside a tall heading, down half its height, is one with it by the less
        // tall one's height, and kept apart by the taller one's.
        let heading = vec![[10.0, 100.0, 300.0, 200.0]];
        let short = vec![[250.0, 160.0, 400.0, 200.0]];
        let found = vec![heading.clone(), short.clone()];
        assert_eq!(joined(found.clone(), 0.0, f32::min).len(), 1);
        assert_eq!(joined(found, 0.0, f32::max), [heading, short]);
    }

    /// The words of two lines ocrs chained into one, as those of lines whose letters touch,
    /// are split into the rows they lie in, each in order across; a sloping line's words, and
    /// a word sitting a little high, stay in one row (#340).
    #[test]
    fn words_of_lines_chained_into_one_are_split_into_rows() {
        let word = |x: f32, y: f32| [x, y, x + 50.0, y + 20.0];
        let line = vec![
            word(10.0, 100.0),
            word(70.0, 124.0),
            word(130.0, 100.0),
            word(10.0, 124.0),
            word(70.0, 96.0),
        ];
        let high = vec![word(10.0, 100.0), word(70.0, 96.0), word(130.0, 100.0)];
        let low = vec![word(10.0, 124.0), word(70.0, 124.0)];
        assert_eq!(in_rows(line, 0.0), [high, low]);
        // Sloping by 0.2, a long line's words lie 12 lower each, more than its height.
        let at = |i: usize| word(60.0 * i as f32, 100.0 + 12.0 * i as f32);
        let sloping: Vec<[f32; 4]> = (0..5).map(at).collect();
        assert_eq!(in_rows(sloping.clone(), 0.2), [sloping]);
    }

    /// The lines of an address beside a letterhead's heading two lines tall, which ocrs
    /// chained with the heading's words, are read each as one: split into rows, a row of
    /// the heading's words and the address's overlapped the address line below it by half
    /// that line's height, and was made one with it.
    #[test]
    fn address_lines_beside_a_tall_heading_stay_apart() {
        // ocrs's lines across the letterhead of a fax at 200 dpi (FUNSD 83772145): the
        // heading at the left and the right, the address between them.
        let found: Vec<Vec<[f32; 4]>> = [
            &[
                [118, 158, 162, 186],
                [168, 158, 202, 186],
                [210, 156, 262, 186],
                [278, 156, 288, 172],
                [292, 156, 302, 184],
                [318, 152, 372, 182],
                [1058, 134, 1092, 162],
                [1104, 136, 1112, 162],
                [1116, 134, 1156, 160],
                [1196, 132, 1214, 158],
                [1238, 130, 1278, 158],
            ][..],
            &[
                [114, 204, 236, 244],
                [236, 194, 310, 216],
                [460, 174, 532, 220],
                [688, 186, 724, 206],
                [726, 186, 818, 206],
                [924, 162, 968, 206],
            ],
            &[
                [168, 220, 254, 268],
                [482, 206, 622, 258],
                [626, 218, 760, 254],
                [766, 224, 794, 254],
                [800, 218, 930, 254],
                [938, 230, 1008, 254],
                [1130, 210, 1142, 266],
                [1186, 234, 1272, 272],
                [1320, 246, 1328, 266],
            ],
            &[
                [304, 276, 310, 296],
                [612, 266, 664, 294],
                [668, 266, 756, 294],
                [760, 268, 814, 300],
                [818, 268, 884, 294],
            ],
            &[
                [140, 274, 286, 320],
                [304, 308, 310, 330],
                [646, 302, 704, 328],
                [706, 302, 772, 328],
                [776, 304, 850, 328],
                [1158, 286, 1300, 322],
                [1320, 272, 1328, 298],
            ],
            &[
                [546, 336, 698, 368],
                [702, 338, 810, 362],
                [812, 336, 950, 362],
                [1130, 332, 1318, 348],
            ],
            &[[40, 160, 70, 280]],
            &[[1140, 208, 1328, 248]],
            &[[114, 244, 120, 260]],
            &[[114, 276, 120, 292]],
        ]
        .iter()
        .map(|l| l.iter().map(|w| w.map(|v| v as f32)).collect())
        .collect();
        // The address line a word is of, if it is one: between the heading's.
        let address = |w: &[f32; 4]| {
            let between = w[0] > 440.0 && w[2] < 1020.0;
            (1..6).find(|&i| between && found[i].contains(w))
        };
        let lines = rows_of(found.clone(), 0.0);
        for l in &lines {
            let mut of: Vec<usize> = l.iter().filter_map(address).collect();
            of.dedup();
            assert!(of.len() <= 1, "{of:?}: {lines:?}");
        }
    }

    /// A piece of a line that ocrs found again as a line of its own, in that line's row, is
    /// made one with it, so it is read once: on Buies 1884, p. 373, "quatre genr es" was read
    /// with "genres" over it (#360). The line set close under it stays apart.
    #[test]
    fn a_piece_of_a_line_found_again_is_one_with_it() {
        // Words 66 high, the piece a little less tall, and the line under 56 lower.
        let row = |y: f32| -> Vec<[f32; 4]> {
            (0..11)
                .map(|i| 130.0 + 176.0 * i as f32)
                .map(|x| [x, y, x + 160.0, y + 66.0])
                .collect()
        };
        let (line, under) = (row(685.0), row(741.0));
        let piece = vec![[786.3, 684.2, 1027.7, 743.8]];
        let lines = rows_of(vec![line.clone(), piece.clone(), under.clone()], 0.0);
        assert_eq!(lines, [[line, piece].concat(), under]);
    }

    /// Words found that no letter was read in, nothing or digits, are told apart, to be read
    /// alone, but for dots and specks: read as part of an Arabic line, the model left out
    /// numbers, or some of their digits.
    #[test]
    fn words_no_letter_was_read_in_are_found() {
        let pic = LinePicture {
            image: GrayImage::new(1, 1),
            crop: GrayImage::new(1, 1),
            rows: 0..1,
            x0: 0.0,
            scale: 1.0,
        };
        // Steps 8 pixels wide: their middles at 4, 12, 20 and so on.
        let found = [
            [10.0, 10.0, 50.0, 40.0],
            [60.0, 12.0, 90.0, 38.0],
            [100.0, 10.0, 140.0, 40.0],
            [92.0, 10.0, 98.0, 16.0],
            [150.0, 10.0, 180.0, 40.0],
        ];
        let chars = [
            ('a', 2, 2),
            ('b', 4, 5),
            (' ', 6, 8),
            (' ', 11, 11),
            ('c', 13, 13),
            ('d', 15, 16),
            (' ', 17, 17),
            ('4', 19, 19),
            ('2', 21, 21),
        ];
        let words = [[60.0, 12.0, 90.0, 38.0], [150.0, 10.0, 180.0, 40.0]];
        assert_eq!(without_letters(&found, 0.0, &pic, &chars), words);
        // Nothing read, the line is no text.
        assert!(without_letters(&found, 0.0, &pic, &[(' ', 3, 3)]).is_empty());
        // Steps back from where they are on the page.
        let steps = (pic.step(100.0), pic.step(108.0), pic.step(2.0));
        assert_eq!(steps, (12, 13, 0));
    }

    /// A character is as sure as the likeliest step it was read at, and a word as its least
    /// sure character, but for Chinese and Japanese characters, each as of itself (#353).
    /// The steps between characters, as likely nothing as the character beside, don't count.
    #[test]
    fn a_word_is_as_sure_as_its_least_sure_character() {
        let page = GrayImage::from_pixel(120, 40, image::Luma([255]));
        let pic = LinePicture {
            image: GrayImage::new(1, 1),
            crop: page.clone(),
            rows: 5..35,
            x0: 0.0,
            scale: 1.0,
        };
        let chars = [
            ('a', 1, 2),
            ('b', 4, 4),
            (' ', 6, 6),
            ('漢', 8, 8),
            ('字', 10, 11),
        ];
        let likely = [0.9, 0.5, 0.97, 0.5, 0.6, 0.5, 0.9, 0.5, 0.99, 0.5, 0.3, 0.6];
        let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, (&chars, &likely), &[]);
        let read: Vec<(&str, &[f32])> = (words.iter())
            .map(|w| (w.text.as_str(), w.sure.as_slice()))
            .collect();
        assert_eq!(read, [("ab", &[0.6, 0.6][..]), ("漢字", &[0.99, 0.6][..])]);
        let pieces = |w: &OcrWord| w.pieces();
        assert_eq!(pieces(&words[0]), [("ab".to_string(), true)]);
        assert_eq!(
            pieces(&words[1]),
            [("漢".to_string(), false), ("字".to_string(), true)]
        );
    }

    /// Words keep the gap between them when the model reads the space late, in the next
    /// word's first letter: their boxes touched, and the text read back ran them together.
    #[test]
    fn words_are_cut_in_the_gap_between_them() {
        let mut page = GrayImage::from_pixel(120, 40, image::Luma([255]));
        for x in (10..50).chain(66..100) {
            for y in 10..30 {
                page.put_pixel(x, y, image::Luma([0]));
            }
        }
        // Steps 8 pixels wide: their middles at 4, 12, 20 and so on.
        let pic = LinePicture {
            image: GrayImage::new(1, 1),
            crop: page.clone(),
            rows: 5..35,
            x0: 0.0,
            scale: 1.0,
        };
        let chars = [
            ('a', 2, 2),
            ('b', 5, 5),
            (' ', 8, 8),
            ('c', 9, 9),
            ('d', 11, 11),
        ];
        let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, (&chars, &[]), &[]);
        let read: Vec<(&str, f32, f32)> = (words.iter())
            .map(|w| (w.text.as_str(), w.bbox[0], w.bbox[2]))
            .collect();
        assert_eq!(read, [("ab", 10.0, 50.0), ("cd", 66.0, 100.0)]);
        // Without the space, the gap between the words found on the page parts them.
        let found = [[64.0, 8.0, 102.0, 32.0], [8.0, 8.0, 52.0, 32.0]];
        assert_eq!(gaps(&found), [(58.0, 12.0)]);
        let chars = [('a', 2, 2), ('b', 5, 5), ('c', 9, 9), ('d', 11, 11)];
        let words = line_words(
            &page,
            [0.0, 5.0, 120.0, 35.0],
            &pic,
            (&chars, &[]),
            &gaps(&found),
        );
        let read: Vec<(&str, f32, f32)> = (words.iter())
            .map(|w| (w.text.as_str(), w.bbox[0], w.bbox[2]))
            .collect();
        assert_eq!(read, [("ab", 10.0, 50.0), ("cd", 66.0, 100.0)]);
        // A gap beside a space read, even one placed late, is that space.
        let chars = [
            ('a', 2, 2),
            ('b', 5, 5),
            (' ', 8, 8),
            ('c', 9, 9),
            ('d', 10, 10),
            ('e', 11, 11),
        ];
        let text = |gaps: &[(f32, f32)]| -> Vec<String> {
            let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, (&chars, &[]), gaps);
            words.into_iter().map(|w| w.text).collect()
        };
        for g in [58.0, 80.0] {
            assert_eq!(text(&[(g, 12.0)]), ["ab", "cde"]);
        }
        // Another gap parts words only if about as wide as the space's.
        assert_eq!(text(&[(58.0, 12.0), (88.0, 4.0)]), ["ab", "cde"]);
        assert_eq!(text(&[(58.0, 12.0), (88.0, 10.0)]), ["ab", "cd", "e"]);
        // Words found overlapping or touching leave no gap.
        assert!(gaps(&[
            [8.0, 8.0, 60.0, 32.0],
            [60.0, 8.0, 102.0, 32.0],
            [30.0, 8.0, 50.0, 32.0]
        ])
        .is_empty());
    }

    /// Ink past a gap beside a word that the model read nothing in is parted from it, as a
    /// tick box beside a label (#234); a letter's thin stroke across, drawn grey by a scan,
    /// fills the gap between its uprights, and the letter stays whole (failed: a Korean scan's
    /// 는, read at its first upright, lost the rest, and lines fell apart read back).
    #[test]
    fn a_gap_parting_a_word_from_ink_beside_it_is_paper() {
        // A letter 10 pixels wide, then uprights 30 to 32 and 44 to 46, 12 apart.
        let page = |across: u8| {
            let mut page = GrayImage::from_pixel(120, 40, image::Luma([255]));
            for x in (10..20).chain(30..32).chain(44..46) {
                for y in 10..30 {
                    page.put_pixel(x, y, image::Luma([0]));
                }
            }
            for x in 32..44 {
                for y in 19..21 {
                    page.put_pixel(x, y, image::Luma([across]));
                }
            }
            page
        };
        // Steps 8 pixels wide: their middles at 4, 12, 20 and so on. The second letter is
        // read at 28, before its first upright.
        let chars = [('a', 1, 1), ('b', 3, 3)];
        let ends = |page: GrayImage| {
            let pic = LinePicture {
                image: GrayImage::new(1, 1),
                crop: page.clone(),
                rows: 5..35,
                x0: 0.0,
                scale: 1.0,
            };
            let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, (&chars, &[]), &[]);
            (words.iter())
                .map(|w| (w.text.clone(), w.bbox[0], w.bbox[2]))
                .collect::<Vec<_>>()
        };
        // Paper between: the upright past it is parted.
        assert_eq!(ends(page(255)), [("ab".to_string(), 10.0, 32.0)]);
        // A grey stroke across, lighter than halfway: the letter is whole.
        assert_eq!(ends(page(160)), [("ab".to_string(), 10.0, 46.0)]);
    }

    /// Chinese and Japanese, written without spaces, read as one word between gaps about as
    /// wide as the line is tall: the gaps between their characters, and spaces the model
    /// reads between them, cut a line into a word a character.
    #[test]
    fn chinese_and_japanese_are_read_without_spaces() {
        // Characters 20 pixels wide, 6 apart, then two more after a wide gap.
        let mut page = GrayImage::from_pixel(200, 40, image::Luma([255]));
        for x in (10..30).chain(36..56).chain(100..120).chain(126..146) {
            for y in 10..30 {
                page.put_pixel(x, y, image::Luma([0]));
            }
        }
        let pic = LinePicture {
            image: GrayImage::new(1, 1),
            crop: page.clone(),
            rows: 5..35,
            x0: 0.0,
            scale: 1.0,
        };
        let text = |chars: &[(char, usize, usize)], gaps: &[(f32, f32)]| -> Vec<String> {
            let words = line_words(&page, [0.0, 5.0, 200.0, 35.0], &pic, (chars, &[]), gaps);
            words.into_iter().map(|w| w.text).collect()
        };
        let narrow = [(33.0, 6.0), (123.0, 6.0)];
        let both = [(33.0, 6.0), (78.0, 44.0), (123.0, 6.0)];
        let close = [('中', 2, 2), ('国', 5, 5), ('文', 13, 13), ('字', 16, 16)];
        assert_eq!(text(&close, &narrow), ["中国文字"]);
        assert_eq!(text(&close, &both), ["中国", "文字"]);
        // A space read between two of them parts them only where the gap is wide.
        let spaced = [
            ('中', 2, 2),
            (' ', 3, 3),
            ('国', 5, 5),
            (' ', 9, 9),
            ('文', 13, 13),
            ('字', 16, 16),
        ];
        assert_eq!(text(&spaced, &narrow), ["中国文字"]);
        assert_eq!(text(&spaced, &both), ["中国", "文字"]);
        // Beside a word in Latin letters, a space read parts them; a narrow gap doesn't.
        let mixed = [('P', 2, 2), ('D', 3, 3), ('F', 4, 4), ('文', 13, 13)];
        assert_eq!(text(&mixed, &[(60.0, 6.0)]), ["PDF文"]);
        let mixed = [('P', 2, 2), ('D', 3, 3), (' ', 9, 9), ('文', 13, 13)];
        assert_eq!(text(&mixed, &[]), ["PD", "文"]);
        // Korean is written with spaces: its gaps part words as Latin letters' do.
        let korean = [('한', 2, 2), ('국', 5, 5), ('어', 13, 13)];
        assert_eq!(text(&korean, &[(78.0, 44.0)]), ["한국", "어"]);
    }

    /// Korean sets its middle dots between words without spaces, as in 3·1 or 정치·경제, but
    /// about a space from each: the gap beside one parted the words. Greek's ano teleia, the
    /// same character after NFC, takes a space after it.
    #[test]
    fn korean_middle_dots_part_no_words() {
        let mut page = GrayImage::from_pixel(120, 40, image::Luma([255]));
        for x in (10..54).chain(66..100) {
            for y in 10..30 {
                page.put_pixel(x, y, image::Luma([0]));
            }
        }
        let pic = LinePicture {
            image: GrayImage::new(1, 1),
            crop: page.clone(),
            rows: 5..35,
            x0: 0.0,
            scale: 1.0,
        };
        let text = |chars: &[(char, usize, usize)]| -> Vec<String> {
            let read = (chars, &[][..]);
            let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, read, &[(60.0, 12.0)]);
            words.into_iter().map(|w| w.text).collect()
        };
        let korean = [
            ('정', 2, 2),
            ('치', 4, 4),
            ('·', 6, 6),
            ('경', 9, 9),
            ('제', 11, 11),
        ];
        assert_eq!(text(&korean), ["정치·경제"]);
        let digits = [('3', 2, 2), ('·', 6, 6), ('1', 9, 9), ('운', 11, 11)];
        assert_eq!(text(&digits), ["3·1운"]);
        let greek = [
            ('λ', 2, 2),
            ('ο', 4, 4),
            ('·', 6, 6),
            ('κ', 9, 9),
            ('α', 11, 11),
        ];
        assert_eq!(text(&greek), ["λο·", "κα"]);
    }

    /// Monospaced print sets a hyphen nearly a space from a narrow letter or figure beside it,
    /// as 1: the gap beside one read between letters or digits parted them, a date's
    /// 2026-02-11 read 2026-02 -11.
    #[test]
    fn hyphens_between_letters_part_no_words() {
        let mut page = GrayImage::from_pixel(120, 40, image::Luma([255]));
        for x in (10..54).chain(66..100) {
            for y in 10..30 {
                page.put_pixel(x, y, image::Luma([0]));
            }
        }
        let pic = LinePicture {
            image: GrayImage::new(1, 1),
            crop: page.clone(),
            rows: 5..35,
            x0: 0.0,
            scale: 1.0,
        };
        let text = |chars: &[(char, usize, usize)]| -> Vec<String> {
            let read = (chars, &[][..]);
            let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, read, &[(60.0, 12.0)]);
            words.into_iter().map(|w| w.text).collect()
        };
        let before = [('0', 2, 2), ('2', 6, 6), ('-', 9, 9), ('1', 11, 11)];
        assert_eq!(text(&before), ["02-1"]);
        let after = [('2', 2, 2), ('-', 6, 6), ('1', 9, 9), ('1', 11, 11)];
        assert_eq!(text(&after), ["2-11"]);
        let none = [('0', 2, 2), ('2', 6, 6), ('1', 9, 9), ('1', 11, 11)];
        assert_eq!(text(&none), ["02", "11"]);
    }

    /// Each language reads Latin letters and its own script's, and no other: a Latin letter
    /// isn't read as the Greek or Cyrillic one that looks the same, nor Korean text as
    /// Chinese characters; and characters few fonts have aren't read at all. Numbers in
    /// circles, as Korean laws number their paragraphs, are read in the languages whose fonts
    /// have them: they were read as plain numbers. Arabic letters are read where a font has
    /// them (here Limare Arabic Test), but not the forms they take joined, which the model
    /// has a few of.
    #[test]
    fn each_language_reads_its_own_letters() {
        use OcrLanguage::{Arabic, Chinese, Cyrillic, Greek, Japanese, Korean};
        arabic_font();
        let cases: [(char, &[OcrLanguage]); 22] = [
            ('é', &OcrLanguage::ALL),
            ('ł', &OcrLanguage::ALL),
            ('€', &OcrLanguage::ALL),
            ('Ж', &[Cyrillic]),
            ('λ', &[Greek]),
            // Coptic, in the Greek block.
            ('Ϣ', &[]),
            ('中', &[Chinese, Japanese]),
            ('。', &[Chinese, Japanese]),
            ('あ', &[Japanese]),
            ('ｱ', &[Japanese]),
            ('한', &[Korean]),
            ('ㄱ', &[Korean]),
            ('①', &[Chinese, Japanese, Korean]),
            ('⑳', &[Chinese, Japanese, Korean]),
            ('㉑', &[]),
            // Old Korean letters, and a Chinese character beyond the most used.
            ('\u{1100}', &[]),
            ('\u{20000}', &[]),
            ('ب', &[Arabic]),
            // A harakah, and a digit as Arabic writes it.
            ('\u{64E}', &[Arabic]),
            ('٣', &[Arabic]),
            // Peh joined on both sides, a presentation form.
            ('\u{FB59}', &[]),
            ('א', &[]),
        ];
        for (c, want) in cases {
            let read: Vec<OcrLanguage> = (OcrLanguage::ALL.into_iter())
                .filter(|&l| readable(c, l))
                .collect();
            assert_eq!(read, want, "{c} U+{:04X}", c as u32);
        }
    }

    /// Chinese, Japanese, Korean and Arabic are refused before a page is read when no font
    /// has them, with one to install; the others are written in the fonts built in.
    #[test]
    fn chinese_japanese_korean_and_arabic_need_an_installed_font() {
        let refused = |l| check_fonts(l, |_| false).unwrap_err().to_string();
        assert_eq!(
            refused(OcrLanguage::Korean),
            "No font on this computer has \"한\": recognising Korean needs a font for it, \
             such as Noto Sans CJK KR"
        );
        assert_eq!(
            refused(OcrLanguage::Chinese),
            "No font on this computer has \"国\": recognising Chinese needs a font for it, \
             such as Noto Sans CJK SC"
        );
        assert!(refused(OcrLanguage::Japanese).contains("has \"あ\""));
        let kana = check_fonts(OcrLanguage::Japanese, |c| c == 'あ')
            .unwrap_err()
            .to_string();
        assert!(kana.contains("has \"日\""), "{kana}");
        assert!(check_fonts(OcrLanguage::Japanese, |c| matches!(c, 'あ' | '日')).is_ok());
        assert_eq!(
            refused(OcrLanguage::Arabic),
            "No font on this computer has \"ب\": recognising Arabic needs a font for it, such \
             as Noto Sans Arabic"
        );
        assert!(check_fonts(OcrLanguage::Arabic, |c| c == 'ب').is_ok());
        use OcrLanguage::{Cyrillic, Greek, Latin};
        for l in [Latin, Cyrillic, Greek] {
            assert!(check_fonts(l, |_| false).is_ok(), "{}", l.key());
        }
    }

    /// A language read with a file that hasn't been added says where to download it.
    #[test]
    fn a_language_file_not_added_is_asked_for() {
        let none = format!("limarepdf-ocr-languages-none-{}", std::process::id());
        let files = LanguageFiles::new(std::env::temp_dir().join(none));
        for l in OcrLanguage::ALL.into_iter().filter(|l| l.file().is_some()) {
            let e = format!("{:#}", Ocr::for_language(l, &files).err().unwrap());
            assert!(e.contains(l.file().unwrap().url), "{e}");
        }
    }

    /// A page's letters show how it lies: its lines level, sloping or running down it. A
    /// few letters show nothing.
    #[test]
    fn letters_show_how_a_page_lies() {
        // Lines 60 pixels apart of up to 30 letters 12 by 20, dropping `t` per pixel across.
        let page = |t: f32, letters: u32| {
            let mut img = GrayImage::from_pixel(800, 500, image::Luma([255]));
            for i in 0..letters {
                let x0 = 40 + 18 * (i % 30);
                let top = 60 + 60 * (i / 30) + (t * x0 as f32).round() as u32;
                for y in top..top + 20 {
                    for x in x0..x0 + 12 {
                        img.put_pixel(x, y, image::Luma([0]));
                    }
                }
            }
            img
        };
        let lies = |mut g: GrayImage| {
            let comps = ink_groups(&mut g);
            lie(&g, &comps)
        };
        assert_eq!(lies(page(0.0, 180)), Some((false, 0.0)));
        let (down, slope) = lies(page(0.05, 180)).unwrap();
        assert!(!down && (slope - 0.05f32.atan()).abs() < 0.002, "{slope}");
        assert_eq!(lies(imageops::rotate90(&page(0.0, 180))), Some((true, 0.0)));
        assert_eq!(lies(page(0.0, 12)), None);
        // Turned any way round, the same slope: a quarter turn keeps its sign, as does a half.
        for t in [0.012, 0.015, 0.018, 0.021, 0.024, 0.027, 0.03] {
            let upright = page(t, 180);
            let got = [
                lies(upright.clone()),
                lies(imageops::rotate90(&upright)),
                lies(imageops::rotate180(&upright)),
                lies(imageops::rotate270(&upright)),
            ];
            let slope = got[0].unwrap().1;
            let want = [false, true, false, true].map(|down| Some((down, slope)));
            assert_eq!(got, want, "{t}");
        }
    }

    /// A page is measured on its letters, not on specks that outnumber them. A level notice in
    /// Japanese, most of its groups of ink specks and pieces of its characters a fifth their
    /// size, was measured on those and straightened 1.5°, and a third of it was misread (#348).
    #[test]
    fn a_page_lies_as_its_letters_not_its_specks() {
        // Three level lines of 15 letters, outlines 40 pixels square; between them and below,
        // four rows of 60 specks, crosses 5 pixels across, sloping 2°.
        let mut img = GrayImage::from_pixel(800, 500, image::Luma([255]));
        let mut ink = |x: u32, y: u32| img.put_pixel(x, y, image::Luma([0]));
        for (line, i) in (0..3).flat_map(|l| (0..15).map(move |i| (l, i))) {
            let (x0, y0) = (40 + 50 * i, 60 + 100 * line);
            for (d, s) in (0..40).flat_map(|d| (0..4).map(move |s| (d, s))) {
                ink(x0 + d, y0 + s);
                ink(x0 + d, y0 + 36 + s);
                ink(x0 + s, y0 + d);
                ink(x0 + 36 + s, y0 + d);
            }
        }
        for (row, i) in (0..4).flat_map(|r| (0..60).map(move |i| (r, i))) {
            let x = 20 + 12 * i;
            let y = 110 + 100 * row + (0.035 * x as f32).round() as u32;
            for d in 0..5 {
                ink(x + d, y + 2);
                ink(x + 2, y + d);
            }
        }
        let comps = ink_groups(&mut img);
        assert_eq!(lie(&img, &comps), Some((false, 0.0)));
    }

    /// A page is turned round when the model is surer of its widest lines that way, counting
    /// only those it is fairly sure of one way or the other, if it is of any. A certificate's
    /// border, read turned round as ten letters at 0.37, outweighed its heading, read at 0.85
    /// as it was, and the page was read upside down. A fax's two lines read at 0.83 and 0.93
    /// turned round were outweighed by four read at about 0.5 either way, and it was read
    /// upside down.
    #[test]
    fn pages_are_turned_round_for_their_lines_not_their_borders() {
        // So many letters read in each picture, so surely, as it is and turned round.
        let turned = |pictures: &[(usize, f32, usize, f32)]| {
            let read = |n, sure| (vec![('M', 0, 0); n], sure, Vec::new());
            let as_is: Vec<Read> = (pictures.iter()).map(|p| read(p.0, p.1)).collect();
            let round: Vec<Read> = (pictures.iter()).map(|p| read(p.2, p.3)).collect();
            turned_round(&as_is, &round)
        };
        // A certificate: a border, four more read as nothing, and its heading.
        let none = (0, 0.0, 0, 0.0);
        assert!(!turned(&[
            (0, 0.0, 10, 0.371),
            none,
            none,
            none,
            none,
            (30, 0.852, 25, 0.683),
        ]));
        // A fax on its side, turned the wrong way first: four lines read unsure, and two.
        assert!(turned(&[
            (0, 0.561, 64, 0.549),
            (0, 0.475, 7, 0.479),
            (4, 0.694, 14, 0.829),
            (0, 0.46, 3, 0.432),
            (0, 0.0, 0, 0.384),
            (2, 0.727, 78, 0.929),
        ]));
        // A scan whose widest lines it is sure of none of: those unsure lines still tell.
        assert!(turned(&[
            (0, 0.0, 20, 0.52),
            (2, 0.45, 3, 0.55),
            (1, 0.15, 0, 0.0),
            none,
        ]));
    }

    /// Grey fine print in rows under the page's letters is painted out with the paper's grey,
    /// the letters kept, and a heading in its grey. A band of it below them, as small grey
    /// print, stays, and so do rows of it beside each line alone, the space between the lines
    /// blank, as small print between larger shows on a fax (#335).
    #[test]
    fn fine_print_under_the_letters_is_painted_out() {
        // A heading of ten grey letters 12 by 20, and lines `pitch` pixels apart of 30 black
        // ones, from 60 down to 400, over rows at `rows` of grey letters 3 by 4.
        let page = |rows: &[u32], pitch: usize| {
            let mut img = GrayImage::from_pixel(800, 500, image::Luma([250]));
            let mut grey = |x0: u32, y0: u32, x1: u32, y1: u32| {
                for (x, y) in (x0..x1).flat_map(|x| (y0..y1).map(move |y| (x, y))) {
                    img.put_pixel(x, y, image::Luma([150]));
                }
            };
            for x in (40..220).step_by(18) {
                grey(x, 10, x + 12, 30);
            }
            for &y in rows {
                for x in (4..796).step_by(5) {
                    grey(x, y, x + 3, y + 4);
                }
            }
            for y in (60..400).step_by(pitch) {
                for x in (40..580).step_by(18) {
                    ink(&mut img, x, y, x + 12, y + 20);
                }
            }
            img
        };
        let cleaned = |mut g: GrayImage| {
            let mut bits = binarise(&g);
            let comps = components(&bits, &g);
            let found = without_fine_print(&mut g, &mut bits, &comps, &mut Vec::new());
            (found, g)
        };
        let rows = |r: std::ops::Range<u32>| r.step_by(6).collect::<Vec<_>>();
        let (found, g) = cleaned(page(&rows(40..400), 80));
        assert!(found);
        let count = |v: u8| g.pixels().filter(|p| p.0[0] == v).count();
        assert_eq!(count(0), 5 * 30 * 12 * 20);
        assert_eq!(count(150), 10 * 12 * 20);
        assert_eq!(count(0) + count(150) + count(250), 800 * 500);
        let band = page(&rows(420..480), 80);
        assert_eq!(cleaned(band.clone()), (false, band));
        let beside = page(&[50, 84, 170, 204, 290, 324], 120);
        assert_eq!(cleaned(beside.clone()), (false, beside));
    }

    /// Five lines of 30 letters, 80 pixels apart from 60 down, on paper of 250, 1000 pixels
    /// wide: a box round a line is less than the page's width ([`in_letter`]).
    fn lettered() -> GrayImage {
        let mut img = GrayImage::from_pixel(1000, 500, image::Luma([250]));
        for (x, y, p) in img.enumerate_pixels_mut() {
            if in_letter(x, y) {
                *p = image::Luma([0]);
            }
        }
        img
    }

    /// Whether `x`, `y` is on a letter of [`lettered`]: rings 12 by 20, 18 pixels apart from
    /// 40 across, their strokes 3 pixels wide and 4 high. Solid, they were no letters to
    /// [`letter_height`] beside a box's border.
    fn in_letter(x: u32, y: u32) -> bool {
        let top = (60..400).step_by(80).find(|&t| (t..t + 20).contains(&y));
        let (Some(top), true) = (top, (40..580).contains(&x)) else {
            return false;
        };
        let (across, down) = ((x - 40) % 18, y - top);
        let hole = (3..9).contains(&across) && (4..16).contains(&down);
        across < 12 && !hole
    }

    /// The outline of the box from `x0`, `y0` to before `x1`, `y1`, `t` pixels wide.
    fn outline(img: &mut GrayImage, [x0, y0, x1, y1]: [u32; 4], t: u32) {
        ink(img, x0, y0, x1, y0 + t);
        ink(img, x0, y1 - t, x1, y1);
        ink(img, x0, y0, x0 + t, y1);
        ink(img, x1 - t, y0, x1, y1);
    }

    /// `g` with [`rules_painted_out`] run on it, and whether it found any.
    fn without_rules_on(mut g: GrayImage) -> (bool, GrayImage) {
        let found = rules_painted_out(&mut g);
        (found, g)
    }

    /// [`outline`] turned `a` radians clockwise about its top left corner, as on a page tilted
    /// a little.
    fn turned_outline(img: &mut GrayImage, [x0, y0, x1, y1]: [u32; 4], t: u32, a: f32) {
        let (s, c) = a.sin_cos();
        let (w, h) = ((x1 - x0) as f32, (y1 - y0) as f32);
        let mut dot = |u: f32, v: f32| {
            let (x, y) = (x0 as f32 + u * c - v * s, y0 as f32 + u * s + v * c);
            img.put_pixel(x.round() as u32, y.round() as u32, image::Luma([0]));
        };
        let t = t as f32;
        let steps = |n: f32| (0..(2.0 * n) as u32).map(|i| i as f32 / 2.0);
        for (u, v) in steps(w).flat_map(|u| steps(t).map(move |v| (u, v))) {
            dot(u, v);
            dot(u, h - 1.0 - v);
        }
        for (u, v) in steps(t).flat_map(|u| steps(h).map(move |v| (u, v))) {
            dot(u, v);
            dot(w - 1.0 - u, v);
        }
    }

    /// A box's border round a line, 14 pixels from it, and a table's grid round another, its
    /// cells parted between letters, are painted out with the paper's grey, and the letters
    /// kept; so is a box turned 0.8°, its sides short of its corners and stepping, and one
    /// touched by a word, its letters joined by the blur of a copy, the first's tail reaching
    /// the border: the word stays, but for the two rows of its tail nearest the rule.
    #[test]
    fn rules_round_print_are_painted_out() {
        let mut img = lettered();
        outline(&mut img, [30, 46, 584, 94], 2);
        turned_outline(&mut img, [30, 124, 584, 176], 2, 0.8f32.to_radians());
        outline(&mut img, [30, 206, 584, 254], 3);
        ink(&mut img, 198, 206, 200, 254);
        ink(&mut img, 396, 206, 398, 254);
        outline(&mut img, [30, 366, 584, 414], 2);
        ink(&mut img, 40, 400, 52, 413);
        ink(&mut img, 52, 384, 58, 386);
        ink(&mut img, 70, 394, 76, 396);
        let (found, g) = without_rules_on(img);
        assert!(found);
        let letter = in_letter;
        let join = |x: u32, y: u32| {
            ((52..58).contains(&x) && (384..386).contains(&y))
                || ((70..76).contains(&x) && (394..396).contains(&y))
        };
        // The tail, and the rule where it runs into it: a stroke's width of it a little longer.
        let tail = |x: u32, y: u32| (40..52).contains(&x) && (400..414).contains(&y);
        let ink = |x: u32, y: u32| g.get_pixel(x, y).0[0] == 0;
        let whole = |of: &dyn Fn(u32, u32) -> bool| {
            let at = (0..1000).flat_map(|x| (0..500).map(move |y| (x, y)));
            at.filter(|&(x, y)| of(x, y)).all(|(x, y)| ink(x, y))
        };
        assert!(whole(&letter) && whole(&join), "letters or joins painted");
        let tail_kept = (40..52).flat_map(|x| (400..410).map(move |y| (x, y)));
        assert!(
            tail_kept.filter(|&(x, y)| ink(x, y)).count() >= 8 * 10,
            "the tail painted"
        );
        let left: Vec<(u32, u32)> = (g.enumerate_pixels())
            .filter(|&(x, y, p)| p.0[0] < 250 && !(letter(x, y) || join(x, y) || tail(x, y)))
            .map(|(x, y, _)| (x, y))
            .collect();
        assert_eq!(left, [], "ink left of the rules");
    }

    /// Not rules round print: a wide heading's letter, as an E; a filled box; a box open at its
    /// top; a square character's outline a letter high, as 口; and a border wider than half a
    /// letter height, as a heavy frame or a scanner's edge. Nor, left to finding words, a box
    /// round a line most of the page wide, or one nearly empty.
    #[test]
    fn letters_and_shapes_are_no_rules_round_print() {
        let shapes: [&dyn Fn(&mut GrayImage); 7] = [
            &|img| {
                ink(img, 100, 410, 108, 490);
                for y in [410, 446, 482] {
                    ink(img, 100, y, 170, y + 8);
                }
            },
            &|img| ink(img, 100, 410, 180, 460),
            &|img| {
                ink(img, 100, 410, 102, 460);
                ink(img, 100, 458, 300, 460);
                ink(img, 298, 410, 300, 460);
            },
            &|img| outline(img, [100, 420, 120, 440], 2),
            &|img| outline(img, [16, 46, 598, 106], 12),
            &|img| outline(img, [30, 46, 640, 94], 2),
            &|img| outline(img, [30, 46, 584, 116], 1),
        ];
        for (i, shape) in shapes.iter().enumerate() {
            let mut img = lettered();
            shape(&mut img);
            assert_eq!(without_rules_on(img.clone()), (false, img), "shape {i}");
        }
    }

    /// The box from `x0`, `y0` to before `x1`, `y1` in grey `v`.
    fn grey_box(img: &mut GrayImage, [x0, y0, x1, y1]: [u32; 4], v: u8) {
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, image::Luma([v]));
            }
        }
    }

    /// `n` rings as [`lettered`]'s letters, 18 pixels apart from `x` across and `y` down, in
    /// grey `v`.
    fn rings(img: &mut GrayImage, (x, y): (u32, u32), n: u32, v: u8) {
        for k in 0..n {
            for (dx, dy) in (0..12).flat_map(|dx| (0..20).map(move |dy| (dx, dy))) {
                if !((3..9).contains(&dx) && (4..16).contains(&dy)) {
                    img.put_pixel(x + 18 * k + dx, y + dy, image::Luma([v]));
                }
            }
        }
    }

    /// A square character 30 pixels across from `x`, `y`, divided into three cells by two by
    /// strokes 3 pixels wide, as 曲 made black and white at 150 dpi is.
    fn cells(img: &mut GrayImage, x: u32, y: u32) {
        grey_box(img, [x, y, x + 30, y + 30], 0);
        for (dx, dy) in [(3, 3), (12, 3), (21, 3), (3, 16), (12, 16), (21, 16)] {
            grey_box(img, [x + dx, y + dy, x + dx + 6, y + dy + 11], 250);
        }
    }

    /// A square character 42 pixels across from `x`, `y`, divided into three cells by two
    /// strokes, a hook in each, as 四 made black and white at 150 dpi is: three fifths of it
    /// dark, each cell filling three quarters of its box.
    fn split(img: &mut GrayImage, x: u32, y: u32) {
        grey_box(img, [x, y, x + 42, y + 40], 0);
        for dx in [3, 16, 29] {
            grey_box(img, [x + dx, y + 5, x + dx + 10, y + 35], 250);
            grey_box(img, [x + dx + 5, y + 5, x + dx + 10, y + 19], 0);
        }
    }

    /// Light letters on a dark band, 20 pixels of it round them, its edge a pixel of a lighter
    /// grey, and on a black one 5 pixels round them, are turned black on a tint, the soft edge
    /// kept; the paper and the black letters beside them are left as they are.
    #[test]
    fn light_letters_on_a_dark_band_are_turned_dark() {
        let mut img = GrayImage::from_pixel(1000, 500, image::Luma([250]));
        let (wide, tight) = ([20, 40, 600, 100], [20, 295, 600, 325]);
        grey_box(&mut img, wide, 230);
        grey_box(&mut img, [21, 41, 599, 99], 54);
        rings(&mut img, (40, 60), 30, 250);
        rings(&mut img, (40, 200), 30, 0);
        grey_box(&mut img, tight, 15);
        rings(&mut img, (40, 300), 30, 250);
        let before = img.clone();
        assert!(light_on_dark(&mut img));
        let inside = |[x0, y0, x1, y1]: [u32; 4], x: u32, y: u32| {
            (x0..x1).contains(&x) && (y0..y1).contains(&y)
        };
        for (x, y, p) in img.enumerate_pixels() {
            let was = before.get_pixel(x, y)[0];
            let edge = inside(wide, x, y) && !inside([21, 41, 599, 99], x, y);
            let want = match was {
                _ if edge => 230,
                250 if inside(wide, x, y) || inside(tight, x, y) => 0,
                54 | 15 => TURNED_GROUND,
                v => v,
            };
            assert_eq!(p[0], want, "at {x}, {y}, {was} before");
        }
    }

    /// A band 60 pixels tall across most of the page, tilted 1°, the paper past its edges a
    /// fifth of its box: its letters are turned black and the rest of it the tint, and the
    /// paper past its edges is left as it is.
    #[test]
    fn a_tilted_band_is_turned_and_the_paper_past_it_kept() {
        let drop = 1f32.to_radians().tan();
        let top = |x: u32| 40.0 + drop * x as f32;
        let on_band =
            |x: u32, y: u32| (20..980).contains(&x) && (0.0..60.0).contains(&(y as f32 - top(x)));
        let mut img = GrayImage::from_pixel(1000, 500, image::Luma([250]));
        for (x, y, p) in img.enumerate_pixels_mut() {
            if on_band(x, y) {
                *p = image::Luma([54]);
            }
        }
        for x in (40..940).step_by(18) {
            rings(&mut img, (x, top(x + 6).round() as u32 + 20), 1, 250);
        }
        let before = img.clone();
        assert!(light_on_dark(&mut img));
        for (x, y, p) in img.enumerate_pixels() {
            let inner = (22..978).contains(&x) && (2.0..58.0).contains(&(y as f32 - top(x)));
            let want = match before.get_pixel(x, y)[0] {
                250 if !on_band(x, y) => 250,
                250 => 0,
                _ if inner => TURNED_GROUND,
                _ => continue,
            };
            assert_eq!(p[0], want, "at {x}, {y}");
        }
    }

    /// Not light letters on a dark band: a filled box; a heavy frame round a line; dark letters
    /// on a mid-grey band; two light letters alone on a dark one; light letters on a dark ground
    /// that isn't flat, as a photo's, or only a little darker than them; square characters
    /// divided into cells ([`cells`]), one alone and eleven in a row touching (the run's
    /// optimised Chinese sheets lost 四, 由 and 曲 to the band test before it asked for letters'
    /// shapes: the one alone failed there); one divided into three cells with a hook in each
    /// ([`split`]; they still lost 四 and 围 before a band had to be mostly dark between its
    /// edges: it failed there). Nor black letters on paper, [`lettered`]'s.
    #[test]
    fn dark_shapes_without_light_letters_on_them_are_not_turned() {
        let at = [620, 40, 980, 120];
        let shapes: [&dyn Fn(&mut GrayImage); 10] = [
            &|_| {},
            &|img| grey_box(img, at, 0),
            &|img| outline(img, [620, 40, 980, 140], 12),
            &|img| {
                grey_box(img, at, 110);
                rings(img, (640, 70), 18, 0);
            },
            &|img| {
                grey_box(img, at, 54);
                rings(img, (640, 70), 2, 250);
            },
            &|img| {
                for (x, y, p) in img.enumerate_pixels_mut() {
                    if (620..980).contains(&x) && (40..120).contains(&y) {
                        *p = image::Luma([10 + ((x - 620) * 100 / 360) as u8]);
                    }
                }
                rings(img, (640, 70), 18, 250);
            },
            &|img| {
                grey_box(img, at, 54);
                rings(img, (640, 70), 18, 140);
            },
            &|img| cells(img, 640, 60),
            &|img| (0..11).for_each(|k| cells(img, 640 + 30 * k, 60)),
            &|img| split(img, 640, 60),
        ];
        for (i, shape) in shapes.iter().enumerate() {
            let mut img = lettered();
            shape(&mut img);
            let mut turned = img.clone();
            assert!(!light_on_dark(&mut turned), "shape {i}");
            assert!(turned == img, "shape {i} changed");
        }
    }

    /// A point of a picture goes where turning the picture a quarter at a time takes it.
    #[test]
    fn quarter_turns_follow_the_picture() {
        let mut img = GrayImage::from_pixel(4, 3, image::Luma([255]));
        img.put_pixel(1, 0, image::Luma([0]));
        let turned = [
            img.clone(),
            imageops::rotate90(&img),
            imageops::rotate180(&img),
            imageops::rotate270(&img),
        ];
        for (turns, t) in turned.iter().enumerate() {
            let (x, y) = mx::apply(quarter_turns(turns as u8, 4, 3), 1.5, 0.5);
            assert_eq!(t.get_pixel(x as u32, y as u32).0[0], 0, "{turns}");
        }
    }

    /// A line of a page tilted a little is read straightened, its neighbours left out: a
    /// picture of its box was as tall as its drop across the page, its letters small. Its
    /// words' boxes run level along it.
    #[test]
    fn tilted_lines_are_straightened() {
        let mut page = GrayImage::from_pixel(400, 300, image::Luma([255]));
        for x in 0..400 {
            let top = 100.0 + 0.05 * x as f32;
            for y in top.ceil() as u32..(top + 40.0).floor() as u32 {
                page.put_pixel(x, y, image::Luma([0]));
            }
        }
        let b = [0.0, 100.0, 400.0, 160.0];
        let pic = LinePicture::new(&page, b, 0.05, LINE_MIN * 10.0, 1.0);
        let (h, middle) = (pic.crop.height(), (pic.rows.start + pic.rows.end) / 2);
        assert_eq!((pic.x0, h, pic.rows.clone()), (-4.0, 48, 4..44));
        // The page's columns 10 to 390.
        for x in 14..394 {
            let at = |y| pic.crop.get_pixel(x, y).0[0];
            assert!(
                at(middle) < 50 && at(0) > 200 && at(h - 1) > 200,
                "column {x}"
            );
        }
        // Its top, 100 + 0.05 x down the page at x, sheared level, from its words' boxes.
        let words = [[0.0, 100.0, 200.0, 150.0], [200.0, 110.0, 400.0, 160.0]];
        let (level, want) = (level_box(&words, 0.05), [0.0, 100.0, 400.0, 140.0]);
        let near = level.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(near, "{level:?}");
    }

    /// A blank page given `lines` as its text layer, as if recognised: words 8 points a
    /// letter, lines 14 points high.
    fn layered(lines: &[&str]) -> Pdf {
        let mut p = Pdf::new();
        p.insert_blank(0, 400.0, 200.0).unwrap();
        let lines: Vec<OcrLine> = (lines.iter().enumerate())
            .map(|(i, l)| {
                let top = 20.0 + 30.0 * i as f32;
                let mut x = 20.0;
                let words = (l.split(' '))
                    .map(|w| {
                        let wide = 8.0 * w.chars().count() as f32;
                        let bbox = [x, top, x + wide, top + 14.0];
                        x += wide + 6.0;
                        OcrWord {
                            text: w.into(),
                            bbox,
                            sure: Vec::new(),
                        }
                    })
                    .collect();
                OcrLine { words }
            })
            .collect();
        let page = p.page_ids()[0];
        p.add_text_layers(&[(page, &lines, 1.0, mx::ID)]).unwrap();
        p
    }

    /// The base fonts of page 1.
    fn base_fonts(p: &Pdf) -> Vec<String> {
        let fonts = p.doc.get_page_fonts(p.page_ids()[0]).unwrap();
        (fonts.values())
            .map(|f| String::from_utf8_lossy(f.get(b"BaseFont").unwrap().as_name().unwrap()).into())
            .collect()
    }

    /// Letters beyond Western European are written, in Liberation Sans embedded: the layer
    /// was written in WinAnsi, which has no ł, ř or ő, so they read as "?".
    #[test]
    fn letters_beyond_western_european_are_written() {
        let lines = [
            "Zażółć gęślą jaźń",
            "Příliš žluťoučký kůň",
            "Árvíztűrő tükörfúrógép",
            "„Cytat” – koniec",
        ];
        let p = layered(&lines);
        let text = p.page_text(0);
        let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(read, lines, "{text}");
        let fonts = base_fonts(&p);
        assert!(
            fonts.iter().all(|f| f.ends_with("+LiberationSans")),
            "{fonts:?}"
        );
    }

    /// Words whose boxes touch are written a space apart: without a gap between them,
    /// they read back as one word.
    #[test]
    fn words_whose_boxes_touch_are_written_apart() {
        let mut p = Pdf::new();
        p.insert_blank(0, 400.0, 200.0).unwrap();
        let word = |text: &str, x0, x1| OcrWord {
            text: text.into(),
            bbox: [x0, 20.0, x1, 34.0],
            sure: Vec::new(),
        };
        let words = vec![word("Saturday,", 20.0, 92.0), word("April", 92.0, 132.0)];
        let page = p.page_ids()[0];
        p.add_text_layers(&[(page, &[OcrLine { words }], 1.0, mx::ID)])
            .unwrap();
        let first = p.find_text_matches(0, "Saturday,").unwrap();
        let second = p.find_text_matches(0, "April").unwrap();
        let (end, start) = (first[0][0][2], second[0][0][0]);
        // A quarter of the size, 14 / 1.15 points.
        assert!(
            (start - 92.0).abs() < 0.1 && start - end > 3.0,
            "{end} to {start}"
        );
    }

    /// Western European text is written in Helvetica itself, embedding nothing.
    #[test]
    fn western_european_text_is_written_in_helvetica() {
        let lines = ["Le café ouvre à huit heures", "“Quoted” – done"];
        let p = layered(&lines);
        let text = p.page_text(0);
        let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(read, lines, "{text}");
        assert_eq!(base_fonts(&p), ["Helvetica"]);
    }

    /// Greek and Cyrillic are written in Liberation Sans embedded, and read back as written.
    #[test]
    fn greek_and_cyrillic_are_written_in_liberation_sans() {
        let lines = [
            "Ελληνικά γράμματα, όχι λατινικά",
            "Кириллица и текст: Їжак, ґанок",
        ];
        let p = layered(&lines);
        let text = p.page_text(0);
        let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(read, lines, "{text}");
        let fonts = base_fonts(&p);
        assert!(
            fonts.iter().all(|f| f.ends_with("+LiberationSans")),
            "{fonts:?}"
        );
    }

    /// Chinese, Japanese and Korean are written in an installed font that has them, Limare
    /// Han Test where nothing else is installed (the spaces between words in Liberation
    /// Sans), and read back and found as written: no space inside a word.
    #[test]
    fn chinese_japanese_and_korean_are_written_in_installed_fonts() {
        static ADDED: std::sync::Once = std::sync::Once::new();
        ADDED.call_once(|| {
            let han = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/data/fonts/LimareHanTest.ttf"
            );
            crate::add_font_files(&[std::path::Path::new(han)]);
        });
        let lines = ["漢字中文 日本語", "あいう 国", "한국어"];
        let p = layered(&lines);
        let text = p.page_text(0);
        let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(read, lines, "{text}");
        for word in ["漢字中文", "日本語", "한국어"] {
            assert_eq!(p.find_text_matches(0, word).unwrap().len(), 1, "{word}");
        }
        let fonts = base_fonts(&p);
        let installed = |f: &String| f.contains('+') && !f.ends_with("+LiberationSans");
        assert!(fonts.iter().any(installed), "{fonts:?}");
    }

    /// Limare Arabic Test, which has the Arabic letters, as an installed font: the font
    /// recognised Arabic is written in where nothing else is installed.
    fn arabic_font() {
        static ADDED: std::sync::Once = std::sync::Once::new();
        ADDED.call_once(|| {
            let arabic = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/data/fonts/LimareArabicTest.ttf"
            );
            crate::add_font_files(&[std::path::Path::new(arabic)]);
        });
    }

    /// Arabic is written in an installed font that has it, Limare Arabic Test where nothing
    /// else is installed, the letters unshaped as no one sees them, and read back and found
    /// as OCR read it: "يحتوي الكتاب على 217 صفحة" (the book has 217 pages), its words in
    /// reading order, from the right.
    #[test]
    fn arabic_is_written_in_an_installed_font() {
        arabic_font();
        let read = ["يحتوي", "الكتاب", "على", "217", "صفحة"];
        let words = (read.iter().enumerate())
            .map(|(i, t)| {
                let right = 380.0 - 60.0 * i as f32;
                OcrWord {
                    text: t.to_string(),
                    bbox: [right - 50.0, 20.0, right, 34.0],
                    sure: Vec::new(),
                }
            })
            .collect();
        let mut p = Pdf::new();
        p.insert_blank(0, 400.0, 200.0).unwrap();
        let page = p.page_ids()[0];
        p.add_text_layers(&[(page, &[OcrLine { words }], 1.0, mx::ID)])
            .unwrap();
        let text = p.page_text(0);
        assert_eq!(text.trim(), read.join(" "), "{text}");
        for word in read {
            assert_eq!(p.find_text_matches(0, word).unwrap().len(), 1, "{word}");
        }
        let fonts = base_fonts(&p);
        let installed = |f: &String| f.contains('+') && !f.ends_with("+LiberationSans");
        assert!(fonts.iter().any(installed), "{fonts:?}");
    }

    /// Poppler reads recognised Arabic as LimarePDF does, its words in reading order, from the
    /// right: "تأسست الجمعية في عام 1948" (the society was founded in 1948). It marks where
    /// the direction changes too (U+202A to U+202C), which aren't compared.
    /// `cargo test -p limarepdf-core --lib ocr -- --ignored cross_check`.
    #[test]
    #[ignore]
    fn cross_check_arabic_text_layer_with_poppler() {
        arabic_font();
        let read = ["تأسست", "الجمعية", "في", "عام", "1948"];
        let words = (read.iter().enumerate())
            .map(|(i, t)| {
                let right = 380.0 - 70.0 * i as f32;
                OcrWord {
                    text: t.to_string(),
                    bbox: [right - 60.0, 20.0, right, 34.0],
                    sure: Vec::new(),
                }
            })
            .collect();
        let mut p = Pdf::new();
        p.insert_blank(0, 400.0, 200.0).unwrap();
        let page = p.page_ids()[0];
        p.add_text_layers(&[(page, &[OcrLine { words }], 1.0, mx::ID)])
            .unwrap();
        let bytes = p.to_bytes().unwrap();
        let (poppler, _) = crate::embed::tests::tool("pdftotext", &["{}", "-"], &bytes);
        let marks = '\u{202A}'..='\u{202C}';
        let text: String = poppler.chars().filter(|c| !marks.contains(c)).collect();
        assert_eq!(text.trim(), read.join(" "), "{poppler}");
    }

    /// Words `texts` across a line, left to right, 10 pixels apart.
    fn across(texts: &[&str]) -> Vec<OcrWord> {
        (texts.iter().enumerate())
            .map(|(i, t)| OcrWord {
                text: t.to_string(),
                bbox: [60.0 * i as f32, 0.0, 60.0 * i as f32 + 50.0, 14.0],
                sure: Vec::new(),
            })
            .collect()
    }

    /// "كتاب (جديد) عن PDF 2026" (a new book about PDF, 2026) as it shows and OCR reads it,
    /// left to right, reads right to left: the Latin word and the number left to right, the
    /// brackets drawn mirrored read the right way round. Written, each word shows as read,
    /// its brackets the characters read.
    #[test]
    fn a_line_written_right_to_left_reads_from_the_right() {
        let read = in_reading_order(across(&["PDF", "2026", "نع", "(ديدج)", "باتك"]));
        let texts: Vec<&str> = read.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, ["كتاب", "(جديد)", "عن", "PDF", "2026"]);
        let lefts: Vec<f32> = read.iter().map(|w| w.bbox[0]).collect();
        assert_eq!(lefts, [240.0, 180.0, 120.0, 0.0, 60.0]);
        let written = as_shown(&OcrLine { words: read }).expect("written as it shows");
        let texts: Vec<&str> = written.words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, ["PDF", "2026", "نع", ")ديدج(", "باتك"]);
        let lefts: Vec<f32> = written.words.iter().map(|w| w.bbox[0]).collect();
        assert_eq!(lefts, [0.0, 60.0, 120.0, 180.0, 240.0]);
    }

    /// A line with nothing written right to left is read and written as it shows.
    #[test]
    fn a_line_written_left_to_right_reads_as_it_shows() {
        let read = in_reading_order(across(&["Room", "(12)", "is", "free"]));
        let texts: Vec<&str> = read.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, ["Room", "(12)", "is", "free"]);
        assert!(as_shown(&OcrLine { words: read }).is_none());
    }
}
