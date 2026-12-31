use super::*;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::DrawSettings;
use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::tables::cmap::PlatformId;
use skrifa::raw::types::{Tag, Version16Dot16};
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::fmt::Debug;
use std::time::{Duration, Instant};
use Seg::{Close, Curve, Line, Move};

const SOURCE_SERIF: &[u8] = include_bytes!("../../tests/data/fonts/SourceSerif4-Regular.otf");
const LIBERATION_SANS: &[u8] = include_bytes!("../../assets/fonts/LiberationSans-Regular.ttf");
const SYMBOLIC: &[u8] = include_bytes!("../../tests/data/fonts/LimareSymbolic.ttf");

const METRICS: Metrics = Metrics {
    ascent: 750.0,
    descent: -250.0,
};

/// The step of a 16.16 coordinate.
const STEP: f32 = 1.0 / 65_536.0;

fn glyph(c: char, advance: f32, segs: &[Seg]) -> Glyph {
    Glyph {
        c,
        advance,
        outline: Outline(segs.to_vec()),
    }
}

/// The outline skrifa draws for `gid`, unhinted at `size`, recorded through [`Outline`].
fn skrifa_draws(font: &FontRef, gid: GlyphId, size: Size) -> Outline {
    let mut pen = Outline::default();
    font.outline_glyphs()
        .get(gid)
        .expect("an outline")
        .draw(
            DrawSettings::unhinted(size, LocationRef::default()),
            &mut pen,
        )
        .expect("drawn");
    pen
}

/// The outline `gid`'s charstring draws as read-fonts evaluates it, in 16.16 units
/// (without the rounding to whole units of skrifa's unhinted drawing), and its width.
fn charstring_draws(font: &FontRef, gid: GlyphId) -> (Outline, f32) {
    let data = font.table_data(Tag::new(b"CFF ")).expect("a CFF table");
    let cff = CffFontRef::new(data.as_bytes(), 0, Some(1000)).expect("a CFF font");
    let subfont = cff
        .subfont(cff.subfont_index(gid).unwrap_or(0), &[])
        .expect("a subfont");
    let mut pen = Outline::default();
    let width = cff
        .evaluate_charstring(&subfont, gid, &[], &mut pen)
        .expect("evaluated")
        .expect("a width");
    (pen, width.to_f32())
}

/// `outline` with its coordinates as skrifa draws a CFF outline unhinted and unscaled,
/// in whole units as FreeType does: rounded to 1/64 of a unit, then down.
fn as_skrifa_draws(outline: &Outline) -> Outline {
    let unit = |v: f32| {
        let product = (f64::from(v) * 65_536.0).round() as i64 * 1024;
        (((product + 0x8000 - i64::from(product < 0)) >> 16) >> 10) as f32
    };
    Outline(
        outline
            .0
            .iter()
            .map(|seg| match *seg {
                Move(x, y) => Move(unit(x), unit(y)),
                Line(x, y) => Line(unit(x), unit(y)),
                Curve(a, b, c, d, x, y) => {
                    Curve(unit(a), unit(b), unit(c), unit(d), unit(x), unit(y))
                }
                Close => Close,
            })
            .collect(),
    )
}

/// `outline` as skrifa draws it back: each contour closed, without contours that draw
/// nothing, lines to where the pen already is, or a last line back to the contour's start.
fn normalised(outline: &Outline) -> Vec<Seg> {
    fn end(contour: &mut Vec<Seg>, out: &mut Vec<Seg>, start: (f32, f32)) {
        if contour.last() == Some(&Line(start.0, start.1)) {
            contour.pop();
        }
        if contour.len() > 1 {
            out.append(contour);
            out.push(Close);
        }
        contour.clear();
    }
    let (mut out, mut contour) = (Vec::new(), Vec::new());
    let (mut start, mut at) = ((0.0, 0.0), (0.0, 0.0));
    for &seg in &outline.0 {
        match seg {
            Move(x, y) => {
                end(&mut contour, &mut out, start);
                contour.push(seg);
                (start, at) = ((x, y), (x, y));
            }
            Line(x, y) => {
                if (x, y) != at {
                    contour.push(seg);
                }
                at = (x, y);
            }
            Curve(_, _, _, _, x, y) => {
                contour.push(seg);
                at = (x, y);
            }
            Close => {
                end(&mut contour, &mut out, start);
                at = start;
            }
        }
    }
    end(&mut contour, &mut out, start);
    out
}

/// Asserts `got` draws `want`'s segments, each coordinate within `tolerance`.
fn assert_draws(got: &Outline, want: &Outline, tolerance: f32, what: impl Debug) {
    fn parts(seg: Seg) -> (u8, Vec<f32>) {
        match seg {
            Move(x, y) => (0, vec![x, y]),
            Line(x, y) => (1, vec![x, y]),
            Curve(a, b, c, d, x, y) => (2, vec![a, b, c, d, x, y]),
            Close => (3, Vec::new()),
        }
    }
    let (got, want) = (normalised(got), normalised(want));
    assert_eq!(
        got.len(),
        want.len(),
        "{what:?}: {got:?} drawn for {want:?}"
    );
    for (&g, &w) in got.iter().zip(&want) {
        let ((g_kind, g_coords), (w_kind, w_coords)) = (parts(g), parts(w));
        let near = g_coords
            .iter()
            .zip(&w_coords)
            .all(|(a, b)| (a - b).abs() <= tolerance);
        assert!(g_kind == w_kind && near, "{what:?}: {g:?} drawn for {w:?}");
    }
}

/// The OpenType checksum, summed byte by byte.
fn sum(data: &[u8]) -> u32 {
    data.iter().enumerate().fold(0, |sum: u32, (i, &b)| {
        sum.wrapping_add(u32::from(b) << (24 - 8 * (i % 4)))
    })
}

/// Checks `font`'s table directory (sorted by tag; searchRange, entrySelector and
/// rangeShift), that each table starts 4-byte aligned without overlapping another, is
/// padded with zeros and has its checksum, and the whole file's checksum; returns the tags.
fn check_tables(font: &[u8]) -> Vec<[u8; 4]> {
    let u16_at = |at: usize| usize::from(u16::from_be_bytes([font[at], font[at + 1]]));
    let u32_at = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap());
    assert_eq!(&font[..4], b"OTTO");
    let n = u16_at(4);
    let power = 1 << n.ilog2();
    assert_eq!(u16_at(6), 16 * power, "searchRange");
    assert_eq!(1 << u16_at(8), power, "entrySelector");
    assert_eq!(u16_at(10), 16 * (n - power), "rangeShift");
    let (mut tags, mut spans) = (Vec::new(), Vec::new());
    for record in (12..12 + 16 * n).step_by(16) {
        let tag: [u8; 4] = font[record..record + 4].try_into().unwrap();
        let name = String::from_utf8_lossy(&tag).into_owned();
        let at = u32_at(record + 8) as usize;
        let len = u32_at(record + 12) as usize;
        let end = at + len.next_multiple_of(4);
        assert_eq!(at % 4, 0, "{name} aligned");
        assert!(font[at + len..end].iter().all(|&b| b == 0), "{name} padded");
        let mut table = font[at..end].to_vec();
        if &tag == b"head" {
            table[8..12].fill(0);
        }
        assert_eq!(sum(&table), u32_at(record + 4), "{name} checksum");
        tags.push(tag);
        spans.push((at, end));
    }
    assert!(tags.windows(2).all(|w| w[0] < w[1]), "sorted by tag");
    spans.sort();
    assert_eq!(spans[0].0, 12 + 16 * n);
    assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0), "no overlaps");
    assert_eq!(spans[spans.len() - 1].1, font.len());
    assert_eq!(sum(font), 0xB1B0_AFBA, "checkSumAdjustment");
    tags
}

/// The glyphs for the characters of `program` that `keep` keeps, recorded through
/// [`Outline`] as skrifa draws them at `size` (every glyph of the program is drawn), with
/// their advances at that size rounded.
fn recorded(program: &[u8], size: Size, keep: impl Fn(char) -> bool) -> Vec<Glyph> {
    let font = FontRef::new(program).unwrap();
    let drawn: Vec<Outline> = (0..font.maxp().unwrap().num_glyphs())
        .map(|gid| skrifa_draws(&font, GlyphId::new(gid.into()), size))
        .collect();
    let widths = font.glyph_metrics(size, LocationRef::default());
    font.charmap()
        .mappings()
        .filter_map(|(c, gid)| {
            let c = char::from_u32(c).filter(|&c| keep(c))?;
            Some(Glyph {
                c,
                advance: widths.advance_width(gid)?.round(),
                outline: drawn.get(gid.to_u32() as usize)?.clone(),
            })
        })
        .collect()
}

/// Checks that each of `glyphs` draws back from `font`, made of them, as given and at its
/// advance.
fn assert_draws_back(font: &[u8], glyphs: &[Glyph]) {
    check_tables(font);
    let font = FontRef::new(font).expect("an OpenType font");
    let charmap = font.charmap();
    let advances = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let at_1000 = font.glyph_metrics(Size::new(1000.0), LocationRef::default());
    for g in glyphs {
        let gid = charmap.map(g.c).expect("mapped");
        assert_ne!(gid, GlyphId::NOTDEF);
        assert_eq!(advances.advance_width(gid), Some(g.advance), "{:?}", g.c);
        assert_eq!(at_1000.advance_width(gid), Some(g.advance), "{:?}", g.c);
        let (exact, width) = charstring_draws(&font, gid);
        assert_draws(&exact, &g.outline, STEP, g.c);
        // The charstring's width is the advance too.
        assert_eq!(width, g.advance, "{:?}", g.c);
        let unscaled = skrifa_draws(&font, gid, Size::unscaled());
        assert_draws(&unscaled, &as_skrifa_draws(&g.outline), 0.0, g.c);
    }
}

#[test]
fn each_character_maps_to_a_glyph_drawing_its_outline_at_its_advance() {
    let mut quadratic = Outline::default();
    quadratic.move_to(0.0, 0.0);
    quadratic.quad_to(250.0, 700.0, 500.0, 0.0);
    quadratic.quad_to(250.0, 301.0, 0.0, 0.0);
    quadratic.close();
    let square = [
        Move(100.0, 0.0),
        Line(500.0, 0.0),
        Line(500.0, 400.0),
        Line(100.0, 400.0),
        Close,
    ];
    let arch = [
        Move(50.0, -10.5),
        Curve(50.0, 650.25, 450.0, 650.25, 450.0, -10.5),
        Line(250.0, -200.0),
        Close,
    ];
    let bar = [
        Move(50.0, 300.0),
        Line(950.0, 300.0),
        Line(950.0, 360.0),
        Line(50.0, 360.0),
        Close,
    ];
    let given = [
        glyph('\u{4E00}', 1000.0, &bar),
        glyph('A', 600.0, &square),
        glyph(' ', 250.0, &[]),
        glyph(
            '\u{1D400}',
            700.0,
            &[Move(0.0, 0.0), Line(300.0, 700.0), Line(600.0, 0.0)],
        ),
        Glyph {
            c: 'B',
            advance: 520.0,
            outline: quadratic,
        },
        glyph('C', 500.0, &arch),
        // Given again: the first is kept.
        glyph('A', 999.0, &bar),
    ];
    let bytes = opentype("Limare Preview", &given, METRICS);
    assert_draws_back(&bytes, &given[..6]);
    let font = FontRef::new(&bytes).unwrap();
    let head = font.head().unwrap();
    assert_eq!(
        (head.units_per_em(), head.magic_number()),
        (1000, 0x5F0F_3CF5)
    );
    assert_eq!(head.index_to_loc_format(), 0);
    assert_eq!(
        (head.x_min(), head.y_min(), head.x_max(), head.y_max()),
        (0, -200, 950, 700)
    );
    let maxp = font.maxp().unwrap();
    assert_eq!(
        (maxp.version(), maxp.num_glyphs()),
        (Version16Dot16::VERSION_0_5, 7)
    );
    assert_eq!(font.post().unwrap().version(), Version16Dot16::VERSION_3_0);
    let os2 = font.os2().unwrap();
    assert_eq!(
        (os2.version(), os2.us_weight_class(), os2.fs_type()),
        (4, 400, 0)
    );
    assert_eq!(
        (os2.us_first_char_index(), os2.us_last_char_index()),
        (0x20, 0xFFFF)
    );
    let hhea = font.hhea().unwrap();
    assert_eq!(hhea.number_of_h_metrics(), 7);
    assert_eq!(hhea.advance_width_max().to_u16(), 1000);
    assert_eq!(hhea.x_max_extent().to_i16(), 950);
    let name = |id| {
        font.localized_strings(id)
            .english_or_first()
            .map(|s| s.to_string())
    };
    assert_eq!(
        name(StringId::FAMILY_NAME).as_deref(),
        Some("Limare Preview")
    );
    assert_eq!(name(StringId::FULL_NAME).as_deref(), Some("Limare Preview"));
    assert_eq!(name(StringId::SUBFAMILY_NAME).as_deref(), Some("Regular"));
    assert_eq!(
        name(StringId::POSTSCRIPT_NAME).as_deref(),
        Some("LimarePreview")
    );
    // What egui lays lines out with.
    let metrics = font.metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(
        (
            metrics.units_per_em,
            metrics.ascent,
            metrics.descent,
            metrics.leading
        ),
        (1000, 750.0, -250.0, 0.0)
    );
    let charmap = font.charmap();
    assert_eq!(charmap.map('Z'), None);
    // Glyphs follow their characters' order.
    let gids: Vec<u32> = [' ', 'A', 'B', 'C', '\u{4E00}', '\u{1D400}']
        .map(|c| charmap.map(c).unwrap().to_u32())
        .to_vec();
    assert_eq!(gids, [1, 2, 3, 4, 5, 6]);
    let names = font.glyph_names();
    let named = |gid: u32| names.get(GlyphId::new(gid)).unwrap().as_str().to_owned();
    assert_eq!(
        [named(0), named(2), named(5), named(6)],
        [".notdef", "uni0041", "uni4E00", "u1D400"]
    );
    // The square of whole units is drawn back exactly by skrifa unscaled too.
    let a = charmap.map('A').unwrap();
    assert_eq!(
        normalised(&skrifa_draws(&font, a, Size::unscaled())),
        square
    );
    // An empty glyph's left side bearing is 0, others' their left edge.
    let lsb = |c| font.hmtx().unwrap().side_bearing(charmap.map(c).unwrap());
    assert_eq!(
        [lsb(' '), lsb('A'), lsb('C')],
        [Some(0), Some(100), Some(50)]
    );
}

#[test]
fn a_quadratic_segment_is_recorded_as_the_cubic_that_draws_it() {
    let mut outline = Outline::default();
    outline.move_to(10.0, 20.0);
    outline.quad_to(100.0, 200.0, 190.0, 20.0);
    outline.close();
    // After a close, the pen is back at the contour's start.
    outline.quad_to(-50.0, 80.0, 30.0, 40.0);
    let bezier = |p: &[(f32, f32)], t: f32| {
        let u = 1.0 - t;
        let weights = match p.len() {
            3 => vec![u * u, 2.0 * u * t, t * t],
            _ => vec![u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t],
        };
        p.iter()
            .zip(weights)
            .fold((0.0, 0.0), |(x, y), (q, w)| (x + w * q.0, y + w * q.1))
    };
    let quadratics = [
        [(10.0, 20.0), (100.0, 200.0), (190.0, 20.0)],
        [(10.0, 20.0), (-50.0, 80.0), (30.0, 40.0)],
    ];
    for (seg, quadratic) in [outline.0[1], outline.0[3]].into_iter().zip(quadratics) {
        let Curve(x0, y0, x1, y1, x, y) = seg else {
            panic!("{seg:?} for a quadratic")
        };
        let cubic = [quadratic[0], (x0, y0), (x1, y1), (x, y)];
        for t in [0.0, 0.1, 0.25, 0.5, 0.8, 1.0] {
            let (a, b) = (bezier(&quadratic, t), bezier(&cubic, t));
            assert!(
                (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3,
                "{a:?} {b:?}"
            );
        }
    }
}

#[test]
fn glyphs_recorded_from_cff_and_truetype_programs_draw_back_as_recorded() {
    // Source Serif 4 is CFF with 1000 units per em; Liberation Sans and Limare Symbolic are
    // TrueType, recorded at 1000 ppem for 1/1000 em, their quadratics becoming cubics.
    for (program, size) in [
        (SOURCE_SERIF, Size::unscaled()),
        (LIBERATION_SANS, Size::new(1000.0)),
        (SYMBOLIC, Size::new(1000.0)),
    ] {
        let glyphs = recorded(program, size, |_| true);
        assert!(glyphs.len() > 5);
        assert_draws_back(&opentype("Recorded", &glyphs, METRICS), &glyphs);
    }
}

#[test]
fn tables_are_sorted_aligned_and_checksummed() {
    let latin = recorded(SOURCE_SERIF, Size::unscaled(), |c| c <= 'ÿ');
    for glyphs in [&[][..], &latin[..], &[glyph('\u{1D400}', 500.0, &[])][..]] {
        let tags = check_tables(&opentype("Tables", glyphs, METRICS));
        let want = [
            *b"CFF ", *b"OS/2", *b"cmap", *b"head", *b"hhea", *b"hmtx", *b"maxp", *b"name",
            *b"post",
        ];
        assert_eq!(tags, want);
    }
}

#[test]
fn a_preview_font_takes_little_room() {
    let latin = recorded(SOURCE_SERIF, Size::unscaled(), |c| c <= 'ÿ');
    let all = recorded(SOURCE_SERIF, Size::unscaled(), |_| true);
    for glyphs in [latin, all] {
        let bytes = opentype("Source Serif 4", &glyphs, METRICS).len();
        println!(
            "Source Serif 4: {} characters in {bytes} bytes, {} a character",
            glyphs.len(),
            bytes / glyphs.len()
        );
        assert!(bytes / glyphs.len() < 200, "{bytes} bytes");
    }
}

#[test]
fn a_font_without_glyphs_still_reads() {
    let bytes = opentype("", &[], METRICS);
    check_tables(&bytes);
    let font = FontRef::new(&bytes).unwrap();
    assert_eq!(font.maxp().unwrap().num_glyphs(), 1);
    assert_eq!(font.charmap().map('A'), None);
    assert_eq!(
        font.glyph_names().get(GlyphId::NOTDEF).unwrap().as_str(),
        ".notdef"
    );
    assert!(skrifa_draws(&font, GlyphId::NOTDEF, Size::unscaled())
        .0
        .is_empty());
    let family = font
        .localized_strings(StringId::FAMILY_NAME)
        .english_or_first();
    assert_eq!(family.unwrap().to_string(), "Preview");
    let os2 = font.os2().unwrap();
    assert_eq!(
        (os2.us_first_char_index(), os2.us_last_char_index()),
        (0, 0)
    );
}

#[test]
fn an_empty_glyph_draws_nothing_at_its_advance() {
    let space = [glyph(' ', 250.0, &[Move(10.0, 10.0), Close])];
    let bytes = opentype("Space", &space, METRICS);
    assert_draws_back(&bytes, &space);
    let font = FontRef::new(&bytes).unwrap();
    let gid = font.charmap().map(' ').unwrap();
    assert!(skrifa_draws(&font, gid, Size::unscaled()).0.is_empty());
    let head = font.head().unwrap();
    assert_eq!(
        (head.x_min(), head.y_min(), head.x_max(), head.y_max()),
        (0, 0, 0, 0)
    );
    // A move that draws nothing isn't written: the charstring is its width (250, two
    // bytes) and endchar; .notdef, of width 0, just endchar.
    let data = font.table_data(Tag::new(b"CFF ")).unwrap();
    let cff = CffFontRef::new(data.as_bytes(), 0, Some(1000)).unwrap();
    let charstring = |gid: u32| cff.charstrings().get(gid as usize).unwrap();
    assert_eq!(charstring(gid.to_u32()), [247, 142, ENDCHAR]);
    assert_eq!(charstring(0), [ENDCHAR]);
}

#[test]
fn twenty_thousand_glyphs_take_about_as_long_as_twenty_fonts_of_a_thousand() {
    // Each about as much as a Chinese character: twelve contours of lines and curves.
    let glyphs: Vec<Glyph> = (0..20_000)
        .map(|i| {
            let mut outline = Outline::default();
            for k in 0..12 {
                let (x, y) = (
                    (k % 4) as f32 * 240.0 + 20.0,
                    (k / 4) as f32 * 300.0 - 100.0,
                );
                let s = (i % 97) as f32 * 0.37;
                outline.move_to(x, y);
                outline.line_to(x + 200.0, y + s);
                outline.curve_to(
                    x + 220.0,
                    y + 50.0,
                    x + 220.0,
                    y + 150.0,
                    x + 200.0,
                    y + 200.0,
                );
                outline.line_to(x + 100.5, y + 210.0);
                outline.quad_to(x - 30.0, y + 150.0, x, y + 100.0);
                outline.line_to(x + s, y + 50.0);
                outline.close();
            }
            // Not one after another, and short of the surrogates (U+D800).
            let c = char::from_u32(0x3400 + 2 * i).unwrap();
            Glyph {
                c,
                advance: 1000.0,
                outline,
            }
        })
        .collect();
    // The machine's speed, and how busy it is, change both alike, so the times are compared
    // rather than held to a limit: the 20,000 glyphs in one font, and in twenty fonts of
    // 1,000. Work growing with the count takes about as long either way, work growing with
    // its square twenty times as long. Both take about as long, so a pause while the machine
    // is busy is as likely to land in either (PB-221: a run of 1,000 alone was short enough
    // to miss every pause that the 5,000 couldn't). The quickest of six turns each, which
    // goes first changing every turn, so pauses coming at a steady pace land on both. On a
    // busy machine the one font still costs more than its share, its working set twenty
    // times as large: with ten programs copying memory on six cores, five fonts of 1,000
    // against one of 5,000 measured up to 2.81 times here, and 2.87 on a CI runner (#474),
    // past that test's limit of 2.5. This one measured 1.03 times quiet and 0.97 to 2.18
    // under that load, while a search of the glyphs written so far, made for each glyph,
    // measured 9 times: hence the limit of 5. Ten fonts of 1,000 against one of 10,000 were
    // as steady, but put that search at only 4.2 to 4.5 times.
    let in_parts = || {
        for part in glyphs.chunks(1_000) {
            opentype("Many", part, METRICS);
        }
    };
    let whole = || {
        opentype("Many", &glyphs, METRICS);
    };
    let runs: [&dyn Fn(); 2] = [&in_parts, &whole];
    let mut quickest = [Duration::MAX; 2];
    for turn in 0..6 {
        for i in [turn % 2, 1 - turn % 2] {
            let start = Instant::now();
            runs[i]();
            quickest[i] = quickest[i].min(start.elapsed());
        }
    }
    let [parts, all] = quickest;
    let times = all.as_secs_f64() / parts.as_secs_f64();
    println!(
        "20000 glyphs written as twenty fonts in {parts:?}, as one in {all:?}: {times:.2} times"
    );
    assert!(
        times < 5.0,
        "twenty fonts of 1000 glyphs in {parts:?}, one of 20000 in {all:?}"
    );
    let bytes = opentype("Many", &glyphs, METRICS);
    let font = FontRef::new(&bytes).unwrap();
    assert_eq!(font.maxp().unwrap().num_glyphs(), 20_001);
    let sample: Vec<Glyph> = glyphs.iter().step_by(97).cloned().collect();
    assert_draws_back(&bytes, &sample);
}

#[test]
fn coordinates_that_are_not_numbers_are_left_out_and_huge_ones_kept_within_16_em() {
    let odd = glyph(
        'X',
        f32::NAN,
        &[
            Move(f32::NAN, 0.0),
            Move(0.0, 0.0),
            Line(f32::INFINITY, 5.0),
            Line(1e9, 1e9),
            Curve(0.0, f32::NAN, 1.0, 1.0, 2.0, 2.0),
            Line(-1e30, f32::MIN),
            Close,
        ],
    );
    let metrics = Metrics {
        ascent: f32::NAN,
        descent: f32::INFINITY,
    };
    let bytes = opentype("Odd", &[odd, glyph('Y', f32::INFINITY, &[])], metrics);
    check_tables(&bytes);
    let font = FontRef::new(&bytes).unwrap();
    let charmap = font.charmap();
    let (x, y) = (charmap.map('X').unwrap(), charmap.map('Y').unwrap());
    let advances = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(
        (advances.advance_width(x), advances.advance_width(y)),
        (Some(0.0), Some(0.0))
    );
    let want = [
        Move(0.0, 0.0),
        Line(16_000.0, 16_000.0),
        Line(-16_000.0, -16_000.0),
        Close,
    ];
    assert_eq!(normalised(&skrifa_draws(&font, x, Size::unscaled())), want);
    let metrics = font.metrics(Size::unscaled(), LocationRef::default());
    assert_eq!((metrics.ascent, metrics.descent), (800.0, -200.0));
    let head = font.head().unwrap();
    assert_eq!(
        (head.x_min(), head.y_min(), head.x_max(), head.y_max()),
        (-16_000, -16_000, 16_000, 16_000)
    );
}

#[test]
fn beyond_the_most_characters_the_first_given_are_kept() {
    let chars: Vec<char> = (0x20..)
        .filter_map(char::from_u32)
        .take(MAX_CHARS + 10)
        .collect();
    // Given from the highest down, so the lowest ten are left out.
    let glyphs: Vec<Glyph> = chars.iter().rev().map(|&c| glyph(c, 500.0, &[])).collect();
    let bytes = opentype("Full", &glyphs, METRICS);
    check_tables(&bytes);
    let font = FontRef::new(&bytes).unwrap();
    assert_eq!(
        usize::from(font.maxp().unwrap().num_glyphs()),
        MAX_CHARS + 1
    );
    let charmap = font.charmap();
    assert!(chars[..10].iter().all(|&c| charmap.map(c).is_none()));
    assert!(chars[10..].iter().all(|&c| charmap.map(c).is_some()));
    assert!(charmap.map('\u{FFFF}').is_some());
    let names = font.glyph_names();
    let last = *chars.last().unwrap();
    let named = names.get(charmap.map(last).unwrap()).unwrap();
    assert_eq!(named.as_str(), glyph_name(last));
}

#[test]
fn characters_too_scattered_for_format_4_are_all_mapped_by_format_12() {
    let chars: Vec<char> = (0..20_000)
        .map(|i| char::from_u32(0x100 + 2 * i).unwrap())
        .collect();
    let glyphs: Vec<Glyph> = chars.iter().map(|&c| glyph(c, 500.0, &[])).collect();
    let bytes = opentype("Scattered", &glyphs, METRICS);
    check_tables(&bytes);
    let font = FontRef::new(&bytes).unwrap();
    let cmap = font.cmap().unwrap();
    let records: Vec<(PlatformId, u16)> = cmap
        .encoding_records()
        .iter()
        .map(|r| (r.platform_id(), r.encoding_id()))
        .collect();
    assert_eq!(
        records,
        [
            (PlatformId::Unicode, 3),
            (PlatformId::Unicode, 4),
            (PlatformId::Windows, 1),
            (PlatformId::Windows, 10)
        ]
    );
    let charmap = font.charmap();
    for (i, &c) in chars.iter().enumerate() {
        assert_eq!(charmap.map(c), Some(GlyphId::new(i as u32 + 1)));
        assert_eq!(charmap.map(char::from_u32(u32::from(c) + 1).unwrap()), None);
    }
    // Characters in the BMP alone, in few runs, need only format 4.
    let few = opentype("Few", &glyphs[..100], METRICS);
    let few = FontRef::new(&few).unwrap();
    assert_eq!(few.cmap().unwrap().encoding_records().len(), 2);
    // Format 4's last segment maps U+FFFF to .notdef.
    assert_eq!(few.charmap().map('\u{FFFF}'), None);
}

#[test]
fn postscript_names_keep_ascii_letters_digits_and_hyphens() {
    assert_eq!(
        postscript_name("ABCDEF+Times New Roman,Bold"),
        "ABCDEFTimesNewRomanBold"
    );
    assert_eq!(postscript_name("Source-Serif 4"), "Source-Serif4");
    assert_eq!(postscript_name(""), "Preview");
    assert_eq!(postscript_name("明朝"), "Preview");
    assert_eq!(postscript_name(&"x".repeat(100)), "x".repeat(63));
    // The family keeps the name as given.
    let bytes = opentype("Åsa 明朝", &[], METRICS);
    let font = FontRef::new(&bytes).unwrap();
    let name = |id| {
        font.localized_strings(id)
            .english_or_first()
            .unwrap()
            .to_string()
    };
    assert_eq!(name(StringId::FAMILY_NAME), "Åsa 明朝");
    assert_eq!(name(StringId::POSTSCRIPT_NAME), "sa");
}
