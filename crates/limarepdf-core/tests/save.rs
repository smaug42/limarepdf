//! Saving replaces files safely.

use crate::common::tool;

use limarepdf_core::Pdf;
use tool::Scratch;

fn pages(n: usize) -> Pdf {
    let mut p = Pdf::new();
    for i in 0..n {
        p.insert_blank(i, 300.0, 200.0).unwrap();
    }
    p
}

#[test]
fn replaces_a_file_and_leaves_nothing_behind() {
    let dir = Scratch::new("save-replace");
    let path = dir.join("doc.pdf");
    pages(1).save(&path).unwrap();
    pages(3).save(&path).unwrap();
    let back = Pdf::from_bytes(&std::fs::read(&path).unwrap(), None).unwrap();
    assert_eq!(back.page_count(), 3);
    let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(names.len(), 1, "a temporary file was left behind");
}

/// Reader usage rights (`/Perms /UR3`, `/UR`) are signed over the file's bytes as they were,
/// which a whole save rewrites: they go, as Acrobat takes them away, and a certification stays.
/// The document open keeps them.
#[test]
fn a_whole_save_takes_reader_usage_rights_away() {
    use lopdf::{dictionary, Dictionary, Object};
    let sig = |p: &mut Pdf, how: &str| {
        let r = dictionary! { "Type" => "SigRef", "TransformMethod" => how };
        p.doc.add_object(dictionary! {
            "Type" => "Sig", "Filter" => "Adobe.PPKLite",
            "Reference" => vec![Object::Dictionary(r)],
        })
    };
    let signed = |p: &Pdf| {
        let sigs = (p.doc.objects.values()).filter_map(|o| o.as_dict().ok());
        let sigs =
            sigs.filter(|d| d.get(b"Type").and_then(Object::as_name).ok() == Some(&b"Sig"[..]));
        let refs = sigs.flat_map(|d| d.get(b"Reference").and_then(Object::as_array));
        let mut how: Vec<String> = (refs.flatten())
            .filter_map(|r| {
                r.as_dict()
                    .ok()?
                    .get(b"TransformMethod")
                    .ok()?
                    .as_name()
                    .ok()
            })
            .map(|n| String::from_utf8_lossy(n).into_owned())
            .collect();
        how.sort();
        how
    };
    let perms = |p: &Pdf| {
        let c = p.doc.catalog().unwrap();
        let d = c
            .get(b"Perms")
            .ok()
            .map(|o| p.doc.dereference(o).unwrap().1.clone());
        let d = d.map(|o| o.as_dict().unwrap().clone());
        let mut keys: Vec<String> = (d.iter().flat_map(Dictionary::iter))
            .map(|(k, _)| String::from_utf8_lossy(k).into_owned())
            .collect();
        keys.sort();
        (d.is_some(), keys)
    };
    for (rights, apart, left) in [
        (
            &["UR3", "DocMDP"][..],
            false,
            (true, vec!["DocMDP".to_string()]),
        ),
        (&["UR3", "UR"][..], true, (false, vec![])),
    ] {
        let mut p = pages(1);
        let mut d = Dictionary::new();
        for k in rights {
            let s = sig(&mut p, k);
            d.set(*k, s);
        }
        let d = match apart {
            true => Object::Reference(p.doc.add_object(d)),
            false => Object::Dictionary(d),
        };
        p.doc.catalog_mut().unwrap().set("Perms", d);
        let before = (perms(&p), signed(&p));
        let back = Pdf::from_bytes(&p.to_bytes().unwrap(), None).unwrap();
        assert_eq!(perms(&back), left, "{rights:?}");
        let kept: Vec<String> = left.1.clone();
        assert_eq!(signed(&back), kept, "{rights:?}: their signatures go too");
        assert_eq!(
            (perms(&p), signed(&p)),
            before,
            "{rights:?}: the document open keeps them"
        );
    }
}

#[test]
fn a_failed_save_creates_nothing() {
    let dir = Scratch::new("save-fail");
    let path = dir.join("missing").join("doc.pdf");
    assert!(pages(1).save(&path).is_err());
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn keeps_permissions_and_follows_links() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Scratch::new("save-unix");
    let path = dir.join("doc.pdf");
    pages(1).save(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let link = dir.join("link.pdf");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    pages(2).save(&link).unwrap();
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let back = Pdf::from_bytes(&std::fs::read(&path).unwrap(), None).unwrap();
    assert_eq!(back.page_count(), 2);
}
