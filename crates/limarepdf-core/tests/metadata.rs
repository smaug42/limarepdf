//! A document's metadata (#255): its document information and its XMP metadata kept in step,
//! custom properties, the XMP's other fields, templates and the dates. Made-up documents
//! carry XMP as other programs write it; what is saved is read again from the bytes.

use crate::common::saved::Saved;
use chrono::{FixedOffset, TimeZone};
use limarepdf_core::metadata::{
    Field, Template, Value, DC, MM, PDF, PDFAID, PDFX, PHOTOSHOP, RIGHTS, XMP,
};
use limarepdf_core::{Cipher, Encryption, Hidden, Info, Pdf, Restrictions};
use lopdf::{dictionary, Object, Stream, StringFormat};

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const FOO: &str = "http://example.com/foo/1.0/";
const IPTC: &str = "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/";

/// [`DISTILLER`] with its padding: a hundred spaces before the packet's end.
fn distiller() -> String {
    let end = "<?xpacket end='w'?>";
    DISTILLER.replace(end, &format!("{}\n{end}", " ".repeat(100)))
}

/// XMP as Acrobat Distiller wrote it: a description for each schema, simple properties as
/// attributes, the old `xap` prefixes, a title in three languages, two authors.
const DISTILLER: &str = "<?xpacket begin='\u{feff}' id='W5M0MpCehiHzreSzNTczkc9d'?>
<?adobe-xap-filters esc=\"CRLF\"?>
<x:xmpmeta xmlns:x='adobe:ns:meta/' x:xmptk='XMP toolkit 2.9.1-13, framework 1.6'>
<rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#' xmlns:iX='http://ns.adobe.com/iX/1.0/'>
<rdf:Description rdf:about='uuid:0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0' xmlns:pdf='http://ns.adobe.com/pdf/1.3/' pdf:Producer='Acrobat Distiller 9.0.0 (Windows)' pdf:Keywords='budget, 2009'/>
<rdf:Description rdf:about='uuid:0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0' xmlns:xap='http://ns.adobe.com/xap/1.0/' xap:CreateDate='2009-04-01T10:00:00+02:00' xap:CreatorTool='PScript5.dll Version 5.2.2' xap:ModifyDate='2009-04-01T10:00:00+02:00'/>
<rdf:Description rdf:about='uuid:0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0' xmlns:dc='http://purl.org/dc/elements/1.1/' dc:format='application/pdf'><dc:title><rdf:Alt><rdf:li xml:lang='x-default'>Budget 2009</rdf:li><rdf:li xml:lang='fr-CA'>Budget 2009</rdf:li><rdf:li xml:lang='de'>Haushalt 2009</rdf:li></rdf:Alt></dc:title><dc:creator><rdf:Seq><rdf:li>Ann Lee</rdf:li><rdf:li>Bo Chan</rdf:li></rdf:Seq></dc:creator></rdf:Description>
<rdf:Description rdf:about='uuid:0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0' xmlns:xapMM='http://ns.adobe.com/xap/1.0/mm/' xapMM:DocumentID='uuid:aaaa-bbbb'/>
</rdf:RDF>
</x:xmpmeta>

<?xpacket end='w'?>";

/// XMP laid out by hand as LaTeX's hyperxmp writes it: namespaces declared on the outer
/// elements, a comment, a structure (the history), another program's schema, a PDF/A claim
/// and a structure of IPTC's.
const PDFTEX: &str = r#"<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:stEvt="http://ns.adobe.com/xap/1.0/sType/ResourceEvent#" xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/">
  <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:dc="http://purl.org/dc/elements/1.1/">
    <!-- written by hand, as hyperxmp lays it out -->
    <rdf:Description rdf:about="" xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/" xmlns:foo="http://example.com/foo/1.0/" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/">
      <dc:title><rdf:Alt><rdf:li xml:lang="x-default">Thesis</rdf:li></rdf:Alt></dc:title>
      <xmpMM:History>
        <rdf:Seq>
          <rdf:li rdf:parseType="Resource">
            <stEvt:action>created</stEvt:action>
            <stEvt:when>2025-05-01T08:00:00Z</stEvt:when>
          </rdf:li>
        </rdf:Seq>
      </xmpMM:History>
      <foo:Reviewer>Dr. Ray</foo:Reviewer>
      <pdfaid:part>2</pdfaid:part>
      <pdfaid:conformance>B</pdfaid:conformance>
      <Iptc4xmpCore:CreatorContactInfo rdf:parseType="Resource"><Iptc4xmpCore:CiEmailWork>ray@example.com</Iptc4xmpCore:CiEmailWork></Iptc4xmpCore:CreatorContactInfo>
    </rdf:Description>
  </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

/// The history structure of [`PDFTEX`], as written.
const HISTORY: &str = r#"<xmpMM:History>
        <rdf:Seq>
          <rdf:li rdf:parseType="Resource">
            <stEvt:action>created</stEvt:action>
            <stEvt:when>2025-05-01T08:00:00Z</stEvt:when>
          </rdf:li>
        </rdf:Seq>
      </xmpMM:History>"#;

/// A packet of one description holding `props`, with the usual namespaces.
fn packet(props: &str) -> String {
    format!(
        r#"<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="{RDF}"><rdf:Description rdf:about="" xmlns:dc="{DC}" xmlns:xmp="{XMP}" xmlns:pdf="{PDF}" xmlns:pdfx="{PDFX}" xmlns:xmpRights="{RIGHTS}">{props}</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#
    )
}

/// XMP as Adobe's PDF library writes it: one description, every property an element.
const ACROBAT: &str = r#"<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 9.1-c001 79.675d0f7, 2023/06/11-19:21:16        ">
   <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
      <rdf:Description rdf:about=""
            xmlns:xmp="http://ns.adobe.com/xap/1.0/"
            xmlns:dc="http://purl.org/dc/elements/1.1/"
            xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/"
            xmlns:pdf="http://ns.adobe.com/pdf/1.3/"
            xmlns:pdfx="http://ns.adobe.com/pdfx/1.3/">
         <xmp:ModifyDate>2024-03-05T10:20:30-05:00</xmp:ModifyDate>
         <xmp:CreateDate>2024-03-01T09:00:00-05:00</xmp:CreateDate>
         <xmp:MetadataDate>2024-03-05T10:20:30-05:00</xmp:MetadataDate>
         <xmp:CreatorTool>Microsoft® Word for Microsoft 365</xmp:CreatorTool>
         <dc:format>application/pdf</dc:format>
         <dc:title>
            <rdf:Alt>
               <rdf:li xml:lang="x-default">Old title</rdf:li>
            </rdf:Alt>
         </dc:title>
         <dc:creator>
            <rdf:Seq>
               <rdf:li>Ann Lee</rdf:li>
            </rdf:Seq>
         </dc:creator>
         <xmpMM:DocumentID>uuid:6c1f5a8e-2b1d-4c51-9a77-0d0e3c1b2a10</xmpMM:DocumentID>
         <xmpMM:InstanceID>uuid:0a9b8c7d-6e5f-4a3b-8c2d-1e0f9a8b7c6d</xmpMM:InstanceID>
         <pdf:Producer>Adobe PDF Library 23.1.175</pdf:Producer>
         <pdfx:Project>Alpha</pdfx:Project>
      </rdf:Description>
   </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

/// A one-page document with `info`'s entries as its document information (none when empty)
/// and `xmp` as its XMP metadata (none when `None`), saved and opened again.
fn document(info: &[(&str, &str)], xmp: Option<&str>) -> Pdf {
    let xmp = xmp.map(|x| {
        Stream::new(
            dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
            x.as_bytes().to_vec(),
        )
        .with_compression(false)
    });
    document_with(info, xmp)
}

/// [`document`], its XMP stored as the stream `xmp`.
fn document_with(info: &[(&str, &str)], xmp: Option<Stream>) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    if !info.is_empty() {
        let mut d = lopdf::Dictionary::new();
        for (k, v) in info {
            d.set(
                *k,
                Object::String(v.as_bytes().to_vec(), StringFormat::Literal),
            );
        }
        let id = p.doc.add_object(d);
        p.doc.trailer.set("Info", id);
    }
    if let Some(s) = xmp {
        // The packet, as the xmp fuzz target reads it.
        let packet = s
            .decompressed_content()
            .unwrap_or_else(|_| s.content.clone());
        crate::common::seeds::seed("xmp", &packet);
        let id = p.doc.add_object(s);
        let root = p.doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        p.doc.get_dictionary_mut(root).unwrap().set("Metadata", id);
    }
    Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap()
}

/// The saved document's XMP packet as stored, and whether it is compressed.
fn stored_xmp(bytes: &[u8]) -> Option<(String, bool)> {
    let doc = lopdf::Document::load_mem(bytes).unwrap();
    let catalog = doc.catalog().unwrap();
    let id = catalog.get(b"Metadata").ok()?.as_reference().unwrap();
    let s = doc.get_object(id).unwrap().as_stream().unwrap();
    let compressed = s.dict.has(b"Filter");
    let content = s
        .decompressed_content()
        .unwrap_or_else(|_| s.content.clone());
    Some((String::from_utf8(content).unwrap(), compressed))
}

/// The text of the XMP property `name` in namespace `ns` (an alternative's or a list's
/// items joined by " | "), read from the saved packet with an XML reader of its own.
fn xmp_value(xmp: &str, ns: &str, name: &str) -> Option<String> {
    let at = xmp.find('<').unwrap();
    let doc = roxmltree::Document::parse(&xmp[at..]).unwrap();
    let rdf = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
    for d in doc
        .descendants()
        .filter(|n| n.has_tag_name((rdf, "Description")))
    {
        if let Some(v) = d.attribute((ns, name)) {
            return Some(v.to_string());
        }
        if let Some(e) = d.children().find(|n| n.has_tag_name((ns, name))) {
            let items: Vec<String> = e
                .descendants()
                .filter(|n| n.has_tag_name((rdf, "li")))
                .map(|li| li.text().unwrap_or_default().to_string())
                .collect();
            return Some(match items.is_empty() {
                true => e.text().unwrap_or_default().to_string(),
                false => items.join(" | "),
            });
        }
    }
    None
}

/// The document information entry `key` of the saved document, as raw text.
fn stored_info(bytes: &[u8], key: &str) -> Option<String> {
    let doc = lopdf::Document::load_mem(bytes).unwrap();
    let id = doc.trailer.get(b"Info").ok()?.as_reference().unwrap();
    let d = doc.get_dictionary(id).unwrap();
    let v = d.get(key.as_bytes()).ok()?.as_str().unwrap();
    Some(String::from_utf8_lossy(v).into_owned())
}

/// Changing the title (the inspector's Properties, `set-info`) changes it in the XMP too,
/// which a reader that prefers the XMP (PDF 2.0's way) shows. It once changed only the
/// document information, leaving "Old title" in the XMP.
#[test]
fn a_title_changed_reaches_the_xmp() {
    let mut p = document(&[("Title", "Old title")], Some(ACROBAT));
    p.set_info(&Info {
        title: Some("New title".into()),
        ..Default::default()
    })
    .unwrap();
    let bytes = p.to_bytes().unwrap();
    assert_eq!(stored_info(&bytes, "Title").as_deref(), Some("New title"));
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    assert_eq!(xmp_value(&xmp, DC, "title").as_deref(), Some("New title"));
    assert!(!xmp.contains("Old title"), "{xmp}");
}

/// A title only the XMP holds is the document's title: shown, not empty.
#[test]
fn a_title_only_the_xmp_holds_is_shown() {
    let p = document(&[], Some(ACROBAT));
    assert_eq!(p.info().title.as_deref(), Some("Old title"));
    assert_eq!(p.info().author.as_deref(), Some("Ann Lee"));
    assert_eq!(
        p.info().producer.as_deref(),
        Some("Adobe PDF Library 23.1.175")
    );
}

/// A save leaves the XMP readable as it is stored, as tools that look for the packet in the
/// file's bytes need: a save once compressed it with the other streams.
#[test]
fn a_save_keeps_the_xmp_plain() {
    let mut p = document(&[("Title", "Old title")], Some(ACROBAT));
    let bytes = p.to_bytes().unwrap();
    let (xmp, compressed) = stored_xmp(&bytes).unwrap();
    assert!(!compressed, "the XMP was compressed");
    assert!(xmp.contains("Old title"));
}

/// The saved document's XMP stream as stored, its bytes expanded.
fn stored_xmp_bytes(bytes: &[u8]) -> Vec<u8> {
    let doc = lopdf::Document::load_mem(bytes).unwrap();
    let id = doc.catalog().unwrap().get(b"Metadata").unwrap();
    let s = doc.get_object(id.as_reference().unwrap()).unwrap();
    let s = s.as_stream().unwrap();
    s.decompressed_content()
        .unwrap_or_else(|_| s.content.clone())
}

/// `p` saved and opened again.
fn reopened(p: &mut Pdf) -> (Pdf, Vec<u8>) {
    let bytes = p.to_bytes().unwrap();
    (Pdf::from_bytes(&bytes, None).unwrap(), bytes)
}

fn custom(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    (pairs.iter())
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect()
}

/// Custom properties are added, changed and removed in both copies: the document
/// information's own keys and the XMP's `pdfx` fields, a name with characters an XML name
/// can't hold written as Acrobat writes it (`Client` U+2182 `0020` `name`).
#[test]
fn custom_properties_are_added_changed_and_removed() {
    let mut p = document(
        &[("Title", "Old title"), ("Project", "Alpha")],
        Some(ACROBAT),
    );
    let mut m = p.metadata();
    assert_eq!(m.custom, custom(&[("Project", "Alpha")]));
    m.custom = custom(&[
        ("Project", "Beta"),
        ("Client name", "Acme & Sons <Ltd>"),
        ("Dossier/Année", "№ 7 — été"),
    ]);
    p.set_metadata(&m).unwrap();
    let (back, bytes) = reopened(&mut p);
    assert_eq!(back.metadata().custom, m.custom);
    assert_eq!(stored_info(&bytes, "Project").as_deref(), Some("Beta"));
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    assert_eq!(xmp_value(&xmp, PDFX, "Project").as_deref(), Some("Beta"));
    assert_eq!(
        xmp_value(&xmp, PDFX, "Client\u{2182}0020name").as_deref(),
        Some("Acme & Sons <Ltd>")
    );
    assert_eq!(
        xmp_value(&xmp, PDFX, "Dossier\u{2182}002FAnnée").as_deref(),
        Some("№ 7 — été")
    );
    // Removed from both.
    let mut m = back.metadata();
    m.custom.retain(|(n, _)| n != "Client name");
    let mut back = back;
    back.set_metadata(&m).unwrap();
    let (again, bytes) = reopened(&mut back);
    assert_eq!(
        again.metadata().custom,
        custom(&[("Project", "Beta"), ("Dossier/Année", "№ 7 — été")])
    );
    assert_eq!(stored_info(&bytes, "Client name"), None);
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    assert!(!xmp.contains("Acme"), "{xmp}");
    // The title, the dates and the rest of the XMP as they were.
    assert_eq!(again.info().title.as_deref(), Some("Old title"));
    assert!(xmp.contains("uuid:6c1f5a8e-2b1d-4c51-9a77-0d0e3c1b2a10"));
}

/// A new custom property's name is refused when it is empty, one of the document's own
/// properties, used twice, too long or holds control characters, saying why; nothing changes.
#[test]
fn custom_names_that_cant_be_are_refused() {
    let mut p = document(&[("Title", "Old title")], Some(ACROBAT));
    let was = p.to_bytes().unwrap();
    let long = "n".repeat(128);
    for (name, why) in [
        ("", "needs a name"),
        ("  ", "needs a name"),
        ("Title", "own properties"),
        ("moddate", "own properties"),
        (long.as_str(), "at most 127"),
        ("tab\there", "control characters"),
    ] {
        let mut m = p.metadata();
        m.custom.push((name.into(), "x".into()));
        let e = p.set_metadata(&m).unwrap_err().to_string();
        assert!(e.contains(why), "{name:?}: {e}");
    }
    let mut m = p.metadata();
    m.custom = custom(&[("Same", "1"), ("Same", "2")]);
    assert!(p.set_metadata(&m).unwrap_err().to_string().contains("two"));
    assert_eq!(p.to_bytes().unwrap(), was);
    // A name the document has already stays, whatever it is.
    let mut odd = document(&[("Producer", "x"), ("MyName", "1")], None);
    let m = odd.metadata();
    odd.set_metadata(&m).unwrap();
}

/// XMP as Distiller wrote it (attributes, several descriptions, old prefixes) is read as the
/// document's properties; a change takes each changed property out where it was written,
/// puts the new values in a description of their own, and keeps the rest as written: the
/// French title said what the default did and changes with it, the German one stays.
#[test]
fn distillers_xmp_is_read_and_changed_in_place() {
    let mut p = document(&[], Some(&distiller()));
    let m = p.metadata();
    assert_eq!(m.info.title.as_deref(), Some("Budget 2009"));
    assert_eq!(m.info.author.as_deref(), Some("Ann Lee; Bo Chan"));
    assert_eq!(m.info.keywords.as_deref(), Some("budget, 2009"));
    assert_eq!(
        m.info.creator.as_deref(),
        Some("PScript5.dll Version 5.2.2")
    );
    assert_eq!(m.created.as_deref(), Some("D:20090401100000+02'00'"));
    let format = m.fields.iter().find(|f| f.ns == DC && f.name == "format");
    assert_eq!(
        format.map(|f| f.value.clone()),
        Some(Value::Text("application/pdf".into()))
    );
    p.set_info(&Info {
        title: Some("Budget 2010".into()),
        keywords: Some("budget; 2010".into()),
        ..Default::default()
    })
    .unwrap();
    let (back, bytes) = reopened(&mut p);
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    assert_eq!(
        xmp_value(&xmp, DC, "title").as_deref(),
        Some("Budget 2010 | Budget 2010 | Haushalt 2009")
    );
    assert_eq!(
        xmp_value(&xmp, PDF, "Keywords").as_deref(),
        Some("budget; 2010")
    );
    assert_eq!(
        xmp_value(&xmp, DC, "subject").as_deref(),
        Some("budget | 2010")
    );
    assert_eq!(
        xmp_value(&xmp, DC, "creator").as_deref(),
        Some("Ann Lee | Bo Chan")
    );
    assert_eq!(
        stored_info(&bytes, "Author").as_deref(),
        Some("Ann Lee; Bo Chan")
    );
    // As written: the padding, the filter's instruction, the IDs, the producer's attribute.
    for kept in [
        "<?adobe-xap-filters esc=\"CRLF\"?>",
        "xapMM:DocumentID='uuid:aaaa-bbbb'",
        "pdf:Producer='Acrobat Distiller 9.0.0 (Windows)'",
        "dc:format='application/pdf'",
        &" ".repeat(100),
    ] {
        assert!(xmp.contains(kept), "{kept} is gone: {xmp}");
    }
    assert!(!xmp.contains("pdf:Keywords='budget, 2009'"), "{xmp}");
    assert_eq!(back.info().title.as_deref(), Some("Budget 2010"));
}

/// Structures, comments, another program's schema and namespaces declared on the outer
/// elements stay as written when other properties change; the XMP's other fields are
/// listed, a structure by its text, and can be changed, added and removed, a structure only
/// removed.
#[test]
fn the_xmps_other_fields_are_seen_changed_added_and_removed() {
    let mut p = document(&[("Title", "Thesis")], Some(PDFTEX));
    let m = p.metadata();
    let shown = |m: &limarepdf_core::metadata::Metadata, label: &str| {
        (m.fields.iter())
            .find(|f| f.label() == label)
            .map(|f| f.value.shown())
    };
    assert_eq!(shown(&m, "foo:Reviewer").as_deref(), Some("Dr. Ray"));
    assert_eq!(shown(&m, "pdfaid:part").as_deref(), Some("2"));
    assert_eq!(
        shown(&m, "xmpMM:History").as_deref(),
        Some("created 2025-05-01T08:00:00Z")
    );
    let history = m.fields.iter().find(|f| f.name == "History").unwrap();
    assert!(!history.value.editable());
    assert_eq!(history.value.with_shown("changed"), history.value);
    assert_eq!(history.group(), "Media management");
    assert!(!m.fields.iter().any(|f| f.ns == DC && f.name == "title"));

    p.set_info(&Info {
        author: Some("Kim Park".into()),
        ..Default::default()
    })
    .unwrap();
    let (mut back, bytes) = reopened(&mut p);
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    for kept in [
        HISTORY,
        "<!-- written by hand, as hyperxmp lays it out -->",
        "Dr. Ray",
    ] {
        assert!(xmp.contains(kept), "{kept} is gone: {xmp}");
    }
    assert_eq!(xmp_value(&xmp, DC, "creator").as_deref(), Some("Kim Park"));

    let mut m = back.metadata();
    m.fields
        .retain(|f| f.name != "History" && f.name != "conformance");
    for f in m.fields.iter_mut().filter(|f| f.ns == FOO) {
        f.value = f.value.with_shown("Dr. Kay");
    }
    m.fields.push(Field::new(
        PHOTOSHOP,
        "AuthorsPosition",
        Value::Text("Editor".into()),
    ));
    back.set_metadata(&m).unwrap();
    let (again, bytes) = reopened(&mut back);
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    assert_eq!(xmp_value(&xmp, FOO, "Reviewer").as_deref(), Some("Dr. Kay"));
    assert_eq!(
        xmp_value(&xmp, PHOTOSHOP, "AuthorsPosition").as_deref(),
        Some("Editor")
    );
    assert_eq!(xmp_value(&xmp, MM, "History"), None);
    assert_eq!(xmp_value(&xmp, PDFAID, "conformance"), None);
    assert_eq!(xmp_value(&xmp, PDFAID, "part").as_deref(), Some("2"));
    assert!(xmp.contains("ray@example.com"));
    assert_eq!(again.metadata().fields.len(), m.fields.len());

    // A field's name must be an XML name.
    let mut m = again.metadata();
    m.fields
        .push(Field::new(PHOTOSHOP, "two words", Value::Text("x".into())));
    let mut again = again;
    assert!(again.set_metadata(&m).is_err());
}

/// Where the two copies disagree, the one changed later by their dates is shown (the XMP's
/// metadata date against the document information's date of change), the document
/// information when that can't be told; a change then writes what is shown into both.
#[test]
fn the_newer_copy_is_shown_and_a_change_writes_it_into_both() {
    let xmp = |date: &str| {
        packet(&format!(
            r#"<dc:title><rdf:Alt><rdf:li xml:lang="x-default">XMP title</rdf:li></rdf:Alt></dc:title><xmp:MetadataDate>{date}</xmp:MetadataDate>"#
        ))
    };
    let info = [("Title", "Info title"), ("ModDate", "D:20250101000000Z")];
    let newer = document(&info, Some(&xmp("2025-06-01T00:00:00Z")));
    assert_eq!(newer.info().title.as_deref(), Some("XMP title"));
    let older = document(&info, Some(&xmp("2024-06-01T00:00:00Z")));
    assert_eq!(older.info().title.as_deref(), Some("Info title"));
    let undated = document(
        &[("Title", "Info title")],
        Some(&xmp("2025-06-01T00:00:00Z")),
    );
    assert_eq!(undated.info().title.as_deref(), Some("Info title"));

    let mut newer = newer;
    newer
        .set_info(&Info {
            author: Some("Lee".into()),
            ..Default::default()
        })
        .unwrap();
    let bytes = newer.to_bytes().unwrap();
    assert_eq!(stored_info(&bytes, "Title").as_deref(), Some("XMP title"));
    let (x, _) = stored_xmp(&bytes).unwrap();
    assert_eq!(xmp_value(&x, DC, "title").as_deref(), Some("XMP title"));
}

/// The dates in both copies: read from either, written to both; when the document was last
/// changed set at a time given, as a save does, with the XMP's metadata date. A document
/// without XMP gets no XMP for that.
#[test]
fn the_dates_are_kept_in_step() {
    let mut p = document(&[("Title", "Old title")], Some(ACROBAT));
    let m = p.metadata();
    assert_eq!(m.created.as_deref(), Some("D:20240301090000-05'00'"));
    assert_eq!(m.modified.as_deref(), Some("D:20240305102030-05'00'"));
    let t = FixedOffset::west_opt(5 * 3600)
        .unwrap()
        .with_ymd_and_hms(2026, 12, 27, 10, 15, 30)
        .unwrap();
    p.stamp_modified_at(t).unwrap();
    let (back, bytes) = reopened(&mut p);
    assert_eq!(
        stored_info(&bytes, "ModDate").as_deref(),
        Some("D:20261227101530-05'00'")
    );
    assert_eq!(
        stored_info(&bytes, "CreationDate").as_deref(),
        Some("D:20240301090000-05'00'")
    );
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    for name in ["ModifyDate", "MetadataDate"] {
        assert_eq!(
            xmp_value(&xmp, XMP, name).as_deref(),
            Some("2026-12-27T10:15:30-05:00"),
            "{name}"
        );
    }
    assert_eq!(
        xmp_value(&xmp, XMP, "CreateDate").as_deref(),
        Some("2024-03-01T09:00:00-05:00")
    );
    assert_eq!(
        back.metadata().modified.as_deref(),
        Some("D:20261227101530-05'00'")
    );
    assert_eq!(
        limarepdf_core::metadata::shown_date("D:20261227101530Z").map(|d| d.len()),
        Some(16)
    );

    let mut plain = document(&[("Title", "Old title")], None);
    plain.stamp_modified_at(t).unwrap();
    let bytes = plain.to_bytes().unwrap();
    assert_eq!(stored_xmp(&bytes), None);
    assert_eq!(
        stored_info(&bytes, "ModDate").as_deref(),
        Some("D:20261227101530-05'00'")
    );

    // A date the newer XMP shows is written another way (+00'00' for Z): the document
    // information's stays as it was written.
    let old = "D:20000101000000Z";
    let mut p = document(&[("CreationDate", old), ("ModDate", old)], None);
    p.set_info(&Info {
        title: Some("New".into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        p.metadata().created.as_deref(),
        Some("D:20000101000000+00'00'")
    );
    p.stamp_modified_at(t).unwrap();
    let bytes = p.to_bytes().unwrap();
    assert_eq!(stored_info(&bytes, "CreationDate").as_deref(), Some(old));
    let mut new = Pdf::new();
    new.insert_blank(0, 300.0, 200.0).unwrap();
    new.stamp_created().unwrap();
    let m = new.metadata();
    assert!(m.created.is_some() && m.created == m.modified);
}

/// A date without a time zone, as many programs write the document information's, is the
/// time where it was written, which isn't known: it keeps no zone in the XMP and back, so
/// it is shown as written, not moved by this computer's zone, once the XMP is the newer
/// copy (a change made in the app, not yet saved). Nor is it the same date as one at the same
/// time with a zone: a copy that disagrees so is written over.
#[test]
fn a_date_without_a_time_zone_keeps_none() {
    let info = [
        ("Title", "Report"),
        ("CreationDate", "D:20261020090000"),
        ("ModDate", "D:20250101000000Z"),
    ];
    let mut p = document(&info, None);
    let mut m = p.metadata();
    m.custom = custom(&[("Project", "Alpha")]);
    p.set_metadata(&m).unwrap();
    let (back, bytes) = reopened(&mut p);
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    assert_eq!(
        xmp_value(&xmp, XMP, "CreateDate").as_deref(),
        Some("2026-10-20T09:00:00")
    );
    let created = back.metadata().created;
    assert_eq!(created.as_deref(), Some("D:20261020090000"));
    let shown = limarepdf_core::metadata::shown_date("D:20261020090000");
    assert_eq!(shown.as_deref(), Some("2026-10-20 09:00"));

    // Another program's, read from the XMP, the newer copy.
    let dates = "<xmp:CreateDate>2026-10-20T09:00:00</xmp:CreateDate>\
                 <xmp:MetadataDate>2025-06-01T00:00:00Z</xmp:MetadataDate>";
    let older = [("Title", "Report"), ("ModDate", "D:20250101000000Z")];
    let p = document(&older, Some(&packet(dates)));
    assert_eq!(p.metadata().created.as_deref(), Some("D:20261020090000"));

    // The XMP's with a zone, from a program that took the time for UTC, and the copies as new
    // as each other: the document information's is shown, and a change writes it into the XMP,
    // so it is still the one shown once the XMP is the newer copy.
    let dates = "<xmp:CreateDate>2026-10-20T09:00:00Z</xmp:CreateDate>\
                 <xmp:MetadataDate>2025-01-01T00:00:00Z</xmp:MetadataDate>";
    let mut p = document(&info, Some(&packet(dates)));
    let mut m = p.metadata();
    assert_eq!(m.created.as_deref(), Some("D:20261020090000"));
    m.custom = custom(&[("Project", "Alpha")]);
    p.set_metadata(&m).unwrap();
    let (back, bytes) = reopened(&mut p);
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    assert_eq!(
        xmp_value(&xmp, XMP, "CreateDate").as_deref(),
        Some("2026-10-20T09:00:00")
    );
    assert_eq!(back.metadata().created.as_deref(), Some("D:20261020090000"));

    // The XMP's the newer copy: the document information's gets its zone.
    let dates = "<xmp:CreateDate>2026-10-20T09:00:00Z</xmp:CreateDate>\
                 <xmp:MetadataDate>2025-06-01T00:00:00Z</xmp:MetadataDate>";
    let mut p = document(&info, Some(&packet(dates)));
    let mut m = p.metadata();
    assert_eq!(m.created.as_deref(), Some("D:20261020090000+00'00'"));
    m.custom = custom(&[("Project", "Alpha")]);
    p.set_metadata(&m).unwrap();
    let bytes = p.to_bytes().unwrap();
    assert_eq!(
        stored_info(&bytes, "CreationDate").as_deref(),
        Some("D:20261020090000+00'00'")
    );
}

/// A document without XMP gets one at its first metadata change, holding both copies'
/// properties, stored plain as metadata.
#[test]
fn a_document_without_xmp_gets_one_at_its_first_change() {
    let mut p = document(&[("Title", "Only info"), ("Ref", "A-7")], None);
    p.set_info(&Info {
        author: Some("Lee".into()),
        ..Default::default()
    })
    .unwrap();
    let bytes = p.to_bytes().unwrap();
    let (xmp, compressed) = stored_xmp(&bytes).unwrap();
    assert!(!compressed);
    assert_eq!(xmp_value(&xmp, DC, "title").as_deref(), Some("Only info"));
    assert_eq!(xmp_value(&xmp, DC, "creator").as_deref(), Some("Lee"));
    assert_eq!(xmp_value(&xmp, PDFX, "Ref").as_deref(), Some("A-7"));
    assert!(xmp_value(&xmp, XMP, "MetadataDate").is_some());
    let doc = lopdf::Document::load_mem(&bytes).unwrap();
    let id = doc
        .catalog()
        .unwrap()
        .get(b"Metadata")
        .unwrap()
        .as_reference()
        .unwrap();
    let d = &doc.get_object(id).unwrap().as_stream().unwrap().dict;
    assert_eq!(d.get(b"Type").unwrap().as_name().unwrap(), b"Metadata");
    assert_eq!(d.get(b"Subtype").unwrap().as_name().unwrap(), b"XML");
}

/// A template holds what documents share (#255, Q2 A): the author, subject, keywords,
/// custom properties, copyright and other fields, a structure as written; never the title,
/// the dates, the program that made it, the IDs or the PDF/A claim. Applied, its fields
/// replace those of the same names and the rest stay: the other document keeps its title,
/// its own custom property and its own IDs.
#[test]
fn templates_hold_what_documents_share() {
    let mut src = document(&[("Title", "Thesis"), ("Client", "Acme")], Some(PDFTEX));
    let mut m = src.metadata();
    m.info.author = Some("Firm LLP".into());
    m.info.keywords = Some("law, contracts".into());
    let rights = [
        Field::new(RIGHTS, "Marked", Value::Text("True".into())),
        Field::new(
            DC,
            "rights",
            Value::Lang(vec![("x-default".into(), "© 2026 Firm LLP".into())]),
        ),
        Field::new(
            RIGHTS,
            "WebStatement",
            Value::Text("https://example.com/rights".into()),
        ),
    ];
    m.fields.extend(rights.clone());
    src.set_metadata(&m).unwrap();
    let t = src.template_of(&src.metadata());
    assert_eq!(t.author.as_deref(), Some("Firm LLP"));
    assert_eq!(t.custom, custom(&[("Client", "Acme")]));
    let mut labels: Vec<String> = t.fields.iter().map(Field::label).collect();
    labels.sort();
    for left_out in [
        "xmpMM:History",
        "pdfaid:part",
        "dc:title",
        "xmp:CreatorTool",
    ] {
        assert!(
            !labels.iter().any(|l| l == left_out),
            "{left_out} in {labels:?}"
        );
    }
    for kept in [
        "foo:Reviewer",
        "xmpRights:Marked",
        "dc:rights",
        "Iptc4xmpCore:CreatorContactInfo",
    ] {
        assert!(labels.iter().any(|l| l == kept), "{kept} not in {labels:?}");
    }

    let file = t.to_xmp();
    let read = Template::read(&file).unwrap();
    assert_eq!(read.author, t.author);
    assert_eq!(read.keywords, t.keywords);
    assert_eq!(read.custom, t.custom);
    let mut read_labels: Vec<String> = read.fields.iter().map(Field::label).collect();
    read_labels.sort();
    assert_eq!(read_labels, labels);

    let ids = packet(
        r#"<dc:title><rdf:Alt><rdf:li xml:lang="x-default">Report 7</rdf:li></rdf:Alt></dc:title><pdfx:Owner>Kim</pdfx:Owner><pdfx:Client>Zeta</pdfx:Client>"#,
    )
    .replace(
        "</rdf:Description>",
        r#"</rdf:Description><rdf:Description rdf:about="" xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/"><xmpMM:DocumentID>uuid:own-id</xmpMM:DocumentID></rdf:Description>"#,
    );
    let mut other = document(&[("Title", "Report 7"), ("Owner", "Kim")], Some(&ids));
    let mut m = other.metadata();
    m.take_template(&read);
    other.set_metadata(&m).unwrap();
    let (back, bytes) = reopened(&mut other);
    let got = back.metadata();
    assert_eq!(got.info.title.as_deref(), Some("Report 7"));
    assert_eq!(got.info.author.as_deref(), Some("Firm LLP"));
    assert_eq!(got.custom, custom(&[("Owner", "Kim"), ("Client", "Acme")]));
    let (xmp, _) = stored_xmp(&bytes).unwrap();
    assert!(xmp.contains("uuid:own-id"));
    assert!(xmp.contains("ray@example.com"), "{xmp}");
    assert_eq!(
        xmp_value(&xmp, IPTC, "CreatorContactInfo").as_deref(),
        Some("")
    );
    assert_eq!(
        xmp_value(&xmp, RIGHTS, "WebStatement").as_deref(),
        Some("https://example.com/rights")
    );
    // Another app's template with a title and IDs: those aren't taken.
    let acrobat = Template::read(ACROBAT.as_bytes()).unwrap();
    assert_eq!(acrobat.author.as_deref(), Some("Ann Lee"));
    assert!(!acrobat
        .fields
        .iter()
        .any(|f| f.ns == MM || f.ns == DC && f.name == "title"));
    assert!(Template::read(b"not a template").is_err());
}

/// Compressed XMP is read; once changed, it is stored plain. UTF-16 XMP is read and stored
/// as UTF-16 again.
#[test]
fn compressed_and_utf16_xmp_are_read_and_written() {
    let mut s = Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        ACROBAT.as_bytes().to_vec(),
    );
    s.compress().unwrap();
    assert!(s.dict.has(b"Filter"));
    let mut p = document_with(&[], Some(s));
    assert_eq!(p.info().title.as_deref(), Some("Old title"));
    let (_, compressed) = stored_xmp(&p.to_bytes().unwrap()).unwrap();
    assert!(
        compressed,
        "compressed XMP is left as it is until it changes"
    );
    p.set_info(&Info {
        title: Some("New".into()),
        ..Default::default()
    })
    .unwrap();
    let (xmp, compressed) = stored_xmp(&p.to_bytes().unwrap()).unwrap();
    assert!(!compressed);
    assert_eq!(xmp_value(&xmp, DC, "title").as_deref(), Some("New"));

    let mut utf16 = vec![0xFE, 0xFF];
    for u in ACROBAT.encode_utf16() {
        utf16.extend_from_slice(&u.to_be_bytes());
    }
    let s = Stream::new(dictionary! { "Type" => "Metadata" }, utf16).with_compression(false);
    let mut p = document_with(&[], Some(s));
    assert_eq!(p.info().author.as_deref(), Some("Ann Lee"));
    p.set_info(&Info {
        title: Some("Nouveau titre".into()),
        ..Default::default()
    })
    .unwrap();
    let stored = stored_xmp_bytes(&p.to_bytes().unwrap());
    assert_eq!(&stored[..2], &[0xFE, 0xFF]);
    let (pairs, _) = stored.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|&pair| u16::from_be_bytes(pair)).collect();
    let text = String::from_utf16(&units).unwrap();
    assert_eq!(
        xmp_value(&text, DC, "title").as_deref(),
        Some("Nouveau titre")
    );
}

/// XMP that can't be read, or that expands past the 4 MiB LimarePDF reads, is left as it is;
/// the document information still changes, and the reason is given.
#[test]
fn xmp_that_cant_be_read_is_left_as_it_is() {
    let broken = "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF>not closed";
    let mut p = document(&[("Title", "Old")], Some(broken));
    assert!(p.metadata().unreadable.is_some());
    p.set_info(&Info {
        title: Some("New".into()),
        ..Default::default()
    })
    .unwrap();
    let bytes = p.to_bytes().unwrap();
    assert_eq!(stored_info(&bytes, "Title").as_deref(), Some("New"));
    assert_eq!(stored_xmp(&bytes).unwrap().0, broken);

    let mut s = Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        vec![b' '; 5 << 20],
    );
    s.compress().unwrap();
    let mut p = document_with(&[("Title", "Old")], Some(s));
    let why = p.metadata().unreadable.unwrap();
    assert!(why.contains("larger"), "{why}");
    p.set_info(&Info {
        title: Some("New".into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(p.info().title.as_deref(), Some("New"));
    assert_eq!(stored_xmp_bytes(&p.to_bytes().unwrap()).len(), 5 << 20);
}

/// An encrypted document's metadata changes and reads back with its password.
#[test]
fn an_encrypted_documents_metadata_changes() {
    let mut p = document(&[("Title", "Old title")], Some(ACROBAT));
    let mut m = p.metadata();
    m.custom.push(("Case".into(), "77".into()));
    p.set_metadata(&m).unwrap();
    p.set_encryption(Some(Encryption {
        user_password: "user".into(),
        owner_password: "owner".into(),
        cipher: Cipher::Aes256,
        restrictions: Restrictions::default(),
    }));
    let bytes = p.to_bytes().unwrap();
    let back = Pdf::from_bytes(&bytes, Some("user")).unwrap();
    let m = back.metadata();
    assert_eq!(m.unreadable, None);
    assert_eq!(m.custom, custom(&[("Project", "Alpha"), ("Case", "77")]));
    assert_eq!(m.info.title.as_deref(), Some("Old title"));
}

/// Remove hidden information takes the custom properties with the rest of the metadata, in
/// both copies.
#[test]
fn removing_hidden_information_takes_custom_properties() {
    let mut p = document(&[("Title", "Old title")], Some(ACROBAT));
    let mut m = p.metadata();
    m.custom.push(("Walrus".into(), "Walrus custom".into()));
    p.set_metadata(&m).unwrap();
    p.remove_hidden(&[Hidden::Metadata]).unwrap();
    assert_eq!(p.metadata(), Default::default());
    Saved::of(&mut p).assert_gone(&["Walrus custom", "Alpha", "Old title"]);
}

/// A document saying it is PDF/A-1 by a prefix of its own (`a:part="1"`) keeps PDF 1.4's
/// layout when saved: the XMP is read as XMP, not searched for `pdfaid:part`.
#[test]
fn a_pdfa_1_claim_is_read_whatever_its_prefix() {
    let claim = r#"<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:a="http://www.aiim.org/pdfa/ns/id/" a:part="1" a:conformance="B"/></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#;
    let mut p = document(&[("Title", "Archive")], Some(claim));
    // Past the few objects a save writes both ways, keeping the smaller.
    for _ in 0..40 {
        p.insert_blank(0, 300.0, 200.0).unwrap();
    }
    let bytes = p.to_bytes().unwrap();
    let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    assert!(!has(b"/ObjStm") && !has(b"/XRef"), "packed as PDF 1.5 is");
}

/// Poppler reads the properties, the custom properties and the XMP LimarePDF wrote
/// (`pdfinfo -custom`, `pdfinfo -meta`), and qpdf finds nothing wrong in the file
/// (`qpdf --check`). Opt-in (G6): needs Poppler and qpdf.
#[test]
#[ignore = "needs Poppler and qpdf"]
fn cross_check_metadata_with_poppler_and_qpdf() {
    let mut p = document(&[("Title", "Old title")], Some(ACROBAT));
    let mut m = p.metadata();
    m.info.title = Some("Walrus report".into());
    m.info.author = Some("Ann Lee; Bo Kim".into());
    m.custom = custom(&[("Project", "Alpha"), ("Client", "Café Nord")]);
    let web = Value::Text("https://example.com/rights".into());
    m.fields.push(Field::new(RIGHTS, "WebStatement", web));
    p.set_metadata(&m).unwrap();
    let dir = crate::common::tool::Scratch::new("metadata");
    let path = dir.join("metadata.pdf");
    std::fs::write(&path, p.to_bytes().unwrap()).unwrap();
    let pdfinfo = |option: &str| {
        let mut c = std::process::Command::new("pdfinfo");
        c.args(["-enc", "UTF-8", option]).arg(&path);
        let out = crate::common::tool::output(&mut c).expect("pdfinfo");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let info = pdfinfo("-custom");
    let value = |key: &str| {
        let line = info.lines().find(|l| l.starts_with(&format!("{key}:")));
        line.map(|l| l[key.len() + 1..].trim().to_string())
    };
    assert_eq!(value("Title").as_deref(), Some("Walrus report"), "{info}");
    assert_eq!(
        value("Author").as_deref(),
        Some("Ann Lee; Bo Kim"),
        "{info}"
    );
    assert_eq!(value("Project").as_deref(), Some("Alpha"), "{info}");
    assert_eq!(value("Client").as_deref(), Some("Café Nord"), "{info}");
    let xmp = pdfinfo("-meta");
    assert_eq!(
        xmp_value(&xmp, DC, "title").as_deref(),
        Some("Walrus report"),
        "{xmp}"
    );
    assert_eq!(
        xmp_value(&xmp, PDFX, "Project").as_deref(),
        Some("Alpha"),
        "{xmp}"
    );
    let web = xmp_value(&xmp, RIGHTS, "WebStatement");
    assert_eq!(web.as_deref(), Some("https://example.com/rights"), "{xmp}");
    let mut c = std::process::Command::new("qpdf");
    c.arg("--check").arg(&path);
    let out = crate::common::tool::output(&mut c).expect("qpdf");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        said.contains("No syntax or stream encoding errors found"),
        "{said}"
    );
}
