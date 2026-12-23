//! Any bytes opened as a PDF, then read as the app's panels read it: comments and other
//! annotations, form fields, what push buttons do and the changes the first ones make
//! (#401), the first ones' properties written back with their label and actions changed
//! (#401's stage 2), the fields worked out from others and a change to the first one read
//! (#232's stage 2), the first text field given a format, a sum of another field and a range,
//! written back (#232's stage 3), bookmarks, the first pages' text, and a form made for
//! Adobe Reader alone, its answers (#236's stage 3). The first file attachments' files are
//! read (#245), and the first comment given a status and a tick on a copy, read back (#244).
//! The first polygon or polyline, on a copy, is given a point more, a new look and a turn,
//! and drawn on the first page as a new one too, read back (#243). The first rectangle or
//! ellipse is turned and resized along its own sides, and the first text box turned a
//! quarter, its line's box, point and arrowhead changed when it is a callout; a new callout
//! is drawn on the first page; each on a copy, read back (#243, #247). The first comments of
//! the first page, on a copy, are moved together and removed together, as the app moves and
//! deletes several selected, read back (#246).
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::{
    Annot, AnnotKind, ButtonAction, ButtonStep, CalcKind, CalcSetting, Field, FieldKind,
    FieldValue, Format, KindProperties, NumberFormat, Pdf, ReviewState, Setting, ShapeLook,
    TextStyle, Validate,
};

/// The push buttons pressed in each input: their changes are made on a copy each, as are
/// their properties' changes.
const PRESSED: usize = 4;

/// The file attachments whose files are read in each input.
const ATTACHED: usize = 4;

/// The comments moved and removed together in each input.
const TOGETHER: usize = 4;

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
    poly_edits(&pdf, &annots);
    turn_edits(&pdf, &annots);
    several_edits(&pdf, &annots);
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

/// The first polygon or polyline, on a copy, given a point more past its first, a fill, a
/// wider cloudy border and an arrowhead, then turned, as the app's handles, menu and
/// inspector change them; its points as read drawn as a new cloud on the first page; all
/// read back.
fn poly_edits(pdf: &Pdf, annots: &[Annot]) {
    let by_points = |a: &&Annot| matches!(a.kind, AnnotKind::Polygon | AnnotKind::PolyLine);
    let Some(a) = annots.iter().find(by_points) else {
        return;
    };
    let mut points = a.paths.first().cloned().unwrap_or_default();
    if let Some(&(x, y)) = points.first() {
        points.insert(1, (x + 10.0, y + 10.0));
    }
    let look = ShapeLook {
        fill: Some([1.0, 1.0, 0.6]),
        width: 2.0,
        arrow: true,
        cloudy: true,
    };
    let mut copy = pdf.clone();
    let _ = copy.set_vertices(a.page, a.id, &points);
    let _ = copy.set_shape_look(a.id, &look);
    let _ = copy.rotate_annotation(a.page, a.id, 30.0);
    let red = Some([1.0, 0.0, 0.0]);
    let _ = copy.add_polygon(0, &points, true, red, &look, "Fuzz");
    let _ = copy.annotations();
}

/// On copies, as the app's turn handle, Rotate, handles and inspector change them: the first
/// rectangle or ellipse turned 30°, then resized along its own sides and turned back to a
/// quarter turn; the first text box turned a quarter, and when a callout, its box moved, its
/// point and knee moved and its arrowhead taken off or put on; a new callout drawn on the
/// first page; all read back.
fn turn_edits(pdf: &Pdf, annots: &[Annot]) {
    let shape = |a: &&Annot| matches!(a.kind, AnnotKind::Square | AnnotKind::Circle);
    if let Some(a) = annots.iter().find(shape) {
        let mut copy = pdf.clone();
        let _ = copy.rotate_annotation(a.page, a.id, 30.0);
        if let Some(t) = copy.annotations().into_iter().find(|t| t.id == a.id) {
            let f = t.frame;
            let wider = [f[0] - 5.0, f[1], f[2] + 15.0, f[3] + 10.0];
            let _ = copy.set_shape_frame(t.page, t.id, wider, t.turn);
            let _ = copy.set_shape_frame(t.page, t.id, wider, 90.0);
        }
        let _ = copy.annotations();
    }
    if let Some(a) = annots.iter().find(|a| a.kind == AnnotKind::TextBox) {
        let mut copy = pdf.clone();
        let _ = copy.rotate_annotation(a.page, a.id, 90.0);
        if let Some(c) = &a.callout {
            let f = a.frame;
            let _ = copy.set_callout_box(a.page, a.id, [f[0] + 10.0, f[1], f[2] + 30.0, f[3]]);
            let (x, y) = c.line.first().copied().unwrap_or((20.0, 5.0));
            let point = (x - 10.0, y + 5.0);
            let knee = c.line.get(1).filter(|_| c.line.len() > 2).copied();
            let _ = copy.set_callout_points(a.page, a.id, point, knee);
            let _ = copy.set_callout_arrow(a.id, !c.arrow);
        }
        let _ = copy.annotations();
    }
    let mut copy = pdf.clone();
    let style = TextStyle::default();
    let rect = [60.0, 40.0, 200.0, 80.0];
    let _ = copy.add_callout(0, (20.0, 20.0), rect, "Fuzz", &style, true, "Fuzz");
    let _ = copy.annotations();
}

/// On a copy, as the app moves and deletes several comments selected on a page (#246): the
/// first page's first comments moved 10 points right and down together, then removed
/// together with their replies; read back.
fn several_edits(pdf: &Pdf, annots: &[Annot]) {
    let first: Vec<&Annot> = (annots.iter())
        .filter(|a| a.page == 0 && a.on_page())
        .take(TOGETHER)
        .collect();
    if first.is_empty() {
        return;
    }
    let mut copy = pdf.clone();
    for a in &first {
        let to = a.bbox.map(|v| v + 10.0);
        let _ = copy.move_annotation(0, a.id, to);
    }
    let ids: Vec<(u32, u16)> = first.iter().map(|a| a.id).collect();
    let _ = copy.remove_annotations_by_id(&ids);
    let _ = copy.annotations();
}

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
