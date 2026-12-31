//! Small OpenType fonts that draw typing in a PDF font's own glyphs while an edited line keeps
//! that font (ENH-31). Core records each glyph's outline from the embedded program with a skrifa
//! pen ([`Outline`]) and writes the glyphs into a font of their own ([`opentype`]), which the
//! app loads like an installed font. The advances are the PDF's widths, so the caret matches
//! what is written.
//!
//! The outlines are CFF, a TrueType program's quadratic segments kept as the cubics that draw
//! them exactly, with coordinates to 1/65536 of a unit. skrifa draws an unhinted CFF outline in
//! whole units, as FreeType does, so a coordinate can come back up to a unit (1/1000 em) off.

use skrifa::outline::OutlinePen;
use std::collections::HashSet;

/// One segment of a glyph's outline, in units of a 1000-unit em, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    /// A cubic Bézier: its two control points, then where it ends.
    Curve(f32, f32, f32, f32, f32, f32),
    Close,
}

/// A glyph's outline as a pen draws it; a quadratic segment is recorded as the cubic that
/// draws it exactly (TrueType outlines).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Outline(pub Vec<Seg>);

impl Outline {
    /// Where the pen is: where the last segment ends, or its contour's start after a close.
    fn pen(&self) -> (f32, f32) {
        let mut closed = false;
        for seg in self.0.iter().rev() {
            match *seg {
                Seg::Close => closed = true,
                Seg::Move(x, y) => return (x, y),
                Seg::Line(x, y) | Seg::Curve(_, _, _, _, x, y) if !closed => return (x, y),
                Seg::Line(..) | Seg::Curve(..) => {}
            }
        }
        (0.0, 0.0)
    }
}

impl OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(Seg::Move(x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(Seg::Line(x, y));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (x0, y0) = self.pen();
        // Two thirds of the way from an end to the quadratic's control point.
        let toward = |from: f32, to: f32| from + 2.0 / 3.0 * (to - from);
        self.0.push(Seg::Curve(
            toward(x0, cx0),
            toward(y0, cy0),
            toward(x, cx0),
            toward(y, cy0),
            x,
            y,
        ));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.push(Seg::Curve(cx0, cy0, cx1, cy1, x, y));
    }

    fn close(&mut self) {
        self.0.push(Seg::Close);
    }
}

/// A character of a preview font: its outline and advance width (1/1000 em).
#[derive(Clone, Debug)]
pub(crate) struct Glyph {
    pub c: char,
    pub advance: f32,
    pub outline: Outline,
}

/// A preview font's vertical metrics in 1/1000 em: ascent above the baseline (positive)
/// and descent below it (zero or negative).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Metrics {
    pub ascent: f32,
    pub descent: f32,
}

/// The font's units per em, those of a PDF's glyph widths.
const UNITS_PER_EM: u16 = 1000;

/// How far from the origin a coordinate may be, in units: the distance between two still fits
/// a charstring's 16-bit operands, and every coordinate the 16-bit fields of the tables.
const LIMIT: f32 = 16_000.0;

/// The most characters a font holds: a CFF font names its glyphs with 16-bit string ids, the
/// first 391 of which are the standard strings.
const MAX_CHARS: usize = 65_536 - 391;

/// The most runs of characters a format 4 cmap holds before its last segment, its length
/// being 16 bits.
const MAX_SEGMENTS: usize = (65_535 - 16) / 8 - 1;

/// An OpenType font with CFF outlines holding `glyphs`, each character mapped to a glyph of
/// its own (glyph 0 an empty `.notdef`), named `name`.
///
/// The glyphs follow `.notdef` in the order of their characters. A character given twice
/// keeps its first glyph, and beyond 65,145 characters (what CFF glyph names allow) the
/// first are kept. Coordinates are kept within 16 em of the origin, and segments with ones
/// that aren't numbers left out; advances are rounded to whole units up to 32,767, and are 0
/// when they aren't numbers.
pub(crate) fn opentype(name: &str, glyphs: &[Glyph], m: Metrics) -> Vec<u8> {
    let mut seen = HashSet::new();
    let mut kept: Vec<&Glyph> = glyphs
        .iter()
        .filter(|g| seen.insert(g.c))
        .take(MAX_CHARS)
        .collect();
    kept.sort_by_key(|g| g.c);
    let chars: Vec<char> = kept.iter().map(|g| g.c).collect();
    let drawn: Vec<Drawn> = std::iter::once(Drawn::notdef())
        .chain(kept.iter().map(|g| Drawn::new(g)))
        .collect();
    let bbox = drawn
        .iter()
        .filter_map(|d| d.bounds)
        .reduce(Bounds::union)
        .unwrap_or_default();
    let ps = postscript_name(name);
    let family: String = name.chars().take(255).collect();
    let family = if family.trim().is_empty() {
        ps.clone()
    } else {
        family
    };
    let ascent = units(m.ascent, 800.0).max(0);
    let descent = units(m.descent, -200.0).min(0);
    sfnt(vec![
        (*b"CFF ", cff(&ps, &chars, &drawn, bbox)),
        (*b"OS/2", os2(&chars, &drawn, ascent, descent, bbox)),
        (*b"cmap", cmap(&chars)),
        (*b"head", head(bbox)),
        (*b"hhea", hhea(&drawn, ascent, descent)),
        (*b"hmtx", hmtx(&drawn)),
        (*b"maxp", maxp(drawn.len())),
        (*b"name", names(&family, &ps)),
        (*b"post", post()),
    ])
}

/// A glyph as the font holds it.
struct Drawn {
    advance: u16,
    charstring: Vec<u8>,
    /// Its outline's bounds, none when it draws nothing.
    bounds: Option<Bounds>,
}

impl Drawn {
    fn new(g: &Glyph) -> Self {
        // Whole units, up to what a charstring's width can be.
        let advance = if g.advance.is_finite() {
            g.advance.round().clamp(0.0, 32_767.0) as u16
        } else {
            0
        };
        let (charstring, bounds) = Charstring::write(&g.outline, advance);
        Drawn {
            advance,
            charstring,
            bounds,
        }
    }

    fn notdef() -> Self {
        Drawn {
            advance: 0,
            charstring: vec![ENDCHAR],
            bounds: None,
        }
    }
}

/// An outline's bounds in whole units, rounded outward.
#[derive(Clone, Copy, Default)]
struct Bounds {
    x_min: i16,
    y_min: i16,
    x_max: i16,
    y_max: i16,
}

impl Bounds {
    fn union(self, o: Self) -> Self {
        Bounds {
            x_min: self.x_min.min(o.x_min),
            y_min: self.y_min.min(o.y_min),
            x_max: self.x_max.max(o.x_max),
            y_max: self.y_max.max(o.y_max),
        }
    }
}

/// A point in 16.16 units, each coordinate kept within [`LIMIT`]; none when one isn't a
/// number.
fn point(x: f32, y: f32) -> Option<[i32; 2]> {
    let fixed = |v: f32| {
        v.is_finite()
            .then(|| (f64::from(v.clamp(-LIMIT, LIMIT)) * 65_536.0).round() as i32)
    };
    Some([fixed(x)?, fixed(y)?])
}

/// A vertical metric in whole units; `otherwise` when it isn't a number.
fn units(v: f32, otherwise: f32) -> i16 {
    let v = if v.is_finite() { v } else { otherwise };
    v.clamp(-LIMIT, LIMIT).round() as i16
}

/// Type 2 charstring operators.
const RLINETO: u8 = 5;
const RRCURVETO: u8 = 8;
const ENDCHAR: u8 = 14;
const RMOVETO: u8 = 21;

/// The most operands a charstring's stack holds.
const MAX_STACK: usize = 48;

/// A glyph's Type 2 charstring as it is written, with the advance `hmtx` has as its width and
/// no hints.
struct Charstring {
    out: Vec<u8>,
    /// The width (16.16), written before the first operator's operands; none when it is 0,
    /// the Private DICT's defaultWidthX.
    width: Option<i32>,
    /// The operator whose operands (16.16) wait to be written with more of the same.
    op: u8,
    args: Vec<i32>,
    /// The charstring's current point: the last point written.
    at: [i32; 2],
    /// Where the pen is: as `at`, else where a move left it or a closed contour's start.
    pen: [i32; 2],
    /// The start of the contour being drawn.
    start: [i32; 2],
    /// Whether a contour has been begun with a moveto since the last move or close.
    open: bool,
    /// The extremes the outline reaches, in 16.16 units.
    min: [f64; 2],
    max: [f64; 2],
}

impl Charstring {
    /// The charstring drawing `outline` at `advance`, and the outline's bounds.
    fn write(outline: &Outline, advance: u16) -> (Vec<u8>, Option<Bounds>) {
        let mut cs = Charstring {
            out: Vec::new(),
            width: (advance != 0).then(|| i32::from(advance) << 16),
            op: 0,
            args: Vec::new(),
            at: [0; 2],
            pen: [0; 2],
            start: [0; 2],
            open: false,
            min: [f64::INFINITY; 2],
            max: [f64::NEG_INFINITY; 2],
        };
        for seg in &outline.0 {
            match *seg {
                Seg::Move(x, y) => {
                    if let Some(p) = point(x, y) {
                        cs.pen = p;
                        cs.start = p;
                        cs.open = false;
                    }
                }
                Seg::Line(x, y) => {
                    if let Some(p) = point(x, y) {
                        cs.begin();
                        cs.add(RLINETO, &[p[0] - cs.at[0], p[1] - cs.at[1]]);
                        cs.reach(p);
                    }
                }
                Seg::Curve(x0, y0, x1, y1, x, y) => {
                    if let (Some(a), Some(b), Some(p)) = (point(x0, y0), point(x1, y1), point(x, y))
                    {
                        cs.begin();
                        let at = cs.at;
                        for axis in 0..2 {
                            let coords = [at, a, b, p].map(|q| f64::from(q[axis]));
                            for v in turns(coords) {
                                cs.reach_axis(axis, v.round());
                            }
                        }
                        cs.add(
                            RRCURVETO,
                            &[
                                a[0] - at[0],
                                a[1] - at[1],
                                b[0] - a[0],
                                b[1] - a[1],
                                p[0] - b[0],
                                p[1] - b[1],
                            ],
                        );
                        cs.reach(p);
                    }
                }
                Seg::Close => {
                    if cs.open {
                        cs.open = false;
                        cs.pen = cs.start;
                    }
                }
            }
        }
        cs.flush();
        if let Some(width) = cs.width.take() {
            operand(&mut cs.out, width);
        }
        cs.out.push(ENDCHAR);
        let bounds = (cs.min[0] <= cs.max[0]).then(|| {
            let whole = |v: f64, round: fn(f64) -> f64| round(v / 65_536.0) as i16;
            Bounds {
                x_min: whole(cs.min[0], f64::floor),
                y_min: whole(cs.min[1], f64::floor),
                x_max: whole(cs.max[0], f64::ceil),
                y_max: whole(cs.max[1], f64::ceil),
            }
        });
        (cs.out, bounds)
    }

    /// Begins a contour where the pen is, unless one is open.
    fn begin(&mut self) {
        if !self.open {
            let pen = self.pen;
            self.flush();
            self.op = RMOVETO;
            self.args.extend(self.width.take());
            self.args
                .extend_from_slice(&[pen[0] - self.at[0], pen[1] - self.at[1]]);
            self.flush();
            self.at = pen;
            self.start = pen;
            self.open = true;
            self.reach(pen);
        }
    }

    /// Adds a segment's operands, to be written with the ones before while they are for the
    /// same operator and the stack has room.
    fn add(&mut self, op: u8, args: &[i32]) {
        if op != self.op || self.args.len() + args.len() > MAX_STACK {
            self.flush();
            self.op = op;
        }
        self.args.extend_from_slice(args);
    }

    /// Writes the waiting operands and their operator.
    fn flush(&mut self) {
        if !self.args.is_empty() {
            for &v in &self.args {
                operand(&mut self.out, v);
            }
            self.out.push(self.op);
            self.args.clear();
        }
    }

    /// Moves the current point and the pen to `p`, where a segment ends, which the outline
    /// reaches.
    fn reach(&mut self, p: [i32; 2]) {
        self.at = p;
        self.pen = p;
        for (axis, &v) in p.iter().enumerate() {
            self.reach_axis(axis, f64::from(v));
        }
    }

    fn reach_axis(&mut self, axis: usize, v: f64) {
        self.min[axis] = self.min[axis].min(v);
        self.max[axis] = self.max[axis].max(v);
    }
}

/// The values one coordinate of a cubic Bézier takes where it turns inside the curve, from
/// that coordinate of its four points.
fn turns(p: [f64; 4]) -> impl Iterator<Item = f64> {
    let (d0, d1, d2) = (p[1] - p[0], p[2] - p[1], p[3] - p[2]);
    // The derivative over 3 is a t² + b t + c.
    let (a, b, c) = (d0 - 2.0 * d1 + d2, 2.0 * (d1 - d0), d0);
    let roots = if a == 0.0 {
        [(b != 0.0).then_some(-c / b), None]
    } else {
        let discriminant = b * b - 4.0 * a * c;
        if discriminant < 0.0 {
            [None, None]
        } else {
            let s = discriminant.sqrt();
            [Some((-b + s) / (2.0 * a)), Some((-b - s) / (2.0 * a))]
        }
    };
    roots
        .into_iter()
        .flatten()
        .filter(|t| *t > 0.0 && *t < 1.0)
        .map(move |t| {
            let u = 1.0 - t;
            u * u * u * p[0] + 3.0 * u * u * t * p[1] + 3.0 * u * t * t * p[2] + t * t * t * p[3]
        })
}

/// Writes a charstring operand given in 16.16 units: a whole number in its shortest form,
/// else as 16.16 fixed.
fn operand(out: &mut Vec<u8>, v: i32) {
    if v & 0xFFFF == 0 {
        int(out, v >> 16);
    } else {
        out.push(255);
        out.extend_from_slice(&v.to_be_bytes());
    }
}

/// Writes a whole number in the forms a charstring and a DICT share, up to 16 bits.
fn int(out: &mut Vec<u8>, v: i32) {
    match v {
        -107..=107 => out.push((v + 139) as u8),
        108..=1131 => out.extend_from_slice(&[((v - 108) >> 8) as u8 + 247, (v - 108) as u8]),
        -1131..=-108 => out.extend_from_slice(&[((-v - 108) >> 8) as u8 + 251, (-v - 108) as u8]),
        _ => {
            out.push(28);
            out.extend_from_slice(&(v.clamp(-32_768, 32_767) as i16).to_be_bytes());
        }
    }
}

/// Writes a DICT offset or size in five bytes, whatever its value, so that a DICT's size
/// doesn't depend on the offsets in it.
fn offset(out: &mut Vec<u8>, v: usize) {
    out.push(29);
    out.extend_from_slice(&i32::try_from(v).unwrap_or(i32::MAX).to_be_bytes());
}

/// A CFF INDEX of `items`.
fn index<T: AsRef<[u8]>>(items: &[T]) -> Vec<u8> {
    let items = &items[..items.len().min(65_535)];
    let mut out = Vec::new();
    out.u16(items.len() as u16);
    if items.is_empty() {
        return out;
    }
    let last = 1 + items.iter().map(|i| i.as_ref().len()).sum::<usize>();
    let size = match last {
        0..=0xFF => 1,
        0x100..=0xFFFF => 2,
        0x1_0000..=0xFF_FFFF => 3,
        _ => 4,
    };
    out.push(size as u8);
    let mut at = 1;
    let put = |out: &mut Vec<u8>, at: usize| {
        out.extend_from_slice(&u32::try_from(at).unwrap_or(u32::MAX).to_be_bytes()[4 - size..]);
    };
    put(&mut out, at);
    for item in items {
        at += item.as_ref().len();
        put(&mut out, at);
    }
    for item in items {
        out.extend_from_slice(item.as_ref());
    }
    out
}

/// A glyph's name: `uni0041` in the BMP, `u1D400` beyond.
fn glyph_name(c: char) -> String {
    let c = u32::from(c);
    if c <= 0xFFFF {
        format!("uni{c:04X}")
    } else {
        format!("u{c:X}")
    }
}

/// The `CFF ` table: one font, not CID-keyed, its glyphs named after their characters, with
/// no subroutines.
fn cff(ps: &str, chars: &[char], glyphs: &[Drawn], bbox: Bounds) -> Vec<u8> {
    let name_index = index(&[ps]);
    // The glyphs' names, string ids 391 on in glyph order.
    let names: Vec<String> = chars.iter().map(|&c| glyph_name(c)).collect();
    let strings = index(&names);
    let global_subrs = index::<&[u8]>(&[]);
    let charset = match chars.len().checked_sub(1) {
        // Format 2: one range of string ids from 391.
        Some(left) => {
            let mut charset = vec![2];
            charset.u16(391);
            charset.u16(left as u16);
            charset
        }
        // Format 0 with no glyphs but .notdef.
        None => vec![0],
    };
    let charstrings: Vec<&[u8]> = glyphs.iter().map(|g| &g.charstring[..]).collect();
    let charstrings = index(&charstrings);
    // defaultWidthX 0, nominalWidthX 0.
    let private = [139, 20, 139, 21];
    let top = |charset_at, charstrings_at, private_at| {
        let mut dict = Vec::new();
        for v in [bbox.x_min, bbox.y_min, bbox.x_max, bbox.y_max] {
            int(&mut dict, v.into());
        }
        dict.push(5); // FontBBox
        offset(&mut dict, charset_at);
        dict.push(15); // charset
        offset(&mut dict, charstrings_at);
        dict.push(17); // CharStrings
        offset(&mut dict, private.len());
        offset(&mut dict, private_at);
        dict.push(18); // Private
        dict
    };
    let top_size = index(&[top(0, 0, 0)]).len();
    let charset_at = 4 + name_index.len() + top_size + strings.len() + global_subrs.len();
    let charstrings_at = charset_at + charset.len();
    let private_at = charstrings_at + charstrings.len();
    // Version 1.0, a 4-byte header, 4-byte offsets.
    let mut out = vec![1, 0, 4, 4];
    for part in [
        name_index,
        index(&[top(charset_at, charstrings_at, private_at)]),
        strings,
        global_subrs,
        charset,
        charstrings,
    ] {
        out.extend_from_slice(&part);
    }
    out.extend_from_slice(&private);
    out
}

/// The `cmap` table for `chars`, sorted, glyph `i + 1` drawing `chars[i]`: format 4 under
/// (0, 3) and (3, 1), and format 12 with every character under (0, 4) and (3, 10) as well
/// when some are beyond U+FFFE or there are more runs of them than format 4 holds.
fn cmap(chars: &[char]) -> Vec<u8> {
    // Runs of consecutive characters, which consecutive glyphs draw: first, last, first glyph.
    let mut runs: Vec<[u32; 3]> = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        let c = u32::from(c);
        match runs.last_mut() {
            Some(run) if run[1] + 1 == c => run[1] = c,
            _ => runs.push([c, c, i as u32 + 1]),
        }
    }
    let bmp: Vec<[u32; 3]> = runs
        .iter()
        .filter(|r| r[0] < 0xFFFF)
        .map(|&[first, last, gid]| [first, last.min(0xFFFE), gid])
        .collect();
    let full = chars.last().is_some_and(|&c| u32::from(c) >= 0xFFFF) || bmp.len() > MAX_SEGMENTS;
    let format4 = format4(&bmp[..bmp.len().min(MAX_SEGMENTS)]);
    let records: &[(u16, u16, bool)] = if full {
        &[(0, 3, false), (0, 4, true), (3, 1, false), (3, 10, true)]
    } else {
        &[(0, 3, false), (3, 1, false)]
    };
    let format4_at = 4 + 8 * records.len() as u32;
    let format12_at = format4_at + format4.len() as u32;
    let mut t = Vec::new();
    t.u16(0);
    t.u16(records.len() as u16);
    for &(platform, encoding, every) in records {
        t.u16(platform);
        t.u16(encoding);
        t.u32(if every { format12_at } else { format4_at });
    }
    t.extend_from_slice(&format4);
    if full {
        t.u16(12);
        t.u16(0);
        t.u32(16 + 12 * runs.len() as u32);
        t.u32(0); // language
        t.u32(runs.len() as u32);
        for run in &runs {
            for v in run {
                t.u32(*v);
            }
        }
    }
    t
}

/// A format 4 cmap subtable of `runs` (first, last, first glyph), each a segment, then the
/// last segment for U+FFFF.
fn format4(runs: &[[u32; 3]]) -> Vec<u8> {
    let segments: Vec<[u16; 3]> = runs
        .iter()
        .map(|&[first, last, gid]| [first as u16, last as u16, gid.wrapping_sub(first) as u16])
        .chain([[0xFFFF, 0xFFFF, 1]])
        .collect();
    let n = segments.len() as u16;
    let selector = 15 - n.leading_zeros() as u16;
    let mut t = Vec::new();
    t.u16(4);
    t.u16(16 + 8 * n); // length
    t.u16(0); // language
    t.u16(2 * n);
    t.u16(2 << selector); // searchRange
    t.u16(selector);
    t.u16(2 * n - (2 << selector)); // rangeShift
    for s in &segments {
        t.u16(s[1]);
    }
    t.u16(0);
    for s in &segments {
        t.u16(s[0]);
    }
    for s in &segments {
        t.u16(s[2]); // idDelta
    }
    for _ in &segments {
        t.u16(0); // idRangeOffset
    }
    t
}

/// The `OS/2` table, version 4.
fn os2(chars: &[char], glyphs: &[Drawn], ascent: i16, descent: i16, bbox: Bounds) -> Vec<u8> {
    let widths: Vec<u64> = glyphs
        .iter()
        .map(|g| u64::from(g.advance))
        .filter(|&a| a > 0)
        .collect();
    let n = widths.len() as u64;
    let average = (widths.iter().sum::<u64>() + n / 2)
        .checked_div(n)
        .unwrap_or(0);
    let char_index = |c: Option<&char>| c.map_or(0, |&c| u32::from(c).min(0xFFFF) as u16);
    let win_ascent = ascent.max(bbox.y_max).max(0) as u16;
    let win_descent = (-i32::from(descent.min(bbox.y_min))).max(0) as u16;
    let mut t = Vec::with_capacity(96);
    t.u16(4);
    t.i16(average.min(32_767) as i16); // xAvgCharWidth
    t.u16(400); // usWeightClass: regular
    t.u16(5); // usWidthClass: medium
    t.u16(0); // fsType: installable

    // Subscripts' and superscripts' sizes and offsets, the strikeout's size and position.
    for v in [650, 600, 0, 75, 650, 600, 0, 350, 50, 250] {
        t.i16(v);
    }
    t.i16(0); // sFamilyClass
    t.extend_from_slice(&[0; 10]); // PANOSE: any
    t.extend_from_slice(&[0; 16]); // ulUnicodeRange1 to 4
    t.extend_from_slice(b"NONE"); // achVendID
    t.u16(0x00C0); // fsSelection: REGULAR, USE_TYPO_METRICS
    t.u16(char_index(chars.first()));
    t.u16(char_index(chars.last()));
    t.i16(ascent);
    t.i16(descent);
    t.i16(0); // sTypoLineGap
    t.u16(win_ascent);
    t.u16(win_descent);
    t.extend_from_slice(&[0; 8]); // ulCodePageRange1 and 2
    t.i16(0); // sxHeight
    t.i16(0); // sCapHeight
    t.u16(0); // usDefaultChar
    t.u16(0x20); // usBreakChar
    t.u16(0); // usMaxContext
    t
}

/// The `head` table; its `checkSumAdjustment` is set once the whole file is written.
fn head(bbox: Bounds) -> Vec<u8> {
    let mut t = Vec::with_capacity(54);
    t.u16(1);
    t.u16(0);
    t.u32(0x0001_0000); // fontRevision 1.0
    t.u32(0); // checkSumAdjustment
    t.u32(0x5F0F_3CF5); // magicNumber
    t.u16(0b11); // flags: baseline at y = 0, left side bearing at x = 0
    t.u16(UNITS_PER_EM);
    // Created and modified: 1 January 2026, in seconds from 1904, so the file is the same each
    // time (0 reads as a Unix time to fontTools).
    for _ in 0..2 {
        t.extend_from_slice(&3_850_070_400_i64.to_be_bytes());
    }
    for v in [bbox.x_min, bbox.y_min, bbox.x_max, bbox.y_max] {
        t.i16(v);
    }
    t.u16(0); // macStyle
    t.u16(8); // lowestRecPPEM
    t.i16(2); // fontDirectionHint
    t.i16(0); // indexToLocFormat
    t.i16(0); // glyphDataFormat
    t
}

/// The `hhea` table, with a metric for each glyph.
fn hhea(glyphs: &[Drawn], ascent: i16, descent: i16) -> Vec<u8> {
    let inked = || glyphs.iter().filter_map(|g| Some((g.advance, g.bounds?)));
    let min_lsb = inked().map(|(_, b)| b.x_min).min().unwrap_or(0);
    let min_rsb = inked()
        .map(|(a, b)| i32::from(a) - i32::from(b.x_max))
        .min()
        .unwrap_or(0)
        .clamp(-32_768, 32_767) as i16;
    let x_max_extent = inked().map(|(_, b)| b.x_max).max().unwrap_or(0);
    let mut t = Vec::with_capacity(36);
    t.u16(1);
    t.u16(0);
    t.i16(ascent);
    t.i16(descent);
    t.i16(0); // lineGap
    t.u16(glyphs.iter().map(|g| g.advance).max().unwrap_or(0));
    t.i16(min_lsb);
    t.i16(min_rsb);
    t.i16(x_max_extent);
    t.i16(1); // caretSlopeRise
    t.i16(0); // caretSlopeRun
    t.i16(0); // caretOffset
    t.extend_from_slice(&[0; 8]); // reserved
    t.i16(0); // metricDataFormat
    t.u16(glyphs.len() as u16); // numberOfHMetrics
    t
}

/// The `hmtx` table: each glyph's advance, and its outline's left edge as its left side
/// bearing.
fn hmtx(glyphs: &[Drawn]) -> Vec<u8> {
    let mut t = Vec::with_capacity(4 * glyphs.len());
    for g in glyphs {
        t.u16(g.advance);
        t.i16(g.bounds.map_or(0, |b| b.x_min));
    }
    t
}

/// The `maxp` table, version 0.5 as a CFF font's is.
fn maxp(glyphs: usize) -> Vec<u8> {
    let mut t = Vec::with_capacity(6);
    t.u32(0x0000_5000);
    t.u16(glyphs as u16);
    t
}

/// The `name` table, in Windows' Unicode (UTF-16) English names.
fn names(family: &str, ps: &str) -> Vec<u8> {
    let unique = format!("{ps};LimarePDF preview");
    let strings = [
        (1, family),
        (2, "Regular"),
        (3, unique.as_str()),
        (4, family),
        (5, "Version 1.000"),
        (6, ps),
    ];
    let mut t = Vec::new();
    t.u16(0);
    t.u16(strings.len() as u16);
    t.u16(6 + 12 * strings.len() as u16); // storageOffset
    let mut storage = Vec::new();
    for (id, s) in strings {
        let at = storage.len() as u16;
        for unit in s.encode_utf16() {
            storage.u16(unit);
        }
        t.u16(3); // Windows
        t.u16(1); // Unicode BMP
        t.u16(0x409); // English (United States)
        t.u16(id);
        t.u16(storage.len() as u16 - at);
        t.u16(at);
    }
    t.extend_from_slice(&storage);
    t
}

/// The `post` table, version 3.0: no glyph names (the CFF table has them).
fn post() -> Vec<u8> {
    let mut t = Vec::with_capacity(32);
    t.u32(0x0003_0000);
    t.u32(0); // italicAngle
    t.i16(-100); // underlinePosition
    t.i16(50); // underlineThickness
    t.extend_from_slice(&[0; 20]); // isFixedPitch, and the memory hints
    t
}

/// The PostScript name: `name`'s ASCII letters, digits and hyphens, at most 63 of them, else
/// "Preview".
fn postscript_name(name: &str) -> String {
    let ps: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(63)
        .collect();
    if ps.is_empty() {
        "Preview".to_owned()
    } else {
        ps
    }
}

/// The OpenType file of `tables` (tags and contents): sorted by tag, each 4-byte aligned, with
/// their checksums and the `head` table's `checkSumAdjustment`.
fn sfnt(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    let n = tables.len() as u16;
    let selector = 15 - n.leading_zeros() as u16;
    let mut out = Vec::new();
    out.extend_from_slice(b"OTTO");
    out.u16(n);
    out.u16(16 << selector); // searchRange
    out.u16(selector);
    out.u16(16 * n - (16 << selector)); // rangeShift
    let mut at = 12 + 16 * tables.len();
    let mut head = None;
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.u32(checksum(data));
        out.u32(at as u32);
        out.u32(data.len() as u32);
        if tag == b"head" {
            head = Some(at);
        }
        at += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    if let Some(head) = head {
        let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(checksum(&out));
        out[head + 8..head + 12].copy_from_slice(&adjustment.to_be_bytes());
    }
    out
}

/// The OpenType checksum of `data`: the sum of its big-endian 32-bit words, the last padded
/// with zeros.
fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0, |sum: u32, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// Big-endian numbers, as the tables hold them.
trait Put {
    fn u16(&mut self, v: u16);
    fn i16(&mut self, v: i16);
    fn u32(&mut self, v: u32);
}

impl Put for Vec<u8> {
    fn u16(&mut self, v: u16) {
        self.extend_from_slice(&v.to_be_bytes());
    }

    fn i16(&mut self, v: i16) {
        self.extend_from_slice(&v.to_be_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.extend_from_slice(&v.to_be_bytes());
    }
}

#[cfg(test)]
mod tests;
