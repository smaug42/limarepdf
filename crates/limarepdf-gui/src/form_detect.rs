//! Detect fields' message (#234): what a run made, by kind, and to check it; that nothing
//! was found; and the pages that couldn't be looked at.

use limarepdf_core::{FoundFields, NewField};

/// What detecting fields on `pages` pages did, said.
pub fn said(found: &FoundFields, pages: usize) -> String {
    let n = found.found.len();
    let mut out = if n == 0 {
        match pages {
            1 => "No places to fill in were found on the page.".to_string(),
            _ => format!("No places to fill in were found on the {pages} pages."),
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
        format!(
            "{made} Check each one: a place may have been missed, or a field made where none \
             is wanted. Undo takes them all away."
        )
    };
    for (page, why) in &found.skipped {
        out.push_str(&format!(
            "\n\nPage {} couldn't be looked at: {why}",
            page + 1
        ));
    }
    out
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
        }
    }

    #[test]
    fn what_was_made_is_counted_by_kind() {
        use NewField::{Checkbox, Signature, Text};
        let first = |s: String| s.split(" Check").next().unwrap().to_string();
        assert_eq!(first(said(&found(&[Text]), 1)), "Made 1 text field.");
        assert_eq!(
            first(said(&found(&[Checkbox, Checkbox]), 1)),
            "Made 2 checkboxes."
        );
        let all = found(&[Text, Checkbox, Text, Signature]);
        assert_eq!(
            first(said(&all, 3)),
            "Made 4 fields: 2 text fields, 1 checkbox and 1 signature field."
        );
        assert_eq!(
            said(&found(&[]), 1),
            "No places to fill in were found on the page."
        );
        let mut some = found(&[]);
        some.skipped.push((3, "it can't be drawn".into()));
        assert_eq!(
            said(&some, 4),
            "No places to fill in were found on the 4 pages.\n\nPage 4 couldn't be looked at: \
             it can't be drawn"
        );
    }
}
