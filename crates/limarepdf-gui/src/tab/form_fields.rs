//! The Form fields view (#231): the form's fields under their pages' names, each page's in the
//! order Tab goes through them, as Acrobat's Fields pane lists them while a form is made. A
//! click selects a field with the arrow and goes to its page; a drag puts it before or after
//! another of its page, one undo step; Order by rows and Order by columns order every page's
//! fields where they are, one undo step for all. While the view is open the fields are
//! outlined and numbered on the pages ([`crate::editor::Editor::numbering`]). A form made for
//! Adobe Reader alone (XFA) has its answers listed instead, read only (#236).

use super::Tab;
use crate::editor::Tool;
use crate::fields;
use crate::icon;
use crate::selection::Selection;
use crate::theme;
use eframe::egui::{self, Pos2, Rect, Sense, Vec2};
use limarepdf_core::{display_line, FieldKind, TabOrder, XfaKind};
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

/// A row of an XFA-only form's answers (#236): a section's name, or an answer by its place.
enum AnswerRow {
    Section(String),
    Answer(usize),
}

impl Tab {
    /// The Form fields side tab.
    pub fn show_form_fields(&mut self, ui: &mut egui::Ui) {
        self.ed.form.load(&self.pdf);
        if self.ed.form.xfa_only() {
            self.show_xfa_answers(ui);
            return;
        }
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
                    // Brought into view only as far as it must be, as a comment is (#460).
                    match self.ed.form.widget(id).map(|(_, w)| w.bbox) {
                        Some(bbox) => self.show_mark(page, bbox),
                        None => self.go_to(page),
                    }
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

    /// The view of a form made for Adobe Reader alone (#236): its answers, read only, under
    /// their sections (its subforms; a table's rows numbered from 1), each its question and
    /// what the form shows for it; the whole of both on hover, and Copy answer on right-click.
    /// A password is shown as its box shows one, and isn't copied. Only Adobe software fills
    /// the form in: what is listed isn't on the pages.
    fn show_xfa_answers(&mut self, ui: &mut egui::Ui) {
        let said = |ui: &mut egui::Ui, text: &str| {
            ui.add(egui::Label::new(egui::RichText::new(text).weak()).wrap());
        };
        said(
            ui,
            "This form was made for Adobe Reader (an XFA form). Its answers are shown read \
             only: only Adobe software can fill it in.",
        );
        let got = match self.ed.form.xfa_answers(&self.pdf) {
            Ok(got) => got,
            Err(why) => {
                said(
                    ui,
                    &format!("Its answers can't be read: {}.", display_line(why, 300)),
                );
                return;
            }
        };
        if got.cut {
            let n = got.answers.len();
            let text = format!(
                "The form holds more answers than LimarePDF lists: the first {n} are shown."
            );
            said(ui, &text);
        }
        if got.answers.is_empty() {
            said(ui, "This form holds no answers.");
            return;
        }
        ui.add_space(4.0);
        // Each section named where its answers start; the form's own, first, needs none.
        let mut rows = Vec::new();
        let mut last: Option<&[String]> = None;
        for (k, a) in got.answers.iter().enumerate() {
            if last != Some(a.section.as_slice()) {
                if last.is_some() || !a.section.is_empty() {
                    let name = match a.section.is_empty() {
                        true => "Not in a section".to_string(),
                        false => a.section.join(" › "),
                    };
                    rows.push(AnswerRow::Section(display_line(&name, 200)));
                }
                last = Some(&a.section);
            }
            rows.push(AnswerRow::Answer(k));
        }
        let small = ui.text_style_height(&egui::TextStyle::Small);
        let line = ui.text_style_height(&egui::TextStyle::Body);
        let height = |r: &AnswerRow| match r {
            AnswerRow::Section(_) => line + 4.0,
            AnswerRow::Answer(_) => small + line + 6.0,
        };
        let mut tops = Vec::with_capacity(rows.len());
        let mut total = 0.0;
        for r in &rows {
            tops.push(total);
            total += height(r) + GAP;
        }
        let dark = ui.visuals().dark_mode;
        let tab = self.id;
        egui::ScrollArea::vertical()
            .id_salt(("xfa answers", tab))
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, view| {
                ui.set_min_height(total);
                let (origin, w) = (ui.min_rect().min, ui.available_width());
                let first = tops.partition_point(|&t| t <= view.min.y).saturating_sub(1);
                for (k, row) in rows.iter().enumerate().skip(first) {
                    if tops[k] > view.max.y {
                        break;
                    }
                    let top = Pos2::new(origin.x, origin.y + tops[k]);
                    let size = Vec2::new((w - BAR).max(40.0), height(row));
                    let rect = Rect::from_min_size(top, size);
                    let i = match row {
                        AnswerRow::Section(name) => {
                            let muted = theme::muted(dark);
                            let text = egui::RichText::new(name).size(12.0).color(muted);
                            ui.put(rect, egui::Label::new(text).truncate());
                            continue;
                        }
                        AnswerRow::Answer(i) => *i,
                    };
                    let a = &got.answers[i];
                    let question = display_line(&a.question, 300);
                    // A password shown as its box shows one, and not copied.
                    let secret = a.kind == XfaKind::Password;
                    let answer = match (a.shown.is_empty(), secret) {
                        (true, _) => "No answer".to_string(),
                        (false, true) => "•".repeat(a.shown.chars().count().min(40)),
                        (false, false) => display_line(&a.shown, 300),
                    };
                    let rid = egui::Id::unique(("xfa answer", tab, i));
                    let resp = ui.interact(rect, rid, Sense::click());
                    let named = format!("{question}: {answer}");
                    let role = egui::Role::ListItem;
                    resp.widget_info(|| egui::WidgetInfo::labeled(role, true, &named));
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
                    }
                    let inner = rect.shrink2(Vec2::new(4.0, 2.0));
                    let galley = |text: &str, style| {
                        egui::WidgetText::from(text).into_galley(
                            ui,
                            Some(egui::TextWrapMode::Truncate),
                            inner.width(),
                            style,
                        )
                    };
                    let asked = galley(&question, egui::TextStyle::Small);
                    let told = galley(&answer, egui::TextStyle::Body);
                    let weak = ui.visuals().weak_text_color();
                    let color = match a.shown.is_empty() {
                        true => weak,
                        false => ui.visuals().text_color(),
                    };
                    let below = Pos2::new(inner.min.x, inner.min.y + asked.size().y + 2.0);
                    let p = ui.painter();
                    p.galley(inner.min, asked, weak);
                    p.galley(below, told, color);
                    resp.context_menu(|ui| {
                        let copy = ui.add_enabled(!secret, egui::Button::new("Copy answer"));
                        if copy.clicked() {
                            ui.ctx().copy_text(a.shown.clone());
                            ui.close();
                        }
                    });
                    // The whole of each, its lines kept; what else is known of it; its name,
                    // as `limarepdf-cli form list` gives it.
                    let whole = |s: &str| {
                        let lines: Vec<String> = s.lines().map(|l| display_line(l, 2000)).collect();
                        lines.join("\n")
                    };
                    let told = match secret || a.shown.is_empty() {
                        true => answer.clone(),
                        false => whole(&a.shown),
                    };
                    let mut tip = format!("{}\n\n{told}", whole(&a.question));
                    if a.calculated {
                        tip.push_str("\n\nWorked out by the form.");
                    }
                    if a.unbound {
                        tip.push_str("\n\nKept by Adobe Reader outside the form's data.");
                    }
                    tip.push_str(&format!("\n\n{}", display_line(&a.name, 300)));
                    resp.on_hover_text(tip);
                }
            });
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
