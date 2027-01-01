//! The frames of the paragraphs LimarePDF set (NEW-15, the user's finding in batch 49's
//! stage 1): a PDF keeps no paragraph's edges, so a paragraph's frame is read from where its
//! lines are, and one centred or made narrower than its frame was read narrower each time,
//! each alignment after moving it on. A paragraph whose edges or alignment were set, or
//! whose frame was read from here, is recorded on its page as it was written, in the page's
//! private data for LimarePDF (`/PieceInfo /LimarePDF /Private /Frames`, ISO 32000's
//! page-piece dictionary, which other apps leave alone), with the page's date of change the
//! standard asks for beside it; and its frame is read from here again while its lines are
//! where they were written ([`kept_for`]). Remove hidden data's private data takes it away.
//! The page's data for LimarePDF is read and written in [`crate::page_data`].
//!
//! Positions are in points on the displayed page (y down), as [`crate::Block`]'s.

use crate::matrix as mx;
use crate::paragraph::{Align, Block, Doubt, Frame, LineSpacing, VisualLine};
use crate::{Pdf, Result};
use lopdf::{Document, Object, ObjectId};

/// The frames' key in the page's private data for LimarePDF.
const KEY: &[u8] = b"Frames";

/// The key of the paragraphs' indents and spacing beside their frames (#241): a list of its
/// own, as a frame of other than five or six numbers isn't read by the versions before.
const FORMATS: &[u8] = b"Formats";

/// The most frames a page keeps, the oldest dropped first.
const MOST: usize = 500;

/// How far a line's baseline may be from where its frame was recorded for the frame to be
/// its paragraph's still (points).
const NEAR: f32 = 0.5;

/// How far an aligned line's ends may be from where its alignment puts them, in its
/// sizes: a line is written within a fraction of a point of its place, its box read from
/// its glyphs.
const PLACED: f32 = 0.15;

/// A paragraph's frame as LimarePDF wrote it: its first and last lines' baselines, its
/// lines' left and right edges (inside its indents), its first line's indent (the
/// paragraph's own, kept while it is centred or right-aligned), and the spacing of its lines
/// (BUG-47: a paragraph of one line, as Enter makes, shows none; 0 where a record doesn't
/// say); and its indents and spacing where they were set (#241).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KeptFrame {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
    pub indent: f32,
    pub spacing: f32,
    pub format: Option<KeptFormat>,
}

/// What LimarePDF recorded of a paragraph's indents and spacing beside its frame (#241),
/// besides its first line's indent, which the frame keeps: its left and right indents, its
/// line spacing as set, and the space before and after it. Its frame's edges are its lines',
/// so a version before reads the paragraph between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KeptFormat {
    pub left: f32,
    pub right: f32,
    pub line: LineSpacing,
    pub before: f32,
    pub after: f32,
}

impl KeptFormat {
    /// An entry of the formats' list ([`FORMATS`]): its frame's top, bottom, left and right,
    /// then its left and right indents, its line spacing as a name and a number
    /// (`/Multiple 1.5`, `/Exactly 14`), and the space before and after it; with what frame
    /// it is for.
    fn of(entry: &[Object]) -> Option<([f32; 4], Self)> {
        let num = |i: usize| entry.get(i)?.as_float().ok().filter(|v| v.is_finite());
        let [top, bottom, left, right] = [0, 1, 2, 3].map(num);
        let frame = [top?, bottom?, left?, right?];
        let [li, ri, at, before, after] = [4, 5, 7, 8, 9].map(num);
        let (li, ri, at, before, after) = (li?, ri?, at?, before?, after?);
        let line = match entry.get(6)?.as_name().ok()? {
            b"Multiple" if at > 0.0 => LineSpacing::Multiple(at),
            b"Exactly" if at > 0.0 => LineSpacing::Exactly(at),
            _ => return None,
        };
        let sound = li >= 0.0 && ri >= 0.0 && before >= 0.0 && after >= 0.0;
        (sound && entry.len() == 10).then_some((
            frame,
            Self {
                left: li,
                right: ri,
                line,
                before,
                after,
            },
        ))
    }

    /// Its entry in the formats' list, for `frame`.
    fn object(&self, frame: &KeptFrame) -> Object {
        let (name, at) = match self.line {
            LineSpacing::Multiple(m) => ("Multiple", m),
            LineSpacing::Exactly(p) => ("Exactly", p),
        };
        let n = |v: f32| Object::from(round(v));
        Object::Array(vec![
            n(frame.top),
            n(frame.bottom),
            n(frame.left),
            n(frame.right),
            n(self.left),
            n(self.right),
            Object::Name(name.as_bytes().to_vec()),
            Object::from((at * 1000.0).round() / 1000.0),
            n(self.before),
            n(self.after),
        ])
    }
}

impl KeptFrame {
    /// Its top, bottom, left and right as written, which its format's entry names.
    fn place(&self) -> [f32; 4] {
        [self.top, self.bottom, self.left, self.right].map(round)
    }

    fn of(nums: &[Object]) -> Option<Self> {
        let n: Vec<f32> = nums.iter().filter_map(|o| o.as_float().ok()).collect();
        let (top, bottom, left, right, indent, spacing) = match n[..] {
            [top, bottom, left, right, indent] => (top, bottom, left, right, indent, 0.0),
            [top, bottom, left, right, indent, spacing] => {
                (top, bottom, left, right, indent, spacing)
            }
            _ => return None,
        };
        let all = [top, bottom, left, right, indent, spacing];
        let sound = left < right && top <= bottom && spacing >= 0.0;
        (all.iter().all(|v| v.is_finite()) && sound).then_some(Self {
            top,
            bottom,
            left,
            right,
            indent,
            spacing,
            format: None,
        })
    }

    fn object(&self) -> Object {
        let nums = [
            self.top,
            self.bottom,
            self.left,
            self.right,
            self.indent,
            self.spacing,
        ];
        Object::Array(nums.iter().map(|&v| Object::from(round(v))).collect())
    }
}

/// `v` to a hundredth of a point, as the frame is written.
fn round(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// The array `o` is or refers to in `doc`.
fn array<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Vec<Object>> {
    doc.dereference(o).ok()?.1.as_array().ok()
}

/// Whether line `l` is within frame `k`'s edges, to within its size: a line written there
/// strays from them by a fraction of a point at most, another column is further off. A
/// hanging first line starts its indent left of them.
fn inside(l: &VisualLine, k: &KeptFrame) -> bool {
    let hang = k.indent.min(0.0);
    l.bbox[0] >= k.left + hang - l.size && l.bbox[2] <= k.right + l.size
}

/// Whether line `l` is one of the lines frame `k` was written for: from its first baseline
/// to its last, and within its edges.
fn of(l: &VisualLine, k: &KeptFrame) -> bool {
    l.baseline >= k.top - NEAR && l.baseline <= k.bottom + NEAR && inside(l, k)
}

/// The frame of `kept` that block `block` was written in, if its lines are still where it
/// was written: its first and last baselines where they were, and every line within its
/// edges.
pub(crate) fn kept_for(block: &Block, kept: &[KeptFrame]) -> Option<KeptFrame> {
    let (first, last) = (block.lines.first()?, block.lines.last()?);
    (kept.iter().rev())
        .find(|k| {
            (first.baseline - k.top).abs() <= NEAR
                && (last.baseline - k.bottom).abs() <= NEAR
                && block.lines.iter().all(|l| inside(l, k))
        })
        .copied()
}

/// Page blocks `blocks` with the lines of each paragraph LimarePDF wrote, by its frame in
/// `kept`, one block again where the page's lines are read otherwise: centred or
/// right-aligned, a paragraph's lines can read as several paragraphs (a short line looks
/// like a paragraph's last), or with a line of its neighbours'; the paragraphs Enter made
/// as one narrow block. Lines are taken only where the paragraph is still there, its first
/// and last lines where they were written; the blocks they are taken from keep the rest,
/// now in doubt. A block of them, or one read as them already, is confident, LimarePDF
/// having written it as one (a line on its own too, BUG-47), in its frame and aligned as
/// its lines are there.
pub(crate) fn regroup(blocks: Vec<Block>, kept: &[KeptFrame]) -> Vec<Block> {
    let mut blocks = blocks;
    for k in kept {
        let taken: Vec<&VisualLine> = (blocks.iter().flat_map(|b| &b.lines))
            .filter(|l| of(l, k))
            .collect();
        let mut lines: Vec<VisualLine> = taken.into_iter().cloned().collect();
        lines.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
            continue;
        };
        if (first.baseline - k.top).abs() > NEAR || (last.baseline - k.bottom).abs() > NEAR {
            continue;
        }
        let whole = |b: &Block| b.lines.len() == lines.len() && b.lines.iter().all(|l| of(l, k));
        if let Some(b) = blocks.iter_mut().find(|b| whole(b)) {
            b.frame = frame_of(k, &b.lines, b.frame.align);
            b.doubt = None;
            continue;
        }
        let Some(at) = blocks.iter().position(|b| b.lines.iter().any(|l| of(l, k))) else {
            continue;
        };
        let read = blocks[at].frame.align;
        let block = Block {
            frame: frame_of(k, &lines, read),
            lines,
            doubt: None,
        };
        let mut out = Vec::with_capacity(blocks.len());
        for (i, mut b) in blocks.into_iter().enumerate() {
            if i == at {
                out.push(block.clone());
            }
            let before = b.lines.len();
            b.lines.retain(|l| !of(l, k));
            if b.lines.len() == before {
                out.push(b);
            } else if let Some(rest) = rest_of(b) {
                out.push(rest);
            }
        }
        blocks = out;
    }
    blocks
}

/// What is left of block `b` once lines are taken from it, if any: its frame's edges and
/// first baseline its lines', in doubt.
fn rest_of(mut b: Block) -> Option<Block> {
    let first = b.lines.first()?;
    let left = b.lines.iter().map(|l| l.bbox[0]).fold(f32::MAX, f32::min);
    let right = b.lines.iter().map(|l| l.bbox[2]).fold(f32::MIN, f32::max);
    b.frame = Frame {
        left,
        right,
        baseline: first.baseline,
        indent: first.bbox[0] - left,
        ..b.frame
    };
    if b.lines.len() < 2 {
        b.frame.spacing = 0.0;
    }
    b.doubt = b.doubt.or(Some(Doubt::WeakBreak));
    Some(b)
}

/// The frame of a paragraph LimarePDF wrote in `k`, its lines `lines` (top to bottom):
/// `k`'s edges and indent, the alignment its lines have there (justified when every line
/// but the last reaches both edges; else left, right or centred where every line is),
/// `read` where none fits, and their spacing, `k`'s for a line on its own.
fn frame_of(k: &KeptFrame, lines: &[VisualLine], read: Align) -> Frame {
    let near = |a: f32, b: f32, l: &VisualLine| (a - b).abs() <= (PLACED * l.size).max(1.0);
    let starts = |j: usize, l: &VisualLine| {
        let indent = if j == 0 { k.indent } else { 0.0 };
        near(l.bbox[0], k.left + indent, l)
    };
    let ends = |l: &VisualLine| near(l.bbox[2], k.right, l);
    let middle = (k.left + k.right) / 2.0;
    let centred = |l: &VisualLine| near((l.bbox[0] + l.bbox[2]) / 2.0, middle, l);
    let n = lines.len();
    let all = |f: &dyn Fn(usize, &VisualLine) -> bool| (0..n).all(|j| f(j, &lines[j]));
    let align = if n >= 2 && all(&|j, l| starts(j, l) && (j + 1 == n || ends(l))) {
        Align::Justified
    } else if all(&starts) {
        Align::Left
    } else if all(&|_, l| ends(l)) {
        Align::Right
    } else if all(&|_, l| centred(l)) {
        Align::Centre
    } else {
        read
    };
    let gap = |w: &[VisualLine]| w[1].baseline - w[0].baseline;
    let mut gaps: Vec<f32> = lines.windows(2).map(gap).collect();
    gaps.sort_by(f32::total_cmp);
    let spacing = gaps.get(gaps.len() / 2).copied().unwrap_or(k.spacing);
    Frame {
        left: k.left,
        right: k.right,
        baseline: lines.first().map_or(k.top, |l| l.baseline),
        spacing,
        align,
        indent: k.indent,
    }
}

impl Pdf {
    /// The frames recorded on page `page` ([`KeptFrame`]), oldest first, each with its
    /// indents and spacing where they are recorded for it; none where the record is missing
    /// or not as LimarePDF writes it.
    pub(crate) fn kept_frames(&self, page: ObjectId) -> Vec<KeptFrame> {
        let doc = &self.doc;
        let list = |key: &[u8]| {
            let all = self.page_data(page, key).and_then(|o| o.as_array().ok());
            all.into_iter().flatten().filter_map(|o| array(doc, o))
        };
        let formats: Vec<([f32; 4], KeptFormat)> =
            list(FORMATS).filter_map(|a| KeptFormat::of(a)).collect();
        (list(KEY).filter_map(|a| KeptFrame::of(a)))
            .map(|mut k| {
                let at = k.place();
                let own = formats.iter().rev().find(|(f, _)| *f == at);
                k.format = own.map(|(_, f)| *f);
                k
            })
            .collect()
    }

    /// Record `written` on page `page`, the frames of the paragraphs an edit wrote there (one
    /// for each that Enter started), in place of those of the lines they overlap, there now
    /// or before (from `was`'s first baseline to its last), and date the page's change
    /// ([`Pdf::set_page_data`]: the page's other data, LimarePDF's and other apps', stays).
    pub(crate) fn keep_frames(
        &mut self,
        page: ObjectId,
        written: &[KeptFrame],
        was: (f32, f32),
    ) -> Result<()> {
        let mut frames = self.kept_frames(page);
        let (mut top, mut bottom) = was;
        let (mut left, mut right) = (f32::MAX, f32::MIN);
        for f in written {
            (top, bottom) = (top.min(f.top), bottom.max(f.bottom));
            (left, right) = (left.min(f.left), right.max(f.right));
        }
        frames.retain(|k| {
            k.bottom < top - NEAR || k.top > bottom + NEAR || k.right < left || k.left > right
        });
        frames.extend_from_slice(written);
        let extra = frames.len().saturating_sub(MOST);
        frames.drain(..extra);
        self.write_frames(page, &frames)
    }

    /// Page `page`'s frames moved as its corner as shown moves when its crop box changes
    /// (the stage 4 audit's A2.15): from where `was`, its [`Pdf::visual_matrix`] before, put
    /// the corner to where it is now, so that they stay where their lines are. A page turned
    /// otherwise than when they were written shows their lines turned, edited a line at a
    /// time; turned back, they are where they were.
    pub(crate) fn frames_follow_crop(
        &mut self,
        page: ObjectId,
        was: ([f32; 6], f32, f32),
    ) -> Result<()> {
        let (before, _, h) = was;
        let (now, _, h_now) = self.visual_matrix(page);
        let Some(back) = mx::inv(now) else {
            return Ok(());
        };
        // The top left corner shown before (y up from the foot in `before`), where it is now.
        let (x, y) = mx::apply(before, 0.0, h);
        let (u, v) = mx::apply(back, x, y);
        self.move_frames(page, 1.0, (u, h_now - v))
    }

    /// Page `page`'s frames, with their indents and spacing, moved as its content is when it
    /// is resized (#248) or cropped: `scale` times as large on the page as shown, then
    /// shifted by `shift` (points across and down), so that they are still where their lines
    /// are. Nothing is written where the page has none.
    pub(crate) fn move_frames(
        &mut self,
        page: ObjectId,
        scale: f32,
        shift: (f32, f32),
    ) -> Result<()> {
        if self.page_data(page, KEY).is_none() && self.page_data(page, FORMATS).is_none() {
            return Ok(());
        }
        let (dx, dy) = shift;
        let frames: Vec<KeptFrame> = (self.kept_frames(page).into_iter())
            .map(|k| KeptFrame {
                top: k.top * scale + dy,
                bottom: k.bottom * scale + dy,
                left: k.left * scale + dx,
                right: k.right * scale + dx,
                indent: k.indent * scale,
                spacing: k.spacing * scale,
                format: k.format.map(|f| KeptFormat {
                    left: f.left * scale,
                    right: f.right * scale,
                    line: match f.line {
                        LineSpacing::Exactly(p) => LineSpacing::Exactly(p * scale),
                        multiple => multiple,
                    },
                    before: f.before * scale,
                    after: f.after * scale,
                }),
            })
            .collect();
        self.write_frames(page, &frames)
    }

    /// Make `frames` page `page`'s, each one's format beside it where it has one, and date
    /// the page's change.
    fn write_frames(&mut self, page: ObjectId, frames: &[KeptFrame]) -> Result<()> {
        let kept = frames.iter().map(KeptFrame::object).collect::<Vec<_>>();
        self.set_page_data(page, KEY, Some(Object::Array(kept)))?;
        let formats: Vec<Object> = (frames.iter())
            .filter_map(|k| Some(k.format?.object(k)))
            .collect();
        let formats = (!formats.is_empty()).then_some(Object::Array(formats));
        if formats.is_some() || self.page_data(page, FORMATS).is_some() {
            self.set_page_data(page, FORMATS, formats)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A visual line on baseline `y` from `x0` to `x1`, 10 points high.
    fn line(y: f32, x0: f32, x1: f32) -> VisualLine {
        VisualLine {
            pieces: Vec::new(),
            bbox: [x0, y - 8.0, x1, y + 2.0],
            baseline: y,
            size: 10.0,
        }
    }

    /// A block of `lines`, framed by them, read as `align`.
    fn block(lines: Vec<VisualLine>, align: Align, doubt: Option<Doubt>) -> Block {
        let left = lines.iter().map(|l| l.bbox[0]).fold(f32::MAX, f32::min);
        let right = lines.iter().map(|l| l.bbox[2]).fold(f32::MIN, f32::max);
        let frame = Frame {
            left,
            right,
            baseline: lines[0].baseline,
            spacing: 12.0,
            align,
            indent: 0.0,
        };
        Block {
            lines,
            frame,
            doubt,
        }
    }

    /// The user's finding, its second part: a paragraph LimarePDF centred, read back as
    /// two blocks and with a neighbour's line joined to the second, is one block again,
    /// confident, in its kept frame, read as centred; the neighbour's line a block of its own,
    /// in doubt. Its lines moved elsewhere (its first not where it was written), the blocks
    /// are left as read.
    #[test]
    fn a_paragraph_written_as_one_reads_as_one_again() {
        let k = KeptFrame {
            top: 100.0,
            bottom: 148.0,
            left: 72.0,
            right: 512.0,
            indent: 0.0,
            spacing: 12.0,
            format: None,
        };
        let c = |y: f32, w: f32| line(y, 292.0 - w / 2.0, 292.0 + w / 2.0);
        let top = block(vec![c(100.0, 400.0), c(112.0, 380.0)], Align::Centre, None);
        let rest = vec![
            c(124.0, 300.0),
            c(136.0, 410.0),
            c(148.0, 200.0),
            line(160.0, 72.0, 300.0),
        ];
        let below = block(rest, Align::Centre, Some(Doubt::WeakBreak));
        let out = regroup(vec![top.clone(), below.clone()], &[k]);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0].lines.len(), 5);
        assert_eq!((out[0].frame.left, out[0].frame.right), (72.0, 512.0));
        assert_eq!((out[0].frame.align, out[0].doubt), (Align::Centre, None));
        assert_eq!(out[1].lines.len(), 1);
        assert!(out[1].doubt.is_some());
        let moved = KeptFrame { top: 90.0, ..k };
        assert_eq!(regroup(vec![top, below], &[moved]).len(), 2);
    }

    /// BUG-47: a paragraph Enter made, a line on its own read as one block already, is
    /// confident in its kept frame, its spacing the frame's; a line the frame doesn't hold
    /// stays a line on its own.
    #[test]
    fn a_line_written_as_a_paragraph_reads_as_one_in_its_frame() {
        let k = KeptFrame {
            top: 160.0,
            bottom: 160.0,
            left: 72.0,
            right: 512.0,
            indent: 18.0,
            spacing: 16.0,
            format: None,
        };
        let one = Some(Doubt::OneLine);
        let alone = |y: f32| block(vec![line(y, 90.0, 160.0)], Align::Left, one);
        let out = regroup(vec![alone(160.0), alone(200.0)], &[k]);
        assert_eq!(out.len(), 2, "{out:?}");
        let f = out[0].frame;
        let framed = (f.left, f.right, f.indent, f.spacing);
        assert_eq!(framed, (72.0, 512.0, 18.0, 16.0));
        assert_eq!((f.align, out[0].doubt), (Align::Left, None));
        assert_eq!(out[1], alone(200.0));
    }

    #[test]
    fn a_frame_is_read_only_as_written() {
        let r = |v: f32| Object::from(v);
        let good = [r(100.0), r(160.0), r(72.0), r(512.0), r(18.0), r(13.2)];
        let k = KeptFrame::of(&good).expect("a frame");
        let framed = (k.left, k.right, k.indent, k.spacing);
        assert_eq!(framed, (72.0, 512.0, 18.0, 13.2));
        let k = KeptFrame::of(&good[..5]).expect("a frame without its spacing");
        assert_eq!((k.indent, k.spacing), (18.0, 0.0));
        assert!(KeptFrame::of(&good[..4]).is_none(), "four numbers");
        let backwards = [r(100.0), r(160.0), r(512.0), r(72.0), r(0.0)];
        assert!(KeptFrame::of(&backwards).is_none(), "edges backwards");
        let name = Object::Name(b"x".to_vec());
        let named = [r(100.0), r(160.0), r(72.0), name, r(0.0)];
        assert!(KeptFrame::of(&named).is_none(), "not a number");
        let less = [r(100.0), r(160.0), r(72.0), r(512.0), r(0.0), r(-1.0)];
        assert!(KeptFrame::of(&less).is_none(), "spacing below none");
    }

    /// An entry of the formats' list is read only as LimarePDF writes it, ten items; one
    /// otherwise is not read, its frame kept alone. Written, an entry is read back as it was.
    #[test]
    fn a_format_is_read_only_as_written() {
        let r = |v: f32| Object::from(v);
        let name = |n: &str| Object::Name(n.as_bytes().to_vec());
        let frame = [r(100.0), r(160.0), r(72.0), r(512.0)];
        let entry = |items: [Object; 6]| frame.iter().cloned().chain(items).collect::<Vec<_>>();
        let good = entry([r(36.0), r(0.0), name("Multiple"), r(1.5), r(6.0), r(12.0)]);
        let (at, f) = KeptFormat::of(&good).expect("a format");
        assert_eq!(at, [100.0, 160.0, 72.0, 512.0]);
        let want = KeptFormat {
            left: 36.0,
            right: 0.0,
            line: LineSpacing::Multiple(1.5),
            before: 6.0,
            after: 12.0,
        };
        assert_eq!(f, want);
        let exactly = entry([r(0.0), r(0.0), name("Exactly"), r(14.0), r(0.0), r(0.0)]);
        let line = KeptFormat::of(&exactly).map(|(_, f)| f.line);
        assert_eq!(line, Some(LineSpacing::Exactly(14.0)));
        assert!(KeptFormat::of(&good[..9]).is_none(), "nine items");
        let more = good.iter().cloned().chain([r(0.0)]).collect::<Vec<_>>();
        assert!(KeptFormat::of(&more).is_none(), "eleven items");
        // A left indent, a spacing and the space after.
        let of = |li: f32, line: &str, at: f32, after: f32| {
            entry([r(li), r(0.0), name(line), r(at), r(0.0), r(after)])
        };
        let wrong = [
            ("an unknown spacing", of(0.0, "Least", 14.0, 0.0)),
            ("no spacing", of(0.0, "Multiple", 0.0, 0.0)),
            ("an indent below none", of(-1.0, "Multiple", 1.0, 0.0)),
            ("space below none", of(0.0, "Multiple", 1.0, -6.0)),
            ("not finite", of(f32::NAN, "Multiple", 1.0, 0.0)),
        ];
        for (what, e) in wrong {
            assert!(KeptFormat::of(&e).is_none(), "{what}");
        }
        let mut named = of(0.0, "Multiple", 1.0, 0.0);
        named[5] = name("x");
        assert!(KeptFormat::of(&named).is_none(), "not a number");
        let k = KeptFrame {
            top: 100.0,
            bottom: 160.0,
            left: 72.0,
            right: 512.0,
            indent: 18.0,
            spacing: 13.2,
            format: Some(want),
        };
        let written = want.object(&k);
        let back = KeptFormat::of(written.as_array().unwrap());
        assert_eq!(back, Some((k.place(), want)));
    }

    /// A resized page's frames move with its content (#248): their places scaled and
    /// shifted, their indents, spacing and space before and after scaled, a spacing of
    /// so many lines left as it is, each still read with its format. A page with none gets
    /// none.
    #[test]
    fn frames_move_with_a_resized_pages_content() {
        let mut pdf = Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        pdf.insert_blank(1, 612.0, 792.0).unwrap();
        let page = pdf.page_ids()[0];
        let format = |line| KeptFormat {
            left: 36.0,
            right: 18.0,
            line,
            before: 6.0,
            after: 12.0,
        };
        let frame = |top: f32, format| KeptFrame {
            top,
            bottom: top + 60.0,
            left: 72.0,
            right: 512.0,
            indent: 18.0,
            spacing: 14.0,
            format: Some(format),
        };
        let kept = [
            frame(100.0, format(LineSpacing::Multiple(1.5))),
            frame(300.0, format(LineSpacing::Exactly(14.0))),
        ];
        pdf.keep_frames(page, &kept, (100.0, 360.0)).unwrap();
        pdf.move_frames(page, 0.5, (10.0, 20.0)).unwrap();
        let got = pdf.kept_frames(page);
        let want = |top: f32, line| KeptFrame {
            top: top * 0.5 + 20.0,
            bottom: (top + 60.0) * 0.5 + 20.0,
            left: 46.0,
            right: 266.0,
            indent: 9.0,
            spacing: 7.0,
            format: Some(KeptFormat {
                left: 18.0,
                right: 9.0,
                line,
                before: 3.0,
                after: 6.0,
            }),
        };
        let wanted = [
            want(100.0, LineSpacing::Multiple(1.5)),
            want(300.0, LineSpacing::Exactly(7.0)),
        ];
        assert_eq!(got, wanted);
        let other = pdf.page_ids()[1];
        pdf.move_frames(other, 0.5, (10.0, 20.0)).unwrap();
        assert!(pdf.page_data(other, KEY).is_none(), "none written");
    }
}
