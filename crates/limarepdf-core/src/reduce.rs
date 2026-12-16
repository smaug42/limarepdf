//! Reducing pictures (ENH-19): Word's Compress Pictures for a PDF. Every picture drawn on the
//! chosen pages, in their content and the drawings (form XObjects) it uses, is measured at
//! the largest size those pages show it; above the chosen resolution it is scaled down and
//! saved again, its soft mask with it, and replaced only when the result is smaller.
//!
//! Deleting cropped areas (Word's "Delete cropped areas of pictures", #239), the parts of a
//! picture that show nowhere it is drawn go first: those its crop, the page's crop box or the
//! box of a drawing it is in cut away ([`crate::unseen`]). What is left is saved again as it
//! was, a JPEG at its own quality and on its blocks, its masks cut with it, and each place
//! drawing it puts it where it was (`q … cm … Do Q`). High fidelity only cuts.
//!
//! A picture is replaced in place, and only when everything that refers to it was walked on
//! the chosen pages. One also drawn on a page not chosen, or in a comment's or field's
//! drawing, or a pattern, is left as it is: a smaller copy beside the original the rest
//! still needs would make the file larger (pdfbox's `2990` grew by half when it was tried).
//! It is cut only when every content drawing it was walked, so that each can place it.
//!
//! Text, fonts, form fields and comments are never changed, nor the pages' content but to
//! place pictures cut; only the pictures' objects and, for a new one, the names in a page's
//! resources.

use crate::budget::{self, Work};
use crate::edit::op;
use crate::imgs::Space;
use crate::matrix::{self as mx, M};
use crate::objects::STEPS;
use crate::redact_img::{self, Codec, Samples};
use crate::unseen::{self, Region};
use crate::{Pdf, Result};
use image::imageops::FilterType;
use image::{GrayImage, RgbImage};
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// A picture within this share above the resolution is left as it is: scaling it down that
/// little would cost a round of compression for next to nothing.
const SLACK: f32 = 1.05;
/// Most distinct colours a picture saved losslessly (Flate) may have to stay lossless once
/// reduced: drawings, charts and screenshots, which JPEG would blur at their edges.
const FEW_COLOURS: usize = 256;

/// Word's Compress Pictures choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PictureQuality {
    /// Pictures as they are.
    HighFidelity,
    /// 330 pixels per inch.
    Hd,
    /// 220 pixels per inch.
    Print,
    /// 150 pixels per inch.
    Web,
    /// 96 pixels per inch.
    Email,
}

impl PictureQuality {
    pub const ALL: [PictureQuality; 5] = [
        PictureQuality::HighFidelity,
        PictureQuality::Hd,
        PictureQuality::Print,
        PictureQuality::Web,
        PictureQuality::Email,
    ];

    /// The resolution pictures are reduced to, in pixels per inch; `None`: as they are.
    pub fn ppi(self) -> Option<f32> {
        match self {
            PictureQuality::HighFidelity => None,
            PictureQuality::Hd => Some(330.0),
            PictureQuality::Print => Some(220.0),
            PictureQuality::Web => Some(150.0),
            PictureQuality::Email => Some(96.0),
        }
    }

    /// The JPEG quality pictures are saved at, 1 to 100.
    pub fn jpeg_quality(self) -> u8 {
        match self {
            PictureQuality::HighFidelity | PictureQuality::Hd => 90,
            PictureQuality::Print => 85,
            PictureQuality::Web => 80,
            PictureQuality::Email => 75,
        }
    }

    /// Its name, as Word gives it.
    pub fn name(self) -> &'static str {
        match self {
            PictureQuality::HighFidelity => "High fidelity",
            PictureQuality::Hd => "HD (330 ppi)",
            PictureQuality::Print => "Print (220 ppi)",
            PictureQuality::Web => "Web (150 ppi)",
            PictureQuality::Email => "Email (96 ppi)",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReduceOptions {
    pub quality: PictureQuality,
    /// The JPEG quality instead of the quality's own, 1 to 100.
    pub jpeg_quality: Option<u8>,
    /// Delete the parts of pictures that can't show: cut away by their crop, the page's
    /// crop box or the box of a drawing they are in. They can't be shown again.
    pub delete_cropped: bool,
}

impl Default for ReduceOptions {
    fn default() -> Self {
        Self {
            quality: PictureQuality::Print,
            jpeg_quality: None,
            delete_cropped: true,
        }
    }
}

/// Why a picture was left as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeptWhy {
    /// Already at or under the resolution.
    Resolution,
    /// Of a kind not saved again: JPEG 2000, JBIG2, fax, CMYK and other colour spaces than
    /// grey and RGB, other than 8 bits a colour, a `/Decode` array, a stencil or colour-key
    /// mask, black and white.
    Kind,
    /// Saved again, it was no smaller.
    NotSmaller,
    /// Drawn only through something shared with what isn't being reduced: a drawing on pages
    /// not chosen, a comment's or field's drawing, a pattern; or also where drawings are
    /// nested too deep to follow.
    Shared,
    /// Its data couldn't be read.
    Unreadable,
    /// Written inside the page's content (an inline picture).
    Inline,
}

impl KeptWhy {
    /// What it means, for a report: "kept: …".
    pub fn describe(self) -> &'static str {
        match self {
            KeptWhy::Resolution => "already at or under the resolution",
            KeptWhy::Kind => "of a kind that can't be made smaller",
            KeptWhy::NotSmaller => "no smaller when saved again",
            KeptWhy::Shared => "shared with pages or items not being reduced",
            KeptWhy::Unreadable => "their data can't be read",
            KeptWhy::Inline => "written inside the page's content",
        }
    }
}

/// What reducing did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reduced {
    /// The pictures made smaller.
    pub pictures: usize,
    /// Of them, those whose parts that can't show were deleted.
    pub cut: usize,
    /// Their stored size (with their masks) before and after, in bytes.
    pub before: usize,
    pub after: usize,
    /// The pictures left as they are, by reason.
    pub kept: BTreeMap<KeptWhy, usize>,
    /// The picture that lost the most.
    pub most: Option<Most>,
}

/// The picture that lost the most bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Most {
    /// The first page that draws it (0-based).
    pub page: usize,
    /// The picture: as it was in the document before, as it is now.
    pub picture: ObjectId,
    pub before: usize,
    pub after: usize,
    /// When it was cut, the pixels left of it as it was, `[x0, y0, x1, y1]` with row 0 at
    /// the top.
    pub cut: Option<[usize; 4]>,
}

/// The largest side of [`ReducePreview::parts`], in pixels.
pub const PREVIEW_SIDE: u32 = 160;

/// What reducing would do ([`Pdf::reduce_preview`]).
#[derive(Clone)]
pub struct ReducePreview {
    pub report: Reduced,
    /// The size the document would be saved at once reduced, in bytes.
    pub after: usize,
    /// The same part of the picture that would lose the most, before and after, each the
    /// same size.
    pub parts: Option<(crate::render::Bitmap, crate::render::Bitmap)>,
}

/// One place a picture is drawn.
struct Use {
    page: usize,
    ctm: M,
    /// The object holding the `/XObject` dictionary its name was found in.
    home: ObjectId,
    /// The `Do` drawing it.
    site: Site,
    /// The part of its unit square that can show there ([`unseen::Region::part_in`]).
    part: Option<[f64; 4]>,
}

/// Content of a page, or of a drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Owner {
    Page(ObjectId),
    Form(ObjectId),
}

impl Owner {
    fn id(self) -> ObjectId {
        match self {
            Owner::Page(id) | Owner::Form(id) => id,
        }
    }
}

/// An operator of a page's or a drawing's content, by its place in it.
type Site = (Owner, usize);

/// What walking the pages found.
#[derive(Default)]
pub(crate) struct Walk {
    uses: HashMap<ObjectId, Vec<Use>>,
    /// The pages and drawings whose content was read.
    read: HashSet<ObjectId>,
    /// A page's content couldn't be read.
    unread: bool,
    /// The `/ColorSpace` resources of the first place each picture is drawn.
    spaces: HashMap<ObjectId, Dictionary>,
    /// Inline pictures on each page.
    inline: HashMap<usize, usize>,
    /// The pictures (and drawings) that drawings nested deeper than
    /// [`crate::MAX_FORM_NESTING`] may draw: where and how large isn't known.
    deep: HashSet<ObjectId>,
    /// Every picture drawn, in the pages' drawing order.
    pub seen: Vec<Seen>,
}

/// A picture drawn on a page ([`Walk::seen`]).
pub(crate) struct Seen {
    pub page: usize,
    /// From the picture's unit square to the page's user space.
    pub ctm: M,
    pub picture: Drawn,
}

/// A picture as a page draws it.
pub(crate) enum Drawn {
    Object(ObjectId),
    /// An inline picture, as a picture object.
    Inline(Box<Stream>),
}

/// Resources as found: the dictionary and the object holding it.
struct Res {
    dict: Dictionary,
    home: ObjectId,
}

/// Where a page's walk is: the drawings being walked, outermost first, and the page's
/// budget, a step for each operator and each drawing followed, and for each kilobyte of
/// content read.
struct Inside {
    forms: Vec<ObjectId>,
    work: Work,
}

/// Where content is walked from: whose it is, the transform it starts in and what of the
/// page can show there (shared by the `q` operators saving it, as content may have millions).
struct Place {
    owner: Owner,
    ctm: M,
    shows: Rc<Region>,
}

impl Pdf {
    /// Reduce the pictures drawn on `pages` (0-based) as `opts` says. One change to the
    /// document; nothing else on the pages changes.
    pub fn reduce_pictures(&mut self, pages: &[usize], opts: &ReduceOptions) -> Result<Reduced> {
        self.atomically(|p| p.reduce_with(pages, opts))
    }

    fn reduce_with(&mut self, pages: &[usize], opts: &ReduceOptions) -> Result<Reduced> {
        let mut report = Reduced::default();
        let target = opts.quality.ppi();
        if target.is_none() && !opts.delete_cropped {
            return Ok(report);
        }
        let jpeg = opts
            .jpeg_quality
            .unwrap_or(opts.quality.jpeg_quality())
            .clamp(1, 100);
        let ids = self.page_ids();
        let chosen: HashSet<usize> = pages.iter().copied().collect();
        if let Some(p) = pages.iter().find(|&&p| p >= ids.len()) {
            anyhow::bail!("no page {}", p + 1);
        }
        // Every page is walked: a picture also drawn on a page not chosen keeps its original
        // there.
        let walk = self.walk_pages()?;
        // Only cutting, inline pictures aren't counted: they aren't cut.
        for (page, n) in &walk.inline {
            if chosen.contains(page) && target.is_some() {
                *report.kept.entry(KeptWhy::Inline).or_default() += n;
            }
        }
        // In order, so the masks added take the same numbers each time, and a tie for the
        // picture losing most goes to the first.
        let wanted: BTreeSet<ObjectId> = walk
            .uses
            .iter()
            .filter(|(_, u)| u.iter().any(|u| chosen.contains(&u.page)))
            .map(|(id, _)| *id)
            .collect();
        let referrers = referrers(&self.doc, &wanted);
        // Each picture everything refers to from the chosen pages, and the part of it to keep
        // when parts of it can't show.
        struct Found {
            id: ObjectId,
            alone: bool,
            size: Option<(usize, usize)>,
            cut: Option<[usize; 4]>,
        }
        let mut found = Vec::with_capacity(wanted.len());
        for &id in &wanted {
            let uses = &walk.uses[&id];
            let homes: HashSet<ObjectId> = uses.iter().map(|u| u.home).collect();
            let alone = uses.iter().all(|u| chosen.contains(&u.page))
                && !walk.deep.contains(&id)
                && referrers
                    .get(&id)
                    .is_none_or(|r| r.iter().all(|h| homes.contains(h)));
            let stream = self.doc.get_object(id).and_then(Object::as_stream).ok();
            let size = stream.and_then(|s| {
                let (w, h) = (int(&s.dict, b"Width")?, int(&s.dict, b"Height")?);
                Some((usize::try_from(w).ok()?, usize::try_from(h).ok()?))
            });
            let cut = size.filter(|_| opts.delete_cropped).and_then(|(w, h)| {
                let filters = stream.and_then(|s| s.filters().ok());
                let jpeg_in = filters == Some(vec![b"DCTDecode".as_slice()]);
                let grid = if jpeg_in { unseen::JPEG_BLOCK } else { 1 };
                unseen::to_keep(uses.iter().filter_map(|u| u.part), w, h, grid)
            });
            found.push(Found {
                id,
                alone,
                size,
                cut,
            });
        }
        let to_cut: Vec<ObjectId> = (found.iter())
            .filter(|f| f.alone && f.cut.is_some())
            .map(|f| f.id)
            .collect();
        let placeable = self.placeable(&walk, &to_cut);

        // Each of them at the resolution it is shown largest.
        struct Job<'a> {
            id: ObjectId,
            ppi: Option<f32>,
            spaces: &'a Dictionary,
            cut: Option<[usize; 4]>,
        }
        let empty = Dictionary::new();
        let mut jobs = Vec::new();
        for f in found {
            // Only cutting: a picture with nothing to cut isn't counted.
            if target.is_none() && f.cut.is_none() {
                continue;
            }
            if !f.alone {
                *report.kept.entry(KeptWhy::Shared).or_default() += 1;
                continue;
            }
            let cut = f.cut.filter(|_| placeable.contains(&f.id));
            if target.is_none() && cut.is_none() {
                *report.kept.entry(KeptWhy::Shared).or_default() += 1;
                continue;
            }
            let uses = &walk.uses[&f.id];
            let ppi = f.size.and_then(|(w, h)| {
                uses.iter()
                    .filter_map(|u| shown_ppi(w as f32, h as f32, u.ctm))
                    .reduce(f32::min)
            });
            jobs.push(Job {
                id: f.id,
                ppi,
                spaces: walk.spaces.get(&f.id).unwrap_or(&empty),
                cut,
            });
        }
        let doc = &self.doc;
        let done: Vec<(usize, std::result::Result<Redone, KeptWhy>)> = jobs
            .par_iter()
            .enumerate()
            .map(|(j, job)| {
                let r = match doc.get_object(job.id).and_then(Object::as_stream) {
                    Ok(s) => redo(doc, s, job.spaces, job.ppi, target, jpeg, job.cut),
                    Err(_) => Err(KeptWhy::Unreadable),
                };
                (j, r)
            })
            .collect();

        // Where each picture cut is drawn, to place it as it was.
        let mut places: BTreeMap<Owner, BTreeMap<usize, M>> = BTreeMap::new();
        for (j, r) in done {
            let job = &jobs[j];
            let redone = match r {
                Ok(r) => r,
                Err(why) => {
                    *report.kept.entry(why).or_default() += 1;
                    continue;
                }
            };
            let mut image = redone.image;
            for (key, mask) in redone.masks {
                let m = self.doc.add_object(mask);
                image.dict.set(key, m);
            }
            self.doc.objects.insert(job.id, Object::Stream(image));
            report.pictures += 1;
            report.before += redone.before;
            report.after += redone.after;
            if let Some(cut) = redone.cut {
                report.cut += 1;
                let (w, h) = redone.whole;
                let m = unseen::placed(cut, w, h);
                for u in &walk.uses[&job.id] {
                    places.entry(u.site.0).or_default().insert(u.site.1, m);
                }
            }
            let page = walk.uses[&job.id].iter().map(|u| u.page).min().unwrap_or(0);
            let lost = redone.before - redone.after;
            if report
                .most
                .as_ref()
                .is_none_or(|m| m.before - m.after < lost)
            {
                report.most = Some(Most {
                    page,
                    picture: job.id,
                    before: redone.before,
                    after: redone.after,
                    cut: redone.cut,
                });
            }
        }
        for (owner, at) in places {
            self.place_cut(owner, &at)?;
        }
        Ok(report)
    }

    /// Of `pictures`, those that can be cut and placed again wherever they are drawn: every
    /// content drawing them was walked, and each `Do` drawing one draws only it (a drawing
    /// without resources of its own draws by a name whatever each place drawing it names so).
    fn placeable(&self, walk: &Walk, pictures: &[ObjectId]) -> HashSet<ObjectId> {
        if pictures.is_empty() {
            return HashSet::new();
        }
        let mut drawn: HashMap<Site, HashSet<ObjectId>> = HashMap::new();
        for (id, uses) in &walk.uses {
            for u in uses {
                drawn.entry(u.site).or_default().insert(*id);
            }
        }
        let alone: Vec<ObjectId> = (pictures.iter().copied())
            .filter(|id| walk.uses[id].iter().all(|u| drawn[&u.site].len() == 1))
            .collect();
        let pages: HashSet<ObjectId> = self.page_ids().into_iter().collect();
        let walked = unseen::Walked {
            pages: &pages,
            read: &walk.read,
            every_page: !walk.unread,
        };
        unseen::drawn_where_walked(&self.doc, &alone, &walked)
    }

    /// Put each picture drawn by `owner`'s content at the operators `at` where it was before
    /// it was cut: each `Do` given `q m cm … Q`, `m` its own.
    fn place_cut(&mut self, owner: Owner, at: &BTreeMap<usize, M>) -> Result<()> {
        let most = crate::MAX_CONTENT;
        let data = match owner {
            Owner::Page(id) => self.doc.get_page_content_with_limit(id, most)?,
            Owner::Form(id) => {
                let s = self.doc.get_object(id)?.as_stream()?;
                s.get_plain_content_with_limit(most)?
            }
        };
        let changed = || anyhow::anyhow!("the content drawing a picture changed as it was cut");
        let (plain, inline) = crate::inline::extract(&data).map_err(|_| changed())?;
        let content = Content::decode(&plain).map_err(|_| changed())?;
        let mut ops = Vec::with_capacity(content.operations.len() + 3 * at.len());
        for (i, o) in content.operations.into_iter().enumerate() {
            let Some(m) = at.get(&i) else {
                ops.push(o);
                continue;
            };
            if o.operator != "Do" {
                return Err(changed());
            }
            let m = m.iter().map(|&v| Object::from(v)).collect();
            ops.extend([op("q", vec![]), op("cm", m), o, op("Q", vec![])]);
        }
        let bytes = crate::edit::encoded(ops, 0, &inline)?;
        match owner {
            Owner::Page(id) => self.commit_encoded(id, bytes),
            // As a form's content is written back (sanitise.rs).
            Owner::Form(id) => {
                let s = self.doc.get_object_mut(id)?.as_stream_mut()?;
                s.dict.remove(b"Filter");
                s.dict.remove(b"DecodeParms");
                s.set_content(bytes);
                let _ = s.compress();
                Ok(())
            }
        }
    }

    /// How large the document would be saved now, in bytes: written as a save writes it, on
    /// a copy.
    pub fn saved_size(&self) -> Result<usize> {
        Ok(self.clone().to_bytes()?.len())
    }

    /// What reducing `pages` as `opts` says would do, worked out on a copy: the report, the
    /// size the document would then be saved at, and the picture that would lose the most,
    /// a part of it before and after ([`PREVIEW_SIDE`] pixels square at most, the after
    /// scaled up to the same size, as a reader at 100% shows it). The document isn't changed.
    pub fn reduce_preview(&self, pages: &[usize], opts: &ReduceOptions) -> Result<ReducePreview> {
        let mut copy = self.clone();
        let report = copy.reduce_pictures(pages, opts)?;
        let after = copy.to_bytes()?.len();
        let parts = report.most.as_ref().and_then(|m| {
            let (w, h) = self.picture_size(m.picture)?;
            // The middle of what is left of it, in its pixels as it was.
            let k = m.cut.unwrap_or([0, 0, w as usize, h as usize]);
            let (kw, kh) = (k[2] - k[0], k[3] - k[1]);
            let side = kw.min(kh).min(PREVIEW_SIDE as usize);
            let (x, y) = (k[0] + (kw - side) / 2, k[1] + (kh - side) / 2);
            // As fractions of a picture `pw` × `ph` from pixel (`x0`, `y0`) of the one as it
            // was, half a pixel in from each side, so that each takes the same pixels.
            let part = |x0: usize, y0: usize, pw: usize, ph: usize| {
                let f = |v: usize, from: usize, of: usize, inset: f32| {
                    ((v - from) as f32 + inset) / of as f32
                };
                [
                    f(x, x0, pw, 0.5),
                    f(y, y0, ph, 0.5),
                    f(x + side, x0, pw, -0.5),
                    f(y + side, y0, ph, -0.5),
                ]
            };
            let (side_u, whole) = (side as u32, part(0, 0, w as usize, h as usize));
            let before = self.picture_part(m.picture, whole, side_u, side_u).ok()?;
            let left = part(k[0], k[1], kw, kh);
            let after = copy.picture_part(m.picture, left, side_u, side_u).ok()?;
            Some((before, after))
        });
        Ok(ReducePreview {
            report,
            after,
            parts,
        })
    }

    /// Picture `id`'s width and height in pixels.
    fn picture_size(&self, id: ObjectId) -> Option<(u32, u32)> {
        let d = &self.doc.get_object(id).ok()?.as_stream().ok()?.dict;
        let (w, h) = (int(d, b"Width")?, int(d, b"Height")?);
        Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?))
    }

    /// The part `part` (fractions of its width and height, `[x0, y0, x1, y1]` from its top
    /// left) of grey or RGB picture `id`, scaled to `w` × `h`, opaque: its mask is left out.
    pub fn picture_part(
        &self,
        id: ObjectId,
        part: [f32; 4],
        w: u32,
        h: u32,
    ) -> Result<crate::render::Bitmap> {
        let s = self.doc.get_object(id)?.as_stream()?;
        let px = redact_img::decode(&self.doc, s, &Dictionary::new(), false)
            .map_err(|e| anyhow::anyhow!(e))?;
        if px.bpc != 8 || !matches!(px.n, 1 | 3) {
            anyhow::bail!("the picture isn't grey or RGB");
        }
        let (pw, ph) = (px.w as f32, px.h as f32);
        let x0 = (part[0] * pw).floor().clamp(0.0, pw - 1.0) as u32;
        let y0 = (part[1] * ph).floor().clamp(0.0, ph - 1.0) as u32;
        let x1 = ((part[2] * pw).ceil() as u32).clamp(x0 + 1, px.w as u32);
        let y1 = ((part[3] * ph).ceil() as u32).clamp(y0 + 1, px.h as u32);
        let rgb = if px.n == 1 {
            let g = GrayImage::from_raw(px.w as u32, px.h as u32, px.data)
                .ok_or_else(|| anyhow::anyhow!("the picture's data is short"))?;
            image::DynamicImage::ImageLuma8(g).to_rgb8()
        } else {
            RgbImage::from_raw(px.w as u32, px.h as u32, px.data)
                .ok_or_else(|| anyhow::anyhow!("the picture's data is short"))?
        };
        let cut = image::imageops::crop_imm(&rgb, x0, y0, x1 - x0, y1 - y0).to_image();
        let shown = image::imageops::resize(&cut, w, h, FilterType::Triangle);
        let rgba = shown
            .pixels()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
        Ok(crate::render::Bitmap {
            width: w as usize,
            height: h as usize,
            rgba,
        })
    }

    /// Every picture every page draws, in their content and the drawings it uses. Refused
    /// ([`crate::TooComplex`]) when a page's drawings draw each other too often to follow
    /// within its budget.
    pub(crate) fn walk_pages(&self) -> Result<Walk> {
        let mut walk = Walk::default();
        for (i, page) in self.page_ids().into_iter().enumerate() {
            let Ok(data) = self
                .doc
                .get_page_content_with_limit(page, crate::MAX_CONTENT)
            else {
                walk.unread = true;
                continue;
            };
            let res = self.resources_of(page, self.inherited(page, b"Resources").as_ref());
            let mut inside = Inside {
                forms: Vec::new(),
                work: Work::new("finding the pictures", budget::limit(STEPS)),
            };
            inside.work.take(data.len() as u64 / 1024)?;
            let at = Place {
                owner: Owner::Page(page),
                ctm: mx::ID,
                shows: Rc::new(Region::rect(self.page_box(page), mx::ID)),
            };
            self.walk(i, &data, res.as_ref(), at, &mut inside, &mut walk)?;
        }
        Ok(walk)
    }

    /// Resources given by `o` (a dictionary or a reference to one) of the page or drawing
    /// `owner`, with the object holding its `/XObject` dictionary.
    fn resources_of(&self, owner: ObjectId, o: Option<&Object>) -> Option<Res> {
        let o = o?;
        let (home, dict) = match o {
            Object::Reference(r) => (*r, self.doc.get_dictionary(*r).ok()?),
            Object::Dictionary(d) => (owner, d),
            _ => return None,
        };
        let home = match dict.get(b"XObject") {
            Ok(Object::Reference(r)) => *r,
            _ => home,
        };
        Some(Res {
            dict: dict.clone(),
            home,
        })
    }

    /// Record in `walk.deep` every picture `res` lists, and those the drawings it lists list,
    /// however deep: a drawing too deeply nested to follow draws with `res`.
    fn unfollowed(&self, res: &Res, walk: &mut Walk) {
        let mut todo = vec![res.dict.clone()];
        while let Some(dict) = todo.pop() {
            let xo = dict.get(b"XObject").and_then(|o| self.doc.dereference(o));
            let Ok(xo) = xo.and_then(|(_, o)| o.as_dict()) else {
                continue;
            };
            for (_, o) in xo.iter() {
                let Ok(id) = o.as_reference() else {
                    continue;
                };
                if !walk.deep.insert(id) {
                    continue;
                }
                let Ok(s) = self.doc.get_object(id).and_then(Object::as_stream) else {
                    continue;
                };
                if let Some(own) = self.resources_of(id, s.dict.get(b"Resources").ok()) {
                    todo.push(own.dict);
                }
            }
        }
    }

    /// Record every picture `data` draws (with resources `res`, from where `at` says) in
    /// `walk`, following drawings it uses (as deep as [`crate::MAX_FORM_NESTING`]), within
    /// the page's budget.
    fn walk(
        &self,
        page: usize,
        data: &[u8],
        res: Option<&Res>,
        at: Place,
        inside: &mut Inside,
        walk: &mut Walk,
    ) -> Result<()> {
        let unread = |walk: &mut Walk| walk.unread |= matches!(at.owner, Owner::Page(_));
        let Ok((data, inline)) = crate::inline::extract(data) else {
            unread(walk);
            return Ok(());
        };
        let Ok(content) = Content::decode(&data) else {
            unread(walk);
            return Ok(());
        };
        walk.read.insert(at.owner.id());
        let deref = |o: &Object| -> Option<Dictionary> {
            Some(self.doc.dereference(o).ok()?.1.as_dict().ok()?.clone())
        };
        let xobjects = res.and_then(|r| deref(r.dict.get(b"XObject").ok()?));
        let spaces = res
            .and_then(|r| deref(r.dict.get(b"ColorSpace").ok()?))
            .unwrap_or_default();
        let (mut ctm, mut shows, mut stack) = (at.ctm, at.shows, Vec::new());
        let mut path = unseen::Path::default();
        for (i, op) in content.operations.iter().enumerate() {
            inside.work.take(1)?;
            match op.operator.as_str() {
                "q" => stack.push((ctm, shows.clone())),
                "Q" => {
                    if let Some((c, s)) = stack.pop() {
                        (ctm, shows) = (c, s);
                    }
                }
                "m" | "l" | "c" | "v" | "y" | "re" | "W" | "W*" | "S" | "s" | "f" | "F" | "f*"
                | "B" | "B*" | "b" | "b*" | "n" => {
                    if let Some(cut) = path.take(op, ctm, &shows) {
                        shows = Rc::new(cut);
                    }
                }
                "cm" => {
                    let n: Vec<f32> = op
                        .operands
                        .iter()
                        .filter_map(|o| o.as_float().ok())
                        .collect();
                    if let [a, b, c, d, e, f] = n[..] {
                        ctm = mx::mul([a, b, c, d, e, f], ctm);
                    }
                }
                "Do" => {
                    let (Some(Object::Name(name)), Some(xo), Some(res)) =
                        (op.operands.first(), xobjects.as_ref(), res)
                    else {
                        continue;
                    };
                    let Ok(Object::Reference(id)) = xo.get(name) else {
                        continue;
                    };
                    let Ok(s) = self.doc.get_object(*id).and_then(Object::as_stream) else {
                        continue;
                    };
                    match s.dict.get(b"Subtype").and_then(Object::as_name) {
                        Ok(b"Image") => {
                            walk.spaces.entry(*id).or_insert_with(|| spaces.clone());
                            walk.uses.entry(*id).or_default().push(Use {
                                page,
                                ctm,
                                home: res.home,
                                site: (at.owner, i),
                                part: shows.part_in(ctm),
                            });
                            walk.seen.push(Seen {
                                page,
                                ctm,
                                picture: Drawn::Object(*id),
                            });
                        }
                        Ok(b"Form") if inside.forms.len() >= crate::MAX_FORM_NESTING => {
                            let own = self.resources_of(*id, s.dict.get(b"Resources").ok());
                            self.unfollowed(own.as_ref().unwrap_or(res), walk);
                        }
                        Ok(b"Form") if !inside.forms.contains(id) => {
                            inside.work.take(1)?;
                            let Ok(inner) = s.get_plain_content_with_limit(crate::MAX_CONTENT)
                            else {
                                continue;
                            };
                            inside.work.take(inner.len() as u64 / 1024)?;
                            let fm = s
                                .dict
                                .get(b"Matrix")
                                .ok()
                                .and_then(|o| self.matrix_of(o))
                                .unwrap_or(mx::ID);
                            // A drawing without resources of its own uses those it is drawn
                            // with.
                            let own = self.resources_of(*id, s.dict.get(b"Resources").ok());
                            let inner_res = own.as_ref().unwrap_or(res);
                            let ctm = mx::mul(fm, ctm);
                            // Only its box of it shows.
                            let bbox = s.dict.get(b"BBox").ok().and_then(|o| self.rect(o));
                            let shows = match bbox {
                                Some(b) => Rc::new(shows.clip(&Region::rect(b, ctm))),
                                None => shows.clone(),
                            };
                            let at = Place {
                                owner: Owner::Form(*id),
                                ctm,
                                shows,
                            };
                            inside.forms.push(*id);
                            self.walk(page, &inner, Some(inner_res), at, inside, walk)?;
                            inside.forms.pop();
                        }
                        _ => {}
                    }
                }
                t if inline.raw(t).is_some() => {
                    *walk.inline.entry(page).or_default() += 1;
                    let raw = inline.raw(t).unwrap_or_default();
                    if let Some(s) = redact_img::inline_stream(raw, &spaces) {
                        walk.seen.push(Seen {
                            page,
                            ctm,
                            picture: Drawn::Inline(Box::new(s)),
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn int(d: &Dictionary, key: &[u8]) -> Option<i64> {
    d.get(key).ok()?.as_i64().ok()
}

/// The resolution a `w` × `h` picture is shown at when drawn with `ctm`: the lower of its
/// two directions' pixels per inch. `None` when it is drawn with no size.
pub(crate) fn shown_ppi(w: f32, h: f32, ctm: M) -> Option<f32> {
    let across = ctm[0].hypot(ctm[1]) / 72.0;
    let down = ctm[2].hypot(ctm[3]) / 72.0;
    (across > 1e-4 && down > 1e-4 && across.is_finite() && down.is_finite())
        .then(|| (w / across).min(h / down))
}

/// For each of `ids`, the objects whose values refer to it.
fn referrers(doc: &Document, ids: &BTreeSet<ObjectId>) -> HashMap<ObjectId, HashSet<ObjectId>> {
    fn each(o: &Object, f: &mut dyn FnMut(ObjectId)) {
        match o {
            Object::Reference(r) => f(*r),
            Object::Array(a) => a.iter().for_each(|o| each(o, f)),
            Object::Dictionary(d) => d.iter().for_each(|(_, o)| each(o, f)),
            Object::Stream(s) => s.dict.iter().for_each(|(_, o)| each(o, f)),
            _ => {}
        }
    }
    let mut out: HashMap<ObjectId, HashSet<ObjectId>> = HashMap::new();
    for (&holder, o) in &doc.objects {
        each(o, &mut |r| {
            if ids.contains(&r) {
                out.entry(r).or_default().insert(holder);
            }
        });
    }
    out
}

/// A picture saved again.
struct Redone {
    image: Stream,
    /// Its masks saved again, each under its key.
    masks: Vec<(&'static str, Stream)>,
    before: usize,
    after: usize,
    /// The pixels left of it ([`unseen::to_keep`]) when it was cut, and its size before.
    cut: Option<[usize; 4]>,
    whole: (usize, usize),
}

/// How many colour components `cs` has when it is grey or RGB (in any of their forms), or
/// `None` for any other colour space; its names followed through `spaces` as
/// [`crate::imgs::followed`] does, so names standing for each other give `None`. The picture
/// is saved again in its own colour space, so a calibrated one is as good as a plain one.
fn plain_components(doc: &Document, cs: &Object, spaces: &Dictionary) -> Option<usize> {
    match crate::imgs::device_equivalent(doc, cs, spaces) {
        Space::Plain(n) | Space::Calibrated(n) => Some(n),
        Space::Other => None,
    }
}

/// Picture `s` (with `/ColorSpace` resources `spaces`), shown at `ppi`, saved again at
/// `target` pixels per inch and cut to pixels `cut` first, or why it is kept. One that can't
/// be scaled is still cut.
fn redo(
    doc: &Document,
    s: &Stream,
    spaces: &Dictionary,
    ppi: Option<f32>,
    target: Option<f32>,
    jpeg: u8,
    cut: Option<[usize; 4]>,
) -> std::result::Result<Redone, KeptWhy> {
    // A mask of another size than the picture's isn't cut with it, so it is kept whole; so is
    // one with pictures to draw in its place (`/Alternates`, `/OPI`): drawn whole where the
    // picture cut goes, they would be squeezed.
    let size = |d: &Dictionary| (int(d, b"Width"), int(d, b"Height"));
    let fits = |key: &[u8]| match s.dict.get(key).and_then(|o| doc.dereference(o)) {
        Ok((_, Object::Stream(m))) => size(&m.dict) == size(&s.dict),
        _ => true,
    };
    let stands_in = s.dict.has(b"Alternates") || s.dict.has(b"OPI");
    let cut = cut.filter(|_| fits(b"SMask") && fits(b"Mask") && !stands_in);
    let scale = match (ppi, target) {
        (Some(ppi), Some(target)) if ppi > target * SLACK => Some(target / ppi),
        _ => None,
    };
    match (scale, cut) {
        (None, None) if target.is_some() => Err(KeptWhy::Resolution),
        (None, None) => Err(KeptWhy::Kind),
        (None, Some(cut)) => cut_only(doc, s, spaces, cut),
        (Some(scale), cut) => match scaled(doc, s, spaces, scale, jpeg, cut) {
            Err(KeptWhy::Kind) if cut.is_some() => cut_only(doc, s, spaces, cut.unwrap()),
            r => r,
        },
    }
}

/// Picture `s` cut to pixels `cut`, saved again as it was: a JPEG at its own quality, the
/// rest without loss.
fn cut_only(
    doc: &Document,
    s: &Stream,
    spaces: &Dictionary,
    cut: [usize; 4],
) -> std::result::Result<Redone, KeptWhy> {
    let filters: Vec<&[u8]> = s.filters().unwrap_or_default();
    let readable = match filters.as_slice() {
        [b"DCTDecode"] => crate::imgs::jpeg_components(&s.content).is_some_and(|n| n != 4),
        [b"CCITTFaxDecode"] => true,
        f => f.iter().all(|f| LOSSLESS.contains(f)),
    };
    if !readable {
        return Err(KeptWhy::Kind);
    }
    let px = redact_img::decode(doc, s, spaces, false).map_err(|_| KeptWhy::Unreadable)?;
    let whole = (px.w, px.h);
    if cut[2] > px.w || cut[3] > px.h {
        return Err(KeptWhy::Unreadable);
    }
    let mut part = px.part(cut);
    if let Codec::Jpeg(_) = part.codec {
        let own = crate::imgs::jpeg_quality(&s.content);
        part.codec = Codec::Jpeg(own.unwrap_or(JPEG_UNKNOWN));
    }
    let image = redact_img::encode(s, part).map_err(|_| KeptWhy::Unreadable)?;
    let mut before = s.content.len();
    let mut masks = Vec::new();
    for (key, stencil) in [("SMask", false), ("Mask", true)] {
        let mask = s.dict.get(key.as_bytes()).and_then(|o| doc.dereference(o));
        let Ok((_, Object::Stream(ms))) = mask else {
            continue;
        };
        let mp = redact_img::decode(doc, ms, spaces, stencil).map_err(|_| KeptWhy::Unreadable)?;
        if (mp.w, mp.h) != whole {
            return Err(KeptWhy::Kind);
        }
        before += ms.content.len();
        let m = redact_img::encode(ms, mp.part(cut)).map_err(|_| KeptWhy::Unreadable)?;
        masks.push((key, m));
    }
    let after = image.content.len() + masks.iter().map(|(_, m)| m.content.len()).sum::<usize>();
    if after >= before {
        return Err(KeptWhy::NotSmaller);
    }
    Ok(Redone {
        image,
        masks,
        before,
        after,
        cut: Some(cut),
        whole,
    })
}

/// The filters a picture compressed without loss may have.
const LOSSLESS: [&[u8]; 6] = [
    b"FlateDecode",
    b"LZWDecode",
    b"RunLengthDecode",
    b"ASCII85Decode",
    b"ASCIIHexDecode",
    b"BrotliDecode",
];

/// The quality a JPEG whose own can't be told is saved at once cut.
const JPEG_UNKNOWN: u8 = 85;

/// Picture `s` cut to pixels `cut` when given, then scaled by `scale` and saved again: grey
/// and RGB pictures of 8 bits a colour only.
fn scaled(
    doc: &Document,
    s: &Stream,
    spaces: &Dictionary,
    scale: f32,
    jpeg: u8,
    cut: Option<[usize; 4]>,
) -> std::result::Result<Redone, KeptWhy> {
    let d = &s.dict;
    let stencil = d
        .get(b"ImageMask")
        .and_then(Object::as_bool)
        .unwrap_or(false);
    if stencil || d.has(b"Mask") || d.has(b"Decode") || int(d, b"BitsPerComponent") != Some(8) {
        return Err(KeptWhy::Kind);
    }
    let filters: Vec<&[u8]> = s.filters().unwrap_or_default();
    let jpeg_in = filters.as_slice() == [b"DCTDecode".as_slice()];
    if !filters.iter().all(|f| {
        matches!(
            *f,
            b"DCTDecode"
                | b"FlateDecode"
                | b"LZWDecode"
                | b"RunLengthDecode"
                | b"ASCII85Decode"
                | b"ASCIIHexDecode"
        )
    }) || (filters.contains(&b"DCTDecode".as_slice()) && !jpeg_in)
    {
        return Err(KeptWhy::Kind);
    }
    let cs = d.get(b"ColorSpace").map_err(|_| KeptWhy::Kind)?;
    let n = plain_components(doc, cs, spaces).ok_or(KeptWhy::Kind)?;
    if jpeg_in && crate::imgs::jpeg_components(&s.content) != Some(n as u8) {
        return Err(KeptWhy::Kind);
    }
    let px = redact_img::decode(doc, s, spaces, false).map_err(|_| KeptWhy::Unreadable)?;
    if px.n != n || px.bpc != 8 {
        return Err(KeptWhy::Kind);
    }
    let whole = (px.w, px.h);
    if cut.is_some_and(|c| c[2] > px.w || c[3] > px.h) {
        return Err(KeptWhy::Unreadable);
    }
    let px = match cut {
        Some(c) => px.part(c),
        None => px,
    };
    let mask = match d.get(b"SMask") {
        Ok(m) => {
            let ms = doc
                .dereference(m)
                .and_then(|(_, o)| o.as_stream())
                .map_err(|_| KeptWhy::Unreadable)?;
            if ms.dict.has(b"Decode") || int(&ms.dict, b"BitsPerComponent") != Some(8) {
                return Err(KeptWhy::Kind);
            }
            let mp = redact_img::decode(doc, ms, spaces, false).map_err(|_| KeptWhy::Unreadable)?;
            if mp.n != 1 || mp.bpc != 8 {
                return Err(KeptWhy::Kind);
            }
            let mp = match cut {
                Some(c) if (mp.w, mp.h) == whole => mp.part(c),
                Some(_) => return Err(KeptWhy::Kind),
                None => mp,
            };
            Some((ms, mp))
        }
        Err(_) => None,
    };
    let size = |w: usize, h: usize| {
        (
            ((w as f32 * scale).round() as usize).max(1),
            ((h as f32 * scale).round() as usize).max(1),
        )
    };
    let (w, h) = size(px.w, px.h);
    let codec = if jpeg_in {
        let own = crate::imgs::jpeg_quality(&s.content);
        Codec::Jpeg(own.map_or(jpeg, |q| q.min(jpeg)))
    } else if few_colours(&px) {
        Codec::Raw
    } else {
        Codec::Jpeg(jpeg)
    };
    let before = s.content.len() + mask.as_ref().map_or(0, |(ms, _)| ms.content.len());
    let data = resize(&px, w, h);
    let image = redact_img::encode(
        s,
        Samples {
            w,
            h,
            n,
            bpc: 8,
            data,
            codec,
        },
    )
    .map_err(|_| KeptWhy::Unreadable)?;
    let mask = match mask {
        Some((ms, mp)) => {
            // A mask the picture's size (one with `/Matte` must be) stays its size.
            let (mw, mh) = if (mp.w, mp.h) == (px.w, px.h) {
                (w, h)
            } else {
                size(mp.w, mp.h)
            };
            let data = resize(&mp, mw, mh);
            let m = Samples {
                w: mw,
                h: mh,
                n: 1,
                bpc: 8,
                data,
                codec: Codec::Raw,
            };
            Some(redact_img::encode(ms, m).map_err(|_| KeptWhy::Unreadable)?)
        }
        None => None,
    };
    let after = image.content.len() + mask.as_ref().map_or(0, |m| m.content.len());
    if after >= before {
        return Err(KeptWhy::NotSmaller);
    }
    Ok(Redone {
        image,
        masks: mask.into_iter().map(|m| ("SMask", m)).collect(),
        before,
        after,
        cut,
        whole,
    })
}

/// Whether 8-bit picture `px` has at most [`FEW_COLOURS`] colours.
fn few_colours(px: &Samples) -> bool {
    let mut seen = HashSet::new();
    for c in px.data.chunks_exact(px.n) {
        seen.insert(c);
        if seen.len() > FEW_COLOURS {
            return false;
        }
    }
    true
}

/// 8-bit samples `px` (grey or RGB) scaled to `w` × `h`.
fn resize(px: &Samples, w: usize, h: usize) -> Vec<u8> {
    let (sw, sh) = (px.w as u32, px.h as u32);
    let (w, h) = (w as u32, h as u32);
    if px.n == 1 {
        let img = GrayImage::from_raw(sw, sh, px.data.clone()).expect("the samples' size");
        image::imageops::resize(&img, w, h, FilterType::CatmullRom).into_raw()
    } else {
        let img = RgbImage::from_raw(sw, sh, px.data.clone()).expect("the samples' size");
        image::imageops::resize(&img, w, h, FilterType::CatmullRom).into_raw()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_resolution_shown_is_the_lower_of_both_directions_and_follows_turns() {
        // 600 × 300 pixels drawn 2 × 1 inches: 300 ppi both ways.
        assert_eq!(
            shown_ppi(600.0, 300.0, [144.0, 0.0, 0.0, 72.0, 0.0, 0.0]),
            Some(300.0)
        );
        // Squeezed across: 600 over 1 inch, 300 over 1 inch.
        assert_eq!(
            shown_ppi(600.0, 300.0, [72.0, 0.0, 0.0, 72.0, 0.0, 0.0]),
            Some(300.0)
        );
        // Turned a quarter: the same sizes.
        let turned = shown_ppi(600.0, 300.0, [0.0, 144.0, -72.0, 0.0, 0.0, 0.0]).unwrap();
        assert!((turned - 300.0).abs() < 1e-3);
        assert_eq!(
            shown_ppi(600.0, 300.0, [0.0, 0.0, 0.0, 72.0, 0.0, 0.0]),
            None
        );
    }

    #[test]
    fn few_colours_counts_up_to_its_limit() {
        let px = |data: Vec<u8>| Samples {
            w: data.len() / 3,
            h: 1,
            n: 3,
            bpc: 8,
            data,
            codec: Codec::Raw,
        };
        assert!(few_colours(&px([1, 2, 3].repeat(1000))));
        let many: Vec<u8> = (0..300u32)
            .flat_map(|i| [(i % 256) as u8, (i / 256) as u8, 0])
            .collect();
        assert!(!few_colours(&px(many)));
    }
}
