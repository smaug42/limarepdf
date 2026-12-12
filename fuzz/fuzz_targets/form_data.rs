//! Any bytes read as a form data file (FDF or XFDF), and as a sheet (CSV, tab-delimited text,
//! #428). What reads as a data file is written again in every format; the FDF file read back
//! holds the same values (the first for each name), and the XFDF file and the sheet read. A sheet
//! read is written and read back the same, every row as long as its first.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::{read_form_data, read_sheet, write_form_data, write_sheet, DataFormat};

fuzz_target!(|data: &[u8]| {
    for format in [DataFormat::Csv, DataFormat::Text] {
        let Ok(sheet) = read_sheet(data, format) else {
            continue;
        };
        assert!(sheet.rows.iter().all(|r| r.len() == sheet.columns.len()));
        let again = read_sheet(&write_sheet(&sheet), format).expect("a sheet written reads");
        assert_eq!(again.columns, sheet.columns);
        assert_eq!(again.rows, sheet.rows);
    }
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
    for format in [DataFormat::Csv, DataFormat::Text] {
        let sheet = write_form_data(&read, format).expect("a sheet is written");
        let sheet = read_sheet(&sheet.bytes, format).expect("a sheet written reads");
        assert!(sheet.rows.len() <= 1, "one row of values");
    }
});
