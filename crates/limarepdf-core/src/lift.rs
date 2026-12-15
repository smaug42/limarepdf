//! An object of a page drawn again elsewhere in the page's content, looking as it did
//! (#237's groundwork): the state it is drawn in, as the page's reading keeps it
//! ([`Drawn`]), written out again where it goes, then its own drawing.
//!
//! The parser keeps, for each object, the operators in effect where it is drawn that made
//! its state ([`Made`]: transforms, clips, `gs`, colours, the lines' and the text's style,
//! in the order they came), the marked content open round it, and whether a clip made by
//! text is in effect. Each is a [`Chain`] shared with every other state made from the same
//! one, so keeping them costs a link for each operator, not a copy for each object.
//!
//! Drawn again from the page's default state (the content's start, or its end once its
//! `q`s are closed), an object's operators are written again inside `q … Q`. From a place
//! inside the content ([`Place`]), only those the place hasn't got are, and the parts of
//! the state the place set otherwise are put back as the object had them; a place where
//! more than that differs (a transform, a clip or a `gs` the object isn't drawn in) doesn't
//! fit it ([`fits`]).

use crate::edit::{line_whole, op, r};
use crate::objects::{Obj, ObjectKind, Parsed};
use anyhow::{anyhow, bail};
use lopdf::content::Operation;
use lopdf::{Dictionary, Object};
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

/// A list shared by the states made from one another: each state's own items pushed on the
/// one it was made from, so that keeping a state (at `q`, or for each object) copies nothing.
/// An item pushed as an anchor is one that a state made from another can't take back
/// (a transform, a clip, a `gs`): each link knows the nearest ([`Chain::anchor`]).
pub(crate) struct Chain<T>(Option<Arc<Link<T>>>);

struct Link<T> {
    item: T,
    before: Chain<T>,
    /// The nearest anchor below this link ([`Chain::key`]), or [`SELF`] when it is one.
    anchor: usize,
}

/// A link's [`Link::anchor`] when it is an anchor itself.
const SELF: usize = usize::MAX;

impl<T> Clone for Chain<T> {
    fn clone(&self) -> Self {
        Chain(self.0.clone())
    }
}

impl<T> Default for Chain<T> {
    fn default() -> Self {
        Chain(None)
    }
}

impl<T> Drop for Chain<T> {
    // A link at a time: a long chain dropped as links inside links would run out of stack.
    fn drop(&mut self) {
        let mut next = self.0.take();
        while let Some(link) = next {
            next = match Arc::try_unwrap(link) {
                Ok(mut l) => l.before.0.take(),
                Err(_) => None,
            };
        }
    }
}

impl<T: Copy + fmt::Debug> fmt::Debug for Chain<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.newest_first()).finish()
    }
}

impl<T: Copy> Chain<T> {
    /// Push `item`, an anchor or not ([`Chain`]).
    pub(crate) fn push(&mut self, item: T, anchor: bool) {
        let before = std::mem::take(self);
        let anchor = if anchor { SELF } else { before.anchor() };
        *self = Chain(Some(Arc::new(Link {
            item,
            before,
            anchor,
        })));
    }

    /// The chain at its nearest anchor ([`Chain::key`]): itself when its newest item is
    /// one; the empty chain's when none is.
    pub(crate) fn anchor(&self) -> usize {
        match self.0.as_deref() {
            None => 0,
            Some(l) if l.anchor == SELF => self.key(),
            Some(l) => l.anchor,
        }
    }

    /// The chain without its newest item.
    pub(crate) fn pop(&mut self) {
        if let Some(l) = self.0.take() {
            *self = l.before.clone();
        }
    }

    /// The items, the newest first.
    pub(crate) fn newest_first(&self) -> impl Iterator<Item = T> + '_ {
        self.links().map(|(item, _)| item)
    }

    /// Each item, the newest first, with the chain it was pushed on.
    fn links(&self) -> impl Iterator<Item = (T, &Chain<T>)> + '_ {
        let mut at = self;
        std::iter::from_fn(move || {
            let l = at.0.as_deref()?;
            at = &l.before;
            Some((l.item, &l.before))
        })
    }

    /// Which chain this is: two are the same when one was copied from the other.
    fn key(&self) -> usize {
        self.0.as_ref().map_or(0, |l| Arc::as_ptr(l) as usize)
    }

    /// The items pushed on `base` to make this chain, the oldest first; None when it wasn't
    /// made from `base`.
    pub(crate) fn since(&self, base: &Chain<T>) -> Option<Vec<T>> {
        let mut out = Vec::new();
        let mut at = self;
        while at.key() != base.key() {
            let l = at.0.as_deref()?;
            out.push(l.item);
            at = &l.before;
        }
        out.reverse();
        Some(out)
    }
}

/// An operator in effect that made the state something is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Made {
    /// Operator `.0`, a `cm` or a `gs`: an anchor ([`Chain`]).
    Op(usize),
    /// Operator `.0`, one that sets a part of the state another setter can put back (a
    /// colour, the lines' or the text's style), or `TD` (for its leading) or `"` (for its
    /// spacing).
    Set(usize),
    /// A clip: the path's operators from `.0` to `.1`, the one painting it (`W` or `W*`
    /// among them), drawn again with `n`. An anchor.
    Clip(usize, usize),
}

impl Made {
    /// The maker of the state that operator `i` of `ops` is, as the page's reading keeps it
    /// (only those [`crate::objects`] lists as making it).
    pub(crate) fn op(ops: &[Operation], i: usize) -> Made {
        match ops[i].operator.as_str() {
            "cm" | "gs" => Made::Op(i),
            _ => Made::Set(i),
        }
    }

    /// Whether a state made from another can't take it back.
    pub(crate) fn anchors(self) -> bool {
        !matches!(self, Made::Set(_))
    }
}

/// The states chain `x` was made from, itself among them, to tell quickly whether another
/// chain was made from one of them.
pub(crate) struct Ancestry(HashSet<usize>);

impl Ancestry {
    pub(crate) fn of(x: &Chain<Made>) -> Ancestry {
        let made_from = x.links().map(|(_, before)| before.key());
        Ancestry(made_from.chain([x.key()]).collect())
    }
}

/// The state an object is drawn in, as the page's reading keeps it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Drawn {
    pub made: Chain<Made>,
    /// The marked content open round it: each `BMC` or `BDC`, by its index.
    pub marks: Chain<usize>,
    /// A clip made by text (`Tr` 4 to 7) is in effect.
    pub text_clip: bool,
    /// What is drawn shows what is under it: drawn with an alpha below 1, a blend mode or a
    /// soft mask, or a picture with a mask of its own. Not needed to draw it again; read
    /// with it for what it covers ([`crate::PageObject::see_through`]).
    pub see_through: bool,
}

/// A place in a page's content where something can be drawn: outside text objects and
/// paths, before operator `at`, in the state `drawn`, `depth` `q`s open.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub at: usize,
    pub drawn: Drawn,
    pub depth: usize,
}

/// A part of the state a setter sets, as a later setter of it replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Width,
    Cap,
    Join,
    Miter,
    Dash,
    Intent,
    Flat,
    Fill,
    Stroke,
    Font,
    Tc,
    Tw,
    Tz,
    Tl,
    Ts,
    Tr,
}

/// The parts of the state set by each key of a `gs`'s dictionary that one of them stands for.
const GS_PARTS: [(&[u8], Part); 8] = [
    (b"LW", Part::Width),
    (b"LC", Part::Cap),
    (b"LJ", Part::Join),
    (b"ML", Part::Miter),
    (b"D", Part::Dash),
    (b"RI", Part::Intent),
    (b"FL", Part::Flat),
    (b"Font", Part::Font),
];

/// The page's graphics state dictionaries, by name (its `/ExtGState` resources).
pub(crate) type GStates<'a> = dyn Fn(&[u8]) -> Option<Dictionary> + 'a;

/// The dictionary of the `gs` that `o` is.
fn gs_dict(o: &Operation, gstates: &GStates) -> Option<Dictionary> {
    match o.operands.first() {
        Some(Object::Name(n)) => gstates(n),
        _ => None,
    }
}

/// The parts of the state operator `o` sets, other than a transform or a clip; for a `gs`,
/// those its dictionary sets that a setter sets too.
fn parts(o: &Operation, gstates: &GStates) -> Vec<Part> {
    use Part::*;
    match o.operator.as_str() {
        "w" => vec![Width],
        "J" => vec![Cap],
        "j" => vec![Join],
        "M" => vec![Miter],
        "d" => vec![Dash],
        "ri" => vec![Intent],
        "i" => vec![Flat],
        "g" | "rg" | "k" | "cs" | "sc" | "scn" => vec![Fill],
        "G" | "RG" | "K" | "CS" | "SC" | "SCN" => vec![Stroke],
        "Tf" => vec![Font],
        "Tc" => vec![Tc],
        "Tw" => vec![Tw],
        "Tz" => vec![Tz],
        "TL" | "TD" => vec![Tl],
        "Ts" => vec![Ts],
        "Tr" => vec![Tr],
        "\"" => vec![Tw, Tc],
        "gs" => gs_dict(o, gstates).map_or_else(Vec::new, |d| {
            (GS_PARTS.iter())
                .filter(|(k, _)| d.has(k))
                .map(|&(_, p)| p)
                .collect()
        }),
        _ => Vec::new(),
    }
}

/// What a state's maker draws again: the operator itself, or for `TD` and `"` the parts of
/// the state they set.
fn again(ops: &[Operation], m: Made) -> Vec<Operation> {
    match m {
        Made::Op(i) | Made::Set(i) => {
            let o = &ops[i];
            let num = |k: usize| o.operands.get(k).and_then(|x| x.as_float().ok());
            match o.operator.as_str() {
                "TD" => vec![op("TL", vec![r(-num(1).unwrap_or(0.0))])],
                "\"" => vec![
                    op("Tw", vec![r(num(0).unwrap_or(0.0))]),
                    op("Tc", vec![r(num(1).unwrap_or(0.0))]),
                ],
                _ => vec![o.clone()],
            }
        }
        Made::Clip(from, to) => {
            let mut out: Vec<Operation> = ops[from..to].to_vec();
            out.push(op("n", vec![]));
            out
        }
    }
}

/// Part `p` as the state `made` has it, written again: what set it last there, else its
/// default.
fn part_again(
    ops: &[Operation],
    made: &Chain<Made>,
    p: Part,
    gstates: &GStates,
) -> anyhow::Result<Vec<Operation>> {
    let setters = || {
        made.newest_first().filter_map(|m| match m {
            Made::Op(i) | Made::Set(i) => Some(i),
            Made::Clip(..) => None,
        })
    };
    let last = setters().find(|&i| parts(&ops[i], gstates).contains(&p));
    // A colour is its colour space and the colour set in it; a `cs` alone sets its first.
    if let (Part::Fill | Part::Stroke, Some(i)) = (p, last) {
        let space: &[&str] = match p {
            Part::Fill => &["g", "rg", "k", "cs"],
            _ => &["G", "RG", "K", "CS"],
        };
        if space.contains(&ops[i].operator.as_str()) {
            return Ok(vec![ops[i].clone()]);
        }
        let set_in = setters().find(|&j| j < i && space.contains(&ops[j].operator.as_str()));
        let space_again = match set_in {
            Some(j) => ops[j].clone(),
            None => op(space[3], vec![Object::Name(b"DeviceGray".to_vec())]),
        };
        return Ok(vec![space_again, ops[i].clone()]);
    }
    let Some(i) = last else {
        return Ok(default(p).into_iter().collect());
    };
    let o = &ops[i];
    if o.operator != "gs" {
        return Ok(again(ops, Made::Set(i)));
    }
    // Set by a `gs`: the value its dictionary gives, by the setter of that part.
    let d = gs_dict(o, gstates).ok_or_else(|| anyhow!("a graphics state can't be read"))?;
    let (key, name): (&[u8], &str) = match p {
        Part::Width => (b"LW", "w"),
        Part::Cap => (b"LC", "J"),
        Part::Join => (b"LJ", "j"),
        Part::Miter => (b"ML", "M"),
        Part::Intent => (b"RI", "ri"),
        Part::Flat => (b"FL", "i"),
        Part::Dash => {
            let v = d.get(b"D").ok().and_then(|v| v.as_array().ok());
            return match v.map(|v| &v[..]) {
                Some([array, phase]) => Ok(vec![op("d", vec![array.clone(), phase.clone()])]),
                _ => Ok(default(p).into_iter().collect()),
            };
        }
        _ => bail!("text whose font a graphics state sets can't be drawn again elsewhere"),
    };
    Ok(match d.get(key) {
        Ok(v) => vec![op(name, vec![v.clone()])],
        Err(_) => default(p).into_iter().collect(),
    })
}

/// Whether operator `o` sets a colour that is a pattern: an `scn` or `SCN` naming one.
pub(crate) fn names_pattern(o: &Operation) -> bool {
    let named = matches!(o.operands.last(), Some(Object::Name(_)));
    named && matches!(o.operator.as_str(), "scn" | "SCN")
}

/// The fill and the stroke of the state `made` that are patterns, each written again as
/// it has them: its colour space, then the colour set in it.
pub(crate) fn patterns_again(
    ops: &[Operation],
    made: &Chain<Made>,
    gstates: &GStates,
) -> Vec<Operation> {
    let mut out = Vec::new();
    for p in [Part::Fill, Part::Stroke] {
        let set = part_again(ops, made, p, gstates).unwrap_or_default();
        if set.last().is_some_and(names_pattern) {
            out.extend(set);
        }
    }
    out
}

/// Part `p` as the page's default state has it; a font, none.
fn default(p: Part) -> Option<Operation> {
    use Part::*;
    let num = |name: &str, v: f32| Some(op(name, vec![r(v)]));
    match p {
        Width => num("w", 1.0),
        Cap => num("J", 0.0),
        Join => num("j", 0.0),
        Miter => num("M", 10.0),
        Dash => Some(op("d", vec![Object::Array(vec![]), r(0.0)])),
        Intent => {
            let name = Object::Name(b"RelativeColorimetric".to_vec());
            Some(op("ri", vec![name]))
        }
        Flat => num("i", 1.0),
        Fill => num("g", 0.0),
        Stroke => num("G", 0.0),
        Font => None,
        Tc => num("Tc", 0.0),
        Tw => num("Tw", 0.0),
        Tz => num("Tz", 100.0),
        Tl => num("TL", 0.0),
        Ts => num("Ts", 0.0),
        Tr => num("Tr", 0.0),
    }
}

/// What made state `x` that place `at`'s state hasn't got, the oldest first, and what made
/// the state at `at` otherwise (parts of the state set otherwise); None when `at` has more
/// than that of its own (a transform, a clip or a `gs` not in `x`).
fn beyond(x: &Chain<Made>, at: &Chain<Made>) -> Option<(Vec<Made>, Vec<Made>)> {
    let ours = Ancestry::of(x);
    // Back along the place's chain to the first state both were made from.
    let mut own = Vec::new();
    let mut c = at;
    while !ours.0.contains(&c.key()) {
        let l = c.0.as_deref()?;
        if l.item.anchors() {
            return None;
        }
        own.push(l.item);
        c = &l.before;
    }
    Some((x.since(c)?, own))
}

/// Whether what is drawn in `x` (made from the states `ours`, [`Ancestry::of`] its
/// `made`) can be drawn again at place `at` ([`drawn_again`]): no clip made by text in
/// either, the marked content open there open round it, and nothing making the state
/// there that isn't making its but colours and styles (the place's nearest anchor one of
/// its states).
pub(crate) fn fits(x: &Drawn, ours: &Ancestry, at: &Place) -> bool {
    !x.text_clip
        && !at.drawn.text_clip
        && ours.0.contains(&at.drawn.made.anchor())
        && x.marks.since(&at.drawn.marks).is_some()
}

/// Whether object `obj` can be drawn again elsewhere: not where text clips it, and not
/// text that clips what follows it (`Tr` 4 to 7).
pub(crate) fn liftable(obj: &Obj) -> anyhow::Result<()> {
    liftable_to(obj, "put in front or behind")
}

/// [`liftable`], saying that it can't be `done` (put in front or behind, copied) when not.
pub(crate) fn liftable_to(obj: &Obj, done: &str) -> anyhow::Result<()> {
    if obj.drawn.text_clip {
        bail!("it is drawn inside a clip made by text, so it can't be {done}");
    }
    if (obj.text.iter()).any(|t| t.runs.iter().any(|r| r.state.tr >= 4)) {
        bail!("this text clips what is drawn after it, so it can't be {done}");
    }
    if obj.inline {
        bail!("an inline image can't be {done}");
    }
    Ok(())
}

/// Objects `objs` of the page `parsed` reads, in the page's order, drawn again from place
/// `from`, or from the page's default state: each in `q … Q` from the state it was drawn in
/// ([`Drawn`]), inside the marked content open round it that `from` hasn't got (once round
/// those next to each other that share it). `gstates` gives the page's graphics state
/// dictionaries by name.
pub(crate) fn drawn_again(
    parsed: &Parsed,
    objs: &[&Obj],
    from: Option<&Place>,
    gstates: &GStates,
) -> anyhow::Result<Vec<Operation>> {
    let ops = &parsed.ops;
    let none = Drawn::default();
    let base = from.map_or(&none, |p| &p.drawn);
    let mut out = Vec::new();
    // The marked content opened here, the outermost first.
    let mut open: Vec<usize> = Vec::new();
    for obj in objs {
        liftable(obj)?;
        let unfit = || anyhow!("the object can't be drawn again there");
        let marks = obj.drawn.marks.since(&base.marks).ok_or_else(unfit)?;
        let (made, own) = beyond(&obj.drawn.made, &base.made).ok_or_else(unfit)?;
        let shared = (open.iter().zip(&marks))
            .take_while(|(a, b)| a == b)
            .count();
        for _ in shared..open.len() {
            out.push(op("EMC", vec![]));
        }
        open.truncate(shared);
        for &m in &marks[shared..] {
            out.push(ops[m].clone());
            open.push(m);
        }
        out.push(op("q", vec![]));
        for &m in &made {
            out.extend(again(ops, m));
        }
        // What the place set otherwise, as the object had it, unless drawn again above.
        let set = |m: &Made| match *m {
            Made::Op(i) | Made::Set(i) => parts(&ops[i], gstates),
            Made::Clip(..) => Vec::new(),
        };
        let made_sets: Vec<Part> = made.iter().flat_map(set).collect();
        let mut reset: Vec<Part> = Vec::new();
        for p in own.iter().flat_map(set) {
            if !reset.contains(&p) && !made_sets.contains(&p) {
                reset.push(p);
            }
        }
        for p in reset {
            out.extend(part_again(ops, &obj.drawn.made, p, gstates)?);
        }
        match obj.kind {
            ObjectKind::Text => {
                out.push(op("BT", vec![]));
                out.extend(line_whole(ops, obj).0);
                out.push(op("ET", vec![]));
            }
            _ => out.extend(ops[obj.first..=obj.last].iter().cloned()),
        }
        out.push(op("Q", vec![]));
    }
    for _ in &open {
        out.push(op("EMC", vec![]));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_tells_what_was_pushed_since_a_state_it_was_made_from() {
        let mut a: Chain<usize> = Chain::default();
        a.push(1, true);
        a.push(2, true);
        let kept = a.clone();
        a.push(3, true);
        a.push(4, true);
        assert_eq!(a.since(&kept), Some(vec![3, 4]));
        assert_eq!(a.since(&Chain::default()), Some(vec![1, 2, 3, 4]));
        assert_eq!(kept.since(&a), None);
        // Made alike, but not from it.
        let mut b: Chain<usize> = Chain::default();
        b.push(1, true);
        b.push(2, true);
        assert_eq!(a.since(&b), None);
        a.pop();
        a.pop();
        assert_eq!(a.since(&kept), Some(vec![]));
        assert_eq!(a.newest_first().collect::<Vec<_>>(), vec![2, 1]);
    }

    #[test]
    fn a_chain_knows_its_nearest_anchor() {
        let mut a: Chain<usize> = Chain::default();
        a.push(1, false);
        assert_eq!(a.anchor(), 0, "none: the empty chain's");
        a.push(2, true);
        let at = a.clone();
        a.push(3, false);
        a.push(4, false);
        assert_eq!(a.anchor(), at.key());
        assert_eq!(at.anchor(), at.key());
    }

    #[test]
    fn a_long_chain_is_dropped_without_running_out_of_stack() {
        let mut a: Chain<usize> = Chain::default();
        for i in 0..2_000_000 {
            a.push(i, i % 3 == 0);
        }
        drop(a);
    }
}
