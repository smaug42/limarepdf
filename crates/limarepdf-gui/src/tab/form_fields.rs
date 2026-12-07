//! The Form fields view (#231): the form's fields under their pages' names, each page's in the
//! order Tab goes through them, as Acrobat's Fields pane lists them while a form is made. A
//! click selects a field with the arrow and goes to its page; a drag puts it before or after
//! another of its page, one undo step; Order by rows and Order by columns order every page's
//! fields where they are, one undo step for all. While the view is open the fields are
//! outlined and numbered on the pages ([`crate::editor::Editor::numbering`]).

use super::Tab;
use crate::editor::Tool;
use crate::fields;
use crate::icon;
use crate::selection::Selection;
use crate::theme;
use eframe::egui::{self, Pos2, Rect, Sense, Vec2};
use limarepdf_core::{display_line, FieldKind, TabOrder};
use std::collections::HashSet;

/// The space between rows, and the room kept clear of the scroll bar on the right.
const GAP: f32 = 2.0;
const BAR: f32 = 10.0;

type Id = (u32, u16);

/// A tab's Form fields view.
#[derive(Default)]
pub struct FieldList {
    /// The field being dragged: its page and widget.
    drag: Option<(usize, Id)>,
}

/// A row of the list: a page's name, or one of its fields: its place in the page's tab
/// order (from 0), its name (a radio button's with its choice) and its kind.
enum Row {
    Page(usize),
    Field {
        page: usize,
        id: Id,
        at: usize,
        name: String,
        kind: &'static str,
    },
}

/// What the view asks of the tab once drawn.
enum Asked {
    Select(usize, Id),
    /// Put the field at one place of the page's tab order at another.
    Move(usize, usize, usize),
    Order(TabOrder),
}

impl Tab {
    /// The Form fields side tab.
    pub fn show_form_fields(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let pages = self.ed.form.tab_pages(&self.pdf).clone();
        let mut asked = Vec::new();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!pages.is_empty(), |ui| {
                let orders = [
                    (
                        icon::ROWS,
                        "Order by rows",
                        "On every page, Tab goes along each row of fields, the rows top to bottom",
                        TabOrder::Rows,
                    ),
                    (
                        icon::COLUMNS,
                        "Order by columns",
                        "On every page, Tab goes down each column of fields, the columns left to \
                         right",
                        TabOrder::Columns,
                    ),
                ];
                for (glyph, label, tip, by) in orders {
                    let b = theme::glyph_button(ui, glyph, label);
                    if b.on_hover_text(tip).clicked() {
                        asked.push(Asked::Order(by));
                    }
                }
            });
        });
        if pages.is_empty() {
            ui.weak("This document has no form fields.");
        }
        let mut rows = Vec::new();
        for (&page, ids) in &pages {
            rows.push(Row::Page(page));
            for (at, &id) in ids.iter().enumerate() {
                let Some((f, w)) = self.ed.form.widget(id) else {
                    continue;
                };
                let name = match (&f.kind, &w.export) {
                    (FieldKind::Radio, Some(choice)) => format!("{} · {choice}", f.name),
                    _ => f.name.clone(),
                };
                let kind = fields::kind_name(&f.kind);
                rows.push(Row::Field {
                    page,
                    id,
                    at,
                    name: display_line(&name, 200),
                    kind,
                });
            }
        }
        let high = ui.spacing().interact_size.y;
        let pitch = high + GAP;
        let dark = ui.visuals().dark_mode;
        // Every field selected, as several can be (#402).
        let selected = self.ed.selection.clone();
        let dragging = self.field_list.drag;
        let mut drag = dragging;
        let names: Vec<String> = (rows.iter())
            .map(|r| match r {
                Row::Page(p) => format!("Page {}", self.page_name(*p)),
                Row::Field { .. } => String::new(),
            })
            .collect();
        egui::ScrollArea::vertical()
            .id_salt(("form fields", self.id))
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, view| {
                ui.set_min_height(rows.len() as f32 * pitch);
                let (origin, w) = (ui.min_rect().min, ui.available_width());
                let first = (view.min.y / pitch).max(0.0) as usize;
                let last = ((view.max.y / pitch) as usize + 1).min(rows.len());
                let row_rect = |k: usize| {
                    let top = Pos2::new(origin.x, origin.y + k as f32 * pitch);
                    Rect::from_min_size(top, Vec2::new((w - BAR).max(40.0), high))
                };
                for (k, row) in rows.iter().enumerate().take(last).skip(first) {
                    let rect = row_rect(k);
                    let (page, id, at, name, kind) = match row {
                        Row::Page(_) => {
                            let muted = theme::muted(dark);
                            let text = egui::RichText::new(&names[k]).size(12.0).color(muted);
                            ui.put(rect, egui::Label::new(text).truncate());
                            continue;
                        }
                        Row::Field {
                            page,
                            id,
                            at,
                            name,
                            kind,
                        } => (*page, *id, *at, name, *kind),
                    };
                    let rid = egui::Id::unique(("form field", self.id, id));
                    let resp = ui.interact(rect, rid, Sense::CLICK | Sense::DRAG);
                    let on = selected.holds_field(page, id);
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, on, name)
                    });
                    let p = ui.painter();
                    let fill = match on {
                        true => theme::accent_bg(dark),
                        false if resp.hovered() && dragging.is_none() => {
                            ui.visuals().widgets.hovered.weak_bg_fill
                        }
                        false => egui::Color32::TRANSPARENT,
                    };
                    p.rect_filled(rect, 3.0, fill);
                    // Its number as the page shows it, then its name; its kind at the right.
                    let accent = theme::accent(dark);
                    let number = p.layout_no_wrap(
                        (at + 1).to_string(),
                        egui::FontId::proportional(11.0),
                        egui::Color32::WHITE,
                    );
                    let size = number.size() + Vec2::new(6.0, 2.0);
                    let tag = Rect::from_center_size(
                        Pos2::new(rect.min.x + 4.0 + size.x.max(size.y) / 2.0, rect.center().y),
                        Vec2::new(size.x.max(size.y), size.y),
                    );
                    p.rect_filled(tag, 3.0, accent);
                    p.galley(tag.center() - number.size() / 2.0, number, accent);
                    let weak = ui.visuals().weak_text_color();
                    let kind_g = egui::WidgetText::from(kind).into_galley(
                        ui,
                        Some(egui::TextWrapMode::Truncate),
                        rect.width() / 2.0,
                        egui::TextStyle::Small,
                    );
                    let room = rect.max.x - tag.max.x - kind_g.size().x - 16.0;
                    let name_g = egui::WidgetText::from(name.as_str()).into_galley(
                        ui,
                        Some(egui::TextWrapMode::Truncate),
                        room.max(20.0),
                        egui::TextStyle::Button,
                    );
                    let y = |g: &egui::Galley| rect.center().y - g.size().y / 2.0;
                    let at_name = Pos2::new(tag.max.x + 6.0, y(&name_g));
                    let at_kind = Pos2::new(rect.max.x - 4.0 - kind_g.size().x, y(&kind_g));
                    let p = ui.painter();
                    p.galley(at_name, name_g, ui.visuals().text_color());
                    p.galley(at_kind, kind_g, weak);
                    if resp.drag_started() {
                        drag = Some((page, id));
                    }
                    if resp.clicked() {
                        asked.push(Asked::Select(page, id));
                    }
                    if dragging.is_none() {
                        resp.on_hover_text(format!("{name}\n{kind}"));
                    }
                }

                // A drag: where it would go shown as a line between its page's fields; let go
                // there, it goes. Only within its page, whose tab order it is.
                let Some((page, obj)) = dragging else {
                    return;
                };
                let mine: Vec<(usize, usize)> = (rows.iter().enumerate())
                    .filter_map(|(k, r)| match r {
                        Row::Field { page: p, at, .. } if *p == page => Some((k, *at)),
                        _ => None,
                    })
                    .collect();
                let from = (rows.iter()).find_map(|r| match r {
                    // A widget's id is the document's, one page's alone.
                    Row::Field { id, at, .. } if *id == obj => Some(*at),
                    _ => None,
                });
                let (pointer, down, released) = ctx.input(|i| {
                    let p = &i.pointer;
                    (p.interact_pos(), p.any_down(), p.any_released())
                });
                let (Some(&(k0, _)), Some(&(k1, _))) = (mine.first(), mine.last()) else {
                    drag = None;
                    return;
                };
                // The gap between rows nearest the pointer, kept to the page's fields.
                let slot = pointer.map(|p| {
                    let k = ((p.y - origin.y) / pitch + 0.5).floor().max(0.0) as usize;
                    k.clamp(k0, k1 + 1)
                });
                let accent = theme::accent(dark);
                if let Some(k) = slot {
                    let y = origin.y + k as f32 * pitch - GAP / 2.0;
                    let span = egui::Rangef::new(origin.x, origin.x + w - BAR);
                    ui.painter().hline(span, y, egui::Stroke::new(2.0, accent));
                }
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                let clip = ui.clip_rect();
                if let Some(p) = pointer {
                    if p.y < clip.top() + 24.0 {
                        ui.scroll_with_delta(Vec2::new(0.0, 6.0));
                    } else if p.y > clip.bottom() - 24.0 {
                        ui.scroll_with_delta(Vec2::new(0.0, -6.0));
                    }
                }
                ctx.request_repaint();
                if released || !down {
                    drag = None;
                    if let (Some(from), Some(k), true) = (from, slot, released) {
                        // Its place among the others once taken out.
                        let to = k - k0;
                        let to = if to > from { to - 1 } else { to };
                        if to != from {
                            asked.push(Asked::Move(page, from, to));
                        }
                    }
                }
            });
        self.field_list.drag = drag;
        for a in asked {
            match a {
                Asked::Select(page, id) => {
                    if !matches!(self.ed.tool, Tool::Select | Tool::Field(_)) {
                        self.ed.set_tool(Tool::Select);
                    }
                    self.ed.selection = Selection::one_field(page, id);
                    self.go_to(page);
                }
                Asked::Move(page, from, to) => {
                    let Some(mut ids) = pages.get(&page).cloned() else {
                        continue;
                    };
                    let id = ids.remove(from);
                    ids.insert(to, id);
                    self.set_tab_orders(&ctx, &[page], |_, _| ids.clone());
                }
                Asked::Order(by) => {
                    let all: Vec<usize> = pages.keys().copied().collect();
                    self.set_tab_orders(&ctx, &all, |pdf, page| pdf.tab_order_by(page, by));
                }
            }
        }
    }

    /// Give each page of `pages` the tab order `order` gives it, as one undo step. Only the
    /// widgets in the page's list of annotations have a place in it; those of them `order`
    /// leaves out (a widget of no field) keep theirs after the others. The pages aren't
    /// drawn again: the order doesn't show on them.
    fn set_tab_orders(
        &mut self,
        ctx: &egui::Context,
        pages: &[usize],
        order: impl Fn(&limarepdf_core::Pdf, usize) -> Vec<Id>,
    ) {
        let set = self.edit_setting(ctx, None, |pdf| {
            for &page in pages {
                let now = pdf.tab_order(page);
                let own: HashSet<Id> = now.iter().copied().collect();
                let mut ids = order(pdf, page);
                let mut placed = HashSet::new();
                ids.retain(|id| own.contains(id) && placed.insert(*id));
                ids.extend(now.into_iter().filter(|id| !placed.contains(id)));
                pdf.set_tab_order(page, &ids)?;
            }
            Ok(())
        });
        if set {
            self.ed.invalidate();
        }
    }
}
