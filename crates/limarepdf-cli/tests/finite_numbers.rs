//! Numbers given on the command line are numbers: "NaN" and "inf", which Rust reads as
//! numbers too, are refused, where they were written into the PDF as they were.

use limarepdf_core::Pdf;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "limarepdf-cli-finite-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut pdf = Pdf::new();
    pdf.insert_blank(0, 300.0, 200.0).unwrap();
    std::fs::write(dir.join("in.pdf"), pdf.to_bytes().unwrap()).unwrap();
    dir
}

fn run(dir: &Path, args: &str) -> Output {
    limarepdf_core::child_seam::output(
        Command::new(env!("CARGO_BIN_EXE_limarepdf-cli"))
            .current_dir(dir)
            .env("HOME", dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .args(args.split(' ')),
    )
    .unwrap()
}

/// Each command given something that isn't a number where one goes writes nothing and says
/// what it was given. Before, each of these exited 0 and wrote it into the file: qpdf then
/// read a page of no size, or a number it didn't know.
#[test]
fn what_is_not_a_number_is_refused() {
    let dir = folder("refused");
    let cases = [
        (
            "insert-blank in.pdf -o out.pdf --after 0 --width NaN",
            "NaN",
        ),
        (
            "insert-blank in.pdf -o out.pdf --after 0 --height inf",
            "inf",
        ),
        (
            "insert-blank in.pdf -o out.pdf --after 0 --width=-infinity",
            "-infinity",
        ),
        (
            "crop in.pdf -o out.pdf --page 1 --rect 10,10,inf,100",
            "inf",
        ),
        (
            "crop in.pdf -o out.pdf --page 1 --rect 10,nan,100,100",
            "nan",
        ),
        (
            "watermark in.pdf -o out.pdf --text DRAFT --opacity NaN",
            "NaN",
        ),
        (
            "watermark in.pdf -o out.pdf --text DRAFT --rotation inf",
            "inf",
        ),
        ("watermark in.pdf -o out.pdf --text DRAFT --size inf", "inf"),
        (
            "stamp in.pdf -o out.pdf --kind approved --at NaN,100",
            "NaN",
        ),
        ("stamp in.pdf -o out.pdf --kind approved --scale inf", "inf"),
        (
            "resize in.pdf -o out.pdf --paper a4 --margins 10,inf,10,10",
            "points",
        ),
    ];
    for (args, said) in cases {
        let res = run(&dir, args);
        let err = String::from_utf8_lossy(&res.stderr);
        assert!(!res.status.success(), "{args} was done");
        assert!(err.contains(said), "{args}: {err}");
        assert!(!dir.join("out.pdf").exists(), "{args} wrote a file");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Numbers are still taken as they were: whole, with a fraction, with a sign and with
/// space about them in a list.
#[test]
fn numbers_are_still_taken() {
    let dir = folder("taken");
    for args in [
        "insert-blank in.pdf -o out.pdf --after 0 --width 420.5 --height 595",
        "crop in.pdf -o out.pdf --page 1 --rect 10,10,+200,150.5",
        "watermark in.pdf -o out.pdf --text DRAFT --opacity 0.3 --rotation=-30",
    ] {
        let res = run(&dir, args);
        let err = String::from_utf8_lossy(&res.stderr);
        assert!(res.status.success(), "{args}: {err}");
        std::fs::remove_file(dir.join("out.pdf")).unwrap();
    }
    std::fs::remove_dir_all(dir).unwrap();
}
