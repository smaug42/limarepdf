//! Any bytes opened as a PDF, then read as the app's panels read it: comments and other
//! annotations, form fields, what push buttons do and the changes the first ones make
//! (#401), the first ones' properties written back with their label and actions changed
//! (#401's stage 2), the fields worked out from others and a change to the first one read
//! (#232's stage 2), the first text field given a format, a sum of another field and a range,
//! written back (#232's stage 3), bookmarks, the first pages' text, and a form made for
//! Adobe Reader alone, its answers (#236's stage 3). The first file attachments' files are
//! read (#245), and the first comment given a status and a tick on a copy, read back (#244).
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::{
    ButtonAction, ButtonStep, CalcKind, CalcSetting, Field, FieldKind, FieldValue, Format,
    KindProperties, NumberFormat, Pdf, ReviewState, Setting, Validate,
};

/// The push buttons pressed in each input: their changes are made on a copy each, as are
/// their properties' changes.
const PRESSED: usize = 4;

/// The file attachments whose files are read in each input.
const ATTACHED: usize = 4;

fuzz_target!(|data: &[u8]| {
    let Ok(pdf) = Pdf::from_bytes(data, None) else {
        return;
    };
    let annots = pdf.annotations();
    for a in annots.iter().filter(|a| a.file.is_some()).take(ATTACHED) {
        let _ = pdf.attached_file(a.id);
    }
    if let Some(a) = annots.first() {
        let mut copy = pdf.clone();
        let _ = copy.set_status(a.id, ReviewState::Accepted, "Fuzz");
        let _ = copy.set_ticked(a.id, true, "Fuzz");
        let _ = copy.annotations();
    }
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
    set_scripts(&pdf, &fields);
    let _ = pdf.outline();
    for i in 0..pdf.page_count().min(3) {
        let _ = pdf.page_text(i);
    }
    if pdf.xfa_only() {
        let _ = pdf.xfa_answers();
    }
});

/// The first text field given, on a copy, a number format, the sum of the first other field
/// holding a value and a range, written back as the inspector writes them.
fn set_scripts(pdf: &Pdf, fields: &[Field]) {
    let Some(text) = fields
        .iter()
        .find(|f| matches!(f.kind, FieldKind::Text { .. }))
    else {
        return;
    };
    let Some(w) = text.widgets.first() else {
        return;
    };
    let Ok(mut props) = pdf.field_properties(w.id) else {
        return;
    };
    let valued = |f: &&Field| {
        !matches!(f.kind, FieldKind::Button | FieldKind::Signature) && f.name != text.name
    };
    let KindProperties::Text { scripts, .. } = &mut props.kind else {
        return;
    };
    scripts.format = Setting::Standard(Format::Number(NumberFormat {
        decimals: 2,
        sep: 0,
        neg: 3,
        currency: "$ ".into(),
        before: true,
    }));
    if let Some(other) = fields.iter().find(valued) {
        let sum = CalcSetting::Of(CalcKind::Sum, vec![other.name.clone()]);
        scripts.calculate = Setting::Standard(sum);
    }
    scripts.check = Setting::Standard(Validate::Range {
        min: Some(0.0),
        max: None,
    });
    let _ = pdf.clone().set_field_properties(w.id, &props);
}
