//! Merging keeps form fields fillable (#235): the form of each file whose pages are added
//! to a document joins the document's. The file's top-level fields join the document's with
//! everything below them; one named as a top-level field of the document is renamed
//! `name-2` (the first number free, as named destinations are renamed), and the file's
//! scripts and actions that name it follow. Its fonts join the form's, one named as another
//! font there taking a free name with the fields' `/DA` following; what its fields took
//! from their own form (its default look, `/DA` and `/Q`) goes on its top-level fields. Its
//! calculation order goes after the document's and its document scripts join the
//! document's. Its signed signatures are drawn onto their pages first, as a signature
//! covers only its own file, and its values without a drawing are drawn as opening it draws
//! them; those LimarePDF can't draw are left to other readers (`/NeedAppearances`). A
//! hybrid form's XFA part goes, as with every change to a form's fields themselves.

use crate::doc::{decode_text, encode_text};
use crate::form_write::rename_da;
use crate::forms::{FieldKind, MAX_DEPTH};
use crate::merge::free_name;
use crate::{Pdf, Result};
use anyhow::bail;
use lopdf::{Dictionary, Object, ObjectId, StringFormat};
use std::collections::HashSet;

/// Why a file made for Adobe Reader alone isn't added.
pub(crate) const XFA_PAGES: &str = "This file is a form made for Adobe Reader (an XFA form): \
     its pages hold only a notice, such as \"Please wait...\", in place of the form. Nothing \
     was added.";

/// Why fields can't join a form made for Adobe Reader alone.
pub(crate) const XFA_TAKES_NO_FIELDS: &str = "This document's form was made for Adobe Reader \
     (an XFA form), so the form fields of the pages added can't join it. Nothing was added.";

/// Where a field's simplified field notation (a calculation Acrobat lets one write as
/// `price * 2`) is kept in its script, between these.
const NOTATION: (&str, &str) = ("BVCALC", "EVCALC");

/// What joining an added file's form to the document's changed, for the file's sake: what
/// to tell the person who added it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormJoined {
    /// Its top-level fields renamed, as the document had fields of their names: each old
    /// name with its new one (`name` to `name-2`). The fields below them are renamed with
    /// them.
    pub renamed: Vec<(String, String)>,
    /// Its signature fields that held a signature, drawn onto their pages: a signature
    /// covers only its own file.
    pub signatures_drawn: Vec<String>,
}

/// Objects by name: a kind of default resource, or the document scripts.
type Named = Vec<(Vec<u8>, Object)>;

/// An added file's form, taken from it ([`Pdf::take_form`]) once its objects are numbered as
/// they will be in the document, to join the document's ([`Pdf::join_form`]).
pub(crate) struct AddedForm {
    /// Its top-level fields, in order.
    roots: Vec<ObjectId>,
    /// Its default resources (`/DR`), by kind (`Font`, `Encoding`…), each named.
    resources: Vec<(Vec<u8>, Named)>,
    /// Its default look.
    da: Option<Object>,
    q: i64,
    /// Its calculation order.
    co: Vec<Object>,
    /// Whether it has signature fields.
    signatures: bool,
    /// Whether it holds values that have no drawing, which LimarePDF can't draw.
    undrawn: bool,
    /// Its document scripts.
    scripts: Named,
    /// Its objects.
    objects: Vec<ObjectId>,
}

impl Pdf {
    /// Ready this file, about to be added to `into`, for its form to join `into`'s: its
    /// signed signatures drawn onto their pages and its values without a drawing drawn.
    /// Refused when it is a form made for Adobe Reader alone, its pages only a notice, and
    /// when it has fields and `into`'s form is one. Returns, when it has fields, whether some
    /// values are left without a drawing.
    pub(crate) fn ready_to_join(&mut self, into: &Pdf, j: &mut FormJoined) -> Result<Option<bool>> {
        if self.xfa_only() {
            bail!(XFA_PAGES);
        }
        if self.roots().is_empty() {
            return Ok(None);
        }
        if into.xfa_only() {
            bail!(XFA_TAKES_NO_FIELDS);
        }
        j.signatures_drawn = self.draw_signatures()?;
        self.refresh_appearances();
        let pages: Vec<usize> = (0..self.page_count()).collect();
        Ok(Some(!self.unshown_fields(&pages).is_empty()))
    }

    /// This file's form, readied ([`Pdf::ready_to_join`], `undrawn` what that said), taken to
    /// join `into`'s once its objects are numbered as they will be there: its top-level
    /// fields named apart from `into`'s, and its scripts and actions naming them following.
    /// `None` when it has no fields left.
    pub(crate) fn take_form(
        &mut self,
        into: &Pdf,
        undrawn: bool,
        j: &mut FormJoined,
    ) -> Result<Option<AddedForm>> {
        let roots = self.roots();
        if roots.is_empty() {
            return Ok(None);
        }
        j.renamed = self.name_apart(into)?;
        if !j.renamed.is_empty() {
            self.follow_names(&j.renamed, &HashSet::new());
        }
        let form = self.acro_form().cloned().unwrap_or_default();
        let dict = |o: Option<&Object>| -> Dictionary {
            let o = o.and_then(|o| self.doc.dereference(o).ok());
            o.and_then(|(_, o)| o.as_dict().ok())
                .cloned()
                .unwrap_or_default()
        };
        let resources = (dict(form.get(b"DR").ok()).into_iter())
            .map(|(kind, v)| (kind, dict(Some(&v)).into_iter().collect()))
            .collect();
        let da = (form.get(b"DA").ok())
            .and_then(|o| self.doc.dereference(o).ok())
            .map(|(_, o)| o.clone())
            .filter(|o| o.as_str().is_ok());
        let q = form.get(b"Q").ok().and_then(|o| self.int_value(o));
        let co = (form.get(b"CO").ok())
            .and_then(|o| self.doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_array().ok().cloned())
            .unwrap_or_default();
        Ok(Some(AddedForm {
            roots,
            resources,
            da,
            q: q.unwrap_or(0),
            co,
            signatures: self.has_signature_fields(),
            undrawn,
            scripts: self.tree_names(b"JavaScript"),
            objects: self.doc.objects.keys().copied().collect(),
        }))
    }

    /// Join the added form `f`, its objects now this document's, to this document's form.
    pub(crate) fn join_form(&mut self, f: AddedForm) -> Result<()> {
        let fonts = (f.resources.iter())
            .find(|(kind, _)| kind == b"Font")
            .map(|(_, fonts)| fonts.clone())
            .unwrap_or_default();
        let renamed = self.put_form_fonts(&fonts)?;
        let mut da = f.da;
        if !renamed.is_empty() {
            for id in &f.objects {
                if let Ok(d) = self.doc.get_dictionary_mut(*id) {
                    rename_da(d, &renamed);
                }
            }
            if let Some(o) = da.take() {
                let mut d = Dictionary::new();
                d.set("DA", o);
                rename_da(&mut d, &renamed);
                da = d.get(b"DA").ok().cloned();
            }
        }
        for (kind, entries) in f.resources.iter().filter(|(kind, _)| kind != b"Font") {
            for (name, o) in entries {
                if self.dr_resource(kind, name).is_none() {
                    self.add_dr_resource(kind, name, o.clone())?;
                }
            }
        }
        // What its fields took from their own form, on its top-level fields.
        let form = self.acro_form();
        let mine_da = (form.and_then(|f| f.get(b"DA").ok()))
            .and_then(|o| self.doc.dereference(o).ok())
            .map(|(_, o)| o.clone());
        let mine_q = (form.and_then(|f| f.get(b"Q").ok()))
            .and_then(|o| self.int_value(o))
            .unwrap_or(0);
        let da = da.filter(|da| Some(da) != mine_da.as_ref());
        for &r in &f.roots {
            let d = self.doc.get_dictionary_mut(r)?;
            if let Some(da) = da.as_ref().filter(|_| !d.has(b"DA")) {
                d.set("DA", da.clone());
            }
            if f.q != mine_q && !d.has(b"Q") {
                d.set("Q", f.q);
            }
        }
        let mut list = self.list_of(None)?;
        list.extend(f.roots.iter().map(|&r| Object::Reference(r)));
        self.set_list(None, list)?;
        if !f.co.is_empty() {
            let (at, mut co) = self.calculation_order()?;
            co.extend(f.co);
            self.set_calculation_order(at, co)?;
        }
        let form = self.acro_form_id()?;
        let flags = (self.doc.get_dictionary(form)?.get(b"SigFlags").ok())
            .and_then(|o| self.int_value(o))
            .unwrap_or(0);
        let d = self.doc.get_dictionary_mut(form)?;
        if f.signatures {
            // The document has signature fields.
            d.set("SigFlags", flags | 1);
        }
        if f.undrawn {
            d.set("NeedAppearances", true);
        }
        if !f.scripts.is_empty() {
            let mut taken: HashSet<Vec<u8>> = (self.tree_names(b"JavaScript").into_iter())
                .map(|(k, _)| k)
                .collect();
            let scripts = (f.scripts.into_iter())
                .map(|(name, script)| {
                    let name = free_name(&name, &taken);
                    taken.insert(name.clone());
                    (name, script)
                })
                .collect();
            self.add_to_tree(b"JavaScript", scripts)?;
        }
        self.form_changed();
        Ok(())
    }

    /// The form's top-level fields, as it lists them.
    fn roots(&self) -> Vec<ObjectId> {
        (self.list_of(None).unwrap_or_default().iter())
            .filter_map(|o| o.as_reference().ok())
            .filter(|&id| self.doc.get_dictionary(id).is_ok())
            .collect()
    }

    /// The names fields have at the top of the form, with their nodes: each top-level
    /// field's, and for one without a name of its own, those of the fields below it.
    fn top_names(&self) -> Vec<(ObjectId, String)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut todo: Vec<(ObjectId, usize)> =
            self.roots().into_iter().rev().map(|r| (r, 0)).collect();
        while let Some((id, depth)) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Ok(d) = self.doc.get_dictionary(id) else {
                continue;
            };
            match d.get(b"T").ok().and_then(|t| self.text_value(t)) {
                Some(name) => out.push((id, name)),
                None if depth < MAX_DEPTH => {
                    let kids = (d.get(b"Kids").ok())
                        .and_then(|o| self.doc.dereference(o).ok())
                        .and_then(|(_, o)| o.as_array().ok().cloned())
                        .unwrap_or_default();
                    for k in kids.iter().rev().filter_map(|k| k.as_reference().ok()) {
                        // A widget, with a box and no name, is no field.
                        let field = |k: &Dictionary| k.has(b"T") || !k.has(b"Rect");
                        if self.doc.get_dictionary(k).is_ok_and(field) {
                            todo.push((k, depth + 1));
                        }
                    }
                }
                None => {}
            }
        }
        out
    }

    /// Rename this file's top-level fields named as a top-level field of `into`: `name-2`,
    /// or the first number free in both. Returns each old name with its new one.
    fn name_apart(&mut self, into: &Pdf) -> Result<Vec<(String, String)>> {
        let theirs: HashSet<String> = into.top_names().into_iter().map(|(_, n)| n).collect();
        let mine = self.top_names();
        let mut taken: HashSet<Vec<u8>> = (theirs.iter().chain(mine.iter().map(|(_, n)| n)))
            .map(|n| n.as_bytes().to_vec())
            .collect();
        let mut renamed: Vec<(String, String)> = Vec::new();
        for (id, name) in mine.into_iter().filter(|(_, n)| theirs.contains(n)) {
            // A name the file gives twice, as no well-made form does, stays one name.
            let new = match renamed.iter().find(|(old, _)| *old == name) {
                Some((_, new)) => new.clone(),
                None => {
                    let new = free_name(name.as_bytes(), &taken);
                    taken.insert(new.clone());
                    let new = String::from_utf8_lossy(&new).into_owned();
                    renamed.push((name, new.clone()));
                    new
                }
            };
            let t = Object::String(encode_text(&new), StringFormat::Literal);
            self.doc.get_dictionary_mut(id)?.set("T", t);
        }
        Ok(renamed)
    }

    /// What names a field renamed (`renamed`, old to new) in this file's scripts and actions
    /// named by its new name: a script's quoted names (`"name"`, `'name.part'`) and the
    /// simplified field notation of its calculation, the fields a reset, a submit or a field
    /// lock lists and those a hide action hides. The objects in `kept` are left as they are.
    fn follow_names(&mut self, renamed: &[(String, String)], kept: &HashSet<ObjectId>) {
        let mut scripts = Vec::new();
        let mut lists = Vec::new();
        for (id, o) in self.doc.objects.iter_mut() {
            if !kept.contains(id) {
                follow(o, renamed, (&mut scripts, &mut lists), 0);
            }
        }
        for id in scripts.into_iter().filter(|id| !kept.contains(id)) {
            if let Some(o) = self.doc.objects.get_mut(&id) {
                rename_in_script(o, renamed);
            }
        }
        for id in lists.into_iter().filter(|id| !kept.contains(id)) {
            if let Some(o) = self.doc.objects.get_mut(&id) {
                rename_names(o, renamed);
            }
        }
    }

    /// The field `old` renamed `new` in this document (#434): what names it follows, as
    /// [`Pdf::follow_names`] has it, but for what a signature covers ([`Pdf::signed_parts`]).
    pub(crate) fn follow_rename(&mut self, old: &str, new: &str) -> Result<()> {
        let kept = self.signed_parts()?;
        self.follow_names(&[(old.to_string(), new.to_string())], &kept);
        Ok(())
    }

    /// What the document's signatures cover of its form: each signed signature field and its
    /// widgets, and the objects its signature and lock are, with all they refer to but what
    /// a signature's lock says it covers (`/Data`, the whole document).
    fn signed_parts(&self) -> Result<HashSet<ObjectId>> {
        let mut out = HashSet::new();
        let mut todo = Vec::new();
        for (field, node) in self.whole_form()? {
            let Ok(d) = self.doc.get_dictionary(node.id) else {
                continue;
            };
            if field.kind != FieldKind::Signature || !d.has(b"V") {
                continue;
            }
            out.insert(node.id);
            out.extend(node.widgets.iter().copied());
            for k in [&b"V"[..], b"Lock"] {
                if let Ok(o) = d.get(k) {
                    refs_in(o, &mut todo, 0);
                }
            }
        }
        while let Some(id) = todo.pop() {
            if out.insert(id) {
                if let Ok(o) = self.doc.get_object(id) {
                    refs_in(o, &mut todo, 0);
                }
            }
        }
        Ok(out)
    }
}

/// The objects `o` refers to, but by a `/Data` entry, added to `out`.
fn refs_in(o: &Object, out: &mut Vec<ObjectId>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    let entries = |d: &Dictionary, out: &mut Vec<ObjectId>| {
        for (_, v) in d.iter().filter(|(k, _)| k.as_slice() != b"Data") {
            refs_in(v, out, depth + 1);
        }
    };
    match o {
        Object::Reference(id) => out.push(*id),
        Object::Array(a) => a.iter().for_each(|v| refs_in(v, out, depth + 1)),
        Object::Dictionary(d) => entries(d, out),
        Object::Stream(s) => entries(&s.dict, out),
        _ => {}
    }
}

/// `o` with what names a renamed field in it following ([`Pdf::follow_names`]), and in
/// what it holds directly. A script or a list it gives by reference is put in `refs`,
/// scripts first, to follow on its own.
fn follow(
    o: &mut Object,
    renamed: &[(String, String)],
    refs: (&mut Vec<ObjectId>, &mut Vec<ObjectId>),
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let (scripts, lists) = refs;
    let d = match o {
        Object::Dictionary(d) => d,
        Object::Stream(s) => &mut s.dict,
        Object::Array(a) => {
            for o in a {
                follow(o, renamed, (&mut *scripts, &mut *lists), depth + 1);
            }
            return;
        }
        _ => return,
    };
    let action = (d.get(b"S").ok())
        .and_then(|o| o.as_name().ok())
        .map(<[u8]>::to_vec);
    let names = match action.as_deref() {
        Some(b"JavaScript") => {
            match d.get_mut(b"JS") {
                Ok(Object::Reference(id)) => scripts.push(*id),
                Ok(js) => rename_in_script(js, renamed),
                Err(_) => {}
            }
            None
        }
        Some(b"Hide") => Some(&b"T"[..]),
        Some(b"ResetForm" | b"SubmitForm") => Some(&b"Fields"[..]),
        // A field lock (`/SigFieldLock`) lists its fields by name.
        _ if d.has(b"Action") => Some(&b"Fields"[..]),
        _ => None,
    };
    if let Some(key) = names {
        match d.get_mut(key) {
            Ok(Object::Reference(id)) => lists.push(*id),
            Ok(o) => rename_names(o, renamed),
            Err(_) => {}
        }
    }
    for (_, v) in d.iter_mut() {
        follow(v, renamed, (&mut *scripts, &mut *lists), depth + 1);
    }
}

/// The new name of the field `name` names, or of the field it is below, when that was
/// renamed.
fn renamed_name(name: &str, renamed: &[(String, String)]) -> Option<String> {
    renamed.iter().find_map(|(old, new)| {
        let rest = name.strip_prefix(old.as_str())?;
        (rest.is_empty() || rest.starts_with('.')).then(|| format!("{new}{rest}"))
    })
}

/// The field names in `o`, a name or a list of them, renamed.
fn rename_names(o: &mut Object, renamed: &[(String, String)]) {
    match o {
        Object::String(s, _) => {
            if let Some(new) = renamed_name(&decode_text(s), renamed) {
                *o = Object::String(encode_text(&new), StringFormat::Literal);
            }
        }
        Object::Array(a) => {
            for o in a {
                if let Object::String(..) = o {
                    rename_names(o, renamed);
                }
            }
        }
        _ => {}
    }
}

/// The script `o` (a string, or a stream) with the renamed fields' names following.
fn rename_in_script(o: &mut Object, renamed: &[(String, String)]) {
    match o {
        Object::String(s, _) => {
            if let Some(new) = renamed_in_script(&decode_text(s), renamed) {
                *o = Object::String(encode_text(&new), StringFormat::Literal);
            }
        }
        Object::Stream(s) => {
            let Ok(data) = s.decompressed_content_with_limit(crate::MAX_CONTENT) else {
                return;
            };
            if let Some(new) = renamed_in_script(&decode_text(&data), renamed) {
                s.set_plain_content(encode_text(&new));
            }
        }
        _ => {}
    }
}

/// `js` with the renamed fields named by their new names, when it names one: each quoted
/// (`"name"`, `'name.part'`) and each in the simplified field notation it keeps.
fn renamed_in_script(js: &str, renamed: &[(String, String)]) -> Option<String> {
    let mut out = js.to_string();
    for (old, new) in renamed {
        for q in ['"', '\''] {
            out = out.replace(&format!("{q}{old}{q}"), &format!("{q}{new}{q}"));
            out = out.replace(&format!("{q}{old}."), &format!("{q}{new}."));
        }
    }
    let mut kept = String::new();
    let mut rest = out.as_str();
    let (open, close) = NOTATION;
    while let Some(at) = rest.find(open) {
        let from = at + open.len();
        let Some(len) = rest[from..].find(close) else {
            break;
        };
        kept.push_str(&rest[..from]);
        kept.push_str(&renamed_in_notation(&rest[from..from + len], renamed));
        rest = &rest[from + len..];
    }
    kept.push_str(rest);
    (kept != js).then_some(kept)
}

/// Simplified field notation `sfn` with the renamed fields named by their new names: a name
/// is letters, digits, underscores and characters escaped with a backslash (`price\-2`).
fn renamed_in_notation(sfn: &str, renamed: &[(String, String)]) -> String {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut it = sfn.chars().peekable();
    while let Some(&c) = it.peek() {
        if !part(c) && c != '\\' {
            out.push(c);
            it.next();
            continue;
        }
        let (mut written, mut name) = (String::new(), String::new());
        while let Some(&c) = it.peek() {
            if c == '\\' {
                it.next();
                written.push(c);
                if let Some(e) = it.next() {
                    written.push(e);
                    name.push(e);
                }
            } else if part(c) {
                it.next();
                written.push(c);
                name.push(c);
            } else {
                break;
            }
        }
        match renamed_name(&name, renamed) {
            Some(new) => {
                for c in new.chars() {
                    if !part(c) {
                        out.push('\\');
                    }
                    out.push(c);
                }
            }
            None => out.push_str(&written),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renamed() -> Vec<(String, String)> {
        vec![
            ("price".into(), "price-2".into()),
            ("a b".into(), "a b-2".into()),
        ]
    }

    #[test]
    fn a_renamed_name_and_the_names_below_it_follow_and_no_other() {
        let r = renamed();
        assert_eq!(renamed_name("price", &r).as_deref(), Some("price-2"));
        assert_eq!(
            renamed_name("price.part", &r).as_deref(),
            Some("price-2.part")
        );
        assert_eq!(renamed_name("priceless", &r), None);
        assert_eq!(renamed_name("total", &r), None);
    }

    #[test]
    fn scripts_name_a_renamed_field_by_its_new_name_quoted_and_in_notation() {
        let r = renamed();
        let js = "/** BVCALC price * a\\ b + priceless EVCALC **/ \
                  AFSimple_Calculate(\"SUM\", new Array (\"price\", 'a b.x', \"priceless\"));";
        let want = "/** BVCALC price\\-2 * a\\ b\\-2 + priceless EVCALC **/ \
                    AFSimple_Calculate(\"SUM\", new Array (\"price-2\", 'a b-2.x', \"priceless\"));";
        assert_eq!(renamed_in_script(js, &r).as_deref(), Some(want));
        assert_eq!(renamed_in_script("app.alert(\"total\");", &r), None);
        // A notation left open is left as it is.
        assert_eq!(renamed_in_script("BVCALC price", &r), None);
    }
}
