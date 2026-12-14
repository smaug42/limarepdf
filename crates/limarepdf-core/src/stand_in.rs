//! What LimarePDF's pages draw a font in that the PDF names but doesn't hold (ENH-25), so
//! that text typed in such a font shows in the face it will have once kept.
//!
//! The renderer is hayro 0.10's, and this follows its choice (`standard_font.rs`, `type1.rs`,
//! `true_type.rs`, `cid.rs` and `lib.rs` in its hayro-font crate). A font is drawn in the
//! standard font it is by name; else in one of the family a word in its name gives
//! ("helvetica", then "arial" or "sans", "courier", "mono", "times", "serif", in that order).
//! Its style comes from its descriptor and its name, in any case: bold where the weight is
//! 700 or more or the name says "bold", "demi", "black" or "heavy", italic where the italic
//! angle isn't 0 or the name says "italic" or "oblique". A simple font without such a word
//! is drawn in Times where its descriptor's flags say serif, else Helvetica, in that style,
//! italic where the flags say so too (its fixed-pitch flag isn't read). A CID font without
//! such a word goes to an installed font (`render.rs`, [`InstalledFonts::find`]), else to
//! the standard font by the same rule, its descendant font's descriptor read; so does a
//! Chinese, Japanese or Korean one whose name has only a word for a kind of face ("sans",
//! "mono", "serif", "dingbats"), which their names often have.

use crate::fonts::{Family, FontChoice};
use crate::installed_fonts::{Found, InstalledFonts};
use hayro::hayro_interpret::font::FallbackFontQuery;
use hayro::hayro_interpret::hayro_cmap::{CharacterCollection, CidFamily};
use lopdf::{Dictionary, Document, Object};
use std::sync::Arc;

/// What a font the PDF doesn't hold is drawn in ([`crate::LineFont::stand_in`]).
#[derive(Clone, Debug, PartialEq)]
pub enum StandIn {
    /// One of the standard fonts in Helvetica, Times or Courier (drawn in its Liberation
    /// face while typing).
    Standard(FontChoice),
    /// A CID font: the installed font found for it, else the standard font.
    Installed(InstalledQuery, FontChoice),
}

/// A question for an installed font, as the renderer asks it for a CID font it doesn't hold.
#[derive(Clone, Debug)]
pub struct InstalledQuery(Arc<FallbackFontQuery>);

impl InstalledQuery {
    /// What tells this question from another: the names and collection it asks for.
    pub fn key(&self) -> String {
        let q = &self.0;
        let collection = q.character_collection.as_ref().map(|c| &c.family);
        format!(
            "{:?} {:?} {:?} {} {}",
            q.post_script_name, q.font_name, collection, q.is_bold, q.is_italic
        )
    }

    /// The installed font in `fonts` that answers it, as the renderer finds it: a stand-in
    /// too.
    pub fn find(&self, fonts: &InstalledFonts) -> Option<Found> {
        fonts.find(&self.0)
    }
}

impl PartialEq for InstalledQuery {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

/// What the font `dict` is drawn in when the PDF doesn't hold its program; `None` when it
/// does, when it is a Type 3 font, and when it is drawn in Symbol or ZapfDingbats.
pub(crate) fn stand_in(doc: &Document, dict: &Dictionary) -> Option<StandIn> {
    let empty = Dictionary::new();
    match name(doc, dict, b"Subtype")? {
        b"Type1" | b"MMType1" | b"TrueType" | b"OpenType" => {
            let desc = sub_dict(doc, dict, b"FontDescriptor").unwrap_or(&empty);
            if embedded(doc, desc) {
                return None;
            }
            match by_name(doc, dict, desc, false) {
                Some(named) => named.map(StandIn::Standard),
                None => Some(StandIn::Standard(by_flags(&query(doc, dict, desc)))),
            }
        }
        b"Type0" => {
            let first = (dict.get(b"DescendantFonts").ok())
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_array().ok())
                .and_then(|a| a.first())
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_dict().ok())?;
            let desc = sub_dict(doc, first, b"FontDescriptor").unwrap_or(&empty);
            if embedded(doc, desc) {
                return None;
            }
            let collection = collection(doc, dict, first);
            let cjk = collection.as_ref().is_some_and(|c| {
                matches!(
                    c.family,
                    CidFamily::AdobeJapan1
                        | CidFamily::AdobeGB1
                        | CidFamily::AdobeCNS1
                        | CidFamily::AdobeKorea1
                )
            });
            if let Some(named) = by_name(doc, dict, desc, cjk) {
                return named.map(StandIn::Standard);
            }
            let mut q = query(doc, dict, desc);
            q.character_collection = collection;
            let standard = by_flags(&q);
            Some(StandIn::Installed(InstalledQuery(Arc::new(q)), standard))
        }
        _ => None,
    }
}

/// The font's program is in the PDF, where the renderer reads one.
fn embedded(doc: &Document, desc: &Dictionary) -> bool {
    [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"]
        .iter()
        .any(|k| {
            let o = desc.get(k).ok().and_then(|o| doc.dereference(o).ok());
            o.is_some_and(|(_, o)| o.as_stream().is_ok())
        })
}

/// The standard font a font is drawn in by its name: the one it is, else one of the family
/// a word in it gives, but for a Chinese, Japanese or Korean font (`cjk`) not by a word for
/// a kind of face alone. `Some(None)` for Symbol and ZapfDingbats, which the bundled faces
/// don't draw.
fn by_name(
    doc: &Document,
    dict: &Dictionary,
    desc: &Dictionary,
    cjk: bool,
) -> Option<Option<FontChoice>> {
    let base = name(doc, dict, b"BaseFont")?;
    let name = without_subset(std::str::from_utf8(base).ok()?);
    let choice = |family, bold, italic| {
        Some(Some(FontChoice {
            family,
            bold,
            italic,
        }))
    };
    use Family::{Courier, Helvetica, Times};
    match name {
        "Helvetica" => return choice(Helvetica, false, false),
        "Helvetica-Bold" => return choice(Helvetica, true, false),
        "Helvetica-Oblique" => return choice(Helvetica, false, true),
        "Helvetica-BoldOblique" => return choice(Helvetica, true, true),
        "Courier" => return choice(Courier, false, false),
        "Courier-Bold" => return choice(Courier, true, false),
        "Courier-Oblique" => return choice(Courier, false, true),
        "Courier-BoldOblique" => return choice(Courier, true, true),
        "Times-Roman" => return choice(Times, false, false),
        "Times-Bold" => return choice(Times, true, false),
        "Times-Italic" => return choice(Times, false, true),
        "Times-BoldItalic" => return choice(Times, true, true),
        "Symbol" | "ZapfDingbats" => return Some(None),
        _ => {}
    }
    let lower = name.to_ascii_lowercase();
    let has = |word: &str| lower.contains(word);
    // The family, and whether only a word for a kind of face gives it.
    let (family, kind_only) = if has("helvetica") || has("arial") {
        (Some(Helvetica), false)
    } else if has("sans") {
        (Some(Helvetica), true)
    } else if has("courier") {
        (Some(Courier), false)
    } else if has("mono") {
        (Some(Courier), true)
    } else if has("times") {
        (Some(Times), false)
    } else if has("serif") {
        (Some(Times), true)
    } else if has("dingbats") {
        (None, true)
    } else {
        return None;
    };
    if cjk && kind_only {
        return None;
    }
    let Some(family) = family else {
        return Some(None);
    };
    let (bold, italic) = style(doc, name, desc);
    choice(family, bold, italic)
}

/// Whether a font named `name` with the descriptor `desc` is bold and italic, as the
/// renderer reads its name and descriptor: by its weight or a word in the name, in any case.
fn style(doc: &Document, name: &str, desc: &Dictionary) -> (bool, bool) {
    let lower = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let weight = whole(number(doc, desc, b"FontWeight"));
    let bold = weight.is_some_and(|w| w >= 700) || has(&["bold", "demi", "black", "heavy"]);
    let angle = number(doc, desc, b"ItalicAngle");
    let italic = angle.is_some_and(|a| a != 0.0) || has(&["italic", "oblique"]);
    (bold, italic)
}

/// The standard font a font without a family word in its name is drawn in: by the serif
/// flag, bold and italic as the question has them.
fn by_flags(q: &FallbackFontQuery) -> FontChoice {
    FontChoice {
        family: if q.is_serif {
            Family::Times
        } else {
            Family::Helvetica
        },
        bold: q.is_bold,
        italic: q.is_italic,
    }
}

/// The renderer's question about the font `dict` with the descriptor `desc` (a CID font's
/// is its descendant's), read as it reads it: the names without a subset's tag, the family,
/// weight and flags from the descriptor, bold and italic by [`style`], italic by the flags
/// too.
fn query(doc: &Document, dict: &Dictionary, desc: &Dictionary) -> FallbackFontQuery {
    let text = |d: &Dictionary, key: &[u8]| {
        let n = name(doc, d, key)?;
        Some(without_subset(std::str::from_utf8(n).ok()?).to_string())
    };
    let post_script_name = text(dict, b"BaseFont");
    let (bold, italic) = style(doc, post_script_name.as_deref().unwrap_or(""), desc);
    let flags = whole(number(doc, desc, b"Flags")).unwrap_or(0);
    FallbackFontQuery {
        font_name: text(desc, b"FontName"),
        font_family: name(doc, desc, b"FontFamily")
            .and_then(|n| std::str::from_utf8(n).ok())
            .map(str::to_string),
        font_weight: whole(number(doc, desc, b"FontWeight")).unwrap_or(400),
        is_serif: flags & (1 << 1) != 0,
        is_italic: italic || flags & (1 << 6) != 0,
        is_bold: bold,
        is_small_cap: flags & (1 << 17) != 0,
        post_script_name,
        ..Default::default()
    }
}

/// A CID font's character collection, as the renderer reads it: its CMap's, unless that is
/// Identity, else its descendant's `/CIDSystemInfo`.
fn collection(
    doc: &Document,
    dict: &Dictionary,
    first: &Dictionary,
) -> Option<CharacterCollection> {
    let cmap = name(doc, dict, b"Encoding").and_then(crate::fonts::predefined_collection);
    let cmap = cmap.filter(|c| c.family != CidFamily::AdobeIdentity);
    cmap.or_else(|| {
        let (_, info) = doc.dereference(first.get(b"CIDSystemInfo").ok()?).ok()?;
        let info = info.as_dict().ok()?;
        let s = |k: &[u8]| {
            let (_, o) = doc.dereference(info.get(k).ok()?).ok()?;
            o.as_str().ok().map(<[u8]>::to_vec)
        };
        let supplement = (info.get(b"Supplement").ok())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_i64().ok())
            .unwrap_or(0);
        Some(CharacterCollection {
            family: CidFamily::from_registry_ordering(&s(b"Registry")?, &s(b"Ordering")?),
            supplement: supplement as i32,
        })
    })
}

/// A font's name without a subset's tag ("ABCDEF+Arial" is "Arial").
fn without_subset(name: &str) -> &str {
    match name.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 => rest,
        _ => name,
    }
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

/// A number read as the renderer reads a whole one it wants: cut to its whole part, and
/// none when that is below zero.
fn whole(n: Option<f32>) -> Option<u32> {
    n.map(f32::trunc).filter(|n| *n >= 0.0).map(|n| n as u32)
}
