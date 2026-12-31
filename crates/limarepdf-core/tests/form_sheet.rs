//! Form data as a spreadsheet (#428): CSV and tab-delimited text written and read again, sheets
//! as spreadsheet apps write them, values a spreadsheet would run kept as text, a row filling a
//! form in, many forms gathered into one sheet, and what is refused.

use crate::common;
use crate::form_data::{add, blank_form, change, filled_form, kept_values, options, value};

use common::saved::Saved;
use common::tool::Scratch;
use limarepdf_core::{
    read_data_file, read_sheet, write_form_data, write_sheet, DataFile, DataFormat, DataValue,
    FieldValue, FormData, Gathering, KindProperties, NewField, Pdf, Sheet, MAX_DATA_BYTES,
    MAX_ROWS,
};

/// Reads `bytes` as a sheet, keeping them as a seed for the `form_data` fuzz target.
fn parse(bytes: &[u8], format: DataFormat) -> limarepdf_core::Result<Sheet> {
    common::seeds::seed("form_data", bytes);
    read_sheet(bytes, format)
}

fn text(s: &str) -> DataValue {
    DataValue::Text(s.to_string())
}

fn strings(row: &[&str]) -> Vec<String> {
    row.iter().map(|s| s.to_string()).collect()
}

fn sheet(format: DataFormat, columns: &[&str], rows: &[&[&str]]) -> Sheet {
    let mut s = Sheet::new(format);
    s.columns = strings(columns);
    s.rows = rows.iter().map(|r| strings(r)).collect();
    s
}

/// A form's values written as either sheet, as Excel reads them, fill a blank copy in again.
#[test]
fn a_forms_values_go_out_as_a_sheet_and_come_back() {
    let filled = filled_form();
    let data = filled.form_data(Some("applicant.pdf")).unwrap();
    for format in [DataFormat::Csv, DataFormat::Text] {
        let written = write_form_data(&data, format).unwrap();
        assert!(written.left_out.is_empty(), "{format:?}");
        let bytes = written.bytes;
        assert!(
            bytes.starts_with(b"\xEF\xBB\xBF"),
            "a byte order mark, for Excel"
        );
        let text = std::str::from_utf8(&bytes[3..]).unwrap();
        let d = if format == DataFormat::Csv { "," } else { "\t" };
        let header = [
            "applicant.name",
            "applicant.address.city",
            "notes",
            "code",
            "reference",
            "agree",
            "size",
            "country",
            "toppings",
        ]
        .join(d);
        // A row of names, a row of values, each ended as Excel ends them.
        assert!(text.starts_with(&format!("{header}\r\n")), "{text:?}");
        assert_eq!(text.matches("\r\n").count(), 2, "{text:?}");
        // A line break in a value is quoted; several choices are joined by |.
        assert!(text.contains("\"one\rtwo\""), "{text:?}");
        assert!(text.contains(&format!("{d}Montréal Αθήνα{d}")), "{text:?}");
        assert!(text.ends_with(&format!("{d}us{d}a|c\r\n")), "{text:?}");
        let sheet = parse(&bytes, format).unwrap();
        assert_eq!(sheet.rows.len(), 1, "{format:?}");
        let mut p = blank_form();
        let row = p.sheet_row(&sheet, 0);
        let report = p.import_form_data(&row, false).unwrap();
        assert!(report.is_complete(), "{format:?}: {:?}", report.problems());
        // All but the read-only field, which holds the value given already.
        assert_eq!((report.filled, report.kept), (8, 1), "{format:?}");
        let saved = Saved::of(&mut p);
        let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
        assert_eq!(kept_values(&back), kept_values(&filled), "{format:?}");
    }
}

/// Cells are quoted as Excel quotes them, and read back as written.
#[test]
fn cells_are_quoted_as_spreadsheet_apps_read_them() {
    let columns = ["Name", "Said \"hi\"", "Town, province", "Notes"];
    let rows: &[&[&str]] = &[
        &["Zoë 王", "a\"b", "Montréal; QC", "one\r\ntwo\tthree"],
        &["", "", "", ""],
        &["x"],
    ];
    let csv = sheet(DataFormat::Csv, &columns, rows);
    let bytes = write_sheet(&csv);
    assert_eq!(
        std::str::from_utf8(&bytes).unwrap(),
        "\u{FEFF}Name,\"Said \"\"hi\"\"\",\"Town, province\",Notes\r\n\
         Zoë 王,\"a\"\"b\",\"Montréal; QC\",\"one\r\ntwo\tthree\"\r\n\
         ,,,\r\n\
         x,,,\r\n"
    );
    // Read back as written, the short row filled out.
    let mut want = csv.clone();
    want.rows[2].resize(4, String::new());
    assert_eq!(parse(&bytes, DataFormat::Csv).unwrap(), want);
    // Tab-delimited: a cell holding a comma or a semicolon is quoted too, so the first row says
    // which delimiter the file has.
    let tabs = sheet(DataFormat::Text, &columns, rows);
    let bytes = write_sheet(&tabs);
    let written = std::str::from_utf8(&bytes).unwrap();
    assert!(
        written.starts_with("\u{FEFF}Name\t\"Said \"\"hi\"\"\"\t\"Town, province\"\tNotes\r\n"),
        "{written:?}"
    );
    let mut want = tabs.clone();
    want.rows[2].resize(4, String::new());
    for format in [DataFormat::Text, DataFormat::Csv] {
        assert_eq!(parse(&bytes, format).unwrap(), want, "{format:?}");
    }
    // A first cell Excel would take for another format (SYLK, or its line naming the
    // delimiter) is quoted; a row of one empty cell is written so it isn't a blank line.
    for first in ["ID", "sep=|"] {
        let s = sheet(DataFormat::Csv, &[first], &[&[""], &["1"]]);
        let bytes = write_sheet(&s);
        let written = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(written, format!("\u{FEFF}\"{first}\"\r\n\"\"\r\n1\r\n"));
        assert_eq!(parse(&bytes, DataFormat::Csv).unwrap(), s, "{first}");
    }
}

/// A value a spreadsheet would run as a formula gets an apostrophe first, a number doesn't, and
/// reading takes off only the apostrophe added (#428's Q1, as OWASP advises).
#[test]
fn values_a_spreadsheet_would_run_are_written_as_text() {
    let values = [
        "=HYPERLINK(\"http://example.com\",\"Click\")",
        "+1 613 555 0100",
        "-2+3",
        "@SUM(A1)",
        "\tindented",
        "-5",
        "+3.5",
        "-1,234.56",
        "'=already",
        "'hello",
        "'-5",
        "plain",
    ];
    let names: Vec<String> = (0..values.len()).map(|i| format!("f{i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let s = sheet(DataFormat::Csv, &names, &[&values]);
    let bytes = write_sheet(&s);
    let written = std::str::from_utf8(&bytes).unwrap();
    let row = written.split_once("\r\n").unwrap().1;
    assert_eq!(
        row,
        "\"'=HYPERLINK(\"\"http://example.com\"\",\"\"Click\"\")\",'+1 613 555 0100,'-2+3,\
         '@SUM(A1),\"'\tindented\",-5,+3.5,\"-1,234.56\",''=already,'hello,'-5,plain\r\n",
        "an apostrophe before what would run; numbers stay numbers"
    );
    // Each reads back as it was: the apostrophe added is taken off again, and only that one.
    assert_eq!(parse(&bytes, DataFormat::Csv).unwrap(), s);
    // So too in a field's name.
    let s = sheet(DataFormat::Text, &["=cmd", "-x"], &[&["1", "2"]]);
    let bytes = write_sheet(&s);
    assert!(bytes.starts_with("\u{FEFF}'=cmd\t'-x\r\n".as_bytes()));
    assert_eq!(parse(&bytes, DataFormat::Text).unwrap(), s);
}

/// Sheets as Excel, LibreOffice and older apps write them: encodings, delimiters, line ends and
/// Excel's lenient quoting.
#[test]
fn sheets_are_read_as_spreadsheet_apps_write_them() {
    // Excel's Unicode text: UTF-16 with a byte order mark, tab-delimited; either byte order.
    for big in [false, true] {
        let mut bytes = match big {
            true => vec![0xFE, 0xFF],
            false => vec![0xFF, 0xFE],
        };
        for u in "Name\tTown\r\nZoë\t北京\r\n".encode_utf16() {
            bytes.extend(match big {
                true => u.to_be_bytes(),
                false => u.to_le_bytes(),
            });
        }
        let s = parse(&bytes, DataFormat::Text).unwrap();
        assert_eq!(s.columns, ["Name", "Town"], "{big}");
        assert_eq!(s.rows, [["Zoë", "北京"]], "{big}");
    }
    // Windows-1252, as older apps write CSV; UTF-8 without a byte order mark.
    let s = parse(b"Name,Price\r\nCaf\xE9,\x80 5\r\n", DataFormat::Csv).unwrap();
    assert_eq!(s.rows, [["Café", "€ 5"]]);
    let s = parse("Name,Price\r\nCafé,€ 5\r\n".as_bytes(), DataFormat::Csv).unwrap();
    assert_eq!(s.rows, [["Café", "€ 5"]]);
    // Semicolons, as Excel writes CSV where the decimal mark is a comma; line ends of LF
    // alone; a line break in a quoted cell; quotes in a cell that doesn't start with one; a
    // short row filled out and a longer one's cell kept under a column without a name; a
    // blank line and an empty row at the end left out.
    let s = parse(
        b"Name;Amount\nAda;\"1,5\"\n\"Line\none\";x\"y\"\nBo\nCy;2;extra\n\n;\n",
        DataFormat::Csv,
    )
    .unwrap();
    assert_eq!(s.delimiter(), b';');
    assert_eq!(s.columns, ["Name", "Amount", ""]);
    assert_eq!(
        s.rows,
        [
            strings(&["Ada", "1,5", ""]),
            strings(&["Line\none", "x\"y\"", ""]),
            strings(&["Bo", "", ""]),
            strings(&["Cy", "2", "extra"]),
        ]
    );
    // Line ends of CR alone (old Macs); text after a closing quote; a quote left open takes
    // the rest of the file.
    let s = parse(b"a,b\r\"x\"y,z\r1,\"open\r2", DataFormat::Csv).unwrap();
    assert_eq!(s.rows, [strings(&["xy", "z"]), strings(&["1", "open\r2"])]);
    // Excel's first line naming the delimiter.
    let s = parse(b"sep=;\r\nName;Town\r\nA;B, C\r\n", DataFormat::Text).unwrap();
    assert_eq!(s.columns, ["Name", "Town"]);
    assert_eq!(s.rows, [["A", "B, C"]]);
    // Nothing at all, and a first row alone: no rows of values.
    assert_eq!(parse(b"", DataFormat::Csv).unwrap().rows.len(), 0);
    let s = parse(b"\xEF\xBB\xBFName,Town\r\n", DataFormat::Csv).unwrap();
    assert_eq!((s.columns.len(), s.rows.len()), (2, 0));
}

/// The delimiter is the one the first row has most of, whatever the file's name; its name
/// decides a first row without any.
#[test]
fn the_first_row_says_which_delimiter_a_sheet_has() {
    // A .txt file of commas, a .csv file of tabs.
    let s = parse(b"a,b\r\n1,2\r\n", DataFormat::Text).unwrap();
    assert_eq!(s.delimiter(), b',');
    assert_eq!(s.rows, [["1", "2"]]);
    let s = parse(b"a\tb\r\n1\t2\r\n", DataFormat::Csv).unwrap();
    assert_eq!(s.delimiter(), b'\t');
    assert_eq!(s.rows, [["1", "2"]]);
    // A delimiter in quotes isn't counted.
    let s = parse(b"\"a,b,c\"\td\r\n1\t2\r\n", DataFormat::Csv).unwrap();
    assert_eq!(s.columns, ["a,b,c", "d"]);
    // One column: the file's name says.
    let s = parse(b"Name\r\nAda, Lovelace\r\n", DataFormat::Text).unwrap();
    assert_eq!(s.delimiter(), b'\t');
    assert_eq!(s.rows, [["Ada, Lovelace"]]);
    let s = parse(b"Name\r\nAda, Lovelace\r\n", DataFormat::Csv).unwrap();
    assert_eq!(s.rows, [["Ada", " Lovelace"]]);
}

/// A data file is FDF or XFDF by what it holds, whatever its name, else a sheet by its name.
#[test]
fn a_data_file_goes_by_what_it_holds_then_by_its_name() {
    let one = FormData {
        values: vec![("a".into(), text("1"))],
        ..Default::default()
    };
    let fdf = write_form_data(&one, DataFormat::Fdf).unwrap().bytes;
    // FDF whatever its name.
    let read = read_data_file(&fdf, Some("txt")).unwrap();
    assert!(matches!(read, DataFile::Values(DataFormat::Fdf, d) if d.values == one.values));
    // A sheet by its name: as LimarePDF writes one, after a byte order mark, which isn't XML
    // (it was taken for XFDF), and in UTF-16, as Excel writes Unicode text.
    let written = write_sheet(&sheet(DataFormat::Csv, &["a", "b"], &[&["1", "2"]]));
    let mut utf16 = vec![0xFF, 0xFE];
    for u in "a\tb\r\n1\t2\r\n".encode_utf16() {
        utf16.extend(u.to_le_bytes());
    }
    for (bytes, ext) in [
        (&b"a,b\r\n1,2\r\n"[..], "CSV"),
        (&written, "csv"),
        (&utf16, "txt"),
    ] {
        match read_data_file(bytes, Some(ext)).unwrap() {
            DataFile::Sheet(_, s) => assert_eq!(s.rows, [["1", "2"]], "{ext}"),
            other => panic!("{ext}: {other:?}"),
        }
    }
    // Text of another name isn't one, and a PDF document named as one is refused as what it is.
    let refused = |bytes: &[u8], ext| read_data_file(bytes, Some(ext)).unwrap_err().to_string();
    let e = refused(b"a,b\r\n1,2\r\n", "dat");
    assert!(e.contains("isn't a form data file"), "{e}");
    let e = refused(b"%PDF-1.7\n", "csv");
    assert!(e.contains("this is a PDF document"), "{e}");
}

/// A sheet past 64 MB, 100,000 rows, 10,001 columns or 4,000,000 cells is refused.
#[test]
fn sheets_past_what_is_read_are_refused() {
    let read = |bytes: &[u8]| read_sheet(bytes, DataFormat::Csv);
    let refused = |bytes: &[u8]| read(bytes).unwrap_err().to_string();
    let e = refused(&vec![b'a'; MAX_DATA_BYTES + 1]);
    assert!(e.contains("larger than LimarePDF reads"), "{e}");
    let rows = |n: usize| format!("Name\r\n{}", "x\r\n".repeat(n)).into_bytes();
    assert_eq!(read(&rows(MAX_ROWS)).unwrap().rows.len(), MAX_ROWS);
    let e = refused(&rows(MAX_ROWS + 1));
    assert!(e.contains("more than 100000 rows"), "{e}");
    // A column for each of a form's fields, and the file's.
    let columns = |n: usize| vec!["c"; n].join(",").into_bytes();
    assert_eq!(read(&columns(10_001)).unwrap().columns.len(), 10_001);
    let e = refused(&columns(10_002));
    assert!(e.contains("more than 10001 columns"), "{e}");
    // Four million cells at most.
    let wide = format!("{}\r\n", vec!["c"; 1000].join(","));
    let cells = format!("{wide}{}", wide.repeat(4001)).into_bytes();
    let e = refused(&cells);
    assert!(e.contains("cells"), "{e}");
}

/// A row's cells go to the fields their columns name; what can't be placed is named.
#[test]
fn a_row_fills_a_form_in_by_its_columns_names() {
    let s = sheet(
        DataFormat::Csv,
        &[
            "File",
            "applicant.name",
            "toppings",
            "",
            "notes",
            "applicant.name",
            "nowhere",
            "elsewhere",
        ],
        &[&["ada.pdf", "Ada", "a|c", "stray", "", "Bo", "x", ""]],
    );
    let mut p = blank_form();
    let data = p.sheet_row(&s, 0);
    // A gathered sheet's File column names the file the row came from.
    assert_eq!(data.file.as_deref(), Some("ada.pdf"));
    let got: Vec<(&str, &DataValue)> = data.values.iter().map(|(n, v)| (n.as_str(), v)).collect();
    let toppings = DataValue::Choices(strings(&["a", "c"]));
    // An empty cell of a column the form has no field for has nothing to fill in.
    assert_eq!(
        got,
        [
            ("applicant.name", &text("Ada")),
            ("toppings", &toppings),
            ("notes", &text("")),
            ("nowhere", &text("x")),
        ]
    );
    let unreadable: Vec<&str> = data.unreadable.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(unreadable, ["", "applicant.name"], "{:?}", data.unreadable);
    let report = p.import_form_data(&data, true).unwrap();
    let both = FieldValue::Choice(strings(&["a", "c"]));
    assert_eq!(value(&p, "toppings"), both);
    assert_eq!(value(&p, "applicant.name"), FieldValue::Text("Ada".into()));
    let problems = report.problems().join("\n");
    for said in ["nowhere", "its column has no name", "another column"] {
        assert!(problems.contains(said), "{said}: {problems}");
    }

    // A form with a field named File takes it as a value; a list whose choice holds a | takes
    // it whole.
    let mut q = Pdf::new();
    q.insert_blank(0, 400.0, 400.0).unwrap();
    add(&mut q, NewField::Text, 10.0, "File");
    let pick = add(&mut q, NewField::List, 40.0, "pick");
    change(&mut q, pick, |f| {
        f.kind = KindProperties::List {
            options: options(&[("x|y", "X or Y"), ("z", "Z")]),
            multi: true,
        }
    });
    for (cell, want) in [
        ("x|y", vec!["x|y"]),
        ("x|y|z", vec!["x", "y", "z"]),
        ("z", vec!["z"]),
    ] {
        let s = sheet(DataFormat::Csv, &["File", "pick"], &[&["kept.pdf", cell]]);
        let data = q.sheet_row(&s, 0);
        assert_eq!(data.file, None);
        let want = match want.as_slice() {
            [one] => text(one),
            _ => DataValue::Choices(strings(&want)),
        };
        let file = ("File".to_string(), text("kept.pdf"));
        assert_eq!(data.values, [file, ("pick".to_string(), want)], "{cell}");
    }
}

/// Saves `p` as `name` in `dir`.
fn saved_as(dir: &Scratch, name: &str, p: &mut Pdf) -> std::path::PathBuf {
    let path = dir.join(name);
    p.save(&path).unwrap();
    path
}

/// Filled-in PDFs and a data file make a sheet, a row each after a File column, new fields
/// after the first form's; files that aren't forms are left out and named.
#[test]
fn filled_forms_are_gathered_into_one_sheet() {
    let dir = Scratch::new("form-sheet-gather");
    let ada = saved_as(&dir, "ada.pdf", &mut filled_form());
    // A second form with a field of its own, which goes after the first's.
    let mut other = blank_form();
    add(&mut other, NewField::Text, 250.0, "extra");
    for (name, v) in [("applicant.name", "Bo"), ("extra", "more")] {
        other.set_field(name, FieldValue::Text(v.into())).unwrap();
    }
    let bo = saved_as(&dir, "bo.pdf", &mut other);
    // A data file's values, one of them what a spreadsheet would run.
    let data = FormData {
        values: vec![
            ("applicant.name".into(), text("Cy")),
            ("code".into(), text("=1+1")),
        ],
        ..Default::default()
    };
    let cy = dir.join("cy.fdf");
    std::fs::write(&cy, write_form_data(&data, DataFormat::Fdf).unwrap().bytes).unwrap();
    // Left out: a document without a form, a file that isn't one, a file that isn't there.
    let mut plain = Pdf::new();
    plain.insert_blank(0, 400.0, 400.0).unwrap();
    let plain = saved_as(&dir, "plain.pdf", &mut plain);
    let junk = dir.join("notes.pdf");
    std::fs::write(&junk, "not a document").unwrap();
    let gone = dir.join("gone.pdf");

    let path = dir.join("answers.csv");
    let mut g = Gathering::new(&path).unwrap();
    for f in [&ada, &bo, &cy, &plain, &junk, &gone] {
        g.add_file(f, None);
    }
    let done = g.write().unwrap();
    assert!(done.written);
    assert_eq!((done.added, done.rows), (3, 3));
    let left: Vec<&str> = done.left_out.iter().map(|(n, _)| n.as_str()).collect();
    let why = &done.left_out;
    assert_eq!(left, ["plain.pdf", "notes.pdf", "gone.pdf"], "{why:?}");
    assert!(why[0].1.contains("no form fields"), "{why:?}");

    let bytes = std::fs::read(&path).unwrap();
    let written = String::from_utf8_lossy(&bytes);
    assert!(written.contains(",'=1+1,"), "kept as text: {written}");
    let sheet = parse(&bytes, DataFormat::Csv).unwrap();
    assert_eq!(
        sheet.columns,
        [
            "File",
            "applicant.name",
            "applicant.address.city",
            "notes",
            "code",
            "reference",
            "agree",
            "size",
            "country",
            "toppings",
            "extra"
        ]
    );
    let cell = |row: usize, column: &str| {
        let at = sheet.columns.iter().position(|c| c == column).unwrap();
        sheet.rows[row][at].as_str()
    };
    let files = [cell(0, "File"), cell(1, "File"), cell(2, "File")];
    assert_eq!(files, ["ada.pdf", "bo.pdf", "cy.fdf"]);
    assert_eq!((cell(0, "extra"), cell(1, "extra")), ("", "more"));
    let cy = [cell(2, "applicant.name"), cell(2, "code"), cell(2, "notes")];
    assert_eq!(cy, ["Cy", "=1+1", ""]);
    // A row fills the form in again as it was.
    let mut p = blank_form();
    let row = p.sheet_row(&sheet, 0);
    assert_eq!(row.file.as_deref(), Some("ada.pdf"));
    let report = p.import_form_data(&row, false).unwrap();
    assert!(report.is_complete(), "{:?}", report.problems());
    assert_eq!(kept_values(&p), kept_values(&filled_form()));
}

/// Data files holding `%PDF-` near their start, in a value, are gathered as data, not taken
/// for PDF documents (as the `form_data` fuzz target found reading XFDF).
#[test]
fn data_files_holding_a_pdf_header_are_gathered_as_data() {
    let dir = Scratch::new("form-sheet-gather-headers");
    let data = FormData {
        values: vec![("version".into(), text("%PDF-1.7"))],
        ..Default::default()
    };
    let path = dir.join("answers.csv");
    let mut g = Gathering::new(&path).unwrap();
    for format in [DataFormat::Fdf, DataFormat::Xfdf] {
        let file = dir.join(format!("data.{}", format.extension()));
        std::fs::write(&file, write_form_data(&data, format).unwrap().bytes).unwrap();
        g.add_file(&file, None);
    }
    let done = g.write().unwrap();
    assert!(done.left_out.is_empty(), "{:?}", done.left_out);
    let sheet = parse(&std::fs::read(&path).unwrap(), DataFormat::Csv).unwrap();
    assert_eq!(sheet.columns, ["File", "version"]);
    let want = [["data.fdf", "%PDF-1.7"], ["data.xfdf", "%PDF-1.7"]];
    assert_eq!(sheet.rows, want.map(|r| strings(&r)));
}

/// Rows added to a sheet go under its own, in its delimiter; a sheet another app changed
/// meanwhile isn't written over, nor is one when nothing was gathered.
#[test]
fn gathering_adds_rows_to_a_sheet_and_keeps_its_own() {
    let dir = Scratch::new("form-sheet-onto");
    let path = dir.join("answers.csv");
    let theirs = "File;applicant.name;Remarks\r\nold.pdf;Zoë;\"kept; as is\"\r\n";
    std::fs::write(&path, theirs).unwrap();
    let ada = saved_as(&dir, "ada.pdf", &mut filled_form());
    let mut g = Gathering::onto(&path).unwrap();
    g.add_file(&ada, None);
    let done = g.write().unwrap();
    assert!(done.written);
    assert_eq!((done.added, done.rows), (1, 2));
    // Its delimiter kept, its columns first, new ones after.
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        written.starts_with("\u{FEFF}File;applicant.name;Remarks;applicant.address.city;"),
        "{written:?}"
    );
    let sheet = parse(written.as_bytes(), DataFormat::Csv).unwrap();
    // Its rows as wide as its columns, as strict readers want them.
    let old = written.split("\r\n").nth(1).unwrap();
    let padding = ";".repeat(sheet.columns.len() - 3);
    assert_eq!(old, format!("old.pdf;Zoë;\"kept; as is\"{padding}"));
    assert_eq!(sheet.rows[0][..3], ["old.pdf", "Zoë", "kept; as is"]);
    assert!(sheet.rows[0][3..].iter().all(String::is_empty));
    assert_eq!(sheet.rows[1][..3], ["ada.pdf", "Ada Lovelace", ""]);

    // Changed by another app meanwhile: refused, and what that app wrote is kept.
    let other = "File\r\nother.pdf\r\n";
    let mut g = Gathering::onto(&path).unwrap();
    g.add_file(&ada, None);
    std::fs::write(&path, other).unwrap();
    let e = g.write().unwrap_err();
    assert!(format!("{e:#}").contains("changed"), "{e:#}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), other);
    // Nothing gathered: the sheet isn't written again.
    let mut g = Gathering::onto(&path).unwrap();
    g.add_file(&dir.join("gone.pdf"), None);
    let done = g.write().unwrap();
    assert!(!done.written && done.added == 0 && done.left_out.len() == 1);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), other);
    // A sheet is CSV or tab-delimited text, by its name; one to add to must be there.
    let e = Gathering::new(&dir.join("answers.pdf")).err().unwrap();
    assert!(format!("{e:#}").contains(".csv"), "{e:#}");
    assert!(Gathering::onto(&dir.join("missing.csv")).is_err());
}
