//! Any text read as a hybrid form's XFA part (#236): the input's parts, split at each zero
//! byte, are its template and data packets, then values. The form made of them has a field for
//! each field the template names, filled with the values in turn, each written into the data
//! as the app writes it; data a fill changed reads as XML, an XFA part taken away stays away,
//! and the form, reset, saved and opened again, keeps its XFA part or not as it was. Its
//! buttons are pressed: each does at most what one XFA click script call does. The same
//! packets make a form made for Adobe Reader alone too, the first value its saved state:
//! its answers are read, at most as many as are listed, each name once.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::fuzz_seam;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let mut parts = text.split('\0');
    let template = parts.next().unwrap_or_default();
    let packet = parts.next().unwrap_or_default();
    let values: Vec<&str> = parts.take(32).collect();
    fuzz_seam::xfa_fill(template, packet, &values);
});
