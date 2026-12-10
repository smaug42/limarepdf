//! Any bytes opened as a PDF, then read as the app's panels read it: comments and other
//! annotations, form fields, what push buttons do and the changes the first ones make
//! (#401), the first ones' properties written back with their label and actions changed
//! (#401's stage 2), the fields worked out from others and a change to the first one read
//! (#232's stage 2), bookmarks, and the first pages' text.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::{ButtonAction, ButtonStep, FieldKind, FieldValue, KindProperties, Pdf};

/// The push buttons pressed in each input: their changes are made on a copy each, as are
/// their properties' changes.
const PRESSED: usize = 4;

fuzz_target!(|data: &[u8]| {
    let Ok(pdf) = Pdf::from_bytes(data, None) else {
        return;
    };
    let _ = pdf.annotations();
    let fields = pdf.form_fields();
    let _ = pdf.calculations();
    let read = (fields.iter())
        .filter_map(|f| f.scripts.calculate.as_ref())
        .find_map(|c| c.reads().first());
    if let Some(name) = read {
        let _ = pdf.clone().set_field(name, FieldValue::Text("12.5".into()));
    }
    let buttons = (fields.iter())
        .filter(|f| f.kind == FieldKind::Button)
        .flat_map(|f| &f.widgets);
    for (i, w) in buttons.enumerate() {
        let actions = pdf.button_actions(w);
        if i < PRESSED {
            let _ = pdf.clone().button_changes(&actions);
            if let Ok(mut props) = pdf.field_properties(w.id) {
                if let KindProperties::Button { label, actions, .. } = &mut props.kind {
                    label.push('!');
                    actions.reverse();
                    actions.push(ButtonStep::new(ButtonAction::Print));
                }
                let _ = pdf.clone().set_field_properties(w.id, &props);
            }
        }
    }
    let _ = pdf.outline();
    for i in 0..pdf.page_count().min(3) {
        let _ = pdf.page_text(i);
    }
});
