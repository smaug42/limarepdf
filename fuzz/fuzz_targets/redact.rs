//! Fuzzed bytes as a page's content stream, redacted as the app redacts it (`page::around`'s
//! 200-point page, with a standard font and a small picture to use): the text of every
//! built-in kind found to be marked (#254), then, on a copy, those areas and one over the
//! page's middle redacted with one of three looks (#253), the input's length picking it and
//! whether the areas are redacted at once (`Pdf::redact_with`) or as marks applied, as Apply
//! redactions does (`Pdf::apply_redactions`); the page read again after.
#![no_main]

mod page;

use libfuzzer_sys::fuzz_target;
use limarepdf_core::{
    Align, Family, FontChoice, Pattern, PatternKind, Pdf, Query, RedactLook, Redaction,
};

/// The most matches redacted with the middle area.
const MATCHES: usize = 4;

/// The looks the areas are redacted with: the default, black with fitted text; clear, with
/// small text repeated; red, with large Times bold on the right.
fn look(pick: usize) -> RedactLook {
    match pick % 3 {
        0 => RedactLook {
            text: "(b)(6)".into(),
            ..RedactLook::default()
        },
        1 => RedactLook {
            fill: None,
            text: "Withheld".into(),
            size: 6.0,
            fit: false,
            repeat: true,
            ..RedactLook::default()
        },
        _ => RedactLook {
            fill: Some([1.0, 0.0, 0.0]),
            text: "s. 19(1)".into(),
            font: FontChoice {
                family: Family::Times,
                bold: true,
                italic: false,
            },
            size: 30.0,
            fit: false,
            align: Align::Right,
            ..RedactLook::default()
        },
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(pdf) = Pdf::from_bytes(&page::around(data), None) else {
        return;
    };
    let every = PatternKind::ALL.map(Pattern::Kind).to_vec();
    let found = pdf.find_redaction_marks_of(&Query::patterns(every));
    let mut areas: Vec<(usize, [f32; 4])> = found.unwrap_or_default();
    areas.truncate(MATCHES);
    areas.push((0, [20.0, 20.0, 180.0, 120.0]));
    let look = look(data.len());
    let mut redacted = pdf;
    let done = match data.len() % 2 {
        0 => {
            let with = |&(page, area): &(usize, [f32; 4])| Redaction {
                page,
                area,
                look: look.clone(),
            };
            redacted.redact_with(&areas.iter().map(with).collect::<Vec<_>>())
        }
        _ => {
            let boxes: Vec<[f32; 4]> = areas.iter().map(|&(_, b)| b).collect();
            let marked = redacted.add_redaction_mark_looking(0, &boxes, &look, "");
            marked.and_then(|_| redacted.apply_redactions())
        }
    };
    if done.is_ok() {
        let _ = redacted.page_text(0);
        let _ = redacted.page_objects(0);
    }
});
