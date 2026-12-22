//! Callouts (#243): text boxes with a line to what they point at, as Acrobat's Callout tool
//! writes them: a `/FreeText` of intent `/FreeTextCallout`, its line in `/CL` (in the page's
//! own space: the point, a knee where it bends, and its end on the box; or the point and the
//! end), an arrowhead at the point in `/LE`, and the box's place inside `/Rect`, which holds
//! the line too, in `/RD`. [`crate::annot_ap`] draws them. One rule lays a callout out
//! ([`Pdf::place_callout`]): its line ends at the middle of the box's side nearest the knee
//! (the point, without one), and its `/Rect` and `/RD` hold the box and the line. Moving the
//! box alone, its point or its knee, turning it (`annot_turn.rs`) and fitting its box to its
//! text (`annot_write.rs`) lay it out again; moving it whole takes everything with it.

use crate::annot_ap::arrow_size;
use crate::annot_write::{pdf_now, set_text, text_style, PAD, PRINT};
use crate::embed::check_writable;
use crate::form_ap::nums;
use crate::matrix as mx;
use crate::{FontChoice, Pdf, Result, TextStyle};
use anyhow::bail;
use lopdf::{dictionary, Dictionary, Object, ObjectId};

/// The furthest a new callout's knee is out from its box, in points.
const KNEE: f32 = 24.0;

/// A callout's point, and its knee when its line bends.
pub(crate) type PointKnee = ((f32, f32), Option<(f32, f32)>);

/// The middle of the side of box `b` nearest `q`, and the way out of the box from it.
fn nearest_side(b: [f32; 4], q: (f32, f32)) -> ((f32, f32), (f32, f32)) {
    let (mx, my) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let sides = [
        ((b[0], my), (-1.0, 0.0)),
        ((b[2], my), (1.0, 0.0)),
        ((mx, b[1]), (0.0, -1.0)),
        ((mx, b[3]), (0.0, 1.0)),
    ];
    let far = |s: &((f32, f32), (f32, f32))| (s.0 .0 - q.0).hypot(s.0 .1 - q.1);
    (sides.into_iter())
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or(sides[0])
}

/// A new callout's knee: out from the middle of the box's side nearest the point, half way
/// to the point that way and no more than [`KNEE`]; `None` when that is less than a point,
/// the point being beside the box or in it.
fn new_knee(b: [f32; 4], point: (f32, f32)) -> Option<(f32, f32)> {
    let (end, out) = nearest_side(b, point);
    let k = (((point.0 - end.0) * out.0 + (point.1 - end.1) * out.1) / 2.0).min(KNEE);
    (k >= 1.0).then_some((end.0 + out.0 * k, end.1 + out.1 * k))
}

/// The line a new callout with box `b` and its point at `point` gets ([`Pdf::add_callout`]):
/// from the point, through a knee out from the box's side nearest it (none when the point is
/// beside the box or in it), to the middle of the box's side nearest the knee. The same in
/// displayed-page points as in the page's own space: for showing it while it is placed.
pub fn callout_line(b: [f32; 4], point: (f32, f32)) -> Vec<(f32, f32)> {
    let knee = new_knee(b, point);
    std::iter::once(point)
        .chain(knee)
        .chain([callout_end(b, knee.unwrap_or(point))])
        .collect()
}

/// Where a callout's line ends on its box `b`, coming from `from` (its knee, or its point
/// without one): the middle of the box's side nearest it, as [`Pdf::place_callout`] lays it
/// out. The same in displayed-page points as in the page's own space.
pub fn callout_end(b: [f32; 4], from: (f32, f32)) -> (f32, f32) {
    nearest_side(b, from).0
}

/// A callout's line drawn `width` wide (its border's, or 1 without one), as
/// [`crate::annot_ap`] draws it.
fn line_width(border: f32) -> f32 {
    if border > 0.0 {
        border
    } else {
        1.0
    }
}

impl Pdf {
    /// Write `text` on page `page_index` (zero-based) in a callout: a text box filling `rect`,
    /// set as `style` says (as [`Pdf::add_text_box`] sets one), with a line from `point`
    /// (displayed-page points, y down) bent at a knee out from the box's side nearest it, an
    /// open arrowhead at the point when `arrow`. Returns its id. Text its font can't write is
    /// refused, with nothing changed.
    #[allow(clippy::too_many_arguments)]
    pub fn add_callout(
        &mut self,
        page_index: usize,
        point: (f32, f32),
        rect: [f32; 4],
        text: &str,
        style: &TextStyle,
        arrow: bool,
        author: &str,
    ) -> Result<(u32, u16)> {
        if rect[2] - rect[0] < 1.0 || rect[3] - rect[1] < 1.0 {
            bail!("the callout's box is too small");
        }
        check_writable(FontChoice::default(), text)?;
        let page = self.page_id_at(page_index)?;
        let (to_user, _, _) = self.vis_down(page);
        let b = mx::transform_rect(to_user, rect);
        let p = mx::apply(to_user, point.0, point.1);
        if !(p.0.is_finite() && p.1.is_finite()) {
            bail!("a point isn't a number");
        }
        let line: Vec<f32> = (callout_line(b, p).into_iter())
            .flat_map(|(x, y)| [x, y])
            .collect();
        // Laid out ([`Pdf::place_callout`]) when it is fitted to its text.
        let mut d = dictionary! {
            "Subtype" => "FreeText",
            "IT" => "FreeTextCallout",
            "Rect" => nums(&b),
            "CL" => nums(&line),
            "F" => PRINT,
        };
        if arrow {
            d.set("LE", "OpenArrow");
        }
        let turn = self.page_rotation(page);
        if turn != 0 {
            d.set("Rotate", turn);
        }
        set_text(&mut d, "Contents", text);
        text_style(&mut d, style);
        self.insert_annot(page, d, author)
    }

    /// A callout's point and knee, as its `/CL` has them (in the page's own space): `None`
    /// for an annotation without a line of two or three points, which isn't one.
    pub(crate) fn callout_points(&self, d: &Dictionary) -> Option<PointKnee> {
        if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"FreeText") {
            return None;
        }
        let p = self.points_upto(d.get(b"CL").ok(), 3)?;
        match p[..] {
            [point, _] => Some((point, None)),
            [point, knee, _] => Some((point, Some(knee))),
            _ => None,
        }
    }

    /// Whether callout `d` has an arrowhead at its point.
    pub(crate) fn callout_arrow(&self, d: &Dictionary) -> bool {
        let ends = self.line_ends(d);
        ends.first().is_some_and(|e| e.as_slice() != b"None")
    }

    /// Lay callout `id` out with its box `b` and its line from `point` through `knee` (the
    /// page's own space): the line's end at the middle of the box's side nearest the knee (the
    /// point, without one), `/Rect` round the box and the line with room for its width and
    /// arrowhead, and `/RD` placing the box inside it. Not drawn here.
    pub(crate) fn place_callout(
        &mut self,
        id: ObjectId,
        b: [f32; 4],
        point: (f32, f32),
        knee: Option<(f32, f32)>,
    ) -> Result<()> {
        let d = self.doc.get_dictionary(id)?;
        let w = line_width(self.border(d).0);
        let arrow = match self.callout_arrow(d) {
            true => arrow_size(w),
            false => 0.0,
        };
        let pad = w / 2.0 + PAD + arrow;
        let end = callout_end(b, knee.unwrap_or(point));
        let line: Vec<(f32, f32)> = std::iter::once(point).chain(knee).chain([end]).collect();
        let l = mx::aabb(line.iter().copied());
        let r = [
            b[0].min(l[0] - pad),
            b[1].min(l[1] - pad),
            b[2].max(l[2] + pad),
            b[3].max(l[3] + pad),
        ];
        let rd = [b[0] - r[0], b[1] - r[1], r[2] - b[2], r[3] - b[3]];
        let flat: Vec<f32> = line.into_iter().flat_map(|(x, y)| [x, y]).collect();
        let d = self.doc.get_dictionary_mut(id)?;
        d.set("Rect", nums(&r));
        d.set("RD", nums(&rd));
        d.set("CL", nums(&flat));
        Ok(())
    }

    /// Callout `id`'s box and line, checked to be one that can be drawn again
    /// ([`Pdf::check_box_drawable`]).
    fn callout_parts(&self, id: ObjectId) -> Result<([f32; 4], PointKnee)> {
        let d = self.doc.get_dictionary(id)?;
        let Some(line) = self.callout_points(d) else {
            bail!("not a callout");
        };
        let Some(rect) = d.get(b"Rect").ok().and_then(|o| self.rect(o)) else {
            bail!("the callout has no box");
        };
        self.check_box_drawable(id)?;
        Ok((self.inner(d, rect), line))
    }

    /// Move or resize callout `id`'s box on page `page_index` (zero-based) to `rect`
    /// (displayed-page points, y down), as dragging it does: its point and knee stay where
    /// they are, its line's end following the box ([`Pdf::place_callout`]). Drawn again.
    pub fn set_callout_box(
        &mut self,
        page_index: usize,
        id: (u32, u16),
        rect: [f32; 4],
    ) -> Result<()> {
        let (to_user, _, _) = self.vis_down(self.page_id_at(page_index)?);
        let b = mx::transform_rect(to_user, rect);
        if !(b[2] - b[0] >= 1.0 && b[3] - b[1] >= 1.0) {
            bail!("the callout's box is too small");
        }
        let (_, (point, knee)) = self.callout_parts(id)?;
        self.atomically(|p| {
            p.place_callout(id, b, point, knee)?;
            p.redraw_callout(id)
        })
    }

    /// Move callout `id`'s point and knee on page `page_index` (zero-based) to `point` and
    /// `knee` (displayed-page points, y down; `None` for a line without one), as their handles
    /// do: its box stays, its line's end following the knee. Drawn again.
    pub fn set_callout_points(
        &mut self,
        page_index: usize,
        id: (u32, u16),
        point: (f32, f32),
        knee: Option<(f32, f32)>,
    ) -> Result<()> {
        let (to_user, _, _) = self.vis_down(self.page_id_at(page_index)?);
        let user = |q: (f32, f32)| mx::apply(to_user, q.0, q.1);
        let (point, knee) = (user(point), knee.map(user));
        let all = std::iter::once(point).chain(knee);
        if !all.into_iter().all(|q| q.0.is_finite() && q.1.is_finite()) {
            bail!("a point isn't a number");
        }
        let (b, _) = self.callout_parts(id)?;
        self.atomically(|p| {
            p.place_callout(id, b, point, knee)?;
            p.redraw_callout(id)
        })
    }

    /// Give callout `id` an open arrowhead at its point, or none, its box making room for it.
    /// Drawn again.
    pub fn set_callout_arrow(&mut self, id: (u32, u16), arrow: bool) -> Result<()> {
        let (b, (point, knee)) = self.callout_parts(id)?;
        self.atomically(|p| {
            let d = p.doc.get_dictionary_mut(id)?;
            match arrow {
                true => d.set("LE", "OpenArrow"),
                false => {
                    d.remove(b"LE");
                }
            }
            p.place_callout(id, b, point, knee)?;
            p.redraw_callout(id)
        })
    }

    /// Date a callout's change and draw it again.
    fn redraw_callout(&mut self, id: ObjectId) -> Result<()> {
        let d = self.doc.get_dictionary_mut(id)?;
        d.set("M", Object::string_literal(pdf_now()));
        self.draw_annotations(&[id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The end goes to the middle of the side nearest; the knee out from it, half way to the
    /// point and no further than 24 points, none for a point beside the box.
    #[test]
    fn a_callout_s_knee_and_end() {
        let b = [100.0, 100.0, 200.0, 140.0];
        assert_eq!(nearest_side(b, (0.0, 120.0)).0, (100.0, 120.0));
        assert_eq!(nearest_side(b, (150.0, 300.0)).0, (150.0, 140.0));
        assert_eq!(new_knee(b, (0.0, 120.0)), Some((76.0, 120.0)));
        assert_eq!(new_knee(b, (80.0, 120.0)), Some((90.0, 120.0)));
        assert_eq!(new_knee(b, (101.0, 120.0)), None);
    }
}
