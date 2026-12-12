//! What a form's push buttons do (#401): the actions a click runs, read without running
//! anything, and the changes to the form some of them make (putting fields back to their
//! defaults, showing or hiding fields), made; a button's actions written, as its properties
//! give them ([`ButtonStep`]).
//!
//! A click gives the button the keyboard, running what that runs (`/AA /Fo`, #426), then its
//! mouse-down actions (`/AA /D`), then its own action (`/A`), or, when it has none, its
//! mouse-up actions (`/AA /U`), as Acrobat does; each followed by the
//! actions it chains (`/Next`). Scripts never run: a button's script is named, as is anything
//! else LimarePDF doesn't do ([`Unfollowed`], as links name them). A hybrid form's button with
//! none does what its XFA click script does, when that is one call LimarePDF knows (#236).

use crate::annots::HIDDEN;
use crate::doc::decode_text;
use crate::form_make::text;
use crate::forms::{self, LeftOut, Reach, MAX_DEPTH, MAX_FIELDS};
use crate::links::{uri_target, web_link, LinkTarget, Unfollowed};
use crate::xfa::Click;
use crate::{Pdf, Widget};
use anyhow::{bail, Result};
use lopdf::{dictionary, Dictionary, Object, ObjectId, StringFormat};
use std::collections::{HashMap, HashSet};

/// The most actions a click runs: chains past it are cut there.
pub const MAX_BUTTON_ACTIONS: usize = 32;
/// The most entries of the actions' chains looked at for one click, actions or not: a
/// malformed list of lists stops there.
const MAX_LOOKED: usize = 1024;

// Flags of a send (`SubmitForm`), as bit masks.
const SEND_HTML: i64 = 1 << 2;
const SEND_XFDF: i64 = 1 << 5;
const SEND_PDF: i64 = 1 << 8;

/// What one of a button's actions does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ButtonAction {
    /// Put fields back to their defaults (`ResetForm`).
    Reset(ResetFields),
    /// Show or hide fields and annotations (`Hide`).
    ShowHide(ShowHide),
    /// Go to a page of this document (zero-based): `GoTo`, or one of the page moves.
    Page(usize),
    /// Open a web page or an email address (`URI`), as the file gives it.
    Uri(String),
    /// Print the document (`Named Print`, Acrobat's menu item).
    Print,
    /// Save the document under another name (`Named SaveAs`, Acrobat's menu item).
    SaveAs,
    /// Fill the form in from a form data file, named as the button names it (`ImportData`).
    Import(String),
    /// Send the form somewhere (`SubmitForm`).
    Send(Sending),
    /// What LimarePDF doesn't do: a script, another file, a program, another action or a
    /// place the document doesn't have.
    Unfollowed(Unfollowed),
}

impl ButtonAction {
    /// Whether LimarePDF makes actions of this kind for a button: resets, showing or hiding
    /// fields, going to a page, opening an address, printing, saving as a new file and
    /// importing form data. Not sending (#413), nor what it doesn't do: those a button has
    /// are kept as the file has them.
    pub fn made(&self) -> bool {
        !matches!(self, ButtonAction::Send(_) | ButtonAction::Unfollowed(_))
    }
}

/// One of a push button's click actions as its properties hold it (#401's stage 2): what it
/// does, and for one read from the file, the action as the file has it, written back as it
/// was while what it does is unchanged. Actions LimarePDF doesn't make ([`ButtonAction::made`])
/// can be moved or taken away, never changed.
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonStep {
    does: ButtonAction,
    /// What it did when read, and the action as the file has it, without its `/Next`.
    read: Option<Box<(ButtonAction, Dictionary)>>,
}

impl ButtonStep {
    /// A new action, written as a standard one: of a kind LimarePDF makes
    /// ([`ButtonAction::made`]), else refused when written.
    pub fn new(does: ButtonAction) -> Self {
        Self { does, read: None }
    }

    /// What it does.
    pub fn does(&self) -> &ButtonAction {
        &self.does
    }

    /// What it does, to change: `None` for an action LimarePDF doesn't make, kept as it is.
    pub fn does_mut(&mut self) -> Option<&mut ButtonAction> {
        match self.does.made() {
            true => Some(&mut self.does),
            false => None,
        }
    }

    /// Whether the file has it as an action, as read: not a new one, nor what a hybrid form's
    /// button does through its XFA part (#236).
    pub(crate) fn in_file(&self) -> bool {
        self.read.is_some()
    }
}

/// Which fields a reset puts back to their defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResetFields {
    /// Every field.
    All,
    /// The fields named, by their full names, each with the fields below it.
    Only(Vec<String>),
    /// Every field but those named and the fields below them.
    AllBut(Vec<String>),
}

impl ResetFields {
    /// Whether the field named `name` (in full) is reset.
    pub fn takes(&self, name: &str) -> bool {
        match self {
            ResetFields::All => true,
            ResetFields::Only(names) => under(name, names),
            ResetFields::AllBut(names) => !under(name, names),
        }
    }
}

/// What showing or hiding affects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShowHide {
    /// Hide them, or show them.
    pub hide: bool,
    /// Fields by their full names: every widget of each, and of the fields below it.
    pub fields: Vec<String>,
    /// Annotations named by themselves: a field's widget, or another annotation.
    pub annots: Vec<(u32, u16)>,
}

/// Where a send button sends the form, and what it sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sending {
    /// The address, as the file gives it: `mailto:` and an email address, a web address, or
    /// something else.
    pub to: String,
    pub what: Sent,
}

impl Sending {
    /// The email address it goes to, without `mailto:` or what follows `?`, when it goes to
    /// one.
    pub fn email(&self) -> Option<&str> {
        let to = self.to.trim();
        let rest = to.get(..7).filter(|s| s.eq_ignore_ascii_case("mailto:"))?;
        let address = to[rest.len()..].split('?').next()?.trim();
        (!address.is_empty()).then_some(address)
    }
}

/// What a send button sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// The whole document, as a PDF.
    Pdf,
    /// The form's values, as FDF.
    Fdf,
    /// The form's values, as XFDF.
    Xfdf,
    /// The form's values, as a web page's form sends them.
    Html,
}

/// Whether the field named `name` is one of `names` or below one.
fn under(name: &str, names: &[String]) -> bool {
    names.iter().any(|n| {
        name.strip_prefix(n.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    })
}

/// A click's actions being read.
struct Reading {
    pages: HashMap<ObjectId, usize>,
    /// The button's page (zero-based) and the document's page count.
    here: usize,
    count: usize,
    /// The objects reached: each is read once.
    seen: HashSet<ObjectId>,
    /// The actions and lists looked at.
    looked: usize,
    /// Each action read that does something, with the action as the file has it.
    out: Vec<(ButtonAction, Dictionary)>,
    /// The actions read, done or not.
    taken: usize,
}

impl Pdf {
    /// What clicking the push button widget `w` does, in the order a click does it: what
    /// getting the keyboard runs (`/AA /Fo`, as a click gives it the keyboard first, #426),
    /// its mouse-down actions (`/AA /D`), then its own (`/A`), or its mouse-up ones (`/AA /U`)
    /// when it has none; each followed by those it chains (`/Next`). An action reached again
    /// isn't read again, and a click takes at most [`MAX_BUTTON_ACTIONS`]. Scripts that hold
    /// nothing are left out, as are actions of no kind. A hybrid form's button with none does
    /// what its XFA click script does, when LimarePDF knows the call (#236).
    pub fn button_actions(&self, w: &Widget) -> Vec<ButtonAction> {
        self.click(w.id, w.page)
            .into_iter()
            .map(|(a, _)| a)
            .collect()
    }

    /// The push button widget `widget`'s click actions as its properties hold them
    /// ([`ButtonStep`]), as [`Pdf::button_actions`] reads them: what a hybrid form's button
    /// does through its XFA part as a new action, written as one when the button changes.
    pub(crate) fn click_steps(&self, widget: ObjectId) -> Vec<ButtonStep> {
        let page = self.annot_page(widget).ok();
        let here = page.and_then(|p| self.page_index().get(&p).copied());
        let read = self.click(widget, here.unwrap_or(0)).into_iter();
        read.map(|(does, action)| ButtonStep {
            read: action.map(|mut action| {
                action.remove(b"Next");
                Box::new((does.clone(), action))
            }),
            does,
        })
        .collect()
    }

    /// [`Pdf::button_actions`] of the widget `id` on page `here` (zero-based), each with the
    /// action as the file has it; or, when the file has none that does anything, what a click
    /// does through a hybrid form's XFA part ([`Pdf::xfa_button`]), with none.
    fn click(&self, id: ObjectId, here: usize) -> Vec<(ButtonAction, Option<Dictionary>)> {
        let own = self.own_click(id, here);
        if own.is_empty() {
            return self.xfa_button(id).map(|a| (a, None)).into_iter().collect();
        }
        own.into_iter().map(|(a, d)| (a, Some(d))).collect()
    }

    /// What a click on the push button widget `id` does through a hybrid form's XFA part
    /// (#236): Adobe's form designer gives such a button no action of its own, and Adobe
    /// Reader runs its XFA click script, which LimarePDF follows when it is one call it knows
    /// ([`Pdf::xfa_click`]): opening an address as a link opens it, printing, saving as a new
    /// file, resetting the form, or going to a page the document has.
    fn xfa_button(&self, id: ObjectId) -> Option<ButtonAction> {
        if !self.has_xfa() {
            return None;
        }
        Some(match self.xfa_click(&self.node_name(id)?)? {
            Click::Uri(u) => match uri_target(&u) {
                LinkTarget::Uri(u) => ButtonAction::Uri(u),
                LinkTarget::Page(n) => ButtonAction::Page(n),
                LinkTarget::Unfollowed(u) => ButtonAction::Unfollowed(u),
            },
            Click::Print => ButtonAction::Print,
            Click::SaveAs => ButtonAction::SaveAs,
            Click::Reset => ButtonAction::Reset(ResetFields::All),
            Click::Page(n) if n < self.page_count() => ButtonAction::Page(n),
            Click::Page(_) => return None,
        })
    }

    /// The widget `id`'s own click actions, on page `here`, each with the action as the file
    /// has it.
    fn own_click(&self, id: ObjectId, here: usize) -> Vec<(ButtonAction, Dictionary)> {
        let Ok(d) = self.doc.get_dictionary(id) else {
            return Vec::new();
        };
        let aa = d.get(b"AA").ok().and_then(|o| self.dict_of(o));
        let on = |key: &[u8]| aa.and_then(|aa| aa.get(key).ok());
        let own = d.get(b"A").ok().filter(|o| self.dict_of(o).is_some());
        let mut r = Reading {
            pages: self.page_index(),
            here,
            count: self.page_count(),
            seen: HashSet::new(),
            looked: 0,
            out: Vec::new(),
            taken: 0,
        };
        // A click gives the button the keyboard first, so what that runs (`/Fo`) comes first,
        // as in Acrobat (#426); then mouse down, and its own action or else mouse up.
        let click = [on(b"Fo"), on(b"D"), own.or_else(|| on(b"U"))];
        for o in click.into_iter().flatten() {
            self.chain(o, &mut r, 0);
        }
        r.out
    }

    /// Read the action or list of actions `o`, `depth` lists and chains deep, and those it
    /// chains.
    fn chain(&self, o: &Object, r: &mut Reading, depth: usize) {
        if r.taken >= MAX_BUTTON_ACTIONS || r.looked >= MAX_LOOKED || depth > MAX_DEPTH {
            return;
        }
        r.looked += 1;
        let Ok((id, o)) = self.doc.dereference(o) else {
            return;
        };
        if id.is_some_and(|id| !r.seen.insert(id)) {
            return;
        }
        match o {
            Object::Array(list) => {
                for o in list {
                    self.chain(o, r, depth + 1);
                }
            }
            Object::Dictionary(action) => {
                r.taken += 1;
                if let Some(a) = self.button_action(action, r) {
                    r.out.push((a, action.clone()));
                }
                if let Ok(next) = action.get(b"Next") {
                    self.chain(next, r, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// What one action does; `None` for one that does nothing.
    fn button_action(&self, a: &Dictionary, r: &Reading) -> Option<ButtonAction> {
        let kind = a.get(b"S").ok().and_then(|o| self.name_value(o))?;
        let named = a.get(b"N").ok().and_then(|o| self.name_value(o));
        Some(match (kind, named) {
            (b"ResetForm", _) => ButtonAction::Reset(self.reset_fields_of(a)),
            (b"Hide", _) => ButtonAction::ShowHide(self.show_hide_of(a)),
            (b"ImportData", _) => ButtonAction::Import(self.file_named(a).unwrap_or_default()),
            (b"SubmitForm", _) => ButtonAction::Send(self.sending_of(a)),
            (b"Named", Some(b"Print")) => ButtonAction::Print,
            (b"Named", Some(b"SaveAs")) => ButtonAction::SaveAs,
            (b"JavaScript", _) if self.no_script(a) => return None,
            _ => match self.action_target(a, &r.pages, r.here, r.count) {
                LinkTarget::Page(n) => ButtonAction::Page(n),
                LinkTarget::Uri(u) => ButtonAction::Uri(u),
                LinkTarget::Unfollowed(u) => ButtonAction::Unfollowed(u),
            },
        })
    }

    /// The fields a reset puts back: those its list names (`/Fields`), or all but them
    /// (`/Flags` 1); every field when it has no list, or one of none to leave out.
    fn reset_fields_of(&self, a: &Dictionary) -> ResetFields {
        let Ok(list) = a.get(b"Fields") else {
            return ResetFields::All;
        };
        let names = self.fields_named(list);
        let flags = a.get(b"Flags").ok().and_then(|o| self.int_value(o));
        match flags.unwrap_or(0) & 1 != 0 {
            true if names.is_empty() => ResetFields::All,
            true => ResetFields::AllBut(names),
            false => ResetFields::Only(names),
        }
    }

    /// What a show or hide (`Hide`) affects: `/T`, an annotation, a field or a field's full
    /// name, or a list of them; hidden unless `/H` is false.
    fn show_hide_of(&self, a: &Dictionary) -> ShowHide {
        let hide = a.get(b"H").ok().and_then(|o| self.doc.dereference(o).ok());
        let hide = !matches!(hide, Some((_, Object::Boolean(false))));
        let mut out = ShowHide {
            hide,
            fields: Vec::new(),
            annots: Vec::new(),
        };
        for o in self.entries(a.get(b"T").ok()) {
            match o {
                Object::Reference(id) if self.is_annotation(*id) => {
                    if !out.annots.contains(id) {
                        out.annots.push(*id);
                    }
                }
                o => {
                    if let Some(n) = self.field_named_by(o) {
                        if !out.fields.contains(&n) {
                            out.fields.push(n);
                        }
                    }
                }
            }
        }
        out
    }

    /// Where a send (`SubmitForm`) goes and what it sends.
    fn sending_of(&self, a: &Dictionary) -> Sending {
        let flags = a.get(b"Flags").ok().and_then(|o| self.int_value(o));
        let flags = flags.unwrap_or(0);
        let what = if flags & SEND_PDF != 0 {
            Sent::Pdf
        } else if flags & SEND_HTML != 0 {
            Sent::Html
        } else if flags & SEND_XFDF != 0 {
            Sent::Xfdf
        } else {
            Sent::Fdf
        };
        Sending {
            to: self.file_named(a).unwrap_or_default(),
            what,
        }
    }

    /// Whether a script action holds nothing to run: no script, or one of only spaces and
    /// line breaks. One that can't be read may hold something.
    fn no_script(&self, a: &Dictionary) -> bool {
        let Some(js) = a.get(b"JS").ok().and_then(|o| self.doc.dereference(o).ok()) else {
            return true;
        };
        let text = match js.1 {
            Object::String(s, _) => decode_text(s),
            Object::Stream(s) => match s.decompressed_content_with_limit(crate::MAX_CONTENT) {
                Ok(data) => decode_text(&data),
                Err(_) => return false,
            },
            _ => return false,
        };
        text.trim().is_empty()
    }

    /// The fields' full names a list of fields (`/Fields`) gives, each once, by name or by
    /// object.
    fn fields_named(&self, list: &Object) -> Vec<String> {
        let mut names = Vec::new();
        for o in self.entries(Some(list)) {
            if let Some(n) = self.field_named_by(o) {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        names
    }

    /// The entries of a list, the first [`MAX_FIELDS`], or the one entry not in a list, as
    /// written (a reference to an object stays one).
    fn entries<'a>(&'a self, o: Option<&'a Object>) -> Vec<&'a Object> {
        let Some(o) = o else {
            return Vec::new();
        };
        match self.doc.dereference(o) {
            Ok((_, Object::Array(a))) => a.iter().take(MAX_FIELDS).collect(),
            Ok(_) => vec![o],
            Err(_) => Vec::new(),
        }
    }

    /// The full name of the field an entry names: by its name, or by its object.
    fn field_named_by(&self, o: &Object) -> Option<String> {
        let name = match o {
            Object::Reference(id) if self.doc.get_dictionary(*id).is_ok() => self.node_name(*id)?,
            o => self.text_value(o)?,
        };
        (!name.is_empty()).then_some(name)
    }

    /// A node of the field tree's full name: its parents' names and its own (`/T`), joined
    /// by dots, as [`Pdf::form_fields`] names fields; `None` past [`MAX_DEPTH`] parents.
    fn node_name(&self, id: ObjectId) -> Option<String> {
        let mut parts = Vec::new();
        let mut at = Some(id);
        for _ in 0..=MAX_DEPTH + 1 {
            let Some(here) = at else {
                parts.reverse();
                return Some(parts.join("."));
            };
            let d = self.doc.get_dictionary(here).ok()?;
            if let Some(t) = d.get(b"T").ok().and_then(|o| self.text_value(o)) {
                parts.push(t);
            }
            at = d.get(b"Parent").and_then(Object::as_reference).ok();
        }
        None
    }

    /// Whether object `id` is an annotation (it has `/Subtype`).
    fn is_annotation(&self, id: ObjectId) -> bool {
        self.doc.get_dictionary(id).is_ok_and(|d| d.has(b"Subtype"))
    }

    /// Make the changes to the form that `actions` ask for, in their order, as one change:
    /// resets ([`ButtonAction::Reset`], as [`Pdf::reset_form`] resets) and showing or hiding
    /// ([`ButtonAction::ShowHide`]). The others are for the app to do. Returns whether there
    /// was any; when one can't be made, none is.
    pub fn button_changes(&mut self, actions: &[ButtonAction]) -> Result<bool> {
        let changes = actions
            .iter()
            .filter(|a| matches!(a, ButtonAction::Reset(_) | ButtonAction::ShowHide(_)));
        if changes.clone().next().is_none() {
            return Ok(false);
        }
        self.atomically(|p| {
            for a in changes {
                match a {
                    ButtonAction::Reset(which) => p.reset_fields(which)?,
                    ButtonAction::ShowHide(s) => p.show_hide(s)?,
                    _ => {}
                }
            }
            Ok(true)
        })
    }

    /// Show or hide what `s` names: the Hidden flag set on each annotation and each widget of
    /// the fields named, or cleared, the other flags left as they are. Refused when the form
    /// holds more fields than LimarePDF reads, where a field named may be among those left
    /// out.
    fn show_hide(&mut self, s: &ShowHide) -> Result<()> {
        let mut ids: Vec<ObjectId> = s.annots.clone();
        if !s.fields.is_empty() {
            let (all, left_out) = self.field_nodes(Reach::Every);
            if left_out == Some(LeftOut::Large) {
                return Err(forms::too_large().into());
            }
            for (f, n) in &all {
                if under(&f.name, &s.fields) {
                    ids.extend(n.widgets.iter().copied());
                }
            }
        }
        let mut done = HashSet::new();
        let mut changed = false;
        for id in ids {
            if !done.insert(id) || !self.is_annotation(id) {
                continue;
            }
            let flags = self.flags(self.doc.get_dictionary(id)?);
            let now = if s.hide {
                flags | HIDDEN
            } else {
                flags & !HIDDEN
            };
            if now != flags {
                self.doc.get_dictionary_mut(id)?.set("F", now);
                changed = true;
            }
        }
        // As for a value: what XFA says of the fields no longer holds.
        if changed {
            self.form_changed();
        }
        Ok(())
    }

    /// Give the push button widget `widget` the click actions `steps`, in their order: its
    /// own action (`/A`) the first, each chaining the next (`/Next`); each read from the file
    /// and unchanged as the file had it, the others as standard actions ([`Pdf::action_of`]).
    /// What getting the keyboard runs (`/AA /Fo`) and its mouse-down actions (`/AA /D`) are
    /// among them and go, as do its mouse-up ones (`/AA /U`) when a click ran them (it had no
    /// `/A`); its other actions (on entering it, say) stay. With none, a click does nothing.
    /// Refused, with nothing changed, when one can't be written.
    pub(crate) fn put_click_steps(&mut self, widget: ObjectId, steps: &[ButtonStep]) -> Result<()> {
        let actions = (steps.iter())
            .map(|s| self.action_of(s))
            .collect::<Result<Vec<_>>>()?;
        let d = self.doc.get_dictionary(widget)?;
        let had_own = d.get(b"A").ok().is_some_and(|o| self.dict_of(o).is_some());
        let mut aa = d.get(b"AA").ok().and_then(|o| self.dict_of(o)).cloned();
        if let Some(aa) = aa.as_mut() {
            aa.remove(b"Fo");
            aa.remove(b"D");
            if !had_own {
                aa.remove(b"U");
            }
        }
        // Each an object of its own, chained from the last.
        let mut first = None;
        for mut a in actions.into_iter().rev() {
            if let Some(next) = first {
                a.set("Next", next);
            }
            first = Some(self.doc.add_object(a));
        }
        let w = self.doc.get_dictionary_mut(widget)?;
        match first {
            Some(a) => w.set("A", a),
            None => _ = w.remove(b"A"),
        }
        match aa {
            Some(aa) if aa.is_empty() => _ = w.remove(b"AA"),
            Some(aa) => w.set("AA", aa),
            None => {}
        }
        Ok(())
    }

    /// The action `s` writes, without `/Next`: as the file had it when read and unchanged,
    /// else a standard one. A reset or a show or hide names fields by their full names, as
    /// Acrobat writes them; a page is gone to at its top, as links go; a web address is
    /// written in full, as a link's is. Refused for an address that isn't a web page's or an
    /// email address, a page the document doesn't have, and an action LimarePDF doesn't
    /// make.
    fn action_of(&self, s: &ButtonStep) -> Result<Dictionary> {
        if let Some((_, action)) = s.read.as_deref().filter(|r| r.0 == s.does) {
            return Ok(action.clone());
        }
        let texts = |names: &[String]| names.iter().map(|n| text(n)).collect::<Vec<_>>();
        let list = |names: &[String]| Object::Array(texts(names));
        let named = |n: &str| dictionary! { "S" => "Named", "N" => n };
        Ok(match &s.does {
            ButtonAction::Reset(ResetFields::All) => dictionary! { "S" => "ResetForm" },
            ButtonAction::Reset(ResetFields::Only(names)) => {
                dictionary! { "S" => "ResetForm", "Fields" => list(names) }
            }
            ButtonAction::Reset(ResetFields::AllBut(names)) => {
                dictionary! { "S" => "ResetForm", "Fields" => list(names), "Flags" => 1 }
            }
            ButtonAction::ShowHide(sh) => {
                let mut t = texts(&sh.fields);
                t.extend(sh.annots.iter().map(|&id| Object::from(id)));
                let mut d = dictionary! { "S" => "Hide", "T" => t };
                if !sh.hide {
                    d.set("H", false);
                }
                d
            }
            ButtonAction::Page(n) => dictionary! { "S" => "GoTo", "D" => self.page_top(*n)? },
            ButtonAction::Uri(u) => {
                let uri = Object::String(web_link(u)?.into_bytes(), StringFormat::Literal);
                dictionary! { "S" => "URI", "URI" => uri }
            }
            ButtonAction::Print => named("Print"),
            ButtonAction::SaveAs => named("SaveAs"),
            ButtonAction::Import(file) => dictionary! { "S" => "ImportData", "F" => text(file) },
            ButtonAction::Send(_) | ButtonAction::Unfollowed(_) => {
                bail!("LimarePDF doesn't make that action: a button keeps only one it has")
            }
        })
    }
}
