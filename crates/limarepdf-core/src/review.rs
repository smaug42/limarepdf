//! Review status and ticks on comments (#244), as Acrobat keeps them: a state reply is a
//! hidden note answering a comment (`/IRT`) with a `/State` in a `/StateModel`, Review (None,
//! Accepted, Rejected, Cancelled, Completed) or Marked (Marked, Unmarked). Each change is one
//! more state reply, so the earlier ones stay as the comment's history.
//!
//! State replies aren't replies people wrote: the listings leave them out and give what they
//! say to the comment they answer ([`Pdf::fold_states`]). The newest review state, by its
//! date, then by the file's order, is the comment's status. A tick is its maker's own, as
//! Acrobat's check marks are: the names whose newest Marked-model state says Marked. They go
//! with their comment as any reply does (removing, redacting and flattening it).

use crate::annot_write::set_text;
use crate::annots::MAX_DATE;
use crate::doc::decode_text;
use crate::sig_verify::parse_pdf_date;
use crate::{Annot, Pdf, Result};
use lopdf::{dictionary, Dictionary, Object, ObjectId};
use std::collections::{HashMap, HashSet};

/// Most bytes of a `/State` or `/StateModel` string read: the longest LimarePDF knows takes 9.
const MAX_WORD: usize = 32;

/// A state reply's flags (`/F`), as Acrobat writes them: hidden, printed, and not zoomed or
/// turned with the page.
const STATE_FLAGS: i64 = 2 | 4 | 8 | 16;

/// A comment's review status, as Acrobat's Set Status sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReviewState {
    /// A status taken off: shown as none.
    None,
    Accepted,
    Rejected,
    Cancelled,
    Completed,
}

impl ReviewState {
    /// Every status, in the order Acrobat's Set Status menu lists them.
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::Accepted,
        Self::Cancelled,
        Self::Completed,
        Self::Rejected,
    ];

    /// Its name, as the file writes it and as people read it: "None", "Accepted".
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Accepted => "Accepted",
            Self::Rejected => "Rejected",
            Self::Cancelled => "Cancelled",
            Self::Completed => "Completed",
        }
    }

    /// The status a file names `s`.
    fn of(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == s)
    }
}

/// One review status set on a comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: ReviewState,
    /// Who set it (the state reply's `/T`).
    pub by: String,
    /// When, as `YYYY-MM-DD HH:MM` ([`crate::Annot::modified`]), or empty when unknown.
    pub date: String,
}

/// What a state reply says.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Review(ReviewState),
    /// Marked (ticked) or Unmarked.
    Ticked(bool),
}

impl Mark {
    /// The mark state `state` makes in model `model`; with no model, the one the state
    /// belongs to. `None` for those LimarePDF doesn't know.
    fn of(model: Option<&str>, state: &str) -> Option<Self> {
        let review = ReviewState::of(state).map(Self::Review);
        let ticked = match state {
            "Marked" => Some(Self::Ticked(true)),
            "Unmarked" => Some(Self::Ticked(false)),
            _ => None,
        };
        match model {
            Some("Review") => review,
            Some("Marked") => ticked,
            Some(_) => None,
            None => review.or(ticked),
        }
    }

    /// Its `/StateModel` and `/State`.
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Review(s) => ("Review", s.name()),
            Self::Ticked(true) => ("Marked", "Marked"),
            Self::Ticked(false) => ("Marked", "Unmarked"),
        }
    }
}

/// Whether annotation `d` is a state reply: one answering another (`/IRT`) with a `/State`.
pub(crate) fn is_state_reply(d: &Dictionary) -> bool {
    d.has(b"IRT") && d.has(b"State")
}

/// A state reply as read: when (by its date, then its place in the list), what it says, who
/// set it and when, as shown.
type Said = ((Option<i64>, usize), Mark, String, String);

impl Annot {
    /// Its status as shown: the newest set, [`ReviewState::None`] when none was.
    pub fn review_state(&self) -> ReviewState {
        self.status.first().map_or(ReviewState::None, |s| s.state)
    }

    /// Whether its status is already `state` as `author` would set it, so that
    /// [`Pdf::set_status`] writes nothing: the newest set is `state`, by `author`, or `state`
    /// is [`ReviewState::None`] and none was ever set.
    pub fn has_status(&self, state: ReviewState, author: &str) -> bool {
        match self.status.first() {
            Some(s) => s.state == state && s.by == author,
            None => state == ReviewState::None,
        }
    }

    /// Whether `name` has ticked it.
    pub fn is_ticked_by(&self, name: &str) -> bool {
        self.ticked_by.iter().any(|t| t == name)
    }
}

impl Pdf {
    /// Whether annotation `id` is a state reply ([`is_state_reply`]).
    pub(crate) fn is_state(&self, id: ObjectId) -> bool {
        self.doc.get_dictionary(id).is_ok_and(is_state_reply)
    }

    /// `list` without its state replies, each comment given what those answering it say:
    /// its status, newest first, and who has ticked it.
    pub(crate) fn fold_states(&self, list: Vec<Annot>) -> Vec<Annot> {
        let mut said: HashMap<ObjectId, Vec<Said>> = HashMap::new();
        let mut kept = Vec::with_capacity(list.len());
        for (i, a) in list.into_iter().enumerate() {
            let d = (a.reply_to.and_then(|_| self.doc.get_dictionary(a.id).ok()))
                .filter(|d| is_state_reply(d));
            let Some(d) = d else {
                kept.push(a);
                continue;
            };
            if let (Some(to), Some(mark)) = (a.reply_to, self.mark(d)) {
                let when = (self.when(d), i);
                said.entry(to)
                    .or_default()
                    .push((when, mark, a.author, a.modified));
            }
        }
        if said.is_empty() {
            return kept;
        }
        for a in &mut kept {
            let Some(mut marks) = said.remove(&a.id) else {
                continue;
            };
            marks.sort_by_key(|m| std::cmp::Reverse(m.0));
            let mut seen = HashSet::new();
            for (_, mark, by, date) in marks {
                match mark {
                    Mark::Review(state) => a.status.push(crate::Status { state, by, date }),
                    Mark::Ticked(on) => {
                        if seen.insert(by.clone()) && on {
                            a.ticked_by.push(by);
                        }
                    }
                }
            }
        }
        kept
    }

    /// What state reply `d` says, when its model and state are ones LimarePDF knows: each
    /// a string or a name.
    fn mark(&self, d: &Dictionary) -> Option<Mark> {
        let word = |key: &[u8]| -> Option<String> {
            let (_, o) = self.doc.dereference(d.get(key).ok()?).ok()?;
            let s = match o {
                Object::Name(n) => String::from_utf8_lossy(&n[..n.len().min(MAX_WORD)]).into(),
                Object::String(s, _) => decode_text(&s[..s.len().min(MAX_WORD)]),
                _ => return None,
            };
            Some(s.trim().to_string())
        };
        Mark::of(word(b"StateModel").as_deref(), &word(b"State")?)
    }

    /// When annotation `d` was last changed (`/M`, else `/CreationDate`), in seconds.
    fn when(&self, d: &Dictionary) -> Option<i64> {
        let date = |key: &[u8]| {
            let (_, o) = self.doc.dereference(d.get(key).ok()?).ok()?;
            let s = o.as_str().ok()?;
            parse_pdf_date(&decode_text(&s[..s.len().min(MAX_DATE)])).map(|t| t.timestamp())
        };
        date(b"M").or_else(|| date(b"CreationDate"))
    }

    /// Set comment `id`'s review status to `state`, set by `author`: one more state reply,
    /// as Acrobat writes one, the earlier ones kept as its history. Nothing is written when
    /// its status is already `state` set by `author`, or when [`ReviewState::None`] takes off
    /// a status never set. Any comment takes one, replies too (Acrobat's); links, form
    /// fields and state replies don't. Returns the state reply's id, `None` when nothing
    /// was written.
    pub fn set_status(
        &mut self,
        id: (u32, u16),
        state: ReviewState,
        author: &str,
    ) -> Result<Option<(u32, u16)>> {
        if self.annotation(id)?.has_status(state, author) {
            return Ok(None);
        }
        self.add_state(id, Mark::Review(state), author).map(Some)
    }

    /// Tick comment `id` for `author`, or take `author`'s tick off: one more state reply in
    /// the Marked model, under `author`'s name, as Acrobat's check marks are. Nothing is
    /// written when `author`'s tick is already as asked. Returns the state reply's id,
    /// `None` when nothing was written.
    pub fn set_ticked(
        &mut self,
        id: (u32, u16),
        on: bool,
        author: &str,
    ) -> Result<Option<(u32, u16)>> {
        if self.annotation(id)?.is_ticked_by(author) == on {
            return Ok(None);
        }
        self.add_state(id, Mark::Ticked(on), author).map(Some)
    }

    /// Answer annotation `to` with a state reply saying `mark`, by `author`: a hidden note
    /// over it, its comment "Accepted set by Name" as Acrobat's.
    fn add_state(&mut self, to: ObjectId, mark: Mark, author: &str) -> Result<ObjectId> {
        let page = self.annot_page(to)?;
        let rect = self.doc.get_dictionary(to)?.get(b"Rect")?.clone();
        let (model, state) = mark.words();
        let mut d = dictionary! {
            "Subtype" => "Text",
            "Rect" => rect,
            "IRT" => to,
            "State" => Object::string_literal(state),
            "StateModel" => Object::string_literal(model),
            "F" => STATE_FLAGS,
        };
        let said = match author.trim().is_empty() {
            true => state.to_string(),
            false => format!("{state} set by {author}"),
        };
        set_text(&mut d, "Contents", &said);
        self.insert_annot(page, d, author)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_by_model_and_state() {
        assert_eq!(
            Mark::of(Some("Review"), "Accepted"),
            Some(Mark::Review(ReviewState::Accepted))
        );
        assert_eq!(Mark::of(None, "Unmarked"), Some(Mark::Ticked(false)));
        assert_eq!(Mark::of(Some("Marked"), "Accepted"), None);
        assert_eq!(Mark::of(Some("Review"), "Marked"), None);
        assert_eq!(Mark::of(Some("Migration"), "Exported"), None);
        assert_eq!(Mark::of(None, "accepted"), None);
        for s in ReviewState::ALL {
            let m = Mark::Review(s);
            let (model, state) = m.words();
            assert_eq!(Mark::of(Some(model), state), Some(m));
        }
    }
}
