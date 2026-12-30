//! Any bytes read as a timestamp server's answer, as signing reads it (#249): a request's
//! nonce and the signature value asked for, then the answer read as HTTP, its reply and the
//! token in it checked; and the answer read as a bare reply and a bare token too.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::fuzz_seam;

fuzz_target!(|data: &[u8]| {
    fuzz_seam::timestamp_reply(data);
});
