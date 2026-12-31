//! How a redaction mark's area looks once applied (#253), as the inspector shows it for the
//! selected marks and, for new marks, in the redaction tool's panel: the fill; the overlay
//! text, typed or ticked from the code lists; its font, size, colour and alignment; and
//! whether it repeats. While the pointer is over a mark, the page shows that look
//! ([`paint_look`]), its text in the app's own fonts at the size and place it is written.

use super::{color_button, rgb32, size_ui};
use crate::dialogs;
use crate::font_list;
use crate::redact_codes::{self, CodeList};
use eframe::egui::{self, Align2, Checkbox, FontFamily, FontId, Painter, Pos2, Rect};
use limarepdf_core::{
    Align, Annot, AnnotKind, Family, OverlayLine, Pdf, RedactLook, MAX_OVERLAY, OVERLAY_SIZES,
};

/// What [`look_ui`] did besides changing the look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Asked {
    /// Edit codes… was pressed: the app opens the code lists.
    pub edit_codes: bool,
}

/// The controls for `look`, the code lists being the built-in ones and `own`.
pub(super) fn look_ui(ui: &mut egui::Ui, look: &mut RedactLook, own: &[CodeList]) -> Asked {
    let mut asked = Asked::default();
    ui.horizontal(|ui| {
        let mut on = look.fill.is_some();
        if ui.checkbox(&mut on, "Fill").changed() {
            look.fill = on.then_some([0.0; 3]);
        }
        if let Some(c) = look.fill.as_mut() {
            color_button(ui, c, "Fill colour");
        }
    });
    ui.horizontal(|ui| {
        let codes = crate::theme::menu_button(ui, "Codes", |ui| {
            if codes_menu(ui, look, own) {
                asked.edit_codes = true;
                ui.close();
            }
        });
        codes
            .response
            .on_hover_text("Write redaction codes over the area: an exemption under a law");
        let r = ui.add(
            egui::TextEdit::singleline(&mut look.text)
                .char_limit(MAX_OVERLAY)
                .hint_text("Overlay text")
                .desired_width(f32::INFINITY),
        );
        dialogs::set_name(&r, "Overlay text");
    });
    let texted = !look.text.trim().is_empty();
    ui.add_enabled_ui(texted, |ui| {
        font_list::ui(ui, &mut look.font, false, &[]);
        ui.horizontal(|ui| {
            let t = look.font.typeface();
            let has = |bold: bool, italic: bool| t.as_ref().is_none_or(|t| t.has(bold, italic));
            let (mut bold, mut italic) = (look.font.bold, look.font.italic);
            let r = ui.add_enabled(has(!bold, italic), Checkbox::new(&mut bold, "Bold"));
            if r.changed() {
                look.font.bold = bold;
            }
            let r = ui.add_enabled(has(bold, !italic), Checkbox::new(&mut italic, "Italic"));
            if r.changed() {
                look.font.italic = italic;
            }
            if let Some(c) = super::text_color_button(ui, &[look.color]) {
                look.color = c;
            }
        });
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!look.fit, |ui| {
                size_ui(ui, &mut look.size, OVERLAY_SIZES);
            });
            let repeat = look.repeat;
            let fit = Checkbox::new(&mut look.fit, "Fit to the area");
            (ui.add_enabled(!repeat, fit)).on_disabled_hover_text("Repeated text keeps its size");
        });
        ui.horizontal(|ui| {
            for (align, name) in [
                (Align::Left, "Left"),
                (Align::Centre, "Centre"),
                (Align::Right, "Right"),
            ] {
                let r = ui.selectable_label(look.align == align, name);
                if r.clicked() {
                    look.align = align;
                }
            }
            if ui.checkbox(&mut look.repeat, "Repeat").changed() && look.repeat {
                // Copies fill the area at the text's own size.
                look.fit = false;
            }
        });
    });
    asked
}

/// The Codes menu: each list, built in then your own, its codes ticked when the overlay text
/// has them, what each covers on hover; then Edit codes…, whose press it returns.
fn codes_menu(ui: &mut egui::Ui, look: &mut RedactLook, own: &[CodeList]) -> bool {
    let lists: Vec<CodeList> = (redact_codes::built_in().into_iter())
        .chain(own.iter().cloned())
        .collect();
    for l in &lists {
        ui.menu_button(&l.name, |ui| {
            let scroll = egui::ScrollArea::vertical().max_height(400.0);
            scroll.show(ui, |ui| {
                for (code, about) in &l.codes {
                    let mut on = redact_codes::ticked(&look.text).contains(&code.as_str());
                    let r = ui.checkbox(&mut on, code);
                    let r = match about.is_empty() {
                        true => r,
                        false => r.on_hover_text(about),
                    };
                    if r.changed() {
                        look.text = redact_codes::tick(&look.text, code, on);
                    }
                }
                if l.codes.is_empty() {
                    ui.weak("No codes yet");
                }
            });
        });
    }
    ui.separator();
    ui.button("Edit codes…").clicked()
}

/// The family the app shows `look`'s text in: its own fonts, the nearest it has.
fn family(look: &RedactLook) -> FontFamily {
    match look.font.standard().family {
        Family::Courier => FontFamily::Monospace,
        _ => FontFamily::Proportional,
    }
}

/// The areas redaction mark `a` covers, in page points (y down): a box a line it marks, or
/// its box.
fn areas_of(a: &Annot) -> Vec<[f32; 4]> {
    match a.quads.is_empty() {
        true => vec![a.bbox],
        false => a.quads.clone(),
    }
}

impl super::Editor {
    /// Shows on `page` the look the redaction mark under `pointer` (page points), if any, has
    /// once applied, painted with `painter`, the page's top left at `at.0`, `at.1` screen
    /// points a page point. Its lines are set once and kept while the mark, its look and its
    /// areas stay the same.
    pub(super) fn show_look(
        &mut self,
        pdf: &Pdf,
        page: usize,
        painter: &Painter,
        at: (Pos2, f32),
        pointer: Option<Pos2>,
    ) {
        let inside = |b: &[f32; 4], p: Pos2| {
            Rect::from_two_pos(Pos2::new(b[0], b[1]), Pos2::new(b[2], b[3])).contains(p)
        };
        let Some(p) = pointer else {
            return;
        };
        let list = self.annots.get(&page).into_iter().flatten();
        let over = list
            .filter(|a| a.kind == AnnotKind::Redact && !a.layer_off)
            .find(|a| areas_of(a).iter().any(|b| inside(b, p)));
        let Some(a) = over else {
            return;
        };
        let (look, areas) = (a.redaction.clone().unwrap_or_default(), areas_of(a));
        let kept = (self.look_shown.as_ref())
            .is_some_and(|s| s.id == a.id && s.look == look && s.areas == areas);
        if !kept {
            let set = |b: &[f32; 4]| pdf.overlay_layout(&look, *b);
            let lines = areas.iter().map(set).collect();
            self.look_shown = Some(Shown {
                id: a.id,
                look,
                areas,
                lines,
            });
        }
        if let Some(s) = &self.look_shown {
            paint_look(painter, at, &s.look, &s.areas, &s.lines);
        }
    }
}

/// A redaction mark's look as shown while the pointer is over it.
pub(super) struct Shown {
    id: (u32, u16),
    look: RedactLook,
    areas: Vec<[f32; 4]>,
    lines: Vec<Vec<OverlayLine>>,
}

/// Paints redaction mark areas `areas` (page points, y down) as they look once applied, the
/// page's top left at `origin` and `k` screen points a page point: each area's fill, then
/// its overlay text `lines` (as [`limarepdf_core::Pdf::overlay_layout`] set them) clipped
/// to it.
pub(super) fn paint_look(
    painter: &Painter,
    (origin, k): (Pos2, f32),
    look: &RedactLook,
    areas: &[[f32; 4]],
    lines: &[Vec<OverlayLine>],
) {
    let at = |x: f32, y: f32| Pos2::new(origin.x + x * k, origin.y + y * k);
    let color = rgb32(look.color);
    for (a, set) in areas.iter().zip(lines) {
        let rect = Rect::from_two_pos(at(a[0], a[1]), at(a[2], a[3]));
        if let Some(c) = look.fill {
            painter.rect_filled(rect, 0.0, rgb32(c));
        }
        let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        for l in set {
            let font = FontId::new(l.size * k, family(look));
            // The middle of the line, which its baseline is a little below.
            let middle = at(l.x, l.y - 0.35 * l.size);
            clip.text(middle, Align2::LEFT_CENTER, &l.text, font, color);
        }
    }
}
