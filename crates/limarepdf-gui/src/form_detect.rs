//! Detect fields' message (#234): the text recognised on scans first; what a run made, by
//! kind, and to check it; that nothing was found; the scans left tilted, and how to
//! straighten them; and the pages that couldn't be looked at.

use crate::actions::Act;
use crate::menu;
use limarepdf_core::{FoundFields, NewField, OcrResult};

/// What detecting fields on `pages` pages did, said, with what was `recognised` on scans
/// first: Undo takes that away too.
pub fn said(found: &FoundFields, pages: usize, recognised: &[(usize, OcrResult)]) -> String {
    let (mut read, mut words, mut unsure) = (Vec::new(), 0, 0);
    for (p, r) in recognised {
        if let OcrResult::Added {
            words: w,
            uncertain,
            ..
        } = r
        {
            read.push(*p);
            words += w;
            unsure += uncertain;
        }
    }
    let mut out = String::new();
    if !read.is_empty() {
        let scans = match read.len() {
            1 => "1 scanned page".to_string(),
            n => format!("{n} scanned pages"),
        };
        let words = match words {
            1 => "1 word".to_string(),
            n => format!("{n} words"),
        };
        out.push_str(&format!(
            "The text of {scans} was recognised first, to name the fields: {words}."
        ));
        match unsure {
            0 => {}
            1 => out.push_str(" 1 of them was read unsurely, and is marked for checking."),
            n => out.push_str(&format!(
                " {n} of them were read unsurely, and are marked for checking."
            )),
        }
        out.push_str("\n\n");
    }
    let n = found.found.len();
    let undo = match read.is_empty() {
        true => "Undo takes them all away.",
        false => "Undo takes them all away, and the text recognised.",
    };
    if n == 0 {
        out.push_str(&match pages {
            1 => "No places to fill in were found on the page.".to_string(),
            _ => format!("No places to fill in were found on the {pages} pages."),
        });
        if !read.is_empty() {
            out.push_str(" Undo takes the text recognised away.");
        }
    } else {
        let count = |kind: NewField| found.found.iter().filter(|f| f.kind == kind).count();
        let kinds: Vec<String> = [
            (count(NewField::Text), "text field", "text fields"),
            (count(NewField::Checkbox), "checkbox", "checkboxes"),
            (
                count(NewField::Signature),
                "signature field",
                "signature fields",
            ),
        ]
        .into_iter()
        .filter(|(k, ..)| *k > 0)
        .map(|(k, one, many)| format!("{k} {}", if k == 1 { one } else { many }))
        .collect();
        let made = match &kinds[..] {
            [only] => format!("Made {only}."),
            [rest @ .., last] => format!("Made {n} fields: {} and {last}.", rest.join(", ")),
            [] => unreachable!("fields of no kind"),
        };
        out.push_str(&format!(
            "{made} Check each one: a place may have been missed, or a field made where none \
             is wanted. {undo}"
        ));
    }
    // Scans left tilted with fields made: each field is level on its place's middle, so a long
    // one is off it towards its ends. Optimise straightens only a page without text over it:
    // those whose text was recognised now, then those recognised before, each named together.
    let made_on = |page: usize| found.found.iter().any(|f| f.page == page);
    for now in [true, false] {
        let mut some: Vec<(usize, f32)> = (found.tilted.iter().copied())
            .filter(|t| made_on(t.0) && read.contains(&t.0) == now)
            .collect();
        if some.is_empty() {
            continue;
        }
        some.sort_by_key(|t| t.0);
        let pages: Vec<usize> = some.iter().map(|t| t.0).collect();
        let degrees = |f: fn(f32, f32) -> f32| {
            let d = some.iter().map(|t| t.1.abs()).reduce(f).unwrap_or(0.0);
            format!("{d:.1}°")
        };
        let (least, most) = (degrees(f32::min), degrees(f32::max));
        let by = match least == most {
            true => least,
            false => format!("{least} to {most}"),
        };
        let (scans, ocr) = (menu::way(Act::Scans), menu::way(Act::Ocr));
        let one = pages.len() == 1;
        let (named, is, its, page, it) = match one {
            true => ("Page", "is", "its", "page", "it"),
            false => ("Pages", "are", "their", "pages", "them"),
        };
        let how = match now {
            true => format!("undo, optimise {it} ({scans}), then detect fields again"),
            false => format!(
                "undo, remove {its} recognised text ({ocr}), optimise {it} ({scans}), then \
                 detect fields again"
            ),
        };
        out.push_str(&format!(
            "\n\n{named} {} {is} tilted {by}: {its} fields are level, so a long one may be off \
             its place towards its ends. To straighten the {page}, {how}.",
            pages_named(&pages)
        ));
    }
    for (page, why) in &found.skipped {
        out.push_str(&format!(
            "\n\nPage {} couldn't be looked at: {why}",
            page + 1
        ));
    }
    out
}

/// The `pages` (zero-based, in order) as numbers: three or more in a row as a range, "1 to
/// 3, 5 and 7 to 10".
fn pages_named(pages: &[usize]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &p in pages {
        match runs.last_mut() {
            Some(r) if r.1 + 1 == p => r.1 = p,
            _ => runs.push((p, p)),
        }
    }
    let mut parts: Vec<String> = Vec::new();
    for (a, z) in runs {
        match z - a {
            0 => parts.push(format!("{}", a + 1)),
            1 => parts.extend([format!("{}", a + 1), format!("{}", z + 1)]),
            _ => parts.push(format!("{} to {}", a + 1, z + 1)),
        }
    }
    match parts.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use limarepdf_core::FoundField;

    fn found(kinds: &[NewField]) -> FoundFields {
        let found = (kinds.iter())
            .map(|&kind| FoundField {
                page: 0,
                kind,
                rect: [0.0, 0.0, 10.0, 10.0],
                label: String::new(),
                name: String::new(),
                multiline: false,
                comb: None,
            })
            .collect();
        FoundFields {
            found,
            skipped: Vec::new(),
            tilted: Vec::new(),
        }
    }

    /// Text recognised on page `p`: `words` words, `unsure` of them unsurely.
    fn added(p: usize, words: usize, unsure: usize) -> (usize, OcrResult) {
        let r = OcrResult::Added {
            lines: 1,
            words,
            uncertain: unsure,
            turned: 0,
            tilted: None,
        };
        (p, r)
    }

    #[test]
    fn what_was_made_is_counted_by_kind() {
        use NewField::{Checkbox, Signature, Text};
        let first = |s: String| s.split(" Check").next().unwrap().to_string();
        assert_eq!(first(said(&found(&[Text]), 1, &[])), "Made 1 text field.");
        assert_eq!(
            first(said(&found(&[Checkbox, Checkbox]), 1, &[])),
            "Made 2 checkboxes."
        );
        let all = found(&[Text, Checkbox, Text, Signature]);
        assert_eq!(
            first(said(&all, 3, &[])),
            "Made 4 fields: 2 text fields, 1 checkbox and 1 signature field."
        );
        assert!(said(&all, 3, &[]).ends_with("Undo takes them all away."));
        assert_eq!(
            said(&found(&[]), 1, &[]),
            "No places to fill in were found on the page."
        );
        let mut some = found(&[]);
        some.skipped.push((3, "it can't be drawn".into()));
        assert_eq!(
            said(&some, 4, &[]),
            "No places to fill in were found on the 4 pages.\n\nPage 4 couldn't be looked at: \
             it can't be drawn"
        );
    }

    /// Scans recognised first are said first, with the words read unsurely, and Undo takes
    /// their text away too; a page skipped by recognition isn't counted.
    #[test]
    fn text_recognised_first_is_said() {
        let skipped = (2, OcrResult::Skipped("no text was found".into()));
        let read = [added(0, 40, 0), added(1, 1, 1), skipped];
        let text = said(&found(&[NewField::Text]), 3, &read);
        assert!(
            text.starts_with(
                "The text of 2 scanned pages was recognised first, to name the fields: 41 \
                 words. 1 of them was read unsurely, and is marked for checking.\n\nMade 1 \
                 text field."
            ),
            "{text}"
        );
        assert!(
            text.ends_with("Undo takes them all away, and the text recognised."),
            "{text}"
        );
        let text = said(&found(&[]), 1, &[added(0, 1, 0)]);
        assert_eq!(
            text,
            "The text of 1 scanned page was recognised first, to name the fields: 1 word.\n\n\
             No places to fill in were found on the page. Undo takes the text recognised away."
        );
    }

    /// A tilted page with fields made on it is named, with how to straighten it: its text
    /// recognised now, undo and optimise; recognised before, removed first. Pages straightened
    /// the same way are named together, three or more in a row as a range (failed in the
    /// click-through: a scan tilted on all 5 pages said so 5 times over).
    #[test]
    fn a_tilted_scan_is_named_with_how_to_straighten_it() {
        let mut some = found(&[NewField::Text; 4]);
        (1..4).for_each(|i| some.found[i].page = [1, 3, 4][i - 1]);
        some.tilted = vec![(0, 2.46), (1, -3.0), (2, 4.0), (3, 2.5), (4, -2.6)];
        let read = [added(0, 9, 0), added(3, 9, 0), added(4, 9, 0)];
        let text = said(&some, 5, &read);
        let scans = menu::way(Act::Scans);
        let now = format!(
            "\n\nPages 1, 4 and 5 are tilted 2.5° to 2.6°: their fields are level, so a long \
             one may be off its place towards its ends. To straighten the pages, undo, \
             optimise them ({scans}), then detect fields again."
        );
        assert!(text.contains(&now), "{text}");
        let before = format!(
            "\n\nPage 2 is tilted 3.0°: its fields are level, so a long one may be off its \
             place towards its ends. To straighten the page, undo, remove its recognised text \
             ({}), optimise it ({scans}), then detect fields again.",
            menu::way(Act::Ocr)
        );
        assert!(text.ends_with(&before), "{text}");
        assert!(!text.contains("4.0°"), "no fields on page 3: {text}");
        let mut all = found(&[NewField::Text; 5]);
        (0..5).for_each(|i| all.found[i].page = i);
        all.tilted = (0..5).map(|i| (i, 2.5)).collect();
        let read: Vec<_> = (0..5).map(|i| added(i, 9, 0)).collect();
        let text = said(&all, 5, &read);
        assert!(
            text.contains("\n\nPages 1 to 5 are tilted 2.5°: their fields"),
            "{text}"
        );
        assert_eq!(text.matches("tilted").count(), 1, "{text}");
    }

    /// Pages named in order, three or more in a row as a range.
    #[test]
    fn pages_are_named_in_ranges() {
        assert_eq!(pages_named(&[0]), "1");
        assert_eq!(pages_named(&[0, 1]), "1 and 2");
        let some = [0, 1, 2, 4, 6, 7, 8, 9];
        assert_eq!(pages_named(&some), "1 to 3, 5 and 7 to 10");
    }
}
