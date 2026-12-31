//! Laying pages out on sheets of paper for printing: which pages go on each sheet and where
//! (the placement model: [`sheets`], with [`place`] for one page a sheet and the booklet's
//! folding order), and the sheets
//! themselves ([`Pdf::print_sheets`]), each a sheet of the paper with its pages placed on it
//! whole, each a drawing of its own (a form XObject, so text stays text), the comments and
//! form fields meant for print drawn in. Every printout is made of these sheets, on every
//! platform, so what reaches the printer is what the placements say.

use crate::form_flatten::Flat;
use crate::matrix::{self as mx, M};
use crate::paper::Paper;
use crate::print::Sides;
use crate::{Pdf, Result};
use anyhow::anyhow;
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream};
use std::collections::HashSet;
use std::io::Write;

/// How near each edge LimarePDF keeps clear when the printer doesn't say how near it can
/// print: a quarter of an inch, as GTK assumes.
pub const ASSUMED_MARGIN: f32 = 18.0;

/// The most a page can be enlarged with [`Scale::Custom`], in percent.
pub const MAX_PERCENT: u16 = 400;

/// Annotation flag (`/F`) for an annotation that is printed.
const PRINT: i64 = 1 << 2;

/// Which way the pages go on the paper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Orientation {
    /// Each page as its shape says: one wider than it is tall across a sheet held sideways.
    #[default]
    Automatic,
    /// Every page on a sheet held upright.
    Portrait,
    /// Every page on a sheet held sideways.
    Landscape,
}

/// How big the pages are printed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    /// At their own size, and shrunk to the printable area when larger.
    #[default]
    ShrinkOversized,
    /// Enlarged or shrunk to fill the printable area.
    Fit,
    /// At their own size: what falls outside the printable area doesn't print.
    ActualSize,
    /// This percentage of their own size, 1 to [`MAX_PERCENT`].
    Custom(u16),
}

/// How many pages can go on a sheet.
pub const PAGES_PER_SHEET: [u8; 6] = [1, 2, 4, 6, 9, 16];

/// The order the pages fill a sheet's places in, as the sheet is held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageOrder {
    /// Left to right, top to bottom.
    #[default]
    Across,
    /// Right to left, top to bottom.
    AcrossFromRight,
    /// Top to bottom, left to right.
    Down,
    /// Top to bottom, right to left.
    DownFromRight,
}

/// How many pages go on each sheet, in which order, and whether each has a border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerSheet {
    /// One of [`PAGES_PER_SHEET`]; another number is taken as the next of them above it.
    pub pages: u8,
    pub order: PageOrder,
    /// A thin line around each page, with more than one page a sheet.
    pub borders: bool,
}

impl Default for PerSheet {
    fn default() -> Self {
        Self {
            pages: 1,
            order: PageOrder::Across,
            borders: false,
        }
    }
}

impl PerSheet {
    /// The grid the pages go in: its longer and shorter side, in places.
    fn grid(&self) -> (usize, usize) {
        match self.pages {
            0 | 1 => (1, 1),
            2 => (2, 1),
            3 | 4 => (2, 2),
            5 | 6 => (3, 2),
            7..=9 => (3, 3),
            _ => (4, 4),
        }
    }

    /// How many pages go on each sheet: one of [`PAGES_PER_SHEET`].
    pub fn count(&self) -> usize {
        let (long, short) = self.grid();
        long * short
    }
}

/// The edge a booklet is bound along, as it is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Binding {
    /// On the left, read left to right.
    #[default]
    Left,
    /// On the right, read right to left.
    Right,
}

/// Which sides of a booklet's sheets print.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BookletSides {
    /// Both, on a printer that prints both sides.
    #[default]
    Both,
    /// The fronts alone, for a printer that prints one side: the backs follow once the
    /// sheets are put back in.
    Fronts,
    /// The backs alone, on the sheets whose fronts are printed.
    Backs,
}

/// Printing as a booklet: the sheets folded in half and stacked, two pages a side, in the
/// order that reads straight through once folded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Booklet {
    pub binding: Binding,
    pub sides: BookletSides,
}

impl Booklet {
    /// How many sides print for `pages` pages: four pages a sheet, two a side.
    pub fn sides_printed(&self, pages: usize) -> usize {
        let sheets = pages.div_ceil(4);
        match self.sides {
            BookletSides::Both => sheets * 2,
            BookletSides::Fronts | BookletSides::Backs => sheets,
        }
    }

    /// The sheet (from 0) the side printed `i`th (from 0) is on, and whether it is its
    /// front.
    pub fn side(&self, i: usize) -> (usize, bool) {
        match self.sides {
            BookletSides::Both => (i / 2, i.is_multiple_of(2)),
            BookletSides::Fronts => (i, true),
            BookletSides::Backs => (i, false),
        }
    }

    /// How the printer prints the sides: both sides flipped on the short edge, as the
    /// sheets are held sideways, or one side for the fronts or backs alone.
    pub fn sides_used(&self) -> Sides {
        match self.sides {
            BookletSides::Both => Sides::ShortEdge,
            BookletSides::Fronts | BookletSides::Backs => Sides::One,
        }
    }
}

/// The paper, and how the pages go on it.
#[derive(Clone, Debug, PartialEq)]
pub struct PageSetup {
    pub paper: Paper,
    pub orientation: Orientation,
    /// How big the pages are printed, with one page a sheet; with more, each is fitted to
    /// its place.
    pub scale: Scale,
    pub per_sheet: PerSheet,
    /// Printed as a booklet, which sets the order, the holding and the size of the pages
    /// itself, in place of [`PageSetup::orientation`], [`PageSetup::scale`] and
    /// [`PageSetup::per_sheet`].
    pub booklet: Option<Booklet>,
}

/// Where a page goes on its sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The sheet's width and height in points: the paper's.
    pub sheet: (f32, f32),
    /// How many quarter turns anticlockwise it is turned on the paper: with one, its top is
    /// at the sheet's left. A page turned in its place on a sheet held sideways is turned
    /// twice.
    pub turns: u8,
    /// Its size on the sheet over its own.
    pub scale: f32,
    /// Its box on the sheet, in points from the sheet's bottom-left corner: left, bottom,
    /// right and top.
    pub rect: [f32; 4],
    /// Part of it falls outside the printable area, so won't print.
    pub cut: bool,
}

impl Paper {
    /// How near each edge the printer can't print (top, right, bottom and left, in points),
    /// or [`ASSUMED_MARGIN`] on every side when the printer doesn't say.
    pub fn margins_or_assumed(&self) -> [f32; 4] {
        self.margins.unwrap_or([ASSUMED_MARGIN; 4])
    }
}

/// Where a page `size` points large, as it is shown (after its own turn), goes on `setup`'s
/// paper. Turned when the orientation asks: Automatic turns a page whose shape is the other
/// way round from the sheet's. Scaled as `setup` says against the printable area, the paper
/// less its margins. Centred on the sheet as far as the printable area allows; one larger
/// than the printable area is centred on it, losing as much on each side.
pub fn place(size: (f32, f32), setup: &PageSetup) -> Placed {
    let (pw, ph) = (setup.paper.size.0.max(1.0), setup.paper.size.1.max(1.0));
    let (w, h) = (size.0.max(1.0), size.1.max(1.0));
    let turned = match setup.orientation {
        Orientation::Automatic => (w > h && pw < ph) || (w < h && pw > ph),
        o => (o == Orientation::Landscape) != (pw > ph),
    };
    let (w, h) = if turned { (h, w) } else { (w, h) };
    let [top, right, bottom, left] = setup.paper.margins_or_assumed();
    let (aw, ah) = ((pw - left - right).max(1.0), (ph - top - bottom).max(1.0));
    let fit = (aw / w).min(ah / h);
    let scale = match setup.scale {
        Scale::ShrinkOversized => fit.min(1.0),
        Scale::Fit => fit,
        Scale::ActualSize => 1.0,
        Scale::Custom(p) => p.clamp(1, MAX_PERCENT) as f32 / 100.0,
    };
    let (sw, sh) = (w * scale, h * scale);
    let along = |paper: f32, low: f32, area: f32, len: f32| {
        if len <= area {
            // Not `clamp`: rounding can put the highest start a hair below the lowest, for
            // a page scaled to the area's own width or height.
            ((paper - len) / 2.0).min(low + area - len).max(low)
        } else {
            low + (area - len) / 2.0
        }
    };
    let (x, y) = (along(pw, left, aw, sw), along(ph, bottom, ah, sh));
    // A hundredth of a point over is rounding.
    let cut = sw > aw + 0.01 || sh > ah + 0.01;
    Placed {
        sheet: (pw, ph),
        turns: turned as u8,
        scale,
        rect: [x, y, x + sw, y + sh],
        cut,
    }
}

impl Placed {
    /// The matrix that puts a page shown `size` points large, its bottom-left corner at the
    /// origin, where this placement says: turned anticlockwise [`Placed::turns`] times,
    /// scaled, and moved to its box.
    pub(crate) fn matrix(&self, (w, h): (f32, f32)) -> M {
        // Turned about its bottom-left corner, then moved back above and right of it.
        let turn = match self.turns % 4 {
            1 => [0.0, 1.0, -1.0, 0.0, h, 0.0],
            2 => [-1.0, 0.0, 0.0, -1.0, w, h],
            3 => [0.0, -1.0, 1.0, 0.0, 0.0, w],
            _ => mx::ID,
        };
        let s = self.scale;
        mx::mul(turn, [s, 0.0, 0.0, s, self.rect[0], self.rect[1]])
    }
}

/// One sheet of a printout: the pages on it, and where each goes.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetPlan {
    /// Its width and height in points: the paper's.
    pub size: (f32, f32),
    /// Held sideways to be read: turned a quarter turn clockwise, its left edge at the top.
    pub sideways: bool,
    /// Its pages, by their place among the pages printed (from 0), each where it goes.
    pub pages: Vec<(usize, Placed)>,
    /// A thin line is drawn around each page.
    pub borders: bool,
}

/// The line drawn around each page with [`PerSheet::borders`], in points.
const BORDER: f32 = 0.5;

/// The sheets that print pages `sizes` points large as shown (after their own turn), in the
/// order printed, as `setup` says. With one page a sheet, each page is placed as [`place`]
/// says. With more, they go in a grid on the printable area, filling its places in
/// [`PerSheet::order`] as the sheet is held, each fitted to its place, larger or smaller,
/// and centred in it; one whose shape is the other way round from its place's is turned in
/// it. Automatic holds each sheet the way that prints its pages, upright, largest; Portrait
/// and Landscape hold it as they say. A booklet ([`PageSetup::booklet`]) gives its sides
/// instead, a sheet each, in folding order, a side with no pages left blank.
pub fn sheets(sizes: &[(f32, f32)], setup: &PageSetup) -> Vec<SheetPlan> {
    if let Some(b) = setup.booklet {
        return booklet(sizes, &setup.paper, b);
    }
    let per = setup.per_sheet;
    let n = per.count();
    if n == 1 {
        let one = |(i, &size)| {
            let p = place(size, setup);
            SheetPlan {
                size: p.sheet,
                sideways: p.turns == 1,
                pages: vec![(i, p)],
                borders: false,
            }
        };
        return sizes.iter().enumerate().map(one).collect();
    }
    let paper = (setup.paper.size.0.max(1.0), setup.paper.size.1.max(1.0));
    let sheet = |(k, pages): (usize, &[(f32, f32)])| {
        let sideways = match setup.orientation {
            Orientation::Automatic => {
                let area = |sideways| -> f32 {
                    let places = places(&setup.paper, sideways, &per);
                    let fitted = places.iter().zip(pages).map(|(&at, &size)| {
                        let (_, s, _) = fit(size, at, false);
                        size.0.max(1.0) * size.1.max(1.0) * s * s
                    });
                    fitted.sum()
                };
                // As it comes, unless sideways prints them larger.
                area(true) > area(false) * 1.001
            }
            o => (o == Orientation::Landscape) != (paper.0 > paper.1),
        };
        let places = places(&setup.paper, sideways, &per);
        let placed = places
            .into_iter()
            .zip(pages)
            .enumerate()
            .map(|(j, (at, &size))| {
                let (rect, scale, turned) = fit(size, at, true);
                let p = Placed {
                    sheet: paper,
                    turns: turned as u8 + sideways as u8,
                    scale,
                    rect: onto_paper(rect, paper, sideways),
                    cut: false,
                };
                (k * n + j, p)
            });
        SheetPlan {
            size: paper,
            sideways,
            pages: placed.collect(),
            borders: per.borders,
        }
    };
    sizes.chunks(n).enumerate().map(sheet).collect()
}

/// The places on `paper` held sideways or not for [`PerSheet::count`] pages, in the order
/// they are filled: each a box (left, bottom, right, top) on the sheet as held, its
/// bottom-left corner the origin. The grid's longer side is along the sheet's longer side.
fn places(paper: &Paper, sideways: bool, per: &PerSheet) -> Vec<[f32; 4]> {
    let ((w, h), [top, right, bottom, left]) = held(paper, sideways);
    let (long, short) = per.grid();
    let (cols, rows) = if w >= h { (long, short) } else { (short, long) };
    let (aw, ah) = ((w - left - right).max(1.0), (h - top - bottom).max(1.0));
    let (cw, ch) = (aw / cols as f32, ah / rows as f32);
    let place = |i: usize| {
        let (col, row) = match per.order {
            PageOrder::Across => (i % cols, i / cols),
            PageOrder::AcrossFromRight => (cols - 1 - i % cols, i / cols),
            PageOrder::Down => (i / rows, i % rows),
            PageOrder::DownFromRight => (cols - 1 - i / rows, i % rows),
        };
        // Rows count down from the top.
        let x = left + col as f32 * cw;
        let y = bottom + (rows - 1 - row) as f32 * ch;
        [x, y, x + cw, y + ch]
    };
    (0..cols * rows).map(place).collect()
}

/// `paper` held sideways or not: its width and height as held, and how near each edge as
/// held (top, right, bottom and left) the printer can't print.
fn held(paper: &Paper, sideways: bool) -> ((f32, f32), [f32; 4]) {
    let (pw, ph) = (paper.size.0.max(1.0), paper.size.1.max(1.0));
    let [t, r, b, l] = paper.margins_or_assumed();
    // Held sideways, the paper's left edge is at the top, its top at the right.
    match sideways {
        true => ((ph, pw), [l, t, r, b]),
        false => ((pw, ph), [t, r, b, l]),
    }
}

/// A box on the sheet as held, sideways or not, as a box on the paper `paper` points large.
fn onto_paper(rect: [f32; 4], paper: (f32, f32), sideways: bool) -> [f32; 4] {
    // As held sideways, the paper's left edge is at the top.
    match sideways {
        true => [paper.0 - rect[3], rect[0], paper.0 - rect[1], rect[2]],
        false => rect,
    }
}

/// The sides of a booklet of pages `sizes` points large on `paper`, in the order printed.
/// The pages are padded with blank places to a multiple of four; sheet `k`'s front holds
/// the last page but `2k` and page `2k`, its back the next and the one before, so that the
/// sheets folded and stacked read straight through; bound on the right, each side is
/// mirrored. Each sheet is held with its longer side across, a page each side of the fold
/// in the paper's middle, fitted to its half, larger or smaller, and centred in it, never
/// turned. The halves are as wide as the narrower side's margin allows, so that the fold
/// stays in the middle.
fn booklet(sizes: &[(f32, f32)], paper: &Paper, b: Booklet) -> Vec<SheetPlan> {
    let size = (paper.size.0.max(1.0), paper.size.1.max(1.0));
    let sideways = size.0 < size.1;
    let ((w, h), [top, right, bottom, left]) = held(paper, sideways);
    let middle = w / 2.0;
    let half = (middle - left).min(w - right - middle).max(0.5);
    let (y0, y1) = (bottom, (h - top).max(bottom + 1.0));
    let halves = [
        [middle - half, y0, middle, y1],
        [middle, y0, middle + half, y1],
    ];
    let side = |mut pages: [usize; 2]| {
        if b.binding == Binding::Right {
            pages.reverse();
        }
        let placed = pages.into_iter().zip(halves).filter_map(|(i, at)| {
            let (rect, scale, _) = fit(*sizes.get(i)?, at, false);
            let p = Placed {
                sheet: size,
                turns: sideways as u8,
                scale,
                rect: onto_paper(rect, size, sideways),
                cut: false,
            };
            Some((i, p))
        });
        SheetPlan {
            size,
            sideways,
            pages: placed.collect(),
            borders: false,
        }
    };
    let last = sizes.len().div_ceil(4) * 4;
    let mut out = Vec::new();
    for k in 0..last / 4 {
        let front = [last - 1 - 2 * k, 2 * k];
        let back = [2 * k + 1, last - 2 - 2 * k];
        if b.sides != BookletSides::Backs {
            out.push(side(front));
        }
        if b.sides != BookletSides::Fronts {
            out.push(side(back));
        }
    }
    out
}

/// A page `size` points large fitted to the box `at`, larger or smaller, and centred in
/// it: its box, its scale, and whether it is turned a quarter turn anticlockwise, as it is
/// when `turn` lets it and its shape is the other way round from the box's.
fn fit(size: (f32, f32), at: [f32; 4], turn: bool) -> ([f32; 4], f32, bool) {
    let (w, h) = (size.0.max(1.0), size.1.max(1.0));
    let (aw, ah) = (at[2] - at[0], at[3] - at[1]);
    let turned = turn && ((w > h && aw < ah) || (w < h && aw > ah));
    let (w, h) = if turned { (h, w) } else { (w, h) };
    let s = (aw / w).min(ah / h);
    let (sw, sh) = (w * s, h * s);
    let (x, y) = (at[0] + (aw - sw) / 2.0, at[1] + (ah - sh) / 2.0);
    ([x, y, x + sw, y + sh], s, turned)
}

/// Printing draws the annotations meant for print (form fields among them) and leaves out
/// the others, and pop-up notes, which print only as the comments they belong to.
fn print_annot(pdf: &Pdf, d: &Dictionary) -> Flat {
    let flags = d.get(b"F").ok().and_then(|o| pdf.int_value(o)).unwrap_or(0);
    let popup = d.get(b"Subtype").and_then(|o| o.as_name()).ok() == Some(b"Popup");
    if flags & PRINT != 0 && !popup {
        Flat::Draw
    } else {
        Flat::Drop
    }
}

/// The name a sheet gives its page's drawing.
const PAGE: &str = "LimarePage";

fn nums(v: &[f32]) -> Object {
    Object::Array(v.iter().map(|&x| x.into()).collect())
}

/// A page made a drawing to place on sheets.
struct Drawing {
    id: ObjectId,
    /// From the page's own space to the page as shown, its bottom-left corner the origin.
    shown: M,
    /// Its size as shown.
    size: (f32, f32),
    /// The page's transparency group.
    group: Option<Object>,
}

impl Pdf {
    /// The sheets that print `pages` (zero-based, in order) as `setup` says ([`sheets`]): a
    /// document of the sheets of the paper, each page placed whole where the plan says,
    /// with its comments and form fields meant for print drawn in and the others left out,
    /// unencrypted. A field whose value LimarePDF can't draw prints empty
    /// ([`Pdf::unprintable_fields`] names them first). The document itself is unchanged.
    pub fn print_sheets(&self, pages: &[usize], setup: &PageSetup) -> Result<Pdf> {
        if pages.is_empty() {
            return Err(anyhow!("no pages selected"));
        }
        let all = self.page_sizes();
        let sizes = pages.iter().map(|&i| match all.get(i) {
            Some(&s) => Ok(s),
            None => Err(anyhow!(
                "page {} does not exist (document has {})",
                i + 1,
                all.len()
            )),
        });
        let sizes = sizes.collect::<Result<Vec<_>>>()?;
        self.print_planned(pages, &sheets(&sizes, setup))
    }

    /// The sheets `plan` makes of `pages` (zero-based), as [`Pdf::print_sheets`] makes
    /// them: the pages each sheet names are `pages`' by their place in it. The preview
    /// makes one sheet at a time with it, a booklet's blank side from no pages.
    pub fn print_planned(&self, pages: &[usize], plan: &[SheetPlan]) -> Result<Pdf> {
        let mut out = match pages {
            [] => Pdf::new(),
            _ => self.extract_with(pages, None)?,
        };
        out.encryption = None;
        out.flatten_form_for_print()?;
        let ids = out.page_ids();
        let missing = out.missing_appearances(&ids);
        out.draw_annotations(&missing)?;
        let mut drawings = Vec::with_capacity(ids.len());
        for &page in &ids {
            out.flatten_page(
                page,
                print_annot,
                None,
                "LimareAnnot",
                &mut HashSet::new(),
                None,
            )?;
            drawings.push(out.as_drawing(page)?);
        }
        // What goes to the pages, which the sheets replace, goes; their labels too.
        let catalog = out.doc.catalog_mut()?;
        for key in [
            &b"PageLabels"[..],
            b"OpenAction",
            b"Outlines",
            b"StructTreeRoot",
        ] {
            catalog.remove(key);
        }
        let mut made = Vec::with_capacity(plan.len());
        for sheet in plan {
            made.push(out.make_sheet(sheet, &drawings)?);
        }
        out.set_page_order(&made)?;
        for id in ids {
            out.doc.objects.remove(&id);
        }
        Ok(out)
    }

    /// Page `page` as a drawing: its content and resources as a form XObject whose box is
    /// the page's visible box.
    fn as_drawing(&mut self, page: ObjectId) -> Result<Drawing> {
        let bbox = self.page_box(page);
        let (shown, w, h) = self.visual_matrix(page);
        let mut form = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => nums(&bbox),
        };
        if let Some(r) = self.inherited(page, b"Resources") {
            form.set("Resources", r);
        }
        let group = self.doc.get_dictionary(page)?.get(b"Group").ok().cloned();
        if let Some(g) = &group {
            form.set("Group", g.clone());
        }
        let drawing = self.page_drawing(page, form)?;
        Ok(Drawing {
            id: self.doc.add_object(drawing),
            shown: mx::inv(shown).unwrap_or(mx::ID),
            size: (w, h),
            group,
        })
    }

    /// A new page, `sheet`, with its pages' `drawings` placed on it, and their borders.
    fn make_sheet(&mut self, sheet: &SheetPlan, drawings: &[Drawing]) -> Result<ObjectId> {
        let mut xobjects = Dictionary::new();
        let mut content = String::new();
        let mut group = None;
        for (n, (i, placed)) in sheet.pages.iter().enumerate() {
            let d = drawings
                .get(*i)
                .ok_or_else(|| anyhow!("a sheet names page {} of {}", i + 1, drawings.len()))?;
            let name = match n {
                0 => PAGE.to_string(),
                n => format!("{PAGE}{n}"),
            };
            let m = mx::mul(d.shown, placed.matrix(d.size));
            let m = m.map(|x| format!("{x:.4}")).join(" ");
            content += &format!("q {m} cm /{name} Do Q\n");
            xobjects.set(name, d.id);
            group = group.or(d.group.clone());
        }
        if sheet.borders && !sheet.pages.is_empty() {
            content += &format!("q 0 G {BORDER} w\n");
            for (_, p) in &sheet.pages {
                let [x0, y0, x1, y1] = p.rect;
                let (w, h) = (x1 - x0, y1 - y0);
                content += &format!("{x0:.4} {y0:.4} {w:.4} {h:.4} re\n");
            }
            content += "S Q\n";
        }
        let content = self
            .doc
            .add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        let (pw, ph) = sheet.size;
        // Everything set on the sheet itself, so that nothing comes from the page tree.
        let mut d = dictionary! {
            "Type" => "Page",
            "MediaBox" => nums(&[0.0, 0.0, pw, ph]),
            "CropBox" => nums(&[0.0, 0.0, pw, ph]),
            "Rotate" => 0,
            "Resources" => dictionary! { "XObject" => xobjects },
            "Contents" => content,
        };
        if let Some(g) = group {
            d.set("Group", g);
        }
        Ok(self.doc.add_object(d))
    }

    /// Page `page`'s content as a form XObject with the entries `form`: a page with one
    /// content stream gives it as it is stored, one with several their content joined.
    fn page_drawing(&self, page: ObjectId, mut form: Dictionary) -> Result<Stream> {
        let streams = self.doc.get_page_contents(page);
        if let [one] = streams[..] {
            if let Ok(s) = self.doc.get_object(one).and_then(|o| o.as_stream()) {
                for key in [&b"Filter"[..], b"DecodeParms"] {
                    if let Ok(v) = s.dict.get(key) {
                        form.set(key.to_vec(), v.clone());
                    }
                }
                return Ok(Stream::new(form, s.content.clone()));
            }
        }
        let joined = self
            .doc
            .get_page_content_with_limit(page, crate::MAX_CONTENT)?;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&joined)?;
        form.set("Filter", "FlateDecode");
        Ok(Stream::new(form, z.finish()?))
    }
}

#[cfg(test)]
mod tests;
