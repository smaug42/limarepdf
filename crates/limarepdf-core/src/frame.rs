//! An object's own box and its turn (#238), on the displayed page (points, y down): its size
//! as if it weren't turned, about its middle ([`crate::PageObject::frame`]), and how far it
//! is turned there, in degrees clockwise ([`crate::PageObject::turn`]). An upright object's
//! own box is its box. One rule for where a turned object is: its own box's corners turned
//! about its middle ([`corners`]); what takes it from one place to another is the matrix
//! [`reframe`] gives. With them, the plain geometry of what is drawn that core and the app
//! share: a box stretched onto another ([`stretch`]), the box round points ([`points_box`]),
//! and the distances and sides a click on a comment is measured by ([`nearest_on`],
//! [`in_polygon`], [`sides`]).

use crate::matrix::{self as mx, M};

/// Within this many degrees of a quarter turn, a turn is read as that quarter turn: a turn
/// that small is what writing an upright object's numbers leaves, not one meant.
const NEAR_QUARTER: f32 = 0.05;

/// `deg` from 0 up to 360, a quarter turn when it is within [`NEAR_QUARTER`] of one.
pub fn normal(deg: f32) -> f32 {
    let d = deg.rem_euclid(360.0);
    let q = (d / 90.0).round();
    let d = if (d - q * 90.0).abs() <= NEAR_QUARTER {
        q * 90.0
    } else {
        d
    };
    if d >= 360.0 {
        0.0
    } else {
        d
    }
}

/// How many quarter turns `deg` is, when it is a whole number of them (0 for upright).
pub fn quarter(deg: f32) -> Option<u8> {
    let d = normal(deg);
    (d % 90.0 == 0.0).then_some((d / 90.0) as u8)
}

/// The cosine and sine of `deg` degrees, exact for quarter turns.
fn cos_sin(deg: f32) -> (f32, f32) {
    match quarter(deg) {
        Some(0) => (1.0, 0.0),
        Some(1) => (0.0, 1.0),
        Some(2) => (-1.0, 0.0),
        Some(3) => (0.0, -1.0),
        _ => {
            let (s, c) = deg.to_radians().sin_cos();
            (c, s)
        }
    }
}

/// The matrix turning the displayed page `deg` degrees clockwise about its origin.
pub fn turning(deg: f32) -> M {
    let (c, s) = cos_sin(deg);
    [c, s, -s, c, 0.0, 0.0]
}

/// Point `p` turned `deg` degrees clockwise about `about`: `p` itself, exactly, when upright.
pub fn turned(p: (f32, f32), about: (f32, f32), deg: f32) -> (f32, f32) {
    if quarter(deg) == Some(0) {
        return p;
    }
    let (c, s) = cos_sin(deg);
    let (x, y) = (p.0 - about.0, p.1 - about.1);
    (about.0 + x * c - y * s, about.1 + x * s + y * c)
}

/// The middle of a box.
pub fn middle(b: [f32; 4]) -> (f32, f32) {
    ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)
}

/// The corners of own box `frame` turned `turn` degrees about its middle: where its top
/// left, top right, bottom right and bottom left are.
pub fn corners(frame: [f32; 4], turn: f32) -> [(f32, f32); 4] {
    let c = middle(frame);
    [
        (frame[0], frame[1]),
        (frame[2], frame[1]),
        (frame[2], frame[3]),
        (frame[0], frame[3]),
    ]
    .map(|p| turned(p, c, turn))
}

/// The upright box round own box `frame` turned `turn` degrees: the box itself when upright.
pub fn bounds(frame: [f32; 4], turn: f32) -> [f32; 4] {
    match quarter(turn) {
        Some(0 | 2) => frame,
        Some(_) => quartered(frame),
        None => mx::aabb(corners(frame, turn)),
    }
}

/// Whether `p` is in own box `frame` turned `turn` degrees, or within `tol` of it.
pub fn contains(frame: [f32; 4], turn: f32, p: (f32, f32), tol: f32) -> bool {
    let (x, y) = turned(p, middle(frame), -turn);
    x >= frame[0] - tol && x <= frame[2] + tol && y >= frame[1] - tol && y <= frame[3] + tol
}

/// Box `b` turned a quarter about its middle: its width and height swapped.
fn quartered(b: [f32; 4]) -> [f32; 4] {
    let ((cx, cy), w, h) = (middle(b), b[2] - b[0], b[3] - b[1]);
    [cx - h / 2.0, cy - w / 2.0, cx + h / 2.0, cy + w / 2.0]
}

/// The turn of something drawn with its own across direction `across` and its own up `up`
/// on the displayed page: the way across points, in degrees clockwise. One drawn mirrored
/// (`up` on the other side) reads as well from across pointing back, so of the two, the
/// one nearer upright, the clockwise one when they are as near. None when it has no across.
pub(crate) fn turn_of(across: (f32, f32), up: (f32, f32)) -> Option<f32> {
    let len = across.0.hypot(across.1);
    if !(len.is_finite() && len > 1e-9) {
        return None;
    }
    let a = across.1.atan2(across.0).to_degrees();
    let mirrored = across.0 * up.1 - across.1 * up.0 > 0.0;
    let signed = |d: f32| {
        let d = d.rem_euclid(360.0);
        if d > 180.0 {
            d - 360.0
        } else {
            d
        }
    };
    let (a, b) = (signed(a), signed(a + 180.0));
    let pick = if mirrored && (b.abs() < a.abs() || (b.abs() == a.abs() && b > a)) {
        b
    } else {
        a
    };
    Some(normal(pick))
}

/// The own box, turned `turn` degrees, of something whose box is `bbox` and whose drawing
/// reaches `points` (displayed page), and `reach` further on each side (a stroke's half
/// width): for an object turned a whole number of quarters, its box, turned back about its
/// middle.
pub(crate) fn own_box(
    bbox: [f32; 4],
    turn: f32,
    points: impl IntoIterator<Item = (f32, f32)>,
    reach: f32,
) -> [f32; 4] {
    match quarter(turn) {
        Some(0 | 2) => return bbox,
        Some(_) => return quartered(bbox),
        None => {}
    }
    let back = mx::aabb(points.into_iter().map(|p| turned(p, (0.0, 0.0), -turn)));
    if !back.iter().all(|v| v.is_finite()) {
        return bbox;
    }
    let w = back[2] - back[0] + 2.0 * reach;
    let h = back[3] - back[1] + 2.0 * reach;
    let (cx, cy) = turned(middle(back), (0.0, 0.0), turn);
    [cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0]
}

/// The displayed-page matrix taking what is in own box `from` turned `from_turn` degrees to
/// own box `to` turned `to_turn`: stretched along its own sides, then turned about its
/// middle. A side of no length keeps its size.
pub fn reframe(from: [f32; 4], from_turn: f32, to: [f32; 4], to_turn: f32) -> M {
    let (ow, oh) = (from[2] - from[0], from[3] - from[1]);
    let (nw, nh) = (to[2] - to[0], to[3] - to[1]);
    let sx = if ow > 1e-3 { nw / ow } else { 1.0 };
    let sy = if oh > 1e-3 { nh / oh } else { 1.0 };
    if quarter(from_turn).is_some() && quarter(from_turn) == quarter(to_turn) {
        // Turned the same whole quarters: the upright box round it corner to corner, as a
        // box always moved.
        let (a, b) = (bounds(from, from_turn), bounds(to, to_turn));
        let (aw, ah, bw, bh) = (a[2] - a[0], a[3] - a[1], b[2] - b[0], b[3] - b[1]);
        let sx = if aw > 1e-3 { bw / aw } else { 1.0 };
        let sy = if ah > 1e-3 { bh / ah } else { 1.0 };
        return [sx, 0.0, 0.0, sy, b[0] - a[0] * sx, b[1] - a[1] * sy];
    }
    let (fc, tc) = (middle(from), middle(to));
    let steps = [
        mx::translate(-fc.0, -fc.1),
        turning(-from_turn),
        [sx, 0.0, 0.0, sy, 0.0, 0.0],
        turning(to_turn),
        mx::translate(tc.0, tc.1),
    ];
    steps.into_iter().fold(mx::ID, mx::mul)
}

/// The matrix taking box `from` onto box `to` along the page's own sides (both in one space):
/// stretched each way as far as the box is, and moved with it; a side under a hundredth of a
/// point long keeps its length. How moving or resizing an annotation carries its lines and
/// points ([`crate::Pdf::move_annotation`]), and so where the app shows them while it drags.
pub fn stretch(from: [f32; 4], to: [f32; 4]) -> M {
    let scale = |o: f32, n: f32| if o > 0.01 { n / o } else { 1.0 };
    let sx = scale(from[2] - from[0], to[2] - to[0]);
    let sy = scale(from[3] - from[1], to[3] - to[1]);
    [sx, 0.0, 0.0, sy, to[0] - from[0] * sx, to[1] - from[1] * sy]
}

/// Where point `p` in box `from` goes as the box becomes `to` ([`stretch`]).
pub fn carried(from: [f32; 4], to: [f32; 4], p: (f32, f32)) -> (f32, f32) {
    mx::apply(stretch(from, to), p.0, p.1)
}

/// The box round `points`: its middle is what a drawing, polygon or polyline turns about
/// ([`crate::Pdf::rotate_annotation`]). With no points, a box the wrong way round.
pub fn points_box(points: impl IntoIterator<Item = (f32, f32)>) -> [f32; 4] {
    let start = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    points.into_iter().fold(start, |b, (x, y)| {
        [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
    })
}

/// The distance from `a` to `b`.
pub fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The point of the segment from `a` to `b` nearest `p`.
pub fn nearest_on(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    let along = ((p.0 - a.0) * x + (p.1 - a.1) * y) / (x * x + y * y).max(1e-6);
    let t = along.clamp(0.0, 1.0);
    (a.0 + x * t, a.1 + y * t)
}

/// Whether `p` is inside the polygon of corners `pts` (even-odd).
pub fn in_polygon(p: (f32, f32), pts: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = pts.len().wrapping_sub(1);
    for (i, &(x, y)) in pts.iter().enumerate() {
        let (xj, yj) = pts[j];
        if (y > p.1) != (yj > p.1) && p.0 < (xj - x) * (p.1 - y) / (yj - y) + x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The sides through points `pts`, the closing one too when `closed` and there are three or
/// more: each from its first point's index.
pub fn sides(
    pts: &[(f32, f32)],
    closed: bool,
) -> impl Iterator<Item = (usize, (f32, f32), (f32, f32))> + '_ {
    let n = pts.len();
    let open = !(closed && n >= 3);
    let count = n.saturating_sub(usize::from(open));
    (0..count).map(move |i| (i, pts[i % n], pts[(i + 1) % n]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    #[test]
    fn a_turn_is_read_from_the_way_across_points_clockwise() {
        let (s, c) = 30f32.to_radians().sin_cos();
        // y down: pointing down the page is clockwise.
        assert!((turn_of((c, s), (s, -c)).unwrap() - 30.0).abs() < 1e-3);
        assert_eq!(turn_of((1.0, 0.0), (0.0, -1.0)), Some(0.0));
        assert_eq!(turn_of((0.0, 1.0), (1.0, 0.0)), Some(90.0));
        assert_eq!(turn_of((-1.0, 0.0), (0.0, 1.0)), Some(180.0));
        // Mirrored: the reading nearer upright.
        assert_eq!(turn_of((-1.0, 0.0), (0.0, -1.0)), Some(0.0));
        assert_eq!(turn_of((1.0, 0.0), (0.0, 1.0)), Some(0.0));
        assert_eq!(turn_of((0.0, 1.0), (-1.0, 0.0)), Some(90.0));
        assert_eq!(turn_of((0.0, -1.0), (1.0, 0.0)), Some(90.0));
        // Written numbers' rounding is no turn.
        assert_eq!(turn_of((1.0, 1e-5), (0.0, -1.0)), Some(0.0));
        assert_eq!(turn_of((0.0, 0.0), (0.0, -1.0)), None);
    }

    #[test]
    fn a_box_turned_and_back_is_where_it_was() {
        let f = [100.0, 200.0, 300.0, 250.0];
        let c = corners(f, 30.0);
        assert!(near(turned(c[0], middle(f), -30.0), (100.0, 200.0)));
        assert!(contains(f, 30.0, middle(f), 0.0));
        assert!(contains(f, 30.0, c[2], 0.01));
        // The upright box's corner is outside the box turned.
        assert!(!contains(f, 30.0, (100.0, 200.0), 0.0));
        assert_eq!(bounds(f, 0.0), f);
        assert_eq!(bounds(f, 90.0), [175.0, 125.0, 225.0, 325.0]);
        assert_eq!(corners(f, 90.0)[0], (225.0, 125.0));
    }

    #[test]
    fn reframing_takes_one_turned_box_to_another() {
        let (a, b) = ([0.0, 0.0, 100.0, 50.0], [200.0, 100.0, 400.0, 150.0]);
        let m = reframe(a, 30.0, b, 75.0);
        for (p, q) in corners(a, 30.0).into_iter().zip(corners(b, 75.0)) {
            assert!(near(mx::apply(m, p.0, p.1), q), "{p:?} {q:?}");
        }
        assert_eq!(reframe(a, 0.0, b, 0.0), [2.0, 0.0, 0.0, 1.0, 200.0, 100.0]);
        // A quarter turn about the middle, exactly.
        let m = reframe(a, 0.0, a, 90.0);
        assert_eq!(mx::apply(m, 0.0, 0.0), (75.0, -25.0));
    }

    #[test]
    fn a_box_stretched_onto_another_carries_its_points() {
        let (a, b) = ([100.0, 100.0, 200.0, 150.0], [300.0, 200.0, 500.0, 300.0]);
        assert_eq!(stretch(a, b), [2.0, 0.0, 0.0, 2.0, 100.0, 0.0]);
        assert_eq!(carried(a, b, (150.0, 125.0)), (400.0, 250.0));
        // A side with no length keeps its length, moved with the box.
        let (flat, to) = ([100.0, 100.0, 200.0, 100.0], [0.0, 50.0, 50.0, 90.0]);
        assert_eq!(carried(flat, to, (200.0, 100.0)), (50.0, 50.0));
        let pts = [(3.0, 1.0), (-2.0, 4.0), (0.0, 0.0)];
        assert_eq!(points_box(pts), [-2.0, 0.0, 3.0, 4.0]);
        let none = points_box(std::iter::empty());
        assert!(none[0] > none[2] && none[1] > none[3], "{none:?}");
    }

    #[test]
    fn a_point_is_measured_to_sides_and_inside_a_polygon() {
        let tri = [(0.0, 0.0), (10.0, 0.0), (5.0, 10.0)];
        assert!(in_polygon((5.0, 3.0), &tri));
        assert!(!in_polygon((1.0, 8.0), &tri));
        assert_eq!(nearest_on((5.0, -3.0), (0.0, 0.0), (10.0, 0.0)), (5.0, 0.0));
        assert_eq!(nearest_on((-4.0, 3.0), (0.0, 0.0), (10.0, 0.0)), (0.0, 0.0));
        assert_eq!(distance((0.0, 0.0), (3.0, 4.0)), 5.0);
        let closed: Vec<_> = sides(&tri, true).map(|(i, ..)| i).collect();
        assert_eq!(closed, [0, 1, 2]);
        assert_eq!(sides(&tri, false).last(), Some((1, tri[1], tri[2])));
        // Two points are one side, closed or not.
        assert_eq!(sides(&tri[..2], true).count(), 1);
    }
}
