//! What the user has selected in a document. There is one selection at a time: pages in
//! the thumbnails, objects on one page (one or several with the arrow), a run of words,
//! possibly across pages (read tool), one annotation or several on one page (#246), a link,
//! or form fields on one page. Selecting one kind replaces another, except that clearing
//! objects, words or annotations leaves a page selection alone.

use limarepdf_core::{LinkId, ObjectKind, PageObject};
use std::collections::BTreeSet;
use std::ops::RangeInclusive;

/// A word: its page and its index in that page's words.
pub type WordAt = (usize, usize);

/// Where Shift with an arrow, Home or End moves the moving end of words selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    /// The word before, in reading order.
    Left,
    /// The word after.
    Right,
    /// The line above, the word nearest across.
    Up,
    /// The line below.
    Down,
    /// The first word of its line.
    LineStart,
    /// The last word of its line.
    LineEnd,
}

/// What kind of object is selected, for deciding what can be done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjKind {
    Text,
    /// Invisible text, such as an OCR layer.
    HiddenText,
    Image,
    Path,
    /// A form XObject: a reusable group of content.
    Form,
}

impl ObjKind {
    pub fn of(o: &PageObject) -> Self {
        match o.kind {
            ObjectKind::Text if o.hidden => ObjKind::HiddenText,
            ObjectKind::Text => ObjKind::Text,
            ObjectKind::Image => ObjKind::Image,
            ObjectKind::Path => ObjKind::Path,
            ObjectKind::Form => ObjKind::Form,
        }
    }
}

/// A selected object: its index in its page's object list, and what it is, so that it can
/// be found again when a change to the page moves it in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Selected {
    pub id: usize,
    pub kind: ObjKind,
    /// Where it is, or where a change just made is to have put it (page points).
    pub bbox: [f32; 4],
    /// A line's text.
    pub text: Option<String>,
}

impl Selected {
    pub fn of(id: usize, o: &PageObject) -> Self {
        Selected {
            id,
            kind: ObjKind::of(o),
            bbox: o.bbox,
            text: o.text.clone(),
        }
    }

    /// Whether `o` can be this object: of its kind, with its text, and where it is (its box
    /// meets this one's).
    fn fits(&self, o: &PageObject) -> bool {
        // Boxes of lines and thin shapes can be flat.
        const TOL: f32 = 1.0;
        let (a, b) = (self.bbox, o.bbox);
        ObjKind::of(o) == self.kind
            && o.text == self.text
            && a[0] <= b[2] + TOL
            && b[0] <= a[2] + TOL
            && a[1] <= b[3] + TOL
            && b[1] <= a[3] + TOL
    }

    /// How much of `o`'s box and this one's overlap, in square points.
    fn overlap(&self, o: &PageObject) -> f32 {
        let (a, b) = (self.bbox, o.bbox);
        let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
        let h = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
        w * h
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Selection {
    #[default]
    None,
    /// Pages chosen in the thumbnails; never empty.
    Pages(BTreeSet<usize>),
    /// Objects on one page, in the order they were selected; never empty. `loose`: page
    /// text among them moves and resizes with the read tool, as text just added does
    /// (Move or resize text).
    Objects {
        page: usize,
        held: Vec<Selected>,
        loose: bool,
    },
    /// Words in reading order from `anchor`, where the selection started, to `end`, which
    /// moves; `end` may come before `anchor`.
    Words { anchor: WordAt, end: WordAt },
    /// One annotation (a comment or markup), by its page and object id: the one the
    /// inspector, its handles and Reply change.
    Annot { page: usize, id: (u32, u16) },
    /// Two annotations or more on one page (#246), by their object ids, in the order they
    /// were selected: they move and delete together and share their colour, opacity, status
    /// and tick. Never fewer than two ([`Selection::annots_from`]), nor mixed with objects or
    /// fields.
    Annots { page: usize, ids: Vec<(u32, u16)> },
    /// One link (ENH-17), by its page and id.
    Link { page: usize, id: LinkId },
    /// Form fields' widgets on one page (#231, #402), by their object ids, in the order they
    /// were selected; never empty. Selected to move, resize, line up, delete, lock or
    /// rename them, as a form is made. The last is framed with handles: it alone resizes by
    /// them, and its size is the one Same width, Same height and Same size give the others.
    Fields { page: usize, ids: Vec<(u32, u16)> },
}

impl Selection {
    /// Pages from a set: `None` when the set is empty.
    pub fn pages_from(set: BTreeSet<usize>) -> Self {
        if set.is_empty() {
            Selection::None
        } else {
            Selection::Pages(set)
        }
    }

    pub fn pages(&self) -> Option<&BTreeSet<usize>> {
        match self {
            Selection::Pages(s) => Some(s),
            _ => None,
        }
    }

    /// Objects `held` on `page`; `None` when there are none.
    pub fn objects_from(page: usize, held: Vec<Selected>) -> Self {
        if held.is_empty() {
            Selection::None
        } else {
            Selection::Objects {
                page,
                held,
                loose: false,
            }
        }
    }

    /// The selected object's page and index, when one object is selected.
    pub fn object(&self) -> Option<(usize, usize)> {
        match self {
            Selection::Objects { page, held, .. } if held.len() == 1 => Some((*page, held[0].id)),
            _ => None,
        }
    }

    /// The selected objects' page and the objects, one or more.
    pub fn objects(&self) -> Option<(usize, &[Selected])> {
        match self {
            Selection::Objects { page, held, .. } => Some((*page, held)),
            _ => None,
        }
    }

    /// The selected objects' page and their indices.
    pub fn object_ids(&self) -> Option<(usize, Vec<usize>)> {
        let (page, held) = self.objects()?;
        Some((page, held.iter().map(|h| h.id).collect()))
    }

    /// Whether object `id` on `page` is selected.
    pub fn holds(&self, page: usize, id: usize) -> bool {
        self.objects()
            .is_some_and(|(p, held)| p == page && held.iter().any(|h| h.id == id))
    }

    /// Whether the selected objects' page text moves with the read tool.
    pub fn loose(&self) -> bool {
        matches!(self, Selection::Objects { loose: true, .. })
    }

    /// Let the selected objects' page text move with the read tool (or not).
    pub fn set_loose(&mut self, on: bool) {
        if let Selection::Objects { loose, .. } = self {
            *loose = on;
        }
    }

    /// Let go of the selected objects `gone` names, the others staying as they are.
    pub fn let_go(&mut self, gone: impl Fn(&Selected) -> bool) {
        if let Selection::Objects { held, .. } = self {
            held.retain(|h| !gone(h));
            if held.is_empty() {
                *self = Selection::None;
            }
        }
    }

    /// Before a change to `page`: `f` says, of each selected object there, where it will be
    /// or what it will read, so it can be found again ([`Selection::refind`]).
    pub fn expect(&mut self, page: usize, mut f: impl FnMut(&mut Selected)) {
        if let Selection::Objects { page: on, held, .. } = self {
            if *on == page {
                held.iter_mut().for_each(&mut f);
            }
        }
    }

    /// After `page` changed, its objects now `objs`: find each selected object again, at its
    /// index when the object there fits it ([`Selected::fits`]), else the one that fits it and
    /// overlaps it most (a rewritten line goes to the end of the page's content), else let
    /// it go, rather than hold another object in its place.
    pub fn refind(&mut self, page: usize, objs: &[PageObject]) {
        let Selection::Objects { page: on, held, .. } = self else {
            return;
        };
        if *on != page {
            return;
        }
        // Those still in their places first, so none is taken by one that moved.
        let mut found: Vec<Option<usize>> = (held.iter())
            .map(|h| objs.get(h.id).filter(|o| h.fits(o)).map(|_| h.id))
            .collect();
        let mut taken: BTreeSet<usize> = found.iter().flatten().copied().collect();
        for (h, f) in held.iter().zip(&mut found) {
            if f.is_some() {
                continue;
            }
            *f = (objs.iter().enumerate())
                .filter(|(i, o)| !taken.contains(i) && h.fits(o))
                .max_by(|(_, a), (_, b)| h.overlap(a).total_cmp(&h.overlap(b)))
                .map(|(i, _)| i);
            taken.extend(*f);
        }
        let mut now = found.into_iter();
        held.retain_mut(|h| match now.next().flatten() {
            Some(i) => {
                *h = Selected::of(i, &objs[i]);
                true
            }
            None => false,
        });
        if held.is_empty() {
            *self = Selection::None;
        }
    }

    /// One word.
    pub fn word(at: WordAt) -> Self {
        Selection::Words {
            anchor: at,
            end: at,
        }
    }

    /// The selected words' first and last word, in reading order.
    pub fn words(&self) -> Option<(WordAt, WordAt)> {
        match *self {
            Selection::Words { anchor, end } => Some((anchor.min(end), anchor.max(end))),
            _ => None,
        }
    }

    /// The selected word indices on `page`, which has `n` words.
    pub fn words_on(&self, page: usize, n: usize) -> Option<RangeInclusive<usize>> {
        let (a, b) = self.words()?;
        if page < a.0 || page > b.0 || n == 0 {
            return None;
        }
        let from = if page == a.0 { a.1 } else { 0 };
        let to = if page == b.0 { b.1.min(n - 1) } else { n - 1 };
        (from <= to).then_some(from..=to)
    }

    /// The selected annotation's page and id, when one annotation is selected.
    pub fn annot(&self) -> Option<(usize, (u32, u16))> {
        match *self {
            Selection::Annot { page, id } => Some((page, id)),
            _ => None,
        }
    }

    /// Annotations `ids` on `page`, in their order: nothing when there are none, and
    /// [`Selection::Annot`] for one.
    pub fn annots_from(page: usize, ids: Vec<(u32, u16)>) -> Self {
        match ids[..] {
            [] => Selection::None,
            [id] => Selection::Annot { page, id },
            _ => Selection::Annots { page, ids },
        }
    }

    /// The selected annotations' page and ids, one or more, in the order selected.
    pub fn annots(&self) -> Option<(usize, &[(u32, u16)])> {
        match self {
            Selection::Annot { page, id } => Some((*page, std::slice::from_ref(id))),
            Selection::Annots { page, ids } => Some((*page, ids)),
            _ => None,
        }
    }

    /// Whether annotation `id` on `page` is selected, alone or with others.
    pub fn holds_annot(&self, page: usize, id: (u32, u16)) -> bool {
        self.annots()
            .is_some_and(|(p, ids)| p == page && ids.contains(&id))
    }

    /// Shift+click on annotation `id` on `page` (#246): taken out of those selected there,
    /// or added to them; anything else selected, another page's annotations too, gives way
    /// to it.
    pub fn toggle_annot(&mut self, page: usize, id: (u32, u16)) {
        let mut ids = self.annots_on(page);
        toggled(&mut ids, id);
        *self = Selection::annots_from(page, ids);
    }

    /// Annotations `new` on `page` added to those selected there, in their order, any
    /// already selected staying where they are; anything else selected gives way to them.
    /// Nothing changes when `new` is empty.
    pub fn add_annots(&mut self, page: usize, new: &[(u32, u16)]) {
        if new.is_empty() {
            return;
        }
        let mut ids = self.annots_on(page);
        joined(&mut ids, new);
        *self = Selection::annots_from(page, ids);
    }

    /// Let go of the selected annotations `gone` names, the others staying as they are.
    pub fn let_go_annots(&mut self, gone: impl Fn((u32, u16)) -> bool) {
        if let Some((page, ids)) = self.annots() {
            let left = ids.iter().copied().filter(|&id| !gone(id)).collect();
            *self = Selection::annots_from(page, left);
        }
    }

    /// The annotations selected on `page`: none when anything else is selected.
    fn annots_on(&self, page: usize) -> Vec<(u32, u16)> {
        let on = self.annots().filter(|(p, _)| *p == page);
        on.map_or_else(Vec::new, |(_, ids)| ids.to_vec())
    }

    /// The selected link's page and id.
    pub fn link(&self) -> Option<(usize, LinkId)> {
        match *self {
            Selection::Link { page, id } => Some((page, id)),
            _ => None,
        }
    }

    /// Clear a link selection; anything else stays.
    pub fn clear_link(&mut self) {
        if matches!(self, Selection::Link { .. }) {
            *self = Selection::None;
        }
    }

    /// Form field `id` on `page` selected alone.
    pub fn one_field(page: usize, id: (u32, u16)) -> Self {
        Selection::Fields {
            page,
            ids: vec![id],
        }
    }

    /// The selected form field's page and widget, when one field is selected.
    pub fn field(&self) -> Option<(usize, (u32, u16))> {
        match self {
            Selection::Fields { page, ids } if ids.len() == 1 => Some((*page, ids[0])),
            _ => None,
        }
    }

    /// The selected form fields' page and widgets, one or more, in the order selected.
    pub fn fields(&self) -> Option<(usize, &[(u32, u16)])> {
        match self {
            Selection::Fields { page, ids } => Some((*page, ids)),
            _ => None,
        }
    }

    /// The selected form field framed with handles: the last selected.
    pub fn lead_field(&self) -> Option<(usize, (u32, u16))> {
        let (page, ids) = self.fields()?;
        Some((page, *ids.last()?))
    }

    /// Whether form field `id` on `page` is selected.
    pub fn holds_field(&self, page: usize, id: (u32, u16)) -> bool {
        self.fields()
            .is_some_and(|(p, ids)| p == page && ids.contains(&id))
    }

    /// Shift+click on form field `id` on `page`: taken out of the fields selected there, or
    /// added to them and framed with handles; anything else selected gives way to it.
    pub fn toggle_field(&mut self, page: usize, id: (u32, u16)) {
        match self {
            Selection::Fields { page: on, ids } if *on == page => {
                toggled(ids, id);
                if ids.is_empty() {
                    *self = Selection::None;
                }
            }
            _ => *self = Selection::one_field(page, id),
        }
    }

    /// Form fields `new` on `page` added to those selected there, in their order, the last
    /// framed with handles; any already selected stay where they are. Anything else
    /// selected gives way to them. Nothing changes when `new` is empty.
    pub fn add_fields(&mut self, page: usize, new: &[(u32, u16)]) {
        if new.is_empty() {
            return;
        }
        match self {
            Selection::Fields { page: on, ids } if *on == page => joined(ids, new),
            _ => {
                let mut ids = Vec::new();
                joined(&mut ids, new);
                *self = Selection::Fields { page, ids };
            }
        }
    }

    /// Frame form field `id` with handles, if it is selected.
    pub fn lead_to(&mut self, id: (u32, u16)) {
        if let Selection::Fields { ids, .. } = self {
            if let Some(at) = ids.iter().position(|&i| i == id) {
                let id = ids.remove(at);
                ids.push(id);
            }
        }
    }

    /// Let go of the selected form fields `gone` names, the others staying as they are.
    pub fn let_go_fields(&mut self, gone: impl Fn((u32, u16)) -> bool) {
        if let Selection::Fields { ids, .. } = self {
            ids.retain(|&id| !gone(id));
            if ids.is_empty() {
                *self = Selection::None;
            }
        }
    }

    /// Clear a form field selection; anything else stays.
    pub fn clear_field(&mut self) {
        if matches!(self, Selection::Fields { .. }) {
            *self = Selection::None;
        }
    }

    /// Clear an annotation selection, of one or several; anything else stays.
    pub fn clear_annot(&mut self) {
        if matches!(self, Selection::Annot { .. } | Selection::Annots { .. }) {
            *self = Selection::None;
        }
    }

    /// Clear an object selection, of one object or several; anything else stays.
    pub fn clear_object(&mut self) {
        if matches!(self, Selection::Objects { .. }) {
            *self = Selection::None;
        }
    }

    /// Clear a word selection; anything else stays.
    pub fn clear_words(&mut self) {
        if matches!(self, Selection::Words { .. }) {
            *self = Selection::None;
        }
    }

    /// After the page count changes: keep only pages below `n`, and drop an object or
    /// word selection on a page that no longer exists.
    pub fn retain_pages(&mut self, n: usize) {
        match self {
            Selection::Pages(s) => {
                s.retain(|&p| p < n);
                if s.is_empty() {
                    *self = Selection::None;
                }
            }
            Selection::Objects { page, .. }
            | Selection::Annot { page, .. }
            | Selection::Annots { page, .. }
            | Selection::Link { page, .. }
            | Selection::Fields { page, .. }
                if *page >= n =>
            {
                *self = Selection::None
            }
            Selection::Words { anchor, end } if anchor.0.max(end.0) >= n => {
                *self = Selection::None;
            }
            _ => {}
        }
    }
}

/// Shift+click's rule, for form fields and annotations alike: `id` taken out of `ids` if
/// it is there, else added after them.
fn toggled(ids: &mut Vec<(u32, u16)>, id: (u32, u16)) {
    match ids.iter().position(|&i| i == id) {
        Some(at) => {
            ids.remove(at);
        }
        None => ids.push(id),
    }
}

/// `new` added after `ids` in their order, those already there staying where they are.
fn joined(ids: &mut Vec<(u32, u16)>, new: &[(u32, u16)]) {
    for &id in new {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(v: &[usize]) -> Selection {
        Selection::pages_from(v.iter().copied().collect())
    }

    #[test]
    fn clearing_objects_or_words_keeps_pages() {
        let mut s = pages(&[1, 2]);
        s.clear_object();
        s.clear_words();
        assert_eq!(s, pages(&[1, 2]));
        let mut s = Selection::Words {
            anchor: (0, 3),
            end: (0, 1),
        };
        s.clear_object();
        assert!(s.words().is_some(), "clear_object must not drop words");
        s.clear_words();
        assert_eq!(s, Selection::None);
    }

    #[test]
    fn empty_page_set_is_no_selection() {
        assert_eq!(pages(&[]), Selection::None);
        let mut s = pages(&[4, 5]);
        s.retain_pages(4);
        assert_eq!(s, Selection::None);
        let mut s = pages(&[1, 5]);
        s.retain_pages(4);
        assert_eq!(s, pages(&[1]));
    }

    /// An object of `kind` at `bbox`, reading `text` if it is a line.
    fn obj(kind: ObjectKind, bbox: [f32; 4], text: Option<&str>) -> PageObject {
        PageObject {
            id: 0,
            kind,
            bbox,
            frame: bbox,
            turn: 0.0,
            uncropped: None,
            text: text.map(String::from),
            font_name: None,
            font_size: None,
            fill: None,
            stroke: None,
            line_width: None,
            has_fill: false,
            has_stroke: false,
            inline: false,
            see_through: false,
            font_reusable: false,
            hidden: false,
            uncertain: Vec::new(),
            baseline: None,
            dir: None,
            stops: Vec::new(),
            upright: true,
            quarter_turns: Some(0),
            vertical: false,
            spans: Vec::new(),
            decorations: Vec::new(),
            decorates: None,
        }
    }

    fn line(y: f32, text: &str) -> PageObject {
        obj(ObjectKind::Text, [20.0, y, 120.0, y + 12.0], Some(text))
    }

    fn holding(objs: &[PageObject], ids: &[usize]) -> Selection {
        let held = ids.iter().map(|&i| Selected::of(i, &objs[i])).collect();
        Selection::objects_from(0, held)
    }

    #[test]
    fn selection_on_a_removed_page_is_dropped() {
        let path = obj(ObjectKind::Path, [0.0, 0.0, 10.0, 10.0], None);
        let mut s = Selection::objects_from(3, vec![Selected::of(0, &path)]);
        s.retain_pages(3);
        assert_eq!(s, Selection::None);
        let mut s = Selection::objects_from(2, vec![Selected::of(0, &path)]);
        s.retain_pages(3);
        assert_eq!(s.object(), Some((2, 0)));
        let mut s = Selection::Annot {
            page: 3,
            id: (7, 0),
        };
        s.retain_pages(3);
        assert_eq!(s, Selection::None);
        let mut s = Selection::Words {
            anchor: (1, 0),
            end: (3, 2),
        };
        s.retain_pages(3);
        assert_eq!(s, Selection::None);
    }

    /// Fields are selected on one page, in the order selected, the last framed with
    /// handles; Shift+click takes one out or adds it; anything else gives way to them.
    #[test]
    fn fields_are_added_taken_out_and_framed() {
        let (a, b, c) = ((5, 0), (7, 0), (9, 0));
        let mut s = Selection::one_field(2, a);
        assert_eq!(s.field(), Some((2, a)));
        s.toggle_field(2, b);
        s.toggle_field(2, c);
        assert_eq!(s.fields(), Some((2, &[a, b, c][..])));
        assert_eq!((s.field(), s.lead_field()), (None, Some((2, c))));
        assert!(s.holds_field(2, b) && !s.holds_field(1, b));
        s.lead_to(a);
        assert_eq!(s.fields(), Some((2, &[b, c, a][..])));
        s.toggle_field(2, c);
        assert_eq!(s.fields(), Some((2, &[b, a][..])));
        // On another page, a field starts afresh; so does one after objects.
        s.toggle_field(3, c);
        assert_eq!(s, Selection::one_field(3, c));
        let path = obj(ObjectKind::Path, [0.0, 0.0, 10.0, 10.0], None);
        let mut s = Selection::objects_from(3, vec![Selected::of(0, &path)]);
        s.add_fields(3, &[a, b]);
        assert_eq!(s.fields(), Some((3, &[a, b][..])));
        s.add_fields(3, &[b, c]);
        assert_eq!(s.fields(), Some((3, &[a, b, c][..])), "b twice");
        s.add_fields(3, &[]);
        s.let_go_fields(|id| id != b);
        assert_eq!(s, Selection::one_field(3, b));
        s.toggle_field(3, b);
        assert_eq!(s, Selection::None);
        let mut s = Selection::one_field(4, a);
        s.retain_pages(4);
        assert_eq!(s, Selection::None, "its page gone");
    }

    /// Annotations are selected on one page, in the order selected (#246); Shift+click takes
    /// one out or adds it; one alone is the one annotation, two or more several; anything
    /// else gives way to them, and they to anything else.
    #[test]
    fn annotations_are_added_taken_out_and_never_mixed() {
        let (a, b, c) = ((5, 0), (7, 0), (9, 0));
        let one = |page, id| Selection::Annot { page, id };
        let mut s = one(2, a);
        assert_eq!(s.annots(), Some((2, &[a][..])));
        s.toggle_annot(2, b);
        s.toggle_annot(2, c);
        assert_eq!(s.annots(), Some((2, &[a, b, c][..])));
        assert_eq!(s.annot(), None, "one annotation, when several are selected");
        assert!(s.holds_annot(2, b) && !s.holds_annot(1, b));
        s.toggle_annot(2, b);
        assert_eq!(s.annots(), Some((2, &[a, c][..])));
        s.toggle_annot(2, a);
        assert_eq!(s, one(2, c), "down to one");
        // On another page, an annotation starts afresh; so does one after objects or fields.
        s.toggle_annot(3, a);
        assert_eq!(s, one(3, a));
        let path = obj(ObjectKind::Path, [0.0, 0.0, 10.0, 10.0], None);
        let mut s = Selection::objects_from(3, vec![Selected::of(0, &path)]);
        s.toggle_annot(3, a);
        assert_eq!(s, one(3, a));
        let mut s = Selection::one_field(3, a);
        s.add_annots(3, &[a, b]);
        assert_eq!(s.annots(), Some((3, &[a, b][..])));
        assert_eq!(s.fields(), None, "a field and an annotation together");
        s.add_annots(3, &[b, c]);
        assert_eq!(s.annots(), Some((3, &[a, b, c][..])), "b twice");
        s.add_annots(3, &[]);
        s.let_go_annots(|id| id != b);
        assert_eq!(s, one(3, b));
        s.toggle_annot(3, b);
        assert_eq!(s, Selection::None);
        assert_eq!(Selection::annots_from(1, vec![]), Selection::None);
        // Clearing objects or fields leaves them; clearing annotations takes them.
        let mut s = Selection::annots_from(3, vec![a, b]);
        s.clear_object();
        s.clear_field();
        assert_eq!(s.annots(), Some((3, &[a, b][..])));
        s.clear_annot();
        assert_eq!(s, Selection::None);
        let mut s = Selection::annots_from(4, vec![a, b]);
        s.retain_pages(4);
        assert_eq!(s, Selection::None, "their page gone");
    }

    #[test]
    fn words_across_pages() {
        // Dragged backwards from page 3, word 2, to page 1, word 5.
        let s = Selection::Words {
            anchor: (3, 2),
            end: (1, 5),
        };
        assert_eq!(s.words(), Some(((1, 5), (3, 2))));
        assert_eq!(s.words_on(0, 10), None);
        assert_eq!(s.words_on(1, 10), Some(5..=9));
        assert_eq!(s.words_on(2, 4), Some(0..=3));
        assert_eq!(s.words_on(2, 0), None);
        assert_eq!(s.words_on(3, 10), Some(0..=2));
        assert_eq!(s.words_on(4, 10), None);
        // A start past the page's last word selects nothing there.
        assert_eq!(s.words_on(1, 5), None);
        let one = Selection::word((2, 7));
        assert_eq!(one.words_on(2, 8), Some(7..=7));
        assert_eq!(one.words_on(2, 3), None);
    }

    #[test]
    fn one_object_or_several() {
        let objs = [line(10.0, "A"), line(30.0, "B"), line(50.0, "C")];
        assert_eq!(Selection::objects_from(0, Vec::new()), Selection::None);
        let one = holding(&objs, &[1]);
        assert_eq!(one.object(), Some((0, 1)));
        let two = holding(&objs, &[2, 0]);
        assert_eq!(two.object(), None, "not one object");
        assert_eq!(two.object_ids(), Some((0, vec![2, 0])));
        assert!(two.holds(0, 0) && two.holds(0, 2) && !two.holds(0, 1) && !two.holds(1, 0));
        let mut s = two.clone();
        s.clear_words();
        s.clear_annot();
        assert_eq!(s, two);
        s.clear_object();
        assert_eq!(s, Selection::None);
    }

    #[test]
    fn objects_are_found_again_after_a_change() {
        let objs = [
            obj(ObjectKind::Path, [0.0, 0.0, 10.0, 10.0], None),
            line(30.0, "One"),
            line(50.0, "Two"),
            line(70.0, "Three"),
        ];
        // Unchanged: all where they were.
        let mut s = holding(&objs, &[1, 3]);
        s.refind(0, &objs);
        assert_eq!(s, holding(&objs, &[1, 3]));
        // Another page changed: nothing to do.
        s.refind(1, &[]);
        assert_eq!(s, holding(&objs, &[1, 3]));

        // "One" and "Three" restyled: rewritten, they go to the end of the content, a little
        // larger, and "Two" and the shape move up the list.
        let after = [
            objs[0].clone(),
            objs[2].clone(),
            obj(ObjectKind::Text, [20.0, 28.0, 130.0, 44.0], Some("One")),
            obj(ObjectKind::Text, [20.0, 68.0, 130.0, 84.0], Some("Three")),
        ];
        s.refind(0, &after);
        assert_eq!(s.object_ids(), Some((0, vec![2, 3])), "{s:?}");
        // What they are now is what is held, for the next change.
        assert_eq!(s.objects().unwrap().1[0].bbox, [20.0, 28.0, 130.0, 44.0]);

        // A move: where each is to be is said first; at its index, it fits.
        let mut s = holding(&objs, &[0, 2]);
        s.expect(0, |h| {
            h.bbox = [h.bbox[0] + 150.0, h.bbox[1], h.bbox[2] + 150.0, h.bbox[3]]
        });
        let mut moved = objs.clone();
        moved[0].bbox = [150.0, 0.0, 160.0, 10.0];
        moved[2].bbox = [170.0, 50.0, 270.0, 62.0];
        s.refind(0, &moved);
        assert_eq!(s.object_ids(), Some((0, vec![0, 2])));
        // Not said: the object at its index no longer fits there, and nothing else does.
        let mut s = holding(&objs, &[0, 2]);
        s.refind(0, &moved);
        assert_eq!(s, Selection::None, "never another object in its place");
    }

    #[test]
    fn an_object_gone_is_let_go_not_swapped_for_another() {
        let objs = [line(30.0, "One"), line(50.0, "Two"), line(70.0, "Two")];
        // The first "Two" gone: the other at its index reads the same but is elsewhere.
        let mut s = holding(&objs, &[1]);
        s.refind(0, &[objs[0].clone(), objs[2].clone()]);
        assert_eq!(s, Selection::None);
        // Of two held, the one that is gone goes, the other stays, at its new index.
        let mut s = holding(&objs, &[0, 1]);
        s.set_loose(true);
        s.refind(0, &[objs[1].clone(), objs[2].clone()]);
        assert_eq!(s.object_ids(), Some((0, vec![0])));
        assert!(s.loose(), "the selection stays as it was otherwise");
        // Two lines alike that changed places in the list: each is found where it is on the
        // page, not by its old index.
        let mut s = holding(&objs, &[1, 2]);
        let swapped = [objs[0].clone(), objs[2].clone(), objs[1].clone()];
        s.refind(0, &swapped);
        let held = s.objects().unwrap().1;
        assert_eq!(
            held.iter().map(|h| (h.id, h.bbox[1])).collect::<Vec<_>>(),
            [(2, 50.0), (1, 70.0)]
        );
    }
}
