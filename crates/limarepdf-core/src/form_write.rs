//! Writing form values, and the appearance streams that show them.

use crate::doc::encode_text;
use crate::edit::numbered;
use crate::embed::{cant_write, unwritable};
use crate::fonts::{FontChoice, FontCtx};
use crate::form_ap::{self, Body, Border, BoxSetting, Look, Metrics, OwnFont};
use crate::form_buttons::ResetFields;
use crate::form_calc::{same_value, NotDone};
use crate::forms::{self, button_export, LeftOut, Node, Reach, MAX_DEPTH};
use crate::layout::SetIn;
use crate::{display_line, std14, Field, FieldKind, FieldValue, Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream, StringFormat};

/// The check mark in ZapfDingbats, drawn when a checkbox has no appearance of its own.
const CHECK: u8 = b'4';

/// Why an XFA-only form's fields can't be filled from values given together.
pub(crate) const XFA_FILL: &str =
    "This form was made for Adobe Reader (an XFA form): its fields are laid out from data only \
     Adobe software reads, so LimarePDF can't fill them in or export their values.";

/// What filling several fields did ([`Pdf::fill_fields`], [`Pdf::import_form_data`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FillReport {
    /// The fields given their value.
    pub filled: usize,
    /// Read-only fields given the value they hold, left as they are.
    pub kept: usize,
    /// Fields given, from a file, the value they hold, which couldn't be written again (a
    /// text longer than the field now takes, or with a character LimarePDF can't write):
    /// left as they are, so that the values a form holds can always be given back to it.
    pub same: usize,
    /// The names given that no field of the form has.
    pub not_found: Vec<String>,
    /// The fields not filled in, each with a sentence naming it and saying why: its value
    /// doesn't suit it or can't be written, it is read-only, or it was given twice.
    pub not_filled: Vec<(String, String)>,
    /// The fields given a value the form works out from other fields (#232), each with the
    /// value it was given in its place.
    pub replaced: Vec<(String, String)>,
    /// The fields the form works out that LimarePDF didn't, each with why: those read-only are
    /// emptied, the others keep their values.
    pub not_worked_out: Vec<(String, NotDone)>,
}

impl FillReport {
    /// Whether every value given was filled in (or, read-only, held already).
    pub fn is_complete(&self) -> bool {
        self.not_found.is_empty() && self.not_filled.is_empty()
    }

    /// Each value not filled in, as a sentence naming its field, ready to show: those of no
    /// field first. Each is cleaned as [`crate::display_line`] cleans text from a file, and one
    /// longer than 300 characters is cut in its middle, so what it says of a long name stays.
    pub fn problems(&self) -> Vec<String> {
        let missing =
            (self.not_found.iter()).map(|n| format!("\"{n}\" isn't a field of this form"));
        missing
            .chain(self.not_filled.iter().map(|(_, why)| why.clone()))
            .map(|p| crate::display::display_ends(&p, 300))
            .collect()
    }
}

/// Filling several fields refused, as some values couldn't be filled in; nothing was changed.
/// Found through the error's chain (`downcast_ref`), like [`crate::TooComplex`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FillRefused(pub FillReport);

impl std::fmt::Display for FillRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let problems = self.0.problems();
        write!(
            f,
            "nothing was filled in, as {} couldn't be: {}",
            match problems.len() {
                1 => "1 value".to_string(),
                n => format!("{n} values"),
            },
            problems.join("; ")
        )
    }
}

impl std::error::Error for FillRefused {}

/// The name of an embedded font in the appearances that use one.
const EMBEDDED: &[u8] = b"LimareEm";

/// The font a widget's text is drawn with ([`Pdf::pick_font`]).
struct Picked {
    /// Its name in the appearance's resources.
    name: Vec<u8>,
    /// The field's own font, written as it is, or the standard font that replaces it; `None`
    /// for an embedded face.
    font: Option<FontObj>,
    metrics: Metrics,
    /// Whether `/DA` should name it.
    replaced: bool,
    /// The font chosen, when it isn't the field's own.
    choice: FontChoice,
}

/// A font object an appearance names: one in the document, or one to add when the
/// appearance is written ([`Pdf::font_object`]).
pub(crate) enum FontObj {
    Is(ObjectId),
    /// Added to the form's resources too when `to_form`, unless one added since is there.
    Add {
        dict: Dictionary,
        to_form: bool,
    },
}

/// What filling a field with a value does ([`Pdf::fill_checked`]).
enum Fill {
    /// The value, checked, written.
    Write(FieldValue),
    /// A read-only field given the value it holds: left as it is.
    Kept,
    /// A field given, from a file, the value it holds, which doesn't suit it: left as it is.
    Same,
    /// A read-only field the form works out (#232), given a value: worked out instead.
    Worked(FieldValue),
}

/// All a field's new value writes, worked out before anything is written
/// ([`Pdf::stage_value`]), so that a value that can't be written changes nothing.
pub(crate) struct Staged {
    node: ObjectId,
    /// The field's entries, each set, or removed when `None`.
    entries: Vec<(&'static [u8], Option<Object>)>,
    /// Checkbox widgets drawn for the first time, before their states are set.
    checks: Vec<CheckDrawing>,
    /// Button widgets' states (`/AS`).
    states: Vec<(ObjectId, Vec<u8>)>,
    drawings: Vec<Drawing>,
}

impl Staged {
    /// Whether writing it can still fail part way: when text is set by the text pipeline,
    /// which can embed glyphs, or a font is added to the form's resources.
    fn can_fail(&self) -> bool {
        let to_form = |f: &FontObj| matches!(f, FontObj::Add { to_form: true, .. });
        let set = |d: &Drawing| matches!(d.picked.metrics, Metrics::Set(_));
        (self.drawings.iter()).any(|d| set(d) || d.picked.font.as_ref().is_some_and(to_form))
            || self.checks.iter().any(|c| to_form(&c.font))
    }
}

/// A text, choice or push button widget's appearance, to write ([`Pdf::stage_widget`]).
pub(crate) struct Drawing {
    /// The widget, and its field's object.
    widget: ObjectId,
    node: ObjectId,
    look: Look,
    matrix: Option<[f32; 6]>,
    drawn: form_ap::Drawn,
    /// A push button's look while pressed (its down appearance).
    down: Option<(Look, form_ap::Drawn)>,
    picked: Picked,
    /// The `/DA` naming the font that replaces the field's own.
    da: Option<Object>,
}

/// A checkbox widget's appearances, on and off, to write ([`Pdf::stage_check`]).
pub(crate) struct CheckDrawing {
    widget: ObjectId,
    look: Look,
    matrix: Option<[f32; 6]>,
    on: Vec<u8>,
    off: Vec<u8>,
    /// The on appearance's name.
    state: String,
    /// The form's ZapfDingbats.
    font: FontObj,
}

impl Pdf {
    /// Set a field's value and redraw it. The value must suit the field: text for a text
    /// field, `Check` for a checkbox, and for radio groups and choices the export value of
    /// an option (a choice's shown text is accepted too). Read-only fields, push buttons
    /// and signature fields can't be set, and text LimarePDF can't write (right-to-left or
    /// shaped scripts, emoji of several characters, characters no installed font has) is
    /// refused rather than saved wrongly. A text field's value is checked as typing it is
    /// when its scripts are Acrobat's standard checks ([`Field::scripts`],
    /// [`crate::FieldScripts::entered`]): a number field refuses text, and a decimal comma is
    /// kept as a point. A read-only field given the value it holds, exactly as
    /// [`Pdf::form_fields`] reads it, is left as it is, so values read from a form can be given
    /// back. The fields the form works out from others are worked out after it, in the same
    /// change ([`Pdf::calculations`]); it is refused when that would alter a field a signature
    /// locks.
    pub fn set_field(&mut self, name: &str, value: FieldValue) -> Result<()> {
        let (all, left_out) = self.field_nodes(Reach::Every);
        let i = forms::named(&all, left_out, name)?;
        let (field, node) = &all[i];
        let value = match self.fill_checked(field, value, true, false)? {
            Fill::Write(value) => value,
            Fill::Kept | Fill::Same | Fill::Worked(_) => return Ok(()),
        };
        let mut staged = vec![(i, self.stage_value(field, node, &value)?)];
        let mut report = FillReport::default();
        self.stage_calculations(&all, left_out, &[(i, value)], &mut staged, &mut report)?;
        self.commit_change(&all, staged)
    }

    /// Work the form's calculated fields out from the values as they are, once the field named
    /// `name` was given a calculation (#232's stage 3), as [`Pdf::set_field`] does after a
    /// change: those that change written as one change, refused when a signature locks one.
    pub(crate) fn work_out_again(&mut self, name: &str) -> Result<()> {
        let (all, left_out) = self.field_nodes(Reach::Every);
        let Some(i) = all.iter().position(|(f, _)| f.name == name) else {
            return Ok(());
        };
        let given = [(i, all[i].0.value.clone())];
        let mut staged = Vec::new();
        let mut report = FillReport::default();
        self.stage_calculations(&all, left_out, &given, &mut staged, &mut report)?;
        self.commit_change(&all, staged)
    }

    /// Write `staged`, a change to the values of fields of `all` (by place), as one
    /// ([`Pdf::commit_values`]); a hybrid form's XFA part gets the new values in its data, or
    /// goes ([`Pdf::values_changed`]).
    fn commit_change(&mut self, all: &[(Field, Node)], staged: Vec<(usize, Staged)>) -> Result<()> {
        if !staged.is_empty() {
            let changed: Vec<usize> = staged.iter().map(|s| s.0).collect();
            self.commit_values(staged.into_iter().map(|s| s.1).collect())?;
            self.values_changed(all, &changed);
        }
        Ok(())
    }

    /// Fill in several fields, each by its full name, as one change: each as
    /// [`Pdf::set_field`] fills one. A name given twice is filled with its first value. When a
    /// value can't be filled in (no field has its name, it doesn't suit its field, the field is
    /// read-only, or it can't be written), nothing is filled and [`FillRefused`] lists every
    /// one; with `partial`, the others are filled and the report lists those that weren't. A
    /// read-only field the form works out isn't refused: it is worked out, and the report
    /// lists it when what it was given is replaced ([`FillReport::replaced`]).
    pub fn fill_fields(
        &mut self,
        values: &[(String, FieldValue)],
        partial: bool,
    ) -> Result<FillReport> {
        self.fill_fields_with(values, |_, v| Ok(v.clone()), partial)
    }

    /// [`Pdf::fill_fields`] for values that take their field to read, such as text typed for
    /// it: each made the value of the field it names by `convert`, given that field, or refused
    /// saying why, a refusal listed with the others.
    pub fn fill_fields_with<V>(
        &mut self,
        values: &[(String, V)],
        convert: impl Fn(&Field, &V) -> std::result::Result<FieldValue, String>,
        partial: bool,
    ) -> Result<FillReport> {
        self.fill_many(values, convert, FillReport::default(), partial, true)
    }

    /// [`Pdf::fill_fields_with`] for values taken from a file, as [`Pdf::import_form_data`]
    /// takes them: a text field's checks of what is typed don't refuse them, so the values
    /// a form holds can always be given back to it.
    pub fn import_fields_with<V>(
        &mut self,
        values: &[(String, V)],
        convert: impl Fn(&Field, &V) -> std::result::Result<FieldValue, String>,
        partial: bool,
    ) -> Result<FillReport> {
        self.fill_many(values, convert, FillReport::default(), partial, false)
    }

    /// What filling `field` with `value` does, as filling it in by hand does: a read-only
    /// field is worked out instead when the form works it out (`worked`), else left as it is
    /// when given the value it holds and refused when given another; a value that doesn't suit
    /// the field ([`check_value`]) is refused. When `typed`, a text field's value is checked as
    /// its scripts check what is typed first; data imported isn't, as Acrobat imports it.
    fn fill_checked(
        &self,
        field: &Field,
        value: FieldValue,
        typed: bool,
        worked: bool,
    ) -> Result<Fill> {
        if field.read_only {
            if worked {
                return Ok(Fill::Worked(value));
            }
            // Compared before the value is checked: one read may be text LimarePDF can't write.
            if value != FieldValue::None && value == field.value {
                return Ok(Fill::Kept);
            }
            bail!("the field \"{}\" is read-only", field.name);
        }
        let value = match (typed, value) {
            (true, FieldValue::Text(t)) => match field.scripts.entered(&t) {
                Ok(kept) => FieldValue::Text(kept),
                Err(why) => bail!("\"{}\" {why}", field.name),
            },
            (_, value) => value,
        };
        // Data imported that gives the field what it holds is never refused: a form may hold
        // a value its field wouldn't take now (longer than its `/MaxLen`, or with a
        // character LimarePDF can't write), and what it holds can always be given back.
        let held = !typed && value != FieldValue::None && value == field.value;
        match check_value(field, value) {
            Ok(value) => Ok(Fill::Write(value)),
            Err(_) if held => Ok(Fill::Same),
            Err(e) => Err(e),
        }
    }

    /// [`Pdf::fill_fields`] for values of another kind (`V`), each made a field's value by
    /// `convert`, or refused saying why; `report` holds what was refused before. `typed` as
    /// [`Pdf::fill_checked`] takes it.
    pub(crate) fn fill_many<V>(
        &mut self,
        values: &[(String, V)],
        convert: impl Fn(&Field, &V) -> std::result::Result<FieldValue, String>,
        mut report: FillReport,
        partial: bool,
        typed: bool,
    ) -> Result<FillReport> {
        if self.xfa_only() {
            bail!(XFA_FILL);
        }
        let (all, left_out) = self.field_nodes(Reach::Every);
        let mut by_name = std::collections::HashMap::new();
        for (i, (f, _)) in all.iter().enumerate() {
            by_name.entry(f.name.as_str()).or_insert(i);
        }
        let worked = self.calculated_fields(&all, left_out)?;
        let worked: std::collections::HashSet<usize> = worked.into_iter().collect();
        let mut seen = std::collections::HashSet::new();
        let (mut staged, mut given) = (Vec::new(), Vec::new());
        for (name, v) in values {
            if !seen.insert(name.as_str()) {
                let why = format!("\"{name}\" is given more than once; its first value was used");
                report.not_filled.push((name.clone(), why));
                continue;
            }
            let Some(&i) = by_name.get(name.as_str()) else {
                // It may be among the fields past what was read.
                if left_out == Some(LeftOut::Large) {
                    return Err(forms::too_large().into());
                }
                report.not_found.push(name.clone());
                continue;
            };
            let (field, node) = &all[i];
            let fill = (convert(field, v).map_err(|why| anyhow!(why)))
                .and_then(|value| self.fill_checked(field, value, typed, worked.contains(&i)));
            let mut same = false;
            let fill = fill.and_then(|fill| {
                Ok(match fill {
                    Fill::Write(value) => {
                        let s = self.stage_value(field, node, &value)?;
                        Some((value, Some(s)))
                    }
                    Fill::Worked(value) => Some((value, None)),
                    Fill::Kept => None,
                    Fill::Same => {
                        same = true;
                        None
                    }
                })
            });
            match fill {
                Ok(Some((value, s))) => {
                    staged.extend(s.map(|s| (i, s)));
                    given.push((i, value));
                }
                Ok(None) if same => report.same += 1,
                Ok(None) => report.kept += 1,
                Err(e) => report.not_filled.push((name.clone(), format!("{e:#}"))),
            }
        }
        if !partial && !report.is_complete() {
            return Err(FillRefused(report).into());
        }
        report.filled = staged.len();
        self.stage_calculations(&all, left_out, &given, &mut staged, &mut report)?;
        self.commit_change(&all, staged)?;
        Ok(report)
    }

    /// The form's calculations (#232) worked out after the fields `given` (by place in
    /// `all`, a walk of every field) are given their values, those `staged` written, as part
    /// of the same change: each field worked out to a value it doesn't hold is staged too, in
    /// place of what it was given, and `report` lists the values given that it replaced and
    /// the fields LimarePDF didn't work out. Refused when a field a signature locks would
    /// change. Nothing is worked out when nothing was given.
    fn stage_calculations(
        &self,
        all: &[(Field, Node)],
        left_out: Option<LeftOut>,
        given: &[(usize, FieldValue)],
        staged: &mut Vec<(usize, Staged)>,
        report: &mut FillReport,
    ) -> Result<()> {
        if given.is_empty() {
            return Ok(());
        }
        let mut values: Vec<FieldValue> = all.iter().map(|(f, _)| f.value.clone()).collect();
        let written: std::collections::HashSet<usize> = staged.iter().map(|s| s.0).collect();
        for (i, v) in given.iter().filter(|g| written.contains(&g.0)) {
            values[*i] = v.clone();
        }
        let steps = self.work_out(all, left_out, &mut values)?;
        if steps.is_empty() {
            return Ok(());
        }
        let locks = self.signed_locks(all);
        for (i, not_done) in steps {
            let (field, node) = &all[i];
            let new = &values[i];
            if let Some((_, asked)) = given.iter().find(|g| g.0 == i) {
                match same_value(asked, new) {
                    true if !written.contains(&i) => report.kept += 1,
                    true => {}
                    false => {
                        let text = match new {
                            FieldValue::Text(t) => t.clone(),
                            _ => String::new(),
                        };
                        report.replaced.push((field.name.clone(), text));
                    }
                }
            }
            if let Some(why) = not_done {
                report.not_worked_out.push((field.name.clone(), why));
            }
            staged.retain(|s| s.0 != i);
            if *new == field.value {
                continue;
            }
            if let Some((signature, _)) = locks.iter().find(|l| l.1.locks(&field.name)) {
                // The same number written another way (`0.00`, `0`) is left as signed.
                if same_value(&field.value, new) {
                    continue;
                }
                bail!(
                    "The form works out \"{}\" from other fields, and this would change it, \
                     but the signature \"{}\" locks it. Nothing was changed.",
                    display_line(&field.name, 100),
                    display_line(signature, 100)
                );
            }
            // A value that can't be written, such as text no font has, leaves the field empty.
            let s = match self.stage_value(field, node, new) {
                Ok(s) => s,
                Err(_) => self.stage_value(field, node, &empty(&field.kind))?,
            };
            staged.push((i, s));
        }
        Ok(())
    }

    /// Put every field back to its default value (`/DV`), or empty when it has none.
    /// Read-only fields are left as they are; the fields the form works out from others are
    /// then worked out, in the same change. When a field can't be reset, none is, nor when
    /// the fields are nested more than [`MAX_DEPTH`] deep or hold more than LimarePDF reads
    /// of a form ([`crate::TooComplex`]).
    pub fn reset_form(&mut self) -> Result<()> {
        self.reset_fields(&ResetFields::All)
    }

    /// [`Pdf::reset_form`] for the fields `which` takes, as a button's reset names them
    /// (#401).
    pub fn reset_fields(&mut self, which: &ResetFields) -> Result<()> {
        let (all, left_out) = self.field_nodes(Reach::Every);
        match left_out {
            Some(LeftOut::Deep) => bail!(
                "This form's fields are nested too deeply for LimarePDF to follow (more than \
                 {MAX_DEPTH} levels), so resetting could miss some of them. Nothing was \
                 changed."
            ),
            Some(LeftOut::Large) => return Err(forms::too_large().into()),
            None => {}
        }
        let (mut staged, mut given) = (Vec::new(), Vec::new());
        for (i, (field, node)) in all.iter().enumerate() {
            if field.read_only
                || matches!(field.kind, FieldKind::Button | FieldKind::Signature)
                || !which.takes(&field.name)
            {
                continue;
            }
            let dv = self.value_of(&field.kind, node.dv.as_ref(), &node.opt, &node.widgets);
            let value = check_value(field, dv).unwrap_or_else(|_| empty(&field.kind));
            staged.push((i, self.stage_value(field, node, &value)?));
            given.push((i, value));
        }
        let mut report = FillReport::default();
        self.stage_calculations(&all, left_out, &given, &mut staged, &mut report)?;
        self.commit_change(&all, staged)
    }

    /// Clear every form field's value for good, as removing hidden information does: current,
    /// default and inherited values, rich text and chosen options, read-only fields too, and
    /// widgets on pages that the field tree doesn't list. Checkboxes and radio buttons go
    /// Off; text fields and choices are redrawn empty, or lose their appearance where
    /// LimarePDF can't draw them (readers then draw them, empty). Signature fields are left
    /// alone. Returns how many fields held a value. Unlike [`Pdf::reset_form`], nothing can
    /// bring the values back.
    pub(crate) fn clear_form_values(&mut self) -> Result<usize> {
        let nodes = self.value_nodes()?;
        let orphans = self.orphan_widgets(&nodes)?;
        // A field left out would keep its drawing, value and all.
        let (all, left_out) = self.field_nodes(Reach::Every);
        if left_out == Some(LeftOut::Large) {
            return Err(forms::too_large().into());
        }
        // The widgets of every field read, buttons and signatures included.
        let reached: std::collections::HashSet<ObjectId> = all
            .iter()
            .flat_map(|(_, n)| n.widgets.iter().copied())
            .collect();
        let fields: Vec<(Field, Node)> = all
            .into_iter()
            .filter(|(f, _)| !matches!(f.kind, FieldKind::Button | FieldKind::Signature))
            .collect();
        let filled = |v: &FieldValue| match v {
            FieldValue::Text(t) => !t.is_empty(),
            FieldValue::Check(c) => *c,
            FieldValue::Choice(c) => !c.is_empty(),
            FieldValue::None => false,
        };
        let mut held = fields
            .iter()
            .filter(|(f, n)| {
                let dv = self.value_of(&f.kind, n.dv.as_ref(), &n.opt, &n.widgets);
                let rich = self.doc.get_dictionary(n.id).is_ok_and(|d| d.has(b"RV"));
                filled(&f.value) || filled(&dv) || rich
            })
            .count();
        const VALUES: [&[u8]; 4] = [b"V", b"DV", b"RV", b"I"];
        for (id, sig) in &nodes {
            if !sig {
                if let Ok(d) = self.doc.get_dictionary_mut(*id) {
                    for k in VALUES {
                        d.remove(k);
                    }
                }
            }
        }
        let mut undrawn = Vec::new();
        for (field, node) in &fields {
            for &w in &node.widgets {
                match field.kind {
                    FieldKind::Check | FieldKind::Radio => {
                        if field.kind == FieldKind::Check && !self.has_appearance(w) {
                            let _ = self.draw_check(node, w, false);
                        }
                        if let Ok(d) = self.doc.get_dictionary_mut(w) {
                            d.set("AS", "Off");
                        }
                    }
                    _ => {
                        if self
                            .draw_widget(field, node, w, &empty(&field.kind))
                            .is_err()
                        {
                            undrawn.push(w);
                        }
                    }
                }
            }
        }
        // Widgets the tree reaches that no field read above holds (a field of no type
        // LimarePDF knows, widgets beside fields of their own): their drawings go, as they
        // can't be redrawn.
        for &(id, sig) in &nodes {
            let widget = self.doc.get_dictionary(id).is_ok_and(|d| d.has(b"Rect"));
            if !sig && widget && !reached.contains(&id) {
                self.clear_unread_widget(id, &mut undrawn);
            }
        }
        // Widgets on pages that the tree doesn't reach: their values, and their parents',
        // go; their drawings can't be redrawn without a field, so they go too.
        for chain in orphans {
            let had = chain.iter().any(|&c| {
                self.doc
                    .get_dictionary(c)
                    .is_ok_and(|d| VALUES.iter().any(|k| d.has(k)))
            });
            held += usize::from(had);
            for &c in &chain {
                if let Ok(d) = self.doc.get_dictionary_mut(c) {
                    for k in VALUES {
                        d.remove(k);
                    }
                }
            }
            self.clear_unread_widget(chain[0], &mut undrawn);
        }
        if !undrawn.is_empty() {
            for w in undrawn {
                if let Ok(d) = self.doc.get_dictionary_mut(w) {
                    d.remove(b"AP");
                }
            }
            let form = self.acro_form_id()?;
            self.doc
                .get_dictionary_mut(form)?
                .set("NeedAppearances", true);
        }
        self.form_changed();
        Ok(held)
    }

    /// The widgets on pages that the field tree (`nodes`, as [`Pdf::value_nodes`] reads it)
    /// doesn't reach, signature fields' left out, each followed by its parents. Fails rather
    /// than leave a parent out, as it could hold a value, when they are nested more than
    /// [`MAX_DEPTH`] deep.
    pub(crate) fn orphan_widgets(&self, nodes: &[(ObjectId, bool)]) -> Result<Vec<Vec<ObjectId>>> {
        let listed: std::collections::HashSet<ObjectId> = nodes.iter().map(|n| n.0).collect();
        let mut out = Vec::new();
        for (_, a) in self.listed_annots(&self.page_ids()) {
            let Ok(d) = self.doc.get_dictionary(a) else {
                continue;
            };
            let widget = d.get(b"Subtype").and_then(|o| o.as_name()).ok() == Some(b"Widget");
            if !widget || listed.contains(&a) {
                continue;
            }
            let ft = self.inherited(a, b"FT");
            if ft.as_ref().and_then(|o| self.name_value(o)) == Some(b"Sig") {
                continue;
            }
            let mut chain = vec![a];
            while let Some(p) = chain.last().and_then(|&c| {
                let d = self.doc.get_dictionary(c).ok()?;
                d.get(b"Parent").ok()?.as_reference().ok()
            }) {
                if chain.contains(&p) {
                    break;
                }
                // The widget and its parents, the top one at most MAX_DEPTH above the
                // widget's own field, as for a listed field (PB-05).
                if chain.len() > MAX_DEPTH + 1 {
                    bail!("the form's fields are nested more than {MAX_DEPTH} deep");
                }
                chain.push(p);
            }
            out.push(chain);
        }
        Ok(out)
    }

    /// For [`Pdf::clear_form_values`], a widget of no field it read: a checkbox or radio
    /// button goes Off, and a text field's or choice's drawing goes into `undrawn`, to be
    /// removed. Push buttons have no value and stay.
    fn clear_unread_widget(&mut self, id: ObjectId, undrawn: &mut Vec<ObjectId>) {
        let ff = self
            .inherited(id, b"Ff")
            .and_then(|o| self.int_value(&o))
            .unwrap_or(0);
        let ft = self.inherited(id, b"FT");
        match ft.as_ref().and_then(|o| self.name_value(o)) {
            Some(b"Btn") if ff & (1 << 16) == 0 => {
                if let Ok(d) = self.doc.get_dictionary_mut(id) {
                    d.set("AS", "Off");
                }
            }
            Some(b"Tx" | b"Ch") => undrawn.push(id),
            _ => {}
        }
    }

    /// Draw the appearances that are missing, so that every field [`Pdf::form_fields`] lists
    /// shows its value, as the app shows them; all of their text and choice fields'
    /// appearances when the form asks for that
    /// (`/NeedAppearances`). Fields LimarePDF can't draw are left as they are. Returns how
    /// many widgets were drawn.
    pub fn refresh_appearances(&mut self) -> usize {
        self.refresh_reaching(Reach::Listed)
    }

    /// [`Pdf::refresh_appearances`] for the fields `reach` takes: every field for
    /// flattening, printing, the pages' pictures and signing.
    pub(crate) fn refresh_reaching(&mut self, reach: Reach) -> usize {
        self.refresh_drawing(reach).len()
    }

    /// [`Pdf::refresh_reaching`], returning the widgets it drew.
    pub(crate) fn refresh_drawing(&mut self, reach: Reach) -> std::collections::HashSet<ObjectId> {
        let mut n = std::collections::HashSet::new();
        let nodes = self.field_nodes(reach).0;
        for (field, node, todo) in self.appearances_to_draw(nodes) {
            for w in todo {
                let drawn = match &field.kind {
                    FieldKind::Text { .. } | FieldKind::Choice { .. } => {
                        self.draw_widget(&field, &node, w, &field.value)
                    }
                    FieldKind::Check => {
                        self.draw_check(&node, w, field.value == FieldValue::Check(true))
                    }
                    _ => continue,
                };
                if drawn.is_ok() {
                    n.insert(w);
                }
            }
        }
        n
    }

    /// Whether the form says its text and choice fields' drawings aren't to be relied on
    /// (`/NeedAppearances`), as apps that fill a form without drawing it leave it.
    pub(crate) fn needs_appearances(&self) -> bool {
        self.acro_form()
            .and_then(|f| f.get(b"NeedAppearances").ok())
            .and_then(|o| o.as_bool().ok())
            .unwrap_or(false)
    }

    /// The widgets [`Pdf::refresh_appearances`] would draw of `nodes` (as
    /// [`Pdf::field_nodes`] gives them), by field: only fields LimarePDF can draw.
    pub(crate) fn appearances_to_draw(
        &self,
        nodes: Vec<(Field, Node)>,
    ) -> Vec<(Field, Node, Vec<ObjectId>)> {
        let all = self.needs_appearances();
        let mut out = Vec::new();
        for (field, node) in nodes {
            let drawable = matches!(
                field.kind,
                FieldKind::Text { .. } | FieldKind::Choice { .. } | FieldKind::Check
            );
            let todo: Vec<ObjectId> = node
                .widgets
                .iter()
                .copied()
                .filter(|&w| !self.has_appearance(w) || (all && is_text_like(&field.kind)))
                .collect();
            if drawable && !todo.is_empty() && check_value(&field, field.value.clone()).is_ok() {
                out.push((field, node, todo));
            }
        }
        out
    }

    /// The state a checkbox or a group of radio buttons has now: its own `/V`, a name, as the
    /// file has it.
    fn button_value(&self, field: ObjectId) -> Option<&[u8]> {
        let v = self.doc.get_dictionary(field).ok()?.get(b"V").ok()?;
        self.doc.dereference(v).ok()?.1.as_name().ok()
    }

    /// What writing `value` in the field changes: its value, its widgets' states and
    /// drawings. Fails, having changed nothing, when it can't be written in full.
    pub(crate) fn stage_value(
        &self,
        field: &Field,
        node: &Node,
        value: &FieldValue,
    ) -> Result<Staged> {
        self.doc.get_dictionary(node.id)?;
        for &w in &node.widgets {
            self.doc.get_dictionary(w)?;
        }
        let mut s = Staged {
            node: node.id,
            entries: Vec::new(),
            checks: Vec::new(),
            states: Vec::new(),
            drawings: Vec::new(),
        };
        match (&field.kind, value) {
            (FieldKind::Text { password, .. }, FieldValue::Text(t)) => {
                // A password is never kept in the file. An empty string, not a missing
                // /V, so that a parent's value doesn't show through.
                let kept = if *password { "" } else { t.as_str() };
                let v = Object::String(encode_text(kept), StringFormat::Literal);
                s.entries.push((b"V", Some(v)));
            }
            (FieldKind::Check, FieldValue::Check(on)) => {
                // States are named by their bytes, as the file has them: a name that isn't
                // UTF-8 read as text and written back would name a state that isn't there.
                let mut states = node.widgets.iter().filter_map(|&w| self.on_state_name(w));
                // The state the field has now, when it is one of its widgets': ticking a
                // field that is ticked keeps the box that is ticked, where its boxes are
                // named apart.
                let now = self.button_value(node.id);
                let on_name: Vec<u8> = match now {
                    Some(now) if states.clone().any(|s| s == now) => now.to_vec(),
                    _ => states
                        .next()
                        .map_or_else(|| b"Yes".to_vec(), <[u8]>::to_vec),
                };
                let v = if *on {
                    on_name.clone()
                } else {
                    b"Off".to_vec()
                };
                s.entries.push((b"V", Some(Object::Name(v))));
                for &w in &node.widgets {
                    // A widget without drawings gets them, its on state named as drawn.
                    let state = if self.has_appearance(w) {
                        self.on_state_name(w).map(<[u8]>::to_vec)
                    } else {
                        let check = self.stage_check(node, w)?;
                        let state = check.state.clone();
                        s.checks.push(check);
                        Some(state.into_bytes())
                    };
                    let state = state.filter(|s| *on && *s == on_name);
                    s.states.push((w, state.unwrap_or_else(|| b"Off".to_vec())));
                }
            }
            (FieldKind::Radio, FieldValue::Choice(chosen)) => {
                let target = chosen.first();
                // By their bytes, as for a checkbox.
                let states: Vec<(ObjectId, Option<Vec<u8>>)> = (node.widgets.iter())
                    .map(|&w| (w, self.on_state_name(w).map(<[u8]>::to_vec)))
                    .collect();
                let exports = |s: &[u8]| button_export(&String::from_utf8_lossy(s), &node.opt);
                // Of the buttons that export the value asked for, the one chosen now, or else
                // the first: two buttons may show the same words, and choosing the words
                // again keeps the button.
                let now = self.button_value(node.id);
                let on = target.and_then(|t| {
                    let mut fit = (states.iter().filter_map(|(_, s)| s.as_ref()))
                        .filter(|s| exports(s) == *t);
                    let first = fit.next()?;
                    let kept = std::iter::once(first)
                        .chain(fit)
                        .find(|s| Some(s.as_slice()) == now);
                    Some(kept.unwrap_or(first).clone())
                });
                let v = on.clone().unwrap_or_else(|| b"Off".to_vec());
                s.entries.push((b"V", Some(Object::Name(v))));
                for (w, st) in states {
                    let state = match (&on, st) {
                        (Some(on), Some(st)) if *on == st => st,
                        _ => b"Off".to_vec(),
                    };
                    s.states.push((w, state));
                }
            }
            (FieldKind::Choice { multi, .. }, FieldValue::Choice(chosen)) => {
                let text = |s: &String| Object::String(encode_text(s), StringFormat::Literal);
                // An empty list, not a missing /V, so that a parent's value doesn't show
                // through.
                let v = match chosen.as_slice() {
                    [one] => text(one),
                    many => Object::Array(many.iter().map(text).collect()),
                };
                s.entries.push((b"V", Some(v)));
                // Multi-select lists also give the chosen options' positions.
                let indices: Vec<Object> = node
                    .opt
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| chosen.contains(&o.0))
                    .map(|(i, _)| Object::Integer(i as i64))
                    .collect();
                let i = (*multi && !indices.is_empty()).then(|| Object::Array(indices));
                s.entries.push((b"I", i));
            }
            _ => bail!("the value doesn't suit the field \"{}\"", field.name),
        }
        // A rich-text value would contradict the new plain one.
        s.entries.push((b"RV", None));
        if is_text_like(&field.kind) {
            for &w in &node.widgets {
                s.drawings.push(self.stage_widget(field, node, w, value)?);
            }
        }
        Ok(s)
    }

    /// Write `staged` ([`Pdf::stage_value`]), all of it or, when a step fails, none: the
    /// document is copied first ([`Pdf::atomically`]) only when a step can fail
    /// ([`Staged::can_fail`]).
    pub(crate) fn commit_values(&mut self, staged: Vec<Staged>) -> Result<()> {
        let can_fail = staged.iter().any(Staged::can_fail);
        let put = |p: &mut Pdf| staged.into_iter().try_for_each(|s| p.put_value(s));
        match can_fail {
            true => self.atomically(put),
            false => put(self),
        }
    }

    fn put_value(&mut self, s: Staged) -> Result<()> {
        let d = self.doc.get_dictionary_mut(s.node)?;
        for (key, v) in s.entries {
            match v {
                Some(v) => d.set(key, v),
                None => {
                    d.remove(key);
                }
            }
        }
        for c in s.checks {
            self.put_check(c)?;
        }
        for (w, state) in s.states {
            self.doc
                .get_dictionary_mut(w)?
                .set("AS", Object::Name(state));
        }
        for d in s.drawings {
            self.put_widget(d)?;
        }
        Ok(())
    }

    /// After a change to the form's fields themselves (made, moved, deleted, pasted, shown or
    /// hidden, flattened, merged, their values removed for good): a hybrid form's XFA part
    /// would no longer say what the fields are, and readers that prefer XFA would show its
    /// form, so it goes. A change to their values only keeps it ([`Pdf::values_changed`]).
    pub(crate) fn form_changed(&mut self) {
        self.drop_xfa("the form's fields were changed".into());
    }

    /// Whether a widget has a normal appearance that can be placed on its page: one whose
    /// drawing has no size ([`Pdf::sizeless`]) is drawn anew, as one with none is.
    fn has_appearance(&self, widget: ObjectId) -> bool {
        let Some(normal) = (self.doc.get_dictionary(widget).ok())
            .and_then(|d| d.get(b"AP").ok())
            .and_then(|o| self.doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok())
            .and_then(|ap| ap.get(b"N").ok())
        else {
            return false;
        };
        // A drawing that can't be placed is none (#179), for a checkbox's states too.
        match self.doc.dereference(normal) {
            Ok((Some(id), Object::Stream(_))) => !self.sizeless(id),
            Ok((_, Object::Dictionary(states))) => !states
                .iter()
                .any(|(_, s)| s.as_reference().is_ok_and(|id| self.sizeless(id))),
            _ => true,
        }
    }

    /// Draw a text field's or a choice's widget showing `value`.
    fn draw_widget(
        &mut self,
        field: &Field,
        node: &Node,
        widget: ObjectId,
        value: &FieldValue,
    ) -> Result<()> {
        let d = self.stage_widget(field, node, widget, value)?;
        self.put_widget(d)
    }

    /// The drawing of a text field's or a choice's widget showing `value` (a text field's as
    /// its format shows it, [`crate::FieldScripts::shown`]), or of a push
    /// button's showing its label, centred (as Acrobat draws it), as it is and pressed: on
    /// its background darker, or grey when it has none. To write.
    pub(crate) fn stage_widget(
        &self,
        field: &Field,
        node: &Node,
        widget: ObjectId,
        value: &FieldValue,
    ) -> Result<Drawing> {
        let shown_text = |export: &str| -> String {
            node.opt
                .iter()
                .find(|o| o.0 == export)
                .map_or_else(|| export.to_string(), |o| o.1.clone())
        };
        let chosen: Vec<String> = match value {
            FieldValue::Choice(c) => c.clone(),
            _ => Vec::new(),
        };
        let items: Vec<String> = node.opt.iter().map(|o| o.1.clone()).collect();
        let indices: Vec<usize> = node
            .opt
            .iter()
            .enumerate()
            .filter(|(_, o)| chosen.contains(&o.0))
            .map(|(i, _)| i)
            .collect();
        // A negative number its format shows in red.
        let mut red = false;
        let text = match (&field.kind, value) {
            (FieldKind::Text { password: true, .. }, FieldValue::Text(t)) => {
                "*".repeat(t.chars().count())
            }
            (FieldKind::Text { .. }, FieldValue::Text(t)) => {
                let shown = field.scripts.shown(t);
                red = shown.red;
                shown.text
            }
            (FieldKind::Choice { combo: true, .. }, _) => {
                chosen.first().map(|c| shown_text(c)).unwrap_or_default()
            }
            (FieldKind::Choice { .. }, _) => items.concat(),
            (FieldKind::Button, _) => self.button_label(widget),
            _ => bail!("not a text or choice field, or a push button"),
        };
        let push = field.kind == FieldKind::Button;
        let top = self
            .doc
            .get_dictionary(node.id)?
            .get(b"TI")
            .ok()
            .and_then(|o| self.int_value(o))
            .and_then(|t| usize::try_from(t).ok())
            .unwrap_or(0);
        let body = match &field.kind {
            FieldKind::Text {
                comb: true,
                max_len: Some(n),
                ..
            } => Body::Comb(&text, *n),
            FieldKind::Text {
                multiline: true, ..
            } => Body::Lines(&text),
            FieldKind::Choice { combo: false, .. } => Body::List {
                items: &items,
                chosen: &indices,
                top,
            },
            _ => Body::Line(&text),
        };
        let da = self.widget_da(widget, node);
        let (font, size, color) = parse_da(&da);
        let picked = self.pick_font(font.as_deref(), &text)?;
        // Keep /DA in step, so readers that redraw fields use the same font.
        let da = picked.replaced.then(|| {
            let da = encode_da(&picked.name, size, color.as_ref());
            Object::String(da, StringFormat::Literal)
        });
        let (mut look, matrix) = self.widget_look(widget)?;
        look.font = picked.name.clone();
        look.size = size;
        look.color = match red {
            true => Some(Operation::new("rg", vec![1.into(), 0.into(), 0.into()])),
            false => color,
        };
        look.q = match push {
            true => 1,
            false => self.widget_q(widget, node.q),
        };
        let drawn = form_ap::draw(&look, &body, &picked.metrics);
        let down = push.then(|| {
            let mut pressed = look.clone();
            pressed.bg = Some(pressed_fill(look.bg.as_deref()));
            let drawn = form_ap::draw(&pressed, &body, &picked.metrics);
            (pressed, drawn)
        });
        Ok(Drawing {
            widget,
            node: node.id,
            look,
            matrix,
            drawn,
            down,
            picked,
            da,
        })
    }

    /// Write a widget's drawing ([`Pdf::stage_widget`]). Only setting text in the text
    /// pipeline and adding a font to the form can fail, before the field's `/DA` is changed.
    pub(crate) fn put_widget(&mut self, d: Drawing) -> Result<()> {
        let Drawing {
            widget,
            node,
            look,
            matrix,
            drawn,
            down,
            picked,
            da,
        } = d;
        let name = picked.name;
        let font = picked.font.map(|f| self.font_object(&name, f));
        let (content, down, mut fonts) = match &picked.metrics {
            Metrics::Bytes(_) => {
                let down = down.map(|(l, d)| (l, d.bytes_content()));
                (drawn.bytes_content(), down, Dictionary::new())
            }
            Metrics::Set(setter) => {
                let lines: Vec<&str> = drawn.lines.iter().map(|(s, ..)| s.as_str()).collect();
                let reuse: Vec<(FontChoice, ObjectId)> =
                    font.iter().map(|&(id, _)| (picked.choice, id)).collect();
                let pen = self.pen_reusing(setter, &lines, &reuse)?;
                let names = pen.names(&String::from_utf8_lossy(&name));
                let written =
                    |d: &form_ap::Drawn| d.content(|i, _| pen.ops(i, d.size, 0.0, &names));
                let down = down.map(|(l, d)| (l, written(&d)));
                (written(&drawn), down, pen.font_dict(&names))
            }
        };
        if let Some((id, true)) = font {
            self.add_dr_font(&name, id)?;
        }
        // The font `/DA` names stays in the resources, though no text is in it.
        if let Some((id, _)) = font.filter(|_| !fonts.has(&name)) {
            fonts.set(name, id);
        }
        let resources = dictionary! { "Font" => fonts };
        let mut ap = dictionary! {
            "N" => self.add_appearance(&look, matrix, resources.clone(), content),
        };
        if let Some((pressed, content)) = down {
            ap.set(
                "D",
                self.add_appearance(&pressed, matrix, resources, content),
            );
        }
        self.doc.get_dictionary_mut(widget)?.set("AP", ap);
        if let Some(da) = da {
            self.doc.get_dictionary_mut(node)?.set("DA", da.clone());
            let w = self.doc.get_dictionary_mut(widget)?;
            if w.has(b"DA") {
                w.set("DA", da);
            }
        }
        Ok(())
    }

    /// The object of a font an appearance names ([`FontObj`]), and whether it is still to be
    /// added to the form's resources: one already there under its name is used only when
    /// it is the same font (one an earlier widget of the same change added).
    pub(crate) fn font_object(&mut self, name: &[u8], f: FontObj) -> (ObjectId, bool) {
        match f {
            FontObj::Is(id) => (id, false),
            FontObj::Add { dict, to_form } => match self.dr_font(name) {
                Some(Object::Reference(id))
                    if to_form && self.doc.get_dictionary(id).is_ok_and(|d| *d == dict) =>
                {
                    (id, false)
                }
                _ => (self.doc.add_object(dict), to_form),
            },
        }
    }

    /// Draw a checkbox widget that has no appearances: a check mark (or the widget's own
    /// `/MK /CA` character) when on, and only the background and border when off.
    fn draw_check(&mut self, node: &Node, widget: ObjectId, on: bool) -> Result<()> {
        let c = self.stage_check(node, widget)?;
        let state = c.state.clone();
        self.put_check(c)?;
        let w = self.doc.get_dictionary_mut(widget)?;
        w.set("AS", if on { state.as_str() } else { "Off" });
        Ok(())
    }

    /// A checkbox widget's drawings ([`Pdf::draw_check`]), to write.
    fn stage_check(&self, node: &Node, widget: ObjectId) -> Result<CheckDrawing> {
        let state = self.on_state(widget).unwrap_or_else(|| "Yes".into());
        self.stage_button(node, widget, state, false)
    }

    /// A checkbox's or a radio button's (`round`) widget's drawings, on under the state name
    /// `state` and off: the mark its `/MK /CA` names, else a check mark in a checkbox and a
    /// dot in a radio button, as Acrobat draws them.
    pub(crate) fn stage_button(
        &self,
        node: &Node,
        widget: ObjectId,
        state: String,
        round: bool,
    ) -> Result<CheckDrawing> {
        let (mut look, matrix) = self.widget_look(widget)?;
        let da = self.widget_da(widget, node);
        let (_, size, color) = parse_da(&da);
        let mark = self.button_mark(widget).unwrap_or(match round {
            true => form_ap::CIRCLE,
            false => CHECK,
        });
        look.font = b"ZaDb".to_vec();
        look.size = size;
        look.color = color;
        look.round = round;
        let zapf = Metrics::Bytes(Box::new(std::array::from_fn(|c| {
            std14::symbolic_width("ZapfDingbats", c as u32).unwrap_or(0.0)
        })));
        let on = form_ap::draw(&look, &Body::Mark(mark), &zapf).bytes_content();
        let off = form_ap::draw(&look, &Body::Empty, &zapf).bytes_content();
        Ok(CheckDrawing {
            widget,
            look,
            matrix,
            on,
            off,
            state,
            font: self.zapf(),
        })
    }

    /// The ZapfDingbats character a button's widget shows when on (`/MK /CA`), if it names
    /// one.
    pub(crate) fn button_mark(&self, widget: ObjectId) -> Option<u8> {
        (self.doc.get_dictionary(widget).ok()?.get(b"MK").ok())
            .and_then(|o| self.dict_of(o))
            .and_then(|mk| mk.get(b"CA").ok())
            .and_then(|o| self.string_bytes(o))
            .and_then(|b| b.first().copied())
    }

    /// A push button widget's label (`/MK /CA`): empty when it has none.
    pub(crate) fn button_label(&self, widget: ObjectId) -> String {
        (self.doc.get_dictionary(widget).ok())
            .and_then(|d| d.get(b"MK").ok())
            .and_then(|o| self.dict_of(o))
            .and_then(|mk| mk.get(b"CA").ok())
            .and_then(|o| self.text_value(o))
            .unwrap_or_default()
    }

    /// Whether a push button widget shows a picture: an icon (`/MK /I`), or a picture or
    /// another drawing placed in its look (its normal appearance's `/XObject`s). LimarePDF
    /// keeps such a button's look as it is.
    pub(crate) fn button_picture(&self, widget: ObjectId) -> bool {
        let Ok(d) = self.doc.get_dictionary(widget) else {
            return false;
        };
        let mk = d.get(b"MK").ok().and_then(|o| self.dict_of(o));
        if mk.is_some_and(|mk| mk.has(b"I")) {
            return true;
        }
        let normal = (d.get(b"AP").ok())
            .and_then(|o| self.dict_of(o))
            .and_then(|ap| ap.get(b"N").ok())
            .and_then(|o| self.doc.dereference(o).ok());
        let Some((_, Object::Stream(s))) = normal else {
            return false;
        };
        (s.dict.get(b"Resources").ok())
            .and_then(|o| self.dict_of(o))
            .and_then(|r| r.get(b"XObject").ok())
            .and_then(|o| self.dict_of(o))
            .is_some_and(|x| !x.is_empty())
    }

    /// Write a checkbox widget's drawings ([`Pdf::stage_check`]); its state is left as it is.
    pub(crate) fn put_check(&mut self, c: CheckDrawing) -> Result<()> {
        let (font, add) = self.font_object(b"ZaDb", c.font);
        if add {
            self.add_dr_font(b"ZaDb", font)?;
        }
        let resources = || dictionary! { "Font" => dictionary! { "ZaDb" => font } };
        let on = self.add_appearance(&c.look, c.matrix, resources(), c.on);
        let off = self.add_appearance(&c.look, c.matrix, resources(), c.off);
        let n = dictionary! { c.state => on, "Off" => off };
        self.doc
            .get_dictionary_mut(c.widget)?
            .set("AP", dictionary! { "N" => n });
        Ok(())
    }

    /// A form XObject holding an appearance.
    pub(crate) fn add_appearance(
        &mut self,
        look: &Look,
        matrix: Option<[f32; 6]>,
        resources: Dictionary,
        content: Vec<u8>,
    ) -> ObjectId {
        let mut d = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), look.w.into(), look.h.into()],
            "Resources" => resources,
        };
        if let Some(m) = matrix {
            d.set(
                "Matrix",
                m.iter().map(|&x| Object::from(x)).collect::<Vec<_>>(),
            );
        }
        self.doc.add_object(Stream::new(d, content))
    }

    /// The widget's size, background, border and rotation; font, size, colour and
    /// alignment are left for the caller. Also the matrix that turns a rotated widget's
    /// appearance.
    pub(crate) fn widget_look(&self, widget: ObjectId) -> Result<(Look, Option<[f32; 6]>)> {
        let d = self.doc.get_dictionary(widget)?;
        let rect = d
            .get(b"Rect")
            .ok()
            .and_then(|o| self.rect(o))
            .ok_or_else(|| anyhow!("a widget without a rectangle"))?;
        let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
        let mk = d.get(b"MK").ok().and_then(|o| self.dict_of(o));
        let rotation = mk
            .and_then(|m| m.get(b"R").ok())
            .and_then(|o| self.int_value(o))
            .unwrap_or(0)
            .rem_euclid(360);
        let bg = self.mk_color(d, b"BG");
        let bc = self.mk_color(d, b"BC");
        let (width, style) = self.widget_border(d);
        let border = bc.map(|color| Border {
            color,
            width,
            style,
        });
        let (w, h, matrix) = match rotation {
            90 => (h, w, Some([0.0, 1.0, -1.0, 0.0, 0.0, 0.0])),
            180 => (w, h, Some([-1.0, 0.0, 0.0, -1.0, 0.0, 0.0])),
            270 => (h, w, Some([0.0, -1.0, 1.0, 0.0, 0.0, 0.0])),
            _ => (w, h, None),
        };
        let look = Look {
            w,
            h,
            bg,
            border,
            font: Vec::new(),
            size: 0.0,
            color: None,
            q: 0,
            round: false,
        };
        Ok((look, matrix))
    }

    /// A colour of the widget `d`'s `/MK` (`BG` its background, `BC` its border): its
    /// numbers, `None` for none (missing, or an empty array: transparent).
    pub(crate) fn mk_color(&self, d: &Dictionary, key: &[u8]) -> Option<Vec<f32>> {
        let mk = d.get(b"MK").ok().and_then(|o| self.dict_of(o))?;
        let (_, a) = self.doc.dereference(mk.get(key).ok()?).ok()?;
        let a = a.as_array().ok()?;
        let c: Vec<f32> = a.iter().filter_map(|x| self.num(x)).collect();
        (!c.is_empty()).then_some(c)
    }

    /// The widget `d`'s border width and style (`/BS`, else the old `/Border` array's width):
    /// 1 point and solid (`b'S'`) when it gives none.
    pub(crate) fn widget_border(&self, d: &Dictionary) -> (f32, u8) {
        let bs = d.get(b"BS").ok().and_then(|o| self.dict_of(o));
        let width = bs
            .and_then(|b| b.get(b"W").ok())
            .and_then(|o| self.num(o))
            .or_else(|| {
                let a = d.get(b"Border").ok()?.as_array().ok()?;
                self.num(a.get(2)?)
            })
            .unwrap_or(1.0);
        let style = bs
            .and_then(|b| b.get(b"S").ok())
            .and_then(|o| self.name_value(o))
            .and_then(|n| n.first().copied())
            .unwrap_or(b'S');
        (width, style)
    }

    pub(crate) fn dict_of<'a>(&'a self, o: &'a Object) -> Option<&'a Dictionary> {
        self.doc
            .dereference(o)
            .ok()
            .and_then(|(_, o)| o.as_dict().ok())
    }

    /// How the text field `name`'s value is set in its widget `widget` ([`Widget::id`]), to
    /// lay text out while it is typed as it will be written ([`BoxSetting::lines`]) and tell
    /// whether it fits ([`BoxSetting::fits`]): in the
    /// font its `/DA` names when that takes the text, as [`Pdf::set_field`] writes it; `None`
    /// when it isn't a text field among those [`Pdf::form_fields`] lists or has no such
    /// widget.
    ///
    /// [`Widget::id`]: crate::Widget::id
    pub fn field_setting(&self, name: &str, widget: (u32, u16)) -> Option<BoxSetting> {
        let (field, node) = (self.listed_nodes().into_iter()).find(|(f, _)| f.name == name)?;
        let FieldKind::Text { multiline, .. } = field.kind else {
            return None;
        };
        if !node.widgets.contains(&widget) {
            return None;
        }
        let (font, size, _) = parse_da(&self.widget_da(widget, &node));
        let (mut look, _) = self.widget_look(widget).ok()?;
        look.size = size;
        look.q = self.widget_q(widget, node.q);
        let found = font.and_then(|n| self.dr_font(&n));
        let (own, base) = match found.as_ref().and_then(|o| self.dict_of(o)) {
            Some(dict) => {
                let (own, base) = own_font(&self.doc, dict);
                (Some(own), base)
            }
            None => (None, String::from("Helvetica")),
        };
        let font = FontChoice::from_name(&base);
        Some(BoxSetting::field(look, own, font, !multiline))
    }

    /// The widget's own `/DA`, else the field's (inherited, or the form's).
    pub(crate) fn widget_da(&self, widget: ObjectId, node: &Node) -> Vec<u8> {
        self.doc
            .get_dictionary(widget)
            .ok()
            .and_then(|d| d.get(b"DA").ok())
            .and_then(|o| self.string_bytes(o))
            .or_else(|| node.da.clone())
            .unwrap_or_default()
    }

    /// The widget's own `/Q` (0 left, 1 centred, 2 right), else its field's, `field`.
    pub(crate) fn widget_q(&self, widget: ObjectId, field: i64) -> i64 {
        (self.doc.get_dictionary(widget).ok())
            .and_then(|d| d.get(b"Q").ok())
            .and_then(|o| self.int_value(o))
            .unwrap_or(field)
    }

    /// The font to draw `text` with: the one `/DA` names when LimarePDF can write with it,
    /// else the closest standard font, added to the form's resources, or for characters
    /// the standard font lacks, its embedded face and the fonts it falls back to, named
    /// only in the appearance's own resources (`/DA` keeps the field's font: the Unicode
    /// text design, question 8). In a signed document the standard font too is named only
    /// in the appearance's resources, so that filling in a field changes only its value
    /// and drawing, as a signature allows (D-16).
    fn pick_font(&self, name: Option<&[u8]>, text: &str) -> Result<Picked> {
        let found = name.and_then(|n| Some((n.to_vec(), self.dr_font(n)?)));
        let mut base = String::from("Helvetica");
        if let Some((name, obj)) = &found {
            let (id, dict) = match obj {
                Object::Reference(id) => (Some(*id), self.doc.get_dictionary(*id).ok()),
                Object::Dictionary(d) => (None, Some(d)),
                _ => (None, None),
            };
            if let Some(dict) = dict {
                let (own, nearest) = own_font(&self.doc, dict);
                if own.takes(text) {
                    let font = match id {
                        Some(id) => FontObj::Is(id),
                        None => FontObj::Add {
                            dict: dict.clone(),
                            to_form: false,
                        },
                    };
                    return Ok(Picked {
                        name: name.clone(),
                        font: Some(font),
                        metrics: Metrics::Bytes(own.widths),
                        replaced: false,
                        choice: FontChoice::default(),
                    });
                }
                base = nearest;
            }
        }
        let choice = FontChoice::from_name(&base);
        let setter = self.setter(choice, text);
        let missing = setter.missing(&text.replace(['\n', '\r'], ""));
        if !missing.is_empty() {
            bail!("{}", cant_write(&missing));
        }
        if !matches!(setter.own(), SetIn::Standard(_)) {
            return Ok(Picked {
                name: EMBEDDED.to_vec(),
                font: None,
                metrics: Metrics::Set(setter),
                replaced: false,
                choice,
            });
        }
        let base = choice.base_font();
        let prefix = format!("Limare{}", base.replace('-', ""));
        let signed = self.holds_signature();
        // Its name, or the first numbered one, that is free or holds this font (A-05).
        let (name, font) = std::iter::once(prefix.clone())
            .chain(numbered(&prefix))
            .find_map(|n| Some((n.clone(), self.standard_under(n.as_bytes(), base, !signed)?)))
            .ok_or_else(|| anyhow!("no free name for {base} in the form's fonts"))?;
        Ok(Picked {
            name: name.into_bytes(),
            font: Some(font),
            metrics: Metrics::Set(setter),
            replaced: !signed,
            choice,
        })
    }

    /// The form's ZapfDingbats font (`/ZaDb`), added to it when it has none. When `/ZaDb` is
    /// another font, the check mark's drawing has a ZapfDingbats of its own (A-05).
    fn zapf(&self) -> FontObj {
        let base = "ZapfDingbats";
        self.standard_under(b"ZaDb", base, true)
            .unwrap_or_else(|| FontObj::Add {
                dict: standard_font(base),
                to_form: false,
            })
    }

    /// The standard font `base` under `name` in the form's fonts, when the name is free or
    /// holds exactly that font ([`is_standard`]), and `None` when it holds another: a font
    /// is never used for its name alone (A-05). A free name's font is added to the form's
    /// fonts too when `to_form`.
    pub(crate) fn standard_under(&self, name: &[u8], base: &str, to_form: bool) -> Option<FontObj> {
        match self.dr_font(name) {
            None | Some(Object::Null) => Some(FontObj::Add {
                dict: standard_font(base),
                to_form,
            }),
            Some(Object::Reference(id)) => {
                let dict = self.doc.get_dictionary(id).ok()?;
                is_standard(dict, base).then_some(FontObj::Is(id))
            }
            Some(Object::Dictionary(dict)) => is_standard(&dict, base).then_some(FontObj::Add {
                dict,
                to_form: false,
            }),
            Some(_) => None,
        }
    }

    /// A font in the form's default resources (`/DR /Font`), as stored there.
    pub(crate) fn dr_font(&self, name: &[u8]) -> Option<Object> {
        self.dr_resource(b"Font", name)
    }

    pub(crate) fn add_dr_font(&mut self, name: &[u8], font: ObjectId) -> Result<()> {
        self.add_dr_resource(b"Font", name, font.into())
    }

    /// A resource of the kind `kind` (`Font`, `ColorSpace`…) in the form's default
    /// resources (`/DR`), as stored there.
    pub(crate) fn dr_resource(&self, kind: &[u8], name: &[u8]) -> Option<Object> {
        let dr = self.acro_form()?.get(b"DR").ok()?;
        let dr = self.doc.dereference(dr).ok()?.1.as_dict().ok()?;
        let of_kind = self.doc.dereference(dr.get(kind).ok()?).ok()?.1;
        of_kind.as_dict().ok()?.get(name).ok().cloned()
    }

    pub(crate) fn add_dr_resource(&mut self, kind: &[u8], name: &[u8], o: Object) -> Result<()> {
        let form = self.acro_form_id()?;
        let dr = self.indirect_entry(form, b"DR")?;
        let of_kind = self.indirect_entry(dr, kind)?;
        self.doc.get_dictionary_mut(of_kind)?.set(name, o);
        Ok(())
    }

    /// The fonts `fonts` (their references this document's) in the form's fonts: each under
    /// its name, or where the form holds another font under it, under a free one (`Helv` to
    /// `Helv1`); one the form holds already under its name is used. Returns the names
    /// changed, for the fields' `/DA` ([`rename_da`]).
    pub(crate) fn put_form_fonts(
        &mut self,
        fonts: &[(Vec<u8>, Object)],
    ) -> Result<std::collections::HashMap<Vec<u8>, Vec<u8>>> {
        let mut renamed = std::collections::HashMap::new();
        for (name, font) in fonts {
            let shown = |p: &Pdf, o: &Object| p.doc.dereference(o).ok().map(|(_, o)| o.clone());
            let name = match self.dr_font(name) {
                None => name.clone(),
                Some(have) if have == *font || shown(self, &have) == shown(self, font) => continue,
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
                Object::Reference(id) => *id,
                Object::Null => continue,
                o => self.doc.add_object(o.clone()),
            };
            self.add_dr_font(&name, id)?;
        }
        Ok(renamed)
    }

    /// The `/AcroForm` dictionary's object, made indirect if it was written in the
    /// catalog.
    pub(crate) fn acro_form_id(&mut self) -> Result<ObjectId> {
        let catalog = self.doc.trailer.get(b"Root")?.as_reference()?;
        self.indirect_entry(catalog, b"AcroForm")
    }

    /// The dictionary under `key` in the dictionary `parent`, as an object of its own:
    /// moved out when it is written in place, created empty when missing.
    fn indirect_entry(&mut self, parent: ObjectId, key: &[u8]) -> Result<ObjectId> {
        let current = self.doc.get_dictionary(parent)?.get(key).ok().cloned();
        let d = match current {
            Some(Object::Reference(id)) if self.doc.get_dictionary(id).is_ok() => return Ok(id),
            Some(Object::Dictionary(d)) => d,
            _ => Dictionary::new(),
        };
        let id = self.doc.add_object(d);
        self.doc.get_dictionary_mut(parent)?.set(key, id);
        Ok(id)
    }
}

/// The font `dict` (in `doc`) as a field's own font, and the name of the standard font
/// nearest it, which sets the text it doesn't take.
fn own_font(doc: &Document, dict: &Dictionary) -> (OwnFont, String) {
    let ctx = FontCtx::new(doc, dict);
    let winansi = (dict.get(b"Encoding").ok())
        .and_then(|o| o.as_name().ok())
        .is_some_and(|n| n == b"WinAnsiEncoding");
    let own = OwnFont {
        widths: Box::new(std::array::from_fn(|c| ctx.width(c as u32, 1))),
        winansi,
        reusable: ctx.reusable(),
    };
    (own, ctx.base.clone())
}

/// The standard font `base` as LimarePDF adds it to a form: in the Windows Latin encoding,
/// but for ZapfDingbats, which has its own.
fn standard_font(base: &str) -> Dictionary {
    let mut font = dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => base };
    if base != "ZapfDingbats" {
        font.set("Encoding", "WinAnsiEncoding");
    }
    font
}

/// Whether `dict` is exactly [`standard_font`]`(base)`, which may leave out `/Type` and have
/// the old `/Name`: not embedded, and no encoding, widths or text mapping of its own (S1-31).
fn is_standard(dict: &Dictionary, base: &str) -> bool {
    let mut font = dict.clone();
    font.remove(b"Name");
    if !font.has(b"Type") {
        font.set("Type", "Font");
    }
    font == standard_font(base)
}

/// Text, choice and list fields are drawn by LimarePDF; buttons have drawings of their own.
pub(crate) fn is_text_like(kind: &FieldKind) -> bool {
    matches!(kind, FieldKind::Text { .. } | FieldKind::Choice { .. })
}

/// How much darker a push button's background is while pressed.
const PRESSED: f32 = 0.25;

/// A push button's background while it is pressed: its own (grey, RGB or CMYK) darker, or a
/// mid grey when it has none.
fn pressed_fill(bg: Option<&[f32]>) -> Vec<f32> {
    match bg {
        Some(&[c, m, y, k]) => vec![c, m, y, k + (1.0 - k) * PRESSED],
        Some(c) if !c.is_empty() => c.iter().map(|x| x * (1.0 - PRESSED)).collect(),
        _ => vec![1.0 - PRESSED],
    }
}

/// The empty value for a kind of field.
pub(crate) fn empty(kind: &FieldKind) -> FieldValue {
    match kind {
        FieldKind::Text { .. } => FieldValue::Text(String::new()),
        FieldKind::Check => FieldValue::Check(false),
        FieldKind::Radio | FieldKind::Choice { .. } => FieldValue::Choice(Vec::new()),
        FieldKind::Button | FieldKind::Signature => FieldValue::None,
    }
}

/// Check that a value suits a field, and normalise it: a choice given by its shown text
/// becomes its export value.
pub(crate) fn check_value(field: &Field, value: FieldValue) -> Result<FieldValue> {
    let name = &field.name;
    let writable = |s: &str| -> Result<()> {
        let s: String = s.chars().filter(|c| !matches!(c, '\n' | '\r')).collect();
        let bad = unwritable(FontChoice::default(), &s);
        if bad.is_empty() {
            return Ok(());
        }
        bail!("{}", cant_write(&bad))
    };
    let exports = || -> Vec<&str> { field.options.iter().map(|o| o.0.as_str()).collect() };
    match (&field.kind, value) {
        (
            FieldKind::Text {
                multiline, max_len, ..
            },
            FieldValue::Text(t),
        ) => {
            if !multiline && t.contains(['\n', '\r']) {
                bail!("\"{name}\" is a single-line field; its value can't have line breaks");
            }
            if let Some(n) = max_len {
                if t.chars().count() > *n {
                    bail!("\"{name}\" takes at most {n} characters");
                }
            }
            writable(&t)?;
            Ok(FieldValue::Text(t))
        }
        (FieldKind::Check, v @ FieldValue::Check(_)) => Ok(v),
        (FieldKind::Radio, FieldValue::Choice(c)) => match c.as_slice() {
            [] => Ok(FieldValue::Choice(c)),
            [one] if exports().contains(&one.as_str()) => Ok(FieldValue::Choice(c)),
            [one] => bail!(
                "\"{one}\" isn't one of the choices for \"{name}\": {}",
                exports().join(", ")
            ),
            _ => bail!("\"{name}\" is a radio group; only one choice can be made"),
        },
        (
            FieldKind::Choice {
                combo,
                editable,
                multi,
                ..
            },
            FieldValue::Choice(c),
        ) => {
            if !multi && c.len() > 1 {
                bail!("\"{name}\" takes only one choice");
            }
            let mut out = Vec::new();
            for v in c {
                let by_shown = field.options.iter().find(|o| o.1 == v).map(|o| o.0.clone());
                if exports().contains(&v.as_str()) {
                    out.push(v);
                } else if let Some(e) = by_shown {
                    out.push(e);
                } else if *combo && *editable {
                    writable(&v)?;
                    out.push(v);
                } else {
                    bail!(
                        "\"{v}\" isn't one of the choices for \"{name}\": {}",
                        exports().join(", ")
                    );
                }
            }
            Ok(FieldValue::Choice(out))
        }
        (FieldKind::Button, _) => bail!("\"{name}\" is a push button; it has no value to set"),
        (FieldKind::Signature, _) => bail!(
            "\"{name}\" is a signature field, which takes a digital signature rather than a \
             value: sign it with Forms and sign > Digital signature > Sign with digital ID… in \
             the app, or `limarepdf-cli sign --field \"{name}\"`"
        ),
        _ => bail!("the value doesn't suit the field \"{name}\""),
    }
}

/// The font name, size and text colour from a `/DA` string.
pub(crate) fn parse_da(da: &[u8]) -> (Option<Vec<u8>>, f32, Option<Operation>) {
    let ops = Content::decode(da)
        .map(|c| c.operations)
        .unwrap_or_default();
    let (mut font, mut size, mut color) = (None, 0.0, None);
    for o in ops {
        match o.operator.as_str() {
            "Tf" if o.operands.len() == 2 => {
                font = o.operands[0].as_name().ok().map(<[u8]>::to_vec);
                size = o.operands[1].as_float().unwrap_or(0.0).max(0.0);
            }
            "g" | "rg" | "k" => color = Some(o),
            _ => {}
        }
    }
    (font, size, color)
}

pub(crate) fn encode_da(font: &[u8], size: f32, color: Option<&Operation>) -> Vec<u8> {
    let mut ops = vec![Operation::new(
        "Tf",
        vec![Object::Name(font.to_vec()), Object::from(size)],
    )];
    ops.extend(color.cloned());
    Content { operations: ops }.encode().unwrap_or_default()
}

/// `d`'s `/DA` naming its font as `renamed` says, when it names one renamed.
pub(crate) fn rename_da(d: &mut Dictionary, renamed: &std::collections::HashMap<Vec<u8>, Vec<u8>>) {
    let Ok(Object::String(s, _)) = d.get(b"DA") else {
        return;
    };
    let (font, size, colour) = parse_da(s);
    if let Some(new) = font.and_then(|f| renamed.get(&f)) {
        let da = encode_da(new, size, colour.as_ref());
        d.set("DA", Object::String(da, StringFormat::Literal));
    }
}
