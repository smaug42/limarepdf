//! `limarepdf-cli resize` makes pages a paper's size, by its name or its size with a unit,
//! the content scaled to fit or kept at its size (#248); `trim-margins` crops pages to what
//! is drawn on them.

use limarepdf_core::Pdf;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Two pages 200 by 200 points in a folder of their own, the first drawing a blue square 100
/// points across in its middle, the second blank.
fn two_pages(name: &str) -> (PathBuf, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let content = "0 0 1 rg 50 50 100 100 re f";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>".into(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".into(),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    let n = objects.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {n}\n0000000000 65535 f \n").as_bytes());
    for o in offsets {
        pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    let trailer = format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n");
    pdf.extend_from_slice(trailer.as_bytes());
    let path = dir.join("in.pdf");
    std::fs::write(&path, pdf).unwrap();
    (dir, path)
}

fn run(args: &[&str], dir: &Path) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"));
    c.args(args).current_dir(dir);
    limarepdf_core::child_seam::output(&mut c).unwrap()
}

fn read(path: &Path) -> Pdf {
    Pdf::from_bytes(&std::fs::read(path).unwrap(), None).unwrap()
}

/// A paper by name or by its size with a unit; margins of one number for every side; the
/// orientation as asked; only the pages asked for.
#[test]
fn pages_are_resized_to_a_paper_by_name_or_size() {
    let (dir, _) = two_pages("resize-paper");
    let args = [
        "resize", "in.pdf", "-o", "a4.pdf", "--paper", "a4", "--pages", "1",
    ];
    let out = run(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("resized 1 page(s)"));
    let sizes = read(&dir.join("a4.pdf")).page_sizes();
    let a4 = limarepdf_core::paper_size("A4").unwrap();
    let near = |(w, h): (f32, f32)| (w - a4.0).abs() < 0.01 && (h - a4.1).abs() < 0.01;
    assert!(near(sizes[0]), "{sizes:?}");
    assert_eq!(sizes[1], (200.0, 200.0));
    let args = [
        "resize",
        "in.pdf",
        "-o",
        "wide.pdf",
        "--paper",
        "8.5x11in",
        "--orientation",
        "landscape",
        "--margins",
        "36",
    ];
    assert!(run(&args, &dir).status.success());
    let p = read(&dir.join("wide.pdf"));
    assert_eq!(p.page_sizes(), [(792.0, 612.0); 2]);
    // Scaled to fit inside half an inch: as tall as the paper less its margins, centred.
    let b = p.page_objects(0).unwrap()[0].bbox;
    let s = (612.0 - 72.0) / 200.0;
    let want = [
        396.0 - 50.0 * s,
        306.0 - 50.0 * s,
        396.0 + 50.0 * s,
        306.0 + 50.0 * s,
    ];
    let off = (b.iter().zip(want)).any(|(g, w)| (g - w).abs() > 0.01);
    assert!(!off, "{b:?} is not {want:?}");
}

/// Kept at its size on a smaller paper, the content passes its edges, which the command
/// says; a paper it doesn't know is refused, saying what it takes.
#[test]
fn what_passes_the_edges_is_said_and_an_unknown_paper_refused() {
    let (dir, _) = two_pages("resize-keep");
    let args = [
        "resize",
        "in.pdf",
        "-o",
        "small.pdf",
        "--paper",
        "100x100",
        "--keep-size",
    ];
    let out = run(&args, &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        said.contains("passes the paper's edges on page(s) 1, 2"),
        "{said}"
    );
    let out = run(&["resize", "in.pdf", "-o", "x.pdf", "--paper", "A9"], &dir);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        err.contains("Letter, Legal") && err.contains("8.5x11in"),
        "{err}"
    );
    assert!(!dir.join("x.pdf").exists());
}

/// Trim white margins crops a page to what is drawn on it with a little room, and leaves a
/// blank page as it is, saying so.
#[test]
fn white_margins_are_trimmed() {
    let (dir, _) = two_pages("trim-margins");
    let out = run(&["trim-margins", "in.pdf", "-o", "trimmed.pdf"], &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(said.contains("trimmed 1 page(s): 1"), "{said}");
    assert!(said.contains("left blank page(s) 2 as they were"), "{said}");
    let p = read(&dir.join("trimmed.pdf"));
    let (w, h) = p.page_size(0).unwrap();
    let room = 2.0 * limarepdf_core::TRIM_ROOM;
    assert!(
        (w - 100.0 - room).abs() <= 1.0 && (h - 100.0 - room).abs() <= 1.0,
        "{w} x {h}"
    );
    assert_eq!(p.page_size(1).unwrap(), (200.0, 200.0));
}
