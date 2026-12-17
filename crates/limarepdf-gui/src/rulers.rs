//! Rulers along the top and left of the document view (#242), as Word and Acrobat have
//! them: measured in the units chosen ([`crate::units`]) from the top-left corner of the
//! page under the pointer (else the page being read), the page's span light and beyond it
//! grey, with labelled ticks that step with the zoom (the left one's labels turned a
//! quarter) and the pointer's place marked. A right-click on one offers the units, Rulers
//! and the guides' Clear commands; a drag from one makes a guide.

use crate::units::Unit;
use eframe::egui::{self, Pos2, Rect, Sense, Stroke};

/// How thick a ruler is, in points on the screen.
pub const THICK: f32 = 20.0;

/// Labels at least this far apart on the screen.
const LABELS_APART: f32 = 50.0;

/// Ticks at least this far apart on the screen.
const TICKS_APART: f32 = 5.0;

/// A tick on a ruler: where it is, in points from the ruler's zero; how long it is drawn,
/// 2 for a labelled one, 1 for the one halfway between two, 0 for the others; and its
/// label.
#[derive(Debug, PartialEq)]
pub struct Tick {
    pub at: f32,
    pub long: u8,
    pub label: Option<String>,
}

/// The distances labels can be apart, in each unit, the nearest that stays readable taken.
fn label_steps(unit: Unit) -> &'static [f32] {
    match unit {
        Unit::In => &[
            0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0,
        ],
        Unit::Mm | Unit::Pt => &[
            1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0,
        ],
    }
}

/// How many parts the ticks between two labels divide `step` (in `unit`) into: the most
/// that stay `TICKS_APART`, eighths of an inch at most as fine as sixteenths, millimetres
/// as fine as halves, points as fine as one.
fn divisions(unit: Unit, step: f32, unit_px: f32) -> u32 {
    let (ways, finest): (&[u32], f32) = match unit {
        Unit::In => (&[8, 4, 2], 1.0 / 16.0),
        Unit::Mm => (&[10, 5, 2], 0.5),
        Unit::Pt => (&[10, 5, 2], 1.0),
    };
    let fits = |n: u32| {
        let part = step / n as f32;
        part * unit_px >= TICKS_APART && part >= finest - 1e-4
    };
    ways.iter().copied().find(|&n| fits(n)).unwrap_or(1)
}

/// `v` written short: "1", "0.25", "-2".
fn number(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    match s {
        "-0" => "0".into(),
        s => s.into(),
    }
}

/// `points` as a length in `unit`, with the unit's name: "1.25 in" (a guide's place while
/// it is dragged).
pub fn length(unit: Unit, points: f32) -> String {
    format!("{} {}", number(unit.of_points(points)), unit.name())
}

/// A page `size` (points) in `unit`: "8.5 × 13 in" (the inspector's Paper, for a size
/// without a name).
pub fn size(unit: Unit, (w, h): (f32, f32)) -> String {
    let [w, h] = [w, h].map(|v| number(unit.of_points(v)));
    format!("{w} × {h} {}", unit.name())
}

/// The ticks of a ruler in `unit` from `from` to `to` points from its zero, `k` screen
/// points a point.
pub fn ticks(unit: Unit, k: f32, from: f32, to: f32) -> Vec<Tick> {
    let unit_px = unit.points(1.0) * k;
    if !(unit_px > 0.0 && from.is_finite() && to.is_finite() && from <= to) {
        return Vec::new();
    }
    let steps = label_steps(unit);
    let step = (steps.iter().copied())
        .find(|s| s * unit_px >= LABELS_APART)
        .unwrap_or(steps[steps.len() - 1]);
    let n = divisions(unit, step, unit_px);
    let part = unit.points(step) / n as f32;
    let (first, last) = ((from / part).floor() as i64, (to / part).ceil() as i64);
    (first..=last)
        .map(|i| {
            let labelled = i.rem_euclid(i64::from(n)) == 0;
            let half = n.is_multiple_of(2) && i.rem_euclid(i64::from(n)) == i64::from(n / 2);
            Tick {
                at: i as f32 * part,
                long: if labelled { 2 } else { u8::from(half) },
                label: labelled.then(|| number(i as f32 / n as f32 * step)),
            }
        })
        .collect()
}

/// Grid lines at least this far apart on the screen: closer ones are left out.
const GRID_APART: f32 = 6.0;

/// The grid (#242), as graph paper, Acrobat's: a line every `spacing` points from each
/// page's top-left, and fainter lines dividing each space into `divisions`. Drawn over the
/// pages only, never printed, saved or exported.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub spacing: f32,
    pub divisions: u32,
}

impl Default for Grid {
    fn default() -> Self {
        Grid::first(Unit::Pt)
    }
}

impl Grid {
    /// The grid at first in `unit`: a line every inch, quarter inches between; every 10 mm,
    /// 5 mm between; every 72 points, 18 between.
    pub fn first(unit: Unit) -> Grid {
        let (spacing, divisions) = match unit {
            Unit::In | Unit::Pt => (72.0, 4),
            Unit::Mm => (Unit::Mm.points(10.0), 2),
        };
        Grid { spacing, divisions }
    }

    /// The grid set: its `spacing` (points) and `divisions` where set, else `unit`'s at
    /// first.
    pub fn of(unit: Unit, spacing: Option<f32>, divisions: Option<u32>) -> Grid {
        let first = Grid::first(unit);
        Grid {
            spacing: spacing.unwrap_or(first.spacing),
            divisions: divisions.unwrap_or(first.divisions),
        }
    }

    /// How far apart the lines that show at `k` screen points a point are, in points: those
    /// between the main lines when they stay `GRID_APART`, else the main lines, else every
    /// second, fourth and so on of those. What snaps to the grid snaps to these.
    pub fn step(&self, k: f32) -> f32 {
        let spacing = self.spacing.max(0.01);
        let fine = spacing / self.divisions.max(1) as f32;
        if fine * k >= GRID_APART {
            return fine;
        }
        let mut s = spacing;
        while s * k < GRID_APART && s < 1e6 {
            s *= 2.0;
        }
        s
    }

    /// The lines that show at `k` across a page `len` points long, from its edge: each
    /// line's place, and whether it is a main line.
    pub fn lines(&self, len: f32, k: f32) -> Vec<(f32, bool)> {
        let step = self.step(k);
        let n = (len / step + 1e-3).floor().clamp(0.0, 100_000.0) as usize;
        (0..=n)
            .map(|i| {
                let at = i as f32 * step;
                let main = at / self.spacing;
                (at, (main - main.round()).abs() < 1e-3)
            })
            .collect()
    }

    /// Draws the lines that show on page `page` on the screen, `k` screen points a point.
    pub fn draw(&self, painter: &egui::Painter, page: Rect, k: f32) {
        let main = egui::Color32::from_rgba_unmultiplied(40, 110, 200, 90);
        let fine = egui::Color32::from_rgba_unmultiplied(40, 110, 200, 40);
        let painter = painter.with_clip_rect(page.intersect(painter.clip_rect()));
        let colour = |is_main| if is_main { main } else { fine };
        for (at, is_main) in self.lines(page.width() / k, k) {
            let x = page.left() + at * k;
            painter.vline(x, page.y_range(), Stroke::new(1.0, colour(is_main)));
        }
        for (at, is_main) in self.lines(page.height() / k, k) {
            let y = page.top() + at * k;
            painter.hline(page.x_range(), y, Stroke::new(1.0, colour(is_main)));
        }
    }
}

/// Which page the rulers measure from: the one under the pointer, else `current` if it is
/// shown, else the first shown. `pages` are the pages shown, with where each is on the
/// screen.
pub fn zero_page(
    pages: &[(usize, Rect)],
    pointer: Option<Pos2>,
    current: usize,
) -> Option<(usize, Rect)> {
    let under = pointer.and_then(|p| pages.iter().find(|(_, r)| r.contains(p)));
    under
        .or_else(|| pages.iter().find(|(i, _)| *i == current))
        .or_else(|| pages.first())
        .copied()
}

/// The two rulers' strips for a view `view`: along its top, past the corner, and down its
/// left; and what is left for the pages.
pub fn strips(view: Rect) -> (Rect, Rect, Rect) {
    let top = Rect::from_min_max(
        Pos2::new(view.left() + THICK, view.top()),
        Pos2::new(view.right(), view.top() + THICK),
    );
    let left = Rect::from_min_max(
        Pos2::new(view.left(), view.top() + THICK),
        Pos2::new(view.left() + THICK, view.bottom()),
    );
    let rest = Rect::from_min_max(view.min + egui::vec2(THICK, THICK), view.max);
    (top, left, rest)
}

/// What the rulers are drawn for: their strips, the page they measure from and where it
/// is on the screen, `k` screen points a point, and the units.
pub struct Rulers {
    pub top: Rect,
    pub left: Rect,
    pub page: Rect,
    pub k: f32,
    pub unit: Unit,
}

impl Rulers {
    /// Draws both rulers, the pointer at `pointer` marked on them; their responses, for
    /// their right-click menus (and guides dragged from them, #242), the top one first.
    pub fn show(
        &self,
        ui: &mut egui::Ui,
        id: egui::Id,
        pointer: Option<Pos2>,
    ) -> [egui::Response; 2] {
        let v = ui.visuals();
        let (bar, span) = (v.faint_bg_color, v.extreme_bg_color);
        let ink = v.weak_text_color();
        let mark = v.selection.stroke.color;
        let painter = ui.painter().clone();
        // The corner between them.
        let corner = Rect::from_min_max(
            Pos2::new(self.left.left(), self.top.top()),
            Pos2::new(self.left.right(), self.top.bottom()),
        );
        painter.rect_filled(corner, 0.0, bar);
        let font = egui::FontId::proportional(9.0);
        let mut out = Vec::new();
        for (i, strip) in [self.top, self.left].into_iter().enumerate() {
            let (across, name) = (i == 0, ["Top ruler", "Left ruler"][i]);
            let r = ui.interact(strip, id.with(name), Sense::click_and_drag());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, name));
            let painter = painter.with_clip_rect(strip);
            painter.rect_filled(strip, 0.0, bar);
            // The page's span, light.
            let (lo, hi, zero) = match across {
                true => (self.page.left(), self.page.right(), self.page.left()),
                false => (self.page.top(), self.page.bottom(), self.page.top()),
            };
            let page_span = match across {
                true => Rect::from_x_y_ranges(lo..=hi, strip.y_range()),
                false => Rect::from_x_y_ranges(strip.x_range(), lo..=hi),
            };
            painter.rect_filled(page_span.intersect(strip), 0.0, span);
            let (start, end) = match across {
                true => (strip.left(), strip.right()),
                false => (strip.top(), strip.bottom()),
            };
            let from = (start - zero) / self.k;
            let to = (end - zero) / self.k;
            let edge = match across {
                true => strip.bottom(),
                false => strip.right(),
            };
            for t in ticks(self.unit, self.k, from, to) {
                let at = zero + t.at * self.k;
                let len = [THICK * 0.2, THICK * 0.35, THICK * 0.55][usize::from(t.long)];
                let stroke = Stroke::new(1.0, ink);
                match across {
                    true => painter.vline(at, (edge - len)..=edge, stroke),
                    false => painter.hline((edge - len)..=edge, at, stroke),
                };
                if let Some(label) = t.label {
                    let galley = painter.layout_no_wrap(label, font.clone(), ink);
                    match across {
                        true => painter.galley(Pos2::new(at + 2.0, strip.top() + 1.0), galley, ink),
                        // Turned a quarter, reading upwards, as Acrobat's: a label of any
                        // length (1200 points) fits across the ruler, clear of its ticks.
                        false => {
                            let p = Pos2::new(strip.left() + 1.0, at + 2.0 + galley.size().x);
                            let turn = -std::f32::consts::FRAC_PI_2;
                            let text = egui::epaint::TextShape::new(p, galley, ink);
                            painter.add(text.with_angle(turn));
                        }
                    }
                }
            }
            // Where the pointer is.
            if let Some(p) = pointer {
                let stroke = Stroke::new(1.0, mark);
                match across {
                    true if strip.x_range().contains(p.x) => {
                        painter.vline(p.x, strip.y_range(), stroke);
                    }
                    false if strip.y_range().contains(p.y) => {
                        painter.hline(strip.x_range(), p.y, stroke);
                    }
                    _ => {}
                }
            }
            let line = Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color);
            match across {
                true => painter.hline(strip.x_range(), strip.bottom() - 0.5, line),
                false => painter.vline(strip.right() - 0.5, strip.y_range(), line),
            };
            out.push(r);
        }
        <[egui::Response; 2]>::try_from(out).expect("two rulers")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(t: &[Tick]) -> Vec<(f32, &str)> {
        (t.iter())
            .filter_map(|t| Some((t.at, t.label.as_deref()?)))
            .collect()
    }

    /// At 100%, inches labelled every inch in eighths, the half inch longer; millimetres
    /// every 20 mm in tens; points every 50 points in tens.
    #[test]
    fn ticks_step_with_the_units() {
        let t = ticks(Unit::In, 1.0, 0.0, 144.0);
        assert_eq!(labels(&t), [(0.0, "0"), (72.0, "1"), (144.0, "2")]);
        assert_eq!(t.len(), 17);
        assert_eq!(t[1].at, 9.0);
        assert_eq!((t[4].at, t[4].long), (36.0, 1));
        assert_eq!(t[3].long, 0);
        let t = ticks(Unit::Mm, 1.0, 0.0, 120.0);
        let mm = |v: f32| Unit::Mm.points(v);
        let l = labels(&t);
        assert_eq!(l.iter().map(|l| l.1).collect::<Vec<_>>(), ["0", "20", "40"]);
        assert!((l[1].0 - mm(20.0)).abs() < 1e-3);
        assert!((t[1].at - mm(2.0)).abs() < 1e-3, "{:?}", t[1]);
        let t = ticks(Unit::Pt, 1.0, 0.0, 100.0);
        assert_eq!(labels(&t), [(0.0, "0"), (50.0, "50"), (100.0, "100")]);
        assert_eq!(t[1].at, 5.0);
    }

    /// Zoomed in, the labels come closer and the ticks finer, an inch's no finer than
    /// sixteenths; zoomed out, further apart. Before the zero they count back.
    #[test]
    fn ticks_step_with_the_zoom() {
        let t = ticks(Unit::In, 4.0, 0.0, 36.0);
        let l = labels(&t);
        assert_eq!(l, [(0.0, "0"), (18.0, "0.25"), (36.0, "0.5")]);
        assert_eq!(t[1].at, 4.5, "sixteenths");
        let t = ticks(Unit::In, 0.25, 0.0, 1440.0);
        let l: Vec<&str> = labels(&t).iter().map(|l| l.1).collect();
        assert_eq!(l, ["0", "5", "10", "15", "20"]);
        let t = ticks(Unit::In, 1.0, -72.0, 0.0);
        assert_eq!(labels(&t), [(-72.0, "-1"), (0.0, "0")]);
        assert!(ticks(Unit::Pt, 0.0, 0.0, 10.0).is_empty());
        assert!(ticks(Unit::Pt, 1.0, 10.0, 0.0).is_empty());
    }

    /// Q2 A: graph paper at first, every inch in quarters, every 10 mm in halves, every 72
    /// points in quarters; the lines closer than a few screen points left out, the fainter
    /// first, then every other main line.
    #[test]
    fn the_grid_is_graph_paper_and_thins_out_zoomed_out() {
        let inch = Grid::first(Unit::In);
        assert_eq!((inch.spacing, inch.divisions), (72.0, 4));
        let mm = Grid::first(Unit::Mm);
        assert!((mm.spacing - 28.346).abs() < 1e-3 && mm.divisions == 2);
        assert_eq!(Grid::first(Unit::Pt), inch);
        let set = Grid::of(Unit::Mm, Some(36.0), None);
        assert_eq!((set.spacing, set.divisions), (36.0, 2));
        assert_eq!(inch.step(1.0), 18.0);
        assert_eq!(inch.step(0.25), 72.0);
        assert_eq!(inch.step(0.05), 144.0);
        let lines = inch.lines(144.0, 1.0);
        let main: Vec<f32> = lines.iter().filter(|l| l.1).map(|l| l.0).collect();
        assert_eq!(lines.len(), 9);
        assert_eq!(main, [0.0, 72.0, 144.0]);
        assert_eq!(inch.lines(100.0, 0.25), [(0.0, true), (72.0, true)]);
    }

    #[test]
    fn rulers_measure_from_the_page_under_the_pointer() {
        let a = Rect::from_min_size(Pos2::new(10.0, 10.0), egui::vec2(100.0, 100.0));
        let b = Rect::from_min_size(Pos2::new(10.0, 130.0), egui::vec2(100.0, 100.0));
        let pages = [(3, a), (4, b)];
        let at = |x, y| Some(Pos2::new(x, y));
        assert_eq!(zero_page(&pages, at(50.0, 150.0), 3), Some((4, b)));
        assert_eq!(zero_page(&pages, at(500.0, 150.0), 4), Some((4, b)));
        assert_eq!(zero_page(&pages, None, 9), Some((3, a)));
        assert_eq!(zero_page(&[], None, 0), None);
    }
}
