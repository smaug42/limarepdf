//! Objects of one document carried into another, or into the same one again: gathered with
//! everything they refer to ([`Carried::gather`]), then brought in ([`Pdf::bring_in`]) as
//! new objects, but for those the document holds as they are, which are used. Form fields
//! copied (#402) and page objects copied (#240) are carried so, which lets a copy paste
//! after what it was copied from is gone, after a save and in another document.

use crate::{Pdf, Result};
use anyhow::bail;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// How deep objects written in each other are followed.
pub(crate) const MOST_DEPTH: usize = 64;

/// The references `o` holds, at any depth within it.
pub(crate) fn refs_in(o: &Object, out: &mut Vec<ObjectId>) {
    let mut stack = vec![o];
    while let Some(o) = stack.pop() {
        match o {
            Object::Reference(id) => out.push(*id),
            Object::Array(a) => stack.extend(a),
            Object::Dictionary(d) => stack.extend(d.iter().map(|(_, v)| v)),
            Object::Stream(s) => stack.extend(s.dict.iter().map(|(_, v)| v)),
            _ => {}
        }
    }
}

/// `o` with each reference as `to` says: to the object it now is, or null.
pub(crate) fn rewrite(o: &Object, to: &HashMap<ObjectId, Object>, depth: usize) -> Object {
    if depth > MOST_DEPTH {
        return Object::Null;
    }
    match o {
        Object::Reference(id) => to.get(id).cloned().unwrap_or(Object::Null),
        Object::Array(a) => Object::Array(a.iter().map(|o| rewrite(o, to, depth + 1)).collect()),
        Object::Dictionary(d) => Object::Dictionary(rewrite_dict(d, to, depth + 1)),
        Object::Stream(s) => {
            let mut s = s.clone();
            s.dict = rewrite_dict(&s.dict, to, depth + 1);
            Object::Stream(s)
        }
        o => o.clone(),
    }
}

pub(crate) fn rewrite_dict(
    d: &Dictionary,
    to: &HashMap<ObjectId, Object>,
    depth: usize,
) -> Dictionary {
    let mut out = Dictionary::new();
    for (k, v) in d.iter() {
        out.set(k.clone(), rewrite(v, to, depth));
    }
    out
}

/// Objects gathered from a document to carry into one, numbered as they were there.
#[derive(Clone, Default)]
pub(crate) struct Carried {
    pub objects: BTreeMap<ObjectId, Object>,
    /// Those that are always brought in new, never shared with the objects the document
    /// holds, as the copy changes them (a widget's drawings, drawn again).
    pub own: BTreeSet<ObjectId>,
}

impl Carried {
    /// The objects of `doc` that `from` refers to, and all they refer to in turn, but for
    /// those `keep_out` gives something for: not carried, but put in `outside` with what it
    /// gave, to be found again where they are brought ([`Pdf::bring_in`]). Refused, with
    /// `too_much` said, past `most` objects.
    pub(crate) fn gather<T>(
        doc: &Document,
        from: Vec<ObjectId>,
        outside: &mut BTreeMap<ObjectId, T>,
        keep_out: impl Fn(ObjectId) -> Option<T>,
        most: usize,
        too_much: &str,
    ) -> Result<Carried> {
        let mut carried = Carried::default();
        let mut stack = from;
        while let Some(id) = stack.pop() {
            if carried.objects.contains_key(&id) || outside.contains_key(&id) {
                continue;
            }
            if let Some(out) = keep_out(id) {
                outside.insert(id, out);
                continue;
            }
            let Ok(o) = doc.get_object(id) else {
                continue;
            };
            if carried.objects.len() >= most {
                bail!("{too_much}");
            }
            refs_in(o, &mut stack);
            carried.objects.insert(id, o.clone());
        }
        Ok(carried)
    }
}

impl Pdf {
    /// The objects of `c` put in the document, each new but for one the document holds as
    /// it is (in the document they came from, the same object at the same number); `to`
    /// says what each reference to an object left outside now refers to. Returns what
    /// every reference of the copy now refers to, null for what is gone.
    pub(crate) fn bring_in(
        &mut self,
        c: &Carried,
        mut to: HashMap<ObjectId, Object>,
    ) -> HashMap<ObjectId, Object> {
        let mut memo = HashMap::new();
        let kept: HashSet<ObjectId> = (c.objects.keys().copied())
            .filter(|&id| self.same(c, id, &to, &mut memo, 0))
            .collect();
        for &id in c.objects.keys() {
            let now = match kept.contains(&id) {
                true => id,
                false => self.doc.new_object_id(),
            };
            to.insert(id, Object::Reference(now));
        }
        for (id, o) in c.objects.iter().filter(|(id, _)| !kept.contains(id)) {
            if let Some(&Object::Reference(new)) = to.get(id) {
                let o = rewrite(o, &to, 0);
                self.doc.objects.insert(new, o);
            }
        }
        to
    }

    /// Whether the document holds the object `id` of the copy `c` as it is: the same, and
    /// the same objects in it at any depth; never one of the copy's own.
    fn same(
        &self,
        c: &Carried,
        id: ObjectId,
        outside: &HashMap<ObjectId, Object>,
        memo: &mut HashMap<ObjectId, bool>,
        depth: usize,
    ) -> bool {
        if c.own.contains(&id) || depth > MOST_DEPTH {
            return false;
        }
        if let Some(&s) = memo.get(&id) {
            return s;
        }
        // Taken as the same while it is compared, for an object that refers back to it.
        memo.insert(id, true);
        let s = match (c.objects.get(&id), self.doc.get_object(id).ok()) {
            (Some(a), Some(b)) => self.alike(c, a, b, outside, memo, depth + 1),
            _ => false,
        };
        memo.insert(id, s);
        s
    }

    fn alike(
        &self,
        c: &Carried,
        a: &Object,
        b: &Object,
        outside: &HashMap<ObjectId, Object>,
        memo: &mut HashMap<ObjectId, bool>,
        depth: usize,
    ) -> bool {
        if depth > MOST_DEPTH {
            return false;
        }
        let dicts = |x: &Dictionary, y: &Dictionary, memo: &mut HashMap<ObjectId, bool>| {
            x.len() == y.len()
                && (x.iter()).all(|(k, v)| {
                    (y.get(k).ok()).is_some_and(|w| self.alike(c, v, w, outside, memo, depth + 1))
                })
        };
        match (a, b) {
            (Object::Reference(x), Object::Reference(y)) => match outside.get(x) {
                Some(to) => *to == Object::Reference(*y),
                None => x == y && self.same(c, *x, outside, memo, depth + 1),
            },
            (Object::Array(x), Object::Array(y)) => {
                x.len() == y.len()
                    && (x.iter().zip(y)).all(|(v, w)| self.alike(c, v, w, outside, memo, depth + 1))
            }
            (Object::Dictionary(x), Object::Dictionary(y)) => dicts(x, y, memo),
            (Object::Stream(x), Object::Stream(y)) => {
                x.content == y.content && dicts(&x.dict, &y.dict, memo)
            }
            (a, b) => a == b,
        }
    }
}
