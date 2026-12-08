//! Any bytes read as a form data file (FDF or XFDF). What reads is written again in both
//! formats; the FDF file read back holds the same values (the first for each name), and the XFDF
//! file reads.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::{read_form_data, write_form_data, DataFormat};

fuzz_target!(|data: &[u8]| {
    let Ok((_, read)) = read_form_data(data) else {
        return;
    };
    let fdf = write_form_data(&read, DataFormat::Fdf).expect("FDF holds every value");
    let (_, again) = read_form_data(&fdf.bytes).expect("an FDF file written reads");
    let mut want = Vec::new();
    for v in &read.values {
        if !want.iter().any(|w: &(String, _)| w.0 == v.0) {
            want.push(v.clone());
        }
    }
    let mut got = again.values;
    // Nesting by names' parts puts them in another order.
    want.sort_by(|a, b| a.0.cmp(&b.0));
    got.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(got, want);
    let xfdf = write_form_data(&read, DataFormat::Xfdf).expect("XFDF is written");
    read_form_data(&xfdf.bytes).expect("an XFDF file written reads");
});
