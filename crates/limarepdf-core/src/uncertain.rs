//! Recognised words the OCR was unsure of, pointed out for checking (#353). Each is written
//! in a tag of its own around its show in the recognised text, `/LimareUncertain BMC … EMC`:
//! marked content with no properties, which readers and other apps pass over, so a mark is
//! never seen in the document, and goes with its word when the word is removed, redacted or
//! read again. It holds no text of its own.

use crate::attached;
use crate::objects::TextData;
use crate::{Pdf, Result};
use anyhow::anyhow;
use lopdf::content::Operation;
use lopdf::{Object, ObjectId};
use std::collections::HashSet;

/// The tag's name.
pub(crate) const TAG: &str = "LimareUncertain";

/// The tag's stretches of operators `ops`: each one's `BMC` and its `EMC` (the operators'
/// end when it has none), in the order they open.
pub(crate) fn stretches(ops: &[Operation]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    // The tags open, innermost last: each one's stretch in `out`, when it is the tag.
    let mut open: Vec<Option<usize>> = Vec::new();
    for (i, o) in ops.iter().enumerate() {
        match o.operator.as_str() {
            "BMC" | "BDC" => {
                let ours = o.operator == "BMC" && is_tag(o.operands.first());
                open.push(ours.then_some(out.len()));
                if ours {
                    out.push((i, ops.len()));
                }
            }
            "EMC" => {
                if let Some(Some(k)) = open.pop() {
                    out[k].1 = i;
                }
            }
            _ => {}
        }
    }
    out
}

fn is_tag(o: Option<&Object>) -> bool {
    matches!(o, Some(Object::Name(n)) if n == TAG.as_bytes())
}

/// The words of line `t` marked by `stretches`: their characters in its text, from and to,
/// without the spaces after them, in order.
pub(crate) fn marked(stretches: &[(usize, usize)], t: &TextData) -> Vec<(usize, usize)> {
    let chars: Vec<char> = t.text.chars().collect();
    let mut out: Vec<(usize, usize)> = (stretches.iter())
        .filter_map(|&s| attached::letters(s, t))
        .filter_map(|(a, mut b)| {
            while b > a && chars.get(b - 1).is_some_and(|c| c.is_whitespace()) {
                b -= 1;
            }
            (a < b).then_some((a, b))
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The words `marks` marks on a line whose text `old` an edit makes `new`, each of whose
/// characters came from where `origins` says ([`crate::TextEdit::origins`]): those the edit
/// leaves as they were, their letters and the characters either side of them (or the line's
/// ends) alike, where they are in `new`. A word corrected loses its mark.
pub(crate) fn kept(
    marks: &[(usize, usize)],
    origins: &[Option<usize>],
    old: &str,
    new: &str,
) -> Vec<(usize, usize)> {
    let (old, new): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let origins: Vec<Option<usize>> = (origins.iter().enumerate())
        .map(|(j, o)| o.filter(|&o| old.get(o).is_some_and(|c| new.get(j) == Some(c))))
        .collect();
    (marks.iter())
        .filter_map(|&(a, b)| {
            let j = attached::kept_at(&origins, (a, b))?;
            let end = j + b - a;
            let before = match a {
                0 => j == 0,
                _ => j > 0 && origins[j - 1] == Some(a - 1),
            };
            let after = match b == old.len() {
                true => end == new.len(),
                false => origins.get(end) == Some(&Some(b)),
            };
            (before && after).then_some((j, end))
        })
        .collect()
}

/// `text` in pieces, each with whether it is one of the words `marks` marks (their
/// characters, from and to, in order).
pub(crate) fn pieces(text: &str, marks: &[(usize, usize)]) -> Vec<(String, bool)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    for &(a, b) in marks {
        if a < at || a >= b || b > chars.len() {
            continue;
        }
        if a > at {
            out.push((chars[at..a].iter().collect(), false));
        }
        out.push((chars[a..b].iter().collect(), true));
        at = b;
    }
    if at < chars.len() {
        out.push((chars[at..].iter().collect(), false));
    }
    out
}

impl Pdf {
    /// Clear the marks of the uncertain words `words` of text object `id` on page
    /// `page_index` ([`crate::PageObject::uncertain`]): the words are taken as read. Their
    /// tags go, their text stays as it is. Returns how many were cleared: none when none of
    /// them is marked, and the page is left as it was.
    pub fn accept_uncertain(
        &mut self,
        page_index: usize,
        id: usize,
        words: &[(usize, usize)],
    ) -> Result<usize> {
        let (page, parsed) = self.load_edit(page_index)?;
        let t = (parsed.objs.get(id).and_then(|o| o.text.as_ref()))
            .ok_or_else(|| anyhow!("page {} has no line {id}", page_index + 1))?;
        let cleared: Vec<(usize, usize)> = (stretches(&parsed.ops).into_iter())
            .filter(|&s| marked(&[s], t).iter().any(|w| words.contains(w)))
            .collect();
        if cleared.is_empty() {
            return Ok(0);
        }
        self.commit(
            page,
            without(&parsed.ops, &cleared),
            parsed.depth_left,
            &parsed.inline,
        )?;
        Ok(cleared.len())
    }

    /// The uncertain words marked on page `page_index`, in the order the page reads
    /// ([`Pdf::page_words`]'s, #389), not the order its lines are written in: each one's
    /// line ([`crate::PageObject::id`]) and its characters in the line's text, as
    /// [`crate::PageObject::uncertain`] gives them. A page with no mark in its content isn't
    /// read further.
    pub fn uncertain_words(&self, page_index: usize) -> Result<Vec<(usize, (usize, usize))>> {
        let page = self.page_id_at(page_index)?;
        if self.tags_in(page) == 0 {
            return Ok(Vec::new());
        }
        let (_, parsed) = self.load_edit_of(page)?;
        let marks = stretches(&parsed.ops);
        let mut out: Vec<(usize, (usize, usize))> = (parsed.objs.iter().enumerate())
            .filter_map(|(i, o)| Some((i, o.text.as_ref().filter(|t| t.hidden)?)))
            .flat_map(|(i, t)| marked(&marks, t).into_iter().map(move |w| (i, w)))
            .collect();
        // Each where the first of the page's words it overlaps is read; one in no word read
        // (none should be) after them, as its line gives it.
        let words = self.words_in(page, &parsed)?;
        out.sort_by_key(|&(id, (a, b))| {
            (words.iter())
                .position(|w| w.object == Some(id) && w.chars.0 < b && a < w.chars.1)
                .unwrap_or(usize::MAX)
        });
        Ok(out)
    }

    /// How many uncertain words the document marks: its tags, counted in its pages'
    /// content without reading it further, one a word; a word taken out takes its tag
    /// ([`without_empty`]).
    pub fn uncertain_count(&self) -> usize {
        (self.page_ids().into_iter())
            .map(|id| self.tags_in(id))
            .sum()
    }

    /// The pages with a word marked uncertain in their content, in order (0 the first): those
    /// [`Pdf::uncertain_words`] may find some on. The page tree is read once.
    pub fn uncertain_pages(&self) -> Vec<usize> {
        (self.page_ids().into_iter().enumerate())
            .filter(|&(_, id)| self.tags_in(id) > 0)
            .map(|(i, _)| i)
            .collect()
    }

    /// How many times page `page`'s content has the tag's name in it: a page where it hasn't
    /// has no mark.
    fn tags_in(&self, page: ObjectId) -> usize {
        let tag = TAG.as_bytes();
        let content = self.doc.get_page_content(page);
        content.windows(tag.len()).filter(|w| *w == tag).count()
    }

    /// Clear every uncertain word's mark in the document, as removing private application
    /// data does ([`crate::Hidden::PrivateData`]). Returns how many were cleared.
    pub(crate) fn drop_uncertain_marks(&mut self) -> Result<usize> {
        let mut n = 0;
        for page in self.page_ids() {
            if self.tags_in(page) == 0 {
                continue;
            }
            let (page, parsed) = self.load_edit_of(page)?;
            let marks = stretches(&parsed.ops);
            if marks.is_empty() {
                continue;
            }
            self.commit(
                page,
                without(&parsed.ops, &marks),
                parsed.depth_left,
                &parsed.inline,
            )?;
            n += marks.len();
        }
        Ok(n)
    }
}

/// Operators `ops` without the tags of stretches that show no text any more: their words
/// were taken out (deleted, redacted, or the recognised text removed), so a tag left in
/// the file would mark nothing.
pub(crate) fn without_empty(ops: Vec<Operation>) -> Vec<Operation> {
    let text = |o: Option<&Object>| matches!(o, Some(Object::String(s, _)) if !s.is_empty());
    let shows = |o: &Operation| match o.operator.as_str() {
        "Tj" | "'" | "\"" => text(o.operands.last()),
        "TJ" => match o.operands.first() {
            Some(Object::Array(a)) => a.iter().any(|e| text(Some(e))),
            _ => false,
        },
        _ => false,
    };
    let empty: Vec<(usize, usize)> = (stretches(&ops).into_iter())
        .filter(|&(a, b)| !ops[a + 1..b].iter().any(shows))
        .collect();
    match empty.is_empty() {
        true => ops,
        false => without(&ops, &empty),
    }
}

/// Operators `ops` without the tags of stretches `marks`, what they hold kept.
fn without(ops: &[Operation], marks: &[(usize, usize)]) -> Vec<Operation> {
    let gone: HashSet<usize> = marks.iter().flat_map(|&(a, b)| [a, b]).collect();
    (ops.iter().enumerate())
        .filter(|(i, _)| !gone.contains(i))
        .map(|(_, o)| o.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix as mx;
    use crate::{Hidden, OcrLine, OcrWord, PageObject, TextEdit};

    /// A blank page with one line of recognised words, each as sure as given.
    fn page(words: &[(&str, f32)]) -> Pdf {
        let mut p = Pdf::new();
        p.insert_blank(0, 400.0, 200.0).unwrap();
        let mut x = 20.0;
        let words: Vec<OcrWord> = (words.iter())
            .map(|&(text, sure)| {
                let wide = 9.0 * text.chars().count() as f32;
                let w = OcrWord {
                    text: text.into(),
                    bbox: [x, 20.0, x + wide, 34.0],
                    sure: vec![sure; text.chars().count()],
                };
                x += wide + 7.0;
                w
            })
            .collect();
        let page = p.page_ids()[0];
        p.add_text_layers(&[(page, &[OcrLine { words }], 1.0, mx::ID)])
            .unwrap();
        p
    }

    /// The page's only recognised line.
    fn line(p: &Pdf) -> PageObject {
        let objs = p.page_objects(0).unwrap();
        let mut lines = objs.into_iter().filter(|o| o.hidden);
        let line = lines.next().expect("a recognised line");
        assert!(lines.next().is_none());
        line
    }

    /// The words of `o` marked uncertain.
    fn marked_words(o: &PageObject) -> Vec<String> {
        let chars: Vec<char> = o.text.as_deref().unwrap_or_default().chars().collect();
        (o.uncertain.iter())
            .map(|&(a, b)| chars[a..b].iter().collect())
            .collect()
    }

    fn edit(text: &str) -> TextEdit {
        TextEdit {
            text: text.into(),
            font: None,
            size: None,
            color: None,
            parts: Vec::new(),
        }
    }

    /// The words the model was unsure of are marked, and only they; the page reads as it
    /// did without the marks.
    #[test]
    fn uncertain_words_are_marked_and_read_the_same() {
        let mut p = page(&[("The", 0.99), ("qnick", 0.4), ("brown", 0.97), ("f0x", 0.6)]);
        let o = line(&p);
        assert_eq!(o.text.as_deref(), Some("The qnick brown f0x"));
        assert_eq!(marked_words(&o), ["qnick", "f0x"]);
        let plain = page(&[
            ("The", 0.99),
            ("qnick", 0.99),
            ("brown", 0.97),
            ("f0x", 0.99),
        ]);
        assert!(line(&plain).uncertain.is_empty());
        assert_eq!(p.page_text(0), plain.page_text(0));
        // Saved and read again.
        let again = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
        assert_eq!(marked_words(&line(&again)), ["qnick", "f0x"]);
    }

    /// Chinese characters run together in one word: those the model was unsure of are
    /// marked alone, and the word still reads as one.
    #[test]
    fn uncertain_chinese_characters_are_marked_alone() {
        static ADDED: std::sync::Once = std::sync::Once::new();
        ADDED.call_once(|| {
            let han = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/data/fonts/LimareHanTest.ttf"
            );
            crate::add_font_files(&[std::path::Path::new(han)]);
        });
        let mut p = Pdf::new();
        p.insert_blank(0, 400.0, 200.0).unwrap();
        let words = vec![OcrWord {
            text: "漢字中文".into(),
            bbox: [20.0, 20.0, 80.0, 34.0],
            sure: vec![0.99, 0.3, 0.98, 0.99],
        }];
        let page = p.page_ids()[0];
        p.add_text_layers(&[(page, &[OcrLine { words }], 1.0, mx::ID)])
            .unwrap();
        let o = line(&p);
        assert_eq!(o.text.as_deref(), Some("漢字中文"));
        assert_eq!(marked_words(&o), ["字"]);
        assert_eq!(p.find_text_matches(0, "漢字中文").unwrap().len(), 1);
    }

    /// Accepting a word clears its mark alone, and leaves its text as it was; undone, it is
    /// marked again.
    #[test]
    fn accepting_a_word_clears_its_mark_alone() {
        let mut p = page(&[("The", 0.99), ("qnick", 0.4), ("brown", 0.97), ("f0x", 0.6)]);
        let o = line(&p);
        let before = p.page_text(0);
        let history = p.before();
        assert_eq!(p.accept_uncertain(0, o.id, &[o.uncertain[0]]).unwrap(), 1);
        let o = line(&p);
        assert_eq!(marked_words(&o), ["f0x"]);
        assert_eq!(p.page_text(0), before);
        // A word no longer marked: nothing to clear, nothing changed.
        let bytes = p.to_bytes().unwrap();
        assert_eq!(p.accept_uncertain(0, o.id, &[(4, 9)]).unwrap(), 0);
        assert_eq!(p.to_bytes().unwrap(), bytes);
        let back = history.undo(&p);
        p.restore(back);
        assert_eq!(marked_words(&line(&p)), ["qnick", "f0x"]);
    }

    /// A word corrected loses its mark; the words a correction leaves as they were keep
    /// theirs, also when a word beside them changes.
    #[test]
    fn a_corrected_word_loses_its_mark_and_the_others_keep_theirs() {
        let mut p = page(&[("The", 0.99), ("qnick", 0.4), ("brown", 0.97), ("f0x", 0.6)]);
        let id = line(&p).id;
        p.edit_text(0, id, &edit("The quick brown f0x")).unwrap();
        let o = line(&p);
        assert_eq!(o.text.as_deref(), Some("The quick brown f0x"));
        assert_eq!(marked_words(&o), ["f0x"]);
        // The line as it was leaves no tag behind.
        assert_eq!(p.uncertain_count(), 1);
        // The space before a marked word changed: it is no longer the word it was.
        p.edit_text(0, o.id, &edit("The quick brown-f0x")).unwrap();
        assert!(line(&p).uncertain.is_empty(), "f0x no longer a word apart");
        let mut p = page(&[("The", 0.99), ("qnick", 0.4), ("brown", 0.97), ("f0x", 0.6)]);
        let id = line(&p).id;
        p.edit_text(0, id, &edit("A qnick brown f0x")).unwrap();
        assert_eq!(marked_words(&line(&p)), ["qnick", "f0x"]);
        let id = line(&p).id;
        p.edit_text(0, id, &edit("A qnick brown fox")).unwrap();
        assert_eq!(marked_words(&line(&p)), ["qnick"]);
    }

    /// A page with marks is drawn as the same page without them, pixel for pixel.
    #[test]
    fn a_page_with_marks_draws_as_one_without() {
        let draw = |p: &mut Pdf| {
            let h = crate::render::load(p.to_bytes().unwrap(), None).unwrap();
            crate::render::Renderer::new(&h)
                .render(0, 2.0)
                .unwrap()
                .rgba
        };
        let mut marked = page(&[("The", 0.99), ("qnick", 0.4), ("brown", 0.97), ("f0x", 0.6)]);
        assert_eq!(line(&marked).uncertain.len(), 2);
        let mut plain = page(&[
            ("The", 0.99),
            ("qnick", 0.99),
            ("brown", 0.97),
            ("f0x", 0.99),
        ]);
        assert!(draw(&mut marked) == draw(&mut plain), "drawn otherwise");
    }

    /// A page's marked words are listed as its lines give them, and none for a page with
    /// no mark; an accepted word isn't listed, nor counted.
    #[test]
    fn a_pages_marked_words_are_listed_as_its_lines_give_them() {
        let mut p = page(&[("The", 0.99), ("qnick", 0.4), ("brown", 0.97), ("f0x", 0.6)]);
        p.insert_blank(1, 400.0, 200.0).unwrap();
        let o = line(&p);
        let listed = p.uncertain_words(0).unwrap();
        assert_eq!(listed, [(o.id, (4, 9)), (o.id, (16, 19))]);
        assert!(p.uncertain_words(1).unwrap().is_empty());
        assert_eq!(p.uncertain_count(), 2);
        assert_eq!(p.uncertain_pages(), [0]);
        p.accept_uncertain(0, o.id, &[(4, 9)]).unwrap();
        assert_eq!(p.uncertain_words(0).unwrap(), [(o.id, (16, 19))]);
        assert_eq!(p.uncertain_count(), 1);
        p.accept_uncertain(0, o.id, &[(16, 19)]).unwrap();
        assert!(p.uncertain_pages().is_empty());
    }

    /// A line of recognised words from (`x`, `y`), each as sure as given, 14 points high.
    fn line_at(x: f32, y: f32, words: &[(&str, f32)]) -> OcrLine {
        let mut x = x;
        let words = (words.iter())
            .map(|&(text, sure)| {
                let wide = 9.0 * text.chars().count() as f32;
                let w = OcrWord {
                    text: text.into(),
                    bbox: [x, y, x + wide, y + 14.0],
                    sure: vec![sure; text.chars().count()],
                };
                x += wide + 7.0;
                w
            })
            .collect();
        OcrLine { words }
    }

    /// The marked words page 0 of `p` lists, as text.
    fn listed(p: &Pdf) -> Vec<String> {
        let objs = p.page_objects(0).unwrap();
        (p.uncertain_words(0).unwrap().into_iter())
            .map(|(id, (a, b))| {
                let text = objs[id].text.as_deref().unwrap_or_default();
                text.chars().skip(a).take(b - a).collect()
            })
            .collect()
    }

    /// A page's marked words are listed as the page reads, whatever the order its lines are
    /// written in (#389): top to bottom; a table's narrow columns, written each whole, by
    /// their rows; columns of text each whole, though written a line of each in turn.
    #[test]
    fn a_pages_marked_words_are_listed_in_reading_order() {
        let read = |lines: &[OcrLine]| {
            let mut p = Pdf::new();
            p.insert_blank(0, 600.0, 400.0).unwrap();
            let page = p.page_ids()[0];
            p.add_text_layers(&[(page, lines, 1.0, mx::ID)]).unwrap();
            listed(&p)
        };
        let lower_first = [
            line_at(20.0, 100.0, &[("Third", 0.99), ("qnick", 0.4)]),
            line_at(20.0, 20.0, &[("First", 0.99), ("f0x", 0.5)]),
            line_at(20.0, 60.0, &[("Second", 0.99), ("l2", 0.5)]),
        ];
        assert_eq!(read(&lower_first), ["f0x", "l2", "qnick"]);
        let table_by_columns = [
            line_at(20.0, 20.0, &[("Ann", 0.4)]),
            line_at(20.0, 40.0, &[("Bob", 0.4)]),
            line_at(120.0, 20.0, &[("x1", 0.4)]),
            line_at(120.0, 40.0, &[("x2", 0.4)]),
        ];
        assert_eq!(read(&table_by_columns), ["Ann", "x1", "Bob", "x2"]);
        let prose = |x: f32, y: f32, last: &str| {
            let words = [("words", 0.99), ("across", 0.99), ("column", 0.99)];
            let mut words = words.to_vec();
            words.push((last, 0.4));
            line_at(x, y, &words)
        };
        let columns_across = [
            prose(20.0, 20.0, "a1"),
            prose(300.0, 20.0, "b1"),
            prose(20.0, 40.0, "a2"),
            prose(300.0, 40.0, "b2"),
        ];
        assert_eq!(read(&columns_across), ["a1", "a2", "b1", "b2"]);
    }

    /// A marked word taken out takes its tag: its line deleted, or the recognised text
    /// removed, nothing is counted, and no tag is left in the file.
    #[test]
    fn a_word_taken_out_takes_its_mark() {
        let tagged = |p: &mut Pdf| {
            let bytes = p.to_bytes().unwrap();
            bytes.windows(TAG.len()).any(|w| w == TAG.as_bytes())
        };
        let mut p = page(&[("The", 0.99), ("qnick", 0.4), ("brown", 0.97), ("f0x", 0.6)]);
        let id = line(&p).id;
        p.delete_objects(0, &[id]).unwrap();
        assert_eq!(p.uncertain_count(), 0);
        assert!(!tagged(&mut p));
        let mut p = page(&[("The", 0.99), ("qnick", 0.4), ("brown", 0.97), ("f0x", 0.6)]);
        p.remove_recognised_text(&[0]).unwrap();
        assert_eq!(p.uncertain_count(), 0);
        assert!(!tagged(&mut p));
    }

    /// Removing private application data clears every mark, and finding what it would
    /// remove counts them.
    #[test]
    fn removing_private_data_clears_every_mark() {
        let mut p = page(&[("The", 0.99), ("qnick", 0.4), ("brown", 0.97), ("f0x", 0.6)]);
        let found = p.find_hidden().unwrap();
        assert!(
            found.removed.contains(&(Hidden::PrivateData, 2)),
            "{found:?}"
        );
        let before = p.page_text(0);
        p.remove_hidden(&[Hidden::PrivateData]).unwrap();
        assert!(line(&p).uncertain.is_empty());
        assert_eq!(p.page_text(0), before);
        let bytes = p.to_bytes().unwrap();
        assert!(!bytes.windows(TAG.len()).any(|w| w == TAG.as_bytes()));
    }

    #[test]
    fn marks_kept_by_an_edit_are_those_of_words_left_as_they_were() {
        let old = "The qnick brown f0x";
        let marks = [(4, 9), (16, 19)];
        let kept = |new: &str| {
            let origins = edit(new).origins(old, None);
            super::kept(&marks, &origins, old, new)
        };
        assert_eq!(kept(old), marks);
        assert_eq!(kept("The quick brown f0x"), [(16, 19)]);
        assert_eq!(kept("A qnick brown f0x"), [(2, 7), (14, 17)]);
        assert_eq!(kept("The qnick brown f0xes"), [(4, 9)]);
        assert_eq!(kept("The qnick brown"), [(4, 9)]);
        assert_eq!(
            pieces("A qnick brown f0x", &[(2, 7), (14, 17)]),
            [
                ("A ".to_string(), false),
                ("qnick".to_string(), true),
                (" brown ".to_string(), false),
                ("f0x".to_string(), true)
            ]
        );
    }
}
