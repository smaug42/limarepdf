//! How a redaction mark's area looks once the mark is applied (#253): its fill, and text
//! over it, such as a redaction code (an exemption under an access-to-information law) or a
//! word like REDACTED, with the text's font, size and colour, its alignment, and whether it
//! repeats to fill the area.
//!
//! The look is kept in the mark's own entries, which other apps read and write too: `/IC`
//! the fill (none leaves the area clear), `/OverlayText`, `/DA` (the font by its usual name
//! in forms, the size, 0 to fit the text to the area, and the colour), `/Q` and `/Repeat`.
//! An installed family is named in LimarePDF's own record beside them, its standard
//! stand-in in `/DA`.
//!
//! Another app's drawing of the applied look (`/RO`) is never drawn: a drawing can hold
//! anything, even the text being removed. The entries are drawn from instead, and a look set
//! here takes the old drawing away.
//!
//! The text is set by one rule ([`overlay_lines`]): on the page when the marks are applied,
//! in the look the mark shows while the pointer is over it (`/AP /R`), and in the app's.

use crate::annot_write::{pdf_now, set_text};
use crate::annots::rgb;
use crate::doc::{decode_text, encode_text};
use crate::embed::check_writable;
use crate::form_ap::nums;
use crate::form_write::{encode_da, parse_da};
use crate::layout::{Pen, Setter};
use crate::overlay::matrix;
use crate::{Align, Family, FontChoice, Pdf, Result};
use anyhow::bail;
use lopdf::content::Operation;
use lopdf::{dictionary, Dictionary, Object, ObjectId, StringFormat};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// How a marked area looks once the mark is applied.
#[derive(Clone, Debug, PartialEq)]
pub struct RedactLook {
    /// The area's colour; none leaves it clear (another app's mark without `/IC`).
    pub fill: Option<[f32; 3]>,
    /// The text over it, such as a redaction code; empty for none.
    pub text: String,
    pub font: FontChoice,
    /// The text's size in points, when it isn't fitted to the area.
    pub size: f32,
    /// The text is made as large as one line of it fits in the area, whatever its size.
    pub fit: bool,
    pub color: [f32; 3],
    pub align: Align,
    /// Copies of the text, at its size, fill the area line after line.
    pub repeat: bool,
}

impl Default for RedactLook {
    /// Black, with no text; text put on it is white, centred and fitted to the area.
    fn default() -> Self {
        RedactLook {
            fill: Some([0.0; 3]),
            text: String::new(),
            font: FontChoice::default(),
            size: 12.0,
            fit: true,
            color: [1.0; 3],
            align: Align::Centre,
            repeat: false,
        }
    }
}

/// An area to redact ([`Pdf::redact_with`]): its page (zero-based), its box in
/// displayed-page points (y down), and how it looks once applied.
#[derive(Clone, Debug, PartialEq)]
pub struct Redaction {
    pub page: usize,
    pub area: [f32; 4],
    pub look: RedactLook,
}

/// A line of overlay text as it is set ([`Pdf::overlay_layout`]): the text, its size in
/// points, and where its baseline starts.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayLine {
    pub text: String,
    pub size: f32,
    pub x: f32,
    pub y: f32,
}

/// Most characters of overlay text: a code or a few words, not a page. Longer text is
/// refused when set, and another app's cut there when read.
pub const MAX_OVERLAY: usize = 200;
/// The sizes overlay text can be given, in points.
pub const OVERLAY_SIZES: std::ops::RangeInclusive<f32> = 1.0..=144.0;
/// Room kept between an area's edges and its text, in points.
const ROOM: f32 = 1.0;
/// The space from one line of repeated text to the next, as a share of its size.
const LEADING: f32 = 1.2;
/// How far below the middle of its line text's baseline goes, as a share of its size, so
/// capitals and figures look centred (as watermarks are).
const BASELINE: f32 = 0.35;
/// Fitted text smaller than this, in points, isn't drawn: it couldn't be read.
const SMALLEST: f32 = 1.0;
/// Most lines of repeated text in an area, and most characters on one: an area as large
/// as any page, at the smallest size, is filled well within them.
const MAX_LINES: usize = 200;
const MAX_LINE: usize = 2000;
/// The key of LimarePDF's record of the installed family a mark's text is set in.
const KEY: &[u8] = b"Redaction";

/// The names the standard fonts have in forms' resources, as Acrobat names them: by
/// family, then bold and italic at `bold + 2 * italic`. `/DA` names its font so.
const NAMES: [(Family, [&str; 4]); 3] = [
    (Family::Helvetica, ["Helv", "HeBo", "HeOb", "HeBO"]),
    (Family::Times, ["TiRo", "TiBo", "TiIt", "TiBI"]),
    (Family::Courier, ["Cour", "CoBo", "CoOb", "CoBO"]),
];

/// `f`'s name in `/DA`: its standard stand-in's, for an installed family.
fn da_name(f: FontChoice) -> &'static str {
    let s = f.standard();
    let names = NAMES
        .iter()
        .find(|(family, _)| *family == s.family)
        .map_or(NAMES[0].1, |(_, n)| *n);
    names[s.bold as usize + 2 * s.italic as usize]
}

/// The standard font `/DA` names as `name`, when it is one of [`NAMES`].
fn named_font(name: &[u8]) -> Option<FontChoice> {
    NAMES.iter().find_map(|(family, names)| {
        let k = names.iter().position(|n| n.as_bytes() == name)?;
        Some(FontChoice {
            family: *family,
            bold: k & 1 == 1,
            italic: k & 2 == 2,
        })
    })
}

/// `text` as overlay text: on one line, at most [`MAX_OVERLAY`] characters.
fn one_line(text: &str) -> String {
    let flat: String = (text.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_OVERLAY)
        .collect();
    flat.trim().to_string()
}

/// The lines `look`'s text is set in within `area` (x0, y0, x1, y1, y up), `width` giving a
/// text's width at a size: one line, made as large as fits when it is fitted, or as many
/// copies as fill the area when it repeats; centred up and down, aligned across as the look
/// says. None for no text, or no room for it.
pub(crate) fn overlay_lines(
    look: &RedactLook,
    area: [f32; 4],
    width: impl Fn(&str, f32) -> f32,
) -> Vec<OverlayLine> {
    let text = one_line(&look.text);
    let (w, h) = (
        area[2] - area[0] - 2.0 * ROOM,
        area[3] - area[1] - 2.0 * ROOM,
    );
    let unit = width(&text, 1.0);
    if text.is_empty() || !(w > 0.0 && h > 0.0 && unit > 0.0) {
        return Vec::new();
    }
    let (least, most) = (*OVERLAY_SIZES.start(), *OVERLAY_SIZES.end());
    let size = match look.fit {
        true => (w / unit).min(h).min(most),
        false => look.size.clamp(least, most),
    };
    if size.is_nan() || size < SMALLEST {
        return Vec::new();
    }
    let (rows, copies) = match look.repeat {
        false => (1, 1),
        true => {
            let (one, gap) = (unit * size, width(" ", size));
            let fit = ((w + gap) / (one + gap)).floor().max(1.0) as usize;
            let most = MAX_LINE / text.chars().count().max(1);
            let rows = (h / (size * LEADING)).floor().max(1.0) as usize;
            (rows.min(MAX_LINES), fit.clamp(1, most.max(1)))
        }
    };
    let line = vec![text.as_str(); copies].join(" ");
    let x = area[0] + ROOM + (w - width(&line, size)) * look.align.share();
    let (lead, middle) = (size * LEADING, (area[1] + area[3]) / 2.0);
    let top = middle + (rows - 1) as f32 * lead / 2.0;
    (0..rows)
        .map(|i| OverlayLine {
            text: line.clone(),
            size,
            x,
            y: top - i as f32 * lead - size * BASELINE,
        })
        .collect()
}

/// `text` with the characters `setter`'s font and those it falls back to can't write
/// shown as `?`, as a text box shows them.
pub(crate) fn writable(setter: &Setter, text: &str) -> String {
    let missing = setter.missing(text);
    (text.chars())
        .map(|c| if missing.contains(c) { '?' } else { c })
        .collect()
}

/// Content stream text drawing `lines` (as [`overlay_lines`] set them, all one text at one
/// size) clipped to `area`, in colour `color`, as `pen`'s line `line` in its fonts named
/// `names`: `q`, the clip, the colour and the text, `Q`.
pub(crate) fn overlay_content(
    area: [f32; 4],
    color: [f32; 3],
    lines: &[OverlayLine],
    (pen, line, names): (&Pen, usize, &[String]),
) -> String {
    let mut s = format!(
        "q {:.3} {:.3} {:.3} {:.3} re W n {:.3} {:.3} {:.3} rg\n",
        area[0],
        area[1],
        area[2] - area[0],
        area[3] - area[1],
        color[0],
        color[1],
        color[2],
    );
    let font = names.first().map_or("", String::as_str);
    if let Some(first) = lines.first() {
        let shows = pen.content(line, first.size, names);
        for l in lines {
            let (size, x, y) = (l.size, l.x, l.y);
            let _ = writeln!(s, "BT /{font} {size:.2} Tf {x:.3} {y:.3} Td {shows}\nET");
        }
    }
    s.push_str("Q\n");
    s
}

/// The record naming the installed family `f` is set in, for a mark ([`KEY`]); none for a
/// standard font.
fn family_record(f: FontChoice) -> Option<Object> {
    let Family::Installed(n) = f.family else {
        return None;
    };
    let t = crate::typeface(n)?;
    Some(Object::Dictionary(dictionary! {
        "Font" => Object::String(encode_text(&t.name), StringFormat::Literal),
    }))
}

/// Puts `look` in redaction mark `d`'s entries, taking another app's drawing of the applied
/// look (`/RO`) away, as it no longer shows it.
pub(crate) fn write_look(d: &mut Dictionary, look: &RedactLook) {
    match look.fill {
        Some(c) => d.set("IC", nums(&c)),
        None => {
            d.remove(b"IC");
        }
    }
    set_text(d, "OverlayText", &one_line(&look.text));
    let size = if look.fit { 0.0 } else { look.size };
    let colour = Operation::new("rg", look.color.iter().map(|&c| c.into()).collect());
    let da = encode_da(da_name(look.font).as_bytes(), size, Some(&colour));
    d.set("DA", Object::String(da, StringFormat::Literal));
    d.set("Q", look.align.q());
    match look.repeat {
        true => d.set("Repeat", true),
        false => {
            d.remove(b"Repeat");
        }
    }
    d.remove(b"RO");
}

/// Refuses a look that can't be written: overlay text longer than [`MAX_OVERLAY`], or with
/// characters its font and those it falls back to can't write, or a size outside
/// [`OVERLAY_SIZES`].
pub(crate) fn check_look(look: &RedactLook) -> Result<()> {
    if look.text.chars().count() > MAX_OVERLAY {
        bail!("overlay text can be at most {MAX_OVERLAY} characters long");
    }
    if !look.fit && !OVERLAY_SIZES.contains(&look.size) {
        bail!(
            "the overlay text's size must be from {} to {} points",
            OVERLAY_SIZES.start(),
            OVERLAY_SIZES.end()
        );
    }
    check_writable(look.font, &look.text)
}

impl Pdf {
    /// The look of redaction mark `d` (object `id`, when it has one) once applied, read from
    /// its entries, as another app writes them too. Without `/DA`, its text is Helvetica,
    /// fitted to the area, in black; without `/Q`, on the left.
    pub(crate) fn redact_look_of(&self, id: Option<ObjectId>, d: &Dictionary) -> RedactLook {
        let string = |key: &[u8]| {
            let (_, o) = self.doc.dereference(d.get(key).ok()?).ok()?;
            o.as_str().ok().map(<[u8]>::to_vec)
        };
        // Enough of a string for the text's characters, two bytes each and a byte-order mark.
        let text = string(b"OverlayText")
            .map(|s| one_line(&decode_text(&s[..s.len().min(4 * MAX_OVERLAY + 2)])))
            .unwrap_or_default();
        let (name, size, colour) = string(b"DA").map_or((None, 0.0, None), |s| parse_da(&s));
        let colour = (colour.map(|o| {
            let c: Vec<f32> = (o.operands.iter()).filter_map(|x| self.num(x)).collect();
            rgb(&c)
        }))
        .unwrap_or([0.0; 3]);
        let standard = name.as_deref().and_then(named_font).or_else(|| {
            let font = self.dr_font(name.as_deref()?)?;
            let base = self.dict_of(&font)?.get(b"BaseFont").ok()?.as_name().ok()?;
            Some(FontChoice::from_name(&decode_text(base)))
        });
        let standard = standard
            .or_else(|| name.map(|n| FontChoice::from_name(&decode_text(&n))))
            .unwrap_or_default();
        // An installed family, where LimarePDF's record names one this computer has.
        let installed = id
            .and_then(|id| self.piece_data(id, KEY))
            .and_then(|o| self.dict_of(o))
            .and_then(|r| r.get(b"Font").ok()?.as_str().ok())
            .and_then(|n| crate::typefaces::family_named(&decode_text(n)));
        let font = match installed {
            Some(n) => FontChoice {
                family: Family::Installed(n),
                ..standard
            },
            None => standard,
        };
        // A size of 0 fits the text to the area.
        let fit = size.is_nan() || size <= 0.0;
        let size = match fit {
            true => RedactLook::default().size,
            false => size,
        };
        let q = d.get(b"Q").ok().and_then(|o| self.int_value(o));
        RedactLook {
            // An empty `/IC` is none, as `colour` reads it.
            fill: self.colour(d, b"IC").map(|c| rgb(&c)),
            text,
            font,
            size,
            fit,
            color: colour,
            align: Align::of_q(q.unwrap_or(0)),
            repeat: d.get(b"Repeat").and_then(Object::as_bool).unwrap_or(false),
        }
    }

    /// Put `look` in redaction mark `id`: its entries, LimarePDF's record of an installed
    /// family, and its date.
    fn put_redact_look(&mut self, id: ObjectId, look: &RedactLook) -> Result<()> {
        let d = self.doc.get_dictionary_mut(id)?;
        write_look(d, look);
        d.set("M", Object::string_literal(pdf_now()));
        self.set_piece_data(id, KEY, family_record(look.font))?;
        Ok(())
    }

    /// Mark areas of page `page_index` for redaction, as [`Pdf::add_redaction_mark`] does,
    /// looking as `look` says once applied. Refused, with nothing changed, for a look that
    /// can't be written: overlay text longer than [`MAX_OVERLAY`] characters or with
    /// characters no font can write, or a size outside [`OVERLAY_SIZES`].
    pub fn add_redaction_mark_looking(
        &mut self,
        page_index: usize,
        areas: &[[f32; 4]],
        look: &RedactLook,
        author: &str,
    ) -> Result<(u32, u16)> {
        check_look(look)?;
        self.atomically(|p| {
            let id = p.new_redaction_mark(page_index, areas, look, author)?;
            // An installed family is named in LimarePDF's record, which its drawing reads.
            if let Some(r) = family_record(look.font) {
                p.set_piece_data(id, KEY, Some(r))?;
                p.draw_annotations(&[id])?;
            }
            Ok(id)
        })
    }

    /// Give redaction marks `ids` the look `look` once applied, and draw them again, so the
    /// look they show while the pointer is over them is the new one. One change, all or
    /// nothing; refused for anything but a redaction mark, and for a look
    /// [`Pdf::add_redaction_mark_looking`] refuses.
    pub fn set_redaction_look(&mut self, ids: &[(u32, u16)], look: &RedactLook) -> Result<()> {
        check_look(look)?;
        self.atomically(|p| {
            for &id in ids {
                let d = p.doc.get_dictionary(id)?;
                if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Redact") {
                    bail!("only redaction marks have a look once applied");
                }
                p.put_redact_look(id, look)?;
            }
            p.draw_annotations(ids)?;
            Ok(())
        })
    }

    /// How `look`'s text is set in `area` (displayed-page points, y down): its lines, their
    /// baselines in the same points. For the app to show the look as it will be written.
    pub fn overlay_layout(&self, look: &RedactLook, area: [f32; 4]) -> Vec<OverlayLine> {
        let setter = self.setter(look.font, &look.text);
        let text = writable(&setter, &one_line(&look.text));
        let look = RedactLook {
            text,
            ..look.clone()
        };
        // Set y up, so lines go down the area, then turned back.
        let up = [area[0], -area[3], area[2], -area[1]];
        let mut lines = overlay_lines(&look, up, |t, s| setter.width(t, s));
        for l in &mut lines {
            l.y = -l.y;
        }
        lines
    }

    /// Draw the overlay text of `marks` on their pages, above everything, each area's clipped
    /// to it, upright on the page as shown. Characters no font can write show as `?`.
    pub(crate) fn write_overlays(&mut self, marks: &[Redaction]) -> Result<()> {
        let mut by_page: BTreeMap<usize, Vec<&Redaction>> = BTreeMap::new();
        for m in marks.iter().filter(|m| !one_line(&m.look.text).is_empty()) {
            by_page.entry(m.page).or_default().push(m);
        }
        let ids = self.page_ids();
        for (p, list) in by_page {
            let Some(&page) = ids.get(p) else {
                bail!("there is no page {}", p + 1);
            };
            let (v, _, vh) = self.visual_matrix(page);
            let mut stream = format!("q\n{}\n", matrix(v));
            // One pen for each font, all its marks' lines in it.
            let mut fonts: Vec<FontChoice> = Vec::new();
            for m in &list {
                if !fonts.contains(&m.look.font) {
                    fonts.push(m.look.font);
                }
            }
            for f in fonts {
                let mine: Vec<&&Redaction> = list.iter().filter(|m| m.look.font == f).collect();
                let all: String = mine.iter().map(|m| m.look.text.as_str()).collect();
                let setter = self.setter(f, &all);
                // Each area's lines, which are all one text: the pen writes it once.
                let set: Vec<([f32; 4], [f32; 3], Vec<OverlayLine>)> = (mine.iter())
                    .map(|m| {
                        let a = m.area;
                        let (x0, x1) = (a[0].min(a[2]), a[0].max(a[2]));
                        let up = [x0, vh - a[1].max(a[3]), x1, vh - a[1].min(a[3])];
                        let look = RedactLook {
                            text: writable(&setter, &one_line(&m.look.text)),
                            ..m.look.clone()
                        };
                        let lines = overlay_lines(&look, up, |t, s| setter.width(t, s));
                        (up, look.color, lines)
                    })
                    .filter(|(_, _, lines)| !lines.is_empty())
                    .collect();
                let texts: Vec<&str> = (set.iter())
                    .filter_map(|(_, _, lines)| Some(lines.first()?.text.as_str()))
                    .collect();
                if texts.is_empty() {
                    continue;
                }
                let pen = self.pen_with(&setter, &texts)?;
                let names = self.font_names(page, "LimareRf", pen.fonts())?;
                for (k, (area, colour, lines)) in set.iter().enumerate() {
                    let written = overlay_content(*area, *colour, lines, (&pen, k, &names));
                    stream.push_str(&written);
                }
            }
            stream.push_str("Q\n");
            self.add_overlay(page, stream, true)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character 0.5 em wide.
    fn half(t: &str, s: f32) -> f32 {
        t.chars().count() as f32 * s * 0.5
    }

    fn look(text: &str) -> RedactLook {
        RedactLook {
            text: text.into(),
            ..RedactLook::default()
        }
    }

    /// Fitted text is as large as its width or the area's height allows, centred.
    #[test]
    fn fitted_text_fills_the_area_one_way() {
        // 10 characters, 5 em: in 102 x 12, 100 wide after the room, 20 pt by width, 10 by height.
        let l = overlay_lines(&look("ABCDEFGHIJ"), [0.0, 0.0, 102.0, 12.0], half);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].size, 10.0);
        let x = 1.0 + (100.0 - 50.0) / 2.0;
        assert!((l[0].x - x).abs() < 1e-4, "{l:?}");
        assert!((l[0].y - (6.0 - 3.5)).abs() < 1e-4, "{l:?}");
        // In 22 x 102 the width decides: 20 / 5 = 4 pt.
        let l = overlay_lines(&look("ABCDEFGHIJ"), [0.0, 0.0, 22.0, 102.0], half);
        assert_eq!(l[0].size, 4.0);
    }

    /// Repeated text fills the area with copies at its size, line after line.
    #[test]
    fn repeated_text_fills_the_area() {
        let l = RedactLook {
            size: 10.0,
            fit: false,
            repeat: true,
            align: Align::Left,
            ..look("AB")
        };
        // "AB" is 10 wide at 10 pt, a space 5: 3 copies in 40 (10 + 5 + 10 + 5 + 10 = 40).
        let lines = overlay_lines(&l, [0.0, 0.0, 42.0, 38.0], half);
        assert_eq!(lines.len(), 3, "36 high, 12 a line");
        assert!(lines.iter().all(|x| x.text == "AB AB AB" && x.x == 1.0));
        assert!(lines[0].y > lines[1].y && lines[1].y > lines[2].y);
    }

    /// No text, no room or a size too small to read give no lines; long text is cut.
    #[test]
    fn nothing_is_set_without_text_or_room() {
        assert!(overlay_lines(&look("  "), [0.0, 0.0, 100.0, 20.0], half).is_empty());
        assert!(overlay_lines(&look("A"), [0.0, 0.0, 2.0, 20.0], half).is_empty());
        let long = look(&"x".repeat(5000));
        assert!(overlay_lines(&long, [0.0, 0.0, 100.0, 20.0], half).is_empty());
        assert_eq!(one_line(&"x".repeat(5000)).len(), MAX_OVERLAY);
        assert_eq!(one_line(" a\nb "), "a b");
    }

    /// Repeated text in a huge area at the smallest size stays within the limits.
    #[test]
    fn repeating_is_bounded() {
        let l = RedactLook {
            size: 1.0,
            fit: false,
            repeat: true,
            ..look("A")
        };
        let lines = overlay_lines(&l, [0.0, 0.0, 1e6, 1e6], half);
        assert_eq!(lines.len(), MAX_LINES);
        assert!(lines[0].text.chars().count() < 2 * MAX_LINE);
    }

    /// The standard fonts' names in `/DA` read back as the fonts they name.
    #[test]
    fn da_names_read_back() {
        for (family, names) in NAMES {
            for (k, n) in names.iter().enumerate() {
                let f = FontChoice {
                    family,
                    bold: k & 1 == 1,
                    italic: k & 2 == 2,
                };
                assert_eq!(da_name(f), *n);
                assert_eq!(named_font(n.as_bytes()), Some(f));
            }
        }
        assert_eq!(named_font(b"Arial"), None);
    }
}
