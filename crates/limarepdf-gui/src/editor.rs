//! Content editing state and interaction: selecting, moving and resizing objects, inserting text, images
//! and shapes, and the inspector panel.

use crate::chosen::{Chosen, Left, Of};
use crate::dialogs;
use crate::fields::FormUi;
use crate::icon;
use crate::inspector::{facts, note, section, section_name};
use crate::page_text::{self, selection, PageText};
use crate::redact_codes::CodeList;
use crate::selection::{ObjKind, Selected, Selection, Toward, WordAt};
use crate::signing::{SignKit, SignPane, SignPick};
use crate::spin::Spin;
use crate::styled::{History, InLine, Restyle, Styled, Switch};
use crate::theme;
use crate::typing_fonts::Wanted;
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use limarepdf_core::frame;
use limarepdf_core::page_colours::PageColours;
use limarepdf_core::{
    words_text, Annot, AnnotKind, AttachIcon, Block, BoxSetting, DecoKind, Decorated, DocWords,
    FieldValue, FontChoice, FontRefusal, LineFont, Link, LinkId, LinkTarget, NewField, ObjectKind,
    PageObject, PageWord, ParagraphFormat, ParagraphSetting, PartFont, PathStyle, RedactLook,
    ReviewState, Shape, ShapeLook, SignPlace, StampColor, StampKind, StampPlace, TextEdit,
    TextPart, TextStyle, Unfollowed, CLOUD_RADIUS, MIN_SIGNATURE_BOX,
};
use paragraph::{para_id, ParaEdit, Then};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

mod arrange;
mod making;
mod paragraph;
mod redaction;
mod replace;
mod replace_all;
pub use arrange::{Align, Axis, Extent, Turn};
/// How a paragraph's text is aligned (NEW-15), as core reads and sets it; [`Align`] lines
/// objects up.
pub use limarepdf_core::Align as TextAlign;
pub use making::{with_look, NewLook};
pub use paragraph::{align_paragraphs, Aligned, Aligns, NotAligned};
pub use replace::NotReplaced;
pub use replace_all::{replace_all, AllJob, Pass, Prepared};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    /// The default: select words (visible or recognised) to copy, follow links, fill in
    /// forms. Never changes page content.
    Read,
    Select,
    Text,
    Image,
    Rect,
    Ellipse,
    /// Click each corner of a polygon, as Acrobat's Polygon tool (#243); a double-click,
    /// Enter or a click on the first corner finishes it.
    Polygon,
    /// A cloud: drag a box for a rectangular one, or click each corner as with the Polygon
    /// tool, as Acrobat's Cloud tool (#243).
    Cloud,
    Line,
    /// Click each point of a line of several sides, as Acrobat's Polyline tool (#243); a
    /// double-click or Enter finishes it.
    Polyline,
    /// Click to put a sticky note on the page, then type its comment.
    Note,
    /// Click on the page to attach a file there (#245), as Acrobat's Attach File: the file
    /// chooser opens, and the file's icon goes where clicked, selected. It goes back to the
    /// read tool, as the Note tool does.
    Attach,
    /// Drag a box, then type text straight onto the page.
    TextBox,
    /// A text box with a line to what it points at, as Acrobat's Callout tool (#243): click
    /// where the line points, then click or drag the box, then type.
    Callout,
    /// Draw freehand; strokes made in quick succession make one drawing.
    Pen,
    /// Click to put down a stamp, or drag a box to size it.
    Stamp,
    /// Drag boxes to mark areas for redaction; nothing is removed until applied.
    Redact,
    /// Fill and sign: put down your signature, initials, the date, your name, text or a
    /// tick, cross or dot.
    Sign,
    /// Choose where a digital signature goes: click an empty signature field or drag a
    /// box. The signing window opens next.
    DigitalSign,
    /// Links (ENH-17): each outlined; drag a box for a new one, click one to select it,
    /// then move or resize it, change it or remove it. Stays on until turned off.
    Link,
    /// Drag boxes over text to recognise it (#226), in a picture or a scan, even on a page
    /// with text of its own: each box read in the background, one step to undo. Stays on
    /// until Esc or another tool.
    OcrArea,
    /// Make form fields of a kind (#231): drag a box for one, or click for one of the usual
    /// size; a press on a field selects it, to move or resize it, as the Link tool does
    /// links. Stays on until Esc or another tool.
    Field(NewField),
}

impl Tool {
    /// The tools behind the toolbar's Comment button.
    pub const COMMENTING: [Tool; 12] = [
        Tool::Note,
        Tool::TextBox,
        Tool::Callout,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Polygon,
        Tool::Cloud,
        Tool::Line,
        Tool::Polyline,
        Tool::Pen,
        Tool::Stamp,
        Tool::Attach,
    ];

    /// The tools that add annotations: the commenting tools and redaction marks.
    pub const ANNOTATE: [Tool; 13] = [
        Tool::Note,
        Tool::TextBox,
        Tool::Callout,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Polygon,
        Tool::Cloud,
        Tool::Line,
        Tool::Polyline,
        Tool::Pen,
        Tool::Stamp,
        Tool::Attach,
        Tool::Redact,
    ];

    /// The tools that draw a shape through its corners, a click each: what they make is
    /// closed (a polygon or a cloud) or not (a polyline).
    pub const BY_CORNERS: [Tool; 3] = [Tool::Polygon, Tool::Cloud, Tool::Polyline];

    /// The tools that put one thing down and go back to the read tool, unless kept active
    /// (see [`Editor::keep`]). The pen stays in hand until Esc or another tool, as a
    /// drawing takes several strokes. The Note tool always goes back: kept active, every
    /// click put down a note, so none could be opened or deleted.
    pub const PLACING: [Tool; 13] = [
        Tool::Text,
        Tool::Image,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Polygon,
        Tool::Cloud,
        Tool::Line,
        Tool::Polyline,
        Tool::TextBox,
        Tool::Callout,
        Tool::Stamp,
        Tool::Redact,
        Tool::Sign,
    ];

    /// The tool's name in the settings file, for those in [`Tool::PLACING`].
    pub fn key(self) -> &'static str {
        match self {
            Tool::Text => "text",
            Tool::Image => "image",
            Tool::Rect => "rectangle",
            Tool::Ellipse => "ellipse",
            Tool::Polygon => "polygon",
            Tool::Cloud => "cloud",
            Tool::Line => "line",
            Tool::Polyline => "polyline",
            Tool::TextBox => "text_box",
            Tool::Callout => "callout",
            Tool::Stamp => "stamp",
            Tool::Redact => "redact",
            Tool::Sign => "fill_and_sign",
            Tool::Read
            | Tool::Select
            | Tool::Pen
            | Tool::Note
            | Tool::Attach
            | Tool::DigitalSign
            | Tool::Link
            | Tool::OcrArea
            | Tool::Field(_) => "",
        }
    }

    /// The placing tool named `key` in the settings file.
    pub fn from_key(key: &str) -> Option<Tool> {
        Tool::PLACING.into_iter().find(|t| t.key() == key)
    }

    /// The tools that add content, whose options the inspector shows while one is in use.
    pub fn has_options(self) -> bool {
        matches!(
            self,
            Tool::Text
                | Tool::Image
                | Tool::Rect
                | Tool::Ellipse
                | Tool::Polygon
                | Tool::Cloud
                | Tool::Line
                | Tool::Polyline
                | Tool::Note
                | Tool::Attach
                | Tool::TextBox
                | Tool::Callout
                | Tool::Pen
                | Tool::Stamp
                | Tool::Redact
                | Tool::OcrArea
                | Tool::Sign
                | Tool::DigitalSign
        )
    }
}

/// The stamp the stamp tool puts down.
#[derive(Clone, PartialEq, Debug)]
pub enum StampPick {
    Text(StampKind),
    /// Your own wording, already in capitals.
    Custom(String, StampColor),
    Picture(PathBuf),
}

/// A pen stroke strictly sooner than this (seconds) after the last one joins its drawing.
const INK_PAUSE: f64 = 1.5;

/// A pen stroke being drawn: its points in page points, and the drawing it joins.
struct PenStroke {
    page: usize,
    points: Vec<Pos2>,
    join: Option<(u32, u16)>,
}

/// A polygon, cloud or polyline being drawn with its tool, a click for each corner, as in
/// Acrobat (#243): the corners so far, in page points, on one page.
struct Corners {
    page: usize,
    points: Vec<Pos2>,
}

/// Where the selected polygon or polyline was right-clicked (#243), for its menu's Add
/// point and Delete point.
#[derive(Clone, Copy)]
struct PointMenu {
    page: usize,
    id: (u32, u16),
    at: PointAt,
}

/// That right-click, with the points of what was right-clicked as they now are, and whether
/// it is closed (a polygon's).
struct MenuPoint {
    menu: PointMenu,
    points: Vec<(f32, f32)>,
    closed: bool,
}

#[derive(Clone, Copy)]
enum PointAt {
    /// Its point `i`.
    Corner(usize),
    /// Its side from point `i` to the next, at this point on it (page points).
    Side(usize, Pos2),
}

/// The fewest points a polygon (a cloud too) keeps, else a polyline: Delete point stops
/// there, and its tool makes nothing with fewer.
fn fewest_points(closed: bool) -> usize {
    if closed {
        3
    } else {
        2
    }
}

/// Whether `p` is inside the polygon of points `pts` (even-odd).
fn in_polygon(p: Pos2, pts: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = pts.len().wrapping_sub(1);
    for (i, &(x, y)) in pts.iter().enumerate() {
        let (xj, yj) = pts[j];
        if (y > p.y) != (yj > p.y) && p.x < (xj - x) * (p.y - y) / (yj - y) + x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The sides of the points `pts`, the closing one too when `closed`: each from its first
/// point's index.
fn poly_sides(pts: &[(f32, f32)], closed: bool) -> impl Iterator<Item = (usize, Pos2, Pos2)> + '_ {
    let n = pts.len();
    let open = !(closed && n >= 3);
    let count = n.saturating_sub(usize::from(open));
    let at = move |i: usize| Pos2::new(pts[i % n].0, pts[i % n].1);
    (0..count).map(move |i| (i, at(i), at(i + 1)))
}

/// A kind of typing that isn't in the document yet (see [`Editor::pending`]), in the
/// order they are kept before a command ([`Editor::keep`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typed {
    /// New text on a page.
    Text,
    /// A note or text box.
    Writing,
    /// The selected object's changes, in the inspector or typed over its line.
    Object,
    /// A paragraph of page text being edited on the page.
    Paragraph,
    /// A form field.
    Field,
    /// The selected comment's changes in the inspector.
    Comment,
    /// A reply to a comment: every draft reply, one at a time (see [`Editor::draft`]).
    Reply,
    /// The look of words selected with the read tool, or of lines among several objects
    /// selected with the arrow, changed in the inspector.
    Words,
    /// The look of the shapes among several objects selected, changed in the inspector.
    Objects,
    /// The selected form field's properties changed in the inspector, as a form is made
    /// (#231).
    FieldProps,
}

impl Typed {
    pub const ALL: [Typed; 10] = [
        Typed::Text,
        Typed::Writing,
        Typed::Object,
        Typed::Paragraph,
        Typed::Field,
        Typed::Comment,
        Typed::Reply,
        Typed::Words,
        Typed::Objects,
        Typed::FieldProps,
    ];

    /// What Undo and Redo keep first: all but draft replies, which stay drafts, as Word and
    /// Google Docs keep them. Added first, Undo would take one back instead of the change
    /// before.
    pub const BUT_DRAFTS: [Typed; 9] = [
        Typed::Text,
        Typed::Writing,
        Typed::Object,
        Typed::Paragraph,
        Typed::Field,
        Typed::Comment,
        Typed::Words,
        Typed::Objects,
        Typed::FieldProps,
    ];
}

/// A reply typed to a comment and not yet added: kept with its comment until it is, as
/// Word and Google Docs keep a draft (batch 42's Q1).
#[derive(Clone, Debug)]
struct Draft {
    /// The comment's page, or `None` while the comment isn't in the document (Undo took it
    /// away; Redo brings both back).
    page: Option<usize>,
    text: String,
}

impl Draft {
    /// It can be added as a reply: there is something to add, and its comment to add it to.
    fn ready(&self) -> bool {
        self.page.is_some() && !self.text.trim().is_empty()
    }
}

/// What [`Editor::keep`] took from the editor to keep, to put back if keeping it fails.
pub struct Held(Kept);

enum Kept {
    Text(Box<PageText>),
    Writing(Writing),
    Object(Box<(Insp, Option<LineEdit>)>),
    Paragraph(Box<ParaEdit>),
    /// The value the field had before.
    Field(String),
    Comment,
    /// The draft and the comment it answers.
    Reply((u32, u16), Draft),
    Words(Box<Chosen>),
    Objects(Box<Group>),
    /// The form field whose properties were changed in the inspector, and those they were
    /// kept over.
    FieldProps(making::FieldKey, Box<limarepdf_core::FieldProperties>),
}

/// Typing put back after its change failed ([`Editor::settle_kept`]), as it was then, with
/// all its change is made with: new text, where it starts and how it is aligned; a note's or
/// text box's text, and a new text box's style; the selected object's line and look.
enum NotKept {
    Text(Styled, (f32, f32), TextAlign),
    Writing(String, Option<TextStyle>),
    Object((usize, usize), Styled, Look),
    /// A paragraph's page and the line it was opened from, its text, and its frame's edges
    /// and alignment (PB-132).
    Paragraph((usize, usize), Styled, ((f32, f32), TextAlign)),
}

impl NotKept {
    /// `held`'s, a new text box's style being `box_style`.
    fn of(held: &Held, box_style: TextStyle) -> Option<Self> {
        match &held.0 {
            Kept::Text(a) => Some(Self::Text(a.text.clone(), a.at, a.align)),
            Kept::Writing(w) => Some(Self::Writing(w.text.clone(), added_with(w, box_style))),
            Kept::Object(o) => Some(Self::Object(o.0.key, o.0.text.clone(), o.0.look())),
            Kept::Paragraph(p) => {
                let frame = (p.edges, p.align);
                Some(Self::Paragraph((p.page, p.line), p.text.clone(), frame))
            }
            _ => None,
        }
    }
}

/// The style a new text box is added with, the Text box tool's (`box_style`, taken when its
/// change is made); none for a note, or a text box on the page, whose typing changes only
/// its text.
fn added_with(w: &Writing, box_style: TextStyle) -> Option<TextStyle> {
    (w.id.is_none() && !w.note).then_some(box_style)
}

/// What had the keyboard on the page when F6 took it to another region of the window
/// (ENH-10), given it back when F6 comes back to the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Parked {
    /// New text, a line being edited, or a note or text box, still open: its text box.
    /// A click anywhere ends the wait, and the typing then goes on as after any click.
    Typing(egui::Id),
    /// A form field's text box, whose value was kept as it was left: the field's name
    /// and widget.
    Field(String, usize),
}

/// A note or text box being typed: a new one at `rect` (displayed-page points), or the
/// existing one `id`.
pub struct Writing {
    pub page: usize,
    pub id: Option<(u32, u16)>,
    pub note: bool,
    pub rect: [f32; 4],
    pub text: String,
    /// The text it had, for an existing one.
    original: String,
    /// A text box's text size in points.
    size: f32,
    /// A text box's border's width in points.
    border: f32,
    /// How a text box's lines are aligned (its `/Q`).
    align: TextAlign,
    /// Takes the keyboard on the next frame.
    fresh: bool,
    /// Takes the keyboard back once a change in the inspector, or an alignment, is
    /// finished.
    refocus: bool,
    /// A list or colour picker was open last frame: the click that closes it is not one
    /// outside a new note.
    picking: bool,
    /// The note about a character a text box can't write.
    refused: page_text::Refused,
    /// What an input method is composing in it, from and to ([`page_text::composition`]).
    composing: Option<(usize, usize)>,
    /// A new callout's point (#243): its line runs from there to the box.
    callout: Option<(f32, f32)>,
}

impl Writing {
    /// Take what an input method was still composing as committed, as when the box loses
    /// the keyboard: in a text box, set in Helvetica, what can't be written is left out
    /// ([`page_text::commit_left`]); a note's comment takes any character. Returns the
    /// first character left out.
    fn commit_composition(&mut self) -> Option<String> {
        let r = self.composing.take().filter(|_| !self.note)?;
        let helvetica = FontChoice::default();
        let (text, left) = page_text::commit_left(&self.text, r, false, helvetica);
        self.text = text;
        left
    }

    /// A new note (with its icon's box) or text box, empty.
    fn new(page: usize, note: bool, rect: [f32; 4], size: f32) -> Self {
        Self {
            page,
            id: None,
            note,
            rect,
            text: String::new(),
            original: String::new(),
            size,
            border: 0.0,
            align: TextAlign::Left,
            fresh: true,
            refocus: false,
            picking: false,
            refused: page_text::Refused::default(),
            composing: None,
            callout: None,
        }
    }

    /// Whether finishing it changes the document: a new one with some text, or changed
    /// text.
    fn changed(&self) -> bool {
        match self.id {
            Some(_) => self.text != self.original,
            None => !self.text.trim().is_empty(),
        }
    }
}

/// A note's icon on screen, in pixels, whatever the zoom, as other readers show notes.
pub(crate) const NOTE_PX: f32 = 24.0;

/// The box an annotation takes up on screen, in page points at `zoom` pixels per point:
/// a note's icon grows from its top left corner to [`NOTE_PX`].
fn shown_box(note: bool, b: [f32; 4], zoom: f32) -> [f32; 4] {
    if !note {
        return b;
    }
    let s = NOTE_PX / zoom.max(0.01);
    [b[0], b[1], b[2].max(b[0] + s), b[3].max(b[1] + s)]
}

/// Whether a double-click opens it for typing: a note or a text box that isn't locked, and
/// whose text was read ([`Annot::unread`]).
fn writable(a: &Annot) -> bool {
    !a.locked() && !a.unread && matches!(a.kind, AnnotKind::Note | AnnotKind::TextBox)
}

/// A line's change as core writes it ([`limarepdf_core::Pdf::edit_texts_decorated`]): the
/// line, by object, its edit, and its underlines and strike-throughs over its new text.
pub type LineChange = (usize, TextEdit, Vec<Decorated>);

/// A recognised line's words marked uncertain (#353): each one's first and last character,
/// the last not included.
pub type Marks = Vec<(usize, usize)>;

/// A click on a scan's print that started editing there (#347): its page, its point (page
/// points), and whether it was a double-click, which selects the word there once the line
/// opens; else the caret goes where it was. `area`: the box of the picture clicked (page
/// points), on a page with text of its own, whose text is made editable (#369); `None`, the
/// page's, a scan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScanClick {
    pub page: usize,
    pub at: Pos2,
    pub word: bool,
    pub area: Option<[f32; 4]>,
}

/// The note by the pointer after a drag over a picture whose text isn't recognised, which
/// selects none of it (#369): its page, the picture's box (page points), where the drag ended
/// (page points), and whether it was put this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PictureNote {
    page: usize,
    bbox: [f32; 4],
    at: Pos2,
    fresh: bool,
}

/// The picture being cropped (#239), as Word crops one: object `id` of page `page`, drawn
/// whole with what its crop leaves out dimmed, and the drag on it.
struct PictureCrop {
    page: usize,
    id: usize,
    drag: Option<CropDrag>,
}

/// A drag cropping a picture by handle `handle` of its crop ([`handle_pos`]'s numbering),
/// or moving it under its crop (`None`), from `start`: the whole picture's own box and the
/// part that shows, as it began (`from`) and as the pointer has them now (`now`), each turned
/// `turn` degrees about its middle (displayed-page points, y down).
#[derive(Clone, Copy)]
struct CropDrag {
    handle: Option<usize>,
    start: Pos2,
    turn: f32,
    from: ([f32; 4], [f32; 4]),
    now: ([f32; 4], [f32; 4]),
}

/// The least a crop leaves of a picture, across and down, in points: as the page crop's.
const MIN_PART: f32 = 4.0;

/// The whole picture `whole` and the part that shows `part` (each turned `turn` about its
/// middle) put in the whole one's own space unturned, about its middle: the whole one is as
/// it was, the part where it is on it.
fn crop_unturned(whole: [f32; 4], part: [f32; 4], turn: f32) -> [f32; 4] {
    let (m, (w, h)) = (frame::middle(part), size_of(part));
    let (x, y) = frame::turned(m, frame::middle(whole), -turn);
    [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]
}

/// Box `b`, in the unturned space of a whole picture whose own box, turned `turn` about its
/// middle, was `was`, put back on the page: turned `turn` about its own middle.
fn crop_turned(b: [f32; 4], was: [f32; 4], turn: f32) -> [f32; 4] {
    let (m, (w, h)) = (frame::middle(b), size_of(b));
    let (x, y) = frame::turned(m, frame::middle(was), turn);
    [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]
}

fn size_of(b: [f32; 4]) -> (f32, f32) {
    (b[2] - b[0], b[3] - b[1])
}

/// A crop dragged `d` (page points) from `from` (whole, part), turned `turn`: by handle
/// `handle` its sides go along with the pointer, inside the whole picture and leaving
/// [`MIN_PART`] of it; with none the whole picture moves under the part, which stays inside
/// it (Word). Both on the page, as [`Pdf::crop_picture`](limarepdf_core::Pdf::crop_picture)
/// takes them.
fn crop_dragged(
    from: ([f32; 4], [f32; 4]),
    turn: f32,
    handle: Option<usize>,
    d: (f32, f32),
) -> ([f32; 4], [f32; 4]) {
    let (whole, part) = from;
    let (dx, dy) = frame::turned(d, (0.0, 0.0), -turn);
    let mut p = crop_unturned(whole, part, turn);
    let w = whole;
    let Some(h) = handle else {
        // The part stays inside: the whole one's sides go no further than its own.
        let dx = dx.clamp(p[2] - w[2], p[0] - w[0]);
        let dy = dy.clamp(p[3] - w[3], p[1] - w[1]);
        let moved = shifted(w, dx, dy);
        return (crop_turned(moved, whole, turn), crop_turned(p, whole, turn));
    };
    if matches!(h, 0 | 6 | 7) {
        p[0] = (p[0] + dx).min(p[2] - MIN_PART).max(w[0]);
    }
    if matches!(h, 2..=4) {
        p[2] = (p[2] + dx).max(p[0] + MIN_PART).min(w[2]);
    }
    if matches!(h, 0..=2) {
        p[1] = (p[1] + dy).min(p[3] - MIN_PART).max(w[1]);
    }
    if matches!(h, 4..=6) {
        p[3] = (p[3] + dy).max(p[1] + MIN_PART).min(w[3]);
    }
    (whole, crop_turned(p, whole, turn))
}

/// An annotation and a box of it (displayed-page points), as several selected move (#246).
pub type AnnotBox = ((u32, u16), [f32; 4]);

/// Several comments' colour and opacity as the inspector changes them (#246's Q4 B): for
/// which, the colour while each has one of its own, and the opacity.
struct AnnotsLook {
    ids: Vec<(u32, u16)>,
    colour: Option<[f32; 3]>,
    opacity: f32,
}

/// A change requested by the interface, applied by the tab after the frame is drawn.
pub enum Action {
    /// Objects of a page moved or resized: each to the box given.
    SetBox(usize, Vec<(usize, [f32; 4])>),
    /// Objects of a page turned, or resized along their own sides: each to the own box and
    /// turn given ([`limarepdf_core::Pdf::set_object_frames`], #238).
    SetFrames(usize, Vec<(usize, [f32; 4], f32)>),
    /// Objects of a page flipped, each about its own middle
    /// ([`limarepdf_core::Pdf::flip_objects`], #239).
    Flip(usize, Vec<usize>, limarepdf_core::Flip),
    /// A picture of a page cropped: the whole picture's own box and the part that shows
    /// ([`limarepdf_core::Pdf::crop_picture`], #239).
    CropPicture(usize, usize, [f32; 4], [f32; 4]),
    /// Objects of a page deleted.
    Delete(usize, Vec<usize>),
    /// Objects of a page put in front of the others or behind them
    /// ([`limarepdf_core::Pdf::restack`]).
    Restack(usize, Vec<usize>, limarepdf_core::Order),
    AddShape(usize, Shape, [f32; 4]),
    /// New text, its lines separated by `\n`, from the first line's baseline at the point
    /// given, in the styles it was typed in, its lines aligned among themselves as given
    /// ([`limarepdf_core::Pdf::add_text_lines`]).
    AddText(usize, (f32, f32), Box<Styled>, TextAlign),
    AddImage(usize, [f32; 4]),
    ReplaceImage(usize, usize, Vec<u8>),
    /// A line's change, with its underlines and strike-throughs over its new text; true when
    /// only its words changed, not their styles, so it can join a recent change of the same
    /// line.
    EditText(usize, usize, TextEdit, Vec<Decorated>, bool),
    /// A paragraph of a page edited to these parts, with its underlines and strike-throughs
    /// over them, as its setting sets them between its frame's left and right edges, aligned,
    /// indented and spaced as given ([`limarepdf_core::Pdf::edit_paragraph_decorated`]).
    EditParagraph(
        usize,
        Arc<ParagraphSetting>,
        Vec<TextPart>,
        Vec<Decorated>,
        ((f32, f32), TextAlign, ParagraphFormat),
    ),
    /// Each page's paragraphs, as its blocks were read, aligned as given
    /// ([`align_paragraphs`]), and what was left as it was before. The words or lines
    /// selected stay selected.
    AlignParagraphs(Vec<(usize, Vec<Block>)>, TextAlign, NotAligned),
    /// Words selected with the read tool restyled: each page's changed lines, and the lines
    /// with selected words left as they were. The words stay selected.
    Restyle(Vec<(usize, Vec<LineChange>)>, Left),
    /// Shapes of a page restyled.
    PathStyle(usize, Vec<(usize, PathStyle)>),
    /// Set the named form field, drawn on these pages.
    SetField(Vec<usize>, String, FieldValue),
    /// A push button's widget pressed: do what it does (#401).
    PressButton((u32, u16)),
    /// Change an annotation on a page: its colour, opacity and comment.
    SetAnnot(usize, (u32, u16), AnnotEdit),
    /// Replace an annotation's comment, or a text box's text.
    AnnotText(usize, (u32, u16), String),
    /// Give an annotation a new box (displayed-page points).
    MoveAnnot(usize, (u32, u16), [f32; 4]),
    /// Give annotations of a page new boxes (displayed-page points), in one step: several
    /// selected moved together (#246).
    MoveAnnots(usize, Vec<AnnotBox>),
    /// Give annotations of a page a colour and an opacity (`None` keeps each one's), their
    /// comments kept, in one step: several selected changed together (#246's Q4 B).
    SetAnnotLooks(usize, Vec<(u32, u16)>, Option<[f32; 3]>, Option<f32>),
    /// Redaction marks on a page given one look once applied (#253).
    SetRedactLooks(usize, Vec<(u32, u16)>, RedactLook),
    /// Move a line's ends (x1, y1, x2, y2 in displayed-page points).
    LineEnds(usize, (u32, u16), [f32; 4]),
    /// Turn an annotation by this many degrees, clockwise as shown (#247).
    RotateAnnot(usize, (u32, u16), f32),
    /// Give a turned rectangle or ellipse this own box, turned this far (displayed-page
    /// points): resized along its own sides (#247).
    ShapeFrame(usize, (u32, u16), [f32; 4], f32),
    /// A new callout (#243): its point, its box and its text (displayed-page points).
    AddCallout(usize, (f32, f32), [f32; 4], String),
    /// Move or resize a callout's box alone, its point and knee staying (displayed-page
    /// points).
    CalloutBox(usize, (u32, u16), [f32; 4]),
    /// Move a callout's point and knee (displayed-page points), its box staying.
    CalloutPoints(usize, (u32, u16), (f32, f32), Option<(f32, f32)>),
    /// Give a polygon or polyline these points (displayed-page points): one moved, added or
    /// deleted (#243).
    SetVertices(usize, (u32, u16), Vec<(f32, f32)>),
    /// Delete annotations of a page with their replies, in one step: one, or several
    /// selected (#246).
    DeleteAnnots(usize, Vec<(u32, u16)>),
    /// A new note centred on a point, with its comment.
    AddNote(usize, (f32, f32), String),
    /// A new text box and its text.
    AddTextBox(usize, [f32; 4], String),
    /// A rectangle, ellipse or line as an annotation, styled as the tool is.
    AddShapeAnnot(usize, Shape, [f32; 4]),
    /// A polygon, cloud or polyline (as the tool, one of [`Tool::BY_CORNERS`]) through its
    /// corners (page points), styled as the tool is.
    AddPolygon(usize, Vec<(f32, f32)>, Tool),
    /// A new drawing with one pen stroke (page points).
    AddInk(usize, Vec<(f32, f32)>),
    /// Another stroke for a drawing.
    AddInkStroke(usize, (u32, u16), Vec<(f32, f32)>),
    /// The stamp tool's stamp.
    AddStamp(usize, StampPlace),
    /// Mark an area (displayed-page points) for redaction.
    AddRedactMark(usize, [f32; 4]),
    /// Recognise the text in an area (displayed-page points), a box dragged with the area
    /// tool or a picture's (#226), `true` for a picture's: the app reads it in the
    /// background.
    RecogniseArea(usize, [f32; 4], bool),
    /// Make a scan's page text editable, editing having started on its print (#347), or a
    /// picture's, editing having started on it (#369): the app does it in the background,
    /// then opens the line clicked ([`Editor::open_scan_line`]).
    MakeEditable(ScanClick),
    /// Make the text in an area (displayed-page points) editable, a selected picture's
    /// (#369): the app does it in the background, reading the area first when it has no
    /// recognised text.
    MakeAreaEditable(usize, [f32; 4]),
    /// Take uncertain words of a recognised line as read: its page, the line, and each
    /// word's characters ([`limarepdf_core::Pdf::accept_uncertain`]). A change to the line
    /// queued right after it, typed as the word was checked, joins its undo step.
    AcceptUncertain(usize, usize, Marks),
    /// A box dragged with the Link tool (displayed-page points): a link there, once the
    /// Insert link window says where it goes (ENH-17).
    NewLink(usize, [f32; 4]),
    /// Give a link a new box (displayed-page points).
    MoveLink(usize, LinkId, [f32; 4]),
    /// Point a link somewhere else, or give it another look, from the inspector.
    SetLink(usize, LinkId, LinkTarget, bool),
    /// Open the Edit link window for a link: a double-click on it, or Enter, with the Link
    /// tool.
    EditLink(usize, LinkId),
    RemoveLink(usize, LinkId),
    /// A form field of a kind made in a box (displayed-page points) with its tool (#231); a
    /// radio button joining the group named, if one is.
    NewField(usize, NewField, [f32; 4], Option<String>),
    /// Give form fields' widgets on a page new boxes (displayed-page points), in one step.
    MoveFields(usize, Vec<making::FieldBox>),
    /// Delete form fields' widgets on a page, in one step.
    DeleteFields(usize, Vec<(u32, u16)>),
    /// Lock form fields on a page, or unlock them, in one step: those already so are left.
    LockFields(usize, Vec<(u32, u16)>, bool),
    /// Paste form fields copied on a page, moved by so many points right and down, in one
    /// step, selected (#402).
    PasteFields(usize, Arc<limarepdf_core::CopiedFields>, (f32, f32)),
    /// Paste objects copied on a page, moved by so many points right and down (and in as
    /// little as keeps them on it), in one step, selected (#240).
    PasteObjects(usize, Arc<limarepdf_core::CopiedObjects>, (f32, f32)),
    /// Copy the form fields on a page to other pages, as the same field (`true`) or
    /// separate ones, in one step (#402).
    CopyFieldsToPages(usize, Vec<(u32, u16)>, Vec<usize>, bool),
    /// Make a form field's copy on a page a field of its own (#402).
    SeparateField(usize, (u32, u16)),
    /// Give the form fields on a page what several selected were given together in the
    /// inspector, in one step (#402).
    SetFieldsShared(usize, Vec<(u32, u16)>, Box<making::Shared>),
    /// Give a form field the properties typed and chosen in the inspector.
    SetFieldProps(usize, (u32, u16), Box<limarepdf_core::FieldProperties>),
    /// The Sign tool's picked item.
    AddSign(usize, StampPlace),
    /// Sign in an empty signature field: its page and box. Switches to the Sign tool.
    SignHere(usize, [f32; 4]),
    /// A signed signature field was clicked: show its digital signature's details (the
    /// field's full name).
    SignatureDetails(String),
    /// Answer an annotation.
    Reply(usize, (u32, u16), String),
    /// Set the review status of comments of a page, or tick them or take the tick off, under
    /// the comment name (#244), in one step (several selected, #246): those already so are
    /// left, and nothing changes when all are.
    SetStatus(usize, Vec<(u32, u16)>, ReviewState),
    SetTicked(usize, Vec<(u32, u16)>, bool),
    /// Choose a file and attach it to a page, its icon centred there (#245).
    AttachFile(usize, (f32, f32)),
    /// Open, or save, a file attachment's file: its comment selected, then the command.
    OpenAttached(usize, (u32, u16)),
    SaveAttached(usize, (u32, u16)),
}

/// An annotation's properties as the inspector edits them.
#[derive(Clone, PartialEq)]
pub struct AnnotEdit {
    pub color: Option<[f32; 3]>,
    pub opacity: f32,
    pub contents: String,
    /// A text box's text size, colour, fill, border and alignment.
    pub text: Option<TextStyle>,
    /// A shape's, line's or drawing's fill, width and arrowhead.
    pub shape: Option<ShapeLook>,
    /// A file attachment's icon (#245).
    pub icon: Option<AttachIcon>,
    /// Whether a callout has an arrowhead at its point (#243).
    pub arrow: Option<bool>,
    /// A redaction mark's look once applied (#253).
    pub redaction: Option<RedactLook>,
}

impl AnnotEdit {
    /// The annotation's properties as they are.
    fn of(a: &Annot) -> Self {
        Self {
            color: a.color,
            opacity: a.opacity,
            contents: a.contents.clone(),
            text: a.text_style,
            shape: a.shape,
            icon: (a.kind == AnnotKind::Attachment).then(|| AttachIcon::of(&a.name)),
            arrow: a.callout.as_ref().map(|c| c.arrow),
            redaction: a.redaction.clone(),
        }
    }

    /// Whether it changes nothing in `was`, colours compared as [`same_color`] does.
    fn same_as(&self, was: &AnnotEdit) -> bool {
        let col = |a: Option<[f32; 3]>, b: Option<[f32; 3]>| match (a, b) {
            (Some(a), Some(b)) => same_color(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let text = match (self.text, was.text) {
            (Some(a), Some(b)) => {
                same_color(a.color, b.color)
                    && col(a.fill, b.fill)
                    && (a.size, a.border, a.align) == (b.size, b.border, b.align)
            }
            (a, b) => a.is_none() && b.is_none(),
        };
        let shape = match (self.shape, was.shape) {
            (Some(a), Some(b)) => {
                let look = |s: ShapeLook| (s.width, s.arrow, s.cloudy);
                col(a.fill, b.fill) && look(a) == look(b)
            }
            (a, b) => a.is_none() && b.is_none(),
        };
        let redaction = match (&self.redaction, &was.redaction) {
            (Some(a), Some(b)) => same_look(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        col(self.color, was.color)
            && self.opacity == was.opacity
            && self.contents == was.contents
            && text
            && shape
            && self.icon == was.icon
            && self.arrow == was.arrow
            && redaction
    }
}

/// Whether redaction looks `a` and `b` are the same, colours compared as [`same_color`]
/// does, as a look read back from the file has its colours rounded.
fn same_look(a: &RedactLook, b: &RedactLook) -> bool {
    let fill = match (a.fill, b.fill) {
        (Some(x), Some(y)) => same_color(x, y),
        (x, y) => x.is_none() && y.is_none(),
    };
    let size = a.fit || (a.size - b.size).abs() < 0.01;
    let rest = |l: &RedactLook| (l.text.clone(), l.font, l.fit, l.align, l.repeat);
    fill && size && same_color(a.color, b.color) && rest(a) == rest(b)
}

/// Whether the annotation can be moved: not locked, and not text markup, which stays on
/// its text, its areas read or not ([`Annot::unread`]). A redaction mark moves, all its
/// areas together (PF-37).
pub fn movable(a: &Annot) -> bool {
    let markup = matches!(
        a.kind,
        AnnotKind::Highlight | AnnotKind::Underline | AnnotKind::StrikeOut | AnnotKind::Squiggly
    );
    !a.locked() && ((a.quads.is_empty() && !(a.unread && markup)) || a.kind == AnnotKind::Redact)
}

/// Said when several comments selected move and marks on text among them stay (#246).
const STAY_ON_TEXT: &str = "Highlights and other marks on text stay on their text";

/// Whether it can also be resized by its box: a note's icon keeps its size, a line has
/// handles on its ends instead, and a redaction mark's areas over several lines follow
/// their text, as an unread one's may.
pub fn resizable(a: &Annot) -> bool {
    let mark = a.kind == AnnotKind::Redact && (a.quads.len() > 1 || a.unread);
    movable(a) && !matches!(a.kind, AnnotKind::Note | AnnotKind::Line) && !mark
}

/// Whether it has a turn handle when selected: a drawing, or a polygon or polyline with
/// points (#243), above its box; a rectangle, ellipse or text box (a callout too), above its
/// own box's top, turned with it (#247).
fn turns_by_handle(a: &Annot) -> bool {
    match a.kind {
        AnnotKind::Ink => true,
        AnnotKind::Polygon | AnnotKind::PolyLine => !a.paths.is_empty(),
        _ => turns_on_own_box(a),
    }
}

/// Whether it turns about its own box, as an object does (#238, #247): a rectangle, ellipse
/// or text box, whose outline and handles are on its own sides when it is tilted.
fn turns_on_own_box(a: &Annot) -> bool {
    matches!(
        a.kind,
        AnnotKind::Square | AnnotKind::Circle | AnnotKind::TextBox
    )
}

/// Annotation `a` as it is shown for its turn handle and outline ([`Shown`]), when it turns
/// on its own box.
fn own_turn(a: &Annot) -> Option<Shown> {
    turns_on_own_box(a).then_some(Shown {
        id: 0,
        bbox: a.bbox,
        frame: a.frame,
        turn: a.turn,
    })
}

/// The box annotation `a`'s outline and handles are on, and how far that is turned: a
/// callout's box without its line (#243); a tilted rectangle's or ellipse's own box (#247);
/// else its box.
fn annot_sides(a: &Annot) -> ([f32; 4], f32) {
    if a.callout.is_some() {
        return (frame::bounds(a.frame, a.turn), 0.0);
    }
    match own_turn(a) {
        Some(s) => s.sides(),
        None => (a.bbox, 0.0),
    }
}

/// How a press at `p` (page points) on annotation `a` moves it: a callout's box alone from
/// inside its box, the whole callout from its line (#243's Q4); anything else whole.
fn move_mode(a: &Annot, p: Pos2) -> Mode {
    let (b, _) = annot_sides(a);
    match a.callout.is_some() && frame::contains(b, 0.0, (p.x, p.y), 0.0) {
        true => Mode::Box,
        false => Mode::Move,
    }
}

/// Whether `p` (page points) is in a redaction mark's box, which its outline shows when it
/// is selected: a press there moves it, between the lines it marks too.
fn in_mark_box(a: &Annot, p: Pos2) -> bool {
    let b = a.bbox;
    a.kind == AnnotKind::Redact && p.x >= b[0] && p.x <= b[2] && p.y >= b[1] && p.y <= b[3]
}

#[derive(Clone, Copy)]
enum Mode {
    Move,
    /// A callout's box alone (#243's Q4): its point and knee stay, its line's end following
    /// the box. `Drag::orig` and `cur` are its box.
    Box,
    Handle(usize),
    /// One end of a line (0 is its start); `Drag::orig` and `cur` hold both ends.
    End(usize),
    /// Point `i` of a polygon or polyline (#243), or a callout's point (0) or knee (1):
    /// `Drag::orig` holds where it was and the point Shift keeps its side at 45° from, `cur`
    /// where it goes and that point.
    Point(usize),
    /// Turning a drawing about the middle of its box (`orig`), or an object about the
    /// middle of its own box (`orig`, its turn `Drag::turn`); `cur[0]` holds the angle
    /// swept, in degrees, clockwise.
    Rotate,
}

/// How far above a drawing's box, or an object's own box, its rotate handle sits, in pixels.
const ROTATE_GAP: f32 = 22.0;

/// A circular arrow in place of the pointer, over the rotate handle and while turning:
/// the system cursors have no rotate shape. Dark on a light disc, so it shows on any page.
fn rotate_cursor(ctx: &egui::Context) {
    let Some(at) = ctx.pointer_latest_pos() else {
        return;
    };
    ctx.set_cursor_icon(CursorIcon::None);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("rotate-cursor"),
    ));
    painter.circle(
        at,
        10.0,
        Color32::WHITE.gamma_multiply(0.9),
        Stroke::new(1.0, Color32::from_gray(60)),
    );
    painter.text(
        at,
        egui::Align2::CENTER_CENTER,
        icon::ARROW_CLOCKWISE,
        egui::FontId::new(15.0, theme::icons()),
        Color32::from_gray(20),
    );
}

struct Drag {
    page: usize,
    id: usize,
    /// Moving an annotation, not object `id`.
    annot: Option<(u32, u16)>,
    /// Moving or resizing form fields' widgets (#231, #402), not object `id`: each with its
    /// box as it was. A move takes them all, `orig` and `cur` the box round them; a resize
    /// one, the field framed with handles.
    fields: Vec<making::FieldBox>,
    /// Moving several annotations together (#246), not object `id`: each that can move, with
    /// its box as it was; `orig` and `cur` the box round them.
    annots: Vec<AnnotBox>,
    mode: Mode,
    start: Pos2,
    orig: [f32; 4],
    cur: [f32; 4],
    /// Objects moved together (`Mode::Move`), with their boxes as they were: `orig` and
    /// `cur` are the box round them all.
    group: Vec<(usize, [f32; 4])>,
    /// What a move or resize of objects snaps to, and the lines it meets now (NEW-08).
    snapping: Snapping,
    /// The object's turn when `orig` and `cur` are its own box (#238): while it is turned,
    /// and while a tilted one is resized along its sides. 0 for anything else.
    turn: f32,
}

impl Drag {
    /// Annotation `id`'s box where a move of several takes it (#246), if it is one of them.
    fn carried(&self, id: (u32, u16)) -> Option<[f32; 4]> {
        let (_, b) = self.annots.iter().find(|m| m.0 == id)?;
        let (dx, dy) = (self.cur[0] - self.orig[0], self.cur[1] - self.orig[1]);
        Some(shifted(*b, dx, dy))
    }
}

/// The lines a move or resize of objects snaps to, read when it first follows the pointer,
/// and the guides of those it meets now.
#[derive(Default)]
struct Snapping {
    lines: Option<arrange::Snaps>,
    guides: Vec<arrange::Guide>,
}

/// The colour of the guides a move or resize snapped to: seen on paper of any colour, and
/// apart from the selection's outlines.
const GUIDE: Color32 = Color32::from_rgb(224, 40, 130);

struct Draw {
    page: usize,
    start: Pos2,
    cur: Pos2,
}

/// A link being moved, or resized by one of its handles, with the Link tool.
struct LinkDrag {
    page: usize,
    id: LinkId,
    /// Its box as the drag began, and as it is now (displayed-page points).
    from: [f32; 4],
    cur: [f32; 4],
    start: Pos2,
    /// The handle dragged ([`handle_pos`]'s numbering); `None` moves it.
    handle: Option<usize>,
}

/// The selected link as the inspector shows it: which link, where it went and whether it was
/// underlined when the form was made from it, and its form as typed.
struct LinkInsp {
    key: (usize, LinkId, LinkTarget, bool),
    form: crate::dialogs::LinkForm,
}

/// A link's tooltip: where it goes, or what it would do.
pub fn link_tip(t: &LinkTarget) -> String {
    match t {
        LinkTarget::Page(n) => format!("Go to page {}", n + 1),
        LinkTarget::Uri(u) => limarepdf_core::display_line(u, 300),
        LinkTarget::Unfollowed(u) => unfollowed(u),
    }
}

/// Whether point `p` is over one of link `l`'s areas.
fn on_link(l: &Link, p: Pos2) -> bool {
    (l.areas.iter()).any(|b| (b[0]..=b[2]).contains(&p.x) && (b[1]..=b[3]).contains(&p.y))
}

struct Marquee {
    page: usize,
    start: Pos2,
    cur: Pos2,
    /// Shift was held: what it selects is added to the objects selected.
    add: bool,
}

impl Marquee {
    /// The rectangle (page points).
    fn rect(&self) -> [f32; 4] {
        let (a, b) = (self.start, self.cur);
        [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)]
    }
}

/// Whether box `b` is wholly inside box `r`.
fn inside(b: [f32; 4], r: [f32; 4]) -> bool {
    b[0] >= r[0] && b[1] >= r[1] && b[2] <= r[2] && b[3] <= r[3]
}

/// What a link LimarePDF doesn't follow does, for its tooltip.
pub fn unfollowed(u: &Unfollowed) -> String {
    let named = |what: &str, name: &str| match limarepdf_core::display_line(name, 80) {
        n if n.is_empty() => what.to_string(),
        n => format!("{what}: {n}"),
    };
    match u {
        Unfollowed::File(f) => format!(
            "{}. LimarePDF doesn't open other files from links.",
            named("Opens another file", f)
        ),
        Unfollowed::Program(p) => format!(
            "{}. LimarePDF doesn't run them.",
            named("Runs a program or opens a file", p)
        ),
        Unfollowed::Script => "Runs a script. LimarePDF doesn't run scripts.".into(),
        Unfollowed::Address(a) => format!(
            "{}\nLimarePDF opens web and email links only.",
            limarepdf_core::display_line(a, 300)
        ),
        Unfollowed::Action(a) => format!(
            "{}. LimarePDF doesn't do this from a link.",
            named("Does something else", a)
        ),
        Unfollowed::Nowhere => "Goes nowhere in this document.".into(),
    }
}

/// Box `b` moved by `(dx, dy)`.
fn shifted(b: [f32; 4], dx: f32, dy: f32) -> [f32; 4] {
    [b[0] + dx, b[1] + dy, b[2] + dx, b[3] + dy]
}

/// Working copy of the selected object's properties shown in the inspector.
struct Insp {
    key: (usize, usize),
    /// A line's text, a style for each character.
    text: Styled,
    fill_on: bool,
    fill: [f32; 3],
    stroke_on: bool,
    stroke: [f32; 3],
    width: f32,
    /// Where it is and its size as if it weren't turned, as Word and PowerPoint show them:
    /// its own box (#238).
    geom: [f32; 4],
    /// How far it is turned, in degrees clockwise: its Rotation.
    turn: f32,
    /// The line as it is in the document.
    orig: Styled,
    /// Undo and redo inside the line, until the change is kept.
    history: History,
    /// A line's fonts, which say what its words can be written in
    /// ([`limarepdf_core::Pdf::line_fonts`]): read by the page it is on, once.
    fonts: Option<Vec<LineFont>>,
}

impl Insp {
    /// The properties of object `o`, at `key`, as they are.
    fn of(key: (usize, usize), o: &PageObject) -> Self {
        let text = if o.kind == ObjectKind::Text {
            Styled::of(o, font_of)
        } else {
            Styled::default()
        };
        Insp {
            key,
            orig: text.clone(),
            history: History::new(&text),
            text,
            fill_on: o.has_fill,
            fill: o.fill.unwrap_or([0.8, 0.8, 0.8]),
            stroke_on: o.has_stroke,
            stroke: o.stroke.unwrap_or([0.0; 3]),
            width: o.line_width.unwrap_or(1.0),
            geom: o.frame,
            turn: o.turn,
            fonts: None,
        }
    }

    /// Its shape's look, as changed.
    fn look(&self) -> Look {
        Look {
            fill_on: self.fill_on,
            fill: self.fill,
            stroke_on: self.stroke_on,
            stroke: self.stroke,
            width: self.width,
        }
    }
}

/// A shape's look, as the inspector shows and changes it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    fill_on: bool,
    fill: [f32; 3],
    stroke_on: bool,
    stroke: [f32; 3],
    width: f32,
}

impl Look {
    fn of(o: &PageObject) -> Self {
        Look {
            fill_on: o.has_fill,
            fill: o.fill.unwrap_or([0.8, 0.8, 0.8]),
            stroke_on: o.has_stroke,
            stroke: o.stroke.unwrap_or([0.0; 3]),
            width: o.line_width.unwrap_or(1.0),
        }
    }

    /// Whether it looks as `was` does, colours compared as [`same_color`] does.
    fn same_as(&self, was: &Look) -> bool {
        (self.fill_on, self.stroke_on) == (was.fill_on, was.stroke_on)
            && same_color(self.fill, was.fill)
            && same_color(self.stroke, was.stroke)
            && (self.width - was.width).abs() < 0.005
    }

    fn style(&self) -> PathStyle {
        PathStyle {
            fill: self.fill_on.then_some(self.fill),
            stroke: self.stroke_on.then_some(self.stroke),
            line_width: self.width,
        }
    }
}

/// Working copy of several selected objects' properties shown in the inspector: the look
/// of the shapes among them, changed together.
struct Group {
    page: usize,
    /// The objects, as selected.
    ids: Vec<usize>,
    /// Each shape among them: its index, its look in the document and as changed.
    shapes: Vec<(usize, Look, Look)>,
    /// Where the box round them all starts (page points), as the inspector moves it.
    at: [f32; 2],
}

impl Group {
    /// Objects `ids` of a page whose objects are `objs`, as they are.
    fn of(page: usize, ids: Vec<usize>, objs: &[PageObject]) -> Self {
        let held: Vec<(usize, &PageObject)> = ids
            .iter()
            .filter_map(|&id| Some((id, objs.get(id)?)))
            .collect();
        let shapes = (held.iter())
            .filter(|(_, o)| o.kind == ObjectKind::Path)
            .map(|&(id, o)| (id, Look::of(o), Look::of(o)))
            .collect();
        let b = held.iter().map(|(_, o)| o.bbox).reduce(union);
        let at = b.map_or([0.0; 2], |b| [b[0], b[1]]);
        Group {
            page,
            ids,
            shapes,
            at,
        }
    }

    /// The shapes' changes not yet in the document, as the change that makes them.
    fn change(&self) -> Option<Action> {
        let styles: Vec<(usize, PathStyle)> = (self.shapes.iter())
            .filter(|(_, was, now)| !now.same_as(was))
            .map(|(id, _, now)| (*id, now.style()))
            .collect();
        (!styles.is_empty()).then_some(Action::PathStyle(self.page, styles))
    }

    /// Change every shape's look with `f`.
    fn set(&mut self, f: impl Fn(&mut Look)) {
        self.shapes.iter_mut().for_each(|(.., now)| f(now));
    }

    /// The value `f` gives every shape, when they all have the same one.
    fn all<T: PartialEq>(&self, f: impl Fn(&Look) -> T) -> Option<T> {
        let mut values = self.shapes.iter().map(|(.., now)| f(now));
        let first = values.next()?;
        values.all(|v| v == first).then_some(first)
    }

    /// The colours `f` gives the shapes, each once, in the order of the shapes.
    fn colors(&self, f: impl Fn(&Look) -> [f32; 3]) -> Vec<[f32; 3]> {
        let mut out: Vec<[f32; 3]> = Vec::new();
        for (.., now) in &self.shapes {
            let c = f(now);
            if !out.iter().any(|o| same_color(*o, c)) {
                out.push(c);
            }
        }
        out
    }
}

/// The font sizes offered in the size list, as word processors offer them.
const SIZES: [f32; 16] = [
    6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 36.0, 48.0, 72.0,
];

/// A size as the size box shows it: the exact value, as short as it can be written and still
/// read back the same, so an unusual size such as 10.126 isn't shown rounded.
fn size_text(v: f32) -> String {
    format!("{v}")
}

/// The font size: a box showing the exact size, which can be typed in (Enter or leaving it
/// keeps it), and a list of the usual sizes beside it. Returns true when a size was chosen.
/// Going into the box and out again without typing changes nothing; text that isn't a
/// number leaves the size as it was, a note under the box saying so.
fn size_ui(ui: &mut egui::Ui, size: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    let chosen = size_box(ui, Some(*size), range);
    ui.label("pt");
    if let Some(v) = chosen {
        *size = v;
    }
    chosen.is_some()
}

/// The font size as [`size_ui`] shows it, for `size`, or empty for text in several sizes,
/// where any size chosen counts. Returns the size chosen.
fn size_box(
    ui: &mut egui::Ui,
    size: Option<f32>,
    range: std::ops::RangeInclusive<f32>,
) -> Option<f32> {
    let id = ui.scope_id().with("size-box");
    // What was typed, kept only once something has been.
    let typed = ui.data(|d| d.get_temp::<String>(id));
    let mut text = typed
        .clone()
        .unwrap_or_else(|| size.map(size_text).unwrap_or_default());
    let r = ui
        .add(
            egui::TextEdit::singleline(&mut text)
                .id(id)
                .desired_width(44.0),
        )
        .on_hover_text("Font size");
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Font size"));
    let edited = typed.is_some() || r.changed();
    let mut chosen = None;
    // Esc drops what was typed; for text in several sizes, so does leaving the box empty.
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let left_empty = size.is_none() && text.trim().is_empty();
    let note_id = id.with("note");
    if r.lost_focus() && edited && !esc && !left_empty {
        // Read as the number boxes read what is typed, a decimal comma too, saying what
        // was used when it isn't what was typed (#456).
        let number = |v: f64| size_text(v as f32);
        let reading = crate::spin::Reading {
            name: "Font size",
            suffix: " pt",
            range: (f64::from(*range.start()), f64::from(*range.end())),
            whole: false,
            number: &number,
            // In points, as Word's font sizes, whatever the units (#242).
            unit: None,
        };
        let (v, note) = reading.take(&text, size.map(f64::from));
        chosen = v.map(|v| v as f32).filter(|v| Some(*v) != size);
        if let Some(note) = note {
            crate::spin::post_note(ui, note_id, note);
        }
    }
    crate::spin::show_note(ui, note_id, r.rect);
    // While typing, the box keeps what is typed; otherwise it shows the size.
    if r.has_focus() && edited {
        ui.data_mut(|d| d.insert_temp(id, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    let list =
        egui::Button::new(theme::icon(icon::CARET_DOWN).size(10.0)).frame_when_inactive(false);
    egui::containers::menu::MenuButton::from_button(list)
        .ui(ui, |ui| {
            for v in SIZES.into_iter().filter(|v| range.contains(v)) {
                let on = Some(v) == size;
                let r = ui.selectable_label(on, size_text(v));
                dialogs::set_name(&r, &format!("{} pt", size_text(v)));
                if r.clicked() {
                    if !on {
                        chosen = Some(v);
                    }
                    ui.close();
                }
            }
        })
        .0
        .on_hover_text("Font sizes")
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Font sizes"));
    chosen
}

/// A colour button for PDF colour `c`, named for screen readers (egui leaves it unnamed).
pub fn color_button(ui: &mut egui::Ui, c: &mut [f32; 3], name: &str) -> egui::Response {
    // The value egui's picker last gave for `c`: converting back and forth isn't exact,
    // and egui keeps a grey's hue by the value it gave (BUG-38).
    let key = ui.auto_id_with("pdf-colour");
    let mut shown = ui
        .data(|d| d.get_temp::<([f32; 3], [f32; 3])>(key))
        .filter(|(pdf, _)| pdf == c)
        .map_or_else(|| to_linear(*c), |(_, shown)| shown);
    let r = ui.color_edit_button_rgb(&mut shown);
    // Only a change made in the picker is taken back: a colour only looked at stays
    // exactly as it was.
    if r.changed() {
        *c = from_linear(shown);
        ui.data_mut(|d| d.insert_temp(key, (*c, shown)));
    }
    dialogs::set_name(&r, name);
    r
}

/// What a shape's greyed Fill or Outline tick says (#436).
const NEEDS_A_LOOK: &str = "A shape needs an outline or a fill.";

/// A shape's Fill or Outline tick, `on`, beside the other's, `other`: the last of the two
/// left on is greyed, as a shape with neither would draw nothing (#436). Both off (another
/// app's shape), either can be ticked.
fn look_tick(ui: &mut egui::Ui, on: &mut bool, other: bool, label: &str) -> egui::Response {
    let last = *on && !other;
    ui.add_enabled(!last, egui::Checkbox::new(on, label))
        .on_disabled_hover_text(NEEDS_A_LOOK)
}

/// PDF colour `c` as egui's colour pickers take it. A PDF's RGB values are what the page
/// shows (gamma-encoded, as sRGB), while egui's pickers work in linear light; given the
/// values as they are, a mid grey looked lighter in the picker than on the page (BUG-38).
fn to_linear(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| egui::ecolor::linear_from_gamma(v.clamp(0.0, 1.0)))
}

/// The PDF colour of a colour egui's pickers give ([`to_linear`]).
fn from_linear(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| egui::ecolor::gamma_from_linear(v).clamp(0.0, 1.0))
}

/// The colour button for text in `colors` (each once, the first the picker starts from),
/// drawn as word processors draw it: a letter A over a bar of the colour, outlined so black
/// shows on the dark theme, and a ▾ for the picker. With more than one colour, the bar
/// shows them side by side and the button says the colour is mixed, and its picker offers
/// each to make it all that colour. Returns the colour picked: anything done in the picker
/// is a pick, even of the colour it started from, so picking the first colour of mixed text
/// makes it all that colour; opening and closing it is not.
fn text_color_button(ui: &mut egui::Ui, colors: &[[f32; 3]]) -> Option<[f32; 3]> {
    colors_button(ui, colors, TEXT_SWATCH)
}

/// What a colour button for one colour or several shows and is called
/// ([`colors_button`]).
#[derive(Clone, Copy)]
struct Swatch {
    /// What it colours, as its tooltip and screen readers say: "Text colour".
    name: &'static str,
    /// A letter A over a bar of the colour, as for text; else a patch of it.
    letter: bool,
    /// Where the colours its picker offers are: "in the text".
    within: &'static str,
    /// The heading over them: "In the text".
    offered: &'static str,
    /// What picking one of them does: "Make it all this colour".
    all: &'static str,
}

const TEXT_SWATCH: Swatch = Swatch {
    name: "Text colour",
    letter: true,
    within: "in the text",
    offered: "In the text",
    all: "Make it all this colour",
};

/// The colour button for things in `colors` (each once, the first the picker starts
/// from), as [`text_color_button`] is for text: a patch of the colour (or an A over a bar,
/// `swatch.letter`) and a ▾ for the picker, the colours side by side when they are mixed,
/// and the picker offering each.
fn colors_button(ui: &mut egui::Ui, colors: &[[f32; 3]], swatch: Swatch) -> Option<[f32; 3]> {
    use egui::widgets::color_picker::{color_picker_hsva_2d, Alpha};
    let was = colors.first().copied().unwrap_or([0.0; 3]);
    let mixed = colors.len() > 1;
    let popup = ui.auto_id_with("text-colour");
    let open = egui::Popup::is_id_open(ui.ctx(), popup);
    let size = egui::vec2(36.0, ui.spacing().interact_size.y.max(22.0));
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| egui::WidgetInfo::new(egui::Role::ColorWell));
    let r = r.on_hover_text(swatch.name);
    match mixed {
        true => dialogs::set_name(&r, &format!("{} (mixed)", swatch.name)),
        false => dialogs::set_name(&r, swatch.name),
    }
    if ui.is_rect_visible(rect) {
        let look = if open {
            &ui.visuals().widgets.open
        } else {
            ui.style().interact(&r)
        };
        let rect = rect.expand(look.expansion);
        let painter = ui.painter();
        painter.rect(
            rect,
            look.corner_radius,
            look.weak_bg_fill,
            look.bg_stroke,
            StrokeKind::Inside,
        );
        let ink = look.text_color();
        // The A and its bar (or the patch) on the left, the ▾ on the right.
        let left = Rect::from_min_max(rect.min, Pos2::new(rect.max.x - 11.0, rect.max.y));
        let bar = match swatch.letter {
            true => Rect::from_center_size(
                Pos2::new(left.center().x, rect.max.y - 5.0),
                egui::vec2(14.0, 3.0),
            ),
            false => Rect::from_center_size(left.center(), egui::vec2(14.0, 12.0)),
        };
        if swatch.letter {
            let font = egui::FontId::proportional((bar.top() - rect.top() - 2.0).min(13.0));
            let a = Pos2::new(left.center().x, bar.top() - 1.0);
            painter.text(a, egui::Align2::CENTER_BOTTOM, "A", font, ink);
        }
        let w = bar.width() / colors.len().max(1) as f32;
        for (i, &c) in colors.iter().enumerate() {
            let x = bar.min.x + w * i as f32;
            let band = Rect::from_min_max(Pos2::new(x, bar.min.y), Pos2::new(x + w, bar.max.y));
            painter.rect_filled(band, 0.0, rgb32(c));
        }
        let outline = Stroke::new(1.0, ink.gamma_multiply(0.6));
        painter.rect_stroke(bar.expand(1.0), 1.0, outline, StrokeKind::Inside);
        let tip = Pos2::new(rect.max.x - 7.0, rect.center().y + 2.0);
        let caret = vec![
            tip + egui::vec2(-3.0, -3.5),
            tip + egui::vec2(3.0, -3.5),
            tip,
        ];
        painter.add(egui::Shape::convex_polygon(caret, ink, Stroke::NONE));
    }
    // The colours there were when the picker opened, offered while it stays open.
    let offered = popup.with("offered");
    let hsva_id = popup.with("hsva");
    if !open {
        ui.data_mut(|d| {
            d.remove::<Vec<[f32; 3]>>(offered);
            d.remove::<egui::ecolor::Hsva>(hsva_id);
        });
    }
    let mut chosen = None;
    egui::Popup::menu(&r)
        .id(popup)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let offer = ui.data_mut(|d| d.get_temp_mut_or(offered, colors.to_vec()).clone());
            // The picker keeps its own hue and saturation where the colour has none
            // (black, greys), as egui's own colour button does.
            let [r, g, b] = to_linear(was);
            let start = egui::Rgba::from_rgb(r, g, b);
            let mut hsva = ui
                .data(|d| d.get_temp::<egui::ecolor::Hsva>(hsva_id))
                .filter(|h| same_color(from_linear(h.to_rgb()), was))
                .unwrap_or_else(|| egui::ecolor::Hsva::from(start));
            ui.spacing_mut().slider_width = PICKER_WIDTH;
            let picker = ui.vertical(|ui| color_picker_hsva_2d(ui, &mut hsva, Alpha::Opaque));
            ui.data_mut(|d| d.insert_temp(hsva_id, hsva));
            // egui's picker ends with its colour area and hue slider: a press there picks
            // the colour under the pointer, even the one the picker started from. A
            // change made only by converting colours back and forth is no pick.
            let s = ui.spacing();
            let slid = PICKER_WIDTH + s.item_spacing.y + s.interact_size.y;
            let r = picker.response.rect;
            let sliders = Rect::from_min_max(Pos2::new(r.left(), r.bottom() - slid), r.max);
            let pressed = ui.input(|i| {
                let at = i.pointer.press_origin();
                (i.pointer.any_down() || i.pointer.any_released())
                    && at.is_some_and(|p| sliders.contains(p))
            });
            let c = from_linear(hsva.to_rgb());
            if pressed || (picker.inner && !same_color(c, was)) {
                // A colour the text has, to the eye, is that colour exactly.
                let had = offer.iter().copied().find(|o| same_color(*o, c));
                chosen = Some(had.unwrap_or(c));
            }
            if offer.len() > 1 {
                ui.add_space(4.0);
                ui.label(swatch.offered);
                ui.horizontal(|ui| {
                    for (i, &c) in offer.iter().enumerate() {
                        let size = ui.spacing().interact_size;
                        let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                        let (n, within) = (offer.len(), swatch.within);
                        let name = format!("Colour {} of {n} {within}", i + 1);
                        r.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &name)
                        });
                        dialogs::set_name(&r, &name);
                        let look = ui.style().interact(&r);
                        ui.painter().rect_filled(rect, 2.0, rgb32(c));
                        let border = (look.fg_stroke.width, look.bg_stroke.color);
                        ui.painter()
                            .rect_stroke(rect, 2.0, border, StrokeKind::Inside);
                        if r.on_hover_text(swatch.all).clicked() {
                            chosen = Some(c);
                            ui.close();
                        }
                    }
                });
            }
        });
    chosen
}

/// The width of the text colour picker's colour area and hue slider, as egui's own.
const PICKER_WIDTH: f32 = 275.0;

/// A colour, its parts from 0 to 1, as egui draws it.
fn rgb32(c: [f32; 3]) -> Color32 {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

/// Whether two colours are the same to the eye. The colour buttons store a colour back
/// slightly changed by converting it, so exact comparison would see a change never made.
pub fn same_color(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1.0 / 512.0)
}

/// Whether a change made in the inspector is finished: no list or colour picker is open,
/// no button is held and nothing is being typed. Changes are kept then, one undo step each.
fn settled(ctx: &egui::Context) -> bool {
    !egui::Popup::is_any_open(ctx)
        && !ctx.input(|i| i.pointer.any_down())
        && !ctx.egui_wants_keyboard_input()
}

/// Whether the pointer was pressed or let go this frame in the inspector (`insp`) or in the
/// band's groups that change the text being typed (`band`): a click there leaves the
/// typing open, to take the keyboard back once the change is made.
fn keeping(ctx: &egui::Context, insp: Option<Rect>, band: &[Rect]) -> bool {
    ctx.input(|i| {
        let clicked = i.pointer.any_pressed() || i.pointer.any_released();
        let at = i.pointer.press_origin().or(i.pointer.latest_pos());
        let inside =
            |p: Pos2| insp.is_some_and(|r| r.contains(p)) || band.iter().any(|r| r.contains(p));
        clicked && at.is_some_and(inside)
    })
}

/// Where the inspector or the floating bar is, from where and in which pass it was drawn
/// last ([`Editor::inspector_drawn`]): there if drawn this frame or the last (the pop-out
/// and the bar are drawn after the pages), else nowhere, so a click where a hidden one was
/// ends typing as any click away does.
fn drawn_at(ctx: &egui::Context, (rect, pass): (Rect, u64)) -> Rect {
    if ctx.cumulative_pass_nr() <= pass + 1 {
        rect
    } else {
        Rect::NOTHING
    }
}

/// The text box of the line being edited on `page`, in the tab's `scope`
/// ([`Editor::scope`]).
fn line_edit_id(scope: egui::Id, page: usize) -> egui::Id {
    scope.with(("line-edit", page))
}

/// A line of page text being edited in place: its page and object index. The text being
/// typed is the inspector's working copy.
struct LineEdit {
    page: usize,
    id: usize,
    /// What is selected when the editor opens.
    pick: Pick,
    /// Takes the keyboard on the next frame.
    fresh: bool,
    /// Takes the keyboard back once a change in the inspector is finished.
    refocus: bool,
    refused: page_text::Refused,
    /// Where it was drawn last on the screen, as typed: the floating bar keeps clear of it.
    area: Rect,
    /// What was typed or pasted before the line had the keyboard (with words selected with
    /// the read tool, which it types over), given to it once it has it, before the keys
    /// since.
    typed: Vec<egui::Event>,
    /// Replace typed it: once that is typed, the keyboard goes back to Search results and
    /// the line waits, open, as F6 leaves it ([`Editor::typed_over`]).
    park: bool,
    /// What an input method is composing in it, from and to ([`page_text::composition`]).
    composing: Option<(usize, usize)>,
    /// Where the caret was last frame (page points, the middle of the line), and its
    /// character: switching to Paragraph edits the paragraph there, the caret after the
    /// same characters.
    caret_at: Option<(Pos2, usize)>,
}

/// An uncertain recognised word being checked (#353): its page, its line, and its
/// characters in the line's text; `open` once its line is open with it selected.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Check {
    page: usize,
    id: usize,
    word: (usize, usize),
    open: bool,
}

/// Take what an input method was still composing in the line being edited, `le`, whose
/// text `insp` has, as committed ([`page_text::commit_left`]), as when it loses the
/// keyboard: in Helvetica for `hidden` (OCR) text, as that is written. Returns the first
/// character left out.
fn commit_line_composition(le: &mut LineEdit, insp: &mut Insp, hidden: bool) -> Option<String> {
    let r = le.composing.take()?;
    let font = match hidden {
        true => FontChoice::default(),
        false => insp.text.typing_font(r),
    };
    page_text::commit_left_styled(&mut insp.text, r, true, font)
}

/// What a line editor selects when it opens.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    /// These characters (from, to): the word double-clicked, found among the page's words,
    /// or the place clicked among the line's characters ([`on_line`]).
    Chars(usize, usize),
    /// The character nearest this point (page points) as the line is drawn; with `word`,
    /// the word around it. A click on the page is placed by the line itself when the edit
    /// starts ([`on_line`]); this is left for a switch between the editors, and for a line
    /// whose characters' places aren't known.
    At(Pos2, bool),
}

/// The change `text` makes to line `o`, as core is asked it: in parts, each in its style;
/// invisible (OCR) text, which has no styles, and an emptied line, in one.
pub(crate) fn text_change(text: &Styled, o: &PageObject) -> TextEdit {
    let flat = |s: &str| s.replace(['\n', '\r'], " ");
    if o.hidden || text.text().is_empty() {
        return TextEdit {
            text: flat(text.text()),
            font: None,
            size: None,
            color: None,
            parts: Vec::new(),
        };
    }
    let mut parts = text.parts();
    for p in &mut parts {
        p.text = flat(&p.text);
    }
    TextEdit::in_parts(parts)
}

/// Edit's Font group (ENH-38) for what a style command changes in `text`: the font list
/// and size (within `sizes`) in a row, then Bold, Italic, Underline, Strikethrough and the
/// colour below them, or beside them when `compact`; each shows blank where that mixes
/// values. `in_pdf` names the PDF fonts of text already in the PDF. Returns whether one was
/// used.
fn styles_ui(
    ui: &mut egui::Ui,
    text: &mut dyn Restyle,
    sizes: std::ops::RangeInclusive<f32>,
    in_pdf: &[String],
    compact: bool,
) -> bool {
    let shown = text.shown();
    let first = text.first();
    let was = FontChoice {
        bold: shown.bold,
        italic: shown.italic,
        ..shown.font.unwrap_or(first.font)
    };
    let mut font = was;
    let lines_were = crate::font_list::Lines {
        underline: shown.underline,
        strike: shown.strike,
    };
    let mut lines = lines_were;
    let mut used = false;
    let mut picked = false;
    ui.with_layout(look_layout(compact), |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        ui.horizontal(|ui| {
            picked = font_field(ui, |ui| {
                crate::font_list::ui(ui, &mut font, shown.font.is_none(), in_pdf)
            });
            if let Some(size) = size_box(ui, shown.size, sizes) {
                text.set_size(size);
                used = true;
            }
        });
        ui.horizontal(|ui| {
            crate::font_list::styles(ui, &mut font, &mut lines);
            if let Some(c) = text_color_button(ui, &text.colors()) {
                text.set_color(c);
                used = true;
            }
        });
    });
    for (on, was, kind) in [
        (lines.underline, lines_were.underline, DecoKind::Underline),
        (lines.strike, lines_were.strike, DecoKind::Strike),
    ] {
        if on != was {
            text.switch_deco(kind);
            used = true;
        }
    }
    if picked {
        // Each character takes the family's face nearest its own.
        if shown.font.is_none() || font.family != was.family {
            text.set_family(font.family);
            used = true;
        }
    } else {
        if font.bold != was.bold {
            text.bold();
            used = true;
        }
        if font.italic != was.italic {
            text.italic();
            used = true;
        }
    }
    used
}

/// The Font group's two rows: one above the other, or side by side when `compact`.
fn look_layout(compact: bool) -> egui::Layout {
    if compact {
        egui::Layout::left_to_right(egui::Align::Center)
    } else {
        egui::Layout::top_down(egui::Align::Min)
    }
}

/// The font list, as wide as the Font group's first row leaves room for: narrower where the
/// row is (Minimal's inspector, ENH-45), leaving the size box and its list their room, so
/// the panel keeps its width.
fn font_field(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> bool) -> bool {
    // The size box, its list's button and the gaps between.
    let room = ui.available_width() - 84.0;
    let width = if room < 136.0 { room.max(80.0) } else { 136.0 };
    let size = egui::vec2(width, ui.spacing().interact_size.y);
    ui.allocate_ui(size, add).inner
}

/// What the inspector says of the look of `text`: its font and size, "Mixed" where they
/// differ.
fn look_facts(text: &dyn Restyle) -> [(&'static str, String); 2] {
    let shown = text.shown();
    let font = shown.font.map_or("Mixed".into(), |f| f.family_name());
    let size = shown
        .size
        .map_or("Mixed".into(), |s| format!("{} pt", size_text(s)));
    [("Font", font), ("Size", size)]
}

/// The PDF's names for the fonts of the characters of line `o` a style command with `sel`
/// selected changes: those selected, or at a caret the one before it (the first at the
/// start), each once.
fn pdf_fonts(o: &PageObject, sel: (usize, usize)) -> Vec<String> {
    let (from, to) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let (from, to) = if from == to {
        (from.saturating_sub(1), from.max(1))
    } else {
        (from, to)
    };
    let mut out: Vec<String> = Vec::new();
    for s in o
        .spans
        .iter()
        .filter(|s| s.chars.0 < to && s.chars.1 > from)
    {
        if !out.contains(&s.font_name) {
            out.push(s.font_name.clone());
        }
    }
    out
}

/// Line `o`'s text as `text` has it, in the pieces it is written in, each with the font it
/// is written in, as core decides it, `fonts` being the line's ([`PageObject::kept_pieces`]):
/// a part's own font where it is kept, else the installed family that font is from or the
/// nearest standard font, or the font chosen.
pub(crate) fn drawn_pieces<'a>(
    o: &'a PageObject,
    fonts: &'a [LineFont],
    text: &Styled,
) -> Vec<(TextPart, Wanted<'a>)> {
    let mut out = Vec::new();
    for part in text.drawn_parts() {
        let other = Wanted::Standard(text.font_of(&part));
        let PartFont::Span(i) = part.font else {
            out.push((part, other));
            continue;
        };
        let name = o.spans.get(i).map_or("", |s| s.font_name.as_str());
        let kept = Wanted::Kept(name, fonts.get(i));
        let font = |k: bool| if k { kept } else { other };
        if part.text.is_empty() {
            let keeps = o.keeps_font(&part, fonts);
            out.push((part, font(keeps)));
            continue;
        }
        let chars: Vec<char> = part.text.chars().collect();
        for piece in o.kept_pieces(&part, fonts) {
            let (a, b) = piece.chars;
            let sub = TextPart {
                text: chars[a..b].iter().collect(),
                from: None,
                origins: Vec::new(),
                ..part.clone()
            };
            out.push((sub, font(piece.kept)));
        }
    }
    out
}

/// Where the font line `o` is written in comes from, as `text` has it now, `fonts` being
/// the line's: the PDF's own kept ("Preserved"), else what replaces it, the installed
/// family it is from or the nearest standard font; "Partly preserved" when only some of it
/// keeps it. Parts in a font chosen in the band are written in that font, so they count
/// only when nothing else is left.
fn source_font(o: &PageObject, fonts: &[LineFont], text: &Styled) -> &'static str {
    let mut found: Vec<&str> = Vec::new();
    for (part, font) in drawn_pieces(o, fonts, text) {
        let source = match font {
            _ if !matches!(part.font, PartFont::Span(_)) => continue,
            Wanted::Kept(..) => "Preserved",
            Wanted::Standard(f) if !f.is_standard() => "Installed family",
            Wanted::Standard(_) => "Nearest standard",
        };
        if !found.contains(&source) {
            found.push(source);
        }
    }
    match found[..] {
        [] => "Font chosen",
        [one] => one,
        _ if found.contains(&"Preserved") => "Partly preserved",
        _ => "Mixed",
    }
}

/// What the inspector says about the font line `o` is written in, as `text` has it, with
/// `sel` selected, `fonts` being the line's, and why on hover: the words typed that go to
/// another font, as typed, as its font has no code for a character in them; else, when the
/// font of what is selected can't take new text at all, that edits use another. `None`
/// when there is nothing to say.
fn font_note(
    o: &PageObject,
    fonts: &[LineFont],
    text: &Styled,
    sel: (usize, usize),
) -> Option<(String, String)> {
    let (mut words, mut used, mut names) = (Vec::<String>::new(), None, Vec::new());
    for part in text.parts() {
        let PartFont::Span(i) = part.font else {
            continue;
        };
        let chars: Vec<char> = part.text.chars().collect();
        for piece in o.kept_pieces(&part, fonts) {
            if piece.missing.is_empty() {
                continue;
            }
            used.get_or_insert(text.font_of(&part).family_name());
            let name = o.spans.get(i).map(|s| untagged(&s.font_name).to_string());
            names.extend(name.filter(|n| !names.contains(n)));
            let (from, to) = piece.chars;
            let word: String = chars.get(from..to).unwrap_or_default().iter().collect();
            let word = word.trim().to_string();
            if !word.is_empty() && !words.contains(&word) {
                words.push(word);
            }
        }
    }
    if let Some(used) = used {
        let words = words.join(" ");
        let note = format!("Not in this PDF's font: {words}. Those words use {used}.");
        return Some((note, names.join(", ")));
    }
    // What is selected, or at a caret the character before it (the first at the start).
    let (from, to) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let (from, to) = match from == to {
        true => (from.saturating_sub(1), from.max(1)),
        false => (from, to),
    };
    let (i, s) = (o.spans.iter().enumerate())
        .filter(|(_, s)| s.chars.0 < to && s.chars.1 > from)
        .find(|(i, _)| fonts.get(*i).is_some_and(|f| !f.takes_new_text()))?;
    let why = match fonts[i].refused()? {
        FontRefusal::Own => return None,
        FontRefusal::Type3 => "Type 3 font",
        FontRefusal::NotEmbedded => "Not embedded",
        FontRefusal::Vertical => "Vertical writing",
        FontRefusal::Cmap | FontRefusal::Unreadable => "Its characters can't be read",
    };
    let used = text.span_font(i).family_name();
    let note = format!("This PDF's font can't take new text. Edits use {used}.");
    Some((note, format!("{}: {why}", untagged(&s.font_name))))
}

/// A PDF font's name without a subset's tag: "ABCDEF+Calibri" is Calibri.
fn untagged(name: &str) -> &str {
    match name.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase()) => rest,
        _ => name,
    }
}

/// The font a line set in the PDF font `name` is shown as in the inspector, and written in
/// when it can't keep its own: the installed family it is from ([`FontChoice::of_font`]),
/// once the installed fonts have been read (at start, on another thread), else the nearest
/// standard font.
pub(crate) fn font_of(name: &str) -> FontChoice {
    limarepdf_core::typefaces_ready()
        .then(|| FontChoice::installed_font(name, &limarepdf_core::typefaces()))
        .flatten()
        .unwrap_or_else(|| FontChoice::from_name(name))
}

/// Whether line `o` is edited on its line, drawn as it will be written: an upright one or
/// one turned a quarter turn or more ([`PageObject::quarter_turns`]), visible or
/// recognised (invisible); a tilted line is edited in a plain box.
fn on_its_line(o: &PageObject) -> bool {
    o.quarter_turns.is_some() && o.baseline.is_some()
}

/// Whether line `o` is edited on its line in place of what the page draws, which is
/// covered ([`on_its_line`]); recognised text is drawn over the print it was read from,
/// which stays.
fn drawn_in_place(o: &PageObject) -> bool {
    on_its_line(o) && !o.hidden
}

/// Whether line `o` may be edited as part of its paragraph: drawn in place and upright,
/// as turned text edits a line at a time.
fn in_paragraph(o: &PageObject) -> bool {
    drawn_in_place(o) && o.upright
}

/// Recognised (invisible) line `o`'s `text` in the piece it is written in: the standard
/// font core writes such text in, at the line's size.
fn recognised_pieces(o: &PageObject, text: &str) -> Vec<(TextPart, Wanted<'static>)> {
    let part = TextPart {
        text: text.to_string(),
        font: PartFont::Choice(FontChoice::default()),
        size: o.font_size.unwrap_or(12.0).max(1.0),
        color: [0.0; 3],
        rise: 0.0,
        from: None,
        origins: Vec::new(),
    };
    vec![(part, Wanted::Standard(FontChoice::default()))]
}

/// The colour [`marked_pieces`] gives the words OCR was unsure of, which drawing them shows
/// as [`uncertain_orange`].
const UNSURE_KEY: [f32; 3] = [1.0, 0.5, 0.0];

/// [`recognised_pieces`] with line `o`'s words marked uncertain (#353) apart, coloured
/// [`UNSURE_KEY`].
fn marked_pieces(o: &PageObject, text: &str) -> Vec<(TextPart, Wanted<'static>)> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut cuts: Vec<usize> = (o.uncertain.iter())
        .flat_map(|&(a, b)| [a.min(n), b.min(n)])
        .chain([0, n])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let piece: String = chars[a..b].iter().collect();
        for (mut part, wanted) in recognised_pieces(o, &piece) {
            if o.uncertain.iter().any(|m| m.0 <= a && b <= m.1) {
                part.color = UNSURE_KEY;
            }
            out.push((part, wanted));
        }
    }
    out
}

/// The colour a recognised word OCR was unsure of (#353) is shown in over the page, in
/// page colour `mode`: an orange that reads on the paper as [`recognised_blue`] does.
fn uncertain_orange(mode: PageColours) -> Color32 {
    match mode {
        PageColours::Normal | PageColours::Sepia => Color32::from_rgb(195, 80, 0),
        PageColours::Dark | PageColours::HighContrast => Color32::from_rgb(255, 165, 60),
    }
}

/// How long line `o` runs along its direction, in points: recognised text is written
/// stretched to it, whatever it says.
fn extent(o: &PageObject) -> f32 {
    match (o.stops.first(), o.stops.last()) {
        (Some(&a), Some(&b)) if b > a => b - a,
        _ => o.bbox[2] - o.bbox[0],
    }
}

/// The colour recognised text is shown in over the page, in page colour `mode`: a blue
/// that reads on the paper.
fn recognised_blue(mode: PageColours) -> Color32 {
    match mode {
        PageColours::Normal | PageColours::Sepia => Color32::from_rgb(40, 110, 230),
        PageColours::Dark | PageColours::HighContrast => Color32::from_rgb(110, 170, 255),
    }
}

/// The place between characters of line `o` nearest `p` (page points), for a line edited
/// in a plain box: measured along the line, whichever way it runs on the page, by where
/// its `n` characters are, or spread evenly along its box when that isn't known.
fn caret_along(o: &PageObject, p: Pos2, n: usize) -> usize {
    let b = o.bbox;
    let (dx, dy) = o.dir.unwrap_or((1.0, 0.0));
    let (x, y) = o.baseline.unwrap_or((b[0], b[3]));
    let along = |px: f32, py: f32| (px - x) * dx + (py - y) * dy;
    let at = along(p.x, p.y);
    if o.stops.len() == n + 1 {
        let off = |i: usize| (o.stops[i] - at).abs();
        return (0..=n)
            .min_by(|&i, &j| off(i).total_cmp(&off(j)))
            .unwrap_or(0);
    }
    let ends = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].map(|(x, y)| along(x, y));
    let from = ends.iter().copied().fold(f32::MAX, f32::min);
    let to = ends.iter().copied().fold(f32::MIN, f32::max);
    let f = ((at - from) / (to - from).max(0.01)).clamp(0.0, 1.0);
    (f * n as f32).round() as usize
}

/// What `pick` asks for on line `o`: a point clicked on the page, placed among the line's
/// characters where the page draws them ([`PageObject::stops`]), and with `word` the word
/// around it, as the editor may draw the line in another face until its font is read
/// (BUG-45). A point stays one where those places don't match the line's characters.
fn on_line(o: &PageObject, pick: Pick) -> Pick {
    let Pick::At(p, word) = pick else {
        return pick;
    };
    let text = o.text.as_deref().unwrap_or("");
    let n = text.chars().count();
    if o.stops.len() != n + 1 {
        return pick;
    }
    let i = caret_along(o, p, n);
    let (a, b) = if word { word_around(text, i) } else { (i, i) };
    Pick::Chars(a, b)
}

/// What hides line `o` while it is edited: its box, with room for accents above and
/// descenders below, in page points, which face the way the line is turned.
fn cover_box(o: &PageObject) -> [f32; 4] {
    let q = o.quarter_turns.unwrap_or(0) as usize % 4;
    if q == 0 {
        return cover_round(o.bbox);
    }
    let b = o.bbox;
    let t = if q % 2 == 1 { b[2] - b[0] } else { b[3] - b[1] };
    // Left, top, right and bottom of the upright line; side `i` of the page takes the
    // line's side that faces it once turned.
    let pad = [0.05, 0.12, 0.05, 0.06].map(|f| f * t);
    let p = |i: usize| pad[(i + 4 - q) % 4];
    [b[0] - p(0), b[1] - p(1), b[2] + p(2), b[3] + p(3)]
}

/// [`cover_box`] for a line whose box is `b`.
fn cover_round(b: [f32; 4]) -> [f32; 4] {
    let h = b[3] - b[1];
    [
        b[0] - 0.05 * h,
        b[1] - 0.12 * h,
        b[2] + 0.05 * h,
        b[3] + 0.06 * h,
    ]
}

/// The characters (from, to) of the word at character `i` of `s`; empty between words. At
/// the end of one word and the start of another, the one with letters or digits, else the
/// one starting there: after "Walrus" in "Walrus," it is "Walrus".
pub fn word_around(s: &str, i: usize) -> (usize, usize) {
    let i = i.min(s.chars().count());
    let near: Vec<((usize, usize), bool)> = (unicode_pieces(s).into_iter())
        .filter(|&((a, b), word)| word.is_some() && a <= i && i <= b && a < b)
        .map(|(r, word)| (r, word == Some(true)))
        .collect();
    // With letters first, then the one starting at `i`.
    let rank = |((a, _), letters): &&((usize, usize), bool)| (!*letters, *a != i);
    near.iter().min_by_key(rank).map_or((i, i), |(r, _)| *r)
}

/// The characters (from, to) of each word of `s`, in order.
fn word_spans(s: &str) -> Vec<(usize, usize)> {
    (unicode_pieces(s).into_iter())
        .filter(|(_, word)| word.is_some())
        .map(|(r, _)| r)
        .collect()
}

/// `s` in its pieces by Unicode's word rule (UAX #29, as Ctrl+arrows go in the typing box):
/// each piece's characters (from, to), and whether it is a word, `Some(true)` when it has
/// letters or digits; spaces aren't words. Each Chinese or Japanese ideograph is a word, as
/// is each punctuation mark.
fn unicode_pieces(s: &str) -> Vec<((usize, usize), Option<bool>)> {
    let mut at = 0;
    (s.split_word_bounds())
        .map(|piece| {
            let n = piece.chars().count();
            let word = match piece.chars().all(char::is_whitespace) {
                true => None,
                false => Some(piece.chars().any(char::is_alphanumeric)),
            };
            at += n;
            ((at - n, at), word)
        })
        .collect()
}

/// A search match on a page: the number of its hit, and its boxes there (displayed-page
/// points).
pub type Match = (usize, Vec<[f32; 4]>);

pub struct Editor {
    pub tool: Tool,
    /// The Text tool was chosen with Edit text ([`Editor::edit_text`]), not Insert > Text:
    /// Edit text shows pressed for it.
    by_edit_text: bool,
    /// Pages, an object or words; see [`Selection`].
    pub selection: Selection,
    objs: HashMap<usize, Vec<PageObject>>,
    /// Each page's area in square points, as last drawn: what a picture or shape covering
    /// most of it is measured by ([`Editor::cover_at`]).
    page_areas: HashMap<usize, f32>,
    unavailable: HashMap<usize, String>,
    /// The fonts of each line of a page, by object id, read together the first time one of
    /// its lines is selected ([`Editor::read_line_fonts`]), kept as `objs` is.
    line_fonts: HashMap<usize, Vec<Option<Vec<LineFont>>>>,
    drag: Option<Drag>,
    draw: Option<Draw>,
    /// A rectangle being dragged out with the arrow, selecting what is wholly inside it.
    marquee: Option<Marquee>,
    /// A press held still on a page (its page point): egui takes one held a while for a
    /// drag, but the arrow and the read tool start one only once the pointer moves further
    /// than a click can, and one let go before that is a click.
    still: Option<(usize, Pos2)>,
    /// New text being typed on the page (Add text).
    pub adding: Option<PageText>,
    /// The note about a character a box in the inspector refused.
    text_refused: page_text::Refused,
    /// The note at the end of the words selected with the read tool when what was typed
    /// couldn't go over them ([`Self::type_over`]).
    words_note: page_text::Refused,
    /// Where the inspector was drawn last, and in which pass: a click there doesn't end a
    /// line being edited ([`drawn_at`]).
    insp_rect: (Rect, u64),
    /// Where the top ruler was drawn last with a paragraph's indent markers, and in which
    /// pass: a click there doesn't end the paragraph (#241).
    ruler_rect: (Rect, u64),
    /// Where the floating bar was drawn last, and in which pass: a click there doesn't end
    /// a line being edited either.
    pub bar_rect: (Rect, u64),
    /// The box of the text being typed on the page (a line, new text, a note or a text box)
    /// as drawn this frame, for its right-click menu; the tab takes it each frame.
    pub typing_box: Option<egui::Response>,
    /// Where the band's groups that change the text being typed (its look, Copy and Paste)
    /// were drawn this frame: a click there doesn't end the typing ([`band::show`]).
    ///
    /// [`band::show`]: crate::band::show
    pub keep_typing: Vec<Rect>,
    pub tfont: FontChoice,
    pub tsize: f32,
    pub tcolor: [f32; 3],
    /// Underline and Strikethrough for the next new text.
    pub tlines: crate::font_list::Lines,
    /// How the next new text's lines are aligned: as the last new text's were left.
    pub talign: TextAlign,
    pub fill_on: bool,
    pub fill: [f32; 3],
    pub stroke_on: bool,
    pub stroke: [f32; 3],
    pub width: f32,
    pub pending_image: Option<(Vec<u8>, f32)>,
    insp: Option<Insp>,
    /// Several objects selected, as the inspector changes them ([`Editor::sync_group`]).
    group: Option<Group>,
    /// The words selected with the read tool, or lines among several objects selected
    /// with the arrow, as the inspector and Bold and Italic restyle them
    /// ([`Editor::sync_chosen`]).
    chosen: Option<Chosen>,
    /// A line of page text being edited on the page (read tool).
    line_edit: Option<LineEdit>,
    /// A paragraph of page text being edited on the page.
    para: Option<ParaEdit>,
    /// The blocks of text of each page ([`limarepdf_core::Pdf::page_blocks`]), read when one
    /// of its lines is selected, kept as `objs` is.
    blocks: HashMap<usize, Vec<limarepdf_core::Block>>,
    /// Paragraph editing is on: page text opens as paragraphs where it can be one (the app's
    /// setting, lent to each tab; [`Editor::set_paragraph`]).
    pub paragraphs: bool,
    /// Objects moved or resized snap to the page's and other objects' edges and middles
    /// (Edit > Arrange's Snap to objects, the app's setting, lent to each tab).
    pub snap: bool,
    /// The grid they snap to, while it shows and Snap to grid is on (#242).
    pub grid: Option<crate::rulers::Grid>,
    /// The guides they snap to on the page [`Editor::page_ui`] draws next, while guides
    /// show: the tab's, set before each page (#242).
    pub page_guides: Vec<limarepdf_core::Guide>,
    /// The pointer is on a handle of the selection on the page [`Editor::page_ui`] last
    /// drew (its edges' and corners', its turn knob, a line's ends, a form field's): a guide
    /// there gives way to it (#242). From where the pointer is, whatever is in front.
    pub on_handle: bool,
    /// The editor a switch between Paragraph and One line opens once what was typed is in
    /// the document.
    then: Option<Then>,
    /// The inspector's Editing switch was pressed: Paragraph (true) or One line. The app
    /// makes the switch, for every tab ([`Editor::set_paragraph`]).
    pub switch: Option<bool>,
    /// The inspector's Join all was pressed for the paragraph's marked hyphens.
    pub hyphens_wanted: Option<bool>,
    /// The words of the document, which line-end hyphens are read by (`Pdf::document_words`):
    /// read by the tab off the window's thread when the document opens.
    pub doc_words: Option<Arc<DocWords>>,
    /// The placing tools kept active after putting something down, each pinned on its own
    /// (from the settings).
    pub keep: Vec<Tool>,
    pub actions: Vec<Action>,
    /// What [`Editor::keep_later`] took, by its change's place in [`Editor::actions`]: put
    /// back to go on typing if the change fails ([`Editor::settle_kept`]).
    later: Vec<(usize, Held)>,
    /// Typing put back after its change failed, as it was then: ended again unchanged, it
    /// isn't tried again but left out.
    not_kept: Option<NotKept>,
    /// Typing was left out: its change failed, or the document changed before it could be
    /// put back. The tab says so.
    pub left_out: bool,
    /// What an input method was still composing when typing lost the keyboard was taken as
    /// committed, and this, the first character that can't be written, left out of it
    /// (PB-54). The tab says so ([`page_text::left_note`]).
    pub left_composing: Option<String>,
    /// A line's paragraph, which an alignment pressed in the line was to open aligned, can't
    /// be: what to say. The tab says it.
    pub align_note: Option<String>,
    /// What to say about comments being selected or moved together (#246): locked ones left
    /// out, marks on text staying on it. The tab says it.
    pub select_note: Option<String>,
    /// Several comments' shared colour and opacity being changed in the inspector (#246's
    /// Q4 B), until the change is made.
    annots_insp: Option<AnnotsLook>,
    /// The document's language (`/Lang`), as the pages were drawn last: text typed on the
    /// page is drawn in the fonts core sets it in for it ([`page_text::runs`]).
    lang: Option<String>,
    /// Outline invisible (OCR) text and let it be selected and corrected.
    pub show_hidden: bool,
    /// The answer in this document to whether a scan's text is made editable as editing
    /// starts on its print (#347): asked the first time; true for Make editable.
    scan_answer: Option<bool>,
    /// That question showing, by the click that asked it, and whether it was put this frame.
    scan_ask: Option<(ScanClick, bool)>,
    /// The line to open on its page's next draw, the page's text made editable: the click's.
    scan_line: Option<ScanClick>,
    /// A drag with the read tool that started on a picture whose text isn't recognised: its
    /// page and the picture's box (page points), for [`PictureNote`] if it ends there (#369).
    picture_drag: Option<(usize, [f32; 4])>,
    /// The note offering to recognise a picture's text, after such a drag (#369).
    picture_note: Option<PictureNote>,
    /// The picture being cropped, as Crop image began it (#239).
    picture_crop: Option<PictureCrop>,
    /// The uncertain word being checked (#353), its line open with it selected, or to open
    /// on its page's next draw.
    check: Option<Check>,
    /// Enter checked a word: the walk goes on from its page and its line's box, once the
    /// changes are in ([`Self::take_check_next`]).
    check_next: Option<(usize, [f32; 4])>,
    words: HashMap<usize, Vec<PageWord>>,
    /// A word selection is being dragged out.
    text_drag: bool,
    links: HashMap<usize, Vec<Link>>,
    /// A link was clicked; the tab follows it.
    pub follow: Option<LinkTarget>,
    /// A link being moved or resized with the Link tool.
    link_drag: Option<LinkDrag>,
    /// The document's page count, lent for the selected link's page box.
    pub page_count: usize,
    /// The selected link as the inspector shows it, with what is typed there.
    link_insp: Option<LinkInsp>,
    /// Filling in form fields.
    pub form: FormUi,
    /// The selected form fields as last read, in the order selected, until the selection or
    /// the document changes (#231, #402).
    field_sel: Vec<making::FieldSel>,
    /// The selected form field's properties as typed and chosen in the inspector.
    field_insp: Option<making::FieldInsp>,
    /// What several form fields selected share, as chosen in the inspector (#402).
    fields_insp: Option<making::FieldsInsp>,
    /// A field just made with its tool: its name, when the inspector first shows it, is
    /// selected with the keyboard in it, ready to type over.
    field_fresh: Option<making::FieldKey>,
    /// The Form fields view is open: every field is outlined and numbered (#231; the app's,
    /// lent to each tab).
    pub numbering: bool,
    /// The look new fields of each kind are given, as chosen with Use this look for new
    /// fields (#231; the app's setting, lent to each tab).
    pub new_looks: Vec<(NewField, making::NewLook)>,
    annots: HashMap<usize, Vec<Annot>>,
    /// The selected annotation's properties being edited in the inspector, with its id.
    annot_insp: Option<((u32, u16), AnnotEdit)>,
    /// The Annotate button's tool: the one last used.
    pub annot_tool: Tool,
    /// A note or text box being typed.
    pub writing: Option<Writing>,
    /// What had the keyboard on the page when F6 took it elsewhere, for when it comes back.
    pub parked: Option<Parked>,
    /// Replace typed over a match and left its line or paragraph waiting ([`Parked`]):
    /// Search results takes the keyboard back.
    pub typed_over: bool,
    /// Why Replace left a match as it was, shown at it a while: the page and the match's
    /// first box (displayed-page points).
    match_note: page_text::Refused,
    match_note_at: Option<(usize, [f32; 4])>,
    /// The pass in which a click outside a note closed it: that click puts down nothing
    /// else, whichever page it was on.
    note_closed: Option<u64>,
    pub note_color: [f32; 3],
    /// The colour of the icons of files attached with the Attach file tool (#245).
    pub attach_color: [f32; 3],
    /// How new text boxes are set.
    pub box_style: TextStyle,
    /// The name new annotations are signed with (from the settings).
    pub author: String,
    /// How many redaction marks there are (counted by the tab).
    pub redact_marks: usize,
    /// The Redact tool's Apply button was pressed; the tab runs the command.
    pub apply_redactions: bool,
    /// The look new redaction marks are given once applied (#253), and the lists of
    /// redaction codes of your own: the settings', lent to the inspector and saved when it
    /// changes them.
    pub redact_look: RedactLook,
    pub redact_codes: Vec<CodeList>,
    /// Edit codes… was pressed: the app opens the code lists.
    pub edit_codes: bool,
    /// Several selected redaction marks' shared look in the inspector, until it is applied.
    redact_many: Option<(Vec<(u32, u16)>, RedactLook)>,
    /// The look shown on the mark the pointer is over: the mark, its look, its areas, and
    /// their lines as written, kept while they stay the same.
    look_shown: Option<redaction::Shown>,
    /// Pixels per page point, as the pages are drawn now.
    zoom: f32,
    /// The shape tools draw into the page's content instead of adding annotations.
    pub draw_permanent: bool,
    /// New lines get an arrowhead.
    pub arrow: bool,
    /// New callouts get an arrowhead at their point (#243): on, as Acrobat's.
    pub callout_arrow: bool,
    /// Where the Callout tool's line points, clicked first: its page and the point, until
    /// the box is placed (#243).
    callout_point: Option<(usize, Pos2)>,
    pub pen_color: [f32; 3],
    pub pen_width: f32,
    pen_stroke: Option<PenStroke>,
    /// The polygon, cloud or polyline being drawn corner by corner (#243).
    corners: Option<Corners>,
    /// Where the selected polygon or polyline was last right-clicked: a point or a side.
    point_menu: Option<PointMenu>,
    /// The drawing the pen last added to, and its page.
    pub ink: Option<(usize, (u32, u16))>,
    /// When (`egui` time) the pen's last stroke ended.
    ink_at: f64,
    /// The replies typed and not yet added, by the comment they answer: the inspector's
    /// reply box shows the selected comment's.
    drafts: BTreeMap<(u32, u16), Draft>,
    /// What the selected comment's or form field's page is called (its label), lent by the
    /// app.
    pub annot_page: Option<String>,
    pub stamp: StampPick,
    /// Text stamps get a line with the author's name and the date (from the settings).
    pub stamp_name_date: bool,
    /// Pictures used as stamps, the latest first (from the settings).
    pub stamp_pictures: Vec<PathBuf>,
    /// Stamp wordings of your own, the latest first (from the settings).
    pub stamp_wordings: Vec<(String, StampColor)>,
    /// A stamp wording being typed in the inspector, and its colour.
    stamp_draft: String,
    stamp_draft_color: StampColor,
    /// Put the keyboard in the reply box (and show the inspector).
    pub reply_focus: bool,
    /// Saved signatures and the ink and date choices (from the settings).
    pub sign_kit: SignKit,
    /// The Sign tool's pane.
    pub sign: SignPane,
    /// Fill-and-sign items still movable in the document, for the Sign tool's pane.
    pub sign_items: usize,
    /// The pane's Finish signing button was pressed.
    pub finish_signing: bool,
    /// Why the Sign tool couldn't put something down.
    sign_error: Option<String>,
    /// The digital signature tool places a certification rather than a signature.
    pub digital_certify: bool,
    /// The empty signature fields (full name, page), listed in the digital signature
    /// tool's pane; kept current by the app while the tool is on.
    pub digital_fields: Vec<(String, usize)>,
    /// Where the digital signature goes, once chosen: taken by the app, which opens the
    /// signing window.
    pub digital_place: Option<SignPlace>,
    /// Why the digital signature tool couldn't take a place.
    digital_error: Option<String>,
    /// How pages are coloured on screen (set by the tab), which text being typed matches.
    pub page_colours: PageColours,
    /// The colour around the line being edited (found by the tab), which hides the line
    /// under the editor; `None` until known.
    pub cover: Option<Color32>,
    /// The page drawn without the text being edited ([`Editor::backdrop_wanted`], drawn by
    /// the tab), and where it goes on the page (points): it hides that text in place of
    /// [`Editor::cover`] once it has come (ENH-21).
    pub backdrop: Option<(egui::TextureId, [f32; 4])>,
    /// What the ids of the tab's text boxes are made from, so that no two documents share
    /// one, nor their typing.
    scope: egui::Id,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            tool: Tool::Read,
            by_edit_text: false,
            selection: Selection::None,
            objs: HashMap::new(),
            page_areas: HashMap::new(),
            unavailable: HashMap::new(),
            line_fonts: HashMap::new(),
            drag: None,
            draw: None,
            marquee: None,
            still: None,
            adding: None,
            text_refused: page_text::Refused::default(),
            words_note: page_text::Refused::default(),
            insp_rect: (Rect::NOTHING, 0),
            ruler_rect: (Rect::NOTHING, 0),
            bar_rect: (Rect::NOTHING, 0),
            typing_box: None,
            keep_typing: Vec::new(),
            tfont: FontChoice::default(),
            tsize: 14.0,
            tcolor: [0.0; 3],
            tlines: crate::font_list::Lines::default(),
            talign: TextAlign::Left,
            fill_on: false,
            fill: [0.95, 0.75, 0.2],
            stroke_on: true,
            stroke: [0.1, 0.1, 0.1],
            width: 1.5,
            pending_image: None,
            insp: None,
            group: None,
            chosen: None,
            line_edit: None,
            para: None,
            blocks: HashMap::new(),
            paragraphs: false,
            snap: true,
            grid: None,
            page_guides: Vec::new(),
            on_handle: false,
            then: None,
            switch: None,
            hyphens_wanted: None,
            doc_words: None,
            keep: Vec::new(),
            actions: Vec::new(),
            later: Vec::new(),
            not_kept: None,
            left_out: false,
            left_composing: None,
            align_note: None,
            select_note: None,
            annots_insp: None,
            lang: None,
            show_hidden: false,
            scan_answer: None,
            scan_ask: None,
            scan_line: None,
            picture_drag: None,
            picture_note: None,
            picture_crop: None,
            check: None,
            check_next: None,
            words: HashMap::new(),
            text_drag: false,
            links: HashMap::new(),
            follow: None,
            link_drag: None,
            page_count: 1,
            link_insp: None,
            form: FormUi::default(),
            field_sel: Vec::new(),
            field_insp: None,
            fields_insp: None,
            field_fresh: None,
            numbering: false,
            new_looks: Vec::new(),
            annots: HashMap::new(),
            annot_insp: None,
            annot_tool: Tool::Note,
            writing: None,
            parked: None,
            typed_over: false,
            match_note: page_text::Refused::default(),
            match_note_at: None,
            note_closed: None,
            note_color: [1.0, 0.85, 0.2],
            // Acrobat's attachments are blue.
            attach_color: [0.0, 0.35, 0.9],
            box_style: TextStyle {
                border: 1.0,
                ..TextStyle::default()
            },
            author: String::new(),
            redact_marks: 0,
            apply_redactions: false,
            redact_look: RedactLook::default(),
            redact_codes: Vec::new(),
            edit_codes: false,
            redact_many: None,
            look_shown: None,
            zoom: 1.0,
            draw_permanent: false,
            arrow: false,
            callout_arrow: true,
            callout_point: None,
            pen_color: [0.1, 0.25, 0.8],
            pen_width: 2.0,
            pen_stroke: None,
            corners: None,
            point_menu: None,
            ink: None,
            ink_at: f64::NEG_INFINITY,
            drafts: BTreeMap::new(),
            annot_page: None,
            stamp: StampPick::Text(StampKind::Approved),
            stamp_name_date: true,
            stamp_pictures: Vec::new(),
            stamp_wordings: Vec::new(),
            stamp_draft: String::new(),
            stamp_draft_color: StampColor::Red,
            reply_focus: false,
            sign_kit: SignKit::from_file(None),
            sign: SignPane::default(),
            sign_items: 0,
            finish_signing: false,
            sign_error: None,
            digital_certify: false,
            digital_fields: Vec::new(),
            digital_place: None,
            digital_error: None,
            page_colours: PageColours::Normal,
            cover: None,
            backdrop: None,
            scope: egui::Id::unique("editor"),
        }
    }
}

/// Distance from `p` to the segment from `a` to `b`.
fn seg_dist(p: Pos2, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (a, b) = (Pos2::new(a.0, a.1), Pos2::new(b.0, b.1));
    p.distance(nearest_on(p, a, b))
}

/// The box round the points of `paths`: its middle is what a drawing, polygon or polyline
/// turns about, as core turns them ([`limarepdf_core::Pdf::rotate_annotation`]).
fn points_box(paths: &[Vec<(f32, f32)>]) -> [f32; 4] {
    let all = paths.iter().flatten();
    all.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, &(x, y)| {
        [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
    })
}

/// Where point (`x`, `y`) in box `from` goes as the box becomes `to`: a polygon's point as
/// its box is moved or resized, as core carries it ([`limarepdf_core::Pdf::move_annotation`]).
fn carried(from: [f32; 4], to: [f32; 4], x: f32, y: f32) -> Pos2 {
    let scale = |a0: f32, a1: f32, b0: f32, b1: f32| match (a1 - a0).abs() > 1e-3 {
        true => (b1 - b0) / (a1 - a0),
        false => 1.0,
    };
    let sx = scale(from[0], from[2], to[0], to[2]);
    let sy = scale(from[1], from[3], to[1], to[3]);
    Pos2::new(to[0] + (x - from[0]) * sx, to[1] + (y - from[1]) * sy)
}

/// The point of the segment from `a` to `b` nearest `p`.
fn nearest_on(p: Pos2, a: Pos2, b: Pos2) -> Pos2 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    a + ab * t
}

/// Where a shape drag ends with Shift held: squares and circles, and lines at a multiple
/// of 45°; so too a polygon's, cloud's or polyline's side from its last corner `a`.
fn constrain(tool: Tool, a: Pos2, b: Pos2) -> Pos2 {
    let d = b - a;
    match tool {
        Tool::Line | Tool::Polygon | Tool::Cloud | Tool::Polyline => {
            let step = std::f32::consts::FRAC_PI_4;
            let angle = (d.y.atan2(d.x) / step).round() * step;
            a + Vec2::angled(angle) * d.length()
        }
        Tool::Rect | Tool::Ellipse => {
            let m = d.x.abs().max(d.y.abs());
            a + Vec2::new(m * d.x.signum(), m * d.y.signum())
        }
        _ => b,
    }
}

/// The corner across from `a` of the largest box of `aspect` (width over height) inside the
/// box from `a` to `b`: where a picture dragged from `a` to `b` goes, its proportions kept
/// (#457).
fn fit_aspect(a: Pos2, b: Pos2, aspect: f32) -> Pos2 {
    let (d, aspect) = (b - a, aspect.max(0.01));
    let (w, h) = (d.x.abs(), d.y.abs());
    let (w, h) = if w > h * aspect {
        (h * aspect, h)
    } else {
        (w, w / aspect)
    };
    a + Vec2::new(w * d.x.signum(), h * d.y.signum())
}

/// What an annotation listed past the budget for reading them shows for its text
/// ([`Annot::unread`]).
pub const TOO_LARGE: &str = "Too large to show";

/// What a comment's tick box says on hover (#244, Q1).
pub const TICK_TIP: &str = "A tick of your own, to keep track: others see only their own ticks.";

/// The statuses a comment's inspector lists, newest first (#244); the rest are counted.
const STATUS_LINES: usize = 20;

/// Hover text for an annotation: its kind, author and date, then its comment.
pub fn annot_tip(a: &Annot) -> String {
    let mut tip = a.label();
    for extra in [&a.author, &a.modified] {
        let extra = limarepdf_core::display_line(extra, 80);
        if !extra.is_empty() {
            tip += &format!(" · {extra}");
        }
    }
    if a.hidden() {
        tip += " · hidden";
    }
    let contents = match a.unread {
        true => TOO_LARGE.to_string(),
        false => limarepdf_core::display_text(&a.contents, 2000),
    };
    if !contents.is_empty() {
        tip += &format!("\n\n{contents}");
    }
    tip
}

fn norm(r: [f32; 4]) -> [f32; 4] {
    [
        r[0].min(r[2]),
        r[1].min(r[3]),
        r[0].max(r[2]),
        r[1].max(r[3]),
    ]
}

/// Whether object `o` covers most of a page of `area` square points, as a scanned page's
/// picture or a background does.
fn covers_most(o: &PageObject, area: f32) -> bool {
    let b = o.bbox;
    (b[2] - b[0]) * (b[3] - b[1]) >= 0.8 * area
}

/// What text typed on a page of `area` square points may run over ([`page_text::overflow`],
/// PB-35), in page points, with what each is: the page's visible things, `objs`, but those
/// `leave` says (by number and object: the text being edited, and what it was already
/// over), invisible text and a background covering most of the page.
fn obstacles_in(
    objs: &[PageObject],
    area: f32,
    leave: impl Fn(usize, &PageObject) -> bool,
) -> Vec<([f32; 4], &'static str)> {
    (objs.iter().enumerate())
        .filter(|(i, o)| !leave(*i, o) && !(o.kind == ObjectKind::Text && o.hidden))
        .filter(|(_, o)| !covers_most(o, area))
        .map(|(_, o)| (o.bbox, page_text::over(o.kind)))
        .collect()
}

/// Whether two boxes meet (touching counts).
fn meet(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// The smallest box holding both.
fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// The word of word `j`'s line among `words` whose middle is nearest `x` across (page
/// points): where Shift+Down or Shift+Up takes a selection's end.
fn across(words: &[PageWord], j: usize, x: f32) -> usize {
    let middle = |w: &PageWord| ((w.bbox[0] + w.bbox[2]) / 2.0 - x).abs();
    let line = words[j].line;
    (0..words.len())
        .filter(|&k| words[k].line == line)
        .min_by(|&a, &b| middle(&words[a]).total_cmp(&middle(&words[b])))
        .unwrap_or(j)
}

fn handle_pos(b: [f32; 4], h: usize) -> (f32, f32) {
    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    match h {
        0 => (b[0], b[1]),
        1 => (cx, b[1]),
        2 => (b[2], b[1]),
        3 => (b[2], cy),
        4 => (b[2], b[3]),
        5 => (cx, b[3]),
        6 => (b[0], b[3]),
        _ => (b[0], cy),
    }
}

/// Where handle `h` of box `b` turned `turn` degrees about its middle is (#238).
fn handle_at((b, turn): ([f32; 4], f32), h: usize) -> (f32, f32) {
    frame::turned(handle_pos(b, h), frame::middle(b), turn)
}

/// The cursor over handle `h` of a box turned `turn` degrees: the resize arrows nearest
/// the way the handle pulls.
fn handle_cursor(h: usize, turn: f32) -> CursorIcon {
    // The way handle h points from the box's middle, in degrees clockwise from the right.
    let way = ((h + 5) % 8) as f32 * 45.0 + turn;
    match (way.rem_euclid(180.0) / 45.0).round() as usize % 4 {
        0 => CursorIcon::ResizeHorizontal,
        1 => CursorIcon::ResizeNwSe,
        2 => CursorIcon::ResizeVertical,
        _ => CursorIcon::ResizeNeSw,
    }
}

/// Whether a turn leaves an object tilted: not a whole number of quarter turns. A tilted
/// object's outline and handles are on its own box, turned; any other's on its box (#238).
fn tilted(turn: f32) -> bool {
    frame::quarter(turn).is_none()
}

/// The box the outline and handles of an object with box `bbox`, own box `own` and turn
/// `turn` are on, and how far that is turned (see [`tilted`]).
fn sides(bbox: [f32; 4], own: [f32; 4], turn: f32) -> ([f32; 4], f32) {
    match tilted(turn) {
        true => (own, turn),
        false => (bbox, 0.0),
    }
}

/// Where page object `o` is for a click: [`sides`].
fn object_sides(o: &PageObject) -> ([f32; 4], f32) {
    sides(o.bbox, o.frame, o.turn)
}

/// Whether `p` is on page object `o`, or within `tol` of it: in its own box when it is
/// tilted, so a click in the empty corners round it goes through (#238), else in its box.
fn on_object(o: &PageObject, p: Pos2, tol: f32) -> bool {
    let (b, turn) = object_sides(o);
    frame::contains(b, turn, (p.x, p.y), tol)
}

/// The area of what [`on_object`] takes as `o`, in square points.
fn object_area(o: &PageObject) -> f32 {
    let (b, _) = object_sides(o);
    (b[2] - b[0]) * (b[3] - b[1])
}

/// Own box `orig` of an object turned `turn` degrees, resized by handle `h` dragged `d` on
/// the page: along its own sides, the opposite side or corner staying where it is on the
/// page; Shift (`keep_aspect`) keeps its proportions from a corner, as [`resize`] does (#238).
fn resize_turned(
    orig: [f32; 4],
    turn: f32,
    h: usize,
    d: (f32, f32),
    keep_aspect: bool,
) -> [f32; 4] {
    let (dx, dy) = frame::turned(d, (0.0, 0.0), -turn);
    let b = resize(orig, h, dx, dy, keep_aspect);
    // Turned about the new middle, everything that kept its place on the own box moves by
    // the same: it is moved back.
    let (was, now) = (frame::middle(orig), frame::middle(b));
    let (x, y) = frame::turned(was, now, turn);
    shifted(b, was.0 - x, was.1 - y)
}

/// Outline box `b` turned `turn` degrees about its middle (page points; `to_screen` puts
/// them on the screen): just outside it when upright, as a selection always was.
fn outline(
    painter: &egui::Painter,
    (b, turn): ([f32; 4], f32),
    to_screen: impl Fn(f32, f32) -> Pos2,
    st: Stroke,
) {
    if turn == 0.0 {
        let r = Rect::from_min_max(to_screen(b[0], b[1]), to_screen(b[2], b[3]));
        painter.rect_stroke(r, 0.0, st, StrokeKind::Outside);
    } else {
        let ring = frame::corners(b, turn).map(|(x, y)| to_screen(x, y));
        painter.add(egui::Shape::closed_line(ring.to_vec(), st));
    }
}

/// The turn an object will have, `deg` degrees clockwise, by the pointer while it is
/// turned by its handle (#238): from 0 to 359, as an inspector's Rotation reads.
fn turn_by_pointer(ctx: &egui::Context, deg: f32) {
    let Some(at) = ctx.pointer_latest_pos() else {
        return;
    };
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("turn-by-pointer"),
    ));
    let text = format!("{}°", (frame::normal(deg).round() as i32).rem_euclid(360));
    let galley = painter.layout_no_wrap(
        text,
        egui::FontId::proportional(13.0),
        Color32::from_gray(20),
    );
    let corner = at + Vec2::new(16.0, 16.0);
    let back = Rect::from_min_size(corner, galley.size()).expand(3.0);
    let edge = Stroke::new(1.0, Color32::from_gray(60));
    painter.rect_filled(back, 3.0, Color32::WHITE.gamma_multiply(0.9));
    painter.rect_stroke(back, 3.0, edge, StrokeKind::Inside);
    painter.galley(corner, galley, Color32::from_gray(20));
}

/// A selected object as it is shown: moved, resized or turned along while it is dragged.
/// The box round it, its own box and its turn (#238).
#[derive(Clone, Copy, Debug)]
struct Shown {
    id: usize,
    bbox: [f32; 4],
    frame: [f32; 4],
    turn: f32,
}

impl Shown {
    /// The box its outline and handles are on ([`sides`]).
    fn sides(&self) -> ([f32; 4], f32) {
        sides(self.bbox, self.frame, self.turn)
    }

    /// Where its own box's top middle is on the page, and its turn handle `gap` points
    /// above it, turned with it (#238), as a drawing's is above its box.
    fn knob(&self, gap: f32) -> (Pos2, Pos2) {
        let (f, c) = (self.frame, frame::middle(self.frame));
        let on = |y: f32| {
            let (x, y) = frame::turned((c.0, y), c, self.turn);
            Pos2::new(x, y)
        };
        (on(f[1]), on(f[1] - gap))
    }
}

fn resize(orig: [f32; 4], h: usize, dx: f32, dy: f32, keep_aspect: bool) -> [f32; 4] {
    let mut b = orig;
    if matches!(h, 0 | 6 | 7) {
        b[0] += dx;
    }
    if matches!(h, 2..=4) {
        b[2] += dx;
    }
    if matches!(h, 0..=2) {
        b[1] += dy;
    }
    if matches!(h, 4..=6) {
        b[3] += dy;
    }
    if keep_aspect && matches!(h, 0 | 2 | 4 | 6) {
        let (ow, oh) = ((orig[2] - orig[0]).max(0.01), (orig[3] - orig[1]).max(0.01));
        let (w, hh) = ((b[2] - b[0]).abs(), (b[3] - b[1]).abs());
        let s = (w / ow).max(hh / oh);
        let (nw, nh) = (ow * s, oh * s);
        match h {
            0 => {
                b[0] = orig[2] - nw;
                b[1] = orig[3] - nh;
            }
            2 => {
                b[2] = orig[0] + nw;
                b[1] = orig[3] - nh;
            }
            4 => {
                b[2] = orig[0] + nw;
                b[3] = orig[1] + nh;
            }
            _ => {
                b[0] = orig[2] - nw;
                b[3] = orig[1] + nh;
            }
        }
    }
    norm(b)
}

impl Editor {
    /// The editor of tab `tab` (its [`crate::tab::Tab::id`]).
    pub fn for_tab(tab: u64) -> Self {
        let scope = egui::Id::unique(("tab", tab));
        let mut ed = Self {
            scope,
            ..Self::default()
        };
        ed.form.scope = scope;
        ed
    }

    /// What the ids of the tab's text boxes are made from: each is this with what the box
    /// edits.
    pub fn scope(&self) -> egui::Id {
        self.scope
    }

    /// The text box of the note or text box being typed.
    pub fn writing_id(&self) -> Option<egui::Id> {
        let w = self.writing.as_ref()?;
        let kind = if w.note { "note-text" } else { "box-text" };
        Some(self.scope.with((kind, w.page, w.id)))
    }

    /// The text box of the typing open on the page: new text, a line being edited, or a
    /// note or text box.
    pub fn typing_id(&self) -> Option<egui::Id> {
        if let Some(a) = &self.adding {
            return Some(a.id());
        }
        if let Some(le) = &self.line_edit {
            return Some(line_edit_id(self.scope, le.page));
        }
        if let Some(pe) = &self.para {
            return Some(para_id(self.scope, pe.page));
        }
        self.writing_id()
    }

    /// Whether `id` is the box of a new note or text box being typed, which every new one
    /// on its page shares.
    pub fn new_box(&self, id: egui::Id) -> bool {
        self.writing.as_ref().is_some_and(|w| w.id.is_none()) && self.writing_id() == Some(id)
    }

    /// What Ctrl+Z and Ctrl+Y can take back and redo in the typing on the page whose box
    /// `id` has the keyboard: new text, a line or a paragraph being edited, which keep
    /// their own history (a paragraph's frame's handles share it). `None` for any other box.
    pub fn typing_history(&self, id: egui::Id) -> Option<(bool, bool)> {
        let ours = |pe: &ParaEdit| {
            let box_id = para_id(self.scope, pe.page);
            let edge = |s: usize| page_text::edge_id(box_id, s) == id;
            box_id == id || edge(0) || edge(1)
        };
        let history = match (&self.adding, &self.line_edit) {
            (Some(a), _) if a.id() == id => a.history(),
            (_, Some(le)) if line_edit_id(self.scope, le.page) == id => {
                &self.insp.as_ref()?.history
            }
            _ => match self.para.as_ref() {
                Some(pe) if ours(pe) => &pe.history,
                _ => return None,
            },
        };
        Some((history.can_undo(), history.can_redo()))
    }

    /// The text being typed takes the keyboard back once the pointer is let go: Copy or
    /// Paste in the band, clicked while typing.
    pub fn refocus_typing(&mut self) {
        if let Some(a) = self.adding.as_mut() {
            a.refocus = true;
        }
        if let Some(le) = self.line_edit.as_mut() {
            le.refocus = true;
        }
        if let Some(pe) = self.para.as_mut() {
            pe.refocus = true;
        }
        if let Some(w) = self.writing.as_mut() {
            w.refocus = true;
        }
    }

    /// Forget cached object lists (after any change to the document).
    pub fn invalidate(&mut self) {
        self.objs.clear();
        self.unavailable.clear();
        self.line_fonts.clear();
        self.drag = None;
        self.draw = None;
        self.marquee = None;
        self.insp = None;
        self.group = None;
        self.chosen = None;
        self.line_edit = None;
        self.para = None;
        self.blocks.clear();
        self.words.clear();
        self.selection.clear_words();
        self.text_drag = false;
        self.links.clear();
        self.link_drag = None;
        self.form.invalidate();
        // Read again from the field, whose name may be what was typed.
        self.field_sel.clear();
        self.field_insp = None;
        self.fields_insp = None;
        self.annots.clear();
        self.annot_insp = None;
        self.ink = None;
    }

    /// The links on `page`, read once until the document changes.
    pub fn page_links(&mut self, pdf: &limarepdf_core::Pdf, page: usize) -> &[Link] {
        self.links
            .entry(page)
            .or_insert_with(|| pdf.page_links(page).unwrap_or_default())
    }

    /// The selected link, as last read from its page.
    pub fn selected_link(&self) -> Option<&Link> {
        let (page, id) = self.selection.link()?;
        self.links.get(&page)?.iter().find(|l| l.id == id)
    }

    /// The annotations on `page`, read once until the document changes.
    pub fn annots(&mut self, pdf: &limarepdf_core::Pdf, page: usize) -> &[Annot] {
        self.annots
            .entry(page)
            .or_insert_with(|| pdf.page_annotations(page).unwrap_or_default())
    }

    /// The topmost shown annotation under `p` (page points): over one of its lines for
    /// markup, near its strokes for lines, drawings and polylines, inside a polygon's shape or
    /// near its sides (a cloud's bumps too, #243), in a callout's box or near its line, inside
    /// a tilted rectangle's or ellipse's own box (#247), else inside its box.
    fn annot_at(&mut self, pdf: &limarepdf_core::Pdf, page: usize, p: Pos2) -> Option<&Annot> {
        let inside = |b: &[f32; 4]| p.x >= b[0] && p.x <= b[2] && p.y >= b[1] && p.y <= b[3];
        let zoom = self.zoom;
        self.annots(pdf, page).iter().rev().find(|a| {
            let bumps = if a.cloud() { CLOUD_RADIUS } else { 0.0 };
            let reach = 4.0 / zoom + a.shape.map_or(0.0, |s| s.width / 2.0) + bumps;
            let near = |s: &Vec<(f32, f32)>| match s[..] {
                [q] => p.distance(Pos2::new(q.0, q.1)) <= reach,
                _ => s.windows(2).any(|w| seg_dist(p, w[0], w[1]) <= reach),
            };
            let ring = (a.paths.first()).filter(|s| a.kind == AnnotKind::Polygon && s.len() >= 3);
            let on_side = |(_, q, r): (usize, Pos2, Pos2)| p.distance(nearest_on(p, q, r)) <= reach;
            a.on_page()
                && if let Some(s) = ring {
                    in_polygon(p, s) || poly_sides(s, true).any(on_side)
                } else if !a.paths.is_empty() {
                    a.paths.iter().filter(|s| !s.is_empty()).any(near)
                } else if let Some(c) = &a.callout {
                    // In a callout's box, or near its line (#243).
                    inside(&annot_sides(a).0) || near(&c.line)
                } else if tilted(a.turn) {
                    // A tilted rectangle or ellipse: in its own box (#247).
                    frame::contains(a.frame, a.turn, (p.x, p.y), 0.0)
                } else if a.quads.is_empty() {
                    inside(&shown_box(a.kind == AnnotKind::Note, a.bbox, zoom))
                } else {
                    a.quads.iter().any(inside)
                }
        })
    }

    /// Start typing a note or text box, finishing one already open first.
    fn start_writing(&mut self, w: Writing) {
        self.finish_writing();
        self.selection.clear_annot();
        self.writing = Some(w);
    }

    /// Open the selected note or text box for typing.
    pub fn write_selected(&mut self) {
        let Some(a) = self.selected_annot().filter(|a| writable(a)).cloned() else {
            return;
        };
        self.finish_writing();
        self.writing = Some(Writing {
            id: Some(a.id),
            text: a.contents.clone(),
            original: a.contents,
            border: a.text_style.map_or(0.0, |s| s.border),
            align: a.text_style.map_or(TextAlign::Left, |s| s.align),
            ..Writing::new(
                a.page,
                a.kind == AnnotKind::Note,
                a.bbox,
                a.text_style.map_or(12.0, |s| s.size),
            )
        });
    }

    /// Keep what was typed: a new note or text box with some text, or changed text.
    pub fn finish_writing(&mut self) {
        self.keep_later(Typed::Writing);
    }

    /// Keep the new text being typed, if any: added as one undo step.
    pub fn finish_adding(&mut self) {
        self.keep_later(Typed::Text);
    }

    /// Queue the change that keeps `piece` and stop typing it, as clicking away does.
    /// Returns what was being typed, for [`Self::put_back`] if the change fails or
    /// [`Self::done`] once it is made; `None` when there was nothing to keep (a new note
    /// or text left empty goes).
    pub fn keep(&mut self, piece: Typed) -> Option<Held> {
        // What an input method was still composing is taken as committed (PB-54).
        let left = match piece {
            Typed::Text => self.adding.as_mut().and_then(PageText::commit_composition),
            Typed::Writing => self.writing.as_mut().and_then(Writing::commit_composition),
            Typed::Object => {
                let key = self.insp.as_ref().map(|i| i.key);
                let o = key.and_then(|(p, id)| self.objs.get(&p)?.get(id));
                let hidden = o.is_some_and(|o| o.hidden);
                match (self.line_edit.as_mut(), self.insp.as_mut()) {
                    (Some(le), Some(insp)) => commit_line_composition(le, insp, hidden),
                    _ => None,
                }
            }
            Typed::Paragraph => self.para.as_mut().and_then(paragraph::commit_composition),
            _ => None,
        };
        if self.left_composing.is_none() {
            self.left_composing = left;
        }
        let (action, held) = match piece {
            Typed::Text => {
                let a = self.adding.take().filter(PageText::has_text)?;
                let add = Action::AddText(a.page, a.at, Box::new(a.text.clone()), a.align);
                (add, Kept::Text(Box::new(a)))
            }
            Typed::Writing => {
                let w = self.writing.take().filter(Writing::changed)?;
                let (r, text) = (w.rect, w.text.clone());
                let a = match (w.id, w.callout) {
                    (Some(id), _) => Action::AnnotText(w.page, id, text),
                    (None, _) if w.note => {
                        Action::AddNote(w.page, ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0), text)
                    }
                    (None, Some(point)) => Action::AddCallout(w.page, point, r, text),
                    (None, None) => Action::AddTextBox(w.page, r, text),
                };
                (a, Kept::Writing(w))
            }
            Typed::Object => {
                let a = self.insp_change()?;
                let held = (self.insp.take()?, self.line_edit.take());
                (a, Kept::Object(Box::new(held)))
            }
            Typed::Paragraph => {
                let a = self.para_change()?;
                (a, Kept::Paragraph(Box::new(self.para.take()?)))
            }
            Typed::Field => {
                let mut acts = Vec::new();
                let original = self.form.commit_typing(&mut acts)?;
                (acts.pop()?, Kept::Field(original))
            }
            Typed::Comment => (self.annot_changes()?, Kept::Comment),
            // One draft at a time: one that can't be added is put back alone.
            Typed::Reply => {
                let id = *self.drafts.iter().find(|(_, d)| d.ready())?.0;
                let d = self.drafts.remove(&id)?;
                let a = Action::Reply(d.page?, id, d.text.clone());
                (a, Kept::Reply(id, d))
            }
            Typed::Words => {
                let c = self.chosen.take_if(|c| c.changed())?;
                let restyle = Action::Restyle(c.changes(), c.left);
                (restyle, Kept::Words(Box::new(c)))
            }
            Typed::Objects => {
                let g = self.group.take_if(|g| g.change().is_some())?;
                (g.change()?, Kept::Objects(Box::new(g)))
            }
            Typed::FieldProps => {
                let (key, was) = self.props_kept_over()?;
                (self.take_props_change()?, Kept::FieldProps(key, was))
            }
        };
        self.actions.push(action);
        Some(Held(held))
    }

    /// Go on typing what [`Self::keep`] took, its change not made.
    pub fn put_back(&mut self, held: Held) {
        match held.0 {
            Kept::Text(a) => self.adding = Some(*a),
            Kept::Writing(w) => self.writing = Some(w),
            Kept::Object(o) => {
                let (insp, line) = *o;
                // Selected again, should a click have selected something else meanwhile.
                if self.sel() != Some(insp.key) {
                    self.select_object(insp.key.0, insp.key.1);
                }
                (self.insp, self.line_edit) = (Some(insp), line);
            }
            Kept::Paragraph(pe) => {
                if self.sel() != Some((pe.page, pe.line)) {
                    self.select_object(pe.page, pe.line);
                }
                self.para = Some(*pe);
            }
            Kept::Field(original) => self.form.uncommit(original),
            Kept::Comment => {}
            Kept::Reply(id, d) => {
                self.drafts.insert(id, d);
            }
            Kept::Words(c) => self.chosen = Some(*c),
            Kept::Objects(g) => self.group = Some(*g),
            Kept::FieldProps(key, was) => self.props_put_back(key, *was),
        }
    }

    /// What [`Self::keep`] took is in the document now.
    pub fn done(&mut self, held: Held) {
        self.carry_on(&held);
    }

    /// The next new text carries on in the style this one ended in, as typing would, aligned
    /// as it was.
    fn carry_on(&mut self, held: &Held) {
        if let Kept::Text(a) = &held.0 {
            let end = page_text::Look::of(a.text.end_style());
            (self.tfont, self.tsize, self.tcolor) = (end.font, end.size, end.color);
            self.tlines = crate::font_list::Lines {
                underline: end.underline,
                strike: end.strike,
            };
            self.talign = a.align;
        }
    }

    /// [`Self::keep`], as clicking away keeps typing: what it took is held until its change
    /// is made ([`Self::settle_kept`]). Typing put back after its change failed, ended again
    /// unchanged, isn't tried again: it is left out, and the tab says so.
    fn keep_later(&mut self, piece: Typed) {
        if self.refused_again(piece) {
            match piece {
                Typed::Text => self.adding = None,
                Typed::Writing => self.writing = None,
                Typed::Paragraph => self.para = None,
                _ => (self.insp, self.line_edit) = (None, None),
            }
            self.not_kept = None;
            self.left_out = true;
            return;
        }
        if let Some(held) = self.keep(piece) {
            // New text started next, in this frame, carries on in this one's style.
            self.carry_on(&held);
            self.not_kept = None;
            self.later.push((self.actions.len() - 1, held));
        }
    }

    /// Whether `piece` is typing put back after its change failed, unchanged since.
    fn refused_again(&self, piece: Typed) -> bool {
        match (&self.not_kept, piece) {
            (Some(NotKept::Text(t, at, align)), Typed::Text) => {
                let same = |a: &PageText| a.text.same_as(t) && a.at == *at && a.align == *align;
                self.adding.as_ref().is_some_and(same)
            }
            (Some(NotKept::Writing(t, style)), Typed::Writing) => {
                let same = |w: &Writing| w.text == *t && added_with(w, self.box_style) == *style;
                self.writing.as_ref().is_some_and(same)
            }
            (Some(NotKept::Object(key, t, look)), Typed::Object) => {
                let same = |i: &Insp| i.key == *key && i.text.same_as(t) && i.look().same_as(look);
                self.insp.as_ref().is_some_and(same)
            }
            (Some(NotKept::Paragraph(key, t, frame)), Typed::Paragraph) => {
                let same = |p: &ParaEdit| {
                    (p.page, p.line) == *key && p.text.same_as(t) && (p.edges, p.align) == *frame
                };
                self.para.as_ref().is_some_and(same)
            }
            _ => false,
        }
    }

    /// After the tab made the changes [`Self::keep_later`] queued: typing whose change was
    /// made is done with; typing whose change failed (`failed`: the change's place in the
    /// actions as queued, and whether a change after it was made) goes back to be typed on,
    /// given the keyboard, unless the document changed since, when its place may be
    /// another's: then it is left out.
    pub fn settle_kept(&mut self, failed: &[(usize, bool)]) {
        for (at, held) in std::mem::take(&mut self.later) {
            match failed.iter().find(|(f, _)| *f == at) {
                None => self.done(held),
                Some((_, false)) => {
                    self.not_kept = NotKept::of(&held, self.box_style);
                    self.put_back(held);
                    self.refocus_typing();
                }
                Some((_, true)) => self.left_out = true,
            }
        }
    }

    /// How new text is set, from the inspector.
    pub fn new_look(&self) -> page_text::Look {
        page_text::Look {
            font: self.tfont,
            size: self.tsize,
            color: self.tcolor,
            underline: self.tlines.underline,
            strike: self.tlines.strike,
        }
    }

    /// Whether something typed isn't in the document yet: new text, a note or text box
    /// being typed on the page, a form field being typed in, the selected comment's
    /// changes in the inspector, a draft reply to a comment, the selected words' or
    /// objects' look changed in the inspector, or the selected form field's name typed there.
    /// Saving keeps it first, and closing asks, as for unsaved changes.
    pub fn pending(&self) -> bool {
        self.adding.as_ref().is_some_and(PageText::has_text)
            || self.writing.as_ref().is_some_and(Writing::changed)
            || self.form.typing()
            || self.annot_changes().is_some()
            || self.drafts.values().any(Draft::ready)
            || self.insp_change().is_some()
            || self.para_change().is_some()
            || self.chosen.as_ref().is_some_and(Chosen::changed)
            || self.group.as_ref().is_some_and(|g| g.change().is_some())
            || self.typed_props().is_some()
    }

    /// The selected comment's changes in the inspector, as the change that applies them.
    fn annot_changes(&self) -> Option<Action> {
        let (id, e) = self.annot_insp.as_ref()?;
        let a = self
            .selected_annot()
            .filter(|a| a.id == *id && !a.locked())?;
        (!e.same_as(&AnnotEdit::of(a))).then(|| Action::SetAnnot(a.page, a.id, e.clone()))
    }

    /// The selected object's changes in the inspector, or typed over its line on the page,
    /// that aren't in the document yet, as the change that makes them.
    fn insp_change(&self) -> Option<Action> {
        let insp = self.insp.as_ref()?;
        let (page, id) = insp.key;
        let obj = self.objs.get(&page)?.get(id)?;
        match obj.kind {
            ObjectKind::Text => {
                let te = text_change(&insp.text, obj);
                let words_only = !insp.text.restyled();
                let decos = insp.text.decorations();
                (!insp.text.same_as(&insp.orig))
                    .then_some(Action::EditText(page, id, te, decos, words_only))
            }
            ObjectKind::Path => {
                let was = Insp::of(insp.key, obj);
                let same = (insp.fill_on, insp.stroke_on) == (was.fill_on, was.stroke_on)
                    && same_color(insp.fill, was.fill)
                    && same_color(insp.stroke, was.stroke)
                    && (insp.width - was.width).abs() < 0.005;
                let st = PathStyle {
                    fill: insp.fill_on.then_some(insp.fill),
                    stroke: insp.stroke_on.then_some(insp.stroke),
                    line_width: insp.width,
                };
                (!same).then_some(Action::PathStyle(page, vec![(id, st)]))
            }
            _ => None,
        }
    }

    /// Keep the selected object's changes (see [`Self::insp_change`]) as one undo step. The
    /// working copy starts again from the object.
    fn commit_insp(&mut self) {
        self.keep_later(Typed::Object);
    }

    /// Stop editing the line on the page, keeping what was typed. With the arrow, or once
    /// made movable (Move or resize text), the line stays selected; with another tool it
    /// isn't left selected, as a word processor leaves no selection behind, so the inspector
    /// goes back to what it showed before.
    fn end_line_edit(&mut self) {
        let Some(line) = self.line_edit.as_ref().map(|le| (le.page, le.id)) else {
            return;
        };
        // Kept with what was typed, to come back with it if the change fails.
        self.commit_insp();
        self.line_edit = None;
        // Checking uncertain words stops as the word's line closes, but at Enter, which
        // goes on (#353); the word keeps its mark unless what was typed changed it.
        self.check = self.check.filter(|c| !c.open);
        let line = Some(line);
        if self.tool != Tool::Select && !self.selection.loose() && self.sel() == line {
            self.selection.clear_object();
        }
    }

    /// Edit a line of page text on the page, with `pick` selected.
    fn start_line_edit(&mut self, page: usize, id: usize, pick: Pick) {
        // One of several selected: it alone, as a word processor edits one at a time. A
        // line already selected alone stays as it is (movable with the read tool, say).
        if self.sel() != Some((page, id)) {
            self.select_object(page, id);
        }
        self.sync_insp();
        self.cover = None;
        // A word whose line closed otherwise is no longer being checked (#353).
        self.check = self.check.filter(|c| !c.open);
        self.line_edit = Some(LineEdit {
            page,
            id,
            pick,
            fresh: true,
            refocus: false,
            refused: page_text::Refused::default(),
            area: Rect::NOTHING,
            typed: Vec::new(),
            park: false,
            composing: None,
            caret_at: None,
        });
    }

    /// The line of page text to edit for the words selected with the read tool, and what of
    /// it to select: the line where the selection's moving end is (else the last that can
    /// change), its selected characters selected; and whether all the words are in it.
    /// `None` when none of their lines can change (invisible text, a group, vertical
    /// writing).
    fn words_line(&mut self, pdf: &limarepdf_core::Pdf) -> Option<(usize, usize, Pick, bool)> {
        let Selection::Words { end, .. } = self.selection else {
            return None;
        };
        self.sync_chosen(pdf);
        let c = self.chosen.as_ref()?;
        let at = (self.words.get(&end.0))
            .and_then(|w| w.get(end.1))
            .and_then(|w| w.object);
        let (page, id) = (at.map(|id| (end.0, id)))
            .filter(|&(p, id)| c.selected_in(p, id).is_some())
            .or_else(|| c.line_ids().last())?;
        let (a, b) = c.selected_in(page, id)?;
        Some((page, id, Pick::Chars(a, b), c.one_line()))
    }

    /// Edit the line of the words selected with the read tool on the page, with them
    /// selected there (Edit text; across lines, the line where the selection ends, its part
    /// selected). Whether there was such a line.
    pub fn edit_words(&mut self, pdf: &limarepdf_core::Pdf) -> bool {
        let Some((page, id, pick, one)) = self.words_line(pdf) else {
            return false;
        };
        if self.words_paragraph(pdf, !one) {
            return true;
        }
        self.start_text_edit(pdf, page, id, pick);
        true
    }

    /// Text `typed` or pasted (its events, an input method's among them) with no text box
    /// having the keyboard: over the words selected with the read tool in one line, as a
    /// word processor types over a selection, their line opens on the page and it goes in
    /// their place, an input method's first composition too (the input method is on while
    /// words are selected: [`Self::input_method_at_words`]); into a line just opened, before
    /// it has the keyboard, it goes there. Across lines of one paragraph (one LimarePDF is
    /// sure of, or with paragraph editing on) the paragraph opens with it there; across
    /// paragraphs nothing is typed, and a note at the selection's end says why. Whether it
    /// was taken.
    pub fn type_over(
        &mut self,
        ctx: &egui::Context,
        pdf: &limarepdf_core::Pdf,
        typed: Vec<egui::Event>,
    ) -> bool {
        if let Some(le) = self.line_edit.as_mut().filter(|le| le.fresh) {
            le.typed.extend(typed);
            return true;
        }
        if let Some(pe) = self.para.as_mut().filter(|pe| pe.fresh) {
            pe.typed.extend(typed);
            return true;
        }
        // An input method's empty composition (one ended, or the method turned on) types
        // nothing.
        let something = typed.iter().any(|e| match e {
            egui::Event::Ime(egui::ImeEvent::Preedit { text, .. })
            | egui::Event::Ime(egui::ImeEvent::Commit(text)) => !text.is_empty(),
            _ => true,
        });
        let words =
            self.selection.words().is_some() && matches!(self.tool, Tool::Read | Tool::Text);
        if !words || !something {
            return false;
        }
        match self.words_line(pdf) {
            Some((page, id, pick, true)) => {
                self.start_text_edit(pdf, page, id, pick);
                if let Some(le) = self.line_edit.as_mut() {
                    le.typed = typed;
                } else if let Some(pe) = self.para.as_mut() {
                    pe.typed = typed;
                }
            }
            // Across lines of one paragraph, it is typed over there (Q3 of stage 3's plan:
            // a block LimarePDF is sure of, or switched to Paragraph).
            Some((.., false)) if self.words_paragraph(pdf, true) => {
                if let Some(pe) = self.para.as_mut() {
                    pe.typed = typed;
                }
            }
            Some((.., false)) => {
                let note = "Type over words within one paragraph.";
                self.words_note.mark(ctx, note.into());
            }
            None => {
                if let Some(said) = self.chosen.as_ref().and_then(|c| c.left.said()) {
                    self.words_note.mark(ctx, said);
                }
            }
        }
        true
    }

    /// What to select of line `id`'s text when it is double-clicked at `p`: the word
    /// there, found among the page's `words` on the line, or around where `p` falls on the
    /// line when they don't match its text.
    fn word_pick(&self, page: usize, id: usize, p: Pos2, words: &[PageWord]) -> Pick {
        let Some(o) = self.objs.get(&page).and_then(|v| v.get(id)) else {
            return Pick::Chars(0, 0);
        };
        let text = o.text.as_deref().unwrap_or("");
        let b = o.bbox;
        let mut on: Vec<&PageWord> = words
            .iter()
            .filter(|w| {
                let (x, y) = ((w.bbox[0] + w.bbox[2]) / 2.0, (w.bbox[1] + w.bbox[3]) / 2.0);
                x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3]
            })
            .collect();
        on.sort_by(|v, w| v.bbox[0].total_cmp(&w.bbox[0]));
        let spans = word_spans(text);
        if !o.upright {
            // A turned line's words don't run left to right on the page: in the order they
            // run along the line, the word under `p`.
            let (dx, dy) = o.dir.unwrap_or((1.0, 0.0));
            let along = |w: &PageWord| {
                let b = w.bbox;
                (b[0] + b[2]) / 2.0 * dx + (b[1] + b[3]) / 2.0 * dy
            };
            on.sort_by(|v, w| along(v).total_cmp(&along(w)));
            let inside = |w: &&PageWord| {
                let b = w.bbox;
                p.x >= b[0] && p.x <= b[2] && p.y >= b[1] && p.y <= b[3]
            };
            let under = on.iter().position(inside);
            return match under.filter(|_| on.len() == spans.len()) {
                Some(j) => Pick::Chars(spans[j].0, spans[j].1),
                None => Pick::At(p, true),
            };
        }
        let under = on.iter().position(|w| p.x >= w.bbox[0] && p.x <= w.bbox[2]);
        match under.filter(|_| on.len() == spans.len()) {
            Some(j) => Pick::Chars(spans[j].0, spans[j].1),
            None => Pick::At(p, true),
        }
    }

    /// Whether a line of page text is being edited, or new text, a note or a text box
    /// typed, on the page.
    pub fn typing_on_page(&self) -> bool {
        self.line_edit.is_some()
            || self.para.is_some()
            || self.adding.is_some()
            || self.writing.is_some()
    }

    /// The line being edited drawn in place, or the paragraph being edited, as its page
    /// and the box to hide (page points): the tab finds the colour around it for
    /// [`Self::cover`].
    pub fn cover_wanted(&self) -> Option<(usize, [f32; 4])> {
        if let Some(pe) = &self.para {
            let b = (pe.block.lines.iter()).map(|l| l.bbox).reduce(union)?;
            return Some((pe.page, b));
        }
        let le = self.line_edit.as_ref()?;
        let o = self.objs.get(&le.page)?.get(le.id)?;
        drawn_in_place(o).then(|| (le.page, cover_box(o)))
    }

    /// The text being edited in place, for the tab to draw the page without it (ENH-21): its
    /// page, its objects, and the box the editor hides (page points), which the drawing
    /// covers.
    pub fn backdrop_wanted(&self) -> Option<(usize, Vec<usize>, [f32; 4])> {
        if let Some(pe) = &self.para {
            let b = paragraph::covers(&pe.block).into_iter().reduce(union)?;
            return Some((pe.page, pe.block.pieces().collect(), b));
        }
        let le = self.line_edit.as_ref()?;
        let o = self.objs.get(&le.page)?.get(le.id)?;
        drawn_in_place(o).then(|| (le.page, vec![le.id], cover_box(o)))
    }

    /// What hides the text being edited on the screen, `to_screen` placing page points
    /// there: the page drawn without it once that has come, else the colour around it.
    fn hiding(&self, to_screen: impl Fn(f32, f32) -> Pos2) -> Option<page_text::Cover> {
        let page = self.backdrop.map(|(tex, b)| {
            page_text::Cover::Page(
                tex,
                Rect::from_min_max(to_screen(b[0], b[1]), to_screen(b[2], b[3])),
            )
        });
        page.or(self.cover.map(page_text::Cover::Flat))
    }

    /// What text typed on `page` (drawn at `r`, `k` pixels per point) may run over, on the
    /// screen, with what each is ([`page_text::overflow`], PB-35): [`obstacles_in`] the
    /// page's objects.
    fn obstacles(
        &self,
        page: usize,
        r: Rect,
        k: f32,
        leave: impl Fn(usize, &PageObject) -> bool,
    ) -> Vec<(Rect, &'static str)> {
        let at = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
        let area = (r.width() / k) * (r.height() / k);
        let objs = self.objs.get(&page).map_or(&[][..], |v| &v[..]);
        (obstacles_in(objs, area, leave).into_iter())
            .map(|(b, what)| (Rect::from_min_max(at(b[0], b[1]), at(b[2], b[3])), what))
            .collect()
    }

    /// The new text being typed on `page` (drawn at `r`, `k` pixels per point). Esc, Tab
    /// or scrolling it out of view keeps it. Returns true when the page should not take
    /// the pointer this frame: it is over the text, or the editor just opened or closed.
    fn adding_ui(&mut self, ui: &mut egui::Ui, page: usize, r: Rect, k: f32) -> bool {
        let accent = ui.visuals().selection.stroke.color;
        let settled = settled(ui.ctx());
        let adding = self.adding.as_ref().filter(|a| a.page == page);
        let Some(at) = adding.map(|a| a.at) else {
            return false;
        };
        // What it may run over: not a picture or shape where its first line starts, as it
        // is now (the user's answer, Q3: text put on a coloured box); other text always.
        let start = [at.0, at.1 - 1.0, at.0 + 1.0, at.1];
        let on_start = |o: &PageObject| o.kind != ObjectKind::Text && meet(o.bbox, start);
        let others = self.obstacles(page, r, k, |_, o| on_start(o));
        let Some(a) = self.adding.as_mut() else {
            return false;
        };
        let lang = self.lang.as_deref();
        let shown = a.ui(ui, r, k, self.page_colours, accent, settled, lang, &others);
        self.typing_box = Some(shown.edit);
        if self.left_composing.is_none() {
            self.left_composing = shown.left;
        }
        if shown.done {
            // Under a dialog (a change's failure said, say) it waits, open, for it to close.
            if crate::dialogs::any_open(ui.ctx()) {
                a.refocus = true;
            } else {
                self.finish_adding();
            }
        }
        shown.over
    }

    /// Where ↓ or ↑, pressed in recognised (invisible) line `o`, number `id` on `page`,
    /// being edited, goes on to, as in a word processor: the nearest recognised line below
    /// or above that runs alongside it, at the caret's place along it (page points). The
    /// key is taken. `None` when neither is pressed there, or there is no such line, and
    /// the editor has the key.
    fn next_recognised(
        &mut self,
        ctx: &egui::Context,
        page: usize,
        id: usize,
        o: &PageObject,
    ) -> Option<Pos2> {
        let le = self.line_edit.as_ref()?;
        let focused = ctx.memory(|m| m.has_focus(line_edit_id(self.scope, page)));
        if !o.hidden || le.fresh || le.composing.is_some() || !le.typed.is_empty() || !focused {
            return None;
        }
        let (down, up) = ctx.input(|i| {
            let plain = i.modifiers.is_none();
            let pressed = |k| plain && i.key_pressed(k);
            (pressed(egui::Key::ArrowDown), pressed(egui::Key::ArrowUp))
        });
        let (key, sign) = match (down, up) {
            (true, false) => (egui::Key::ArrowDown, 1.0),
            (false, true) => (egui::Key::ArrowUp, -1.0),
            _ => return None,
        };
        // Along the line and across it, down the page for an upright line.
        let (dx, dy) = o.dir.unwrap_or((1.0, 0.0));
        let along = |x: f32, y: f32| x * dx + y * dy;
        let across = |x: f32, y: f32| y * dx - x * dy;
        let span = |b: [f32; 4], f: &dyn Fn(f32, f32) -> f32| {
            let v = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].map(|(x, y)| f(x, y));
            let lo = v.iter().copied().fold(f32::MAX, f32::min);
            (lo, v.iter().copied().fold(f32::MIN, f32::max))
        };
        let (a0, a1) = span(o.bbox, &along);
        let (c0, c1) = span(o.bbox, &across);
        let (mid, half) = ((c0 + c1) / 2.0, (c1 - c0) / 2.0);
        // The caret's place along the line, where it was last drawn.
        let caret = le.caret_at.map(|(p, _)| along(p.x, p.y)).or_else(|| {
            let (x, y) = o.baseline?;
            let i = page_text::selection(ctx, line_edit_id(self.scope, page))?.1;
            Some(along(x, y) + o.stops.get(i)?)
        });
        let objs = self.objs.get(&page)?;
        let lines: Vec<_> = (objs.iter().enumerate())
            .filter(|&(i, l)| i != id && l.hidden && l.kind == ObjectKind::Text)
            .filter(|(_, l)| l.text.as_deref().is_some_and(|t| !t.is_empty()))
            .filter(|(_, l)| {
                let (ex, ey) = l.dir.unwrap_or((1.0, 0.0));
                ex * dx + ey * dy > 0.99
            })
            .filter_map(|(_, l)| {
                let (b0, b1) = span(l.bbox, &along);
                let (d0, d1) = span(l.bbox, &across);
                let gap = sign * ((d0 + d1) / 2.0 - mid);
                (gap > half && b0 < a1 && b1 > a0).then_some((gap, l))
            })
            .collect();
        let nearest = lines.iter().map(|l| l.0).fold(f32::MAX, f32::min);
        // Of the lines in the nearest row, the one nearest the caret.
        let off = |l: &PageObject| {
            let (b0, b1) = span(l.bbox, &along);
            caret.map_or(0.0, |t| (b0 - t).max(t - b1).max(0.0))
        };
        let (_, l) = (lines.iter())
            .filter(|(gap, _)| *gap < nearest + half)
            .min_by(|a, b| off(a.1).total_cmp(&off(b.1)))?;
        ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        let b = l.bbox;
        let centre = Pos2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let (b0, b1) = span(b, &along);
        let inset = ((b1 - b0) / 2.0).min(0.5);
        let t = caret.map_or(b0, |t| t.clamp(b0 + inset, b1 - inset));
        let by = t - along(centre.x, centre.y);
        Some(centre + Vec2::new(dx, dy) * by)
    }

    /// The line of page text being edited on `page` (drawn at `r`, `k` pixels per point):
    /// drawn as it will be written, in the font core will write it in, over the line,
    /// which is hidden underneath; recognised (invisible) text in blue over the print it
    /// was read from, stretched along the line as it is written; a line turned a quarter
    /// turn or more along it, turned with it; a tilted line in a plain box. Esc, Enter, Tab
    /// or clicking away keeps the change, and on recognised text ↓ and ↑ go on to the line
    /// below or above. Returns true when the page should not take the pointer this frame:
    /// it is over the editor, or the editor just opened or closed.
    fn line_edit_ui(&mut self, ui: &mut egui::Ui, page: usize, r: Rect, k: f32) -> bool {
        if self.line_edit.as_ref().is_none_or(|l| l.page != page) {
            return false;
        }
        self.sync_insp();
        let Some(key) = self.line_edit.as_ref().map(|l| (l.page, l.id)) else {
            return false;
        };
        let o = self.objs.get(&page).and_then(|v| v.get(key.1)).cloned();
        let ok = self.sel() == Some(key) && self.insp.as_ref().is_some_and(|i| i.key == key);
        let (Some(o), true) = (o, ok) else {
            self.line_edit = None;
            return false;
        };
        let to_screen = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
        // What typing may run over (PB-35): the page's other visible things the line as it
        // was didn't overlap.
        let others = self.obstacles(page, r, k, |i, l| i == key.1 || meet(l.bbox, o.bbox));
        let hide = self.hiding(to_screen);
        if let Some(at) = self.next_recognised(ui.ctx(), page, key.1, &o) {
            // What was typed is kept, and the line there opens once it is in: the lines'
            // numbers change as it is written.
            self.then = Some(Then::Line(page, at, None));
            self.end_line_edit();
            return true;
        }
        let (Some(le), Some(insp)) = (self.line_edit.as_mut(), self.insp.as_mut()) else {
            return false;
        };
        let ctx = ui.ctx().clone();
        let id = line_edit_id(self.scope, page);
        let drawn = on_its_line(&o);
        let typed_over = ctx.memory(|m| m.has_focus(id)) && !le.typed.is_empty();
        if typed_over {
            // Typed as it opened, over what it selected: before the keys since, as typed.
            let typed = std::mem::take(&mut le.typed);
            ctx.input_mut(|i| {
                i.events.splice(0..0, typed);
            });
        }
        if ctx.memory(|m| m.has_focus(id)) {
            // Before the editor sees the keys: what can't be written in the font it goes
            // into isn't typed, and Ctrl+B and Ctrl+I switch what is selected, as the
            // inspector's buttons do. Hidden (OCR) text is written in Helvetica.
            let sel = selection(&ctx, id).unwrap_or((0, 0));
            let font = if o.hidden {
                FontChoice::default()
            } else {
                insp.text.typing_font(sel)
            };
            let t = page_text::take_typing(ui, true, !o.hidden, font);
            page_text::undo_redo(&ctx, id, &t, &mut insp.history, &mut insp.text);
            page_text::switch_styles(&ctx, &t, &mut insp.text, sel, font, &mut le.refused);
            if let Some(c) = t.refused {
                le.refused.mark(&ctx, page_text::note(&c).to_string());
            }
        }
        let b = o.bbox;
        let mut typed = insp.text.text().to_string();
        crate::spell::apply(&ctx, id, &mut typed);
        let mode = self.page_colours;
        // The text as egui has it this frame, in parts at `k` pixels per point, coloured
        // by `color`.
        let fonts = insp.fonts.as_deref().unwrap_or(&[]);
        let lang = self.lang.as_deref();
        let runs = |t: &str, k: f32, color: &dyn Fn([f32; 3]) -> Color32| {
            let text = insp.text.preview(t);
            page_text::runs(&ctx, &drawn_pieces(&o, fonts, &text), k, color, lang)
        };
        let blue = recognised_blue(mode);
        // Drawn on its line, turned as it is about its baseline's start.
        let (x, y) = o.baseline.unwrap_or((b[0], b[3]));
        let turn = page_text::Turn(o.quarter_turns.unwrap_or(0));
        let origin = to_screen(x, y);
        let (out, area) = if drawn {
            // What it runs over, where it is laid out upright before it is turned.
            let upright = |s: Rect| turn.back().rect(origin, s);
            let others: Vec<_> = others.iter().map(|&(s, why)| (upright(s), why)).collect();
            let warn = |rows: &[Rect]| page_text::overflow(upright(r), rows, &others);
            let runs = |t: &str| match o.hidden {
                true => {
                    page_text::recognised_runs(&ctx, &recognised_pieces(&o, t), k, |_| blue, lang)
                }
                false => runs(t, k, &|c| page_text::shown(mode, c)),
            };
            let decos = |t: &str| insp.text.preview(t).drawn_decos();
            let bands = |t: &str, runs: &[page_text::Run]| {
                page_text::char_bands(runs, &decos(t), &|c| page_text::shown(mode, c))
            };
            let style = page_text::Style {
                runs: &runs,
                mode,
                accent: ui.visuals().selection.stroke.color,
                warn: &warn,
                bands: &bands,
                align: TextAlign::Left,
                fit: o.hidden.then(|| extent(&o) * k),
                turn,
            };
            let c = cover_box(&o);
            let c = Rect::from_min_max(to_screen(c[0], c[1]), to_screen(c[2], c[3]));
            // The print under recognised text stays, faded ([`Self::overlay`]).
            let cover = hide.filter(|_| !o.hidden).map(|how| (c, how));
            let f = page_text::field(&ctx, id, &mut typed, origin, &style, false, cover, false);
            // The floating bar keeps clear of the tag too.
            (f.out, f.tag.map_or(f.outline, |t| f.outline.union(t)))
        } else {
            let area = Rect::from_min_max(to_screen(b[0], b[1]), to_screen(b[2], b[3])).expand(2.0);
            // A tilted line shows its styles too, at its size on the page, in a box as long
            // as the line and one line high; invisible (OCR) text has no styles, and is
            // shown at its box's height.
            let parts = insp.text.drawn_parts();
            let largest = parts.iter().map(|p| p.size).fold(0.0, f32::max);
            let px = if o.hidden {
                area.height() * 0.75
            } else {
                largest * k
            };
            let font = egui::FontId::proportional(px.clamp(6.0, 96.0));
            let scale = font.size / largest.max(0.01);
            let size = if o.hidden {
                area.size()
            } else {
                egui::vec2(area.width().max(area.height()), font.size * 1.4)
            };
            let mut layouter = |_: &egui::Ui, t: &dyn egui::TextBuffer, _: f32| {
                let paper = |c| page_text::shown(PageColours::Normal, c);
                page_text::galley(&ctx, t.as_str(), &runs(t.as_str(), scale, &paper)).0
            };
            // At the line, moved left as far as it must to stay in view.
            let view = ui.clip_rect();
            let x = area.min.x.min(view.max.x - size.x).max(view.min.x);
            let held = egui::TextEdit::load_state(&ctx, id).and_then(|s| s.cursor.char_range());
            let mut out = egui::Area::new(id.with("area"))
                .fixed_pos(Pos2::new(x, area.min.y))
                .order(egui::Order::Foreground)
                .show(&ctx, |ui| {
                    // Light colours in either theme, as for text boxes: the text sits on
                    // the paper.
                    *ui.visuals_mut() = egui::Visuals::light();
                    let mut buffer = page_text::Clusters(&mut typed);
                    let te = egui::TextEdit::singleline(&mut buffer)
                        .id(id)
                        .font(font)
                        .min_size(size)
                        .desired_width(size.x)
                        .clip_text(false)
                        .margin(egui::Margin::same(2));
                    if o.hidden {
                        let out = te.show(ui);
                        crate::spell::marks(ui, id, &out, out.galley.text());
                        return out;
                    }
                    let out = te.layouter(&mut layouter).show(ui);
                    let paper = |c| page_text::shown(PageColours::Normal, c);
                    let now = out.galley.text();
                    let decos = insp.text.preview(now).drawn_decos();
                    let bands = page_text::char_bands(&runs(now, scale, &paper), &decos, &paper);
                    page_text::paint_bands(ui.painter(), &out.galley, out.galley_pos, &bands, &[]);
                    crate::spell::marks(ui, id, &out, now);
                    out
                })
                .inner;
            page_text::keep_on_right_click(&ctx, id, &mut out, held);
            page_text::snap_drawn(&ctx, id, &mut out, &typed, held);
            (out, area)
        };
        // The styles follow what was typed.
        let sel = out
            .cursor_range
            .map(|c| (c.secondary.index.0, c.primary.index.0));
        if insp.text.sync(&typed, sel.map(|s| s.1)) {
            ctx.request_repaint();
        }
        if let Some(sel) = sel {
            insp.text.caret_at(sel);
        }
        let now = ctx.input(|i| i.time);
        insp.history.observe(&insp.text, sel, now, settled(&ctx));
        // Where the caret is, for a switch to Paragraph.
        if let Some(c) = out.cursor_range.filter(|_| drawn) {
            let at = out.galley.pos_from_cursor(c.primary).center() + out.galley_pos.to_vec2();
            let at = turn.pos(origin, at);
            let at = Pos2::new((at.x - r.min.x) / k, (at.y - r.min.y) / k);
            le.caret_at = Some((at, c.primary.index.0));
        }
        let edit = &out.response.response;
        // What an input method composes shows unchecked; left without the keyboard, it is
        // taken as committed (PB-54).
        le.composing = page_text::composition(&ctx, id, le.composing);
        if !edit.has_focus() {
            let left = commit_line_composition(le, insp, o.hidden);
            self.left_composing = self.left_composing.take().or(left);
        }
        self.typing_box = Some(edit.clone());
        le.area = area.union(edit.rect);
        let name = format!("Editing text: {}", o.text.as_deref().unwrap_or(""));
        dialogs::set_name(edit, &name);
        if !drawn || turn == page_text::Turn::default() {
            le.refused.show(&ctx, &out, id);
        } else if let Some(c) = out.cursor_range {
            // Beside the caret, clear of the line.
            let caret = out.galley.pos_from_cursor(c.primary);
            let caret = turn.rect(origin, caret.translate(out.galley_pos.to_vec2()));
            let at = caret.right_bottom() + Vec2::splat(4.0);
            le.refused.show_at(&ctx, at, id);
        }
        if le.fresh {
            // The caret where clicked, or the word double-clicked selected, as in a word
            // processor: by the text as drawn, or along the plain box.
            let (from, to) = match le.pick {
                Pick::Chars(a, b) => (a, b),
                Pick::At(p, word) => {
                    let i = if drawn {
                        let at = turn.back().pos(origin, to_screen(p.x, p.y)) - out.galley_pos;
                        out.galley.cursor_from_pos(at).index.0
                    } else {
                        caret_along(&o, p, insp.text.text().chars().count())
                    };
                    if word {
                        word_around(insp.text.text(), i)
                    } else {
                        (i, i)
                    }
                }
            };
            page_text::select(&ctx, id, (from, to));
            insp.history
                .observe(&insp.text, Some((from, to)), now, true);
            edit.request_focus();
            le.fresh = false;
            return true;
        }
        // Replace's text is in: the line waits, open, for Replace again or a click, giving
        // up the keyboard now, as it would be taken back if it still had it next frame.
        if typed_over && std::mem::take(&mut le.park) {
            self.parked = Some(Parked::Typing(id));
            self.typed_over = true;
            ctx.memory_mut(|m| m.surrender_focus(id));
            return edit.hovered();
        }
        // Under a dialog (a change's failure said, say) it waits, open, for it to close, and
        // takes the keyboard back then: its Esc and clicks are the dialog's.
        if crate::dialogs::any_open(&ctx) {
            le.refocus = true;
            return edit.hovered();
        }
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if esc && (edit.lost_focus() || edit.has_focus()) {
            // Esc keeps what was typed, as a click away does; Ctrl+Z takes it back.
            self.end_line_edit();
            return true;
        }
        // F6 took the keyboard to another region: the line waits, open, for it to come back.
        if !edit.has_focus() && self.parked == Some(Parked::Typing(id)) {
            return edit.hovered();
        }
        // The band's font list, size, colour and buttons (and the inspector's and the
        // floating bar's) change the line being edited, which takes the keyboard back once
        // the change is finished, as new text does.
        let bar = drawn_at(&ctx, self.bar_rect);
        let in_inspector = keeping(
            &ctx,
            Some(drawn_at(&ctx, self.insp_rect)),
            &[&self.keep_typing[..], &[bar]].concat(),
        );
        let picking = egui::Popup::is_any_open(&ctx);
        // With the keyboard (back, or never gone, as after Ctrl+E), nothing waits to take it
        // back: a click on another field later ends the editing, as any click away does.
        if edit.has_focus() {
            le.refocus = false;
        }
        if !edit.has_focus() && (le.refocus || in_inspector || picking) {
            // Not in the click's own frames: a list it opens shows from the next one.
            if settled(&ctx) && !picking && !in_inspector {
                page_text::give_back(&ctx, id);
                le.refocus = false;
            } else {
                le.refocus = true;
            }
            return edit.hovered();
        }
        // Scrolled out of view, or the keyboard went elsewhere: keep what was typed. A click
        // that ended it still selects what it was on.
        if !edit.has_focus() || !ui.clip_rect().intersects(area) {
            // Enter on an uncertain word being checked (#353): it is taken as checked, before
            // what was typed goes in, in the same undo step, and the next one opens.
            let enter = edit.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter));
            let check = self.check.filter(|c| c.open && (c.page, c.id) == key);
            if let Some(c) = check.filter(|_| enter) {
                (self.actions).push(Action::AcceptUncertain(c.page, c.id, vec![c.word]));
                self.check = None;
                self.check_next = Some((c.page, o.bbox));
            }
            self.end_line_edit();
            return false;
        }
        edit.hovered()
    }

    /// The reply typed to comment `id` and not yet added, if any: a draft, or what the reply
    /// box holds for the selected comment.
    pub fn draft(&self, id: (u32, u16)) -> Option<&str> {
        let d = self.drafts.get(&id)?;
        (!d.text.trim().is_empty()).then_some(d.text.as_str())
    }

    /// The comments with draft replies.
    pub fn drafted(&self) -> Vec<(u32, u16)> {
        self.drafts.keys().copied().collect()
    }

    /// Where the drafts' comments are now, after a change to the document: `pages` gives
    /// each of [`Self::drafted`]'s page, or `None` for one no longer in it.
    pub fn place_drafts(&mut self, pages: &[Option<usize>]) {
        for (d, &p) in self.drafts.values_mut().zip(pages) {
            d.page = p;
        }
    }

    /// The note or text box being typed on `page` (drawn at `r`, `k` pixels per point):
    /// a comment box beside a note's icon, or the area the text box's text is set in, set
    /// as `pdf` writes it (PB-60): one turned against the page is typed upright, centred
    /// over it, and drawn turned again once kept. Esc and Ctrl+Enter
    /// keep what was typed, as does a click outside a note's comment box or the text box
    /// losing the keyboard. For a new note only a click on the page counts as outside, so
    /// its colour can be changed in the inspector while it is typed. Returns true when the
    /// page should not take the pointer this frame: it is over the text box, or the typing
    /// just ended.
    fn writing_ui(
        &mut self,
        ui: &mut egui::Ui,
        pdf: &limarepdf_core::Pdf,
        page: usize,
        r: Rect,
        k: f32,
    ) -> bool {
        let (Some(id), scope) = (self.writing_id(), self.scope) else {
            return false;
        };
        let Some(w) = self.writing.as_mut().filter(|w| w.page == page) else {
            return false;
        };
        crate::spell::apply(ui.ctx(), id, &mut w.text);
        // A text box shows its size and border as the inspector changes them: a new one the
        // Text box tool's, which it is kept with; one on the page its own (ENH-13).
        let own = |id| {
            let annots = self.annots.get(&page)?;
            annots.iter().find(|a| a.id == id)?.text_style
        };
        let style = match w.id {
            None => Some(self.box_style),
            Some(id) => own(id),
        };
        if let Some(s) = style.filter(|_| !w.note) {
            w.size = s.size;
            w.border = s.border;
            w.align = s.align;
        }
        let to_screen = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
        let b = shown_box(w.note, w.rect, k);
        let area = Rect::from_min_max(to_screen(b[0], b[1]), to_screen(b[2], b[3]));
        // A new callout's line to its box, as it will be laid out, in its text's colour
        // (#243).
        if let Some(at) = w.callout {
            let line = limarepdf_core::callout_line(norm(w.rect), at);
            let pts = line.iter().map(|&(x, y)| to_screen(x, y)).collect();
            let [cr, cg, cb] = self.box_style.color.map(|v| (v * 255.0).round() as u8);
            let st = Stroke::new((1.0 * k).max(1.0), Color32::from_rgb(cr, cg, cb));
            ui.painter().add(egui::Shape::line(pts, st));
        }
        // Light colours in either theme, as for form fields: the text sits on the paper.
        let theme = ui.visuals().clone();
        // `held`: a click on the page that only closed a list or colour picker.
        let (out, outside, held) = if w.note {
            let [cr, cg, cb] = self.note_color.map(|v| (v * 255.0).round() as u8);
            if w.id.is_none() {
                ui.painter()
                    .rect_filled(area, 2.0, Color32::from_rgb(cr, cg, cb));
            }
            let held = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range());
            let inner = egui::Area::new(scope.with(("note-writing", page)))
                .fixed_pos(area.right_top() + Vec2::new(6.0, 0.0))
                .order(egui::Order::Foreground)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style())
                        .show(ui, |ui| {
                            ui.set_width(240.0);
                            let mut buffer = page_text::Clusters(&mut w.text);
                            let mut out = egui::TextEdit::multiline(&mut buffer)
                                .id(id)
                                .hint_text("Comment")
                                .desired_rows(4)
                                .desired_width(f32::INFINITY)
                                .show(ui);
                            page_text::keep_on_right_click(ui.ctx(), id, &mut out, held);
                            page_text::snap_drawn(ui.ctx(), id, &mut out, &w.text, held);
                            crate::spell::marks(ui, id, &out, &w.text);
                            out.response.response
                        })
                        .inner
                });
            // Only a click on the page closes it: one in the inspector changes it, its text
            // typed here alone (ENH-13). Panels are drawn on the background layer, which egui
            // doesn't list among the layers under the pointer.
            let click = ui.input(|i| i.pointer.any_click().then(|| i.pointer.interact_pos()));
            let on_page = click.flatten().is_some_and(|pos| {
                let layer = ui.ctx().layer_id_at(pos);
                !inner.response.rect.contains(pos)
                    && ui.clip_rect().contains(pos)
                    && layer.is_none_or(|l| l == ui.layer_id())
            });
            let open = egui::Popup::is_any_open(ui.ctx());
            let picking = std::mem::replace(&mut w.picking, open);
            (inner.inner, on_page && !picking, on_page && picking)
        } else {
            // Set in Helvetica, or its embedded face: what neither has isn't typed, as on
            // the page. A note's comment is a text string, which takes any character.
            if ui.ctx().memory(|m| m.has_focus(id)) {
                let helvetica = FontChoice::default();
                if let Some(c) = page_text::leave_out_untypable(ui, false, helvetica) {
                    let note = page_text::note(&c).to_string();
                    w.refused.mark(ui.ctx(), note);
                }
            }
            // In Helvetica, as the box is written, the words it lacks in the fonts core
            // writes them in, not the interface's font; on the lines core breaks it into,
            // where it writes them in the box. One on the page is set as it is drawn: inside
            // its margins and cloudy border, at its size (PB-60).
            let written = w.id.and_then(|id| pdf.text_box_setting(id));
            let (set, area) = match written {
                Some(s) => {
                    let a = s.area;
                    let shown = Rect::from_min_max(to_screen(a[0], a[1]), to_screen(a[2], a[3]));
                    let size = Vec2::new(s.width, s.height) * k;
                    (
                        s.set,
                        if s.upright {
                            shown
                        } else {
                            Rect::from_center_size(shown.center(), size)
                        },
                    )
                }
                None => {
                    let set = BoxSetting::text_box(w.rect[2] - w.rect[0], w.border, w.size);
                    (set.aligned(w.align), area)
                }
            };
            let lang = self.lang.as_deref();
            let (helvetica, color) = (FontChoice::default(), egui::Visuals::light().text_color());
            let now = page_text::set_in_box(ui.ctx(), &set, &w.text, helvetica, k, color, lang);
            let mut layouter = |ui: &egui::Ui, t: &dyn egui::TextBuffer, _: f32| {
                if t.as_str() == now.galley.text() {
                    return now.galley.clone();
                }
                page_text::set_in_box(ui.ctx(), &set, t.as_str(), helvetica, k, color, lang).galley
            };
            let mut buffer = page_text::Clusters(&mut w.text);
            let te = egui::TextEdit::multiline(&mut buffer)
                .id(id)
                .font(egui::FontId::proportional(now.px))
                .desired_rows(1)
                .min_size(area.size())
                .desired_width(area.width())
                .margin(now.margin)
                .layouter(&mut layouter);
            *ui.visuals_mut() = egui::Visuals::light();
            // As `Ui::put` lays it out, keeping the output for the note at the caret.
            let layout = egui::Layout::centered_and_justified(egui::Direction::TopDown);
            let at = egui::UiBuilder::new().max_rect(area).layout(layout);
            let held = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range());
            let mut out = ui.scope_builder(at, |ui| te.show(ui)).inner;
            page_text::keep_on_right_click(ui.ctx(), id, &mut out, held);
            page_text::snap_drawn(ui.ctx(), id, &mut out, &w.text, held);
            crate::spell::marks(ui, id, &out, &w.text);
            // What an input method composes shows unchecked; left without the keyboard, it
            // is taken as committed (PB-54).
            w.composing = page_text::composition(ui.ctx(), id, w.composing);
            if !out.response.response.has_focus() {
                let left = w.commit_composition();
                self.left_composing = self.left_composing.take().or(left);
            }
            *ui.visuals_mut() = theme;
            w.refused.show(ui.ctx(), &out, id);
            (out.response.response, false, false)
        };
        self.typing_box = Some(out.clone());
        if w.fresh {
            out.request_focus();
            w.fresh = false;
            return false;
        }
        // The focus is asked first: asking inside `input_mut` would wait on the lock it
        // holds.
        let focused = out.has_focus();
        let (finish, esc) = ui.input_mut(|i| {
            (
                focused && i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        let esc = esc && (out.lost_focus() || out.has_focus());
        // A note stays open when it loses the keyboard (to Tab, say) until a click outside
        // it; a text box ends then, unless F6 took the keyboard to another region, which
        // it waits for.
        let parked = self.parked == Some(Parked::Typing(out.id));
        // Copy and Paste in the band leave it open, and it takes the keyboard back; so does a
        // change in the inspector, which shows the note or text box (ENH-13), or the Text
        // box tool's look for a new one, as word processors keep a box open while its pane
        // is used.
        let insp = Some(drawn_at(ui.ctx(), self.insp_rect));
        // With the keyboard (back, or never gone, as after Ctrl+E), nothing waits to take it
        // back: losing it later to another field ends a text box, as any click away does.
        if out.has_focus() {
            w.refocus = false;
        }
        if keeping(ui.ctx(), insp, &self.keep_typing) {
            w.refocus = true;
        }
        // Under a dialog (a change's failure said, say) it waits, open, for it to close.
        if crate::dialogs::any_open(ui.ctx()) {
            w.refocus = true;
            return held || (!w.note && out.hovered());
        }
        let kept = parked || w.refocus;
        if finish || esc || outside || (!w.note && out.lost_focus() && !kept) {
            if outside {
                self.note_closed = Some(ui.ctx().cumulative_pass_nr());
            }
            self.finish_writing();
            return true;
        }
        // After the keys, so the Esc that closed the colour picker doesn't also end it.
        if w.refocus && settled(ui.ctx()) && !out.has_focus() {
            page_text::hand_back(ui.ctx(), out.id);
            w.refocus = false;
        }
        held || (!w.note && out.hovered())
    }

    /// The selected annotation, once its page's annotations have been read.
    pub fn selected_annot(&self) -> Option<&Annot> {
        let (page, id) = self.selection.annot()?;
        self.annots.get(&page)?.iter().find(|a| a.id == id)
    }

    /// The annotations selected, one or several (#246), in the order selected, once their
    /// page's annotations have been read.
    pub fn selected_annots(&self) -> Vec<&Annot> {
        let Some((page, ids)) = self.selection.annots() else {
            return Vec::new();
        };
        let listed = self.annots.get(&page).map_or(&[][..], |v| v);
        (ids.iter())
            .filter_map(|id| listed.iter().find(|a| a.id == *id))
            .collect()
    }

    /// Several annotations are selected (#246), not one alone.
    pub fn several_annots(&self) -> bool {
        matches!(self.selection, Selection::Annots { .. })
    }

    /// Shift+click on annotation `id` on `page` (#246): added to those selected there, or
    /// taken out, a locked one left out of several ([`Self::leave_out_locked`]).
    fn shift_annot(&mut self, page: usize, id: (u32, u16)) {
        self.selection.toggle_annot(page, id);
        self.leave_out_locked();
    }

    /// Annotations `new` on `page` selected, added to those selected there with `add`, a
    /// locked one left out of several ([`Self::leave_out_locked`]).
    fn select_annots(&mut self, page: usize, new: &[(u32, u16)], add: bool) {
        if !add {
            self.selection = Selection::None;
        }
        self.selection.add_annots(page, new);
        self.leave_out_locked();
    }

    /// Locked annotations are left out of several selected, which move and delete together
    /// (#246's Q1 A), and the tab says so; one alone stays selected, to answer it or set its
    /// status.
    fn leave_out_locked(&mut self) {
        let Some((page, ids)) = self.selection.annots().filter(|(_, ids)| ids.len() > 1) else {
            return;
        };
        let listed = self.annots.get(&page).map_or(&[][..], |v| v);
        let locked = |id: &(u32, u16)| listed.iter().any(|a| a.id == *id && a.locked());
        let out: Vec<(u32, u16)> = ids.iter().copied().filter(locked).collect();
        if out.is_empty() {
            return;
        }
        self.selection.let_go_annots(|id| out.contains(&id));
        self.select_note = Some(crate::app::plural(
            out.len(),
            "1 locked comment left out: it can't be moved or deleted",
            "{n} locked comments left out: they can't be moved or deleted",
        ));
    }

    /// The annotations shown on `page` wholly inside `rect` (page points), as the arrow's
    /// rectangle takes them (#246's Q2 A).
    fn annots_inside(&self, page: usize, rect: [f32; 4]) -> Vec<(u32, u16)> {
        let listed = self.annots.get(&page).map_or(&[][..], |v| v);
        (listed.iter())
            .filter(|a| a.on_page() && inside(a.bbox, rect))
            .map(|a| a.id)
            .collect()
    }

    /// Whether `p` (page points) on `page` is on one of several annotations selected there
    /// (#246): the topmost under it, or a redaction mark's box, as for one selected.
    fn on_annots(&mut self, pdf: &limarepdf_core::Pdf, page: usize, p: Pos2) -> bool {
        let here = self.selection.annots().is_some_and(|(on, _)| on == page);
        if !here || !self.several_annots() {
            return false;
        }
        let top = self.annot_at(pdf, page, p).map(|a| a.id);
        top.is_some_and(|id| self.selection.holds_annot(page, id))
            || self.selected_annots().iter().any(|a| in_mark_box(a, p))
    }

    /// Start moving the several annotations selected on `page` together, from `start`:
    /// those that can move, by the box round them. Marks on text stay on it, and the tab
    /// says so once the move is made.
    fn start_annots_move(&mut self, page: usize, start: Pos2) {
        let moving: Vec<AnnotBox> = (self.selected_annots().into_iter())
            .filter(|a| movable(a))
            .map(|a| (a.id, a.bbox))
            .collect();
        let Some(b) = moving.iter().map(|m| m.1).reduce(union) else {
            self.select_note = Some(STAY_ON_TEXT.into());
            return;
        };
        self.drag = Some(Drag {
            page,
            id: 0,
            annot: None,
            fields: Vec::new(),
            annots: moving,
            mode: Mode::Move,
            start,
            orig: b,
            cur: b,
            group: Vec::new(),
            snapping: Snapping::default(),
            turn: 0.0,
        });
    }

    /// The several annotations selected that can move, each with its box moved by `(dx, dy)`
    /// points, for a move of them all in one step; what to say when marks on text among them
    /// stay.
    fn annots_moved(&self, dx: f32, dy: f32) -> (Vec<AnnotBox>, Option<String>) {
        let all = self.selected_annots();
        let to = (all.iter())
            .filter(|a| movable(a))
            .map(|a| (a.id, shifted(a.bbox, dx, dy)))
            .collect();
        let stay = all.iter().any(|a| !movable(a));
        (to, stay.then(|| STAY_ON_TEXT.into()))
    }

    /// Put the Sign tool's picked item at `place` on `page`; with no signature saved yet,
    /// open the Create window first and put the new one there.
    pub fn place_sign(&mut self, page: usize, place: StampPlace) {
        self.sign_error = None;
        match self.sign.pick {
            _ if self.sign.ready(&self.sign_kit) => {
                self.actions.push(Action::AddSign(page, place));
            }
            SignPick::Saved(role, _) => {
                let author = self.author.clone();
                self.sign.start_create(role, &author, Some((page, place)));
            }
            _ => self.sign_error = Some("Type the text to put down first.".into()),
        }
    }

    pub fn set_tool(&mut self, t: Tool) {
        self.finish_adding();
        self.finish_writing();
        self.end_paragraph(true);
        self.commit_insp();
        self.line_edit = None;
        // A tool with options, chosen while a form field has the keyboard (as it keeps its
        // ring for the field commands, #448), lets go of the field, its typing kept as a
        // click away keeps it, so the inspector shows the tool's options. Typing the field's
        // checks refuse stays in its box, with the note saying why.
        if t.has_options() {
            let mut acts = Vec::new();
            self.form.commit_typing(&mut acts);
            if !self.form.refused() {
                self.actions.extend(acts);
                self.form.clear_focus();
            }
        }
        if Tool::COMMENTING.contains(&t) {
            self.annot_tool = t;
        }
        self.tool = t;
        self.by_edit_text = false;
        if t != Tool::Image {
            self.pending_image = None;
        }
        self.drag = None;
        self.draw = None;
        self.marquee = None;
        self.pen_stroke = None;
        self.corners = None;
        self.callout_point = None;
        self.scan_ask = None;
        self.scan_line = None;
        self.picture_drag = None;
        self.picture_note = None;
        // Another tool ends cropping, as in Word.
        self.picture_crop = None;
        if t == Tool::Read {
            self.selection.clear_object();
            self.insp = None;
        } else {
            self.selection.clear_words();
            self.text_drag = false;
        }
        // A tool that puts things down starts with nothing selected, so its options show.
        if !matches!(t, Tool::Read | Tool::Select) {
            self.selection.clear_object();
            self.selection.clear_annot();
        }
        // A link stays selected only for the Link tool.
        self.link_drag = None;
        if t != Tool::Link {
            self.selection.clear_link();
        }
        // A form field only for the arrow and the field tools, so a radio button put down
        // next joins a group selected with the arrow (#231).
        if !matches!(t, Tool::Select | Tool::Field(_)) {
            self.selection.clear_field();
        }
        if t != Tool::DigitalSign {
            self.digital_place = None;
            self.digital_error = None;
        }
        if t != Tool::Sign {
            self.sign.create = None;
        }
    }

    /// After a command failed part way: the Read tool, with nothing selected, dragged, being
    /// typed or waiting to be put down, and no changes queued.
    pub fn reset(&mut self) {
        self.tool = Tool::Read;
        self.selection = Selection::None;
        self.drag = None;
        self.draw = None;
        self.marquee = None;
        self.pen_stroke = None;
        self.text_drag = false;
        self.adding = None;
        self.writing = None;
        self.pending_image = None;
        self.insp = None;
        self.group = None;
        self.line_edit = None;
        self.para = None;
        self.then = None;
        self.annot_insp = None;
        self.link_drag = None;
        self.link_insp = None;
        self.field_sel.clear();
        self.field_insp = None;
        self.fields_insp = None;
        self.field_fresh = None;
        self.digital_place = None;
        self.digital_error = None;
        self.scan_ask = None;
        self.scan_line = None;
        self.picture_drag = None;
        self.picture_note = None;
        self.picture_crop = None;
        self.stop_check();
        self.actions.clear();
        self.later.clear();
        self.not_kept = None;
        self.apply_redactions = false;
    }

    /// The Text tool, chosen with Edit text: Edit text shows pressed while it is in use
    /// ([`Editor::edit_text_on`]).
    pub fn edit_text(&mut self) {
        self.set_tool(Tool::Text);
        self.by_edit_text = true;
    }

    /// Edit text shows pressed: page text is being edited, or the Text tool was chosen with
    /// it. Insert > Text's tool alone doesn't press it.
    pub fn edit_text_on(&self) -> bool {
        self.editing_line() || (self.tool == Tool::Text && self.by_edit_text)
    }

    /// `c`'s page text made editable (#347): its line opens on the page's next draw, as the
    /// click would have opened it there.
    pub fn open_scan_line(&mut self, c: ScanClick) {
        self.scan_line = Some(c);
    }

    /// Check uncertain word `word` (its characters) of recognised line `id` on `page`
    /// (#353): recognised text shown, the line opens with the word selected on the page's
    /// next draw. Enter there takes it as checked and goes on ([`Self::take_check_next`]);
    /// Esc, or leaving the line otherwise, stops.
    pub fn check_word(&mut self, page: usize, id: usize, word: (usize, usize)) {
        self.show_hidden = true;
        self.check = Some(Check {
            page,
            id,
            word,
            open: false,
        });
        self.check_next = None;
    }

    /// Where the walk through uncertain words goes on from, Enter having checked a word
    /// there: its page and its line's box (page points), once the changes it made are in.
    /// Taken.
    pub fn take_check_next(&mut self) -> Option<(usize, [f32; 4])> {
        if !self.actions.is_empty() || !self.later.is_empty() {
            return None;
        }
        self.check_next.take()
    }

    /// Stop checking uncertain words: a change Enter made failed.
    pub fn stop_check(&mut self) {
        (self.check, self.check_next) = (None, None);
    }

    /// The uncertain word selected with the read tool (#353): one word of a recognised line,
    /// its page, its line and the marks in it (one Chinese or Japanese word may hold
    /// several, each a character). `None` for a word with none.
    pub fn uncertain_selected(&self) -> Option<(usize, usize, Marks)> {
        let (at, last) = self.selection.words()?;
        let w = self.words.get(&at.0)?.get(at.1)?;
        let id = w.object.filter(|_| at == last)?;
        let o = self.objs.get(&at.0)?.get(id).filter(|o| o.hidden)?;
        let (a, b) = w.chars;
        let marks: Vec<_> = (o.uncertain.iter().copied())
            .filter(|m| m.0 < b && a < m.1)
            .collect();
        (!marks.is_empty()).then_some((at.0, id, marks))
    }

    /// Whether a click at `p` on `page` is on a scan's print, which editing there makes
    /// editable (#347): a page with a picture over most of it, its recognised text unshown.
    /// On a page whose text was recognised, only a click on a recognised line is; on one
    /// with no text, any click is.
    fn on_scan(&self, pdf: &limarepdf_core::Pdf, page: usize, p: Pos2, tol: f32) -> bool {
        let Some(objs) = self.objs.get(&page) else {
            return false;
        };
        if self.show_hidden || !pdf.page_has_large_picture(page) {
            return false;
        }
        let mut text = objs
            .iter()
            .filter(|o| o.kind == ObjectKind::Text)
            .peekable();
        let on = |b: [f32; 4]| {
            p.x >= b[0] - tol && p.x <= b[2] + tol && p.y >= b[1] - tol && p.y <= b[3] + tol
        };
        text.peek().is_none() || text.any(|o| o.hidden && on(o.bbox))
    }

    /// The picture at `p` on `page` whose text isn't recognised, which editing there makes
    /// editable and a drag over it offers to recognise (#369): the one drawn last there, not
    /// hidden, with no recognised line over it. Its box, in page points.
    fn unread_picture(&self, page: usize, p: Pos2) -> Option<[f32; 4]> {
        let objs = self.objs.get(&page)?;
        let holds =
            |b: [f32; 4], (x, y): (f32, f32)| x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3];
        let picture = (objs.iter().rev())
            .find(|o| o.kind == ObjectKind::Image && !o.hidden && holds(o.bbox, (p.x, p.y)))?;
        let b = picture.bbox;
        let middle = |o: &PageObject| {
            let m = |i: usize| (o.bbox[i] + o.bbox[i + 2]) / 2.0;
            (m(0), m(1))
        };
        let recognised = |o: &&PageObject| o.kind == ObjectKind::Text && o.hidden;
        let read = (objs.iter().filter(recognised)).any(|o| holds(b, middle(o)));
        (!read).then_some(b)
    }

    /// Editing started on a scan's print with `c` (#347), or on a picture's (#369): its text
    /// is made editable, asked first the first time in the document. False when the answer was
    /// Not now: the click does what it did before.
    fn scan_edit(&mut self, c: ScanClick) -> bool {
        match self.scan_answer {
            Some(true) => self.actions.push(Action::MakeEditable(c)),
            Some(false) => return false,
            None => self.scan_ask = Some((c, true)),
        }
        true
    }

    /// Where the note `id` by the pointer at `at` goes: just under it, or, where it would
    /// cover the floating bar of a picture the click selected, under the bar, or over it when
    /// there is no room under it (#355). By the note's size as last shown.
    fn note_place(&self, ctx: &egui::Context, id: egui::Id, at: Pos2) -> Pos2 {
        let size = ctx.data(|d| d.get_temp(id.with("size")));
        let size = size.unwrap_or(Vec2::new(320.0, 60.0));
        let note = |p: Pos2| Rect::from_min_size(p, size);
        let place = at + egui::vec2(0.0, 12.0);
        let bar = drawn_at(ctx, self.bar_rect);
        if !note(place).intersects(bar) {
            return place;
        }
        let under = Pos2::new(place.x, bar.bottom() + 6.0);
        if ctx.content_rect().contains_rect(note(under)) {
            under
        } else {
            Pos2::new(place.x, bar.top() - 6.0 - size.y)
        }
    }

    /// The question by the click on a scan's print (#347), or a picture's (#369), on its page:
    /// Make editable makes the page's text editable, or the picture's, and every other's at
    /// once as editing starts on it; Not now changes nothing, and it isn't asked again in the
    /// document: a click there does what it did before. Esc or a click elsewhere puts it
    /// away, to be asked next time.
    fn scan_question(&mut self, ctx: &egui::Context, page: usize, at: Pos2) {
        let Some((c, fresh)) = self.scan_ask.as_mut().filter(|a| a.0.page == page) else {
            return;
        };
        let (c, first) = (*c, std::mem::take(fresh));
        let mut answer = None;
        let asked = match c.area {
            None => "This page is a scan. Make its text editable?",
            Some(_) => "Make this picture's text editable?",
        };
        let id = self.scope.with("scan-question");
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(self.note_place(ctx, id, at))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(320.0);
                    ui.label(format!(
                        "{asked} Its print will be replaced by text in a similar font."
                    ));
                    ui.horizontal(|ui| {
                        let yes = ui.button("Make editable");
                        if first {
                            yes.request_focus();
                        }
                        if yes.clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Not now").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            });
        let size = area.response.rect.size();
        ctx.data_mut(|d| d.insert_temp(id.with("size"), size));
        let esc = || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if answer.is_some() || (!first && (area.response.clicked_elsewhere() || esc())) {
            self.scan_ask = None;
        }
        if let Some(yes) = answer {
            self.scan_answer = Some(yes);
            if yes {
                self.actions.push(Action::MakeEditable(c));
            }
        }
    }

    /// The note by the pointer after a drag over a picture whose text isn't recognised
    /// (#369), on its page: its text can't be selected until it is, and Recognise text reads
    /// the picture. Esc or a click elsewhere puts it away.
    fn picture_note_ui(&mut self, ctx: &egui::Context, page: usize, at: Pos2) {
        let Some(n) = self.picture_note.as_mut().filter(|n| n.page == page) else {
            return;
        };
        let (bbox, first) = (n.bbox, std::mem::take(&mut n.fresh));
        let mut read = false;
        let id = self.scope.with("picture-note");
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(self.note_place(ctx, id, at))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(320.0);
                    ui.label("Its text can't be selected until it is recognised.");
                    read = theme::glyph_button(ui, icon::SCAN, "Recognise text").clicked();
                });
            });
        let size = area.response.rect.size();
        ctx.data_mut(|d| d.insert_temp(id.with("size"), size));
        let esc = || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if read || (!first && (area.response.clicked_elsewhere() || esc())) {
            self.picture_note = None;
        }
        if read {
            self.actions.push(Action::RecogniseArea(page, bbox, true));
        }
    }

    pub fn set_tool_keep_sel(&mut self, t: Tool) {
        let sel = self.selection.clone();
        self.set_tool(t);
        self.selection = sel;
    }

    /// Let the selected line of page text be moved and resized with the read tool, as
    /// text just added is, until something else is selected (Move or resize text).
    pub fn move_text(&mut self) {
        // A line or paragraph being edited on the page is finished first, what was typed
        // kept.
        if self.line_edit.take().is_some() {
            self.commit_insp();
        }
        self.end_paragraph(true);
        if self.tool != Tool::Read {
            self.set_tool_keep_sel(Tool::Read);
        }
        self.selection.set_loose(true);
    }

    /// Select object `id` on `page`, it alone; nothing, if the page has no such object.
    pub fn select_object(&mut self, page: usize, id: usize) {
        self.select_objects(page, [id]);
    }

    /// Select objects `ids` on `page`, those alone; the ones the page doesn't have are left
    /// out, and with none, nothing is selected.
    pub fn select_objects(&mut self, page: usize, ids: impl IntoIterator<Item = usize>) {
        let objs = self.objs.get(&page).map_or(&[][..], |v| v);
        let mut seen = std::collections::HashSet::new();
        let held: Vec<Selected> = (ids.into_iter())
            .filter(|&id| seen.insert(id))
            .filter_map(|id| Some(Selected::of(id, objs.get(id)?)))
            .collect();
        self.selection = Selection::objects_from(page, held);
    }

    /// Shift+click with the arrow: add object `id` on `page` to the objects selected there,
    /// or take it out if it is one of them. Another page's objects, or anything else
    /// selected, give way to it.
    pub fn toggle_object(&mut self, page: usize, id: usize) {
        if self.selection.holds(page, id) {
            self.selection.let_go(|h| h.id == id);
            return;
        }
        let o = self.objs.get(&page).and_then(|v| v.get(id));
        if let (Selection::Objects { page: on, held, .. }, Some(o)) = (&mut self.selection, o) {
            if *on == page {
                held.push(Selected::of(id, o));
                return;
            }
        }
        self.select_object(page, id);
    }

    /// Select every object on `page` that a click could select with the arrow: invisible
    /// text only while it is shown, a line's underlines with the line, not on their own
    /// (Ctrl+A with the arrow).
    pub fn select_all_objects(&mut self, pdf: &limarepdf_core::Pdf, page: usize) {
        let shown = self.show_hidden;
        let ids: Vec<usize> = (self.objects(pdf, page).iter().enumerate())
            .filter(|(_, o)| (shown || !o.hidden) && o.decorates.is_none())
            .map(|(i, _)| i)
            .collect();
        self.select_objects(page, ids);
    }

    /// The selected objects on `page` as they are shown: moved, resized or turned along
    /// while they are being dragged.
    fn held(&self, page: usize) -> Vec<Shown> {
        let Some((on, held)) = self.selection.objects().filter(|(p, _)| *p == page) else {
            return Vec::new();
        };
        let objs = self.objs.get(&on).map_or(&[][..], |v| v);
        let drag = self
            .drag
            .as_ref()
            .filter(|d| d.page == page && d.annot.is_none());
        // A move takes them all (its group is what is selected), a resize or turn the one.
        let moved = drag
            .filter(|d| matches!(d.mode, Mode::Move) && !d.group.is_empty())
            .map(|d| (d.cur[0] - d.orig[0], d.cur[1] - d.orig[1]));
        let one = drag.filter(|d| d.group.is_empty());
        held.iter()
            .filter_map(|h| {
                let o = objs.get(h.id)?;
                let mut s = Shown {
                    id: h.id,
                    bbox: o.bbox,
                    frame: o.frame,
                    turn: o.turn,
                };
                match (moved, one.filter(|d| d.id == h.id)) {
                    (Some((dx, dy)), _) => {
                        s.bbox = shifted(s.bbox, dx, dy);
                        s.frame = shifted(s.frame, dx, dy);
                    }
                    (_, Some(d)) if matches!(d.mode, Mode::Rotate) => {
                        s.frame = d.orig;
                        s.turn = frame::normal(d.turn + d.cur[0]);
                        s.bbox = frame::bounds(s.frame, s.turn);
                    }
                    (_, Some(d)) if tilted(d.turn) => {
                        s.frame = d.cur;
                        s.bbox = frame::bounds(d.cur, d.turn);
                    }
                    (_, Some(d)) => {
                        // Turned a whole number of quarters, its own box is its box turned.
                        s.bbox = d.cur;
                        s.frame = frame::bounds(d.cur, s.turn);
                    }
                    _ => {}
                }
                Some(s)
            })
            .collect()
    }

    /// The selected objects on `page`, with the boxes round them as they are shown
    /// ([`Self::held`]).
    fn held_boxes(&self, page: usize) -> Vec<(usize, [f32; 4])> {
        (self.held(page).iter()).map(|h| (h.id, h.bbox)).collect()
    }

    /// The selected object's page and index.
    pub fn sel(&self) -> Option<(usize, usize)> {
        self.selection.object()
    }

    /// The selected line's fonts, when it is on `page` and they aren't read yet: from the
    /// fonts of all the page's lines, read together the first time one of them is selected
    /// and kept until the document changes, so that selecting the page's lines one after
    /// another reads the page once. A page that can't be read gives none: the edit then
    /// says what is wrong.
    fn read_line_fonts(&mut self, pdf: &limarepdf_core::Pdf, page: usize) {
        let line = |o: &PageObject| o.kind == ObjectKind::Text && !o.hidden;
        let Some(insp) = (self.insp.as_mut()).filter(|i| i.key.0 == page && i.fonts.is_none())
        else {
            return;
        };
        let o = self.objs.get(&page).and_then(|v| v.get(insp.key.1));
        if o.is_some_and(line) {
            let all = (self.line_fonts.entry(page))
                .or_insert_with(|| pdf.page_line_fonts(page).unwrap_or_default());
            insp.fonts = Some(all.get(insp.key.1).cloned().flatten().unwrap_or_default());
        }
    }

    /// The objects on `page`, read once until the document changes. Read again after a
    /// change, the objects selected there are found again in them ([`Selection::refind`]).
    pub fn objects(&mut self, pdf: &limarepdf_core::Pdf, page: usize) -> &[PageObject] {
        if !self.objs.contains_key(&page) {
            let objs = match pdf.page_objects(page) {
                Ok(v) => v,
                Err(e) => {
                    // Said as search says it.
                    let why = match e.downcast_ref::<limarepdf_core::TooComplex>() {
                        Some(_) => "it is too complex to read".into(),
                        None => e.to_string(),
                    };
                    self.unavailable.insert(page, why);
                    Vec::new()
                }
            };
            self.selection.refind(page, &objs);
            self.objs.insert(page, objs);
        }
        &self.objs[&page]
    }

    /// Why `page`'s objects couldn't be read, when they were read and couldn't be: nothing
    /// on it can be selected, so the inspector says so for the page (PB-105).
    pub fn unavailable_on(&self, page: usize) -> Option<&str> {
        self.unavailable.get(&page).map(String::as_str)
    }

    fn words(&mut self, pdf: &limarepdf_core::Pdf, page: usize) -> &[PageWord] {
        self.words
            .entry(page)
            .or_insert_with(|| pdf.page_words(page).unwrap_or_default())
    }

    /// The selected words as text, if any are selected: pages in order, separated by a
    /// line break.
    pub fn selected_text(&self) -> Option<String> {
        let ((first, _), (last, _)) = self.selection.words()?;
        let parts: Vec<String> = (first..=last)
            .filter_map(|p| {
                let words = self.words.get(&p)?;
                let range = self.selection.words_on(p, words.len())?;
                Some(words_text(&words[range]))
            })
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    /// For each page with selected words, the rectangle around them with a small margin
    /// (displayed-page points), for printing or saving the selection as cropped pages.
    pub fn selected_rects(&self) -> Vec<(usize, [f32; 4])> {
        const PAD: f32 = 4.0;
        let Some(((first, _), (last, _))) = self.selection.words() else {
            return Vec::new();
        };
        (first..=last)
            .filter_map(|p| {
                let words = self.words.get(&p)?;
                let range = self.selection.words_on(p, words.len())?;
                let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                for b in words[range].iter().map(|w| w.bbox) {
                    (r[0], r[1]) = (r[0].min(b[0]), r[1].min(b[1]));
                    (r[2], r[3]) = (r[2].max(b[2]), r[3].max(b[3]));
                }
                (r[0] < r[2]).then_some((p, [r[0] - PAD, r[1] - PAD, r[2] + PAD, r[3] + PAD]))
            })
            .collect()
    }

    /// For each page with selected words, the box around each selected line's words
    /// (displayed-page points), for marking them.
    pub fn selected_lines(&self) -> Vec<(usize, Vec<[f32; 4]>)> {
        let Some(((first, _), (last, _))) = self.selection.words() else {
            return Vec::new();
        };
        (first..=last)
            .filter_map(|p| {
                let words = self.words.get(&p)?;
                let range = self.selection.words_on(p, words.len())?;
                Some((p, Self::line_boxes(&words[range])))
            })
            .collect()
    }

    /// Move the moving end of the word selection to `end`, or start one there. The words
    /// of the pages in between are read, for copying.
    fn extend_words(&mut self, pdf: &limarepdf_core::Pdf, end: WordAt) {
        let anchor = match self.selection {
            Selection::Words { anchor, .. } => anchor,
            _ => end,
        };
        for p in anchor.0.min(end.0)..=anchor.0.max(end.0) {
            self.words(pdf, p);
        }
        self.selection = Selection::Words { anchor, end };
    }

    /// Move the moving end of the words selected `toward` a word or line, as Shift with an
    /// arrow, Home or End moves a word processor's: a word left or right in reading order,
    /// to the word nearest across on the line above or below, each across pages, or to its
    /// line's first or last word.
    pub fn extend_by(&mut self, pdf: &limarepdf_core::Pdf, toward: Toward) {
        let Selection::Words { end: (page, i), .. } = self.selection else {
            return;
        };
        let words = self.words(pdf, page).to_vec();
        let Some(w) = words.get(i) else {
            return;
        };
        let (first, last) = Self::line_of(&words, i).unwrap_or((i, i));
        let x = (w.bbox[0] + w.bbox[2]) / 2.0;
        let to = match toward {
            Toward::LineStart => Some((page, first)),
            Toward::LineEnd => Some((page, last)),
            Toward::Right if i + 1 < words.len() => Some((page, i + 1)),
            Toward::Left if i > 0 => Some((page, i - 1)),
            Toward::Down if last + 1 < words.len() => Some((page, across(&words, last + 1, x))),
            Toward::Up if first > 0 => Some((page, across(&words, first - 1, x))),
            // Past the page's words: on to the next page with words, or back to the last.
            Toward::Right | Toward::Down => {
                let next = (page + 1..pdf.page_count()).find(|&p| !self.words(pdf, p).is_empty());
                next.map(|p| match toward {
                    Toward::Right => (p, 0),
                    _ => (p, across(&self.words[&p], 0, x)),
                })
            }
            Toward::Left | Toward::Up => {
                let back = (0..page).rev().find(|&p| !self.words(pdf, p).is_empty());
                back.map(|p| {
                    let n = self.words[&p].len();
                    match toward {
                        Toward::Left => (p, n - 1),
                        _ => (p, across(&self.words[&p], n - 1, x)),
                    }
                })
            }
        };
        if let Some(to) = to {
            self.extend_words(pdf, to);
        }
    }

    /// The moving end of the words selected: its page and box (page points).
    pub fn words_end(&self) -> Option<(usize, [f32; 4])> {
        let Selection::Words { end, .. } = self.selection else {
            return None;
        };
        Some((end.0, self.words.get(&end.0)?.get(end.1)?.bbox))
    }

    /// Start selecting words with a drag pressed at `p` (page points) on `page`, from the
    /// word nearest it among the page's `words`.
    fn start_word_drag(&mut self, page: usize, p: Option<Pos2>, words: &[PageWord]) {
        if let Some(i) = p.and_then(|p| Self::nearest_word(words, p)) {
            self.selection = Selection::word((page, i));
            self.text_drag = true;
        }
    }

    /// While words are selected by dragging, the selection's end follows the pointer:
    /// whichever visible page (`page` drawn at `r`, `k` pixels per point) it is over, held
    /// inside the view, which scrolls at its edges. The drag ends with `resp`'s.
    #[allow(clippy::too_many_arguments)]
    fn follow_word_drag(
        &mut self,
        ui: &egui::Ui,
        pdf: &limarepdf_core::Pdf,
        page: usize,
        r: Rect,
        k: f32,
        resp: &egui::Response,
        words: &[PageWord],
    ) {
        if self.text_drag {
            let view = ui.clip_rect();
            let at = ui.input(|i| i.pointer.latest_pos()).map(|p| view.clamp(p));
            let at = at.filter(|p| r.contains(*p));
            let at = at.map(|p| Pos2::new((p.x - r.min.x) / k, (p.y - r.min.y) / k));
            if let Some(i) = at.and_then(|p| Self::nearest_word(words, p)) {
                self.extend_words(pdf, (page, i));
            }
        }
        if resp.drag_stopped() {
            self.text_drag = false;
        }
    }

    /// Shade the selected words of `page` (`words`) in `fill` ([`theme::text_shading`]) as
    /// word processors shade a selection ([`Self::shaded`]).
    fn paint_words(
        &self,
        painter: &egui::Painter,
        page: usize,
        words: &[PageWord],
        screen_rect: impl Fn([f32; 4]) -> Rect,
        fill: Color32,
    ) {
        if let Some(range) = self.selection.words_on(page, words.len()) {
            for b in Self::shaded(&words[range]) {
                painter.rect_filled(screen_rect(b), 1.0, fill);
            }
        }
    }

    /// The note about what was typed with words selected ([`Self::type_over`]), under
    /// their moving end, where a word processor's caret is, when that is on `page` (whose
    /// `words` are drawn at `screen_rect`).
    fn words_note_at(
        &mut self,
        ctx: &egui::Context,
        page: usize,
        words: &[PageWord],
        screen_rect: impl Fn([f32; 4]) -> Rect,
    ) {
        let Selection::Words { anchor, end } = self.selection else {
            return;
        };
        let Some(w) = words.get(end.1).filter(|_| end.0 == page) else {
            return;
        };
        let r = screen_rect(w.bbox);
        let caret = if end >= anchor {
            r.right_bottom()
        } else {
            r.left_bottom()
        };
        let id = self.scope.with(("words-note", page));
        let below = caret + Vec2::new(0.0, 4.0);
        self.words_note.show_at(ctx, below, id);
        self.input_method_at_words(ctx, r, caret.x);
    }

    /// With words selected and nothing having the keyboard, the input method is on, as for
    /// a box with the keyboard, so its first composition types over them ([`Self::type_over`],
    /// PB-54); its candidate window at `x` on the screen, the selection's moving end, in the
    /// last word, drawn at `word`.
    fn input_method_at_words(&self, ctx: &egui::Context, word: Rect, x: f32) {
        if ctx.memory(|m| m.focused().is_some()) || !matches!(self.tool, Tool::Read | Tool::Text) {
            return;
        }
        let caret = Rect::from_x_y_ranges(x..=x + 1.0, word.y_range());
        ctx.output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Normal,
                rect: word,
                cursor_rect: caret,
                should_interrupt_composition: false,
            });
        });
    }

    /// The bands that shade `words`: one a line, the spaces between its words too (what a
    /// mark made from the selection covers, [`Self::selected_lines`]), and the lines of a
    /// paragraph meeting halfway across the space between them, with no stripe between.
    fn shaded(words: &[PageWord]) -> Vec<[f32; 4]> {
        let mut bands = Self::line_boxes(words);
        for i in 1..bands.len() {
            let (above, below) = (bands[i - 1], bands[i]);
            let gap = below[1] - above[3];
            let height = (above[3] - above[1]).min(below[3] - below[1]);
            let across = above[0] < below[2] && below[0] < above[2];
            if across && gap > 0.0 && gap < 0.5 * height {
                let middle = above[3] + gap / 2.0;
                (bands[i - 1][3], bands[i][1]) = (middle, middle);
            }
        }
        bands
    }

    /// The first and last index of the words on word `i`'s line.
    fn line_of(words: &[PageWord], i: usize) -> Option<(usize, usize)> {
        let line = words.get(i)?.line;
        let first = words.iter().position(|w| w.line == line)?;
        let last = words.iter().rposition(|w| w.line == line)?;
        Some((first, last))
    }

    /// Each line's box: the union of its words' boxes, so gaps between words count.
    fn line_boxes(words: &[PageWord]) -> Vec<[f32; 4]> {
        // Words come in reading order, so a line's words are together.
        let mut boxes: Vec<(usize, [f32; 4])> = Vec::new();
        for w in words {
            match boxes.last_mut() {
                Some((l, b)) if *l == w.line => *b = union(*b, w.bbox),
                _ => boxes.push((w.line, w.bbox)),
            }
        }
        boxes.into_iter().map(|(_, b)| b).collect()
    }

    /// The word a double-click or triple-click at `p` (page points) is on: the nearest of
    /// `words`, when `p` is on its line, within `tol` of the line's box. Off the text,
    /// none, as a word processor selects nothing there.
    fn word_on_line(words: &[PageWord], p: Pos2, tol: f32) -> Option<usize> {
        let i = Self::nearest_word(words, p)?;
        let on = words.iter().filter(|w| w.line == words[i].line);
        let line = on.fold(words[i].bbox, |u, w| union(u, w.bbox));
        let near = p.x >= line[0] - tol
            && p.x <= line[2] + tol
            && p.y >= line[1] - tol
            && p.y <= line[3] + tol;
        near.then_some(i)
    }

    /// Index of the word nearest to `p` (page points), if the page has words.
    fn nearest_word(words: &[PageWord], p: Pos2) -> Option<usize> {
        let dist = |b: [f32; 4]| {
            let dx = (b[0] - p.x).max(p.x - b[2]).max(0.0);
            let dy = (b[1] - p.y).max(p.y - b[3]).max(0.0);
            // Rows matter more than columns when choosing among lines.
            dx + 3.0 * dy
        };
        (0..words.len()).min_by(|&i, &j| dist(words[i].bbox).total_cmp(&dist(words[j].bbox)))
    }

    pub fn selected_object(&self) -> Option<&PageObject> {
        let (p, id) = self.sel()?;
        self.objs.get(&p)?.get(id)
    }

    /// The selected objects, as the page has them now.
    fn selected_objects(&self) -> Vec<&PageObject> {
        let Some((page, held)) = self.selection.objects() else {
            return Vec::new();
        };
        let objs = self.objs.get(&page).map_or(&[][..], |v| v);
        held.iter().filter_map(|h| objs.get(h.id)).collect()
    }

    /// The text of the selected lines of page text (visible or not), in reading order: top
    /// to bottom, and left to right along a row.
    pub fn selected_line_text(&self) -> Vec<String> {
        let mut lines: Vec<&PageObject> = (self.selected_objects().into_iter())
            .filter(|o| o.kind == ObjectKind::Text)
            .collect();
        lines.sort_by(|a, b| a.bbox[1].total_cmp(&b.bbox[1]));
        // A line whose middle is within half a row's first line's height of that line's
        // middle is on its row.
        let mid = |o: &PageObject| (o.bbox[1] + o.bbox[3]) / 2.0;
        let mut rows: Vec<Vec<&PageObject>> = Vec::new();
        for o in lines {
            let first = rows.last().map(|r| r[0]);
            match first.filter(|f| (mid(o) - mid(f)).abs() < (f.bbox[3] - f.bbox[1]) / 2.0) {
                Some(_) => rows.last_mut().unwrap().push(o),
                None => rows.push(vec![o]),
            }
        }
        (rows.into_iter())
            .flat_map(|mut row| {
                row.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
                row
            })
            .filter_map(|o| o.text.clone())
            .collect()
    }

    /// After an insertion: what was put down is at the end of the page's objects, from
    /// object `from` on (the lines of new text, say), and is selected, as one.
    pub fn select_new(&mut self, pdf: &limarepdf_core::Pdf, page: usize, from: usize) {
        let n = self.objects(pdf, page).len();
        self.select_objects(page, from..n);
        self.insp = None;
    }

    fn hit(&self, page: usize, p: Pos2, tol: f32) -> Option<usize> {
        self.hit_where(page, p, tol, |_| true)
    }

    /// The line of page text under `p`, for editing it: recognised (invisible) text too
    /// while it is shown.
    fn text_hit(&self, page: usize, p: Pos2, tol: f32) -> Option<usize> {
        self.hit_where(page, p, tol, |o| o.kind == ObjectKind::Text)
    }

    /// The picture or shape under `p` that a click with the read tool selects: not page
    /// text or a group, and nothing covering most of the page (`area`, square points),
    /// such as a scanned page or a background, which the arrow still selects.
    fn read_hit(&self, page: usize, p: Pos2, tol: f32, area: f32) -> Option<usize> {
        self.hit_where(page, p, tol, |o| {
            let b = o.bbox;
            matches!(o.kind, ObjectKind::Image | ObjectKind::Path)
                && (b[2] - b[0]) * (b[3] - b[1]) < 0.8 * area
        })
    }

    /// Whether the tool moves and resizes what is selected: the arrow, and the read tool
    /// for all but page text (see [`Self::arrangeable`]).
    fn arranging(&self) -> bool {
        matches!(self.tool, Tool::Select | Tool::Read)
    }

    /// Whether the selected objects can be moved (and one resized) now: anything with the
    /// arrow; with the read tool, all but page text, except text just added (`loose`).
    fn arrangeable(&self) -> bool {
        let Some((_, held)) = self.selection.objects() else {
            return false;
        };
        let text = (held.iter()).any(|h| matches!(h.kind, ObjKind::Text | ObjKind::HiddenText));
        match self.tool {
            Tool::Select => true,
            Tool::Read => !text || self.selection.loose(),
            _ => false,
        }
    }

    /// What hides what is drawn before it at `p` on page `page`: the last picture or filled
    /// shape drawn whose box holds `p`, as a picture Word puts in front of text. Not one that
    /// shows what is under it ([`PageObject::see_through`], a highlight flattened into the
    /// page, say), a line's underline or strike-through, nor one covering most of the page,
    /// such as a scan with its recognised text under it or a background; none before the
    /// page is drawn. A turned one's box is its own box, turned (#238).
    fn cover_at(&self, page: usize, p: Pos2) -> Option<usize> {
        let objs = self.objs.get(&page)?;
        let area = *self.page_areas.get(&page)?;
        objs.iter().rposition(|o| {
            let b = o.bbox;
            let hides = match o.kind {
                ObjectKind::Image => true,
                ObjectKind::Path => o.has_fill && o.decorates.is_none(),
                _ => false,
            };
            hides
                && !o.see_through
                && on_object(o, p, 0.0)
                && (b[2] - b[0]) * (b[3] - b[1]) < 0.8 * area
        })
    }

    /// What hides the page text at `p` on page `page`: [`Self::cover_at`], when it is drawn
    /// after every line of text whose box holds `p`. A click there goes to it, not to the
    /// text it hides, with either tool.
    fn cover_over_text(&self, page: usize, p: Pos2) -> Option<usize> {
        let cover = self.cover_at(page, p)?;
        let objs = self.objs.get(&page)?;
        let on_text = |o: &PageObject| o.kind == ObjectKind::Text && on_object(o, p, 0.0);
        let last_text = objs.iter().rposition(on_text);
        last_text.is_none_or(|t| t < cover).then_some(cover)
    }

    /// The smallest object under `p` (within `tol`) that `keep` accepts; invisible text
    /// only while it is shown. A turned object is under `p` in its own box, turned, and is
    /// as small as that (#238). What a picture or a filled shape drawn after it hides there
    /// isn't under `p` ([`Self::cover_at`]). A line's underline or strike-through is its line
    /// ([`PageObject::decorates`]): a click on it selects the line.
    fn hit_where(
        &self,
        page: usize,
        p: Pos2,
        tol: f32,
        keep: impl Fn(&PageObject) -> bool,
    ) -> Option<usize> {
        let objs = self.objs.get(&page)?;
        let own = |i: usize| objs[i].decorates.filter(|&l| l < objs.len()).unwrap_or(i);
        let cover = self.cover_at(page, p);
        objs.iter()
            .enumerate()
            .filter(|&(i, o)| {
                let line = &objs[own(i)];
                keep(line)
                    && cover.is_none_or(|c| i >= c)
                    && (self.show_hidden || !line.hidden)
                    && on_object(o, p, tol)
            })
            .min_by(|(ia, a), (ib, b)| {
                (object_area(a).partial_cmp(&object_area(b)))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(ib.cmp(ia))
            })
            .map(|(i, _)| own(i))
    }

    /// Which handle of box `b`, turned `turn` degrees about its middle, `p` is on.
    fn handle_hit(&self, (b, turn): ([f32; 4], f32), p: Pos2, tol: f32) -> Option<usize> {
        (0..8).find(|&h| {
            let (x, y) = handle_at((b, turn), h);
            (p.x - x).abs() <= tol && (p.y - y).abs() <= tol
        })
    }

    fn default_style(&self) -> PathStyle {
        PathStyle {
            fill: self.fill_on.then_some(self.fill),
            stroke: self.stroke_on.then_some(self.stroke),
            line_width: self.width,
        }
    }

    pub fn style_for_new(&self) -> PathStyle {
        self.default_style()
    }

    /// The outline colour of a new shape drawn with the tools, `open` (a line or a polyline)
    /// or not: an open one always has its colour, with nothing else to draw (#436); a
    /// rectangle, ellipse, polygon or cloud has its outline if ticked.
    pub fn stroke_for(&self, open: bool) -> Option<[f32; 3]> {
        (open || self.stroke_on).then_some(self.stroke)
    }

    /// Overlays drawn whatever the tool: search matches (`current` is outlined) and, when
    /// switched on, recognised (invisible) text, each line in blue over the print it was
    /// read from, which is faded under it, in the font it is written in, stretched along
    /// the line as it is written. `r` and `k` as for [`Editor::page_ui`].
    #[allow(clippy::too_many_arguments)]
    pub fn overlay(
        &mut self,
        ui: &egui::Ui,
        pdf: &limarepdf_core::Pdf,
        page: usize,
        r: Rect,
        k: f32,
        matches: &[Match],
        current: Option<usize>,
    ) {
        // Invisible text hidden again is let go.
        let hidden = |h: &Selected| h.kind == ObjKind::HiddenText;
        let held = self.selection.objects().map_or(&[][..], |(_, held)| held);
        if !self.show_hidden && held.iter().any(hidden) {
            self.selection.let_go(hidden);
            self.insp = None;
        }
        let painter = ui.painter();
        let screen_rect = |b: [f32; 4]| {
            Rect::from_min_max(
                Pos2::new(r.min.x + b[0] * k, r.min.y + b[1] * k),
                Pos2::new(r.min.x + b[2] * k, r.min.y + b[3] * k),
            )
        };
        if self.show_hidden {
            self.paint_recognised(ui, pdf, page, r, k);
        }
        // A match broken across lines has a box on each; `current` is the current match's
        // hit, which may go on from the page before.
        for (hit, boxes) in matches {
            for b in boxes {
                let sr = screen_rect(*b).expand(1.0);
                painter.rect_filled(sr, 1.0, Color32::from_rgba_unmultiplied(255, 210, 0, 90));
                if current == Some(*hit) {
                    let orange = Stroke::new(2.0, Color32::from_rgb(230, 120, 0));
                    painter.rect_stroke(sr, 1.0, orange, StrokeKind::Outside);
                }
            }
        }
        self.show_match_note(ui.ctx(), page, r, k);
    }

    /// The recognised (invisible) text on `page`, drawn at `r`, `k` pixels per point: each
    /// line's print faded under it and its text in blue over it, as it is written (the
    /// line being edited is drawn by its editor), along the line whichever way it runs. The
    /// words OCR was unsure of (#353) are in orange, with a wavy line under them as a word
    /// spelt wrongly has.
    fn paint_recognised(
        &mut self,
        ui: &egui::Ui,
        pdf: &limarepdf_core::Pdf,
        page: usize,
        r: Rect,
        k: f32,
    ) {
        let (mode, lang) = (self.page_colours, self.lang.clone());
        let editing = (self.line_edit.as_ref())
            .filter(|le| le.page == page)
            .map(|le| le.id);
        let (painter, ctx) = (ui.painter(), ui.ctx());
        let paper = page_text::shown(mode, [1.0; 3]).gamma_multiply(0.7);
        let (blue, orange) = (recognised_blue(mode), uncertain_orange(mode));
        let colour = |c: [f32; 3]| if c == UNSURE_KEY { orange } else { blue };
        let to_screen = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
        let lines = (self.objects(pdf, page).iter().enumerate())
            .filter(|(_, o)| o.hidden && o.kind == ObjectKind::Text);
        for (i, o) in lines {
            let c = cover_round(o.bbox);
            let veil = Rect::from_min_max(to_screen(c[0], c[1]), to_screen(c[2], c[3]));
            painter.rect_filled(veil, 0.0, paper);
            let (Some(text), Some((x, y))) = (o.text.as_deref(), o.baseline) else {
                continue;
            };
            if editing == Some(i) || text.is_empty() {
                continue;
            }
            let pieces = marked_pieces(o, text);
            let runs = page_text::recognised_runs(ctx, &pieces, k, colour, lang.as_deref());
            let (g, ascent) = page_text::galley(ctx, text, &runs);
            let g = page_text::stretched(g, extent(o) * k);
            let (dx, dy) = o.dir.unwrap_or((1.0, 0.0));
            let angle = dy.atan2(dx);
            let turn = egui::emath::Rot2::from_angle(angle);
            // The first baseline on the line's.
            let pos = to_screen(x, y) - turn * Vec2::new(0.0, ascent);
            for &(a, b) in &o.uncertain {
                for (x0, x1, y, height) in crate::spell::rows_of(&g, a..b) {
                    let wave = crate::spell::wave_points(x0, x1, y, height);
                    let wave = wave.into_iter().map(|p| pos + turn * p.to_vec2());
                    let width = (height * 0.06).clamp(1.0, 2.0);
                    painter.add(egui::Shape::line(
                        wave.collect(),
                        Stroke::new(width, orange),
                    ));
                }
            }
            painter.add(egui::epaint::TextShape::new(pos, g, blue).with_angle(angle));
        }
    }

    /// Handle pointer interaction and draw overlays for one visible page. `r` is the page's screen rectangle
    /// and `k` the screen size of one PDF point. Returns the page's response, for its
    /// right-click menu.
    /// The picture being cropped on page `page` (#239), the page at `r`, `k` pixels per
    /// point. The page shows it whole ([`limarepdf_core::Pdf::whole_picture_snapshot`]); what
    /// its crop leaves out is dimmed, and the part that shows outlined, with the page crop's
    /// white handles on its edges and corners, turned with it. A handle dragged crops it, a
    /// drag on it moves it under its crop (Word), each one undo step. A press away from it
    /// ends cropping and goes on to do what it does there (false); otherwise the page takes
    /// nothing else (true).
    fn crop_ui(
        &mut self,
        ui: &egui::Ui,
        page: usize,
        r: Rect,
        k: f32,
        resp: &egui::Response,
    ) -> bool {
        let to_screen = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
        let to_pt = |p: Pos2| Pos2::new((p.x - r.min.x) / k, (p.y - r.min.y) / k);
        let Some(c) = self.picture_crop.as_ref() else {
            return false;
        };
        let (id, drag) = (c.id, c.drag);
        let objs = self.objs.get(&page).map_or(&[][..], |v| v);
        let Some(o) = objs.get(id).filter(|o| o.kind == ObjectKind::Image) else {
            self.picture_crop = None;
            return false;
        };
        let turn = o.turn;
        let at_rest = (o.uncropped.unwrap_or(o.frame), o.frame);
        let htol = 6.0 / k;
        // What a press at `p` takes: a handle of the crop, or the picture to move under it.
        let grab = |(whole, part): ([f32; 4], [f32; 4]), p: Pos2| {
            let near = |h: &usize| {
                let (x, y) = handle_at((part, turn), *h);
                (p.x - x).abs() <= htol && (p.y - y).abs() <= htol
            };
            match (0..8).find(near) {
                Some(h) => Some(Some(h)),
                None => frame::contains(whole, turn, (p.x, p.y), 0.0).then_some(None),
            }
        };
        let origin = ui.input(|i| i.pointer.press_origin()).map(to_pt);
        let pressed = match (resp.drag_started(), resp.clicked()) {
            (true, _) => origin,
            (_, true) => resp.interact_pointer_pos().map(to_pt),
            _ => None,
        };
        if let Some(p) = pressed.filter(|_| drag.is_none()) {
            match grab(at_rest, p) {
                None => {
                    self.picture_crop = None;
                    return false;
                }
                Some(handle) if resp.drag_started() => {
                    let d = CropDrag {
                        handle,
                        start: p,
                        turn,
                        from: at_rest,
                        now: at_rest,
                    };
                    if let Some(c) = self.picture_crop.as_mut() {
                        c.drag = Some(d);
                    }
                }
                // A click on it leaves it being cropped.
                Some(_) => {}
            }
        }
        let c = self.picture_crop.as_mut().expect("being cropped");
        if let Some(d) = c.drag.as_mut() {
            if let Some(p) = resp.interact_pointer_pos().map(to_pt) {
                let moved = (p.x - d.start.x, p.y - d.start.y);
                d.now = crop_dragged(d.from, d.turn, d.handle, moved);
            }
            if resp.drag_stopped() {
                let d = *d;
                c.drag = None;
                if d.now != d.from {
                    let (whole, part) = d.now;
                    let crop = Action::CropPicture(page, id, whole, part);
                    self.actions.push(crop);
                }
            }
        }
        let live = self.picture_crop.as_ref().and_then(|c| c.drag);
        let (whole, part) = live.map_or(at_rest, |d| d.now);
        let over = live.map(|d| d.handle).or_else(|| {
            let p = resp.hover_pos().map(to_pt)?;
            grab((whole, part), p)
        });
        if let Some(g) = over {
            ui.ctx().set_cursor_icon(match g {
                Some(h) => handle_cursor(h, turn),
                None => CursorIcon::Move,
            });
        }
        // What the crop leaves out dimmed: the whole picture's strips round the part, in its
        // own space, turned onto the page.
        let painter = ui.painter();
        let accent = ui.visuals().selection.stroke.color;
        let (w, p) = (whole, crop_unturned(whole, part, turn));
        let on_page = |x: f32, y: f32| {
            let (x, y) = frame::turned((x, y), frame::middle(whole), turn);
            to_screen(x, y)
        };
        let dim = Color32::from_black_alpha(110);
        for s in [
            [w[0], w[1], w[2], p[1]],
            [w[0], p[3], w[2], w[3]],
            [w[0], p[1], p[0], p[3]],
            [p[2], p[1], w[2], p[3]],
        ] {
            if s[2] > s[0] && s[3] > s[1] {
                let ring = [(s[0], s[1]), (s[2], s[1]), (s[2], s[3]), (s[0], s[3])];
                let ring = ring.map(|(x, y)| on_page(x, y)).to_vec();
                painter.add(egui::Shape::convex_polygon(ring, dim, Stroke::NONE));
            }
        }
        let faint = Stroke::new(1.0, accent.gamma_multiply(0.6));
        outline(painter, (whole, turn), to_screen, faint);
        outline(painter, (part, turn), to_screen, Stroke::new(1.5, accent));
        let half = 3.5 / k;
        for h in 0..8 {
            let (x, y) = handle_at((part, turn), h);
            let square = frame::corners([x - half, y - half, x + half, y + half], turn);
            let square = square.map(|(x, y)| to_screen(x, y)).to_vec();
            let edge = Stroke::new(1.0, accent);
            painter.add(egui::Shape::convex_polygon(square, Color32::WHITE, edge));
        }
        true
    }

    pub fn page_ui(
        &mut self,
        ui: &mut egui::Ui,
        pdf: &limarepdf_core::Pdf,
        tab_id: u64,
        page: usize,
        r: Rect,
        k: f32,
    ) -> egui::Response {
        let to_screen = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
        let to_pt = |p: Pos2| Pos2::new((p.x - r.min.x) / k, (p.y - r.min.y) / k);
        let click_pt = |resp: &egui::Response| resp.interact_pointer_pos().map(to_pt);
        self.zoom = k;
        self.on_handle = false;
        // Another object or nothing selected: the last one's changes are kept, even with
        // the inspector folded away.
        if self
            .insp
            .as_ref()
            .is_some_and(|i| Some(i.key) != self.sel())
        {
            self.sync_insp();
        }
        self.read_line_fonts(pdf, page);
        self.read_blocks(pdf, page);
        self.follow_then(pdf, page, k);
        self.sync_group();
        let screen_rect =
            |b: [f32; 4]| Rect::from_min_max(to_screen(b[0], b[1]), to_screen(b[2], b[3]));
        let id = ui.scope_id().with(("page-edit", tab_id, page));
        // Clicked and dragged, but no Tab stop (PB-32): the page's keys don't work while it
        // has the keyboard.
        let mut resp = ui.interact(r, id, Sense::CLICK | Sense::DRAG);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Unknown, true, format!("Page {}", page + 1))
        });
        if resp.secondary_clicked() {
            let p = resp.interact_pointer_pos().map(to_pt);
            let area = (r.width() / k) * (r.height() / k);
            self.select_for_menu(pdf, page, p, 3.0 / k, area);
            self.point_menu = p.and_then(|p| self.point_menu_at(page, p, k));
        }
        // A picture being cropped (#239): its page takes only the crop's drags, unless a
        // press away ends it; a press on another page ends it too.
        if let Some(on) = self.picture_crop.as_ref().map(|c| c.page) {
            if on == page {
                self.objects(pdf, page);
                if self.crop_ui(ui, page, r, k, &resp) {
                    return resp;
                }
            } else if resp.clicked() || resp.drag_started() {
                self.picture_crop = None;
            }
        }
        // Links are followed with a click in the read tool, and with Ctrl+click in the
        // editing tools, so they don't get in the way of editing. A drag that starts on a
        // link still selects text.
        let selecting = self.tool == Tool::Read;
        let mut over_link = false;
        let ctrl = ui.input(|i| i.modifiers.command);
        // Form fields are filled in the same way, and sit above links; the Text tool fills
        // them with a plain click too, typing in a field being what a click there means.
        let filling = (selecting || ctrl) && !self.dragging();
        let typing_tool = self.tool == Tool::Text && !self.dragging();
        let over_field = (self.form).page_ui(
            ui,
            pdf,
            page,
            r,
            k,
            &resp,
            filling || typing_tool,
            &mut self.actions,
        );
        if over_field {
            // New text being typed is kept, as a click elsewhere keeps it.
            if typing_tool && resp.clicked() {
                self.finish_adding();
            }
            if !selecting || resp.clicked() {
                return resp;
            }
            over_link = true;
        } else if filling {
            let link = (resp.hover_pos().map(to_pt))
                .and_then(|p| self.page_links(pdf, page).iter().find(|l| on_link(l, p)));
            // A link LimarePDF doesn't follow says what it does, and the page goes on
            // taking clicks there as if it weren't there.
            if let Some(LinkTarget::Unfollowed(u)) = link.map(|l| &l.target) {
                resp = resp.on_hover_text_at_pointer(unfollowed(u));
            } else if let Some(link) = link {
                let target = link.target.clone();
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                over_link = true;
                resp = resp.on_hover_text_at_pointer(link_tip(&target));
                if resp.clicked() {
                    self.follow = Some(target);
                    return resp;
                }
                // Holding Ctrl over a link sets an editing tool aside.
                if !selecting {
                    return resp;
                }
            }
        }
        self.objects(pdf, page);
        let painter = ui.painter().clone();
        let accent = ui.visuals().selection.bg_fill;
        let shading = theme::text_shading(ui.visuals().dark_mode);
        let accent_strong = ui.visuals().selection.stroke.color;
        let hover_pt = resp.hover_pos().map(to_pt);
        let tol = 3.0 / k;
        let htol = 6.0 / k;
        let shift = ui.input(|i| i.modifiers.shift);
        // Alt moves and resizes freely, without snapping.
        let keys = (shift, ui.input(|i| i.modifiers.alt));
        let size = (r.width() / k, r.height() / k);
        let area = size.0 * size.1;
        self.page_areas.insert(page, area);
        // Where a drag with the arrow or the read tool begins, the frame it does: once the
        // pointer has gone further from the press than a click can. One let go before that,
        // however long it was held, is a click there.
        let origin = ui.input(|i| i.pointer.press_origin());
        let far = {
            let click = ui.ctx().options(|o| o.input_options.max_click_dist);
            let at = ui.input(|i| i.pointer.latest_pos());
            origin.zip(at).is_some_and(|(a, b)| a.distance(b) > click)
        };
        if resp.drag_started() {
            self.still = origin.map(|p| (page, to_pt(p)));
        }
        let ours = |s: &mut (usize, Pos2)| s.0 == page;
        let begins = ((resp.drag_started() || resp.dragged()) && far)
            .then(|| self.still.take_if(ours).map(|s| s.1))
            .flatten();
        let still_click = (resp.drag_stopped())
            .then(|| self.still.take_if(ours).map(|s| s.1))
            .flatten();

        // current selection box on this page: an object's, or an annotation's that the
        // arrow can move
        self.annots(pdf, page);
        // A redaction mark the pointer is over shows its look once applied (#253).
        let pointing = hover_pt.filter(|_| !resp.dragged());
        self.show_look(pdf, page, &painter, (r.min, k), pointing);
        let sel_here = self.sel().filter(|s| s.0 == page);
        // The objects selected here, as shown, and the box round them all.
        let held_here = self.held(page);
        let held_box = held_here.iter().map(|h| h.bbox).reduce(union);
        let on_held = |p: Pos2| {
            held_here.iter().any(|h| {
                let (b, turn) = h.sides();
                frame::contains(b, turn, (p.x, p.y), tol)
            })
        };
        let sel_annot = self
            .selected_annot()
            .filter(|a| a.page == page && self.arranging() && movable(a))
            .map(|a| (a.id, annot_sides(a), resizable(a)));
        // A selected line's two ends, which have handles instead of its box.
        let sel_line = self
            .selected_annot()
            .filter(|a| a.page == page && self.arranging() && movable(a))
            .filter(|a| a.kind == AnnotKind::Line)
            .and_then(|a| match a.paths.first()?.as_slice() {
                [p, q, ..] => Some((a.id, [p.0, p.1, q.0, q.1])),
                _ => None,
            });
        let end_hit = |p: Pos2| {
            let (_, e) = sel_line?;
            (0..2).find(|&i| p.distance(Pos2::new(e[2 * i], e[2 * i + 1])) <= htol)
        };
        // A selected drawing's, polygon's or polyline's box and strokes, a polygon's closed;
        // it has a rotate handle above its box.
        let by_points = |a: &&Annot| matches!(a.kind, AnnotKind::Polygon | AnnotKind::PolyLine);
        let sel_ink = self
            .selected_annot()
            .filter(|a| a.page == page && self.arranging() && movable(a) && turns_by_handle(a))
            .filter(|a| !turns_on_own_box(a))
            .map(|a| (a.id, a.bbox, a.paths.clone(), a.kind == AnnotKind::Polygon));
        // A selected rectangle, ellipse or text box, which turns on its own box (#247): as it
        // is shown, turned along while its turn handle is dragged.
        let sel_turned = (self.selected_annot())
            .filter(|a| a.page == page && self.arranging() && movable(a))
            .and_then(|a| {
                let mut s = own_turn(a)?;
                let d = self.drag.as_ref().filter(|d| d.annot == Some(a.id));
                if let Some(d) = d.filter(|d| matches!(d.mode, Mode::Rotate)) {
                    s.turn = frame::normal(s.turn + d.cur[0]);
                }
                Some((a.id, s))
            });
        // A selected polygon's or polyline's points, each with a round handle that moves it
        // (#243), and whether it is closed: the handle nearest the pointer takes a press
        // there.
        let sel_poly = (self.selected_annot())
            .filter(|a| a.page == page && self.arranging() && movable(a) && by_points(a))
            .and_then(|a| Some((a.id, a.paths.first()?.clone(), a.kind == AnnotKind::Polygon)));
        let point_hit = |p: Pos2| {
            let (_, pts, _) = sel_poly.as_ref()?;
            let dist = |(i, q): (usize, &(f32, f32))| (i, p.distance(Pos2::new(q.0, q.1)));
            let all = pts.iter().enumerate().map(dist);
            let near = all.min_by(|a, b| a.1.total_cmp(&b.1));
            near.filter(|n| n.1 <= htol).map(|n| n.0)
        };
        // A selected callout's line: its point and its knee each have a round handle that
        // moves it, its end following to the box (#243).
        let sel_callout = (self.selected_annot())
            .filter(|a| a.page == page && self.arranging() && movable(a))
            .and_then(|a| Some((a.id, a.callout.as_ref()?.line.clone(), annot_sides(a).0)));
        let callout_hit = |p: Pos2| {
            let (_, line, _) = sel_callout.as_ref()?;
            let handles = line.len().saturating_sub(1);
            (0..handles).find(|&i| p.distance(Pos2::new(line[i].0, line[i].1)) <= htol)
        };
        let rotate_at = |b: [f32; 4]| Pos2::new((b[0] + b[2]) / 2.0, b[1] - ROTATE_GAP / k);
        let sel_note = self
            .selected_annot()
            .is_some_and(|a| a.kind == AnnotKind::Note);
        let sel_held = sel_here.and_then(|(_, id)| held_here.iter().find(|h| h.id == id));
        // The box with the selection's outline, and how far it is turned (#238).
        // A rectangle, ellipse or text box on its own sides when tilted, and turned along by
        // its handle (#247); a tilted one moved or resized along its own sides.
        // A callout's on its box, without its line (#243).
        let sel_box = sel_held.map(Shown::sides).or_else(|| {
            let (id, (b, turn), _) = sel_annot?;
            let d = self.drag.as_ref().filter(|d| d.annot == Some(id));
            let turning = d.is_some_and(|d| matches!(d.mode, Mode::Rotate));
            if let Some((_, s)) = sel_turned.filter(|_| turning) {
                return Some((s.frame, s.turn));
            }
            let d = d.filter(|d| !matches!(d.mode, Mode::Rotate | Mode::Point(_)));
            let b = d.map_or(b, |d| d.cur);
            match tilted(turn) {
                true => Some((b, turn)),
                false => Some((shown_box(sel_note, b, k), 0.0)),
            }
        });
        // The box that has handles: not a note's, nor page text's with the read tool, nor
        // several objects' (they move together, one resizes alone).
        let sized_box = sel_box.filter(|_| match sel_annot {
            Some((_, _, r)) => r,
            None => sel_here.is_some() && self.arrangeable(),
        });
        // An object with handles has a turn handle above its own box's top, as a drawing
        // has above its box (#238): the object, its top's middle and the handle.
        let knob = (sel_held.filter(|_| sel_annot.is_none() && sized_box.is_some()))
            .map(|h| (*h, h.knob(ROTATE_GAP / k)));
        // A rectangle's, ellipse's or text box's, as an object's (#247).
        let annot_knob = sel_turned.map(|(id, s)| (id, s, s.knob(ROTATE_GAP / k)));
        let rotate_hit = |p: Pos2| {
            let at = |(_, b, _, _): &(_, [f32; 4], _, _)| p.distance(rotate_at(*b)) <= htol;
            let ink = sel_ink.as_ref().is_some_and(at);
            let own = annot_knob.is_some_and(|(_, _, (_, at))| p.distance(at) <= htol);
            ink || own || knob.is_some_and(|(_, (_, at))| p.distance(at) <= htol)
        };
        let on_point =
            |p: Pos2| end_hit(p).is_some() || point_hit(p).is_some() || callout_hit(p).is_some();
        // With the read tool, a press on the selected item (or its handles) moves it.
        let grabs = |ed: &mut Self, p: Pos2| {
            let on_handle = sized_box.is_some_and(|b| ed.handle_hit(b, p, htol).is_some());
            let on_annot = sel_annot.is_some_and(|(id, _, _)| {
                ed.annot_at(pdf, page, p).is_some_and(|a| a.id == id)
                    || ed.selected_annot().is_some_and(|a| in_mark_box(a, p))
            });
            let on_object = ed.arrangeable() && on_held(p);
            // One of several comments selected, which move together (#246).
            let on_annots = ed.arranging() && ed.on_annots(pdf, page, p);
            on_handle || on_annot || on_object || on_annots || rotate_hit(p) || on_point(p)
        };
        // On a handle where the pointer is, a guide in front of the page or not (#242).
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let handle_here = pointer.filter(|p| r.contains(*p)).map(to_pt);
        let handle_here = handle_here.is_some_and(|p| {
            let sized = sized_box.is_some_and(|b| self.handle_hit(b, p, htol).is_some());
            let field = self.field_handle(page, p, htol).is_some();
            sized || field || rotate_hit(p) || on_point(p)
        });
        self.on_handle = handle_here;
        // A tilted rectangle or ellipse is moved and resized by its own box (#247), a
        // callout by its box (#243).
        let annot_drag = |a: &Annot, mode: Mode, start: Pos2| {
            let (b, turn) = annot_sides(a);
            Drag {
                page,
                id: 0,
                annot: Some(a.id),
                fields: Vec::new(),
                annots: Vec::new(),
                mode,
                start,
                orig: b,
                cur: b,
                group: Vec::new(),
                snapping: Snapping::default(),
                turn,
            }
        };
        // A press at `p` starts moving, resizing or turning: by the selected item's
        // handles; else with the arrow whatever is under it, which is selected, and with
        // the read tool the selected item itself (see `grabs`); on one of several comments
        // selected, with Shift too, all of them (#246). With the arrow, a press on nothing,
        // on a background not selected, or with Shift away from the objects selected,
        // starts a rectangle that selects what is wholly inside it.
        let start_arrange = |ed: &mut Self, p: Pos2, read: bool| {
            let h = sized_box.and_then(|b| ed.handle_hit(b, p, htol));
            let selected = ed.selected_annot().filter(|_| sel_annot.is_some()).cloned();
            let under = ed.hit(page, p, tol);
            if let Some((id, _, paths, _)) = sel_ink.as_ref().filter(|_| rotate_hit(p)) {
                ed.drag = Some(Drag {
                    page,
                    id: 0,
                    annot: Some(*id),
                    fields: Vec::new(),
                    annots: Vec::new(),
                    mode: Mode::Rotate,
                    start: p,
                    orig: points_box(paths),
                    cur: [0.0; 4],
                    group: Vec::new(),
                    snapping: Snapping::default(),
                    turn: 0.0,
                });
            } else if let Some((id, s, _)) =
                annot_knob.filter(|(_, _, (_, at))| p.distance(*at) <= htol)
            {
                // Turned about its own box's middle, from the turn it has (#247).
                ed.drag = Some(Drag {
                    page,
                    id: 0,
                    annot: Some(id),
                    fields: Vec::new(),
                    annots: Vec::new(),
                    mode: Mode::Rotate,
                    start: p,
                    orig: s.frame,
                    cur: [0.0; 4],
                    group: Vec::new(),
                    snapping: Snapping::default(),
                    turn: s.turn,
                });
            } else if let Some((h, _)) = knob.filter(|(_, (_, at))| p.distance(*at) <= htol) {
                // Turned about its own box's middle, from the turn it has.
                ed.drag = Some(Drag {
                    page,
                    id: h.id,
                    annot: None,
                    fields: Vec::new(),
                    annots: Vec::new(),
                    mode: Mode::Rotate,
                    start: p,
                    orig: h.frame,
                    cur: [0.0; 4],
                    group: Vec::new(),
                    snapping: Snapping::default(),
                    turn: h.turn,
                });
            } else if let (Some(i), Some((id, ends))) = (end_hit(p), sel_line) {
                ed.drag = Some(Drag {
                    page,
                    id: 0,
                    annot: Some(id),
                    fields: Vec::new(),
                    annots: Vec::new(),
                    mode: Mode::End(i),
                    start: p,
                    orig: ends,
                    cur: ends,
                    group: Vec::new(),
                    snapping: Snapping::default(),
                    turn: 0.0,
                });
            } else if let (Some(i), Some((id, pts, closed))) = (point_hit(p), &sel_poly) {
                // A point's handle before the box's, where one sits on the other (Q2): with
                // Shift, its side from the point before it (a polyline's first, after it).
                let n = pts.len();
                let from = match i {
                    0 if !closed => 1.min(n - 1),
                    0 => n - 1,
                    _ => i - 1,
                };
                let (q, o) = (pts[i], pts[from]);
                ed.drag = Some(Drag {
                    page,
                    id: 0,
                    annot: Some(*id),
                    fields: Vec::new(),
                    annots: Vec::new(),
                    mode: Mode::Point(i),
                    start: p,
                    orig: [q.0, q.1, o.0, o.1],
                    cur: [q.0, q.1, o.0, o.1],
                    group: Vec::new(),
                    snapping: Snapping::default(),
                    turn: 0.0,
                });
            } else if let (Some(i), Some((id, line, _))) = (callout_hit(p), &sel_callout) {
                // A callout's point or knee (#243), before its box's handles: with Shift, its
                // side from the other at 45° steps.
                let (q, o) = (line[i], line[1 - i]);
                ed.drag = Some(Drag {
                    page,
                    id: 0,
                    annot: Some(*id),
                    fields: Vec::new(),
                    annots: Vec::new(),
                    mode: Mode::Point(i),
                    start: p,
                    orig: [q.0, q.1, o.0, o.1],
                    cur: [q.0, q.1, o.0, o.1],
                    group: Vec::new(),
                    snapping: Snapping::default(),
                    turn: 0.0,
                });
            } else if let (Some(h), Some(a)) = (h, &selected) {
                ed.drag = Some(annot_drag(a, Mode::Handle(h), p));
            } else if let (Some(h), Some((_, id))) = (h, sel_here) {
                ed.start_drag(page, id, Mode::Handle(h), p);
            } else if ed.on_annots(pdf, page, p) {
                ed.start_annots_move(page, p);
            } else if read {
                match &selected {
                    Some(a) => ed.drag = Some(annot_drag(a, move_mode(a, p), p)),
                    None => ed.start_move(page, p),
                }
            } else if shift {
                match under.filter(|&i| ed.selection.holds(page, i)) {
                    Some(_) => ed.start_move(page, p),
                    None => ed.start_marquee(page, p, true),
                }
            } else if let Some(a) = selected.as_ref().filter(|a| in_mark_box(a, p)) {
                ed.drag = Some(annot_drag(a, Mode::Move, p));
            } else if let Some(a) = ed.annot_at(pdf, page, p).cloned() {
                ed.selection = Selection::Annot { page, id: a.id };
                if movable(&a) {
                    ed.drag = Some(annot_drag(&a, move_mode(&a, p), p));
                }
            } else if under.is_some_and(|i| ed.selection.holds(page, i)) {
                ed.start_move(page, p);
            } else if let Some(i) = under.filter(|&i| !ed.background(page, i, area)) {
                ed.select_object(page, i);
                ed.start_move(page, p);
            } else {
                ed.start_marquee(page, p, false);
            }
        };
        // A scan's text just made editable (#347): the line clicked opens, as the click opens
        // one on any page.
        let opening = self.scan_line.take_if(|c| c.page == page);
        if let Some(c) = opening.filter(|_| !self.typing_on_page()) {
            if let Some(i) = self.text_hit(page, c.at, tol) {
                let words = self.words(pdf, page).to_vec();
                let pick = match c.word {
                    true => self.word_pick(page, i, c.at, &words),
                    false => Pick::At(c.at, false),
                };
                self.start_text_edit(pdf, page, i, pick);
            }
        }
        // The uncertain word to check (#353): its line opens with it selected.
        let check = self.check.filter(|c| c.page == page && !c.open);
        if let Some(c) = check.filter(|_| !self.typing_on_page()) {
            self.objects(pdf, page);
            let (a, b) = c.word;
            self.start_line_edit(page, c.id, Pick::Chars(a, b));
            self.check = Some(Check { open: true, ..c });
        }
        if let Some((c, _)) = self.scan_ask {
            self.scan_question(ui.ctx(), page, to_screen(c.at.x, c.at.y));
        }
        if let Some(n) = self.picture_note {
            self.picture_note_ui(ui.ctx(), page, to_screen(n.at.x, n.at.y));
        }
        // Typing new text, a note or text box, or a line of page text: it takes the
        // keyboard and the pointer, drawn in the fonts core sets it in for the document's
        // language.
        if self.typing_on_page() {
            self.lang = pdf.language();
        }
        if self.adding_ui(ui, page, r, k)
            || self.writing_ui(ui, pdf, page, r, k)
            || self.line_edit_ui(ui, page, r, k)
            || self.para_ui(ui, page, r, k)
        {
            return resp;
        }
        let ctrl_annot = click_pt(&resp)
            .filter(|_| ctrl && resp.clicked())
            .filter(|_| Tool::ANNOTATE.contains(&self.tool) || self.tool == Tool::Sign)
            .and_then(|p| self.annot_at(pdf, page, p))
            .map(|a| a.id);

        match self.tool {
            // Ctrl+click on an annotation selects it in the annotation tools; Ctrl+Shift+click
            // adds it to those selected or takes it out (#246).
            _ if ctrl_annot.is_some() => match ctrl_annot {
                Some(id) if shift => self.shift_annot(page, id),
                Some(id) => self.selection = Selection::Annot { page, id },
                None => {}
            },
            Tool::Link => {
                if let Some(tip) = self.link_tool(ui, pdf, page, &resp, r, k) {
                    resp = resp.on_hover_text_at_pointer(tip);
                }
            }
            Tool::Field(kind) => {
                let click = (resp.clicked())
                    .then(|| resp.interact_pointer_pos().map(to_pt))
                    .flatten()
                    .or(still_click);
                let at = making::Pointer {
                    hover: hover_pt,
                    begins,
                    click,
                    shift,
                };
                let tip = self.field_tool(ui, pdf, page, &resp, (r, k), kind, at, keys);
                if let Some(tip) = tip {
                    resp = resp.on_hover_text_at_pointer(tip);
                }
            }
            Tool::Select => {
                // A click selects what is under it, alone; Shift+click adds an object or a
                // comment to those of its kind selected, or takes it out (#246), and does
                // nothing on a field.
                let click = (resp.clicked())
                    .then(|| resp.interact_pointer_pos().map(to_pt))
                    .flatten()
                    .or(still_click);
                // Form fields first, as a form is made (#231); a comment over one is the
                // comment's.
                let at = making::Pointer {
                    hover: hover_pt,
                    begins,
                    click,
                    shift,
                };
                let took = self.fields_ui(ui, pdf, page, k, at);
                if let Some(tip) = took.tip.filter(|_| !self.dragging()) {
                    resp = resp.on_hover_text_at_pointer(tip);
                }
                if let Some(p) = hover_pt.filter(|_| !took.hover) {
                    let over_handle =
                        sized_box.and_then(|b| self.handle_hit(b, p, htol).map(|h| (h, b.1)));
                    let over_annot = self.annot_at(pdf, page, p).cloned();
                    if rotate_hit(p) && !self.dragging() {
                        rotate_cursor(ui.ctx());
                    } else if on_point(p) {
                        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                    } else if let Some((h, turn)) = over_handle {
                        ui.ctx().set_cursor_icon(handle_cursor(h, turn));
                    } else if let Some(a) = over_annot {
                        if movable(&a) {
                            ui.ctx().set_cursor_icon(CursorIcon::Grab);
                        }
                        if !self.dragging() {
                            resp = resp.on_hover_text_at_pointer(annot_tip(&a));
                        }
                    } else if let Some(i) = self.hit(page, p, tol).filter(|_| !self.dragging()) {
                        // A drag moves what is selected, or what isn't but for a
                        // background, which a drag draws a rectangle over instead.
                        let held = self.selection.holds(page, i);
                        if held || !self.background(page, i, area) {
                            ui.ctx().set_cursor_icon(CursorIcon::Grab);
                        }
                        if !held {
                            if let Some(o) = self.objs.get(&page).and_then(|v| v.get(i)) {
                                let st = Stroke::new(1.0, accent_strong.gamma_multiply(0.7));
                                outline(&painter, object_sides(o), to_screen, st);
                            }
                        }
                    }
                }
                if let Some(p) = begins.filter(|_| !took.press) {
                    start_arrange(self, p, false);
                }
                if resp.dragged() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        match self.marquee.as_mut().filter(|m| m.page == page) {
                            Some(m) => m.cur = to_pt(pos),
                            None => self.drag_to(ui.ctx(), page, to_pt(pos), keys, size),
                        }
                    }
                }
                if resp.drag_stopped() {
                    self.marquee_done(page);
                    self.drag_done(page);
                }
                if let Some(p) = click.filter(|_| !took.click) {
                    let h = sized_box.and_then(|b| self.handle_hit(b, p, htol));
                    if h.is_none() {
                        let annot = self.annot_at(pdf, page, p).map(|a| a.id);
                        match (annot, self.hit(page, p, tol)) {
                            (Some(id), _) if shift => self.shift_annot(page, id),
                            (Some(id), _) => self.selection = Selection::Annot { page, id },
                            (None, Some(i)) if shift => self.toggle_object(page, i),
                            (None, Some(i)) => self.select_object(page, i),
                            (None, None) if shift => {}
                            (None, None) => {
                                self.selection.clear_object();
                                self.selection.clear_annot();
                                self.selection.clear_field();
                            }
                        }
                    }
                }
                if resp.double_clicked() && self.selection.annot().is_some() {
                    // A file attachment's file opens, as Acrobat's (#245).
                    let attached = (self.selected_annot())
                        .filter(|a| a.kind == AnnotKind::Attachment)
                        .map(|a| (a.page, a.id));
                    match attached {
                        Some((p, id)) => self.actions.push(Action::OpenAttached(p, id)),
                        None => self.write_selected(),
                    }
                } else if resp.double_clicked() {
                    // On page text: edit its line there, the word selected, as the read tool
                    // does.
                    let text = self
                        .selected_object()
                        .is_some_and(|o| o.kind == ObjectKind::Text);
                    let at = resp.interact_pointer_pos().map(to_pt);
                    if let (true, Some((on, i)), Some(p)) = (text, self.sel(), at) {
                        let words = self.words(pdf, on).to_vec();
                        let pick = self.word_pick(on, i, p, &words);
                        self.start_text_edit(pdf, on, i, pick);
                    }
                }
            }
            Tool::Read => {
                let words = self.words(pdf, page).to_vec();
                let inside =
                    |p: Pos2, b: [f32; 4]| p.x >= b[0] && p.x <= b[2] && p.y >= b[1] && p.y <= b[3];
                let lines = Self::line_boxes(&words);
                // On a line's words, unless a picture or shape in front of them hides them
                // there.
                let on_text = |ed: &Self, p: Pos2| {
                    lines.iter().any(|&b| inside(p, b)) && ed.cover_over_text(page, p).is_none()
                };
                // Pictures and shapes a click selects; not ones covering most of the page.
                let object_at = |ed: &Self, p: Pos2| {
                    let i = ed.read_hit(page, p, tol, area)?;
                    (!on_text(ed, p)).then_some(i)
                };
                if let Some(p) = hover_pt.filter(|_| !over_link && !self.text_drag) {
                    let handle =
                        sized_box.and_then(|b| self.handle_hit(b, p, htol).map(|h| (h, b.1)));
                    if rotate_hit(p) && !self.dragging() {
                        rotate_cursor(ui.ctx());
                    } else if on_point(p) {
                        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                    } else if let Some((h, turn)) = handle {
                        ui.ctx().set_cursor_icon(handle_cursor(h, turn));
                    } else if grabs(self, p) {
                        ui.ctx().set_cursor_icon(CursorIcon::Grab);
                    } else if on_text(self, p) {
                        ui.ctx().set_cursor_icon(CursorIcon::Text);
                    } else if let Some(i) =
                        object_at(self, p).filter(|&i| !self.selection.holds(page, i))
                    {
                        // What a click would select is outlined.
                        if let Some(o) = self.objs.get(&page).and_then(|v| v.get(i)) {
                            let st = Stroke::new(1.0, accent_strong.gamma_multiply(0.7));
                            outline(&painter, object_sides(o), to_screen, st);
                        }
                    }
                }
                let nearest = |p: Option<Pos2>| p.and_then(|p| Self::nearest_word(&words, p));
                // A drag selects the words between the press and the pointer, in reading
                // order, across pages: whichever visible page the pointer is over (held
                // inside the view, which scrolls at its edges) moves the end. A drag that
                // starts on the selected pictures, shapes or comment moves them instead. A
                // click clears or selects a picture, shape or comment, Shift+click
                // extends the words or adds a picture or shape, a double-click edits a
                // line of page text (or selects a word of text that isn't one, such as
                // recognised text) and a triple-click selects a line; off the text,
                // neither selects anything.
                if let Some(p) = begins {
                    if grabs(self, p) {
                        start_arrange(self, p, true);
                    } else {
                        if let Some(i) = self.cover_over_text(page, p) {
                            // Not the words it hides.
                            if !self.selection.holds(page, i) {
                                self.select_object(page, i);
                            }
                        } else {
                            self.start_word_drag(page, Some(p), &words);
                        }
                        // On a picture whose text isn't recognised: a note if it ends there.
                        self.picture_drag = self.unread_picture(page, p).map(|b| (page, b));
                    }
                }
                if self.drag.is_some() {
                    if resp.dragged() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            self.drag_to(ui.ctx(), page, to_pt(pos), keys, size);
                        }
                    }
                    if resp.drag_stopped() {
                        self.drag_done(page);
                    }
                }
                self.follow_word_drag(ui, pdf, page, r, k, &resp, &words);
                // A drag within a picture whose text isn't recognised selects none of its
                // text, and the words nearest it aren't what was dragged over: it offers to
                // recognise the picture instead (#369).
                if resp.drag_stopped() {
                    let last = || ui.input(|i| i.pointer.latest_pos());
                    let end = resp.interact_pointer_pos().or_else(last).map(to_pt);
                    let held = self.picture_drag.take().filter(|d| d.0 == page);
                    if let (Some((_, bbox)), Some(at)) = (held, end) {
                        let b = bbox;
                        if at.x >= b[0] && at.x <= b[2] && at.y >= b[1] && at.y <= b[3] {
                            self.selection.clear_words();
                            self.picture_note = Some(PictureNote {
                                page,
                                bbox,
                                at,
                                fresh: true,
                            });
                        }
                    }
                }
                let click_at = || resp.interact_pointer_pos().map(to_pt);
                let on_line = |p: Option<Pos2>| p.and_then(|p| Self::word_on_line(&words, p, tol));
                let in_front = click_at().and_then(|p| self.cover_over_text(page, p));
                if resp.triple_clicked() && in_front.is_none() {
                    let line = on_line(click_at()).and_then(|i| Self::line_of(&words, i));
                    if let Some((a, b)) = line {
                        self.selection = Selection::Words {
                            anchor: (page, a),
                            end: (page, b),
                        };
                    }
                } else if resp.double_clicked() {
                    // On a note or text box, open it for typing; on page text, edit its
                    // line there; on a scan's print, make its text editable (#347), as on a
                    // picture whose text isn't recognised (#369); else select a word.
                    let line = click_at().and_then(|p| Some((p, self.text_hit(page, p, tol)?)));
                    let scan = click_at().filter(|&p| self.on_scan(pdf, page, p, tol));
                    let picture = (click_at())
                        .filter(|_| line.is_none() && scan.is_none())
                        .and_then(|p| Some((p, self.unread_picture(page, p)?)));
                    let annot = click_at().and_then(|p| self.annot_at(pdf, page, p));
                    // A file attachment's file opens, as Acrobat's (#245).
                    let attached =
                        (annot.filter(|a| a.kind == AnnotKind::Attachment)).map(|a| a.id);
                    let typed = annot.filter(|a| writable(a)).map(|a| a.id);
                    if let Some(id) = attached {
                        self.selection = Selection::Annot { page, id };
                        self.actions.push(Action::OpenAttached(page, id));
                    } else if let Some(id) = typed {
                        self.selection = Selection::Annot { page, id };
                        self.write_selected();
                    } else if picture.is_some_and(|(at, b)| {
                        self.scan_edit(ScanClick {
                            page,
                            at,
                            word: true,
                            area: Some(b),
                        })
                    }) {
                        // Its text being made editable, or asked first.
                    } else if let Some(i) = in_front {
                        // A picture in front of text: it is selected, the text it hides left.
                        if !self.selection.holds(page, i) {
                            self.select_object(page, i);
                        }
                    } else if let Some((p, i)) = line {
                        let pick = self.word_pick(page, i, p, &words);
                        self.start_text_edit(pdf, page, i, pick);
                    } else if scan.is_some_and(|at| {
                        self.scan_edit(ScanClick {
                            page,
                            at,
                            word: true,
                            area: None,
                        })
                    }) {
                        // Its text being made editable, or asked first.
                    } else if let Some(i) = on_line(click_at()) {
                        self.selection = Selection::word((page, i));
                    }
                } else if let Some(p) = resp.clicked().then(click_at).flatten().or(still_click) {
                    // A click on a comment or markup selects it, as one off the text on a
                    // picture or shape does; a drag still selects the text under them.
                    // Shift+click extends the words selected; else, as with the arrow, it
                    // adds a comment, picture or shape to those of its kind selected or
                    // takes it out (#246), and changes nothing elsewhere.
                    let under = self.annot_at(pdf, page, p).map(|a| a.id);
                    let (annot, added) = match shift {
                        false => (under, None),
                        true => (None, under),
                    };
                    let object = object_at(self, p);
                    let extend = shift && self.selection.words().is_some();
                    let added = added.filter(|_| !extend);
                    match (annot, object, nearest(Some(p))) {
                        _ if added.is_some() => {
                            if let Some(id) = added {
                                self.shift_annot(page, id);
                            }
                        }
                        (Some(id), _, _) => self.selection = Selection::Annot { page, id },
                        (None, _, Some(i)) if extend => self.extend_words(pdf, (page, i)),
                        (None, Some(i), _) if shift => self.toggle_object(page, i),
                        (None, Some(i), _) => self.select_object(page, i),
                        _ if shift
                            && (self.selection.objects().is_some()
                                || self.selection.annots().is_some()) => {}
                        _ => {
                            self.selection.clear_words();
                            self.selection.clear_annot();
                            self.selection.clear_object();
                            // A link selected from its menu too (#445).
                            self.selection.clear_link();
                        }
                    }
                }
                if !over_link && !self.text_drag {
                    let tip = hover_pt
                        .and_then(|p| self.annot_at(pdf, page, p))
                        .map(annot_tip);
                    if let Some(tip) = tip {
                        resp = resp.on_hover_text_at_pointer(tip);
                    }
                }
                self.paint_words(&painter, page, &words, screen_rect, shading);
                self.words_note_at(ui.ctx(), page, &words, screen_rect);
            }
            Tool::Text => {
                ui.ctx().set_cursor_icon(CursorIcon::Text);
                // A drag selects text, as with the read tool, finishing new text first.
                let words = self.words(pdf, page).to_vec();
                if resp.drag_started() {
                    self.finish_adding();
                    let p = ui.input(|i| i.pointer.press_origin()).map(to_pt);
                    self.start_word_drag(page, p, &words);
                }
                self.follow_word_drag(ui, pdf, page, r, k, &resp, &words);
                self.paint_words(&painter, page, &words, screen_rect, shading);
                self.words_note_at(ui.ctx(), page, &words, screen_rect);
                if let Some(p) = click_pt(&resp).filter(|_| resp.clicked()) {
                    self.selection.clear_words();
                    if self.adding.as_ref().is_some_and(PageText::has_text) {
                        // A click elsewhere finishes the text being typed.
                        self.finish_adding();
                    } else if let Some(i) = self.text_hit(page, p, tol) {
                        // On page text: edit its line (or paragraph), the caret where clicked.
                        self.adding = None;
                        self.start_text_edit(pdf, page, i, Pick::At(p, false));
                    } else if self.by_edit_text
                        && self.on_scan(pdf, page, p, tol)
                        && self.scan_edit(ScanClick {
                            page,
                            at: p,
                            word: false,
                            area: None,
                        })
                    {
                        // Edit text on a scan's print: its text made editable (#347).
                        self.adding = None;
                    } else if self.by_edit_text
                        && (self.unread_picture(page, p)).is_some_and(|b| {
                            self.scan_edit(ScanClick {
                                page,
                                at: p,
                                word: false,
                                area: Some(b),
                            })
                        })
                    {
                        // Edit text on a picture whose text isn't recognised (#369).
                        self.adding = None;
                    } else {
                        // New text there; with nothing typed yet, it moves there.
                        let look = self.new_look();
                        let (at, align) = ((p.x, p.y), self.talign);
                        self.adding = Some(PageText::new(self.scope, page, at, look, align));
                    }
                }
            }
            Tool::Note => {
                ui.ctx().set_cursor_icon(CursorIcon::Cell);
                if let Some(p) = click_pt(&resp).filter(|_| resp.clicked()) {
                    // A click away from a note being typed (on another page) only closes
                    // it, as a click on its own page does.
                    let closed = self.note_closed == Some(ui.ctx().cumulative_pass_nr());
                    let picking = egui::Popup::is_any_open(ui.ctx())
                        || self.writing.as_ref().is_some_and(|w| w.picking);
                    if self.writing.is_some() || closed {
                        // A click that only closes a list or colour picker keeps it open.
                        if !picking {
                            self.finish_writing();
                        }
                    } else {
                        // The icon, drawn at a fixed size on screen from the note's top
                        // left corner, is centred on the click. The note itself is 20
                        // points.
                        let (x, y) = (p.x - NOTE_PX / 2.0 / k, p.y - NOTE_PX / 2.0 / k);
                        let rect = [x, y, x + 20.0, y + 20.0];
                        self.start_writing(Writing::new(page, true, rect, 0.0));
                    }
                }
                if let Some(a) = hover_pt.and_then(|p| self.annot_at(pdf, page, p)) {
                    resp = resp.on_hover_text_at_pointer(annot_tip(a));
                }
            }
            // The file is chosen once the click is taken (`Tab::apply_actions`).
            Tool::Attach => {
                ui.ctx().set_cursor_icon(CursorIcon::Cell);
                if let Some(p) = click_pt(&resp).filter(|_| resp.clicked()) {
                    self.actions.push(Action::AttachFile(page, (p.x, p.y)));
                }
                if let Some(a) = hover_pt.and_then(|p| self.annot_at(pdf, page, p)) {
                    resp = resp.on_hover_text_at_pointer(annot_tip(a));
                }
            }
            Tool::Image
            | Tool::Rect
            | Tool::Ellipse
            | Tool::Line
            | Tool::TextBox
            | Tool::Callout
            | Tool::Stamp
            | Tool::Redact
            | Tool::OcrArea
            | Tool::Sign
            | Tool::DigitalSign => {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                // The Callout tool takes where its line points first, a click there; then its
                // box, as the Text box tool's (#243's Q2).
                let point_first =
                    self.tool == Tool::Callout && self.callout_point.is_none_or(|(p, _)| p != page);
                if resp.drag_started() && !point_first {
                    if let Some(p) = ui.input(|i| i.pointer.press_origin()).map(to_pt) {
                        self.draw = Some(Draw {
                            page,
                            start: p,
                            cur: p,
                        });
                    }
                }
                // A picture keeps its proportions in the box dragged; Alt stretches it to fill
                // the box (#457).
                let picture = (self.pending_image.as_ref())
                    .filter(|_| self.tool == Tool::Image && !keys.1)
                    .map(|&(_, aspect)| aspect);
                if resp.dragged() {
                    if let (Some(d), Some(pos)) = (self.draw.as_mut(), resp.interact_pointer_pos())
                    {
                        if d.page == page {
                            d.cur = to_pt(pos);
                            if let Some(aspect) = picture {
                                d.cur = fit_aspect(d.start, d.cur, aspect);
                            } else if shift {
                                d.cur = constrain(self.tool, d.start, d.cur);
                            }
                        }
                    }
                }
                let mut finish: Option<(Pos2, Pos2)> = None;
                // A press held still and let go is a click there, however long it was held,
                // as with the arrow and the read tool (#436): not a box of no size.
                let click = (resp.clicked())
                    .then(|| resp.interact_pointer_pos().map(to_pt))
                    .flatten()
                    .or(still_click);
                if resp.drag_stopped() {
                    let drawn = self.draw.take().filter(|d| d.page == page);
                    if still_click.is_none() {
                        finish = drawn.map(|d| (d.start, d.cur));
                    }
                }
                if click.is_some() && self.tool == Tool::Sign {
                    // In an empty signature field, the item fills the field.
                    if let Some(p) = click {
                        let field = crate::signing::box_at(&pdf.empty_signature_boxes(page), p);
                        let place = match field {
                            Some(b) => StampPlace::Fill(b),
                            None => StampPlace::Centre(p.x, p.y),
                        };
                        self.place_sign(page, place);
                    }
                } else if click.is_some() && self.tool == Tool::DigitalSign {
                    // A click picks an empty signature field; anywhere else needs a box.
                    if let Some(p) = click {
                        let inside = |b: &[f32; 4]| {
                            let n = norm(*b);
                            p.x >= n[0] && p.x <= n[2] && p.y >= n[1] && p.y <= n[3]
                        };
                        let field = pdf.empty_signature_fields().into_iter().find(|f| {
                            f.widgets
                                .iter()
                                .any(|w| w.page == page && w.on_screen() && inside(&w.bbox))
                        });
                        match field {
                            Some(f) => {
                                self.digital_error = None;
                                self.digital_place = Some(SignPlace::Field(f.name));
                            }
                            None => {
                                self.digital_error = Some(
                                    "Click inside an empty signature field, or drag a box where \
                                     the signature goes."
                                        .into(),
                                )
                            }
                        }
                    }
                } else if click.is_some() && self.tool == Tool::Stamp {
                    if let Some(p) = click {
                        let at = StampPlace::Centre(p.x, p.y);
                        self.actions.push(Action::AddStamp(page, at));
                    }
                } else if let Some(p) = click.filter(|_| point_first) {
                    self.finish_writing();
                    self.callout_point = Some((page, p));
                } else if click.is_some() && !matches!(self.tool, Tool::Redact | Tool::OcrArea) {
                    // A click makes a default size; a redaction mark and an area to read
                    // have none.
                    if let Some(p) = click {
                        let (w, h) = match (self.tool, &self.pending_image) {
                            (Tool::Image, Some((_, aspect))) => (200.0, 200.0 / aspect.max(0.01)),
                            (Tool::Line, _) => (120.0, 0.0),
                            (Tool::TextBox | Tool::Callout, _) => {
                                (200.0, (self.box_style.size * 2.5).max(20.0))
                            }
                            _ => (120.0, 80.0),
                        };
                        finish = Some((p, Pos2::new(p.x + w, p.y + h)));
                    }
                }
                if let Some((a, b)) = finish {
                    let rect = [a.x, a.y, b.x, b.y];
                    let n = norm(rect);
                    let big =
                        self.tool == Tool::Line || ((n[2] - n[0]) > 2.0 && (n[3] - n[1]) > 2.0);
                    if big {
                        let shape = |s: Shape, b: [f32; 4]| {
                            if self.draw_permanent {
                                Action::AddShape(page, s, b)
                            } else {
                                Action::AddShapeAnnot(page, s, b)
                            }
                        };
                        match self.tool {
                            Tool::Image => self.actions.push(Action::AddImage(page, n)),
                            Tool::Rect => self.actions.push(shape(Shape::Rect, n)),
                            Tool::Ellipse => self.actions.push(shape(Shape::Ellipse, n)),
                            Tool::Line => self.actions.push(shape(Shape::Line, rect)),
                            Tool::Stamp => self
                                .actions
                                .push(Action::AddStamp(page, StampPlace::Fill(n))),
                            Tool::Redact => self.actions.push(Action::AddRedactMark(page, n)),
                            Tool::OcrArea => {
                                self.actions.push(Action::RecogniseArea(page, n, false))
                            }
                            Tool::Sign => self.place_sign(page, StampPlace::Fill(n)),
                            Tool::DigitalSign => {
                                if n[2] - n[0] >= MIN_SIGNATURE_BOX
                                    && n[3] - n[1] >= MIN_SIGNATURE_BOX
                                {
                                    self.digital_error = None;
                                    self.digital_place = Some(SignPlace::NewBox { page, rect: n });
                                } else {
                                    self.digital_error = Some(format!(
                                        "That box is too small: make it at least \
                                         {MIN_SIGNATURE_BOX} points wide and high."
                                    ));
                                }
                            }
                            Tool::TextBox => {
                                let size = self.box_style.size;
                                self.start_writing(Writing::new(page, false, n, size));
                            }
                            // Typing starts at once, the line shown to the box (#243's Q2).
                            Tool::Callout => {
                                if let Some((_, at)) = self.callout_point.take() {
                                    let size = self.box_style.size;
                                    self.start_writing(Writing {
                                        callout: Some((at.x, at.y)),
                                        ..Writing::new(page, false, n, size)
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(d) = &self.draw {
                    if d.page == page {
                        let (a, b) = (to_screen(d.start.x, d.start.y), to_screen(d.cur.x, d.cur.y));
                        let st = Stroke::new(1.5, accent_strong);
                        if self.tool == Tool::Line {
                            painter.line_segment([a, b], st);
                        } else {
                            let rr = Rect::from_two_pos(a, b);
                            painter.rect_filled(rr, 0.0, accent.gamma_multiply(0.3));
                            painter.rect_stroke(rr, 0.0, st, StrokeKind::Inside);
                        }
                    }
                }
                // The Callout tool's point, and its line to where the box goes: to the
                // pointer before the box is dragged, then to the box as it will be laid out.
                if let Some((_, at)) = self.callout_point.filter(|(p, _)| *p == page) {
                    let st = Stroke::new(1.5, accent_strong);
                    let drawn = self.draw.as_ref().filter(|d| d.page == page);
                    let line = match (drawn, hover_pt) {
                        (Some(d), _) => {
                            let b = norm([d.start.x, d.start.y, d.cur.x, d.cur.y]);
                            limarepdf_core::callout_line(b, (at.x, at.y))
                        }
                        (None, Some(h)) => vec![(at.x, at.y), (h.x, h.y)],
                        (None, None) => vec![(at.x, at.y)],
                    };
                    let pts: Vec<Pos2> = line.iter().map(|&(x, y)| to_screen(x, y)).collect();
                    painter.add(egui::Shape::line(pts, st));
                    let c = to_screen(at.x, at.y);
                    painter.circle_filled(c, 3.5, accent_strong);
                }
            }
            // A click for each corner, as Acrobat's Polygon, Cloud and Polyline tools (#243):
            // the shape so far shows, with the side to the pointer; a double-click, Enter or a
            // click on the first corner (a polygon's or a cloud's) finishes it, Backspace takes
            // back the last corner, Esc drops it ([`Editor::escape`]), Shift keeps a side at
            // steps of 45°. A press let go places a corner where it is let go, so one held
            // still is a click. Before any corner, a drag with the Cloud tool makes a
            // rectangular cloud (the plan's Q1). One page a shape: the others take no corners
            // meanwhile.
            Tool::Polygon | Tool::Cloud | Tool::Polyline => {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                let tool = self.tool;
                let closed = tool != Tool::Polyline;
                let elsewhere = self.corners.as_ref().is_some_and(|c| c.page != page);
                // Where the next corner goes: at `p`, a side kept at 45° steps with Shift.
                let next = |p: Pos2, corners: &Option<Corners>| {
                    let last = corners.as_ref().and_then(|c| c.points.last());
                    match last {
                        Some(&last) if shift => constrain(tool, last, p),
                        _ => p,
                    }
                };
                if let Some(start) = begins.filter(|_| tool == Tool::Cloud) {
                    if self.corners.is_none() {
                        self.draw = Some(Draw {
                            page,
                            start,
                            cur: start,
                        });
                    }
                }
                let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
                if resp.dragged() {
                    let d = self.draw.as_mut().filter(|d| d.page == page);
                    if let (Some(d), Some(pos)) = (d, pointer) {
                        d.cur = to_pt(pos);
                        if shift {
                            d.cur = constrain(Tool::Rect, d.start, d.cur);
                        }
                    }
                }
                let boxed = (resp.drag_stopped())
                    .then(|| self.draw.take())
                    .flatten()
                    .filter(|d| d.page == page);
                let mut finish = false;
                if let Some(d) = boxed {
                    let n = norm([d.start.x, d.start.y, d.cur.x, d.cur.y]);
                    if n[2] - n[0] > 2.0 && n[3] - n[1] > 2.0 {
                        let sides = vec![(n[0], n[1]), (n[2], n[1]), (n[2], n[3]), (n[0], n[3])];
                        self.actions.push(Action::AddPolygon(page, sides, tool));
                    }
                } else if !elsewhere && (resp.clicked() || resp.drag_stopped()) {
                    if let Some(p) = pointer.map(to_pt) {
                        let p = next(p, &self.corners);
                        let c = self.corners.get_or_insert_with(|| Corners {
                            page,
                            points: Vec::new(),
                        });
                        let first = c.points.first().copied();
                        let closing = closed && c.points.len() >= 3;
                        let on_first = closing && first.is_some_and(|f| f.distance(p) <= htol);
                        if resp.double_clicked() || on_first {
                            finish = true;
                        } else if c.points.last().is_none_or(|q| q.distance(p) > tol) {
                            c.points.push(p);
                        }
                    }
                }
                // Enter finishes and Backspace takes back the last corner, unless a box has the
                // keyboard.
                let here = self.corners.as_ref().is_some_and(|c| c.page == page);
                if here && !ui.ctx().egui_wants_keyboard_input() {
                    let (none, enter) = (egui::Modifiers::NONE, egui::Key::Enter);
                    finish |= ui.input_mut(|i| i.consume_key(none, enter));
                    if ui.input_mut(|i| i.consume_key(none, egui::Key::Backspace)) {
                        if let Some(c) = self.corners.as_mut() {
                            c.points.pop();
                        }
                        self.corners.take_if(|c| c.points.is_empty());
                    }
                }
                // Too few corners make nothing.
                if let Some(c) = finish.then(|| self.corners.take()).flatten() {
                    if c.points.len() >= fewest_points(closed) {
                        let points = c.points.iter().map(|p| (p.x, p.y)).collect();
                        self.actions.push(Action::AddPolygon(page, points, tool));
                    }
                }
                // The shape so far and the side to the pointer, the corners marked; a polygon's
                // closing side fainter, and its first corner ringed when a click there closes it.
                if let Some(c) = self.corners.as_ref().filter(|c| c.page == page) {
                    let st = Stroke::new(1.5, accent_strong);
                    let shown: Vec<Pos2> = (c.points.iter()).map(|p| to_screen(p.x, p.y)).collect();
                    if shown.len() >= 2 {
                        painter.add(egui::Shape::line(shown.clone(), st));
                    }
                    if let (Some(&last), Some(h)) = (c.points.last(), hover_pt) {
                        let to = next(h, &self.corners);
                        let (a, b) = (to_screen(last.x, last.y), to_screen(to.x, to.y));
                        painter.line_segment([a, b], st);
                        if closed && c.points.len() >= 2 {
                            let f = to_screen(c.points[0].x, c.points[0].y);
                            let faint = Stroke::new(1.0, accent_strong.gamma_multiply(0.4));
                            painter.line_segment([b, f], faint);
                        }
                    }
                    for &p in &shown {
                        painter.circle_filled(p, 2.5, accent_strong);
                    }
                    let near_first = |h: Pos2| h.distance(c.points[0]) <= htol;
                    if closed && c.points.len() >= 3 && hover_pt.is_some_and(near_first) {
                        painter.circle_stroke(shown[0], 6.0, st);
                    }
                }
                if let Some(d) = self.draw.as_ref().filter(|d| d.page == page) {
                    let (a, b) = (to_screen(d.start.x, d.start.y), to_screen(d.cur.x, d.cur.y));
                    let rr = Rect::from_two_pos(a, b);
                    let st = Stroke::new(1.5, accent_strong);
                    painter.rect_filled(rr, 0.0, accent.gamma_multiply(0.3));
                    painter.rect_stroke(rr, 0.0, st, StrokeKind::Inside);
                }
            }
            Tool::Pen => {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                let now = ui.input(|i| i.time);
                // A stroke soon after the last one, on the same page, joins its drawing.
                let join = self
                    .ink
                    .filter(|(p, _)| *p == page && now - self.ink_at < INK_PAUSE)
                    .map(|(_, id)| id);
                if resp.drag_started() {
                    if let Some(p) = ui.input(|i| i.pointer.press_origin()).map(to_pt) {
                        self.pen_stroke = Some(PenStroke {
                            page,
                            points: vec![p],
                            join,
                        });
                    }
                }
                if resp.dragged() {
                    let s = self.pen_stroke.as_mut().filter(|s| s.page == page);
                    if let (Some(s), Some(pos)) = (s, resp.interact_pointer_pos()) {
                        let p = to_pt(pos);
                        // A point for each screen pixel moved, at most.
                        if s.points.last().is_none_or(|q| q.distance(p) * k >= 1.0) {
                            s.points.push(p);
                        }
                    }
                }
                let done = if resp.drag_stopped() {
                    self.pen_stroke.take().filter(|s| s.page == page)
                } else if resp.clicked() {
                    // A click makes a dot.
                    click_pt(&resp).map(|p| PenStroke {
                        page,
                        points: vec![p],
                        join,
                    })
                } else {
                    None
                };
                if let Some(s) = done {
                    let pts = s.points.iter().map(|p| (p.x, p.y)).collect();
                    self.actions.push(match s.join {
                        Some(id) => Action::AddInkStroke(page, id, pts),
                        None => Action::AddInk(page, pts),
                    });
                    self.ink_at = now;
                }
                if let Some(s) = self.pen_stroke.as_ref().filter(|s| s.page == page) {
                    let [cr, cg, cb] = self.pen_color.map(|v| (v * 255.0).round() as u8);
                    let line: Vec<Pos2> = s.points.iter().map(|p| to_screen(p.x, p.y)).collect();
                    painter.add(egui::Shape::line(
                        line,
                        Stroke::new((self.pen_width * k).max(1.0), Color32::from_rgb(cr, cg, cb)),
                    ));
                }
            }
        }
        // A form being made: every field outlined, the selected one framed (#231).
        if self.outlining() {
            self.draw_fields(ui, pdf, page, (r, k));
        }

        // Selection frame and handles; a line has round handles on its ends instead, and
        // shows where it goes while dragged.
        if let Some((id, e)) = sel_line {
            let d = self.drag.as_ref().filter(|d| d.annot == Some(id));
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
        } else if let Some((_, _, paths, closed)) = sel_ink.as_ref().filter(|_| {
            self.drag
                .as_ref()
                .is_some_and(|d| d.page == page && matches!(d.mode, Mode::Rotate))
        }) {
            // Turning a drawing, polygon or polyline: its strokes as they will be, in place of
            // its box, a polygon's closed.
            let deg = self.drag.as_ref().map_or(0.0, |d| d.cur[0]);
            let b = points_box(paths);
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
            if let Some((_, b, _, _)) = &sel_ink {
                let (top, knob) = (
                    to_screen((b[0] + b[2]) / 2.0, b[1]),
                    to_screen(rotate_at(*b).x, rotate_at(*b).y),
                );
                painter.line_segment([top, knob], Stroke::new(1.0, accent_strong));
                painter.circle_filled(knob, 5.0, Color32::WHITE);
                painter.circle_stroke(knob, 5.0, Stroke::new(1.5, accent_strong));
            }
            let own_knob = annot_knob.map(|(_, _, k)| k);
            if let Some((top, at)) = knob.map(|(_, k)| k).or(own_knob) {
                // An object's turn handle, as a drawing's, turned with it; a rectangle's,
                // ellipse's or text box's too (#247).
                let (top, at) = (to_screen(top.x, top.y), to_screen(at.x, at.y));
                painter.line_segment([top, at], Stroke::new(1.0, accent_strong));
                painter.circle_filled(at, 5.0, Color32::WHITE);
                painter.circle_stroke(at, 5.0, Stroke::new(1.5, accent_strong));
            }
            if held_here.len() > 1 {
                // Several: each outlined, and a dashed box round them all, with no handles.
                let st = Stroke::new(1.5, accent_strong);
                for h in &held_here {
                    outline(&painter, h.sides(), to_screen, st);
                }
                if let Some(b) = held_box {
                    let sr = screen_rect(b).expand(4.0);
                    let corners = [sr.left_top(), sr.right_top(), sr.right_bottom()];
                    let ring = [&corners[..], &[sr.left_bottom(), sr.left_top()]].concat();
                    let st = Stroke::new(1.0, accent_strong);
                    painter.extend(egui::Shape::dashed_line(&ring, st, 5.0, 3.0));
                }
            } else if let Some(b) = sel_box {
                outline(&painter, b, to_screen, Stroke::new(1.5, accent_strong));
                let handles = if sized_box.is_some() { 0..8 } else { 0..0 };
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
            if let Some((id, pts, closed)) = &sel_poly {
                let d = self.drag.as_ref().filter(|d| d.annot == Some(*id));
                let at = |(j, &(x, y)): (usize, &(f32, f32))| match d.map(|d| (d, d.mode)) {
                    Some((d, Mode::Point(i))) if i == j => Pos2::new(d.cur[0], d.cur[1]),
                    Some((d, Mode::Move | Mode::Handle(_))) => carried(d.orig, d.cur, x, y),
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
            if let Some((id, line, b)) = &sel_callout {
                let d = self.drag.as_ref().filter(|d| d.annot == Some(*id));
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
            let alone = drag.filter(|d| d.annot == Some(a.id)).map(|d| d.cur);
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
        if sel_annot.is_none() && self.selection.annot().is_some_and(|(p, _)| p == page) {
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
        resp
    }

    /// The topmost link under `p` (page points) with the Link tool: over one of its areas,
    /// or anywhere in the selected link's box, which moves by it.
    fn link_under(&mut self, pdf: &limarepdf_core::Pdf, page: usize, p: Pos2) -> Option<&Link> {
        let chosen = self
            .selection
            .link()
            .filter(|(on, _)| *on == page)
            .map(|(_, id)| id);
        let inside = |b: [f32; 4]| (b[0]..=b[2]).contains(&p.x) && (b[1]..=b[3]).contains(&p.y);
        let links = self.page_links(pdf, page);
        (links.iter().rev()).find(|l| on_link(l, p) || (chosen == Some(l.id) && inside(l.bbox)))
    }

    /// The Link tool on `page` (ENH-17), `r` the page on screen and `k` a point's size there:
    /// every link outlined, dashed; a press on a link selects it and a drag moves it, or
    /// resizes the selected one by a handle; a drag elsewhere draws a new link's box; a
    /// double-click on a link, or Enter with one selected, opens it in the Edit link window.
    /// Returns the tooltip for the link under the pointer.
    fn link_tool(
        &mut self,
        ui: &mut egui::Ui,
        pdf: &limarepdf_core::Pdf,
        page: usize,
        resp: &egui::Response,
        r: Rect,
        k: f32,
    ) -> Option<String> {
        let to_pt = |p: Pos2| Pos2::new((p.x - r.min.x) / k, (p.y - r.min.y) / k);
        let screen = |b: [f32; 4]| {
            let at = |x: f32, y: f32| Pos2::new(r.min.x + x * k, r.min.y + y * k);
            Rect::from_min_max(at(b[0], b[1]), at(b[2], b[3]))
        };
        let tol = 6.0 / k;
        let links = self.page_links(pdf, page).to_vec();
        let chosen = self.selection.link().filter(|(on, _)| *on == page);
        let selected = chosen.and_then(|(_, id)| links.iter().find(|l| l.id == id).cloned());
        let handle = |ed: &Self, p: Pos2| {
            selected
                .as_ref()
                .and_then(|l| ed.handle_hit((l.bbox, 0.0), p, tol))
        };
        let mut tip = None;
        let still = self.link_drag.is_none() && self.draw.is_none();
        if let Some(p) = resp.hover_pos().map(to_pt).filter(|_| still) {
            let icon = match (handle(self, p), self.link_under(pdf, page, p).cloned()) {
                (Some(h), _) => handle_cursor(h, 0.0),
                (None, Some(l)) => {
                    tip = Some(link_tip(&l.target));
                    if Some(l.id) == selected.as_ref().map(|s| s.id) {
                        CursorIcon::Move
                    } else {
                        CursorIcon::PointingHand
                    }
                }
                (None, None) => CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }
        // A press on a handle of the selected link resizes it, on a link moves it (selected
        // first), elsewhere draws a new one's box.
        if resp.drag_started() {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()).map(to_pt) {
                let drag = |l: &Link, handle| LinkDrag {
                    page,
                    id: l.id,
                    from: l.bbox,
                    cur: l.bbox,
                    start: p,
                    handle,
                };
                match (handle(self, p), self.link_under(pdf, page, p).cloned()) {
                    (Some(h), _) => self.link_drag = selected.as_ref().map(|l| drag(l, Some(h))),
                    (None, Some(l)) => {
                        self.selection = Selection::Link { page, id: l.id };
                        self.link_drag = Some(drag(&l, None));
                    }
                    (None, None) => {
                        self.draw = Some(Draw {
                            page,
                            start: p,
                            cur: p,
                        })
                    }
                }
            }
        }
        if resp.dragged() {
            if let Some(at) = resp.interact_pointer_pos().map(to_pt) {
                if let Some(d) = self.link_drag.as_mut().filter(|d| d.page == page) {
                    let (dx, dy) = (at.x - d.start.x, at.y - d.start.y);
                    d.cur = match d.handle {
                        Some(h) => norm(resize(d.from, h, dx, dy, false)),
                        None => shifted(d.from, dx, dy),
                    };
                } else if let Some(d) = self.draw.as_mut().filter(|d| d.page == page) {
                    d.cur = at;
                }
            }
        }
        let big = |b: [f32; 4]| b[2] - b[0] > 2.0 && b[3] - b[1] > 2.0;
        if resp.drag_stopped() {
            if let Some(d) = self.link_drag.take_if(|d| d.page == page) {
                if d.cur != d.from && big(d.cur) {
                    self.actions.push(Action::MoveLink(page, d.id, d.cur));
                }
            }
            if let Some(d) = self.draw.take_if(|d| d.page == page) {
                let n = norm([d.start.x, d.start.y, d.cur.x, d.cur.y]);
                if big(n) {
                    self.actions.push(Action::NewLink(page, n));
                }
            }
        }
        let clicked = (resp.clicked() || resp.double_clicked())
            .then(|| resp.interact_pointer_pos().map(to_pt))
            .flatten();
        if let Some(p) = clicked {
            match self.link_under(pdf, page, p).map(|l| l.id) {
                Some(id) if resp.double_clicked() => self.actions.push(Action::EditLink(page, id)),
                Some(id) => self.selection = Selection::Link { page, id },
                None => self.selection.clear_link(),
            }
        }
        if let Some(l) = &selected {
            let free = ui.memory(|m| m.focused().is_none());
            let enter =
                |i: &mut egui::InputState| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            if free && ui.input_mut(enter) {
                self.actions.push(Action::EditLink(page, l.id));
            }
        }
        // Every link dashed; the selected one, as it is or being dragged, framed with its
        // handles; a new one's box as it is drawn.
        let painter = ui.painter();
        let accent = ui.visuals().selection.stroke.color;
        let dashed = |b: Rect, stroke: Stroke| {
            let corners = [
                b.left_top(),
                b.right_top(),
                b.right_bottom(),
                b.left_bottom(),
                b.left_top(),
            ];
            painter.extend(egui::Shape::dashed_line(&corners, stroke, 4.0, 3.0));
        };
        for l in &links {
            for &b in &l.areas {
                dashed(screen(b), Stroke::new(1.0, accent));
            }
        }
        let dragged = self.link_drag.as_ref().filter(|d| d.page == page);
        if let Some(b) = dragged.map(|d| d.cur).or(selected.as_ref().map(|l| l.bbox)) {
            let frame = Stroke::new(2.0, accent);
            painter.rect_stroke(screen(b), 0.0, frame, StrokeKind::Outside);
            let fill = ui.visuals().extreme_bg_color;
            for h in 0..8 {
                let (x, y) = handle_pos(b, h);
                let at = screen([x, y, x, y]).center();
                let dot = Rect::from_center_size(at, Vec2::splat(7.0));
                painter.rect_filled(dot, 1.0, fill);
                painter.rect_stroke(dot, 1.0, Stroke::new(1.0, accent), StrokeKind::Inside);
            }
        }
        if let Some(d) = self.draw.as_ref().filter(|d| d.page == page) {
            let n = norm([d.start.x, d.start.y, d.cur.x, d.cur.y]);
            dashed(screen(n), Stroke::new(1.5, accent));
        }
        tip
    }

    /// Before a right-click menu opens: select what is under the pointer `p` (page
    /// points), as most apps do. With the arrow, an object; with the read tool, a word
    /// (keeping a word selection the click falls inside); otherwise, or over nothing,
    /// the page (keeping a page selection that includes it).
    fn select_for_menu(
        &mut self,
        pdf: &limarepdf_core::Pdf,
        page: usize,
        p: Option<Pos2>,
        tol: f32,
        area: f32,
    ) {
        let annotating =
            matches!(self.tool, Tool::Select | Tool::Sign) || Tool::ANNOTATE.contains(&self.tool);
        match (self.tool, p) {
            // One of the comments selected keeps them all, for the menu for them (#246).
            (_, Some(p)) if annotating && self.annot_at(pdf, page, p).is_some() => {
                if let Some(id) = self.annot_at(pdf, page, p).map(|a| a.id) {
                    if !self.selection.holds_annot(page, id) {
                        self.selection = Selection::Annot { page, id };
                    }
                }
                return;
            }
            // A form field, while a form is made (#231): Lock or Unlock, and Delete. One of
            // the fields selected keeps them all, framed with handles (#402).
            (Tool::Select | Tool::Field(_), Some(p)) if self.field_at(pdf, page, p).is_some() => {
                if let Some((id, _)) = self.field_at(pdf, page, p) {
                    match self.selection.holds_field(page, id) {
                        true => self.selection.lead_to(id),
                        false => self.selection = Selection::one_field(page, id),
                    }
                }
                return;
            }
            (Tool::Select, Some(p)) => {
                self.objects(pdf, page);
                // One of the objects selected keeps them all, for the menu for them.
                if let Some(i) = self.hit(page, p, tol) {
                    if !self.selection.holds(page, i) {
                        self.select_object(page, i);
                    }
                    return;
                }
            }
            (Tool::Read, Some(p)) => {
                let words = self.words(pdf, page);
                let n = words.len();
                let under = words.iter().position(|w| {
                    let b = w.bbox;
                    p.x >= b[0] && p.x <= b[2] && p.y >= b[1] && p.y <= b[3]
                });
                // Selected words keep the menu for them, even over markup.
                let on = self.selection.words_on(page, n);
                if under.is_some_and(|i| on.is_some_and(|r| r.contains(&i))) {
                    return;
                }
                // A link's menu over its words, as Word's is.
                if let Some(l) = self.page_links(pdf, page).iter().find(|l| on_link(l, p)) {
                    self.selection = Selection::Link { page, id: l.id };
                    return;
                }
                if let Some(id) = self.annot_at(pdf, page, p).map(|a| a.id) {
                    if !self.selection.holds_annot(page, id) {
                        self.selection = Selection::Annot { page, id };
                    }
                    return;
                }
                if let Some(i) = under {
                    self.selection = Selection::word((page, i));
                    return;
                }
                // A picture or shape, as a click selects them; one of those selected keeps
                // them all.
                self.objects(pdf, page);
                if let Some(i) = self.read_hit(page, p, tol, area) {
                    if !self.selection.holds(page, i) {
                        self.select_object(page, i);
                    }
                    return;
                }
            }
            (Tool::Link, Some(p)) => {
                let under = self.link_under(pdf, page, p).map(|l| l.id);
                if let Some(id) = under {
                    self.selection = Selection::Link { page, id };
                    return;
                }
            }
            _ => {}
        }
        if !self.selection.pages().is_some_and(|s| s.contains(&page)) {
            self.selection = Selection::pages_from([page].into());
        }
    }

    /// Start resizing object `id` on `page` by a handle (`mode`), from `start`: by its box,
    /// or along its own sides when it is tilted (#238).
    fn start_drag(&mut self, page: usize, id: usize, mode: Mode, start: Pos2) {
        if let Some(o) = self.objs.get(&page).and_then(|v| v.get(id)) {
            let (b, turn) = object_sides(o);
            self.drag = Some(Drag {
                page,
                id,
                annot: None,
                fields: Vec::new(),
                annots: Vec::new(),
                mode,
                start,
                orig: b,
                cur: b,
                group: Vec::new(),
                snapping: Snapping::default(),
                turn,
            });
        }
    }

    /// Start moving the objects selected on `page` together, from `start`: by the boxes
    /// round them, turned or not.
    fn start_move(&mut self, page: usize, start: Pos2) {
        let group = self.held_boxes(page);
        let Some(b) = group.iter().map(|g| g.1).reduce(union) else {
            return;
        };
        self.drag = Some(Drag {
            page,
            id: group[0].0,
            annot: None,
            fields: Vec::new(),
            annots: Vec::new(),
            mode: Mode::Move,
            start,
            orig: b,
            cur: b,
            group,
            snapping: Snapping::default(),
            turn: 0.0,
        });
    }

    /// Start a rectangle on `page` at `start`, selecting what it wholly holds; with `add`,
    /// as well as the objects selected.
    fn start_marquee(&mut self, page: usize, start: Pos2, add: bool) {
        self.marquee = Some(Marquee {
            page,
            start,
            cur: start,
            add,
        });
    }

    /// The objects on `page` wholly inside `rect` (page points) that the arrow can select:
    /// invisible text only while it is shown.
    fn inside_rect(&self, page: usize, rect: [f32; 4]) -> Vec<usize> {
        let objs = self.objs.get(&page).map_or(&[][..], |v| v);
        // A line's underlines go with it, not on their own.
        (objs.iter().enumerate())
            .filter(|(_, o)| (self.show_hidden || !o.hidden) && o.decorates.is_none())
            .filter(|(_, o)| inside(o.bbox, rect))
            .map(|(i, _)| i)
            .collect()
    }

    /// The rectangle on `page` was let go: what it wholly holds is selected, added to what
    /// was selected when it was started with Shift. Form fields come first (#402): holding
    /// any, it selects them and nothing else; then comments (#246's Q2 A), a locked one left
    /// out of several; then objects. Holding nothing, it clears the selection, as a click on
    /// nothing does, or with Shift leaves it as it was.
    fn marquee_done(&mut self, page: usize) {
        let Some(m) = self.marquee.take().filter(|m| m.page == page) else {
            return;
        };
        let fields = self.fields_inside(page, m.rect());
        if !fields.is_empty() {
            if !m.add {
                self.selection.clear_field();
            }
            self.selection.add_fields(page, &fields);
            return;
        }
        let comments = self.annots_inside(page, m.rect());
        if !comments.is_empty() {
            self.select_annots(page, &comments, m.add);
            return;
        }
        let new = self.inside_rect(page, m.rect());
        if m.add {
            let mut ids = (self.selection.object_ids())
                .filter(|(p, _)| *p == page)
                .map_or_else(Vec::new, |(_, ids)| ids);
            let had: std::collections::HashSet<usize> = ids.iter().copied().collect();
            if new.iter().all(|i| had.contains(i)) {
                return;
            }
            ids.extend(new.into_iter().filter(|i| !had.contains(i)));
            let loose = self.selection.loose();
            self.select_objects(page, ids);
            self.selection.set_loose(loose);
        } else if new.is_empty() {
            self.selection.clear_object();
            self.selection.clear_annot();
        } else {
            self.select_objects(page, new);
        }
    }

    /// Whether object `id` on `page` covers most of the page (`area`, square points), as a
    /// scanned page's picture or a background does: a drag that starts on it while it isn't
    /// selected draws a rectangle, so it isn't dragged away by accident.
    fn background(&self, page: usize, id: usize, area: f32) -> bool {
        (self.objs.get(&page))
            .and_then(|v| v.get(id))
            .is_some_and(|o| covers_most(o, area))
    }

    /// Follow the pointer, at `p` (page points) on `page`, with the move, resize or turn
    /// being dragged. Shift keeps proportions, lines at 45° and turns to steps of 15°. With
    /// Snap to objects on, a move or resize of objects snaps to the edges and middles of the
    /// page (`size`, its width and height) and of its other objects, with Snap to grid to
    /// the grid's lines that show, and to the page's guides while they show (#242), unless
    /// `free` (Alt held, as word processors place freely).
    fn drag_to(
        &mut self,
        ctx: &egui::Context,
        page: usize,
        p: Pos2,
        (shift, free): (bool, bool),
        size: (f32, f32),
    ) {
        let objs = self.objs.get(&page).map_or(&[][..], |v| v);
        let (snap, shown) = (self.snap && !free, self.show_hidden);
        let grid = (self.grid.filter(|_| !free)).map(|g| g.step(self.zoom));
        let placed = if free { &[][..] } else { &self.page_guides[..] };
        let reach = arrange::SNAP_PX / self.zoom.max(0.01);
        // Form fields snap to the page's other fields too (#231), not those moving with them.
        let moved: Vec<(u32, u16)> = (self.drag.iter())
            .flat_map(|d| d.fields.iter().map(|f| f.0))
            .collect();
        let fields: Vec<[f32; 4]> = match moved.is_empty() {
            false => (self.form.fields().iter())
                .flat_map(|x| &x.widgets)
                .filter(|w| w.page == page && !moved.contains(&w.id))
                .map(|w| w.bbox)
                .collect(),
            true => Vec::new(),
        };
        // An annotation dragged that turns on its own box (#247): whether it is a text box,
        // which turns by quarter turns.
        let own = (self.drag.as_ref()).and_then(|d| {
            let id = d.annot?;
            let a = self.annots.get(&d.page)?.iter().find(|a| a.id == id)?;
            turns_on_own_box(a).then_some(a.kind == AnnotKind::TextBox)
        });
        let Some(d) = self.drag.as_mut().filter(|d| d.page == page) else {
            return;
        };
        let (dx, dy) = (p.x - d.start.x, p.y - d.start.y);
        // The lines, read the first time: the page's, and those of the other objects a click
        // could select. Comments, a line's ends and turns don't snap, nor a tilted object's
        // resize, whose sides no line meets along their length (#238).
        let objects = d.annot.is_none()
            && d.annots.is_empty()
            && match d.mode {
                Mode::Move => true,
                Mode::Handle(_) => !tilted(d.turn),
                _ => false,
            };
        let (id, group) = (d.id, &d.group);
        let snaps = match (snap || grid.is_some() || !placed.is_empty()) && objects {
            true => Some(&*d.snapping.lines.get_or_insert_with(|| {
                let moving =
                    |i: usize| moved.is_empty() && (i == id || group.iter().any(|g| g.0 == i));
                let others = (objs.iter().enumerate())
                    .filter(|&(i, o)| !moving(i) && (shown || !o.hidden))
                    .filter(|(_, o)| o.decorates.is_none())
                    .map(|(_, o)| o.bbox)
                    .chain(fields);
                let lines = match snap {
                    true => arrange::Snaps::new(size, others),
                    false => arrange::Snaps::default(),
                };
                let lines = lines.with_guides(placed);
                match grid {
                    Some(step) => lines.with_grid(step, size),
                    None => lines,
                }
            })),
            false => None,
        };
        let mut guides = Vec::new();
        d.cur = match d.mode {
            Mode::Move => {
                let b = shifted(d.orig, dx, dy);
                match snaps {
                    Some(s) => {
                        let (sx, sy) = s.snap_move(b, reach);
                        let b = shifted(b, sx, sy);
                        let (xs, ys) = arrange::features(b);
                        guides = s.guides(b, &xs, &ys);
                        b
                    }
                    None => b,
                }
            }
            Mode::Box => shifted(d.orig, dx, dy),
            Mode::Handle(h) if tilted(d.turn) => resize_turned(d.orig, d.turn, h, (dx, dy), shift),
            Mode::Handle(h) => {
                let pointer = (dx, dy);
                let (dx, dy) =
                    snaps.map_or(pointer, |s| s.snap_resize(d.orig, h, pointer, shift, reach));
                let b = resize(d.orig, h, dx, dy, shift);
                if let Some(s) = snaps {
                    // Along the edges the handle moves.
                    let (x, y) = arrange::moving_edges(h);
                    let (x, y) = (x.map(|i| b[i]), y.map(|i| b[i]));
                    guides = s.guides(b, x.as_slice(), y.as_slice());
                }
                b
            }
            // Shift keeps the line at a multiple of 45° from its other end.
            Mode::End(i) => {
                let o = 1 - i;
                let other = Pos2::new(d.orig[2 * o], d.orig[2 * o + 1]);
                let q = if shift {
                    constrain(Tool::Line, other, p)
                } else {
                    p
                };
                let mut e = d.orig;
                (e[2 * i], e[2 * i + 1]) = (q.x, q.y);
                e
            }
            // So a polygon's or polyline's point from the point before it (#243).
            Mode::Point(_) => {
                let other = Pos2::new(d.orig[2], d.orig[3]);
                let q = if shift {
                    constrain(Tool::Line, other, p)
                } else {
                    p
                };
                [q.x, q.y, other.x, other.y]
            }
            // The angle swept about the box's middle since the press; with Shift, to a turn
            // of a whole number of 15° steps (an object's from the turn it had); a text box's
            // always to a whole number of quarter turns (#247).
            Mode::Rotate => {
                let o = d.orig;
                let c = Pos2::new((o[0] + o[2]) / 2.0, (o[1] + o[3]) / 2.0);
                let angle = |q: Pos2| (q.y - c.y).atan2(q.x - c.x);
                let mut deg = (angle(p) - angle(d.start)).to_degrees();
                deg = (deg + 180.0).rem_euclid(360.0) - 180.0;
                let step = match own {
                    Some(true) => Some(90.0),
                    _ => shift.then_some(15.0),
                };
                if let Some(step) = step {
                    deg = ((d.turn + deg) / step).round() * step - d.turn;
                }
                [deg, 0.0, 0.0, 0.0]
            }
        };
        d.snapping.guides = guides;
        match d.mode {
            Mode::Move | Mode::Box => ctx.set_cursor_icon(CursorIcon::Grabbing),
            Mode::Handle(h) => ctx.set_cursor_icon(handle_cursor(h, d.turn)),
            Mode::End(_) | Mode::Point(_) => ctx.set_cursor_icon(CursorIcon::Crosshair),
            Mode::Rotate => {
                rotate_cursor(ctx);
                if d.annot.is_none() || own.is_some() {
                    turn_by_pointer(ctx, d.turn + d.cur[0]);
                }
            }
        }
    }

    /// The drag on `page` ended: queue the move, resize or turn it made, if any.
    fn drag_done(&mut self, page: usize) {
        let Some(d) = self.drag.take() else {
            return;
        };
        let moved = match d.mode {
            Mode::Rotate => d.cur[0].abs() > 0.1,
            _ => d.cur.iter().zip(&d.orig).any(|(a, b)| (a - b).abs() > 0.5),
        };
        if !d.fields.is_empty() && d.page == page && moved {
            let (dx, dy) = (d.cur[0] - d.orig[0], d.cur[1] - d.orig[1]);
            let to = match d.mode {
                Mode::Handle(_) => vec![(d.fields[0].0, d.cur)],
                _ => (d.fields.iter())
                    .map(|&(id, b)| (id, shifted(b, dx, dy)))
                    .collect(),
            };
            self.actions.push(Action::MoveFields(d.page, to));
        } else if !d.annots.is_empty() && d.page == page && moved {
            // Several comments, as far as the box round them went (#246); marks on text
            // among those selected stayed on it.
            let to = (d.annots.iter()).filter_map(|&(id, _)| Some((id, d.carried(id)?)));
            self.actions.push(Action::MoveAnnots(d.page, to.collect()));
            if self.selected_annots().iter().any(|a| !movable(a)) {
                self.select_note = Some(STAY_ON_TEXT.into());
            }
        } else if let (Some(id), Mode::Point(i), true) = (d.annot, d.mode, d.page == page && moved)
        {
            // The point moved among the others, as listed (#243); a callout's point or knee,
            // the other staying.
            let listed = self.annots.get(&page);
            let a = listed.and_then(|v| v.iter().find(|a| a.id == id));
            let q = (d.cur[0], d.cur[1]);
            if let Some(line) = a.and_then(|a| Some(&a.callout.as_ref()?.line)) {
                let knee = (line.len() == 3).then(|| line[1]);
                let (point, knee) = match i {
                    0 => (q, knee),
                    _ => (line[0], Some(q)),
                };
                self.actions
                    .push(Action::CalloutPoints(page, id, point, knee));
            } else if let Some(mut pts) = a.and_then(|a| a.paths.first().cloned()) {
                if let Some(p) = pts.get_mut(i) {
                    *p = q;
                    self.actions.push(Action::SetVertices(page, id, pts));
                }
            }
        } else if d.page == page && moved {
            let (dx, dy) = (d.cur[0] - d.orig[0], d.cur[1] - d.orig[1]);
            // An annotation dragged by its own box, a tilted rectangle's or ellipse's (#247)
            // or a callout's (#243): moved whole, its box goes as far.
            let listed = |id| {
                let a = self.annots.get(&page)?.iter().find(|a| a.id == id)?;
                Some((a.bbox, a.callout.is_some()))
            };
            let callout = d.annot.and_then(listed).is_some_and(|(_, c)| c);
            self.actions.push(match (d.annot, d.mode) {
                (Some(id), Mode::End(_)) => Action::LineEnds(d.page, id, d.cur),
                (Some(id), Mode::Rotate) => Action::RotateAnnot(d.page, id, d.cur[0]),
                (Some(id), Mode::Handle(_)) if tilted(d.turn) => {
                    Action::ShapeFrame(d.page, id, d.cur, d.turn)
                }
                // A callout's box alone, moved or resized (#243's Q4).
                (Some(id), Mode::Box) => Action::CalloutBox(d.page, id, d.cur),
                (Some(id), Mode::Handle(_)) if callout => Action::CalloutBox(d.page, id, d.cur),
                (Some(id), Mode::Move) => match listed(id) {
                    Some((b, _)) => Action::MoveAnnot(d.page, id, shifted(b, dx, dy)),
                    None => return,
                },
                (Some(id), _) => Action::MoveAnnot(d.page, id, d.cur),
                // Turned about its own box's middle, or resized along its sides (#238).
                (None, Mode::Rotate) => {
                    let turn = frame::normal(d.turn + d.cur[0]);
                    Action::SetFrames(d.page, vec![(d.id, d.orig, turn)])
                }
                (None, Mode::Handle(_)) if tilted(d.turn) => {
                    Action::SetFrames(d.page, vec![(d.id, d.cur, d.turn)])
                }
                (None, Mode::Move) => Action::SetBox(
                    d.page,
                    (d.group.iter())
                        .map(|&(id, b)| (id, shifted(b, dx, dy)))
                        .collect(),
                ),
                (None, _) => Action::SetBox(d.page, vec![(d.id, d.cur)]),
            });
        }
    }

    /// Select every word on page `page` (read tool).
    pub fn select_all_words(&mut self, pdf: &limarepdf_core::Pdf, page: usize) {
        let n = self.words(pdf, page).len();
        match n.checked_sub(1) {
            Some(last) => {
                self.selection = Selection::Words {
                    anchor: (page, 0),
                    end: (page, last),
                }
            }
            None => self.selection.clear_words(),
        }
    }

    /// Whether the inspector shows the editor's section: a selected object or comment,
    /// selected words whose look can change (their font, Bold, Italic, size and colour), or
    /// a tool that adds content (its options). Otherwise it shows the form field with the
    /// keyboard, which takes the panel from a tool's options too, as a click on a field
    /// fills it in with the Text tool on (#230); else pages or the document.
    pub fn owns_panel(&self) -> bool {
        if self.form.focused_field().is_some() {
            return false;
        }
        self.tool.has_options()
            || self.has_object()
            || self.selection.annots().is_some()
            || self.selection.link().is_some()
            || self.selection.fields().is_some()
            || self.words_panel()
    }

    /// The inspector's heading for the editor's section, as it shows them: the selected
    /// comment or comments, or words, else the tool's options, else the selected object or
    /// objects ("Comment", "3 comments", "Selected text", "New rectangle", "Image",
    /// "3 objects").
    pub fn heading(&self) -> String {
        if let Some((_, ids)) = self.selection.annots().filter(|(_, ids)| ids.len() > 1) {
            return format!("{} comments", ids.len());
        }
        if self.selection.annot().is_some() {
            return match self.selected_annot() {
                Some(a) if a.reply_to.is_some() => "Reply".into(),
                Some(a) => a.label(),
                None => "Comment".into(),
            };
        }
        if self.selection.link().is_some() {
            return "Link".into();
        }
        // As the field being filled in is headed (#230); several as objects are (#402).
        match self.selection.fields() {
            Some((_, [_])) => return "Form field".into(),
            Some((_, ids)) => return format!("{} form fields", ids.len()),
            None => {}
        }
        if self.words_panel() {
            return "Selected text".into();
        }
        if let Some(tool) = self.tool_heading() {
            return tool.into();
        }
        match self.selection.objects() {
            Some((_, held)) if held.len() > 1 => format!("{} objects", held.len()),
            _ => self.object_heading().unwrap_or("Selection").into(),
        }
    }

    /// Whether the Text tool is adding text: not while it edits a line of the page, which
    /// the band and the inspector show as the other tools do.
    fn adding_text(&self) -> bool {
        self.tool == Tool::Text && self.line_edit.is_none() && self.para.is_none()
    }

    /// The heading of a tool's options in the inspector.
    fn tool_heading(&self) -> Option<&'static str> {
        Some(match self.tool {
            Tool::Text if !self.adding_text() => return None,
            Tool::Text => "New text",
            Tool::Image => "Insert image",
            Tool::Rect => "New rectangle",
            Tool::Ellipse => "New ellipse",
            Tool::Polygon => "New polygon",
            Tool::Cloud => "New cloud",
            Tool::Line => "New line",
            Tool::Polyline => "New polyline",
            Tool::Pen => "Pen",
            Tool::Note => "New note",
            Tool::Attach => "Attach a file",
            Tool::Stamp => "New stamp",
            Tool::Sign => "Fill and sign",
            Tool::DigitalSign if self.digital_certify => "Certify with a digital ID",
            Tool::DigitalSign => "Sign with a digital ID",
            Tool::Redact => "Mark for redaction",
            Tool::OcrArea => "Recognise text in an area",
            Tool::TextBox => "New text box",
            Tool::Callout => "New callout",
            // The Link tool has no options: the inspector shows a link selected with it; so
            // with the field tools and a field.
            Tool::Select | Tool::Read | Tool::Link | Tool::Field(_) => return None,
        })
    }

    /// The heading of the selected object's properties in the inspector.
    fn object_heading(&self) -> Option<&'static str> {
        let (page, id) = self.sel()?;
        let o = self.objs.get(&page)?.get(id)?;
        Some(match o.kind {
            ObjectKind::Text if o.hidden => "Recognised text (invisible)",
            // As the workspace has it, and as for selected words.
            ObjectKind::Text => "Selected text",
            ObjectKind::Image => "Image",
            ObjectKind::Form => "Group",
            ObjectKind::Path => "Shape",
        })
    }

    /// The page and box (page points) of the selected objects (the box round them all) or
    /// words, for placing the floating toolbar. For words, the part on the page where the
    /// selection's moving end is. A drawing's box includes its rotate handle, and an
    /// object's its turn handle, wherever its turn puts it (#238), so the toolbar doesn't
    /// cover it; a note's, its icon as shown, and several comments', the box round them all.
    pub fn selection_box(&self) -> Option<(usize, [f32; 4])> {
        if let Some((page, held)) = self.selection.objects() {
            let objs = self.objs.get(&page)?;
            let b = (held.iter()).filter_map(|h| objs.get(h.id).map(|o| o.bbox));
            let mut b = b.reduce(union)?;
            let one = self.held(page).pop().filter(|_| held.len() == 1);
            if let Some(h) = one.filter(|_| self.arranging() && self.arrangeable()) {
                let (_, at) = h.knob((ROTATE_GAP + 8.0) / self.zoom.max(0.01));
                b = union(b, [at.x, at.y, at.x, at.y]);
            }
            // A picture being cropped is drawn whole (#239): the bar goes beside all of it.
            let cropped = self.picture_crop().and_then(|(_, id)| objs.get(id));
            if let Some(o) = cropped {
                b = union(b, frame::bounds(o.uncropped.unwrap_or(o.frame), o.turn));
            }
            return Some((page, b));
        }
        // A note by its icon as shown, which is bigger than its box when zoomed out.
        let shown = |a: &Annot| shown_box(a.kind == AnnotKind::Note, a.bbox, self.zoom);
        if let Some(a) = self.selected_annot() {
            let mut b = shown(a);
            // Room for a turn handle, the floating bar above it (#243), on its own box's top
            // for a rectangle, ellipse or text box (#247).
            if turns_by_handle(a) && self.arranging() && movable(a) {
                let gap = (ROTATE_GAP + 8.0) / self.zoom.max(0.01);
                match own_turn(a) {
                    Some(s) => {
                        let (_, at) = s.knob(gap);
                        b = union(b, [at.x, at.y, at.x, at.y]);
                    }
                    None => b[1] -= gap,
                }
            }
            return Some((a.page, b));
        }
        // Several comments (#246): the box round them all.
        if let Some((page, _)) = self.selection.annots().filter(|_| self.several_annots()) {
            let boxes = self.selected_annots().into_iter().map(shown);
            return Some((page, boxes.reduce(union)?));
        }
        let Selection::Words { end: (page, _), .. } = self.selection else {
            return None;
        };
        let words = self.words.get(&page)?;
        let run = &words[self.selection.words_on(page, words.len())?];
        let bbox = run.iter().map(|w| w.bbox).reduce(union)?;
        Some((page, bbox))
    }

    /// Whether the box with the keyboard takes text styles from its keys (Ctrl+B, Ctrl+I,
    /// Ctrl+U): new text, or a visible line or a paragraph being edited on the page.
    pub fn styles_focused(&self, ctx: &egui::Context) -> bool {
        let has = |id: egui::Id| ctx.memory(|m| m.has_focus(id));
        let hidden = |page: usize, id: usize| {
            (self.objs.get(&page))
                .and_then(|v| v.get(id))
                .is_some_and(|o| o.hidden)
        };
        self.adding.as_ref().is_some_and(|a| has(a.id()))
            || (self.line_edit.as_ref())
                .is_some_and(|le| has(line_edit_id(self.scope, le.page)) && !hidden(le.page, le.id))
            || (self.para.as_ref()).is_some_and(|pe| has(para_id(self.scope, pe.page)))
    }

    /// A line or paragraph of page text is being edited on the page: Bold, Italic and the
    /// floating bar act in it.
    pub fn editing_line(&self) -> bool {
        self.line_edit.is_some() || self.para.is_some()
    }

    /// Text is what the Font group changes now ([`Self::font_band`]): new text being typed,
    /// or the Text tool's next; words selected, or the lines among objects selected; a line
    /// or paragraph being edited, or a line selected. Minimal's inspector shows the group
    /// then (ENH-45).
    pub fn text_targeted(&self) -> bool {
        if self.adding_text() || self.editing_line() {
            return true;
        }
        if self.chosen_now().is_some_and(Chosen::restylable) {
            return true;
        }
        let line = |(page, id): (usize, usize)| {
            let o = self.objs.get(&page).and_then(|objs| objs.get(id));
            o.is_some_and(|o| o.kind == ObjectKind::Text && !o.hidden)
        };
        self.selection.object().is_some_and(line)
    }

    /// Where the line or paragraph being edited on `page` was drawn last on the screen, as
    /// typed.
    pub fn line_area(&self, page: usize) -> Option<Rect> {
        if let Some(pe) = self.para.as_ref().filter(|pe| pe.page == page) {
            return pe.area.is_positive().then_some(pe.area);
        }
        let le = self.line_edit.as_ref().filter(|le| le.page == page)?;
        le.area.is_positive().then_some(le.area)
    }

    /// The boxes (page points) of the text on `page`, as far as it has been read: its lines
    /// and its words. The floating bar keeps clear of them.
    pub fn text_boxes(&self, page: usize) -> Vec<[f32; 4]> {
        let objs = self.objs.get(&page).into_iter().flatten();
        let lines = objs.filter(|o| o.kind == ObjectKind::Text).map(|o| o.bbox);
        let words = self.words.get(&page).into_iter().flatten().map(|w| w.bbox);
        lines.chain(words).collect()
    }

    /// Whether words are being selected by dragging. The drag ends when the button is
    /// released, even if the page it started on has scrolled out of view.
    pub fn selecting_words(&mut self, ctx: &egui::Context) -> bool {
        if self.text_drag && !ctx.input(|i| i.pointer.primary_down()) {
            self.text_drag = false;
        }
        self.text_drag
    }

    /// The page a move, resize, turn, shape, pen stroke, selection rectangle, link's move or
    /// resize, or crop being dragged is on: the view draws it while it is out of view, so
    /// letting go ends the drag there (PB-14; a link's and a crop's, #436).
    pub fn gesture_page(&self) -> Option<usize> {
        let drag = self.drag.as_ref().map(|d| d.page);
        let draw = self.draw.as_ref().map(|d| d.page);
        let marquee = self.marquee.as_ref().map(|m| m.page);
        let pen = self.pen_stroke.as_ref().map(|s| s.page);
        let link = self.link_drag.as_ref().map(|d| d.page);
        let crop = (self.picture_crop.as_ref()).filter(|c| c.drag.is_some());
        (drag.or(draw).or(marquee).or(pen).or(link)).or(crop.map(|c| c.page))
    }

    /// The pointer is moving, resizing, drawing or selecting something: a drag on a page
    /// ([`Self::gesture_page`]), or words selected by dragging, which may cross pages.
    pub fn dragging(&self) -> bool {
        self.gesture_page().is_some() || self.text_drag
    }

    /// One line of page text is selected, for Edit text to edit on the page.
    pub fn one_line_selected(&self) -> bool {
        self.sel()
            .and_then(|(page, id)| self.objs.get(&page)?.get(id))
            .is_some_and(|o| o.kind == ObjectKind::Text)
    }

    /// Edit the selected line of page text on the page, the caret at its end (Edit text):
    /// its paragraph when that opens as one ([`Self::opens_as_paragraph`]).
    pub fn edit_selected_text(&mut self, pdf: &limarepdf_core::Pdf) {
        // A paragraph open already goes on as it is, with what was typed in it.
        if self.para.is_some() {
            return;
        }
        let Some((page, id)) = self.sel() else {
            return;
        };
        let Some(o) = self.objs.get(&page).and_then(|v| v.get(id)) else {
            return;
        };
        if o.kind == ObjectKind::Text {
            let end = o.text.as_deref().unwrap_or("").chars().count();
            self.start_text_edit(pdf, page, id, Pick::Chars(end, end));
        }
    }

    /// Whether objects are selected (one or several), which can be deleted.
    pub fn has_object(&self) -> bool {
        self.selection.objects().is_some()
    }

    /// Whether the selected objects can be moved now (see [`Self::arrangeable`]).
    pub fn object_moves(&self) -> bool {
        self.arrangeable()
    }

    /// Whether the selected annotation can be moved now, or any of several selected (#246).
    pub fn annot_moves(&self) -> bool {
        let all = self.selected_annots();
        self.arranging() && all.iter().any(|a| movable(a))
    }

    /// Delete the selected objects, or the selected annotations unless locked: several
    /// together, with their replies (#246).
    pub fn delete_selected(&mut self) {
        let annots: Vec<(u32, u16)> = (self.selected_annots().iter())
            .filter(|a| !a.locked())
            .map(|a| a.id)
            .collect();
        if let Some((p, ids)) = self.selection.object_ids() {
            self.actions.push(Action::Delete(p, ids));
        } else if let Some((p, id)) = self.selection.link() {
            self.actions.push(Action::RemoveLink(p, id));
        } else if let Some((p, _)) = self.selection.annots().filter(|_| !annots.is_empty()) {
            self.actions.push(Action::DeleteAnnots(p, annots));
        } else if let Some((p, fields)) = self.changeable_fields() {
            let ids = fields.into_iter().map(|f| f.0).collect();
            self.actions.push(Action::DeleteFields(p, ids));
        }
    }

    /// Move the selected objects, or annotation (arrow tool), by (dx, dy) points.
    pub fn nudge(&mut self, dx: f32, dy: f32) {
        // Form fields, unless one of them is locked or signed (#231, #402).
        if self.selection.fields().is_some() {
            if let Some((p, fields)) = self.changeable_fields() {
                let to = (fields.into_iter())
                    .map(|(id, b)| (id, shifted(b, dx, dy)))
                    .collect();
                self.actions.push(Action::MoveFields(p, to));
            }
            return;
        }
        // A link selected with the Link tool, as a drag moves it.
        if let Some(l) = self.selected_link().filter(|_| self.tool == Tool::Link) {
            if let Some((p, _)) = self.selection.link() {
                let to = shifted(l.bbox, dx, dy);
                self.actions.push(Action::MoveLink(p, l.id, to));
            }
            return;
        }
        if self.annot_moves() {
            if let Some(a) = self.selected_annot() {
                let b = a.bbox;
                let to = [b[0] + dx, b[1] + dy, b[2] + dx, b[3] + dy];
                self.actions.push(Action::MoveAnnot(a.page, a.id, to));
                return;
            }
            // Several, as a drag moves them (#246).
            if let Some((p, _)) = self.selection.annots() {
                let (to, said) = self.annots_moved(dx, dy);
                self.actions.push(Action::MoveAnnots(p, to));
                if said.is_some() {
                    self.select_note = said;
                }
                return;
            }
        }
        let Some((p, ids)) = self.selection.object_ids().filter(|_| self.object_moves()) else {
            return;
        };
        let objs = self.objs.get(&p).map_or(&[][..], |v| v);
        let boxes: Vec<(usize, [f32; 4])> = (ids.into_iter())
            .filter_map(|id| Some((id, shifted(objs.get(id)?.bbox, dx, dy))))
            .collect();
        if !boxes.is_empty() {
            self.actions.push(Action::SetBox(p, boxes));
        }
    }

    /// Line up the objects selected, if the tool in use can move them (NEW-08), or the form
    /// fields selected, unless one is locked or signed (#402): two or more by the box round
    /// them all, one alone by its page (its size in `sizes`, the pages' as shown), in one
    /// change. Already lined up, nothing changes.
    pub fn align(&mut self, how: Align, sizes: &[(f32, f32)]) {
        let size = |page: usize| sizes.get(page).copied();
        if self.selection.fields().is_some() {
            if let Some((page, fields)) = self.changeable_fields() {
                let to = size(page).map(|s| arrange::align(&fields, how, s));
                self.move_fields(page, to.unwrap_or_default());
            }
            return;
        }
        let Some((page, _)) = self.selection.objects().filter(|_| self.object_moves()) else {
            return;
        };
        let Some(size) = size(page) else {
            return;
        };
        let boxes = arrange::align(&self.held_boxes(page), how, size);
        if !boxes.is_empty() {
            self.actions.push(Action::SetBox(page, boxes));
        }
    }

    /// Space out three or more objects selected evenly along `axis`, the outer two staying,
    /// if the tool in use can move them, or three or more form fields, unless one is locked
    /// or signed (#402), in one change.
    pub fn distribute(&mut self, axis: Axis) {
        if self.selection.fields().is_some() {
            if let Some((page, fields)) = self.changeable_fields() {
                self.move_fields(page, arrange::distribute(&fields, axis));
            }
            return;
        }
        let Some((page, _)) = self.selection.objects().filter(|_| self.object_moves()) else {
            return;
        };
        let boxes = arrange::distribute(&self.held_boxes(page), axis);
        if !boxes.is_empty() {
            self.actions.push(Action::SetBox(page, boxes));
        }
    }

    /// Put the objects selected in front of the others or behind them, as `order` says
    /// (#237), if the tool in use can move them, in one change.
    pub fn order(&mut self, order: limarepdf_core::Order) {
        let Some((page, ids)) = self.selection.object_ids().filter(|_| self.object_moves()) else {
            return;
        };
        self.actions.push(Action::Restack(page, ids, order));
    }

    /// Whether the selected annotation can be turned now with the tool in use: by quarter
    /// turns, and by any angle (#247). A text box (a callout too) turns by quarter turns.
    pub fn annot_turns(&self) -> (bool, bool) {
        match self.selected_annot().filter(|_| self.annot_moves()) {
            Some(a) if turns_by_handle(a) => (true, a.kind != AnnotKind::TextBox),
            _ => (false, false),
        }
    }

    /// Turn the objects selected as far as `how` says, each about its own middle (#238's
    /// Q2), if the tool in use can move them, in one change; or the annotation selected,
    /// about its middle, a text box by quarter turns only (#247).
    pub fn turn(&mut self, how: Turn) {
        let (quarters, any) = self.annot_turns();
        if let Some(a) = self.selected_annot().filter(|_| quarters) {
            let deg = how.degrees();
            if any || frame::quarter(deg).is_some() {
                self.actions.push(Action::RotateAnnot(a.page, a.id, deg));
            }
            return;
        }
        let Some((page, held)) = self.selection.objects().filter(|_| self.object_moves()) else {
            return;
        };
        let objs = self.objs.get(&page).map_or(&[][..], |v| v);
        let to = |id: usize, o: &PageObject| (id, o.frame, frame::normal(o.turn + how.degrees()));
        let frames: Vec<_> = (held.iter())
            .filter_map(|h| Some(to(h.id, objs.get(h.id)?)))
            .collect();
        if !frames.is_empty() {
            self.actions.push(Action::SetFrames(page, frames));
        }
    }

    /// Flip the objects selected, each across the line through its own middle (#239); none
    /// with a line of text among them, which mirrored couldn't be read or edited.
    pub fn flip(&mut self, how: limarepdf_core::Flip) {
        let Some((page, held)) = self.selection.objects().filter(|_| self.object_moves()) else {
            return;
        };
        let text = (held.iter()).any(|h| matches!(h.kind, ObjKind::Text | ObjKind::HiddenText));
        if held.is_empty() || text {
            return;
        }
        let ids = held.iter().map(|h| h.id).collect();
        self.actions.push(Action::Flip(page, ids, how));
    }

    /// Crop image (#239): the one picture selected is cropped, as Word crops one
    /// ([`Self::crop_ui`]), until Esc, Enter, a click away, Crop image again, another tool or
    /// another selection ends it.
    pub fn crop_image(&mut self) {
        if self.picture_crop.take().is_some() {
            return;
        }
        let Some((page, [one])) = self.selection.objects() else {
            return;
        };
        if one.kind == ObjKind::Image && self.arrangeable() {
            let id = one.id;
            self.commit_insp();
            self.drag = None;
            let drag = None;
            self.picture_crop = Some(PictureCrop { page, id, drag });
        }
    }

    /// The picture being cropped: its page and its place among the page's objects, while it
    /// is still what is selected, alone, with a tool that moves it.
    pub fn picture_crop(&self) -> Option<(usize, usize)> {
        let c = self.picture_crop.as_ref()?;
        let still = match self.selection.objects() {
            Some((page, [one])) => page == c.page && one.id == c.id && one.kind == ObjKind::Image,
            _ => false,
        };
        (still && self.arrangeable()).then_some((c.page, c.id))
    }

    /// Stop cropping the picture (Enter, a click beside the pages); a drag on it is put back.
    pub fn end_picture_crop(&mut self) {
        self.picture_crop = None;
    }

    /// Cropping ends once the picture isn't what is selected, as another selection ends it.
    pub fn settle_crop(&mut self) {
        if self.picture_crop().is_none() {
            self.picture_crop = None;
        }
    }

    /// Give the form fields selected the width, height or both of the one framed with
    /// handles (#402), each keeping its top left corner, unless one of them is locked or
    /// signed, in one change.
    pub fn same_size(&mut self, how: Extent) {
        let Some((page, fields)) = self.changeable_fields() else {
            return;
        };
        let lead = self.selection.lead_field().map(|f| f.1);
        let Some(&(_, model)) = fields.iter().find(|f| Some(f.0) == lead) else {
            return;
        };
        if fields.len() >= 2 {
            self.move_fields(page, arrange::same_size(&fields, model, how));
        }
    }

    /// Move the form fields `to` their boxes on `page`, in one change; none, nothing.
    fn move_fields(&mut self, page: usize, to: Vec<making::FieldBox>) {
        if !to.is_empty() {
            self.actions.push(Action::MoveFields(page, to));
        }
    }

    /// The guides the move or resize being dragged snapped to: upright or level, and where.
    #[cfg(test)]
    pub fn guides(&self) -> Vec<(bool, f32)> {
        let d = self.drag.as_ref();
        (d.into_iter().flat_map(|d| &d.snapping.guides))
            .map(|g| (g.upright, g.at))
            .collect()
    }

    /// Whether a polygon's, cloud's or polyline's corners are being placed: Backspace then
    /// takes back the last of them, not the selection (#243).
    pub fn placing_corners(&self) -> bool {
        self.corners.is_some()
    }

    /// Where on the selected polygon or polyline on `page` a right-click at `p` (page
    /// points, the page shown at `k` pixels a point) is: on a point's handle, else on a side
    /// (#243). `None` elsewhere, or for anything else.
    fn point_menu_at(&self, page: usize, p: Pos2, k: f32) -> Option<PointMenu> {
        let a = self.selected_annot();
        let a = a.filter(|a| a.page == page && movable(a))?;
        let closed = match a.kind {
            AnnotKind::Polygon => true,
            AnnotKind::PolyLine => false,
            _ => return None,
        };
        let pts = a.paths.first()?;
        let far = |q: &Pos2| p.distance(*q);
        let corner = (pts.iter().map(|&(x, y)| Pos2::new(x, y)).enumerate())
            .min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)))
            .filter(|(_, q)| far(q) <= 6.0 / k);
        let bumps = if a.cloud() { CLOUD_RADIUS } else { 0.0 };
        let reach = 4.0 / k + a.shape.map_or(0.0, |s| s.width / 2.0) + bumps;
        let at = match corner {
            Some((i, _)) => PointAt::Corner(i),
            None => {
                let on = (poly_sides(pts, closed).map(|(i, q, r)| (i, nearest_on(p, q, r))))
                    .min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)))
                    .filter(|(_, q)| far(q) <= reach)?;
                PointAt::Side(on.0, on.1)
            }
        };
        Some(PointMenu { page, id: a.id, at })
    }

    /// The right-click on the selected polygon or polyline, and its points: none once
    /// something else is selected.
    fn menu_point(&self) -> Option<MenuPoint> {
        let menu = self.point_menu?;
        let a = self.selected_annot();
        let a = a.filter(|a| a.page == menu.page && a.id == menu.id)?;
        Some(MenuPoint {
            menu,
            points: a.paths.first()?.clone(),
            closed: a.kind == AnnotKind::Polygon,
        })
    }

    /// Whether the selected polygon or polyline was right-clicked on a side: Add point there.
    pub fn point_side(&self) -> bool {
        self.menu_point()
            .is_some_and(|m| matches!(m.menu.at, PointAt::Side(..)))
    }

    /// Whether it was right-clicked on a point it can do without: Delete point. A polygon
    /// keeps 3, a polyline 2.
    pub fn point_corner(&self) -> bool {
        self.menu_point().is_some_and(|m| {
            matches!(m.menu.at, PointAt::Corner(_)) && m.points.len() > fewest_points(m.closed)
        })
    }

    /// Add point: a point on the side right-clicked, where it was (#243).
    pub fn add_point(&mut self) {
        if let Some(mut m) = self.menu_point() {
            if let PointAt::Side(i, at) = m.menu.at {
                m.points.insert(i + 1, (at.x, at.y));
                let (page, id) = (m.menu.page, m.menu.id);
                self.actions.push(Action::SetVertices(page, id, m.points));
            }
        }
        self.point_menu = None;
    }

    /// Delete point: the point right-clicked, unless that leaves too few.
    pub fn delete_point(&mut self) {
        if let Some(mut m) = self.menu_point() {
            let spare = m.points.len() > fewest_points(m.closed);
            if let (PointAt::Corner(i), true) = (m.menu.at, spare) {
                if i < m.points.len() {
                    m.points.remove(i);
                    let (page, id) = (m.menu.page, m.menu.id);
                    self.actions.push(Action::SetVertices(page, id, m.points));
                }
            }
        }
        self.point_menu = None;
    }

    /// Esc: let go of a move, resize, turn, shape, pen stroke, selection rectangle or word
    /// selection being dragged, changing nothing (the tool stays); else keep the new text,
    /// note, text box or line being typed on the page, or clear a selected annotation, or the
    /// word or object selection (read tool); otherwise leave a drawing tool for the arrow, or
    /// with the arrow clear the selection.
    pub fn escape(&mut self) {
        // A picture being cropped: its drag put back, then cropping ends (#239).
        if let Some(c) = self.picture_crop.as_mut() {
            if c.drag.take().is_none() {
                self.picture_crop = None;
            }
            return;
        }
        // A polygon, cloud or polyline under way is dropped, the tool kept (#243); so is a
        // callout's point, before its box.
        if self.corners.take().is_some() || self.callout_point.take().is_some() {
            self.draw = None;
            return;
        }
        if self.dragging() {
            self.drag = None;
            self.draw = None;
            self.marquee = None;
            self.pen_stroke = None;
            self.link_drag = None;
            if std::mem::take(&mut self.text_drag) {
                self.selection.clear_words();
            }
            return;
        }
        // New text moved by its outline puts the move back itself ([`PageText::ui`]).
        if self.adding.as_ref().is_some_and(PageText::moving) {
            return;
        }
        if self.adding.is_some() {
            self.finish_adding();
            self.adding = None;
            return;
        }
        if self.writing.is_some() {
            self.finish_writing();
            return;
        }
        if self.line_edit.is_some() {
            // What was typed is kept, as Esc in the editor does.
            self.end_line_edit();
            return;
        }
        if self.para.is_some() {
            self.end_paragraph(false);
            return;
        }
        if self.selection.annots().is_some() {
            self.selection.clear_annot();
            return;
        }
        // A link first lets go of the link; the Link tool then gives way to the read tool.
        if self.selection.link().is_some() {
            self.selection.clear_link();
            return;
        }
        // So with form fields, what was typed in the inspector kept; a radio button put down
        // next then starts a group of its own (#231).
        if self.selection.fields().is_some() {
            let change = self.take_props_change();
            self.actions.extend(change);
            self.selection.clear_field();
            return;
        }
        match self.tool {
            Tool::Read => {
                self.selection.clear_words();
                self.selection.clear_object();
            }
            // The arrow lets go of the selection first, then gives way to the read tool.
            Tool::Select if self.has_object() => {
                self.selection.clear_object();
            }
            // Any other tool goes back to the read tool; a pinned one stays pinned.
            _ => self.set_tool(Tool::Read),
        }
    }

    /// Something was put down with the current tool; `new` selects it. A tool kept
    /// active stays for the next one; otherwise the read tool comes back with the new item
    /// selected, to adjust (page text just added can be moved with it).
    pub fn placed(&mut self, new: Selection) {
        if self.keep.contains(&self.tool) {
            self.selection.clear_object();
            self.selection.clear_annot();
            return;
        }
        self.set_tool(Tool::Read);
        self.selection = new;
        self.selection.set_loose(true);
    }

    /// The pin at the top of a placing tool's options: on, the tool stays active after
    /// putting something down, until Esc or another tool.
    /// Whether the inspector's heading has the Keep tool active pin: a tool that puts
    /// things down is in use and its options are shown (no comment selected).
    pub fn keeps_pin(&self) -> bool {
        Tool::PLACING.contains(&self.tool) && self.selection.annots().is_none()
    }

    /// The Keep tool active pin, in the inspector's heading row beside its other buttons
    /// (ENH-09: no row of its own between the heading and the tool's options).
    pub fn keep_button(&mut self, ui: &mut egui::Ui) {
        let tool = self.tool;
        let on = self.keep.contains(&tool);
        let pin = egui::Button::new(theme::icon(icon::PUSH_PIN))
            .selected(on)
            .frame_when_inactive(false);
        let r = ui.add(pin).on_hover_text(if on {
            "Keep tool active: on. It stays after putting something down, until Esc or \
             another tool."
        } else {
            "Keep tool active"
        });
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, "Keep tool active")
        });
        if r.clicked() {
            if on {
                self.keep.retain(|t| *t != tool);
            } else {
                self.keep.push(tool);
            }
        }
    }

    // ------------------------------------------------------------ inspector

    /// Keep the working copy on the selected object. When another object (or none) is
    /// selected, the last one's changes are kept first, as clicking away keeps them.
    fn sync_insp(&mut self) {
        let key = self.sel();
        if key.is_some() && self.insp.as_ref().map(|i| i.key) == key {
            return;
        }
        // Something else selected: a paragraph being edited is kept, as a click away keeps it.
        let line = self.para.as_ref().map(|p| (p.page, p.line));
        if line.is_some() && line != key {
            self.end_paragraph(true);
        }
        self.commit_insp();
        self.line_edit = None;
        let o = key.and_then(|key| Some((key, self.objs.get(&key.0)?.get(key.1)?)));
        self.insp = o.map(|(key, o)| Insp::of(key, o));
    }

    /// Keep the working copy on the several objects selected ([`Group`]). When the
    /// selection changes, the last one's changes are kept first, as clicking away keeps them.
    fn sync_group(&mut self) {
        let key = self.selection.object_ids().filter(|(_, ids)| ids.len() > 1);
        let same = |g: &Group| {
            key.as_ref()
                .is_some_and(|(p, ids)| g.page == *p && g.ids == *ids)
        };
        if self.group.as_ref().is_some_and(same) {
            return;
        }
        self.keep(Typed::Objects);
        self.group = key.and_then(|(page, ids)| Some(Group::of(page, ids, self.objs.get(&page)?)));
    }

    /// The inspector for several objects selected: what they are, the look of the lines of
    /// text among them and of the shapes, each changing only its own kind, where they are,
    /// and Delete. Changes are kept as they are made, each finished one a step to undo.
    fn group_ui(&mut self, ui: &mut egui::Ui) {
        self.sync_group();
        let Some((page, ids)) = self.selection.object_ids() else {
            return;
        };
        let objs = self.objs.get(&page).map_or(&[][..], |v| v);
        ui.label(kinds_of(ids.iter().filter_map(|&id| objs.get(id))));
        let boxes: Vec<(usize, [f32; 4])> = (ids.iter())
            .filter_map(|&id| Some((id, objs.get(id)?.bbox)))
            .collect();
        let settled = settled(ui.ctx());
        // Their text's look is changed in the band's Font group.
        if let Some(c) = self.chosen.as_ref().filter(|c| c.restylable()) {
            ui.add_space(4.0);
            facts(ui, "lines-look", &look_facts(&c.text));
        }
        if let Some(g) = self.group.as_mut().filter(|g| !g.shapes.is_empty()) {
            ui.add_space(4.0);
            shapes_ui(ui, g);
            if settled {
                self.keep(Typed::Objects);
            }
        }

        // Where they are: the box round them all, which moves them together. They are
        // resized one at a time.
        ui.add_space(4.0);
        let (Some(b), Some(g)) = (boxes.iter().map(|&(_, b)| b).reduce(union), &self.group) else {
            return;
        };
        let [mut x, mut y] = g.at;
        let done = section(ui, section_name("Position"))
            .id_salt("position-and-size")
            .show(ui, |ui| {
                let mut done = false;
                egui::Grid::new("geom").num_columns(2).show(ui, |ui| {
                    for (label, v) in [("X", &mut x), ("Y", &mut y)] {
                        ui.label(label);
                        let field = Spin::new(v, -5000.0..=20000.0).length().name(label);
                        // Typed (Enter, or leaving it) or stepped.
                        done |= ui.add(field).changed();
                        ui.end_row();
                    }
                });
                done
            })
            .body_returned
            .unwrap_or(false);
        let (dx, dy) = (x - b[0], y - b[1]);
        if done && (dx.abs() > 0.05 || dy.abs() > 0.05) {
            let to = boxes.iter().map(|&(id, b)| (id, shifted(b, dx, dy)));
            self.actions.push(Action::SetBox(page, to.collect()));
        }
        // Once finished, the fields show where they are, moved or not (a move refused).
        if let Some(g) = self.group.as_mut() {
            g.at = if done { [b[0], b[1]] } else { [x, y] };
        }

        ui.add_space(6.0);
        if theme::glyph_button(ui, icon::TRASH, "Delete").clicked() {
            // What was changed goes with them.
            self.group = None;
            self.chosen = None;
            self.actions.push(Action::Delete(page, ids));
        }
    }

    /// What the selection's words or lines to restyle are: words selected with the read
    /// tool, or several objects selected with the arrow (one is the object inspector's).
    fn chosen_of(&self) -> Option<Of> {
        match &self.selection {
            Selection::Words { .. } => self.selection.words().map(Of::Words),
            Selection::Objects { page, held, .. } if held.len() > 1 => {
                Some(Of::Lines(*page, held.iter().map(|h| h.id).collect()))
            }
            _ => None,
        }
    }

    /// Keep the words selected with the read tool, or the lines among several objects
    /// selected with the arrow, ready to restyle ([`Chosen`]), read from `pdf` when the
    /// selection changes. The last selection's changes are kept first, as clicking away
    /// keeps them.
    pub fn sync_chosen(&mut self, pdf: &limarepdf_core::Pdf) {
        // Read first: after a change, the selected objects are found again as it reads.
        if let Some((page, _)) = self.selection.objects() {
            self.objects(pdf, page);
        }
        let of = self.chosen_of();
        if of.is_some() && self.chosen.as_ref().map(|c| &c.of) == of.as_ref() {
            return;
        }
        self.keep(Typed::Words);
        self.chosen = None;
        let Some(of) = of else {
            return;
        };
        let mut c = Chosen::new(of.clone());
        match of {
            Of::Words(words) => {
                for p in words.0 .0..=words.1 .0 {
                    let n = self.words(pdf, p).len();
                    self.objects(pdf, p);
                    if let Some(range) = self.selection.words_on(p, n) {
                        c.add_page(p, &self.words[&p][range], &self.objs[&p]);
                    }
                }
            }
            Of::Lines(page, ids) => c.add_lines(page, &ids, &self.objs[&page]),
        }
        self.chosen = Some(c);
    }

    /// The words or lines to restyle, when they are the selection's as it is now.
    fn chosen_now(&self) -> Option<&Chosen> {
        let of = self.chosen_of()?;
        self.chosen.as_ref().filter(|c| c.of == of)
    }

    /// Whether the inspector shows the selected words' look: some of them can be restyled.
    fn words_panel(&self) -> bool {
        self.selection.words().is_some() && self.chosen_now().is_some_and(Chosen::restylable)
    }

    /// Style `s` (Bold, Italic, Underline, Strikethrough) on or off by Word's rule, as one
    /// undo step: for the words selected with the read tool, or the lines of page text
    /// selected with the arrow. In the line or paragraph being edited on the page, for what
    /// is selected there, or the word at the caret, as Ctrl+B there does: the typing stays
    /// open and takes the keyboard back. Returns what to say when none of the selected words
    /// or lines can change.
    pub fn switch_style(
        &mut self,
        ctx: &egui::Context,
        pdf: &limarepdf_core::Pdf,
        s: Switch,
    ) -> Option<String> {
        if self.chosen_of().is_some() {
            self.sync_chosen(pdf);
            let c = self.chosen.as_mut()?;
            if !c.restylable() {
                return c.left.said();
            }
            c.text.switch_style(s);
            self.keep(Typed::Words);
            return None;
        }
        let scope = self.scope;
        if let Some(pe) = self.para.as_mut() {
            let sel = page_text::held(ctx, para_id(scope, pe.page)).unwrap_or((0, 0));
            pe.text.switch_style(sel, s);
            pe.refocus = true;
            return None;
        }
        let (page, id) = self.sel()?;
        let visible = self.objs.get(&page)?.get(id)?;
        if visible.kind != ObjectKind::Text || visible.hidden {
            return None;
        }
        self.sync_insp();
        let insp = self.insp.as_mut()?;
        if let Some(le) = (self.line_edit.as_mut()).filter(|le| (le.page, le.id) == (page, id)) {
            let sel = page_text::held(ctx, line_edit_id(scope, page)).unwrap_or((0, 0));
            insp.text.switch_style(sel, s);
            le.refocus = true;
            return None;
        }
        let all = (0, insp.text.text().chars().count());
        insp.text.switch_style(all, s);
        self.commit_insp();
        None
    }

    /// Delete the words selected with the read tool from their lines, as one undo step
    /// across lines and pages, as Delete and Backspace take a selection out of a word
    /// processor's text ([`crate::styled::Across::delete`]); nothing is selected after.
    /// Returns what to say when none of them can change.
    pub fn delete_words(&mut self, pdf: &limarepdf_core::Pdf) -> Option<String> {
        self.selection.words()?;
        self.sync_chosen(pdf);
        let across = self.chosen.as_ref().is_some_and(|c| !c.one_line());
        // In a paragraph switched to Paragraph, or across lines of one LimarePDF is sure
        // of, it is taken out there and the paragraph rewraps, the caret where it was, as in
        // a word processor.
        if self.words_paragraph(pdf, across) {
            if let Some(pe) = self.para.as_mut() {
                if let paragraph::ParaPick::Chars(a, b) = pe.pick {
                    let (a, b) = (a.min(b), a.max(b));
                    pe.text.delete((a, b));
                    // A space left on both sides of where they were: one goes too, by
                    // Word's rule, as it does across lines ([`crate::styled::Across`]).
                    let chars: Vec<char> = pe.text.text().chars().collect();
                    let space = |i: usize| chars.get(i).is_some_and(|&c| c == ' ');
                    if a > 0 && space(a - 1) && space(a) {
                        pe.text.delete((a, a + 1));
                    }
                    pe.pick = paragraph::ParaPick::Chars(a, a);
                }
            }
            return None;
        }
        let c = self.chosen.as_mut()?;
        if !c.restylable() {
            return c.left.said();
        }
        c.text.delete();
        let c = self.chosen.take()?;
        self.selection.clear_words();
        self.actions.push(Action::Restyle(c.changes(), c.left));
        None
    }

    /// After a change to the document, select again the words `sel` selected, as the page
    /// reads now, when they still read `was`; else nothing is selected, rather than other
    /// words.
    pub fn reselect(&mut self, pdf: &limarepdf_core::Pdf, sel: Selection, was: Option<String>) {
        let Selection::Words { anchor, end } = sel else {
            return;
        };
        self.extend_words(pdf, anchor);
        self.extend_words(pdf, end);
        self.selection = Selection::Words { anchor, end };
        if self.selected_text() != was {
            self.selection.clear_words();
        }
    }

    /// After lines of `page` moved along their rows (aligned), before its objects are read
    /// again: each line selected there is to be found where it is now, among `objs`, the
    /// line of its text in its row nearest where it started.
    pub fn lines_moved(&mut self, page: usize, objs: &[PageObject]) {
        self.selection.expect(page, |h| {
            let (a, text) = (h.bbox, &h.text);
            let row = |o: &&PageObject| {
                ObjKind::of(o) == h.kind && o.text == *text && o.bbox[1] < a[3] && a[1] < o.bbox[3]
            };
            let off = |o: &PageObject| (o.bbox[0] - a[0]).abs();
            let there = objs.iter().filter(row);
            if let Some(o) = there.min_by(|x, y| off(x).total_cmp(&off(y))) {
                h.bbox = o.bbox;
            }
        });
    }

    /// The look of the words selected with the read tool, across lines and pages, which
    /// the band's Font group changes ([`Self::font_band`]).
    fn words_ui(&mut self, ui: &mut egui::Ui) {
        let Some(c) = self.chosen.as_ref() else {
            return;
        };
        ui.add_space(4.0);
        let [font, size] = look_facts(&c.text);
        let editing = ("Editing", "Selected words".into());
        facts(ui, "words-look", &[editing, font, size]);
    }

    /// Edit's Font group (ENH-38): the font list, size, Bold, Italic, Underline,
    /// Strikethrough and the colour, for the text they change: the new text being typed (what
    /// is selected in it) or, before it, the next new text's look; the words selected with
    /// the read tool; the line of page text selected or being edited (what is selected in
    /// it); the lines among several objects. With none of them, the next new text's look,
    /// greyed. Changes apply as they are made, each finished one an undo step
    /// ([`Self::settle_look`]); the typing stays open and takes the keyboard back. `compact`:
    /// on one row.
    pub fn font_band(&mut self, ui: &mut egui::Ui, compact: bool) {
        if self.adding_text() {
            let Some(a) = self.adding.as_mut() else {
                self.next_text_look(ui, compact);
                return;
            };
            let end = a.text.text().chars().count();
            let sel = page_text::held(ui.ctx(), a.id()).unwrap_or((end, end));
            let mut text = InLine {
                text: &mut a.text,
                sel,
            };
            if styles_ui(ui, &mut text, 4.0..=200.0, &[], compact) {
                a.refocus = true;
            }
            return;
        }
        if self.chosen_now().is_some_and(Chosen::restylable) {
            if let Some(c) = self.chosen.as_mut() {
                styles_ui(ui, &mut c.text, 1.0..=400.0, &c.in_pdf, compact);
                return;
            }
        }
        // The paragraph being edited: what is selected in it, else the caret's look.
        let scope = self.scope;
        if let Some(pe) = self.para.as_mut() {
            let n = pe.text.text().chars().count();
            let sel = page_text::held(ui.ctx(), para_id(scope, pe.page)).unwrap_or((n, n));
            let para = pe.setting.paragraph();
            let origins = pe.text.origins();
            let (a, b) = (sel.0.min(sel.1), sel.0.max(sel.1));
            let mut in_pdf: Vec<String> = Vec::new();
            for k in (a.saturating_sub(usize::from(a == b))..b.max(a + 1))
                .filter_map(|j| origins.get(j).copied().flatten())
            {
                let name = para.span_at(k).and_then(|i| para.spans.get(i));
                if let Some(name) = name.map(|s| s.font_name.clone()) {
                    if !in_pdf.contains(&name) {
                        in_pdf.push(name);
                    }
                }
            }
            let mut text = InLine {
                text: &mut pe.text,
                sel,
            };
            if styles_ui(ui, &mut text, 1.0..=400.0, &in_pdf, compact) {
                pe.refocus = true;
            }
            return;
        }
        self.sync_insp();
        let line = self.insp.as_ref().and_then(|insp| {
            let (page, id) = insp.key;
            let o = self.objs.get(&page)?.get(id)?;
            (o.kind == ObjectKind::Text && !o.hidden && self.selection.object().is_some())
                .then(|| o.clone())
        });
        if let (Some(obj), Some(insp)) = (line, self.insp.as_mut()) {
            // What is selected in the line being edited on the page, else all of it.
            let sel = match self.line_edit.as_ref() {
                Some(le) => {
                    page_text::held(ui.ctx(), line_edit_id(self.scope, le.page)).unwrap_or((0, 0))
                }
                None => (0, insp.text.text().chars().count()),
            };
            let in_pdf = pdf_fonts(&obj, sel);
            let mut text = InLine {
                text: &mut insp.text,
                sel,
            };
            styles_ui(ui, &mut text, 1.0..=400.0, &in_pdf, compact);
            return;
        }
        ui.add_enabled_ui(false, |ui| self.next_text_look(ui, compact));
    }

    /// The look of the next new text, in the band's Font group.
    fn next_text_look(&mut self, ui: &mut egui::Ui, compact: bool) {
        ui.with_layout(look_layout(compact), |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            ui.horizontal(|ui| {
                font_field(ui, |ui| {
                    crate::font_list::ui(ui, &mut self.tfont, false, &[])
                });
                if let Some(size) = size_box(ui, Some(self.tsize), 4.0..=200.0) {
                    self.tsize = size;
                }
            });
            ui.horizontal(|ui| {
                crate::font_list::styles(ui, &mut self.tfont, &mut self.tlines);
                if let Some(c) = text_color_button(ui, &[self.tcolor]) {
                    self.tcolor = c;
                }
            });
        });
    }

    /// Keeps the changes the band's Font group made, once they are finished (the pointer
    /// let go, no list open), each an undo step: the selected words' or lines', or the
    /// selected line's when it isn't being edited (one being edited keeps them with its
    /// typing). Each frame, whether or not the inspector is shown.
    pub fn settle_look(&mut self, ctx: &egui::Context) {
        let settled = settled(ctx);
        let object =
            self.line_edit.is_none() && self.para.is_none() && self.selection.object().is_some();
        if let Some(insp) = self.insp.as_mut().filter(|_| object) {
            // The line being edited on the page watches its own changes.
            let now = ctx.input(|i| i.time);
            insp.history.observe(&insp.text, None, now, settled);
        }
        if settled {
            self.keep(Typed::Words);
            if object {
                self.commit_insp();
            }
        }
    }

    /// The selected annotation: what and whose it is, and its colour, opacity and comment,
    /// each finished change kept at once as one undo step.
    /// The selected link's controls (ENH-17): Link to, the address or page, Show as a link,
    /// as the Edit link window has them. A change is kept at once, an address when its box
    /// is left or at Enter, each one undo step; an address not taken says why and isn't.
    fn link_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(l) = self.selected_link().cloned() else {
            return;
        };
        let Some((page, _)) = self.selection.link() else {
            return;
        };
        let pages = self.page_count.max(1);
        let form = || crate::dialogs::LinkForm::of(&l.target, l.underlined, pages, page);
        // Made again when the link was changed some other way (Edit link, Undo, Redo), or
        // its next change here would put back how it was (#439).
        let key = (page, l.id, l.target.clone(), l.underlined);
        if self.link_insp.as_ref().is_none_or(|i| i.key != key) {
            self.link_insp = Some(LinkInsp { key, form: form() });
        }
        let Some(insp) = self.link_insp.as_mut() else {
            return;
        };
        note(ui, format!("Page {}", page + 1));
        if let LinkTarget::Unfollowed(u) = &l.target {
            note(ui, format!("Now: {}", unfollowed(u)));
        }
        ui.separator();
        let before = insp.form.clone();
        let (field, enter) = insp.form.ui(ui, ("link inspector", page));
        // The address waits for the box to be left; Link to, the page and the look apply
        // at once.
        let typing = field.has_focus() && !enter;
        let address = |f: &crate::dialogs::LinkForm| (f.web.clone(), f.email.clone());
        let only_typed = address(&before) != address(&insp.form) && before.to == insp.form.to;
        let left = field.lost_focus() || enter;
        let changed = insp.form != before && !(typing && only_typed);
        if !(changed || left) {
            return;
        }
        let Ok(target) = insp.form.target() else {
            return;
        };
        let underline = insp.form.underline;
        if target != l.target || underline != l.underlined {
            let set = Action::SetLink(page, l.id, target, underline);
            self.actions.push(set);
        }
    }

    fn annot_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(a) = self.selected_annot().cloned() else {
            ui.weak("Nothing selected.");
            return;
        };
        let now = AnnotEdit::of(&a);
        if self.annot_insp.as_ref().is_none_or(|(id, _)| *id != a.id) {
            self.annot_insp = Some((a.id, now.clone()));
        }
        let replies: Vec<Annot> = self
            .annots
            .get(&a.page)
            .into_iter()
            .flatten()
            .filter(|r| r.reply_to == Some(a.id))
            .cloned()
            .collect();
        // What it is heads the panel (`Editor::heading`).
        let page = (self.annot_page.clone()).unwrap_or_else(|| (a.page + 1).to_string());
        let mut about = vec![format!("Page {page}")];
        about.extend(
            [&a.author, &a.modified]
                .into_iter()
                .filter(|s| !s.is_empty())
                .cloned(),
        );
        note(ui, about.join(" · "));
        if a.locked() {
            note(ui, "Locked: can't be changed or deleted.");
        }
        if a.unread {
            note(ui, format!("{TOO_LARGE}: can't be changed."));
        }
        // They don't change it: a locked one takes them too, as it is answered.
        self.status_ui(ui, &a);
        ui.separator();
        let Some((_, e)) = self.annot_insp.as_mut() else {
            return;
        };
        let mut done = false;
        ui.add_enabled_ui(!a.locked(), |ui| {
            // Its text and looks weren't read: it can only be deleted.
            if a.unread {
                if theme::glyph_button(ui, icon::TRASH, "Delete").clicked() {
                    self.actions.push(Action::DeleteAnnots(a.page, vec![a.id]));
                    done = true;
                }
                return;
            }
            match e.text.as_mut() {
                // A text box's colour is its fill, set with its text.
                Some(s) => text_style_ui(ui, s),
                // A stamp's colours are part of its drawing.
                None if a.kind == AnnotKind::Stamp => {}
                None => {
                    let filled = e.shape.as_ref().is_some_and(|s| s.fill.is_some());
                    ui.horizontal(|ui| {
                        match &a.kind {
                            // A line's, polyline's or drawing's colour is all it draws: no tick
                            // (#436). One with none (another app's) shows black until one is
                            // chosen.
                            AnnotKind::Line | AnnotKind::PolyLine | AnnotKind::Ink => {
                                ui.label("Line");
                                let mut c = e.color.unwrap_or([0.0; 3]);
                                if color_button(ui, &mut c, "Line colour").changed() {
                                    e.color = Some(c);
                                }
                            }
                            kind => {
                                let shape = matches!(
                                    kind,
                                    AnnotKind::Square | AnnotKind::Circle | AnnotKind::Polygon
                                );
                                let (label, name) = match shape {
                                    true => ("Outline", "Outline colour"),
                                    false => ("Colour", "Colour"),
                                };
                                let mut on = e.color.is_some();
                                let r = match shape {
                                    true => look_tick(ui, &mut on, filled, label),
                                    false => ui.checkbox(&mut on, label),
                                };
                                if r.changed() {
                                    e.color = on.then_some(a.color.unwrap_or([0.0; 3]));
                                }
                                if let Some(c) = e.color.as_mut() {
                                    color_button(ui, c, name);
                                }
                            }
                        }
                        if let Some(s) = e.shape.as_mut() {
                            ui.add(line_width(&mut s.width, 0.0..=40.0, "Line width"));
                        }
                    });
                }
            }
            let outlined = e.color.is_some();
            if let Some(s) = e.shape.as_mut() {
                match a.kind {
                    // A cloudy border too, as Acrobat's border styles (#243).
                    AnnotKind::Square | AnnotKind::Circle | AnnotKind::Polygon => {
                        ui.horizontal(|ui| {
                            let mut on = s.fill.is_some();
                            if look_tick(ui, &mut on, outlined, "Fill").changed() {
                                s.fill = on.then_some([1.0, 1.0, 0.6]);
                            }
                            if let Some(c) = s.fill.as_mut() {
                                color_button(ui, c, "Fill colour");
                            }
                        });
                        ui.checkbox(&mut s.cloudy, "Cloudy border");
                    }
                    AnnotKind::Line | AnnotKind::PolyLine => {
                        ui.checkbox(&mut s.arrow, "Arrowhead");
                    }
                    _ => {}
                }
            }
            // A callout's, after its text box's rows (#243).
            if let Some(on) = e.arrow.as_mut() {
                ui.checkbox(on, "Arrowhead");
            }
            // A redaction mark's look once applied (#253), which new marks can take.
            if let Some(look) = e.redaction.as_mut() {
                ui.separator();
                ui.strong("Once applied");
                let asked = redaction::look_ui(ui, look, &self.redact_codes);
                self.edit_codes |= asked.edit_codes;
                let same = same_look(look, &self.redact_look);
                let r = ui.add_enabled(!same, egui::Button::new("Use this look for new marks"));
                if r.clicked() {
                    self.redact_look = look.clone();
                }
            }
            // A file attachment's icon, as Acrobat offers them (#245).
            if let Some(icon) = e.icon.as_mut() {
                ui.horizontal(|ui| {
                    ui.label("Icon");
                    let r = egui::ComboBox::from_id_salt(("attach-icon", a.id))
                        .selected_text(icon.label())
                        .show_ui(ui, |ui| {
                            for i in AttachIcon::ALL {
                                ui.selectable_value(icon, i, i.label());
                            }
                        });
                    dialogs::set_name(&r.response, "Icon");
                });
            }
            ui.horizontal(|ui| {
                ui.label("Opacity");
                let mut pct = e.opacity * 100.0;
                let r = dialogs::slider(ui, &mut pct, 0.0..=100.0, " %", "Opacity");
                if r.changed() {
                    e.opacity = pct / 100.0;
                }
            });
            // Open on the page, its text is typed there: one editor for it (ENH-13).
            let typed_on_page = self.writing.as_ref().is_some_and(|w| w.id == Some(a.id));
            let mut left = false;
            if !typed_on_page {
                let label = match a.kind {
                    _ if e.text.is_some() => "Text",
                    // Acrobat's name for an attachment's text.
                    AnnotKind::Attachment => "Description",
                    _ => "Comment",
                };
                ui.label(label);
                // A text box's text is set in Helvetica, or its embedded face: what neither
                // has isn't typed, as on the page. A comment is a text string, which takes
                // any.
                let id = self.scope.with(("annot-text", a.id));
                if e.text.is_some() && ui.ctx().memory(|m| m.has_focus(id)) {
                    let helvetica = FontChoice::default();
                    if let Some(c) = page_text::leave_out_untypable(ui, false, helvetica) {
                        let note = page_text::note(&c).to_string();
                        self.text_refused.mark(ui.ctx(), note);
                    }
                }
                crate::spell::apply(ui.ctx(), id, &mut e.contents);
                let held =
                    egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range());
                let mut out = egui::TextEdit::multiline(&mut page_text::Clusters(&mut e.contents))
                    .id(id)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .show(ui);
                page_text::snap_drawn(ui.ctx(), id, &mut out, &e.contents, held);
                crate::spell::marks(ui, id, &out, &e.contents);
                crate::spell::menu_on(&out.response.response, id);
                self.text_refused.show(ui.ctx(), &out, id);
                dialogs::set_name(&out.response.response, label);
                // Changes are kept as they are made, each finished one a step to undo; the
                // comment when it is left, by Tab too, which puts the keyboard on the next
                // control (PB-20).
                left = out.response.response.lost_focus();
            }
            // A text box's words Helvetica lacks, which go to an installed font.
            if e.text.is_some() {
                let on_page = self.writing.as_ref().filter(|_| typed_on_page);
                let text = on_page.map_or(e.contents.as_str(), |w| w.text.as_str());
                let helvetica = FontChoice::default();
                if let Some((said, why)) = page_text::fallback_note(&[(helvetica, text)]) {
                    note(ui, &said).on_hover_text(why);
                }
            }
            // The keyboard back in its text on the page doesn't hold a change made here.
            let ctx = ui.ctx();
            let settled = settled(ctx)
                || (typed_on_page
                    && !egui::Popup::is_any_open(ctx)
                    && !ctx.input(|i| i.pointer.any_down()));
            if theme::glyph_button(ui, icon::TRASH, "Delete").clicked() {
                // What is typed on the page goes with it.
                if typed_on_page {
                    self.writing = None;
                }
                self.actions.push(Action::DeleteAnnots(a.page, vec![a.id]));
                done = true;
            } else if !e.same_as(&now) && (settled || left) {
                self.actions.push(Action::SetAnnot(a.page, a.id, e.clone()));
                done = true;
            }
        });
        // Read again from the annotation once the change is made.
        if done {
            self.annot_insp = None;
        }
        self.file_ui(ui, &a);
        // Replies, then a box to add one. Answering doesn't change the annotation, so
        // locked ones can be answered too.
        ui.separator();
        for r in &replies {
            let who: Vec<String> = [&r.author, &r.modified]
                .into_iter()
                .map(|s| limarepdf_core::display_line(s, 80))
                .filter(|s| !s.is_empty())
                .collect();
            note(
                ui,
                if who.is_empty() {
                    "Reply".to_string()
                } else {
                    who.join(" · ")
                },
            );
            match r.unread {
                true => ui.weak(TOO_LARGE),
                false => ui.label(limarepdf_core::display_text(&r.contents, 2000)),
            };
            ui.add_space(4.0);
        }
        // The comment's own draft, kept when another is selected (Q1); Ctrl+Enter adds it,
        // as the button does. Asked before the box takes the key as a line break.
        let id = self.scope.with(("reply", a.id));
        let ctrl_enter = ui.ctx().memory(|m| m.has_focus(id))
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        let draft = self.drafts.entry(a.id).or_insert(Draft {
            page: Some(a.page),
            text: String::new(),
        });
        draft.page = Some(a.page);
        crate::spell::apply(ui.ctx(), id, &mut draft.text);
        let shown = egui::TextEdit::multiline(&mut draft.text)
            .id(id)
            .hint_text("Reply")
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .show(ui);
        crate::spell::marks(ui, id, &shown, &draft.text);
        let out = shown.response.response;
        crate::spell::menu_on(&out, id);
        dialogs::set_name(&out, "Reply");
        if self.reply_focus {
            out.request_focus();
            self.reply_focus = false;
        }
        let ready = !draft.text.trim().is_empty();
        let add = ui.add_enabled(
            ready,
            egui::Button::new((theme::icon(icon::ARROW_BEND_UP_LEFT), "Add reply")),
        );
        dialogs::set_name(&add, "Add reply");
        if ready && (add.clicked() || ctrl_enter) {
            let text = std::mem::take(&mut draft.text);
            self.actions.push(Action::Reply(a.page, a.id, text));
        }
        if self.drafts.get(&a.id).is_some_and(|d| d.text.is_empty()) {
            self.drafts.remove(&a.id);
        }
    }

    /// Several comments selected (#246's Q4 B): their page; Status and the tick, set on them
    /// all; their colour, while each has one of its own (not a text box's or callout's, set
    /// with its text, nor a stamp's), and their opacity, each change one undo step; then
    /// Delete, which takes them all with their replies. Their text and other looks are each
    /// one's own, changed with it selected alone.
    fn annots_inspector(&mut self, ui: &mut egui::Ui) {
        let all: Vec<Annot> = self.selected_annots().into_iter().cloned().collect();
        let Some((page, _)) = self.selection.annots().filter(|_| !all.is_empty()) else {
            ui.weak("Nothing selected.");
            return;
        };
        let ids: Vec<(u32, u16)> = all.iter().map(|a| a.id).collect();
        let shown = (self.annot_page.clone()).unwrap_or_else(|| (page + 1).to_string());
        note(ui, format!("Page {shown}"));
        ui.horizontal(|ui| {
            ui.label("Status");
            let states: Vec<ReviewState> = all.iter().map(Annot::review_state).collect();
            let shared = (states.first().copied()).filter(|s| states.iter().all(|t| t == s));
            let mut chosen = shared;
            let r = egui::ComboBox::from_id_salt(("annots-status", page))
                .selected_text(shared.map_or("Mixed", ReviewState::name))
                .show_ui(ui, |ui| {
                    for s in ReviewState::ALL {
                        ui.selectable_value(&mut chosen, Some(s), s.name());
                    }
                });
            dialogs::set_name(&r.response, "Status");
            if let Some(s) = chosen.filter(|_| chosen != shared) {
                self.actions.push(Action::SetStatus(page, ids.clone(), s));
            }
            // On for all, or off for all once each has it.
            let mut on = all.iter().all(|a| a.is_ticked_by(&self.author));
            let tick = ui.checkbox(&mut on, "Tick").on_hover_text(TICK_TIP);
            if tick.changed() {
                self.actions.push(Action::SetTicked(page, ids.clone(), on));
            }
        });
        ui.separator();
        // Those whose looks were read: one too large to read can only be deleted.
        let read: Vec<&Annot> = all.iter().filter(|a| !a.unread).collect();
        let read_ids: Vec<(u32, u16)> = read.iter().map(|a| a.id).collect();
        let own = |a: &&Annot| a.text_style.is_none() && a.kind != AnnotKind::Stamp;
        let coloured = !read.is_empty() && read.iter().all(own);
        let colour_now = coloured.then(|| read.iter().find_map(|a| a.color).unwrap_or([0.0; 3]));
        let opacity_now = read.first().map_or(1.0, |a| a.opacity);
        if (self.annots_insp.as_ref()).is_none_or(|l| l.ids != read_ids) {
            self.annots_insp = Some(AnnotsLook {
                ids: read_ids.clone(),
                colour: colour_now,
                opacity: opacity_now,
            });
        }
        let Some(look) = self.annots_insp.as_mut() else {
            return;
        };
        ui.add_enabled_ui(!read.is_empty(), |ui| {
            if let Some(c) = look.colour.as_mut() {
                ui.horizontal(|ui| {
                    ui.label("Colour");
                    color_button(ui, c, "Colour");
                });
            }
            ui.horizontal(|ui| {
                ui.label("Opacity");
                let mut pct = look.opacity * 100.0;
                let r = dialogs::slider(ui, &mut pct, 0.0..=100.0, " %", "Opacity");
                if r.changed() {
                    look.opacity = pct / 100.0;
                }
            });
        });
        // Redaction marks share their look once applied (#253), shown as the first's and
        // given to them all once a change settles.
        if !read.is_empty() && read.iter().all(|a| a.kind == AnnotKind::Redact) {
            let first = read[0].redaction.clone().unwrap_or_default();
            if (self.redact_many.as_ref()).is_none_or(|(i, _)| *i != read_ids) {
                self.redact_many = Some((read_ids.clone(), first.clone()));
            }
            if let Some((_, shared)) = self.redact_many.as_mut() {
                ui.separator();
                ui.strong("Once applied");
                let asked = redaction::look_ui(ui, shared, &self.redact_codes);
                self.edit_codes |= asked.edit_codes;
                let same = same_look(shared, &self.redact_look);
                let r = ui.add_enabled(!same, egui::Button::new("Use this look for new marks"));
                if r.clicked() {
                    self.redact_look = shared.clone();
                }
                if !same_look(shared, &first) && settled(ui.ctx()) {
                    let ids = read_ids.clone();
                    let change = Action::SetRedactLooks(page, ids, shared.clone());
                    self.actions.push(change);
                    self.redact_many = None;
                }
            }
        }
        // Each change made once it settles, as one comment's is.
        let new_colour = match (look.colour, colour_now) {
            (Some(c), Some(was)) if !same_color(c, was) => Some(c),
            _ => None,
        };
        let new_opacity = Some(look.opacity).filter(|o| (o - opacity_now).abs() > 1e-4);
        if (new_colour.is_some() || new_opacity.is_some()) && settled(ui.ctx()) {
            let change = Action::SetAnnotLooks(page, read_ids, new_colour, new_opacity);
            self.actions.push(change);
            self.annots_insp = None;
        }
        if theme::glyph_button(ui, icon::TRASH, "Delete").clicked() {
            self.actions.push(Action::DeleteAnnots(page, ids));
        }
    }

    /// File attachment `a`'s file (#245): its name and size, then Open file and Save file….
    /// Neither changes the comment, so a locked one's file opens too.
    fn file_ui(&mut self, ui: &mut egui::Ui, a: &Annot) {
        let Some(f) = &a.file else {
            return;
        };
        ui.separator();
        let mut line = limarepdf_core::display_line(&f.name, 120);
        if let Some(n) = f.size {
            let n = usize::try_from(n).unwrap_or(usize::MAX);
            line += &format!(" · {}", crate::reduce_size::size_text(n));
        }
        ui.label(line);
        if !f.embedded {
            note(ui, "The document only names this file: it doesn't hold it.");
            return;
        }
        let opens = crate::opened::can_open(&f.name);
        ui.horizontal(|ui| {
            let open = ui.add_enabled(opens, egui::Button::new("Open file"));
            let why = crate::actions::OPENS_NOT;
            if open.on_disabled_hover_text(why).clicked() {
                self.actions.push(Action::OpenAttached(a.page, a.id));
            }
            if ui.button("Save file…").clicked() {
                self.actions.push(Action::SaveAttached(a.page, a.id));
            }
        });
    }

    /// Comment `a`'s review status, as Acrobat's Set Status, and the comment name's tick
    /// (#244), each change one undo step; then who set the status and when, the newest first,
    /// the earlier ones faint (at most [`STATUS_LINES`]).
    fn status_ui(&mut self, ui: &mut egui::Ui, a: &Annot) {
        ui.horizontal(|ui| {
            ui.label("Status");
            let now = a.review_state();
            let mut chosen = now;
            let r = egui::ComboBox::from_id_salt(("annot-status", a.id))
                .selected_text(now.name())
                .show_ui(ui, |ui| {
                    for s in ReviewState::ALL {
                        ui.selectable_value(&mut chosen, s, s.name());
                    }
                });
            dialogs::set_name(&r.response, "Status");
            if chosen != now {
                self.actions
                    .push(Action::SetStatus(a.page, vec![a.id], chosen));
            }
            let mut on = a.is_ticked_by(&self.author);
            let tick = ui.checkbox(&mut on, "Tick").on_hover_text(TICK_TIP);
            if tick.changed() {
                self.actions.push(Action::SetTicked(a.page, vec![a.id], on));
            }
        });
        for (i, s) in a.status.iter().take(STATUS_LINES).enumerate() {
            let mut line = s.state.name().to_string();
            let by = limarepdf_core::display_line(&s.by, 80);
            if !by.is_empty() {
                line += &format!(" by {by}");
            }
            if !s.date.is_empty() {
                line += &format!(" · {}", s.date);
            }
            match i {
                0 => ui.label(egui::RichText::new(line).size(12.0)),
                _ => note(ui, line),
            };
        }
        if let Some(more) = a.status.len().checked_sub(STATUS_LINES).filter(|&n| n > 0) {
            note(ui, format!("and {more} earlier"));
        }
    }

    /// The right-hand inspector: tool options, new-text entry and properties of the selected object.
    /// The stamp tool's options: the ready-made stamps, your own wordings, the
    /// name-and-date switch and the pictures used before.
    fn stamp_ui(&mut self, ui: &mut egui::Ui) {
        let look = |word: &str, color: StampColor| {
            let [r, g, b] = color.rgb().map(|c| (c * 255.0) as u8);
            egui::RichText::new(word)
                .strong()
                .color(Color32::from_rgb(r, g, b))
        };
        for k in StampKind::ALL {
            let pick = StampPick::Text(k);
            let text = look(&k.label().to_uppercase(), k.color());
            if ui.selectable_label(self.stamp == pick, text).clicked() {
                self.stamp = pick;
            }
        }
        let mut remove = None;
        for (i, (word, color)) in self.stamp_wordings.iter().enumerate() {
            let pick = StampPick::Custom(word.clone(), *color);
            let r = ui.selectable_label(self.stamp == pick, look(word, *color));
            if r.clicked() {
                self.stamp = pick;
            }
            r.context_menu(|ui| {
                if ui.button("Remove from the list").clicked() {
                    remove = Some(i);
                    ui.close();
                }
            });
        }
        if let Some(i) = remove {
            let (word, color) = self.stamp_wordings.remove(i);
            if self.stamp == StampPick::Custom(word, color) {
                self.stamp = StampPick::Text(StampKind::Approved);
            }
        }
        ui.label("Your own wording");
        // A colour applies to what is typed next and to the picked wording of your own.
        ui.horizontal(|ui| {
            for c in StampColor::ALL {
                let name = format!("{}{}", c.name()[..1].to_uppercase(), &c.name()[1..]);
                if ui
                    .selectable_label(self.stamp_draft_color == c, look(&name, c))
                    .clicked()
                {
                    self.stamp_draft_color = c;
                    if let StampPick::Custom(word, color) = &mut self.stamp {
                        *color = c;
                        for w in self.stamp_wordings.iter_mut().filter(|w| w.0 == *word) {
                            w.1 = c;
                        }
                    }
                }
            }
        });
        let entry = ui.add(
            egui::TextEdit::singleline(&mut self.stamp_draft)
                .hint_text("Type, then click on the page")
                .desired_width(f32::INFINITY),
        );
        dialogs::set_name(&entry, "Your own stamp");
        // What is typed is the stamp to put down straight away; it joins the list when
        // the box is left (Enter, or a click on the page or elsewhere).
        let wording = limarepdf_core::stamp_wording(&self.stamp_draft);
        if let (true, Ok(word)) = (entry.changed(), &wording) {
            self.stamp = StampPick::Custom(word.clone(), self.stamp_draft_color);
        }
        match wording {
            Ok(word) if entry.lost_focus() => {
                let pick = (word, self.stamp_draft_color);
                self.stamp_wordings.retain(|w| w.0 != pick.0);
                self.stamp_wordings.insert(0, pick.clone());
                self.stamp_wordings
                    .truncate(crate::settings::STAMP_WORDINGS);
                self.stamp = StampPick::Custom(pick.0, pick.1);
                self.stamp_draft.clear();
            }
            Err(e) if !self.stamp_draft.trim().is_empty() => {
                let e = e.to_string();
                let e = format!("{}{}", e[..1].to_uppercase(), &e[1..]);
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            _ => {}
        }
        ui.checkbox(&mut self.stamp_name_date, "Add my name and the date");
        ui.add_enabled_ui(self.stamp_name_date, |ui| {
            ui.horizontal(|ui| {
                ui.label("Name");
                let r = ui
                    .add(egui::TextEdit::singleline(&mut self.author).hint_text("No name"))
                    .on_hover_text(
                        "Also signs your comments (Review > Comments > Your name for comments)",
                    );
                dialogs::set_name(&r, "Your name");
            });
        });
        ui.separator();
        ui.label("Pictures");
        let mut remove = None;
        for (i, path) in self.stamp_pictures.iter().enumerate() {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into(),
            );
            let pick = StampPick::Picture(path.clone());
            let r = ui
                .selectable_label(self.stamp == pick, name)
                .on_hover_text(path.display().to_string());
            if r.clicked() {
                self.stamp = pick;
            }
            r.context_menu(|ui| {
                if ui.button("Remove from the list").clicked() {
                    remove = Some(i);
                    ui.close();
                }
            });
        }
        if let Some(i) = remove {
            let path = self.stamp_pictures.remove(i);
            if self.stamp == StampPick::Picture(path) {
                self.stamp = StampPick::Text(StampKind::Approved);
            }
        }
        if ui.button("Choose a picture…").clicked() {
            if let Some(path) = pick_image_path(ui.ctx()) {
                self.stamp_pictures.retain(|p| *p != path);
                self.stamp_pictures.insert(0, path.clone());
                self.stamp_pictures
                    .truncate(crate::settings::STAMP_PICTURES);
                self.stamp = StampPick::Picture(path);
            }
        }
    }

    /// The Create signature window, while open (from the Fill and sign menu or pane, or a
    /// click with nothing saved yet); what it makes is put down where that click was.
    pub fn sign_window(&mut self, ctx: &egui::Context) {
        if let Some((page, place)) =
            self.sign
                .create_ui(ctx, &mut self.sign_kit, &mut self.sign_error)
        {
            self.actions.push(Action::AddSign(page, place));
        }
    }

    /// Part of the inspector was drawn at `rect` this frame: the panel, its heading with
    /// its Collapse button too, its strip or its pop-out. A click anywhere in them doesn't
    /// end a line being edited. (Not the clip rect of the inspector's scrolling contents,
    /// which in the pop-out runs the window's width.)
    pub fn inspector_drawn(&mut self, ctx: &egui::Context, rect: Rect) {
        let pass = ctx.cumulative_pass_nr();
        let (was, at) = self.insp_rect;
        let rect = if at == pass { was.union(rect) } else { rect };
        self.insp_rect = (rect, pass);
    }

    pub fn inspector(&mut self, ui: &mut egui::Ui) {
        if self.selection.annot().is_some() {
            self.annot_inspector(ui);
            return;
        }
        if self.several_annots() {
            self.annots_inspector(ui);
            return;
        }
        if self.selection.link().is_some() {
            self.link_inspector(ui);
            return;
        }
        if self.selection.fields().is_some() {
            self.field_inspector(ui);
            return;
        }
        self.sync_insp();
        let page = self.selection.objects().map(|(p, _)| p);
        let page_err = page.and_then(|p| self.unavailable.get(&p)).cloned();
        if let Some(e) = page_err {
            ui.colored_label(
                Color32::LIGHT_RED,
                format!("Editing is unavailable on this page: {e}"),
            );
        }
        // A tool's options and the selected object's properties are headed by the panel's
        // heading (`Editor::heading`); the object's again below a tool's options.
        match self.tool {
            // The look of the text being typed, or of the next, is changed in the band's
            // Font group ([`Self::font_band`]). A line edited with the tool shows its own.
            Tool::Text if self.adding_text() => {
                let rows = match self.adding.as_mut() {
                    Some(a) => {
                        let end = a.text.text().chars().count();
                        let sel = page_text::held(ui.ctx(), a.id()).unwrap_or((end, end));
                        let text = InLine {
                            text: &mut a.text,
                            sel,
                        };
                        let [font, size] = look_facts(&text);
                        [("Editing", "New text".to_string()), font, size]
                    }
                    None => [
                        ("Editing", "Next new text".into()),
                        ("Font", self.tfont.family_name()),
                        ("Size", format!("{} pt", size_text(self.tsize))),
                    ],
                };
                facts(ui, "new-text-look", &rows);
                // Words the fonts chosen lack, which go to an installed font.
                if let Some(a) = &self.adding {
                    let parts = a.text.drawn_parts();
                    let pieces: Vec<(FontChoice, &str)> = (parts.iter())
                        .map(|p| (a.text.font_of(p), p.text.as_str()))
                        .collect();
                    if let Some((said, why)) = page_text::fallback_note(&pieces) {
                        note(ui, &said).on_hover_text(why);
                    }
                }
                ui.separator();
            }
            Tool::Image => {
                if self.pending_image.is_none() {
                    ui.label("No image chosen.");
                }
                ui.separator();
            }
            // A polygon and a cloud take a rectangle's options, a polyline a line's; they are
            // comments only, never drawn into the page (#243).
            Tool::Rect
            | Tool::Ellipse
            | Tool::Polygon
            | Tool::Cloud
            | Tool::Line
            | Tool::Polyline => {
                let open = matches!(self.tool, Tool::Line | Tool::Polyline);
                let by_corners = Tool::BY_CORNERS.contains(&self.tool);
                if !open {
                    ui.horizontal(|ui| {
                        look_tick(ui, &mut self.fill_on, self.stroke_on, "Fill");
                        color_button(ui, &mut self.fill, "Fill colour");
                    });
                }
                ui.horizontal(|ui| {
                    // A line's colour has no tick: it is all a line draws.
                    let name = if open {
                        "Line colour"
                    } else {
                        look_tick(ui, &mut self.stroke_on, self.fill_on, "Outline");
                        "Outline colour"
                    };
                    color_button(ui, &mut self.stroke, name);
                    ui.add(line_width(&mut self.width, 0.25..=40.0, "Line width"));
                });
                if open && (by_corners || !self.draw_permanent) {
                    ui.checkbox(&mut self.arrow, "Arrowhead");
                }
                if !by_corners {
                    ui.checkbox(&mut self.draw_permanent, "Draw on page (permanent)")
                        .on_hover_text(
                            "Draw into the page itself instead of adding an annotation. It can \
                             still be moved with the arrow, but it is no longer a comment that \
                             other apps can list, hide or remove.",
                        );
                }
                ui.separator();
            }
            Tool::Pen => {
                ui.horizontal(|ui| {
                    color_button(ui, &mut self.pen_color, "Pen colour");
                    ui.add(line_width(&mut self.pen_width, 0.25..=40.0, "Pen width"));
                });
                return;
            }
            Tool::Note => {
                let was = self.note_color;
                ui.horizontal(|ui| {
                    ui.label("Colour");
                    color_button(ui, &mut self.note_color, "Note colour");
                });
                // The colour applies to the note being typed, which then takes the
                // keyboard back.
                if !same_color(self.note_color, was) {
                    if let Some(w) = self.writing.as_mut().filter(|w| w.note && w.id.is_none()) {
                        w.refocus = true;
                    }
                }
                return;
            }
            Tool::Attach => {
                ui.horizontal(|ui| {
                    ui.label("Colour");
                    color_button(ui, &mut self.attach_color, "Attachment colour");
                });
                note(ui, "Click where the file goes, then choose the file.");
                return;
            }
            Tool::Stamp => {
                self.stamp_ui(ui);
                return;
            }
            Tool::Sign => {
                let (kit, author) = (&mut self.sign_kit, &mut self.author);
                let out = self.sign.ui(ui, self.scope, kit, author, self.sign_items);
                self.finish_signing |= out.finish;
                if let Some(e) = &self.sign_error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                return;
            }
            Tool::DigitalSign => {
                ui.label("Click an empty signature field, or drag a box.");
                if !self.digital_fields.is_empty() {
                    ui.add_space(6.0);
                    ui.label("Empty signature fields:");
                    for (name, page) in &self.digital_fields {
                        let text = format!(
                            "{} (page {})",
                            limarepdf_core::display_line(name, 40),
                            page + 1
                        );
                        if ui.button(text).clicked() {
                            self.digital_error = None;
                            self.digital_place = Some(SignPlace::Field(name.clone()));
                        }
                    }
                }
                if let Some(e) = &self.digital_error {
                    ui.add_space(4.0);
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                return;
            }
            Tool::Redact => {
                ui.label("Nothing is removed until the marks are applied.");
                ui.add_space(6.0);
                let n = self.redact_marks;
                // Marks, not areas: one over several lines is one (PB-40).
                ui.label(match n {
                    0 => "No marks yet.".to_string(),
                    1 => "1 mark.".to_string(),
                    n => format!("{n} marks."),
                });
                if ui
                    .add_enabled(n > 0, egui::Button::new("Apply redactions…"))
                    .clicked()
                {
                    self.apply_redactions = true;
                }
                // How new marks look once applied (#253), kept in the settings.
                ui.separator();
                ui.strong("New marks, once applied");
                let asked = redaction::look_ui(ui, &mut self.redact_look, &self.redact_codes);
                self.edit_codes |= asked.edit_codes;
                return;
            }
            Tool::OcrArea => {
                ui.label(
                    "Drag a box over text to recognise it, in a picture or a scan, even on a \
                     page with text of its own.",
                );
                return;
            }
            // A callout is set as a text box is, with an arrowhead or none (#243).
            Tool::TextBox | Tool::Callout => {
                text_style_ui(ui, &mut self.box_style);
                if self.tool == Tool::Callout {
                    ui.checkbox(&mut self.callout_arrow, "Arrowhead");
                }
                // Words Helvetica lacks in a new text box, which go to an installed font.
                if let Some(w) = self.writing.as_ref().filter(|w| !w.note && w.id.is_none()) {
                    let helvetica = FontChoice::default();
                    if let Some((said, why)) = page_text::fallback_note(&[(helvetica, &w.text)]) {
                        note(ui, &said).on_hover_text(why);
                    }
                }
                return;
            }
            // Selected words show their look, several objects theirs; a selected object its
            // properties below.
            Tool::Select | Tool::Read if self.words_panel() => {
                self.words_ui(ui);
                return;
            }
            Tool::Select | Tool::Read if self.selection.object().is_none() && self.has_object() => {
                self.group_ui(ui);
                return;
            }
            Tool::Select | Tool::Read | Tool::Text | Tool::Link | Tool::Field(_) => {}
        }

        // Below a tool's options, the object's own heading.
        let heading = self.tool_heading().and_then(|_| self.object_heading());
        // A paragraph being edited: its look and fonts, not its first line's place.
        if self.para.is_some() {
            if let Some(heading) = heading {
                ui.strong(heading);
            }
            ui.add_space(4.0);
            self.paragraph_inspector(ui);
            return;
        }
        let para_state = self.para_state();
        // A picture's Crop image, pressed while it is cropped (#239).
        let cropping = self.picture_crop().is_some();
        let mut crop_asked = false;
        let Some(insp) = self.insp.as_mut() else {
            return;
        };
        let (page, id) = insp.key;
        let Some(obj) = self.objs.get(&page).and_then(|v| v.get(id)).cloned() else {
            return;
        };
        if let Some(heading) = heading {
            ui.strong(heading);
        }

        // Changes are kept as they are made: each finished one is a step to undo.
        match obj.kind {
            ObjectKind::Text => {
                ui.add_space(4.0);
                // The words are typed on the page (a double-click, or Edit text), as in a
                // word processor, and their look changed in the band's Font group: the
                // panel says what they are.
                if obj.hidden {
                    note(ui, "Used by search and copy.");
                } else {
                    // What is selected in the line being edited on the page, else all of it.
                    let sel = match self.line_edit.as_ref() {
                        Some(le) => page_text::held(ui.ctx(), line_edit_id(self.scope, le.page))
                            .unwrap_or((0, 0)),
                        None => (0, insp.text.text().chars().count()),
                    };
                    let text = InLine {
                        text: &mut insp.text,
                        sel,
                    };
                    let [font, size] = look_facts(&text);
                    let fonts = insp.fonts.as_deref().unwrap_or(&[]);
                    let source = source_font(&obj, fonts, &insp.text);
                    // The selection's fonts as the PDF names them, without a subset's tag.
                    let names = pdf_fonts(&obj, sel);
                    let named: Vec<&str> = names.iter().map(|n| untagged(n)).collect();
                    if let Some(on) = paragraph::editing_switch(ui, para_state) {
                        self.switch = Some(on);
                    }
                    let rows = [
                        font,
                        size,
                        ("PDF font", named.join(", ")),
                        ("Source font", source.into()),
                    ];
                    facts(ui, "line-look", &rows);
                    // Words that go to another font, or a font that can't take new text.
                    if let Some((said, why)) = font_note(&obj, fonts, &insp.text, sel) {
                        note(ui, &said).on_hover_text(why);
                    }
                    // Words the font chosen lacks, which go to an installed font.
                    let pieces = drawn_pieces(&obj, fonts, &insp.text);
                    let chosen: Vec<(FontChoice, &str)> = (pieces.iter())
                        .filter_map(|(p, w)| match w {
                            Wanted::Standard(f) => Some((*f, p.text.as_str())),
                            Wanted::Kept(..) => None,
                        })
                        .collect();
                    if let Some((said, why)) = page_text::fallback_note(&chosen) {
                        note(ui, &said).on_hover_text(why);
                    }
                }
            }
            ObjectKind::Path => {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    look_tick(ui, &mut insp.fill_on, insp.stroke_on, "Fill");
                    color_button(ui, &mut insp.fill, "Fill colour");
                });
                ui.horizontal(|ui| {
                    look_tick(ui, &mut insp.stroke_on, insp.fill_on, "Outline");
                    color_button(ui, &mut insp.stroke, "Outline colour");
                    // A width outside the range (a hairline) is shown as it is: raised to
                    // the range, it would be a change never made.
                    ui.add(line_width(&mut insp.width, 0.25..=100.0, "Outline width"));
                });
            }
            ObjectKind::Image => {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if obj.inline {
                        note(ui, "Inline image: can't be replaced.");
                    } else if theme::glyph_button(ui, icon::IMAGE, "Replace image…").clicked() {
                        if let Some(bytes) = pick_image(ui.ctx()) {
                            self.actions.push(Action::ReplaceImage(page, id, bytes));
                        }
                    }
                    // Beside it, inline pictures too.
                    let (on, name) = (cropping, "Crop image");
                    let b = egui::Button::new((theme::icon(icon::CROP), name)).selected(on);
                    let r = ui.add(b);
                    let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, name);
                    r.widget_info(|| info.clone());
                    crop_asked = r.clicked();
                    // Its text, even on a page with text of its own, which recognising
                    // pages leaves alone (#226).
                    if theme::glyph_button(ui, icon::SCAN, "Recognise text").clicked() {
                        self.actions
                            .push(Action::RecogniseArea(page, obj.bbox, true));
                    }
                    // And written as text that can be edited, its print taken out of it,
                    // read first if need be (#369); not a picture written into the page's
                    // content, which can't be changed.
                    if !obj.inline
                        && theme::glyph_button(ui, icon::CURSOR_TEXT, "Make text editable")
                            .clicked()
                    {
                        self.actions.push(Action::MakeAreaEditable(page, obj.bbox));
                    }
                });
            }
            ObjectKind::Form => {}
        }

        // Position and size, in a section that starts closed and stays as it was left from
        // one object to the next; a field a row, as the section's indent leaves no room for
        // two. They are as if it weren't turned, and its Rotation is last (#238).
        ui.add_space(4.0);
        let (mut x, mut y, mut w, mut h) = (
            insp.geom[0],
            insp.geom[1],
            insp.geom[2] - insp.geom[0],
            insp.geom[3] - insp.geom[1],
        );
        let mut turn = insp.turn;
        let geom_done = section(ui, section_name("Position and size"))
            .id_salt("position-and-size")
            .show(ui, |ui| {
                let mut done = false;
                egui::Grid::new("geom").num_columns(2).show(ui, |ui| {
                    for (label, v, lo) in [
                        ("X", &mut x, -5000.0),
                        ("Y", &mut y, -5000.0),
                        ("Width", &mut w, 1.0),
                        ("Height", &mut h, 1.0),
                    ] {
                        ui.label(label);
                        // A rule's height under 1 pt is shown as it is: raised, it would
                        // be made with the next change.
                        let field = Spin::new(v, lo..=20000.0).length().name(label);
                        // Typed (Enter, or leaving it) or stepped.
                        done |= ui.add(field).changed();
                        ui.end_row();
                    }
                    ui.label("Rotation");
                    let field = Spin::new(&mut turn, -360.0..=360.0).suffix("°");
                    done |= ui.add(field.name("Rotation")).changed();
                    ui.end_row();
                });
                done
            })
            .body_returned
            .unwrap_or(false);
        insp.geom = [x, y, x + w, y + h];
        insp.turn = frame::normal(turn);
        let moved = (insp.geom.iter().zip(&obj.frame)).any(|(a, b)| (a - b).abs() > 0.05);
        let turned = ((insp.turn - obj.turn + 180.0).rem_euclid(360.0) - 180.0).abs() > 0.05;
        if geom_done && (moved || turned) {
            let to = vec![(id, insp.geom, insp.turn)];
            self.actions.push(Action::SetFrames(page, to));
        }
        if crop_asked {
            self.crop_image();
        }

        ui.add_space(6.0);
        if theme::glyph_button(ui, icon::TRASH, "Delete").clicked() {
            // What was changed goes with it.
            self.insp = None;
            self.actions.push(Action::Delete(page, vec![id]));
        } else if settled(ui.ctx()) && self.line_edit.is_none() {
            // A line being edited on the page shows the change as it is made, and keeps
            // it with the typing when the editing finishes.
            self.commit_insp();
        }
    }
}

/// What several objects are, for the inspector: "2 lines of text, 1 shape".
fn kinds_of<'a>(objs: impl Iterator<Item = &'a PageObject>) -> String {
    let mut counts: Vec<(ObjKind, usize)> = Vec::new();
    for o in objs {
        let kind = ObjKind::of(o);
        match counts.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((kind, 1)),
        }
    }
    counts.sort_by_key(|(k, _)| match k {
        ObjKind::Text => 0,
        ObjKind::HiddenText => 1,
        ObjKind::Image => 2,
        ObjKind::Path => 3,
        ObjKind::Form => 4,
    });
    let said: Vec<String> = (counts.into_iter())
        .map(|(kind, n)| {
            let (one, many) = match kind {
                ObjKind::Text => ("line of text", "lines of text"),
                ObjKind::HiddenText => ("line of invisible text", "lines of invisible text"),
                ObjKind::Image => ("image", "images"),
                ObjKind::Path => ("shape", "shapes"),
                ObjKind::Form => ("group", "groups"),
            };
            format!("{n} {}", if n == 1 { one } else { many })
        })
        .collect();
    said.join(", ")
}

/// The look of the shapes among several objects selected: Fill and Outline, each on or off
/// for all of them (shown as mixed when they differ), a colour picked making it that
/// colour for all (and on), and one outline width for all (blank when they differ).
fn shapes_ui(ui: &mut egui::Ui, g: &mut Group) {
    const FILL: Swatch = Swatch {
        name: "Fill colour",
        letter: false,
        within: "in the shapes",
        offered: "In the shapes",
        all: "Make them all this colour",
    };
    const OUTLINE: Swatch = Swatch {
        name: "Outline colour",
        ..FILL
    };
    ui.horizontal(|ui| {
        let all = g.all(|l| l.fill_on);
        let mut on = all == Some(true);
        let r = ui.add(egui::Checkbox::new(&mut on, "Fill").indeterminate(all.is_none()));
        if r.changed() {
            g.set(|l| l.fill_on = on);
        }
        if let Some(c) = colors_button(ui, &g.colors(|l| l.fill), FILL) {
            g.set(|l| (l.fill_on, l.fill) = (true, c));
        }
    });
    ui.horizontal(|ui| {
        let all = g.all(|l| l.stroke_on);
        let mut on = all == Some(true);
        let r = ui.add(egui::Checkbox::new(&mut on, "Outline").indeterminate(all.is_none()));
        if r.changed() {
            g.set(|l| l.stroke_on = on);
        }
        if let Some(c) = colors_button(ui, &g.colors(|l| l.stroke), OUTLINE) {
            g.set(|l| (l.stroke_on, l.stroke) = (true, c));
        }
        // Widths compared to a hundredth of a point, as a change is.
        let widths = g.all(|l| (l.width * 100.0).round() as i64);
        let mut w = g.shapes.first().map_or(1.0, |(.., l)| l.width);
        // A hairline is shown as it is, as for one shape; widths that differ, as nothing.
        let value = line_width(&mut w, 0.25..=100.0, "Outline width");
        let r = ui.add(value.mixed(widths.is_none()));
        if r.changed() {
            g.set(|l| l.width = w);
        }
    });
}

/// A text box's text size and colour, fill and border.
fn text_style_ui(ui: &mut egui::Ui, s: &mut TextStyle) {
    ui.horizontal(|ui| {
        ui.label("Text");
        size_ui(ui, &mut s.size, 4.0..=200.0);
        if let Some(c) = text_color_button(ui, &[s.color]) {
            s.color = c;
        }
    });
    ui.horizontal(|ui| {
        let mut on = s.fill.is_some();
        if ui.checkbox(&mut on, "Background").changed() {
            s.fill = on.then_some([1.0, 1.0, 0.85]);
        }
        if let Some(c) = s.fill.as_mut() {
            color_button(ui, c, "Background colour");
        }
    });
    ui.horizontal(|ui| {
        ui.label("Border");
        ui.add(line_width(&mut s.border, 0.0..=20.0, "Border width"));
    });
}

/// A line's width in points, called `name`, stepped by a quarter point as Word's line
/// weights are. A width outside `range` (a hairline) is shown as it is.
fn line_width<'a>(
    v: &'a mut f32,
    range: std::ops::RangeInclusive<f32>,
    name: &'a str,
) -> Spin<'a, f32> {
    Spin::new(v, range).step(0.25).suffix(" pt").name(name)
}

/// Ask for an image file and return its bytes if it can be decoded.
pub fn pick_image(ctx: &egui::Context) -> Option<Vec<u8>> {
    std::fs::read(pick_image_path(ctx)?).ok()
}

/// Ask for an image file, starting beside the document (#464).
pub fn pick_image_path(ctx: &egui::Context) -> Option<PathBuf> {
    let exts = &crate::app::IMAGE_EXTS;
    let d = crate::app::chooser(ctx).add_filter("Images (PNG, JPEG, TIFF)", exts);
    crate::app::App::pick_file(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use limarepdf_core::Family;

    /// #457: a picture's box, fitted inside the box dragged in any direction, from the
    /// drag's start: as high as a wide box, as wide as a tall one.
    #[test]
    fn a_dragged_pictures_box_fits_inside_the_drag() {
        let at = |x, y| Pos2::new(x, y);
        let fits = [
            ((at(0.0, 0.0), at(300.0, 100.0)), at(200.0, 100.0)),
            ((at(300.0, 300.0), at(0.0, 200.0)), at(100.0, 200.0)),
            ((at(0.0, 0.0), at(100.0, 300.0)), at(100.0, 50.0)),
            ((at(50.0, 50.0), at(-50.0, 350.0)), at(-50.0, 100.0)),
        ];
        for ((a, b), want) in fits {
            let got = fit_aspect(a, b, 2.0);
            assert!((got - want).length() < 0.01, "{a:?} to {b:?}: {got:?}");
        }
    }

    /// BUG-38: egui's pickers show a PDF colour as the page does, and give back the
    /// value they show.
    #[test]
    fn pickers_show_pdf_colours_as_the_page_does() {
        let colours = [
            [0.5, 0.5, 0.5],
            [0.2, 0.6, 0.9],
            [0.0; 3],
            [1.0; 3],
            [1.0, 0.0, 0.0],
        ];
        for c in colours {
            let [r, g, b] = to_linear(c);
            let shown = Color32::from(egui::Rgba::from_rgb(r, g, b));
            let page = rgb32(c);
            let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
            let same =
                near(shown.r(), page.r()) && near(shown.g(), page.g()) && near(shown.b(), page.b());
            assert!(same, "{c:?}: {shown:?}, {page:?}");
            assert!(same_color(from_linear(to_linear(c)), c), "{c:?}");
        }
    }

    /// BUG-38: a colour button opened and closed leaves its colour exactly as it was.
    #[test]
    fn a_colour_only_looked_at_stays_as_it_was() {
        let ctx = egui::Context::default();
        let was = [0.3, 0.6, 0.9];
        let mut c = was;
        // Draws the button with `events`; returns where it is.
        let frame = |events: Vec<egui::Event>, c: &mut [f32; 3]| {
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut at = Pos2::ZERO;
            let mut out = ctx.run_ui(raw, |ui| {
                at = color_button(ui, c, "Colour").rect.center();
            });
            // Nothing draws the frame.
            out.textures_delta.clear();
            at
        };
        let at = frame(vec![], &mut c);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(at)], &mut c);
        frame(vec![press(true)], &mut c);
        frame(vec![press(false)], &mut c);
        for _ in 0..3 {
            frame(vec![], &mut c);
        }
        assert!(egui::Popup::is_any_open(&ctx), "the picker didn't open");
        assert_eq!(c, was);
    }

    /// Queue the changes that keep what [`Editor::pending`] finds, as the tab does before a
    /// command, and stop typing them.
    fn keep_all(ed: &mut Editor) {
        for piece in Typed::ALL {
            if let Some(held) = ed.keep(piece) {
                ed.done(held);
            }
        }
    }

    /// BUG-41: new text, and a note or text box, whose change failed come back to go on
    /// typing; ended again unchanged, they are left out, and changed, tried again. Put back
    /// only while nothing changed the document since.
    #[test]
    fn typing_whose_change_failed_comes_back() {
        let look = page_text::Look {
            font: FontChoice::default(),
            size: 12.0,
            color: [0.0; 3],
            underline: false,
            strike: false,
        };
        for piece in [Typed::Text, Typed::Writing] {
            let mut ed = Editor::default();
            let typed = |ed: &mut Editor, text: &str| match piece {
                Typed::Text => {
                    let a = ed.adding.get_or_insert_with(|| {
                        PageText::new(egui::Id::NULL, 0, (100.0, 100.0), look, TextAlign::Left)
                    });
                    a.text.sync(text, None);
                }
                _ => {
                    let w = ed.writing.get_or_insert_with(|| {
                        Writing::new(0, true, [100.0, 100.0, 120.0, 120.0], 12.0)
                    });
                    w.text = text.into();
                }
            };
            let end = |ed: &mut Editor| match piece {
                Typed::Text => ed.finish_adding(),
                _ => ed.finish_writing(),
            };
            // Its change failed: back to go on with.
            typed(&mut ed, "Seal");
            end(&mut ed);
            assert_eq!(ed.actions.len(), 1, "{piece:?}");
            assert!(!ed.pending(), "{piece:?}: still open");
            ed.actions.clear();
            ed.settle_kept(&[(0, false)]);
            assert!(ed.pending() && !ed.left_out, "{piece:?}: not back");
            // Ended again as it is: left out, and said, not tried again.
            end(&mut ed);
            assert!(
                ed.actions.is_empty() && !ed.pending(),
                "{piece:?}: tried again"
            );
            assert!(std::mem::take(&mut ed.left_out), "{piece:?}: not said");
            // Changed after coming back: tried again.
            typed(&mut ed, "Seal");
            end(&mut ed);
            ed.actions.clear();
            ed.settle_kept(&[(0, false)]);
            typed(&mut ed, "Seals");
            end(&mut ed);
            assert_eq!(ed.actions.len(), 1, "{piece:?}: changed, not tried");
            assert!(!ed.left_out, "{piece:?}");
            // A change after it made meanwhile: its place may be another's, so it is left
            // out, not put back.
            ed.actions.clear();
            ed.settle_kept(&[(0, true)]);
            assert!(!ed.pending() && ed.left_out, "{piece:?}: put back");
            // Made: done with.
            ed.left_out = false;
            typed(&mut ed, "Walrus");
            end(&mut ed);
            ed.actions.clear();
            ed.settle_kept(&[]);
            assert!(!ed.pending() && !ed.left_out, "{piece:?}");
        }
    }

    /// PB-132: a paragraph whose change failed comes back as new text does (BUG-41): aligned
    /// anew, it is tried again as aligned; ended again as it was, or aligned away and back,
    /// it is left out.
    #[test]
    fn a_paragraph_whose_change_failed_is_tried_again_aligned_anew() {
        let mut pdf = limarepdf_core::Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        let prose = "The harbour was quiet that morning, and the fishing boats sat low in the \
            water while gulls argued over the nets drying along the wall. Nobody on the quay \
            was in a hurry; the tide would turn when it turned.";
        // 12-point Helvetica lines about 330 points wide, 15 points apart.
        let mut lines: Vec<String> = Vec::new();
        for word in prose.split(' ') {
            match lines.last_mut() {
                Some(l) if limarepdf_core::text_width(&format!("{l} {word}"), 12.0) <= 330.0 => {
                    l.push(' ');
                    l.push_str(word);
                }
                _ => lines.push(word.to_string()),
            }
        }
        let font = FontChoice::default();
        for (i, l) in lines.iter().enumerate() {
            let at = (72.0, 100.0 + 15.0 * i as f32);
            pdf.add_text(0, at, l, font, 12.0, [0.0; 3]).unwrap();
        }
        use TextAlign::{Centre, Left};
        // What is done to it once it is back, and whether it is then tried again.
        let cases: [(&str, &[TextAlign], bool); 3] = [
            ("as it was", &[], false),
            ("centred", &[Centre], true),
            ("centred and back", &[Centre, Left], false),
        ];
        for (case, aligns, tried) in cases {
            let mut ed = Editor::default();
            ed.objects(&pdf, 0);
            assert!(ed.start_paragraph(&pdf, 0, 0, Pick::Chars(0, 0)), "{case}");
            let pe = ed.para.as_mut().unwrap();
            assert_eq!(pe.align, Left, "{case}");
            let typed = format!("{} Seals.", pe.text.text());
            pe.text.sync(&typed, None);
            // Its change failed: back to go on with.
            ed.end_paragraph(true);
            assert_eq!(ed.actions.len(), 1, "{case}");
            ed.actions.clear();
            ed.settle_kept(&[(0, false)]);
            assert!(ed.editing_paragraph() && !ed.left_out, "{case}: not back");
            for &a in aligns {
                ed.align_text(&pdf, a);
            }
            ed.end_paragraph(true);
            let again = match ed.actions.as_slice() {
                [] => None,
                [Action::EditParagraph(.., (_, align, _))] => Some(*align),
                a => panic!("{case}: {} changes", a.len()),
            };
            assert_eq!(again, tried.then_some(Centre), "{case}");
            assert_eq!(ed.left_out, !tried, "{case}");
        }
    }

    /// S1-30, PB-132's sibling: new text whose change failed and came back is tried again
    /// once moved by its outline or aligned anew, added where it now is and as aligned;
    /// aligned away and back, it is left out.
    #[test]
    fn new_text_whose_change_failed_is_tried_again_moved_or_aligned() {
        let look = page_text::Look {
            font: FontChoice::default(),
            size: 12.0,
            color: [0.0; 3],
            underline: false,
            strike: false,
        };
        let pdf = limarepdf_core::Pdf::new();
        use TextAlign::{Centre, Left};
        type Case<'a> = (&'a str, Option<(f32, f32)>, &'a [TextAlign]);
        type Added = Option<((f32, f32), TextAlign)>;
        // What is done to it once it is back, and where and how it is then added, if it is.
        let cases: [(Case, Added); 4] = [
            (("as it was", None, &[]), None),
            (
                ("moved", Some((150.0, 200.0)), &[]),
                Some(((150.0, 200.0), Left)),
            ),
            (("centred", None, &[Centre]), Some(((100.0, 100.0), Centre))),
            (("centred and back", None, &[Centre, Left]), None),
        ];
        for ((case, to, aligns), want) in cases {
            let mut ed = Editor::default();
            let mut a = PageText::new(egui::Id::NULL, 0, (100.0, 100.0), look, Left);
            a.text.sync("Seal", None);
            ed.adding = Some(a);
            // Its change failed: back to go on with.
            ed.finish_adding();
            assert_eq!(ed.actions.len(), 1, "{case}");
            ed.actions.clear();
            ed.settle_kept(&[(0, false)]);
            assert!(ed.pending() && !ed.left_out, "{case}: not back");
            if let (Some(to), Some(a)) = (to, ed.adding.as_mut()) {
                a.at = to;
            }
            for &al in aligns {
                ed.align_text(&pdf, al);
            }
            ed.finish_adding();
            let again = match ed.actions.as_slice() {
                [] => None,
                [Action::AddText(0, at, _, align)] => Some((*at, *align)),
                a => panic!("{case}: {} changes", a.len()),
            };
            assert_eq!(again, want, "{case}");
            assert_eq!(ed.left_out, want.is_none(), "{case}");
        }
    }

    /// S1-30, checked with PB-132: a new text box whose change failed and came back is
    /// tried again once the Text box tool's style it is added with changes (aligned, or
    /// sized); aligned away and back, it is left out.
    #[test]
    fn a_new_text_box_whose_change_failed_is_tried_again_restyled() {
        let pdf = limarepdf_core::Pdf::new();
        use TextAlign::{Centre, Left};
        // What is done to it once it is back, and whether it is then tried again.
        let cases: [(&str, &[TextAlign], Option<f32>, bool); 4] = [
            ("as it was", &[], None, false),
            ("centred", &[Centre], None, true),
            ("sized", &[], Some(20.0), true),
            ("centred and back", &[Centre, Left], None, false),
        ];
        for (case, aligns, size, tried) in cases {
            let mut ed = Editor::default();
            let mut w = Writing::new(0, false, [100.0, 100.0, 300.0, 140.0], 12.0);
            w.text = "Seal".into();
            ed.writing = Some(w);
            // Its change failed: back to go on with.
            ed.finish_writing();
            assert_eq!(ed.actions.len(), 1, "{case}");
            ed.actions.clear();
            ed.settle_kept(&[(0, false)]);
            assert!(ed.pending() && !ed.left_out, "{case}: not back");
            for &al in aligns {
                ed.align_text(&pdf, al);
            }
            if let Some(s) = size {
                ed.box_style.size = s;
            }
            ed.finish_writing();
            let again = match ed.actions.as_slice() {
                [] => false,
                [Action::AddTextBox(0, ..)] => true,
                a => panic!("{case}: {} changes", a.len()),
            };
            assert_eq!(again, tried, "{case}");
            assert_eq!(ed.left_out, !tried, "{case}");
        }
    }

    #[test]
    fn comment_changes_and_replies_not_yet_kept_are_pending() {
        let mut pdf = limarepdf_core::Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        let id = pdf
            .add_note(0, (100.0, 100.0), [1.0, 1.0, 0.0], "Old text", "Tester")
            .unwrap();
        let mut ed = Editor::default();
        let a = ed.annots(&pdf, 0)[0].clone();
        ed.selection = Selection::Annot { page: 0, id };
        // Selected and shown in the inspector, unchanged: nothing to keep, even with its
        // colour stored back a hair off by the colour button.
        ed.annot_insp = Some((id, AnnotEdit::of(&a)));
        assert!(!ed.pending());
        if let Some((_, e)) = ed.annot_insp.as_mut() {
            e.color = e.color.map(|c| c.map(|v| v - 1e-6));
        }
        assert!(!ed.pending());
        // A changed comment, and a reply typed.
        if let Some((_, e)) = ed.annot_insp.as_mut() {
            e.contents = "Walrus comment".into();
        }
        assert!(ed.pending());
        ed.annot_insp = Some((id, AnnotEdit::of(&a)));
        let draft = |text: &str| Draft {
            page: Some(0),
            text: text.into(),
        };
        ed.drafts.insert(id, draft("Walrus reply"));
        assert!(ed.pending());
        if let Some((_, e)) = ed.annot_insp.as_mut() {
            e.contents = "Walrus comment".into();
        }
        keep_all(&mut ed);
        assert!(matches!(
            ed.actions.as_slice(),
            [Action::SetAnnot(0, i, e), Action::Reply(0, j, r)]
                if *i == id && e.contents == "Walrus comment" && *j == id && r == "Walrus reply"
        ));
        assert!(ed.draft(id).is_none());
        // A draft is its comment's, selected or not; one whose comment is gone (Undo took
        // it away) can't be added, so isn't pending.
        ed.actions.clear();
        ed.drafts.insert(id, draft("Walrus reply"));
        ed.selection = Selection::None;
        assert!(ed.pending());
        ed.place_drafts(&[None]);
        assert!(!ed.pending());
        assert_eq!(ed.draft(id), Some("Walrus reply"), "the draft went");
    }

    fn word(x: f32, y: f32, line: usize) -> PageWord {
        PageWord {
            text: "w".into(),
            bbox: [x, y, x + 20.0, y + 10.0],
            line,
            object: None,
            chars: (0, 1),
        }
    }

    #[test]
    fn lines_join_their_words() {
        let words = [
            word(0.0, 0.0, 0),
            word(30.0, 0.0, 0),
            word(0.0, 20.0, 1),
            word(30.0, 20.0, 1),
            word(60.0, 20.0, 1),
        ];
        // The gap between words (20..30) is inside the line's box.
        assert_eq!(
            Editor::line_boxes(&words),
            [[0.0, 0.0, 50.0, 10.0], [0.0, 20.0, 80.0, 30.0]]
        );
        assert_eq!(Editor::line_of(&words, 0), Some((0, 1)));
        assert_eq!(Editor::line_of(&words, 3), Some((2, 4)));
        assert_eq!(Editor::line_of(&words, 9), None);
        assert!(Editor::line_boxes(&[]).is_empty());
    }

    /// Lines of a paragraph are shaded meeting halfway across the space between them; a
    /// gap between paragraphs, and lines side by side, are left as they are.
    #[test]
    fn shaded_lines_of_a_paragraph_meet() {
        let words = [
            word(0.0, 0.0, 0),
            word(0.0, 12.0, 1),
            word(0.0, 40.0, 2),
            word(100.0, 0.0, 3),
        ];
        assert_eq!(
            Editor::shaded(&words),
            [
                [0.0, 0.0, 20.0, 11.0],
                [0.0, 11.0, 20.0, 22.0],
                [0.0, 40.0, 20.0, 50.0],
                [100.0, 0.0, 120.0, 10.0],
            ]
        );
    }

    #[test]
    fn sizes_show_exactly_and_typed_ones_stay_in_range() {
        assert_eq!(size_text(12.0), "12");
        assert_eq!(size_text(10.98), "10.98");
        assert_eq!(size_text(10.5), "10.5");
        // Not rounded, to a listed size or to two places.
        assert_eq!(size_text(11.333), "11.333");
        assert_eq!(size_text(10.126), "10.126");
        // Typed, as the size box reads it (`spin::Reading`).
        let number = |v: f64| size_text(v as f32);
        let reading = crate::spin::Reading {
            name: "Font size",
            suffix: " pt",
            range: (1.0, 400.0),
            whole: false,
            number: &number,
            unit: None,
        };
        let read = |text: &str| reading.take(text, Some(12.0)).0;
        assert_eq!(read(" 13.5 "), Some(13.5));
        assert_eq!(read("9pt"), Some(9.0));
        assert_eq!(read("9 pt"), Some(9.0));
        assert_eq!(read("9 PT"), Some(9.0));
        assert_eq!(read("10,5"), Some(10.5));
        assert_eq!(read("1000"), Some(400.0));
        assert_eq!(read("0"), Some(1.0));
        assert_eq!(read("big"), None);
        assert_eq!(read("NaN"), None);
    }

    /// Draws the size box for a frame with `events`, after putting the keyboard in it
    /// (`Some(true)`) or taking it away (`Some(false)`). Returns whether a size was chosen.
    fn size_frame(
        ctx: &egui::Context,
        size: &mut f32,
        focus: Option<bool>,
        events: Vec<egui::Event>,
    ) -> bool {
        size_run(ctx, size, focus, events).0
    }

    /// [`size_frame`], with what the frame gave screen readers.
    fn size_run(
        ctx: &egui::Context,
        size: &mut f32,
        focus: Option<bool>,
        events: Vec<egui::Event>,
    ) -> (bool, Option<egui::accesskit::TreeUpdate>) {
        let id = egui::Id::unique("size test");
        let field = ctx.data(|d| d.get_temp::<egui::Id>(id));
        match (focus, field) {
            (Some(true), Some(f)) => ctx.memory_mut(|m| m.request_focus(f)),
            (Some(false), Some(f)) => ctx.memory_mut(|m| m.surrender_focus(f)),
            _ => {}
        }
        let mut chosen = false;
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            ui.push_id(id, |ui| {
                ui.data_mut(|d| d.insert_temp(id, ui.scope_id().with("size-box")));
                chosen = size_ui(ui, size, 1.0..=400.0);
            });
        });
        out.textures_delta.clear();
        (chosen, out.platform_output.accesskit_update)
    }

    /// #456: a size typed with a decimal comma is read as with a point, and text that
    /// isn't a size, or a size out of range, is said in a note under the box, as the
    /// number boxes say it.
    #[test]
    fn the_size_box_takes_a_decimal_comma_and_says_what_it_cant_use() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let mut size = 12.0_f32;
        let all = key(egui::Key::A, egui::Modifiers::COMMAND);
        let enter = key(egui::Key::Enter, egui::Modifiers::NONE);
        let type_in = |size: &mut f32, text: &str| {
            size_frame(&ctx, size, None, vec![]);
            size_frame(&ctx, size, Some(true), vec![]);
            let typed = vec![all.clone(), egui::Event::Text(text.into())];
            size_frame(&ctx, size, None, typed);
            size_frame(&ctx, size, None, vec![enter.clone()]);
            let (_, tree) = size_run(&ctx, size, None, vec![]);
            let tree = tree.expect("the widgets");
            let live = |n: &egui::accesskit::Node| n.live() == Some(egui::accesskit::Live::Polite);
            let note = tree.nodes.iter().find(|(_, n)| live(n));
            note.and_then(|(_, n)| n.value().map(str::to_string))
        };
        assert_eq!(type_in(&mut size, "10,5"), None);
        assert_eq!(size, 10.5);
        assert_eq!(type_in(&mut size, "9.5 pt"), None);
        assert_eq!(size, 9.5);
        let note = type_in(&mut size, "abc");
        assert_eq!(size, 9.5);
        assert_eq!(
            note.as_deref(),
            Some("Font size takes a number from 1 to 400 pt, so it stays at 9.5 pt.")
        );
        let note = type_in(&mut size, "1000");
        assert_eq!(size, 400.0);
        assert_eq!(
            note.as_deref(),
            Some("Font size can be 1 to 400 pt, so 400 pt was used.")
        );
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn the_size_box_changes_nothing_until_a_size_is_typed() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut size = 10.126_f32;
        let none = egui::Modifiers::NONE;
        let mut chosen = false;
        // Into the box and out again, twice, and Enter in it, without typing.
        for _ in 0..2 {
            chosen |= size_frame(&ctx, &mut size, None, vec![]);
            chosen |= size_frame(&ctx, &mut size, Some(true), vec![]);
            chosen |= size_frame(&ctx, &mut size, None, vec![]);
            chosen |= size_frame(&ctx, &mut size, Some(false), vec![]);
            chosen |= size_frame(&ctx, &mut size, None, vec![]);
        }
        chosen |= size_frame(&ctx, &mut size, Some(true), vec![]);
        chosen |= size_frame(&ctx, &mut size, None, vec![key(egui::Key::Enter, none)]);
        assert_eq!(size, 10.126);
        assert!(!chosen);
        // Text that isn't a size leaves it as it was.
        size_frame(&ctx, &mut size, Some(true), vec![]);
        size_frame(&ctx, &mut size, None, vec![egui::Event::Text("x".into())]);
        let c = size_frame(&ctx, &mut size, None, vec![key(egui::Key::Enter, none)]);
        assert_eq!(size, 10.126);
        assert!(!c);
        // A size typed is chosen once.
        size_frame(&ctx, &mut size, Some(true), vec![]);
        let all = key(egui::Key::A, egui::Modifiers::COMMAND);
        size_frame(
            &ctx,
            &mut size,
            None,
            vec![all, egui::Event::Text("11.5".into())],
        );
        let c = size_frame(&ctx, &mut size, None, vec![key(egui::Key::Enter, none)]);
        assert_eq!(size, 11.5);
        assert!(c);
        assert!(!size_frame(&ctx, &mut size, None, vec![]));
    }

    #[test]
    fn an_unusual_size_is_kept_exactly() {
        let (_, mut ed) = page_with_objects();
        let o = &mut ed.objs.get_mut(&0).unwrap()[2];
        o.font_size = Some(10.126);
        o.spans[0].font_size = 10.126;
        ed.select_object(0, 2);
        ed.sync_insp();
        assert!(!ed.pending());
        // A change smaller than a hundredth is still a change.
        ed.insp.as_mut().unwrap().text.set_size((0, 22), 10.13);
        keep_all(&mut ed);
        assert!(matches!(
            ed.actions.as_slice(),
            [Action::EditText(0, 2, te, _, false)] if te.parts[0].size == 10.13
        ));
    }

    #[test]
    fn a_double_click_picks_the_word_under_it() {
        let s = "Walrus ate the fish";
        assert_eq!(word_around(s, 0), (0, 6));
        assert_eq!(word_around(s, 3), (0, 6));
        assert_eq!(word_around(s, 8), (7, 10));
        // At the end, and past it.
        assert_eq!(word_around(s, 19), (15, 19));
        assert_eq!(word_around(s, 99), (15, 19));
        // Between two spaces: no word.
        assert_eq!(word_around("a  b", 2), (2, 2));
        assert_eq!(word_around("", 0), (0, 0));
        assert_eq!(word_spans(" Walrus  ate "), [(1, 7), (9, 12)]);
        assert!(word_spans("  ").is_empty());
        // Words by Unicode's rule (UAX #29), as Ctrl+arrows in the box go: punctuation is
        // apart from the word it follows, an apostrophe within one keeps it whole, and each
        // Chinese ideograph is a word.
        assert_eq!(word_around("Walrus, ate", 3), (0, 6));
        assert_eq!(word_around("Walrus, ate", 6), (0, 6));
        assert_eq!(word_around("Walrus, ate", 6 + 1), (6, 7));
        assert_eq!(word_around("can't swim", 2), (0, 5));
        assert_eq!(word_around("海象吃鱼", 1), (1, 2));
        assert_eq!(word_spans("Walrus, ate"), [(0, 6), (6, 7), (8, 11)]);
        assert_eq!(word_spans("海象 fish"), [(0, 1), (1, 2), (3, 7)]);
    }

    /// A page with a background over the whole page, a small rectangle and a line of text.
    fn page_with_objects() -> (limarepdf_core::Pdf, Editor) {
        let mut pdf = limarepdf_core::Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        let st = PathStyle {
            fill: Some([0.9, 0.9, 0.9]),
            stroke: None,
            line_width: 1.0,
        };
        pdf.add_shape(0, Shape::Rect, [0.0, 0.0, 612.0, 792.0], &st)
            .unwrap();
        pdf.add_shape(0, Shape::Rect, [100.0, 100.0, 200.0, 150.0], &st)
            .unwrap();
        let text = "Walrus like cold water";
        pdf.add_text(
            0,
            (100.0, 300.0),
            text,
            FontChoice::default(),
            12.0,
            [0.0; 3],
        )
        .unwrap();
        let mut ed = Editor::default();
        assert_eq!(ed.objects(&pdf, 0).len(), 3);
        (pdf, ed)
    }

    /// BUG-25: the spaces after a label's last word don't reach over the next label: a
    /// click between them is on neither, and editing the first doesn't hide the second.
    #[test]
    fn spaces_after_a_line_are_not_part_of_it() {
        let mut pdf = limarepdf_core::Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        for (at, text) in [(100.0, "Anrede      "), (145.0, "Titel")] {
            let font = FontChoice::default();
            pdf.add_text(0, (at, 300.0), text, font, 12.0, [0.0; 3])
                .unwrap();
        }
        let mut ed = Editor::default();
        let objs = ed.objects(&pdf, 0).to_vec();
        let [label, next] = [0, 1].map(|i| objs[i].bbox);
        let y = (label[1] + label[3]) / 2.0;
        assert_eq!(ed.text_hit(0, Pos2::new(142.0, y), 0.5), None, "{label:?}");
        assert_eq!(ed.text_hit(0, Pos2::new(147.0, y), 0.5), Some(1));
        assert!(cover_box(&objs[0])[2] < next[0], "{label:?} hides {next:?}");
    }

    /// A picture drawn after a line of text hides it where it covers it: neither tool's
    /// click finds the text there. Not where the text is drawn after it, nor for a picture
    /// covering most of the page (a scan with its text under it).
    #[test]
    fn a_picture_in_front_of_text_is_what_is_clicked() {
        let png = limarepdf_core::render::encode(
            &limarepdf_core::render::Bitmap {
                width: 2,
                height: 2,
                rgba: [0, 128, 128, 255].repeat(4),
            },
            limarepdf_core::render::ImageFormat::Png,
            72.0,
        )
        .unwrap();
        let (mut pdf, ed) = page_with_objects();
        let text = ed.objs[&0][2].bbox;
        let y = (text[1] + text[3]) / 2.0;
        let (left, right) = (Pos2::new(text[0] + 2.0, y), Pos2::new(text[2] - 2.0, y));
        // Over the line's first half.
        let half = (text[0] + text[2]) / 2.0;
        pdf.add_image(0, [text[0] - 5.0, y - 30.0, half, y + 30.0], &png)
            .unwrap();
        let ed = drawn(&pdf);
        assert_eq!(ed.cover_over_text(0, left), Some(3));
        assert_eq!(ed.text_hit(0, left, 1.0), None);
        assert_eq!(ed.hit(0, left, 1.0), Some(3));
        assert_eq!(ed.read_hit(0, left, 1.0, 612.0 * 792.0), Some(3));
        // The half it doesn't cover.
        assert_eq!(ed.cover_over_text(0, right), None);
        assert_eq!(ed.text_hit(0, right, 1.0), Some(2));
        // Text drawn after the picture is in front of it.
        let font = FontChoice::default();
        (pdf.add_text(0, (100.0, 300.0), "Seals", font, 12.0, [0.0; 3])).unwrap();
        let ed = drawn(&pdf);
        assert_eq!(ed.cover_over_text(0, left), None);
        assert_eq!(ed.text_hit(0, left, 1.0), Some(4));
        // A picture over the whole page, after the text, doesn't hide it.
        let (mut pdf, _) = page_with_objects();
        pdf.add_image(0, [0.0, 0.0, 612.0, 792.0], &png).unwrap();
        let ed = drawn(&pdf);
        assert_eq!(ed.cover_over_text(0, right), None);
        assert_eq!(ed.text_hit(0, right, 1.0), Some(2));
    }

    /// The editor of page 0 of `pdf`, its objects read and its area known, as once drawn.
    fn drawn(pdf: &limarepdf_core::Pdf) -> Editor {
        let mut ed = Editor::default();
        ed.objects(pdf, 0);
        ed.page_areas.insert(0, 612.0 * 792.0);
        ed
    }

    /// What a picture or a filled shape drawn after it covers is hidden there: the click
    /// takes the smallest of what isn't, the cover itself or what is drawn after it. Put
    /// in front again, it is what is clicked again (#237).
    #[test]
    fn what_is_drawn_over_an_object_hides_it_from_the_click() {
        let png = limarepdf_core::render::encode(
            &limarepdf_core::render::Bitmap {
                width: 2,
                height: 2,
                rgba: [0, 128, 128, 255].repeat(4),
            },
            limarepdf_core::render::ImageFormat::Png,
            72.0,
        )
        .unwrap();
        let area = 612.0 * 792.0;
        let (mut pdf, _) = page_with_objects();
        // A picture over the small rectangle, larger than it.
        let at = Pos2::new(150.0, 120.0);
        pdf.add_image(0, [90.0, 90.0, 210.0, 160.0], &png).unwrap();
        let ed = drawn(&pdf);
        assert_eq!(ed.hit(0, at, 1.0), Some(3));
        assert_eq!(ed.read_hit(0, at, 1.0, area), Some(3));
        // A smaller shape drawn after it is in front of it.
        let st = PathStyle {
            fill: Some([0.2, 0.2, 0.2]),
            stroke: None,
            line_width: 1.0,
        };
        (pdf.add_shape(0, Shape::Rect, [140.0, 110.0, 160.0, 130.0], &st)).unwrap();
        assert_eq!(drawn(&pdf).hit(0, at, 1.0), Some(4));
        // The rectangle put in front of them all: it hides them.
        let now = pdf.restack(0, &[1], limarepdf_core::Order::Front).unwrap();
        assert_eq!(now, Some(vec![4]));
        let ed = drawn(&pdf);
        assert_eq!(ed.hit(0, at, 1.0), Some(4));
        assert_eq!(ed.read_hit(0, at, 1.0, area), Some(4));
        // Where it isn't, the picture is clicked.
        assert_eq!(ed.hit(0, Pos2::new(95.0, 95.0), 1.0), Some(2));
    }

    /// Text under a filled shape drawn after it is hidden, as under a picture; not under an
    /// outline, nor under a see-through fill, such as a highlight flattened into the page.
    #[test]
    fn only_what_hides_text_takes_its_click() {
        use lopdf::dictionary;
        let page = |over: &str| {
            let mut pdf = limarepdf_core::Pdf::new();
            pdf.insert_blank(0, 612.0, 792.0).unwrap();
            let font = pdf.doc.add_object(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            });
            let content = format!("BT /F1 12 Tf 72 700 Td (Walrus like cold water) Tj ET\n{over}");
            let s = (pdf.doc).add_object(lopdf::Stream::new(
                lopdf::Dictionary::new(),
                content.into_bytes(),
            ));
            let id = pdf.page_ids()[0];
            let d = pdf.doc.get_dictionary_mut(id).unwrap();
            d.set("Contents", s);
            d.set(
                "Resources",
                dictionary! {
                    "Font" => dictionary! { "F1" => font },
                    "ExtGState" => dictionary! {
                        "Highlight" => dictionary! { "ca" => 0.4, "BM" => "Multiply" },
                    },
                },
            );
            drawn(&pdf)
        };
        let outline = page("0 0 1 RG 2 w 60 690 200 30 re S\n");
        let line = outline.objs[&0][0].bbox;
        let on = Pos2::new((line[0] + line[2]) / 2.0, (line[1] + line[3]) / 2.0);
        assert_eq!(outline.text_hit(0, on, 1.0), Some(0));
        let highlight = page("q /Highlight gs 1 1 0 rg 60 690 200 30 re f Q\n");
        assert!(highlight.objs[&0][1].see_through);
        assert_eq!(highlight.cover_over_text(0, on), None);
        assert_eq!(highlight.text_hit(0, on, 1.0), Some(0));
        assert_eq!(highlight.hit(0, on, 1.0), Some(0));
        let opaque = page("1 1 0 rg 60 690 200 30 re f\n");
        assert_eq!(opaque.cover_over_text(0, on), Some(1));
        assert_eq!(opaque.text_hit(0, on, 1.0), None);
        assert_eq!(opaque.hit(0, on, 1.0), Some(1));
    }

    #[test]
    fn reading_selects_pictures_and_shapes_but_not_backgrounds_or_text() {
        let (pdf, mut ed) = page_with_objects();
        let area = 612.0 * 792.0;
        let text = ed.objs[&0][2].bbox;
        let in_text = Pos2::new((text[0] + text[2]) / 2.0, (text[1] + text[3]) / 2.0);
        // The small rectangle, over the background.
        assert_eq!(ed.read_hit(0, Pos2::new(150.0, 120.0), 1.0, area), Some(1));
        // Only the background is there: the arrow takes it, reading doesn't.
        assert_eq!(ed.read_hit(0, Pos2::new(500.0, 700.0), 1.0, area), None);
        assert_eq!(ed.hit(0, Pos2::new(500.0, 700.0), 1.0), Some(0));
        // Page text isn't selected by a click, but a double-click edits it.
        assert_eq!(ed.read_hit(0, in_text, 1.0, area), None);
        assert_eq!(ed.text_hit(0, in_text, 1.0), Some(2));
        // The word double-clicked is found by the page's words: "cold".
        let words = ed.words(&pdf, 0).to_vec();
        let cold = words.iter().find(|w| w.text == "cold").unwrap().bbox;
        let at = Pos2::new(cold[2] - 1.0, (cold[1] + cold[3]) / 2.0);
        assert_eq!(ed.word_pick(0, 2, at, &words), Pick::Chars(12, 16));
        // Without the words: around where the click falls on the line, placed where the
        // page draws its characters when the edit starts (BUG-45), a click between them.
        assert_eq!(ed.word_pick(0, 2, at, &[]), Pick::At(at, true));
        let line = &ed.objs[&0][2];
        assert_eq!(on_line(line, Pick::At(at, true)), Pick::Chars(12, 16));
        let (x, y) = line.baseline.unwrap();
        let between = Pos2::new(x + line.stops[14], y - 3.0);
        assert_eq!(on_line(line, Pick::At(between, false)), Pick::Chars(14, 14));
    }

    #[test]
    fn reading_moves_all_but_page_text_unless_just_added() {
        let (_, mut ed) = page_with_objects();
        ed.select_object(0, 1);
        assert!(ed.object_moves());
        ed.select_object(0, 2);
        assert!(!ed.object_moves() && ed.has_object());
        ed.selection.set_loose(true);
        assert!(ed.object_moves());
        ed.selection.set_loose(false);
        ed.set_tool_keep_sel(Tool::Select);
        assert!(ed.object_moves());
    }

    /// The editor's inspector drawn once settled, as its widgets.
    fn inspector_tree(ed: &mut Editor) -> egui::accesskit::TreeUpdate {
        drawn_tree(ed, |ed, ui| ed.inspector(ui))
    }

    /// The band's Font group for `ed`'s selection, drawn alone.
    fn band_tree(ed: &mut Editor) -> egui::accesskit::TreeUpdate {
        drawn_tree(ed, |ed, ui| ed.font_band(ui, false))
    }

    /// What `draw` draws of `ed`, alone in a window, settled.
    fn drawn_tree(
        ed: &mut Editor,
        draw: impl Fn(&mut Editor, &mut egui::Ui),
    ) -> egui::accesskit::TreeUpdate {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        theme::install(&ctx);
        let mut tree = None;
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| draw(ed, ui));
            });
            out.textures_delta.clear();
            tree = out.platform_output.accesskit_update;
        }
        tree.expect("the widgets")
    }

    /// ENH-06: several objects selected show, in the inspector, how many and what they are,
    /// and the look of the lines of text and of the shapes among them, mixed or blank where
    /// they differ; a change to the shapes there is one change for every shape, each keeping
    /// what wasn't changed.
    #[test]
    fn several_objects_show_their_mixed_look() {
        let mut pdf = limarepdf_core::Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        let style = |fill, stroke: Option<[f32; 3]>, line_width| PathStyle {
            fill: Some(fill),
            stroke,
            line_width,
        };
        let (red, blue) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let shapes = [
            (
                [100.0, 100.0, 200.0, 150.0],
                style(red, Some([0.0; 3]), 1.0),
            ),
            ([300.0, 100.0, 400.0, 150.0], style(blue, None, 1.0)),
            (
                [100.0, 200.0, 200.0, 250.0],
                style(blue, Some([0.0; 3]), 3.0),
            ),
        ];
        for (b, st) in shapes {
            pdf.add_shape(0, Shape::Rect, b, &st).unwrap();
        }
        let font = FontChoice::default();
        for (text, y, size) in [("Walrus", 300.0, 12.0), ("Seal", 350.0, 20.0)] {
            pdf.add_text(0, (100.0, y), text, font, size, [0.0; 3])
                .unwrap();
        }
        let mut ed = Editor::default();
        ed.set_tool(Tool::Select);
        ed.objects(&pdf, 0);
        ed.select_objects(0, 0..5);
        ed.sync_chosen(&pdf);
        assert_eq!(ed.heading(), "5 objects");
        let tree = inspector_tree(&mut ed);
        let named = |name: &str| {
            let found = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
            found.map(|(_, n)| n.clone())
        };
        let said = |text: &str| tree.nodes.iter().any(|(_, n)| n.value() == Some(text));
        assert!(said("2 lines of text, 3 shapes"));
        assert!(named("Fill colour (mixed)").is_some(), "red and blue");
        assert!(named("Outline colour").is_some(), "one outline colour");
        let outline = named("Outline").expect("the Outline box");
        assert_eq!(outline.toggled(), Some(egui::accesskit::Toggled::Mixed));
        let fill = named("Fill").expect("the Fill box");
        assert_eq!(fill.toggled(), Some(egui::accesskit::Toggled::True));
        let width = named("Outline width").expect("the width");
        assert_eq!(
            width.value().unwrap_or_default().trim(),
            "",
            "blank: 1 pt and 3 pt"
        );
        // Their text's size is mixed, and blank in Edit's Font group.
        assert!(said("Mixed"), "12 and 20");
        let band = band_tree(&mut ed);
        let size = (band.nodes.iter()).find(|(_, n)| n.label() == Some("Font size"));
        let size = size.and_then(|(_, n)| n.value()).expect("the lines' size");
        assert_eq!(size, "", "blank: 12 and 20");

        // Every shape's width at once: one change, each keeping its own fill.
        ed.group.as_mut().unwrap().set(|l| l.width = 2.0);
        assert!(ed.pending());
        keep_all(&mut ed);
        let [Action::PathStyle(0, styles)] = ed.actions.as_slice() else {
            panic!("{} changes", ed.actions.len());
        };
        let fills: Vec<_> = (styles.iter())
            .map(|(id, s)| (*id, s.fill, s.stroke.is_some(), s.line_width))
            .collect();
        let want = [
            (0, Some(red), true, 2.0),
            (1, Some(blue), false, 2.0),
            (2, Some(blue), true, 2.0),
        ];
        assert_eq!(fills, want);
        assert!(!ed.pending());
    }

    /// ENH-06: the text of several lines selected, copied, is in reading order (top to
    /// bottom, left to right along a row), whatever order they were selected in; and the
    /// invisible lines among several selected are counted as not restyled.
    #[test]
    fn several_lines_copy_in_reading_order_and_say_what_is_left() {
        let mut pdf = limarepdf_core::Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        let font = FontChoice::default();
        for (text, at) in [
            ("right", (300.0, 100.0)),
            ("second", (100.0, 140.0)),
            ("left", (100.0, 101.0)),
        ] {
            pdf.add_text(0, at, text, font, 12.0, [0.0; 3]).unwrap();
        }
        let mut ed = Editor::default();
        ed.set_tool(Tool::Select);
        ed.objects(&pdf, 0);
        ed.select_objects(0, [1, 0, 2]);
        assert_eq!(ed.selected_line_text(), ["left", "right", "second"]);
        // Invisible text among them: not restyled, and said.
        ed.objs.get_mut(&0).unwrap()[1].hidden = true;
        ed.chosen = None;
        ed.sync_chosen(&pdf);
        assert_eq!(
            ed.switch_style(&egui::Context::default(), &pdf, Switch::Bold),
            None,
            "the visible lines can change"
        );
        let [Action::Restyle(changes, left)] = ed.actions.as_slice() else {
            panic!("{} changes", ed.actions.len());
        };
        assert_eq!(changes.len(), 1);
        let ids: Vec<usize> = changes[0].1.iter().map(|(id, ..)| *id).collect();
        assert_eq!(ids, [0, 2]);
        assert_eq!(
            left.said().as_deref(),
            Some("Not changed: 1 line of invisible recognised text")
        );
    }

    #[test]
    fn inspector_changes_are_kept_on_clicking_away() {
        let (_, mut ed) = page_with_objects();
        ed.select_object(0, 2);
        ed.sync_insp();
        assert!(!ed.pending());
        // A colour stored back a hair off by the colour button isn't a change.
        ed.insp
            .as_mut()
            .unwrap()
            .text
            .set_color((0, 22), [1e-6, 0.0, 0.0]);
        assert!(!ed.pending());
        // Typed words: kept as one edit of the line when another object is selected.
        ed.selection = Selection::None;
        ed.sync_insp();
        ed.select_object(0, 2);
        ed.sync_insp();
        ed.insp.as_mut().unwrap().text.sync("Walruses", None);
        assert!(ed.pending());
        ed.select_object(0, 1);
        ed.sync_insp();
        assert!(matches!(
            ed.actions.as_slice(),
            [Action::EditText(0, 2, te, _, true)]
                if te.text == "Walruses" && te.parts[0].font == PartFont::Span(0)
        ));
        // A shape's new outline, kept when nothing is selected any more.
        ed.actions.clear();
        ed.insp.as_mut().unwrap().stroke_on = true;
        ed.selection = Selection::None;
        ed.sync_insp();
        assert!(matches!(
            ed.actions.as_slice(),
            [Action::PathStyle(0, styles)] if matches!(styles[..], [(1, st)] if st.stroke.is_some())
        ));
        assert!(ed.insp.is_none() && !ed.pending());
        // A size picked for the line: a change of size only.
        ed.actions.clear();
        ed.select_object(0, 2);
        ed.sync_insp();
        ed.insp.as_mut().unwrap().text.set_size((0, 22), 18.0);
        keep_all(&mut ed);
        assert!(matches!(
            ed.actions.as_slice(),
            [Action::EditText(0, 2, te, _, false)]
                if te.text == "Walrus like cold water"
                    && te.parts.len() == 1
                    && te.parts[0].size == 18.0
                    && te.parts[0].color == [0.0; 3]
        ));
    }

    #[test]
    fn escape_keeps_what_was_typed_on_the_page() {
        let (_, mut ed) = page_with_objects();
        ed.start_line_edit(0, 2, Pick::Chars(0, 6));
        assert!(ed.typing_on_page());
        ed.insp.as_mut().unwrap().text.sync("Seal", None);
        ed.escape();
        assert!(!ed.typing_on_page() && !ed.pending());
        assert!(matches!(
            ed.actions.as_slice(),
            [Action::EditText(0, 2, te, _, true)] if te.text == "Seal"
        ));
        // With the read tool, the line isn't left selected.
        assert_eq!(ed.sel(), None);
        // With the arrow it stays selected; Esc again clears it.
        ed.set_tool(Tool::Select);
        ed.start_line_edit(0, 2, Pick::Chars(0, 6));
        ed.escape();
        assert_eq!(ed.sel(), Some((0, 2)));
        ed.escape();
        assert_eq!(ed.sel(), None);
        // Nothing typed: Esc only closes the editor.
        ed.actions.clear();
        ed.start_line_edit(0, 2, Pick::Chars(0, 6));
        ed.escape();
        assert!(!ed.typing_on_page() && ed.actions.is_empty());
    }

    /// A line set in an installed family (by LimarePDF or another app) shows as that family,
    /// once the installed fonts are read; a standard font stays one.
    #[test]
    fn a_line_in_an_installed_family_shows_as_that_family() {
        let serif = crate::font_list::test_family("Source Serif 4");
        limarepdf_core::typefaces();
        let f = font_of("QWERTY+SourceSerif4-Regular");
        assert_eq!((f.family, f.bold, f.italic), (serif, false, false));
        assert_eq!(font_of("Times-Bold"), FontChoice::from_name("Times-Bold"));
        assert_eq!(font_of("Arial,Bold"), FontChoice::from_name("Arial,Bold"));
    }

    /// The inspector names the words typed that go to another font, as typed, as the line's
    /// font has no code for a character in them; or says that the font can't take new text
    /// at all, and why on hover (batch 31, Q5).
    #[test]
    fn the_inspector_says_what_the_line_s_font_can_t_write() {
        use lopdf::{dictionary, Dictionary, Object, Stream};
        let (pdf, ed) = page_with_objects();
        let o = ed.objs[&0][2].clone();
        let fonts = pdf.line_fonts(0, 2).unwrap();
        let mut text = Styled::of(&o, FontChoice::from_name);
        assert_eq!(font_note(&o, &fonts, &text, (0, 0)), None);
        // Whole words, not their letters each once ("ö ß" read as a word spaced out).
        text.sync("Walrus like größe Maße", None);
        let (said, why) = font_note(&o, &fonts, &text, (0, 0)).unwrap();
        let want = "Not in this PDF's font: größe Maße. Those words use Helvetica.";
        assert_eq!(said, want);
        assert_eq!(why, "Helvetica");
        text.sync("Walrus größe like Maße", None);
        let (said, _) = font_note(&o, &fonts, &text, (0, 0)).unwrap();
        let want = "Not in this PDF's font: größe Maße. Those words use Helvetica.";
        assert_eq!(said, want);

        // A subset the PDF doesn't hold can't take any.
        let mut pdf = limarepdf_core::Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        let font = pdf.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "ABCDEF+Garamond-Italic",
            "Encoding" => "WinAnsiEncoding",
        });
        let content = b"BT /F1 20 Tf 72 700 Td (Walrus) Tj ET".to_vec();
        let s = pdf.doc.add_object(Stream::new(Dictionary::new(), content));
        let page = pdf.page_ids()[0];
        let d = pdf.doc.get_dictionary_mut(page).unwrap();
        d.set("Contents", Object::Reference(s));
        d.set(
            "Resources",
            dictionary! { "Font" => dictionary! { "F1" => font } },
        );
        let o = pdf.page_objects(0).unwrap().remove(0);
        let fonts = pdf.line_fonts(0, o.id).unwrap();
        let text = Styled::of(&o, FontChoice::from_name);
        let used = FontChoice::from_name("ABCDEF+Garamond-Italic").family_name();
        let (said, why) = font_note(&o, &fonts, &text, (0, 0)).unwrap();
        let want = format!("This PDF's font can't take new text. Edits use {used}.");
        assert_eq!(said, want);
        assert_eq!(why, "Garamond-Italic: Not embedded");
        // Typed letters it lacks say which first.
        let mut typed = text.clone();
        typed.sync("Walrus ö", None);
        let (said, _) = font_note(&o, &fonts, &typed, (0, 0)).unwrap();
        assert!(said.starts_with("Not in this PDF's font: ö."), "{said}");
    }

    /// A line's fonts are read with all the page's lines the first time one of them is
    /// selected, and kept until the document changes: selecting another line of the page
    /// doesn't read the page again (on a page with heavy content, or fonts of two-byte
    /// codes, that took a tenth to a third of a second each time).
    #[test]
    fn a_page_s_line_fonts_are_read_once_until_the_document_changes() {
        let mut pdf = limarepdf_core::Pdf::new();
        pdf.insert_blank(0, 612.0, 792.0).unwrap();
        for (y, text) in [(300.0, "Walrus like it cold"), (200.0, "Otters too")] {
            pdf.add_text(0, (100.0, y), text, FontChoice::default(), 12.0, [0.0; 3])
                .unwrap();
        }
        let mut ed = Editor::default();
        assert_eq!(ed.objects(&pdf, 0).len(), 2);
        let fonts_of = |ed: &mut Editor, pdf: &limarepdf_core::Pdf, id: usize| {
            ed.select_object(0, id);
            ed.sync_insp();
            ed.read_line_fonts(pdf, 0);
            ed.insp.as_ref().unwrap().fonts.clone().unwrap()
        };
        let takes = |f: &[LineFont]| f.len() == 1 && f[0].takes_new_text();
        let first = fonts_of(&mut ed, &pdf, 0);
        assert!(takes(&first), "{first:?}");
        // The page's fonts taken away behind the editor's back: the next line's fonts are
        // those read with the first, not read from the page again.
        let page = pdf.doc.get_dictionary_mut(pdf.page_ids()[0]).unwrap();
        page.remove(b"Resources");
        assert!(pdf.line_fonts(0, 1).unwrap()[0].refused() == Some(FontRefusal::Unreadable));
        let second = fonts_of(&mut ed, &pdf, 1);
        assert!(takes(&second), "{second:?}");
        // A change to the document forgets them.
        ed.invalidate();
        assert!(ed.line_fonts.is_empty());
    }

    /// The editor draws a line in the font core will write it in.
    #[test]
    fn a_line_is_edited_in_the_font_it_will_be_written_in() {
        let (pdf, mut ed) = page_with_objects();
        let o = ed.objs[&0][2].clone();
        // Shown as Arial Bold, in the line's own font (an unembedded one, whose plain ASCII
        // is written as it is).
        let mut kept = o.clone();
        kept.font_name = Some("Arial,Bold".into());
        kept.spans[0].font_name = "Arial,Bold".into();
        ed.objs.get_mut(&0).unwrap()[2] = kept.clone();
        ed.select_object(0, 2);
        ed.sync_insp();
        let fonts = pdf.line_fonts(0, 2).unwrap();
        ed.insp.as_mut().unwrap().fonts = Some(fonts.clone());
        let font = |ed: &Editor, o: &PageObject| {
            let insp = ed.insp.as_ref().unwrap();
            let fonts = insp.fonts.as_deref().unwrap_or(&[]);
            match drawn_pieces(o, fonts, &insp.text)[0].1 {
                Wanted::Kept(name, _) => format!("Kept({name:?})"),
                Wanted::Standard(f) => format!("Standard({f:?})"),
            }
        };
        // Its own font, when core can keep it: its own text, or plain ASCII.
        assert_eq!(font(&ed, &kept), "Kept(\"Arial,Bold\")");
        fn text(ed: &mut Editor) -> &mut Styled {
            &mut ed.insp.as_mut().unwrap().text
        }
        text(&mut ed).sync("Walrus 42", None);
        assert_eq!(font(&ed, &kept), "Kept(\"Arial,Bold\")");
        // A size or colour changed: still its own, as each part has its size and colour.
        text(&mut ed).set_size((0, 9), 20.0);
        assert_eq!(font(&ed, &kept), "Kept(\"Arial,Bold\")");
        // A word with a character the font can't take, a font that can't be kept, or
        // another font chosen: the standard font nearest it, or the one chosen.
        let arial_bold = format!("Standard({:?})", FontChoice::from_name("Arial,Bold"));
        text(&mut ed).sync("Café", None);
        assert_eq!(font(&ed, &kept), arial_bold);
        text(&mut ed).sync("Walrus", None);
        ed.insp.as_mut().unwrap().fonts = Some(Vec::new());
        assert_eq!(font(&ed, &kept), arial_bold);
        ed.insp.as_mut().unwrap().fonts = Some(fonts);
        text(&mut ed).italic((0, 6));
        text(&mut ed).set_family((0, 6), Family::Courier);
        let courier = FontChoice {
            family: Family::Courier,
            bold: true,
            italic: true,
        };
        assert_eq!(font(&ed, &kept), format!("Standard({courier:?})"));
        // Lines a quarter turn or two from upright are edited on their line too; tilted ones
        // in a plain box; recognised (invisible) ones on their line, over the print they
        // were read from. Nothing hides those last two.
        assert!(drawn_in_place(&o) && on_its_line(&o));
        let down = PageObject {
            upright: false,
            quarter_turns: Some(1),
            ..o.clone()
        };
        assert!(drawn_in_place(&down) && on_its_line(&down));
        let recognised = PageObject {
            hidden: true,
            ..o.clone()
        };
        assert!(on_its_line(&recognised));
        let tilted = PageObject {
            upright: false,
            quarter_turns: None,
            ..o.clone()
        };
        assert!(!on_its_line(&tilted));
        for plain in [tilted, recognised] {
            assert!(!drawn_in_place(&plain));
        }
        ed.start_line_edit(0, 2, Pick::Chars(0, 0));
        let (page, b) = ed.cover_wanted().expect("a box to hide");
        assert_eq!(page, 0);
        // The box with room for accents and descenders.
        let ob = o.bbox;
        assert!(
            b[0] < ob[0] && b[1] < ob[1] && b[2] > ob[2] && b[3] > ob[3],
            "{b:?}"
        );
        // A line reading down the page has its letters' tops to the right: the room for
        // accents is there, for descenders to the left, across the line's thickness.
        let line = &mut ed.objs.get_mut(&0).unwrap()[2];
        (line.upright, line.quarter_turns) = (false, Some(1));
        let (_, b) = ed.cover_wanted().expect("a box to hide");
        let t = ob[2] - ob[0];
        let pads = [ob[0] - b[0], ob[1] - b[1], b[2] - ob[2], b[3] - ob[3]];
        let want = [0.06, 0.05, 0.12, 0.05].map(|f| f * t);
        let near = pads.iter().zip(want).all(|(p, w)| (p - w).abs() < 0.01);
        assert!(near, "{pads:?}, not {want:?}");
        ed.objs.get_mut(&0).unwrap()[2].quarter_turns = None;
        assert_eq!(ed.cover_wanted(), None);
    }

    /// The text colour button reads as one, as in word processors: a letter A over a bar of
    /// the text's colour, the colours side by side where the text mixes them, in both
    /// themes (a black swatch alone was lost on the dark theme).
    #[test]
    fn the_text_colour_button_is_a_letter_over_its_colour() {
        let red = [1.0, 0.0, 0.0];
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            for colors in [vec![[0.0; 3]], vec![[0.0; 3], red]] {
                let ctx = egui::Context::default();
                crate::theme::install(&ctx);
                ctx.set_theme(theme);
                let mut button = Rect::NOTHING;
                let mut panel = Color32::TRANSPARENT;
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    panel = ui.visuals().panel_fill;
                    button = ui.scope(|ui| text_color_button(ui, &colors)).response.rect;
                });
                out.textures_delta.clear();
                // How far apart two colours are in lightness, 0 to 1.
                let light = |c: Color32| (c.r() as f32 + c.g() as f32 + c.b() as f32) / 765.0;
                let stands_out = |c: Color32| (light(c) - light(panel)).abs() > 0.3;
                let inside = |r: Rect| button.expand(1.0).contains_rect(r);
                let letter = out.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == "A" => Some(t),
                    _ => None,
                });
                let letter = letter.unwrap_or_else(|| panic!("{theme:?}: no A"));
                assert!(inside(letter.visual_bounding_rect()), "{theme:?}");
                let ink = letter.fallback_color;
                assert!(stands_out(ink), "{theme:?}: the A {ink:?} on {panel:?}");
                // A bar of each colour under the A, side by side.
                let bars: Vec<Rect> = colors
                    .iter()
                    .map(|&c| {
                        let bar = out.shapes.iter().find_map(|s| match &s.shape {
                            egui::Shape::Rect(r) if r.fill == rgb32(c) && inside(r.rect) => {
                                Some(r.rect)
                            }
                            _ => None,
                        });
                        bar.unwrap_or_else(|| panic!("{theme:?}: no bar of {c:?}"))
                    })
                    .collect();
                for bar in &bars {
                    assert!(
                        bar.height() <= 5.0,
                        "{theme:?}: a swatch, not a bar: {bar:?}"
                    );
                    assert!(bar.top() >= letter.visual_bounding_rect().center().y);
                }
                if let [a, b] = bars[..] {
                    assert!(a.right() <= b.left() + 0.5, "not side by side: {a:?} {b:?}");
                }
                // Outlined, so a black bar shows on the dark theme.
                let all = bars.iter().fold(Rect::NOTHING, |u, b| u.union(*b));
                let outlined = out.shapes.iter().any(|s| match &s.shape {
                    egui::Shape::Rect(r) => {
                        r.rect.expand(0.5).contains_rect(all)
                            && r.rect.height() < all.height() + 4.0
                            && r.stroke.width > 0.0
                            && stands_out(r.stroke.color)
                    }
                    _ => false,
                });
                assert!(outlined, "{theme:?}: the bar has no outline");
            }
        }
    }

    /// ENH-04: the font list names the PDF's fonts of the characters a style change would
    /// change: those selected, or the one before a caret.
    #[test]
    fn the_font_list_names_the_pdf_fonts_of_the_selected_characters() {
        use limarepdf_core::TextSpan;
        let (_, ed) = page_with_objects();
        let mut o = ed.objs[&0][2].clone();
        let first = o.spans[0].clone();
        o.spans = vec![
            TextSpan {
                chars: (0, 7),
                font_name: "ABCDEF+C059-Roman".into(),
                ..first.clone()
            },
            TextSpan {
                chars: (7, 10),
                font_name: "Helvetica".into(),
                ..first.clone()
            },
            TextSpan {
                chars: (10, 15),
                font_name: "ABCDEF+C059-Roman".into(),
                ..first
            },
        ];
        let c059 = "ABCDEF+C059-Roman";
        let both = [c059, "Helvetica"];
        assert_eq!(pdf_fonts(&o, (0, 15)), both);
        assert_eq!(pdf_fonts(&o, (8, 2)), both, "selected backwards");
        assert_eq!(pdf_fonts(&o, (7, 10)), ["Helvetica"]);
        // At a caret, the character before it; at the start, the first.
        assert_eq!(pdf_fonts(&o, (7, 7)), [c059]);
        assert_eq!(pdf_fonts(&o, (8, 8)), ["Helvetica"]);
        assert_eq!(pdf_fonts(&o, (0, 0)), [c059]);
    }

    #[test]
    fn a_press_in_a_margin_finds_the_nearest_word() {
        let words = [word(100.0, 100.0, 0), word(100.0, 200.0, 1)];
        // Left of the second line, and below everything.
        assert_eq!(
            Editor::nearest_word(&words, Pos2::new(10.0, 205.0)),
            Some(1)
        );
        assert_eq!(
            Editor::nearest_word(&words, Pos2::new(110.0, 900.0)),
            Some(1)
        );
        assert_eq!(Editor::nearest_word(&[], Pos2::ZERO), None);
    }
}
