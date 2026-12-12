//! A hybrid form's XFA part (#236): the XML Adobe Reader builds the form from, beside the
//! ordinary fields LimarePDF fills. Adobe Reader takes a hybrid form's values from the XFA
//! part's data, so when values change LimarePDF writes each into the data where the XFA
//! template binds its field, and the form keeps working in Adobe Reader: its checks,
//! calculations, barcodes and buttons, scripts LimarePDF never runs. Only those values
//! change: every other byte of the XFA part stays as it was, and what was written is read back
//! through the bindings before it is kept. When a value can't be written there (its field is
//! bound to no data, or to data the file doesn't hold), the XFA part goes, as it always did,
//! and the reason is kept for the app and the command line to give
//! ([`Pdf::xfa_removed`]).
//!
//! What is read of the template is what Adobe's form designer writes for a hybrid ("static")
//! form: fields matched to the ordinary fields by name (`form1[0].Page1[0].Name[0]`), bound
//! to the data by name in their subforms' data groups, the same names in order, or globally,
//! or by a simple reference (`$.Group.Name`). A field made from a prototype in the template
//! (Designer's style sheets) binds as its own `<bind>` says, else as its prototype's. Fields
//! in subforms that repeat or may be left out, on master pages, or made from a prototype in
//! another file aren't followed: their values can't be written, so a change to one takes the
//! XFA part away.
//!
//! An XFA-only form's answers are read, never written ([`Pdf::xfa_answers`]): its data merged
//! into its template as Adobe Reader merges it, tables' rows too, and what Adobe Reader saved
//! of the form's state for fields bound to no data.
//!
//! A hybrid form's buttons have no action of their own: Adobe Reader runs their XFA click
//! scripts. One whose script is one call LimarePDF knows (open a web page, print, save as a
//! new file, reset the form, go to a page: [`Click`]) does what the call does, through
//! [`crate::ButtonAction`]; nothing is run, and any other script stays Adobe Reader's.

use crate::budget::{self, Work};
use crate::form_scripts::{FieldScripts, Format, Keystroke, NumberFormat};
use crate::forms::{Field, FieldKind, FieldValue};
use crate::Pdf;
use lopdf::{Object, ObjectId};
use roxmltree::{Document as Xml, Node as XNode, NodeId, ParsingOptions};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

/// The work reading a packet may take ([`Work::decode`]).
const XFA_STEPS: u64 = 1 << 28;
const READING: &str = "reading the form's XFA part";
/// The most XML nodes read of a packet.
const MAX_NODES: u32 = 4_000_000;
/// Containers nested deeper than this in a template aren't read.
const MAX_DEPTH: usize = 256;
/// The data's namespace (`xfa:`).
const DATA_NS: &str = "http://www.xfa.org/schema/xfa-data/1.0/";

/// The reason given when the XFA part can't be read, or its packets aren't where they belong.
fn unreadable() -> String {
    "LimarePDF can't read it".into()
}

/// What kind of container a template element is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tag {
    Subform,
    SubformSet,
    Area,
    ExclGroup,
    Field,
    PageSet,
    PageArea,
    /// Text or a picture drawn: no value, but counted among the fields of its name.
    Draw,
}

impl Tag {
    fn of(name: &str) -> Option<Tag> {
        Some(match name {
            "subform" => Tag::Subform,
            "subformSet" => Tag::SubformSet,
            "area" => Tag::Area,
            "exclGroup" => Tag::ExclGroup,
            "field" => Tag::Field,
            "pageSet" => Tag::PageSet,
            "pageArea" => Tag::PageArea,
            "draw" => Tag::Draw,
            _ => return None,
        })
    }

    /// What a name of the form's fields calls one of no name of its own (`#subform`).
    fn unnamed(self) -> &'static str {
        match self {
            Tag::Subform => "#subform",
            Tag::SubformSet => "#subformSet",
            Tag::Area => "#area",
            Tag::ExclGroup => "#exclGroup",
            Tag::Field => "#field",
            Tag::PageSet => "#pageSet",
            Tag::PageArea => "#pageArea",
            Tag::Draw => "#draw",
        }
    }
}

/// How a container binds to the data (`<bind match>`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Bind {
    /// By name, in its parent's data group (the default).
    Once,
    /// To no data: its value is kept only in Adobe Reader's own state.
    None,
    /// To data of its name in its data group or any around it, shared by every field of that
    /// name bound so.
    Global,
    /// To the data a reference names.
    Ref(String),
    /// Some other way, or one LimarePDF doesn't follow (a prototype's in another file).
    Unknown,
}

/// What a field shows and takes, as its `<ui>` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ui {
    Text,
    Number,
    Date,
    Check,
    Choice,
    /// A button, signature, barcode, picture, or none: nothing a fill writes.
    Other,
}

/// How many times a subform appears (`<occur>`): a table's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Occur {
    min: usize,
    /// `None`: as many as the data holds.
    max: Option<usize>,
    /// How many there are with no data for them.
    initial: usize,
}

/// A container of the template.
#[derive(Clone, Debug)]
pub(crate) struct Container {
    tag: Tag,
    name: Option<String>,
    bind: Bind,
    /// The containers in it, by their places in [`Template::nodes`].
    kids: Vec<usize>,
    /// A subform's own `<occur>`, when it repeats or may be left out: a hybrid form's values
    /// aren't written in it ([`Made::in_row`]).
    occur: Option<Occur>,
    /// A field's.
    pub(crate) ui: Ui,
    /// A password field's (`passwordEdit`).
    password: bool,
    /// A checkbox's values on and off; a list's values saved; a radio group's buttons'
    /// values on.
    items: Vec<String>,
    /// What a list shows for each of its `items`; a radio group's buttons' questions.
    labels: Vec<String>,
    /// A field's or radio group's question, as a screen reader reads it ([`question_of`]).
    question: Option<String>,
    /// A field's or radio group's value (`<value>`), as its data holds one: what it starts
    /// with in a template, what Adobe Reader saved in its `form` packet.
    value: Option<String>,
    /// Open to people filling the form in (its `access`) and shown (its `presence`).
    open: bool,
    /// How a field shows its value, how it takes it while typed, and how its data holds it
    /// (picture clauses, such as `date{YYYY-MM-DD}`).
    format: Option<String>,
    edit: Option<String>,
    data_picture: Option<String>,
    /// Worked out by a script that reads more than the page layout.
    pub(crate) calculated: bool,
    /// A button's: what a click does, when its click script is one call LimarePDF knows.
    click: Option<Click>,
}

/// What a click on a hybrid form's button does, when its XFA click script is one call
/// LimarePDF knows ([`click_call`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Click {
    /// Open an address, as the script gives it (`app.launchURL`, `xfa.host.gotoURL`).
    Uri(String),
    /// Print the whole document (`xfa.host.print` of every page, `app.execMenuItem("Print")`).
    Print,
    /// Save the document under another name (`app.execMenuItem("SaveAs")`).
    SaveAs,
    /// Put every field back to its default (`xfa.host.resetData()`).
    Reset,
    /// Go to a page, counted from 0 (`xfa.host.currentPage = 2`): a hybrid form's pages are
    /// those of its layout.
    Page(usize),
}

/// What kind of field an answer of a form made for Adobe Reader alone is ([`XfaAnswer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XfaKind {
    Text,
    Password,
    Number,
    Date,
    Check,
    Radio,
    List,
}

impl XfaKind {
    /// Its name, as `limarepdf-cli form list` gives it.
    pub fn name(self) -> &'static str {
        match self {
            XfaKind::Text => "text",
            XfaKind::Password => "password",
            XfaKind::Number => "number",
            XfaKind::Date => "date",
            XfaKind::Check => "checkbox",
            XfaKind::Radio => "radio",
            XfaKind::List => "list",
        }
    }
}

/// An answer of a form made for Adobe Reader alone (an XFA-only form, #236): one of its fields
/// as its data fills it in, read only ([`Pdf::xfa_answers`]).
#[derive(Clone, Debug, PartialEq)]
pub struct XfaAnswer {
    /// Its full name, as Adobe names a form's fields (`form1[0].Page1[0].Name[0]`), a table's
    /// row numbered among those of its name (`Row[2]`).
    pub name: String,
    /// The named parts of the form it is in, the outermost first, but the form's own; a table's
    /// row with its number, from 1 (`Child, row 2`).
    pub section: Vec<String>,
    /// What it asks, as a screen reader reads it: its spoken text, its tooltip or its caption,
    /// on one line; its name when it has none.
    pub question: String,
    pub kind: XfaKind,
    /// Its value as the form's data holds it: text (a number or a date as XFA writes them,
    /// `1234.5`, `2026-12-11`), a box ticked or not, a choice (none when nothing is chosen).
    pub value: FieldValue,
    /// Its value as the form shows it: a date or a number in its pattern, when LimarePDF reads
    /// that pattern; `Ticked` or `Not ticked`; a list's or a radio button's words for its
    /// choice.
    pub shown: String,
    /// Worked out by the form's scripts: as Adobe Reader last worked it out.
    pub calculated: bool,
    /// Bound to no data: its answer is what Adobe Reader saved of the form's state.
    pub unbound: bool,
}

/// An XFA-only form's answers ([`Pdf::xfa_answers`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XfaAnswers {
    pub answers: Vec<XfaAnswer>,
    /// Some were left out: past the first 10,000, or past what LimarePDF makes of a form.
    pub cut: bool,
}

/// An XFA template, as far as LimarePDF reads it: its fields, and how they bind to the data.
#[derive(Debug, Default)]
pub(crate) struct Template {
    nodes: Vec<Container>,
    roots: Vec<usize>,
    /// Each field's and radio group's place in `nodes`, by the full name of the ordinary
    /// field Adobe's form designer made for it.
    by_name: HashMap<String, usize>,
    /// The master pages (`pageArea`) the only ones of their names: each one's full name but
    /// its number. A master page used on several pages has a copy of its fields on each, the
    /// designer's names numbering the copies (`P[0]`, `P[1]`, …), all the template's one.
    copies: HashSet<String>,
}

fn options<'i>() -> ParsingOptions<'i> {
    ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_NODES,
        ..Default::default()
    }
}

/// `text`'s XML, read from its first `<`: a packet may start with a byte order mark or a line
/// break. With where it starts in `text`.
fn parse(text: &str) -> Result<(Xml<'_>, usize), String> {
    let at = text.find('<').ok_or_else(unreadable)?;
    let doc = Xml::parse_with_options(&text[at..], options()).map_err(|_| unreadable())?;
    Ok((doc, at))
}

/// The element named `local` (in `ns`, when given): the document's own, or one of its
/// children (in a whole XDP).
fn packet<'a, 'i>(doc: &'a Xml<'i>, local: &str, ns: Option<&str>) -> Option<XNode<'a, 'i>> {
    let is = |e: &XNode| {
        e.is_element()
            && e.tag_name().name() == local
            && ns.is_none_or(|ns| e.tag_name().namespace() == Some(ns))
    };
    let root = doc.root_element();
    if is(&root) {
        return Some(root);
    }
    root.children().find(is)
}

fn child<'a, 'i>(e: XNode<'a, 'i>, local: &str) -> Option<XNode<'a, 'i>> {
    e.children()
        .find(|c| c.is_element() && c.tag_name().name() == local)
}

/// An element's text, its text and CDATA pieces together.
fn text_of(e: XNode) -> String {
    e.children()
        .filter(XNode::is_text)
        .filter_map(|t| t.text())
        .collect()
}

/// A container's `<bind>`.
fn bind_of(e: XNode) -> Bind {
    let Some(b) = child(e, "bind") else {
        return Bind::Once;
    };
    match b.attribute("match").unwrap_or("once") {
        "once" => Bind::Once,
        "none" => Bind::None,
        "global" => Bind::Global,
        "dataRef" => b
            .attribute("ref")
            .map_or(Bind::Unknown, |r| Bind::Ref(r.to_string())),
        _ => Bind::Unknown,
    }
}

/// The most prototypes followed from one container: more than any real form chains, and a
/// prototype naming itself ends.
const MAX_PROTOS: usize = 16;

/// The prototypes a template's containers name (`use`, `usehref`), found in the template: a
/// container's properties are its own, else its prototype's (Designer's style sheets).
struct Prototypes<'a, 'i> {
    template: XNode<'a, 'i>,
    /// The template's elements by `id`, read when first wanted.
    ids: Option<HashMap<&'a str, XNode<'a, 'i>>>,
    /// Each reference from `$template` looked for, and what it found: a style sheet's few are
    /// named by many fields, each looked for once.
    soms: HashMap<String, Option<XNode<'a, 'i>>>,
}

impl<'a, 'i> Prototypes<'a, 'i> {
    fn new(template: XNode<'a, 'i>) -> Self {
        Prototypes {
            template,
            ids: None,
            soms: HashMap::new(),
        }
    }

    /// How a container `e` binds: as its own `<bind>` says, else its prototype's, followed
    /// while they are found in this template; [`Bind::Unknown`] when one isn't.
    fn bind(&mut self, e: XNode<'a, 'i>) -> Bind {
        let mut at = e;
        for _ in 0..MAX_PROTOS {
            if child(at, "bind").is_some() {
                return bind_of(at);
            }
            let next = match (at.attribute("usehref"), at.attribute("use")) {
                (Some(href), _) => self.href(href),
                (None, Some(used)) => self.used(used),
                (None, None) => return Bind::Once,
            };
            match next {
                Some(p) => at = p,
                None => return Bind::Unknown,
            }
        }
        Bind::Unknown
    }

    /// A `usehref`'s prototype: `#id` or `#som(…)` in this file (`.` or nothing before the
    /// `#`), not in another.
    fn href(&mut self, href: &str) -> Option<XNode<'a, 'i>> {
        let (file, at) = href.trim().split_once('#')?;
        if !matches!(file.trim(), "" | ".") {
            return None;
        }
        match at.strip_prefix("som(").and_then(|s| s.strip_suffix(')')) {
            Some(som) => self.som(som),
            None => self.id(at),
        }
    }

    /// A `use`'s prototype: `#id`, or a reference from `$template`.
    fn used(&mut self, used: &str) -> Option<XNode<'a, 'i>> {
        let used = used.trim();
        match used.strip_prefix('#') {
            Some(id) => self.id(id),
            None => self.som(used),
        }
    }

    fn id(&mut self, id: &str) -> Option<XNode<'a, 'i>> {
        let template = self.template;
        let ids = self.ids.get_or_insert_with(|| {
            let mut ids = HashMap::new();
            for d in template.descendants().filter(XNode::is_element) {
                if let Some(id) = d.attribute("id") {
                    ids.entry(id).or_insert(d);
                }
            }
            ids
        });
        ids.get(id.trim()).copied()
    }

    /// The element a reference from `$template` names: names (`Name`, `Name[1]`) or kinds
    /// (`#subform`), each looked for among the elements in the last, through prototypes
    /// (`<proto>`) and containers with no name, as Adobe looks for them.
    fn som(&mut self, som: &str) -> Option<XNode<'a, 'i>> {
        if let Some(&found) = self.soms.get(som) {
            return found;
        }
        let found = self.find(som);
        self.soms.insert(som.to_string(), found);
        found
    }

    fn find(&self, som: &str) -> Option<XNode<'a, 'i>> {
        let mut steps = som.split('.').map(str::trim);
        if steps.next()? != "$template" {
            return None;
        }
        let mut at = self.template;
        for step in steps {
            let (name, place): (&str, usize) = match step.split_once('[') {
                Some((n, rest)) => (n.trim(), rest.strip_suffix(']')?.trim().parse().ok()?),
                None => (step, 0),
            };
            let wanted = |e: XNode| match name.strip_prefix('#') {
                Some(kind) => e.tag_name().name() == kind,
                None => e.attribute("name") == Some(name),
            };
            at = som_kids(at).filter(|&e| wanted(e)).nth(place)?;
        }
        Some(at)
    }
}

/// The elements a reference's step looks among in `e`: its own, and those in its prototypes
/// and in its containers with no name, in the file's order.
fn som_kids<'a, 'i>(e: XNode<'a, 'i>) -> impl Iterator<Item = XNode<'a, 'i>> {
    let mut todo: Vec<(XNode<'a, 'i>, usize)> = e
        .children()
        .filter(XNode::is_element)
        .map(|c| (c, 0))
        .collect();
    todo.reverse();
    std::iter::from_fn(move || {
        let (e, depth) = todo.pop()?;
        let through = e.tag_name().name() == "proto"
            || (matches!(e.tag_name().name(), "subform" | "subformSet" | "area")
                && e.attribute("name").is_none_or(str::is_empty));
        if through && depth < MAX_DEPTH {
            let at = todo.len();
            let kids = e.children().filter(XNode::is_element);
            todo.extend(kids.map(|c| (c, depth + 1)));
            todo[at..].reverse();
        }
        Some(e)
    })
}

/// Whether a subform repeats or may be left out (`<occur>` other than once).
fn repeating(e: XNode) -> bool {
    child(e, "occur").is_some_and(|o| {
        ["min", "max", "initial"]
            .iter()
            .any(|k| o.attribute(*k).is_some_and(|v| v.trim() != "1"))
    })
}

/// The kind of a field's `<ui>`: `textEdit`, `button` and so on.
fn ui_kind<'a>(e: XNode<'a, '_>) -> Option<&'a str> {
    let ui = child(e, "ui")?;
    let widget = ui
        .children()
        .filter(XNode::is_element)
        .find(|c| !matches!(c.tag_name().name(), "picture" | "extras"));
    widget.map(|w| w.tag_name().name())
}

fn ui_of(e: XNode) -> Ui {
    match ui_kind(e) {
        Some("textEdit" | "passwordEdit") => Ui::Text,
        Some("numericEdit") => Ui::Number,
        Some("dateTimeEdit") => Ui::Date,
        Some("checkButton") => Ui::Check,
        Some("choiceList") => Ui::Choice,
        _ => Ui::Other,
    }
}

/// A field's items: for a list, those saved (`<items save="1">`, else the first); for a
/// checkbox or a radio button, its first (on, off, neutral).
fn items_of(e: XNode, ui: Ui) -> Vec<String> {
    let all: Vec<XNode> = e
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "items")
        .collect();
    let pick = match ui {
        Ui::Choice => all
            .iter()
            .find(|i| i.attribute("save") == Some("1"))
            .or(all.first()),
        _ => all.first(),
    };
    pick.map_or_else(Vec::new, |i| {
        i.children()
            .filter(XNode::is_element)
            .map(text_of)
            .collect()
    })
}

/// What a list shows for its items: the items it doesn't save (`<items>` without `save="1"`),
/// else those it does; for a checkbox or radio button, nothing.
fn labels_of(e: XNode, ui: Ui) -> Vec<String> {
    if ui != Ui::Choice {
        return Vec::new();
    }
    let all: Vec<XNode> = e
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "items")
        .collect();
    let pick = (all.iter().find(|i| i.attribute("save") != Some("1"))).or(all.first());
    pick.map_or_else(Vec::new, |i| {
        i.children()
            .filter(XNode::is_element)
            .map(text_of)
            .collect()
    })
}

/// A subform's `<occur>`, when it repeats or may be left out, read as Adobe reads it: at least
/// `min` (1 when not said or below nothing), at most `max` (`min` when not said, -1 any number),
/// `initial` with no data (`min` when not said).
fn occur_of(e: XNode) -> Option<Occur> {
    if !repeating(e) {
        return None;
    }
    let o = child(e, "occur")?;
    let number = |k: &str| o.attribute(k).map(|v| v.trim().parse::<i64>().ok());
    let min = match number("min") {
        Some(Some(n)) => usize::try_from(n).unwrap_or(1),
        _ => 1,
    };
    let max = match number("max") {
        Some(Some(-1)) => None,
        Some(Some(n)) => Some(usize::try_from(n).unwrap_or(0).max(min)),
        _ => Some(min),
    };
    let initial = match number("initial") {
        Some(Some(n)) => usize::try_from(n).unwrap_or(0),
        _ => min,
    };
    let initial = initial.max(min).min(max.unwrap_or(usize::MAX));
    Some(Occur { min, max, initial })
}

/// Rich text's words, as a field shows them: a line break between paragraphs and at each
/// `<br/>`; plain text as it is.
fn rich_text(e: XNode) -> String {
    let mut out = String::new();
    for d in e.descendants().skip(1) {
        if d.is_text() {
            out.push_str(d.text().unwrap_or_default());
        } else if d.is_element() {
            match d.tag_name().name() {
                "br" => out.push('\n'),
                "p" | "div" | "li" if !out.is_empty() && !out.ends_with('\n') => out.push('\n'),
                _ => {}
            }
        }
    }
    out
}

/// `s` on one line: its runs of spaces and line breaks one space, none at either end.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a field or radio group asks, as a screen reader reads it: its spoken text (`<assist>`'s
/// `<speak>`), its tooltip, its caption, the one its spoken text names (`priority`) first, each
/// on one line; `None` when it has none of them.
fn question_of(e: XNode) -> Option<String> {
    let assist = child(e, "assist");
    let speak = assist.and_then(|a| child(a, "speak"));
    let tip = assist.and_then(|a| child(a, "toolTip"));
    let caption = child(e, "caption").and_then(|c| child(c, "value"));
    let mut order = [("custom", speak), ("toolTip", tip), ("caption", caption)];
    match speak.and_then(|s| s.attribute("priority")) {
        // Its name first: it says nothing else.
        Some("name") => return None,
        Some(first) => order.sort_by_key(|(name, _)| *name != first),
        None => {}
    }
    order
        .into_iter()
        .filter_map(|(_, e)| e.map(|e| one_line(&rich_text(e))))
        .find(|q| !q.is_empty())
}

/// A field's caption, on one line, when it has one.
fn caption_of(e: XNode) -> Option<String> {
    let v = child(child(e, "caption")?, "value")?;
    Some(one_line(&rich_text(v))).filter(|c| !c.is_empty())
}

/// A field's value (`<value>`), as its data would hold it: its one element's text (`<text>`,
/// `<integer>`, `<date>`, rich text in `<exData>`).
fn value_of(e: XNode) -> Option<String> {
    let v = child(e, "value")?;
    let inner = v.children().find(XNode::is_element)?;
    Some(rich_text(inner))
}

/// Whether people filling the form in can reach a container: open (`access`) and shown
/// (`presence`).
fn open(e: XNode) -> bool {
    matches!(e.attribute("access"), None | Some("open"))
        && matches!(e.attribute("presence"), None | Some("visible"))
}

/// The picture clause in `e` (`<format>`, `<ui>`, `<bind>`), if any.
fn picture(e: Option<XNode>) -> Option<String> {
    let p = text_of(child(e?, "picture")?);
    let p = p.trim();
    (!p.is_empty()).then(|| p.to_string())
}

/// A picture clause's first choice (of `a|b`), inside its kind's braces: `YYYY` of `date{YYYY}`
/// or `date(fr_CA){YYYY}` for the kind `date`. One with no kind is its own.
fn clause<'p>(picture: &'p str, kind: &str) -> Option<&'p str> {
    let first = picture.split('|').next()?.trim();
    let Some(rest) = first.strip_prefix(kind) else {
        return (!first.contains(['{', '}'])).then_some(first);
    };
    let rest = match rest.strip_prefix('(') {
        Some(r) => &r[r.find(')')? + 1..],
        None => rest,
    };
    rest.strip_prefix('{')?.strip_suffix('}')
}

/// An XFA date picture (`date{D MMMM YYYY}`) as a field's date format (`d mmmm yyyy`); `None`
/// for one with what those don't write (a day of the year, an era, a week).
fn date_format(picture: &str) -> Option<String> {
    let p = clause(picture, "date")?;
    let mut out = String::new();
    let literal = |out: &mut String, c: char| {
        if c.is_ascii_alphabetic() || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    };
    let mut chars = p.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            // Quoted text as it is, '' a quote.
            if chars.next_if_eq(&'\'').is_some() {
                literal(&mut out, '\'');
                continue;
            }
            loop {
                match chars.next()? {
                    '\'' if chars.next_if_eq(&'\'').is_some() => literal(&mut out, '\''),
                    '\'' => break,
                    q => literal(&mut out, q),
                }
            }
        } else if c.is_ascii_alphabetic() {
            let mut n = 1;
            while chars.next_if_eq(&c).is_some() {
                n += 1;
            }
            out.push_str(match (c, n) {
                ('Y', 4) => "yyyy",
                ('Y', 2) => "yy",
                ('M', 1) => "m",
                ('M', 2) => "mm",
                ('M', 3) => "mmm",
                ('M', 4) => "mmmm",
                ('D', 1) => "d",
                ('D', 2) => "dd",
                ('E', 3) => "ddd",
                ('E', 4) => "dddd",
                _ => return None,
            });
        } else {
            literal(&mut out, c);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// An XFA number picture (`num{$z,zzz,zz9.99}`) as a field's number format: its decimals, its
/// thousands, a dollar sign before it; `None` for one with what those don't show (a percent,
/// a sign after it, text).
fn number_format(picture: &str) -> Option<NumberFormat> {
    let p = clause(picture, "num")?;
    let digit = |c: char| matches!(c, 'z' | 'Z' | '9');
    let (whole, part) = p.split_once('.').unwrap_or((p, ""));
    let first = whole.find(digit)?;
    let ok = part.chars().all(digit)
        && whole[..first].chars().all(|c| matches!(c, 's' | '$' | ' '))
        && whole[first..].chars().all(|c| digit(c) || c == ',')
        && whole.matches('$').count() <= 1;
    ok.then(|| NumberFormat {
        decimals: part.len() as u32,
        sep: if whole.contains(',') { 0 } else { 1 },
        neg: 0,
        currency: if whole.contains('$') {
            "$".into()
        } else {
            String::new()
        },
        before: true,
    })
}

/// Whether a container has a calculate script that reads more than the page layout (a page
/// number is worked out by Adobe Reader alone, and stays right).
fn calculated(e: XNode) -> bool {
    let Some(script) = child(e, "calculate").and_then(|c| child(c, "script")) else {
        return false;
    };
    let s = text_of(script);
    !s.trim().is_empty() && !layout_only(&s)
}

/// Whether a script only gives its field a page number or count, from the layout.
fn layout_only(s: &str) -> bool {
    if !s.contains("xfa.layout.") {
        return false;
    }
    let mut t = s.to_string();
    for call in [
        "xfa.layout.pageCount()",
        "xfa.layout.absPageCount()",
        "xfa.layout.page(this)",
        "xfa.layout.absPage(this)",
        "xfa.layout.page($)",
        "xfa.layout.absPage($)",
        "this.rawValue",
        "$.rawValue",
    ] {
        t = t.replace(call, " ");
    }
    t.chars()
        .all(|c| c.is_ascii_digit() || " \t\r\n+-*/().=;$".contains(c))
}

/// The steps of a field's full name, split at each dot but an escaped one (`2\.5[0]`).
fn steps(name: &str) -> impl Iterator<Item = &str> {
    let mut escaped = false;
    name.split(move |c| {
        let split = c == '.' && !escaped;
        escaped = c == '\\' && !escaped;
        split
    })
}

/// What a click on the button field `e` does, when it is one LimarePDF knows: its one event
/// of a click (`click`; none on the mouse going down or up), its own (`ref` `$`), runs one call
/// it knows ([`click_call`]) as JavaScript on the person's computer. A button people can't
/// press (read-only, protected) does nothing.
fn click_of(e: XNode) -> Option<Click> {
    let locked = ["readOnly", "protected", "nonInteractive"];
    if e.attribute("access").is_some_and(|a| locked.contains(&a)) {
        return None;
    }
    let clicking = ["click", "mouseDown", "mouseUp"];
    let mut clicks = e.children().filter(|c| {
        c.is_element()
            && c.tag_name().name() == "event"
            && c.attribute("activity")
                .is_some_and(|a| clicking.contains(&a))
    });
    let event = clicks.next()?;
    let own = matches!(event.attribute("ref"), None | Some("$"));
    if clicks.next().is_some() || event.attribute("activity") != Some("click") || !own {
        return None;
    }
    let mut does = (event.children()).filter(|c| c.is_element() && c.tag_name().name() != "extras");
    let script = does.next().filter(|s| s.tag_name().name() == "script")?;
    let js = script.attribute("contentType") == Some("application/x-javascript");
    let here = matches!(script.attribute("runAt"), None | Some("client" | "both"));
    if does.next().is_some() || !js || !here {
        return None;
    }
    click_call(&text_of(script))
}

/// A piece of a script, as [`click_call`] reads it.
#[derive(Debug, PartialEq)]
enum Piece {
    /// A name or a number, its dots and all: `xfa.host.print`, `0`, `.toString`.
    Word(String),
    /// A string, its escapes read.
    Text(String),
    /// Any other character.
    Mark(char),
}

/// The most pieces read of a script: a call LimarePDF knows has fewer.
const MAX_PIECES: usize = 64;

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.')
}

/// `script`'s pieces, its comments and spaces left out; `None` for a script of more than
/// [`MAX_PIECES`], a comment left open, or a string LimarePDF doesn't read ([`string`]).
fn pieces(script: &str) -> Option<Vec<Piece>> {
    let mut out = Vec::new();
    let mut s = script.chars().peekable();
    while let Some(c) = s.next() {
        match c {
            c if c.is_whitespace() => {}
            '/' if s.next_if_eq(&'/').is_some() => {
                while s.next_if(|&c| c != '\n' && c != '\r').is_some() {}
            }
            '/' if s.next_if_eq(&'*').is_some() => {
                let mut last = ' ';
                loop {
                    let c = s.next()?;
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            '"' | '\'' => out.push(Piece::Text(string(&mut s, c)?)),
            c if word_char(c) => {
                let mut w = String::from(c);
                while let Some(c) = s.next_if(|&c| word_char(c)) {
                    w.push(c);
                }
                out.push(Piece::Word(w));
            }
            c => out.push(Piece::Mark(c)),
        }
        if out.len() > MAX_PIECES {
            return None;
        }
    }
    Some(out)
}

/// The rest of a string opened with `quote`, its escapes read: a quote, a backslash, a slash
/// and a `\u` code; `None` for any other escape, or a string not closed on its line.
fn string(s: &mut std::iter::Peekable<std::str::Chars>, quote: char) -> Option<String> {
    let mut out = String::new();
    loop {
        match s.next()? {
            c if c == quote => return Some(out),
            '\n' | '\r' => return None,
            '\\' => match s.next()? {
                c @ ('"' | '\'' | '\\' | '/') => out.push(c),
                'u' => {
                    let hex: String = (0..4).map(|_| s.next()).collect::<Option<_>>()?;
                    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                        return None;
                    }
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
}

/// What a button's click script does, when it is one call LimarePDF knows, alone but for
/// comments and a closing `;`, as Adobe's form designer and the survey's forms write them:
/// opening a string's address (`app.launchURL("…", true)`, `xfa.host.gotoURL("…")`), printing
/// every page (`xfa.host.print(1, "0", (xfa.host.numPages -1).toString(), 0, 0, 0, 0, 0)`,
/// `app.execMenuItem("Print")`), saving as a new file (`app.execMenuItem("SaveAs")`), resetting
/// every field (`xfa.host.resetData()`) or going to a page (`xfa.host.currentPage = 2`).
/// Anything else (another call, more than one, a condition, an address put together) is for
/// Adobe Reader.
fn click_call(script: &str) -> Option<Click> {
    use Piece::{Mark, Text, Word};
    let mut p = pieces(script)?;
    if p.last() == Some(&Mark(';')) {
        p.pop();
    }
    match p.as_slice() {
        [Word(f), Mark('('), Text(u), rest @ ..]
            if matches!(f.as_str(), "app.launchURL" | "xfa.host.gotoURL") =>
        {
            match rest {
                [Mark(')')] => Some(Click::Uri(u.clone())),
                [Mark(','), b, Mark(')')] if flag(std::slice::from_ref(b)) => {
                    Some(Click::Uri(u.clone()))
                }
                _ => None,
            }
        }
        [Word(f), Mark('('), Text(item), Mark(')')] if f == "app.execMenuItem" => {
            match item.as_str() {
                "SaveAs" => Some(Click::SaveAs),
                "Print" => Some(Click::Print),
                _ => None,
            }
        }
        [Word(f), Mark('('), Mark(')')] if f == "xfa.host.resetData" => Some(Click::Reset),
        [Word(f), Mark('='), Word(n) | Text(n)] if f == "xfa.host.currentPage" => {
            n.parse().ok().map(Click::Page)
        }
        [Word(f), Mark('('), args @ .., Mark(')')] if f == "xfa.host.print" => {
            every_page(args).then_some(Click::Print)
        }
        _ => None,
    }
}

/// Whether a script's argument is a plain flag: `0`, `1`, `true` or `false`.
fn flag(arg: &[Piece]) -> bool {
    matches!(arg, [Piece::Word(w)] if matches!(w.as_str(), "0" | "1" | "true" | "false"))
}

/// Whether `xfa.host.print`'s arguments print every page: the first to the last
/// (`xfa.host.numPages - 1`), the others plain flags (a dialog or not, shrunk or not, …).
fn every_page(args: &[Piece]) -> bool {
    use Piece::{Mark, Text, Word};
    let args: Vec<&[Piece]> = args.split(|p| *p == Mark(',')).collect();
    let [ui, first, last, rest @ ..] = args.as_slice() else {
        return false;
    };
    let first = matches!(first, [Word(n) | Text(n)] if n == "0");
    let count = || Word("xfa.host.numPages".into());
    let one = || Word("1".into());
    let last_page = [count(), Mark('-'), one()];
    let as_text = [
        Mark('('),
        count(),
        Mark('-'),
        one(),
        Mark(')'),
        Word(".toString".into()),
        Mark('('),
        Mark(')'),
    ];
    let last = *last == last_page || *last == as_text;
    flag(ui) && first && last && rest.len() == 5 && rest.iter().all(|a| flag(a))
}

/// Containers in a tree, named as Adobe names them ([`full_names`]): a template's, or those
/// of a form made of it and its data, a table's rows each its own ([`Made`]).
trait Tree {
    fn tag(&self, i: usize) -> Tag;
    fn name(&self, i: usize) -> Option<&str>;
    fn kids(&self, i: usize) -> &[usize];
}

impl Tree for Template {
    fn tag(&self, i: usize) -> Tag {
        self.nodes[i].tag
    }
    fn name(&self, i: usize) -> Option<&str> {
        self.nodes[i].name.as_deref()
    }
    fn kids(&self, i: usize) -> &[usize] {
        &self.nodes[i].kids
    }
}

/// Whether a SOM expression looks through a container to what it holds, as through an
/// unnamed subform or any area: what it holds is counted with its own neighbours.
fn transparent(tag: Tag, name: Option<&str>) -> bool {
    tag == Tag::Area || name.is_none() && matches!(tag, Tag::Subform | Tag::SubformSet)
}

/// Each field's and radio group's full name in `tree` from `roots`, given to `field`, as
/// Adobe's form designer gives its ordinary field: each step a container's name and its place
/// among those called the same, drawings too (`Name[1]`), or, with no name, its kind's and its
/// place among those of its kind, named or not (`#subform[5]`), counted in order in the
/// container a SOM expression stops at, through the transparent ones; a dot in a name escaped
/// (`2\.5`). And each master page the only one of its name in its page set, its full name but
/// its number, given to `area`.
fn full_names(
    tree: &impl Tree,
    roots: &[usize],
    mut field: impl FnMut(usize, &str),
    mut area: impl FnMut(&str),
) {
    let mut scopes: Vec<(String, Vec<usize>)> = vec![(String::new(), roots.to_vec())];
    while let Some((path, kids)) = scopes.pop() {
        let mut named: HashMap<&str, usize> = HashMap::new();
        let mut kinds: HashMap<Tag, usize> = HashMap::new();
        // The named master pages here: each one's full name but its number, and its name.
        let mut areas: Vec<(String, &str)> = Vec::new();
        // In order, depth first: each container with its parent's full name.
        let mut todo: Vec<(usize, String)> =
            (kids.iter().rev()).map(|&k| (k, path.clone())).collect();
        while let Some((k, at)) = todo.pop() {
            let (tag, name) = (tree.tag(k), tree.name(k));
            let of_kind = kinds.entry(tag).or_insert(0);
            let step = match name {
                Some(name) => {
                    let count = named.entry(name).or_insert(0);
                    let step = format!("{}[{count}]", name.replace('.', "\\."));
                    *count += 1;
                    step
                }
                None => format!("{}[{of_kind}]", tag.unnamed()),
            };
            *of_kind += 1;
            let full = if at.is_empty() {
                step
            } else {
                format!("{at}.{step}")
            };
            match tag {
                Tag::Field | Tag::ExclGroup => field(k, &full),
                Tag::Draw => {}
                _ if transparent(tag, name) => {
                    todo.extend(tree.kids(k).iter().rev().map(|&c| (c, full.clone())));
                }
                _ => {
                    if let (Tag::PageArea, Some(name), Some(at)) = (tag, name, full.rfind('[')) {
                        areas.push((full[..at].to_string(), name));
                    }
                    scopes.push((full, tree.kids(k).to_vec()));
                }
            }
        }
        for (a, name) in areas {
            if named.get(name) == Some(&1) {
                area(&a);
            }
        }
    }
}

impl Template {
    /// The template in the packet `text` (a template packet, or a whole XDP).
    pub(crate) fn read(text: &str) -> Result<Template, String> {
        Template::read_packet(text, "template")
    }

    /// The containers of the packet `local` in `text` (that packet, or a whole XDP), read as
    /// a template is: a `template`, or the `form` Adobe Reader saves its state in, which holds
    /// the same containers, each with its value.
    fn read_packet(text: &str, local: &str) -> Result<Template, String> {
        let (doc, _) = parse(text)?;
        let t = packet(&doc, local, None).ok_or_else(unreadable)?;
        let mut out = Template::default();
        let mut protos = Prototypes::new(t);
        for c in t.children() {
            if c.is_element() && c.tag_name().name() == "subform" {
                let i = out.container(c, 0, &mut protos)?;
                out.roots.push(i);
            }
        }
        out.name_fields();
        Ok(out)
    }

    fn container<'a, 'i>(
        &mut self,
        e: XNode<'a, 'i>,
        depth: usize,
        protos: &mut Prototypes<'a, 'i>,
    ) -> Result<usize, String> {
        if depth > MAX_DEPTH {
            return Err(unreadable());
        }
        let tag = Tag::of(e.tag_name().name()).ok_or_else(unreadable)?;
        let proto = e.has_attribute("use") || e.has_attribute("usehref");
        let ui = if tag == Tag::Field {
            ui_of(e)
        } else {
            Ui::Other
        };
        let items = match tag {
            Tag::Field => items_of(e, ui),
            // A radio group's value is its button's on value.
            Tag::ExclGroup => e
                .children()
                .filter(|c| c.is_element() && c.tag_name().name() == "field")
                .map(|f| {
                    items_of(f, Ui::Check)
                        .into_iter()
                        .next()
                        .unwrap_or_default()
                })
                .collect(),
            _ => Vec::new(),
        };
        let field = matches!(tag, Tag::Field | Tag::ExclGroup);
        let pictured = |name: &str| match tag {
            Tag::Field => picture(child(e, name)),
            _ => None,
        };
        let buttons = || {
            e.children()
                .filter(|c| c.is_element() && c.tag_name().name() == "field")
        };
        // Radio buttons that all ask one question ask the group's (a form converted to XFA
        // gives each the group's tooltip): it isn't their choices' words.
        let asked: Vec<Option<String>> = match tag {
            Tag::ExclGroup => buttons().map(question_of).collect(),
            _ => Vec::new(),
        };
        let shared = (asked.first().cloned().flatten())
            .filter(|q| asked.iter().all(|a| a.as_deref() == Some(q.as_str())));
        let (labels, value) = match tag {
            Tag::Field => (labels_of(e, ui), value_of(e)),
            // A radio group's value: the on value of the button that starts on.
            Tag::ExclGroup => (
                buttons()
                    .zip(&asked)
                    .map(|(b, a)| {
                        let own = a.clone().filter(|_| shared.is_none());
                        caption_of(b).or(own).unwrap_or_default()
                    })
                    .collect(),
                buttons().find_map(|b| {
                    let on = items_of(b, Ui::Check).into_iter().next()?;
                    (value_of(b).as_deref() == Some(on.as_str())).then_some(on)
                }),
            ),
            _ => (Vec::new(), None),
        };
        let at = self.nodes.len();
        self.nodes.push(Container {
            tag,
            name: e
                .attribute("name")
                .filter(|n| !n.is_empty())
                .map(str::to_string),
            bind: protos.bind(e),
            kids: Vec::new(),
            occur: (tag == Tag::Subform).then(|| occur_of(e)).flatten(),
            ui,
            password: tag == Tag::Field && ui_kind(e) == Some("passwordEdit"),
            items,
            labels,
            question: field.then(|| question_of(e).or(shared)).flatten(),
            value,
            open: open(e),
            format: pictured("format"),
            edit: pictured("ui"),
            data_picture: pictured("bind"),
            calculated: field && calculated(e),
            // A prototype's events may be the button's too: not followed.
            click: (tag == Tag::Field && !proto && ui_kind(e) == Some("button"))
                .then(|| click_of(e))
                .flatten(),
        });
        // A radio group's buttons are the group's own, not fields of their own; a drawing
        // holds none.
        if !field && tag != Tag::Draw {
            for c in e.children() {
                if c.is_element() && Tag::of(c.tag_name().name()).is_some() {
                    let k = self.container(c, depth + 1, protos)?;
                    self.nodes[at].kids.push(k);
                }
            }
        }
        Ok(at)
    }

    /// Each field's full name, and the master pages whose copies the designer numbers
    /// ([`Template::copies`]).
    fn name_fields(&mut self) {
        let mut fields = Vec::new();
        let mut copies = Vec::new();
        full_names(
            &*self,
            &self.roots,
            |k, full| fields.push((full.to_string(), k)),
            |area| copies.push(area.to_string()),
        );
        for (full, k) in fields {
            self.by_name.entry(full).or_insert(k);
        }
        self.copies.extend(copies);
    }

    /// The field or radio group whose ordinary field is named `name` (in full): by its name,
    /// or, on a copy of a master page, by its name on the first ([`Template::copies`]).
    fn node(&self, name: &str) -> Option<usize> {
        if let Some(&i) = self.by_name.get(name) {
            return Some(i);
        }
        if self.copies.is_empty() {
            return None;
        }
        let mut first = String::with_capacity(name.len());
        let mut copy = false;
        for step in steps(name) {
            let at = step.rfind('[')?;
            if !first.is_empty() {
                first.push('.');
            }
            first.push_str(&step[..at]);
            if self.copies.contains(&first) {
                copy |= &step[at..] != "[0]";
                first.push_str("[0]");
            } else {
                first.push_str(&step[at..]);
            }
        }
        if !copy {
            return None;
        }
        self.by_name.get(&first).copied()
    }

    /// Where each field outside a table's rows binds in the data `data` (the `xfa:data`
    /// element), by its place in `nodes` ([`Template::merge`]).
    fn bindings<'a, 'i>(&self, data: XNode<'a, 'i>) -> HashMap<usize, XNode<'a, 'i>> {
        let form = self.merge(Some(data));
        (form.made.iter())
            .filter(|m| !m.in_row && matches!(self.nodes[m.node].tag, Tag::Field | Tag::ExclGroup))
            .filter_map(|m| Some((m.node, m.data?)))
            .collect()
    }

    /// The form Adobe Reader makes of the template and the data `data` (the `xfa:data`
    /// element; none when the file holds none), as it merges data into a form its designer
    /// made: a named subform takes the next data group of its name in its parent's, or a new
    /// empty one when there is none ([`Scope::New`]), a field the next value of its name; a
    /// subform with no name, or bound to no data, takes its parent's; a global field takes a
    /// value of its name in its data group or the nearest around it, which other global fields
    /// of the name share; a reference is followed when it is a simple one. A subform that
    /// repeats (a table's row) is made once for each data group of its name, at least its
    /// `min` times and at most its `max`, or its `initial` times when there is no data at all.
    /// Master pages take no data. Past [`MAX_MADE`] containers, nothing more is made.
    fn merge<'a, 'i>(&self, data: Option<XNode<'a, 'i>>) -> Form<'a, 'i> {
        let mut m = Merge {
            data,
            used: HashSet::new(),
            groups: HashMap::new(),
            made: Vec::new(),
            cut: false,
        };
        let scope = data.map_or(Scope::Nothing, Scope::In);
        let roots = (self.roots.iter())
            .flat_map(|&r| m.make(self, r, scope, false))
            .collect();
        Form {
            made: m.made,
            roots,
            cut: m.cut,
        }
    }
}

/// The most containers made of a template and its data ([`Template::merge`]): more than any
/// real form has, its tables' rows too.
const MAX_MADE: usize = 1 << 19;

/// A container of a form made of a template and its data ([`Template::merge`]): a table's
/// row once for each.
#[derive(Clone, Debug)]
struct Made<'a, 'i> {
    /// Its container in the template, by its place in [`Template::nodes`].
    node: usize,
    /// Its containers, by their places in [`Form::made`].
    kids: Vec<usize>,
    /// A field's value in the data, when it is bound to one.
    data: Option<XNode<'a, 'i>>,
    /// A table's row: its number, from 0.
    row: Option<usize>,
    /// In a table's row.
    in_row: bool,
}

/// A form made of a template and its data ([`Template::merge`]).
struct Form<'a, 'i> {
    made: Vec<Made<'a, 'i>>,
    /// The top containers' places in `made`.
    roots: Vec<usize>,
    /// Some were left out, past [`MAX_MADE`].
    cut: bool,
}

/// A merge of the data into the template's fields ([`Template::merge`]).
struct Merge<'a, 'i> {
    data: Option<XNode<'a, 'i>>,
    /// The data nodes taken.
    used: HashSet<NodeId>,
    /// Each data group looked in, its nodes by name: read once, so that finding the next of a
    /// name doesn't look through those before it again.
    groups: HashMap<NodeId, HashMap<&'i str, Named<'a, 'i>>>,
    made: Vec<Made<'a, 'i>>,
    cut: bool,
}

/// Where a container of a form being made takes its data ([`Merge::make`]).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Scope<'a, 'i> {
    /// No data at all: the form as it starts.
    Nothing,
    /// A data group.
    In(XNode<'a, 'i>),
    /// A data group with nothing in it, which Adobe makes in this one for a subform that finds
    /// no data of its own there: its fields take nothing by name, but a reference from the
    /// record or the data, or a global name, still finds the data around it.
    New(XNode<'a, 'i>),
}

impl<'a, 'i> Scope<'a, 'i> {
    /// The scope of a subform in this one that finds no data of its own.
    fn emptied(self) -> Self {
        match self {
            Scope::In(s) | Scope::New(s) => Scope::New(s),
            Scope::Nothing => Scope::Nothing,
        }
    }

    /// The data group, when it holds data.
    fn group(self) -> Option<XNode<'a, 'i>> {
        match self {
            Scope::In(s) => Some(s),
            Scope::New(_) | Scope::Nothing => None,
        }
    }

    /// The nearest data group that holds data: this one, or the one a new one is made in.
    fn around(self) -> Option<XNode<'a, 'i>> {
        match self {
            Scope::In(s) | Scope::New(s) => Some(s),
            Scope::Nothing => None,
        }
    }
}

/// A data group's nodes of one name, in order, and how far taking groups and values has come
/// through them.
struct Named<'a, 'i> {
    all: Vec<XNode<'a, 'i>>,
    groups: usize,
    values: usize,
    /// The first that is a value, for a global field.
    value: Option<XNode<'a, 'i>>,
}

/// XHTML's namespace: a data value holding rich text holds its `<body>`.
const XHTML_NS: &str = "http://www.w3.org/1999/xhtml";

/// Whether a data node is a group (holds others, or says it is one), not a value: rich text
/// (XHTML) in a value doesn't make it one.
fn is_group(d: XNode) -> bool {
    d.attribute((DATA_NS, "dataNode")) == Some("dataGroup")
        || d.children()
            .any(|c| c.is_element() && c.tag_name().namespace() != Some(XHTML_NS))
}

/// A data value's text: its rich text's, when it holds some, read as a field shows it
/// ([`rich_text`]).
fn value_text(d: XNode) -> String {
    if d.children().any(|c| c.is_element()) {
        return rich_text(d);
    }
    text_of(d)
}

/// The data nodes in `scope`: its elements, but the XFA data's own (`xfa:…`).
fn data_kids<'a, 'i>(scope: XNode<'a, 'i>) -> impl Iterator<Item = XNode<'a, 'i>> {
    scope
        .children()
        .filter(|c| c.is_element() && c.tag_name().namespace() != Some(DATA_NS))
}

/// `scope`'s data nodes named `name`, its nodes read by name the first time it is looked in
/// ([`Merge::groups`]).
fn named<'m, 'a, 'i>(
    groups: &'m mut HashMap<NodeId, HashMap<&'i str, Named<'a, 'i>>>,
    scope: XNode<'a, 'i>,
    name: &str,
) -> Option<&'m mut Named<'a, 'i>> {
    let by_name = groups.entry(scope.id()).or_insert_with(|| {
        let mut m: HashMap<&'i str, Named<'a, 'i>> = HashMap::new();
        for c in data_kids(scope) {
            let n = m.entry(c.tag_name().name()).or_insert_with(|| Named {
                all: Vec::new(),
                groups: 0,
                values: 0,
                value: None,
            });
            if n.value.is_none() && !is_group(c) {
                n.value = Some(c);
            }
            n.all.push(c);
        }
        m
    });
    by_name.get_mut(name)
}

impl<'a, 'i> Merge<'a, 'i> {
    /// Make the template's container `i`, in the data group `scope`, and those in it, in the
    /// template's order (the same names take the data in turn): its places in `made`, one for
    /// each row of a table's, none past [`MAX_MADE`]. `in_row`: in a table's row.
    fn make(&mut self, t: &Template, i: usize, scope: Scope<'a, 'i>, in_row: bool) -> Vec<usize> {
        let n = &t.nodes[i];
        if let (Tag::Subform, Some(occur)) = (n.tag, n.occur) {
            return self.rows(t, i, occur, scope);
        }
        let (inner, data) = match n.tag {
            Tag::Subform => (self.group(n, scope), None),
            Tag::SubformSet | Tag::Area => (scope, None),
            Tag::PageSet | Tag::PageArea | Tag::Draw => (Scope::Nothing, None),
            Tag::Field | Tag::ExclGroup => (Scope::Nothing, self.value(n, scope)),
        };
        self.one(t, i, inner, data, None, in_row)
            .into_iter()
            .collect()
    }

    /// Make the container `i` once, its data `data`, those in it in the data group `inner`.
    fn one(
        &mut self,
        t: &Template,
        i: usize,
        inner: Scope<'a, 'i>,
        data: Option<XNode<'a, 'i>>,
        row: Option<usize>,
        in_row: bool,
    ) -> Option<usize> {
        if self.made.len() >= MAX_MADE {
            self.cut = true;
            return None;
        }
        let at = self.made.len();
        self.made.push(Made {
            node: i,
            kids: Vec::new(),
            data,
            row,
            in_row,
        });
        let mut kids = Vec::new();
        for &k in &t.nodes[i].kids {
            kids.extend(self.make(t, k, inner, in_row));
        }
        self.made[at].kids = kids;
        Some(at)
    }

    /// A subform that repeats or may be left out, made once for each data group of its name
    /// in `scope` when it takes data so, at least `min` times, at most `max`; `initial` times
    /// when there is no data at all, or it takes none of its own. A table's rows are numbered;
    /// a subform that may only be left out isn't.
    fn rows(&mut self, t: &Template, i: usize, occur: Occur, scope: Scope<'a, 'i>) -> Vec<usize> {
        let n = &t.nodes[i];
        let own = matches!((&n.bind, &n.name), (Bind::Once, Some(_)));
        let mut found = Vec::new();
        if let (Bind::Once, Some(name), Some(s)) = (&n.bind, &n.name, scope.group()) {
            while occur.max.is_none_or(|m| found.len() < m) {
                match self.take(s, name, true) {
                    Some(g) => found.push(g),
                    None => break,
                }
            }
        }
        let count = match scope {
            Scope::In(_) | Scope::New(_) if own => found.len().max(occur.min),
            _ => occur.initial,
        };
        let count = count.min(occur.max.unwrap_or(usize::MAX));
        let table = occur.max != Some(1);
        let mut out = Vec::new();
        for r in 0..count {
            let inner = match (&n.bind, &n.name) {
                (Bind::Once, Some(_)) => found.get(r).map_or(scope.emptied(), |&g| Scope::In(g)),
                (Bind::None, _) | (Bind::Once, None) => scope,
                _ => scope.emptied(),
            };
            match self.one(t, i, inner, None, table.then_some(r), true) {
                Some(at) => out.push(at),
                None => break,
            }
        }
        out
    }

    /// The data group a subform `n` takes in `scope`: its own, by its name or a reference, or a
    /// new one when it finds none; `scope` when it has no name or takes none.
    fn group(&mut self, n: &Container, scope: Scope<'a, 'i>) -> Scope<'a, 'i> {
        let found = match (&n.bind, &n.name) {
            (Bind::None, _) | (Bind::Once, None) => return scope,
            (Bind::Once, Some(name)) => scope.group().and_then(|s| self.take(s, name, true)),
            (Bind::Ref(r), _) => self.follow(r, scope),
            _ => None,
        };
        found.map_or(scope.emptied(), Scope::In)
    }

    /// The data value a field or radio group `n` takes in `scope`.
    fn value(&mut self, n: &Container, scope: Scope<'a, 'i>) -> Option<XNode<'a, 'i>> {
        match (&n.bind, &n.name) {
            (Bind::Once, Some(name)) => self.take(scope.group()?, name, false),
            (Bind::Global, Some(name)) => self.global(scope.around()?, name),
            (Bind::Ref(r), _) => self.follow(r, scope),
            _ => None,
        }
    }

    /// The next data node named `name` in `scope` not taken yet, a group or a value.
    fn take(&mut self, scope: XNode<'a, 'i>, name: &str, group: bool) -> Option<XNode<'a, 'i>> {
        let Named {
            all,
            groups,
            values,
            ..
        } = named(&mut self.groups, scope, name)?;
        let next = if group { groups } else { values };
        while let Some(&c) = all.get(*next) {
            *next += 1;
            if is_group(c) == group && self.used.insert(c.id()) {
                return Some(c);
            }
        }
        None
    }

    /// A value named `name` in `scope`, or in the nearest data group around it that holds one
    /// (looking out at most [`MAX_DEPTH`] groups), taken or not.
    fn global(&mut self, scope: XNode<'a, 'i>, name: &str) -> Option<XNode<'a, 'i>> {
        let mut at = Some(scope);
        for _ in 0..=MAX_DEPTH {
            let s = at?;
            if let Some(found) = named(&mut self.groups, s, name).and_then(|n| n.value) {
                self.used.insert(found.id());
                return Some(found);
            }
            if Some(s) == self.data {
                return None;
            }
            at = s.parent_element();
        }
        None
    }

    /// The data a reference names from `scope`: `$` (the scope; nothing in a new one), `$record`
    /// (the record) or `$data` (the data), then names, each with a place among those called
    /// the same (`Name[1]`).
    fn follow(&mut self, r: &str, scope: Scope<'a, 'i>) -> Option<XNode<'a, 'i>> {
        let data = self.data?;
        let mut steps = r.split('.').map(str::trim);
        let mut at = match steps.next()? {
            "$" => scope.group()?,
            "$record" => data_kids(data).next()?,
            "$data" => data,
            _ => return None,
        };
        for step in steps {
            let (name, place): (&str, usize) = match step.split_once('[') {
                Some((n, rest)) => (n.trim(), rest.strip_suffix(']')?.trim().parse().ok()?),
                None => (step, 0),
            };
            if name.is_empty() || name.contains(['#', '$', '*', '!', '"', '(']) {
                return None;
            }
            at = *named(&mut self.groups, at, name)?.all.get(place)?;
        }
        self.used.insert(at.id());
        Some(at)
    }
}

/// A form made of a template ([`Template::merge`]), its containers named as the template's are
/// ([`full_names`]).
struct MadeTree<'t, 'a, 'i>(&'t Template, &'t Form<'a, 'i>);

impl Tree for MadeTree<'_, '_, '_> {
    fn tag(&self, i: usize) -> Tag {
        self.0.nodes[self.1.made[i].node].tag
    }
    fn name(&self, i: usize) -> Option<&str> {
        self.0.nodes[self.1.made[i].node].name.as_deref()
    }
    fn kids(&self, i: usize) -> &[usize] {
        &self.1.made[i].kids
    }
}

impl Template {
    /// The answers of the form made of this template and the data `data` ([`Template::merge`]),
    /// in the template's order, those of a field bound to no data from `state` (what Adobe
    /// Reader saved of the form's state, its `form` packet, read as a template): the fields
    /// people fill in, not buttons, signatures, barcodes or pictures, nor master pages' (page
    /// numbers, footers); one bound to no data only when people can reach it. The first
    /// [`MAX_FIELDS`](crate::forms::MAX_FIELDS).
    fn answers(&self, data: Option<XNode>, state: Option<&Template>) -> XfaAnswers {
        let form = self.merge(data);
        let mut names: Vec<Option<String>> = vec![None; form.made.len()];
        full_names(
            &MadeTree(self, &form),
            &form.roots,
            |i, full| names[i] = Some(full.to_string()),
            |_| {},
        );
        let mut out = XfaAnswers {
            answers: Vec::new(),
            cut: form.cut,
        };
        // Depth first, each with the section it is in; the form's own (`None`) isn't one.
        let mut todo: Vec<(usize, Option<Vec<String>>)> =
            form.roots.iter().rev().map(|&r| (r, None)).collect();
        while let Some((i, section)) = todo.pop() {
            let m = &form.made[i];
            let n = &self.nodes[m.node];
            match n.tag {
                Tag::PageSet | Tag::PageArea | Tag::Draw => {}
                Tag::Field | Tag::ExclGroup => {
                    let Some(name) = names[i].take() else {
                        continue;
                    };
                    let section = section.unwrap_or_default();
                    let Some(a) = self.answer(m, name, section, state) else {
                        continue;
                    };
                    if out.answers.len() == crate::forms::MAX_FIELDS {
                        out.cut = true;
                        break;
                    }
                    out.answers.push(a);
                }
                _ => {
                    let inner = match section {
                        None => Vec::new(),
                        Some(mut s) => {
                            let step = match (n.tag, &n.name, m.row) {
                                (Tag::Subform, Some(name), None) => Some(name.clone()),
                                (Tag::Subform, Some(name), Some(r)) => {
                                    Some(format!("{name}, row {}", r + 1))
                                }
                                (Tag::Subform, None, Some(r)) => Some(format!("Row {}", r + 1)),
                                _ => None,
                            };
                            s.extend(step);
                            s
                        }
                    };
                    todo.extend(m.kids.iter().rev().map(|&k| (k, Some(inner.clone()))));
                }
            }
        }
        out
    }

    /// The answer of the field or radio group `m`, named `name` in full; `None` when it isn't
    /// one people fill in ([`Template::answers`]).
    fn answer(
        &self,
        m: &Made,
        name: String,
        section: Vec<String>,
        state: Option<&Template>,
    ) -> Option<XfaAnswer> {
        let n = &self.nodes[m.node];
        let kind = match (n.tag, n.ui) {
            (Tag::ExclGroup, _) => XfaKind::Radio,
            (_, Ui::Text) if n.password => XfaKind::Password,
            (_, Ui::Text) => XfaKind::Text,
            (_, Ui::Number) => XfaKind::Number,
            (_, Ui::Date) => XfaKind::Date,
            (_, Ui::Check) => XfaKind::Check,
            (_, Ui::Choice) => XfaKind::List,
            (_, Ui::Other) => return None,
        };
        let unbound = n.bind == Bind::None;
        let raw = if unbound {
            if !n.open {
                return None;
            }
            state.and_then(|s| s.nodes[*s.by_name.get(&name)?].value.clone())
        } else {
            match m.data {
                Some(d) if is_group(d) => None,
                Some(d) => Some(value_text(d)),
                // No data for it: what it starts with.
                None => n.value.clone(),
            }
        };
        let raw = raw.unwrap_or_default();
        let (value, shown) = match kind {
            XfaKind::Check => {
                let ticked = raw == n.items.first().map_or("1", String::as_str);
                let shown = if ticked { "Ticked" } else { "Not ticked" };
                (FieldValue::Check(ticked), shown.to_string())
            }
            XfaKind::Radio | XfaKind::List => {
                let words = (n.items.iter().position(|i| *i == raw))
                    .and_then(|k| n.labels.get(k))
                    .filter(|l| !l.is_empty());
                let shown = words.unwrap_or(&raw).clone();
                let chosen = if raw.is_empty() {
                    Vec::new()
                } else {
                    vec![raw]
                };
                (FieldValue::Choice(chosen), shown)
            }
            XfaKind::Number | XfaKind::Date => {
                let shown = match n.scripts().format {
                    Some(f) => f.shown(&raw).text,
                    None if kind == XfaKind::Number => plain_number(&raw),
                    None => raw.clone(),
                };
                (FieldValue::Text(raw), shown)
            }
            XfaKind::Text | XfaKind::Password => (FieldValue::Text(raw.clone()), raw),
        };
        let question = (n.question.clone())
            .or_else(|| n.name.clone())
            .unwrap_or_else(|| n.tag.unnamed().into());
        Some(XfaAnswer {
            name,
            section,
            question,
            kind,
            value,
            shown,
            calculated: n.calculated,
            unbound,
        })
    }
}

/// A number as the data holds it, as a number field of no pattern shows it: no zeros at the
/// end of its decimals (`3.00000000` as `3`); anything else as it is.
fn plain_number(raw: &str) -> String {
    match number(raw) {
        Some(n) if n.contains('.') => {
            let n = n.trim_end_matches('0').trim_end_matches('.');
            match n {
                "" | "-" => "0".into(),
                n => n.into(),
            }
        }
        _ => raw.to_string(),
    }
}

/// `value`, an ordinary field's value, as the XFA data holds it for its template field `n`:
/// text as it is, its line breaks as XML's; a number as it is, when it is written as the
/// data's are; a date so, or read as the field's picture for typing reads it; a checkbox's on
/// or off value, a radio group's button's, a list's choice. `None` when the field can't hold
/// it so.
pub(crate) fn data_text(n: &Container, value: &FieldValue) -> Option<String> {
    let text = match (n.tag, n.ui, value) {
        (_, _, FieldValue::None) => String::new(),
        (Tag::ExclGroup, _, FieldValue::Choice(c)) => match c.as_slice() {
            [] => String::new(),
            [one] if n.items.contains(one) => one.clone(),
            _ => return None,
        },
        (Tag::ExclGroup, _, _) => return None,
        (_, Ui::Check, FieldValue::Check(on)) => {
            let (place, or) = if *on { (0, "1") } else { (1, "0") };
            n.items.get(place).map_or(or.to_string(), Clone::clone)
        }
        (_, Ui::Choice, FieldValue::Choice(c)) => match c.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            _ => return None,
        },
        (_, Ui::Choice | Ui::Text, FieldValue::Text(t)) => {
            t.replace("\r\n", "\n").replace('\r', "\n")
        }
        (_, Ui::Number | Ui::Date, FieldValue::Text(t)) if t.trim().is_empty() => String::new(),
        // A number or a date the data holds in a picture of its own isn't written.
        (_, Ui::Number, FieldValue::Text(t)) if n.data_picture.is_none() => number(t)?,
        (_, Ui::Date, FieldValue::Text(t)) if n.dates_canonical() => date(t).or_else(|| {
            let typed = n.edit.as_deref().or(n.format.as_deref());
            let given = crate::form_scripts::data_date(&date_format(typed?)?, t)?;
            date(&given)
        })?,
        _ => return None,
    };
    text.chars().all(xml_char).then_some(text)
}

impl Container {
    /// Whether its data holds dates as XFA writes them (`2026-12-11`), with no picture of its
    /// own or that one.
    fn dates_canonical(&self) -> bool {
        (self.data_picture.as_deref())
            .is_none_or(|p| date_format(p).as_deref() == Some("yyyy-mm-dd"))
    }

    /// What a date or number field's XFA pictures say, as a field's format and the check of
    /// what is typed (#232's): what is typed checked as Adobe Reader checks it, the value shown
    /// as it shows it. Nothing for another field.
    fn scripts(&self) -> FieldScripts {
        let mut s = FieldScripts::default();
        match self.ui {
            Ui::Date => {
                let shown = self.format.as_deref().and_then(date_format);
                let typed = self.edit.as_deref().and_then(date_format);
                s.keystroke = typed.or_else(|| shown.clone()).map(Keystroke::Date);
                s.format = shown.map(Format::Date);
            }
            Ui::Number => {
                s.keystroke = Some(Keystroke::Number { comma: false });
                let shown = self.format.as_deref().and_then(number_format);
                s.format = shown.map(Format::Number);
            }
            _ => {}
        }
        s
    }
}

/// A number as the data holds it (`-1234.5`), from one written so; empty stays empty.
fn number(t: &str) -> Option<String> {
    let t = t.trim();
    let digits = t.strip_prefix(['-', '+']).unwrap_or(t);
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let ok = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if t.is_empty() {
        return Some(String::new());
    }
    (ok(whole) && ok(part) && !(whole.is_empty() && part.is_empty()))
        .then(|| t.trim_start_matches('+').to_string())
}

/// A date as the data holds it (`2026-12-11`, or `2026-12` or `2026` for less), from one
/// written so; empty stays empty.
fn date(t: &str) -> Option<String> {
    let t = t.trim();
    let parts: Vec<&str> = t.split('-').collect();
    let sizes = [4, 2, 2];
    let ok = t.is_empty()
        || parts.len() <= 3
            && (parts.iter().zip(sizes))
                .all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| t.to_string())
}

/// Whether XML 1.0 can hold `c` as text.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && !matches!(c, '\u{FFFE}' | '\u{FFFF}'))
}

fn escaped(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

/// Where an element's start tag ends in its text `raw` (at its `>`), and whether it closes
/// there too (`/>`).
fn start_tag_end(raw: &str) -> Option<(usize, bool)> {
    let b = raw.as_bytes();
    let mut quote = None;
    for (i, &c) in b.iter().enumerate().skip(1) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                b'"' | b'\'' => quote = Some(c),
                b'>' => return Some((i, b[i - 1] == b'/')),
                _ => {}
            },
        }
    }
    None
}

/// The element `raw` (a data value, its whole text) holding `value` instead: its tags as they
/// were, but an empty one's (`<Name/>`), which is opened and closed.
fn element_with(raw: &str, value: &str) -> Option<String> {
    let (gt, empty) = start_tag_end(raw)?;
    let body = escaped(value);
    if empty {
        let name_end = raw[1..]
            .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .map_or(raw.len(), |e| e + 1);
        Some(format!("{}>{body}</{}>", &raw[..gt - 1], &raw[1..name_end]))
    } else {
        let close = raw.rfind("</")?;
        (close > gt).then(|| format!("{}{body}{}", &raw[..=gt], &raw[close..]))
    }
}

/// A value to write into the data: the template field's place, the ordinary field's name,
/// the data's text, and whether the field's value changed (when it didn't, its data needn't
/// be found).
pub(crate) struct Write {
    node: usize,
    name: String,
    text: String,
    changed: bool,
    /// A box unticked: its on value, the only one its off value is written over. Boxes bound
    /// to one value are ticked one at a time, as a radio group's buttons are, and one unticked
    /// leaves another's tick.
    over: Option<String>,
}

/// A field holding a value Adobe Reader works out from the data only when the data holds it.
enum Held {
    /// Bound: the template field's place, the ordinary field's name.
    Bound(usize, String),
    /// Not, and why, for people.
    Lost(String),
}

/// Whether a field's value is one the person gave: text, a tick, a choice (a blank one, as a
/// province list's first, isn't).
fn holds_value(v: &FieldValue) -> bool {
    match v {
        FieldValue::None | FieldValue::Check(false) => false,
        FieldValue::Text(t) => !t.trim().is_empty(),
        FieldValue::Choice(c) => c.iter().any(|s| !s.trim().is_empty()),
        FieldValue::Check(true) => true,
    }
}

/// The data packet `text` with each of `writes` written in, everything else as it was, read
/// back through the bindings to check; why not, for people, when one can't be, or when a
/// field `held` holds a value the changed data wouldn't give back.
fn written(
    t: &Template,
    text: &str,
    writes: &[Write],
    held: &[Held],
) -> Result<Option<String>, String> {
    let (doc, at) = parse(text)?;
    let data = packet(&doc, "datasets", Some(DATA_NS))
        .and_then(|d| data_kids_xfa(d, "data"))
        .ok_or_else(unreadable)?;
    let bound = t.bindings(data);
    // The writes by the data value they go to: fields bound globally share one.
    let mut by_node: Vec<(XNode, Vec<&Write>)> = Vec::new();
    let mut place: HashMap<NodeId, usize> = HashMap::new();
    for w in writes {
        let Some(&node) = bound.get(&w.node) else {
            if !w.changed {
                continue;
            }
            return Err(format!(
                "its data has no place for the field \"{}\"",
                crate::display_line(&w.name, 60)
            ));
        };
        let i = *place.entry(node.id()).or_insert_with(|| {
            by_node.push((node, Vec::new()));
            by_node.len() - 1
        });
        by_node[i].1.push(w);
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut expect: Vec<(usize, &str)> = Vec::new();
    for (node, ws) in &by_node {
        // A box unticked gives way to a value, and clears only its own tick.
        let set: Vec<&Write> = ws.iter().copied().filter(|w| w.over.is_none()).collect();
        let ws = if set.is_empty() {
            let now = value_text(*node);
            let mine = |w: &&Write| w.over.as_deref() == Some(now.as_str());
            ws.iter().copied().filter(mine).collect()
        } else {
            set
        };
        if ws.is_empty() {
            continue;
        }
        // The value of the fields changed, or, when none was, of those written anyway.
        let moved: Vec<&Write> = ws.iter().copied().filter(|w| w.changed).collect();
        let from = if moved.is_empty() { &ws } else { &moved };
        let w = from[0];
        if let Some(other) = from.iter().find(|o| o.text != w.text) {
            if !w.changed {
                continue;
            }
            return Err(format!(
                "its data keeps one value for the fields \"{}\" and \"{}\", which were given \
                 different ones",
                crate::display_line(&w.name, 60),
                crate::display_line(&other.name, 60)
            ));
        }
        expect.push((w.node, &w.text));
        if !is_group(*node) && value_text(*node) == w.text {
            continue;
        }
        let range = node.range();
        let mut raw = text[at + range.start..at + range.end].to_string();
        // Rich text is written as plain, which isn't to be read as rich.
        let rich = node
            .attributes()
            .find(|a| a.namespace() == Some(DATA_NS) && a.name() == "contentType");
        if let Some(a) = rich {
            let (start, end) = (a.range().start - range.start, a.range().end - range.start);
            let cut = raw[..start].trim_end().len();
            raw.replace_range(cut..end, "");
        }
        let new = (!is_group(*node))
            .then(|| element_with(&raw, &w.text))
            .flatten()
            .ok_or_else(|| {
                format!(
                    "its data holds more than a value for the field \"{}\"",
                    crate::display_line(&w.name, 60)
                )
            })?;
        edits.push((at + range.start..at + range.end, new));
    }
    if edits.is_empty() {
        return Ok(None);
    }
    for h in held {
        match h {
            Held::Lost(why) => return Err(why.clone()),
            Held::Bound(node, _) if bound.contains_key(node) => {}
            Held::Bound(_, name) => {
                return Err(format!(
                    "its data has no place for the field \"{}\"",
                    crate::display_line(name, 60)
                ));
            }
        }
    }
    edits.sort_by_key(|e| e.0.start);
    let mut out = String::with_capacity(text.len() + 64);
    let mut from = 0;
    for (range, new) in edits {
        if range.start < from {
            return Err(unreadable());
        }
        out.push_str(&text[from..range.start]);
        out.push_str(&new);
        from = range.end;
    }
    out.push_str(&text[from..]);
    // Read back: each value where the bindings find it.
    let (doc, _) = parse(&out)?;
    let data = packet(&doc, "datasets", Some(DATA_NS))
        .and_then(|d| data_kids_xfa(d, "data"))
        .ok_or_else(unreadable)?;
    let bound = t.bindings(data);
    for (node, want) in expect {
        if bound
            .get(&node)
            .is_none_or(|d| is_group(*d) || value_text(*d) != want)
        {
            return Err("LimarePDF couldn't write the values into it".into());
        }
    }
    Ok(Some(out))
}

/// The child of the XFA data's own named `local` (`xfa:data`).
fn data_kids_xfa<'a, 'i>(e: XNode<'a, 'i>, local: &str) -> Option<XNode<'a, 'i>> {
    e.children().find(|c| {
        c.is_element() && c.tag_name().name() == local && c.tag_name().namespace() == Some(DATA_NS)
    })
}

/// Templates read lately, or found unreadable, by what their streams hold: the app reads a
/// form's fields often, and a template can be megabytes.
static TEMPLATES: Mutex<Vec<(u64, Read)>> = Mutex::new(Vec::new());
/// A template read, or why not.
type Read = Result<Arc<Template>, String>;
/// How many are kept.
const KEPT: usize = 4;

/// Where an XFA part's template, data and saved state are: the streams of its `template`,
/// `datasets` and `form` packets, or its one stream holding them all.
#[derive(Clone, Copy, Debug)]
struct Packets {
    template: ObjectId,
    data: Option<ObjectId>,
    form: Option<ObjectId>,
}

impl Pdf {
    fn xfa_packets(&self) -> Option<Packets> {
        let x = self.acro_form()?.get(b"XFA").ok()?;
        let (id, o) = self.doc.dereference(x).ok()?;
        match o {
            Object::Array(a) => {
                let (mut template, mut data, mut form) = (None, None, None);
                for pair in a.chunks(2) {
                    let [name, stream] = pair else {
                        break;
                    };
                    let Ok(Object::String(name, _)) = self.doc.dereference(name).map(|d| d.1)
                    else {
                        continue;
                    };
                    let Ok(s) = stream.as_reference() else {
                        continue;
                    };
                    match name.trim_ascii() {
                        b"template" => template = template.or(Some(s)),
                        b"datasets" => data = data.or(Some(s)),
                        b"form" => form = form.or(Some(s)),
                        _ => {}
                    }
                }
                Some(Packets {
                    template: template?,
                    data,
                    form,
                })
            }
            Object::Stream(_) => {
                let id = id?;
                Some(Packets {
                    template: id,
                    data: Some(id),
                    form: Some(id),
                })
            }
            _ => None,
        }
    }

    /// A packet's text, decoded.
    fn packet_text(&self, id: ObjectId) -> Result<String, String> {
        let s = (self.doc.get_object(id).ok())
            .and_then(|o| o.as_stream().ok())
            .ok_or_else(unreadable)?;
        let mut work = Work::new(READING, budget::limit(XFA_STEPS));
        let bytes = work.decode(s).ok().flatten().ok_or_else(unreadable)?;
        String::from_utf8(bytes).map_err(|_| unreadable())
    }

    /// The form's XFA template, read when it can be.
    pub(crate) fn xfa_template(&self) -> Result<Arc<Template>, String> {
        let p = self.xfa_packets().ok_or_else(unreadable)?;
        let s = (self.doc.get_object(p.template).ok())
            .and_then(|o| o.as_stream().ok())
            .ok_or_else(unreadable)?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        s.content.hash(&mut h);
        format!("{:?}", s.dict.get(b"Filter").ok()).hash(&mut h);
        let key = h.finish();
        let mut kept = TEMPLATES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = kept.iter().position(|(k, _)| *k == key) {
            let t = kept.remove(at);
            kept.push(t.clone());
            return t.1;
        }
        drop(kept);
        let t = (self.packet_text(p.template))
            .and_then(|text| Template::read(&text))
            .map(Arc::new);
        let mut kept = TEMPLATES.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() >= KEPT {
            drop(kept.remove(0));
        }
        kept.push((key, t.clone()));
        t
    }

    /// After a change to the values of the fields `changed` (by place in `all`, the fields as
    /// they were): a hybrid form's XFA part gets each new value in its data, or, when one
    /// can't be written there, goes, saying why ([`Pdf::xfa_removed`]).
    pub(crate) fn values_changed(
        &mut self,
        all: &[(Field, crate::forms::Node)],
        changed: &[usize],
    ) {
        if !self.has_xfa() || changed.is_empty() {
            return;
        }
        if let Err(why) = self.write_xfa(all, changed) {
            self.drop_xfa(why);
        }
    }

    fn write_xfa(
        &mut self,
        all: &[(Field, crate::forms::Node)],
        changed: &[usize],
    ) -> Result<(), String> {
        let p = self.xfa_packets().ok_or_else(unreadable)?;
        let data = p.data.ok_or_else(unreadable)?;
        let t = self.xfa_template()?;
        let (fields, _) = self.field_nodes(crate::forms::Reach::Every);
        let now: HashMap<&str, &Field> = fields.iter().map(|(f, _)| (f.name.as_str(), f)).collect();
        let mut writes = Vec::new();
        for &i in changed {
            let was = &all[i].0;
            let Some(field) = now.get(was.name.as_str()) else {
                continue;
            };
            let moved = was.value != field.value;
            let name = crate::display_line(&field.name, 60);
            let Some(node) = t.node(&field.name) else {
                if moved {
                    return Err(format!("the field \"{name}\" isn't in it"));
                }
                continue;
            };
            let n = &t.nodes[node];
            // Emptied here, its data as it was: Adobe Reader works it out again.
            if n.calculated {
                continue;
            }
            if n.bind == Bind::None {
                if moved {
                    return Err(format!("it keeps no value for the field \"{name}\""));
                }
                continue;
            }
            let Some(text) = data_text(n, &field.value) else {
                if moved {
                    return Err(format!("it can't hold the value of the field \"{name}\""));
                }
                continue;
            };
            let over = (n.ui == Ui::Check && field.value == FieldValue::Check(false))
                .then(|| data_text(n, &FieldValue::Check(true)))
                .flatten();
            writes.push(Write {
                node,
                name: field.name.clone(),
                text,
                changed: moved,
                over,
            });
        }
        if writes.is_empty() {
            return Ok(());
        }
        // Values the data doesn't hold, which Adobe Reader keeps only in its own state (the
        // `form` packet), and may work out again from the data once that changes: a field
        // the person fills, bound to nothing or not found, holding one. Those it works out
        // itself (read-only, calculated) it works out again.
        let mut held = Vec::new();
        let filled =
            (fields.iter().map(|f| &f.0)).filter(|f| !f.read_only && holds_value(&f.value));
        for field in filled {
            let name = crate::display_line(&field.name, 60);
            let Some(node) = t.node(&field.name) else {
                held.push(Held::Lost(format!("the field \"{name}\" isn't in it")));
                continue;
            };
            let n = &t.nodes[node];
            if n.calculated {
                continue;
            }
            held.push(match n.bind {
                Bind::None => Held::Lost(format!("it keeps no value for the field \"{name}\"")),
                _ => Held::Bound(node, field.name.clone()),
            });
        }
        let text = self.packet_text(data)?;
        let Some(out) = written(&t, &text, &writes, &held)? else {
            return Ok(());
        };
        let s = (self.doc.get_object_mut(data).ok())
            .and_then(|o| o.as_stream_mut().ok())
            .ok_or_else(unreadable)?;
        s.set_plain_content(out.into_bytes());
        Ok(())
    }

    /// A hybrid form's date and number fields, of no format of their own (Adobe's form
    /// designer gives them none), given what their XFA pictures say: what is typed checked as
    /// Adobe Reader checks it, the value shown as it shows it.
    pub(crate) fn xfa_formats(&self, fields: &mut [(Field, crate::forms::Node)]) {
        if !self.has_xfa() {
            return;
        }
        let Ok(t) = self.xfa_template() else {
            return;
        };
        for (f, _) in fields {
            let plain = f.scripts == FieldScripts::default();
            if !plain || !matches!(f.kind, FieldKind::Text { .. }) {
                continue;
            }
            let Some(i) = t.node(&f.name) else {
                continue;
            };
            let n = &t.nodes[i];
            if matches!(n.ui, Ui::Date | Ui::Number) {
                let s = n.scripts();
                f.scripts.keystroke = s.keystroke;
                f.scripts.format = s.format;
            }
        }
    }

    /// The fields of `all` a hybrid form's XFA scripts work out, but for a page number, by
    /// their places in `all`.
    pub(crate) fn xfa_calculated(&self, all: &[(Field, crate::forms::Node)]) -> Vec<usize> {
        if !self.has_xfa() {
            return Vec::new();
        }
        let Ok(t) = self.xfa_template() else {
            return Vec::new();
        };
        (all.iter().enumerate())
            .filter(|(_, (f, _))| t.node(&f.name).is_some_and(|n| t.nodes[n].calculated))
            .map(|(i, _)| i)
            .collect()
    }

    /// The answers of a form made for Adobe Reader alone (#236): its fields as its XFA data
    /// fills them in, read only, those bound to no data as Adobe Reader saved them
    /// ([`XfaAnswer`]). Why not, for people, when its XFA part can't be read.
    pub fn xfa_answers(&self) -> Result<XfaAnswers, String> {
        let p = self.xfa_packets().ok_or_else(unreadable)?;
        let t = self.xfa_template()?;
        let text = p.data.map(|id| self.packet_text(id)).transpose()?;
        let doc = text.as_deref().map(parse).transpose()?;
        let data = (doc.as_ref())
            .and_then(|(d, _)| packet(d, "datasets", Some(DATA_NS)))
            .and_then(|d| data_kids_xfa(d, "data"));
        let state = (p.form)
            .and_then(|id| self.packet_text(id).ok())
            .and_then(|text| Template::read_packet(&text, "form").ok());
        Ok(t.answers(data, state.as_ref()))
    }

    /// What a click on the button named `name` (in full) does through the form's XFA part,
    /// when the form keeps one and the button's XFA click script is one call LimarePDF knows.
    pub(crate) fn xfa_click(&self, name: &str) -> Option<Click> {
        let t = self.xfa_template().ok()?;
        t.nodes[t.node(name)?].click.clone()
    }

    /// Take the form's XFA part away, keeping `why` when there was one.
    pub(crate) fn drop_xfa(&mut self, why: String) {
        let Ok(form) = self.acro_form_id() else {
            return;
        };
        if let Ok(d) = self.doc.get_dictionary_mut(form) {
            if d.remove(b"XFA").is_some() {
                self.xfa_gone = Some(why);
            }
        }
    }
}

/// A hybrid form of the packets `template` and `data`, with a field for each field the
/// template names (the first 16 by name), of the kind its `<ui>` is; filled with `values` in
/// turn, one field after another, its buttons pressed, then reset, saved and opened again:
/// for the fuzz target ([`crate::fuzz_seam`]). Data changed by a fill reads as XML; an XFA
/// part taken away stays away; a button does at most one thing; and the form saved opens with
/// its XFA part, or without it, as it was. `template` is read as a click script too. First
/// the packets make a form made for Adobe Reader alone, the first value what Adobe Reader
/// saved of its state (its `form` packet): its answers are read, at most as many as are
/// listed, each name once.
#[cfg(fuzzing)]
pub(crate) fn fuzz_fill(template: &str, data: &str, values: &[&str]) {
    use lopdf::{dictionary, Stream, StringFormat};
    let _ = click_call(template);
    let mut only = Pdf::new();
    only.insert_blank(0, 612.0, 792.0).expect("a page is added");
    let state = values.first().copied().unwrap_or_default();
    let mut xfa = Vec::new();
    for (name, body) in [("template", template), ("datasets", data), ("form", state)] {
        let s = Stream::new(dictionary! {}, body.as_bytes().to_vec());
        xfa.push(Object::string_literal(name));
        xfa.push(only.doc.add_object(s).into());
    }
    let form = dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => xfa };
    (only.doc.catalog_mut().expect("the catalog")).set("AcroForm", form);
    if let Ok(got) = only.xfa_answers() {
        assert!(got.answers.len() <= crate::forms::MAX_FIELDS);
        let mut names = HashSet::new();
        for a in &got.answers {
            assert!(names.insert(a.name.as_str()), "{} given twice", a.name);
        }
    }
    let Ok(t) = Template::read(template) else {
        return;
    };
    let mut names: Vec<(&str, usize)> = (t.by_name.iter())
        .map(|(name, &i)| (name.as_str(), i))
        .collect();
    names.sort_unstable();
    names.truncate(16);
    if names.is_empty() {
        return;
    }
    let mut p = Pdf::new();
    p.insert_blank(0, 612.0, 792.0).expect("a page is added");
    let page = p.page_ids()[0];
    let text = |s: &str| Object::String(crate::doc::encode_text(s), StringFormat::Literal);
    let mut fields: Vec<Object> = Vec::new();
    for (k, &(name, i)) in names.iter().enumerate() {
        let y = 20.0 + 40.0 * k as f32;
        let mut d = dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "F" => 4, "P" => page, "T" => text(name),
            "Rect" => vec![Object::Integer(10), y.into(), Object::Integer(200), (y + 20.0).into()],
        };
        match t.nodes[i].ui {
            Ui::Check => {
                let on = p.doc.add_object(Stream::new(dictionary! {}, Vec::new()));
                let off = p.doc.add_object(Stream::new(dictionary! {}, Vec::new()));
                d.set("FT", "Btn");
                let n = dictionary! { "1" => on, "Off" => off };
                d.set("AP", dictionary! { "N" => n });
                d.set("AS", "Off");
            }
            Ui::Choice => {
                d.set("FT", "Ch");
                d.set("Ff", 1 << 17);
                let items: Vec<Object> = t.nodes[i].items.iter().map(|s| text(s)).collect();
                d.set("Opt", items);
            }
            _ if t.nodes[i].click.is_some() => {
                d.set("FT", "Btn");
                d.set("Ff", 1 << 16);
            }
            _ => d.set("FT", "Tx"),
        }
        fields.push(p.doc.add_object(d).into());
    }
    let mut xfa = Vec::new();
    for (name, body) in [("template", template), ("datasets", data)] {
        let s = Stream::new(dictionary! {}, body.as_bytes().to_vec());
        xfa.push(Object::string_literal(name));
        xfa.push(p.doc.add_object(s).into());
    }
    let helv = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let pg = p.doc.get_dictionary_mut(page).expect("the page");
    pg.set("Annots", fields.clone());
    let form = dictionary! {
        "Fields" => fields, "DA" => Object::string_literal("/Helv 0 Tf 0 g"),
        "DR" => dictionary! { "Font" => dictionary! { "Helv" => helv } }, "XFA" => xfa,
    };
    let catalog = p.doc.catalog_mut().expect("the catalog");
    catalog.set("AcroForm", form);

    let mut gone = false;
    let mut check = |p: &Pdf| {
        if !p.has_xfa() {
            gone = true;
            return;
        }
        assert!(!gone, "the XFA part came back");
        let packets = p.xfa_packets().expect("the XFA part kept has its packets");
        let data_id = packets.data.expect("the XFA part kept has its data");
        let now = p.packet_text(data_id).expect("the data kept reads");
        if now != data {
            parse(&now).expect("the data written is XML");
        }
    };
    for (k, v) in values.iter().enumerate() {
        let (name, i) = names[k % names.len()];
        let value = match t.nodes[i].ui {
            Ui::Check => FieldValue::Check(!v.is_empty()),
            Ui::Choice => FieldValue::Choice(vec![v.to_string()]),
            _ => FieldValue::Text(v.to_string()),
        };
        let _ = p.set_field(name, value);
        check(&p);
    }
    // Each button pressed does at most what one call of its XFA click script does, a reset
    // written into the data as the app writes it.
    let buttons = (p.form_fields().into_iter())
        .filter(|f| f.kind == FieldKind::Button)
        .flat_map(|f| f.widgets);
    for w in buttons.collect::<Vec<_>>() {
        let does = p.button_actions(&w);
        assert!(does.len() <= 1, "more than one call: {does:?}");
        let _ = p.button_changes(&does);
        check(&p);
    }
    let _ = p.reset_form();
    check(&p);
    let _ = (p.form_fields(), p.calculations());
    let kept = p.has_xfa();
    let bytes = p.to_bytes().expect("the form saves");
    let again = Pdf::from_bytes(&bytes, None).expect("the form saved opens");
    assert_eq!(again.has_xfa(), kept);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_designer() {
        let t = Template::read(
            r#"<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/">
            <subform name="form1"><subform><field name="A"/></subform><subform name="N">
            <field name="A"/></subform><subform><field name="A"/><subform><field name="A"/>
            </subform><field name="A"/></subform><field name="2.5"/>
            <area name="R"><field name="A"/></area>
            <pageSet><pageArea name="P"><field name="F"/></pageArea></pageSet>
            <exclGroup name="G"><field name="x"/></exclGroup></subform></template>"#,
        )
        .unwrap();
        let mut names: Vec<&str> = t.by_name.keys().map(String::as_str).collect();
        names.sort_unstable();
        // Unnamed subforms and areas counted through, in order: their fields and subforms
        // are numbered with their parent's; a named subform's are its own.
        assert_eq!(
            names,
            [
                "form1[0].#pageSet[0].P[0].F[0]",
                "form1[0].#subform[0].A[0]",
                "form1[0].#subform[2].#subform[3].A[2]",
                "form1[0].#subform[2].A[1]",
                "form1[0].#subform[2].A[3]",
                "form1[0].2\\.5[0]",
                "form1[0].G[0]",
                "form1[0].N[0].A[0]",
                "form1[0].R[0].A[4]",
            ]
        );
    }

    #[test]
    fn a_click_script_of_one_call_it_knows() {
        let uri = |u: &str| Some(Click::Uri(u.into()));
        let print = "xfa.host.print(1, \"0\", (xfa.host.numPages -1).toString(), 0, 0, 0, 0, 0);";
        let cases = [
            (
                "app.launchURL(\"https://a.ca/x?y=1\", true);",
                uri("https://a.ca/x?y=1"),
            ),
            ("app.launchURL('https://a.ca', false)", uri("https://a.ca")),
            (
                "  xfa.host.gotoURL(\"https://a.ca\") ;\n",
                uri("https://a.ca"),
            ),
            (
                "// a note\r\n/* and\n*/ app.launchURL(\"https://a.ca\")",
                uri("https://a.ca"),
            ),
            (
                "app.launchURL(\"https:\\/\\/a.ca\\u002Fb\\\"\")",
                uri("https://a.ca/b\""),
            ),
            ("app.launchURL(\"\")", uri("")),
            ("app.execMenuItem(\"SaveAs\");", Some(Click::SaveAs)),
            ("app.execMenuItem('Print')", Some(Click::Print)),
            (print, Some(Click::Print)),
            (
                "xfa.host.print(true,0,xfa.host.numPages-1,false,0,0,0,1)",
                Some(Click::Print),
            ),
            ("xfa.host.resetData();", Some(Click::Reset)),
            ("xfa.host.currentPage = 2;", Some(Click::Page(2))),
            ("xfa.host.currentPage=\"0\"", Some(Click::Page(0))),
            // Anything else is Adobe Reader's.
            ("", None),
            ("app.launchURL(\"https://a.ca\" + x)", None),
            ("app.launchURL(\"https://a.ca\", true, 1)", None),
            ("app.launchURL(url)", None),
            ("app.launchURL(\"a\\nb\")", None),
            ("app.launchURL(\"\\x41\")", None),
            ("app.launchURL(\"\\uD800\")", None),
            ("app.launchURL(\"\\u+041\")", None),
            ("app.launchURL(\"open", None),
            ("app.launchURL(\"a\nb\")", None),
            ("app.execMenuItem(\"Close\")", None),
            ("xfa.host.resetData(\"$form.A\")", None),
            ("xfa.host.resetData(); xfa.host.resetData();", None),
            ("xfa.host.resetData();;", None),
            ("/* xfa.host.resetData();", None),
            ("xfa.host.print(1, \"0\", \"0\", 0, 0, 0, 0, 0)", None),
            (
                "xfa.host.print(1, \"1\", xfa.host.numPages - 1, 0, 0, 0, 0, 0)",
                None,
            ),
            (
                "xfa.host.print(1, \"0\", xfa.host.numPages - 1, 0, 0, 0, 0)",
                None,
            ),
            (
                "xfa.host.print(x, \"0\", xfa.host.numPages - 1, 0, 0, 0, 0, 0)",
                None,
            ),
            ("xfa.host.currentPage == 2", None),
            ("xfa.host.currentPage = 2.5", None),
            ("xfa.host.currentPage = n", None),
            ("xfa.host.currentPage = -1", None),
            ("xfa . host.resetData()", None),
            ("event.target.print()", None),
        ];
        for (script, want) in cases {
            assert_eq!(click_call(script), want, "{script:?}");
        }
        // A script past what a call it knows takes isn't read to its end.
        let long = format!("xfa.host.resetData(){}", " ;".repeat(100));
        assert_eq!(click_call(&long), None);
        assert!(pieces(&"a ".repeat(65)).is_none());
    }

    #[test]
    fn a_button_s_one_click_event_of_its_own() {
        let click = |field: &str| {
            let t = Template::read(&format!(
                "<template><subform name=\"f\">{field}</subform></template>"
            ))
            .unwrap();
            t.nodes[t.by_name["f[0].B[0]"]].click.clone()
        };
        let js = |s: &str| format!("<script contentType=\"application/x-javascript\">{s}</script>");
        let reset = js("xfa.host.resetData();");
        let button = |attrs: &str, events: &str| {
            format!("<field name=\"B\"{attrs}><ui><button/></ui>{events}</field>")
        };
        let ev =
            |attrs: &str, body: &str| format!("<event activity=\"click\"{attrs}>{body}</event>");
        let yes = [
            button("", &ev("", &reset)),
            button("", &ev(" ref=\"$\"", &reset)),
            button("", &ev("", &format!("<extras/>{reset}"))),
            button(" access=\"open\"", &ev("", &reset)),
            button(
                "",
                &format!(
                    "<event activity=\"enter\">{reset}</event>{}",
                    ev("", &reset)
                ),
            ),
            button("", &ev("", &js("<![CDATA[xfa.host.resetData();]]>"))),
        ];
        for f in yes {
            assert_eq!(click(&f), Some(Click::Reset), "{f}");
        }
        let no = [
            // Not a button, or one of a prototype.
            format!(
                "<field name=\"B\"><ui><textEdit/></ui>{}</field>",
                ev("", &reset)
            ),
            button(" use=\"#p\"", &ev("", &reset)),
            button(" access=\"protected\"", &ev("", &reset)),
            button("", &ev(" ref=\"$form\"", &reset)),
            button("", &format!("{}{}", ev("", &reset), ev("", &reset))),
            button("", &format!("<event activity=\"mouseUp\">{reset}</event>")),
            button("", &ev("", &format!("{reset}{reset}"))),
            button("", &ev("", "<script>xfa.host.resetData()</script>")),
            button("", &ev("", "<execute connection=\"c\"/>")),
            button("", ""),
        ];
        for f in no {
            assert_eq!(click(&f), None, "{f}");
        }
    }

    /// A drawing (`<draw>`) is counted with the fields of its name, as Adobe's form designer
    /// counts it (`Help[1]` after a drawing called Help); a master page used on several pages
    /// gives a field on each, numbered by the page's copy (`P[3]`), all the template's one.
    #[test]
    fn drawings_and_master_pages_copies_named_as_the_designer_names_them() {
        let t = Template::read(
            r#"<template><subform name="f"><draw name="I"/><field name="I"/>
            <subform><draw name="J"/></subform><field name="J"/><draw/><field name="K"/>
            <subform name="S"><field name="X"/></subform>
            <pageSet><pageArea name="P"><subform name="Foot"><field name="B"/></subform>
            </pageArea><pageArea name="Q"><field name="B"/></pageArea><pageArea name="Q"/>
            </pageSet></subform></template>"#,
        )
        .unwrap();
        let node = |name: &str| t.node(name);
        let field = |name: &str| {
            let i = t.by_name[name];
            assert_eq!(node(name), Some(i), "{name}");
            i
        };
        field("f[0].I[1]");
        field("f[0].J[1]");
        field("f[0].K[0]");
        assert_eq!(node("f[0].I[0]"), None);
        let foot = field("f[0].#pageSet[0].P[0].Foot[0].B[0]");
        for copy in [
            "f[0].#pageSet[0].P[1].Foot[0].B[0]",
            "f[0].#pageSet[0].P[7].Foot[0].B[0]",
        ] {
            assert_eq!(node(copy), Some(foot), "{copy}");
        }
        // Not a master page's copy: another subform, or a field.
        assert_eq!(node("f[0].S[1].X[0]"), None);
        assert_eq!(node("f[0].#pageSet[0].P[1].Foot[1].B[0]"), None);
        assert_eq!(node("f[0].#pageSet[0].P[1].Foot[0].B[1]"), None);
        // Two master pages of one name: which one a copy is of isn't known.
        field("f[0].#pageSet[0].Q[0].B[0]");
        assert_eq!(node("f[0].#pageSet[0].Q[2].B[0]"), None);
    }

    #[test]
    fn page_numbers_are_the_layout_s() {
        assert!(layout_only("this.rawValue = xfa.layout.page(this) - 4;"));
        assert!(layout_only("$ = xfa.layout.pageCount()"));
        assert!(!layout_only(
            "this.rawValue = Total.rawValue + xfa.layout.page(this);"
        ));
        assert!(!layout_only("this.rawValue = 3;"));
    }

    #[test]
    fn pictures_as_field_formats() {
        let cases = [
            ("date{YYYY-MM-DD}", Some("yyyy-mm-dd")),
            ("date{YYYY/MM/DD}|date{YYYY/M/D}", Some("yyyy/mm/dd")),
            ("date(fr_CA){D MMMM YYYY}", Some("d mmmm yyyy")),
            ("date{EEE, MMM D, YY}", Some("ddd, mmm d, yy")),
            ("date{MMYY}", Some("mmyy")),
            ("YYYYMMDD", Some("yyyymmdd")),
            ("date{'Day' DD 'of' MMMM}", Some("\\D\\a\\y dd \\o\\f mmmm")),
            ("date{DD''MM}", Some("dd'mm")),
            ("date{JJJ YYYY}", None),
            ("date.short{}", None),
            ("time{HH:MM}", None),
            ("date{'open", None),
        ];
        for (picture, want) in cases {
            assert_eq!(date_format(picture).as_deref(), want, "{picture}");
        }
        let n = |picture: &str| number_format(picture).map(|f| (f.decimals, f.sep, f.currency));
        assert_eq!(n("num{s z,zzz,zz9.99}"), Some((2, 0, String::new())));
        assert_eq!(n("num{$z,zzz,zzz,zz9}"), Some((0, 0, "$".into())));
        assert_eq!(n("num{zzzzzzzzzzzz9.zz}"), Some((2, 1, String::new())));
        assert_eq!(n("zz9"), Some((0, 1, String::new())));
        for bad in [
            "num{zzzz9.9%}",
            "num{z,zz9$}",
            "num.integer{zz9}",
            "num{}",
            "date{YYYY}",
        ] {
            assert_eq!(n(bad), None, "{bad}");
        }
    }

    #[test]
    fn numbers_and_dates_as_the_data_holds_them() {
        assert_eq!(number(" 12.50 ").as_deref(), Some("12.50"));
        assert_eq!(number("+3").as_deref(), Some("3"));
        assert_eq!(number("-.5").as_deref(), Some("-.5"));
        for bad in ["1,234", "1e3", ".", "-", "12a"] {
            assert_eq!(number(bad), None, "{bad}");
        }
        for good in ["2026-12-11", "2026-12", "2026", ""] {
            assert_eq!(date(good).as_deref(), Some(good));
        }
        for bad in ["2026/12/11", "11-12-2026", "2026-1-5", "2026-12-11-1"] {
            assert_eq!(date(bad), None, "{bad}");
        }
    }

    #[test]
    fn an_element_takes_a_value_its_tags_kept() {
        assert_eq!(element_with("<a\n/>", "x").as_deref(), Some("<a\n>x</a>"));
        assert_eq!(
            element_with("<a b=\"/>\"/>", "<").as_deref(),
            Some("<a b=\"/>\">&lt;</a>")
        );
        assert_eq!(element_with("<a>old</a >", "").as_deref(), Some("<a></a >"));
        assert_eq!(
            element_with("<p:a>1</p:a>", "2").as_deref(),
            Some("<p:a>2</p:a>")
        );
    }
}
