//! Making form fields on the page (#231). A field tool puts a field down in a box dragged, or
//! of the usual size at a click, and stays on. With it and with the arrow every field is
//! outlined, on screen only, and the selected one framed: moved and resized through the
//! arrow's drag (snapping as objects do), nudged, deleted, locked or unlocked, each an undo
//! step; its name in the inspector, ready to type over when it is new. Core makes each
//! change (`form_make.rs`); filling stays `fields.rs`'.

use super::{
    handle_cursor, handle_pos, norm, Action, Drag, Draw, Editor, Mode, Selection, Snapping, Tool,
};
use crate::dialogs;
use crate::fields;
use crate::icon;
use crate::inspector::{facts, note};
use crate::theme;
use eframe::egui::{self, CursorIcon, Pos2, Rect, Stroke, StrokeKind, Vec2};
use limarepdf_core::{FieldKind, NewField, Pdf};

/// The size (points across and down) of the field a click puts down, as Acrobat's: a line
/// of text, a box to tick, a list showing three options, a signature's room.
pub fn usual_size(kind: NewField) -> (f32, f32) {
    match kind {
        NewField::Text | NewField::Dropdown => (144.0, 22.0),
        NewField::Checkbox | NewField::Radio => (14.0, 14.0),
        NewField::List => (144.0, 66.0),
        NewField::Signature => (180.0, 44.0),
    }
}

/// A form field's widget and the page it is on.
pub(super) type FieldKey = (usize, (u32, u16));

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
}

/// The selected field's name as typed in the inspector, and the name it is kept over: the
/// field's when read, or the one last kept.
pub(super) struct FieldInsp {
    pub key: FieldKey,
    pub name: String,
    pub was: String,
}

/// Where the pointer is on a page this frame and what it did there (page points): over it,
/// a drag begun (where it was pressed), a click; Shift held.
#[derive(Clone, Copy)]
pub(super) struct Pointer {
    pub hover: Option<Pos2>,
    pub begins: Option<Pos2>,
    pub click: Option<Pos2>,
    pub shift: bool,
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
    /// arrow (#231).
    pub fn outlining(&self) -> bool {
        matches!(self.tool, Tool::Select | Tool::Field(_))
    }

    /// Read the selected form field again if the selection or the document changed since; let
    /// it go when it is gone (Undo took it away).
    pub fn sync_field(&mut self, pdf: &Pdf) {
        // A name typed for a field no longer selected is kept, as leaving its box keeps it:
        // a click on the page can select something else before the box sees it left.
        if (self.field_insp.as_ref()).is_some_and(|i| Some(i.key) != self.selection.field()) {
            let rename = self.take_name_change();
            self.actions.extend(rename);
            self.field_insp = None;
        }
        let Some(key) = self.selection.field() else {
            self.field_sel = None;
            return;
        };
        if self.field_sel.as_ref().is_some_and(|f| f.key == key) {
            return;
        }
        self.form.load(pdf);
        let found = (self.form.widget(key.1))
            .filter(|(_, w)| w.page == key.0)
            .map(|(f, w)| (f.name.clone(), f.kind.clone(), w.bbox));
        let Some((name, kind, bbox)) = found else {
            self.selection.clear_field();
            self.field_sel = None;
            return;
        };
        if self.field_fresh.is_some_and(|f| f != key) {
            self.field_fresh = None;
        }
        self.field_sel = Some(FieldSel {
            key,
            name,
            kind,
            bbox,
            locked: pdf.field_properties(key.1).is_ok_and(|p| p.locked),
            fixed: pdf.field_changeable(key.1).err().map(|e| e.to_string()),
        });
    }

    /// The selected form field as last read: whether it is locked, and whether it can be
    /// moved, changed or deleted now.
    pub fn field_state(&self) -> Option<(bool, bool)> {
        let f = self.field_sel.as_ref()?;
        (Some(f.key) == self.selection.field()).then_some((f.locked, f.fixed.is_none()))
    }

    /// The selected form field, if it can be moved, changed or deleted now.
    pub(super) fn changeable_field(&self) -> Option<&FieldSel> {
        let f = self.field_sel.as_ref()?;
        (Some(f.key) == self.selection.field() && f.fixed.is_none()).then_some(f)
    }

    /// A field was made with its tool: it is selected, its name ready to type over.
    pub fn made_field(&mut self, page: usize, id: (u32, u16)) {
        self.selection = Selection::Field { page, id };
        self.field_sel = None;
        self.field_fresh = Some((page, id));
    }

    /// The name typed in the inspector, when it isn't the one it is kept over.
    pub(super) fn typed_name(&self) -> Option<&FieldInsp> {
        self.field_insp.as_ref().filter(|i| i.name != i.was)
    }

    /// The change that gives the field the name typed for it, once: taken, the name is no
    /// longer waiting to be kept. A field that can't change has its box greyed, so nothing
    /// is typed for it.
    pub(super) fn take_name_change(&mut self) -> Option<Action> {
        let i = self.field_insp.as_mut().filter(|i| i.name != i.was)?;
        i.was = i.name.clone();
        let ((page, id), name) = (i.key, &i.name);
        Some(Action::RenameField(page, id, name.clone()))
    }

    /// The name typed for field `id` on `page` was refused (taken, or not allowed): its box
    /// shows the field's name again.
    pub fn name_refused(&mut self, page: usize, id: (u32, u16)) {
        self.field_insp.take_if(|i| i.key == (page, id));
    }

    /// The field whose typed name waits to be kept, and the name it is kept over: what
    /// [`Self::put_back`] restores should the change not be made.
    pub(super) fn name_kept_over(&self) -> Option<(FieldKey, String)> {
        self.typed_name().map(|i| (i.key, i.was.clone()))
    }

    /// The name taken by [`Self::take_name_change`] is waiting to be kept again, its change
    /// not made.
    pub(super) fn name_put_back(&mut self, key: FieldKey, was: String) {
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

    /// The selected form field, if it is on `page`: its widget, its box as it is or being
    /// dragged, and whether it can change (not locked nor signed).
    fn selected_on(&self, page: usize) -> Option<((u32, u16), [f32; 4], bool)> {
        let f = self.field_sel.as_ref().filter(|f| f.key.0 == page)?;
        let id = f.key.1;
        let dragged = (self.drag.as_ref())
            .filter(|d| d.page == page && d.field == Some(id))
            .map(|d| d.cur);
        Some((id, dragged.unwrap_or(f.bbox), f.fixed.is_none()))
    }

    /// The form fields on `page` while a form is made (#231), `k` a point's size on screen:
    /// a press on the selected one's handle resizes it; a press on a field selects it and
    /// moves it, as the arrow moves objects; a click on one selects it (Shift+click does
    /// nothing there). Under a comment, the arrow takes the comment. Returns what it took;
    /// [`Self::draw_fields`] draws them.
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
        let (sel_id, sel_box) = (sel.map(|s| s.0), sel.map(|s| s.1));
        let changes = sel.is_some_and(|s| s.2);
        let handle = |ed: &Self, p: Pos2| {
            let b = sel_box.filter(|_| changes)?;
            ed.handle_hit(b, p, htol)
        };
        let under = |ed: &mut Self, p: Pos2| {
            let comment = ed.tool == Tool::Select && ed.annot_at(pdf, page, p).is_some();
            if comment {
                return None;
            }
            ed.field_at(pdf, page, p)
        };
        if let Some(p) = at.hover.filter(|_| !self.dragging()) {
            if let Some(h) = handle(self, p) {
                ui.ctx().set_cursor_icon(handle_cursor(h));
                took.hover = true;
            } else if let Some((id, _)) = under(self, p) {
                let fixed = sel_id == Some(id) && !changes;
                if !fixed {
                    ui.ctx().set_cursor_icon(CursorIcon::Grab);
                }
                took.tip = (self.form.widget(id))
                    .map(|(f, _)| format!("{}\n{}", f.name, fields::kind_name(&f.kind)));
                took.hover = true;
            }
        }
        let drag = |id: (u32, u16), mode: Mode, start: Pos2, b: [f32; 4]| Drag {
            page,
            id: 0,
            annot: None,
            field: Some(id),
            mode,
            start,
            orig: b,
            cur: b,
            group: Vec::new(),
            snapping: Snapping::default(),
        };
        if let Some(p) = at.begins {
            if let (Some(h), Some(id), Some(b)) = (handle(self, p), sel_id, sel_box) {
                self.drag = Some(drag(id, Mode::Handle(h), p, b));
                took.press = true;
            } else if let Some((id, b)) = under(self, p) {
                self.selection = Selection::Field { page, id };
                let can = match sel_id == Some(id) {
                    true => changes,
                    false => pdf.field_changeable(id).is_ok(),
                };
                if can {
                    self.drag = Some(drag(id, Mode::Move, p, b));
                }
                took.press = true;
            }
        }
        if let Some(p) = at.click {
            if handle(self, p).is_some() {
                took.click = true;
            } else if let Some((id, _)) = under(self, p) {
                if !at.shift {
                    self.selection = Selection::Field { page, id };
                }
                took.click = true;
            }
        }
        took
    }

    /// The form fields on `page` while a form is made, `r` the page on screen and `k` a
    /// point's size there: every field outlined, dashed when it isn't shown on screen; the
    /// selected one, as it is or being dragged, framed with its handles, or with a lock when
    /// it can't change. On screen only: nothing is saved.
    pub(super) fn draw_fields(
        &mut self,
        ui: &egui::Ui,
        pdf: &Pdf,
        page: usize,
        (r, k): (Rect, f32),
    ) {
        self.sync_field(pdf);
        let widgets = self.form.on_page(pdf, page);
        let sel = self.selected_on(page);
        let (sel_id, sel_box) = (sel.map(|s| s.0), sel.map(|s| s.1));
        let changes = sel.is_some_and(|s| s.2);
        let screen = |b: [f32; 4]| {
            let at = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
            Rect::from_min_max(at(b[0], b[1]), at(b[2], b[3]))
        };
        let painter = ui.painter();
        let accent = ui.visuals().selection.stroke.color;
        let line = Stroke::new(1.0, accent.gamma_multiply(0.8));
        for &(id, b, shown) in &widgets {
            if Some(id) == sel_id {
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
        if let Some(b) = sel_box {
            let s = screen(b);
            painter.rect_stroke(s, 0.0, Stroke::new(2.0, accent), StrokeKind::Outside);
            if changes {
                let fill = ui.visuals().extreme_bg_color;
                for h in 0..8 {
                    let (x, y) = handle_pos(b, h);
                    let dot =
                        Rect::from_center_size(screen([x, y, x, y]).center(), Vec2::splat(7.0));
                    painter.rect_filled(dot, 1.0, fill);
                    painter.rect_stroke(dot, 1.0, Stroke::new(1.0, accent), StrokeKind::Inside);
                }
            } else {
                painter.text(
                    s.right_top() + Vec2::new(3.0, -3.0),
                    egui::Align2::LEFT_BOTTOM,
                    icon::LOCK,
                    egui::FontId::new(13.0, theme::icons()),
                    accent,
                );
            }
        }
    }

    /// The field tool for `kind` on `page` (#231), `r` the page on screen and `k` a point's
    /// size there: the fields as [`Self::fields_ui`] has them; elsewhere a drag draws a new
    /// field's box and a click puts one of the usual size down, its top left corner at the
    /// click, kept on the page. A radio button put down while one is selected joins its group
    /// (#231's Q3). `keys`: Shift and Alt held, for a field's move or resize. Returns the
    /// tooltip for the field under the pointer.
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
        keys: (bool, bool),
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
                None => self.drag_to(ui.ctx(), page, to_pt(pos), keys, size),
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

    /// Queue a new field of `kind` in box `rect` on `page`, the name typed for the selected
    /// field kept first: a radio button joins the group of the radio button selected, if one
    /// is, by that name.
    fn put_field(&mut self, page: usize, kind: NewField, rect: [f32; 4]) {
        let selected = self.selection.field();
        let typed = self.typed_name().map(|i| i.name.clone());
        let group = (self.field_sel.as_ref())
            .filter(|f| kind == NewField::Radio && f.kind == FieldKind::Radio)
            .filter(|f| Some(f.key) == selected)
            .map(|f| typed.unwrap_or_else(|| f.name.clone()));
        let rename = self.take_name_change();
        self.actions.extend(rename);
        self.actions.push(Action::NewField(page, kind, rect, group));
    }

    /// The selected form field in the inspector, headed Form field: its name, to type over,
    /// kept on Enter or on leaving the box (Esc lets the field go too), then its kind and
    /// page, and why it can't change when it can't; Delete.
    pub(super) fn field_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(f) = self.field_sel.as_ref() else {
            ui.weak("Nothing selected.");
            return;
        };
        let (key, fixed) = (f.key, f.fixed.clone());
        let page = (self.annot_page.clone()).unwrap_or_else(|| (key.0 + 1).to_string());
        let rows = [
            ("Kind", fields::kind_name(&f.kind).to_string()),
            ("Page", page),
        ];
        if self.field_insp.as_ref().is_none_or(|i| i.key != key) {
            let (name, was) = (f.name.clone(), f.name.clone());
            self.field_insp = Some(FieldInsp { key, name, was });
        }
        let id = self.scope.with(("field-name", key.1));
        let fresh = self.field_fresh == Some(key);
        let Some(insp) = self.field_insp.as_mut() else {
            return;
        };
        ui.label("Name");
        let editable = fixed.is_none();
        let mut out = ui
            .add_enabled_ui(editable, |ui| {
                egui::TextEdit::singleline(&mut insp.name)
                    .id(id)
                    .desired_width(f32::INFINITY)
                    .show(ui)
            })
            .inner;
        let r = out.response.response.clone();
        dialogs::set_name(&r, "Name");
        // New, its name is selected with the keyboard in it, so typing replaces it. (Focus
        // asked for in an earlier frame never shows as gained: all is selected as it's asked.)
        if fresh && editable {
            r.request_focus();
            let all = egui::text::CCursorRange::select_all(&out.galley);
            out.state.cursor.set_char_range(Some(all));
            out.state.store(ui.ctx(), id);
            self.field_fresh = None;
        }
        if r.lost_focus() {
            let rename = self.take_name_change();
            self.actions.extend(rename);
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.selection.clear_field();
            }
        }
        facts(ui, "field-made", &rows);
        if let Some(why) = &fixed {
            note(ui, why);
        }
        let delete = ui.add_enabled_ui(editable, |ui| {
            theme::glyph_button(ui, icon::TRASH, "Delete").clicked()
        });
        if delete.inner {
            self.actions.push(Action::DeleteField(key.0, key.1));
        }
    }
}
