//! Resizing pages to a paper size (#248): each page made the size of a sheet of paper, its
//! content scaled to fit the paper inside its margins, keeping its proportions, or kept at its
//! size, and centred, as printing places a page on its sheet ([`sheets::place`], the one rule
//! for both). The page's turn stays, and the paper is turned as asked (as each page is, or
//! upright or sideways for all), never the content.
//!
//! What showed of the page (its crop box within its media box) becomes the content placed:
//! the page's new media box is the paper's, from the origin, with no crop box; its content is
//! drawn through one `cm` that takes it where the paper puts it, inside a `q`/`Q` of its own
//! (content closing more than it opens is written again without what closes nothing, so it
//! can't close that too). Where something drawn reaches past what showed and the paper has
//! room round the content, the content is clipped to what showed, so the room shows nothing
//! that was hidden; otherwise there is no clip, and what is drawn in the room later shows.
//!
//! Everything in the page's own space moves with the content: its comments, links, popups and
//! form fields' boxes, by the mapping that moves an annotation ([`Pdf::mapped_places`]), their
//! line widths, inner margins and text sizes scaled with it, so that a drawing made again
//! matches the one that scaled with its box (which isn't made again); destinations to the page
//! (bookmarks, links, named destinations, the opening view and actions); its trim, bleed and
//! art boxes; and LimarePDF's own data, the paragraphs' frames and formats, the guides and
//! a turned shape's record. Its thumbnail, a picture of it as it was, goes. All or nothing.

use crate::annot_ap;
use crate::edit::encoded;
use crate::form_ap::nums;
use crate::matrix::{self as mx, M};
use crate::overlay::visual_of;
use crate::paper::Paper;
use crate::sheets::{self, Orientation, PageSetup, PerSheet, Scale};
use crate::{Pdf, Result};
use anyhow::{anyhow, bail, ensure};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Object, ObjectId, Stream, StringFormat};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The smallest and the largest a paper's side can be, in points: the PDF standard's limits
/// for a page.
pub const PAPER_SIDES: std::ops::RangeInclusive<f32> = 3.0..=14400.0;

/// How much of a point something drawn may reach past what showed of a page before the
/// content is clipped to it when the page is resized: drawing is placed to within it.
const PAST: f32 = 0.5;

/// Which way round the paper goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaperWay {
    /// The way each page is shown: sideways for a page wider than it is tall.
    #[default]
    AsEachPage,
    Portrait,
    Landscape,
}

/// What becomes of a page's content on its new paper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContentFit {
    /// Scaled to fit inside the margins, keeping its proportions, and centred.
    #[default]
    ScaleToFit,
    /// At its size, centred; what passes the paper's edges doesn't show.
    KeepSize,
}

/// A resize of pages ([`Pdf::resize_pages`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    /// The paper's width and height in points, either way round: [`Resize::way`] turns it.
    pub paper: (f32, f32),
    pub way: PaperWay,
    pub fit: ContentFit,
    /// How far from the paper's edges the content keeps, in points: top, right, bottom and
    /// left, on the paper turned as [`Resize::way`] says.
    pub margins: [f32; 4],
}

/// What [`Pdf::resize_pages`] did, by page (0-based, in order).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resized {
    /// The pages changed: all asked for but those already the paper's size, their content
    /// where it would go.
    pub resized: Vec<usize>,
    /// The pages whose content passes the paper's edges, so that some of it no longer shows
    /// (it stays in the file).
    pub cut: Vec<usize>,
}

impl Resize {
    /// The paper's width and height for a page `size` points as shown, turned as asked.
    fn paper_for(&self, (w, h): (f32, f32)) -> (f32, f32) {
        let (a, b) = self.paper;
        let (short, long) = (a.min(b), a.max(b));
        let sideways = match self.way {
            PaperWay::AsEachPage => w > h,
            PaperWay::Portrait => false,
            PaperWay::Landscape => true,
        };
        if sideways {
            (long, short)
        } else {
            (short, long)
        }
    }
}

impl Pdf {
    /// Make the pages at `pages` (0-based) the paper `r` says, their content placed on it as
    /// it says (see the module's notes). Returns the pages changed and those whose content
    /// passes the paper's edges. A page already the paper's size, its content where it would
    /// go, is left as it is. Refused, with nothing changed, for a paper outside
    /// [`PAPER_SIDES`], margins that leave no room, or when a page can't be read.
    pub fn resize_pages(&mut self, pages: &[usize], r: &Resize) -> Result<Resized> {
        self.check_indices(pages)?;
        let sides = [r.paper.0, r.paper.1];
        ensure!(
            sides.iter().all(|s| PAPER_SIDES.contains(s)),
            "a paper's sides are from {} to {} points",
            PAPER_SIDES.start(),
            PAPER_SIDES.end()
        );
        ensure!(
            r.margins.iter().all(|m| m.is_finite() && *m >= 0.0),
            "margins can't be less than nothing"
        );
        let pages: BTreeSet<usize> = pages.iter().copied().collect();
        self.atomically(|p| {
            p.own_direct_annots()?;
            p.flatten()?;
            let ids = p.page_ids();
            let mut moved = HashMap::new();
            let mut done = Resized::default();
            // Each annotation moves once, also where pages share a list of them.
            let mut annots = HashSet::new();
            for &i in &pages {
                let (m, passes) = p.resize_page(ids[i], i, r, &mut annots)?;
                if let Some(m) = m {
                    moved.insert(ids[i], m);
                    done.resized.push(i);
                }
                if passes {
                    done.cut.push(i);
                }
            }
            p.move_destinations(&moved);
            Ok(done)
        })
    }

    /// [`Pdf::resize_pages`] for page `page`, the `index`th: the move its content made in its
    /// own space (none when it is left as it is), and whether the content passes the paper's
    /// edges.
    fn resize_page(
        &mut self,
        page: ObjectId,
        index: usize,
        r: &Resize,
        done: &mut HashSet<ObjectId>,
    ) -> Result<(Option<M>, bool)> {
        let shown = self.page_box(page);
        let media = self.media_box(page);
        let (v_old, w, h) = self.visual_matrix(page);
        let (pw, ph) = r.paper_for((w, h));
        let [top, right, bottom, left] = r.margins;
        if pw - left - right < 1.0 || ph - top - bottom < 1.0 {
            bail!("the margins leave no room on the paper");
        }
        let setup = PageSetup {
            paper: Paper {
                id: String::new(),
                label: String::new(),
                size: (pw, ph),
                margins: Some(r.margins),
            },
            orientation: if pw > ph {
                Orientation::Landscape
            } else {
                Orientation::Portrait
            },
            scale: match r.fit {
                ContentFit::ScaleToFit => Scale::Fit,
                ContentFit::KeepSize => Scale::ActualSize,
            },
            per_sheet: PerSheet::default(),
            booklet: None,
        };
        let placed = sheets::place((w, h), &setup);
        debug_assert_eq!(placed.turns, 0, "the paper is turned, never the content");
        let s = placed.scale;
        let [x0, y0, x1, y1] = placed.rect;
        // The page's own space has its new paper from the origin, turned as it was.
        let quarter = matches!(self.page_rotation(page), 90 | 270);
        let (ow, oh) = if quarter { (ph, pw) } else { (pw, ph) };
        let paper = [0.0, 0.0, ow, oh];
        let (v_new, _, _) = visual_of(paper, self.page_rotation(page));
        let to_vis = mx::inv(v_old).ok_or_else(|| anyhow!("page {} has no size", index + 1))?;
        let m = round(mx::mul(mx::mul(to_vis, [s, 0.0, 0.0, s, x0, y0]), v_new));
        let still = (m[0] - 1.0).abs() < 1e-6 && m[4].abs() < 1e-3 && m[5].abs() < 1e-3;
        if still && media == paper && shown == paper {
            return Ok((None, false));
        }
        // Room on the paper round the content, where what was hidden would show.
        let room = x0 > 0.01 || y0 > 0.01 || x1 < pw - 0.01 || y1 < ph - 0.01;
        let clip = (room && self.drawn_past(page, shown)).then_some(shown);
        self.place_content(page, m, clip, index)?;
        let d = self.doc.get_dictionary_mut(page)?;
        d.set("MediaBox", nums(&paper));
        for key in [&b"CropBox"[..], b"Thumb"] {
            d.remove(key);
        }
        for key in [&b"TrimBox"[..], b"BleedBox", b"ArtBox"] {
            let boxed = self.doc.get_dictionary(page)?.get(key).ok().cloned();
            let Some(b) = boxed.and_then(|o| self.rect(&o)) else {
                continue;
            };
            let [a, b, c, e] = mx::transform_rect(m, b);
            let kept = [a.max(0.0), b.max(0.0), c.min(ow), e.min(oh)];
            let d = self.doc.get_dictionary_mut(page)?;
            if kept[2] - kept[0] > 0.01 && kept[3] - kept[1] > 0.01 {
                d.set(key.to_vec(), nums(&kept));
            } else {
                d.remove(key);
            }
        }
        self.move_annotations(page, m, done)?;
        // The frames are on the page as shown, y down from its top.
        self.scale_frames(page, s, (x0, ph - y1))?;
        self.scale_guides(page, m)?;
        Ok((Some(m), placed.cut))
    }

    /// Whether anything page `page` draws reaches past `shown` (its own space), so that it
    /// would show in room round it; also when its content can't be read for it.
    fn drawn_past(&self, page: ObjectId, shown: [f32; 4]) -> bool {
        let Ok(parsed) = self.parse_page_of(page) else {
            return true;
        };
        (parsed.objs.iter()).any(|o| {
            let b = o.bbox;
            b[0] < shown[0] - PAST
                || b[1] < shown[1] - PAST
                || b[2] > shown[2] + PAST
                || b[3] > shown[3] + PAST
        })
    }

    /// Draw page `page`'s content through `m`, clipped to `clip` (in its space as it was)
    /// when given, inside a `q`/`Q` of its own that it can't close: content closing more
    /// than it opens is written again without what closes nothing (as LimarePDF reads it),
    /// and what it leaves open is closed after it.
    fn place_content(
        &mut self,
        page: ObjectId,
        m: M,
        clip: Option<[f32; 4]>,
        index: usize,
    ) -> Result<()> {
        let unread = |e: String| anyhow!("page {} can't be read: {e}", index + 1);
        let data = self
            .doc
            .get_page_content_with_limit(page, crate::MAX_CONTENT)?;
        let (plain, inline) = crate::inline::extract(&data).map_err(unread)?;
        let ops = (Content::decode(&plain).map_err(|e| unread(e.to_string()))?).operations;
        let (open, extra) = depths(&ops);
        if extra > 0 {
            let mut depth = 0usize;
            let kept: Vec<Operation> = (ops.into_iter())
                .filter(|o| match o.operator.as_str() {
                    "q" => {
                        depth += 1;
                        true
                    }
                    "Q" if depth == 0 => false,
                    "Q" => {
                        depth -= 1;
                        true
                    }
                    _ => true,
                })
                .collect();
            let bytes = encoded(kept, 0, &inline)?;
            self.commit_encoded(page, bytes)?;
        }
        let mut head = format!(
            "q\n{:.6} {:.6} {:.6} {:.6} {:.3} {:.3} cm\n",
            m[0], m[1], m[2], m[3], m[4], m[5]
        );
        if let Some([a, b, c, d]) = clip {
            head += &format!("{a:.3} {b:.3} {:.3} {:.3} re W n\n", c - a, d - b);
        }
        let tail = format!("\n{}", "Q\n".repeat(open + 1));
        let mut stream = |bytes: String| -> Object {
            let s = Stream::new(Dictionary::new(), bytes.into_bytes());
            self.doc.add_object(s).into()
        };
        let (head, tail) = (stream(head), stream(tail));
        let mut contents = vec![head];
        contents.extend(self.page_content_refs(page));
        contents.push(tail);
        self.doc.get_dictionary_mut(page)?.set("Contents", contents);
        Ok(())
    }

    /// Page `page`'s annotations moved by `m` (a scale and a shift in its own space), but
    /// those `done` already: their places as moving one maps them ([`Pdf::mapped_places`]),
    /// their line widths, inner margins (`/RD`), leader lines and text sizes scaled, a turned
    /// shape's record with them. Their drawings, scaled with their boxes, aren't made again.
    fn move_annotations(
        &mut self,
        page: ObjectId,
        m: M,
        done: &mut HashSet<ObjectId>,
    ) -> Result<()> {
        let s = m[0];
        for (_, id) in self.listed_annots(&[page]) {
            if !done.insert(id) {
                continue;
            }
            let d = self.doc.get_dictionary(id)?;
            let Some(rect) = d.get(b"Rect").ok().and_then(|o| self.rect(o)) else {
                continue;
            };
            let shape = self.recorded(d, &mut annot_ap::work())?;
            let mut changed = self.mapped_places(d, m, mx::transform_rect(m, rect), false)?;
            if (s - 1.0).abs() > 1e-6 {
                changed.extend(self.scaled_sizes(d, s));
            }
            let d = self.doc.get_dictionary_mut(id)?;
            for (k, v) in changed {
                d.set(k, v);
            }
            if let Some(o) = shape {
                self.scale_shape(id, o, m)?;
            }
        }
        Ok(())
    }

    /// The entries of annotation `d` that give lengths on the page, `s` times as large: its
    /// border's width (`/BS /W`, `/Border`), its inner margins (`/RD`), a line's leader lines
    /// (`/LL`, `/LLE`, `/LLO`) and the text size its `/DA` sets (one of 0, fitted to its box,
    /// stays). Those held in objects of their own, maybe shared, are left.
    fn scaled_sizes(&self, d: &Dictionary, s: f32) -> Vec<(&'static [u8], Object)> {
        let mut out: Vec<(&'static [u8], Object)> = Vec::new();
        if let Ok(Object::Dictionary(bs)) = d.get(b"BS") {
            if let Some(w) = bs.get(b"W").ok().and_then(|o| self.num(o)) {
                let mut bs = bs.clone();
                bs.set("W", nums(&[w * s])[0].clone());
                out.push((b"BS", Object::Dictionary(bs)));
            }
        }
        if let Ok(Object::Array(b)) = d.get(b"Border") {
            let mut b = b.clone();
            for v in b.iter_mut().take(3) {
                if let Some(n) = self.num(v) {
                    *v = nums(&[n * s])[0].clone();
                }
            }
            out.push((b"Border", Object::Array(b)));
        }
        if let Some(&[l, b, r, t]) = self.numbers(d.get(b"RD").ok()).as_deref() {
            out.push((b"RD", nums(&[l * s, b * s, r * s, t * s]).into()));
        }
        for key in [&b"LL"[..], b"LLE", b"LLO"] {
            if let Some(v) = d.get(key).ok().and_then(|o| self.num(o)) {
                out.push((key, nums(&[v * s])[0].clone()));
            }
        }
        if let Ok(Object::String(da, _)) = d.get(b"DA") {
            if let Some(da) = scaled_da(da, s) {
                out.push((b"DA", Object::String(da, StringFormat::Literal)));
            }
        }
        out
    }

    /// The destinations to the pages `moved` gives (bookmarks, links, named destinations, the
    /// opening view, actions: wherever one is in the file), their places taken where their
    /// page's content went. A destination is `[page /XYZ left top zoom]`, `/FitH top`,
    /// `/FitV left`, `/FitR left bottom right top` (with `/FitBH` and `/FitBV`); `/Fit` and
    /// `/FitB` have none, and a place left out (null) stays so.
    fn move_destinations(&mut self, moved: &HashMap<ObjectId, M>) {
        if moved.is_empty() {
            return;
        }
        for o in self.doc.objects.values_mut() {
            move_in(o, moved);
        }
    }
}

/// How many `q` operators `ops` leave open at their end, and how many `Q` operators in them
/// close nothing.
fn depths(ops: &[Operation]) -> (usize, usize) {
    let (mut open, mut extra) = (0usize, 0usize);
    for o in ops {
        match o.operator.as_str() {
            "q" => open += 1,
            "Q" if open == 0 => extra += 1,
            "Q" => open -= 1,
            _ => {}
        }
    }
    (open, extra)
}

/// `m` as the content writes it, so that everything moved with the content goes exactly
/// where it does: its scale to a millionth, its shift to a thousandth of a point.
fn round(m: M) -> M {
    let r = |v: f32, k: f32| (v * k).round() / k;
    [
        r(m[0], 1e6),
        r(m[1], 1e6),
        r(m[2], 1e6),
        r(m[3], 1e6),
        r(m[4], 1e3),
        r(m[5], 1e3),
    ]
}

/// A `/DA` string with the text size its `Tf` sets `s` times as large: `None` where it sets
/// none, or 0 (fitted to the box), or can't be read.
fn scaled_da(da: &[u8], s: f32) -> Option<Vec<u8>> {
    let mut ops = Content::decode(da).ok()?.operations;
    let tf = (ops.iter_mut()).find(|o| o.operator == "Tf" && o.operands.len() == 2)?;
    let size = tf.operands[1].as_float().ok().filter(|v| *v > 0.0)?;
    tf.operands[1] = Object::from(((size * s) * 100.0).round() / 100.0);
    Content { operations: ops }.encode().ok()
}

/// Destinations in `o`, and in what it holds, to the pages `moved` gives, moved there
/// ([`Pdf::move_destinations`]). Direct objects can't loop, and lopdf's parser bounds how
/// deeply they nest.
fn move_in(o: &mut Object, moved: &HashMap<ObjectId, M>) {
    match o {
        Object::Array(a) => {
            let to = (a.first().and_then(|p| p.as_reference().ok())).and_then(|p| moved.get(&p));
            match to {
                Some(m) if is_destination(a) => move_destination(a, m),
                _ => a.iter_mut().for_each(|x| move_in(x, moved)),
            }
        }
        Object::Dictionary(d) => d.iter_mut().for_each(|(_, v)| move_in(v, moved)),
        Object::Stream(s) => s.dict.iter_mut().for_each(|(_, v)| move_in(v, moved)),
        _ => {}
    }
}

/// Whether `a`, which starts with a page, is a destination: a kind of view after it.
fn is_destination(a: &[Object]) -> bool {
    let kind = a.get(1).and_then(|k| k.as_name().ok());
    matches!(
        kind,
        Some(b"XYZ" | b"Fit" | b"FitB" | b"FitH" | b"FitBH" | b"FitV" | b"FitBV" | b"FitR")
    )
}

/// Destination `a` moved where `m` (a scale and a shift) takes its page's content.
fn move_destination(a: &mut [Object], m: &M) {
    let x = |v: f32| m[0] * v + m[4];
    let y = |v: f32| m[3] * v + m[5];
    let at = |a: &mut [Object], i: usize, f: &dyn Fn(f32) -> f32| {
        if let Some(v) = a.get(i).and_then(|o| o.as_float().ok()) {
            a[i] = Object::from((f(v) * 1000.0).round() / 1000.0);
        }
    };
    let kind = a.get(1).and_then(|k| k.as_name().ok()).map(<[u8]>::to_vec);
    match kind.as_deref() {
        Some(b"XYZ") => {
            at(a, 2, &x);
            at(a, 3, &y);
        }
        Some(b"FitH" | b"FitBH") => at(a, 2, &y),
        Some(b"FitV" | b"FitBV") => at(a, 2, &x),
        Some(b"FitR") => {
            at(a, 2, &x);
            at(a, 3, &y);
            at(a, 4, &x);
            at(a, 5, &y);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The paper turns as each page is shown, or upright or sideways for all; the content never
    /// does.
    #[test]
    fn the_paper_turns_as_asked() {
        let r = |way| Resize {
            paper: (842.0, 595.0),
            way,
            fit: ContentFit::ScaleToFit,
            margins: [0.0; 4],
        };
        let (upright, sideways) = ((612.0, 792.0), (792.0, 612.0));
        let (a4, a4_sideways) = ((595.0, 842.0), (842.0, 595.0));
        assert_eq!(r(PaperWay::AsEachPage).paper_for(upright), a4);
        assert_eq!(r(PaperWay::AsEachPage).paper_for(sideways), a4_sideways);
        assert_eq!(r(PaperWay::Portrait).paper_for(sideways), a4);
        assert_eq!(r(PaperWay::Landscape).paper_for(upright), a4_sideways);
    }

    /// Unbalanced content: what it leaves open, and the `Q`s closing nothing.
    #[test]
    fn depths_count_what_is_left_open_and_what_closes_nothing() {
        let ops = |s: &str| Content::decode(s.as_bytes()).unwrap().operations;
        assert_eq!(depths(&ops("q q Q")), (1, 0));
        assert_eq!(depths(&ops("Q q Q Q q")), (1, 2));
    }

    /// A text size is scaled; one of 0 (fitted to the box), or none, isn't.
    #[test]
    fn a_text_size_is_scaled_but_not_a_fitted_one() {
        let da = scaled_da(b"/Helv 12 Tf 0 0 1 rg", 0.5).unwrap();
        let ops = Content::decode(&da).unwrap().operations;
        let names: Vec<&str> = ops.iter().map(|o| o.operator.as_str()).collect();
        assert_eq!(names, ["Tf", "rg"]);
        assert_eq!(ops[0].operands[1].as_float().unwrap(), 6.0);
        assert_eq!(scaled_da(b"/Helv 0 Tf 0 g", 0.5), None);
        assert_eq!(scaled_da(b"0 g", 0.5), None);
    }
}
