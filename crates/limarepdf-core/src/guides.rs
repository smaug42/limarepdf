//! Guides (#242): lines placed on a page to line things up against, kept with the
//! document in the page's own data for LimarePDF (`/Guides`, [`crate::page_data`]), which
//! other apps ignore. They are kept as lines across the page's paper, in its own space
//! (`/X`, where its x is each number, and `/Y`), so a page turned or cropped keeps them on
//! the same spot of it; [`Pdf::guides`] and [`Pdf::set_guides`] give and take those on the
//! page as shown, in points from its top-left, y down. One the page's crop cuts away stays
//! in the file and shows again when the crop is taken away. Remove hidden data's private
//! data takes them away; a page copied, extracted or inserted takes its own with it.

use crate::matrix::M;
use crate::{Pdf, Result};
use anyhow::ensure;
use lopdf::{Dictionary, Object, ObjectId};

/// The guides' key in the page's private data for LimarePDF.
const KEY: &[u8] = b"Guides";

/// The most guides a page keeps: the rest of a damaged list are left out.
const MOST: usize = 500;

/// A guide on the page as shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    /// An upright guide, as dragged from the left ruler, at `at` across; else a level one,
    /// as dragged from the top ruler, at `at` down.
    pub upright: bool,
    /// Where it is, in points from the page's left edge (upright) or top edge (level).
    pub at: f32,
}

/// A line across a page's paper, in its own space: where its x is `v` (`x`), else its y.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    x: bool,
    v: f32,
}

/// `v` to a hundredth of a point, as a guide is written.
fn round(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// Line `l` on the page as `m` shows it (from the page as shown to its own space, a turn of
/// a quarter or a half at most, [`Pdf::vis_down`]). A page turned a quarter shows the
/// paper's upright lines level, and its level lines upright.
fn shown(m: &M, l: Line) -> Guide {
    let [a, b, c, d, e, f] = *m;
    let quarter = a == 0.0;
    // Its own x is a·x + c·y + e of the page as shown, its y b·x + d·y + f.
    let (upright, k, o) = match (l.x, quarter) {
        (true, false) => (true, a, e),
        (true, true) => (false, c, e),
        (false, false) => (false, d, f),
        (false, true) => (true, b, f),
    };
    Guide {
        upright,
        at: (l.v - o) / k,
    }
}

/// Guide `g` on the page `m` shows, as a line across its paper ([`shown`]'s other way).
fn paper(m: &M, g: &Guide) -> Line {
    let [a, b, c, d, e, f] = *m;
    let quarter = a == 0.0;
    let (x, v) = match (g.upright, quarter) {
        (true, false) => (true, a * g.at + e),
        (true, true) => (false, b * g.at + f),
        (false, false) => (false, d * g.at + f),
        (false, true) => (true, c * g.at + e),
    };
    Line { x, v: round(v) }
}

impl Pdf {
    /// The lines kept on page `page`, in the order kept; none where the entry isn't as
    /// LimarePDF writes it, and only the numbers of a list.
    fn guide_lines(&self, page: ObjectId) -> Vec<Line> {
        let Some(d) = self.page_data(page, KEY).and_then(|o| o.as_dict().ok()) else {
            return Vec::new();
        };
        let list = |key: &[u8]| {
            let o = d.get(key).ok().and_then(|o| self.doc.dereference(o).ok());
            o.and_then(|(_, o)| o.as_array().ok())
        };
        let mut lines = Vec::new();
        for (x, key) in [(true, &b"X"[..]), (false, b"Y")] {
            let nums = list(key).into_iter().flatten();
            for v in nums.filter_map(|n| n.as_float().ok()) {
                if v.is_finite() {
                    lines.push(Line { x, v });
                }
            }
        }
        lines.truncate(MOST);
        lines
    }

    /// The guides on the page at `index` (0-based) as it is shown, the upright ones first,
    /// each kind from the left or top; none where the page keeps none, or keeps them in a
    /// way LimarePDF doesn't write.
    pub fn guides(&self, index: usize) -> Result<Vec<Guide>> {
        Ok(self.guides_of(self.page_id_at(index)?))
    }

    /// The pages (0-based, in order) with guides on them as shown.
    pub fn pages_with_guides(&self) -> Vec<usize> {
        let ids = self.page_ids();
        (0..ids.len())
            .filter(|&i| !self.guides_of(ids[i]).is_empty())
            .collect()
    }

    /// [`Pdf::guides`] of the page with object `page`.
    fn guides_of(&self, page: ObjectId) -> Vec<Guide> {
        let lines = self.guide_lines(page);
        if lines.is_empty() {
            return Vec::new();
        }
        let (m, w, h) = self.vis_down(page);
        let on = |g: &Guide| (0.0..=if g.upright { w } else { h }).contains(&g.at);
        let lines = lines.into_iter();
        let mut guides: Vec<Guide> = lines.map(|l| shown(&m, l)).filter(on).collect();
        guides.sort_by(|a, b| (b.upright.cmp(&a.upright)).then(a.at.total_cmp(&b.at)));
        guides.dedup();
        guides
    }

    /// Make `guides` the guides on the page at `index` (0-based) as it is shown, in place of
    /// those there, and date the page's change; any off the page are left out. Those the
    /// page's crop cuts away stay (they show again with the crop taken away). The same
    /// guides again, or none where there are none, change nothing.
    pub fn set_guides(&mut self, index: usize, guides: &[Guide]) -> Result<()> {
        ensure!(
            guides.iter().all(|g| g.at.is_finite()),
            "a guide's place isn't a number"
        );
        let page = self.page_id_at(index)?;
        let (m, w, h) = self.vis_down(page);
        let on = |g: &Guide| (0.0..=if g.upright { w } else { h }).contains(&g.at);
        let was = self.guide_lines(page);
        let mut lines: Vec<Line> = (was.iter().copied())
            .filter(|&l| !on(&shown(&m, l)))
            .collect();
        lines.extend(guides.iter().filter(|g| on(g)).map(|g| paper(&m, g)));
        lines.sort_by(|a, b| (!a.x).cmp(&!b.x).then(a.v.total_cmp(&b.v)));
        lines.dedup();
        lines.truncate(MOST);
        if lines == was {
            return Ok(());
        }
        self.write_lines(page, &lines)
    }

    /// Page `page`'s guides moved with its content when it is resized (#248): each line across
    /// its paper taken where `m` (a scale and a shift in the page's own space) takes it.
    /// Nothing is written where the page has none.
    pub(crate) fn scale_guides(&mut self, page: ObjectId, m: M) -> Result<()> {
        let lines = self.guide_lines(page);
        if lines.is_empty() {
            return Ok(());
        }
        let [a, _, _, d, e, f] = m;
        let moved: Vec<Line> = (lines.into_iter())
            .map(|l| Line {
                x: l.x,
                v: round(if l.x { a * l.v + e } else { d * l.v + f }),
            })
            .collect();
        self.write_lines(page, &moved)
    }

    /// Make `lines` page `page`'s guides, and date the page's change; none takes the entry
    /// away.
    fn write_lines(&mut self, page: ObjectId, lines: &[Line]) -> Result<()> {
        if lines.is_empty() {
            return self.set_page_data(page, KEY, None);
        }
        let mut d = Dictionary::new();
        for (x, key) in [(true, "X"), (false, "Y")] {
            let nums: Vec<Object> = (lines.iter().filter(|l| l.x == x))
                .map(|l| Object::from(l.v))
                .collect();
            if !nums.is_empty() {
                d.set(key, nums);
            }
        }
        self.set_page_data(page, KEY, Some(Object::Dictionary(d)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    fn up(at: f32) -> Guide {
        Guide { upright: true, at }
    }

    fn level(at: f32) -> Guide {
        Guide { upright: false, at }
    }

    /// A Letter page.
    fn letter() -> Pdf {
        let mut pdf = Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        pdf
    }

    /// The `/Guides` kept on the first page.
    fn kept(pdf: &Pdf) -> Option<Object> {
        pdf.page_data(pdf.page_ids()[0], KEY).cloned()
    }

    /// Kept as lines across the paper, a level guide by the paper's y (from its foot); read
    /// back on the page as shown, the upright ones first, from the left or top, to a
    /// hundredth of a point. Set again the same, or none where there are none, the page
    /// isn't touched; set to none, the entry goes.
    #[test]
    fn guides_are_kept_as_lines_across_the_paper() {
        let mut pdf = letter();
        pdf.set_guides(0, &[]).unwrap();
        let page = pdf.page_ids()[0];
        assert!(!pdf.doc.get_dictionary(page).unwrap().has(b"LastModified"));
        let set = [up(300.504), level(100.0), up(72.0), level(100.0)];
        pdf.set_guides(0, &set).unwrap();
        let lines = dictionary! {
            "X" => vec![72.0.into(), 300.5.into()],
            "Y" => vec![692.0.into()],
        };
        assert_eq!(kept(&pdf), Some(Object::Dictionary(lines)));
        assert_eq!(pdf.guides(0).unwrap(), [up(72.0), up(300.5), level(100.0)]);
        let read = pdf.guides(0).unwrap();
        let d = pdf.doc.get_dictionary_mut(page).unwrap();
        d.remove(b"LastModified");
        pdf.set_guides(0, &read).unwrap();
        assert!(!pdf.doc.get_dictionary(page).unwrap().has(b"LastModified"));
        // Off the page, left out.
        let off = [up(-1.0), level(800.0), up(612.0)];
        pdf.set_guides(0, &off).unwrap();
        assert_eq!(pdf.guides(0).unwrap(), [up(612.0)]);
        pdf.set_guides(0, &[]).unwrap();
        assert_eq!(kept(&pdf), None);
        assert!(pdf.guides(0).unwrap().is_empty());
        assert!(pdf.set_guides(0, &[up(f32::NAN)]).is_err());
        assert!(pdf.set_guides(1, &[up(1.0)]).is_err());
    }

    /// The plan's case: guides set, then the page turned a quarter and cropped: they stay on
    /// the same spot of the paper, the upright one level, 100 points from the paper's left
    /// now 50 from the cropped page's top. One the crop cuts away stays in the file, showing
    /// again when the crop goes; guides set meanwhile keep it.
    #[test]
    fn a_page_turned_or_cropped_keeps_its_guides_on_the_same_spot_of_the_paper() {
        let mut pdf = letter();
        pdf.set_guides(0, &[up(100.0), level(200.0)]).unwrap();
        pdf.rotate_pages(&[0], 90).unwrap();
        // Turned clockwise: the paper's left edge along the top, its top down the right.
        assert_eq!(pdf.guides(0).unwrap(), [up(592.0), level(100.0)]);
        pdf.crop_page(0, [50.0, 0.0, 612.0, 792.0]).unwrap();
        assert_eq!(pdf.guides(0).unwrap(), [up(592.0), level(50.0)]);
        pdf.crop_page(0, [150.0, 0.0, 612.0, 792.0]).unwrap();
        assert_eq!(pdf.guides(0).unwrap(), [up(592.0)]);
        pdf.set_guides(0, &[up(592.0), up(10.0)]).unwrap();
        pdf.crop_page(0, [0.0, 0.0, 612.0, 792.0]).unwrap();
        assert_eq!(pdf.guides(0).unwrap(), [up(10.0), up(592.0), level(100.0)]);
        // Turned a half: from the other side.
        let mut pdf = letter();
        pdf.set_guides(0, &[up(100.0), level(200.0)]).unwrap();
        pdf.rotate_pages(&[0], 180).unwrap();
        assert_eq!(pdf.guides(0).unwrap(), [up(512.0), level(592.0)]);
        pdf.rotate_pages(&[0], 90).unwrap();
        assert_eq!(pdf.guides(0).unwrap(), [up(200.0), level(512.0)]);
    }

    /// Guides and the paragraphs' frames are kept side by side in the page's data: setting
    /// either keeps the other.
    #[test]
    fn guides_are_kept_beside_the_paragraphs_frames() {
        use crate::para_frames::KeptFrame;
        let mut pdf = letter();
        let page = pdf.page_ids()[0];
        let frame = KeptFrame {
            top: 100.0,
            bottom: 148.0,
            left: 72.0,
            right: 512.0,
            indent: 0.0,
            spacing: 12.0,
            format: None,
        };
        pdf.keep_frames(page, &[frame], (100.0, 148.0)).unwrap();
        pdf.set_guides(0, &[up(72.0)]).unwrap();
        assert_eq!(pdf.kept_frames(page), [frame]);
        let other = KeptFrame {
            top: 300.0,
            bottom: 300.0,
            ..frame
        };
        pdf.keep_frames(page, &[other], (300.0, 300.0)).unwrap();
        assert_eq!(pdf.kept_frames(page), [frame, other]);
        assert_eq!(pdf.guides(0).unwrap(), [up(72.0)]);
        pdf.set_guides(0, &[]).unwrap();
        assert_eq!(pdf.kept_frames(page), [frame, other]);
    }

    /// A damaged entry: not a dictionary, lists that aren't lists, members that aren't
    /// numbers. What can be read is, the rest left out, and a list past the most a page
    /// keeps cut short; set again, it is written as LimarePDF writes it.
    #[test]
    fn a_damaged_entry_is_read_as_far_as_it_can_be() {
        let mut pdf = letter();
        let page = pdf.page_ids()[0];
        let odd = [Object::Integer(3), dictionary! { "X" => 5 }.into()];
        for odd in odd {
            pdf.set_page_data(page, KEY, Some(odd)).unwrap();
            assert!(pdf.guides(0).unwrap().is_empty());
        }
        let inf = Object::Real(f64::INFINITY);
        let nums = vec![Object::from(10), "a".into(), inf, 20.5.into()];
        let odd = dictionary! { "X" => nums, "Y" => Object::Null };
        pdf.set_page_data(page, KEY, Some(odd.into())).unwrap();
        assert_eq!(pdf.guides(0).unwrap(), [up(10.0), up(20.5)]);
        let many: Vec<Object> = (0..600).map(|i| Object::from(i as f32)).collect();
        let odd = dictionary! { "X" => many };
        pdf.set_page_data(page, KEY, Some(odd.into())).unwrap();
        assert_eq!(pdf.guides(0).unwrap().len(), MOST);
        pdf.set_guides(0, &[up(10.0)]).unwrap();
        let lines = dictionary! { "X" => vec![10.0.into()] };
        assert_eq!(kept(&pdf), Some(Object::Dictionary(lines)));
    }
}
