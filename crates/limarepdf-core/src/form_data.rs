//! Form data files: a form's values written to and read from FDF (the Forms Data Format, ISO
//! 32000-2 §12.7.8) and XFDF (its XML form, ISO 19444-1), as PDF apps exchange them (#233).
//!
//! Only values are read. What else a data file can hold (scripts and actions, comments,
//! drawings, changes to fields' flags and options, pages made from templates, files inside it)
//! is counted in [`DataLeftOut`], so the app and the command line can say it was left out, and
//! is never applied. A data file names the PDF it was made from; that file is never opened.
//! Values in a sheet (CSV, tab-delimited text) are form_sheet.rs's (#428).

use crate::budget::Work;
use crate::doc::{decode_text, encode_text};
use crate::form_write::{FillReport, XFA_FILL};
use crate::forms::{button_export, LeftOut, Node, Reach, MAX_DEPTH, MAX_FIELDS};
use crate::{Field, FieldKind, FieldValue, Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::{dictionary, Dictionary, Document, Object, StringFormat};
use std::collections::HashMap;
use std::io::Cursor;

/// The largest data file read, in bytes: far more than any form's values take.
pub const MAX_DATA_BYTES: usize = 64 << 20;
/// The most XML nodes an XFDF file is read into: a hundred for each of the
/// [`MAX_FIELDS`] fields, while a file of nothing but empty elements is kept to tens of
/// megabytes of memory.
const MAX_XML_NODES: u32 = 1_000_000;
/// The steps reading a data file may take: one for each field looked at, and one for each byte
/// of the names and values it gives. An FDF file's fields can share their kids, which each share
/// takes again, so a file built to be followed for ever is refused. The same as reading a form's
/// fields takes (forms.rs, `READ_STEPS`).
const READ_STEPS: u64 = 1 << 26;
/// How far into a file its header is looked for, as PDF readers look for theirs.
const HEADER_WITHIN: usize = 1024;
/// The XFDF namespace, which LimarePDF writes; files without it are read too.
const XFDF_NS: &str = "http://ns.adobe.com/xfdf/";

/// A form data file's format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataFormat {
    Fdf,
    Xfdf,
    /// A sheet of comma-separated values (#428): a row of field names, then rows of values
    /// ([`crate::Sheet`]).
    Csv,
    /// A sheet of tab-delimited text, as Acrobat exports and imports text data (#428).
    Text,
}

impl DataFormat {
    /// Its file name ending, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            DataFormat::Fdf => "fdf",
            DataFormat::Xfdf => "xfdf",
            DataFormat::Csv => "csv",
            DataFormat::Text => "txt",
        }
    }

    /// The format a file name's ending (without the dot) names, in any case.
    pub fn from_extension(ext: &str) -> Option<DataFormat> {
        match ext.to_ascii_lowercase().as_str() {
            "fdf" => Some(DataFormat::Fdf),
            "xfdf" => Some(DataFormat::Xfdf),
            "csv" => Some(DataFormat::Csv),
            "txt" => Some(DataFormat::Text),
            _ => None,
        }
    }

    /// Its name, as people know it.
    pub fn name(self) -> &'static str {
        match self {
            DataFormat::Fdf => "FDF",
            DataFormat::Xfdf => "XFDF",
            DataFormat::Csv => "CSV",
            DataFormat::Text => "tab-delimited text",
        }
    }

    /// Whether it is a sheet (CSV or tab-delimited text), read with [`crate::read_sheet`]:
    /// told by its file's name, as what it holds can't tell it from other text.
    pub fn is_sheet(self) -> bool {
        matches!(self, DataFormat::Csv | DataFormat::Text)
    }

    /// The format `bytes` seem to be in, as [`read_form_data`] tells them apart: XFDF beginning
    /// as XML does (a byte order mark, or `<` after any spaces), whatever text it holds; else
    /// FDF with `%FDF-` in its first 1,024 bytes, before any `%PDF-`; `None` for anything else,
    /// a PDF document and a sheet among them.
    pub fn of(bytes: &[u8]) -> Option<DataFormat> {
        match kind(bytes)? {
            Kind::Xml => Some(DataFormat::Xfdf),
            Kind::Fdf(_) => Some(DataFormat::Fdf),
            Kind::Pdf => None,
        }
    }
}

/// A value as a data file holds it. Which kind a field takes is up to the field: importing
/// reads text and states alike.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataValue {
    /// Text: a text field's value, or one choice of a list.
    Text(String),
    /// The name of a checkbox's or radio button's state, `Off` when none is on. FDF writes it
    /// as a name; XFDF can't tell it from text, so it reads back as [`DataValue::Text`].
    State(String),
    /// A list's choices: several, or none. XFDF writes none as one empty value, which reads
    /// back as empty text.
    Choices(Vec<String>),
}

/// What a data file holds besides values: counted, never applied.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataLeftOut {
    /// Scripts and actions: the file's own scripts, and fields' actions.
    pub scripts: usize,
    /// Comments (FDF's `/Annots`, XFDF's `<annots>`).
    pub comments: usize,
    /// Fields whose look or settings it would change: drawings, flags, options.
    pub field_changes: usize,
    /// Values with text styling (rich text), taken as plain text.
    pub styled: usize,
    /// Other parts: pages made from templates, data files inside it, elements of no known
    /// kind.
    pub other: usize,
}

impl DataLeftOut {
    /// Whether nothing was left out.
    pub fn is_empty(&self) -> bool {
        *self == DataLeftOut::default()
    }

    /// Each kind left out, as a sentence for a message about the data file.
    pub fn sentences(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.scripts > 0 {
            out.push(
                "It holds scripts or actions: none was run, and none was added to the form."
                    .to_string(),
            );
        }
        match self.comments {
            0 => {}
            1 => out.push(
                "It holds a comment, which wasn't imported: only form values are.".to_string(),
            ),
            n => out.push(format!(
                "It holds {n} comments, which weren't imported: only form values are."
            )),
        }
        match self.field_changes {
            0 => {}
            1 => out.push(
                "It would change how a field looks or works; only its value was taken.".to_string(),
            ),
            n => out.push(format!(
                "It would change how {n} fields look or work; only values were taken."
            )),
        }
        if self.styled > 0 {
            out.push(format!(
                "{} text styling, which wasn't kept.",
                match self.styled {
                    1 => "One value had".to_string(),
                    n => format!("{n} values had"),
                }
            ));
        }
        if self.other > 0 {
            out.push(
                "It holds other parts (pages to add, or files inside it), which were left out."
                    .to_string(),
            );
        }
        out
    }
}

/// A form's values, as a data file holds them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormData {
    /// Each field's value by its full name (its parents' names and its own, joined by dots),
    /// in the file's order.
    pub values: Vec<(String, DataValue)>,
    /// The PDF the data was made from or is for, as the file names it.
    pub file: Option<String>,
    /// That PDF's identifier (its `/ID`): the one it was made with, and the one it has now.
    pub ids: Option<[Vec<u8>; 2]>,
    /// What was read besides values, left out. Only reading fills it.
    pub left_out: DataLeftOut,
    /// Fields whose value couldn't be read (by full name, or "" for a field without one), and
    /// why.
    pub unreadable: Vec<(String, String)>,
}

/// A data file written by [`write_form_data`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenData {
    pub bytes: Vec<u8>,
    /// Fields whose value the format couldn't hold, left out of the file, and why.
    pub left_out: Vec<(String, String)>,
}

/// Read a form data file, FDF or XFDF, told apart by what it holds. Refused, saying why, when
/// it is neither, is damaged, encrypted, larger than [`MAX_DATA_BYTES`], holds values for more
/// fields than LimarePDF reads of a form, nests them more deeply than it follows, or (XFDF)
/// has a document type declaration, which could make reading it expand without end.
pub fn read_form_data(bytes: &[u8]) -> Result<(DataFormat, FormData)> {
    if bytes.len() > MAX_DATA_BYTES {
        bail!(
            "this data file is larger than LimarePDF reads ({} MB), far larger than a form's \
             values take",
            MAX_DATA_BYTES >> 20
        );
    }
    match kind(bytes) {
        Some(Kind::Fdf(at)) => Ok((DataFormat::Fdf, read_fdf(bytes, at)?)),
        Some(Kind::Pdf) => bail!("this is a PDF document, not a form data file (FDF or XFDF)"),
        Some(Kind::Xml) => Ok((DataFormat::Xfdf, read_xfdf(bytes)?)),
        None => bail!("this isn't a form data file: LimarePDF reads FDF and XFDF files"),
    }
}

/// The first bytes, where a file's header is looked for.
fn head(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.len().min(HEADER_WITHIN)]
}

/// What a file is, by what it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// It begins as XML does: XFDF, or XML of another kind.
    Xml,
    /// An FDF file, its header (`%FDF-`) at this offset.
    Fdf(usize),
    /// A PDF document.
    Pdf,
}

/// What `bytes` are, the one rule [`read_form_data`], [`DataFormat::of`] and [`is_pdf`] go
/// by: XML when they begin as XML does, whatever text they hold (a name or value can hold
/// either header); else the file whose header (`%FDF-`, `%PDF-`) comes first within their
/// first bytes, as PDF readers look for theirs; `None` when neither is there.
fn kind(bytes: &[u8]) -> Option<Kind> {
    if is_xml(bytes) {
        return Some(Kind::Xml);
    }
    let head = head(bytes);
    match (find(head, b"%FDF-"), find(head, b"%PDF-")) {
        (Some(fdf), Some(pdf)) if pdf < fdf => Some(Kind::Pdf),
        (Some(fdf), _) => Some(Kind::Fdf(fdf)),
        (None, Some(_)) => Some(Kind::Pdf),
        (None, None) => None,
    }
}

/// Whether `bytes` are a PDF document's: its header (`%PDF-`) within their first bytes, as
/// PDF readers look for it, before any FDF header, in a file that doesn't begin as XML.
pub(crate) fn is_pdf(bytes: &[u8]) -> bool {
    kind(bytes) == Some(Kind::Pdf)
}

/// Whether `bytes` begin as XML does: `<` after any spaces, in UTF-8 or after a byte order
/// mark in UTF-16. A byte order mark alone isn't XML: a sheet (#428) begins with one too.
fn is_xml(bytes: &[u8]) -> bool {
    let first = |mut chars: Box<dyn Iterator<Item = u32> + '_>| {
        let space = |c: &u32| matches!(c, 0x20 | 0x09 | 0x0D | 0x0A);
        chars.find(|c| !space(c)) == Some(u32::from(b'<'))
    };
    for (mark, big_endian) in [([0xFF, 0xFE], false), ([0xFE, 0xFF], true)] {
        if let Some(rest) = bytes.strip_prefix(&mark) {
            let units = utf16_units(head(rest), big_endian);
            return first(Box::new(units.into_iter().map(u32::from)));
        }
    }
    let rest = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    first(Box::new(head(rest).iter().map(|&b| u32::from(b))))
}

/// Write `data`'s values, file name and identifier as a data file in `format`. Fields are
/// nested by their names' parts, as Acrobat writes them. XFDF can't hold some control
/// characters; a value with one, or a field whose name has one, is left out and listed. A
/// sheet (CSV, tab-delimited text) holds the values alone, a column for each field
/// ([`crate::write_sheet`]).
pub fn write_form_data(data: &FormData, format: DataFormat) -> Result<WrittenData> {
    let mut left_out = Vec::new();
    let bytes = match format {
        DataFormat::Fdf => {
            let tree = name_tree(&data.values, &mut left_out);
            write_fdf(data, &tree)?
        }
        DataFormat::Xfdf => {
            let tree = name_tree(&data.values, &mut left_out);
            write_xfdf(data, &tree, &mut left_out)
        }
        DataFormat::Csv | DataFormat::Text => {
            let sheet = crate::form_sheet::of_values(&data.values, format, &mut left_out);
            crate::write_sheet(&sheet)
        }
    };
    Ok(WrittenData { bytes, left_out })
}

/// The text a value is written as where only text is held (a sheet's cell): text and a
/// state's name as they are, a list's choices joined by `|`, as `form fill --set` takes them.
pub(crate) fn value_text(v: &DataValue) -> String {
    match v {
        DataValue::Text(t) | DataValue::State(t) => t.clone(),
        DataValue::Choices(c) => c.join("|"),
    }
}

/// The second value given for a name, left out of a file: why.
pub(crate) const SAME_NAME: &str = "another field has the same name, and its value was written";

impl Pdf {
    /// The form's values, as a data file holds them: every field that has a value, empty ones
    /// too, so that importing them puts the form back as it is now. Push buttons and
    /// signature fields hold none, and a password field's is never kept in the file. Checkboxes
    /// and radio buttons are given by their "on" states' names, as PDF apps read them. `file`
    /// names the PDF (its name alone, without its folder), and the document's identifier goes
    /// with it, so that other apps can tell what the data is for. Refused for an XFA-only form,
    /// and when fields would be missed: nested more deeply than LimarePDF follows, or past what
    /// it reads of a form.
    pub fn form_data(&self, file: Option<&str>) -> Result<FormData> {
        if self.xfa_only() {
            bail!(XFA_FILL);
        }
        let (all, left_out) = self.field_nodes(Reach::Every);
        match left_out {
            Some(LeftOut::Deep) => bail!(
                "This form's fields are nested too deeply for LimarePDF to follow (more than \
                 {MAX_DEPTH} levels), so exporting could miss some of them. Nothing was \
                 exported."
            ),
            Some(LeftOut::Large) => return Err(crate::forms::too_large().into()),
            None => {}
        }
        let values = (all.iter())
            .filter_map(|(f, n)| Some((f.name.clone(), self.data_value(f, n)?)))
            .collect();
        let ids = self.doc.trailer.get(b"ID").ok().and_then(|o| {
            let a = self.doc.dereference(o).ok()?.1.as_array().ok()?;
            let s = |i: usize| a.get(i)?.as_str().ok().map(<[u8]>::to_vec);
            Some([s(0)?, s(1)?])
        });
        Ok(FormData {
            values,
            file: file.map(str::to_string),
            ids,
            ..Default::default()
        })
    }

    /// A field's value as a data file holds it; `None` for fields without one.
    fn data_value(&self, f: &Field, node: &Node) -> Option<DataValue> {
        // The state a button's export value `e` is chosen by.
        let state_for = |e: &str| {
            (node.widgets.iter())
                .filter_map(|&w| self.on_state(w))
                .find(|s| button_export(s, &node.opt) == e)
        };
        Some(match (&f.kind, &f.value) {
            (FieldKind::Text { password: true, .. }, _) => return None,
            (_, FieldValue::Text(t)) => DataValue::Text(t.clone()),
            (_, FieldValue::Check(false)) => DataValue::State("Off".into()),
            (_, FieldValue::Check(true)) => {
                let on = node.widgets.iter().find_map(|&w| self.on_state(w));
                DataValue::State(on.unwrap_or_else(|| "Yes".into()))
            }
            (FieldKind::Radio, FieldValue::Choice(c)) => match c.first() {
                Some(e) => DataValue::State(state_for(e).unwrap_or_else(|| e.clone())),
                None => DataValue::State("Off".into()),
            },
            (_, FieldValue::Choice(c)) => match c.as_slice() {
                [] => DataValue::Text(String::new()),
                [one] => DataValue::Text(one.clone()),
                _ => DataValue::Choices(c.clone()),
            },
            (_, FieldValue::None) => return None,
        })
    }

    /// Fill in the form from a data file's values ([`read_form_data`]), each field matched by
    /// its full name, as [`Pdf::fill_fields`] fills them: all as one change, and nothing when
    /// one can't be filled in, unless `partial`, when the others are. Checkboxes and radio
    /// buttons take their states' names or their export values; values the file couldn't read
    /// are reported with the rest. Nothing but values is taken from the data. As Acrobat
    /// imports data, a text field's checks of what is typed ([`crate::FieldScripts`]) don't
    /// refuse a value: it is drawn as its format shows it, or as it is.
    pub fn import_form_data(&mut self, data: &FormData, partial: bool) -> Result<FillReport> {
        let mut report = FillReport::default();
        for (name, why) in &data.unreadable {
            let said = match name.as_str() {
                "" => format!("A value for a field without a name was left out: {why}"),
                n => format!("The value for \"{n}\" couldn't be read: {why}"),
            };
            report.not_filled.push((name.clone(), said));
        }
        self.fill_many(&data.values, field_value, report, partial, false)
    }
}

/// What a data file's value `v` fills `f` with, by its kind; refused, saying why, when it
/// takes no such value. Whether the value suits the field (one of its choices, its length)
/// is filling's to check.
fn field_value(f: &Field, v: &DataValue) -> std::result::Result<FieldValue, String> {
    let name = &f.name;
    let one = match v {
        DataValue::Text(t) | DataValue::State(t) => Some(t.as_str()),
        DataValue::Choices(c) => match c.as_slice() {
            [] => Some(""),
            [one] => Some(one.as_str()),
            _ => None,
        },
    };
    let not_a_list = |what: &str| format!("\"{name}\" is {what}; it takes one value, not a list");
    match &f.kind {
        FieldKind::Text { .. } => one
            .map(|t| FieldValue::Text(t.to_string()))
            .ok_or_else(|| not_a_list("a text field")),
        FieldKind::Check => {
            let s = one.ok_or_else(|| not_a_list("a checkbox"))?;
            let states: Vec<&str> = (f.widgets.iter())
                .filter_map(|w| w.on_state.as_deref())
                .collect();
            match s {
                "" | "Off" => Ok(FieldValue::Check(false)),
                // Without drawings to name its states, any state but Off ticks it, as reading
                // its value takes it.
                s if states.is_empty() || states.contains(&s) => Ok(FieldValue::Check(true)),
                s => Err(format!(
                    "\"{s}\" isn't a value the checkbox \"{name}\" takes: {} or Off",
                    states.join(", ")
                )),
            }
        }
        FieldKind::Radio => match one.ok_or_else(|| not_a_list("a radio group"))? {
            "" | "Off" => Ok(FieldValue::Choice(Vec::new())),
            s => {
                // A button's state, as FDF gives it, else its export value.
                let by_state = (f.widgets.iter())
                    .find(|w| w.on_state.as_deref() == Some(s))
                    .and_then(|w| w.export.clone());
                Ok(FieldValue::Choice(vec![
                    by_state.unwrap_or_else(|| s.to_string())
                ]))
            }
        },
        FieldKind::Choice { .. } => Ok(FieldValue::Choice(match v {
            DataValue::Choices(c) => c.clone(),
            DataValue::Text(t) | DataValue::State(t) if t.is_empty() => Vec::new(),
            DataValue::Text(t) | DataValue::State(t) => vec![t.clone()],
        })),
        FieldKind::Button => Err(format!("\"{name}\" is a push button, which holds no value")),
        FieldKind::Signature => Err(format!(
            "\"{name}\" is a signature field; signatures aren't taken from data files"
        )),
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Why a data file is refused when reading it would take more than its budget.
fn too_complex() -> anyhow::Error {
    anyhow!(
        "this data file is too complex for LimarePDF to read: its fields refer to each other \
         over and over"
    )
}

fn too_many() -> anyhow::Error {
    anyhow!(
        "this data file holds values for more than {MAX_FIELDS} fields, more than LimarePDF \
         reads of a form"
    )
}

fn too_deep() -> anyhow::Error {
    anyhow!(
        "this data file's fields are nested more than {MAX_DEPTH} levels deep, deeper than \
         LimarePDF follows"
    )
}

/// A field's full name: `own` under `parent`'s.
fn full_name(parent: Option<&str>, own: &str) -> String {
    match parent {
        Some(p) => format!("{p}.{own}"),
        None => own.to_string(),
    }
}

// ---------------------------------------------------------------- reading FDF

/// What reading a data file's fields gathers, within its budget.
struct Gather {
    work: Work,
    data: FormData,
}

impl Gather {
    fn new() -> Gather {
        Gather {
            work: Work::new(
                "reading the form data file",
                crate::budget::limit(READ_STEPS),
            ),
            data: FormData::default(),
        }
    }

    fn take(&mut self, n: usize) -> Result<()> {
        self.work.take(n as u64).map_err(|_| too_complex())
    }

    /// Keep `name`'s value, or why it couldn't be read: [`MAX_FIELDS`] of them at most.
    fn value(&mut self, name: &str, value: std::result::Result<DataValue, String>) -> Result<()> {
        if self.data.values.len() + self.data.unreadable.len() >= MAX_FIELDS {
            return Err(too_many());
        }
        match value {
            Ok(v) => self.data.values.push((name.to_string(), v)),
            Err(why) => self.data.unreadable.push((name.to_string(), why)),
        }
        Ok(())
    }
}

fn read_fdf(bytes: &[u8], at: usize) -> Result<FormData> {
    // lopdf reads a PDF's header only: an FDF file is read as one, from its header on.
    let mut copy = bytes[at..].to_vec();
    copy[..5].copy_from_slice(b"%PDF-");
    let load = |b: &[u8]| {
        let doc = Document::load_from(Cursor::new(b)).ok()?;
        fdf_dict(&doc).is_some().then_some(doc)
    };
    let encrypted = || anyhow!("this FDF file is encrypted, which LimarePDF can't read");
    // No cross-reference table, as many programs that write FDF leave out, or a damaged one:
    // the objects are found by scanning, as for a damaged PDF.
    let doc = load(&copy).or_else(|| crate::repair::rebuild(&copy).and_then(|b| load(&b)));
    let doc = match doc {
        Some(doc) => doc,
        // Encrypted with a password: lopdf reads nothing of it.
        None if find(&copy, b"/Encrypt").is_some() => return Err(encrypted()),
        None => bail!("this FDF file is damaged: LimarePDF can't find its form data"),
    };
    if doc.trailer.has(b"Encrypt") || doc.is_encrypted() {
        return Err(encrypted());
    }
    let fdf = fdf_dict(&doc).expect("checked when loaded");
    let mut g = Gather::new();
    // Text in an encoding of its own (Shift-JIS, Big Five…): what isn't plain ASCII can't be
    // read as PDF text.
    let legacy = fdf
        .get(b"Encoding")
        .ok()
        .and_then(|o| o.as_name().ok())
        .is_some_and(|n| n != b"PDFDocEncoding");
    let reader = FdfReader { doc: &doc, legacy };
    if let Ok(fields) = fdf.get(b"Fields") {
        reader.fields(&mut g, fields, None, 1)?;
    }
    g.data.file = fdf.get(b"F").ok().and_then(|f| reader.file_name(f));
    g.data.ids = fdf.get(b"ID").ok().and_then(|o| reader.ids(o));
    if fdf.has(b"JavaScript") {
        g.data.left_out.scripts += 1;
    }
    if let Ok(annots) = fdf.get(b"Annots") {
        let n = reader.deref(annots).as_array().map_or(1, Vec::len);
        g.data.left_out.comments += n;
    }
    for k in [&b"Pages"[..], b"EmbeddedFDFs", b"Differences"] {
        if fdf.has(k) {
            g.data.left_out.other += 1;
        }
    }
    Ok(g.data)
}

/// The FDF dictionary in an FDF file's catalog.
fn fdf_dict(doc: &Document) -> Option<&Dictionary> {
    let root = doc.trailer.get(b"Root").ok()?;
    let root = doc.dereference(root).ok()?.1.as_dict().ok()?;
    doc.dereference(root.get(b"FDF").ok()?)
        .ok()?
        .1
        .as_dict()
        .ok()
}

/// The steps each field dictionary looked at takes: about one for each entry looked up in it,
/// so that a file whose fields share their kids over and over is refused within a second or
/// two of reading.
const VISIT: usize = 16;

/// A field's entries that change its look or settings, which only values are taken over.
const FIELD_CHANGES: [&[u8]; 10] = [
    b"AP", b"APRef", b"IF", b"Ff", b"SetFf", b"ClrFf", b"F", b"SetF", b"ClrF", b"Opt",
];

struct FdfReader<'a> {
    doc: &'a Document,
    /// Whether text strings are in an encoding of the file's own.
    legacy: bool,
}

impl FdfReader<'_> {
    fn deref<'b>(&'b self, o: &'b Object) -> &'b Object {
        self.doc.dereference(o).map_or(&Object::Null, |(_, o)| o)
    }

    /// The fields of the list `list`, under the field named `parent`, `depth` levels down.
    fn fields(
        &self,
        g: &mut Gather,
        list: &Object,
        parent: Option<&str>,
        depth: usize,
    ) -> Result<()> {
        let Ok(list) = self.deref(list).as_array() else {
            return Ok(());
        };
        if depth > MAX_DEPTH + 1 {
            return Err(too_deep());
        }
        for item in list {
            g.take(VISIT)?;
            let Ok(d) = self.deref(item).as_dict() else {
                continue;
            };
            let own = match d.get(b"T").map(|t| self.deref(t)) {
                Ok(Object::String(b, _)) => Some(self.text(b).unwrap_or_else(|_| decode_text(b))),
                _ => None,
            };
            // A kid without a name of its own is more of its parent.
            let name = match (&own, parent) {
                (Some(own), p) => Some(full_name(p, own)),
                (None, Some(p)) => Some(p.to_string()),
                (None, None) => None,
            };
            g.take(name.as_ref().map_or(0, String::len))?;
            if d.has(b"A") || d.has(b"AA") {
                g.data.left_out.scripts += 1;
            }
            if FIELD_CHANGES.iter().any(|k| d.has(k)) {
                g.data.left_out.field_changes += 1;
            }
            let rich = d.get(b"RV").ok().map(|o| self.deref(o));
            let value = match (d.get(b"V").map(|v| self.deref(v)), rich) {
                (Ok(Object::Null) | Err(_), Some(Object::String(b, _))) => {
                    g.data.left_out.styled += 1;
                    Some(Ok(DataValue::Text(rich_text(&decode_text(b)))))
                }
                (Ok(Object::Null) | Err(_), _) => None,
                (Ok(v), rich) => {
                    if rich.is_some() {
                        g.data.left_out.styled += 1;
                    }
                    Some(self.value(v))
                }
            };
            if let Some(v) = value {
                if let Ok(DataValue::Text(t) | DataValue::State(t)) = &v {
                    g.take(t.len())?;
                } else if let Ok(DataValue::Choices(c)) = &v {
                    g.take(c.iter().map(String::len).sum())?;
                }
                match &name {
                    Some(name) => g.value(name, v)?,
                    None => g.value("", Err("the field has no name".to_string()))?,
                }
            }
            if let Ok(kids) = d.get(b"Kids") {
                self.fields(g, kids, name.as_deref().or(parent), depth + 1)?;
            }
        }
        Ok(())
    }

    /// A text string; refused, saying why, when it is in the file's own encoding and isn't
    /// plain ASCII.
    fn text(&self, b: &[u8]) -> std::result::Result<String, String> {
        let unicode = b.starts_with(&[0xFE, 0xFF]) || b.starts_with(&[0xEF, 0xBB, 0xBF]);
        if self.legacy && !unicode && b.iter().any(|&c| c >= 0x80) {
            return Err("its text is in an encoding LimarePDF can't read".to_string());
        }
        Ok(decode_text(b))
    }

    fn value(&self, v: &Object) -> std::result::Result<DataValue, String> {
        let one = |o: &Object| match self.deref(o) {
            Object::String(b, _) => self.text(b),
            Object::Name(n) => Ok(String::from_utf8_lossy(n).into_owned()),
            _ => Err("its list holds something other than text".to_string()),
        };
        match v {
            Object::String(b, _) => self.text(b).map(DataValue::Text),
            Object::Name(n) => Ok(DataValue::State(String::from_utf8_lossy(n).into_owned())),
            Object::Array(a) => a
                .iter()
                .map(one)
                .collect::<std::result::Result<_, _>>()
                .map(DataValue::Choices),
            Object::Integer(i) => Ok(DataValue::Text(i.to_string())),
            Object::Real(r) => Ok(DataValue::Text(r.to_string())),
            _ => Err("its value is of a kind no field takes".to_string()),
        }
    }

    /// The file a file specification names: a string, or a dictionary's `/UF` or `/F`.
    fn file_name(&self, f: &Object) -> Option<String> {
        match self.deref(f) {
            Object::String(b, _) => Some(decode_text(b)),
            Object::Dictionary(d) => {
                [&b"UF"[..], b"F"]
                    .iter()
                    .find_map(|k| match self.deref(d.get(k).ok()?) {
                        Object::String(b, _) => Some(decode_text(b)),
                        _ => None,
                    })
            }
            _ => None,
        }
    }

    fn ids(&self, o: &Object) -> Option<[Vec<u8>; 2]> {
        let a = self.deref(o).as_array().ok()?;
        let s = |i: usize| match self.deref(a.get(i)?) {
            Object::String(b, _) => Some(b.clone()),
            _ => None,
        };
        Some([s(0)?, s(1)?])
    }
}

/// The plain text of rich text (XHTML): its paragraphs, a line break between them.
fn rich_text(xhtml: &str) -> String {
    let opt = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        ..Default::default()
    };
    match roxmltree::Document::parse_with_options(xhtml, opt) {
        Ok(doc) => plain_text(doc.root_element()),
        // Not XML after all (a prefix it never declares, say): its text outside the tags.
        Err(_) => {
            let mut out = String::new();
            let mut in_tag = false;
            for c in xhtml.chars() {
                match c {
                    '<' => in_tag = true,
                    '>' => in_tag = false,
                    c if !in_tag => out.push(c),
                    _ => {}
                }
            }
            out
        }
    }
}

/// The text of `node` and everything in it; a line break (CR, as PDF text fields hold them)
/// between paragraphs.
fn plain_text(node: roxmltree::Node) -> String {
    let mut out = String::new();
    let mut paragraphs = 0;
    for n in node.descendants() {
        if n.is_element() && n.tag_name().name() == "p" {
            if paragraphs > 0 {
                out.push('\r');
            }
            paragraphs += 1;
        } else if n.is_text() {
            out.push_str(n.text().unwrap_or(""));
        }
    }
    out
}

// ---------------------------------------------------------------- reading XFDF

/// The UTF-16 code units of `b` (after its byte order mark), in the byte order given; an odd
/// byte at the end is left out.
pub(crate) fn utf16_units(b: &[u8], big_endian: bool) -> Vec<u16> {
    let unit = |c: &[u8; 2]| match big_endian {
        true => u16::from_be_bytes(*c),
        false => u16::from_le_bytes(*c),
    };
    b.as_chunks::<2>().0.iter().map(unit).collect()
}

/// An XFDF file's text: UTF-8, or UTF-16 with its byte order mark.
fn xml_text(bytes: &[u8]) -> Result<String> {
    let utf16 = |b: &[u8], be: bool| String::from_utf16(&utf16_units(b, be)).ok();
    let text = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8(rest.to_vec()).ok()
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        utf16(rest, false)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        utf16(rest, true)
    } else {
        String::from_utf8(bytes.to_vec()).ok()
    };
    text.ok_or_else(|| {
        anyhow!("this XFDF file isn't in UTF-8 or UTF-16, the encodings LimarePDF reads")
    })
}

fn read_xfdf(bytes: &[u8]) -> Result<FormData> {
    let text = xml_text(bytes)?;
    let opt = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(&text, opt).map_err(|e| match e {
        roxmltree::Error::DtdDetected => anyhow!(
            "this XFDF file has a document type declaration (DTD), which LimarePDF doesn't \
             read: one can make a file expand without end"
        ),
        roxmltree::Error::NodesLimitReached => anyhow!(
            "this XFDF file holds more than LimarePDF reads of a data file ({MAX_XML_NODES} \
             parts)"
        ),
        e => anyhow!("this XFDF file isn't well-formed XML: {e}"),
    })?;
    let root = doc.root_element();
    if root.tag_name().name() != "xfdf" {
        bail!("this XML file isn't form data: XFDF files start with <xfdf>");
    }
    let mut g = Gather::new();
    for c in root.children().filter(roxmltree::Node::is_element) {
        match c.tag_name().name() {
            "f" => g.data.file = c.attribute("href").map(str::to_string),
            "ids" => {
                let hex = |k: &str| c.attribute(k).and_then(from_hex);
                g.data.ids = hex("original").zip(hex("modified")).map(|(a, b)| [a, b]);
            }
            "fields" => {
                let odd = c
                    .children()
                    .filter(|n| n.is_element() && !is_field(n))
                    .count();
                g.data.left_out.other += odd;
                xfdf_fields(&mut g, c, None, 1)?;
            }
            "annots" => {
                let n = c.children().filter(roxmltree::Node::is_element).count();
                g.data.left_out.comments += n;
            }
            "JavaScript" | "js" => g.data.left_out.scripts += 1,
            _ => g.data.left_out.other += 1,
        }
    }
    Ok(g.data)
}

fn is_field(n: &roxmltree::Node) -> bool {
    n.is_element() && n.tag_name().name() == "field"
}

/// The `<field>` elements in `node`, under the field named `parent`, `depth` levels down.
/// Elements of other kinds are counted by the caller.
fn xfdf_fields(
    g: &mut Gather,
    node: roxmltree::Node,
    parent: Option<&str>,
    depth: usize,
) -> Result<()> {
    if depth > MAX_DEPTH + 1 {
        return Err(too_deep());
    }
    for f in node.children().filter(is_field) {
        g.take(1)?;
        let name = f.attribute("name").map(|own| full_name(parent, own));
        g.take(name.as_ref().map_or(0, String::len))?;
        let mut values = Vec::new();
        let mut rich = None;
        for c in f.children().filter(roxmltree::Node::is_element) {
            match c.tag_name().name() {
                "value" => {
                    let t = plain_text(c);
                    g.take(t.len())?;
                    values.push(t);
                }
                "value-richtext" => {
                    let t = plain_text(c);
                    g.take(t.len())?;
                    rich = Some(t);
                }
                "field" => {}
                _ => g.data.left_out.other += 1,
            }
        }
        if rich.is_some() {
            g.data.left_out.styled += 1;
        }
        let value = match values.len() {
            0 => rich.map(DataValue::Text),
            1 => values.pop().map(DataValue::Text),
            _ => Some(DataValue::Choices(values)),
        };
        if let Some(v) = value {
            match &name {
                Some(name) => g.value(name, Ok(v))?,
                None => g.value("", Err("the field has no name".to_string()))?,
            }
        }
        xfdf_fields(g, f, name.as_deref().or(parent), depth + 1)?;
    }
    Ok(())
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02X}")).collect()
}

// ---------------------------------------------------------------- writing

/// A field in the tree of names written: its own name, value and kids.
#[derive(Default)]
struct NameNode {
    part: String,
    value: Option<DataValue>,
    kids: Vec<NameNode>,
    /// Each kid's place in `kids`, by its name.
    at: HashMap<String, usize>,
}

impl NameNode {
    /// The kid named `part`, made if there is none.
    fn kid(&mut self, part: &str) -> &mut NameNode {
        let i = match self.at.get(part) {
            Some(&i) => i,
            None => {
                self.kids.push(NameNode {
                    part: part.to_string(),
                    ..Default::default()
                });
                self.at.insert(part.to_string(), self.kids.len() - 1);
                self.kids.len() - 1
            }
        };
        &mut self.kids[i]
    }
}

/// The values as a tree of names, as data files nest them: `address.city` is `city` in
/// `address`. A name is split into at most [`MAX_DEPTH`] parts, the last keeping the rest
/// whole, so that it reads back as written and is never nested deeper than a form is read. A
/// second value for a name is left out and listed.
fn name_tree(values: &[(String, DataValue)], left_out: &mut Vec<(String, String)>) -> NameNode {
    let mut top = NameNode::default();
    for (name, v) in values {
        let mut node = &mut top;
        for part in name.splitn(MAX_DEPTH, '.') {
            node = node.kid(part);
        }
        if node.value.is_some() {
            left_out.push((name.clone(), SAME_NAME.to_string()));
        } else {
            node.value = Some(v.clone());
        }
    }
    top
}

fn pdf_string(s: &str) -> Object {
    Object::String(encode_text(s), StringFormat::Literal)
}

fn fdf_field(n: &NameNode) -> Object {
    let mut d = dictionary! { "T" => pdf_string(&n.part) };
    match &n.value {
        Some(DataValue::Text(t)) => d.set("V", pdf_string(t)),
        Some(DataValue::State(s)) => d.set("V", Object::Name(s.as_bytes().to_vec())),
        Some(DataValue::Choices(c)) => {
            d.set("V", c.iter().map(|s| pdf_string(s)).collect::<Vec<_>>())
        }
        None => {}
    }
    if !n.kids.is_empty() {
        d.set("Kids", n.kids.iter().map(fdf_field).collect::<Vec<_>>());
    }
    Object::Dictionary(d)
}

fn write_fdf(data: &FormData, tree: &NameNode) -> Result<Vec<u8>> {
    let mut fdf = dictionary! {
        "Fields" => tree.kids.iter().map(fdf_field).collect::<Vec<_>>(),
    };
    if let Some(f) = &data.file {
        fdf.set("F", pdf_string(f));
    }
    if let Some([a, b]) = &data.ids {
        let hex = |b: &Vec<u8>| Object::String(b.clone(), StringFormat::Hexadecimal);
        fdf.set("ID", vec![hex(a), hex(b)]);
    }
    let mut doc = Document::new();
    doc.version = "1.2".to_string();
    // A table, as FDF files have: lopdf's new documents get a stream, and PDF 1.5 with it.
    doc.reference_table.cross_reference_type = lopdf::xref::XrefType::CrossReferenceTable;
    let root = doc.add_object(dictionary! { "FDF" => fdf });
    doc.trailer.set("Root", root);
    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    // lopdf writes a PDF's header; an FDF file's says FDF, and is as long.
    if !out.starts_with(b"%PDF-") {
        bail!("writing the FDF file failed: its header wasn't written");
    }
    out[..5].copy_from_slice(b"%FDF-");
    Ok(out)
}

/// `s` as XML text or an attribute's value; `None` when it has a character XML can't hold.
/// Line breaks and tabs are written as character references, so they read back as they are.
fn xml_escape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' => out.push_str("&#13;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            c if c < ' ' || c == '\u{FFFE}' || c == '\u{FFFF}' => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

const XML_CANT: &str =
    "it has a control character, which an XFDF file can't hold (an FDF file can)";

fn write_xfdf(data: &FormData, tree: &NameNode, left_out: &mut Vec<(String, String)>) -> Vec<u8> {
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    s += &format!("<xfdf xmlns=\"{XFDF_NS}\" xml:space=\"preserve\">\n");
    if let Some(f) = data.file.as_deref().and_then(xml_escape) {
        s += &format!("<f href=\"{f}\"/>\n");
    }
    if let Some([a, b]) = &data.ids {
        s += &format!(
            "<ids original=\"{}\" modified=\"{}\"/>\n",
            to_hex(a),
            to_hex(b)
        );
    }
    s += "<fields>\n";
    for n in &tree.kids {
        xfdf_field(&mut s, n, None, left_out);
    }
    s += "</fields>\n</xfdf>\n";
    s.into_bytes()
}

fn xfdf_field(
    s: &mut String,
    n: &NameNode,
    parent: Option<&str>,
    left_out: &mut Vec<(String, String)>,
) {
    let name = full_name(parent, &n.part);
    let Some(own) = xml_escape(&n.part) else {
        // Every value in it is left out with it.
        let mut stack = vec![(n, name)];
        while let Some((n, name)) = stack.pop() {
            if n.value.is_some() {
                left_out.push((name.clone(), XML_CANT.to_string()));
            }
            stack.extend(n.kids.iter().map(|k| (k, full_name(Some(&name), &k.part))));
        }
        return;
    };
    *s += &format!("<field name=\"{own}\">");
    let values: Vec<&str> = match &n.value {
        Some(DataValue::Text(t) | DataValue::State(t)) => vec![t],
        Some(DataValue::Choices(c)) if c.is_empty() => vec![""],
        Some(DataValue::Choices(c)) => c.iter().map(String::as_str).collect(),
        None => vec![],
    };
    let escaped: Option<Vec<String>> = values.iter().map(|v| xml_escape(v)).collect();
    match escaped {
        Some(vs) => {
            for v in vs {
                *s += &format!("<value>{v}</value>");
            }
        }
        None => left_out.push((name.clone(), XML_CANT.to_string())),
    }
    if !n.kids.is_empty() {
        s.push('\n');
        for k in &n.kids {
            xfdf_field(s, k, Some(&name), left_out);
        }
    }
    *s += "</field>\n";
}
