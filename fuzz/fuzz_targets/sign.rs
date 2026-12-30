//! Any bytes signed as a PDF as the app signs one (#251), with a test ID: the first byte picks
//! the password it is read with (none, or the seeds' open or permissions password), where it
//! is signed (a new box on the first page, or its first signature field), whether it is
//! certified, and whether a comment is added before signing, to be signed with it. Once
//! signed, it opens with the same password, and a comment is saved after the signature.
#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;
use limarepdf_core::{
    append_edits, fuzz_seam, sign_document, FieldKind, Pdf, Permissions, SignPlace, SignRequest,
    UnlockedId,
};

/// The passwords fuzz/seed.sh protects its files with: none, the open one and the
/// permissions one.
const PASSWORDS: [Option<&str>; 3] = [None, Some("open"), Some("owner")];

/// The repository's RSA test ID (core's tests/signing.rs), opened once.
static ID: LazyLock<UnlockedId> = LazyLock::new(|| {
    let file = include_bytes!("../../crates/limarepdf-core/tests/data/signatures/ids/modern.p12");
    fuzz_seam::unlocked_id(file, "mpe-test-password").expect("the test ID opens")
});

/// A comment on the first page, as a change.
fn comment(pdf: &mut Pdf) -> bool {
    pdf.add_note(0, (20.0, 20.0), [1.0, 1.0, 0.0], "Fuzzed", "Fuzz")
        .is_ok()
}

fuzz_target!(|data: &[u8]| {
    let Some((&pick, file)) = data.split_first() else {
        return;
    };
    let pick = usize::from(pick);
    let password = PASSWORDS[pick % PASSWORDS.len()];
    let Ok(opened) = Pdf::from_bytes(file, password) else {
        return;
    };
    let place = if pick / 3 % 2 == 0 {
        SignPlace::NewBox {
            page: 0,
            rect: [20.0, 20.0, 220.0, 70.0],
        }
    } else {
        let fields = opened.form_fields().into_iter();
        let mut signature = fields.filter(|f| matches!(f.kind, FieldKind::Signature));
        match signature.next() {
            Some(f) => SignPlace::Field(f.name),
            None => return,
        }
    };
    let mut edited = opened;
    let edited = (pick / 12 % 2 == 1 && comment(&mut edited)).then_some(edited);
    let req = SignRequest {
        id: &ID,
        place,
        reason: Some("Fuzzed".into()),
        location: None,
        certify: (pick / 6 % 2 == 1).then_some(Permissions::FormFilling),
        lock_document: false,
        art: None,
        accept_disallowed: false,
        password,
        timestamp: None,
    };
    let Ok(signed) = sign_document(file, edited.as_ref(), &req) else {
        return;
    };
    let mut pdf = Pdf::from_bytes(&signed.bytes, password).expect("the signed file opens");
    if comment(&mut pdf) {
        let _ = append_edits(&signed.bytes, &pdf, password);
    }
});
