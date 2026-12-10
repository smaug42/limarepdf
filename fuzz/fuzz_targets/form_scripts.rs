//! Any text read as a text field's format, keystroke, validate and calculate scripts (#232),
//! and values shown, typed and kept with them: the input's parts, split at each zero byte, are
//! the four scripts, then the values. What a value kept becomes is taken again as it is. The
//! calculation is worked out with the values as the form's fields (`name=text`), twice, to
//! the same result.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::fuzz_seam;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let mut parts = text.split('\0');
    let format = parts.next().unwrap_or_default();
    let keystroke = parts.next().unwrap_or_default();
    let validate = parts.next().unwrap_or_default();
    let calculate = parts.next().unwrap_or_default();
    let values: Vec<&str> = parts.take(16).collect();
    fuzz_seam::field_scripts(format, keystroke, validate, calculate, &values);
});
