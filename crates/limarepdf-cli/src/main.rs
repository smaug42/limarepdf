use anyhow::{anyhow, bail, Context, Result};

/// println! that returns from the function when the output can't be written, and writes nothing
/// once its reader has gone: see [`report`].
macro_rules! out {
    ($($t:tt)*) => {
        report(format_args!($($t)*))?
    };
}
use clap::{Args, Parser, Subcommand, ValueEnum};
use limarepdf_core::metadata::{self, Metadata};
use limarepdf_core::{display_line, DigitalId, IdStore, NewId, SignPlace, SignRequest};
use limarepdf_core::{
    format_page_range, parse_page_range, part_file_name, print, render, Annot, AnnotKind, Bates,
    BookmarkPlace, Cipher, Encryption, Field, FieldKind, FieldValue, HeaderFooter, ImageImport,
    ImageWatermark, Info, LabelRange, LabelStyle, Leftovers, Ocr, OcrResult, OpenLayout, OpenPanel,
    Pdf, PictureQuality, ReduceOptions, Restrictions, ReviewState, ScanMode, ScanOptions,
    ScanResult, SplitBy, Stamp, StampColor, StampKind, StampPlace, Tilt, ViewPrefs, Watermark,
};
use limarepdf_core::{
    read_data_file, write_form_data, DataFile, DataFormat, FillRefused, FillReport, FormData,
    Gathering, Sheet, XfaAnswer, XfaAnswers, XfaKind,
};
use limarepdf_core::{short_list, EditableFonts, LanguageFiles, OcrLanguage};
use limarepdf_core::{sign_label, InkColor, SignArt, SignRole, SignStyle};
use limarepdf_core::{Align, Pattern, PatternKind, Query, RedactLook, Redaction};
use limarepdf_core::{
    AnswerKind, CertInfo, ChangeKind, FieldLock, LockAction, Permissions, Refusal, RevocationCheck,
    RevocationStatus, SigKind, SigStatus, SignatureReport, TimeSource, Trust, TrustList, TrustRole,
};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use zeroize::Zeroizing;

#[derive(Parser)]
#[command(
    name = "limarepdf-cli",
    version,
    about = "Fast PDF toolkit (pure Rust)"
)]
struct Cli {
    /// Read the password of a protected input from the first line of this file, in place
    /// of --password, which other users of this computer can see while the command runs
    #[arg(long, global = true, value_name = "FILE")]
    document_password_file: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

/// The password `--document-password-file` gave for protected inputs, if it was used.
static DOCUMENT_PASSWORD: std::sync::OnceLock<Zeroizing<String>> = std::sync::OnceLock::new();

/// The file `--document-password-file` named, which is read like an input: no output is
/// written over it.
static DOCUMENT_PASSWORD_FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The password to open an input with: the one `--password` gave, or else the one read from
/// `--document-password-file`.
fn password_for(given: &Option<String>) -> Option<&str> {
    (given.as_deref()).or_else(|| DOCUMENT_PASSWORD.get().map(|p| p.as_str()))
}

/// Reads `--document-password-file`'s password before anything is opened. With `--password`
/// too, it is refused: one of them would be left unused without a word.
fn read_document_password(file: &Option<PathBuf>) -> Result<()> {
    let Some(named) = file else {
        return Ok(());
    };
    let also = std::env::args_os().skip(1).any(|a| {
        let a = a.to_string_lossy();
        a == "--password" || a.starts_with("--password=")
    });
    if also {
        bail!("give the input's password with --password or --document-password-file, not both");
    }
    let _ = DOCUMENT_PASSWORD.set(read_password(file, "")?);
    let _ = DOCUMENT_PASSWORD_FILE.set(named.clone());
    Ok(())
}

#[derive(Args, Clone)]
struct Io {
    /// Input PDF
    input: PathBuf,
    /// Output PDF
    #[arg(short, long)]
    output: PathBuf,
    /// Password for an encrypted input
    #[arg(long)]
    password: Option<String>,
    /// For a digitally signed input: save even when its signatures don't allow the
    /// changes (they stay valid for what was signed, and report the changes)
    #[arg(long)]
    accept_disallowed: bool,
    /// For a digitally signed input whose changes LimarePDF can't add after what was signed:
    /// write the whole file anyway, which breaks the signatures
    #[arg(long)]
    break_signatures: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show page count, page sizes and document information
    Info {
        input: PathBuf,
        #[arg(long)]
        password: Option<String>,
    },
    /// Set document information fields
    SetInfo {
        #[command(flatten)]
        io: Io,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        author: Option<String>,
        #[arg(long)]
        subject: Option<String>,
        #[arg(long)]
        keywords: Option<String>,
        /// The program the document was made with
        #[arg(long)]
        creator: Option<String>,
        /// The program that wrote the PDF
        #[arg(long)]
        producer: Option<String>,
    },
    /// Work with the document's metadata: custom properties, its XMP's other fields, and
    /// templates to put them on other documents
    Metadata {
        #[command(subcommand)]
        cmd: MetadataCmd,
    },
    /// Merge PDFs in the order given
    Merge {
        #[arg(required = true, num_args = 2..)]
        inputs: Vec<PathBuf>,
        #[arg(short, long)]
        output: PathBuf,
        /// Draw the form fields of the second and later inputs onto their pages with their
        /// answers (they can no longer be filled in) rather than keep them fillable. Needed
        /// when the first input is a form made for Adobe Reader alone (XFA), which other
        /// fields can't join
        #[arg(long)]
        flatten_forms: bool,
        /// Password for encrypted inputs, tried for each of them
        #[arg(long)]
        password: Option<String>,
    },
    /// Split into parts of N pages (out-dir/<stem>-001.pdf, ...) or at bookmarks (out-dir/<stem>-001 Title.pdf, ...)
    Split {
        input: PathBuf,
        #[arg(long, default_value_t = 1)]
        every: usize,
        /// Start a part at each bookmark down to this level (1 = top level only)
        #[arg(long, num_args = 0..=1, default_missing_value = "1", conflicts_with = "every")]
        bookmarks: Option<usize>,
        #[arg(long)]
        out_dir: PathBuf,
        /// Replace files already at the parts' names; without it nothing is written then
        #[arg(long)]
        overwrite: bool,
        #[arg(long)]
        password: Option<String>,
    },
    /// Keep only the listed pages, e.g. --pages 1-3,7
    Extract {
        #[command(flatten)]
        io: Io,
        #[arg(long)]
        pages: String,
    },
    /// Delete the listed pages
    Delete {
        #[command(flatten)]
        io: Io,
        #[arg(long)]
        pages: String,
    },
    /// Remove pages that look blank: one even colour, give or take specks or a lone page number
    RemoveBlank {
        #[command(flatten)]
        io: Io,
        /// Percent of a page that may differ from its background (0 = nothing at all)
        #[arg(long, default_value_t = limarepdf_core::BLANK_TOLERANCE, value_parser = finite)]
        tolerance: f32,
    },
    /// Rotate pages clockwise by 90, 180 or 270
    Rotate {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long)]
        degrees: i64,
    },
    /// Insert a blank page after page N (0 = at the start)
    InsertBlank {
        #[command(flatten)]
        io: Io,
        #[arg(long)]
        after: usize,
        #[arg(long, default_value_t = 612.0, value_parser = finite)]
        width: f32,
        #[arg(long, default_value_t = 792.0, value_parser = finite)]
        height: f32,
    },
    /// Make a PDF with one page per image (PNG, JPEG, TIFF; every page of a TIFF)
    Images {
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        #[arg(short, long)]
        output: PathBuf,
        #[command(flatten)]
        size: ImageSize,
    },
    /// Shrink and clean up scanned pages (pages that are one image): black and white
    /// becomes CCITT G4, greyscale and colour become JPEG
    OptimizeScans {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long, value_enum, default_value = "auto")]
        mode: ScanModeArg,
        /// Greyscale and colour images above this resolution are downsampled to it, but not
        /// small print that auto keeps greyscale; 10 to 10000
        #[arg(long, default_value_t = 200.0, value_parser = parse_picture_dpi)]
        max_dpi: f32,
        /// JPEG quality for greyscale and colour images, 1 to 100; at least 90 for small
        /// print that auto keeps greyscale
        #[arg(long, default_value_t = 75, value_parser = clap::value_parser!(u8).range(1..=100))]
        quality: u8,
        /// Do not straighten tilted pages
        #[arg(long)]
        no_deskew: bool,
        /// Do not remove specks from black-and-white pages
        #[arg(long)]
        no_despeckle: bool,
    },
    /// Make the file smaller: the parts of pictures that can't show (cut away by their crop,
    /// the page's crop box or the box of a drawing they are in) are deleted, and pictures
    /// above the quality's resolution are scaled down and saved again (Word's Compress
    /// Pictures choices; high-fidelity only deletes); text, fonts, forms and comments stay
    /// as they are. Every save is compact; this makes the pictures smaller too
    Reduce {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long, value_enum, default_value = "print")]
        quality: QualityArg,
        /// JPEG quality instead of the quality's own (HD 90, Print 85, Web 80, Email 75),
        /// 1 to 100
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=100))]
        jpeg_quality: Option<u8>,
        /// Keep the parts of pictures that can't show, so a cropped picture can still be
        /// shown whole
        #[arg(long)]
        keep_cropped: bool,
    },
    /// Recognise text on scans and pages without text and add it as an invisible,
    /// searchable layer. Reads one language, or the languages of one script: by default
    /// those written in Latin letters, accents included. Pages on their side or upside down
    /// are turned upright; pages tilted 2° or more are reported
    Ocr {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all", conflicts_with = "areas")]
        pages: String,
        /// Read pages that have recognised text again, replacing it
        #[arg(long, conflicts_with = "areas")]
        again: bool,
        /// Read only an area, as PAGE:X,Y,W,H in points from the page's top left as shown,
        /// on any page: the page's own text is left out, and recognised lines inside the
        /// area are replaced; repeat for more
        #[arg(long = "area")]
        areas: Vec<String>,
        /// The language: latin (English, French, Polish and others written in Latin letters),
        /// chinese, japanese, korean, cyrillic (Russian, Ukrainian and others), greek (modern)
        /// or arabic. Korean, Cyrillic, Greek and Arabic are read with a language file added
        /// first: see `limarepdf-cli ocr-language`
        #[arg(long, default_value = "latin", value_parser = lang_arg(), ignore_case = true)]
        lang: OcrLanguage,
        /// Use the language files in this folder instead of LimarePDF's own
        #[arg(long, value_name = "DIR")]
        language_folder: Option<PathBuf>,
    },
    /// The language files OCR reads Korean, Cyrillic, Greek and Arabic with, downloaded and
    /// added by you: list the languages, add a file or remove one. LimarePDF downloads nothing
    /// itself
    OcrLanguage {
        #[command(subcommand)]
        cmd: OcrLanguageCmd,
    },
    /// Make recognised text ordinary text that can be edited: a line whose print matches a font
    /// closely is written in it, at its size and colour, where it was printed, and its print
    /// is taken out of the scan. The font is a standard one, or one installed or shipped with
    /// LimarePDF, embedded. Pages not read yet are read first; the lines left recognised are
    /// listed, with why
    OcrToText {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all", conflicts_with = "areas")]
        pages: String,
        /// Make only an area's text editable, as PAGE:X,Y,W,H in points from the page's top
        /// left as shown, on any page: a picture of text, say. An area with no recognised text
        /// is read first, as `ocr --area` reads it; the page's own text and its lines outside
        /// the area are left; repeat for more
        #[arg(long = "area")]
        areas: Vec<String>,
        /// The language pages not read yet are read in, as for `ocr`
        #[arg(long, default_value = "latin", value_parser = lang_arg(), ignore_case = true)]
        lang: OcrLanguage,
        /// Use the language files in this folder instead of LimarePDF's own
        #[arg(long, value_name = "DIR")]
        language_folder: Option<PathBuf>,
        /// Write in the standard fonts only, embedding none: print in another typeface is
        /// written in the nearest, or left recognised
        #[arg(long)]
        standard_fonts: bool,
    },
    /// Remove recognised text (an invisible OCR layer) from pages; they look the same
    RemoveOcr {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all")]
        pages: String,
    },
    /// Insert images as pages after page N (0 = at the start)
    InsertImages {
        #[command(flatten)]
        io: Io,
        #[arg(long)]
        after: usize,
        #[arg(long, required = true, num_args = 1..)]
        images: Vec<PathBuf>,
        #[command(flatten)]
        size: ImageSize,
    },
    /// Set a page's crop box in points: left,bottom,right,top
    Crop {
        #[command(flatten)]
        io: Io,
        #[arg(long)]
        page: usize,
        #[arg(long)]
        rect: String,
    },
    /// Crop pages to what is drawn on them, with a little room round it: their white margins
    /// trimmed. Blank pages, and pages with something that can't be drawn, are left as they are
    TrimMargins {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all")]
        pages: String,
    },
    /// Resize pages to a paper size, their content scaled to fit it (keeping its proportions)
    /// or kept at its size, centred. Comments, links and form fields move with the content
    Resize {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all")]
        pages: String,
        /// The paper: A4, Letter, Legal, Tabloid, Executive, A3, A5 or B5, or its width and
        /// height with their unit (in, mm or pt), such as 8.5x11in or 210x297mm
        #[arg(long, value_parser = parse_paper)]
        paper: (f32, f32),
        /// Which way round the paper goes: auto (the default: as each page is shown),
        /// portrait or landscape
        #[arg(long, value_enum, default_value = "auto")]
        orientation: OrientationArg,
        /// Keep the content at its size, centred, instead of scaling it to fit; what passes the
        /// paper's edges no longer shows
        #[arg(long)]
        keep_size: bool,
        /// How far the content keeps from the paper's edges, in points: one number for every
        /// side, or top,right,bottom,left
        #[arg(long, default_value = "0", value_parser = parse_margins)]
        margins: [f32; 4],
    },
    /// Reorder all pages: a permutation such as 3,1,2
    Reorder {
        #[command(flatten)]
        io: Io,
        #[arg(long)]
        order: String,
    },
    /// Add a text or picture watermark
    Watermark {
        #[command(flatten)]
        io: Io,
        #[arg(long, required_unless_present = "image", conflicts_with = "image")]
        text: Option<String>,
        /// Use a PNG, JPEG or TIFF picture instead of text
        #[arg(long)]
        image: Option<PathBuf>,
        #[arg(long, default_value = "all")]
        pages: String,
        /// Font size of text
        #[arg(long, default_value_t = 96.0, conflicts_with = "image", value_parser = finite)]
        size: f32,
        /// Picture size, as a percentage of the page it fits inside
        #[arg(long, default_value_t = 50.0, conflicts_with = "text", value_parser = finite)]
        scale: f32,
        #[arg(long, default_value_t = 0.25, value_parser = finite)]
        opacity: f32,
        #[arg(long, default_value_t = 45.0, value_parser = finite)]
        rotation: f32,
        /// Put the watermark behind the page content
        #[arg(long)]
        background: bool,
    },
    /// Remove text, pictures and drawings under areas, wherever some text occurs or text of a
    /// form is, for good (not just covered), and fill the areas (black unless asked
    /// otherwise), with a redaction code or other text if asked
    Redact {
        #[command(flatten)]
        io: Io,
        /// An area as PAGE:X,Y,W,H, in points from the page's top left as shown; repeat
        /// for more
        #[arg(
            long = "area",
            required_unless_present_any = ["texts", "patterns", "shapes", "regexes", "apply"]
        )]
        areas: Vec<String>,
        /// Text to remove wherever it occurs (case is ignored); repeat for more
        #[arg(long = "text")]
        texts: Vec<String>,
        /// Text of a kind to remove wherever it is: phone (numbers), email (addresses), card
        /// (payment card numbers), date, or id (identity numbers: Canada's SIN, the US SSN,
        /// the UK NI number, France's NIR, Germany's tax ID, Australia's TFN); repeat for
        /// more
        #[arg(long = "pattern")]
        patterns: Vec<String>,
        /// A shape of text to remove wherever it fits: # a digit, @ a letter, ? either, so
        /// @@-#### takes AB-1234; repeat for more
        #[arg(long = "shape")]
        shapes: Vec<String>,
        /// A regular expression for text to remove wherever it matches (case matters unless
        /// it starts with (?i)); repeat for more
        #[arg(long = "regex")]
        regexes: Vec<String>,
        #[command(flatten)]
        look: LookArgs,
        /// Only mark the areas for redaction, to be checked (in LimarePDF or another app) and
        /// applied later; nothing is removed
        #[arg(long, conflicts_with = "apply")]
        mark_only: bool,
        /// Also apply the redaction marks already in the file
        #[arg(long)]
        apply: bool,
        /// Print what was removed as JSON
        #[arg(long)]
        json: bool,
    },
    /// Remove hidden information before sharing: metadata, scripts, attachments, hidden
    /// layers and private data (and, if asked, comments, form values, bookmarks and what
    /// lies outside the page area)
    Sanitise {
        input: PathBuf,
        /// Output PDF (not needed with --list)
        #[arg(short, long, required_unless_present = "list")]
        output: Option<PathBuf>,
        #[arg(long)]
        password: Option<String>,
        /// Kinds to keep, comma-separated: metadata, scripts, attachments, hidden-layers,
        /// private-data
        #[arg(long, default_value = "")]
        keep: String,
        /// Kinds to remove as well, comma-separated: comments, form-values, bookmarks,
        /// outside-crop
        #[arg(long, default_value = "")]
        also: String,
        /// Only list what the document has of each kind; nothing is written
        #[arg(long)]
        list: bool,
        /// For a digitally signed input: go ahead, although writing the cleaned file breaks
        /// its signatures (what is removed would otherwise stay in the signed version)
        #[arg(long)]
        break_signatures: bool,
    },
    /// Put a stamp on pages: Approved, Draft and so on, your own wording, a picture, or a
    /// typed signature
    Stamp {
        #[command(flatten)]
        io: Io,
        /// approved, not-approved, draft, final, confidential, for-comment or void
        #[arg(long, required_unless_present_any = ["image", "text", "signature"], conflicts_with_all = ["image", "text", "signature"])]
        kind: Option<String>,
        /// Your own wording instead, shown in capitals
        #[arg(long, conflicts_with_all = ["image", "signature"])]
        text: Option<String>,
        /// Sign with this name, in handwriting (not a digital signature)
        #[arg(long, conflicts_with = "image")]
        signature: Option<String>,
        /// The handwriting: 1 Caveat, 2 Cedarville Cursive, 3 Homemade Apple, 4 Zeyada
        #[arg(long, requires = "signature", default_value_t = 1)]
        style: u8,
        /// The colour of your own wording: green, red or blue (default red); of a
        /// signature: black or blue (default black)
        #[arg(long)]
        color: Option<String>,
        /// Use a PNG, JPEG or TIFF picture instead
        #[arg(long)]
        image: Option<PathBuf>,
        #[arg(long, default_value = "1")]
        pages: String,
        /// Centre of the stamp as X,Y in points from the page's top left as shown;
        /// default: the top right corner
        #[arg(long)]
        at: Option<String>,
        /// Size, as a percentage of the stamp's own size
        #[arg(long, default_value_t = 100.0, value_parser = finite)]
        scale: f32,
        /// Add a line with the author's name and today's date; under a signature, the
        /// date only
        #[arg(long, conflicts_with = "image")]
        date: bool,
        /// The stamp's author, also written on the date line
        #[arg(long, default_value = "")]
        author: String,
    },
    /// Add header/footer text; tokens: {page} {pages} {date} {bates}
    HeaderFooter {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long)]
        header_left: Option<String>,
        #[arg(long)]
        header_center: Option<String>,
        #[arg(long)]
        header_right: Option<String>,
        #[arg(long)]
        footer_left: Option<String>,
        #[arg(long)]
        footer_center: Option<String>,
        #[arg(long)]
        footer_right: Option<String>,
        #[arg(long, default_value_t = 10.0, value_parser = finite)]
        size: f32,
    },
    /// Bates-number the pages
    Bates {
        #[command(flatten)]
        io: Io,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long, default_value = "")]
        prefix: String,
        #[arg(long, default_value = "")]
        suffix: String,
        #[arg(long, default_value_t = 6)]
        digits: usize,
        #[arg(long, default_value_t = 1)]
        start: u64,
    },
    /// Password-protect a PDF
    Encrypt {
        #[command(flatten)]
        io: Io,
        /// Needed to open the document
        #[arg(long, default_value = "")]
        user_password: String,
        /// Needed to change the permissions; left out, a random one nobody is told is used
        #[arg(long)]
        owner_password: Option<String>,
        #[arg(long, value_enum, default_value = "aes256")]
        cipher: CipherArg,
        #[arg(long)]
        no_print: bool,
        #[arg(long)]
        no_copy: bool,
        #[arg(long)]
        no_modify: bool,
    },
    /// Remove password protection (needs the password)
    Decrypt {
        #[command(flatten)]
        io: Io,
    },
    /// Check the digital signatures in a PDF. Exits with status 1 unless every signature
    /// checks as valid
    Verify {
        input: PathBuf,
        /// Print the results as JSON
        #[arg(long)]
        json: bool,
        #[arg(long)]
        password: Option<String>,
        /// Use this trust list instead of LimarePDF's own (see `limarepdf-cli trust`)
        #[arg(long, value_name = "FILE")]
        trust_file: Option<PathBuf>,
        /// Also exit with status 1 unless the file has signatures and every signer, and
        /// every timestamp authority a signature carries, is trusted
        #[arg(long)]
        require_trusted: bool,
        /// Also ask the servers the trusted signers' certificates name whether their issuers
        /// withdrew them, where the file holds no answer, and fetch issuers' certificates a
        /// chain lacks: over plain HTTP, at most 30 seconds a server, each sent only which
        /// certificate is asked about. Nothing is written into the file
        #[arg(long, conflicts_with = "signed_version")]
        online: bool,
        /// Save the version signature N (numbered as listed) signed, instead of the
        /// results
        #[arg(
            long,
            value_name = "N",
            requires = "output",
            conflicts_with = "require_trusted"
        )]
        signed_version: Option<usize>,
        /// Where to save the signed version
        #[arg(short, long, requires = "signed_version")]
        output: Option<PathBuf>,
    },
    /// Sign a PDF with your digital ID (see `limarepdf-cli id`), in an empty signature field or in a
    /// new box. The signature is added after the file's existing bytes, so earlier
    /// signatures stay valid, and a password-protected input stays protected; the signed copy
    /// is checked before it is written
    Sign {
        input: PathBuf,
        /// Where to save the signed copy
        #[arg(short, long)]
        output: PathBuf,
        /// Password for an encrypted input: its open password, or its permissions password,
        /// which also lifts its security settings (the ID's password is asked for, or read
        /// with --password-file)
        #[arg(long)]
        password: Option<String>,
        /// The digital ID: its number or name in `limarepdf-cli id list`; default: the default ID
        #[arg(long)]
        id: Option<String>,
        /// Sign this empty signature field (its full name, as `limarepdf-cli verify` lists it)
        #[arg(long, conflicts_with_all = ["page", "rect"], required_unless_present = "rect")]
        field: Option<String>,
        /// The page for a new signature box
        #[arg(long, requires = "rect")]
        page: Option<usize>,
        /// A new signature box as X,Y,W,H in points from the page's top left as shown
        #[arg(long, requires = "page")]
        rect: Option<String>,
        /// Why you sign, shown with the signature
        #[arg(long)]
        reason: Option<String>,
        /// Where you sign, shown with the signature
        #[arg(long)]
        location: Option<String>,
        /// Certify the document as its author instead (only before anyone signs it), saying
        /// what others may still do: no-changes, forms (fill in and sign) or comments (also
        /// comment)
        #[arg(long, value_enum)]
        certify: Option<CertifyLevel>,
        /// Lock the document after signing, as Acrobat's "Lock document after signing":
        /// every form field locked and no changes allowed after, so nobody can sign it again.
        /// Only the last signature can: refused while another signature field is empty
        #[arg(long, conflicts_with = "certify")]
        lock_document: bool,
        /// Show this PNG, JPEG or TIFF picture of your handwritten signature beside the
        /// text; default: your name in handwriting
        #[arg(long)]
        image: Option<PathBuf>,
        /// Use only this part of the picture: its left, top, right and bottom edges in the
        /// picture's pixels as it is shown (from its top left), such as the signature on a
        /// photo of a whole sheet
        #[arg(
            long,
            value_name = "L,T,R,B",
            requires = "image",
            allow_hyphen_values = true
        )]
        crop: Option<String>,
        /// The handwriting your name is shown in: 1 Caveat, 2 Cedarville Cursive, 3 Homemade
        /// Apple, 4 Zeyada
        #[arg(long, conflicts_with = "image", default_value_t = 1)]
        style: u8,
        /// Have this timestamp server stamp the signature, so it shows when you signed whatever
        /// your computer's clock says: the server's http:// address, such as
        /// http://timestamp.digicert.com. It is sent the signature's digest, nothing of the
        /// document. If no timestamp can be had, nothing is signed
        #[arg(long, value_name = "URL")]
        timestamp: Option<String>,
        /// Read the ID's password from the first line of this file instead of asking
        #[arg(long, value_name = "FILE")]
        password_file: Option<PathBuf>,
        #[command(flatten)]
        folder: IdFolder,
    },
    /// Add long-term validation to a signed PDF, so its signatures can be checked offline,
    /// and, with a timestamp, after their certificates expire: the certificates of each
    /// trusted signer's and timestamp authority's chain, and the answers saying whether each
    /// was withdrawn, from the file and from the servers the certificates name (over plain
    /// HTTP, at most 30 seconds a server, each sent only which certificate is asked about).
    /// Added after the file's existing bytes, so every signature stays valid, and a
    /// password-protected input stays protected; the copy is checked before it is written,
    /// and says which signatures will check offline
    AddValidation {
        input: PathBuf,
        /// Where to save the copy
        #[arg(short, long)]
        output: PathBuf,
        /// Password for an encrypted input: its open password, or its permissions password
        #[arg(long)]
        password: Option<String>,
        /// Use this trust list instead of LimarePDF's own (see `limarepdf-cli trust`): answers
        /// are added for the chains it trusts
        #[arg(long, value_name = "FILE")]
        trust_file: Option<PathBuf>,
        /// Have this timestamp server add a document timestamp, which keeps what is added
        /// checkable after the certificates expire: the server's http:// address, such as
        /// http://timestamp.digicert.com. It is sent the document's digest, nothing of the
        /// document. Without one, the validation information goes in alone; if no timestamp
        /// can be had, nothing is written
        #[arg(long, value_name = "URL")]
        timestamp: Option<String>,
    },
    /// Search page text
    Search {
        input: PathBuf,
        query: String,
        #[arg(long)]
        password: Option<String>,
        /// Also print where each match is on its page: left, top, right, bottom in points
        /// from the top-left of the displayed page
        #[arg(long)]
        boxes: bool,
        /// Capital and small letters must be as typed: "Walrus" doesn't find "walrus"
        #[arg(long)]
        match_case: bool,
        /// Find whole words only: "walrus" doesn't find "walruses"
        #[arg(long)]
        whole_words: bool,
    },
    /// List editable page objects (text lines, images, paths) with their boxes
    Objects {
        input: PathBuf,
        #[arg(long, default_value = "1")]
        pages: String,
        #[arg(long)]
        password: Option<String>,
    },
    /// Print extracted text
    Text {
        input: PathBuf,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long)]
        password: Option<String>,
    },
    /// Choose whose digital signatures LimarePDF trusts: signers, and certificate authorities
    /// that vouch for signers. Affects LimarePDF only
    Trust {
        #[command(subcommand)]
        cmd: TrustCmd,
    },
    /// Your digital IDs, for signing documents: make one, import one (.p12, .pfx), export,
    /// list or remove them
    Id {
        #[command(subcommand)]
        cmd: IdCmd,
    },
    /// Work with form fields
    Form {
        #[command(subcommand)]
        cmd: FormCmd,
    },
    /// Work with annotations: comments, notes, highlights and drawings
    Annot {
        #[command(subcommand)]
        cmd: AnnotCmd,
    },
    /// Work with page labels: the page numbers a document shows, such as i, ii, 1, 2
    Labels {
        #[command(subcommand)]
        cmd: LabelsCmd,
    },
    /// Work with bookmarks (the document outline)
    Bookmarks {
        #[command(subcommand)]
        cmd: BookmarksCmd,
    },
    /// Work with viewer preferences: the layout, side panel and page a document opens with
    ViewPrefs {
        #[command(subcommand)]
        cmd: ViewPrefsCmd,
    },
    /// List the printers; the default is marked
    Printers {
        /// Also list each printer's paper sizes, its default marked
        #[arg(long)]
        paper: bool,
    },
    /// Print (CUPS on Linux and macOS, the print spooler on Windows)
    Print {
        input: PathBuf,
        /// Printer name from `limarepdf-cli printers`; default: the default printer
        #[arg(long)]
        printer: Option<String>,
        #[arg(long, default_value = "all")]
        pages: String,
        #[arg(long, default_value_t = 1)]
        copies: u32,
        /// One side or both; default: one
        #[arg(long, value_enum)]
        sides: Option<SidesArg>,
        /// Paper size from `limarepdf-cli printers --paper`, such as A4 or Letter; default: the
        /// printer's
        #[arg(long)]
        paper: Option<String>,
        /// Which way the pages go on the paper: auto (the default) turns pages wider than they
        /// are tall, or with several pages a sheet holds each sheet the way they print largest
        #[arg(long, value_enum)]
        orientation: Option<OrientationArg>,
        /// How big the pages are printed: shrink (the default: pages larger than the
        /// printable area only), fit (to the printable area), actual, or a percentage from 1
        /// to 400. With several pages a sheet, each is fitted to its place instead
        #[arg(long, value_parser = parse_scale)]
        scale: Option<print::Scale>,
        /// How many pages go on each sheet: 1, 2, 4, 6, 9 or 16
        #[arg(long, default_value_t = 1, value_parser = parse_pages_per_sheet)]
        pages_per_sheet: u8,
        /// The order the pages fill a sheet in, with several pages a sheet; default: across
        #[arg(long, value_enum)]
        page_order: Option<PageOrderArg>,
        /// Draw a thin line around each page, with several pages a sheet
        #[arg(long)]
        borders: bool,
        /// Print as a booklet: two pages a side, in the order that reads straight through once
        /// the sheets are folded in half and stacked, both sides flipped on the short edge
        #[arg(long)]
        booklet: bool,
        /// The edge a booklet is bound along; default: left
        #[arg(long, value_enum)]
        binding: Option<BindingArg>,
        /// Which sides of a booklet's sheets print: both (the default), or for a printer that
        /// prints one side, fronts, then backs once the sheets are put back in
        #[arg(long, value_enum)]
        booklet_sides: Option<BookletSidesArg>,
        /// Send sheets rendered by LimarePDF (300 dpi images) instead of a PDF of them. Windows
        /// always prints sheets rendered by LimarePDF
        #[arg(long)]
        as_image: bool,
        #[arg(long)]
        password: Option<String>,
    },
    /// Render pages to image files: out-dir/<stem>-<page>.png (or .jpg)
    Render {
        input: PathBuf,
        #[arg(long, default_value = "all")]
        pages: String,
        /// Resolution, 36 to 1152
        #[arg(long, default_value_t = 150.0, value_parser = parse_render_dpi)]
        dpi: f32,
        #[arg(long, value_enum, default_value_t = FormatArg::Png)]
        format: FormatArg,
        /// JPEG quality, 1 to 100
        #[arg(long, default_value_t = 90, value_parser = clap::value_parser!(u8).range(1..=100))]
        quality: u8,
        #[arg(long)]
        out_dir: PathBuf,
        /// Replace files already at the images' names; without it nothing is written then
        #[arg(long)]
        overwrite: bool,
        #[arg(long)]
        password: Option<String>,
    },
    /// Save every picture the pages show to out-dir/<stem>-page-<page>-image-<n>.jpg (or
    /// .png): a JPEG upright on the page as it is, any other picture, or one turned or
    /// flipped, a lossless PNG as it shows. A picture shown on several pages is saved once
    SaveImages {
        input: PathBuf,
        #[arg(long)]
        out_dir: PathBuf,
        /// Replace files already at the pictures' names; without it nothing is written then
        #[arg(long)]
        overwrite: bool,
        #[arg(long)]
        password: Option<String>,
    },
}

/// How `redact`'s areas look once applied (#253).
#[derive(Args)]
struct LookArgs {
    /// The areas' fill: black, white, grey, red, green, blue or yellow, #RRGGBB, or none to
    /// leave them clear; default black
    #[arg(long)]
    fill: Option<String>,
    /// Text written in each area once applied, such as a redaction code
    #[arg(long)]
    overlay: Option<String>,
    /// The overlay text's font: Helvetica, Times, Courier or an installed family; default
    /// Helvetica
    #[arg(long, requires = "overlay")]
    font: Option<String>,
    /// Overlay text in bold
    #[arg(long, requires = "overlay")]
    bold: bool,
    /// Overlay text in italic
    #[arg(long, requires = "overlay")]
    italic: bool,
    /// The overlay text's size in points, or fit to fit it to each area; default fit
    #[arg(long, requires = "overlay")]
    size: Option<String>,
    /// The overlay text's colour, as for --fill; default white
    #[arg(long = "text-colour", alias = "text-color", requires = "overlay")]
    text_colour: Option<String>,
    /// Where the overlay text sits in each area; default centre
    #[arg(long, value_enum, requires = "overlay")]
    align: Option<AlignArg>,
    /// Write the overlay text again and again until each area is full
    #[arg(long, requires = "overlay")]
    repeat: bool,
}

#[derive(Copy, Clone, ValueEnum)]
enum AlignArg {
    Left,
    #[value(alias = "center")]
    Centre,
    Right,
}

#[derive(Copy, Clone, ValueEnum)]
enum CertifyLevel {
    /// No changes at all
    NoChanges,
    /// Filling in forms and signing
    Forms,
    /// Filling in forms, signing and comments
    Comments,
}

#[derive(Copy, Clone, ValueEnum)]
enum FormatArg {
    Png,
    Jpeg,
}

#[derive(Copy, Clone, ValueEnum)]
enum DataFormatArg {
    /// Forms Data Format, which Acrobat and most PDF apps read
    Fdf,
    /// XML Forms Data Format, the same values as XML
    Xfdf,
    /// Comma-separated values for spreadsheet apps: a row of field names, then a row of
    /// values
    Csv,
    /// Tab-delimited text, as Acrobat exports text data: a row of field names, then a row of
    /// values
    Text,
    /// A JSON object of the values by field name, as `form list --json` prints them; the only
    /// one for a form made for Adobe Reader (XFA), whose answers it gives
    Json,
}

#[derive(Copy, Clone, ValueEnum)]
enum LabelStyleArg {
    /// 1, 2, 3
    Decimal,
    /// i, ii, iii
    LowerRoman,
    /// I, II, III
    UpperRoman,
    /// a, b, c
    LowerLetters,
    /// A, B, C
    UpperLetters,
    /// The prefix alone
    None,
}

#[derive(Subcommand)]
enum LabelsCmd {
    /// List the label ranges: the pages each covers and their first and last labels
    List {
        input: PathBuf,
        #[arg(long)]
        password: Option<String>,
    },
    /// Number the pages from page N on, up to the next range that starts after it. Pages before the first
    /// range keep plain numbers
    Set {
        #[command(flatten)]
        io: Io,
        /// The first page to number (1-based)
        #[arg(long, default_value_t = 1)]
        from: usize,
        #[arg(long, value_enum, default_value_t = LabelStyleArg::Decimal)]
        style: LabelStyleArg,
        /// Text before each number, such as "A-"
        #[arg(long, default_value = "")]
        prefix: String,
        /// The number of the first page
        #[arg(long, default_value_t = 1)]
        start: u32,
    },
    /// Remove all page labels
    Remove {
        #[command(flatten)]
        io: Io,
    },
}

#[derive(Copy, Clone, ValueEnum)]
enum OpenLayoutArg {
    /// One column of pages, scrolled
    Continuous,
    /// Two pages side by side, odd pages on the left
    Facing,
    /// Two pages side by side, the first page alone on the right
    FacingCover,
    /// One page at a time
    Single,
    /// Remove the preference
    None,
}

#[derive(Copy, Clone, ValueEnum)]
enum OpenPanelArg {
    /// Page thumbnails
    Pages,
    /// The bookmarks
    Bookmarks,
    /// Remove the preference
    None,
}

#[derive(Subcommand)]
enum MetadataCmd {
    /// List the properties, the dates, the custom properties and every other field of the
    /// document's XMP metadata
    List {
        input: PathBuf,
        #[arg(long)]
        password: Option<String>,
        /// As a JSON object
        #[arg(long)]
        json: bool,
    },
    /// Add, change or remove custom properties and XMP fields; the rest stay as they are
    Set {
        #[command(flatten)]
        io: Io,
        /// A custom property to add or change, NAME=VALUE (repeat for more)
        #[arg(long = "custom", value_name = "NAME=VALUE")]
        custom: Vec<String>,
        /// A custom property to remove (repeat for more)
        #[arg(long = "remove-custom", value_name = "NAME")]
        remove_custom: Vec<String>,
        /// An XMP field to add or change, PREFIX:NAME=VALUE, such as
        /// xmpRights:WebStatement=https://example.com/rights (repeat for more)
        #[arg(long = "field", value_name = "PREFIX:NAME=VALUE")]
        field: Vec<String>,
        /// An XMP field to remove, PREFIX:NAME (repeat for more)
        #[arg(long = "remove-field", value_name = "PREFIX:NAME")]
        remove_field: Vec<String>,
    },
    /// Save what the document shares with others as a template, an XMP file: its author,
    /// subject, keywords, custom properties, copyright and other fields, never its title,
    /// dates, IDs or PDF/A claim
    SaveTemplate {
        input: PathBuf,
        /// The template to write (an .xmp file)
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        password: Option<String>,
    },
    /// Put a template's fields on the document, replacing those of the same names; the rest
    /// stay as they are
    ApplyTemplate {
        #[command(flatten)]
        io: Io,
        /// The template: an XMP file LimarePDF, Acrobat or another app saved
        #[arg(long)]
        template: PathBuf,
    },
}

#[derive(Subcommand)]
enum ViewPrefsCmd {
    /// List the document's viewer preferences
    List {
        input: PathBuf,
        #[arg(long)]
        password: Option<String>,
    },
    /// Set viewer preferences; those not given are kept
    Set {
        #[command(flatten)]
        io: Io,
        #[arg(long, value_enum)]
        layout: Option<OpenLayoutArg>,
        /// The side panel shown on opening
        #[arg(long, value_enum)]
        panel: Option<OpenPanelArg>,
        /// The page the document opens on (1-based), or "none"
        #[arg(long, value_parser = parse_open_page)]
        page: Option<OpenPageArg>,
    },
    /// Remove all viewer preferences LimarePDF knows (an opening action that isn't a page is kept)
    Clear {
        #[command(flatten)]
        io: Io,
    },
}

#[derive(Copy, Clone)]
enum OpenPageArg {
    Page(usize),
    None,
}

fn parse_open_page(s: &str) -> std::result::Result<OpenPageArg, String> {
    match s {
        "none" => Ok(OpenPageArg::None),
        _ => match s.parse::<usize>() {
            Ok(n) if n >= 1 => Ok(OpenPageArg::Page(n)),
            _ => Err("expected a page number from 1, or \"none\"".into()),
        },
    }
}

/// Where `bookmarks add` and `bookmarks move` put a bookmark.
#[derive(Args)]
#[group(multiple = false)]
struct PlaceArgs {
    /// Put it just before bookmark N (from `list`), at its level
    #[arg(long, value_name = "N")]
    before: Option<usize>,
    /// Put it just after bookmark N (from `list`) and the bookmarks inside it, at its level
    #[arg(long, value_name = "N")]
    after: Option<usize>,
    /// Put it last among the bookmarks inside bookmark N
    #[arg(long, value_name = "N")]
    under: Option<usize>,
}

impl PlaceArgs {
    fn place(&self) -> Result<BookmarkPlace> {
        Ok(match (self.before, self.after, self.under) {
            (Some(n), _, _) => BookmarkPlace::Before(bookmark_index(n)?),
            (_, Some(n), _) => BookmarkPlace::After(bookmark_index(n)?),
            (_, _, Some(n)) => BookmarkPlace::Under(bookmark_index(n)?),
            _ => BookmarkPlace::End,
        })
    }
}

#[derive(Subcommand)]
enum BookmarksCmd {
    /// List the bookmarks, numbered, indented by level, with the page each goes to
    List {
        input: PathBuf,
        #[arg(long)]
        password: Option<String>,
    },
    /// Add a bookmark to a page. Without --before, --after or --under it goes last at the
    /// top level
    Add {
        #[command(flatten)]
        io: Io,
        #[arg(long)]
        title: String,
        /// The page it goes to (1-based)
        #[arg(long)]
        page: usize,
        #[command(flatten)]
        place: PlaceArgs,
    },
    /// Move bookmark N (from `list`), with the bookmarks inside it. Without --before,
    /// --after or --under it goes last at the top level. What it goes to stays as it was
    Move {
        #[command(flatten)]
        io: Io,
        number: usize,
        #[command(flatten)]
        place: PlaceArgs,
    },
    /// Give bookmark N (from `list`) a new title
    Rename {
        #[command(flatten)]
        io: Io,
        number: usize,
        #[arg(long)]
        title: String,
    },
    /// Remove bookmark N (from `list`) and its children
    Remove {
        #[command(flatten)]
        io: Io,
        number: usize,
    },
}

#[derive(Copy, Clone, ValueEnum)]
enum SidesArg {
    One,
    /// Two-sided, flipped on the long edge
    LongEdge,
    /// Two-sided, flipped on the short edge
    ShortEdge,
}

#[derive(Copy, Clone, ValueEnum)]
enum OrientationArg {
    Auto,
    Portrait,
    Landscape,
}

#[derive(Copy, Clone, ValueEnum)]
enum PageOrderArg {
    /// Left to right, top to bottom
    Across,
    /// Right to left, top to bottom
    AcrossFromRight,
    /// Top to bottom, left to right
    Down,
    /// Top to bottom, right to left
    DownFromRight,
}

#[derive(Copy, Clone, ValueEnum)]
enum BindingArg {
    /// Bound on the left, read left to right
    Left,
    /// Bound on the right, read right to left
    Right,
}

#[derive(Copy, Clone, ValueEnum)]
enum BookletSidesArg {
    /// Both sides, on a printer that prints both
    Both,
    /// The fronts alone
    Fronts,
    /// The backs alone, on the sheets whose fronts are printed
    Backs,
}

/// A paper to resize pages to, by name or by its size ([`limarepdf_core::paper_size`]).
fn parse_paper(s: &str) -> std::result::Result<(f32, f32), String> {
    limarepdf_core::paper_size(s).ok_or_else(|| {
        let names: Vec<&str> = limarepdf_core::NAMED_PAPERS
            .iter()
            .map(|(n, _)| *n)
            .collect();
        format!(
            "expected {} or a width and height with their unit, such as 8.5x11in or 210x297mm",
            names.join(", ")
        )
    })
}

/// What was given where a number goes isn't one.
#[derive(Debug)]
struct NotANumber(String);

impl std::fmt::Display for NotANumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "\"{}\" isn't a number", display_line(&self.0, 60))
    }
}

impl std::error::Error for NotANumber {}

/// A number given on the command line. Rust reads "NaN", "inf" and "infinity" as numbers
/// too, which measure nothing and can't be written in a PDF, so they are refused here.
fn finite(s: &str) -> std::result::Result<f32, NotANumber> {
    match s.trim().parse::<f32>() {
        Ok(v) if v.is_finite() => Ok(v),
        _ => Err(NotANumber(s.to_string())),
    }
}

/// Margins in points: one number for every side, or four, top,right,bottom,left.
fn parse_margins(s: &str) -> std::result::Result<[f32; 4], String> {
    let bad = || "expected one number of points, or four: top,right,bottom,left".to_string();
    let v: Vec<f32> = (s.split(',').map(finite))
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| bad())?;
    match v[..] {
        [m] => Ok([m; 4]),
        [t, r, b, l] => Ok([t, r, b, l]),
        _ => Err(bad()),
    }
}

fn parse_pages_per_sheet(s: &str) -> std::result::Result<u8, String> {
    match s.trim().parse::<u8>() {
        Ok(n) if print::PAGES_PER_SHEET.contains(&n) => Ok(n),
        _ => {
            let [rest @ .., last] = print::PAGES_PER_SHEET.map(|n| n.to_string());
            Err(format!("expected {} or {last}", rest.join(", ")))
        }
    }
}

fn parse_scale(s: &str) -> std::result::Result<print::Scale, String> {
    let s = s.trim();
    match s {
        "shrink" => Ok(print::Scale::ShrinkOversized),
        "fit" => Ok(print::Scale::Fit),
        "actual" => Ok(print::Scale::ActualSize),
        _ => match s.strip_suffix('%').unwrap_or(s).trim().parse::<u16>() {
            Ok(p) if (1..=print::MAX_PERCENT).contains(&p) => Ok(print::Scale::Custom(p)),
            _ => Err(format!(
                "expected shrink, fit, actual, or a percentage from 1 to {}",
                print::MAX_PERCENT
            )),
        },
    }
}

#[derive(Copy, Clone, ValueEnum)]
enum CipherArg {
    Rc4_40,
    Rc4_128,
    Aes128,
    Aes256,
}

#[derive(Copy, Clone, ValueEnum)]
enum ScanModeArg {
    /// Per page: black and white for text, else greyscale or colour; small print stays
    /// greyscale
    Auto,
    Bw,
    Gray,
    Color,
}

#[derive(Copy, Clone, ValueEnum)]
enum QualityArg {
    /// Pictures as they are: only the compact saving every save does
    HighFidelity,
    /// 330 pixels per inch
    Hd,
    /// 220 pixels per inch
    Print,
    /// 150 pixels per inch
    Web,
    /// 96 pixels per inch
    Email,
}

impl From<QualityArg> for PictureQuality {
    fn from(q: QualityArg) -> Self {
        match q {
            QualityArg::HighFidelity => PictureQuality::HighFidelity,
            QualityArg::Hd => PictureQuality::Hd,
            QualityArg::Print => PictureQuality::Print,
            QualityArg::Web => PictureQuality::Web,
            QualityArg::Email => PictureQuality::Email,
        }
    }
}

fn kb(bytes: usize) -> String {
    format!("{:.0} kB", bytes as f64 / 1000.0)
}

/// Page size for imported images.
#[derive(Args, Clone)]
struct ImageSize {
    /// Resolution in dots per inch, overriding the one stored in the files, 10 to 10000
    #[arg(long, value_parser = parse_picture_dpi)]
    dpi: Option<f32>,
    /// Resolution assumed for files that state none, 10 to 10000
    #[arg(long, default_value_t = 150.0, value_parser = parse_picture_dpi)]
    fallback_dpi: f32,
}

/// A resolution in dots per inch, one of `range`.
fn parse_dpi(s: &str, range: std::ops::RangeInclusive<f32>) -> std::result::Result<f32, String> {
    match s.trim().parse::<f32>() {
        Ok(d) if range.contains(&d) => Ok(d),
        _ => Err(format!(
            "expected a resolution from {} to {} dpi",
            range.start(),
            range.end()
        )),
    }
}

/// A resolution pictures are sized from, or scans brought down to.
fn parse_picture_dpi(s: &str) -> std::result::Result<f32, String> {
    parse_dpi(s, limarepdf_core::USABLE_DPI)
}

/// A resolution pages are rendered at.
fn parse_render_dpi(s: &str) -> std::result::Result<f32, String> {
    parse_dpi(s, render::MIN_DPI..=render::MAX_DPI)
}

impl ImageSize {
    fn opts(&self) -> ImageImport {
        ImageImport {
            dpi: self.dpi,
            fallback_dpi: self.fallback_dpi,
        }
    }
}

fn read_all(paths: &[PathBuf]) -> Result<Vec<Vec<u8>>> {
    paths
        .iter()
        .map(|p| std::fs::read(p).with_context(|| format!("reading {}", p.display())))
        .collect()
}

#[derive(Subcommand)]
enum OcrLanguageCmd {
    /// List the languages OCR reads, and for those read with a language file, whether it is
    /// added or where to download it
    List {
        /// Use the language files in this folder instead of LimarePDF's own
        #[arg(long, value_name = "DIR")]
        language_folder: Option<PathBuf>,
    },
    /// Add a language file downloaded from the link `limarepdf-cli ocr-language list` gives:
    /// refused unless it is that file, by its size and SHA-256, and copied into LimarePDF's
    /// settings folder
    Add {
        file: PathBuf,
        /// Use the language files in this folder instead of LimarePDF's own
        #[arg(long, value_name = "DIR")]
        language_folder: Option<PathBuf>,
    },
    /// Remove a language's file: korean, cyrillic, greek or arabic
    Remove {
        #[arg(value_parser = lang_arg(), ignore_case = true)]
        lang: OcrLanguage,
        /// Use the language files in this folder instead of LimarePDF's own
        #[arg(long, value_name = "DIR")]
        language_folder: Option<PathBuf>,
    },
}

/// A language OCR reads, by its key: "latin", "korean" and so on.
fn lang_arg() -> impl clap::builder::TypedValueParser<Value = OcrLanguage> {
    use clap::builder::{PossibleValuesParser, TypedValueParser};
    PossibleValuesParser::new(OcrLanguage::ALL.map(OcrLanguage::key))
        .map(|k| OcrLanguage::from_key(&k).expect("one of the keys"))
}

#[derive(Subcommand)]
enum TrustCmd {
    /// List the certificates LimarePDF trusts
    List {
        /// Print the list as JSON
        #[arg(long)]
        json: bool,
        /// Use this trust list instead of LimarePDF's own
        #[arg(long, value_name = "FILE")]
        trust_file: Option<PathBuf>,
    },
    /// Trust a certificate: from a certificate file (.cer, .crt, .pem, .p7c), or the
    /// signer of a signature in a PDF (or its timestamp's authority). Compare its SHA-256
    /// fingerprint with its owner first
    Add {
        input: PathBuf,
        /// Trust it as a certificate authority: every signer it issued a certificate to
        #[arg(long)]
        authority: bool,
        /// From a PDF: trust the authority of the signature's embedded timestamp rather than
        /// its signer, so the timestamp's time is used
        #[arg(long, conflicts_with = "authority")]
        timestamp: bool,
        /// From a PDF: the signature whose signer to trust, numbered as `limarepdf-cli verify`
        /// lists them (needed when there are several)
        #[arg(long, value_name = "N")]
        signature: Option<usize>,
        /// From a file holding several certificates: which one, numbered from 1
        #[arg(long, value_name = "N")]
        pick: Option<usize>,
        /// A name to show for it; default: the name in the certificate
        #[arg(long)]
        label: Option<String>,
        /// Opens an encrypted PDF
        #[arg(long)]
        password: Option<String>,
        /// Use this trust list instead of LimarePDF's own
        #[arg(long, value_name = "FILE")]
        trust_file: Option<PathBuf>,
    },
    /// Stop trusting a certificate: its number in `limarepdf-cli trust list`, or its SHA-256
    /// fingerprint
    Remove {
        which: String,
        /// Use this trust list instead of LimarePDF's own
        #[arg(long, value_name = "FILE")]
        trust_file: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum IdCmd {
    /// List your digital IDs
    List {
        /// Print the list as JSON
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        folder: IdFolder,
    },
    /// Make a self-signed digital ID (RSA 3072-bit, valid five years), protected by a
    /// password you choose. Others trust your signatures once you send them its certificate
    Create {
        /// Your name, as your signatures will show it
        #[arg(long)]
        name: String,
        #[arg(long)]
        organisation: Option<String>,
        #[arg(long)]
        email: Option<String>,
        /// Read the new password from the first line of this file instead of asking
        #[arg(long, value_name = "FILE")]
        password_file: Option<PathBuf>,
        #[command(flatten)]
        folder: IdFolder,
    },
    /// Import a digital ID from a .p12 or .pfx file (from Acrobat, Windows, macOS or a
    /// certificate authority). It keeps its password
    Import {
        input: PathBuf,
        /// A name for it in LimarePDF; default: the name in its certificate
        #[arg(long)]
        name: Option<String>,
        /// Read the file's password from the first line of this file instead of asking
        #[arg(long, value_name = "FILE")]
        password_file: Option<PathBuf>,
        #[command(flatten)]
        folder: IdFolder,
    },
    /// Export a digital ID. To OUT.p12 or OUT.pfx: the ID with its key, to use in other
    /// apps or keep as a backup. To OUT.cer: its certificate only, for others to trust
    Export {
        /// The ID: its number or name in `limarepdf-cli id list`
        which: String,
        #[arg(short, long)]
        output: PathBuf,
        /// Read the ID's password from the first line of this file instead of asking
        #[arg(long, value_name = "FILE")]
        password_file: Option<PathBuf>,
        /// Protect the exported .p12 with a new password (asked twice) instead of the ID's
        #[arg(long)]
        new_password: bool,
        /// Read the exported .p12's new password from the first line of this file
        #[arg(long, value_name = "FILE")]
        new_password_file: Option<PathBuf>,
        #[command(flatten)]
        folder: IdFolder,
    },
    /// Remove a digital ID. It can't sign again unless you have an exported copy
    Remove {
        /// The ID: its number or name in `limarepdf-cli id list`
        which: String,
        /// Remove it without asking first
        #[arg(long)]
        yes: bool,
        #[command(flatten)]
        folder: IdFolder,
    },
}

#[derive(Args)]
struct IdFolder {
    /// Use this folder of digital IDs instead of LimarePDF's own
    #[arg(long, value_name = "FOLDER")]
    id_folder: Option<PathBuf>,
}

#[derive(Subcommand)]
enum FormCmd {
    /// List the fields: name, kind, value, pages and flags
    List {
        input: PathBuf,
        /// Print the values as a JSON object instead, keyed by field name
        #[arg(long)]
        json: bool,
        #[arg(long)]
        password: Option<String>,
    },
    /// Fill in fields and write the result. A values file is applied first, then each
    /// --set, which takes the place of the file's value for its field. Any unknown name or
    /// unsuitable value stops it before anything is written, each one listed, unless --partial
    Fill {
        #[command(flatten)]
        io: Io,
        /// Set one field: NAME=VALUE. Checkboxes take on or off; a multi-select list takes
        /// its choices separated by |. A field that checks what is typed, such as a number or
        /// a date, checks the value the same way
        #[arg(long = "set", value_name = "NAME=VALUE")]
        set: Vec<String>,
        /// A file of values: a JSON object, as `limarepdf-cli form list --json` prints them,
        /// form data from another PDF app (FDF or XFDF), told apart by what it holds, or a
        /// sheet (a .csv or .txt file: a row of field names, then rows of values). Its values
        /// are taken as they are, as data is imported, without the typing checks
        #[arg(long, value_name = "FILE")]
        values: Option<PathBuf>,
        /// The row of values to take from a sheet of several, counted from 1 for the first
        /// below its row of names
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
        row: Option<u64>,
        /// Fill in the values that fit and list the others, instead of writing nothing
        #[arg(long)]
        partial: bool,
        /// Then flatten the form, so the fields can no longer be filled in
        #[arg(long)]
        flatten: bool,
    },
    /// Export the form's values as form data (FDF or XFDF), which other PDF apps import, or as
    /// a sheet for spreadsheet apps (CSV, tab-delimited text): every field holding a value, but
    /// push buttons, signatures and password fields
    Export {
        input: PathBuf,
        /// The data file to write; its ending, .fdf, .xfdf, .csv, .txt or .json, gives the
        /// format
        #[arg(short, long)]
        output: PathBuf,
        /// The format, when the file name's ending doesn't give it
        #[arg(long, value_enum)]
        format: Option<DataFormatArg>,
        #[arg(long)]
        password: Option<String>,
    },
    /// Gather the values of filled-in forms (PDFs, or FDF and XFDF files) into one sheet, a
    /// row for each file: its name in the first column, File, then a column for each field.
    /// A file that isn't a form, or can't be read, is left out and listed
    Gather {
        /// The filled-in forms, in the order their rows go
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// The sheet to write; its ending, .csv or .txt (tab-delimited), gives the format
        #[arg(short, long)]
        output: PathBuf,
        /// Add the rows to the sheet there, its own rows kept first, in its own delimiter; a
        /// new sheet when there is none
        #[arg(long)]
        append: bool,
        /// Password for encrypted forms, tried for each of them; a form it doesn't open is
        /// left out
        #[arg(long)]
        password: Option<String>,
    },
    /// Put every field back to its default value
    Reset {
        #[command(flatten)]
        io: Io,
    },
    /// Draw the fields into the pages as they look now and remove them, so they can no
    /// longer be filled in
    Flatten {
        #[command(flatten)]
        io: Io,
        /// Only these pages, e.g. 1-3,7; fields elsewhere stay fillable
        #[arg(long)]
        pages: Option<String>,
    },
}

#[derive(Subcommand)]
enum AnnotCmd {
    /// List the annotations: page, kind, author, date and comment. Links and form fields
    /// are not included
    List {
        input: PathBuf,
        /// Only these pages, e.g. 1-3,7
        #[arg(long)]
        pages: Option<String>,
        /// Print a JSON array instead
        #[arg(long)]
        json: bool,
        #[arg(long)]
        password: Option<String>,
    },
    /// Remove annotations, with their replies. With no options, removes them all
    Remove {
        #[command(flatten)]
        io: Io,
        /// Only on these pages, e.g. 1-3,7
        #[arg(long)]
        pages: Option<String>,
        /// Only these kinds, separated by commas: highlight, underline, strikeout,
        /// squiggly, note, textbox, square, circle, line, polygon, polyline, ink, stamp,
        /// redact, attachment, or another subtype as the file names it
        #[arg(long = "type", value_name = "KINDS")]
        kinds: Option<String>,
        /// Only those by this author (exact match)
        #[arg(long)]
        author: Option<String>,
    },
    /// Draw the annotations into the pages as they look now and remove them, so they are
    /// no longer annotations (they become page content). Links and form fields are kept
    Flatten {
        #[command(flatten)]
        io: Io,
        /// Only these pages, e.g. 1-3,7
        #[arg(long)]
        pages: Option<String>,
    },
}

fn annot_list(input: &Path, pages: &Option<String>, json: bool, pw: &Option<String>) -> Result<()> {
    let pdf = open(input, pw)?;
    // Each is listed once, on the first page that lists it, and chosen by any that does.
    let on = match pages {
        Some(r) => Some(pdf.annotation_ids_on(&parse_page_range(r, pdf.page_count())?)?),
        None => None,
    };
    let list: Vec<Annot> = pdf
        .annotations()
        .into_iter()
        .filter(|a| on.as_ref().is_none_or(|on| on.contains(&a.id)))
        .collect();
    let index = |id: (u32, u16)| list.iter().position(|a| a.id == id);
    // f32 noise such as 0.8999999761 left out.
    let round = |v: &[f32]| -> Vec<f64> {
        v.iter()
            .map(|&x| (f64::from(x) * 1000.0).round() / 1000.0)
            .collect()
    };
    if json {
        let rows: Vec<serde_json::Value> = list
            .iter()
            .enumerate()
            .map(|(i, a)| {
                serde_json::json!({
                    "index": i + 1,
                    "page": a.page + 1,
                    "type": a.kind.name(),
                    "author": a.author,
                    "modified": a.modified,
                    "contents": a.contents,
                    "subject": a.subject,
                    "color": a.color.map(|c| round(&c)),
                    "opacity": round(&[a.opacity])[0],
                    "rect": round(&a.bbox),
                    "reply_to": a.reply_to.and_then(index).map(|i| i + 1),
                    // The newest status set ("None" once taken off), null when none was.
                    "status": a.status.first().map(|s| s.state.name()),
                    "status_by": a.status.first().map(|s| &s.by),
                    "status_date": a.status.first().map(|s| &s.date),
                    "ticked_by": a.ticked_by,
                    // A file attachment's file: its name (made safe to save), its size in
                    // bytes (null when unknown), and whether the document holds it.
                    "file": a.file.as_ref().map(|f| serde_json::json!({
                        "name": f.name,
                        "size": f.size,
                        "embedded": f.embedded,
                    })),
                    "hidden": a.hidden(),
                    "locked": a.locked(),
                    "unread": a.unread,
                })
            })
            .collect();
        out!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    if list.is_empty() {
        out!("no annotations");
    }
    for (i, a) in list.iter().enumerate() {
        let mut notes = Vec::new();
        if let Some(r) = a.reply_to.and_then(index) {
            notes.push(format!("reply to #{}", r + 1));
        }
        if let Some(s) = a.status.first().filter(|s| s.state != ReviewState::None) {
            let state = s.state.name().to_lowercase();
            notes.push(match s.by.is_empty() {
                true => state,
                false => format!("{state} by {}", shown(&s.by)),
            });
        }
        if !a.ticked_by.is_empty() {
            let who: Vec<String> = a.ticked_by.iter().map(|t| shown(t)).collect();
            notes.push(format!("ticked by {}", who.join(", ")));
        }
        if let Some(f) = &a.file {
            let elsewhere = match f.embedded {
                true => "",
                false => ", not in the document",
            };
            notes.push(format!("file {}{elsewhere}", shown(&f.name)));
        }
        if a.hidden() {
            notes.push("hidden".into());
        }
        if a.locked() {
            notes.push("locked".into());
        }
        // Past the budget for reading the annotations: its author and comment weren't read.
        if a.unread {
            notes.push("too large to show".into());
        }
        let dash = |s: &str| {
            if s.is_empty() {
                "-".to_string()
            } else {
                shown(s)
            }
        };
        out!(
            "#{:<3} page {:<4} {:<10} {:<16} {:<16} {:?}{}",
            i + 1,
            a.page + 1,
            match sign_label(&a.name) {
                Some(l) if a.kind == AnnotKind::Stamp => l.to_lowercase(),
                _ => a.kind.name().to_string(),
            },
            dash(&a.author),
            dash(&a.modified),
            a.contents,
            if notes.is_empty() {
                String::new()
            } else {
                format!("  ({})", notes.join(", "))
            }
        );
    }
    Ok(())
}

/// A checkbox value given as text: on/off and the like, or the box's export value.
fn check_from_text(f: &Field, s: &str) -> Result<bool> {
    match s.to_ascii_lowercase().as_str() {
        "on" | "yes" | "true" | "1" => Ok(true),
        "off" | "no" | "false" | "0" | "" => Ok(false),
        _ if f.options.iter().any(|o| o.0 == s) => Ok(true),
        _ => bail!("\"{}\" is a checkbox: give on or off, not \"{s}\"", f.name),
    }
}

/// A field's value from `--set NAME=VALUE` text.
fn value_from_text(f: &Field, s: &str) -> Result<FieldValue> {
    Ok(match &f.kind {
        FieldKind::Text { .. } => FieldValue::Text(s.to_string()),
        FieldKind::Check => FieldValue::Check(check_from_text(f, s)?),
        FieldKind::Choice { multi: true, .. } if !s.is_empty() => {
            FieldValue::Choice(s.split('|').map(str::to_string).collect())
        }
        FieldKind::Radio | FieldKind::Choice { .. } if s.is_empty() => FieldValue::Choice(vec![]),
        FieldKind::Radio | FieldKind::Choice { .. } => FieldValue::Choice(vec![s.to_string()]),
        FieldKind::Button | FieldKind::Signature => FieldValue::None,
    })
}

/// A field's value from a JSON value, as `form list --json` prints them.
fn value_from_json(f: &Field, v: &serde_json::Value) -> Result<FieldValue> {
    use serde_json::Value;
    let text = |v: &Value| -> Result<String> {
        match v {
            Value::String(s) => Ok(s.clone()),
            Value::Number(n) => Ok(n.to_string()),
            Value::Null => Ok(String::new()),
            _ => bail!("\"{}\" takes text, not {v}", f.name),
        }
    };
    Ok(match (&f.kind, v) {
        (FieldKind::Check, Value::Bool(b)) => FieldValue::Check(*b),
        (FieldKind::Check, v) => FieldValue::Check(check_from_text(f, &text(v)?)?),
        (FieldKind::Radio | FieldKind::Choice { .. }, Value::Array(a)) => {
            FieldValue::Choice(a.iter().map(text).collect::<Result<_>>()?)
        }
        (FieldKind::Radio | FieldKind::Choice { .. }, v) => {
            let s = text(v)?;
            FieldValue::Choice(if s.is_empty() { vec![] } else { vec![s] })
        }
        (_, v) => FieldValue::Text(text(v)?),
    })
}

/// Why an XFA-only form can't be filled in or changed.
const XFA_ONLY: &str =
    "this form was made for Adobe Reader (an XFA form): its fields are built by \
                        Adobe software, so LimarePDF can't fill them in or change them; `form \
                        list` lists its answers, read only";

/// The values in a `--values` file.
enum Values {
    /// A JSON object, as `form list --json` prints them.
    Json(Vec<(String, serde_json::Value)>),
    /// Form data from another PDF app.
    Data(FormData),
    /// A sheet of rows of values (#428).
    Sheet(Sheet),
}

/// Reads a `--values` file: form data (FDF or XFDF) by what it holds, a sheet by its name
/// (.csv, .txt), or else a JSON object.
fn read_values(path: &Path) -> Result<Values> {
    let shown = display_line(&path.display().to_string(), 300);
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {shown}"))?;
    let ext = path.extension().and_then(|e| e.to_str());
    let sheet = (ext.and_then(DataFormat::from_extension)).is_some_and(DataFormat::is_sheet);
    if sheet || DataFormat::of(&bytes).is_some() {
        let read = read_data_file(&bytes, ext).with_context(|| format!("reading {shown}"))?;
        return Ok(match read {
            DataFile::Values(_, data) => Values::Data(data),
            DataFile::Sheet(_, sheet) => Values::Sheet(sheet),
        });
    }
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    if !matches!(text.trim_ascii_start().first(), Some(b'{' | b'[')) {
        bail!(
            "{shown} holds no values LimarePDF reads: --values takes a JSON object of field \
             names and values (as `limarepdf-cli form list --json` prints them), form data \
             from another PDF app (an FDF or XFDF file), or a sheet (a .csv or .txt file)"
        );
    }
    let json: serde_json::Value =
        serde_json::from_slice(text).with_context(|| format!("{shown} is not valid JSON"))?;
    let serde_json::Value::Object(map) = json else {
        bail!("{shown} must hold a JSON object of field names and values");
    };
    Ok(Values::Json(map.into_iter().collect()))
}

/// Adds what one filling did to `all`; a refusal's report too, so every problem is listed.
fn add_report(filled: Result<FillReport>, all: &mut FillReport) -> Result<()> {
    let report = match filled {
        Ok(r) => r,
        Err(e) => e.downcast::<FillRefused>()?.0,
    };
    all.filled += report.filled;
    all.kept += report.kept;
    all.same += report.same;
    all.not_found.extend(report.not_found);
    all.not_filled.extend(report.not_filled);
    // Each filling works the form out again: the last to name a field says what it holds.
    for (name, v) in report.replaced {
        all.replaced.retain(|r| r.0 != name);
        all.replaced.push((name, v));
    }
    for (name, why) in report.not_worked_out {
        all.not_worked_out.retain(|r| r.0 != name);
        all.not_worked_out.push((name, why));
    }
    Ok(())
}

/// The row of `sheet` (zero-based) `form fill` takes: `--row`'s, or the only one. Refused,
/// listing the rows, when there are several and none is chosen, and when there is none.
fn sheet_row(sheet: &Sheet, row: Option<u64>, file: &str) -> Result<usize> {
    let n = sheet.rows.len();
    if n == 0 {
        bail!("{file} holds no values: only a row of field names, or nothing");
    }
    match row {
        Some(r) if r as usize <= n => Ok(r as usize - 1),
        Some(r) if n == 1 => bail!("{file} has 1 row of values: --row takes 1, not {r}"),
        Some(r) => bail!("{file} has {n} rows of values: --row takes 1 to {n}, not {r}"),
        None if n == 1 => Ok(0),
        None => {
            // A few, to choose by; the rest counted.
            const LISTED: usize = 20;
            let mut rows = String::new();
            for i in 0..n.min(LISTED) {
                let label = sheet.label(i);
                let label = if label.is_empty() { "(empty)" } else { &label };
                rows += &format!("\n  {}: {label}", i + 1);
            }
            if n > LISTED {
                rows += &format!("\n  and {} more", n - LISTED);
            }
            bail!("{file} has {n} rows of values: choose one with --row N{rows}")
        }
    }
}

fn form_fill(
    io: &Io,
    set: &[String],
    values: &Option<PathBuf>,
    row: Option<u64>,
    partial: bool,
    flatten: bool,
) -> Result<()> {
    let mut sets = Vec::new();
    for s in set {
        let Some((name, v)) = s.split_once('=') else {
            bail!("--set takes NAME=VALUE, not \"{}\"", display_line(s, 300));
        };
        sets.push((name.to_string(), v.to_string()));
    }
    if values.is_none() && sets.is_empty() {
        bail!("nothing to fill in: give --set NAME=VALUE or --values FILE");
    }
    if values.is_none() && row.is_some() {
        bail!("--row chooses a row of a sheet given with --values");
    }
    let (mut pdf, original) = open_io(io)?;
    if pdf.xfa_only() {
        bail!("{XFA_ONLY}");
    }
    // A field --set names takes that value, not the file's.
    let overridden = |name: &str| sets.iter().any(|s| s.0 == name);
    let mut report = FillReport::default();
    if let Some(path) = values {
        not_an_input(&[path], &io.output)?;
        let file = display_line(&path.display().to_string(), 300);
        let values = read_values(path)?;
        if row.is_some() && !matches!(values, Values::Sheet(_)) {
            bail!("--row chooses a row of a sheet (a .csv or .txt file); {file} isn't one");
        }
        let filled = match values {
            Values::Json(mut map) => {
                map.retain(|(name, _)| !overridden(name));
                let convert = |f: &Field, v: &serde_json::Value| {
                    value_from_json(f, v).map_err(|e| format!("{e:#}"))
                };
                // Data, as the other files are: taken without the fields' typing checks.
                pdf.import_fields_with(&map, convert, partial)
            }
            Values::Data(mut data) => {
                for said in data.left_out.sentences() {
                    eprintln!("note: {file}: {said}");
                }
                data.values.retain(|(name, _)| !overridden(name));
                data.unreadable.retain(|(name, _)| !overridden(name));
                pdf.import_form_data(&data, partial)
            }
            Values::Sheet(sheet) => {
                let mut data = pdf.sheet_row(&sheet, sheet_row(&sheet, row, &file)?);
                data.values.retain(|(name, _)| !overridden(name));
                data.unreadable.retain(|(name, _)| !overridden(name));
                pdf.import_form_data(&data, partial)
            }
        };
        add_report(filled, &mut report)?;
    }
    if !sets.is_empty() {
        let convert = |f: &Field, v: &String| value_from_text(f, v).map_err(|e| format!("{e:#}"));
        add_report(pdf.fill_fields_with(&sets, convert, partial), &mut report)?;
    }
    let problems = report.problems();
    let list =
        |problems: &[String]| -> String { problems.iter().map(|p| format!("\n  - {p}")).collect() };
    if !problems.is_empty() {
        let (count, were) = match problems.len() {
            1 => ("1 value".to_string(), "wasn't"),
            n => (format!("{n} values"), "weren't"),
        };
        if !partial {
            bail!(
                "{count} couldn't be filled in:{}\nNothing was written. Add --partial to fill in \
                 those that can be.",
                list(&problems)
            );
        }
        eprintln!("warning: {count} {were} filled in:{}", list(&problems));
    }
    // Values given to fields the form works out, as they are now.
    let fields = pdf.form_fields();
    for (name, _) in &report.replaced {
        let now = match fields.iter().find(|f| f.name == *name).map(|f| &f.value) {
            Some(FieldValue::Text(t)) => t.as_str(),
            _ => "",
        };
        eprintln!(
            "warning: the form works out \"{}\" from other fields, so the value given for it \
             was replaced: it holds \"{}\"",
            display_line(name, 300),
            display_line(now, 300)
        );
    }
    for (name, why) in &report.not_worked_out {
        eprintln!(
            "note: LimarePDF can't work out \"{}\": {}",
            display_line(name, 300),
            why.said()
        );
    }
    if flatten {
        pdf.flatten_form(None)?;
    }
    save_edited(io, &mut pdf, &original, false)?;
    out!(
        "filled {} field(s){}{}{}; wrote {}",
        report.filled,
        if flatten {
            " and flattened the form"
        } else {
            ""
        },
        if report.kept > 0 {
            format!("; left {} read-only field(s) as they were", report.kept)
        } else {
            String::new()
        },
        if report.same > 0 {
            format!(
                "; left {} field(s) as they were, holding already what they were given",
                report.same
            )
        } else {
            String::new()
        },
        io.output.display()
    );
    Ok(())
}

/// `form export`: the form's values written as form data.
fn form_export(
    input: &Path,
    output: &Path,
    format: Option<DataFormatArg>,
    password: &Option<String>,
) -> Result<()> {
    not_an_input(&[input], output)?;
    let by_name = (output.extension().and_then(|e| e.to_str())).and_then(|e| {
        match e.eq_ignore_ascii_case("json") {
            true => Some(None),
            false => DataFormat::from_extension(e).map(Some),
        }
    });
    // `None`: JSON.
    let format = match (format, by_name) {
        (Some(DataFormatArg::Fdf), _) => Some(DataFormat::Fdf),
        (Some(DataFormatArg::Xfdf), _) => Some(DataFormat::Xfdf),
        (Some(DataFormatArg::Csv), _) => Some(DataFormat::Csv),
        (Some(DataFormatArg::Text), _) => Some(DataFormat::Text),
        (Some(DataFormatArg::Json), _) => None,
        (None, Some(f)) => f,
        (None, None) => bail!(
            "give --format fdf, xfdf, csv, text or json, or an output file name ending in .fdf, \
             .xfdf, .csv, .txt or .json"
        ),
    };
    let pdf = open(input, password)?;
    let written = |bytes: &[u8]| {
        saved(
            limarepdf_core::write_file(output, bytes)
                .with_context(|| format!("writing {}", output.display())),
        )
    };
    if pdf.xfa_only() {
        if format.is_some() {
            bail!(
                "this form was made for Adobe Reader (an XFA form): its answers can be exported \
                 only as JSON (--format json, or an output file name ending in .json)"
            );
        }
        // As a data file holds them: no password's.
        let got = xfa_answers(&pdf)?;
        let rows: Vec<_> = (got.answers.iter())
            .filter(|a| a.kind != XfaKind::Password)
            .map(|a| (a.name.clone(), xfa_json(a)))
            .collect();
        let n = rows.len();
        written(json_object(rows).as_bytes())?;
        out!("exported {n} answer(s) as JSON to {}", output.display());
        return Ok(());
    }
    if pdf.form_fields().is_empty() {
        bail!(
            "{} has no form fields",
            display_line(&input.display().to_string(), 300)
        );
    }
    let Some(format) = format else {
        // As a data file holds them: no password field's.
        let fields = pdf.form_fields();
        let rows = (fields.iter())
            .filter(|f| !matches!(f.kind, FieldKind::Text { password: true, .. }))
            .filter_map(|f| Some((f.name.clone(), json_value(f)?)));
        let rows: Vec<_> = rows.collect();
        let n = rows.len();
        written(json_object(rows).as_bytes())?;
        out!(
            "exported {n} field value(s) as JSON to {}",
            output.display()
        );
        return Ok(());
    };
    // The file's name alone, as other apps look for it beside the data.
    let name = input.file_name().map(|n| n.to_string_lossy().into_owned());
    let data = pdf.form_data(name.as_deref())?;
    let data_file = write_form_data(&data, format)?;
    written(&data_file.bytes)?;
    for (name, why) in &data_file.left_out {
        eprintln!(
            "warning: \"{}\" was left out: {why}",
            display_line(name, 300)
        );
    }
    out!(
        "exported {} field value(s) as {} to {}",
        data.values.len() - data_file.left_out.len(),
        format.name(),
        output.display()
    );
    Ok(())
}

/// `form gather`: the values of filled-in forms gathered into one sheet, a row each (#428),
/// encrypted ones opened with `password`. Files left out are listed; nothing is written when
/// none was gathered.
fn form_gather(
    inputs: &[PathBuf],
    output: &Path,
    append: bool,
    password: Option<&str>,
) -> Result<()> {
    not_an_input(inputs, output)?;
    let shown = display_line(&output.display().to_string(), 300);
    let gathering = match append && std::fs::symlink_metadata(output).is_ok() {
        true => Gathering::onto(output),
        false => Gathering::new(output),
    };
    let mut g = gathering?;
    for input in inputs {
        g.add_file(input, password);
    }
    let done = saved(g.write().with_context(|| format!("writing {shown}")))?;
    for (name, why) in &done.left_out {
        eprintln!("warning: {} was left out: {why}", display_line(name, 300));
    }
    if !done.written {
        bail!("no form's values were gathered, so {shown} wasn't written");
    }
    out!(
        "gathered {} form(s) into {shown}, which holds {} row(s)",
        done.added,
        done.rows
    );
    Ok(())
}

/// A field's kind for `form list`.
fn kind_name(k: &FieldKind) -> String {
    match k {
        FieldKind::Text {
            multiline,
            password,
            comb,
            max_len,
            ..
        } => {
            let mut s = String::from("text");
            for (on, what) in [
                (*multiline, "multiline"),
                (*password, "password"),
                (*comb, "comb"),
            ] {
                if on {
                    s += &format!(" {what}");
                }
            }
            if let Some(n) = max_len {
                s += &format!(" max {n}");
            }
            s
        }
        FieldKind::Check => "checkbox".into(),
        FieldKind::Radio => "radio".into(),
        FieldKind::Choice {
            combo,
            editable,
            multi,
            ..
        } => match (combo, editable, multi) {
            (true, true, _) => "combo editable".into(),
            (true, false, _) => "combo".into(),
            (false, _, true) => "list multi".into(),
            (false, _, false) => "list".into(),
        },
        FieldKind::Button => "button".into(),
        FieldKind::Signature => "signature".into(),
    }
}

/// Text from the file as one line of a listing: escape codes, bidi controls and line breaks
/// can't reach the terminal ([`display_line`]), and nothing is cut. JSON output stays exact.
fn shown(s: &str) -> String {
    display_line(s, usize::MAX)
}

/// A field's value as JSON: a string for text and single choices, true or false for
/// checkboxes, an array for multi-select lists, null when nothing is chosen. `None` for
/// fields without a value (push buttons and signatures).
fn json_value(f: &Field) -> Option<serde_json::Value> {
    use serde_json::Value;
    Some(match &f.value {
        FieldValue::Text(t) => Value::String(t.clone()),
        FieldValue::Check(on) => Value::Bool(*on),
        FieldValue::Choice(c) if matches!(f.kind, FieldKind::Choice { multi: true, .. }) => {
            Value::Array(c.iter().cloned().map(Value::String).collect())
        }
        FieldValue::Choice(c) => c.first().cloned().map_or(Value::Null, Value::String),
        FieldValue::None => return None,
    })
}

/// Values by name as a JSON object, in the order given: written by hand to keep it, as
/// serde_json's map would sort the names.
fn json_object(rows: impl IntoIterator<Item = (String, serde_json::Value)>) -> String {
    let rows: Vec<String> = (rows.into_iter())
        .map(|(name, v)| format!("  {}: {v}", serde_json::Value::from(name)))
        .collect();
    if rows.is_empty() {
        "{}".into()
    } else {
        format!("{{\n{}\n}}", rows.join(",\n"))
    }
}

/// An XFA-only form's answer as JSON, as an ordinary field's ([`json_value`]): a string for
/// text, numbers and dates as the form's data holds them, true or false for a checkbox, a
/// string or null for a choice.
fn xfa_json(a: &XfaAnswer) -> serde_json::Value {
    use serde_json::Value;
    match &a.value {
        FieldValue::Text(t) => Value::String(t.clone()),
        FieldValue::Check(on) => Value::Bool(*on),
        FieldValue::Choice(c) => c.first().cloned().map_or(Value::Null, Value::String),
        FieldValue::None => Value::Null,
    }
}

/// An XFA-only form's answers, saying on stderr when some were left out.
fn xfa_answers(pdf: &Pdf) -> Result<XfaAnswers> {
    let got = pdf.xfa_answers().map_err(|why| {
        anyhow!(
            "this form was made for Adobe Reader (an XFA form), and its answers can't be read: \
             {why}"
        )
    })?;
    if got.cut {
        eprintln!(
            "note: the form holds more answers than LimarePDF lists; only the first {} are given",
            got.answers.len()
        );
    }
    Ok(got)
}

/// An XFA-only form's answers, listed as `form list` lists fields: the name, the kind, the
/// value as the form shows it, and the question.
fn xfa_list(pdf: &Pdf, json: bool) -> Result<()> {
    let got = xfa_answers(pdf)?;
    if json {
        let rows = (got.answers.iter()).map(|a| (a.name.clone(), xfa_json(a)));
        out!("{}", json_object(rows));
        return Ok(());
    }
    eprintln!(
        "note: this form was made for Adobe Reader (an XFA form): its answers are listed from \
         its data, read only; only Adobe software can show it or fill it in"
    );
    if got.answers.is_empty() {
        out!("no answers");
    }
    for a in &got.answers {
        let value = match (&a.value, a.kind) {
            (FieldValue::Check(on), _) => if *on { "on" } else { "off" }.into(),
            (FieldValue::Choice(c), _) if c.is_empty() => "-".into(),
            _ => format!("{:?}", a.shown),
        };
        let mut notes = vec![format!("{:?}", a.question)];
        if a.calculated {
            notes.push("worked out by the form".into());
        }
        if a.unbound {
            notes.push("kept by Adobe Reader outside the form's data".into());
        }
        out!(
            "{} [{}] = {} ({})",
            shown(&a.name),
            a.kind.name(),
            value,
            notes.join(", ")
        );
    }
    Ok(())
}

fn form_list(input: &Path, json: bool, password: &Option<String>) -> Result<()> {
    let pdf = open(input, password)?;
    if pdf.xfa_only() {
        return xfa_list(&pdf, json);
    }
    let fields = pdf.form_fields();
    if !json && pdf.has_xfa() {
        eprintln!(
            "note: the form also has an XFA part, for Adobe Reader; values filled in are \
             written into it too"
        );
    }
    if json {
        let rows = (fields.iter()).filter_map(|f| Some((f.name.clone(), json_value(f)?)));
        out!("{}", json_object(rows));
        return Ok(());
    }
    if fields.is_empty() {
        out!("no form fields");
    }
    for f in &fields {
        let value = match &f.value {
            FieldValue::Text(t) => format!("{t:?}"),
            FieldValue::Check(on) => if *on { "on" } else { "off" }.into(),
            FieldValue::Choice(c) => format!("{c:?}"),
            FieldValue::None => "-".into(),
        };
        let mut pages: Vec<usize> = f.widgets.iter().map(|w| w.page + 1).collect();
        pages.sort_unstable();
        pages.dedup();
        let pages = match pages.as_slice() {
            [] => "no page".into(),
            [p] => format!("page {p}"),
            _ => format!(
                "pages {}",
                pages
                    .iter()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        };
        let mut notes = vec![pages];
        if f.required {
            notes.push("required".into());
        }
        if f.read_only {
            notes.push("read-only".into());
        }
        if !f.options.is_empty() {
            let opts: Vec<&str> = f.options.iter().map(|o| o.0.as_str()).collect();
            notes.push(format!("options {opts:?}"));
        }
        out!(
            "{} [{}] = {} ({})",
            shown(&f.name),
            kind_name(&f.kind),
            value,
            notes.join(", ")
        );
    }
    Ok(())
}

fn open(p: &Path, pw: &Option<String>) -> Result<Pdf> {
    Pdf::open(p, password_for(pw)).map(|pdf| note_repaired(p, pdf))
}

/// Says on stderr when `pdf`, read from `p`, was damaged and repaired to read it, or when
/// other PDF apps may show it differently.
fn note_repaired(p: &Path, pdf: Pdf) -> Pdf {
    let name = || display_line(&p.display().to_string(), 300);
    if pdf.repaired() {
        eprintln!(
            "note: {} is damaged; LimarePDF repaired it to read it, and some content may be \
             missing",
            name()
        );
    } else if pdf.differs().is_some() {
        eprintln!(
            "note: {} isn't put together quite as the PDF format asks, so other PDF apps may \
             show it differently from LimarePDF",
            name()
        );
    }
    pdf
}

/// What recognising text, or removing recognised text, did to each page, or to each of the
/// `areas` asked (as PAGE:X,Y,W,H) when there are any.
fn print_ocr(done: &[(usize, OcrResult)], areas: &[String]) -> Result<()> {
    let mut any_tilted = false;
    for (n, (i, r)) in done.iter().enumerate() {
        let page = match areas.get(n).and_then(|a| a.split_once(':')) {
            Some((_, rect)) => format!("{}, area {}", i + 1, rect.trim()),
            None => (i + 1).to_string(),
        };
        match r {
            OcrResult::Added {
                lines,
                words,
                uncertain,
                turned,
                tilted,
            } => {
                let turned = match turned {
                    0 => "",
                    180 => "turned upright (it was upside down), ",
                    _ => "turned upright (it was on its side), ",
                };
                let tilt = tilted
                    .map(|a| format!("tilted {:.1}°, ", a.abs()))
                    .unwrap_or_default();
                any_tilted |= tilted.is_some();
                let unsure = match uncertain {
                    0 => String::new(),
                    n => format!(", {n} uncertain"),
                };
                out!("page {page}: {turned}{tilt}{lines} lines, {words} words{unsure}")
            }
            OcrResult::Removed { lines } => out!("page {page}: {lines} lines removed"),
            OcrResult::Converted {
                lines,
                fonts,
                left,
                tilt,
                unchecked,
            } => {
                let fonts: Vec<&str> = fonts.iter().map(String::as_str).collect();
                let turned = match tilt {
                    Some(Tilt::Straightened(a)) => format!("straightened {:.1}°, ", a.abs()),
                    _ => String::new(),
                };
                match fonts.is_empty() {
                    true => out!("page {page}: {turned}{lines} lines made editable"),
                    false => out!(
                        "page {page}: {turned}{lines} lines made editable, in {}",
                        short_list(&fonts)
                    ),
                }
                if let Some(Tilt::Left(a, why)) = tilt {
                    let a = a.abs();
                    out!("page {page}: tilted {a:.1}°, not straightened: {why}");
                }
                for (text, why) in left {
                    out!("page {page}: left recognised: {text:?}: {why}");
                }
                if *unchecked > 0 {
                    out!("page {page}: {unchecked} uncertain words written as read, not checked");
                }
            }
            OcrResult::Skipped(why) => out!("page {page}: skipped: {why}"),
        }
    }
    if any_tilted {
        eprintln!(
            "note: a tilted page stays tilted, and its text is written level, so a word found \
             near the side of the page is highlighted a little off it; to straighten the page, \
             remove its text (remove-ocr), optimise it (optimize-scans), then recognise it again"
        );
    }
    Ok(())
}

/// The properties and dates `info` and `metadata list` show, each with its label.
fn metadata_lines(m: &Metadata) -> Vec<(&'static str, String)> {
    let i = &m.info;
    let mut lines = Vec::new();
    for (k, v) in [
        ("title", &i.title),
        ("author", &i.author),
        ("subject", &i.subject),
        ("keywords", &i.keywords),
        ("creator", &i.creator),
        ("producer", &i.producer),
    ] {
        if let Some(v) = v {
            lines.push((k, shown(v)));
        }
    }
    for (k, d) in [("created", &m.created), ("modified", &m.modified)] {
        if let Some(d) = d {
            lines.push((k, metadata::shown_date(d).unwrap_or_else(|| shown(d))));
        }
    }
    lines
}

/// Says on stderr when the document's XMP can't be read: what is shown and changed is then
/// the document information alone.
fn unreadable_note(m: &Metadata) {
    if let Some(why) = &m.unreadable {
        eprintln!(
            "note: LimarePDF can't read the document's XMP metadata ({}), so it shows and \
             changes the document information alone, and leaves the XMP as it is",
            display_line(why, 300)
        );
    }
}

/// The namespace, prefix and name of field `key` (`PREFIX:NAME`), refused when the field
/// is shown as something else.
fn field_key(m: &Metadata, key: &str) -> Result<(String, String, String)> {
    let shown_key = display_line(key, 160);
    let Some((prefix, name)) = key.split_once(':') else {
        bail!("{shown_key}: give a field as PREFIX:NAME, such as xmpRights:WebStatement");
    };
    let Some(ns) = m.namespace(prefix) else {
        let known: Vec<&str> = metadata::KNOWN.iter().map(|(_, p, _)| *p).collect();
        bail!(
            "{shown_key}: LimarePDF doesn't know the prefix {}; use one of {}, or one the \
             document's fields are written with (see `limarepdf-cli metadata list`)",
            display_line(prefix, 80),
            known.join(", ")
        );
    };
    if ns == metadata::PDFX {
        bail!("{shown_key} is a custom property: give it with --custom or --remove-custom");
    }
    if metadata::shown_elsewhere(&ns, name) {
        bail!(
            "{shown_key} is one of the document's own properties or dates: give the \
             properties with `limarepdf-cli set-info`; the dates are set as the document is \
             saved"
        );
    }
    Ok((ns, prefix.to_string(), name.to_string()))
}

/// `metadata`'s commands (#255).
fn run_metadata(cmd: MetadataCmd) -> Result<()> {
    match cmd {
        MetadataCmd::List {
            input,
            password,
            json,
        } => {
            let p = open(&input, &password)?;
            let m = p.metadata();
            unreadable_note(&m);
            if json {
                let i = &m.info;
                let custom: Vec<serde_json::Value> = (m.custom.iter())
                    .map(|(name, value)| serde_json::json!({ "name": name, "value": value }))
                    .collect();
                let fields: Vec<serde_json::Value> = (m.fields.iter())
                    .map(|f| {
                        serde_json::json!({
                            "field": f.label(),
                            "namespace": f.ns,
                            "group": f.group(),
                            "value": f.value.shown(),
                            // A structure, kept as written: it can only be removed.
                            "editable": f.value.editable(),
                        })
                    })
                    .collect();
                let all = serde_json::json!({
                    "title": i.title,
                    "author": i.author,
                    "subject": i.subject,
                    "keywords": i.keywords,
                    "creator": i.creator,
                    "producer": i.producer,
                    // PDF dates, as written: D:20261227101530-05'00'.
                    "created": m.created,
                    "modified": m.modified,
                    "custom": custom,
                    "fields": fields,
                    "xmp_unreadable": m.unreadable,
                });
                out!("{}", serde_json::to_string_pretty(&all)?);
                return Ok(());
            }
            let lines = metadata_lines(&m);
            for (k, v) in &lines {
                out!("{k}: {v}");
            }
            if !m.custom.is_empty() {
                out!("custom properties:");
                for (name, value) in &m.custom {
                    out!("  {}: {}", shown(name), shown(value));
                }
            }
            let mut groups: Vec<String> = Vec::new();
            for f in &m.fields {
                if !groups.contains(&f.group()) {
                    groups.push(f.group());
                }
            }
            for g in &groups {
                out!("{}:", shown(g));
                for f in m.fields.iter().filter(|f| &f.group() == g) {
                    let kept = if f.value.editable() {
                        ""
                    } else {
                        " (kept as written)"
                    };
                    out!("  {}: {}{kept}", shown(&f.label()), shown(&f.value.shown()));
                }
            }
            if lines.is_empty() && m.custom.is_empty() && m.fields.is_empty() {
                out!("no metadata");
            }
        }
        MetadataCmd::Set {
            io,
            custom,
            remove_custom,
            field,
            remove_field,
        } => {
            if custom.is_empty()
                && remove_custom.is_empty()
                && field.is_empty()
                && remove_field.is_empty()
            {
                bail!(
                    "nothing to change: give --custom, --remove-custom, --field or --remove-field"
                );
            }
            run_edit(&io, |p| {
                let mut m = p.metadata();
                unreadable_note(&m);
                if m.unreadable.is_some() && !(field.is_empty() && remove_field.is_empty()) {
                    bail!(
                        "LimarePDF can't read the document's XMP metadata, so it can't change \
                         its fields. Nothing was written."
                    );
                }
                for name in &remove_custom {
                    let before = m.custom.len();
                    m.custom.retain(|(n, _)| n != name);
                    if m.custom.len() == before {
                        bail!(
                            "the document has no custom property \"{}\". Nothing was written.",
                            display_line(name, 160)
                        );
                    }
                }
                for c in &custom {
                    let Some((name, value)) = c.split_once('=') else {
                        bail!("--custom {}: give NAME=VALUE", display_line(c, 160));
                    };
                    match m.custom.iter_mut().find(|(n, _)| n == name) {
                        Some((_, v)) => *v = value.to_string(),
                        None => m.custom.push((name.to_string(), value.to_string())),
                    }
                }
                for key in &remove_field {
                    let (ns, _, name) = field_key(&m, key)?;
                    let before = m.fields.len();
                    m.fields.retain(|f| (&f.ns, &f.name) != (&ns, &name));
                    if m.fields.len() == before {
                        bail!(
                            "the document's XMP has no field {}. Nothing was written.",
                            display_line(key, 160)
                        );
                    }
                }
                for f in &field {
                    let Some((key, value)) = f.split_once('=') else {
                        bail!("--field {}: give PREFIX:NAME=VALUE", display_line(f, 160));
                    };
                    let (ns, prefix, name) = field_key(&m, key)?;
                    match m
                        .fields
                        .iter_mut()
                        .find(|f| (&f.ns, &f.name) == (&ns, &name))
                    {
                        Some(f) if !f.value.editable() => bail!(
                            "{} is a structure, kept as it is written: it can only be removed. \
                             Nothing was written.",
                            display_line(key, 160)
                        ),
                        Some(f) => f.value = f.value.with_shown(value),
                        None => m.fields.push(metadata::Field {
                            value: metadata::value_for(&ns, &name, value),
                            ns,
                            prefix,
                            name,
                        }),
                    }
                }
                p.set_metadata(&m)
            })?;
        }
        MetadataCmd::SaveTemplate {
            input,
            output,
            password,
        } => {
            not_an_input(&[&input], &output)?;
            let p = open(&input, &password)?;
            let m = p.metadata();
            unreadable_note(&m);
            let t = p.template_of(&m);
            if t.is_empty() {
                bail!(
                    "{} has nothing a template holds (an author, subject, keywords, custom \
                     properties or other fields). Nothing was written.",
                    display_line(&input.display().to_string(), 300)
                );
            }
            saved(limarepdf_core::write_file(&output, &t.to_xmp()))?;
            out!("wrote {}", output.display());
        }
        MetadataCmd::ApplyTemplate { io, template } => {
            not_an_input(&[&io.input, &template], &io.output)?;
            let name = display_line(&template.display().to_string(), 300);
            let size = std::fs::metadata(&template)
                .with_context(|| format!("reading {name}"))?
                .len();
            if size > metadata::MAX_XMP as u64 {
                bail!(
                    "{name} is too large to be a template: LimarePDF reads up to {} MiB",
                    metadata::MAX_XMP >> 20
                );
            }
            let bytes = std::fs::read(&template).with_context(|| format!("reading {name}"))?;
            let t = metadata::Template::read(&bytes).with_context(|| format!("reading {name}"))?;
            if t.is_empty() {
                bail!("{name} holds nothing a template puts on a document. Nothing was written.");
            }
            run_edit(&io, |p| {
                let mut m = p.metadata();
                unreadable_note(&m);
                m.take_template(&t);
                p.set_metadata(&m)
            })?;
        }
    }
    Ok(())
}

fn run_edit(io: &Io, f: impl FnOnce(&mut Pdf) -> Result<()>) -> Result<()> {
    let (mut pdf, original) = open_io(io)?;
    f(&mut pdf)?;
    save_edited(io, &mut pdf, &original, false)?;
    out!("wrote {}", io.output.display());
    Ok(())
}

/// Opens `io.input`, with its bytes for [`save_edited`].
fn open_io(io: &Io) -> Result<(Pdf, Vec<u8>)> {
    not_an_input(&[&io.input], &io.output)?;
    let bytes =
        std::fs::read(&io.input).with_context(|| format!("reading {}", io.input.display()))?;
    let pdf = Pdf::from_bytes(&bytes, password_for(&io.password))?;
    Ok((note_repaired(&io.input, pdf), bytes))
}

/// Writes `pdf`, edited from `original` (the input's bytes), to `io.output`. A digitally
/// signed input keeps its signatures: the edits are added after what was signed (see
/// docs/signatures-in-depth.md). That is refused when the signatures don't allow the edits, unless
/// `--accept-disallowed`, and when the edits can't be added that way, unless
/// `--break-signatures` (the whole file is written, and the signatures break). `removes`
/// marks edits that remove information for good, which the signed version would still
/// hold: those always need the whole file written. Once written, a note says why the edits
/// took a hybrid form's XFA part away, when they did (#236).
fn save_edited(io: &Io, pdf: &mut Pdf, original: &[u8], removes: bool) -> Result<()> {
    write_edited(io, pdf, original, removes)?;
    if let Some(why) = pdf.xfa_removed() {
        eprintln!("note: the form's XFA part, for Adobe Reader, was removed, as {why}");
    }
    Ok(())
}

/// [`save_edited`]'s writing.
fn write_edited(io: &Io, pdf: &mut Pdf, original: &[u8], removes: bool) -> Result<()> {
    // When it was changed, in both copies of its metadata (#255).
    pdf.stamp_modified()?;
    if Pdf::from_bytes(original, password_for(&io.password))?.signature_count() == 0 {
        return saved(pdf.save(&io.output));
    }
    let input = display_line(&io.input.display().to_string(), 300);
    let appended = if removes {
        Err(anyhow!(
            "these changes remove information for good, and the version that was signed would \
             still hold it"
        ))
    } else {
        limarepdf_core::append_edits(original, pdf, password_for(&io.password))
    };
    match appended {
        Ok(a) => {
            if let Some(d) = &a.disallowed {
                let mut list = String::new();
                for (who, what) in &d.signers {
                    let what: Vec<String> = what.iter().map(|w| display_line(w, 160)).collect();
                    list.push_str(&format!(
                        "\n  - {}: {}",
                        display_line(who, 80),
                        what.join("; ")
                    ));
                }
                if !io.accept_disallowed {
                    bail!(
                        "{input} is digitally signed, and its signatures don't allow these \
                         changes; anyone who checks them would be told:{list}\nNothing was \
                         written. Add --accept-disallowed to save anyway (the signatures stay \
                         valid for what was signed, and report the changes)."
                    );
                }
                eprintln!("warning: the signatures will report changes they don't allow:{list}");
            }
            saved(limarepdf_core::write_file(&io.output, &a.bytes))?;
            if a.bytes.len() > original.len() {
                eprintln!(
                    "note: the changes were added after what was signed, so the signatures stay"
                );
            }
        }
        Err(e) => {
            if !io.break_signatures {
                bail!(
                    "{input} is digitally signed, and LimarePDF can't add these changes after what was \
                     signed: {}. Nothing was written. Add --break-signatures to write the whole \
                     file anyway, which breaks the signatures.",
                    display_line(&format!("{e:#}"), 300)
                );
            }
            saved(pdf.save(&io.output))?;
            // As every command writes it, but a signed input's changes added after it.
            let unprotected = if pdf.encrypted() {
                ", and it has no password"
            } else {
                ""
            };
            eprintln!(
                "warning: the whole file was written, so the signatures in {} are broken{unprotected}",
                display_line(&io.output.display().to_string(), 300)
            );
        }
    }
    Ok(())
}

/// Areas grouped by page, in page order.
fn by_page(marks: &[(usize, [f32; 4])]) -> std::collections::BTreeMap<usize, Vec<[f32; 4]>> {
    let mut out: std::collections::BTreeMap<usize, Vec<[f32; 4]>> = Default::default();
    for &(p, b) in marks {
        out.entry(p).or_default().push(b);
    }
    out
}

/// An `--area` given as PAGE:X,Y,W,H: its page's index and its box from the page's top left
/// as shown, in points.
fn parse_area(a: &str) -> Result<(usize, [f32; 4])> {
    let bad = || format!("--area {a:?} should be PAGE:X,Y,W,H");
    let (page, rect) = a.split_once(':').with_context(bad)?;
    let page: usize = page.trim().parse().with_context(bad)?;
    let v: Vec<f32> = rect
        .split(',')
        .map(finite)
        .collect::<Result<_, _>>()
        .with_context(bad)?;
    let finite = v.iter().all(|x| x.is_finite());
    if page == 0 || v.len() != 4 || !finite || v[2] <= 0.0 || v[3] <= 0.0 {
        bail!("{}", bad());
    }
    Ok((page - 1, [v[0], v[1], v[0] + v[2], v[1] + v[3]]))
}

/// `limarepdf-cli redact`: the file is written only when the check afterwards finds nothing left
/// under the marks.
/// What `redact` takes out: its `--area`s, its `--text`s, and what fits the patterns of its
/// `--pattern`, `--shape` and `--regex`.
struct Found<'a> {
    areas: &'a [String],
    texts: &'a [String],
    forms: Vec<Pattern>,
}

/// The look `redact`'s options ask for (#253). The core checks what it can only check
/// against the text (its length, and whether the font has its characters).
fn redact_look(a: &LookArgs) -> Result<RedactLook> {
    let mut look = RedactLook::default();
    if let Some(fill) = &a.fill {
        look.fill = match fill.trim().eq_ignore_ascii_case("none") {
            true => None,
            false => Some(parse_rgb(fill)?),
        };
    }
    let Some(text) = &a.overlay else {
        return Ok(look);
    };
    look.text = text.clone();
    if let Some(font) = &a.font {
        look.font.family = font_family(font)?;
    }
    // An installed family without the face asked for is written in its nearest.
    (look.font.bold, look.font.italic) = match look.font.typeface() {
        Some(t) => t.nearest(a.bold, a.italic),
        None => (a.bold, a.italic),
    };
    match a.size.as_deref().map(str::trim) {
        None => {}
        Some(s) if s.eq_ignore_ascii_case("fit") => look.fit = true,
        Some(s) => {
            let size = s.parse::<f32>().ok().filter(|v| v.is_finite());
            let why = || format!("--size takes a number of points or fit, not {s:?}");
            (look.size, look.fit) = (size.with_context(why)?, false);
        }
    }
    if let Some(c) = &a.text_colour {
        look.color = parse_rgb(c)?;
    }
    look.align = match a.align {
        None => look.align,
        Some(AlignArg::Left) => Align::Left,
        Some(AlignArg::Centre) => Align::Centre,
        Some(AlignArg::Right) => Align::Right,
    };
    look.repeat = a.repeat;
    Ok(look)
}

/// A colour named or given as #RRGGBB.
fn parse_rgb(s: &str) -> Result<[f32; 3]> {
    let s = s.trim();
    let named = match s.to_ascii_lowercase().as_str() {
        "black" => Some([0.0; 3]),
        "white" => Some([1.0; 3]),
        "grey" | "gray" => Some([0.5; 3]),
        "red" => Some([1.0, 0.0, 0.0]),
        "green" => Some([0.0, 0.5, 0.0]),
        "blue" => Some([0.0, 0.0, 1.0]),
        "yellow" => Some([1.0, 1.0, 0.0]),
        _ => None,
    };
    let hex = s.strip_prefix('#').unwrap_or(s);
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    let rgb = (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| [byte(0), byte(2), byte(4)])
        .and_then(|[r, g, b]| Some([r?, g?, b?].map(|v| f32::from(v) / 255.0)));
    let names = "black, white, grey, red, green, blue, yellow or #RRGGBB";
    named
        .or(rgb)
        .with_context(|| format!("no colour called {s:?}: give {names}"))
}

/// The family `name` names, in capitals or not: Helvetica, Times, Courier, or an installed
/// family (whose fonts are read only then).
fn font_family(name: &str) -> Result<limarepdf_core::Family> {
    use limarepdf_core::Family;
    let name = name.trim();
    let standard = [Family::Helvetica, Family::Times, Family::Courier];
    let named = |&family: &Family| {
        let f = limarepdf_core::FontChoice {
            family,
            ..Default::default()
        };
        f.family_name().eq_ignore_ascii_case(name)
    };
    if let Some(f) = standard.into_iter().find(named) {
        return Ok(f);
    }
    let mut installed = limarepdf_core::typefaces().into_iter();
    let found = installed.find(|(_, t)| t.name.eq_ignore_ascii_case(name));
    found.map(|(n, _)| Family::Installed(n)).with_context(|| {
        format!("no font called {name:?}: give Helvetica, Times, Courier or an installed family")
    })
}

/// The patterns of `redact`'s `--pattern`, `--shape` and `--regex` (#254), each checked.
fn redact_patterns(
    kinds: &[String],
    shapes: &[String],
    regexes: &[String],
) -> Result<Vec<Pattern>> {
    let mut out = Vec::new();
    for k in kinds {
        let [first @ .., last] = PatternKind::ALL.map(PatternKind::key);
        let keys = format!("{} or {last}", first.join(", "));
        let kind = PatternKind::from_key(k);
        out.push(Pattern::Kind(kind.with_context(|| {
            format!("no pattern called {k:?}: give {keys}")
        })?));
    }
    for s in shapes {
        out.push(Pattern::shape(s).with_context(|| format!("--shape {s:?}"))?);
    }
    for r in regexes {
        out.push(Pattern::regex(r).with_context(|| format!("--regex {r:?}"))?);
    }
    Ok(out)
}

/// Warn of `pdf`'s pages that are scans without text, if any: a text or a pattern finds
/// nothing on them until their text is recognised.
fn warn_scans(pdf: &Pdf) {
    let scans = pdf.scans_without_text();
    let said = match scans.as_slice() {
        [] => return,
        [p] => format!(
            "page {} is a scan without text, so nothing on it is found: recognise its text \
             first (limarepdf-cli ocr)",
            p + 1
        ),
        _ => format!(
            "pages {} are scans without text, so nothing on them is found: recognise their \
             text first (limarepdf-cli ocr)",
            format_page_range(&scans)
        ),
    };
    eprintln!("{said}");
}

fn redact(
    io: &Io,
    found: Found,
    look: &RedactLook,
    mark_only: bool,
    apply: bool,
    json: bool,
) -> Result<()> {
    let (mut pdf, original) = open_io(io)?;
    let mut marks = (found.areas.iter())
        .map(|a| parse_area(a))
        .collect::<Result<Vec<_>>>()?;
    let by_text = !found.texts.is_empty() || !found.forms.is_empty();
    for t in found.texts {
        let found = pdf.find_redaction_marks(t)?;
        if found.is_empty() {
            eprintln!("not found: {t:?}");
        }
        marks.extend(found);
    }
    if !found.forms.is_empty() {
        let fits = pdf.find_redaction_marks_of(&Query::patterns(found.forms))?;
        if fits.is_empty() {
            eprintln!("not found: no text fits the patterns");
        }
        marks.extend(fits);
    }
    if by_text {
        warn_scans(&pdf);
    }
    if mark_only {
        if marks.is_empty() {
            bail!("nothing to mark; the file was not written");
        }
        for (p, boxes) in by_page(&marks) {
            pdf.add_redaction_mark_looking(p, &boxes, look, "")?;
            out!("page {}: marked {} areas", p + 1, boxes.len());
        }
        save_edited(io, &mut pdf, &original, false)?;
        out!("nothing was removed yet; apply the marks with --apply");
        out!("wrote {}", io.output.display());
        return Ok(());
    }
    let done = if apply {
        // The new areas become marks too, and applying takes every mark away, each area
        // filled and written as its mark says.
        for (p, boxes) in by_page(&marks) {
            pdf.add_redaction_mark_looking(p, &boxes, look, "")?;
        }
        pdf.apply_redactions()
    } else if marks.is_empty() {
        bail!("nothing to redact; the file was not written");
    } else {
        let with = |&(page, area): &(usize, [f32; 4])| Redaction {
            page,
            area,
            look: look.clone(),
        };
        pdf.redact_with(&marks.iter().map(with).collect::<Vec<_>>())
    };
    let rep = match done.map_err(|e| e.downcast::<Leftovers>()) {
        Ok(rep) => rep,
        Err(Ok(l)) => {
            for l in &l.report.left {
                eprintln!("{l}");
            }
            bail!("the check after redacting failed, so the file was not written");
        }
        Err(Err(e)) => return Err(e),
    };
    // What was redacted must not stay in an earlier version of the file.
    save_edited(io, &mut pdf, &original, true)?;
    if json {
        let pages: Vec<serde_json::Value> = rep
            .pages
            .iter()
            .map(|p| {
                serde_json::json!({
                    "page": p.page + 1,
                    "characters": p.chars,
                    "text": p.text,
                    "pictures_removed": p.images,
                    "pictures_blacked_out": p.images_cut,
                    "drawings": p.paths,
                    "clipped": p.clipped,
                    "annotations": p.annots,
                })
            })
            .collect();
        let elsewhere: Vec<serde_json::Value> = rep
            .elsewhere
            .iter()
            .map(|(t, places)| serde_json::json!({ "text": t, "found": places }))
            .collect();
        let pictures: Vec<usize> = rep.pictures_elsewhere.iter().map(|p| p + 1).collect();
        out!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "pages": pages,
                "found_elsewhere": elsewhere,
                "pictures_elsewhere": pictures,
            }))?
        );
        return Ok(());
    }
    for p in &rep.pages {
        let mut parts = Vec::new();
        for (n, what) in [
            (p.chars, "characters"),
            (p.images, "unreadable pictures (whole)"),
            (p.paths, "parts of drawings"),
            (p.annots, "comments, links or fields"),
        ] {
            if n > 0 {
                parts.push(format!("{n} {what}"));
            }
        }
        if p.images_cut > 0 {
            parts.push(format!("{} pictures blacked out", p.images_cut));
        }
        if p.clipped > 0 {
            parts.push(format!("{} drawings cut around the area", p.clipped));
        }
        let what = if parts.is_empty() {
            "nothing under the areas".to_string()
        } else {
            parts.join(", ")
        };
        out!("page {}: removed {what}", p.page + 1);
    }
    out!("checked: nothing readable is left under the areas");
    for (t, places) in &rep.elsewhere {
        out!(
            "warning: removed text {:?} is still in the file: {}",
            limarepdf_core::display_line(t, 60),
            places.join(", ")
        );
    }
    for notice in rep.picture_notices() {
        out!("warning: {notice}");
    }
    out!("wrote {}", io.output.display());
    Ok(())
}

/// A bookmark number from `limarepdf-cli bookmarks list` as a position in the outline.
fn bookmark_index(n: usize) -> Result<usize> {
    n.checked_sub(1).context("bookmarks are numbered from 1")
}

fn some(s: &Option<String>) -> String {
    s.clone().unwrap_or_default()
}

/// How `limarepdf-cli verify` writes times: 2026-10-16 14:23:05 -04:00.
const VERIFY_TIME: &str = "%Y-%m-%d %H:%M:%S %:z";

/// `limarepdf-cli verify` as text. Everything taken from the file is cleaned for display.
/// Whether certificates were withdrawn, a line for each: one withdrawn too early in capitals.
fn revocation_lines(c: &RevocationCheck, clean: &dyn Fn(&str) -> String) -> Vec<String> {
    (c.certs.iter())
        .map(|r| {
            let mut text = display_line(&r.text(c.proven), 300);
            if matches!(r.status, RevocationStatus::Revoked(_)) {
                text = text.replacen("withdrawn", "WITHDRAWN", 1);
            }
            format!("{}: {text}", clean(r.cert.display_name()))
        })
        .collect()
}

/// "a", "a and b", "a, b and c".
fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Whether each signature checks offline, a line each, as `add-validation` says.
fn print_offline(checks: &[limarepdf_core::OfflineCheck]) -> Result<()> {
    let clean = |s: &str| limarepdf_core::display_line(s, 80);
    for (i, c) in checks.iter().enumerate() {
        let kind = match c.kind {
            SigKind::Approval => "Signature",
            SigKind::Certification(_) => "Certification",
            SigKind::DocumentTimestamp => "Document timestamp",
        };
        let said = match &c.not_offline {
            None => "checks offline".to_string(),
            Some(why) => format!(
                "won't check offline: {}",
                limarepdf_core::display_line(why, 300)
            ),
        };
        out!(
            "{}. {kind} in field \"{}\" by \"{}\": {said}.",
            i + 1,
            clean(&c.field),
            clean(&c.signer)
        );
    }
    Ok(())
}

fn print_verify(input: &Path, rep: &SignatureReport, online: bool) -> Result<()> {
    let clean = |s: &str| limarepdf_core::display_line(s, 80);
    let n = rep.signatures.len();
    let mut unchecked = false;
    match n {
        0 => out!("{}: no digital signatures", input.display()),
        1 => out!("{}: 1 digital signature", input.display()),
        _ => out!("{}: {n} digital signatures", input.display()),
    }
    macro_rules! row {
        ($label:expr, $value:expr $(,)?) => {
            out!("   {:<12} {}", $label, $value)
        };
    }
    for (i, s) in rep.signatures.iter().enumerate() {
        out!("");
        let fields: Vec<String> = s
            .fields
            .iter()
            .map(|f| format!("\"{}\"", clean(f)))
            .collect();
        let kind = match s.kind {
            SigKind::Approval => "Signature",
            SigKind::Certification(_) => "Certification",
            SigKind::DocumentTimestamp => "Document timestamp",
        };
        let page = s
            .page
            .map(|p| format!(" on page {}", p + 1))
            .unwrap_or_default();
        out!("{}. {kind} in field {}{page}", i + 1, fields.join(", "));
        let who = s.signer.as_ref().map(|c| clean(c.display_name()));
        let who = who.as_deref().unwrap_or("the signer");
        let stamp = s.kind == SigKind::DocumentTimestamp;
        let unconfirmed = if s.trust.as_ref().is_some_and(Trust::is_trusted) {
            ""
        } else {
            "; LimarePDF can't confirm who that is"
        };
        row!(
            "Status:",
            match &s.status {
                SigStatus::Valid if !s.changes_allowed() && stamp => {
                    "CHANGED: changed after the timestamp in ways that aren't allowed".into()
                }
                SigStatus::Valid if !s.changes_allowed() => {
                    format!(
                        "CHANGED: changed after {who} signed it in ways the signer didn't allow"
                    )
                }
                SigStatus::Valid if stamp => {
                    "valid: the document existed like this at the time shown".into()
                }
                SigStatus::Valid if !s.changes.is_empty() => {
                    format!("valid: only allowed changes since {who} signed it{unconfirmed}")
                }
                SigStatus::Valid => {
                    format!("valid: not changed since {who} signed it{unconfirmed}")
                }
                SigStatus::Broken(why) => format!("BROKEN: {}", display_line(why, 300)),
                SigStatus::CantCheck(why) => format!("can't check: {}", display_line(why, 300)),
            },
        );
        if let Some(t) = &s.trust {
            let mut line = trust_text(t, &clean);
            if matches!(t, Trust::Unknown(_)) && !stamp {
                let file = input.display();
                let n = i + 1;
                let self_made = s.signer.as_ref().is_some_and(|c| c.self_issued);
                line.push_str(&if self_made {
                    format!(
                        "; to trust this signer, compare the SHA-256 fingerprint below with \
                         them, then run: limarepdf-cli trust add \"{file}\" --signature {n}"
                    )
                } else {
                    format!(
                        "; to trust the authority that issued it, run: limarepdf-cli trust add \"{file}\" \
                         --signature {n} --authority (and compare its fingerprint with the \
                         authority's), or this signer alone: limarepdf-cli trust add \"{file}\" \
                         --signature {n}"
                    )
                });
            }
            row!("Trust:", line);
        }
        if let Some(c) = &s.revocation {
            let lines = match revocation_lines(c, &clean) {
                l if l.is_empty() => vec!["not needed: you trust this certificate itself".into()],
                l => l,
            };
            for (k, line) in lines.into_iter().enumerate() {
                row!(if k == 0 { "Revocation:" } else { "" }, line);
            }
        }
        let stamp = s.timestamp.iter().flat_map(|t| &t.revocation);
        let checks = s.revocation.iter().chain(stamp);
        unchecked |= (checks.flat_map(|c| &c.certs))
            .any(|r| matches!(r.status, RevocationStatus::NotChecked(_)));
        if !s.changes.is_empty() {
            let signed = s
                .signed_len
                .map(|l| format!(" ({l} of {} bytes signed)", rep.file_len))
                .unwrap_or_default();
            row!("Changes:", format!("after signing{signed}:"));
            for c in &s.changes {
                // Whole, as the status: a malformed revision's says why.
                let what = display_line(&c.to_string(), 300);
                let line = match &c.refused {
                    None => format!("- allowed: {what}"),
                    Some(r) => format!("- NOT ALLOWED: {what} ({r})"),
                };
                row!("", line);
            }
        }
        if let SigKind::Certification(p) = s.kind {
            row!("Certified:", p.to_string());
        }
        if let Some(c) = &s.signer {
            let mut who = clean(c.display_name());
            if let Some(e) = c
                .email
                .as_deref()
                .filter(|e| Some(*e) != c.common_name.as_deref())
            {
                who.push_str(&format!(" <{}>", clean(e)));
            }
            if let Some(o) = c
                .organisation
                .as_deref()
                .filter(|o| Some(*o) != c.common_name.as_deref())
            {
                who.push_str(&format!(", {}", clean(o)));
            }
            let label = if s.kind == SigKind::DocumentTimestamp {
                "Authority:"
            } else {
                "Signed by:"
            };
            row!(label, who);
            let issuer = if c.self_issued {
                "itself (a self-made digital ID)".into()
            } else {
                clean(c.issuer_common_name.as_deref().unwrap_or(&c.issuer))
            };
            row!("Issued by:", issuer);
        }
        if let Some(t) = &s.time {
            let from = match t.source {
                TimeSource::Timestamp => "from a timestamp authority",
                TimeSource::SignerClock | TimeSource::Dictionary => "from the signer's computer",
                TimeSource::UnconfirmedTimestamp => {
                    "claimed by a timestamp authority that isn't trusted"
                }
            };
            let label = if s.kind == SigKind::DocumentTimestamp {
                "Time:"
            } else {
                "Signed at:"
            };
            row!(label, format!("{} ({from})", t.time.format(VERIFY_TIME)));
        }
        if let Some(ts) = s
            .timestamp
            .as_ref()
            .filter(|_| s.kind != SigKind::DocumentTimestamp)
        {
            let (when, by) = (
                ts.time.format(VERIFY_TIME),
                clean(ts.authority.display_name()),
            );
            row!(
                "Timestamp:",
                match &ts.trust {
                    Some(t) if t.is_trusted() => format!("{when} by {by} (trusted)"),
                    Some(Trust::Failed(why)) => format!(
                        "{when}, claimed by {by} (NOT TRUSTED: {}; this time isn't used)",
                        display_line(why, 300)
                    ),
                    t => {
                        let mut line = format!(
                            "{when}, claimed by {by} (LimarePDF can't confirm this authority, \
                             so this time isn't used)"
                        );
                        if matches!(t, Some(Trust::Unknown(_))) {
                            line.push_str(&format!(
                                "; to trust it, run: limarepdf-cli trust add \"{}\" --signature \
                                 {} --timestamp (and compare its fingerprint with the \
                                 authority's)",
                                input.display(),
                                i + 1
                            ));
                        }
                        line
                    }
                },
            );
            row!("", format!("digest: {}", ts.digest_text()));
            let lines = (ts.revocation.iter()).flat_map(|c| revocation_lines(c, &clean));
            for line in lines {
                row!("", line);
            }
        }
        for (label, v) in [
            ("Name:", &s.name),
            ("Reason:", &s.reason),
            ("Location:", &s.location),
            ("Contact:", &s.contact),
        ] {
            if let Some(v) = v.as_deref().filter(|v| !v.trim().is_empty()) {
                row!(label, clean(v));
            }
        }
        let mut alg: Vec<String> = Vec::new();
        if let Some(c) = &s.signer {
            alg.push(c.key.clone());
        }
        alg.extend(s.algorithm.map(String::from));
        alg.extend(s.digest_text());
        if !s.sub_filter.is_empty() {
            alg.push(clean(&s.sub_filter));
        }
        if !alg.is_empty() {
            row!("Algorithm:", alg.join(", "));
        }
        if let Some(l) = &s.locks {
            row!("Locked:", lock_text(l, &clean));
        }
        if let Some(c) = &s.signer {
            row!(
                "Certificate:",
                format!(
                    "serial {}, valid {} to {}",
                    c.serial,
                    c.not_before.format("%Y-%m-%d"),
                    c.not_after.format("%Y-%m-%d")
                ),
            );
            row!("SHA-256:", c.sha256.clone());
        }
        for w in &s.warnings {
            row!("Warning:", display_line(&w.to_string(), 300));
        }
    }
    for f in &rep.empty_fields {
        out!("");
        let page = f
            .page
            .map(|p| format!(" on page {}", p + 1))
            .unwrap_or_default();
        out!("Empty signature field \"{}\"{page}", clean(&f.name));
        if let Some(l) = &f.lock {
            out!("   {:<12} {}", "Locks:", lock_text(l, &clean));
        }
    }
    if unchecked && !online {
        out!("");
        out!(
            "Some certificates weren't checked for withdrawal. To ask the servers they name, run: \
             limarepdf-cli verify \"{}\" --online",
            input.display()
        );
    }
    Ok(())
}

/// Whether a signer is trusted, and why, in one line.
fn trust_text(t: &Trust, clean: &dyn Fn(&str) -> String) -> String {
    match t {
        Trust::Signer { label } => format!("trusted: you trust \"{}\" in LimarePDF", clean(label)),
        Trust::Authority { label, chain } => {
            let path: Vec<String> = chain.iter().map(|c| clean(c.display_name())).collect();
            format!(
                "trusted: issued under \"{}\", a certificate authority you trust in LimarePDF ({})",
                clean(label),
                path.join(" < ")
            )
        }
        // Reasons whole, as the status's: a withdrawn certificate's says when, and why not.
        Trust::Unknown(why) => format!("not confirmed: {}", display_line(why, 300)),
        Trust::Failed(why) => format!("NOT TRUSTED: {}", display_line(why, 300)),
    }
}

fn trust_json(t: &Trust, cert: &dyn Fn(&CertInfo) -> serde_json::Value) -> serde_json::Value {
    use serde_json::json;
    match t {
        Trust::Signer { label } => json!({"status": "trusted", "as": "signer", "label": label}),
        Trust::Authority { label, chain } => json!({
            "status": "trusted",
            "as": "authority",
            "label": label,
            "chain": chain.iter().map(cert).collect::<Vec<_>>(),
        }),
        Trust::Unknown(why) => json!({"status": "unknown", "reason": why}),
        Trust::Failed(why) => json!({"status": "failed", "reason": why}),
    }
}

const TRUST_NOTE: &str = "Trust settings affect LimarePDF only.";

fn run_trust(cmd: TrustCmd) -> Result<()> {
    let clean = |s: &str| limarepdf_core::display_line(s, 80);
    match cmd {
        TrustCmd::List { json, trust_file } => {
            let path = trust_path(&trust_file)?;
            let list = TrustList::load(&path)?;
            if json {
                let entries: Vec<serde_json::Value> = list
                    .entries
                    .iter()
                    .map(|e| {
                        serde_json::json!({
                            "as": match e.role {
                                TrustRole::Signer => "signer",
                                TrustRole::Authority => "authority",
                            },
                            "label": e.label,
                            "added": e.added.map(|d| d.to_string()),
                            "subject": e.cert.subject,
                            "issuer": e.cert.issuer,
                            "self_issued": e.cert.self_issued,
                            "not_before": e.cert.not_before.to_rfc3339(),
                            "not_after": e.cert.not_after.to_rfc3339(),
                            "sha256": e.cert.sha256,
                        })
                    })
                    .collect();
                let v = serde_json::json!({
                    "file": path.display().to_string(),
                    "trusted": entries,
                    "problems": list.problems,
                });
                out!("{}", serde_json::to_string_pretty(&v)?);
                return Ok(());
            }
            if list.entries.is_empty() {
                out!(
                    "LimarePDF trusts no certificates yet ({}). Add one with `limarepdf-cli trust add`. {TRUST_NOTE}",
                    path.display()
                );
            } else {
                out!("Trusted certificates in {}. {TRUST_NOTE}", path.display());
            }
            for (i, e) in list.entries.iter().enumerate() {
                out!("");
                let added = e.added.map(|d| format!(", added {d}")).unwrap_or_default();
                out!(
                    "{}. \"{}\": trusted as {}{added}",
                    i + 1,
                    clean(&e.label),
                    e.role
                );
                out!("   {:<12} {}", "Certificate:", clean(&e.cert.subject));
                let issuer = if e.cert.self_issued {
                    "itself (a self-made digital ID)".into()
                } else {
                    clean(&e.cert.issuer)
                };
                out!("   {:<12} {issuer}", "Issued by:");
                out!(
                    "   {:<12} {} to {}",
                    "Valid:",
                    e.cert.not_before.format("%Y-%m-%d"),
                    e.cert.not_after.format("%Y-%m-%d")
                );
                out!("   {:<12} {}", "SHA-256:", e.cert.sha256);
            }
            for p in &list.problems {
                out!("");
                out!("Problem: {}", limarepdf_core::display_line(p, 200));
            }
        }
        TrustCmd::Add {
            input,
            authority,
            timestamp,
            signature,
            pick,
            label,
            password,
            trust_file,
        } => {
            let path = trust_path(&trust_file)?;
            not_an_input(&[&input], &path)?;
            let mut list = TrustList::load(&path)?;
            let bytes =
                std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
            let role = if authority {
                TrustRole::Authority
            } else {
                TrustRole::Signer
            };
            let is_pdf = bytes.windows(5).take(1024).any(|w| w == b"%PDF-");
            // One certificate out of several, chosen with --pick.
            let choose = |mut certs: Vec<CertInfo>, what: &str| -> Result<CertInfo> {
                match (certs.len(), pick) {
                    (0, _) => bail!("there is no {what}"),
                    (1, None | Some(1)) => Ok(certs.remove(0)),
                    (n, Some(k)) if (1..=n).contains(&k) => Ok(certs.remove(k - 1)),
                    (n, Some(k)) => bail!("there is no {what} {k}; there are {n}"),
                    (n, None) => {
                        let names: Vec<String> = certs
                            .iter()
                            .enumerate()
                            .map(|(i, c)| format!("  {}. {}", i + 1, clean(&c.subject)))
                            .collect();
                        bail!(
                            "there are {n} to choose from; choose one with --pick N:\n{}",
                            names.join("\n")
                        )
                    }
                }
            };
            let cert: CertInfo = if is_pdf {
                let rep =
                    limarepdf_core::verify_signatures(&bytes, password_for(&password), &list)?;
                let n = match (signature, rep.signatures.len()) {
                    (_, 0) => bail!("{} has no digital signatures", input.display()),
                    (Some(n), _) => n,
                    (None, 1) => 1,
                    (None, many) => bail!(
                        "{} has {many} signatures; choose one with --signature N, numbered as \
                         `limarepdf-cli verify` lists them",
                        input.display()
                    ),
                };
                let s = n
                    .checked_sub(1)
                    .and_then(|i| rep.signatures.get(i))
                    .with_context(|| {
                        format!(
                            "there is no signature {n}; the file has {}",
                            rep.signatures.len()
                        )
                    })?;
                match &s.status {
                    SigStatus::Valid => {}
                    SigStatus::Broken(why) | SigStatus::CantCheck(why) => bail!(
                        "signature {n} isn't valid ({}); LimarePDF only trusts the signer of a valid \
                         signature",
                        display_line(why, 300)
                    ),
                }
                if authority {
                    // An authority from the certificates the signature and its timestamp
                    // carry, as in Acrobat's certificate viewer.
                    choose(
                        s.authorities(),
                        "certificate authority in that signature or its timestamp",
                    )?
                } else {
                    if pick.is_some() {
                        bail!("--pick chooses an authority (with --authority) or a certificate in a file");
                    }
                    if timestamp {
                        if s.kind == SigKind::DocumentTimestamp {
                            bail!(
                                "signature {n} is a document timestamp: leave out --timestamp \
                                 to trust its authority"
                            );
                        }
                        s.timestamp
                            .as_ref()
                            .map(|t| t.authority.clone())
                            .with_context(|| {
                                format!(
                                    "signature {n} has no embedded timestamp; leave out \
                                     --timestamp to trust its signer"
                                )
                            })?
                    } else {
                        s.signer
                            .clone()
                            .context("the signature has no signer certificate")?
                    }
                }
            } else {
                if timestamp {
                    bail!("--timestamp is for PDF files");
                }
                if signature.is_some() {
                    bail!(
                        "--signature is for PDF files; for a certificate file, choose with --pick"
                    );
                }
                let certs = limarepdf_core::read_certificates(&bytes)
                    .with_context(|| format!("reading {}", input.display()))?;
                choose(certs, "certificate in the file")?
            };
            let added = list.add(&cert.der, role, label.as_deref())?;
            saved(list.save(&path))?;
            let e = list
                .entries
                .iter()
                .find(|e| e.cert.sha256 == cert.sha256)
                .context("the certificate wasn't added")?;
            let was = match added {
                limarepdf_core::Added::RoleChanged(old) => format!(" (instead of as {old})"),
                limarepdf_core::Added::New => String::new(),
            };
            out!("Now trusting \"{}\" as {role}{was}.", clean(&e.label));
            out!("   {:<12} {}", "Certificate:", clean(&cert.subject));
            out!("   {:<12} {}", "SHA-256:", cert.sha256);
            if role == TrustRole::Authority {
                out!(
                    "Signers whose certificates it issued, directly or through authorities it \
                     allowed to, are now trusted."
                );
            } else if timestamp {
                out!("Its timestamps are now trusted, and their times used as signing times.");
            }
            out!(
                "Make sure this fingerprint is right by checking it with the certificate's owner \
                 in a way you trust (in person, by phone): anyone can make a certificate with any \
                 name."
            );
            if !cert.valid_now() {
                out!(
                    "Note: the certificate isn't valid today (valid {} to {}); only signatures \
                     made while it was valid are trusted.",
                    cert.not_before.format("%Y-%m-%d"),
                    cert.not_after.format("%Y-%m-%d")
                );
            }
            out!("{TRUST_NOTE} Saved in {}.", path.display());
        }
        TrustCmd::Remove { which, trust_file } => {
            let path = trust_path(&trust_file)?;
            let mut list = TrustList::load(&path)?;
            let index = match which.trim().parse::<usize>() {
                Ok(n) if (1..=list.entries.len()).contains(&n) => n - 1,
                Ok(n) => bail!(
                    "there is no entry {n}; the list has {} (see `limarepdf-cli trust list`)",
                    list.entries.len()
                ),
                Err(_) => list.find(&which).with_context(|| {
                    format!("no trusted certificate has the fingerprint {which}")
                })?,
            };
            let e = list.remove(index).context("no such entry")?;
            saved(list.save(&path))?;
            out!(
                "No longer trusting \"{}\" (SHA-256 {}). {TRUST_NOTE}",
                clean(&e.label),
                e.cert.sha256
            );
        }
    }
    Ok(())
}

/// The trust list to use: `explicit`, else LimarePDF's own in the settings folder.
fn id_store(folder: &IdFolder) -> Result<IdStore> {
    folder
        .id_folder
        .clone()
        .or_else(IdStore::default_dir)
        .map(IdStore::new)
        .context(
            "LimarePDF can't find its settings folder (HOME or APPDATA isn't set); use --id-folder",
        )
}

/// The part of picture `bytes` that `--crop L,T,R,B` gives in pixels of the picture as it is
/// shown, as the shares of it [`SignArt::Picture`] takes.
fn picture_part(crop: &str, bytes: &[u8]) -> Result<[f32; 4]> {
    let bad = || format!("--crop {crop:?} should be L,T,R,B in the picture's pixels");
    let v: Vec<f32> = crop
        .split(',')
        .map(finite)
        .collect::<Result<_, _>>()
        .with_context(bad)?;
    let [l, t, r, b] = v[..] else {
        bail!("{}", bad());
    };
    let (w, h) = limarepdf_core::image_dimensions(bytes)?;
    let (w, h) = (w as f32, h as f32);
    let inside = (0.0..=w).contains(&l) && (0.0..=h).contains(&t) && r <= w && b <= h;
    if !(inside && l < r && t < b) {
        bail!(
            "--crop {crop:?} isn't a part of the picture, which is {w} by {h} pixels: give its \
             left, top, right and bottom edges, left before right and top before bottom"
        );
    }
    Ok([l / w, t / h, r / w, b / h])
}

/// A password: the first line of `file`, or asked for on the terminal without showing it.
fn read_password(file: &Option<PathBuf>, prompt: &str) -> Result<Zeroizing<String>> {
    if let Some(f) = file {
        let size = std::fs::metadata(f)
            .with_context(|| format!("reading {}", f.display()))?
            .len();
        if size > 4096 {
            bail!("{} is too large to be a password file", f.display());
        }
        let text = Zeroizing::new(
            std::fs::read_to_string(f).with_context(|| format!("reading {}", f.display()))?,
        );
        let line = text.split('\n').next().unwrap_or_default();
        return Ok(Zeroizing::new(
            line.strip_suffix('\r').unwrap_or(line).to_string(),
        ));
    }
    rpassword::prompt_password(prompt)
        .map(Zeroizing::new)
        .map_err(|e| anyhow::anyhow!("can't ask for the password ({e}); use --password-file"))
}

/// A new password: from `file`, or asked for twice.
fn choose_password(file: &Option<PathBuf>, prompt: &str) -> Result<Zeroizing<String>> {
    let p = read_password(file, prompt)?;
    if let Some(why) = limarepdf_core::password_problem(&p) {
        bail!("{why}");
    }
    if file.is_none() && *read_password(&None, "Type it again: ")? != *p {
        bail!("the two passwords aren't the same; nothing was done");
    }
    Ok(p)
}

/// Says on stderr what didn't fully work with an ID kept (made, imported or removed):
/// the ID's change is done, so the command still succeeds.
fn id_warnings(warnings: &[String]) {
    for w in warnings {
        eprintln!("warning: {w}");
    }
}

/// The facts about an ID's certificate, indented under its heading.
fn id_details(id: &DigitalId, clean: &dyn Fn(&str) -> String) -> Result<()> {
    let c = &id.cert;
    out!("   {:<12} {}", "Certificate:", clean(&c.subject));
    let issuer = if c.self_issued {
        "itself (a self-made digital ID)".into()
    } else {
        clean(&c.issuer)
    };
    out!("   {:<12} {issuer}", "Issued by:");
    if !id.chain.is_empty() {
        let n = id.chain.len();
        out!(
            "   {:<12} {n} more certificate{} (its authorities)",
            "With:",
            if n == 1 { "" } else { "s" }
        );
    }
    out!("   {:<12} {}", "Key:", c.key);
    let note = if c.valid_now() {
        ""
    } else if c.expired() {
        " (expired: LimarePDF won't sign with it)"
    } else {
        " (not valid yet: LimarePDF won't sign with it)"
    };
    out!(
        "   {:<12} {} to {}{note}",
        "Valid:",
        c.not_before.format("%Y-%m-%d"),
        c.not_after.format("%Y-%m-%d")
    );
    out!("   {:<12} {}", "SHA-256:", c.sha256);
    Ok(())
}

fn run_id(cmd: IdCmd) -> Result<()> {
    let clean = |s: &str| limarepdf_core::display_line(s, 80);
    match cmd {
        IdCmd::List { json, folder } => {
            let store = id_store(&folder)?;
            let list = store.list();
            if json {
                let cert = |c: &CertInfo| {
                    serde_json::json!({
                        "subject": c.subject,
                        "issuer": c.issuer,
                        "self_issued": c.self_issued,
                        "key": c.key,
                        "not_before": c.not_before.to_rfc3339(),
                        "not_after": c.not_after.to_rfc3339(),
                        "sha256": c.sha256,
                    })
                };
                let ids: Vec<serde_json::Value> = list
                    .ids
                    .iter()
                    .map(|i| {
                        let mut v = cert(&i.cert);
                        v["name"] = i.name.clone().into();
                        v["label"] = i.cert.display_name().into();
                        v["default"] = i.default.into();
                        v["valid_now"] = i.valid_now().into();
                        v["file"] = i.path.display().to_string().into();
                        v["chain"] = i.chain.iter().map(cert).collect();
                        v
                    })
                    .collect();
                let v = serde_json::json!({
                    "folder": store.dir().display().to_string(),
                    "ids": ids,
                    "problems": list.problems,
                });
                out!("{}", serde_json::to_string_pretty(&v)?);
                return Ok(());
            }
            if list.ids.is_empty() {
                out!(
                    "You have no digital IDs yet ({}). Make one with `limarepdf-cli id create --name \
                     \"Your Name\"`, or import one with `limarepdf-cli id import FILE.p12`.",
                    store.dir().display()
                );
            } else {
                out!("Your digital IDs, in {}:", store.dir().display());
            }
            for (i, id) in list.ids.iter().enumerate() {
                out!("");
                let default = if id.default { ", the default" } else { "" };
                out!(
                    "{}. \"{}\" ({}){default}",
                    i + 1,
                    clean(id.cert.display_name()),
                    id.name
                );
                id_details(id, &clean)?;
            }
            for p in &list.problems {
                out!("");
                out!("Problem: {}", limarepdf_core::display_line(p, 200));
            }
        }
        IdCmd::Create {
            name,
            organisation,
            email,
            password_file,
            folder,
        } => {
            let store = id_store(&folder)?;
            let new = NewId {
                name,
                organisation,
                email,
            };
            new.check()?;
            let password = choose_password(
                &password_file,
                &format!(
                    "Password for the new ID (at least {} characters): ",
                    limarepdf_core::MIN_PASSWORD
                ),
            )?;
            let made = saved(store.create(&new, &password))?;
            let id = &made.id;
            out!(
                "Made the digital ID \"{}\" ({}), in {}.{}",
                clean(id.cert.display_name()),
                id.name,
                id.path.display(),
                if id.default {
                    " It is the default for signing."
                } else {
                    ""
                }
            );
            id_warnings(&made.warnings);
            id_details(id, &clean)?;
            out!("");
            out!(
                "Keep the password safe: LimarePDF can't recover it, and without it the ID can't \
                 sign. Keep a copy of the ID too (`limarepdf-cli id export {} -o {}.p12`): if this \
                 computer is lost, so is the ID.",
                id.name,
                id.name
            );
            out!(
                "For others to trust your signatures, send them your certificate (`limarepdf-cli id \
                 export {} -o {}.cer`) and tell them its SHA-256 fingerprint another way, such \
                 as by phone, so they can check it is yours.",
                id.name,
                id.name
            );
        }
        IdCmd::Import {
            input,
            name,
            password_file,
            folder,
        } => {
            let store = id_store(&folder)?;
            let bytes =
                std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
            let file_name = input
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let password = read_password(&password_file, &format!("Password of {file_name}: "))?;
            let made = saved(store.import(&bytes, &password, name.as_deref()))?;
            let id = &made.id;
            out!(
                "Imported the digital ID \"{}\" ({}), in {}.{}",
                clean(id.cert.display_name()),
                id.name,
                id.path.display(),
                if id.default {
                    " It is the default for signing."
                } else {
                    ""
                }
            );
            id_warnings(&made.warnings);
            id_details(id, &clean)?;
            out!("");
            out!(
                "It keeps its password, now with LimarePDF's own encryption. {} still holds the ID: \
                 keep it safe, or delete it if LimarePDF's copy is enough.",
                input.display()
            );
        }
        IdCmd::Export {
            which,
            output,
            password_file,
            new_password,
            new_password_file,
            folder,
        } => {
            let store = id_store(&folder)?;
            let id = store.find(&which)?;
            not_an_input(&[&id.path], &output)?;
            let label = clean(id.cert.display_name());
            let ext = output
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            match ext.as_str() {
                "p12" | "pfx" => {
                    let passwords: Vec<_> =
                        password_file.iter().chain(&new_password_file).collect();
                    not_an_input(&passwords, &output)?;
                    let password =
                        read_password(&password_file, &format!("Password of \"{label}\": "))?;
                    let unlocked = store.unlock(&id, &password)?;
                    let fresh = new_password || new_password_file.is_some();
                    let file_password = if fresh {
                        choose_password(
                            &new_password_file,
                            &format!(
                                "Password for the exported file (at least {} characters): ",
                                limarepdf_core::MIN_PASSWORD
                            ),
                        )?
                    } else {
                        if limarepdf_core::password_problem(&password).is_some() {
                            bail!(
                                "the ID's password is shorter than {} characters; choose a new \
                                 one for the exported file with --new-password",
                                limarepdf_core::MIN_PASSWORD
                            );
                        }
                        password
                    };
                    let bytes = unlocked.to_p12(&file_password)?;
                    saved(limarepdf_core::write_private(&output, &bytes))?;
                    out!(
                        "Exported the digital ID \"{label}\" with its key to {}, protected by {}.",
                        output.display(),
                        if fresh {
                            "the new password"
                        } else {
                            "the ID's password"
                        }
                    );
                    out!("Keep it safe: anyone with this file and its password can sign as you.");
                }
                "cer" | "crt" | "der" => {
                    saved(
                        limarepdf_core::write_file(&output, &id.cert.der)
                            .with_context(|| format!("writing {}", output.display())),
                    )?;
                    out!(
                        "Exported the certificate of \"{label}\" to {}. It holds no key, so it \
                         is safe to share.",
                        output.display()
                    );
                    out!("   {:<12} {}", "SHA-256:", id.cert.sha256);
                    out!(
                        "Recipients trust it in LimarePDF with `limarepdf-cli trust add {}`, or in their PDF \
                         app's trusted certificates, after checking the fingerprint with you \
                         another way, such as by phone.",
                        output.display()
                    );
                }
                _ => bail!(
                    "name the exported file .p12 or .pfx for the ID with its key (for other \
                     apps, or a backup), or .cer for its certificate only (for others to trust)"
                ),
            }
        }
        IdCmd::Remove { which, yes, folder } => {
            let store = id_store(&folder)?;
            let id = store.find(&which)?;
            let label = clean(id.cert.display_name());
            if !yes {
                use std::io::{BufRead, IsTerminal, Write};
                if !std::io::stdin().is_terminal() {
                    bail!(
                        "removing a digital ID can't be undone; add --yes to remove \"{label}\" \
                         ({}) without being asked",
                        id.name
                    );
                }
                eprint!(
                    "Remove the digital ID \"{label}\" ({})? It can't sign again unless you have \
                     an exported copy. Type yes to remove it: ",
                    id.name
                );
                let _ = std::io::stderr().flush();
                let mut answer = String::new();
                std::io::stdin().lock().read_line(&mut answer)?;
                if !answer.trim().eq_ignore_ascii_case("yes") {
                    out!("Nothing was removed.");
                    return Ok(());
                }
            }
            let warnings = saved(store.remove(&id))?;
            out!("Removed the digital ID \"{label}\" ({}).", id.name);
            id_warnings(&warnings);
        }
    }
    Ok(())
}

fn trust_path(explicit: &Option<PathBuf>) -> Result<PathBuf> {
    explicit.clone().or_else(TrustList::default_path).context(
        "LimarePDF can't find its settings folder (HOME or APPDATA isn't set); use --trust-file",
    )
}

/// OCR for `lang`: from its language file in `folder` (or LimarePDF's own), or the model built
/// in, which needs no settings folder.
fn ocr_in(lang: OcrLanguage, folder: &Option<PathBuf>) -> Result<Ocr> {
    match lang.file() {
        Some(_) => Ocr::for_language(lang, &language_files(folder)?),
        None => Ocr::for_language(lang, &LanguageFiles::new(PathBuf::new())),
    }
}

fn language_files(explicit: &Option<PathBuf>) -> Result<LanguageFiles> {
    (explicit.clone().or_else(LanguageFiles::default_dir))
        .map(LanguageFiles::new)
        .context(
            "LimarePDF can't find its settings folder (HOME or APPDATA isn't set); use \
             --language-folder",
        )
}

fn run_ocr_language(cmd: OcrLanguageCmd) -> Result<()> {
    match cmd {
        OcrLanguageCmd::List { language_folder } => {
            let files = language_files(&language_folder)?;
            out!("Language files in {}:", files.dir().display());
            for l in OcrLanguage::ALL {
                let status = match l.file() {
                    None => "built in".to_string(),
                    Some(_) if files.has(l) => "added".to_string(),
                    Some(f) => format!("not added; download it from {}", f.url),
                };
                out!("  {:<9} {}: {status}", l.key(), l.name());
            }
            if OcrLanguage::ALL.iter().any(|&l| !files.has(l)) {
                out!("Add a file downloaded with `limarepdf-cli ocr-language add FILE`.");
            }
        }
        OcrLanguageCmd::Add {
            file,
            language_folder,
        } => {
            let files = language_files(&language_folder)?;
            let l = files.add(&file)?;
            out!(
                "added the language file for {} to {}",
                l.name(),
                files.dir().display()
            );
        }
        OcrLanguageCmd::Remove {
            lang,
            language_folder,
        } => {
            if lang.file().is_none() {
                bail!(
                    "{} is read with the model built into LimarePDF: it has no language file",
                    lang.name()
                );
            }
            match language_files(&language_folder)?.remove(lang)? {
                true => out!("removed the language file for {}", lang.name()),
                false => out!("{} had no language file added", lang.name()),
            }
        }
    }
    Ok(())
}

/// Refuses an `output` that is one of the `inputs`, by any path or link to it, so the input is
/// never changed. The inputs are every file the command reads: besides the document, a picture,
/// a password, form values, a trust list, a certificate, a digital ID or a metadata template
/// (PB-139). The file `--document-password-file` named is always one of them.
fn not_an_input(inputs: &[impl AsRef<Path>], output: &Path) -> Result<()> {
    use limarepdf_core::disk::same_file;
    let password = DOCUMENT_PASSWORD_FILE.get().map(PathBuf::as_path);
    let mut read = inputs.iter().map(AsRef::as_ref).chain(password);
    if let Some(input) = read.find(|i| same_file(i, output)) {
        bail!(
            "{} is the input {}; the result must be saved to another file, as the input is never \
             changed. Nothing was written",
            display_line(&output.display().to_string(), 300),
            display_line(&input.display().to_string(), 300)
        );
    }
    Ok(())
}

/// A command writing several files never replaces one silently (BUG-05): with anything at
/// one of `files` already, it is refused before anything is written, unless `overwrite`. One
/// of `files` that is one of the `inputs`, by any path or link to it, is refused first, with
/// or without `overwrite`, as the input is never changed (A-02).
fn not_taken(inputs: &[impl AsRef<Path>], files: &[PathBuf], overwrite: bool) -> Result<()> {
    const SHOWN: usize = 5;
    for file in files {
        not_an_input(inputs, file)?;
    }
    let taken = limarepdf_core::existing(files);
    if overwrite || taken.is_empty() {
        return Ok(());
    }
    let mut names: Vec<String> = taken
        .iter()
        .take(SHOWN)
        .map(|p| display_line(&p.display().to_string(), 300))
        .collect();
    if taken.len() > SHOWN {
        names.push(format!("and {} more", taken.len() - SHOWN));
    }
    let (what, it) = match taken.len() {
        1 => ("a file is".to_string(), "it"),
        n => (format!("{n} files are"), "them"),
    };
    bail!(
        "{what} already there: {}. Nothing was written; choose another --out-dir, or add \
         --overwrite to replace {it}",
        names.join(", ")
    );
}

/// The trust list for checking: an explicit file must load; LimarePDF's own may be missing or
/// unusable, which leaves every signer unconfirmed, with a warning.
fn trust_for_checking(explicit: &Option<PathBuf>) -> Result<TrustList> {
    let list = match (explicit, TrustList::default_path()) {
        (Some(p), _) if !p.exists() => bail!("there is no trust list at {}", p.display()),
        (Some(p), _) => TrustList::load(p)?,
        (None, Some(p)) => TrustList::load(&p).unwrap_or_else(|e| {
            eprintln!("Warning: {e:#}; no signer is trusted");
            TrustList::default()
        }),
        (None, None) => TrustList::default(),
    };
    for p in &list.problems {
        eprintln!(
            "Warning: trust list: {}",
            limarepdf_core::display_line(p, 200)
        );
    }
    Ok(list)
}

fn lock_text(l: &FieldLock, clean: &dyn Fn(&str) -> String) -> String {
    let names = || {
        l.fields
            .iter()
            .map(|f| format!("\"{}\"", clean(f)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let fields = match l.action {
        LockAction::All => "every form field".into(),
        LockAction::Include => format!("the fields {}", names()),
        LockAction::Exclude => format!("every form field except {}", names()),
    };
    // The document's lock (#429), as Acrobat's "Lock document after signing" writes it.
    let document = "the whole document: no changes allowed afterwards";
    match l.permissions {
        Some(_) if l.locks_document() && l.action == LockAction::All => document.into(),
        Some(_) if l.locks_document() => format!("{fields}, and {document}"),
        Some(p) => format!("{fields}; afterwards {p}"),
        None => fields,
    }
}

fn permissions_slug(p: Permissions) -> &'static str {
    match p {
        Permissions::NoChanges => "no_changes",
        Permissions::FormFilling => "form_filling",
        Permissions::FormFillingAndComments => "form_filling_and_comments",
    }
}

/// A stable name for each kind of change, for `limarepdf-cli verify --json`.
fn change_slug(k: &ChangeKind) -> &'static str {
    match k {
        ChangeKind::FieldFilled(_) => "field_filled",
        ChangeKind::FieldMadeReadOnly(_) => "field_made_read_only",
        ChangeKind::Signed(_) => "signed",
        ChangeKind::DocumentTimestamp(_) => "document_timestamp",
        ChangeKind::SignatureFieldAdded(_) => "signature_field_added",
        ChangeKind::CommentAdded => "comment_added",
        ChangeKind::CommentChanged => "comment_changed",
        ChangeKind::CommentRemoved => "comment_removed",
        ChangeKind::FormSettings => "form_settings",
        ChangeKind::CommentAppearances => "comment_appearances",
        ChangeKind::ValidationData => "validation_data",
        ChangeKind::UsageRightsRemoved => "usage_rights_removed",
        ChangeKind::Metadata => "metadata",
        ChangeKind::PageContent => "page_content",
        ChangeKind::PagesChanged => "pages_changed",
        ChangeKind::AnnotationChanged => "annotation_changed",
        ChangeKind::FieldAdded(_) => "field_added",
        ChangeKind::FieldRemoved(_) => "field_removed",
        ChangeKind::FieldChanged(_) => "field_changed",
        ChangeKind::SignatureChanged(_) => "signature_changed",
        ChangeKind::Actions => "actions",
        ChangeKind::DocumentChanged(_) => "document_changed",
        ChangeKind::Unrecognised(_) => "unrecognised",
        ChangeKind::Malformed(_) => "malformed",
    }
}

/// `limarepdf-cli verify --json`.
fn verify_json(rep: &SignatureReport) -> serde_json::Value {
    use serde_json::json;
    let cert = |c: &CertInfo| {
        json!({
            "subject": c.subject,
            "common_name": c.common_name,
            "organisation": c.organisation,
            "email": c.email,
            "issuer": c.issuer,
            "self_issued": c.self_issued,
            "serial": c.serial,
            "not_before": c.not_before.to_rfc3339(),
            "not_after": c.not_after.to_rfc3339(),
            "sha256": c.sha256,
            "key": c.key,
        })
    };
    let lock = |l: &FieldLock| {
        json!({
            "action": match l.action {
                LockAction::All => "all",
                LockAction::Include => "include",
                LockAction::Exclude => "exclude",
            },
            "fields": l.fields,
            "permissions": l.permissions.map(permissions_slug),
        })
    };
    let rect = |b: &[f32; 4]| -> Vec<f64> {
        b.iter()
            .map(|&x| (f64::from(x) * 1000.0).round() / 1000.0)
            .collect()
    };
    let revocation = |c: &RevocationCheck| {
        let certs: Vec<serde_json::Value> = (c.certs.iter())
            .map(|r| {
                let (status, answer, withdrawn, why) = match &r.status {
                    RevocationStatus::Good(a) => ("good", Some(a), None, None),
                    RevocationStatus::RevokedAfter(w) => {
                        ("withdrawn_after", Some(&w.answer), Some(w), None)
                    }
                    RevocationStatus::Revoked(w) => ("withdrawn", Some(&w.answer), Some(w), None),
                    RevocationStatus::NotChecked(why) => ("not_checked", None, None, Some(why)),
                };
                json!({
                    "certificate": cert(&r.cert),
                    "status": status,
                    "source": answer.map(|a| match a.kind {
                        AnswerKind::Ocsp => "ocsp",
                        AnswerKind::Crl => "crl",
                    }),
                    "by": answer.map(|a| &a.by),
                    "made": answer.map(|a| a.made.to_rfc3339()),
                    "online": answer.map(|a| a.online),
                    "withdrawn_on": withdrawn.map(|w| w.on.to_rfc3339()),
                    "reason": withdrawn.and_then(|w| w.reason),
                    "why": why,
                })
            })
            .collect();
        json!({"time": c.at.to_rfc3339(), "proven": c.proven, "certificates": certs})
    };
    let sigs: Vec<serde_json::Value> = rep
        .signatures
        .iter()
        .map(|s| {
            let (status, problem) = match &s.status {
                SigStatus::Valid => ("valid", None),
                SigStatus::Broken(why) => ("broken", Some(why)),
                SigStatus::CantCheck(why) => ("cant_check", Some(why)),
            };
            let (kind, permissions) = match s.kind {
                SigKind::Approval => ("approval", None),
                SigKind::Certification(p) => ("certification", Some(permissions_slug(p))),
                SigKind::DocumentTimestamp => ("document_timestamp", None),
            };
            json!({
                "fields": s.fields,
                "page": s.page.map(|p| p + 1),
                "rect": s.bbox.as_ref().map(rect),
                "kind": kind,
                "permissions": permissions,
                "sub_filter": s.sub_filter,
                "status": status,
                "problem": problem,
                "byte_range": s.byte_range,
                "covers_whole_file": s.covers_whole_file,
                "signed_length": s.signed_len,
                "changes_allowed": s.changes_allowed(),
                "changes": s.changes.iter().map(|c| json!({
                    "change": c.to_string(),
                    "kind": change_slug(&c.kind),
                    "page": c.page.map(|p| p + 1),
                    "allowed": c.allowed(),
                    "refused": c.refused.map(|r| match r {
                        Refusal::Never => "never",
                        Refusal::Certification(_) => "certification",
                        Refusal::Locked => "locked",
                    }),
                })).collect::<Vec<_>>(),
                "signer": s.signer.as_ref().map(cert),
                "trust": s.trust.as_ref().map(|t| trust_json(t, &cert)),
                "revocation": s.revocation.as_ref().map(revocation),
                "certificates": s.certificates.iter().map(cert).collect::<Vec<_>>(),
                "name": s.name,
                "reason": s.reason,
                "location": s.location,
                "contact": s.contact,
                "time": s.time.map(|t| t.time.to_rfc3339()),
                "time_source": s.time.map(|t| match t.source {
                    TimeSource::Timestamp => "timestamp",
                    TimeSource::SignerClock => "signer_clock",
                    TimeSource::Dictionary => "signature_dictionary",
                    TimeSource::UnconfirmedTimestamp => "unconfirmed_timestamp",
                }),
                "timestamp": s.timestamp.as_ref().map(|t| json!({
                    "time": t.time.to_rfc3339(),
                    "authority": cert(&t.authority),
                    "trust": t.trust.as_ref().map(|t| trust_json(t, &cert)),
                    "revocation": t.revocation.as_ref().map(revocation),
                    "digest": t.digest,
                    "signature_digest": t.signature_digest,
                })),
                "digest": s.digest,
                "signature_digest": s.signature_digest,
                "algorithm": s.algorithm,
                "locks": s.locks.as_ref().map(lock),
                "warnings": s.warnings.iter().map(|w| w.to_string()).collect::<Vec<_>>(),
            })
        })
        .collect();
    let empty: Vec<serde_json::Value> = rep
        .empty_fields
        .iter()
        .map(|f| {
            json!({
                "field": f.name,
                "page": f.page.map(|p| p + 1),
                "rect": f.bbox.as_ref().map(rect),
                "lock": f.lock.as_ref().map(lock),
            })
        })
        .collect();
    json!({
        "all_valid": rep.all_valid(),
        "all_ok": rep.all_ok(),
        "file_size": rep.file_len,
        "signatures": sigs,
        "empty_fields": empty,
    })
}

/// Run a command that a malformed file could make panic, turning a panic into a plain error, as the app's
/// `guard` does.
fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|p| {
        let why = p
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown cause".into());
        Err(anyhow!(
            "LimarePDF hit an internal error ({why}). The file may be damaged. \
             Run with RUST_BACKTRACE=1 to see where it happened."
        ))
    })
}

/// Set once the command has saved a file, so that a report it can't write afterwards says so.
static SAVED: AtomicBool = AtomicBool::new(false);

/// `r`, noting that a file was saved when it is `Ok`.
fn saved<T>(r: Result<T>) -> Result<T> {
    if r.is_ok() {
        SAVED.store(true, Ordering::Relaxed);
    }
    r
}

/// Set once the reader of the output went away, as with `limarepdf-cli text file.pdf | head`:
/// the rest of the report is skipped, and the command runs to its end, saving what it would
/// have saved, with the status it would have had (decision D5, PB-203).
static CLOSED: AtomicBool = AtomicBool::new(false);

/// The output couldn't be written for another reason, such as a full disk.
#[derive(Debug)]
struct Unwritten(std::io::Error);

impl std::fmt::Display for Unwritten {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "couldn't write the output: {}", self.0)
    }
}

impl std::error::Error for Unwritten {}

/// Writes `line` to the output, for [`out!`], unless its reader has gone.
fn report(line: std::fmt::Arguments) -> Result<()> {
    use std::io::Write;
    if CLOSED.load(Ordering::Relaxed) {
        return Ok(());
    }
    written(writeln!(std::io::stdout(), "{line}"))
}

/// `r`, a write to the output: a reader that went away is noted ([`CLOSED`]); any other
/// failure is an error (audit R15).
fn written(r: std::io::Result<()>) -> Result<()> {
    match r {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {
            CLOSED.store(true, Ordering::Relaxed);
            Ok(())
        }
        r => r.map_err(|e| Unwritten(e).into()),
    }
}

fn main() -> Result<()> {
    // A copy started to read a printer's paper sizes on Windows answers and exits here.
    print::answer_if_asked();
    let cli = Cli::parse();
    // Only `guard`'s error is printed for a panic; with RUST_BACKTRACE set, Rust's own message and the
    // backtrace are printed too, for bug reports.
    if std::env::var_os("RUST_BACKTRACE").is_none_or(|v| v == "0") {
        std::panic::set_hook(Box::new(|_| {}));
    }
    let file = cli.document_password_file;
    let done = guard(|| read_document_password(&file).and_then(|()| run(cli.cmd))).and_then(|()| {
        use std::io::Write;
        written(std::io::stdout().flush())
    });
    let Err(e) = done else {
        return Ok(());
    };
    // The file is in place, so never "nothing was written" (decision D7).
    if let Some(n) = e.downcast_ref::<limarepdf_core::NotConfirmed>() {
        return Err(anyhow!(
            "{n}. If the computer lost power just now, run the command again."
        ));
    }
    // Said plainly, without what the command was doing when it wrote.
    match e.downcast_ref::<Unwritten>() {
        Some(Unwritten(why)) if SAVED.load(Ordering::Relaxed) => Err(anyhow!(
            "the file was saved, but its report couldn't be written: {why}"
        )),
        Some(u) => Err(anyhow!("{u}")),
        None => Err(e),
    }
}

fn run(cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Info { input, password } => {
            let p = open(&input, &password)?;
            let m = p.metadata();
            out!("pages:    {}", p.page_count());
            for (k, v) in metadata_lines(&m) {
                out!("{k}: {v}");
            }
            for (name, value) in &m.custom {
                out!("custom {}: {}", shown(name), shown(value));
            }
            unreadable_note(&m);
            for n in 0..p.page_count().min(5) {
                let (w, h) = p.page_size(n)?;
                out!("page {}: {:.1} x {:.1} pt", n + 1, w, h);
            }
            if p.page_count() > 5 {
                out!("...");
            }
        }
        Cmd::SetInfo {
            io,
            title,
            author,
            subject,
            keywords,
            creator,
            producer,
        } => run_edit(&io, |p| {
            unreadable_note(&p.metadata());
            p.set_info(&Info {
                title,
                author,
                subject,
                keywords,
                creator,
                producer,
            })
        })?,
        Cmd::Metadata { cmd } => run_metadata(cmd)?,
        Cmd::Merge {
            inputs,
            output,
            flatten_forms,
            password,
        } => {
            not_an_input(&inputs, &output)?;
            let mut docs = inputs
                .par_iter()
                .map(|p| open(p, &password))
                .collect::<Result<Vec<_>>>()?;
            let names: Vec<String> = (inputs.iter())
                .map(|p| shown(&p.display().to_string()))
                .collect();
            // Every input's fields join the first input's form (#235), unless asked to be
            // drawn onto their pages, as they must be for a form made for Adobe Reader alone.
            let first_xfa = docs[0].xfa_only();
            let mut drawn = Vec::new();
            for (name, d) in names.iter().zip(&mut docs).skip(1) {
                if d.xfa_only() {
                    bail!(
                        "{name} is a form made for Adobe Reader (an XFA form): its pages hold \
                         only a notice, such as \"Please wait...\", in place of the form. \
                         Nothing was written."
                    );
                }
                if d.form_fields().is_empty() {
                    continue;
                }
                if !flatten_forms {
                    if first_xfa {
                        bail!(
                            "{} is a form made for Adobe Reader (an XFA form), so the form \
                             fields of {name} can't join it. Give --flatten-forms to draw them \
                             onto its pages with their answers (they can no longer be filled \
                             in). Nothing was written.",
                            names[0]
                        );
                    }
                    continue;
                }
                let lost = d.undrawable_fields();
                if !lost.is_empty() {
                    bail!(
                        "LimarePDF can't draw the answers of {} in {name}, so --flatten-forms \
                         would lose them. Nothing was written.",
                        limarepdf_core::quoted_list(&lost)
                    );
                }
                d.flatten_form(None)?;
                drawn.push(name);
            }
            let mut m = docs.remove(0);
            // The file is written whole, so the first input's signatures can't cover it
            // either: they are drawn onto its pages as the later inputs' are, not left as
            // signatures that would then read as broken.
            let first_drawn = m.draw_signatures()?;
            let joined = m.append(docs)?;
            m.stamp_modified()?;
            saved(m.save(&output))?;
            out!("wrote {} ({} pages)", output.display(), m.page_count());
            for name in drawn {
                out!("drew the form fields of {name} onto its pages");
            }
            if !first_drawn.is_empty() {
                out!(
                    "drew the signed signature fields of {} onto its pages, as a signature \
                     covers only its own file: {}",
                    names[0],
                    limarepdf_core::quoted_list(&first_drawn)
                );
            }
            for (name, j) in names.iter().skip(1).zip(&joined) {
                if !j.renamed.is_empty() {
                    let renamed: Vec<String> = (j.renamed.iter())
                        .map(|(old, new)| format!("\"{}\" to \"{}\"", shown(old), shown(new)))
                        .collect();
                    out!(
                        "renamed fields of {name}, as an earlier input has fields of the same \
                         names: {}",
                        renamed.join(", ")
                    );
                }
                if !j.signatures_drawn.is_empty() {
                    out!(
                        "drew the signed signature fields of {name} onto its pages, as a \
                         signature covers only its own file: {}",
                        limarepdf_core::quoted_list(&j.signatures_drawn)
                    );
                }
            }
        }
        Cmd::Split {
            input,
            every,
            bookmarks,
            out_dir,
            overwrite,
            password,
        } => {
            let p = open(&input, &password)?;
            let stem = input
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("part")
                .to_string();
            let by = match bookmarks {
                Some(level) => SplitBy::Bookmarks(level),
                None => SplitBy::Every(every),
            };
            let name = |n, title: Option<&str>| out_dir.join(part_file_name(&stem, n, title));
            // Asked first, so that nothing is written when the document can't be split.
            not_taken(&[&input], &p.split_files(by, name)?, overwrite)?;
            std::fs::create_dir_all(&out_dir)?;
            let n = saved(p.split(by, name))?;
            out!("split into {n} files in {}", out_dir.display());
        }
        Cmd::Extract { io, pages } => run_edit(&io, |p| {
            let idx = parse_page_range(&pages, p.page_count())?;
            *p = p.extract(&idx)?;
            Ok(())
        })?,
        Cmd::Delete { io, pages } => run_edit(&io, |p| {
            let idx = parse_page_range(&pages, p.page_count())?;
            p.delete_pages(&idx)
        })?,
        Cmd::RemoveBlank { io, tolerance } => run_edit(&io, |p| {
            let gone = p.remove_blank_pages(tolerance)?;
            match gone.len() {
                0 => out!("no blank pages"),
                n => out!("removed {n} blank page(s): {}", format_page_range(&gone)),
            }
            Ok(())
        })?,
        Cmd::Rotate { io, pages, degrees } => run_edit(&io, |p| {
            let idx = parse_page_range(&pages, p.page_count())?;
            p.rotate_pages(&idx, degrees)
        })?,
        Cmd::Resize {
            io,
            pages,
            paper,
            orientation,
            keep_size,
            margins,
        } => run_edit(&io, |p| {
            let idx = parse_page_range(&pages, p.page_count())?;
            let r = limarepdf_core::Resize {
                paper,
                way: match orientation {
                    OrientationArg::Auto => limarepdf_core::PaperWay::AsEachPage,
                    OrientationArg::Portrait => limarepdf_core::PaperWay::Portrait,
                    OrientationArg::Landscape => limarepdf_core::PaperWay::Landscape,
                },
                fit: if keep_size {
                    limarepdf_core::ContentFit::KeepSize
                } else {
                    limarepdf_core::ContentFit::ScaleToFit
                },
                margins,
            };
            let done = p.resize_pages(&idx, &r)?;
            match done.resized.len() {
                0 => out!("the pages are already that size: nothing changed"),
                n => out!("resized {n} page(s)"),
            }
            if !done.cut.is_empty() {
                out!(
                    "content passes the paper's edges on page(s) {}: that part no longer shows (it stays in the file)",
                    format_page_range(&done.cut)
                );
            }
            Ok(())
        })?,
        Cmd::TrimMargins { io, pages } => run_edit(&io, |p| {
            let idx = parse_page_range(&pages, p.page_count())?;
            let t = p.trim_white_margins(&idx)?;
            match t.cropped.len() {
                0 => out!("no white margins to trim"),
                n => out!("trimmed {n} page(s): {}", format_page_range(&t.cropped)),
            }
            if !t.blank.is_empty() {
                out!(
                    "left blank page(s) {} as they were",
                    format_page_range(&t.blank)
                );
            }
            if !t.unsure.is_empty() {
                out!(
                    "left page(s) {} as they were: something on them can't be drawn, so where it ends isn't known",
                    format_page_range(&t.unsure)
                );
            }
            Ok(())
        })?,
        Cmd::InsertBlank {
            io,
            after,
            width,
            height,
        } => run_edit(&io, |p| p.insert_blank(after, width, height))?,
        Cmd::Images {
            inputs,
            output,
            size,
        } => {
            not_an_input(&inputs, &output)?;
            let mut p = Pdf::from_images(&read_all(&inputs)?, &size.opts())?;
            p.stamp_created()?;
            saved(p.save(&output))?;
            out!("wrote {} ({} pages)", output.display(), p.page_count());
        }
        Cmd::OptimizeScans {
            io,
            pages,
            mode,
            max_dpi,
            quality,
            no_deskew,
            no_despeckle,
        } => run_edit(&io, |p| {
            let idx = parse_page_range(&pages, p.page_count())?;
            let opts = ScanOptions {
                mode: match mode {
                    ScanModeArg::Auto => ScanMode::Auto,
                    ScanModeArg::Bw => ScanMode::BlackWhite,
                    ScanModeArg::Gray => ScanMode::Gray,
                    ScanModeArg::Color => ScanMode::Color,
                },
                max_dpi,
                jpeg_quality: quality,
                deskew: !no_deskew,
                despeckle: !no_despeckle,
            };
            let (mut before_all, mut after_all) = (0, 0);
            for (i, r) in p.optimize_scans(&idx, &opts)? {
                match r {
                    ScanResult::Optimized {
                        mode,
                        before,
                        after,
                        deskewed,
                        original_kept,
                    } => {
                        let kind = match mode {
                            ScanMode::BlackWhite => "black and white",
                            ScanMode::Gray => "greyscale",
                            _ => "colour",
                        };
                        let tilt = deskewed
                            .map(|a| format!(", straightened {a:.1}°"))
                            .unwrap_or_default();
                        let kept = if original_kept {
                            " (the original is also used elsewhere in the document, so the \
                             file keeps it too)"
                        } else {
                            ""
                        };
                        out!(
                            "page {}: {kind}, {} -> {}{tilt}{kept}",
                            i + 1,
                            kb(before),
                            kb(after)
                        );
                        before_all += before;
                        after_all += after;
                    }
                    ScanResult::SameImage(first) => out!(
                        "page {}: the same image as page {}, optimised with it",
                        i + 1,
                        first + 1
                    ),
                    ScanResult::Skipped(why) => out!("page {}: skipped: {why}", i + 1),
                }
            }
            out!("images: {} -> {}", kb(before_all), kb(after_all));
            Ok(())
        })?,
        Cmd::Reduce {
            io,
            pages,
            quality,
            jpeg_quality,
            keep_cropped,
        } => {
            let (mut p, original) = open_io(&io)?;
            // Saving a signed document adds the changes after what was signed, so it can
            // only grow; written whole, its signatures would break.
            if p.signature_count() > 0 {
                bail!(
                    "Signed documents keep exactly what was signed, so they can't be made smaller."
                );
            }
            let idx = parse_page_range(&pages, p.page_count())?;
            let quality = PictureQuality::from(quality);
            let delete_cropped = !keep_cropped;
            let r = p.reduce_pictures(
                &idx,
                &ReduceOptions {
                    quality,
                    jpeg_quality,
                    delete_cropped,
                },
            )?;
            // High fidelity with the cropped parts kept leaves the pictures as they are.
            if quality.ppi().is_some() || delete_cropped {
                out!(
                    "pictures made smaller: {}, {} -> {}",
                    r.pictures,
                    kb(r.before),
                    kb(r.after)
                );
                if delete_cropped {
                    out!("pictures with cropped areas deleted: {}", r.cut);
                }
                for (why, n) in &r.kept {
                    out!("kept as they are: {n}, {}", why.describe());
                }
            }
            save_edited(&io, &mut p, &original, false)?;
            let now = std::fs::metadata(&io.output).map(|m| m.len() as usize);
            match now {
                Ok(now) => out!(
                    "wrote {}: {} -> {}",
                    io.output.display(),
                    kb(original.len()),
                    kb(now)
                ),
                Err(_) => out!("wrote {}", io.output.display()),
            }
        }
        Cmd::Ocr {
            io,
            pages,
            again,
            areas,
            lang,
            language_folder,
        } => run_edit(&io, |p| {
            let ocr = ocr_in(lang, &language_folder)?;
            if !areas.is_empty() {
                let boxes = areas
                    .iter()
                    .map(|a| parse_area(a))
                    .collect::<Result<Vec<_>>>()?;
                return print_ocr(&p.ocr_areas(&boxes, &ocr)?, &areas);
            }
            let idx = parse_page_range(&pages, p.page_count())?;
            let done = match again {
                true => p.ocr_pages_again(&idx, &ocr)?,
                false => p.ocr_pages(&idx, &ocr)?,
            };
            print_ocr(&done, &[])
        })?,
        Cmd::OcrToText {
            io,
            pages,
            areas,
            lang,
            language_folder,
            standard_fonts,
        } => run_edit(&io, |p| {
            let ocr = ocr_in(lang, &language_folder)?;
            let fonts = match standard_fonts {
                true => EditableFonts::Standard,
                false => EditableFonts::Any,
            };
            if !areas.is_empty() {
                let boxes = areas
                    .iter()
                    .map(|a| parse_area(a))
                    .collect::<Result<Vec<_>>>()?;
                return print_ocr(&p.ocr_areas_to_text(&boxes, &ocr, fonts)?, &areas);
            }
            let idx = parse_page_range(&pages, p.page_count())?;
            print_ocr(&p.ocr_to_text(&idx, &ocr, fonts)?, &[])
        })?,
        Cmd::RemoveOcr { io, pages } => run_edit(&io, |p| {
            let idx = parse_page_range(&pages, p.page_count())?;
            print_ocr(&p.remove_recognised_text(&idx)?, &[])
        })?,
        Cmd::InsertImages {
            io,
            after,
            images,
            size,
        } => {
            not_an_input(&images, &io.output)?;
            let files = read_all(&images)?;
            run_edit(&io, |p| {
                p.insert_image_pages(after, &files, &size.opts()).map(drop)
            })?
        }
        Cmd::Crop { io, page, rect } => run_edit(&io, |p| {
            let v: Vec<f32> = rect
                .split(',')
                .map(finite)
                .collect::<Result<_, _>>()
                .context("--rect needs four numbers: left,bottom,right,top")?;
            if v.len() != 4 {
                bail!("--rect needs four numbers: left,bottom,right,top");
            }
            if page == 0 {
                bail!("pages are numbered from 1");
            }
            p.crop_page(page - 1, [v[0], v[1], v[2], v[3]])
        })?,
        Cmd::Reorder { io, order } => run_edit(&io, |p| {
            let o: Vec<usize> = order
                .split(',')
                .map(|x| x.trim().parse::<usize>().map(|n| n.wrapping_sub(1)))
                .collect::<Result<_, _>>()?;
            p.reorder(&o)
        })?,
        Cmd::Watermark {
            io,
            text,
            image,
            pages,
            size,
            scale,
            opacity,
            rotation,
            background,
        } => {
            not_an_input(image.as_slice(), &io.output)?;
            let image = match image {
                Some(path) => Some(
                    std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?,
                ),
                None => None,
            };
            run_edit(&io, |p| {
                let idx = parse_page_range(&pages, p.page_count())?;
                match image {
                    Some(image) => p.add_image_watermark(
                        &idx,
                        &ImageWatermark {
                            image,
                            scale: scale / 100.0,
                            opacity,
                            rotation,
                            foreground: !background,
                        },
                    ),
                    None => p.add_watermark(
                        &idx,
                        &Watermark {
                            text: text.unwrap_or_default(),
                            font_size: size,
                            opacity,
                            rotation,
                            foreground: !background,
                            ..Default::default()
                        },
                    ),
                }
            })?
        }
        Cmd::Redact {
            io,
            areas,
            texts,
            patterns,
            shapes,
            regexes,
            look,
            mark_only,
            apply,
            json,
        } => {
            let look = redact_look(&look)?;
            let forms = redact_patterns(&patterns, &shapes, &regexes)?;
            let found = Found {
                areas: &areas,
                texts: &texts,
                forms,
            };
            redact(&io, found, &look, mark_only, apply, json)?
        }
        Cmd::Sanitise {
            input,
            output,
            password,
            keep,
            also,
            list,
            break_signatures,
        } => {
            if let Some(output) = output.as_ref().filter(|_| !list) {
                not_an_input(&[&input], output)?;
            }
            let mut pdf = open(&input, &password)?;
            let signed = pdf.signature_count() > 0;
            if !list && !break_signatures && signed {
                bail!(
                    "{} is digitally signed, and removing hidden information means writing the \
                     whole file, which breaks the signatures (the signed version would \
                     otherwise still hold what is removed). Nothing was written. Add \
                     --break-signatures to go ahead.",
                    display_line(&input.display().to_string(), 300)
                );
            }
            if list {
                let found = pdf.find_hidden()?;
                for h in limarepdf_core::Hidden::ALL {
                    let n = found.count(h);
                    let mark = if h.default_on() { "" } else { "  (--also)" };
                    out!("{:<14} {n:>5}  {}{mark}", h.name(), h.label());
                }
                return Ok(());
            }
            let kinds = |s: &str| -> Result<Vec<limarepdf_core::Hidden>> {
                s.split(',')
                    .filter(|x| !x.trim().is_empty())
                    .map(|x| {
                        limarepdf_core::Hidden::parse(x).with_context(|| format!("no kind {x:?}"))
                    })
                    .collect()
            };
            let (keep, also) = (kinds(&keep)?, kinds(&also)?);
            let what: Vec<limarepdf_core::Hidden> = limarepdf_core::Hidden::ALL
                .into_iter()
                .filter(|h| (h.default_on() && !keep.contains(h)) || also.contains(h))
                .collect();
            let rep = pdf.remove_hidden(&what).map_err(|e| {
                if e.is::<limarepdf_core::LayersDamaged>() {
                    anyhow!(
                        "Part of this document is damaged, so LimarePDF can't check all of it \
                         for hidden layers. Nothing was changed. To remove the other kinds of \
                         information, run it again with --keep hidden-layers."
                    )
                } else {
                    e
                }
            })?;
            if rep.removed.is_empty() {
                out!("nothing to remove");
            }
            for (h, n) in &rep.removed {
                out!("removed {n:>5}  {}", h.label());
            }
            for note in rep.notes() {
                out!("{note}");
            }
            let output = output.context("--output is needed")?;
            pdf.stamp_modified()?;
            saved(pdf.save(&output))?;
            if signed {
                eprintln!(
                    "warning: the whole file was written, so the signatures in {} are broken",
                    display_line(&output.display().to_string(), 300)
                );
            }
            out!("wrote {}", output.display());
        }
        Cmd::Stamp {
            io,
            kind,
            text,
            signature,
            style,
            color,
            image,
            pages,
            at,
            scale,
            date,
            author,
        } => {
            if !(scale > 0.0 && scale.is_finite()) {
                bail!("--scale must be above 0");
            }
            if color.is_some() && text.is_none() && signature.is_none() {
                bail!("--color is for --text stamps and signatures only");
            }
            let style = SignStyle::from_number(style).context("--style is 1, 2, 3 or 4")?;
            not_an_input(image.as_slice(), &io.output)?;
            let image = match image {
                Some(path) => Some(
                    std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?,
                ),
                None => None,
            };
            let stamp = match (&image, &text) {
                (Some(bytes), _) => Stamp::Picture(bytes),
                (None, None) if signature.is_some() => Stamp::Signature {
                    art: SignArt::Typed {
                        text: signature.as_deref().unwrap_or_default(),
                        style,
                    },
                    role: SignRole::Signature,
                    color: match color {
                        Some(c) => InkColor::from_name(&c)
                            .with_context(|| format!("a signature is black or blue, not {c:?}"))?,
                        None => InkColor::Black,
                    },
                    date,
                },
                (None, Some(text)) => Stamp::Custom {
                    text,
                    color: match color {
                        Some(c) => StampColor::from_name(&c)
                            .with_context(|| format!("no colour called {c:?}"))?,
                        None => StampColor::Red,
                    },
                    name_and_date: date,
                },
                (None, None) => {
                    let name = kind.unwrap_or_default();
                    Stamp::Text {
                        kind: StampKind::from_name(&name)
                            .with_context(|| format!("no stamp called {name:?}"))?,
                        name_and_date: date,
                    }
                }
            };
            let at = match at {
                Some(s) => {
                    let (x, y) = s.split_once(',').context("--at takes X,Y")?;
                    Some((finite(x)?, finite(y)?))
                }
                None => None,
            };
            let (w, h) = stamp.size(&author)?;
            let (w, h) = (w * scale / 100.0, h * scale / 100.0);
            run_edit(&io, |p| {
                for i in parse_page_range(&pages, p.page_count())? {
                    let (x, y) = match at {
                        Some(xy) => xy,
                        None => (p.page_size(i)?.0 - 36.0 - w / 2.0, 36.0 + h / 2.0),
                    };
                    let r = [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0];
                    p.add_stamp(i, &stamp, StampPlace::Fill(r), &author)?;
                }
                Ok(())
            })?
        }
        Cmd::HeaderFooter {
            io,
            pages,
            header_left,
            header_center,
            header_right,
            footer_left,
            footer_center,
            footer_right,
            size,
        } => run_edit(&io, |p| {
            let idx = parse_page_range(&pages, p.page_count())?;
            p.add_header_footer(
                &idx,
                &HeaderFooter {
                    header: [
                        some(&header_left),
                        some(&header_center),
                        some(&header_right),
                    ],
                    footer: [
                        some(&footer_left),
                        some(&footer_center),
                        some(&footer_right),
                    ],
                    font_size: size,
                    ..Default::default()
                },
            )
        })?,
        Cmd::Bates {
            io,
            pages,
            prefix,
            suffix,
            digits,
            start,
        } => run_edit(&io, |p| {
            let idx = parse_page_range(&pages, p.page_count())?;
            p.add_header_footer(
                &idx,
                &HeaderFooter {
                    header: Default::default(),
                    footer: Default::default(),
                    bates: Some(Bates {
                        prefix,
                        suffix,
                        digits,
                        start,
                    }),
                    ..Default::default()
                },
            )
        })?,
        Cmd::Encrypt {
            io,
            user_password,
            owner_password,
            cipher,
            no_print,
            no_copy,
            no_modify,
        } => {
            let restrictions = Restrictions {
                print: !no_print,
                copy: !no_copy,
                modify: !no_modify,
                ..Default::default()
            };
            // Core writes a random permissions password for an empty one, which is right for
            // one left out. One given empty asks for what can't be had: permissions
            // withdrawn that the empty password gives back.
            if owner_password.as_deref() == Some("") && restrictions != Restrictions::default() {
                bail!(
                    "an empty --owner-password would let anyone put back what the --no-… \
                     options withdraw: give a password, or leave --owner-password out, and a \
                     random one nobody is told is used"
                );
            }
            run_edit(&io, |p| {
                p.set_encryption(Some(Encryption {
                    user_password,
                    owner_password: owner_password.unwrap_or_default(),
                    cipher: match cipher {
                        CipherArg::Rc4_40 => Cipher::Rc4_40,
                        CipherArg::Rc4_128 => Cipher::Rc4_128,
                        CipherArg::Aes128 => Cipher::Aes128,
                        CipherArg::Aes256 => Cipher::Aes256,
                    },
                    restrictions,
                }));
                Ok(())
            })?
        }
        Cmd::Decrypt { io } => run_edit(&io, |_| Ok(()))?,
        Cmd::Verify {
            input,
            json,
            password,
            trust_file,
            require_trusted,
            online,
            signed_version,
            output,
        } => {
            if let Some(output) = &output {
                // The trust list read is LimarePDF's own when none is named.
                let trusted = trust_file.clone().or_else(TrustList::default_path);
                let read: Vec<_> = std::iter::once(&input).chain(&trusted).collect();
                not_an_input(&read, output)?;
            }
            let bytes =
                std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
            let trust = trust_for_checking(&trust_file)?;
            let mut rep =
                limarepdf_core::verify_signatures(&bytes, password_for(&password), &trust)?;
            if online {
                let found = rep.ask_online(&trust);
                rep.add_online(found, &trust);
            }
            if let (Some(n), Some(output)) = (signed_version, output) {
                let s = n
                    .checked_sub(1)
                    .and_then(|i| rep.signatures.get(i))
                    .with_context(|| {
                        format!(
                            "there is no signature {n}; the file has {}",
                            rep.signatures.len()
                        )
                    })?;
                if let SigStatus::Broken(why) = &s.status {
                    bail!(
                        "signature {n} is broken ({}), so it has no genuine signed version",
                        display_line(why, 300)
                    );
                }
                let len = s.signed_len.with_context(|| {
                    format!("LimarePDF can't tell which version signature {n} signed")
                })?;
                // A new file renamed into place, so a name that is a link to the input (or to
                // anything else) never has its bytes cut short (audit R16).
                saved(limarepdf_core::write_file(&output, &bytes[..len]))
                    .with_context(|| format!("writing {}", output.display()))?;
                out!(
                    "Saved the version signature {n} signed ({len} of {} bytes) to {}",
                    bytes.len(),
                    output.display()
                );
                if let SigStatus::CantCheck(why) = &s.status {
                    out!(
                        "Note: LimarePDF couldn't check signature {n} ({}), so this may not be what was signed.",
                        display_line(why, 300)
                    );
                }
                return Ok(());
            }
            if json {
                out!("{}", serde_json::to_string_pretty(&verify_json(&rep))?);
            } else {
                print_verify(&input, &rep, online)?;
            }
            if !rep.all_ok() || (require_trusted && !rep.all_trusted()) {
                std::process::exit(1)
            }
        }
        Cmd::OcrLanguage { cmd } => run_ocr_language(cmd)?,
        Cmd::Trust { cmd } => run_trust(cmd)?,
        Cmd::Id { cmd } => run_id(cmd)?,
        Cmd::Sign {
            input,
            output,
            password: document_password,
            id,
            field,
            page,
            rect,
            reason,
            location,
            certify,
            lock_document,
            image,
            crop,
            style,
            timestamp,
            password_file,
            folder,
        } => {
            let timestamp = (timestamp.as_deref())
                .map(limarepdf_core::TimestampServer::parse)
                .transpose()?;
            let place = match (field, page, rect) {
                (Some(name), _, _) => SignPlace::Field(name),
                (None, Some(page), Some(rect)) => {
                    let bad = || format!("--rect {rect:?} should be X,Y,W,H");
                    let v: Vec<f32> = rect
                        .split(',')
                        .map(finite)
                        .collect::<Result<_, _>>()
                        .with_context(bad)?;
                    if page == 0 || v.len() != 4 {
                        bail!("{}", bad());
                    }
                    SignPlace::NewBox {
                        page: page - 1,
                        rect: [v[0], v[1], v[0] + v[2], v[1] + v[3]],
                    }
                }
                _ => bail!("say where to sign: --field NAME, or --page N with --rect X,Y,W,H"),
            };
            let style = SignStyle::from_number(style).context("--style is 1, 2, 3 or 4")?;
            let read: Vec<_> = std::iter::once(&input)
                .chain(&image)
                .chain(&password_file)
                .collect();
            not_an_input(&read, &output)?;
            let picture = match &image {
                Some(path) => Some(
                    std::fs::read(path).with_context(|| format!("reading {}", path.display()))?,
                ),
                None => None,
            };
            let crop = match (&crop, &picture) {
                (Some(c), Some(b)) => Some(picture_part(c, b)?),
                _ => None,
            };
            let bytes =
                std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
            // The document's password and its own security settings, before the ID's
            // password is asked for.
            let document_password = password_for(&document_password);
            let opened = Pdf::from_bytes(&bytes, document_password)?;
            if let Some(why) = limarepdf_core::signing_not_allowed(
                &opened,
                document_password,
                &place,
                certify.is_some(),
            ) {
                bail!("{why}: give it with --password or --document-password-file");
            }
            drop(opened);
            let store = id_store(&folder)?;
            let chosen = match &id {
                Some(which) => store.find(which)?,
                None => store.default_id().context(
                    "you have no digital ID yet: make one with `limarepdf-cli id create` or import one \
                     with `limarepdf-cli id import`",
                )?,
            };
            not_an_input(&[&chosen.path], &output)?;
            let label = limarepdf_core::display_line(chosen.cert.display_name(), 80);
            if chosen.cert.expired() {
                bail!(
                    "the digital ID \"{label}\" expired on {}; LimarePDF doesn't sign with expired IDs",
                    chosen.cert.not_after.format("%Y-%m-%d")
                );
            }
            let password = read_password(&password_file, &format!("Password of \"{label}\": "))?;
            let unlocked = store.unlock(&chosen, &password)?;
            drop(password);
            let name = unlocked.cert.display_name().to_string();
            let art = match &picture {
                Some(b) => Some(SignArt::Picture {
                    bytes: b,
                    clear_paper: true,
                    crop,
                }),
                None if style != SignStyle::Caveat => Some(SignArt::Typed { text: &name, style }),
                None => None,
            };
            let signed = limarepdf_core::sign_document(
                &bytes,
                None,
                &SignRequest {
                    id: &unlocked,
                    place,
                    reason,
                    location,
                    certify: certify.map(|c| match c {
                        CertifyLevel::NoChanges => Permissions::NoChanges,
                        CertifyLevel::Forms => Permissions::FormFilling,
                        CertifyLevel::Comments => Permissions::FormFillingAndComments,
                    }),
                    lock_document,
                    art,
                    accept_disallowed: false,
                    password: document_password,
                    timestamp: timestamp.as_ref(),
                },
            )?;
            saved(limarepdf_core::write_file(&output, &signed.bytes))?;
            // The PDF is written: a default that can't be kept is said apart from it.
            let default = store.set_default(&chosen);
            let what = if certify.is_some() {
                "Certified"
            } else {
                "Signed"
            };
            let locked = if lock_document {
                ", locking the document"
            } else {
                ""
            };
            let stamped = match &timestamp {
                Some(s) => format!(
                    ", with a timestamp from {}",
                    limarepdf_core::display_line(s.host(), 80)
                ),
                None => String::new(),
            };
            out!(
                "{what} as \"{label}\" in the field \"{}\"{locked}{stamped}; wrote {}.",
                limarepdf_core::display_line(&signed.field, 80),
                output.display()
            );
            if let Err(e) = default {
                match e.downcast_ref::<limarepdf_core::NotConfirmed>() {
                    Some(n) => eprintln!(
                        "warning: your system couldn't confirm that the ID is now the default \
                         for signing is safely on disk ({})",
                        n.why
                    ),
                    None => eprintln!(
                        "warning: the ID couldn't be kept as the default for signing: {e:#}"
                    ),
                }
            }
            if signed.rewritten {
                out!(
                    "The file's structure was damaged, or other PDF apps may show it \
                     differently, so it was written out in full, as LimarePDF shows it, before \
                     signing."
                );
            }
            if signed.finished_items > 0 {
                out!(
                    "{} fill-and-sign item(s) were drawn into the pages first.",
                    signed.finished_items
                );
            }
            if chosen.cert.self_issued {
                out!(
                    "Others see you as an unknown signer until they trust your certificate: send \
                     it with `limarepdf-cli id export {} -o {}.cer`.",
                    chosen.name,
                    chosen.name
                );
            }
        }
        Cmd::AddValidation {
            input,
            output,
            password,
            trust_file,
            timestamp,
        } => {
            let timestamp = (timestamp.as_deref())
                .map(limarepdf_core::TimestampServer::parse)
                .transpose()?;
            // The trust list read is LimarePDF's own when none is named.
            let trusted = trust_file.clone().or_else(TrustList::default_path);
            let read: Vec<_> = std::iter::once(&input).chain(&trusted).collect();
            not_an_input(&read, &output)?;
            let bytes =
                std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
            let trust = trust_for_checking(&trust_file)?;
            let req = limarepdf_core::ValidationRequest {
                password: password_for(&password),
                trust: &trust,
                timestamp: timestamp.as_ref(),
            };
            let v = limarepdf_core::add_validation(&bytes, &req)?;
            saved(limarepdf_core::write_file(&output, &v.bytes))
                .with_context(|| format!("writing {}", output.display()))?;
            let a = v.added;
            let lists = [
                (a.certs, "certificate", "certificates"),
                (a.ocsps, "OCSP answer", "OCSP answers"),
                (a.crls, "revocation list", "revocation lists"),
            ];
            let mut what: Vec<String> = (lists.into_iter())
                .filter(|(n, _, _)| *n > 0)
                .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
                .collect();
            if let (Some(s), Some(_)) = (&timestamp, &v.timestamp) {
                let host = limarepdf_core::display_line(s.host(), 80);
                what.push(format!("a document timestamp from {host}"));
            }
            out!("Added {}; wrote {}.", and_list(&what), output.display());
            print_offline(&v.signatures)?;
        }
        Cmd::Search {
            input,
            query,
            password,
            boxes,
            match_case,
            whole_words,
        } => {
            let p = open(&input, &password)?;
            let options = limarepdf_core::SearchOptions {
                match_case,
                whole_words,
            };
            let hits = p.search_with(&query, options)?;
            for h in &hits {
                out!("page {}: {}", h.page + 1, shown(&h.snippet.to_string()));
            }
            out!("{}", limarepdf_core::match_count(hits.len()));
            warn_scans(&p);
            if boxes {
                for (i, b) in hits.iter().flat_map(|h| &h.boxes) {
                    out!(
                        "page {} [{:.1} {:.1} {:.1} {:.1}]",
                        i + 1,
                        b[0],
                        b[1],
                        b[2],
                        b[3]
                    );
                }
            }
        }
        Cmd::Objects {
            input,
            pages,
            password,
        } => {
            let p = open(&input, &password)?;
            for i in parse_page_range(&pages, p.page_count())? {
                out!("--- page {} ---", i + 1);
                for o in p.page_objects(i)? {
                    // A turned object says how far, clockwise, to a tenth of a degree (#238).
                    let turned = match (o.turn * 10.0).round() / 10.0 {
                        0.0 | 360.0 => String::new(),
                        t => format!(" turned {t}°"),
                    };
                    // A cropped picture's box is the part that shows (#239).
                    let cropped = if o.uncropped.is_some() {
                        " cropped"
                    } else {
                        ""
                    };
                    out!(
                        "#{:<3} {:?}{} [{:.1} {:.1} {:.1} {:.1}]{}{} {}",
                        o.id,
                        o.kind,
                        if o.hidden { " (hidden)" } else { "" },
                        o.bbox[0],
                        o.bbox[1],
                        o.bbox[2],
                        o.bbox[3],
                        turned,
                        cropped,
                        o.text
                            .as_deref()
                            .map(|t| format!(
                                "{:?} ({} {:.1}pt{})",
                                t,
                                shown(o.font_name.as_deref().unwrap_or_default()),
                                o.font_size.unwrap_or(0.0),
                                // A line in more than one style: its first part's.
                                if o.spans.iter().any(|s| !s.looks_like(&o.spans[0])) {
                                    ", mixed"
                                } else {
                                    ""
                                }
                            ))
                            .unwrap_or_default()
                    );
                    // Recognised words to check (#353), on a line of their own.
                    if let (false, Some(text)) = (o.uncertain.is_empty(), o.text.as_deref()) {
                        let chars: Vec<char> = text.chars().collect();
                        let words: Vec<String> = (o.uncertain.iter())
                            .map(|&(a, b)| {
                                let word = chars.get(a..b).unwrap_or_default();
                                format!("{:?}", word.iter().collect::<String>())
                            })
                            .collect();
                        out!("     uncertain: {}", words.join(", "));
                    }
                }
            }
        }
        Cmd::Form { cmd } => match cmd {
            FormCmd::List {
                input,
                json,
                password,
            } => form_list(&input, json, &password)?,
            FormCmd::Fill {
                io,
                set,
                values,
                row,
                partial,
                flatten,
            } => form_fill(&io, &set, &values, row, partial, flatten)?,
            FormCmd::Export {
                input,
                output,
                format,
                password,
            } => form_export(&input, &output, format, &password)?,
            FormCmd::Gather {
                inputs,
                output,
                append,
                password,
            } => form_gather(&inputs, &output, append, password_for(&password))?,
            FormCmd::Reset { io } => run_edit(&io, |p| p.reset_form())?,
            FormCmd::Flatten { io, pages } => {
                let (mut p, original) = open_io(&io)?;
                if p.xfa_only() {
                    bail!("{XFA_ONLY}");
                }
                if p.form_fields().is_empty() {
                    bail!("{} has no form fields", io.input.display());
                }
                let idx = match pages {
                    Some(r) => Some(parse_page_range(&r, p.page_count())?),
                    None => None,
                };
                let n = p.flatten_form(idx.as_deref())?;
                save_edited(&io, &mut p, &original, false)?;
                out!(
                    "flattened {n} field widget(s); wrote {}",
                    io.output.display()
                );
            }
        },
        Cmd::Labels { cmd } => match cmd {
            LabelsCmd::List { input, password } => {
                let p = open(&input, &password)?;
                let (ranges, labels) = (p.label_ranges(), p.page_labels());
                let Some(labels) = labels else {
                    out!("no page labels");
                    return Ok(());
                };
                // Pages before the first range are numbered plainly.
                let mut starts: Vec<usize> = ranges.iter().map(|r| r.page).collect();
                if starts.first() != Some(&0) {
                    starts.insert(0, 0);
                }
                for (k, &s) in starts.iter().enumerate() {
                    let e = starts.get(k + 1).map_or(labels.len(), |&n| n) - 1;
                    let pages = format_page_range(&(s..=e).collect::<Vec<_>>());
                    match s == e {
                        true => out!("{pages:<12} {}", shown(&labels[s])),
                        false => {
                            out!("{pages:<12} {} to {}", shown(&labels[s]), shown(&labels[e]))
                        }
                    }
                }
            }
            LabelsCmd::Set {
                io,
                from,
                style,
                prefix,
                start,
            } => run_edit(&io, |p| {
                if from == 0 || from > p.page_count() {
                    bail!(
                        "page {from} does not exist (document has {})",
                        p.page_count()
                    );
                }
                let style = match style {
                    LabelStyleArg::Decimal => Some(LabelStyle::Decimal),
                    LabelStyleArg::LowerRoman => Some(LabelStyle::LowerRoman),
                    LabelStyleArg::UpperRoman => Some(LabelStyle::UpperRoman),
                    LabelStyleArg::LowerLetters => Some(LabelStyle::LowerLetters),
                    LabelStyleArg::UpperLetters => Some(LabelStyle::UpperLetters),
                    LabelStyleArg::None => None,
                };
                p.set_label_range(LabelRange {
                    page: from - 1,
                    style,
                    prefix,
                    first: start.max(1),
                })
            })?,
            LabelsCmd::Remove { io } => run_edit(&io, |p| p.set_label_ranges(&[]))?,
        },
        Cmd::ViewPrefs { cmd } => match cmd {
            ViewPrefsCmd::List { input, password } => {
                let p = open(&input, &password)?;
                let prefs = p.view_prefs();
                let labels = p.page_labels();
                let page = prefs.page.map(|n| match &labels {
                    Some(l) if l[n] != (n + 1).to_string() => {
                        format!("{} (label {})", n + 1, shown(&l[n]))
                    }
                    _ => (n + 1).to_string(),
                });
                out!("layout: {}", prefs.layout.map_or("not set", |l| l.name()));
                out!("panel:  {}", prefs.panel.map_or("not set", |s| s.name()));
                out!("page:   {}", page.as_deref().unwrap_or("not set"));
            }
            ViewPrefsCmd::Set {
                io,
                layout,
                panel,
                page,
            } => run_edit(&io, |p| {
                let mut prefs = p.view_prefs();
                if let Some(l) = layout {
                    prefs.layout = match l {
                        OpenLayoutArg::Continuous => Some(OpenLayout::Continuous),
                        OpenLayoutArg::Facing => Some(OpenLayout::Facing),
                        OpenLayoutArg::FacingCover => Some(OpenLayout::FacingCover),
                        OpenLayoutArg::Single => Some(OpenLayout::Single),
                        OpenLayoutArg::None => None,
                    };
                }
                if let Some(s) = panel {
                    prefs.panel = match s {
                        OpenPanelArg::Pages => Some(OpenPanel::Pages),
                        OpenPanelArg::Bookmarks => Some(OpenPanel::Bookmarks),
                        OpenPanelArg::None => None,
                    };
                }
                if let Some(n) = page {
                    prefs.page = match n {
                        OpenPageArg::Page(n) => Some(n - 1),
                        OpenPageArg::None => None,
                    };
                }
                p.set_view_prefs(&prefs)
            })?,
            ViewPrefsCmd::Clear { io } => {
                run_edit(&io, |p| p.set_view_prefs(&ViewPrefs::default()))?
            }
        },
        Cmd::Bookmarks { cmd } => match cmd {
            BookmarksCmd::List { input, password } => {
                let p = open(&input, &password)?;
                let items = p.outline();
                if items.is_empty() {
                    out!("no bookmarks");
                }
                let width = items.len().to_string().len();
                for (n, item) in items.iter().enumerate() {
                    let page = item.page.map_or("-".into(), |p| (p + 1).to_string());
                    let indent = "  ".repeat(item.depth);
                    out!(
                        "{:>width$}  p. {page:<5} {indent}{}",
                        n + 1,
                        shown(&item.title)
                    );
                }
            }
            BookmarksCmd::Add {
                io,
                title,
                page,
                place,
            } => run_edit(&io, |p| {
                let place = place.place()?;
                if page == 0 {
                    bail!("pages are numbered from 1");
                }
                p.add_bookmark(&title, page - 1, place).map(|_| ())
            })?,
            BookmarksCmd::Move { io, number, place } => run_edit(&io, |p| {
                let place = place.place()?;
                p.move_bookmark(bookmark_index(number)?, place).map(|_| ())
            })?,
            BookmarksCmd::Rename { io, number, title } => {
                run_edit(&io, |p| p.rename_bookmark(bookmark_index(number)?, &title))?
            }
            BookmarksCmd::Remove { io, number } => {
                run_edit(&io, |p| p.remove_bookmark(bookmark_index(number)?))?
            }
        },
        Cmd::Annot { cmd } => match cmd {
            AnnotCmd::List {
                input,
                pages,
                json,
                password,
            } => annot_list(&input, &pages, json, &password)?,
            AnnotCmd::Remove {
                io,
                pages,
                kinds,
                author,
            } => {
                let (mut p, original) = open_io(&io)?;
                let pages = match pages {
                    Some(r) => Some(parse_page_range(&r, p.page_count())?),
                    None => None,
                };
                let kinds: Option<Vec<AnnotKind>> = kinds.map(|k| {
                    k.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(AnnotKind::parse)
                        .collect()
                });
                let n = p.remove_annotations(pages.as_deref(), |a| {
                    kinds.as_ref().is_none_or(|k| k.contains(&a.kind))
                        && author.as_ref().is_none_or(|w| *w == a.author)
                })?;
                save_edited(&io, &mut p, &original, false)?;
                out!("removed {n} annotation(s); wrote {}", io.output.display());
            }
            AnnotCmd::Flatten { io, pages } => {
                let (mut p, original) = open_io(&io)?;
                let idx = match pages {
                    Some(r) => Some(parse_page_range(&r, p.page_count())?),
                    None => None,
                };
                let done = p.flatten_annotations(idx.as_deref())?;
                save_edited(&io, &mut p, &original, false)?;
                // What it can't draw stays as it was, rather than being lost (H-06).
                if !done.kept.is_empty() {
                    let mut on = done.kept.clone();
                    on.dedup();
                    eprintln!(
                        "warning: {} annotation(s) LimarePDF can't draw were left as they were \
                         ({} {})",
                        done.kept.len(),
                        if on.len() == 1 { "page" } else { "pages" },
                        format_page_range(&on)
                    );
                }
                out!(
                    "flattened {} annotation(s); wrote {}",
                    done.drawn,
                    io.output.display()
                );
            }
        },
        Cmd::Printers { paper } => {
            let list = print::printers()?;
            if list.is_empty() {
                out!("no printers are set up");
            }
            for p in list {
                out!("{}{}", p.name, if p.default { " (default)" } else { "" });
                if !paper {
                    continue;
                }
                let sizes = match print::papers(&p.name) {
                    Ok(sizes) => sizes,
                    Err(e) => {
                        eprintln!(
                            "warning: couldn't read the paper sizes of {}: {e:#}",
                            p.name
                        );
                        continue;
                    }
                };
                for (i, s) in sizes.papers.iter().enumerate() {
                    let default = if sizes.default == Some(i) {
                        ", default"
                    } else {
                        ""
                    };
                    out!("  {}{default}", s.label);
                }
                if sizes.papers.iter().all(|s| s.margins.is_none()) {
                    out!("  (the printer doesn't say how near the edges it can print)");
                }
            }
        }
        Cmd::Print {
            input,
            printer,
            pages,
            copies,
            sides,
            paper,
            orientation,
            scale,
            pages_per_sheet,
            page_order,
            borders,
            booklet,
            binding,
            booklet_sides,
            as_image,
            password,
        } => {
            let own = [
                (binding.is_some(), "--binding"),
                (booklet_sides.is_some(), "--booklet-sides"),
            ];
            if let Some((_, flag)) = own.iter().find(|(given, _)| *given && !booklet) {
                bail!("{flag} is for a booklet: add --booklet");
            }
            let set = [
                (pages_per_sheet > 1, "--pages-per-sheet"),
                (page_order.is_some(), "--page-order"),
                (borders, "--borders"),
                (scale.is_some(), "--scale"),
                (orientation.is_some(), "--orientation"),
            ];
            if let Some((_, flag)) = set.iter().find(|(given, _)| *given && booklet) {
                bail!(
                    "{flag} doesn't go with --booklet: a booklet sets this itself, two pages a \
                     side in folding order, each fitted to its half of the sheet"
                );
            }
            if booklet && sides.is_some() {
                bail!(
                    "--sides doesn't go with --booklet: a booklet prints both sides flipped on \
                     the short edge. For a printer that prints one side, print with \
                     --booklet-sides fronts, put the sheets back in, then --booklet-sides backs"
                );
            }
            if pages_per_sheet > 1 && scale.is_some() {
                bail!(
                    "--scale is for one page a sheet: with --pages-per-sheet {pages_per_sheet} \
                     each page is fitted to its place on the sheet"
                );
            }
            let several = [
                (page_order.is_some(), "--page-order"),
                (borders, "--borders"),
            ];
            if let Some((_, flag)) = several.iter().find(|(given, _)| *given) {
                if pages_per_sheet == 1 {
                    bail!(
                        "{flag} is for more than one page a sheet: add --pages-per-sheet with \
                         2, 4, 6, 9 or 16"
                    );
                }
            }
            let mut p = open(&input, &password)?;
            let idx = parse_page_range(&pages, p.page_count())?;
            // The app asks; here the fields are named instead.
            let blank = p.unprintable_fields(&idx);
            if !blank.is_empty() {
                let (these, their) = match blank.len() {
                    1 => ("this field", "its value"),
                    _ => ("these fields", "their values"),
                };
                bail!(
                    "{these} wouldn't show on paper, because LimarePDF can't draw {their}: {}. \
                     Nothing was sent to the printer.",
                    limarepdf_core::quoted_list(&blank)
                );
            }
            let paper = match &paper {
                Some(name) => print::paper_named(printer.as_deref(), name)?,
                None => print::printer_paper(printer.as_deref()).context(
                    "couldn't find out which paper the printer takes; name one with --paper",
                )?,
            };
            let setup = print::PageSetup {
                paper,
                orientation: match orientation.unwrap_or(OrientationArg::Auto) {
                    OrientationArg::Auto => print::Orientation::Automatic,
                    OrientationArg::Portrait => print::Orientation::Portrait,
                    OrientationArg::Landscape => print::Orientation::Landscape,
                },
                scale: scale.unwrap_or_default(),
                per_sheet: print::PerSheet {
                    pages: pages_per_sheet,
                    order: match page_order.unwrap_or(PageOrderArg::Across) {
                        PageOrderArg::Across => print::PageOrder::Across,
                        PageOrderArg::AcrossFromRight => print::PageOrder::AcrossFromRight,
                        PageOrderArg::Down => print::PageOrder::Down,
                        PageOrderArg::DownFromRight => print::PageOrder::DownFromRight,
                    },
                    borders,
                },
                booklet: booklet.then(|| print::Booklet {
                    binding: match binding.unwrap_or(BindingArg::Left) {
                        BindingArg::Left => print::Binding::Left,
                        BindingArg::Right => print::Binding::Right,
                    },
                    sides: match booklet_sides.unwrap_or(BookletSidesArg::Both) {
                        BookletSidesArg::Both => print::BookletSides::Both,
                        BookletSidesArg::Fronts => print::BookletSides::Fronts,
                        BookletSidesArg::Backs => print::BookletSides::Backs,
                    },
                }),
            };
            let sizes = p.page_sizes();
            let sizes: Vec<(f32, f32)> = idx.iter().map(|&i| sizes[i]).collect();
            let plan = print::sheets(&sizes, &setup);
            let placed = plan.iter().flat_map(|s| &s.pages);
            let mut cut: Vec<usize> = placed
                .filter(|(_, at)| at.cut)
                .map(|(i, _)| idx[*i])
                .collect();
            cut.sort_unstable();
            if !cut.is_empty() {
                let (pages, reach, its) = match cut.len() {
                    1 => ("page", "reaches", "its"),
                    _ => ("pages", "reach", "their"),
                };
                eprintln!(
                    "warning: at this scale {pages} {} {reach} past the printable area of {}, \
                     so {its} edges won't print",
                    format_page_range(&cut),
                    setup.paper.label
                );
            }
            let opts = print::PrintOptions {
                printer,
                copies,
                sides: match sides.unwrap_or(SidesArg::One) {
                    SidesArg::One => print::Sides::One,
                    SidesArg::LongEdge => print::Sides::LongEdge,
                    SidesArg::ShortEdge => print::Sides::ShortEdge,
                },
                as_image,
                title: input
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                paper: Some(setup.paper),
                orientation: setup.orientation,
                scale: setup.scale,
                per_sheet: setup.per_sheet,
                booklet: setup.booklet,
            };
            out!("{}", p.print(&idx, &opts)?);
        }
        Cmd::Text {
            input,
            pages,
            password,
        } => {
            let p = open(&input, &password)?;
            let pages = parse_page_range(&pages, p.page_count())?;
            for (i, text) in pages.iter().zip(p.page_texts(&pages)) {
                out!("--- page {} ---\n{}", i + 1, text);
            }
        }
        Cmd::Render {
            input,
            pages,
            dpi,
            format,
            quality,
            out_dir,
            overwrite,
            password,
        } => {
            // As the app shows it (NoView annotations hidden, missing annotation and field
            // drawings added, pictures that can't be drawn left out). A file the document
            // reader can't open is refused, as the app refuses it (PB-93).
            let mut pdf = open(&input, &password)?;
            let hp = render::load(pdf.render_snapshot()?, None)?;
            let n = render::Renderer::new(&hp).page_count();
            let idx = parse_page_range(&pages, n)?;
            let stem = input
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("page")
                .to_string();
            let format = match format {
                FormatArg::Png => render::ImageFormat::Png,
                FormatArg::Jpeg => render::ImageFormat::Jpeg(quality),
            };
            let files: Vec<PathBuf> = render::image_names(&idx, &stem, format)
                .iter()
                .map(|n| out_dir.join(n))
                .collect();
            not_taken(&[&input], &files, overwrite)?;
            let t = std::time::Instant::now();
            let mut missing = std::collections::BTreeSet::new();
            let written =
                render::write_images(&hp, &idx, dpi, format, &out_dir, &stem, &mut missing);
            // What the images written lack, as the app's notices say it, on one line
            // (PB-82).
            let n = render::notices(&missing);
            let lacking: Vec<String> = [n.parts, n.fonts].into_iter().flatten().collect();
            let wrote = match &written {
                Ok(_) => true,
                Err(e) => e.is::<limarepdf_core::NotConfirmed>(),
            };
            if wrote && !lacking.is_empty() {
                eprintln!("warning: {}", lacking.join(" "));
            }
            saved(written)?;
            out!("rendered {} page(s) in {:.2?}", idx.len(), t.elapsed());
            let blank = pdf.unshown_fields(&idx);
            if !blank.is_empty() {
                let (these, their) = match blank.len() {
                    1 => ("this field is", "its value"),
                    _ => ("these fields are", "their values"),
                };
                eprintln!(
                    "warning: {these} empty in the images, because LimarePDF can't draw {their}: {}",
                    limarepdf_core::quoted_list(&blank)
                );
            }
        }
        Cmd::SaveImages {
            input,
            out_dir,
            overwrite,
            password,
        } => {
            let pdf = open(&input, &password)?;
            let stem = input
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("document")
                .to_string();
            let names = pdf.picture_names(&stem)?;
            if names.is_empty() {
                out!("no pictures to save");
                return Ok(());
            }
            let files: Vec<PathBuf> = names.iter().map(|n| out_dir.join(n)).collect();
            not_taken(&[&input], &files, overwrite)?;
            let done = saved(pdf.save_all_pictures(&out_dir, &stem))?;
            out!(
                "saved {} picture(s) to {}",
                done.written.len(),
                out_dir.display()
            );
            for (name, why) in &done.failed {
                eprintln!("warning: {name} not saved: {why}");
            }
            if !done.failed.is_empty() {
                bail!("{} picture(s) couldn't be saved", done.failed.len());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn guard_turns_panics_into_errors() {
        assert_eq!(super::guard(|| Ok(3)).unwrap(), 3);
        let e = super::guard::<()>(|| panic!("bad xref")).unwrap_err();
        assert!(e.to_string().contains("bad xref"));
        assert!(e.to_string().contains("internal error"));
        let n = 7;
        let e = super::guard::<()>(|| panic!("index {n}")).unwrap_err();
        assert!(e.to_string().contains("index 7"));
        // Errors pass through unchanged.
        let e = super::guard::<()>(|| Err(anyhow::anyhow!("no such file"))).unwrap_err();
        assert_eq!(e.to_string(), "no such file");
    }
}
