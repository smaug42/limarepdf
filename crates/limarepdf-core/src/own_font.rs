//! New text written in a PDF font's own embedded program, so that an edited line keeps its
//! font (ENH-31), and the text of an Identity CID font without a ToUnicode map read from that
//! program (PB-26).
//!
//! A character can be written in a font when a code of the font reads as exactly that
//! character (LimarePDF's own reading, [`FontCtx`]), its glyph is in the program as hayro
//! finds glyphs to draw them, isn't `.notdef` and draws something (a space needn't), the
//! PDF's width for the code is within 2% of the program's own, a simple font's encoding names
//! the same character as its ToUnicode map gives, and the program's own idea of the glyph (its
//! Unicode cmap read backwards, else the glyph's name) doesn't make it another. Of several
//! such codes: the one the line already uses, else the page; else, when they all draw one
//! glyph, the lowest; else none ([`CharRefusal::Ambiguous`]).
//!
//! The glyph lookups are hayro 0.10's (`true_type.rs`, `type1.rs` and `cid.rs` in its
//! hayro-font crate), so a code chosen here draws in LimarePDF what it draws in the file's
//! other readers. A program is read by what it turns out to be, whatever key holds it; a font
//! hayro draws in a standard face instead (a TrueType font whose program isn't TrueType or
//! OpenType in `/FontFile2`, or one it can't read) takes no new text. A line's fonts are read
//! when they are asked for ([`Pdf::line_fonts`]), but each character is checked only when it
//! is first asked about, so the thousands of glyphs of a Chinese, Japanese or Korean font
//! aren't all drawn.

use crate::base_encodings::{mac_code, Base};
use crate::decorate::{lines_of, FontLines};
use crate::edit::{drawn, show_items, Drawn};
use crate::fonts::FontCtx;
use crate::objects::{Parsed, Span, TextData};
use crate::own_encoding::{glyph_text, listed, MAX_PROGRAM};
use crate::preview_font::{opentype, Glyph, Metrics, Outline, Seg};
use crate::stand_in::StandIn;
use crate::{Pdf, Result};
use anyhow::anyhow;
use lopdf::content::Operation;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use skrifa::font::{Kind, Source};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::tables::cmap::PlatformId;
use skrifa::raw::tables::post::DEFAULT_GLYPH_NAMES;
use skrifa::raw::types::Tag;
use skrifa::raw::{FontRef, TableProvider};
use skrifa::{Font, GlyphId, GlyphSource, GlyphSourceOrder, MetadataProvider};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

/// Why a PDF font's own program can't take new text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontRefusal {
    /// A Type 3 font, whose glyphs are drawings of their own.
    Type3,
    /// The font's program isn't in the file.
    NotEmbedded,
    /// A Type 0 font whose codes aren't the CIDs themselves: a CMap other than Identity-H.
    Cmap,
    /// Vertical writing, which an edited line isn't written in.
    Vertical,
    /// The program can't be read, or isn't one the renderer draws with.
    Unreadable,
    /// One of LimarePDF's own fonts, which grows as text is added to it (`embed.rs`).
    Own,
}

/// Why a character can't be written in a font's own program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharRefusal {
    /// The font as a whole can't take new text.
    Font(FontRefusal),
    /// No code of the font reads as the character.
    NoCode,
    /// The program has no glyph that draws for any code that reads as it.
    NoGlyph,
    /// The PDF gives no width for the code, or one more than 2% off the program's.
    Width,
    /// The code's ToUnicode text isn't the character its encoding names.
    Encoding,
    /// The program says the code's glyph is another character.
    Contradicted,
    /// Several codes read as it, drawing different glyphs, and the line and page use none.
    Ambiguous,
}

/// The font of one part of a line ([`Pdf::line_fonts`]), as it takes new text: which code
/// writes a character in it, if one can.
#[derive(Clone)]
pub struct LineFont {
    font: std::result::Result<Arc<OwnFont>, FontRefusal>,
    /// The font is an unembedded simple one whose plain ASCII is written as it is
    /// (`FontCtx::reusable`): the reader draws it in a font of its own. An embedded font's
    /// program decides, so no code is written whose glyph it lacks.
    ascii: bool,
    /// The codes the line shows in this font, and those the page shows in it.
    line: Arc<HashSet<u32>>,
    page: Arc<HashSet<u32>>,
    /// How each of the line's characters is drawn, for writing it again as it was
    /// (`edit.rs`), the same for all the line's fonts; `None` when that isn't known.
    drawn: Option<Arc<[Drawn]>>,
    /// A Type 3 font that stands its glyphs up where the text matrix turns text space over
    /// (`FontCtx::flipped`, PB-56): an edited line written anew turns text space over for
    /// what it keeps in the font (`edit.rs`).
    flipped: bool,
    /// A simple font's widths by code (in 1/1000 em), as the page reads them
    /// (`FontCtx::width`): what text written in it is measured by (`rewrap.rs`).
    widths: Option<Arc<[f32]>>,
    /// What the pages draw the font in when the PDF doesn't hold it (`stand_in.rs`).
    stand_in: Option<StandIn>,
    /// Where LimarePDF draws an underline and a strike-out for text in the font
    /// (`decorate.rs`).
    lines: FontLines,
}

impl std::fmt::Debug for LineFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LineFont")
            .field("refused", &self.refused())
            .field("ascii", &self.ascii)
            .finish()
    }
}

impl LineFont {
    /// Why the font's own program can't take new text, if it can't. An unembedded font
    /// says [`FontRefusal::NotEmbedded`] even when its plain ASCII can be written.
    pub fn refused(&self) -> Option<FontRefusal> {
        self.font.as_ref().err().copied()
    }

    /// Where LimarePDF draws an underline and a strike-out for the line's characters in this
    /// font, as its edits write them (NEW-07): its embedded program's, else its standard
    /// font's.
    pub fn lines(&self) -> FontLines {
        self.lines
    }

    /// Whether new text can be written in the font at all: its own program can take it, or
    /// it is an unembedded font whose plain ASCII is written as it is.
    pub fn takes_new_text(&self) -> bool {
        self.font.is_ok() || self.ascii
    }

    /// The code (its bytes) that writes `c` in this font, or why it can't be written. An
    /// unembedded font whose plain ASCII is reused writes ASCII as itself.
    pub fn code(&self, c: char) -> std::result::Result<Vec<u8>, CharRefusal> {
        let font = match &self.font {
            Ok(font) => font,
            Err(_) if self.ascii && (' '..='~').contains(&c) => return Ok(vec![c as u8]),
            Err(why) => return Err(CharRefusal::Font(*why)),
        };
        let code = self.pick(font, c)?;
        Ok(match font.two {
            true => vec![(code >> 8) as u8, code as u8],
            false => vec![code as u8],
        })
    }

    /// The code that writes `c` in `font`, this one's program: of those that pass every
    /// check, the one the line uses, else the page, else the lowest when they draw one glyph.
    fn pick(&self, font: &OwnFont, c: char) -> std::result::Result<u32, CharRefusal> {
        let found = font.check(c)?;
        let used = |codes: &HashSet<u32>| found.iter().find(|(k, _)| codes.contains(k));
        match used(&self.line).or_else(|| used(&self.page)) {
            Some(&(k, _)) => Ok(k),
            None if found.iter().all(|(_, g)| *g == found[0].1) => {
                Ok(found.iter().map(|(k, _)| *k).min().expect("found"))
            }
            None => Err(CharRefusal::Ambiguous),
        }
    }

    /// A small OpenType font drawing what can be written in this font as its own program
    /// draws it, for showing text typed in it (the app's typing fonts): the characters the
    /// line shows with a code of their own, as it shows them, then the others the font has a
    /// code for ([`LineFont::code`]), at most 4,096, each with its glyph's outline
    /// and the PDF's width as its advance, so that the caret goes where the text will be
    /// written. `None` when the program can't take new text. Drawing every glyph, it is for
    /// another thread than the window's.
    pub fn preview(&self) -> Option<Vec<u8>> {
        let font = self.font.as_ref().ok()?;
        // Each character with its codes and their widths.
        type Codes<'a> = &'a [(u32, Option<f32>)];
        let mut chars: Vec<(char, Codes)> =
            (font.by_char.iter()).map(|(c, k)| (*c, &k[..])).collect();
        chars.sort_unstable_by_key(|(c, _)| *c);
        let mut chosen: Vec<(char, u32, Option<f32>)> = Vec::new();
        let mut taken = HashSet::new();
        for &(c, codes) in &chars {
            if let Some(&(k, w)) = codes.iter().find(|(k, _)| self.line.contains(k)) {
                chosen.push((c, k, w));
                taken.insert(c);
            }
        }
        for &(c, codes) in &chars {
            if chosen.len() >= PREVIEW_MOST {
                break;
            }
            if let (false, Ok(k)) = (taken.contains(&c), self.pick(font, c)) {
                let w = (codes.iter().find(|(code, _)| *code == k)).and_then(|(_, w)| *w);
                chosen.push((c, k, w));
            }
        }
        let glyphs: Vec<Glyph> = (chosen.into_iter())
            .map(|(c, k, w)| {
                let mut outline = Outline::default();
                let advance = font.program.trace(font.glyph(k), &mut outline);
                let outline = rounded(outline);
                let advance = w.or(advance).unwrap_or(0.0);
                Glyph {
                    c,
                    advance,
                    outline,
                }
            })
            .collect();
        Some(opentype("Limare Preview", &glyphs, font.metrics))
    }

    /// What tells this font's preview ([`LineFont::preview`]) from another's: the same for
    /// one font on the lines that show the same codes in it. `None` when it has none.
    pub fn preview_key(&self) -> Option<u64> {
        let font = self.font.as_ref().ok()?;
        let mut line: Vec<u32> = self.line.iter().copied().collect();
        line.sort_unstable();
        let mut h = DefaultHasher::new();
        (font.key, line).hash(&mut h);
        Some(h.finish())
    }

    /// How wide `c` is when it is written in this font ([`LineFont::code`]), in 1/1000 em as
    /// the page reads it; `None` when it can't be written.
    pub(crate) fn advance(&self, c: char) -> Option<f32> {
        let bytes = self.code(c).ok()?;
        self.code_advance(&bytes, c)
    }

    /// How wide code `bytes`, drawing `c`, is in this font, in 1/1000 em as the page reads
    /// it; `None` when that isn't known.
    pub(crate) fn code_advance(&self, bytes: &[u8], c: char) -> Option<f32> {
        match bytes {
            [b] => self.widths.as_ref()?.get(*b as usize).copied(),
            [hi, lo] => {
                let code = u32::from(*hi) << 8 | u32::from(*lo);
                let font = self.font.as_ref().ok()?;
                let codes = font.by_char.get(&c)?;
                let found = codes.iter().find(|(k, _)| *k == code);
                found.and_then(|(_, w)| *w)
            }
            _ => None,
        }
    }

    /// What LimarePDF's pages draw the font in when the PDF names it but doesn't hold its
    /// program (ENH-25): text typed in it shows in that face while typing. `None` for a
    /// font the PDF holds, a Type 3 font, and Symbol or ZapfDingbats.
    pub fn stand_in(&self) -> Option<&StandIn> {
        self.stand_in.as_ref()
    }

    /// How each of the line's characters is drawn, when that is known.
    pub(crate) fn drawn(&self) -> Option<&[Drawn]> {
        self.drawn.as_deref()
    }

    /// The font turns its glyphs over to stand them up where the text matrix turns text
    /// space over (`FontCtx::flipped`), so what an edited line keeps in it is written in text
    /// space turned over.
    pub(crate) fn flipped(&self) -> bool {
        self.flipped
    }
}

impl Pdf {
    /// The fonts of text object `id` on page `page_index` (ids as in
    /// [`Pdf::page_objects`]), one for each part of the line ([`crate::PageObject::spans`]),
    /// in order: which characters each can write in its own program.
    pub fn line_fonts(&self, page_index: usize, id: usize) -> Result<Vec<LineFont>> {
        let (page, parsed) = self.load_edit(page_index)?;
        let obj = Self::pick(&parsed, id)?;
        let t = (obj.text.as_ref()).ok_or_else(|| anyhow!("object {id} is not text"))?;
        Ok(self.fonts_of(page, &parsed, t))
    }

    /// [`Pdf::line_fonts`] for every line of page `page_index`, by object id as in
    /// [`Pdf::page_objects`] (`None` for an object that isn't text), with the page read once
    /// and each of its fonts once: for reading the fonts of a page's lines as they are
    /// selected, one after another.
    pub fn page_line_fonts(&self, page_index: usize) -> Result<Vec<Option<Vec<LineFont>>>> {
        let (page, parsed) = self.load_edit(page_index)?;
        let fonts = self.font_resources(page);
        let mut read = PageFonts::new(&self.doc, &fonts);
        let lines = parsed.objs.iter().map(|o| o.text.as_ref());
        Ok(lines.map(|t| t.map(|t| read.of(&parsed, t))).collect())
    }

    /// [`Pdf::line_fonts`] for line `t` of page `page`, parsed as `parsed`.
    pub(crate) fn fonts_of(&self, page: ObjectId, parsed: &Parsed, t: &TextData) -> Vec<LineFont> {
        let fonts = self.font_resources(page);
        PageFonts::new(&self.doc, &fonts).of(parsed, t)
    }

    /// The fonts in page `page`'s resources, by name.
    pub(crate) fn font_resources(&self, page: ObjectId) -> Dictionary {
        let res = self.resolved_dict(self.inherited(page, b"Resources").as_ref());
        self.resolved_dict(res.get(b"Font").ok())
    }
}

/// A page's fonts as [`Pdf::line_fonts`] reads them, each read once: kept while several of
/// its lines are written.
pub(crate) struct PageFonts<'a> {
    doc: &'a Document,
    /// The page's fonts by name ([`Pdf::font_resources`]).
    fonts: &'a Dictionary,
    /// Each font read so far, as the page is read and as it takes new text; `None` for one
    /// the page doesn't have.
    read: HashMap<Vec<u8>, Option<(FontCtx<'a>, LineFont)>>,
}

impl<'a> PageFonts<'a> {
    pub(crate) fn new(doc: &'a Document, fonts: &'a Dictionary) -> Self {
        Self {
            doc,
            fonts,
            read: HashMap::new(),
        }
    }

    /// The fonts of line `t` of the page, parsed as `parsed`: one for each of its parts, in
    /// order. The codes a line uses in a font are those of all its parts in it.
    pub(crate) fn of(&mut self, parsed: &Parsed, t: &TextData) -> Vec<LineFont> {
        let (doc, fonts) = (self.doc, self.fonts);
        let mut out = Vec::new();
        for s in &t.spans {
            let read = self.read.entry(s.font.clone()).or_insert_with(|| {
                let (_, dict) = doc.dereference(fonts.get(&s.font).ok()?).ok()?;
                let dict = dict.as_dict().ok()?;
                let ctx = FontCtx::new(doc, dict);
                let mut page = HashSet::new();
                for o in parsed.objs.iter().filter_map(|o| o.text.as_ref()) {
                    for other in o.spans.iter().filter(|o| o.font == s.font) {
                        codes(&ctx, &parsed.ops, o, other, &mut page);
                    }
                }
                let font = OwnFont::read(doc, dict, &ctx).map(Arc::new);
                let unembedded = matches!(font, Err(FontRefusal::NotEmbedded));
                let widths = (!ctx.type0).then(|| (0..=255).map(|k| ctx.width(k, 1)).collect());
                // Its program as read already, so it isn't read twice.
                let lines = lines_of(doc, dict, font.as_ref().ok().and_then(|f| f.program.sfnt()));
                let font = LineFont {
                    font,
                    ascii: unembedded && ctx.reusable(),
                    line: Arc::default(),
                    page: Arc::new(page),
                    drawn: None,
                    flipped: ctx.flipped,
                    widths,
                    stand_in: crate::stand_in::stand_in(doc, dict),
                    lines,
                };
                Some((ctx, font))
            });
            let Some((ctx, font)) = read else {
                out.push(LineFont {
                    font: Err(FontRefusal::Unreadable),
                    ascii: false,
                    line: Arc::default(),
                    page: Arc::default(),
                    drawn: None,
                    flipped: false,
                    widths: None,
                    stand_in: None,
                    lines: FontLines::STANDARD,
                });
                continue;
            };
            let mut line = HashSet::new();
            for other in t.spans.iter().filter(|o| o.font == s.font) {
                codes(ctx, &parsed.ops, t, other, &mut line);
            }
            out.push(LineFont {
                line: Arc::new(line),
                ..font.clone()
            });
        }
        let ctxs: Vec<Option<&FontCtx>> = (t.spans.iter())
            .map(|s| Some(&self.read.get(&s.font)?.as_ref()?.0))
            .collect();
        let drawn: Option<Arc<[Drawn]>> = drawn(&parsed.ops, t, &ctxs).map(Into::into);
        for f in &mut out {
            f.drawn = drawn.clone();
        }
        out
    }
}

/// The codes part `s` of line `t` shows in its font, read as `ctx` reads them, put in
/// `into`; `ops` are the page's operators.
fn codes(ctx: &FontCtx, ops: &[Operation], t: &TextData, s: &Span, into: &mut HashSet<u32>) {
    for run in &t.runs[s.runs.0..s.runs.1] {
        for it in show_items(&ops[run.op], run.show) {
            if let Object::String(bytes, _) = it {
                into.extend(ctx.codes(&bytes).into_iter().map(|(k, ..)| k));
            }
        }
    }
}

/// Most characters a preview font holds ([`LineFont::preview`]): enough for a language's
/// letters and more, not all of a Chinese, Japanese or Korean font's.
const PREVIEW_MOST: usize = 4096;

/// Counts the segments of an outline.
#[derive(Default)]
struct Segments(usize);

impl OutlinePen for Segments {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {
        self.0 += 1;
    }
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
        self.0 += 1;
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.0 += 1;
    }
    fn close(&mut self) {}
}

/// An embedded font program, as hayro reads it to draw (`program/mod.rs` in its hayro-font
/// crate): by what it turns out to be, TrueType, OpenType, bare CFF or Type 1, whatever key
/// holds it.
pub(crate) struct Program {
    /// The program as drawn: OpenType without a `maxp` table as its `CFF ` table.
    pub(crate) font: Font,
    /// The program as the file holds it.
    file: Font,
}

impl Program {
    /// The program in `data`, unless hayro would pass over it: one it can't read, or a
    /// TrueType or OpenType one whose `post` table has a version it doesn't know (pdf.js
    /// issue 9462).
    pub(crate) fn new(data: Vec<u8>) -> Option<Self> {
        let file = Font::new(data, 0)?;
        let mut font = file.clone();
        if matches!(font.kind(), Kind::Sfnt(..)) && font.num_glyphs() == 0 {
            let cff = sfnt_of(&file).and_then(cff_table);
            if let Some(cff) = cff.and_then(|t| Font::new(t.to_vec(), 0)) {
                font = cff;
            }
        }
        let known = |v: (u16, u16)| matches!(v, (1, 0) | (2, 0) | (2, 5) | (3, 0));
        if matches!(font.kind(), Kind::Sfnt(..))
            && (font.tables().post()).is_ok_and(|p| !known(p.version().to_major_minor()))
        {
            return None;
        }
        Some(Self { font, file })
    }

    /// Whether the program is drawn as TrueType or OpenType.
    fn is_sfnt(&self) -> bool {
        matches!(self.font.kind(), Kind::Sfnt(..))
    }

    /// The bytes of a TrueType or OpenType program, as the file holds it.
    fn sfnt(&self) -> Option<&[u8]> {
        sfnt_of(&self.file)
    }

    fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(self.sfnt()?, 0).ok()
    }

    /// The CFF outlines: a bare program, or an OpenType font's `CFF ` table.
    fn cff(&self) -> Option<&CffFontRef<'_>> {
        let cff = GlyphSourceOrder::new(&[GlyphSource::Cff]);
        self.font.outline_glyphs_with(cff).cff_font()
    }

    /// The glyph the program's own encoding gives code `code`: a CFF program's (an OpenType
    /// one's `CFF ` table's) or a Type 1 one's.
    fn builtin(&self, code: u8) -> Option<GlyphId> {
        match self.font.kind() {
            Kind::Type1(t) => t.encoding()?.map(code),
            Kind::Cff(c, _) => c.encoding()?.map(code),
            Kind::Sfnt(..) => self.cff()?.encoding()?.map(code),
        }
    }

    fn num_glyphs(&self) -> u32 {
        self.font.num_glyphs()
    }

    /// Whether glyph `gid` draws something, and its advance width in 1/1000 em.
    fn draw(&self, gid: GlyphId) -> (bool, Option<f32>) {
        let mut pen = Segments::default();
        let advance = self.trace(gid, &mut pen);
        (pen.0 > 0, advance)
    }

    /// Glyph `gid` drawn with `pen` at 1000 units to the em; its advance width.
    pub(crate) fn trace(&self, gid: GlyphId, pen: &mut impl OutlinePen) -> Option<f32> {
        match self.font.kind() {
            Kind::Sfnt(..) => {
                let font = self.font()?;
                if let Some(o) = font.outline_glyphs().get(gid) {
                    let at = DrawSettings::unhinted(Size::new(1000.0), LocationRef::default());
                    let _ = o.draw(at, &mut *pen);
                }
                let metrics = font.glyph_metrics(Size::new(1000.0), LocationRef::default());
                metrics.advance_width(gid)
            }
            Kind::Cff(c, _) => {
                let sub = c.subfont(c.subfont_index(gid)?, &[]).ok()?;
                c.draw(&sub, gid, &[], Some(1000.0), pen).ok().flatten()
            }
            Kind::Type1(t) => t.draw(gid, Some(1000.0), pen).ok().flatten(),
        }
    }

    /// A TrueType or OpenType program's glyph names in its `post` table, by glyph, as hayro
    /// reads them (versions 1 and 2 only).
    fn post_names(&self) -> Vec<(GlyphId, String)> {
        let Some(post) = self.font().and_then(|f| f.post().ok()) else {
            return Vec::new();
        };
        match post.version().to_major_minor() {
            (1, 0) => (DEFAULT_GLYPH_NAMES.iter().enumerate())
                .map(|(gid, n)| (GlyphId::new(gid as u32), n.to_string()))
                .collect(),
            (2, 0) => {
                let (Some(index), Some(strings)) = (post.glyph_name_index(), post.string_data())
                else {
                    return Vec::new();
                };
                let own: Vec<Option<&str>> = (strings.iter())
                    .map(|s| s.ok().map(|s| s.as_str()))
                    .collect();
                let standard = DEFAULT_GLYPH_NAMES.len();
                (index.iter().enumerate())
                    .filter_map(|(gid, i)| {
                        let i = usize::from(i.get());
                        let name = match DEFAULT_GLYPH_NAMES.get(i) {
                            Some(n) => *n,
                            None => (*own.get(i - standard)?)?,
                        };
                        Some((GlyphId::new(gid as u32), name.to_string()))
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The name of glyph `gid` in the program, where it names its glyphs.
    fn name(&self, gid: GlyphId, post: &[(GlyphId, String)]) -> Option<String> {
        if let Kind::Type1(t) = self.font.kind() {
            return t.glyph_name(gid).map(str::to_string);
        }
        match self.cff().filter(|c| !c.is_cid()) {
            Some(cff) => {
                let sid = cff.charset()?.string_id(gid)?;
                Some(std::str::from_utf8(cff.string(sid)?).ok()?.to_string())
            }
            None => (post.iter().find(|(g, _)| *g == gid)).map(|(_, n)| n.clone()),
        }
    }

    /// Each glyph's characters by the program's Unicode cmaps: (3,1), (3,10) and (0,_).
    fn cmap_chars(&self) -> HashMap<GlyphId, Vec<char>> {
        let mut out: HashMap<GlyphId, Vec<char>> = HashMap::new();
        let Some(cmap) = self.font().and_then(|f| f.cmap().ok()) else {
            return out;
        };
        for r in cmap.encoding_records() {
            let unicode = match r.platform_id() {
                PlatformId::Windows => matches!(r.encoding_id(), 1 | 10),
                PlatformId::Unicode => true,
                _ => false,
            };
            let Some(sub) = unicode
                .then(|| r.subtable(cmap.offset_data()).ok())
                .flatten()
            else {
                continue;
            };
            for (cp, gid) in sub.iter() {
                let chars = out.entry(gid).or_default();
                if let Some(c) = char::from_u32(cp).filter(|c| !chars.contains(c)) {
                    chars.push(c);
                }
            }
        }
        out
    }
}

/// The bytes of `font` when it is TrueType or OpenType.
fn sfnt_of(font: &Font) -> Option<&[u8]> {
    match (font.kind(), font.source()) {
        (Kind::Sfnt(..), Source::Blob(data)) => Some(data),
        _ => None,
    }
}

/// An OpenType program's `CFF ` table, as hayro finds it: by the first record with its tag.
fn cff_table(data: &[u8]) -> Option<&[u8]> {
    let font = FontRef::from_index(data, 0).ok()?;
    let records = font.table_directory().table_records();
    let r = records.iter().find(|r| r.tag() == Tag::new(b"CFF "))?;
    let start = r.offset() as usize;
    data.get(start..start.checked_add(r.length() as usize)?)
}

/// How the font descriptor's `/Flags` say a TrueType font's glyphs are found, as hayro reads
/// them: by the encoding's glyph names when the nonsymbolic flag is set and no flag the PDF
/// specification doesn't define is (hayro's flags are then unread), else by code.
fn nonsymbolic(flags: Option<i64>) -> bool {
    const DEFINED: i64 = (0b111 << 16) | 0b110_1111;
    flags.is_some_and(|f| (0..=u32::MAX as i64).contains(&f) && f & !DEFINED == 0 && f & 32 != 0)
}

/// A CID font's `/CIDToGIDMap`: from CIDs to the program's glyphs.
#[derive(Clone)]
enum CidMap {
    Identity,
    Mapped {
        to: Vec<u16>,
        back: HashMap<GlyphId, u16>,
    },
}

impl CidMap {
    /// The map of CIDFont `desc`, as hayro reads it: a stream of two-byte glyph numbers for
    /// the first 65,536 CIDs, else Identity (named so, or not given, or anything else).
    /// `None` when the stream can't be decoded, which hayro may yet decode.
    fn of(doc: &Document, desc: &Dictionary) -> Option<Self> {
        let stream = (desc.get(b"CIDToGIDMap").ok())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_stream().ok());
        let Some(stream) = stream else {
            return Some(Self::Identity);
        };
        let data = stream.get_plain_content_with_limit(MAX_PROGRAM).ok()?;
        let to: Vec<u16> = (data.as_chunks::<2>().0.iter())
            .take(1 << 16)
            .map(|g| u16::from_be_bytes(*g))
            .collect();
        let back = (to.iter().enumerate())
            .map(|(cid, g)| (GlyphId::new(u32::from(*g)), cid as u16))
            .collect();
        Some(Self::Mapped { to, back })
    }

    fn to(&self, cid: u16) -> GlyphId {
        match self {
            Self::Identity => GlyphId::new(u32::from(cid)),
            Self::Mapped { to, .. } => {
                (to.get(usize::from(cid))).map_or(GlyphId::NOTDEF, |g| GlyphId::new(u32::from(*g)))
            }
        }
    }

    fn back(&self, gid: GlyphId) -> u16 {
        match self {
            Self::Identity => gid.to_u32() as u16,
            Self::Mapped { back, .. } => back.get(&gid).copied().unwrap_or(gid.to_u32() as u16),
        }
    }
}

/// The glyph CID `cid` draws in a CID font's `program`, as hayro finds it (`cid.rs`): through
/// the `/CIDToGIDMap`, except in a CID-keyed CFF program, which gives a CID's glyph itself
/// (or, with a map given, the map read backwards), and a Type 1 program (the CID itself).
fn cid_glyph(program: &Program, map: &CidMap, cid: u32) -> GlyphId {
    let font = &program.font;
    match font.kind() {
        Kind::Sfnt(..) => map.to(cid as u16),
        Kind::Cff(..) if font.is_cid_keyed() => match map {
            CidMap::Identity => font.glyph_by_cid(cid).unwrap_or(GlyphId::NOTDEF),
            CidMap::Mapped { .. } => GlyphId::new(u32::from(map.back(GlyphId::new(cid)))),
        },
        Kind::Cff(..) => map.to(cid as u16),
        Kind::Type1(_) => GlyphId::new(cid),
    }
}

/// The program in font descriptor `fd` under the first of `keys` it has; `None` when it has
/// none.
fn program_stream<'a>(doc: &'a Document, fd: &'a Dictionary, keys: &[&[u8]]) -> Option<&'a Stream> {
    keys.iter().find_map(|&k| {
        let (_, o) = doc.dereference(fd.get(k).ok()?).ok()?;
        o.as_stream().ok()
    })
}

fn sub_dict<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    let (_, o) = doc.dereference(d.get(key).ok()?).ok()?;
    match o {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn name<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    let (_, o) = doc.dereference(d.get(key).ok()?).ok()?;
    o.as_name().ok()
}

fn number(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<f32> {
    doc.dereference(d.get(key).ok()?).ok()?.1.as_float().ok()
}

/// A hash of a font's program `data` and its dictionaries `dicts` (as they print, the
/// objects they refer to by number), which tells it from another font.
fn key_of(data: &[u8], dicts: &[&Dictionary]) -> u64 {
    let mut h = DefaultHasher::new();
    data.hash(&mut h);
    for d in dicts {
        format!("{d:?}").hash(&mut h);
    }
    h.finish()
}

/// Font descriptor `fd`'s ascent and descent, in 1/1000 em, where it gives them; else
/// those of most Latin fonts.
fn metrics_of(doc: &Document, fd: &Dictionary) -> Metrics {
    let ascent = number(doc, fd, b"Ascent").filter(|a| a.is_finite() && *a > 0.0);
    let descent = number(doc, fd, b"Descent").filter(|d| d.is_finite() && *d < 0.0);
    Metrics {
        ascent: ascent.unwrap_or(800.0),
        descent: descent.unwrap_or(-200.0),
    }
}

/// `o` with each coordinate rounded to a whole unit (1/1000 em), which the renderer draws
/// alike and writes in fewer bytes.
fn rounded(o: Outline) -> Outline {
    let r = |x: f32| x.round();
    Outline(
        (o.0.into_iter())
            .map(|s| match s {
                Seg::Move(x, y) => Seg::Move(r(x), r(y)),
                Seg::Line(x, y) => Seg::Line(r(x), r(y)),
                Seg::Curve(a, b, c, d, e, f) => Seg::Curve(r(a), r(b), r(c), r(d), r(e), r(f)),
                Seg::Close => Seg::Close,
            })
            .collect(),
    )
}

/// The character a glyph name is drawn for in a TrueType font's Unicode cmap, as hayro reads
/// it: by the Adobe Glyph List, else a `uniXXXX` or `uXXXX` name.
fn name_char(name: &str) -> Option<char> {
    if let Some(c) = listed(name).and_then(|t| t.chars().next()) {
        return Some(c);
    }
    let hex = |s: &str| u32::from_str_radix(s, 16).ok().and_then(char::from_u32);
    match name.strip_prefix("uni") {
        Some(rest) => hex(rest),
        None => name.strip_prefix('u').and_then(hex),
    }
}

/// A font's own program, read for writing new text in it.
struct OwnFont {
    program: Program,
    /// Codes are two bytes (Identity-H), not one.
    two: bool,
    /// What tells the font from another: its program's bytes and its dictionaries, hashed.
    key: u64,
    /// The font descriptor's ascent and descent.
    metrics: Metrics,
    /// A simple font's glyph for each code, as the renderer finds it.
    glyphs: Vec<GlyphId>,
    /// A CID font's glyphs by CID.
    cids: CidMap,
    /// Each character with the codes that read as it alone, and the PDF's width for each
    /// (in 1/1000 em; `None` where it gives none).
    by_char: HashMap<char, Vec<(u32, Option<f32>)>>,
    /// Codes whose ToUnicode text isn't the character their encoding names.
    disagree: HashSet<u32>,
    /// The program's own glyph names in `post`, read when first needed.
    post: OnceLock<Vec<(GlyphId, String)>>,
    /// The program's characters for each glyph by its cmap, read when first needed.
    chars: OnceLock<HashMap<GlyphId, Vec<char>>>,
    /// Each character checked so far: its codes that pass, with their glyphs, or why none.
    checked: Mutex<HashMap<char, Checked>>,
}

/// The codes of a character that pass every check, with their glyphs, or why none does.
type Checked = std::result::Result<Vec<(u32, GlyphId)>, CharRefusal>;

impl OwnFont {
    /// Font `dict`'s own program, read for new text, or why it can't take any; `ctx` is the
    /// font as the page is read (`FontCtx::new(doc, dict)`).
    fn read(
        doc: &Document,
        dict: &Dictionary,
        ctx: &FontCtx,
    ) -> std::result::Result<Self, FontRefusal> {
        if dict.has(crate::embed::KEY) {
            return Err(FontRefusal::Own);
        }
        match name(doc, dict, b"Subtype").unwrap_or_default() {
            b"Type3" => Err(FontRefusal::Type3),
            b"Type0" => Self::cid(doc, dict, ctx),
            subtype => Self::simple(doc, dict, subtype, ctx),
        }
    }

    fn new(program: Program, two: bool) -> Self {
        Self {
            program,
            two,
            key: 0,
            metrics: Metrics {
                ascent: 800.0,
                descent: -200.0,
            },
            glyphs: Vec::new(),
            cids: CidMap::Identity,
            by_char: HashMap::new(),
            disagree: HashSet::new(),
            post: OnceLock::new(),
            chars: OnceLock::new(),
            checked: Mutex::new(HashMap::new()),
        }
    }

    /// A simple font (`subtype` Type1, MMType1, TrueType or OpenType).
    fn simple(
        doc: &Document,
        dict: &Dictionary,
        subtype: &[u8],
        ctx: &FontCtx,
    ) -> std::result::Result<Self, FontRefusal> {
        use FontRefusal::*;
        let fd = sub_dict(doc, dict, b"FontDescriptor").ok_or(NotEmbedded)?;
        let truetype = matches!(subtype, b"TrueType" | b"OpenType");
        // The renderer draws a TrueType font's program from `/FontFile2` when it is TrueType
        // or OpenType, and a Type 1 font's from `/FontFile3`, else `/FontFile`, whatever it
        // turns out to be; any other font in a standard face, or not at all.
        let all: [&[u8]; 3] = [b"FontFile2", b"FontFile3", b"FontFile"];
        let keys = match subtype {
            b"TrueType" | b"OpenType" => &all[..1],
            b"Type1" | b"MMType1" => &all[1..],
            _ => &[],
        };
        program_stream(doc, fd, &all).ok_or(NotEmbedded)?;
        let stream = program_stream(doc, fd, keys).ok_or(Unreadable)?;
        let data = (stream.get_plain_content_with_limit(MAX_PROGRAM)).map_err(|_| Unreadable)?;
        let (key_hash, metrics) = (key_of(&data, &[dict]), metrics_of(doc, fd));
        let program = Program::new(data).filter(|p| !truetype || p.is_sfnt());
        let mut font = Self::new(program.ok_or(Unreadable)?, false);
        (font.key, font.metrics) = (key_hash, metrics);

        let (base, differences) =
            match doc.dereference(dict.get(b"Encoding").unwrap_or(&Object::Null)) {
                Ok((_, Object::Dictionary(e))) => {
                    let base = name(doc, e, b"BaseEncoding").map_or(Base::BuiltIn, Base::named);
                    (base, differences(doc, e))
                }
                Ok((_, Object::Name(n))) => (Base::named(n), HashMap::new()),
                _ => (Base::BuiltIn, HashMap::new()),
            };
        let flags = (fd.get(b"Flags").ok())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_i64().ok());
        font.glyphs = match truetype {
            true => font.truetype_glyphs(base, &differences, nonsymbolic(flags)),
            false => font.named_glyphs(base, &differences),
        };

        let widths = simple_widths(doc, dict);
        for code in 0..=255u32 {
            let text = ctx.decode_code(code, &[code as u8]);
            let mut chars = text.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                if !c.is_control() && c != '\u{FFFD}' {
                    let w = widths[code as usize];
                    font.by_char.entry(c).or_default().push((code, w));
                }
            }
        }
        // A symbolic TrueType font is drawn by code, whatever its encoding names.
        let by_code = truetype && font.program.cff().is_none() && !nonsymbolic(flags);
        if !by_code {
            let mut plain = dict.clone();
            plain.remove(b"ToUnicode");
            let enc = FontCtx::new(doc, &plain);
            for code in 0..=255u32 {
                let known = match differences.get(&(code as u8)) {
                    Some(n) => glyph_text(n).is_some(),
                    None => base != Base::BuiltIn,
                };
                let raw = [code as u8];
                if known
                    && ctx.mapped(code).is_some()
                    && enc.decode_code(code, &raw) != ctx.decode_code(code, &raw)
                {
                    font.disagree.insert(code);
                }
            }
        }
        Ok(font)
    }

    /// A Type 0 font, whose codes must be its CIDs (Identity-H).
    fn cid(
        doc: &Document,
        dict: &Dictionary,
        ctx: &FontCtx,
    ) -> std::result::Result<Self, FontRefusal> {
        use FontRefusal::*;
        if ctx.vertical {
            return Err(Vertical);
        }
        if name(doc, dict, b"Encoding") != Some(b"Identity-H") {
            return Err(Cmap);
        }
        let desc = (dict.get(b"DescendantFonts").ok())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_array().ok())
            .and_then(|a| a.first())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
            .ok_or(Unreadable)?;
        let fd = sub_dict(doc, desc, b"FontDescriptor").ok_or(NotEmbedded)?;
        let keys: [&[u8]; 3] = [b"FontFile2", b"FontFile3", b"FontFile"];
        let stream = program_stream(doc, fd, &keys).ok_or(NotEmbedded)?;
        let data = (stream.get_plain_content_with_limit(MAX_PROGRAM)).map_err(|_| Unreadable)?;
        let (key, metrics) = (key_of(&data, &[dict, desc]), metrics_of(doc, fd));
        let mut font = Self::new(Program::new(data).ok_or(Unreadable)?, true);
        (font.key, font.metrics) = (key, metrics);
        font.cids = CidMap::of(doc, desc).ok_or(Unreadable)?;
        for code in 0..=0xFFFFu32 {
            let raw = [(code >> 8) as u8, code as u8];
            let Some(text) = ctx.known_text(code, &raw) else {
                continue;
            };
            let mut chars = text.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                if !c.is_control() && c != '\u{FFFD}' {
                    let w = ctx.width(code, 2);
                    font.by_char.entry(c).or_default().push((code, Some(w)));
                }
            }
        }
        Ok(font)
    }

    /// Each code's glyph in a Type 1 font, as hayro finds them (`type1.rs`): a `/Differences`
    /// name, else the program's own encoding (an OpenType program's `CFF ` table's), else
    /// the base encoding's name. A name is the first glyph so named in the program (in an
    /// OpenType one's `post` table, then its `CFF ` table), else `nbspace` and `sfthyphen`
    /// are tried as `space` and `hyphen`.
    fn named_glyphs(&self, base: Base, differences: &HashMap<u8, String>) -> Vec<GlyphId> {
        let program = &self.program.font;
        let glyph = |n: &str| {
            let normal = match n {
                "nbspace" => "space",
                "sfthyphen" => "hyphen",
                n => n,
            };
            (program.glyph_by_name(n)).or_else(|| program.glyph_by_name(normal))
        };
        (0..=255u8)
            .map(|code| {
                match differences.get(&code) {
                    Some(n) => glyph(n),
                    None if base == Base::BuiltIn => self.program.builtin(code),
                    None => base.name(code).and_then(glyph),
                }
                .unwrap_or(GlyphId::NOTDEF)
            })
            .collect()
    }

    /// Each code's glyph in a TrueType font, as hayro finds them (`true_type.rs`). A program
    /// with CFF outlines: by the code's glyph name (`/Differences`, else the base encoding,
    /// else the standard one) in the program. A nonsymbolic one: that name's character
    /// through a (3,1) cmap, else its Mac OS Roman code through a (1,0) cmap, else the first
    /// glyph so named in `post` (or a `gNN` name, the glyph's number). A symbolic one: the
    /// code through a (3,0) or (3,1) cmap (also at 0xF000, 0xF100 and 0xF200), or a (1,0) or
    /// (0,0) one. The cmaps are read as read-fonts reads them, with a `DMAP` table's first.
    fn truetype_glyphs(
        &self,
        base: Base,
        differences: &HashMap<u8, String>,
        nonsymbolic: bool,
    ) -> Vec<GlyphId> {
        let code_name = |code: u8| {
            (differences.get(&code).map(String::as_str))
                .or_else(|| base.name(code))
                .or_else(|| Base::Standard.name(code))
        };
        let program = &self.program.font;
        if self.program.cff().is_some() {
            return (0..=255u8)
                .map(|code| {
                    (code_name(code))
                        .and_then(|n| program.glyph_by_name(n))
                        .unwrap_or(GlyphId::NOTDEF)
                })
                .collect();
        }
        let charmap = program.charmap();
        let subtables: Vec<_> = (charmap.encodings())
            .filter_map(|e| Some((e.sfnt_ids()?, e)))
            .collect();
        (0..=255u8)
            .map(|code| {
                let mut glyph = None;
                if nonsymbolic {
                    let Some(name) = code_name(code) else {
                        return GlyphId::NOTDEF;
                    };
                    for &(ids, e) in &subtables {
                        if ids == (3, 1) {
                            glyph = glyph.or_else(|| {
                                name_char(name).and_then(|c| charmap.map_code(e, u32::from(c)))
                            });
                        }
                    }
                    for &(ids, e) in &subtables {
                        if ids == (1, 0) {
                            glyph = glyph.or_else(|| {
                                mac_code(name).and_then(|c| charmap.map_code(e, u32::from(c)))
                            });
                        }
                    }
                    if glyph.is_none() {
                        glyph = program.glyph_by_name(name).or_else(|| {
                            let n = name.strip_prefix('g')?.parse::<u32>().ok()?;
                            Some(GlyphId::new(n))
                        });
                    }
                } else {
                    for &((p, id), e) in &subtables {
                        if p == 3 && matches!(id, 0 | 1) {
                            for at in [0, 0xF000, 0xF100, 0xF200] {
                                glyph = glyph.or_else(|| charmap.map_code(e, u32::from(code) + at));
                            }
                        } else if matches!(p, 0 | 1) && id == 0 {
                            glyph = glyph.or_else(|| charmap.map_code(e, u32::from(code)));
                        }
                    }
                }
                glyph.unwrap_or(GlyphId::NOTDEF)
            })
            .collect()
    }

    fn post(&self) -> &[(GlyphId, String)] {
        self.post.get_or_init(|| self.program.post_names())
    }

    /// The glyph code `code` draws.
    fn glyph(&self, code: u32) -> GlyphId {
        match self.two {
            true => cid_glyph(&self.program, &self.cids, code),
            false => (self.glyphs.get(code as usize).copied()).unwrap_or(GlyphId::NOTDEF),
        }
    }

    /// What the program says glyph `gid` is: the characters its Unicode cmap maps to it,
    /// else its name's text; empty when it doesn't say.
    fn says(&self, gid: GlyphId) -> Vec<String> {
        let chars = self.chars.get_or_init(|| self.program.cmap_chars());
        match chars.get(&gid) {
            Some(cs) => cs.iter().map(char::to_string).collect(),
            None => (self.program.name(gid, self.post()))
                .and_then(|n| glyph_text(&n))
                .into_iter()
                .collect(),
        }
    }

    /// The codes that pass every check for `c`, with their glyphs, or why none does: of
    /// several failing, the reason the last one failed for.
    fn check(&self, c: char) -> Checked {
        let mut checked = self.checked.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = checked.get(&c) {
            return r.clone();
        }
        let r = self.verify(c);
        checked.insert(c, r.clone());
        r
    }

    fn verify(&self, c: char) -> Checked {
        use CharRefusal::*;
        let Some(codes) = self.by_char.get(&c) else {
            return Err(NoCode);
        };
        let blank = c.is_whitespace();
        let count = self.program.num_glyphs();
        let (mut why, mut found) = (NoCode, Vec::new());
        for &(code, width) in codes {
            if self.disagree.contains(&code) {
                why = Encoding;
                continue;
            }
            let gid = self.glyph(code);
            if gid == GlyphId::NOTDEF || gid.to_u32() >= count {
                why = NoGlyph;
                continue;
            }
            let (draws, advance) = self.program.draw(gid);
            if !draws && !blank {
                why = NoGlyph;
                continue;
            }
            let Some(w) = width else {
                why = Width;
                continue;
            };
            let off = match advance {
                Some(a) => (w - a).abs() > (a.abs() * 0.02).max(2.0),
                None => w <= 0.0 && !blank,
            };
            if off {
                why = Width;
                continue;
            }
            let says = self.says(gid);
            if !says.is_empty() && !says.iter().any(|t| t.chars().eq([c])) {
                why = Contradicted;
                continue;
            }
            found.push((code, gid));
        }
        if found.is_empty() {
            Err(why)
        } else {
            Ok(found)
        }
    }
}

/// An encoding dictionary's `/Differences`, as hayro reads them: each name at its code, a
/// number setting the next code.
fn differences(doc: &Document, e: &Dictionary) -> HashMap<u8, String> {
    let mut out = HashMap::new();
    let list = (e.get(b"Differences").ok())
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_array().ok());
    let mut code = 0i64;
    for o in list.into_iter().flatten() {
        match doc.dereference(o).map(|(_, o)| o) {
            Ok(Object::Integer(n)) => code = *n,
            Ok(Object::Real(n)) => code = *n as i64,
            Ok(Object::Name(n)) => {
                if let Ok(c) = u8::try_from(code) {
                    out.insert(c, String::from_utf8_lossy(n).into_owned());
                }
                code = code.saturating_add(1);
            }
            _ => {}
        }
    }
    out
}

/// A simple font's width for each code, as hayro reads them: given from `/FirstChar` to
/// `/LastChar` by `/Widths` (all three needed), `None` elsewhere.
fn simple_widths(doc: &Document, dict: &Dictionary) -> Vec<Option<f32>> {
    let mut out = vec![None; 256];
    let (Some(first), Some(last)) = (
        number(doc, dict, b"FirstChar"),
        number(doc, dict, b"LastChar"),
    ) else {
        return out;
    };
    let widths = (dict.get(b"Widths").ok())
        .and_then(|o| doc.dereference(o).ok())
        .and_then(|(_, o)| o.as_array().ok());
    let (Some(widths), true) = (widths, first >= 0.0 && last >= first) else {
        return out;
    };
    let count = ((last - first) as usize).saturating_add(1);
    for (i, w) in widths.iter().take(count).enumerate() {
        let code = (first as usize).saturating_add(i);
        if let (Some(slot), Ok((_, w))) = (out.get_mut(code), doc.dereference(w)) {
            *slot = w.as_float().ok();
        }
    }
    out
}

/// The text of an Identity CID font's glyphs from its program (PB-26): each glyph's
/// character by the program's Unicode cmap (the lowest outside the private use areas when
/// it has several), else by its glyph name. `None` when the program says nothing: a
/// CID-keyed CFF program names no glyphs.
pub(crate) struct CidText {
    program: Program,
    cids: CidMap,
    text: HashMap<GlyphId, String>,
}

impl CidText {
    /// The text of CID `cid`, if its glyph has any.
    pub(crate) fn get(&self, cid: u32) -> Option<&str> {
        let gid = cid_glyph(&self.program, &self.cids, cid);
        self.text.get(&gid).map(String::as_str)
    }
}

/// Most programs whose glyphs' text is kept between pages.
const KEPT: usize = 64;

/// [`CidText`] of CIDFont `desc`, kept between calls for the same program and map.
pub(crate) fn cid_text(doc: &Document, desc: &Dictionary) -> Option<Arc<CidText>> {
    static KEEP: LazyLock<Mutex<HashMap<u64, Option<Arc<CidText>>>>> =
        LazyLock::new(Default::default);
    let fd = sub_dict(doc, desc, b"FontDescriptor")?;
    let keys: [&[u8]; 3] = [b"FontFile2", b"FontFile3", b"FontFile"];
    let stream = program_stream(doc, fd, &keys)?;
    let mut h = DefaultHasher::new();
    stream.content.hash(&mut h);
    let map = (desc.get(b"CIDToGIDMap").ok()).and_then(|o| doc.dereference(o).ok());
    match map {
        Some((_, Object::Stream(s))) => s.content.hash(&mut h),
        Some((_, o)) => format!("{o:?}").hash(&mut h),
        None => {}
    }
    let key = h.finish();
    if let Some(t) = KEEP.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return t.clone();
    }
    let text = (stream.get_plain_content_with_limit(MAX_PROGRAM).ok())
        .and_then(Program::new)
        .and_then(|program| {
            let pua = |c: char| {
                matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{FFFFD}' | '\u{100000}'..='\u{10FFFD}')
            };
            let mut text: HashMap<GlyphId, String> = HashMap::new();
            for (gid, chars) in program.cmap_chars() {
                let best = (chars.iter().filter(|c| !pua(**c)).min())
                    .or_else(|| chars.iter().min());
                text.extend(best.map(|c| (gid, c.to_string())));
            }
            let post = program.post_names();
            for g in 0..program.num_glyphs() {
                let gid = GlyphId::new(g);
                if !text.contains_key(&gid) {
                    let t = program.name(gid, &post).and_then(|n| glyph_text(&n));
                    text.extend(t.map(|t| (gid, t)));
                }
            }
            let cids = CidMap::of(doc, desc)?;
            (!text.is_empty()).then(|| Arc::new(CidText { program, cids, text }))
        });
    let mut keep = KEEP.lock().unwrap_or_else(|e| e.into_inner());
    if keep.len() >= KEPT {
        keep.clear();
    }
    keep.insert(key, text.clone());
    text
}

#[cfg(test)]
mod tests;
