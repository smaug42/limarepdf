//! Guides (#242): lines dragged from the rulers onto a page to line things up against,
//! kept with the document ([`limarepdf_core::Pdf::guides`]); a signed document's only while
//! it is open, its pages left as they were signed. The top ruler gives a level guide, the
//! left one an upright guide, put on the page under the pointer where it is let go. Each is
//! drawn across its page in a colour of its own; a drag moves it (a selection's handles
//! there first, then the guide, then the objects under it), with the arrow or the read
//! tool, and letting go off its page or on a ruler removes it, as its right-click menu's
//! Remove guide does. Each add, move or removal is one undo step. While they show, what is
//! moved or resized snaps to them ([`crate::editor::Editor::page_guides`]); hidden, they
//! neither show nor snap, and a guide dragged from a ruler shows them again.

use super::Tab;
use crate::actions::{self, Act, Ctx};
use crate::editor::Tool;
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke};
use limarepdf_core::Guide;

/// Their colour: apart from the magenta snapping lines, the selection's accent and the
/// grid's blue.
pub const COLOUR: Color32 = Color32::from_rgb(0, 160, 150);

/// How near a guide the pointer takes it, either side (screen points).
const NEAR: f32 = 4.0;

/// A guide being dragged: a new one from a ruler (`from` none), or the `from.1`th of page
/// `from.0`'s guides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Drag {
    upright: bool,
    from: Option<(usize, usize)>,
}

/// The guide `upright` at `at` (page points) across page `r`, `k` screen points a point.
fn across(r: Rect, k: f32, upright: bool, at: f32) -> [Pos2; 2] {
    match upright {
        true => [r.left_top(), r.left_bottom()].map(|p| p + egui::vec2(at * k, 0.0)),
        false => [r.left_top(), r.right_top()].map(|p| p + egui::vec2(0.0, at * k)),
    }
}

/// Where on page `r` (page points) the pointer at `p` puts a guide `upright`.
fn place_on(r: Rect, k: f32, upright: bool, p: Pos2) -> f32 {
    match upright {
        true => (p.x - r.left()) / k,
        false => (p.y - r.top()) / k,
    }
}

/// `guides` as a page keeps them: each to a hundredth of a point, the upright ones first,
/// from the left or top, none twice.
fn kept(mut guides: Vec<Guide>) -> Vec<Guide> {
    for g in &mut guides {
        g.at = (g.at * 100.0).round() / 100.0;
    }
    guides.sort_by(|a, b| (b.upright.cmp(&a.upright)).then(a.at.total_cmp(&b.at)));
    guides.dedup();
    guides
}

impl Tab {
    /// The guides on page `i` (0-based): the document's, or a signed document's own.
    pub fn guides(&self, i: usize) -> Vec<Guide> {
        match self.signed {
            true => self.own_guides.get(&i).cloned().unwrap_or_default(),
            false => self.pdf.guides(i).unwrap_or_default(),
        }
    }

    /// Make `guides` page `i`'s, as one undo step, the document changed; a signed
    /// document's kept beside it. The same guides again change nothing.
    pub fn set_guides(&mut self, ctx: &egui::Context, i: usize, guides: Vec<Guide>) -> bool {
        let guides = kept(guides);
        if guides == self.guides(i) {
            return false;
        }
        if self.signed {
            match guides.is_empty() {
                true => self.own_guides.remove(&i),
                false => self.own_guides.insert(i, guides),
            };
            return true;
        }
        self.keep_page_typing(ctx) && self.edit_setting(ctx, None, |p| p.set_guides(i, &guides))
    }

    /// Clear the guides on the page of the guide whose menu it was chosen from, else on the
    /// page being read.
    pub fn clear_page_guides(&mut self, ctx: &egui::Context) {
        let i = self.guide_menu.take().unwrap_or(self.current);
        self.set_guides(ctx, i, Vec::new());
    }

    /// Clear the guides on every page, as one undo step.
    pub fn clear_guides(&mut self, ctx: &egui::Context) {
        if self.signed {
            self.own_guides.clear();
            return;
        }
        let pages = self.pdf.pages_with_guides();
        if !pages.is_empty() && self.keep_page_typing(ctx) {
            self.edit_setting(ctx, None, |p| {
                pages.iter().try_for_each(|&i| p.set_guides(i, &[]))
            });
        }
    }

    /// The guides' part of the command state: whether the page Clear guides on this page
    /// clears has guides, and whether any page has, looked at again once the document has
    /// changed.
    pub(super) fn guides_ctx(&self, c: &mut Ctx) {
        let page = self.guide_menu.unwrap_or(self.current);
        c.page_guides = !self.guides(page).is_empty();
        c.any_guides = match (self.signed, self.guided.get()) {
            (true, _) => !self.own_guides.is_empty(),
            (false, Some((rev, any))) if rev == self.revision => any,
            (false, _) => {
                let any = !self.pdf.pages_with_guides().is_empty();
                self.guided.set(Some((self.revision, any)));
                any
            }
        };
    }

    /// Draw the guides `guides` of page `i`, at `r` on the screen with `k` screen points a
    /// point, and the guide being dragged where it would go on it with the pointer at
    /// `pointer`; not the one being moved where it was.
    pub(super) fn draw_guides(
        &self,
        painter: &egui::Painter,
        (i, r, k): (usize, Rect, f32),
        guides: &[Guide],
        pointer: Option<Pos2>,
    ) {
        let stroke = Stroke::new(1.0, COLOUR);
        let painter = painter.with_clip_rect(painter.clip_rect().intersect(r));
        let moving = self.guide_drag.and_then(|d| d.from);
        for (j, g) in guides.iter().enumerate() {
            if moving != Some((i, j)) {
                painter.line_segment(across(r, k, g.upright, g.at), stroke);
            }
        }
        if let Some((d, p)) = self.guide_drag.zip(pointer) {
            let here = d.from.is_none_or(|(on, _)| on == i);
            if here && r.contains(p) {
                let at = place_on(r, k, d.upright, p);
                painter.line_segment(across(r, k, d.upright, at), stroke);
            }
        }
    }

    /// Take the presses on page `i`'s guides `guides` (drawn at `r`, `k` screen points a
    /// point) after the page has taken its own, so a guide is in front of what is under it:
    /// a drag moves a guide, a right-click opens its menu. Not where the pointer is on a
    /// handle of the selection, which comes first; only with the arrow or the read tool,
    /// while nothing else is dragged and nothing changes the document.
    pub(super) fn guides_ui(
        &mut self,
        ui: &mut egui::Ui,
        base: &Ctx,
        (i, r, k): (usize, Rect, f32),
        guides: &[Guide],
    ) {
        let tool = matches!(self.ed.tool, Tool::Select | Tool::Read);
        let free = !self.ed.dragging() && self.ed.picture_crop().is_none();
        if !(tool && free && !base.held && self.guide_drag.is_none()) {
            return;
        }
        let sense = match self.ed.on_handle {
            true => Sense::hover(),
            false => Sense::click_and_drag(),
        };
        for (j, g) in guides.iter().enumerate() {
            let [a, b] = across(r, k, g.upright, g.at);
            let strip = Rect::from_two_pos(a, b).expand(NEAR).intersect(r);
            let id = ui.scope_id().with(("guide", self.id, i, j));
            let resp = ui.interact(strip, id, sense);
            let name = ["Level guide", "Upright guide"][usize::from(g.upright)];
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, name));
            if resp.hovered() && !self.ed.on_handle {
                ui.ctx().set_cursor_icon(match g.upright {
                    true => CursorIcon::ResizeHorizontal,
                    false => CursorIcon::ResizeVertical,
                });
            }
            if resp.drag_started() {
                self.guide_drag = Some(Drag {
                    upright: g.upright,
                    from: Some((i, j)),
                });
            }
            resp.context_menu(|ui| {
                self.guide_menu = Some(i);
                let mut c = *base;
                self.fill_ctx(&mut c);
                if ui.button("Remove guide").clicked() {
                    let mut kept = guides.to_vec();
                    kept.remove(j);
                    self.set_guides(ui.ctx(), i, kept);
                    ui.close();
                }
                ui.separator();
                actions::guide_menu(ui, &c, &mut self.requested);
            });
        }
    }

    /// A guide dragged from ruler `rulers` (the top's, the left's): level from the top,
    /// upright from the left.
    pub(super) fn ruler_drags(&mut self, rulers: &[egui::Response; 2], base: &Ctx) {
        for (r, upright) in rulers.iter().zip([false, true]) {
            if r.drag_started() && !base.held && self.guide_drag.is_none() {
                self.guide_drag = Some(Drag {
                    upright,
                    from: None,
                });
            }
        }
    }

    /// The guide being dragged, followed and let go: on a page of those `drawn` (with
    /// where each is on the screen), in the pages' view `view`, at `k` screen points a point;
    /// a guide moved only on its own page. Let go anywhere else, a new one is nothing and
    /// one moved is removed. Its place is shown in the units while it is dragged.
    pub(super) fn guide_drag_ui(
        &mut self,
        ui: &egui::Ui,
        base: &Ctx,
        drawn: &[(usize, Rect)],
        (view, k): (Rect, f32),
    ) {
        let Some(d) = self.guide_drag else {
            return;
        };
        let (pointer, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let its = |i: usize| d.from.is_none_or(|(on, _)| on == i);
        let over = pointer.filter(|p| view.contains(*p)).and_then(|p| {
            let (i, r) = drawn.iter().find(|(i, r)| its(*i) && r.contains(p))?;
            Some((*i, place_on(*r, k, d.upright, p)))
        });
        if down {
            ui.ctx().set_cursor_icon(match d.upright {
                true => CursorIcon::ResizeHorizontal,
                false => CursorIcon::ResizeVertical,
            });
            if let (Some((_, at)), Some(p)) = (over, pointer) {
                let text = crate::rulers::length(base.units, at);
                let id = ui.scope_id().with(("guide place", self.id));
                let layer = egui::LayerId::new(egui::Order::Tooltip, id);
                let painter = ui.ctx().layer_painter(layer);
                let font = egui::FontId::proportional(12.0);
                let ink = ui.visuals().strong_text_color();
                let galley = painter.layout_no_wrap(text, font, ink);
                let at = p + egui::vec2(14.0, 14.0);
                let back = Rect::from_min_size(at, galley.size()).expand(3.0);
                let v = ui.visuals();
                painter.rect_filled(back, 3.0, v.window_fill);
                painter.rect_stroke(back, 3.0, v.window_stroke, egui::StrokeKind::Outside);
                painter.galley(at, galley, ink);
            }
            ui.ctx().request_repaint();
            return;
        }
        self.guide_drag = None;
        let ctx = ui.ctx();
        let upright = d.upright;
        match (d.from, over) {
            (Some((i, j)), to) => {
                let mut guides = self.guides(i);
                if j < guides.len() {
                    guides.remove(j);
                }
                if let Some((_, at)) = to {
                    guides.push(Guide { upright, at });
                }
                self.set_guides(ctx, i, guides);
            }
            (None, Some((i, at))) => {
                let mut guides = self.guides(i);
                guides.push(Guide { upright, at });
                self.set_guides(ctx, i, guides);
                if !base.guides {
                    self.requested.push(Act::ToggleGuides);
                }
            }
            (None, None) => {}
        }
    }
}
