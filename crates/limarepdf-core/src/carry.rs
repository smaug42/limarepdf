//! A clip or a soft mask going with the objects it holds when they move (#238): many apps
//! clip a picture to its own box (`q x y w h re W n … Do Q`), and moved alone, out of its
//! clip, the picture would be cut off; turned, it would lose its corners.
//!
//! A clip or soft mask goes along when everything drawn while it is in effect is an object
//! being moved, all by the same move: the move's `q … cm` is written before it (its path's
//! first operator, or its `gs`), its `Q` where the depth comes back after the last of them,
//! and the objects inside are left as they were. One round other things too stays where it
//! is, and so do those it holds. [`Pdf::transform_objects`] reads the result back before it
//! keeps it. The clips that go with a picture moved alone are its crop ([`own_clips`],
//! `crop.rs`).
//!
//! [`Pdf::transform_objects`]: crate::Pdf::transform_objects

use crate::lift::{GStates, Made};
use crate::matrix::{self as mx, mul, M};
use crate::objects::{Obj, Parsed};
use lopdf::content::Operation;
use lopdf::Object;
use std::collections::HashMap;

/// A clip or a soft mask carried with the objects in it, all moved by `d` (page user
/// space): `q` and `m cm` written before operator `at`, `Q` before operator `end` (at the
/// end when it is the operators' count).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Carried {
    pub at: usize,
    pub end: usize,
    pub d: M,
    pub m: M,
}

/// Where each operator of `ops` is: the `q`s open before it, whether it is inside a text
/// object, the marked content open, the transform; one more for the end of the content.
struct Places {
    depth: Vec<usize>,
    in_text: Vec<bool>,
    marks: Vec<usize>,
    ctm: Vec<M>,
}

impl Places {
    fn of(ops: &[Operation]) -> Self {
        let n = ops.len() + 1;
        let mut p = Places {
            depth: Vec::with_capacity(n),
            in_text: Vec::with_capacity(n),
            marks: Vec::with_capacity(n),
            ctm: Vec::with_capacity(n),
        };
        let (mut depth, mut text, mut marks, mut ctm) = (0usize, false, 0usize, mx::ID);
        let mut saved: Vec<M> = Vec::new();
        for o in ops {
            p.depth.push(depth);
            p.in_text.push(text);
            p.marks.push(marks);
            p.ctm.push(ctm);
            match o.operator.as_str() {
                "q" => {
                    depth += 1;
                    saved.push(ctm);
                }
                "Q" => {
                    depth = depth.saturating_sub(1);
                    ctm = saved.pop().unwrap_or(mx::ID);
                }
                "cm" => {
                    let v: Vec<f32> = (o.operands.iter())
                        .filter_map(|x| x.as_float().ok())
                        .collect();
                    if let [a, b, c, d, e, f] = v[..] {
                        ctm = mul([a, b, c, d, e, f], ctm);
                    }
                }
                "BT" => text = true,
                "ET" => text = false,
                "BMC" | "BDC" => marks += 1,
                "EMC" => marks = marks.saturating_sub(1),
                _ => {}
            }
        }
        p.depth.push(depth);
        p.in_text.push(text);
        p.marks.push(marks);
        p.ctm.push(ctm);
        p
    }
}

/// Where the clips and soft masks made at some operators of a content end: what carrying
/// them looks at.
struct Scopes<'a> {
    ops: &'a [Operation],
    places: Places,
    /// For each maker asked for, by its operator, the `Q` that takes the depth back below
    /// its own; none when the content ends first.
    ends: HashMap<usize, usize>,
}

impl<'a> Scopes<'a> {
    /// The scopes of the makers at operators `makers` of `ops`.
    fn of(ops: &'a [Operation], makers: impl IntoIterator<Item = usize>) -> Self {
        let places = Places::of(ops);
        let mut wanted: Vec<usize> = makers.into_iter().collect();
        wanted.sort_unstable();
        wanted.dedup();
        let mut ends: HashMap<usize, usize> = HashMap::new();
        let mut waiting: Vec<Vec<usize>> = Vec::new();
        let mut next = wanted.iter().peekable();
        for (i, o) in ops.iter().enumerate() {
            if o.operator == "Q" {
                let d = places.depth[i];
                for at in waiting.get_mut(d).map(std::mem::take).unwrap_or_default() {
                    ends.insert(at, i);
                }
            }
            while let Some(&&at) = next.peek().filter(|&&&at| at == i) {
                let d = places.depth[at];
                if waiting.len() <= d {
                    waiting.resize(d + 1, Vec::new());
                }
                waiting[d].push(at);
                next.next();
            }
        }
        Scopes { ops, places, ends }
    }

    /// Where the scope of the maker at `at` ends: its `Q`, or the content's end.
    fn scope(&self, at: usize) -> usize {
        *self.ends.get(&at).unwrap_or(&self.ops.len())
    }

    /// Where the `Q` of the maker at `at`, made outside text, goes when it is carried with
    /// `held`, the objects drawn in its scope: after the last of them, where the depth comes
    /// back, outside text and in the marked content it was made in. None when it can't go
    /// with them: one isn't wholly inside it, or there is no such place.
    fn end(&self, at: usize, held: &[Obj]) -> Option<usize> {
        let (scope, depth) = (self.scope(at), self.places.depth[at]);
        if self.places.in_text[at] || held.is_empty() || held.iter().any(|o| o.last >= scope) {
            return None;
        }
        let last = held.iter().map(|o| o.last).max()?;
        let back = |j: &usize| self.places.depth[*j] == depth && !self.places.in_text[*j];
        let end = (last + 1..=scope).find(back)?;
        (self.places.marks[end] == self.places.marks[at]).then_some(end)
    }

    /// The move `d` (page user space) as the maker at `at` draws: in the transform there.
    fn moved(&self, at: usize, d: M) -> Option<M> {
        let ctm = self.places.ctm[at];
        Some(mul(mul(ctm, d), mx::inv(ctm)?))
    }
}

/// A clip that goes with an object when it moves alone ([`own_clips`]): its path's operators
/// from `from` to `to`, the one painting it, drawn in transform `ctm` (to page user space).
#[derive(Clone, Copy, Debug)]
pub(crate) struct OwnClip {
    pub from: usize,
    pub to: usize,
    pub ctm: M,
}

/// For each of objects `ks` of the page `parsed` reads, the clips it is drawn in that go
/// with it when it moves alone, by [`carried`]'s rule, the outermost first: a picture's crop
/// (`crop.rs`).
pub(crate) fn own_clips(parsed: &Parsed, ks: &[usize]) -> Vec<Vec<OwnClip>> {
    let clips = |o: &Obj| -> Vec<(usize, usize)> {
        let mut at: Vec<(usize, usize)> = (o.drawn.made.newest_first())
            .filter_map(|m| match m {
                Made::Clip(from, to) => Some((from, to)),
                _ => None,
            })
            .collect();
        at.reverse();
        at
    };
    let all: Vec<Vec<(usize, usize)>> = ks.iter().map(|&k| clips(&parsed.objs[k])).collect();
    if all.iter().all(Vec::is_empty) {
        return vec![Vec::new(); ks.len()];
    }
    let ops = &parsed.ops;
    let scopes = Scopes::of(ops, all.iter().flatten().map(|c| c.0));
    // How many operators before each draw something.
    let mut drawing = Vec::with_capacity(ops.len() + 1);
    let mut count = 0usize;
    for o in ops {
        drawing.push(count);
        count += usize::from(paints(parsed, o));
    }
    drawing.push(count);
    (ks.iter().zip(all))
        .map(|(&k, clips)| {
            let o = &parsed.objs[k];
            // Moved alone, what it draws itself is all that is moved.
            let own = drawing[o.last + 1] - drawing[o.first];
            (clips.into_iter())
                .filter(|&(at, _)| {
                    let scope = scopes.scope(at);
                    drawing[scope] - drawing[at] == own
                        && scopes.end(at, std::slice::from_ref(o)).is_some()
                        && scopes.moved(at, mx::ID).is_some()
                })
                .map(|(from, to)| OwnClip {
                    from,
                    to,
                    ctm: scopes.places.ctm[from],
                })
                .collect()
        })
        .collect()
}

/// Whether operator `o` draws something: paints a path, shows text, draws an XObject, a
/// shading or an inline picture.
fn paints(parsed: &Parsed, o: &Operation) -> bool {
    matches!(
        o.operator.as_str(),
        "S" | "s"
            | "f"
            | "F"
            | "f*"
            | "B"
            | "B*"
            | "b"
            | "b*"
            | "Do"
            | "sh"
            | "Tj"
            | "TJ"
            | "'"
            | "\""
            | "BI"
            | "EI"
    ) || parsed.inline.raw(&o.operator).is_some()
}

/// Whether two moves are one: the same but for what writing their numbers leaves.
fn same(a: M, b: M) -> bool {
    (a.iter().zip(&b).enumerate())
        .all(|(i, (x, y))| (x - y).abs() <= if i < 4 { 1e-5 } else { 1e-3 })
}

/// Whether `gs` operator `o` sets a soft mask.
fn masks(o: &Operation, gstates: &GStates) -> bool {
    let Some(Object::Name(n)) = o.operands.first() else {
        return false;
    };
    gstates(n)
        .and_then(|d| d.get(b"SMask").ok().cloned())
        .is_some_and(|m| !matches!(m, Object::Name(ref nm) if nm == b"None"))
}

/// The clips and soft masks to carry with objects `objs` of the page `parsed` reads (in its
/// order), moved by `ds` (page user space); `owner` says which of them each operator is
/// ([`crate::Pdf::pick_all`]). Second, for each object, which of them it is inside.
pub(crate) fn carried(
    parsed: &Parsed,
    objs: &[Obj],
    owner: &[Option<usize>],
    ds: &[M],
    gstates: &GStates,
) -> (Vec<Carried>, Vec<Option<usize>>) {
    let ops = &parsed.ops;
    // Where each object's clips and soft masks start, the outermost first.
    let makers: Vec<Vec<usize>> = (objs.iter())
        .map(|o| {
            let mut at: Vec<usize> = (o.drawn.made.newest_first())
                .filter_map(|m| match m {
                    Made::Clip(from, _) => Some(from),
                    Made::Op(i) if ops[i].operator == "gs" && masks(&ops[i], gstates) => Some(i),
                    _ => None,
                })
                .collect();
            at.reverse();
            at
        })
        .collect();
    let none = (Vec::new(), vec![None; objs.len()]);
    if makers.iter().all(Vec::is_empty) {
        return none;
    }
    let scopes = Scopes::of(ops, makers.iter().flatten().copied());
    // How many operators before each draw what isn't moved.
    let mut unmoved = Vec::with_capacity(ops.len() + 1);
    let mut count = 0usize;
    for (i, o) in ops.iter().enumerate() {
        unmoved.push(count);
        count += usize::from(owner[i].is_none() && paints(parsed, o));
    }
    unmoved.push(count);
    // Whether the maker at `at` can go with the objects it holds, and how.
    let mut verdicts: HashMap<usize, Option<Carried>> = HashMap::new();
    let mut verdict = |at: usize| -> Option<Carried> {
        *verdicts.entry(at).or_insert_with(|| {
            let scope = scopes.scope(at);
            if unmoved[scope] != unmoved[at] {
                return None;
            }
            // The moved objects in its scope, all moved by one move.
            let from = objs.partition_point(|o| o.first < at);
            let upto = objs.partition_point(|o| o.first < scope);
            let d = *ds.get(from).filter(|_| upto > from)?;
            if !(from..upto).all(|k| same(ds[k], d)) {
                return None;
            }
            let end = scopes.end(at, &objs[from..upto])?;
            Some(Carried {
                at,
                end,
                d,
                m: scopes.moved(at, d)?,
            })
        })
    };
    let mut inside = vec![None; objs.len()];
    let mut out: Vec<Carried> = Vec::new();
    for (k, at) in makers.iter().enumerate() {
        // The outermost that can go: those inside it go with it.
        let Some(c) = at.iter().find_map(|&at| verdict(at)) else {
            continue;
        };
        let n = match out.iter().position(|o| o.at == c.at) {
            Some(n) => n,
            None => {
                out.push(c);
                out.len() - 1
            }
        };
        inside[k] = Some(n);
    }
    // Two never overlap (the scope of one an object is in holds any other it is in); if
    // they did, neither goes.
    let mut sorted: Vec<&Carried> = out.iter().collect();
    sorted.sort_by_key(|c| c.at);
    if sorted.windows(2).any(|w| w[1].at < w[0].end) {
        return none;
    }
    (out, inside)
}
