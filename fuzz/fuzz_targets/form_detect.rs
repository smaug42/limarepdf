//! Any bytes opened as a PDF, its first page's blanks found (#234), the fields made on them,
//! and the form read back. Under `cargo fuzz` the page is drawn smaller to look at
//! (form_detect.rs's `MOST_PIXELS`), so each input stays quick. A scan is looked at as it is,
//! its tilt measured and the picture straightened: its text isn't recognised first, as the app
//! does, which would make each input slow.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::Pdf;

fuzz_target!(|data: &[u8]| {
    let Ok(mut pdf) = Pdf::from_bytes(data, None) else {
        return;
    };
    if pdf.page_count() == 0 {
        return;
    }
    if let Ok(Some(found)) = pdf.detect_form_fields(&[0], &|| false, &|_| {}) {
        if pdf.add_found_fields(&found.found).is_ok() {
            let _ = pdf.form_fields();
        }
    }
});
