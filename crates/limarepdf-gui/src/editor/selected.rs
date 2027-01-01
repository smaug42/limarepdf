//! The selection on a page as the arrow and the read tool meet it (#535): what is selected
//! there and how it shows this frame ([`SelView`], built once for each page drawn, before
//! the tool takes the pointer), which of its handles a point is on ([`Grip`], in the order a
//! press takes them where they overlap), what a press starts ([`Editor::start_arrange`]),
//! whether the read tool's press takes it ([`Editor::grabs`]), and what is drawn over the
//! page after the tool ([`Editor::paint_over_page`]). The cursor, a press and the drawing go
//! by the same view, so a new kind of handle is one [`Grip`] variant, which every match on
//! it then names.

use super::{
    annot_sides, handle_at, handle_cursor, handle_hit, in_mark_box, move_mode, outline, own_turn,
    rotate_cursor, shifted, shown_box, tilted, union, Drag, Dragged, Editor, Marquee, Mode, Shown,
    Tool, GUIDE, NOTE_PX, ROTATE_GAP,
};
use crate::icon;
use crate::selection::Selection;
use crate::theme;
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Stroke, StrokeKind, Vec2};
use limarepdf_core::{frame, Annot, AnnotKind, Pdf};

/// A comment's id: its object number and generation.
type AnnotId = (u32, u16);

/// Points on a page, in page points: a polygon's or polyline's corners, a callout's line,
/// one of a drawing's strokes.
type Points = Vec<(f32, f32)>;

/// The page being drawn, as the tools take the pointer on it: which page, where it is on
/// screen and at what zoom (pixels per point), and how near the pointer must be, in page
/// points, to take an object or a line (3 pixels) and a handle (6).
#[derive(Clone, Copy)]
pub(super) struct OnPage {
    pub page: usize,
    pub r: Rect,
    pub k: f32,
    pub tol: f32,
    pub htol: f32,
}

impl OnPage {
    pub fn new(page: usize, r: Rect, k: f32) -> Self {
        Self {
            page,
            r,
            k,
            tol: 3.0 / k,
            htol: 6.0 / k,
        }
    }

    /// Page point (`x`, `y`) on screen.
    pub fn to_screen(self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.r.min.x + x * self.k, self.r.min.y + y * self.k)
    }

    /// Screen point `p` on the page.
    pub fn to_pt(self, p: Pos2) -> Pos2 {
        Pos2::new((p.x - self.r.min.x) / self.k, (p.y - self.r.min.y) / self.k)
    }

    /// Box `b`, in page points, on screen.
    pub fn screen_rect(self, b: [f32; 4]) -> Rect {
        Rect::from_min_max(self.to_screen(b[0], b[1]), self.to_screen(b[2], b[3]))
    }

    /// The page's width and height in points.
    pub fn size(self) -> (f32, f32) {
        (self.r.width() / self.k, self.r.height() / self.k)
    }

    /// The page's area in square points.
    pub fn area(self) -> f32 {
        let (w, h) = self.size();
        w * h
    }
}

/// What is selected on a page and how it shows this frame, moved, resized or turned along
/// while it is dragged; empty on a page without the selection. Built by
/// [`Editor::sel_view`].
pub(super) struct SelView {
    /// The page, and the tolerances the hit tests take.
    pub on: OnPage,
    /// The object selected on this page: the page and its place among the page's objects.
    pub here: Option<(usize, usize)>,
    /// The objects selected here, as shown, and the box round them all.
    pub held: Vec<Shown>,
    pub held_box: Option<[f32; 4]>,
    /// The comment selected here that the tool moves: its id, the box its outline and
    /// handles are on with its turn, and whether it resizes.
    pub annot: Option<(AnnotId, ([f32; 4], f32), bool)>,
    /// A selected line's two ends, which have handles instead of its box.
    pub line: Option<(AnnotId, [f32; 4])>,
    /// A selected drawing's, polygon's or polyline's box and strokes, a polygon's closed: it
    /// has a turn handle above its box.
    pub ink: Option<(AnnotId, [f32; 4], Vec<Points>, bool)>,
    /// A selected polygon's or polyline's points, each with a round handle that moves it,
    /// and whether it is closed (#243).
    pub poly: Option<(AnnotId, Points, bool)>,
    /// A selected callout's line, its point and its knee each with a round handle that
    /// moves it, and its box (#243).
    pub callout: Option<(AnnotId, Points, [f32; 4])>,
    /// The box with the selection's outline, and how far it is turned (#238): a rectangle,
    /// ellipse or text box on its own sides when tilted, and turned along by its handle
    /// (#247); a callout's on its box, without its line (#243).
    pub outlined: Option<([f32; 4], f32)>,
    /// The box that has handles: not a note's, nor page text's with the read tool, nor
    /// several objects' (they move together, one resizes alone).
    pub sized: Option<([f32; 4], f32)>,
    /// An object's turn handle, above its own box's top (#238): the object, its top's
    /// middle and the handle.
    pub knob: Option<(Shown, (Pos2, Pos2))>,
    /// A rectangle's, ellipse's or text box's, as an object's (#247): its id, as shown, and
    /// the same.
    pub annot_knob: Option<(AnnotId, Shown, (Pos2, Pos2))>,
}

/// One of the selection's handles, with what a press on it drags ([`SelView::grip_at`]).
pub(super) enum Grip {
    /// A turn handle: a drawing's, polygon's or polyline's above the box round its strokes;
    /// a rectangle's, ellipse's or text box's, or an object's, above its own box, turned
    /// with it (#238, #247). What turns, the box it turns about the middle of, and the turn
    /// it has.
    Turn {
        what: Dragged,
        at: [f32; 4],
        turn: f32,
    },
    /// A line's end `i`, the line's ends `ends`.
    End {
        id: AnnotId,
        i: usize,
        ends: [f32; 4],
    },
    /// A polygon's or polyline's point `i`, or a callout's point or knee (#243): the point
    /// and, for Shift's 45° steps, the one its side runs from.
    Point { id: AnnotId, i: usize, at: [f32; 4] },
    /// Handle `h` of the box with handles, turned `turn` degrees.
    Handle { h: usize, turn: f32 },
}

impl Grip {
    /// What a press at `p` on page `page` on it drags; none for a box's handle, which drags
    /// what the box is round.
    pub fn drag(self, page: usize, p: Pos2) -> Option<Drag> {
        let (what, mode, at, turn) = match self {
            Grip::Turn { what, at, turn } => (what, Mode::Rotate, at, turn),
            Grip::End { id, i, ends } => (Dragged::Annot(id), Mode::End(i), ends, 0.0),
            Grip::Point { id, i, at } => (Dragged::Annot(id), Mode::Point(i), at, 0.0),
            Grip::Handle { .. } => return None,
        };
        Some(Drag::new(page, what, mode, p, at, turn))
    }

    /// The pointer over it: the turn cursor over a turn handle, a crosshair over a point,
    /// and over a box's handle the resize arrows nearest the way it pulls.
    pub fn show_cursor(&self, ctx: &egui::Context) {
        match self {
            Grip::Turn { .. } => rotate_cursor(ctx),
            Grip::End { .. } | Grip::Point { .. } => ctx.set_cursor_icon(CursorIcon::Crosshair),
            Grip::Handle { h, turn } => ctx.set_cursor_icon(handle_cursor(*h, *turn)),
        }
    }
}

impl SelView {
    /// Whether `p` is on one of the objects selected here.
    pub fn on_held(&self, p: Pos2) -> bool {
        self.held.iter().any(|h| {
            let (b, turn) = h.sides();
            frame::contains(b, turn, (p.x, p.y), self.on.tol)
        })
    }

    /// The handle of the box with handles that `p` is on.
    pub fn handle(&self, p: Pos2) -> Option<usize> {
        self.sized.and_then(|b| handle_hit(b, p, self.on.htol))
    }

    /// Where a drawing's, polygon's or polyline's turn handle is, above the box `b` round
    /// it.
    pub fn ink_knob(&self, b: [f32; 4]) -> Pos2 {
        Pos2::new((b[0] + b[2]) / 2.0, b[1] - ROTATE_GAP / self.on.k)
    }

    /// Which of the selection's handles `p` is on: where several are, the one a press there
    /// takes. The turn handles first, unless `turns` is false (the pointer over one while
    /// something is dragged goes on to what is under it); then a line's ends, a polygon's or
    /// polyline's points and a callout's point and knee, before the box's handle one may sit
    /// on (#243's Q2); then the box's handles.
    pub fn grip_at(&self, p: Pos2, turns: bool) -> Option<Grip> {
        let turn = turns.then(|| self.turn_at(p)).flatten();
        turn.or_else(|| self.point_at(p)).or_else(|| {
            let h = self.handle(p)?;
            Some(Grip::Handle {
                h,
                turn: self.sized?.1,
            })
        })
    }

    /// The turn handle `p` is on: a drawing's, a rectangle's, ellipse's or text box's, or an
    /// object's. A drawing turns about the middle of its strokes' box, the others about
    /// their own box's middle, from the turn they have.
    fn turn_at(&self, p: Pos2) -> Option<Grip> {
        let near = |at: Pos2| p.distance(at) <= self.on.htol;
        let ink = (self.ink.as_ref()).filter(|(_, b, _, _)| near(self.ink_knob(*b)));
        if let Some((id, _, paths, _)) = ink {
            let at = frame::points_box(paths.iter().flatten().copied());
            let what = Dragged::Annot(*id);
            return Some(Grip::Turn {
                what,
                at,
                turn: 0.0,
            });
        }
        if let Some((id, s, _)) = self.annot_knob.filter(|(_, _, (_, at))| near(*at)) {
            let what = Dragged::Annot(id);
            return Some(Grip::Turn {
                what,
                at: s.frame,
                turn: s.turn,
            });
        }
        let (h, _) = self.knob.filter(|(_, (_, at))| near(*at))?;
        let what = Dragged::Object(h.id);
        Some(Grip::Turn {
            what,
            at: h.frame,
            turn: h.turn,
        })
    }

    /// The point `p` is on: a line's end, a polygon's or polyline's point (the handle
    /// nearest the pointer takes a press there), or a callout's point or knee.
    fn point_at(&self, p: Pos2) -> Option<Grip> {
        let htol = self.on.htol;
        if let Some((id, e)) = self.line {
            let end = (0..2).find(|&i| p.distance(Pos2::new(e[2 * i], e[2 * i + 1])) <= htol);
            if let Some(i) = end {
                return Some(Grip::End { id, i, ends: e });
            }
        }
        if let Some((id, pts, closed)) = &self.poly {
            let dist = |(i, q): (usize, &(f32, f32))| (i, p.distance(Pos2::new(q.0, q.1)));
            let all = pts.iter().enumerate().map(dist);
            let near = all.min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, _)) = near.filter(|n| n.1 <= htol) {
                // With Shift, its side from the point before it (a polyline's first, after
                // it).
                let n = pts.len();
                let from = match i {
                    0 if !closed => 1.min(n - 1),
                    0 => n - 1,
                    _ => i - 1,
                };
                let (q, o) = (pts[i], pts[from]);
                let at = [q.0, q.1, o.0, o.1];
                return Some(Grip::Point { id: *id, i, at });
            }
        }
        let (id, line, _) = self.callout.as_ref()?;
        let handles = line.len().saturating_sub(1);
        let i = (0..handles).find(|&i| p.distance(Pos2::new(line[i].0, line[i].1)) <= htol)?;
        // With Shift, its side from the other at 45° steps.
        let (q, o) = (line[i], line[1 - i]);
        let at = [q.0, q.1, o.0, o.1];
        Some(Grip::Point { id: *id, i, at })
    }
}

impl Editor {
    /// What is selected on page `on.page` and how it shows now, with the drag as it stands
    /// ([`SelView`]); the page's objects and comments read first.
    pub(super) fn sel_view(&self, on: OnPage) -> SelView {
        let (page, k) = (on.page, on.k);
        let here = self.sel().filter(|s| s.0 == page);
        let held = self.held(page);
        let held_box = held.iter().map(|h| h.bbox).reduce(union);
        // The comment selected here, if the tool moves it.
        let moved = || {
            (self.selected_annot()).filter(|a| a.page == page && self.arranging() && a.movable())
        };
        let annot = moved().map(|a| (a.id, annot_sides(a), a.resizable()));
        let line = (moved())
            .filter(|a| a.kind == AnnotKind::Line)
            .and_then(|a| match a.paths.first()?.as_slice() {
                [p, q, ..] => Some((a.id, [p.0, p.1, q.0, q.1])),
                _ => None,
            });
        let ink = (moved())
            .filter(|a| a.turnable() && !a.turns_on_own_box())
            .map(|a| (a.id, a.bbox, a.paths.clone(), a.kind == AnnotKind::Polygon));
        // A rectangle, ellipse or text box, which turns on its own box (#247): as it is
        // shown, turned along while its turn handle is dragged.
        let turned = moved().and_then(|a| {
            let mut s = own_turn(a)?;
            let d = self.drag.as_ref().filter(|d| d.annot() == Some(a.id));
            if let Some(d) = d.filter(|d| matches!(d.mode, Mode::Rotate)) {
                s.turn = frame::normal(s.turn + d.swept);
            }
            Some((a.id, s))
        });
        let by_points = |a: &&Annot| matches!(a.kind, AnnotKind::Polygon | AnnotKind::PolyLine);
        let poly = (moved())
            .filter(by_points)
            .and_then(|a| Some((a.id, a.paths.first()?.clone(), a.kind == AnnotKind::Polygon)));
        let callout =
            moved().and_then(|a| Some((a.id, a.callout.as_ref()?.line.clone(), annot_sides(a).0)));
        let note = (self.selected_annot()).is_some_and(|a| a.kind == AnnotKind::Note);
        let one = here.and_then(|(_, id)| held.iter().find(|h| h.id == id).copied());
        // A tilted rectangle or ellipse moved or resized along its own sides.
        let outlined = one.as_ref().map(Shown::sides).or_else(|| {
            let (id, (b, turn), _) = annot?;
            let d = self.drag.as_ref().filter(|d| d.annot() == Some(id));
            let turning = d.is_some_and(|d| matches!(d.mode, Mode::Rotate));
            if let Some((_, s)) = turned.filter(|_| turning) {
                return Some((s.frame, s.turn));
            }
            let d = d.filter(|d| !matches!(d.mode, Mode::Rotate | Mode::Point(_)));
            let b = d.map_or(b, |d| d.cur);
            match tilted(turn) {
                true => Some((b, turn)),
                false => Some((shown_box(note, b, k), 0.0)),
            }
        });
        let sized = outlined.filter(|_| match annot {
            Some((_, _, r)) => r,
            None => here.is_some() && self.arrangeable(),
        });
        let knob = (one.filter(|_| annot.is_none() && sized.is_some()))
            .map(|h| (h, h.knob(ROTATE_GAP / k)));
        let annot_knob = turned.map(|(id, s)| (id, s, s.knob(ROTATE_GAP / k)));
        SelView {
            on,
            here,
            held,
            held_box,
            annot,
            line,
            ink,
            poly,
            callout,
            outlined,
            sized,
            knob,
            annot_knob,
        }
    }

    /// A press at `p` starts moving, resizing or turning: by the selected item's handles
    /// ([`SelView::grip_at`]); else with the arrow whatever is under it, which is selected,
    /// and with the read tool (`read`) the selected item itself (see [`Self::grabs`]); on one
    /// of several comments selected, with Shift too, all of them (#246). With the arrow, a
    /// press on nothing, on a background not selected, or with Shift away from the objects
    /// selected, starts a rectangle that selects what is wholly inside it.
    pub(super) fn start_arrange(
        &mut self,
        pdf: &Pdf,
        v: &SelView,
        p: Pos2,
        read: bool,
        shift: bool,
    ) {
        let (page, area) = (v.on.page, v.on.area());
        let grip = v.grip_at(p, true);
        let selected = self.selected_annot().filter(|_| v.annot.is_some()).cloned();
        let under = self.hit(page, p, v.on.tol);
        // A tilted rectangle or ellipse is moved and resized by its own box (#247), a
        // callout by its box (#243).
        let annot_drag = |a: &Annot, mode: Mode, start: Pos2| {
            let (b, turn) = annot_sides(a);
            Drag::new(page, Dragged::Annot(a.id), mode, start, b, turn)
        };
        let handle = match &grip {
            Some(Grip::Handle { h, .. }) => Some(*h),
            _ => None,
        };
        if let Some(drag) = grip.and_then(|g| g.drag(page, p)) {
            self.drag = Some(drag);
        } else if let (Some(h), Some(a)) = (handle, &selected) {
            self.drag = Some(annot_drag(a, Mode::Handle(h), p));
        } else if let (Some(h), Some((_, id))) = (handle, v.here) {
            self.start_drag(page, id, Mode::Handle(h), p);
        } else if self.on_annots(pdf, page, p) {
            self.start_annots_move(page, p);
        } else if read {
            match &selected {
                Some(a) => self.drag = Some(annot_drag(a, move_mode(a, p), p)),
                None => self.start_move(page, p),
            }
        } else if shift {
            match under.filter(|&i| self.selection.holds(page, i)) {
                Some(_) => self.start_move(page, p),
                None => self.start_marquee(page, p, true),
            }
        } else if let Some(a) = selected.as_ref().filter(|a| in_mark_box(a, p)) {
            self.drag = Some(annot_drag(a, Mode::Move, p));
        } else if let Some(a) = self.annot_at(pdf, page, p).cloned() {
            self.selection = Selection::one_annot(page, a.id);
            if a.movable() {
                self.drag = Some(annot_drag(&a, move_mode(&a, p), p));
            }
        } else if under.is_some_and(|i| self.selection.holds(page, i)) {
            self.start_move(page, p);
        } else if let Some(i) = under.filter(|&i| !self.background(page, i, area)) {
            self.select_object(page, i);
            self.start_move(page, p);
        } else {
            self.start_marquee(page, p, false);
        }
    }

    /// With the read tool, whether a press at `p` takes the selection, to move, resize or
    /// turn it: on its handles ([`SelView::grip_at`]), on the selected comment (a mark's box
    /// too), on the objects selected, or on one of several comments selected, which move
    /// together (#246).
    pub(super) fn grabs(&mut self, pdf: &Pdf, v: &SelView, p: Pos2) -> bool {
        let page = v.on.page;
        let on_grip = v.grip_at(p, true).is_some();
        let on_annot = v.annot.is_some_and(|(id, _, _)| {
            self.annot_at(pdf, page, p).is_some_and(|a| a.id == id)
                || self.selected_annot().is_some_and(|a| in_mark_box(a, p))
        });
        let on_object = self.arrangeable() && v.on_held(p);
        let on_annots = self.arranging() && self.on_annots(pdf, page, p);
        on_grip || on_annot || on_object || on_annots
    }

    /// What is drawn over page `v.on.page` after its tool, in this order: a form being made,
    /// every field outlined and the selected one framed (#231); the selection's frame and
    /// handles, a line's ends, the turn handles, a polygon's points and a callout's point and
    /// knee, each as it will be while dragged; the rectangle being drawn, and what it would
    /// select; the lines a move or resize snapped to; the notes at their size on screen; the
    /// selected comment's lines or box, several comments' each with a box round them all,
    /// and the selected link's areas.
    pub(super) fn paint_over_page(&mut self, ui: &egui::Ui, pdf: &Pdf, v: &SelView) {
        let (on, page, k) = (v.on, v.on.page, v.on.k);
        let to_screen = |x: f32, y: f32| on.to_screen(x, y);
        let screen_rect = |b: [f32; 4]| on.screen_rect(b);
        let painter = ui.painter();
        let accent = ui.visuals().selection.bg_fill;
        let accent_strong = ui.visuals().selection.stroke.color;
        // A form being made: every field outlined, the selected one framed (#231).
        if self.outlining() {
            self.draw_fields(ui, pdf, page, (on.r, k));
        }

        // Selection frame and handles; a line has round handles on its ends instead, and
        // shows where it goes while dragged.
        if let Some((id, e)) = v.line {
            let d = self.drag.as_ref().filter(|d| d.annot() == Some(id));
            let e = match d {
                Some(d) if matches!(d.mode, Mode::End(_)) => d.cur,
                Some(d) => {
                    let (dx, dy) = (d.cur[0] - d.orig[0], d.cur[1] - d.orig[1]);
                    [e[0] + dx, e[1] + dy, e[2] + dx, e[3] + dy]
                }
                None => e,
            };
            let ends = [to_screen(e[0], e[1]), to_screen(e[2], e[3])];
            let guide = if d.is_some() {
                Stroke::new(1.5, accent_strong)
            } else {
                Stroke::new(1.0, accent_strong.gamma_multiply(0.6))
            };
            painter.line_segment(ends, guide);
            for c in ends {
                painter.circle_filled(c, 4.5, Color32::WHITE);
                painter.circle_stroke(c, 4.5, Stroke::new(1.5, accent_strong));
            }
        } else if let Some((_, _, paths, closed)) = v.ink.as_ref().filter(|_| {
            self.drag
                .as_ref()
                .is_some_and(|d| d.page == page && matches!(d.mode, Mode::Rotate))
        }) {
            // Turning a drawing, polygon or polyline: its strokes as they will be, in place of
            // its box, a polygon's closed.
            let deg = self.drag.as_ref().map_or(0.0, |d| d.swept);
            let b = frame::points_box(paths.iter().flatten().copied());
            let c = Pos2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
            let rot = egui::emath::Rot2::from_angle(deg.to_radians());
            let st = Stroke::new(1.5, accent_strong);
            for s in paths {
                let mut pts: Vec<Pos2> = s
                    .iter()
                    .map(|&(x, y)| {
                        let q = c + rot * (Pos2::new(x, y) - c);
                        to_screen(q.x, q.y)
                    })
                    .collect();
                if let Some(&first) = pts.first().filter(|_| *closed) {
                    pts.push(first);
                }
                painter.add(egui::Shape::line(pts, st));
            }
            painter.text(
                to_screen(c.x, c.y),
                egui::Align2::CENTER_CENTER,
                format!("{deg:.0}°"),
                egui::FontId::proportional(13.0),
                accent_strong,
            );
        } else if self.arranging() {
            if let Some((_, b, _, _)) = &v.ink {
                let knob = v.ink_knob(*b);
                let (top, knob) = (
                    to_screen((b[0] + b[2]) / 2.0, b[1]),
                    to_screen(knob.x, knob.y),
                );
                painter.line_segment([top, knob], Stroke::new(1.0, accent_strong));
                painter.circle_filled(knob, 5.0, Color32::WHITE);
                painter.circle_stroke(knob, 5.0, Stroke::new(1.5, accent_strong));
            }
            let own_knob = v.annot_knob.map(|(_, _, k)| k);
            if let Some((top, at)) = v.knob.map(|(_, k)| k).or(own_knob) {
                // An object's turn handle, as a drawing's, turned with it; a rectangle's,
                // ellipse's or text box's too (#247).
                let (top, at) = (to_screen(top.x, top.y), to_screen(at.x, at.y));
                painter.line_segment([top, at], Stroke::new(1.0, accent_strong));
                painter.circle_filled(at, 5.0, Color32::WHITE);
                painter.circle_stroke(at, 5.0, Stroke::new(1.5, accent_strong));
            }
            if v.held.len() > 1 {
                // Several: each outlined, and a dashed box round them all, with no handles.
                let st = Stroke::new(1.5, accent_strong);
                for h in &v.held {
                    outline(painter, h.sides(), to_screen, st);
                }
                if let Some(b) = v.held_box {
                    let sr = screen_rect(b).expand(4.0);
                    let corners = [sr.left_top(), sr.right_top(), sr.right_bottom()];
                    let ring = [&corners[..], &[sr.left_bottom(), sr.left_top()]].concat();
                    let st = Stroke::new(1.0, accent_strong);
                    painter.extend(egui::Shape::dashed_line(&ring, st, 5.0, 3.0));
                }
            } else if let Some(b) = v.outlined {
                outline(painter, b, to_screen, Stroke::new(1.5, accent_strong));
                let handles = if v.sized.is_some() { 0..8 } else { 0..0 };
                for h in handles {
                    let (x, y) = handle_at(b, h);
                    let c = to_screen(x, y);
                    let hr = Rect::from_center_size(c, Vec2::splat(7.0));
                    painter.rect_filled(hr, 1.0, Color32::WHITE);
                    painter.rect_stroke(
                        hr,
                        1.0,
                        Stroke::new(1.0, accent_strong),
                        StrokeKind::Inside,
                    );
                }
            }
            // A polygon's or polyline's points, round handles over the box's (#243): carried
            // along as its box is moved or resized, and its shape shown through a point being
            // dragged.
            if let Some((id, pts, closed)) = &v.poly {
                let d = self.drag.as_ref().filter(|d| d.annot() == Some(*id));
                let at = |(j, &(x, y)): (usize, &(f32, f32))| match d.map(|d| (d, d.mode)) {
                    Some((d, Mode::Point(i))) if i == j => Pos2::new(d.cur[0], d.cur[1]),
                    Some((d, Mode::Move | Mode::Handle(_))) => {
                        let (x, y) = frame::carried(d.orig, d.cur, (x, y));
                        Pos2::new(x, y)
                    }
                    _ => Pos2::new(x, y),
                };
                let shown: Vec<Pos2> = (pts.iter().enumerate().map(at))
                    .map(|p| to_screen(p.x, p.y))
                    .collect();
                if d.is_some_and(|d| matches!(d.mode, Mode::Point(_))) {
                    let ring = [&shown[..], &shown[..usize::from(*closed).min(shown.len())]];
                    let st = Stroke::new(1.5, accent_strong);
                    painter.add(egui::Shape::line(ring.concat(), st));
                }
                for &c in &shown {
                    painter.circle_filled(c, 4.5, Color32::WHITE);
                    painter.circle_stroke(c, 4.5, Stroke::new(1.5, accent_strong));
                }
            }
            // A callout's point and knee, round handles (#243): its line as it will be laid
            // out while it, its box or a handle is dragged, its end following the box.
            if let Some((id, line, b)) = &v.callout {
                let d = self.drag.as_ref().filter(|d| d.annot() == Some(*id));
                let knee = (line.len() == 3).then(|| line[1]);
                let relaid = |b: [f32; 4], point: (f32, f32), knee: Option<(f32, f32)>| {
                    let end = limarepdf_core::callout_end(b, knee.unwrap_or(point));
                    let all = std::iter::once(point).chain(knee).chain([end]);
                    all.collect::<Vec<_>>()
                };
                let shown = match d.map(|d| (d, d.mode)) {
                    Some((d, Mode::Move)) => {
                        let (dx, dy) = (d.cur[0] - d.orig[0], d.cur[1] - d.orig[1]);
                        Some(line.iter().map(|&(x, y)| (x + dx, y + dy)).collect())
                    }
                    Some((d, Mode::Box | Mode::Handle(_))) => Some(relaid(d.cur, line[0], knee)),
                    Some((d, Mode::Point(i))) => {
                        let q = (d.cur[0], d.cur[1]);
                        Some(match i {
                            0 => relaid(*b, q, knee),
                            _ => relaid(*b, line[0], Some(q)),
                        })
                    }
                    _ => None,
                };
                let now = shown.as_ref().unwrap_or(line);
                if shown.is_some() {
                    let pts = now.iter().map(|&(x, y)| to_screen(x, y)).collect();
                    painter.add(egui::Shape::line(pts, Stroke::new(1.5, accent_strong)));
                }
                for &(x, y) in &now[..now.len().saturating_sub(1)] {
                    let c = to_screen(x, y);
                    painter.circle_filled(c, 4.5, Color32::WHITE);
                    painter.circle_stroke(c, 4.5, Stroke::new(1.5, accent_strong));
                }
            }
        }
        // The rectangle being drawn, and what it would select outlined as it grows.
        if let Some(rect) = self
            .marquee
            .as_ref()
            .filter(|m| m.page == page)
            .map(Marquee::rect)
        {
            // The comments it holds, which it takes before objects (#246's Q2 A).
            let objs = self.objs.get(&page).map_or(&[][..], |v| v);
            let listed = self.annots.get(&page).map_or(&[][..], |v| v);
            let comments: Vec<[f32; 4]> = (self.annots_inside(page, rect).into_iter())
                .filter_map(|id| listed.iter().find(|a| a.id == id))
                .map(|a| shown_box(a.kind == AnnotKind::Note, a.bbox, k))
                .collect();
            let objects = match comments.is_empty() {
                true => {
                    let inside = self.inside_rect(page, rect);
                    inside.iter().map(|&i| objs[i].bbox).collect()
                }
                false => comments,
            };
            for b in objects {
                let st = Stroke::new(1.0, accent_strong.gamma_multiply(0.8));
                painter.rect_stroke(screen_rect(b), 0.0, st, StrokeKind::Outside);
            }
            let st = Stroke::new(1.0, accent_strong);
            let fill = accent.gamma_multiply(0.25);
            painter.rect(screen_rect(rect), 0.0, fill, st, StrokeKind::Inside);
        }
        // The lines a move or resize snapped to, dashed along what lines up there.
        if let Some(d) = self.drag.as_ref().filter(|d| d.page == page) {
            for g in &d.snapping.guides {
                let ends = match g.upright {
                    true => [to_screen(g.at, g.from), to_screen(g.at, g.to)],
                    false => [to_screen(g.from, g.at), to_screen(g.to, g.at)],
                };
                let st = Stroke::new(1.0, GUIDE);
                painter.extend(egui::Shape::dashed_line(&ends, st, 4.0, 3.0));
            }
        }
        // Notes at a fixed size on screen, over the page's small drawing of them.
        for a in self.annots.get(&page).into_iter().flatten() {
            if a.kind != AnnotKind::Note || !a.on_page() {
                continue;
            }
            // Where a move takes it: its own, or several's together (#246).
            let drag = self.drag.as_ref().filter(|d| d.page == page);
            let alone = drag.filter(|d| d.annot() == Some(a.id)).map(|d| d.cur);
            let moved = alone.or_else(|| drag?.carried(a.id));
            let b = shown_box(true, moved.unwrap_or(a.bbox), k);
            let sr = Rect::from_min_size(to_screen(b[0], b[1]), Vec2::splat(NOTE_PX));
            let [cr, cg, cb] = a
                .color
                .unwrap_or([1.0, 0.85, 0.2])
                .map(|v| (v * 255.0) as u8);
            let fill = Color32::from_rgb(cr, cg, cb).gamma_multiply(a.opacity.max(0.3));
            let ink = Color32::from_gray(40);
            // The seven standard note icons, shaped as Acrobat shows them: the symbol
            // itself in the note's colour, outlined. Other names show Note.
            let glyph = match a.name.as_str() {
                "Comment" => icon::CHAT_TEXT,
                "Key" => icon::KEY,
                "Help" => icon::QUESTION,
                "Paragraph" => icon::PARAGRAPH,
                "Insert" => icon::CARET_UP,
                "NewParagraph" => {
                    // No Phosphor symbol: a triangle over the letters NP.
                    let at = |x: f32, y: f32| sr.min + Vec2::new(x, y) * NOTE_PX;
                    let tri = vec![at(0.5, 0.08), at(0.82, 0.48), at(0.18, 0.48)];
                    painter.add(egui::Shape::convex_polygon(
                        tri,
                        fill,
                        Stroke::new(1.0, ink),
                    ));
                    painter.text(
                        at(0.5, 0.74),
                        egui::Align2::CENTER_CENTER,
                        "NP",
                        egui::FontId::new(NOTE_PX * 0.42, theme::semibold()),
                        ink,
                    );
                    continue;
                }
                _ => icon::NOTE,
            };
            for (family, color) in [(theme::icons_fill(), fill), (theme::icons(), ink)] {
                painter.text(
                    sr.center(),
                    egui::Align2::CENTER_CENTER,
                    glyph,
                    egui::FontId::new(NOTE_PX, family),
                    color,
                );
            }
        }
        // The selected annotation: each marked line, or its box (unless the arrow has
        // framed it above).
        if v.annot.is_none() && self.selection.annot().is_some_and(|(p, _)| p == page) {
            self.annots(pdf, page);
            if let Some(a) = self.selected_annot() {
                let shown = [shown_box(a.kind == AnnotKind::Note, a.bbox, k)];
                let boxes = if a.quads.is_empty() {
                    &shown[..]
                } else {
                    &a.quads[..]
                };
                for &b in boxes {
                    painter.rect_stroke(
                        screen_rect(b).expand(2.0),
                        2.0,
                        Stroke::new(2.0, accent_strong),
                        StrokeKind::Outside,
                    );
                }
            }
        }
        // Several comments selected (#246): each framed, a mark's lines or its box, as one is
        // with the read tool, and a dashed box round them all, with no handles; while they
        // move, those that move go as far as the pointer has.
        if self.several_annots() && self.selection.annots().is_some_and(|(p, _)| p == page) {
            let drag = self.drag.as_ref().filter(|d| d.page == page);
            let mut round: Option<[f32; 4]> = None;
            for a in self.selected_annots() {
                let moved = drag.and_then(|d| d.carried(a.id));
                let (dx, dy) = moved.map_or((0.0, 0.0), |b| (b[0] - a.bbox[0], b[1] - a.bbox[1]));
                let shown = [shown_box(a.kind == AnnotKind::Note, a.bbox, k)];
                let boxes = match a.quads.is_empty() {
                    true => &shown[..],
                    false => &a.quads[..],
                };
                for &b in boxes {
                    let b = shifted(b, dx, dy);
                    round = Some(round.map_or(b, |r| union(r, b)));
                    painter.rect_stroke(
                        screen_rect(b).expand(2.0),
                        2.0,
                        Stroke::new(2.0, accent_strong),
                        StrokeKind::Outside,
                    );
                }
            }
            if let Some(b) = round {
                let sr = screen_rect(b).expand(6.0);
                let corners = [sr.left_top(), sr.right_top(), sr.right_bottom()];
                let ring = [&corners[..], &[sr.left_bottom(), sr.left_top()]].concat();
                let st = Stroke::new(1.0, accent_strong);
                painter.extend(egui::Shape::dashed_line(&ring, st, 5.0, 3.0));
            }
        }
        // The selected link: its areas framed (the Link tool frames it with its handles). One
        // gone from the page (taken away by Undo) is let go.
        if let Some((_, id)) = self.selection.link().filter(|(p, _)| *p == page) {
            let areas = (self.page_links(pdf, page).iter())
                .find(|l| l.id == id)
                .map(|l| l.areas.clone());
            match areas {
                None => self.selection.clear_link(),
                Some(_) if self.tool == Tool::Link => {}
                Some(areas) => {
                    for b in areas {
                        let shown = screen_rect(b).expand(2.0);
                        let line = Stroke::new(2.0, accent_strong);
                        painter.rect_stroke(shown, 2.0, line, StrokeKind::Outside);
                    }
                }
            }
        }
    }
}
