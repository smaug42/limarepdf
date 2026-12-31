//! Form data as a spreadsheet (#428): comma-separated values (CSV) and tab-delimited text, a
//! row of field names and then a row of values for each form, as Acrobat exports and imports
//! text data and as spreadsheet apps write and read them. Gathering puts many filled-in forms'
//! values into one sheet, a row for each.
//!
//! A sheet is written in UTF-8 with a byte order mark (without one Excel misreads accents), each
//! row ended by CR LF, a cell quoted when it holds a quote, a line break or any of the
//! delimiters, so that the first row alone says which one the file has. A cell a spreadsheet
//! would run as a formula (one beginning with `=`, `+`, `-`, `@`, a tab or a carriage return, as
//! OWASP lists them) is written with an apostrophe first, so that it shows as text; numbers such
//! as -5 are left as they are, and reading takes the apostrophe off again. Reading takes UTF-8,
//! UTF-16 with its byte order mark (Excel's Unicode text) or else Windows-1252, quotes as Excel
//! reads them, and the delimiter Excel's `sep=` line names or the first row has most of (tab,
//! comma, or semicolon, as Excel writes CSV where the decimal mark is a comma), else the one the
//! file's name gives.

use crate::atomic::ChangedOnDisk;
use crate::disk::Version;
use crate::form_data::{
    is_pdf, read_form_data, utf16_units, value_text, DataFormat, DataValue, FormData,
    MAX_DATA_BYTES, SAME_NAME,
};
use crate::forms::MAX_FIELDS;
use crate::std14::cp1252_char;
use crate::{display_line, Field, FieldKind, Pdf, Result};
use anyhow::{anyhow, bail, Context};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The most rows of values a sheet is read with, or gathered into.
pub const MAX_ROWS: usize = 100_000;
/// The most columns: one for each of the fields LimarePDF reads of a form, and the file's.
const MAX_COLUMNS: usize = MAX_FIELDS + 1;
/// The most cells, the first row's among them: a sheet read is kept to a few hundred megabytes
/// of memory.
const MAX_CELLS: usize = 4_000_000;
/// A gathered sheet's first column: the file each row's values came from.
pub const FILE_COLUMN: &str = "File";
/// The delimiters a sheet's first row is looked at for, in the order a tie goes.
const DELIMITERS: [u8; 3] = *b"\t;,";

/// A sheet of form values: a row of field names, then rows of values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    /// The first row: each column's field name, by its full name.
    pub columns: Vec<String>,
    /// The rows of values below it, each as long as `columns` when read.
    pub rows: Vec<Vec<String>>,
    delimiter: u8,
}

impl Sheet {
    /// An empty sheet, to be written in `format`: comma-separated for CSV, else tab-delimited.
    pub fn new(format: DataFormat) -> Sheet {
        Sheet {
            columns: Vec::new(),
            rows: Vec::new(),
            delimiter: by_name(format),
        }
    }

    /// The character between its cells: a tab, a comma or a semicolon.
    pub fn delimiter(&self) -> u8 {
        self.delimiter
    }

    /// Row `row`'s first values, to choose it from the others by: those not empty, joined by
    /// commas, cut short past 80 characters; empty for a row without values.
    pub fn label(&self, row: usize) -> String {
        let mut out = String::new();
        let cells = self.rows.get(row).into_iter().flatten();
        for cell in cells.map(|c| c.trim()).filter(|c| !c.is_empty()) {
            if !out.is_empty() {
                out += ", ";
            }
            out += &display_line(cell, 40);
            if out.chars().count() >= 80 {
                break;
            }
        }
        display_line(&out, 80)
    }
}

/// The delimiter a file's name gives: a comma for CSV, else a tab.
fn by_name(format: DataFormat) -> u8 {
    match format {
        DataFormat::Csv => b',',
        _ => b'\t',
    }
}

/// A sheet of one row holding `values`, a column for each field; a second value for a name is
/// left out and listed in `left_out`.
pub(crate) fn of_values(
    values: &[(String, DataValue)],
    format: DataFormat,
    left_out: &mut Vec<(String, String)>,
) -> Sheet {
    let mut sheet = Sheet::new(format);
    let mut row = Vec::new();
    let mut seen = HashSet::new();
    for (name, v) in values {
        if !seen.insert(name.as_str()) {
            left_out.push((name.clone(), SAME_NAME.to_string()));
            continue;
        }
        sheet.columns.push(name.clone());
        row.push(value_text(v));
    }
    sheet.rows.push(row);
    sheet
}

// ---------------------------------------------------------------- what a spreadsheet runs

/// Whether a spreadsheet would run `cell` as a formula: it begins with `=`, `+`, `-` or `@`, a
/// tab or a carriage return, and isn't a number such as -5 or +1,234.50.
fn runs(cell: &str) -> bool {
    let Some(first) = cell.chars().next() else {
        return false;
    };
    if !matches!(first, '=' | '+' | '-' | '@' | '\t' | '\r') {
        return false;
    }
    let rest = &cell[1..];
    let number = matches!(first, '+' | '-')
        && rest.bytes().any(|b| b.is_ascii_digit())
        && (rest.bytes()).all(|b| b.is_ascii_digit() || b == b'.' || b == b',');
    !number
}

/// Whether `cell` is written with an apostrophe first: it would run, or it is apostrophes
/// before what would, so that reading takes off only the apostrophe added.
fn guarded(cell: &str) -> bool {
    let mut c = cell;
    loop {
        if runs(c) {
            return true;
        }
        match c.strip_prefix('\'') {
            Some(rest) => c = rest,
            None => return false,
        }
    }
}

/// A cell as read: the apostrophe put before what a spreadsheet would run taken off.
fn unguard(cell: &mut String) {
    if cell.strip_prefix('\'').is_some_and(guarded) {
        cell.remove(0);
    }
}

// ---------------------------------------------------------------- writing

/// `sheet` as a file: UTF-8 with a byte order mark, its first row and then its rows, each ended
/// by CR LF and filled out with empty cells to the first's length. A cell is quoted (its quotes
/// doubled) when it holds a quote, a line break or any of the delimiters, and so is a first cell
/// Excel would take for another format (SYLK's `ID`, its own `sep=` line); a row of one empty
/// cell is written as `""`, which a blank line isn't read as. What a spreadsheet would run as a
/// formula is written with an apostrophe first.
pub fn write_sheet(sheet: &Sheet) -> Vec<u8> {
    let d = sheet.delimiter as char;
    let width = sheet.columns.len();
    let mut s = String::from('\u{FEFF}');
    let rows = std::iter::once(&sheet.columns).chain(&sheet.rows);
    for (i, row) in rows.enumerate() {
        let start = s.len();
        let n = width.max(row.len());
        for j in 0..n {
            if j > 0 {
                s.push(d);
            }
            let cell = row.get(j).map_or("", String::as_str);
            write_cell(&mut s, cell, d, i == 0 && j == 0);
        }
        if n > 0 && s.len() == start {
            s += "\"\"";
        }
        s += "\r\n";
    }
    s.into_bytes()
}

fn write_cell(s: &mut String, cell: &str, d: char, first: bool) {
    let apostrophe = if guarded(cell) { "'" } else { "" };
    let text = format!("{apostrophe}{cell}");
    let sep = |h: &str| h.eq_ignore_ascii_case("sep=");
    let other_format = first && (text.starts_with("ID") || text.get(..4).is_some_and(sep));
    let quoted = other_format || text.contains(['"', '\r', '\n', '\t', ',', ';', d]);
    if quoted {
        s.push('"');
        *s += &text.replace('"', "\"\"");
        s.push('"');
    } else {
        *s += &text;
    }
}

// ---------------------------------------------------------------- reading

/// Read a sheet of form values, `format` the one its file's name gives (CSV, or tab-delimited
/// text; FDF and XFDF are taken as CSV), whose delimiter is the sheet's unless its first row
/// says. Rows are filled out with empty cells to the longest's length, a column without a name
/// added for cells past the first row's; blank lines, rows without values at the end and
/// columns without a name or values at the end are left out. Refused, saying why, when it is
/// larger than [`MAX_DATA_BYTES`], has more than [`MAX_ROWS`] rows, more columns than a form
/// has fields (and the file's), or more than four million cells.
pub fn read_sheet(bytes: &[u8], format: DataFormat) -> Result<Sheet> {
    if bytes.len() > MAX_DATA_BYTES {
        bail!(
            "this sheet is larger than LimarePDF reads ({} MB), far larger than forms' values \
             take",
            MAX_DATA_BYTES >> 20
        );
    }
    let text = decode(bytes);
    let (text, named) = sep_line(&text);
    let delimiter = named.unwrap_or_else(|| first_row_delimiter(text, by_name(format)));
    let mut rows = records(text, delimiter as char)?;
    let mut columns = match rows.is_empty() {
        true => Vec::new(),
        false => rows.remove(0),
    };
    // Rows without values at the end, as a spreadsheet's unused rows are written.
    while rows.last().is_some_and(|r| r.iter().all(String::is_empty)) {
        rows.pop();
    }
    let mut width = (rows.iter().map(Vec::len)).fold(columns.len(), usize::max);
    // Columns without a name or values at the end: delimiters left at the rows' ends.
    let empty = |cell: Option<&String>| cell.is_none_or(|c| c.is_empty());
    while width > 0 && empty(columns.get(width - 1)) && rows.iter().all(|r| empty(r.get(width - 1)))
    {
        width -= 1;
    }
    if (rows.len() + 1).saturating_mul(width) > MAX_CELLS {
        return Err(too_many_cells());
    }
    for row in std::iter::once(&mut columns).chain(&mut rows) {
        row.resize(width, String::new());
        row.iter_mut().for_each(unguard);
    }
    Ok(Sheet {
        columns,
        rows,
        delimiter,
    })
}

/// A sheet's text: UTF-8 (after a byte order mark or without one), UTF-16 after its byte order
/// mark, or else Windows-1252, as older apps write CSV. What doesn't decode is read as the
/// replacement character.
fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    for (mark, big_endian) in [([0xFF, 0xFE], false), ([0xFE, 0xFF], true)] {
        if let Some(rest) = bytes.strip_prefix(&mark) {
            return String::from_utf16_lossy(&utf16_units(rest, big_endian));
        }
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|&b| cp1252_char(b)).collect(),
    }
}

/// `text` after Excel's first line naming the delimiter (`sep=;`), and the delimiter it names:
/// a tab, a comma or a semicolon. Without one, `text` as it is.
fn sep_line(text: &str) -> (&str, Option<u8>) {
    let line_end = text.find(['\r', '\n']).unwrap_or(text.len());
    let line = &text[..line_end];
    let named = (line.len() == 5 && line.is_char_boundary(4))
        .then(|| line.split_at(4))
        .filter(|(sep, _)| sep.eq_ignore_ascii_case("sep="))
        .and_then(|(_, d)| DELIMITERS.iter().copied().find(|&b| d.as_bytes() == [b]));
    let Some(d) = named else {
        return (text, None);
    };
    let rest = &text[line_end..];
    let after = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix(['\r', '\n']));
    let rest = after.unwrap_or(rest);
    (rest, Some(d))
}

/// The delimiter `text`'s first row has most of, outside quotes; `default`, the file name's,
/// when it has none, or as many as another.
fn first_row_delimiter(text: &str, default: u8) -> u8 {
    let mut counts = [0usize; DELIMITERS.len()];
    let mut quoted = false;
    for b in text.bytes() {
        match b {
            b'"' => quoted = !quoted,
            b'\r' | b'\n' if !quoted => break,
            b if !quoted => {
                if let Some(i) = DELIMITERS.iter().position(|&d| d == b) {
                    counts[i] += 1;
                }
            }
            _ => {}
        }
    }
    let most = counts.iter().copied().max().unwrap_or(0);
    let at = DELIMITERS.iter().position(|&d| d == default);
    let default_count = at.map(|i| counts[i]);
    if most == 0 || default_count == Some(most) {
        return default;
    }
    let i = counts.iter().position(|&c| c == most).unwrap_or(0);
    DELIMITERS[i]
}

/// The rows of a sheet as they are read, within the limits.
#[derive(Default)]
struct Rows {
    rows: Vec<Vec<String>>,
    row: Vec<String>,
    cell: String,
    cells: usize,
}

impl Rows {
    fn end_cell(&mut self) -> Result<()> {
        self.cells += 1;
        if self.cells > MAX_CELLS {
            return Err(too_many_cells());
        }
        if self.row.len() >= MAX_COLUMNS {
            bail!(
                "this sheet has more than {MAX_COLUMNS} columns, more than LimarePDF reads (a \
                 column for each of a form's fields, and one for the file)"
            );
        }
        self.row.push(std::mem::take(&mut self.cell));
        Ok(())
    }

    fn end_row(&mut self) -> Result<()> {
        self.end_cell()?;
        // The first row, and the rows of values.
        if self.rows.len() > MAX_ROWS {
            bail!("this sheet has more than {MAX_ROWS} rows of values, more than LimarePDF reads");
        }
        self.rows.push(std::mem::take(&mut self.row));
        Ok(())
    }
}

fn too_many_cells() -> anyhow::Error {
    anyhow!("this sheet has more than {MAX_CELLS} cells, more than LimarePDF reads")
}

/// `text`'s rows, its cells split at `delimiter`, as Excel reads them: a cell beginning with a
/// quote runs to the quote that ends it (two quotes within it are one), and any text after that
/// is more of it; a quote elsewhere is part of the cell. A row ends at CR LF, LF or CR; a line
/// break within quotes is part of the cell. A blank line is no row; a quote left open takes the
/// rest of the text.
fn records(text: &str, delimiter: char) -> Result<Vec<Vec<String>>> {
    let mut r = Rows::default();
    let mut chars = text.chars().peekable();
    // Within quotes; at the start of a cell; on a line begun.
    let (mut quoted, mut start, mut open) = (false, true, false);
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    r.cell.push('"');
                }
                '"' => quoted = false,
                c => r.cell.push(c),
            }
            continue;
        }
        match c {
            '"' if start => (quoted, start, open) = (true, false, true),
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if open {
                    r.end_row()?;
                }
                (start, open) = (true, false);
            }
            c if c == delimiter => {
                r.end_cell()?;
                (start, open) = (true, true);
            }
            c => {
                r.cell.push(c);
                (start, open) = (false, true);
            }
        }
    }
    if open {
        r.end_row()?;
    }
    Ok(r.rows)
}

/// What a form data file holds: one form's values, or a sheet of rows of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataFile {
    /// FDF or XFDF.
    Values(DataFormat, FormData),
    /// CSV or tab-delimited text.
    Sheet(DataFormat, Sheet),
}

/// Read a form data file whose name ends in `extension` (without the dot): FDF or XFDF told
/// apart by what it holds, whatever its name, else a sheet when its name says it is one
/// (`.csv`, `.txt`), as Import form data and `form fill --values` take them. Refused, saying
/// why, as [`read_form_data`] and [`read_sheet`] refuse files; a PDF document whatever its
/// name.
pub fn read_data_file(bytes: &[u8], extension: Option<&str>) -> Result<DataFile> {
    let named = extension.and_then(DataFormat::from_extension);
    match named.filter(|f| f.is_sheet()) {
        Some(format) if DataFormat::of(bytes).is_none() && !is_pdf(bytes) => {
            Ok(DataFile::Sheet(format, read_sheet(bytes, format)?))
        }
        _ => read_form_data(bytes).map(|(format, data)| DataFile::Values(format, data)),
    }
}

// ---------------------------------------------------------------- a row into a form

impl Pdf {
    /// Row `row` of `sheet` as form data, to fill the form in with [`Pdf::import_form_data`]:
    /// each cell the value of the field its column names, by its full name. A list that takes
    /// several choices takes a cell's choices separated by `|`, unless the cell is one of its
    /// choices whole. A column named File (a gathered sheet's first) names the file the row came
    /// from, unless the form has a field so named and the sheet no second File column. An empty
    /// cell of a column the form has no field for is left out: it has nothing to fill in. A
    /// value in a column without a name, or in a second column of a name, can't be filled in,
    /// and is said why with the rest.
    pub fn sheet_row(&self, sheet: &Sheet, row: usize) -> FormData {
        let fields = self.form_fields();
        let by_name: HashMap<&str, &Field> = fields.iter().map(|f| (f.name.as_str(), f)).collect();
        let files: Vec<usize> = (sheet.columns.iter().enumerate())
            .filter(|(_, c)| *c == FILE_COLUMN)
            .map(|(i, _)| i)
            .collect();
        let file_at = match files.as_slice() {
            [] => None,
            [_] if by_name.contains_key(FILE_COLUMN) => None,
            [first, ..] => Some(*first),
        };
        let cells = sheet.rows.get(row).map_or(&[][..], Vec::as_slice);
        let mut data = FormData::default();
        let mut seen = HashSet::new();
        for (i, name) in sheet.columns.iter().enumerate() {
            let cell = cells.get(i).map_or("", String::as_str);
            if file_at == Some(i) {
                data.file = (!cell.is_empty()).then(|| cell.to_string());
                continue;
            }
            if name.is_empty() || !seen.insert(name.as_str()) {
                if !cell.is_empty() {
                    let why = match name.is_empty() {
                        true => "its column has no name in the sheet's first row",
                        false => "the sheet has another column of this name, whose value was taken",
                    };
                    data.unreadable.push((name.clone(), why.to_string()));
                }
                continue;
            }
            let field = by_name.get(name.as_str());
            let value = match field {
                None if cell.is_empty() => continue,
                Some(f)
                    if matches!(f.kind, FieldKind::Choice { multi: true, .. })
                        && cell.contains('|')
                        && !f.options.iter().any(|(export, _)| export == cell) =>
                {
                    DataValue::Choices(cell.split('|').map(str::to_string).collect())
                }
                _ => DataValue::Text(cell.to_string()),
            };
            data.values.push((name.clone(), value));
        }
        data
    }
}

// ---------------------------------------------------------------- gathering

/// Many forms' values gathered into one sheet (#428), a row for each file, its name in the
/// first column (File), then the fields: in the first form's order, the next forms' new fields
/// after. Nothing is written until [`Gathering::write`], so stopping part way leaves the sheet
/// as it was.
pub struct Gathering {
    path: PathBuf,
    sheet: Sheet,
    /// Each column's place by its name: the first of the name.
    at: HashMap<String, usize>,
    /// The second column named File, which a field so named fills.
    field_file: Option<usize>,
    /// The sheet as it was read, when adding to one: written again only while it is still so.
    version: Option<Version>,
    added: usize,
    left_out: Vec<(String, String)>,
}

/// What gathering did.
#[derive(Debug)]
pub struct Gathered {
    /// Rows added: one for each file read.
    pub added: usize,
    /// The rows the sheet holds: those it had, and those added.
    pub rows: usize,
    /// Each file left out, by its name, and why.
    pub left_out: Vec<(String, String)>,
    /// Whether the sheet was written: not when no row was added.
    pub written: bool,
}

/// A file's name alone, as a sheet's File column and messages give it.
fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// The format a sheet's name gives; refused, saying so, for a name of another kind.
fn sheet_format(path: &Path) -> Result<DataFormat> {
    let format = (path.extension().and_then(|e| e.to_str())).and_then(DataFormat::from_extension);
    match format {
        Some(f) if f.is_sheet() => Ok(f),
        _ => bail!(
            "a sheet is written as CSV (a name ending in .csv) or tab-delimited text (.txt): \
             \u{201c}{}\u{201d} is neither",
            file_name(path)
        ),
    }
}

/// A filled-in form's values: a PDF document's, opened with `password` when it is encrypted,
/// or a form data file's (FDF, XFDF).
fn form_values(bytes: &[u8], password: Option<&str>) -> Result<FormData> {
    if is_pdf(bytes) {
        let pdf = Pdf::from_bytes(bytes, password)?;
        if !pdf.xfa_only() && pdf.form_fields().is_empty() {
            bail!("it has no form fields");
        }
        return pdf.form_data(None);
    }
    if DataFormat::of(bytes).is_some() {
        return read_form_data(bytes).map(|(_, data)| data);
    }
    bail!("it isn't a PDF document or a form data file (FDF or XFDF)")
}

impl Gathering {
    /// A new sheet to gather into, written to `path`, in the format its name gives (`.csv` or
    /// `.txt`), in place of any file there.
    pub fn new(path: &Path) -> Result<Gathering> {
        let mut sheet = Sheet::new(sheet_format(path)?);
        sheet.columns.push(FILE_COLUMN.to_string());
        Ok(Gathering::with(path, sheet, None))
    }

    /// Gather onto the sheet at `path`: read now, its rows kept first, and written again whole
    /// in its own delimiter, only while it is still as it was read. Refused, saying why, when it
    /// can't be read.
    pub fn onto(path: &Path) -> Result<Gathering> {
        let format = sheet_format(path)?;
        let name = file_name(path);
        let cant = || format!("\u{201c}{name}\u{201d} couldn't be read");
        let size = std::fs::metadata(path).with_context(cant)?.len();
        if size > MAX_DATA_BYTES as u64 {
            bail!(
                "\u{201c}{name}\u{201d} is larger than LimarePDF reads of a sheet ({} MB)",
                MAX_DATA_BYTES >> 20
            );
        }
        let (bytes, version) = crate::disk::read(path).with_context(cant)?;
        let sheet = read_sheet(&bytes, format).with_context(cant)?;
        Ok(Gathering::with(path, sheet, Some(version)))
    }

    fn with(path: &Path, sheet: Sheet, version: Option<Version>) -> Gathering {
        let mut at = HashMap::new();
        let mut field_file = None;
        for (i, c) in sheet.columns.iter().enumerate() {
            if at.contains_key(c) {
                field_file = field_file.or((c == FILE_COLUMN).then_some(i));
            } else {
                at.insert(c.clone(), i);
            }
        }
        Gathering {
            path: path.to_path_buf(),
            sheet,
            at,
            field_file,
            version,
            added: 0,
            left_out: Vec::new(),
        }
    }

    /// Add a row of the values of the file at `path`: a PDF form's (all but a password
    /// field's), or a form data file's (FDF, XFDF), named by the file's name. An encrypted PDF
    /// is opened with `password`. One that can't be read (not a form, encrypted and not opened
    /// by `password`, damaged, made for Adobe Reader alone) is left out, and why kept for
    /// [`Gathered::left_out`].
    pub fn add_file(&mut self, path: &Path, password: Option<&str>) {
        let name = file_name(path);
        let read = (std::fs::read(path))
            .map_err(|e| anyhow!("it couldn't be read: {e}"))
            .and_then(|bytes| form_values(&bytes, password))
            .and_then(|data| self.add(&name, &data));
        if let Err(e) = read {
            self.left_out.push((name, format!("{e:#}")));
        }
    }

    /// Add a row of `data`'s values, `name` in its File column; refused, saying why, when the
    /// sheet would be larger than LimarePDF reads back.
    pub fn add(&mut self, name: &str, data: &FormData) -> Result<()> {
        if self.sheet.rows.len() >= MAX_ROWS {
            bail!("the sheet holds {MAX_ROWS} rows already, as many as LimarePDF reads of one");
        }
        let mut seen = HashSet::new();
        let values: Vec<_> = (data.values.iter())
            .filter(|(n, _)| seen.insert(n.as_str()))
            .collect();
        let needed = |n: &str| match n {
            FILE_COLUMN => self.field_file.is_none(),
            n => !self.at.contains_key(n),
        };
        let new: Vec<&str> = std::iter::once(FILE_COLUMN)
            .filter(|_| !self.at.contains_key(FILE_COLUMN))
            .chain(values.iter().map(|(n, _)| n.as_str()).filter(|n| needed(n)))
            .collect();
        let width = self.sheet.columns.len() + new.len();
        if width > MAX_COLUMNS {
            bail!(
                "the sheet would have more than {MAX_COLUMNS} columns, more than LimarePDF reads \
                 of one"
            );
        }
        if (self.sheet.rows.len() + 2).saturating_mul(width) > MAX_CELLS {
            bail!("the sheet would have more than {MAX_CELLS} cells, more than LimarePDF reads of one");
        }
        for n in new {
            let i = self.sheet.columns.len();
            self.sheet.columns.push(n.to_string());
            if self.at.contains_key(n) {
                self.field_file = Some(i);
            } else {
                self.at.insert(n.to_string(), i);
            }
        }
        let mut row = vec![String::new(); width];
        row[self.at[FILE_COLUMN]] = name.to_string();
        for (n, v) in values {
            let i = match n.as_str() {
                FILE_COLUMN => self.field_file,
                n => self.at.get(n).copied(),
            };
            if let Some(i) = i {
                row[i] = value_text(v);
            }
        }
        self.sheet.rows.push(row);
        self.added += 1;
        Ok(())
    }

    /// Write the sheet, whole or not at all, when a row was added; adding to a sheet another app
    /// changed meanwhile is refused, what that app wrote kept.
    pub fn write(self) -> Result<Gathered> {
        let written = self.added > 0;
        if written {
            let bytes = write_sheet(&self.sheet);
            let wrote = crate::write_file_expecting(&self.path, &bytes, self.version.as_ref());
            wrote.map_err(|e| match e.downcast_ref::<ChangedOnDisk>() {
                Some(_) => anyhow!(
                    "\u{201c}{}\u{201d} was changed by another app while the forms were \
                     gathered, so it wasn't written: gather them again",
                    file_name(&self.path)
                ),
                None => e,
            })?;
        }
        Ok(Gathered {
            added: self.added,
            rows: self.sheet.rows.len(),
            left_out: self.left_out,
            written,
        })
    }
}
