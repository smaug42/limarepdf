//! A picture's crop (#239): the part of it that shows, and cropping it.
//!
//! A picture's crop is what the clips that go with it when it moves alone leave of it
//! ([`crate::carry::own_clips`]): its app's clip round it, in its own space or the page's
//! (LibreOffice's), but not one round other things too, which stays where it is when the
//! picture moves. Each clip counts by the box round it in the picture's own space, a
//! rectangle along its sides exactly. One within [`EDGE`] of the picture's edges all round
//! crops nothing: ImageMagick clips a picture to its own box. The part that shows is the box
//! selected, moved and resized ([`crate::PageObject::frame`]), the whole picture beside it
//! ([`crate::PageObject::uncropped`]); the object's own box for redaction (`Obj::bbox`) stays
//! the whole picture's, all of whose pixels are in the file.
//!
//! LimarePDF crops with one rectangle in the picture's own space, `q x y w h re W n … Do Q`,
//! in place of the rectangles along its sides that cropped it before (another app's too, so a
//! picture cropped elsewhere can be shown whole); a clip of another shape stays. The page is
//! read back before it is kept.

use crate::carry::{own_clips, OwnClip};
use crate::edit::{encoded, op, r};
use crate::frame;
use crate::matrix::{self as mx, apply, mul, M};
use crate::objects::{ObjectKind, Parsed};
use crate::{Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::content::Operation;
use lopdf::{Dictionary, Stream};
use std::collections::HashSet;

/// A crop within this many points of a picture's edges all round is none.
const EDGE: f32 = 0.1;

/// The smallest side, in points, of the part of a picture that can be left.
const LEAST: f32 = 0.5;

/// A picture's crop, as its page reads it.
#[derive(Clone, Debug)]
pub(crate) struct Crop {
    /// The part of the picture's unit square that shows, `[x0, y0, x1, y1]`: all of it when
    /// it isn't cropped.
    pub part: [f32; 4],
    /// The part is less than the whole picture.
    pub cropped: bool,
    /// The clips counted, the outermost first, each with whether it is a rectangle along
    /// the picture's sides.
    pub clips: Vec<(OwnClip, bool)>,
}

impl Crop {
    /// The operators of its clips, of those that are rectangles along its sides when
    /// `rectangles` is true, else of them all.
    pub(crate) fn operators(&self, rectangles: bool) -> HashSet<usize> {
        (self.clips.iter())
            .filter(|(_, rect)| *rect || !rectangles)
            .flat_map(|(c, _)| c.from..=c.to)
            .collect()
    }
}

/// The whole of a unit square.
const ALL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// For each object of `parsed`, a picture's crop; none for anything else.
pub(crate) fn crops(parsed: &Parsed) -> Vec<Option<Crop>> {
    let pictures: Vec<usize> = (parsed.objs.iter().enumerate())
        .filter(|(_, o)| o.kind == ObjectKind::Image)
        .map(|(k, _)| k)
        .collect();
    let mut out = vec![None; parsed.objs.len()];
    for (k, clips) in pictures.iter().zip(own_clips(parsed, &pictures)) {
        out[*k] = Some(crop_of(parsed, parsed.objs[*k].ctm, clips));
    }
    out
}

/// The crop of a picture drawn with `ctm` (its unit square to page user space) in clips
/// `clips` of `parsed`.
fn crop_of(parsed: &Parsed, ctm: M, clips: Vec<OwnClip>) -> Crop {
    let whole = Crop {
        part: ALL,
        cropped: false,
        clips: Vec::new(),
    };
    let Some(to_unit) = mx::inv(ctm) else {
        return whole;
    };
    let mut part = ALL;
    let mut counted = Vec::with_capacity(clips.len());
    for c in clips {
        let (points, rect) = path_in(&parsed.ops[c.from..c.to], mul(c.ctm, to_unit));
        if points.is_empty() {
            continue;
        }
        let b = mx::aabb(points);
        part = [
            part[0].max(b[0]),
            part[1].max(b[1]),
            part[2].min(b[2]),
            part[3].min(b[3]),
        ];
        counted.push((c, rect));
    }
    // The tolerance on each side, in the unit square: EDGE points of the picture's side.
    let (sx, sy) = (ctm[0].hypot(ctm[1]), ctm[2].hypot(ctm[3]));
    let (tx, ty) = (EDGE / sx.max(1e-6), EDGE / sy.max(1e-6));
    let empty = !(part[2] > part[0] && part[3] > part[1]) || part.iter().any(|v| !v.is_finite());
    let cropped = part[0] > tx || part[1] > ty || part[2] < 1.0 - tx || part[3] < 1.0 - ty;
    // A crop that leaves nothing is read as none, so the picture can still be selected.
    Crop {
        part: if empty || !cropped { ALL } else { part },
        cropped: cropped && !empty,
        clips: counted,
    }
}

/// LimarePDF's own crop of the picture drawn by operator `at` ([`Pdf::crop_picture`]): its
/// `q`, the `cm` after it when there is one, and its `Q`, round `crop`'s innermost clip, a
/// rectangle along the picture's sides, right before the picture, and the picture alone.
fn own_wrapper(ops: &[Operation], at: usize, crop: &Crop) -> Option<(usize, Option<usize>, usize)> {
    let (c, rect) = crop.clips.last()?;
    let is = |k: usize, name: &str| ops.get(k).is_some_and(|o| o.operator == name);
    if !rect || c.to + 1 != at || !is(at + 1, "Q") || c.from == 0 {
        return None;
    }
    if is(c.from - 1, "q") {
        return Some((c.from - 1, None, at + 1));
    }
    let cm = c.from >= 2 && is(c.from - 1, "cm") && is(c.from - 2, "q");
    cm.then_some((c.from - 2, Some(c.from - 1), at + 1))
}

/// The numbers operator `o` is given.
fn numbers(o: &Operation) -> Vec<f32> {
    (o.operands.iter())
        .filter_map(|x| x.as_float().ok())
        .collect()
}

/// The matrix `cm` operator `o` sets.
fn matrix(o: &Operation) -> Option<M> {
    <[f32; 6]>::try_from(numbers(o)).ok()
}

/// The points of the path operators `ops` draw, through `m`, and whether they draw one
/// rectangle along the axes there: a single `re`, or four corners joined by straight lines
/// one after the other, closed or not.
fn path_in(ops: &[Operation], m: M) -> (Vec<(f32, f32)>, bool) {
    let mut points = Vec::new();
    let (mut shapes, mut straight, mut boxes) = (0usize, true, 0usize);
    for o in ops {
        let v = numbers(o);
        let at = |i: usize| apply(m, v[i], v[i + 1]);
        match (o.operator.as_str(), v.len()) {
            ("m", 2) => {
                shapes += 1;
                points.push(at(0));
            }
            ("l", 2) => points.push(at(0)),
            ("c", 6) => {
                straight = false;
                points.extend([at(0), at(2), at(4)]);
            }
            ("v" | "y", 4) => {
                straight = false;
                points.extend([at(0), at(2)]);
            }
            ("re", 4) => {
                (shapes, boxes) = (shapes + 1, boxes + 1);
                let (x, y, w, h) = (v[0], v[1], v[2], v[3]);
                let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                points.extend(corners.map(|(x, y)| apply(m, x, y)));
            }
            _ => {}
        }
    }
    let rect = straight && shapes == 1 && along_axes(&points, boxes == 1);
    (points, rect)
}

/// Whether `points` are the corners of the box round them, each next to the one before
/// along an axis: four of them, a fifth back at the first allowed unless `re` drew them.
fn along_axes(points: &[(f32, f32)], re: bool) -> bool {
    let b = mx::aabb(points.iter().copied());
    let tol = 1e-4 * (b[2] - b[0]).max(b[3] - b[1]).max(1e-6);
    let near = |a: f32, c: f32| (a - c).abs() <= tol;
    let same = |p: (f32, f32), q: (f32, f32)| near(p.0, q.0) && near(p.1, q.1);
    let mut ps: Vec<(f32, f32)> = points.to_vec();
    if !re && ps.len() == 5 && same(ps[0], ps[4]) {
        ps.pop();
    }
    if ps.len() != 4 {
        return false;
    }
    let corner = |p: &(f32, f32)| {
        (near(p.0, b[0]) || near(p.0, b[2])) && (near(p.1, b[1]) || near(p.1, b[3]))
    };
    let next = |k: usize| {
        let (p, q) = (ps[k], ps[(k + 1) % 4]);
        (near(p.0, q.0) && !near(p.1, q.1)) || (near(p.1, q.1) && !near(p.0, q.0))
    };
    ps.iter().all(corner) && (0..4).all(next)
}

impl Pdf {
    /// Crop the picture that is object `id` of page `page_index` (0-based): the whole
    /// picture placed so that its own box is `whole`, the part of it that shows `part`,
    /// both turned as the picture is (displayed-page points, y down: its
    /// [`crate::PageObject::uncropped`], or its [`crate::PageObject::frame`] when it isn't
    /// cropped, and the frame it is to have). `part` is cut to `whole`; all of it shows the
    /// picture whole. Moving `whole` and keeping `part` moves the picture under its crop.
    /// One change; refused, with nothing changed, for what isn't a picture, a part with
    /// almost nothing of the picture in it, and where the page wouldn't read back so.
    pub fn crop_picture(
        &mut self,
        page_index: usize,
        id: usize,
        whole: [f32; 4],
        part: [f32; 4],
    ) -> Result<()> {
        self.atomically(|p| p.crop_picture_with(page_index, id, whole, part))
    }

    fn crop_picture_with(
        &mut self,
        page_index: usize,
        id: usize,
        whole: [f32; 4],
        part: [f32; 4],
    ) -> Result<()> {
        let (page, parsed) = self.load_edit(page_index)?;
        let obj = Self::pick(&parsed, id)?;
        if obj.kind != ObjectKind::Image {
            bail!("only a picture can be cropped");
        }
        let po = self.objects_of(page, &parsed)?.swap_remove(id);
        let was = po.uncropped.unwrap_or(po.frame);
        let (vd, _, _) = self.vis_down(page);
        let to_user = |d: M| -> Result<M> {
            let inv = mx::inv(vd).ok_or_else(|| anyhow!("degenerate page transform"))?;
            Ok(mul(mul(inv, d), vd))
        };
        let d = to_user(frame::reframe(was, po.turn, whole, po.turn))?;
        let placed = mul(obj.ctm, d);
        let to_unit = mx::inv(placed).ok_or_else(|| anyhow!("the picture would have no size"))?;
        // The part in the picture's unit square, cut to it.
        let corners = frame::corners(part, po.turn).map(|(x, y)| {
            let (ux, uy) = apply(vd, x, y);
            apply(to_unit, ux, uy)
        });
        let b = mx::aabb(corners);
        let cut = [b[0].max(0.0), b[1].max(0.0), b[2].min(1.0), b[3].min(1.0)];
        let (sx, sy) = (placed[0].hypot(placed[1]), placed[2].hypot(placed[3]));
        if !((cut[2] - cut[0]) * sx >= LEAST && (cut[3] - cut[1]) * sy >= LEAST) {
            bail!("that would leave almost nothing of the picture");
        }
        let (tx, ty) = (EDGE / sx.max(1e-6), EDGE / sy.max(1e-6));
        let all = cut[0] <= tx && cut[1] <= ty && cut[2] >= 1.0 - tx && cut[3] >= 1.0 - ty;
        let no_size = || anyhow!("the picture has no size");
        let crop = (crops(&parsed).swap_remove(id)).ok_or_else(no_size)?;
        let mut gone = crop.operators(true);
        let kept = crop.clips.iter().any(|(_, rect)| !rect);
        // LimarePDF's own crop from before, `q [cm] re W n … Do Q`, goes whole, its move
        // taken into the new one; else the new one is written inside what is there.
        let outer = match own_wrapper(&parsed.ops, obj.first, &crop) {
            Some((q, cm, end)) => {
                gone.extend([q, end]);
                gone.extend(cm);
                let m = cm.map_or(Some(mx::ID), |k| matrix(&parsed.ops[k]));
                mul(m.and_then(mx::inv).ok_or_else(no_size)?, obj.ctm)
            }
            None => obj.ctm,
        };
        // The move as the picture is drawn: in the transform it is drawn in there.
        let m = mul(mul(obj.ctm, d), mx::inv(outer).ok_or_else(no_size)?);
        let moved = !m.iter().zip(mx::ID).all(|(a, b)| (a - b).abs() < 1e-6);
        let mut out: Vec<Operation> = Vec::with_capacity(parsed.ops.len() + 6);
        for (i, o) in parsed.ops.iter().enumerate() {
            if gone.contains(&i) {
                continue;
            }
            if i != obj.first || (!moved && all) {
                out.push(o.clone());
                continue;
            }
            out.push(op("q", vec![]));
            if moved {
                out.push(op("cm", m.iter().map(|&x| r(x)).collect()));
            }
            if !all {
                let rect = [cut[0], cut[1], cut[2] - cut[0], cut[3] - cut[1]];
                out.push(op("re", rect.iter().map(|&x| r(x)).collect()));
                out.extend([op("W", vec![]), op("n", vec![])]);
            }
            out.extend([o.clone(), op("Q", vec![])]);
        }
        let bytes = encoded(out, parsed.depth_left, &parsed.inline)?;
        // Read back as the page will be: the objects it had, each where it was but the
        // picture, placed where it goes and cropped so.
        let back = self.parse_as_page(page, &bytes)?;
        let near = |x: &f32, y: &f32| (x - y).abs() <= 1e-3 * (1.0 + y.abs());
        let close = |a: M, b: M| a.iter().zip(&b).all(|(x, y)| near(x, y));
        let placed_so = back.objs.len() == parsed.objs.len()
            && (back.objs.iter().zip(&parsed.objs).enumerate()).all(|(k, (b, was))| {
                let want = if k == id { placed } else { was.ctm };
                b.kind == was.kind && close(b.ctm, want)
            });
        let read = crops(&back).swap_remove(id);
        let tol = |k: usize| if k.is_multiple_of(2) { tx } else { ty };
        let cropped_so = read.is_some_and(|c| match (all, kept) {
            (true, false) => !c.cropped,
            (false, false) => c.cropped && (0..4).all(|k| (c.part[k] - cut[k]).abs() <= tol(k)),
            // A clip of another shape kept: within the part asked for.
            (_, true) => {
                let inside = |k: usize| match k {
                    0 | 1 => c.part[k] >= cut[k] - tol(k),
                    _ => c.part[k] <= cut[k] + tol(k),
                };
                (0..4).all(inside)
            }
        });
        if !(placed_so && cropped_so) {
            bail!("cropping it would change how the page looks, so nothing was cropped");
        }
        self.commit_encoded(page, bytes)
    }

    /// Like [`Pdf::app_snapshot`], with the picture that is object `id` of page
    /// `page_index` (0-based) drawn whole, the clips cropping it left out: what the app
    /// draws while the picture is being cropped, to show what cropping leaves out. The
    /// document itself is not changed.
    pub fn whole_picture_snapshot(&mut self, page_index: usize, id: usize) -> Result<Vec<u8>> {
        let page = self.page_id_at(page_index)?;
        let parsed = self.parse_page_of(page)?;
        if Self::pick(&parsed, id)?.kind != ObjectKind::Image {
            bail!("that isn't a picture");
        }
        let crop = crops(&parsed).swap_remove(id);
        let gone = crop.map_or_else(HashSet::new, |c| c.operators(false));
        if gone.is_empty() {
            return self.app_snapshot();
        }
        let ops = (parsed.ops.iter().enumerate())
            .filter(|(i, _)| !gone.contains(i))
            .map(|(_, o)| o.clone())
            .collect();
        let bytes = encoded(ops, parsed.depth_left, &parsed.inline)?;
        let was = (self.doc.get_dictionary(page)?.get(b"Contents").ok()).cloned();
        let shown = self.doc.add_object(Stream::new(Dictionary::new(), bytes));
        self.doc.get_dictionary_mut(page)?.set("Contents", shown);
        let snapshot = self.app_snapshot();
        self.doc.objects.remove(&shown);
        let d = self.doc.get_dictionary_mut(page)?;
        match was {
            Some(c) => d.set("Contents", c),
            None => {
                d.remove(b"Contents");
            }
        }
        snapshot
    }
}

/// The part of picture `id` of the page `parsed` reads that shows, in its unit square, when
/// it is cropped.
pub(crate) fn cropped_part(parsed: &Parsed, id: usize) -> Option<[f32; 4]> {
    let c = crops(parsed).swap_remove(id)?;
    c.cropped.then_some(c.part)
}
