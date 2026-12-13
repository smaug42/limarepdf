//! Filling in form fields on the page: tints, the text box over a field being typed in,
//! the list of a choice's options, moving between fields with Tab, in each page's tab
//! order as other readers go (#231), and pressing push buttons (#401).

use crate::editor::{Action, TextAlign};
use eframe::egui::{self, Color32, CursorIcon, Key, Rect, Stroke, StrokeKind};
use limarepdf_core::{
    display_line, quoted_list, BoxSetting, ButtonAction, Field, FieldKind, FieldValue, NotDone,
    Pdf, ResetFields, Sending, Sent, Unfollowed, Widget, XfaAnswers,
};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};

/// Required fields' outline while fields are highlighted.
const REQUIRED: Color32 = Color32::from_rgb(220, 50, 50);

/// The field with the keyboard. Kept by name, so it survives the fields being read anew
/// after a change.
struct Focus {
    name: String,
    /// Which of the field's widgets.
    widget: usize,
    edit: Edit,
}

enum Edit {
    /// Shown with a ring; Space or Enter acts on it.
    Ring,
    /// A text box over the field. `fresh` until it has taken the keyboard; `back` while a
    /// dialog has it, to take it back when the dialog closes.
    Text {
        text: String,
        original: String,
        fresh: bool,
        back: bool,
        /// How a multi-line field's value is set, read when the box is first drawn.
        set: OnceCell<Option<Box<BoxSetting>>>,
        /// Why the field's checks refused what was typed (#232), shown under it until the
        /// next change.
        note: Option<String>,
    },
    /// A choice's options in a list below the field; `text` is what's typed in an
    /// editable drop-down, `original` the value it had there (#441).
    Options {
        text: String,
        original: String,
        fresh: bool,
        /// The option with the keyboard (#449); none while the box of a drop-down that
        /// takes typing has it.
        at: Option<usize>,
        /// `at` moved: the keyboard goes to it when next drawn, brought into view.
        moved: bool,
        /// Letters typed in the list, and when the last was: those typed within a second
        /// of each other go to the option starting with them all.
        seek: (String, f64),
    },
}

/// The typing a text box kept as its field was left, until the change is made: given
/// back if it is refused ([`FormUi::kept`]).
struct Left {
    name: String,
    widget: usize,
    text: String,
    original: String,
}

pub struct FormUi {
    /// The document's fields, read again after every change.
    fields: Option<Vec<Field>>,
    /// Tab order: (field, widget) of the widgets shown on screen, by page, each page's in
    /// its tab order.
    order: Vec<(usize, usize)>,
    /// Every widget of each page with fields, in the page's tab order ([`Pdf::tab_order`];
    /// those it leaves out after, top to bottom), as the Form fields view lists them and
    /// numbers them (#231).
    pages: BTreeMap<usize, Vec<(u32, u16)>>,
    /// Tint every field, and outline the required ones.
    pub highlight: bool,
    focus: Option<Focus>,
    left: Option<Left>,
    /// The egui ids of an open list's options, as last drawn: whether the keyboard is in the
    /// list (#449).
    option_ids: Vec<egui::Id>,
    /// Bring the focused field into view: set when the keyboard moves to it.
    scroll: bool,
    /// The tab's editor ids ([`crate::editor::Editor::scope`]): a text box's id is this
    /// with its field and widget.
    pub scope: egui::Id,
    /// The form is XFA-only, so fields can't be made in it (#231): read with the fields,
    /// as finding out walks the form.
    xfa_only: bool,
    /// An XFA-only form's answers (#236), read when first wanted after a change.
    answers: OnceCell<Result<XfaAnswers, String>>,
    /// What each push button's widget does when pressed, read with the fields (#401).
    buttons: HashMap<(u32, u16), Vec<ButtonAction>>,
    /// The form had an XFA part, where buttons may work only through its scripts: kept once
    /// seen, as a value the part can't keep takes it away (#236).
    xfa: bool,
    /// It still has it, as last read.
    xfa_kept: bool,
    /// The fields the form works out from others (#232), by name, read with the fields: why
    /// LimarePDF doesn't work one out, if it doesn't.
    calc: HashMap<String, Option<NotDone>>,
    /// The pages they are drawn on, drawn again after any field's change.
    calc_pages: Vec<usize>,
}

impl Default for FormUi {
    fn default() -> Self {
        Self {
            fields: None,
            order: Vec::new(),
            pages: BTreeMap::new(),
            highlight: false,
            focus: None,
            left: None,
            option_ids: Vec::new(),
            scroll: false,
            scope: egui::Id::unique("form"),
            xfa_only: false,
            answers: OnceCell::new(),
            buttons: HashMap::new(),
            xfa: false,
            xfa_kept: false,
            calc: HashMap::new(),
            calc_pages: Vec::new(),
        }
    }
}

impl FormUi {
    /// Forget the fields after a change to the document. The focus stays.
    pub fn invalidate(&mut self) {
        self.fields = None;
        self.answers = OnceCell::new();
        self.order.clear();
        self.pages.clear();
        self.buttons.clear();
        self.calc.clear();
        self.calc_pages.clear();
    }

    /// Each page with fields, and its widgets in its tab order (#231).
    pub fn tab_pages(&mut self, pdf: &Pdf) -> &BTreeMap<usize, Vec<(u32, u16)>> {
        self.load(pdf);
        &self.pages
    }

    /// Widget `id`'s place in its page's tab order, from 1, as the Form fields view numbers
    /// it (#231).
    pub fn number(&mut self, pdf: &Pdf, id: (u32, u16)) -> Option<usize> {
        self.load(pdf);
        let (_, w) = self.widget(id)?;
        let at = self.pages.get(&w.page)?.iter().position(|&x| x == id)?;
        Some(at + 1)
    }

    /// The fields, once they have been read (on drawing the first page).
    pub fn fields(&self) -> &[Field] {
        self.fields.as_deref().unwrap_or(&[])
    }

    /// Whether the form is XFA-only, as last read: no fields can be made in it.
    pub fn xfa_only(&self) -> bool {
        self.xfa_only
    }

    /// An XFA-only form's answers, read only (#236): read once after each change, as
    /// reading them merges the form's data into its template.
    pub fn xfa_answers(&self, pdf: &Pdf) -> &Result<XfaAnswers, String> {
        self.answers.get_or_init(|| pdf.xfa_answers())
    }

    /// The pages of the fields the form works out from others (#232), as last read.
    pub fn calc_pages(&self) -> &[usize] {
        &self.calc_pages
    }

    /// Every field widget on `page`, shown on screen or not, as making a form shows them
    /// (#231): its id, its box, and whether it is shown on screen.
    pub fn on_page(&mut self, pdf: &Pdf, page: usize) -> Vec<((u32, u16), [f32; 4], bool)> {
        self.load(pdf);
        (self.fields().iter())
            .flat_map(|f| &f.widgets)
            .filter(|w| w.page == page)
            .map(|w| (w.id, w.bbox, w.on_screen()))
            .collect()
    }

    /// The field widget `id` shows, and the widget, as last read.
    pub fn widget(&self, id: (u32, u16)) -> Option<(&Field, &Widget)> {
        (self.fields().iter()).find_map(|f| f.widgets.iter().find(|w| w.id == id).map(|w| (f, w)))
    }

    pub fn load(&mut self, pdf: &Pdf) {
        if self.fields.is_some() {
            return;
        }
        self.xfa_only = pdf.xfa_only();
        self.xfa_kept = pdf.has_xfa();
        self.xfa |= self.xfa_kept;
        let fields = pdf.form_fields();
        self.buttons = (fields.iter())
            .filter(|f| f.kind == FieldKind::Button)
            .flat_map(|f| &f.widgets)
            .map(|w| (w.id, pdf.button_actions(w)))
            .collect();
        self.calc = (pdf.calculations().into_iter())
            .map(|c| (c.name, c.not_done))
            .collect();
        let calculated = fields.iter().filter(|f| self.calc.contains_key(&f.name));
        let widgets = calculated.flat_map(|f| &f.widgets);
        let mut calc_pages: Vec<usize> = widgets.map(|w| w.page).collect();
        calc_pages.sort_unstable();
        calc_pages.dedup();
        self.calc_pages = calc_pages;
        // Each widget by its page, top to bottom, for those the page's tab order leaves out
        // (not in its list of annotations).
        let mut by_page: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
        for (fi, f) in fields.iter().enumerate() {
            for (wi, w) in f.widgets.iter().enumerate() {
                by_page.entry(w.page).or_default().push((fi, wi));
            }
        }
        let widget = |&(fi, wi): &(usize, usize)| &fields[fi].widgets[wi];
        let (mut order, mut pages) = (Vec::new(), BTreeMap::new());
        for (page, mut here) in by_page {
            here.sort_by_key(|x| {
                let w = widget(x);
                ((w.bbox[1] / 4.0) as i64, (w.bbox[0] * 10.0) as i64)
            });
            // As other readers go through them: the page's tab order.
            let place: HashMap<(u32, u16), usize> = (pdf.tab_order(page).into_iter())
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect();
            here.sort_by_key(|x| place.get(&widget(x).id).copied().unwrap_or(usize::MAX));
            order.extend(here.iter().filter(|x| widget(x).on_screen()));
            pages.insert(page, here.iter().map(|x| widget(x).id).collect());
        }
        self.order = order;
        self.pages = pages;
        self.fields = Some(fields);
        if self.focused().is_none() {
            self.focus = None;
        }
    }

    /// The focused field and widget, as indices.
    fn focused(&self) -> Option<(usize, usize)> {
        let f = self.focus.as_ref()?;
        let fi = self.fields().iter().position(|x| x.name == f.name)?;
        (f.widget < self.fields()[fi].widgets.len()).then_some((fi, f.widget))
    }

    /// The focused field, for the inspector.
    pub fn focused_field(&self) -> Option<&Field> {
        self.focused().map(|(fi, _)| &self.fields()[fi])
    }

    /// The page (zero-based) of the focused field's widget with the keyboard.
    pub fn focused_page(&self) -> Option<usize> {
        let (fi, wi) = self.focused()?;
        Some(self.fields()[fi].widgets[wi].page)
    }

    /// A page the focused field is on that should be brought into view, until it is.
    pub fn scroll_page(&self) -> Option<usize> {
        let (fi, wi) = self.focused().filter(|_| self.scroll)?;
        Some(self.fields()[fi].widgets[wi].page)
    }

    pub fn clear_focus(&mut self) {
        self.focus = None;
    }

    /// What the text box of the field with the keyboard holds, as typed so far.
    pub fn typed_text(&self) -> Option<&str> {
        match &self.focus.as_ref()?.edit {
            Edit::Text { text, .. } => Some(text),
            _ => None,
        }
    }

    /// The field whose text box has the keyboard: its name and widget.
    pub fn typing_in(&self) -> Option<(String, usize)> {
        let f = self.focus.as_ref()?;
        matches!(f.edit, Edit::Text { .. }).then(|| (f.name.clone(), f.widget))
    }

    /// Whether a field that isn't typed in (a checkbox, a button, a list closed) has the
    /// keys, shown by a ring around it.
    pub fn ringed(&self) -> bool {
        self.focused().is_some() && matches!(self.focus.as_ref().map(|f| &f.edit), Some(Edit::Ring))
    }

    /// Give the keyboard back to widget `widget` of the field `name`, as Tab gives it: only
    /// to a widget the page shows.
    pub fn focus_field(&mut self, name: &str, widget: usize) {
        let at = self.fields().iter().position(|f| f.name == name);
        if let Some(fi) = at.filter(|&fi| self.order.contains(&(fi, widget))) {
            self.focus_on(fi, widget, false);
        }
    }

    /// Next field or Previous field (#448): [`Self::step`], the fields read first, as the
    /// typing kept from the field just left changed the document, and so forgot them.
    pub fn step_from(&mut self, pdf: &Pdf, forward: bool) {
        self.load(pdf);
        self.step(forward);
    }

    /// Move the keyboard to the next (or previous) field that can be filled in or pressed,
    /// starting with the first when none has it.
    fn step(&mut self, forward: bool) {
        let fillable: Vec<(usize, usize)> = self
            .order
            .iter()
            .copied()
            .filter(|&(fi, wi)| self.why_not(fi, wi).is_none())
            .collect();
        if fillable.is_empty() {
            return;
        }
        let at = self
            .focused()
            .and_then(|f| fillable.iter().position(|&x| x == f));
        let n = fillable.len();
        let next = match (at, forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, true) => 0,
            (None, false) => n - 1,
        };
        let (fi, wi) = fillable[next];
        self.focus_on(fi, wi, false);
        self.scroll = true;
    }

    /// Give a field the keyboard: a text field opens its text box, a choice its options
    /// when `open`, anything else gets a ring.
    fn focus_on(&mut self, fi: usize, wi: usize, open: bool) {
        let f = &self.fields()[fi];
        let edit = match (&f.kind, &f.value) {
            (FieldKind::Text { .. }, FieldValue::Text(t)) => Edit::Text {
                text: t.clone(),
                original: t.clone(),
                fresh: true,
                back: false,
                set: OnceCell::new(),
                note: None,
            },
            (FieldKind::Choice { .. }, v) if open => {
                let typed = matches!(
                    f.kind,
                    FieldKind::Choice {
                        combo: true,
                        editable: true,
                        ..
                    }
                );
                let text = match v {
                    FieldValue::Choice(c) => c.first().cloned().unwrap_or_default(),
                    _ => String::new(),
                };
                // The keyboard starts on the option chosen, else on none, so Down goes to the
                // first; in a drop-down that takes typing, in its box (#449).
                let chosen = (f.options.iter()).position(|(export, _)| *export == text);
                let at = chosen.filter(|_| !typed);
                Edit::Options {
                    original: text.clone(),
                    text,
                    fresh: true,
                    at,
                    moved: true,
                    seek: (String::new(), 0.0),
                }
            }
            _ => Edit::Ring,
        };
        self.focus = Some(Focus {
            name: f.name.clone(),
            widget: wi,
            edit,
        });
    }

    /// Clear the focused field's value, the fields read first, as the typing kept before a
    /// command changed the document, and so forgot them. A text box or drop-down still being
    /// typed in is emptied too, so no typing comes back as it is left (#448).
    pub fn clear_value(&mut self, pdf: &Pdf) -> Option<Action> {
        self.load(pdf);
        let f = self.focused_field()?;
        let v = match f.kind {
            FieldKind::Text { .. } => FieldValue::Text(String::new()),
            FieldKind::Check => FieldValue::Check(false),
            FieldKind::Radio | FieldKind::Choice { .. } => FieldValue::Choice(Vec::new()),
            _ => return None,
        };
        let clear = set(f, v, &self.calc_pages);
        match self.focus.as_mut().map(|f| &mut f.edit) {
            Some(Edit::Text {
                text,
                original,
                note,
                ..
            }) => {
                text.clear();
                original.clear();
                *note = None;
            }
            Some(Edit::Options { text, original, .. }) => {
                text.clear();
                original.clear();
            }
            _ => {}
        }
        Some(clear)
    }

    /// Tab and Shift+Tab pressed while a field has a ring, or a list is open, are the form's,
    /// for [`Self::keys`] or the list to move on with, not egui's: with no widget of its own
    /// focused, egui gives the keyboard to the first or last widget drawn, before the form
    /// sees the key, so the ring stayed put (#401) and the list stayed open (#449). Called at
    /// the start of the frame, before any widget is drawn; nothing while a dialog is open,
    /// whose widgets Tab goes through.
    pub fn hold_tab(&self, ctx: &egui::Context) {
        let tab = ctx.input(|i| i.key_pressed(Key::Tab));
        let free = ctx.memory(|m| m.focused().is_none());
        let edit = self.focus.as_ref().map(|f| &f.edit);
        let listing = self.focused().is_some() && matches!(edit, Some(Edit::Options { .. }));
        if tab && free && (self.ringed() || listing) && !crate::dialogs::any_open(ctx) {
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
    }

    /// Keys for a field with a ring, or Tab to the first field; outside any text box.
    pub fn keys(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        if self.fields().is_empty() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let ring = matches!(self.focus.as_ref().map(|f| &f.edit), Some(Edit::Ring));
        let (tab, back, space, enter, esc) = ctx.input_mut(|i| {
            let back = i.consume_key(egui::Modifiers::SHIFT, Key::Tab);
            let tab = i.consume_key(egui::Modifiers::NONE, Key::Tab);
            let mut take = |k| ring && i.consume_key(egui::Modifiers::NONE, k);
            (
                tab,
                back,
                take(Key::Space),
                take(Key::Enter),
                take(Key::Escape),
            )
        });
        if tab || back {
            self.step(tab);
        }
        let Some((fi, wi)) = self.focused().filter(|_| ring) else {
            return;
        };
        if esc {
            self.focus = None;
        } else if space || enter {
            self.activate(fi, wi, acts);
        }
    }

    /// Whether text typed into a field, or into a drop-down list that takes typing (#441),
    /// isn't kept yet.
    pub fn typing(&self) -> bool {
        self.focused().is_some()
            && matches!(
                &self.focus,
                Some(Focus {
                    edit: Edit::Text { text, original, .. } | Edit::Options { text, original, .. },
                    ..
                }) if text != original
            )
    }

    /// Keep what was typed in the field being left, when the keyboard moves on before its
    /// text box has noticed, or before saving; a drop-down's typing as Enter keeps it
    /// (#441). Returns the value the field had, for [`Self::uncommit`]. Typing the field's
    /// checks refuse isn't kept: its note says why ([`Self::refused`]).
    pub fn commit_typing(&mut self, acts: &mut Vec<Action>) -> Option<String> {
        let (fi, _) = self.focused()?;
        let f = &self.fields.as_ref()?[fi];
        match &mut self.focus.as_mut()?.edit {
            Edit::Text {
                text,
                original,
                note,
                ..
            } => {
                if text == original {
                    return None;
                }
                if let Err(why) = f.scripts.entered(text) {
                    *note = Some(not_kept(&why));
                    // Brought into view, should the page be scrolled away from it.
                    self.scroll = true;
                    return None;
                }
                *note = None;
                let was = std::mem::replace(original, text.clone());
                acts.push(set(f, FieldValue::Text(text.clone()), &self.calc_pages));
                Some(was)
            }
            Edit::Options { text, original, .. } if text != original => {
                let was = std::mem::replace(original, text.clone());
                let value = FieldValue::Choice(vec![text.clone()]);
                acts.push(set(f, value, &self.calc_pages));
                Some(was)
            }
            _ => None,
        }
    }

    /// Whether what is typed in the field with the keyboard is refused by its checks (#232),
    /// so it can't be kept: it stays in the box, with a note under the field saying why.
    pub fn refused(&self) -> bool {
        let (Some((fi, _)), Some(focus)) = (self.focused(), &self.focus) else {
            return false;
        };
        match &focus.edit {
            Edit::Text { text, original, .. } => {
                text != original && self.fields()[fi].scripts.entered(text).is_err()
            }
            _ => false,
        }
    }

    /// The field's typing is still to keep: what [`Self::commit_typing`] queued wasn't
    /// made, and `original` is the value the field has.
    pub fn uncommit(&mut self, original: String) {
        if let Some(Focus {
            edit: Edit::Text { original: o, .. } | Edit::Options { original: o, .. },
            ..
        }) = &mut self.focus
        {
            *o = original;
        }
    }

    /// The change queued for field `name` was made, or refused when not `ok`. Typing its
    /// text box kept as the field was left and then refused goes back into the box, which
    /// takes the keyboard back once the reason has been read (BUG-37).
    pub fn kept(&mut self, name: &str, ok: bool) {
        let Some(l) = self.left.take().filter(|l| !ok && l.name == name) else {
            return;
        };
        self.focus = Some(Focus {
            name: l.name,
            widget: l.widget,
            edit: Edit::Text {
                text: l.text,
                original: l.original,
                fresh: false,
                back: true,
                set: OnceCell::new(),
                note: None,
            },
        });
    }

    /// What a click on (or Space over) a field does. Typing the field being left can't keep
    /// keeps the keyboard there.
    fn activate(&mut self, fi: usize, wi: usize, acts: &mut Vec<Action>) {
        if self.focused() != Some((fi, wi)) {
            self.commit_typing(acts);
            if self.refused() {
                return;
            }
        }
        let f = &self.fields()[fi];
        match (&f.kind, &f.value) {
            (FieldKind::Check, FieldValue::Check(on)) => {
                acts.push(set(f, FieldValue::Check(!on), &self.calc_pages));
                self.focus_on(fi, wi, false);
            }
            (FieldKind::Radio, _) => {
                if let Some(e) = f.widgets[wi].export.clone() {
                    acts.push(set(f, FieldValue::Choice(vec![e]), &self.calc_pages));
                }
                self.focus_on(fi, wi, false);
            }
            (FieldKind::Button, _) => {
                acts.push(Action::PressButton(f.widgets[wi].id));
                self.focus_on(fi, wi, false);
            }
            _ => self.focus_on(fi, wi, true),
        }
    }

    /// Why widget `wi` of field `fi` can't be filled in or pressed, if it can't: a button
    /// that does nothing LimarePDF does says what it would do, or that it does nothing.
    fn why_not(&self, fi: usize, wi: usize) -> Option<String> {
        let f = &self.fields()[fi];
        if self.worked_out(f) {
            return Some("Worked out from other fields".into());
        }
        if f.kind != FieldKind::Button || f.read_only {
            return why_not(f).map(str::to_string);
        }
        let actions = self.actions(f.widgets[wi].id);
        if actions.iter().any(pressed) {
            return None;
        }
        Some(match actions {
            [] if self.xfa_kept => "A button that works only through the form's XFA scripts, \
                                    which only Adobe software runs"
                .into(),
            [] if self.xfa => "A button that worked only through the form's XFA scripts, which \
                               were removed with its XFA part"
                .into(),
            [] => "A button that does nothing".into(),
            _ => self.button_lines(actions).join("\n"),
        })
    }

    /// Whether LimarePDF works `f` out from other fields, as the form asks, so that what is
    /// typed in it would be replaced (#232): not when its calculation starts from what is
    /// typed, as one that rounds it does.
    fn worked_out(&self, f: &Field) -> bool {
        let done = matches!(self.calc.get(&f.name), Some(None));
        done && (f.scripts.calculate.as_ref()).is_some_and(|c| !c.reads_own(&f.name))
    }

    /// Whether the form works the field named `name` out from others (#232), as last read:
    /// `Some(None)` when LimarePDF does, `Some(Some(why))` when it doesn't.
    pub fn calculated(&self, name: &str) -> Option<Option<&NotDone>> {
        self.calc.get(name).map(Option::as_ref)
    }

    /// Why the field with the keyboard can't be filled in or pressed, if it can't, for the
    /// inspector.
    pub fn focused_why(&self) -> Option<String> {
        let (fi, wi) = self.focused()?;
        self.why_not(fi, wi)
    }

    /// What the button with the keyboard does, a line for each action, when it does
    /// something LimarePDF does: for the inspector.
    pub fn focused_does(&self) -> Option<Vec<String>> {
        let (fi, wi) = self.focused()?;
        let f = &self.fields()[fi];
        let pressable = f.kind == FieldKind::Button && self.why_not(fi, wi).is_none();
        pressable.then(|| self.button_lines(self.actions(f.widgets[wi].id)))
    }

    /// What the push button widget `id` does, as last read.
    fn actions(&self, id: (u32, u16)) -> &[ButtonAction] {
        self.buttons.get(&id).map_or(&[], Vec::as_slice)
    }

    /// What a button's actions do, a line for each, the fields and annotations they show or
    /// hide named.
    fn button_lines(&self, actions: &[ButtonAction]) -> Vec<String> {
        let name = |id| self.widget(id).map(|(f, _)| f.name.clone());
        actions.iter().map(|a| button_line(a, name)).collect()
    }

    /// Tints, focus, text box and options for one page; `k` is the screen size of a point.
    /// When `active` (the tool fills in fields), hovering shows what a field is and a
    /// click fills it in. Returns whether the pointer is over a field, so the tool
    /// leaves the click alone.
    #[allow(clippy::too_many_arguments)]
    pub fn page_ui(
        &mut self,
        ui: &mut egui::Ui,
        pdf: &Pdf,
        page: usize,
        r: Rect,
        k: f32,
        resp: &egui::Response,
        active: bool,
        acts: &mut Vec<Action>,
    ) -> bool {
        self.load(pdf);
        let screen = |b: [f32; 4]| {
            Rect::from_min_max(
                egui::pos2(r.min.x + b[0] * k, r.min.y + b[1] * k),
                egui::pos2(r.min.x + b[2] * k, r.min.y + b[3] * k),
            )
        };
        let here: Vec<(usize, usize, Rect)> = self
            .order
            .iter()
            .filter(|&&(fi, wi)| self.fields()[fi].widgets[wi].page == page)
            .map(|&(fi, wi)| (fi, wi, screen(self.fields()[fi].widgets[wi].bbox)))
            .collect();
        if here.is_empty() {
            return false;
        }
        let painter = ui.painter().clone();
        let accent = ui.visuals().selection.bg_fill;
        let hover = resp.hover_pos();
        let over = hover.and_then(|p| here.iter().rev().find(|w| w.2.contains(p)).copied());
        let focused = self.focused();
        for &(fi, wi, rect) in &here {
            let f = &self.fields()[fi];
            let hovered = active && over.is_some_and(|o| (o.0, o.1) == (fi, wi));
            // A light tint while fields are highlighted (on by default), stronger under the
            // pointer.
            if hovered && self.why_not(fi, wi).is_none() {
                painter.rect_filled(rect, 0.0, accent.gamma_multiply(0.25));
            } else if self.highlight {
                painter.rect_filled(rect, 0.0, accent.gamma_multiply(0.15));
            }
            if self.highlight && f.required {
                painter.rect_stroke(rect, 0.0, Stroke::new(1.0, REQUIRED), StrokeKind::Outside);
            }
            // A field the form works out that LimarePDF doesn't: a dashed outline, always.
            if let Some(Some(_)) = self.calculated(&f.name) {
                let warn = Stroke::new(1.5, ui.visuals().warn_fg_color);
                let r = rect.expand(1.5);
                let [lt, rt] = [r.left_top(), r.right_top()];
                let [rb, lb] = [r.right_bottom(), r.left_bottom()];
                let ring = [lt, rt, rb, lb, lt];
                painter.extend(egui::Shape::dashed_line(&ring, warn, 4.0, 3.0));
            }
            if focused == Some((fi, wi)) {
                if self.scroll {
                    ui.scroll_to_rect(rect.expand(24.0), Some(egui::Align::Center));
                    self.scroll = false;
                }
                let ring = Stroke::new(2.0, ui.visuals().selection.stroke.color);
                painter.rect_stroke(rect, 0.0, ring, StrokeKind::Outside);
            }
        }
        if let Some((fi, wi)) = focused.filter(|f| here.iter().any(|h| (h.0, h.1) == *f)) {
            let rect = screen(self.fields()[fi].widgets[wi].bbox);
            self.text_box(ui, pdf, fi, rect, k, acts);
            self.options(ui, fi, rect, acts);
        }
        let Some((fi, wi, _)) = over.filter(|_| active) else {
            // A click away from the fields lets go of one with a ring.
            let ring = matches!(self.focus.as_ref().map(|f| &f.edit), Some(Edit::Ring));
            if active && ring && resp.clicked() {
                self.focus = None;
            }
            return false;
        };
        let f = &self.fields()[fi];
        // An empty signature field: a click signs in it with the Sign tool. Any other
        // signature field holds a digital signature: a click shows its details.
        let sign_box = (f.kind == FieldKind::Signature)
            .then(|| f.widgets[wi].bbox)
            .filter(|b| pdf.empty_signature_boxes(page).contains(b));
        let signed = f.kind == FieldKind::Signature && sign_box.is_none();
        let why = self.why_not(fi, wi);
        let tip = match &why {
            _ if signed => format!(
                "{}\nA digital signature: click to see who signed and whether it is valid",
                label(f)
            ),
            Some(why) => format!("{}\n{why}", label(f)),
            // A button says what pressing it does.
            None if f.kind == FieldKind::Button => {
                let does = self.button_lines(self.actions(f.widgets[wi].id));
                format!("{}\n{}", label(f), does.join("\n"))
            }
            None => label(f),
        };
        let tip = match self.calculated(&f.name) {
            Some(Some(not_done)) => format!("{tip}\n{}", not_worked_out(not_done)),
            _ => tip,
        };
        if why.is_none() {
            let icon = match f.kind {
                FieldKind::Text { .. } => CursorIcon::Text,
                _ => CursorIcon::PointingHand,
            };
            ui.ctx().set_cursor_icon(icon);
        }
        if sign_box.is_some() || signed {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        resp.clone().on_hover_text_at_pointer(tip);
        if resp.clicked() {
            if let Some(b) = sign_box {
                acts.push(Action::SignHere(page, b));
            } else if signed {
                acts.push(Action::SignatureDetails(f.name.clone()));
            } else if why.is_none() {
                self.activate(fi, wi, acts);
            }
        }
        true
    }

    /// The text box over a text field of `pdf` being typed in, its value drawn in the font it
    /// is written in, the words that lacks in the fonts core writes them in; a multi-line
    /// field's on the lines core breaks it into, where it writes them in the field. Its words
    /// spelt wrongly are marked unless the form says not to check them; one that doesn't
    /// scroll takes no more than fits in it, saying when it is full (#427).
    fn text_box(
        &mut self,
        ui: &mut egui::Ui,
        pdf: &Pdf,
        fi: usize,
        rect: Rect,
        k: f32,
        acts: &mut Vec<Action>,
    ) {
        let lang = pdf.language();
        let lang = lang.as_deref();
        let f = &self.fields()[fi];
        let FieldKind::Text {
            multiline,
            password,
            comb,
            max_len,
            spelling,
            scrolls,
        } = f.kind
        else {
            return;
        };
        let spelling = spelling && !password;
        // A comb field's limit is its boxes'.
        let fills = !scrolls && !comb;
        let field = f.clone();
        let Some(Focus {
            widget,
            edit:
                Edit::Text {
                    text,
                    original,
                    fresh,
                    back,
                    set: setting,
                    note,
                },
            ..
        }) = &mut self.focus
        else {
            return;
        };
        let id = self.scope.with(("field-text", &field.name, *widget));
        // What was there before this frame's typing, and where the cursor was, to go back to
        // when the field's checks refuse it.
        let before = text.clone();
        let state_before = egui::TextEdit::load_state(ui.ctx(), id);
        // How the field is written: to lay several lines out as they will be, one line in the
        // size its widget writes it in, and to measure what a field that doesn't scroll takes.
        let setting = (setting.get_or_init(|| {
            let w = field.widgets.get(*widget)?;
            pdf.field_setting(&field.name, w.id).map(Box::new)
        }))
        .as_deref();
        let full = setting.filter(|_| fills);
        let written = setting.map_or(field.text_size, BoxSetting::size);
        let setting = setting.filter(|_| multiline);
        // In the field's font, as its value is written, not the interface's; a password's
        // dots in the interface's.
        let font = field.font;
        let color = egui::Visuals::light().text_color();
        let set_in = |ctx: &egui::Context, s: &BoxSetting, t: &str| {
            crate::page_text::set_in_box(ctx, s, t, font, k, color, lang)
        };
        let now = setting.as_ref().map(|s| set_in(ui.ctx(), s, text));
        // One line in the size its widget is written in, so typing looks like the result (a
        // field's own size may differ, #427); a field that fits its text to the box gets about
        // what that gives.
        let size = match &now {
            Some(now) => now.px,
            None if written > 0.0 => (written * k).clamp(8.0, 48.0),
            None => (rect.height() * 0.6).min(12.0 * k).clamp(8.0, 48.0),
        };
        let mut layouter = |ui: &egui::Ui, t: &dyn egui::TextBuffer, _: f32| match (setting, &now) {
            (Some(_), Some(now)) if t.as_str() == now.galley.text() => now.galley.clone(),
            (Some(s), _) => set_in(ui.ctx(), s, t.as_str()).galley,
            (None, _) => {
                let t = t.as_str();
                crate::page_text::boxed_galley(ui.ctx(), t, font, size, color, None, lang).0
            }
        };
        if spelling {
            crate::spell::apply(ui.ctx(), id, text);
        }
        // A multi-line box would otherwise be four rows high, whatever the field's size.
        let held = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range());
        let mut buffer = crate::page_text::Clusters(text);
        let mut te = if multiline {
            egui::TextEdit::multiline(&mut buffer)
                .desired_rows(1)
                .min_size(rect.size())
        } else {
            egui::TextEdit::singleline(&mut buffer)
        }
        .id(id)
        .font(egui::FontId::proportional(size))
        .desired_width(rect.width())
        .margin(now.as_ref().map_or(egui::Margin::same(2), |now| now.margin))
        .password(password);
        if let Some(n) = max_len {
            te = te.char_limit(n);
        }
        if !password {
            te = te.layouter(&mut layouter);
        }
        // One line where its form aligns it, as it is written (PB-59); a multi-line field's
        // lines are placed in its layout, and a comb field's characters have a cell each.
        if !multiline && !comb {
            let along = match field.widgets.get(*widget).map(|w| w.align) {
                Some(TextAlign::Centre) => egui::Align::Center,
                Some(TextAlign::Right) => egui::Align::Max,
                _ => egui::Align::Min,
            };
            te = te.align(egui::Align2([along, egui::Align::Min]));
        }
        // Tab and Shift+Tab go to the form's next field or the one before, not to egui's next
        // widget (PB-39), which a field with a ring can't take the keys back from; egui goes
        // back a frame late, too, when Shift+Tab is gone. Taken here, too, so that `keys`
        // doesn't move on a second field.
        let (tab, shift) = match ui.memory(|m| m.has_focus(id)) {
            true => ui.input_mut(|i| {
                let shift = i.consume_key(egui::Modifiers::SHIFT, Key::Tab);
                (
                    shift || i.consume_key(egui::Modifiers::NONE, Key::Tab),
                    shift,
                )
            }),
            false => (false, false),
        };
        if tab {
            ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
        // Light colours in either theme: the box sits on the paper.
        let theme = ui.visuals().clone();
        *ui.visuals_mut() = egui::Visuals::light();
        // As `Ui::put` lays it out, keeping the output for the spelling marks.
        let layout = egui::Layout::centered_and_justified(egui::Direction::TopDown);
        let at = egui::UiBuilder::new().max_rect(rect).layout(layout);
        let shown = ui.scope_builder(at, |ui| te.show(ui)).inner;
        // Each change checked as the field's keystroke script checks it (#232): one it
        // refuses is taken back, the note saying why.
        let mut taken_back = false;
        if *text != before {
            match field.scripts.typing(&before, text) {
                Ok(t) => {
                    *text = t;
                    *note = None;
                    // What doesn't fit in a field that doesn't scroll isn't taken (#427, Q1
                    // A): as much of what was put in as fits, the caret after it.
                    let cut = full.and_then(|s| what_fits(s, &before, text, password, lang));
                    if let Some((t, caret)) = cut {
                        *text = t;
                        crate::page_text::select(ui.ctx(), id, (caret, caret));
                        *note = Some(refusal("is full"));
                        taken_back = true;
                        ui.ctx().request_repaint();
                    }
                }
                Err(why) => {
                    *text = before;
                    if let Some(s) = state_before {
                        s.store(ui.ctx(), id);
                    }
                    *note = Some(refusal(&why));
                    taken_back = true;
                    ui.ctx().request_repaint();
                }
            }
        }
        crate::page_text::snap_to_clusters(ui.ctx(), id, text, held);
        // (The box drew the typing taken back: marked next frame.)
        if spelling && !taken_back {
            crate::spell::marks(ui, id, &shown, text);
        }
        let out = shown.response.response;
        crate::spell::menu_on(&out, id);
        if let Some(note) = note.as_deref() {
            show_note(ui, id, rect, note);
        }
        *ui.visuals_mut() = theme;
        if *fresh {
            out.request_focus();
            *fresh = false;
            return;
        }
        let dialog = crate::dialogs::any_open(ui.ctx());
        if *back && !dialog {
            crate::page_text::hand_back(ui.ctx(), id);
            *back = false;
            return;
        }
        if tab {
            out.surrender_focus();
        } else if !out.lost_focus() {
            return;
        }
        // A dialog took the keyboard (a command's question, or why the typing couldn't be
        // kept): the typing stays until it closes.
        if dialog {
            *back = true;
            return;
        }
        // Esc, like Enter or a click away, keeps what was typed; typing the field's checks
        // refuse stays in the box, which keeps the keyboard, the note saying why, and Esc
        // puts back what the field held (#232).
        if text != original {
            if let Err(why) = field.scripts.entered(text) {
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.focus = None;
                    return;
                }
                *note = Some(not_kept(&why));
                out.request_focus();
                return;
            }
            self.left = Some(Left {
                name: field.name.clone(),
                widget: *widget,
                text: text.clone(),
                original: std::mem::replace(original, text.clone()),
            });
            let value = FieldValue::Text(text.clone());
            acts.push(set(&field, value, &self.calc_pages));
        }
        if tab {
            self.step(!shift);
        } else if keeps_place(ui) {
            if let Some(focus) = &mut self.focus {
                focus.edit = Edit::Ring;
            }
        } else {
            self.focus = None;
        }
    }

    /// A choice's options in a list below the field. A click on one chooses it; in a
    /// multi-select list it adds or removes it, and the list stays open until a click
    /// outside it, Esc or Enter. A drop-down that takes typing has a box above them, its
    /// words spelt wrongly marked as a text field's are, unless the form says not to (#427).
    fn options(&mut self, ui: &mut egui::Ui, fi: usize, rect: Rect, acts: &mut Vec<Action>) {
        let f = self.fields()[fi].clone();
        let FieldKind::Choice {
            combo,
            editable,
            multi,
            spelling,
        } = f.kind
        else {
            return;
        };
        let typed = self.scope.with(("field-typed", &f.name));
        let Some(Focus {
            edit:
                Edit::Options {
                    text,
                    original,
                    fresh,
                    at,
                    moved,
                    seek,
                },
            ..
        }) = &mut self.focus
        else {
            return;
        };
        let chosen = match &f.value {
            FieldValue::Choice(c) => c.clone(),
            _ => Vec::new(),
        };
        // A multi-select list's choices with `export` ticked or unticked.
        let toggled = |export: &String| {
            let mut c = chosen.clone();
            match c.contains(export) {
                true => c.retain(|x| x != export),
                false => c.push(export.clone()),
            }
            c
        };
        let mut pick: Option<Vec<String>> = None;
        // Tab or Shift+Tab: on to the form's next field, or the one before.
        let mut tab: Option<bool> = None;
        let mut close = false;
        let (n, typing) = (f.options.len(), combo && editable);
        // The list's keys (#449), while the keyboard is in it (in its box or on an option, or
        // nowhere, as when it was opened by a click).
        let in_box = ui.memory(|m| m.has_focus(typed));
        let focused = ui.memory(|m| m.focused());
        let ours = focused.is_none_or(|id| id == typed || self.option_ids.contains(&id));
        let (mut to_box, mut esc) = (false, false);
        if !*fresh && ours && !crate::dialogs::any_open(ui.ctx()) {
            let keys = list_keys(ui, in_box);
            esc = keys.esc;
            let last = n.saturating_sub(1);
            let step = |k: usize| Some(k.min(last));
            let to = match *at {
                _ if n == 0 => None,
                // From the box down into the options; Up stays in the box.
                None if in_box => keys.down.then_some(0),
                None if keys.down || keys.home => Some(0),
                None if keys.up || keys.end => Some(last),
                None => None,
                Some(0) if keys.up && typing => {
                    to_box = true;
                    None
                }
                Some(i) if keys.up => i.checked_sub(1).or(Some(0)),
                Some(i) if keys.down => step(i + 1),
                Some(_) if keys.home => Some(0),
                Some(_) if keys.end => Some(last),
                Some(i) => Some(i),
            };
            if to != *at || to_box {
                *at = to;
                *moved = true;
            }
            // Letters typed together go to the option starting with them (not in the box,
            // where they are typing).
            if !keys.letters.is_empty() && n > 0 {
                let now = ui.input(|i| i.time);
                if now - seek.1 > 1.0 {
                    seek.0.clear();
                }
                seek.0.push_str(&keys.letters.to_lowercase());
                seek.1 = now;
                if let Some(i) = seek_option(&f.options, *at, &seek.0) {
                    *at = Some(i);
                    *moved = true;
                }
            }
            let export = (*at).and_then(|i| f.options.get(i)).map(|(e, _)| e);
            match export {
                Some(e) if multi && keys.space => pick = Some(toggled(e)),
                Some(e) if !multi && (keys.space || keys.enter) => pick = Some(vec![e.clone()]),
                // Tab takes the option the keys went to, as a browser's list does.
                Some(e) if !multi && keys.tab.is_some() => pick = Some(vec![e.clone()]),
                _ => {}
            }
            // Enter closes a multi-select list, or a list with no option chosen by the keys.
            close |= keys.enter && (multi || export.is_none()) && !in_box;
            tab = keys.tab;
        }
        let mut ids = Vec::with_capacity(n);
        // One option is lit: the one with the keyboard, moved to by the keys or the pointer;
        // the pointer resting on another doesn't light it too (#449).
        let keyed = focused.is_some_and(|id| self.option_ids.contains(&id));
        let pointer_moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        // Under the field, or over it when there is room only there, as covering the field
        // hides what the list is for (#449). Its height as last drawn, or as it will be.
        let id = self.scope.with(("field-options", &f.name));
        let s = ui.spacing();
        let row = s.interact_size.y + s.item_spacing.y;
        let rows = (n as f32 * row).min(240.0) + if typing { row } else { 0.0 };
        let guess = rows + s.menu_margin.sum().y;
        let height = (ui.ctx().memory(|m| m.area_rect(id))).map_or(guess, |r| r.height());
        let screen = ui.ctx().content_rect();
        let (below, above) = (screen.bottom() - rect.bottom(), rect.top() - screen.top());
        let (pivot, anchor) = match below < height && above > below {
            true => (egui::Align2::LEFT_BOTTOM, rect.left_top()),
            false => (egui::Align2::LEFT_TOP, rect.left_bottom()),
        };
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(anchor)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(rect.width().max(120.0));
                    if typing {
                        if spelling {
                            crate::spell::apply(ui.ctx(), typed, text);
                        }
                        let shown = egui::TextEdit::singleline(text).id(typed).show(ui);
                        if spelling {
                            crate::spell::marks(ui, typed, &shown, text);
                        }
                        let r = shown.response.response;
                        crate::spell::menu_on(&r, typed);
                        if *fresh || to_box {
                            r.request_focus();
                        }
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            pick = Some(vec![text.clone()]);
                        }
                    }
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .show(ui, |ui| {
                            if keyed {
                                let w = &mut ui.visuals_mut().widgets;
                                w.hovered = w.inactive;
                                w.hovered.weak_bg_fill = egui::Color32::TRANSPARENT;
                                w.hovered.bg_stroke = egui::Stroke::NONE;
                            }
                            for (i, (export, shown)) in f.options.iter().enumerate() {
                                let on = chosen.contains(export);
                                let r = ui.add(egui::Button::selectable(on, shown));
                                ids.push(r.id);
                                // The option with the keyboard has egui's, so it is shown
                                // and screen readers read it.
                                if *moved && *at == Some(i) {
                                    r.request_focus();
                                    r.scroll_to_me(None);
                                } else if pointer_moved && !in_box && r.hovered() && *at != Some(i)
                                {
                                    // The pointer moved onto it: the keys go on from it, and
                                    // Enter takes it, as in a browser's list; not from the
                                    // box, whose typing keeps the keys.
                                    *at = Some(i);
                                    r.request_focus();
                                }
                                if r.clicked() {
                                    *at = Some(i);
                                    pick = Some(match multi {
                                        true => toggled(export),
                                        false => vec![export.clone()],
                                    });
                                }
                            }
                        });
                });
            });
        *moved = false;
        let first = std::mem::take(fresh);
        let away = !first && area.response.clicked_elsewhere();
        if away || esc || tab.is_some() {
            close = true;
        }
        // What is typed is kept on leaving the list by Tab or a click outside it, as Enter
        // keeps it and as a text field keeps its typing; Esc alone puts back the value the
        // field had (#441).
        if (away || tab.is_some()) && pick.is_none() && text != original {
            pick = Some(vec![text.clone()]);
        }
        if let Some(c) = pick {
            if c != chosen {
                acts.push(set(&f, FieldValue::Choice(c), &self.calc_pages));
            }
            close |= !multi;
        }
        if close {
            if let Some(focus) = &mut self.focus {
                focus.edit = Edit::Ring;
            }
            // The keyboard leaves the list with it, for the ring's keys.
            let ours = |id: &egui::Id| *id == typed || ids.contains(id);
            if let Some(id) = ui.memory(|m| m.focused()).filter(ours) {
                ui.memory_mut(|m| m.surrender_focus(id));
            }
            ids.clear();
        }
        self.option_ids = ids;
        if let Some(forward) = tab {
            self.step(forward);
        }
    }
}

/// The keys an open list takes (#449), taken before its options are drawn, so that an
/// option with egui's keyboard doesn't take Space or Enter as a click, nor egui an arrow or
/// Tab to move its keyboard elsewhere, and Esc closes the list alone, the field keeping its
/// ring. In the box of a drop-down that takes typing, only the arrows, Tab and Esc: the rest
/// are its typing's.
#[derive(Default)]
struct ListKeys {
    up: bool,
    down: bool,
    home: bool,
    end: bool,
    space: bool,
    enter: bool,
    esc: bool,
    /// Tab (true) or Shift+Tab.
    tab: Option<bool>,
    letters: String,
}

fn list_keys(ui: &mut egui::Ui, in_box: bool) -> ListKeys {
    let none = egui::Modifiers::NONE;
    let keys = ui.input_mut(|i| {
        let mut k = ListKeys {
            up: i.consume_key(none, Key::ArrowUp),
            down: i.consume_key(none, Key::ArrowDown),
            esc: i.consume_key(none, Key::Escape),
            ..ListKeys::default()
        };
        let back = i.consume_key(egui::Modifiers::SHIFT, Key::Tab);
        let on = i.consume_key(none, Key::Tab);
        k.tab = (back || on).then_some(!back);
        if !in_box {
            k.home = i.consume_key(none, Key::Home);
            k.end = i.consume_key(none, Key::End);
            k.space = i.consume_key(none, Key::Space);
            k.enter = i.consume_key(none, Key::Enter);
            i.events.retain(|e| match e {
                egui::Event::Text(t) => {
                    k.letters.extend(t.chars().filter(|c| !c.is_whitespace()));
                    false
                }
                _ => true,
            });
        }
        k
    });
    if keys.up || keys.down || keys.tab.is_some() {
        ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    keys
}

/// The option that typing `seek` goes to from the one with the keyboard (#449), as a
/// browser's list does: a letter, or the same one again, the next option starting with it,
/// round from the last; letters typed together the first from there starting with them all.
fn seek_option(options: &[(String, String)], at: Option<usize>, seek: &str) -> Option<usize> {
    let n = options.len();
    let mut chars = seek.chars();
    let first = chars.next()?;
    let one = chars.all(|c| c == first);
    let needle = if one { &seek[..first.len_utf8()] } else { seek };
    let from = at.map_or(0, |a| a + usize::from(one));
    let starts = |i: usize| options[i].1.to_lowercase().starts_with(needle);
    (0..n).map(|k| (from + k) % n).find(|&i| starts(i))
}

/// Whether a field whose text box `ui` (the pages') has just lost the keyboard keeps its
/// place, with a ring as a checkbox has (#448): left by Enter, by a click outside the pages
/// (the band, a menu, the inspector, a side view) or by a command taking the keyboard, Tab
/// and the field commands go on from it; Esc, or a click on the pages, lets go of it. Enter
/// is taken, or the ring would open the box again at once.
fn keeps_place(ui: &mut egui::Ui) -> bool {
    let (esc, click) = ui.input_mut(|i| {
        i.consume_key(egui::Modifiers::NONE, Key::Enter);
        let p = &i.pointer;
        let clicked = p.any_pressed() || p.any_released() || p.any_click();
        let at = clicked.then(|| p.interact_pos()).flatten();
        (i.key_pressed(Key::Escape), at)
    });
    let layer = ui.layer_id();
    let on_pages =
        click.is_some_and(|p| ui.clip_rect().contains(p) && ui.ctx().layer_id_at(p) == Some(layer));
    !esc && !on_pages
}

/// The change that sets a field, on the pages it is drawn on and `worked`, those of the fields
/// the form works out, which may change with it (#232).
fn set(f: &Field, v: FieldValue, worked: &[usize]) -> Action {
    let mut pages: Vec<usize> = f.widgets.iter().map(|w| w.page).collect();
    pages.extend(worked);
    pages.sort_unstable();
    pages.dedup();
    Action::SetField(pages, f.name.clone(), v)
}

/// What a field the form works out says when LimarePDF doesn't work it out (#232).
pub fn not_worked_out(why: &NotDone) -> String {
    format!(
        "LimarePDF can't work this field out from the others, as the form asks: {}.",
        why.said()
    )
}

/// The note under a field whose keystroke check refused what was typed: `why` as
/// [`limarepdf_core::FieldScripts::typing`] says it.
fn refusal(why: &str) -> String {
    format!("This field {why}.")
}

/// The change from `before` to `after` in a field that doesn't scroll, set as `s` says,
/// cut to what fits (#427): of what was put in, as many characters as readers see them as
/// leave the text fitting, and the caret after them (a character count). `None` when it all
/// fits. What was taken away always is, even from a value already too long (one imported).
/// A password is measured as written, in stars.
fn what_fits(
    s: &BoxSetting,
    before: &str,
    after: &str,
    password: bool,
    lang: Option<&str>,
) -> Option<(String, usize)> {
    use unicode_segmentation::UnicodeSegmentation;
    let fits = |t: &str| match password {
        true => s.fits(&"*".repeat(t.chars().count()), lang),
        false => s.fits(t, lang),
    };
    if fits(after) {
        return None;
    }
    // What changed: between what both start with and what both end with (bytes).
    fn same(a: impl Iterator<Item = char>, b: impl Iterator<Item = char>) -> usize {
        let pairs = a.zip(b).take_while(|(a, b)| a == b);
        pairs.map(|(a, _)| a.len_utf8()).sum()
    }
    let head = same(before.chars(), after.chars());
    let (was, now) = (&before[head..], &after[head..]);
    let tail = same(was.chars().rev(), now.chars().rev());
    let put = &now[..now.len() - tail];
    if put.is_empty() {
        return None;
    }
    let end = &was[was.len() - tail..];
    let pieces: Vec<usize> = put.graphemes(true).map(str::len).collect();
    let upto = |n: usize| pieces[..n].iter().sum::<usize>();
    let with = |n: usize| format!("{}{}{end}", &after[..head], &put[..upto(n)]);
    // All of it doesn't fit; the most that does.
    let (mut fit, mut over) = (0, pieces.len());
    while over - fit > 1 {
        let mid = (fit + over) / 2;
        match fits(&with(mid)) {
            true => fit = mid,
            false => over = mid,
        }
    }
    let caret = after[..head].chars().count() + put[..upto(fit)].chars().count();
    Some((with(fit), caret))
}

/// The note under a field whose checks refused to keep what was typed.
fn not_kept(why: &str) -> String {
    format!("This field {why}. Esc puts back what it held.")
}

/// `note` under the field at `rect`, the text box `id`'s, over the page.
fn show_note(ui: &egui::Ui, id: egui::Id, rect: Rect, note: &str) {
    egui::Area::new(id.with("note"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.left_bottom() + egui::vec2(0.0, 2.0))
        .interactable(false)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(rect.width().max(260.0));
                let text = egui::RichText::new(note).color(ui.visuals().error_fg_color);
                ui.add(egui::Label::new(text).wrap());
            });
        });
}

/// The field's description, or its name, for hovering.
fn label(f: &Field) -> String {
    let mut s = f.tooltip.clone().unwrap_or_else(|| f.name.clone());
    if f.required {
        s.push_str(" (required)");
    }
    s
}

/// What kind of field it is, in the words the inspector shows (#230).
pub fn kind_name(kind: &FieldKind) -> &'static str {
    match *kind {
        FieldKind::Text { password: true, .. } => "Password field",
        FieldKind::Text { comb: true, .. } => "Text field, one character a box",
        FieldKind::Text {
            multiline: true, ..
        } => "Text field, several lines",
        FieldKind::Text { .. } => "Text field",
        FieldKind::Check => "Checkbox",
        FieldKind::Radio => "Radio button",
        FieldKind::Choice {
            combo: true,
            editable: true,
            ..
        } => "Drop-down list you can type in",
        FieldKind::Choice { combo: true, .. } => "Drop-down list",
        FieldKind::Choice { multi: true, .. } => "List box, several choices",
        FieldKind::Choice { .. } => "List box",
        FieldKind::Button => "Button",
        FieldKind::Signature => "Signature field",
    }
}

/// Why a field can't be filled in, if it can't, by its kind; whether a button can be pressed
/// is up to its actions ([`FormUi::why_not`]).
fn why_not(f: &Field) -> Option<&'static str> {
    match f.kind {
        _ if f.read_only => Some("Read-only"),
        FieldKind::Signature => Some(
            "A signature field: click to put your signature in it (a picture of it, not a \
             digital signature)",
        ),
        _ => None,
    }
}

/// Whether pressing a button does action `a`: anything but what LimarePDF doesn't do.
fn pressed(a: &ButtonAction) -> bool {
    !matches!(a, ButtonAction::Unfollowed(_))
}

/// A pressed button's question for the app to ask (#401).
#[derive(Clone, Debug, PartialEq)]
pub enum ButtonAsk {
    /// Fill the form in from a form data file, named as the button names it.
    Import(String),
    /// Send the form somewhere.
    Send(Sending),
}

/// An action a press left undone, for the message saying so: what LimarePDF doesn't do, or a
/// second question, asked one at a time.
pub fn not_done(a: &ButtonAction) -> String {
    match a {
        ButtonAction::Unfollowed(u) => match u {
            Unfollowed::Script => "running a script".into(),
            Unfollowed::File(_) => "opening another file".into(),
            Unfollowed::Program(_) => "running a program".into(),
            Unfollowed::Address(a) => format!("opening {}", display_line(a, 80)),
            Unfollowed::Action(n) => format!("\"{}\"", display_line(n, 40)),
            Unfollowed::Nowhere => "going to a place the document doesn't have".into(),
        },
        ButtonAction::Uri(u) => format!("opening {}", display_line(u, 80)),
        ButtonAction::Print => "printing".into(),
        ButtonAction::SaveAs => "saving as a new file".into(),
        ButtonAction::Import(_) => "importing form data".into(),
        ButtonAction::Send(_) => "sending the form".into(),
        // Always done.
        ButtonAction::Reset(_) | ButtonAction::ShowHide(_) | ButtonAction::Page(_) => String::new(),
    }
}

/// What a button's action does, for its tooltip and the inspector (#401); `widget` names the
/// field an annotation it shows or hides is a widget of, if it is one.
pub fn button_line(a: &ButtonAction, widget: impl Fn((u32, u16)) -> Option<String>) -> String {
    match a {
        ButtonAction::Reset(ResetFields::All) => "Resets the form".into(),
        ButtonAction::Reset(ResetFields::Only(names)) => format!("Resets {}", quoted_list(names)),
        ButtonAction::Reset(ResetFields::AllBut(names)) => {
            format!("Resets the form but {}", quoted_list(names))
        }
        ButtonAction::ShowHide(s) => {
            let mut names = s.fields.clone();
            let mut others = 0;
            for &id in &s.annots {
                match widget(id) {
                    Some(n) if !names.contains(&n) => names.push(n),
                    Some(_) => {}
                    None => others += 1,
                }
            }
            let mut what = match names.len() {
                0 => String::new(),
                1 => format!("the field {}", quoted_list(&names)),
                _ => format!("the fields {}", quoted_list(&names)),
            };
            if others > 0 {
                let more = match others {
                    1 => "an annotation".to_string(),
                    n => format!("{n} annotations"),
                };
                what = match what.is_empty() {
                    true => more,
                    false => format!("{what} and {more}"),
                };
            }
            match (s.hide, what.is_empty()) {
                (_, true) => "Shows or hides nothing".into(),
                (true, false) => format!("Hides {what}"),
                (false, false) => format!("Shows {what}"),
            }
        }
        ButtonAction::Page(n) => format!("Goes to page {}", n + 1),
        ButtonAction::Uri(u) => format!("Opens {}", display_line(u, 300)),
        ButtonAction::Print => "Prints the document".into(),
        ButtonAction::SaveAs => "Saves the document as a new file".into(),
        ButtonAction::Import(f) if f.trim().is_empty() => {
            "Fills in the form from a form data file".into()
        }
        ButtonAction::Import(f) => format!(
            "Fills in the form from a form data file, \"{}\"",
            display_line(f, 80)
        ),
        ButtonAction::Send(s) => format!(
            "Sends {} to {}. LimarePDF doesn't send forms: a click says how to send it",
            sent_said(s.what),
            sent_to(s)
        ),
        ButtonAction::Unfollowed(u) => {
            let named = |what: &str, name: &str| match display_line(name, 80) {
                n if n.is_empty() => format!("{what}, which LimarePDF doesn't do"),
                n => format!("{what} ({n}), which LimarePDF doesn't do"),
            };
            match u {
                Unfollowed::Script => "Runs a script, which LimarePDF doesn't do".into(),
                Unfollowed::File(f) => named("Opens another file", f),
                Unfollowed::Program(p) => named("Runs a program or opens a file", p),
                Unfollowed::Address(a) => format!(
                    "Opens {}, which LimarePDF doesn't do: it opens web and email addresses only",
                    display_line(a, 300)
                ),
                Unfollowed::Action(a) => named("Does something else", a),
                Unfollowed::Nowhere => "Goes to a place this document doesn't have".into(),
            }
        }
    }
}

/// What a send button sends, in words.
pub fn sent_said(what: Sent) -> &'static str {
    match what {
        Sent::Pdf => "the whole form, as a PDF file",
        Sent::Fdf => "the form's answers, as an FDF form data file",
        Sent::Xfdf => "the form's answers, as an XFDF form data file",
        Sent::Html => "the form's answers, as a web page's form sends them",
    }
}

/// Where a send button sends the form, in words: the email address, or the address as the
/// file gives it.
pub fn sent_to(s: &Sending) -> String {
    match s.email() {
        Some(a) => display_line(a, 120),
        None if s.to.trim().is_empty() => "nowhere it names".into(),
        None => display_line(&s.to, 300),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Dictionary, Object, StringFormat};

    fn text(s: &str) -> Object {
        Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
    }

    /// Two pages; each field is its own widget, on the page and at the height (from the
    /// bottom) given.
    fn form(fields: Vec<(usize, i64, Dictionary)>) -> Pdf {
        let mut p = Pdf::new();
        for i in 0..2 {
            p.insert_blank(i, 300.0, 300.0).unwrap();
        }
        let pages = p.page_ids();
        let mut top = Vec::new();
        let mut annots = vec![Vec::new(), Vec::new()];
        for (page, y, mut d) in fields {
            d.set("Type", "Annot");
            d.set("Subtype", "Widget");
            d.set(
                "Rect",
                vec![10.into(), y.into(), 100.into(), (y + 20).into()],
            );
            let id = p.doc.add_object(d);
            top.push(Object::from(id));
            annots[page].push(Object::from(id));
        }
        for (pg, a) in pages.iter().zip(annots) {
            p.doc.get_dictionary_mut(*pg).unwrap().set("Annots", a);
        }
        let f = p.doc.add_object(dictionary! { "Fields" => top });
        p.doc.catalog_mut().unwrap().set("AcroForm", f);
        p
    }

    fn loaded(p: &Pdf) -> FormUi {
        let mut ui = FormUi::default();
        ui.load(p);
        ui
    }

    fn focused_name(ui: &FormUi) -> Option<&str> {
        ui.focused_field().map(|f| f.name.as_str())
    }

    /// #232: a field's change draws again the pages of the fields the form works out, which
    /// change with it; one LimarePDF works out from others can't be typed in, and one it can't
    /// work out can, saying why.
    #[test]
    fn fields_worked_out_are_drawn_again_and_said() {
        let calc = |js: &str| {
            let js = dictionary! { "S" => "JavaScript", "JS" => text(js) };
            dictionary! { "C" => js }
        };
        let sum = "AFSimple_Calculate(\"SUM\", new Array(\"Line\"));";
        let unread = "event.value = util.printf(\"%d\", 1);";
        let tx = |name: &str| dictionary! { "FT" => "Tx", "T" => text(name) };
        let worked = |name: &str, js: &str| {
            let mut d = tx(name);
            d.set("AA", calc(js));
            d
        };
        let mut p = form(vec![
            (0, 200, tx("Line")),
            (1, 200, worked("Total", sum)),
            (1, 150, worked("Age", unread)),
        ]);
        let id = |p: &Pdf, name: &str| {
            let named = |d: &Dictionary| d.get(b"T").ok() == Some(&text(name));
            let found = (p.doc.objects.iter()).find(|(_, o)| o.as_dict().is_ok_and(named));
            Object::from(*found.unwrap().0)
        };
        let co = vec![id(&p, "Total"), id(&p, "Age")];
        let af = p.doc.catalog().unwrap().get(b"AcroForm").unwrap();
        let af = af.as_reference().unwrap();
        p.doc.get_dictionary_mut(af).unwrap().set("CO", co);
        let mut ui = loaded(&p);
        ui.focus_field("Line", 0);
        let Some(Action::SetField(pages, ..)) = ui.clear_value(&p) else {
            panic!("no change");
        };
        assert_eq!(pages, [0, 1]);
        let at = |name: &str| ui.fields().iter().position(|f| f.name == name).unwrap();
        let worked = Some("Worked out from other fields".to_string());
        assert_eq!(ui.why_not(at("Total"), 0), worked);
        assert_eq!(ui.why_not(at("Age"), 0), None);
        assert_eq!(ui.calculated("Total"), Some(None));
        assert_eq!(ui.calculated("Age"), Some(Some(&NotDone::Script)));
        assert_eq!(ui.calculated("Line"), None);
    }

    /// #230: each kind of field, as its flags make it, in the inspector's words.
    #[test]
    fn each_kind_of_field_is_named() {
        let field = |ft: &str, ff: i64| {
            let d = dictionary! { "FT" => ft, "T" => text(&format!("{ft}{ff}")), "Ff" => ff };
            (0, 10, d)
        };
        let mut comb = field("Tx", 1 << 24);
        comb.2.set("MaxLen", 6);
        let p = form(vec![
            field("Tx", 0),
            field("Tx", 1 << 12),
            field("Tx", 1 << 13),
            comb,
            field("Btn", 0),
            field("Btn", 1 << 15),
            field("Btn", 1 << 16),
            field("Ch", 1 << 17),
            field("Ch", (1 << 17) | (1 << 18)),
            field("Ch", 0),
            field("Ch", 1 << 21),
            field("Sig", 0),
        ]);
        let named: Vec<&str> = (p.form_fields().iter())
            .map(|f| kind_name(&f.kind))
            .collect();
        assert_eq!(
            named,
            [
                "Text field",
                "Text field, several lines",
                "Password field",
                "Text field, one character a box",
                "Checkbox",
                "Radio button",
                "Button",
                "Drop-down list",
                "Drop-down list you can type in",
                "List box",
                "List box, several choices",
                "Signature field",
            ]
        );
    }

    #[test]
    fn tab_goes_through_fillable_fields_in_page_order() {
        let p = form(vec![
            (1, 200, dictionary! { "FT" => "Tx", "T" => text("p2") }),
            (0, 100, dictionary! { "FT" => "Tx", "T" => text("low") }),
            (0, 250, dictionary! { "FT" => "Tx", "T" => text("high") }),
            (
                0,
                200,
                dictionary! { "FT" => "Tx", "T" => text("locked"), "Ff" => 1 },
            ),
            (
                0,
                150,
                dictionary! { "FT" => "Btn", "Ff" => 1 << 16, "T" => text("go") },
            ),
        ]);
        let mut ui = loaded(&p);
        let mut seen = Vec::new();
        for _ in 0..4 {
            ui.step(true);
            seen.push(focused_name(&ui).unwrap().to_string());
        }
        // Page 1 in its order, then page 2, then round again; read-only fields and buttons
        // that do nothing are skipped.
        assert_eq!(seen, ["low", "high", "p2", "low"]);
        ui.step(false);
        assert_eq!(focused_name(&ui), Some("p2"));
        assert_eq!(ui.scroll_page(), Some(1));
    }

    /// #401: Tab, a click and Space reach a button that does something, and press it; one
    /// that does nothing LimarePDF does is passed by, saying why: its script, that it does
    /// nothing, or, in a form with an XFA part, that its XFA scripts would.
    #[test]
    fn buttons_that_do_something_are_reached_and_pressed() {
        let button = |name: &str, action: Option<Dictionary>| {
            let mut d = dictionary! { "FT" => "Btn", "Ff" => 1 << 16, "T" => text(name) };
            if let Some(a) = action {
                d.set("A", a);
            }
            d
        };
        let script = dictionary! { "S" => "JavaScript", "JS" => text("app.alert(1);") };
        let print = dictionary! { "S" => "Named", "N" => "Print" };
        let mut p = form(vec![
            (0, 250, tx("name", 0)),
            (0, 200, button("print", Some(print))),
            (0, 150, button("script", Some(script))),
            (0, 100, button("dead", None)),
        ]);
        let mut ui = loaded(&p);
        let mut seen = Vec::new();
        for _ in 0..3 {
            ui.step(true);
            seen.push(focused_name(&ui).unwrap().to_string());
        }
        assert_eq!(seen, ["name", "print", "name"]);
        assert_eq!(ui.why_not(1, 0), None);
        let script_why = "Runs a script, which LimarePDF doesn't do";
        assert_eq!(ui.why_not(2, 0).as_deref(), Some(script_why));
        let dead_why = "A button that does nothing";
        assert_eq!(ui.why_not(3, 0).as_deref(), Some(dead_why));

        // The button with the keyboard says what it does, and Space presses it.
        ui.step(true);
        assert_eq!(focused_name(&ui), Some("print"));
        let does = vec!["Prints the document".to_string()];
        assert_eq!(ui.focused_does(), Some(does));
        assert_eq!(ui.focused_why(), None);
        let print = ui.fields()[1].widgets[0].id;
        let ctx = egui::Context::default();
        let mut acts = Vec::new();
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: vec![key(Key::Space)],
                ..Default::default()
            },
            |eui| ui.keys(eui.ctx(), &mut acts),
        );
        out.textures_delta.clear();
        assert!(matches!(acts.as_slice(), [Action::PressButton(id)] if *id == print));
        acts.clear();
        ui.activate(1, 0, &mut acts);
        assert!(matches!(acts.as_slice(), [Action::PressButton(id)] if *id == print));

        // A form with an XFA part: its buttons with no action of their own work through it.
        let catalog = p.doc.catalog().unwrap();
        let form_id = catalog.get(b"AcroForm").unwrap().as_reference().unwrap();
        let xfa = lopdf::Stream::new(dictionary! {}, b"<xdp/>".to_vec());
        let xfa = p.doc.add_object(xfa);
        p.doc.get_dictionary_mut(form_id).unwrap().set("XFA", xfa);
        let mut ui = loaded(&p);
        let xfa_why = "A button that works only through the form's XFA scripts, which only \
                       Adobe software runs";
        assert_eq!(ui.why_not(3, 0).as_deref(), Some(xfa_why));
        // #236: once a change has taken the XFA part away, its scripts are gone too.
        p.doc.get_dictionary_mut(form_id).unwrap().remove(b"XFA");
        ui.invalidate();
        ui.load(&p);
        let gone = "A button that worked only through the form's XFA scripts, which were \
                    removed with its XFA part";
        assert_eq!(ui.why_not(3, 0).as_deref(), Some(gone));
    }

    /// #231: Tab follows each page's tab order, as other readers do: the page's own list of
    /// fields when it asks for no order, so a field put down after another higher up comes
    /// after it; row by row, top to bottom, when it asks for rows (`/Tabs /R`).
    #[test]
    fn tab_follows_each_pages_tab_order() {
        let mut p = form(vec![
            (0, 100, tx("low", 0)),
            (0, 250, tx("high", 0)),
            (1, 100, tx("p2 low", 0)),
            (1, 250, tx("p2 high", 0)),
        ]);
        let second = p.page_ids()[1];
        p.doc.get_dictionary_mut(second).unwrap().set("Tabs", "R");
        let mut ui = loaded(&p);
        let mut seen = Vec::new();
        for _ in 0..5 {
            ui.step(true);
            seen.push(focused_name(&ui).unwrap().to_string());
        }
        assert_eq!(seen, ["low", "high", "p2 high", "p2 low", "low"]);
    }

    #[test]
    fn clicks_tick_boxes_choose_radios_and_open_text_and_lists() {
        let on = |s: &str| dictionary! { "N" => dictionary! { s => Object::Null, "Off" => Object::Null } };
        let p = form(vec![
            (
                0,
                250,
                dictionary! { "FT" => "Btn", "T" => text("agree"), "AP" => on("Yes") },
            ),
            (
                0,
                200,
                dictionary! { "FT" => "Btn", "Ff" => 1 << 15, "T" => text("r"), "AP" => on("a") },
            ),
            (
                0,
                150,
                dictionary! { "FT" => "Tx", "T" => text("name"), "V" => text("Ann") },
            ),
            (
                0,
                100,
                dictionary! { "FT" => "Ch", "T" => text("pick"), "Opt" => vec![text("x")] },
            ),
        ]);
        let mut ui = loaded(&p);
        let mut acts = Vec::new();
        let at = |ui: &FormUi, name: &str| ui.fields().iter().position(|f| f.name == name).unwrap();

        ui.activate(at(&ui, "agree"), 0, &mut acts);
        ui.activate(at(&ui, "r"), 0, &mut acts);
        let got: Vec<(String, FieldValue)> = acts
            .drain(..)
            .map(|a| match a {
                Action::SetField(pages, name, v) => {
                    assert_eq!(pages, [0]);
                    (name, v)
                }
                _ => panic!("not a field change"),
            })
            .collect();
        assert_eq!(
            got,
            [
                ("agree".to_string(), FieldValue::Check(true)),
                ("r".to_string(), FieldValue::Choice(vec!["a".into()])),
            ]
        );

        // A text field opens its text box with the value; a list opens its options.
        ui.activate(at(&ui, "name"), 0, &mut acts);
        assert!(matches!(
            &ui.focus.as_ref().unwrap().edit,
            Edit::Text { text, .. } if text == "Ann"
        ));
        ui.activate(at(&ui, "pick"), 0, &mut acts);
        assert!(matches!(
            ui.focus.as_ref().unwrap().edit,
            Edit::Options { .. }
        ));
        assert!(acts.is_empty(), "nothing typed, nothing set");

        // Clearing gives the empty value of the field's kind.
        match ui.clear_value(&p) {
            Some(Action::SetField(_, name, v)) => {
                assert_eq!(name, "pick");
                assert_eq!(v, FieldValue::Choice(vec![]));
            }
            _ => panic!("no clear"),
        }
    }

    #[test]
    fn typing_is_kept_when_another_field_is_clicked() {
        let p = form(vec![
            (0, 250, dictionary! { "FT" => "Tx", "T" => text("a") }),
            (0, 200, dictionary! { "FT" => "Tx", "T" => text("b") }),
        ]);
        let mut ui = loaded(&p);
        let mut acts = Vec::new();
        ui.activate(0, 0, &mut acts);
        if let Some(Focus {
            edit: Edit::Text { text, .. },
            ..
        }) = &mut ui.focus
        {
            text.push_str("typed");
        }
        ui.activate(1, 0, &mut acts);
        assert!(matches!(
            acts.as_slice(),
            [Action::SetField(_, name, FieldValue::Text(t))] if name == "a" && t == "typed"
        ));
        assert_eq!(focused_name(&ui), Some("b"));
    }

    #[test]
    fn typing_counts_until_it_is_kept() {
        let p = form(vec![(
            0,
            250,
            dictionary! { "FT" => "Tx", "T" => text("a") },
        )]);
        let mut ui = loaded(&p);
        let mut acts = Vec::new();
        ui.activate(0, 0, &mut acts);
        // In the field, nothing typed yet.
        assert!(!ui.typing());
        if let Some(Focus {
            edit: Edit::Text { text, .. },
            ..
        }) = &mut ui.focus
        {
            text.push_str("typed");
        }
        assert!(ui.typing());
        ui.commit_typing(&mut acts);
        assert!(matches!(
            acts.as_slice(),
            [Action::SetField(_, name, FieldValue::Text(t))] if name == "a" && t == "typed"
        ));
        assert!(!ui.typing(), "still counted once kept");
    }

    /// Draw the open text box or list of field `fi`, over a field at a fixed place, with
    /// `events`; returns the AccessKit tree.
    fn shown(
        ui: &mut FormUi,
        ctx: &egui::Context,
        fi: usize,
        events: Vec<egui::Event>,
        acts: &mut Vec<Action>,
    ) -> egui::accesskit::TreeUpdate {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let rect = Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(90.0, 20.0));
        let mut out = ctx.run_ui(raw, |eui| {
            ui.text_box(eui, &Pdf::new(), fi, rect, 1.0, acts);
            ui.options(eui, fi, rect, acts);
        });
        out.textures_delta.clear();
        out.platform_output.accesskit_update.expect("the widgets")
    }

    fn key(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn click(at: egui::Pos2) -> Vec<egui::Event> {
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        vec![egui::Event::PointerMoved(at), press(true), press(false)]
    }

    #[test]
    fn esc_keeps_what_was_typed_in_a_text_field() {
        let p = form(vec![(
            0,
            250,
            dictionary! { "FT" => "Tx", "T" => text("a") },
        )]);
        let mut ui = loaded(&p);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut acts = Vec::new();
        ui.activate(0, 0, &mut acts);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        let typed = vec![egui::Event::Text("Walrus".into())];
        shown(&mut ui, &ctx, 0, typed, &mut acts);
        assert!(ui.typing() && acts.is_empty());
        shown(&mut ui, &ctx, 0, vec![key(Key::Escape)], &mut acts);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        assert!(matches!(
            acts.as_slice(),
            [Action::SetField(_, name, FieldValue::Text(t))] if name == "a" && t == "Walrus"
        ));
        assert!(!ui.typing());
    }

    /// What is typed in a drop-down list that takes typing counts as typing, as a text
    /// field's does, and is kept when the list is left by Tab, Shift+Tab or a click outside
    /// it, or kept before saving; Esc puts back the value the field had (#441).
    #[test]
    fn a_drop_downs_typing_is_kept_on_leaving_it_but_not_on_esc() {
        let opts = vec![text("Walrus"), text("Seal")];
        let p = form(vec![
            (
                0,
                250,
                dictionary! {
                    "FT" => "Ch", "T" => text("pick"), "Ff" => (1 << 17) | (1 << 18),
                    "Opt" => opts,
                },
            ),
            (0, 200, dictionary! { "FT" => "Tx", "T" => text("b") }),
        ]);
        let mut ui = loaded(&p);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let shift_tab = egui::Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        };
        let away = click(egui::pos2(600.0, 500.0));
        let cases = [
            ("Tab", vec![key(Key::Tab)]),
            ("Shift+Tab", vec![shift_tab]),
            ("a click outside", away),
            ("saving", vec![]),
            ("Esc", vec![key(Key::Escape)]),
        ];
        for (case, leave) in cases {
            let mut acts = Vec::new();
            ui.focus = None;
            ui.activate(0, 0, &mut acts);
            shown(&mut ui, &ctx, 0, vec![], &mut acts);
            shown(&mut ui, &ctx, 0, vec![], &mut acts);
            assert!(!ui.typing(), "{case}: typing before any");
            let typed = vec![egui::Event::Text("Otter".into())];
            shown(&mut ui, &ctx, 0, typed, &mut acts);
            assert!(ui.typing() && acts.is_empty(), "{case}: typing not counted");
            if case == "saving" {
                ui.commit_typing(&mut acts);
            } else {
                shown(&mut ui, &ctx, 0, leave, &mut acts);
                shown(&mut ui, &ctx, 0, vec![], &mut acts);
            }
            let kept = matches!(
                acts.as_slice(),
                [Action::SetField(_, name, FieldValue::Choice(c))]
                    if name == "pick" && c == &["Otter"]
            );
            assert_eq!(kept, case != "Esc", "{case}");
            assert!(!ui.typing(), "{case}: still counted");
            if case.contains("Tab") {
                assert_eq!(focused_name(&ui), Some("b"), "{case}: not moved on");
            }
        }
    }

    /// A text field with Acrobat's standard script `js` as its trigger `trigger` (#232).
    fn scripted(name: &str, trigger: &str, js: &str, value: &str) -> (usize, i64, Dictionary) {
        let action = dictionary! { "S" => "JavaScript", "JS" => text(js) };
        let d = dictionary! {
            "FT" => "Tx", "T" => text(name), "V" => text(value),
            "AA" => dictionary! { trigger => action },
        };
        (0, 250, d)
    }

    fn note(ui: &FormUi) -> Option<&str> {
        match &ui.focus.as_ref()?.edit {
            Edit::Text { note, .. } => note.as_deref(),
            _ => None,
        }
    }

    fn says(tree: &egui::accesskit::TreeUpdate, text: &str) -> bool {
        let has = |n: &egui::accesskit::Node| n.label() == Some(text) || n.value() == Some(text);
        tree.nodes.iter().any(|(_, n)| has(n))
    }

    /// #232: a number field takes digits, its decimal mark and a minus. A change it refuses
    /// is taken back, a note under the field saying why until the next change.
    #[test]
    fn a_number_field_takes_back_what_isnt_part_of_a_number() {
        let js = "AFNumber_Keystroke(2, 0, 0, 0, \"\", true);";
        let p = form(vec![scripted("n", "K", js, "")]);
        let mut ui = loaded(&p);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut acts = Vec::new();
        let typed = |s: &str| vec![egui::Event::Text(s.into())];
        ui.activate(0, 0, &mut acts);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        shown(&mut ui, &ctx, 0, typed("-12"), &mut acts);
        shown(&mut ui, &ctx, 0, typed("a"), &mut acts);
        let said = "This field takes a number, such as 1234.56.";
        assert_eq!((ui.typed_text(), note(&ui)), (Some("-12"), Some(said)));
        // (A new area is measured, unseen, in its first frame.)
        let tree = shown(&mut ui, &ctx, 0, vec![], &mut acts);
        assert!(says(&tree, said), "the note is shown");
        let tree = shown(&mut ui, &ctx, 0, typed(".5"), &mut acts);
        assert_eq!((ui.typed_text(), note(&ui)), (Some("-12.5"), None));
        assert!(!says(&tree, said));
        shown(&mut ui, &ctx, 0, vec![key(Key::Enter)], &mut acts);
        assert!(matches!(
            acts.as_slice(),
            [Action::SetField(_, name, FieldValue::Text(t))] if name == "n" && t == "-12.5"
        ));
    }

    /// #232: a field in capitals has what is typed in capitals.
    #[test]
    fn a_field_in_capitals_is_typed_in_capitals() {
        let js = "event.change = event.change.toUpperCase();";
        let p = form(vec![scripted("c", "K", js, "")]);
        let mut ui = loaded(&p);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut acts = Vec::new();
        ui.activate(0, 0, &mut acts);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        let typed = |s: &str| vec![egui::Event::Text(s.into())];
        shown(&mut ui, &ctx, 0, typed("ab"), &mut acts);
        shown(&mut ui, &ctx, 0, typed("c"), &mut acts);
        assert_eq!(ui.typed_text(), Some("ABC"));
    }

    /// #232: a date its field can't read isn't kept. Leaving the field, by Enter, Tab or a
    /// click on another, the note says why and the field keeps the keyboard; Esc puts back
    /// what it held.
    #[test]
    fn a_value_the_checks_refuse_keeps_the_keyboard_until_esc() {
        let js = "AFDate_KeystrokeEx(\"yyyy/mm/dd\");";
        let mut fields = vec![scripted("d", "K", js, "")];
        fields.push((0, 200, dictionary! { "FT" => "Tx", "T" => text("b") }));
        let p = form(fields);
        let mut ui = loaded(&p);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut acts = Vec::new();
        ui.activate(0, 0, &mut acts);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        // Anything is typed in a date field; it is checked as it is kept.
        let soon = vec![egui::Event::Text("soon".into())];
        shown(&mut ui, &ctx, 0, soon, &mut acts);
        assert_eq!((ui.typed_text(), note(&ui)), (Some("soon"), None));
        for leave in [key(Key::Enter), key(Key::Tab)] {
            shown(&mut ui, &ctx, 0, vec![leave], &mut acts);
            shown(&mut ui, &ctx, 0, vec![], &mut acts);
            let tree = shown(&mut ui, &ctx, 0, vec![], &mut acts);
            assert_eq!(focused_name(&ui), Some("d"));
            assert!(acts.is_empty() && ui.refused());
            let said = note(&ui).expect("a note");
            assert!(
                said.starts_with("This field takes a date written as yyyy/mm/dd, such as ")
                    && said.ends_with(". Esc puts back what it held."),
                "{said}"
            );
            assert!(says(&tree, said), "the note is shown");
            let keyboard = ctx.memory(|m| m.focused()).is_some();
            assert!(keyboard, "the box has the keyboard");
        }
        ui.activate(1, 0, &mut acts);
        assert_eq!(focused_name(&ui), Some("d"));
        assert!(acts.is_empty());
        let mut kept = Vec::new();
        assert_eq!(ui.commit_typing(&mut kept), None);
        assert!(kept.is_empty());

        shown(&mut ui, &ctx, 0, vec![key(Key::Escape)], &mut acts);
        assert!(ui.focus.is_none() && acts.is_empty());
        assert!(!ui.refused() && !ui.typing());
    }

    /// A multi-select list has no Done: each click applies, the list stays open, and a
    /// click outside it, Esc or Enter closes it with the choices kept.
    #[test]
    fn a_multi_select_list_applies_as_clicked_and_closes_without_done() {
        let opts = vec![text("Walrus"), text("Seal"), text("Puffin")];
        let mut p = form(vec![(
            0,
            250,
            dictionary! { "FT" => "Ch", "T" => text("pick"), "Ff" => 1 << 21, "Opt" => opts },
        )]);
        let mut ui = loaded(&p);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut acts = Vec::new();
        let open = |ui: &mut FormUi| {
            ui.focus = None;
            ui.activate(0, 0, &mut Vec::new());
            assert!(matches!(
                ui.focus.as_ref().unwrap().edit,
                Edit::Options { .. }
            ));
        };
        let is_open = |ui: &FormUi| matches!(ui.focus.as_ref().unwrap().edit, Edit::Options { .. });
        let option = |tree: &egui::accesskit::TreeUpdate, name: &str| {
            let (_, n) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
                .unwrap_or_else(|| panic!("no {name}"));
            let b = n.bounds().expect("placed");
            egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0)
        };
        open(&mut ui);
        shown(&mut ui, &ctx, 0, vec![], &mut acts);
        let mut tree = shown(&mut ui, &ctx, 0, vec![], &mut acts);
        assert!(
            !tree.nodes.iter().any(|(_, n)| n.label() == Some("Done")),
            "the list still has Done"
        );
        // Each click applies at once, and the list stays open for the next.
        for (name, want) in [
            ("Walrus", vec!["Walrus"]),
            ("Puffin", vec!["Walrus", "Puffin"]),
        ] {
            let at = option(&tree, name);
            shown(&mut ui, &ctx, 0, click(at), &mut acts);
            let Some(Action::SetField(_, _, v)) = acts.pop() else {
                panic!("{name} not applied");
            };
            let want: Vec<String> = want.into_iter().map(String::from).collect();
            assert_eq!(v, FieldValue::Choice(want));
            assert!(is_open(&ui), "closed by choosing {name}");
            p.set_field("pick", v).unwrap();
            ui.invalidate();
            ui.load(&p);
            tree = shown(&mut ui, &ctx, 0, vec![], &mut acts);
        }
        // Enter, Esc and a click outside each close it, leaving the field's ring and the
        // choices as they are.
        let closers = [
            vec![key(Key::Enter)],
            vec![key(Key::Escape)],
            click(egui::pos2(600.0, 500.0)),
        ];
        for events in closers {
            open(&mut ui);
            shown(&mut ui, &ctx, 0, vec![], &mut acts);
            shown(&mut ui, &ctx, 0, events, &mut acts);
            assert!(matches!(ui.focus.as_ref().unwrap().edit, Edit::Ring));
        }
        assert!(acts.is_empty(), "closing changed the choices");
        assert_eq!(
            ui.fields()[0].value,
            FieldValue::Choice(vec!["Walrus".into(), "Puffin".into()])
        );
    }

    #[test]
    fn focus_survives_the_fields_being_read_again() {
        let p = form(vec![(
            0,
            250,
            dictionary! { "FT" => "Tx", "T" => text("a") },
        )]);
        let mut ui = loaded(&p);
        ui.step(true);
        ui.invalidate();
        ui.load(&p);
        assert_eq!(focused_name(&ui), Some("a"));
    }

    /// The field and widget with the keyboard.
    fn focused_at(ui: &FormUi) -> Option<(&str, usize)> {
        ui.focus.as_ref().map(|f| (f.name.as_str(), f.widget))
    }

    /// Adds to page 1 of `p` the text field "pair": two widgets with the flags `flags`, the
    /// first above the second.
    fn add_pair(p: &mut Pdf, flags: [i64; 2]) {
        let parent = p.doc.new_object_id();
        let mut kids: Vec<Object> = Vec::new();
        for (f, y) in flags.into_iter().zip([150, 50]) {
            let rect = vec![10.into(), y.into(), 100.into(), (y + 20).into()];
            kids.push(Object::from(p.doc.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Widget", "Parent" => parent, "F" => f,
                "Rect" => rect,
            })));
        }
        let field = dictionary! { "FT" => "Tx", "T" => text("pair"), "Kids" => kids.clone() };
        p.doc.objects.insert(parent, Object::Dictionary(field));
        let page = p.page_ids()[0];
        let d = p.doc.get_dictionary_mut(page).unwrap();
        let mut annots = d.get(b"Annots").unwrap().as_array().unwrap().clone();
        annots.extend(kids);
        d.set("Annots", annots);
        let form = p.doc.catalog().unwrap().get(b"AcroForm").unwrap();
        let form = form.as_reference().unwrap();
        let d = p.doc.get_dictionary_mut(form).unwrap();
        let mut top = d.get(b"Fields").unwrap().as_array().unwrap().clone();
        top.push(parent.into());
        d.set("Fields", top);
    }

    /// A text field named `name`, its widget's flags `flags`.
    fn tx(name: &str, flags: i64) -> Dictionary {
        dictionary! { "FT" => "Tx", "T" => text(name), "F" => flags }
    }

    /// A-07: Tab passes by a field the document keeps off screen (NoView, printed or not),
    /// as by a Hidden one, and goes to the widget of a field that is on screen.
    #[test]
    fn tab_passes_by_fields_kept_off_screen() {
        let mut p = form(vec![
            (0, 250, tx("top", 4)),
            (0, 200, tx("off", 32)),
            (0, 175, tx("printed", 36)),
            (0, 125, tx("hidden", 6)),
            (0, 100, dictionary! { "FT" => "Tx", "T" => text("low") }),
        ]);
        add_pair(&mut p, [32, 4]);
        let mut ui = loaded(&p);
        let mut seen = Vec::new();
        for _ in 0..4 {
            ui.step(true);
            let (name, widget) = focused_at(&ui).unwrap();
            seen.push(format!("{name} {widget}"));
        }
        assert_eq!(seen, ["top 0", "low 0", "pair 1", "top 0"]);
    }

    /// A-07: the keyboard isn't given back (F6 to the page) to a field kept off screen, nor
    /// to the widget of a field that is; the same field's widget on screen takes it.
    #[test]
    fn the_keyboard_goes_back_only_to_a_widget_on_screen() {
        let mut p = form(vec![(0, 250, tx("off", 32))]);
        add_pair(&mut p, [32, 4]);
        let mut ui = loaded(&p);
        for (name, widget) in [("off", 0), ("pair", 0)] {
            ui.focus_field(name, widget);
            assert_eq!(focused_at(&ui), None, "{name} {widget}");
        }
        ui.focus_field("pair", 1);
        assert_eq!(focused_at(&ui), Some(("pair", 1)));
    }

    /// Draw page 1 of `p` at a pixel a point from the window's corner, with the tool filling
    /// in fields and `events`: whether the pointer was over a field, and the rectangles
    /// painted.
    fn page_drawn(
        ui: &mut FormUi,
        ctx: &egui::Context,
        p: &Pdf,
        events: Vec<egui::Event>,
        acts: &mut Vec<Action>,
    ) -> (bool, Vec<Rect>) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let r = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 300.0));
        let mut over = false;
        let mut out = ctx.run_ui(raw, |eui| {
            let resp = eui.allocate_rect(r, egui::Sense::click());
            over = ui.page_ui(eui, p, 0, r, 1.0, &resp, true, acts);
        });
        out.textures_delta.clear();
        let painted = (out.shapes.iter())
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(s) => Some(s.rect),
                _ => None,
            })
            .collect();
        (over, painted)
    }

    /// A-07: a field kept off screen isn't tinted, and a click on its place neither opens
    /// it, rings it nor changes it; the field shown above it is tinted and opens.
    #[test]
    fn a_field_kept_off_screen_is_not_tinted_or_opened() {
        let states = dictionary! { "Yes" => Object::Null, "Off" => Object::Null };
        let tick = dictionary! {
            "FT" => "Btn", "T" => text("tick"), "F" => 36, "AP" => dictionary! { "N" => states },
        };
        let p = form(vec![
            (0, 250, tx("shown", 4)),
            (0, 150, tx("off", 32)),
            (0, 100, tick),
        ]);
        let mut ui = loaded(&p);
        ui.highlight = true;
        let ctx = egui::Context::default();
        let mut acts = Vec::new();
        let place = |ui: &FormUi, name: &str| {
            let f = ui.fields().iter().find(|f| f.name == name).unwrap();
            let b = f.widgets[0].bbox;
            Rect::from_min_max(egui::pos2(b[0], b[1]), egui::pos2(b[2], b[3]))
        };
        let shown = place(&ui, "shown");
        let (_, painted) = page_drawn(&mut ui, &ctx, &p, vec![], &mut acts);
        assert!(painted.contains(&shown), "the field shown isn't tinted");
        for name in ["off", "tick"] {
            let r = place(&ui, name);
            assert!(!painted.contains(&r), "{name} is tinted");
            let (over, painted) = page_drawn(&mut ui, &ctx, &p, click(r.center()), &mut acts);
            assert!(!over, "{name}: the pointer counts as over a field");
            assert!(!painted.contains(&r), "{name} is tinted or ringed");
            assert_eq!(focused_name(&ui), None, "{name} took the keyboard");
            assert!(acts.is_empty(), "{name} was changed");
        }
        page_drawn(&mut ui, &ctx, &p, click(shown.center()), &mut acts);
        assert_eq!(focused_name(&ui), Some("shown"));
    }
}
