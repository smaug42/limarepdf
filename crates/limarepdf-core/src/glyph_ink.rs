//! Glyphs filled into pixels, to compare with a scan's print (`ocr_editable.rs`): a face's
//! outline flattened to straight edges, and the pixels whose middles it winds round (the
//! non-zero rule) inked, without anti-aliasing, as a scan binarised is.

use crate::base_encodings::Base;
use crate::embed::Face;
use crate::fonts::{Family, FontChoice};
use crate::own_font::Program;
use crate::preview_font::{Outline, Seg};
use hayro::hayro_interpret::font::StandardFont;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::DrawSettings;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::sync::OnceLock;

/// A glyph's outline as straight edges, in thousandths of an em, y up: each from (x0, y0) to
/// (x1, y1).
#[derive(Clone, Debug, Default)]
pub(crate) struct Edges(pub Vec<[f32; 4]>);

impl Edges {
    /// Glyph `g` of `face`; no edges when it has no outline (a space).
    pub(crate) fn of(face: &Face, g: u16) -> Self {
        let (data, index) = face.file();
        match FontRef::from_index(data, index) {
            Ok(font) => Self::drawn(&font, GlyphId::new(g.into()), face.location()),
            Err(_) => Self::default(),
        }
    }

    /// Glyph `g` of `font` at `location`, as [`Edges::of`].
    pub(crate) fn drawn(font: &FontRef, g: GlyphId, location: LocationRef) -> Self {
        let mut pen = Outline::default();
        let settings = DrawSettings::unhinted(Size::new(1000.0), location);
        let drawn = (font.outline_glyphs().get(g)).map(|o| o.draw(settings, &mut pen).is_ok());
        match drawn {
            Some(true) => Self(flattened(&pen.0)),
            _ => Self::default(),
        }
    }

    /// How much of the line across it at height `y` it inks (the non-zero rule).
    pub(crate) fn ink_across(&self, y: f32) -> f32 {
        // Where each edge crosses the line, and which way it goes.
        let mut cross: Vec<(f32, i32)> = (self.0.iter())
            .filter(|e| (e[1] <= y) != (e[3] <= y))
            .map(|e| {
                let x = e[0] + (y - e[1]) / (e[3] - e[1]) * (e[2] - e[0]);
                (x, if e[3] > e[1] { 1 } else { -1 })
            })
            .collect();
        cross.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut wind, mut from, mut ink) = (0, 0.0, 0.0);
        for (x, way) in cross {
            if wind != 0 {
                ink += x - from;
            }
            (wind, from) = (wind + way, x);
        }
        ink
    }

    /// The glyph standard font `f` draws for WinAnsi code `code` as LimarePDF draws it
    /// (hayro's `standard_font.rs` and `text.rs`): its program's glyph of the code's name,
    /// stretched across to `width`, the standard font's width for it in thousandths of an em.
    /// No edges when it has none.
    pub(crate) fn standard(f: FontChoice, code: u8, width: f32) -> Self {
        let program = standard_program(f);
        let name = Base::WinAnsi.name(code);
        let Some((program, gid)) = program.zip(name.and_then(|n| program?.font.glyph_by_name(n)))
        else {
            return Self::default();
        };
        let mut pen = Outline::default();
        let advance = program.trace(gid, &mut pen);
        let stretch = match advance {
            Some(a) if a != 0.0 => width / a,
            _ => 1.0,
        };
        let mut edges = flattened(&pen.0);
        for e in &mut edges {
            e[0] *= stretch;
            e[2] *= stretch;
        }
        Self(edges)
    }

    /// The box round it, x0, y0, x1, y1; `None` when it has no edges.
    pub(crate) fn bounds(&self) -> Option<[f32; 4]> {
        (self.0.iter()).fold(None, |b: Option<[f32; 4]>, e| {
            let [x0, x1] = [e[0].min(e[2]), e[0].max(e[2])];
            let [y0, y1] = [e[1].min(e[3]), e[1].max(e[3])];
            Some(match b {
                None => [x0, y0, x1, y1],
                Some(b) => [b[0].min(x0), b[1].min(y0), b[2].max(x1), b[3].max(y1)],
            })
        })
    }
}

/// The program hayro draws standard font `f` with, read once: with its `embed-fonts`,
/// Foxit's (bare CFF, though named `.pfb`).
fn standard_program(f: FontChoice) -> Option<&'static Program> {
    use StandardFont::*;
    static READ: [OnceLock<Option<Program>>; 12] = [const { OnceLock::new() }; 12];
    let (family, faces) = match f.family {
        Family::Times => (0, [TimesRoman, TimesBold, TimesItalic, TimesBoldItalic]),
        Family::Courier => (
            1,
            [Courier, CourierBold, CourierOblique, CourierBoldOblique],
        ),
        Family::Helvetica | Family::Installed(_) => (
            2,
            [
                Helvetica,
                HelveticaBold,
                HelveticaOblique,
                HelveticaBoldOblique,
            ],
        ),
    };
    let style = usize::from(f.bold) + 2 * usize::from(f.italic);
    let read = || Program::new((*faces[style].get_font_data().0).as_ref().to_vec());
    READ[4 * family + style].get_or_init(read).as_ref()
}

/// `segs` as straight edges: a curve in pieces about a thirtieth of an em long along its
/// control polygon, 16 at most; each contour closed.
fn flattened(segs: &[Seg]) -> Vec<[f32; 4]> {
    fn edge(out: &mut Vec<[f32; 4]>, a: (f32, f32), b: (f32, f32)) {
        if a != b {
            out.push([a.0, a.1, b.0, b.1]);
        }
    }
    let dist = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
    let mut out = Vec::new();
    let (mut start, mut at, mut open) = ((0.0, 0.0), (0.0, 0.0), false);
    for s in segs {
        match *s {
            Seg::Move(x, y) => {
                if open {
                    edge(&mut out, at, start);
                }
                (start, at, open) = ((x, y), (x, y), true);
            }
            Seg::Line(x, y) => {
                edge(&mut out, at, (x, y));
                at = (x, y);
            }
            Seg::Curve(x1, y1, x2, y2, x, y) => {
                let (c1, c2, end) = ((x1, y1), (x2, y2), (x, y));
                let long = dist(at, c1) + dist(c1, c2) + dist(c2, end);
                let n = (long / 30.0).ceil().clamp(1.0, 16.0) as usize;
                let mut from = at;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    let p = (
                        a * at.0 + b * c1.0 + c * c2.0 + d * end.0,
                        a * at.1 + b * c1.1 + c * c2.1 + d * end.1,
                    );
                    edge(&mut out, from, p);
                    from = p;
                }
                at = end;
            }
            Seg::Close => {
                edge(&mut out, at, start);
                (at, open) = (start, false);
            }
        }
    }
    if open {
        edge(&mut out, at, start);
    }
    out
}

/// A `w` x `h` mask, row by row, of the pixels whose middles `edges` (in pixels, y down) wind
/// round: true where inked.
pub(crate) fn fill(w: usize, h: usize, edges: &[[f32; 4]]) -> Vec<bool> {
    let mut mask = vec![false; w * h];
    // Where each edge crosses the middle of each row it spans: row, x, and which way it goes.
    let mut cross: Vec<(usize, f32, i32)> = Vec::new();
    for e in edges {
        let (dir, [x0, y0, x1, y1]) = match e[1] < e[3] {
            true => (1, *e),
            false => (-1, [e[2], e[3], e[0], e[1]]),
        };
        if y0 == y1 {
            continue;
        }
        // The rows whose middle, y + 0.5, is in y0..y1.
        let first = (y0 - 0.5).ceil().max(0.0) as usize;
        let last = ((y1 - 0.5).ceil().min(h as f32)).max(0.0) as usize;
        for row in first..last {
            let y = row as f32 + 0.5;
            cross.push((row, x0 + (y - y0) * (x1 - x0) / (y1 - y0), dir));
        }
    }
    cross.sort_by(|a, b| {
        (a.0, a.1)
            .partial_cmp(&(b.0, b.1))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for row in cross.chunk_by(|a, b| a.0 == b.0) {
        let mut winding = 0;
        for pair in row.windows(2) {
            winding += pair[0].2;
            if winding == 0 {
                continue;
            }
            // The pixels whose middle, x + 0.5, is in the span.
            let first = ((pair[0].1 - 0.5).ceil().max(0.0) as usize).min(w);
            let last = ((pair[1].1 - 0.5).ceil().max(0.0) as usize).min(w);
            let y = row[0].0;
            for x in first..last {
                mask[y * w + x] = true;
            }
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FontChoice;

    #[test]
    fn a_square_fills_the_pixels_whose_middles_are_inside() {
        // Clockwise and counter-clockwise alike, from 1.2 to 4.6 across and 0.4 to 2.5 down.
        for square in [
            [
                [1.2, 0.4, 4.6, 0.4],
                [4.6, 0.4, 4.6, 2.5],
                [4.6, 2.5, 1.2, 2.5],
                [1.2, 2.5, 1.2, 0.4],
            ],
            [
                [1.2, 0.4, 1.2, 2.5],
                [1.2, 2.5, 4.6, 2.5],
                [4.6, 2.5, 4.6, 0.4],
                [4.6, 0.4, 1.2, 0.4],
            ],
        ] {
            let mask = fill(6, 3, &square);
            let inked: Vec<(usize, usize)> = (0..18)
                .filter(|&i| mask[i])
                .map(|i| (i % 6, i / 6))
                .collect();
            let row = |y| (1..5).map(move |x| (x, y));
            assert_eq!(inked, row(0).chain(row(1)).collect::<Vec<_>>());
        }
    }

    #[test]
    fn an_o_has_a_hole() {
        let face = Face::liberation(FontChoice::default());
        let o = Edges::of(face, face.glyph_of('o').unwrap());
        let b = o.bounds().unwrap();
        // At 100 pixels an em, the letter's middle unfilled, its left side filled.
        let k = 0.1;
        let edges: Vec<[f32; 4]> = (o.0.iter())
            .map(|e| [e[0] * k, 80.0 - e[1] * k, e[2] * k, 80.0 - e[3] * k])
            .collect();
        let mask = fill(100, 100, &edges);
        let (mx, my) = ((b[0] + b[2]) / 2.0 * k, 80.0 - (b[1] + b[3]) / 2.0 * k);
        assert!(!mask[my as usize * 100 + mx as usize], "the hole");
        let side = (b[0] * k + 2.0) as usize;
        assert!(mask[my as usize * 100 + side], "the side");
        assert!(Edges::of(face, face.glyph_of(' ').unwrap())
            .bounds()
            .is_none());
    }

    /// Foxit's Courier, which a standard Courier is drawn in, is lighter and shorter than
    /// Liberation Mono: an R's ink at 100 pixels an em about two thirds of it. A glyph is
    /// stretched across to the width it is given.
    #[test]
    fn a_standard_glyph_is_the_one_drawn() {
        let mono = FontChoice {
            family: Family::Courier,
            ..Default::default()
        };
        let face = Face::liberation(mono);
        let ink = |e: &Edges| {
            let edges: Vec<[f32; 4]> = (e.0.iter())
                .map(|e| {
                    [
                        e[0] * 0.1 + 10.0,
                        90.0 - e[1] * 0.1,
                        e[2] * 0.1 + 10.0,
                        90.0 - e[3] * 0.1,
                    ]
                })
                .collect();
            fill(100, 120, &edges).iter().filter(|&&v| v).count() as f32
        };
        let drawn = Edges::standard(mono, b'R', 600.0);
        let liberation = Edges::of(face, face.glyph_of('R').unwrap());
        let share = ink(&drawn) / ink(&liberation);
        assert!((0.5..0.8).contains(&share), "{share}");
        let top = |e: &Edges| e.bounds().unwrap()[3];
        assert!(top(&drawn) < 0.9 * top(&liberation));
        let b = drawn.bounds().unwrap();
        let wide = Edges::standard(mono, b'R', 1200.0).bounds().unwrap();
        assert!(((wide[2] - wide[0]) / (b[2] - b[0]) - 2.0).abs() < 0.01);
        assert!(Edges::standard(mono, b' ', 600.0).bounds().is_none());
    }
}
