//! The appended-revision writer: saves edits as a revision appended to the file as it was
//! opened. Every earlier byte stays as it was, so earlier signatures still cover exactly
//! what their signers signed, and checkers can list what changed since. Signing uses it;
//! see docs/signatures-in-depth.md.
//!
//! Each object of the edited document is compared with the opened file, and only those
//! that differ are written. Losing an edit is the risk, so the result is read back twice
//! before it is handed out: LimarePDF's strict reader of cross-reference sections checks the new
//! revision, and lopdf's reading of the whole result must give every edited object, and
//! the trailer's entries, as they are in memory. Anything else and nothing is written.

use crate::{sig_changes, Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::{Dictionary, Document, IncrementalDocument, Object, ObjectId};
use std::collections::{BTreeMap, HashMap, HashSet};

/// A file with a revision appended.
pub(crate) struct Appended {
    pub bytes: Vec<u8>,
    /// Where each object written in the new revision starts.
    pub offsets: HashMap<ObjectId, usize>,
}

/// Entries of the trailer carried into the new revision. The rest are written afresh
/// (`/Prev`, `/Size`, a cross-reference stream's own entries) or left out (a hybrid
/// file's `/XRefStm`, which belongs to the section it was in).
const TRAILER_KEYS: [&[u8]; 3] = [b"Root", b"Info", b"ID"];

/// [`append_revision_with`] for a file that opens without a password.
#[cfg(test)]
pub(crate) fn append_revision(original: &[u8], edited: &Document) -> Result<Appended> {
    append_revision_with(original, edited, None)
}

/// `original` (the file as it was opened, read with `password` when it is encrypted) with
/// a revision appended holding every object of `edited` that differs from it, and
/// `edited`'s trailer. Objects the edits deleted are written as `null` when something still
/// refers to them, so they read as gone. A change to the trailer alone appends a revision
/// with no objects. When nothing differs, nothing is appended: the result is `original`
/// with no offsets.
///
/// An encrypted file keeps its protection: lopdf encrypts the new revision with the file's
/// own key and names its encryption dictionary in the new trailer, and a signature's
/// `/Contents` is left as written, as the standard has it (ISO 32000-1, 7.6.2). Its strings
/// are written in hexadecimal, as in a whole encrypted save (`fix_encrypted`). The file
/// identifier, which its keys are made from, and its encryption dictionary can't change.
pub(crate) fn append_revision_with(
    original: &[u8],
    edited: &Document,
    password: Option<&str>,
) -> Result<Appended> {
    let opened = open_base(original, password)?;
    let problem = base_problem(original, &opened);
    let base = opened.doc;
    // lopdf keeps the encryption dictionary in the trailer only when it couldn't decrypt.
    if base.trailer.has(b"Encrypt") {
        bail!("the document is encrypted, and LimarePDF needs its password to add to it");
    }
    let encryption = base.encryption_state.as_ref();
    if encryption.is_some() && first_id(&edited.trailer) != first_id(&base.trailer) {
        bail!("the file identifier changed, and an encrypted file's keys are made from it");
    }
    let startxref = base.xref_start;
    if !edited.trailer.has(b"Root") {
        bail!("the document has no catalog");
    }

    let mut changed: BTreeMap<ObjectId, Object> = BTreeMap::new();
    for (id, obj) in &edited.objects {
        if is_machinery(obj) {
            continue;
        }
        if !base
            .objects
            .get(id)
            .is_some_and(|old| same_stored(old, obj))
        {
            changed.insert(*id, obj.clone());
        }
    }
    let used = referenced(edited);
    let nulled: Vec<ObjectId> = base
        .objects
        .iter()
        .filter(|(id, o)| {
            // An object an earlier save already wrote as `null` stays that way.
            !edited.objects.contains_key(id)
                && used.contains(id)
                && !is_machinery(o)
                && !matches!(o, Object::Null)
        })
        .map(|(id, _)| *id)
        .collect();
    for id in &nulled {
        changed.insert(*id, Object::Null);
    }
    // Removing the document information, say, changes the trailer alone.
    let trailer_changed = TRAILER_KEYS
        .iter()
        .any(|k| !same_entry(&edited.trailer, &base.trailer, k));
    if changed.is_empty() && !trailer_changed {
        return Ok(Appended {
            bytes: original.to_vec(),
            offsets: HashMap::new(),
        });
    }
    if let Some(why) = problem {
        bail!("{why}");
    }
    if let Some(state) = encryption {
        if state
            .encrypt_object_id()
            .is_some_and(|id| changed.contains_key(&id))
        {
            bail!("the edits change the document's encryption dictionary");
        }
        changed.values_mut().for_each(crate::doc::hex_strings);
    }
    let written: Vec<ObjectId> = changed.keys().copied().collect();
    let top = written.iter().map(|id| id.0).max().unwrap_or(0);

    let mut inc = IncrementalDocument::create_from(original.to_vec(), base);
    let new = &mut inc.new_document;
    let mut trailer = Dictionary::new();
    for key in TRAILER_KEYS {
        if let Ok(v) = edited.trailer.get(key) {
            trailer.set(key, v.clone());
        }
    }
    trailer.set("Prev", Object::Integer(i64::try_from(startxref)?));
    new.trailer = trailer;
    new.objects = changed;
    new.max_id = new.max_id.max(edited.max_id).max(top);
    let mut bytes = Vec::with_capacity(original.len() + 16 * 1024);
    inc.save_to(&mut bytes)
        .map_err(|e| anyhow!("writing the new revision failed: {e}"))?;

    // Read it back before handing it out. A hybrid file is named in the message: lopdf
    // before 0.46 read a hybrid section's stream only while it was the newest section, so
    // after a hybrid file it could miss objects, and that layout is still the likeliest to.
    let hybrid = sig_changes::newest_is_hybrid(original);
    let lost = |why: String| {
        if hybrid {
            anyhow!(
                "the file's cross-reference information uses the older mixed (hybrid) layout, \
                 and LimarePDF can't add to it reliably ({why}); nothing was written"
            )
        } else {
            anyhow!("the new revision didn't read back correctly ({why}); nothing was written")
        }
    };
    if !bytes.starts_with(original) {
        return Err(lost("earlier bytes changed".into()));
    }
    let offsets = sig_changes::check_appended(&bytes, original.len(), &written).map_err(lost)?;
    let back = Pdf::from_bytes(&bytes, password).map_err(|e| lost(format!("{e:#}")))?;
    if let Some(why) = back.differs {
        return Err(lost(format!(
            "other PDF apps may read it differently: {why}"
        )));
    }
    let back = back.doc;
    for (id, obj) in &edited.objects {
        if !is_machinery(obj) && !back.objects.get(id).is_some_and(|b| same_stored(b, obj)) {
            return Err(lost(format!("object {} differs", id.0)));
        }
    }
    for id in &nulled {
        if !matches!(back.objects.get(id), None | Some(Object::Null)) {
            return Err(lost(format!("object {} is still there", id.0)));
        }
    }
    for key in TRAILER_KEYS {
        if !same_entry(&back.trailer, &edited.trailer, key) {
            return Err(lost(format!(
                "the trailer's {} differs",
                String::from_utf8_lossy(key)
            )));
        }
    }
    Ok(Appended { bytes, offsets })
}

/// The file a revision is added to, `original`, read with `password` when it is encrypted.
/// Without the right one, the error says the password is needed.
pub(crate) fn open_base(original: &[u8], password: Option<&str>) -> Result<Pdf> {
    Pdf::from_bytes(original, password).map_err(|e| {
        if e.downcast_ref::<crate::NeedsPassword>().is_some() {
            anyhow!(
                "the document is password-protected, and LimarePDF needs its password to add \
                 to it"
            )
        } else {
            e
        }
    })
}

/// The first string of a trailer's `/ID`, which an encrypted file's keys are made from.
fn first_id(trailer: &Dictionary) -> Option<&[u8]> {
    trailer
        .get(b"ID")
        .ok()?
        .as_array()
        .ok()?
        .first()?
        .as_str()
        .ok()
}

/// Whether the dictionaries `a` and `b` hold the same `key`, or both lack it.
fn same_entry(a: &Dictionary, b: &Dictionary, key: &[u8]) -> bool {
    match (a.get(key), b.get(key)) {
        (Ok(x), Ok(y)) => same_stored(x, y),
        (x, y) => x.is_err() && y.is_err(),
    }
}

/// Why nothing can be appended to `original` (lopdf's reading of it is `base`), if
/// something can't. lopdf repairs some damage when it opens a file (a wrong `startxref`
/// value, a broken cross-reference table), and a revision appended to the repaired reading
/// would point at the damage, so only files lopdf read as written are built on. Nor is a
/// file other PDF apps may read differently from LimarePDF (see [`Pdf::differs`]): a revision
/// appended to it, and a signature over that, would cover content the user never saw. A
/// file without signatures can be written out in full instead.
pub(crate) fn base_problem(original: &[u8], opened: &Pdf) -> Option<String> {
    let base = &opened.doc;
    match sig_changes::last_startxref(original) {
        None => Some(
            "the file doesn't end with a complete cross-reference pointer (it may be damaged \
             or have data after its end)"
                .into(),
        ),
        Some(at) if at == 0 || base.xref_start != at => Some(
            "the file's cross-reference information is damaged (LimarePDF repaired it to open the \
             file)"
                .into(),
        ),
        Some(_) => opened.differs.as_ref().map(|why| {
            format!("other PDF apps may read the file differently from LimarePDF ({why})")
        }),
    }
}

/// Object streams and cross-reference streams: how a file stores objects, never written
/// as objects themselves (lopdf leaves them out of an appended revision too).
fn is_machinery(o: &Object) -> bool {
    matches!(o, Object::Stream(s) if s.dict.get(b"Type").and_then(Object::as_name)
        .is_ok_and(|t| t == b"ObjStm" || t == b"XRef"))
}

/// Whether two objects hold the same once written and read again: a stream by its
/// dictionary and its bytes (not where lopdf found it in the file), a string by its bytes
/// (not hex or literal), and a whole number the same as an integer or a real (lopdf
/// writes the real 150.0 as `150`, which reads back as an integer).
pub(crate) fn same_stored(a: &Object, b: &Object) -> bool {
    same_at(a, b, 0)
}

fn same_at(a: &Object, b: &Object, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let dicts = |x: &Dictionary, y: &Dictionary| {
        x.len() == y.len()
            && x.iter()
                .all(|(k, v)| y.get(k).is_ok_and(|w| same_at(v, w, depth + 1)))
    };
    match (a, b) {
        (Object::Stream(x), Object::Stream(y)) => x.content == y.content && dicts(&x.dict, &y.dict),
        (Object::Dictionary(x), Object::Dictionary(y)) => dicts(x, y),
        (Object::Array(x), Object::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_at(p, q, depth + 1))
        }
        (Object::String(x, _), Object::String(y, _)) => x == y,
        (Object::Real(r), Object::Integer(i)) | (Object::Integer(i), Object::Real(r)) => {
            r.fract() == 0.0 && *r as i64 == *i
        }
        _ => a == b,
    }
}

/// Every object something in the document refers to.
fn referenced(doc: &Document) -> HashSet<ObjectId> {
    fn walk(o: &Object, depth: usize, out: &mut HashSet<ObjectId>) {
        if depth > MAX_DEPTH {
            return;
        }
        match o {
            Object::Reference(id) => {
                out.insert(*id);
            }
            Object::Array(a) => a.iter().for_each(|x| walk(x, depth + 1, out)),
            Object::Dictionary(d) => d.iter().for_each(|(_, x)| walk(x, depth + 1, out)),
            Object::Stream(s) => s.dict.iter().for_each(|(_, x)| walk(x, depth + 1, out)),
            _ => {}
        }
    }
    let mut out = HashSet::new();
    doc.trailer.iter().for_each(|(_, x)| walk(x, 0, &mut out));
    doc.objects.values().for_each(|o| walk(o, 0, &mut out));
    out
}

/// How deep [`referenced`] looks into nested arrays and dictionaries.
const MAX_DEPTH: usize = 256;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use lopdf::{dictionary, StringFormat};

    fn base() -> Vec<u8> {
        let mut p = Pdf::new();
        p.insert_blank(0, 300.0, 200.0).unwrap();
        p.snapshot().unwrap()
    }

    #[test]
    fn appends_only_what_changed() {
        let original = base();
        let mut p = Pdf::from_bytes(&original, None).unwrap();
        let page = p.page_ids()[0];
        p.doc
            .get_dictionary_mut(page)
            .unwrap()
            .set("UserUnit", Object::Real(1.0));
        let new = p
            .doc
            .add_object(dictionary! { "Note" => Object::Real(2.5) });
        let out = append_revision(&original, &p.doc).unwrap();
        assert!(out.bytes.starts_with(&original));
        let mut written: Vec<ObjectId> = out.offsets.keys().copied().collect();
        written.sort();
        assert_eq!(written, [page, new]);
        // Nothing changed: nothing appended.
        let same = Pdf::from_bytes(&original, None).unwrap();
        let out = append_revision(&original, &same.doc).unwrap();
        assert!(out.offsets.is_empty());
        assert_eq!(out.bytes, original);
    }

    /// A change to the trailer alone, the document information removed or a new `/ID`, is
    /// appended as a revision of its own and reads back as edited (R02).
    #[test]
    fn a_trailer_only_change_is_appended() {
        let mut p = Pdf::from_bytes(&base(), None).unwrap();
        p.set_info(&crate::Info {
            title: Some("Kept".into()),
            ..Default::default()
        })
        .unwrap();
        let original = p.snapshot().unwrap();
        let mut removed = Pdf::from_bytes(&original, None).unwrap();
        removed.doc.trailer.remove(b"Info");
        let mut new_id = Pdf::from_bytes(&original, None).unwrap();
        let id = Object::String(b"0123456789abcdef".to_vec(), StringFormat::Hexadecimal);
        new_id.doc.trailer.set("ID", vec![id.clone(), id]);
        for edited in [removed, new_id] {
            let out = append_revision(&original, &edited.doc).unwrap();
            assert!(out.bytes.len() > original.len() && out.bytes.starts_with(&original));
            assert!(out.offsets.is_empty());
            let back = Pdf::from_bytes(&out.bytes, None).unwrap();
            for key in TRAILER_KEYS {
                assert_eq!(
                    back.doc.trailer.get(key).ok(),
                    edited.doc.trailer.get(key).ok(),
                    "{}",
                    String::from_utf8_lossy(key)
                );
            }
        }
    }

    /// [`base`] protected with `cipher`, opening with the password `open` ("" for a file that
    /// opens without one, protected by its permissions password, "owner", alone).
    pub(crate) fn protected(cipher: crate::Cipher, open: &str) -> Vec<u8> {
        protected_with(cipher, open, Default::default())
    }

    /// [`protected`], with these security settings.
    pub(crate) fn protected_with(
        cipher: crate::Cipher,
        open: &str,
        restrictions: crate::Restrictions,
    ) -> Vec<u8> {
        let mut p = Pdf::from_bytes(&base(), None).unwrap();
        p.set_encryption(Some(crate::Encryption {
            user_password: open.into(),
            owner_password: "owner".into(),
            cipher,
            restrictions,
        }));
        p.to_bytes().unwrap()
    }

    pub(crate) const CIPHERS: [crate::Cipher; 4] = [
        crate::Cipher::Rc4_40,
        crate::Cipher::Rc4_128,
        crate::Cipher::Aes128,
        crate::Cipher::Aes256,
    ];

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    /// An encrypted file's new revision is encrypted with the file's own key, so the file
    /// keeps its protection: it opens as before, reads back as edited, and holds nothing of
    /// the edit in plain text (#251).
    #[test]
    fn an_encrypted_file_gets_an_encrypted_revision() {
        for cipher in CIPHERS {
            let original = protected(cipher, "");
            let mut p = Pdf::from_bytes(&original, None).unwrap();
            let page = p.page_ids()[0];
            p.doc
                .get_dictionary_mut(page)
                .unwrap()
                .set("UserUnit", Object::Real(1.0));
            let note = p
                .doc
                .add_object(dictionary! { "Note" => Object::string_literal("A plain note") });
            let out =
                append_revision(&original, &p.doc).unwrap_or_else(|e| panic!("{cipher:?}: {e:#}"));
            assert!(out.bytes.starts_with(&original), "{cipher:?}");
            let added = &out.bytes[original.len()..];
            assert!(!contains(added, b"A plain note"), "{cipher:?}");
            assert!(contains(added, b"/Encrypt"), "{cipher:?}");
            let back = Pdf::from_bytes(&out.bytes, None).unwrap();
            assert!(back.encrypted(), "{cipher:?}");
            let read = |id| back.doc.get_dictionary(id).unwrap();
            assert_eq!(
                read(note).get(b"Note").unwrap().as_str().unwrap(),
                b"A plain note"
            );
            assert_eq!(
                read(page).get(b"UserUnit").unwrap().as_float().unwrap(),
                1.0
            );
        }
    }

    /// A file with an open password is added to with it, or with its permissions password,
    /// which opens it too; without either, nothing is (#251).
    #[test]
    fn an_encrypted_file_is_added_to_with_its_password() {
        for cipher in CIPHERS {
            let original = protected(cipher, "open sesame");
            let e = append_revision(&original, &Pdf::new().doc)
                .err()
                .expect("refused");
            assert!(format!("{e:#}").contains("needs its password"), "{e:#}");
            for password in ["open sesame", "owner"] {
                let mut p = Pdf::from_bytes(&original, Some(password)).unwrap();
                let page = p.page_ids()[0];
                p.doc
                    .get_dictionary_mut(page)
                    .unwrap()
                    .set("UserUnit", Object::Real(1.5));
                let out = append_revision_with(&original, &p.doc, Some(password))
                    .unwrap_or_else(|e| panic!("{cipher:?} {password}: {e:#}"));
                for open in ["open sesame", "owner"] {
                    let back = Pdf::from_bytes(&out.bytes, Some(open)).unwrap();
                    let unit = back.doc.get_dictionary(page).unwrap().get(b"UserUnit");
                    assert_eq!(unit.unwrap().as_float().unwrap(), 1.5, "{cipher:?} {open}");
                }
                let e = Pdf::from_bytes(&out.bytes, None)
                    .err()
                    .expect("still protected");
                assert!(e.downcast_ref::<crate::NeedsPassword>().is_some(), "{e:#}");
            }
        }
    }

    /// An encrypted file's keys are made from its identifier, so a revision giving another
    /// would make the file unreadable: refused.
    #[test]
    fn an_encrypted_file_keeps_its_identifier() {
        let original = protected(crate::Cipher::Aes128, "");
        let mut p = Pdf::from_bytes(&original, None).unwrap();
        let id = Object::String(
            b"0123456789abcdef".to_vec(),
            lopdf::StringFormat::Hexadecimal,
        );
        p.doc.trailer.set("ID", vec![id.clone(), id]);
        let e = append_revision(&original, &p.doc).err().expect("refused");
        assert!(format!("{e:#}").contains("identifier"), "{e:#}");
    }

    #[test]
    fn a_deleted_object_still_used_reads_as_gone() {
        let original = base();
        let mut p = Pdf::from_bytes(&original, None).unwrap();
        let page = p.page_ids()[0];
        let contents = p
            .doc
            .get_dictionary(page)
            .unwrap()
            .get(b"Contents")
            .unwrap()
            .as_reference()
            .unwrap();
        p.doc.objects.remove(&contents);
        let out = append_revision(&original, &p.doc).unwrap();
        let back = Pdf::from_bytes(&out.bytes, None).unwrap();
        assert!(matches!(
            back.doc.objects.get(&contents),
            None | Some(Object::Null)
        ));
    }

    #[test]
    fn nothing_is_handed_out_that_reads_back_differently() {
        let original = base();
        let mut p = Pdf::from_bytes(&original, None).unwrap();
        // lopdf writes NaN as `NaN`, which doesn't read back as the same number.
        p.doc
            .add_object(dictionary! { "X" => Object::Real(f64::NAN) });
        let e = append_revision(&original, &p.doc).err().expect("refused");
        assert!(format!("{e:#}").contains("didn't read back"), "{e:#}");
    }

    #[test]
    fn hybrid_files_are_recognised() {
        let file = |trailer: &str| {
            format!(
                "%PDF-1.5\nxref\n0 1\n0000000000 65535 f \ntrailer\n<<{trailer}>>\nstartxref\n9\n\
                 %%EOF\n"
            )
            .into_bytes()
        };
        assert!(sig_changes::newest_is_hybrid(&file("/Size 1 /XRefStm 0")));
        assert!(!sig_changes::newest_is_hybrid(&file("/Size 1")));
    }

    #[test]
    fn numbers_compare_by_value() {
        assert!(same_stored(&Object::Real(150.0), &Object::Integer(150)));
        assert!(!same_stored(&Object::Real(150.5), &Object::Integer(150)));
        let lit = Object::String(b"a".to_vec(), lopdf::StringFormat::Literal);
        let hex = Object::String(b"a".to_vec(), lopdf::StringFormat::Hexadecimal);
        assert!(same_stored(&lit, &hex));
        assert!(!same_stored(&Object::Integer(1), &Object::Boolean(true)));
    }
}
