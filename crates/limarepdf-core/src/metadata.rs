//! A document's metadata (#255): its document information (the trailer's `/Info`) and its
//! XMP metadata (the catalog's `/Metadata`), two copies of the same properties, which other
//! apps read, some the one and some the other. Every change made here writes both, so they
//! agree; where another program changed only one, the newer by their dates is shown.
//!
//! Beside the six properties the inspector has always shown (title, author, subject,
//! keywords, creator, producer) and the dates, the document information holds custom
//! properties (any other key), which the XMP keeps in Adobe's `pdfx` schema as Acrobat does.
//! The XMP holds fields of its own too: the copyright, the document's IDs, its PDF/A claim
//! and whatever other programs put there.
//!
//! The XMP is read with `roxmltree` and changed in place: a property LimarePDF changes or
//! removes is taken out where it was written, and the new values go in a description of
//! their own at the end, so everything else in the packet (properties LimarePDF doesn't
//! know, structures, comments, the padding) stays exactly as it was written.

/// The most bytes of XMP read: a packet expanded, a template file.
pub use crate::compact::MAX_XMP;
use crate::doc::{decode_shown_text, encode_text};
use crate::{Info, Pdf, Result};
use anyhow::bail;
use chrono::{DateTime, FixedOffset, NaiveDate, SecondsFormat};
use lopdf::{dictionary, Object, ObjectId, Stream, StringFormat};
use roxmltree::{Node, ParsingOptions};
use std::ops::Range;

/// Dublin Core: the title, the authors, the description, the keywords, the rights.
pub const DC: &str = "http://purl.org/dc/elements/1.1/";
/// Adobe PDF: the keywords, the program that wrote the PDF.
pub const PDF: &str = "http://ns.adobe.com/pdf/1.3/";
/// XMP Basic: the program the document was made with, the dates.
pub const XMP: &str = "http://ns.adobe.com/xap/1.0/";
/// XMP Rights Management: whether it is copyrighted, and the web page saying how.
pub const RIGHTS: &str = "http://ns.adobe.com/xap/1.0/rights/";
/// XMP Media Management: the document's own IDs and history.
pub const MM: &str = "http://ns.adobe.com/xap/1.0/mm/";
/// Adobe's custom properties, as Acrobat writes them.
pub const PDFX: &str = "http://ns.adobe.com/pdfx/1.3/";
/// PDF/A's claim: the part and level the document says it conforms to.
pub const PDFAID: &str = "http://www.aiim.org/pdfa/ns/id/";
/// PDF/A's descriptions of the schemas a document uses.
pub const PDFA_EXTENSION: &str = "http://www.aiim.org/pdfa/ns/extension/";
/// Photoshop's: the author's title, the description's writer.
pub const PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// The namespaces LimarePDF knows: each one's prefix as LimarePDF writes it, and the group
/// the app lists its fields under.
pub const KNOWN: [(&str, &str, &str); 9] = [
    (DC, "dc", "Description"),
    (PDF, "pdf", "PDF"),
    (XMP, "xmp", "Basic"),
    (RIGHTS, "xmpRights", "Rights"),
    (PHOTOSHOP, "photoshop", "Photoshop"),
    (MM, "xmpMM", "Media management"),
    (PDFAID, "pdfaid", "PDF/A"),
    (PDFA_EXTENSION, "pdfaExtension", "PDF/A schemas"),
    (PDFX, "pdfx", "Custom properties"),
];

/// The document information's own keys: any other one is a custom property.
const STANDARD: [&str; 9] = [
    "Title",
    "Author",
    "Subject",
    "Keywords",
    "Creator",
    "Producer",
    "CreationDate",
    "ModDate",
    "Trapped",
];

/// The XMP properties holding what the document information holds: shown as the document
/// information, not among the other fields.
const MAPPED: [(&str, &str); 10] = [
    (DC, "title"),
    (DC, "creator"),
    (DC, "description"),
    (DC, "subject"),
    (PDF, "Keywords"),
    (PDF, "Producer"),
    (XMP, "CreatorTool"),
    (XMP, "CreateDate"),
    (XMP, "ModifyDate"),
    (XMP, "MetadataDate"),
];

/// The XMP properties holding dates: compared by the time they say, not as text.
const DATES: [(&str, &str); 3] = [
    (XMP, "CreateDate"),
    (XMP, "ModifyDate"),
    (XMP, "MetadataDate"),
];

/// The most XML nodes read of a packet: far more than metadata has.
const MAX_NODES: u32 = 1_000_000;
/// The longest name a custom property can have: PDF's limit for a name.
pub const MAX_NAME: usize = 127;
/// The mark Acrobat writes, with four hexadecimal digits, for a character an XML name can't
/// hold in a custom property's name (`my car` is `my\u{2182}0020car`).
const ESCAPE: char = '\u{2182}';

/// A document's metadata, as shown: where its two copies disagree, the newer's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    /// The title, author, subject, keywords, creator and producer.
    pub info: Info,
    /// When the document was made, as a PDF date (`D:20261227101530-05'00'`).
    pub created: Option<String>,
    /// When the document was last changed, as a PDF date.
    pub modified: Option<String>,
    /// The custom properties, each a name and a value, in the document's order.
    pub custom: Vec<(String, String)>,
    /// The XMP's other fields: those the above don't show.
    pub fields: Vec<Field>,
    /// Why the XMP can't be read, when it can't: a change then goes to the document
    /// information alone, the XMP left as it is.
    pub unreadable: Option<String>,
    /// A template's structures taken in ([`Metadata::take_template`]), written as they are.
    taken: Vec<KeptXml>,
}

/// An XMP field: its namespace, the prefix it is written with, its name and its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub ns: String,
    pub prefix: String,
    pub name: String,
    pub value: Value,
}

/// An XMP field's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    /// A text in several languages, each with its language (`x-default`, `fr-CA`), the
    /// default first.
    Lang(Vec<(String, String)>),
    /// A list: in order (`rdf:Seq`), or not (`rdf:Bag`).
    List {
        ordered: bool,
        items: Vec<String>,
    },
    /// Anything else (a structure, a link to a resource, a value with qualifiers), kept as it
    /// is written; `shown` is its text.
    Kept {
        shown: String,
    },
}

/// A metadata template (#255): what documents share, to put on others. Never the title,
/// the dates, the program that made the document, its own IDs or its PDF/A claim. Saved as
/// an XMP file, the format Acrobat and PDF-XChange save theirs in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Template {
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub custom: Vec<(String, String)>,
    /// The other fields; a structure's value is [`Value::Kept`], its XML carried with it.
    pub fields: Vec<Field>,
    kept: Vec<KeptXml>,
}

/// A property element kept as written, with the namespaces it uses, so that it can be put in
/// another packet as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct KeptXml {
    ns: String,
    name: String,
    xml: String,
    /// Each prefix in scope where it was written.
    scope: Scope,
}

/// Prefixes, each with its namespace (`""`: the default).
type Scope = Vec<(String, String)>;

impl Value {
    /// The value as the app shows it: a list's items between semicolons, the default
    /// language's text, a structure's text.
    pub fn shown(&self) -> String {
        match self {
            Value::Text(t) => t.clone(),
            Value::Lang(v) => v.first().map(|(_, t)| t.clone()).unwrap_or_default(),
            Value::List { items, .. } => items.join("; "),
            Value::Kept { shown } => shown.clone(),
        }
    }

    /// Whether it can be changed: a structure is kept as written, only removed.
    pub fn editable(&self) -> bool {
        !matches!(self, Value::Kept { .. })
    }

    /// The value with `text` shown in place of what it shows: a list's items split at
    /// semicolons, the default language's text replaced (and any other language's that
    /// said the same); a structure as it was.
    pub fn with_shown(&self, text: &str) -> Value {
        match self {
            Value::Text(_) => Value::Text(text.to_string()),
            Value::Lang(v) => Value::Lang(with_default(v, text)),
            Value::List { ordered, .. } => Value::List {
                ordered: *ordered,
                items: split(text, &[';']),
            },
            Value::Kept { .. } => self.clone(),
        }
    }
}

impl Field {
    /// A field of namespace `ns`, written with the prefix LimarePDF knows for it.
    pub fn new(ns: &str, name: &str, value: Value) -> Field {
        Field {
            ns: ns.to_string(),
            prefix: known_prefix(ns).unwrap_or("ns").to_string(),
            name: name.to_string(),
            value,
        }
    }

    /// Its name as written: `xmpRights:WebStatement`.
    pub fn label(&self) -> String {
        format!("{}:{}", self.prefix, self.name)
    }

    /// The group the app lists it under: its namespace's, or its prefix for one LimarePDF
    /// doesn't know.
    pub fn group(&self) -> String {
        match KNOWN.iter().find(|(ns, _, _)| *ns == self.ns) {
            Some((_, _, group)) => group.to_string(),
            None => self.prefix.clone(),
        }
    }

    fn is(&self, ns: &str, name: &str) -> bool {
        self.ns == ns && self.name == name
    }
}

/// The prefix LimarePDF writes for namespace `ns`, when it knows it.
pub fn known_prefix(ns: &str) -> Option<&'static str> {
    KNOWN.iter().find(|(n, _, _)| *n == ns).map(|(_, p, _)| *p)
}

/// Whether field `ns`:`name` is shown as something else: one of the document information's
/// properties or dates, or a custom property (`pdfx`). It isn't one of the other fields.
pub fn shown_elsewhere(ns: &str, name: &str) -> bool {
    ns == PDFX || MAPPED.contains(&(ns, name))
}

/// A new field's value holding `text`, of the kind XMP's specification gives field
/// `ns`:`name` (`dc:rights` a text in several languages, `dc:contributor` a list, its items
/// between semicolons); text for any other.
pub fn value_for(ns: &str, name: &str, text: &str) -> Value {
    let key = (ns, name);
    let lang = [(DC, "rights"), (RIGHTS, "UsageTerms")];
    let ordered = [(DC, "date")];
    let unordered = [
        (DC, "contributor"),
        (DC, "language"),
        (DC, "publisher"),
        (DC, "relation"),
        (DC, "type"),
        (XMP, "Identifier"),
        (XMP, "Advisory"),
        (RIGHTS, "Owner"),
        (PHOTOSHOP, "SupplementalCategories"),
    ];
    if lang.contains(&key) {
        Value::Lang(vec![("x-default".into(), text.into())])
    } else if ordered.contains(&key) || unordered.contains(&key) {
        Value::List {
            ordered: ordered.contains(&key),
            items: split(text, &[';']),
        }
    } else {
        Value::Text(text.into())
    }
}

/// Whether `name` can be an XMP field's name (an XML name without a colon).
pub fn valid_field_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(name_start) && chars.all(name_char)
}

/// Why `name` can't be a new custom property's name, when it can't. A name the document
/// already has stays whatever it is.
pub fn custom_name_problem(name: &str) -> Option<String> {
    if name.trim().is_empty() {
        return Some("a custom property needs a name".into());
    }
    if STANDARD.iter().any(|s| s.eq_ignore_ascii_case(name)) {
        return Some(format!(
            "\"{name}\" is one of the document's own properties, so it can't be a custom one"
        ));
    }
    if name.len() > MAX_NAME {
        return Some(format!(
            "a custom property's name can be at most {MAX_NAME} bytes long"
        ));
    }
    if name.chars().any(char::is_control) {
        return Some("a custom property's name can't hold control characters".into());
    }
    None
}

/// A PDF date (`D:…`) as the app shows it: `2026-12-27 10:15`, in this computer's time zone
/// when the date says its own.
pub fn shown_date(pdf_date: &str) -> Option<String> {
    crate::annots::pdf_date(pdf_date)
}

/// The time now, in this computer's time zone.
pub fn now() -> DateTime<FixedOffset> {
    chrono::Local::now().fixed_offset()
}

/// `t` as a PDF date, as Acrobat writes it: `D:20261227101530-05'00'`.
pub fn pdf_date(t: DateTime<FixedOffset>) -> String {
    crate::sig_sign::pdf_date(t)
}

impl Metadata {
    /// The namespace `prefix` stands for: one LimarePDF knows, or one the document's fields
    /// are written with.
    pub fn namespace(&self, prefix: &str) -> Option<String> {
        let known = KNOWN
            .iter()
            .find(|(_, p, _)| *p == prefix)
            .map(|(ns, _, _)| *ns);
        let own = || {
            self.fields
                .iter()
                .find(|f| f.prefix == prefix)
                .map(|f| f.ns.as_str())
        };
        known.or_else(own).map(String::from)
    }

    /// Takes in template `t` (#255, Q2 A): its fields replace those of the same names, and
    /// the rest stay. What a template never holds isn't taken from one made elsewhere either.
    pub fn take_template(&mut self, t: &Template) {
        let i = &mut self.info;
        for (to, from) in [
            (&mut i.author, &t.author),
            (&mut i.subject, &t.subject),
            (&mut i.keywords, &t.keywords),
        ] {
            if let Some(v) = from.as_ref().filter(|v| !v.is_empty()) {
                *to = Some(v.clone());
            }
        }
        for (name, value) in &t.custom {
            match self.custom.iter_mut().find(|(n, _)| n == name) {
                Some((_, v)) => *v = value.clone(),
                None => self.custom.push((name.clone(), value.clone())),
            }
        }
        for f in t.fields.iter().filter(|f| !left_out(&f.ns, &f.name)) {
            match self.fields.iter_mut().find(|g| g.is(&f.ns, &f.name)) {
                Some(g) => *g = f.clone(),
                None => self.fields.push(f.clone()),
            }
        }
        for k in &t.kept {
            self.taken.retain(|x| (&x.ns, &x.name) != (&k.ns, &k.name));
            self.taken.push(k.clone());
        }
    }
}

impl Template {
    /// The template an XMP file holds (one LimarePDF saved, or another app's), without what
    /// a template never holds.
    pub fn read(bytes: &[u8]) -> Result<Template> {
        if bytes.len() > MAX_XMP {
            bail!(
                "LimarePDF can't read this template: it is larger than the {} MiB LimarePDF reads",
                MAX_XMP >> 20
            );
        }
        let p = decode(bytes)
            .and_then(|(text, utf16)| Packet::parse(text, utf16))
            .map_err(|why| anyhow::anyhow!("LimarePDF can't read this template: {why}"))?;
        let side = Side::of_xmp(&p.props);
        let mut t = Template {
            author: side.info.author,
            subject: side.info.subject,
            keywords: side.info.keywords,
            custom: side.custom,
            ..Default::default()
        };
        for f in other_fields(&p.props) {
            if left_out(&f.ns, &f.name) {
                continue;
            }
            if !f.value.editable() {
                if let Some(k) = p.kept(&f.ns, &f.name) {
                    t.kept.push(k);
                }
            }
            t.fields.push(f);
        }
        Ok(t)
    }

    /// Whether it holds nothing at all.
    pub fn is_empty(&self) -> bool {
        self.author.is_none()
            && self.subject.is_none()
            && self.keywords.is_none()
            && self.custom.is_empty()
            && self.fields.is_empty()
    }

    /// The template as an XMP file.
    pub fn to_xmp(&self) -> Vec<u8> {
        let mut m = Metadata::default();
        m.take_template(self);
        let p = Packet::empty();
        let puts = puts(&m, &p);
        let text = p
            .changed(&puts, &m.taken, None)
            .unwrap_or_else(|| p.text.clone());
        text.into_bytes()
    }
}

/// Whether a template leaves the field out: it is the document's own (its title, dates,
/// IDs, history, the program that made it, its PDF/A claim) or the file's (its format).
fn left_out(ns: &str, name: &str) -> bool {
    ns == MM
        || ns == PDFAID
        || ns == PDFA_EXTENSION
        || [
            (DC, "title"),
            (DC, "format"),
            (XMP, "CreateDate"),
            (XMP, "ModifyDate"),
            (XMP, "MetadataDate"),
            (XMP, "CreatorTool"),
            (PDF, "Producer"),
            (PDF, "PDFVersion"),
            (PDF, "Trapped"),
        ]
        .contains(&(ns, name))
}

impl Pdf {
    /// The title, author, subject, keywords, creator and producer, as shown: see
    /// [`Pdf::metadata`].
    pub fn info(&self) -> Info {
        self.metadata().info
    }

    /// Set fields that are `Some`; an empty string removes the field. Both copies, the
    /// document information and the XMP, are written as shown.
    pub fn set_info(&mut self, info: &Info) -> Result<()> {
        let mut m = self.metadata();
        for (to, from) in [
            (&mut m.info.title, &info.title),
            (&mut m.info.author, &info.author),
            (&mut m.info.subject, &info.subject),
            (&mut m.info.keywords, &info.keywords),
            (&mut m.info.creator, &info.creator),
            (&mut m.info.producer, &info.producer),
        ] {
            if let Some(v) = from {
                *to = (!v.is_empty()).then(|| v.clone());
            }
        }
        self.set_metadata(&m)
    }

    /// The document's metadata, as shown. Where the document information and the XMP
    /// disagree (another program changed one), the one changed later by their dates is
    /// shown, as the PDF standard advises, and the document information when that can't be
    /// told; a property only one holds is shown from it.
    pub fn metadata(&self) -> Metadata {
        let info = self.info_side();
        let packet = self.read_xmp();
        let (props, unreadable) = match &packet {
            Ok(Some(p)) => (&p.props[..], None),
            Ok(None) => (&[][..], None),
            Err(why) => (&[][..], Some(why.clone())),
        };
        let xmp = Side::of_xmp(props);
        let info_time = info.modified.as_deref().and_then(time_of_pdf_date);
        let xmp_newer = matches!((info_time, xmp.changed), (Some(i), Some(x)) if x > i);
        let (a, b) = if xmp_newer {
            (&xmp, &info)
        } else {
            (&info, &xmp)
        };
        let either = |x: &Option<String>, y: &Option<String>| x.clone().or_else(|| y.clone());
        let mut custom = a.custom.clone();
        for (name, value) in &b.custom {
            if !custom.iter().any(|(n, _)| n == name) {
                custom.push((name.clone(), value.clone()));
            }
        }
        Metadata {
            info: Info {
                title: either(&a.info.title, &b.info.title),
                author: either(&a.info.author, &b.info.author),
                subject: either(&a.info.subject, &b.info.subject),
                keywords: either(&a.info.keywords, &b.info.keywords),
                creator: either(&a.info.creator, &b.info.creator),
                producer: either(&a.info.producer, &b.info.producer),
            },
            created: either(&a.created, &b.created),
            modified: either(&a.modified, &b.modified),
            custom,
            fields: other_fields(props),
            unreadable,
            taken: Vec::new(),
        }
    }

    /// Writes `m` into both copies, so they agree: the document information and the XMP
    /// (made for a document that has none). XMP that can't be read is left as it is
    /// ([`Metadata::unreadable`]). A new custom property's name is refused as
    /// [`custom_name_problem`] says, and so is a field's that isn't an XML name.
    pub fn set_metadata(&mut self, m: &Metadata) -> Result<()> {
        self.write_metadata(m, now(), true)
    }

    /// The template of what the document shares with others (#255, Q2 A), with `m`'s
    /// values: its author, subject, keywords, custom properties and other fields.
    pub fn template_of(&self, m: &Metadata) -> Template {
        let packet = self.read_xmp().ok().flatten();
        let mut t = Template {
            author: m.info.author.clone(),
            subject: m.info.subject.clone(),
            keywords: m.info.keywords.clone(),
            custom: m.custom.clone(),
            ..Default::default()
        };
        for f in m.fields.iter().filter(|f| !left_out(&f.ns, &f.name)) {
            if !f.value.editable() {
                let taken = m
                    .taken
                    .iter()
                    .find(|k| (&k.ns, &k.name) == (&f.ns, &f.name));
                let kept = taken
                    .cloned()
                    .or_else(|| packet.as_ref().and_then(|p| p.kept(&f.ns, &f.name)));
                match kept {
                    Some(k) => t.kept.push(k),
                    None => continue,
                }
            }
            t.fields.push(f.clone());
        }
        t
    }

    /// Sets when the document was last changed to now, in both copies, as every save does
    /// (#255, Q3 A). XMP isn't made for a document that has none, nor anything for one that
    /// has neither copy (its metadata removed, say).
    pub fn stamp_modified(&mut self) -> Result<()> {
        self.stamp_modified_at(now())
    }

    /// [`Pdf::stamp_modified`], at `t`.
    pub fn stamp_modified_at(&mut self, t: DateTime<FixedOffset>) -> Result<()> {
        let xmp = (self.doc.catalog().ok()).is_some_and(|c| c.has(b"Metadata"));
        if self.info_dict().is_none() && !xmp {
            return Ok(());
        }
        let mut m = self.metadata();
        m.modified = Some(pdf_date(t));
        self.write_metadata(&m, t, false)
    }

    /// Sets when a new document was made, and last changed, to now.
    pub fn stamp_created(&mut self) -> Result<()> {
        let t = now();
        let mut m = self.metadata();
        m.created = Some(pdf_date(t));
        m.modified = m.created.clone();
        self.write_metadata(&m, t, false)
    }

    fn write_metadata(&mut self, m: &Metadata, t: DateTime<FixedOffset>, make: bool) -> Result<()> {
        let was = self.info_side();
        let was_xmp = self.read_xmp();
        // Names the document has already stay whatever they are.
        let mut had: Vec<String> = was.custom.iter().map(|(n, _)| n.clone()).collect();
        let mut had_fields: Vec<(String, String)> = Vec::new();
        if let Ok(Some(p)) = &was_xmp {
            had.extend(Side::of_xmp(&p.props).custom.into_iter().map(|(n, _)| n));
            had_fields.extend(other_fields(&p.props).into_iter().map(|f| (f.ns, f.name)));
        }
        for (i, (name, _)) in m.custom.iter().enumerate() {
            if m.custom[..i].iter().any(|(n, _)| n == name) {
                bail!("there are two custom properties named \"{name}\"");
            }
            if had.contains(name) {
                continue;
            }
            if let Some(why) = custom_name_problem(name) {
                bail!("{why}");
            }
        }
        for (i, f) in m.fields.iter().enumerate() {
            if m.fields[..i].iter().any(|g| g.is(&f.ns, &f.name)) {
                bail!("there are two fields named {}", f.label());
            }
            if had_fields
                .iter()
                .any(|(ns, name)| (ns, name) == (&f.ns, &f.name))
            {
                continue;
            }
            if f.ns.is_empty() || !valid_field_name(&f.name) {
                bail!("\"{}\" can't be the name of an XMP field", f.name);
            }
            if shown_elsewhere(&f.ns, &f.name) {
                bail!(
                    "{} is one of the document's properties or a custom property, not another \
                     field",
                    f.label()
                );
            }
        }
        self.write_info(m, &was);
        if let Ok(packet) = was_xmp {
            let had = packet.is_some();
            let p = packet.unwrap_or_else(Packet::empty);
            if had || make {
                if let Some(text) = p.changed(&puts(m, &p), &m.taken, Some(t)) {
                    self.write_xmp(&text, p.utf16);
                }
            }
        }
        Ok(())
    }

    /// The document information dictionary, if there is one.
    fn info_dict(&self) -> Option<&lopdf::Dictionary> {
        let o = self.doc.trailer.get(b"Info").ok()?;
        self.doc.dereference(o).ok()?.1.as_dict().ok()
    }

    /// A document information entry's value as text, as shown: a text string, or a number,
    /// name or truth another program stored.
    fn shown_value(&self, o: &Object) -> Option<String> {
        match self.doc.dereference(o).ok()?.1 {
            Object::String(b, _) => Some(decode_shown_text(b)),
            Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
            Object::Integer(i) => Some(i.to_string()),
            Object::Real(r) => Some(r.to_string()),
            Object::Boolean(b) => Some(b.to_string()),
            _ => None,
        }
    }

    /// What the document information holds.
    fn info_side(&self) -> Side {
        let Some(d) = self.info_dict() else {
            return Side::default();
        };
        let get = |k: &str| {
            let v = d.get(k.as_bytes()).ok().and_then(|o| self.shown_value(o));
            v.filter(|v| !v.is_empty())
        };
        let custom = d
            .iter()
            .map(|(k, v)| (String::from_utf8_lossy(k).into_owned(), v))
            .filter(|(k, _)| !k.is_empty() && !STANDARD.contains(&k.as_str()))
            .filter_map(|(k, v)| Some((k, self.shown_value(v)?)))
            .collect();
        Side {
            info: Info {
                title: get("Title"),
                author: get("Author"),
                subject: get("Subject"),
                keywords: get("Keywords"),
                creator: get("Creator"),
                producer: get("Producer"),
            },
            created: get("CreationDate"),
            modified: get("ModDate"),
            changed: None,
            custom,
        }
    }

    /// Writes `m` into the document information, which held `was`: what didn't change is
    /// left as it was written. Made when there is something to write and none is there; one
    /// written in the trailer itself is moved into an object of its own.
    fn write_info(&mut self, m: &Metadata, was: &Side) {
        let i = &m.info;
        let six = [
            ("Title", &i.title, &was.info.title),
            ("Author", &i.author, &was.info.author),
            ("Subject", &i.subject, &was.info.subject),
            ("Keywords", &i.keywords, &was.info.keywords),
            ("Creator", &i.creator, &was.info.creator),
            ("Producer", &i.producer, &was.info.producer),
            ("CreationDate", &m.created, &was.created),
            ("ModDate", &m.modified, &was.modified),
        ];
        let wanted = six
            .iter()
            .any(|(_, v, _)| v.as_ref().is_some_and(|v| !v.is_empty()))
            || !m.custom.is_empty();
        let id = match self.doc.trailer.get(b"Info") {
            Ok(Object::Reference(id)) if self.doc.get_dictionary(*id).is_ok() => *id,
            Ok(Object::Dictionary(d)) => {
                let id = self.doc.add_object(d.clone());
                self.doc.trailer.set("Info", id);
                id
            }
            _ if !wanted => return,
            _ => {
                let id = self.doc.add_object(lopdf::Dictionary::new());
                self.doc.trailer.set("Info", Object::Reference(id));
                id
            }
        };
        let custom_keys: Vec<(Vec<u8>, String, String)> = self
            .doc
            .get_dictionary(id)
            .map(|d| {
                d.iter()
                    .filter(|(k, _)| !STANDARD.contains(&String::from_utf8_lossy(k).as_ref()))
                    .filter_map(|(k, v)| {
                        let name = String::from_utf8_lossy(k).into_owned();
                        Some((k.clone(), name, self.shown_value(v)?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let Ok(d) = self.doc.get_dictionary_mut(id) else {
            return;
        };
        // A date read from the XMP is written another way (+00'00' for Z): the same time,
        // unless one of them has a zone and the other none ([`xmp_date_of`]).
        let same_time = |v: &str, then: &Option<String>| {
            let Some(then) = then.as_deref() else {
                return false;
            };
            let t = time_of_pdf_date(then);
            t.is_some() && t == time_of_pdf_date(v) && pdf_zoned(then) == pdf_zoned(v)
        };
        for (key, now, then) in six {
            match now.as_ref().filter(|v| !v.is_empty()) {
                Some(v) if then.as_ref() == Some(v) => {}
                Some(v) if key.ends_with("Date") && same_time(v, then) => {}
                Some(v) if key.ends_with("Date") => d.set(
                    key,
                    Object::String(v.as_bytes().to_vec(), StringFormat::Literal),
                ),
                Some(v) => d.set(key, Object::String(encode_text(v), StringFormat::Literal)),
                None => {
                    d.remove(key.as_bytes());
                }
            }
        }
        for (key, name, _) in &custom_keys {
            if !m.custom.iter().any(|(n, _)| n == name) {
                d.remove(key);
            }
        }
        for (name, value) in &m.custom {
            match custom_keys.iter().find(|(_, n, _)| n == name) {
                Some((_, _, v)) if v == value => {}
                Some((key, _, _)) => d.set(
                    key.clone(),
                    Object::String(encode_text(value), StringFormat::Literal),
                ),
                None => d.set(
                    name.as_bytes().to_vec(),
                    Object::String(encode_text(value), StringFormat::Literal),
                ),
            }
        }
    }

    /// The XMP packet, read: `None` when there is none, `Err` saying why when it can't be
    /// read.
    fn read_xmp(&self) -> std::result::Result<Option<Packet>, String> {
        let Some(o) = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"Metadata").ok())
        else {
            return Ok(None);
        };
        let s = (self.doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_stream().ok())
            .ok_or("it isn't stored as metadata is")?;
        let too_large = || {
            format!(
                "it is larger than the {} MiB LimarePDF reads",
                MAX_XMP >> 20
            )
        };
        let bytes = if s.dict.has(b"Filter") {
            s.decompressed_content_with_limit(MAX_XMP)
                .map_err(|e| match e {
                    lopdf::Error::Decompress(lopdf::DecompressError::MemoryLimitExceeded {
                        ..
                    }) => too_large(),
                    _ => "it is compressed in a way LimarePDF can't expand".to_string(),
                })?
        } else if s.content.len() > MAX_XMP {
            return Err(too_large());
        } else {
            s.content.clone()
        };
        let (text, utf16) = decode(&bytes)?;
        Packet::parse(text, utf16).map(Some)
    }

    /// Stores `text` as the XMP packet, as it was stored (UTF-16 when it was), plain: in the
    /// stream that held it, or a new one.
    fn write_xmp(&mut self, text: &str, utf16: Option<bool>) {
        let bytes = match utf16 {
            None => text.as_bytes().to_vec(),
            Some(big) => text
                .encode_utf16()
                .flat_map(|u| {
                    if big {
                        u.to_be_bytes()
                    } else {
                        u.to_le_bytes()
                    }
                })
                .collect(),
        };
        let old = (self.doc.catalog().ok())
            .and_then(|c| c.get(b"Metadata").ok())
            .and_then(|o| o.as_reference().ok());
        if let Some(Ok(Object::Stream(s))) = old.map(|id| self.doc.get_object_mut(id)) {
            s.set_plain_content(bytes);
            s.dict.set("Type", "Metadata");
            s.dict.set("Subtype", "XML");
            s.allows_compression = false;
            return;
        }
        let s = Stream::new(
            dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
            bytes,
        )
        .with_compression(false);
        let id: ObjectId = self.doc.add_object(s);
        if let Ok(c) = self.doc.catalog_mut() {
            c.set("Metadata", id);
        }
    }
}

/// What one copy holds: the six properties, the dates and the custom properties.
#[derive(Default)]
struct Side {
    info: Info,
    created: Option<String>,
    modified: Option<String>,
    /// When the copy was last changed, as it says (the XMP's metadata date, or its own date of
    /// change); the document information's is `modified`.
    changed: Option<DateTime<FixedOffset>>,
    custom: Vec<(String, String)>,
}

impl Side {
    fn of_xmp(props: &[Prop]) -> Side {
        let get = |ns: &str, name: &str| props.iter().find(|p| p.ns == ns && p.name == name);
        let text = |ns: &str, name: &str| get(ns, name).and_then(|p| shown_text(&p.value));
        let list = |ns: &str, name: &str, sep: &str| {
            get(ns, name).and_then(|p| match &p.value {
                Value::List { items, .. } => {
                    let v: Vec<&str> = (items.iter().map(|s| s.trim()))
                        .filter(|s| !s.is_empty())
                        .collect();
                    (!v.is_empty()).then(|| v.join(sep))
                }
                v => shown_text(v),
            })
        };
        let date = |name: &str| text(XMP, name).as_deref().and_then(xmp_time);
        let mut custom: Vec<(String, String)> = Vec::new();
        for p in props.iter().filter(|p| p.ns == PDFX) {
            let name = from_xml_name(&p.name);
            let own = STANDARD.iter().any(|s| s.eq_ignore_ascii_case(&name));
            if own || name.is_empty() || custom.iter().any(|(n, _)| *n == name) {
                continue;
            }
            custom.push((name, p.value.shown()));
        }
        Side {
            info: Info {
                title: text(DC, "title"),
                author: list(DC, "creator", "; "),
                subject: text(DC, "description"),
                keywords: text(PDF, "Keywords").or_else(|| list(DC, "subject", ", ")),
                creator: text(XMP, "CreatorTool"),
                producer: text(PDF, "Producer"),
            },
            created: text(XMP, "CreateDate").as_deref().and_then(pdf_date_of),
            modified: text(XMP, "ModifyDate").as_deref().and_then(pdf_date_of),
            changed: date("MetadataDate").or_else(|| date("ModifyDate")),
            custom,
        }
    }
}

/// A value's text when it shows one: a structure's doesn't count.
fn shown_text(v: &Value) -> Option<String> {
    let t = match v {
        Value::Kept { .. } => return None,
        v => v.shown(),
    };
    (!t.trim().is_empty()).then_some(t)
}

/// The XMP's fields other than those the document information holds and the custom
/// properties: the first of each name.
fn other_fields(props: &[Prop]) -> Vec<Field> {
    let mut out: Vec<Field> = Vec::new();
    for p in props {
        let mapped = MAPPED.contains(&(p.ns.as_str(), p.name.as_str()));
        if mapped || p.ns == PDFX || out.iter().any(|f| f.is(&p.ns, &p.name)) {
            continue;
        }
        let prefix = match p.prefix.is_empty() {
            true => known_prefix(&p.ns).unwrap_or("ns").to_string(),
            false => p.prefix.clone(),
        };
        out.push(Field {
            ns: p.ns.clone(),
            prefix,
            name: p.name.clone(),
            value: p.value.clone(),
        });
    }
    out
}

/// What the XMP should hold of `m`, property by property: a value, or `None` for none.
struct Put {
    ns: String,
    prefix: String,
    name: String,
    value: Option<Value>,
}

/// `m` as the XMP's properties, `p` being the packet as it is: the six, the dates, the
/// custom properties and the other fields, with those `m` no longer has removed.
fn puts(m: &Metadata, p: &Packet) -> Vec<Put> {
    let mut out: Vec<Put> = Vec::new();
    let mut put = |ns: &str, name: &str, value: Option<Value>| {
        let prefix = known_prefix(ns).unwrap_or("ns").to_string();
        out.push(Put {
            ns: ns.into(),
            prefix,
            name: name.into(),
            value,
        })
    };
    let old = |ns: &str, name: &str| p.props.iter().find(|x| x.ns == ns && x.name == name);
    let some = |v: &Option<String>| v.clone().filter(|v| !v.trim().is_empty());
    let lang = |ns: &str, name: &str, v: &Option<String>| {
        let v = some(v)?;
        Some(match old(ns, name).map(|x| &x.value) {
            Some(Value::Lang(was)) if !was.is_empty() => Value::Lang(with_default(was, &v)),
            _ => Value::Lang(vec![("x-default".into(), v)]),
        })
    };
    let i = &m.info;
    put(DC, "title", lang(DC, "title", &i.title));
    let authors = some(&i.author).map(|a| Value::List {
        ordered: true,
        items: split(&a, &[';']),
    });
    put(DC, "creator", authors);
    put(DC, "description", lang(DC, "description", &i.subject));
    put(PDF, "Keywords", some(&i.keywords).map(Value::Text));
    let subjects = some(&i.keywords).map(|k| Value::List {
        ordered: false,
        items: split(&k, &[',', ';']),
    });
    put(DC, "subject", subjects);
    put(XMP, "CreatorTool", some(&i.creator).map(Value::Text));
    put(PDF, "Producer", some(&i.producer).map(Value::Text));
    for (name, date) in [("CreateDate", &m.created), ("ModifyDate", &m.modified)] {
        match date.as_deref().map(xmp_date_of) {
            None => put(XMP, name, None),
            Some(Some(d)) => put(XMP, name, Some(Value::Text(d))),
            // A date the document information holds that can't be read: the XMP's stays.
            Some(None) => {}
        }
    }
    for (name, value) in &m.custom {
        put(PDFX, &xml_name(name), Some(Value::Text(value.clone())));
    }
    for x in p.props.iter().filter(|x| x.ns == PDFX) {
        let name = from_xml_name(&x.name);
        let own = STANDARD.iter().any(|s| s.eq_ignore_ascii_case(&name)) || name.is_empty();
        if !own && !m.custom.iter().any(|(n, _)| *n == name) {
            put(PDFX, &x.name, None);
        }
    }
    for f in m.fields.iter().filter(|f| f.value.editable()) {
        out.push(Put {
            ns: f.ns.clone(),
            prefix: f.prefix.clone(),
            name: f.name.clone(),
            value: Some(f.value.clone()),
        });
    }
    for f in other_fields(&p.props) {
        let kept = m.fields.iter().any(|g| g.is(&f.ns, &f.name));
        let taken = m.taken.iter().any(|k| (&k.ns, &k.name) == (&f.ns, &f.name));
        if !kept && !taken {
            out.push(Put {
                ns: f.ns,
                prefix: f.prefix,
                name: f.name,
                value: None,
            });
        }
    }
    out
}

/// A language alternative's items with `text` as the default's (made the first when there
/// is none), and any other language's that said what the default did.
fn with_default(was: &[(String, String)], text: &str) -> Vec<(String, String)> {
    let old = was.first().map(|(_, t)| t.clone()).unwrap_or_default();
    let mut v: Vec<(String, String)> = (was.iter())
        .map(|(l, t)| {
            let same = *t == old || l.eq_ignore_ascii_case("x-default");
            (l.clone(), if same { text.to_string() } else { t.clone() })
        })
        .collect();
    if !v.iter().any(|(l, _)| l.eq_ignore_ascii_case("x-default")) {
        v.insert(0, ("x-default".into(), text.to_string()));
    }
    v
}

/// `s`'s parts between any of `seps`, trimmed, the empty ones left out.
fn split(s: &str, seps: &[char]) -> Vec<String> {
    s.split(|c| seps.contains(&c))
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect()
}

/// An XMP packet as stored: its text, how to store it again, its properties and where new
/// ones go.
struct Packet {
    text: String,
    /// `Some(big-endian)` when it was stored as UTF-16.
    utf16: Option<bool>,
    props: Vec<Prop>,
    end: End,
    /// The descriptions' subject (`rdf:about`), the same for the new one.
    about: String,
}

/// Where new descriptions go in the RDF element: before its end tag (at the byte), or in
/// place of the `/>` at the byte, with the element's name to close it with.
enum End {
    Before(usize),
    SelfClosed(usize, String),
}

/// A property as it is written in a description.
struct Prop {
    ns: String,
    /// Its prefix where it is written (empty for the default namespace).
    prefix: String,
    name: String,
    value: Value,
    /// The text that is the property, with the space before it: taken out when it is
    /// removed or replaced.
    cut: Range<usize>,
    /// For a property written as an element: its text and the prefixes in scope there.
    element: Option<(Range<usize>, Scope)>,
}

/// `bytes` as text: UTF-8, or UTF-16 by its byte order mark or its first character, with
/// `Some(big-endian)` then.
fn decode(bytes: &[u8]) -> std::result::Result<(String, Option<bool>), String> {
    let utf16 = |big: bool| -> Option<(String, Option<bool>)> {
        let (pairs, _) = bytes.as_chunks::<2>();
        let units = pairs.iter().map(|&pair| match big {
            true => u16::from_be_bytes(pair),
            false => u16::from_le_bytes(pair),
        });
        let text = char::decode_utf16(units).collect::<std::result::Result<String, _>>();
        text.ok().map(|t| (t, Some(big)))
    };
    let read = match bytes {
        [0xFE, 0xFF, ..] | [0, b'<', ..] => utf16(true),
        [0xFF, 0xFE, ..] | [b'<', 0, ..] => utf16(false),
        _ => std::str::from_utf8(bytes)
            .ok()
            .map(|t| (t.to_string(), None)),
    };
    read.ok_or_else(|| "it isn't text LimarePDF can read".into())
}

fn options<'i>() -> ParsingOptions<'i> {
    ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_NODES,
        ..Default::default()
    }
}

impl Packet {
    /// The packet LimarePDF writes for a document that has none, before any property.
    fn empty() -> Packet {
        let text = format!(
            "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
             <x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"LimarePDF\">\n   \
             <rdf:RDF xmlns:rdf=\"{RDF}\">\n   </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>"
        );
        Packet::parse(text, None).expect("LimarePDF's own empty packet reads")
    }

    /// Reads `text`'s XML from its first `<` (a packet may start with a byte order mark):
    /// every description's properties, as attributes and as elements.
    fn parse(text: String, utf16: Option<bool>) -> std::result::Result<Packet, String> {
        let unreadable = || "it isn't XMP LimarePDF can read".to_string();
        let at = text.find('<').ok_or_else(unreadable)?;
        let doc = roxmltree::Document::parse_with_options(&text[at..], options())
            .map_err(|_| unreadable())?;
        let rdf = (doc.descendants())
            .find(|n| n.has_tag_name((RDF, "RDF")))
            .ok_or_else(unreadable)?;
        let mut props = Vec::new();
        let mut about = None;
        for d in rdf
            .children()
            .filter(|n| n.has_tag_name((RDF, "Description")))
        {
            if about.is_none() {
                about = d.attribute((RDF, "about")).map(str::to_string);
            }
            for a in d.attributes() {
                let Some(ns) = a.namespace().filter(|ns| *ns != RDF && *ns != XML) else {
                    continue;
                };
                let r = a.range();
                props.push(Prop {
                    ns: ns.to_string(),
                    prefix: d.lookup_prefix(ns).unwrap_or_default().to_string(),
                    name: a.name().to_string(),
                    value: Value::Text(a.value().to_string()),
                    cut: space_before(&text, at + r.start)..at + r.end,
                    element: None,
                });
            }
            for e in d.children().filter(Node::is_element) {
                let Some(ns) = e.tag_name().namespace() else {
                    continue;
                };
                let r = e.range();
                let scope = (e.namespaces())
                    .map(|n| {
                        (
                            n.name().unwrap_or_default().to_string(),
                            n.uri().to_string(),
                        )
                    })
                    .collect();
                props.push(Prop {
                    ns: ns.to_string(),
                    prefix: e.lookup_prefix(ns).unwrap_or_default().to_string(),
                    name: e.tag_name().name().to_string(),
                    value: classify(e),
                    cut: space_before(&text, at + r.start)..at + r.end,
                    element: Some((at + r.start..at + r.end, scope)),
                });
            }
        }
        let r = rdf.range();
        let written = &text[at + r.start..at + r.end];
        let end = match written.rfind("</") {
            Some(i) => End::Before(at + r.start + i),
            None => {
                let name: String = (written[1..].chars())
                    .take_while(|c| !c.is_whitespace() && *c != '/' && *c != '>')
                    .collect();
                End::SelfClosed(at + r.end - 2, name)
            }
        };
        Ok(Packet {
            text,
            utf16,
            props,
            end,
            about: about.unwrap_or_default(),
        })
    }

    /// Property `ns`:`name`, the first written as an element, as it is written.
    fn kept(&self, ns: &str, name: &str) -> Option<KeptXml> {
        let p =
            (self.props.iter()).find(|p| p.ns == ns && p.name == name && p.element.is_some())?;
        let (range, scope) = p.element.as_ref()?;
        Some(KeptXml {
            ns: ns.to_string(),
            name: name.to_string(),
            xml: self.text[range.clone()].to_string(),
            scope: scope.clone(),
        })
    }

    /// The packet's text holding `puts` and the structures `taken` (each in place of any
    /// property of its name), with the metadata date `when` when it is given; `None` when
    /// that changes nothing.
    fn changed(
        &self,
        puts: &[Put],
        taken: &[KeptXml],
        when: Option<DateTime<FixedOffset>>,
    ) -> Option<String> {
        let mut cuts: Vec<Range<usize>> = Vec::new();
        let mut adds: Vec<(&str, &str, &str, Value)> = Vec::new();
        let each = |ns: &str, name: &str| -> Vec<Range<usize>> {
            (self.props.iter())
                .filter(|p| p.ns == ns && p.name == name)
                .map(|p| p.cut.clone())
                .collect()
        };
        for put in puts {
            let now: Vec<&Prop> = (self.props.iter())
                .filter(|p| p.ns == put.ns && p.name == put.name)
                .collect();
            match &put.value {
                Some(v) if now.len() == 1 && same(&now[0].value, v, &put.ns, &put.name) => {}
                Some(v) => {
                    cuts.extend(now.iter().map(|p| p.cut.clone()));
                    adds.push((&put.ns, &put.prefix, &put.name, v.clone()));
                }
                None => cuts.extend(now.iter().map(|p| p.cut.clone())),
            }
        }
        for k in taken {
            cuts.extend(each(&k.ns, &k.name));
        }
        if cuts.is_empty() && adds.is_empty() && taken.is_empty() {
            return None;
        }
        if let Some(t) = when {
            cuts.extend(each(XMP, "MetadataDate"));
            adds.push((XMP, "xmp", "MetadataDate", Value::Text(xmp_date(t))));
        }
        cuts.sort_by_key(|r| r.start);
        cuts.dedup();
        let mut new = String::new();
        if !adds.is_empty() {
            let mut decls: Vec<(String, String)> = vec![("rdf".into(), RDF.into())];
            let mut body = String::new();
            for (ns, hint, name, value) in &adds {
                let prefix = prefix_for(&mut decls, ns, hint);
                body.push_str("\n         ");
                body.push_str(&element(&prefix, name, value));
            }
            new.push_str(&format!(
                "\n      <rdf:Description rdf:about=\"{}\"",
                escape(&self.about, true)
            ));
            for (p, u) in &decls {
                new.push_str(&format!("\n            xmlns:{p}=\"{}\"", escape(u, true)));
            }
            new.push('>');
            new.push_str(&body);
            new.push_str("\n      </rdf:Description>");
        }
        for k in taken {
            new.push_str(&format!(
                "\n      <rdf:Description rdf:about=\"{}\" xmlns:rdf=\"{RDF}\"",
                escape(&self.about, true)
            ));
            for (p, u) in k.scope.iter().filter(|(p, _)| p != "rdf" && p != "xml") {
                let decl = if p.is_empty() {
                    "xmlns".into()
                } else {
                    format!("xmlns:{p}")
                };
                new.push_str(&format!(" {decl}=\"{}\"", escape(u, true)));
            }
            new.push('>');
            new.push_str(&k.xml);
            new.push_str("</rdf:Description>");
        }
        new.push_str("\n   ");
        let (point, gap) = match &self.end {
            End::Before(i) => (*i, 0),
            End::SelfClosed(i, _) => (*i, 2),
        };
        let mut out = String::with_capacity(self.text.len() + new.len());
        let mut at = 0;
        for c in cuts.iter().filter(|c| c.end <= point) {
            if c.start >= at {
                out.push_str(&self.text[at..c.start]);
                at = c.end;
            }
        }
        out.push_str(&self.text[at..point]);
        match &self.end {
            End::Before(_) => out.push_str(&new),
            End::SelfClosed(_, name) => {
                out.push('>');
                out.push_str(&new);
                out.push_str(&format!("</{name}>"));
            }
        }
        out.push_str(&self.text[point + gap..]);
        Some(out)
    }
}

/// Whether property `ns`:`name`'s value `a` says what `b` does: a date at the same time.
fn same(a: &Value, b: &Value, ns: &str, name: &str) -> bool {
    match (a, b) {
        // The same time, both with a zone or both without one ([`xmp_date_of`]).
        (Value::Text(x), Value::Text(y)) if DATES.contains(&(ns, name)) => {
            let time = matches!((xmp_time(x), xmp_time(y)), (Some(s), Some(t)) if s == t);
            x == y || (time && xmp_zoned(x) == xmp_zoned(y))
        }
        _ => a == b,
    }
}

/// The prefix to write namespace `ns` with in a new description declaring `decls`, which it
/// joins: LimarePDF's own for it, `hint` (how it was written), or a new one.
fn prefix_for(decls: &mut Vec<(String, String)>, ns: &str, hint: &str) -> String {
    if let Some((p, _)) = decls.iter().find(|(_, u)| u == ns) {
        return p.clone();
    }
    let free = |p: &str, decls: &[(String, String)]| {
        valid_field_name(p)
            && !p.eq_ignore_ascii_case("xml")
            && !p.eq_ignore_ascii_case("xmlns")
            && !decls.iter().any(|(q, _)| q == p)
    };
    let prefix = [known_prefix(ns).unwrap_or_default(), hint]
        .into_iter()
        .find(|p| free(p, decls))
        .map(String::from)
        .unwrap_or_else(|| {
            (1..)
                .map(|n| format!("ns{n}"))
                .find(|p| free(p, decls))
                .unwrap_or_default()
        });
    decls.push((prefix.clone(), ns.to_string()));
    prefix
}

/// Property `prefix`:`name` holding `value`, as an element.
fn element(prefix: &str, name: &str, value: &Value) -> String {
    let q = format!("{prefix}:{name}");
    match value {
        Value::Text(t) => format!("<{q}>{}</{q}>", escape(t, false)),
        Value::Lang(v) => {
            let items: String = (v.iter())
                .map(|(l, t)| {
                    let (l, t) = (escape(l, true), escape(t, false));
                    format!("<rdf:li xml:lang=\"{l}\">{t}</rdf:li>")
                })
                .collect();
            format!("<{q}><rdf:Alt>{items}</rdf:Alt></{q}>")
        }
        Value::List { ordered, items } => {
            let kind = if *ordered { "Seq" } else { "Bag" };
            let items: String = (items.iter())
                .map(|t| format!("<rdf:li>{}</rdf:li>", escape(t, false)))
                .collect();
            format!("<{q}><rdf:{kind}>{items}</rdf:{kind}></{q}>")
        }
        // Never written this way: a structure stays as it was written.
        Value::Kept { .. } => String::new(),
    }
}

/// `t` as XML text, or an attribute's value: what XML can't hold left out, the rest as it
/// reads back.
fn escape(t: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            c if xml_char(c) => out.push(c),
            _ => {}
        }
    }
    out
}

/// Whether XML 1.0 can hold `c`.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

/// Whether an XML name can start with `c`.
fn name_start(c: char) -> bool {
    matches!(c,
        'A'..='Z' | 'a'..='z' | '_' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}'
        | '\u{F8}'..='\u{2FF}' | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}'
        | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}'
        | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
        | '\u{10000}'..='\u{EFFFF}')
}

/// Whether an XML name can hold `c` after its first character.
fn name_char(c: char) -> bool {
    name_start(c)
        || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

/// A custom property's name as an XML name, as Acrobat writes it in `pdfx`: a character the
/// name can't hold, and the mark itself, as [`ESCAPE`] and its four hexadecimal digits.
fn xml_name(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        let fits = if i == 0 { name_start(c) } else { name_char(c) };
        if fits && c != ESCAPE {
            out.push(c);
        } else {
            for u in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("{ESCAPE}{u:04X}"));
            }
        }
    }
    out
}

/// [`xml_name`]'s name as the custom property's.
fn from_xml_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut units: Vec<u16> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let hex: String = chars[i + 1..].iter().take(4).collect();
        let code = (chars[i] == ESCAPE && hex.len() == 4)
            .then(|| u16::from_str_radix(&hex, 16).ok())
            .flatten();
        match code {
            Some(u) => {
                units.push(u);
                i += 5;
            }
            None => {
                units.extend_from_slice(chars[i].encode_utf16(&mut [0; 2]));
                i += 1;
            }
        }
    }
    String::from_utf16_lossy(&units)
}

/// What a property element holds: text, a language alternative or a list of texts; or
/// anything else, kept as written.
fn classify(e: Node) -> Value {
    let blank = |n: Node| {
        (n.children().filter(|c| c.is_text())).all(|c| c.text().unwrap_or("").trim().is_empty())
    };
    let elements: Vec<Node> = e.children().filter(Node::is_element).collect();
    if e.attributes().next().is_none() {
        match elements[..] {
            [] => return Value::Text(text_of(e)),
            [c] if blank(e) && c.attributes().next().is_none() && blank(c) => {
                let items: Vec<Node> = c.children().filter(Node::is_element).collect();
                let plain = |li: &Node, lang: bool| {
                    li.has_tag_name((RDF, "li"))
                        && !li.children().any(|n| n.is_element())
                        && li
                            .attributes()
                            .all(|a| lang && a.namespace() == Some(XML) && a.name() == "lang")
                };
                match c.tag_name() {
                    n if n.namespace() == Some(RDF)
                        && n.name() == "Alt"
                        && items.iter().all(|li| plain(li, true)) =>
                    {
                        let mut v: Vec<(String, String)> = (items.iter())
                            .map(|li| {
                                let lang = li.attribute((XML, "lang")).unwrap_or("x-default");
                                (lang.to_string(), text_of(*li))
                            })
                            .collect();
                        if let Some(i) = v
                            .iter()
                            .position(|(l, _)| l.eq_ignore_ascii_case("x-default"))
                        {
                            let d = v.remove(i);
                            v.insert(0, d);
                        }
                        return Value::Lang(v);
                    }
                    n if n.namespace() == Some(RDF)
                        && matches!(n.name(), "Seq" | "Bag")
                        && items.iter().all(|li| plain(li, false)) =>
                    {
                        return Value::List {
                            ordered: n.name() == "Seq",
                            items: items.iter().map(|li| text_of(*li)).collect(),
                        };
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let mut shown: Vec<&str> = (e.descendants())
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    if shown.is_empty() {
        shown = e
            .descendants()
            .flat_map(|n| n.attributes())
            .map(|a| a.value())
            .collect();
    }
    let mut shown = shown.join(" ");
    if shown.chars().count() > 200 {
        shown = shown.chars().take(199).chain(['…']).collect();
    }
    Value::Kept { shown }
}

/// An element's own text.
fn text_of(n: Node) -> String {
    (n.children().filter(|c| c.is_text()))
        .filter_map(|c| c.text())
        .collect()
}

/// Where the space before byte `at` of `text` starts.
fn space_before(text: &str, at: usize) -> usize {
    let skipped = text[..at]
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_whitespace())
        .count();
    at - skipped
}

/// The time a PDF date says.
fn time_of_pdf_date(d: &str) -> Option<DateTime<FixedOffset>> {
    crate::sig_verify::parse_pdf_date(d)
}

/// `t` as an XMP date: `2026-12-27T10:15:30-05:00`.
fn xmp_date(t: DateTime<FixedOffset>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// A PDF date as an XMP date, without a time zone when it has none: such a time is the
/// one where it was written, which isn't known, and XMP leaves it unknown the same way.
fn xmp_date_of(pdf: &str) -> Option<String> {
    let t = time_of_pdf_date(pdf)?;
    Some(match pdf_zoned(pdf) {
        true => xmp_date(t),
        false => t.format("%Y-%m-%dT%H:%M:%S").to_string(),
    })
}

/// An XMP date as a PDF date, without a time zone when it has none ([`xmp_date_of`]).
fn pdf_date_of(xmp: &str) -> Option<String> {
    let t = xmp_time(xmp)?;
    Some(match xmp_zoned(xmp) {
        true => pdf_date(t),
        false => t.format("D:%Y%m%d%H%M%S").to_string(),
    })
}

/// Whether a PDF date has a time zone.
fn pdf_zoned(pdf: &str) -> bool {
    let s = pdf.trim();
    let s = s.strip_prefix("D:").unwrap_or(s);
    let digits = s.bytes().take(14).take_while(u8::is_ascii_digit).count();
    matches!(s.as_bytes().get(digits), Some(b'Z' | b'+' | b'-'))
}

/// Whether an XMP date has a time zone, which only one with a time of day can have.
fn xmp_zoned(xmp: &str) -> bool {
    let time = xmp.trim().split_once('T').map(|(_, time)| time);
    time.is_some_and(|time| time.contains(['Z', '+', '-']))
}

/// The time an XMP date says: `YYYY`, `YYYY-MM`, `YYYY-MM-DD`, then a time of day
/// (`Thh:mm`, seconds and their fraction optional) and its time zone; without a zone, UTC,
/// to tell which copy is newer ([`pdf_date_of`] keeps a date without one so).
fn xmp_time(s: &str) -> Option<DateTime<FixedOffset>> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t);
    }
    let (date, time) = s.split_once('T').unwrap_or((s, ""));
    let mut d = date.split('-');
    let year = d.next().filter(|y| y.len() == 4)?.parse().ok()?;
    let mut part = |default: u32| d.next().map_or(Some(default), |p| p.parse().ok());
    let (month, day) = (part(1)?, part(1)?);
    let zone_at = time.find(['Z', '+', '-']).unwrap_or(time.len());
    let (clock, zone) = time.split_at(zone_at);
    let mut c = clock.split(':');
    let mut num = |default: u32| {
        c.next().map_or(Some(default), |p| {
            p.split('.').next().and_then(|p| p.parse().ok())
        })
    };
    let (h, mi, sec) = match clock.is_empty() {
        true => (0, 0, 0),
        false => (num(0)?, num(0)?, num(0)?),
    };
    let offset = match zone.as_bytes().first() {
        None | Some(b'Z') => 0,
        Some(&sign) => {
            let (zh, zm) = zone[1..].split_once(':').unwrap_or((&zone[1..], "0"));
            let secs = zh.parse::<i32>().ok()? * 3600 + zm.parse::<i32>().ok()? * 60;
            if sign == b'-' {
                -secs
            } else {
                secs
            }
        }
    };
    NaiveDate::from_ymd_opt(year, month, day)?
        .and_hms_opt(h, mi, sec)?
        .and_local_timezone(FixedOffset::east_opt(offset)?)
        .single()
}

/// The PDF/A part a packet claims, read as XMP; `Err` when it can't be read as XMP.
pub(crate) fn pdfa_part(bytes: &[u8]) -> std::result::Result<Option<u32>, ()> {
    let p = decode(bytes)
        .and_then(|(text, utf16)| Packet::parse(text, utf16))
        .map_err(drop)?;
    let part = (p.props.iter())
        .find(|x| x.ns == PDFAID && x.name == "part")
        .and_then(|x| shown_text(&x.value));
    Ok(part.and_then(|t| t.trim().parse().ok()))
}

/// Marks the document's XMP so that a save leaves it as it is stored, readable by tools that
/// look for the packet in the file's bytes; compressed XMP stays compressed.
pub(crate) fn keep_plain(doc: &mut lopdf::Document) {
    let id = (doc.catalog().ok())
        .and_then(|c| c.get(b"Metadata").ok())
        .and_then(|o| o.as_reference().ok());
    if let Some(Object::Stream(s)) = id.and_then(|id| doc.objects.get_mut(&id)) {
        if !s.dict.has(b"Filter") {
            s.allows_compression = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_characters_xml_names_cant_hold_go_and_come_back() {
        for name in [
            "my car",
            "1st",
            "Ünïcode",
            "a:b",
            "x\u{2182}y",
            "emoji 🙂",
            "-x",
            "ok_name",
        ] {
            let x = xml_name(name);
            assert!(valid_field_name(&x), "{name} → {x}");
            assert_eq!(from_xml_name(&x), name);
        }
        assert_eq!(xml_name("my car"), "my\u{2182}0020car");
        assert_eq!(xml_name("Project"), "Project");
    }

    #[test]
    fn xmp_dates_of_every_length_read() {
        let t = |s: &str| xmp_time(s).map(xmp_date);
        assert_eq!(t("2024").as_deref(), Some("2024-01-01T00:00:00Z"));
        assert_eq!(t("2024-03").as_deref(), Some("2024-03-01T00:00:00Z"));
        assert_eq!(t("2024-03-05").as_deref(), Some("2024-03-05T00:00:00Z"));
        assert_eq!(
            t("2024-03-05T10:20-05:00").as_deref(),
            Some("2024-03-05T10:20:00-05:00")
        );
        assert_eq!(
            t("2024-03-05T10:20:30.25+01:00").as_deref(),
            Some("2024-03-05T10:20:30+01:00")
        );
        assert_eq!(
            t("2024-03-05T10:20:30Z").as_deref(),
            Some("2024-03-05T10:20:30Z")
        );
        assert_eq!(t("soon"), None);
        assert_eq!(t("2024-13-01"), None);
    }

    #[test]
    fn xml_it_cant_hold_is_left_out() {
        assert_eq!(escape("a\u{1}b<c>&\"", false), "ab&lt;c&gt;&amp;\"");
        assert_eq!(escape("\"\t\n", true), "&quot;&#9;&#10;");
    }
}
