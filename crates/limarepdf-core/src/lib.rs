//! limarepdf-core: pure-Rust PDF document operations and rendering.
//!
//! * Editing and structure: [`lopdf`]
//! * Rasterisation: [`hayro`] (CPU, no unsafe, no C/C++ dependencies)

mod annot_ap;
mod annot_turn;
mod annot_write;
mod annots;
mod asn1;
mod atomic;
mod attach;
mod attached;
mod base_encodings;
mod bidi;
mod blank;
mod budget;
mod callouts;
mod carry;
mod child;
mod cms_check;
mod cms_write;
mod colour;
mod compact;
mod crop;
mod decorate;
pub mod disk;
mod display;
mod doc;
mod edit;
mod embed;
mod excerpt;
mod fonts;
mod form_ap;
mod form_buttons;
mod form_calc;
mod form_copy;
mod form_data;
mod form_detect;
mod form_flatten;
mod form_make;
mod form_merge;
mod form_scripts;
mod form_settings;
mod form_sheet;
mod form_write;
mod forms;
pub mod frame;
mod glyph_ink;
mod graft;
mod guides;
mod history;
mod http;
mod ids;
mod imgs;
mod incremental;
mod inline;
mod installed_fonts;
mod ipp;
mod labels;
mod layout;
mod lift;
mod linearized;
mod links;
mod ltv;
mod matrix;
mod merge;
mod mesh_fill;
pub mod metadata;
mod object_copy;
mod objects;
mod ocr;
mod ocr_editable;
mod ocr_fonts;
mod ocr_languages;
mod outline;
mod overlay;
mod own_encoding;
mod own_font;
pub mod page_colours;
mod page_data;
mod pagerange;
mod pages_gone;
mod paper;
#[cfg(any(windows, test))]
mod paper_answer;
mod para_frames;
mod para_write;
mod paragraph;
mod passes;
pub mod patterns;
mod pictures;
mod pkcs12;
mod preview_font;
pub mod print;
#[cfg(windows)]
mod print_win;
mod radicals;
mod reach;
mod reading;
mod recognised;
mod redact;
mod redact_img;
mod redact_look;
mod reduce;
pub mod render;
mod repair;
mod resize;
mod retained;
mod review;
mod revocation;
#[cfg(any(test, feature = "test-seams"))]
pub mod revocation_seam;
mod rewrap;
mod sanitise;
mod scan;
mod security;
mod sheets;
mod sig_changes;
mod sig_save;
mod sig_sign;
mod sig_verify;
mod sign;
pub mod spelling;
mod stacking;
mod stamps;
mod stand_in;
#[cfg(any(test, feature = "test-seams"))]
mod state;
mod std14;
mod text;
mod tounicode;
mod trees;
mod trust;
mod tsa;
mod typefaces;
mod uncertain;
mod unfillable;
mod unseen;
mod viewprefs;
mod xfa;

pub use annot_ap::{TextBoxSetting, CLOUD as CLOUD_RADIUS};
pub use annots::{
    note_box, Annot, AnnotKind, Callout, Flattened, ShapeLook, TextStyle, MAX_ANNOTS,
};
#[cfg(any(test, feature = "test-seams"))]
pub use atomic::{commit_seam, sync_seam};
pub use atomic::{ChangedOnDisk, NotConfirmed};
pub use attach::{safe_file_name, AttachIcon, AttachedFile, MAX_ATTACHED};
pub use blank::{Trimmed, BLANK_TOLERANCE, TRIM_ROOM};
#[cfg(any(test, feature = "test-seams"))]
pub use budget::budget_seam;
pub use budget::TooComplex;
pub use callouts::{callout_end, callout_line};
#[cfg(any(test, feature = "test-seams"))]
pub use child::child_seam;
pub use cms_check::CertInfo;
#[cfg(any(test, feature = "test-seams"))]
pub use compact::MAX_XMP;
pub use decorate::{decoration_lines, DecoKind, Decorated, Decoration, FontLines, Look};
pub use display::{display_line, display_text, local_date, local_time, quoted_list, short_list};
#[cfg(any(test, feature = "test-seams"))]
pub use doc::pages_seam;
pub use doc::{
    existing, part_file_name, write_file, write_file_expecting, Info, NeedsPassword, Pdf, SplitBy,
};
pub use edit::{Flip, KeptPiece, PartFont, PathStyle, Shape, TextEdit, TextPart};
pub use embed::{
    bundled_face, emoji_sequence, liberation, refusal, unwritten_script, writable, LIBERATION,
};
pub use fonts::{winansi_byte, Family, FontChoice};
pub use form_ap::BoxSetting;
pub use form_buttons::{
    ButtonAction, ButtonStep, ResetFields, Sending, Sent, ShowHide, MAX_BUTTON_ACTIONS,
};
pub use form_calc::{CalcKind, Calculated, Calculation, NotDone};
pub use form_copy::{CopiedFields, SIGNATURE_COPIES};
pub use form_data::{
    read_form_data, write_form_data, DataFormat, DataLeftOut, DataValue, FormData, WrittenData,
    MAX_DATA_BYTES,
};
pub use form_detect::{FoundField, FoundFields};
pub use form_make::{
    BorderStyle, ButtonMark, FieldFont, FieldLook, FieldProperties, KindProperties, NewField,
    Shown, TabOrder,
};
pub use form_merge::FormJoined;
pub use form_scripts::{
    FieldScripts, Format, Formatted, Keystroke, NumberFormat, Special, Trigger, Validate,
};
pub use form_settings::{
    formula_fields, is_time, notation_name, CalcSetting, Setting, TextScripts, DATE_CHOICES,
    TIME_CHOICES,
};
pub use form_sheet::{
    read_data_file, read_sheet, write_sheet, DataFile, Gathered, Gathering, Sheet, FILE_COLUMN,
    MAX_ROWS,
};
pub use form_write::{FillRefused, FillReport};
pub use forms::{Field, FieldKind, FieldValue, Widget};
pub use guides::Guide;
pub use history::{Before, Restore};
#[cfg(any(test, feature = "test-seams"))]
pub use ids::password_seam;
pub use ids::{
    password_problem, DigitalId, IdList, IdStore, NewId, Stored, UnlockedId, WrongPassword,
    MIN_PASSWORD,
};
#[cfg(any(test, feature = "test-seams"))]
pub use imgs::import_seam;
pub use imgs::{image_dimensions, picture_preview, ImageImport, PicturesTooLarge, USABLE_DPI};
pub use labels::{LabelRange, LabelStyle};
pub use layout::{fallback_faces, fallbacks, set_in, set_unseen, warm_fallbacks, SetIn};
pub use links::{email_link, web_link, Link, LinkId, LinkTarget, Unfollowed};
pub use ltv::{
    add_validation, add_validation_unless, validation_servers, NothingToAdd, OfflineCheck,
    Validated, ValidationAdded, ValidationRequest,
};
pub use object_copy::CopiedObjects;
pub use objects::{words_text, ObjectKind, PageObject, PageWord, TextSpan};
pub use ocr::{Ocr, OcrLine, OcrResult, OcrWord, Tilt};
#[cfg(any(test, feature = "test-seams"))]
pub use ocr_editable::find_lines_seam;
pub use ocr_editable::EditableFonts;
pub use ocr_languages::{LanguageFile, LanguageFiles, OcrLanguage};
#[cfg(any(test, feature = "test-seams"))]
pub use outline::outline_seam;
pub use outline::{bookmark_moves, bookmark_step, BookmarkPlace, BookmarkStep, OutlineItem};
pub use overlay::{
    picture_size, text_width, today_iso, Bates, HeaderFooter, ImageWatermark, Placed, Watermark,
};
pub use own_font::{CharRefusal, FontRefusal, LineFont};
pub use pagerange::{format_page_range, parse_page_range};
pub use paper::{paper_size, units_for, Unit, NAMED_PAPERS};
pub use paragraph::{Align, Block, Detect, Doubt, Frame, LineSpacing, ParagraphFormat, VisualLine};
pub use patterns::{Pattern, PatternKind};
pub use pictures::{png_file, PictureFormat, SavedPictures};
#[cfg(all(windows, any(test, feature = "test-seams")))]
pub use print_win::papers_seam;
pub use redact::{Leftovers, PageRedaction, RedactReport};
pub use redact_look::{OverlayLine, RedactLook, Redaction, MAX_OVERLAY, OVERLAY_SIZES};
pub use reduce::{
    KeptWhy, Most, PictureQuality, ReduceOptions, ReducePreview, Reduced, PREVIEW_SIDE,
};
pub use resize::{ContentFit, PaperWay, Resize, Resized, PAPER_SIDES};
pub use review::{ReviewState, Status};
pub use revocation::{
    AnswerInfo, AnswerKind, CertRevocation, OnlineAnswers, RevocationCheck, RevocationStatus,
    Revoked,
};
pub use rewrap::{
    DocWords, Hyphen, LineEndHyphen, Paragraph, ParagraphPiece, ParagraphSetting, SetLine,
    SetParagraph,
};
pub use sanitise::{Hidden, HiddenReport, LayersDamaged};
pub use scan::{ScanMode, ScanOptions, ScanResult};
pub use security::{Cipher, Encryption, Restrictions};
pub use sig_changes::{Change, ChangeKind, Refusal};
pub use sig_save::{append_edits, AppendedEdits};
pub use sig_sign::{
    sign_document, sign_document_unless, sign_locks, signing_not_allowed, signing_refused,
    DisallowedChanges, SignLocks, SignPlace, SignRequest, SignedDocument, MIN_SIGNATURE_BOX,
};
pub use sig_verify::{
    verify_signatures, DigitalSignature, EmptySignatureField, FieldLock, LockAction, Permissions,
    SigKind, SigStatus, SigWarning, SignatureReport, SigningTime, TimeSource, Timestamp,
};
pub use sign::{
    picture_view, sign_label, typed_signature, DateStyle, InkColor, Mark, SignArt, SignRole,
    SignStyle, SIGN_TEXT,
};
pub use stacking::Order;
pub use stamps::{stamp_wording, Stamp, StampColor, StampKind, StampPlace};
pub use stand_in::{InstalledQuery, StandIn};
#[cfg(any(test, feature = "test-seams"))]
pub use state::{StateBefore, StateDifference};
pub use text::{
    match_count, HitPart, Matches, Query, SearchHit, SearchOptions, Snippet, TextIndex,
    SEARCH_GROUP,
};
pub use trust::{is_authority, read_certificates, Added, Trust, TrustEntry, TrustList, TrustRole};
#[cfg(any(test, feature = "test-seams"))]
pub use tsa::timestamp_seam;
pub use tsa::{TimestampFailed, TimestampServer};
pub use typefaces::{
    add_font_files, typeface, typefaces, typefaces_ready, FaceFile, FontSource, Typeface,
};
pub use viewprefs::{OpenLayout, OpenPanel, ViewPrefs};
pub use xfa::{XfaAnswer, XfaAnswers, XfaKind};

pub type Result<T> = anyhow::Result<T>;

/// The readers fuzz/'s targets reach that aren't public: digital ID files, the printing
/// service's answers, timestamp servers' answers, answers saying whether certificates were
/// withdrawn, form fields' scripts and hybrid forms' XFA parts; adding long-term validation
/// with nothing asked online; and an ID to sign with. Built
/// only with `--cfg fuzzing`, as `cargo fuzz` builds; never in the app.
#[cfg(fuzzing)]
pub mod fuzz_seam {
    /// Reads a digital ID file as LimarePDF does: its certificates without the password, as
    /// the list of IDs shows them, then all of it with `password`.
    pub fn digital_id(file: &[u8], password: &str) {
        let _ = crate::pkcs12::peek(file);
        let _ = crate::pkcs12::read(file, password);
    }

    /// The ID in `file` opened with `password`, as [`crate::IdStore::unlock`] opens a stored
    /// one, for the signing target (#251). Not stored first: the store writes it with
    /// LimarePDF's own password stretching, more than a fuzzing build reads.
    pub fn unlocked_id(file: &[u8], password: &str) -> anyhow::Result<crate::UnlockedId> {
        crate::ids::unlocked(file, password)
    }

    /// Reads an answer from the printing service (IPP), then the paper sizes in it.
    pub fn printer_answer(data: &[u8]) {
        if let Ok(answer) = crate::ipp::read_answer(data) {
            let _ = crate::paper::from_ipp(&answer.printer);
        }
    }

    /// Reads a timestamp server's answer to a request as signing reads it, the token it
    /// grants checked (#249): `data` is the request's nonce, the signature value it asked
    /// for and the answer, as `tsa.rs`'s `fuzz_reply` says.
    pub fn timestamp_reply(data: &[u8]) {
        let _ = crate::tsa::fuzz_reply(data);
    }

    /// Reads an answer saying whether a certificate was withdrawn as checking signatures
    /// reads one (#252): as an OCSP answer, a revocation list and the places signatures carry
    /// them, checked for a certificate and its issuer's, as `revocation.rs`'s `fuzz_answer`
    /// says.
    pub fn revocation_answer(data: &[u8]) {
        let _ = crate::revocation::fuzz_answer(data);
    }

    /// Adds long-term validation to `data`, read with `password`, as LimarePDF adds it
    /// (#252): every certificate it carries trusted, nothing asked online and no timestamp;
    /// then adds again to what was written, which must find nothing to add, as `ltv.rs`'s
    /// `fuzz_add` says.
    pub fn add_validation(data: &[u8], password: Option<&str>) {
        crate::ltv::fuzz_add(data, password);
    }

    /// Reads a text field's format, keystroke, validate and calculate scripts as LimarePDF
    /// reads them (#232), then each of `values` shown, typed after the one before and kept,
    /// as the app and core do. What is kept is taken again as it is, as the app's check and
    /// core's agree on it. Then the calculation is worked out as field `T`'s, the form's
    /// fields named and filled by `values` (`name=text`). Last, the settings the scripts stand
    /// for, and `calculate` read as a formula, are written and read back (#232's stage 3).
    pub fn field_scripts(
        format: &str,
        keystroke: &str,
        validate: &str,
        calculate: &str,
        values: &[&str],
    ) {
        let s = crate::form_scripts::scripts_of(format, keystroke, validate, calculate);
        if let Some(c) = &s.calculate {
            crate::form_calc::fuzz_run(c, values);
        }
        crate::form_settings::fuzz_round_trip(&s, calculate);
        let _ = (s.shows(), s.takes());
        let mut before = "";
        for v in values {
            let _ = s.shown(v);
            let _ = s.typing(before, v);
            if let Ok(kept) = s.entered(v) {
                assert_eq!(s.entered(&kept), Ok(kept.clone()), "{s:?}: {v:?}");
                let _ = s.shown(&kept);
            }
            before = v;
        }
    }

    /// Makes a hybrid form of an XFA part's `template` and `data` packets, with a field for
    /// each the template names, and fills it with `values` in turn, each written into the
    /// data as the app writes it; then resets it, saves it and opens it again (#236). First
    /// reads the answers of a form made for Adobe Reader alone of the same packets.
    pub fn xfa_fill(template: &str, data: &str, values: &[&str]) {
        crate::xfa::fuzz_fill(template, data, values);
    }
}

/// LimarePDF's settings folder, from the environment; `None` when it can't be found:
///
/// - Linux and other Unix: `$XDG_CONFIG_HOME/limarepdf/`, else `~/.config/limarepdf/`
/// - macOS: `~/Library/Application Support/limarepdf/`
/// - Windows: `%APPDATA%\limarepdf\`
pub fn settings_dir() -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let env = |k: &str| {
        let v = std::env::var_os(k)?;
        (!v.is_empty()).then(|| PathBuf::from(v))
    };
    let base = if cfg!(windows) {
        env("APPDATA")?
    } else if cfg!(target_os = "macos") {
        env("HOME")?.join("Library/Application Support")
    } else {
        env("XDG_CONFIG_HOME").or_else(|| Some(env("HOME")?.join(".config")))?
    };
    Some(base.join("limarepdf"))
}

/// Writes `bytes` to `path` for this user only (mode 600 on Unix), replacing any file
/// there in one step, so a failure leaves the old file whole. Missing folders are made,
/// private to this user on Unix.
pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    save_private(path, bytes, false)
}

/// [`write_private`], for a new file: one at `path` is never replaced. When something is there
/// by the time the file is written, the error is an [`std::io::ErrorKind::AlreadyExists`]
/// (PB-134).
pub(crate) fn write_private_new(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    save_private(path, bytes, true)
}

fn save_private(path: &std::path::Path, bytes: &[u8], new: bool) -> Result<()> {
    use anyhow::Context;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            b.mode(0o700);
        }
        b.create(dir)
            .with_context(|| format!("making the folder {}", dir.display()))?;
    }
    let write = |w: &mut std::io::BufWriter<std::fs::File>| {
        use std::io::Write;
        Ok(w.write_all(bytes)?)
    };
    let written = match new {
        true => atomic::create_new(path, write),
        false => atomic::replace(path, atomic::Access::Private, None, write),
    };
    // A context, so that a `NotConfirmed` can still be told apart.
    written.with_context(|| format!("saving {}", path.display()))
}

/// The most a page's content, a drawing's content or a text stream may decompress to, so a
/// small crafted stream can't use up memory. Fonts and scanned images have their own limits.
pub(crate) const MAX_CONTENT: usize = 256 << 20;

/// Deepest nesting of drawings (form XObjects) that reading or rewriting content where it is
/// drawn follows: reading a page's text, redacting inside drawings, reducing pictures. Each
/// says what it does with deeper ones.
pub(crate) const MAX_FORM_NESTING: usize = 8;
