//! Making and changing form fields (#231): new fields of each kind, moving, resizing and
//! deleting them, their properties, and the pages' tab order. The one owner of where a field
//! is in the form's tree and what it is named: signing names and lists its new signature
//! fields here too. Drawing stays `form_write`'s and `form_ap`'s, reading `forms.rs`'.

use crate::annots::{HIDDEN, LOCKED, NO_VIEW, PRINT};
use crate::doc::{decode_text, encode_text};
use crate::edit::numbered;
use crate::form_ap::{self, nums, Body, Metrics};
use crate::form_buttons::ButtonStep;
use crate::form_settings::{check_scripts, Setting, TextScripts};
use crate::form_write::{check_value, encode_da, parse_da};
use crate::forms::{
    button_export, Node, COMB, COMBO, DO_NOT_SCROLL, DO_NOT_SPELL_CHECK, EDIT, MULTILINE,
    MULTI_SELECT, NO_TOGGLE_TO_OFF, PASSWORD, PUSH_BUTTON, RADIO, READ_ONLY, REQUIRED,
};
use crate::matrix as mx;
use crate::sig_verify::field_lock;
use crate::{Align, Field, FieldKind, FieldLock, FieldValue, Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::content::Operation;
use lopdf::{dictionary, Dictionary, Object, ObjectId, StringFormat};
use std::collections::HashSet;
use std::mem::discriminant;

/// The smallest side a field's box may have, in points.
const MIN_SIDE: f32 = 1.0;
/// The widest border a field may have, in points (Acrobat offers 1, 2 and 3).
const MAX_BORDER: f32 = 12.0;
/// The largest text size a field may ask for, in points.
const MAX_SIZE: f32 = 1000.0;
/// The most entries of the document's structure looked at for a page's tab order in it
/// (`/Tabs /S`); the widgets past them follow in the page's order.
const STRUCTURE_STEPS: usize = 1 << 20;
/// What a field holds that a widget doesn't: taken out of a radio button that was a field of
/// its own when it joins a group.
const FIELD_KEYS: [&[u8]; 11] = [
    b"T", b"TU", b"TM", b"FT", b"Ff", b"V", b"DV", b"Opt", b"I", b"MaxLen", b"Kids",
];
/// What a field may inherit from its parents that a new parent mustn't change: kept on the
/// field itself when it moves to another ([`Pdf::keep_inherited`]).
pub(crate) const INHERITED: [&[u8]; 8] =
    [b"FT", b"Ff", b"V", b"DV", b"DA", b"Q", b"MaxLen", b"Opt"];

/// Why an XFA-only form's fields can't be made or changed.
pub(crate) const XFA_ONLY: &str =
    "This form was made for Adobe Reader (an XFA form): its fields are \
                        laid out from data only Adobe software reads, so LimarePDF can't add or \
                        change them.";

/// A kind of field to make ([`Pdf::add_form_field`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewField {
    Text,
    Checkbox,
    Radio,
    /// A drop-down list.
    Dropdown,
    /// A list box.
    List,
    /// A push button (#401).
    Button,
    Signature,
}

impl NewField {
    /// What its fields are named, numbered from 1, as Acrobat names them; a radio button's
    /// group's.
    fn stem(self) -> &'static str {
        match self {
            NewField::Text => "Text",
            NewField::Checkbox => "Checkbox",
            NewField::Radio => "Group",
            NewField::Dropdown => "Dropdown",
            NewField::List => "List",
            NewField::Button => "Button",
            NewField::Signature => "Signature",
        }
    }
}

/// A new push button's label, and its background: a light grey.
const BUTTON_LABEL: &str = "Button";
const BUTTON_FILL: f32 = 0.85;

/// Where a field's widget is shown: Acrobat's Visible, Visible but doesn't print, Hidden but
/// printable and Hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Everywhere,
    ScreenOnly,
    PaperOnly,
    Hidden,
}

impl Shown {
    /// Where an annotation with flags `flags` is shown.
    fn of(flags: i64) -> Self {
        let on = |bit| flags & bit != 0;
        match (on(HIDDEN), on(NO_VIEW), on(PRINT)) {
            (true, ..) | (false, true, false) => Shown::Hidden,
            (false, true, true) => Shown::PaperOnly,
            (false, false, true) => Shown::Everywhere,
            (false, false, false) => Shown::ScreenOnly,
        }
    }

    /// The annotation flags that show it there.
    fn flags(self) -> i64 {
        match self {
            Shown::Everywhere => PRINT,
            Shown::ScreenOnly => 0,
            Shown::PaperOnly => PRINT | NO_VIEW,
            Shown::Hidden => HIDDEN,
        }
    }
}

/// A field's border (`/BS /S`). Beveled and inset are drawn solid, inside wider padding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderStyle {
    Solid,
    Dashed,
    Beveled,
    Inset,
    Underline,
}

impl BorderStyle {
    fn of(s: u8) -> Self {
        match s {
            b'D' => BorderStyle::Dashed,
            b'B' => BorderStyle::Beveled,
            b'I' => BorderStyle::Inset,
            b'U' => BorderStyle::Underline,
            _ => BorderStyle::Solid,
        }
    }

    fn name(self) -> &'static str {
        match self {
            BorderStyle::Solid => "S",
            BorderStyle::Dashed => "D",
            BorderStyle::Beveled => "B",
            BorderStyle::Inset => "I",
            BorderStyle::Underline => "U",
        }
    }
}

/// What a checkbox or radio button shows when it is on: Acrobat's six marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonMark {
    Check,
    Circle,
    Cross,
    Diamond,
    Square,
    Star,
}

impl ButtonMark {
    /// Its character in ZapfDingbats, as Acrobat writes it in `/MK /CA`.
    fn code(self) -> u8 {
        match self {
            ButtonMark::Check => b'4',
            ButtonMark::Circle => form_ap::CIRCLE,
            ButtonMark::Cross => b'8',
            ButtonMark::Diamond => b'u',
            ButtonMark::Square => b'n',
            ButtonMark::Star => b'H',
        }
    }

    /// The mark the character `c` is; another character reads as a check mark.
    fn of(c: u8) -> Self {
        [
            ButtonMark::Circle,
            ButtonMark::Cross,
            ButtonMark::Diamond,
            ButtonMark::Square,
            ButtonMark::Star,
        ]
        .into_iter()
        .find(|m| m.code() == c)
        .unwrap_or(ButtonMark::Check)
    }
}

/// The font a field's text is set in: one of the standard three, or another the field names,
/// by its name, kept as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldFont {
    Helvetica,
    Times,
    Courier,
    Other(String),
}

impl FieldFont {
    fn of(base: &str) -> Self {
        match base {
            "Helvetica" => FieldFont::Helvetica,
            "Times-Roman" => FieldFont::Times,
            "Courier" => FieldFont::Courier,
            other => FieldFont::Other(other.to_string()),
        }
    }

    /// The standard font's name, and the name Acrobat gives it in a form's fonts.
    fn standard(&self) -> Option<(&'static str, &'static str)> {
        match self {
            FieldFont::Helvetica => Some(("Helvetica", "Helv")),
            FieldFont::Times => Some(("Times-Roman", "TiRo")),
            FieldFont::Courier => Some(("Courier", "Cour")),
            FieldFont::Other(_) => None,
        }
    }
}

/// How a field's widget looks.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldLook {
    /// A checkbox's and a radio button's is ZapfDingbats, where their marks are.
    pub font: FieldFont,
    /// In points; 0 fits the text to the field.
    pub size: f32,
    pub text_color: [f32; 3],
    /// `None`: no border, or no background.
    pub border_color: Option<[f32; 3]>,
    pub fill_color: Option<[f32; 3]>,
    pub border_width: f32,
    pub border_style: BorderStyle,
    /// Left, centred or right; never justified.
    pub align: Align,
}

/// What a field of each kind has of its own.
#[derive(Clone, Debug, PartialEq)]
pub enum KindProperties {
    Text {
        multiline: bool,
        password: bool,
        /// At most this many characters.
        max_len: Option<usize>,
        /// Spread over `max_len` equal boxes, one character in each.
        comb: bool,
        /// Whether what is typed is checked for spelling (Acrobat's Check spelling, #427).
        spelling: bool,
        /// Whether its text may run on past the field, scrolling (Acrobat's Scroll long
        /// text, #427); when not, it takes no more than it shows.
        scrolls: bool,
        /// Its format, calculation and check (#232).
        scripts: TextScripts,
    },
    Checkbox {
        mark: ButtonMark,
        /// The value it gives the field when ticked.
        export: String,
    },
    Radio {
        mark: ButtonMark,
        /// The value choosing this button gives its group.
        choice: String,
    },
    Dropdown {
        /// (export value, text shown).
        options: Vec<(String, String)>,
        /// Whether a value of one's own can be typed.
        editable: bool,
        /// Whether what is typed in it is checked for spelling (#427).
        spelling: bool,
    },
    List {
        options: Vec<(String, String)>,
        /// Whether more than one option can be chosen.
        multi: bool,
    },
    Signature {
        /// What signing it locks (#429), its `/Lock`, as Acrobat's Signed tab sets it: every
        /// field, only some or all but some; `None` for nothing. A `/P` (what the whole
        /// document allows after, PDF 2.0) another app wrote is kept as it is.
        lock: Option<FieldLock>,
    },
    /// A push button (#401): its label, drawn on it (`/MK /CA`), and what a click on it does,
    /// in order. One showing a picture keeps its look and label as they are.
    Button {
        label: String,
        actions: Vec<ButtonStep>,
        /// Whether it shows a picture: an icon (`/MK /I`), or one in its drawing. Read
        /// only.
        picture: bool,
    },
}

/// A field's properties, as the widget [`Pdf::field_properties`] is given shows them: its
/// name, description, settings, default value and kind's own are the field's; where it is
/// shown, its look, a checkbox's or radio button's mark and value, and a push button's label
/// and actions are the widget's.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldProperties {
    /// Its full name, parents' names before it, joined by periods. A radio button's is its
    /// group's: a new name moves it to that group.
    pub name: String,
    /// The tooltip readers show (`/TU`).
    pub description: String,
    pub required: bool,
    pub read_only: bool,
    /// Locked fields (each widget's Locked flag) can't be changed, moved or deleted.
    pub locked: bool,
    pub shown: Shown,
    /// What resetting the form gives it.
    pub default: FieldValue,
    pub look: FieldLook,
    pub kind: KindProperties,
}

/// How a page's fields are ordered by where they are ([`Pdf::tab_order_by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabOrder {
    /// Row by row down the page, each left to right.
    Rows,
    /// Column by column across the page, each top to bottom.
    Columns,
}

/// A text string: plain when it is ASCII, UTF-16 otherwise.
pub(crate) fn text(s: &str) -> Object {
    Object::String(encode_text(s), StringFormat::Literal)
}

/// Things on a page, each with its box (displayed-page points, y down), in rows or columns,
/// as `by` says: one joins a row (a column) when its middle is level with the first's in it.
/// The tab order's rule ([`Pdf::tab_order_by`]), and the order found fields are made in
/// (`form_detect`).
pub(crate) fn in_order<T>(placed: Vec<(T, [f32; 4])>, by: TabOrder) -> Vec<T> {
    // Across a line, then down the lines: x then y for rows, y then x for columns.
    let mut placed: Vec<(T, [f32; 4])> = (placed.into_iter())
        .map(|(t, b)| match by {
            TabOrder::Rows => (t, b),
            TabOrder::Columns => (t, [b[1], b[0], b[3], b[2]]),
        })
        .collect();
    let along = |a: &(T, [f32; 4]), b: &(T, [f32; 4])| {
        a.1[0].total_cmp(&b.1[0]).then(a.1[1].total_cmp(&b.1[1]))
    };
    placed.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]).then(a.1[0].total_cmp(&b.1[0])));
    let mut out = Vec::new();
    let mut line: Vec<(T, [f32; 4])> = Vec::new();
    let mut band = (0.0, 0.0);
    for (t, b) in placed {
        let middle = (b[1] + b[3]) / 2.0;
        if !line.is_empty() && !(band.0..=band.1).contains(&middle) {
            line.sort_by(along);
            out.extend(line.drain(..).map(|(t, _)| t));
        }
        if line.is_empty() {
            band = (b[1], b[3]);
        }
        line.push((t, b));
    }
    line.sort_by(along);
    out.extend(line.into_iter().map(|(t, _)| t));
    out
}

fn name(s: &str) -> Object {
    Object::Name(s.as_bytes().to_vec())
}

/// `flags` with `bit` set or cleared.
fn with(flags: i64, bit: i64, on: bool) -> i64 {
    match on {
        true => flags | bit,
        false => flags & !bit,
    }
}

/// A colour of 1 (grey), 3 (RGB) or 4 (CMYK) numbers as RGB.
fn rgb(c: &[f32]) -> [f32; 3] {
    match *c {
        [g] => [g; 3],
        [r, g, b] => [r, g, b],
        [c, m, y, k] => [
            (1.0 - c) * (1.0 - k),
            (1.0 - m) * (1.0 - k),
            (1.0 - y) * (1.0 - k),
        ],
        _ => [0.0; 3],
    }
}

/// Refuses a field's name that isn't one: empty, or with an empty part between periods.
fn check_name(name: &str) -> Result<()> {
    if name.split('.').any(str::is_empty) {
        bail!("a field's name can't be empty, start or end with a period, or have two together");
    }
    Ok(())
}

/// Refuses properties no field can have, before the document is looked at. Only what
/// changes is checked: a field another app made as LimarePDF wouldn't keeps what it has.
fn check_properties(old: &FieldProperties, new: &FieldProperties) -> Result<()> {
    if discriminant(&old.kind) != discriminant(&new.kind) {
        bail!("a field's kind can't be changed");
    }
    if new.name != old.name {
        check_name(&new.name)?;
    }
    let (o, n) = (&old.look, &new.look);
    if let (
        KindProperties::Button { label, picture, .. },
        KindProperties::Button {
            label: was,
            picture: had,
            ..
        },
    ) = (&new.kind, &old.kind)
    {
        if picture != had {
            bail!("a button's picture can't be added or taken away");
        }
        if *had && (o != n || label != was) {
            bail!("a button showing a picture keeps its look and label as they are");
        }
    }
    if n.size != o.size && !(n.size == 0.0 || (1.0..=MAX_SIZE).contains(&n.size)) {
        bail!("a field's text size is from 1 to {MAX_SIZE} points, or Auto");
    }
    if n.border_width != o.border_width && !(0.0..=MAX_BORDER).contains(&n.border_width) {
        bail!("a field's border is at most {MAX_BORDER} points wide");
    }
    let colours = [
        (Some(n.text_color), Some(o.text_color)),
        (n.border_color, o.border_color),
        (n.fill_color, o.fill_color),
    ];
    let changed = colours.into_iter().filter(|(n, o)| n != o);
    if !(changed.flat_map(|(n, _)| n).flatten()).all(|c| (0.0..=1.0).contains(&c)) {
        bail!("a colour's parts are from 0 to 1");
    }
    if n.align == Align::Justified {
        bail!("a field's text is left, centred or right");
    }
    if o.font != n.font {
        if matches!(
            new.kind,
            KindProperties::Checkbox { .. } | KindProperties::Radio { .. }
        ) {
            bail!("a checkbox's or radio button's mark is drawn in ZapfDingbats");
        }
        if n.font.standard().is_none() {
            bail!("a field's text can be set in Helvetica, Times or Courier");
        }
    }
    match (&new.kind, &old.kind) {
        (
            KindProperties::Text {
                multiline,
                password,
                max_len,
                comb,
                scripts,
                ..
            },
            KindProperties::Text { scripts: had, .. },
        ) if new.kind != old.kind => {
            if *max_len == Some(0) {
                bail!("a character limit is at least 1");
            }
            if *comb && (max_len.is_none() || *multiline || *password) {
                bail!(
                    "a field of character boxes needs a character limit, and is neither \
                     multi-line nor a password"
                );
            }
            check_scripts(scripts, had)?;
        }
        (
            KindProperties::Checkbox { export: v, .. } | KindProperties::Radio { choice: v, .. },
            KindProperties::Checkbox { export: was, .. }
            | KindProperties::Radio { choice: was, .. },
        ) if v != was => {
            if v.is_empty() || v == "Off" {
                bail!("a button's value can't be empty or \"Off\"");
            }
        }
        (
            KindProperties::Dropdown { options, .. } | KindProperties::List { options, .. },
            KindProperties::Dropdown { options: was, .. }
            | KindProperties::List { options: was, .. },
        ) if options != was => {
            let mut seen = HashSet::new();
            for (export, _) in options {
                if export.is_empty() || !seen.insert(export) {
                    bail!("each option needs a value of its own: \"{export}\" isn't");
                }
            }
        }
        _ => {}
    }
    Ok(())
}

impl Pdf {
    /// Make a field of `kind` on page `page_index` (zero-based) in the box `rect`
    /// (displayed-page points, y down), named as Acrobat names them: "Text1", "Checkbox1",
    /// "Group1", "Dropdown1", "List1", "Button1", "Signature1", with the first number no
    /// field has. The form is made when there is none. A radio button joins the radio group
    /// named `group`, with the first choice ("Choice1", "Choice2"…) its buttons don't have;
    /// without one it starts a group of its own. Text, lists and signature fields have no
    /// border or background, a checkbox a thin black square and a radio button a thin black
    /// circle; a push button is labelled "Button" on light grey in a thin black border, darker
    /// while pressed, and does nothing until given actions. Text is set in Helvetica, its
    /// size fitting the field. On a turned page the field is upright. Refused, with nothing
    /// changed, in an XFA-only form. Returns the new widget.
    pub fn add_form_field(
        &mut self,
        page_index: usize,
        kind: NewField,
        rect: [f32; 4],
        group: Option<&str>,
    ) -> Result<(u32, u16)> {
        if self.xfa_only() {
            bail!(XFA_ONLY);
        }
        let page = self.page_id_at(page_index)?;
        let (to_user, _, _) = self.vis_down(page);
        let r = mx::transform_rect(to_user, rect);
        if r[2] - r[0] < MIN_SIDE || r[3] - r[1] < MIN_SIDE {
            bail!("a form field needs a box at least {MIN_SIDE} point wide and tall");
        }
        let joined = match group {
            Some(g) if kind == NewField::Radio => Some(self.radio_group(g)?),
            Some(_) => bail!("only a radio button joins a group"),
            None => None,
        };
        let rot = self.page_rotation(page).rem_euclid(360);
        self.atomically(|p| {
            let mut w = dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "Rect" => nums(&r), "P" => page,
                "F" => PRINT,
            };
            let mut mk = Dictionary::new();
            if rot != 0 {
                mk.set("R", rot);
            }
            if matches!(kind, NewField::Checkbox | NewField::Radio) {
                let mark = match kind {
                    NewField::Radio => ButtonMark::Circle,
                    _ => ButtonMark::Check,
                };
                mk.set("BC", nums(&[0.0]));
                mk.set("CA", Object::string_literal(vec![mark.code()]));
                w.set("BS", dictionary! { "W" => 1, "S" => "S" });
                w.set("AS", "Off");
            }
            if kind == NewField::Button {
                mk.set("BC", nums(&[0.0]));
                mk.set("BG", nums(&[BUTTON_FILL]));
                mk.set("CA", text(BUTTON_LABEL));
                w.set("BS", dictionary! { "W" => 1, "S" => "S" });
                // Shown pressed while it is (its down appearance).
                w.set("H", "P");
            }
            w.set("MK", mk);
            let zapf = || text("/ZaDb 0 Tf 0 g");
            if kind == NewField::Radio {
                let (group, choice) = match joined {
                    Some(j) => j,
                    None => {
                        let g = dictionary! {
                            "FT" => "Btn", "Ff" => RADIO | NO_TOGGLE_TO_OFF,
                            "T" => text(&p.free_field_name(kind.stem())?), "V" => "Off",
                            "DA" => zapf(), "Kids" => Vec::<Object>::new(),
                        };
                        let g = p.doc.add_object(g);
                        p.add_to_fields(g)?;
                        (g, "Choice1".to_string())
                    }
                };
                w.set("Parent", group);
                let id = p.doc.add_object(w);
                p.attach(id, Some(group))?;
                p.push_annot(page, id)?;
                let (_, node) = p.widget_field(id)?;
                let c = p.stage_button(&node, id, choice, true)?;
                p.put_check(c)?;
                p.form_changed();
                return Ok(id);
            }
            w.set("T", text(&p.free_field_name(kind.stem())?));
            let helv = |p: &mut Pdf| -> Result<Object> {
                let font = p.form_font(&FieldFont::Helvetica)?;
                let black = Operation::new("g", vec![0.into()]);
                Ok(Object::String(
                    encode_da(&font, 0.0, Some(&black)),
                    StringFormat::Literal,
                ))
            };
            match kind {
                NewField::Text => {
                    w.set("FT", "Tx");
                    w.set("DA", helv(p)?);
                }
                NewField::Checkbox => {
                    w.set("FT", "Btn");
                    w.set("V", "Off");
                    w.set("DA", zapf());
                }
                NewField::Dropdown | NewField::List => {
                    w.set("FT", "Ch");
                    if kind == NewField::Dropdown {
                        w.set("Ff", COMBO);
                    }
                    w.set("Opt", Vec::<Object>::new());
                    w.set("DA", helv(p)?);
                }
                NewField::Button => {
                    w.set("FT", "Btn");
                    w.set("Ff", PUSH_BUTTON);
                    w.set("DA", helv(p)?);
                }
                NewField::Signature => w.set("FT", "Sig"),
                NewField::Radio => unreachable!("made above"),
            }
            let id = p.doc.add_object(w);
            p.push_annot(page, id)?;
            p.add_to_fields(id)?;
            let (field, node) = p.widget_field(id)?;
            p.draw_as_it_is(&field, &node, id)?;
            p.form_changed();
            Ok(id)
        })
    }

    /// Move the field widget `widget` on page `page_index` (zero-based) so its box becomes
    /// `to` (displayed-page points, y down), as [`Pdf::move_annotation`] moves annotations;
    /// drawn again when its size changed. Refused, with nothing changed, for a locked field,
    /// a signed signature field and in an XFA-only form.
    pub fn move_form_field(
        &mut self,
        page_index: usize,
        widget: (u32, u16),
        to: [f32; 4],
    ) -> Result<()> {
        let (field, node) = self.widget_field(widget)?;
        self.check_changeable(&field, &node, false)?;
        let page = self.page_id_at(page_index)?;
        if self.annot_page(widget)? != page {
            bail!("the field isn't on page {}", page_index + 1);
        }
        let (to_user, _, _) = self.vis_down(page);
        let r = mx::transform_rect(to_user, to);
        if r[2] - r[0] < MIN_SIDE || r[3] - r[1] < MIN_SIDE {
            bail!("a form field needs a box at least {MIN_SIDE} point wide and tall");
        }
        let rect = |p: &Pdf| -> Option<[f32; 4]> {
            let d = p.doc.get_dictionary(widget).ok()?;
            p.rect(d.get(b"Rect").ok()?)
        };
        let old = rect(self);
        self.atomically(|p| {
            p.move_annotation(page_index, widget, to)?;
            let size = |r: [f32; 4]| (r[2] - r[0], r[3] - r[1]);
            let resized = match (old.map(size), rect(p).map(size)) {
                (Some((ow, oh)), Some((nw, nh))) => {
                    (ow - nw).abs() > 0.01 || (oh - nh).abs() > 0.01
                }
                _ => true,
            };
            if resized {
                let (field, node) = p.widget_field(widget)?;
                p.draw_as_it_is(&field, &node, widget)?;
            }
            p.form_changed();
            Ok(())
        })
    }

    /// Delete the field widget `widget`, and its field with it when it was the field's last
    /// (the form too when that was its last field). A checkbox's or radio button's value
    /// that was this widget's goes with it. Refused, with nothing changed, for a locked
    /// field, a signed signature field and in an XFA-only form.
    pub fn delete_form_field(&mut self, widget: (u32, u16)) -> Result<()> {
        let (field, node) = self.widget_field(widget)?;
        self.check_changeable(&field, &node, false)?;
        let button = matches!(field.kind, FieldKind::Check | FieldKind::Radio);
        let state = self.on_state(widget).filter(|_| button);
        // Its state is still the value when another widget has it too.
        let shared = state.as_ref().is_some_and(|s| {
            (node.widgets.iter()).any(|&w| w != widget && self.on_state(w).as_ref() == Some(s))
        });
        self.atomically(|p| {
            if let Some(state) = state.filter(|_| !shared && node.widgets.len() > 1) {
                let d = p.doc.get_dictionary_mut(node.id)?;
                for key in [&b"V"[..], b"DV"] {
                    if d.get(key).and_then(Object::as_name).ok() == Some(state.as_bytes()) {
                        d.set(key, "Off");
                    }
                }
            }
            let gone = HashSet::from([widget]);
            p.drop_annotations(gone.clone())?;
            p.prune_fields(&gone, false)?;
            p.form_changed();
            Ok(())
        })
    }

    /// Whether the field the widget `widget` shows can be moved, resized, deleted or changed
    /// now, as those refuse it: not a signed signature field, a locked field or a field of an
    /// XFA-only form, each said in the error.
    pub fn field_changeable(&self, widget: (u32, u16)) -> Result<()> {
        let (field, node) = self.widget_field(widget)?;
        self.check_changeable(&field, &node, false)
    }

    /// The properties of the field the widget `widget` shows ([`FieldProperties`]).
    pub fn field_properties(&self, widget: (u32, u16)) -> Result<FieldProperties> {
        let (field, node) = self.widget_field(widget)?;
        self.properties_of(&field, &node, widget)
    }

    /// Give the field the widget `widget` shows the properties `props`, as
    /// [`Pdf::field_properties`] reads them; only what differs changes. Its widget, or every
    /// widget of the field when its kind's own properties change, is drawn again. A name
    /// taken by another field, or one that would put the field below a field or hold fields
    /// below it, is refused; a period in it puts the field below the one named before it,
    /// made for it when there is none (as other editors read the name). A radio button given
    /// another group's name joins it, with a choice of its own; given a new name, it starts
    /// a group of its own, or renames its group when it was its only button. A push button's
    /// actions are written as [`ButtonStep`] says; one showing a picture keeps its look and
    /// label. Refused, with nothing changed, when anything can't be set, for a signed
    /// signature field, in an XFA-only form, and for a locked field unless only `locked`
    /// changes.
    pub fn set_field_properties(
        &mut self,
        widget: (u32, u16),
        props: &FieldProperties,
    ) -> Result<()> {
        let (field, node) = self.widget_field(widget)?;
        let old = self.properties_of(&field, &node, widget)?;
        if old == *props {
            return Ok(());
        }
        let only_unlocked = FieldProperties {
            locked: true,
            ..props.clone()
        } == old;
        self.check_changeable(&field, &node, only_unlocked)?;
        check_properties(&old, props)?;
        self.atomically(|p| p.put_properties(widget, &field, &node, &old, props))
    }

    /// The widgets on page `page_index` (zero-based), in the order Tab goes through them: by
    /// rows, by columns or as the document's structure has them, as the page asks (`/Tabs`
    /// R, C or S, its widgets the structure leaves out following in the page's order), else
    /// in the page's order (its `/Annots`).
    pub fn tab_order(&self, page_index: usize) -> Vec<(u32, u16)> {
        let Ok(page) = self.page_id_at(page_index) else {
            return Vec::new();
        };
        let widgets = self.page_widgets(page);
        let tabs = (self.doc.get_dictionary(page).ok())
            .and_then(|d| d.get(b"Tabs").ok())
            .and_then(|o| self.name_value(o));
        match tabs {
            Some(b"R") => self.arranged(page, widgets, TabOrder::Rows),
            Some(b"C") => self.arranged(page, widgets, TabOrder::Columns),
            Some(b"S") => self.structure_order(widgets),
            _ => widgets,
        }
    }

    /// The widgets on page `page_index` (zero-based) ordered by where they are, as `by`
    /// says: a field joins a row (a column) when its middle is level with the first field's
    /// in it. Widgets without a box follow in the page's order.
    pub fn tab_order_by(&self, page_index: usize, by: TabOrder) -> Vec<(u32, u16)> {
        let Ok(page) = self.page_id_at(page_index) else {
            return Vec::new();
        };
        self.arranged(page, self.page_widgets(page), by)
    }

    /// Set the tab order of page `page_index` (zero-based) to `order`, which holds each of its
    /// widgets once: they take each other's places in the page's list of annotations, other
    /// annotations keeping theirs, and the page's `/Tabs` goes, so readers follow the list.
    /// Refused, with nothing changed, otherwise.
    pub fn set_tab_order(&mut self, page_index: usize, order: &[(u32, u16)]) -> Result<()> {
        let page = self.page_id_at(page_index)?;
        let mut have = self.page_widgets(page);
        let mut given = order.to_vec();
        have.sort();
        given.sort();
        if have != given {
            bail!("a tab order holds each of the page's fields once");
        }
        if order.is_empty() {
            // No fields: nothing to order.
            return Ok(());
        }
        self.atomically(|p| {
            let (at, list) = p
                .annots_at(page)
                .map(|(at, l)| (at, l.to_vec()))
                .unwrap_or_default();
            let mut next = order.iter();
            let mut placed = HashSet::new();
            let list: Vec<Object> = (list.into_iter())
                .map(|o| match o.as_reference() {
                    Ok(id) if given.binary_search(&id).is_ok() && placed.insert(id) => {
                        next.next().map_or(o, |&w| w.into())
                    }
                    _ => o,
                })
                .collect();
            match at {
                Some(at) => *p.doc.get_object_mut(at)? = Object::Array(list),
                None => p.doc.get_dictionary_mut(page)?.set("Annots", list),
            }
            p.doc.get_dictionary_mut(page)?.remove(b"Tabs");
            Ok(())
        })
    }

    /// "Signature1", "Text2", ...: `stem` and the first number from 1 no top-level field's
    /// name has, those past what a walk of the form reads too (refused then).
    pub(crate) fn free_field_name(&self, stem: &str) -> Result<String> {
        let mut taken: HashSet<String> = (self.whole_form()?.into_iter())
            .filter_map(|(f, _)| f.name.split('.').next().map(str::to_string))
            .collect();
        for f in self.list_of(None)? {
            let t = (self.dict_of(&f))
                .and_then(|d| d.get(b"T").ok())
                .and_then(|t| self.text_value(t));
            taken.extend(t);
        }
        Ok(numbered(stem)
            .find(|n| !taken.contains(n))
            .expect("some number is free"))
    }

    /// Adds a new top-level field to the form, making the form if there is none.
    pub(crate) fn add_to_fields(&mut self, field: ObjectId) -> Result<()> {
        self.attach(field, None)
    }

    /// The field the widget `widget` shows, with its node, among every field: refused past
    /// what a walk of the form reads.
    pub(crate) fn widget_field(&self, widget: ObjectId) -> Result<(Field, Node)> {
        (self.whole_form()?.into_iter())
            .find(|(_, n)| n.widgets.contains(&widget))
            .ok_or_else(|| anyhow!("that isn't a form field"))
    }

    /// Refuses changing the field `field` (`node`): in an XFA-only form, a signed signature
    /// field, and a locked field unless `unlocking` it.
    pub(crate) fn check_changeable(
        &self,
        field: &Field,
        node: &Node,
        unlocking: bool,
    ) -> Result<()> {
        if self.xfa_only() {
            bail!(XFA_ONLY);
        }
        let name = &field.name;
        let signed = self.doc.get_dictionary(node.id).is_ok_and(|d| d.has(b"V"));
        if field.kind == FieldKind::Signature && signed {
            bail!("\"{name}\" holds a digital signature, so it can't be changed, moved or deleted");
        }
        if !unlocking && self.field_locked(node) {
            bail!("\"{name}\" is locked: unlock it to change, move or delete it");
        }
        Ok(())
    }

    /// Whether any of the field's widgets is locked.
    fn field_locked(&self, node: &Node) -> bool {
        (node.widgets.iter()).any(|&w| self.widget_flags(w) & LOCKED != 0)
    }

    fn widget_flags(&self, w: ObjectId) -> i64 {
        self.doc.get_dictionary(w).map_or(0, |d| self.flags(d))
    }

    /// The radio group named `name` a new button joins, and the first choice ("Choice1",
    /// "Choice2"…) its buttons don't have.
    fn radio_group(&self, name: &str) -> Result<(ObjectId, String)> {
        let (field, node) = (self.whole_form()?.into_iter())
            .find(|(f, _)| f.name == name)
            .ok_or_else(|| anyhow!("there is no radio group named \"{name}\""))?;
        if field.kind != FieldKind::Radio {
            bail!("\"{name}\" isn't a radio group");
        }
        self.check_changeable(&field, &node, false)?;
        if node.widgets.contains(&node.id) {
            bail!("\"{name}\" is a radio button of its own, which can't take others");
        }
        Ok((node.id, self.free_choice(&node)))
    }

    /// The first choice ("Choice1", "Choice2"…) no button of the group `node` has, by its
    /// state or its value.
    pub(crate) fn free_choice(&self, node: &Node) -> String {
        let states = node.widgets.iter().filter_map(|&w| self.on_state(w));
        let taken: HashSet<String> = states
            .flat_map(|s| [button_export(&s, &node.opt), s])
            .collect();
        numbered("Choice")
            .find(|c| !taken.contains(c))
            .expect("some number is free")
    }

    /// Draw the widget `w` of `field` (`node`) as it is: a text field or a choice showing its
    /// value, a checkbox or radio button on when the field's value is its state, an empty
    /// signature field its background and border, a push button its label, as it is and
    /// pressed. A radio button without a state of its own, and a push button showing a
    /// picture, are left as they are.
    pub(crate) fn draw_as_it_is(&mut self, field: &Field, node: &Node, w: ObjectId) -> Result<()> {
        match field.kind {
            FieldKind::Button if self.button_picture(w) => Ok(()),
            FieldKind::Text { .. } | FieldKind::Choice { .. } | FieldKind::Button => {
                let d = self.stage_widget(field, node, w, &field.value)?;
                self.put_widget(d)
            }
            FieldKind::Check | FieldKind::Radio => {
                let round = field.kind == FieldKind::Radio;
                let state = self
                    .on_state(w)
                    .or_else(|| (!round).then(|| "Yes".to_string()));
                let Some(state) = state else {
                    return Ok(());
                };
                let on = self.button_on(node, &state);
                let c = self.stage_button(node, w, state.clone(), round)?;
                self.put_check(c)?;
                let shown = if on { name(&state) } else { name("Off") };
                self.doc.get_dictionary_mut(w)?.set("AS", shown);
                Ok(())
            }
            FieldKind::Signature => {
                let (look, matrix) = self.widget_look(w)?;
                let none = Metrics::Bytes(Box::new([0.0; 256]));
                let content = form_ap::draw(&look, &Body::Empty, &none).bytes_content();
                let ap = self.add_appearance(&look, matrix, Dictionary::new(), content);
                self.doc
                    .get_dictionary_mut(w)?
                    .set("AP", dictionary! { "N" => ap });
                Ok(())
            }
        }
    }

    /// Whether the button field `node`'s value is the state `state`.
    fn button_on(&self, node: &Node, state: &str) -> bool {
        (self.inherited(node.id, b"V"))
            .and_then(|v| self.name_value(&v).map(<[u8]>::to_vec))
            .is_some_and(|v| v == state.as_bytes())
    }

    /// [`Pdf::field_properties`] of `field` (`node`), as its widget `widget` shows them.
    fn properties_of(
        &self,
        field: &Field,
        node: &Node,
        widget: ObjectId,
    ) -> Result<FieldProperties> {
        let d = self.doc.get_dictionary(widget)?;
        let export = || self.on_state(widget).map(|s| button_export(&s, &node.opt));
        let mark = |or| self.button_mark(widget).map_or(or, ButtonMark::of);
        let kind = match field.kind {
            FieldKind::Text {
                multiline,
                password,
                comb,
                max_len,
                spelling,
                scrolls,
            } => KindProperties::Text {
                multiline,
                password,
                max_len,
                comb,
                spelling,
                scrolls,
                scripts: TextScripts::of(&field.scripts),
            },
            FieldKind::Check => KindProperties::Checkbox {
                mark: mark(ButtonMark::Check),
                export: export().unwrap_or_else(|| "Yes".into()),
            },
            FieldKind::Radio => KindProperties::Radio {
                mark: mark(ButtonMark::Circle),
                choice: export().unwrap_or_default(),
            },
            FieldKind::Choice {
                combo: true,
                editable,
                spelling,
                ..
            } => KindProperties::Dropdown {
                options: node.opt.clone(),
                editable,
                spelling,
            },
            FieldKind::Choice { multi, .. } => KindProperties::List {
                options: node.opt.clone(),
                multi,
            },
            FieldKind::Signature => KindProperties::Signature {
                lock: (self.doc.get_dictionary(node.id).ok())
                    .and_then(|d| d.get(b"Lock").ok())
                    .and_then(|l| field_lock(self, l)),
            },
            FieldKind::Button => KindProperties::Button {
                label: self.button_label(widget),
                actions: self.click_steps(widget),
                picture: self.button_picture(widget),
            },
        };
        Ok(FieldProperties {
            name: field.name.clone(),
            description: field.tooltip.clone().unwrap_or_default(),
            required: field.required,
            read_only: field.read_only,
            locked: self.field_locked(node),
            shown: Shown::of(self.flags(d)),
            default: self.value_of(&field.kind, node.dv.as_ref(), &node.opt, &node.widgets),
            look: self.look_of(widget, node, d),
            kind,
        })
    }

    /// How the widget `widget` (its dictionary `d`) of the field `node` looks.
    fn look_of(&self, widget: ObjectId, node: &Node, d: &Dictionary) -> FieldLook {
        let (font, size, color) = parse_da(&self.widget_da(widget, node));
        // As it is drawn: in Helvetica when the font it names isn't in the form's.
        let base = (font.and_then(|n| self.dr_font(&n))).and_then(|f| {
            let f = self.dict_of(&f)?;
            Some(decode_text(f.get(b"BaseFont").ok()?.as_name().ok()?))
        });
        let parts = |o: Operation| -> Vec<f32> {
            o.operands
                .iter()
                .filter_map(|x| x.as_float().ok())
                .collect()
        };
        let (width, style) = self.widget_border(d);
        FieldLook {
            font: base.map_or(FieldFont::Helvetica, |b| FieldFont::of(&b)),
            size,
            text_color: color.map_or([0.0; 3], |c| rgb(&parts(c))),
            border_color: self.mk_color(d, b"BC").map(|c| rgb(&c)),
            fill_color: self.mk_color(d, b"BG").map(|c| rgb(&c)),
            border_width: width,
            border_style: BorderStyle::of(style),
            align: Align::of_q(self.widget_q(widget, node.q)),
        }
    }

    /// Write `new` over `old`, what differs, for the field `field` (`node`) its widget
    /// `widget` shows ([`Pdf::set_field_properties`]), and draw again what changed.
    fn put_properties(
        &mut self,
        widget: ObjectId,
        field: &Field,
        node: &Node,
        old: &FieldProperties,
        new: &FieldProperties,
    ) -> Result<()> {
        let id = node.id;
        if new.description != old.description {
            let d = self.doc.get_dictionary_mut(id)?;
            match new.description.is_empty() {
                true => _ = d.remove(b"TU"),
                false => d.set("TU", text(&new.description)),
            }
        }
        let was = (self.inherited(id, b"Ff"))
            .and_then(|o| self.int_value(&o))
            .unwrap_or(0);
        let mut ff = with(was, REQUIRED, new.required);
        ff = with(ff, READ_ONLY, new.read_only);
        // Whether the field's values and drawings change with its kind's own properties.
        let refill = new.kind != old.kind
            && !matches!(
                new.kind,
                KindProperties::Checkbox { .. }
                    | KindProperties::Radio { .. }
                    | KindProperties::Button { .. }
                    | KindProperties::Signature { .. }
            );
        let mut redraw = new.look != old.look;
        match (&new.kind, &old.kind) {
            (
                KindProperties::Text {
                    multiline,
                    password,
                    max_len,
                    comb,
                    spelling,
                    scrolls,
                    ..
                },
                KindProperties::Text { max_len: was, .. },
            ) => {
                ff = with(ff, MULTILINE, *multiline);
                ff = with(ff, PASSWORD, *password);
                ff = with(ff, COMB, *comb);
                ff = with(ff, DO_NOT_SPELL_CHECK, !*spelling);
                ff = with(ff, DO_NOT_SCROLL, !*scrolls);
                if max_len != was {
                    let d = self.doc.get_dictionary_mut(id)?;
                    match max_len {
                        Some(n) => d.set("MaxLen", *n as i64),
                        None => _ = d.remove(b"MaxLen"),
                    }
                }
            }
            (
                KindProperties::Dropdown {
                    options,
                    editable,
                    spelling,
                },
                KindProperties::Dropdown { options: was, .. },
            ) => {
                ff = with(ff, EDIT, *editable);
                ff = with(ff, DO_NOT_SPELL_CHECK, !*spelling);
                if options != was {
                    self.put_options(id, options)?;
                }
            }
            (
                KindProperties::List { options, multi },
                KindProperties::List { options: was, .. },
            ) => {
                ff = with(ff, MULTI_SELECT, *multi);
                if options != was {
                    self.put_options(id, options)?;
                }
            }
            (
                KindProperties::Checkbox { mark, export: v }
                | KindProperties::Radio { mark, choice: v },
                KindProperties::Checkbox {
                    mark: was_mark,
                    export: was,
                }
                | KindProperties::Radio {
                    mark: was_mark,
                    choice: was,
                },
            ) => {
                if mark != was_mark {
                    let mut mk = self.widget_mk(widget);
                    mk.set("CA", Object::string_literal(vec![mark.code()]));
                    self.doc.get_dictionary_mut(widget)?.set("MK", mk);
                    redraw = true;
                }
                if v != was {
                    if field.kind == FieldKind::Radio {
                        let others = (node.widgets.iter())
                            .filter(|&&w| w != widget)
                            .filter_map(|&w| self.on_state(w))
                            .map(|s| button_export(&s, &node.opt));
                        if others.into_iter().any(|o| o == *v) {
                            let name = &field.name;
                            bail!("another button of \"{name}\" has the choice \"{v}\"");
                        }
                    }
                    self.rename_state(widget, node, v)?;
                    redraw = true;
                }
            }
            (
                KindProperties::Button { label, actions, .. },
                KindProperties::Button {
                    label: was,
                    actions: did,
                    ..
                },
            ) => {
                if label != was {
                    let mut mk = self.widget_mk(widget);
                    match label.is_empty() {
                        true => _ = mk.remove(b"CA"),
                        false => mk.set("CA", text(label)),
                    }
                    self.doc.get_dictionary_mut(widget)?.set("MK", mk);
                    redraw = true;
                }
                // What a hybrid form's button did through its XFA part, which this change
                // takes away, it keeps as its own action (#236).
                if actions != did || did.iter().any(|s| !s.in_file()) {
                    self.put_click_steps(widget, actions)?;
                }
            }
            (KindProperties::Signature { lock }, KindProperties::Signature { lock: was })
                if lock != was =>
            {
                self.put_lock(id, lock.as_ref())?;
            }
            _ => {}
        }
        if ff != was {
            self.doc.get_dictionary_mut(id)?.set("Ff", ff);
        }
        if new.locked != old.locked {
            for &w in &node.widgets {
                let f = with(self.widget_flags(w), LOCKED, new.locked);
                self.doc.get_dictionary_mut(w)?.set("F", f);
            }
        }
        if new.shown != old.shown {
            let f = self.widget_flags(widget) & !(HIDDEN | PRINT | NO_VIEW);
            self.doc
                .get_dictionary_mut(widget)?
                .set("F", f | new.shown.flags());
        }
        if new.look != old.look {
            self.put_look(widget, node, &old.look, &new.look)?;
        }
        // Last: a radio button may go to another group.
        if new.name != old.name {
            self.rename(widget, field, node, &new.name)?;
        }
        // Its format, calculation and check, by its name as it is now: drawn and worked out
        // below.
        let mut worked = false;
        if let (KindProperties::Text { scripts, .. }, KindProperties::Text { scripts: was, .. }) =
            (&new.kind, &old.kind)
        {
            if scripts != was {
                let (_, node) = self.widget_field(widget)?;
                self.put_scripts(widget, &node, &new.name, was, scripts)?;
                worked = scripts.calculate != was.calculate
                    && matches!(scripts.calculate, Setting::Standard(_));
            }
        }
        let (field, node) = self.widget_field(widget)?;
        if new.default != old.default {
            self.put_default(&field, &node, widget, &new.default)?;
        } else if refill && check_value(&field, old.default.clone()).is_err() {
            self.doc.get_dictionary_mut(node.id)?.remove(b"DV");
        }
        if refill {
            // Its value, kept as far as it still fits: a choice no longer offered goes; text
            // that no longer fits is refused.
            let value = match (&field.value, &field.kind) {
                (
                    FieldValue::Choice(c),
                    FieldKind::Choice {
                        combo, editable, ..
                    },
                ) => {
                    let offered = |v: &String| field.options.iter().any(|o| o.0 == *v);
                    let kept = c.iter().filter(|v| (*combo && *editable) || offered(v));
                    FieldValue::Choice(kept.cloned().collect())
                }
                (v, _) => v.clone(),
            };
            let value = check_value(&field, value)?;
            let staged = self.stage_value(&field, &node, &value)?;
            self.commit_values(vec![staged])?;
        } else if redraw {
            self.draw_as_it_is(&field, &node, widget)?;
        }
        if worked {
            // Given a calculation, it and the fields worked out from it are worked out now.
            self.work_out_again(&new.name)?;
        }
        self.form_changed();
        Ok(())
    }

    /// The widget's `/MK`, a copy to change and set again.
    fn widget_mk(&self, widget: ObjectId) -> Dictionary {
        (self.doc.get_dictionary(widget).ok())
            .and_then(|d| d.get(b"MK").ok())
            .and_then(|o| self.dict_of(o))
            .cloned()
            .unwrap_or_default()
    }

    /// Write the look `new` over `old` in the widget `widget` of the field `node`: its
    /// `/DA` (font, size and colour), `/MK` (border and background), `/BS` and `/Q`, its own.
    fn put_look(
        &mut self,
        widget: ObjectId,
        node: &Node,
        old: &FieldLook,
        new: &FieldLook,
    ) -> Result<()> {
        if (&new.font, new.size, new.text_color) != (&old.font, old.size, old.text_color) {
            let (font, _, color) = parse_da(&self.widget_da(widget, node));
            let font = match font {
                Some(f) if new.font == old.font => f,
                _ => self.form_font(&new.font)?,
            };
            let color = match new.text_color != old.text_color {
                true => Some(Operation::new("rg", nums(&new.text_color))),
                false => color,
            };
            let da = encode_da(&font, new.size, color.as_ref());
            let da = Object::String(da, StringFormat::Literal);
            self.doc.get_dictionary_mut(widget)?.set("DA", da);
        }
        let mut mk = self.widget_mk(widget);
        let d = self.doc.get_dictionary_mut(widget)?;
        if (new.border_color, new.fill_color) != (old.border_color, old.fill_color) {
            for (key, c) in [("BC", new.border_color), ("BG", new.fill_color)] {
                match c {
                    Some(c) => mk.set(key, nums(&c)),
                    None => _ = mk.remove(key.as_bytes()),
                }
            }
            d.set("MK", mk);
        }
        if (new.border_width, new.border_style) != (old.border_width, old.border_style) {
            let (w, s) = (nums(&[new.border_width]).remove(0), new.border_style.name());
            d.set("BS", dictionary! { "W" => w, "S" => s });
            d.remove(b"Border");
        }
        if new.align != old.align {
            d.set("Q", new.align.q());
        }
        Ok(())
    }

    /// The name the form's fonts hold the standard font `font` under, added when none does:
    /// Acrobat's name for it (Helv, TiRo, Cour) when that is free or holds it, else the
    /// first numbered one that is (A-05).
    fn form_font(&mut self, font: &FieldFont) -> Result<Vec<u8>> {
        let Some((base, stem)) = font.standard() else {
            bail!("a field's text can be set in Helvetica, Times or Courier");
        };
        let (name, f) = (std::iter::once(stem.to_string()).chain(numbered(stem)))
            .find_map(|n| Some((n.clone(), self.standard_under(n.as_bytes(), base, true)?)))
            .expect("a name is free");
        let (id, add) = self.font_object(name.as_bytes(), f);
        if add {
            self.add_dr_font(name.as_bytes(), id)?;
        }
        Ok(name.into_bytes())
    }

    /// A choice's options (`/Opt`): each its text alone when its value is the same, else
    /// Give the signature field node `id` the lock `lock` (#429), as Acrobat writes it: an
    /// object of its own, as PDF asks; `None` takes it away.
    fn put_lock(&mut self, id: ObjectId, lock: Option<&FieldLock>) -> Result<()> {
        match lock {
            None => _ = self.doc.get_dictionary_mut(id)?.remove(b"Lock"),
            Some(l) => {
                let mut d = l.entries();
                d.set("Type", "SigFieldLock");
                let l = self.doc.add_object(d);
                self.doc.get_dictionary_mut(id)?.set("Lock", l);
            }
        }
        Ok(())
    }

    /// [value, text].
    fn put_options(&mut self, id: ObjectId, options: &[(String, String)]) -> Result<()> {
        let opt: Vec<Object> = (options.iter())
            .map(|(e, t)| match e == t {
                true => text(e),
                false => vec![text(e), text(t)].into(),
            })
            .collect();
        self.doc.get_dictionary_mut(id)?.set("Opt", opt);
        Ok(())
    }

    /// Write the default value `value` of the field `field` (`node`), as its widget `widget`
    /// shows it: a ticked checkbox's is that widget's state.
    fn put_default(
        &mut self,
        field: &Field,
        node: &Node,
        widget: ObjectId,
        value: &FieldValue,
    ) -> Result<()> {
        let value = check_value(field, value.clone())?;
        let dv = match (&field.kind, &value) {
            (FieldKind::Text { .. }, FieldValue::Text(t)) => (!t.is_empty()).then(|| text(t)),
            (FieldKind::Check, FieldValue::Check(on)) => {
                let state = self.on_state(widget).unwrap_or_else(|| "Yes".into());
                on.then(|| name(&state))
            }
            (FieldKind::Radio, FieldValue::Choice(c)) => c.first().and_then(|e| {
                let states = node.widgets.iter().filter_map(|&w| self.on_state(w));
                let state = (states.into_iter()).find(|s| button_export(s, &node.opt) == *e)?;
                Some(name(&state))
            }),
            (FieldKind::Choice { .. }, FieldValue::Choice(c)) => match c.as_slice() {
                [] => None,
                [one] => Some(text(one)),
                many => Some(many.iter().map(|v| text(v)).collect::<Vec<_>>().into()),
            },
            _ => None,
        };
        let d = self.doc.get_dictionary_mut(node.id)?;
        match dv {
            Some(v) => d.set("DV", v),
            None => _ = d.remove(b"DV"),
        }
        Ok(())
    }

    /// Give the button widget `widget` of the field `node` the value `new`: its state renamed
    /// in its drawings and wherever the field's value or default is that state; for a field
    /// whose values are listed apart (`/Opt`, its states their numbers), the entry in the list.
    fn rename_state(&mut self, widget: ObjectId, node: &Node, new: &str) -> Result<()> {
        let Some(old) = self.on_state(widget) else {
            // Never drawn: drawing it names its state.
            let n = dictionary! { new => Object::Null, "Off" => Object::Null };
            self.doc
                .get_dictionary_mut(widget)?
                .set("AP", dictionary! { "N" => n });
            return Ok(());
        };
        if let Some(i) = old.parse::<usize>().ok().filter(|&i| i < node.opt.len()) {
            let mut opt: Vec<Object> = node.opt.iter().map(|(e, _)| text(e)).collect();
            opt[i] = text(new);
            self.doc.get_dictionary_mut(node.id)?.set("Opt", opt);
            return Ok(());
        }
        self.rename_widget_state(widget, &old, new)?;
        let d = self.doc.get_dictionary_mut(node.id)?;
        for key in [&b"V"[..], b"DV"] {
            if d.get(key).and_then(Object::as_name).ok() == Some(old.as_bytes()) {
                d.set(key.to_vec(), name(new));
            }
        }
        Ok(())
    }

    /// The button widget `widget`'s state `old` named `new` in its drawings (normal and
    /// down), and as its state when it is that.
    pub(crate) fn rename_widget_state(
        &mut self,
        widget: ObjectId,
        old: &str,
        new: &str,
    ) -> Result<()> {
        let renamed = |d: &Dictionary| -> Dictionary {
            let mut out = Dictionary::new();
            for (k, v) in d.iter() {
                let k = match k == old.as_bytes() {
                    true => new.as_bytes(),
                    false => k.as_slice(),
                };
                out.set(k.to_vec(), v.clone());
            }
            out
        };
        let mut ap = (self.doc.get_dictionary(widget)?.get(b"AP").ok())
            .and_then(|o| self.dict_of(o))
            .cloned()
            .unwrap_or_default();
        for key in [&b"N"[..], b"D"] {
            let states = ap.get(key).ok().and_then(|o| self.dict_of(o)).map(renamed);
            if let Some(s) = states {
                ap.set(key.to_vec(), s);
            }
        }
        let w = self.doc.get_dictionary_mut(widget)?;
        w.set("AP", ap);
        if w.get(b"AS").and_then(Object::as_name).ok() == Some(old.as_bytes()) {
            w.set("AS", name(new));
        }
        Ok(())
    }

    /// Rename the field `field` (`node`), whose widget `widget` is changed, to `new`; a radio
    /// button moves to the group named `new` ([`Pdf::regroup`]).
    fn rename(&mut self, widget: ObjectId, field: &Field, node: &Node, new: &str) -> Result<()> {
        if field.kind == FieldKind::Radio {
            return self.regroup(widget, field, node, new);
        }
        // "Name" to "Name.Part" leaves the field's place first, so a new "Name" holds it.
        self.check_free(new, Some(node.id))?;
        self.place(node.id, &field.name, new)
    }

    /// Refuses `new` as a field's name, the field `except` aside: taken by another field,
    /// holding other fields below it, or below another field.
    fn check_free(&self, new: &str, except: Option<ObjectId>) -> Result<()> {
        for (f, n) in self.whole_form()? {
            if Some(n.id) == except {
                continue;
            }
            let other = &f.name;
            if *other == new {
                bail!("a field is already named \"{new}\"");
            }
            if other.starts_with(&format!("{new}.")) {
                bail!("\"{new}\" holds other fields, such as \"{other}\"");
            }
            if new.starts_with(&format!("{other}.")) {
                bail!("\"{other}\" is a field, so no field can go below it");
            }
        }
        Ok(())
    }

    /// Give the field node `id`, named `old`, the name `new`: its own part (`/T`), and when
    /// the names before it differ, a place below the field `new` names before it, made for
    /// it when there is none; a field it leaves holding nothing goes. What names it in the
    /// form follows (#434).
    fn place(&mut self, id: ObjectId, old: &str, new: &str) -> Result<()> {
        if !self.doc.get_dictionary(id)?.has(b"T") {
            bail!("this field's name is the field's above it, so it can't be renamed alone");
        }
        let above = |n: &str| n.rsplit_once('.').map(|(a, _)| a.to_string());
        if above(old) != above(new) {
            self.keep_inherited(id)?;
            self.detach(id)?;
            let holder = match above(new) {
                Some(path) => Some(self.path_node(&path)?),
                None => None,
            };
            self.attach(id, holder)?;
        }
        let last = new.rsplit('.').next().unwrap_or(new);
        self.doc.get_dictionary_mut(id)?.set("T", text(last));
        self.follow_rename(old, new)
    }

    /// What the field node `id` inherits, kept on it before it moves to another parent, and
    /// its flags and alignment however it had them, so the new parent's don't reach it.
    fn keep_inherited(&mut self, id: ObjectId) -> Result<()> {
        let mut kept = Vec::new();
        for key in INHERITED {
            let v = self.inherited(id, key).or(match key {
                b"Ff" | b"Q" => Some(Object::Integer(0)),
                _ => None,
            });
            kept.extend(v.map(|v| (key, v)));
        }
        let d = self.doc.get_dictionary_mut(id)?;
        for (key, v) in kept {
            d.set(key.to_vec(), v);
        }
        Ok(())
    }

    /// The field node named `path`, made with the nodes above it that are missing.
    pub(crate) fn path_node(&mut self, path: &str) -> Result<ObjectId> {
        let mut holder = None;
        for part in path.split('.') {
            let found = (self.list_of(holder)?.iter())
                .filter_map(|o| o.as_reference().ok())
                .find(|&k| {
                    (self.doc.get_dictionary(k).ok())
                        .and_then(|d| d.get(b"T").ok())
                        .and_then(|t| self.text_value(t))
                        .is_some_and(|t| t == part)
                });
            let id = match found {
                Some(id) => id,
                None => {
                    let id = (self.doc).add_object(dictionary! {
                        "T" => text(part), "Kids" => Vec::<Object>::new(),
                    });
                    self.attach(id, holder)?;
                    id
                }
            };
            holder = Some(id);
        }
        holder.ok_or_else(|| anyhow!("no field is named \"{path}\""))
    }

    /// Move the radio button widget `widget` of the group `field` (`node`) to the group named
    /// `group`: one there is, with its choice or, when a button there has it, the first free
    /// one; else a new group made like the one it leaves, or the group renamed when it is
    /// its only button. It goes off; its old group's value goes with it when it was on.
    fn regroup(&mut self, widget: ObjectId, field: &Field, node: &Node, group: &str) -> Result<()> {
        let target = (self.whole_form()?.into_iter()).find(|(f, _)| f.name == group);
        let on = self
            .on_state(widget)
            .is_some_and(|s| self.button_on(node, &s));
        let to = match target {
            Some((f, n)) if f.kind == FieldKind::Radio => {
                self.check_changeable(&f, &n, false)?;
                if n.widgets.contains(&n.id) {
                    bail!("\"{group}\" is a radio button of its own, which can't take others");
                }
                let export = self.on_state(widget).map(|s| button_export(&s, &node.opt));
                let taken = (n.widgets.iter())
                    .filter_map(|&w| self.on_state(w))
                    .any(|s| {
                        Some(button_export(&s, &n.opt)) == export || Some(&s) == export.as_ref()
                    });
                if taken || export.is_none() {
                    let free = self.free_choice(&n);
                    self.rename_state(widget, node, &free)?;
                }
                n.id
            }
            Some(_) => bail!("\"{group}\" isn't a radio group"),
            None if node.widgets == [widget] && node.id != widget => {
                self.check_free(group, Some(node.id))?;
                return self.place(node.id, &field.name, group);
            }
            None => {
                self.check_free(group, None)?;
                let mut g = dictionary! {
                    "FT" => "Btn", "V" => "Off", "Kids" => Vec::<Object>::new(),
                    "Ff" => self.inherited(node.id, b"Ff").unwrap_or(Object::Integer(RADIO)),
                };
                if let Some(da) = self.inherited(node.id, b"DA") {
                    g.set("DA", da);
                }
                let last = group.rsplit('.').next().unwrap_or(group);
                g.set("T", text(last));
                let g = self.doc.add_object(g);
                let holder = match group.rsplit_once('.') {
                    Some((path, _)) => Some(self.path_node(path)?),
                    None => None,
                };
                self.attach(g, holder)?;
                g
            }
        };
        if on {
            self.doc.get_dictionary_mut(node.id)?.set("V", "Off");
        }
        if node.id == widget {
            // A button that was a field of its own becomes a widget of the group.
            let d = self.doc.get_dictionary_mut(widget)?;
            for key in FIELD_KEYS {
                d.remove(key);
            }
        }
        self.detach(widget)?;
        self.attach(widget, Some(to))?;
        self.doc.get_dictionary_mut(widget)?.set("AS", "Off");
        Ok(())
    }

    /// The list of fields a node is in: its `/Parent`'s kids, or the form's top-level fields
    /// (`None`).
    pub(crate) fn holder_of(&self, id: ObjectId) -> Option<ObjectId> {
        let p = self.doc.get_dictionary(id).ok()?.get(b"Parent").ok()?;
        let p = p.as_reference().ok()?;
        self.doc.get_dictionary(p).is_ok().then_some(p)
    }

    /// The fields `holder` lists: its `/Kids`, or the form's `/Fields` (`None`). Refused when
    /// the list is damaged.
    pub(crate) fn list_of(&self, holder: Option<ObjectId>) -> Result<Vec<Object>> {
        let (d, key) = match holder {
            Some(h) => (self.doc.get_dictionary(h)?, &b"Kids"[..]),
            None => match self.acro_form() {
                Some(form) => (form, &b"Fields"[..]),
                None => return Ok(Vec::new()),
            },
        };
        let Ok(o) = d.get(key) else {
            return Ok(Vec::new());
        };
        match self.doc.dereference(o).map(|(_, o)| o) {
            Ok(Object::Array(a)) => Ok(a.clone()),
            _ => bail!("the document's form list is damaged"),
        }
    }

    /// Write `list` as the fields `holder` lists ([`Pdf::list_of`]), in the array object the
    /// list is in when it is one, so nodes sharing it keep sharing it.
    pub(crate) fn set_list(&mut self, holder: Option<ObjectId>, list: Vec<Object>) -> Result<()> {
        let (id, key) = match holder {
            Some(h) => (h, &b"Kids"[..]),
            None => (self.acro_form_id()?, &b"Fields"[..]),
        };
        let at = self.doc.get_dictionary(id)?.get(key).ok().cloned();
        match at {
            Some(Object::Reference(r))
                if self.doc.get_object(r).is_ok_and(|o| o.as_array().is_ok()) =>
            {
                *self.doc.get_object_mut(r)? = Object::Array(list);
            }
            _ => self.doc.get_dictionary_mut(id)?.set(key.to_vec(), list),
        }
        Ok(())
    }

    /// Put the node `id` at the end of the fields `holder` lists, as its kid or (`None`) a
    /// top-level field of the form, made when there is none.
    pub(crate) fn attach(&mut self, id: ObjectId, holder: Option<ObjectId>) -> Result<()> {
        let mut list = self.list_of(holder)?;
        list.push(id.into());
        self.set_list(holder, list)?;
        let d = self.doc.get_dictionary_mut(id)?;
        match holder {
            Some(h) => d.set("Parent", h),
            None => _ = d.remove(b"Parent"),
        }
        Ok(())
    }

    /// Take the node `id` out of the list it is in; a field above it left holding nothing
    /// goes too, and so on up.
    fn detach(&mut self, id: ObjectId) -> Result<()> {
        let mut at = id;
        loop {
            let holder = self.holder_of(at);
            let mut list = self.list_of(holder)?;
            let n = list.len();
            list.retain(|o| o.as_reference().ok() != Some(at));
            self.set_list(holder, list.clone())?;
            match holder {
                Some(h) if list.is_empty() && n > 0 => at = h,
                _ => break,
            }
        }
        self.doc.get_dictionary_mut(id)?.remove(b"Parent");
        Ok(())
    }

    /// The widget annotations page `page` lists, in its order, each once.
    fn page_widgets(&self, page: ObjectId) -> Vec<ObjectId> {
        let mut seen = HashSet::new();
        (self.annots_array(page).unwrap_or_default().iter())
            .filter_map(|o| o.as_reference().ok())
            .filter(|&id| {
                (self.doc.get_dictionary(id).ok())
                    .and_then(|d| d.get(b"Subtype").ok())
                    .and_then(|o| self.name_value(o))
                    == Some(b"Widget")
            })
            .filter(|&id| seen.insert(id))
            .collect()
    }

    /// `widgets` of page `page` in rows or columns ([`Pdf::tab_order_by`]).
    fn arranged(&self, page: ObjectId, widgets: Vec<ObjectId>, by: TabOrder) -> Vec<ObjectId> {
        let Some(to_vis) = mx::inv(self.vis_down(page).0) else {
            return widgets;
        };
        let (mut placed, mut rest) = (Vec::new(), Vec::new());
        for id in widgets {
            let rect = (self.doc.get_dictionary(id).ok())
                .and_then(|d| d.get(b"Rect").ok())
                .and_then(|o| self.rect(o));
            match rect {
                Some(r) => placed.push((id, mx::transform_rect(to_vis, r))),
                None => rest.push(id),
            }
        }
        let mut out = in_order(placed, by);
        out.extend(rest);
        out
    }

    /// `widgets` in the order the document's structure names them (its object references,
    /// depth first), those it doesn't name after them in their order.
    fn structure_order(&self, widgets: Vec<ObjectId>) -> Vec<ObjectId> {
        let on_page: HashSet<ObjectId> = widgets.iter().copied().collect();
        let root = (self.doc.catalog().ok())
            .and_then(|c| c.get(b"StructTreeRoot").ok())
            .and_then(|o| self.dict_of(o));
        let mut stack: Vec<&Object> = root.and_then(|r| r.get(b"K").ok()).into_iter().collect();
        let (mut found, mut placed, mut visited) = (Vec::new(), HashSet::new(), HashSet::new());
        let mut steps = 0;
        while let Some(o) = stack.pop() {
            steps += 1;
            if steps > STRUCTURE_STEPS {
                break;
            }
            let o = match o {
                Object::Reference(id) if !visited.insert(*id) => continue,
                Object::Reference(id) => match self.doc.get_object(*id) {
                    Ok(o) => o,
                    Err(_) => continue,
                },
                o => o,
            };
            match o {
                Object::Array(a) => stack.extend(a.iter().rev()),
                Object::Dictionary(d) => match d.get(b"Obj").and_then(Object::as_reference) {
                    Ok(obj) => {
                        if on_page.contains(&obj) && placed.insert(obj) {
                            found.push(obj);
                        }
                    }
                    Err(_) => stack.extend(d.get(b"K").ok()),
                },
                _ => {}
            }
        }
        found.extend(widgets.into_iter().filter(|w| !placed.contains(w)));
        found
    }
}
