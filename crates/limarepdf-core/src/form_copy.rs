//! Copying form fields and pasting them (#402): the app's Cut, Copy, Paste and Duplicate for
//! fields. A copy holds everything its fields are made of, so it pastes after the fields are
//! cut, after a save and in another document. Each field pasted is a field of its own,
//! named with the next free number, starting at its default value, unlocked and unsigned,
//! and keeping the rest: its scripts, its look and other apps' drawings. A radio group copied
//! whole is a new group; one button of a group joins its group again. What the fields share
//! with the document they are pasted in, such as the form's fonts, is used, not copied.
//!
//! Copy fields to other pages puts the fields on other pages where they are on theirs: as
//! separate fields, pasted, or as the same field, each copy another widget of it, so what is
//! filled in one shows in all.

use crate::annots::LOCKED;
use crate::doc::encode_text;
use crate::edit::numbered;
use crate::form_ap::nums;
use crate::form_make::{INHERITED, XFA_ONLY};
use crate::form_write::{encode_da, parse_da};
use crate::forms::button_export;
use crate::matrix as mx;
use crate::{FieldKind, Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::{Dictionary, Object, ObjectId, StringFormat};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The most objects a copy holds besides its widgets and fields: past them, the fields
/// refer to so much of the document that copying them is refused.
const MOST_OBJECTS: usize = 100_000;
/// How many numbered names are tried for a copy.
const MOST_TRIES: usize = 100_000;
/// How deep objects written in each other are followed.
const MOST_DEPTH: usize = 64;
/// What ties a widget to its place in the document: its page, its field, its entry in the
/// document's structure, its name among the page's annotations and the annotations that go
/// with it. A copy goes without them.
const PLACE_KEYS: [&[u8]; 6] = [b"P", b"Parent", b"StructParent", b"NM", b"Popup", b"IRT"];
/// What a field holds that its widgets don't (PDF 2.0, 12.7.4): moved to a field made above
/// a widget that was its field, when it gets copies.
const FIELD_ONLY: [&[u8]; 15] = [
    b"T", b"TU", b"TM", b"FT", b"Ff", b"V", b"DV", b"Opt", b"TI", b"I", b"MaxLen", b"DS", b"RV",
    b"Lock", b"SV",
];
/// A field's own triggers (`/AA`): keystroke, format, validate and calculate. The rest are
/// its widgets'.
const FIELD_TRIGGERS: [&[u8]; 4] = [b"K", b"F", b"V", b"C"];
/// Radio buttons of one choice turn on and off together (`/Ff` bit 26).
const IN_UNISON: i64 = 1 << 25;

/// Why a signature field's copies on other pages are separate fields.
pub const SIGNATURE_COPIES: &str =
    "A signature field is copied as separate fields: each signature is made in one place.";

/// Form fields copied ([`Pdf::copy_form_fields`]), to paste ([`Pdf::paste_form_fields`]) in
/// the document they were copied from or another, as often as wanted.
#[derive(Clone, Default)]
pub struct CopiedFields {
    /// Each widget copied, in the order asked.
    widgets: Vec<CopiedWidget>,
    /// The fields they show, each once.
    fields: Vec<CopiedField>,
    /// The objects the widgets and fields refer to, numbered as in the document copied from.
    objects: BTreeMap<ObjectId, Object>,
    /// What they refer to that isn't copied: pages and other fields, found again by where
    /// they are and what they are named.
    outside: BTreeMap<ObjectId, Outside>,
    /// The objects of the widgets' drawings, which drawing a field again changes: always
    /// copied, never shared with the fields copied.
    own: BTreeSet<ObjectId>,
    /// The form's fonts the fields' text is set in, by the names the fields give them.
    fonts: Vec<(Vec<u8>, Object)>,
}

/// A widget copied.
#[derive(Clone)]
struct CopiedWidget {
    /// Its dictionary, without its place ([`PLACE_KEYS`]); with its field's entries when it
    /// is its field ([`CopiedField::dict`] `None`), as [`Pdf::standalone`] gives them.
    dict: Dictionary,
    /// Its page (zero-based), its box as the page shows it (y down), and how far the page
    /// is turned.
    page: usize,
    bbox: [f32; 4],
    turn: i64,
    /// The field it shows, in [`CopiedFields::fields`].
    field: usize,
}

/// A field copied.
#[derive(Clone)]
struct CopiedField {
    /// Its object in the document copied from, which tells one field from another.
    node: ObjectId,
    name: String,
    kind: FieldKind,
    /// Its dictionary when its widgets are apart from it ([`Pdf::standalone`]).
    dict: Option<Dictionary>,
    /// Every widget it has was copied: a radio group copied whole.
    whole: bool,
    /// A signature field that was signed: drawn again, empty, when pasted.
    signed: bool,
}

/// An object a copy refers to without holding it.
#[derive(Clone)]
enum Outside {
    /// A page, by where it is in the document (zero-based).
    Page(usize),
    /// A field, or one of its widgets, by the field's name.
    Field(String),
}

impl CopiedFields {
    /// The names of the fields copied, each once, in the order copied.
    pub fn names(&self) -> Vec<String> {
        self.fields.iter().map(|f| f.name.clone()).collect()
    }

    /// How many widgets were copied.
    pub fn len(&self) -> usize {
        self.widgets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.widgets.is_empty()
    }
}

/// The names the document's fields have, and those that hold fields below them: what a
/// copy's name mustn't be.
#[derive(Default)]
struct Taken {
    names: HashSet<String>,
    holders: HashSet<String>,
}

impl Taken {
    fn of(p: &Pdf) -> Result<Self> {
        let mut t = Taken::default();
        for (f, _) in p.whole_form()? {
            t.take(&f.name);
        }
        // Top-level fields past what a walk reads, as a new field's name counts them.
        for o in p.list_of(None)? {
            let name = (p.dict_of(&o))
                .and_then(|d| d.get(b"T").ok())
                .and_then(|n| p.text_value(n));
            if let Some(n) = name.filter(|n| !t.holders.contains(n)) {
                t.names.insert(n);
            }
        }
        Ok(t)
    }

    fn take(&mut self, name: &str) {
        self.names.insert(name.to_string());
        let mut at = 0;
        while let Some(i) = name[at..].find('.') {
            self.holders.insert(name[..at + i].to_string());
            at += i + 1;
        }
    }

    /// Whether a field can be named `name`: no field is, none is below it, and it isn't
    /// below a field.
    fn free(&self, name: &str) -> bool {
        let mut above = name.match_indices('.').map(|(i, _)| &name[..i]);
        !self.names.contains(name)
            && !self.holders.contains(name)
            && !above.any(|a| self.names.contains(a))
    }

    /// The name a copy of the field `name` takes: its own when free (a field cut and pasted
    /// back), else the number at its end counted up to the first free one ("Text1" to
    /// "Text2", "Phone 1" to "Phone 2"), or 2 and up after a name without one
    /// ("address.city2"). Where a field is named as the fields above it, so nothing below it
    /// can be, its last part alone.
    fn next_free(&self, name: &str) -> Option<String> {
        let first = |n: &str| (candidates(n).take(MOST_TRIES)).find(|c| self.free(c));
        first(name).or_else(|| name.rsplit_once('.').and_then(|(_, last)| first(last)))
    }
}

/// `name`, then the names after it, numbered on from the number at its end.
fn candidates(name: &str) -> impl Iterator<Item = String> + '_ {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let (stem, from) = match name[stem.len()..].parse::<u64>() {
        Ok(n) => (stem, n.saturating_add(1)),
        Err(_) => (name, 2),
    };
    std::iter::once(name.to_string()).chain((from..).map(move |k| format!("{stem}{k}")))
}

/// The references `o` holds, at any depth within it.
fn refs_in(o: &Object, out: &mut Vec<ObjectId>) {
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
fn rewrite(o: &Object, to: &HashMap<ObjectId, Object>, depth: usize) -> Object {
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

fn rewrite_dict(d: &Dictionary, to: &HashMap<ObjectId, Object>, depth: usize) -> Dictionary {
    let mut out = Dictionary::new();
    for (k, v) in d.iter() {
        out.set(k.clone(), rewrite(v, to, depth));
    }
    out
}

/// The font a field's text is set in, as `d`'s `/DA` names it.
fn da_font(d: &Dictionary) -> Option<Vec<u8>> {
    match d.get(b"DA").ok()? {
        Object::String(s, _) => parse_da(s).0,
        _ => None,
    }
}

/// `d`'s `/DA` naming its font as `renamed` says, when it names one renamed.
fn rename_da(d: &mut Dictionary, renamed: &HashMap<Vec<u8>, Vec<u8>>) {
    let Ok(Object::String(s, _)) = d.get(b"DA") else {
        return;
    };
    let (font, size, colour) = parse_da(s);
    if let Some(new) = font.and_then(|f| renamed.get(&f)) {
        let da = encode_da(new, size, colour.as_ref());
        d.set("DA", Object::String(da, StringFormat::Literal));
    }
}

/// The value a copy of a field of `kind` starts at, set in its dictionary `d`: its default;
/// a button off without one; a signature field none.
fn reset(d: &mut Dictionary, kind: &FieldKind) {
    match kind {
        FieldKind::Text { .. } | FieldKind::Choice { .. } => match d.get(b"DV").ok().cloned() {
            Some(dv) => d.set("V", dv),
            None => _ = d.remove(b"V"),
        },
        FieldKind::Check | FieldKind::Radio => {
            let dv = d.get(b"DV").ok().filter(|o| o.as_name().is_ok()).cloned();
            d.set("V", dv.unwrap_or_else(|| "Off".into()));
        }
        FieldKind::Signature => _ = d.remove(b"V"),
        FieldKind::Button => {}
    }
}

impl Pdf {
    /// Copy the fields the widgets `widgets` show, to paste ([`Pdf::paste_form_fields`]):
    /// each widget, with its field and everything they refer to but pages and other fields,
    /// which are found again by where they are and what they are named. A field locked or
    /// signed can be copied. Refused in an XFA-only form, and for a widget that is no field
    /// or isn't on a page.
    pub fn copy_form_fields(&self, widgets: &[(u32, u16)]) -> Result<CopiedFields> {
        if self.xfa_only() {
            bail!(XFA_ONLY);
        }
        let form = self.whole_form()?;
        let pages = self.page_ids();
        let mut copy = CopiedFields::default();
        for &w in widgets {
            let (field, node) = (form.iter())
                .find(|(_, n)| n.widgets.contains(&w))
                .ok_or_else(|| anyhow!("that isn't a form field"))?;
            let shown = (field.widgets.iter())
                .find(|x| x.id == w)
                .ok_or_else(|| anyhow!("\"{}\" isn't on a page", field.name))?;
            let page = pages.get(shown.page).copied();
            let turn = page.map_or(0, |p| self.page_rotation(p).rem_euclid(360));
            let at = match copy.fields.iter().position(|f| f.node == node.id) {
                Some(at) => at,
                None => {
                    let dict = (node.id != w)
                        .then(|| self.standalone(node.id, &field.kind))
                        .transpose()?;
                    let signed = field.kind == FieldKind::Signature
                        && self.doc.get_dictionary(node.id).is_ok_and(|d| d.has(b"V"));
                    copy.fields.push(CopiedField {
                        node: node.id,
                        name: field.name.clone(),
                        kind: field.kind.clone(),
                        dict,
                        whole: node.widgets.iter().all(|x| widgets.contains(x)),
                        signed,
                    });
                    copy.fields.len() - 1
                }
            };
            let mut dict = match node.id == w {
                true => self.standalone(w, &field.kind)?,
                false => self.doc.get_dictionary(w)?.clone(),
            };
            for key in PLACE_KEYS {
                dict.remove(key);
            }
            copy.widgets.push(CopiedWidget {
                dict,
                page: shown.page,
                bbox: shown.bbox,
                turn,
                field: at,
            });
        }
        self.gather(&mut copy, &form, &pages)?;
        Ok(copy)
    }

    /// Paste the fields `copied` on page `page_index` (zero-based), each widget's box where
    /// it was on its own page, moved by `by` (displayed-page points, y down), upright as it
    /// was there. Each is a field of its own, named with the next free number
    /// ([`Taken::next_free`]), at its default value and unlocked; a signature field
    /// unsigned. A radio group copied whole is a new group with its buttons' choices; a
    /// button copied without its whole group joins the group of its name, with the first
    /// free choice when its own is taken. What the fields refer to that the document holds
    /// as it is, such as the form's fonts, is used; a font the form names otherwise is
    /// added under another name. Returns the new widgets, in the order copied. Refused,
    /// with nothing changed, in an XFA-only form.
    pub fn paste_form_fields(
        &mut self,
        page_index: usize,
        copied: &CopiedFields,
        by: (f32, f32),
    ) -> Result<Vec<(u32, u16)>> {
        if self.xfa_only() {
            bail!(XFA_ONLY);
        }
        let page = self.page_id_at(page_index)?;
        self.atomically(|p| {
            let new = p.paste_on(page, copied, by)?;
            p.form_changed();
            Ok(new)
        })
    }

    /// Copy the fields the widgets `widgets` show to the pages `pages` (zero-based), the
    /// widgets' own pages passed over: each where it is on its own page, as far from the top
    /// left, upright on a turned page, moved together as little as keeps them on a smaller
    /// one. `same`: each copy a further widget of its field, so what is filled in one shows
    /// in all (a widget that was its field gets a field above it; a radio group's buttons of
    /// one choice turn on together); refused for a signature field ([`SIGNATURE_COPIES`])
    /// and a locked or signed field. Else each copy a field of its own, as
    /// [`Pdf::paste_form_fields`] makes it. Returns the new widgets, page by page. Refused,
    /// with nothing changed, for a page that isn't there and in an XFA-only form.
    pub fn copy_fields_to_pages(
        &mut self,
        widgets: &[(u32, u16)],
        pages: &[usize],
        same: bool,
    ) -> Result<Vec<(u32, u16)>> {
        if self.xfa_only() {
            bail!(XFA_ONLY);
        }
        let ids = self.page_ids();
        if let Some(i) = pages.iter().find(|&&i| i >= ids.len()) {
            bail!("there is no page {}", i + 1);
        }
        self.atomically(|p| {
            if same {
                for &w in widgets {
                    let (field, node) = p.widget_field(w)?;
                    if field.kind == FieldKind::Signature {
                        bail!(SIGNATURE_COPIES);
                    }
                    p.check_changeable(&field, &node, false)?;
                    if node.id == w {
                        p.split_field(w)?;
                    }
                }
            }
            let copied = p.copy_form_fields(widgets)?;
            let mut new = Vec::new();
            for &i in pages {
                if copied.widgets.iter().any(|w| w.page == i) {
                    continue;
                }
                let by = p.kept_on(ids[i], &copied);
                new.extend(match same {
                    true => p.paste_same_on(ids[i], &copied, by)?,
                    false => p.paste_on(ids[i], &copied, by)?,
                });
            }
            if same {
                p.in_unison(&copied)?;
            }
            p.form_changed();
            Ok(new)
        })
    }

    /// The pages (zero-based, in order) of the copies of the field the widget `widget`
    /// shows, its own among them, one for each: the field's widgets on a page; a checkbox's
    /// or radio button's with the same state as it ("on" as it is). One alone: it has none.
    pub fn form_field_copies(&self, widget: (u32, u16)) -> Result<Vec<usize>> {
        let (field, _) = self.widget_field(widget)?;
        let me = (field.widgets.iter())
            .find(|w| w.id == widget)
            .ok_or_else(|| anyhow!("\"{}\" isn't on a page", field.name))?;
        let button = matches!(field.kind, FieldKind::Check | FieldKind::Radio);
        let mut pages: Vec<usize> = (field.widgets.iter())
            .filter(|w| !button || w.on_state == me.on_state)
            .map(|w| w.page)
            .collect();
        pages.sort_unstable();
        Ok(pages)
    }

    /// Make the copy the widget `widget` shows ([`Pdf::form_field_copies`]) a field of its
    /// own, named as a separate copy is ([`Taken::next_free`]), showing what it showed; a
    /// radio button a choice of its own in its group instead, the first free, off. Refused,
    /// with nothing changed, for a field without copies, a locked or signed field and in an
    /// XFA-only form.
    pub fn separate_form_field(&mut self, widget: (u32, u16)) -> Result<()> {
        let (field, node) = self.widget_field(widget)?;
        self.check_changeable(&field, &node, false)?;
        let name = &field.name;
        if self.form_field_copies(widget)?.len() < 2 {
            bail!("\"{name}\" has no copies to separate it from");
        }
        let radio = field.kind == FieldKind::Radio;
        if !radio && self.holder_of(widget) != Some(node.id) {
            bail!("\"{name}\"'s copies are put together in a way LimarePDF can't take apart");
        }
        self.atomically(|p| {
            let state = p.on_state(widget);
            if radio {
                let state = state.ok_or_else(|| anyhow!("this radio button has no choice"))?;
                let free = p.free_choice(&node);
                p.rename_widget_state(widget, &state, &free)?;
                p.doc.get_dictionary_mut(widget)?.set("AS", "Off");
                p.form_changed();
                return Ok(());
            }
            let mut d = p.standalone(node.id, &field.kind)?;
            // A checkbox is on when it was on itself.
            if field.kind == FieldKind::Check {
                for key in [&b"V"[..], b"DV"] {
                    let v = d.get(key).and_then(Object::as_name).ok();
                    if v.is_some_and(|v| Some(v) != state.as_deref().map(str::as_bytes)) {
                        d.set(key, "Off");
                    }
                }
            }
            d.set("Kids", vec![Object::Reference(widget)]);
            let f = p.doc.add_object(d);
            let mut kids = p.list_of(Some(node.id))?;
            kids.retain(|o| o.as_reference().ok() != Some(widget));
            p.set_list(Some(node.id), kids)?;
            let mut taken = Taken::of(p)?;
            p.name_copy(f, name, &mut taken)?;
            p.doc.get_dictionary_mut(widget)?.set("Parent", f);
            p.calculated(&[widget])?;
            p.form_changed();
            Ok(())
        })
    }

    /// How far fields copied from another page move together to stay on page `page`: by as
    /// little as keeps their boxes on it, their left and top edges first when they can't all
    /// fit.
    fn kept_on(&self, page: ObjectId, c: &CopiedFields) -> (f32, f32) {
        let (_, w, h) = self.vis_down(page);
        let (mut left, mut top) = (f32::INFINITY, f32::INFINITY);
        let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
        for b in c.widgets.iter().map(|w| w.bbox) {
            (left, top) = (left.min(b[0]), top.min(b[1]));
            (right, bottom) = (right.max(b[2]), bottom.max(b[3]));
        }
        if !left.is_finite() {
            return (0.0, 0.0);
        }
        let by = |lo: f32, hi: f32, size: f32| (size - hi).min(0.0).max(-lo);
        (by(left, right, w), by(top, bottom, h))
    }

    /// The widgets of `c` put on page `page`, moved by `by`, each a further widget of the
    /// field it shows, shown as the field is.
    fn paste_same_on(
        &mut self,
        page: ObjectId,
        c: &CopiedFields,
        by: (f32, f32),
    ) -> Result<Vec<ObjectId>> {
        let to = self.bring(c)?;
        let renamed = self.put_fonts(c, &to)?;
        let place = Place {
            page,
            to_user: self.vis_down(page).0,
            turn: self.page_rotation(page).rem_euclid(360),
            by,
        };
        let mut new = Vec::with_capacity(c.widgets.len());
        for w in &c.widgets {
            let f = &c.fields[w.field];
            let d = self.new_widget(w, &place, &to, &renamed);
            let id = self.doc.add_object(d);
            self.attach(id, Some(f.node))?;
            self.push_annot(page, id)?;
            if matches!(f.kind, FieldKind::Check | FieldKind::Radio) {
                let v = self.inherited(f.node, b"V");
                self.show_state(id, v.as_ref())?;
            }
            if w.turn != place.turn {
                self.redraw(id)?;
            }
            new.push(id);
        }
        Ok(new)
    }

    /// The widget `w`, which is its field too (one dictionary), split in two: a new field in
    /// its place among the fields and in the form's calculation order, holding what is the
    /// field's ([`FIELD_ONLY`], its triggers, its text's font and alignment too), and `w` its
    /// widget.
    fn split_field(&mut self, w: ObjectId) -> Result<ObjectId> {
        let holder = self.holder_of(w);
        let mut d = self.doc.get_dictionary(w)?.clone();
        let mut f = Dictionary::new();
        for key in FIELD_ONLY {
            if let Some(v) = d.remove(key) {
                f.set(key.to_vec(), v);
            }
        }
        for key in [&b"DA"[..], b"Q"] {
            if let Ok(v) = d.get(key) {
                f.set(key.to_vec(), v.clone());
            }
        }
        if let Some(aa) = d.get(b"AA").ok().and_then(|o| self.dict_of(o)).cloned() {
            let (mut field, mut widget) = (Dictionary::new(), Dictionary::new());
            for (k, v) in aa.iter() {
                match FIELD_TRIGGERS.contains(&k.as_slice()) {
                    true => field.set(k.clone(), v.clone()),
                    false => widget.set(k.clone(), v.clone()),
                }
            }
            if !field.is_empty() {
                f.set("AA", field);
            }
            match widget.is_empty() {
                true => _ = d.remove(b"AA"),
                false => d.set("AA", widget),
            }
        }
        f.set("Kids", vec![Object::Reference(w)]);
        if let Some(h) = holder {
            f.set("Parent", h);
        }
        let id = self.doc.add_object(f);
        d.set("Parent", id);
        *self.doc.get_dictionary_mut(w)? = d;
        let swap = |list: &mut Vec<Object>| {
            for o in list.iter_mut().filter(|o| o.as_reference().ok() == Some(w)) {
                *o = Object::Reference(id);
            }
        };
        let mut list = self.list_of(holder)?;
        swap(&mut list);
        self.set_list(holder, list)?;
        let (at, mut co) = self.calculation_order()?;
        swap(&mut co);
        self.set_calculation_order(at, co)?;
        Ok(id)
    }

    /// The radio groups of `c`, given further buttons of the same choices, set to turn
    /// them on and off together.
    fn in_unison(&mut self, c: &CopiedFields) -> Result<()> {
        for f in c.fields.iter().filter(|f| f.kind == FieldKind::Radio) {
            let ff = (self.inherited(f.node, b"Ff"))
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0);
            if ff & IN_UNISON == 0 {
                self.doc
                    .get_dictionary_mut(f.node)?
                    .set("Ff", ff | IN_UNISON);
            }
        }
        Ok(())
    }

    /// The field node `id`'s dictionary as a field of its own: without its kids, parent and
    /// name, what it inherits from the fields above it and the form written in it; a
    /// signature field without its signature.
    fn standalone(&self, id: ObjectId, kind: &FieldKind) -> Result<Dictionary> {
        let mut d = self.doc.get_dictionary(id)?.clone();
        for key in [&b"Kids"[..], b"Parent", b"T"] {
            d.remove(key);
        }
        for key in INHERITED {
            if !d.has(key) {
                if let Some(v) = self.inherited(id, key) {
                    d.set(key.to_vec(), v);
                }
            }
        }
        if !d.has(b"DA") {
            let da = self.acro_form().and_then(|f| f.get(b"DA").ok()).cloned();
            if let Some(da) = da {
                d.set("DA", da);
            }
        }
        if *kind == FieldKind::Signature {
            d.remove(b"V");
        }
        Ok(d)
    }

    /// What the widgets and fields of `copy` refer to, put in it: the objects, the pages and
    /// other fields as [`Outside`], their drawings' objects as their own, and the form's
    /// fonts their text is set in.
    fn gather(
        &self,
        copy: &mut CopiedFields,
        form: &[(crate::Field, crate::forms::Node)],
        pages: &[ObjectId],
    ) -> Result<()> {
        let page_at: HashMap<ObjectId, usize> =
            pages.iter().enumerate().map(|(i, &p)| (p, i)).collect();
        let mut named: HashMap<ObjectId, &str> = HashMap::new();
        for (f, n) in form {
            named.insert(n.id, &f.name);
            for &w in &n.widgets {
                named.insert(w, &f.name);
            }
        }
        let roots: Vec<&Dictionary> = (copy.widgets.iter().map(|w| &w.dict))
            .chain(copy.fields.iter().filter_map(|f| f.dict.as_ref()))
            .collect();
        let mut fonts: Vec<(Vec<u8>, Object)> = Vec::new();
        for name in roots.iter().filter_map(|d| da_font(d)) {
            if !fonts.iter().any(|(n, _)| *n == name) {
                if let Some(f) = self.dr_font(&name) {
                    fonts.push((name, f));
                }
            }
        }
        let mut own = BTreeSet::new();
        for w in &copy.widgets {
            if let Ok(ap) = w.dict.get(b"AP") {
                self.own_of(ap, &mut own, 0);
            }
        }
        let mut stack = Vec::new();
        for d in &roots {
            for (_, v) in d.iter() {
                refs_in(v, &mut stack);
            }
        }
        for (_, f) in &fonts {
            refs_in(f, &mut stack);
        }
        while let Some(id) = stack.pop() {
            if copy.objects.contains_key(&id) || copy.outside.contains_key(&id) {
                continue;
            }
            if let Some(&i) = page_at.get(&id) {
                copy.outside.insert(id, Outside::Page(i));
                continue;
            }
            if let Some(n) = named.get(&id) {
                copy.outside.insert(id, Outside::Field(n.to_string()));
                continue;
            }
            let Ok(o) = self.doc.get_object(id) else {
                continue;
            };
            if copy.objects.len() >= MOST_OBJECTS {
                bail!("these fields refer to too much of the document to be copied");
            }
            refs_in(o, &mut stack);
            copy.objects.insert(id, o.clone());
        }
        copy.own = own;
        copy.fonts = fonts;
        Ok(())
    }

    /// The objects of a widget's drawings `o` (its `/AP`): their dictionaries of states and
    /// the drawings themselves, not what the drawings use.
    fn own_of(&self, o: &Object, own: &mut BTreeSet<ObjectId>, depth: usize) {
        if depth > 3 {
            return;
        }
        match o {
            Object::Reference(id) => {
                own.insert(*id);
                if let Ok(Object::Dictionary(d)) = self.doc.get_object(*id) {
                    for (_, v) in d.iter() {
                        self.own_of(v, own, depth + 1);
                    }
                }
            }
            Object::Dictionary(d) => {
                for (_, v) in d.iter() {
                    self.own_of(v, own, depth + 1);
                }
            }
            _ => {}
        }
    }

    fn paste_on(
        &mut self,
        page: ObjectId,
        c: &CopiedFields,
        by: (f32, f32),
    ) -> Result<Vec<ObjectId>> {
        let to = self.bring(c)?;
        let renamed = self.put_fonts(c, &to)?;
        let mut taken = Taken::of(self)?;
        let place = Place {
            page,
            to_user: self.vis_down(page).0,
            turn: self.page_rotation(page).rem_euclid(360),
            by,
        };
        let mut new = vec![(0, 0); c.widgets.len()];
        for (i, f) in c.fields.iter().enumerate() {
            let shown: Vec<usize> = (0..c.widgets.len())
                .filter(|&w| c.widgets[w].field == i)
                .collect();
            let made = |p: &Pdf, w: usize| p.new_widget(&c.widgets[w], &place, &to, &renamed);
            let turned = (shown.iter()).any(|&w| c.widgets[w].turn != place.turn);
            match (&f.kind, &f.dict) {
                (FieldKind::Radio, Some(group)) => {
                    let joined = match f.whole {
                        true => None,
                        false => self.group_named(&f.name)?,
                    };
                    let g = match joined {
                        Some(g) => g,
                        None => {
                            let mut d = rewrite_dict(group, &to, 0);
                            rename_da(&mut d, &renamed);
                            reset(&mut d, &f.kind);
                            d.set("Kids", Vec::<Object>::new());
                            let g = self.doc.add_object(d);
                            self.name_copy(g, &f.name, &mut taken)?;
                            g
                        }
                    };
                    for &w in &shown {
                        let d = made(self, w);
                        let id = self.doc.add_object(d);
                        self.attach(id, Some(g))?;
                        self.push_annot(page, id)?;
                        if joined.is_some() {
                            self.free_state(id)?;
                        }
                        new[w] = id;
                    }
                    let v = self.doc.get_dictionary(g)?.get(b"V").ok().cloned();
                    for &w in &shown {
                        self.show_state(new[w], v.as_ref())?;
                        if turned {
                            self.redraw(new[w])?;
                        }
                    }
                }
                (kind, Some(field)) => {
                    for &w in &shown {
                        let mut d = rewrite_dict(field, &to, 0);
                        rename_da(&mut d, &renamed);
                        let was = d.get(b"V").ok().cloned();
                        reset(&mut d, kind);
                        let now = d.get(b"V").ok().cloned();
                        d.set("Kids", Vec::<Object>::new());
                        let fid = self.doc.add_object(d);
                        self.name_copy(fid, &f.name, &mut taken)?;
                        let d = made(self, w);
                        let id = self.doc.add_object(d);
                        self.attach(id, Some(fid))?;
                        self.push_annot(page, id)?;
                        self.settle(id, f, was != now, turned, now.as_ref())?;
                        new[w] = id;
                    }
                }
                (kind, None) => {
                    for &w in &shown {
                        let mut d = made(self, w);
                        let was = d.get(b"V").ok().cloned();
                        reset(&mut d, kind);
                        let now = d.get(b"V").ok().cloned();
                        let id = self.doc.add_object(d);
                        self.name_copy(id, &f.name, &mut taken)?;
                        self.push_annot(page, id)?;
                        self.settle(id, f, was != now, turned, now.as_ref())?;
                        new[w] = id;
                    }
                }
            }
        }
        self.calculated(&new)?;
        Ok(new)
    }

    /// The objects of `c` put in the document, each new but for one the document holds as
    /// it is (the form's fonts, in the document copied from): what each reference of the
    /// copy now refers to, null for what is gone.
    fn bring(&mut self, c: &CopiedFields) -> Result<HashMap<ObjectId, Object>> {
        let pages = self.page_ids();
        let form = if c.outside.values().any(|o| matches!(o, Outside::Field(_))) {
            self.whole_form()?
        } else {
            Vec::new()
        };
        let mut to = HashMap::new();
        for (&id, out) in &c.outside {
            let now = match out {
                Outside::Page(i) => pages.get(*i).map(|&p| Object::Reference(p)),
                Outside::Field(n) => (form.iter())
                    .find(|(f, _)| f.name == *n)
                    .map(|(_, node)| Object::Reference(node.id)),
            };
            to.insert(id, now.unwrap_or(Object::Null));
        }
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
        Ok(to)
    }

    /// Whether the document holds the object `id` of the copy `c` as it is: the same, and
    /// the same objects in it at any depth; never one of the widgets' drawings.
    fn same(
        &self,
        c: &CopiedFields,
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
        c: &CopiedFields,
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

    /// The fonts of `c`'s fields in the form's fonts: under their names, or where the form
    /// holds another font under one, under a free name. Returns the names changed.
    fn put_fonts(
        &mut self,
        c: &CopiedFields,
        to: &HashMap<ObjectId, Object>,
    ) -> Result<HashMap<Vec<u8>, Vec<u8>>> {
        let mut renamed = HashMap::new();
        for (name, font) in &c.fonts {
            let font = rewrite(font, to, 0);
            let shown = |p: &Pdf, o: &Object| p.doc.dereference(o).ok().map(|(_, o)| o.clone());
            let name = match self.dr_font(name) {
                None => name.clone(),
                Some(have) if have == font || shown(self, &have) == shown(self, &font) => continue,
                Some(_) => {
                    let stem = String::from_utf8_lossy(name).into_owned();
                    let free = (numbered(&stem))
                        .find(|n| self.dr_font(n.as_bytes()).is_none())
                        .expect("some number is free");
                    renamed.insert(name.clone(), free.clone().into_bytes());
                    free.into_bytes()
                }
            };
            let id = match font {
                Object::Reference(id) => id,
                Object::Null => continue,
                o => self.doc.add_object(o),
            };
            self.add_dr_font(&name, id)?;
        }
        Ok(renamed)
    }

    /// The copied widget `w` as a new widget at `place`: in its box moved there, unlocked,
    /// as upright as it was, its references and font as now in the document.
    fn new_widget(
        &self,
        w: &CopiedWidget,
        place: &Place,
        to: &HashMap<ObjectId, Object>,
        renamed: &HashMap<Vec<u8>, Vec<u8>>,
    ) -> Dictionary {
        let mut d = rewrite_dict(&w.dict, to, 0);
        rename_da(&mut d, renamed);
        let (b, (dx, dy)) = (w.bbox, place.by);
        let shown = [b[0] + dx, b[1] + dy, b[2] + dx, b[3] + dy];
        d.set("Rect", nums(&mx::transform_rect(place.to_user, shown)));
        d.set("P", place.page);
        let flags = d.get(b"F").and_then(Object::as_i64).unwrap_or(0);
        if flags & LOCKED != 0 {
            d.set("F", flags & !LOCKED);
        }
        d.remove(b"AS");
        if w.turn != place.turn {
            let mk = d.get(b"MK").ok().and_then(|o| self.dict_of(o));
            let mut mk = mk.cloned().unwrap_or_default();
            let r = mk.get(b"R").and_then(Object::as_i64).unwrap_or(0);
            match (r - w.turn + place.turn).rem_euclid(360) {
                0 => _ = mk.remove(b"R"),
                r => mk.set("R", r),
            }
            d.set("MK", mk);
        }
        d
    }

    /// Name the new field node `id` as a copy of the field `name` ([`Taken::next_free`]) and
    /// put it in the form, below the fields its name puts it under, made when missing.
    fn name_copy(&mut self, id: ObjectId, name: &str, taken: &mut Taken) -> Result<()> {
        let new = (taken.next_free(name))
            .ok_or_else(|| anyhow!("no name is free for a copy of \"{name}\""))?;
        taken.take(&new);
        let (holder, last) = match new.rsplit_once('.') {
            Some((path, last)) => (Some(self.path_node(path)?), last),
            None => (None, new.as_str()),
        };
        let t = Object::String(encode_text(last), StringFormat::Literal);
        self.doc.get_dictionary_mut(id)?.set("T", t);
        self.attach(id, holder)
    }

    /// The radio group named `name` a button copied without it joins: one that can take
    /// buttons, not locked nor a button of its own.
    fn group_named(&self, name: &str) -> Result<Option<ObjectId>> {
        let found = (self.whole_form()?.into_iter()).find(|(f, _)| f.name == name);
        Ok(found
            .filter(|(f, n)| {
                f.kind == FieldKind::Radio
                    && !n.widgets.contains(&n.id)
                    && self.check_changeable(f, n, false).is_ok()
            })
            .map(|(_, n)| n.id))
    }

    /// The radio button widget `w`, just put in a group, given the first free choice when
    /// another button of the group has its own.
    fn free_state(&mut self, w: ObjectId) -> Result<()> {
        let (_, node) = self.widget_field(w)?;
        let Some(state) = self.on_state(w) else {
            return Ok(());
        };
        let export = button_export(&state, &node.opt);
        let taken = (node.widgets.iter().filter(|&&x| x != w))
            .filter_map(|&x| self.on_state(x))
            .any(|s| s == state || button_export(&s, &node.opt) == export);
        if taken {
            let free = self.free_choice(&node);
            self.rename_widget_state(w, &state, &free)?;
        }
        Ok(())
    }

    /// The button widget `w` shown on when its field's value `v` is its state, else off.
    fn show_state(&mut self, w: ObjectId, v: Option<&Object>) -> Result<()> {
        let on = self.on_state(w);
        let v = v.and_then(|v| v.as_name().ok());
        let state: Object = match (on, v) {
            (Some(s), Some(v)) if s.as_bytes() == v => Object::Name(v.to_vec()),
            _ => "Off".into(),
        };
        self.doc.get_dictionary_mut(w)?.set("AS", state);
        Ok(())
    }

    /// The new widget `w` of a copy of the field `f`, its value `v`, shown as it is: a
    /// button's state set; drawn again when its value changed, when it is turned on its page
    /// as it wasn't, and for a signature field that was signed.
    fn settle(
        &mut self,
        w: ObjectId,
        f: &CopiedField,
        changed: bool,
        turned: bool,
        v: Option<&Object>,
    ) -> Result<()> {
        let draw = match f.kind {
            FieldKind::Check | FieldKind::Radio => {
                self.show_state(w, v)?;
                turned
            }
            FieldKind::Text { .. } | FieldKind::Choice { .. } => changed || turned,
            FieldKind::Signature => f.signed || turned,
            FieldKind::Button => false,
        };
        if draw {
            self.redraw(w)?;
        }
        Ok(())
    }

    fn redraw(&mut self, w: ObjectId) -> Result<()> {
        let (field, node) = self.widget_field(w)?;
        self.draw_as_it_is(&field, &node, w)
    }

    /// The new fields among the widgets `new` that calculate their value put in the form's
    /// calculation order (`/CO`), as readers run only the calculations listed there.
    fn calculated(&mut self, new: &[ObjectId]) -> Result<()> {
        let mut nodes = Vec::new();
        for &w in new {
            let (_, node) = self.widget_field(w)?;
            let aa = (self.doc.get_dictionary(node.id).ok())
                .and_then(|d| d.get(b"AA").ok())
                .and_then(|o| self.dict_of(o));
            if aa.is_some_and(|aa| aa.has(b"C")) && !nodes.contains(&node.id) {
                nodes.push(node.id);
            }
        }
        if nodes.is_empty() {
            return Ok(());
        }
        let (at, mut list) = self.calculation_order()?;
        list.extend(nodes.into_iter().map(Object::Reference));
        self.set_calculation_order(at, list)
    }

    /// The form's calculation order (`/CO`), and the array object it is in when it is one.
    fn calculation_order(&mut self) -> Result<(Option<ObjectId>, Vec<Object>)> {
        let form = self.acro_form_id()?;
        let co = self.doc.get_dictionary(form)?.get(b"CO").ok();
        let at = co.and_then(|o| o.as_reference().ok());
        let list = match co.map(|o| self.doc.dereference(o)) {
            Some(Ok((_, Object::Array(a)))) => a.clone(),
            _ => Vec::new(),
        };
        Ok((at, list))
    }

    /// Write `list` as the form's calculation order, in the array object `at` when it is
    /// one; none written when there was none and `list` is empty.
    fn set_calculation_order(&mut self, at: Option<ObjectId>, list: Vec<Object>) -> Result<()> {
        match at {
            Some(r) if self.doc.get_object(r).is_ok_and(|o| o.as_array().is_ok()) => {
                *self.doc.get_object_mut(r)? = Object::Array(list);
            }
            _ => {
                let form = self.acro_form_id()?;
                let d = self.doc.get_dictionary_mut(form)?;
                if !list.is_empty() || d.has(b"CO") {
                    d.set("CO", list);
                }
            }
        }
        Ok(())
    }
}

/// Where a paste puts the widgets: the page, its matrix from displayed points to its own,
/// how far it is turned, and how far the boxes move.
struct Place {
    page: ObjectId,
    to_user: mx::M,
    turn: i64,
    by: (f32, f32),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy's name: its own, then the number at its end counted up, or 2 and up.
    #[test]
    fn candidates_count_up_from_the_number_at_the_end() {
        let first = |n: &str| candidates(n).take(3).collect::<Vec<_>>();
        assert_eq!(first("Text1"), ["Text1", "Text2", "Text3"]);
        assert_eq!(first("Phone 9"), ["Phone 9", "Phone 10", "Phone 11"]);
        assert_eq!(
            first("address.city"),
            ["address.city", "address.city2", "address.city3"]
        );
        assert_eq!(first("7"), ["7", "8", "9"]);
        let huge = "Big99999999999999999999999";
        assert_eq!(candidates(huge).nth(1).unwrap(), format!("{huge}2"));
    }

    /// A name is free when no field has it, none is below it, and it isn't below a field.
    #[test]
    fn a_name_below_a_field_or_holding_fields_isnt_free() {
        let mut t = Taken::default();
        t.take("Text1");
        t.take("address.city");
        assert!(!t.free("Text1") && t.free("Text2"));
        assert!(!t.free("address") && !t.free("address.city"));
        assert!(t.free("address.city2") && !t.free("Text1.part"));
        assert_eq!(t.next_free("Text1").as_deref(), Some("Text2"));
        assert_eq!(t.next_free("address").as_deref(), Some("address2"));
        // Below a field, every number is: the last part alone.
        assert_eq!(t.next_free("Text1.part").as_deref(), Some("part"));
    }
}
