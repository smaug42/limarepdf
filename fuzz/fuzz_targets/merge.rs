//! Any bytes opened as a PDF, its pages added to a form whose fields have the names Acrobat
//! gives new fields, and that form's pages added to it (#235): each document they make has its
//! fields read and is saved.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::{NewField, Pdf};
use std::sync::OnceLock;

/// A one-page form with a field of each kind LimarePDF makes, as saved.
fn form() -> Pdf {
    static FORM: OnceLock<Vec<u8>> = OnceLock::new();
    let bytes = FORM.get_or_init(|| {
        let mut p = Pdf::new();
        p.insert_blank(0, 300.0, 200.0).expect("a page");
        let kinds = [
            NewField::Text,
            NewField::Checkbox,
            NewField::Radio,
            NewField::Dropdown,
            NewField::List,
            NewField::Signature,
        ];
        for (i, kind) in kinds.into_iter().enumerate() {
            let y = 10.0 + 30.0 * i as f32;
            p.add_form_field(0, kind, [10.0, y, 110.0, y + 20.0], None)
                .expect("a field");
        }
        p.to_bytes().expect("the form saves")
    });
    Pdf::from_bytes(bytes, None).expect("the form opens")
}

/// What a document made by adding pages is read for, and saved.
fn use_it(p: &mut Pdf) {
    let _ = p.form_fields();
    let _ = p.to_bytes();
}

fuzz_target!(|data: &[u8]| {
    let Ok(other) = Pdf::from_bytes(data, None) else {
        return;
    };
    let mut joined = form();
    if joined.append(vec![other.clone()]).is_ok() {
        use_it(&mut joined);
    }
    let mut other = other;
    if other.insert_pages(0, vec![form()]).is_ok() {
        use_it(&mut other);
    }
});
