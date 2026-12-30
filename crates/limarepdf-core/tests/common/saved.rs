//! The saved-output checker (build plan, stage E step 2): what a saved file still holds of
//! something that must be gone, looked for the ways another reader could find it.
//!
//! - **The bytes as written,** before any repair or pruning: every form a marker can take in a
//!   string (literal, hex, UTF-16) in the raw file, and in every `stream` segment of the file
//!   decoded, whether any object still uses it or not.
//! - **Strings in content,** as a reader shows them: each decoded segment read as content
//!   (escapes, line continuations and hex spacing undone), with a `TJ` array's strings joined.
//!   lopdf's content parser stops at the first operation it can't read, so what follows is
//!   searched as bytes only.
//! - **The file's own cross-reference table,** checked entry by entry (an object in an object
//!   stream by the stream's header), so the structure read here is the one written and not
//!   one lopdf rebuilt by scanning. An object stream is a Flate segment like any other, so
//!   what it holds is searched decoded.
//! - **Structure, explicitly:** form fields (values, defaults, rich text, inherited ones) and
//!   their appearances, actions and JavaScript wherever they are, optional content, pages and
//!   references to pages that aren't in the page tree.
//! - **Outside readers** (`pdftotext`, Ghostscript's `txtwrite`, which draws form fields,
//!   `pdfinfo -js` and `pdfimages`), for the opt-in `cross_check` tests.

// lopdf's page list, of files LimarePDF saved (clippy.toml).
#![allow(clippy::disallowed_methods)]

use limarepdf_core::Pdf;
use lopdf::content::Content;
use lopdf::xref::XrefEntry;
use lopdf::{Dictionary, Document, EncryptionState, LoadOptions, Object, ObjectId, Stream};
use std::cell::Cell;
use std::collections::HashSet;

/// Actions that run something, send data or open other files by themselves (as
/// `sanitise.rs` lists them).
const ACTIVE: [&[u8]; 6] = [
    b"JavaScript",
    b"Launch",
    b"SubmitForm",
    b"ImportData",
    b"Rendition",
    b"GoToE",
];

/// Deepest nesting of direct objects followed.
const MAX_DEPTH: usize = 64;

/// With `SAVED_DUMP=<folder>`, each file checked is written there too, as `<test>-<n>.pdf`
/// (n from 0 in each test), so that two builds' saved files can be compared one by one.
fn dump(bytes: &[u8]) {
    thread_local!(static N: Cell<usize> = const { Cell::new(0) });
    let Some(dir) = std::env::var_os("SAVED_DUMP") else {
        return;
    };
    let n = N.get();
    N.set(n + 1);
    let test = std::thread::current()
        .name()
        .unwrap_or("main")
        .replace("::", "-");
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir).expect("SAVED_DUMP's folder can be made");
    std::fs::write(dir.join(format!("{test}-{n}.pdf")), bytes).expect("SAVED_DUMP is written");
}

pub struct Saved {
    pub bytes: Vec<u8>,
    /// The file as its cross-reference table gives it.
    pub doc: Document,
    /// Every `stream` segment in the file, decoded, with its byte offset.
    segments: Vec<(usize, Vec<u8>)>,
    /// The strings each segment that reads as content shows, with its byte offset.
    shown: Vec<(usize, Vec<Vec<u8>>)>,
    /// Segments whose filters the checker doesn't decode (pictures), with their offsets and
    /// filters: what a marker search can't see into. In a password-protected file, the
    /// encrypted ones too ("encrypted"), whose data is searched decrypted.
    pub opaque: Vec<(usize, String)>,
    /// For a password-protected file ([`Saved::protected`]): each segment that doesn't
    /// decode as it is, decrypted with the file's key and decoded, with its byte offset.
    /// Empty for a file that isn't protected.
    decrypted: Vec<(usize, Vec<u8>)>,
    /// The strings each decrypted segment that reads as content shows.
    decrypted_shown: Vec<(usize, Vec<Vec<u8>>)>,
}

impl Saved {
    /// `p` saved, as [`Pdf::save`] writes it.
    pub fn of(p: &mut Pdf) -> Self {
        Self::new(p.to_bytes().unwrap())
    }

    pub fn new(bytes: Vec<u8>) -> Self {
        dump(&bytes);
        check_xref(&bytes, None);
        let doc = Document::load_mem(&bytes).expect("the saved file loads");
        let (segments, opaque) = segments(&bytes);
        let shown = shown(&segments);
        Self {
            bytes,
            doc,
            segments,
            shown,
            opaque,
            decrypted: Vec::new(),
            decrypted_shown: Vec::new(),
        }
    }

    /// A password-protected file, read with `password` (`None` for one that opens without
    /// a password). What anyone finds in it without the password is its raw bytes and the
    /// segments that decode as they are ([`Saved::places_in_the_clear`]); [`Saved::places`]
    /// adds what it holds decrypted: each segment that doesn't decode as it is, decrypted
    /// with the file's key under the object number its `obj` line gives, and every object
    /// as the password reads it. A Flate segment that decodes neither way is a failure, as
    /// in [`Saved::new`]; so is a cross-reference entry its object stream, decrypted, doesn't
    /// hold.
    pub fn protected(bytes: Vec<u8>, password: Option<&str>) -> Self {
        dump(&bytes);
        let options = password.map_or_else(LoadOptions::default, LoadOptions::with_password);
        let doc = Document::load_mem_with_options(&bytes, options)
            .expect("the saved file loads with its password");
        let state = (doc.encryption_state.clone()).expect("the saved file is password-protected");
        check_xref(&bytes, Some(&state));
        let (segments, opaque, decrypted) = protected_segments(&bytes, &state);
        let decrypted_shown = shown(&decrypted);
        let shown = shown(&segments);
        Self {
            bytes,
            doc,
            segments,
            shown,
            opaque,
            decrypted,
            decrypted_shown,
        }
    }

    /// Every place `needle` is in the file: in its raw bytes, in a decoded stream segment, in a
    /// string the segment shows as content, the same in a decrypted segment of a protected
    /// file, or in a string or a name of an object (escapes undone; a protected file's as its
    /// password reads them).
    pub fn places(&self, needle: &str) -> Vec<String> {
        let forms = forms(needle);
        let mut out = self.places_in_the_clear(needle);
        for (at, data) in &self.decrypted {
            if forms.iter().any(|f| contains(data, f)) {
                out.push(format!("stream at {at}, decrypted and decoded"));
            }
        }
        for (at, strings) in &self.decrypted_shown {
            if strings.iter().any(|s| forms.iter().any(|f| contains(s, f))) {
                out.push(format!(
                    "stream at {at}, decrypted, a string in its content"
                ));
            }
        }
        for (id, o) in &self.doc.objects {
            let mut hit = false;
            each_string(o, 0, &mut |s| hit |= forms.iter().any(|f| contains(s, f)));
            if hit {
                out.push(format!("a string in object {} {}", id.0, id.1));
            }
            // Names and keys as read (`#xx` undone), which the raw bytes may not hold as such.
            let mut hit = false;
            each_name(o, 0, &mut |n| hit |= forms.iter().any(|f| contains(n, f)));
            if hit {
                out.push(format!("a name in object {} {}", id.0, id.1));
            }
        }
        out
    }

    /// The places of [`Saved::places`] where anyone finds `needle` without a protected
    /// file's password: its raw bytes, the segments that decode as they are, and the strings
    /// those show. In a file that isn't protected, every place but objects' escaped strings
    /// and names.
    pub fn places_in_the_clear(&self, needle: &str) -> Vec<String> {
        let forms = forms(needle);
        let mut out = Vec::new();
        for f in &forms {
            for at in find_all(&self.bytes, f) {
                out.push(format!("raw bytes at {at}"));
            }
        }
        for (at, data) in &self.segments {
            if forms.iter().any(|f| contains(data, f)) {
                out.push(format!("stream at {at}, decoded"));
            }
        }
        for (at, strings) in &self.shown {
            if strings.iter().any(|s| forms.iter().any(|f| contains(s, f))) {
                out.push(format!("stream at {at}, a string in its content"));
            }
        }
        out
    }

    /// Panics, listing every place, when any of `needles` can be found in a protected file
    /// without its password ([`Saved::places_in_the_clear`]).
    pub fn assert_not_in_the_clear(&self, needles: &[&str]) {
        let found: Vec<String> = (needles.iter())
            .flat_map(|n| {
                (self.places_in_the_clear(n).into_iter()).map(move |p| format!("{n}: {p}"))
            })
            .collect();
        assert!(
            found.is_empty(),
            "readable without the password:\n{}",
            found.join("\n")
        );
    }

    /// Object `id` as the file writes it at its newest cross-reference entry, up to its
    /// `endobj`: raw, so encrypted in a protected file unless exempt. `None` for an object
    /// packed in an object stream, or one the file doesn't list.
    pub fn raw_object(&self, id: ObjectId) -> Option<&[u8]> {
        match self.doc.reference_table.get(id.0)? {
            XrefEntry::Normal { offset, .. } => {
                let at = *offset as usize;
                let end = find_from(&self.bytes, b"endobj", at)?;
                Some(&self.bytes[at..end])
            }
            _ => None,
        }
    }

    /// Panics, listing every place, when any of `needles` is still in the file.
    pub fn assert_gone(&self, needles: &[&str]) {
        let found: Vec<String> = needles
            .iter()
            .flat_map(|n| self.places(n).into_iter().map(move |p| format!("{n}: {p}")))
            .collect();
        assert!(
            found.is_empty(),
            "still in the saved file:\n{}",
            found.join("\n")
        );
    }

    /// Panics when any of `needles` is no longer in the file (the controls).
    pub fn assert_kept(&self, needles: &[&str]) {
        for n in needles {
            assert!(
                !self.places(n).is_empty(),
                "{n} is gone from the saved file"
            );
        }
    }

    /// Every form field node (terminal or not, in the order of the field tree), with what it
    /// holds.
    pub fn fields(&self) -> Vec<FieldState> {
        let mut out = Vec::new();
        let fields = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"AcroForm").ok())
            .and_then(|o| self.dict(o))
            .and_then(|f| f.get(b"Fields").ok())
            .and_then(|o| self.doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_array().ok().cloned())
            .unwrap_or_default();
        let mut seen = HashSet::new();
        for f in &fields {
            if let Ok(id) = f.as_reference() {
                self.walk_field(id, "", &mut seen, &mut out, 0);
            }
        }
        out
    }

    fn walk_field(
        &self,
        id: ObjectId,
        parent: &str,
        seen: &mut HashSet<ObjectId>,
        out: &mut Vec<FieldState>,
        depth: usize,
    ) {
        assert!(
            depth < MAX_DEPTH,
            "the field tree is deeper than the checker follows"
        );
        if !seen.insert(id) {
            return;
        }
        let Ok(d) = self.doc.get_dictionary(id) else {
            return;
        };
        let name = match d.get(b"T").ok().and_then(|o| o.as_str().ok()) {
            Some(t) if parent.is_empty() => String::from_utf8_lossy(t).into_owned(),
            Some(t) => format!("{parent}.{}", String::from_utf8_lossy(t)),
            None => parent.to_string(),
        };
        let mut state = FieldState {
            name: name.clone(),
            values: Vec::new(),
            appearance: String::new(),
        };
        for k in [&b"V"[..], b"DV", b"RV", b"I"] {
            if let Ok(v) = d.get(k) {
                let v = self.doc.dereference(v).map_or(v, |(_, o)| o);
                // A button's Off is no value.
                if v.as_name().ok() != Some(b"Off") {
                    state
                        .values
                        .push(format!("/{} {v:?}", String::from_utf8_lossy(k)));
                }
            }
        }
        let kids: Vec<ObjectId> = d
            .get(b"Kids")
            .ok()
            .and_then(|o| self.doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_array().ok())
            .map(|a| a.iter().filter_map(|k| k.as_reference().ok()).collect())
            .unwrap_or_default();
        let mut widgets: Vec<ObjectId> = kids
            .iter()
            .copied()
            .filter(|k| {
                self.doc
                    .get_dictionary(*k)
                    .is_ok_and(|k| !k.has(b"T") && k.has(b"Rect"))
            })
            .collect();
        if d.has(b"Rect") {
            widgets.push(id);
        }
        for w in widgets {
            if let Ok(w) = self.doc.get_dictionary(w) {
                if let Some(state_name) = w.get(b"AS").ok().and_then(|o| o.as_name().ok()) {
                    if state_name != b"Off" {
                        state
                            .values
                            .push(format!("/AS {}", String::from_utf8_lossy(state_name)));
                    }
                }
                let ap = w.get(b"AP").ok().and_then(|o| self.dict(o));
                for (_, o) in ap.iter().flat_map(|ap| ap.iter()) {
                    self.each_stream(o, &mut |s| {
                        state
                            .appearance
                            .push_str(&String::from_utf8_lossy(&decoded(s)));
                    });
                }
            }
        }
        out.push(state);
        for k in kids {
            if self
                .doc
                .get_dictionary(k)
                .is_ok_and(|k| k.has(b"T") || !k.has(b"Rect"))
            {
                self.walk_field(k, &name, seen, out, depth + 1);
            }
        }
    }

    /// Every action that runs something by itself, every `/JS` and every set of additional
    /// actions (`/AA`), anywhere in the file, direct or not; and the document's JavaScript.
    pub fn actions(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (id, o) in &self.doc.objects {
            let at = format!("object {} {}", id.0, id.1);
            each_dict(o, &at, 0, &mut |path, d| {
                // The kind as a reader finds it: also a name stored apart (`/S 9 0 R`).
                let s = (d.get(b"S").ok())
                    .and_then(|o| self.doc.dereference(o).ok())
                    .and_then(|(_, o)| o.as_name().ok())
                    .unwrap_or(b"");
                if ACTIVE.contains(&s) {
                    out.push(format!("{path}: /S /{}", String::from_utf8_lossy(s)));
                } else if d.has(b"JS") {
                    out.push(format!("{path}: /JS"));
                }
                if d.has(b"AA") {
                    out.push(format!("{path}: /AA"));
                }
            });
        }
        let js = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"Names").ok())
            .and_then(|o| self.dict(o))
            .is_some_and(|n| n.has(b"JavaScript"));
        if js {
            out.push("the catalog's /Names /JavaScript".into());
        }
        out
    }

    /// Everything that holds or lists an attached file, anywhere in the file, direct or not:
    /// a file specification holding a file (`/EF`, `/RF`), an embedded file's data, files
    /// associated with something (`/AF`) and a file attachment; and the catalog's list of
    /// attached files and its collection.
    pub fn attached_files(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (id, o) in &self.doc.objects {
            let at = format!("object {} {}", id.0, id.1);
            each_dict(o, &at, 0, &mut |path, d| {
                for key in ["EF", "RF", "AF"] {
                    if d.has(key.as_bytes()) {
                        out.push(format!("{path}: /{key}"));
                    }
                }
                let name = |key: &[u8]| {
                    let o = self.doc.dereference(d.get(key).ok()?).ok()?.1;
                    o.as_name().ok()
                };
                if name(b"Type") == Some(b"EmbeddedFile") {
                    out.push(format!("{path}: an embedded file"));
                }
                if name(b"Subtype") == Some(b"FileAttachment") {
                    out.push(format!("{path}: a file attachment"));
                }
            });
        }
        let catalog = self.doc.catalog().ok();
        let names = (catalog.and_then(|c| c.get(b"Names").ok())).and_then(|o| self.dict(o));
        if names.is_some_and(|n| n.has(b"EmbeddedFiles")) {
            out.push("the catalog's /Names /EmbeddedFiles".into());
        }
        if catalog.is_some_and(|c| c.has(b"Collection")) {
            out.push("the catalog's /Collection".into());
        }
        out
    }

    /// Streams and annotations in a layer (optional content group) that isn't in the layer
    /// list or is switched off, and resources naming such layers.
    pub fn hidden_layer_users(&self) -> Vec<String> {
        let props = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"OCProperties").ok())
            .and_then(|o| self.dict(o));
        let refs = |o: Option<&Object>| -> HashSet<ObjectId> {
            o.and_then(|o| self.doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_array().ok())
                .map(|a| a.iter().filter_map(|x| x.as_reference().ok()).collect())
                .unwrap_or_default()
        };
        let listed = refs(props.and_then(|p| p.get(b"OCGs").ok()));
        let d = props
            .and_then(|p| p.get(b"D").ok())
            .and_then(|o| self.dict(o));
        let off = refs(d.and_then(|d| d.get(b"OFF").ok()));
        let base_off = d
            .and_then(|d| d.get(b"BaseState").ok())
            .and_then(|o| o.as_name().ok())
            == Some(b"OFF");
        let on = refs(d.and_then(|d| d.get(b"ON").ok()));
        let hidden = |id: &ObjectId| {
            let is_group = self
                .doc
                .get_dictionary(*id)
                .is_ok_and(|g| g.get(b"Type").and_then(|o| o.as_name()).ok() == Some(b"OCG"));
            is_group && (!listed.contains(id) || off.contains(id) || (base_off && !on.contains(id)))
        };
        let mut out = Vec::new();
        for (id, o) in &self.doc.objects {
            let at = format!("object {} {}", id.0, id.1);
            each_dict(o, &at, 0, &mut |path, d| {
                for (k, v) in d.iter() {
                    let named = match v {
                        Object::Reference(r) => vec![*r],
                        Object::Dictionary(m) => m
                            .get(b"OCGs")
                            .map(|g| match g {
                                Object::Reference(r) => vec![*r],
                                Object::Array(a) => {
                                    a.iter().filter_map(|x| x.as_reference().ok()).collect()
                                }
                                _ => Vec::new(),
                            })
                            .unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    if named.iter().any(hidden) {
                        out.push(format!("{path} /{}", String::from_utf8_lossy(k)));
                    }
                }
            });
        }
        out
    }

    /// Page objects that aren't in the page tree, and references to them or to objects the
    /// file doesn't have.
    pub fn stray_pages(&self) -> Vec<String> {
        let pages: HashSet<ObjectId> = self.doc.get_pages().into_values().collect();
        let mut out = Vec::new();
        for (id, o) in &self.doc.objects {
            let is_page = o
                .as_dict()
                .is_ok_and(|d| d.get(b"Type").and_then(|t| t.as_name()).ok() == Some(b"Page"));
            if is_page && !pages.contains(id) {
                out.push(format!(
                    "page object {} {} is not in the page tree",
                    id.0, id.1
                ));
            }
            let mut missing = Vec::new();
            each_reference(o, 0, &mut |r| {
                if !self.doc.objects.contains_key(&r) {
                    missing.push(r);
                }
            });
            for r in missing {
                out.push(format!(
                    "object {} {} refers to {} {}, which isn't in the file",
                    id.0, id.1, r.0, r.1
                ));
            }
        }
        out
    }

    /// The objects nothing reachable from the trailer refers to (the cross-reference stream
    /// and object streams aside, which lopdf keeps once it has read them).
    pub fn unreachable(&self) -> Vec<ObjectId> {
        let mut seen = HashSet::new();
        let mut todo: Vec<ObjectId> = Vec::new();
        each_reference(&Object::Dictionary(self.doc.trailer.clone()), 0, &mut |r| {
            todo.push(r)
        });
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(o) = self.doc.objects.get(&id) {
                each_reference(o, 0, &mut |r| todo.push(r));
            }
        }
        let xref = |o: &Object| {
            o.as_stream().is_ok_and(|s| {
                matches!(
                    s.dict.get(b"Type").and_then(|t| t.as_name()),
                    Ok(b"XRef" | b"ObjStm")
                )
            })
        };
        let mut out: Vec<ObjectId> = self
            .doc
            .objects
            .iter()
            .filter(|(id, o)| !seen.contains(id) && !xref(o))
            .map(|(id, _)| *id)
            .collect();
        out.sort();
        out
    }

    /// The bookmark titles, in order, each with whether it has a destination or action.
    pub fn bookmarks(&self) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        let first = self
            .doc
            .catalog()
            .ok()
            .and_then(|c| c.get(b"Outlines").ok())
            .and_then(|o| self.dict(o))
            .and_then(|d| d.get(b"First").ok())
            .and_then(|o| o.as_reference().ok());
        let mut todo: Vec<ObjectId> = first.into_iter().collect();
        let mut seen = HashSet::new();
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Ok(d) = self.doc.get_dictionary(id) else {
                continue;
            };
            let title = d
                .get(b"Title")
                .ok()
                .and_then(|o| o.as_str().ok())
                .map(|t| String::from_utf8_lossy(t).into_owned())
                .unwrap_or_default();
            out.push((title, d.has(b"Dest") || d.has(b"A")));
            // Children before the next sibling, so the order is the reading order.
            for k in [&b"Next"[..], b"First"] {
                if let Ok(r) = d.get(k).and_then(|o| o.as_reference()) {
                    todo.push(r);
                }
            }
        }
        out
    }

    fn dict<'a>(&'a self, o: &'a Object) -> Option<&'a Dictionary> {
        self.doc.dereference(o).ok()?.1.as_dict().ok()
    }

    /// `f` for each stream `o` is or holds (an appearance dictionary of states), by reference
    /// or direct.
    fn each_stream(&self, o: &Object, f: &mut dyn FnMut(&Stream)) {
        match self.doc.dereference(o).map(|(_, o)| o) {
            Ok(Object::Stream(s)) => f(s),
            Ok(Object::Dictionary(d)) => {
                for (_, v) in d.iter() {
                    if let Ok(Object::Stream(s)) = self.doc.dereference(v).map(|(_, o)| o) {
                        f(s);
                    }
                }
            }
            _ => {}
        }
    }
}

/// A form field node in the saved file.
#[derive(Debug)]
pub struct FieldState {
    pub name: String,
    /// The value entries it holds itself (`/V`, `/DV`, `/RV`, `/I`, and its widgets' `/AS`),
    /// leaving out a button's Off.
    pub values: Vec<String>,
    /// Its widgets' appearance streams, decoded, as text.
    pub appearance: String,
}

/// The ways `needle` can be written in a PDF string: as it is, in hex, and in UTF-16 (big
/// endian, as text strings are), plain and in hex.
fn forms(needle: &str) -> Vec<Vec<u8>> {
    let plain = needle.as_bytes().to_vec();
    let utf16: Vec<u8> = needle
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let hex = |b: &[u8], upper: bool| -> Vec<u8> {
        b.iter()
            .flat_map(|x| {
                if upper {
                    format!("{x:02X}")
                } else {
                    format!("{x:02x}")
                }
                .into_bytes()
            })
            .collect()
    };
    vec![
        hex(&plain, false),
        hex(&plain, true),
        hex(&utf16, false),
        hex(&utf16, true),
        utf16,
        plain,
    ]
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn find_all(hay: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() {
        return Vec::new();
    }
    hay.windows(needle.len())
        .enumerate()
        .filter(|(_, w)| *w == needle)
        .map(|(i, _)| i)
        .collect()
}

fn find_from(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// A stream's data, decoded where lopdf can, else as stored.
fn decoded(s: &Stream) -> Vec<u8> {
    s.decompressed_content()
        .unwrap_or_else(|_| s.content.clone())
}

/// Every `stream` segment in the file by its keywords alone, reachable or not: the data up to
/// the next `endstream` (more than `/Length` says, never less), decoded when its dictionary
/// names only FlateDecode. Segments with other filters are listed as opaque. A segment that
/// says FlateDecode and doesn't decode is a failure: the checker can't see into it.
#[allow(clippy::type_complexity)]
fn segments(b: &[u8]) -> (Vec<(usize, Vec<u8>)>, Vec<(usize, String)>) {
    let mut out = Vec::new();
    let mut opaque = Vec::new();
    for s in raw_segments(b) {
        match s.filters.as_slice() {
            [] => out.push((s.at, s.data.to_vec())),
            ["FlateDecode"] => out.push((s.at, inflate(s.at, s.data))),
            other => opaque.push((s.at, other.join(" "))),
        }
    }
    (out, opaque)
}

/// [`segments`] for a protected file, and the decrypted ones: a segment that decodes as it
/// is, as there; a Flate one that doesn't is listed as opaque ("encrypted"), decrypted with
/// `state` under the object number its `obj` line gives and decoded, a failure when it
/// can't be. An unfiltered one is both: as it is, and decrypted when it decrypts (a
/// cross-reference stream, or metadata left in the clear, doesn't).
#[allow(clippy::type_complexity)]
fn protected_segments(
    b: &[u8],
    state: &EncryptionState,
) -> (
    Vec<(usize, Vec<u8>)>,
    Vec<(usize, String)>,
    Vec<(usize, Vec<u8>)>,
) {
    let (mut clear, mut opaque, mut decrypted) = (Vec::new(), Vec::new(), Vec::new());
    for s in raw_segments(b) {
        match s.filters.as_slice() {
            [] => clear.push((s.at, s.data.to_vec())),
            ["FlateDecode"] => match inflated(s.data) {
                Ok(d) => {
                    clear.push((s.at, d));
                    continue;
                }
                Err(_) => opaque.push((s.at, "encrypted".to_owned())),
            },
            other => {
                opaque.push((s.at, other.join(" ")));
                continue;
            }
        }
        let id = (s.id).unwrap_or_else(|| panic!("the stream at byte {} has no `obj` line", s.at));
        match (decrypt(state, id, s.stored), s.filters.as_slice()) {
            (Some(d), ["FlateDecode"]) => decrypted.push((s.at, inflate(s.at, &d))),
            (Some(d), _) => decrypted.push((s.at, d)),
            (None, ["FlateDecode"]) => {
                panic!(
                    "the stream at byte {} decodes neither as it is nor decrypted",
                    s.at
                )
            }
            (None, _) => {}
        }
    }
    (clear, opaque, decrypted)
}

/// Of a segment's `data` (up to `endstream`), the bytes stored: as many as its dictionary
/// `head` gives as a direct `/Length`, else without the end of line before `endstream`.
fn stored<'a>(head: &str, data: &'a [u8]) -> &'a [u8] {
    let length = head.find("/Length").and_then(|k| {
        let mut words =
            head[k + 7..].split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>');
        let n: usize = words.find(|w| !w.is_empty())?.parse().ok()?;
        // `n 0 R` is a reference, not the length.
        let indirect = words.filter(|w| !w.is_empty()).nth(1) == Some("R");
        (!indirect && n <= data.len()).then_some(n)
    });
    match length {
        Some(n) => &data[..n],
        None => (data.strip_suffix(b"\r\n"))
            .or_else(|| data.strip_suffix(b"\n"))
            .or_else(|| data.strip_suffix(b"\r"))
            .unwrap_or(data),
    }
}

/// `data`, the stored bytes of object `id`'s stream in a protected file, decrypted with the
/// file's key (its default stream filter); `None` when it doesn't decrypt.
fn decrypt(state: &EncryptionState, id: ObjectId, data: &[u8]) -> Option<Vec<u8>> {
    let mut o = Object::Stream(Stream::new(Dictionary::new(), data.to_vec()));
    lopdf::encryption::decrypt_object(state, id, &mut o).ok()?;
    Some(o.as_stream().ok()?.content.clone())
}

/// A `stream` segment of the file, found by its keywords: where `stream` is, the object its
/// `obj` line names, its data, the bytes of it stored ([`stored`]), and the filters its
/// dictionary names.
struct Segment<'a> {
    at: usize,
    id: Option<ObjectId>,
    data: &'a [u8],
    stored: &'a [u8],
    filters: Vec<&'static str>,
}

/// Every `stream` segment in the file by its keywords alone, reachable or not, with the
/// data up to the next `endstream` (more than `/Length` says, never less).
fn raw_segments(b: &[u8]) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(k) = find_from(b, b"stream", i) {
        i = k + 6;
        if k >= 3 && &b[k - 3..k] == b"end" {
            continue;
        }
        let start = match b.get(i..) {
            Some([b'\r', b'\n', ..]) => i + 2,
            Some([b'\n' | b'\r', ..]) => i + 1,
            _ => continue,
        };
        let end = find_from(b, b"endstream", start).unwrap_or(b.len());
        let data = &b[start..end];
        let obj = b[..k].windows(3).rposition(|w| w == b"obj");
        let head = obj.map_or(&b[..k], |p| &b[p..k]);
        let head = String::from_utf8_lossy(head);
        let filters: Vec<&'static str> = [
            "FlateDecode",
            "DCTDecode",
            "JPXDecode",
            "CCITTFaxDecode",
            "JBIG2Decode",
            "LZWDecode",
            "ASCIIHexDecode",
            "ASCII85Decode",
            "RunLengthDecode",
            "Crypt",
        ]
        .into_iter()
        .filter(|f| head.contains(&format!("/{f}")))
        .collect();
        let id = obj.and_then(|p| object_id_before(b, p));
        out.push(Segment {
            at: k,
            id,
            data,
            stored: stored(&head, data),
            filters,
        });
        i = end;
    }
    out
}

/// The object number and generation of the `N G obj` whose `obj` is at byte `obj`.
fn object_id_before(b: &[u8], obj: usize) -> Option<ObjectId> {
    let before = String::from_utf8_lossy(&b[obj.saturating_sub(24)..obj]);
    let mut words = before.split_ascii_whitespace().rev();
    let generation = words.next()?.parse().ok()?;
    let number = words.next()?.parse().ok()?;
    Some((number, generation))
}

/// For each segment that reads as content, the strings it shows, escapes undone: every string
/// operand (inline dictionaries' too), and a `TJ` array's strings joined, as a reader puts them
/// together. A segment that doesn't read as content is left out.
fn shown(segments: &[(usize, Vec<u8>)]) -> Vec<(usize, Vec<Vec<u8>>)> {
    segments
        .iter()
        .filter_map(|(at, data)| {
            let content = Content::decode(data).ok()?;
            let mut strings = Vec::new();
            for op in &content.operations {
                for o in &op.operands {
                    each_string(o, 0, &mut |s| strings.push(s.to_vec()));
                }
                if let ("TJ", Some(Object::Array(a))) = (op.operator.as_str(), op.operands.first())
                {
                    strings.push(
                        a.iter()
                            .filter_map(|x| x.as_str().ok())
                            .flatten()
                            .copied()
                            .collect(),
                    );
                }
            }
            Some((*at, strings))
        })
        .collect()
}

/// The Flate (zlib) segment at byte `at`, decoded to its end with flate2 itself. lopdf gives
/// what decodes up to a fault rather than an error, so it isn't used here. A wrong checksum
/// is read past, as other readers do; data that stops short or is damaged is a failure.
fn inflate(at: usize, z: &[u8]) -> Vec<u8> {
    inflated(z).unwrap_or_else(|why| panic!("the stream at byte {at} {why}"))
}

/// [`inflate`]'s work: the data decoded, or what is wrong with it.
fn inflated(z: &[u8]) -> Result<Vec<u8>, String> {
    use flate2::{Decompress, FlushDecompress, Status};
    if !(z.len() >= 2 && z[0] & 0x0f == 8 && (u16::from(z[0]) << 8 | u16::from(z[1])) % 31 == 0) {
        return Err("has no zlib header".into());
    }
    let body = &z[2..];
    let mut d = Decompress::new(false);
    let mut out = Vec::with_capacity(body.len() * 4 + 1024);
    loop {
        out.reserve(out.len().max(1024));
        let (used, made) = (d.total_in(), d.total_out());
        let status = d
            .decompress_vec(&body[used as usize..], &mut out, FlushDecompress::None)
            .map_err(|e| format!("doesn't decode: {e}"))?;
        if status == Status::StreamEnd {
            return Ok(out);
        }
        if d.total_in() == used && d.total_out() == made {
            return Err("stops short".into());
        }
    }
}

/// Check the file's last cross-reference section, a table or an uncompressed stream:
/// `startxref` points at it, and every entry in use points at its object's `N G obj`. Then
/// lopdf read the file by it, not by a scan. A protected file's object streams are
/// decrypted with `state` to be read.
fn check_xref(b: &[u8], state: Option<&EncryptionState>) {
    let s = b
        .windows(9)
        .rposition(|w| w == b"startxref")
        .expect("the file has startxref");
    let num = |at: usize| -> (usize, usize) {
        let mut i = at;
        while b[i].is_ascii_whitespace() {
            i += 1;
        }
        let j = i + b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        (std::str::from_utf8(&b[i..j]).unwrap().parse().unwrap(), j)
    };
    let points_at = |offset: usize, n: usize, gen: usize| {
        let head = format!("{n} {gen} obj");
        assert!(
            b[offset..].starts_with(head.as_bytes()),
            "the cross-reference entry for {head} points elsewhere"
        );
    };
    let (at, _) = num(s + 9);
    if !b[at..].starts_with(b"xref") {
        // A cross-reference stream, as lopdf writes it: no filter, `/W`, `/Index`.
        let (n, j) = num(at);
        let (gen, _) = num(j);
        points_at(at, n, gen);
        let data = find_from(b, b"stream", at).expect("the cross-reference stream's data");
        let dict = String::from_utf8_lossy(&b[at..data]);
        assert!(
            !dict.contains("/Filter"),
            "the checker reads only uncompressed cross-reference streams"
        );
        let ints = |key: &str| -> Vec<usize> {
            let from = dict.find(key).unwrap_or_else(|| panic!("no {key}")) + key.len();
            let open = from + dict[from..].find('[').unwrap();
            let close = open + dict[open..].find(']').unwrap();
            dict[open + 1..close]
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect()
        };
        let w = ints("/W");
        let index = ints("/Index");
        let mut i = data + 6;
        i += if b[i] == b'\r' { 2 } else { 1 };
        let field = |at: usize, len: usize| -> usize {
            b[at..at + len]
                .iter()
                .fold(0, |v, &x| (v << 8) | usize::from(x))
        };
        let mut offsets = std::collections::HashMap::new();
        // Objects in object streams: their number, the stream's and their place in it.
        let mut packed = Vec::new();
        for pair in index.chunks(2) {
            for k in 0..pair[1] {
                let kind = if w[0] == 0 { 1 } else { field(i, w[0]) };
                let offset = field(i + w[0], w[1]);
                let gen = field(i + w[0] + w[1], w[2]);
                match kind {
                    1 => {
                        points_at(offset, pair[0] + k, gen);
                        offsets.insert(pair[0] + k, (offset, gen));
                    }
                    2 => packed.push((pair[0] + k, offset, gen)),
                    _ => {}
                }
                i += w.iter().sum::<usize>();
            }
        }
        for (n, container, place) in packed {
            let (at, gen) = *offsets
                .get(&container)
                .unwrap_or_else(|| panic!("object {n}'s object stream {container} isn't listed"));
            let decrypt_with = state.map(|s| (s, (container as u32, gen as u16)));
            check_packed(b, at, n, place, decrypt_with);
        }
        return;
    }
    let mut i = at + 4;
    loop {
        while b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b[i..].starts_with(b"trailer") {
            break;
        }
        let (first, j) = num(i);
        let (count, j) = num(j);
        i = j;
        while b[i] != b'\n' {
            i += 1;
        }
        i += 1;
        for n in 0..count {
            let e = &b[i..i + 20];
            if e[17] == b'n' {
                let offset: usize = std::str::from_utf8(&e[..10]).unwrap().parse().unwrap();
                let gen: usize = std::str::from_utf8(&e[11..16]).unwrap().parse().unwrap();
                points_at(offset, first + n, gen);
            }
            i += 20;
        }
    }
}

/// Check that the object stream at byte `at` holds object `n` in place `place`: its
/// dictionary says `/Type /ObjStm`, and its header (`/First` bytes of number pairs, Flate
/// decoded when it says so, decrypted first with the key and object number given for a
/// protected file) names `n` there.
fn check_packed(
    b: &[u8],
    at: usize,
    n: usize,
    place: usize,
    decrypt_with: Option<(&EncryptionState, ObjectId)>,
) {
    let data = find_from(b, b"stream", at).expect("the object stream's data");
    let dict = String::from_utf8_lossy(&b[at..data]).into_owned();
    assert!(
        dict.contains("/ObjStm"),
        "object {n} is listed in object {at}'s place, which isn't an object stream"
    );
    let start = match b.get(data + 6..) {
        Some([b'\r', b'\n', ..]) => data + 8,
        _ => data + 7,
    };
    let end = find_from(b, b"endstream", start).expect("the object stream's end");
    let body = match decrypt_with {
        // Encrypted as a whole, with the object stream's own key.
        Some((state, id)) => decrypt(state, id, stored(&dict, &b[start..end]))
            .unwrap_or_else(|| panic!("object {n}'s object stream doesn't decrypt")),
        None => b[start..end].to_vec(),
    };
    let body = if dict.contains("/FlateDecode") {
        inflate(at, &body)
    } else {
        body
    };
    let first = dict.find("/First").expect("the object stream's /First") + 6;
    let first: usize = dict[first..]
        .split(|c: char| !c.is_ascii_digit())
        .find(|s| !s.is_empty())
        .unwrap()
        .parse()
        .unwrap();
    let header: Vec<usize> = String::from_utf8_lossy(&body[..first])
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    assert_eq!(
        header.get(place * 2),
        Some(&n),
        "object {n} isn't in place {place} of its object stream"
    );
}

/// `f` for every string in `o`, direct values included.
fn each_string(o: &Object, depth: usize, f: &mut dyn FnMut(&[u8])) {
    assert!(
        depth < MAX_DEPTH,
        "objects nest deeper than the checker follows"
    );
    match o {
        Object::String(s, _) => f(s),
        Object::Array(a) => a.iter().for_each(|x| each_string(x, depth + 1, f)),
        Object::Dictionary(d) => d.iter().for_each(|(_, v)| each_string(v, depth + 1, f)),
        Object::Stream(s) => s
            .dict
            .iter()
            .for_each(|(_, v)| each_string(v, depth + 1, f)),
        _ => {}
    }
}

/// `f` for every name in `o`, dictionary keys included, as lopdf read it (`#xx` undone).
fn each_name(o: &Object, depth: usize, f: &mut dyn FnMut(&[u8])) {
    assert!(
        depth < MAX_DEPTH,
        "objects nest deeper than the checker follows"
    );
    let dict = |d: &Dictionary, f: &mut dyn FnMut(&[u8])| {
        for (k, v) in d.iter() {
            f(k);
            each_name(v, depth + 1, f);
        }
    };
    match o {
        Object::Name(n) => f(n),
        Object::Array(a) => a.iter().for_each(|x| each_name(x, depth + 1, f)),
        Object::Dictionary(d) => dict(d, f),
        Object::Stream(s) => dict(&s.dict, f),
        _ => {}
    }
}

/// `f` for every reference in `o`.
fn each_reference(o: &Object, depth: usize, f: &mut dyn FnMut(ObjectId)) {
    assert!(
        depth < MAX_DEPTH,
        "objects nest deeper than the checker follows"
    );
    match o {
        Object::Reference(r) => f(*r),
        Object::Array(a) => a.iter().for_each(|x| each_reference(x, depth + 1, f)),
        Object::Dictionary(d) => d.iter().for_each(|(_, v)| each_reference(v, depth + 1, f)),
        Object::Stream(s) => s
            .dict
            .iter()
            .for_each(|(_, v)| each_reference(v, depth + 1, f)),
        _ => {}
    }
}

/// `f` for every dictionary in `o` (a stream's included), direct ones inside it too, with a
/// path to it.
fn each_dict(o: &Object, path: &str, depth: usize, f: &mut dyn FnMut(&str, &Dictionary)) {
    assert!(
        depth < MAX_DEPTH,
        "objects nest deeper than the checker follows"
    );
    let d = match o {
        Object::Dictionary(d) => d,
        Object::Stream(s) => &s.dict,
        Object::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                each_dict(x, &format!("{path} [{i}]"), depth + 1, f);
            }
            return;
        }
        _ => return,
    };
    f(path, d);
    for (k, v) in d.iter() {
        let p = format!("{path} /{}", String::from_utf8_lossy(k));
        each_dict(v, &p, depth + 1, f);
    }
}

/// Outside readers, for the opt-in `cross_check` tests.
pub mod tools {
    use super::super::tool::{self, Scratch};
    use std::process::Command;

    /// The standard output of `tool` run on `bytes` written to a file; `{}` in `args` is the
    /// file's path.
    pub fn run(tool: &str, args: &[&str], bytes: &[u8]) -> String {
        run_with_files(tool, args, bytes).0
    }

    /// As [`run`], with the files `tool` wrote beside the input (`{dir}` in `args` is their
    /// folder): (name, contents), by name. The folder is the call's own ([`Scratch`]), and
    /// `tool` has [`tool::TIMEOUT`] to finish.
    #[allow(clippy::type_complexity)]
    fn run_with_files(tool: &str, args: &[&str], bytes: &[u8]) -> (String, Vec<(String, Vec<u8>)>) {
        let dir = Scratch::new("saved");
        let path = dir.join("saved.pdf");
        std::fs::write(&path, bytes).unwrap();
        let p = path.to_str().unwrap();
        let d = dir.path().to_str().unwrap();
        let args: Vec<String> = args
            .iter()
            .map(|a| a.replace("{dir}", d).replace("{}", p))
            .collect();
        let out = tool::output(Command::new(tool).args(&args))
            .unwrap_or_else(|e| panic!("{tool} installed: {e}"));
        let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|f| *f != path)
            .map(|f| {
                let name = f.file_name().unwrap().to_string_lossy().into_owned();
                (name, std::fs::read(&f).unwrap())
            })
            .collect();
        files.sort();
        assert!(
            out.status.success(),
            "{tool} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        (String::from_utf8_lossy(&out.stdout).into_owned(), files)
    }

    /// The pictures poppler finds on page `page` (1-based), soft masks included, as PNG
    /// files, in the order `pdfimages -list` gives them.
    pub fn pdfimages(bytes: &[u8], page: usize) -> Vec<Vec<u8>> {
        let page = page.to_string();
        let args = ["-png", "-f", &page, "-l", &page, "{}", "{dir}/img"];
        run_with_files("pdfimages", &args, bytes)
            .1
            .into_iter()
            .map(|(_, data)| data)
            .collect()
    }

    /// The files poppler's `pdfdetach` finds attached to `bytes`: what `-list` says, and each
    /// as `-saveall` saves it, (name, contents) by name.
    #[allow(clippy::type_complexity)]
    pub fn pdfdetach(bytes: &[u8]) -> (String, Vec<(String, Vec<u8>)>) {
        let list = run("pdfdetach", &["-list", "{}"], bytes);
        let args = ["-saveall", "-o", "{dir}", "{}"];
        (list, run_with_files("pdfdetach", &args, bytes).1)
    }

    /// The first page as poppler draws it, at 72 dpi.
    pub fn pdftoppm(bytes: &[u8]) -> super::super::compare::Image {
        pdftoppm_page(bytes, 1)
    }

    /// Page `page` (1-based) as poppler draws it, at 72 dpi.
    pub fn pdftoppm_page(bytes: &[u8], page: usize) -> super::super::compare::Image {
        pdftoppm_page_at(bytes, page, 72)
    }

    /// Page `page` (1-based) as poppler draws it, at `dpi`.
    pub fn pdftoppm_page_at(bytes: &[u8], page: usize, dpi: u32) -> super::super::compare::Image {
        let (page, dpi) = (page.to_string(), dpi.to_string());
        let args = [
            "-r",
            &dpi,
            "-f",
            &page,
            "-l",
            &page,
            "-singlefile",
            "-png",
            "{}",
            "{dir}/page",
        ];
        let (_, files) = run_with_files("pdftoppm", &args, bytes);
        let png = image::load_from_memory(&files[0].1).unwrap().to_rgb8();
        super::super::compare::Image {
            width: png.width() as usize,
            height: png.height() as usize,
            rgb: png.into_raw(),
        }
    }

    /// The page text as poppler reads it.
    pub fn pdftotext(bytes: &[u8]) -> String {
        run("pdftotext", &["{}", "-"], bytes)
    }

    /// The text Ghostscript draws, form fields and annotations included.
    pub fn gs_text(bytes: &[u8]) -> String {
        run(
            "gs",
            &[
                "-q",
                "-dNOPAUSE",
                "-dBATCH",
                "-dSAFER",
                "-sDEVICE=txtwrite",
                "-sOutputFile=-",
                "{}",
            ],
            bytes,
        )
    }

    /// The JavaScript poppler finds in the document.
    pub fn pdfinfo_js(bytes: &[u8]) -> String {
        run("pdfinfo", &["-js", "{}"], bytes)
    }

    /// qpdf's reading of the form (`qpdf --json`): each field's full name, type and value, and
    /// the page its widget is on.
    pub fn qpdf_fields(bytes: &[u8]) -> Vec<(String, String, String, i64)> {
        let out = run("qpdf", &["--json=2", "--json-key=acroform", "{}"], bytes);
        let json: serde_json::Value = serde_json::from_str(&out).unwrap();
        let form = &json["acroform"];
        assert_eq!(form["hasacroform"], serde_json::Value::Bool(true), "{out}");
        let fields = form["fields"].as_array().unwrap();
        (fields.iter())
            .map(|f| {
                let page = f["pageposfrom1"].as_i64().unwrap();
                let (name, kind) = (qpdf_text(&f["fullname"]), qpdf_text(&f["fieldtype"]));
                (name, kind, qpdf_text(&f["value"]), page)
            })
            .collect()
    }

    /// A PDF object as qpdf's JSON writes it, as text: a text string after "u:", a name with
    /// its slash, anything else as JSON.
    pub fn qpdf_text(v: &serde_json::Value) -> String {
        match v {
            serde_json::Value::String(s) => s.strip_prefix("u:").unwrap_or(s).to_string(),
            v => v.to_string(),
        }
    }
}
