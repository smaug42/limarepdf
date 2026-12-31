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
mod tests;
