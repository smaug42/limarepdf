//! The faces a scanned page's print is matched against when its recognised text is made
//! editable (`ocr_editable.rs`, #349), besides Liberation's: the families LimarePDF can
//! write, installed or shipped (`typefaces.rs`), cut down to a few a page. Matching a line
//! against a face sets its words in it and compares their ink, which takes too long for
//! hundreds of families; so each face is profiled once, by its ASCII glyphs' advances and
//! boxes, and a page's lines vote for the families whose proportions are nearest their print's
//! ([`misfit`]). Families of one design vote as one ([`apart`]): a font installed under two
//! names, or a standard font's clone, whose print the standard font writes.
//!
//! Chinese, Japanese and Korean print is matched against the families with its language's
//! characters instead ([`cjk_candidates`], #350), a family a design: a few at most are
//! installed.

use crate::installed_fonts::{with_font_file, Language};
use crate::preview_font::{Outline, Seg};
use crate::typefaces::{read_system, typeface, typeface_count};
use crate::{embed::Face, Family, FontChoice};
use rayon::prelude::*;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::DrawSettings;
use skrifa::{FontRef, MetadataProvider, Tag};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use unicode_normalization::UnicodeNormalization;

/// Most families a page's print is matched against besides Liberation's ([`shortlist`]).
const SHORTLIST: usize = 6;

/// Largest font file whose faces print is matched against: a face matched is read whole and
/// kept for the rest of the run (`embed.rs`), and larger files are Chinese, Japanese and
/// Korean fonts, whose Latin letters are another family's as a rule.
const MAX_MATCHED: u64 = 16 << 20;

/// The letters and digits a face needs to be matched, and [`apart`] compares.
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

/// A face's glyphs for ASCII's characters, as [`shortlist`] measures print by: each one's
/// advance and box (x0, y0, x1, y1, round its outline's points), in thousandths of an em, the
/// box NaN for a glyph that draws nothing; `None` where it has none.
#[derive(Clone)]
struct Profile {
    choice: FontChoice,
    /// The family whose votes it takes: its own, or the first profiled of the same design.
    like: Family,
    glyphs: Vec<Option<[f32; 5]>>,
}

/// The faces profiled: Liberation's, then the families LimarePDF can write, in the order
/// they were found.
pub(crate) struct Profiles {
    /// How many families had been found ([`typeface_count`]) when they were profiled.
    families: usize,
    all: Vec<Profile>,
    /// Where in `all` each design's first face is.
    firsts: Vec<usize>,
}

/// The profiles of `standard`'s faces (Liberation's) and of every family LimarePDF can write,
/// installed or shipped: the first call reads the installed fonts' list and profiles them all,
/// on every core, and a later one the families found since ([`crate::add_font_files`]). Not
/// to be called from rayon's threads: it holds a lock while they work.
pub(crate) fn profiles(standard: &[FontChoice]) -> Arc<Profiles> {
    static KEPT: Mutex<Option<Arc<Profiles>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    read_system();
    let count = typeface_count();
    if let Some(k) = kept.as_ref().filter(|k| k.families == count) {
        return Arc::clone(k);
    }
    let (mut faces, mut all, mut firsts, seen) = match kept.as_deref() {
        Some(k) => (Vec::new(), k.all.clone(), k.firsts.clone(), k.families),
        None => (standard.to_vec(), Vec::new(), Vec::new(), 0),
    };
    let small = |f: &crate::FaceFile| f.source.size().is_ok_and(|s| s <= MAX_MATCHED);
    for n in seen..count {
        let Some(t) = typeface(n as u16).filter(|t| t.listed) else {
            continue;
        };
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            if t.face(bold, italic).is_some_and(small) {
                faces.push(FontChoice {
                    family: Family::Installed(n as u16),
                    bold,
                    italic,
                });
            }
        }
    }
    let profiled: Vec<Profile> = (faces.par_iter())
        .filter_map(|&f| {
            let glyphs = match f.family {
                Family::Installed(n) => {
                    let t = typeface(n)?;
                    let file = t.face(f.bold, f.italic)?;
                    let glyphs = with_font_file(&file.source, file.index, |data| {
                        measured(data, file.index, &file.coords)
                    });
                    glyphs.flatten()?
                }
                _ => {
                    let (data, index) = Face::liberation(f).file();
                    measured(data, index, &[])?
                }
            };
            let whole = LETTERS.bytes().all(|c| glyphs[c as usize].is_some());
            (f.is_standard() || whole).then_some(Profile {
                choice: f,
                like: f.family,
                glyphs,
            })
        })
        .collect();
    // Each family's first face stands for it.
    let mut like: HashMap<Family, Family> = HashMap::new();
    for mut p in profiled {
        let family = p.choice.family;
        p.like = *like.entry(family).or_insert_with(|| {
            let same = (firsts.iter()).map(|&j| &all[j]).find(|q: &&Profile| {
                let (advance, edges) = apart(&p, q);
                advance < 10.0 && edges < 10.0 || q.choice.is_standard() && advance < 1.0
            });
            match same {
                Some(q) => q.choice.family,
                None => {
                    firsts.push(all.len());
                    family
                }
            }
        });
        all.push(p);
    }
    let k = Arc::new(Profiles {
        families: count,
        all,
        firsts,
    });
    *kept = Some(Arc::clone(&k));
    k
}

/// The families LimarePDF can write that have Chinese, Japanese or Korean characters
/// ([`cjk_fonts`]).
pub(crate) struct CjkFonts {
    /// How many families had been found ([`typeface_count`]) when they were looked through.
    families: usize,
    found: Vec<CjkFamily>,
}

/// A family with Chinese, Japanese or Korean characters: its number and name, its design and
/// region ([`regional`]), and which of [`Language::ALL`]'s samples its regular face has.
#[derive(Clone)]
struct CjkFamily {
    n: u16,
    name: String,
    design: String,
    region: Option<Language>,
    has: [bool; 4],
}

/// The families LimarePDF can write, installed or shipped, that have a language's sample
/// ([`Language::sample`]): the first call looks through every family, on every core, and a
/// later one through the families found since ([`crate::add_font_files`]). Not to be called
/// from rayon's threads: it holds a lock while they work.
pub(crate) fn cjk_fonts() -> Arc<CjkFonts> {
    static KEPT: Mutex<Option<Arc<CjkFonts>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    read_system();
    let count = typeface_count();
    if let Some(k) = kept.as_ref().filter(|k| k.families == count) {
        return Arc::clone(k);
    }
    let (mut found, seen) = match kept.as_deref() {
        Some(k) => (k.found.clone(), k.families),
        None => (Vec::new(), 0),
    };
    let more: Vec<CjkFamily> = ((seen..count).into_par_iter())
        .filter_map(|n| {
            let t = typeface(n as u16).filter(|t| t.listed)?;
            let (bold, italic) = t.nearest(false, false);
            let file = t.face(bold, italic)?;
            let has = with_font_file(&file.source, file.index, |data| {
                let map = FontRef::from_index(data, file.index).ok()?.charmap();
                Some(Language::ALL.map(|l| map.map(l.sample()).is_some()))
            });
            let has = has.flatten().filter(|has| has.contains(&true))?;
            let (design, region) = regional(&t.name);
            Some(CjkFamily {
                n: n as u16,
                name: t.name.clone(),
                design,
                region,
                has,
            })
        })
        .collect();
    found.extend(more);
    let k = Arc::new(CjkFonts {
        families: count,
        found,
    });
    *kept = Some(Arc::clone(&k));
    k
}

/// A family's name as its design and region: "Noto Sans CJK SC" is Noto Sans CJK's for
/// Simplified Chinese. A name without a region at its end is its own design.
fn regional(name: &str) -> (String, Option<Language>) {
    let region = |word: &str| match word {
        "SC" | "CN" | "GB" => Some(Language::SimplifiedChinese),
        "TC" | "TW" | "HK" | "MO" => Some(Language::TraditionalChinese),
        "JP" | "J" => Some(Language::Japanese),
        "KR" | "K" => Some(Language::Korean),
        _ => None,
    };
    match name.rsplit_once(' ') {
        Some((design, word)) => match region(word) {
            Some(l) => (design.to_string(), Some(l)),
            None => (name.to_string(), None),
        },
        None => (name.to_string(), None),
    }
}

/// The faces of `fonts` print in `language` is matched against, regular and bold: a family
/// a design that has the language's characters, the one its usual families name
/// ([`Language::families`]), else its region's, else the first; designs among the language's
/// usual families first, as they rank there.
pub(crate) fn cjk_candidates(fonts: &CjkFonts, language: Language) -> Vec<FontChoice> {
    let l = (Language::ALL.iter()).position(|&a| a == language);
    let usual: Vec<&str> = (language.families(false).iter())
        .chain(language.families(true))
        .copied()
        .collect();
    let rank = |f: &CjkFamily| {
        (usual.iter())
            .position(|u| u.eq_ignore_ascii_case(&f.name))
            .unwrap_or(usual.len())
    };
    let better = |f: &CjkFamily| (rank(f), f.region != Some(language));
    let mut designs: Vec<(usize, &CjkFamily)> = Vec::new();
    for f in (fonts.found.iter()).filter(|f| l.is_some_and(|l| f.has[l])) {
        match designs.iter_mut().find(|(_, g)| g.design == f.design) {
            Some((r, g)) => {
                *r = (*r).min(rank(f));
                if better(f) < better(g) {
                    *g = f;
                }
            }
            None => designs.push((rank(f), f)),
        }
    }
    designs.sort_by_key(|d| d.0);
    let mut out = Vec::new();
    for (_, f) in designs {
        let Some(t) = typeface(f.n) else {
            continue;
        };
        for bold in [false, true] {
            if t.face(bold, false).is_some() {
                out.push(FontChoice {
                    family: Family::Installed(f.n),
                    bold,
                    italic: false,
                });
            }
        }
    }
    out
}

/// How far apart faces `a` and `b` are: their [`LETTERS`]' advances' difference and their
/// boxes' greatest edge's, each on average, in thousandths of an em.
fn apart(a: &Profile, b: &Profile) -> (f32, f32) {
    let (mut advance, mut edges, mut n) = (0.0, 0.0, 0.0);
    for c in LETTERS.bytes() {
        let (Some(x), Some(y)) = (a.glyphs[c as usize], b.glyphs[c as usize]) else {
            continue;
        };
        advance += (x[0] - y[0]).abs();
        edges += (1..5).map(|i| (x[i] - y[i]).abs()).fold(0.0, f32::max);
        n += 1.0;
    }
    (advance / f32::max(n, 1.0), edges / f32::max(n, 1.0))
}

/// The glyphs of the face at `index` in font file `data`, set at `coords`, for ASCII's
/// characters ([`Profile`]).
fn measured(data: &[u8], index: u32, coords: &[([u8; 4], f32)]) -> Option<Vec<Option<[f32; 5]>>> {
    let font = FontRef::from_index(data, index).ok()?;
    let location = (font.axes()).location(coords.iter().map(|(t, v)| (Tag::new(t), *v)));
    let at = LocationRef::from(&location);
    let metrics = font.glyph_metrics(Size::new(1000.0), at);
    let outlines = font.outline_glyphs();
    let charmap = font.charmap();
    let glyph = |c: u32| -> Option<[f32; 5]> {
        let c = char::from_u32(c).filter(|c| !c.is_control())?;
        let g = charmap.map(c).filter(|g| g.to_u32() != 0)?;
        let advance = metrics.advance_width(g)?;
        let mut pen = Outline::default();
        let settings = DrawSettings::unhinted(Size::new(1000.0), at);
        let drawn = (outlines.get(g)).is_some_and(|o| o.draw(settings, &mut pen).is_ok());
        let b = (drawn.then(|| points_box(&pen))).flatten();
        let b = b.unwrap_or([f32::NAN; 4]);
        Some([advance, b[0], b[1], b[2], b[3]])
    };
    Some((0..128).map(glyph).collect())
}

/// The box round an outline's points, its curves' control points with them.
fn points_box(o: &Outline) -> Option<[f32; 4]> {
    let points = (o.0.iter()).flat_map(|s| match *s {
        Seg::Move(x, y) | Seg::Line(x, y) => vec![(x, y)],
        Seg::Curve(x0, y0, x1, y1, x, y) => vec![(x0, y0), (x1, y1), (x, y)],
        Seg::Close => Vec::new(),
    });
    points.fold(None, |b, (x, y)| {
        Some(match b {
            None => [x, y, x, y],
            Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
        })
    })
}

/// `c` as [`Profile`] measures it: itself, its letter without accents, or the plain quote or
/// hyphen for a typographic one.
fn ascii(c: char) -> Option<usize> {
    let c = match c {
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201C}' | '\u{201D}' => '"',
        '\u{2013}' | '\u{2014}' => '-',
        c if c.is_ascii() => c,
        c => c.nfd().next().filter(char::is_ascii)?,
    };
    Some(c as usize)
}

/// How far the print of `words` (each word's text and its print's box, x0, y0, x1, y1, in
/// pixels, the ends past it) is from face `p`'s proportions: the sizes their print gives,
/// from each word's width and from its height, of words of three letters or more, spread
/// round their middle (the mean of how far each is from it, as a log); `None` without two such
/// words, or when the face lacks a glyph one needs (a character [`ascii`] doesn't measure
/// leaves its word out).
fn misfit(p: &Profile, words: &[(&str, [usize; 4])]) -> Option<f32> {
    let mut logs = Vec::new();
    'words: for &(text, ink) in words {
        if text.chars().count() < 3 {
            continue;
        }
        let (mut pen, mut b) = (0.0, None::<[f32; 4]>);
        for c in text.chars() {
            let Some(c) = ascii(c) else {
                continue 'words;
            };
            let g = p.glyphs[c]?;
            if !g[1].is_nan() {
                let [x0, y0, x1, y1] = [pen + g[1], g[2], pen + g[3], g[4]];
                b = Some(match b {
                    None => [x0, y0, x1, y1],
                    Some(b) => [b[0].min(x0), b[1].min(y0), b[2].max(x1), b[3].max(y1)],
                });
            }
            pen += g[0];
        }
        let Some(b) = b.filter(|b| b[2] > b[0] && b[3] > b[1]) else {
            continue;
        };
        let (w, h) = ((ink[2] - ink[0]) as f32, (ink[3] - ink[1]) as f32);
        logs.push((w / (b[2] - b[0])).ln());
        logs.push((h / (b[3] - b[1])).ln());
    }
    if logs.len() < 4 {
        return None;
    }
    let m = crate::ocr_editable::median(logs.clone());
    Some(logs.iter().map(|l| (l - m).abs()).sum::<f32>() / logs.len() as f32)
}

/// The faces besides Liberation's a page's print is matched against, from its lines' words
/// (each line's, as [`misfit`] takes them): the families nearest it in proportion, each line
/// voting for its three nearest, Liberation's among them, by how many words it has; at most
/// [`SHORTLIST`] families, each with all its faces.
pub(crate) fn shortlist(profiles: &Profiles, lines: &[Vec<(&str, [usize; 4])>]) -> Vec<FontChoice> {
    let all = &profiles.all;
    let mut votes: HashMap<Family, f32> = HashMap::new();
    for words in lines {
        let mut ranked: Vec<(f32, Family)> = (all.iter())
            .filter_map(|p| Some((misfit(p, words)?, p.like)))
            .collect();
        ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut nearest: Vec<Family> = Vec::new();
        for (_, family) in ranked {
            if !nearest.contains(&family) {
                nearest.push(family);
            }
            if nearest.len() == 3 {
                break;
            }
        }
        for (k, family) in nearest.into_iter().enumerate() {
            *votes.entry(family).or_default() += (3 - k) as f32 * words.len() as f32;
        }
    }
    let mut families: Vec<(f32, u16)> = (votes.into_iter())
        .filter_map(|(family, v)| match family {
            Family::Installed(n) => Some((v, n)),
            _ => None,
        })
        .collect();
    families.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    families.truncate(SHORTLIST);
    (families.into_iter())
        .flat_map(|(_, n)| {
            (all.iter())
                .filter(move |p| p.choice.family == Family::Installed(n))
                .map(|p| p.choice)
        })
        .collect()
}
