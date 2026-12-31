//! Any bytes given long-term validation as LimarePDF adds it (#252): the first byte picks the
//! password it is read with (none, or the seeds' open or permissions password); every
//! certificate its signatures and validation information carry is trusted, nothing is asked
//! online and no timestamp is had. What the document holds is gathered into its validation
//! information, written and checked; adding again then finds nothing to add.
#![no_main]

use libfuzzer_sys::fuzz_target;
use limarepdf_core::fuzz_seam;

/// The passwords fuzz/seed.sh protects its files with: none, the open one and the
/// permissions one.
const PASSWORDS: [Option<&str>; 3] = [None, Some("open"), Some("owner")];

fuzz_target!(|data: &[u8]| {
    let Some((&pick, file)) = data.split_first() else {
        return;
    };
    fuzz_seam::add_validation(file, PASSWORDS[usize::from(pick) % PASSWORDS.len()]);
});
