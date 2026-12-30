//! Any bytes read as an answer saying whether a certificate was withdrawn, as checking
//! signatures reads one (#252): a certificate and its issuer's (each its length in 2 bytes,
//! then the certificate), then the answer, read as an OCSP answer, as a revocation list and as
//! the places signatures carry them, and checked for the certificate.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::fuzz_seam;

fuzz_target!(|data: &[u8]| {
    fuzz_seam::revocation_answer(data);
});
