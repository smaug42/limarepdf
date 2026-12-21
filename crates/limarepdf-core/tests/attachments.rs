//! Files attached to comments (#245): made, saved and read back, as other apps write them,
//! and gone wherever a comment goes.

use crate::common::saved::{tools, Saved};
use crate::common::seeds;

use limarepdf_core::MAX_ATTACHED;
use limarepdf_core::{AnnotKind, AttachIcon, AttachedFile, Hidden, Pdf, ReviewState};
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream, StringFormat};

/// What the attached file holds: found decoded in the saved file while it is there.
const MARKER: &str = "WALRUS-ATTACHED budget figures";

/// The attached file: [`MARKER`] on 10 lines, enough to be stored compressed.
fn content() -> Vec<u8> {
    format!("{MARKER}\n").repeat(10).into_bytes()
}

fn text(s: &str) -> Object {
    Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
}

fn nums(v: &[f32]) -> Object {
    v.iter().map(|&x| x.into()).collect::<Vec<Object>>().into()
}

/// One 300 × 200 page.
fn page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    p
}

/// One page with [`content`] attached by Sam as `budget.txt`, its icon centred on (50, 50).
fn attached() -> (Pdf, ObjectId) {
    let mut p = page();
    let blue = [0.2, 0.4, 0.9];
    let id = p.add_attachment(0, (50.0, 50.0), blue, "budget.txt", &content(), "Sam");
    (p, id.unwrap())
}

/// Adds an annotation with `d`'s entries to the page's `/Annots`.
fn add(p: &mut Pdf, d: Dictionary) -> ObjectId {
    let id = p.doc.add_object(d);
    let pg = p.page_ids()[0];
    let pd = p.doc.get_dictionary_mut(pg).unwrap();
    let mut annots = (pd.get(b"Annots").ok())
        .and_then(|a| a.as_array().ok())
        .cloned()
        .unwrap_or_default();
    annots.push(id.into());
    pd.set("Annots", annots);
    id
}

/// The file specification of the attachment in the saved file.
fn spec(saved: &Saved) -> Dictionary {
    let attachment = (saved.doc.objects.values())
        .filter_map(|o| o.as_dict().ok())
        .find(|d| d.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"FileAttachment"))
        .unwrap();
    let fs = saved.doc.dereference(attachment.get(b"FS").unwrap());
    fs.unwrap().1.as_dict().unwrap().clone()
}

/// An attached file is a comment of its own kind, its icon drawn, its file's name its first
/// description; the saved file holds it embedded as the format says, and reads back whole.
#[test]
fn an_attached_file_is_made_saved_and_read_back() {
    let (mut p, id) = attached();
    let a = p.annotation(id).unwrap();
    assert_eq!(a.kind, AnnotKind::Attachment);
    assert_eq!(a.label(), "File attachment");
    assert_eq!((&*a.contents, &*a.author), ("budget.txt", "Sam"));
    assert_eq!(a.name, "PushPin");
    assert!(a.has_appearance && a.on_page());
    let file = AttachedFile {
        name: "budget.txt".into(),
        size: Some(content().len() as u64),
        description: String::new(),
        embedded: true,
    };
    assert_eq!(a.file, Some(file.clone()));
    let saved = Saved::of(&mut p);
    saved.assert_kept(&[MARKER]);
    let s = spec(&saved);
    let string = |d: &Dictionary, k: &[u8]| d.get(k).unwrap().as_str().unwrap().to_vec();
    assert_eq!(string(&s, b"F"), b"budget.txt");
    assert!(s.has(b"UF"));
    let ef = s.get(b"EF").unwrap().as_dict().unwrap();
    let held = ef.get(b"F").unwrap().as_reference().unwrap();
    let stream = saved.doc.get_object(held).unwrap().as_stream().unwrap();
    let name = |k: &[u8]| stream.dict.get(k).unwrap().as_name().unwrap();
    assert_eq!(name(b"Type"), b"EmbeddedFile");
    assert_eq!(name(b"Filter"), b"FlateDecode");
    let params = stream.dict.get(b"Params").unwrap().as_dict().unwrap();
    let size = params.get(b"Size").unwrap().as_i64().unwrap();
    assert_eq!(size, content().len() as i64);
    assert!(params.has(b"ModDate"));
    let back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    let a = &back.annotations()[0];
    assert_eq!(a.file, Some(file));
    let (name, bytes) = back.attached_file(a.id).unwrap();
    assert_eq!((name, bytes), ("budget.txt".to_string(), content()));
}

/// The file as pdf.js's `issue14203.pdf` (LaTeX) attaches one: a file specification with
/// `/F` alone, its stream's size in `/Params`, the Tag icon. `/UF` is preferred to `/F`, and
/// `/Desc` is read; a file named but not in the document is listed and never read.
#[test]
fn files_other_apps_attach_are_read() {
    let mut p = page();
    let stream = Stream::new(
        dictionary! { "Type" => "EmbeddedFile", "Params" => dictionary! { "Size" => 5 } },
        b"hello".to_vec(),
    );
    let stream = p.doc.add_object(stream);
    let latex = add(
        &mut p,
        dictionary! {
            "Type" => "Annot", "Subtype" => "FileAttachment", "Name" => "Tag", "F" => 4,
            "Rect" => nums(&[10.0, 10.0, 30.0, 30.0]),
            "FS" => dictionary! {
                "Type" => "Filespec", "F" => text("hello.txt"), "EF" => dictionary! { "F" => stream },
            },
        },
    );
    let unicode = add(
        &mut p,
        dictionary! {
            "Type" => "Annot", "Subtype" => "FileAttachment", "Rect" => nums(&[40.0, 10.0, 60.0, 30.0]),
            "FS" => dictionary! {
                "Type" => "Filespec", "F" => text("plan.txt"), "UF" => text("plan-2.txt"),
                "Desc" => text("The plan"), "EF" => dictionary! { "F" => stream },
            },
        },
    );
    let outside = add(
        &mut p,
        dictionary! {
            "Type" => "Annot", "Subtype" => "FileAttachment", "Rect" => nums(&[70.0, 10.0, 90.0, 30.0]),
            "FS" => text("C:\\Users\\sam\\secret.doc"),
        },
    );
    seeds::pdf(&p);
    let a = p.annotations();
    assert_eq!(a.len(), 3);
    assert_eq!(a[0].name, "Tag");
    let file = |name: &str, size, description: &str, embedded| AttachedFile {
        name: name.into(),
        size,
        description: description.into(),
        embedded,
    };
    let plan = file("plan-2.txt", Some(5), "The plan", true);
    assert_eq!(a[0].file, Some(file("hello.txt", Some(5), "", true)));
    assert_eq!(a[1].file, Some(plan));
    assert_eq!(a[2].file, Some(file("secret.doc", None, "", false)));
    assert_eq!(p.attached_file(latex).unwrap().1, b"hello");
    assert_eq!(p.attached_file(unicode).unwrap().0, "plan-2.txt");
    let err = p.attached_file(outside).unwrap_err().to_string();
    assert!(err.contains("isn't in the document"), "{err}");
    let note = (p.add_note(0, (100.0, 100.0), [1.0; 3], "Hi", "Sam")).unwrap();
    assert!(p.attached_file(note).is_err());
}

/// A file larger than LimarePDF attaches is refused in plain words, nothing changed.
#[test]
fn too_large_a_file_is_refused() {
    let mut p = page();
    let before = p.snapshot().unwrap();
    // Zeroed memory isn't touched until written, so this takes almost none.
    let big = vec![0u8; MAX_ATTACHED as usize + 1];
    let err = (p.add_attachment(0, (50.0, 50.0), [0.0; 3], "big.iso", &big, "Sam"))
        .unwrap_err()
        .to_string();
    let said = "the file is larger than 256 MB, more than LimarePDF attaches";
    assert_eq!(err, said);
    assert_eq!(p.snapshot().unwrap(), before);
}

/// A file's name is made safe to save: no folders, no control characters, no characters or
/// names Windows refuses.
#[test]
fn names_are_made_safe_to_save() {
    for (given, safe) in [
        ("../../etc/passwd", "passwd"),
        ("C:\\Users\\sam\\report.pdf", "report.pdf"),
        ("a\u{0}b\nc.txt", "abc.txt"),
        ("what?<>:\"|*.txt", "what_______.txt"),
        ("CON", "_CON"),
        ("nul.txt", "_nul.txt"),
        ("Com1.log", "_Com1.log"),
        ("console.txt", "console.txt"),
        ("notes. . ", "notes"),
        ("", "attachment"),
        ("..", "attachment"),
        (" /", "attachment"),
    ] {
        assert_eq!(limarepdf_core::safe_file_name(given), safe, "{given:?}");
    }
    let long = format!("{}.txt", "é".repeat(200));
    let made = limarepdf_core::safe_file_name(&long);
    assert!(made.len() <= 200 && made.ends_with("é.txt"), "{made}");
    let mut p = page();
    let id = p.add_attachment(0, (50.0, 50.0), [0.0; 3], "../x/run me.sh", b"hi", "");
    let a = p.annotation(id.unwrap()).unwrap();
    assert_eq!(a.file.unwrap().name, "run me.sh");
}

/// An attachment's icon is one of Acrobat's four, drawn again when it or its colour changes.
#[test]
fn the_icon_and_colour_are_drawn_again() {
    let (mut p, id) = attached();
    let drawing = |p: &Pdf| {
        let d = p.doc.get_dictionary(id).unwrap();
        let ap = d.get(b"AP").unwrap().as_dict().unwrap();
        let n = ap.get(b"N").unwrap().as_reference().unwrap();
        let stream = p.doc.get_object(n).unwrap().as_stream().unwrap();
        stream.content.clone()
    };
    let pin = drawing(&p);
    p.set_attachment_icon(id, AttachIcon::Paperclip).unwrap();
    assert_eq!(p.annotation(id).unwrap().name, "Paperclip");
    let clip = drawing(&p);
    assert_ne!(clip, pin);
    let red = Some([1.0, 0.0, 0.0]);
    p.set_annotation(id, red, 1.0, "Budget").unwrap();
    assert_ne!(drawing(&p), clip);
    assert_eq!(p.annotation(id).unwrap().contents, "Budget");
    let note = (p.add_note(0, (100.0, 100.0), [1.0; 3], "Hi", "Sam")).unwrap();
    assert!(p.set_attachment_icon(note, AttachIcon::Tag).is_err());
    let names: Vec<&str> = AttachIcon::ALL.iter().map(|i| i.name()).collect();
    assert_eq!(names, ["PushPin", "Paperclip", "Graph", "Tag"]);
    assert_eq!(AttachIcon::of("GraphPushPin"), AttachIcon::Graph);
    assert_eq!(AttachIcon::of("Walrus"), AttachIcon::PushPin);
}

/// Moving an attachment moves its icon; removing it takes the file out of the saved file.
#[test]
fn an_attachment_moves_and_goes_as_any_comment() {
    let (mut p, id) = attached();
    let to = [100.0, 100.0, 120.0, 120.0];
    p.move_annotation(0, id, to).unwrap();
    assert_eq!(p.annotation(id).unwrap().bbox, to);
    p.add_reply(id, "Thanks", "Ann").unwrap();
    assert_eq!(p.remove_annotation(id).unwrap(), 2);
    Saved::of(&mut p).assert_gone(&[MARKER]);
}

/// Removing hidden information's attached files, and redacting over the icon, take the file
/// out of the saved file.
#[test]
fn removing_attached_files_and_redacting_take_it() {
    let (mut p, _) = attached();
    p.remove_hidden(&[Hidden::Attachments]).unwrap();
    assert!(p.annotations().is_empty());
    Saved::of(&mut p).assert_gone(&[MARKER]);
    let (mut p, _) = attached();
    let over = [[45.0, 45.0, 55.0, 55.0]];
    p.add_redaction_mark(0, &over, "").unwrap();
    p.apply_redactions().unwrap();
    assert!(p.annotations().is_empty());
    Saved::of(&mut p).assert_gone(&[MARKER]);
}

/// Flattening keeps an attachment as it was, with its replies and status, as it keeps a
/// link.
#[test]
fn flattening_keeps_an_attachment_with_its_replies() {
    let (mut p, id) = attached();
    p.add_reply(id, "Thanks", "Ann").unwrap();
    p.set_status(id, ReviewState::Accepted, "Ann").unwrap();
    assert_eq!(p.flatten_annotations(None).unwrap().drawn, 0);
    let a = p.annotations();
    assert_eq!(a.len(), 2);
    assert_eq!(a[0].kind, AnnotKind::Attachment);
    assert_eq!(a[0].status[0].state, ReviewState::Accepted);
    assert_eq!(a[1].reply_to, Some(id));
}

/// The kind is chosen by its name, or by the file's subtype.
#[test]
fn the_kind_is_named_attachment() {
    assert_eq!(AnnotKind::parse("attachment"), AnnotKind::Attachment);
    assert_eq!(AnnotKind::parse("FileAttachment"), AnnotKind::Attachment);
    assert_eq!(AnnotKind::Attachment.name(), "attachment");
}

/// Poppler finds the file LimarePDF attached, and saves the same bytes.
#[test]
#[ignore]
fn cross_check_attached_files_with_poppler() {
    let (mut p, _) = attached();
    let (list, files) = tools::pdfdetach(&p.to_bytes().unwrap());
    assert!(list.contains("budget.txt"), "{list}");
    assert_eq!(files, [("budget.txt".to_string(), content())]);
}
