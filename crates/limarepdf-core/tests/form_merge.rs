//! Merging keeps form fields fillable (#235): each added file's fields join the document's
//! form with their values, drawings, groups and scripts. A top-level name the document has
//! already is renamed `name-2`, and so is what names it in the file's scripts and actions;
//! the file's fonts stay its own beside the document's of the same name, and so does its
//! form's default look. Its signed signatures are drawn onto their pages, its empty ones
//! stay fields. An XFA-only file adds nothing; an XFA-only document takes no fields.

use crate::common;

use common::saved::{tools, Saved};
use limarepdf_core::{Align, Field, FieldFont, FieldKind, FieldValue, NewField, Pdf};
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream, StringFormat};

type Id = (u32, u16);

/// A field's box at the top of the page, and one below it.
const TOP: [f32; 4] = [10.0, 10.0, 150.0, 30.0];
const BELOW: [f32; 4] = [10.0, 40.0, 150.0, 60.0];

fn page() -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    p
}

/// A field of `kind` named `name` on the first page.
fn add(p: &mut Pdf, kind: NewField, rect: [f32; 4], name: &str) -> Id {
    let id = p.add_form_field(0, kind, rect, None).unwrap();
    let mut props = p.field_properties(id).unwrap();
    props.name = name.into();
    p.set_field_properties(id, &props).unwrap();
    id
}

fn text(s: &str) -> FieldValue {
    FieldValue::Text(s.into())
}

fn choice(s: &str) -> FieldValue {
    FieldValue::Choice(vec![s.into()])
}

fn string(s: &str) -> Object {
    Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
}

/// An application form filled in by `who`: a name, a ticked agreement, a size chosen in a
/// radio group of two, and a city and a postal code below "address".
fn application(who: &str) -> Pdf {
    let mut p = page();
    add(&mut p, NewField::Text, TOP, "name");
    let tick = [10.0, 40.0, 24.0, 54.0];
    add(&mut p, NewField::Checkbox, tick, "agree");
    add(&mut p, NewField::Radio, [10.0, 60.0, 24.0, 74.0], "size");
    let at = [30.0, 60.0, 44.0, 74.0];
    p.add_form_field(0, NewField::Radio, at, Some("size"))
        .unwrap();
    let (city, zip) = ([10.0, 80.0, 150.0, 100.0], [10.0, 110.0, 150.0, 130.0]);
    add(&mut p, NewField::Text, city, "address.city");
    add(&mut p, NewField::Text, zip, "address.zip");
    p.set_field("name", text(who)).unwrap();
    p.set_field("agree", FieldValue::Check(true)).unwrap();
    p.set_field("size", choice("Choice2")).unwrap();
    p.set_field("address.city", text(&format!("{who}ville")))
        .unwrap();
    p
}

fn field(p: &Pdf, name: &str) -> Field {
    let all = p.form_fields();
    let names: Vec<String> = all.iter().map(|f| f.name.clone()).collect();
    (all.into_iter().find(|f| f.name == name)).unwrap_or_else(|| panic!("no {name} in {names:?}"))
}

fn names(p: &Pdf) -> Vec<String> {
    p.form_fields().into_iter().map(|f| f.name).collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|&(a, b)| (a.into(), b.into())).collect()
}

fn dict(p: &Pdf, id: Id) -> &Dictionary {
    p.doc.get_dictionary(id).unwrap()
}

fn dict_mut(p: &mut Pdf, id: Id) -> &mut Dictionary {
    p.doc.get_dictionary_mut(id).unwrap()
}

/// The form's dictionary object.
fn form_id(p: &Pdf) -> ObjectId {
    let form = p.doc.catalog().unwrap().get(b"AcroForm").unwrap();
    form.as_reference().unwrap()
}

fn form(p: &Pdf) -> &Dictionary {
    let form = p.doc.catalog().unwrap().get(b"AcroForm").unwrap();
    p.doc.dereference(form).unwrap().1.as_dict().unwrap()
}

fn resolved<'a>(p: &'a Pdf, o: &'a Object) -> &'a Object {
    p.doc.dereference(o).unwrap().1
}

/// The object `d` holds under `key`, through a reference.
fn entry<'a>(p: &'a Pdf, d: &'a Dictionary, key: &[u8]) -> &'a Object {
    resolved(p, d.get(key).unwrap())
}

/// The text of a script action (`/JS`), as a string or a stream.
fn script(p: &Pdf, action: &Object) -> String {
    let js = resolved(p, action).as_dict().unwrap().get(b"JS").unwrap();
    match resolved(p, js) {
        Object::String(s, _) => String::from_utf8_lossy(s).into_owned(),
        Object::Stream(s) => {
            String::from_utf8_lossy(&s.decompressed_content().unwrap_or(s.content.clone()))
                .into_owned()
        }
        o => panic!("no script: {o:?}"),
    }
}

/// The document's scripts (`/Names /JavaScript`): each name with its script.
fn scripts(p: &Pdf) -> Vec<(String, String)> {
    let Ok(names) = p.doc.catalog().unwrap().get(b"Names") else {
        return Vec::new();
    };
    let names = resolved(p, names).as_dict().unwrap();
    let Ok(tree) = names.get(b"JavaScript") else {
        return Vec::new();
    };
    let tree = resolved(p, tree).as_dict().unwrap();
    let list = resolved(p, tree.get(b"Names").unwrap()).as_array().unwrap();
    (list.chunks(2))
        .map(|kv| {
            let k = String::from_utf8_lossy(kv[0].as_str().unwrap()).into_owned();
            (k, script(p, &kv[1]))
        })
        .collect()
}

/// Gives the document a script named `name`.
fn add_script(p: &mut Pdf, name: &str, js: &str) {
    let action = p.doc.add_object(dictionary! {
        "S" => "JavaScript", "JS" => string(js),
    });
    let tree = dictionary! { "Names" => vec![string(name), action.into()] };
    let names = dictionary! { "JavaScript" => tree };
    p.doc.catalog_mut().unwrap().set("Names", names);
}

fn need_appearances(p: &Pdf) -> bool {
    (form(p).get(b"NeedAppearances").ok()).is_some_and(|o| o.as_bool().unwrap_or(false))
}

/// A form made for Adobe Reader alone: its page a placeholder, its fields in XML only.
fn xfa_only() -> Pdf {
    let mut x = page();
    let xdp = Object::string_literal("<xdp/>");
    let xfa = dictionary! { "Fields" => Vec::<Object>::new(), "XFA" => xdp };
    x.doc.catalog_mut().unwrap().set("AcroForm", xfa);
    assert!(x.xfa_only());
    x
}

/// Two copies of a form, each filled in by someone else, merged: the second's top-level
/// fields renamed, as the first has their names, groups and fields below them with them;
/// each keeps its answers and is filled in apart, after a save too.
#[test]
fn two_copies_of_a_form_merged_are_both_fillable_with_their_answers() {
    let mut p = application("Ada");
    let joined = p.append(vec![application("Grace")]).unwrap();
    assert_eq!(joined.len(), 1);
    let want = [
        ("name", "name-2"),
        ("agree", "agree-2"),
        ("size", "size-2"),
        ("address", "address-2"),
    ];
    assert_eq!(joined[0].renamed, pairs(&want));
    assert!(joined[0].signatures_drawn.is_empty());
    let all = [
        "name",
        "agree",
        "size",
        "address.city",
        "address.zip",
        "name-2",
        "agree-2",
        "size-2",
        "address-2.city",
        "address-2.zip",
    ];
    assert_eq!(names(&p), all);
    let answers = |p: &Pdf| {
        assert_eq!(field(p, "name").value, text("Ada"));
        assert_eq!(field(p, "name-2").value, text("Grace"));
        assert_eq!(field(p, "agree-2").value, FieldValue::Check(true));
        assert_eq!(field(p, "size").value, choice("Choice2"));
        assert_eq!(field(p, "address-2.city").value, text("Graceville"));
    };
    answers(&p);
    assert_eq!(field(&p, "size-2").value, choice("Choice2"));
    for name in ["name-2", "agree-2", "size-2", "address-2.zip"] {
        let widgets = field(&p, name).widgets;
        assert!(widgets.iter().all(|w| w.page == 1), "{name}");
    }
    assert_eq!(field(&p, "size-2").widgets.len(), 2);
    assert_eq!(field(&p, "size-2").kind, FieldKind::Radio);

    // Filled in apart.
    p.set_field("address-2.zip", text("V8W 1A1")).unwrap();
    p.set_field("size-2", choice("Choice1")).unwrap();
    assert_eq!(field(&p, "size").value, choice("Choice2"));
    assert_eq!(field(&p, "address.zip").value, text(""));
    let saved = Saved::of(&mut p);
    saved.assert_kept(&["V8W 1A1", "Graceville", "Adaville"]);
    assert!(saved.unreachable().is_empty(), "{:?}", saved.unreachable());
    let mut back = Pdf::from_bytes(&saved.bytes, None).unwrap();
    answers(&back);
    assert_eq!(field(&back, "size-2").value, choice("Choice1"));
    back.set_field("name-2", text("Linus")).unwrap();
    assert_eq!(field(&back, "name").value, text("Ada"));
}

/// Files added together, in the middle: each its own names, the second's `name-3`; a file
/// whose names are free keeps them.
#[test]
fn files_added_together_each_get_names_of_their_own_where_they_go() {
    let mut p = application("Ada");
    p.insert_blank(1, 300.0, 200.0).unwrap();
    let joined = p
        .insert_pages(1, vec![application("Grace"), application("Linus")])
        .unwrap();
    assert_eq!(joined[0].renamed[0], ("name".into(), "name-2".into()));
    assert_eq!(joined[1].renamed[0], ("name".into(), "name-3".into()));
    assert_eq!(field(&p, "name-2").widgets[0].page, 1);
    assert_eq!(field(&p, "name-3").widgets[0].page, 2);
    assert_eq!(field(&p, "name-3").value, text("Linus"));
    assert_eq!(p.page_count(), 4);

    let mut other = page();
    add(&mut other, NewField::Text, TOP, "phone");
    let joined = p.append(vec![other]).unwrap();
    assert!(joined[0].renamed.is_empty());
    assert_eq!(field(&p, "phone").widgets[0].page, 4);
}

/// A document without a form gains the added file's, its names kept.
#[test]
fn a_document_without_a_form_gains_the_added_files() {
    let mut p = page();
    assert!(p.form_fields().is_empty());
    let joined = p.append(vec![application("Grace")]).unwrap();
    assert!(joined[0].renamed.is_empty());
    assert_eq!(field(&p, "name").value, text("Grace"));
    p.set_field("name", text("Ada")).unwrap();
    Saved::of(&mut p).assert_kept(&["Ada"]);
}

/// The added form's fonts stay its own where the document's form names another font alike
/// (Courier under Helvetica's usual name), and its default look (its text right-aligned)
/// stays with its fields; two copies of a form share their fonts.
#[test]
fn an_added_forms_fonts_and_default_look_stay_its_own() {
    let mut p = page();
    let mine = add(&mut p, NewField::Text, TOP, "mine");
    let courier = p.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier",
    });
    let mine_form = form_id(&p);
    let dr = dictionary! { "Font" => dictionary! { "Helv" => courier } };
    p.doc.get_dictionary_mut(mine_form).unwrap().set("DR", dr);
    let font = p.field_properties(mine).unwrap().look.font;
    assert_eq!(font, FieldFont::Courier);

    let mut other = application("Grace");
    let name = field(&other, "name").widgets[0].id;
    let da = dict(&other, name).get(b"DA").unwrap().clone();
    dict_mut(&mut other, name).remove(b"DA");
    let theirs = form_id(&other);
    let d = other.doc.get_dictionary_mut(theirs).unwrap();
    d.set("DA", da);
    d.set("Q", 2);
    let align = other.field_properties(name).unwrap().look.align;
    assert_eq!(align, Align::Right);

    p.append(vec![other]).unwrap();
    let name = field(&p, "name").widgets[0].id;
    let look = p.field_properties(name).unwrap().look;
    assert_eq!(look.font, FieldFont::Helvetica);
    assert_eq!(look.align, Align::Right);
    let mine = p.field_properties(mine).unwrap().look;
    assert_eq!((mine.font, mine.align), (FieldFont::Courier, Align::Left));
    p.set_field("name", text("Linus")).unwrap();
    Saved::of(&mut p).assert_kept(&["Linus"]);

    // Two copies share the form's fonts.
    let font_count = |p: &Pdf| {
        let dr = entry(p, form(p), b"DR").as_dict().unwrap();
        entry(p, dr, b"Font").as_dict().unwrap().len()
    };
    let mut p = application("Ada");
    let before = font_count(&p);
    p.append(vec![application("Grace")]).unwrap();
    assert_eq!(font_count(&p), before);
}

/// A renamed field is named by its new name in its file's scripts (quoted, and in a
/// calculation's simplified field notation), its reset and hide actions; a name that only
/// begins alike is left. The file's document scripts come along, one whose name the document
/// has renamed `-2`; its calculation order follows the document's.
#[test]
fn scripts_and_actions_name_a_renamed_field_by_its_new_name() {
    let mut p = page();
    add(&mut p, NewField::Text, TOP, "price");
    add_script(&mut p, "helpers", "function mine() { return 1; }");

    let mut other = page();
    add(&mut other, NewField::Text, TOP, "price");
    let total = add(&mut other, NewField::Text, BELOW, "total");
    let js = "/** BVCALC price * 2 EVCALC **/ event.value = getField(\"price\").value * 2; \
              var b = this.getField('price.part'); app.alert(\"priceless\");";
    let aa = dictionary! {
        "C" => dictionary! { "S" => "JavaScript", "JS" => string(js) },
        "U" => dictionary! { "S" => "ResetForm", "Fields" => vec![string("price")] },
        "D" => dictionary! { "S" => "Hide", "T" => string("price") },
    };
    dict_mut(&mut other, total).set("AA", aa);
    let co = other.doc.add_object(vec![Object::Reference(total)]);
    let theirs = form_id(&other);
    other.doc.get_dictionary_mut(theirs).unwrap().set("CO", co);
    let helper = "function f() { return getField(\"price\"); }";
    add_script(&mut other, "helpers", helper);

    let joined = p.append(vec![other]).unwrap();
    assert_eq!(joined[0].renamed, pairs(&[("price", "price-2")]));
    assert_eq!(names(&p), ["price", "price-2", "total"]);
    let total = field(&p, "total").widgets[0].id;
    let aa = entry(&p, dict(&p, total), b"AA").as_dict().unwrap();
    let want = "/** BVCALC price\\-2 * 2 EVCALC **/ event.value = getField(\"price-2\").value * \
                2; var b = this.getField('price-2.part'); app.alert(\"priceless\");";
    assert_eq!(script(&p, aa.get(b"C").unwrap()), want);
    let reset = entry(&p, aa, b"U").as_dict().unwrap();
    let reset = entry(&p, reset, b"Fields").as_array().unwrap();
    assert_eq!(reset[0].as_str().unwrap(), b"price-2");
    let hide = entry(&p, aa, b"D").as_dict().unwrap();
    assert_eq!(hide.get(b"T").unwrap().as_str().unwrap(), b"price-2");

    let mut got = scripts(&p);
    got.sort();
    let followed = "function f() { return getField(\"price-2\"); }";
    let want = [
        ("helpers", "function mine() { return 1; }"),
        ("helpers-2", followed),
    ];
    assert_eq!(got, pairs(&want));
    let co = entry(&p, form(&p), b"CO").as_array().unwrap();
    assert_eq!(co, &[Object::Reference(total)]);
    Saved::of(&mut p).assert_kept(&["price-2"]);
}

/// A value with no drawing of its own is drawn as it joins; one LimarePDF can't draw (Hebrew
/// in a field) asks other readers to draw the form's fields.
#[test]
fn missing_drawings_are_drawn_and_other_readers_asked_for_the_rest() {
    let undrawn = |value: Option<&[u8]>| {
        let mut other = page();
        let w = add(&mut other, NewField::Text, TOP, "name");
        other.set_field("name", text("Grace")).unwrap();
        if let Some(v) = value {
            let v = Object::String(v.to_vec(), StringFormat::Hexadecimal);
            dict_mut(&mut other, w).set("V", v);
        }
        dict_mut(&mut other, w).remove(b"AP");
        let theirs = form_id(&other);
        let d = other.doc.get_dictionary_mut(theirs).unwrap();
        d.set("NeedAppearances", true);
        other
    };
    let mut p = page();
    p.append(vec![undrawn(None)]).unwrap();
    let w = field(&p, "name").widgets[0].id;
    assert!(dict(&p, w).has(b"AP"));
    assert!(!need_appearances(&p));

    let hebrew = [0xFE, 0xFF, 0x05, 0xE9, 0x05, 0xDC, 0x05, 0xD5, 0x05, 0xDD];
    let mut p = page();
    p.append(vec![undrawn(Some(&hebrew))]).unwrap();
    assert!(need_appearances(&p));
}

/// A signed signature field's signature covers only its own file: it is drawn onto its page
/// and the field goes. An empty signature field stays a field to sign.
#[test]
fn a_signed_signature_is_drawn_onto_its_page_and_an_empty_one_stays_a_field() {
    let mut other = page();
    let (empty, signed) = ([10.0, 10.0, 150.0, 40.0], [10.0, 60.0, 150.0, 90.0]);
    add(&mut other, NewField::Signature, empty, "sign here");
    let s = add(&mut other, NewField::Signature, signed, "signed");
    let sig = other.doc.add_object(dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite", "Contents" => string("\0"),
    });
    let look = Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 140.into(), 30.into()] },
        b"0 0 1 rg 0 0 140 30 re f".to_vec(),
    );
    let look = other.doc.add_object(look);
    dict_mut(&mut other, s).set("V", sig);
    dict_mut(&mut other, s).set("AP", dictionary! { "N" => look });
    assert_eq!(other.signature_count(), 1);

    let mut p = page();
    let joined = p.append(vec![other]).unwrap();
    assert_eq!(joined[0].signatures_drawn, ["signed"]);
    assert_eq!(names(&p), ["sign here"]);
    assert_eq!(field(&p, "sign here").kind, FieldKind::Signature);
    assert_eq!(p.signature_count(), 0);
    assert!(p.has_signature_fields());
    let flags = form(&p).get(b"SigFlags").unwrap().as_i64().unwrap();
    assert_eq!(flags & 1, 1);
    let page = p.page_ids()[1];
    let content = p.doc.get_page_content(page);
    assert!(content.windows(3).any(|w| w == b" Do"), "not drawn");
    Saved::of(&mut p);
}

/// A hybrid form's XFA part goes once fields join it. A file made for Adobe Reader alone adds
/// nothing, and an XFA-only document takes no fields until they are drawn onto their pages.
#[test]
fn xfa_forms_lose_their_xfa_part_refuse_or_are_refused() {
    let mut p = application("Ada");
    let hybrid = form_id(&p);
    let xdp = Object::string_literal("<xdp/>");
    p.doc.get_dictionary_mut(hybrid).unwrap().set("XFA", xdp);
    assert!(!p.xfa_only());
    p.append(vec![application("Grace")]).unwrap();
    assert!(!form(&p).has(b"XFA"));

    let mut p = application("Ada");
    let before = p.doc.objects.clone();
    let err = p.append(vec![xfa_only()]).unwrap_err().to_string();
    assert!(err.contains("XFA"), "{err}");
    assert!(before == p.doc.objects, "changed");

    let mut x = xfa_only();
    let before = x.doc.objects.clone();
    let grace = vec![application("Grace")];
    let err = x.append(grace).unwrap_err().to_string();
    assert!(err.contains("XFA"), "{err}");
    assert!(before == x.doc.objects, "changed");
    let mut drawn = application("Grace");
    drawn.flatten_form(None).unwrap();
    x.append(vec![drawn]).unwrap();
    assert_eq!(x.page_count(), 2);
}

/// One file refused leaves the document as it was, the files before it not added either.
#[test]
fn a_refused_file_adds_nothing_of_the_others() {
    let mut p = application("Ada");
    let before = p.doc.objects.clone();
    let others = vec![application("Grace"), xfa_only()];
    assert!(p.append(others).is_err());
    assert!(before == p.doc.objects, "changed");
    assert_eq!(names(&p).len(), 5);
}

/// Two copies merged and one filled in: qpdf reads every field of both by its name with its
/// value on its page, and Poppler draws the value typed on the second page.
#[test]
#[ignore = "runs qpdf and pdftoppm"]
fn cross_check_merged_forms_with_qpdf_and_poppler() {
    let mut p = application("Ada");
    p.append(vec![application("Grace")]).unwrap();
    p.set_field("name-2", text("")).unwrap();
    let blank = Saved::of(&mut p).bytes;
    p.set_field("name-2", text("Linus")).unwrap();
    let bytes = Saved::of(&mut p).bytes;
    let got: Vec<(String, String, i64)> = (tools::qpdf_fields(&bytes).into_iter())
        .map(|(name, _, value, page)| (name, value, page))
        .collect();
    let want = [
        ("name", "Ada", 1),
        ("agree", "/Yes", 1),
        ("size", "/Choice2", 1),
        ("address.city", "Adaville", 1),
        ("name-2", "Linus", 2),
        ("agree-2", "/Yes", 2),
        ("size-2", "/Choice2", 2),
        ("address-2.city", "Graceville", 2),
    ];
    for (name, value, page) in want {
        let w = (name.to_string(), value.to_string(), page);
        assert!(got.contains(&w), "{w:?} not in {got:?}");
    }
    let dark = |bytes: &[u8]| {
        let img = tools::pdftoppm_page(bytes, 2);
        (13..27)
            .flat_map(|y| (13..147).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let at = (y * img.width + x) * 3;
                img.rgb[at..at + 3].iter().any(|&c| c < 160)
            })
            .count()
    };
    let (before, after) = (dark(&blank), dark(&bytes));
    assert!(after > before + 10, "{before} then {after}");
}
