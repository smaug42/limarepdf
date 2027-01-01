//! Turning annotations (#247): text boxes, callouts too, by quarter turns through their
//! `/Rotate`; rectangles and ellipses by any angle; drawings, polygons and polylines about
//! the middle of their points ([`Pdf::turn_points`]). A rectangle or ellipse off a quarter
//! turn is written as a polygon, which every reader draws turned: along the middle of its
//! line, a rectangle's four corners, an ellipse's outline in points whose sides keep within
//! [`ELLIPSE_TOLERANCE`] of it. LimarePDF's own record beside it (`/Shape`,
//! [`crate::page_data`]) says what it is, its size along its own sides and its turn in the
//! page's own space, so that it holds when the page is turned: while it fits the polygon's
//! points LimarePDF lists the polygon as the rectangle or ellipse it is, resizes it along its
//! own sides and draws an ellipse true ([`Pdf::recorded`]). Once another app moves a point, or
//! LimarePDF's own polygon editing does, it no longer fits and the polygon is a plain one. At
//! a quarter turn it is `/Square` or `/Circle` again. Where a shape is listed on the displayed
//! page is [`crate::frame`]'s own box and turn.

use crate::annot_ap;
use crate::annot_write::{pdf_now, PAD};
use crate::budget::{TooComplex, Work};
use crate::form_ap::nums;
use crate::frame;
use crate::matrix::{self as mx, M};
use crate::{Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::{dictionary, Dictionary, Object, ObjectId};

/// The key of a turned rectangle's or ellipse's record in LimarePDF's own data.
const KEY: &[u8] = b"Shape";
/// How far inside an ellipse the sides of the polygon it is written as may come, in points.
pub(crate) const ELLIPSE_TOLERANCE: f32 = 0.25;
/// The fewest and the most points an ellipse is written with: the most is more than one as
/// large as the largest page (14,400 points) needs.
const FEWEST_ELLIPSE: usize = 16;
const MOST_ELLIPSE: usize = 1024;
/// How far a turned shape's points may be from where its record puts them, in points: the
/// file writes them to a thousandth.
const FITS: f32 = 0.01;
/// The least a turned shape's outline may be along either of its sides, in points.
const SMALLEST: f32 = 1.0;

/// A rectangle's or an ellipse's outline: where the middle of its line runs, in the page's
/// own space (user space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Outline {
    pub ellipse: bool,
    pub middle: (f32, f32),
    /// Its width and height along its own sides.
    pub w: f32,
    pub h: f32,
    /// How far its own sides are turned from the page's, in degrees anticlockwise.
    pub angle: f32,
}

impl Outline {
    /// This upright outline with its own sides along the displayed page's (`to_user` takes
    /// the displayed page to the page's own space): where the page is shown turned, a quarter
    /// turn, its sides swapped for an odd one. The same outline, so a turn shown starts from
    /// upright as shown.
    fn shown_upright(self, to_user: M) -> Self {
        let angle = own_angle(to_user, 0.0);
        let (w, h) = match frame::quarter(angle) {
            Some(q) if q % 2 == 1 => (self.h, self.w),
            _ => (self.w, self.h),
        };
        Outline {
            w,
            h,
            angle,
            ..self
        }
    }

    /// A point `(x, y)` along its own sides from its middle, on the page.
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        let m = self.middle;
        frame::turned((m.0 + x, m.1 + y), m, self.angle)
    }

    /// The corners, anticlockwise from its own bottom left, of its box grown by `a` and `b`
    /// half a side each way, turned with it.
    fn corners(&self, a: f32, b: f32) -> [(f32, f32); 4] {
        [(-a, -b), (a, -b), (a, b), (-a, b)].map(|(x, y)| self.at(x, y))
    }

    /// Its points as the polygon it is written as, anticlockwise: a rectangle's four corners
    /// from its own bottom left; an ellipse's [`ellipse_count`] from the end of its width.
    pub(crate) fn points(&self) -> Vec<(f32, f32)> {
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        if !self.ellipse {
            return self.corners(a, b).to_vec();
        }
        let n = ellipse_count(a, b);
        (0..n)
            .map(|i| {
                let t = std::f32::consts::TAU * i as f32 / n as f32;
                self.at(a * t.cos(), b * t.sin())
            })
            .collect()
    }

    /// The points of a cloudy border round an ellipse's outline, two bump radii `c` apart,
    /// as [`annot_ap`] spaces them round an upright one.
    pub(crate) fn cloud_points(&self, c: f32) -> Vec<(f32, f32)> {
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        let m = self.middle;
        let upright = annot_ap::ellipse_points([m.0 - a, m.1 - b, m.0 + a, m.1 + b], c);
        (upright.into_iter())
            .map(|p| frame::turned(p, m, self.angle))
            .collect()
    }

    /// The upright box round it with room for its line `width` wide and a cloudy border's
    /// bumps (`cloud`, their radius), and [`PAD`] more: for its `/Rect`.
    fn room(&self, width: f32, cloud: Option<f32>) -> [f32; 4] {
        let g = width.clamp(0.0, 100.0) / 2.0 + cloud.unwrap_or(0.0);
        let (a, b) = (self.w / 2.0 + g, self.h / 2.0 + g);
        let (x, y) = if self.ellipse {
            let (c, s) = cos_sin(self.angle);
            ((a * c).hypot(b * s), (a * s).hypot(b * c))
        } else {
            let r = mx::aabb(self.corners(a, b));
            ((r[2] - r[0]) / 2.0, (r[3] - r[1]) / 2.0)
        };
        let m = self.middle;
        [m.0 - x - PAD, m.1 - y - PAD, m.0 + x + PAD, m.1 + y + PAD]
    }
}

/// The cosine and sine of `deg`, exact at quarter turns (as [`frame`] turns points).
fn cos_sin(deg: f32) -> (f32, f32) {
    let t = frame::turning(deg);
    (t[0], t[1])
}

/// How many points an ellipse of half-sides `a` and `b` is written with: its sides then keep
/// within [`ELLIPSE_TOLERANCE`] of it, with half of it to spare. A side across a step `d` of
/// the angle round it comes at most `d²/8` of its larger half-side inside it.
fn ellipse_count(a: f32, b: f32) -> usize {
    let r = f64::from(a.max(b).max(0.0));
    let tol = f64::from(ELLIPSE_TOLERANCE) / 2.0;
    let n = (std::f64::consts::TAU * (r / (8.0 * tol)).sqrt()).ceil();
    // A whole number of quarters, so it is the same either way across.
    let n = (n as usize).div_ceil(4) * 4;
    n.clamp(FEWEST_ELLIPSE, MOST_ELLIPSE)
}

/// How far a line `width` wide with a cloudy border of bump radius `cloud` reaches out from
/// its outline: what its own box has round it.
pub(crate) fn reach(width: f32, cloud: Option<f32>) -> f32 {
    width.clamp(0.0, 100.0) / 2.0 + cloud.unwrap_or(0.0)
}

/// The turn on the displayed page (`to_vis` takes the page's own space there) of something
/// turned `angle` degrees anticlockwise in the page's own space: degrees clockwise, from 0 up
/// to 360.
pub(crate) fn shown_turn(to_vis: M, angle: f32) -> f32 {
    let (c, s) = cos_sin(angle);
    let (x, y) = (to_vis[0] * c + to_vis[2] * s, to_vis[1] * c + to_vis[3] * s);
    frame::normal(y.atan2(x).to_degrees())
}

/// [`shown_turn`] back: the angle in the page's own space (`to_user` takes the displayed page
/// there) of a turn `turn` on the displayed page.
fn own_angle(to_user: M, turn: f32) -> f32 {
    shown_turn(to_user, turn)
}

/// How much a matrix stretches lengths.
fn scale(m: M) -> f32 {
    (m[0] * m[3] - m[1] * m[2]).abs().sqrt()
}

/// LimarePDF's record of what a polygon with outline `o` is ([`KEY`]).
fn record_of(o: &Outline) -> Dictionary {
    let is = if o.ellipse { "Ellipse" } else { "Rectangle" };
    dictionary! {
        "Is" => is,
        "Size" => nums(&[o.w, o.h]),
        "Turn" => nums(&[o.angle])[0].clone(),
    }
}

impl Pdf {
    /// What rectangle or ellipse annotation `d` is: a `/Square`'s or `/Circle`'s outline,
    /// inside its `/RD` and half its line (and a cloudy border's bumps where `/RD` leaves no
    /// room for them), as it is drawn; a polygon's whose record fits its points
    /// ([`Pdf::recorded`]), charged to `work`. `None` for anything else, and for one too small
    /// to have an outline.
    pub(crate) fn shape_outline(
        &self,
        d: &Dictionary,
        work: &mut Work,
    ) -> std::result::Result<Option<Outline>, TooComplex> {
        let sub = d.get(b"Subtype").and_then(Object::as_name).ok();
        let ellipse = match sub {
            Some(b"Square") => false,
            Some(b"Circle") => true,
            Some(b"Polygon") => return self.recorded(d, work),
            _ => return Ok(None),
        };
        let Some(rect) = d.get(b"Rect").ok().and_then(|o| self.rect(o)) else {
            return Ok(None);
        };
        let r = self.inner(d, rect);
        let cloud = self.cloud_radius(d);
        let h = self.border(d).0 / 2.0
            + match cloud {
                Some(c) if r == rect => c,
                _ => 0.0,
            };
        let (w, ht) = (r[2] - r[0] - 2.0 * h, r[3] - r[1] - 2.0 * h);
        Ok((w > 0.0 && ht > 0.0).then(|| Outline {
            ellipse,
            middle: frame::middle(r),
            w,
            h: ht,
            angle: 0.0,
        }))
    }

    /// The outline of polygon `d` as LimarePDF's record says it is, while the record fits its
    /// points: as many as the record's shape has, each within [`FITS`] of where the record
    /// puts it about their middle. Its points are charged to `work`, and read only when there
    /// are that many. `None` without a record, or when it doesn't fit.
    pub(crate) fn recorded(
        &self,
        d: &Dictionary,
        work: &mut Work,
    ) -> std::result::Result<Option<Outline>, TooComplex> {
        let Some(rec) = self.piece_in(d, KEY).and_then(|o| o.as_dict().ok()) else {
            return Ok(None);
        };
        let ellipse = match rec.get(b"Is").and_then(Object::as_name) {
            Ok(b"Rectangle") => false,
            Ok(b"Ellipse") => true,
            _ => return Ok(None),
        };
        let size = self.numbers(rec.get(b"Size").ok()).unwrap_or_default();
        let angle = rec.get(b"Turn").ok().and_then(|o| self.num(o));
        let (&[w, h, ..], Some(angle)) = (size.as_slice(), angle) else {
            return Ok(None);
        };
        let sane = |v: f32| v.is_finite() && (SMALLEST..1e6).contains(&v);
        if !(sane(w) && sane(h) && angle.is_finite()) {
            return Ok(None);
        }
        let n = if ellipse {
            ellipse_count(w / 2.0, h / 2.0)
        } else {
            4
        };
        let vertices = d.get(b"Vertices").ok();
        let len = (vertices.and_then(|o| self.doc.dereference(o).ok()))
            .and_then(|(_, o)| o.as_array().ok())
            .map_or(0, Vec::len);
        if len != 2 * n {
            return Ok(None);
        }
        let Some(pts) = self.points_charged(vertices, n, work)? else {
            return Ok(None);
        };
        let sum = pts.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
        let middle = (sum.0 / n as f32, sum.1 / n as f32);
        let o = Outline {
            ellipse,
            middle,
            w,
            h,
            angle,
        };
        let tol = FITS + 1e-6 * middle.0.abs().max(middle.1.abs());
        let fits = (pts.iter().zip(o.points()))
            .all(|(p, q)| (p.0 - q.0).abs() <= tol && (p.1 - q.1).abs() <= tol);
        Ok(fits.then_some(o))
    }

    /// The own box and turn on the displayed page (`to_vis`) of a recorded shape with outline
    /// `o`, its line and bumps reaching `reach` beyond it ([`crate::PageObject::frame`],
    /// [`crate::PageObject::turn`]).
    pub(crate) fn shown_frame(o: &Outline, reach: f32, to_vis: M) -> ([f32; 4], f32) {
        let k = scale(to_vis);
        let (x, y) = mx::apply(to_vis, o.middle.0, o.middle.1);
        let (w, h) = ((o.w / 2.0 + reach) * k, (o.h / 2.0 + reach) * k);
        ([x - w, y - h, x + w, y + h], shown_turn(to_vis, o.angle))
    }

    /// How far annotation `d`'s line and cloudy border reach beyond its outline.
    pub(crate) fn outline_reach(&self, d: &Dictionary) -> f32 {
        reach(self.border(d).0, self.cloud_radius(d))
    }

    /// Turn annotation `id` on page `page_index` (zero-based) by `degrees`, clockwise as the
    /// page is shown, and draw it again: a text box (a callout too) by whole quarter turns
    /// about the middle of its box, its `/Rotate` taken round with it, a callout's line turned
    /// with it; a rectangle or ellipse by any angle about its middle, written as
    /// [`crate::annot_turn`] says; a drawing, polygon or polyline about the middle of its
    /// points. Refused, with nothing changed, for other kinds, a text box turned off a
    /// quarter turn, and a text box another app wrote with characters its font can't write
    /// ([`Pdf::check_box_drawable`]).
    pub fn rotate_annotation(
        &mut self,
        page_index: usize,
        id: (u32, u16),
        degrees: f32,
    ) -> Result<()> {
        let d = self.doc.get_dictionary(id)?;
        let sub = d.get(b"Subtype").and_then(Object::as_name).unwrap_or(b"");
        match sub {
            b"FreeText" => self.turn_text_box(page_index, id, degrees),
            b"Square" | b"Circle" => self.turn_shape(page_index, id, degrees),
            b"Polygon" if self.recorded(d, &mut annot_ap::work())?.is_some() => {
                self.turn_shape(page_index, id, degrees)
            }
            b"Ink" | b"Polygon" | b"PolyLine" => self.turn_points(page_index, id, degrees),
            _ => bail!("this kind of comment can't be turned"),
        }
    }

    /// A rectangle or ellipse turned `degrees` clockwise as shown, about its middle.
    fn turn_shape(&mut self, page_index: usize, id: ObjectId, degrees: f32) -> Result<()> {
        let (to_user, _, _) = self.vis_down(self.page_id_at(page_index)?);
        let to_vis = mx::inv(to_user).ok_or_else(|| anyhow!("degenerate page transform"))?;
        let d = self.doc.get_dictionary(id)?;
        let mut o = (self.shape_outline(d, &mut annot_ap::work())?)
            .ok_or_else(|| anyhow!("the shape is too small to turn"))?;
        if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Polygon") {
            o = o.shown_upright(to_user);
        }
        o.angle = own_angle(to_user, shown_turn(to_vis, o.angle) + degrees);
        self.atomically(|p| p.write_outline(id, o))
    }

    /// Give the rectangle or ellipse `id` on page `page_index` (zero-based) the own box `frame`
    /// turned `turn` degrees clockwise about its middle ([`crate::Annot::frame`],
    /// [`crate::Annot::turn`]; displayed-page points, y down): resized along its own sides,
    /// and turned. Its line keeps its width, inside the box as far as it was, and so do a
    /// cloudy border's bumps. Written as [`crate::annot_turn`] says, and drawn again. Refused
    /// for other kinds, and for a box too small for its line.
    pub fn set_shape_frame(
        &mut self,
        page_index: usize,
        id: (u32, u16),
        frame: [f32; 4],
        turn: f32,
    ) -> Result<()> {
        let (to_user, _, _) = self.vis_down(self.page_id_at(page_index)?);
        let d = self.doc.get_dictionary(id)?;
        let o = (self.shape_outline(d, &mut annot_ap::work())?)
            .ok_or_else(|| anyhow!("not a rectangle or ellipse"))?;
        let g = self.outline_reach(d);
        let k = scale(to_user);
        let (x, y) = frame::middle(frame);
        let o = Outline {
            ellipse: o.ellipse,
            middle: mx::apply(to_user, x, y),
            w: (frame[2] - frame[0]) * k - 2.0 * g,
            h: (frame[3] - frame[1]) * k - 2.0 * g,
            angle: own_angle(to_user, turn),
        };
        let fine = |v: f32| v.is_finite() && v >= SMALLEST;
        if !(fine(o.w) && fine(o.h) && o.middle.0.is_finite() && o.middle.1.is_finite()) {
            bail!("the shape is too small");
        }
        self.atomically(|p| p.write_outline(id, o))
    }

    /// Write `o` as the rectangle or ellipse `id`: at a quarter turn a `/Square` or `/Circle`
    /// whose box is the outline's with room for its line (and a cloudy border's bumps inside
    /// it, as LimarePDF draws them without `/RD`); otherwise a polygon of its points (a cloud,
    /// `/IT /PolygonCloud`, with a cloudy border) with LimarePDF's record of what it is. Its
    /// look, comment, replies, popup and names are kept: it is the same object. Drawn again.
    fn write_outline(&mut self, id: ObjectId, o: Outline) -> Result<()> {
        let d = self.doc.get_dictionary(id)?;
        let width = self.border(d).0;
        let cloud = self.cloud_radius(d);
        let g = reach(width, cloud);
        let sub = if o.ellipse { "Circle" } else { "Square" };
        let record = match frame::quarter(o.angle) {
            Some(q) => {
                let (w, h) = if q % 2 == 1 { (o.h, o.w) } else { (o.w, o.h) };
                let (a, b) = (w / 2.0 + g, h / 2.0 + g);
                let m = o.middle;
                let d = self.doc.get_dictionary_mut(id)?;
                d.set("Subtype", sub);
                d.set("Rect", nums(&[m.0 - a, m.1 - b, m.0 + a, m.1 + b]));
                for k in [&b"Vertices"[..], b"RD"] {
                    d.remove(k);
                }
                if d.get(b"IT").and_then(Object::as_name).ok() == Some(b"PolygonCloud") {
                    d.remove(b"IT");
                }
                None
            }
            None => {
                let v: Vec<f32> = o.points().into_iter().flat_map(|(x, y)| [x, y]).collect();
                let d = self.doc.get_dictionary_mut(id)?;
                d.set("Subtype", "Polygon");
                d.set("Vertices", nums(&v));
                d.set("Rect", nums(&o.room(width, cloud)));
                d.remove(b"RD");
                if cloud.is_some() {
                    d.set("IT", "PolygonCloud");
                }
                Some(record_of(&o))
            }
        };
        self.set_piece_data(id, KEY, record.map(Object::Dictionary))?;
        let d = self.doc.get_dictionary_mut(id)?;
        d.set("M", Object::string_literal(pdf_now()));
        self.draw_annotations(&[id])?;
        Ok(())
    }

    /// The `/Rect` a recorded shape needs with a line `width` wide and a cloudy border of
    /// bump radius `cloud`, or `None` when `d` isn't one.
    pub(crate) fn recorded_room(
        &self,
        d: &Dictionary,
        width: f32,
        cloud: Option<f32>,
    ) -> Result<Option<[f32; 4]>> {
        let o = self.recorded(d, &mut annot_ap::work())?;
        Ok(o.map(|o| o.room(width, cloud)))
    }

    /// Recorded shape `id`, whose outline was `o` before its page was resized (#248), moved
    /// with the page's content: `m` is a scale and a shift in the page's own space. Its points
    /// are written again from the outline moved (an ellipse's count goes by its size) and its
    /// record with it, so that the record still fits them; its box and drawing move as every
    /// annotation's do.
    pub(crate) fn scale_shape(&mut self, id: ObjectId, o: Outline, m: M) -> Result<()> {
        let s = m[0];
        let o = Outline {
            middle: mx::apply(m, o.middle.0, o.middle.1),
            w: o.w * s,
            h: o.h * s,
            ..o
        };
        let v: Vec<f32> = o.points().into_iter().flat_map(|(x, y)| [x, y]).collect();
        self.doc.get_dictionary_mut(id)?.set("Vertices", nums(&v));
        let record = Object::Dictionary(record_of(&o));
        self.set_piece_data(id, KEY, Some(record)).map(drop)
    }

    /// Take LimarePDF's record of what polygon `id` is away: its points no longer make the
    /// rectangle or ellipse it was.
    pub(crate) fn forget_shape(&mut self, id: ObjectId) -> Result<()> {
        self.set_piece_data(id, KEY, None).map(drop)
    }

    /// A text box turned `degrees` (whole quarter turns only), clockwise as shown, about the
    /// middle of its box (a callout's without its line): its `/Rotate` taken round, its box's
    /// sides swapped, a callout's line turned with it and laid out again, then fitted to its
    /// text and drawn again.
    fn turn_text_box(&mut self, page_index: usize, id: ObjectId, degrees: f32) -> Result<()> {
        let Some(q) = frame::quarter(degrees) else {
            bail!("a text box turns by quarter turns");
        };
        if q == 0 {
            return Ok(());
        }
        self.check_box_drawable(id)?;
        let (to_user, _, _) = self.vis_down(self.page_id_at(page_index)?);
        let to_vis = mx::inv(to_user).ok_or_else(|| anyhow!("degenerate page transform"))?;
        let d = self.doc.get_dictionary(id)?;
        let rect = (d.get(b"Rect").ok().and_then(|o| self.rect(o)))
            .ok_or_else(|| anyhow!("the annotation has no box"))?;
        let g = self.box_geometry(d, rect, &mut annot_ap::work())?;
        let inner = self.inner(d, rect);
        let had_rd = d.has(b"RD");
        let line = self.callout_points(d);
        // About the box's middle as shown.
        let shown = mx::transform_rect(to_vis, inner);
        let c = frame::middle(shown);
        let about = mx::mul(
            mx::mul(mx::translate(-c.0, -c.1), frame::turning(degrees)),
            mx::translate(c.0, c.1),
        );
        let m = mx::mul(mx::mul(to_vis, about), to_user);
        let (rect, inner) = (mx::transform_rect(m, rect), mx::transform_rect(m, inner));
        let turn = (g.turn - i64::from(q) * 90).rem_euclid(360);
        self.atomically(|p| {
            let d = p.doc.get_dictionary_mut(id)?;
            match turn {
                0 => drop(d.remove(b"Rotate")),
                t => d.set("Rotate", t),
            }
            d.set("M", Object::string_literal(pdf_now()));
            match line {
                Some((point, knee)) => {
                    let at = |q: (f32, f32)| mx::apply(m, q.0, q.1);
                    p.place_callout(id, inner, at(point), knee.map(at))?;
                }
                None => {
                    d.set("Rect", nums(&rect));
                    if had_rd {
                        let rd = [
                            inner[0] - rect[0],
                            inner[1] - rect[1],
                            rect[2] - inner[2],
                            rect[3] - inner[3],
                        ];
                        d.set("RD", nums(&rd));
                    }
                }
            }
            p.fit_text_box(id)?;
            p.draw_annotations(&[id])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ellipse's points keep within the tolerance: each side's middle, along the line from
    /// the ellipse's middle, no further inside it than that, from small to page-wide ones.
    #[test]
    fn an_ellipse_s_sides_keep_within_a_quarter_point() {
        let sizes = [(5.0, 3.0), (89.0, 29.0), (300.0, 20.0), (7200.0, 7200.0)];
        for (a, b) in sizes.into_iter().chain([(40.0, 400.0)]) {
            let o = Outline {
                ellipse: true,
                middle: (0.0, 0.0),
                w: 2.0 * a,
                h: 2.0 * b,
                angle: 0.0,
            };
            let p = o.points();
            assert!(p.len() < MOST_ELLIPSE, "{a} {b}: {}", p.len());
            for i in 0..p.len() {
                let (q, r) = (p[i], p[(i + 1) % p.len()]);
                let (x, y) = (f64::from(q.0 + r.0) / 2.0, f64::from(q.1 + r.1) / 2.0);
                let rho = ((x / f64::from(a)).powi(2) + (y / f64::from(b)).powi(2)).sqrt();
                let off = x.hypot(y) * (1.0 / rho - 1.0);
                let most = f64::from(ELLIPSE_TOLERANCE);
                assert!(off <= most, "{a} {b}: side {i} {off}");
            }
        }
    }

    /// A turn of something turned in the page's own space shows on a turned page as the page
    /// turns it, and back.
    #[test]
    fn turns_shown_and_back() {
        // Unturned: y flipped. Turned a quarter: as Pdf::vis_down gives it for 612 × 792.
        let flat = [1.0, 0.0, 0.0, -1.0, 0.0, 792.0];
        let quarter = [0.0, 1.0, 1.0, 0.0, 0.0, 0.0];
        for (m, from) in [(flat, 0.0), (quarter, 90.0)] {
            for a in [0.0, 30.0, 90.0, 200.0] {
                let t = shown_turn(m, a);
                assert!((t - frame::normal(from - a)).abs() < 0.01, "{m:?} {a}: {t}");
                let back = own_angle(mx::inv(m).unwrap(), t);
                assert!((back - frame::normal(a)).abs() < 0.01, "{m:?} {a}: {back}");
            }
        }
    }
}
