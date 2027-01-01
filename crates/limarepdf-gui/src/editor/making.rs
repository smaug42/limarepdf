//! Making form fields on the page (#231). A field tool puts a field down in a box dragged, or
//! of the usual size at a click, and stays on. With it and with the arrow every field is
//! outlined, on screen only, and the selected one framed: moved and resized through the
//! arrow's drag (snapping as objects do), nudged, deleted, locked or unlocked, each an undo
//! step; its properties in the inspector, its name ready to type over when it is new. While
//! the Form fields view is open the fields are outlined and numbered in their pages' tab
//! order. Core makes each change (`form_make.rs`); filling stays `fields.rs`'.

use super::{
    color_button, handle_cursor, handle_hit, handle_pos, norm, settled, shifted, union, Action,
    Drag, Dragged, Draw, Editor, Mode, Selection, Tool,
};
use crate::dialogs;
use crate::fields::{self, FormUi};
use crate::icon;
use crate::inspector::{facts, note};
use crate::spin::Spin;
use crate::theme;
use eframe::egui::{self, CursorIcon, Pos2, Rect, Stroke, StrokeKind, Vec2};
use limarepdf_core::{
    formula_fields, is_time, notation_name, Align, BorderStyle, ButtonAction, ButtonMark,
    ButtonStep, CalcKind, CalcSetting, FieldFont, FieldKind, FieldLock, FieldProperties,
    FieldScripts, FieldValue, Format, KindProperties, LockAction, NewField, NumberFormat, Pdf,
    ResetFields, Setting, ShowHide, Shown, Special, TextScripts, Validate, DATE_CHOICES,
    TIME_CHOICES,
};

/// The size (points across and down) of the field a click puts down, as Acrobat's: a line
/// of text, a box to tick, a list showing three options, a button's label, a signature's
/// room.
pub fn usual_size(kind: NewField) -> (f32, f32) {
    match kind {
        NewField::Text | NewField::Dropdown => (144.0, 22.0),
        NewField::Checkbox | NewField::Radio => (14.0, 14.0),
        NewField::List => (144.0, 66.0),
        NewField::Button => (72.0, 24.0),
        NewField::Signature => (180.0, 44.0),
    }
}

/// A form field's widget and the page it is on.
pub(super) type FieldKey = (usize, (u32, u16));

/// A form field's widget and its box (displayed-page points).
pub type FieldBox = ((u32, u16), [f32; 4]);

/// The selected form field as last read.
pub(super) struct FieldSel {
    pub key: FieldKey,
    pub name: String,
    pub kind: FieldKind,
    /// The widget's box (displayed-page points).
    pub bbox: [f32; 4],
    pub locked: bool,
    /// Why it can't be moved, changed or deleted now (locked, or holding a digital
    /// signature), as core says.
    pub fixed: Option<String>,
    /// Its properties, as core reads them; `None` when they can't be.
    pub props: Option<FieldProperties>,
    /// The pages of its copies, its own among them, one for each (#402,
    /// [`Pdf::form_field_copies`]): one alone when it has none.
    pub copies: Vec<usize>,
}

/// The selected field's properties as typed and chosen in the inspector, and those they are
/// kept over: the field's when read, or those last kept.
pub(super) struct FieldInsp {
    pub key: FieldKey,
    pub props: FieldProperties,
    pub was: FieldProperties,
}

/// What several form fields selected share (#402, Q2 B), as the inspector shows and changes
/// them for all at once: each `None` where they differ ("Mixed"). The look is that of those
/// with one to change (not buttons showing a picture); the font of those holding text, the
/// alignment of text fields and lists, the mark of checkboxes and radio buttons; the
/// border's and the background's colour that of those having one. Check spelling is that of
/// the text fields and drop-downs, Scroll long text that of the text fields (#427).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shared {
    pub required: Option<bool>,
    pub read_only: Option<bool>,
    pub locked: Option<bool>,
    pub shown: Option<Shown>,
    pub spelling: Option<bool>,
    pub scrolls: Option<bool>,
    pub font: Option<FieldFont>,
    pub align: Option<Align>,
    pub mark: Option<ButtonMark>,
    pub size: Option<f32>,
    pub text_color: Option<[f32; 3]>,
    pub border: Option<bool>,
    pub border_color: Option<[f32; 3]>,
    pub border_width: Option<f32>,
    pub border_style: Option<BorderStyle>,
    pub fill: Option<bool>,
    pub fill_color: Option<[f32; 3]>,
}

/// The one value `values` all have, if they have one.
fn same<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

/// Which parts of the look fields of kind `k` have to change: any (not a button showing a
/// picture), a font, an alignment, a mark. A button's label is always centred.
fn look_parts(k: &KindProperties) -> (bool, bool, bool, bool) {
    use KindProperties as K;
    match k {
        K::Button { picture: true, .. } => (false, false, false, false),
        K::Checkbox { .. } | K::Radio { .. } => (true, false, false, true),
        K::Signature { .. } | K::Button { .. } => (true, true, false, false),
        K::Text { .. } | K::Dropdown { .. } | K::List { .. } => (true, true, true, false),
    }
}

/// `to` set to `v` when there is one.
fn put<T>(to: &mut T, v: Option<T>) {
    if let Some(v) = v {
        *to = v;
    }
}

/// Whether fields of kind `k` are spell-checked and whether they scroll long text, where
/// their kind has those (#427): text fields both, drop-downs the first.
fn kind_options(k: &KindProperties) -> (Option<bool>, Option<bool>) {
    match *k {
        KindProperties::Text {
            spelling, scrolls, ..
        } => (Some(spelling), Some(scrolls)),
        KindProperties::Dropdown { spelling, .. } => (Some(spelling), None),
        _ => (None, None),
    }
}

impl Shared {
    /// What the fields of properties `props` share.
    pub fn of(props: &[&FieldProperties]) -> Self {
        let all = || props.iter().copied();
        let has = |part: fn((bool, bool, bool, bool)) -> bool| {
            move |p: &&FieldProperties| part(look_parts(&p.kind))
        };
        let looks = || all().filter(has(|l| l.0)).map(|p| &p.look);
        let marks = all().filter_map(|p| match p.kind {
            KindProperties::Checkbox { mark, .. } | KindProperties::Radio { mark, .. } => {
                Some(mark)
            }
            _ => None,
        });
        let options = || all().map(|p| kind_options(&p.kind));
        Shared {
            required: same(all().map(|p| p.required)),
            read_only: same(all().map(|p| p.read_only)),
            locked: same(all().map(|p| p.locked)),
            shown: same(all().map(|p| p.shown)),
            spelling: same(options().filter_map(|o| o.0)),
            scrolls: same(options().filter_map(|o| o.1)),
            font: same(all().filter(has(|l| l.1)).map(|p| p.look.font.clone())),
            align: same(all().filter(has(|l| l.2)).map(|p| p.look.align)),
            mark: same(marks),
            size: same(looks().map(|l| l.size)),
            text_color: same(looks().map(|l| l.text_color)),
            border: same(looks().map(|l| l.border_color.is_some())),
            border_color: same(looks().filter_map(|l| l.border_color)),
            border_width: same(looks().map(|l| l.border_width)),
            border_style: same(looks().map(|l| l.border_style)),
            fill: same(looks().map(|l| l.fill_color.is_some())),
            fill_color: same(looks().filter_map(|l| l.fill_color)),
        }
    }

    /// What `self` sets that `was` didn't: each property changed, as it now is.
    fn changed_from(&self, was: &Shared) -> Shared {
        fn new<T: PartialEq + Clone>(now: &Option<T>, was: &Option<T>) -> Option<T> {
            now.clone().filter(|_| now != was)
        }
        Shared {
            required: new(&self.required, &was.required),
            read_only: new(&self.read_only, &was.read_only),
            locked: new(&self.locked, &was.locked),
            shown: new(&self.shown, &was.shown),
            spelling: new(&self.spelling, &was.spelling),
            scrolls: new(&self.scrolls, &was.scrolls),
            font: new(&self.font, &was.font),
            align: new(&self.align, &was.align),
            mark: new(&self.mark, &was.mark),
            size: new(&self.size, &was.size),
            text_color: new(&self.text_color, &was.text_color),
            border: new(&self.border, &was.border),
            border_color: new(&self.border_color, &was.border_color),
            border_width: new(&self.border_width, &was.border_width),
            border_style: new(&self.border_style, &was.border_style),
            fill: new(&self.fill, &was.fill),
            fill_color: new(&self.fill_color, &was.fill_color),
        }
    }

    /// The properties `p` given what `self` sets, each where its kind has it.
    pub fn apply(&self, p: &mut FieldProperties) {
        put(&mut p.required, self.required);
        put(&mut p.read_only, self.read_only);
        put(&mut p.locked, self.locked);
        put(&mut p.shown, self.shown);
        match &mut p.kind {
            KindProperties::Text {
                spelling, scrolls, ..
            } => {
                put(spelling, self.spelling);
                put(scrolls, self.scrolls);
            }
            KindProperties::Dropdown { spelling, .. } => put(spelling, self.spelling),
            _ => {}
        }
        let (look, font, align, marked) = look_parts(&p.kind);
        if !look {
            return;
        }
        let l = &mut p.look;
        if font {
            put(&mut l.font, self.font.clone());
        }
        if align {
            put(&mut l.align, self.align);
        }
        put(&mut l.size, self.size);
        put(&mut l.text_color, self.text_color);
        // A border or background put on as the inspector puts one on a field.
        match self.border {
            Some(false) => l.border_color = None,
            Some(true) if l.border_color.is_none() => {
                l.border_color = Some([0.0; 3]);
                if l.border_width == 0.0 {
                    l.border_width = 1.0;
                }
            }
            _ => {}
        }
        if let (Some(c), Some(was)) = (self.border_color, l.border_color.as_mut()) {
            *was = c;
        }
        put(&mut l.border_width, self.border_width);
        put(&mut l.border_style, self.border_style);
        match self.fill {
            Some(false) => l.fill_color = None,
            Some(true) if l.fill_color.is_none() => l.fill_color = Some([0.9, 0.95, 1.0]),
            _ => {}
        }
        if let (Some(c), Some(was)) = (self.fill_color, l.fill_color.as_mut()) {
            *was = c;
        }
        if let (true, KindProperties::Checkbox { mark, .. } | KindProperties::Radio { mark, .. }) =
            (marked, &mut p.kind)
        {
            put(mark, self.mark);
        }
    }
}

/// Several fields' shared properties as chosen in the inspector, and those they are kept
/// over: as read, or as last kept.
pub(super) struct FieldsInsp {
    pub keys: Vec<FieldKey>,
    pub now: Shared,
    pub was: Shared,
}

/// The look a new field of a kind is given (Use this look for new fields, #231): the field's
/// look, and a checkbox's or radio button's mark. A font that isn't one of the standard
/// three is left as a new field has it.
#[derive(Clone, Debug, PartialEq)]
pub struct NewLook {
    pub look: limarepdf_core::FieldLook,
    pub mark: Option<ButtonMark>,
}

/// The kind of new field a field of properties `kind` is; `None` for a button showing a
/// picture, whose look isn't one a new button is given.
pub fn new_kind(kind: &KindProperties) -> Option<NewField> {
    match kind {
        KindProperties::Text { .. } => Some(NewField::Text),
        KindProperties::Checkbox { .. } => Some(NewField::Checkbox),
        KindProperties::Radio { .. } => Some(NewField::Radio),
        KindProperties::Dropdown { .. } => Some(NewField::Dropdown),
        KindProperties::List { .. } => Some(NewField::List),
        KindProperties::Signature { .. } => Some(NewField::Signature),
        KindProperties::Button { picture: true, .. } => None,
        KindProperties::Button { .. } => Some(NewField::Button),
    }
}

/// The look `props` show, as a new field of their kind is given it.
pub fn look_of(props: &FieldProperties) -> NewLook {
    let mark = match props.kind {
        KindProperties::Checkbox { mark, .. } | KindProperties::Radio { mark, .. } => Some(mark),
        _ => None,
    };
    NewLook {
        look: props.look.clone(),
        mark,
    }
}

/// `props` with the look `new` given: its font only when it is one of the standard three and
/// the field sets text, its mark only for a checkbox or radio button.
pub fn with_look(props: &FieldProperties, new: &NewLook) -> FieldProperties {
    let mut out = props.clone();
    let font = out.look.font.clone();
    out.look = new.look.clone();
    let buttons = matches!(
        out.kind,
        KindProperties::Checkbox { .. } | KindProperties::Radio { .. }
    );
    if buttons || matches!(new.look.font, FieldFont::Other(_)) {
        out.look.font = font;
    }
    if let (KindProperties::Checkbox { mark, .. } | KindProperties::Radio { mark, .. }, Some(m)) =
        (&mut out.kind, new.mark)
    {
        *mark = m;
    }
    out
}

/// Where a field is shown, as the inspector's Shown list names it.
fn shown_name(s: Shown) -> &'static str {
    match s {
        Shown::Everywhere => "On screen and paper",
        Shown::ScreenOnly => "On screen only",
        Shown::PaperOnly => "On paper only",
        Shown::Hidden => "Hidden",
    }
}

fn mark_name(m: ButtonMark) -> &'static str {
    match m {
        ButtonMark::Check => "Check",
        ButtonMark::Circle => "Circle",
        ButtonMark::Cross => "Cross",
        ButtonMark::Diamond => "Diamond",
        ButtonMark::Square => "Square",
        ButtonMark::Star => "Star",
    }
}

fn style_name(s: BorderStyle) -> &'static str {
    match s {
        BorderStyle::Solid => "Solid",
        BorderStyle::Dashed => "Dashed",
        BorderStyle::Beveled => "Bevelled",
        BorderStyle::Inset => "Inset",
        BorderStyle::Underline => "Underline",
    }
}

fn align_name(a: Align) -> &'static str {
    match a {
        Align::Centre => "Centred",
        Align::Right => "Right",
        _ => "Left",
    }
}

fn font_name(f: &FieldFont) -> &str {
    match f {
        FieldFont::Helvetica => "Helvetica",
        FieldFont::Times => "Times",
        FieldFont::Courier => "Courier",
        FieldFont::Other(name) => name,
    }
}

/// A list called `name` showing `value` and offering `items`, each by `label`.
fn pick<T: PartialEq + Clone>(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut T,
    items: &[T],
    label: impl Fn(&T) -> String,
) {
    // The rest of its row, its text cut short to fit.
    let r = egui::ComboBox::from_id_salt(name)
        .width(ui.available_width())
        .truncate()
        .selected_text(label(value))
        .show_ui(ui, |ui| {
            for item in items {
                let text = label(item);
                ui.selectable_value(value, item.clone(), text);
            }
        });
    dialogs::set_name(&r.response, name);
}

/// [`pick`] for several fields' `value`, "Mixed" when they differ (`None`) until an item is
/// chosen.
fn pick_mixed<T: PartialEq + Clone>(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut Option<T>,
    items: &[T],
    label: impl Fn(&T) -> String,
) {
    let shown = value.as_ref().map_or_else(|| "Mixed".to_string(), &label);
    let r = egui::ComboBox::from_id_salt(name)
        .width(ui.available_width())
        .truncate()
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for item in items {
                let on = value.as_ref() == Some(item);
                if ui.selectable_label(on, label(item)).clicked() {
                    *value = Some(item.clone());
                }
            }
        });
    dialogs::set_name(&r.response, name);
}

/// A tick for several fields' `value`, half ticked when they differ (`None`): a click ticks
/// it for all, or takes it off when all have it.
fn tick_mixed(ui: &mut egui::Ui, on: bool, value: &mut Option<bool>, label: &str, tip: &str) {
    let mut v = value.unwrap_or(false);
    let tick = egui::Checkbox::new(&mut v, label).indeterminate(value.is_none());
    if ui.add_enabled(on, tick).on_hover_text(tip).changed() {
        *value = Some(v);
    }
}

/// A colour button for several fields' colour `c`, black and said "Mixed" when they differ
/// (`None`) until one is picked.
fn color_mixed(ui: &mut egui::Ui, c: &mut Option<[f32; 3]>, name: &str) {
    match c {
        Some(c) => _ = color_button(ui, c, name),
        None => {
            let mut picked = [0.0; 3];
            if color_button(ui, &mut picked, name).changed() {
                *c = Some(picked);
            }
            ui.weak("Mixed");
        }
    }
}

/// A row with `label` before a one-line text box named `label`, as wide as the panel.
/// Returns whether the box let go of the keyboard this frame.
fn text_row(ui: &mut egui::Ui, label: &str, text: &mut String) -> bool {
    ui.label(label);
    let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
    dialogs::set_name(&r, label);
    r.lost_focus()
}

/// The first "Option N" no option of `options` is called or valued.
fn new_option(options: &[(String, String)]) -> String {
    (1..)
        .map(|n| format!("Option {n}"))
        .find(|o| !(options.iter()).any(|(v, t)| v == o || t == o))
        .unwrap_or_default()
}

/// A drop-down list's or list box's options, two rows each: its text, then its value with up,
/// down and Delete; Add option after them. A value that was its text follows the text as it
/// is typed. Returns whether a box let go of the keyboard this frame.
fn options_ui(ui: &mut egui::Ui, options: &mut Vec<(String, String)>) -> bool {
    ui.label("Options");
    let mut left = false;
    let (mut up, mut down, mut delete) = (None, None, None);
    let n = options.len();
    for (i, (value, text)) in options.iter_mut().enumerate() {
        let k = i + 1;
        if i > 0 {
            ui.add_space(4.0);
        }
        let follows = value == text;
        let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
        dialogs::set_name(&r, &format!("Option {k} text"));
        left |= r.lost_focus();
        if follows {
            value.clone_from(text);
        }
        ui.horizontal(|ui| {
            // The buttons close together on little padding, so the value has most of the
            // row: what they leave, a point short so rounding never widens the panel.
            const TIGHT: f32 = 2.0;
            let gap = ui.spacing().item_spacing.x;
            ui.spacing_mut().button_padding = Vec2::splat(3.0);
            let glyphs = [icon::ARROW_UP, icon::ARROW_DOWN, icon::TRASH];
            let buttons: f32 = glyphs.map(|g| theme::icon_button_width(ui, g)).iter().sum();
            let room = ui.available_width() - buttons - gap - 2.0 * TIGHT - 1.0;
            let value_box = egui::TextEdit::singleline(value)
                .hint_text("Value")
                .desired_width(room);
            let r = ui.add(value_box);
            dialogs::set_name(&r, &format!("Option {k} value"));
            r.clone().on_hover_text("What choosing it gives the field");
            left |= r.lost_focus();
            ui.spacing_mut().item_spacing.x = TIGHT;
            let b = |ui: &mut egui::Ui, on, glyph, what: String| {
                ui.add_enabled_ui(on, |ui| theme::icon_button(ui, glyph, &what).clicked())
                    .inner
            };
            if b(ui, i > 0, icon::ARROW_UP, format!("Move option {k} up")) {
                up = Some(i);
            }
            let last = i + 1 == n;
            if b(ui, !last, icon::ARROW_DOWN, format!("Move option {k} down")) {
                down = Some(i);
            }
            if b(ui, true, icon::TRASH, format!("Delete option {k}")) {
                delete = Some(i);
            }
        });
    }
    if let Some(i) = up {
        options.swap(i - 1, i);
    }
    if let Some(i) = down {
        options.swap(i, i + 1);
    }
    if let Some(i) = delete {
        options.remove(i);
    }
    if theme::glyph_button(ui, icon::PLUS, "Add option").clicked() {
        let o = new_option(options);
        options.push((o.clone(), o));
    }
    left
}

/// Where the pointer is on a page this frame and what it did there (page points): over it,
/// a drag begun (where it was pressed), a click (one let go where it was pressed, after a
/// hold, too); Shift held, and Alt, which moves and resizes freely, without snapping.
#[derive(Clone, Copy)]
pub(super) struct Pointer {
    pub hover: Option<Pos2>,
    pub begins: Option<Pos2>,
    pub click: Option<Pos2>,
    pub shift: bool,
    pub alt: bool,
}

impl Pointer {
    /// Shift and Alt held, for a move or resize ([`Editor::drag_to`]).
    pub fn keys(&self) -> (bool, bool) {
        (self.shift, self.alt)
    }
}

/// What [`Editor::fields_ui`] took of the pointer, for the tool to leave alone, and what the
/// field under it says on hover.
#[derive(Default)]
pub(super) struct Took {
    pub hover: bool,
    pub press: bool,
    pub click: bool,
    pub tip: Option<String>,
}

impl Editor {
    /// Whether every form field is outlined: a form is being made, with a field tool or the
    /// arrow, or the Form fields view is open (#231).
    pub fn outlining(&self) -> bool {
        matches!(self.tool, Tool::Select | Tool::Field(_)) || self.numbering
    }

    /// Read the selected form fields again if the selection or the document changed since;
    /// let go of those gone (Undo took them away).
    pub fn sync_field(&mut self, pdf: &Pdf) {
        // What was typed for a field no longer selected alone is kept, as leaving its box
        // keeps it: a click on the page can select something else before the box sees it
        // left.
        if (self.field_insp.as_ref()).is_some_and(|i| Some(i.key) != self.selection.field()) {
            let change = self.take_props_change();
            self.actions.extend(change);
            self.field_insp = None;
        }
        let Some((page, ids)) = (self.selection.fields()).map(|(p, ids)| (p, ids.to_vec())) else {
            self.field_sel.clear();
            return;
        };
        let keys: Vec<FieldKey> = ids.iter().map(|&id| (page, id)).collect();
        if (self.field_sel.iter().map(|f| f.key)).eq(keys.iter().copied()) {
            return;
        }
        self.form.load(pdf);
        // Those read already are as they were: the document hasn't changed since.
        let mut read = std::mem::take(&mut self.field_sel);
        let mut now = Vec::new();
        for key in keys {
            match read.iter().position(|f| f.key == key) {
                Some(i) => now.push(read.swap_remove(i)),
                None => now.extend(self.read_field(pdf, key)),
            }
        }
        if now.len() < ids.len() {
            self.selection
                .let_go_fields(|id| !now.iter().any(|f| f.key.1 == id));
        }
        let alone = self.selection.field();
        if self.field_fresh.is_some_and(|f| alone != Some(f)) {
            self.field_fresh = None;
        }
        self.field_sel = now;
    }

    /// Form field `key` as it is now, if it is still on its page.
    fn read_field(&self, pdf: &Pdf, key: FieldKey) -> Option<FieldSel> {
        let (f, w) = (self.form.widget(key.1)).filter(|(_, w)| w.page == key.0)?;
        let props = pdf.field_properties(key.1).ok();
        Some(FieldSel {
            key,
            name: f.name.clone(),
            kind: f.kind.clone(),
            bbox: w.bbox,
            locked: props.as_ref().is_some_and(|p| p.locked),
            fixed: pdf.field_changeable(key.1).err().map(|e| e.to_string()),
            props,
            copies: pdf.form_field_copies(key.1).unwrap_or_default(),
        })
    }

    /// The selected form fields as last read, when they are those selected now.
    fn selected_read(&self) -> Option<&[FieldSel]> {
        let (page, ids) = self.selection.fields()?;
        let keys = ids.iter().map(|&id| (page, id));
        let same = (self.field_sel.iter().map(|f| f.key)).eq(keys);
        same.then_some(&self.field_sel[..])
    }

    /// The form field selected alone, as last read.
    fn lone_field(&self) -> Option<&FieldSel> {
        match self.selected_read()? {
            [f] => Some(f),
            _ => None,
        }
    }

    /// The selected field's kind and look, for Use this look for new fields; `None` for a
    /// button showing a picture and for several fields.
    pub fn field_look(&self) -> Option<(NewField, NewLook)> {
        let props = self.lone_field()?.props.as_ref()?;
        Some((new_kind(&props.kind)?, look_of(props)))
    }

    /// The look new fields of `kind` are given, if one was chosen.
    pub fn new_field_look(&self, kind: NewField) -> Option<&NewLook> {
        (self.new_looks.iter()).find_map(|(k, l)| (*k == kind).then_some(l))
    }

    /// The selected form fields as last read: whether any is locked, and whether every one
    /// can be moved, changed or deleted now.
    pub fn field_state(&self) -> Option<(bool, bool)> {
        let read = self.selected_read()?;
        let locked = read.iter().any(|f| f.locked);
        Some((locked, read.iter().all(|f| f.fixed.is_none())))
    }

    /// The selected form fields' page, and each one's widget and box, if every one can be
    /// moved, changed or deleted now: none locked nor signed.
    pub(super) fn changeable_fields(&self) -> Option<(usize, Vec<FieldBox>)> {
        let read = self.selected_read()?;
        let page = read.first()?.key.0;
        let all = read.iter().all(|f| f.fixed.is_none());
        all.then(|| (page, read.iter().map(|f| (f.key.1, f.bbox)).collect()))
    }

    /// A field was made with its tool: it is selected, its name ready to type over.
    pub fn made_field(&mut self, page: usize, id: (u32, u16)) {
        self.selection = Selection::one_field(page, id);
        self.field_sel.clear();
        self.field_fresh = Some((page, id));
    }

    /// Fields were pasted or duplicated on `page` (#402): they are selected, the last framed
    /// with handles, as the fields copied were.
    pub fn pasted_fields(&mut self, page: usize, ids: &[(u32, u16)]) {
        self.selection = Selection::Fields {
            page,
            ids: ids.to_vec(),
        };
        self.field_sel.clear();
    }

    /// The form fields on `page` wholly inside `rect` (page points), as a rectangle selects
    /// them (#402): in reading order, the one nearest its top left last, to be framed with
    /// handles.
    pub(super) fn fields_inside(&self, page: usize, rect: [f32; 4]) -> Vec<(u32, u16)> {
        let mut found: Vec<FieldBox> = (self.form.fields().iter())
            .flat_map(|f| &f.widgets)
            .filter(|w| w.page == page && super::inside(w.bbox, rect))
            .map(|w| (w.id, w.bbox))
            .collect();
        found.sort_by(|a, b| (a.1[1].total_cmp(&b.1[1])).then(a.1[0].total_cmp(&b.1[0])));
        let corner = |b: [f32; 4]| (b[0] - rect[0]) + (b[1] - rect[1]);
        let nearest = (found.iter().enumerate())
            .min_by(|a, b| corner(a.1 .1).total_cmp(&corner(b.1 .1)))
            .map(|(i, _)| i);
        if let Some(i) = nearest {
            let lead = found.remove(i);
            found.push(lead);
        }
        found.into_iter().map(|f| f.0).collect()
    }

    /// The properties typed and chosen in the inspector, when they aren't those they are
    /// kept over.
    pub(super) fn typed_props(&self) -> Option<&FieldInsp> {
        self.field_insp.as_ref().filter(|i| i.props != i.was)
    }

    /// The selected field's properties in the inspector, to change as the inspector does.
    #[cfg(test)]
    pub fn typed_field(&mut self) -> Option<&mut FieldProperties> {
        self.field_insp.as_mut().map(|i| &mut i.props)
    }

    /// The change that gives the field the properties typed and chosen for it, once: taken,
    /// they are no longer waiting to be kept. A field that can't change has its controls
    /// greyed, so nothing is typed for it.
    pub(super) fn take_props_change(&mut self) -> Option<Action> {
        let i = self.field_insp.as_mut().filter(|i| i.props != i.was)?;
        i.was = i.props.clone();
        let (page, id) = i.key;
        Some(Action::SetFieldProps(page, id, Box::new(i.props.clone())))
    }

    /// The change that gives the several fields selected what was chosen for them all
    /// (#402), once: what changed, each field keeping the rest.
    pub(super) fn take_fields_change(&mut self) -> Option<Action> {
        let i = self.fields_insp.as_mut().filter(|i| i.now != i.was)?;
        let change = i.now.changed_from(&i.was);
        i.was = i.now.clone();
        let page = i.keys.first()?.0;
        let ids = i.keys.iter().map(|k| k.1).collect();
        Some(Action::SetFieldsShared(page, ids, Box::new(change)))
    }

    /// What several fields selected share, as chosen in the inspector.
    #[cfg(test)]
    pub fn shared_fields(&self) -> Option<&Shared> {
        self.fields_insp.as_ref().map(|i| &i.now)
    }

    /// The properties set for field `id` on `page` were refused (a name taken, say): the
    /// inspector shows the field as it is again.
    pub fn props_refused(&mut self, page: usize, id: (u32, u16)) {
        self.field_insp.take_if(|i| i.key == (page, id));
    }

    /// The field whose typed properties wait to be kept, and those they are kept over: what
    /// [`Self::put_back`] restores should the change not be made.
    pub(super) fn props_kept_over(&self) -> Option<(FieldKey, Box<FieldProperties>)> {
        self.typed_props().map(|i| (i.key, Box::new(i.was.clone())))
    }

    /// The properties taken by [`Self::take_props_change`] wait to be kept again, their
    /// change not made.
    pub(super) fn props_put_back(&mut self, key: FieldKey, was: FieldProperties) {
        if let Some(i) = self.field_insp.as_mut().filter(|i| i.key == key) {
            i.was = was;
        }
    }

    /// The field widget at `p` (page points) on `page`, and its box: the smallest holding it,
    /// so a field inside another can be picked.
    pub(super) fn field_at(
        &mut self,
        pdf: &Pdf,
        page: usize,
        p: Pos2,
    ) -> Option<((u32, u16), [f32; 4])> {
        let inside = |b: [f32; 4]| (b[0]..=b[2]).contains(&p.x) && (b[1]..=b[3]).contains(&p.y);
        let area = |b: [f32; 4]| (b[2] - b[0]) * (b[3] - b[1]);
        (self.form.on_page(pdf, page).into_iter())
            .filter(|&(_, b, _)| inside(b))
            .min_by(|a, b| area(a.1).total_cmp(&area(b.1)))
            .map(|(id, b, _)| (id, b))
    }

    /// Which handle `p` is on of the form field framed with them on `page`: the lead one
    /// selected, if it can change.
    pub(super) fn field_handle(&self, page: usize, p: Pos2, htol: f32) -> Option<usize> {
        let lead = self.selection.lead_field().filter(|l| l.0 == page)?;
        let sel = self.selected_on(page);
        let (_, b, _) = sel.into_iter().find(|s| s.0 == lead.1 && s.2)?;
        handle_hit((b, 0.0), p, htol)
    }

    /// The selected form fields on `page`: each one's widget, its box as it is or being
    /// dragged, and whether it can change (not locked nor signed).
    fn selected_on(&self, page: usize) -> Vec<((u32, u16), [f32; 4], bool)> {
        let d = self.drag.as_ref().filter(|d| d.page == page);
        let (dx, dy) = d.map_or((0.0, 0.0), |d| (d.cur[0] - d.orig[0], d.cur[1] - d.orig[1]));
        // The fields it moves or resizes.
        let moving: &[FieldBox] = match d.map(|d| &d.what) {
            Some(Dragged::Fields(fields)) => fields,
            _ => &[],
        };
        (self.field_sel.iter())
            .filter(|f| f.key.0 == page)
            .map(|f| {
                let id = f.key.1;
                let b = match d.filter(|_| moving.iter().any(|g| g.0 == id)) {
                    Some(d) if matches!(d.mode, Mode::Handle(_)) => d.cur,
                    Some(_) => shifted(f.bbox, dx, dy),
                    None => f.bbox,
                };
                (id, b, f.fixed.is_none())
            })
            .collect()
    }

    /// The form fields on `page` while a form is made (#231), `k` a point's size on screen:
    /// a press on the handle of the one framed with handles resizes it alone; a press on one
    /// selected moves them all, unless one is locked or signed; a press on another selects it
    /// and moves it, as the arrow moves objects. A click on one selects it alone, with Shift
    /// adds it to those selected or takes it out (#402). With Shift, a press on a field not
    /// selected is left to the arrow, for a rectangle. Under a comment, the arrow takes the
    /// comment. Returns what it took; [`Self::draw_fields`] draws them.
    pub(super) fn fields_ui(
        &mut self,
        ui: &egui::Ui,
        pdf: &Pdf,
        page: usize,
        k: f32,
        at: Pointer,
    ) -> Took {
        self.sync_field(pdf);
        let mut took = Took::default();
        let htol = 6.0 / k;
        let sel = self.selected_on(page);
        let all_change = !sel.is_empty() && sel.iter().all(|s| s.2);
        // The one framed with handles, if it can change.
        let lead = self.selection.lead_field().filter(|l| l.0 == page);
        let lead_box = (sel.iter())
            .find(|s| lead.is_some_and(|l| l.1 == s.0) && s.2)
            .map(|s| (s.0, s.1));
        let handle = |ed: &Self, p: Pos2| ed.field_handle(page, p, htol);
        let under = |ed: &mut Self, p: Pos2| {
            let comment = ed.tool == Tool::Select && ed.annot_at(pdf, page, p).is_some();
            if comment {
                return None;
            }
            ed.field_at(pdf, page, p)
        };
        if let Some(p) = at.hover.filter(|_| !self.dragging()) {
            if let Some(h) = handle(self, p) {
                ui.ctx().set_cursor_icon(handle_cursor(h, 0.0));
                took.hover = true;
            } else if let Some((id, _)) = under(self, p) {
                let held = sel.iter().any(|s| s.0 == id);
                if !held || all_change {
                    ui.ctx().set_cursor_icon(CursorIcon::Grab);
                }
                took.tip = (self.form.widget(id))
                    .map(|(f, _)| format!("{}\n{}", f.name, fields::kind_name(&f.kind)));
                took.hover = true;
            }
        }
        let drag = |fields: Vec<FieldBox>, mode: Mode, start: Pos2| {
            let b = fields.iter().map(|f| f.1).reduce(union)?;
            let what = Dragged::Fields(fields);
            Some(Drag::new(page, what, mode, start, b, 0.0))
        };
        if let Some(p) = at.begins {
            if let (Some(h), Some(lead)) = (handle(self, p), lead_box) {
                self.drag = drag(vec![lead], Mode::Handle(h), p);
                took.press = true;
            } else if let Some((id, b)) = under(self, p) {
                if self.selection.holds_field(page, id) {
                    // Any of those selected moves them all, unless one of them can't move.
                    if all_change {
                        let all = sel.iter().map(|s| (s.0, s.1)).collect();
                        self.drag = drag(all, Mode::Move, p);
                    }
                    took.press = true;
                } else if !at.shift {
                    self.selection = Selection::one_field(page, id);
                    if pdf.field_changeable(id).is_ok() {
                        self.drag = drag(vec![(id, b)], Mode::Move, p);
                    }
                    took.press = true;
                } else if self.tool != Tool::Select {
                    // A field tool puts nothing down over a field.
                    took.press = true;
                }
            }
        }
        if let Some(p) = at.click {
            if handle(self, p).is_some() {
                took.click = true;
            } else if let Some((id, _)) = under(self, p) {
                match at.shift {
                    true => self.selection.toggle_field(page, id),
                    false => self.selection = Selection::one_field(page, id),
                }
                took.click = true;
            }
        }
        took
    }

    /// The form fields on `page` while a form is made, `r` the page on screen and `k` a
    /// point's size there: every field outlined, dashed when it isn't shown on screen; those
    /// selected, as they are or being dragged, framed, the last selected with its handles,
    /// and any that can't change with a lock; while the Form fields view is open, each
    /// numbered at its top left in its page's tab order. On screen only: nothing is saved.
    pub(super) fn draw_fields(
        &mut self,
        ui: &egui::Ui,
        pdf: &Pdf,
        page: usize,
        (r, k): (Rect, f32),
    ) {
        self.sync_field(pdf);
        let widgets = self.form.on_page(pdf, page);
        let numbers: Vec<Option<usize>> = match self.numbering {
            true => (widgets.iter().map(|w| self.form.number(pdf, w.0))).collect(),
            false => Vec::new(),
        };
        let sel = self.selected_on(page);
        let lead = (self.selection.lead_field()).and_then(|l| (l.0 == page).then_some(l.1));
        let screen = |b: [f32; 4]| {
            let at = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
            Rect::from_min_max(at(b[0], b[1]), at(b[2], b[3]))
        };
        let painter = ui.painter();
        let accent = ui.visuals().selection.stroke.color;
        let line = Stroke::new(1.0, accent.gamma_multiply(0.8));
        for &(id, b, shown) in &widgets {
            if sel.iter().any(|s| s.0 == id) {
                continue;
            }
            let s = screen(b);
            if shown {
                painter.rect_stroke(s, 0.0, line, StrokeKind::Outside);
            } else {
                let corners = [
                    s.left_top(),
                    s.right_top(),
                    s.right_bottom(),
                    s.left_bottom(),
                    s.left_top(),
                ];
                painter.extend(egui::Shape::dashed_line(&corners, line, 4.0, 3.0));
            }
        }
        for &(id, b, changes) in &sel {
            let s = screen(b);
            painter.rect_stroke(s, 0.0, Stroke::new(2.0, accent), StrokeKind::Outside);
            if changes && Some(id) == lead {
                let fill = ui.visuals().extreme_bg_color;
                for h in 0..8 {
                    let (x, y) = handle_pos(b, h);
                    let dot =
                        Rect::from_center_size(screen([x, y, x, y]).center(), Vec2::splat(7.0));
                    painter.rect_filled(dot, 1.0, fill);
                    painter.rect_stroke(dot, 1.0, Stroke::new(1.0, accent), StrokeKind::Inside);
                }
            } else if !changes {
                painter.text(
                    s.right_top() + Vec2::new(3.0, -3.0),
                    egui::Align2::LEFT_BOTTOM,
                    icon::LOCK,
                    egui::FontId::new(13.0, theme::icons()),
                    accent,
                );
            }
        }
        // As Acrobat's Show tab numbers: white on the accent, over the field's corner.
        for (&(_, b, _), n) in widgets.iter().zip(numbers) {
            let Some(n) = n else { continue };
            let corner = screen(b).left_top();
            let font = egui::FontId::proportional(11.0);
            let text = n.to_string();
            let galley = painter.layout_no_wrap(text, font, egui::Color32::WHITE);
            let size = galley.size() + Vec2::new(6.0, 2.0);
            let tag = Rect::from_min_size(corner, Vec2::new(size.x.max(size.y), size.y));
            painter.rect_filled(tag, 3.0, accent);
            let at = tag.center() - galley.size() / 2.0;
            painter.galley(at, galley, egui::Color32::WHITE);
        }
    }

    /// The field tool for `kind` on `page` (#231), `r` the page on screen and `k` a point's
    /// size there: the fields as [`Self::fields_ui`] has them; elsewhere a drag draws a new
    /// field's box and a click puts one of the usual size down, its top left corner at the
    /// click, kept on the page. A radio button put down while one is selected joins its group
    /// (#231's Q3). Returns the tooltip for the field under the pointer.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn field_tool(
        &mut self,
        ui: &egui::Ui,
        pdf: &Pdf,
        page: usize,
        resp: &egui::Response,
        (r, k): (Rect, f32),
        kind: NewField,
        at: Pointer,
    ) -> Option<String> {
        let took = self.fields_ui(ui, pdf, page, k, at);
        let to_pt = |p: Pos2| Pos2::new((p.x - r.min.x) / k, (p.y - r.min.y) / k);
        let size = (r.width() / k, r.height() / k);
        if at.hover.is_some() && !took.hover && !self.dragging() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if let Some(p) = at.begins.filter(|_| !took.press) {
            self.draw = Some(Draw {
                page,
                start: p,
                cur: p,
            });
        }
        if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
            match self.draw.as_mut().filter(|d| d.page == page) {
                Some(d) => d.cur = to_pt(pos),
                None => self.drag_to(ui.ctx(), page, to_pt(pos), at.keys(), size),
            }
        }
        if resp.drag_stopped() {
            self.drag_done(page);
            if let Some(d) = self.draw.take_if(|d| d.page == page) {
                let n = norm([d.start.x, d.start.y, d.cur.x, d.cur.y]);
                if n[2] - n[0] > 2.0 && n[3] - n[1] > 2.0 {
                    self.put_field(page, kind, n);
                }
            }
        }
        if let Some(p) = at.click.filter(|_| !took.click) {
            let (w, h) = usual_size(kind);
            let x = p.x.min(size.0 - w).max(0.0);
            let y = p.y.min(size.1 - h).max(0.0);
            self.put_field(page, kind, [x, y, x + w, y + h]);
        }
        if let Some(d) = self.draw.as_ref().filter(|d| d.page == page) {
            let n = norm([d.start.x, d.start.y, d.cur.x, d.cur.y]);
            let at = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
            let s = Rect::from_min_max(at(n[0], n[1]), at(n[2], n[3]));
            let accent = ui.visuals().selection.stroke.color;
            ui.painter()
                .rect_stroke(s, 0.0, Stroke::new(1.5, accent), StrokeKind::Inside);
        }
        took.tip
    }

    /// Queue a new field of `kind` in box `rect` on `page`, what was typed for the selected
    /// field kept first: a radio button joins the group of the radio button selected, if one
    /// is, by its name as typed.
    fn put_field(&mut self, page: usize, kind: NewField, rect: [f32; 4]) {
        let typed = self.typed_props().map(|i| i.props.name.clone());
        let group = (self.lone_field())
            .filter(|f| kind == NewField::Radio && f.kind == FieldKind::Radio)
            .map(|f| typed.unwrap_or_else(|| f.name.clone()));
        let change = self.take_props_change();
        self.actions.extend(change);
        self.actions.push(Action::NewField(page, kind, rect, group));
    }

    /// The selected form field in the inspector, headed Form field (#231): its name (to type
    /// over when it is new), description, Required, Read only and Locked, where it is shown,
    /// its default, its look, and what its kind has of its own; then its kind and page, why it
    /// can't change when it can't, and Delete. Each change is kept as it is finished, one undo
    /// step: what is typed on Enter, on leaving its box or before a command, a tick, a list's
    /// choice or a colour once nothing is held or open. A locked field's are greyed but Locked;
    /// a signed one's all. Esc in the name lets the field go.
    pub(super) fn field_inspector(&mut self, ui: &mut egui::Ui) {
        if self.selection.field().is_none() {
            self.fields_inspector(ui);
            return;
        }
        let Some(f) = self.lone_field() else {
            ui.weak("Nothing selected.");
            return;
        };
        let (key, fixed, read) = (f.key, f.fixed.clone(), f.props.clone());
        let page = (self.annot_page.clone()).unwrap_or_else(|| (key.0 + 1).to_string());
        let mut rows = vec![
            ("Kind", fields::kind_name(&f.kind).to_string()),
            ("Page", page),
        ];
        let copied = f.copies.len() > 1;
        if copied {
            rows.push(("Copies", copies_text(&f.copies)));
        }
        let editable = fixed.is_none();
        let Some(read) = read else {
            // Its properties couldn't be read: what it is, and Delete.
            facts(ui, "field-made", &rows);
            if let Some(why) = &fixed {
                note(ui, why);
            }
            self.delete_field_button(ui, key, editable);
            return;
        };
        if self.field_insp.as_ref().is_none_or(|i| i.key != key) {
            let was = read.clone();
            self.field_insp = Some(FieldInsp {
                key,
                props: read.clone(),
                was,
            });
        }
        let name_id = self.scope.with(("field-name", key.1));
        let fresh = self.field_fresh == Some(key);
        let Some(insp) = self.field_insp.as_mut() else {
            return;
        };
        let p = &mut insp.props;
        let doc = FormCtx {
            form: &self.form,
            pages: self.page_count,
            page: key.0,
        };
        // Locked, it can still be unlocked; signed, nothing changes.
        let unlocks = editable || read.locked;
        let (mut left, mut esc) = (false, false);
        ui.add_enabled_ui(editable, |ui| {
            ui.label("Name");
            let mut out = egui::TextEdit::singleline(&mut p.name)
                .id(name_id)
                .desired_width(f32::INFINITY)
                .show(ui);
            let r = out.response.response.clone();
            dialogs::set_name(&r, "Name");
            if matches!(p.kind, KindProperties::Radio { .. }) {
                r.clone()
                    .on_hover_text("Its group's name: radio buttons of one name are one group");
            }
            // New, its name is selected with the keyboard in it, so typing replaces it.
            // (Focus asked for in an earlier frame never shows as gained: all is selected
            // as it's asked.)
            if fresh && editable {
                r.request_focus();
                let all = egui::text::CCursorRange::select_all(&out.galley);
                out.state.cursor.set_char_range(Some(all));
                out.state.store(ui.ctx(), name_id);
                self.field_fresh = None;
            }
            if r.lost_focus() {
                left = true;
                esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            }
            left |= text_row(ui, "Description", &mut p.description);
        });
        ui.horizontal_wrapped(|ui| {
            let tick = |ui: &mut egui::Ui, on: bool, value: &mut bool, label: &str, tip: &str| {
                ui.add_enabled(on, egui::Checkbox::new(value, label))
                    .on_hover_text(tip);
            };
            let (must, cant) = ("It must be filled in", "It can't be filled in");
            tick(ui, editable, &mut p.required, "Required", must);
            tick(ui, editable, &mut p.read_only, "Read only", cant);
            let lock_tip = "It can't be moved, changed or deleted until it is unlocked";
            tick(ui, unlocks, &mut p.locked, "Locked", lock_tip);
        });
        ui.add_enabled_ui(editable, |ui| {
            // Above its list, which takes the panel's width: "On screen and paper" fits.
            ui.label("Shown");
            let all = [
                Shown::Everywhere,
                Shown::ScreenOnly,
                Shown::PaperOnly,
                Shown::Hidden,
            ];
            pick(ui, "Shown", &mut p.shown, &all, |s| shown_name(*s).into());
            left |= default_ui(ui, p);
            ui.separator();
            look_ui(ui, p);
            left |= own_ui(ui, p, &doc);
        });
        // A web address added to a button's actions is kept once it is typed (on leaving
        // its box), not before: an empty one would be refused. So a calculation waits for
        // its fields or a formula LimarePDF reads, and a check for its range (#232).
        let typing = address_wanted(p) || scripts_problem(p, &doc).is_some();
        ui.separator();
        facts(ui, "field-made", &rows);
        if copied {
            let one = "One field on each page: what is filled in one shows in all.";
            note(ui, one);
            let separate = ui.add_enabled_ui(editable, |ui| {
                theme::glyph_button(ui, icon::COPY_SIMPLE, "Make this one separate")
                    .on_hover_text("Make this copy a field of its own, filled in on its own")
                    .clicked()
            });
            if separate.inner {
                self.actions.push(Action::SeparateField(key.0, key.1));
            }
        }
        if let Some(why) = &fixed {
            note(ui, why);
        }
        if (settled(ui.ctx()) && !typing) || left {
            let change = self.take_props_change();
            self.actions.extend(change);
        }
        if esc {
            self.selection.clear_field();
        }
        self.delete_field_button(ui, key, editable);
    }

    /// Delete, for the selected field `key`; greyed when it can't change.
    fn delete_field_button(&mut self, ui: &mut egui::Ui, key: FieldKey, editable: bool) {
        let delete = ui.add_enabled_ui(editable, |ui| {
            theme::glyph_button(ui, icon::TRASH, "Delete").clicked()
        });
        if delete.inner {
            self.actions.push(Action::DeleteFields(key.0, vec![key.1]));
        }
    }

    /// Several form fields selected (#402), headed "3 form fields": what they share (Q2 B),
    /// Required, Read only, Locked, Shown and the look, "Mixed" where they differ, each
    /// change made to all in one step once nothing is held or open; how many of each kind,
    /// their page, why any of them can't change, and Delete. One locked: all greyed but
    /// Locked; one signed: all greyed.
    fn fields_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(read) = self.selected_read() else {
            ui.weak("Nothing selected.");
            return;
        };
        let page = read[0].key.0;
        let page = (self.annot_page.clone()).unwrap_or_else(|| (page + 1).to_string());
        let rows = [("Fields", kinds_count(read)), ("Page", page)];
        let fixed: Vec<String> = read.iter().filter_map(|f| f.fixed.clone()).collect();
        let unlocks = read.iter().all(|f| f.fixed.is_none() || f.locked);
        let keys: Vec<FieldKey> = read.iter().map(|f| f.key).collect();
        let props: Option<Vec<&FieldProperties>> = read.iter().map(|f| f.props.as_ref()).collect();
        let shared = props.map(|props| {
            let parts = props
                .iter()
                .map(|p| look_parts(&p.kind))
                .fold((false, false, false, false), |a, l| {
                    (a.0 || l.0, a.1 || l.1, a.2 || l.2, a.3 || l.3)
                });
            let kinds: Vec<_> = props.iter().map(|p| kind_options(&p.kind)).collect();
            let spells = kinds.iter().any(|k| k.0.is_some());
            let scrolls = kinds.iter().any(|k| k.1.is_some());
            (Shared::of(&props), parts, (spells, scrolls))
        });
        if let Some((read, parts, (spells, scrolls))) = shared {
            if self.fields_insp.as_ref().is_none_or(|i| i.keys != keys) {
                let was = read.clone();
                self.fields_insp = Some(FieldsInsp {
                    keys,
                    now: read,
                    was,
                });
            }
            let editable = fixed.is_empty();
            if let Some(insp) = self.fields_insp.as_mut() {
                let s = &mut insp.now;
                ui.horizontal_wrapped(|ui| {
                    let (must, cant) = ("They must be filled in", "They can't be filled in");
                    tick_mixed(ui, editable, &mut s.required, "Required", must);
                    tick_mixed(ui, editable, &mut s.read_only, "Read only", cant);
                    let lock = "They can't be moved, changed or deleted until they are unlocked";
                    tick_mixed(ui, unlocks, &mut s.locked, "Locked", lock);
                });
                // Those of the text fields and drop-downs among them (#427).
                if spells || scrolls {
                    ui.horizontal_wrapped(|ui| {
                        if spells {
                            let tip = "Words spelt wrongly are marked as they are typed";
                            tick_mixed(ui, editable, &mut s.spelling, "Check spelling", tip);
                        }
                        if scrolls {
                            let tip = "More can be typed than they show";
                            tick_mixed(ui, editable, &mut s.scrolls, "Scroll long text", tip);
                        }
                    });
                }
                ui.add_enabled_ui(editable, |ui| {
                    ui.label("Shown");
                    let all = [
                        Shown::Everywhere,
                        Shown::ScreenOnly,
                        Shown::PaperOnly,
                        Shown::Hidden,
                    ];
                    pick_mixed(ui, "Shown", &mut s.shown, &all, |s| shown_name(*s).into());
                    ui.separator();
                    shared_look_ui(ui, s, parts);
                });
            }
            if settled(ui.ctx()) {
                let change = self.take_fields_change();
                self.actions.extend(change);
            }
            ui.separator();
        }
        facts(ui, "fields-made", &rows);
        for why in &fixed {
            note(ui, why);
        }
        let delete = ui.add_enabled_ui(fixed.is_empty(), |ui| {
            theme::glyph_button(ui, icon::TRASH, "Delete").clicked()
        });
        if delete.inner {
            self.delete_selected();
        }
    }
}

/// A field's copies (#402) as the inspector says them, from their pages (zero-based, in
/// order): "3, on pages 1, 2 and 5"; "2, on page 4" when on one.
fn copies_text(pages: &[usize]) -> String {
    let mut on: Vec<String> = pages.iter().map(|p| (p + 1).to_string()).collect();
    on.dedup();
    let list = match on.split_last() {
        Some((last, [])) => format!("page {last}"),
        Some((last, rest)) => format!("pages {} and {last}", rest.join(", ")),
        None => String::new(),
    };
    format!("{}, on {list}", pages.len())
}

/// How many fields of each kind `read` holds, in the order first met: "2 text fields, 1
/// checkbox".
fn kinds_count(read: &[FieldSel]) -> String {
    let names = |k: &FieldKind| match k {
        FieldKind::Text { .. } => ("text field", "text fields"),
        FieldKind::Check => ("checkbox", "checkboxes"),
        FieldKind::Radio => ("radio button", "radio buttons"),
        FieldKind::Choice { combo: true, .. } => ("drop-down list", "drop-down lists"),
        FieldKind::Choice { .. } => ("list box", "list boxes"),
        FieldKind::Button => ("push button", "push buttons"),
        FieldKind::Signature => ("signature field", "signature fields"),
    };
    let mut counts: Vec<((&str, &str), usize)> = Vec::new();
    for f in read {
        let n = names(&f.kind);
        match counts.iter_mut().find(|c| c.0 == n) {
            Some(c) => c.1 += 1,
            None => counts.push((n, 1)),
        }
    }
    (counts.iter())
        .map(|&((one, many), n)| format!("{n} {}", if n == 1 { one } else { many }))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A field's default, as its kind has one: a text field's text, whether a checkbox is ticked
/// or a radio button chosen, a list's option. Returns whether a box let go of the keyboard.
fn default_ui(ui: &mut egui::Ui, p: &mut FieldProperties) -> bool {
    let mut left = false;
    match &p.kind {
        KindProperties::Text { .. } => {
            if let FieldValue::Text(t) = &mut p.default {
                left = text_row(ui, "Default value", t);
            }
        }
        KindProperties::Checkbox { .. } => {
            let mut on = p.default == FieldValue::Check(true);
            if ui.checkbox(&mut on, "Ticked by default").changed() {
                p.default = FieldValue::Check(on);
            }
        }
        KindProperties::Radio { choice, .. } => {
            let mine = vec![choice.clone()];
            let mut on = p.default == FieldValue::Choice(mine.clone());
            if ui.checkbox(&mut on, "Chosen by default").changed() {
                p.default = FieldValue::Choice(if on { mine } else { Vec::new() });
            }
        }
        KindProperties::Dropdown { options, .. } | KindProperties::List { options, .. } => {
            let chosen = match &p.default {
                FieldValue::Choice(c) => c.clone(),
                _ => Vec::new(),
            };
            let text_of = |v: &String| {
                (options.iter())
                    .find(|(e, _)| e == v)
                    .map_or_else(|| v.clone(), |(_, t)| t.clone())
            };
            let shown = match chosen.as_slice() {
                [] => "None".to_string(),
                [v] => text_of(v),
                _ => "Several".to_string(),
            };
            let mut new = None;
            // Above its list, which takes the panel's width, as an option's text can be long.
            ui.label("Default");
            let r = egui::ComboBox::from_id_salt("Default")
                .width(ui.available_width())
                .truncate()
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(chosen.is_empty(), "None").clicked() {
                        new = Some(Vec::new());
                    }
                    for (e, t) in options {
                        let on = chosen.len() == 1 && chosen[0] == *e;
                        if ui.selectable_label(on, t).clicked() {
                            new = Some(vec![e.clone()]);
                        }
                    }
                });
            dialogs::set_name(&r.response, "Default");
            if let Some(c) = new {
                p.default = FieldValue::Choice(c);
            }
        }
        KindProperties::Signature { .. } | KindProperties::Button { .. } => {}
    }
    left
}

/// A field's look: a checkbox's or radio button's mark, or the font text is set in; the
/// size, or Auto to fit; the text's colour (a button's label's); the border, its colour,
/// width and style; the background; the alignment of text. A button showing a picture keeps
/// its look.
fn look_ui(ui: &mut egui::Ui, p: &mut FieldProperties) {
    ui.label(egui::RichText::new("Look").strong());
    let buttons = matches!(
        p.kind,
        KindProperties::Checkbox { .. } | KindProperties::Radio { .. }
    );
    let push = matches!(p.kind, KindProperties::Button { .. });
    match &mut p.kind {
        KindProperties::Button { picture: true, .. } => {
            ui.weak("A button showing a picture keeps its look and label.");
            return;
        }
        KindProperties::Checkbox { mark, .. } | KindProperties::Radio { mark, .. } => {
            ui.horizontal(|ui| {
                ui.label("Mark");
                let all = [
                    ButtonMark::Check,
                    ButtonMark::Circle,
                    ButtonMark::Cross,
                    ButtonMark::Diamond,
                    ButtonMark::Square,
                    ButtonMark::Star,
                ];
                pick(ui, "Mark", mark, &all, |m| mark_name(*m).into());
            });
        }
        _ => {
            ui.horizontal(|ui| {
                ui.label("Font");
                let mut all = vec![FieldFont::Helvetica, FieldFont::Times, FieldFont::Courier];
                // Another the field names is shown by its name, and kept unless changed.
                if let FieldFont::Other(_) = &p.look.font {
                    all.push(p.look.font.clone());
                }
                pick(ui, "Font", &mut p.look.font, &all, |f| font_name(f).into());
            });
        }
    }
    let l = &mut p.look;
    ui.horizontal(|ui| {
        ui.label("Size");
        let mut auto = l.size == 0.0;
        if ui.checkbox(&mut auto, "Auto").changed() {
            l.size = if auto { 0.0 } else { 12.0 };
        }
        if !auto {
            // The rest of the row: room for 1000.00 pt would widen the panel.
            let spin = Spin::new(&mut l.size, 1.0..=1000.0)
                .step(1.0)
                .suffix(" pt")
                .name("Text size")
                .width(ui.available_width().min(96.0));
            ui.add(spin);
        }
    });
    ui.horizontal(|ui| {
        let name = match (buttons, push) {
            (true, _) => "Mark colour",
            (_, true) => "Label colour",
            _ => "Text colour",
        };
        ui.label(name);
        color_button(ui, &mut l.text_color, name);
    });
    ui.horizontal(|ui| {
        let mut on = l.border_color.is_some();
        if ui.checkbox(&mut on, "Border").changed() {
            l.border_color = on.then_some([0.0; 3]);
            if on && l.border_width == 0.0 {
                l.border_width = 1.0;
            }
        }
        if let Some(c) = l.border_color.as_mut() {
            color_button(ui, c, "Border colour");
        }
    });
    if l.border_color.is_some() {
        ui.horizontal(|ui| {
            ui.label("Border width");
            let spin = Spin::new(&mut l.border_width, 0.0..=12.0)
                .step(1.0)
                .suffix(" pt")
                .name("Border width")
                .width(ui.available_width().min(96.0));
            ui.add(spin);
        });
        ui.horizontal(|ui| {
            ui.label("Border style");
            let all = [
                BorderStyle::Solid,
                BorderStyle::Dashed,
                BorderStyle::Beveled,
                BorderStyle::Inset,
                BorderStyle::Underline,
            ];
            pick(ui, "Border style", &mut l.border_style, &all, |s| {
                style_name(*s).into()
            });
        });
    }
    ui.horizontal(|ui| {
        let mut on = l.fill_color.is_some();
        if ui.checkbox(&mut on, "Background").changed() {
            l.fill_color = on.then_some([0.9, 0.95, 1.0]);
        }
        if let Some(c) = l.fill_color.as_mut() {
            color_button(ui, c, "Background colour");
        }
    });
    let text = matches!(
        p.kind,
        KindProperties::Text { .. } | KindProperties::Dropdown { .. } | KindProperties::List { .. }
    );
    if text {
        ui.horizontal(|ui| {
            ui.label("Alignment");
            let all = [Align::Left, Align::Centre, Align::Right];
            pick(ui, "Alignment", &mut p.look.align, &all, |a| {
                align_name(*a).into()
            });
        });
    }
}

/// The look several fields share (#402), as [`look_ui`] shows one field's, "Mixed" where
/// they differ: each part shown when some of them have it (`parts`, as [`look_parts`] gives
/// them: any look, a font, an alignment, a mark).
fn shared_look_ui(ui: &mut egui::Ui, s: &mut Shared, parts: (bool, bool, bool, bool)) {
    ui.label(egui::RichText::new("Look").strong());
    let (look, font, align, marked) = parts;
    if !look {
        ui.weak("Buttons showing a picture keep their look.");
        return;
    }
    if marked {
        ui.horizontal(|ui| {
            ui.label("Mark");
            let all = [
                ButtonMark::Check,
                ButtonMark::Circle,
                ButtonMark::Cross,
                ButtonMark::Diamond,
                ButtonMark::Square,
                ButtonMark::Star,
            ];
            pick_mixed(ui, "Mark", &mut s.mark, &all, |m| mark_name(*m).into());
        });
    }
    if font {
        ui.horizontal(|ui| {
            ui.label("Font");
            let mut all = vec![FieldFont::Helvetica, FieldFont::Times, FieldFont::Courier];
            if let Some(f @ FieldFont::Other(_)) = &s.font {
                all.push(f.clone());
            }
            pick_mixed(ui, "Font", &mut s.font, &all, |f| font_name(f).into());
        });
    }
    ui.horizontal(|ui| {
        ui.label("Size");
        let mut auto = s.size == Some(0.0);
        let tick = egui::Checkbox::new(&mut auto, "Auto").indeterminate(s.size.is_none());
        if ui.add(tick).changed() {
            s.size = Some(if auto { 0.0 } else { 12.0 });
        }
        match s.size.as_mut() {
            Some(size) if *size != 0.0 => {
                let spin = Spin::new(size, 1.0..=1000.0)
                    .step(1.0)
                    .suffix(" pt")
                    .name("Text size")
                    .width(ui.available_width().min(96.0));
                ui.add(spin);
            }
            Some(_) => {}
            None => _ = ui.weak("Mixed"),
        }
    });
    ui.horizontal(|ui| {
        let name = match (marked, font) {
            (true, false) => "Mark colour",
            _ => "Text colour",
        };
        ui.label(name);
        color_mixed(ui, &mut s.text_color, name);
    });
    ui.horizontal(|ui| {
        tick_mixed(ui, true, &mut s.border, "Border", "A border round each");
        if s.border == Some(true) {
            color_mixed(ui, &mut s.border_color, "Border colour");
        }
    });
    if s.border != Some(false) {
        ui.horizontal(|ui| {
            ui.label("Border width");
            let mut width = s.border_width.unwrap_or(1.0);
            let spin = Spin::new(&mut width, 0.0..=12.0)
                .step(1.0)
                .suffix(" pt")
                .name("Border width")
                .width(ui.available_width().min(96.0));
            if ui.add(spin).changed() {
                s.border_width = Some(width);
            }
            if s.border_width.is_none() {
                ui.weak("Mixed");
            }
        });
        ui.horizontal(|ui| {
            ui.label("Border style");
            let all = [
                BorderStyle::Solid,
                BorderStyle::Dashed,
                BorderStyle::Beveled,
                BorderStyle::Inset,
                BorderStyle::Underline,
            ];
            pick_mixed(ui, "Border style", &mut s.border_style, &all, |s| {
                style_name(*s).into()
            });
        });
    }
    ui.horizontal(|ui| {
        let behind = "A background behind each";
        tick_mixed(ui, true, &mut s.fill, "Background", behind);
        if s.fill == Some(true) {
            color_mixed(ui, &mut s.fill_color, "Background colour");
        }
    });
    if align {
        ui.horizontal(|ui| {
            ui.label("Alignment");
            let all = [Align::Left, Align::Centre, Align::Right];
            pick_mixed(ui, "Alignment", &mut s.align, &all, |a| {
                align_name(*a).into()
            });
        });
    }
}

/// What a field's kind has of its own: a text field's lines, password, spelling, scrolling,
/// character limit and character boxes; a checkbox's value when ticked; a radio button's
/// choice; a list's options and whether one may type, have it spell-checked or choose
/// several; a button's label and actions. A chosen default follows a value changed or
/// deleted. Returns whether a box let go of the keyboard.
fn own_ui(ui: &mut egui::Ui, p: &mut FieldProperties, doc: &FormCtx) -> bool {
    let mut left = false;
    let own = p.name.clone();
    match &mut p.kind {
        KindProperties::Text {
            multiline,
            password,
            max_len,
            comb,
            spelling,
            scrolls,
            scripts,
        } => {
            ui.separator();
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(multiline, "Several lines").changed();
                changed |= ui.checkbox(password, "Password").changed();
            });
            // A password's dots aren't checked, whatever the field says (#427).
            ui.horizontal_wrapped(|ui| {
                let tick = egui::Checkbox::new(spelling, "Check spelling");
                ui.add_enabled(!*password, tick)
                    .on_hover_text("Words spelt wrongly are marked as they are typed");
                ui.checkbox(scrolls, "Scroll long text")
                    .on_hover_text("More can be typed than the field shows");
            });
            let mut limited = max_len.is_some();
            if ui.checkbox(&mut limited, "Character limit").changed() {
                *max_len = limited.then_some(10);
                changed = true;
            }
            if let Some(n) = max_len.as_mut() {
                ui.indent("character-limit", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Characters");
                        let w = ui.available_width().min(96.0);
                        let r = ui.add(Spin::new(n, 1..=10_000).name("Characters").width(w));
                        changed |= r.changed();
                    });
                });
            }
            let can = max_len.is_some() && !*multiline && !*password;
            // Boxes need a limit and one line, unhidden: they go when those do.
            if changed && !can {
                *comb = false;
            }
            let tip = "One character in each of as many equal boxes as the limit";
            ui.add_enabled(can, egui::Checkbox::new(comb, "Character boxes"))
                .on_hover_text(tip);
            left |= scripts_ui(ui, scripts, doc, &own);
        }
        KindProperties::Checkbox { export, .. } => {
            ui.separator();
            left = text_row(ui, "Value when ticked", export);
        }
        KindProperties::Radio { choice, .. } => {
            ui.separator();
            let was = choice.clone();
            left = text_row(ui, "Choice", choice);
            if *choice != was && p.default == FieldValue::Choice(vec![was]) {
                p.default = FieldValue::Choice(vec![choice.clone()]);
            }
        }
        KindProperties::Dropdown {
            options,
            editable,
            spelling,
        } => {
            ui.separator();
            let was = options.clone();
            left = options_ui(ui, options);
            follow_options(&was, options, &mut p.default);
            ui.checkbox(editable, "Typing allowed")
                .on_hover_text("A value of one's own can be typed");
            // What is typed is checked (#427): nothing is when nothing can be.
            let tick = egui::Checkbox::new(spelling, "Check spelling");
            ui.add_enabled(*editable, tick)
                .on_hover_text("Words spelt wrongly are marked as they are typed");
        }
        KindProperties::List { options, multi } => {
            ui.separator();
            let was = options.clone();
            left = options_ui(ui, options);
            follow_options(&was, options, &mut p.default);
            ui.checkbox(multi, "Several choices")
                .on_hover_text("More than one option can be chosen");
        }
        KindProperties::Button {
            label,
            actions,
            picture,
        } => {
            ui.separator();
            ui.add_enabled_ui(!*picture, |ui| left |= text_row(ui, "Label", label));
            ui.separator();
            left |= actions_ui(ui, actions, doc);
        }
        KindProperties::Signature { lock } => {
            ui.separator();
            lock_ui(ui, lock, doc, &own);
        }
    }
    left
}

/// A signature field's **When signed, lock** (#429), as Acrobat's Signed tab has it: nothing,
/// every field, or the fields ticked, only those or all but them (the field itself not
/// among them). A line says when other signature fields are locked with them, as they can't
/// be signed after, and what the document allows after when another app's lock says.
fn lock_ui(ui: &mut egui::Ui, lock: &mut Option<FieldLock>, doc: &FormCtx, own: &str) {
    let all = [
        "Nothing",
        "Every field",
        "Only the fields ticked",
        "All but the fields ticked",
    ];
    let (mut how, mut names) = match lock {
        None => (0, Vec::new()),
        Some(l) => match l.action {
            LockAction::All => (1, Vec::new()),
            LockAction::Include => (2, l.fields.clone()),
            LockAction::Exclude => (3, l.fields.clone()),
        },
    };
    // Above its list, which takes the panel's width, as Shown's: beside it, the list had no
    // room to show its choice.
    ui.label("When signed, lock");
    pick(ui, "When signed, lock", &mut how, &[0, 1, 2, 3], |&i| {
        all[i].into()
    });
    if how >= 2 {
        let others = doc.names().into_iter().filter(|n| n != own).collect();
        fields_ticked(ui, &mut names, others, "signature-lock-fields");
    }
    let permissions = lock.as_ref().and_then(|l| l.permissions);
    let action = match how {
        0 => None,
        1 => Some(LockAction::All),
        2 => Some(LockAction::Include),
        _ => Some(LockAction::Exclude),
    };
    if action == Some(LockAction::All) {
        names.clear();
    }
    *lock = action.map(|action| FieldLock {
        action,
        fields: names,
        permissions,
    });
    let Some(l) = lock.as_ref() else {
        return;
    };
    let signatures = doc.signature_fields(own);
    if signatures.iter().any(|n| l.locks(n)) {
        ui.weak("Signature fields it locks can't be signed after it.");
    }
    if let Some(p) = l.permissions {
        let after = format!("After it, the whole document: {p} (set in another app).");
        ui.weak(after);
    }
}

/// What a text field's format is, as the inspector offers it (#232).
#[derive(Clone, Copy, Debug, PartialEq)]
enum FormatKind {
    None,
    Number,
    Percent,
    Date,
    Time,
    Special,
    /// A script of its own, kept as it is.
    Own,
}

impl FormatKind {
    fn of(f: &Setting<Format>) -> FormatKind {
        match f {
            Setting::None => FormatKind::None,
            Setting::Own | Setting::Standard(Format::Upper) => FormatKind::Own,
            Setting::Standard(Format::Number(_)) => FormatKind::Number,
            Setting::Standard(Format::Percent { .. }) => FormatKind::Percent,
            Setting::Standard(Format::Date(d)) if is_time(d) => FormatKind::Time,
            Setting::Standard(Format::Date(_)) => FormatKind::Date,
            Setting::Standard(Format::Special(_)) => FormatKind::Special,
        }
    }

    fn name(self) -> &'static str {
        match self {
            FormatKind::None => "None",
            FormatKind::Number => "Number",
            FormatKind::Percent => "Percentage",
            FormatKind::Date => "Date",
            FormatKind::Time => "Time",
            FormatKind::Special => "Special",
            FormatKind::Own => "Its own script",
        }
    }

    /// The format a field is given when this is chosen for it: Acrobat's first choices, but a
    /// date in the order ISO 8601 writes it and a phone number.
    fn start(self) -> Setting<Format> {
        Setting::Standard(match self {
            FormatKind::None => return Setting::None,
            FormatKind::Own => return Setting::Own,
            FormatKind::Number => Format::Number(NumberFormat {
                decimals: 2,
                sep: 0,
                neg: 0,
                currency: String::new(),
                before: true,
            }),
            FormatKind::Percent => Format::Percent {
                decimals: 2,
                sep: 0,
                before: false,
            },
            FormatKind::Date => Format::Date("yyyy-mm-dd".into()),
            FormatKind::Time => Format::Date("HH:MM".into()),
            FormatKind::Special => Format::Special(Special::Phone),
        })
    }
}

/// What a text field's calculation is, as the inspector offers it (#232).
#[derive(Clone, Copy, Debug, PartialEq)]
enum CalcPick {
    None,
    Of(CalcKind),
    Formula,
    /// A script of its own, kept as it is.
    Own,
}

impl CalcPick {
    fn of(c: &Setting<CalcSetting>) -> CalcPick {
        match c {
            Setting::None => CalcPick::None,
            Setting::Own => CalcPick::Own,
            Setting::Standard(CalcSetting::Of(kind, _)) => CalcPick::Of(*kind),
            Setting::Standard(CalcSetting::Formula(_)) => CalcPick::Formula,
        }
    }

    fn name(self) -> &'static str {
        match self {
            CalcPick::None => "None",
            CalcPick::Of(CalcKind::Sum) => "Sum of fields",
            CalcPick::Of(CalcKind::Product) => "Product of fields",
            CalcPick::Of(CalcKind::Average) => "Average of fields",
            CalcPick::Of(CalcKind::Smallest) => "Smallest of fields",
            CalcPick::Of(CalcKind::Largest) => "Largest of fields",
            CalcPick::Formula | CalcPick::Of(CalcKind::Formula) => "Formula",
            CalcPick::Own => "Its own script",
        }
    }
}

/// A text field's format, calculation and check (#232), as Acrobat's Format, Calculate and
/// Validate tabs set them, each a list of what it can be with what that takes below it; a
/// script of the field's own is offered, as it is, only while the field has it. Returns
/// whether a box let go of the keyboard this frame, with what it holds ready to keep.
fn scripts_ui(ui: &mut egui::Ui, s: &mut TextScripts, doc: &FormCtx, own: &str) -> bool {
    ui.separator();
    let mut left = format_ui(ui, &mut s.format);
    ui.separator();
    left |= calculate_ui(ui, &mut s.calculate, doc, own);
    ui.separator();
    check_ui(ui, &mut s.check);
    left
}

/// A text field's format: none, a number, a percentage, a date, a time or a special one, and
/// how a value is shown in it, with an example. Returns whether a box let go of the keyboard.
fn format_ui(ui: &mut egui::Ui, f: &mut Setting<Format>) -> bool {
    let was = FormatKind::of(f);
    let mut kind = was;
    let mut kinds = vec![
        FormatKind::None,
        FormatKind::Number,
        FormatKind::Percent,
        FormatKind::Date,
        FormatKind::Time,
        FormatKind::Special,
    ];
    if was == FormatKind::Own {
        kinds.push(FormatKind::Own);
    }
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Format").strong());
        pick(ui, "Format", &mut kind, &kinds, |k| k.name().into());
    });
    if kind != was {
        *f = kind.start();
    }
    let mut left = false;
    match f {
        Setting::Standard(Format::Number(n)) => left = number_ui(ui, n),
        Setting::Standard(Format::Percent {
            decimals,
            sep,
            before,
        }) => {
            decimals_row(ui, decimals);
            separators_row(ui, sep);
            ui.checkbox(before, "% before the number");
        }
        Setting::Standard(Format::Date(d)) => left = date_ui(ui, d, kind == FormatKind::Time),
        Setting::Standard(Format::Special(s)) => {
            let all = [
                Special::Zip,
                Special::ZipPlus4,
                Special::Phone,
                Special::Ssn,
            ];
            let name = |s: &Special| match s {
                Special::Zip => "ZIP code",
                Special::ZipPlus4 => "ZIP + 4",
                Special::Phone => "Phone number",
                Special::Ssn => "Social security number",
            };
            pick(ui, "Special format", s, &all, |s| name(s).into());
        }
        Setting::Own | Setting::Standard(Format::Upper) => {
            ui.weak("Set by a script of its own, kept as it is.");
        }
        Setting::None => {}
    }
    if let Setting::Standard(format) = f {
        let scripts = FieldScripts {
            format: Some(format.clone()),
            ..FieldScripts::default()
        };
        if let Some(shows) = scripts.shows() {
            ui.weak(format!("Shown as {shows}"));
        }
    }
    left
}

fn decimals_row(ui: &mut egui::Ui, decimals: &mut u32) {
    ui.horizontal(|ui| {
        ui.label("Decimals");
        let w = ui.available_width().min(96.0);
        ui.add(Spin::new(decimals, 0..=10).name("Decimals").width(w));
    });
}

/// How a number's groups of digits and decimals are set apart (`AFNumber_Format`'s styles).
fn separators_row(ui: &mut egui::Ui, sep: &mut u8) {
    ui.horizontal(|ui| {
        ui.label("Separators");
        let all = ["1,234.56", "1234.56", "1.234,56", "1234,56", "1'234.56"];
        pick(ui, "Separators", sep, &[0, 1, 2, 3, 4], |&s| {
            all.get(usize::from(s)).copied().unwrap_or("").into()
        });
    });
}

/// Where a currency is put: before the number with a space or without, or after it.
const CURRENCY_PLACES: [&str; 4] = [
    "Before, with a space",
    "Before",
    "After, with a space",
    "After",
];

/// A currency `currency`, before the number when `before`, as the inspector shows it: the
/// symbol, and its place in [`CURRENCY_PLACES`].
fn currency_parts(currency: &str, before: bool) -> (String, usize) {
    match before {
        true => match currency.strip_suffix(' ') {
            Some(s) => (s.into(), 0),
            None => (currency.into(), 1),
        },
        false => match currency.strip_prefix(' ') {
            Some(s) => (s.into(), 2),
            None => (currency.into(), 3),
        },
    }
}

/// The currency and whether it goes before the number, for the symbol `symbol` put at
/// `place` ([`CURRENCY_PLACES`]): without a symbol, no space either.
fn currency_of(symbol: &str, place: usize) -> (String, bool) {
    let before = place < 2;
    match (symbol.is_empty(), place) {
        (true, _) => (String::new(), before),
        (_, 0) => (format!("{symbol} "), true),
        (_, 2) => (format!(" {symbol}"), false),
        _ => (symbol.into(), before),
    }
}

/// A number format's decimals, separators, currency and how numbers below zero are shown.
/// Returns whether the currency's box let go of the keyboard.
fn number_ui(ui: &mut egui::Ui, n: &mut NumberFormat) -> bool {
    decimals_row(ui, &mut n.decimals);
    separators_row(ui, &mut n.sep);
    let (mut symbol, mut place) = currency_parts(&n.currency, n.before);
    let mut left = false;
    ui.horizontal(|ui| {
        ui.label("Currency");
        let r = ui.add(
            egui::TextEdit::singleline(&mut symbol)
                .hint_text("None, or $")
                .desired_width(f32::INFINITY),
        );
        dialogs::set_name(&r, "Currency");
        if r.changed() {
            (n.currency, n.before) = currency_of(&symbol, place);
        }
        left = r.lost_focus();
    });
    if !symbol.is_empty() {
        let was = place;
        ui.horizontal(|ui| {
            ui.label("Placed");
            let name = |&p: &usize| CURRENCY_PLACES[p].to_string();
            pick(ui, "Currency placed", &mut place, &[0, 1, 2, 3], name);
        });
        if place != was {
            (n.currency, n.before) = currency_of(&symbol, place);
        }
    }
    ui.horizontal_wrapped(|ui| {
        let (mut brackets, mut red) = (n.neg & 2 != 0, n.neg & 1 != 0);
        ui.checkbox(&mut brackets, "Below zero in brackets");
        ui.checkbox(&mut red, "Below zero in red");
        n.neg = u8::from(brackets) * 2 + u8::from(red);
    });
    left
}

/// A date's or a time's format, chosen from those offered or typed. Returns whether its box
/// let go of the keyboard with one that can be kept.
fn date_ui(ui: &mut egui::Ui, d: &mut String, time: bool) -> bool {
    let (choices, name): (&[&str], _) = match time {
        true => (&TIME_CHOICES, "Time format"),
        false => (&DATE_CHOICES, "Date format"),
    };
    let mut all: Vec<String> = choices.iter().map(|c| c.to_string()).collect();
    if !all.contains(d) {
        all.push(d.clone());
    }
    pick(ui, name, d, &all, Clone::clone);
    let r = ui.add(
        egui::TextEdit::singleline(d)
            .hint_text("Or type one, such as dd/mm/yyyy")
            .desired_width(f32::INFINITY),
    );
    dialogs::set_name(&r, &format!("{name} of its own"));
    r.clone().on_hover_text(
        "d day, m month, y year, H hour (h from 1 to 12), M minute, s second, tt am or pm",
    );
    let empty = d.trim().is_empty();
    if empty && !r.has_focus() {
        note(ui, "A format can't be empty.");
    }
    r.lost_focus() && !empty
}

/// A text field's calculation: none, the sum (and so on) of the fields ticked, or a formula
/// in Acrobat's simplified field notation, said under it when LimarePDF can't read it or a
/// field it names isn't the form's. Returns whether the formula's box let go of the keyboard
/// with one that can be kept.
fn calculate_ui(ui: &mut egui::Ui, c: &mut Setting<CalcSetting>, doc: &FormCtx, own: &str) -> bool {
    let was = CalcPick::of(c);
    let mut chosen = was;
    let mut all = vec![
        CalcPick::None,
        CalcPick::Of(CalcKind::Sum),
        CalcPick::Of(CalcKind::Product),
        CalcPick::Of(CalcKind::Average),
        CalcPick::Of(CalcKind::Smallest),
        CalcPick::Of(CalcKind::Largest),
        CalcPick::Formula,
    ];
    if was == CalcPick::Own {
        all.push(CalcPick::Own);
    }
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Calculate").strong());
        pick(ui, "Calculate", &mut chosen, &all, |p| p.name().into());
    });
    if chosen != was {
        // The fields ticked stay ticked for another function, and start a formula adding
        // them up.
        let names = match c {
            Setting::Standard(CalcSetting::Of(_, n)) => n.clone(),
            _ => Vec::new(),
        };
        *c = match chosen {
            CalcPick::None => Setting::None,
            CalcPick::Own => Setting::Own,
            CalcPick::Of(kind) => Setting::Standard(CalcSetting::Of(kind, names)),
            CalcPick::Formula => {
                let sum: Vec<String> = names.iter().map(|n| notation_name(n)).collect();
                Setting::Standard(CalcSetting::Formula(sum.join(" + ")))
            }
        };
    }
    let mut left = false;
    match c {
        Setting::Standard(CalcSetting::Of(_, names)) => {
            fields_ticked(ui, names, doc.value_fields(own), "calculate-fields");
            if names.is_empty() {
                ui.weak("Tick the fields to work it out from.");
            }
        }
        Setting::Standard(CalcSetting::Formula(f)) => {
            // On as many lines as it takes, as in Acrobat, so that long names are seen whole;
            // Enter keeps it, as in a box of one line.
            let r = ui.add(
                egui::TextEdit::multiline(f)
                    .return_key(None)
                    .desired_rows(1)
                    .hint_text("Line1 + Line2 - Line3")
                    .desired_width(f32::INFINITY),
            );
            if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                r.surrender_focus();
            }
            dialogs::set_name(&r, "Formula");
            r.clone().on_hover_text(
                "Fields by name, numbers, + - * / and brackets; in a field's name, a space, a \
                 period or another sign after \\, as in Line\\ 1",
            );
            let problem = formula_problem(f, doc, own);
            if let Some(p) = problem
                .as_ref()
                .filter(|_| !r.has_focus() && !f.trim().is_empty())
            {
                note(ui, p);
            }
            left = r.lost_focus() && problem.is_none();
        }
        Setting::Own => _ = ui.weak("Worked out by a script of its own, kept as it is."),
        Setting::None => {}
    }
    left
}

/// Why the formula `f` of the field named `own` can't be kept: LimarePDF can't read it, or it
/// names the field itself or a field the form doesn't have.
fn formula_problem(f: &str, doc: &FormCtx, own: &str) -> Option<String> {
    let names = match formula_fields(f) {
        Ok(names) => names,
        Err(why) => return Some(format!("LimarePDF can't read this formula: {why}.")),
    };
    names.iter().find_map(|n| {
        if n == own || own.starts_with(&format!("{n}.")) {
            Some("A field can't be worked out from itself.".to_string())
        } else if !doc.has(n) {
            Some(format!("There is no field named \"{n}\"."))
        } else {
            None
        }
    })
}

/// A text field's check: none, or a number in a range, either end left open.
fn check_ui(ui: &mut egui::Ui, v: &mut Setting<Validate>) {
    let was = match v {
        Setting::None => 0,
        Setting::Standard(_) => 1,
        Setting::Own => 2,
    };
    let mut chosen = was;
    let mut all = vec![0, 1];
    if was == 2 {
        all.push(2);
    }
    let names = ["None", "A number in a range", "Its own script"];
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Check").strong());
        pick(ui, "Check", &mut chosen, &all, |&k| names[k].into());
    });
    if chosen != was {
        *v = match chosen {
            1 => Setting::Standard(Validate::Range {
                min: Some(0.0),
                max: None,
            }),
            2 => Setting::Own,
            _ => Setting::None,
        };
    }
    match v {
        Setting::Standard(Validate::Range { min, max }) => {
            // A new end starts where it is allowed by the other.
            let other = *max;
            end_row(ui, "At least", min, || other.map_or(0.0, |m| m.min(0.0)));
            let other = *min;
            end_row(ui, "At most", max, || other.map_or(100.0, |m| m.max(100.0)));
            if let Some(why) = range_problem(*min, *max) {
                note(ui, why);
            }
        }
        Setting::Own => _ = ui.weak("Checked by a script of its own, kept as it is."),
        Setting::None => {}
    }
}

/// One end of a range, ticked when it has one, `start` giving it when ticked.
fn end_row(ui: &mut egui::Ui, label: &str, end: &mut Option<f64>, start: impl Fn() -> f64) {
    ui.horizontal(|ui| {
        let mut on = end.is_some();
        if ui.checkbox(&mut on, label).changed() {
            *end = on.then(&start);
        }
        if let Some(x) = end {
            let w = ui.available_width().min(120.0);
            ui.add(Spin::new(x, -1e15..=1e15).name(label).width(w));
        }
    });
}

/// Why a range can't be kept: it has no end, or its ends are the wrong way round.
fn range_problem(min: Option<f64>, max: Option<f64>) -> Option<&'static str> {
    match (min, max) {
        (None, None) => Some("Tick at least one end of the range."),
        (Some(a), Some(b)) if a > b => Some("The smallest number is more than the largest."),
        _ => None,
    }
}

/// Why the text field `p`'s format, calculation or check, as chosen, can't be kept yet: its
/// change waits until it can.
fn scripts_problem(p: &FieldProperties, doc: &FormCtx) -> Option<String> {
    let KindProperties::Text { scripts, .. } = &p.kind else {
        return None;
    };
    if let Setting::Standard(Format::Date(d)) = &scripts.format {
        if d.trim().is_empty() {
            return Some("A format can't be empty.".into());
        }
    }
    match &scripts.calculate {
        Setting::Standard(CalcSetting::Of(_, names)) if names.is_empty() => {
            return Some("Tick the fields to work it out from.".into());
        }
        Setting::Standard(CalcSetting::Formula(f)) => {
            if let Some(why) = formula_problem(f, doc, &p.name) {
                return Some(why);
            }
        }
        _ => {}
    }
    match &scripts.check {
        Setting::Standard(Validate::Range { min, max }) => {
            range_problem(*min, *max).map(Into::into)
        }
        _ => None,
    }
}

/// What a field's own properties in the inspector need of the document: its fields (a
/// button's actions and a calculation name them), its page count and the page the field is
/// on (a button goes to a page).
struct FormCtx<'a> {
    form: &'a FormUi,
    pages: usize,
    page: usize,
}

impl FormCtx<'_> {
    /// The name of the field the widget `id` shows, if it is one.
    fn field_of(&self, id: (u32, u16)) -> Option<String> {
        self.form.widget(id).map(|(f, _)| f.name.clone())
    }

    /// The form's fields' names, in its order.
    fn names(&self) -> Vec<String> {
        self.form.fields().iter().map(|f| f.name.clone()).collect()
    }

    /// The names of the form's signature fields but the one named `own`.
    fn signature_fields(&self, own: &str) -> Vec<String> {
        let other = |f: &&limarepdf_core::Field| f.kind == FieldKind::Signature && f.name != own;
        (self.form.fields().iter().filter(other))
            .map(|f| f.name.clone())
            .collect()
    }

    /// The names of the fields holding a value, which a calculation can be worked out from,
    /// but the field named `own`: in the form's order, without buttons and signatures.
    fn value_fields(&self, own: &str) -> Vec<String> {
        let valued = |f: &&limarepdf_core::Field| {
            !matches!(f.kind, FieldKind::Button | FieldKind::Signature) && f.name != own
        };
        (self.form.fields().iter().filter(valued))
            .map(|f| f.name.clone())
            .collect()
    }

    /// Whether a field has the name `name`, or is under a parent of that name.
    fn has(&self, name: &str) -> bool {
        let below = format!("{name}.");
        (self.form.fields().iter()).any(|f| f.name == name || f.name.starts_with(&below))
    }

    /// The actions Add action offers, each by its name, as it starts: in Acrobat's order.
    fn new_actions(&self) -> [(&'static str, ButtonAction); 7] {
        // The page after the button's, or its own when it is the last.
        let next = (self.page + 1).min(self.pages.saturating_sub(1));
        let hide = ShowHide {
            hide: true,
            fields: Vec::new(),
            annots: Vec::new(),
        };
        [
            ("Reset the form", ButtonAction::Reset(ResetFields::All)),
            ("Go to a page", ButtonAction::Page(next)),
            ("Open a web address", ButtonAction::Uri(String::new())),
            ("Print", ButtonAction::Print),
            ("Save as a new file", ButtonAction::SaveAs),
            ("Show or hide fields", ButtonAction::ShowHide(hide)),
            (
                "Fill in from a data file",
                ButtonAction::Import(String::new()),
            ),
        ]
    }
}

/// Whether a button's actions hold a web address still to be typed: its change waits until
/// it is.
fn address_wanted(p: &FieldProperties) -> bool {
    let KindProperties::Button { actions, .. } = &p.kind else {
        return false;
    };
    let empty = |s: &ButtonStep| matches!(s.does(), ButtonAction::Uri(u) if u.trim().is_empty());
    actions.iter().any(empty)
}

/// A button's actions, in the order a click does them (#401): each numbered and said as the
/// button's tooltip says it, what it takes below it (the fields, the page, the address, the
/// file) when LimarePDF makes it, then up, down and Delete; Add action ▾ after them. One
/// LimarePDF doesn't make (a script, a send) is kept as it is, moved or deleted. Returns
/// whether a box let go of the keyboard this frame.
fn actions_ui(ui: &mut egui::Ui, steps: &mut Vec<ButtonStep>, doc: &FormCtx) -> bool {
    ui.label(egui::RichText::new("Actions").strong());
    if steps.is_empty() {
        ui.weak("None yet: a click does nothing.");
    }
    let mut left = false;
    let (mut up, mut down, mut delete) = (None, None, None);
    let n = steps.len();
    for (i, step) in steps.iter_mut().enumerate() {
        let k = i + 1;
        if i > 0 {
            ui.add_space(6.0);
        }
        let line = fields::button_line(step.does(), |id| doc.field_of(id));
        ui.label(format!("{k}. {line}"));
        // Print and Save As have nothing to set: no indent, whose line would show alone.
        let set = |a: &&mut ButtonAction| !matches!(a, ButtonAction::Print | ButtonAction::SaveAs);
        if let Some(a) = step.does_mut().filter(set) {
            ui.indent(("button-action", i), |ui| left |= action_ui(ui, a, doc, k));
        }
        ui.horizontal(|ui| {
            let b = |ui: &mut egui::Ui, on, glyph, what: String| {
                ui.add_enabled_ui(on, |ui| theme::icon_button(ui, glyph, &what).clicked())
                    .inner
            };
            if b(ui, i > 0, icon::ARROW_UP, format!("Move action {k} up")) {
                up = Some(i);
            }
            if b(ui, k < n, icon::ARROW_DOWN, format!("Move action {k} down")) {
                down = Some(i);
            }
            if b(ui, true, icon::TRASH, format!("Delete action {k}")) {
                delete = Some(i);
            }
        });
    }
    if let Some(i) = up {
        steps.swap(i - 1, i);
    }
    if let Some(i) = down {
        steps.swap(i, i + 1);
    }
    if let Some(i) = delete {
        steps.remove(i);
    }
    let add = (
        theme::icon(icon::PLUS),
        "Add action",
        theme::icon(icon::CARET_DOWN),
    );
    let r = ui.menu_button(add, |ui| {
        for (name, a) in doc.new_actions() {
            if ui.button(name).clicked() {
                steps.push(ButtonStep::new(a));
                ui.close();
            }
        }
    });
    dialogs::set_name(&r.response, "Add action");
    left
}

/// What action `a` (the `k`th) takes: which fields a reset puts back or which are shown or
/// hidden, the page gone to, the web address (written in full on leaving its box, as a
/// link's), the data file's name (asked for when pressed if none). Returns whether a box
/// let go of the keyboard this frame.
fn action_ui(ui: &mut egui::Ui, a: &mut ButtonAction, doc: &FormCtx, k: usize) -> bool {
    let mut left = false;
    match a {
        ButtonAction::Reset(which) => {
            let all = [
                "The whole form",
                "Only the fields ticked",
                "All but the fields ticked",
            ];
            let (mut how, mut names) = match which {
                ResetFields::All => (0, Vec::new()),
                ResetFields::Only(n) => (1, n.clone()),
                ResetFields::AllBut(n) => (2, n.clone()),
            };
            let name = format!("Action {k} resets");
            pick(ui, &name, &mut how, &[0, 1, 2], |&i| all[i].into());
            if how != 0 {
                fields_ticked(ui, &mut names, doc.names(), ("button-action-fields", k));
            }
            *which = match how {
                1 => ResetFields::Only(names),
                2 => ResetFields::AllBut(names),
                _ => ResetFields::All,
            };
        }
        ButtonAction::ShowHide(s) => {
            let name = format!("Action {k} shows or hides");
            let label = |&hide: &bool| if hide { "Hide" } else { "Show" }.to_string();
            pick(ui, &name, &mut s.hide, &[true, false], label);
            fields_ticked(ui, &mut s.fields, doc.names(), ("button-action-fields", k));
        }
        ButtonAction::Page(n) => {
            ui.horizontal(|ui| {
                ui.label("Page");
                let mut shown = *n + 1;
                let pages = doc.pages.max(1);
                let w = ui.available_width().min(96.0);
                let name = format!("Action {k} page");
                let spin = Spin::new(&mut shown, 1..=pages).name(&name).width(w);
                if ui.add(spin).changed() {
                    *n = shown - 1;
                }
            });
        }
        ButtonAction::Uri(u) => {
            let r = ui.add(
                egui::TextEdit::singleline(u)
                    .hint_text("Web or email address")
                    .desired_width(f32::INFINITY),
            );
            dialogs::set_name(&r, &format!("Action {k} address"));
            if r.lost_focus() {
                if let Ok(full) = limarepdf_core::web_link(u) {
                    *u = full;
                }
                left = true;
            }
        }
        ButtonAction::Import(file) => {
            let r = ui.add(
                egui::TextEdit::singleline(file)
                    .hint_text("Data file, or asked when pressed")
                    .desired_width(f32::INFINITY),
            );
            dialogs::set_name(&r, &format!("Action {k} data file"));
            r.clone()
                .on_hover_text("The form data file's name (FDF or XFDF), beside this PDF");
            left = r.lost_focus();
        }
        ButtonAction::Print | ButtonAction::SaveAs => {}
        ButtonAction::Send(_) | ButtonAction::Unfollowed(_) => {}
    }
    left
}

/// The fields `all`, each with a tick for whether it is among `names`, in a list that
/// scrolls when long (`key` telling it from others); a name `names` holds that isn't one of
/// them is listed too. The names ticked are kept in the list's order.
fn fields_ticked(
    ui: &mut egui::Ui,
    names: &mut Vec<String>,
    mut all: Vec<String>,
    key: impl std::hash::Hash + std::fmt::Debug,
) {
    for n in names.iter() {
        if !all.contains(n) {
            all.push(n.clone());
        }
    }
    if all.is_empty() {
        ui.weak("No fields to choose yet.");
        return;
    }
    let mut ticked: Vec<bool> = all.iter().map(|n| names.contains(n)).collect();
    let mut changed = false;
    // Four rows and more: inside the inspector's own scrolling, egui gives a list only the
    // room left in its view, at least `min_scrolled_height`, two rows by default.
    egui::ScrollArea::vertical()
        .id_salt(key)
        .min_scrolled_height(120.0)
        .max_height(120.0)
        .show(ui, |ui| {
            for (name, on) in all.iter().zip(ticked.iter_mut()) {
                changed |= ui.checkbox(on, name).changed();
            }
        });
    if changed {
        let kept = all.iter().zip(&ticked).filter(|(_, &on)| on);
        *names = kept.map(|(n, _)| n.clone()).collect();
    }
}

/// A list's default after its options went from `was` to `now`: a value typed over follows,
/// a value deleted goes. Options moved change nothing.
fn follow_options(was: &[(String, String)], now: &[(String, String)], default: &mut FieldValue) {
    if was == now {
        return;
    }
    let FieldValue::Choice(chosen) = default else {
        return;
    };
    if was.len() == now.len() {
        for ((old, _), (new, _)) in was.iter().zip(now) {
            if old != new && !now.iter().any(|(v, _)| v == old) {
                for c in chosen.iter_mut().filter(|c| *c == old) {
                    c.clone_from(new);
                }
            }
        }
    }
    chosen.retain(|c| !was.iter().any(|(v, _)| v == c) || now.iter().any(|(v, _)| v == c));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(kind: KindProperties) -> FieldProperties {
        let look = limarepdf_core::FieldLook {
            font: FieldFont::Helvetica,
            size: 0.0,
            text_color: [0.0; 3],
            border_color: None,
            fill_color: None,
            border_width: 1.0,
            border_style: BorderStyle::Solid,
            align: Align::Left,
        };
        FieldProperties {
            name: "F".into(),
            description: String::new(),
            required: false,
            read_only: false,
            locked: false,
            shown: Shown::Everywhere,
            default: FieldValue::Text(String::new()),
            look,
            kind,
        }
    }

    /// What several fields share is "Mixed" (`None`) where they differ, each part of the look
    /// among those having it (a checkbox's font isn't counted); given back, each field takes
    /// what its kind has: a button its font but no alignment, one showing a picture only its
    /// flags. Nothing changed, nothing is set.
    #[test]
    fn shared_properties_are_read_and_given_by_kind() {
        let text = field(KindProperties::Text {
            multiline: false,
            password: false,
            max_len: None,
            comb: false,
            spelling: true,
            scrolls: false,
            scripts: TextScripts::default(),
        });
        let mut check = field(KindProperties::Checkbox {
            mark: ButtonMark::Cross,
            export: "Yes".into(),
        });
        (check.look.font, check.required) = (FieldFont::Other("ZapfDingbats".into()), true);
        let button = |picture| {
            field(KindProperties::Button {
                label: "Go".into(),
                actions: Vec::new(),
                picture,
            })
        };
        let (pictured, plain) = (button(true), button(false));
        let s = Shared::of(&[&text, &check, &pictured]);
        assert_eq!((s.required, s.read_only), (None, Some(false)));
        assert_eq!(s.font, Some(FieldFont::Helvetica));
        assert_eq!((s.mark, s.border), (Some(ButtonMark::Cross), Some(false)));
        // The text field's alone: the others have neither.
        assert_eq!((s.spelling, s.scrolls), (Some(true), Some(false)));

        let change = Shared {
            required: Some(true),
            font: Some(FieldFont::Courier),
            align: Some(Align::Right),
            mark: Some(ButtonMark::Star),
            border: Some(true),
            spelling: Some(false),
            scrolls: Some(true),
            ..Default::default()
        };
        let (mut t, mut c) = (text.clone(), check.clone());
        let (mut b, mut pb) = (plain.clone(), pictured.clone());
        for p in [&mut t, &mut c, &mut b, &mut pb] {
            change.apply(p);
            assert!(p.required);
        }
        assert_eq!(t.look.font, FieldFont::Courier);
        assert_eq!(t.look.align, Align::Right);
        let KindProperties::Text {
            spelling, scrolls, ..
        } = t.kind
        else {
            panic!("not a text field");
        };
        assert_eq!((spelling, scrolls), (false, true));
        assert_eq!(t.look.border_color, Some([0.0; 3]));
        assert_eq!(c.look.font, check.look.font);
        assert_eq!(c.look.align, Align::Left);
        let star = KindProperties::Checkbox {
            mark: ButtonMark::Star,
            export: "Yes".into(),
        };
        assert_eq!(c.kind, star);
        assert_eq!(
            (b.look.font, b.look.align),
            (FieldFont::Courier, Align::Left)
        );
        assert_eq!(b.look.border_color, Some([0.0; 3]));
        assert_eq!(pb.look, pictured.look);
        assert_eq!(change.changed_from(&change), Shared::default());
    }
}
