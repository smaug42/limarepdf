//! `ocr` and `remove-ocr` (#223, #224): pages with recognised text skipped unless read
//! `--again`; recognised text taken out, the page's own text kept. Turned scans turned
//! upright and reported (#225), tilted ones reported (#320). Areas read with `--area`
//! (#226). Languages chosen with `--lang`, their files added with `ocr-language` (#228).
//! `ocr-to-text` makes the text editable, read first where it wasn't (#229), a tilted scan
//! straightened first (#352).

use limarepdf_core::render::{self, encode, ImageFormat, Renderer};
use limarepdf_core::{FontChoice, ImageImport, Pdf};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("ocr")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> Output {
    limarepdf_core::child_seam::output(
        Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"))
            .current_dir(dir)
            .env("HOME", dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("APPDATA", dir.join("config"))
            .args(args),
    )
    .unwrap()
}

fn ok(dir: &Path, args: &str) -> String {
    let args: Vec<_> = args.split(' ').collect();
    let res = run(dir, &args);
    let err = String::from_utf8_lossy(&res.stderr).into_owned();
    assert!(res.status.success(), "{args:?}: {err}");
    String::from_utf8_lossy(&res.stdout).into_owned()
}

/// A 4 x 2 inch scan at 300 dpi of two lines of text, tilted `tilt` degrees clockwise and
/// turned `turn` degrees clockwise.
fn scan(turn: i64, tilt: f32) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 288.0, 144.0).unwrap();
    for (y, l) in [
        (40.0, "The parcel left Ottawa on Friday."),
        (70.0, "It weighs 12 kilograms."),
    ] {
        p.add_text(0, (16.0, y), l, FontChoice::default(), 14.0, [0.0; 3])
            .unwrap();
    }
    // About the page's middle, in displayed-page space (y down).
    let (s, c) = tilt.to_radians().sin_cos();
    let (cx, cy) = (144.0, 72.0);
    let m = [c, s, -s, c, cx - c * cx + s * cy, cy - s * cx - c * cy];
    p.transform_objects(0, &[(0, m), (1, m)]).unwrap();
    p.rotate_pages(&[0], turn).unwrap();
    let hp = render::load(p.snapshot().unwrap(), None).unwrap();
    let b = Renderer::new(&hp).render(0, 300.0 / 72.0).unwrap();
    let png = encode(&b, ImageFormat::Png, 300.0).unwrap();
    let opts = ImageImport {
        dpi: Some(300.0),
        ..Default::default()
    };
    Pdf::from_images(&[png], &opts).unwrap()
}

/// `in.pdf`: [`scan`] upright, and a line of the page's own text below it.
fn scan_pdf(dir: &Path) {
    let mut scan = scan(0, 0.0);
    let (stamp, font) = ("LIM-000123", FontChoice::default());
    scan.add_text(0, (200.0, 130.0), stamp, font, 8.0, [0.0; 3])
        .unwrap();
    std::fs::write(dir.join("in.pdf"), scan.to_bytes().unwrap()).unwrap();
}

fn text(dir: &Path, name: &str) -> String {
    Pdf::open(dir.join(name), None).unwrap().page_text(0)
}

#[test]
fn recognised_text_is_read_again_and_removed() {
    let dir = folder("again");
    scan_pdf(&dir);
    let out = ok(&dir, "ocr in.pdf -o read.pdf");
    assert!(out.contains("page 1: 2 lines, "), "{out}");
    assert!(text(&dir, "read.pdf").contains("Ottawa"));

    let out = ok(&dir, "ocr read.pdf -o skipped.pdf");
    let skipped = "page 1: skipped: the page already has recognised text";
    assert!(out.contains(skipped), "{out}");

    let out = ok(&dir, "ocr read.pdf -o again.pdf --again");
    assert!(out.contains("page 1: 2 lines, "), "{out}");
    assert_eq!(text(&dir, "again.pdf"), text(&dir, "read.pdf"));

    let out = ok(&dir, "remove-ocr again.pdf -o removed.pdf");
    assert!(out.contains("page 1: 2 lines removed"), "{out}");
    assert_eq!(text(&dir, "removed.pdf"), "LIM-000123");

    let out = ok(&dir, "remove-ocr removed.pdf -o none.pdf --pages 1");
    let none = "page 1: skipped: the page has no recognised text";
    assert!(out.contains(none), "{out}");
}

/// A scan not read yet is read, then its lines written as text that is seen; none is left
/// recognised, the page's own text kept.
#[test]
fn recognised_text_is_made_editable() {
    let dir = folder("to-text");
    scan_pdf(&dir);
    let out = ok(&dir, "ocr-to-text in.pdf -o text.pdf");
    assert!(out.contains("page 1: 2 lines made editable"), "{out}");
    assert!(!out.contains("left recognised"), "{out}");
    let p = Pdf::open(dir.join("text.pdf"), None).unwrap();
    let objs = p.page_objects(0).unwrap();
    let seen = |word: &str| {
        let has = |o: &&limarepdf_core::PageObject| o.text.as_deref().unwrap_or("").contains(word);
        objs.iter().filter(has).all(|o| !o.hidden) && objs.iter().any(|o| has(&o))
    };
    assert!(
        seen("Ottawa") && seen("kilograms") && seen("LIM-000123"),
        "{objs:?}"
    );
    assert!(!objs.iter().any(|o| o.hidden), "{objs:?}");
}

/// A tilted scan is straightened as its text is made editable (#352), and the report says
/// by how much; the input is left as it was.
#[test]
fn a_tilted_scan_is_straightened_made_editable() {
    let dir = folder("to-text-tilted");
    let input = scan(0, 3.0).to_bytes().unwrap();
    std::fs::write(dir.join("in.pdf"), &input).unwrap();
    let out = ok(&dir, "ocr-to-text in.pdf -o text.pdf");
    let by = out.split_once("page 1: straightened ");
    let (by, rest) = (by.and_then(|(_, a)| a.split_once("°, "))).expect(&out);
    let by: f32 = by.parse().expect(&out);
    assert!((by - 3.0).abs() <= 0.15, "{out}");
    assert!(rest.starts_with("2 lines made editable"), "{out}");
    let now = std::fs::read(dir.join("in.pdf")).unwrap();
    assert!(now == input, "the input changed");
    let text = text(&dir, "text.pdf");
    let read = text.contains("Ottawa") && text.contains("kilograms");
    assert!(read, "{text}");
}

/// `--area` reads a box, and read again in a larger box its line is replaced, not doubled;
/// a box that isn't one, or isn't on a page, is refused (#226).
#[test]
fn areas_are_read() {
    let dir = folder("area");
    scan_pdf(&dir);
    let out = ok(&dir, "ocr in.pdf -o top.pdf --area 1:0,20,288,35");
    assert!(out.contains("page 1, area 0,20,288,35: 1 lines, "), "{out}");
    let top = text(&dir, "top.pdf");
    assert!(
        top.contains("Ottawa") && !top.contains("kilograms"),
        "{top}"
    );

    let out = ok(&dir, "ocr top.pdf -o all.pdf --area 1:0,0,288,144");
    assert!(out.contains("page 1, area 0,0,288,144: 2 lines, "), "{out}");
    let all = text(&dir, "all.pdf");
    assert_eq!(all.matches("Ottawa").count(), 1, "{all}");
    assert!(
        all.contains("kilograms") && all.contains("LIM-000123"),
        "{all}"
    );

    for (args, why) in [
        ("--area 1:0,0,288", "should be PAGE:X,Y,W,H"),
        ("--area 0:0,0,288,144", "should be PAGE:X,Y,W,H"),
        ("--area 1:0,0,inf,144", "should be PAGE:X,Y,W,H"),
        ("--area 2:0,0,288,144", "no page 2"),
        ("--area 1:0,0,288,144 --again", "cannot be used with"),
        ("--area 1:0,0,288,144 --pages 1", "cannot be used with"),
    ] {
        let args: Vec<_> = ["ocr", "in.pdf", "-o", "bad.pdf"]
            .into_iter()
            .chain(args.split(' '))
            .collect();
        let res = run(&dir, &args);
        let err = String::from_utf8_lossy(&res.stderr);
        assert!(
            !res.status.success() && err.contains(why),
            "{args:?}: {err}"
        );
        assert!(!dir.join("bad.pdf").exists(), "{args:?}");
    }
}

/// `ocr-to-text --area` makes only the box's lines editable, read first where they weren't:
/// the line below it isn't read, and the page's own text is kept (#369). A box that isn't one,
/// or isn't on a page, is refused, as is `--area` with `--pages`.
#[test]
fn an_areas_text_is_made_editable() {
    let dir = folder("to-text-area");
    scan_pdf(&dir);
    let out = ok(&dir, "ocr-to-text in.pdf -o top.pdf --area 1:0,20,288,35");
    let said = "page 1, area 0,20,288,35: 1 lines made editable";
    assert!(out.contains(said), "{out}");
    assert!(!out.contains("left recognised"), "{out}");
    let p = Pdf::open(dir.join("top.pdf"), None).unwrap();
    let objs = p.page_objects(0).unwrap();
    let seen = |word: &str| {
        let has = |o: &&limarepdf_core::PageObject| o.text.as_deref().unwrap_or("").contains(word);
        objs.iter().filter(has).all(|o| !o.hidden) && objs.iter().any(|o| has(&o))
    };
    assert!(seen("Ottawa") && seen("LIM-000123"), "{objs:?}");
    assert!(!objs.iter().any(|o| o.hidden), "{objs:?}");
    assert!(!text(&dir, "top.pdf").contains("kilograms"), "{objs:?}");

    for (args, why) in [
        ("--area 1:0,0,288", "should be PAGE:X,Y,W,H"),
        ("--area 2:0,0,288,144", "no page 2"),
        ("--area 1:0,0,288,144 --pages 1", "cannot be used with"),
    ] {
        let args: Vec<_> = ["ocr-to-text", "in.pdf", "-o", "bad.pdf"]
            .into_iter()
            .chain(args.split(' '))
            .collect();
        refused(&dir, &args, why);
    }
}

/// A page scanned upside down or on its side is turned upright, and the report says so
/// (#225).
#[test]
fn turned_scans_are_reported() {
    let dir = folder("turned");
    for (turn, was) in [(180, "upside down"), (90, "on its side")] {
        std::fs::write(dir.join("in.pdf"), scan(turn, 0.0).to_bytes().unwrap()).unwrap();
        let out = ok(&dir, "ocr in.pdf -o read.pdf");
        let turned = format!("page 1: turned upright (it was {was}), 2 lines, ");
        assert!(out.contains(&turned), "{out}");
        assert!(text(&dir, "read.pdf").contains("Ottawa"), "{turn}");
    }
}

/// Fails with `why` in its errors, writing nothing.
fn refused(dir: &Path, args: &[&str], why: &str) {
    let res = run(dir, args);
    let err = String::from_utf8_lossy(&res.stderr);
    assert!(
        !res.status.success() && err.contains(why),
        "{args:?}: {err}"
    );
    assert!(!dir.join("bad.pdf").exists(), "{args:?}");
}

/// The language is chosen with `--lang`, in any case; one read with a language file not yet
/// added says where to download it, and a language OCR doesn't read is refused (#228).
#[test]
fn languages_are_chosen() {
    let dir = folder("lang");
    scan_pdf(&dir);
    let out = ok(&dir, "ocr in.pdf -o read.pdf --lang LATIN");
    assert!(out.contains("page 1: 2 lines, "), "{out}");
    assert!(text(&dir, "read.pdf").contains("Ottawa"));
    let korean = "Korean is read with a language file that hasn't been added: download it from \
                  https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/";
    for (lang, why) in [("korean", korean), ("hebrew", "invalid value 'hebrew'")] {
        let args = ["ocr", "in.pdf", "-o", "bad.pdf", "--lang", lang];
        refused(&dir, &args, why);
    }
}

/// `ocr-language` lists the languages and whether each is built in or its file added, adds
/// only a file published for a language, by its size and SHA-256, and removes only a
/// language's file (#228).
#[test]
fn language_files_are_listed_added_and_removed() {
    let dir = folder("language-files");
    let out = ok(&dir, "ocr-language list");
    let korean = "  korean    Korean: not added; download it from \
                  https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/resolve/";
    for line in [
        "  latin     Latin alphabet: built in\n",
        "  japanese  Japanese: built in\n",
        korean,
        "  cyrillic  Cyrillic (Russian, Ukrainian and others): not added; download it from ",
        "  greek     Greek (modern): not added; download it from ",
        "  arabic    Arabic: not added; download it from ",
        "Add a file downloaded with `limarepdf-cli ocr-language add FILE`.",
    ] {
        assert!(out.contains(line), "{out}");
    }
    std::fs::write(dir.join("inference.onnx"), b"not a model").unwrap();
    let built_in = "Latin alphabet is read with the model built into LimarePDF";
    for (args, why) in [
        (
            "add inference.onnx",
            "inference.onnx isn't one of the language files LimarePDF reads",
        ),
        ("add missing.onnx", "reading missing.onnx"),
        ("remove latin", built_in),
        ("remove hebrew", "invalid value 'hebrew'"),
    ] {
        let args: Vec<_> = ["ocr-language"]
            .into_iter()
            .chain(args.split(' '))
            .collect();
        refused(&dir, &args, why);
    }
    let out = ok(&dir, "ocr-language remove Korean");
    assert!(out.contains("Korean had no language file added"), "{out}");
    let out = ok(&dir, "ocr-language list --language-folder elsewhere");
    assert!(out.starts_with("Language files in elsewhere:\n"), "{out}");
}

/// A page tilted 2° or more is reported tilted, with a note on straightening it (#320); one
/// tilted less isn't.
#[test]
fn tilted_scans_are_reported() {
    let dir = folder("tilted");
    for tilt in [3.0, -3.0, 1.0] {
        std::fs::write(dir.join("in.pdf"), scan(0, tilt).to_bytes().unwrap()).unwrap();
        let res = run(&dir, &["ocr", "in.pdf", "-o", "read.pdf"]);
        let (out, err) = (
            String::from_utf8_lossy(&res.stdout),
            String::from_utf8_lossy(&res.stderr),
        );
        assert!(res.status.success(), "{err}");
        let shown = tilt.abs() >= 2.0;
        assert_eq!(out.contains("page 1: tilted "), shown, "{tilt}: {out}");
        assert!(out.contains("2 lines, "), "{tilt}: {out}");
        let noted = err.contains("note: a tilted page stays tilted");
        assert_eq!(noted, shown, "{tilt}: {err}");
        assert!(text(&dir, "read.pdf").contains("Ottawa"), "{tilt}");
    }
}
