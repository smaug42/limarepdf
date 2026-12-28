//! What of a picture can show (#239), for Reduce file size to delete the rest
//! ([`crate::Pdf::reduce_pictures`]): where a page draws it, the part inside the page's crop
//! box, every clip it is drawn in and the box of each drawing (form XObject) it is in.
//!
//! What can show is kept as a convex region of the page. A clip counts by the convex hull of
//! its path's points, a curve's control points with them, which holds everything the clip
//! lets show: a clip of any shape keeps at least what it shows. Text drawn as a clip and soft
//! masks aren't counted, so they keep more.
//!
//! A picture is cut only where everything drawing it was walked: each reference to it, and
//! to the resources and drawings it is drawn through, is one a page's or a walked drawing's
//! resources draw it by. One also drawn by a comment's drawing, a pattern, a soft mask, a
//! font's glyphs or anything else not walked is kept whole, as what those show isn't known.

use crate::matrix::M;
use lopdf::content::Operation;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{HashMap, HashSet};

/// The most points a clip's path keeps; past them, the box round them stands for them.
const MAX_POINTS: usize = 256;
/// The most corners a region keeps; past them, the box round them stands for them.
const MAX_CORNERS: usize = 64;
/// A picture keeping more than this share of its pixels is kept whole: cutting so little
/// would cost a round of compression and a change to each page drawing it for next to
/// nothing.
const LEFT: f64 = 0.95;
/// Of a pixel, the most a part may reach into one without taking it: rounding.
const SLACK: f64 = 1e-3;
/// The blocks a JPEG is saved in: 16 pixels square at most (colour at half its size).
pub(crate) const JPEG_BLOCK: usize = 16;
/// How far up from a picture through resources and drawings its references are followed.
const LEVELS: usize = 2 * crate::MAX_FORM_NESTING + 4;

type P = (f64, f64);
/// A transform, worked out in doubles.
type Wide = [f64; 6];

fn apply(m: Wide, (x, y): P) -> P {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn inverse(m: M) -> Option<Wide> {
    let m = m.map(f64::from);
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    let (e, f) = (-(m[4] * a + m[5] * c), -(m[4] * b + m[5] * d));
    let out = [a, b, c, d, e, f];
    out.iter().all(|v| v.is_finite()).then_some(out)
}

fn cross(o: P, a: P, b: P) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// The box round boxes `a` and `b`, `[x0, y0, x1, y1]`.
fn union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (x0, y0) = (a[0].min(b[0]), a[1].min(b[1]));
    [x0, y0, a[2].max(b[2]), a[3].max(b[3])]
}

fn bounds(points: &[P]) -> [f64; 4] {
    let (inf, ninf) = (f64::INFINITY, f64::NEG_INFINITY);
    (points.iter()).fold([inf, inf, ninf, ninf], |b, &(x, y)| union(b, [x, y, x, y]))
}

fn corners(b: [f64; 4]) -> Vec<P> {
    vec![(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])]
}

/// A convex region of a page's user space, its corners counterclockwise; with fewer than
/// three, nothing shows.
#[derive(Clone, Debug)]
pub(crate) struct Region(Vec<P>);

impl Region {
    /// Rectangle `r` (`[x0, y0, x1, y1]`) through `m`.
    pub(crate) fn rect(r: [f32; 4], m: M) -> Region {
        let (b, m) = (r.map(f64::from), m.map(f64::from));
        Region::hull(corners(b).into_iter().map(|p| apply(m, p)).collect())
    }

    /// The convex hull of `points`.
    fn hull(mut points: Vec<P>) -> Region {
        points.retain(|p| p.0.is_finite() && p.1.is_finite());
        points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        points.dedup();
        if points.len() < 3 {
            return Region(Vec::new());
        }
        // Andrew's monotone chain: the lower side, then the upper.
        let mut out: Vec<P> = Vec::with_capacity(points.len() + 1);
        for pass in 0..2 {
            let start = out.len();
            let mut each = |p: P| {
                while out.len() >= start + 2
                    && cross(out[out.len() - 2], out[out.len() - 1], p) <= 0.0
                {
                    out.pop();
                }
                out.push(p);
            };
            match pass {
                0 => points.iter().copied().for_each(&mut each),
                _ => points.iter().rev().copied().for_each(&mut each),
            }
            out.pop();
        }
        Region(if out.len() < 3 { Vec::new() } else { out })
    }

    /// This region where it overlaps `by`.
    pub(crate) fn clip(&self, by: &Region) -> Region {
        if self.0.len() < 3 || by.0.len() < 3 {
            return Region(Vec::new());
        }
        let mut out = self.0.clone();
        for (i, &a) in by.0.iter().enumerate() {
            let b = by.0[(i + 1) % by.0.len()];
            let inside = |p: P| cross(a, b, p) >= -1e-9;
            let meet = |p: P, q: P| {
                let (d, e) = ((q.0 - p.0, q.1 - p.1), (b.0 - a.0, b.1 - a.1));
                let den = e.0 * d.1 - e.1 * d.0;
                if den.abs() < 1e-18 {
                    return p;
                }
                let t = (e.0 * (a.1 - p.1) - e.1 * (a.0 - p.0)) / den;
                (p.0 + t * d.0, p.1 + t * d.1)
            };
            let input = std::mem::take(&mut out);
            for (j, &p) in input.iter().enumerate() {
                let q = input[(j + 1) % input.len()];
                match (inside(p), inside(q)) {
                    (true, true) => out.push(q),
                    (true, false) => out.push(meet(p, q)),
                    (false, true) => out.extend([meet(p, q), q]),
                    (false, false) => {}
                }
            }
            if out.len() < 3 {
                return Region(Vec::new());
            }
        }
        if out.len() > MAX_CORNERS {
            out = corners(bounds(&out));
        }
        Region::hull(out)
    }

    /// The part of the unit square of a picture drawn with `ctm` that this region holds,
    /// `[x0, y0, x1, y1]`; none when nothing of it does.
    pub(crate) fn part_in(&self, ctm: M) -> Option<[f64; 4]> {
        let to_unit = inverse(ctm)?;
        if self.0.len() < 3 {
            return None;
        }
        let points: Vec<P> = self.0.iter().map(|&p| apply(to_unit, p)).collect();
        let b = bounds(&points);
        let b = [b[0].max(0.0), b[1].max(0.0), b[2].min(1.0), b[3].min(1.0)];
        (b[2] > b[0] && b[3] > b[1]).then_some(b)
    }
}

/// The path being built in content, through the transform at each point, and whether it is
/// to clip.
#[derive(Default)]
pub(crate) struct Path {
    points: Vec<P>,
    clip: bool,
}

impl Path {
    /// Take in operator `o`, drawn with `ctm`: what can show, `shows`, cut by the path when it
    /// ends as a clip.
    pub(crate) fn take(&mut self, o: &Operation, ctm: M, shows: &Region) -> Option<Region> {
        let mut cut = None;
        let n: Vec<f64> = (o.operands.iter())
            .filter_map(|x| x.as_float().ok())
            .map(f64::from)
            .collect();
        let ctm = ctm.map(f64::from);
        let at = |i: usize| apply(ctm, (n[i], n[i + 1]));
        match (o.operator.as_str(), n.len()) {
            ("m" | "l", 2) => self.points.push(at(0)),
            ("c", 6) => self.points.extend([at(0), at(2), at(4)]),
            ("v" | "y", 4) => self.points.extend([at(0), at(2)]),
            ("re", 4) => {
                let b = [n[0], n[1], n[0] + n[2], n[1] + n[3]];
                let ps = corners(b).into_iter().map(|p| apply(ctm, p));
                self.points.extend(ps);
            }
            ("W" | "W*", _) => self.clip = true,
            ("S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n", _) => {
                // A clip with no path is passed over, so it keeps more.
                if self.clip && !self.points.is_empty() {
                    cut = Some(shows.clip(&Region::hull(std::mem::take(&mut self.points))));
                }
                self.points.clear();
                self.clip = false;
            }
            _ => {}
        }
        if self.points.len() > MAX_POINTS {
            self.points = corners(bounds(&self.points));
        }
        cut
    }
}

/// The pixels to keep of a `w` × `h` picture of which `parts` of its unit square show
/// (`[x0, y0, x1, y1]`, y up): the box round them, out to whole pixels and one more each
/// side, and out to blocks `grid` pixels square from its top left, as `[x0, y0, x1, y1]` with
/// row 0 at the top. None when nothing shows or almost all of it is kept.
pub(crate) fn to_keep(
    parts: impl IntoIterator<Item = [f64; 4]>,
    w: usize,
    h: usize,
    grid: usize,
) -> Option<[usize; 4]> {
    let u = parts.into_iter().reduce(union)?;
    let (wf, hf) = (w as f64, h as f64);
    let down = |v: f64| ((v + SLACK).floor().max(0.0) as usize).saturating_sub(1);
    let up = |v: f64, most: usize| ((v - SLACK).ceil().max(0.0) as usize + 1).min(most);
    let g = grid.max(1);
    let on = |v: usize, most: usize| (v.div_ceil(g) * g).min(most);
    let x0 = down(u[0] * wf) / g * g;
    let y0 = down((1.0 - u[3]) * hf) / g * g;
    let x1 = on(up(u[2] * wf, w), w);
    let y1 = on(up((1.0 - u[1]) * hf, h), h);
    // As a real number: a picture may state more pixels than a count holds.
    let kept = x1.saturating_sub(x0) as f64 * y1.saturating_sub(y0) as f64;
    (x1 > x0 && y1 > y0 && kept <= LEFT * wf * hf).then_some([x0, y0, x1, y1])
}

/// Where in the unit square of a `w` × `h` picture pixels `cut` ([`to_keep`]) are: the
/// transform from their own unit square to it.
pub(crate) fn placed(cut: [usize; 4], w: usize, h: usize) -> M {
    let (wf, hf) = (w as f64, h as f64);
    let c = cut.map(|v| v as f64);
    let m = [
        (c[2] - c[0]) / wf,
        0.0,
        0.0,
        (c[3] - c[1]) / hf,
        c[0] / wf,
        1.0 - c[3] / hf,
    ];
    m.map(|v| v as f32)
}

/// How an object refers to another: the object, and the keys from its dictionary down to
/// the reference; none when an array is on the way or more than three keys.
type Refs = HashMap<ObjectId, Vec<(ObjectId, Option<Vec<Vec<u8>>>)>>;

/// The references to each of `targets` in `doc`, added to `refs`.
fn find_refs(doc: &Document, targets: &HashSet<ObjectId>, refs: &mut Refs) {
    type Found<'f, 'a> = &'f mut dyn FnMut(ObjectId, Option<&[&'a [u8]]>);
    fn each<'a>(o: &'a Object, path: &mut Vec<&'a [u8]>, listed: bool, f: Found<'_, 'a>) {
        match o {
            Object::Reference(r) => f(*r, (!listed && path.len() <= 3).then_some(path)),
            Object::Array(a) => a.iter().for_each(|o| each(o, path, true, &mut *f)),
            Object::Dictionary(d) => keys(d, path, listed, f),
            Object::Stream(s) => keys(&s.dict, path, listed, f),
            _ => {}
        }
    }
    fn keys<'a>(d: &'a Dictionary, path: &mut Vec<&'a [u8]>, listed: bool, f: Found<'_, 'a>) {
        for (k, v) in d.iter() {
            path.push(k);
            each(v, path, listed, &mut *f);
            path.pop();
        }
    }
    for &t in targets {
        refs.entry(t).or_default();
    }
    for (&holder, o) in &doc.objects {
        let mut path = Vec::new();
        each(o, &mut path, false, &mut |r, keys| {
            if let Some(list) = targets.contains(&r).then(|| refs.get_mut(&r)).flatten() {
                let keys = keys.map(|k| k.iter().map(|k| k.to_vec()).collect());
                list.push((holder, keys));
            }
        });
    }
}

/// How a reference to something drawn, or to resources it is drawn through, is held.
enum Held {
    /// In the resources of a page, a page tree's node or a drawing: `[Resources]`,
    /// `[Resources XObject]`, `[Resources XObject name]`.
    Drawer,
    /// In resources or an `/XObject` dictionary of their own: `[XObject]`, `[XObject name]`,
    /// `[name]`.
    Resources,
    Other,
}

fn held(keys: &Option<Vec<Vec<u8>>>) -> Held {
    let Some(keys) = keys else {
        return Held::Other;
    };
    let k: Vec<&[u8]> = keys.iter().map(|k| k.as_slice()).collect();
    match k.as_slice() {
        [b"Resources"] | [b"Resources", b"XObject"] | [b"Resources", b"XObject", _] => Held::Drawer,
        [b"XObject"] | [b"XObject", _] | [_] => Held::Resources,
        _ => Held::Other,
    }
}

fn is_form(doc: &Document, id: ObjectId) -> bool {
    let s = doc.get_object(id).and_then(Object::as_stream);
    s.is_ok_and(|s| s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Form"))
}

fn is_page_tree(doc: &Document, id: ObjectId) -> bool {
    let d = doc.get_dictionary(id);
    d.is_ok_and(|d| d.get(b"Type").and_then(Object::as_name).ok() == Some(b"Pages"))
}

/// A dictionary of its own that is neither a page's nor anything typed: resources, or an
/// `/XObject` dictionary.
fn is_plain(doc: &Document, id: ObjectId) -> bool {
    matches!(doc.get_object(id), Ok(Object::Dictionary(d)) if !d.has(b"Type") && !d.has(b"Subtype"))
}

/// What everything that can draw a picture was walked for.
pub(crate) struct Walked<'a> {
    /// The pages, and of them and the drawings, those whose content was read.
    pub pages: &'a HashSet<ObjectId>,
    pub read: &'a HashSet<ObjectId>,
    /// Every page's content was read.
    pub every_page: bool,
}

/// Of `pictures`, those everything drawing which was walked.
pub(crate) fn drawn_where_walked(
    doc: &Document,
    pictures: &[ObjectId],
    walked: &Walked,
) -> HashSet<ObjectId> {
    let mut refs = Refs::new();
    let mut todo: HashSet<ObjectId> = pictures.iter().copied().collect();
    // Followed up a level at a time, each a pass over the document.
    for _ in 0..LEVELS {
        if todo.is_empty() {
            break;
        }
        find_refs(doc, &todo, &mut refs);
        let mut next = HashSet::new();
        for t in &todo {
            for (holder, keys) in &refs[t] {
                let up = match held(keys) {
                    Held::Drawer => is_form(doc, *holder),
                    Held::Resources => is_plain(doc, *holder),
                    Held::Other => false,
                };
                if up && !refs.contains_key(holder) {
                    next.insert(*holder);
                }
            }
        }
        todo = next;
    }
    let drawer = |h: ObjectId| -> Option<bool> {
        if walked.pages.contains(&h) {
            return Some(walked.read.contains(&h));
        }
        if is_page_tree(doc, h) {
            return Some(walked.every_page);
        }
        // A drawing: walked, and everything drawing it walked too.
        (is_form(doc, h) && walked.read.contains(&h)).then_some(true)
    };
    let all = |start: ObjectId| -> bool {
        let (mut stack, mut seen) = (vec![start], HashSet::new());
        while let Some(x) = stack.pop() {
            if !seen.insert(x) {
                continue;
            }
            let Some(list) = refs.get(&x) else {
                return false;
            };
            for (holder, keys) in list {
                match held(keys) {
                    Held::Drawer => match drawer(*holder) {
                        Some(true) if is_form(doc, *holder) => stack.push(*holder),
                        Some(true) => {}
                        _ => return false,
                    },
                    Held::Resources if is_plain(doc, *holder) => stack.push(*holder),
                    _ => return false,
                }
            }
        }
        true
    };
    pictures.iter().copied().filter(|&p| all(p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_clipped_is_where_both_are() {
        let page = Region::rect([0.0, 0.0, 100.0, 100.0], crate::matrix::ID);
        // A square turned an eighth about (50, 50): its corners at the page's middles.
        let diamond = Region::hull(vec![(50.0, 0.0), (100.0, 50.0), (50.0, 100.0), (0.0, 50.0)]);
        let half = Region::rect([50.0, 0.0, 200.0, 100.0], crate::matrix::ID);
        let r = page.clip(&diamond).clip(&half);
        let b = bounds(&r.0);
        assert_eq!(b, [50.0, 0.0, 100.0, 100.0]);
        assert_eq!(r.0.len(), 3);
        let none = page.clip(&Region::rect([200.0, 0.0, 300.0, 100.0], crate::matrix::ID));
        assert!(none.0.is_empty());
        // In the unit square of a picture over the page's right half: its left half.
        let part = r.part_in([100.0, 0.0, 0.0, 100.0, 50.0, 0.0]).unwrap();
        let want = [0.0, 0.0, 0.5, 1.0];
        let near = (part.iter().zip(want)).all(|(a, b)| (a - b).abs() < 1e-9);
        assert!(near, "{part:?}");
    }

    #[test]
    fn the_pixels_kept_are_rounded_out_and_one_more() {
        // The middle half of 1,200 × 800.
        let keep = to_keep([[0.25, 0.25, 0.75, 0.75]], 1200, 800, 1);
        assert_eq!(keep, Some([299, 199, 901, 601]));
        assert_eq!(
            to_keep([[0.25, 0.25, 0.75, 0.75]], 1200, 800, 16),
            Some([288, 192, 912, 608])
        );
        // Nearly all of it: kept whole.
        assert_eq!(to_keep([[0.0, 0.0, 0.99, 1.0]], 1200, 800, 1), None);
        assert_eq!(to_keep([], 1200, 800, 1), None);
        // More pixels than a count holds (2⁷⁸ of 2⁸⁰): before, an overflow.
        let side = 1 << 40;
        let keep = to_keep([[0.25, 0.25, 0.75, 0.75]], side, side, 1);
        let (lo, hi) = ((side / 4) - 1, side / 4 * 3 + 1);
        assert_eq!(keep, Some([lo, lo, hi, hi]));
        let m = placed([299, 199, 901, 601], 1200, 800);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        let (w, h) = (1200.0, 800.0);
        let want = [602.0 / w, 0.0, 0.0, 402.0 / h, 299.0 / w, 199.0 / h];
        assert!(m.iter().zip(want).all(|(a, b)| near(*a, b)), "{m:?}");
    }
}
