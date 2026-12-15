//! Copying page objects and pasting them (#240): the app's Cut, Copy, Paste and Duplicate
//! for lines of text, pictures, shapes and forms. A copy holds the objects' drawing from the
//! page's default state, as `lift.rs` draws an object again elsewhere (its clip, its
//! transparency, the line's and the text's style), with every font, picture and other
//! resource it names and all they refer to ([`Carried`]), so it pastes after the objects
//! are cut, after a save and in another document, looking as it did.
//!
//! A paste draws the copies in front of everything on the page, under one transform that
//! takes them from where they showed on their page to where they go on this one, a turned
//! or cropped page either side. The names they use are added to the page's resources, a
//! name the page gives something else renamed; what the document holds as it is, such as
//! the fonts and pictures of the document they were copied from, is used. A pattern (a
//! gradient, say) lies on the page, not on what it fills, so each one is moved as they are.
//! Their tags for screen readers stay behind: the copies are untagged, as anything
//! LimarePDF adds is. Their layers come along, on or off as they were. The page is read
//! back before it is kept: the same objects, where they were meant to go, or nothing is
//! pasted.

use crate::edit::{closed, encoded, op, r};
use crate::form_copy::MOST_OBJECTS;
use crate::graft::{refs_in, rewrite, Carried};
use crate::lift;
use crate::matrix::{self as mx, mul, M};
use crate::objects::ObjectKind;
use crate::{render, Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::content::Operation;
use lopdf::{Dictionary, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashMap, HashSet};

/// What copying refuses says it can't be.
const COPIED: &str = "copied";

/// How many pixels a point the picture of copied objects other apps get has
/// ([`CopiedObjects::picture`]): sharp on a screen of twice the density.
const PICTURE_SCALE: f32 = 2.0;

/// Colour spaces named in content that are no page resource.
const DEVICE: [&[u8]; 4] = [b"DeviceGray", b"DeviceRGB", b"DeviceCMYK", b"Pattern"];

/// Page objects copied ([`Pdf::copy_objects`]), to paste ([`Pdf::paste_objects`]) in the
/// document they were copied from or another, as often as wanted.
#[derive(Clone)]
pub struct CopiedObjects {
    /// Their drawing from the page's default state, in the page's order, naming the page's
    /// resources as the page named them.
    ops: Vec<Operation>,
    /// Each resource the drawing names, by category and name, as the page's resources gave
    /// it; none where the page had nothing of that name.
    names: BTreeMap<(&'static str, Vec<u8>), Option<Object>>,
    /// What those refer to, numbered as in the document copied from.
    carried: Carried,
    /// What they refer to that isn't copied: pages.
    outside: BTreeMap<ObjectId, ()>,
    /// The layers among `carried` that were off where they were copied.
    layers_off: HashSet<ObjectId>,
    /// From their page's user space to its displayed page (points, y down).
    to_vis: M,
    /// Each object drawn, in order, the lines' underlines and strike-throughs among them.
    objects: Vec<Copied>,
    /// What they cover on the displayed page.
    bbox: [f32; 4],
}

/// An object of a copy, as it showed.
#[derive(Clone)]
struct Copied {
    kind: ObjectKind,
    text: Option<String>,
    /// Its box on the displayed page.
    bbox: [f32; 4],
    /// It was asked for, not one of a line's underlines that goes with it.
    asked: bool,
}

impl CopiedObjects {
    /// How many objects were copied, as they were asked for.
    pub fn len(&self) -> usize {
        self.objects.iter().filter(|o| o.asked).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// What they cover on the displayed page they were copied from (points, y down).
    pub fn bbox(&self) -> [f32; 4] {
        self.bbox
    }

    /// What other apps get for them (#240's Q2): one picture alone at its own size, as it
    /// shows, as [`Pdf::picture_pixels`] gives it; anything else drawn alone on a clear
    /// backdrop, as it shows, two pixels a point (fewer for what would be too large).
    pub fn picture(&self) -> Result<render::Bitmap> {
        let [x0, y0, x1, y1] = self.bbox;
        let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
        let mut alone = Pdf::new();
        alone.insert_blank(0, w, h)?;
        let ids = alone.paste_objects(0, self, (-x0, -y0))?;
        if let ([one], [o]) = (&ids[..], &self.objects[..]) {
            if o.kind == ObjectKind::Image {
                return alone.picture_pixels(0, *one);
            }
        }
        let fit = (render::MAX_PIXELS as f32 / (w * h)).sqrt();
        let hp = render::load(alone.snapshot()?, None)?;
        let b = render::Renderer::new(&hp).render_clear(0, PICTURE_SCALE.min(fit))?;
        Ok(b)
    }
}

/// The resource operator `o` names, if it names one: its category and which operand.
fn named(o: &Operation) -> Option<(&'static str, usize)> {
    let found = match o.operator.as_str() {
        "Tf" => ("Font", 0),
        "Do" => ("XObject", 0),
        "gs" => ("ExtGState", 0),
        "sh" => ("Shading", 0),
        "cs" | "CS" => ("ColorSpace", 0),
        "scn" | "SCN" => ("Pattern", o.operands.len().checked_sub(1)?),
        "BDC" | "DP" => ("Properties", 1),
        _ => return None,
    };
    match o.operands.get(found.1) {
        Some(Object::Name(n)) if !(found.0 == "ColorSpace" && DEVICE.contains(&&n[..])) => {
            Some(found)
        }
        _ => None,
    }
}

/// `ops` with marked content as `keep` has it: each `BMC` or `BDC` given back as it is or
/// changed, or left out with the `EMC` closing it (what is inside stays). Marked content
/// a line opens and doesn't close (its `EMC` after the line's last words) is closed at the
/// end of its text object; an `EMC` closing what isn't open there, as one of a line's
/// that closes what was opened before the line, is left out.
fn marks_as(ops: Vec<Operation>, keep: impl Fn(&Operation) -> Option<Operation>) -> Vec<Operation> {
    let mut out = Vec::with_capacity(ops.len());
    // Each marked content open: kept, and opened inside the text object open now.
    let mut open: Vec<(bool, bool)> = Vec::new();
    let mut in_text = false;
    let emc = || op("EMC", vec![]);
    for o in ops {
        match o.operator.as_str() {
            "BT" => in_text = true,
            "ET" => {
                while let Some(&(kept, true)) = open.last() {
                    open.pop();
                    out.extend(kept.then(emc));
                }
                in_text = false;
            }
            "BMC" | "BDC" => {
                let k = keep(&o);
                open.push((k.is_some(), in_text));
                out.extend(k);
                continue;
            }
            "EMC" => {
                match open.last() {
                    Some(&(kept, inside)) if inside || !in_text => {
                        open.pop();
                        out.extend(kept.then(emc));
                    }
                    _ => {}
                }
                continue;
            }
            _ => {}
        }
        out.push(o);
    }
    for (kept, _) in open.into_iter().rev() {
        out.extend(kept.then(emc));
    }
    out
}

fn cm(m: M) -> Operation {
    op("cm", m.iter().map(|&x| r(x)).collect())
}

/// Whether two boxes are the same, allowing for the rounding of numbers written out.
fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.05)
}

fn moved(b: [f32; 4], (dx, dy): (f32, f32)) -> [f32; 4] {
    [b[0] + dx, b[1] + dy, b[2] + dx, b[3] + dy]
}

impl Pdf {
    /// Copy objects `ids` of page `page_index` (0-based, as [`Pdf::page_objects`] numbers
    /// them), with their lines' underlines and strike-throughs, to paste
    /// ([`Pdf::paste_objects`]): their drawing and everything it uses but pages. Refused for
    /// an inline image, text that clips what is drawn after it, and what such text clips.
    pub fn copy_objects(&self, page_index: usize, ids: &[usize]) -> Result<CopiedObjects> {
        if ids.is_empty() {
            bail!("nothing is selected to copy");
        }
        let page = self.page_id_at(page_index)?;
        let parsed = self.parse_page_of(page)?;
        let mut all = Self::with_decorations(&parsed, ids);
        all.sort_unstable();
        all.dedup();
        Self::pick_all(&parsed, all.iter().copied())?;
        for &m in &all {
            lift::liftable_to(&parsed.objs[m], COPIED)?;
        }
        let res = self.resolved_dict(self.inherited(page, b"Resources").as_ref());
        let entry = |cat: &str, n: &[u8]| {
            let d = self.resolved_dict(res.get(cat.as_bytes()).ok());
            d.get(n).ok().cloned()
        };
        let dict_of = |cat: &str, n: &[u8]| {
            let o = entry(cat, n)?;
            let (_, o) = self.doc.dereference(&o).ok()?;
            o.as_dict().ok().cloned()
        };
        let gstates = |n: &[u8]| dict_of("ExtGState", n);
        // A tag for screen readers marks its place in the page's structure: left out, and
        // an `MCID` taken out of marked content that says more (`ActualText`, say).
        let untagged = |o: &Operation| match o.operands.get(1) {
            Some(Object::Dictionary(d)) if d.has(b"MCID") => {
                let mut d = d.clone();
                d.remove(b"MCID");
                (!d.is_empty()).then(|| {
                    let tag = o.operands[0].clone();
                    op(&o.operator, vec![tag, Object::Dictionary(d)])
                })
            }
            Some(Object::Name(n)) if dict_of("Properties", n).is_some_and(|d| d.has(b"MCID")) => {
                None
            }
            _ => Some(o.clone()),
        };
        let mut ops = Vec::new();
        for &m in &all {
            let one = lift::drawn_again(&parsed, &[&parsed.objs[m]], None, &gstates)?;
            ops.extend(marks_as(one, untagged));
        }
        let mut names = BTreeMap::new();
        for o in &ops {
            if let Some((cat, k)) = named(o) {
                if let Some(Object::Name(n)) = o.operands.get(k) {
                    names.insert((cat, n.clone()), entry(cat, n));
                }
            }
        }
        let mut from = Vec::new();
        for v in names.values().flatten() {
            refs_in(v, &mut from);
        }
        let pages: HashSet<ObjectId> = self.page_ids().into_iter().collect();
        let mut outside = BTreeMap::new();
        let too_much = "these objects refer to too much of the document to be copied";
        let keep_out = |id: ObjectId| pages.contains(&id).then_some(());
        let carried = Carried::gather(
            &self.doc,
            from,
            &mut outside,
            keep_out,
            MOST_OBJECTS,
            too_much,
        )?;
        let layers_off = (carried.objects.iter())
            .filter(|(id, o)| is_layer(o) && !self.layer_shows(**id))
            .map(|(id, _)| *id)
            .collect();
        let (vd, _, _) = self.vis_down(page);
        let to_vis = mx::inv(vd).ok_or_else(|| anyhow!("the page has no usable size"))?;
        let objects: Vec<Copied> = (all.iter().map(|&m| &parsed.objs[m]).zip(&all))
            .map(|(o, m)| Copied {
                kind: o.kind,
                text: o.text.as_ref().map(|t| t.text.clone()),
                bbox: mx::transform_rect(to_vis, o.bbox),
                asked: ids.contains(m),
            })
            .collect();
        let corners = objects.iter().map(|o| o.bbox);
        let bbox = mx::aabb(corners.flat_map(|b| [(b[0], b[1]), (b[2], b[3])]));
        Ok(CopiedObjects {
            ops,
            names,
            carried,
            outside,
            layers_off,
            to_vis,
            objects,
            bbox,
        })
    }

    /// Paste the objects `copied` on page `page_index` (0-based), in front of everything on
    /// it, where they were on their own page moved by `by` (displayed-page points, y down),
    /// and moved further by as little as keeps them on this page (their left and top edges
    /// on it first, when they can't all fit). Returns their ids, as [`Pdf::page_objects`]
    /// numbers them, in the order copied (not their lines' underlines). Refused, with
    /// nothing changed, where the page can't be edited and where they wouldn't read back
    /// as they were.
    pub fn paste_objects(
        &mut self,
        page_index: usize,
        copied: &CopiedObjects,
        by: (f32, f32),
    ) -> Result<Vec<usize>> {
        let page = self.page_id_at(page_index)?;
        let (_, parsed) = self.load_edit_of(page)?;
        let (vd, w, h) = self.vis_down(page);
        let to_vis = mx::inv(vd).ok_or_else(|| anyhow!("the page has no usable size"))?;
        let b = moved(copied.bbox, by);
        let keep = |lo: f32, hi: f32, size: f32| (size - hi).min(0.0).max(-lo);
        let by = (by.0 + keep(b[0], b[2], w), by.1 + keep(b[1], b[3], h));
        let t = mul(mul(copied.to_vis, mx::translate(by.0, by.1)), vd);
        let still = t.iter().zip(mx::ID).all(|(a, b)| (a - b).abs() < 1e-6);
        self.atomically(|p| {
            let gone = copied.outside.keys().map(|&id| (id, Object::Null));
            let to = p.bring_in(&copied.carried, gone.collect());
            let new = |id: &ObjectId| match to.get(id) {
                Some(Object::Reference(now)) if now != id => Some(*now),
                _ => None,
            };
            let brought: Vec<(ObjectId, ObjectId)> = (copied.carried.objects.keys())
                .filter_map(|id| Some((*id, new(id)?)))
                .collect();
            p.unplaced(&brought);
            let layers: Vec<(ObjectId, bool)> = (brought.iter())
                .filter(|(_, now)| p.doc.get_object(*now).is_ok_and(is_layer))
                .map(|(was, now)| (*now, !copied.layers_off.contains(was)))
                .collect();
            p.list_layers(&layers)?;
            let mut renamed: HashMap<(&str, Vec<u8>), Vec<u8>> = HashMap::new();
            for ((cat, name), v) in &copied.names {
                let now = match v {
                    Some(v) => {
                        let mut v = rewrite(v, &to, 0);
                        if *cat == "Pattern" && !still {
                            v = p.moved_pattern(&v, t)?;
                        }
                        p.name_for(page, cat, name, v)?
                    }
                    None => p.free_name(page, cat, name),
                };
                if now != *name {
                    renamed.insert((cat, name.clone()), now);
                }
            }
            let mut out = closed(parsed.ops.clone(), parsed.depth_left);
            out.push(op("q", vec![]));
            if !still {
                out.push(cm(t));
            }
            for o in &copied.ops {
                let mut o = o.clone();
                if let Some((cat, k)) = named(&o) {
                    if let Some(Object::Name(n)) = o.operands.get(k) {
                        if let Some(now) = renamed.get(&(cat, n.clone())) {
                            o.operands[k] = Object::Name(now.clone());
                        }
                    }
                }
                out.push(o);
            }
            out.push(op("Q", vec![]));
            let bytes = encoded(out, 0, &parsed.inline)?;
            // Read back as the page will be: the objects it had, then the copies, each
            // where it was meant to go.
            let back = p.parse_as_page(page, &bytes)?;
            let n = parsed.objs.len();
            let same = back.objs.len() == n + copied.objects.len()
                && (back.objs[n..].iter().zip(&copied.objects)).all(|(b, c)| {
                    b.kind == c.kind
                        && b.text.as_ref().map(|t| &t.text) == c.text.as_ref()
                        && near(mx::transform_rect(to_vis, b.bbox), moved(c.bbox, by))
                });
            if !same {
                bail!("pasting them would change how they look, so nothing was pasted");
            }
            let id = p.doc.add_object(Stream::new(Dictionary::new(), bytes));
            (p.doc.get_dictionary_mut(page)?).set("Contents", Object::Reference(id));
            let asked = (copied.objects.iter().enumerate()).filter(|(_, o)| o.asked);
            Ok(asked.map(|(k, _)| n + k).collect())
        })
    }

    /// The objects brought in new, `(was, now)`, without what tied them to their place in
    /// the document they came from: a picture's or a form's entry in its structure.
    fn unplaced(&mut self, brought: &[(ObjectId, ObjectId)]) {
        for (_, now) in brought {
            let d = match self.doc.objects.get_mut(now) {
                Some(Object::Stream(s)) => &mut s.dict,
                Some(Object::Dictionary(d)) => d,
                _ => continue,
            };
            for key in [&b"StructParent"[..], b"StructParents"] {
                d.remove(key);
            }
        }
    }

    /// Pattern `v` as a new pattern laid as what it fills is once moved by `t` (in the
    /// page's default space): a pattern lies on that space, not on what draws with it.
    pub(crate) fn moved_pattern(&mut self, v: &Object, t: M) -> Result<Object> {
        let (_, o) = self.doc.dereference(v)?;
        let mut o = o.clone();
        let d = match &mut o {
            Object::Stream(s) => &mut s.dict,
            Object::Dictionary(d) => d,
            _ => bail!("a pattern can't be read"),
        };
        let mut m = mx::ID;
        if let Ok(a) = d.get(b"Matrix").and_then(Object::as_array) {
            for (k, x) in a.iter().take(6).enumerate() {
                m[k] = x.as_float().unwrap_or(m[k]);
            }
        }
        let m = mul(m, t);
        d.set("Matrix", m.iter().map(|&x| r(x)).collect::<Vec<_>>());
        Ok(Object::Reference(self.doc.add_object(o)))
    }

    /// The name page `page`'s resources give `v` in category `cat`: `name` when it is
    /// that already, or free, else another it has for `v`, else a new one.
    fn name_for(&mut self, page: ObjectId, cat: &str, name: &[u8], v: Object) -> Result<Vec<u8>> {
        let mut res = self.resolved_dict(self.inherited(page, b"Resources").as_ref());
        let mut d = self.resolved_dict(res.get(cat.as_bytes()).ok());
        if d.get(name).ok() == Some(&v) {
            return Ok(name.to_vec());
        }
        if matches!(v, Object::Reference(_)) {
            if let Some((k, _)) = d.iter().find(|(_, x)| **x == v) {
                return Ok(k.clone());
            }
        }
        if d.has(name) {
            let prefix = format!("{}_", String::from_utf8_lossy(name));
            return Ok(self.add_resource(page, cat, &prefix, v)?.into_bytes());
        }
        d.set(name.to_vec(), v);
        res.set(cat, d);
        self.doc.get_dictionary_mut(page)?.set("Resources", res);
        Ok(name.to_vec())
    }

    /// A name page `page`'s resources have nothing for in category `cat`, for a name the
    /// page copied from had nothing for either: `name`, unless this page has it.
    fn free_name(&self, page: ObjectId, cat: &str, name: &[u8]) -> Vec<u8> {
        let res = self.resolved_dict(self.inherited(page, b"Resources").as_ref());
        let d = self.resolved_dict(res.get(cat.as_bytes()).ok());
        let prefix = format!("{}_", String::from_utf8_lossy(name));
        let mut tries = std::iter::once(name.to_vec())
            .chain(crate::edit::numbered(&prefix).map(String::into_bytes));
        tries.find(|n| !d.has(n)).unwrap_or_else(|| name.to_vec())
    }

    /// Whether layer `id` shows as the document opens: not off in its default
    /// configuration, nor off by default unless on.
    fn layer_shows(&self, id: ObjectId) -> bool {
        let config = self.layer_config();
        let lists = |key: &[u8]| {
            let list = (config.get(key).ok()).and_then(|o| self.doc.dereference(o).ok());
            list.and_then(|(_, o)| o.as_array().ok())
                .is_some_and(|a| a.contains(&Object::Reference(id)))
        };
        if lists(b"OFF") {
            return false;
        }
        lists(b"ON") || config.get(b"BaseState").and_then(Object::as_name).ok() != Some(b"OFF")
    }

    /// The document's layers' default configuration (`/OCProperties /D`).
    fn layer_config(&self) -> Dictionary {
        let catalog = self.doc.catalog().ok();
        let props = self.resolved_dict(catalog.and_then(|c| c.get(b"OCProperties").ok()));
        self.resolved_dict(props.get(b"D").ok())
    }

    /// Layers `layers` (each `(id, shows)`), brought in, listed among the document's, on or
    /// off as they were.
    fn list_layers(&mut self, layers: &[(ObjectId, bool)]) -> Result<()> {
        if layers.is_empty() {
            return Ok(());
        }
        let root = self.doc.trailer.get(b"Root")?.as_reference()?;
        let catalog = self.doc.get_dictionary(root)?;
        let was = catalog.get(b"OCProperties").ok().cloned();
        let mut props = self.resolved_dict(was.as_ref());
        let mut config = self.layer_config();
        let list = |o: Option<&Object>| -> Vec<Object> {
            let found = o.and_then(|o| self.doc.dereference(o).ok());
            found
                .and_then(|(_, o)| o.as_array().ok().cloned())
                .unwrap_or_default()
        };
        let mut all = list(props.get(b"OCGs").ok());
        let (mut on, mut off) = (list(config.get(b"ON").ok()), list(config.get(b"OFF").ok()));
        let base_off = config.get(b"BaseState").and_then(Object::as_name).ok() == Some(b"OFF");
        for &(id, shows) in layers {
            all.push(Object::Reference(id));
            match (shows, base_off) {
                (true, true) => on.push(Object::Reference(id)),
                (false, false) => off.push(Object::Reference(id)),
                _ => {}
            }
        }
        props.set("OCGs", all);
        if !on.is_empty() {
            config.set("ON", on);
        }
        if !off.is_empty() {
            config.set("OFF", off);
        }
        props.set("D", config);
        match was {
            Some(Object::Reference(id)) => *self.doc.get_dictionary_mut(id)? = props,
            _ => (self.doc.get_dictionary_mut(root)?).set("OCProperties", props),
        }
        Ok(())
    }
}

/// Whether `o` is a layer (an optional content group).
fn is_layer(o: &Object) -> bool {
    o.as_dict()
        .is_ok_and(|d| d.get(b"Type").and_then(Object::as_name).ok() == Some(b"OCG"))
}
