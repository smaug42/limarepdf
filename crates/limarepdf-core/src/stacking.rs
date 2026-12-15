//! The stacking order of a page's objects (#237): Bring to front, Bring forward, Send
//! backward and Send to back, as Word's and PowerPoint's Arrange have them.
//!
//! The objects (with their lines' underlines and strike-throughs) are taken out as Delete
//! takes them (`Pdf::without_objects`: what follows stays as it was drawn) and drawn again
//! elsewhere in the page's content from the state they were drawn in (`lift.rs`), in their
//! order: to the front at the content's end, to the back at its start or, on a page with a
//! background (a picture or filled shape covering most of it, such as a scan), just in front
//! of it, so a shape sent back isn't lost behind the scan. One step forward or backward goes
//! past the next object above or below that they overlap, into the first stretch between
//! objects there with a place their state can be drawn from ([`lift::fits`]), at its
//! outermost; objects they don't overlap may be passed on the way, which changes nothing
//! that shows. Marked content holding only them goes with them, as does marked content
//! inside a line; other marked content round them is opened again round them, but not a tag
//! for reading (a structure element's `MCID`, or text attached to letters), which would then
//! mark two places: that is refused, as is marked content that a line's start or end splits.
//! The new content is read back before it is kept: the same objects, in the order meant, or
//! nothing changes.

use crate::edit::{closed, encoded};
use crate::lift::{self, Place};
use crate::objects::{Obj, ObjectKind, Parsed};
use crate::{Pdf, Result};
use anyhow::bail;
use lopdf::content::Operation;
use lopdf::{Dictionary, Object, ObjectId, Stream};
use std::collections::{HashMap, HashSet};

/// Where objects go in the stacking order of their page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Order {
    /// In front of everything else.
    Front,
    /// In front of the next object above that they overlap.
    Forward,
    /// Behind the next object below that they overlap.
    Backward,
    /// Behind everything else but the page's background.
    Back,
}

/// Where in the page's content the objects are drawn again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dest {
    /// Before everything.
    Start,
    /// At place `.0` of the content's places ([`Parsed::places`]).
    At(usize),
    /// After everything, the content's state closed first.
    End,
}

/// What is refused for a line sharing a tag for reading with other text (#237's Q1).
const SHARED_TAG: &str = "this line shares its tag for screen readers with other text on \
                          the page, so it can't be put in front or behind on its own";

/// What is refused for a line marked in part together with the text before or after it.
const PART_TAG: &str = "part of this line is marked together with the text before or after \
                        it, so it can't be put in front or behind on its own";

/// Of a background: the share of the page it covers, at least.
const BACKGROUND: f32 = 0.8;

/// Whether boxes `a` and `b` overlap (more than touch).
fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn area(b: [f32; 4]) -> f32 {
    (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0)
}

/// Whether marked content `o` (a `BMC` or `BDC`, with the page's property lists
/// `properties`) is a tag for reading: a structure element's (an `MCID`) or one attaching
/// text to letters (`ActualText`).
fn reads(o: &Operation, properties: &dyn Fn(&[u8]) -> Option<Dictionary>) -> bool {
    let tagged = |d: &Dictionary| d.has(b"MCID") || d.has(b"ActualText");
    match o.operands.get(1) {
        Some(Object::Dictionary(d)) => tagged(d),
        Some(Object::Name(n)) => properties(n).is_some_and(|d| tagged(&d)),
        _ => false,
    }
}

/// Each `BMC` or `BDC` of `ops` and the `EMC` closing it (the operators' end when none does).
fn mark_ends(ops: &[Operation]) -> HashMap<usize, usize> {
    let (mut out, mut open) = (HashMap::new(), Vec::new());
    for (i, o) in ops.iter().enumerate() {
        match o.operator.as_str() {
            "BMC" | "BDC" => open.push(i),
            "EMC" => {
                if let Some(m) = open.pop() {
                    out.insert(m, i);
                }
            }
            _ => {}
        }
    }
    out.extend(open.into_iter().map(|m| (m, ops.len())));
    out
}

/// A page restacked ([`Pdf::restack`]): its new content, and the ids the objects moved
/// have in it, in the order they were given.
struct Restacked {
    page: ObjectId,
    bytes: Vec<u8>,
    now: Vec<usize>,
}

/// The objects to move and how they sit in the page that `parsed` reads.
struct Moving<'a> {
    parsed: &'a Parsed,
    /// Their ids, ascending, with their lines' decorations.
    ids: Vec<usize>,
    /// The states each was made from ([`lift::Ancestry`]), in the order of `ids`.
    made_from: Vec<lift::Ancestry>,
    /// The marked content that holds only them, which goes with them: each opener and the
    /// `EMC` closing it.
    whole: HashSet<usize>,
    /// The marked content round them holding other objects too that is a tag for reading.
    shared: HashSet<usize>,
    /// Where each object that stays starts (its first operator), ascending.
    starts: Vec<usize>,
    page_area: f32,
}

impl Moving<'_> {
    fn obj(&self, j: usize) -> &Obj {
        &self.parsed.objs[j]
    }

    fn is_moved(&self, j: usize) -> bool {
        self.ids.binary_search(&j).is_ok()
    }

    /// Whether object `j` stays and shows (invisible text doesn't): what the objects are
    /// put in front of or behind.
    fn other(&self, j: usize) -> bool {
        !self.is_moved(j) && !self.obj(j).text.as_ref().is_some_and(|t| t.hidden)
    }

    /// Whether object `j` is a background: a picture or filled shape covering most of the
    /// page.
    fn background(&self, j: usize) -> bool {
        let o = self.obj(j);
        let filled = o.kind == ObjectKind::Image || o.path.as_ref().is_some_and(|p| p.fill);
        filled && area(o.bbox) >= BACKGROUND * self.page_area
    }

    /// Whether object `j` overlaps a moved one drawn before it (`after`), or after it.
    fn over(&self, j: usize, after: bool) -> bool {
        let b = self.obj(j).bbox;
        (self.ids.iter())
            .filter(|&&m| if after { m < j } else { m > j })
            .any(|&m| overlap(self.obj(m).bbox, b))
    }

    /// Whether every moved object can be drawn again at place `p`: it fits them
    /// ([`lift::fits`]), isn't inside marked content that goes with them, and opens again
    /// round them no tag for reading that holds other objects too.
    fn fits(&self, p: &Place) -> bool {
        let mut open = p.drawn.marks.newest_first();
        let inside = open.any(|m| self.whole.contains(&m));
        !inside
            && (self.ids.iter().zip(&self.made_from)).all(|(&m, from)| {
                let d = &self.obj(m).drawn;
                lift::fits(d, from, p)
                    && (d.marks.since(&p.drawn.marks))
                        .is_some_and(|extra| extra.iter().all(|e| !self.shared.contains(e)))
            })
    }

    /// Where they are drawn again between operators `from` and `to` (both included): in the
    /// first stretch between the objects that stay, going on from `from` (`forward`) or back
    /// from `to`, that has places where they fit, the outermost of those (the fewest `q`s
    /// open), the earliest of those; None where none fits.
    fn pick(&self, from: usize, to: usize, forward: bool) -> Option<usize> {
        let places = &self.parsed.places;
        let lo = places.partition_point(|p| p.at < from);
        let hi = places.partition_point(|p| p.at <= to);
        // Which stretch a place is in: how many objects start before it.
        let stretch = |k: usize| self.starts.partition_point(|&s| s < places[k].at);
        let mut ks = lo..hi.max(lo);
        let mut next = || if forward { ks.next() } else { ks.next_back() };
        let mut best: Option<usize> = None;
        while let Some(k) = next() {
            if best.is_some_and(|b| stretch(b) != stretch(k)) {
                break;
            }
            if self.fits(&places[k]) {
                let key = |k: usize| (places[k].depth, k);
                best = Some(best.map_or(k, |b| if key(k) < key(b) { k } else { b }));
            }
        }
        best
    }

    /// Where `order` puts them; None when they are there already.
    fn dest(&self, order: Order) -> Result<Option<Dest>> {
        let n = self.parsed.objs.len();
        let others: Vec<usize> = (0..n).filter(|&j| self.other(j)).collect();
        // The last background drawn before operator `at`, what nothing goes behind.
        let wall = |at: usize| {
            (others.iter().rev())
                .find(|&&j| self.obj(j).last < at && self.background(j))
                .map(|&j| self.obj(j).last + 1)
        };
        let behind = "it can't go further back on this page without going behind its background";
        Ok(Some(match order {
            Order::Front => match others.iter().any(|&j| self.over(j, true)) {
                true => Dest::End,
                false => return Ok(None),
            },
            Order::Forward => {
                let Some(&y) = others.iter().find(|&&j| self.over(j, true)) else {
                    return Ok(None);
                };
                match self.pick(self.obj(y).last + 1, usize::MAX, true) {
                    Some(k) => Dest::At(k),
                    None => Dest::End,
                }
            }
            Order::Back => {
                let below = |&&j: &&usize| self.over(j, false) && !self.background(j);
                let Some(&f) = others.iter().find(below) else {
                    return Ok(None);
                };
                let to = self.obj(f).first;
                match wall(to) {
                    None => Dest::Start,
                    Some(from) => match self.pick(from, to, true) {
                        Some(k) => Dest::At(k),
                        None => bail!(behind),
                    },
                }
            }
            Order::Backward => {
                let Some(&y) = others.iter().rev().find(|&&j| self.over(j, false)) else {
                    return Ok(None);
                };
                if self.background(y) {
                    return Ok(None);
                }
                let to = self.obj(y).first;
                let from = wall(to);
                match (self.pick(from.unwrap_or(0), to, false), from) {
                    (Some(k), _) => Dest::At(k),
                    (None, None) => Dest::Start,
                    (None, Some(_)) => bail!(behind),
                }
            }
        }))
    }

    /// The page's objects' ids in the order they are drawn once moved to `dest`.
    fn order_at(&self, dest: Dest) -> Vec<usize> {
        let n = self.parsed.objs.len();
        let before = |j: usize| match dest {
            Dest::Start => false,
            Dest::End => true,
            Dest::At(k) => self.obj(j).first < self.parsed.places[k].at,
        };
        let stays = (0..n).filter(|&j| !self.is_moved(j));
        let (mut out, after): (Vec<usize>, Vec<usize>) = stays.partition(|&j| before(j));
        out.extend(&self.ids);
        out.extend(after);
        out
    }
}

impl Pdf {
    /// Put objects `ids` of page `page_index` (0-based, as [`Pdf::page_objects`] numbers
    /// them) in front of the others or behind them, as `order` says, keeping their order and
    /// every object's look: the ids they have afterwards, in the order given; None when they
    /// are there already, the document unchanged. A line's underlines and strike-throughs go
    /// with it. Refused, nothing changed, for a line sharing its tag for screen readers with
    /// other text, for what a clip made by text clips, and where the page would read
    /// otherwise afterwards.
    pub fn restack(
        &mut self,
        page_index: usize,
        ids: &[usize],
        order: Order,
    ) -> Result<Option<Vec<usize>>> {
        let Some(r) = self.restacked_content(page_index, ids, order)? else {
            return Ok(None);
        };
        let id = self.doc.add_object(Stream::new(Dictionary::new(), r.bytes));
        (self.doc.get_dictionary_mut(r.page)?).set("Contents", Object::Reference(id));
        Ok(Some(r.now))
    }

    /// The ids [`Pdf::restack`] would give objects `ids`, the document unchanged: None when
    /// they are where `order` puts them already.
    pub fn restacked(
        &self,
        page_index: usize,
        ids: &[usize],
        order: Order,
    ) -> Result<Option<Vec<usize>>> {
        let found = self.restacked_content(page_index, ids, order)?;
        Ok(found.map(|r| r.now))
    }

    /// What [`Pdf::restack`] gives the page.
    fn restacked_content(
        &self,
        page_index: usize,
        ids: &[usize],
        order: Order,
    ) -> Result<Option<Restacked>> {
        let page = self.page_id_at(page_index)?;
        let parsed = self.parse_placed(page)?;
        if parsed.ops.iter().any(|o| o.operator == "BI") {
            bail!("this page has an inline image that cannot be preserved on rewrite; editing the page is disabled");
        }
        let moving = self.moving(page, &parsed, ids)?;
        let Some(dest) = moving.dest(order)? else {
            return Ok(None);
        };
        let now = moving.order_at(dest);
        if now.iter().enumerate().all(|(k, &j)| k == j) {
            return Ok(None);
        }
        let bytes = self.moved_content(page, &moving, dest)?;
        // Read back as the page will be: the same objects, in the order meant.
        let back = self.parse_as_page(page, &bytes)?;
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.05);
        let text = |o: &Obj| o.text.as_ref().map(|t| t.text.clone());
        let same = back.objs.len() == now.len()
            && (back.objs.iter().zip(&now)).all(|(b, &j)| {
                let a = &parsed.objs[j];
                a.kind == b.kind && near(a.bbox, b.bbox) && text(a) == text(b)
            });
        if !same {
            bail!("putting it in front or behind would change how the page reads, so nothing was changed");
        }
        let at: HashMap<usize, usize> = now.iter().enumerate().map(|(k, &j)| (j, k)).collect();
        let now = ids.iter().map(|j| at[j]).collect();
        Ok(Some(Restacked { page, bytes, now }))
    }

    /// Objects `ids` of page `page` (read as `parsed`) with their lines' decorations, ready
    /// to move: each one that can be drawn again elsewhere ([`lift::liftable`]), and the
    /// marked content round them sorted.
    fn moving<'a>(&self, page: ObjectId, parsed: &'a Parsed, ids: &[usize]) -> Result<Moving<'a>> {
        let mut all = Self::with_decorations(parsed, ids);
        all.sort_unstable();
        all.dedup();
        Self::pick_all(parsed, all.iter().copied())?;
        for &m in &all {
            lift::liftable(&parsed.objs[m])?;
        }
        let res = self.resolved_dict(self.inherited(page, b"Resources").as_ref());
        let props = self.resolved_dict(res.get(b"Properties").ok());
        let properties = |n: &[u8]| {
            let (_, o) = self.doc.dereference(props.get(n).ok()?).ok()?;
            o.as_dict().ok().cloned()
        };
        let ends = mark_ends(&parsed.ops);
        let (mut whole, mut shared) = (HashSet::new(), HashSet::new());
        let opened: HashSet<usize> = (all.iter())
            .flat_map(|&m| parsed.objs[m].drawn.marks.newest_first())
            .collect();
        for m in opened {
            let end = ends.get(&m).copied().unwrap_or(parsed.ops.len());
            let holds = |o: &Obj| o.first < end && o.last > m;
            let others = (parsed.objs.iter().enumerate())
                .any(|(j, o)| holds(o) && all.binary_search(&j).is_err());
            if !others {
                whole.extend([m, end]);
            } else if reads(&parsed.ops[m], &properties) {
                shared.insert(m);
            }
        }
        // Marked content inside a line (a link's tag in it, say) goes with it; one going on
        // past the line, or closing one opened before it, would be split in two.
        let lines = all.iter().map(|&m| &parsed.objs[m]);
        for o in lines.filter(|o| o.kind == ObjectKind::Text) {
            let mut open = Vec::new();
            for (i, op) in (o.first..).zip(&parsed.ops[o.first..=o.last]) {
                match op.operator.as_str() {
                    "BMC" | "BDC" => open.push(i),
                    "EMC" => match open.pop() {
                        Some(b) => whole.extend([b, i]),
                        None => bail!(PART_TAG),
                    },
                    _ => {}
                }
            }
            if !open.is_empty() {
                bail!(PART_TAG);
            }
        }
        let (_, vw, vh) = self.vis_down(page);
        let made_from = (all.iter())
            .map(|&m| lift::Ancestry::of(&parsed.objs[m].drawn.made))
            .collect();
        let mut starts: Vec<usize> = (parsed.objs.iter().enumerate())
            .filter(|(j, _)| all.binary_search(j).is_err())
            .map(|(_, o)| o.first)
            .collect();
        starts.sort_unstable();
        Ok(Moving {
            parsed,
            ids: all,
            made_from,
            whole,
            shared,
            starts,
            page_area: vw * vh,
        })
    }

    /// Page `page`'s content with `moving`'s objects drawn again at `dest`, written.
    fn moved_content(&self, page: ObjectId, moving: &Moving, dest: Dest) -> Result<Vec<u8>> {
        let parsed = moving.parsed;
        let res = self.resolved_dict(self.inherited(page, b"Resources").as_ref());
        let gs = self.resolved_dict(res.get(b"ExtGState").ok());
        let gstates = |n: &[u8]| {
            let (_, o) = self.doc.dereference(gs.get(n).ok()?).ok()?;
            o.as_dict().ok().cloned()
        };
        let objs: Vec<&Obj> = moving.ids.iter().map(|&m| moving.obj(m)).collect();
        // A tag for reading opened again round them would mark two places.
        let from = match dest {
            Dest::At(k) => Some(&parsed.places[k]),
            _ => None,
        };
        let base = from.map(|p| p.drawn.marks.clone()).unwrap_or_default();
        for o in &objs {
            let extra = o.drawn.marks.since(&base).unwrap_or_default();
            if extra.iter().any(|m| moving.shared.contains(m)) {
                bail!(SHARED_TAG);
            }
        }
        let again = lift::drawn_again(parsed, &objs, from, &gstates)?;
        let at = from.map(|p| p.at);
        let mut again = Some(again);
        let mut out = Self::without_objects_and(parsed, &moving.ids, |i, out| {
            if Some(i) == at {
                out.extend(again.take().into_iter().flatten());
            }
            !moving.whole.contains(&i)
        })?;
        let depth = match dest {
            Dest::Start => {
                let mut first = again.take().unwrap_or_default();
                first.append(&mut out);
                out = first;
                parsed.depth_left
            }
            Dest::End => {
                out = closed(out, parsed.depth_left);
                out.extend(again.take().into_iter().flatten());
                0
            }
            Dest::At(_) => parsed.depth_left,
        };
        encoded(out, depth, &parsed.inline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render;
    use lopdf::dictionary;

    /// A US Letter page drawing `content`, with Helvetica as `/F1` and the resources `more`.
    fn page_with(content: &str, more: Dictionary) -> Pdf {
        let mut p = Pdf::new();
        p.insert_blank(0, 612.0, 792.0).unwrap();
        let f1 = p.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let page = p.page_ids()[0];
        let mut res = dictionary! { "Font" => dictionary! { "F1" => f1 } };
        res.extend(&more);
        let d = p.doc.get_dictionary_mut(page).unwrap();
        d.set("Contents", s);
        d.set("Resources", res);
        p
    }

    /// The page as hayro draws it, half size.
    fn drawn(p: &mut Pdf) -> Vec<u8> {
        let hp = render::load(p.snapshot().unwrap(), None).unwrap();
        render::Renderer::new(&hp).render(0, 0.5).unwrap().rgba
    }

    /// A page of one of each kind of object, none overlapping another, each drawn in a
    /// state of its own: a clip, transparency, a soft mask, a line's style, hidden optional
    /// content, text in a style set before its line, a picture and a form, inside a page
    /// turned over by a transform as browsers write them.
    fn varied() -> Pdf {
        let mut p = page_with("", Dictionary::new());
        let mask = p.doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                "Group" => dictionary! { "S" => "Transparency", "CS" => "DeviceGray" },
            },
            b"1 g 50 300 60 120 re f".to_vec(),
        ));
        let ocg = (p.doc).add_object(dictionary! { "Type" => "OCG", "Name" => "Hidden" });
        let image = p.doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => 2, "Height" => 2,
                "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
            },
            vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0],
        ));
        let form = p.doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 50.into(), 50.into()],
            },
            b"0.2 0.6 0.6 rg 0 0 50 25 re f".to_vec(),
        ));
        let root = p.doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        (p.doc.get_dictionary_mut(root).unwrap()).set(
            "OCProperties",
            dictionary! { "OCGs" => vec![ocg.into()], "D" => dictionary! { "OFF" => vec![ocg.into()] } },
        );
        let more = dictionary! {
            "ExtGState" => dictionary! {
                "Half" => dictionary! { "ca" => 0.5 },
                "Masked" => dictionary! { "SMask" => dictionary! { "S" => "Luminosity", "G" => mask } },
                "Wide" => dictionary! { "LW" => 6 },
            },
            "Properties" => dictionary! { "Off" => ocg },
            "XObject" => dictionary! { "Im1" => image, "Fm1" => form },
        };
        let content = "q 1 0 0 -1 0 792 cm\n\
            q 50 50 100 100 re W n 0.8 0.2 0.2 rg 30 30 100 100 re f Q\n\
            q /Half gs 0 0.5 0 rg 200 50 100 100 re f Q\n\
            q 3 w 1 J 1 j [6 3] 0 d 0 0 1 RG 350 60 m 500 140 l S Q\n\
            Q\n\
            q /Masked gs 1 0 1 rg 50 300 120 120 re f Q\n\
            /OC /Off BDC 0 0 0 rg 300 300 80 80 re f EMC\n\
            /Wide gs 0.3 0.3 0.3 RG 450 300 m 550 380 l S\n\
            BT /F1 14 Tf 0.5 0 0.5 rg 2 Tc 72 200 Td (Spaced purple) Tj 0 -30 Td 0 0 0 rg (Second line) Tj ET\n\
            q 100 0 0 50 400 200 cm /Im1 Do Q\n\
            q 1 0 0 1 300 150 cm /Fm1 Do Q\n";
        let page = p.page_ids()[0];
        let s = (p.doc).add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let d = p.doc.get_dictionary_mut(page).unwrap();
        d.set("Contents", s);
        let mut res = d.get(b"Resources").unwrap().as_dict().unwrap().clone();
        res.extend(&more);
        d.set("Resources", res);
        p
    }

    /// Each object of [`varied`] drawn again at the content's start, its end and every
    /// place inside it that fits it looks as it did: none overlaps another, so where it is
    /// drawn can't change what shows.
    #[test]
    fn every_object_drawn_again_where_it_fits_looks_as_it_did() {
        let mut p = varied();
        let want = drawn(&mut p);
        let page = p.page_ids()[0];
        let parsed = p.parse_placed(page).unwrap();
        let kinds: Vec<ObjectKind> = parsed.objs.iter().map(|o| o.kind).collect();
        assert_eq!(kinds.len(), 10, "{kinds:?}");
        let mut tried = 0;
        for (k, kind) in kinds.iter().enumerate() {
            let moving = p.moving(page, &parsed, &[k]).unwrap();
            let fitting = (0..parsed.places.len()).filter(|&i| moving.fits(&parsed.places[i]));
            let dests: Vec<Dest> = [Dest::Start, Dest::End]
                .into_iter()
                .chain(fitting.map(Dest::At))
                .collect();
            for dest in dests {
                let bytes = p.moved_content(page, &moving, dest).unwrap();
                let mut q = varied();
                let s = q.doc.add_object(Stream::new(Dictionary::new(), bytes));
                let qp = q.page_ids()[0];
                (q.doc.get_dictionary_mut(qp).unwrap()).set("Contents", s);
                let got = drawn(&mut q);
                assert!(got == want, "object {k} ({kind:?}) at {dest:?}");
                tried += 1;
            }
        }
        // More than the start and end of each.
        assert!(tried > 3 * kinds.len(), "{tried}");
    }

    /// A place inside a transform, clip or `gs` an object isn't drawn in doesn't fit it; one
    /// whose colours alone differ does.
    #[test]
    fn a_place_fits_what_is_drawn_in_its_state_or_one_made_from_it() {
        let p = varied();
        let page = p.page_ids()[0];
        let parsed = p.parse_placed(page).unwrap();
        let fits = |k: usize, at: usize| {
            let moving = p.moving(page, &parsed, &[k]).unwrap();
            let place = parsed.places.iter().find(|pl| pl.at == at).unwrap();
            moving.fits(place)
        };
        let op_at = |name: &str, nth: usize| {
            (parsed.ops.iter().enumerate())
                .filter(|(_, o)| o.operator == name)
                .nth(nth)
                .unwrap()
                .0
        };
        // The page's own top level, after the flip's `Q`, fits the clipped rectangle
        // (object 0, drawn again with the flip and its clip) and the soft-masked one
        // (object 3).
        let after_flip = op_at("Q", 3) + 1;
        assert!(fits(0, after_flip));
        assert!(fits(3, after_flip));
        // Inside the flip, before the half-transparent rectangle's `q`: the clipped
        // rectangle, made from the flip, but not the soft-masked one, which isn't.
        let in_flip = op_at("q", 2);
        assert!(fits(0, in_flip));
        assert!(!fits(3, in_flip));
        // Inside the half-transparent rectangle's `q`, after its `gs`: neither.
        let in_half = op_at("rg", 1);
        assert!(!fits(0, in_half));
        assert!(!fits(3, in_half));
        // Inside the hidden rectangle's optional content: not what is drawn outside it.
        let in_hidden = op_at("rg", 3);
        assert!(!fits(3, in_hidden));
        // The first line, after the wide line's `gs` at the top level, fits after the
        // text too, where only its colour is set otherwise.
        let after_text = op_at("ET", 0) + 1;
        let text = parsed
            .objs
            .iter()
            .position(|o| o.kind == ObjectKind::Text)
            .unwrap();
        assert!(fits(text, after_text));
    }
}
