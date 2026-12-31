use super::*;
use limarepdf_core::{Family, LIBERATION};
use std::time::{Duration, Instant};

fn choice(family: Family, bold: bool, italic: bool) -> FontChoice {
    FontChoice {
        family,
        bold,
        italic,
    }
}

#[test]
fn every_standard_font_has_its_liberation_face() {
    let mut seen = Vec::new();
    for family in [Family::Helvetica, Family::Times, Family::Courier] {
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            let f = choice(family, bold, italic);
            let want = format!(
                "Liberation {}{}{}",
                match family {
                    Family::Times => "Serif",
                    Family::Courier => "Mono",
                    Family::Helvetica | Family::Installed(_) => "Sans",
                },
                if bold { " Bold" } else { "" },
                if italic { " Italic" } else { "" },
            );
            assert_eq!(face(f), want, "{}", f.base_font());
            // The file is that face: its PostScript name, "LiberationSerif-BoldItalic",
            // is in it, and no other style's.
            let bytes = bundled_face(&want).unwrap();
            let base = want.split(' ').take(2).collect::<String>();
            let style = want.split(' ').skip(2).collect::<String>();
            let ps = |style: &str| match style {
                "" => base.clone(),
                s => format!("{base}-{s}"),
            };
            assert!(contains(bytes, &ps(&style)), "{want}");
            for other in ["Bold", "Italic", "BoldItalic"] {
                // "-Bold" is in "-BoldItalic".
                if !ps(&style).starts_with(&ps(other)) {
                    assert!(!contains(bytes, &ps(other)), "{want} has {other}");
                }
            }
            seen.push(want);
        }
    }
    seen.dedup();
    assert_eq!(seen.len(), 12);
}

/// Whether a font file has a name, in ASCII or UTF-16 (as name tables keep them).
fn contains(bytes: &[u8], name: &str) -> bool {
    let wide: Vec<u8> = name.bytes().flat_map(|b| [0, b]).collect();
    [name.as_bytes(), &wide]
        .iter()
        .any(|n| bytes.windows(n.len()).any(|w| w == *n))
}

#[test]
fn the_order_fonts_are_tried_in() {
    let bold_times = choice(Family::Times, true, false);
    assert_eq!(
        candidates(Wanted::Standard(bold_times)),
        [
            Candidate::Bundled("Liberation Serif Bold"),
            Candidate::Inter
        ]
    );
    // A kept font: the font itself first, then the Liberation face of its kind.
    let kept = candidates(Wanted::Kept("CourierNewPS-ItalicMT", None));
    assert_eq!(
        kept,
        [
            Candidate::Installed("CourierNewPS-ItalicMT".into()),
            Candidate::Bundled("Liberation Mono Italic"),
            Candidate::Inter,
        ]
    );

    // Each falls to the next that is ready.
    let w = Wanted::Kept("Arial,Bold", None);
    assert_eq!(pick(w, |_| true), named("installed Arial,Bold"));
    assert_eq!(
        pick(w, |c| !matches!(c, Candidate::Installed(_))),
        named("Liberation Sans Bold")
    );
    assert_eq!(
        pick(w, |c| *c == Candidate::Inter),
        FontFamily::Proportional
    );
}

fn ctx() -> egui::Context {
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    frame(&ctx);
    ctx
}

fn frame(ctx: &egui::Context) {
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
}

/// The family text in `w` is drawn in, after frames until it is `want` (a minute at
/// most): fonts load on another thread.
fn settled(ctx: &egui::Context, w: Wanted, want: &FontFamily) -> FontFamily {
    let done = Instant::now() + Duration::from_secs(60);
    let mut got = family(ctx, w);
    while got != *want && Instant::now() < done {
        frame(ctx);
        got = family(ctx, w);
        std::thread::sleep(Duration::from_millis(20));
    }
    got
}

#[test]
fn the_bundled_faces_are_loaded_on_first_use() {
    // None at start: each is unpacked and added the first time text in it is drawn, in
    // Inter until then.
    let ctx = ctx();
    for name in LIBERATION.iter().flatten() {
        assert!(!has(&ctx, &named(name)), "{name} at start");
    }
    let w = Wanted::Standard(choice(Family::Courier, false, true));
    assert_eq!(family(&ctx, w), FontFamily::Proportional);
    let want = named("Liberation Mono Italic");
    assert_eq!(settled(&ctx, w, &want), want);
    for name in LIBERATION.iter().flatten() {
        if *name != "Liberation Mono Italic" {
            assert!(!has(&ctx, &named(name)), "{name} too");
        }
    }
    let list = ctx.fonts(|f| f.definitions().families[&want].clone());
    assert_eq!(list[0], "Liberation Mono Italic");
    assert!(list.contains(&"Inter".to_string()), "falls back to Inter");

    for f in [choice(Family::Courier, false, false), FontChoice::default()] {
        let want = named(face(f));
        assert_eq!(settled(&ctx, Wanted::Standard(f), &want), want);
    }
    // Drawn with the face: Courier's widths, so every letter is as wide.
    let width = |s: &str| {
        ctx.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(
                    s.into(),
                    egui::FontId::new(20.0, named("Liberation Mono")),
                    egui::Color32::BLACK,
                )
                .size()
                .x
        })
    };
    assert!((width("iiii") - width("MMMM")).abs() < 0.01);
    // egui sizes a font by its em, as PDF does: text typed in Liberation Sans is as
    // wide as core measures it in Helvetica, so the caret and line length match.
    let sans = |s: &str| {
        ctx.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(
                    s.into(),
                    egui::FontId::new(100.0, named("Liberation Sans")),
                    egui::Color32::BLACK,
                )
                .size()
                .x
        })
    };
    for s in ["Walrus like cold water", "MMMM iiii", "Hello, World!"] {
        let want = limarepdf_core::text_width(s, 100.0);
        assert!(
            (sans(s) - want).abs() < 0.01 * want,
            "{s}: {} vs {want}",
            sans(s)
        );
    }
}

#[test]
fn a_kept_font_is_loaded_when_installed() {
    // A font no computer has: the Liberation face of its kind, and still that once
    // the search is done.
    let ctx = ctx();
    let w = Wanted::Kept("NoSuchFontAnywhere-BoldItalic", None);
    let stand_in = named("Liberation Sans Bold Italic");
    assert_eq!(settled(&ctx, w, &stand_in), stand_in);
    let done = Instant::now() + Duration::from_secs(60);
    loop {
        frame(&ctx);
        let loads = ctx.data_mut(|d| d.get_temp::<Loads>(egui::Id::unique("typing fonts")));
        let looking = loads.is_some_and(|l| {
            matches!(
                l.0.lock()
                    .unwrap()
                    .get(&installed_key("NoSuchFontAnywhere-BoldItalic")),
                Some(Load::Looking)
            )
        });
        if !looking || Instant::now() > done {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(family(&ctx, w), stand_in);

    // One that is installed here (most Linux systems have Liberation or DejaVu):
    // drawn in it a frame or two after the search ends.
    let fonts = InstalledFonts::system();
    let Some(name) = ["Liberation Sans", "DejaVu Sans", "Arial", "Helvetica"]
        .into_iter()
        .find(|n| fonts.named(n).is_some())
    else {
        return;
    };
    let w = Wanted::Kept(name, None);
    let got = settled(&ctx, w, &named(&installed_key(name)));
    assert_eq!(got, named(&installed_key(name)));
    let list = ctx.fonts(|f| f.definitions().families[&got].clone());
    assert!(list.contains(&"Inter".to_string()));
}

/// A page with a line, "Walrus", in an embedded font of its own: the bundled Liberation
/// Sans by its WinAnsi codes, with Helvetica's widths (which it shares); and the line's
/// fonts.
fn embedded_line() -> Vec<LineFont> {
    use lopdf::{dictionary, Dictionary, Object, Stream};
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let program = bundled_face("Liberation Sans").unwrap().to_vec();
    let file = pdf.doc.add_object(Stream::new(Dictionary::new(), program));
    let widths: Vec<Object> = (32u8..=126)
        .map(|b| Object::from(limarepdf_core::text_width(&(b as char).to_string(), 1000.0)))
        .collect();
    let descriptor = pdf.doc.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => "LiberationSans", "Flags" => 32,
        "FontBBox" => vec![(-203).into(), (-303).into(), 1050.into(), 910.into()],
        "ItalicAngle" => 0, "Ascent" => 905, "Descent" => -212, "CapHeight" => 729,
        "StemV" => 80, "FontFile2" => file,
    });
    let font = pdf.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "TrueType", "BaseFont" => "LiberationSans",
        "FirstChar" => 32, "LastChar" => 126, "Widths" => widths,
        "Encoding" => "WinAnsiEncoding", "FontDescriptor" => descriptor,
    });
    let content = b"BT /F1 20 Tf 72 700 Td (Walrus) Tj ET".to_vec();
    let s = pdf.doc.add_object(Stream::new(Dictionary::new(), content));
    let page = pdf.page_ids()[0];
    let d = pdf.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", Object::Reference(s));
    d.set(
        "Resources",
        dictionary! { "Font" => dictionary! { "F1" => font } },
    );
    let objects = pdf.page_objects(0).unwrap();
    let line = objects.iter().find(|o| o.text.is_some()).unwrap();
    pdf.line_fonts(0, line.id).unwrap()
}

/// A line in an embedded font is typed in that font's own glyphs: a font core makes of
/// them, with the PDF's widths, so the caret goes where the text will be written; what
/// it lacks is drawn in the Liberation face of its kind.
#[test]
fn a_kept_embedded_font_is_drawn_in_its_own_glyphs() {
    let fonts = embedded_line();
    let w = Wanted::Kept("LiberationSans", Some(&fonts[0]));
    let list = candidates(w);
    assert!(matches!(list[0], Candidate::Preview(_)), "{list:?}");
    assert_eq!(
        list[1..],
        [
            Candidate::Installed("LiberationSans".into()),
            Candidate::Bundled("Liberation Sans"),
            Candidate::Inter
        ]
    );
    let ctx = ctx();
    let want = named(&preview_key(fonts[0].preview_key().unwrap()));
    assert_eq!(settled(&ctx, w, &want), want);
    // Falling back to the face of its kind once that is in, then Inter.
    let done = Instant::now() + Duration::from_secs(60);
    let families = |ctx: &egui::Context| ctx.fonts(|f| f.definitions().families[&want].clone());
    while families(&ctx).get(1).map(String::as_str) != Some("Liberation Sans")
        && Instant::now() < done
    {
        frame(&ctx);
        family(&ctx, w);
        std::thread::sleep(Duration::from_millis(20));
    }
    let list = families(&ctx);
    assert_eq!(list[1], "Liberation Sans", "{list:?}");
    assert!(list.contains(&"Inter".to_string()));
    let width = |s: &str, f: FontFamily| {
        ctx.fonts_mut(|fonts| {
            let id = egui::FontId::new(100.0, f);
            let laid = fonts.layout_no_wrap(s.into(), id, egui::Color32::BLACK);
            laid.size().x
        })
    };
    // Its letters as wide as the PDF writes them: the line's own and others typed, each
    // its width (text kept in a PDF's own font isn't kerned anew).
    for s in ["Walrus", "Hello, World!"] {
        let one = |c: char| limarepdf_core::text_width(&c.to_string(), 100.0);
        let pdf: f32 = s.chars().map(one).sum();
        let drawn = width(s, want.clone());
        assert!((drawn - pdf).abs() < 0.01 * pdf, "{s}: {drawn} vs {pdf}");
    }
    // A letter the PDF's font has no code for (WinAnsi has no Ω): the face of its kind.
    let face = width("Ω", named("Liberation Sans"));
    assert!((width("Ω", want) - face).abs() < 0.01, "{face}");
}

/// A page with a line, "Walrus", in a font the PDF names but doesn't hold: `subtype` and
/// `base` its `/Subtype` and `/BaseFont`, `desc` its font descriptor's entries; and the
/// line's fonts.
fn unembedded_line(subtype: &str, base: &str, desc: lopdf::Dictionary) -> Vec<LineFont> {
    use lopdf::{dictionary, Dictionary, Object, Stream};
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let widths: Vec<Object> = (32u8..=126)
        .map(|b| Object::from(limarepdf_core::text_width(&(b as char).to_string(), 1000.0)))
        .collect();
    let mut fd = dictionary! { "Type" => "FontDescriptor", "FontName" => base };
    fd.extend(&desc);
    let descriptor = pdf.doc.add_object(fd);
    let font = pdf.doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => subtype, "BaseFont" => base,
        "FirstChar" => 32, "LastChar" => 126, "Widths" => widths,
        "Encoding" => "WinAnsiEncoding", "FontDescriptor" => descriptor,
    });
    let content = b"BT /F1 20 Tf 72 700 Td (Walrus) Tj ET".to_vec();
    let s = pdf.doc.add_object(Stream::new(Dictionary::new(), content));
    let page = pdf.page_ids()[0];
    let d = pdf.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", Object::Reference(s));
    d.set(
        "Resources",
        dictionary! { "Font" => dictionary! { "F1" => font } },
    );
    let objects = pdf.page_objects(0).unwrap();
    let line = objects.iter().find(|o| o.text.is_some()).unwrap();
    pdf.line_fonts(0, line.id).unwrap()
}

/// A line in a font the PDF doesn't hold is typed in the face LimarePDF's pages draw it
/// in once kept (ENH-25), not in the installed font of its name: the standard font the
/// renderer takes for it, by its name, then by its descriptor, in its Liberation face.
#[test]
fn an_unembedded_kept_font_is_drawn_as_the_page_draws_it() {
    use lopdf::dictionary;
    let cases = [
        // A word in the name gives the family, the descriptor's weight bold and its
        // italic angle italic.
        (
            "TrueType",
            "Arial",
            dictionary! { "Flags" => 32 },
            "Liberation Sans",
        ),
        (
            "TrueType",
            "Arial",
            dictionary! { "Flags" => 32, "FontWeight" => 700 },
            "Liberation Sans Bold",
        ),
        (
            "TrueType",
            "ArialMT",
            dictionary! { "Flags" => 32, "ItalicAngle" => -12 },
            "Liberation Sans Italic",
        ),
        (
            "Type1",
            "Times-Roman",
            dictionary! { "Flags" => 34 },
            "Liberation Serif",
        ),
        (
            "TrueType",
            "CourierNewPS-BoldMT",
            dictionary! { "Flags" => 35 },
            "Liberation Mono Bold",
        ),
        // No such word: the serif flag gives the family; the style comes from the name's
        // words, the weight and the italic angle, as hayro 0.10 draws it; the fixed-pitch
        // flag isn't read.
        (
            "TrueType",
            "Cambria",
            dictionary! { "Flags" => 34 },
            "Liberation Serif",
        ),
        (
            "TrueType",
            "Calibri",
            dictionary! { "Flags" => 32, "FontWeight" => 700 },
            "Liberation Sans Bold",
        ),
        (
            "TrueType",
            "Candara",
            dictionary! { "Flags" => 32, "ItalicAngle" => -11 },
            "Liberation Sans Italic",
        ),
        (
            "TrueType",
            "Calibri-Black",
            dictionary! { "Flags" => 32 },
            "Liberation Sans Bold",
        ),
        (
            "TrueType",
            "Georgia,BoldItalic",
            dictionary! { "Flags" => 34 },
            "Liberation Serif Bold Italic",
        ),
        (
            "TrueType",
            "Consolas",
            dictionary! { "Flags" => 33 },
            "Liberation Sans",
        ),
    ];
    for (subtype, base, desc, face) in cases {
        let fonts = unembedded_line(subtype, base, desc);
        assert_eq!(
            candidates(Wanted::Kept(base, Some(&fonts[0]))),
            [Candidate::Bundled(face), Candidate::Inter],
            "{base}"
        );
    }
}

#[test]
fn installed_faces_are_drawn_from_their_file_at_their_weight() {
    let bold = choice(crate::font_list::test_family("Caveat"), true, false);
    let t = bold.typeface().unwrap();
    let face = t.face(true, false).unwrap().clone();
    let w = Wanted::Standard(bold);
    // The family's file first, then the Liberation face of its kind.
    let list = candidates(w);
    assert_eq!(list[0], Candidate::File(face.source.clone(), face.index));
    assert_eq!(list[1], Candidate::Bundled("Liberation Sans Bold"));
    // At the weight it will be written in; standard fonts have no settings.
    assert_eq!(coords(w), VariationCoords::new([(*b"wght", 700.0)]));
    let helvetica = Wanted::Standard(FontChoice::default());
    assert_eq!(coords(helvetica), VariationCoords::default());

    // Drawn in a stand-in until the file is loaded, then in it; its name in the font
    // list too.
    let ctx = ctx();
    let want = named(&file_key(&face.source, face.index));
    assert_ne!(family(&ctx, w), want);
    assert_eq!(settled(&ctx, w, &want), want);
    assert_eq!(preview(&ctx, &face), Some(want));
}

/// A face read for typing while the fonts read at start read it for the interface too
/// (ENH-33) serves both, whichever read arrives last: the interface's text falls back to
/// it, and typing's family to what typing asked. (Typing's read, arriving last, took it
/// from the interface, whose Chinese, Japanese and Korean then showed as boxes for the
/// rest of the run: when typing began before the fonts at start were read, which a cold
/// disk cache made likely.)
#[test]
fn a_face_read_for_typing_and_the_interface_at_once_serves_both() {
    let ctx = ctx();
    let bytes = limarepdf_core::bundled_face("Liberation Serif").expect("a face");
    let key = "file both";
    let then = ["Liberation Sans".to_string()];
    let for_interface = || Load::Found {
        data: Arc::new(FontData::from_static(bytes)),
        sent: false,
        then: Vec::new(),
        interface: true,
    };
    // Typing asks first: the file is read on another thread, not in yet.
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let fetch = move || {
        wait.recv().ok()?;
        Some((Cow::Borrowed(bytes), 0))
    };
    assert!(!loaded(&ctx, key, &["Liberation Sans"], None, fetch));
    // Meanwhile the fonts read at start read it for the interface.
    let loads = loads(&ctx);
    arrived(&mut loads.lock().unwrap(), key.into(), for_interface());
    go.send(()).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let typed = loop {
        let l = loads.lock().unwrap();
        if matches!(l.get(key), Some(Load::Found { then: t, .. }) if !t.is_empty()) {
            break l;
        }
        assert!(Instant::now() < until, "typing's read never arrived");
        drop(l);
        std::thread::sleep(Duration::from_millis(5));
    };
    let both = |l: &HashMap<String, Load>| match l.get(key) {
        Some(Load::Found {
            then: t, interface, ..
        }) => *interface && t[..] == then,
        _ => false,
    };
    assert!(both(&typed), "typing's read took it from the interface");
    drop(typed);
    // The other way round: the interface's read arriving last keeps typing's fallbacks.
    arrived(&mut loads.lock().unwrap(), key.into(), for_interface());
    assert!(both(&loads.lock().unwrap()), "typing's fallbacks lost");
    // Handed to egui, every interface family falls back to it.
    loaded(&ctx, key, &[], None, || None);
    let families = ctx.fonts(|f| f.definitions().families.clone());
    assert!(families[&FontFamily::Proportional].contains(&key.to_string()));
}
